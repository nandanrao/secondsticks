//! What can be known about a file, and the one shape each kind of it has (plan §3.4, §5).
//!
//! SQLite does not check JSON, so everything stored or read passes through [`Kind::check`].

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    #[serde(rename = "type")]
    pub media_type: MediaType,
    pub duration_s: f64,
    /// The device's own clock, with no time zone.
    pub recorded_at: Option<String>,
    pub device: Option<String>,
    pub video: Option<VideoFacts>,
    pub audio: Vec<AudioFacts>,
    pub ffprobe: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoFacts {
    pub width: u32,
    pub height: u32,
    pub fps: String,
    pub frames: Option<u64>,
    pub variable_frame_rate: bool,
    pub timecode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioFacts {
    pub sample_rate: u32,
    pub channels: u32,
    pub codec: String,
}

/// What the recorder wrote. Evidence, not truth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneTake {
    pub scene: Option<String>,
    pub take: Option<u32>,
    #[serde(default)]
    pub tracks: Vec<String>,
}

/// Saved on the proxy. `preset` is null for proxies this tool did not make.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyOf {
    pub original: String,
    pub preset: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Transcript {
    text: String,
    segments: Vec<Phrase>,
    words: Option<Vec<Word>>,
    prompt_version: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Phrase {
    start: f64,
    end: f64,
    speaker: Option<String>,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Word {
    start: f64,
    end: f64,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlateFound {
    none: Option<bool>,
    words: Option<String>,
    frames: Option<Vec<u64>>,
}

impl SlateFound {
    fn check(&self) -> Result<(), ShapeError> {
        match (self.none, &self.words, &self.frames) {
            (Some(true), None, None) | (None, Some(_), None) | (None, None, Some(_)) => Ok(()),
            _ => Err(ShapeError::WrongShape {
                kind: Kind::SlateFound,
                reason: r#"expected {"none": true}, {"words": "…"} or {"frames": […]}"#.into(),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlateRead {
    scene: Option<String>,
    take: Option<u32>,
    roll: Option<String>,
    text: Option<String>,
    closes_s: Option<f64>,
    claps: Option<Vec<Clap>>,
    upside_down: Option<bool>,
    #[serde(default)]
    finds: Vec<i64>,
    confidence: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Clap {
    at_s: f64,
    score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Description {
    setting: Setting,
    time_of_day: TimeOfDay,
    shot_size: ShotSize,
    angle: Angle,
    framing: Framing,
    location: String,
    people: Vec<Person>,
    summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Person {
    looks: String,
}

macro_rules! choices {
    ($name:ident: $($variant:ident = $text:literal),+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        enum $name { $(#[serde(rename = $text)] $variant),+ }
    };
}

choices!(Setting: Interior = "interior", Exterior = "exterior", Both = "both", Unclear = "unclear");
choices!(TimeOfDay: Day = "day", Night = "night", DawnOrDusk = "dawn or dusk", Unclear = "unclear");
choices!(ShotSize: Wide = "wide", Full = "full", Medium = "medium", Close = "close",
    Insert = "insert", Varies = "varies", Unclear = "unclear");
choices!(Angle: EyeLevel = "eye level", High = "high", Low = "low", Overhead = "overhead",
    Varies = "varies", Unclear = "unclear");
choices!(Framing: Steady = "steady", Changes = "changes", Unclear = "unclear");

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
    fn way(&self) -> &str {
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

/// A correction laid over what it corrects: fields left out keep their value.
pub fn merge(corrected: &[&Annotation], given: &Value) -> Value {
    let Value::Object(given) = given else {
        return given.clone();
    };
    let mut merged = serde_json::Map::new();
    let mut lay_over = |value: &Value| {
        for (field, v) in value.as_object().into_iter().flatten() {
            if !v.is_null() || !merged.contains_key(field) {
                merged.insert(field.clone(), v.clone());
            }
        }
    };
    // The clap time from the sound is finer than a frame, so sound goes over picture.
    for row in corrected.iter().filter(|r| r.way() != "sound") {
        lay_over(&row.value);
    }
    for row in corrected.iter().filter(|r| r.way() == "sound") {
        lay_over(&row.value);
    }
    merged.extend(given.clone());
    Value::Object(merged)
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

    #[test]
    fn a_correction_keeps_the_fields_it_leaves_out() {
        let sound = row(
            1,
            "a",
            "sound:m",
            None,
            json!({"take": 1, "closes_s": 9.4127, "roll": null}),
        );
        let picture = row(
            2,
            "a",
            "picture:m",
            None,
            json!({"take": 7, "closes_s": 9.4167, "roll": "A028"}),
        );
        let merged = merge(&[&sound, &picture], &json!({"take": 4}));
        assert_eq!(
            merged,
            json!({"take": 4, "closes_s": 9.4127, "roll": "A028"})
        );
        assert_eq!(
            merge(&[&sound], &json!({"closes_s": null}))["closes_s"],
            Value::Null
        );
    }
}
