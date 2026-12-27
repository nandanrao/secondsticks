//! The names of files that secondsticks makes while copying. Their ending is no known type, so `scan`
//! never catalogs them.

use crate::core::names::NameKey;
use crate::core::tree::Place;

const PARTIAL: &str = ".secondsticks-partial-";
const MISMATCH: &str = ".secondsticks-mismatch-";
const DIGITS: usize = 32;

/// The name a copy has until it is proven, in the folder it is going to. It depends only on where it is
/// going, so the next copy to the same place finds it and starts again, even if the source has changed.
pub fn partial_name(to: &Place) -> String {
    format!("{PARTIAL}{}", tag(to))
}

/// The name given to a copy that read back differently. It is kept for a person to look at, and
/// while it is there nothing is copied to that place.
pub fn mismatch_name(to: &Place) -> String {
    format!("{MISMATCH}{}", tag(to))
}

/// Whether a file of this name is a copy that was not finished. One that read back differently is not:
/// nothing here ever removes it.
pub fn is_unfinished(name: &str) -> bool {
    name.strip_prefix(PARTIAL).is_some_and(|tag| {
        tag.len() == DIGITS && tag.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn tag(to: &Place) -> String {
    let path = NameKey::new(to.path.as_str());
    let text = format!("{}\0{}", to.drive, path.as_str());
    blake3::hash(text.as_bytes()).to_hex()[..DIGITS].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drive::{DriveId, DrivePath};
    use crate::core::media::{file_type, FileType};

    #[test]
    fn names_belong_to_one_place_and_are_never_cataloged() {
        let to = |path: &str| Place {
            drive: DriveId::new("00000000-0000-0000-0000-000000000001").unwrap(),
            path: DrivePath::new(path).unwrap(),
        };
        let name = partial_name(&to("D/A.MOV"));
        assert_eq!(name, partial_name(&to("d/A.MOV")));
        assert_ne!(name, partial_name(&to("E/A.MOV")));
        let mismatch = mismatch_name(&to("D/A.MOV"));
        for name in [&name, &mismatch] {
            assert_eq!(file_type(name), FileType::Other(String::new()));
            assert!(!is_unfinished(&format!("{name}.mov")));
        }
        assert!(is_unfinished(&name));
        assert!(!is_unfinished(&mismatch));
        for other in [".secondsticks-partial-", "secondsticks-parked-1-A.MOV", "A"] {
            assert!(!is_unfinished(other));
        }
    }
}
