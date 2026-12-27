//! The film's settings file, `secondsticks.yaml` (plan §5.1).

use anyhow::{bail, Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub film: Film,
    /// How offloads are laid out. Only `days` needs it.
    pub folders: Option<Folders>,
    pub models: Models,
    #[serde(default)]
    pub proxies_as_originals: bool,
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
    fn commented_folder_example_is_valid_once_uncommented() {
        let text = template("x").unwrap();
        let text = ["folders:", "  camera:", "  sound:"]
            .iter()
            .fold(text, |t, key| t.replace(&format!("# {key}"), key));
        let folders = parse(&text).unwrap().folders.unwrap();
        assert_eq!(folders.sound.as_deref(), Some("A02_AUDIO/DAY {day}/**"));
    }
}
