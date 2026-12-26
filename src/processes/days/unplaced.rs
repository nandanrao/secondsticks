//! Files whose folders do not say one shoot day.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::processes::catalog::file::CatalogFile;
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Unplaced {
    /// In no shoot day's folder, by path.
    pub no_day: Vec<String>,
    /// In the folders of more than one.
    pub several_days: Vec<SeveralDays>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct SeveralDays {
    pub days: BTreeSet<String>,
    pub paths: Vec<String>,
}

/// Missing files are left out: `scan` reports those.
pub fn unplaced<'a>(files: impl IntoIterator<Item = &'a CatalogFile>) -> Unplaced {
    let mut found = Unplaced::default();
    for file in files.into_iter().filter(|f| !f.paths.is_empty()) {
        let days: BTreeSet<String> = file.places.iter().map(|p| p.day.clone()).collect();
        match days.len() {
            0 => found.no_day.push(file.path().to_string()),
            1 => {}
            _ => found.several_days.push(SeveralDays {
                days,
                paths: file.paths.clone(),
            }),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::proxies::rules::Role;
    use crate::utils::settings::folders::Place;

    fn file(path: &str, days: &[&str]) -> CatalogFile {
        CatalogFile {
            id: path.into(),
            paths: vec![path.into()],
            last_path: path.into(),
            probe: None,
            role: Role::Original,
            places: days
                .iter()
                .map(|day| Place {
                    day: day.to_string(),
                    device: "F3".into(),
                })
                .collect(),
        }
    }

    #[test]
    fn finds_files_in_no_day_or_several() {
        let mut gone = file("/gone", &[]);
        gone.paths.clear();
        let files = [
            file("/a", &["1"]),
            file("/b", &["1", "2"]),
            file("/c", &[]),
            gone,
        ];
        let found = unplaced(&files);
        assert_eq!(found.no_day, ["/c"]);
        assert_eq!(found.several_days.len(), 1);
        assert_eq!(found.several_days[0].paths, ["/b"]);
    }
}
