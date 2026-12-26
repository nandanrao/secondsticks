use crate::film::{count, Film};
use std::fs;

#[test]
fn export_places_the_sound_and_sends_what_is_unsure_to_review() {
    let film = Film::new();
    let clip = film.heard_clip("DAY 1/A001/a & b.mp4", 1, 0.0, 8.0);
    film.heard_clip("DAY 1/A001/c.mp4", 5, 0.0, 6.0);
    film.heard_sound("DAY 1/SOUND/one.wav", 1, 2.5, 5.0);
    film.scan();
    film.ok(&["sync"]);
    let clip = clip.to_str().unwrap();
    let label = r#"{"scene": "12A", "take": 3, "tracks": []}"#;
    film.ok(&["annotate", clip, "scene_take", label, "--as", "human"]);

    let report = film.ok(&["export"]);
    assert_eq!(
        (&report["done"], &report["to_review"]),
        (&2.into(), &1.into())
    );
    assert_eq!(count(&report, "files"), 3);
    let xml = fs::read_to_string(film.project.join("out/dailies.xml")).unwrap();
    assert!(xml.contains("<name>Scene 12A</name>") && xml.contains("<name>_REVIEW</name>"));
    assert!(xml.contains("a%20%26%20b.mp4") || xml.contains("a%20&amp;%20b.mp4"));
    // The sound starts 2.5 s into the clip: frame 60.
    assert!(xml.contains("<start>60</start>"), "{xml}");
}
