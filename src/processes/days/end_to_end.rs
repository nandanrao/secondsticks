use crate::film::{count, Film};
use serde_json::Value;
use std::fs;

#[test]
fn days_finds_an_offset_and_saves_it_once() {
    let film = Film::new();
    film.exits(2, &["days"]);
    for (i, minute) in [0, 5, 7, 19, 22, 41].into_iter().enumerate() {
        let filmed = format!("2026-01-01T14:{minute:02}:05Z");
        film.clip(
            &format!("DAY 1/A001/{i}.mp4"),
            24 + i as u32,
            "01:00:00:00",
            &filmed,
        );
        let recorded = format!("10:{minute:02}:00");
        let tags = [
            ("origination_date", "2026-01-01"),
            ("origination_time", &recorded),
            ("originator", "ZOOM F3"),
        ];
        film.sound(&format!("DAY 1/SOUND/{i}.wav"), 300 + i as u32, &tags);
    }
    film.sound("DAY 1/SOUND/LAV 1/x.wav", 900, &[]);
    film.scan();

    let report = film.ok(&["days"]);
    let f3 = report["days"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["device"] == "ZOOM F3")
        .unwrap();
    assert_eq!(f3["offset_s"], 4.0 * 3600.0 + 5.0);
    let rows = film.rows();
    assert_eq!(rows["day_devices"].len(), 3);
    assert_eq!(film.ok(&["days"])["run"], Value::Null);
    assert_eq!(film.rows(), rows);
}

#[test]
fn days_reports_files_in_several_days_or_none_every_time() {
    let film = Film::new();
    let a = film.sound("DAY 1/SOUND/a.wav", 300, &[]);
    fs::copy(&a, film.path("DAY 2/SOUND/a.wav")).unwrap();
    film.sound("elsewhere/b.wav", 400, &[]);
    film.scan();
    for _ in 0..2 {
        let report = film.ok(&["days"]);
        assert_eq!(count(&report, "several_days"), 1);
        assert_eq!(count(&report, "no_day"), 1);
    }
}
