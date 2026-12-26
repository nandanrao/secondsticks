//! `annotate`: save an annotation given by a person or an agent (plan §5.11).

use crate::processes::catalog::io as catalog;
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::{Annotation, Kind};
use crate::utils::database::{Store, Writer};
use crate::utils::now;
use crate::utils::report::Report;
use crate::utils::settings::project::Project;
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde_json::{json, Value};

/// What was typed.
pub struct Request<'a> {
    pub wanted: &'a str,
    pub kind: &'a str,
    pub json: &'a str,
    pub span: Option<(f64, f64)>,
    pub source: &'a str,
    pub dry_run: bool,
}

pub fn run(project: &Project, request: &Request) -> Result<Report> {
    let store = Store::open(&project.database)?;
    let id = catalog::find_file(&store, request.wanted)?;
    let kind = Kind::parse(request.kind)?;
    let value: Value = serde_json::from_str(request.json).context("the value is not valid JSON")?;
    kind.check(&value)
        .map_err(|e| anyhow!("{e}. Give every field, as in {}", kind.example()))?;
    if kind == Kind::SlateRead {
        ensure!(request.span.is_some(), "a slate needs --start and --end");
    }
    if let Some((start, end)) = request.span {
        check_span(&annotations::of_file(&store, &id)?, start, end)?;
    }
    drop(store);

    let mut report = Report::new("annotate");
    report.detail("file", &id);
    report.detail("kind", kind.name());
    report.detail("value", &value);
    if request.dry_run {
        report.detail("dry_run", true);
        report.say(format!("would save {kind} for {}: {value}", &id[..12]));
        return Ok(report);
    }
    let new = NewAnnotation {
        file_id: id.clone(),
        kind,
        source: request.source.into(),
        span: request.span,
        value: value.clone(),
    };
    let mut writer = Writer::open(&project.database, &now::now())?;
    let row = writer.save(|batch| annotations::add(batch, &new))?;
    report.run = Some(writer.run().to_string());
    report.done = 1;
    report.detail("row", json!(row));
    report.say(format!(
        "saved {kind} for {} as row {row}: {value}",
        &id[..12]
    ));
    Ok(report)
}

fn check_span(rows: &[Annotation], start: f64, end: f64) -> Result<()> {
    ensure!(
        0.0 <= start && start <= end,
        "--start must come before --end, and neither can be negative"
    );
    let probe = rows.iter().rev().find(|r| r.kind == Kind::Probe);
    let Some(length) = probe.and_then(|r| r.value["duration_s"].as_f64()) else {
        bail!("this file has not been probed, so its length is not known; scan it again");
    };
    ensure!(end <= length, "the file is only {length} s long");
    Ok(())
}
