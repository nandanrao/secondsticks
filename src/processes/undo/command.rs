//! `undo`: list recent runs, or take one back (plan §5.12).

use crate::utils::database::{Store, Writer};
use crate::utils::now;
use crate::utils::report::Report;
use crate::utils::settings::project::Project;
use anyhow::{Context, Result};
use serde_json::json;

const RECENT: usize = 20;

pub fn list(project: &Project) -> Result<Report> {
    let runs = Store::open(&project.database)?.runs()?;
    let mut report = Report::new("undo");
    if runs.is_empty() {
        report.say("nothing to undo");
    }
    for run in runs.iter().take(RECENT) {
        report.say(format!(
            "{}   {:<12} {}",
            run.run,
            run.command(),
            run.contents()
        ));
    }
    let listed = runs.iter().take(RECENT);
    let listed = listed.map(
        |r| json!({"run": r.run, "command": r.command(), "saved": r.contents(), "rows": r.rows()}),
    );
    report.detail("runs", listed.collect::<Vec<_>>());
    Ok(report)
}

pub fn run(project: &Project, run: &str, dry_run: bool) -> Result<Report> {
    let mut report = Report::new("undo");
    let runs = Store::open(&project.database)?.runs()?;
    let summary = runs
        .iter()
        .find(|r| r.run == run)
        .with_context(|| format!("no run {run}; `secondsticks undo` lists them"))?;
    report.detail("undone", run);
    report.detail("rows", summary.rows());
    if dry_run {
        let depending = Store::open(&project.database)?.runs_depending_on(run)?;
        report.detail("dry_run", true);
        report.detail("undo_first", &depending);
        report.say(format!(
            "would remove {} ({})",
            summary.contents(),
            summary.command()
        ));
        for later in depending.iter().rev() {
            report.say(format!("undo this first: {later}"));
        }
        return Ok(report);
    }
    let copy = Writer::open(&project.database, &now::now())?.undo(run)?;
    report.done = 1;
    report.detail("copy", &copy);
    report.say(format!(
        "removed {} ({})",
        summary.contents(),
        summary.command()
    ));
    report.say(format!("the database as it was: {}", copy.display()));
    Ok(report)
}
