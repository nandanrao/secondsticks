//! Where every file is, and where it has been (plan §3.3).
//!
//! `changes` works out what happened between two scans; `io` keeps the `locations` table. `scan` is the
//! only command that adds to it.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

pub mod changes;
pub mod io;

/// A place a file is now.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    pub file_id: String,
    pub path: String,
}

/// One row of the table: a file was seen at a path, or was no longer there.
#[derive(Debug, Clone, PartialEq)]
pub struct LocationEvent {
    pub file_id: String,
    pub path: String,
    pub missing: bool,
    pub recorded_at: String,
}
