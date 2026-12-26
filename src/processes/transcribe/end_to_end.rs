use crate::film::google::said;
use crate::film::{count, text, Film};
use serde_json::json;

#[test]
fn transcribes_each_file_once() {
    let film = Film::new();
    let sound = film.sound("a.wav", 300, &[]);
    film.clip("no sound.mp4", 24, "01:00:00:00", "2026-01-01T10:00:00Z");
    film.scan();

    let plan = film.ok(&["transcribe", "--dry-run"]);
    assert_eq!(plan["would_send"], 1);
    assert!(film.google.sounds().is_empty(), "a dry run sends nothing");

    let report = film.ok(&["transcribe"]);
    assert_eq!(
        (&report["done"], &report["cost_usd"]),
        (&1.into(), &1.5.into())
    );
    let google = &film.google;
    assert_eq!((google.sounds().len(), google.deleted()), (1, 1));
    assert!(google.sounds()[0].starts_with(b"fLaC"));
    assert_eq!(google.questions()[0]["store"], false);
    let shown = film.ok(&["show", text(&sound), "--kind", "transcript"]);
    let saved = &shown["annotations"]["transcript"];
    assert_eq!(saved["value"]["text"], "Mark.");
    assert_eq!(saved["source"], "gemini/gemini-helium");

    let rows = film.rows();
    let again = film.ok(&["transcribe"]);
    assert_eq!(
        (&again["skipped"], &again["cost_usd"]),
        (&1.into(), &0.0.into())
    );
    assert_eq!((film.rows(), google.questions().len()), (rows, 1));

    film.ok(&["transcribe", text(&sound), "--redo"]);
    assert_eq!(google.questions().len(), 2);
}

#[test]
fn a_silent_file_is_finished_without_being_sent() {
    let film = Film::new();
    let path = film.silence("a.wav");
    film.scan();
    let report = film.ok(&["transcribe"]);
    assert_eq!(
        (&report["done"], &report["cost_usd"]),
        (&1.into(), &0.0.into())
    );
    assert!(film.google.sounds().is_empty());
    let shown = film.ok(&["show", text(&path), "--kind", "transcript"]);
    assert_eq!(shown["annotations"]["transcript"]["value"]["text"], "");
}

#[test]
fn a_bad_answer_is_reported_and_picked_up_by_the_next_run() {
    let film = Film::new();
    film.sound("a.wav", 300, &[]);
    film.sound("b.wav", 500, &[]);
    film.scan();
    film.google.answer_next(200, said("late").clone());
    let nonsense = json!({"status": "completed", "usage": {"total_input_tokens": 1_000_000},
        "steps": [{"type": "model_output", "content": [{"type": "text", "text": "I cannot."}]}]});
    film.google.answer_next(200, nonsense);
    let report = film.exits(1, &["transcribe"]);
    assert_eq!((&report["done"], count(&report, "failed")), (&1.into(), 1));
    assert_eq!(report["cost_usd"], 3.0, "a bad answer is paid for too");
    assert_eq!(film.google.deleted(), 2);
    let report = film.ok(&["transcribe"]);
    assert_eq!(
        (&report["done"], &report["skipped"]),
        (&1.into(), &1.into())
    );
}

#[test]
fn a_busy_moment_is_waited_out() {
    let film = Film::new();
    film.sound("a.wav", 300, &[]);
    film.scan();
    film.google.answer_next(503, json!({}));
    assert_eq!(film.ok(&["transcribe"])["done"], 1);
    assert_eq!(film.google.questions().len(), 2);
}

#[test]
fn no_credit_stops_the_run_early() {
    let film = Film::new();
    for i in 0..30 {
        film.sound(&format!("{i}.wav"), 300 + i, &[]);
    }
    film.scan();
    for _ in 0..30 {
        film.google
            .answer_next(402, json!({"error": {"message": "no credit"}}));
    }
    let report = film.exits(1, &["transcribe"]);
    let (failed, not_tried) = (count(&report, "failed"), &report["not_tried"]);
    assert!(report["failed"][0]["error"]
        .as_str()
        .unwrap()
        .contains("no credit"));
    assert_eq!(not_tried.as_u64().unwrap() as usize + failed, 30);
    assert!(failed < 30, "{failed} failed");
}

#[test]
fn an_unknown_model_or_a_refused_key_sends_nothing() {
    let mut film = Film::new();
    film.sound("a.wav", 300, &[]);
    film.scan();
    film.exits(2, &["transcribe", "--model", "gemini/other"]);
    for key in ["", "wrong"] {
        film.key = key.into();
        film.exits(2, &["transcribe"]);
    }
    std::fs::write(film.project.join(".env"), "GEMINI_API_KEY=test-key\n").unwrap();
    assert!(film.google.sounds().is_empty());
    film.key = String::new();
    assert_eq!(film.ok(&["transcribe"])["done"], 1);
}
