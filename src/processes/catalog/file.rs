//! Putting each file's current answers together.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use crate::processes::locations::{Location, LocationEvent};
use crate::processes::proxies::rules::{original_stem, role, Role};
use crate::utils::annotations::shapes::Probe;
use crate::utils::settings::folders::{Layout, Place};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct CatalogFile {
    pub id: String,
    /// Where it is now: one path per copy. Empty if it is missing.
    pub paths: Vec<String>,
    /// Where it was last seen.
    pub last_path: String,
    pub probe: Option<Probe>,
    pub role: Role,
    /// The days and devices its folders say, without repeats.
    pub places: Vec<Place>,
}

impl CatalogFile {
    pub fn path(&self) -> &str {
        self.paths.first().unwrap_or(&self.last_path)
    }
}

/// What the database knows, before it is put together.
pub struct Known {
    pub current: Vec<Location>,
    pub history: Vec<LocationEvent>,
    /// Proxy to original.
    pub linked: BTreeMap<String, String>,
    pub probes: BTreeMap<String, Probe>,
}

/// Every file that has ever had a location.
pub fn assemble(mut known: Known, layout: &Layout, proxies_as_originals: bool) -> Vec<CatalogFile> {
    let mut current: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for place in known.current {
        current.entry(place.file_id).or_default().push(place.path);
    }
    let last = known.history.into_iter().map(|e| (e.file_id, e.path));
    last.collect::<BTreeMap<String, String>>()
        .into_iter()
        .map(|(id, last_path)| {
            let probe = known.probes.remove(&id);
            let paths = current.remove(&id).unwrap_or_default();
            let has_proxy_name = original_stem(paths.first().unwrap_or(&last_path)).is_some();
            CatalogFile {
                role: role(
                    known.linked.contains_key(&id),
                    has_proxy_name,
                    proxies_as_originals,
                ),
                places: places(layout, &paths, probe.as_ref()),
                id,
                paths,
                last_path,
                probe,
            }
        })
        .collect()
}

fn places(layout: &Layout, paths: &[String], probe: Option<&Probe>) -> Vec<Place> {
    let device = probe.and_then(|p| p.device.as_deref());
    let is_sound = probe.is_some_and(|p| p.video.is_none());
    let mut places: Vec<Place> = Vec::new();
    for place in paths
        .iter()
        .filter_map(|path| layout.place(path, device, is_sound))
    {
        if !places.contains(&place) {
            places.push(place);
        }
    }
    places
}
