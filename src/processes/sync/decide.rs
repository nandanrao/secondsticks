//! Which sound was recorded during which clip, from the evidence (plan §5.14).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::clocks::{Expected, NEAR_S};
use super::correlate::Fit;
use super::slates::{compare, offset, Reading};
use serde_json::{json, Map, Value};

/// A match over the whole of two files is taken from here up. No wrong one came near it on the first film.
pub const CLEAR: f64 = 1.5;
/// Near where the clocks say it should be, there are far fewer places to be wrong.
const CLEAR_NEARBY: f64 = 1.25;
const TALL_NEARBY: f64 = 7.0;
/// Some seconds from there, a match must be clearer than usual.
const CLEAR_FURTHER: f64 = 1.7;
/// Claps further apart than two frames do not confirm each other.
const CLAPS_AGREE_S: f64 = 0.1;
/// Going by the clock alone, at least this much of the shorter file must overlap the other.
const OVERLAP: f64 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    /// `None` if they were recorded together, but how they line up is not known.
    pub offset_s: Option<f64>,
    pub source: &'static str,
    pub value: Value,
}

/// Everything known about one clip and one sound file of the same day.
#[derive(Debug, Clone, Default)]
pub struct Evidence<'a> {
    pub clip_s: f64,
    pub sound_s: f64,
    pub fit: Option<Fit>,
    /// The file it was lined up through, if the clip's own sound was not clear enough.
    pub through: Option<&'a str>,
    pub expected: Option<Expected>,
    pub clip_slates: &'a [Reading],
    pub sound_slates: &'a [Reading],
}

pub fn is_clear(fit: &Fit) -> bool {
    fit.clear_of_next >= CLEAR
}

/// Whether two files overlap enough that they were probably meant to.
pub fn overlaps(offset_s: f64, clip_s: f64, sound_s: f64) -> bool {
    let shared = (offset_s + sound_s).min(clip_s) - offset_s.max(0.0);
    shared >= OVERLAP * clip_s.min(sound_s)
}

/// Whether a match can be believed, given where the clocks put it. The nearer it is, the less clear it has to be.
/// Where the clocks are exactly known, it must be there: steady hum can look like a very clear match, but at the wrong
/// time.
pub fn is_believable(fit: &Fit, expected: Option<Expected>) -> bool {
    let Some(expected) = expected.filter(Expected::is_exact) else {
        return is_clear(fit);
    };
    let apart = (fit.offset_s - expected.offset_s).abs();
    if apart <= NEAR_S {
        fit.clear_of_next >= CLEAR_NEARBY && fit.height >= TALL_NEARBY
    } else {
        expected.fits(fit.offset_s) && fit.clear_of_next >= CLEAR_FURTHER
    }
}

/// `None` if nothing says they belong together.
pub fn decide(evidence: &Evidence) -> Option<Decision> {
    if let Some(fit) = &evidence.fit {
        return Some(by_sound(evidence, fit));
    }
    let in_place = |o: f64| evidence.expected.is_none_or(|e| e.fits(o));
    if let Some(offset_s) = offset(evidence.clip_slates, evidence.sound_slates) {
        if in_place(offset_s) && overlaps(offset_s, evidence.clip_s, evidence.sound_s) {
            let confidence = if evidence.expected.is_some() {
                0.8
            } else {
                0.6
            };
            return Some(Decision {
                offset_s: Some(round(offset_s)),
                source: "slate",
                value: json!({"same_slate": true, "confidence": confidence}),
            });
        }
    }
    let expected = evidence.expected?;
    overlaps(expected.offset_s, evidence.clip_s, evidence.sound_s).then(|| Decision {
        offset_s: None,
        source: "clock",
        value: json!({
            "about_s": (expected.offset_s * 10.0).round() / 10.0,
            "confidence": if expected.is_exact() { 0.7 } else { 0.4 },
        }),
    })
}

fn by_sound(evidence: &Evidence, fit: &Fit) -> Decision {
    let said = compare(evidence.clip_slates, evidence.sound_slates, fit.offset_s);
    let mut value = Map::new();
    let two = |v: f64| (v * 100.0).round() / 100.0;
    value.insert("clear_of_next".into(), json!(two(fit.clear_of_next)));
    value.insert("height".into(), json!(two(fit.height)));
    let mut sure = 1.0 - 0.1 / fit.clear_of_next.powi(2);
    let mut doubts: Vec<&str> = Vec::new();
    if let Some(expected) = evidence.expected {
        let apart = fit.offset_s - expected.offset_s;
        value.insert("clock_apart_s".into(), json!(two(apart)));
    } else if fit.clear_of_next < 2.0 {
        sure = 0.9;
    }
    if let Some(same) = said.same_slate {
        value.insert("same_slate".into(), json!(same));
        if same {
            sure = 1.0 - (1.0 - sure) / 4.0;
        } else {
            doubts.push("their slates say different takes");
            sure *= 0.8;
        }
    }
    if let Some(apart) = said.clap_apart_s {
        value.insert("clap_apart_s".into(), json!(round(apart)));
        if apart.abs() <= CLAPS_AGREE_S {
            sure = 1.0 - (1.0 - sure) / 4.0;
        }
    }
    if let Some(file) = evidence.through {
        value.insert("through".into(), json!(file));
    }
    if !doubts.is_empty() {
        value.insert("doubts".into(), json!(doubts));
    }
    value.insert("confidence".into(), json!(two(sure.min(0.99))));
    Decision {
        offset_s: Some(round(fit.offset_s)),
        source: "sound",
        value: Value::Object(value),
    }
}

fn round(seconds: f64) -> f64 {
    (seconds * 10_000.0).round() / 10_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(offset_s: f64, clear_of_next: f64) -> Option<Fit> {
        Some(Fit {
            offset_s,
            height: 10.0,
            clear_of_next,
        })
    }

    fn evidence<'a>(expected: Option<(f64, f64)>) -> Evidence<'a> {
        Evidence {
            clip_s: 60.0,
            sound_s: 60.0,
            expected: expected.map(|(offset_s, give_or_take_s)| Expected {
                offset_s,
                give_or_take_s,
            }),
            ..Default::default()
        }
    }

    fn source_and_offset(evidence: &Evidence) -> Option<(&'static str, Option<f64>)> {
        decide(evidence).map(|d| (d.source, d.offset_s))
    }

    #[test]
    fn a_match_must_be_where_the_clocks_say_if_they_are_exactly_known() {
        let there = |give_or_take_s| evidence(Some((500.0, give_or_take_s))).expected;
        let clear = fit(3.0, 1.6).unwrap();
        assert!(is_believable(&clear, None));
        assert!(is_believable(&clear, there(20.0)));
        assert!(!is_believable(&clear, there(6.0)));
        let weak = fit(498.5, 1.3).unwrap();
        assert!(is_believable(&weak, there(6.0)));
        assert!(!is_believable(&weak, there(20.0)));
        assert!(!is_believable(&fit(495.0, 1.6).unwrap(), there(6.0)));
        assert!(is_believable(&fit(495.0, 1.8).unwrap(), there(6.0)));
    }

    #[test]
    fn different_slates_at_the_same_moment_are_a_doubt() {
        let slate = |take| {
            [Reading {
                at_s: 5.0,
                scene: Some("12".into()),
                take: Some(take),
                closes_s: None,
            }]
        };
        let (clip, sound) = (slate(1), slate(2));
        let mut found = evidence(None);
        found.fit = fit(0.0, 4.0);
        (found.clip_slates, found.sound_slates) = (&clip, &sound);
        let decision = decide(&found).unwrap();
        assert!(decision.value["doubts"].is_array(), "{decision:?}");
    }

    #[test]
    fn the_clocks_alone_say_they_belong_together_but_not_how_they_line_up() {
        assert_eq!(
            source_and_offset(&evidence(Some((5.0, 20.0)))),
            Some(("clock", None))
        );
        assert_eq!(source_and_offset(&evidence(Some((45.0, 20.0)))), None);
    }

    #[test]
    fn the_same_slate_lines_up_a_clip_that_has_no_sound() {
        let slate = |closes_s| {
            [Reading {
                at_s: closes_s,
                scene: Some("12".into()),
                take: Some(3),
                closes_s: Some(closes_s),
            }]
        };
        let (clip, sound) = (slate(9.0), slate(4.0));
        let mut found = evidence(Some((3.0, 20.0)));
        (found.clip_slates, found.sound_slates) = (&clip, &sound);
        assert_eq!(source_and_offset(&found), Some(("slate", Some(5.0))));
    }
}
