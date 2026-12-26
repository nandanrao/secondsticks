//! Reading what the catalog is put together from.

use super::file::{assemble, CatalogFile, Known};
use super::find::find;
use crate::processes::{locations, proxies};
use crate::utils::annotations::{io as annotations, Kind};
use crate::utils::database::Store;
use crate::utils::settings::project::Project;
use anyhow::Result;

pub fn load(store: &Store, project: &Project) -> Result<Vec<CatalogFile>> {
    let known = Known {
        current: locations::io::current(store)?,
        history: locations::io::history(store)?,
        linked: proxies::io::linked(store)?,
        probes: annotations::latest(store, Kind::Probe)?
            .into_iter()
            .map(|(id, value)| Ok((id, serde_json::from_value(value)?)))
            .collect::<Result<_>>()?,
    };
    let stand_in = project.settings.proxies_as_originals;
    Ok(assemble(known, &project.layout, stand_in))
}

/// Find one file by its path now or earlier, the end of its path, or the start of its ID.
pub fn find_file(store: &Store, wanted: &str) -> Result<String> {
    let absolute = std::path::absolute(wanted)?;
    let full_path = absolute.canonicalize().unwrap_or(absolute);
    let current = locations::io::current(store)?;
    find(
        wanted,
        &full_path,
        &current,
        &locations::io::history(store)?,
    )
}
