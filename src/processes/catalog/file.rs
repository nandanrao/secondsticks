//! One file by its current answers.

use crate::processes::proxies::rules::Role;
use crate::utils::annotations::Probe;
use crate::utils::settings::folders::Place;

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
