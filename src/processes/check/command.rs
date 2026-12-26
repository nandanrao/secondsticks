//! `check`: list problems (plan §5.9).

use super::problems::{find, KnownDevice, Problem};
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::days;
use crate::utils::database::Store;
use crate::utils::report::Report;
use crate::utils::settings::folders::Place;
use crate::utils::settings::project::Project;
use anyhow::Result;
use std::path::Path;

pub fn run(project: &Project, path: Option<&str>) -> Result<Report> {
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let chosen = match path {
        Some(path) => choose(&store, &files, path)?,
        None => files.iter().collect(),
    };
    let devices: Vec<KnownDevice> = days::io::latest(&store)?
        .into_iter()
        .map(|d| KnownDevice {
            has_offset: d.offset_s.is_some(),
            place: Place {
                day: d.day,
                device: d.device,
            },
            source: d.source,
            value: d.value,
        })
        .collect();
    let found = find(&chosen, &devices, !project.layout.is_empty());

    let mut report = Report::new("check");
    report.done = chosen.len();
    let mut last = "";
    for problem in &found.problems {
        if problem.problem != last {
            last = problem.problem;
            let count = found.problems.iter().filter(|p| p.problem == last).count();
            report.say(format!("{last} ({count}): {}", problem.explanation()));
        }
        report.say(format!("  {}", describe(problem)));
    }
    if found.problems.is_empty() {
        report.say(format!("no problems in {} files", chosen.len()));
    }
    for step in &found.to_do {
        report.say(step.clone());
    }
    report.detail("problems", &found.problems);
    report.detail("to_do", &found.to_do);
    Ok(report)
}

/// The files in a folder, even one that is not connected, or one file.
fn choose<'a>(store: &Store, files: &'a [CatalogFile], path: &str) -> Result<Vec<&'a CatalogFile>> {
    let absolute = std::path::absolute(path)?;
    let folder = absolute.canonicalize().unwrap_or(absolute);
    let is_inside = |file: &&CatalogFile| {
        let mut paths = file.paths.iter().chain([&file.last_path]);
        paths.any(|p| Path::new(p).starts_with(&folder))
    };
    let inside: Vec<&CatalogFile> = files.iter().filter(is_inside).collect();
    if !inside.is_empty() {
        return Ok(inside);
    }
    let id = catalog::find_file(store, path)?;
    Ok(files.iter().filter(|f| f.id == id).collect())
}

fn describe(problem: &Problem) -> String {
    let details = problem
        .details
        .iter()
        .map(|(name, value)| format!("{name}: {value}"));
    problem
        .path
        .iter()
        .cloned()
        .chain(details)
        .collect::<Vec<_>>()
        .join("  ")
}
