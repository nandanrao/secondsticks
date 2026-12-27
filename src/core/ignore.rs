//! The user's one list of folders that a backup skips, whatever the reason (plan §5.1).

use crate::core::copies::CurrentCopy;
use crate::core::drive::{find_drive, DriveId, DrivePath, KnownDrive};
use crate::core::names::NameKey;
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

/// The entries of the list, with their drives looked up.
#[derive(Debug, Clone, Default)]
pub struct IgnoreList(Vec<Pattern>);

#[derive(Debug, Clone)]
struct Pattern {
    text: String,
    /// `None` means every drive.
    drive: Option<DriveId>,
    parts: Vec<String>,
}

impl IgnoreList {
    /// Fails if a drive is not known or its name is not the only one: skipping the wrong files would
    /// lose them quietly.
    pub fn new(patterns: &[String], drives: &[KnownDrive]) -> Result<Self> {
        let parse = |text: &String| {
            let (drive, parts) = split(text)?;
            let drive = drive
                .map(|name| find_drive(drives, name).map(|d| d.drive.id.clone()))
                .transpose()
                .with_context(|| format!("in ignore: {text:?}"))?;
            Ok(Pattern {
                text: text.clone(),
                drive,
                parts,
            })
        };
        patterns.iter().map(parse).collect::<Result<_>>().map(Self)
    }

    /// Whether an entry fits the file or a folder it is in.
    pub fn covers(&self, drive: &DriveId, path: &DrivePath) -> bool {
        !self.fitting(drive, path).is_empty()
    }

    /// Entries that fit none of these files, as they were written.
    pub fn unused(&self, copies: &[CurrentCopy]) -> Vec<&str> {
        let places = copies.iter().map(|c| &c.location);
        let used: BTreeSet<usize> = places
            .flat_map(|l| self.fitting(&l.drive, &l.path))
            .collect();
        let entries = self.0.iter().enumerate();
        entries
            .filter(|(i, _)| !used.contains(i))
            .map(|(_, p)| p.text.as_str())
            .collect()
    }

    fn fitting(&self, drive: &DriveId, path: &DrivePath) -> Vec<usize> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let key = NameKey::new(path.as_str());
        let parts: Vec<&str> = key.as_str().split('/').collect();
        self.0
            .iter()
            .enumerate()
            .filter(|(_, p)| p.drive.as_ref().map_or(true, |d| d == drive))
            .filter(|(_, p)| fits_start(&p.parts, &parts))
            .map(|(i, _)| i)
            .collect()
    }
}

/// What can be checked without knowing the drives.
pub fn check(pattern: &str) -> Result<()> {
    split(pattern).map(|_| ())
}

fn split(text: &str) -> Result<(Option<&str>, Vec<String>)> {
    let (drive, path) = match text.split_once(':') {
        Some(("*", path)) => (None, path),
        Some((drive, path)) => (Some(drive), path),
        None => (None, text),
    };
    let parts: Vec<String> = path
        .split('/')
        .map(|part| NameKey::new(part).as_str().to_string())
        .collect();
    let plain = parts.iter().all(|p| !matches!(p.as_str(), "" | "." | ".."));
    ensure!(
        plain && drive != Some(""),
        "ignore: {text:?} should be a folder from the top of a drive, like \"BF_2:Proxies\" or \"**/Proxies\""
    );
    ensure!(
        parts.iter().any(|p| p.chars().any(|c| c != '*')),
        "ignore: {text:?} would skip everything"
    );
    Ok((drive, parts))
}

/// Whether the pattern fits the path or anything above it.
fn fits_start(pattern: &[String], path: &[&str]) -> bool {
    let Some((first, rest)) = pattern.split_first() else {
        return true;
    };
    if first == "**" {
        return (0..=path.len()).any(|skipped| fits_start(rest, &path[skipped..]));
    }
    path.split_first()
        .is_some_and(|(name, below)| fits_name(first, name) && fits_start(rest, below))
}

/// `*` stands for any part of one name.
fn fits_name(pattern: &str, name: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else {
        return pattern == name;
    };
    name.strip_prefix(start).is_some_and(|left| {
        let ends = left.char_indices().map(|(i, _)| i).chain([left.len()]);
        ends.into_iter().any(|i| fits_name(rest, &left[i..]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drive::Drive;

    fn known(n: u8, label: &str) -> KnownDrive {
        KnownDrive {
            drive: Drive {
                id: DriveId::new(&format!("00000000-0000-0000-0000-0000000000{n:02}")).unwrap(),
                label: label.into(),
                filesystem: "apfs".into(),
                capacity: 1,
            },
            role: None,
            last_full_scan: None,
        }
    }

    fn covers(pattern: &str, drive: usize, path: &str) -> bool {
        let drives = [known(1, "BF_1"), known(2, "BF_2")];
        let ignore = IgnoreList::new(&[pattern.to_string()], &drives).unwrap();
        ignore.covers(&drives[drive - 1].drive.id, &DrivePath::new(path).unwrap())
    }

    #[test]
    fn a_pattern_covers_all_that_is_inside() {
        for (pattern, path) in [
            ("Proxies", "Proxies/a/b.mov"),
            ("BF_1:proxies", "PROXIES/b.mov"),
            ("*:A/Proxies", "A/Proxies/b.mov"),
            ("**/Transcodes", "x/y/Transcodes/b.mov"),
            ("**/Transcodes", "Transcodes/b.mov"),
            ("x/**/T", "x/T/b.mov"),
            ("x/**/T", "x/1/2/T/b.mov"),
            ("x/* Proxy*", "x/Premiere Proxy 2/b.mov"),
            ("caf\u{e9}", "cafe\u{301}/b.mov"),
            ("x/bad.mov", "x/bad.mov"),
            ("DAY 1 ", "DAY 1 /b.mov"),
        ] {
            assert!(covers(pattern, 1, path), "{pattern} {path}");
        }
        for (pattern, path) in [
            ("Proxies", "A/Proxies/b.mov"),
            ("Proxies", "Proxies 2/b.mov"),
            ("BF_2:Proxies", "Proxies/b.mov"),
            ("x/*/T", "x/T/b.mov"),
            ("DAY 1", "DAY 1 /b.mov"),
        ] {
            assert!(!covers(pattern, 1, path), "{pattern} {path}");
        }
        assert!(covers("BF_2:Proxies", 2, "Proxies/b.mov"));
    }

    #[test]
    fn a_pattern_that_is_unclear_or_covers_everything_is_refused() {
        for bad in [
            "",
            "BF_1:",
            "*",
            "**",
            "BF_1:*/**",
            "/A",
            "A/",
            "A//B",
            "../A",
            ":A",
        ] {
            assert!(check(bad).is_err(), "{bad:?}");
        }
        let twins = [known(1, "BF_1"), known(2, "BF_1")];
        for unclear in ["BF_1:A", "BF_9:A"] {
            assert!(IgnoreList::new(&[unclear.to_string()], &twins).is_err());
        }
    }
}
