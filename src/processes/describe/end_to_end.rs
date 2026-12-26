use crate::film::google::answered;
use crate::film::Film;
use serde_json::json;

#[test]
fn describes_each_clip_once_in_the_fixed_words() {
    let film = Film::new();
    film.clip("a.mp4", 48, "01:00:00:00", "2026-01-01T10:00:00Z");
    film.sound("b.wav", 300, &[]);
    film.scan();
    let mut description = json!({"setting": "interior", "time_of_day": "night", "shot_size": "huge",
        "angle": "eye level", "framing": "steady", "location": "kitchen",
        "people": [{"looks": "man, grey shirt"}], "summary": "A man waits."});
    film.google.answer_next(200, answered(&description));
    film.exits(1, &["describe"]);

    description["shot_size"] = json!("medium");
    film.google.answer_next(200, answered(&description));
    assert_eq!(film.ok(&["describe"])["done"], 1);
    let shown = film.ok(&["show", "a.mp4", "--kind", "description"]);
    assert_eq!(shown["annotations"]["description"]["value"], description);
    assert_eq!(film.ok(&["describe"])["skipped"], 1);
}
