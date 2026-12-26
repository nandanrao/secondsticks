//! Minimal XML writer with exact whitespace control.
//!
//! Deliberately not `quick-xml`: its indenting writer puts newlines and indentation
//! around text content, which becomes part of the text node. For `<pathurl>` that
//! means leading/trailing whitespace inside a URL, and NLE path resolution is not
//! reliably whitespace-tolerant. Leaf elements here are always written on one line
//! with no padding inside the tags.

pub struct Xml {
    buf: String,
    depth: usize,
}

impl Xml {
    pub fn new() -> Self {
        Xml {
            buf: String::new(),
            depth: 0,
        }
    }

    /// Write a raw line (prologue, DOCTYPE) with no escaping.
    pub fn raw(&mut self, s: &str) {
        self.buf.push_str(s);
        self.buf.push('\n');
    }

    fn indent(&mut self) {
        for _ in 0..self.depth {
            self.buf.push_str("  ");
        }
    }

    pub fn open(&mut self, name: &str) {
        self.open_attr(name, &[]);
    }

    pub fn open_attr(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.indent();
        self.buf.push('<');
        self.buf.push_str(name);
        for (k, v) in attrs {
            self.buf.push(' ');
            self.buf.push_str(k);
            self.buf.push_str("=\"");
            self.buf.push_str(&escape(v));
            self.buf.push('"');
        }
        self.buf.push_str(">\n");
        self.depth += 1;
    }

    pub fn close(&mut self, name: &str) {
        self.depth = self.depth.saturating_sub(1);
        self.indent();
        self.buf.push_str("</");
        self.buf.push_str(name);
        self.buf.push_str(">\n");
    }

    /// `<name>text</name>` on a single line — no whitespace inside the element.
    pub fn leaf(&mut self, name: &str, text: &str) {
        self.indent();
        self.buf.push('<');
        self.buf.push_str(name);
        self.buf.push('>');
        self.buf.push_str(&escape(text));
        self.buf.push_str("</");
        self.buf.push_str(name);
        self.buf.push_str(">\n");
    }

    pub fn leaf_i64(&mut self, name: &str, v: i64) {
        self.leaf(name, &v.to_string());
    }

    pub fn empty_attr(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.indent();
        self.buf.push('<');
        self.buf.push_str(name);
        for (k, v) in attrs {
            self.buf.push(' ');
            self.buf.push_str(k);
            self.buf.push_str("=\"");
            self.buf.push_str(&escape(v));
            self.buf.push('"');
        }
        self.buf.push_str("/>\n");
    }

    pub fn finish(self) -> String {
        self.buf
    }
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// Percent-encode a filesystem path for use inside a `file://` URL.
///
/// Keeps RFC 3986 unreserved characters, the path separator, and the two `pchar`
/// members `:` and `@` — a Windows drive letter (`C:/Media`) must survive intact,
/// since `C%3A` does not resolve. Everything else is encoded bytewise, which
/// handles spaces and non-ASCII filenames correctly.
pub fn percent_encode_path(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    for b in p.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'.'
            | b'_'
            | b'~'
            | b'/'
            | b':'
            | b'@' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_has_no_internal_whitespace() {
        let mut x = Xml::new();
        x.open("a");
        x.leaf("pathurl", "file:///V/DAY 03/A001.mov");
        x.close("a");
        let s = x.finish();
        assert!(s.contains("<pathurl>file:///V/DAY 03/A001.mov</pathurl>"));
    }

    #[test]
    fn escapes_ampersand_in_text() {
        let mut x = Xml::new();
        x.leaf("name", "R&D_take.mov");
        assert_eq!(x.finish(), "<name>R&amp;D_take.mov</name>\n");
    }

    #[test]
    fn percent_encodes_spaces_and_unicode() {
        assert_eq!(percent_encode_path("/a b/c.mov"), "/a%20b/c.mov");
        assert_eq!(percent_encode_path("/caf\u{e9}.wav"), "/caf%C3%A9.wav");
        assert_eq!(percent_encode_path("/A001_R1AB.mov"), "/A001_R1AB.mov");
    }

    #[test]
    fn preserves_windows_drive_colon() {
        assert_eq!(percent_encode_path("/C:/Media/a.mov"), "/C:/Media/a.mov");
    }
}
