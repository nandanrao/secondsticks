//! `plan`: compares the catalog with a backup from the settings, and writes down what would make them
//! match (plan §5.17). It looks at no drive.

use crate::cli::{print_json, print_table, Report};
use crate::core::backup::{leftovers, request, Layout, Spot};
use crate::core::copies::Total;
use crate::core::drive::last_scanned;
use crate::core::ignore::IgnoreList;
use crate::core::plan_file::{totals, DriveNames, Header, Kind, PlanFile};
use crate::core::reconcile::{compare, Conflict};
use crate::core::run::RunTime;
use crate::core::settings::Settings;
use crate::core::steps::{in_any_order, order};
use crate::core::text;
use crate::core::tree::{Item, Place};
use crate::io::project::Project;
use crate::io::store::Store;
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// How many leftovers of one folder to print. The plan file has them all.
const NAMES_SHOWN: usize = 20;

pub fn run(project: &Path, name: &str, json: bool) -> Result<ExitCode> {
    let project = Project::find(project)?;
    let planned = plan(&project.store()?, &project.settings()?, name)?;
    let path = save(&project.out(), &planned.file)?;
    match json {
        true => print_json(&report(&planned, &path))?,
        false => print(&planned, &path),
    }
    let fine = planned.file.can_be_applied();
    Ok(ExitCode::from(if fine { 0 } else { 2 }))
}

pub struct Planned {
    pub file: PlanFile,
    folders: Vec<ScannedPair>,
    pub in_place: Total,
    pub totals: BTreeMap<Kind, Total>,
    leftovers: Vec<Item>,
}

#[derive(Debug, Serialize)]
struct ScannedPair {
    from: String,
    from_scanned: String,
    to: String,
    to_scanned: String,
}

pub fn plan(store: &Store, settings: &Settings, name: &str) -> Result<Planned> {
    let backup = settings.backups.get(name).with_context(|| {
        let names: Vec<&str> = settings.backups.keys().map(String::as_str).collect();
        format!(
            "the settings have no backup {name:?}, only: {}",
            names.join(", ")
        )
    })?;
    let drives = store.drives()?;
    let names = DriveNames::new(&drives);
    let layout = Layout::new(backup, &drives).with_context(|| format!("in the backup {name:?}"))?;
    let ignore = IgnoreList::new(&settings.ignore, &drives)?;
    let folders = check_scans(store, &layout, &names)?;

    let request = request(&layout, &store.current_copies()?, &ignore)?;
    let disagreeing = store.full_hash_conflicts()?.into_iter();
    let disagreeing = disagreeing.map(|c| c.location.file).collect();
    let plan = compare(&request.current, &request.wanted, &disagreeing);
    let steps = match plan.conflicts.is_empty() {
        true => order(&plan)?,
        false => in_any_order(&plan),
    };
    let clashes = request.clashes.iter().map(|c| {
        format!(
            "{} and {} are different files, and both would go to {}",
            names.show(&c.first),
            names.show(&c.second),
            names.show(&c.to)
        )
    });
    let others = plan.conflicts.iter();
    let others = others.map(|c| conflict(c, &names, &request.origins));
    let conflicts = clashes.chain(others).collect();
    let leftovers = leftovers(&plan, &ignore);
    let header = Header {
        backup: name.to_string(),
        folders: folders
            .iter()
            .map(|f| format!("{} -> {}", f.from, f.to))
            .collect(),
        conflicts,
        leftovers: leftovers.iter().map(|i| names.show(&i.place)).collect(),
        drives: names,
    };
    Ok(Planned {
        file: PlanFile::new(header, &steps, &request.origins)?,
        folders,
        in_place: Total::of(plan.in_place.iter().map(|i| i.file.size)),
        totals: totals(&steps),
        leftovers,
    })
}

/// Fails if any folder is not completely known, because the comparison would be wrong.
fn check_scans(store: &Store, layout: &Layout, names: &DriveNames) -> Result<Vec<ScannedPair>> {
    let scans = store.scans()?;
    let show = |s: &Spot| format!("{}:{}", names.name(&s.drive), s.folder);
    let scanned = |s: &Spot| last_scanned(&s.drive, &s.folder, &scans);
    let missing: Vec<String> = layout
        .spots()
        .filter(|s| scanned(s).is_none())
        .map(|s| format!("  {}", show(s)))
        .collect();
    ensure!(
        missing.is_empty(),
        "these are not completely known. They were never scanned to the end, or not since the list of file \
         types changed, or a later scan stopped. Scan them, or the whole drive if the folder is not there \
         yet:\n{}",
        missing.join("\n")
    );
    let when = |s| scanned(s).as_ref().map(RunTime::to_string);
    let pairs = layout.pairs.iter().map(|p| ScannedPair {
        from: show(&p.from),
        from_scanned: when(&p.from).unwrap_or_default(),
        to: show(&p.to),
        to_scanned: when(&p.to).unwrap_or_default(),
    });
    Ok(pairs.collect())
}

fn conflict(c: &Conflict, names: &DriveNames, origins: &BTreeMap<Place, Place>) -> String {
    let show = |i: &Item| names.show(&i.place);
    let origin = |i: &Item| names.show(origins.get(&i.place).unwrap_or(&i.place));
    let all = |places: &[Place]| {
        let places: Vec<String> = places.iter().map(|p| names.show(p)).collect();
        places.join(", ")
    };
    match c {
        Conflict::Held { wanted, by } => format!(
            "{} should go to {}, but {} is there",
            origin(wanted),
            show(wanted),
            show(by)
        ),
        Conflict::FolderThere { wanted, inside } => format!(
            "{} should go to {}, but that is a folder, with {} in it",
            origin(wanted),
            show(wanted),
            show(inside)
        ),
        Conflict::WantedClash { first, second } => format!(
            "{} and {} cannot both be copied: a disk would see their new names as the same, or one is where a \
             folder must be",
            origin(first),
            origin(second)
        ),
        Conflict::CurrentClash { first, second } => format!(
            "{} and {} have names that most Mac disks see as the same. Rename one, or scan the drive again",
            show(first),
            show(second)
        ),
        Conflict::NoSource { wanted } => format!("nothing has the file for {}", show(wanted)),
        Conflict::HashesDisagree {
            wanted, existing, ..
        } => format!(
            "full hashes of one file disagree, so a copy is damaged or two files look alike: {}. Wanted at {}",
            all(existing),
            all(wanted)
        ),
    }
}

/// The same plan always gets the same file.
pub fn save(folder: &Path, file: &PlanFile) -> Result<PathBuf> {
    std::fs::create_dir_all(folder).with_context(|| format!("making {}", folder.display()))?;
    let name = format!("plan-{}-{}.json", file.backup, &file.digest()[..12]);
    let path = folder.join(name);
    std::fs::write(&path, file.to_json()?)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

fn print(p: &Planned, path: &Path) {
    println!(
        "Plan for the backup {:?}, going by the last scans:\n",
        p.file.backup
    );
    let heading = ["  FROM", "SCANNED", "TO", "SCANNED"].map(String::from);
    let mut folders = vec![heading.to_vec()];
    folders.extend(p.folders.iter().map(|f| {
        vec![
            format!("  {}", f.from),
            f.from_scanned.clone(),
            f.to.clone(),
            f.to_scanned.clone(),
        ]
    }));
    print_table(&folders, &[]);
    println!();
    let mut table = vec![row("already in place", p.in_place)];
    table.extend(total_rows(&p.totals));
    print_table(&table, &[1, 2]);
    print_leftovers(p);
    if !p.file.conflicts.is_empty() {
        println!("\nCONFLICTS: {}", p.file.conflicts.len());
    }
    for c in &p.file.conflicts {
        println!("  {c}");
    }
    println!("\nThe full list: {}", path.display());
    if !p.file.can_be_applied() {
        println!("THIS PLAN CANNOT BE APPLIED while there are leftovers or conflicts.");
    }
}

fn row(what: &str, total: Total) -> Vec<String> {
    vec![
        format!("  {what}"),
        text::files(total.files),
        text::bytes(total.bytes),
    ]
}

pub fn total_rows(totals: &BTreeMap<Kind, Total>) -> Vec<Vec<String>> {
    let total = |kind| totals.get(&kind).copied().unwrap_or_default();
    vec![
        row("move to another folder", total(Kind::Move)),
        row("CHANGE THE FILENAME, and maybe move", total(Kind::Rename)),
        row("copy", total(Kind::Copy)),
    ]
}

fn print_leftovers(p: &Planned) {
    if p.leftovers.is_empty() {
        return;
    }
    println!(
        "\nLEFTOVERS: {}, {}, on the target and wanted by nothing. Nothing is ever deleted: move them out of \
         these folders, or add them to `ignore`.",
        text::files(p.leftovers.len() as u64),
        text::bytes(p.leftovers.iter().map(|i| i.file.size).sum())
    );
    let mut folders: BTreeMap<String, Vec<&Item>> = BTreeMap::new();
    for item in &p.leftovers {
        let folder = item.place.path.folder();
        let folder = format!("{}:{folder}", p.file.names().name(&item.place.drive));
        folders.entry(folder).or_default().push(item);
    }
    for (folder, items) in folders {
        println!("  {folder}  ({})", text::files(items.len() as u64));
        for item in items.iter().take(NAMES_SHOWN) {
            println!("    {}", item.place.path.name());
        }
        if items.len() > NAMES_SHOWN {
            println!("    ...and {} more", items.len() - NAMES_SHOWN);
        }
    }
}

#[derive(Serialize)]
struct PlanReport<'a> {
    #[serde(flatten)]
    report: Report,
    can_be_applied: bool,
    plan_file: &'a Path,
    folders: &'a [ScannedPair],
    in_place: Total,
    totals: &'a BTreeMap<Kind, Total>,
    leftovers: &'a [String],
    conflicts: &'a [String],
}

fn report<'a>(p: &'a Planned, path: &'a Path) -> PlanReport<'a> {
    PlanReport {
        report: Report::new("plan", 0),
        can_be_applied: p.file.can_be_applied(),
        plan_file: path,
        folders: &p.folders,
        in_place: p.in_place,
        totals: &p.totals,
        leftovers: &p.file.leftovers,
        conflicts: &p.file.conflicts,
    }
}
