//! `transcribe`: write out the speech in every file with sound (plan §5.5).

use super::io::small_copy;
use super::request::{body, Hints};
use super::response;
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::catalog::select::{select, Need};
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::shapes::Transcript;
use crate::utils::annotations::Kind;
use crate::utils::database::{Store, Writer};
use crate::utils::models::asker::Asker;
use crate::utils::models::table::{Job, Model};
use crate::utils::models::workers::run_all;
use crate::utils::report::{Failure, Report};
use crate::utils::settings::project::Project;
use crate::utils::{ffprobe, now};
use anyhow::{anyhow, Context, Result};
use serde_json::json;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

const AT_ONCE: usize = 12;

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
    let model = Model::named(model, Job::Transcribe).map_err(|e| anyhow!(e))?;
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let done = if options.redo {
        Default::default()
    } else {
        annotations::files_with_source(&store, Kind::Transcript, model.name)?
    };
    let wanted = catalog::wanted(&store, options.path)?;
    let selection = select(&files, &wanted, Need::Sound, &done).map_err(|e| anyhow!(e))?;
    drop(store);

    let length = |file: &&CatalogFile| file.probe.as_ref().map_or(0.0, |p| p.duration_s);
    let seconds: f64 = selection.to_do.iter().map(length).sum();
    let estimate = model.estimate_sound(seconds);
    let mut report = Report::new("transcribe");
    report.skipped = selection.already_done;
    report.detail("model", model.name);
    report.detail("hours", seconds / 3600.0);
    report.detail("estimate_usd", estimate);
    let what = format!(
        "{} files, {:.1} hours of sound, with {}: about ${estimate:.2}",
        selection.to_do.len(),
        seconds / 3600.0,
        model.name
    );
    if options.dry_run {
        report.detail("dry_run", true);
        report.detail("would_send", selection.to_do.len());
        report.say(format!("would send {what}"));
        report.say(format!("already done: {}", report.skipped));
        return Ok(report);
    }
    if selection.to_do.is_empty() {
        report.say(format!("nothing to do; already done: {}", report.skipped));
        return Ok(report);
    }

    ffprobe::check_version()?;
    let asker = Asker::new(project, model)?;
    let hints = Hints {
        languages: &project.settings.film.languages,
        vocabulary: &project.settings.film.vocabulary,
    };
    let mut writer = Writer::open(&project.database, &now::now())?;
    eprintln!("sending {what}");
    let total = selection.to_do.len();
    let drive = Mutex::new(());
    let work = |file: &&CatalogFile| transcribe(&asker, &hints, file, &drive);
    let not_tried = run_all(selection.to_do, AT_ONCE, work, |file, result| {
        match result {
            Ok(transcript) => {
                let new = NewAnnotation {
                    file_id: file.id.clone(),
                    kind: Kind::Transcript,
                    source: model.name.into(),
                    span: None,
                    value: json!(transcript),
                };
                writer.save(|batch| annotations::add(batch, &new))?;
                report.done += 1;
            }
            Err(error) => report
                .failed
                .push(Failure::of(&file.id, file.path(), &error)),
        }
        report.progress(total, asker.spent());
        Ok(())
    })?;

    if report.done > 0 {
        report.run = Some(writer.run().to_string());
    }
    report.finish_paid("transcribed", asker.spent(), not_tried);
    Ok(report)
}

fn transcribe(
    asker: &Asker,
    hints: &Hints,
    file: &CatalogFile,
    drive: &Mutex<()>,
) -> Result<Transcript> {
    let probe = file.probe.as_ref().context("its details are not known")?;
    let folder = tempfile::tempdir()?;
    let small = {
        // A spinning drive is slower reading two files than one after the other.
        let _reading = drive.lock().unwrap_or_else(PoisonError::into_inner);
        small_copy(Path::new(file.path()), probe, folder.path())?
    };
    let Some(small) = small else {
        return Ok(response::no_speech());
    };
    let length = probe.duration_s;
    let answer = asker.ask_about(&small, |uri| body(asker.model, uri, length, hints))?;
    response::transcript(asker.model.style, &answer, length).map_err(|e| anyhow!(e))
}
