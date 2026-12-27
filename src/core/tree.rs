//! Which file is at which place, as it is and as it should be (plan §2.4). Plain values: nothing here
//! scans or looks at a disk.

use crate::core::drive::{DriveFolder, DriveId, DrivePath};
use crate::core::location::{FileId, FileRecord, Location};
use crate::core::names::{place_key, NameKey};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub drive: DriveId,
    pub path: DrivePath,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} on drive {}", self.path.as_str(), self.drive)
    }
}

/// A file at one place.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Item {
    pub place: Place,
    pub file: FileRecord,
}

/// Files at places, on any number of drives. A place holds one file; a file can be at many places.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree(BTreeMap<Place, FileRecord>);

impl Tree {
    /// `entries` are locations with the size of the file there. Repeats are fine; contradictions are not.
    pub fn new(entries: impl IntoIterator<Item = (Location, u64)>) -> Result<Self> {
        let mut places: BTreeMap<Place, FileRecord> = BTreeMap::new();
        let mut sizes: BTreeMap<FileId, u64> = BTreeMap::new();
        for (Location { file, drive, path }, size) in entries {
            let known = *sizes.entry(file.clone()).or_insert(size);
            if known != size {
                bail!("file {file} is given two sizes, {known} and {size} bytes");
            }
            let place = Place { drive, path };
            match places.get(&place) {
                Some(there) if there.id != file => {
                    bail!("two files are given for {place}: {} and {file}", there.id)
                }
                Some(_) => {}
                None => {
                    places.insert(place, FileRecord { id: file, size });
                }
            }
        }
        Ok(Self(places))
    }

    /// In order of drive and path.
    pub fn items(&self) -> impl Iterator<Item = Item> + '_ {
        self.0.iter().map(|(place, file)| Item {
            place: place.clone(),
            file: file.clone(),
        })
    }
}

/// The folders a wanted tree describes completely. Only files in them may be renamed, and a file in
/// them that is not wanted is a leftover.
#[derive(Debug, Clone)]
pub struct Scope(BTreeMap<DriveId, Vec<NameKey>>);

impl Scope {
    pub fn new(folders: impl IntoIterator<Item = (DriveId, DriveFolder)>) -> Self {
        let mut scope: BTreeMap<DriveId, Vec<NameKey>> = BTreeMap::new();
        for (drive, folder) in folders {
            let key = NameKey::new(folder.as_str());
            scope.entry(drive).or_default().push(key);
        }
        Self(scope)
    }

    pub fn drives(&self) -> impl Iterator<Item = &DriveId> {
        self.0.keys()
    }

    pub fn contains(&self, place: &Place) -> bool {
        self.0.get(&place.drive).is_some_and(|folders| {
            let path = NameKey::new(place.path.as_str());
            folders
                .iter()
                .any(|f| f.as_str().is_empty() || path.folders().any(|above| above == f.as_str()))
        })
    }
}

/// How the folders in `scope` should be.
#[derive(Debug, Clone)]
pub struct Wanted {
    tree: Tree,
    scope: Scope,
}

impl Wanted {
    /// Every place in `tree` must be inside `scope`. A file wanted twice at what a disk sees as one place,
    /// such as a path spelled with both kinds of accent, is wanted there once.
    pub fn new(tree: Tree, scope: Scope) -> Result<Self> {
        if let Some(outside) = tree.0.keys().find(|p| !scope.contains(p)) {
            bail!("{outside} is wanted, but is outside the folders being matched");
        }
        let mut seen = BTreeSet::new();
        let places = tree
            .0
            .into_iter()
            .filter(|(place, file)| {
                seen.insert((place.drive.clone(), place_key(&place.path), file.id.clone()))
            })
            .collect();
        Ok(Self {
            tree: Tree(places),
            scope,
        })
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }
}
