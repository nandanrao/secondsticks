//! Carries out approved steps and saves each one (plan §2.4). It knows nothing about backups.
//!
//! This thread renames, saves and decides what starts next. Each copy has a thread of its own.

use crate::core::copies::{CheckMethod, Total};
use crate::core::drive::{DriveId, DrivePath};
use crate::core::location::{FileRecord, Location, LocationChange, Presence};
use crate::core::reconcile::Copy;
use crate::core::schedule::{next_copies, Waiting};
use crate::core::steps::{Move, Step};
use crate::core::tree::Place;
use crate::io::actions::{self, CopyEnd, CopyJob, RenameEnd, Stage, Watch};
use crate::io::disk::{SourceDisk, TargetDisk};
use crate::io::store::Run;
use anyhow::{anyhow, Context, Result};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

const NOT_KNOWN: &str = "it is not where this plan says, going by a later scan; make a new plan";
const LOOK_EVERY: Duration = Duration::from_millis(200);

/// The drives that are plugged in. A step that needs another one waits.
#[derive(Default)]
pub struct Disks {
    pub sources: BTreeMap<DriveId, SourceDisk>,
    pub targets: BTreeMap<DriveId, TargetDisk>,
    /// How many copies may use each drive at once.
    pub limits: BTreeMap<DriveId, usize>,
    /// Bytes to leave free on each target.
    pub reserves: BTreeMap<DriveId, u64>,
}

/// What to tell and ask outside while running.
pub struct Outside<'a> {
    pub stop: &'a AtomicBool,
    pub at: &'a (dyn Fn(Stage) -> Result<()> + Sync),
    pub show: &'a mut dyn FnMut(News),
}

pub enum News<'a> {
    Failed(&'a Failed),
    /// A few times a second. Every byte of a copy counts twice: when it is written, and when it is read
    /// back.
    Progress {
        steps_done: u64,
        bytes_moved: u64,
    },
}

#[derive(Debug)]
pub struct Failed {
    pub step: Step,
    pub error: String,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub renamed: u64,
    pub copied: Total,
    /// Done before by something that was not saved, so not read in full.
    pub already_there: u64,
    pub failed: Vec<Failed>,
    /// Steps whose drives are not plugged in, or no longer.
    pub waiting: Vec<Step>,
    /// Steps not done because the run was stopped.
    pub not_reached: u64,
    /// Copies that are whole, but lack a date or an attribute.
    pub notes: Vec<(Place, String)>,
}

impl Outcome {
    fn steps_done(&self) -> u64 {
        self.renamed + self.copied.files + self.already_there + self.failed.len() as u64
    }

    fn fail(&mut self, step: Step, error: &anyhow::Error, outside: &mut Outside) {
        let failed = Failed {
            step,
            error: format!("{error:#}"),
        };
        (outside.show)(News::Failed(&failed));
        self.failed.push(failed);
    }
}

/// Renames come first, in the order given. Fails only if something cannot be saved in the database;
/// everything else is in the outcome.
pub fn run(
    saves: &mut Run,
    disks: &Disks,
    steps: &[Step],
    outside: &mut Outside,
) -> Result<Outcome> {
    let mut outcome = Outcome::default();
    let mut copies = Vec::new();
    for step in steps {
        let m = match step {
            Step::Copy(copy) => {
                copies.push(copy);
                continue;
            }
            Step::Park(m) | Step::Rename(m) => m,
        };
        if outside.stop.load(Ordering::Relaxed) {
            outcome.not_reached += 1;
            continue;
        }
        // Asked each time, so that a drive that was pulled out leaves its steps waiting.
        let target = disks.targets.get(&m.drive);
        let Some(target) = target.filter(|t| t.as_source().check().is_ok()) else {
            outcome.waiting.push(step.clone());
            continue;
        };
        match is_known(saves, &m.file, &m.from())? {
            true => rename(saves, target, m, &mut outcome, outside)?,
            false => outcome.fail(step.clone(), &anyhow!(NOT_KNOWN), outside),
        }
        (outside.show)(News::Progress {
            steps_done: outcome.steps_done(),
            bytes_moved: 0,
        });
    }
    copy_all(saves, disks, &copies, outcome, outside)
}

fn rename(
    saves: &mut Run,
    target: &TargetDisk,
    m: &Move,
    outcome: &mut Outcome,
    outside: &mut Outside,
) -> Result<()> {
    let watch = Watch {
        stop: outside.stop,
        moved: &|_| (),
        at: outside.at,
    };
    let unsaved = || format!("{:?} was renamed, but that could not be saved", m.from);
    let from = location(&m.file, &m.from());
    match actions::rename(target, m, watch) {
        Ok(RenameEnd::Done(to)) => {
            let saved = saves.save(|w| w.record_rename(&from, &to));
            saved.with_context(unsaved)?;
            outcome.renamed += 1;
            (outside.at)(Stage::Recorded)
        }
        Ok(RenameEnd::AlreadyThere(path)) => {
            let to = Location {
                path,
                ..from.clone()
            };
            let changes = [(from, Presence::Missing), (to, Presence::Here)];
            let changes = changes.map(|(location, presence)| LocationChange { location, presence });
            let saved = saves.save(|w| w.record_locations(&changes));
            saved.with_context(unsaved)?;
            outcome.already_there += 1;
            Ok(())
        }
        Err(e) => {
            outcome.fail(Step::Rename(m.clone()), &e, outside);
            Ok(())
        }
    }
}

/// Whether the catalog has the file at a place. What is not there cannot be saved as moved or read.
fn is_known(saves: &Run, file: &FileRecord, at: &Place) -> Result<bool> {
    saves.store().is_at(&location(file, at))
}

fn location(file: &FileRecord, at: &Place) -> Location {
    Location {
        file: file.id.clone(),
        drive: at.drive.clone(),
        path: at.path.clone(),
    }
}

/// Makes the threads of the copies stop when the one that started them does, even if it fails.
struct StopWhenDropped<'a>(&'a AtomicBool);

impl Drop for StopWhenDropped<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn copy_all(
    saves: &mut Run,
    disks: &Disks,
    copies: &[&Copy],
    mut outcome: Outcome,
    outside: &mut Outside,
) -> Result<Outcome> {
    let mut froms: Vec<&Place> = Vec::new();
    let mut waiting: Vec<Waiting> = Vec::new();
    for (job, copy) in copies.iter().enumerate() {
        let from = copy.sources.first();
        let from = from.with_context(|| format!("no source for {}: this is a bug", copy.to))?;
        froms.push(from);
        waiting.push(Waiting {
            job,
            source: from.drive.clone(),
            target: copy.to.drive.clone(),
        });
    }
    let mut running: Vec<(usize, [DriveId; 2])> = Vec::new();
    let moved = AtomicU64::new(0);
    // Also set when saving fails, which is not the person's wish to stop.
    let give_up = AtomicBool::new(false);
    let at = outside.at;

    std::thread::scope(|scope| -> Result<()> {
        let _give_up = StopWhenDropped(&give_up);
        let (ended, results) = mpsc::channel::<(usize, Result<CopyEnd>)>();
        loop {
            if outside.stop.load(Ordering::Relaxed) {
                give_up.store(true, Ordering::Relaxed);
            } else {
                let in_use: Vec<_> = running.iter().map(|(_, drives)| drives.clone()).collect();
                let starts = next_copies(&waiting, &in_use, &disks.limits);
                waiting.retain(|w| !starts.contains(w));
                for w in starts {
                    let (copy, from) = (copies[w.job], froms[w.job]);
                    let Some((source, target)) = plugged_in(disks, &w) else {
                        outcome.waiting.push(Step::Copy(copy.clone()));
                        continue;
                    };
                    if !is_known(saves, &copy.file, from)? {
                        let step = Step::Copy(copy.clone());
                        outcome.fail(step, &anyhow!(NOT_KNOWN), outside);
                        continue;
                    }
                    let earlier = saves.store().full_hashes(&copy.file.id)?;
                    let reserve = disks.reserves.get(&w.target).copied().unwrap_or(0);
                    let (job, moved, give_up) = (w.job, &moved, &give_up);
                    let ended = ended.clone();
                    running.push((job, [w.source, w.target]));
                    scope.spawn(move || {
                        let work = CopyJob {
                            file: &copy.file,
                            source,
                            from: &from.path,
                            target,
                            to: &copy.to,
                            reserve,
                            earlier: &earlier,
                        };
                        let count = |bytes| {
                            moved.fetch_add(bytes, Ordering::Relaxed);
                        };
                        let watch = Watch {
                            stop: give_up,
                            moved: &count,
                            at,
                        };
                        // Nobody listens any more only if saving failed, which is reported there.
                        let _ = ended.send((job, actions::copy(&work, watch)));
                    });
                }
            }
            if running.is_empty() && (waiting.is_empty() || give_up.load(Ordering::Relaxed)) {
                break;
            }
            match results.recv_timeout(LOOK_EVERY) {
                Ok((job, Err(_))) if give_up.load(Ordering::Relaxed) => {
                    running.retain(|(other, _)| *other != job);
                    outcome.not_reached += 1;
                }
                Ok((job, result)) => {
                    running.retain(|(other, _)| *other != job);
                    let (copy, from) = (copies[job], froms[job]);
                    finish(saves, copy, from, result, &mut outcome, outside)?;
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            }
            (outside.show)(News::Progress {
                steps_done: outcome.steps_done(),
                bytes_moved: moved.load(Ordering::Relaxed),
            });
        }
        Ok(())
    })?;
    outcome.not_reached += waiting.len() as u64;
    Ok(outcome)
}

fn plugged_in<'a>(disks: &'a Disks, w: &Waiting) -> Option<(&'a SourceDisk, &'a TargetDisk)> {
    let source = disks.sources.get(&w.source)?;
    let target = disks.targets.get(&w.target)?;
    let here = source.check().is_ok() && target.as_source().check().is_ok();
    here.then_some((source, target))
}

/// Saves how one copy ended.
fn finish(
    saves: &mut Run,
    copy: &Copy,
    from: &Place,
    result: Result<CopyEnd>,
    outcome: &mut Outcome,
    outside: &mut Outside,
) -> Result<()> {
    let unsaved = || format!("{} was copied, but that could not be saved", copy.to);
    let step = || Step::Copy(copy.clone());
    let now_at = |path: DrivePath| LocationChange {
        location: Location {
            path,
            ..location(&copy.file, &copy.to)
        },
        presence: Presence::Here,
    };
    match result {
        Ok(CopyEnd::Done { hash, path, notes }) => {
            let there = now_at(path);
            let saved = saves.save(|w| {
                w.record_locations(std::slice::from_ref(&there))?;
                let original = location(&copy.file, from);
                w.record_check(&original, &hash, CheckMethod::CopySource)?;
                w.record_check(&there.location, &hash, CheckMethod::CopyReadback)
            });
            saved.with_context(unsaved)?;
            outcome.copied.add(copy.file.size);
            let notes = notes.into_iter().map(|n| (copy.to.clone(), n));
            outcome.notes.extend(notes);
            (outside.at)(Stage::Recorded)?;
        }
        Ok(CopyEnd::AlreadyThere(path)) => {
            let saved = saves.save(|w| w.record_locations(&[now_at(path)]));
            saved.with_context(unsaved)?;
            outcome.already_there += 1;
        }
        Ok(CopyEnd::ReadBackDiffers(why)) => outcome.fail(step(), &anyhow!(why), outside),
        Err(e) => outcome.fail(step(), &e, outside),
    }
    Ok(())
}
