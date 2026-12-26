//! Reading the slate itself, from a few full-quality frames (plan §5.13, part 4).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::group::Slate;
use crate::utils::models::question::{picture, question, text};
use crate::utils::models::table::Model;
use crate::utils::pictures::numbers::between;
use serde::Deserialize;
use serde_json::{json, Value};

/// Enough that some are sharp, without paying for a slate held up for a minute.
const AT_MOST: usize = 10;

const PROMPT: &str = "\
These frames are from one clip of a film shoot, in order, around the moment a slate (clapperboard) is shown. Some may \
be blurred, or show none. Read the slate, using the frames where it is clearest.

- `visible`: whether any frame shows a slate at all.
- `text`: everything written on it, exactly as written, with ` / ` between fields.
- `scene`: only the scene, as written, such as `12` or `12A`. If the shot letter has its own box, add it to the number.
- `take`: the take number.
- `roll`: the camera roll.
- `upside_down`: whether it is held upside down.
- `confidence`: from 0 to 1, how likely it is that the scene and the take are both exactly right. Be strict: 0.5 \
means half such answers are wrong. Handwriting is easily misread: 1 and 7, 4 and 9, B and 8.

Give null for anything you cannot read. Never guess.";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Board {
    pub visible: bool,
    pub text: Option<String>,
    pub scene: Option<String>,
    pub take: Option<u32>,
    pub roll: Option<String>,
    pub upside_down: bool,
    pub confidence: f64,
}

/// Two frames a second, or fewer if it is shown for long.
pub fn frames(slate: &Slate, fps: f64, count: u64) -> Vec<u64> {
    let (start, end) = (slate.start_s - 0.5, slate.end_s + 0.5);
    let every = ((end - start) / AT_MOST as f64).max(0.5);
    let mut frames = between(start, end, every, fps, count);
    frames.truncate(AT_MOST);
    frames
}

pub fn ask(model: &Model, frames: &[String]) -> Value {
    let or_null = |kind: &str| json!({"type": [kind, "null"]});
    let schema = json!({
        "type": "object",
        "properties": {
            "visible": {"type": "boolean"},
            "text": or_null("string"),
            "scene": or_null("string"),
            "take": or_null("integer"),
            "roll": or_null("string"),
            "upside_down": {"type": "boolean"},
            "confidence": {"type": "number"},
        },
        "required": ["visible", "text", "scene", "take", "roll", "upside_down", "confidence"],
    });
    let parts = std::iter::once(text(PROMPT)).chain(frames.iter().map(|f| picture(f)));
    question(model, parts.collect(), schema)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_slate_is_sampled_more_thinly() {
        let slate = |end_s| Slate {
            start_s: 1.0,
            end_s,
            finds: vec![],
        };
        assert_eq!(frames(&slate(2.0), 24.0, 1000), [12, 24, 36, 48, 60]);
        let long = frames(&slate(40.0), 24.0, 1000);
        assert_eq!(long.len(), AT_MOST);
        assert!(*long.last().unwrap() > 800);
    }
}
