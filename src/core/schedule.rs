//! Which copies to start next (plan §2.4).

use crate::core::drive::DriveId;
use std::collections::{BTreeMap, BTreeSet};

/// A copy that has not started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// The caller's number for it.
    pub job: usize,
    pub target: DriveId,
    /// Drives it can be read from, best first.
    pub sources: Vec<DriveId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub job: usize,
    pub source: DriveId,
}

/// How many copies may use a drive at once. A spinning disk loses most of its speed going back and forth
/// between two, so a drive counts as one unless it is known to be an SSD.
pub fn limit(solid_state: Option<bool>) -> usize {
    match solid_state {
        Some(true) => 2,
        Some(false) | None => 1,
    }
}

/// `waiting` is in the order wanted; `running` holds the two drives of each copy under way. A drive
/// without a limit is given one copy at a time.
pub fn next_copies(
    waiting: &[Waiting],
    running: &[[DriveId; 2]],
    limits: &BTreeMap<DriveId, usize>,
) -> Vec<Start> {
    let mut busy: BTreeMap<&DriveId, usize> = BTreeMap::new();
    for drive in running.iter().flatten() {
        *busy.entry(drive).or_default() += 1;
    }
    let free = |busy: &BTreeMap<&DriveId, usize>, drive: &DriveId| {
        busy.get(drive).copied().unwrap_or(0) < limits.get(drive).copied().unwrap_or(1)
    };
    let targets: BTreeSet<&DriveId> = waiting.iter().map(|w| &w.target).collect();
    let mut starts = Vec::new();
    for copy in waiting {
        if !targets.iter().any(|t| free(&busy, t)) {
            break;
        }
        if !free(&busy, &copy.target) {
            continue;
        }
        let Some(source) = copy.sources.iter().find(|s| free(&busy, s)) else {
            continue;
        };
        *busy.entry(&copy.target).or_default() += 1;
        *busy.entry(source).or_default() += 1;
        starts.push(Start {
            job: copy.job,
            source: source.clone(),
        });
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> DriveId {
        DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap()
    }

    /// Each row is a target and its sources. Drives 1 to 4 are SSDs, and the others spin.
    fn started(waiting: &[(u8, &[u8])], running: &[[u8; 2]]) -> Vec<(usize, u8)> {
        let waiting: Vec<Waiting> = waiting
            .iter()
            .enumerate()
            .map(|(job, (target, sources))| Waiting {
                job,
                target: id(*target),
                sources: sources.iter().map(|s| id(*s)).collect(),
            })
            .collect();
        let running: Vec<_> = running.iter().map(|r| r.map(id)).collect();
        let limits = (1..=4).map(|n| (id(n), limit(Some(true)))).collect();
        next_copies(&waiting, &running, &limits)
            .into_iter()
            .map(|s| (s.job, s.source.as_str()[34..].parse().unwrap()))
            .collect()
    }

    #[test]
    fn a_spinning_target_gets_one_copy_at_a_time() {
        assert_eq!(started(&[(9, &[1]), (9, &[2])], &[]), [(0, 1)]);
        assert_eq!(started(&[(9, &[1])], &[[1, 9]]), []);
        assert_eq!(limit(None), 1);
        assert_eq!(limit(Some(false)), 1);
    }

    #[test]
    fn free_drives_are_used_and_the_order_is_kept() {
        let waiting: &[(u8, &[u8])] = &[(3, &[1]), (3, &[1]), (3, &[1]), (4, &[1]), (4, &[2])];
        assert_eq!(started(waiting, &[]), [(0, 1), (1, 1), (4, 2)]);
        assert_eq!(started(&[(3, &[8, 2])], &[[8, 9]]), [(0, 2)]);
        assert_eq!(started(&[(3, &[])], &[]), []);
    }
}
