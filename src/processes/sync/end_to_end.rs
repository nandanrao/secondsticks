use crate::film::{count, Film};
use serde_json::Value;

const CLIP: &str = "DAY 1/A001/a.mp4";

/// Two takes with different sound. Take 2's clip starts before its sound file.
fn two_takes() -> Film {
    let film = Film::new();
    film.heard_clip(CLIP, 1, 0.0, 8.0);
    film.heard_clip("DAY 1/A001/b.mp4", 2, 1.0, 8.0);
    film.heard_sound("DAY 1/SOUND/one.wav", 1, 2.5, 5.0);
    film.heard_sound("DAY 1/SOUND/two.wav", 2, 0.0, 9.5);
    film.scan();
    film
}

fn offset(report: &Value, clip: &str, sound: &str) -> f64 {
    let ends =
        |pair: &Value, field: &str, name: &str| pair[field].as_str().unwrap().ends_with(name);
    let pairs = report["pairs"].as_array().unwrap();
    let is_it = |p: &&Value| ends(p, "clip", clip) && ends(p, "sound", sound);
    pairs.iter().find(is_it).unwrap()["offset_s"]
        .as_f64()
        .unwrap()
}

#[test]
fn sync_finds_each_clips_sound_and_where_it_starts() {
    let film = two_takes();
    let before = film.rows();
    let dry = film.ok(&["sync", "--dry-run"]);
    assert_eq!(film.rows(), before);
    assert_eq!(count(&dry, "pairs"), 2);

    let report = film.ok(&["sync"]);
    assert!((offset(&report, "a.mp4", "one.wav") - 2.5).abs() < 0.03);
    assert!((offset(&report, "b.mp4", "two.wav") + 1.0).abs() < 0.03);
    let rows = film.rows();
    assert_eq!(rows["pairs"].len(), 2);
    assert_eq!(film.ok(&["sync"])["run"], Value::Null);
    assert_eq!(film.rows(), rows);
}

#[test]
fn a_clip_with_other_sound_is_left_alone() {
    let film = Film::new();
    film.heard_clip(CLIP, 1, 0.0, 8.0);
    film.heard_sound("DAY 1/SOUND/other.wav", 7, 0.0, 8.0);
    film.heard_sound("DAY 2/SOUND/same.wav", 1, 0.0, 8.0);
    film.scan();
    let report = film.ok(&["sync"]);
    assert_eq!(
        (count(&report, "pairs"), count(&report, "clips_alone")),
        (0, 1)
    );
}

#[test]
fn undoing_a_scan_that_pairs_rest_on_asks_for_the_pairs_first() {
    let film = Film::new();
    film.heard_clip(CLIP, 1, 0.0, 8.0);
    film.heard_sound("DAY 1/SOUND/one.wav", 1, 2.5, 5.0);
    let scan = film.scan()["run"].clone();
    let sync = film.ok(&["sync"])["run"].clone();
    film.exits(2, &["undo", scan.as_str().unwrap()]);
    film.ok(&["undo", sync.as_str().unwrap()]);
    film.ok(&["undo", scan.as_str().unwrap()]);
    assert!(film.rows()["files"].is_empty());
}
