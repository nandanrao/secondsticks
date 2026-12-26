//! The `locations` table.

use super::changes::At;
use super::{Location, LocationEvent};
use crate::utils::database::{Batch, Store, Table};
use anyhow::Result;

/// Every place any file is now.
pub fn current(store: &Store) -> Result<Vec<Location>> {
    let sql = "SELECT file_id, path FROM current_locations ORDER BY path";
    store.query(sql, &[], |r| {
        Ok(Location {
            file_id: r.get(0)?,
            path: r.get(1)?,
        })
    })
}

/// Every place any file has been, oldest first.
pub fn history(store: &Store) -> Result<Vec<LocationEvent>> {
    let sql = "SELECT file_id, path, missing, recorded_at FROM locations ORDER BY rowid";
    store.query(sql, &[], |r| {
        Ok(LocationEvent {
            file_id: r.get(0)?,
            path: r.get(1)?,
            missing: r.get(2)?,
            recorded_at: r.get(3)?,
        })
    })
}

pub fn add(batch: &Batch, file_id: &str, path: &str) -> Result<()> {
    log(batch, file_id, path, false)
}

pub fn mark_missing(batch: &Batch, gone: &[At]) -> Result<()> {
    gone.iter()
        .try_for_each(|(file_id, path)| log(batch, file_id, path, true))
}

fn log(batch: &Batch, file_id: &str, path: &str, missing: bool) -> Result<()> {
    batch.insert(
        Table::Locations,
        &[
            ("file_id", &file_id),
            ("path", &path),
            ("missing", &missing),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::database::Writer;
    use tempfile::TempDir;

    #[test]
    fn a_path_is_current_until_its_newest_row_says_missing() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("secondsticks.db");
        Store::create(&path).unwrap();
        let mut writer = Writer::open(&path, "2026-12-26T10:00:00.000Z").unwrap();
        writer
            .save(|b| {
                b.add_file("a", 1)?;
                add(b, "a", "/1/A")?;
                add(b, "a", "/2/A")
            })
            .unwrap();
        writer
            .save(|b| {
                mark_missing(b, &[("a".into(), "/2/A".into())])?;
                add(b, "a", "/2/B")
            })
            .unwrap();
        let places = current(writer.read()).unwrap();
        let paths: Vec<&str> = places.iter().map(|l| l.path.as_str()).collect();
        assert_eq!(paths, ["/1/A", "/2/B"]);
        assert_eq!(history(writer.read()).unwrap().len(), 4);
    }
}
