//! Which location rows a look at a drive should add (plan §3.3).

use crate::core::drive::{DriveFolder, DriveId, DrivePath};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A file's identity: its quick fingerprint (`core::hash`). Nothing else looks inside it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(String);

impl FileId {
    pub fn new(id: &str) -> Result<Self> {
        if id.is_empty() {
            bail!("a file ID cannot be empty");
        }
        Ok(Self(id.to_string()))
    }

    pub(super) fn from_fingerprint(id: String) -> Self {
        Self(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileRecord {
    pub id: FileId,
    pub size: u64,
}

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Location {
    pub file: FileId,
    pub drive: DriveId,
    pub path: DrivePath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Here,
    Missing,
}

/// One row to add to the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationChange {
    pub location: Location,
    pub presence: Presence,
}

/// What is at a path now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    File(FileId),
    /// Something is there but could not be identified, so nothing can be said about what was there.
    Unreadable,
}

/// Everything found in one folder of one drive. Only build this from a walk that read every folder:
/// whatever it leaves out is recorded as missing.
#[derive(Debug, Clone)]
pub struct Walk {
    drive: DriveId,
    folder: DriveFolder,
    seen: BTreeMap<DrivePath, Seen>,
}

impl Walk {
    pub fn new(
        drive: DriveId,
        folder: DriveFolder,
        seen: BTreeMap<DrivePath, Seen>,
    ) -> Result<Self> {
        if let Some(outside) = seen.keys().find(|p| !folder.contains(p)) {
            bail!("{outside:?} is not inside the folder that was walked, {folder:?}");
        }
        Ok(Self {
            drive,
            folder,
            seen,
        })
    }

    pub fn drive(&self) -> &DriveId {
        &self.drive
    }

    pub fn folder(&self) -> &DriveFolder {
        &self.folder
    }

    pub fn has_unreadable(&self) -> bool {
        self.seen.values().any(|s| *s == Seen::Unreadable)
    }
}

/// The rows to add for one path, given the files the log says are there. Lets a scan save each file
/// as it finishes; `changes_after_walk` then adds only what is left.
pub fn changes_at(
    drive: &DriveId,
    path: &DrivePath,
    seen: &Seen,
    recorded: &BTreeSet<FileId>,
) -> Vec<LocationChange> {
    let Seen::File(found) = seen else {
        return Vec::new();
    };
    let replaced = recorded
        .iter()
        .filter(|id| *id != found)
        .map(|id| change(drive, path, id, Presence::Missing));
    let arrived = (!recorded.contains(found)).then(|| change(drive, path, found, Presence::Here));
    replaced.chain(arrived).collect()
}

/// The rows to add after a complete walk. `current` may hold locations from anywhere: those on
/// another drive or outside the walked folder are ignored, so they are never marked missing.
pub fn changes_after_walk(walk: &Walk, current: &[Location]) -> Vec<LocationChange> {
    let mut recorded: BTreeMap<&DrivePath, BTreeSet<FileId>> = BTreeMap::new();
    for l in current {
        if l.drive == walk.drive && walk.folder.contains(&l.path) {
            recorded.entry(&l.path).or_default().insert(l.file.clone());
        }
    }

    let gone = recorded
        .iter()
        .filter(|(path, _)| !walk.seen.contains_key(**path))
        .flat_map(|(path, files)| {
            files
                .iter()
                .map(|id| change(&walk.drive, path, id, Presence::Missing))
        });
    let nothing = BTreeSet::new();
    let found = walk.seen.iter().flat_map(|(path, seen)| {
        let here = recorded.get(path).unwrap_or(&nothing);
        changes_at(&walk.drive, path, seen, here)
    });
    gone.chain(found).collect()
}

fn change(drive: &DriveId, path: &DrivePath, file: &FileId, presence: Presence) -> LocationChange {
    LocationChange {
        location: Location {
            file: file.clone(),
            drive: drive.clone(),
            path: path.clone(),
        },
        presence,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(n: u8) -> DriveId {
        DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap()
    }

    fn path(p: &str) -> DrivePath {
        DrivePath::new(p).unwrap()
    }

    fn file(id: &str) -> FileId {
        FileId::new(id).unwrap()
    }

    fn at(d: u8, p: &str, id: &str) -> Location {
        Location {
            file: file(id),
            drive: drive(d),
            path: path(p),
        }
    }

    fn walk(d: u8, folder: &str, found: &[(&str, &str)]) -> Walk {
        let seen = found
            .iter()
            .map(|(p, id)| (path(p), Seen::File(file(id))))
            .collect();
        Walk::new(drive(d), DriveFolder::new(folder).unwrap(), seen).unwrap()
    }

    fn rows(changes: Vec<LocationChange>) -> Vec<(String, String, Presence)> {
        changes
            .into_iter()
            .map(|c| {
                (
                    c.location.path.to_string(),
                    c.location.file.to_string(),
                    c.presence,
                )
            })
            .collect()
    }

    fn row(p: &str, id: &str, presence: Presence) -> (String, String, Presence) {
        (p.into(), id.into(), presence)
    }

    use Presence::{Here, Missing};

    #[test]
    fn nothing_changed_adds_nothing() {
        let current = [at(1, "D/A", "a"), at(1, "D/B", "b")];
        let found = walk(1, "D", &[("D/A", "a"), ("D/B", "b")]);
        assert!(changes_after_walk(&found, &current).is_empty());
    }

    #[test]
    fn rename_is_missing_there_and_here_now() {
        let got = changes_after_walk(&walk(1, "", &[("B", "a")]), &[at(1, "A", "a")]);
        assert_eq!(rows(got), [row("A", "a", Missing), row("B", "a", Here)]);
    }

    #[test]
    fn replaced_contents_retire_the_old_file() {
        let got = changes_after_walk(&walk(1, "", &[("A", "new")]), &[at(1, "A", "old")]);
        assert_eq!(rows(got), [row("A", "old", Missing), row("A", "new", Here)]);
    }

    #[test]
    fn other_drives_and_folders_are_left_alone() {
        let current = [
            at(1, "DAY 2/A", "a"),
            at(1, "DAY 21/A", "b"),
            at(2, "DAY 2/A", "a"),
        ];
        let got = changes_after_walk(&walk(1, "DAY 2", &[]), &current);
        assert_eq!(
            got,
            [LocationChange {
                location: at(1, "DAY 2/A", "a"),
                presence: Missing
            }]
        );
    }

    #[test]
    fn same_path_on_another_drive_is_a_new_copy() {
        let got = changes_after_walk(&walk(2, "", &[("A", "a")]), &[at(1, "A", "a")]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].location, at(2, "A", "a"));
        assert_eq!(got[0].presence, Here);
    }

    #[test]
    fn unreadable_file_changes_nothing() {
        let seen = BTreeMap::from([(path("A"), Seen::Unreadable)]);
        let walk = Walk::new(drive(1), DriveFolder::new("").unwrap(), seen).unwrap();
        assert!(changes_after_walk(&walk, &[at(1, "A", "a")]).is_empty());
    }

    #[test]
    fn walk_refuses_a_file_outside_its_folder() {
        let seen = BTreeMap::from([(path("DAY 21/A"), Seen::Unreadable)]);
        assert!(Walk::new(drive(1), DriveFolder::new("DAY 2").unwrap(), seen).is_err());
    }

    #[test]
    fn saving_one_file_early_leaves_only_the_rest() {
        let mut current = vec![at(1, "A", "a")];
        let early = changes_at(
            &drive(1),
            &path("B"),
            &Seen::File(file("a")),
            &BTreeSet::new(),
        );
        assert_eq!(rows(early.clone()), [row("B", "a", Here)]);
        current.push(early[0].location.clone());

        let rest = changes_after_walk(&walk(1, "", &[("B", "a")]), &current);
        assert_eq!(rows(rest), [row("A", "a", Missing)]);
    }
}
