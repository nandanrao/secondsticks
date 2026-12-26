use crate::film::{text, Film};
use serde_json::Value;
use std::fs;

const DATE: &str = "2026-01-01T10:00:00Z";

#[test]
fn proxy_makes_one_for_each_original_and_only_once() {
    let film = Film::new();
    let original = film.clip("DAY 1/A001/C0001.mp4", 30, "02:03:04:05", DATE);
    film.clip("DAY 1/A002/C0001.mp4", 24, "01:00:00:00", DATE);
    film.clip_with_sound("DAY 1/A002/C0002.mp4", 24);
    film.uneven_clip("DAY 1/A002/C0003.mp4");
    film.scan();
    let bytes = fs::read(&original).unwrap();

    assert_eq!(film.ok(&["proxy", "--dry-run"])["would_make"], 3);
    let report = film.ok(&["proxy"]);
    assert_eq!(report["done"], 3, "{report}");
    assert_eq!(report["variable_frame_rate"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read(&original).unwrap(), bytes);

    let rows = film.rows();
    let again = film.ok(&["proxy"]);
    assert_eq!(
        (&again["run"], &again["skipped"]),
        (&Value::Null, &3.into())
    );
    assert_eq!(film.rows(), rows);

    let shown = film.ok(&["show", text(&original)]);
    let proxy = film.ok(&["show", shown["proxies"][0].as_str().unwrap()]);
    let path = proxy["locations"][0].as_str().unwrap();
    assert!(path.starts_with(text(&film.project)) && path.ends_with("A001/C0001_Proxy.mov"));
    let video = &proxy["annotations"]["probe"]["value"]["video"];
    assert_eq!(
        (&video["frames"], &video["timecode"]),
        (&30.into(), &"02:03:04:05".into())
    );
    assert_eq!(film.ok(&["undo"])["runs"][0]["command"], "proxy");
}

#[test]
fn proxy_never_replaces_a_file() {
    let film = Film::new();
    let original = film.clip("a.mp4", 24, "01:00:00:00", DATE);
    film.scan();
    let to = film.project.join("made");
    let inside = original
        .strip_prefix("/")
        .unwrap()
        .with_file_name("a_Proxy.mov");
    let target = to.join(inside);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "mine").unwrap();
    film.exits(1, &["proxy", "--to", text(&to)]);
    assert_eq!(fs::read(&target).unwrap(), b"mine");
}
