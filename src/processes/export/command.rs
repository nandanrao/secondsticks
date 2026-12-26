//! `export` writes the takes; `fixture` and `emit` are the earlier commands (plan §5.17).

use crate::processes::export::model::Manifest;
use crate::processes::export::probe::{media_candidates, probe, Probe};
use crate::processes::export::{emit, fixture, from_takes};
use crate::processes::takes::io as takes;
use crate::utils::report::Report;
use crate::utils::settings::project::Project;
use crate::utils::{ffprobe, now};
use anyhow::{bail, Context, Result};
use std::path::Path;

/// `export`: write every take to `out/`, as a Premiere project file and a table for Resolve. Free.
pub fn run(project: &Project, path: Option<&str>, path_prefix: Option<String>) -> Result<Report> {
    let everything = takes::read(project, path)?;
    let mut paths = everything.filmed.iter().map(|f| f.clip.path());
    let root = paths.next().map_or(String::new(), |first| {
        paths.fold(first.to_string(), |a, b| shared(&a, b))
    });
    let manifest = from_takes::manifest(&everything, &root, &now::now());
    let options = emit::EmitOpts {
        project_name: default_project_name(&project.root),
        review_threshold: 0.0,
        audio_layout: emit::AudioLayout::PerChannel,
        path_prefix,
        root,
        include_scratch: false,
        master_clips: false,
    };
    let out = project.root.join("out");
    std::fs::create_dir_all(&out)?;
    let xml = out.join("dailies.xml");
    std::fs::write(&xml, emit::xmeml::emit(&manifest, &options))?;
    let table = out.join("metadata.csv");
    std::fs::write(&table, emit::csv::emit(&manifest))?;
    let json = out.join("manifest.json");
    std::fs::write(&json, serde_json::to_string_pretty(&manifest)?)?;

    let mut report = Report::new("export");
    let review = manifest.takes.iter().filter(|t| t.needs_review).count();
    report.done = manifest.takes.len();
    report.detail("to_review", review);
    report.detail("files", [&xml, &table, &json]);
    report.say(format!(
        "{} takes, {review} of them in the _REVIEW bin",
        report.done
    ));
    for file in [&xml, &table, &json] {
        report.say(format!("wrote {}", file.display()));
    }
    Ok(report)
}

/// The folder two paths share.
fn shared(a: &str, b: &str) -> String {
    let same = a.split('/').zip(b.split('/')).take_while(|(x, y)| x == y);
    let same: Vec<&str> = same.map(|(x, _)| x).collect();
    same.join("/")
}

pub fn default_project_name(folder: &Path) -> String {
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

    let candidates = media_candidates(folder)?;
    let mut probes = Vec::new();
    let mut skipped = Vec::new();
    for p in candidates {
        match probe(&p) {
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

pub fn build_fixture(folder: &Path, script: Option<&Path>) -> Result<()> {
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

pub fn run_emit(folder: &Path, format: &str, mut opts: emit::EmitOpts) -> Result<()> {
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
