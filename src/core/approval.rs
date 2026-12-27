//! The list of actions a person approved, and what of a new plan is on it (plan §2.4).

use crate::core::backup::Ignored;
use crate::core::location::FileRecord;
use crate::core::names::{decomposed, NameKey};
use crate::core::steps::{Move, Step};
use crate::core::tree::Place;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionList {
    format: u32,
    /// BLAKE3 of the rest, so that a file that was cut short or edited is noticed.
    digest: String,
    pub backup: String,
    /// What the ignore list keeps out, so that it is approved too.
    pub ignored: Vec<IgnoredFiles>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IgnoredFiles {
    entry: String,
    files: u64,
    bytes: u64,
    not_backed_up_anywhere: Vec<FilePlace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilePlace {
    drive: String,
    path: String,
}

impl From<&Ignored> for IgnoredFiles {
    fn from(i: &Ignored) -> Self {
        let place = |p: &Place| FilePlace {
            drive: p.drive.to_string(),
            path: p.path.to_string(),
        };
        Self {
            entry: i.entry.clone(),
            files: i.on_sources.files,
            bytes: i.on_sources.bytes,
            not_backed_up_anywhere: i.not_backed_up.iter().map(place).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// To a temporary name, because two files swap places.
    Park(Rename),
    Rename(Rename),
    Copy {
        file: String,
        size: u64,
        /// For people. Any source with the same file will do.
        from_drive: String,
        from: String,
        drive: String,
        to: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    file: String,
    size: u64,
    drive: String,
    from: String,
    to: String,
}

impl ActionList {
    /// `origins` say where each copied file is on a source.
    pub fn new(
        backup: &str,
        steps: &[Step],
        origins: &BTreeMap<Place, Place>,
        ignored: &[Ignored],
    ) -> Result<Self> {
        let actions = steps
            .iter()
            .map(|s| action(s, origins))
            .collect::<Result<_>>()?;
        let mut list = Self {
            format: FORMAT,
            digest: String::new(),
            backup: backup.to_string(),
            ignored: ignored.iter().map(IgnoredFiles::from).collect(),
            actions,
        };
        list.digest = list.true_digest()?;
        Ok(list)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let list: Self = serde_json::from_str(text).context("this is not a complete plan file")?;
        ensure!(
            list.format == FORMAT,
            "this plan was made by another version of secondsticks; make a new one"
        );
        ensure!(
            list.digest == list.true_digest()?,
            "this plan was changed after it was made; make a new one"
        );
        Ok(list)
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }

    fn true_digest(&self) -> Result<String> {
        let contents =
            serde_json::to_vec(&(self.format, &self.backup, &self.ignored, &self.actions))?;
        Ok(blake3::hash(&contents).to_hex().to_string())
    }
}

fn action(step: &Step, origins: &BTreeMap<Place, Place>) -> Result<Action> {
    Ok(match step {
        Step::Park(m) => Action::Park(rename(m)),
        Step::Rename(m) => Action::Rename(rename(m)),
        Step::Copy(copy) => {
            let from = origins
                .get(&copy.to)
                .with_context(|| format!("nothing says where to copy {} from", copy.to))?;
            Action::Copy {
                file: copy.file.id.to_string(),
                size: copy.file.size,
                from_drive: from.drive.to_string(),
                from: from.path.to_string(),
                drive: copy.to.drive.to_string(),
                to: copy.to.path.to_string(),
            }
        }
    })
}

fn rename(m: &Move) -> Rename {
    let FileRecord { id, size } = &m.file;
    Rename {
        file: id.to_string(),
        size: *size,
        drive: m.drive.to_string(),
        from: m.from.to_string(),
        to: m.to.to_string(),
    }
}

/// What to do now, out of what is left to do.
#[derive(Debug, PartialEq, Eq)]
pub struct Allowed {
    pub steps: Vec<Step>,
    /// Copies that nobody has approved.
    pub not_approved: Vec<Step>,
}

/// Renames depend on each other, so one that is not on the list stops everything. Copies do not, so
/// the approved ones can go ahead.
pub fn allowed(steps: Vec<Step>, list: &ActionList) -> Result<Allowed> {
    let approved: BTreeSet<Key> = list.actions.iter().map(Key::of_action).collect();
    let (steps, others): (Vec<Step>, Vec<Step>) = steps
        .into_iter()
        .partition(|s| approved.contains(&Key::of_step(s)));
    let new_move = others.iter().find_map(|s| match s {
        Step::Park(m) | Step::Rename(m) => Some(m),
        Step::Copy(_) => None,
    });
    if let Some(m) = new_move {
        bail!(
            "something changed since this plan was made: {:?} would now have to become {:?}, which is \
             not on the approved list. Nothing was changed; make a new plan",
            m.from.as_str(),
            m.to.as_str()
        );
    }
    Ok(Allowed {
        steps,
        not_approved: others,
    })
}

/// What makes two actions the same: a copy is known by the file and where it goes, a rename also by
/// where it is.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    kind: u8,
    file: String,
    size: u64,
    drive: String,
    from: String,
    to: String,
}

impl Key {
    fn of_action(action: &Action) -> Self {
        let of_rename = |kind, r: &Rename| Self {
            kind,
            file: r.file.clone(),
            size: r.size,
            drive: r.drive.clone(),
            from: as_compared(&r.from),
            to: as_compared(&r.to),
        };
        match action {
            Action::Park(r) => of_rename(0, r),
            Action::Rename(r) => of_rename(1, r),
            Action::Copy {
                file,
                size,
                drive,
                to,
                ..
            } => Self {
                kind: 2,
                file: file.clone(),
                size: *size,
                drive: drive.clone(),
                from: String::new(),
                to: as_compared(to),
            },
        }
    }

    fn of_step(step: &Step) -> Self {
        match step {
            Step::Park(m) => Self::of_action(&Action::Park(rename(m))),
            Step::Rename(m) => Self::of_action(&Action::Rename(rename(m))),
            Step::Copy(c) => Self {
                kind: 2,
                file: c.file.id.to_string(),
                size: c.file.size,
                drive: c.to.drive.to_string(),
                from: String::new(),
                to: as_compared(c.to.path.as_str()),
            },
        }
    }
}

/// A disk may spell accents, and the case of folders already there, in its own way.
fn as_compared(path: &str) -> String {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    format!("{}/{}", NameKey::new(folder).as_str(), decomposed(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drive::{DriveId, DrivePath};
    use crate::core::location::FileId;
    use crate::core::reconcile::Copy;

    fn place(n: u8, path: &str) -> Place {
        Place {
            drive: DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap(),
            path: DrivePath::new(path).unwrap(),
        }
    }

    fn file(id: &str) -> FileRecord {
        FileRecord {
            id: FileId::new(id).unwrap(),
            size: 1,
        }
    }

    fn copy(to: &str, id: &str, source: u8) -> Step {
        Step::Copy(Copy {
            to: place(9, to),
            file: file(id),
            sources: [place(source, "s")].into(),
        })
    }

    fn moved(from: &str, to: &str) -> Step {
        Step::Rename(Move {
            drive: place(9, "x").drive,
            from: DrivePath::new(from).unwrap(),
            to: DrivePath::new(to).unwrap(),
            file: file("m"),
        })
    }

    fn list(steps: &[Step]) -> ActionList {
        let origins = ["a", "b"].map(|p| (place(9, p), place(1, "s")));
        ActionList::new("film", steps, &origins.into(), &[]).unwrap()
    }

    #[test]
    fn a_list_reads_back_and_notices_changes() {
        let made = list(&[moved("x", "y"), copy("a", "1", 1)]);
        let text = made.to_json().unwrap();
        assert_eq!(ActionList::parse(&text).unwrap(), made);
        assert_eq!(list(&[moved("x", "y"), copy("a", "1", 1)]), made);
        for changed in [
            text.replace("\"y\"", "\"z\""),
            text.replace("film", "other"),
            text.replace("\"format\": 1", "\"format\": 2"),
            text[..text.len() / 2].to_string(),
        ] {
            assert!(ActionList::parse(&changed).is_err(), "{changed}");
        }
    }

    #[test]
    fn only_what_was_approved_may_run() {
        let approved = list(&[moved("x", "y"), copy("a", "1", 1)]);
        let from_elsewhere = copy("a", "1", 2);
        let new = [copy("b", "1", 1), copy("a", "2", 1)];
        let steps = [vec![from_elsewhere.clone()], new.to_vec()].concat();
        let got = allowed(steps, &approved).unwrap();
        assert_eq!(got.steps, [from_elsewhere]);
        assert_eq!(got.not_approved, new);

        assert_eq!(
            allowed(vec![moved("x", "y")], &approved)
                .unwrap()
                .steps
                .len(),
            1
        );
        let respelled = list(&[moved("D\u{e9}/x", "\u{e9}")]);
        let got = allowed(vec![moved("de\u{301}/x", "e\u{301}")], &respelled).unwrap();
        assert_eq!(got.steps.len(), 1);
        for new in [moved("x", "z"), moved("w", "y")] {
            assert!(allowed(vec![copy("a", "1", 1), new], &approved).is_err());
        }
    }
}
