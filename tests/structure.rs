//! Keeps the layout honest: pure files stay pure, and processes use each other in one direction only.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Each process, and the others it may use. Those must come earlier, so there are no circles.
const PROCESSES: [(&str, &[&str]); 18] = [
    ("locations", &[]),
    ("proxies", &["locations"]),
    ("catalog", &["locations", "proxies"]),
    ("scan", &["locations", "proxies"]),
    ("days", &["catalog", "proxies"]),
    ("proxy", &["catalog", "locations", "proxies"]),
    ("transcribe", &["catalog"]),
    ("slate_find", &["catalog"]),
    ("slate_read", &["catalog"]),
    ("describe", &["catalog"]),
    ("sync", &["catalog", "days"]),
    ("pair", &["catalog", "sync"]),
    ("takes", &["catalog", "days", "sync"]),
    ("show", &["catalog", "locations", "proxies", "sync"]),
    ("annotate", &["catalog"]),
    ("init", &[]),
    ("undo", &[]),
    ("export", &["catalog", "sync", "takes"]),
];

/// The parts of `utils` that touch the world. In a process, the file's name says so.
const UTILS_IO: [&str; 12] = [
    "utils/annotations/io.rs",
    "utils/database/",
    "utils/ffprobe.rs",
    "utils/fingerprint.rs",
    "utils/models/asker.rs",
    "utils/models/gemini.rs",
    "utils/models/key.rs",
    "utils/models/workers.rs",
    "utils/now.rs",
    "utils/pictures/frames.rs",
    "utils/report.rs",
    "utils/settings/project.rs",
];

/// Shows that a file uses one that does IO.
const IO_NAMES: [&str; 20] = [
    "io",
    "command",
    "database",
    "asker",
    "ffprobe",
    "fingerprint",
    "frames",
    "gemini",
    "key",
    "now",
    "report",
    "project",
    "workers",
    "Store",
    "Writer",
    "Batch",
    "rusqlite",
    "reqwest",
    "tempfile",
    "Project",
];

/// Plain data that an IO file defines, so a pure file may use it.
const PLAIN_DATA: [&str; 1] = ["RunSummary"];

const PURE: &str =
    "#![deny(clippy::disallowed_methods,clippy::disallowed_types,clippy::disallowed_macros)]";

struct Source {
    /// From `src/`, such as `processes/days/clock.rs`.
    path: String,
    text: String,
}

impl Source {
    fn is_io(&self) -> bool {
        let path = &self.path;
        path == "main.rs"
            || path.starts_with("processes/export/")
            || path.ends_with("/io.rs")
            || path.contains("/io/")
            || path.ends_with("/command.rs")
            || UTILS_IO.iter().any(|io| path.starts_with(io))
    }

    /// Only names other files, so there is nothing in it to keep pure.
    fn is_a_list(&self) -> bool {
        let is_list = |l: &str| l.is_empty() || l.starts_with("//!") || l.starts_with("pub mod ");
        self.path.ends_with("mod.rs") && self.text.lines().all(is_list)
    }

    /// The names in each `use`, and in each path written out in full from `crate` or `super`.
    fn used(&self) -> BTreeSet<Vec<String>> {
        let code = self.text.split("#[cfg(test)]").next().unwrap_or_default();
        let code: String = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(|l| ["\n", l.trim_start()])
            .collect();
        let starts = ["\nuse ", "crate::", "super::"];
        starts
            .iter()
            .flat_map(|start| {
                let ends: &[char] = if *start == "\nuse " {
                    &[';']
                } else {
                    &[';', '(', ')', '<', '>', ' ', '\n']
                };
                code.split(start).skip(1).map(move |rest| {
                    let path = rest.split(ends).next().unwrap_or_default();
                    let names = path.split(|c: char| !c.is_alphanumeric() && c != '_');
                    let mut names: Vec<String> = names
                        .filter(|n| !n.is_empty())
                        .map(str::to_string)
                        .collect();
                    names.retain(|n| n != "crate" && n != "super" && n != "self");
                    names
                })
            })
            .collect()
    }
}

fn sources() -> Vec<Source> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut folders = vec![root.clone()];
    let mut found = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path: PathBuf = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs")
                && !path.ends_with("end_to_end.rs")
            {
                found.push(Source {
                    text: fs::read_to_string(&path).unwrap(),
                    path: path.strip_prefix(&root).unwrap().to_str().unwrap().into(),
                });
            }
        }
    }
    found
}

#[test]
fn every_file_that_is_not_named_as_io_is_checked_for_purity() {
    for file in sources().iter().filter(|f| !f.is_io() && !f.is_a_list()) {
        let text: String = file.text.split_whitespace().collect();
        let is_checked = text.replace(",)]", ")]").contains(&PURE.replace(' ', ""));
        assert!(is_checked, "{} must start with {PURE}", file.path);
    }
}

#[test]
fn pure_files_do_not_use_io_files() {
    for file in sources().iter().filter(|f| !f.is_io()) {
        let is_plain = |names: &Vec<String>| {
            names
                .last()
                .is_some_and(|n| PLAIN_DATA.contains(&n.as_str()))
        };
        for names in file.used().iter().filter(|names| !is_plain(names)) {
            let io = names.iter().find(|n| IO_NAMES.contains(&n.as_str()));
            assert!(io.is_none(), "{} is pure, but uses {names:?}", file.path);
        }
    }
}

#[test]
fn utils_never_use_a_process() {
    for file in sources().iter().filter(|f| f.path.starts_with("utils/")) {
        for names in file.used() {
            assert!(
                !names.contains(&"processes".into()),
                "{} uses {names:?}",
                file.path
            );
        }
    }
}

#[test]
fn processes_use_only_the_ones_they_are_allowed() {
    let names = PROCESSES.map(|(name, _)| name);
    for (i, (name, allowed)) in PROCESSES.iter().enumerate() {
        assert!(
            allowed.iter().all(|a| names[..i].contains(a)),
            "{name} uses a later process"
        );
    }
    for file in sources() {
        let Some((process, _)) = file
            .path
            .strip_prefix("processes/")
            .and_then(|p| p.split_once('/'))
        else {
            continue;
        };
        let known = PROCESSES.iter().find(|(name, _)| *name == process);
        let (_, allowed) = known.unwrap_or_else(|| panic!("add {process} to PROCESSES"));
        for used in file
            .used()
            .iter()
            .filter(|u| u.first().is_some_and(|n| n == "processes"))
        {
            // Either `processes::one::…` or `processes::{one, two}`.
            let is_one = file.text.contains(&format!("processes::{}", used[1]));
            let others = if is_one { &used[1..2] } else { &used[1..] };
            for other in others.iter().filter(|o| *o != process) {
                assert!(
                    allowed.contains(&other.as_str()),
                    "{} may not use {other}",
                    file.path
                );
            }
        }
    }
}

#[test]
fn every_end_to_end_file_is_run() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let runner = fs::read_to_string(root.join("tests/commands.rs")).unwrap();
    for (name, _) in PROCESSES {
        let path = format!("src/processes/{name}/end_to_end.rs");
        assert!(
            !root.join(&path).exists() || runner.contains(&path),
            "tests/commands.rs does not run {path}"
        );
    }
}
