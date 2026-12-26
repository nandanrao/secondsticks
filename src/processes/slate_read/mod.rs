//! `slate read`: what each slate says, and the moment it closes (plan §5.7).
//!
//! `group` turns the finds of one file into slates. By sound, `spoken` reads the words and `claps` finds the clap.
//! By picture, `board` reads the slate and `closing` finds the frame where it shuts. None of the four sees what
//! another said, so that they can check each other in `unsettled`.

pub mod board;
pub mod claps;
pub mod closing;
pub mod command;
pub mod group;
pub mod io;
pub mod spoken;
pub mod unsettled;
