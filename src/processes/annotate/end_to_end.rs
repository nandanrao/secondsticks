use crate::film::{text, Film};

#[test]
fn an_annotation_must_fit_the_kind_and_the_file() {
    let film = Film::new();
    let a = film.sound(
        "a.wav",
        300,
        &[("comment", "zSCENE=24\r\nzTAKE=003\r\nzTRK3=BOOM")],
    );
    film.scan();
    let a = text(&a);
    film.exits(2, &["annotate", a, "slates", "{}"]);
    film.exits(
        2,
        &[
            "annotate",
            a,
            "scene_take",
            r#"{"scene": "24", "tkae": 4, "tracks": []}"#,
        ],
    );
    let slate = r#"{"scene": "24", "take": 4, "roll": null, "closes_s": 0.5}"#;
    film.exits(2, &["annotate", a, "slate_read", slate]);
    film.exits(
        2,
        &[
            "annotate",
            a,
            "slate_read",
            slate,
            "--start",
            "0",
            "--end",
            "60",
        ],
    );
    let label = r#"{"scene": "61A", "take": 4, "tracks": []}"#;
    film.exits(2, &["annotate", "nothing.wav", "scene_take", label]);

    let partial = film.output(&["annotate", a, "scene_take", r#"{"scene": "61A"}"#]);
    let error = String::from_utf8(partial.stderr).unwrap();
    assert!(
        error.contains("`take`") && error.contains("\"tracks\": []"),
        "{error}"
    );

    film.ok(&["annotate", a, "scene_take", label, "--as", "human"]);
    let label = &film.ok(&["show", a])["annotations"]["scene_take"];
    assert_eq!(label["source"], "human");
    assert_eq!(
        (&label["value"]["scene"], &label["value"]["take"]),
        (&"61A".into(), &4.into())
    );
    let every = film.ok(&["show", a, "--all"]);
    assert_eq!(
        every["annotations"]["scene_take"].as_array().unwrap().len(),
        2
    );
}
