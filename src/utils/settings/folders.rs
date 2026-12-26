//! Folder patterns: which shoot day and roll a file belongs to, from where it is (plan §5.3).

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq)]
enum Part {
    /// `**`
    AnyFolders,
    Name(Vec<Piece>),
}

#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Text(String),
    /// `*`
    Any,
    Day,
    Roll,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Match {
    pub day: String,
    pub roll: Option<String>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PatternError {
    #[error("folder pattern `{0}` has no {{day}}")]
    NoDay(String),
    #[error("folder pattern `{0}` uses {{{1}}} twice")]
    Twice(String, &'static str),
    #[error("folder pattern `{0}` has an unknown or unclosed {{…}}; use {{day}} or {{roll}}")]
    UnknownField(String),
    #[error("folder pattern `{0}` has an empty folder name")]
    Empty(String),
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Pattern, PatternError> {
        let mut parts = Vec::new();
        for folder in text.trim_matches('/').split('/') {
            parts.push(match folder {
                "" => return Err(PatternError::Empty(text.into())),
                "**" => Part::AnyFolders,
                _ => Part::Name(
                    pieces(folder).ok_or_else(|| PatternError::UnknownField(text.into()))?,
                ),
            });
        }
        let uses = |wanted: &Piece| {
            let names = parts.iter().filter_map(|p| match p {
                Part::Name(pieces) => Some(pieces),
                Part::AnyFolders => None,
            });
            names.flatten().filter(|p| *p == wanted).count()
        };
        match (uses(&Piece::Day), uses(&Piece::Roll)) {
            (0, _) => Err(PatternError::NoDay(text.into())),
            (2.., _) => Err(PatternError::Twice(text.into(), "day")),
            (_, 2..) => Err(PatternError::Twice(text.into(), "roll")),
            _ => Ok(Pattern { parts }),
        }
    }

    /// Compare with the end of the folder holding `path`. The shortest matching end wins.
    pub fn matches(&self, path: &str) -> Option<Match> {
        let mut folders: Vec<&str> = path.split('/').filter(|f| !f.is_empty()).collect();
        folders.pop();
        (0..=folders.len()).rev().find_map(|start| {
            let mut found = Match::default();
            match_folders(&self.parts, &folders[start..], &mut found).then_some(found)
        })
    }
}

fn pieces(folder: &str) -> Option<Vec<Piece>> {
    let mut found = Vec::new();
    let mut rest = folder;
    while !rest.is_empty() {
        let next = rest.find(['*', '{', '}']).unwrap_or(rest.len());
        if next > 0 {
            found.push(Piece::Text(rest[..next].to_string()));
            rest = &rest[next..];
            continue;
        }
        let (piece, length) = if rest.starts_with('*') {
            (Piece::Any, 1)
        } else if rest.starts_with("{day}") {
            (Piece::Day, 5)
        } else if rest.starts_with("{roll}") {
            (Piece::Roll, 6)
        } else {
            return None;
        };
        found.push(piece);
        rest = &rest[length..];
    }
    Some(found)
}

fn match_folders(parts: &[Part], folders: &[&str], found: &mut Match) -> bool {
    match parts.split_first() {
        None => folders.is_empty(),
        Some((Part::AnyFolders, rest)) => {
            (0..=folders.len()).any(|skip| match_folders(rest, &folders[skip..], found))
        }
        Some((Part::Name(pieces), rest)) => folders.split_first().is_some_and(|(name, deeper)| {
            match_name(pieces, name, found) && match_folders(rest, deeper, found)
        }),
    }
}

fn match_name(pieces: &[Piece], name: &str, found: &mut Match) -> bool {
    let Some((piece, rest)) = pieces.split_first() else {
        return name.is_empty();
    };
    if let Piece::Text(text) = piece {
        return name
            .strip_prefix(text.as_str())
            .is_some_and(|after| match_name(rest, after, found));
    }
    let shortest = if *piece == Piece::Any { 0 } else { 1 };
    let ends = name.char_indices().map(|(i, _)| i).chain([name.len()]);
    for end in ends.skip(shortest) {
        if match_name(rest, &name[end..], found) {
            match piece {
                Piece::Day => found.day = name[..end].to_string(),
                Piece::Roll => found.roll = Some(name[..end].to_string()),
                Piece::Any | Piece::Text(_) => {}
            }
            return true;
        }
    }
    false
}

/// What the settings say about where a file is.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub camera: Option<Pattern>,
    pub sound: Option<Pattern>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub day: String,
    pub device: String,
}

impl Layout {
    pub fn parse(camera: Option<&str>, sound: Option<&str>) -> Result<Layout, PatternError> {
        Ok(Layout {
            camera: camera.map(Pattern::parse).transpose()?,
            sound: sound.map(Pattern::parse).transpose()?,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.camera.is_none() && self.sound.is_none()
    }

    /// The day comes from the folder, whatever date the file carries. The device is the camera's roll
    /// letter, or the recorder's own name for itself, or else the folder's name.
    pub fn place(&self, path: &str, named_device: Option<&str>, is_sound: bool) -> Option<Place> {
        // A loose camera pattern can match the sound folders too, but a recorder is never a camera.
        let camera = self.camera.as_ref().filter(|_| !is_sound);
        if let Some(found) = camera.and_then(|p| p.matches(path)) {
            let letter = found.roll.as_deref().and_then(|r| r.chars().next());
            let device = match letter.filter(|c| c.is_alphabetic()) {
                Some(letter) => format!("Camera {}", letter.to_uppercase()),
                None => "Camera".into(),
            };
            return Some(Place {
                day: found.day,
                device,
            });
        }
        let found = self.sound.as_ref()?.matches(path)?;
        let folder = path.rsplit('/').nth(1).unwrap_or_default();
        Some(Place {
            day: found.day,
            device: named_device.unwrap_or(folder).to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day_and_roll(pattern: &str, path: &str) -> Option<(String, Option<String>)> {
        let found = Pattern::parse(pattern).unwrap().matches(path)?;
        Some((found.day, found.roll))
    }

    #[test]
    fn matches_this_films_folders() {
        let clip = "/Volumes/Bad Feminist 4/MEDIA IN/01_VIDEO/DAY 21/VIDEO/A028/CLIP/A028C001.MP4";
        assert_eq!(
            day_and_roll("01_VIDEO/DAY {day}/*/{roll}/CLIP", clip),
            Some(("21".into(), Some("A028".into())))
        );
        let sound = "/Volumes/Bad Feminist 4/MEDIA IN/A02_AUDIO/DAY 21/LAV 1/00374.WAV";
        assert_eq!(
            day_and_roll("A02_AUDIO/DAY {day}/**", sound),
            Some(("21".into(), None))
        );
        assert_eq!(
            day_and_roll("01_VIDEO/DAY {day}/*/{roll}/CLIP", sound),
            None
        );
    }

    #[test]
    fn any_folders_matches_none_as_well() {
        assert_eq!(
            day_and_roll("DAY {day}/**", "/x/DAY 2/a.wav"),
            Some(("2".into(), None))
        );
        assert_eq!(
            day_and_roll("DAY {day}/**", "/x/DAY 2/a/b/c.wav"),
            Some(("2".into(), None))
        );
    }

    #[test]
    fn a_whole_folder_name_can_be_the_day() {
        let path = "/run/days/R2 DAY 20/CAMERA/A027/A027C001_Proxy.mov";
        assert_eq!(
            day_and_roll("{day}/CAMERA/{roll}", path),
            Some(("R2 DAY 20".into(), Some("A027".into())))
        );
    }

    #[test]
    fn the_filename_is_not_part_of_the_match() {
        assert_eq!(day_and_roll("DAY {day}", "/x/DAY 2"), None);
    }

    #[test]
    fn bad_patterns_say_what_is_wrong() {
        assert!(matches!(
            Pattern::parse("DAY/{roll}"),
            Err(PatternError::NoDay(_))
        ));
        assert!(matches!(
            Pattern::parse("{day}/{day}"),
            Err(PatternError::Twice(..))
        ));
        assert!(matches!(
            Pattern::parse("{dya}"),
            Err(PatternError::UnknownField(_))
        ));
        assert!(matches!(
            Pattern::parse("{day}//x"),
            Err(PatternError::Empty(_))
        ));
    }

    #[test]
    fn names_devices() {
        let layout = Layout::parse(Some("DAY {day}/{roll}"), Some("DAY {day}/SOUND/**")).unwrap();
        let device = |path, named, is_sound| layout.place(path, named, is_sound).map(|p| p.device);
        assert_eq!(
            device("/DAY 1/B002/x.mp4", None, false).unwrap(),
            "Camera B"
        );
        assert_eq!(
            device("/DAY 1/SOUND/LAV 1/x.wav", None, true).unwrap(),
            "LAV 1"
        );
        assert_eq!(
            device("/DAY 1/SOUND/x.wav", Some("ZOOM F3"), true).unwrap(),
            "ZOOM F3"
        );
        assert_eq!(device("/elsewhere/x.wav", None, true), None);
    }
}
