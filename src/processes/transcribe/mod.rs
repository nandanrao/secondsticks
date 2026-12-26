//! `transcribe`: write out the speech in every file with sound (plan §5.5).
//!
//! `io` makes a small copy of the sound. `request` and `response` are what is asked and what comes back.

pub mod command;
pub mod io;
pub mod phrases;
pub mod request;
pub mod response;
