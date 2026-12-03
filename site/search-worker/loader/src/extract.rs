//! Turns one page's `<main>` into searchable sections, and the A–Z index into one entry each.

use serde::Serialize;

use crate::LoaderError;
use crate::entities::decode;
use crate::html::{Kind, Tag, Token, tokenize};

/// Where the published site lives; every section URL is absolute under it.
pub const ORIGIN: &str = "https://curvebook.org";

/// The homepage section that may name competitors (`docs/clean-room.md`); never indexed.
pub const SWITCHING_LABEL: &str = "switching-title";

/// One searchable unit: a page's intro text, one `h2`/`h3` section, or one A–Z entry.
///
/// A–Z entries keep their term in `heading` and leave `title` empty, so the index treats them
/// like section headings rather than as very short page titles. Empty fields are not indexed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    pub id: usize,
    pub url: String,
    pub title: String,
    pub heading: String,
    pub body: String,
    pub terms: String,
    pub kind: SectionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionKind {
    Page,
    Az,
}

/// The absolute URL of a staged file, e.g. `manual/latest/fitting.html`.
pub fn page_url(rel_path: &str) -> String {
    if rel_path == "index.html" { format!("{ORIGIN}/") } else { format!("{ORIGIN}/{rel_path}") }
}

/// Resolves `href` found on the staged page `base_rel` to an absolute URL.
pub fn resolve(base_rel: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.starts_with("https://") || href.starts_with("http://") {
        return Some(href.to_owned());
    }
    if href.starts_with('#') {
        return Some(format!("{}{href}", page_url(base_rel)));
    }
    if let Some(abs) = href.strip_prefix('/') {
        return (!abs.starts_with('/')).then(|| format!("{ORIGIN}/{abs}"));
    }
    if href.contains(':') {
        return None;
    }
    let (path, fragment) = href.split_once('#').map_or((href, None), |(p, f)| (p, Some(f)));
    let mut parts: Vec<&str> = base_rel.split('/').collect();
    parts.pop();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    let mut url = format!("{ORIGIN}/{}", parts.join("/"));
    if let Some(f) = fragment {
        url.push('#');
        url.push_str(f);
    }
    Some(url)
}

fn html_error(page: &str, e: crate::html::HtmlError) -> LoaderError {
    LoaderError::Html { page: page.to_owned(), offset: e.offset, detail: e.detail }
}

fn contract(page: &str, detail: impl Into<String>) -> LoaderError {
    LoaderError::Contract { page: page.to_owned(), detail: detail.into() }
}

/// The token range strictly inside the first `<main>` element.
fn main_range(page: &str, tokens: &[Token]) -> Result<(usize, usize), LoaderError> {
    let open =
        tokens.iter().position(|t| matches!(&t.kind, Kind::Start(tag) if tag.name == "main")).ok_or_else(|| contract(page, "no <main> element"))?;
    let mut depth = 0usize;
    for (i, t) in tokens.iter().enumerate().skip(open + 1) {
        match &t.kind {
            Kind::Start(tag) if tag.name == "main" && !tag.is_void() => depth += 1,
            Kind::End(name) if name == "main" => {
                if depth == 0 {
                    return Ok((open + 1, i));
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    Err(contract(page, "<main> is never closed"))
}

/// Elements whose text is navigation, decoration or hidden UI rather than content.
fn skipped(tag: &Tag) -> bool {
    matches!(tag.name.as_str(), "nav" | "script" | "style" | "template" | "noscript" | "button" | "form" | "svg" | "dialog")
        || (tag.name == "details" && tag.has_class("toc"))
        || tag.has_attr("popover")
        || tag.has_attr("hidden")
        || tag.attr("aria-hidden") == Some("true")
        || tag.attr("aria-labelledby") == Some(SWITCHING_LABEL)
}

/// Tags that separate words; inline tags such as `<sub>` in `EC<sub>50</sub>` do not.
fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "li"
            | "ul"
            | "ol"
            | "dl"
            | "dt"
            | "dd"
            | "td"
            | "th"
            | "tr"
            | "table"
            | "thead"
            | "tbody"
            | "br"
            | "hr"
            | "pre"
            | "blockquote"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "figure"
            | "figcaption"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "summary"
            | "details"
    )
}

/// Collapses runs of whitespace to single spaces and trims.
pub fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

enum Capture {
    Body,
    Title,
    Heading { level: String, id: String, text: String },
}

struct Open {
    url: String,
    heading: String,
    body: String,
}

/// Extracts the sections of one content page at staged path `rel_path`.
pub fn extract_page(rel_path: &str, html: &str) -> Result<Vec<Section>, LoaderError> {
    let tokens = tokenize(html).map_err(|e| html_error(rel_path, e))?;
    let (from, to) = main_range(rel_path, &tokens)?;
    let base = page_url(rel_path);
    let mut title = String::new();
    let mut sections = Vec::new();
    let mut open = Open { url: base.clone(), heading: String::new(), body: String::new() };
    let mut capture = Capture::Body;
    let mut skip: Option<(String, usize)> = None;
    let mut skipped_switching = false;
    for t in tokens.get(from..to).unwrap_or(&[]) {
        if let Some((name, depth)) = skip.as_mut() {
            match &t.kind {
                Kind::Start(tag) if tag.name == *name && !tag.is_void() => *depth += 1,
                Kind::End(end) if end == name => {
                    *depth -= 1;
                    if *depth == 0 {
                        skip = None;
                    }
                }
                _ => {}
            }
            continue;
        }
        match &t.kind {
            Kind::Start(tag) if skipped(tag) => {
                skipped_switching |= tag.attr("aria-labelledby") == Some(SWITCHING_LABEL);
                if !tag.is_void() {
                    skip = Some((tag.name.clone(), 1));
                }
            }
            Kind::Start(tag) if tag.name == "h1" => capture = Capture::Title,
            Kind::Start(tag) if matches!(tag.name.as_str(), "h2" | "h3") && tag.attr("id").is_some_and(|id| !id.is_empty()) => {
                let id = tag.attr("id").unwrap_or("").to_owned();
                capture = Capture::Heading { level: tag.name.clone(), id, text: String::new() };
            }
            Kind::Start(tag) => {
                if is_block(&tag.name) {
                    push_space(&mut capture, &mut title, &mut open);
                }
            }
            Kind::End(name) => {
                let closes_heading = matches!(&capture, Capture::Heading { level, .. } if level == name);
                if matches!(capture, Capture::Title) && name == "h1" {
                    capture = Capture::Body;
                } else if closes_heading {
                    if let Capture::Heading { id, text, .. } = std::mem::replace(&mut capture, Capture::Body) {
                        let next = Open { url: format!("{base}#{id}"), heading: squash(&text), body: String::new() };
                        push_section(&mut sections, std::mem::replace(&mut open, next));
                    }
                } else if is_block(name) {
                    push_space(&mut capture, &mut title, &mut open);
                }
            }
            Kind::Text => {
                let text = decode(t.source(html));
                match &mut capture {
                    Capture::Body => open.body.push_str(&text),
                    Capture::Title => title.push_str(&text),
                    Capture::Heading { text: buf, .. } => buf.push_str(&text),
                }
            }
            Kind::Markup => {}
        }
    }
    push_section(&mut sections, open);
    if html.contains(SWITCHING_LABEL) && !skipped_switching {
        return Err(contract(rel_path, "the switching section is no longer marked with aria-labelledby=\"switching-title\""));
    }
    let title = squash(&title);
    if title.is_empty() {
        return Err(contract(rel_path, "no <h1> inside <main>"));
    }
    for s in &mut sections {
        s.title.clone_from(&title);
    }
    Ok(sections)
}

fn push_space(capture: &mut Capture, title: &mut String, open: &mut Open) {
    match capture {
        Capture::Body => open.body.push(' '),
        Capture::Title => title.push(' '),
        Capture::Heading { text, .. } => text.push(' '),
    }
}

fn push_section(sections: &mut Vec<Section>, open: Open) {
    let body = squash(&open.body);
    if body.is_empty() && open.heading.is_empty() {
        return;
    }
    sections.push(Section { id: 0, url: open.url, title: String::new(), heading: open.heading, body, terms: String::new(), kind: SectionKind::Page });
}

/// Extracts one entry per `<li><a href>term</a> <span class="badge">category</span></li>` (term in
/// `heading`, category in `terms`) from
/// the A–Z index page. List items without a badge (the letter jump links) are not entries.
pub fn extract_az(rel_path: &str, html: &str) -> Result<Vec<Section>, LoaderError> {
    let tokens = tokenize(html).map_err(|e| html_error(rel_path, e))?;
    let (from, to) = main_range(rel_path, &tokens)?;
    let mut entries = Vec::new();
    let (mut href, mut term, mut badge) = (None::<String>, String::new(), String::new());
    let (mut in_link, mut in_badge) = (false, false);
    for t in tokens.get(from..to).unwrap_or(&[]) {
        match &t.kind {
            Kind::Start(tag) if tag.name == "li" => {
                (href, term, badge) = (None, String::new(), String::new());
                (in_link, in_badge) = (false, false);
            }
            Kind::Start(tag) if tag.name == "a" && href.is_none() => {
                href = tag.attr("href").map(str::to_owned);
                in_link = true;
            }
            Kind::Start(tag) if tag.name == "span" && tag.has_class("badge") => in_badge = true,
            Kind::End(name) if name == "a" => in_link = false,
            Kind::End(name) if name == "span" => in_badge = false,
            Kind::End(name) if name == "li" => {
                let (term_text, badge_text) = (squash(&term), squash(&badge));
                if let Some(url) = href.as_deref().filter(|_| !term_text.is_empty() && !badge_text.is_empty()).and_then(|h| resolve(rel_path, h)) {
                    entries.push(Section {
                        id: 0,
                        url,
                        title: String::new(),
                        heading: term_text,
                        body: String::new(),
                        terms: badge_text,
                        kind: SectionKind::Az,
                    });
                }
                href = None;
            }
            Kind::Text if in_link => term.push_str(&decode(t.source(html))),
            Kind::Text if in_badge => badge.push_str(&decode(t.source(html))),
            _ => {}
        }
    }
    if entries.is_empty() {
        return Err(contract(rel_path, "no A–Z entries (<li><a href>…</a> <span class=\"badge\">…</span></li>)"));
    }
    Ok(entries)
}
