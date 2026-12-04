//! Builds the results-page shell from the staged `404.html`, so search results share the site's
//! header, footer and stylesheet without the Worker knowing the template.
//!
//! The shell is served from `search.curvebook.org`, so every site link becomes absolute, and the
//! page's CSP `<meta>` is removed: the Worker sends the search page's policy as a header, and a
//! `style-src 'self'` meta would block the site stylesheet there. The header search form is
//! dropped so the results page shows exactly one search box, the one the Worker puts in `<main>`.

use crate::LoaderError;
use crate::extract::{ORIGIN, has_uri_scheme};
use crate::html::{Kind, Tag, tokenize};

pub const TITLE_SLOT: &str = "{{TITLE}}";
pub const MAIN_SLOT: &str = "{{MAIN}}";

const PAGE: &str = "404.html";

fn contract(detail: &str) -> LoaderError {
    LoaderError::Contract { page: PAGE.to_owned(), detail: detail.to_owned() }
}

/// Rewrites a link found on the root-level 404 page so it works from another origin.
fn absolute(value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty() || v.starts_with('#') || v.starts_with("//") {
        return None;
    }
    if let Some(path) = v.strip_prefix('/') {
        return Some(format!("{ORIGIN}/{path}"));
    }
    (!has_uri_scheme(v)).then(|| format!("{ORIGIN}/{v}"))
}

fn rewrite(tag: &Tag) -> Option<Tag> {
    let mut changed = false;
    let mut out = tag.clone();
    for (k, v) in &mut out.attrs {
        if matches!(k.as_str(), "href" | "src")
            && let Some(new) = v.as_deref().and_then(absolute)
        {
            *v = Some(new);
            changed = true;
        }
    }
    changed.then_some(out)
}

/// Returns the shell HTML with the `{{TITLE}}` and `{{MAIN}}` slots.
pub fn build_shell(html: &str) -> Result<String, LoaderError> {
    if html.contains("{{") {
        return Err(contract("contains `{{`, which would clash with the shell slots"));
    }
    let tokens = tokenize(html).map_err(|e| LoaderError::Html { page: PAGE.to_owned(), offset: e.offset, detail: e.detail })?;
    let mut out = String::with_capacity(html.len());
    let (mut found_csp, mut found_title, mut found_main) = (false, false, false);
    // Element being dropped (or replaced by a slot) and its nesting depth.
    let mut skip: Option<(String, usize)> = None;
    for t in &tokens {
        if let Some((name, depth)) = skip.as_mut() {
            match &t.kind {
                Kind::Start(tag) if tag.name == *name && !tag.is_void() => *depth += 1,
                Kind::End(end) if end == name => {
                    *depth -= 1;
                    if *depth == 0 {
                        if matches!(name.as_str(), "title" | "main") {
                            out.push_str(t.source(html));
                        }
                        skip = None;
                    }
                }
                _ => {}
            }
            continue;
        }
        match &t.kind {
            Kind::Start(tag) if tag.name == "meta" && tag.attr("http-equiv").is_some_and(|v| v.eq_ignore_ascii_case("content-security-policy")) => {
                found_csp = true;
            }
            Kind::Start(tag) if tag.name == "meta" && tag.attr("name").is_some_and(|v| v.eq_ignore_ascii_case("description")) => {}
            Kind::Start(tag) if tag.name == "title" => {
                if tag.is_void() || std::mem::replace(&mut found_title, true) {
                    return Err(contract("expected a single non-empty <title> element"));
                }
                out.push_str(t.source(html));
                out.push_str(TITLE_SLOT);
                skip = Some((tag.name.clone(), 1));
            }
            Kind::Start(tag) if tag.name == "main" => {
                if tag.is_void() || std::mem::replace(&mut found_main, true) {
                    return Err(contract("expected a single non-empty <main> element"));
                }
                out.push_str(&rewrite(tag).map_or_else(|| t.source(html).to_owned(), |r| r.to_html()));
                out.push_str(MAIN_SLOT);
                skip = Some((tag.name.clone(), 1));
            }
            Kind::Start(tag) if tag.name == "form" && tag.has_class("site-search") => {
                if !tag.is_void() {
                    skip = Some((tag.name.clone(), 1));
                }
            }
            Kind::Start(tag) if tag.name == "form" => {
                return Err(contract("unexpected <form> outside class=\"site-search\""));
            }
            Kind::Start(tag) => match rewrite(tag) {
                Some(r) => out.push_str(&r.to_html()),
                None => out.push_str(t.source(html)),
            },
            _ => out.push_str(t.source(html)),
        }
    }
    if skip.is_some() {
        return Err(contract("an element the shell replaces is never closed"));
    }
    match (found_csp, found_title, found_main) {
        (false, _, _) => Err(contract("no Content-Security-Policy <meta>")),
        (_, false, _) => Err(contract("no <title>")),
        (_, _, false) => Err(contract("no <main>")),
        _ => Ok(out),
    }
}
