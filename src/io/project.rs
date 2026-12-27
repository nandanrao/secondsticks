//! A film's project folder: finding it, and starting one (plan §3, §5.1).

use crate::core::settings::{self, Settings};
use crate::io::store::Store;
use anyhow::{bail, Context, Result};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

const DATABASE: &str = "secondsticks.db";
const SETTINGS: &str = "secondsticks.yaml";

#[derive(Debug)]
pub struct Project {
    root: PathBuf,
}

impl Project {
    /// The project in this folder or the nearest one above it.
    pub fn find(start: &Path) -> Result<Self> {
        match root_above(start)? {
            Some(root) => Ok(Self { root }),
            None => bail!(
                "no project in {} or any folder above it; run `secondsticks init` in the film's folder",
                start.display()
            ),
        }
    }

    pub fn init(folder: &Path) -> Result<Self> {
        if let Some(root) = root_above(folder)? {
            bail!("there is already a project in {}", root.display());
        }
        let root = folder.canonicalize()?;
        let name = root
            .file_name()
            .context("cannot start a project at the top of a drive")?;
        let text = settings::template(&name.to_string_lossy())?;
        settings::parse(&text).context("the new settings file would not be valid")?;

        let project = Self { root };
        Store::create(&project.database())?;
        if let Err(e) = write_new(&project.settings_file(), &text) {
            std::fs::remove_file(project.database())
                .context("removing the database of a project that could not be started")?;
            return Err(e);
        }
        Ok(project)
    }

    pub fn settings(&self) -> Result<Settings> {
        let path = self.settings_file();
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        settings::parse(&text).with_context(|| format!("problem in {}", path.display()))
    }

    pub fn store(&self) -> Result<Store> {
        Store::open(&self.database())
    }

    pub fn database(&self) -> PathBuf {
        self.root.join(DATABASE)
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join(SETTINGS)
    }

    /// Files made for people and other programs.
    pub fn out(&self) -> PathBuf {
        self.root.join("out")
    }

    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }
}

/// Either file marks a project, so one that has lost its database is reported, not started again.
fn root_above(start: &Path) -> Result<Option<PathBuf>> {
    let start = start
        .canonicalize()
        .with_context(|| format!("cannot open {}", start.display()))?;
    Ok(start
        .ancestors()
        .find(|dir| dir.join(DATABASE).exists() || dir.join(SETTINGS).exists())
        .map(Path::to_path_buf))
}

fn write_new(path: &Path, text: &str) -> Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_makes_a_project_found_from_inside_it() {
        let dir = tempfile::tempdir().unwrap();
        let film = dir.path().join("MY FILM ");
        let inner = film.join("out/deep");
        std::fs::create_dir_all(&inner).unwrap();
        assert!(Project::find(&inner).is_err());

        Project::init(&film).unwrap();
        let project = Project::find(&inner).unwrap();
        assert_eq!(project.settings().unwrap().film.name, "MY FILM ");
        project.store().unwrap();
        let mut names: Vec<_> = std::fs::read_dir(&film)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["out", DATABASE, SETTINGS]);
    }

    #[test]
    fn init_refuses_a_second_project_here_or_below() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        Project::init(dir.path()).unwrap();
        let before = std::fs::read(dir.path().join(SETTINGS)).unwrap();
        for folder in [dir.path(), &inner] {
            let error = Project::init(folder).unwrap_err().to_string();
            assert!(error.contains("already a project"), "{error}");
        }
        assert_eq!(std::fs::read(dir.path().join(SETTINGS)).unwrap(), before);
        assert_eq!(std::fs::read_dir(&inner).unwrap().count(), 0);
    }

    #[test]
    fn a_lost_database_is_reported_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        Project::init(dir.path()).unwrap();
        std::fs::remove_file(dir.path().join(DATABASE)).unwrap();
        assert!(Project::find(dir.path()).unwrap().store().is_err());
        assert!(Project::init(dir.path()).is_err());
        assert!(!dir.path().join(DATABASE).exists());
    }

    #[test]
    fn bad_settings_name_the_file_and_line() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path()).unwrap();
        std::fs::write(project.settings_file(), "film:\n  nmae: X\n").unwrap();
        let error = format!("{:#}", project.settings().unwrap_err());
        assert!(
            error.contains(SETTINGS) && error.contains("line 2"),
            "{error}"
        );
    }
}
