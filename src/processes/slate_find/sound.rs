//! Finding slates in what was said.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::utils::annotations::shapes::{SlateFound, Transcript};
use crate::utils::models::question::{question, text};
use crate::utils::models::table::Model;
use serde::Deserialize;
use serde_json::{json, Value};

const PROMPT: &str = "\
Below is the transcript of one recording from a film shoot, one numbered line for each phrase.

On set, someone announces a slate for each take: the scene and the take, and often `mark`, before the clapperboard \
is closed. Such as: `Scene 12 apple, take three. Mark.` It is usually at the start of a take. A tail slate comes at \
the end. It may be in any language, shortened to only the numbers, or misheard by the transcriber.

Find every slate announcement. For each, give the number of its first and last line. Include a `mark` or `second \
sticks` that belongs to it. Leave out talk that is not an announcement, such as `let's go for a take`, `roll \
camera`, or people discussing which take it is. If there is none, return an empty list.";

#[derive(Debug, Deserialize)]
struct Answer {
    slates: Vec<Lines>,
}

#[derive(Debug, Deserialize)]
struct Lines {
    first: usize,
    last: usize,
}

pub fn ask(model: &Model, transcript: &Transcript) -> Value {
    let lines = transcript.segments.iter().enumerate();
    let lines: Vec<String> = lines
        .map(|(i, s)| format!("{i} [{:.1}-{:.1} s] {}", s.start, s.end, s.text))
        .collect();
    let schema = json!({
        "type": "object",
        "properties": {"slates": {"type": "array", "items": {
            "type": "object",
            "properties": {"first": {"type": "integer"}, "last": {"type": "integer"}},
            "required": ["first", "last"],
        }}},
        "required": ["slates"],
    });
    let prompt = format!("{PROMPT}\n\n{}", lines.join("\n"));
    question(model, vec![text(prompt)], schema)
}

/// Each slate's start and end, and its words. The words are cut from the transcript, never written by the model.
pub fn finds(
    answer: Value,
    transcript: &Transcript,
) -> Result<Vec<(f64, f64, SlateFound)>, String> {
    let answer = Answer::deserialize(answer).map_err(|e| e.to_string())?;
    let find = |lines: Lines| {
        let said = transcript.segments.get(lines.first..=lines.last);
        let Some(said) = said.filter(|s| !s.is_empty()) else {
            return Err(format!(
                "it named lines {}-{} of a transcript of {}",
                lines.first,
                lines.last,
                transcript.segments.len()
            ));
        };
        let words: Vec<&str> = said.iter().map(|s| s.text.as_str()).collect();
        let start = said.iter().map(|s| s.start).fold(f64::INFINITY, f64::min);
        let end = said.iter().map(|s| s.end).fold(0.0, f64::max);
        let found = SlateFound {
            words: Some(words.join(" ")),
            ..Default::default()
        };
        Ok((start, end, found))
    };
    answer.slates.into_iter().map(find).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript() -> Transcript {
        let phrase = |start: f64, text: &str| json!({"start": start, "end": start + 1.0, "speaker": null, "text": text});
        serde_json::from_value(json!({
            "text": "", "words": null, "prompt_version": 1,
            "segments": [phrase(1.0, "Rolling."), phrase(3.0, "Scene 4 take 2."), phrase(5.0, "Mark.")]
        }))
        .unwrap()
    }

    #[test]
    fn the_words_and_times_come_from_the_transcript() {
        let found = finds(json!({"slates": [{"first": 1, "last": 2}]}), &transcript()).unwrap();
        assert_eq!((found[0].0, found[0].1), (3.0, 6.0));
        assert_eq!(found[0].2.words.as_deref(), Some("Scene 4 take 2. Mark."));
        assert!(finds(json!({"slates": []}), &transcript())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_line_that_does_not_exist_is_refused() {
        for (first, last) in [(2, 3), (2, 1)] {
            let answer = json!({"slates": [{"first": first, "last": last}]});
            assert!(finds(answer, &transcript()).is_err());
        }
    }
}
