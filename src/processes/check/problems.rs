//! What is wrong with the catalog, worked out fresh each time (plan §5.9).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::processes::catalog::file::CatalogFile;
use crate::processes::proxies::rules::Role;
use crate::utils::settings::folders::Place;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    pub problem: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(flatten)]
    pub details: Map<String, Value>,
}

impl Problem {
    fn about(file: &CatalogFile, problem: &'static str, details: Value) -> Problem {
        Problem {
            problem,
            file: Some(file.id.clone()),
            path: Some(file.path().to_string()),
            details: fields(details),
        }
    }

    pub fn explanation(&self) -> &'static str {
        match self.problem {
            "missing" => "not found anywhere",
            "not_probed" => "could not be probed; scan again, or the file may be damaged",
            "variable_frame_rate" => "its frame rate varies, so it cannot be synced or proxied",
            "no_offset" => "this device has a clock, but how far off it is could not be worked out",
            "two_days" => "in the folders of more than one shoot day",
            "no_day" => "in no shoot day's folder",
            _ => "",
        }
    }
}

fn fields(details: Value) -> Map<String, Value> {
    match details {
        Value::Object(fields) => fields,
        _ => Map::new(),
    }
}

/// A saved answer of `days`.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownDevice {
    pub place: Place,
    pub has_offset: bool,
    pub source: String,
    pub value: Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Findings {
    /// Most serious first.
    pub problems: Vec<Problem>,
    /// Steps with work left, one line each.
    pub to_do: Vec<String>,
}

pub fn find(
    files: &[&CatalogFile],
    devices: &[KnownDevice],
    has_folder_patterns: bool,
) -> Findings {
    let here: Vec<&CatalogFile> = files
        .iter()
        .copied()
        .filter(|f| !f.paths.is_empty())
        .collect();
    let dated: Vec<&CatalogFile> = here
        .iter()
        .copied()
        .filter(|f| f.role != Role::Proxy)
        .collect();
    let mut found = Findings::default();

    let missing = files.iter().filter(|f| f.paths.is_empty());
    found
        .problems
        .extend(missing.map(|f| Problem::about(f, "missing", json!({}))));
    let not_probed = here.iter().filter(|f| f.probe.is_none());
    found
        .problems
        .extend(not_probed.map(|f| Problem::about(f, "not_probed", json!({}))));
    found.problems.extend(here.iter().filter_map(|f| {
        let video = f.probe.as_ref()?.video.as_ref()?;
        let details = json!({"fps": video.fps});
        video
            .variable_frame_rate
            .then(|| Problem::about(f, "variable_frame_rate", details))
    }));
    if !has_folder_patterns {
        found
            .to_do
            .push("days: fill in the folder patterns in secondsticks.yaml first".into());
        return found;
    }

    let present: BTreeSet<&Place> = dated.iter().flat_map(|f| &f.places).collect();
    found.problems.extend(
        devices
            .iter()
            .filter(|d| present.contains(&d.place) && !d.has_offset && d.source != "no clock")
            .map(|d| Problem {
                problem: "no_offset",
                file: None,
                path: None,
                details: fields(
                    json!({"day": d.place.day, "device": d.place.device, "votes": d.value}),
                ),
            }),
    );
    for file in &dated {
        let days: BTreeSet<&str> = file.places.iter().map(|p| p.day.as_str()).collect();
        if days.len() > 1 {
            let details = json!({"days": days, "paths": file.paths});
            found
                .problems
                .push(Problem::about(file, "two_days", details));
        }
    }
    let no_day = dated.iter().filter(|f| f.places.is_empty());
    found
        .problems
        .extend(no_day.map(|f| Problem::about(f, "no_day", json!({}))));

    let answered: BTreeSet<&Place> = devices.iter().map(|d| &d.place).collect();
    let waiting = present.difference(&answered).count();
    if waiting > 0 {
        found.to_do.push(format!("days: {waiting} devices to do"));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: &str, days: &[&str]) -> CatalogFile {
        CatalogFile {
            id: id.into(),
            paths: vec![format!("/{id}")],
            last_path: format!("/{id}"),
            probe: None,
            role: Role::Original,
            places: days.iter().map(|d| place(d)).collect(),
        }
    }

    fn place(day: &str) -> Place {
        Place {
            day: day.into(),
            device: "F3".into(),
        }
    }

    fn device(day: &str, has_offset: bool, source: &str) -> KnownDevice {
        KnownDevice {
            place: place(day),
            has_offset,
            source: source.into(),
            value: json!({}),
        }
    }

    fn names(found: &Findings) -> Vec<&str> {
        found.problems.iter().map(|p| p.problem).collect()
    }

    #[test]
    fn lists_the_most_serious_first() {
        let mut gone = file("gone", &[]);
        gone.paths.clear();
        let files = [
            file("a", &["1"]),
            file("b", &["1", "2"]),
            file("c", &[]),
            gone,
        ];
        let devices = [
            device("1", false, "start-time vote"),
            device("2", true, "start-time vote"),
        ];
        let found = find(&files.iter().collect::<Vec<_>>(), &devices, true);
        let expected = [
            "missing",
            "not_probed",
            "not_probed",
            "not_probed",
            "no_offset",
            "two_days",
            "no_day",
        ];
        assert_eq!(names(&found), expected);
        assert!(found.to_do.is_empty());
    }

    #[test]
    fn a_device_with_no_clock_is_not_a_problem() {
        let a = file("a", &["1"]);
        assert_eq!(
            names(&find(&[&a], &[device("1", false, "no clock")], true)),
            ["not_probed"]
        );
    }

    #[test]
    fn a_step_not_run_is_one_line() {
        let files = [file("a", &["1"]), file("b", &["2"])];
        let files: Vec<&CatalogFile> = files.iter().collect();
        assert_eq!(find(&files, &[], true).to_do, ["days: 2 devices to do"]);
        assert_eq!(find(&files, &[], false).to_do.len(), 1);
    }

    #[test]
    fn devices_that_are_no_longer_there_are_forgotten() {
        let a = file("a", &["1"]);
        let devices = [
            device("1", true, "start-time vote"),
            device("9", false, "start-time vote"),
        ];
        assert_eq!(names(&find(&[&a], &devices, true)), ["not_probed"]);
    }
}
