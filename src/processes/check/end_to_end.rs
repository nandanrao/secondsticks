use crate::film::{problems, text, Film};
use std::fs;

#[test]
fn check_finds_files_in_two_days_or_none() {
    let film = Film::new();
    let a = film.sound("DAY 1/SOUND/a.wav", 300, &[]);
    fs::copy(&a, film.path("DAY 2/SOUND/a.wav")).unwrap();
    film.sound("elsewhere/b.wav", 400, &[]);
    film.scan();
    film.ok(&["days"]);
    assert_eq!(problems(&film.ok(&["check"])), ["two_days", "no_day"]);
    let one = film.media.join("elsewhere");
    assert_eq!(problems(&film.ok(&["check", text(&one)])), ["no_day"]);
}
