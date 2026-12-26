//! Finding slates in pictures: one small frame a second, on contact sheets.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::SlateFound;
use crate::utils::models::question::{picture, question, text};
use crate::utils::models::table::Model;
use crate::utils::pictures::sheet::PER_SHEET;
use serde::Deserialize;
use serde_json::{json, Value};

pub const EVERY_S: f64 = 1.0;
/// Sheets in one question.
pub const SHEETS: usize = 10;
/// Frames in one question.
pub const AT_A_TIME: usize = SHEETS * PER_SHEET;

const PROMPT: &str = "\
These contact sheets show frames from one clip of a film shoot, in order. Under each frame is its number, in white.

Which frames show a slate? A slate is the clapperboard held up for the camera, or a tablet, phone or sheet of paper \
used as one, with the scene and take on it. Count it when it is being brought in, blurred, partly out of the \
picture, seen from an angle or held upside down, as long as it is a slate being shown for this take. Do not count a \
screen, sign, book or board that belongs to the scene.

Return the number of every frame that shows one, exactly as written under it. If none does, return an empty list.";

#[derive(Debug, Deserialize)]
struct Answer {
    frames: Vec<u64>,
}

pub fn ask(model: &Model, sheets: &[String]) -> Value {
    let schema = json!({
        "type": "object",
        "properties": {"frames": {"type": "array", "items": {"type": "integer"}}},
        "required": ["frames"],
    });
    let parts = std::iter::once(text(PROMPT)).chain(sheets.iter().map(|s| picture(s)));
    question(model, parts.collect(), schema)
}

/// The frames it named, all of which must have been shown.
pub fn seen(answer: Value, shown: &[u64]) -> Result<Vec<u64>, String> {
    let answer = Answer::deserialize(answer).map_err(|e| e.to_string())?;
    match answer.frames.iter().find(|n| !shown.contains(n)) {
        Some(n) => Err(format!("it named frame {n}, which it was not shown")),
        None => Ok(answer.frames),
    }
}

/// Neighbouring frames are one slate. One frame between them may be missed.
pub fn finds(mut seen: Vec<u64>, step: u64, fps: f64) -> Vec<(f64, f64, SlateFound)> {
    seen.sort_unstable();
    seen.dedup();
    seen.chunk_by(|a, b| b - a <= 2 * step)
        .map(|frames| {
            let time = |n: Option<&u64>| n.copied().unwrap_or_default() as f64 / fps;
            let found = SlateFound {
                frames: Some(frames.to_vec()),
                ..Default::default()
            };
            (time(frames.first()), time(frames.last()), found)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_frames_are_one_slate() {
        let found = finds(vec![48, 24, 96, 480], 24, 24.0);
        let times: Vec<(f64, f64)> = found.iter().map(|f| (f.0, f.1)).collect();
        assert_eq!(times, [(1.0, 4.0), (20.0, 20.0)]);
        assert_eq!(found[0].2.frames, Some(vec![24, 48, 96]));
    }

    #[test]
    fn a_frame_it_was_not_shown_is_refused() {
        assert_eq!(seen(json!({"frames": [24]}), &[0, 24]), Ok(vec![24]));
        assert!(seen(json!({"frames": [25]}), &[0, 24]).is_err());
    }
}
