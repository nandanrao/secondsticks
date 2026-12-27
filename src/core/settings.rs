//! The film's settings file, `secondsticks.yaml` (plan §5.1).

use crate::core::{backup, ignore};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub film: Film,
    /// How offloads are laid out. Only `days` needs it.
    pub folders: Option<Folders>,
    pub models: Models,
    #[serde(default)]
    pub proxies_as_originals: bool,
    /// By name, for `backup <name>`.
    #[serde(default)]
    pub backups: BTreeMap<String, Backup>,
    /// Folders that a backup skips, and that are not reported as gaps (`core::ignore`).
    #[serde(default)]
    pub ignore: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    pub copy: Vec<FolderPair>,
    /// More folders on the target that files may be moved out of.
    #[serde(default)]
    pub also_move_from: Vec<String>,
}

/// Each is a drive, a colon and a folder.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderPair {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Film {
    pub name: String,
    pub languages: Vec<String>,
    #[serde(default)]
    pub vocabulary: Vec<String>,
    pub scenes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folders {
    pub camera: Option<String>,
    pub sound: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Models {
    pub transcribe: String,
    pub read: String,
    pub look: String,
}

pub fn parse(yaml: &str) -> Result<Settings> {
    let settings: Settings = serde_saphyr::from_str(yaml)?;
    if settings.film.name.trim().is_empty() {
        bail!("film: name is empty");
    }
    for (name, b) in &settings.backups {
        let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
        if name.is_empty() || !name.chars().all(plain) {
            bail!("backups: {name:?} should have only letters, digits, - and _");
        }
        let pairs = b.copy.iter().flat_map(|p| [&p.from, &p.to]);
        for place in pairs.chain(&b.also_move_from) {
            backup::split(place).with_context(|| format!("in the backup {name:?}"))?;
        }
    }
    for pattern in &settings.ignore {
        ignore::check(pattern)?;
    }
    Ok(settings)
}

/// The file `init` writes: valid as it stands, with every setting explained.
pub fn template(film_name: &str) -> Result<String> {
    // A JSON string is also a YAML one, so any folder name is quoted safely.
    let name = serde_json::to_string(film_name).context("quoting the film's name")?;
    Ok(format!(
        r#"# Settings for this film. An unknown setting or a wrong value stops every command.

film:
  # The film's name.
  name: {name}
  # Languages spoken, as two-letter codes: [en, es]
  languages: [en]
  # Names and terms from the script, to help transcription: [Lupe, Joe]
  vocabulary: []
  # Optional: a file of valid scenes, one per line.
  # scenes: scenes.txt

# How offloads are laid out on a drive, so the shoot day can be read from the folder. Needed by
# `days`. Keep the quotes: {{ and * mean something in YAML.
# folders:
#   camera: "01_VIDEO/DAY {{day}}/*/{{roll}}/CLIP"
#   sound: "A02_AUDIO/DAY {{day}}/**"

models:
  # Turns speech into text.
  transcribe: gemini/gemini-helium
  # Reads transcripts to find slates and what they say.
  read: gemini/gemini-helium
  # Looks at frames to find slates and what they say.
  look: gemini/gemini-helium

# true when the camera files are elsewhere and their proxies stand in for them.
proxies_as_originals: false

# Backups, each with a name. `secondsticks backup film --plan` shows what one would do. A place is a
# drive's name, a colon and a folder; leave the folder empty for the whole drive.
# backups:
#   film:
#     copy:
#       - {{from: "BF_1:SHOOT", to: "Backup:SHOOT"}}
#     # Optional: old folders on the backup drive that files may be moved out of.
#     also_move_from: ["Backup:OLD"]

# Folders that backups skip, with all that is in them: files not worth keeping, and folders whose files
# are all in another folder too. * is any part of a name, ** any folders.
# ignore: ["BF_1:Proxies", "**/Transcodes"]
"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"film:
  name: Bad Feminist
  languages: [en, es]
  vocabulary: [Lupe, Joe]
  scenes: scenes.txt
folders:
  camera: "01_VIDEO/DAY {day}/*/{roll}/CLIP"
  sound: "A02_AUDIO/DAY {day}/**"
models:
  transcribe: gemini/gemini-helium
  read: gemini/gemini-helium
  look: gemini/gemini-helium
proxies_as_originals: false
"#;

    fn error(yaml: &str) -> String {
        format!("{:#}", parse(yaml).unwrap_err())
    }

    #[test]
    fn reads_the_plan_example() {
        let s = parse(FULL).unwrap();
        assert_eq!(s.film.languages, ["en", "es"]);
        assert_eq!(s.film.scenes.as_deref(), Some("scenes.txt"));
        let camera = s.folders.unwrap().camera.unwrap();
        assert_eq!(camera, "01_VIDEO/DAY {day}/*/{roll}/CLIP");
    }

    #[test]
    fn mistakes_name_their_line() {
        let cases = [
            ("  scenes: scenes.txt", "  scnes: scenes.txt", 5),
            ("proxies_as_originals: false", "proxys: false", 13),
            (
                "proxies_as_originals: false",
                "proxies_as_originals: maybe",
                13,
            ),
            ("  languages: [en, es]", "  languages: en", 3),
            ("  read: gemini/gemini-helium", "  read: [a, b]", 11),
            ("  languages: [en, es]", "   languages: [en, es]", 3),
        ];
        for (good, bad, line) in cases {
            let got = error(&FULL.replace(good, bad));
            assert!(got.contains(&format!("line {line}")), "{bad}: {got}");
        }
    }

    #[test]
    fn missing_setting_is_named() {
        let got = error(&FULL.replace("  look: gemini/gemini-helium\n", ""));
        assert!(got.contains("look"), "{got}");
    }

    #[test]
    fn template_is_valid_for_any_folder_name() {
        for name in [
            "BAD_FEMINIST",
            "12",
            "It's \"fine\": #1",
            "caf\u{e9} \\ {x}",
            "no",
        ] {
            let s = parse(&template(name).unwrap()).unwrap();
            assert_eq!(s.film.name, name);
            assert_eq!(s.folders, None);
        }
    }

    #[test]
    fn commented_backup_example_is_valid_once_uncommented() {
        let text = template("x").unwrap();
        let (start, end) = text.split_at(text.find("# backups:").unwrap());
        let uncommented = end.replace("\n# ", "\n").replacen("# ", "", 1);
        let kept = |line: &&str| !line.starts_with("Folders that") && !line.starts_with("are all");
        let end: Vec<&str> = uncommented.lines().filter(kept).collect();
        let settings = parse(&(start.to_string() + &end.join("\n"))).unwrap();
        let film = &settings.backups["film"];
        assert_eq!(film.copy[0].from, "BF_1:SHOOT");
        assert_eq!(film.also_move_from, ["Backup:OLD"]);
        assert_eq!(settings.ignore.len(), 2);
    }

    #[test]
    fn bad_backups_are_refused() {
        for bad in [
            "backups: {f: {copy: [{from: A, to: \"B:x\"}]}}",
            "backups: {\"a/b\": {copy: []}}",
            "backups: {f: {copy: [], move: []}}",
            "ignore: [\"*\"]",
        ] {
            assert!(parse(&format!("{FULL}{bad}\n")).is_err(), "{bad}");
        }
    }

    #[test]
    fn commented_folder_example_is_valid_once_uncommented() {
        let text = template("x").unwrap();
        let text = ["folders:", "  camera:", "  sound:"]
            .iter()
            .fold(text, |t, key| t.replace(&format!("# {key}"), key));
        let folders = parse(&text).unwrap().folders.unwrap();
        assert_eq!(folders.sound.as_deref(), Some("A02_AUDIO/DAY {day}/**"));
    }
}
