//! The `day_devices` table: one row for each device on each shoot day.

use crate::utils::database::{Batch, Store, Table};
use anyhow::Result;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct DayDevice {
    pub day: String,
    pub device: String,
    pub offset_s: Option<f64>,
    pub source: String,
    pub value: Value,
}

/// The latest row for each day and device.
pub fn latest(store: &Store) -> Result<Vec<DayDevice>> {
    store.query(
        "SELECT day, device, offset_s, source, value FROM day_devices
         WHERE id IN (SELECT max(id) FROM day_devices GROUP BY day, device) ORDER BY id",
        &[],
        |r| {
            Ok(DayDevice {
                day: r.get(0)?,
                device: r.get(1)?,
                offset_s: r.get(2)?,
                source: r.get(3)?,
                value: serde_json::from_str(&r.get::<_, String>(4)?)?,
            })
        },
    )
}

pub fn add(batch: &Batch, new: &DayDevice) -> Result<()> {
    batch.insert(
        Table::DayDevices,
        &[
            ("day", &new.day),
            ("device", &new.device),
            ("offset_s", &new.offset_s),
            ("source", &new.source),
            ("value", &new.value.to_string()),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::database::Writer;
    use serde_json::json;
    use tempfile::TempDir;

    #[test]
    fn the_latest_row_for_a_device_is_the_one_read_back() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("secondsticks.db");
        Store::create(&path).unwrap();
        let device = |offset_s| DayDevice {
            day: "1".into(),
            device: "Camera A".into(),
            offset_s,
            source: "reference".into(),
            value: json!({}),
        };
        let mut writer = Writer::open(&path, "2026-12-26T10:00:00.000Z").unwrap();
        writer.save(|b| add(b, &device(None))).unwrap();
        writer.save(|b| add(b, &device(Some(0.5)))).unwrap();
        assert_eq!(latest(writer.read()).unwrap(), [device(Some(0.5))]);
    }
}
