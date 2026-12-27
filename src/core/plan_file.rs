//! The file a person approves: every action of a plan, and what stands in its way (plan §2.4, §5.17).

use crate::core::copies::Total;
use crate::core::drive::{DriveId, DrivePath, KnownDrive};
use crate::core::location::{FileId, FileRecord};
use crate::core::names::{decomposed, name_before_parking, place_key};
use crate::core::reconcile::Copy;
use crate::core::steps::{Move, Step};
use crate::core::tree::Place;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const FORMAT: u32 = 1;

/// Files are written as a drive's name, a colon and a path, like `BF_1:SHOOT/A.MOV`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanFile {
    format: u32,
    /// BLAKE3 of the rest, so that a file that was cut short or edited is noticed.
    digest: String,
    pub backup: String,
    drives: DriveNames,
    pub folders: Vec<String>,
    /// With any of these, the plan cannot be applied.
    pub conflicts: Vec<String>,
    /// The same goes for files on the target that nothing wants.
    pub leftovers: Vec<String>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    action: Kind,
    from: String,
    to: String,
    size: u64,
    file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// To a temporary name for a moment, because files swap places. A later action takes it on.
    Park,
    /// To another folder, keeping the filename.
    Move,
    /// The filename changes. The folder may change too.
    Rename,
    Copy,
}

/// What a person calls each drive: its name, or its UUID where that is not clear.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DriveNames(BTreeMap<String, String>);

impl DriveNames {
    pub fn new(drives: &[KnownDrive]) -> Self {
        let name = |d: &KnownDrive| {
            let label = &d.drive.label;
            let same = drives.iter().filter(|o| o.drive.label == *label).count();
            match same > 1 || label.is_empty() || label.contains(':') {
                true => d.drive.id.to_string(),
                false => label.clone(),
            }
        };
        let names = drives.iter().map(|d| (name(d), d.drive.id.to_string()));
        Self(names.collect())
    }

    pub fn name<'a>(&'a self, id: &'a DriveId) -> &'a str {
        let known = self.0.iter().find(|(_, known)| *known == id.as_str());
        known.map_or(id.as_str(), |(name, _)| name)
    }

    pub fn show(&self, place: &Place) -> String {
        format!("{}:{}", self.name(&place.drive), place.path)
    }

    fn read(&self, text: &str) -> Result<Place> {
        let (name, path) = text
            .split_once(':')
            .with_context(|| format!("{text:?} has no drive"))?;
        let id = self
            .0
            .get(name)
            .with_context(|| format!("{name:?} is not in the list of drives"))?;
        Ok(Place {
            drive: DriveId::new(id)?,
            path: DrivePath::new(path)?,
        })
    }
}

/// What a plan file says besides its actions.
pub struct Header {
    pub backup: String,
    pub drives: DriveNames,
    pub folders: Vec<String>,
    pub conflicts: Vec<String>,
    pub leftovers: Vec<String>,
}

impl PlanFile {
    /// `origins` says where to read the file for each copied place.
    pub fn new(header: Header, steps: &[Step], origins: &BTreeMap<Place, Place>) -> Result<Self> {
        let names = &header.drives;
        let action = |step: &Step| {
            let (kind, from, to, file) = match step {
                Step::Park(m) => (Kind::Park, m.from(), m.to(), &m.file),
                Step::Rename(m) => (kind_of(m), m.from(), m.to(), &m.file),
                Step::Copy(c) => {
                    let from = origins.get(&c.to);
                    let from = from.with_context(|| format!("no source for {}", c.to))?;
                    (Kind::Copy, from.clone(), c.to.clone(), &c.file)
                }
            };
            Ok(Action {
                action: kind,
                from: names.show(&from),
                to: names.show(&to),
                size: file.size,
                file: file.id.to_string(),
            })
        };
        let actions = steps.iter().map(action).collect::<Result<_>>()?;
        let mut file = Self {
            format: FORMAT,
            digest: String::new(),
            backup: header.backup,
            drives: header.drives,
            folders: header.folders,
            conflicts: header.conflicts,
            leftovers: header.leftovers,
            actions,
        };
        file.digest = file.true_digest()?;
        Ok(file)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let file: Self = serde_json::from_str(text).context("this is not a complete plan file")?;
        ensure!(
            file.format == FORMAT,
            "this plan was made by another version of secondsticks; make a new one"
        );
        ensure!(
            file.digest == file.true_digest()?,
            "this plan was changed after it was made; make a new one"
        );
        Ok(file)
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn names(&self) -> &DriveNames {
        &self.drives
    }

    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }

    pub fn can_be_applied(&self) -> bool {
        self.conflicts.is_empty() && self.leftovers.is_empty()
    }

    fn true_digest(&self) -> Result<String> {
        let rest = Self {
            digest: String::new(),
            ..self.clone()
        };
        let text = serde_json::to_vec(&rest)?;
        Ok(blake3::hash(&text).to_hex().to_string())
    }

    /// The actions, in order. No drive is both copied from and changed.
    pub fn steps(&self) -> Result<Vec<Step>> {
        let steps: Vec<Step> = self
            .actions
            .iter()
            .map(|a| a.step(&self.drives))
            .collect::<Result<_>>()?;
        let changed: BTreeSet<&DriveId> = steps.iter().map(Step::target).collect();
        for step in &steps {
            if let Step::Copy(c) = step {
                let mut from = c.sources.iter();
                ensure!(
                    from.all(|s| !changed.contains(&s.drive)),
                    "this plan copies from a drive that it also changes"
                );
            }
        }
        Ok(steps)
    }
}

impl Action {
    fn step(&self, names: &DriveNames) -> Result<Step> {
        let (from, to) = (names.read(&self.from)?, names.read(&self.to)?);
        let file = FileRecord {
            id: FileId::new(&self.file)?,
            size: self.size,
        };
        if self.action == Kind::Copy {
            let sources = [from].into();
            return Ok(Step::Copy(Copy { to, file, sources }));
        }
        ensure!(from.drive == to.drive, "{} is on another drive", self.to);
        let step = Move {
            drive: from.drive,
            from: from.path,
            to: to.path,
            file,
        };
        Ok(match self.action {
            Kind::Park => Step::Park(step),
            _ => Step::Rename(step),
        })
    }
}

fn kind_of(m: &Move) -> Kind {
    match decomposed(name_before_parking(m.from.name())) == decomposed(m.to.name()) {
        true => Kind::Move,
        false => Kind::Rename,
    }
}

/// How much there is of each kind. A parked file is counted once, where it ends up.
pub fn totals(steps: &[Step]) -> BTreeMap<Kind, Total> {
    let mut totals: BTreeMap<Kind, Total> = BTreeMap::new();
    for step in steps {
        let (kind, size) = match step {
            Step::Park(_) => continue,
            Step::Rename(m) => (kind_of(m), m.file.size),
            Step::Copy(c) => (Kind::Copy, c.file.size),
        };
        totals.entry(kind).or_default().add(size);
    }
    totals
}

/// The steps not done yet. `is_there` says whether a file is at a place now.
///
/// A step is done when its file is where it takes it, or when a later step has taken the file on from
/// there. What is not clear counts as not done: doing it checks the drive first.
pub fn not_done(steps: Vec<Step>, is_there: impl Fn(&Place, &FileRecord) -> bool) -> Vec<Step> {
    let mut taken_on = BTreeSet::new();
    let mut left = Vec::new();
    for step in steps.into_iter().rev() {
        let done = match &step {
            Step::Copy(c) => is_there(&c.to, &c.file),
            Step::Park(m) | Step::Rename(m) => {
                let spot = |path| (m.drive.clone(), place_key(path), m.file.id.clone());
                let arrived = is_there(&m.to(), &m.file) || taken_on.contains(&spot(&m.to));
                let done = arrived && !is_there(&m.from(), &m.file);
                if done {
                    taken_on.insert(spot(&m.from));
                }
                done
            }
        };
        if !done {
            left.push(step);
        }
    }
    left.reverse();
    left
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drive::Drive;

    fn id(n: u8) -> DriveId {
        DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap()
    }

    fn place(n: u8, path: &str) -> Place {
        Place {
            drive: id(n),
            path: DrivePath::new(path).unwrap(),
        }
    }

    fn file(id: &str) -> FileRecord {
        FileRecord {
            id: FileId::new(id).unwrap(),
            size: 1,
        }
    }

    fn step(from: &str, to: &str, id: &str) -> Move {
        Move {
            drive: place(9, "x").drive,
            from: DrivePath::new(from).unwrap(),
            to: DrivePath::new(to).unwrap(),
            file: file(id),
        }
    }

    fn copy(source: u8, to: &str, id: &str) -> Step {
        Step::Copy(Copy {
            to: place(9, to),
            file: file(id),
            sources: [place(source, "s: 1/a")].into(),
        })
    }

    fn names(labels: &[&str]) -> DriveNames {
        let known = |(n, label): (u8, &&str)| KnownDrive {
            drive: Drive {
                id: id(n),
                label: label.to_string(),
                filesystem: "apfs".into(),
                capacity: 1,
            },
            role: None,
            last_full_scan: None,
        };
        let drives: Vec<_> = [1, 2, 9].into_iter().zip(labels).map(known).collect();
        DriveNames::new(&drives)
    }

    fn plan(steps: &[Step]) -> PlanFile {
        let origins = steps.iter().filter_map(|s| match s {
            Step::Copy(c) => Some((c.to.clone(), c.sources[0].clone())),
            _ => None,
        });
        let header = Header {
            backup: "film".into(),
            drives: names(&["BF_1", "Same", "Same"]),
            folders: Vec::new(),
            conflicts: Vec::new(),
            leftovers: Vec::new(),
        };
        PlanFile::new(header, steps, &origins.collect()).unwrap()
    }

    #[test]
    fn a_plan_reads_back_and_notices_changes() {
        let steps = [
            Step::Park(step("x", "secondsticks-parked-1-x", "m")),
            Step::Rename(step("secondsticks-parked-1-x", "D/x", "m")),
            Step::Rename(step("y", "Y", "n")),
            copy(1, "a", "c"),
        ];
        let made = plan(&steps);
        let text = made.to_json().unwrap();
        let read = PlanFile::parse(&text).unwrap();
        assert_eq!(read, made);
        assert_eq!(read.steps().unwrap(), steps);
        assert_eq!(read.actions[3].from, "BF_1:s: 1/a");
        assert_eq!(read.actions[3].to, "00000000-0000-0000-0000-000000000009:a");
        let counts: Vec<_> = totals(&steps).iter().map(|(k, t)| (*k, t.files)).collect();
        assert_eq!(
            counts,
            [(Kind::Move, 1), (Kind::Rename, 1), (Kind::Copy, 1)]
        );
        for changed in [
            text.replace("D/x", "D/z"),
            text.replace("film", "other"),
            text.replace("\"leftovers\": []", "\"leftovers\": [\"BF_1:q\"]"),
            text[..text.len() / 2].to_string(),
        ] {
            assert!(PlanFile::parse(&changed).is_err(), "{changed}");
        }
    }

    #[test]
    fn a_drive_that_is_changed_is_never_copied_from() {
        assert!(plan(&[copy(9, "a", "c")]).steps().is_err());
    }

    /// Runs the steps one by one, and after each asks what is left.
    #[test]
    fn what_is_left_of_a_swap_is_known_at_every_point() {
        let steps = [
            Step::Park(step("a", "p", "A")),
            Step::Rename(step("b", "a", "B")),
            Step::Rename(step("p", "b", "A")),
            Step::Rename(step("c", "C", "case")),
            copy(1, "caf\u{e9}", "new"),
        ];
        let mut there: BTreeSet<(Place, FileId)> = [("a", "A"), ("b", "B"), ("c", "case")]
            .map(|(p, f)| (place(9, p), file(f).id))
            .into();
        for done in 0..=steps.len() {
            let is_there = |p: &Place, f: &FileRecord| there.contains(&(p.clone(), f.id.clone()));
            let left = not_done(steps.to_vec(), is_there);
            assert_eq!(left, steps[done..], "{done}");
            match steps.get(done) {
                Some(Step::Copy(c)) => {
                    there.insert((c.to.clone(), c.file.id.clone()));
                }
                Some(Step::Park(m) | Step::Rename(m)) => {
                    assert!(there.remove(&(m.from(), m.file.id.clone())));
                    there.insert((m.to(), m.file.id.clone()));
                }
                None => {}
            }
        }
    }
}
