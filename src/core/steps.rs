//! Puts a plan in an order that never overwrites anything, and checks it against what is known about the
//! target (plan §2.4). Nothing here touches a disk.

use crate::core::drive::{DriveFolder, DriveId, DrivePath};
use crate::core::location::FileRecord;
use crate::core::names::{folders, parked_name, NameKey};
use crate::core::reconcile::{Copy, Plan, Rename};
use crate::core::tree::Place;
use anyhow::{bail, ensure, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// In bytes. Mac disks allow 255 characters, so this many bytes always fits.
const LONGEST_NAME: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A rename to a temporary name in the same folder, to break a circle of files waiting for each
    /// other. A later `Rename` takes it on to where it belongs.
    Park(Move),
    Rename(Move),
    Copy(Copy),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub drive: DriveId,
    pub from: DrivePath,
    pub to: DrivePath,
    pub file: FileRecord,
}

impl Move {
    pub fn from(&self) -> Place {
        self.at(&self.from)
    }

    pub fn to(&self) -> Place {
        self.at(&self.to)
    }

    fn at(&self, path: &DrivePath) -> Place {
        Place {
            drive: self.drive.clone(),
            path: path.clone(),
        }
    }
}

impl Step {
    /// The drive it changes.
    pub fn target(&self) -> &DriveId {
        self.destination().0
    }

    pub fn destination(&self) -> (&DriveId, &DrivePath) {
        match self {
            Self::Park(m) | Self::Rename(m) => (&m.drive, &m.to),
            Self::Copy(c) => (&c.to.drive, &c.to.path),
        }
    }
}

/// Every rename, then every copy. Each destination is free when its turn comes. Between any two steps,
/// comparing again leads to the same end. Refuses a plan with conflicts; leftovers are the caller's concern.
pub fn order(plan: &Plan) -> Result<Vec<Step>> {
    ensure!(
        plan.conflicts.is_empty(),
        "{} conflicts stand in the way of this plan",
        plan.conflicts.len()
    );
    let mut by_drive: BTreeMap<&DriveId, Vec<&Rename>> = BTreeMap::new();
    for r in &plan.renames {
        by_drive.entry(&r.from.drive).or_default().push(r);
    }
    let mut steps = Vec::new();
    for (drive, renames) in by_drive {
        steps.extend(order_renames(&renames, names_used(plan, drive))?);
    }
    steps.extend(plan.copies.iter().cloned().map(Step::Copy));
    Ok(steps)
}

/// The steps of a plan with conflicts, to show what was intended. They cannot be carried out.
pub fn in_any_order(plan: &Plan) -> Vec<Step> {
    let renames = plan.renames.iter().map(|r| {
        Step::Rename(Move {
            drive: r.from.drive.clone(),
            from: r.from.path.clone(),
            to: r.to.clone(),
            file: r.file.clone(),
        })
    });
    let copies = plan.copies.iter().cloned().map(Step::Copy);
    renames.chain(copies).collect()
}

/// Every name on the drive that a temporary one must not take, folders included.
fn names_used(plan: &Plan, drive: &DriveId) -> BTreeSet<NameKey> {
    let items = plan.in_place.iter().chain(&plan.leftovers);
    let places = items
        .map(|i| &i.place)
        .chain(plan.copies.iter().map(|c| &c.to))
        .filter(|p| p.drive == *drive)
        .map(|p| &p.path);
    let renames = plan.renames.iter().filter(|r| r.from.drive == *drive);
    places
        .chain(renames.flat_map(|r| [&r.from.path, &r.to]))
        .flat_map(|path| {
            let above = folders(path.as_str());
            above.chain([path.as_str()]).map(NameKey::new)
        })
        .collect()
}

/// Each rename waits for at most one other: the file at its destination, or the file where one of the
/// destination's folders must be. So the renames form chains, run from the free end, and circles, opened
/// by parking one file.
fn order_renames(renames: &[&Rename], mut used: BTreeSet<NameKey>) -> Result<Vec<Step>> {
    let leaving: BTreeMap<NameKey, usize> = renames
        .iter()
        .enumerate()
        .map(|(i, r)| (NameKey::new(r.from.path.as_str()), i))
        .collect();
    let waits_for: Vec<Option<usize>> = renames
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let to = NameKey::new(r.to.as_str());
            let holder = leaving.get(&to).copied().filter(|holder| *holder != i);
            holder.or_else(|| to.folders().find_map(|f| leaving.get(f).copied()))
        })
        .collect();
    let mut waiting: Vec<Vec<usize>> = vec![Vec::new(); renames.len()];
    for (i, holder) in waits_for.iter().enumerate() {
        if let Some(holder) = holder {
            waiting[*holder].push(i);
        }
    }

    let mut from: Vec<DrivePath> = renames.iter().map(|r| r.from.path.clone()).collect();
    let mut done = vec![false; renames.len()];
    let mut ready: VecDeque<usize> = (0..renames.len())
        .filter(|i| waits_for[*i].is_none())
        .collect();
    let mut steps = Vec::new();
    let step = |i: usize, from: &DrivePath, to: &DrivePath| Move {
        drive: renames[i].from.drive.clone(),
        from: from.clone(),
        to: to.clone(),
        file: renames[i].file.clone(),
    };
    for start in 0..renames.len() {
        loop {
            while let Some(i) = ready.pop_front() {
                steps.push(Step::Rename(step(i, &from[i], &renames[i].to)));
                done[i] = true;
                ready.extend(waiting[i].drain(..));
            }
            if done[start] {
                break;
            }
            let parked = in_circle(start, &waits_for)?;
            let name = temporary_name(&from[parked], &mut used)?;
            steps.push(Step::Park(step(parked, &from[parked], &name)));
            from[parked] = name;
            ready.extend(waiting[parked].drain(..));
        }
    }
    Ok(steps)
}

/// The first rename, in order, of the circle that `start` is in or waits for.
fn in_circle(start: usize, waits_for: &[Option<usize>]) -> Result<usize> {
    let mut seen = BTreeSet::new();
    let mut at = start;
    while seen.insert(at) {
        match waits_for[at] {
            Some(next) => at = next,
            None => bail!("a rename waits for one that is free to go: this is a bug"),
        }
    }
    let (first, mut lowest) = (at, at);
    while let Some(next) = waits_for[at].filter(|next| *next != first) {
        lowest = lowest.min(next);
        at = next;
    }
    Ok(lowest)
}

/// In the same folder and with the same extension, so whatever scan saw the file still sees it.
fn temporary_name(from: &DrivePath, used: &mut BTreeSet<NameKey>) -> Result<DrivePath> {
    let mut number = 1;
    loop {
        let name = parked_name(from.name(), number);
        ensure!(
            name.len() <= LONGEST_NAME,
            "{from:?} has to be renamed for a moment, but its name is too long to add to"
        );
        let path = match from.folder() {
            "" => name,
            folder => format!("{folder}/{name}"),
        };
        if used.insert(NameKey::new(&path)) {
            return DrivePath::new(&path);
        }
        number += 1;
    }
}

/// What is true of a target drive now, besides the files in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveFacts {
    pub drive: DriveId,
    pub free: u64,
    /// Bytes that must still be free at the end.
    pub reserve: u64,
    /// Files the tree does not have, such as files that are not media or could not be read.
    pub other_files: Vec<DrivePath>,
    /// Every folder, including empty ones.
    pub folders: Vec<DriveFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Something is to be written to a drive that nothing is known about.
    NoFacts { drive: DriveId },
    NoSpace {
        drive: DriveId,
        needed: u64,
        free: u64,
        reserve: u64,
    },
    /// `by` is a file outside the tree, at the destination or where one of its folders must be.
    Held { to: Place, by: DrivePath },
    /// A folder is at the destination.
    FolderThere { to: Place, folder: DriveFolder },
}

/// What would stop these steps on the real drives.
pub fn check(steps: &[Step], facts: &[DriveFacts]) -> Vec<Problem> {
    let mut by_drive: BTreeMap<&DriveId, Vec<&Step>> = BTreeMap::new();
    for step in steps {
        by_drive.entry(step.destination().0).or_default().push(step);
    }
    by_drive
        .into_iter()
        .flat_map(
            |(drive, steps)| match facts.iter().find(|f| f.drive == *drive) {
                Some(facts) => check_drive(&steps, facts),
                None => vec![Problem::NoFacts {
                    drive: drive.clone(),
                }],
            },
        )
        .collect()
}

fn check_drive(steps: &[&Step], facts: &DriveFacts) -> Vec<Problem> {
    let needed = steps.iter().fold(0u64, |sum, step| match step {
        Step::Copy(copy) => sum.saturating_add(copy.file.size),
        Step::Park(_) | Step::Rename(_) => sum,
    });
    let mut problems = Vec::new();
    if needed > 0 && needed.saturating_add(facts.reserve) > facts.free {
        problems.push(Problem::NoSpace {
            drive: facts.drive.clone(),
            needed,
            free: facts.free,
            reserve: facts.reserve,
        });
    }
    let files: BTreeMap<NameKey, &DrivePath> = facts
        .other_files
        .iter()
        .map(|p| (NameKey::new(p.as_str()), p))
        .collect();
    let folders: BTreeMap<NameKey, &DriveFolder> = facts
        .folders
        .iter()
        .map(|f| (NameKey::new(f.as_str()), f))
        .collect();
    for (drive, path) in steps.iter().map(|s| s.destination()) {
        let to = || Place {
            drive: drive.clone(),
            path: path.clone(),
        };
        let key = NameKey::new(path.as_str());
        let held = key.folders().chain([key.as_str()]);
        problems.extend(held.filter_map(|k| files.get(k)).map(|by| Problem::Held {
            to: to(),
            by: (*by).clone(),
        }));
        problems.extend(folders.get(&key).map(|folder| Problem::FolderThere {
            to: to(),
            folder: (*folder).clone(),
        }));
    }
    problems
}
