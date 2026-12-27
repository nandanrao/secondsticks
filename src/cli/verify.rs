//! `verify`: reads cataloged files in full and saves their hashes (plan §5.16).
//!
//! Each drive has a thread that reads its files one at a time. This thread does all the saving, and
//! a drive's thread waits for each save, so stopping loses at most the files being read.

use crate::cli::progress::Progress;
use crate::cli::{now, print_json, Failure, Report};
use crate::core::copies::{Check, CheckMethod, CurrentCopy};
use crate::core::drive::{find_drive, DriveFolder, DriveId, KnownDrive};
use crate::core::hash::FullHash;
use crate::core::location::FileRecord;
use crate::core::run::RunTime;
use crate::core::text;
use crate::core::verify::{
    compare, disagreements, estimate, is_in, names_drive, work, Comparison, Disagreement, Work,
};
use crate::io::awake::Awake;
use crate::io::drives::{MountedDrive, MountedDrives};
use crate::io::hash::{check_copy, measure_speed};
use crate::io::project::Project;
use crate::io::store::{Run, Store};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const DRAW_EVERY: Duration = Duration::from_millis(200);
/// Enough to get past a drive's own memory, and a few seconds on a slow one.
const MEASURE: u64 = 512 * 1024 * 1024;

const NOT_MEASURED: (u64, Duration) = (0, Duration::ZERO);

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Read copies again even if they were already checked.
    pub redo: bool,
    pub dry_run: bool,
}

pub fn run(project: &Path, places: &[PathBuf], options: Options, json: bool) -> Result<ExitCode> {
    let project = Project::find(project)?;
    project.settings()?;
    let mut store = project.store()?;
    let mounted = MountedDrives::list()?;
    let targets = targets(&mounted, &store.drives()?, places)?;
    if options.dry_run {
        let jobs = jobs(&store, &targets, options)?;
        return print_plan(&jobs, json);
    }

    let mut run = store.start_run(now()?)?;
    let jobs = jobs(run.store(), &targets, options)?;
    let awake = Awake::hold()?;
    let mut progress = Progress::new();
    let done = verify(&mut run, &jobs, &mut progress)?;
    drop(progress);
    drop(awake);
    let result = VerifyResult {
        run: run.time(),
        disagreements: disagreements(run.store().full_hash_conflicts()?),
        labels: labels(run.store())?,
        drives: done,
    };
    print_result(&jobs, &result, json)
}

/// Places to check on one drive.
struct Target<'a> {
    drive: &'a MountedDrive,
    places: Vec<DriveFolder>,
}

/// Every connected drive in the catalog, or those that hold the places a person named.
fn targets<'a>(
    mounted: &'a MountedDrives,
    known: &[KnownDrive],
    named: &[PathBuf],
) -> Result<Vec<Target<'a>>> {
    if named.is_empty() {
        let mut targets = Vec::new();
        for k in known {
            if let Some(drive) = mounted.find(&k.drive.id)? {
                let places = vec![DriveFolder::new("")?];
                targets.push(Target { drive, places });
            }
        }
        ensure!(
            !targets.is_empty(),
            "no drive in the catalog is plugged in; `secondsticks drives` lists them"
        );
        return Ok(targets);
    }
    let mut targets: Vec<Target> = Vec::new();
    for name in named {
        let (drive, place) = find_place(mounted, known, name)?;
        match targets.iter_mut().find(|t| t.drive == drive) {
            Some(target) => target.places.push(place),
            None => targets.push(Target {
                drive,
                places: vec![place],
            }),
        }
    }
    Ok(targets)
}

fn find_place<'a>(
    mounted: &'a MountedDrives,
    known: &[KnownDrive],
    name: &Path,
) -> Result<(&'a MountedDrive, DriveFolder)> {
    if let Some(text) = name.to_str().filter(|text| names_drive(known, text)) {
        let drive = &find_drive(known, text)?.drive;
        let found = mounted.find(&drive.id)?;
        let found = found.with_context(|| format!("{} is not plugged in", drive.label))?;
        return Ok((found, DriveFolder::new("")?));
    }
    ensure!(
        name.exists(),
        "{} is neither a drive in the catalog nor a folder that is there now",
        name.display()
    );
    let (drive, inside) = mounted.locate(name)?;
    Ok((drive, DriveFolder::from_path(&inside)?))
}

type StillHere<'a> = Box<dyn Fn() -> Result<()> + Sync + 'a>;

struct Job<'a> {
    drive: &'a MountedDrive,
    work: Work,
    /// Fails once the drive is gone. It is asked after each read and before its save, because what
    /// is at the mount point then may no longer be this drive.
    still_here: StillHere<'a>,
}

fn jobs<'a>(store: &Store, targets: &[Target<'a>], options: Options) -> Result<Vec<Job<'a>>> {
    let copies = store.current_copies()?;
    targets
        .iter()
        .map(|t| {
            let id = &t.drive.drive.id;
            for place in &t.places {
                ensure!(
                    copies
                        .iter()
                        .any(|c| c.location.drive == *id && is_in(place, &c.location.path)),
                    "nothing in {} is cataloged; scan it first",
                    t.drive.mount.join(place.as_str()).display()
                );
            }
            Ok(Job {
                drive: t.drive,
                work: work(&copies, id, &t.places, options.redo),
                still_here: Box::new(|| t.drive.check_still_here()),
            })
        })
        .collect()
}

/// What a drive's thread tells the one that saves.
enum Event<'a> {
    Read {
        job: usize,
        copy: &'a CurrentCopy,
        outcome: Result<FullHash, String>,
        /// Answered once the result is saved. Dropping it unanswered stops the thread.
        saved: Sender<()>,
    },
    Ended {
        job: usize,
        took: Duration,
        /// Why it could not finish.
        stopped: Option<String>,
    },
}

/// How far a drive's thread is, for the display.
#[derive(Default)]
struct Position {
    /// Files of the job that are finished with, whatever came of them.
    files: AtomicU64,
    /// Bytes of the job that are finished with, read or not.
    passed: AtomicU64,
    /// Bytes really read.
    read: AtomicU64,
}

#[derive(Debug, Default)]
struct DriveDone {
    checked: u64,
    agreed: u64,
    disagreed: u64,
    failed: Vec<Failure>,
    bytes_read: u64,
    took: Option<Duration>,
    stopped: Option<String>,
}

/// Makes the drives' threads stop as soon as the saving ends, even if it failed.
struct StopWhenDropped<'a>(&'a AtomicBool);

impl Drop for StopWhenDropped<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn verify(run: &mut Run, jobs: &[Job], progress: &mut Progress) -> Result<Vec<DriveDone>> {
    let labels = labels(run.store())?;
    let positions: Vec<Position> = jobs.iter().map(|_| Position::default()).collect();
    let mut done: Vec<DriveDone> = jobs.iter().map(|_| DriveDone::default()).collect();
    let stop = AtomicBool::new(false);
    let started = Instant::now();

    std::thread::scope(|scope| {
        let _stop = StopWhenDropped(&stop);
        let (events, received) = mpsc::channel();
        for (i, (job, position)) in jobs.iter().zip(&positions).enumerate() {
            let (events, stop) = (events.clone(), &stop);
            scope.spawn(move || read_drive(i, job, position, stop, &events));
        }
        drop(events);
        loop {
            match received.recv_timeout(DRAW_EVERY) {
                Ok(Event::Read {
                    job,
                    copy,
                    outcome,
                    saved,
                }) => {
                    let drive = &mut done[job];
                    match outcome {
                        Ok(hash) => {
                            save(run, copy, &hash, drive, &labels, progress)?;
                        }
                        Err(error) => {
                            let path = jobs[job].drive.absolute(&copy.location.path);
                            let failure = Failure {
                                file: Some(copy.location.file.to_string()),
                                path: path.display().to_string(),
                                error,
                            };
                            progress.note(&format!("{}: {}", failure.path, failure.error));
                            drive.failed.push(failure);
                        }
                    }
                    // The thread waits for this answer, so it is there to get it.
                    let _ = saved.send(());
                }
                Ok(Event::Ended { job, took, stopped }) => {
                    if let Some(why) = &stopped {
                        progress.note(&format!("{}: STOPPED: {why}", jobs[job].drive.drive.label));
                    }
                    done[job].took = Some(took);
                    done[job].stopped = stopped;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            progress.drives(|| {
                let drives = jobs.iter().zip(&positions).zip(&done);
                drives
                    .filter(|((job, _), _)| !job.work.to_read.is_empty())
                    .map(|((job, position), done)| {
                        progress_line(job, position, done, started.elapsed())
                    })
                    .collect()
            });
        }
        Ok::<_, anyhow::Error>(())
    })?;
    for (done, position) in done.iter_mut().zip(&positions) {
        done.bytes_read = position.read.load(Ordering::Relaxed);
    }
    Ok(done)
}

fn save(
    run: &mut Run,
    copy: &CurrentCopy,
    hash: &FullHash,
    drive: &mut DriveDone,
    labels: &BTreeMap<DriveId, String>,
    progress: &mut Progress,
) -> Result<()> {
    let file = &copy.location.file;
    let comparison = compare(hash, &run.store().checks(file)?);
    run.save(|w| w.record_check(&copy.location, hash, CheckMethod::Verify))?;
    drive.checked += 1;
    match comparison {
        Comparison::NothingToCompare => {}
        Comparison::Agrees => drive.agreed += 1,
        Comparison::Disagrees => {
            drive.disagreed += 1;
            let found = Disagreement {
                file: file.clone(),
                checks: run.store().checks(file)?,
            };
            let lines = disagreement_lines(&found, labels);
            progress.note(&format!("FULL HASHES DISAGREE\n{}", lines.join("\n")));
        }
    }
    Ok(())
}

/// Reads one drive's files in order, until they are done, the drive is gone or `stop` is set.
fn read_drive<'a>(
    index: usize,
    job: &'a Job,
    position: &Position,
    stop: &AtomicBool,
    events: &Sender<Event<'a>>,
) {
    let started = Instant::now();
    let mut stopped = None;
    let mut passed = 0;
    for copy in &job.work.to_read {
        let expected = FileRecord {
            id: copy.location.file.clone(),
            size: copy.size,
        };
        let result = check_copy(
            &job.drive.absolute(&copy.location.path),
            &expected,
            |bytes| {
                ensure!(!stop.load(Ordering::Relaxed), "stopped");
                position.read.fetch_add(bytes, Ordering::Relaxed);
                position.passed.fetch_add(bytes, Ordering::Relaxed);
                Ok(())
            },
        );
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if let Err(gone) = (job.still_here)() {
            stopped = Some(format!("{gone:#}"));
            break;
        }
        let outcome = match result {
            Ok(Some(hash)) => Ok(hash),
            Ok(None) => Err("changed since the last scan; scan it again".to_string()),
            Err(e) => Err(why_unread(&e)),
        };
        let (saved, answer) = mpsc::channel();
        let event = Event::Read {
            job: index,
            copy,
            outcome,
            saved,
        };
        if events.send(event).is_err() || answer.recv().is_err() {
            return;
        }
        passed += copy.size;
        position.passed.store(passed, Ordering::Relaxed);
        position.files.fetch_add(1, Ordering::Relaxed);
    }
    // Nobody is listening only if the saving failed, which is reported there.
    let _ = events.send(Event::Ended {
        job: index,
        took: started.elapsed(),
        stopped,
    });
}

fn why_unread(error: &anyhow::Error) -> String {
    let cause = error.root_cause();
    match cause.downcast_ref::<std::io::Error>() {
        Some(e) if e.kind() == std::io::ErrorKind::NotFound => {
            "no longer there since the last scan; scan it again".to_string()
        }
        _ => format!("{cause:#}"),
    }
}

fn progress_line(job: &Job, at: &Position, done: &DriveDone, elapsed: Duration) -> String {
    let (files, passed, read) = (
        at.files.load(Ordering::Relaxed),
        at.passed.load(Ordering::Relaxed),
        at.read.load(Ordering::Relaxed),
    );
    let total = job.work.bytes();
    let took = done.took.unwrap_or(elapsed);
    let end = match (&done.stopped, done.took) {
        (Some(_), _) => ", STOPPED".to_string(),
        (None, Some(_)) => ", finished".to_string(),
        // Bytes passed over without reading them say nothing about the pace.
        (None, None) => text::time_left(read, read + total.saturating_sub(passed), elapsed)
            .map(|t| format!(", about {} left", text::duration(t)))
            .unwrap_or_default(),
    };
    format!(
        "{}: {} of {}, {} of {}, {}{end}",
        job.drive.drive.label,
        text::count(files),
        text::files(job.work.to_read.len() as u64),
        text::bytes(passed),
        text::bytes(total),
        text::speed(read, took)
    )
}

fn labels(store: &Store) -> Result<BTreeMap<DriveId, String>> {
    let drives = store.drives()?.into_iter();
    Ok(drives.map(|d| (d.drive.id, d.drive.label)).collect())
}

struct VerifyResult {
    run: RunTime,
    /// One for each job, in the same order.
    drives: Vec<DriveDone>,
    /// Every one in the catalog, whenever it was found.
    disagreements: Vec<Disagreement>,
    labels: BTreeMap<DriveId, String>,
}

impl VerifyResult {
    fn all_well(&self) -> bool {
        self.disagreements.is_empty()
            && self
                .drives
                .iter()
                .all(|d| d.failed.is_empty() && d.stopped.is_none())
    }
}

#[derive(Serialize)]
struct VerifyReport<'a> {
    #[serde(flatten)]
    report: Report,
    drives: Vec<DriveJson<'a>>,
    /// Every file in the catalog whose full hashes do not all agree.
    disagreements: Vec<DisagreementJson>,
}

#[derive(Serialize)]
struct DriveJson<'a> {
    id: &'a str,
    label: &'a str,
    /// What there was to read when it started.
    files: usize,
    bytes: u64,
    already_checked: u64,
    #[serde(flatten)]
    result: Option<DriveResultJson<'a>>,
    #[serde(flatten)]
    estimate: Option<EstimateJson>,
}

#[derive(Serialize)]
struct DriveResultJson<'a> {
    checked: u64,
    /// Of those checked, how many matched every earlier check of the same file.
    agreed: u64,
    disagreed: u64,
    failed_files: usize,
    bytes_read: u64,
    seconds: f64,
    mb_per_s: f64,
    /// Why it could not finish; `null` if it did.
    stopped: Option<&'a str>,
}

#[derive(Serialize)]
struct EstimateJson {
    mb_per_s: f64,
    /// `null` if nothing could be measured.
    estimated_seconds: Option<f64>,
}

#[derive(Serialize)]
struct DisagreementJson {
    file: String,
    found_in_this_run: bool,
    checks: Vec<CheckJson>,
}

#[derive(Serialize)]
struct CheckJson {
    drive: String,
    drive_id: String,
    path: String,
    full_hash: String,
    method: &'static str,
    checked_at: String,
}

fn drive_json<'a>(job: &'a Job) -> DriveJson<'a> {
    DriveJson {
        id: job.drive.drive.id.as_str(),
        label: &job.drive.drive.label,
        files: job.work.to_read.len(),
        bytes: job.work.bytes(),
        already_checked: job.work.skipped,
        result: None,
        estimate: None,
    }
}

fn print_plan(jobs: &[Job], json: bool) -> Result<ExitCode> {
    let measured: Vec<(u64, Duration)> = jobs
        .iter()
        .map(|job| {
            measure(job).unwrap_or_else(|e| {
                eprintln!("{}: no time estimate: {e:#}", job.drive.drive.label);
                NOT_MEASURED
            })
        })
        .collect();
    let time = |job: &Job, speed| estimate(job.work.bytes(), speed);
    if json {
        let mut report = Report::new("verify", 0);
        report.skipped = jobs.iter().map(|j| j.work.skipped).sum();
        let drive = |(job, speed): (&'_ Job, &(u64, Duration))| EstimateJson {
            mb_per_s: text::mb_per_s(speed.0, speed.1),
            estimated_seconds: time(job, *speed).map(|t| t.as_secs_f64()),
        };
        let drives = jobs.iter().zip(&measured).map(|(job, speed)| DriveJson {
            estimate: Some(drive((job, speed))),
            ..drive_json(job)
        });
        print_json(&VerifyReport {
            report,
            drives: drives.collect(),
            disagreements: Vec::new(),
        })?;
        return Ok(ExitCode::SUCCESS);
    }
    for (job, speed) in jobs.iter().zip(&measured) {
        let how_long = match time(job, *speed) {
            Some(t) => format!(
                ", about {} at the {} just measured",
                text::duration(t),
                text::speed(speed.0, speed.1)
            ),
            None => String::new(),
        };
        println!(
            "{}: would read {} ({}){how_long}; {} already checked",
            job.drive.drive.label,
            text::files(job.work.to_read.len() as u64),
            text::bytes(job.work.bytes()),
            text::count(job.work.skipped)
        );
    }
    if jobs.len() > 1 {
        println!("The drives are read at the same time.");
    }
    Ok(ExitCode::SUCCESS)
}

/// Reads part of the largest file that is waiting, one drive after the other.
fn measure(job: &Job) -> Result<(u64, Duration)> {
    let Some(largest) = job.work.to_read.iter().max_by_key(|c| c.size) else {
        return Ok(NOT_MEASURED);
    };
    let path = job.drive.absolute(&largest.location.path);
    measure_speed(&path, MEASURE).context("measuring how fast the drive is")
}

fn print_result(jobs: &[Job], result: &VerifyResult, json: bool) -> Result<ExitCode> {
    let code = ExitCode::from(if result.all_well() { 0 } else { 1 });
    if json {
        print_json(&verify_report(jobs, result))?;
        return Ok(code);
    }
    for (job, done) in jobs.iter().zip(&result.drives) {
        print_drive(job, done);
    }
    let sum = |of: fn(&DriveDone) -> u64| result.drives.iter().map(of).sum::<u64>();
    let (checked, agreed, disagreed) =
        (sum(|d| d.checked), sum(|d| d.agreed), sum(|d| d.disagreed));
    if checked > 0 {
        println!(
            "compared with earlier checks of the same files: {} agree, {} DISAGREE, {} had none",
            text::count(agreed),
            text::count(disagreed),
            text::count(checked - agreed - disagreed)
        );
    }
    let failed: Vec<&Failure> = result.drives.iter().flat_map(|d| &d.failed).collect();
    if !failed.is_empty() {
        println!("not checked, nothing saved for them:");
        for f in failed {
            println!("  {}: {}", f.path, f.error);
        }
    }
    let (new, old): (Vec<_>, Vec<_>) = result
        .disagreements
        .iter()
        .partition(|d| d.is_from(result.run));
    print_disagreements("in this run", &new, &result.labels);
    print_disagreements("found earlier", &old, &result.labels);
    if !result.disagreements.is_empty() {
        println!(
            "\nA copy is damaged, or two different files have the same quick fingerprint. \
             This does not show which copy is good. Look at them before deleting anything."
        );
    }
    Ok(code)
}

fn print_drive(job: &Job, done: &DriveDone) {
    if job.work.to_read.is_empty() {
        println!(
            "{}: nothing to read; {} already checked",
            job.drive.drive.label,
            text::count(job.work.skipped)
        );
        return;
    }
    let took = done.took.unwrap_or_default();
    println!(
        "{}: checked {}, read {} in {}, {} on average; {} already checked",
        job.drive.drive.label,
        text::files(done.checked),
        text::bytes(done.bytes_read),
        text::duration(took),
        text::speed(done.bytes_read, took),
        text::count(job.work.skipped)
    );
    if let Some(why) = &done.stopped {
        let settled = done.checked + done.failed.len() as u64;
        let left = job.work.to_read.len() as u64 - settled;
        println!("  STOPPED with {} not read: {why}", text::files(left));
    }
}

fn print_disagreements(when: &str, found: &[&Disagreement], labels: &BTreeMap<DriveId, String>) {
    if found.is_empty() {
        return;
    }
    let count = text::files(found.len() as u64);
    println!("\nFULL HASHES DISAGREE, {when}: {count}");
    for d in found {
        for line in disagreement_lines(d, labels) {
            println!("{line}");
        }
    }
}

fn disagreement_lines(d: &Disagreement, labels: &BTreeMap<DriveId, String>) -> Vec<String> {
    let mut lines = vec![format!("  file {}", d.file)];
    for (hash, checks) in d.by_hash() {
        lines.push(format!("    {hash}"));
        lines.extend(checks.iter().map(|c| {
            format!(
                "      {}: {}, run of {}",
                label(labels, &c.location.drive),
                c.location.path,
                c.checked.at.to_minute()
            )
        }));
    }
    lines
}

fn label(labels: &BTreeMap<DriveId, String>, drive: &DriveId) -> String {
    labels
        .get(drive)
        .cloned()
        .unwrap_or_else(|| drive.to_string())
}

fn verify_report<'a>(jobs: &'a [Job], result: &'a VerifyResult) -> VerifyReport<'a> {
    let mut report = Report::new("verify", result.drives.iter().map(|d| d.checked).sum());
    report.run = (report.done > 0).then(|| result.run.to_string());
    report.skipped = jobs.iter().map(|j| j.work.skipped).sum();
    report.failed = result
        .drives
        .iter()
        .flat_map(|d| d.failed.clone())
        .collect();
    let drives = jobs.iter().zip(&result.drives).map(|(job, done)| {
        let took = done.took.unwrap_or_default();
        DriveJson {
            result: Some(DriveResultJson {
                checked: done.checked,
                agreed: done.agreed,
                disagreed: done.disagreed,
                failed_files: done.failed.len(),
                bytes_read: done.bytes_read,
                seconds: took.as_secs_f64(),
                mb_per_s: text::mb_per_s(done.bytes_read, took),
                stopped: done.stopped.as_deref(),
            }),
            ..drive_json(job)
        }
    });
    let check = |c: &Check| CheckJson {
        drive: label(&result.labels, &c.location.drive),
        drive_id: c.location.drive.to_string(),
        path: c.location.path.to_string(),
        full_hash: c.checked.hash.to_string(),
        method: c.checked.method.as_str(),
        checked_at: c.checked.at.to_string(),
    };
    VerifyReport {
        report,
        drives: drives.collect(),
        disagreements: result
            .disagreements
            .iter()
            .map(|d| DisagreementJson {
                file: d.file.to_string(),
                found_in_this_run: d.is_from(result.run),
                checks: d.checks.iter().map(check).collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests;
