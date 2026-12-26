//! `slate find`: where every slate is, not what it says (plan §5.6).
//!
//! `sound` looks for announcements in the transcript, `picture` for slates in one frame a second. Neither
//! depends on the other.

pub mod command;
pub mod picture;
pub mod sound;
