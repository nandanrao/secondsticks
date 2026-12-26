//! Recursive folder walk with the ignore rules from plan §5.2.

use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const IGNORED_EXT: &[&str] = &[
    "xmp", "thm", "cpf", "txt", "md", "json", "csv", "xml", "html", "log", "ds_store", "sqlite",
    "pek", "cfa", "bim", "sec", "ppn", "modd", "moff", "xml_", "idx", "db", "ini", "plist",
];

const MEDIA_EXT: &[&str] = &[
    "mov", "mp4", "m4v", "mxf", "mts", "m2ts", "avi", "mkv", "mpg", "mpeg", "webm", "braw", "r3d",
    "wav", "bwf", "aif", "aiff", "aifc", "caf", "flac", "mp3", "m4a", "aac", "ogg", "opus", "w64",
    "rf64",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Walk {
    pub media: Vec<Media>,
    /// Everything else, counted by extension, so nothing is passed over in silence.
    pub ignored: BTreeMap<String, usize>,
}

/// Every video and audio file under `root`, sorted. Fails if any folder cannot be read, because its
/// files would look missing. Hidden files and folders are skipped, and links are not followed.
pub fn media(root: &Path) -> Result<Walk> {
    let mut found = Walk::default();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let reading = || format!("cannot read the folder {}", folder.display());
        for entry in std::fs::read_dir(&folder).with_context(reading)? {
            let entry = entry.with_context(reading)?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let facts = entry
                .metadata()
                .with_context(|| format!("cannot read {}", path.display()))?;
            if facts.is_dir() {
                folders.push(path);
                continue;
            }
            let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
            let extension = extension.unwrap_or_else(|| "no extension".into());
            if facts.is_symlink() {
                *found.ignored.entry("link".into()).or_default() += 1;
            } else if MEDIA_EXT.contains(&extension.as_str()) {
                ensure!(
                    path.to_str().is_some(),
                    "{} is not a name this program can store",
                    path.display()
                );
                found.media.push(Media {
                    path,
                    size: facts.len(),
                });
            } else {
                *found.ignored.entry(extension).or_default() += 1;
            }
        }
    }
    found.media.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

/// Depth-first, sorted for determinism. Skips dotfiles and `.secondsticks/`.
pub fn media_candidates(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    visit(root, &mut out)?;
    out.sort();
    Ok(out)
}

fn visit(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries =
        std::fs::read_dir(dir).with_context(|| format!("reading directory {}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            visit(&p, out)?;
        } else if !is_ignored(&p) {
            out.push(p);
        }
    }
    Ok(())
}

fn is_ignored(p: &Path) -> bool {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()) {
        Some(ext) => IGNORED_EXT.contains(&ext.as_str()),
        None => true, // no extension — not media we can probe meaningfully
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn finds_media_and_counts_the_rest() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("b/.hidden")).unwrap();
        for name in [
            "b/A.MP4",
            "a.wav",
            "._a.wav",
            "b/.hidden/x.wav",
            "b/clip.XML",
            "README",
        ] {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        std::os::unix::fs::symlink(dir.path().join("a.wav"), dir.path().join("link.wav")).unwrap();
        let found = media(dir.path()).unwrap();
        let paths: Vec<_> = found
            .media
            .iter()
            .map(|m| m.path.strip_prefix(dir.path()).unwrap())
            .collect();
        assert_eq!(paths, [Path::new("a.wav"), Path::new("b/A.MP4")]);
        let ignored = [("link", 1), ("no extension", 1), ("xml", 1)];
        assert_eq!(
            found.ignored,
            ignored.map(|(e, n)| (e.to_string(), n)).into()
        );
    }

    #[test]
    fn an_unreadable_folder_stops_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let result = media(dir.path());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.unwrap_err().to_string().contains("locked"));
    }
}
