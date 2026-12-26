//! `undo`: list recent runs, or take one back (plan §5.12).
//!
//! Which runs rest on which, and the deleting itself, are in `utils/database/runs.rs`: they cover every table.

pub mod command;
pub mod summary;
