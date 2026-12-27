//! Makes reads come from the drive. macOS keeps what it has read in memory, and a full hash of that
//! would say nothing about the drive (plan §3.8).

use anyhow::{Context, Result};
use std::fs::File;
use std::io::Error;
use std::os::fd::AsRawFd;

/// Drops what memory holds of the file, and keeps reads through `file` from being remembered.
/// Turning the cache off is not enough alone: pages already in it would still be returned.
pub fn read_from_drive(file: &File, size: u64) -> Result<()> {
    // SAFETY: the descriptor belongs to `file`, which is open for the whole call.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) } == -1 {
        return Err(Error::last_os_error()).context("turning off the cache");
    }
    if size == 0 {
        return Ok(());
    }
    let map = Map::new(file, size)?;
    // MS_SYNC matters: without it, anything another program wrote to the file that has not reached
    // the drive yet would be thrown away.
    // SAFETY: the range is exactly the one mapped, and nothing reads or writes through it.
    if unsafe { libc::msync(map.start, map.length, libc::MS_SYNC | libc::MS_INVALIDATE) } != 0 {
        return Err(Error::last_os_error()).context("clearing the file from memory");
    }
    Ok(())
}

/// A read-only view of a whole file. Its memory is never touched, so a file that shrinks or a drive
/// that disappears cannot crash the program.
struct Map {
    start: *mut libc::c_void,
    length: usize,
}

impl Map {
    fn new(file: &File, size: u64) -> Result<Self> {
        let length = usize::try_from(size)?;
        // SAFETY: the kernel picks an unused address, and the descriptor is open during the call.
        let start = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                length,
                libc::PROT_READ,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if start == libc::MAP_FAILED {
            return Err(Error::last_os_error()).context("mapping the file");
        }
        Ok(Self { start, length })
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: this is the range `mmap` returned, and it is unmapped only here.
        unsafe { libc::munmap(self.start, self.length) };
    }
}

/// How many of the file's pages are in memory.
#[cfg(test)]
pub fn pages_in_memory(file: &File, size: u64) -> usize {
    let map = Map::new(file, size).unwrap();
    // SAFETY: a plain query with no arguments that could be invalid.
    let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap();
    let mut pages: Vec<libc::c_char> = vec![0; map.length.div_ceil(page)];
    // SAFETY: the range is mapped, and `pages` has one byte for each page of it.
    let code = unsafe { libc::mincore(map.start, map.length, pages.as_mut_ptr()) };
    assert_eq!(code, 0, "{}", Error::last_os_error());
    let resident = |p: &&libc::c_char| i32::from(**p) & libc::MINCORE_INCORE != 0;
    pages.iter().filter(resident).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    const SIZE: usize = 8 * 1024 * 1024;

    #[test]
    fn a_cached_file_is_dropped_and_not_cached_again() {
        let mut temp = tempfile::NamedTempFile::new().unwrap();
        temp.write_all(&vec![7; SIZE]).unwrap();
        let mut contents = Vec::new();
        let mut file = File::open(temp.path()).unwrap();
        file.read_to_end(&mut contents).unwrap();
        assert!(pages_in_memory(&file, SIZE as u64) > 0, "nothing to drop");

        let mut file = File::open(temp.path()).unwrap();
        read_from_drive(&file, SIZE as u64).unwrap();
        assert_eq!(pages_in_memory(&file, SIZE as u64), 0);
        contents.clear();
        file.read_to_end(&mut contents).unwrap();
        assert_eq!(contents, vec![7; SIZE], "unsaved writes must survive");
        assert_eq!(pages_in_memory(&file, SIZE as u64), 0);
    }

    #[test]
    fn an_empty_file_needs_nothing() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        read_from_drive(temp.as_file(), 0).unwrap();
    }
}
