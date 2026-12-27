mod cli;
mod core;
mod emit;
mod fixture;
mod io;

use crate::core::drive::DriveRole;
use crate::core::model::Manifest;
use crate::core::run::RunTime;
use crate::io::ffprobe::{self, Probe};
use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "secondsticks", version, about = "Pre-NLE dailies pipeline")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Start a film in the current folder: an empty database and a settings file.
    Init {
        #[arg(long)]
        json: bool,
    },

    /// List recent runs, or take back everything one run saved.
    Undo {
        /// The run's time, as listed.
        run: Option<RunTime>,
        /// Show what would be removed.
        #[arg(long, requires = "run")]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },

    /// Catalog the footage and companion files on a drive, or in a folder of one. Only reads from it.
    Scan {
        folder: PathBuf,
        /// Fingerprint files again even if their path and size have not changed.
        #[arg(long)]
        redo: bool,
        /// Show what would be read, and save nothing.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },

    /// Read cataloged files in full and save their hashes. Only reads from the drives.
    Verify {
        /// Drives, by name or UUID, or folders on them. Without any, every connected drive.
        #[arg(value_name = "FOLDER OR DRIVE")]
        places: Vec<PathBuf>,
        /// Read copies again even if they were already checked.
        #[arg(long)]
        redo: bool,
        /// Show what would be read and about how long it would take, and save nothing.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },

    /// List known drives, or say what one is for.
    Drives {
        #[command(subcommand)]
        action: Option<DrivesAction>,
        #[arg(long)]
        json: bool,
    },

    /// Show which files are backed up. Works with the drives unplugged.
    Copies {
        /// List the folders with files that are on main drives only. With --json, the files too.
        #[arg(long)]
        gaps: bool,
        #[arg(long)]
        json: bool,
    },

    /// Compare the catalog with a backup from the settings, and write down what would make them match.
    /// Reads only the catalog, so it works with the drives unplugged.
    Plan {
        /// Its name under `backups` in the settings.
        name: String,
        #[arg(long)]
        json: bool,
    },

    /// Do what a plan file says, and nothing else. Never deletes or overwrites. Run it again to carry on
    /// after a stop.
    Apply {
        #[arg(value_name = "PLAN FILE")]
        file: PathBuf,
        /// Start without asking. For when a person has already approved this plan.
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },

    /// Format test harness: probe real media, invent plausible labels, write manifest.json.
    Fixture {
        folder: PathBuf,
        /// Newline-delimited valid scene identifiers.
        #[arg(long)]
        script: Option<PathBuf>,
    },

    /// Render manifest.json to importable files.
    Emit {
        folder: PathBuf,
        #[arg(long, default_value = "xmeml,csv,xmp")]
        format: String,
        /// Rewrite the media root so pathurls resolve on the import machine,
        /// e.g. --path-prefix /Volumes/SHOOT/DAY_03
        #[arg(long)]
        path_prefix: Option<String>,
        #[arg(long, value_enum, default_value_t = emit::AudioLayout::PerChannel)]
        audio_layout: emit::AudioLayout,
        #[arg(long)]
        project_name: Option<String>,
        #[arg(long, default_value_t = 0.7)]
        review_threshold: f64,
        /// Declare camera scratch audio on the file element.
        #[arg(long)]
        include_scratch: bool,
        /// Also declare a master clip per source file, so the project panel
        /// carries scene/take before any sequence is opened.
        #[arg(long)]
        master_clips: bool,
    },
}

#[derive(Subcommand)]
enum DrivesAction {
    /// Say what a drive is for.
    Role {
        /// Its name, or its UUID if several drives have that name.
        drive: String,
        /// main, backup or retired
        #[arg(value_parser = DriveRole::parse)]
        role: DriveRole,
        #[arg(long)]
        json: bool,
    },
}

/// Exit code 1 means that some files failed, and 2 that the command could not run (plan §2.2).
fn main() -> ExitCode {
    match run(Cli::parse().cmd) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cmd: Cmd) -> Result<ExitCode> {
    let here = std::env::current_dir()?;
    match cmd {
        Cmd::Init { json } => cli::init::run(&here, json),
        Cmd::Undo { run, dry_run, json } => cli::undo::run(&here, run, dry_run, json),
        Cmd::Scan {
            folder,
            redo,
            dry_run,
            json,
        } => return cli::scan::run(&here, &folder, cli::scan::Options { redo, dry_run }, json),
        Cmd::Verify {
            places,
            redo,
            dry_run,
            json,
        } => {
            let options = cli::verify::Options { redo, dry_run };
            return cli::verify::run(&here, &places, options, json);
        }
        Cmd::Drives { action: None, json } => cli::drives::list(&here, json),
        Cmd::Drives {
            action:
                Some(DrivesAction::Role {
                    drive,
                    role,
                    json: also,
                }),
            json,
        } => cli::drives::set_role(&here, &drive, role, json || also),
        Cmd::Copies { gaps, json } => cli::copies::run(&here, gaps, json),
        Cmd::Plan { name, json } => return cli::plan::run(&here, &name, json),
        Cmd::Apply { file, yes, json } => return cli::apply::run(&here, &file, yes, json),
        Cmd::Fixture { folder, script } => build_fixture(&folder, script.as_deref()),
        Cmd::Emit {
            folder,
            format,
            path_prefix,
            audio_layout,
            project_name,
            review_threshold,
            include_scratch,
            master_clips,
        } => {
            let project = project_name.unwrap_or_else(|| default_project_name(&folder));
            run_emit(
                &folder,
                &format,
                emit::EmitOpts {
                    project_name: project,
                    review_threshold,
                    audio_layout,
                    path_prefix,
                    // filled in from the manifest once it is read
                    root: String::new(),
                    include_scratch,
                    master_clips,
                },
            )
        }
    }?;
    Ok(ExitCode::SUCCESS)
}

fn default_project_name(folder: &Path) -> String {
    folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf())
        .file_name()
        .map(|n| format!("{} Dailies", n.to_string_lossy()))
        .unwrap_or_else(|| "Dailies".into())
}

/// Probe every media candidate, reporting failures rather than swallowing them.
fn inventory(folder: &Path) -> Result<Vec<Probe>> {
    let version = ffprobe::check_version()?;
    eprintln!("using {version}");

    let candidates = io::walk::media_candidates(folder)?;
    let mut probes = Vec::new();
    let mut skipped = Vec::new();
    for p in candidates {
        match ffprobe::probe(&p) {
            Ok(pr) => probes.push(pr),
            Err(e) => skipped.push(format!("{}: {e}", p.display())),
        }
    }
    for s in &skipped {
        eprintln!("  skipped {s}");
    }
    if probes.is_empty() {
        bail!("no probeable media found under {}", folder.display());
    }

    // Plan §10 — VFR breaks frame-based XML offsets; refuse rather than compensate.
    let vfr: Vec<&Probe> = probes.iter().filter(|p| p.is_vfr()).collect();
    if !vfr.is_empty() {
        for p in &vfr {
            eprintln!(
                "  VFR: {} (r_frame_rate {} vs avg_frame_rate {})",
                p.filename, p.fps, p.avg_fps
            );
        }
        bail!("{} variable-frame-rate file(s) — aborting", vfr.len());
    }

    Ok(probes)
}

fn build_fixture(folder: &Path, script: Option<&Path>) -> Result<()> {
    let probes = inventory(folder)?;

    let scenes: Vec<String> = match script {
        Some(p) => std::fs::read_to_string(p)
            .with_context(|| format!("reading scene list {}", p.display()))?
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect(),
        None => {
            eprintln!("warning: no --script scene list; scene identifiers will be invented");
            vec![]
        }
    };

    let root = folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf())
        .to_string_lossy()
        .into_owned();

    let newest = probes
        .iter()
        .filter_map(|p| std::fs::metadata(&p.path).ok())
        .filter_map(|m| m.modified().ok())
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .max()
        .unwrap_or(0);

    let manifest = fixture::build(&root, &probes, &scenes, newest);

    let dir = folder.join(".secondsticks");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("manifest.json");
    std::fs::write(&path, serde_json::to_string_pretty(&manifest)? + "\n")?;

    println!(
        "wrote {} — {} take(s), {} clip(s), {} segment(s), {} wild, {} mos",
        path.display(),
        manifest.takes.len(),
        manifest.clips.len(),
        manifest.segments.len(),
        manifest.unmatched.wild.len(),
        manifest.unmatched.mos.len()
    );
    Ok(())
}

fn run_emit(folder: &Path, format: &str, mut opts: emit::EmitOpts) -> Result<()> {
    let manifest_path = folder.join(".secondsticks").join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).with_context(|| {
        format!(
            "reading {} — run `secondsticks fixture` first",
            manifest_path.display()
        )
    })?;
    let manifest: Manifest = serde_json::from_str(&text)
        .with_context(|| format!("parsing {}", manifest_path.display()))?;

    opts.root = manifest.root.clone();

    let out = folder.join(".secondsticks").join("out");
    std::fs::create_dir_all(&out)?;

    let formats: Vec<&str> = format.split(',').map(|s| s.trim()).collect();
    for f in &formats {
        match *f {
            "xmeml" | "xml" => {
                let p = out.join("dailies.xml");
                std::fs::write(&p, emit::xmeml::emit(&manifest, &opts))?;
                println!("wrote {}", p.display());
            }
            "csv" => {
                let p = out.join("metadata.csv");
                std::fs::write(&p, emit::csv::emit(&manifest))?;
                println!("wrote {}", p.display());
            }
            "xmp" => {
                let dir = out.join("sidecars");
                std::fs::create_dir_all(&dir)?;
                let docs = emit::xmp::emit(&manifest);
                for (name, body) in &docs {
                    std::fs::write(dir.join(name), body)?;
                }
                println!("wrote {} sidecar(s) to {}", docs.len(), dir.display());
            }
            other => bail!("unknown format `{other}` (expected xmeml, csv, or xmp)"),
        }
    }

    let review = manifest
        .takes
        .iter()
        .filter(|t| t.confidence < opts.review_threshold)
        .count();
    println!(
        "{} take(s), {} routed to _REVIEW; media root in output: {}",
        manifest.takes.len(),
        review,
        opts.path_prefix.as_deref().unwrap_or(&opts.root)
    );
    Ok(())
}
