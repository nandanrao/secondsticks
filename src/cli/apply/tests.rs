//! Every scenario runs on folders standing in for drives. The tests starting with `image_` run them again
//! on disk images, APFS to HFS+, with a few that need a real volume. Those take minutes and need hdiutil:
//! `cargo test image_ -- --ignored --test-threads 1`.

use super::*;
use crate::cli::{plan, scan};
use crate::core::copies::CheckMethod;
use crate::core::drive::Drive;
use crate::core::hash::FullHash;
use crate::core::names::decomposed;
use crate::core::settings;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;

const SOURCE: &str = "SS_SOURCE";
const TARGET: &str = "SS_TARGET";
const PAIR: (&str, &str) = ("SS_SOURCE:", "SS_TARGET:FILM");
type Hook = Box<dyn Fn(Stage) -> Result<()> + Sync>;

struct Desk {
    store: Store,
    images: bool,
    source: PathBuf,
    target: PathBuf,
    dir: TempDir,
}

fn hdiutil(args: &[&str], path: &Path) {
    let out = Command::new("hdiutil")
        .args(args)
        .arg(path)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "hdiutil {args:?}: {error}");
}

fn attach(mount: &Path) {
    let at = mount.to_str().unwrap();
    let image = mount.with_extension("dmg");
    hdiutil(&["attach", "-nobrowse", "-mountpoint", at], &image);
}

impl Drop for Desk {
    fn drop(&mut self) {
        for mount in [&self.source, &self.target] {
            if self.images && is_mounted(mount) {
                hdiutil(&["detach", "-force"], mount);
            }
        }
    }
}

fn is_mounted(mount: &Path) -> bool {
    let above = mount.parent().unwrap().metadata().unwrap().dev();
    mount.metadata().unwrap().dev() != above
}

impl Desk {
    fn new(images: bool) -> Self {
        Self::sized(images, "60m")
    }

    fn sized(images: bool, target_size: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        assert!(!top.starts_with("/Volumes"));
        let project = top.join("project");
        fs::create_dir(&project).unwrap();
        let mut store = Project::init(&project).unwrap().store().unwrap();
        let [source, target] = [SOURCE, TARGET].map(|name| top.join(name));
        for (mount, kind, size) in [(&source, "APFS", "120m"), (&target, "HFS+", target_size)] {
            fs::create_dir(mount).unwrap();
            if images {
                let name = mount.file_name().unwrap().to_str().unwrap();
                let args = ["create", "-size", size, "-fs", kind, "-volname", name];
                hdiutil(&args, &mount.with_extension("dmg"));
                attach(mount);
            }
        }
        for (mount, role) in [(&source, DriveRole::Main), (&target, DriveRole::Backup)] {
            let drive = drive_at(images, mount);
            let mut run = store.start_run(now().unwrap()).unwrap();
            run.save(|w| {
                w.record_drive(&drive.drive)?;
                w.set_drive_role(&drive.drive.id, role)
            })
            .unwrap();
        }
        Self {
            store,
            images,
            source,
            target,
            dir,
        }
    }

    fn drives(&self) -> MountedDrives {
        let mounts = [&self.source, &self.target].into_iter();
        let mounts = mounts.filter(|m| !self.images || is_mounted(m));
        MountedDrives {
            drives: mounts.map(|m| drive_at(self.images, m)).collect(),
            unidentified: Vec::new(),
        }
    }

    fn scan(&mut self) {
        for drive in self.drives().drives {
            scan::catalog(&mut self.store, &drive).unwrap();
        }
    }

    fn try_plan(&self, pairs: &[(&str, &str)], more: &str) -> Result<plan::Planned> {
        let mut yaml = settings::template("film")? + "\nbackups:\n  film:\n    copy:\n";
        for (from, to) in pairs {
            yaml += &format!("      - {{from: {from:?}, to: {to:?}}}\n");
        }
        plan::plan(&self.store, &settings::parse(&(yaml + more))?, "film")
    }

    fn plan(&mut self) -> PlanFile {
        self.scan();
        let file = self.try_plan(&[PAIR], "").unwrap().file;
        assert!(file.can_be_applied(), "{file:?}");
        let text = file.to_json().unwrap();
        fs::write(self.dir.path().join("plan.json"), &text).unwrap();
        PlanFile::parse(&text).unwrap()
    }

    fn try_apply(&mut self, plan: &PlanFile, at: Hook) -> Result<Done> {
        let drives = self.drives();
        let hardware = hardware(self.images, at);
        let done = apply(&mut self.store, plan, &drives, &hardware, &|_| true)?;
        Ok(done.unwrap())
    }

    fn apply(&mut self, plan: &PlanFile) -> Done {
        self.try_apply(plan, Box::new(|_| Ok(()))).unwrap()
    }

    /// Applies until done, and checks everything that must be true at the end.
    fn finish(&mut self, plan: &PlanFile, wanted: &BTreeMap<String, String>) {
        let done = self.apply(plan);
        assert!(done.is_complete(), "{:?}", done.outcome);
        assert_eq!(tree(&self.target.join("FILM")), *wanted);
        let rows = self.rows();
        let again = self.apply(plan);
        assert!(again.is_complete());
        assert_eq!(again.before as usize, plan.steps().unwrap().len());
        assert_eq!(self.rows(), rows, "a second run writes nothing");
        self.scan();
        assert!(self
            .try_plan(&[PAIR], "")
            .unwrap()
            .file
            .steps()
            .unwrap()
            .is_empty());
    }

    fn rows(&self) -> u64 {
        self.store.runs().unwrap().iter().map(|r| r.total()).sum()
    }

    /// The full hashes proven for the copy at a path on the target.
    fn proven(&self, path: &str) -> Option<(CheckMethod, FullHash)> {
        let path = decomposed(path);
        let copies = self.store.current_copies().unwrap().into_iter();
        let mut there = copies.filter(|c| {
            c.role == Some(DriveRole::Backup) && decomposed(c.location.path.as_str()) == path
        });
        let copy = there
            .next()
            .unwrap_or_else(|| panic!("{path} is not cataloged"));
        copy.checked.map(|c| (c.method, c.hash))
    }
}

fn drive_at(images: bool, mount: &Path) -> MountedDrive {
    if images {
        let all = MountedDrives::list().unwrap().drives.into_iter();
        return all.into_iter().find(|d| d.mount == mount).unwrap();
    }
    let label = mount.file_name().unwrap().to_str().unwrap();
    let n = if label == SOURCE { 1 } else { 2 };
    let id = format!("00000000-0000-0000-0000-00000000000{n}");
    MountedDrive {
        drive: Drive {
            id: DriveId::new(&id).unwrap(),
            label: label.into(),
            filesystem: "apfs".into(),
            capacity: 1_000,
        },
        mount: mount.into(),
    }
}

fn hardware(images: bool, at: Hook) -> Hardware {
    let never: &'static AtomicBool = Box::leak(Box::default());
    let real = Hardware::real();
    let stop = Box::new(move || Ok(never));
    match images {
        true => Hardware { at, stop, ..real },
        false => Hardware {
            source: SourceDisk::folder,
            target: TargetDisk::folder,
            solid_state: |_| Ok(None),
            stop,
            at,
        },
    }
}

fn film(seed: u8, size: usize) -> Vec<u8> {
    let bytes = (0..size).map(|i| (i as u64 * 31 + i as u64 / 251) as u8 ^ seed);
    bytes.collect()
}

fn put(top: &Path, path: &str, contents: &[u8]) {
    let path = top.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// Every file in a folder, hidden ones too, with its hash. What macOS itself puts on a volume is left out.
fn tree(top: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut folders = vec![top.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let inside = path.strip_prefix(top).unwrap().to_str().unwrap();
            if [".fseventsd", ".Trashes", ".Spotlight-V100", ".DS_Store"].contains(&inside) {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                let hash = blake3::hash(&fs::read(&path).unwrap()).to_string();
                out.insert(decomposed(inside), hash);
            }
        }
    }
    out
}

/// A tree that needs every kind of action. On the target two files are swapped, three form a chain, one
/// differs in capitals only, and one is in place.
fn put_everything(desk: &Desk) -> BTreeMap<String, String> {
    let on_both = [
        ("swap/1.mov", "swap/2.mov"),
        ("swap/2.mov", "swap/1.mov"),
        ("chain/b.wav", "chain/a.wav"),
        ("chain/c.wav", "chain/b.wav"),
        ("chain/d.wav", "chain/c.wav"),
        ("case/Clip.MOV", "case/clip.mov"),
        ("same/s.mov", "same/s.mov"),
        ("new folder/moved.mov", "chain/moved.mov"),
    ];
    for (i, (wanted, now)) in on_both.into_iter().enumerate() {
        let contents = film(i as u8, 3_000_000 + i);
        put(&desk.source, wanted, &contents);
        put(&desk.target.join("FILM"), now, &contents);
    }
    put(
        &desk.source,
        "MEDIA IN /caf\u{e9}.MOV",
        &film(50, 9_000_001),
    );
    put(&desk.source, "MEDIA IN /empty.xml", b"");
    put(&desk.source, "day 1/A.MP4", &film(51, 5_000_000));
    put(&desk.target, "OTHER/untouched.mov", b"not ours");
    tree(&desk.source)
}

fn everything_is_done(images: bool) {
    let mut desk = Desk::new(images);
    let wanted = put_everything(&desk);
    let original = desk.source.join("day 1/A.MP4");
    let xattr = |args: &[&str], path: &Path| {
        let out = Command::new("xattr").args(args).arg(path).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let args = ["-w", "org.example.note", "hello"];
    assert!(Command::new("xattr")
        .args(args)
        .arg(&original)
        .status()
        .unwrap()
        .success());
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let times = fs::FileTimes::new().set_modified(old);
    let file = fs::File::options().write(true).open(&original).unwrap();
    file.set_times(times).unwrap();

    let plan = desk.plan();
    let kinds: Vec<u64> = totals(&plan.steps().unwrap())
        .values()
        .map(|t| t.files)
        .collect();
    assert_eq!(kinds, [1, 6, 3]);
    let done = desk.apply(&plan);
    assert!(done.is_complete(), "{:?}", done.outcome);
    assert_eq!((done.outcome.copied.files, done.outcome.renamed), (3, 8));
    assert!(done.outcome.notes.is_empty(), "{:?}", done.outcome.notes);

    let hash = blake3::hash(&fs::read(&original).unwrap()).into();
    let proven = desk.proven("FILM/day 1/A.MP4");
    assert_eq!(proven, Some((CheckMethod::CopyReadback, hash)));
    assert!(desk.proven("FILM/MEDIA IN /caf\u{e9}.MOV").is_some());
    let copy = desk.target.join("FILM/day 1/A.MP4");
    assert_eq!(copy.metadata().unwrap().modified().unwrap(), old);
    let created = |p: &Path| p.metadata().unwrap().created().unwrap();
    let apart = |a: &Path, b: &Path| match created(a).duration_since(created(b)) {
        Ok(d) => d,
        Err(e) => e.duration(),
    };
    // HFS+ keeps whole seconds.
    assert!(apart(&original, &copy) <= Duration::from_secs(1));
    assert_eq!(xattr(&["-p", "org.example.note"], &copy), "hello\n");

    desk.finish(&plan, &wanted);
    assert_eq!(tree(&desk.source), wanted, "the source never changes");
    let other = fs::read(desk.target.join("OTHER/untouched.mov")).unwrap();
    assert_eq!(other, b"not ours");
}

fn things_in_the_way_are_never_overwritten(images: bool) {
    let mut desk = Desk::new(images);
    for (path, seed) in [("a.mov", 1), ("b.mov", 2), ("c.mov", 3), ("d.mov", 4)] {
        put(&desk.source, path, &film(seed, 2_000_000));
    }
    let wanted = tree(&desk.source);
    let plan = desk.plan();
    let film_folder = desk.target.join("FILM");
    put(&film_folder, "a.mov", &film(1, 2_000_000));
    put(&film_folder, "b.mov", &film(9, 2_000_000));
    put(&film_folder, "c.mov", b"short");
    let error = desk.try_apply(&plan, Box::new(|_| Ok(()))).err().unwrap();
    assert!(
        error.to_string().contains("FILM/c.mov is in the way"),
        "{error}"
    );
    assert_eq!(tree(&film_folder).len(), 3);

    fs::remove_file(film_folder.join("c.mov")).unwrap();
    let done = desk.apply(&plan);
    assert_eq!(done.outcome.already_there, 1);
    assert_eq!(
        (done.outcome.copied.files, done.outcome.failed.len()),
        (2, 1)
    );
    let error = &done.outcome.failed[0].error;
    assert!(error.contains("nothing is ever overwritten"), "{error}");
    assert_eq!(
        fs::read(film_folder.join("b.mov")).unwrap(),
        film(9, 2_000_000)
    );
    assert_eq!(desk.proven("FILM/a.mov"), None, "it was not read in full");
    fs::remove_file(film_folder.join("b.mov")).unwrap();
    desk.finish(&plan, &wanted);
}

fn a_source_that_changes_is_not_backed_up(images: bool) {
    let mut desk = Desk::new(images);
    put(&desk.source, "a.mov", &film(1, 9_000_000));
    put(&desk.source, "b.mov", &film(2, 2_000_000));
    put(&desk.source, "c.mov", &film(3, 2_000_000));
    let plan = desk.plan();
    // The same size, so that only its times and contents tell.
    fs::write(desk.source.join("c.mov"), film(4, 2_000_000)).unwrap();
    let (path, times) = (desk.source.join("a.mov"), AtomicUsize::new(0));
    let change = move |stage| {
        if stage == Stage::Writing && times.fetch_add(1, Ordering::Relaxed) == 0 {
            fs::write(&path, film(5, 9_000_000))?;
        }
        Ok(())
    };
    let done = desk.try_apply(&plan, Box::new(change)).unwrap();
    let errors: Vec<&str> = done.outcome.failed.iter().map(|f| &*f.error).collect();
    assert_eq!(errors.len(), 2);
    assert!(errors[0].contains("changed while"), "{errors:?}");
    assert!(errors[1].contains("not the file it was"), "{errors:?}");
    assert_eq!(done.outcome.copied.files, 1);
    assert!(!desk.target.join("FILM/a.mov").exists());

    let plan = desk.plan();
    let wanted = tree(&desk.source);
    desk.finish(&plan, &wanted);
}

fn a_copy_that_reads_back_wrong_is_loud_and_not_retried(images: bool) {
    let mut desk = Desk::new(images);
    put(&desk.source, "D/a.mov", &film(1, 9_000_000));
    let wanted = tree(&desk.source);
    let plan = desk.plan();
    let folder = desk.target.join("FILM/D");
    let damage = {
        let folder = folder.clone();
        move |stage| {
            if stage == Stage::Flushed {
                let partial = fs::read_dir(&folder)?.next().unwrap()?.path();
                let mut bytes = fs::read(&partial)?;
                bytes[4_444_444] ^= 1;
                fs::write(&partial, bytes)?;
                fs::File::open(&partial)?.sync_all()?;
            }
            Ok(())
        }
    };
    let done = desk.try_apply(&plan, Box::new(damage)).unwrap();
    let error = &done.outcome.failed[0].error;
    assert!(error.contains("DID NOT READ BACK"), "{error}");
    assert!(!folder.join("a.mov").exists());
    let kept: Vec<_> = tree(&folder).into_keys().collect();
    assert!(kept[0].starts_with(".secondsticks-mismatch-"), "{kept:?}");

    let again = desk.apply(&plan);
    assert!(again.outcome.failed[0].error.contains("not tried again"));
    fs::remove_file(folder.join(&kept[0])).unwrap();
    desk.finish(&plan, &wanted);
}

fn a_source_that_was_read_differently_before_is_not_copied(images: bool) {
    let mut desk = Desk::new(images);
    put(&desk.source, "a.mov", &film(1, 2_000_000));
    let plan = desk.plan();
    let copy = desk.store.current_locations().unwrap().remove(0);
    let other = FullHash::new(&"1".repeat(64)).unwrap();
    let mut run = desk.store.start_run(now().unwrap()).unwrap();
    run.save(|w| w.record_check(&copy, &other, CheckMethod::Verify))
        .unwrap();
    drop(run);
    let done = desk.apply(&plan);
    assert!(done.outcome.failed[0].error.contains("NOT WHAT IT WAS"));
    assert!(!desk.target.join("FILM/a.mov").exists());
}

/// Ends the test program itself, with no chance to tidy up.
fn die() {
    // SAFETY: sends a signal to this process.
    unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
}

/// Not a test by itself: `killed` runs it in a program of its own.
#[test]
#[ignore = "run by the tests that kill it"]
fn helper_that_is_killed() {
    let Ok(dir) = std::env::var("SS_KILL_IN") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let var = |name: &str| std::env::var(name).unwrap();
    let (images, stage) = (var("SS_IMAGES") == "true", var("SS_STAGE"));
    let nth: usize = var("SS_NTH").parse().unwrap();
    let mut store = Project::find(&dir.join("project"))
        .unwrap()
        .store()
        .unwrap();
    let plan = PlanFile::parse(&fs::read_to_string(dir.join("plan.json")).unwrap()).unwrap();
    let mounts = [SOURCE, TARGET].map(|name| drive_at(images, &dir.join(name)));
    let mounted = MountedDrives {
        drives: mounts.into(),
        unidentified: Vec::new(),
    };
    let seen = AtomicUsize::new(0);
    let at = move |now| {
        if format!("{now:?}") == stage && seen.fetch_add(1, Ordering::Relaxed) == nth {
            die();
        }
        Ok(())
    };
    apply(
        &mut store,
        &plan,
        &mounted,
        &hardware(images, Box::new(at)),
        &|_| true,
    )
    .unwrap();
}

/// Applies in another program that is killed the `nth` time it reaches a stage. Returns whether it was.
fn killed(desk: &Desk, stage: Stage, nth: usize) -> bool {
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "cli::apply::tests::helper_that_is_killed",
            "--ignored",
        ])
        .env("SS_KILL_IN", desk.dir.path().canonicalize().unwrap())
        .env("SS_IMAGES", desk.images.to_string())
        .env("SS_STAGE", format!("{stage:?}"))
        .env("SS_NTH", nth.to_string())
        .output()
        .unwrap()
        .status;
    assert!(status.success() || status.signal() == Some(libc::SIGKILL));
    !status.success()
}

fn a_killed_run_is_finished_by_the_next(images: bool) {
    use Stage::{Flushed, Named, PartialMade, ReadBack, Recorded, Writing, Written};
    // Eight renames come before the first copy.
    let renames = [Named, Recorded]
        .into_iter()
        .flat_map(|s| (0..8).map(move |n| (s, n)));
    let copies = [PartialMade, Writing, Written, Flushed, ReadBack].map(|s| (s, 0));
    let last = [(Named, 8), (Recorded, 8), (Named, 10), (Recorded, 10)];
    for (stage, nth) in renames.chain(copies).chain(last) {
        let mut desk = Desk::new(images);
        let wanted = put_everything(&desk);
        let plan = desk.plan();
        assert!(
            killed(&desk, stage, nth),
            "{stage:?} {nth} was never reached"
        );
        desk.finish(&plan, &wanted);
        assert_eq!(tree(&desk.source), wanted, "after {stage:?} {nth}");
    }
}

fn unplugged_drives_wait(images: bool) {
    let mut desk = Desk::new(images);
    let wanted = put_everything(&desk);
    let plan = desk.plan();
    let hardware = || hardware(images, Box::new(|_| Ok(())));
    let both = desk.drives();
    for (gone, waiting) in [(TARGET, 11), (SOURCE, 3)] {
        let mut some = both.clone();
        some.drives.retain(|d| d.drive.label != gone);
        let asked = |text: &str| {
            assert!(
                text.contains(&format!("{gone} is not plugged in")),
                "{text}"
            );
            true
        };
        let done = apply(&mut desk.store, &plan, &some, &hardware(), &asked);
        let done = done.unwrap().unwrap();
        assert_eq!(done.outcome.waiting.len(), waiting);
        assert!(!done.is_complete());
    }
    desk.finish(&plan, &wanted);
}

/// Everything that has to hold on both kinds of drive.
const SCENARIOS: [fn(bool); 7] = [
    everything_is_done,
    things_in_the_way_are_never_overwritten,
    a_source_that_changes_is_not_backed_up,
    a_copy_that_reads_back_wrong_is_loud_and_not_retried,
    a_source_that_was_read_differently_before_is_not_copied,
    unplugged_drives_wait,
    a_killed_run_is_finished_by_the_next,
];

#[test]
fn folders_pass_every_scenario() {
    for scenario in SCENARIOS {
        scenario(false);
    }
}

#[test]
#[ignore = "makes disk images"]
fn image_drives_pass_every_scenario() {
    for scenario in SCENARIOS {
        scenario(true);
    }
}

#[test]
#[ignore = "makes disk images"]
fn image_target_pulled_out_during_a_copy() {
    let mut desk = Desk::new(true);
    let wanted = put_everything(&desk);
    let plan = desk.plan();
    let target = desk.target.clone();
    let pull = move |stage| {
        if stage == Stage::Writing {
            hdiutil(&["detach", "-force"], &target);
        }
        Ok(())
    };
    let done = desk.try_apply(&plan, Box::new(pull)).unwrap();
    assert_eq!(
        (done.outcome.failed.len(), done.outcome.waiting.len()),
        (1, 2)
    );
    assert!(!is_mounted(&desk.target));
    assert_eq!(
        tree(&desk.target).len(),
        0,
        "nothing went to the Mac's own disk"
    );
    attach(&desk.target);
    desk.finish(&plan, &wanted);
    assert_eq!(tree(&desk.source), wanted);
}

#[test]
#[ignore = "makes disk images"]
fn image_target_that_is_full() {
    let mut desk = Desk::sized(true, "30m");
    put(&desk.source, "a.mov", &film(1, 15_000_000));
    put(&desk.source, "b.mov", &film(2, 5_000_000));
    let wanted = tree(&desk.source);
    let plan = desk.plan();
    let filler = desk.target.join("filler");
    fs::write(&filler, film(3, 14_000_000)).unwrap();
    let error = desk.try_apply(&plan, Box::new(|_| Ok(()))).err().unwrap();
    assert!(error.to_string().contains("not enough space"), "{error}");
    assert!(!desk.target.join("FILM").exists());
    fs::remove_file(&filler).unwrap();

    // Another program fills the disk after the check.
    let (more, times) = (filler.clone(), AtomicUsize::new(0));
    let fill = move |stage| {
        if stage == Stage::PartialMade && times.fetch_add(1, Ordering::Relaxed) == 0 {
            fs::write(&more, film(3, 18_000_000))?;
        }
        Ok(())
    };
    let done = desk.try_apply(&plan, Box::new(fill)).unwrap();
    let error = &done.outcome.failed[0].error;
    assert!(error.contains("No space left"), "{error}");
    assert!(!desk.target.join("FILM/a.mov").exists());
    fs::remove_file(&filler).unwrap();
    desk.finish(&plan, &wanted);
}

#[test]
fn a_stopped_run_goes_on_later() {
    let mut desk = Desk::new(false);
    let wanted = put_everything(&desk);
    let plan = desk.plan();
    let stop: &'static AtomicBool = Box::leak(Box::default());
    let at = move |stage| {
        stop.fetch_or(stage == Stage::Writing, Ordering::Relaxed);
        Ok(())
    };
    let hardware = Hardware {
        stop: Box::new(move || Ok(stop)),
        ..hardware(false, Box::new(at))
    };
    let drives = desk.drives();
    let done = apply(&mut desk.store, &plan, &drives, &hardware, &|_| true);
    let outcome = done.unwrap().unwrap().outcome;
    assert_eq!((outcome.renamed, outcome.failed.len()), (8, 0));
    assert!(outcome.copied.files < 3);
    assert_eq!(outcome.not_reached + outcome.copied.files, 3);
    desk.finish(&plan, &wanted);
}

#[test]
fn nothing_happens_without_a_yes_or_with_an_unsafe_plan() {
    let mut desk = Desk::new(false);
    put_everything(&desk);
    let plan = desk.plan();
    let (before, rows) = (tree(&desk.target), desk.rows());
    let (drives, hardware) = (desk.drives(), hardware(false, Box::new(|_| Ok(()))));
    let no = |text: &str| {
        assert!(
            text.contains("CHANGE THE FILENAME, and maybe move  6 files"),
            "{text}"
        );
        assert!(text.contains("WARNING"), "{text}");
        false
    };
    let done = apply(&mut desk.store, &plan, &drives, &hardware, &no).unwrap();
    assert!(done.is_none());

    put(&desk.target, "FILM/leftover.mov", b"left");
    desk.scan();
    let planned = desk.try_plan(&[PAIR], "").unwrap().file;
    assert_eq!(planned.leftovers, ["SS_TARGET:FILM/leftover.mov"]);
    assert!(apply(&mut desk.store, &planned, &drives, &hardware, &|_| true).is_err());
    fs::remove_file(desk.target.join("FILM/leftover.mov")).unwrap();

    let id = desk.drives().drives[1].drive.id.clone();
    let mut run = desk.store.start_run(now().unwrap()).unwrap();
    run.save(|w| w.set_drive_role(&id, DriveRole::Main))
        .unwrap();
    drop(run);
    let error = apply(&mut desk.store, &plan, &drives, &hardware, &|_| true)
        .err()
        .unwrap();
    assert!(
        error.to_string().contains("not marked as a backup"),
        "{error}"
    );
    assert_eq!(tree(&desk.target), before);
    assert!(desk.rows() > rows);
}

#[test]
fn a_proven_hash_follows_a_rename_and_such_runs_cannot_be_undone() {
    let mut desk = Desk::new(false);
    put(&desk.source, "a.mov", &film(1, 2_000_000));
    let plan = desk.plan();
    desk.apply(&plan);
    let proven = desk.proven("FILM/a.mov").unwrap();
    fs::rename(desk.source.join("a.mov"), desk.source.join("b.mov")).unwrap();
    let plan = desk.plan();
    assert_eq!(desk.apply(&plan).outcome.renamed, 1);
    assert_eq!(desk.proven("FILM/b.mov"), Some(proven));

    let runs = desk.store.runs().unwrap();
    let changed: Vec<_> = runs
        .iter()
        .filter(|r| {
            let refused = desk.store.undoable(r.run).err().map(|e| e.to_string());
            refused.is_some_and(|e| e.contains("copied or renamed files"))
        })
        .collect();
    assert_eq!(changed.len(), 2);
}

#[test]
fn plans_need_complete_scans_and_can_be_compared() {
    let mut desk = Desk::new(false);
    put(&desk.source, "a.mov", b"a");
    put(&desk.source, "Proxies/p.mov", b"p");
    put(&desk.target, "OLD/x.mov", b"a");
    let error = desk.try_plan(&[PAIR], "").err().unwrap().to_string();
    assert!(error.contains("SS_SOURCE:\n  SS_TARGET:FILM"), "{error}");
    desk.scan();
    let ignore = "ignore: [\"SS_SOURCE:Proxies\"]\n";
    let counts = |more: &str| {
        let planned = desk.try_plan(&[PAIR], more).unwrap();
        let counts: Vec<_> = planned
            .totals
            .into_iter()
            .map(|(k, t)| (k, t.files))
            .collect();
        counts
    };
    use crate::core::plan_file::Kind;
    assert_eq!(counts(ignore), [(Kind::Copy, 1)]);
    let also = format!("    also_move_from: [\"SS_TARGET:OLD\"]\n{ignore}");
    assert_eq!(counts(&also), [(Kind::Rename, 1)]);
    assert!(desk
        .try_plan(&[PAIR], "ignore: [\"SS_SOURCE:typo\"]\n")
        .is_err());
}

#[test]
fn one_small_file_at_many_places_is_quick() {
    let mut desk = Desk::new(false);
    for i in 0..1_000 {
        put(&desk.source, &format!("{}/{i}.xml", i % 50), b"<same/>");
    }
    let wanted = tree(&desk.source);
    let plan = desk.plan();
    let started = Instant::now();
    desk.finish(&plan, &wanted);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(100), "{took:?}");
}
