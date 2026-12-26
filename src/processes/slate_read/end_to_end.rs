use crate::film::google::{answered, said};
use crate::film::{count, Film};
use serde_json::{json, Value};

fn board(scene: &str, take: u32) -> Value {
    json!({"visible": true, "text": "SCENE 4A / TAKE 2", "scene": scene, "take": take, "roll": "A001",
        "upside_down": false, "confidence": 0.9})
}

/// A clip with a slate heard and seen in its first second. It closes at frame 30.
fn film() -> Film {
    let film = Film::new();
    film.clip_with_sound("a.mp4", 72);
    film.scan();
    let google = &film.google;
    google.answer_next(200, said("Scene 4 apple, take 2."));
    film.ok(&["transcribe"]);
    google.answer_next(200, answered(&json!({"slates": [{"first": 0, "last": 0}]})));
    film.ok(&["slate", "find", "--by", "sound"]);
    google.answer_next(200, answered(&json!({"frames": [0, 24]})));
    film.ok(&["slate", "find", "--by", "picture"]);
    film
}

fn read(film: &Film, seen: Value) -> Value {
    let google = &film.google;
    let heard = json!({"scene": "4 a", "take": 2, "confidence": 0.95});
    google.answer_next(200, answered(&heard));
    film.ok(&["slate", "read", "--by", "sound"]);
    google.answer_next(200, answered(&seen));
    google.answer_next(200, answered(&json!({"open": 24, "shut": 30})));
    google.answer_next(200, answered(&json!({"shut": 30})));
    film.ok(&["slate", "read", "--by", "picture"])
}

#[test]
fn reads_a_slate_both_ways_once() {
    let film = film();
    let report = read(&film, board("4A", 2));
    assert_eq!(count(&report, "unsettled"), 0);
    let shown = film.ok(&["show", "a.mp4", "--kind", "slate_read"]);
    let readings = shown["annotations"]["slate_read"].as_array().unwrap();
    assert_eq!(readings[0]["value"]["scene"], "4A");
    assert_eq!(readings[1]["value"]["closes_s"], 1.25);
    assert_eq!(readings[1]["value"]["finds"].as_array().unwrap().len(), 2);

    let (rows, asked) = (film.rows(), film.google.questions().len());
    assert_eq!(film.ok(&["slate", "read"])["skipped"], 2);
    assert_eq!((film.rows(), film.google.questions().len()), (rows, asked));
}

#[test]
fn a_disagreement_is_reported_until_a_person_settles_it() {
    let film = film();
    let report = read(&film, board("4A", 7));
    let why = report["unsettled"][0]["why"][0].as_str().unwrap();
    assert!(
        why.contains("4A take 2") && why.contains("4A take 7"),
        "{why}"
    );
    assert_eq!(count(&film.ok(&["slate", "read"]), "unsettled"), 1);

    let answer = r#"{"scene": "4A", "take": 2, "roll": null, "closes_s": 1.25}"#;
    let at = ["--start", "0", "--end", "1", "--as", "human"];
    film.ok(&[&["annotate", "a.mp4", "slate_read", answer], &at[..]].concat());
    assert_eq!(count(&film.ok(&["slate", "read"]), "unsettled"), 0);
}
