use crate::film::{count, text, Film};
use serde_json::json;

#[test]
fn takes_brings_clip_slate_and_sound_together() {
    let film = Film::new();
    let clip = film.heard_clip("DAY 1/A001/a.mp4", 1, 0.0, 8.0);
    film.heard_clip("DAY 1/A001/b.mp4", 5, 0.0, 6.0);
    let sound = film.heard_sound("DAY 1/SOUND/one.wav", 1, 2.5, 5.0);
    film.heard_sound("DAY 1/SOUND/alone.wav", 9, 0.0, 5.0);
    film.scan();
    film.ok(&["sync"]);
    // What is said about the slate in the sound file is about the clip too.
    let slate = r#"{"scene": "12A", "take": 3, "roll": null, "closes_s": 1.0}"#;
    let said = ["--start", "0.5", "--end", "1.5", "--as", "human"];
    film.ok(&[&["annotate", text(&sound), "slate_read", slate][..], &said].concat());

    let rows = film.rows();
    let report = film.ok(&["takes"]);
    assert_eq!(film.rows(), rows);
    assert_eq!(count(&report, "takes"), 2);
    let take = &report["takes"][0];
    assert_eq!(take["path"], text(&clip));
    assert_eq!(
        take["label"],
        json!({"scene": "12A", "take": 3, "confidence": 1.0})
    );
    assert!((take["closes_s"].as_f64().unwrap() - 3.5).abs() < 0.03);
    assert_eq!(count(take, "sounds"), 1);
    assert_eq!(
        (&report["no_slate"], count(&report, "sound_with_no_clip")),
        (&json!(1), 1)
    );

    let one = film.ok(&["takes", text(&clip)]);
    assert_eq!(
        (count(&one, "takes"), count(&one, "sound_with_no_clip")),
        (1, 0)
    );
}
