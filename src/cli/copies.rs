//! `copies`: which files are on more than one drive, and which are not backed up (plan §5.15).

use crate::cli::drives::{connected, print_drives, rows, DriveRow};
use crate::cli::{print_json, print_table, Report};
use crate::core::copies::{gaps, standings, summarize, FileStanding, Standing, Summary, Total};
use crate::core::drive::{coverage, DriveId, DriveRole};
use crate::core::ignore::IgnoreList;
use crate::core::text;
use crate::io::project::Project;
use crate::io::store::Store;
use anyhow::Result;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub fn run(project: &Path, gaps: bool, json: bool) -> Result<()> {
    let project = Project::find(project)?;
    let ignore = project.settings()?.ignore;
    with_findings(&project.store()?, &ignore, &connected()?, |f, standings| {
        if json {
            return print_json(&json_report(f, standings, gaps));
        }
        if gaps {
            print_gaps(f, standings);
        } else {
            print_summary(f);
        }
        Ok(())
    })
}

fn with_findings<T>(
    store: &Store,
    ignore: &[String],
    connected: &BTreeSet<DriveId>,
    show: impl FnOnce(&Findings, &[FileStanding]) -> Result<T>,
) -> Result<T> {
    let (files, copies) = (store.files()?, store.current_copies()?);
    let conflicts = store.full_hash_conflicts()?;
    let ignore = IgnoreList::new(ignore, &store.drives()?)?;
    let drives = rows(&store.drives()?, &store.scans()?, &copies, connected);
    let standings = standings(&files, &copies, &conflicts, &store.last_paths()?, &ignore);
    let findings = Findings {
        summary: summarize(&standings),
        certain: backups_fully_seen(store)?,
        backup_capacity: drives
            .iter()
            .filter(|d| d.role == Some(DriveRole::Backup.as_str()))
            .map(|d| d.capacity)
            .sum(),
        unused: ignore
            .unused(&copies)
            .into_iter()
            .map(String::from)
            .collect(),
        drives,
    };
    show(&findings, &standings)
}

struct Findings {
    drives: Vec<DriveRow>,
    summary: Summary,
    /// Whether a file not found on a backup can be said not to be there.
    certain: bool,
    backup_capacity: u64,
    /// Entries of the ignore list that fit no file.
    unused: Vec<String>,
}

/// There is a backup drive, and scans have seen everything on every one.
fn backups_fully_seen(store: &Store) -> Result<bool> {
    let scans = store.scans()?;
    let drives = store.drives()?;
    let backups: Vec<_> = drives
        .iter()
        .filter(|d| d.role == Some(DriveRole::Backup))
        .collect();
    Ok(!backups.is_empty()
        && backups
            .iter()
            .all(|d| coverage(&d.drive.id, &scans).is_complete()))
}

impl Findings {
    fn total(&self, standing: Standing) -> Total {
        let found = self.summary.standings.get(&standing);
        found.copied().unwrap_or_default()
    }

    fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for d in self.drives.iter().filter(|d| d.role != Some("retired")) {
            let what = if d.last_full_scan.is_none() {
                "has never been completely scanned"
            } else if d.types_missed {
                "was last scanned before companion files (XML, CPF, checksum lists...) were cataloged; scan it again"
            } else if d.unfinished_since {
                "has a later scan that did not finish"
            } else {
                continue;
            };
            out.push(format!(
                "{} {what}: files on it may not be counted here",
                d.label
            ));
        }
        for d in self.drives.iter().filter(|d| d.role.is_none()) {
            out.push(format!(
                "{} has no role: set it with `secondsticks drives role`",
                d.label
            ));
        }
        for role in [DriveRole::Main, DriveRole::Backup] {
            if !self.drives.iter().any(|d| d.role == Some(role.as_str())) {
                out.push(format!("no drive has the role {}", role.as_str()));
            }
        }
        if !self.certain {
            out.push(
                "a file not found on a backup may still be there, until every backup is completely scanned"
                    .into(),
            );
        }
        for entry in &self.unused {
            out.push(format!("ignore: {entry:?} fits no cataloged file"));
        }
        if self.summary.on_main.bytes > self.backup_capacity && self.backup_capacity > 0 {
            out.push("the files on main drives do not fit on the backup drives".into());
        }
        out
    }

    fn describe(&self, standing: Standing) -> &'static str {
        match standing {
            Standing::Verified => "on main and backup, full hashes match",
            Standing::Matched => "on main and backup, quick fingerprints match",
            Standing::Conflict => "on main and backup, but FULL HASHES DISAGREE",
            Standing::MainOnly if self.certain => "on main only: NOT BACKED UP",
            Standing::MainOnly => "on main, not found on a backup so far",
            Standing::Ignored if self.certain => "ignored, not backed up anywhere",
            Standing::Ignored => "ignored, not found on a backup so far",
            Standing::BackupOnly => "on backup only",
            Standing::NoRole => "unclear: on a drive with no role, and not on both",
            Standing::RetiredOnly => "on retired drives only",
            Standing::Nowhere => "seen before, now on no drive",
        }
    }
}

fn print_summary(f: &Findings) {
    println!("Files as of the last scan of each drive\n");
    print_drives(&f.drives);
    println!();
    print_table(&standings_table(f), &[1, 2, 3, 4]);
    println!("\nFiles are counted by contents: one is on a backup if a file with the same contents is anywhere on it.");
    println!("Whether each one is also in its place there is what `secondsticks plan` says.");

    println!();
    let mut table: Vec<Vec<String>> = f
        .summary
        .by_drives
        .iter()
        .map(|(n, t)| {
            let s = if *n == 1 { "" } else { "s" };
            line(&format!("on {n} drive{s}, retired ones left out"), *t)
        })
        .collect();
    table.push(line(
        "with several copies on one drive (size of the extra copies)",
        f.summary.repeated,
    ));
    table.push(line(
        "whose full hashes disagree, on any drives",
        f.summary.disagreeing,
    ));
    print_table(&table, &[1, 2]);

    println!(
        "\nMain drives hold {} of different files. Backup drives can hold {} in total.",
        text::bytes(f.summary.on_main.bytes),
        text::bytes(f.backup_capacity)
    );
    print_warnings(f);
}

fn standings_table(f: &Findings) -> Vec<Vec<String>> {
    let companions = |s| f.summary.companions.get(&s).copied().unwrap_or_default();
    let footage = |s| f.total(s).without(companions(s));
    let row = |what: &str, footage: Total, companions: Total| {
        let mut cells = line(what, footage);
        cells.extend(line("", companions).split_off(1));
        cells
    };
    let heading = ["", "VIDEO AND AUDIO", "", "COMPANION FILES", ""];
    let mut table = vec![heading.map(String::from).to_vec()];
    table.extend(Standing::ALL.map(|s| row(f.describe(s), footage(s), companions(s))));
    let all = |of: &dyn Fn(Standing) -> Total| Standing::ALL.into_iter().map(of).sum();
    table.push(row(
        "all files, each counted once",
        all(&footage),
        all(&companions),
    ));
    table
}

fn print_gaps(f: &Findings, standings: &[FileStanding]) {
    print_folders(f, standings, Standing::MainOnly);
    if f.total(Standing::Ignored).files > 0 {
        println!();
        print_folders(f, standings, Standing::Ignored);
    }
    let unclear = f.total(Standing::NoRole);
    if unclear.files > 0 {
        println!(
            "\nNot listed: {} on a drive with no role ({})",
            text::files(unclear.files),
            text::bytes(unclear.bytes)
        );
    }
    println!("\nLast full scans:");
    print_drives(&f.drives);
    print_warnings(f);
}

fn print_folders(f: &Findings, standings: &[FileStanding], which: Standing) {
    let total = f.total(which);
    println!(
        "{}: {}, {}\n",
        f.describe(which),
        text::files(total.files),
        text::bytes(total.bytes)
    );
    let mut drive = None;
    let folders = gaps(standings, which);
    for group in folders.chunk_by(|a, b| a.drive == b.drive) {
        let first = &group[0];
        if drive.replace(first.drive).is_some() {
            println!();
        }
        println!("{} ({})", first.label, first.drive);
        let table: Vec<Vec<String>> = group
            .iter()
            .map(|g| {
                let folder = if g.folder.is_empty() {
                    "(top of the drive)"
                } else {
                    g.folder
                };
                line(folder, g.total)
            })
            .collect();
        print_table(&table, &[1, 2]);
    }
    if standings
        .iter()
        .any(|s| s.standing == which && s.copies.len() > 1)
    {
        println!("\nA file in several folders is listed in each, but counted once in the total.");
    }
}

fn print_warnings(f: &Findings) {
    let warnings = f.warnings();
    if !warnings.is_empty() {
        println!();
    }
    for w in warnings {
        println!("WARNING: {w}");
    }
}

fn line(what: &str, total: Total) -> Vec<String> {
    vec![
        format!("  {what}"),
        text::files(total.files),
        text::bytes(total.bytes),
    ]
}

#[derive(Debug, Clone, Copy, Serialize)]
struct TotalJson {
    files: u64,
    bytes: u64,
}

impl From<Total> for TotalJson {
    fn from(t: Total) -> Self {
        Self {
            files: t.files,
            bytes: t.bytes,
        }
    }
}

#[derive(Serialize)]
struct CopiesReport {
    #[serde(flatten)]
    report: Report,
    drives: Vec<DriveRow>,
    /// Whether `main_only` files are surely not backed up, as of the last scans.
    certain: bool,
    standings: BTreeMap<&'static str, TotalJson>,
    /// The part of `standings` that is companion files.
    companion_standings: BTreeMap<&'static str, TotalJson>,
    files_by_number_of_drives: BTreeMap<usize, TotalJson>,
    several_copies_on_one_drive: TotalJson,
    full_hashes_disagree: TotalJson,
    main_unique_bytes: u64,
    backup_capacity: u64,
    warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gaps: Option<GapsJson>,
    /// The same for files that only ignored folders have.
    #[serde(skip_serializing_if = "Option::is_none")]
    ignored: Option<GapsJson>,
}

#[derive(Serialize)]
struct GapsJson {
    folders: Vec<FolderJson>,
    files: Vec<GapFile>,
}

#[derive(Serialize)]
struct FolderJson {
    drive: String,
    drive_id: String,
    folder: String,
    #[serde(flatten)]
    total: TotalJson,
}

#[derive(Serialize)]
struct GapFile {
    file: String,
    size: u64,
    full_hashes_disagree: bool,
    locations: Vec<GapPlace>,
}

#[derive(Serialize)]
struct GapPlace {
    drive: String,
    drive_id: String,
    path: String,
}

fn json_report(f: &Findings, standings: &[FileStanding], with_gaps: bool) -> CopiesReport {
    CopiesReport {
        report: Report::new("copies", 0),
        drives: f.drives.clone(),
        certain: f.certain,
        standings: Standing::ALL
            .into_iter()
            .map(|s| (s.as_str(), f.total(s).into()))
            .collect(),
        companion_standings: f
            .summary
            .companions
            .iter()
            .map(|(s, t)| (s.as_str(), (*t).into()))
            .collect(),
        files_by_number_of_drives: f
            .summary
            .by_drives
            .iter()
            .map(|(n, t)| (*n, (*t).into()))
            .collect(),
        several_copies_on_one_drive: f.summary.repeated.into(),
        full_hashes_disagree: f.summary.disagreeing.into(),
        main_unique_bytes: f.summary.on_main.bytes,
        backup_capacity: f.backup_capacity,
        warnings: f.warnings(),
        gaps: with_gaps.then(|| gaps_json(standings, Standing::MainOnly)),
        ignored: with_gaps.then(|| gaps_json(standings, Standing::Ignored)),
    }
}

fn gaps_json(standings: &[FileStanding], which: Standing) -> GapsJson {
    GapsJson {
        folders: gaps(standings, which)
            .into_iter()
            .map(|g| FolderJson {
                drive: g.label.into(),
                drive_id: g.drive.to_string(),
                folder: g.folder.into(),
                total: g.total.into(),
            })
            .collect(),
        files: standings
            .iter()
            .filter(|s| s.standing == which)
            .map(|s| GapFile {
                file: s.file.id.to_string(),
                size: s.file.size,
                full_hashes_disagree: s.disagrees,
                locations: s
                    .copies
                    .iter()
                    .map(|c| GapPlace {
                        drive: c.label.clone(),
                        drive_id: c.location.drive.to_string(),
                        path: c.location.path.to_string(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::copies::CheckMethod;
    use crate::core::drive::{Drive, DriveFolder, DrivePath};
    use crate::core::hash::FullHash;
    use crate::core::location::{FileId, FileRecord, Location, Seen, Walk};
    use crate::core::run::RunTime;
    use crate::io::store::Writer;
    use serde_json::{json, Value};
    use tempfile::TempDir;

    struct Film {
        dir: TempDir,
        store: Store,
        ignore: Vec<String>,
    }

    fn time() -> RunTime {
        RunTime::from_millis(1_000).unwrap()
    }

    fn id(n: u8) -> DriveId {
        DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap()
    }

    fn walk(n: u8, found: &[(&str, &str)]) -> Walk {
        let seen = found
            .iter()
            .map(|(p, f)| {
                (
                    DrivePath::new(p).unwrap(),
                    Seen::File(FileId::new(f).unwrap()),
                )
            })
            .collect();
        Walk::new(id(n), DriveFolder::new("").unwrap(), seen).unwrap()
    }

    impl Film {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("film.db");
            Store::create(&path).unwrap();
            Self {
                store: Store::open(&path).unwrap(),
                dir,
                ignore: Vec::new(),
            }
        }

        fn save(&mut self, write: impl FnOnce(&Writer) -> Result<()>) {
            let mut run = self.store.start_run(time()).unwrap();
            run.save(write).unwrap();
        }

        fn scan(&mut self, n: u8, role: Option<DriveRole>, found: &[(&str, &str)]) {
            self.save(|w| {
                w.record_drive(&Drive {
                    id: id(n),
                    label: format!("Drive {n}"),
                    filesystem: "apfs".into(),
                    capacity: 25,
                })?;
                for (_, f) in found {
                    let id = FileId::new(f)?;
                    w.record_file(&FileRecord { id, size: 10 })?;
                }
                if let Some(role) = role {
                    w.set_drive_role(&id(n), role)?;
                }
                w.finish_scan(&walk(n, found), time()).map(|_| ())
            });
        }

        fn stop_scan(&mut self, n: u8) {
            let whole = DriveFolder::new("").unwrap();
            self.save(|w| w.record_stopped_scan(&id(n), &whole, time()));
        }

        /// Makes the scans so far look as if an older secondsticks made them.
        fn age_scans(&self) {
            let conn = rusqlite::Connection::open(self.dir.path().join("film.db")).unwrap();
            conn.execute("UPDATE scans SET types = 1", []).unwrap();
        }

        fn check(&mut self, n: u8, path: &str, file: &str, hash: &str) {
            let copy = Location {
                file: FileId::new(file).unwrap(),
                drive: id(n),
                path: DrivePath::new(path).unwrap(),
            };
            let hash = FullHash::new(&hash.repeat(64)).unwrap();
            self.save(|w| w.record_check(&copy, &hash, CheckMethod::Verify));
        }

        fn json(&self) -> Value {
            with_findings(&self.store, &self.ignore, &[id(1)].into(), |f, s| {
                Ok(serde_json::to_value(json_report(f, s, true))?)
            })
            .unwrap()
        }

        fn main_only_text(&self) -> &'static str {
            with_findings(&self.store, &self.ignore, &BTreeSet::new(), |f, _| {
                Ok(f.describe(Standing::MainOnly))
            })
            .unwrap()
        }
    }

    const MAIN: Option<DriveRole> = Some(DriveRole::Main);
    const BACKUP: Option<DriveRole> = Some(DriveRole::Backup);

    #[test]
    fn every_kind_of_file_is_counted_once_from_the_store() {
        let mut film = Film::new();
        let main = [
            ("D/ok", "ok"),
            ("D/quick", "quick"),
            ("D/bad", "bad"),
            ("D/only", "only"),
            ("E/only 2", "only"),
        ];
        film.scan(1, MAIN, &main);
        let backup = [
            ("ok", "ok"),
            ("quick", "quick"),
            ("bad", "bad"),
            ("old", "old"),
        ];
        film.scan(2, BACKUP, &backup);
        film.scan(3, None, &[("x", "loose")]);
        for (file, there) in [("ok", "1"), ("bad", "2")] {
            film.check(1, &format!("D/{file}"), file, "1");
            film.check(2, file, file, there);
        }

        let got = film.json();
        let one = json!({"files": 1, "bytes": 10});
        for standing in [
            "verified",
            "matched",
            "conflict",
            "main_only",
            "backup_only",
            "no_role",
        ] {
            assert_eq!(got["standings"][standing], one, "{standing}");
        }
        assert_eq!(got["several_copies_on_one_drive"], one);
        assert_eq!(got["full_hashes_disagree"], one);
        assert_eq!(got["main_unique_bytes"], 40);
        assert_eq!(got["backup_capacity"], 25);
        assert_eq!(got["certain"], true);
        assert_eq!(got["drives"][0]["connected"], true);
        assert_eq!(got["drives"][1]["connected"], false);
        let warnings = got["warnings"].to_string();
        assert!(warnings.contains("Drive 3 has no role"), "{warnings}");
        assert!(warnings.contains("do not fit"), "{warnings}");

        assert_eq!(got["gaps"]["files"][0]["file"], "only");
        let places = got["gaps"]["files"][0]["locations"].as_array().unwrap();
        assert_eq!(places[1]["path"], "E/only 2");
        assert_eq!(got["gaps"]["folders"][0]["folder"], "D");
        assert_eq!(got["gaps"]["folders"][0]["files"], 1);
    }

    #[test]
    fn nothing_is_called_not_backed_up_until_the_backups_are_fully_scanned() {
        let mut film = Film::new();
        film.scan(1, MAIN, &[("A", "a")]);
        let unsure = "on main, not found on a backup so far";
        assert_eq!(film.main_only_text(), unsure, "no backup drive yet");

        film.save(|w| {
            w.record_drive(&Drive {
                id: id(2),
                label: "Backup".into(),
                filesystem: "hfs".into(),
                capacity: 25,
            })?;
            w.set_drive_role(&id(2), DriveRole::Backup).map(|_| ())
        });
        film.stop_scan(2);
        assert_eq!(film.main_only_text(), unsure);
        let warnings = film.json()["warnings"].to_string();
        assert!(warnings.contains("Backup has never been completely scanned"));

        film.scan(2, BACKUP, &[]);
        assert_eq!(film.main_only_text(), "on main only: NOT BACKED UP");
        film.stop_scan(2);
        assert_eq!(film.main_only_text(), unsure);
        assert_eq!(film.json()["certain"], false);
    }

    #[test]
    fn companion_files_are_counted_apart_and_by_contents() {
        let mut film = Film::new();
        let main = [
            ("A.MP4", "a"),
            ("1/A.XML", "x"),
            ("2/A.XML", "x"),
            ("m.mhl", "m"),
        ];
        film.scan(1, MAIN, &main);
        film.scan(2, BACKUP, &[("A.MP4", "a"), ("1/A.XML", "x")]);
        let got = film.json();
        let one = json!({"files": 1, "bytes": 10});
        assert_eq!(got["standings"]["matched"]["files"], 2);
        assert_eq!(got["companion_standings"]["matched"], one);
        assert_eq!(got["companion_standings"]["main_only"], one);
        let table = with_findings(&film.store, &film.ignore, &BTreeSet::new(), |f, _| {
            Ok(crate::cli::table_lines(&standings_table(f), &[1, 2, 3, 4]))
        })
        .unwrap();
        let all: Vec<&str> = table.last().unwrap().split_whitespace().skip(5).collect();
        assert_eq!(all.join(" "), "1 file 10 bytes 2 files 20 bytes");
    }

    #[test]
    fn ignored_files_are_no_gaps_but_are_still_shown() {
        let mut film = Film::new();
        let main = [
            ("A.MP4", "a"),
            ("Proxies/A.MP4", "a"),
            ("Proxies/p.mov", "p"),
            ("Old/p.mov", "p"),
            ("Old/kept.mov", "k"),
        ];
        film.scan(1, MAIN, &main);
        film.scan(2, BACKUP, &[("kept.mov", "k")]);
        film.ignore = ["Drive 1:Proxies", "Drive 1:Old", "**/typo"]
            .map(String::from)
            .into();
        let got = film.json();
        for (standing, files) in [("main_only", 1), ("ignored", 1), ("matched", 1)] {
            assert_eq!(got["standings"][standing]["files"], files, "{standing}");
        }
        assert_eq!(got["gaps"]["files"][0]["file"], "a");
        assert_eq!(got["ignored"]["files"][0]["file"], "p");
        assert_eq!(got["ignored"]["folders"].as_array().unwrap().len(), 2);
        assert!(got["warnings"].to_string().contains("typo"));
    }

    #[test]
    fn a_scan_before_companion_files_proves_nothing_about_them() {
        let mut film = Film::new();
        film.scan(1, MAIN, &[("A", "a")]);
        film.scan(2, BACKUP, &[]);
        assert_eq!(film.json()["certain"], true);
        film.age_scans();
        let got = film.json();
        assert_eq!(got["certain"], false);
        assert_eq!(got["drives"][1]["types_missed"], true);
        assert!(got["warnings"].to_string().contains("companion files"));
        film.scan(2, BACKUP, &[]);
        assert_eq!(film.json()["certain"], true);
    }

    #[test]
    fn a_retired_backup_no_longer_counts() {
        let mut film = Film::new();
        film.scan(1, MAIN, &[("A", "a")]);
        film.scan(2, BACKUP, &[("A", "a"), ("B", "b")]);
        assert_eq!(film.json()["standings"]["matched"]["files"], 1);
        film.scan(2, Some(DriveRole::Retired), &[("A", "a"), ("B", "b")]);
        let got = film.json();
        assert_eq!(got["standings"]["main_only"]["files"], 1);
        assert_eq!(got["standings"]["retired_only"]["files"], 1);
        assert_eq!(
            got["files_by_number_of_drives"],
            json!({"1": {"files": 1, "bytes": 10}})
        );
        assert_eq!(got["certain"], false);
    }

    #[test]
    fn an_empty_film_can_be_asked() {
        let got = Film::new().json();
        assert_eq!(got["standings"]["verified"]["files"], 0);
        assert_eq!(got["certain"], false);
    }
}
