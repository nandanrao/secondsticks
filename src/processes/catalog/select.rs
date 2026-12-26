//! Which files a command works on.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use super::file::CatalogFile;
use crate::processes::proxies::rules::Role;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// What the person asked for.
#[derive(Debug, PartialEq)]
pub enum Wanted {
    WholeFilm,
    Folder(PathBuf),
    /// Its ID.
    File(String),
}

/// What a file must have to be of any use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Sound,
    Picture,
    Either,
}

#[derive(Debug, Default, PartialEq)]
pub struct Selection<'a> {
    pub to_do: Vec<&'a CatalogFile>,
    pub already_done: usize,
}

/// Files that have what is needed and are where they should be. Proxies are skipped: their originals show and hold the same.
pub fn select<'a>(
    files: &'a [CatalogFile],
    wanted: &Wanted,
    need: Need,
    done: &HashSet<String>,
) -> Result<Selection<'a>, String> {
    let mut selection = Selection::default();
    let mut reasons = Vec::new();
    for file in files.iter().filter(|f| is_wanted(f, wanted)) {
        match reason_to_skip(file, need) {
            Some(reason) => reasons.push(reason),
            None if done.contains(&file.id) => selection.already_done += 1,
            None => selection.to_do.push(file),
        }
    }
    let nothing = selection.to_do.is_empty() && selection.already_done == 0;
    match (wanted, reasons.first()) {
        (Wanted::File(_), Some(reason)) => Err(format!("nothing can be done with it: {reason}")),
        (Wanted::Folder(folder), None) if nothing => Err(format!(
            "the catalog has no files in {}; scan it first",
            folder.display()
        )),
        _ => Ok(selection),
    }
}

fn is_wanted(file: &CatalogFile, wanted: &Wanted) -> bool {
    match wanted {
        Wanted::WholeFilm => true,
        Wanted::Folder(folder) => file.paths.iter().any(|p| Path::new(p).starts_with(folder)),
        Wanted::File(id) => file.id == *id,
    }
}

fn reason_to_skip(file: &CatalogFile, need: Need) -> Option<&'static str> {
    match &file.probe {
        _ if file.role == Role::Proxy => Some("it is a proxy; use its original"),
        _ if file.paths.is_empty() => Some("it is missing"),
        None => Some("its details are not known; scan it again"),
        Some(probe) => match need {
            Need::Sound if probe.audio.is_empty() => Some("it has no sound"),
            Need::Picture if probe.video.is_none() => Some("it has no picture"),
            Need::Sound | Need::Picture | Need::Either => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::annotations::shapes::{AudioFacts, MediaType, Probe};

    fn file(id: &str, role: Role, tracks: usize, path: Option<&str>) -> CatalogFile {
        let audio = AudioFacts {
            sample_rate: 48000,
            channels: 1,
            codec: "pcm_s24le".into(),
        };
        CatalogFile {
            id: id.into(),
            paths: path.into_iter().map(str::to_string).collect(),
            last_path: "/old".into(),
            probe: Some(Probe {
                media_type: MediaType::Audio,
                duration_s: 1.0,
                recorded_at: None,
                device: None,
                video: None,
                audio: vec![audio; tracks],
                ffprobe: serde_json::Value::Null,
            }),
            role,
            places: vec![],
        }
    }

    fn film() -> [CatalogFile; 5] {
        [
            file("sound", Role::Original, 1, Some("/m/1/a.wav")),
            file("done", Role::Original, 1, Some("/m/2/b.wav")),
            file("proxy", Role::Proxy, 1, Some("/m/1/c_Proxy.mov")),
            file("silent", Role::Original, 0, Some("/m/1/d.mov")),
            file("missing", Role::Original, 1, None),
        ]
    }

    fn ids(wanted: Wanted) -> Result<(Vec<String>, usize), String> {
        let film = film();
        let selection = select(
            &film,
            &wanted,
            Need::Sound,
            &HashSet::from(["done".to_string()]),
        )?;
        let ids = selection.to_do.iter().map(|f| f.id.clone()).collect();
        Ok((ids, selection.already_done))
    }

    #[test]
    fn takes_files_with_sound_that_are_not_done() {
        let expected = Ok((vec!["sound".to_string()], 1));
        assert_eq!(ids(Wanted::WholeFilm), expected);
        assert_eq!(ids(Wanted::Folder("/m/2".into())), Ok((vec![], 1)));
    }

    #[test]
    fn says_why_nothing_can_be_done() {
        for (id, reason) in [
            ("proxy", "proxy"),
            ("silent", "no sound"),
            ("missing", "missing"),
        ] {
            let error = ids(Wanted::File(id.into())).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
        assert!(ids(Wanted::Folder("/m/9".into())).is_err());
    }
}
