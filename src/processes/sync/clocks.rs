//! Where one file should lie in another, going by their devices' clocks.
//!
//! `days` knows how far apart two clocks are to within some seconds. Once some pairs of a day are matched by sound,
//! those say it exactly, for that day.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::processes::days::clock::{fold, Clock};
use std::collections::BTreeMap;

/// Matched pairs this close together agree on how far apart two clocks are.
const AGREE_S: f64 = 3.0;
const ENOUGH: usize = 3;
/// How far a file may be from where the clocks put it, once they are exactly known. Some recorders can add the
/// seconds before the button was pressed, without always saying so in the start time.
const EXACT_S: f64 = 6.0;
/// Nearly every file is this close.
pub const NEAR_S: f64 = 2.0;
const ROUGH_S: f64 = 20.0;

/// One device on one day.
pub type OneDevice = (String, String);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expected {
    pub offset_s: f64,
    pub give_or_take_s: f64,
}

impl Expected {
    pub fn is_exact(&self) -> bool {
        self.give_or_take_s <= EXACT_S
    }

    pub fn fits(&self, offset_s: f64) -> bool {
        (offset_s - self.offset_s).abs() <= self.give_or_take_s
    }
}

/// How far into the clip the sound starts if both clocks were right.
pub fn by_the_clocks(clip: Clock, sound: Clock) -> Option<f64> {
    match (clip, sound) {
        (Clock::Date(clip), Clock::Date(sound)) => Some(sound - clip),
        (Clock::Timecode { at, day }, Clock::Date(sound)) => Some(fold(sound - at, Some(day))),
        _ => None,
    }
}

fn day_length(clip: Clock) -> Option<f64> {
    match clip {
        Clock::Date(_) => None,
        Clock::Timecode { day, .. } => Some(day),
    }
}

/// How far wrong the clocks of a camera and a recorder are together, by day and by the two devices.
#[derive(Debug, Default)]
pub struct Corrections {
    rough: BTreeMap<(OneDevice, OneDevice), f64>,
    exact: BTreeMap<(OneDevice, OneDevice), f64>,
}

impl Corrections {
    pub fn add_rough(&mut self, clip: &OneDevice, sound: &OneDevice, correction_s: f64) {
        self.rough
            .insert((clip.clone(), sound.clone()), correction_s);
    }

    /// `matched`: for each matched pair, what must be added to [`by_the_clocks`] to get the true offset.
    pub fn learn(
        &mut self,
        clip: &OneDevice,
        sound: &OneDevice,
        matched: &[f64],
        day: Option<f64>,
    ) {
        let near = |with: f64| -> Vec<f64> {
            let each = matched.iter().map(|m| with + fold(m - with, day));
            each.filter(|m| (m - with).abs() <= AGREE_S).collect()
        };
        let Some(mut best) = matched.iter().map(|m| near(*m)).max_by_key(Vec::len) else {
            return;
        };
        best.sort_by(f64::total_cmp);
        let middle = best[best.len() / 2];
        let is_other = |m: &&f64| fold(**m - middle, day).abs() > 2.0 * AGREE_S;
        let next = matched
            .iter()
            .filter(is_other)
            .map(|m| near(*m).len())
            .max();
        if best.len() >= ENOUGH && best.len() >= 2 * next.unwrap_or(0) {
            self.exact.insert((clip.clone(), sound.clone()), middle);
        }
    }

    pub fn expected(
        &self,
        clip: (&OneDevice, Option<Clock>),
        sound: (&OneDevice, Option<Clock>),
    ) -> Option<Expected> {
        let raw = by_the_clocks(clip.1?, sound.1?)?;
        let devices = (clip.0.clone(), sound.0.clone());
        let (correction, give_or_take_s) = match self.exact.get(&devices) {
            Some(exact) => (exact, EXACT_S),
            None => (self.rough.get(&devices)?, ROUGH_S),
        };
        Some(Expected {
            offset_s: fold(raw + correction, day_length(clip.1?)),
            give_or_take_s,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: f64 = 86486.4;

    fn device(name: &str) -> OneDevice {
        ("1".into(), name.into())
    }

    fn expected(corrections: &Corrections, at: f64, sound: f64) -> Option<Expected> {
        let clip = Clock::Timecode { at, day: DAY };
        corrections.expected(
            (&device("A"), Some(clip)),
            (&device("F3"), Some(Clock::Date(sound))),
        )
    }

    #[test]
    fn matched_pairs_say_exactly_how_far_apart_the_clocks_are() {
        let mut corrections = Corrections::default();
        assert_eq!(expected(&corrections, 100.0, 90.0), None);
        corrections.add_rough(&device("A"), &device("F3"), 8.0);
        assert!(!expected(&corrections, 100.0, 90.0).unwrap().is_exact());
        // One is wrong, and one is a whole turn of the clock away.
        let matched = [12.0, 12.4, 13.1 + DAY, -800.0];
        corrections.learn(&device("A"), &device("F3"), &matched, Some(DAY));
        let found = expected(&corrections, 100.0, 90.0).unwrap();
        assert!(
            found.is_exact() && found.fits(2.4) && !found.fits(10.0),
            "{found:?}"
        );
        // The camera's clock came round between them.
        assert!(expected(&corrections, DAY - 1.0, DAY + 1.0)
            .unwrap()
            .fits(14.4));
    }

    #[test]
    fn a_few_scattered_matches_teach_nothing() {
        let mut corrections = Corrections::default();
        corrections.learn(
            &device("A"),
            &device("F3"),
            &[1.0, 2.0, 50.0, 90.0, 400.0],
            None,
        );
        assert!(expected(&corrections, 0.0, 0.0).is_none());
    }
}
