//! `slate read`: what each slate says, and when it closes (plan §5.7).

use super::board::{self, Board};
use super::claps::{claps, marking};
use super::closing;
use super::group::{group, Slate};
use super::io::{self, RATE};
use super::spoken::{self, tidy, Said};
use super::unsettled::{unsettled, Known, Reading};
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::catalog::select::{select, Need};
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::shapes::{Probe, SceneTake, SlateRead, Transcript};
use crate::utils::annotations::{current, Annotation, Kind, Way};
use crate::utils::database::{Store, Writer};
use crate::utils::models::answer;
use crate::utils::models::asker::Asker;
use crate::utils::models::table::{Job, Model, Usage};
use crate::utils::models::workers::run_all;
use crate::utils::now;
use crate::utils::pictures::frames::{frames, full_frame, sheet_of, Clip, Size};
use crate::utils::pictures::numbers::per_second;
use crate::utils::pictures::sheet::PER_SHEET;
use crate::utils::report::{list, Failure, Report};
use crate::utils::settings::project::Project;
use anyhow::{anyhow, Context, Result};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const AT_ONCE: usize = 8;
/// Sound this long before and after a slate is searched for the clap.
const AROUND_S: f64 = 3.0;
/// Tokens for the estimate, measured on the first film.
const SPOKEN: Usage = Usage {
    input_tokens: 500,
    output_tokens: 50,
};
const SEEN: Usage = Usage {
    input_tokens: 25_000,
    output_tokens: 150,
};

pub struct Options<'a> {
    pub path: Option<&'a str>,
    /// Without it, both.
    pub by: Option<Way>,
    pub model: Option<&'a str>,
    pub dry_run: bool,
    pub redo: bool,
}

/// One slate, to be read one way.
struct Todo<'a> {
    file: &'a CatalogFile,
    probe: &'a Probe,
    way: Way,
    slate: Slate,
    words: Option<String>,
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
    let chosen = select(&files, &wanted, Need::Either, &HashSet::new())
        .map_err(|e| anyhow!(e))?
        .to_do;
    let finds = annotations::of_kind(&store, Kind::SlateFound)?;
    let readings = annotations::of_kind(&store, Kind::SlateRead)?;
    let transcripts = annotations::latest(&store, Kind::Transcript)?;

    let mut report = Report::new("slate read");
    let mut todo = Vec::new();
    for &file in &chosen {
        let (Some(probe), Some(found)) = (&file.probe, finds.get(&file.id)) else {
            continue;
        };
        let said: Option<Transcript> = transcripts
            .get(&file.id)
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?;
        let done = readings.get(&file.id).map_or(&[][..], |r| r);
        for slate in group(&current(&found.iter().collect::<Vec<_>>())) {
            for (way, name) in [(Way::Sound, read.name), (Way::Picture, look.name)] {
                let can = match way {
                    Way::Sound => !probe.audio.is_empty(),
                    Way::Picture => probe.video.is_some(),
                };
                if !can || options.by.is_some_and(|by| by != way) {
                    continue;
                }
                if !options.redo && is_read(done, &slate, &way.source(name)) {
                    report.skipped += 1;
                    continue;
                }
                let words = said
                    .as_ref()
                    .and_then(|t| spoken::words(t, slate.start_s, slate.end_s));
                todo.push(Todo {
                    file,
                    probe,
                    way,
                    slate: slate.clone(),
                    words,
                });
            }
        }
    }
    drop(store);

    let estimate: f64 = todo
        .iter()
        .map(|t| match t.way {
            Way::Sound => t.words.as_ref().map_or(0.0, |_| read.cost(SPOKEN)),
            Way::Picture => look.cost(SEEN),
        })
        .fold(0.0, |sum: f64, cost: f64| sum + cost);
    report.detail("estimate_usd", estimate);
    let what = format!("{} readings, about ${estimate:.2}", todo.len());
    if options.dry_run {
        report.detail("dry_run", true);
        report.detail("would_read", todo.len());
        report.say(format!("would make {what}"));
        return Ok(report);
    }
    let work = project.root.join("work");
    if !todo.is_empty() {
        let (reader, looker) = (Asker::new(project, read)?, Asker::new(project, look)?);
        let mut writer = Writer::open(&project.database, &now::now())?;
        eprintln!("{what}");
        let total = todo.len();
        let read_one = |todo: &Todo| match todo.way {
            Way::Sound => by_sound(&reader, &work, todo),
            Way::Picture => by_picture(&looker, &work, todo),
        };
        let not_tried = run_all(todo, AT_ONCE, read_one, |todo, result| {
            let file = todo.file;
            match result {
                Ok(slate) => {
                    let model = if todo.way == Way::Sound { read } else { look };
                    let new = NewAnnotation {
                        file_id: file.id.clone(),
                        kind: Kind::SlateRead,
                        source: todo.way.source(model.name),
                        span: Some((todo.slate.start_s, todo.slate.end_s)),
                        value: json!(slate),
                    };
                    writer.save(|batch| annotations::add(batch, &new))?;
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
        report.finish_paid("slates read", reader.spent() + looker.spent(), not_tried);
    }
    tell_unsettled(project, &chosen, &work, &mut report)?;
    Ok(report)
}

/// Whether all the finds behind a slate were already used in a reading of this kind.
fn is_read(done: &[Annotation], slate: &Slate, source: &str) -> bool {
    let used: HashSet<i64> = done
        .iter()
        .filter(|r| r.source == source)
        .filter_map(|r| r.value["finds"].as_array())
        .flatten()
        .filter_map(Value::as_i64)
        .collect();
    slate.finds.iter().all(|f| used.contains(f))
}

fn answer_of<T: DeserializeOwned>(asker: &Asker, question: &Value) -> Result<T> {
    answer::json(&asker.ask(question)?).map_err(|e| anyhow!(e))
}

/// Names a slate's pictures and sound in `work/slates`.
fn name_of(slate: &Slate) -> String {
    format!("{:07.1}", slate.start_s)
}

fn by_sound(asker: &Asker, work: &Path, todo: &Todo) -> Result<SlateRead> {
    let said = match &todo.words {
        Some(words) => answer_of(asker, &spoken::ask(asker.model, words))?,
        None => Said::default(),
    };
    let start = (todo.slate.start_s - AROUND_S).max(0.0);
    let length = todo.slate.end_s + AROUND_S - start;
    let path = Path::new(todo.file.path());
    let sound = io::samples(path, &todo.probe.audio, start, length)?;
    let mut claps = claps(&sound, f64::from(RATE));
    for clap in &mut claps {
        clap.at_s += start;
    }
    let folder = io::folder(work, &todo.file.id);
    io::keep_sound(&folder, &name_of(&todo.slate), path, start, length)?;
    Ok(SlateRead {
        scene: said.scene.as_deref().and_then(tidy),
        take: said.take,
        roll: None,
        closes_s: marking(&claps, todo.slate.end_s),
        text: todo.words.clone(),
        claps: Some(claps),
        upside_down: None,
        finds: todo.slate.finds.clone(),
        confidence: Some(said.confidence.clamp(0.0, 1.0)),
    })
}

fn by_picture(asker: &Asker, work: &Path, todo: &Todo) -> Result<SlateRead> {
    let video = todo.probe.video.as_ref().context("it has no picture")?;
    let fps = per_second(&video.fps).context("its frame rate is not known")?;
    let count = video
        .frames
        .unwrap_or((todo.probe.duration_s * fps).floor() as u64);
    let clip = Clip {
        file_id: &todo.file.id,
        path: Path::new(todo.file.path()),
        fps,
    };
    let shown = frames(
        work,
        &clip,
        &board::frames(&todo.slate, fps, count),
        Size::Full,
    )?;
    let board: Board = answer_of(asker, &board::ask(asker.model, &encoded(&shown)?))?;
    let folder = io::folder(work, &todo.file.id);
    if let Some(middle) = shown.get(shown.len() / 2) {
        io::keep_picture(&folder, &name_of(&todo.slate), middle)?;
    }
    let shut = if board.visible {
        closing_frame(asker, work, &clip, todo, count)?
    } else {
        None
    };
    Ok(SlateRead {
        scene: board.scene.as_deref().and_then(tidy),
        take: board.take,
        roll: board.roll,
        closes_s: shut.map(|n| n as f64 / fps),
        text: board.text,
        claps: None,
        upside_down: Some(board.upside_down),
        finds: todo.slate.finds.clone(),
        confidence: Some(board.confidence.clamp(0.0, 1.0)),
    })
}

fn closing_frame(
    asker: &Asker,
    work: &Path,
    clip: &Clip,
    todo: &Todo,
    count: u64,
) -> Result<Option<u64>> {
    let wrong = |e: String| anyhow!(e);
    let shown = closing::rough_frames(&todo.slate, clip.fps, count);
    frames(work, clip, &shown, Size::Small)?;
    let sheets = shown
        .chunks(PER_SHEET)
        .map(|some| sheet_of(work, clip, some))
        .collect::<Result<Vec<_>>>()?;
    let rough = answer_of(asker, &closing::ask_roughly(asker.model, &sheets))?;
    let near = closing::exact_frames(rough, &shown).map_err(wrong)?;
    if near.is_empty() {
        return Ok(None);
    }
    let pictures = encoded(&frames(work, clip, &near, Size::Full)?)?;
    let pictures: Vec<(u64, String)> = near.iter().copied().zip(pictures).collect();
    let exact = answer_of(asker, &closing::ask_exactly(asker.model, &pictures))?;
    closing::exact(exact, &near).map_err(wrong)
}

fn encoded(paths: &[PathBuf]) -> Result<Vec<String>> {
    paths.iter().map(|p| full_frame(p)).collect()
}

/// Everything still unsettled in the files covered, not only what this run read (plan §5.9).
fn tell_unsettled(
    project: &Project,
    files: &[&CatalogFile],
    work: &Path,
    report: &mut Report,
) -> Result<()> {
    let store = Store::open(&project.database)?;
    let mut readings = annotations::of_kind(&store, Kind::SlateRead)?;
    let labels: BTreeMap<String, SceneTake> = annotations::latest(&store, Kind::SceneTake)?
        .into_iter()
        .map(|(id, value)| Ok((id, serde_json::from_value(value)?)))
        .collect::<Result<_>>()?;
    let (mut all, mut lines) = (Vec::new(), Vec::new());
    for file in files {
        let rows = readings.remove(&file.id).unwrap_or_default();
        let rows = current(&rows.iter().collect::<Vec<_>>())
            .into_iter()
            .map(|row| {
                Ok(Reading {
                    row: row.row,
                    way: row.way(),
                    start_s: row.start_s.unwrap_or(0.0),
                    end_s: row.end_s.unwrap_or(f64::MAX),
                    slate: serde_json::from_value(row.value.clone())?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let video = file.probe.as_ref().and_then(|p| p.video.as_ref());
        let known = Known {
            recorder: labels.get(&file.id),
            scenes: &project.scenes,
            fps: video.and_then(|v| per_second(&v.fps)),
        };
        for found in unsettled(rows, &known) {
            let at = found.at_s[0];
            lines.push(format!(
                "{} at {at:.0} s: {}",
                file.path(),
                found.why.join("; ")
            ));
            all.push(json!({
                "file": file.id,
                "path": file.path(),
                "at_s": found.at_s,
                "why": found.why,
                "rows": found.rows,
                "look_in": io::folder(work, &file.id),
            }));
        }
    }
    list(report, "UNSETTLED SLATES", &lines);
    report.detail("unsettled", all);
    Ok(())
}
