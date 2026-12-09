//! A small, forgiving HTML tokenizer for the site's own generated pages.
//!
//! It is not a full HTML5 parser: it splits a document into text, start tags, end tags and other
//! markup (comments, doctype), keeping byte spans so callers can copy the source through
//! unchanged. Raw-text elements (`script`, `style`, `textarea`, `title`) keep their content as one
//! text token. Malformed input returns an error instead of guessing.

use crate::entities::decode;

/// A tokenizer failure, with the byte offset where it was detected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlError {
    pub offset: usize,
    pub detail: &'static str,
}

/// A start tag. Names are lower-cased; attribute values are entity-decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub attrs: Vec<(String, Option<String>)>,
    pub self_closing: bool,
}

impl Tag {
    /// The decoded value of attribute `name`; `Some("")` for a bare boolean attribute.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_deref().unwrap_or(""))
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k == name)
    }

    /// True if the space-separated `class` attribute contains `class`.
    pub fn has_class(&self, class: &str) -> bool {
        self.attr("class").is_some_and(|v| v.split_ascii_whitespace().any(|c| c == class))
    }

    /// True for elements that never have an end tag.
    pub fn is_void(&self) -> bool {
        self.self_closing || is_void_name(&self.name)
    }

    /// Serialises the tag again, escaping attribute values.
    pub fn to_html(&self) -> String {
        let mut out = format!("<{}", self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            if let Some(v) = v {
                out.push_str("=\"");
                out.push_str(&escape_attr(v));
                out.push('"');
            }
        }
        out.push_str(if self.self_closing { " />" } else { ">" });
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Text,
    Start(Tag),
    End(String),
    /// Comments, doctype and processing instructions.
    Markup,
}

/// One token and its byte span `start..end` in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

impl Token {
    pub fn source<'a>(&self, html: &'a str) -> &'a str {
        html.get(self.start..self.end).unwrap_or("")
    }
}

/// Tracks a skipped HTML element and its same-name nesting depth.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SkipTag {
    state: Option<(String, usize)>,
}

/// Outcome of feeding one token to [`SkipTag::advance`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipStep {
    /// Not currently skipping; the caller should process the token normally.
    NotSkipping,
    /// Token was consumed inside the skipped element.
    Skipped,
    /// Token closed the outermost skipped element with the given tag name.
    Closed(String),
}

impl SkipTag {
    /// Begins skipping `tag` unless it is void/self-closing.
    pub fn start(&mut self, tag: &Tag) {
        if !tag.is_void() {
            self.state = Some((tag.name.clone(), 1));
        }
    }

    /// True if a skipped element is still open.
    pub fn is_active(&self) -> bool {
        self.state.is_some()
    }

    /// Consumes `token` if currently skipping.
    pub fn advance(&mut self, token: &Token) -> SkipStep {
        let Some((name, depth)) = self.state.as_mut() else {
            return SkipStep::NotSkipping;
        };
        match &token.kind {
            Kind::Start(tag) if tag.name == *name && !tag.is_void() => *depth += 1,
            Kind::End(end) if end == name => {
                *depth -= 1;
                if *depth == 0 {
                    let closed = self.state.take().map(|(n, _)| n).unwrap_or_default();
                    return SkipStep::Closed(closed);
                }
            }
            _ => {}
        }
        SkipStep::Skipped
    }
}

pub fn is_void_name(name: &str) -> bool {
    matches!(name, "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "source" | "track" | "wbr")
}

pub fn escape_attr(v: &str) -> String {
    v.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

const RAW_TEXT: [&str; 4] = ["script", "style", "textarea", "title"];

/// Splits `html` into tokens.
pub fn tokenize(html: &str) -> Result<Vec<Token>, HtmlError> {
    let bytes = html.as_bytes();
    let mut tokens = Vec::new();
    let mut pos = 0usize;
    let mut text_start = 0usize;
    while let Some(rel) = html.get(pos..).and_then(|rest| rest.find('<')) {
        let lt = pos + rel;
        let next = bytes.get(lt + 1).copied();
        let after = bytes.get(lt + 2).copied();
        let starts_tag = match next {
            Some(b'!' | b'?') => true,
            Some(b'/') => after.is_some_and(|b| b.is_ascii_alphabetic()),
            Some(b) => b.is_ascii_alphabetic(),
            None => false,
        };
        if !starts_tag {
            pos = lt + 1;
            continue;
        }
        push_text(&mut tokens, text_start, lt);
        let end = if html.get(lt..).is_some_and(|s| s.starts_with("<!--")) {
            let close_end = find_comment_end(html, lt + 4).ok_or(HtmlError { offset: lt, detail: "unclosed comment" })?;
            tokens.push(Token { kind: Kind::Markup, start: lt, end: close_end });
            close_end
        } else if matches!(next, Some(b'!' | b'?')) {
            let close = find_from(html, lt, ">").ok_or(HtmlError { offset: lt, detail: "unclosed markup declaration" })?;
            tokens.push(Token { kind: Kind::Markup, start: lt, end: close + 1 });
            close + 1
        } else if next == Some(b'/') {
            let close = find_from(html, lt, ">").ok_or(HtmlError { offset: lt, detail: "unclosed end tag" })?;
            let name = read_name(html, lt + 2).0;
            tokens.push(Token { kind: Kind::End(name), start: lt, end: close + 1 });
            close + 1
        } else {
            let (tag, tag_end) = parse_start_tag(html, lt)?;
            let raw = !tag.self_closing && RAW_TEXT.contains(&tag.name.as_str());
            let raw_name = tag.name.clone();
            tokens.push(Token { kind: Kind::Start(tag), start: lt, end: tag_end });
            if raw {
                let close = find_raw_close_tag(html, tag_end, &raw_name).ok_or(HtmlError { offset: lt, detail: "unclosed raw-text element" })?;
                push_text(&mut tokens, tag_end, close);
                close
            } else {
                tag_end
            }
        };
        pos = end;
        text_start = end;
    }
    push_text(&mut tokens, text_start, html.len());
    Ok(tokens)
}

fn push_text(tokens: &mut Vec<Token>, start: usize, end: usize) {
    if end > start {
        tokens.push(Token { kind: Kind::Text, start, end });
    }
}

fn find_from(html: &str, from: usize, needle: &str) -> Option<usize> {
    html.get(from..).and_then(|s| s.find(needle)).map(|i| i + from)
}

/// HTML5 comment-end scanner (handles abruptly-closed `<!-->` and `<!--->` as well as `-->` and `--!>`).
fn find_comment_end(html: &str, after_open: usize) -> Option<usize> {
    let mut state = 0u8;
    for (rel, &b) in html.as_bytes().get(after_open..)?.iter().enumerate() {
        state = match (state, b) {
            (0 | 1 | 4 | 5, b'>') => return Some(after_open + rel + 1),
            (0, b'-') => 1,
            (1 | 3 | 4, b'-') => 4,
            (2 | 5, b'-') => 3,
            (4, b'!') => 5,
            _ => 2,
        };
    }
    None
}

/// Finds `</tag_lower` followed by `>`, `/`, or ASCII whitespace (so `</titlebar>` cannot close `<title>`).
fn find_raw_close_tag(html: &str, from: usize, tag_lower: &str) -> Option<usize> {
    let b = html.as_bytes();
    let t = tag_lower.as_bytes();
    let end = b.len().checked_sub(2 + t.len())?;
    (from..=end).find(|&i| {
        b.get(i) == Some(&b'<')
            && b.get(i + 1) == Some(&b'/')
            && b.get(i + 2..i + 2 + t.len()).is_some_and(|s| s.eq_ignore_ascii_case(t))
            && matches!(b.get(i + 2 + t.len()), Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n' | b'\x0c'))
    })
}

/// Reads a tag or attribute name starting at `at`; returns it lower-cased and the end offset.
fn read_name(html: &str, at: usize) -> (String, usize) {
    let rest = html.get(at..).unwrap_or("");
    let len = rest.find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/' | '=')).unwrap_or(rest.len());
    (rest.get(..len).unwrap_or("").to_ascii_lowercase(), at + len)
}

fn skip_ws(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

fn parse_start_tag(html: &str, lt: usize) -> Result<(Tag, usize), HtmlError> {
    let bytes = html.as_bytes();
    let unclosed = HtmlError { offset: lt, detail: "unclosed start tag or attribute quote" };
    let (name, mut at) = read_name(html, lt + 1);
    let mut attrs = Vec::new();
    loop {
        at = skip_ws(bytes, at);
        match bytes.get(at) {
            None => return Err(unclosed),
            Some(b'>') => return Ok((Tag { name, attrs, self_closing: false }, at + 1)),
            Some(b'/') if bytes.get(at + 1) == Some(&b'>') => return Ok((Tag { name, attrs, self_closing: true }, at + 2)),
            Some(b'/') => at += 1,
            Some(_) => {
                let (key, key_end) = read_name(html, at);
                if key.is_empty() {
                    // A stray `=` or similar: step over it rather than loop forever.
                    at += 1;
                    continue;
                }
                at = skip_ws(bytes, key_end);
                if bytes.get(at) == Some(&b'=') {
                    at = skip_ws(bytes, at + 1);
                    let (value, value_end) = match bytes.get(at) {
                        Some(&q @ (b'"' | b'\'')) => {
                            let close = find_from(html, at + 1, if q == b'"' { "\"" } else { "'" }).ok_or(unclosed.clone())?;
                            (html.get(at + 1..close).unwrap_or(""), close + 1)
                        }
                        Some(_) => {
                            let rest = html.get(at..).unwrap_or("");
                            let len = rest.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(rest.len());
                            (rest.get(..len).unwrap_or(""), at + len)
                        }
                        None => return Err(unclosed),
                    };
                    attrs.push((key, Some(decode(value))));
                    at = value_end;
                } else {
                    attrs.push((key, None));
                }
            }
        }
    }
}
