//! Which drives are plugged in, and which one a path is on (plan §3.7). Only reads.

use crate::core::drive::{Drive, DriveId, DrivePath};
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use std::ffi::{CStr, CString, OsStr};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Holds the Mac's own files. The volume at `/` is a sealed copy of macOS, whose UUID changes with
/// every update, so it cannot identify anything.
const MAC_DATA: &str = "/System/Volumes/Data";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountedDrive {
    pub drive: Drive,
    pub mount: PathBuf,
}

impl MountedDrive {
    pub fn absolute(&self, path: &DrivePath) -> PathBuf {
        self.mount.join(path.as_str())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MountedDrives {
    pub drives: Vec<MountedDrive>,
    /// Mounted, but with no UUID to know them by.
    pub unidentified: Vec<PathBuf>,
}

impl MountedDrives {
    pub fn list() -> Result<Self> {
        let volumes = parse_volumes(&diskutil_list()?)?;
        let mut found = Self::default();
        for v in volumes {
            match v.id {
                None => found.unidentified.push(v.mount),
                Some(id) => found.drives.push(MountedDrive {
                    drive: Drive {
                        id,
                        label: v.label,
                        filesystem: statfs(&v.mount)?.filesystem,
                        capacity: v.capacity,
                    },
                    mount: v.mount,
                }),
            }
        }
        Ok(found)
    }

    /// The drive with this ID, or `None` if it is not plugged in. Fails if two are: an exact clone
    /// of a disk has the same UUID, and recording one as the other would hide a lost copy.
    pub fn find(&self, id: &DriveId) -> Result<Option<&MountedDrive>> {
        let same: Vec<&MountedDrive> = self.drives.iter().filter(|d| d.drive.id == *id).collect();
        if let [a, b, ..] = same[..] {
            bail!(
                "{} and {} have the same volume UUID, {id}, so they cannot be told apart. \
                 One is probably a clone of the other; unplug one",
                a.mount.display(),
                b.mount.display()
            );
        }
        Ok(same.first().copied())
    }

    /// The drive an existing file or folder is on, and its path from the top of that drive (empty
    /// for the drive itself). Links are followed, and names come back as the drive spells them.
    pub fn locate(&self, path: &Path) -> Result<(&MountedDrive, PathBuf)> {
        let real = path
            .canonicalize()
            .with_context(|| format!("cannot open {}", path.display()))?;
        let mount = statfs(&real)?.mount;
        if self.unidentified.contains(&mount) {
            bail!(
                "the volume at {} has no UUID, so it cannot be recognised when it is plugged in again",
                mount.display()
            );
        }
        let id = self
            .drives
            .iter()
            .find(|d| d.mount == mount)
            .map(|d| &d.drive.id)
            .with_context(|| {
                format!(
                    "{} is on {}, which is not a drive that can be identified",
                    path.display(),
                    mount.display()
                )
            })?;
        let drive = self
            .find(id)?
            .context("the drive was listed but not found")?;
        Ok((drive, relative(&real, &mount)?))
    }
}

/// macOS shows folders of its data volume at `/`, so `/Users/x` is really
/// `/System/Volumes/Data/Users/x` and does not start with its own mount point.
fn relative(real: &Path, mount: &Path) -> Result<PathBuf> {
    if let Ok(inside) = real.strip_prefix(mount) {
        return Ok(inside.to_path_buf());
    }
    let inside = real.strip_prefix("/")?;
    let full = mount.join(inside);
    let (a, b) = (real.metadata()?, full.metadata()?);
    ensure!(
        (a.dev(), a.ino()) == (b.dev(), b.ino()),
        "cannot work out where {} is on {}",
        real.display(),
        mount.display()
    );
    Ok(inside.to_path_buf())
}

struct Volume {
    id: Option<DriveId>,
    label: String,
    capacity: u64,
    mount: PathBuf,
}

fn diskutil_list() -> Result<Value> {
    let plist = Command::new("/usr/sbin/diskutil")
        .args(["list", "-plist"])
        .output()
        .context("running diskutil")?;
    ensure!(
        plist.status.success(),
        "diskutil failed: {}",
        String::from_utf8_lossy(&plist.stderr)
    );

    let mut plutil = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running plutil")?;
    plutil
        .stdin
        .take()
        .context("plutil has no input")?
        .write_all(&plist.stdout)?;
    let json = plutil.wait_with_output()?;
    ensure!(
        json.status.success(),
        "plutil could not read diskutil's list"
    );
    serde_json::from_slice(&json.stdout).context("reading diskutil's list")
}

fn parse_volumes(list: &Value) -> Result<Vec<Volume>> {
    let disks = list["AllDisksAndPartitions"]
        .as_array()
        .context("diskutil's list has no disks")?;
    let children = |disk: &'_ Value, key: &str| disk[key].as_array().cloned().unwrap_or_default();
    disks
        .iter()
        .flat_map(|disk| {
            let mut volumes = vec![disk.clone()];
            volumes.extend(children(disk, "Partitions"));
            volumes.extend(children(disk, "APFSVolumes"));
            volumes
        })
        .filter_map(|v| {
            let mount = PathBuf::from(v["MountPoint"].as_str()?);
            holds_files(&mount).then(|| parse_volume(&v, mount))
        })
        .collect()
}

fn holds_files(mount: &Path) -> bool {
    mount == Path::new(MAC_DATA)
        || (mount != Path::new("/") && !mount.starts_with("/System/Volumes"))
}

fn parse_volume(v: &Value, mount: PathBuf) -> Result<Volume> {
    let missing = |what: &str| format!("diskutil gives no {what} for {}", mount.display());
    Ok(Volume {
        id: v["VolumeUUID"].as_str().map(DriveId::new).transpose()?,
        label: v["VolumeName"]
            .as_str()
            .with_context(|| missing("name"))?
            .to_string(),
        capacity: v["Size"].as_u64().with_context(|| missing("size"))?,
        mount,
    })
}

struct Mount {
    mount: PathBuf,
    filesystem: String,
}

fn statfs(path: &Path) -> Result<Mount> {
    let c_path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `statfs` is plain data, for which all zeroes is a valid value; the call gets a
    // NUL-terminated path and a buffer of the right type, both alive throughout.
    let (code, info) = unsafe {
        let mut info: libc::statfs = std::mem::zeroed();
        (libc::statfs(c_path.as_ptr(), &mut info), info)
    };
    if code != 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("finding the volume of {}", path.display()));
    }
    // SAFETY: the kernel NUL-terminates both fixed-size arrays, and `info` outlives the borrows.
    let (mount, filesystem) = unsafe {
        (
            CStr::from_ptr(info.f_mntonname.as_ptr()),
            CStr::from_ptr(info.f_fstypename.as_ptr()),
        )
    };
    Ok(Mount {
        mount: PathBuf::from(OsStr::from_bytes(mount.to_bytes())),
        filesystem: filesystem.to_str()?.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "00000000-0000-0000-0000-00000000000A";
    const B: &str = "00000000-0000-0000-0000-00000000000B";

    fn mounted(id: &str, label: &str, mount: &str) -> MountedDrive {
        MountedDrive {
            drive: Drive {
                id: DriveId::new(id).unwrap(),
                label: label.into(),
                filesystem: "apfs".into(),
                capacity: 1,
            },
            mount: mount.into(),
        }
    }

    #[test]
    fn reads_apfs_and_partitioned_volumes_and_skips_macos() {
        let list = json!({"AllDisksAndPartitions": [
            {"DeviceIdentifier": "disk3", "Size": 5, "APFSVolumes": [
                {"MountPoint": "/", "VolumeName": "Macintosh HD", "VolumeUUID": B, "Size": 5},
                {"MountPoint": "/System/Volumes/VM", "VolumeName": "VM", "VolumeUUID": B, "Size": 5},
                {"MountPoint": MAC_DATA, "VolumeName": "Data", "VolumeUUID": A, "Size": 5},
                {"VolumeName": "Recovery", "VolumeUUID": B, "Size": 5}]},
            {"DeviceIdentifier": "disk15", "Size": 9, "Partitions": [
                {"MountPoint": "/Volumes/Backup", "VolumeName": "Backup", "VolumeUUID": B, "Size": 8}]},
            {"DeviceIdentifier": "disk16", "MountPoint": "/Volumes/CARD", "VolumeName": "CARD", "Size": 7},
        ]});
        let got: Vec<_> = parse_volumes(&list)
            .unwrap()
            .into_iter()
            .map(|v| (v.label, v.id.map(|id| id.to_string()), v.capacity))
            .collect();
        assert_eq!(
            got,
            [
                ("Data".into(), Some(A.into()), 5),
                ("Backup".into(), Some(B.into()), 8),
                ("CARD".into(), None, 7),
            ]
        );
    }

    #[test]
    fn same_label_drives_are_told_apart_and_clones_refused() {
        let one = mounted(A, "BF_1", "/Volumes/BF_1");
        let two = mounted(B, "BF_1", "/Volumes/BF_1 1");
        let drives = MountedDrives {
            drives: vec![one.clone(), two.clone()],
            unidentified: vec![],
        };
        assert_eq!(drives.find(&two.drive.id).unwrap(), Some(&two));

        let clones = MountedDrives {
            drives: vec![one.clone(), mounted(A, "BF_1", "/Volumes/BF_1 1")],
            unidentified: vec![],
        };
        let error = clones.find(&one.drive.id).unwrap_err().to_string();
        assert!(error.contains("same volume UUID"), "{error}");
        assert_eq!(clones.find(&two.drive.id).unwrap(), None);
    }

    fn fake_drive_for(dir: &Path) -> MountedDrives {
        let mount = statfs(dir).unwrap().mount;
        MountedDrives {
            drives: vec![mounted(A, "Fake", mount.to_str().unwrap())],
            unidentified: vec![],
        }
    }

    #[test]
    fn awkward_paths_come_back_to_the_same_file() {
        let dir = tempfile::tempdir().unwrap();
        let drives = fake_drive_for(dir.path());
        for name in [
            "DAY 1 ",
            " lead",
            "A:B",
            "caf\u{e9}",
            "cafe\u{301}s",
            "it's \"x\"",
        ] {
            let folder = dir.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("A.MP4"), name).unwrap();

            let (drive, inside) = drives.locate(&folder.join("A.MP4")).unwrap();
            let stored = DrivePath::from_path(&inside).unwrap();
            assert!(stored.as_str().ends_with(&format!("/{name}/A.MP4")));
            let back = std::fs::read_to_string(drive.absolute(&stored)).unwrap();
            assert_eq!(back, name);
        }
    }

    #[test]
    fn a_path_typed_differently_is_the_same_place() {
        let dir = tempfile::tempdir().unwrap();
        let drives = fake_drive_for(dir.path());
        std::fs::create_dir(dir.path().join("caf\u{e9}")).unwrap();
        let typed = dir.path().join("cafe\u{301}");
        if !typed.exists() {
            return; // a volume that keeps the two spellings apart
        }
        let (_, inside) = drives.locate(&typed).unwrap();
        assert!(inside.ends_with("caf\u{e9}"), "{inside:?}");
    }

    #[test]
    fn a_volume_without_a_uuid_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let drives = MountedDrives {
            drives: vec![],
            unidentified: vec![statfs(dir.path()).unwrap().mount],
        };
        let error = drives.locate(dir.path()).unwrap_err().to_string();
        assert!(error.contains("no UUID"), "{error}");
    }

    #[test]
    #[ignore = "reads this Mac's real drives; run by hand"]
    fn print_mounted_drives() {
        let drives = MountedDrives::list().unwrap();
        println!("{drives:#?}");
        for path in [
            "/Volumes/BF_1",
            "/Volumes/Bad Feminist Backup",
            "/Users",
            "/",
        ] {
            println!("{path}: {:?}", drives.locate(Path::new(path)));
        }
    }
}
