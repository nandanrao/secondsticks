//! `sync`: which sound was recorded during which clip, and exactly how they line up (plan §5.14).
//!
//! The sound itself decides, compared for every clip and sound file of a day. The clocks and the slates check it,
//! and fill in where the sound cannot say.

pub mod clocks;
pub mod command;
pub mod correlate;
pub mod decide;
pub mod io;
pub mod settle;
pub mod slates;
