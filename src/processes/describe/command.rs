//! `describe`: a short description of each camera clip (plan §5.8).

use super::request;
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::catalog::select::{select, Need};
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::Kind;
use crate::utils::database::{Store, Writer};
use crate::utils::models::answer;
use crate::utils::models::asker::Asker;
use crate::utils::models::table::{Job, Model, Usage};
use crate::utils::models::workers::run_all;
use crate::utils::now;
use crate::utils::pictures::frames::{sheet_of, Clip};
use crate::utils::pictures::numbers::per_second;
use crate::utils::report::{Failure, Report};
use crate::utils::settings::project::Project;
use anyhow::{anyhow, Context, Result};
use serde_json::Value;
use std::path::Path;

const AT_ONCE: usize = 8;
/// Tokens for the estimate, measured on the first film.
const PER_CLIP: Usage = Usage {
    input_tokens: 2950,
    output_tokens: 280,
};

pub struct Options<'a> {
    pub path: Option<&'a str>,
    pub model: Option<&'a str>,
    pub dry_run: bool,
    pub redo: bool,
}

pub fn run(project: &Project, options: &Options) -> Result<Report> {
    let model = options.model.unwrap_or(&project.settings.models.look);
    let model = Model::named(model, Job::Look).map_err(|e| anyhow!(e))?;
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let done = if options.redo {
        Default::default()
    } else {
        annotations::files_with_source(&store, Kind::Description, model.name)?
    };
    let wanted = catalog::wanted(&store, options.path)?;
    let chosen = select(&files, &wanted, Need::Picture, &done).map_err(|e| anyhow!(e))?;
    let proxies = catalog::proxy_paths(&store)?;
    drop(store);

    let clips = chosen.to_do;
    let estimate = model.cost(PER_CLIP) * clips.len() as f64;
    let mut report = Report::new("describe");
    report.skipped = chosen.already_done;
    report.detail("estimate_usd", estimate);
    let what = format!("{} clips, about ${estimate:.2}", clips.len());
    if options.dry_run {
        report.detail("dry_run", true);
        report.detail("would_describe", clips.len());
        report.say(format!("would describe {what}"));
        return Ok(report);
    }
    if clips.is_empty() {
        report.say(format!("nothing to do; already done: {}", report.skipped));
        return Ok(report);
    }
    let asker = Asker::new(project, model)?;
    let mut writer = Writer::open(&project.database, &now::now())?;
    eprintln!("{what}");
    let total = clips.len();
    let work = project.root.join("work");
    let one = |file: &&CatalogFile| {
        let path = proxies.get(&file.id).map_or(file.path(), |p| p);
        describe(&asker, &work, file, path)
    };
    let not_tried = run_all(clips, AT_ONCE, one, |file, result| {
        let saved = result.and_then(|value| {
            Kind::Description.check(&value)?;
            Ok(value)
        });
        match saved {
            Ok(value) => {
                let new = NewAnnotation {
                    file_id: file.id.clone(),
                    kind: Kind::Description,
                    source: model.name.into(),
                    span: None,
                    value,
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
    report.finish_paid("described", asker.spent(), not_tried);
    Ok(report)
}

fn describe(asker: &Asker, work: &Path, file: &CatalogFile, path: &str) -> Result<Value> {
    let probe = file.probe.as_ref().context("its details are not known")?;
    let video = probe.video.as_ref().context("it has no picture")?;
    let fps = per_second(&video.fps).context("its frame rate is not known")?;
    let count = video
        .frames
        .unwrap_or((probe.duration_s * fps).floor() as u64);
    let clip = Clip {
        file_id: &file.id,
        path: Path::new(path),
        fps,
    };
    let sheet = sheet_of(work, &clip, &request::frames(probe.duration_s, fps, count))?;
    let answer = asker.ask(&request::ask(asker.model, &sheet))?;
    answer::json(&answer).map_err(|e| anyhow!(e))
}
