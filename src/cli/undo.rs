//! `undo`: lists runs, or takes one back (plan §5.12).

use crate::cli::{now, print_json, Report};
use crate::core::run::RunTime;
use crate::io::project::Project;
use crate::io::store::RunSummary;
use anyhow::Result;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const RECENT: usize = 20;

#[derive(Serialize)]
struct RunJson {
    run: String,
    rows: BTreeMap<String, u64>,
}

#[derive(Serialize)]
struct UndoReport {
    #[serde(flatten)]
    report: Report,
    /// The runs listed, removed, or that `--dry-run` would remove.
    runs: Vec<RunJson>,
    backup: Option<PathBuf>,
}

pub fn run(folder: &Path, run: Option<RunTime>, dry_run: bool, json: bool) -> Result<()> {
    let project = Project::find(folder)?;
    project.settings()?;
    let mut store = project.store()?;

    let Some(run) = run else {
        let runs = store.runs()?;
        if json {
            return print(0, &runs, None);
        }
        if runs.is_empty() {
            println!("nothing to undo");
        }
        for r in runs.iter().take(RECENT) {
            println!("{}   {}", r.run, describe(r));
        }
        if runs.len() > RECENT {
            println!(
                "and {} older runs; --json lists them all",
                runs.len() - RECENT
            );
        }
        return Ok(());
    };

    if dry_run {
        let summary = store.undoable(run)?;
        if json {
            return print(0, &[summary], None);
        }
        println!("would remove {}", describe(&summary));
        return Ok(());
    }

    let (summary, backup) = store.undo(run, now()?, &project.backups())?;
    if json {
        return print(summary.total(), &[summary], Some(backup));
    }
    println!("removed {}", describe(&summary));
    println!("the database as it was: {}", backup.display());
    Ok(())
}

fn print(done: u64, runs: &[RunSummary], backup: Option<PathBuf>) -> Result<()> {
    print_json(&UndoReport {
        report: Report::new("undo", done),
        runs: runs
            .iter()
            .map(|r| RunJson {
                run: r.run.to_string(),
                rows: r.rows.iter().cloned().collect(),
            })
            .collect(),
        backup,
    })
}

fn describe(summary: &RunSummary) -> String {
    let parts: Vec<String> = summary
        .rows
        .iter()
        .map(|(what, count)| match count {
            1 => format!("1 {}", what.trim_end_matches('s')),
            _ => format!("{count} {what}"),
        })
        .collect();
    parts.join(", ")
}
