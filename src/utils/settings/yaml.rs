//! `secondsticks.yaml`, checked strictly: a typo stops the command instead of being ignored (plan §5.1).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use serde::Deserialize;

pub const TEMPLATE: &str = include_str!("template.yaml");

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub film: Film,
    #[serde(default)]
    pub folders: Folders,
    pub models: Models,
    #[serde(default)]
    pub proxies_as_originals: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Film {
    pub name: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub vocabulary: Vec<String>,
    pub scenes: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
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

/// The error says which line is wrong.
pub fn parse(yaml: &str) -> Result<Settings, String> {
    serde_saphyr::from_str(yaml).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_is_valid_and_leaves_the_folders_to_fill_in() {
        let settings = parse(TEMPLATE).unwrap();
        assert_eq!(settings.folders, Folders::default());
        assert!(!settings.proxies_as_originals);
    }

    #[test]
    fn a_misspelt_setting_is_refused_with_its_line() {
        let yaml = TEMPLATE.replace("proxies_as_originals", "proxys_as_originals");
        let line = 1 + yaml.lines().position(|l| l.starts_with("proxys")).unwrap();
        let error = parse(&yaml).unwrap_err();
        assert!(error.contains("proxys_as_originals"), "{error}");
        assert!(error.contains(&format!("line {line}")), "{error}");
    }

    #[test]
    fn a_value_of_the_wrong_type_is_refused_with_its_line() {
        let yaml = TEMPLATE.replace("proxies_as_originals: false", "proxies_as_originals: maybe");
        let line = 1 + yaml.lines().position(|l| l.contains("maybe")).unwrap();
        let error = parse(&yaml).unwrap_err();
        assert!(error.contains(&format!("line {line}")), "{error}");
    }

    #[test]
    fn a_nested_typo_is_refused_too() {
        let error = parse(&TEMPLATE.replace("  camera:", "  camra:")).unwrap_err();
        assert!(error.contains("camra"), "{error}");
    }
}
