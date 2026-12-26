//! `transcribe`: write out the speech in every file with sound (plan §5.5).

use super::io::gemini::Gemini;
use super::io::key;
use super::io::workers::{transcribe_all, Asker, Done, Job};
use super::models::Model;
use super::request::Hints;
use super::select::{select, Wanted};
use crate::processes::catalog::io as catalog;
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::Kind;
use crate::utils::database::{Store, Writer};
use crate::utils::report::{Failure, Report};
use crate::utils::settings::project::Project;
use crate::utils::{ffprobe, now};
use anyhow::{anyhow, Context, Result};
use serde_json::json;
use std::path::Path;

pub struct Options<'a> {
    /// A folder or one file. Without it, the whole film.
    pub path: Option<&'a str>,
    /// Instead of the one in the settings.
    pub model: Option<&'a str>,
    pub dry_run: bool,
    pub redo: bool,
}

pub fn run(project: &Project, options: &Options) -> Result<Report> {
    let model = options.model.unwrap_or(&project.settings.models.transcribe);
    let model = Model::named(model).map_err(|e| anyhow!(e))?;
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let folder = options.path.and_then(existing_folder);
    let found;
    let wanted = match (options.path, &folder) {
        (None, _) => Wanted::WholeFilm,
        (Some(_), Some(folder)) => Wanted::Folder(folder),
        (Some(path), None) => {
            found = catalog::find_file(&store, path)?;
            Wanted::File(&found)
        }
    };
    let done = if options.redo {
        Default::default()
    } else {
        annotations::files_with_source(&store, Kind::Transcript, model.name)?
    };
    let selection = select(&files, &wanted, &done).map_err(|e| anyhow!(e))?;
    let jobs: Vec<Job> = selection
        .to_do
        .iter()
        .filter_map(|file| {
            Some(Job {
                file_id: &file.id,
                path: file.path(),
                probe: file.probe.as_ref()?,
            })
        })
        .collect();
    drop(store);

    let seconds: f64 = jobs.iter().map(|j| j.probe.duration_s).sum();
    let estimate = model.estimate(seconds);
    let mut report = Report::new("transcribe");
    report.skipped = selection.already_done;
    report.detail("model", model.name);
    report.detail("hours", seconds / 3600.0);
    report.detail("estimate_usd", estimate);
    let what = format!(
        "{} files, {:.1} hours of sound, with {}: about ${estimate:.2}",
        jobs.len(),
        seconds / 3600.0,
        model.name
    );
    if options.dry_run {
        report.detail("dry_run", true);
        report.detail("would_send", jobs.len());
        report.say(format!("would send {what}"));
        report.say(format!("already done: {}", report.skipped));
        return Ok(report);
    }
    if jobs.is_empty() {
        report.say(format!("nothing to do; already done: {}", report.skipped));
        return Ok(report);
    }

    ffprobe::check_version()?;
    let root = project.database.parent().context("no project folder")?;
    let asker = Asker {
        gemini: Gemini::new(&key::gemini(root)?)?,
        model,
        hints: Hints {
            languages: &project.settings.film.languages,
            vocabulary: &project.settings.film.vocabulary,
        },
    };
    asker.gemini.check(model.id())?;
    let mut writer = Writer::open(&project.database, &now::now())?;
    eprintln!("sending {what}");
    let total = jobs.len();
    let not_tried = transcribe_all(&asker, jobs, |done| {
        save(&mut writer, model, done, &mut report)?;
        let finished = report.done + report.failed.len();
        if finished % 25 == 0 {
            eprintln!("{finished}/{total} files, ${:.2}", report.cost_usd);
        }
        Ok(())
    })?;

    if report.done > 0 {
        report.run = Some(writer.run().to_string());
    }
    report.detail("not_tried", not_tried);
    report.say(format!(
        "{} transcribed, {} already done, {} failed, ${:.2}",
        report.done,
        report.skipped,
        report.failed.len(),
        report.cost_usd
    ));
    if not_tried > 0 {
        report.say(format!(
            "STOPPED EARLY, because Google refused the account: {not_tried} files not tried"
        ));
    }
    Ok(report)
}

fn existing_folder(path: &str) -> Option<std::path::PathBuf> {
    let path = Path::new(path);
    path.is_dir().then(|| path.canonicalize().ok()).flatten()
}

fn save(writer: &mut Writer, model: &Model, done: Done, report: &mut Report) -> Result<()> {
    let seconds = done.job.probe.duration_s;
    match (&done.result, done.usage) {
        (_, Some(usage)) => report.cost_usd += model.cost(usage),
        (Ok(_), None) => report.cost_usd += model.estimate(seconds),
        (Err(_), None) => {}
    }
    match done.result {
        Ok(transcript) => {
            let new = NewAnnotation {
                file_id: done.job.file_id.into(),
                kind: Kind::Transcript,
                source: model.name.into(),
                span: None,
                value: json!(transcript),
            };
            writer.save(|batch| annotations::add(batch, &new))?;
            report.done += 1;
        }
        Err(error) => report.failed.push(Failure {
            file: Some(done.job.file_id.into()),
            path: Some(done.job.path.into()),
            error: format!("{error:#}"),
        }),
    }
    Ok(())
}
