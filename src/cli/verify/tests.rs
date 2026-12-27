use super::*;
use crate::core::drive::{Drive, DrivePath};
use crate::core::location::{changes_at, Location, LocationChange, Presence, Seen};
use crate::io::hash::quick_fingerprint;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::AtomicUsize;
use tempfile::TempDir;

const REDO: Options = Options {
    redo: true,
    dry_run: false,
};

type Ask<'a> = &'a (dyn Fn() -> Result<()> + Sync);

/// A project and some drives, each a folder standing in for a mounted volume.
struct Desk {
    dir: TempDir,
    store: Store,
}

fn here() -> Result<()> {
    Ok(())
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        fs::create_dir(&project).unwrap();
        let store = Project::init(&project).unwrap().store().unwrap();
        Self { dir, store }
    }

    fn drive(&self, n: u8) -> MountedDrive {
        MountedDrive {
            drive: Drive {
                id: DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap(),
                label: format!("BF_{n}"),
                filesystem: "apfs".into(),
                capacity: 1_000,
            },
            mount: self.dir.path().join(format!("drive {n}")),
        }
    }

    /// Puts a file on a drive and catalogs it there.
    fn put(&mut self, n: u8, path: &str, contents: &[u8]) -> PathBuf {
        let drive = self.drive(n);
        let absolute = drive.mount.join(path);
        fs::create_dir_all(absolute.parent().unwrap()).unwrap();
        fs::write(&absolute, contents).unwrap();
        let file = quick_fingerprint(&absolute).unwrap().file;
        let path = DrivePath::new(path).unwrap();
        let seen = Seen::File(file.id.clone());
        let arrived = changes_at(&drive.drive.id, &path, &seen, &BTreeSet::new());
        let mut run = self.store.start_run(now().unwrap()).unwrap();
        run.save(|w| {
            w.record_drive(&drive.drive)?;
            w.record_file(&file)?;
            w.record_locations(&arrived)
        })
        .unwrap();
        absolute
    }

    /// Renames a file, and catalogs that.
    fn rename(&mut self, n: u8, from: &str, to: &str) {
        let drive = self.drive(n);
        let contents = fs::read(drive.mount.join(from)).unwrap();
        fs::remove_file(drive.mount.join(from)).unwrap();
        let file = quick_fingerprint(&self.put(n, to, &contents)).unwrap().file;
        let gone = LocationChange {
            location: Location {
                file: file.id,
                drive: drive.drive.id,
                path: DrivePath::new(from).unwrap(),
            },
            presence: Presence::Missing,
        };
        let mut run = self.store.start_run(now().unwrap()).unwrap();
        run.save(|w| w.record_locations(&[gone])).unwrap();
    }

    fn try_verify(&mut self, drives: &[(u8, Ask)], options: Options) -> Result<VerifyResult> {
        let mounted: Vec<MountedDrive> = drives.iter().map(|(n, _)| self.drive(*n)).collect();
        let targets: Vec<Target> = mounted
            .iter()
            .map(|drive| Target {
                drive,
                places: vec![DriveFolder::new("").unwrap()],
            })
            .collect();
        let mut run = self.store.start_run(now()?)?;
        let mut jobs = jobs(run.store(), &targets, options)?;
        for (job, (_, still_here)) in jobs.iter_mut().zip(drives) {
            job.still_here = Box::new(still_here);
        }
        let done = verify(&mut run, &jobs, &mut Progress::new())?;
        Ok(VerifyResult {
            run: run.time(),
            drives: done,
            disagreements: disagreements(run.store().full_hash_conflicts()?),
            labels: labels(run.store())?,
        })
    }

    fn verify(&mut self, n: u8) -> VerifyResult {
        self.try_verify(&[(n, &here)], Options::default()).unwrap()
    }

    /// Path and hash of every current copy that was checked.
    fn checked(&self) -> Vec<(String, String)> {
        let copies = self.store.current_copies().unwrap().into_iter();
        copies
            .filter_map(|c| Some((c.location.path.to_string(), c.checked?.hash.to_string())))
            .collect()
    }

    fn checked_paths(&self) -> Vec<String> {
        self.checked().into_iter().map(|(path, _)| path).collect()
    }
}

/// Large enough to be sampled, so that the middle can change without changing the ID.
fn film(seed: u8) -> Vec<u8> {
    (0..2_000_000_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8 ^ seed)
        .collect()
}

fn damaged(seed: u8) -> Vec<u8> {
    let mut bytes = film(seed);
    bytes[100_000] ^= 1;
    bytes
}

#[test]
fn saves_plain_blake3_and_a_second_run_reads_nothing() {
    let mut desk = Desk::new();
    desk.put(1, "A.WAV", b"abc");
    let first = desk.verify(1);
    assert!(first.all_well());
    let abc = "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85";
    assert_eq!(desk.checked(), [("A.WAV".to_string(), abc.to_string())]);
    assert_eq!(
        (first.drives[0].checked, first.drives[0].bytes_read),
        (1, 3)
    );

    let runs = desk.store.runs().unwrap().len();
    assert_eq!(desk.verify(1).drives[0].checked, 0);
    assert_eq!(desk.store.runs().unwrap().len(), runs);

    let again = desk.try_verify(&[(1, &here)], REDO).unwrap();
    assert_eq!((again.drives[0].checked, again.drives[0].agreed), (1, 1));
}

#[test]
fn a_killed_run_keeps_what_it_finished_and_the_next_goes_on() {
    let mut desk = Desk::new();
    for name in ["C", "A", "B", "D"] {
        desk.put(1, &format!("{name}.MP4"), name.as_bytes());
    }
    let asked = AtomicUsize::new(0);
    let kill = || {
        let n = asked.fetch_add(1, Ordering::SeqCst);
        assert!(n < 2, "killed here, on purpose");
        Ok(())
    };
    let killed = catch_unwind(AssertUnwindSafe(|| {
        desk.try_verify(&[(1, &kill)], Options::default())
    }));
    assert!(killed.is_err());
    assert_eq!(desk.checked_paths(), ["A.MP4", "B.MP4"]);

    assert_eq!(desk.verify(1).drives[0].checked, 2);
    assert_eq!(desk.checked_paths().len(), 4);
}

#[test]
fn a_moved_copy_is_read_again() {
    let mut desk = Desk::new();
    desk.put(1, "A.MP4", b"a");
    desk.verify(1);
    desk.rename(1, "A.MP4", "B.MP4");
    assert!(desk.checked_paths().is_empty());
    let done = &desk.verify(1).drives[0];
    assert_eq!((done.checked, done.agreed), (1, 1));
    assert_eq!(desk.checked_paths(), ["B.MP4"]);
}

#[test]
fn changed_missing_and_unreadable_files_are_reported_and_the_rest_goes_on() {
    let mut desk = Desk::new();
    let same_size = desk.put(1, "A.MP4", &film(1));
    let grown = desk.put(1, "B.MP4", b"b");
    let gone = desk.put(1, "C.MP4", b"c");
    let locked = desk.put(1, "D.MP4", b"d");
    desk.put(1, "E.MP4", b"e");
    fs::write(&same_size, film(2)).unwrap();
    fs::write(&grown, "bigger").unwrap();
    fs::remove_file(&gone).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    let got = desk.verify(1);
    assert!(!got.all_well());
    let errors: Vec<&str> = got.drives[0].failed.iter().map(|f| &*f.error).collect();
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(errors[0].contains("changed since the last scan"));
    assert!(errors[1].contains("changed since the last scan"));
    assert!(errors[2].contains("no longer there"));
    assert!(errors[3].contains("ermission"), "{errors:?}");
    assert_eq!(desk.checked_paths(), ["E.MP4"]);
}

#[test]
fn two_copies_that_differ_are_reported_now_and_later() {
    let mut desk = Desk::new();
    desk.put(1, "A.MP4", &film(1));
    desk.put(2, "copy/A.MP4", &damaged(1));
    desk.put(2, "fine.MP4", b"fine");
    assert!(desk.verify(1).all_well());

    let got = desk.verify(2);
    assert!(!got.all_well());
    assert_eq!((got.drives[0].checked, got.drives[0].disagreed), (2, 1));
    let found = &got.disagreements[0];
    assert!(found.is_from(got.run));
    let lines = disagreement_lines(found, &got.labels).join("\n");
    for part in ["BF_1: A.MP4", "BF_2: copy/A.MP4"] {
        assert!(lines.contains(part), "{lines}");
    }

    let later = desk.verify(1);
    assert_eq!(later.drives[0].checked, 0);
    assert!(!later.all_well());
    assert!(!later.disagreements[0].is_from(later.run));
}

#[test]
fn a_drive_that_vanishes_stops_alone() {
    let mut desk = Desk::new();
    for n in [1, 2] {
        for name in ["A", "B", "C"] {
            desk.put(n, &format!("{name}.MP4"), name.as_bytes());
        }
    }
    let asked = AtomicUsize::new(0);
    let gone_after_one = || {
        let n = asked.fetch_add(1, Ordering::SeqCst);
        ensure!(n < 1, "BF_1 is gone");
        Ok(())
    };
    let both: [(u8, Ask); 2] = [(1, &gone_after_one), (2, &here)];
    let got = desk.try_verify(&both, Options::default()).unwrap();
    assert!(!got.all_well());
    assert_eq!((got.drives[0].checked, got.drives[1].checked), (1, 3));
    assert!(got.drives[0].stopped.as_ref().unwrap().contains("gone"));
    assert!(got.drives[0].failed.is_empty() && got.drives[1].stopped.is_none());

    let next = desk.verify(1);
    assert!(next.all_well());
    assert_eq!(next.drives[0].checked, 2);
}

#[test]
fn drives_are_read_at_the_same_time_and_saved_by_one_run() {
    let mut desk = Desk::new();
    desk.put(1, "A.MP4", b"a");
    desk.put(2, "A.MP4", b"a");
    let reading = AtomicUsize::new(0);
    let wait_for_the_other = || {
        reading.fetch_add(1, Ordering::SeqCst);
        let started = Instant::now();
        while reading.load(Ordering::SeqCst) < 2 {
            ensure!(started.elapsed().as_secs() < 10, "the other never started");
            std::thread::yield_now();
        }
        Ok(())
    };
    let both: [(u8, Ask); 2] = [(1, &wait_for_the_other), (2, &wait_for_the_other)];
    let got = desk.try_verify(&both, Options::default()).unwrap();
    assert!(got.all_well());
    let sum = |of: fn(&DriveDone) -> u64| got.drives.iter().map(of).sum::<u64>();
    assert_eq!((sum(|d| d.checked), sum(|d| d.agreed)), (2, 1));
    assert_eq!(desk.store.runs().unwrap()[0].rows, [("checks".into(), 2)]);
}

#[test]
fn a_failed_save_stops_the_run() {
    let mut desk = Desk::new();
    desk.put(1, "A.MP4", b"a");
    desk.put(1, "B.MP4", b"b");
    let database = desk.dir.path().join("project/secondsticks.db");
    let broken = rusqlite::Connection::open(database).unwrap();
    broken
        .execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON checks
             BEGIN SELECT RAISE(ABORT, 'disk full'); END",
        )
        .unwrap();
    let error = desk.try_verify(&[(1, &here)], Options::default());
    assert!(format!("{:#}", error.err().unwrap()).contains("disk full"));
}

#[test]
fn places_are_drives_or_folders_and_must_be_cataloged() {
    let mut desk = Desk::new();
    desk.put(1, "DAY 1/A.MP4", b"a");
    let known = desk.store.drives().unwrap();
    let mounted = MountedDrives {
        drives: vec![desk.drive(1)],
        unidentified: vec![],
    };
    let named = |name: &str| targets(&mounted, &known, &[PathBuf::from(name)]);
    assert_eq!(named("BF_1").unwrap()[0].places[0].as_str(), "");
    assert_eq!(targets(&mounted, &known, &[]).unwrap().len(), 1);
    let error = |result: Result<Vec<Target>>| result.err().unwrap().to_string();
    assert!(error(named("BF_9")).contains("neither a drive"));
    let unplugged = MountedDrives::default();
    assert!(error(targets(&unplugged, &known, &[])).contains("plugged in"));
    assert!(error(targets(&unplugged, &known, &["BF_1".into()])).contains("not plugged in"));

    let drive = desk.drive(1);
    let files = |place: &str| {
        let places = vec![DriveFolder::new(place).unwrap()];
        let target = Target {
            drive: &drive,
            places,
        };
        jobs(&desk.store, &[target], Options::default()).map(|jobs| jobs[0].work.to_read.len())
    };
    assert_eq!(files("DAY 1").unwrap(), 1);
    assert!(files("DAY 2").unwrap_err().to_string().contains("scan it"));
}
