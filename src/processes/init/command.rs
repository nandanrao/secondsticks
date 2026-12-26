use crate::utils::report::Report;
use crate::utils::settings::project::Project;
use anyhow::Result;
use std::path::Path;

pub fn run(folder: &Path) -> Result<Report> {
    Project::create(folder)?;
    let mut report = Report::new("init");
    report.done = 1;
    report.say("Created secondsticks.db and secondsticks.yaml.");
    report.say("Fill in secondsticks.yaml, then run `secondsticks scan <folder>`.");
    Ok(report)
}
