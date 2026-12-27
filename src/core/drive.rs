//! Drives and places on them (plan §3.7). A place is always relative to its drive, because where a
//! drive is mounted can change each time it is plugged in.

use crate::core::media::TYPES_VERSION;
use crate::core::names::NameKey;
use crate::core::run::RunTime;
use anyhow::{bail, Context, Result};
use std::fmt;
use std::path::Path;

/// The volume UUID. Labels and mount points repeat and change; this does not.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DriveId(String);

impl DriveId {
    pub fn new(uuid: &str) -> Result<Self> {
        let valid = uuid.len() == 36
            && uuid.char_indices().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == '-',
                _ => c.is_ascii_hexdigit(),
            });
        if !valid {
            bail!("`{uuid}` is not a volume UUID");
        }
        Ok(Self(uuid.to_ascii_uppercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DriveId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A drive as last seen. Everything but `id` can change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub id: DriveId,
    pub label: String,
    pub filesystem: String,
    pub capacity: u64,
}

/// What a person says a drive is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveRole {
    Main,
    Backup,
    /// Lost, erased or no longer used. Its files stay in the log but are not copies to rely on.
    Retired,
}

impl DriveRole {
    const ALL: [Self; 3] = [Self::Main, Self::Backup, Self::Retired];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Backup => "backup",
            Self::Retired => "retired",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|role| role.as_str() == text)
            .with_context(|| format!("unknown drive role `{text}`"))
    }
}

/// A drive with what is known about it, plugged in or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownDrive {
    pub drive: Drive,
    pub role: Option<DriveRole>,
    /// When the newest completed scan of the whole drive started.
    pub last_full_scan: Option<RunTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    pub drive: DriveId,
    pub folder: DriveFolder,
    pub started: RunTime,
    pub finished: RunTime,
    pub completed: bool,
    /// Which version of the list of file types it looked for (`core::media`).
    pub types: u32,
}

/// How far the scans of a drive can be relied on to have seen everything on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Coverage {
    /// When the newest completed scan of the whole drive started.
    pub last_full: Option<RunTime>,
    /// A scan since then could not finish, and nothing has completed it.
    pub unfinished_since: bool,
    /// No complete scan has looked for all the file types known now.
    pub types_missed: bool,
}

impl Coverage {
    pub fn is_complete(&self) -> bool {
        self.last_full.is_some() && !self.unfinished_since && !self.types_missed
    }
}

pub fn coverage(drive: &DriveId, scans: &[Scan]) -> Coverage {
    let own = || scans.iter().filter(|s| s.drive == *drive);
    let full = || own().filter(|s| s.completed && s.folder.is_whole_drive());
    let last_full = full().map(|s| s.started).max();
    let types_missed = last_full.is_some() && !full().any(|s| s.types >= TYPES_VERSION);
    let unfinished_since = own()
        .filter(|s| !s.completed && Some(s.started) > last_full)
        .any(|stopped| {
            !own().any(|s| {
                s.completed && s.started > stopped.started && s.folder.covers(&stopped.folder)
            })
        });
    Coverage {
        last_full,
        unfinished_since,
        types_missed,
    }
}

/// When a folder was last completely scanned, for every type known now. `None` also if a later scan of any
/// of it was left unfinished: what is known may then be wrong.
pub fn last_scanned(drive: &DriveId, folder: &DriveFolder, scans: &[Scan]) -> Option<RunTime> {
    let key = |f: &DriveFolder| DriveFolder(NameKey::new(f.as_str()).as_str().to_string());
    let folder = key(folder);
    let own = || scans.iter().filter(|s| s.drive == *drive);
    let complete = || own().filter(|s| s.completed && s.types >= TYPES_VERSION);
    let unfinished = own().filter(|s| !s.completed).any(|stopped| {
        let part = key(&stopped.folder);
        let smaller = if folder.covers(&part) { &part } else { &folder };
        let later = |s: &Scan| s.started > stopped.started && key(&s.folder).covers(smaller);
        (part.covers(&folder) || folder.covers(&part)) && !complete().any(later)
    });
    let covering = complete().filter(|s| key(&s.folder).covers(&folder));
    covering.map(|s| s.started).max().filter(|_| !unfinished)
}

/// The drive a person means by a name or a UUID. A name that several drives have is refused.
pub fn find_drive<'a>(drives: &'a [KnownDrive], text: &str) -> Result<&'a KnownDrive> {
    if let Some(known) = DriveId::new(text)
        .ok()
        .and_then(|id| drives.iter().find(|d| d.drive.id == id))
    {
        return Ok(known);
    }
    let named: Vec<&KnownDrive> = drives.iter().filter(|d| d.drive.label == text).collect();
    match named[..] {
        [one] => Ok(one),
        [] => bail!("no known drive is called {text:?}; `secondsticks drives` lists them, and scanning a drive adds it"),
        _ => {
            let ids: Vec<&str> = named.iter().map(|d| d.drive.id.as_str()).collect();
            bail!(
                "{} drives are called {text:?}; give the UUID instead:\n  {}",
                named.len(),
                ids.join("\n  ")
            )
        }
    }
}

/// A file's path from the top of its drive, byte for byte as the drive reports it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DrivePath(String);

impl DrivePath {
    pub fn new(path: &str) -> Result<Self> {
        if path.is_empty() {
            bail!("a file's path on its drive cannot be empty");
        }
        check_relative(path)?;
        Ok(Self(path.to_string()))
    }

    pub fn from_path(path: &Path) -> Result<Self> {
        Self::new(utf8(path)?)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The folder the file is in, empty at the top of the drive.
    pub fn folder(&self) -> &str {
        self.0.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    /// The filename, without its folder.
    pub fn name(&self) -> &str {
        self.0.rsplit_once('/').map_or(&self.0, |(_, name)| name)
    }
}

impl fmt::Display for DrivePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A folder on a drive. Unlike a file, it can be the top of the drive itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveFolder(String);

impl DriveFolder {
    pub fn new(path: &str) -> Result<Self> {
        if !path.is_empty() {
            check_relative(path)?;
        }
        Ok(Self(path.to_string()))
    }

    pub fn from_path(path: &Path) -> Result<Self> {
        Self::new(utf8(path)?)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_whole_drive(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether everything in `other` is also in this folder.
    pub fn covers(&self, other: &Self) -> bool {
        self == other || self.holds(&other.0)
    }

    pub fn contains(&self, path: &DrivePath) -> bool {
        self.holds(&path.0)
    }

    fn holds(&self, path: &str) -> bool {
        self.0.is_empty()
            || path
                .strip_prefix(&self.0)
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

impl fmt::Display for DriveFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn utf8(path: &Path) -> Result<&str> {
    path.to_str()
        .with_context(|| format!("path is not valid UTF-8: {path:?}"))
}

fn check_relative(path: &str) -> Result<()> {
    let clean =
        !path.contains('\0') && path.split('/').all(|part| !matches!(part, "" | "." | ".."));
    if !clean {
        bail!("not a plain path from the top of a drive: {path:?}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_id_ignores_case_and_rejects_non_uuids() {
        let upper = DriveId::new("53EF7F8B-240C-4278-8DF2-FC199F2E1782").unwrap();
        let lower = DriveId::new("53ef7f8b-240c-4278-8df2-fc199f2e1782").unwrap();
        assert_eq!(upper, lower);
        for bad in ["", "BF_1", "53EF7F8B240C42788DF2FC199F2E1782----"] {
            assert!(DriveId::new(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn paths_must_be_relative_and_plain() {
        for bad in ["", "/A.MP4", "A/", "A//B", "./A", "A/../B", "A\0B"] {
            assert!(DrivePath::new(bad).is_err(), "{bad:?}");
        }
        for good in ["A.MP4", "DAY 1 /A.MP4", " A", "A:B", "...", "caf\u{e9}"] {
            assert_eq!(DrivePath::new(good).unwrap().as_str(), good);
        }
    }

    #[test]
    fn folder_holds_only_what_is_inside_it() {
        let file = DrivePath::new("DAY 2/A.MP4").unwrap();
        let next_day = DrivePath::new("DAY 21/A.MP4").unwrap();
        let day_2 = DriveFolder::new("DAY 2").unwrap();
        assert!(day_2.contains(&file));
        assert!(!day_2.contains(&next_day));
        assert!(!day_2.contains(&DrivePath::new("DAY 2").unwrap()));
        assert!(DriveFolder::new("").unwrap().contains(&next_day));
    }

    fn known(n: u8, label: &str) -> KnownDrive {
        KnownDrive {
            drive: Drive {
                id: DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap(),
                label: label.into(),
                filesystem: "apfs".into(),
                capacity: 1,
            },
            role: None,
            last_full_scan: None,
        }
    }

    #[test]
    fn a_drive_is_found_by_uuid_or_by_a_name_only_it_has() {
        let drives = [known(1, "BF_1"), known(2, "BF_1"), known(3, "Backup")];
        assert_eq!(find_drive(&drives, "Backup").unwrap(), &drives[2]);
        let uuid = drives[1].drive.id.as_str().to_lowercase();
        assert_eq!(find_drive(&drives, &uuid).unwrap(), &drives[1]);
        let error = find_drive(&drives, "BF_1").unwrap_err().to_string();
        assert!(error.contains("2 drives") && error.contains(drives[0].drive.id.as_str()));
        assert!(find_drive(&drives, "backup").is_err());
    }

    #[test]
    fn coverage_is_lost_by_a_stopped_scan_until_one_completes_it() {
        let drive = known(1, "").drive.id;
        let scan = |ms, folder: &str, completed| Scan {
            drive: drive.clone(),
            folder: DriveFolder::new(folder).unwrap(),
            started: RunTime::from_millis(ms).unwrap(),
            finished: RunTime::from_millis(ms).unwrap(),
            completed,
            types: TYPES_VERSION,
        };
        let state = |scans: &[Scan]| {
            let c = coverage(&drive, scans);
            (c.last_full.is_some(), c.is_complete())
        };
        assert_eq!(state(&[]), (false, false));
        let before_companions = Scan {
            types: 1,
            ..scan(1, "", true)
        };
        assert_eq!(
            state(std::slice::from_ref(&before_companions)),
            (true, false)
        );
        assert_eq!(state(&[before_companions, scan(2, "", true)]), (true, true));
        assert_eq!(state(&[scan(1, "DAY 1", true)]), (false, false));
        assert_eq!(state(&[scan(1, "", false)]), (false, false));
        let mut scans = vec![scan(1, "", false), scan(2, "", true)];
        assert_eq!(state(&scans), (true, true));
        scans.push(scan(3, "DAY 1/A", false));
        assert_eq!(state(&scans), (true, false));
        scans.push(scan(4, "DAY 10", true));
        assert_eq!(state(&scans), (true, false));
        scans.push(scan(5, "DAY 1", true));
        assert_eq!(state(&scans), (true, true));
        assert_eq!(coverage(&known(2, "").drive.id, &scans).last_full, None);

        let scanned = |folder: &str, scans: &[Scan]| {
            last_scanned(&drive, &DriveFolder::new(folder).unwrap(), scans).is_some()
        };
        assert!(scanned("DAY 1/A", &scans) && scanned("", &scans));
        assert!(!scanned("DAY 1/A", &scans[..4]) && scanned("DAY 2", &scans[..4]));
        assert!(!scanned("", &scans[..4]) && !scanned("", &[]));
        assert!(scanned("day 1/a", &[scan(1, "DAY 1", true)]));
        assert!(!scanned("DAY 2", &[scan(1, "DAY 1", true)]));
    }
}
