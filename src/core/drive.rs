//! Drives and places on them (plan §3.7). A place is always relative to its drive, because where a
//! drive is mounted can change each time it is plugged in.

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

    pub fn contains(&self, path: &DrivePath) -> bool {
        self.0.is_empty()
            || path
                .0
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
}
