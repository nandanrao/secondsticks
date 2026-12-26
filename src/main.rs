mod processes;
mod utils;

use crate::processes::annotate::command::{self as annotate, Request};
use crate::processes::days::command as days;
use crate::processes::describe::command as describe;
use crate::processes::export::{command as export, emit};
use crate::processes::init::command as init;
use crate::processes::pair::command as pair;
use crate::processes::proxy::command as proxy;
use crate::processes::scan::command as scan;
use crate::processes::show::command as show;
use crate::processes::slate_find::command as slate_find;
use crate::processes::slate_read::command as slate_read;
use crate::processes::sync::command as sync;
use crate::processes::takes::command as takes;
use crate::processes::transcribe::command as transcribe;
use crate::processes::undo::command as undo;
use crate::utils::annotations::Way;
use crate::utils::report::{Failure, Report};
use crate::utils::settings::project::Project;
use anyhow::Result;
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "secondsticks",
    version,
    about = "A catalog of everything shot on a film"
)]
struct Cli {
    /// Print one result as JSON, in the same shape for every command.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Start a film in this folder, which must be empty.
    Init,

    /// Record the video and audio in a folder: what each file is, and where. Free.
    Scan {
        folder: PathBuf,
        /// Show what would be read, and save nothing.
        #[arg(long)]
        dry_run: bool,
        /// Read every file again in full, even those already known.
        #[arg(long)]
        redo: bool,
    },

    /// Work out which devices ran each shoot day, and how far apart their clocks are. Free.
    Days {
        /// Show the result, and save nothing.
        #[arg(long)]
        dry_run: bool,
    },

    /// Make a small editing copy of every camera original that has none. Free.
    Proxy {
        /// A folder, or one clip. Without it, the whole film.
        path: Option<String>,
        /// Where to put them. Without it, `proxies` in the film's folder.
        #[arg(long)]
        to: Option<PathBuf>,
        /// Show how many, and how much space they need. Makes nothing.
        #[arg(long)]
        dry_run: bool,
    },

    /// Write out the speech in every file with sound. Sends the sound to Google, and costs money.
    Transcribe {
        /// A folder, or one file. Without it, the whole film.
        path: Option<String>,
        /// Instead of the one in the settings, such as gemini/gemini-transcribe-1.
        #[arg(long)]
        model: Option<String>,
        /// Show what would be sent and about what it would cost. Sends nothing.
        #[arg(long)]
        dry_run: bool,
        /// Do files again that this model has already done.
        #[arg(long)]
        redo: bool,
    },

    /// Find slates and read them. Sends text and small pictures to Google, and costs money.
    #[command(subcommand)]
    Slate(Slate),

    /// Describe each camera clip. Sends small pictures to Google, and costs money.
    Describe {
        /// A folder, or one clip. Without it, the whole film.
        path: Option<String>,
        /// Instead of the one in the settings.
        #[arg(long)]
        model: Option<String>,
        /// Show about what it would cost. Sends nothing.
        #[arg(long)]
        dry_run: bool,
        /// Do clips again that this model has already done.
        #[arg(long)]
        redo: bool,
    },

    /// Match every clip with its sound files, and line them up. Free.
    Sync {
        /// A folder, or one file. The whole of each day it holds is done. Without it, the whole film.
        path: Option<String>,
        /// Show the result, and save nothing.
        #[arg(long)]
        dry_run: bool,
    },

    /// List every take: its clip, scene, take number and sound files, and what is in doubt. Free, and saves nothing.
    Takes {
        /// A folder, or one file. Without it, the whole film.
        path: Option<String>,
    },

    /// Print everything known about one file.
    Show {
        /// A path, the end of one, or the start of a file ID.
        file: String,
        /// Only this kind, such as probe or slate_read.
        #[arg(long)]
        kind: Option<String>,
        /// Older answers and places too.
        #[arg(long)]
        all: bool,
    },

    /// Save an answer of your own. The newest answer counts, whoever gave it.
    Annotate {
        /// A path, the end of one, or the start of a file ID.
        file: String,
        /// Such as scene_take, slate_read or slate_found.
        kind: String,
        /// Such as '{"scene": "69A", "take": 4, "tracks": []}'. Every field is needed; null means unknown.
        value: String,
        /// Seconds from the start of the file.
        #[arg(long, requires = "end")]
        start: Option<f64>,
        #[arg(long, requires = "start")]
        end: Option<f64>,
        /// Who said so. An agent uses `human` only for what a person told it.
        #[arg(long = "as", value_enum, default_value_t = Source::Agent)]
        source: Source,
        /// Check it and show what would be saved.
        #[arg(long)]
        dry_run: bool,
    },

    /// Say that a clip and a sound file belong together, or do not. `sync` never changes what you said.
    Pair {
        clip: String,
        sound: String,
        /// How many seconds into the clip the sound starts. Negative if the sound started first.
        #[arg(long, allow_negative_numbers = true)]
        offset: Option<f64>,
        /// They do not belong together.
        #[arg(long, conflicts_with = "offset")]
        not: bool,
        /// Who said so. An agent uses `human` only for what a person told it.
        #[arg(long = "as", value_enum, default_value_t = Source::Agent)]
        source: Source,
        /// Check it and show what would be saved.
        #[arg(long)]
        dry_run: bool,
    },

    /// List recent runs, or take back everything one of them saved.
    Undo {
        /// A run from the list, such as 2026-12-26T18:04:11.220Z
        run: Option<String>,
        /// Show what would be removed.
        #[arg(long)]
        dry_run: bool,
    },

    /// Write every take to `out`, as a project file for Premiere and a table for Resolve. Free.
    Export {
        /// A folder, or one clip. Without it, the whole film.
        path: Option<String>,
        /// Where the media is on the editing computer, in place of the folder all the clips here share.
        #[arg(long)]
        path_prefix: Option<String>,
    },

    /// Format test harness: probe real media, invent plausible labels, write manifest.json.
    Fixture {
        folder: PathBuf,
        /// Newline-delimited valid scene identifiers.
        #[arg(long)]
        script: Option<PathBuf>,
    },

    /// Render manifest.json to importable files.
    Emit(EmitArgs),
}

#[derive(Subcommand)]
enum Slate {
    /// Find where every slate is, in what was said and in the picture.
    Find(Paid),
    /// Read each slate found, and find the moment it closes.
    Read(Paid),
}

#[derive(Args)]
struct Paid {
    /// A folder, or one file. Without it, the whole film.
    path: Option<String>,
    /// Only one way of looking. Without it, both.
    #[arg(long, value_enum)]
    by: Option<By>,
    /// Instead of the one in the settings, such as gemini/gemini-4-neon.
    #[arg(long)]
    model: Option<String>,
    /// Show about what it would cost. Sends nothing.
    #[arg(long)]
    dry_run: bool,
    /// Do files again that this model has already done.
    #[arg(long)]
    redo: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum By {
    Sound,
    Picture,
}

impl By {
    fn way(self) -> Way {
        match self {
            By::Sound => Way::Sound,
            By::Picture => Way::Picture,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Source {
    Agent,
    Human,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::Agent => "agent",
            Source::Human => "human",
        }
    }
}

#[derive(Args)]
struct EmitArgs {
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
}

/// 0: everything worked. 1: it ran, but some files failed. 2: it could not run.
fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.cmd) {
        Ok(Some(report)) => {
            report.print(cli.json);
            ExitCode::from(report.exit_code())
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            if cli.json {
                let mut report = Report::new("");
                let error = format!("{error:#}");
                report.failed.push(Failure {
                    file: None,
                    path: None,
                    error,
                });
                report.print(true);
            }
            ExitCode::from(2)
        }
    }
}

fn run(cmd: Cmd) -> Result<Option<Report>> {
    let here = std::env::current_dir()?;
    let project = || Project::find(&here);
    let report = match cmd {
        Cmd::Init => init::run(&here)?,
        Cmd::Scan {
            folder,
            dry_run,
            redo,
        } => scan::run(&project()?, &folder, &scan::Options { dry_run, redo })?,
        Cmd::Days { dry_run } => days::run(&project()?, dry_run)?,
        Cmd::Proxy { path, to, dry_run } => {
            let options = proxy::Options {
                path: path.as_deref(),
                to: to.as_deref(),
                dry_run,
            };
            proxy::run(&project()?, &options)?
        }
        Cmd::Transcribe {
            path,
            model,
            dry_run,
            redo,
        } => {
            let options = transcribe::Options {
                path: path.as_deref(),
                model: model.as_deref(),
                dry_run,
                redo,
            };
            transcribe::run(&project()?, &options)?
        }
        Cmd::Slate(Slate::Find(paid)) => slate_find::run(
            &project()?,
            &slate_find::Options {
                path: paid.path.as_deref(),
                by: paid.by.map(By::way),
                model: paid.model.as_deref(),
                dry_run: paid.dry_run,
                redo: paid.redo,
            },
        )?,
        Cmd::Slate(Slate::Read(paid)) => slate_read::run(
            &project()?,
            &slate_read::Options {
                path: paid.path.as_deref(),
                by: paid.by.map(By::way),
                model: paid.model.as_deref(),
                dry_run: paid.dry_run,
                redo: paid.redo,
            },
        )?,
        Cmd::Describe {
            path,
            model,
            dry_run,
            redo,
        } => {
            let options = describe::Options {
                path: path.as_deref(),
                model: model.as_deref(),
                dry_run,
                redo,
            };
            describe::run(&project()?, &options)?
        }
        Cmd::Sync { path, dry_run } => {
            let path = path.as_deref();
            sync::run(&project()?, &sync::Options { path, dry_run })?
        }
        Cmd::Takes { path } => takes::run(&project()?, path.as_deref())?,
        Cmd::Show { file, kind, all } => show::run(&project()?, &file, kind.as_deref(), all)?,
        Cmd::Annotate {
            file,
            kind,
            value,
            start,
            end,
            source,
            dry_run,
        } => {
            let source = source.name();
            let span = start.zip(end);
            let request = Request {
                wanted: &file,
                kind: &kind,
                json: &value,
                span,
                source,
                dry_run,
            };
            annotate::run(&project()?, &request)?
        }
        Cmd::Pair {
            clip,
            sound,
            offset,
            not,
            source,
            dry_run,
        } => {
            let request = pair::Request {
                clip: &clip,
                sound: &sound,
                offset_s: offset,
                not,
                source: source.name(),
                dry_run,
            };
            pair::run(&project()?, &request)?
        }
        Cmd::Undo { run: None, .. } => undo::list(&project()?)?,
        Cmd::Undo {
            run: Some(run),
            dry_run,
        } => undo::run(&project()?, &run, dry_run)?,
        Cmd::Export { path, path_prefix } => {
            export::run(&project()?, path.as_deref(), path_prefix)?
        }
        Cmd::Fixture { folder, script } => {
            export::build_fixture(&folder, script.as_deref())?;
            return Ok(None);
        }
        Cmd::Emit(args) => {
            run_emit(args)?;
            return Ok(None);
        }
    };
    Ok(Some(report))
}

fn run_emit(args: EmitArgs) -> Result<()> {
    let folder: &Path = &args.folder;
    let project_name = args.project_name;
    let opts = emit::EmitOpts {
        project_name: project_name.unwrap_or_else(|| export::default_project_name(folder)),
        review_threshold: args.review_threshold,
        audio_layout: args.audio_layout,
        path_prefix: args.path_prefix,
        // filled in from the manifest once it is read
        root: String::new(),
        include_scratch: args.include_scratch,
        master_clips: args.master_clips,
    };
    export::run_emit(folder, &args.format, opts)
}
