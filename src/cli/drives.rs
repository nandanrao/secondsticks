//! `drives`: which drives are known and what each is for (plan §5.14).

use crate::cli::{now, print_json, print_table, Report};
use crate::core::copies::CurrentCopy;
use crate::core::drive::{coverage, find_drive, Coverage, DriveId, DriveRole, KnownDrive, Scan};
use crate::core::text;
use crate::io::drives::MountedDrives;
use crate::io::project::Project;
use anyhow::Result;
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::Path;

/// One drive, ready to print.
#[derive(Debug, Clone, Serialize)]
pub struct DriveRow {
    pub id: String,
    pub label: String,
    pub role: Option<&'static str>,
    pub connected: bool,
    pub filesystem: String,
    pub capacity: u64,
    /// `null` if the whole drive was never completely scanned.
    pub last_full_scan: Option<String>,
    /// A later scan could not finish, so newer files may not be listed.
    pub unfinished_since: bool,
    /// It was last completely scanned before all the file types were known.
    pub types_missed: bool,
    /// Counted by path, as they are on the drive.
    pub files: u64,
    pub bytes: u64,
    #[serde(skip)]
    pub scanned: String,
}

pub fn list(project: &Path, json: bool) -> Result<()> {
    let project = Project::find(project)?;
    project.settings()?;
    let store = project.store()?;
    let rows = rows(
        &store.drives()?,
        &store.scans()?,
        &store.current_copies()?,
        &connected()?,
    );
    if json {
        #[derive(Serialize)]
        struct Json {
            #[serde(flatten)]
            report: Report,
            drives: Vec<DriveRow>,
        }
        return print_json(&Json {
            report: Report::new("drives", 0),
            drives: rows,
        });
    }
    if rows.is_empty() {
        println!("no drives yet; `secondsticks scan <folder>` adds the one it scans");
        return Ok(());
    }
    print_drives(&rows);
    if rows.iter().any(|r| r.role.is_none()) {
        println!(
            "\nSay what a drive is for with `secondsticks drives role <name> main|backup|retired`."
        );
    }
    Ok(())
}

pub fn set_role(project: &Path, drive: &str, role: DriveRole, json: bool) -> Result<()> {
    let project = Project::find(project)?;
    project.settings()?;
    let mut store = project.store()?;
    let mut run = store.start_run(now()?)?;
    let drives = run.store().drives()?;
    let known = find_drive(&drives, drive)?;
    let changed = run.save(|w| w.set_drive_role(&known.drive.id, role))?;
    if json {
        let mut report = Report::new("drives role", u64::from(changed));
        report.skipped = u64::from(!changed);
        report.run = changed.then(|| run.time().to_string());
        return print_json(&report);
    }
    println!(
        "{} ({}) is {}{}",
        known.drive.label,
        known.drive.id,
        if changed { "now " } else { "already " },
        role.as_str()
    );
    Ok(())
}

pub fn connected() -> Result<BTreeSet<DriveId>> {
    let mounted = MountedDrives::list()?;
    Ok(mounted.drives.into_iter().map(|d| d.drive.id).collect())
}

pub fn rows(
    drives: &[KnownDrive],
    scans: &[Scan],
    copies: &[CurrentCopy],
    connected: &BTreeSet<DriveId>,
) -> Vec<DriveRow> {
    let mut rows: Vec<DriveRow> = drives
        .iter()
        .map(|known| {
            let id = &known.drive.id;
            let coverage = coverage(id, scans);
            let here = || copies.iter().filter(|c| c.location.drive == *id);
            DriveRow {
                id: id.to_string(),
                label: known.drive.label.clone(),
                role: known.role.map(DriveRole::as_str),
                connected: connected.contains(id),
                filesystem: known.drive.filesystem.clone(),
                capacity: known.drive.capacity,
                last_full_scan: coverage.last_full.map(|t| t.to_string()),
                unfinished_since: coverage.unfinished_since,
                types_missed: coverage.types_missed,
                files: here().count() as u64,
                bytes: here().map(|c| c.size).sum(),
                scanned: scanned(coverage),
            }
        })
        .collect();
    rows.sort_by(|a, b| (&a.label, &a.id).cmp(&(&b.label, &b.id)));
    rows
}

fn scanned(c: Coverage) -> String {
    let Some(last) = c.last_full else {
        return "never".into();
    };
    let mut text = last.to_minute();
    if c.types_missed {
        text += ", without companion files";
    }
    if c.unfinished_since {
        text += ", later one unfinished";
    }
    text
}

pub fn print_drives(rows: &[DriveRow]) {
    let mut table = vec![[
        "DRIVE",
        "ROLE",
        "CONNECTED",
        "LAST FULL SCAN",
        "FILES",
        "SIZE",
        "UUID",
    ]
    .map(String::from)
    .to_vec()];
    table.extend(rows.iter().map(|r| {
        vec![
            r.label.clone(),
            r.role.unwrap_or("none").to_string(),
            if r.connected { "yes" } else { "no" }.to_string(),
            r.scanned.clone(),
            text::count(r.files),
            text::bytes(r.bytes),
            r.id.clone(),
        ]
    }));
    print_table(&table, &[4, 5]);
}
