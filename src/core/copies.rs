//! Which files are safely on more than one drive (plan §5.15). Copies are counted by drive, never by
//! path: two on one drive are lost together.

use crate::core::drive::{DriveId, DrivePath, DriveRole};
use crate::core::hash::FullHash;
use crate::core::ignore::IgnoreList;
use crate::core::location::{FileId, FileRecord, Location};
use crate::core::media::is_companion;
use crate::core::run::RunTime;
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::iter::Sum;

/// A place a file is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentCopy {
    pub location: Location,
    pub size: u64,
    pub label: String,
    pub role: Option<DriveRole>,
    /// The newest check since the file appeared here.
    pub checked: Option<Checked>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub hash: FullHash,
    pub method: CheckMethod,
    pub at: RunTime,
}

/// The full hash one copy had when it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub location: Location,
    pub checked: Checked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckMethod {
    Verify,
    CopySource,
    CopyReadback,
}

impl CheckMethod {
    const ALL: [Self; 3] = [Self::Verify, Self::CopySource, Self::CopyReadback];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verify => "verify",
            Self::CopySource => "copy_source",
            Self::CopyReadback => "copy_readback",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|m| m.as_str() == text)
            .with_context(|| format!("unknown check method `{text}`"))
    }
}

/// Where a file stands. Every file has exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    /// On main and backup, and a full read of one copy on each gave the same hash.
    Verified,
    /// On main and backup, going by the quick fingerprint only.
    Matched,
    /// On main and backup, but full reads of the file have not all agreed.
    Conflict,
    MainOnly,
    /// On main drives only, and everywhere there on the ignore list, so no backup will have it.
    Ignored,
    BackupOnly,
    /// Not on both, and on a drive nobody has given a role, which might be either.
    NoRole,
    RetiredOnly,
    /// Cataloged once, but no longer on any drive.
    Nowhere,
}

impl Standing {
    pub const ALL: [Self; 9] = [
        Self::Verified,
        Self::Matched,
        Self::Conflict,
        Self::MainOnly,
        Self::Ignored,
        Self::BackupOnly,
        Self::NoRole,
        Self::RetiredOnly,
        Self::Nowhere,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Matched => "matched",
            Self::Conflict => "conflict",
            Self::MainOnly => "main_only",
            Self::Ignored => "ignored",
            Self::BackupOnly => "backup_only",
            Self::NoRole => "no_role",
            Self::RetiredOnly => "retired_only",
            Self::Nowhere => "nowhere",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStanding<'a> {
    pub file: &'a FileRecord,
    pub standing: Standing,
    /// Full reads of it have not all agreed, wherever it is.
    pub disagrees: bool,
    /// Going by its newest name.
    pub companion: bool,
    /// Its copies on drives that are not retired.
    pub copies: Vec<&'a CurrentCopy>,
}

impl FileStanding<'_> {
    pub fn drives(&self) -> usize {
        let drives: BTreeSet<&DriveId> = self.copies.iter().map(|c| &c.location.drive).collect();
        drives.len()
    }

    pub fn is_on(&self, role: DriveRole) -> bool {
        self.copies.iter().any(|c| c.role == Some(role))
    }
}

pub fn standings<'a>(
    files: &'a [FileRecord],
    copies: &'a [CurrentCopy],
    conflicts: &[Check],
    last_paths: &BTreeMap<FileId, DrivePath>,
    ignore: &IgnoreList,
) -> Vec<FileStanding<'a>> {
    let mut by_file: BTreeMap<&FileId, Vec<&CurrentCopy>> = BTreeMap::new();
    for copy in copies {
        by_file.entry(&copy.location.file).or_default().push(copy);
    }
    let disagreeing: BTreeSet<&FileId> = conflicts.iter().map(|c| &c.location.file).collect();
    files
        .iter()
        .map(|file| {
            let all = by_file.remove(&file.id).unwrap_or_default();
            let disagrees = disagreeing.contains(&file.id);
            FileStanding {
                file,
                standing: standing(&all, disagrees, ignore),
                disagrees,
                companion: last_paths
                    .get(&file.id)
                    .is_some_and(|path| is_companion(path.name())),
                copies: all
                    .into_iter()
                    .filter(|c| c.role != Some(DriveRole::Retired))
                    .collect(),
            }
        })
        .collect()
}

fn standing(copies: &[&CurrentCopy], disagrees: bool, ignore: &IgnoreList) -> Standing {
    let on = |role| copies.iter().any(|c| c.role == role);
    let (main, backup) = (on(Some(DriveRole::Main)), on(Some(DriveRole::Backup)));
    if main && backup {
        let hashes = |role| -> BTreeSet<&FullHash> {
            copies
                .iter()
                .filter(|c| c.role == Some(role))
                .filter_map(|c| c.checked.as_ref().map(|checked| &checked.hash))
                .collect()
        };
        return if disagrees {
            Standing::Conflict
        } else if hashes(DriveRole::Main).is_disjoint(&hashes(DriveRole::Backup)) {
            Standing::Matched
        } else {
            Standing::Verified
        };
    }
    if on(None) {
        Standing::NoRole
    } else if main {
        let mut on_main = copies.iter().filter(|c| c.role == Some(DriveRole::Main));
        if on_main.all(|c| ignore.covers(&c.location.drive, &c.location.path)) {
            return Standing::Ignored;
        }
        Standing::MainOnly
    } else if backup {
        Standing::BackupOnly
    } else if on(Some(DriveRole::Retired)) {
        Standing::RetiredOnly
    } else {
        Standing::Nowhere
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Total {
    pub files: u64,
    pub bytes: u64,
}

impl Total {
    pub fn of(sizes: impl Iterator<Item = u64>) -> Self {
        let mut total = Self::default();
        sizes.for_each(|bytes| total.add(bytes));
        total
    }

    pub fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }

    /// `part` must be part of this total.
    pub fn without(self, part: Self) -> Self {
        Self {
            files: self.files - part.files,
            bytes: self.bytes - part.bytes,
        }
    }
}

impl Sum for Total {
    fn sum<I: Iterator<Item = Self>>(all: I) -> Self {
        all.fold(Self::default(), |sum, t| Self {
            files: sum.files + t.files,
            bytes: sum.bytes + t.bytes,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Every file, once.
    pub standings: BTreeMap<Standing, Total>,
    /// Of those, the companion files.
    pub companions: BTreeMap<Standing, Total>,
    /// Files by how many drives they are on, retired drives left out.
    pub by_drives: BTreeMap<usize, Total>,
    /// Files whose full reads disagree, whatever their standing.
    pub disagreeing: Total,
    /// Files with several copies on one drive. The bytes are what the extra copies take up.
    pub repeated: Total,
    /// Different files on main drives, each counted once.
    pub on_main: Total,
}

pub fn summarize(files: &[FileStanding]) -> Summary {
    let mut summary = Summary::default();
    for f in files {
        let (size, drives) = (f.file.size, f.drives());
        summary.standings.entry(f.standing).or_default().add(size);
        if f.companion {
            summary.companions.entry(f.standing).or_default().add(size);
        }
        if drives > 0 {
            summary.by_drives.entry(drives).or_default().add(size);
        }
        if f.disagrees {
            summary.disagreeing.add(size);
        }
        let extra = f.copies.len() - drives;
        if extra > 0 {
            summary.repeated.add(size * extra as u64);
        }
        if f.is_on(DriveRole::Main) {
            summary.on_main.add(size);
        }
    }
    summary
}

/// Files of one standing, in one folder of one drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GapFolder<'a> {
    pub drive: &'a DriveId,
    pub label: &'a str,
    /// From the top of the drive; empty for the top itself.
    pub folder: &'a str,
    pub total: Total,
}

/// Where the files of one standing are. One that is in two folders is listed in both.
pub fn gaps<'a>(files: &[FileStanding<'a>], standing: Standing) -> Vec<GapFolder<'a>> {
    let mut folders: BTreeMap<(&str, &DriveId, &str), BTreeMap<&FileId, u64>> = BTreeMap::new();
    for f in files.iter().filter(|f| f.standing == standing) {
        for c in &f.copies {
            folders
                .entry((&c.label, &c.location.drive, c.location.path.folder()))
                .or_default()
                .insert(&f.file.id, f.file.size);
        }
    }
    folders
        .into_iter()
        .map(|((label, drive, folder), files)| GapFolder {
            drive,
            label,
            folder,
            total: Total {
                files: files.len() as u64,
                bytes: files.values().sum(),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Option<DriveRole> = Some(DriveRole::Main);
    const BACKUP: Option<DriveRole> = Some(DriveRole::Backup);
    const RETIRED: Option<DriveRole> = Some(DriveRole::Retired);

    fn file(id: &str, size: u64) -> FileRecord {
        FileRecord {
            id: FileId::new(id).unwrap(),
            size,
        }
    }

    fn copy(drive: u8, role: Option<DriveRole>, path: &str, hash: Option<char>) -> CurrentCopy {
        CurrentCopy {
            location: Location {
                file: FileId::new("a").unwrap(),
                drive: DriveId::new(&format!("00000000-0000-0000-0000-0000000000{drive:02}"))
                    .unwrap(),
                path: DrivePath::new(path).unwrap(),
            },
            size: 10,
            label: format!("Drive {drive}"),
            role,
            checked: hash.map(|h| Checked {
                hash: FullHash::new(&h.to_string().repeat(64)).unwrap(),
                method: CheckMethod::Verify,
                at: RunTime::from_millis(0).unwrap(),
            }),
        }
    }

    fn standing_of(copies: &[CurrentCopy]) -> Standing {
        standings(
            &[file("a", 10)],
            copies,
            &[],
            &BTreeMap::new(),
            &IgnoreList::default(),
        )[0]
        .standing
    }

    #[test]
    fn standing_depends_on_drives_and_hashes() {
        let cases = [
            (vec![], Standing::Nowhere),
            (vec![copy(1, MAIN, "A", None)], Standing::MainOnly),
            (vec![copy(1, BACKUP, "A", None)], Standing::BackupOnly),
            (vec![copy(1, None, "A", None)], Standing::NoRole),
            (vec![copy(1, RETIRED, "A", None)], Standing::RetiredOnly),
            (
                vec![copy(1, MAIN, "A", None), copy(2, BACKUP, "B", None)],
                Standing::Matched,
            ),
            (
                vec![copy(1, MAIN, "A", Some('1')), copy(2, BACKUP, "B", None)],
                Standing::Matched,
            ),
            (
                vec![
                    copy(1, MAIN, "A", Some('1')),
                    copy(2, BACKUP, "B", Some('1')),
                ],
                Standing::Verified,
            ),
            (
                vec![
                    copy(1, MAIN, "A", Some('1')),
                    copy(3, RETIRED, "B", Some('1')),
                ],
                Standing::MainOnly,
            ),
            (
                vec![copy(1, MAIN, "A", None), copy(3, None, "B", None)],
                Standing::NoRole,
            ),
            (
                vec![
                    copy(1, MAIN, "A", None),
                    copy(2, BACKUP, "B", None),
                    copy(3, None, "B", None),
                ],
                Standing::Matched,
            ),
        ];
        for (copies, expected) in cases {
            assert_eq!(standing_of(&copies), expected, "{copies:?}");
        }
    }

    #[test]
    fn two_copies_on_main_drives_are_not_a_backup() {
        let same_drive = [copy(1, MAIN, "A", Some('1')), copy(1, MAIN, "B", Some('1'))];
        assert_eq!(standing_of(&same_drive), Standing::MainOnly);
        let two_mains = [copy(1, MAIN, "A", None), copy(2, MAIN, "A", None)];
        assert_eq!(standing_of(&two_mains), Standing::MainOnly);

        let files = [file("a", 10)];
        let summary = summarize(&standings(
            &files,
            &same_drive,
            &[],
            &BTreeMap::new(),
            &IgnoreList::default(),
        ));
        assert_eq!(
            summary.by_drives,
            [(
                1,
                Total {
                    files: 1,
                    bytes: 10
                }
            )]
            .into()
        );
        assert_eq!(
            summary.repeated,
            Total {
                files: 1,
                bytes: 10
            }
        );
        let summary = summarize(&standings(
            &files,
            &two_mains,
            &[],
            &BTreeMap::new(),
            &IgnoreList::default(),
        ));
        assert_eq!(
            summary.by_drives,
            [(
                2,
                Total {
                    files: 1,
                    bytes: 10
                }
            )]
            .into()
        );
        assert_eq!(summary.repeated, Total::default());
        assert_eq!(
            summary.on_main,
            Total {
                files: 1,
                bytes: 10
            }
        );
    }

    #[test]
    fn hashes_that_ever_disagreed_are_never_called_verified() {
        let copies = [
            copy(1, MAIN, "A", Some('1')),
            copy(2, BACKUP, "A", Some('1')),
        ];
        let conflicts = [Check {
            location: copies[1].location.clone(),
            checked: copies[1].checked.clone().unwrap(),
        }];
        let files = [file("a", 10)];
        let got = standings(
            &files,
            &copies,
            &conflicts,
            &BTreeMap::new(),
            &IgnoreList::default(),
        );
        assert_eq!(got[0].standing, Standing::Conflict);

        let main_only = standings(
            &files,
            &copies[..1],
            &conflicts,
            &BTreeMap::new(),
            &IgnoreList::default(),
        );
        assert_eq!(main_only[0].standing, Standing::MainOnly);
        assert_eq!(summarize(&main_only).disagreeing.files, 1);
        assert_eq!(gaps(&main_only, Standing::MainOnly).len(), 1);
    }

    #[test]
    fn gaps_are_grouped_by_drive_and_folder() {
        let files = [file("a", 10)];
        let copies = [
            copy(1, MAIN, "DAY 1/A", None),
            copy(1, MAIN, "DAY 1/A copy", None),
            copy(2, MAIN, "A", None),
        ];
        let standings = standings(
            &files,
            &copies,
            &[],
            &BTreeMap::new(),
            &IgnoreList::default(),
        );
        let got: Vec<_> = gaps(&standings, Standing::MainOnly)
            .iter()
            .map(|g| (g.label, g.folder, g.total.files, g.total.bytes))
            .collect();
        assert_eq!(got, [("Drive 1", "DAY 1", 1, 10), ("Drive 2", "", 1, 10)]);
    }
}
