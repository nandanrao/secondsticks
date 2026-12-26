//! Every command, run as a person would. Each process keeps its own tests in its folder; the ones here
//! cover several.

mod film;

#[path = "../src/processes/annotate/end_to_end.rs"]
mod annotate;
#[path = "../src/processes/days/end_to_end.rs"]
mod days;
#[path = "../src/processes/describe/end_to_end.rs"]
mod describe;
#[path = "../src/processes/export/end_to_end.rs"]
mod export;
#[path = "../src/processes/locations/end_to_end.rs"]
mod locations;
#[path = "../src/processes/pair/end_to_end.rs"]
mod pair;
#[path = "../src/processes/proxies/end_to_end.rs"]
mod proxies;
#[path = "../src/processes/proxy/end_to_end.rs"]
mod proxy;
#[path = "../src/processes/scan/end_to_end.rs"]
mod scan;
#[path = "../src/processes/slate_find/end_to_end.rs"]
mod slate_find;
#[path = "../src/processes/slate_read/end_to_end.rs"]
mod slate_read;
#[path = "../src/processes/sync/end_to_end.rs"]
mod sync;
#[path = "../src/processes/takes/end_to_end.rs"]
mod takes;
#[path = "../src/processes/transcribe/end_to_end.rs"]
mod transcribe;
#[path = "../src/processes/undo/end_to_end.rs"]
mod undo;

use crate::film::{text, Film};
use std::process::Command;

#[test]
fn a_dry_run_saves_nothing() {
    let film = Film::new();
    let a = film.sound("DAY 1/SOUND/a.wav", 300, &[]);
    assert_eq!(
        film.ok(&["scan", text(&film.media), "--dry-run"])["would_read"],
        1
    );
    let run = film.scan()["run"].clone();
    let rows = film.rows();
    film.ok(&["days", "--dry-run"]);
    film.ok(&[
        "annotate",
        text(&a),
        "scene_take",
        r#"{"scene": "1", "take": 1, "tracks": []}"#,
        "--dry-run",
    ]);
    film.ok(&["undo", run.as_str().unwrap(), "--dry-run"]);
    assert_eq!(film.rows(), rows);
}

#[test]
fn bad_settings_stop_every_command() {
    let film = Film::new();
    film.set("camera:", "camra: x");
    for args in [&["undo"][..], &["days"], &["scan", "."]] {
        let error = String::from_utf8(film.output(args).stderr).unwrap();
        assert!(error.contains("camra") && error.contains("line"), "{error}");
    }
}

#[test]
fn without_a_project_nothing_runs() {
    let film = Film::new();
    let out = Command::new(env!("CARGO_BIN_EXE_secondsticks"))
        .arg("undo")
        .current_dir(&film.media)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
