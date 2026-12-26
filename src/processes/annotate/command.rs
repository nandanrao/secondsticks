//! `annotate`: save a correction from a person or an agent (plan §5.11).

use super::merge::merge;
use crate::processes::catalog::io as catalog;
use crate::utils::annotations::io::{self as annotations, NewAnnotation};
use crate::utils::annotations::{current, Annotation, Kind};
use crate::utils::database::{Store, Writer};
use crate::utils::now;
use crate::utils::report::Report;
use crate::utils::settings::project::Project;
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};

pub struct Correction<'a> {
    pub wanted: &'a str,
    pub kind: &'a str,
    pub json: &'a str,
    pub span: Option<(f64, f64)>,
    pub source: &'a str,
    pub dry_run: bool,
}

pub fn run(project: &Project, correction: &Correction) -> Result<Report> {
    let store = Store::open(&project.database)?;
    let id = catalog::find_file(&store, correction.wanted)?;
    let kind = Kind::parse(correction.kind)?;
    let given: Value =
        serde_json::from_str(correction.json).context("the value is not valid JSON")?;
    ensure!(
        given.is_object(),
        "the value must be a JSON object, such as {{\"take\": 4}}"
    );
    if kind == Kind::SlateRead {
        ensure!(
            correction.span.is_some(),
            "a slate correction needs --start and --end"
        );
    }
    let rows = annotations::of_file(&store, &id)?;
    if let Some((start, end)) = correction.span {
        check_span(&rows, start, end)?;
    }

    let of_kind: Vec<&Annotation> = rows.iter().filter(|r| r.kind == kind).collect();
    let corrected: Vec<&Annotation> = current(&of_kind)
        .into_iter()
        .filter(|row| match (correction.span, row.start_s, row.end_s) {
            (Some((start, end)), Some(from), Some(to)) => from <= end && start <= to,
            _ => true,
        })
        .collect();
    let value = match kind {
        // These two are one whole answer, with no fields to keep.
        Kind::SlateFound | Kind::ProxyOf => given,
        _ => merge(&corrected, &given),
    };
    kind.check(&value)?;
    drop(store);

    let mut report = Report::new("annotate");
    report.detail("file", &id);
    report.detail("kind", kind.name());
    report.detail("value", &value);
    if correction.dry_run {
        report.detail("dry_run", true);
        report.say(format!("would save {kind} for {}: {value}", &id[..12]));
        return Ok(report);
    }
    let new = NewAnnotation {
        file_id: id.clone(),
        kind,
        source: correction.source.into(),
        span: correction.span,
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
