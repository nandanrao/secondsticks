//! One file per command, and what they share: how a result is printed (plan §2.2).

pub mod copies;
pub mod drives;
pub mod init;
mod progress;
pub mod scan;
pub mod undo;
pub mod verify;

use crate::core::run::RunTime;
use anyhow::{Context, Result};
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

/// The `--json` result, in the same shape for every command.
#[derive(Debug, Serialize)]
pub struct Report {
    pub command: &'static str,
    /// The time on every row the command wrote; `null` if it writes none.
    pub run: Option<String>,
    pub done: u64,
    pub skipped: u64,
    pub failed: Vec<Failure>,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    pub file: Option<String>,
    pub path: String,
    pub error: String,
}

impl Report {
    pub fn new(command: &'static str, done: u64) -> Self {
        Self {
            command,
            run: None,
            done,
            skipped: 0,
            failed: Vec::new(),
            cost_usd: 0.0,
        }
    }
}

pub fn print_json(value: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

pub fn now() -> Result<RunTime> {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("the computer's clock is set before 1970")?;
    RunTime::from_millis(i64::try_from(since.as_millis())?)
}

/// Prints rows in columns; those listed in `right` are lined up on the right.
fn print_table(rows: &[Vec<String>], right: &[usize]) {
    for line in table_lines(rows, right) {
        println!("{line}");
    }
}

fn table_lines(rows: &[Vec<String>], right: &[usize]) -> Vec<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |i: usize| {
        let cells = rows.iter().filter_map(|r| r.get(i));
        cells.map(|c| c.chars().count()).max().unwrap_or(0)
    };
    let widths: Vec<usize> = (0..columns).map(width).collect();
    rows.iter()
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .enumerate()
                .map(|(i, cell)| match (right.contains(&i), widths[i]) {
                    (true, w) => format!("{cell:>w$}"),
                    (false, w) => format!("{cell:<w$}"),
                })
                .collect();
            cells.join("  ").trim_end().to_string()
        })
        .collect()
}
