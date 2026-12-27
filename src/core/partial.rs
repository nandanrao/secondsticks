//! The names of files that secondsticks makes while copying. Their ending is no known type, so `scan`
//! never catalogs them.

use crate::core::location::FileId;
use crate::core::names::NameKey;
use crate::core::tree::Place;

const PARTIAL: &str = ".secondsticks-partial-";
const MISMATCH: &str = ".secondsticks-mismatch-";
const DIGITS: usize = 32;

/// The name a copy has until it is proven, in the folder it is going to. It depends on the file and on
/// where it is going, so it can only be the start of this one copy.
pub fn partial_name(file: &FileId, to: &Place) -> String {
    format!("{PARTIAL}{}", tag(file, to))
}

/// The name given to a copy that read back differently. It is kept for a person to look at, and
/// while it is there the copy is not tried again.
pub fn mismatch_name(file: &FileId, to: &Place) -> String {
    format!("{MISMATCH}{}", tag(file, to))
}

/// Whether a file of this name was left by a copy, of either kind.
pub fn is_left_by_a_copy(name: &str) -> bool {
    [PARTIAL, MISMATCH].iter().any(|start| {
        name.strip_prefix(start).is_some_and(|tag| {
            tag.len() == DIGITS && tag.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
    })
}

fn tag(file: &FileId, to: &Place) -> String {
    let path = NameKey::new(to.path.as_str());
    let text = format!("{file}\0{}\0{}", to.drive, path.as_str());
    blake3::hash(text.as_bytes()).to_hex()[..DIGITS].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drive::{DriveId, DrivePath};
    use crate::core::media::{file_type, FileType};

    #[test]
    fn names_belong_to_one_copy_and_are_never_cataloged() {
        let to = |path: &str| Place {
            drive: DriveId::new("00000000-0000-0000-0000-000000000001").unwrap(),
            path: DrivePath::new(path).unwrap(),
        };
        let file = |id: &str| FileId::new(id).unwrap();
        let name = partial_name(&file("a"), &to("D/A.MOV"));
        assert_eq!(name, partial_name(&file("a"), &to("d/A.MOV")));
        assert_ne!(name, partial_name(&file("b"), &to("D/A.MOV")));
        assert_ne!(name, partial_name(&file("a"), &to("E/A.MOV")));
        for name in [name, mismatch_name(&file("a"), &to("D/A.MOV"))] {
            assert_eq!(file_type(&name), FileType::Other(String::new()));
            assert!(is_left_by_a_copy(&name));
            assert!(!is_left_by_a_copy(&format!("{name}.mov")));
        }
        assert!(!is_left_by_a_copy(".secondsticks-partial-"));
        assert!(!is_left_by_a_copy("secondsticks-parked-1-A.MOV"));
    }
}
