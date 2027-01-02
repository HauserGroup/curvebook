//! Static HTML security/CSP audit, heading/description uniqueness, and link/fragment resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::super::sitemap::GeneratedSite;
use super::super::template::{SEARCH_ACTION, STRICT_CSP, STRICT_CSP_NO_FORMS};
use crate::scan_util::{HtmlEvent, HtmlWalkMode, is_regular_file, parse_html_tag_attributes, walk_html_events};
use crate::text_decode::unescape_html_attr;

#[derive(Debug, Default)]
pub(super) struct PageFacts {
    pub(super) ids: BTreeSet<String>,
    pub(super) hrefs: Vec<String>,
    pub(super) asset_srcs: Vec<String>,
    pub(super) meta_descriptions: Vec<String>,
    pub(super) titles: Vec<String>,
    pub(super) has_strict_csp: bool,
    pub(super) has_no_forms_csp: bool,
    pub(super) has_no_referrer: bool,
    pub(super) has_skip_link: bool,
    pub(super) has_main_landmark: bool,
    pub(super) has_h1: bool,
    pub(super) has_search_form: bool,
}

impl PageFacts {
    pub(super) fn local_targets(&self) -> impl Iterator<Item = &str> {
        self.hrefs.iter().filter(|h| !is_external_url(h) && !norm_scheme(h).starts_with("mailto:")).chain(&self.asset_srcs).map(String::as_str)
    }
}

pub(super) fn check_unique_titles_and_descriptions(facts: &BTreeMap<String, PageFacts>) -> Result<(), String> {
    for (label, is_title) in [("`<title>`", true), ("`<meta name=\"description\">`", false)] {
        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        for (rel, f) in facts {
            let vals = if is_title { &f.titles } else { &f.meta_descriptions };
            let Some(val) = (vals.len() == 1).then(|| vals.first().map(|v| v.trim())).flatten().filter(|v| !v.is_empty()) else {
                return Err(format!("{rel}: expected exactly one non-empty {label}, found {}", vals.len()));
            };
            if let Some(prev) = seen.insert(val.to_ascii_lowercase(), rel.as_str()) {
                return Err(format!("{rel}: duplicate {label} already used by `{prev}`: \"{val}\""));
            }
        }
    }
    Ok(())
}

pub(super) fn check_exclusions(site: &GeneratedSite) -> Result<(), String> {
    for rel in site.html_pages.keys() {
        let l = rel.to_ascii_lowercase();
        if l.contains("roadmap")
            || l.contains("status")
            || ["audit/", "planning/", "evidence/", "history/", "contribute/"].iter().any(|p| l.starts_with(p))
            || l.contains("/contribute/")
            || l.ends_with("-parity.html")
        {
            return Err(format!("excluded internal document `{rel}` must never be published in docs-site output"));
        }
    }
    Ok(())
}

pub(super) fn audit_single_html(rel_path: &str, html: &str) -> Result<PageFacts, String> {
    let mut facts = PageFacts::default();
    scan_html_tags(rel_path, html, &mut facts)?;
    for (ok, msg) in [
        (facts.has_strict_csp, "missing strict Content-Security-Policy meta tag"),
        (facts.has_no_referrer, "missing `<meta name=\"referrer\" content=\"no-referrer\">`"),
        (facts.has_skip_link, "missing skip link to `#main`"),
        (facts.has_main_landmark, "missing `<main id=\"main\">` destination"),
        (facts.has_h1, "missing `<h1>` heading"),
    ] {
        if !ok {
            return Err(format!("{rel_path}: {msg}"));
        }
    }
    if facts.has_no_forms_csp && facts.has_search_form {
        return Err(format!("{rel_path}: `form-action 'none'` CSP conflicts with search `<form>`"));
    }
    Ok(facts)
}

pub(super) fn scan_html_tags(rel_path: &str, html: &str, facts: &mut PageFacts) -> Result<(), String> {
    let mut code_depth = 0usize;
    let prefix = format!("{rel_path}: ");
    walk_html_events(html, HtmlWalkMode::Strict, &["title", "textarea"], |ev| {
        match ev {
            HtmlEvent::Text { text, .. } if code_depth == 0 => check_unrendered_markup(rel_path, text)?,
            HtmlEvent::Text { .. } | HtmlEvent::Comment { .. } | HtmlEvent::Cdata { .. } => {}
            HtmlEvent::Tag { trimmed, tag_lower, is_close, self_closing, .. } => {
                if is_close {
                    if matches!(tag_lower, "code" | "pre") {
                        code_depth = code_depth.saturating_sub(1);
                    }
                } else if matches!(tag_lower, "script" | "style" | "base" | "iframe" | "object" | "embed") {
                    return Err(format!("{rel_path}: forbidden HTML element `<{tag_lower}>`"));
                } else if tag_lower == "form" {
                    // The single search form is the only allowed form and the only allowed external `action` (`R12.19`).
                    check_search_form(rel_path, &parse_html_tag_attributes(trimmed), facts)?;
                } else {
                    facts.has_h1 |= tag_lower == "h1";
                    code_depth += usize::from(matches!(tag_lower, "code" | "pre") && !self_closing);
                    process_tag_attrs(rel_path, tag_lower, &parse_html_tag_attributes(trimmed), facts)?;
                }
            }
            HtmlEvent::RawText { tag_lower: "title", body, .. } => facts.titles.push(unescape_html_attr(body.trim())),
            HtmlEvent::RawText { .. } => {}
        }
        Ok(std::ops::ControlFlow::Continue(()))
    })
    .map_err(|e| if e.starts_with(&prefix) { e } else { format!("{prefix}{e}") })
}

fn check_search_form(rel_path: &str, attrs: &[(String, String)], facts: &mut PageFacts) -> Result<(), String> {
    let get = |name: &str| attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim());
    let exact = attrs.len() == 4
        && get("class") == Some("site-search")
        && get("role") == Some("search")
        && get("action") == Some(SEARCH_ACTION)
        && get("method").is_some_and(|m| m.eq_ignore_ascii_case("get"));
    if !exact {
        return Err(format!(
            "{rel_path}: forbidden HTML element `<form>` (only `<form class=\"site-search\" role=\"search\" action=\"{SEARCH_ACTION}\" method=\"get\">` is allowed)"
        ));
    }
    if std::mem::replace(&mut facts.has_search_form, true) {
        return Err(format!("{rel_path}: more than one search `<form>`"));
    }
    Ok(())
}

fn check_meta_tag_attrs(rel_path: &str, equiv: Option<&str>, name: Option<&str>, content: Option<&str>, facts: &mut PageFacts) -> Result<(), String> {
    if let Some(eq) = equiv {
        if eq.eq_ignore_ascii_case("content-security-policy") {
            let val = content.unwrap_or("").trim();
            if val == STRICT_CSP {
                facts.has_strict_csp = true;
            } else if val == STRICT_CSP_NO_FORMS {
                facts.has_strict_csp = true;
                facts.has_no_forms_csp = true;
            } else {
                return Err(format!("{rel_path}: non-strict Content-Security-Policy meta tag"));
            }
        } else if eq.eq_ignore_ascii_case("refresh") {
            return Err(format!("{rel_path}: forbidden `<meta http-equiv=\"refresh\">` redirect"));
        }
    }
    if let Some(mn) = name {
        if mn.eq_ignore_ascii_case("referrer") {
            if !content.unwrap_or("").trim().eq_ignore_ascii_case("no-referrer") || facts.has_no_referrer {
                return Err(format!("{rel_path}: invalid or duplicate `<meta name=\"referrer\">`"));
            }
            facts.has_no_referrer = true;
        } else if mn.eq_ignore_ascii_case("description") {
            facts.meta_descriptions.push(content.unwrap_or("").trim().to_owned());
        }
    }
    Ok(())
}

fn process_tag_attrs(rel_path: &str, tag_lower: &str, attrs: &[(String, String)], facts: &mut PageFacts) -> Result<(), String> {
    let (mut seen, mut meta_equiv, mut meta_name, mut meta_content) = (BTreeSet::new(), None, None, None);
    let (mut skip_cls, mut href_main) = (false, false);
    let mut rels = attrs.iter().filter(|(k, _)| k.eq_ignore_ascii_case("rel")).map(|(_, v)| v.trim());
    let is_canonical = tag_lower == "link" && rels.next().is_some_and(|v| v.eq_ignore_ascii_case("canonical")) && rels.next().is_none();

    for (k, v) in attrs {
        if k.contains(['"', '\'', '<']) {
            return Err(format!("{rel_path}: malformed HTML attribute name `{k}` on `<{tag_lower}>`"));
        }
        let kl = k.to_ascii_lowercase();
        if !seen.insert(kl.clone()) {
            return Err(format!("{rel_path}: duplicate HTML attribute `{kl}=` on `<{tag_lower}>`"));
        }
        if matches!(kl.as_str(), "style" | "ping" | "formaction" | "formmethod" | "formtarget" | "formenctype")
            || (kl.starts_with("on") && kl.len() > 2)
        {
            return Err(format!("{rel_path}: forbidden attribute `{kl}=` on `<{tag_lower}>`"));
        }
        if kl == "id" && !v.is_empty() {
            if !facts.ids.insert(v.clone()) {
                return Err(format!("{rel_path}: duplicate HTML id `#{v}`"));
            }
            facts.has_main_landmark |= tag_lower == "main" && v == "main";
        }
        skip_cls |= tag_lower == "a" && kl == "class" && v.split_whitespace().any(|c| c == "skip-link");
        match kl.as_str() {
            "href" if is_canonical => {
                if !v.starts_with(super::super::seo::SITE_BASE_URL) {
                    return Err(format!("{rel_path}: canonical link `{v}` must point inside `{}`", super::super::seo::SITE_BASE_URL));
                }
            }
            "href" => {
                if is_forbidden_uri_scheme(v) || (tag_lower == "link" && is_external_url(v)) {
                    return Err(format!("{rel_path}: forbidden or external `<{tag_lower} href=\"{v}\">`"));
                }
                href_main |= tag_lower == "a" && v.trim() == "#main";
                facts.hrefs.push(v.clone());
            }
            "src" | "poster" | "action" | "formaction" | "xlink:href" => {
                if is_external_url(v) || is_forbidden_uri_scheme(v) {
                    return Err(format!("{rel_path}: external or forbidden `{kl}` asset (`{v}`)"));
                }
                facts.asset_srcs.push(v.clone());
            }
            "srcset" | "imagesrcset" => {
                if is_forbidden_uri_scheme(v) {
                    return Err(format!("{rel_path}: forbidden `{kl}` asset URI (`{v}`)"));
                }
                for url in v.split(',').filter_map(|c| c.split_whitespace().next()) {
                    if is_external_url(url) || is_forbidden_uri_scheme(url) {
                        return Err(format!("{rel_path}: external or forbidden `{kl}` asset (`{url}`)"));
                    }
                    facts.asset_srcs.push(url.to_owned());
                }
            }
            "http-equiv" if tag_lower == "meta" => meta_equiv = Some(v.trim()),
            "name" if tag_lower == "meta" => meta_name = Some(v.trim()),
            "content" if tag_lower == "meta" => meta_content = Some(v.as_str()),
            _ => {}
        }
    }
    facts.has_skip_link |= skip_cls && href_main;
    if tag_lower == "meta" {
        check_meta_tag_attrs(rel_path, meta_equiv, meta_name, meta_content, facts)?;
    } else if tag_lower == "img" {
        if !attrs.iter().any(|(k, _)| k.eq_ignore_ascii_case("alt")) {
            return Err(format!("{rel_path}: `<img>` must declare an `alt` attribute"));
        }
        if rel_path.starts_with("docs/") {
            let ok_dim = |n: &str| attrs.iter().any(|(k, v)| k.eq_ignore_ascii_case(n) && v.trim().parse::<u32>().is_ok_and(|x| x > 0));
            if !ok_dim("width") || !ok_dim("height") {
                return Err(format!("{rel_path}: root page `<img>` must declare positive integer `width` and `height`"));
            }
        }
    }
    Ok(())
}

pub(super) fn check_unrendered_markup(rel_path: &str, text: &str) -> Result<(), String> {
    if let Some(m) =
        ["\\frac{", "\\dfrac{", "\\tfrac{", "\\text{", "\\sqrt{", "\\chi", "\\Phi", "\\TeX", "\\ge ", "\\le "].into_iter().find(|m| text.contains(m))
    {
        return Err(format!("{rel_path}: unrendered TeX macro `{m}` leaked outside <code>/<pre>"));
    }
    if let Some(m) = ["[!NOTE]", "[!TIP]", "[!IMPORTANT]", "[!WARNING]", "[!CAUTION]"].into_iter().find(|m| text.contains(m)) {
        return Err(format!("{rel_path}: unrendered GitHub callout marker `{m}` leaked outside <code>/<pre>"));
    }
    // `v<major>.<minor>/` manuals are frozen output of an older release's tool and cannot be re-rendered.
    let frozen = rel_path.strip_prefix('v').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    let lower = text.to_ascii_lowercase();
    let leaked = ["&lt;details", "&lt;/details&gt;", "&lt;summary", "&lt;/summary&gt;"].into_iter().find(|m| !frozen && lower.contains(m));
    leaked.map_or(Ok(()), |m| Err(format!("{rel_path}: unrendered HTML tag `{m}` leaked outside <code>/<pre>")))
}

pub(super) fn norm_scheme(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_ascii_control() && !c.is_ascii_whitespace()).map(|c| c.to_ascii_lowercase()).collect()
}

pub(super) fn is_forbidden_uri_scheme(raw: &str) -> bool {
    let n = norm_scheme(raw);
    n.starts_with("javascript:") || n.starts_with("data:") || n.starts_with("vbscript:")
}

pub(super) fn is_external_url(url: &str) -> bool {
    let n = norm_scheme(url);
    n.starts_with("http://") || n.starts_with("https://") || n.starts_with("//")
}

pub(super) fn check_page_map_links_and_fragments(
    root: &Path,
    out_dir: &Path,
    is_release_snapshot: bool,
    facts: &BTreeMap<String, PageFacts>,
) -> Result<(), String> {
    let mut cache = BTreeMap::new();
    for (page_rel, pf) in facts {
        for raw in pf.local_targets() {
            if is_external_url(raw) || is_forbidden_uri_scheme(raw) {
                return Err(format!("{page_rel}: external or forbidden link target `{raw}`"));
            }
            verify_target_with_cache(root, out_dir, is_release_snapshot, facts, page_rel, raw, &mut cache)?;
        }
    }
    Ok(())
}

/// Fail-closed check verifying that every compile-time allowlisted online manual deep-link in
/// [`curvebook_ui_egui::MANUAL_TOPIC_URLS`] resolves to a real published page and `#anchor` id.
pub(super) fn check_allowlisted_manual_topic_urls(facts: &BTreeMap<String, PageFacts>) -> Result<(), String> {
    let base = curvebook_ui_egui::MANUAL_BASE_URL;
    for spec in curvebook_ui_egui::MANUAL_TOPIC_URLS {
        let expected_url = format!("{base}{}#{}", spec.page_rel_html, spec.anchor);
        if spec.url != expected_url {
            return Err(format!("allowlisted manual deep-link `{}` does not match canonical `{expected_url}`", spec.url));
        }
        let Some(page_facts) = facts.get(spec.page_rel_html) else {
            return Err(format!(
                "allowlisted manual deep-link `{}` targets missing published page `{}` (source `{}`)",
                spec.url, spec.page_rel_html, spec.source_doc
            ));
        };
        if !page_facts.ids.contains(spec.anchor) {
            return Err(format!(
                "allowlisted manual deep-link `{}` targets missing anchor `#{}` in `{}` (source `{}`)",
                spec.url, spec.anchor, spec.page_rel_html, spec.source_doc
            ));
        }
    }
    Ok(())
}

pub(super) fn check_cached_html_fragment(
    target_path: &Path,
    cache_key: &str,
    scan_label: &str,
    frag: &str,
    cache: &mut BTreeMap<String, BTreeSet<String>>,
    err_msg: impl FnOnce() -> String,
) -> Result<(), String> {
    if !cache.contains_key(cache_key) {
        let html = std::fs::read_to_string(target_path).map_err(|e| format!("read {}: {e}", target_path.display()))?;
        let mut f = PageFacts::default();
        scan_html_tags(scan_label, &html, &mut f)?;
        cache.insert(cache_key.to_owned(), f.ids);
    }
    if cache.get(cache_key).is_some_and(|ids| !ids.contains(frag)) { Err(err_msg()) } else { Ok(()) }
}

pub(super) fn split_href_fragment(raw_ref: &str) -> (&str, Option<&str>) {
    raw_ref.split_once('#').map_or((raw_ref, None), |(t, f)| (t, Some(f).filter(|s| !s.is_empty())))
}

pub(super) fn verify_same_page_anchor(label: &str, ids: &BTreeSet<String>, frag: Option<&str>) -> Result<(), String> {
    match frag {
        Some(f) if !ids.contains(f) => Err(format!("{label}: broken same-page anchor `#{f}`")),
        _ => Ok(()),
    }
}

pub(super) fn is_generated_wf_img(rel: &str) -> bool {
    rel.strip_prefix("images/workflows/").is_some_and(super::super::sitemap::is_declared_workflow_screenshot)
}

pub(super) fn verify_target_with_cache(
    root: &Path,
    out_dir: &Path,
    is_release_snapshot: bool,
    facts: &BTreeMap<String, PageFacts>,
    from_rel: &str,
    raw_ref: &str,
    cache: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<(), String> {
    let (target_part, frag_part) = split_href_fragment(raw_ref);
    if target_part.is_empty() {
        return verify_same_page_anchor(from_rel, &facts[from_rel].ids, frag_part);
    }
    let resolved = resolve_relative_segments(from_rel, target_part)
        .ok_or_else(|| format!("{from_rel}: root-absolute link `{raw_ref}` is forbidden (use relative paths)"))?;
    if is_release_snapshot && resolved == "../index.html" {
        let Some(idx_path) = out_dir.parent().map(|p| p.join("index.html")) else {
            return Err(format!("{from_rel}: broken manual versions index link `{raw_ref}`"));
        };
        if !is_regular_file(&idx_path) {
            return Err(format!("{from_rel}: broken manual versions index link `{raw_ref}` (missing `{}`)", idx_path.display()));
        }
        if let Some(frag) = frag_part {
            check_cached_html_fragment(&idx_path, "manual/index.html", "manual/index.html", frag, cache, || {
                format!("{from_rel}: broken manual versions index fragment `{raw_ref}` (missing `#{frag}` in `manual/index.html`)")
            })?;
        }
        return Ok(());
    }
    let parent_docs_rel = if resolved == "../.." { Some("index.html") } else { resolved.strip_prefix("../../") };
    if is_release_snapshot && let Some(docs_rel) = parent_docs_rel {
        if docs_rel.is_empty() || docs_rel.starts_with('/') || docs_rel.split('/').any(|s| s == "..") {
            return Err(format!("{from_rel}: relative target `{raw_ref}` escapes `docs/` root (`{resolved}`)"));
        }
        let target_path = root.join("docs").join(docs_rel);
        let is_generated_root = crate::pages_site::GENERATED_SITE_FILES.contains(&docs_rel);
        if !is_generated_wf_img(docs_rel) && !is_generated_root && !is_regular_file(&target_path) {
            return Err(format!("{from_rel}: broken parent-docs asset/page `{raw_ref}` -> `{}`", target_path.display()));
        }
        if let Some(frag) = frag_part
            && docs_rel.ends_with(".html")
        {
            let key = format!("docs/{docs_rel}");
            check_cached_html_fragment(&target_path, &key, &key, frag, cache, || {
                format!("{from_rel}: broken parent-docs fragment `{raw_ref}` (missing `#{frag}` in `{key}`)")
            })?;
        }
        return Ok(());
    }
    if resolved.starts_with("..") {
        return Err(format!("{from_rel}: relative target `{raw_ref}` escapes site root (`{resolved}`)"));
    }
    if let Some(tf) = facts.get(&resolved) {
        return match frag_part {
            Some(frag) if !tf.ids.contains(frag) => Err(format!("{from_rel}: broken fragment `{raw_ref}` (missing `#{frag}` in `{resolved}`)")),
            _ => Ok(()),
        };
    }
    if is_generated_wf_img(&resolved) || is_regular_file(&out_dir.join(&resolved)) {
        Ok(())
    } else {
        Err(format!("{from_rel}: broken internal link `{raw_ref}` (resolved `{resolved}` missing from site output)"))
    }
}

pub(super) fn resolve_relative_segments(from_rel: &str, target: &str) -> Option<String> {
    if target.starts_with(['/', '\\']) {
        return None;
    }
    let mut parts: Vec<String> = Path::new(from_rel)
        .parent()
        .into_iter()
        .flat_map(Path::components)
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => s.to_str().filter(|x| !x.is_empty()).map(str::to_owned),
            _ => None,
        })
        .collect();
    let mut ups = 0usize;
    for seg in target.replace('\\', "/").split('/') {
        match seg {
            "" | "." => {}
            ".." => ups += usize::from(parts.pop().is_none()),
            other => parts.push(other.to_owned()),
        }
    }
    let mut out = vec![String::from(".."); ups];
    out.extend(parts);
    Some(out.join("/"))
}
