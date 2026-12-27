use super::*;
use crate::core::location::Seen;
use serde_json::json;
use tempfile::TempDir;

struct Film {
    dir: TempDir,
    store: Store,
    clock: i64,
}

fn drive(n: u8, label: &str) -> Drive {
    Drive {
        id: DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap(),
        label: label.into(),
        filesystem: "apfs".into(),
        capacity: 2_000_364_306_432,
    }
}

fn id(text: &str) -> FileId {
    FileId::new(text).unwrap()
}

fn time(ms: i64) -> RunTime {
    RunTime::from_millis(ms).unwrap()
}

fn annotation(file: &str, kind: Kind, value: Value) -> Annotation {
    Annotation {
        file: id(file),
        kind,
        source: "test".into(),
        span: None,
        value,
    }
}

impl Film {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.db");
        Store::create(&path).unwrap();
        let store = Store::open(&path).unwrap();
        Self {
            dir,
            store,
            clock: 1_000,
        }
    }

    fn save<T>(&mut self, write: impl FnOnce(&Writer) -> Result<T>) -> (RunTime, T) {
        self.clock += 1_000;
        let mut run = self.store.start_run(time(self.clock)).unwrap();
        let out = run.save(write).unwrap();
        (run.time(), out)
    }

    /// What `scan` will do with a finished walk; `found` is (path, file ID).
    fn scan(&mut self, drive: &Drive, folder: &str, found: &[(&str, &str)]) -> RunTime {
        let seen = found
            .iter()
            .map(|(p, f)| (DrivePath::new(p).unwrap(), Seen::File(id(f))))
            .collect();
        let folder = DriveFolder::new(folder).unwrap();
        let walk = Walk::new(drive.id.clone(), folder, seen).unwrap();
        let run = self.save(|w| {
            w.record_drive(drive)?;
            for (_, f) in found {
                w.record_file(&FileRecord {
                    id: id(f),
                    size: 10,
                })?;
            }
            w.finish_scan(&walk, time(0))
        });
        run.0
    }

    fn undo(&mut self, run: RunTime) -> Result<(RunSummary, PathBuf)> {
        self.clock += 1_000;
        let backups = self.dir.path().join("backups");
        self.store.undo(run, time(self.clock), &backups)
    }

    /// (drive number, path, file ID)
    fn current(&self) -> Vec<(u8, String, String)> {
        let locations = self.store.current_locations().unwrap();
        locations
            .into_iter()
            .map(|l| {
                let number = l.drive.as_str()[34..].parse().unwrap();
                (number, l.path.to_string(), l.file.to_string())
            })
            .collect()
    }

    fn dump(&self) -> Vec<String> {
        dump(&self.store.conn)
    }

    /// Everything but `scans`, which gains a row for every completed scan.
    fn dump_but_scans(&self) -> Vec<String> {
        let mut rows = self.dump();
        rows.retain(|r| !r.starts_with("scans "));
        rows
    }

    fn known_drives(&self) -> Vec<Drive> {
        let drives = self.store.drives().unwrap();
        drives.into_iter().map(|d| d.drive).collect()
    }

    fn check(&mut self, drive: u8, path: &str, file: &str, hash: char) -> RunTime {
        let copy = at(drive, path, file);
        self.save(|w| w.record_check(&copy, &full(hash), CheckMethod::Verify))
            .0
    }
}

fn at(n: u8, path: &str, file: &str) -> Location {
    Location {
        file: id(file),
        drive: drive(n, "").id,
        path: DrivePath::new(path).unwrap(),
    }
}

fn full(digit: char) -> FullHash {
    FullHash::new(&digit.to_string().repeat(64)).unwrap()
}

fn here(drive: u8, path: &str, file: &str) -> (u8, String, String) {
    (drive, path.into(), file.into())
}

/// Every row of every table, as text.
fn dump(conn: &Connection) -> Vec<String> {
    let mut out = Vec::new();
    for (table, _) in TABLES {
        let mut query = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
            .unwrap();
        let columns = query.column_count();
        let mut rows = query.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let values: Vec<_> = (0..columns).map(|i| row.get_ref(i).unwrap()).collect();
            out.push(format!("{table} {values:?}"));
        }
    }
    out
}

#[test]
fn location_history_matches_the_plan() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    film.scan(&d, "", &[("SHOOT_01/A.MP4", "a")]);
    film.scan(&d, "", &[("SHOOT_01/A.MP4", "a"), ("SHOOT_02/A.MP4", "a")]);
    film.scan(&d, "", &[("SHOOT_02/A.MP4", "a")]);
    film.scan(&d, "", &[("SHOOT_02/B.MP4", "a")]);

    let mut query = film
        .store
        .conn
        .prepare("SELECT path, missing FROM locations ORDER BY id")
        .unwrap();
    let log: Vec<(String, bool)> = query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let expected = [
        ("SHOOT_01/A.MP4", false),
        ("SHOOT_02/A.MP4", false),
        ("SHOOT_01/A.MP4", true),
        ("SHOOT_02/A.MP4", true),
        ("SHOOT_02/B.MP4", false),
    ];
    assert_eq!(log, expected.map(|(p, m)| (p.to_string(), m)));
    assert_eq!(film.current(), [here(1, "SHOOT_02/B.MP4", "a")]);
}

#[test]
fn a_file_that_comes_back_is_here_again() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    film.scan(&d, "", &[("A", "a")]);
    film.scan(&d, "", &[]);
    assert!(film.current().is_empty());
    film.scan(&d, "", &[("A", "a")]);
    assert_eq!(film.current(), [here(1, "A", "a")]);
}

#[test]
fn the_same_path_on_two_drives_is_two_copies() {
    let mut film = Film::new();
    let (main, backup) = (drive(1, "BF_1"), drive(2, "Backup"));
    film.scan(&main, "", &[("D/A", "a")]);
    film.scan(&backup, "", &[("D/A", "a")]);
    assert_eq!(film.current(), [here(1, "D/A", "a"), here(2, "D/A", "a")]);

    film.scan(&main, "", &[]);
    assert_eq!(film.current(), [here(2, "D/A", "a")]);
    let on_backup = film.store.current_locations_on(&backup.id).unwrap();
    assert_eq!(on_backup.len(), 1);
}

#[test]
fn scanning_one_drive_never_loses_files_on_an_unplugged_one() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("D/A", "a"), ("D/B", "b")]);
    film.scan(&drive(2, "BF_2"), "", &[("D/C", "c")]);
    film.scan(&drive(2, "BF_2"), "", &[]);
    assert_eq!(film.current(), [here(1, "D/A", "a"), here(1, "D/B", "b")]);
}

#[test]
fn a_renamed_drive_keeps_its_files_and_its_old_name_in_the_log() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("A", "a")]);
    let before = film.dump();
    let renamed = drive(1, "Bad Feminist 1");
    let run = film.scan(&renamed, "", &[("A", "a")]);

    assert_eq!(film.known_drives(), [renamed]);
    assert_eq!(film.current(), [here(1, "A", "a")]);
    // its new details, and the scan
    assert_eq!(film.dump().len(), before.len() + 2);
    film.undo(run).unwrap();
    assert_eq!(film.dump(), before);
    assert_eq!(film.known_drives(), [drive(1, "BF_1")]);
}

#[test]
fn two_drives_with_one_label_stay_apart() {
    let mut film = Film::new();
    let (one, two) = (drive(1, "BF_1"), drive(2, "BF_1"));
    film.scan(&one, "", &[("A", "a")]);
    film.scan(&two, "", &[("A", "b")]);
    assert_eq!(film.known_drives(), [one, two]);
    assert_eq!(film.current(), [here(1, "A", "a"), here(2, "A", "b")]);
}

#[test]
fn an_identical_second_scan_adds_only_its_own_row() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    let found = [("D/A", "a"), ("D/B", "b"), ("E/A", "a")];
    film.scan(&d, "", &found);
    let before = film.dump_but_scans();
    film.scan(&d, "", &found);
    film.scan(&d, "D", &found[..2]);
    assert_eq!(film.dump_but_scans(), before);
    let scans = film.store.scans().unwrap();
    assert_eq!(scans.len(), 3);
    assert!(scans.iter().all(|s| s.completed));
    assert_eq!(film.store.runs().unwrap()[0].rows, [("scans".into(), 1)]);
}

#[test]
fn awkward_paths_round_trip_byte_for_byte() {
    let mut film = Film::new();
    let d = drive(1, "Bad Feminist 1 ");
    let mut paths = vec![
        " lead/A.MP4",
        "AUDIO 10:4/A.WAV",
        "DAY 1 /A.MP4",
        "DAY 1/A.MP4",
        "caf\u{e9}/A.MP4",
        "cafe\u{301}/A.MP4",
        "it's \"x\" %_\\/A\n.MP4",
    ];
    let found: Vec<_> = paths.iter().map(|p| (*p, "a")).collect();
    film.scan(&d, "", &found);
    let before = film.dump_but_scans();
    film.scan(&d, "", &found);
    assert_eq!(film.dump_but_scans(), before);

    let got: Vec<String> = film.current().into_iter().map(|(_, p, _)| p).collect();
    paths.sort();
    assert_eq!(got, paths);
    assert_eq!(film.known_drives()[0].label, "Bad Feminist 1 ");
}

#[test]
fn undo_restores_every_table_exactly_and_keeps_a_copy() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("A", "a")]);
    let before = film.dump();
    let (run, _) = film.save(|w| {
        w.record_drive(&drive(1, "Renamed"))?;
        w.record_drive(&drive(2, "New"))?;
        w.record_file(&FileRecord {
            id: id("p"),
            size: 1,
        })?;
        w.record_locations(&[LocationChange {
            location: Location {
                file: id("p"),
                drive: drive(2, "").id,
                path: DrivePath::new("P")?,
            },
            presence: Presence::Here,
        }])?;
        w.record_check(&at(2, "P", "p"), &full('1'), CheckMethod::CopyReadback)?;
        w.set_drive_role(&drive(1, "").id, DriveRole::Backup)?;
        w.record_stopped_scan(&drive(1, "").id, &DriveFolder::new("D")?, time(0))?;
        w.annotate(&annotation("p", Kind::ProxyOf, json!({"original": "a"})))?;
        w.record_day_device(&DayDevice {
            day: "21".into(),
            device: "ZOOM F3".into(),
            offset_s: Some(14933.0),
            source: "start-time vote".into(),
            value: json!({"agreed": 31}),
        })
    });
    let after = film.dump();
    assert_eq!(film.store.day_devices().unwrap().len(), 1);

    let (summary, copy) = film.undo(run).unwrap();
    assert_eq!(film.dump(), before);
    assert_eq!(summary.total() as usize, after.len() - before.len());
    assert_eq!(dump(&Store::open(&copy).unwrap().conn), after);
    assert!(film.undo(run).is_err(), "it is already gone");
}

#[test]
fn undo_is_refused_while_later_runs_depend_on_it() {
    let mut film = Film::new();
    let first = film.scan(&drive(1, "BF_1"), "", &[("A", "a")]);
    let (found, row) =
        film.save(|w| w.annotate(&annotation("a", Kind::SlateFound, json!({"words": "x"}))));
    let (read, _) =
        film.save(|w| w.annotate(&annotation("a", Kind::SlateRead, json!({"finds": [row]}))));
    let renamed = film.scan(&drive(1, "New name"), "", &[("A", "a")]);
    let before = film.dump();

    let error = film.undo(first).unwrap_err().to_string();
    let listed: Vec<String> = error.lines().skip(1).map(|l| l.trim().into()).collect();
    assert_eq!(listed, [renamed, read, found].map(|r| r.to_string()));
    let error = film.undo(found).unwrap_err().to_string();
    assert!(error.contains(&read.to_string()), "{error}");
    assert_eq!(film.dump(), before);
    assert!(!film.dir.path().join("backups").exists());

    for run in [renamed, read, found, first] {
        film.undo(run).unwrap();
    }
    assert!(film.dump().is_empty());
}

#[test]
fn undo_is_refused_when_a_later_proxy_names_the_file() {
    let mut film = Film::new();
    let first = film.scan(&drive(1, "BF_1"), "", &[("A", "a")]);
    film.scan(&drive(2, "BF_2"), "", &[("P", "p")]);
    let (linked, _) =
        film.save(|w| w.annotate(&annotation("p", Kind::ProxyOf, json!({"original": "a"}))));
    let error = film.undo(first).unwrap_err().to_string();
    assert!(error.contains(&linked.to_string()), "{error}");
}

#[test]
fn undo_is_refused_when_a_later_run_followed_the_same_file() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    film.scan(&d, "", &[("A", "a")]);
    let to_b = film.scan(&d, "", &[("B", "a")]);
    let to_c = film.scan(&d, "", &[("C", "a")]);
    let error = film.undo(to_b).unwrap_err().to_string();
    assert!(error.contains(&to_c.to_string()), "{error}");

    film.undo(to_c).unwrap();
    assert_eq!(film.current(), [here(1, "B", "a")]);
    film.undo(to_b).unwrap();
    assert_eq!(film.current(), [here(1, "A", "a")]);
}

#[test]
fn undo_is_refused_when_a_later_check_or_scan_relied_on_it() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    film.scan(&d, "", &[("DAY 2/A", "a")]);
    let copied = film.scan(&d, "", &[("DAY 2/A", "a"), ("DAY 2/B", "a")]);
    let elsewhere = film.scan(&d, "DAY 21", &[]);
    let checked = film.check(1, "DAY 2/B", "a", '1');
    let rescan = film.scan(&d, "DAY 2", &[("DAY 2/A", "a"), ("DAY 2/B", "a")]);

    let error = film.undo(copied).unwrap_err().to_string();
    let listed: Vec<String> = error.lines().skip(1).map(|l| l.trim().into()).collect();
    assert_eq!(listed, [rescan, checked].map(|r| r.to_string()));
    for run in [rescan, checked, copied] {
        film.undo(run).unwrap();
    }
    assert_eq!(film.current(), [here(1, "DAY 2/A", "a")]);
    film.undo(elsewhere).unwrap();
}

#[test]
fn only_a_finished_and_readable_walk_counts_as_a_full_scan() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    let whole = DriveFolder::new("").unwrap();
    film.save(|w| {
        w.record_drive(&d)?;
        w.record_file(&FileRecord {
            id: id("a"),
            size: 10,
        })?;
        w.record_locations(&[LocationChange {
            location: at(1, "A", "a"),
            presence: Presence::Here,
        }])
    });
    let after_a_kill = film.store.scans().unwrap();
    assert!(after_a_kill.is_empty());

    film.save(|w| w.record_stopped_scan(&d.id, &whole, time(0)));
    let unreadable = [(DrivePath::new("A").unwrap(), Seen::Unreadable)].into();
    let walk = Walk::new(d.id.clone(), whole, unreadable).unwrap();
    film.save(|w| w.finish_scan(&walk, time(0)));
    film.scan(&d, "D", &[]);
    assert_eq!(film.store.drives().unwrap()[0].last_full_scan, None);
    assert_eq!(film.current(), [here(1, "A", "a")]);

    let full = film.scan(&d, "", &[("A", "a")]);
    film.scan(&d, "D", &[]);
    assert_eq!(film.store.drives().unwrap()[0].last_full_scan, Some(full));
    let scans = film.store.scans().unwrap();
    let completed: Vec<bool> = scans.iter().map(|s| s.completed).collect();
    assert_eq!(completed, [false, false, true, true, true]);
}

#[test]
fn a_scan_keeps_its_folder_and_times() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    let folder = DriveFolder::new("DAY 1 ").unwrap();
    let walk = Walk::new(d.id.clone(), folder.clone(), Default::default()).unwrap();
    let (started, _) = film.save(|w| {
        w.record_drive(&d)?;
        w.finish_scan(&walk, time(9_999))
    });
    let expected = Scan {
        types: TYPES_VERSION,
        drive: d.id,
        folder,
        started,
        finished: time(9_999),
        completed: true,
    };
    assert_eq!(film.store.scans().unwrap(), [expected]);
}

#[test]
fn the_newest_role_counts_and_repeats_add_nothing() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("A", "a")]);
    let role = |film: &Film| film.store.drives().unwrap()[0].role;
    let set = |film: &mut Film, role| film.save(|w| w.set_drive_role(&drive(1, "").id, role));
    assert_eq!(role(&film), None);

    assert!(set(&mut film, DriveRole::Main).1);
    let before = film.dump();
    assert!(!set(&mut film, DriveRole::Main).1);
    assert_eq!(film.dump(), before);

    let (retired, _) = set(&mut film, DriveRole::Retired);
    assert_eq!(role(&film), Some(DriveRole::Retired));
    let copies = film.store.current_copies().unwrap();
    assert_eq!(copies[0].role, Some(DriveRole::Retired));
    film.undo(retired).unwrap();
    assert_eq!(role(&film), Some(DriveRole::Main));
}

#[test]
fn copies_with_different_full_hashes_are_kept_and_found() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("A", "a"), ("B", "b")]);
    film.scan(&drive(2, "Backup"), "", &[("A", "a"), ("B", "b")]);
    for (n, path, file, hash) in [(1, "B", "b", '7'), (2, "B", "b", '7'), (1, "A", "a", '1')] {
        film.check(n, path, file, hash);
    }
    assert!(film.store.full_hash_conflicts().unwrap().is_empty());

    let when = film.check(2, "A", "a", '2');
    let conflicts = film.store.full_hash_conflicts().unwrap();
    let hashes: Vec<_> = conflicts.iter().map(|c| c.checked.hash.clone()).collect();
    assert_eq!(hashes, [full('1'), full('2')]);
    assert_eq!(conflicts, film.store.checks(&id("a")).unwrap());

    let copies = film.store.current_copies().unwrap();
    assert_eq!(copies.len(), 4);
    let expected = CurrentCopy {
        location: at(2, "A", "a"),
        size: 10,
        label: "Backup".into(),
        role: None,
        checked: Some(Checked {
            hash: full('2'),
            method: CheckMethod::Verify,
            at: when,
        }),
    };
    assert_eq!(copies[2], expected);
}

#[test]
fn a_check_says_nothing_about_a_later_copy_in_the_same_place() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    film.scan(&d, "", &[("A", "a")]);
    film.check(1, "A", "a", '1');
    film.scan(&d, "", &[]);
    film.scan(&d, "", &[("A", "a")]);
    assert_eq!(film.store.current_copies().unwrap()[0].checked, None);
    assert_eq!(film.store.checks(&id("a")).unwrap().len(), 1);
}

#[test]
fn only_a_recorded_copy_can_be_checked() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("A", "a")]);
    let mut run = film.store.start_run(time(90_000)).unwrap();
    let absent = at(1, "B", "a");
    let result = run.save(|w| w.record_check(&absent, &full('1'), CheckMethod::Verify));
    assert!(result.is_err());
    drop(run);
    film.scan(&drive(1, "BF_1"), "", &[]);
    let mut run = film.store.start_run(time(91_000)).unwrap();
    let gone = at(1, "A", "a");
    let result = run.save(|w| w.record_check(&gone, &full('1'), CheckMethod::Verify));
    assert!(result.is_err(), "the newest row says it is missing");
}

fn rename(film: &mut Film, steps: &[(&str, &str)]) -> RunTime {
    let steps = steps.to_vec();
    let to = |path| DrivePath::new(path).unwrap();
    let renamed = film.save(|w| {
        steps
            .iter()
            .try_for_each(|(from, new)| w.record_rename(&at(1, from, "a"), &to(new)))
    });
    renamed.0
}

#[test]
fn a_proven_hash_follows_a_rename_and_still_says_where_it_was_read() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    film.scan(&d, "", &[("A", "a")]);
    let when = film.check(1, "A", "a", '1');
    rename(&mut film, &[("A", "parked"), ("parked", "B")]);
    rename(&mut film, &[("B", "C")]);
    film.scan(&d, "", &[("C", "a")]);

    let copies = film.store.current_copies().unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].location, at(1, "C", "a"));
    let checked = copies[0].checked.clone().unwrap();
    assert_eq!((checked.hash, checked.at), (full('1'), when));
    let checks = film.store.checks(&id("a")).unwrap();
    assert_eq!(checks[0].location, at(1, "A", "a"));

    film.scan(&d, "", &[("C", "a"), ("A", "a")]);
    let copies = film.store.current_copies().unwrap();
    assert_eq!(copies[0].checked, None, "a new copy at the old place");
    assert!(copies[1].checked.is_some());
}

#[test]
fn a_rename_a_scan_found_proves_nothing() {
    let mut film = Film::new();
    let d = drive(1, "BF_1");
    film.scan(&d, "", &[("A", "a")]);
    film.check(1, "A", "a", '1');
    film.scan(&d, "", &[("B", "a")]);
    assert_eq!(film.store.current_copies().unwrap()[0].checked, None);
}

#[test]
#[ignore = "a timing check, run by hand"]
fn large_film_is_quick() {
    let mut film = Film::new();
    let names: Vec<_> = (0..20_000)
        .map(|n| {
            (
                format!("DAY {}/CLIP/A{n:05}.MP4", n % 40),
                format!("f{n:05}"),
            )
        })
        .collect();
    let found: Vec<_> = names
        .iter()
        .map(|(p, f)| (p.as_str(), f.as_str()))
        .collect();
    for step in 0..2 {
        for n in 1..=5 {
            let start = std::time::Instant::now();
            film.scan(&drive(n, "BF"), "", &found);
            println!("pass {step}, drive {n}: {:?}", start.elapsed());
        }
    }
    let start = std::time::Instant::now();
    let last = film.store.runs().unwrap()[0].run;
    film.undo(last).unwrap();
    println!("undo: {:?}", start.elapsed());
    let start = std::time::Instant::now();
    let copies = film.store.current_copies().unwrap().len();
    println!("{copies} copies: {:?}", start.elapsed());
}

#[test]
fn a_failed_save_leaves_nothing() {
    let mut film = Film::new();
    let mut run = film.store.start_run(time(5_000)).unwrap();
    let result = run.save(|w| {
        w.record_drive(&drive(1, "BF_1"))?;
        w.annotate(&annotation("unknown", Kind::Probe, json!({})))
    });
    assert!(result.is_err());
    drop(run);
    assert!(film.dump().is_empty());
}

#[test]
fn a_proxy_must_name_a_known_original() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("P", "p")]);
    let mut run = film.store.start_run(time(90_000)).unwrap();
    for value in [json!({"original": "nope"}), json!({})] {
        let result = run.save(|w| w.annotate(&annotation("p", Kind::ProxyOf, value)));
        assert!(result.is_err());
    }
}

#[test]
fn one_id_cannot_have_two_sizes() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("A", "a")]);
    let mut run = film.store.start_run(time(90_000)).unwrap();
    let other = FileRecord {
        id: id("a"),
        size: 11,
    };
    assert!(run.save(|w| w.record_file(&other)).is_err());
    drop(run);
    assert_eq!(film.store.file(&id("a")).unwrap().unwrap().size, 10);
}

#[test]
fn annotations_read_back_as_written() {
    let mut film = Film::new();
    film.scan(&drive(1, "BF_1"), "", &[("A", "a")]);
    let whole = annotation("a", Kind::SlateFound, json!({"none": true}));
    let part = Annotation {
        span: Some(Span {
            start_s: 6.2,
            end_s: 8.9,
        }),
        value: json!({"words": "¿Dónde?"}),
        ..whole.clone()
    };
    film.save(|w| w.annotate(&whole));
    let (run, row) = film.save(|w| w.annotate(&part));
    let got = film.store.annotations(&id("a"), Kind::SlateFound).unwrap();
    assert_eq!(got[0].annotation, whole);
    assert_eq!(
        got[1],
        SavedAnnotation {
            row,
            run,
            annotation: part
        }
    );
    for kind in Kind::ALL {
        assert_eq!(Kind::parse(kind.as_str()).unwrap(), kind);
    }
    assert!(Kind::parse("prob").is_err());
}

#[test]
fn only_one_command_writes_at_a_time_while_others_read() {
    let mut film = Film::new();
    let mut other = Store::open(&film.dir.path().join("film.db")).unwrap();
    let mut run = film.store.start_run(time(5_000)).unwrap();
    run.save(|w| w.record_drive(&drive(1, "BF_1"))).unwrap();

    assert_eq!(other.drives().unwrap().len(), 1);
    let error = other.start_run(time(6_000)).err().unwrap().to_string();
    assert!(error.contains("another secondsticks command"), "{error}");
    drop(run);
    other.start_run(time(6_000)).unwrap();
}

#[test]
fn runs_never_share_a_time() {
    let mut film = Film::new();
    for (now, expected) in [(5_000, 5_000), (5_000, 5_001), (100, 5_002)] {
        let mut run = film.store.start_run(time(now)).unwrap();
        run.save(|w| w.record_drive(&drive(1, &expected.to_string())))
            .unwrap();
        assert_eq!(run.time(), time(expected));
    }
}

const D: &str = "00000000-0000-0000-0000-000000000001";

/// A database as version 1 made it, with what `rows` adds.
fn version_1(folder: &Path, rows: &str) -> PathBuf {
    let path = folder.join("film.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(include_str!("version_1.sql")).unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO files VALUES ('a', 10, '2026-01-01T00:00:00.000Z');
         INSERT INTO drives VALUES ('{D}', '2026-01-01T00:00:00.000Z');
         INSERT INTO drive_details VALUES (1, '{D}', 'BF_1', 'apfs', 9, '2026-01-01T00:00:00.000Z');
         INSERT INTO drive_roles VALUES (1, '{D}', 'main', '2026-01-01T00:00:00.000Z');
         INSERT INTO scans VALUES (1, '{D}', '', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:01.000Z', 1);
         INSERT INTO locations VALUES (1, 'a', '{D}', 'A', 0, '2026-01-01T00:00:00.000Z');
         INSERT INTO locations VALUES (2, 'a', '{D}', 'B', 0, '2026-01-01T00:00:00.000Z');
         INSERT INTO locations VALUES (3, 'a', '{D}', 'B', 1, '2026-01-02T00:00:00.000Z');
         {rows}"
    ))
    .unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    path
}

fn a_check(path: &str, day: u8) -> String {
    let hash = "1".repeat(64);
    format!(
        "INSERT INTO checks (file_id, drive_id, path, full_hash, method, checked_at)
         VALUES ('a', '{D}', '{path}', '{hash}', 'verify', '2026-01-0{day}T12:00:00.000Z');"
    )
}

/// The columns, keys and indexes of every table, and every view. The text of a table differs, because
/// SQLite keeps it as it was typed.
fn shape(conn: &Connection) -> Vec<String> {
    let list = |sql: &str| -> Vec<String> {
        let mut query = conn.prepare(sql).unwrap();
        let columns = query.column_count();
        let rows = query.query_map([], |r| {
            let values: Vec<_> = (0..columns).map(|i| r.get_ref(i).unwrap()).collect();
            Ok(format!("{values:?}"))
        });
        rows.unwrap().map(|r| r.unwrap()).collect()
    };
    let mut out = list("SELECT name, sql FROM sqlite_master WHERE type = 'view' ORDER BY name");
    out.extend(list(
        "SELECT type, name, tbl_name FROM sqlite_master ORDER BY type, name",
    ));
    for (table, _) in TABLES {
        out.extend(list(&format!("PRAGMA table_info({table})")));
        out.extend(list(&format!("PRAGMA foreign_key_list({table})")));
    }
    out
}

fn backups(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder.join("backups")) else {
        return Vec::new();
    };
    entries.map(|e| e.unwrap().path()).collect()
}

#[test]
fn version_1_is_updated_with_everything_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let checks = a_check("A", 1) + &a_check("B", 1);
    let path = version_1(dir.path(), &checks);
    let before = dump(&Connection::open(&path).unwrap());

    let store = Store::open(&path).unwrap();
    let new = Film::new();
    assert_eq!(shape(&store.conn), shape(&new.store.conn));
    let copies = store.current_copies().unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].checked.as_ref().unwrap().hash, full('1'));
    let checked = store.checks(&id("a")).unwrap();
    let places: Vec<_> = checked.iter().map(|c| c.location.clone()).collect();
    assert_eq!(places, [at(1, "A", "a"), at(1, "B", "a")]);
    assert_eq!(dump(&store.conn).len(), before.len());
    drop(store);

    let copies = backups(dir.path());
    assert_eq!(copies.len(), 1);
    assert_eq!(dump(&Connection::open(&copies[0]).unwrap()), before);
    Store::open(&path).unwrap();
    assert_eq!(backups(dir.path()).len(), 1, "it is updated once");
}

#[test]
fn version_1_is_left_alone_if_a_check_belongs_to_no_copy() {
    for (path, day) in [("nowhere", 1), ("B", 2)] {
        let dir = tempfile::tempdir().unwrap();
        let database = version_1(dir.path(), &(a_check("A", 1) + &a_check(path, day)));
        let all = |path: &Path| {
            let conn = Connection::open(path).unwrap();
            (dump(&conn), shape(&conn))
        };
        let before = all(&database);
        let error = format!("{:#}", Store::open(&database).err().unwrap());
        assert!(error.contains("nothing was changed"), "{error}");
        assert_eq!(all(&database), before);
    }
}

#[test]
fn version_1_is_not_updated_while_another_command_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = version_1(dir.path(), "");
    let lock = File::open(dir.path()).unwrap();
    // SAFETY: the descriptor belongs to `lock`, which is open for the whole call.
    assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) }, 0);
    let error = format!("{:#}", Store::open(&path).err().unwrap());
    assert!(error.contains("another secondsticks command"), "{error}");
    assert!(backups(dir.path()).is_empty());
}

#[test]
fn only_our_own_version_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.db");
    assert!(Store::open(&path).is_err());
    assert!(!path.exists(), "opening must not create");

    std::fs::write(&path, "").unwrap();
    assert!(Store::create(&path).is_err());
    let open_error = || Store::open(&path).err().unwrap().to_string();
    assert!(open_error().contains("not a secondsticks database"));
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    assert!(open_error().contains("version 99"));
}
