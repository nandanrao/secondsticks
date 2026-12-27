//! `apply`: does what a plan file says, and nothing else (plan §5.18). The only command that changes a
//! drive.

use crate::cli::plan::total_rows;
use crate::cli::progress::Progress;
use crate::cli::{now, print_json, table_lines, Failure, Report};
use crate::core::copies::Total;
use crate::core::drive::{DriveFolder, DriveId, DrivePath, DriveRole};
use crate::core::location::FileId;
use crate::core::names::{folders, is_parked, place_key, NameKey};
use crate::core::partial::partial_name;
use crate::core::plan_file::{not_done, totals, DriveNames, PlanFile};
use crate::core::schedule::limit;
use crate::core::steps::{check, DriveFacts, Problem, Step};
use crate::core::text;
use crate::core::tree::Place;
use crate::io::actions::Stage;
use crate::io::awake::Awake;
use crate::io::disk::{SourceDisk, TargetDisk};
use crate::io::drives::{is_solid_state, MountedDrive, MountedDrives};
use crate::io::interrupt;
use crate::io::project::Project;
use crate::io::runner::{self, Disks, Failed, News, Outcome, Outside};
use crate::io::store::Store;
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// Kept free on a target: a full disk is slow, and macOS needs some room itself.
const MOST_RESERVED: u64 = 10_000_000_000;

pub fn run(project: &Path, file: &Path, yes: bool, json: bool) -> Result<ExitCode> {
    let project = Project::find(project)?;
    project.settings()?;
    let text = std::fs::read_to_string(file);
    let text = text.with_context(|| format!("reading {}", file.display()))?;
    let plan = PlanFile::parse(&text).with_context(|| format!("in {}", file.display()))?;
    let mut store = project.store()?;
    let asked = |text: &str| yes || ask(text);
    let done = apply(
        &mut store,
        &plan,
        &MountedDrives::list()?,
        &Hardware::real(),
        &asked,
    )?;
    let Some(done) = done else {
        eprintln!("Nothing was changed.");
        return Ok(ExitCode::from(2));
    };
    match json {
        true => print_json(&report(&done, plan.names()))?,
        false => print(&done, plan.names()),
    }
    Ok(ExitCode::from(u8::from(!done.is_complete())))
}

fn ask(text: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        eprintln!("{text}\nNobody is here to ask. Once a person has approved this, add --yes.");
        return false;
    }
    eprint!("{text}\nType yes to start: ");
    let mut answer = String::new();
    let _ = std::io::stderr().flush();
    std::io::stdin().read_line(&mut answer).is_ok() && answer.trim() == "yes"
}

/// How drives are reached. Tests put folders in their place, and disturb runs.
pub struct Hardware {
    source: fn(&MountedDrive) -> Result<SourceDisk>,
    target: fn(&MountedDrive, Option<DriveRole>) -> Result<TargetDisk>,
    solid_state: fn(&Path) -> Result<Option<bool>>,
    stop: Box<dyn Fn() -> Result<&'static AtomicBool>>,
    at: Box<dyn Fn(Stage) -> Result<()> + Sync>,
}

impl Hardware {
    fn real() -> Self {
        Self {
            source: SourceDisk::open,
            target: TargetDisk::open,
            solid_state: is_solid_state,
            stop: Box::new(interrupt::watch),
            at: Box::new(|_| Ok(())),
        }
    }
}

struct Done {
    run: String,
    took: Duration,
    /// Steps that were done before this run.
    before: u64,
    outcome: Outcome,
}

impl Done {
    fn is_complete(&self) -> bool {
        let o = &self.outcome;
        o.failed.is_empty() && o.waiting.is_empty() && o.not_reached == 0
    }
}

/// Returns `None` if the person did not say yes.
fn apply(
    store: &mut Store,
    plan: &PlanFile,
    mounted: &MountedDrives,
    hardware: &Hardware,
    approved: &dyn Fn(&str) -> bool,
) -> Result<Option<Done>> {
    ensure!(
        plan.can_be_applied(),
        "this plan has {} conflicts and {} leftovers, so it cannot be applied. Solve them and make a new plan",
        plan.conflicts.len(),
        plan.leftovers.len()
    );
    let all = plan.steps()?;
    let count = all.len();
    // From here on no other command can change the catalog, or touch the same unfinished copies.
    let mut saves = store.start_run(now()?)?;
    let disks = open_disks(saves.store(), &all, mounted, hardware)?;
    let steps = left(saves.store(), &disks, all)?;
    let before = (count - steps.len()) as u64;
    let done = |outcome, run, took| {
        Some(Done {
            run,
            took,
            before,
            outcome,
        })
    };
    if steps.is_empty() {
        return Ok(done(Outcome::default(), String::new(), Duration::ZERO));
    }
    check_targets(&disks, &steps, plan.names())?;
    if !approved(&question(plan, &disks, &steps, before)) {
        return Ok(None);
    }

    let _awake = Awake::hold()?;
    let stop = (hardware.stop)()?;
    let started = Instant::now();
    let mut progress = Progress::new();
    let bytes = 2 * copied(&steps);
    let mut show = |news: News| match news {
        News::Failed(f) => progress.note(&format!("FAILED: {}", failure(f, plan.names()))),
        News::Progress {
            steps_done,
            bytes_moved,
        } => progress.drives(|| {
            let took = started.elapsed();
            let left = text::time_left(bytes_moved, bytes, took)
                .map(|t| format!(", about {} left", text::duration(t)));
            vec![format!(
                "{} of {} actions, {} of {} written and read back, {}{}",
                text::count(steps_done),
                text::count(steps.len() as u64),
                text::bytes(bytes_moved / 2),
                text::bytes(bytes / 2),
                text::speed(bytes_moved, took),
                left.unwrap_or_default()
            )]
        }),
    };
    let mut outside = Outside {
        stop,
        at: &*hardware.at,
        show: &mut show,
    };
    let outcome = runner::run(&mut saves, &disks, &steps, &mut outside)?;
    Ok(done(outcome, saves.time().to_string(), started.elapsed()))
}

fn copied(steps: &[Step]) -> u64 {
    let sizes = steps.iter().map(|s| match s {
        Step::Copy(c) => c.file.size,
        Step::Park(_) | Step::Rename(_) => 0,
    });
    sizes.sum()
}

/// Opens every drive in the plan that is plugged in.
fn open_disks(
    store: &Store,
    steps: &[Step],
    mounted: &MountedDrives,
    hardware: &Hardware,
) -> Result<Disks> {
    let known = store.drives()?;
    let mut disks = Disks::default();
    let targets: BTreeSet<&DriveId> = steps.iter().map(Step::target).collect();
    let sources = steps.iter().filter_map(|s| match s {
        Step::Copy(c) => c.sources.first().map(|from| &from.drive),
        Step::Park(_) | Step::Rename(_) => None,
    });
    for id in sources.collect::<BTreeSet<_>>() {
        if let Some(drive) = mounted.find(id)? {
            let limit = limit((hardware.solid_state)(&drive.mount)?);
            disks.limits.insert(id.clone(), limit);
            let disk = (hardware.source)(drive)?;
            disks.sources.insert(id.clone(), disk);
        }
    }
    for id in targets {
        if let Some(drive) = mounted.find(id)? {
            let limit = limit((hardware.solid_state)(&drive.mount)?);
            disks.limits.insert(id.clone(), limit);
            let reserve = (drive.drive.capacity / 100).min(MOST_RESERVED);
            disks.reserves.insert(id.clone(), reserve);
            let role = known.iter().find(|d| d.drive.id == *id);
            let disk = (hardware.target)(drive, role.and_then(|d| d.role))?;
            disks.targets.insert(id.clone(), disk);
        }
    }
    Ok(disks)
}

/// The steps still to do, going by the catalog and, for targets that are plugged in, by what is there.
fn left(store: &Store, disks: &Disks, steps: Vec<Step>) -> Result<Vec<Step>> {
    let spot = |file: &FileId, at: &Place| (file.clone(), at.drive.clone(), place_key(&at.path));
    let locations = store.current_locations()?.into_iter();
    let known: BTreeSet<_> = locations
        .map(|l| {
            let at = Place {
                drive: l.drive,
                path: l.path,
            };
            spot(&l.file, &at)
        })
        .collect();
    Ok(not_done(steps, |place, file| {
        let is_known = known.contains(&spot(&file.id, place));
        // A parked file may have been taken on already by a run that was killed before saving that. It
        // was still parked, and the step that takes it on finds it.
        if is_known && is_parked(place.path.name()) {
            return true;
        }
        is_known
            && disks.targets.get(&place.drive).map_or(true, |target| {
                let there = target.look(place.path.as_str());
                matches!(there, Ok(Some(e)) if e.is_file && e.size == file.size)
            })
    }))
}

/// Fails if a target has no room, or something is in the way that no step moves.
fn check_targets(disks: &Disks, steps: &[Step], names: &DriveNames) -> Result<()> {
    let mut problems = Vec::new();
    for (id, target) in &disks.targets {
        let own: Vec<Step> = steps.iter().filter(|s| s.target() == id).cloned().collect();
        let reserve = disks.reserves.get(id).copied().unwrap_or(0);
        problems.extend(check(&own, &[facts(target, id, &own, reserve)?]));
    }
    if problems.is_empty() {
        return Ok(());
    }
    let lines: Vec<String> = problems.iter().map(|p| problem(p, names)).collect();
    bail!("nothing was changed, because:\n  {}", lines.join("\n  "))
}

/// Looks at the drive, but only at the places these steps need.
fn facts(target: &TargetDisk, id: &DriveId, steps: &[Step], reserve: u64) -> Result<DriveFacts> {
    let mut facts = DriveFacts {
        drive: id.clone(),
        free: target.free()?,
        reserve,
        other_files: Vec::new(),
        folders: Vec::new(),
    };
    let leaving: BTreeSet<NameKey> = steps
        .iter()
        .filter_map(|s| match s {
            Step::Park(m) | Step::Rename(m) => Some(NameKey::new(m.from.as_str())),
            Step::Copy(_) => None,
        })
        .collect();
    let mut looked = BTreeSet::new();
    for step in steps {
        let (_, to) = step.destination();
        for above in folders(to.as_str()).filter(|f| looked.insert(f.to_string())) {
            let there = target.look(above)?;
            if there.is_some_and(|e| !e.is_folder) && !leaving.contains(&NameKey::new(above)) {
                facts.other_files.push(DrivePath::new(above)?);
            }
        }
        let size = match step {
            Step::Copy(c) => {
                // An unfinished copy makes room when it is started again.
                let partial = partial_name(&c.to);
                let partial = match to.folder() {
                    "" => partial,
                    folder => format!("{folder}/{partial}"),
                };
                facts.free += target.look(&partial)?.map_or(0, |e| e.size);
                c.file.size
            }
            Step::Park(m) | Step::Rename(m) => m.file.size,
        };
        match target.look(to.as_str())? {
            Some(e) if e.is_folder => facts.folders.push(DriveFolder::new(to.as_str())?),
            // Of the same size it may be the file itself, which is looked into when its turn comes.
            Some(e) if !(e.is_file && e.size == size) => {
                if !leaving.contains(&NameKey::new(to.as_str())) {
                    facts.other_files.push(to.clone());
                }
            }
            Some(_) | None => {}
        }
    }
    Ok(facts)
}

fn problem(p: &Problem, names: &DriveNames) -> String {
    match p {
        Problem::NoFacts { drive } => format!("nothing is known about {}", names.name(drive)),
        Problem::NoSpace {
            drive,
            needed,
            free,
            reserve,
        } => format!(
            "there is not enough space on {}: it needs {}, and {} is free, of which {} is to be kept free",
            names.name(drive),
            text::bytes(*needed),
            text::bytes(*free),
            text::bytes(*reserve)
        ),
        Problem::Held { to, by } => format!(
            "{}:{by} is in the way of {}. Scan the drive again and make a new plan",
            names.name(&to.drive),
            names.show(to)
        ),
        Problem::FolderThere { to, .. } => {
            format!("a folder is where a file should go: {}", names.show(to))
        }
    }
}

fn question(plan: &PlanFile, disks: &Disks, steps: &[Step], before: u64) -> String {
    let mut lines = vec![format!("To do for the backup {:?}:", plan.backup)];
    lines.extend(plan.folders.iter().map(|f| format!("  {f}")));
    lines.extend(table_lines(&total_rows(&totals(steps)), &[1, 2]));
    if before > 0 {
        lines.push(format!("  done already: {} actions", text::count(before)));
    }
    let names = plan.names();
    let needs = steps.iter().flat_map(|s| match s {
        Step::Park(m) | Step::Rename(m) => [Some((&m.drive, false)), None],
        Step::Copy(c) => [
            Some((&c.to.drive, false)),
            c.sources.first().map(|from| (&from.drive, true)),
        ],
    });
    let missing = needs.flatten().filter(|(id, is_source)| match is_source {
        true => !disks.sources.contains_key(*id),
        false => !disks.targets.contains_key(*id),
    });
    let missing: BTreeSet<&str> = missing.map(|(id, _)| names.name(id)).collect();
    lines.extend(
        missing
            .iter()
            .map(|d| format!("  {d} is not plugged in, so its part will wait")),
    );
    if steps.iter().any(|s| !matches!(s, Step::Copy(_))) {
        lines.push("WARNING: files already on the target will be moved or renamed.".into());
    }
    lines.join("\n")
}

fn describe(step: &Step, names: &DriveNames) -> String {
    match step {
        Step::Park(m) | Step::Rename(m) => format!("{} -> {}", names.show(&m.from()), m.to),
        Step::Copy(c) => {
            let from = c.sources.first().map(|from| names.show(from));
            format!("{} -> {}", from.unwrap_or_default(), names.show(&c.to))
        }
    }
}

fn failure(f: &Failed, names: &DriveNames) -> String {
    format!("{}: {}", describe(&f.step, names), f.error)
}

/// The steps that wait, by the drives each kind of step needs.
fn waiting(steps: &[Step], names: &DriveNames) -> BTreeMap<String, Total> {
    let mut out: BTreeMap<String, Total> = BTreeMap::new();
    for step in steps {
        let (needs, size) = match step {
            Step::Park(m) | Step::Rename(m) => (names.name(&m.drive).to_string(), m.file.size),
            Step::Copy(c) => {
                let from = c.sources.first().map_or("", |from| names.name(&from.drive));
                let to = names.name(&c.to.drive);
                (format!("{from} and {to}"), c.file.size)
            }
        };
        out.entry(needs).or_default().add(size);
    }
    out
}

fn print(d: &Done, names: &DriveNames) {
    let o = &d.outcome;
    if d.before > 0 {
        println!("done before: {} actions", text::count(d.before));
    }
    println!(
        "renamed {}; copied and read back {}, {}",
        text::files(o.renamed),
        text::files(o.copied.files),
        text::bytes(o.copied.bytes)
    );
    if o.copied.bytes > 0 {
        let pace = text::speed(2 * o.copied.bytes, d.took);
        println!("took {}, {pace} counting both", text::duration(d.took));
    }
    if o.already_there > 0 {
        println!(
            "{} found in place, going by samples; `secondsticks verify` reads them in full",
            text::files(o.already_there)
        );
    }
    for (place, note) in &o.notes {
        println!("note: {}: {note}", names.show(place));
    }
    for (needs, total) in waiting(&o.waiting, names) {
        println!(
            "WAITING until {needs} are plugged in: {}, {}",
            text::files(total.files),
            text::bytes(total.bytes)
        );
    }
    if !o.failed.is_empty() {
        println!("FAILED: {}", o.failed.len());
    }
    for f in &o.failed {
        println!("  {}", failure(f, names));
    }
    if o.not_reached > 0 {
        println!("stopped with {} actions left", text::count(o.not_reached));
    }
    match d.is_complete() {
        true => println!("Everything in the plan is done."),
        false => println!("NOT COMPLETE. What was done is saved; run it again to carry on."),
    }
}

#[derive(Serialize)]
struct ApplyReport {
    #[serde(flatten)]
    report: Report,
    complete: bool,
    renamed: u64,
    copied: Total,
    already_there: u64,
    waiting: Vec<String>,
    not_reached: u64,
    seconds: f64,
    notes: Vec<String>,
}

fn report(d: &Done, names: &DriveNames) -> ApplyReport {
    let o = &d.outcome;
    let done = o.renamed + o.copied.files + o.already_there;
    let mut report = Report::new("apply", done);
    report.run = (done > 0).then(|| d.run.clone());
    report.skipped = d.before;
    let failed = o.failed.iter().map(|f| {
        let file = match &f.step {
            Step::Park(m) | Step::Rename(m) => &m.file,
            Step::Copy(c) => &c.file,
        };
        Failure {
            file: Some(file.id.to_string()),
            path: describe(&f.step, names),
            error: f.error.clone(),
        }
    });
    report.failed = failed.collect();
    let notes = o.notes.iter();
    ApplyReport {
        report,
        complete: d.is_complete(),
        renamed: o.renamed,
        copied: o.copied,
        already_there: o.already_there,
        waiting: o.waiting.iter().map(|s| describe(s, names)).collect(),
        not_reached: o.not_reached,
        seconds: d.took.as_secs_f64(),
        notes: notes
            .map(|(at, n)| format!("{}: {n}", names.show(at)))
            .collect(),
    }
}

#[cfg(test)]
mod tests;
