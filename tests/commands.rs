//! Every command, run as a person would, on small generated media (plan §6.6).

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

struct Film {
    _dir: TempDir,
    project: PathBuf,
    media: PathBuf,
}

type Rows = BTreeMap<&'static str, Vec<String>>;

impl Film {
    fn new() -> Film {
        let dir = TempDir::new().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let film = Film {
            project: root.join("film"),
            media: root.join("media"),
            _dir: dir,
        };
        fs::create_dir(&film.project).unwrap();
        fs::create_dir(&film.media).unwrap();
        film.ok(&["init"]);
        film.set("camera:", r#"camera: "DAY {day}/{roll}""#);
        film.set("sound:", r#"sound: "DAY {day}/SOUND/**""#);
        film
    }

    fn set(&self, setting: &str, line: &str) {
        let path = self.project.join("secondsticks.yaml");
        let old = fs::read_to_string(&path).unwrap();
        let is_it = |l: &&str| l.trim_start().starts_with(setting);
        let current = old.lines().find(is_it).unwrap();
        fs::write(&path, old.replace(current, &format!("  {line}"))).unwrap();
    }

    fn output(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_secondsticks"))
            .arg("--json")
            .args(args)
            .current_dir(&self.project)
            .output()
            .unwrap()
    }

    fn exits(&self, code: i32, args: &[&str]) -> Value {
        let out = self.output(args);
        let error = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{args:?}: {error}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn ok(&self, args: &[&str]) -> Value {
        self.exits(0, args)
    }

    fn scan(&self) -> Value {
        self.ok(&["scan", self.media.to_str().unwrap()])
    }

    fn path(&self, name: &str) -> PathBuf {
        let path = self.media.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        path
    }

    fn rows(&self) -> Rows {
        let db = rusqlite::Connection::open(self.project.join("secondsticks.db")).unwrap();
        ["files", "locations", "annotations", "day_devices"]
            .map(|t| (t, table(&db, t)))
            .into()
    }

    /// A second of sound; `pitch` makes files differ.
    fn sound(&self, name: &str, pitch: u32, tags: &[(&str, &str)]) -> PathBuf {
        let path = self.path(name);
        let tone = format!("sine=frequency={pitch}:duration=1");
        ffmpeg(
            &["-f", "lavfi", "-i", &tone, "-write_bext", "1"],
            tags,
            &path,
        );
        path
    }

    fn clip(&self, name: &str, frames: u32, timecode: &str, date: &str) -> PathBuf {
        let path = self.path(name);
        let (picture, frames) = ("testsrc=size=64x36:rate=24", frames.to_string());
        let args = [
            "-f",
            "lavfi",
            "-i",
            picture,
            "-frames:v",
            &frames,
            "-timecode",
            timecode,
        ];
        ffmpeg(&args, &[("creation_time", date)], &path);
        path
    }
}

fn table(db: &rusqlite::Connection, name: &str) -> Vec<String> {
    let mut query = db
        .prepare(&format!("SELECT * FROM {name} ORDER BY rowid"))
        .unwrap();
    let columns = query.column_count();
    let rows = query.query_map([], |r| {
        let cells = (0..columns).map(|i| {
            r.get::<_, rusqlite::types::Value>(i)
                .map(|v| format!("{v:?}"))
        });
        Ok(cells.collect::<Result<Vec<_>, _>>()?.join("|"))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

fn ffmpeg(input: &[&str], tags: &[(&str, &str)], output: &Path) {
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-nostdin", "-y"]).args(input);
    for (name, value) in tags {
        command.args(["-metadata", &format!("{name}={value}")]);
    }
    assert!(command.arg(output).status().unwrap().success());
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn count(report: &Value, field: &str) -> usize {
    report[field].as_array().unwrap().len()
}

fn problems(report: &Value) -> Vec<&str> {
    let found = report["problems"].as_array().unwrap().iter();
    found.map(|p| p["problem"].as_str().unwrap()).collect()
}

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
fn a_dry_run_saves_nothing() {
    let film = Film::new();
    let a = film.sound("DAY 1/SOUND/a.wav", 300, &[]);
    assert_eq!(
        film.ok(&["scan", text(&film.media), "--dry-run"])["would_read"],
        1
    );
    let run = film.scan()["run"].clone();
    let rows = film.rows();
    film.ok(&["days", "--dry-run"]);
    film.ok(&[
        "annotate",
        text(&a),
        "scene_take",
        r#"{"scene": "1", "take": 1}"#,
        "--dry-run",
    ]);
    film.ok(&["undo", run.as_str().unwrap(), "--dry-run"]);
    assert_eq!(film.rows(), rows);
}

#[test]
fn annotations_follow_a_file_through_renaming_moving_deleting_and_returning() {
    let film = Film::new();
    let a = film.sound("a.wav", 300, &[]);
    film.sound("b.wav", 400, &[]);
    film.scan();
    let label = r#"{"scene": "69A", "take": 1}"#;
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
    assert!(problems(&film.ok(&["check"])).contains(&"missing"));
    assert_eq!(is_still_labelled("renamed.wav"), 0);

    fs::rename(&aside, &a).unwrap();
    assert_eq!(count(&film.scan(), "returned"), 1);
    assert_eq!(is_still_labelled("a.wav"), 1);
    assert!(!problems(&film.ok(&["check"])).contains(&"missing"));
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

    let found = film.ok(&["check"]);
    assert_eq!(
        problems(&found)
            .iter()
            .filter(|p| **p == "not_probed")
            .count(),
        2
    );
    let rows = film.rows();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
    let report = film.exits(1, &["scan", text(&film.media)]);
    assert_eq!((&report["done"], count(&report, "failed")), (&1.into(), 2));
    assert_eq!(film.rows()["files"].len(), rows["files"].len() + 1);
}

#[test]
fn existing_proxies_are_linked_only_to_their_own_original() {
    let film = Film::new();
    let date = "2026-01-01T10:00:00Z";
    film.clip("proxies/A001C001_Proxy.mov", 24, "01:00:00:00", date);
    film.clip("proxies/A001C002_Proxy.mov", 24, "02:00:00:00", date);
    film.clip("A001C002.mp4", 30, "02:00:00:00", date);
    let report = film.scan();
    assert_eq!(
        (
            &report["proxies_linked"],
            count(&report, "proxies_unlinked")
        ),
        (&0.into(), 2)
    );

    film.clip("A001C001.mp4", 24, "01:00:00:00", date);
    let report = film.scan();
    assert_eq!(
        (
            &report["proxies_linked"],
            count(&report, "proxies_unlinked")
        ),
        (&1.into(), 1)
    );
    assert_eq!(count(&film.ok(&["show", "A001C001.mp4"]), "proxies"), 1);
    assert_eq!(film.scan()["run"], Value::Null);
}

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
    assert_eq!(film.ok(&["check"])["to_do"][0], "days: 3 devices to do");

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
    let checked = film.ok(&["check"]);
    assert_eq!(
        (count(&checked, "to_do"), count(&checked, "problems")),
        (0, 0)
    );
}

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

#[test]
fn bad_settings_stop_every_command() {
    let film = Film::new();
    film.set("camera:", "camra: x");
    for args in [&["check"][..], &["undo"], &["days"], &["scan", "."]] {
        let error = String::from_utf8(film.output(args).stderr).unwrap();
        assert!(error.contains("camra") && error.contains("line"), "{error}");
    }
}

#[test]
fn without_a_project_nothing_runs() {
    let film = Film::new();
    let out = Command::new(env!("CARGO_BIN_EXE_secondsticks"))
        .arg("check")
        .current_dir(&film.media)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
