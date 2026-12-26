use crate::film::{text, Film, Rows};
use std::fs;

#[test]
fn undo_after_each_command_restores_the_database() {
    let film = Film::new();
    let a = film.sound("DAY 1/SOUND/a.wav", 300, &[]);
    let mut history: Vec<(String, Rows)> = Vec::new();
    let mut step = |args: &[&str]| {
        let before = film.rows();
        let run = film.ok(args)["run"].as_str().unwrap().to_string();
        history.push((run, before));
    };
    let media = text(&film.media);
    step(&["scan", media]);
    step(&["annotate", text(&a), "slate_found", r#"{"none": true}"#]);
    step(&["days"]);
    fs::rename(&a, film.path("DAY 1/SOUND/b.wav")).unwrap();
    step(&["scan", media]);

    film.exits(2, &["undo", &history[0].0]);
    film.exits(2, &["undo", "2020-01-01T00:00:00.000Z"]);
    for (run, before) in history.iter().rev() {
        film.ok(&["undo", run]);
        assert_eq!(&film.rows(), before);
    }
}
