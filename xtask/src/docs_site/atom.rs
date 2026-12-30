//! RFC 4287 Atom syndication feed (`releases.xml`) generated deterministically from `docs/releases.html`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use curvebook_platform::write_atomic;

use super::seo::SITE_BASE_URL;
use crate::scan_util::{HtmlEvent, HtmlWalkMode, parse_html_tag_attributes, walk_html_events};
use crate::text_decode::unescape_html_attr;

pub const ATOM_FEED_REL_PATH: &str = "releases.xml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseEntry {
    pub id: String,
    pub date: String,
    pub title: String,
    pub lead: String,
    pub highlights: Vec<String>,
}

fn is_valid_iso_date(s: &str) -> bool {
    let Ok([y0, y1, y2, y3, b'-', m0, m1, b'-', d0, d1]) = <[u8; 10]>::try_from(s.as_bytes()) else {
        return false;
    };
    if ![y0, y1, y2, y3, m0, m1, d0, d1].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let month = (m0 - b'0') * 10 + (m1 - b'0');
    let day = (d0 - b'0') * 10 + (d1 - b'0');
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn extract_iso_date(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for start in 0..=bytes.len() - 10 {
        let prev_ok = start.checked_sub(1).and_then(|i| bytes.get(i)).is_none_or(|b| !b.is_ascii_digit());
        let next_ok = bytes.get(start + 10).is_none_or(|b| !b.is_ascii_digit());
        if prev_ok
            && next_ok
            && let Some(cand) = text.get(start..start + 10)
            && is_valid_iso_date(cand)
        {
            return Some(cand.to_owned());
        }
    }
    None
}

fn squash_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

struct SectionParser {
    id: String,
    section_depth: usize,
    in_eyebrow: bool,
    eyebrow_text: String,
    in_h2: bool,
    seen_h2: bool,
    title_text: String,
    in_lead_p: bool,
    lead_text: Option<String>,
    lead_buf: String,
    in_h3: bool,
    h3_buf: String,
    expect_highlights_ul: bool,
    highlights_ul_depth: usize,
    in_highlight_li: bool,
    li_buf: String,
    highlights: Vec<String>,
    ul_depth: usize,
    details_depth: usize,
}

impl SectionParser {
    fn new(id: String) -> Self {
        Self {
            id,
            section_depth: 1,
            in_eyebrow: false,
            eyebrow_text: String::new(),
            in_h2: false,
            seen_h2: false,
            title_text: String::new(),
            in_lead_p: false,
            lead_text: None,
            lead_buf: String::new(),
            in_h3: false,
            h3_buf: String::new(),
            expect_highlights_ul: false,
            highlights_ul_depth: 0,
            in_highlight_li: false,
            li_buf: String::new(),
            highlights: Vec::new(),
            ul_depth: 0,
            details_depth: 0,
        }
    }

    fn push_text(&mut self, raw: &str) {
        let decoded = unescape_html_attr(raw);
        if self.in_eyebrow {
            self.eyebrow_text.push_str(&decoded);
        } else if self.in_h2 {
            self.title_text.push_str(&decoded);
        } else if self.in_lead_p {
            self.lead_buf.push_str(&decoded);
        } else if self.in_h3 {
            self.h3_buf.push_str(&decoded);
        } else if self.in_highlight_li {
            self.li_buf.push_str(&decoded);
        }
    }

    fn handle_open(&mut self, tag_lower: &str, trimmed: &str, self_closing: bool) {
        if self_closing {
            return;
        }
        match tag_lower {
            "section" => self.section_depth += 1,
            "details" => self.details_depth += 1,
            "ul" => {
                self.ul_depth += 1;
                if self.expect_highlights_ul && self.highlights_ul_depth == 0 {
                    self.highlights_ul_depth = 1;
                    self.expect_highlights_ul = false;
                } else if self.highlights_ul_depth > 0 {
                    self.highlights_ul_depth += 1;
                }
            }
            "li" if self.highlights_ul_depth == 1 && !self.in_highlight_li => {
                self.in_highlight_li = true;
                self.li_buf.clear();
            }
            "h2" if !self.seen_h2 => {
                self.in_h2 = true;
                self.seen_h2 = true;
            }
            "h3" => {
                self.expect_highlights_ul = false;
                self.in_h3 = true;
                self.h3_buf.clear();
            }
            "p" => {
                let attrs = parse_html_tag_attributes(trimmed);
                let is_eyebrow = attrs.iter().any(|(k, v)| k.eq_ignore_ascii_case("class") && v.split_whitespace().any(|c| c == "eyebrow"));
                if is_eyebrow && self.eyebrow_text.is_empty() {
                    self.in_eyebrow = true;
                } else if self.seen_h2 && self.lead_text.is_none() && self.ul_depth == 0 && self.details_depth == 0 {
                    self.in_lead_p = true;
                    self.lead_buf.clear();
                }
            }
            _ => {}
        }
    }

    fn handle_close(&mut self, tag_lower: &str) -> bool {
        match tag_lower {
            "section" => {
                self.section_depth = self.section_depth.saturating_sub(1);
                return self.section_depth == 0;
            }
            "details" => self.details_depth = self.details_depth.saturating_sub(1),
            "ul" => {
                self.ul_depth = self.ul_depth.saturating_sub(1);
                if self.highlights_ul_depth > 0 {
                    self.highlights_ul_depth -= 1;
                }
            }
            "li" if self.in_highlight_li && self.highlights_ul_depth == 1 => {
                let item = squash_ws(&self.li_buf);
                if !item.is_empty() {
                    self.highlights.push(item);
                }
                self.li_buf.clear();
                self.in_highlight_li = false;
            }
            "h2" if self.in_h2 => self.in_h2 = false,
            "h3" if self.in_h3 => {
                self.expect_highlights_ul = squash_ws(&self.h3_buf).eq_ignore_ascii_case("highlights");
                self.h3_buf.clear();
                self.in_h3 = false;
            }
            "p" => {
                if self.in_eyebrow {
                    self.in_eyebrow = false;
                } else if self.in_lead_p {
                    self.lead_text = Some(squash_ws(&self.lead_buf));
                    self.lead_buf.clear();
                    self.in_lead_p = false;
                }
            }
            _ => {}
        }
        false
    }

    fn finish(self) -> Result<ReleaseEntry, String> {
        let date = extract_iso_date(&self.eyebrow_text).ok_or_else(|| {
            format!(
                "docs/releases.html: release section `#{}` is missing a valid YYYY-MM-DD date in `.eyebrow` (found `{}`)",
                self.id,
                squash_ws(&self.eyebrow_text)
            )
        })?;
        let title = squash_ws(&self.title_text);
        if title.is_empty() {
            return Err(format!("docs/releases.html: release section `#{}` is missing a non-empty `<h2>` title", self.id));
        }
        let lead = self.lead_text.unwrap_or_default();
        Ok(ReleaseEntry { id: self.id, date, title, lead, highlights: self.highlights })
    }
}

pub fn parse_release_entries(releases_html: &str) -> Result<Vec<ReleaseEntry>, String> {
    let mut entries = Vec::new();
    let mut seen_ids = BTreeSet::new();
    let mut active: Option<SectionParser> = None;

    walk_html_events(releases_html, HtmlWalkMode::Strict, &["title", "textarea"], |ev| {
        match ev {
            HtmlEvent::Text { text, .. } => {
                if let Some(cur) = active.as_mut() {
                    cur.push_text(text);
                }
            }
            HtmlEvent::Tag { trimmed, tag_lower, is_close, self_closing, .. } => {
                if let Some(cur) = active.as_mut() {
                    if is_close {
                        if cur.handle_close(tag_lower)
                            && let Some(done) = active.take()
                        {
                            entries.push(done.finish()?);
                        }
                    } else {
                        cur.handle_open(tag_lower, trimmed, self_closing);
                    }
                } else if !is_close && !self_closing && tag_lower == "section" {
                    let attrs = parse_html_tag_attributes(trimmed);
                    if let Some((_, id_val)) = attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case("id")) {
                        let id = id_val.trim();
                        if id.starts_with('v') && id.as_bytes().get(1).is_some_and(u8::is_ascii_digit) {
                            if !seen_ids.insert(id.to_owned()) {
                                return Err(format!("docs/releases.html: duplicate release section id `#{id}`"));
                            }
                            active = Some(SectionParser::new(id.to_owned()));
                        }
                    }
                }
            }
            HtmlEvent::RawText { .. } | HtmlEvent::Comment { .. } | HtmlEvent::Cdata { .. } => {}
        }
        Ok(std::ops::ControlFlow::Continue(()))
    })?;

    if let Some(unclosed) = active {
        return Err(format!("docs/releases.html: unclosed release `<section id=\"{}\">`", unclosed.id));
    }
    if entries.is_empty() {
        return Err(String::from("docs/releases.html: parsed zero release `<section id=\"v...\">` entries for Atom feed"));
    }
    Ok(entries)
}

pub fn render_atom_feed(entries: &[ReleaseEntry]) -> Result<String, String> {
    if entries.is_empty() {
        return Err(String::from("cannot render Atom feed with zero release entries"));
    }
    let latest_date =
        entries.iter().map(|e| e.date.as_str()).max().ok_or_else(|| String::from("cannot determine latest release date for Atom feed"))?;
    let base = SITE_BASE_URL;
    let feed_url = format!("{base}{ATOM_FEED_REL_PATH}");
    let releases_url = format!("{base}releases.html");

    let mut out = String::with_capacity(4096);
    let _ = writeln!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<feed xmlns=\"http://www.w3.org/2005/Atom\">\n\
  <id>{}</id>\n\
  <title>CurveBook Releases</title>\n\
  <subtitle>User-facing release notes and highlights for CurveBook</subtitle>\n\
  <link rel=\"self\" type=\"application/atom+xml\" href=\"{}\"/>\n\
  <link rel=\"alternate\" type=\"text/html\" href=\"{}\"/>\n\
  <updated>{latest_date}T00:00:00Z</updated>\n\
  <author>\n\
    <name>CurveBook</name>\n\
    <uri>{}</uri>\n\
  </author>",
        xml_escape(&feed_url),
        xml_escape(&feed_url),
        xml_escape(&releases_url),
        xml_escape(base),
    );
    for entry in entries {
        if !is_valid_iso_date(&entry.date) {
            return Err(format!("release entry `{}` has invalid ISO date `{}`", entry.id, entry.date));
        }
        let entry_url = format!("{releases_url}#{}", entry.id);
        let mut summary = entry.lead.clone();
        if !entry.highlights.is_empty() {
            if !summary.is_empty() {
                summary.push_str("\n\nHighlights:\n");
            } else {
                summary.push_str("Highlights:\n");
            }
            for item in &entry.highlights {
                let _ = writeln!(summary, "- {item}");
            }
            summary = summary.trim_end().to_owned();
        }
        let _ = writeln!(
            out,
            "  <entry>\n\
    <id>{}</id>\n\
    <title>{}</title>\n\
    <link rel=\"alternate\" type=\"text/html\" href=\"{}\"/>\n\
    <updated>{}T00:00:00Z</updated>\n\
    <summary type=\"text\">{}</summary>\n\
  </entry>",
            xml_escape(&entry_url),
            xml_escape(&entry.title),
            xml_escape(&entry_url),
            entry.date,
            xml_escape(&summary),
        );
    }
    out.push_str("</feed>\n");
    Ok(out)
}

pub fn build_atom_feed(root: &Path) -> Result<String, String> {
    let releases_path = root.join("docs/releases.html");
    let html = std::fs::read_to_string(&releases_path).map_err(|e| format!("read {}: {e}", releases_path.display()))?;
    let entries = parse_release_entries(&html)?;
    render_atom_feed(&entries)
}

pub(crate) fn write_atom_feed_into(root: &Path, out_dir: &Path) -> Result<String, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    let xml = build_atom_feed(root)?;
    let path = out_dir.join(ATOM_FEED_REL_PATH);
    write_atomic(&path, xml.as_bytes()).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_releases_html_and_renders_valid_atom_feed() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let html = std::fs::read_to_string(workspace.join("docs/releases.html")).unwrap();
        let entries = parse_release_entries(&html).unwrap();
        assert!(entries.len() >= 8, "expected >= 8 releases, got {}", entries.len());
        assert_eq!(entries[0].id, "v0-5-0");
        assert_eq!(entries[0].date, "2026-12-30");
        assert_eq!(entries[0].title, "CurveBook v0.5.0");
        assert!(!entries[0].lead.is_empty());
        assert!(entries[0].highlights.len() >= 5, "expected highlights bullets for v0.5.0");

        let xml = render_atom_feed(&entries).unwrap();
        assert_eq!(xml, build_atom_feed(workspace).unwrap());
        assert!(
            xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<feed xmlns=\"http://www.w3.org/2005/Atom\">")
                && xml.contains("<id>https://curvebook.org/releases.xml</id>")
                && xml.contains("<link rel=\"self\" type=\"application/atom+xml\" href=\"https://curvebook.org/releases.xml\"/>")
                && xml.contains("<link rel=\"alternate\" type=\"text/html\" href=\"https://curvebook.org/releases.html\"/>")
                && xml.contains("<updated>2026-12-30T00:00:00Z</updated>")
                && xml.contains("<id>https://curvebook.org/releases.html#v0-5-0</id>")
                && xml.contains("Highlights:\n- ")
                && xml.ends_with("</feed>\n")
        );
    }

    #[test]
    fn atom_parser_escapes_xml_and_fails_closed_on_invalid_input() {
        let sample = "<main><section id=\"v1-0-0\"><p class=\"eyebrow\">Current · 2027-01-15</p><h2>CurveBook &amp; v1.0 &lt;final&gt;</h2><p>Fast &amp; exact \"stats\".</p><h3>Highlights</h3><ul><li><strong>One:</strong> a &lt; b &amp; c.</li></ul></section></main>";
        let entries = parse_release_entries(sample).unwrap();
        assert_eq!(entries.len(), 1);
        let xml = render_atom_feed(&entries).unwrap();
        assert!(
            xml.contains("<title>CurveBook &amp; v1.0 &lt;final&gt;</title>")
                && xml.contains("Fast &amp; exact &quot;stats&quot;.")
                && xml.contains("- One: a &lt; b &amp; c.")
        );

        assert!(parse_release_entries("<main><section id=\"summary\"><h1>No releases</h1></section></main>").unwrap_err().contains("zero release"));
        assert!(
            parse_release_entries("<section id=\"v0-9-0\"><p class=\"eyebrow\">No date here</p><h2>v0.9.0</h2></section>")
                .unwrap_err()
                .contains("YYYY-MM-DD")
        );
        assert!(
            parse_release_entries("<section id=\"v0-9-0\"><p class=\"eyebrow\">2026-13-40</p><h2>v0.9.0</h2></section>")
                .unwrap_err()
                .contains("YYYY-MM-DD")
        );
        assert!(
            parse_release_entries("<section id=\"v0-9-0\"><p class=\"eyebrow\">2026-12-01</p><h2>   </h2></section>")
                .unwrap_err()
                .contains("non-empty `<h2>`")
        );
        assert!(
            parse_release_entries(
                "<section id=\"v0-9-0\"><p class=\"eyebrow\">2026-12-01</p><h2>A</h2></section><section id=\"v0-9-0\"><p class=\"eyebrow\">2026-12-02</p><h2>B</h2></section>"
            )
            .unwrap_err()
            .contains("duplicate release section id")
        );
    }
}
