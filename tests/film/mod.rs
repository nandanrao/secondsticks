//! A film to test on, made of small generated media (plan §6.6).

pub mod google;

use google::Google;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

pub struct Film {
    _dir: TempDir,
    pub project: PathBuf,
    pub media: PathBuf,
    pub google: Google,
    pub key: String,
}

pub type Rows = BTreeMap<&'static str, Vec<String>>;

impl Film {
    pub fn new() -> Film {
        let dir = TempDir::new().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let film = Film {
            project: root.join("film"),
            media: root.join("media"),
            google: Google::start(),
            key: "test-key".into(),
            _dir: dir,
        };
        fs::create_dir(&film.project).unwrap();
        fs::create_dir(&film.media).unwrap();
        film.ok(&["init"]);
        film.set("camera:", r#"camera: "DAY {day}/{roll}""#);
        film.set("sound:", r#"sound: "DAY {day}/SOUND/**""#);
        film
    }

    pub fn set(&self, setting: &str, line: &str) {
        let path = self.project.join("secondsticks.yaml");
        let old = fs::read_to_string(&path).unwrap();
        let is_it = |l: &&str| l.trim_start().starts_with(setting);
        let current = old.lines().find(is_it).unwrap();
        fs::write(&path, old.replace(current, &format!("  {line}"))).unwrap();
    }

    pub fn output(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_secondsticks"))
            .arg("--json")
            .args(args)
            .current_dir(&self.project)
            .env("SECONDSTICKS_GEMINI_URL", &self.google.address)
            .env("GEMINI_API_KEY", &self.key)
            .output()
            .unwrap()
    }

    pub fn exits(&self, code: i32, args: &[&str]) -> Value {
        let out = self.output(args);
        let error = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{args:?}: {error}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    pub fn ok(&self, args: &[&str]) -> Value {
        self.exits(0, args)
    }

    pub fn scan(&self) -> Value {
        self.ok(&["scan", self.media.to_str().unwrap()])
    }

    pub fn path(&self, name: &str) -> PathBuf {
        let path = self.media.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        path
    }

    pub fn rows(&self) -> Rows {
        let db = rusqlite::Connection::open(self.project.join("secondsticks.db")).unwrap();
        ["files", "locations", "annotations", "day_devices", "pairs"]
            .map(|t| (t, table(&db, t)))
            .into()
    }

    /// A second of sound; `pitch` makes files differ.
    pub fn sound(&self, name: &str, pitch: u32, tags: &[(&str, &str)]) -> PathBuf {
        let path = self.path(name);
        let tone = format!("sine=frequency={pitch}:duration=1");
        ffmpeg(
            &["-f", "lavfi", "-i", &tone, "-write_bext", "1"],
            tags,
            &path,
        );
        path
    }

    pub fn clip_with_sound(&self, name: &str, frames: u32) -> PathBuf {
        let path = self.path(name);
        let frames = frames.to_string();
        let args = [
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x36:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=300",
            "-frames:v",
            &frames,
            "-shortest",
        ];
        ffmpeg(&args, &[], &path);
        path
    }

    /// A clip in a room full of noise. The same `room` is the same noise; `from` is when in it the clip starts.
    pub fn heard_clip(&self, name: &str, room: u32, from: f64, seconds: f64) -> PathBuf {
        let path = self.path(name);
        let (noise, seconds) = (noise(room, from), seconds.to_string());
        let picture = "testsrc=size=64x36:rate=24";
        let args = [
            "-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", &noise, "-t", &seconds,
        ];
        ffmpeg(&args, &[], &path);
        path
    }

    /// The same for a sound file.
    pub fn heard_sound(&self, name: &str, room: u32, from: f64, seconds: f64) -> PathBuf {
        let path = self.path(name);
        let (noise, seconds) = (noise(room, from), seconds.to_string());
        ffmpeg(&["-f", "lavfi", "-i", &noise, "-t", &seconds], &[], &path);
        path
    }

    pub fn silence(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        ffmpeg(&["-f", "lavfi", "-i", "anullsrc=d=1"], &[], &path);
        path
    }

    /// A clip whose frames are not evenly spaced.
    pub fn uneven_clip(&self, name: &str) {
        let picture = "testsrc=size=64x36:rate=24:duration=2,select='lt(n,24)+not(mod(n,3))'";
        let input = ["-f", "lavfi", "-i", picture, "-fps_mode", "vfr"];
        ffmpeg(&input, &[], &self.path(name));
    }

    pub fn clip(&self, name: &str, frames: u32, timecode: &str, date: &str) -> PathBuf {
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

fn noise(room: u32, from: f64) -> String {
    format!("anoisesrc=seed={room}:amplitude=0.3,atrim=start={from},asetpts=PTS-STARTPTS")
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

pub fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

pub fn count(report: &Value, field: &str) -> usize {
    report[field].as_array().unwrap().len()
}
