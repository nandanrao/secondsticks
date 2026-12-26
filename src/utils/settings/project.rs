//! A film's project folder: the database and the settings (plan §3, §5.1).

use crate::utils::database::Store;
use crate::utils::settings::folders::Layout;
use crate::utils::settings::yaml::{self, Settings};
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::path::{Path, PathBuf};

const DATABASE: &str = "secondsticks.db";
const SETTINGS: &str = "secondsticks.yaml";

pub struct Project {
    pub root: PathBuf,
    pub database: PathBuf,
    pub settings: Settings,
    pub layout: Layout,
    /// Valid scenes, if the film has a list.
    pub scenes: Vec<String>,
}

impl Project {
    /// Find the project in this folder or one above it, and check its settings.
    pub fn find(from: &Path) -> Result<Project> {
        let root = root_above(from).ok_or_else(|| {
            anyhow!(
                "no film project in {} or any folder above it; run `secondsticks init` in a new folder",
                from.display()
            )
        })?;
        let path = root.join(SETTINGS);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let settings = yaml::parse(&text).map_err(|e| anyhow!("{}: {e}", path.display()))?;
        let mut scenes = Vec::new();
        if let Some(name) = &settings.film.scenes {
            let list = root.join(name);
            let text = std::fs::read_to_string(&list).with_context(|| {
                format!("{}: scenes: reading {}", path.display(), list.display())
            })?;
            let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
            scenes.extend(lines.map(str::to_string));
        }
        let folders = &settings.folders;
        let layout = Layout::parse(folders.camera.as_deref(), folders.sound.as_deref())
            .map_err(|e| anyhow!("{}: {e}", path.display()))?;
        Ok(Project {
            root: root.to_path_buf(),
            database: root.join(DATABASE),
            settings,
            layout,
            scenes,
        })
    }

    /// Start a film in an empty folder.
    pub fn create(folder: &Path) -> Result<()> {
        if let Some(root) = root_above(folder) {
            bail!("there is already a film project in {}", root.display());
        }
        let mut entries =
            std::fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))?;
        let is_visible = |name: &str| !name.starts_with('.');
        ensure!(
            !entries.any(|e| e.is_ok_and(|e| is_visible(&e.file_name().to_string_lossy()))),
            "{} is not empty; start a film in a new folder",
            folder.display()
        );
        std::fs::write(folder.join(SETTINGS), yaml::TEMPLATE)?;
        Store::create(&folder.join(DATABASE))
    }
}

fn root_above(from: &Path) -> Option<&Path> {
    from.ancestors()
        .find(|folder| folder.join(DATABASE).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn a_new_project_is_found_from_a_folder_inside_it() {
        let dir = TempDir::new().unwrap();
        assert!(Project::find(dir.path()).is_err());
        Project::create(dir.path()).unwrap();
        let inside = dir.path().join("work/slates");
        std::fs::create_dir_all(&inside).unwrap();
        assert_eq!(
            Project::find(&inside).unwrap().database,
            dir.path().join(DATABASE)
        );
        assert!(
            Project::create(&inside).is_err(),
            "a project inside a project"
        );
    }

    #[test]
    fn a_film_starts_only_in_an_empty_folder() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        assert!(Project::create(dir.path()).is_err());
        assert!(!dir.path().join(DATABASE).exists());
    }

    #[test]
    fn a_scene_list_that_is_not_there_is_reported() {
        let dir = TempDir::new().unwrap();
        Project::create(dir.path()).unwrap();
        let path = dir.path().join(SETTINGS);
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("  scenes:", "  scenes: scenes.txt");
        std::fs::write(&path, text).unwrap();
        let error = Project::find(dir.path()).err().unwrap().to_string();
        assert!(error.contains("scenes.txt"), "{error}");
    }
}
