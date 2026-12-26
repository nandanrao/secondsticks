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

    /// A value with every field it needs, to show someone who left one out.
    pub fn example(self) -> &'static str {
        match self {
            Kind::Probe => {
                r#"{"type": "audio", "duration_s": 61.5, "recorded_at": null, "device": null, "video": null, "audio": [{"sample_rate": 48000, "channels": 2, "codec": "pcm_s24le"}], "ffprobe": {}}"#
            }
            Kind::SceneTake => r#"{"scene": "69A", "take": 4, "tracks": []}"#,
            Kind::ProxyOf => r#"{"original": "<file ID>", "preset": null}"#,
            Kind::Transcript => {
                r#"{"text": "Mark.", "segments": [{"start": 1.5, "end": 2.0, "speaker": null, "text": "Mark."}], "words": null, "prompt_version": 1}"#
            }
            Kind::SlateFound => r#"{"none": true}"#,
            Kind::SlateRead => r#"{"scene": "69A", "take": 4, "roll": null, "closes_s": 9.41}"#,
            Kind::Description => {
                r#"{"setting": "interior", "time_of_day": "day", "shot_size": "medium", "angle": "eye level", "framing": "steady", "location": "kitchen", "people": [{"looks": "man, grey shirt"}], "summary": "Two people argue."}"#
            }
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

/// The two ways of looking for a slate and reading it. They are two questions, so an answer to one never replaces
/// an answer to the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Sound,
    Picture,
}

impl Way {
    pub fn name(self) -> &'static str {
        match self {
            Way::Sound => "sound",
            Way::Picture => "picture",
        }
    }

    /// The source of an answer found this way.
    pub fn source(self, model: &str) -> String {
        format!("{}:{model}", self.name())
    }
}

impl Annotation {
    /// `None` for a person's or an agent's answer, which is about the slate itself.
    pub fn way(&self) -> Option<Way> {
        let (way, _) = self.source.split_once(':')?;
        [Way::Sound, Way::Picture]
            .into_iter()
            .find(|w| w.name() == way)
    }

    fn overlaps(&self, other: &Annotation) -> bool {
        match (self.start_s, self.end_s, other.start_s, other.end_s) {
            (Some(a), Some(b), Some(c), Some(d)) => a <= d && c <= b,
            _ => true,
        }
    }

    /// Whether this row, from a later run, replaces an older one.
    fn replaces(&self, older: &Annotation) -> bool {
        match (self.way(), older.way()) {
            // A search covers the whole file, so it replaces all that the same kind of search found before.
            (Some(new), Some(old)) if self.kind == Kind::SlateFound => new == old,
            (Some(new), Some(old)) => new == old && self.overlaps(older),
            // That a search found nothing does not mean a person was wrong.
            (Some(_), None) if self.start_s.is_none() => false,
            _ => self.overlaps(older),
        }
    }
}

/// The current answer for one file and kind, given all its rows, oldest first.
///
/// Usually the newest row. A file can hold several slates, so there it is every row that no later run has
/// replaced.
pub fn current<'a>(rows: &[&'a Annotation]) -> Vec<&'a Annotation> {
    let is_replaced = |row: &Annotation| rows.iter().any(|r| r.run > row.run && r.replaces(row));
    match rows.last() {
        Some(last) if last.kind.is_per_slate() => {
            rows.iter().copied().filter(|r| !is_replaced(r)).collect()
        }
        last => last.into_iter().copied().collect(),
    }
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
    fn every_example_has_the_right_shape() {
        for kind in Kind::ALL {
            let example = serde_json::from_str(kind.example()).unwrap();
            assert_eq!(kind.check(&example), Ok(()));
        }
    }

    #[test]
    fn a_field_left_out_is_refused_but_null_is_an_answer() {
        let partial = json!({"take": 4, "tracks": []});
        let error = Kind::SceneTake.check(&partial).unwrap_err().to_string();
        assert!(error.contains("scene"), "{error}");
        let unknown = json!({"scene": null, "take": 4, "tracks": []});
        assert!(Kind::SceneTake.check(&unknown).is_ok());
        assert!(Kind::SlateRead.check(&json!({"take": 4})).is_err());
    }

    #[test]
    fn a_new_answer_replaces_older_ones_about_the_same_slate() {
        let rows = [
            row(1, "a", "sound:m", Some((5.0, 8.0)), json!({})),
            row(2, "a", "picture:m", Some((4.0, 9.0)), json!({})),
            row(3, "a", "sound:m", Some((60.0, 63.0)), json!({})),
            row(4, "b", "human", Some((5.0, 10.0)), json!({})),
            row(5, "c", "sound:m", Some((5.0, 8.0)), json!({})),
        ];
        assert_eq!(ids(&rows[..3]), [1, 2, 3], "one run's readings all count");
        assert_eq!(ids(&rows[..4]), [3, 4]);
        assert_eq!(
            ids(&rows),
            [3, 5],
            "the newest answer about a slate counts, even over a person's"
        );
    }

    #[test]
    fn an_answer_about_the_whole_file_replaces_every_slate() {
        let rows = [
            row(1, "a", "sound:m", Some((5.0, 8.0)), json!({})),
            row(2, "a", "sound:m", Some((60.0, 63.0)), json!({})),
            row(3, "b", "human", None, json!({})),
        ];
        assert_eq!(ids(&rows), [3]);
    }

    #[test]
    fn the_two_ways_of_searching_do_not_replace_each_other() {
        let find = |id, run, source, at| Annotation {
            kind: Kind::SlateFound,
            ..row(id, run, source, at, json!({}))
        };
        let rows = [
            find(1, "a", "picture:m", Some((5.0, 8.0))),
            find(2, "b", "sound:m", None),
            find(3, "c", "human", Some((60.0, 63.0))),
            find(4, "d", "sound:m", Some((5.0, 8.0))),
            find(5, "e", "picture:m", None),
            find(6, "f", "human", None),
        ];
        assert_eq!(ids(&rows[..2]), [1, 2], "one saw it, the other heard none");
        assert_eq!(
            ids(&rows[..4]),
            [1, 3, 4],
            "searching again replaces that search"
        );
        assert_eq!(
            ids(&rows[..5]),
            [3, 4, 5],
            "a person's find outlives a search"
        );
        assert_eq!(ids(&rows), [6], "a person's none is about the whole file");
    }
}
