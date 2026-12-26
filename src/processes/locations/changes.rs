//! Working out what happened to files between two scans (plan §3.3, §5.2).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::{Location, LocationEvent};
use anyhow::{bail, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

/// (file ID, path)
pub type At = (String, String);

/// Recorded places inside `folder` that the walk did not find. Places elsewhere are left alone.
pub fn gone(recorded: &[At], folder: &str, found: &HashSet<String>) -> Vec<At> {
    recorded
        .iter()
        .filter(|(_, path)| Path::new(path).starts_with(folder) && !found.contains(path))
        .cloned()
        .collect()
}

/// The folder an unplugged drive leaves behind can be read, and is empty. Nothing in it is missing.
pub fn refuse_an_empty_folder(recorded: &[At], folder: &str, found: usize) -> Result<()> {
    let is_inside = |(_, path): &&At| Path::new(path).starts_with(folder);
    let expected = recorded.iter().filter(is_inside).count();
    if found == 0 && expected > 0 {
        bail!(
            "{folder} has no media in it, but {expected} files were here before. Is the drive connected? \
             Nothing was marked missing. If they really were deleted, scan the folder above it"
        );
    }
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Changes {
    pub new: Vec<String>,
    pub moved: Vec<Move>,
    /// Another copy of a file that is still where it was.
    pub copied: Vec<String>,
    /// Was missing everywhere, and is back.
    pub returned: Vec<String>,
    /// Gone from here, but there is another copy.
    pub copy_removed: Vec<String>,
    /// No longer anywhere.
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Move {
    pub from: String,
    pub to: String,
}

/// Describe a scan. `before` is where every known file was, including files that were nowhere.
pub fn changes(before: &BTreeMap<String, Vec<String>>, added: &[At], removed: &[At]) -> Changes {
    let mut found = Changes::default();
    let ids: BTreeSet<&String> = added.iter().chain(removed).map(|(id, _)| id).collect();
    for id in ids {
        let of = |rows: &[At]| -> Vec<String> {
            rows.iter()
                .filter(|(i, _)| i == id)
                .map(|(_, p)| p.clone())
                .collect()
        };
        let (mut to, from) = (of(added).into_iter(), of(removed));
        let known = before.get(id);

        if known.is_none() {
            found.new.extend(to.next());
        } else if known.is_some_and(Vec::is_empty) {
            found.returned.extend(to.next());
        }
        let mut left = from.into_iter();
        while let Some(old) = left.next() {
            match to.next() {
                Some(new) => found.moved.push(Move { from: old, to: new }),
                None => {
                    let gone: Vec<String> = std::iter::once(old).chain(left.by_ref()).collect();
                    let remaining = known.map_or(0, Vec::len) + of(added).len() - of(removed).len();
                    if remaining == 0 {
                        found.missing.extend(gone);
                    } else {
                        found.copy_removed.extend(gone);
                    }
                }
            }
        }
        found.copied.extend(to);
    }
    found
}

/// Files last seen inside `folder` that are not anywhere now, by the path they had.
pub fn still_missing(
    current: &[Location],
    history: &[LocationEvent],
    folder: &Path,
) -> Vec<String> {
    let here: HashSet<&str> = current.iter().map(|l| l.file_id.as_str()).collect();
    let last: BTreeMap<&str, &str> = history
        .iter()
        .map(|e| (e.file_id.as_str(), e.path.as_str()))
        .collect();
    let mut missing: Vec<String> = last
        .into_iter()
        .filter(|(id, path)| !here.contains(id) && Path::new(path).starts_with(folder))
        .map(|(_, path)| path.to_string())
        .collect();
    missing.sort();
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(rows: &[(&str, &str)]) -> Vec<At> {
        rows.iter()
            .map(|(i, p)| (i.to_string(), p.to_string()))
            .collect()
    }

    fn before(rows: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        rows.iter()
            .map(|(i, p)| (i.to_string(), p.iter().map(|s| s.to_string()).collect()))
            .collect()
    }

    #[test]
    fn only_places_inside_the_folder_can_be_gone() {
        let recorded = at(&[("a", "/d/1/A"), ("b", "/d/1/B"), ("c", "/d/10/C")]);
        let found = HashSet::from(["/d/1/A".to_string()]);
        assert_eq!(gone(&recorded, "/d/1", &found), at(&[("b", "/d/1/B")]));
    }

    #[test]
    fn an_empty_folder_is_refused_only_if_files_were_there() {
        let recorded = at(&[("a", "/d/1/A")]);
        assert!(refuse_an_empty_folder(&recorded, "/d/1", 0).is_err());
        assert!(refuse_an_empty_folder(&recorded, "/d/1", 1).is_ok());
        assert!(refuse_an_empty_folder(&recorded, "/d/2", 0).is_ok());
    }

    #[test]
    fn tells_a_move_from_a_copy_and_a_deletion() {
        let known = before(&[
            ("a", &["/A"]),
            ("b", &["/B"]),
            ("c", &["/C"]),
            ("d", &["/D", "/D2"]),
        ]);
        let added = at(&[("a", "/A2"), ("b", "/B2"), ("n", "/N")]);
        let removed = at(&[("a", "/A"), ("c", "/C"), ("d", "/D2")]);
        let expected = Changes {
            new: vec!["/N".into()],
            moved: vec![Move {
                from: "/A".into(),
                to: "/A2".into(),
            }],
            copied: vec!["/B2".into()],
            returned: vec![],
            copy_removed: vec!["/D2".into()],
            missing: vec!["/C".into()],
        };
        assert_eq!(changes(&known, &added, &removed), expected);
    }

    #[test]
    fn two_new_copies_are_one_new_file_and_a_copy() {
        let found = changes(&before(&[]), &at(&[("a", "/1"), ("a", "/2")]), &[]);
        assert_eq!((found.new.len(), found.copied.len()), (1, 1));
    }

    #[test]
    fn a_file_stays_missing_while_it_is_nowhere() {
        let event = |file: &str, path: &str, missing| LocationEvent {
            file_id: file.into(),
            path: path.into(),
            missing,
            recorded_at: String::new(),
        };
        let history = [
            event("gone", "/d/1/A", false),
            event("gone", "/d/1/A", true),
            event("moved", "/d/1/B", true),
            event("moved", "/e/B", false),
            event("elsewhere", "/e/C", true),
        ];
        let current = [Location {
            file_id: "moved".into(),
            path: "/e/B".into(),
        }];
        let found = still_missing(&current, &history, Path::new("/d"));
        assert_eq!(found, ["/d/1/A"]);
    }

    #[test]
    fn a_missing_file_can_return() {
        let found = changes(&before(&[("a", &[])]), &at(&[("a", "/1")]), &[]);
        assert_eq!(found.returned, ["/1"]);
    }
}
