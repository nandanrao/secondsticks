//! Which copies still need a full read, and whether the reads of a file agree (plan §5.16).

use crate::core::copies::{Check, CurrentCopy};
use crate::core::drive::{DriveFolder, DriveId, DrivePath, KnownDrive};
use crate::core::hash::FullHash;
use crate::core::location::FileId;
use crate::core::run::RunTime;
use std::collections::BTreeMap;
use std::time::Duration;

/// What there is to do on one drive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Work {
    /// In path order, which suits a spinning disk.
    pub to_read: Vec<CurrentCopy>,
    /// Copies that were already checked.
    pub skipped: u64,
}

impl Work {
    pub fn bytes(&self) -> u64 {
        self.to_read.iter().map(|c| c.size).sum()
    }
}

/// The copies on a drive that are in any of `places`, each once. A place is a folder or one file.
pub fn work(copies: &[CurrentCopy], drive: &DriveId, places: &[DriveFolder], redo: bool) -> Work {
    let wanted = |c: &&CurrentCopy| {
        c.location.drive == *drive && places.iter().any(|p| is_in(p, &c.location.path))
    };
    let (mut to_read, checked): (Vec<CurrentCopy>, Vec<CurrentCopy>) = copies
        .iter()
        .filter(wanted)
        .cloned()
        .partition(|c| redo || c.checked.is_none());
    to_read.sort_by(|a, b| a.location.path.cmp(&b.location.path));
    Work {
        to_read,
        skipped: checked.len() as u64,
    }
}

pub fn is_in(place: &DriveFolder, path: &DrivePath) -> bool {
    place.contains(path) || place.as_str() == path.as_str()
}

/// Whether a person's words name a known drive, rather than a folder.
pub fn names_drive(drives: &[KnownDrive], text: &str) -> bool {
    drives
        .iter()
        .any(|d| d.drive.label == text || DriveId::new(text).is_ok_and(|id| id == d.drive.id))
}

/// How a full read compares with the checks saved before it, of any copy of the same file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    NothingToCompare,
    Agrees,
    Disagrees,
}

pub fn compare(hash: &FullHash, earlier: &[Check]) -> Comparison {
    if earlier.is_empty() {
        Comparison::NothingToCompare
    } else if earlier.iter().all(|c| c.checked.hash == *hash) {
        Comparison::Agrees
    } else {
        Comparison::Disagrees
    }
}

/// A file whose full reads gave different hashes. It cannot be known from this which is right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disagreement {
    pub file: FileId,
    pub checks: Vec<Check>,
}

impl Disagreement {
    pub fn is_from(&self, run: RunTime) -> bool {
        self.checks.iter().any(|c| c.checked.at == run)
    }

    pub fn by_hash(&self) -> BTreeMap<&FullHash, Vec<&Check>> {
        let mut groups: BTreeMap<&FullHash, Vec<&Check>> = BTreeMap::new();
        for check in &self.checks {
            groups.entry(&check.checked.hash).or_default().push(check);
        }
        groups
    }
}

pub fn disagreements(conflicts: Vec<Check>) -> Vec<Disagreement> {
    let mut files: BTreeMap<FileId, Vec<Check>> = BTreeMap::new();
    for check in conflicts {
        files
            .entry(check.location.file.clone())
            .or_default()
            .push(check);
    }
    files
        .into_iter()
        .map(|(file, checks)| Disagreement { file, checks })
        .collect()
}

/// How long `bytes` would take at a measured speed, or `None` if nothing was measured.
pub fn estimate(bytes: u64, measured: (u64, Duration)) -> Option<Duration> {
    let (read, took) = measured;
    if read == 0 {
        return None;
    }
    Duration::try_from_secs_f64(took.as_secs_f64() / read as f64 * bytes as f64).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::copies::{CheckMethod, Checked};
    use crate::core::drive::Drive;
    use crate::core::location::Location;

    fn drive(n: u8) -> DriveId {
        DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap()
    }

    fn check(n: u8, path: &str, file: &str, hash: char, run: i64) -> Check {
        Check {
            location: Location {
                file: FileId::new(file).unwrap(),
                drive: drive(n),
                path: DrivePath::new(path).unwrap(),
            },
            checked: Checked {
                hash: full(hash),
                method: CheckMethod::Verify,
                at: RunTime::from_millis(run).unwrap(),
            },
        }
    }

    fn full(digit: char) -> FullHash {
        FullHash::new(&digit.to_string().repeat(64)).unwrap()
    }

    fn copy(n: u8, path: &str, checked: bool) -> CurrentCopy {
        let Check {
            location,
            checked: done,
        } = check(n, path, "a", '1', 1);
        CurrentCopy {
            location,
            size: 10,
            label: String::new(),
            role: None,
            checked: checked.then_some(done),
        }
    }

    fn places(names: &[&str]) -> Vec<DriveFolder> {
        let place = |n: &&str| DriveFolder::new(n).unwrap();
        names.iter().map(place).collect()
    }

    #[test]
    fn work_is_the_unchecked_copies_in_the_places_named_once_each() {
        let copies = [
            copy(1, "DAY 2/B.MP4", false),
            copy(1, "DAY 2/A.MP4", false),
            copy(1, "DAY 2/C.MP4", true),
            copy(1, "DAY 21/D.MP4", false),
            copy(2, "DAY 2/A.MP4", false),
        ];
        let paths = |names: &[&str], redo| {
            let work = work(&copies, &drive(1), &places(names), redo);
            let paths = work.to_read.iter().map(|c| c.location.path.to_string());
            (paths.collect::<Vec<_>>(), work.skipped, work.bytes())
        };
        let day_2 = vec!["DAY 2/A.MP4".to_string(), "DAY 2/B.MP4".into()];
        assert_eq!(paths(&["DAY 2"], false), (day_2.clone(), 1, 20));
        assert_eq!(paths(&["DAY 2", "DAY 2/A.MP4"], false), (day_2, 1, 20));
        assert_eq!(paths(&["DAY 2/A.MP4"], false).0, ["DAY 2/A.MP4"]);
        assert_eq!(paths(&[""], false).0.len(), 3);
        let all = paths(&["DAY 2"], true);
        assert_eq!((all.0.len(), all.1), (3, 0));
        assert_eq!(paths(&[], false), (vec![], 0, 0));
    }

    #[test]
    fn a_read_disagrees_if_any_earlier_one_differs() {
        let one = check(1, "A", "a", '1', 1);
        let two = check(2, "A", "a", '2', 2);
        let same = check(2, "B", "a", '1', 3);
        assert_eq!(compare(&full('1'), &[]), Comparison::NothingToCompare);
        assert_eq!(
            compare(&full('1'), &[one.clone(), same.clone()]),
            Comparison::Agrees
        );
        assert_eq!(
            compare(&full('1'), &[one.clone(), two.clone()]),
            Comparison::Disagrees
        );

        let other = check(1, "Z", "z", '3', 1);
        let found = disagreements(vec![one, other, two, same]);
        assert_eq!(found.len(), 2);
        let sizes: Vec<usize> = found[0].by_hash().values().map(Vec::len).collect();
        assert_eq!(sizes, [2, 1]);
        assert!(found[0].is_from(RunTime::from_millis(2).unwrap()));
        assert!(!found[1].is_from(RunTime::from_millis(2).unwrap()));
    }

    #[test]
    fn a_drive_is_named_by_its_label_or_uuid() {
        let known = [KnownDrive {
            drive: Drive {
                id: drive(1),
                label: "BF_1".into(),
                filesystem: "apfs".into(),
                capacity: 1,
            },
            role: None,
            last_full_scan: None,
        }];
        assert!(names_drive(&known, "BF_1"));
        assert!(names_drive(&known, drive(1).as_str()));
        for folder in ["BF_2", "/Volumes/BF_1", ""] {
            assert!(!names_drive(&known, folder), "{folder}");
        }
    }

    #[test]
    fn an_estimate_needs_a_measurement() {
        let s = Duration::from_secs;
        assert_eq!(estimate(1_000, (100, s(2))), Some(s(20)));
        assert_eq!(estimate(1_000, (0, s(2))), None);
    }
}
