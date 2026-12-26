use crate::film::{count, text, Film};
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn annotations_follow_a_file_through_renaming_moving_deleting_and_returning() {
    let film = Film::new();
    let a = film.sound("a.wav", 300, &[]);
    film.sound("b.wav", 400, &[]);
    film.scan();
    let label = r#"{"scene": "69A", "take": 1, "tracks": []}"#;
    let id = film.ok(&["annotate", text(&a), "scene_take", label])["file"].clone();
    let is_still_labelled = |name: &str| {
        let shown = film.ok(&["show", name]);
        assert_eq!(shown["file"], id);
        assert_eq!(shown["annotations"]["scene_take"]["value"]["scene"], "69A");
        shown["locations"].as_array().unwrap().len()
    };

    let renamed = film.path("sub/renamed.wav");
    fs::rename(&a, &renamed).unwrap();
    assert_eq!(count(&film.scan(), "moved"), 1);
    assert_eq!(is_still_labelled("renamed.wav"), 1);

    let copy = film.path("copy.wav");
    fs::copy(&renamed, &copy).unwrap();
    assert_eq!(count(&film.scan(), "copied"), 1);
    assert_eq!(is_still_labelled("copy.wav"), 2);

    fs::remove_file(&copy).unwrap();
    let report = film.scan();
    assert_eq!(
        (count(&report, "copy_removed"), count(&report, "missing")),
        (1, 0)
    );

    let aside = film.project.with_file_name("aside.wav");
    fs::rename(&renamed, &aside).unwrap();
    assert_eq!(count(&film.scan(), "missing"), 1);
    let again = film.scan();
    assert_eq!(
        (count(&again, "missing"), count(&again, "newly_missing")),
        (1, 0)
    );
    assert_eq!(is_still_labelled("renamed.wav"), 0);

    fs::rename(&aside, &a).unwrap();
    let report = film.scan();
    assert_eq!(
        (count(&report, "returned"), count(&report, "missing")),
        (1, 0)
    );
    assert_eq!(is_still_labelled("a.wav"), 1);
}

#[test]
fn a_replaced_file_is_a_new_file_and_the_old_one_is_missing() {
    let film = Film::new();
    let a = film.sound("a.wav", 300, &[]);
    film.scan();
    let other = film.sound("a.flac", 500, &[]);
    fs::rename(other, &a).unwrap();
    let report = film.scan();
    assert_eq!((&report["new"], count(&report, "missing")), (&1.into(), 1));
}

#[test]
fn a_folder_that_cannot_be_read_never_makes_files_missing() {
    let film = Film::new();
    film.sound("sub/a.wav", 300, &[]);
    film.sound("b.wav", 400, &[]);
    film.scan();
    let rows = film.rows();
    let sub = film.media.join("sub");

    fs::set_permissions(&sub, fs::Permissions::from_mode(0o000)).unwrap();
    let result = film.output(&["scan", text(&film.media)]);
    fs::set_permissions(&sub, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(result.status.code(), Some(2));

    let unplugged = film.media.with_file_name("unplugged");
    fs::rename(&film.media, &unplugged).unwrap();
    film.exits(2, &["scan", text(&film.media)]);
    fs::create_dir(&film.media).unwrap();
    film.exits(2, &["scan", text(&film.media)]);
    assert_eq!(film.rows(), rows);
}
