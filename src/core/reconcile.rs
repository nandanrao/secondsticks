//! Compares a tree with the wanted one and says what would make them match (plan §2.4). Files are matched
//! by identity, never by name.

use crate::core::copies::Total;
use crate::core::drive::{DriveId, DrivePath};
use crate::core::location::{FileId, FileRecord};
use crate::core::names::{decomposed, folders, name_before_parking, place_key, NameKey};
use crate::core::tree::{Item, Place, Tree, Wanted};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// What it takes to make a tree match. Every list is in order of drive and path.
///
/// With `conflicts`, the rest shows what was intended, but it cannot be carried out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// As they are now. The wanted path may spell accents, or the case of folders, differently.
    pub in_place: Vec<Item>,
    pub renames: Vec<Rename>,
    pub copies: Vec<Copy>,
    /// Inside the scope and not wanted. They stay where they are; the caller decides what that means.
    pub leftovers: Vec<Item>,
    /// Files to be copied to a drive that already has them outside the scope.
    pub outside: Vec<Item>,
    pub conflicts: Vec<Conflict>,
}

/// A new path on the same drive.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rename {
    pub from: Place,
    pub to: DrivePath,
    pub file: FileRecord,
    pub change: Change,
}

/// What a rename does to the filename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    /// The file moves to another folder and keeps its filename.
    FolderOnly,
    /// Only capitals and small letters change in the filename. The folder may change too.
    FilenameCase,
    /// The filename changes. The folder may change too.
    Filename,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Copy {
    pub to: Place,
    pub file: FileRecord,
    /// Everywhere the file can be read from once all renames are done. Shared by all copies of one file,
    /// because a small companion file can be at thousands of places.
    pub sources: Arc<[Place]>,
}

/// Why the wanted tree cannot be reached.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Conflict {
    /// `by` is not moving, and is at the wanted path or where one of its folders must be.
    Held { wanted: Item, by: Item },
    /// A folder is at the wanted path. `inside` is a file in it. Folders are never removed, so this is
    /// so even if every file in it is to move away.
    FolderThere { wanted: Item, inside: Item },
    /// Two wanted files that cannot both be on one disk: their paths are the same to it, or one is
    /// where a folder of the other must be.
    WantedClash { first: Item, second: Item },
    /// Two files that could not both be there now if the disk compared names as expected. It tells more
    /// names apart, or what is known about it is out of date.
    CurrentClash { first: Item, second: Item },
    /// The file is nowhere.
    NoSource { wanted: Item },
    /// Full hashes of the file's copies disagree, so none of them can be trusted.
    HashesDisagree {
        file: FileRecord,
        wanted: Vec<Place>,
        existing: Vec<Place>,
    },
}

/// `current` is everything known: the target and every place files can be copied from. `disagreeing` are
/// files whose full hashes have not all agreed.
pub fn compare(current: &Tree, wanted: &Wanted, disagreeing: &BTreeSet<FileId>) -> Plan {
    let now = by_file(current);
    let mut plan = Plan::default();
    let mut needed: Vec<Item> = Vec::new();

    let wanted_files = by_file(wanted.tree());
    for (id, want) in &wanted_files {
        let have = now.get(id).map_or(&[][..], Vec::as_slice);
        if disagreeing.contains(id) {
            plan.conflicts.push(Conflict::HashesDisagree {
                file: want[0].file.clone(),
                wanted: want.iter().map(|i| i.place.clone()).collect(),
                existing: have.iter().map(|i| i.place.clone()).collect(),
            });
        }
    }

    for drive in wanted.scope().drives() {
        let ids = now.keys().chain(wanted_files.keys());
        for id in ids.collect::<BTreeSet<_>>() {
            let have = on_drive(&now, id, drive)
                .filter(|i| wanted.scope().contains(&i.place))
                .collect::<Vec<_>>();
            let want = on_drive(&wanted_files, id, drive).collect::<Vec<_>>();
            if disagreeing.contains(id) && wanted_files.contains_key(id) {
                if want.is_empty() {
                    plan.leftovers.extend(have);
                }
                continue;
            }
            let paired = pair(have, want);
            for (from, to) in paired.pairs {
                match change(&from.place.path, &to.place.path) {
                    None => plan.in_place.push(from),
                    Some(change) => plan.renames.push(Rename {
                        from: from.place,
                        to: to.place.path,
                        file: from.file,
                        change,
                    }),
                }
            }
            plan.leftovers.extend(paired.spare);
            needed.extend(paired.lacking);
        }
    }

    let moved: BTreeMap<&Place, &DrivePath> =
        plan.renames.iter().map(|r| (&r.from, &r.to)).collect();
    let mut sources: BTreeMap<FileId, Arc<[Place]>> = BTreeMap::new();
    let mut reported: BTreeSet<(FileId, DriveId)> = BTreeSet::new();
    for item in needed {
        let have = now.get(&item.file.id).map_or(&[][..], Vec::as_slice);
        if reported.insert((item.file.id.clone(), item.place.drive.clone())) {
            plan.outside.extend(
                have.iter()
                    .filter(|i| i.place.drive == item.place.drive)
                    .filter(|i| !wanted.scope().contains(&i.place))
                    .cloned(),
            );
        }
        let sources = sources.entry(item.file.id.clone()).or_insert_with(|| {
            let after_renames = have.iter().map(|i| match moved.get(&i.place) {
                Some(to) => Place {
                    drive: i.place.drive.clone(),
                    path: (*to).clone(),
                },
                None => i.place.clone(),
            });
            after_renames.collect::<BTreeSet<_>>().into_iter().collect()
        });
        if sources.is_empty() {
            plan.conflicts.push(Conflict::NoSource {
                wanted: item.clone(),
            });
        }
        plan.copies.push(Copy {
            to: item.place,
            file: item.file,
            sources: Arc::clone(sources),
        });
    }

    for drive in wanted.scope().drives() {
        let found = path_conflicts(drive, current, wanted, &plan);
        plan.conflicts.extend(found);
    }
    sort(plan)
}

fn sort(mut plan: Plan) -> Plan {
    plan.in_place.sort();
    plan.renames.sort();
    plan.copies.sort();
    plan.leftovers.sort();
    plan.outside.sort();
    plan.outside.dedup();
    plan.conflicts.sort();
    plan
}

fn by_file(tree: &Tree) -> BTreeMap<FileId, Vec<Item>> {
    let mut files: BTreeMap<FileId, Vec<Item>> = BTreeMap::new();
    for item in tree.items() {
        files.entry(item.file.id.clone()).or_default().push(item);
    }
    files
}

fn on_drive<'a>(
    files: &'a BTreeMap<FileId, Vec<Item>>,
    id: &FileId,
    drive: &'a DriveId,
) -> impl Iterator<Item = Item> + 'a {
    let items = files.get(id).map_or(&[][..], Vec::as_slice);
    items
        .iter()
        .filter(move |i| i.place.drive == *drive)
        .cloned()
}

struct Pairing {
    pairs: Vec<(Item, Item)>,
    /// Places the file is at and need not be.
    spare: Vec<Item>,
    /// Places it must be at beyond those it can be renamed from.
    lacking: Vec<Item>,
}

/// Pairs the places of one file on one drive with where it should be there. Both are in path order.
///
/// A parked file counts as having the name it had before, so a run that stopped is continued with the same
/// pairs.
fn pair(mut have: Vec<Item>, mut want: Vec<Item>) -> Pairing {
    let nearest_first: [fn(&DrivePath) -> String; 6] = [
        |p| {
            format!(
                "{}/{}",
                NameKey::new(p.folder()).as_str(),
                decomposed(p.name())
            )
        },
        |p| NameKey::new(p.as_str()).as_str().to_string(),
        |p| decomposed(name_before_parking(p.name())),
        |p| {
            NameKey::new(name_before_parking(p.name()))
                .as_str()
                .to_string()
        },
        |p| NameKey::new(p.folder()).as_str().to_string(),
        |_| String::new(),
    ];
    have.sort_by_cached_key(|i| before_parking(&i.place.path));
    let mut pairs = Vec::new();
    for likeness in nearest_first {
        let mut wanted: BTreeMap<String, VecDeque<Item>> = BTreeMap::new();
        for item in want {
            let key = likeness(&item.place.path);
            wanted.entry(key).or_default().push_back(item);
        }
        let mut unmatched = Vec::new();
        for item in have {
            let to = wanted
                .get_mut(&likeness(&item.place.path))
                .and_then(VecDeque::pop_front);
            match to {
                Some(to) => pairs.push((item, to)),
                None => unmatched.push(item),
            }
        }
        have = unmatched;
        want = wanted.into_values().flatten().collect();
        want.sort();
    }
    Pairing {
        pairs,
        spare: have,
        lacking: want,
    }
}

fn before_parking(path: &DrivePath) -> String {
    let folder_and_slash = path.as_str().len() - path.name().len();
    let folder = &path.as_str()[..folder_and_slash];
    format!("{folder}{}", name_before_parking(path.name()))
}

/// What a rename would change, or `None` if there is nothing to rename.
fn change(from: &DrivePath, to: &DrivePath) -> Option<Change> {
    if place_key(from) == place_key(to) {
        None
    } else if decomposed(from.name()) == decomposed(to.name()) {
        Some(Change::FolderOnly)
    } else if NameKey::new(from.name()) == NameKey::new(to.name()) {
        Some(Change::FilenameCase)
    } else {
        Some(Change::Filename)
    }
}

fn path_conflicts(drive: &DriveId, current: &Tree, wanted: &Wanted, plan: &Plan) -> Vec<Conflict> {
    let on_drive = |tree: &Tree| -> Vec<Item> {
        let items = tree.items().filter(|i| i.place.drive == *drive);
        items.collect()
    };
    let (current, wanted) = (on_drive(current), on_drive(wanted.tree()));
    let (now, mut conflicts) = Names::read(&current);
    let moving: BTreeSet<&Place> = plan.renames.iter().map(|r| &r.from).collect();
    let in_place: BTreeSet<&Place> = plan.in_place.iter().map(|i| &i.place).collect();

    let mut claimed: BTreeMap<NameKey, &Item> = BTreeMap::new();
    for item in &wanted {
        let key = NameKey::new(item.place.path.as_str());
        if let Some(first) = claimed.get(&key) {
            conflicts.push(Conflict::WantedClash {
                first: (*first).clone(),
                second: item.clone(),
            });
        } else {
            claimed.insert(key, item);
        }
    }
    for (key, item) in &claimed {
        for first in key.folders().filter_map(|above| claimed.get(above)) {
            conflicts.push(Conflict::WantedClash {
                first: (*first).clone(),
                second: (*item).clone(),
            });
        }
        if let Some(inside) = now.folders.get(key).map(|(_, inside)| *inside) {
            conflicts.push(Conflict::FolderThere {
                wanted: (*item).clone(),
                inside: inside.clone(),
            });
        }
        let held = key
            .folders()
            .chain([key.as_str()])
            .filter_map(|k| now.files.get(k))
            .filter(|by| !moving.contains(&by.place) && !in_place.contains(&by.place))
            .filter(|by| by.file != item.file || NameKey::new(by.place.path.as_str()) != *key);
        for by in held {
            conflicts.push(Conflict::Held {
                wanted: (*item).clone(),
                by: (*by).clone(),
            });
        }
    }
    conflicts
}

/// The names on one drive, as the disk compares them.
struct Names<'a> {
    files: BTreeMap<NameKey, &'a Item>,
    /// How each folder is spelled, and a file in it.
    folders: BTreeMap<NameKey, (&'a str, &'a Item)>,
}

impl<'a> Names<'a> {
    fn read(items: &'a [Item]) -> (Self, Vec<Conflict>) {
        let mut files: BTreeMap<NameKey, &Item> = BTreeMap::new();
        let mut above: BTreeMap<NameKey, (&str, &Item)> = BTreeMap::new();
        let mut clashes: BTreeMap<NameKey, Conflict> = BTreeMap::new();
        let clash = |first: &Item, second: &Item| Conflict::CurrentClash {
            first: first.clone(),
            second: second.clone(),
        };
        for item in items {
            let path = item.place.path.as_str();
            let key = NameKey::new(path);
            if let Some(first) = files.get(&key) {
                clashes
                    .entry(key.clone())
                    .or_insert_with(|| clash(first, item));
            }
            files.entry(key).or_insert(item);
            for folder in folders(path) {
                let key = NameKey::new(folder);
                let (spelled, first) = *above.entry(key.clone()).or_insert((folder, item));
                if spelled != folder {
                    clashes.entry(key).or_insert_with(|| clash(first, item));
                }
            }
        }
        for (key, (_, inside)) in &above {
            if let Some(file) = files.get(key) {
                clashes
                    .entry(key.clone())
                    .or_insert_with(|| clash(file, inside));
            }
        }
        let names = Self {
            files,
            folders: above,
        };
        (names, clashes.into_values().collect())
    }
}

/// How much there is of each kind of action, counted in places.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Totals {
    pub in_place: Total,
    pub renames: BTreeMap<Change, Total>,
    pub copies: Total,
    pub leftovers: Total,
}

pub fn totals(plan: &Plan) -> Totals {
    let mut renames: BTreeMap<Change, Total> = BTreeMap::new();
    for r in &plan.renames {
        renames.entry(r.change).or_default().add(r.file.size);
    }
    Totals {
        in_place: total(plan.in_place.iter().map(|i| &i.file)),
        renames,
        copies: total(plan.copies.iter().map(|c| &c.file)),
        leftovers: total(plan.leftovers.iter().map(|i| &i.file)),
    }
}

fn total<'a>(files: impl Iterator<Item = &'a FileRecord>) -> Total {
    let mut total = Total::default();
    for file in files {
        total.add(file.size);
    }
    total
}

#[cfg(test)]
mod simulation;
#[cfg(test)]
mod tests;
