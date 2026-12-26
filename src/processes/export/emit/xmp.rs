//! XMP sidecars (plan §11.6).
//!
//! Premiere and Bridge read these natively, so scene/take is visible before
//! importing anything. Sidecars only — never written into media.

use crate::processes::export::emit::xml::escape;
use crate::processes::export::model::Manifest;
use std::collections::BTreeMap;

/// Returns `(sidecar_filename, contents)` pairs.
pub fn emit(m: &Manifest) -> Vec<(String, String)> {
    let mut meta: BTreeMap<String, (String, u32, f64)> = BTreeMap::new();

    for t in &m.takes {
        for cam in t.camera.iter().filter_map(|id| m.clip(id)) {
            meta.insert(
                cam.filename.clone(),
                (t.scene.clone(), t.take, t.confidence),
            );
        }
        for id in &t.segments {
            if let Some(seg) = m.segment(id) {
                meta.insert(seg.file.clone(), (t.scene.clone(), t.take, t.confidence));
            }
        }
    }

    meta.into_iter()
        .map(|(file, (scene, take, conf))| {
            let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(&file);
            (format!("{stem}.xmp"), document(&scene, take, conf))
        })
        .collect()
}

fn document(scene: &str, take: u32, confidence: f64) -> String {
    let shot = format!("{scene}_{take}");
    let comment = format!("Take {take} — confidence {confidence:.2}");
    format!(
        r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
  <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
    <rdf:Description rdf:about=""
      xmlns:xmpDM="http://ns.adobe.com/xmp/1.0/DynamicMedia/">
      <xmpDM:scene>{scene}</xmpDM:scene>
      <xmpDM:shotName>{shot}</xmpDM:shotName>
      <xmpDM:logComment>{comment}</xmpDM:logComment>
    </rdf:Description>
  </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>
"#,
        scene = escape(scene),
        shot = escape(&shot),
        comment = escape(&comment),
    )
}
