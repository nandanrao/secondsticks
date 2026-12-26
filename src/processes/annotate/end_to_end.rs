use crate::film::{text, Film};

#[test]
fn a_correction_must_fit_the_kind_and_the_file() {
    let film = Film::new();
    let a = film.sound(
        "a.wav",
        300,
        &[("comment", "zSCENE=24\r\nzTAKE=003\r\nzTRK3=BOOM")],
    );
    film.scan();
    let a = text(&a);
    film.exits(2, &["annotate", a, "slates", "{}"]);
    film.exits(2, &["annotate", a, "scene_take", r#"{"tkae": 4}"#]);
    film.exits(2, &["annotate", a, "slate_read", r#"{"take": 4}"#]);
    film.exits(
        2,
        &[
            "annotate",
            a,
            "slate_read",
            r#"{"take": 4}"#,
            "--start",
            "0",
            "--end",
            "60",
        ],
    );
    film.exits(
        2,
        &["annotate", "nothing.wav", "scene_take", r#"{"take": 4}"#],
    );

    film.ok(&[
        "annotate",
        a,
        "scene_take",
        r#"{"scene": "61A"}"#,
        "--as",
        "human",
    ]);
    let label = &film.ok(&["show", a])["annotations"]["scene_take"];
    assert_eq!(label["source"], "human");
    assert_eq!(
        (&label["value"]["scene"], &label["value"]["take"]),
        (&"61A".into(), &3.into())
    );
    let every = film.ok(&["show", a, "--all"]);
    assert_eq!(
        every["annotations"]["scene_take"].as_array().unwrap().len(),
        2
    );
}
