//! Reading what a model sent back. Anything not as expected is an error, so nothing doubtful is saved.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::phrases::{check_times, clock_time, group, TimedWord};
use super::request::PROMPT_VERSION;
use crate::utils::annotations::shapes::{Phrase, Transcript, Word};
use crate::utils::models::answer::{self, Content};
use crate::utils::models::table::Style;
use serde::Deserialize;
use serde_json::Value;

/// Google leaves out a number that is 0.
#[derive(Debug, Deserialize)]
struct Note {
    start_offset: Option<String>,
    end_offset: Option<String>,
    speaker: Option<String>,
    #[serde(default)]
    start_index: usize,
    #[serde(default)]
    end_index: usize,
}

#[derive(Debug, Deserialize)]
struct Answer {
    segments: Vec<Segment>,
}

#[derive(Debug, Deserialize)]
struct Segment {
    start: String,
    end: String,
    speaker: Option<String>,
    text: String,
}

/// For a file that is silent from start to end, which is never sent.
pub fn no_speech() -> Transcript {
    Transcript {
        text: String::new(),
        segments: vec![],
        words: None,
        prompt_version: PROMPT_VERSION,
    }
}

pub fn transcript(style: Style, response: &Value, duration_s: f64) -> Result<Transcript, String> {
    let transcript = match style {
        Style::Transcriber => from_words(&answer::output(response)?)?,
        Style::Asked => from_segments(answer::json(response)?)?,
    };
    let phrases = transcript.segments.iter().map(|p| (p.start, p.end));
    let words = transcript.words.iter().flatten().map(|w| (w.start, w.end));
    check_times(phrases.chain(words), duration_s)?;
    Ok(transcript)
}

fn from_words(output: &[Content]) -> Result<Transcript, String> {
    let (mut segments, mut words) = (Vec::new(), Vec::new());
    for content in output.iter().filter(|c| !c.text.trim().is_empty()) {
        let timed = content
            .annotations
            .iter()
            .filter(|note| note["type"] == "word_info")
            .map(timed_word)
            .collect::<Result<Vec<_>, _>>()?;
        if timed.is_empty() {
            return Err("it gave words without times".into());
        }
        segments.extend(group(&content.text, &timed)?);
        for word in &timed {
            let text = content.text.get(word.bytes.clone());
            words.push(Word {
                start: word.start,
                end: word.end,
                text: text.ok_or("a word is outside the text")?.trim().into(),
            });
        }
    }
    Ok(Transcript {
        text: full_text(&segments),
        words: (!words.is_empty()).then_some(words),
        segments,
        prompt_version: PROMPT_VERSION,
    })
}

fn timed_word(note: &Value) -> Result<TimedWord, String> {
    let note = Note::deserialize(note).map_err(|e| format!("a word has the wrong shape: {e}"))?;
    Ok(TimedWord {
        start: offset(note.start_offset.as_deref())?,
        end: offset(note.end_offset.as_deref())?,
        speaker: note.speaker.clone(),
        bytes: note.start_index..note.end_index,
    })
}

/// Such as `1.200s`.
fn offset(text: Option<&str>) -> Result<f64, String> {
    let text = text.ok_or("it gave a word without a time")?;
    text.strip_suffix('s')
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| format!("`{text}` is not a time such as 1.200s"))
}

fn from_segments(answer: Answer) -> Result<Transcript, String> {
    let segments = answer
        .segments
        .into_iter()
        .filter(|s| !s.text.trim().is_empty())
        .map(|s| {
            Ok(Phrase {
                start: clock_time(&s.start)?,
                end: clock_time(&s.end)?,
                speaker: s.speaker,
                text: s.text.trim().into(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Transcript {
        text: full_text(&segments),
        segments,
        words: None,
        prompt_version: PROMPT_VERSION,
    })
}

fn full_text(segments: &[Phrase]) -> String {
    let said: Vec<&str> = segments.iter().map(|s| s.text.as_str()).collect();
    said.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn response(content: Value) -> Value {
        json!({"id": "x", "status": "completed",
            "steps": [{"type": "model_output", "content": content}],
            "usage": {"total_input_tokens": 100, "total_output_tokens": 20, "total_thought_tokens": 5}})
    }

    fn word(start: &str, end: &str, from: usize, to: usize) -> Value {
        json!({"type": "word_info", "text": "ignored", "speaker": "spk:0",
            "start_offset": start, "end_offset": end, "start_index": from, "end_index": to})
    }

    #[test]
    fn words_become_phrases() {
        let notes = [
            word("0.5s", "0.9s", 0, 4),
            word("1s", "1.4s", 5, 9),
            word("5s", "5.5s", 10, 15),
        ];
        let answer =
            response(json!([{"type": "text", "text": "Take one. Mark.", "annotations": notes}]));
        let transcript = transcript(Style::Transcriber, &answer, 6.0).unwrap();
        assert_eq!(transcript.text, "Take one. Mark.");
        assert_eq!(transcript.segments.len(), 2);
        assert_eq!(transcript.words.unwrap()[1].text, "one.");
    }

    #[test]
    fn segments_are_read_from_the_json_asked_for() {
        let said = json!({"segments": [
            {"start": "00:01.0", "end": "00:02.5", "speaker": "1", "text": "¿Dónde estabas?"},
            {"start": "00:03.0", "end": "00:03.1", "speaker": null, "text": " "}]});
        let answer = response(json!([{"type": "text", "text": said.to_string()}]));
        let transcript = transcript(Style::Asked, &answer, 6.0).unwrap();
        assert_eq!(transcript.text, "¿Dónde estabas?");
        assert_eq!((transcript.segments[0].end, transcript.words), (2.5, None));
    }

    #[test]
    fn no_speech_is_an_answer() {
        let silent = transcript(Style::Transcriber, &response(json!([])), 6.0).unwrap();
        assert_eq!((silent.text.as_str(), silent.segments.len()), ("", 0));
        assert_eq!(silent.words, None);
    }

    #[test]
    fn anything_unexpected_is_an_error() {
        let read = |style, answer: &Value| transcript(style, answer, 6.0);
        let mut unfinished = response(json!([]));
        unfinished["status"] = json!("incomplete");
        let untimed = response(json!([{"type": "text", "text": "Mark."}]));
        let late = [word("80s", "81s", 0, 5)];
        let late = response(json!([{"type": "text", "text": "Mark.", "annotations": late}]));
        for answer in [&unfinished, &untimed, &late, &json!({"error": 1})] {
            assert!(read(Style::Transcriber, answer).is_err(), "{answer}");
        }
        assert!(read(Style::Asked, &untimed).is_err());
        assert!(read(Style::Asked, &response(json!([]))).is_err());
    }
}
