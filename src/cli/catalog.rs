//! The whole film as it stands, put together from the database and the settings.

use crate::core::annotation::{Kind, Probe};
use crate::core::folders::Place;
use crate::core::proxies::{self, Role};
use crate::io::project::Project;
use crate::io::store::{LocationEvent, Store};
use anyhow::{bail, ensure, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// One file, by its current answers.
#[derive(Debug, Clone)]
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

pub fn load(store: &Store, project: &Project) -> Result<Vec<CatalogFile>> {
    let linked = store.proxies()?;
    let mut probes = store.latest(Kind::Probe)?;
    let mut current: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for place in store.current_locations()? {
        current.entry(place.file_id).or_default().push(place.path);
    }
    let last: BTreeMap<String, String> = store
        .location_history()?
        .into_iter()
        .map(|event| (event.file_id, event.path))
        .collect();

    last.into_iter()
        .map(|(id, last_path)| {
            let probe: Option<Probe> =
                probes.remove(&id).map(serde_json::from_value).transpose()?;
            let paths = current.remove(&id).unwrap_or_default();
            let device = probe.as_ref().and_then(|p| p.device.as_deref());
            let mut places: Vec<Place> = Vec::new();
            for place in paths
                .iter()
                .filter_map(|path| project.layout.place(path, device))
            {
                if !places.contains(&place) {
                    places.push(place);
                }
            }
            let has_proxy_name =
                proxies::original_stem(paths.first().unwrap_or(&last_path)).is_some();
            Ok(CatalogFile {
                role: proxies::role(
                    linked.contains_key(&id),
                    has_proxy_name,
                    project.settings.proxies_as_originals,
                ),
                id,
                paths,
                last_path,
                probe,
                places,
            })
        })
        .collect()
}

/// Every file that is not a proxy, by each name it has ever had.
pub fn same_stem_originals(
    history: &[LocationEvent],
    linked: &BTreeMap<String, String>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut originals: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for event in history.iter().filter(|e| !linked.contains_key(&e.file_id)) {
        if proxies::original_stem(&event.path).is_none() {
            let files = originals.entry(proxies::stem(&event.path)).or_default();
            files.insert(event.file_id.clone());
        }
    }
    originals
}

/// Find one file by its path now or earlier, the end of its path, or the start of its ID.
pub fn find_file(store: &Store, wanted: &str) -> Result<String> {
    let absolute = std::path::absolute(wanted)?;
    let canonical = absolute.canonicalize().unwrap_or(absolute);
    let current = store.current_locations()?;
    if let Some(here) = current.iter().find(|l| Path::new(&l.path) == canonical) {
        return Ok(here.file_id.clone());
    }
    let history = store.location_history()?;
    if let Some(event) = history
        .iter()
        .rev()
        .find(|e| Path::new(&e.path) == canonical)
    {
        return Ok(event.file_id.clone());
    }

    let is_id = wanted.len() >= 4 && wanted.chars().all(|c| c.is_ascii_hexdigit());
    let by_id = store
        .file_sizes()?
        .into_keys()
        .filter(|id| is_id && id.starts_with(wanted));
    let mut matches: BTreeSet<String> = by_id.collect();
    if matches.is_empty() {
        let ends_so = |path: &str| Path::new(path).ends_with(wanted);
        matches = current
            .iter()
            .filter(|l| ends_so(&l.path))
            .map(|l| l.file_id.clone())
            .collect();
        if matches.is_empty() {
            matches = history
                .iter()
                .filter(|e| ends_so(&e.path))
                .map(|e| e.file_id.clone())
                .collect();
        }
    }
    ensure!(
        !matches.is_empty(),
        "no file in the catalog matches {wanted}"
    );
    if matches.len() > 1 {
        let list: Vec<String> = matches
            .iter()
            .map(|id| {
                let last = history.iter().rev().find(|e| e.file_id == *id);
                format!("{}  {}", &id[..12], last.map_or("", |e| &e.path))
            })
            .collect();
        bail!("{wanted} matches several files:\n  {}", list.join("\n  "));
    }
    Ok(matches.pop_first().unwrap_or_default())
}
