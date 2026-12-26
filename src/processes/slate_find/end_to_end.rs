use crate::film::google::{answered, said};
use crate::film::{count, Film};
use serde_json::json;

/// A clip with sound, already transcribed as `text`.
fn film(text: &str) -> Film {
    let film = Film::new();
    film.clip_with_sound("a.mp4", 72);
    film.scan();
    film.google.answer_next(200, said(text));
    film.ok(&["transcribe"]);
    film
}

#[test]
fn finds_a_slate_heard_and_seen_once() {
    let film = film("Scene 4 take 2.");
    let line = json!({"slates": [{"first": 0, "last": 0}]});
    film.google.answer_next(200, answered(&line));
    film.ok(&["slate", "find", "--by", "sound"]);
    film.google
        .answer_next(200, answered(&json!({"frames": [0, 24]})));
    film.ok(&["slate", "find", "--by", "picture"]);

    let shown = film.ok(&["show", "a.mp4"]);
    let found = shown["annotations"]["slate_found"].as_array().unwrap();
    assert_eq!(found[0]["value"]["words"], "Scene 4 take 2.");
    assert_eq!(found[1]["value"]["frames"], json!([0, 24]));

    let (rows, asked) = (film.rows(), film.google.questions().len());
    let again = film.ok(&["slate", "find"]);
    assert_eq!(again["skipped"], 2);
    assert_eq!((film.rows(), film.google.questions().len()), (rows, asked));
}

#[test]
fn a_clip_with_no_slate_is_reported_until_someone_settles_it() {
    let film = film("Hello.");
    film.google
        .answer_next(200, answered(&json!({"slates": []})));
    film.ok(&["slate", "find", "--by", "sound"]);
    film.google
        .answer_next(200, answered(&json!({"frames": []})));
    for _ in 0..2 {
        assert_eq!(count(&film.ok(&["slate", "find"]), "no_slate"), 1);
    }
    film.ok(&[
        "annotate",
        "a.mp4",
        "slate_found",
        r#"{"none": true}"#,
        "--as",
        "human",
    ]);
    assert_eq!(count(&film.ok(&["slate", "find"]), "no_slate"), 0);
}

#[test]
fn a_frame_that_was_not_shown_fails_the_file() {
    let film = film("Hello.");
    film.google
        .answer_next(200, answered(&json!({"frames": [5000]})));
    let report = film.exits(1, &["slate", "find", "--by", "picture"]);
    assert!(report["failed"][0]["error"]
        .as_str()
        .unwrap()
        .contains("5000"));
}

#[test]
fn a_file_without_a_transcript_waits() {
    let film = Film::new();
    film.sound("a.wav", 300, &[]);
    film.scan();
    assert_eq!(count(&film.ok(&["slate", "find"]), "waiting"), 1);
    assert!(film.google.questions().is_empty());
}
