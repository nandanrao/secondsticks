//! The key for Gemini: from the environment, or a `.env` file. Never from the settings, which get shared.

use anyhow::{bail, Context, Result};
use std::path::Path;

const NAME: &str = "GEMINI_API_KEY";

/// Looks for `.env` in the project folder, then in each folder above it.
pub fn gemini(project: &Path) -> Result<String> {
    if let Some(key) = std::env::var(NAME).ok().filter(|k| !k.trim().is_empty()) {
        return Ok(key.trim().to_string());
    }
    for path in project.ancestors().map(|folder| folder.join(".env")) {
        if path.is_file() {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            if let Some(key) = in_file(&text) {
                return Ok(key);
            }
        }
    }
    bail!(
        "no {NAME} in the environment, or in a .env file in {} or a folder above it",
        project.display()
    )
}

fn in_file(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (name, value) = line.split_once('=')?;
        let value = value.trim().trim_matches(['"', '\'']);
        (name.trim() == NAME && !value.is_empty()).then(|| value.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_key_from_a_file() {
        assert_eq!(
            in_file("A=1\nexport GEMINI_API_KEY=\"abc\"\n"),
            Some("abc".into())
        );
        assert_eq!(in_file("#GEMINI_API_KEY=abc\nGEMINI_API_KEY="), None);
    }
}
