//! What can be known about a file, and the one shape each kind of it has (plan §3.4, §5).
//!
//! SQLite does not check JSON, so everything stored or read passes through [`Kind::check`].

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

pub mod io;
pub mod shapes;

use serde::de::DeserializeOwned;
use serde_json::Value;
use shapes::{Description, Probe, ProxyOf, SceneTake, SlateFound, SlateRead, Transcript};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Probe,
    SceneTake,
    ProxyOf,
    Transcript,
    SlateFound,
    SlateRead,
    Description,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Probe,
        Kind::SceneTake,
        Kind::ProxyOf,
        Kind::Transcript,
        Kind::SlateFound,
        Kind::SlateRead,
        Kind::Description,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Probe => "probe",
            Kind::SceneTake => "scene_take",
            Kind::ProxyOf => "proxy_of",
            Kind::Transcript => "transcript",
            Kind::SlateFound => "slate_found",
            Kind::SlateRead => "slate_read",
            Kind::Description => "description",
        }
    }

    pub fn parse(name: &str) -> Result<Kind, ShapeError> {
        Kind::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| ShapeError::UnknownKind(name.to_string()))
    }

    /// A file can hold several slates, so these kinds have several current rows.
    pub fn is_per_slate(self) -> bool {
        matches!(self, Kind::SlateFound | Kind::SlateRead)
    }

    pub fn check(self, value: &Value) -> Result<(), ShapeError> {
        match self {
            Kind::Probe => self.parse_as::<Probe>(value).map(drop),
            Kind::SceneTake => self.parse_as::<SceneTake>(value).map(drop),
            Kind::ProxyOf => self.parse_as::<ProxyOf>(value).map(drop),
            Kind::Transcript => self.parse_as::<Transcript>(value).map(drop),
            Kind::SlateFound => self.parse_as::<SlateFound>(value)?.check(),
            Kind::SlateRead => self.parse_as::<SlateRead>(value).map(drop),
            Kind::Description => self.parse_as::<Description>(value).map(drop),
        }
    }

    fn parse_as<T: DeserializeOwned>(self, value: &Value) -> Result<T, ShapeError> {
        T::deserialize(value).map_err(|e| ShapeError::WrongShape {
            kind: self,
            reason: e.to_string(),
        })
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ShapeError {
    #[error("unknown kind `{0}`; expected one of: probe, scene_take, proxy_of, transcript, slate_found, slate_read, description")]
    UnknownKind(String),
    #[error("not a valid {kind}: {reason}")]
    WrongShape { kind: Kind, reason: String },
}

/// One stored annotation.
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub row: i64,
    pub kind: Kind,
    pub source: String,
    pub start_s: Option<f64>,
    pub end_s: Option<f64>,
    pub value: Value,
    pub run: String,
}

impl Annotation {
    pub fn is_correction(&self) -> bool {
        is_correction_source(&self.source)
    }

    /// `sound` or `picture` for slates read by a model.
    pub fn way(&self) -> &str {
        self.source.split(':').next().unwrap_or_default()
    }

    fn overlaps(&self, other: &Annotation) -> bool {
        match (self.start_s, self.end_s, other.start_s, other.end_s) {
            (Some(a), Some(b), Some(c), Some(d)) => a <= d && c <= b,
            _ => true,
        }
    }
}

pub fn is_correction_source(source: &str) -> bool {
    matches!(source, "human" | "agent")
}

/// The current answer for one file and kind, given all its rows, oldest first.
///
/// Usually the latest row. For slates it is every row of each way's latest run, except where a later
/// correction covers the same slate.
pub fn current<'a>(rows: &[&'a Annotation]) -> Vec<&'a Annotation> {
    let Some(last) = rows.last() else {
        return vec![];
    };
    if !last.kind.is_per_slate() {
        return vec![last];
    }
    let (corrections, readings): (Vec<&Annotation>, Vec<&Annotation>) =
        rows.iter().copied().partition(|r| r.is_correction());
    let newest_reading = readings.last().map_or(0, |r| r.row);

    let mut answer: Vec<&Annotation> = readings
        .iter()
        .copied()
        .filter(|r| {
            let latest = readings.iter().rev().find(|o| o.way() == r.way());
            latest.is_some_and(|l| l.run == r.run)
        })
        .collect();
    for correction in corrections.iter().filter(|c| c.row > newest_reading) {
        answer.retain(|r| !r.overlaps(correction));
        answer.push(correction);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: i64, run: &str, source: &str, at: Option<(f64, f64)>, value: Value) -> Annotation {
        Annotation {
            row: id,
            kind: Kind::SlateRead,
            source: source.into(),
            start_s: at.map(|a| a.0),
            end_s: at.map(|a| a.1),
            value,
            run: run.into(),
        }
    }

    fn ids(rows: &[Annotation]) -> Vec<i64> {
        let refs: Vec<&Annotation> = rows.iter().collect();
        current(&refs).iter().map(|r| r.row).collect()
    }

    #[test]
    fn shapes_reject_unknown_and_wrong_fields() {
        assert!(Kind::SceneTake
            .check(&json!({"scene": "69A", "take": 1, "tracks": ["Tr1"]}))
            .is_ok());
        assert!(Kind::SceneTake
            .check(&json!({"scene": "69A", "tkae": 1}))
            .is_err());
        assert!(Kind::SceneTake
            .check(&json!({"scene": "69A", "take": "one"}))
            .is_err());
        assert!(Kind::SceneTake.check(&json!("69A")).is_err());
        assert!(Kind::parse("slates").is_err());
    }

    #[test]
    fn slate_found_is_one_of_three_things() {
        assert!(Kind::SlateFound.check(&json!({"none": true})).is_ok());
        assert!(Kind::SlateFound
            .check(&json!({"words": "take one"}))
            .is_ok());
        assert!(Kind::SlateFound.check(&json!({"frames": [72]})).is_ok());
        assert!(Kind::SlateFound.check(&json!({"none": false})).is_err());
        assert!(Kind::SlateFound.check(&json!({})).is_err());
    }

    #[test]
    fn the_plans_examples_have_the_right_shape() {
        let read = json!({"scene": "69A", "take": 1, "roll": null, "text": "Mark.", "closes_s": 9.4127,
            "claps": [{"at_s": 9.4127, "score": 0.94}], "finds": [812, 813], "confidence": 0.9});
        assert!(Kind::SlateRead.check(&read).is_ok());
        let silent = json!({"text": "", "segments": [], "words": null, "prompt_version": 1});
        assert!(Kind::Transcript.check(&silent).is_ok());
        let description = json!({"setting": "interior", "time_of_day": "dawn or dusk", "shot_size": "medium",
            "angle": "eye level", "framing": "steady", "location": "kitchen",
            "people": [{"looks": "man, grey shirt"}], "summary": "Two people argue."});
        assert!(Kind::Description.check(&description).is_ok());
    }

    #[test]
    fn slates_keep_every_row_of_each_ways_latest_run() {
        let rows = [
            row(1, "a", "sound:m", Some((5.0, 8.0)), json!({})),
            row(2, "b", "sound:m", Some((5.0, 8.0)), json!({})),
            row(3, "b", "sound:m", Some((60.0, 63.0)), json!({})),
            row(4, "a2", "picture:m", Some((4.0, 9.0)), json!({})),
        ];
        assert_eq!(ids(&rows), vec![2, 3, 4]);
    }

    #[test]
    fn a_correction_replaces_both_readings_of_one_slate_until_it_is_read_again() {
        let mut rows = vec![
            row(1, "a", "sound:m", Some((5.0, 8.0)), json!({})),
            row(2, "a", "picture:m", Some((4.0, 9.0)), json!({})),
            row(3, "a", "sound:m", Some((60.0, 63.0)), json!({})),
            row(4, "b", "human", Some((5.0, 10.0)), json!({})),
        ];
        assert_eq!(ids(&rows), vec![3, 4]);
        rows.push(row(5, "c", "sound:m", Some((5.0, 8.0)), json!({})));
        assert_eq!(ids(&rows), vec![2, 5]);
    }
}
