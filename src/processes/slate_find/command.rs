//! `slate find`: where every slate is (plan §5.6).

use super::{picture, sound};
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::catalog::select::{select, Need};
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::shapes::{SlateFound, Transcript};
use crate::utils::annotations::{current, Kind, Way};
use crate::utils::database::{Store, Writer};
use crate::utils::models::answer;
use crate::utils::models::asker::Asker;
use crate::utils::models::table::{Job, Model, Usage};
use crate::utils::models::workers::run_all;
use crate::utils::now;
use crate::utils::pictures::frames::{frames, sheet_of, Clip, Size};
use crate::utils::pictures::numbers::{between, per_second};
use crate::utils::pictures::sheet::PER_SHEET;
use crate::utils::report::{list, Failure, Report};
use crate::utils::settings::project::Project;
use anyhow::{anyhow, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

const AT_ONCE: usize = 8;
/// Tokens for the estimate, measured on the first film: for a transcript, and for a second of picture.
const PER_TRANSCRIPT: Usage = Usage {
    input_tokens: 900,
    output_tokens: 40,
};
const PER_SHEET_TOKENS: u64 = 1350;

pub struct Options<'a> {
    pub path: Option<&'a str>,
    /// Without it, both.
    pub by: Option<Way>,
    pub model: Option<&'a str>,
    pub dry_run: bool,
    pub redo: bool,
}

/// One search of one file.
enum Search<'a> {
    Sound(&'a CatalogFile, Transcript),
    Picture(&'a CatalogFile, String),
}

impl Search<'_> {
    fn file(&self) -> &CatalogFile {
        match self {
            Search::Sound(file, _) | Search::Picture(file, _) => file,
        }
    }
}

pub fn run(project: &Project, options: &Options) -> Result<Report> {
    let models = &project.settings.models;
    let model =
        |name: &str, job| Model::named(options.model.unwrap_or(name), job).map_err(|e| anyhow!(e));
    let (read, look) = (
        model(&models.read, Job::Read)?,
        model(&models.look, Job::Look)?,
    );
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let wanted = catalog::wanted(&store, options.path)?;
    let is_on = |way| options.by.is_none_or(|by| by == way);
    let mut report = Report::new("slate find");
    let mut searches = Vec::new();
    let mut waiting = Vec::new();

    if is_on(Way::Sound) {
        let done = already(&store, options, &Way::Sound.source(read.name))?;
        let need = if options.by.is_some() {
            Need::Sound
        } else {
            Need::Either
        };
        let chosen = select(&files, &wanted, need, &done).map_err(|e| anyhow!(e))?;
        report.skipped += chosen.already_done;
        let mut transcripts = annotations::latest(&store, Kind::Transcript)?;
        for file in chosen.to_do {
            match transcripts.remove(&file.id) {
                Some(said) => searches.push(Search::Sound(file, serde_json::from_value(said)?)),
                None if file.probe.as_ref().is_some_and(|p| !p.audio.is_empty()) => {
                    waiting.push(file.path().to_string());
                }
                None => {}
            }
        }
    }
    if is_on(Way::Picture) {
        let done = already(&store, options, &Way::Picture.source(look.name))?;
        let need = if options.by.is_some() {
            Need::Picture
        } else {
            Need::Either
        };
        let chosen = select(&files, &wanted, need, &done).map_err(|e| anyhow!(e))?;
        report.skipped += chosen.already_done;
        let proxies = catalog::proxy_paths(&store)?;
        for file in chosen.to_do {
            if file.probe.as_ref().is_some_and(|p| p.video.is_some()) {
                let path = proxies.get(&file.id).map_or(file.path(), |p| p);
                searches.push(Search::Picture(file, path.to_string()));
            }
        }
    }
    drop(store);

    let estimate = searches
        .iter()
        .fold(0.0, |sum, s| sum + cost(s, read, look));
    report.detail("estimate_usd", estimate);
    let what = format!("{} searches, about ${estimate:.2}", searches.len());
    if options.dry_run {
        report.detail("dry_run", true);
        report.detail("would_search", searches.len());
        report.say(format!("would make {what}"));
        return Ok(report);
    }
    if !searches.is_empty() {
        let (reader, looker) = (Asker::new(project, read)?, Asker::new(project, look)?);
        let mut writer = Writer::open(&project.database, &now::now())?;
        eprintln!("{what}");
        let total = searches.len();
        let work = project.root.join("work");
        let search = |search: &Search| match search {
            Search::Sound(_, said) => by_sound(&reader, said),
            Search::Picture(file, path) => by_picture(&looker, &work, file, path),
        };
        let not_tried = run_all(searches, AT_ONCE, search, |search, result| {
            let file = search.file();
            let source = match search {
                Search::Sound(..) => Way::Sound.source(read.name),
                Search::Picture(..) => Way::Picture.source(look.name),
            };
            match result {
                Ok(found) => {
                    save(&mut writer, &file.id, &source, found)?;
                    report.done += 1;
                }
                Err(error) => report
                    .failed
                    .push(Failure::of(&file.id, file.path(), &error)),
            }
            report.progress(total, reader.spent() + looker.spent());
            Ok(())
        })?;
        if report.done > 0 {
            report.run = Some(writer.run().to_string());
        }
        report.finish_paid("searched", reader.spent() + looker.spent(), not_tried);
    }

    let store = Store::open(&project.database)?;
    let no_slate = clips_without_a_slate(&store, &select_clips(&files, &wanted))?;
    list(&mut report, "NO SLATE FOUND IN A CAMERA CLIP", &no_slate);
    list(&mut report, "waiting for a transcript", &waiting);
    report.detail("no_slate", &no_slate);
    report.detail("waiting", &waiting);
    Ok(report)
}

fn already(store: &Store, options: &Options, source: &str) -> Result<HashSet<String>> {
    if options.redo {
        return Ok(HashSet::new());
    }
    annotations::files_with_source(store, Kind::SlateFound, source)
}

fn cost(search: &Search, read: &Model, look: &Model) -> f64 {
    match search {
        Search::Sound(_, said) if said.segments.is_empty() => 0.0,
        Search::Sound(..) => read.cost(PER_TRANSCRIPT),
        Search::Picture(file, _) => {
            let seconds = file.probe.as_ref().map_or(0.0, |p| p.duration_s);
            let sheets = (seconds / picture::EVERY_S / PER_SHEET as f64).ceil() as u64;
            look.cost(Usage {
                input_tokens: 300 + sheets * PER_SHEET_TOKENS,
                output_tokens: 60,
            })
        }
    }
}

type Found = Vec<(f64, f64, SlateFound)>;

fn by_sound(asker: &Asker, said: &Transcript) -> Result<Found> {
    if said.segments.is_empty() {
        return Ok(vec![]);
    }
    let answer = asker.ask(&sound::ask(asker.model, said))?;
    let answer: Value = answer::json(&answer).map_err(|e| anyhow!(e))?;
    sound::finds(answer, said).map_err(|e| anyhow!(e))
}

fn by_picture(asker: &Asker, work: &Path, file: &CatalogFile, path: &str) -> Result<Found> {
    let probe = file.probe.as_ref().context("its details are not known")?;
    let video = probe.video.as_ref().context("it has no picture")?;
    let fps = per_second(&video.fps).context("its frame rate is not known")?;
    let count = video
        .frames
        .unwrap_or((probe.duration_s * fps).floor() as u64);
    let numbers = between(0.0, probe.duration_s, picture::EVERY_S, fps, count);
    ensure!(!numbers.is_empty(), "it has no frames");
    let clip = Clip {
        file_id: &file.id,
        path: Path::new(path),
        fps,
    };
    // All at once, so that the clip is read only once.
    frames(work, &clip, &numbers, Size::Small)?;
    let mut seen = Vec::new();
    for shown in numbers.chunks(picture::AT_A_TIME) {
        let sheets = shown
            .chunks(PER_SHEET)
            .map(|some| sheet_of(work, &clip, some))
            .collect::<Result<Vec<_>>>()?;
        let answer = asker.ask(&picture::ask(asker.model, &sheets))?;
        let answer: Value = answer::json(&answer).map_err(|e| anyhow!(e))?;
        seen.extend(picture::seen(answer, shown).map_err(|e| anyhow!(e))?);
    }
    let step = numbers.get(1).unwrap_or(&1) - numbers[0];
    Ok(picture::finds(seen, step.max(1), fps))
}

fn save(writer: &mut Writer, file: &str, source: &str, found: Found) -> Result<()> {
    let new = |span, value: Value| NewAnnotation {
        file_id: file.into(),
        kind: Kind::SlateFound,
        source: source.into(),
        span,
        value,
    };
    writer.save(|batch| {
        if found.is_empty() {
            annotations::add(batch, &new(None, json!({"none": true})))?;
        }
        for (start, end, value) in &found {
            annotations::add(batch, &new(Some((*start, *end)), json!(value)))?;
        }
        Ok(())
    })
}

fn select_clips<'a>(
    files: &'a [CatalogFile],
    wanted: &crate::processes::catalog::select::Wanted,
) -> Vec<&'a CatalogFile> {
    select(files, wanted, Need::Picture, &HashSet::new()).map_or(vec![], |s| s.to_do)
}

/// Clips that were searched both ways, or have no sound to search, and where neither found a slate. One where a
/// person said so is settled.
fn clips_without_a_slate(store: &Store, clips: &[&CatalogFile]) -> Result<Vec<String>> {
    let mut finds = annotations::of_kind(store, Kind::SlateFound)?;
    let mut without = BTreeSet::new();
    for clip in clips {
        let rows = finds.remove(&clip.id).unwrap_or_default();
        let rows = current(&rows.iter().collect::<Vec<_>>())
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let searched = |way| rows.iter().any(|r| r.way() == Some(way));
        let has_sound = clip.probe.as_ref().is_some_and(|p| !p.audio.is_empty());
        let is_finished = searched(Way::Picture) && (searched(Way::Sound) || !has_sound);
        if is_finished && rows.iter().all(|r| r.start_s.is_none()) {
            without.insert(clip.path().to_string());
        }
    }
    Ok(without.into_iter().collect())
}
