use crate::film::Film;
use serde_json::Value;

const CLIP: &str = "DAY 1/A001/a.mp4";
const SOUND: &str = "DAY 1/SOUND/a.wav";

#[test]
fn what_a_person_says_stays_whatever_sync_works_out() {
    let film = Film::new();
    let clip = film.heard_clip(CLIP, 1, 0.0, 6.0);
    let sound = film.heard_sound(SOUND, 1, 1.5, 4.0);
    film.scan();
    let (clip, sound) = (clip.to_str().unwrap(), sound.to_str().unwrap());

    film.ok(&["pair", clip, sound, "--not", "--as", "human", "--dry-run"]);
    assert!(film.rows()["pairs"].is_empty());
    film.ok(&["pair", clip, sound, "--not", "--as", "human"]);
    assert_eq!(film.ok(&["sync"])["run"], Value::Null);
    let shown = film.ok(&["show", clip]);
    assert_eq!(shown["pairs"], serde_json::json!([]));
    assert_eq!(film.ok(&["undo"])["runs"][0]["command"], "pair");

    film.ok(&["pair", clip, sound, "--offset", "-0.25", "--as", "human"]);
    let shown = film.ok(&["show", sound]);
    assert_eq!(shown["pairs"][0]["offset_s"], -0.25);
    assert_eq!(shown["pairs"][0]["source"], "human");
}

#[test]
fn pair_refuses_what_cannot_be() {
    let film = Film::new();
    let clip = film.heard_clip(CLIP, 1, 0.0, 6.0);
    let sound = film.heard_sound(SOUND, 1, 1.5, 4.0);
    film.scan();
    let (clip, sound) = (clip.to_str().unwrap(), sound.to_str().unwrap());
    film.exits(2, &["pair", sound, clip]);
    film.exits(2, &["pair", clip, sound, "--offset", "7"]);
    let both = film.output(&["pair", clip, sound, "--offset", "1", "--not"]);
    assert!(!both.status.success());
}
