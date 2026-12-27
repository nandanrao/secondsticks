//! Copies what macOS keeps about a file besides its contents: its dates and extended attributes. Neither
//! is worth failing a copy for, so what could not be done is returned as notes.

use anyhow::{Context, Result};
use std::fs::File;
use std::io::Error;
use std::os::fd::AsRawFd;
use std::os::macos::fs::MetadataExt;

pub fn copy_details(source: &File, copy: &File) -> Vec<String> {
    let attributes = copy_attributes(source, copy).context("extended attributes were not copied");
    // Last, because writing attributes can change the dates.
    let dates = copy_dates(source, copy).context("dates were not copied");
    let failed = [attributes, dates].into_iter().filter_map(Result::err);
    failed.map(|e| format!("{e:#}")).collect()
}

fn copy_attributes(source: &File, copy: &File) -> Result<()> {
    // SAFETY: both descriptors belong to open files, and a null state is allowed. The source is only
    // read.
    let code = unsafe {
        libc::fcopyfile(
            source.as_raw_fd(),
            copy.as_raw_fd(),
            std::ptr::null_mut(),
            libc::COPYFILE_XATTR,
        )
    };
    done(code)
}

fn copy_dates(source: &File, copy: &File) -> Result<()> {
    let from = source.metadata()?;
    let time = |tv_sec, tv_nsec| libc::timespec { tv_sec, tv_nsec };
    // In the order of the attributes' bits, as the kernel reads them.
    let mut dates = [
        time(from.st_birthtime(), from.st_birthtime_nsec()),
        time(from.st_mtime(), from.st_mtime_nsec()),
    ];
    // SAFETY: `attrlist` is plain data, for which all zeroes is a valid value.
    let mut wanted: libc::attrlist = unsafe { std::mem::zeroed() };
    wanted.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    wanted.commonattr = libc::ATTR_CMN_CRTIME | libc::ATTR_CMN_MODTIME;
    // SAFETY: the descriptor belongs to `copy`, and the size is that of the buffer.
    let code = unsafe {
        libc::fsetattrlist(
            copy.as_raw_fd(),
            std::ptr::addr_of_mut!(wanted).cast(),
            dates.as_mut_ptr().cast(),
            std::mem::size_of_val(&dates),
            0,
        )
    };
    done(code)
}

fn done(code: libc::c_int) -> Result<()> {
    match code {
        0 => Ok(()),
        _ => Err(Error::last_os_error().into()),
    }
}
