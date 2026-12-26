//! FCP7 XML (xmeml) emitter — the primary deliverable (plan §11.4).
//!
//! Targets xmeml rather than FCPXML because Premiere cannot import `.fcpxml`
//! directly. One sequence per take, bins by scene. No Premiere "merged clips" —
//! that is a Premiere-internal concept and authoring it via XML is where
//! round-trips get flaky and duplicate media references appear.
//!
//! Two things carry the labels into the NLE's project panel:
//!
//! - `<logginginfo>` on every clipitem, which is what Premiere reads into its
//!   Scene / Shot / Take / Log Note / Good columns. Structure alone gets you tidy
//!   bins full of clips with empty metadata columns.
//! - `<masterclipid>`, which ties every timeline instance back to one master clip
//!   per source file. That association is also what makes the proxy workflow work:
//!   proxies attach to master clips, so one attachment per file swaps every take
//!   that references it.

use crate::processes::export::emit::xml::Xml;
use crate::processes::export::emit::{pathurl, AudioLayout, EmitOpts};
use crate::processes::export::model::{Manifest, Rate, Take};
use std::collections::{HashMap, HashSet};

const REVIEW_BIN: &str = "_REVIEW";
const WILD_BIN: &str = "_WILD";

/// Premiere label colors, used to make exceptions visible at a glance.
const LABEL_REVIEW: &str = "Rose";
const LABEL_UNMATCHED: &str = "Mango";

/// Assigns each distinct media path a stable file id and master clip id. In xmeml
/// a `<file>` is defined in full at its first use and referenced by id thereafter;
/// repeating the full definition is what produces duplicate media in the project
/// panel.
struct FileRegistry {
    ids: HashMap<String, (String, String)>,
    next: usize,
}

impl FileRegistry {
    fn new() -> Self {
        FileRegistry {
            ids: HashMap::new(),
            next: 1,
        }
    }

    /// Returns `(file_id, masterclip_id, is_first_use)`.
    fn intern(&mut self, path: &str) -> (String, String, bool) {
        if let Some((f, m)) = self.ids.get(path) {
            return (f.clone(), m.clone(), false);
        }
        let f = format!("f-{}", self.next);
        let mc = format!("masterclip-{}", self.next);
        self.next += 1;
        self.ids.insert(path.to_string(), (f.clone(), mc.clone()));
        (f, mc, true)
    }
}

/// Logging metadata for a clipitem — what lands in the project panel columns.
struct Logging {
    scene: String,
    shottake: String,
    lognote: String,
    description: String,
    label: Option<&'static str>,
}

impl Logging {
    fn for_take(t: &Take) -> Logging {
        Logging {
            scene: t.scene.clone(),
            shottake: t.label(),
            lognote: format!(
                "conf {:.2}; sync {}; {}",
                t.confidence,
                t.sync_method,
                if t.evidence.is_empty() {
                    "no evidence".to_string()
                } else {
                    t.evidence.join(" + ")
                }
            ),
            description: t.description(),
            label: None,
        }
    }

    fn wild(file: &str) -> Logging {
        Logging {
            scene: String::new(),
            shottake: String::new(),
            lognote: "unmatched: wild track, no camera counterpart".into(),
            description: format!("WILD {file}"),
            label: Some(LABEL_UNMATCHED),
        }
    }
}

/// A resolved audio placement, in frames.
struct AudioItem {
    name: String,
    path: String,
    channels: u16,
    start: i64,
    end: i64,
    src_in: i64,
    src_out: i64,
    /// The whole file.
    file_frames: i64,
}

/// A master clip to declare in a bin, so the project panel carries the metadata
/// even before any sequence is opened.
struct MasterClip {
    path: String,
    name: String,
    is_video: bool,
    duration: i64,
    width: u32,
    height: u32,
    channels: u16,
    rate: Rate,
    logging: Logging,
}

pub fn emit(m: &Manifest, opts: &EmitOpts) -> String {
    let mut reg = FileRegistry::new();
    let mut clip_seq = 1usize;

    // Group takes into bins.
    let mut bins: Vec<(String, Vec<&Take>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for t in &m.takes {
        let bin = if t.goes_to_review(opts.review_threshold) {
            REVIEW_BIN.to_string()
        } else {
            format!("Scene {}", t.scene)
        };
        match index.get(&bin) {
            Some(i) => bins[*i].1.push(t),
            None => {
                index.insert(bin.clone(), bins.len());
                bins.push((bin, vec![t]));
            }
        }
    }
    bins.sort_by_key(|(name, _)| bin_sort_key(name));
    for (_, takes) in bins.iter_mut() {
        takes.sort_by_key(|t| (scene_key(&t.scene), t.take));
    }

    // Assign each source file's master clip to the first bin that uses it, so a
    // continuously-rolled audio file is declared once rather than per scene.
    let mut masters: Vec<Vec<MasterClip>> = (0..bins.len()).map(|_| Vec::new()).collect();
    if opts.master_clips {
        let mut seen: HashSet<String> = HashSet::new();
        for (bi, (bin_name, takes)) in bins.iter().enumerate() {
            let review = bin_name == REVIEW_BIN;
            for t in takes {
                for f in &t.camera {
                    let Some(c) = m.clip(f) else { continue };
                    if !seen.insert(c.path.clone()) {
                        continue;
                    }
                    let rate = Rate::parse(&c.fps);
                    let mut logging = Logging::for_take(t);
                    if review {
                        logging.label = Some(LABEL_REVIEW);
                    }
                    masters[bi].push(MasterClip {
                        path: c.path.clone(),
                        name: c.filename.clone(),
                        is_video: true,
                        duration: rate.frames(c.file_duration).max(1),
                        width: c.width,
                        height: c.height,
                        channels: 0,
                        rate,
                        logging,
                    });
                }
                for id in &t.segments {
                    let Some(s) = m.segment(id) else { continue };
                    if !seen.insert(s.path.clone()) {
                        continue;
                    }
                    let rate = default_rate(m, t);
                    let mut logging = Logging::for_take(t);
                    if review {
                        logging.label = Some(LABEL_REVIEW);
                    }
                    masters[bi].push(MasterClip {
                        path: s.path.clone(),
                        name: s.file.clone(),
                        is_video: false,
                        duration: rate.frames(s.file_seconds()).max(1),
                        width: 0,
                        height: 0,
                        channels: s.channels.max(1),
                        rate,
                        logging,
                    });
                }
            }
        }
    }

    let mut x = Xml::new();
    x.raw(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    x.raw("<!DOCTYPE xmeml>");
    x.open_attr("xmeml", &[("version", "5")]);
    x.open("project");
    x.leaf("name", &opts.project_name);
    x.open("children");

    for (bi, (bin_name, takes)) in bins.iter().enumerate() {
        x.open("bin");
        x.leaf("name", bin_name);
        x.open("children");
        for mc in &masters[bi] {
            master_clip(&mut x, opts, mc, &mut reg, &mut clip_seq);
        }
        for t in takes {
            sequence(&mut x, m, opts, t, &mut reg, &mut clip_seq);
        }
        x.close("children");
        x.close("bin");
    }

    // Wild tracks: audio with no camera counterpart. Emitted as audio-only
    // sequences so they are importable and visible, not silently dropped.
    let wild: Vec<_> = m
        .unmatched
        .wild
        .iter()
        .filter_map(|id| m.segment(id))
        .collect();
    if !wild.is_empty() {
        x.open("bin");
        x.leaf("name", WILD_BIN);
        x.open("children");
        for seg in wild {
            let rate = Rate::parse("24/1");
            let item = AudioItem {
                name: seg.file.clone(),
                path: seg.path.clone(),
                channels: seg.channels,
                start: 0,
                end: rate.frames(seg.duration()),
                src_in: rate.frames(seg.start_seconds()),
                src_out: rate.frames(seg.end_seconds()),
                file_frames: rate.frames(seg.file_seconds()),
            };
            let dur = item.end.max(1);
            let logging = Logging::wild(&seg.file);
            x.open_attr("sequence", &[("id", &format!("seq-wild-{}", seg.id))]);
            x.leaf("name", &format!("WILD {}", seg.file));
            x.leaf_i64("duration", dur);
            rate_el(&mut x, &rate);
            timecode_el(&mut x, &rate);
            x.open("media");
            x.open("video");
            x.close("video");
            audio_media(
                &mut x,
                opts,
                &[item],
                &rate,
                &logging,
                &mut reg,
                &mut clip_seq,
            );
            x.close("media");
            x.close("sequence");
        }
        x.close("children");
        x.close("bin");
    }

    x.close("children");
    x.close("project");
    x.close("xmeml");
    x.finish()
}

fn default_rate(m: &Manifest, t: &Take) -> Rate {
    t.camera
        .first()
        .and_then(|f| m.clip(f))
        .map(|c| Rate::parse(&c.fps))
        .unwrap_or_else(|| Rate::parse("24/1"))
}

fn sequence(
    x: &mut Xml,
    m: &Manifest,
    opts: &EmitOpts,
    t: &Take,
    reg: &mut FileRegistry,
    clip_seq: &mut usize,
) {
    let cams: Vec<_> = t.camera.iter().filter_map(|f| m.clip(f)).collect();
    let rate = default_rate(m, t);
    let mut logging = Logging::for_take(t);
    if t.goes_to_review(opts.review_threshold) {
        logging.label = Some(LABEL_REVIEW);
    }
    if t.segments.is_empty() && !t.camera.is_empty() {
        logging.label = Some(LABEL_UNMATCHED); // MOS
    }

    // Audio placement (plan §11.4 positioning rules).
    let mut items: Vec<AudioItem> = Vec::new();
    for id in &t.segments {
        let Some(seg) = m.segment(id) else { continue };
        let offset = t.offsets.get(id).copied().unwrap_or(0.0);
        let mut src_in = rate.frames(seg.start_seconds());
        let src_out = rate.frames(seg.end_seconds());
        let mut start = rate.frames(offset);
        // Never emit a negative start: trim the source in-point instead.
        if start < 0 {
            src_in += -start;
            start = 0;
        }
        if src_in >= src_out {
            continue; // offset trimmed the whole segment away
        }
        items.push(AudioItem {
            name: seg.file.clone(),
            path: seg.path.clone(),
            channels: seg.channels,
            start,
            end: start + (src_out - src_in),
            src_in,
            src_out,
            file_frames: rate.frames(seg.file_seconds()),
        });
    }

    let video_end = cams
        .iter()
        .map(|c| rate.frames(c.duration))
        .max()
        .unwrap_or(0);
    let audio_end = items.iter().map(|i| i.end).max().unwrap_or(0);
    let duration = video_end.max(audio_end).max(1);

    x.open_attr("sequence", &[("id", &t.seq_id())]);
    x.leaf("name", &t.label());
    x.leaf_i64("duration", duration);
    rate_el(x, &rate);
    timecode_el(x, &rate);
    x.open("media");

    // ---- video ----
    x.open("video");
    if let Some(first) = cams.first() {
        x.open("format");
        x.open("samplecharacteristics");
        rate_el(x, &rate);
        x.leaf_i64("width", first.width as i64);
        x.leaf_i64("height", first.height as i64);
        x.close("samplecharacteristics");
        x.close("format");
    }
    for cam in &cams {
        let frames = rate.frames(cam.duration).max(1);
        let first = rate.frames(cam.start);
        let file_frames = rate.frames(cam.file_duration).max(1);
        let (fid, mcid, first_use) = reg.intern(&cam.path);
        x.open("track");
        x.open_attr("clipitem", &[("id", &next_clip_id(clip_seq))]);
        x.leaf("masterclipid", &mcid);
        x.leaf("name", &cam.filename);
        x.leaf_i64("duration", frames);
        rate_el(x, &rate);
        x.leaf_i64("start", 0);
        x.leaf_i64("end", frames);
        x.leaf_i64("in", first);
        x.leaf_i64("out", first + frames);
        if first_use {
            let def = FileDef {
                id: &fid,
                name: &cam.filename,
                path: &cam.path,
                frames: file_frames,
                rate: &rate,
            };
            video_file(x, opts, &def, cam.width, cam.height);
        } else {
            x.empty_attr("file", &[("id", &fid)]);
        }
        logging_el(x, &logging);
        x.close("clipitem");
        x.leaf("enabled", "TRUE");
        x.leaf("locked", "FALSE");
        x.close("track");
    }
    x.close("video");

    // ---- audio ----
    audio_media(x, opts, &items, &rate, &logging, reg, clip_seq);

    x.close("media");
    x.close("sequence");
}

/// The fields every `<file>` definition needs, video or audio.
struct FileDef<'a> {
    id: &'a str,
    name: &'a str,
    path: &'a str,
    frames: i64,
    rate: &'a Rate,
}

fn video_file(x: &mut Xml, opts: &EmitOpts, def: &FileDef, width: u32, height: u32) {
    let FileDef {
        id,
        name,
        path,
        frames,
        rate,
    } = *def;
    x.open_attr("file", &[("id", id)]);
    x.leaf("name", name);
    x.leaf("pathurl", &pathurl(opts, path));
    rate_el(x, rate);
    x.leaf_i64("duration", frames);
    x.open("media");
    x.open("video");
    x.open("samplecharacteristics");
    rate_el(x, rate);
    x.leaf_i64("width", width as i64);
    x.leaf_i64("height", height as i64);
    x.close("samplecharacteristics");
    x.close("video");
    if opts.include_scratch {
        x.open("audio");
        x.leaf_i64("channelcount", 2);
        x.close("audio");
    }
    x.close("media");
    x.close("file");
}

fn audio_file(x: &mut Xml, opts: &EmitOpts, def: &FileDef, channels: u16) {
    let FileDef {
        id,
        name,
        path,
        frames,
        rate,
    } = *def;
    x.open_attr("file", &[("id", id)]);
    x.leaf("name", name);
    x.leaf("pathurl", &pathurl(opts, path));
    rate_el(x, rate);
    x.leaf_i64("duration", frames);
    x.open("media");
    x.open("audio");
    x.leaf_i64("channelcount", channels.max(1) as i64);
    x.close("audio");
    x.close("media");
    x.close("file");
}

#[allow(clippy::too_many_arguments)]
fn audio_media(
    x: &mut Xml,
    opts: &EmitOpts,
    items: &[AudioItem],
    rate: &Rate,
    logging: &Logging,
    reg: &mut FileRegistry,
    clip_seq: &mut usize,
) {
    x.open("audio");
    x.open("format");
    x.open("samplecharacteristics");
    x.leaf_i64("depth", 16);
    x.leaf_i64("samplerate", 48_000);
    x.close("samplecharacteristics");
    x.close("format");

    for item in items {
        let channels = match opts.audio_layout {
            AudioLayout::PerChannel => item.channels.max(1),
            AudioLayout::PerFile => 1,
        };
        for ch in 1..=channels {
            let (fid, mcid, first_use) = reg.intern(&item.path);
            // Each clipitem gets its own track so every mic stays independently
            // soloable in the dailies timeline.
            x.open("track");
            x.open_attr("clipitem", &[("id", &next_clip_id(clip_seq))]);
            x.leaf("masterclipid", &mcid);
            let name = if channels > 1 {
                format!("{} ch{}", item.name, ch)
            } else {
                item.name.clone()
            };
            x.leaf("name", &name);
            x.leaf_i64("duration", item.src_out - item.src_in);
            rate_el(x, rate);
            x.leaf_i64("start", item.start);
            x.leaf_i64("end", item.end);
            x.leaf_i64("in", item.src_in);
            x.leaf_i64("out", item.src_out);
            if first_use {
                let def = FileDef {
                    id: &fid,
                    name: &item.name,
                    path: &item.path,
                    frames: item.file_frames,
                    rate,
                };
                audio_file(x, opts, &def, item.channels);
            } else {
                x.empty_attr("file", &[("id", &fid)]);
            }
            x.open("sourcetrack");
            x.leaf("mediatype", "audio");
            x.leaf_i64("trackindex", ch as i64);
            x.close("sourcetrack");
            logging_el(x, logging);
            x.close("clipitem");
            x.leaf("enabled", "TRUE");
            x.leaf("locked", "FALSE");
            x.close("track");
        }
    }
    x.close("audio");
}

/// A master clip entry — a project-panel item carrying the metadata, independent
/// of any sequence. Proxies attach to these.
fn master_clip(
    x: &mut Xml,
    opts: &EmitOpts,
    mc: &MasterClip,
    reg: &mut FileRegistry,
    clip_seq: &mut usize,
) {
    let (fid, mcid, first_use) = reg.intern(&mc.path);
    x.open_attr("clip", &[("id", &mcid)]);
    x.leaf("masterclipid", &mcid);
    x.leaf("ismasterclip", "TRUE");
    x.leaf("name", &mc.name);
    x.leaf_i64("duration", mc.duration);
    rate_el(x, &mc.rate);
    x.leaf_i64("in", -1);
    x.leaf_i64("out", -1);
    logging_el(x, &mc.logging);
    x.open("media");
    if mc.is_video {
        x.open("video");
        x.open("track");
        x.open_attr("clipitem", &[("id", &next_clip_id(clip_seq))]);
        x.leaf("masterclipid", &mcid);
        x.leaf("name", &mc.name);
        x.leaf_i64("duration", mc.duration);
        rate_el(x, &mc.rate);
        if first_use {
            let def = FileDef {
                id: &fid,
                name: &mc.name,
                path: &mc.path,
                frames: mc.duration,
                rate: &mc.rate,
            };
            video_file(x, opts, &def, mc.width, mc.height);
        } else {
            x.empty_attr("file", &[("id", &fid)]);
        }
        x.close("clipitem");
        x.close("track");
        x.close("video");
    } else {
        x.open("audio");
        x.open("track");
        x.open_attr("clipitem", &[("id", &next_clip_id(clip_seq))]);
        x.leaf("masterclipid", &mcid);
        x.leaf("name", &mc.name);
        x.leaf_i64("duration", mc.duration);
        rate_el(x, &mc.rate);
        if first_use {
            let def = FileDef {
                id: &fid,
                name: &mc.name,
                path: &mc.path,
                frames: mc.duration,
                rate: &mc.rate,
            };
            audio_file(x, opts, &def, mc.channels);
        } else {
            x.empty_attr("file", &[("id", &fid)]);
        }
        x.open("sourcetrack");
        x.leaf("mediatype", "audio");
        x.leaf_i64("trackindex", 1);
        x.close("sourcetrack");
        x.close("clipitem");
        x.close("track");
        x.close("audio");
    }
    x.close("media");
    x.close("clip");
}

/// What Premiere reads into the Scene / Shot / Take / Log Note / Good columns.
fn logging_el(x: &mut Xml, l: &Logging) {
    x.open("logginginfo");
    x.leaf("description", &l.description);
    x.leaf("scene", &l.scene);
    x.leaf("shottake", &l.shottake);
    x.leaf("lognote", &l.lognote);
    x.leaf("good", "FALSE");
    x.close("logginginfo");
    if let Some(label) = l.label {
        x.open("labels");
        x.leaf("label2", label);
        x.close("labels");
    }
    x.open("comments");
    x.leaf("mastercomment1", &l.lognote);
    x.close("comments");
}

fn rate_el(x: &mut Xml, rate: &Rate) {
    x.open("rate");
    x.leaf_i64("timebase", rate.timebase as i64);
    x.leaf("ntsc", rate.ntsc_str());
    x.close("rate");
}

fn timecode_el(x: &mut Xml, rate: &Rate) {
    x.open("timecode");
    rate_el(x, rate);
    x.leaf("string", "00:00:00:00");
    x.leaf_i64("frame", 0);
    x.leaf("displayformat", "NDF");
    x.close("timecode");
}

fn next_clip_id(n: &mut usize) -> String {
    let id = format!("ci-{n}");
    *n += 1;
    id
}

/// Scene bins sort naturally (2 before 12, 12 before 12A); the synthetic bins go last.
fn scene_key(scene: &str) -> (u32, String) {
    let digits: String = scene.chars().take_while(|c| c.is_ascii_digit()).collect();
    let rest: String = scene.chars().skip_while(|c| c.is_ascii_digit()).collect();
    (digits.parse().unwrap_or(u32::MAX), rest)
}

fn bin_sort_key(bin: &str) -> (u8, u32, String) {
    match bin {
        WILD_BIN => (1, 0, String::new()),
        REVIEW_BIN => (2, 0, String::new()),
        _ => {
            let scene = bin.strip_prefix("Scene ").unwrap_or(bin);
            let (n, s) = scene_key(scene);
            (0, n, s)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::export::model::*;
    use std::collections::BTreeMap;

    fn seg(id: &str, start: u64, end: u64, ch: u16) -> Segment {
        Segment {
            id: id.into(),
            file: "Z0041.wav".into(),
            path: "/r/AUDIO/Z0041.wav".into(),
            device: "d1".into(),
            start_sample: start,
            end_sample: end,
            file_samples: end,
            sample_rate: 48_000,
            channels: ch,
            scene: Some("12A".into()),
            take: Some(3),
            clap: None,
            confidence: 0.9,
        }
    }

    fn manifest(offset: f64) -> Manifest {
        let mut offsets = BTreeMap::new();
        offsets.insert("s1".to_string(), offset);
        Manifest {
            version: "2.0".into(),
            generated: "2026-07-25T00:00:00Z".into(),
            root: "/r".into(),
            devices: vec![],
            segments: vec![seg("s1", 0, 48_000 * 60, 2)],
            clips: vec![Clip {
                id: "A001.mov".into(),
                filename: "A001.mov".into(),
                path: "/r/A001.mov".into(),
                start: 0.0,
                duration: 60.0,
                file_duration: 60.0,
                fps: "24/1".into(),
                width: 1920,
                height: 1080,
                scene: Some("12A".into()),
                take: Some(3),
                clap: None,
                confidence: 0.96,
            }],
            takes: vec![Take {
                id: "12A-3".into(),
                name: None,
                needs_review: false,
                scene: "12A".into(),
                take: 3,
                camera: vec!["A001.mov".into()],
                segments: vec!["s1".into()],
                offsets,
                sync_method: "clap".into(),
                evidence: vec!["asr:scratch".into()],
                confidence: 0.96,
            }],
            unmatched: Unmatched::default(),
        }
    }

    fn opts() -> EmitOpts {
        EmitOpts {
            project_name: "T".into(),
            review_threshold: 0.7,
            audio_layout: AudioLayout::PerChannel,
            path_prefix: None,
            root: "/r".into(),
            include_scratch: false,
            master_clips: false,
        }
    }

    #[test]
    fn positive_offset_delays_audio_without_trimming() {
        let out = emit(&manifest(5.0), &opts());
        assert!(out.contains("<start>120</start>"), "{out}");
        assert!(out.contains("<in>0</in>"));
    }

    #[test]
    fn negative_offset_trims_source_instead_of_negative_start() {
        let out = emit(&manifest(-2.0), &opts());
        assert!(
            !out.contains("<start>-"),
            "negative start must never be emitted:\n{out}"
        );
        assert!(out.contains("<in>48</in>"), "{out}");
    }

    #[test]
    fn file_defined_once_then_referenced_by_id() {
        let out = emit(&manifest(0.0), &opts());
        // stereo -> two clipitems referencing one file definition
        assert_eq!(out.matches("<pathurl>file:///r/AUDIO/Z0041.wav").count(), 1);
        assert_eq!(out.matches(r#"<file id="f-2"/>"#).count(), 1);
    }

    #[test]
    fn per_file_layout_emits_single_track_per_segment() {
        let mut o = opts();
        o.audio_layout = AudioLayout::PerFile;
        let out = emit(&manifest(0.0), &o);
        assert_eq!(out.matches("<sourcetrack>").count(), 1);
    }

    #[test]
    fn low_confidence_take_lands_in_review_bin() {
        let mut m = manifest(0.0);
        m.takes[0].confidence = 0.4;
        let out = emit(&m, &opts());
        assert!(out.contains("<name>_REVIEW</name>"));
    }

    #[test]
    fn bins_sort_naturally_with_review_last() {
        let keys = ["Scene 2", "Scene 12", "Scene 12A", WILD_BIN, REVIEW_BIN];
        let mut sorted = keys;
        sorted.sort_by_key(|k| bin_sort_key(k));
        assert_eq!(sorted, keys);
    }

    /// Without this the project panel shows tidy bins with empty metadata columns.
    #[test]
    fn every_clipitem_carries_logging_info() {
        let out = emit(&manifest(0.0), &opts());
        let clipitems = out.matches("<clipitem ").count();
        assert!(clipitems > 0);
        assert_eq!(out.matches("<logginginfo>").count(), clipitems);
        assert!(out.contains("<scene>12A</scene>"));
        assert!(out.contains("<shottake>12A_3</shottake>"));
    }

    #[test]
    fn review_take_gets_a_color_label() {
        let mut m = manifest(0.0);
        m.takes[0].confidence = 0.4;
        let out = emit(&m, &opts());
        assert!(out.contains(&format!("<label2>{LABEL_REVIEW}</label2>")));
    }

    /// Proxies attach to master clips, so every timeline instance of a file must
    /// point at the same master clip id or the proxy toggle misses some of them.
    #[test]
    fn all_instances_of_a_file_share_one_masterclipid() {
        let out = emit(&manifest(0.0), &opts());
        // one video file + one audio file used by two channel clipitems
        assert_eq!(out.matches("<masterclipid>masterclip-1<").count(), 1);
        assert_eq!(out.matches("<masterclipid>masterclip-2<").count(), 2);
    }

    #[test]
    fn master_clips_declared_once_when_enabled() {
        let mut o = opts();
        o.master_clips = true;
        let out = emit(&manifest(0.0), &o);
        assert_eq!(out.matches("<ismasterclip>TRUE</ismasterclip>").count(), 2);
        // still exactly one full definition per file
        assert_eq!(out.matches("<pathurl>file:///r/A001.mov<").count(), 1);
        assert_eq!(
            out.matches("<pathurl>file:///r/AUDIO/Z0041.wav<").count(),
            1
        );
    }

    #[test]
    fn master_clips_absent_by_default() {
        let out = emit(&manifest(0.0), &opts());
        assert!(!out.contains("<ismasterclip>"));
    }
}
