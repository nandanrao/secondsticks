//! When two names are the same to a Mac disk. HFS+ and default APFS ignore case and treat the two
//! spellings of an accented letter as one, so names are compared by a key and kept as they were given.

use crate::core::drive::DrivePath;
use caseless::default_case_fold_str;
use std::borrow::Borrow;
use unicode_normalization::UnicodeNormalization;

/// Two paths with the same key cannot both be on one disk. This is the rule of APFS: HFS+ tells a few
/// more names apart, such as `ß` and `ss`, so for those this is stricter than needed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NameKey(String);

impl NameKey {
    pub fn new(path: &str) -> Self {
        Self(decomposed(&default_case_fold_str(&decomposed(path))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The keys of the folders it is in, outermost first, without the top of the drive.
    pub fn folders(&self) -> impl Iterator<Item = &str> {
        folders(&self.0)
    }
}

impl Borrow<str> for NameKey {
    fn borrow(&self) -> &str {
        &self.0
    }
}

/// The folders a path is in, outermost first, without the top of the drive.
pub fn folders(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(end, _)| &path[..end])
}

/// The text with every accent in its long spelling. Case is kept.
pub fn decomposed(text: &str) -> String {
    text.nfd().collect()
}

/// The same for two paths that differ at most in accent spelling, or in the case of their folders.
/// Renaming a file cannot change the case of a folder that is already there.
pub fn place_key(path: &DrivePath) -> (NameKey, String) {
    (NameKey::new(path.folder()), decomposed(path.name()))
}

const PARKED: &str = "secondsticks-parked-";

/// A temporary name for a file. The whole of its own name comes last, so its extension stays, and with it
/// what scan makes of the file.
pub fn parked_name(name: &str, number: usize) -> String {
    format!("{PARKED}{number}-{}", name_before_parking(name))
}

pub fn is_parked(name: &str) -> bool {
    name_before_parking(name) != name
}

/// The name a file had before it was parked, or its name now if it is not parked.
pub fn name_before_parking(name: &str) -> &str {
    name.strip_prefix(PARKED)
        .and_then(|rest| rest.split_once('-'))
        .filter(|(number, name)| number.parse::<usize>().is_ok() && !name.is_empty())
        .map_or(name, |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_case_and_accent_spelling() {
        // Each pair was tried on an APFS disk.
        let same = [
            ("DAY 1/A.MOV", "day 1/a.mov"),
            ("caf\u{e9}", "cafe\u{301}"),
            ("CAF\u{c9}", "cafe\u{301}"),
            ("\u{df}", "ss"),
            ("\u{3a3}", "\u{3c2}"),
            ("a\u{323}\u{301}", "a\u{301}\u{323}"),
        ];
        for (a, b) in same {
            assert_eq!(NameKey::new(a), NameKey::new(b), "{a} {b}");
        }
        for (a, b) in [("e", "\u{e9}"), ("\u{131}", "i"), ("A ", "A")] {
            assert_ne!(NameKey::new(a), NameKey::new(b), "{a} {b}");
        }
    }

    #[test]
    fn a_parked_name_keeps_the_name_it_had() {
        let parked = parked_name("A-1.MOV", 1);
        assert_eq!(parked, "secondsticks-parked-1-A-1.MOV");
        assert_eq!(name_before_parking(&parked), "A-1.MOV");
        assert_eq!(parked_name(&parked, 2), "secondsticks-parked-2-A-1.MOV");
        for name in ["A.MOV", "secondsticks-parked-x-A", "secondsticks-parked-1-"] {
            assert_eq!(name_before_parking(name), name);
        }
    }

    #[test]
    fn folders_are_listed_from_the_top() {
        assert_eq!(folders("A/B/C.mov").collect::<Vec<_>>(), ["A", "A/B"]);
        assert_eq!(folders("C.mov").count(), 0);
    }
}
