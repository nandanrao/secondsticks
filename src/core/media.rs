//! What a scan looks at, told apart from everything else by name alone (plan §5.2).

/// The version of the lists below. A scan saves it, because it says nothing about types that were not
/// on the list then. Raise it whenever a type is added.
pub const TYPES_VERSION: u32 = 2;

/// Camera, delivery and proxy formats. `ts` is left out: on these drives it is more likely code.
const VIDEO: &[&str] = &[
    "3gp", "avi", "braw", "crm", "dav", "dv", "f4v", "flv", "insv", "lrf", "lrv", "m2t", "m2ts",
    "m2v", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "mts", "mxf", "nev", "ogv", "qt", "r3d",
    "rmf", "vob", "webm", "wmv", "ari", "arx", "cine",
];

const AUDIO: &[&str] = &[
    "aac", "ac3", "aif", "aifc", "aiff", "amr", "bwf", "caf", "flac", "m4a", "mp3", "ogg", "opus",
    "rf64", "w64", "wav", "wma",
];

/// What cameras and recorders write next to their footage, and lists of checksums.
const COMPANION: &[&str] = &["cpf", "hprj", "mhl", "mif", "txt", "xml"];

/// Folders macOS and Windows keep at the top of a drive for themselves, including their trash.
const SYSTEM_FOLDERS: &[&str] = &[
    ".Trashes",
    ".Spotlight-V100",
    ".fseventsd",
    ".TemporaryItems",
    "$RECYCLE.BIN",
    "System Volume Information",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Video,
    Audio,
    Companion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileType {
    /// Cataloged. What kind it is changes nothing about how it is handled.
    Known(Kind),
    /// A `._` file, where macOS keeps extra details of the file it is named after. It can carry a
    /// media extension but never holds media.
    AppleDouble,
    /// Its extension in lower case, empty if it has none.
    Other(String),
}

pub fn file_type(name: &str) -> FileType {
    if name.starts_with("._") {
        return FileType::AppleDouble;
    }
    let extension = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => extension.to_lowercase(),
        _ => String::new(),
    };
    let on = |list: &[&str]| list.contains(&extension.as_str());
    if on(VIDEO) {
        FileType::Known(Kind::Video)
    } else if on(AUDIO) {
        FileType::Known(Kind::Audio)
    } else if on(COMPANION) && !name.starts_with('.') {
        FileType::Known(Kind::Companion)
    } else {
        FileType::Other(extension)
    }
}

pub fn is_companion(name: &str) -> bool {
    file_type(name) == FileType::Known(Kind::Companion)
}

/// Whether a folder at the top of a drive belongs to the system. Anywhere else, such a name is
/// just a name.
pub fn is_system_folder(name: &str) -> bool {
    SYSTEM_FOLDERS.contains(&name) || name.starts_with(".DocumentRevisions-V100")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_is_known_by_extension_in_any_case() {
        for name in [
            "A.MXF",
            "a.mp4",
            "A.Mov",
            "x.avi",
            "x.MTS",
            "x.m4v",
            "x.dv",
            "69A_001_Tr1.WAV",
            "x.bwf",
            "x.aif",
            "x.AIFF",
            "x.mp3",
            "x.m4a",
            ".hidden.mov",
            "a.b.wav",
            " .wav",
        ] {
            let FileType::Known(kind) = file_type(name) else {
                panic!("{name}");
            };
            assert_ne!(kind, Kind::Companion, "{name}");
        }
    }

    #[test]
    fn companions_are_known_unless_hidden() {
        for name in [
            "A028C001M01.XML",
            "a.cpf",
            "x.MIF",
            "F3.hprj",
            "a.mhl",
            "md5sums.txt",
        ] {
            assert_eq!(file_type(name), FileType::Known(Kind::Companion), "{name}");
        }
        assert_eq!(file_type(".hidden.txt"), FileType::Other("txt".into()));
        assert_eq!(file_type("._A.XML"), FileType::AppleDouble);
    }

    #[test]
    fn a_new_type_needs_a_new_version() {
        let types = [VIDEO, AUDIO, COMPANION].map(<[_]>::len);
        assert_eq!(
            (TYPES_VERSION, types),
            (2, [33, 17, 6]),
            "after changing a list, raise the version, or old scans count as having looked for the new type"
        );
    }

    #[test]
    fn everything_else_is_named_by_its_extension() {
        let other = |text: &str| FileType::Other(text.into());
        assert_eq!(file_type("Cut 3.PRPROJ"), other("prproj"));
        assert_eq!(file_type("README"), other(""));
        assert_eq!(file_type(".DS_Store"), other(""));
        assert_eq!(file_type(".wav"), other(""));
        assert_eq!(file_type("mov"), other(""));
        assert_eq!(file_type("A.mov "), other("mov "));
        assert_eq!(file_type("._A.MOV"), FileType::AppleDouble);
    }

    #[test]
    fn only_the_systems_own_folders_are_left_out() {
        assert!(is_system_folder(".Trashes"));
        assert!(is_system_folder(".DocumentRevisions-V100-bad-1"));
        for name in ["TRASH", "Trash", "trashes", ".hidden", "DAY 1"] {
            assert!(!is_system_folder(name), "{name}");
        }
    }
}
