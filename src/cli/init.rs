//! `init`: starts a film (plan §5.1).

use crate::cli::{print_json, Report};
use crate::io::project::Project;
use anyhow::Result;
use std::path::Path;

pub fn run(folder: &Path, json: bool) -> Result<()> {
    let project = Project::init(folder)?;
    if json {
        return print_json(&Report::new("init", 1));
    }
    println!("created {}", project.database().display());
    println!("created {}", project.settings_file().display());
    println!("Next: check the settings file; it explains each setting.");
    Ok(())
}
