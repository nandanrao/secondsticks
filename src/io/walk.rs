//! Recursive folder walk with the ignore rules from plan §5.2.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

const IGNORED_EXT: &[&str] = &[
    "xmp", "thm", "cpf", "txt", "md", "json", "csv", "xml", "html", "log", "ds_store", "sqlite",
    "pek", "cfa", "bim", "sec", "ppn", "modd", "moff", "xml_", "idx", "db", "ini", "plist",
];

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
