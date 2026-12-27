//! Drives held open, and the only code that changes one (plan §2.4).
//!
//! Everything is found from an open handle on the top of the drive, never from its mount point. If the
//! drive is pulled out, the handle fails, so nothing can end up on the Mac's own disk in a folder that
//! happens to have the same name. Links are never followed.

use crate::core::drive::{DrivePath, DriveRole};
use crate::core::names::NameKey;
use crate::core::partial::is_unfinished;
use crate::io::drives::{uuid_of, MountedDrive};
use anyhow::{bail, ensure, Context, Result};
use std::ffi::{c_int, CStr, CString, OsStr};
use std::fs::File;
use std::io::{Error, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// From <sys/stdio.h>: fail if a link is anywhere on either path.
const RENAME_NOFOLLOW_ANY: libc::c_uint = 0x10;
const FOLDER: c_int = libc::O_RDONLY | libc::O_DIRECTORY;

type StillHere = Box<dyn Fn(&File) -> Result<()> + Send + Sync>;

/// A drive that can only be read from.
pub struct SourceDisk {
    label: String,
    mount: PathBuf,
    root: File,
    device: u64,
    still_here: StillHere,
}

/// A drive marked `backup`, which can also be written to. Nothing else has a function that changes a
/// drive.
pub struct TargetDisk(SourceDisk);

impl SourceDisk {
    pub fn open(drive: &MountedDrive) -> Result<Self> {
        let mounted = drive.clone();
        let still_here = move |root: &File| {
            ensure!(
                uuid_of(root).is_ok_and(|id| id == mounted.drive.id),
                "{} was unplugged",
                mounted.drive.label
            );
            mounted.check_still_here()
        };
        Self::with_check(drive, Box::new(still_here))
    }

    /// A folder standing in for a drive.
    #[cfg(test)]
    pub fn folder(drive: &MountedDrive) -> Result<Self> {
        Self::with_check(drive, Box::new(|_| Ok(())))
    }

    fn with_check(drive: &MountedDrive, still_here: StillHere) -> Result<Self> {
        let path = CString::new(drive.mount.as_os_str().as_bytes())?;
        let flags = FOLDER | libc::O_NOFOLLOW_ANY | libc::O_CLOEXEC;
        // SAFETY: the path is NUL-terminated and lives through the call.
        let root = owned(unsafe { libc::open(path.as_ptr(), flags) })
            .with_context(|| format!("opening {}", drive.mount.display()))?;
        let disk = Self {
            label: drive.drive.label.clone(),
            mount: drive.mount.clone(),
            device: root.metadata()?.dev(),
            root,
            still_here,
        };
        disk.check()?;
        Ok(disk)
    }

    /// Fails unless this handle is still on the same volume, and that volume is still plugged in.
    pub fn check(&self) -> Result<()> {
        (self.still_here)(&self.root)
    }

    pub fn absolute(&self, path: &DrivePath) -> PathBuf {
        self.mount.join(path.as_str())
    }

    /// Opens a file for reading.
    pub fn read(&self, path: &DrivePath) -> Result<File> {
        let file = self
            .open_at(&self.root, path.as_str(), libc::O_RDONLY | libc::O_NONBLOCK)
            .with_context(|| format!("opening {}", self.absolute(path).display()))?;
        ensure!(
            file.metadata()?.is_file(),
            "{} is not a file",
            self.absolute(path).display()
        );
        Ok(file)
    }

    /// Opens something on this drive, and never on another one mounted inside it.
    fn open_at(&self, folder: &File, path: &str, flags: c_int) -> Result<File> {
        let path = CString::new(path)?;
        let flags = flags | libc::O_NOFOLLOW_ANY | libc::O_CLOEXEC;
        let mode: c_int = 0o644;
        // SAFETY: the descriptor belongs to `folder`, and the path is NUL-terminated. The mode is only
        // read with O_CREAT.
        let opened = unsafe { libc::openat(folder.as_raw_fd(), path.as_ptr(), flags, mode) };
        let file = owned(opened)?;
        ensure!(
            file.metadata()?.dev() == self.device,
            "it is on another drive, mounted inside {}",
            self.label
        );
        Ok(file)
    }
}

/// What has a name in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub is_file: bool,
    pub is_folder: bool,
    pub size: u64,
    /// The file system's own number for it, which stays when it is renamed.
    pub number: u64,
}

impl TargetDisk {
    pub fn open(drive: &MountedDrive, role: Option<DriveRole>) -> Result<Self> {
        Self::allow(SourceDisk::open(drive)?, drive, role)
    }

    #[cfg(test)]
    pub fn folder(drive: &MountedDrive, role: Option<DriveRole>) -> Result<Self> {
        Self::allow(SourceDisk::folder(drive)?, drive, role)
    }

    fn allow(disk: SourceDisk, drive: &MountedDrive, role: Option<DriveRole>) -> Result<Self> {
        ensure!(
            role == Some(DriveRole::Backup),
            "{} is not marked as a backup, so nothing is written to it",
            disk.label
        );
        let filesystem = &drive.drive.filesystem;
        ensure!(
            matches!(filesystem.as_str(), "apfs" | "hfs"),
            "{} is formatted as {filesystem}. Only APFS and Mac OS Extended can rename a file with no chance of \
             overwriting another",
            disk.label
        );
        Ok(Self(disk))
    }

    pub fn as_source(&self) -> &SourceDisk {
        &self.0
    }

    /// Bytes free for this user.
    pub fn free(&self) -> Result<u64> {
        // SAFETY: `statfs` is plain data, for which all zeroes is a valid value, and the descriptor
        // belongs to `root`.
        let (code, info) = unsafe {
            let mut info: libc::statfs = std::mem::zeroed();
            (libc::fstatfs(self.0.root.as_raw_fd(), &mut info), info)
        };
        check(code).with_context(|| format!("asking {} for its free space", self.0.label))?;
        Ok(info.f_bavail * u64::from(info.f_bsize))
    }

    /// Opens a folder, making it and those above it if they are not there.
    pub fn make_folder(&self, path: &str) -> Result<File> {
        let mut folder = self.0.open_at(&self.0.root, ".", FOLDER)?;
        let context = || format!("opening the folder {path:?} on {}", self.0.label);
        for name in path.split('/').filter(|name| !name.is_empty()) {
            let c_name = CString::new(name)?;
            // SAFETY: the descriptor belongs to `folder`, and the name is NUL-terminated.
            match check(unsafe { libc::mkdirat(folder.as_raw_fd(), c_name.as_ptr(), 0o755) }) {
                Ok(()) => flush(&folder)?,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).with_context(context),
            }
            folder = self
                .0
                .open_at(&folder, name, FOLDER)
                .with_context(context)?;
        }
        Ok(folder)
    }

    /// What is at a path. A link on the way to it is followed, so this is for looking only.
    pub fn look(&self, path: &str) -> Result<Option<Entry>> {
        self.entry(&self.0.root, path)
    }

    pub fn entry(&self, folder: &File, name: &str) -> Result<Option<Entry>> {
        let c_name = CString::new(name)?;
        // SAFETY: `stat` is plain data, for which all zeroes is a valid value; the descriptor belongs to
        // `folder`, and the name is NUL-terminated.
        let (code, info) = unsafe {
            let mut info: libc::stat = std::mem::zeroed();
            let flags = libc::AT_SYMLINK_NOFOLLOW;
            let code = libc::fstatat(folder.as_raw_fd(), c_name.as_ptr(), &mut info, flags);
            (code, info)
        };
        match check(code) {
            Ok(()) => Ok(Some(Entry {
                is_file: info.st_mode & libc::S_IFMT == libc::S_IFREG,
                is_folder: info.st_mode & libc::S_IFMT == libc::S_IFDIR,
                size: u64::try_from(info.st_size)?,
                number: info.st_ino,
            })),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                Ok(None)
            }
            Err(e) => Err(e).with_context(|| format!("looking for {name:?} on {}", self.0.label)),
        }
    }

    /// Makes an empty file, and fails if anything has that name.
    pub fn create(&self, folder: &File, name: &str) -> Result<File> {
        let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL;
        self.0
            .open_at(folder, name, flags)
            .with_context(|| format!("making {name:?} on {}", self.0.label))
    }

    pub fn reopen(&self, folder: &File, name: &str) -> Result<File> {
        self.0
            .open_at(folder, name, libc::O_RDONLY)
            .with_context(|| format!("opening {name:?} on {}", self.0.label))
    }

    /// Gives a file another name on this drive, and fails if anything else has that name. Changing only
    /// capitals works.
    pub fn rename(&self, from: (&File, &str), to: (&File, &str)) -> Result<()> {
        let (from_name, to_name) = (CString::new(from.1)?, CString::new(to.1)?);
        // SAFETY: the descriptors belong to open folders, and both names are NUL-terminated.
        check(unsafe {
            libc::renameatx_np(
                from.0.as_raw_fd(),
                from_name.as_ptr(),
                to.0.as_raw_fd(),
                to_name.as_ptr(),
                libc::RENAME_EXCL | RENAME_NOFOLLOW_ANY,
            )
        })
        .with_context(|| format!("renaming {:?} to {:?} on {}", from.1, to.1, self.0.label))
    }

    /// The only thing that removes a file, and only one with the exact name of an unfinished copy.
    pub fn remove_unfinished(&self, folder: &File, name: &str) -> Result<()> {
        ensure!(
            is_unfinished(name),
            "refusing to remove {name:?}: this is a bug"
        );
        match self.entry(folder, name)? {
            None => return Ok(()),
            Some(entry) if !entry.is_file => bail!("{name:?} on {} is not a file", self.0.label),
            Some(_) => {}
        }
        let c_name = CString::new(name)?;
        // SAFETY: the descriptor belongs to `folder`, and the name is NUL-terminated.
        check(unsafe { libc::unlinkat(folder.as_raw_fd(), c_name.as_ptr(), 0) })
            .with_context(|| format!("removing {name:?} from {}", self.0.label))
    }

    /// The path of an open file as this drive spells it: HFS+ changes accents, and folders that were
    /// already there keep their capitals. Fails if it is not at `expected`.
    pub fn spelled(&self, file: &File, expected: &DrivePath) -> Result<DrivePath> {
        let mut buffer: [libc::c_char; libc::PATH_MAX as usize] = [0; libc::PATH_MAX as usize];
        let start = buffer.as_mut_ptr();
        // SAFETY: the descriptor belongs to `file`, and the kernel writes a NUL-terminated path of at
        // most PATH_MAX bytes.
        check(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, start) })
            .with_context(|| format!("asking where {expected:?} is"))?;
        // SAFETY: the call succeeded, so the buffer holds a NUL-terminated path, and it outlives the borrow.
        let path = unsafe { CStr::from_ptr(buffer.as_ptr()) };
        let path = Path::new(OsStr::from_bytes(path.to_bytes()));
        let spelled = DrivePath::from_path(path.strip_prefix(&self.0.mount)?)?;
        ensure!(
            NameKey::new(spelled.as_str()) == NameKey::new(expected.as_str()),
            "{expected:?} ended up as {spelled:?}"
        );
        Ok(spelled)
    }
}

/// Waits until the drive itself has saved everything, which an ordinary sync does not.
pub fn flush(file: &File) -> Result<()> {
    // SAFETY: the descriptor belongs to `file`, and this command takes no argument.
    check(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_FULLFSYNC) })
        .context("making sure the drive has saved everything")
}

fn owned(descriptor: c_int) -> std::io::Result<File> {
    check(descriptor)?;
    // SAFETY: the kernel just gave out this descriptor, and nothing else has it.
    Ok(unsafe { File::from_raw_fd(descriptor) })
}

fn check(code: c_int) -> std::io::Result<()> {
    match code {
        -1 => Err(Error::last_os_error()),
        _ => Ok(()),
    }
}
