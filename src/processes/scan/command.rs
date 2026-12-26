//! `scan`: find the media in a folder, and record what each file is and where it is (plan §5.2).

use super::io::read::{read_all, Job, Reading};
use super::io::walk::{self, Media, Walk};
use crate::processes::locations::changes::{
    changes, gone, refuse_an_empty_folder, still_missing, At,
};
use crate::processes::locations::Location;
use crate::processes::{locations, proxies};
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::Kind;
use crate::utils::database::{Store, Writer};
use crate::utils::fingerprint::Fingerprint;
use crate::utils::report::{list, Failure, Report};
use crate::utils::settings::project::Project;
use crate::utils::{ffprobe, now};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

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
        let current = locations::io::current(store)?;
        Ok(Known {
            at: current.into_iter().map(|l| (l.path, l.file_id)).collect(),
            sizes: store.file_sizes()?,
            probed: annotations::files_with(store, Kind::Probe)?,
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
    refuse_an_empty_folder(&known.places(), path_text(&root), walk.media.len())?;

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
    };
    read_all(jobs, &known.probed, options.redo, |reading| {
        saver.save(reading, &mut report)
    })?;
    let (added, mut removed) = (saver.added, saver.removed);

    // Look again: reading may have taken an hour, and the drive may be gone by now.
    let still_there = walk::media(&root)
        .context("the folder went away during the scan; nothing was marked missing")?;
    refuse_an_empty_folder(&known.places(), path_text(&root), still_there.media.len())?;
    let found: HashSet<String> = still_there
        .media
        .iter()
        .map(|m| path_text(&m.path).to_string())
        .collect();
    let gone = gone(&known.places(), path_text(&root), &found);
    writer.save(|batch| locations::io::mark_missing(batch, &gone))?;
    removed.extend(gone);

    let (linked, mut unlinked) = proxies::io::link_new_proxies(&mut writer)?;
    unlinked.retain(|(path, _)| Path::new(path).starts_with(&root));
    let changes = changes(&known.places_by_file(), &added, &removed);

    let current = locations::io::current(writer.read())?;
    let history = locations::io::history(writer.read())?;
    let missing = still_missing(&current, &history, &root);
    let variable_rate = variable_frame_rate(writer.read(), &current, &root)?;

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
    // Everything still unsettled in this folder, not only what this scan found (plan §5.9).
    let title = format!("MISSING, {} of them new", changes.missing.len());
    list(&mut report, &title, &missing);
    list(
        &mut report,
        "VARIABLE FRAME RATE, so they cannot be synced or proxied",
        &variable_rate,
    );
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
    report.detail("missing", &missing);
    report.detail("newly_missing", &changes.missing);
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

fn variable_frame_rate(store: &Store, current: &[Location], root: &Path) -> Result<Vec<String>> {
    let probes = annotations::latest(store, Kind::Probe)?;
    let varies = |id: &str| {
        let probe = probes.get(id);
        probe.is_some_and(|p| p["video"]["variable_frame_rate"] == true)
    };
    Ok(current
        .iter()
        .filter(|l| Path::new(&l.path).starts_with(root) && varies(&l.file_id))
        .map(|l| l.path.clone())
        .collect())
}

fn path_text(path: &Path) -> &str {
    path.to_str()
        .expect("the walk refuses names that are not text")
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
    refuse_an_empty_folder(&known.places(), path_text(root), walk.media.len())?;
    let found: HashSet<String> = walk
        .media
        .iter()
        .map(|m| path_text(&m.path).to_string())
        .collect();
    let gone = gone(&known.places(), path_text(root), &found);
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

struct Saver<'a> {
    writer: &'a mut Writer,
    known: &'a Known,
    probe_source: &'a str,
    redo: bool,
    added: Vec<At>,
    removed: Vec<At>,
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
                locations::io::mark_missing(batch, &[(old.clone(), path.clone())])?;
            }
            if is_new_here {
                locations::io::add(batch, &file.id, &path)?;
            }
            let Some(Ok(facts)) = &facts else {
                return Ok(());
            };
            // Two new copies of one file are both probed; the first is enough.
            if !self.redo && annotations::has_any(batch, &file.id, Kind::Probe)? {
                return Ok(());
            }
            let note = |kind, source: &str, value| NewAnnotation {
                file_id: file.id.clone(),
                kind,
                source: source.into(),
                span: None,
                value,
            };
            annotations::add(
                batch,
                &note(Kind::Probe, self.probe_source, json!(facts.probe)),
            )?;
            if let Some(label) = &facts.scene_take {
                annotations::add(batch, &note(Kind::SceneTake, "recorder", json!(label)))?;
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
            Some(Ok(_)) | None => report.done += 1,
        }
        Ok(())
    }
}
