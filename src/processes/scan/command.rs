//! `scan`: find the media in a folder, and record what each file is and where it is (plan §5.2).

use crate::processes::catalog::io::same_stem_originals;
use crate::processes::locations::changes::{self as locations, At};
use crate::processes::proxies::rules::{self as proxies, Link};
use crate::processes::scan::io::walk::{self, Media, Walk};
use crate::utils::annotations::{Kind, Probe, ProxyOf, SceneTake};
use crate::utils::database::{NewAnnotation, Store, Writer};
use crate::utils::facts;
use crate::utils::fingerprint::{fingerprint, Fingerprint};
use crate::utils::report::{list, Failure, Report};
use crate::utils::settings::project::Project;
use crate::utils::{ffprobe, now};
use anyhow::{bail, ensure, Context, Result};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PROBERS: usize = 4;

pub struct Options {
    pub dry_run: bool,
    pub redo: bool,
}

/// What was in the database when the scan started.
struct Known {
    /// Path to the file there now.
    at: BTreeMap<String, String>,
    sizes: BTreeMap<String, u64>,
    probed: HashSet<String>,
}

impl Known {
    fn read(store: &Store) -> Result<Known> {
        let current = store.current_locations()?;
        Ok(Known {
            at: current.into_iter().map(|l| (l.path, l.file_id)).collect(),
            sizes: store.file_sizes()?,
            probed: store.files_with(Kind::Probe)?,
        })
    }

    fn places(&self) -> Vec<At> {
        self.at
            .iter()
            .map(|(path, id)| (id.clone(), path.clone()))
            .collect()
    }

    fn places_by_file(&self) -> BTreeMap<String, Vec<String>> {
        let mut places: BTreeMap<_, _> = self.sizes.keys().map(|id| (id.clone(), vec![])).collect();
        for (path, id) in &self.at {
            places
                .entry(id.clone())
                .or_insert_with(Vec::new)
                .push(path.clone());
        }
        places
    }

    /// The file at this path, if its size has not changed.
    fn same_file(&self, media: &Media) -> Option<Fingerprint> {
        let id = self.at.get(path_text(&media.path))?;
        let size = *self.sizes.get(id)?;
        (size == media.size).then(|| Fingerprint {
            id: id.clone(),
            size,
        })
    }
}

struct Job {
    media: Media,
    /// Known already: only the probe is unfinished.
    known: Option<Fingerprint>,
}

/// What reading one file gave.
struct Reading {
    path: PathBuf,
    result: Result<(Fingerprint, Option<Result<Facts>>)>,
}

struct Facts {
    probe: Probe,
    scene_take: Option<SceneTake>,
}

pub fn run(project: &Project, folder: &Path, options: &Options) -> Result<Report> {
    let probe_source = ffprobe::source_name()?;
    let root = folder
        .canonicalize()
        .with_context(|| format!("cannot read the folder {}", folder.display()))?;
    ensure!(root.is_dir(), "{} is not a folder", root.display());
    let walk = walk::media(&root)?;

    if options.dry_run {
        let store = Store::open(&project.database)?;
        return plan(&Known::read(&store)?, &root, walk, options);
    }

    let mut writer = Writer::open(&project.database, &now::now())?;
    let known = Known::read(writer.read())?;
    refuse_an_empty_folder(&known, &root, &walk)?;

    let total = walk.media.len();
    let jobs = jobs(&known, walk.media, options.redo);
    let mut report = Report::new("scan");
    report.skipped = total - jobs.len();

    let mut saver = Saver {
        writer: &mut writer,
        known: &known,
        probe_source: &probe_source,
        redo: options.redo,
        added: vec![],
        removed: vec![],
        variable_rate: vec![],
    };
    read_all(jobs, &known, options.redo, |reading| {
        saver.save(reading, &mut report)
    })?;
    let (added, mut removed, variable_rate) = (saver.added, saver.removed, saver.variable_rate);

    // Look again: reading may have taken an hour, and the drive may be gone by now.
    let still_there = walk::media(&root)
        .context("the folder went away during the scan; nothing was marked missing")?;
    refuse_an_empty_folder(&known, &root, &still_there)?;
    let found: HashSet<String> = still_there
        .media
        .iter()
        .map(|m| path_text(&m.path).to_string())
        .collect();
    let gone = locations::gone(&known.places(), path_text(&root), &found);
    writer.save(|batch| {
        gone.iter()
            .try_for_each(|(id, path)| batch.mark_missing(id, path))
    })?;
    removed.extend(gone);

    let (linked, unlinked) = link_proxies(&mut writer, path_text(&root))?;
    let changes = locations::changes(&known.places_by_file(), &added, &removed);

    if !added.is_empty() || !removed.is_empty() || report.done > 0 || linked > 0 {
        report.run = Some(writer.run().to_string());
    }
    report.say(format!(
        "{total} media files: {} read, {} already known, {} failed",
        report.done,
        report.skipped,
        report.failed.len()
    ));
    report.say(format!("new: {}", changes.new.len()));
    let moves: Vec<String> = changes
        .moved
        .iter()
        .map(|m| format!("{} → {}", m.from, m.to))
        .collect();
    list(&mut report, "moved or renamed", &moves);
    list(&mut report, "copies found", &changes.copied);
    list(&mut report, "returned", &changes.returned);
    list(
        &mut report,
        "copies gone (the file is still elsewhere)",
        &changes.copy_removed,
    );
    list(&mut report, "MISSING", &changes.missing);
    list(&mut report, "VARIABLE FRAME RATE", &variable_rate);
    if linked > 0 {
        report.say(format!("proxies linked to their originals: {linked}"));
    }
    if project.settings.proxies_as_originals && !unlinked.is_empty() {
        report.say(format!(
            "proxies standing in for their originals: {}",
            unlinked.len()
        ));
    } else {
        let lines: Vec<String> = unlinked
            .iter()
            .map(|(path, why)| format!("{path}: {why}"))
            .collect();
        list(&mut report, "proxies not linked", &lines);
    }
    if !still_there.ignored.is_empty() {
        let kinds: Vec<String> = still_there
            .ignored
            .iter()
            .map(|(e, n)| format!("{n} {e}"))
            .collect();
        report.say(format!("not media, ignored: {}", kinds.join(", ")));
    }

    report.detail("new", changes.new.len());
    report.detail("moved", &changes.moved);
    report.detail("copied", &changes.copied);
    report.detail("returned", &changes.returned);
    report.detail("copy_removed", &changes.copy_removed);
    report.detail("missing", &changes.missing);
    report.detail("variable_frame_rate", &variable_rate);
    report.detail("proxies_linked", linked);
    let unlinked: Vec<_> = unlinked
        .iter()
        .map(|(p, why)| json!({"path": p, "reason": why}))
        .collect();
    report.detail("proxies_unlinked", unlinked);
    report.detail("ignored", &still_there.ignored);
    Ok(report)
}

fn path_text(path: &Path) -> &str {
    path.to_str()
        .expect("the walk refuses names that are not text")
}

/// The folder an unplugged drive leaves behind can be read, and is empty.
fn refuse_an_empty_folder(known: &Known, root: &Path, walk: &Walk) -> Result<()> {
    let expected = known
        .at
        .keys()
        .filter(|p| Path::new(p).starts_with(root))
        .count();
    if walk.media.is_empty() && expected > 0 {
        bail!(
            "{} has no media in it, but {expected} files were here before. Is the drive connected? \
             Nothing was marked missing. If they really were deleted, scan the folder above it",
            root.display()
        );
    }
    Ok(())
}

fn jobs(known: &Known, media: Vec<Media>, redo: bool) -> Vec<Job> {
    let unfinished = |media: Media| {
        let same = known.same_file(&media).filter(|_| !redo);
        match same {
            Some(file) if known.probed.contains(&file.id) => None,
            known => Some(Job { media, known }),
        }
    };
    media.into_iter().filter_map(unfinished).collect()
}

fn plan(known: &Known, root: &Path, walk: Walk, options: &Options) -> Result<Report> {
    refuse_an_empty_folder(known, root, &walk)?;
    let found: HashSet<String> = walk
        .media
        .iter()
        .map(|m| path_text(&m.path).to_string())
        .collect();
    let gone = locations::gone(&known.places(), path_text(root), &found);
    let total = walk.media.len();
    let jobs = jobs(known, walk.media, options.redo);
    let bytes: u64 = jobs
        .iter()
        .filter(|j| j.known.is_none())
        .map(|j| j.media.size)
        .sum();

    let mut report = Report::new("scan");
    report.skipped = total - jobs.len();
    report.say(format!(
        "would read {} of {total} media files, {:.1} GB; {} known files are not where they were",
        jobs.len(),
        bytes as f64 / 1e9,
        gone.len()
    ));
    report.detail("dry_run", true);
    report.detail("would_read", jobs.len());
    report.detail("would_read_bytes", bytes);
    report.detail(
        "not_where_they_were",
        gone.iter().map(|(_, path)| path).collect::<Vec<_>>(),
    );
    Ok(report)
}

/// Fingerprint one file at a time, since the disk is the limit, while a few others are probed. `save`
/// gets each file as it finishes; if it fails, everything stops.
fn read_all(
    jobs: Vec<Job>,
    known: &Known,
    redo: bool,
    mut save: impl FnMut(Reading) -> Result<()>,
) -> Result<()> {
    let bytes: u64 = jobs.iter().map(|j| j.media.size).sum();
    let mut progress = Progress::new(jobs.len(), bytes);
    let sizes: BTreeMap<PathBuf, u64> = jobs
        .iter()
        .map(|j| (j.media.path.clone(), j.media.size))
        .collect();

    let (to_probers, hashed) = sync_channel(PROBERS);
    let (to_saver, readings) = sync_channel(PROBERS);
    let hashed = Mutex::new(hashed);
    std::thread::scope(|threads| {
        threads.spawn(move || {
            for job in jobs {
                let path = job.media.path;
                let file = job.known.map_or_else(|| fingerprint(&path), Ok);
                if to_probers.send((path, file)).is_err() {
                    return;
                }
            }
        });
        for _ in 0..PROBERS {
            let to_saver = to_saver.clone();
            let hashed = &hashed;
            threads.spawn(move || {
                while let Some((path, file)) = next(hashed) {
                    let result = file.map(|file| {
                        let wanted = redo || !known.probed.contains(&file.id);
                        let facts = wanted.then(|| read_facts(&path));
                        (file, facts)
                    });
                    if to_saver.send(Reading { path, result }).is_err() {
                        return;
                    }
                }
            });
        }
        drop(to_saver);
        for reading in readings {
            progress.add(sizes.get(&reading.path).copied().unwrap_or(0));
            save(reading)?;
        }
        Ok(())
    })
}

fn next<T>(queue: &Mutex<Receiver<T>>) -> Option<T> {
    queue.lock().ok()?.recv().ok()
}

fn read_facts(path: &Path) -> Result<Facts> {
    let output = ffprobe::output(path)?;
    let scene_take = facts::scene_take(&output);
    Ok(Facts {
        probe: facts::probe(output)?,
        scene_take,
    })
}

struct Saver<'a> {
    writer: &'a mut Writer,
    known: &'a Known,
    probe_source: &'a str,
    redo: bool,
    added: Vec<At>,
    removed: Vec<At>,
    variable_rate: Vec<String>,
}

impl Saver<'_> {
    fn save(&mut self, reading: Reading, report: &mut Report) -> Result<()> {
        let path = path_text(&reading.path).to_string();
        let mut fail = |file: Option<&str>, error: &anyhow::Error| {
            report.failed.push(Failure {
                file: file.map(str::to_string),
                path: Some(path.clone()),
                error: format!("{error:#}"),
            });
        };
        let (file, facts) = match reading.result {
            Ok(read) => read,
            Err(error) => {
                fail(None, &error);
                return Ok(());
            }
        };
        let was_here = self.known.at.get(&path);
        let is_new_here = was_here != Some(&file.id);
        let replaced = was_here.filter(|_| is_new_here);
        self.writer.save(|batch| {
            batch.add_file(&file.id, file.size)?;
            if let Some(old) = replaced {
                batch.mark_missing(old, &path)?;
            }
            if is_new_here {
                batch.add_location(&file.id, &path)?;
            }
            let Some(Ok(facts)) = &facts else {
                return Ok(());
            };
            // Two new copies of one file are both probed; the first is enough.
            if !self.redo && batch.has_any(&file.id, Kind::Probe)? {
                return Ok(());
            }
            let note = |kind, source: &str, value| NewAnnotation {
                file_id: file.id.clone(),
                kind,
                source: source.into(),
                span: None,
                value,
            };
            batch.annotate(&note(Kind::Probe, self.probe_source, json!(facts.probe)))?;
            if let Some(label) = &facts.scene_take {
                batch.annotate(&note(Kind::SceneTake, "recorder", json!(label)))?;
            }
            Ok(())
        })?;
        if let Some(old) = replaced {
            self.removed.push((old.clone(), path.clone()));
        }
        if is_new_here {
            self.added.push((file.id.clone(), path.clone()));
        }
        match facts {
            Some(Err(error)) => fail(Some(&file.id), &error),
            Some(Ok(facts)) => {
                report.done += 1;
                if facts.probe.video.is_some_and(|v| v.variable_frame_rate) {
                    self.variable_rate.push(path);
                }
            }
            None => report.done += 1,
        }
        Ok(())
    }
}

/// Link every `_Proxy` file whose original is known, wherever either was scanned. Returns how many, and
/// the ones under `root` left alone, with the reason.
fn link_proxies(writer: &mut Writer, root: &str) -> Result<(usize, Vec<(String, &'static str)>)> {
    let store = writer.read();
    let linked = store.proxies()?;
    let probes: BTreeMap<String, Probe> = store
        .latest(Kind::Probe)?
        .into_iter()
        .map(|(id, value)| Ok((id, serde_json::from_value(value)?)))
        .collect::<Result<_>>()?;
    let originals = same_stem_originals(&store.location_history()?, &linked);

    let mut links = Vec::new();
    let mut unlinked = Vec::new();
    let mut seen = HashSet::new();
    for place in store.current_locations()? {
        let Some(stem) = proxies::original_stem(&place.path) else {
            continue;
        };
        if linked.contains_key(&place.file_id) || !seen.insert(place.file_id.clone()) {
            continue;
        }
        let Some(proxy) = probes.get(&place.file_id) else {
            continue;
        };
        let candidates: Vec<(&str, &Probe)> = originals
            .get(&stem)
            .into_iter()
            .flatten()
            .filter_map(|id| Some((id.as_str(), probes.get(id)?)))
            .filter(|(_, probe)| probe.video.is_some())
            .collect();
        match proxies::link(proxy, &candidates) {
            Link::To(original) => links.push(NewAnnotation {
                file_id: place.file_id,
                kind: Kind::ProxyOf,
                source: "scan".into(),
                span: None,
                value: json!(ProxyOf {
                    original,
                    preset: None
                }),
            }),
            Link::None(why) if Path::new(&place.path).starts_with(root) => {
                unlinked.push((place.path, why))
            }
            Link::None(_) => {}
        }
    }
    writer.save(|batch| {
        links
            .iter()
            .try_for_each(|link| batch.annotate(link).map(drop))
    })?;
    Ok((links.len(), unlinked))
}

/// A line now and then on a long scan.
struct Progress {
    files: usize,
    bytes: u64,
    files_done: usize,
    bytes_done: u64,
    started: Instant,
    last: Instant,
}

impl Progress {
    fn new(files: usize, bytes: u64) -> Progress {
        let now = Instant::now();
        Progress {
            files,
            bytes,
            files_done: 0,
            bytes_done: 0,
            started: now,
            last: now,
        }
    }

    fn add(&mut self, bytes: u64) {
        self.files_done += 1;
        self.bytes_done += bytes;
        if self.last.elapsed() > Duration::from_secs(5) {
            self.last = Instant::now();
            eprintln!(
                "{}/{} files, {:.1}/{:.1} GB, {:.0} MB/s",
                self.files_done,
                self.files,
                self.bytes_done as f64 / 1e9,
                self.bytes as f64 / 1e9,
                self.bytes_done as f64 / 1e6 / self.started.elapsed().as_secs_f64()
            );
        }
    }
}
