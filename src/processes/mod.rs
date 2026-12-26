//! One folder for each process, holding everything only it uses.
//!
//! `io.rs`, `io/` and `command.rs` do the reading and saving; every other file is pure. A process may use
//! those above it in the list in `tests/structure.rs`, and anything in `utils`.

pub mod annotate;
pub mod catalog;
pub mod days;
pub mod describe;
pub mod export;
pub mod init;
pub mod locations;
pub mod pair;
pub mod proxies;
pub mod proxy;
pub mod scan;
pub mod show;
pub mod slate_find;
pub mod slate_read;
pub mod sync;
pub mod takes;
pub mod transcribe;
pub mod undo;
