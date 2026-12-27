//! Lists the files of known types in a folder of a drive without opening any of it (plan §5.2).

use crate::core::drive::{DriveFolder, DrivePath};
use crate::core::media::{file_type, is_system_folder, FileType};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;
use std::fs::{DirEntry, ReadDir};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: DrivePath,
    /// `None` if even that could not be read.
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    pub error: String,
}

#[derive(Debug, Default)]
pub struct Inventory {
    /// Files of the types that are cataloged, in path order.
    pub known: Vec<Found>,
    /// Files of any other type, counted by extension.
    pub other: BTreeMap<String, u64>,
    pub apple_double: u64,
    /// Never followed: what they point at is found where it really is, or is on another drive.
    pub links: u64,
    /// Folders inside this one where another drive is mounted.
    pub other_drives: Vec<PathBuf>,
    /// Folders that could not be read, so files may be there that are not listed.
    pub unread: Vec<Problem>,
}

/// `mount` is the top of the drive. Fails only if `folder` itself cannot be read; anything inside it
/// that cannot is listed in `unread`.
pub fn list(mount: &Path, folder: &DriveFolder, mut found: impl FnMut(u64)) -> Result<Inventory> {
    let top = folder.as_str().split('/').next().unwrap_or_default();
    ensure!(
        !is_system_folder(top),
        "{top} belongs to the system and is never scanned"
    );
    let start = mount.join(folder.as_str());
    let device = start
        .symlink_metadata()
        .with_context(|| format!("reading {}", start.display()))?
        .dev();
    let first =
        std::fs::read_dir(&start).with_context(|| format!("reading {}", start.display()))?;

    let mut walk = Walker {
        mount,
        device,
        out: Inventory::default(),
        waiting: Vec::new(),
    };
    walk.read(&start, first);
    while let Some(dir) = walk.waiting.pop() {
        match std::fs::read_dir(&dir) {
            Ok(entries) => walk.read(&dir, entries),
            Err(e) => walk.unread(&dir, &e),
        }
        found(walk.out.known.len() as u64);
    }
    walk.out.known.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(walk.out)
}

struct Walker<'a> {
    mount: &'a Path,
    device: u64,
    out: Inventory,
    waiting: Vec<PathBuf>,
}

impl Walker<'_> {
    fn unread(&mut self, path: &Path, error: &dyn std::fmt::Display) {
        self.out.unread.push(Problem {
            path: path.to_path_buf(),
            error: error.to_string(),
        });
    }

    fn read(&mut self, dir: &Path, entries: ReadDir) {
        for entry in entries {
            let result = entry.map_err(anyhow::Error::from).and_then(|entry| {
                self.entry(dir, &entry)
                    .map_err(|e| e.context(entry.path().display().to_string()))
            });
            if let Err(e) = result {
                self.unread(dir, &format!("{e:#}"));
            }
        }
    }

    fn entry(&mut self, dir: &Path, entry: &DirEntry) -> Result<()> {
        let path = entry.path();
        let kind = entry.file_type()?;
        let name = entry.file_name();
        let name = name.to_str().context("the name is not valid UTF-8")?;
        if kind.is_symlink() {
            self.out.links += 1;
        } else if kind.is_dir() {
            if dir == self.mount && is_system_folder(name) {
                return Ok(());
            }
            if entry.metadata()?.dev() == self.device {
                self.waiting.push(path);
            } else {
                self.out.other_drives.push(path);
            }
        } else if kind.is_file() {
            match file_type(name) {
                FileType::Known(_) => self.out.known.push(Found {
                    path: DrivePath::from_path(path.strip_prefix(self.mount)?)?,
                    size: entry.metadata().ok().map(|m| m.len()),
                }),
                FileType::AppleDouble => self.out.apple_double += 1,
                FileType::Other(extension) => *self.out.other.entry(extension).or_default() += 1,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn make(top: &Path, files: &[&str]) {
        for f in files {
            let path = top.join(f);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, f).unwrap();
        }
    }

    fn paths(inventory: &Inventory) -> Vec<&str> {
        inventory.known.iter().map(|f| f.path.as_str()).collect()
    }

    fn whole() -> DriveFolder {
        DriveFolder::new("").unwrap()
    }

    #[test]
    fn finds_known_types_in_path_order_and_counts_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        make(
            dir.path(),
            &[
                "TRASH/B.WAV",
                "DAY 1 /A.MP4",
                "DAY 1 /._A.MP4",
                "DAY 1 /A.XML",
                "DAY 1 /A.prproj",
                "A:B.mov",
                "caf\u{e9}/x.mxf",
                ".Trashes/501/old.mov",
                ".Spotlight-V100/x.mov",
                "DAY 1 /.Trashes/kept.mov",
                "notes",
                "b.prproj",
                "c.newcam",
            ],
        );
        let got = list(dir.path(), &whole(), |_| ()).unwrap();
        assert_eq!(
            paths(&got),
            [
                "A:B.mov",
                "DAY 1 /.Trashes/kept.mov",
                "DAY 1 /A.MP4",
                "DAY 1 /A.XML",
                "TRASH/B.WAV",
                "caf\u{e9}/x.mxf"
            ]
        );
        let other = [("", 1), ("newcam", 1), ("prproj", 2)].map(|(e, n)| (e.to_string(), n));
        assert_eq!(got.other, other.into());
        assert_eq!(got.apple_double, 1);
        assert_eq!(got.known[0].size, Some(7));
        assert!(got.unread.is_empty());

        let day = list(dir.path(), &DriveFolder::new("DAY 1 ").unwrap(), |_| ()).unwrap();
        assert_eq!(paths(&day).len(), 3);
        assert!(list(
            dir.path(),
            &DriveFolder::new(".Trashes/501").unwrap(),
            |_| ()
        )
        .is_err());
        assert!(list(dir.path(), &DriveFolder::new("none").unwrap(), |_| ()).is_err());
    }

    #[test]
    fn links_are_counted_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        make(dir.path(), &["D/A.MP4"]);
        symlink(dir.path().join("D"), dir.path().join("E")).unwrap();
        symlink(dir.path().join("D/A.MP4"), dir.path().join("L.MP4")).unwrap();
        symlink(dir.path(), dir.path().join("D/loop")).unwrap();
        let got = list(dir.path(), &whole(), |_| ()).unwrap();
        assert_eq!((paths(&got), got.links), (vec!["D/A.MP4"], 3));
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_listed_and_the_rest_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        make(dir.path(), &["A/x.mov", "LOCKED/y.mov", "Z/z.mov"]);
        let locked = dir.path().join("LOCKED");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let got = list(dir.path(), &whole(), |_| ()).unwrap();
        let itself = list(dir.path(), &DriveFolder::new("LOCKED").unwrap(), |_| ());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(paths(&got), ["A/x.mov", "Z/z.mov"]);
        assert_eq!(got.unread.len(), 1);
        assert_eq!(got.unread[0].path, locked);
        assert!(itself.is_err());
    }
}
