//! `transcribe`: write out the speech in every file with sound (plan §5.5).
//!
//! `select` picks the files. For each, `io/audio` makes a small copy of the sound and `io/gemini` sends it.
//! `request` and `response` are what is asked and what comes back; `models` has what each model costs.

pub mod command;
pub mod io;
pub mod models;
pub mod phrases;
pub mod request;
pub mod response;
pub mod select;
