//! Turns one page's `<main>` into searchable sections, and the A–Z index into one entry each.

use serde::Serialize;

use crate::LoaderError;
use crate::entities::decode;
use crate::html::{Kind, SkipStep, SkipTag, Tag, Token, tokenize};

/// Where the published site lives; every section URL is absolute under it.
pub const ORIGIN: &str = "https://curvebook.org";

/// The homepage section that may name competitors (`docs/clean-room.md`); never indexed.
pub const SWITCHING_LABEL: &str = "switching-title";

/// Staged path prefix for generated registry pages, which skip `<pre>` dumps and index entry
/// cards and anchored table rows as compact, deep-linkable sections.
pub const REGISTRY_PREFIX: &str = "manual/latest/registry/";

/// True if `rel_path` is a generated manual registry page.
pub fn is_registry_page(rel_path: &str) -> bool {
    rel_path.starts_with(REGISTRY_PREFIX)
}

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
    pub category: String,
    pub kind: SectionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SectionKind {
    Page,
    Az,
}

/// True if `v` begins with an RFC 3986 URI scheme (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) ":"`).
pub(crate) fn has_uri_scheme(v: &str) -> bool {
    let Some((scheme, _)) = v.split_once(':') else { return false };
    let bytes = scheme.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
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
        if abs.starts_with('/') {
            return None;
        }
        let (path, fragment) = abs.split_once('#').map_or((abs, None), |(p, f)| (p, Some(f)));
        let (path, query) = path.split_once('?').map_or((path, None), |(p, q)| (p, Some(q)));
        let canonical = if path == "index.html" { "" } else { path };
        let mut url = format!("{ORIGIN}/{canonical}");
        if let Some(q) = query {
            url.push('?');
            url.push_str(q);
        }
        if let Some(f) = fragment {
            url.push('#');
            url.push_str(f);
        }
        return Some(url);
    }
    if has_uri_scheme(href) {
        return None;
    }
    let (path, fragment) = href.split_once('#').map_or((href, None), |(p, f)| (p, Some(f)));
    let (path, query) = path.split_once('?').map_or((path, None), |(p, q)| (p, Some(q)));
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
    let joined = parts.join("/");
    let canonical = if joined == "index.html" { "" } else { joined.as_str() };
    let mut url = format!("{ORIGIN}/{canonical}");
    if let Some(q) = query {
        url.push('?');
        url.push_str(q);
    }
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

/// The token range strictly inside the sole top-level `<main>` element.
fn main_range(page: &str, tokens: &[Token]) -> Result<(usize, usize), LoaderError> {
    let open =
        tokens.iter().position(|t| matches!(&t.kind, Kind::Start(tag) if tag.name == "main")).ok_or_else(|| contract(page, "no <main> element"))?;
    let mut depth = 0usize;
    let mut close = None;
    for (i, t) in tokens.iter().enumerate().skip(open + 1) {
        match &t.kind {
            Kind::Start(tag) if tag.name == "main" && !tag.is_void() => depth += 1,
            Kind::End(name) if name == "main" => {
                if depth == 0 {
                    close = Some(i);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let close = close.ok_or_else(|| contract(page, "<main> is never closed"))?;
    if tokens.get(close + 1..).unwrap_or(&[]).iter().any(|t| matches!(&t.kind, Kind::Start(tag) if tag.name == "main")) {
        return Err(contract(page, "more than one <main> element"));
    }
    Ok((open + 1, close))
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
///
/// Generated registry pages (`manual/latest/registry/*.html`) skip `<pre>` schema dumps and table
/// header rows (`<thead>`), extracting `<div class="entry-card" id="...">` cards and `<tr id="...">`
/// rows as compact, deep-linkable sections. All other pages are extracted in full.
pub fn extract_page(rel_path: &str, html: &str) -> Result<Vec<Section>, LoaderError> {
    let tokens = tokenize(html).map_err(|e| html_error(rel_path, e))?;
    let (from, to) = main_range(rel_path, &tokens)?;
    let base = page_url(rel_path);
    let body_tokens = tokens.get(from..to).unwrap_or(&[]);
    let (title, mut sections, skipped_switching) = if is_registry_page(rel_path) {
        extract_registry_tokens(html, &base, body_tokens)
    } else {
        extract_standard_tokens(html, &base, body_tokens)
    };
    if html.contains(SWITCHING_LABEL) && !skipped_switching {
        return Err(contract(rel_path, "the switching section is no longer marked with aria-labelledby=\"switching-title\""));
    }
    let title = squash(&title);
    if title.is_empty() {
        return Err(contract(rel_path, "no <h1> inside <main>"));
    }
    if sections.is_empty() {
        return Err(contract(rel_path, "no indexable content inside <main>"));
    }
    for s in &mut sections {
        s.title.clone_from(&title);
    }
    Ok(sections)
}

fn extract_standard_tokens(html: &str, base: &str, tokens: &[Token]) -> (String, Vec<Section>, bool) {
    let mut title = String::new();
    let mut sections = Vec::new();
    let mut open = Open { url: base.to_owned(), heading: String::new(), body: String::new() };
    let mut capture = Capture::Body;
    let mut skip = SkipTag::default();
    let mut skipped_switching = false;
    for t in tokens {
        if skip.advance(t) != SkipStep::NotSkipping {
            continue;
        }
        match &t.kind {
            Kind::Start(tag) if skipped(tag) => {
                skipped_switching |= tag.attr("aria-labelledby") == Some(SWITCHING_LABEL);
                skip.start(tag);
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
    (title, sections, skipped_switching)
}

enum RegistryBlock {
    Card(CardState),
    Row(RowState),
}

struct CardState {
    id: String,
    div_depth: usize,
    heading: String,
    heading_tag: Option<String>,
    heading_done: bool,
    body: String,
}

impl CardState {
    fn new(id: String) -> Self {
        Self { id, div_depth: 1, heading: String::new(), heading_tag: None, heading_done: false, body: String::new() }
    }

    fn push_space(&mut self) {
        if self.heading_tag.is_some() {
            self.heading.push(' ');
        } else {
            self.body.push(' ');
        }
    }

    fn feed(&mut self, t: &Token, html: &str) -> bool {
        match &t.kind {
            Kind::Start(tag) => {
                if tag.name == "div" && !tag.is_void() {
                    self.div_depth += 1;
                    self.push_space();
                } else if !self.heading_done && self.heading_tag.is_none() && matches!(tag.name.as_str(), "h3" | "h4") && !tag.is_void() {
                    self.heading_tag = Some(tag.name.clone());
                } else if is_block(&tag.name) || (tag.name == "span" && tag.has_class("badge")) {
                    self.push_space();
                }
            }
            Kind::End(name) => {
                if name == "div" {
                    self.div_depth = self.div_depth.saturating_sub(1);
                    if self.div_depth == 0 {
                        return true;
                    }
                    self.push_space();
                } else if self.heading_tag.as_deref() == Some(name.as_str()) {
                    self.heading_tag = None;
                    self.heading_done = true;
                } else if is_block(name) {
                    self.push_space();
                }
            }
            Kind::Text => {
                let text = decode(t.source(html));
                if self.heading_tag.is_some() {
                    self.heading.push_str(&text);
                } else {
                    self.body.push_str(&text);
                }
            }
            Kind::Markup => {}
        }
        false
    }

    fn into_open(self, base: &str) -> Open {
        Open { url: format!("{base}#{}", self.id), heading: squash(&self.heading), body: self.body }
    }
}

struct RowState {
    id: String,
    tr_depth: usize,
    cell_depth: usize,
    current_cell: String,
    cells: Vec<String>,
}

impl RowState {
    fn new(id: String) -> Self {
        Self { id, tr_depth: 1, cell_depth: 0, current_cell: String::new(), cells: Vec::new() }
    }

    fn flush_cell(&mut self) {
        let text = squash(&self.current_cell);
        if !text.is_empty() {
            self.cells.push(text);
        }
        self.current_cell.clear();
    }

    fn feed(&mut self, t: &Token, html: &str) -> bool {
        match &t.kind {
            Kind::Start(tag) => {
                if tag.name == "tr" && !tag.is_void() {
                    self.tr_depth += 1;
                } else if matches!(tag.name.as_str(), "td" | "th") && !tag.is_void() {
                    if self.cell_depth == 0 {
                        self.current_cell.clear();
                    }
                    self.cell_depth += 1;
                } else if self.cell_depth > 0 && is_block(&tag.name) {
                    self.current_cell.push(' ');
                }
            }
            Kind::End(name) => {
                if matches!(name.as_str(), "td" | "th") && self.cell_depth > 0 {
                    self.cell_depth -= 1;
                    if self.cell_depth == 0 {
                        self.flush_cell();
                    }
                } else if name == "tr" {
                    self.tr_depth = self.tr_depth.saturating_sub(1);
                    if self.tr_depth == 0 {
                        if self.cell_depth > 0 {
                            self.flush_cell();
                        }
                        return true;
                    }
                } else if self.cell_depth > 0 && is_block(name) {
                    self.current_cell.push(' ');
                }
            }
            Kind::Text if self.cell_depth > 0 => {
                self.current_cell.push_str(&decode(t.source(html)));
            }
            _ => {}
        }
        false
    }

    fn into_open(mut self, base: &str) -> Open {
        if self.cell_depth > 0 {
            self.flush_cell();
        }
        let (heading, body) = split_row_cells(&self.id, &self.cells);
        Open { url: format!("{base}#{}", self.id), heading, body }
    }
}

fn split_row_cells(row_id: &str, cells: &[String]) -> (String, String) {
    let Some((first, rest)) = cells.split_first() else {
        return (String::new(), String::new());
    };
    // Format rows list a bare format ID in cell 0 (e.g. `csv`), a human label in cell 1, and
    // dotted extensions (e.g. `.csv`) in cell 2. When the dotted extension already appears in
    // the remaining cells, promote the human label to `heading` and drop the redundant bare ID so
    // search results match A–Z titles and use canonical dotted extension naming.
    if row_id.starts_with("format-") && !first.starts_with('.') {
        let dot_id = format!(".{first}");
        if let Some((label, tail)) = rest.split_first()
            && tail.iter().any(|cell| cell.contains(&dot_id))
        {
            return (label.clone(), tail.join(" "));
        }
    }
    (first.clone(), rest.join(" "))
}

struct RegistryExtractor<'a> {
    html: &'a str,
    base: &'a str,
    title: String,
    sections: Vec<Section>,
    open: Open,
    capture: Capture,
    block: Option<RegistryBlock>,
    skip: SkipTag,
    skipped_switching: bool,
}

impl<'a> RegistryExtractor<'a> {
    fn new(html: &'a str, base: &'a str) -> Self {
        Self {
            html,
            base,
            title: String::new(),
            sections: Vec::new(),
            open: Open { url: base.to_owned(), heading: String::new(), body: String::new() },
            capture: Capture::Body,
            block: None,
            skip: SkipTag::default(),
            skipped_switching: false,
        }
    }

    fn flush_open_for_block(&mut self) {
        let url = self.open.url.clone();
        let flushed = std::mem::replace(&mut self.open, Open { url, heading: String::new(), body: String::new() });
        push_section(&mut self.sections, flushed);
    }

    fn feed(&mut self, t: &Token) {
        if self.skip.advance(t) != SkipStep::NotSkipping {
            return;
        }
        if let Kind::Start(tag) = &t.kind
            && (skipped(tag) || matches!(tag.name.as_str(), "pre" | "thead"))
        {
            self.skipped_switching |= tag.attr("aria-labelledby") == Some(SWITCHING_LABEL);
            self.skip.start(tag);
            return;
        }
        if self.block.is_some() {
            self.feed_block(t);
        } else {
            self.feed_outer(t);
        }
    }

    fn feed_block(&mut self, t: &Token) {
        let closed = match self.block.as_mut() {
            Some(RegistryBlock::Card(card)) => card.feed(t, self.html),
            Some(RegistryBlock::Row(row)) => row.feed(t, self.html),
            None => false,
        };
        if closed && let Some(block) = self.block.take() {
            let open = match block {
                RegistryBlock::Card(card) => card.into_open(self.base),
                RegistryBlock::Row(row) => row.into_open(self.base),
            };
            push_section(&mut self.sections, open);
        }
    }

    fn feed_outer(&mut self, t: &Token) {
        match &t.kind {
            Kind::Start(tag) => self.feed_outer_start(tag),
            Kind::End(name) => self.feed_outer_end(name),
            Kind::Text => {
                let text = decode(t.source(self.html));
                match &mut self.capture {
                    Capture::Body => self.open.body.push_str(&text),
                    Capture::Title => self.title.push_str(&text),
                    Capture::Heading { text: buf, .. } => buf.push_str(&text),
                }
            }
            Kind::Markup => {}
        }
    }

    fn feed_outer_start(&mut self, tag: &Tag) {
        if tag.name == "h1" {
            self.capture = Capture::Title;
        } else if matches!(tag.name.as_str(), "h2" | "h3")
            && let Some(id) = tag.attr("id").filter(|id| !id.is_empty())
        {
            self.capture = Capture::Heading { level: tag.name.clone(), id: id.to_owned(), text: String::new() };
        } else if matches!(self.capture, Capture::Body)
            && tag.name == "div"
            && !tag.is_void()
            && tag.has_class("entry-card")
            && let Some(id) = tag.attr("id").filter(|id| !id.is_empty())
        {
            self.flush_open_for_block();
            self.block = Some(RegistryBlock::Card(CardState::new(id.to_owned())));
        } else if matches!(self.capture, Capture::Body)
            && tag.name == "tr"
            && !tag.is_void()
            && let Some(id) = tag.attr("id").filter(|id| !id.is_empty())
        {
            self.flush_open_for_block();
            self.block = Some(RegistryBlock::Row(RowState::new(id.to_owned())));
        } else if is_block(&tag.name) {
            push_space(&mut self.capture, &mut self.title, &mut self.open);
        }
    }

    fn feed_outer_end(&mut self, name: &str) {
        let closes_heading = matches!(&self.capture, Capture::Heading { level, .. } if level == name);
        if matches!(self.capture, Capture::Title) && name == "h1" {
            self.capture = Capture::Body;
        } else if closes_heading {
            if let Capture::Heading { id, text, .. } = std::mem::replace(&mut self.capture, Capture::Body) {
                let next = Open { url: format!("{}#{id}", self.base), heading: squash(&text), body: String::new() };
                push_section(&mut self.sections, std::mem::replace(&mut self.open, next));
            }
        } else if is_block(name) {
            push_space(&mut self.capture, &mut self.title, &mut self.open);
        }
    }

    fn finish(mut self) -> (String, Vec<Section>, bool) {
        if let Some(block) = self.block.take() {
            let open = match block {
                RegistryBlock::Card(card) => card.into_open(self.base),
                RegistryBlock::Row(row) => row.into_open(self.base),
            };
            push_section(&mut self.sections, open);
        }
        push_section(&mut self.sections, self.open);
        (self.title, self.sections, self.skipped_switching)
    }
}

fn extract_registry_tokens(html: &str, base: &str, tokens: &[Token]) -> (String, Vec<Section>, bool) {
    let mut ext = RegistryExtractor::new(html, base);
    for t in tokens {
        ext.feed(t);
    }
    ext.finish()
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
    sections.push(Section {
        id: 0,
        url: open.url,
        title: String::new(),
        heading: open.heading,
        body,
        category: String::new(),
        kind: SectionKind::Page,
    });
}

/// Extracts one entry per `<li><a href>term</a> <span class="badge">category</span></li>` (term in
/// `heading`, category in `category`) from the A–Z index page. Navigation, hidden elements, and
/// list items without a badge (such as letter jump links) are skipped.
pub fn extract_az(rel_path: &str, html: &str) -> Result<Vec<Section>, LoaderError> {
    let tokens = tokenize(html).map_err(|e| html_error(rel_path, e))?;
    let (from, to) = main_range(rel_path, &tokens)?;
    let mut entries = Vec::new();
    let (mut href, mut term, mut badge) = (None::<String>, String::new(), String::new());
    let (mut in_li, mut in_link, mut badge_depth) = (false, false, 0usize);
    let mut skip = SkipTag::default();
    for t in tokens.get(from..to).unwrap_or(&[]) {
        if skip.advance(t) != SkipStep::NotSkipping {
            continue;
        }
        match &t.kind {
            Kind::Start(tag) if skipped(tag) => {
                skip.start(tag);
            }
            Kind::Start(tag) if tag.name == "li" => {
                (href, term, badge) = (None, String::new(), String::new());
                (in_li, in_link, badge_depth) = (true, false, 0);
            }
            Kind::Start(tag) if in_li && tag.name == "a" && href.is_none() => {
                href = tag.attr("href").map(str::to_owned);
                in_link = true;
            }
            Kind::Start(tag) if in_li && tag.name == "span" && badge_depth > 0 => badge_depth += 1,
            Kind::Start(tag) if in_li && tag.name == "span" && tag.has_class("badge") => badge_depth = 1,
            Kind::End(name) if name == "a" => in_link = false,
            Kind::End(name) if name == "span" && badge_depth > 0 => badge_depth -= 1,
            Kind::End(name) if name == "li" && in_li => {
                let (term_text, badge_text) = (squash(&term), squash(&badge));
                if let Some(url) = href.as_deref().filter(|_| !term_text.is_empty() && !badge_text.is_empty()).and_then(|h| resolve(rel_path, h)) {
                    entries.push(Section {
                        id: 0,
                        url,
                        title: String::new(),
                        heading: term_text,
                        body: String::new(),
                        category: badge_text,
                        kind: SectionKind::Az,
                    });
                }
                (in_li, in_link, badge_depth, href) = (false, false, 0, None);
            }
            Kind::Text if in_link => term.push_str(&decode(t.source(html))),
            Kind::Text if badge_depth > 0 => badge.push_str(&decode(t.source(html))),
            _ => {}
        }
    }
    if entries.is_empty() {
        return Err(contract(rel_path, "no A–Z entries (<li><a href>…</a> <span class=\"badge\">…</span></li>)"));
    }
    Ok(entries)
}
