//! What a model is asked. It is told nothing about slates (plan §5.5).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::models::{Model, Style};
use serde_json::{json, Value};

/// Saved with every transcript. Raise it when anything asked here changes.
pub const PROMPT_VERSION: u32 = 1;

/// The transcribing model tells speakers apart only in files up to this long.
const SPEAKERS_UP_TO_S: f64 = 15.0 * 60.0;

/// What helps a model with this film.
#[derive(Debug, Clone, PartialEq)]
pub struct Hints<'a> {
    pub languages: &'a [String],
    pub vocabulary: &'a [String],
}

/// Google keeps a request for up to 55 days unless `store` is false.
pub fn body(model: &Model, audio_uri: &str, duration_s: f64, hints: &Hints) -> Value {
    let audio = json!({"type": "audio", "uri": audio_uri, "mime_type": "audio/flac"});
    match model.style {
        Style::Transcriber => {
            let mut mode = json!({"type": "verbatim", "timestamp_granularities": ["word"]});
            if duration_s <= SPEAKERS_UP_TO_S {
                mode["diarization_mode"] = json!("speaker");
            }
            json!({
                "model": model.id(),
                "store": false,
                "input": [audio],
                "generation_config": {"transcription_config": {
                    "language_codes": hints.languages,
                    "custom_vocabulary": hints.vocabulary,
                    "mode": mode,
                }},
            })
        }
        Style::Asked => json!({
            "model": model.id(),
            "store": false,
            "input": [{"type": "text", "text": prompt(hints)}, audio],
            "generation_config": {"thinking_level": "low"},
            "response_format": {"type": "text", "mime_type": "application/json", "schema": schema()},
        }),
    }
}

fn prompt(hints: &Hints) -> String {
    let mut lines = vec![
        "Transcribe all the speech in this recording, exactly as it is said.".to_string(),
        "Keep each word in the language it was spoken in. Never translate.".to_string(),
        "Include every voice, near or far, and unfinished or repeated words.".to_string(),
        "Leave out noises and music. Where nothing can be understood, write nothing: never guess at speech."
            .to_string(),
        "Start a new segment at each change of speaker and each pause.".to_string(),
        "Give start and end as minutes and seconds with one decimal, such as 01:02.5.".to_string(),
        "Label speakers 1, 2, 3 in the order they first speak. Use null if you cannot tell.".to_string(),
        "If there is no speech, return no segments.".to_string(),
    ];
    if !hints.languages.is_empty() {
        lines.push(format!(
            "Languages spoken, as codes: {}.",
            hints.languages.join(", ")
        ));
    }
    if !hints.vocabulary.is_empty() {
        lines.push(format!(
            "Names and terms that may come up, spelled correctly: {}.",
            hints.vocabulary.join(", ")
        ));
    }
    lines.join("\n")
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {"segments": {"type": "array", "items": {
            "type": "object",
            "properties": {
                "start": {"type": "string"},
                "end": {"type": "string"},
                "speaker": {"type": ["string", "null"]},
                "text": {"type": "string"},
            },
            "required": ["start", "end", "speaker", "text"],
        }}},
        "required": ["segments"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(model: &str, duration_s: f64) -> Value {
        let (languages, vocabulary) = (["en".to_string(), "es".into()], ["Ana".to_string()]);
        let hints = Hints {
            languages: &languages,
            vocabulary: &vocabulary,
        };
        body(Model::named(model).unwrap(), "files/x", duration_s, &hints)
    }

    #[test]
    fn google_is_always_told_not_to_keep_it() {
        for model in ["gemini/gemini-transcribe-1", "gemini/gemini-helium"] {
            assert_eq!(asked(model, 10.0)["store"], false);
        }
    }

    #[test]
    fn speakers_are_asked_for_only_in_files_short_enough() {
        let mode = |s| {
            let body = asked("gemini/gemini-transcribe-1", s);
            body["generation_config"]["transcription_config"]["mode"].clone()
        };
        assert_eq!(mode(60.0)["diarization_mode"], "speaker");
        assert!(mode(3600.0).get("diarization_mode").is_none());
    }

    #[test]
    fn the_prompt_has_the_films_hints_and_nothing_about_slates() {
        let body = asked("gemini/gemini-helium", 10.0);
        let prompt = body["input"][0]["text"].as_str().unwrap().to_lowercase();
        assert!(prompt.contains("ana") && prompt.contains("en, es"));
        let words = prompt.split(|c: char| !c.is_alphabetic());
        for word in words {
            assert!(!["slate", "slates", "take", "scene", "clap"].contains(&word));
        }
    }
}
