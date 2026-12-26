//! The shape of each kind's value (plan §5).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::{Kind, ShapeError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
pub(super) struct Transcript {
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
pub(super) struct SlateFound {
    none: Option<bool>,
    words: Option<String>,
    frames: Option<Vec<u64>>,
}

impl SlateFound {
    pub(super) fn check(&self) -> Result<(), ShapeError> {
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
pub(super) struct SlateRead {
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
pub(super) struct Description {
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
