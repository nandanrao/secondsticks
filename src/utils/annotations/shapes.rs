//! The shape of each kind's value (plan §5).
//!
//! `Option::deserialize` makes a field that may be null still have to be there, so leaving one out by
//! mistake never saves a blank.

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
    #[serde(deserialize_with = "Option::deserialize")]
    pub recorded_at: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub device: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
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
    #[serde(deserialize_with = "Option::deserialize")]
    pub frames: Option<u64>,
    pub variable_frame_rate: bool,
    #[serde(deserialize_with = "Option::deserialize")]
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
    #[serde(deserialize_with = "Option::deserialize")]
    pub scene: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub take: Option<u32>,
    pub tracks: Vec<String>,
}

/// Saved on the proxy. `preset` is null for proxies this tool did not make.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyOf {
    pub original: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub preset: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    pub text: String,
    pub segments: Vec<Phrase>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub words: Option<Vec<Word>>,
    pub prompt_version: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phrase {
    pub start: f64,
    pub end: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub speaker: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlateFound {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub none: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames: Option<Vec<u64>>,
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlateRead {
    #[serde(deserialize_with = "Option::deserialize")]
    pub scene: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub take: Option<u32>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub roll: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub closes_s: Option<f64>,
    // How it was read. Each way of reading has only some of these.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claps: Option<Vec<Clap>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upside_down: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub finds: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clap {
    pub at_s: f64,
    pub score: f64,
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
        pub enum $name { $(#[serde(rename = $text)] $variant),+ }

        impl $name {
            pub const CHOICES: &[&str] = &[$($text),+];
        }
    };
}

choices!(Setting: Interior = "interior", Exterior = "exterior", Both = "both", Unclear = "unclear");
choices!(TimeOfDay: Day = "day", Night = "night", DawnOrDusk = "dawn or dusk", Unclear = "unclear");
choices!(ShotSize: Wide = "wide", Full = "full", Medium = "medium", Close = "close",
    Insert = "insert", Varies = "varies", Unclear = "unclear");
choices!(Angle: EyeLevel = "eye level", High = "high", Low = "low", Overhead = "overhead",
    Varies = "varies", Unclear = "unclear");
choices!(Framing: Steady = "steady", Changes = "changes", Unclear = "unclear");
