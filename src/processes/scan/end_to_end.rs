use crate::film::{count, text, Film};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_second_scan_saves_nothing() {
    let film = Film::new();
    film.sound("a.wav", 300, &[]);
    film.clip("b.mp4", 24, "01:00:00:00", "2026-01-01T10:00:00Z");
    fs::write(film.path("notes.txt"), "x").unwrap();
    let first = film.scan();
    assert_eq!(
        (&first["new"], &first["ignored"]["txt"]),
        (&2.into(), &1.into())
    );
    let rows = film.rows();
    let second = film.scan();
    assert_eq!(
        (second["run"].clone(), second["skipped"].clone()),
        (Value::Null, 2.into())
    );
    assert_eq!(film.rows(), rows);
}

#[test]
fn a_bad_file_is_reported_and_picked_up_again_while_the_rest_go_on() {
    let film = Film::new();
    film.sound("good.wav", 300, &[]);
    fs::write(film.path("empty.wav"), "").unwrap();
    fs::write(film.path("damaged.mp4"), "not a film").unwrap();
    let locked = film.sound("locked.wav", 500, &[]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let report = film.exits(1, &["scan", text(&film.media)]);
    assert_eq!((&report["done"], count(&report, "failed")), (&1.into(), 3));

    let rows = film.rows();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
    let report = film.exits(1, &["scan", text(&film.media)]);
    assert_eq!((&report["done"], count(&report, "failed")), (&1.into(), 2));
    assert_eq!(film.rows()["files"].len(), rows["files"].len() + 1);
}

#[test]
fn a_variable_frame_rate_is_reported_by_every_scan() {
    let film = Film::new();
    film.clip("steady.mp4", 24, "01:00:00:00", "2026-01-01T10:00:00Z");
    film.uneven_clip("uneven.mp4");
    for _ in 0..2 {
        assert_eq!(count(&film.scan(), "variable_frame_rate"), 1);
    }
}
