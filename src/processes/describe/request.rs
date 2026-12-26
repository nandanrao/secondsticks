//! What is asked about a clip, and which frames are shown.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::{Angle, Framing, Setting, ShotSize, TimeOfDay};
use crate::utils::models::question::{picture, question, text};
use crate::utils::models::table::Model;
use crate::utils::pictures::numbers::between;
use crate::utils::pictures::sheet::PER_SHEET;
use serde_json::{json, Value};

const EVERY_S: f64 = 10.0;

const PROMPT: &str = "\
This contact sheet shows frames from one clip of a fiction film, in order, spread over the whole clip. Under each is \
its number, in white. Describe what was filmed.

Ignore the slate (clapperboard), the crew, and anything before `action` or after `cut`: describe the shot itself.

- `setting`, `time_of_day`: of the story, as it looks.
- `shot_size`: of the main subject. `insert` is a close shot of an object or a detail. `varies` if it changes a lot.
- `framing`: `changes` if the camera's view differs between frames.
- `location`: the place, in a few words, such as `small kitchen with green tiles`.
- `people`: one entry for each person in the scene. `looks` says what they look like and wear, in a few words. No names.
- `summary`: one sentence on what happens.

Use `unclear` when you cannot tell. Write in English.";

/// A frame every 10 seconds, but at most one sheet, spread across the clip.
pub fn frames(duration_s: f64, fps: f64, count: u64) -> Vec<u64> {
    let every = EVERY_S.max(duration_s / PER_SHEET as f64);
    // Starting halfway into the first stretch leaves out most slates.
    let first = (every / 2.0).min(duration_s / 2.0);
    let mut frames = between(first, duration_s, every, fps, count);
    frames.truncate(PER_SHEET);
    frames
}

pub fn ask(model: &Model, sheet: &str) -> Value {
    let one_of = |choices: &[&str]| json!({"type": "string", "enum": choices});
    let words = json!({"type": "string"});
    let schema = json!({
        "type": "object",
        "properties": {
            "setting": one_of(Setting::CHOICES),
            "time_of_day": one_of(TimeOfDay::CHOICES),
            "shot_size": one_of(ShotSize::CHOICES),
            "angle": one_of(Angle::CHOICES),
            "framing": one_of(Framing::CHOICES),
            "location": words,
            "people": {"type": "array", "items": {
                "type": "object", "properties": {"looks": words}, "required": ["looks"]}},
            "summary": words,
        },
        "required": ["setting", "time_of_day", "shot_size", "angle", "framing", "location", "people", "summary"],
    });
    question(model, vec![text(PROMPT), picture(sheet)], schema)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_spread_over_the_clip_and_fit_one_sheet() {
        assert_eq!(frames(3.0, 24.0, 72), [36]);
        assert_eq!(frames(30.0, 24.0, 720), [120, 360, 600]);
        let long = frames(600.0, 24.0, 14_400);
        assert_eq!(long.len(), PER_SHEET);
        assert!(*long.last().unwrap() > 13_000);
    }
}
