//! `days`: which devices ran on each shoot day, and how far apart their clocks are (plan §5.3).

use super::clock::{device_clocks, started, DeviceClock, Start};
use super::io::{self, DayDevice};
use super::unplaced::unplaced;
use crate::processes::catalog::file::CatalogFile;
use crate::processes::catalog::io as catalog;
use crate::processes::proxies::rules::Role;
use crate::utils::database::{Store, Writer};
use crate::utils::now;
use crate::utils::report::{list, Report};
use crate::utils::settings::project::Project;
use anyhow::{ensure, Result};
use serde_json::json;

pub fn run(project: &Project, dry_run: bool) -> Result<Report> {
    ensure!(
        !project.layout.is_empty(),
        "secondsticks.yaml has no folder patterns; fill in `folders:` so days can be told apart"
    );
    let store = Store::open(&project.database)?;
    let files = catalog::load(&store, project)?;
    let mut starts = Vec::new();
    let dated: Vec<&CatalogFile> = files.iter().filter(|f| f.role != Role::Proxy).collect();
    for file in &dated {
        for place in &file.places {
            starts.push(Start {
                day: place.day.clone(),
                device: place.device.clone(),
                is_camera: file.probe.as_ref().is_some_and(|p| p.video.is_some()),
                at: file.probe.as_ref().and_then(|p| started(p, file.role)),
            });
        }
    }
    ensure!(
        !starts.is_empty(),
        "the folder patterns match none of the {} files",
        files.len()
    );

    let clocks = device_clocks(&starts);
    let changed = changed(&io::latest(&store)?, &clocks);
    drop(store);

    let mut report = Report::new("days");
    report.done = changed.len();
    report.skipped = clocks.len() - changed.len();
    report.say(format!(
        "{:<14} {:<34} {:>10}  source",
        "day", "device", "offset (s)"
    ));
    for clock in &clocks {
        let offset = clock
            .offset_s
            .map_or("unknown".into(), |o| format!("{o:.1}"));
        let votes = match (
            &clock.value["agreed"],
            &clock.value["of"],
            &clock.value["runner_up"],
        ) {
            (agreed, of, next) if agreed.is_number() => {
                format!(" ({agreed} of {of} agree; next best {next})")
            }
            _ => String::new(),
        };
        report.say(format!(
            "{:<14} {:<34} {offset:>10}  {}{votes}",
            clock.day, clock.device, clock.source
        ));
    }
    let rows = clocks.iter().map(|c| {
        json!({"day": c.day, "device": c.device, "offset_s": c.offset_s, "source": c.source, "value": c.value})
    });
    report.detail("days", rows.collect::<Vec<_>>());

    let unplaced = unplaced(dated);
    list(&mut report, "IN NO SHOOT DAY'S FOLDER", &unplaced.no_day);
    let several: Vec<String> = unplaced
        .several_days
        .iter()
        .map(|f| {
            let days: Vec<&str> = f.days.iter().map(String::as_str).collect();
            format!("{}: {}", days.join(", "), f.paths.join("  "))
        })
        .collect();
    list(&mut report, "IN SEVERAL SHOOT DAYS' FOLDERS", &several);
    let is_unknown = |c: &&DeviceClock| c.offset_s.is_none() && c.source != "no clock";
    let unknown: Vec<String> = clocks
        .iter()
        .filter(is_unknown)
        .map(|c| format!("{}  {}", c.day, c.device))
        .collect();
    list(
        &mut report,
        "HAS A CLOCK, BUT NOT HOW FAR OFF IT IS",
        &unknown,
    );
    report.detail("no_day", &unplaced.no_day);
    report.detail("several_days", &unplaced.several_days);

    if dry_run {
        report.detail("dry_run", true);
        report.say(format!("{} rows would be saved", changed.len()));
    } else if !changed.is_empty() {
        let mut writer = Writer::open(&project.database, &now::now())?;
        writer.save(|batch| changed.iter().try_for_each(|row| io::add(batch, row)))?;
        report.run = Some(writer.run().to_string());
    }
    Ok(report)
}

/// The rows that say something new.
fn changed(saved: &[DayDevice], clocks: &[DeviceClock]) -> Vec<DayDevice> {
    clocks
        .iter()
        .map(|clock| DayDevice {
            day: clock.day.clone(),
            device: clock.device.clone(),
            offset_s: clock.offset_s,
            source: clock.source.into(),
            value: clock.value.clone(),
        })
        .filter(|row| !saved.contains(row))
        .collect()
}
