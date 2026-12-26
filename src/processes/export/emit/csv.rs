//! Resolve metadata import CSV (plan §11.5).
//!
//! Resolve matches rows to media by `File Name`, so this is purely additive
//! metadata — it never moves or renames anything.

use crate::processes::export::model::Manifest;
use std::collections::BTreeMap;

const HEADER: &str =
    "File Name,Scene,Shot,Take,Description,Comments,Good Take,Camera #,Sound Roll,Keywords";

pub fn emit(m: &Manifest) -> String {
    // filename -> row, so a file appearing in several takes still emits once.
    let mut rows: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for t in &m.takes {
        let shot = t.label();
        let comments = format!(
            "conf {:.2}; sync {}; {}",
            t.confidence,
            t.sync_method,
            if t.evidence.is_empty() {
                "no evidence recorded".to_string()
            } else {
                t.evidence.join(" + ")
            }
        );

        let cameras = t.camera.iter().filter_map(|id| m.clip(id));
        for (i, cam) in cameras.enumerate() {
            let cam = &cam.filename;
            rows.insert(
                cam.clone(),
                vec![
                    cam.clone(),
                    t.scene.clone(),
                    shot.clone(),
                    t.take.to_string(),
                    t.description(),
                    comments.clone(),
                    String::new(),
                    format!("{}", (b'A' + i as u8) as char),
                    String::new(),
                    "camera".into(),
                ],
            );
        }

        for id in &t.segments {
            let Some(seg) = m.segment(id) else { continue };
            rows.insert(
                seg.file.clone(),
                vec![
                    seg.file.clone(),
                    t.scene.clone(),
                    shot.clone(),
                    t.take.to_string(),
                    t.description(),
                    comments.clone(),
                    String::new(),
                    String::new(),
                    seg.device.clone(),
                    "sound".into(),
                ],
            );
        }
    }

    for cam in &m.unmatched.mos {
        rows.entry(cam.clone()).or_insert_with(|| {
            vec![
                cam.clone(),
                String::new(),
                String::new(),
                String::new(),
                "MOS — no sound".into(),
                "unmatched: mos".into(),
                String::new(),
                String::new(),
                String::new(),
                "mos".into(),
            ]
        });
    }

    for id in &m.unmatched.wild {
        let Some(seg) = m.segment(id) else { continue };
        rows.entry(seg.file.clone()).or_insert_with(|| {
            vec![
                seg.file.clone(),
                String::new(),
                String::new(),
                String::new(),
                "Wild track — no camera counterpart".into(),
                "unmatched: wild".into(),
                String::new(),
                String::new(),
                seg.device.clone(),
                "wild".into(),
            ]
        });
    }

    let mut out = String::from(HEADER);
    out.push('\n');
    for row in rows.values() {
        let line: Vec<String> = row.iter().map(|f| field(f)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

fn field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_fields_containing_commas() {
        assert_eq!(field("a,b"), "\"a,b\"");
        assert_eq!(field("plain"), "plain");
        assert_eq!(field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }
}
