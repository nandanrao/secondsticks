//! Which file a person means.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::processes::locations::{Location, LocationEvent};
use anyhow::{bail, ensure, Result};
use std::collections::BTreeSet;
use std::path::Path;

/// Find one file by its path now or earlier, the end of its path, or the start of its ID. `full_path` is
/// `wanted` as a full path.
pub fn find(
    wanted: &str,
    full_path: &Path,
    current: &[Location],
    history: &[LocationEvent],
) -> Result<String> {
    if let Some(here) = current.iter().find(|l| Path::new(&l.path) == full_path) {
        return Ok(here.file_id.clone());
    }
    let mut newest_first = history.iter().rev();
    if let Some(event) = newest_first.find(|e| Path::new(&e.path) == full_path) {
        return Ok(event.file_id.clone());
    }

    let is_id = wanted.len() >= 4 && wanted.chars().all(|c| c.is_ascii_hexdigit());
    let by_id = history
        .iter()
        .map(|e| e.file_id.clone())
        .filter(|id| is_id && id.starts_with(wanted));
    let mut matches: BTreeSet<String> = by_id.collect();
    if matches.is_empty() {
        let ends_so = |path: &str| Path::new(path).ends_with(wanted);
        matches = current
            .iter()
            .filter(|l| ends_so(&l.path))
            .map(|l| l.file_id.clone())
            .collect();
        if matches.is_empty() {
            matches = history
                .iter()
                .filter(|e| ends_so(&e.path))
                .map(|e| e.file_id.clone())
                .collect();
        }
    }
    ensure!(
        !matches.is_empty(),
        "no file in the catalog matches {wanted}"
    );
    if matches.len() > 1 {
        let list: Vec<String> = matches
            .iter()
            .map(|id| {
                let last = history.iter().rev().find(|e| e.file_id == *id);
                format!("{}  {}", &id[..12], last.map_or("", |e| &e.path))
            })
            .collect();
        bail!("{wanted} matches several files:\n  {}", list.join("\n  "));
    }
    Ok(matches.pop_first().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(wanted: &str) -> Result<String> {
        let history = [
            ("aaaa1111aaaa1111", "/d/1/old.wav", false),
            ("aaaa1111aaaa1111", "/d/1/old.wav", true),
            ("aaaa1111aaaa1111", "/d/1/new.wav", false),
            ("bbbb2222bbbb2222", "/d/2/new.wav", false),
        ]
        .map(|(file, path, missing)| LocationEvent {
            file_id: file.into(),
            path: path.into(),
            missing,
            recorded_at: String::new(),
        });
        let current = [&history[2], &history[3]].map(|e| Location {
            file_id: e.file_id.clone(),
            path: e.path.clone(),
        });
        find(wanted, Path::new(wanted), &current, &history)
    }

    #[test]
    fn finds_a_file_by_path_old_path_ending_or_id() {
        for wanted in [
            "/d/1/new.wav",
            "/d/1/old.wav",
            "1/new.wav",
            "old.wav",
            "aaaa",
        ] {
            assert_eq!(found(wanted).unwrap(), "aaaa1111aaaa1111", "{wanted}");
        }
    }

    #[test]
    fn refuses_to_guess() {
        let error = found("new.wav").unwrap_err().to_string();
        assert!(
            error.contains("/d/1/new.wav") && error.contains("/d/2/new.wav"),
            "{error}"
        );
        assert!(found("nothing.wav").is_err());
        assert!(found("aaa").is_err(), "too short for an ID");
    }
}
