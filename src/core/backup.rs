//! What a backup should look like: the wanted tree, and what may be touched to get there (plan §5.17).
//! The engine it feeds (`core::reconcile`) knows nothing of backups.

use crate::core::copies::{CurrentCopy, Total};
use crate::core::drive::{find_drive, DriveFolder, DriveId, DrivePath, DriveRole, KnownDrive};
use crate::core::ignore::IgnoreList;
use crate::core::location::FileId;
use crate::core::names::{place_key, NameKey};
use crate::core::reconcile::Plan;
use crate::core::settings::Backup;
use crate::core::tree::{Item, Place, Scope, Tree, Wanted};
use anyhow::{bail, ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

/// A folder on a drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub drive: DriveId,
    pub folder: DriveFolder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub from: Spot,
    pub to: Spot,
}

/// A backup from the settings, with its drives looked up. No drive is both read from and written to, so
/// a source can never be inside what may be changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub pairs: Vec<Pair>,
    /// More folders on the targets that files may be moved out of.
    pub also_move_from: Vec<Spot>,
}

impl Layout {
    pub fn new(backup: &Backup, drives: &[KnownDrive]) -> Result<Self> {
        ensure!(!backup.copy.is_empty(), "it has no folders to copy");
        let pair = |p: &crate::core::settings::FolderPair| {
            Ok(Pair {
                from: spot(&p.from, drives)?,
                to: target(&p.to, drives)?,
            })
        };
        let layout = Self {
            pairs: backup.copy.iter().map(pair).collect::<Result<_>>()?,
            also_move_from: backup
                .also_move_from
                .iter()
                .map(|text| target(text, drives))
                .collect::<Result<_>>()?,
        };
        let targets: BTreeSet<&DriveId> = layout.pairs.iter().map(|p| &p.to.drive).collect();
        for pair in &layout.pairs {
            ensure!(
                !targets.contains(&pair.from.drive),
                "drive {} is both copied from and copied to; a source must never be on a target",
                pair.from.drive
            );
        }
        for spot in &layout.also_move_from {
            ensure!(
                targets.contains(&spot.drive),
                "also_move_from names drive {}, which nothing is copied to",
                spot.drive
            );
        }
        Ok(layout)
    }

    /// Every folder that may be changed.
    pub fn scope(&self) -> Scope {
        let spots = self.targets().into_iter();
        Scope::new(spots.map(|s| (s.drive, s.folder)))
    }

    /// The folders of the scope, without those inside another.
    pub fn targets(&self) -> Vec<Spot> {
        outermost(self.pairs.iter().map(|p| &p.to).chain(&self.also_move_from))
    }

    pub fn sources(&self) -> Vec<Spot> {
        outermost(self.pairs.iter().map(|p| &p.from))
    }
}

fn outermost<'a>(spots: impl Iterator<Item = &'a Spot>) -> Vec<Spot> {
    let mut out: Vec<Spot> = Vec::new();
    for spot in spots {
        if out.iter().any(|s| s.covers(spot)) {
            continue;
        }
        out.retain(|s| !spot.covers(s));
        out.push(spot.clone());
    }
    out
}

impl Spot {
    /// As the disk compares names.
    pub fn covers(&self, other: &Self) -> bool {
        let (mine, theirs) = (key(&self.folder), key(&other.folder));
        self.drive == other.drive
            && (mine.as_str().is_empty()
                || mine == theirs
                || theirs.folders().any(|f| f == mine.as_str()))
    }

    /// The rest of the path, if the file is in this folder.
    fn path_inside<'a>(&self, place: &'a Place) -> Option<&'a str> {
        if place.drive != self.drive {
            return None;
        }
        let depth = match self.folder.as_str() {
            "" => return Some(place.path.as_str()),
            folder => folder.split('/').count(),
        };
        let (cut, _) = place.path.as_str().match_indices('/').nth(depth - 1)?;
        let (above, rest) = place.path.as_str().split_at(cut);
        (NameKey::new(above) == key(&self.folder)).then(|| &rest[1..])
    }

    fn join(&self, rest: &str) -> Result<Place> {
        let path = match self.folder.as_str() {
            "" => rest.to_string(),
            folder => format!("{folder}/{rest}"),
        };
        Ok(Place {
            drive: self.drive.clone(),
            path: DrivePath::new(&path)?,
        })
    }
}

fn key(folder: &DriveFolder) -> NameKey {
    NameKey::new(folder.as_str())
}

fn spot(text: &str, drives: &[KnownDrive]) -> Result<Spot> {
    known_spot(text, drives).map(|(spot, _)| spot)
}

fn known_spot(text: &str, drives: &[KnownDrive]) -> Result<(Spot, Option<DriveRole>)> {
    let (name, folder) = split(text)?;
    let known = find_drive(drives, name).with_context(|| format!("in {text:?}"))?;
    let spot = Spot {
        drive: known.drive.id.clone(),
        folder,
    };
    Ok((spot, known.role))
}

fn target(text: &str, drives: &[KnownDrive]) -> Result<Spot> {
    let (spot, role) = known_spot(text, drives)?;
    ensure!(
        role == Some(DriveRole::Backup),
        "{text:?} is on a drive that is not marked as a backup, so nothing may be written there"
    );
    Ok(spot)
}

/// `"BF_1:SHOOT/DAY 1"` is a folder, and `"BF_1:"` the whole drive.
pub fn split(text: &str) -> Result<(&str, DriveFolder)> {
    let (drive, folder) = text
        .split_once(':')
        .filter(|(drive, _)| !drive.is_empty())
        .with_context(|| {
            format!("{text:?} should be a drive, a colon and a folder, like \"BF_1:SHOOT\"")
        })?;
    Ok((drive, DriveFolder::new(folder)?))
}

/// Two different files that would get the same place.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Clash {
    pub to: Place,
    pub first: Place,
    pub second: Place,
}

/// What a layout asks for, given what is cataloged.
#[derive(Debug)]
pub struct Request {
    /// The sources and everything known on the target drives.
    pub current: Tree,
    pub wanted: Wanted,
    /// For each wanted place, where its file is on a source.
    pub origins: BTreeMap<Place, Place>,
    /// One for each entry of the ignore list, in its order.
    pub ignored: Vec<Ignored>,
    pub clashes: Vec<Clash>,
}

/// What one entry of the ignore list keeps out of this backup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ignored {
    pub entry: String,
    pub on_sources: Total,
    /// Of those, the ones whose contents are not in the wanted tree from any other folder.
    pub not_backed_up: Vec<Place>,
    /// Files it fits on the target drives. They stay where they are and are not leftovers.
    pub on_targets: Total,
}

pub fn request(layout: &Layout, copies: &[CurrentCopy], ignore: &IgnoreList) -> Result<Request> {
    let targets: BTreeSet<&DriveId> = layout.pairs.iter().map(|p| &p.to.drive).collect();
    let mut current = Vec::new();
    let mut wanted = Vec::new();
    let mut origins: BTreeMap<Place, Place> = BTreeMap::new();
    let mut taken: BTreeMap<(DriveId, (NameKey, String)), (FileId, Place)> = BTreeMap::new();
    let mut clashes = Vec::new();
    let mut ignored: Vec<Ignored> = ignore
        .entries()
        .map(|entry| Ignored {
            entry: entry.to_string(),
            ..Ignored::default()
        })
        .collect();
    let mut skipped = Vec::new();
    let mut used = BTreeSet::new();
    for copy in copies {
        let from = Place {
            drive: copy.location.drive.clone(),
            path: copy.location.path.clone(),
        };
        let entries = ignore.fitting(&from.drive, &from.path);
        used.extend(entries.iter().copied());
        if targets.contains(&from.drive) {
            for entry in entries {
                ignored[entry].on_targets.add(copy.size);
            }
            current.push((copy.location.clone(), copy.size));
            continue;
        }
        let inside = |p: &Pair| p.from.path_inside(&from).map(|rest| p.to.join(rest));
        let to: Vec<Place> = layout
            .pairs
            .iter()
            .filter_map(inside)
            .collect::<Result<_>>()?;
        if to.is_empty() {
            continue;
        }
        if !entries.is_empty() {
            for entry in &entries {
                ignored[*entry].on_sources.add(copy.size);
            }
            skipped.push((entries, &copy.location.file, from));
            continue;
        }
        current.push((copy.location.clone(), copy.size));
        for to in to {
            let spot = (to.drive.clone(), place_key(&to.path));
            if let Some((file, first)) = taken.get(&spot) {
                if *file != copy.location.file {
                    clashes.push(Clash {
                        to,
                        first: first.clone(),
                        second: from.clone(),
                    });
                }
                continue;
            }
            taken.insert(spot, (copy.location.file.clone(), from.clone()));
            let mut location = copy.location.clone();
            location.drive = to.drive.clone();
            location.path = to.path.clone();
            wanted.push((location, copy.size));
            origins.insert(to, from.clone());
        }
    }
    clashes.sort();
    if let Some(unused) = (0..ignored.len()).find(|i| !used.contains(i)) {
        bail!(
            "in ignore: {:?} fits no cataloged file on any drive. Correct it or take it out",
            ignored[unused].entry
        );
    }
    let backed_up: BTreeSet<&FileId> = taken.values().map(|(file, _)| file).collect();
    for (entries, file, place) in skipped {
        if !backed_up.contains(file) {
            for entry in entries {
                ignored[entry].not_backed_up.push(place.clone());
            }
        }
    }
    Ok(Request {
        current: Tree::new(current)?,
        wanted: Wanted::new(Tree::new(wanted)?, layout.scope())?,
        origins,
        ignored,
        clashes,
    })
}

/// Leftovers that stop a backup, and those the ignore list covers, which stay where they are.
pub fn split_leftovers(plan: &Plan, ignore: &IgnoreList) -> (Vec<Item>, Vec<Item>) {
    let ignored = |i: &Item| ignore.covers(&i.place.drive, &i.place.path);
    plan.leftovers.iter().cloned().partition(|i| !ignored(i))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drive::Drive;
    use crate::core::location::Location;
    use crate::core::reconcile::compare;
    use crate::core::settings::FolderPair;

    fn drives() -> Vec<KnownDrive> {
        let drive = |n: u8, label: &str, role| KnownDrive {
            drive: Drive {
                id: id(n),
                label: label.into(),
                filesystem: "apfs".into(),
                capacity: 1,
            },
            role: Some(role),
            last_full_scan: None,
        };
        vec![
            drive(1, "BF_1", DriveRole::Main),
            drive(2, "BF_2", DriveRole::Main),
            drive(3, "Backup", DriveRole::Backup),
        ]
    }

    fn id(n: u8) -> DriveId {
        DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap()
    }

    fn layout(pairs: &[(&str, &str)], also: &[&str]) -> Result<Layout> {
        let backup = Backup {
            copy: pairs
                .iter()
                .map(|(from, to)| FolderPair {
                    from: from.to_string(),
                    to: to.to_string(),
                })
                .collect(),
            also_move_from: also.iter().map(|s| s.to_string()).collect(),
        };
        Layout::new(&backup, &drives())
    }

    fn copy(n: u8, path: &str, file: &str) -> CurrentCopy {
        CurrentCopy {
            location: Location {
                file: FileId::new(file).unwrap(),
                drive: id(n),
                path: DrivePath::new(path).unwrap(),
            },
            size: 10,
            label: String::new(),
            role: None,
            checked: None,
        }
    }

    fn wanted(request: &Request) -> Vec<String> {
        let items = request.wanted.tree().items();
        items.map(|i| i.place.path.to_string()).collect()
    }

    #[test]
    fn unsafe_layouts_are_refused() {
        for (pairs, also) in [
            (&[][..], &[][..]),
            (&[("BF_1:A", "BF_2:A")], &[]),
            (&[("Backup:A", "Backup:B")], &[]),
            (&[("BF_1:A", "Backup:B")], &["BF_1:OLD"]),
            (&[("BF_1", "Backup:B")], &[]),
            (&[("BF_9:A", "Backup:B")], &[]),
            (&[("BF_1:A/", "Backup:B")], &[]),
            (&[("BF_1:../A", "Backup:B")], &[]),
        ] {
            assert!(layout(pairs, also).is_err(), "{pairs:?} {also:?}");
        }
        layout(&[("BF_1:", "Backup:")], &["Backup:OLD"]).unwrap();
    }

    #[test]
    fn several_sources_share_a_target_and_the_rest_is_not_covered() {
        let pairs = [("BF_1:day 1", "Backup:FILM"), ("BF_2:", "Backup:FILM/two")];
        let layout = layout(&pairs, &[]).unwrap();
        assert_eq!(layout.targets().len(), 1);
        let copies = [
            copy(1, "DAY 1/a.mov", "a"),
            copy(1, "DAY 10/b.mov", "b"),
            copy(1, "DAY 1", "odd"),
            copy(2, "x/Proxies/p.mov", "p"),
            copy(2, "x/c.mov", "c"),
            copy(3, "OTHER/z.mov", "z"),
        ];
        let ignore = IgnoreList::new(&["BF_2:**/proxies".into()], &drives()).unwrap();
        let got = request(&layout, &copies, &ignore).unwrap();
        assert_eq!(wanted(&got), ["FILM/a.mov", "FILM/two/x/c.mov"]);
        assert_eq!((got.ignored[0].on_sources.files, got.clashes.len()), (1, 0));
        let plan = compare(&got.current, &got.wanted, &BTreeSet::new());
        assert_eq!((plan.copies.len(), plan.leftovers.len()), (2, 0));
    }

    #[test]
    fn every_ignored_entry_says_what_is_backed_up_from_nowhere_else() {
        let layout = layout(&[("BF_1:", "Backup:F")], &[]).unwrap();
        let copies = [
            copy(1, "a.mov", "a"),
            copy(1, "TWIN/a.mov", "a"),
            copy(1, "X/b.mov", "b"),
            copy(1, "Y/b.mov", "b"),
            copy(1, "Y/a.mov", "a"),
            copy(2, "Z/c.mov", "c"),
            copy(3, "Y/old.mov", "o"),
        ];
        let list = ["BF_1:TWIN", "BF_1:X", "*:Y", "BF_2:Z"].map(String::from);
        let ignore = IgnoreList::new(&list, &drives()).unwrap();
        let got = request(&layout, &copies, &ignore).unwrap();
        let rows: Vec<_> = got
            .ignored
            .iter()
            .map(|i| {
                (
                    i.on_sources.files,
                    i.not_backed_up.len(),
                    i.on_targets.files,
                )
            })
            .collect();
        assert_eq!(rows, [(1, 0, 0), (1, 1, 0), (2, 1, 1), (0, 0, 0)]);

        let typo = IgnoreList::new(&["BF_1:TWINS".into()], &drives()).unwrap();
        let error = request(&layout, &copies, &typo).unwrap_err().to_string();
        assert!(error.contains("TWINS"), "{error}");
    }

    #[test]
    fn two_files_for_one_place_clash_and_twins_do_not() {
        let layout = layout(&[("BF_1:", "Backup:F"), ("BF_2:", "Backup:F")], &[]).unwrap();
        let copies = [
            copy(1, "a.mov", "a"),
            copy(1, "b.mov", "b"),
            copy(2, "a.mov", "a"),
            copy(2, "b.mov", "other"),
        ];
        let got = request(&layout, &copies, &IgnoreList::default()).unwrap();
        assert_eq!(got.clashes.len(), 1);
        assert_eq!(got.clashes[0].to.path.as_str(), "F/b.mov");
        assert_eq!(wanted(&got), ["F/a.mov", "F/b.mov"]);
    }

    #[test]
    fn files_are_moved_out_of_old_folders_only_when_the_settings_say_so() {
        let copies = [
            copy(1, "a.mov", "a"),
            copy(3, "OLD/x.mov", "a"),
            copy(3, "OLD/junk.mov", "j"),
            copy(3, "OLD/Proxies/p.mov", "p"),
        ];
        let ignore = IgnoreList::new(&["**/Proxies".into()], &drives()).unwrap();
        let plan = |also: &[&str]| {
            let layout = layout(&[("BF_1:", "Backup:BF_1")], also).unwrap();
            let got = request(&layout, &copies, &ignore).unwrap();
            compare(&got.current, &got.wanted, &BTreeSet::new())
        };
        let off = plan(&[]);
        assert_eq!((off.renames.len(), off.copies.len()), (0, 1));
        assert_eq!((off.leftovers.len(), off.outside.len()), (0, 1));
        let on = plan(&["Backup:OLD"]);
        assert_eq!((on.renames.len(), on.copies.len()), (1, 0));
        let (stop, ignored) = split_leftovers(&on, &ignore);
        assert_eq!(stop[0].place.path.as_str(), "OLD/junk.mov");
        assert_eq!((stop.len(), ignored.len()), (1, 1));
    }
}
