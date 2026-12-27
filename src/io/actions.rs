//! The two things that can be done to a file on a target drive: copy one there, or rename one that is
//! there (plan §2.4). Neither can overwrite or lose anything, and a copy gets its name only once it has
//! been read back from the drive.

use crate::core::drive::DrivePath;
use crate::core::hash::FullHash;
use crate::core::location::FileRecord;
use crate::core::partial::{mismatch_name, partial_name};
use crate::core::steps::Move;
use crate::core::text;
use crate::core::tree::Place;
use crate::io::details::copy_details;
use crate::io::disk::{flush, Entry, SourceDisk, TargetDisk};
use crate::io::hash::{fingerprint_open, hash_open};
use crate::io::uncached::read_from_drive;
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::fs::{File, Metadata};
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

/// How much is read, hashed and written at a time, and how many such parts are under way.
const PART: usize = 4 * 1024 * 1024;
const PARTS: usize = 4;

/// A buffer, how much of it is used, and where that belongs in the file.
type Part = (Vec<u8>, usize, u64);

/// Moments at which a test can stop or disturb a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    PartialMade,
    /// The first part has been written.
    Writing,
    Written,
    Flushed,
    ReadBack,
    /// The file has its name, and the database does not know yet.
    Named,
    Recorded,
}

/// How an action is watched while it runs.
#[derive(Clone, Copy)]
pub struct Watch<'a> {
    pub stop: &'a AtomicBool,
    /// Told of every byte written, and of every byte read back.
    pub moved: &'a (dyn Fn(u64) + Sync),
    /// Does nothing except in tests.
    pub at: &'a (dyn Fn(Stage) -> Result<()> + Sync),
}

impl Watch<'_> {
    fn go_on(&self) -> Result<()> {
        ensure!(!self.stop.load(Ordering::Relaxed), "stopped");
        Ok(())
    }
}

pub struct CopyJob<'a> {
    pub file: &'a FileRecord,
    pub source: &'a SourceDisk,
    pub from: &'a DrivePath,
    pub target: &'a TargetDisk,
    pub to: &'a Place,
    /// Bytes to leave free on the target.
    pub reserve: u64,
    /// Every full hash the file has had, on any drive.
    pub earlier: &'a [FullHash],
}

#[derive(Debug)]
pub enum CopyEnd {
    Done {
        hash: FullHash,
        /// Where it is, as the drive spells it.
        path: DrivePath,
        notes: Vec<String>,
    },
    /// The same file is there already, going by its size and samples: such as after a crash between
    /// naming a copy and saving that.
    AlreadyThere(DrivePath),
    /// What the drive gave back is not what was written to it.
    ReadBackDiffers(String),
}

pub fn copy(job: &CopyJob, watch: Watch) -> Result<CopyEnd> {
    let CopyJob {
        file, target, to, ..
    } = job;
    job.source.check()?;
    target.as_source().check()?;
    let original = job.source.read(job.from)?;
    let before = original.metadata()?;
    check_file(&original, file)?;

    let folder = target.make_folder(to.path.folder())?;
    let name = to.path.name();
    if target.entry(&folder, name)?.is_some() {
        let there = target.reopen(&folder, name)?;
        ensure!(
            is_the_file(&there, file)?,
            "something else is already there, and nothing is ever overwritten"
        );
        return Ok(CopyEnd::AlreadyThere(target.spelled(&there, &to.path)?));
    }
    let (partial, mismatch) = (partial_name(to), mismatch_name(to));
    ensure!(
        target.entry(&folder, &mismatch)?.is_none(),
        "an earlier copy did not read back as it was written, so it is not tried again. Look into the drive's \
         health first; to allow another try, delete the hidden file {mismatch} from that folder"
    );
    target.remove_unfinished(&folder, &partial)?;
    let free = target.free()?;
    ensure!(
        free >= file.size.saturating_add(job.reserve),
        "not enough space: it needs {}, and {} is free, of which {} is to be kept free",
        text::bytes(file.size),
        text::bytes(free),
        text::bytes(job.reserve)
    );

    let copy = target.create(&folder, &partial)?;
    (watch.at)(Stage::PartialMade)?;
    let hash = write_copy(&original, &copy, file.size, watch)?;
    (watch.at)(Stage::Written)?;
    let by_name = job.source.read(job.from)?.metadata()?;
    ensure!(
        state(&before) == state(&by_name) && state(&before) == state(&original.metadata()?),
        "the source changed while it was being copied"
    );
    if let Some(other) = job.earlier.iter().find(|h| **h != hash) {
        bail!(
            "THE SOURCE IS NOT WHAT IT WAS: its full hash is {hash}, but this file was read before as {other}. \
             A copy is damaged, or two different files look alike. It was not backed up; see which with \
             `secondsticks verify`"
        );
    }
    let notes = copy_details(&original, &copy);
    flush(&copy)?;
    (watch.at)(Stage::Flushed)?;

    let written = copy.metadata()?.ino();
    drop(copy);
    let back = target.reopen(&folder, &partial)?;
    ensure!(
        back.metadata()?.ino() == written,
        "another program replaced the unfinished copy"
    );
    let progress = |bytes| {
        (watch.moved)(bytes);
        watch.go_on()
    };
    let read_back = hash_open(&back, progress).context("reading the copy back")?;
    if read_back != hash {
        target.rename((&folder, &partial), (&folder, &mismatch))?;
        flush(&folder)?;
        return Ok(CopyEnd::ReadBackDiffers(format!(
            "THE COPY DID NOT READ BACK AS IT WAS WRITTEN: {hash} was written, and {read_back} came back. The \
             drive, its cable or its case may be failing. The bad copy is kept as the hidden file {mismatch}, \
             and while it is there nothing is copied to that place"
        )));
    }
    (watch.at)(Stage::ReadBack)?;

    target.as_source().check()?;
    target.rename((&folder, &partial), (&folder, name))?;
    flush(&folder)?;
    let path = target.spelled(&back, &to.path)?;
    (watch.at)(Stage::Named)?;
    Ok(CopyEnd::Done { hash, path, notes })
}

/// Each has the path as the drive spells it.
#[derive(Debug)]
pub enum RenameEnd {
    Done(DrivePath),
    /// Nothing is at the old path, and the file is at the new one, going by its size and samples.
    AlreadyThere(DrivePath),
}

/// Gives a file a new path on its drive.
pub fn rename(target: &TargetDisk, step: &Move, watch: Watch) -> Result<RenameEnd> {
    target.as_source().check()?;
    if target.look(step.from.as_str())?.is_none() && target.look(step.to.as_str())?.is_some() {
        let there = target.as_source().read(&step.to)?;
        check_file(&there, &step.file)?;
        let path = target.spelled(&there, &step.to)?;
        return Ok(RenameEnd::AlreadyThere(path));
    }
    let file = target.as_source().read(&step.from)?;
    check_file(&file, &step.file)?;
    let number = file.metadata()?.ino();
    let from = target.make_folder(step.from.folder())?;
    let to = target.make_folder(step.to.folder())?;
    let is_it = |entry: Option<Entry>| entry.is_some_and(|e| e.number == number);
    ensure!(
        is_it(target.entry(&from, step.from.name())?),
        "it was replaced a moment ago"
    );
    // A file whose name changes only in capitals is already found under its new name.
    let there = target.entry(&to, step.to.name())?;
    ensure!(
        there.is_none() || is_it(there),
        "something is already at {:?}, and nothing is ever overwritten",
        step.to.as_str()
    );
    target.rename((&from, step.from.name()), (&to, step.to.name()))?;
    flush(&to)?;
    flush(&from)?;
    let path = target.spelled(&file, &step.to)?;
    (watch.at)(Stage::Named)?;
    Ok(RenameEnd::Done(path))
}

fn check_file(open: &File, expected: &FileRecord) -> Result<()> {
    ensure!(
        is_the_file(open, expected)?,
        "it is not the file it was at the last scan; scan it again with --redo, and make a new plan"
    );
    Ok(())
}

fn is_the_file(open: &File, expected: &FileRecord) -> Result<bool> {
    Ok(open.metadata()?.len() == expected.size && fingerprint_open(open)? == *expected)
}

/// Device, file number, size, and when its contents and its details last changed.
fn state(m: &Metadata) -> [i128; 7] {
    [
        m.dev().into(),
        m.ino().into(),
        m.len().into(),
        m.mtime().into(),
        m.mtime_nsec().into(),
        m.ctime().into(),
        m.ctime_nsec().into(),
    ]
}

/// Writes all of the source into an empty file, past macOS's memory on both sides, and returns the full
/// hash of what was read. Reading, hashing and writing each have a thread, so none waits for the others.
fn write_copy(source: &File, copy: &File, size: u64, watch: Watch) -> Result<FullHash> {
    read_from_drive(source, size)?;
    // SAFETY: the descriptor belongs to `copy`, which is open for the whole call.
    if unsafe { libc::fcntl(copy.as_raw_fd(), libc::F_NOCACHE, 1) } == -1 {
        return Err(std::io::Error::last_os_error()).context("turning off the cache");
    }
    let part = usize::try_from(size.clamp(1, PART as u64))?;
    std::thread::scope(|scope| {
        let (read, to_hash) = mpsc::channel::<Part>();
        let (hashed, to_write) = mpsc::channel::<Part>();
        let (written, to_fill) = mpsc::channel();
        for _ in 0..PARTS {
            written.send(vec![0; part])?;
        }
        // Each thread ends when the one after or before it does. A failed send means that the next has
        // stopped, and its own error says why.
        let reader = scope.spawn(move || read_parts(source, size, &to_fill, &read));
        let hasher = scope.spawn(move || {
            let mut hasher = blake3::Hasher::new();
            for (buffer, n, at) in to_hash {
                hasher.update(&buffer[..n]);
                if hashed.send((buffer, n, at)).is_err() {
                    break;
                }
            }
            FullHash::from(hasher.finalize())
        });
        let writing = write_parts(copy, to_write, written, watch);
        let read = reader
            .join()
            .map_err(|_| anyhow!("the reading stopped"))
            .and_then(|read| read);
        let hash = hasher.join().map_err(|_| anyhow!("the hashing stopped"))?;
        let (total, read) = (writing?, read?);
        ensure!(
            read == size && total == size,
            "the source gave {read} bytes instead of {size}"
        );
        Ok(hash)
    })
}

fn read_parts(
    source: &File,
    size: u64,
    to_fill: &mpsc::Receiver<Vec<u8>>,
    read: &mpsc::Sender<Part>,
) -> Result<u64> {
    let mut at = 0;
    while let Ok(mut buffer) = to_fill.recv() {
        let n = loop {
            match source.read_at(&mut buffer, at) {
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                result => break result.context("reading the source")?,
            }
        };
        if n == 0 || read.send((buffer, n, at)).is_err() {
            break;
        }
        at += n as u64;
        ensure!(at <= size, "the source grew while it was being copied");
    }
    Ok(at)
}

fn write_parts(
    copy: &File,
    to_write: mpsc::Receiver<Part>,
    written: mpsc::Sender<Vec<u8>>,
    watch: Watch,
) -> Result<u64> {
    let mut total = 0;
    for (buffer, n, at) in to_write {
        watch.go_on()?;
        copy.write_all_at(&buffer[..n], at)
            .context("writing the copy")?;
        if total == 0 {
            (watch.at)(Stage::Writing)?;
        }
        total += n as u64;
        (watch.moved)(n as u64);
        // The reader is gone once it has reached the end.
        let _ = written.send(buffer);
    }
    Ok(total)
}
