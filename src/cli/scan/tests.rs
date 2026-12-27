use super::*;
use crate::core::drive::{coverage, DriveId};
use std::cell::Cell;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use tempfile::TempDir;

/// A project and some drives, each a folder standing in for a mounted volume.
struct Desk {
    dir: TempDir,
    store: Store,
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
        let mount = self.dir.path().join(format!("drive {n}"));
        fs::create_dir_all(&mount).unwrap();
        MountedDrive {
            drive: Drive {
                id: DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap(),
                label: format!("BF_{n}"),
                filesystem: "apfs".into(),
                capacity: 1_000,
            },
            mount,
        }
    }

    fn put(&self, n: u8, path: &str, contents: &str) -> PathBuf {
        let path = self.drive(n).mount.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        path
    }

    fn scan_with(
        &mut self,
        n: u8,
        folder: &str,
        options: Options,
        still_here: &dyn Fn() -> Result<()>,
    ) -> Result<Done> {
        let drive = self.drive(n);
        let target = Target {
            drive: &drive,
            folder: DriveFolder::new(folder).unwrap(),
        };
        scan(
            &mut self.store,
            &target,
            options,
            still_here,
            &mut Progress::new(),
        )
    }

    fn scan(&mut self, n: u8, folder: &str) -> Done {
        self.scan_with(n, folder, Options::default(), &|| Ok(()))
            .unwrap()
    }

    /// (drive label, path) of every current copy.
    fn places(&self) -> Vec<(String, String)> {
        let copies = self.store.current_copies().unwrap();
        copies
            .into_iter()
            .map(|c| (c.label, c.location.path.to_string()))
            .collect()
    }

    fn rows(&self) -> u64 {
        self.store.runs().unwrap().iter().map(|r| r.total()).sum()
    }

    fn complete(&self, n: u8) -> bool {
        coverage(&self.drive(n).drive.id, &self.store.scans().unwrap()).is_complete()
    }
}

fn on(n: u8, path: &str) -> (String, String) {
    (format!("BF_{n}"), path.into())
}

#[test]
fn a_second_scan_reads_nothing_and_adds_only_its_scan_row() {
    let mut desk = Desk::new();
    desk.put(1, "DAY 1/A.MP4", "a");
    desk.put(1, "DAY 1/A.WAV", "b");
    desk.put(1, "DAY 1/A.prproj", "n");
    desk.put(1, "DAY 1/A.XML", "x");
    let first = desk.scan(1, "");
    assert_eq!((first.read, first.tally.new, first.completed), (3, 3, true));
    assert_eq!(first.inventory.other, [("prproj".to_string(), 1)].into());

    let before = desk.rows();
    let second = desk.scan(1, "");
    assert_eq!((second.read, second.skipped), (0, 3));
    assert_eq!(second.tally, Tally::default());
    assert_eq!(desk.rows(), before + 1);
    assert_eq!(desk.store.scans().unwrap().len(), 2);
}

#[test]
fn rename_move_copy_delete_and_return_are_told_apart() {
    let mut desk = Desk::new();
    let a = desk.put(1, "D/A.MP4", "a");
    let b = desk.put(1, "D/B.MP4", "b");
    let c = desk.put(1, "D/C.MP4", "c");
    desk.scan(1, "");
    fs::rename(&a, a.with_file_name("A2.MP4")).unwrap();
    desk.put(1, "E/B copy.MP4", "b");
    fs::remove_file(&c).unwrap();
    let got = desk.scan(1, "").tally;
    let expected = Tally {
        moved: 1,
        copied: 1,
        missing: 1,
        nowhere: 1,
        ..Tally::default()
    };
    assert_eq!(got, expected);
    let places = ["D/A2.MP4", "D/B.MP4", "E/B copy.MP4"].map(|p| on(1, p));
    assert_eq!(desk.places(), places);

    fs::write(&c, "c").unwrap();
    fs::rename(&b, desk.drive(1).mount.join("E/B.MP4")).unwrap();
    let got = desk.scan(1, "").tally;
    assert_eq!((got.returned, got.moved, got.new), (1, 1, 0));
}

#[test]
fn a_copy_on_another_drive_joins_the_same_file() {
    let mut desk = Desk::new();
    desk.put(1, "A.MP4", "a");
    desk.put(2, "backup/A renamed.MP4", "a");
    desk.scan(1, "");
    assert_eq!(desk.scan(2, "").tally.copied, 1);
    assert_eq!(desk.store.files().unwrap().len(), 1);

    fs::remove_file(desk.drive(1).mount.join("A.MP4")).unwrap();
    let got = desk.scan(1, "").tally;
    assert_eq!((got.missing, got.nowhere), (1, 0));
    assert_eq!(desk.places(), [on(2, "backup/A renamed.MP4")]);
}

#[test]
fn scanning_a_folder_leaves_the_rest_alone() {
    let mut desk = Desk::new();
    let a = desk.put(1, "DAY 2/A.MP4", "a");
    let b = desk.put(1, "DAY 21/B.MP4", "b");
    desk.scan(1, "");
    fs::remove_file(a).unwrap();
    fs::remove_file(b).unwrap();
    assert_eq!(desk.scan(1, "DAY 2").tally.missing, 1);
    assert_eq!(desk.places(), [on(1, "DAY 21/B.MP4")]);
}

#[test]
fn a_drive_pulled_out_stops_the_scan_and_the_next_one_goes_on() {
    let mut desk = Desk::new();
    for name in ["A", "B", "C", "D"] {
        desk.put(1, &format!("{name}.MP4"), name);
    }
    let asked = Cell::new(0);
    let gone_after_two_files = || {
        asked.set(asked.get() + 1);
        ensure!(asked.get() <= 3, "BF_1 is gone");
        Ok(())
    };
    let stopped = desk.scan_with(1, "", Options::default(), &gone_after_two_files);
    assert!(stopped.err().unwrap().to_string().contains("gone"));
    assert_eq!(desk.places(), [on(1, "A.MP4"), on(1, "B.MP4")]);
    assert!(!desk.store.scans().unwrap()[0].completed);

    let next = desk.scan(1, "");
    assert_eq!((next.read, next.skipped, next.completed), (2, 2, true));
    assert!(desk.complete(1));
}

#[test]
fn a_killed_scan_keeps_its_files_and_never_counts() {
    let mut desk = Desk::new();
    desk.put(1, "gone.MP4", "gone");
    desk.scan(1, "");
    fs::remove_file(desk.drive(1).mount.join("gone.MP4")).unwrap();
    desk.put(1, "A.MP4", "a");
    desk.put(1, "B.MP4", "b");

    let asked = Cell::new(0);
    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        desk.scan_with(1, "", Options::default(), &|| {
            asked.set(asked.get() + 1);
            assert!(asked.get() <= 2, "killed here, on purpose");
            Ok(())
        })
    }));
    assert!(killed.is_err());
    assert_eq!(desk.store.scans().unwrap().len(), 1);
    assert_eq!(desk.places(), [on(1, "A.MP4"), on(1, "gone.MP4")]);

    let next = desk.scan(1, "");
    assert_eq!((next.read, next.skipped, next.tally.missing), (1, 1, 1));
}

#[test]
fn an_unreadable_folder_loses_nothing() {
    let mut desk = Desk::new();
    let inside = desk.put(1, "LOCKED/A.MP4", "a");
    let deleted = desk.put(1, "B.MP4", "b");
    desk.scan(1, "");
    fs::remove_file(deleted).unwrap();
    desk.put(1, "C.MP4", "c");
    let locked = inside.parent().unwrap();
    fs::set_permissions(locked, fs::Permissions::from_mode(0o000)).unwrap();
    let got = desk.scan(1, "");
    fs::set_permissions(locked, fs::Permissions::from_mode(0o755)).unwrap();

    assert!(!got.completed);
    assert_eq!(
        (got.failed.len(), got.tally.new, got.tally.missing),
        (1, 1, 0)
    );
    assert_eq!(
        desk.places(),
        ["B.MP4", "C.MP4", "LOCKED/A.MP4"].map(|p| on(1, p))
    );
    assert!(!desk.complete(1));
    assert_eq!(desk.scan(1, "").tally.missing, 1);
    assert!(desk.complete(1));
}

#[test]
fn an_unreadable_file_is_reported_and_the_rest_goes_on() {
    let mut desk = Desk::new();
    let bad = desk.put(1, "A.MP4", "a");
    desk.scan(1, "");
    fs::write(&bad, "changed").unwrap();
    fs::set_permissions(&bad, fs::Permissions::from_mode(0o000)).unwrap();
    desk.put(1, "B.MP4", "b");
    let got = desk.scan(1, "");
    assert_eq!((got.read, got.completed), (1, false));
    assert_eq!(got.failed[0].path, bad.display().to_string());
    assert!(
        got.failed[0].error.contains("ermission"),
        "{:?}",
        got.failed
    );
    assert_eq!(desk.places(), [on(1, "A.MP4"), on(1, "B.MP4")]);
}

#[test]
fn links_are_not_copies() {
    let mut desk = Desk::new();
    let a = desk.put(1, "D/A.MP4", "a");
    let top = desk.drive(1).mount;
    symlink(&a, top.join("link.MP4")).unwrap();
    symlink(top.join("D"), top.join("E")).unwrap();
    let got = desk.scan(1, "");
    assert_eq!((got.inventory.links, got.completed), (2, true));
    assert_eq!(desk.places(), [on(1, "D/A.MP4")]);
}

#[test]
fn awkward_names_are_kept_and_recognised() {
    let mut desk = Desk::new();
    let mut names = vec![
        "DAY 1 /A.MP4",
        "10:4/A.WAV",
        " x.mov",
        "caf\u{e9}/A.mov",
        "cafe\u{301}s/A.mov",
        "it's \"x\" %_\n.mov",
    ];
    for name in &names {
        desk.put(1, name, name);
    }
    desk.scan(1, "");
    names.sort_unstable();
    let places: Vec<_> = names.iter().map(|n| on(1, n)).collect();
    assert_eq!(desk.places(), places);
    let again = desk.scan(1, "");
    assert_eq!((again.read, again.tally), (0, Tally::default()));
}

#[test]
fn redo_notices_a_change_that_kept_the_size() {
    let mut desk = Desk::new();
    let a = desk.put(1, "A.MP4", "old");
    desk.scan(1, "");
    fs::write(&a, "new").unwrap();
    assert_eq!(desk.scan(1, "").read, 0);
    let redo = Options {
        redo: true,
        ..Options::default()
    };
    let got = desk.scan_with(1, "", redo, &|| Ok(())).unwrap();
    assert_eq!((got.read, got.tally.new, got.tally.missing), (1, 1, 1));
    assert_eq!(desk.places().len(), 1);

    let before = desk.rows();
    desk.scan_with(1, "", redo, &|| Ok(())).unwrap();
    assert_eq!(desk.rows(), before + 1);
}

#[test]
fn undoing_a_scan_puts_back_what_was_known() {
    let mut desk = Desk::new();
    let a = desk.put(1, "A.MP4", "a");
    desk.scan(1, "");
    fs::rename(&a, a.with_file_name("B.MP4")).unwrap();
    let run = desk.scan(1, "").run.parse().unwrap();
    let backups = desk.dir.path().join("backups");
    desk.store.undo(run, now().unwrap(), &backups).unwrap();
    assert_eq!(desk.places(), [on(1, "A.MP4")]);
}
