//! What was said when a slate was announced.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::Transcript;
use crate::utils::models::question::{question, text};
use crate::utils::models::table::Model;
use serde::Deserialize;
use serde_json::{json, Value};

/// Words this close to the slate are read with it.
const AROUND_S: f64 = 2.0;

const PROMPT: &str = "\
These lines are from the transcript of a film shoot, around the moment a slate was announced. Read the announcement.

- `scene`: the scene as written on a slate: its number, then its letters if it has any, such as `12` or `12A`. \
Letters are often said as words: apple or alpha is A, baker or bravo is B, charlie is C, and so on. Numbers may be \
said digit by digit, or misheard as other words.
- `take`: the take number.
- `confidence`: from 0 to 1, how likely it is that both are exactly right. Be strict: 0.5 means half such answers \
are wrong.

If the scene or the take is not said, or you cannot tell, give null for it. Never guess, and never work it out from \
other talk. If it is announced twice, use the last.";

/// What a slate says.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Said {
    pub scene: Option<String>,
    pub take: Option<u32>,
    pub confidence: f64,
}

/// The words around a slate, or `None` if nothing was said there.
pub fn words(transcript: &Transcript, start_s: f64, end_s: f64) -> Option<String> {
    let near = transcript
        .segments
        .iter()
        .filter(|s| s.end >= start_s - AROUND_S && s.start <= end_s + AROUND_S);
    let words: Vec<&str> = near.map(|s| s.text.as_str()).collect();
    (!words.is_empty()).then(|| words.join("\n"))
}

pub fn ask(model: &Model, words: &str) -> Value {
    let schema = json!({
        "type": "object",
        "properties": {
            "scene": {"type": ["string", "null"]},
            "take": {"type": ["integer", "null"]},
            "confidence": {"type": "number"},
        },
        "required": ["scene", "take", "confidence"],
    });
    question(model, vec![text(format!("{PROMPT}\n\n{words}"))], schema)
}

/// `69 a` and `Scene 69A` are both `69A`.
pub fn tidy(scene: &str) -> Option<String> {
    let scene = scene.trim().to_uppercase();
    let scene = scene
        .trim_start_matches("SCENE")
        .trim_start_matches("ESCENA");
    let scene: String = scene.split_whitespace().collect();
    (!scene.is_empty()).then_some(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_the_words_near_the_slate() {
        let phrase = |start: f64, text: &str| json!({"start": start, "end": start + 1.0, "speaker": null, "text": text});
        let transcript: Transcript = serde_json::from_value(json!({
            "text": "", "words": null, "prompt_version": 1,
            "segments": [phrase(1.0, "Hi."), phrase(10.0, "Four take two."), phrase(12.0, "Mark.")]
        }))
        .unwrap();
        assert_eq!(
            words(&transcript, 10.0, 11.0).unwrap(),
            "Four take two.\nMark."
        );
        assert_eq!(words(&transcript, 60.0, 61.0), None);
    }

    #[test]
    fn scenes_are_written_one_way() {
        assert_eq!(tidy("Scene 69 a").as_deref(), Some("69A"));
        assert_eq!(tidy(" "), None);
    }
}
