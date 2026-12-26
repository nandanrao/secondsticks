//! Manifest types — the source of truth (plan §11.3).
//!
//! Pure: no IO, no async. Everything downstream of matching reads these.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Manifest {
    pub version: String,
    pub generated: String,
    pub root: String,
    pub devices: Vec<Device>,
    pub segments: Vec<Segment>,
    pub clips: Vec<Clip>,
    pub takes: Vec<Take>,
    pub unmatched: Unmatched,
}

impl Manifest {
    pub fn segment(&self, id: &str) -> Option<&Segment> {
        self.segments.iter().find(|s| s.id == id)
    }

    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Device {
    pub id: String,
    pub originator: Option<String>,
    pub files: Vec<String>,
    /// Whether the device's file ordering signals agreed (plan §9.2).
    pub monotonic: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Clap {
    pub sample: u64,
    pub seconds: f64,
    pub confidence: f64,
}

/// A take-region within an audio file. The unit of matching is
/// `take <-> (file, time_range)`, never `take <-> file` (plan §8).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Segment {
    pub id: String,
    pub file: String,
    pub path: String,
    pub device: String,
    pub start_sample: u64,
    pub end_sample: u64,
    /// The whole file.
    pub file_samples: u64,
    pub sample_rate: u32,
    pub channels: u16,
    pub scene: Option<String>,
    pub take: Option<u32>,
    pub clap: Option<Clap>,
    pub confidence: f64,
}

impl Segment {
    pub fn start_seconds(&self) -> f64 {
        self.start_sample as f64 / self.sample_rate.max(1) as f64
    }

    pub fn end_seconds(&self) -> f64 {
        self.end_sample as f64 / self.sample_rate.max(1) as f64
    }

    pub fn file_seconds(&self) -> f64 {
        self.file_samples as f64 / self.sample_rate.max(1) as f64
    }

    pub fn duration(&self) -> f64 {
        (self.end_seconds() - self.start_seconds()).max(0.0)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Clip {
    /// Names this part of this file. Filenames can repeat across cards, and one file can hold several takes.
    pub id: String,
    pub filename: String,
    pub path: String,
    /// Where in the file this part starts.
    pub start: f64,
    /// How long this part is.
    pub duration: f64,
    pub file_duration: f64,
    pub fps: String,
    pub width: u32,
    pub height: u32,
    pub scene: Option<String>,
    pub take: Option<u32>,
    pub clap: Option<Clap>,
    pub confidence: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Take {
    /// Different for every take, even if two have the same scene and number.
    pub id: String,
    /// What to call it, if it has no scene and take.
    pub name: Option<String>,
    pub scene: String,
    pub take: u32,
    /// Camera clip ids, in angle order (A cam first).
    pub camera: Vec<String>,
    /// Segment ids.
    pub segments: Vec<String>,
    /// segment id -> offset in seconds. Positive = recorder rolled first.
    pub offsets: BTreeMap<String, f64>,
    pub sync_method: String,
    pub evidence: Vec<String>,
    pub confidence: f64,
    /// A person should look at it, however sure it seems.
    pub needs_review: bool,
}

impl Take {
    pub fn label(&self) -> String {
        let label = || format!("{}_{}", self.scene, self.take);
        self.name.clone().unwrap_or_else(label)
    }

    pub fn description(&self) -> String {
        let label = || format!("Scene {} Take {}", self.scene, self.take);
        self.name.clone().unwrap_or_else(label)
    }

    pub fn seq_id(&self) -> String {
        format!("seq-{}", self.id)
    }

    pub fn goes_to_review(&self, threshold: f64) -> bool {
        self.needs_review || self.confidence < threshold
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Unmatched {
    /// Segment ids with no camera counterpart.
    pub wild: Vec<String>,
    /// Camera filenames shot MOS.
    pub mos: Vec<String>,
    pub unidentified: Vec<String>,
}

/// Frame rate as xmeml expresses it: an integer timebase plus an NTSC flag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rate {
    pub timebase: u32,
    pub ntsc: bool,
}

impl Rate {
    /// Parse an ffprobe rational (`"24000/1001"`, `"25/1"`).
    pub fn parse(fps: &str) -> Rate {
        let (n, d) = match fps.split_once('/') {
            Some((a, b)) => (
                a.trim().parse::<f64>().unwrap_or(24.0),
                b.trim().parse::<f64>().unwrap_or(1.0),
            ),
            None => (fps.trim().parse::<f64>().unwrap_or(24.0), 1.0),
        };
        let d = if d == 0.0 { 1.0 } else { d };
        if (d - 1001.0).abs() < 1e-9 {
            Rate {
                timebase: (n / 1000.0).round().max(1.0) as u32,
                ntsc: true,
            }
        } else {
            let v = n / d;
            if (v - v.round()).abs() < 1e-6 {
                Rate {
                    timebase: v.round().max(1.0) as u32,
                    ntsc: false,
                }
            } else {
                Rate {
                    timebase: v.ceil().max(1.0) as u32,
                    ntsc: true,
                }
            }
        }
    }

    pub fn fps(&self) -> f64 {
        if self.ntsc {
            self.timebase as f64 * 1000.0 / 1001.0
        } else {
            self.timebase as f64
        }
    }

    pub fn frames(&self, seconds: f64) -> i64 {
        (seconds * self.fps()).round() as i64
    }

    pub fn ntsc_str(&self) -> &'static str {
        if self.ntsc {
            "TRUE"
        } else {
            "FALSE"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ntsc_rates() {
        assert_eq!(
            Rate::parse("24000/1001"),
            Rate {
                timebase: 24,
                ntsc: true
            }
        );
        assert_eq!(
            Rate::parse("30000/1001"),
            Rate {
                timebase: 30,
                ntsc: true
            }
        );
    }

    #[test]
    fn parses_integer_rates() {
        assert_eq!(
            Rate::parse("25/1"),
            Rate {
                timebase: 25,
                ntsc: false
            }
        );
        assert_eq!(
            Rate::parse("24/1"),
            Rate {
                timebase: 24,
                ntsc: false
            }
        );
    }

    #[test]
    fn frame_conversion_uses_true_fps_not_timebase() {
        let r = Rate::parse("24000/1001");
        // 100s at 23.976 is 2398 frames, not 2400.
        assert_eq!(r.frames(100.0), 2398);
    }
}
