//! `scan`: catalogs the files of known types in a folder of a drive (plan §5.2).

use crate::cli::progress::Progress;
use crate::cli::{now, print_json, Failure, Report};
use crate::core::drive::{Drive, DriveFolder, DrivePath};
use crate::core::location::{changes_at, FileId, Location, LocationChange, Seen, Walk};
use crate::core::media::is_companion;
use crate::core::scan::{tally, unchanged, Tally};
use crate::core::text;
use crate::io::drives::{MountedDrive, MountedDrives};
use crate::io::hash::quick_fingerprint;
use crate::io::inventory::{self, Inventory};
use crate::io::project::Project;
use crate::io::store::{Run, Store};
use anyhow::{ensure, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Fingerprint files again even if they look unchanged.
    pub redo: bool,
    pub dry_run: bool,
}

pub fn run(project: &Path, folder: &Path, options: Options, json: bool) -> Result<ExitCode> {
    let project = Project::find(project)?;
    project.settings()?;
    let mut store = project.store()?;
    ensure!(folder.is_dir(), "{} is not a folder", folder.display());
    let mounted = MountedDrives::list()?;
    let (drive, inside) = mounted.locate(folder)?;
    let target = Target {
        drive,
        folder: DriveFolder::from_path(&inside)?,
    };

    let mut progress = Progress::new();
    if options.dry_run {
        let plan = plan(&store, &target, options, &mut progress)?;
        drop(progress);
        return print_plan(&target, &plan, json);
    }
    let still_here = || drive.check_still_here();
    let done = scan(&mut store, &target, options, &still_here, &mut progress)?;
    drop(progress);
    print_result(&target, &done, json)
}

/// Catalogs a folder that stands in for a drive.
#[cfg(test)]
pub fn catalog(store: &mut Store, drive: &MountedDrive) -> Result<()> {
    let folder = DriveFolder::from_path(Path::new(""))?;
    let target = Target { drive, folder };
    let mut progress = Progress::new();
    let done = scan(
        store,
        &target,
        Options {
            redo: true,
            dry_run: false,
        },
        &|| Ok(()),
        &mut progress,
    )?;
    ensure!(done.completed, "{:?}", done.failed);
    Ok(())
}

struct Target<'a> {
    drive: &'a MountedDrive,
    folder: DriveFolder,
}

/// What there is to do, before any file is opened.
struct Plan {
    inventory: Inventory,
    /// Files taken as unchanged.
    known: BTreeMap<DrivePath, FileId>,
    /// Which files the log has at each path of this drive.
    recorded: BTreeMap<DrivePath, Vec<(FileId, u64)>>,
    /// Every current location on every drive.
    before: Vec<Location>,
}

struct Done {
    run: String,
    read: u64,
    skipped: u64,
    bytes_read: u64,
    completed: bool,
    tally: Tally,
    failed: Vec<Failure>,
    inventory: Inventory,
}

fn plan(store: &Store, target: &Target, options: Options, progress: &mut Progress) -> Result<Plan> {
    let copies = store.current_copies()?;
    let mut recorded: BTreeMap<DrivePath, Vec<(FileId, u64)>> = BTreeMap::new();
    for c in copies
        .iter()
        .filter(|c| c.location.drive == target.drive.drive.id)
    {
        recorded
            .entry(c.location.path.clone())
            .or_default()
            .push((c.location.file.clone(), c.size));
    }
    let inventory = inventory::list(&target.drive.mount, &target.folder, |found| {
        progress.listing(found)
    })?;
    let known = inventory
        .known
        .iter()
        .filter(|_| !options.redo)
        .filter_map(|f| {
            let id = unchanged(recorded.get(&f.path)?, f.size?)?;
            Some((f.path.clone(), id.clone()))
        })
        .collect();
    Ok(Plan {
        inventory,
        known,
        recorded,
        before: copies.into_iter().map(|c| c.location).collect(),
    })
}

/// `still_here` fails once the drive is gone. It is asked before every save, because what is at the
/// mount point then is no longer this drive.
fn scan(
    store: &mut Store,
    target: &Target,
    options: Options,
    still_here: &dyn Fn() -> Result<()>,
    progress: &mut Progress,
) -> Result<Done> {
    let mut run = store.start_run(now()?)?;
    let plan = plan(run.store(), target, options, progress)?;
    still_here()?;
    run.save(|w| w.record_drive(&target.drive.drive))?;
    match read_and_save(&mut run, target, plan, still_here, progress) {
        Ok(done) => Ok(done),
        Err(e) => {
            let finished = now()?;
            let noted = run
                .save(|w| w.record_stopped_scan(&target.drive.drive.id, &target.folder, finished));
            match noted {
                Ok(()) => Err(e),
                Err(also) => {
                    Err(e.context(format!("could not note that the scan stopped: {also:#}")))
                }
            }
        }
    }
}

fn read_and_save(
    run: &mut Run,
    target: &Target,
    plan: Plan,
    still_here: &dyn Fn() -> Result<()>,
    progress: &mut Progress,
) -> Result<Done> {
    let drive = &target.drive.drive.id;
    let to_read = (plan.inventory.known.len() - plan.known.len()) as u64;
    let (mut read, mut bytes_read) = (0, 0);
    let mut seen = BTreeMap::new();
    let mut changes: Vec<LocationChange> = Vec::new();
    let mut new = BTreeSet::new();
    let mut failed = Vec::new();

    progress.restart();
    for found in &plan.inventory.known {
        let path = &found.path;
        if let Some(id) = plan.known.get(path) {
            seen.insert(path.clone(), Seen::File(id.clone()));
            continue;
        }
        let absolute = target.drive.absolute(path);
        let result = quick_fingerprint(&absolute);
        still_here()?;
        let now_there = match result {
            Ok(got) => {
                let id = got.file.id.clone();
                let there = Seen::File(id.clone());
                let recorded = plan.recorded.get(path).into_iter().flatten();
                let recorded = recorded.map(|(id, _)| id.clone()).collect();
                let arrived = changes_at(drive, path, &there, &recorded);
                let is_new = run.save(|w| {
                    let is_new = w.record_file(&got.file)?;
                    w.record_locations(&arrived)?;
                    Ok(is_new)
                })?;
                if is_new {
                    new.insert(id);
                }
                changes.extend(arrived);
                read += 1;
                bytes_read += got.bytes_read;
                there
            }
            Err(e) => {
                failed.push(failure(&absolute, format!("{:#}", e.root_cause())));
                Seen::Unreadable
            }
        };
        seen.insert(path.clone(), now_there);
        progress.reading(read + failed.len() as u64, to_read, bytes_read);
    }

    still_here()?;
    let finished = now()?;
    let unread = &plan.inventory.unread;
    let completed = failed.is_empty() && unread.is_empty();
    if unread.is_empty() {
        let walk = Walk::new(drive.clone(), target.folder.clone(), seen)?;
        changes.extend(run.save(|w| w.finish_scan(&walk, finished))?);
    } else {
        // Files that seem gone may be in a folder that could not be read, so none is called missing.
        run.save(|w| w.record_stopped_scan(drive, &target.folder, finished))?;
        failed.extend(unread.iter().map(|p| failure(&p.path, p.error.clone())));
    }
    Ok(Done {
        run: run.time().to_string(),
        read,
        skipped: plan.known.len() as u64,
        bytes_read,
        completed,
        tally: tally(&plan.before, &changes, &new),
        failed,
        inventory: plan.inventory,
    })
}

fn failure(path: &Path, error: String) -> Failure {
    Failure {
        file: None,
        path: path.display().to_string(),
        error,
    }
}

#[derive(Serialize)]
struct ScanReport<'a> {
    #[serde(flatten)]
    report: Report,
    drive: &'a str,
    drive_id: &'a str,
    /// From the top of the drive; empty for all of it.
    folder: &'a str,
    /// Files of known types, companion files included.
    known_files: usize,
    companion_files: usize,
    #[serde(flatten)]
    result: Option<ResultJson>,
    /// Files of any other type, by extension.
    left_out: &'a BTreeMap<String, u64>,
    apple_double: u64,
    links: u64,
    other_drives: Vec<String>,
}

#[derive(Serialize)]
struct ResultJson {
    completed: bool,
    bytes_read: u64,
    new: u64,
    moved: u64,
    copied: u64,
    returned: u64,
    missing: u64,
    nowhere: u64,
}

fn scan_report<'a>(
    target: &'a Target,
    inventory: &'a Inventory,
    report: Report,
    result: Option<ResultJson>,
) -> ScanReport<'a> {
    let Drive { id, label, .. } = &target.drive.drive;
    ScanReport {
        report,
        drive: label,
        drive_id: id.as_str(),
        folder: target.folder.as_str(),
        known_files: inventory.known.len(),
        companion_files: companions(inventory),
        result,
        left_out: &inventory.other,
        apple_double: inventory.apple_double,
        links: inventory.links,
        other_drives: inventory
            .other_drives
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
    }
}

fn print_plan(target: &Target, plan: &Plan, json: bool) -> Result<ExitCode> {
    let to_read = plan.inventory.known.len() - plan.known.len();
    if json {
        let mut report = Report::new("scan", 0);
        report.skipped = plan.known.len() as u64;
        let problems = &plan.inventory.unread;
        report.failed = problems
            .iter()
            .map(|p| failure(&p.path, p.error.clone()))
            .collect();
        print_json(&scan_report(target, &plan.inventory, report, None))?;
    } else {
        println!("{}", heading(target, &plan.inventory));
        println!(
            "  would read {}; {} already known",
            text::files(to_read as u64),
            text::count(plan.known.len() as u64)
        );
        print_left_out(&plan.inventory);
        for p in &plan.inventory.unread {
            println!("  cannot be read: {}: {}", p.path.display(), p.error);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_result(target: &Target, done: &Done, json: bool) -> Result<ExitCode> {
    let t = &done.tally;
    let code = if done.failed.is_empty() { 0 } else { 1 };
    if json {
        let mut report = Report::new("scan", done.read);
        report.run = Some(done.run.clone());
        report.skipped = done.skipped;
        report.failed.clone_from(&done.failed);
        let result = ResultJson {
            completed: done.completed,
            bytes_read: done.bytes_read,
            new: t.new,
            moved: t.moved,
            copied: t.copied,
            returned: t.returned,
            missing: t.missing,
            nowhere: t.nowhere,
        };
        print_json(&scan_report(target, &done.inventory, report, Some(result)))?;
        return Ok(ExitCode::from(code));
    }

    println!("{}", heading(target, &done.inventory));
    println!(
        "  read {} ({}); {} already known",
        text::files(done.read),
        text::bytes(done.bytes_read),
        text::count(done.skipped)
    );
    println!(
        "  {} new, {} moved, {} more copies, {} back again, {} gone from here",
        text::count(t.new),
        text::count(t.moved),
        text::count(t.copied),
        text::count(t.returned),
        text::count(t.missing)
    );
    if t.nowhere > 0 {
        println!(
            "  {} now on no scanned drive at all",
            text::files(t.nowhere)
        );
    }
    print_left_out(&done.inventory);
    if !done.failed.is_empty() {
        println!("could not be read:");
        for f in &done.failed {
            println!("  {}: {}", f.path, f.error);
        }
    }
    if done.completed {
        println!("scan complete");
    } else if done.inventory.unread.is_empty() {
        println!("scan NOT complete: some files could not be read");
    } else {
        println!(
            "scan NOT complete: some folders could not be read, so nothing was marked missing"
        );
    }
    Ok(ExitCode::from(code))
}

fn heading(target: &Target, inventory: &Inventory) -> String {
    let place = match target.folder.as_str() {
        "" => "whole drive".to_string(),
        folder => folder.to_string(),
    };
    let companions = companions(inventory);
    format!(
        "{} ({place}): {} of video and audio, {} companion files",
        target.drive.drive.label,
        text::files((inventory.known.len() - companions) as u64),
        text::count(companions as u64)
    )
}

fn companions(inventory: &Inventory) -> usize {
    let names = inventory.known.iter().map(|f| f.path.name());
    names.filter(|name| is_companion(name)).count()
}

fn print_left_out(inventory: &Inventory) {
    let mut kinds: Vec<(&String, &u64)> = inventory.other.iter().collect();
    kinds.sort_by_key(|(name, n)| (std::cmp::Reverse(**n), *name));
    let mut parts: Vec<String> = kinds
        .iter()
        .map(|(name, n)| match name.as_str() {
            "" => format!("{} with no extension", text::count(**n)),
            name => format!("{} {name}", text::count(**n)),
        })
        .collect();
    if inventory.apple_double > 0 {
        parts.push(format!("{} ._", text::count(inventory.apple_double)));
    }
    if inventory.links > 0 {
        parts.push(format!("{} links", text::count(inventory.links)));
    }
    if !parts.is_empty() {
        println!("  left out, other types: {}", parts.join(", "));
    }
    for other in &inventory.other_drives {
        println!("  left out, another drive: {}", other.display());
    }
}

#[cfg(test)]
mod tests;
