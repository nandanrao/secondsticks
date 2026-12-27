//! What a scan has to read, and what it found out (plan §5.2).

use crate::core::location::{FileId, Location, LocationChange, Presence};
use std::collections::{BTreeMap, BTreeSet};

/// The file already recorded at a path, if it can be taken as unchanged: it is the only one recorded
/// there, and the size is the same.
pub fn unchanged(recorded: &[(FileId, u64)], size: u64) -> Option<&FileId> {
    match recorded {
        [(id, known)] if *known == size => Some(id),
        _ => None,
    }
}

/// What changed, counted in places rather than files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Files never seen before.
    pub new: u64,
    /// Gone from one place on this drive and found in another.
    pub moved: u64,
    /// Further places of a file that is still where it was.
    pub copied: u64,
    /// Known files that had been missing everywhere.
    pub returned: u64,
    /// Gone from this drive, and not moved.
    pub missing: u64,
    /// Of the missing, files that are now nowhere at all.
    pub nowhere: u64,
}

/// `before` is every current location, on all drives; `new` the files this scan added.
pub fn tally(before: &[Location], changes: &[LocationChange], new: &BTreeSet<FileId>) -> Tally {
    let mut now: BTreeSet<&Location> = before.iter().collect();
    let was_somewhere: BTreeSet<&FileId> = before.iter().map(|l| &l.file).collect();
    let mut left: BTreeMap<&FileId, u64> = BTreeMap::new();
    for c in changes.iter().filter(|c| c.presence == Presence::Missing) {
        now.remove(&c.location);
        *left.entry(&c.location.file).or_default() += 1;
    }

    let mut tally = Tally::default();
    let mut found: BTreeSet<&FileId> = BTreeSet::new();
    for c in changes.iter().filter(|c| c.presence == Presence::Here) {
        let file = &c.location.file;
        now.insert(&c.location);
        let first = found.insert(file);
        if let Some(n) = left.get_mut(file).filter(|n| **n > 0) {
            *n -= 1;
            tally.moved += 1;
        } else if !first || was_somewhere.contains(file) {
            tally.copied += 1;
        } else if new.contains(file) {
            tally.new += 1;
        } else {
            tally.returned += 1;
        }
    }

    let somewhere: BTreeSet<&FileId> = now.iter().map(|l| &l.file).collect();
    tally.missing = left.values().sum();
    tally.nowhere = left.keys().filter(|id| !somewhere.contains(*id)).count() as u64;
    tally
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drive::{DriveId, DrivePath};

    fn id(text: &str) -> FileId {
        FileId::new(text).unwrap()
    }

    fn at(drive: u8, path: &str, file: &str) -> Location {
        Location {
            file: id(file),
            drive: DriveId::new(&format!("00000000-0000-0000-0000-0000000000{drive:02}")).unwrap(),
            path: DrivePath::new(path).unwrap(),
        }
    }

    fn change(location: Location, presence: Presence) -> LocationChange {
        LocationChange { location, presence }
    }

    #[test]
    fn only_one_file_of_the_same_size_is_taken_as_unchanged() {
        assert_eq!(unchanged(&[(id("a"), 5)], 5), Some(&id("a")));
        assert_eq!(unchanged(&[(id("a"), 5)], 6), None);
        assert_eq!(unchanged(&[], 5), None);
        assert_eq!(unchanged(&[(id("a"), 5), (id("b"), 5)], 5), None);
    }

    #[test]
    fn each_change_is_counted_once() {
        use Presence::{Here, Missing};
        let before = [
            at(1, "old", "moved"),
            at(1, "x", "lost"),
            at(1, "y", "elsewhere"),
            at(2, "y", "elsewhere"),
            at(1, "z", "kept"),
        ];
        let changes = [
            change(at(1, "old", "moved"), Missing),
            change(at(1, "x", "lost"), Missing),
            change(at(1, "y", "elsewhere"), Missing),
            change(at(1, "new", "moved"), Here),
            change(at(1, "z2", "kept"), Here),
            change(at(1, "n1", "fresh"), Here),
            change(at(1, "n2", "fresh"), Here),
            change(at(1, "r", "back"), Here),
        ];
        let expected = Tally {
            new: 1,
            moved: 1,
            copied: 2,
            returned: 1,
            missing: 2,
            nowhere: 1,
        };
        assert_eq!(tally(&before, &changes, &[id("fresh")].into()), expected);
        assert_eq!(tally(&before, &[], &BTreeSet::new()), Tally::default());
    }
}
