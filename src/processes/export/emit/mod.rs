pub mod csv;
pub mod xmeml;
pub mod xml;
pub mod xmp;

/// How audio segments map onto timeline tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum AudioLayout {
    /// One track per source channel — a stereo boom occupies two tracks, each
    /// clipitem pinned to a `<sourcetrack>` channel index. This is the canonical
    /// FCP7 form and keeps every mic independently soloable.
    PerChannel,
    /// One track per segment, letting the NLE unpack the file's channels itself.
    /// Fewer tracks, but channel identity is the importer's guess.
    PerFile,
}

#[derive(Debug, Clone)]
pub struct EmitOpts {
    pub project_name: String,
    /// Takes below this confidence are routed to a `_REVIEW` bin (plan §11.4).
    pub review_threshold: f64,
    pub audio_layout: AudioLayout,
    /// Rewrite the media root so `pathurl`s resolve on the import machine.
    pub path_prefix: Option<String>,
    /// Manifest root, stripped before `path_prefix` is applied.
    pub root: String,
    /// Emit camera scratch audio as a track alongside the video.
    pub include_scratch: bool,
    /// Declare a `<clip ismasterclip="TRUE">` per source file in its bin, so the
    /// project panel carries scene/take before any sequence is opened.
    pub master_clips: bool,
}

/// Build a `file://` URL, relocating the media root if asked.
pub fn pathurl(opts: &EmitOpts, abs_path: &str) -> String {
    let base = match &opts.path_prefix {
        Some(prefix) => {
            let rel = abs_path
                .strip_prefix(&opts.root)
                .unwrap_or(abs_path)
                .trim_start_matches('/');
            format!("{}/{}", prefix.trim_end_matches('/'), rel)
        }
        None => abs_path.to_string(),
    };
    // file://<abs> needs three slashes; a Windows-style "C:/..." prefix needs the
    // leading slash added so it becomes file:///C:/...
    let base = if base.starts_with('/') {
        base
    } else {
        format!("/{base}")
    };
    format!("file://{}", xml::percent_encode_path(&base))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(prefix: Option<&str>) -> EmitOpts {
        EmitOpts {
            project_name: "T".into(),
            review_threshold: 0.7,
            audio_layout: AudioLayout::PerChannel,
            path_prefix: prefix.map(|s| s.to_string()),
            root: "/home/n/DAY_03".into(),
            include_scratch: false,
            master_clips: false,
        }
    }

    #[test]
    fn passthrough_when_no_prefix() {
        let o = opts(None);
        assert_eq!(
            pathurl(&o, "/home/n/DAY_03/A001.mov"),
            "file:///home/n/DAY_03/A001.mov"
        );
    }

    #[test]
    fn relocates_root_for_import_machine() {
        let o = opts(Some("/Volumes/SHOOT/DAY_03"));
        assert_eq!(
            pathurl(&o, "/home/n/DAY_03/AUDIO/Z0041.wav"),
            "file:///Volumes/SHOOT/DAY_03/AUDIO/Z0041.wav"
        );
    }

    #[test]
    fn windows_prefix_keeps_three_slashes() {
        let o = opts(Some("C:/Media/DAY_03"));
        assert_eq!(
            pathurl(&o, "/home/n/DAY_03/A001.mov"),
            "file:///C:/Media/DAY_03/A001.mov"
        );
    }
}
