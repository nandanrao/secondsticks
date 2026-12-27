//! Which copies to start next (plan §2.4).

use crate::core::drive::DriveId;
use std::collections::BTreeMap;

/// A copy that has not started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// The caller's number for it.
    pub job: usize,
    pub source: DriveId,
    pub target: DriveId,
}

/// How many copies may use a drive at once. A spinning disk loses most of its speed going back and forth
/// between two, so a drive counts as one unless it is known to be an SSD.
pub fn limit(solid_state: Option<bool>) -> usize {
    match solid_state {
        Some(true) => 2,
        Some(false) | None => 1,
    }
}

/// The copies to start. `waiting` is in the order wanted; `running` holds the two drives of each copy under
/// way. A drive without a limit is given one copy at a time.
pub fn next_copies(
    waiting: &[Waiting],
    running: &[[DriveId; 2]],
    limits: &BTreeMap<DriveId, usize>,
) -> Vec<Waiting> {
    let mut busy: BTreeMap<&DriveId, usize> = BTreeMap::new();
    for drive in running.iter().flatten() {
        *busy.entry(drive).or_default() += 1;
    }
    let mut starts = Vec::new();
    for copy in waiting {
        let drives = [&copy.source, &copy.target];
        let free = |d: &&DriveId| {
            busy.get(*d).copied().unwrap_or(0) < limits.get(*d).copied().unwrap_or(1)
        };
        if drives.iter().all(free) {
            for drive in drives {
                *busy.entry(drive).or_default() += 1;
            }
            starts.push(copy.clone());
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> DriveId {
        DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap()
    }

    /// Each row is a source and a target. Drives 1 to 4 are SSDs, and the others spin.
    fn started(waiting: &[[u8; 2]], running: &[[u8; 2]]) -> Vec<usize> {
        let waiting: Vec<Waiting> = waiting
            .iter()
            .enumerate()
            .map(|(job, [source, target])| Waiting {
                job,
                source: id(*source),
                target: id(*target),
            })
            .collect();
        let running: Vec<_> = running.iter().map(|r| r.map(id)).collect();
        let limits = (1..=4).map(|n| (id(n), limit(Some(true)))).collect();
        let starts = next_copies(&waiting, &running, &limits);
        starts.into_iter().map(|w| w.job).collect()
    }

    #[test]
    fn a_spinning_target_gets_one_copy_at_a_time() {
        assert_eq!(started(&[[1, 9], [2, 9]], &[]), [0]);
        assert!(started(&[[1, 9]], &[[1, 9]]).is_empty());
        assert_eq!((limit(None), limit(Some(false))), (1, 1));
    }

    #[test]
    fn free_drives_are_used_and_the_order_is_kept() {
        let waiting = [[1, 3], [1, 3], [1, 3], [1, 4], [2, 4]];
        assert_eq!(started(&waiting, &[]), [0, 1, 4]);
        assert_eq!(started(&[[8, 3], [2, 3]], &[[8, 9]]), [1]);
    }
}
