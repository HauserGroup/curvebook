//! Search-engine and social metadata for the GitHub Pages site (`R12.8`, `R12.10`):
//! `sitemap.xml`, `llms.txt`, `llms-full.txt`, `agents.md`, `skill.md`,
//! `.well-known/mcp/server-card.json`, canonical links, Open Graph tags, and custom-domain helpers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use curvebook_platform::write_atomic;

use super::atom::{ATOM_FEED_REL_PATH, build_atom_feed};
use super::llms::{MCP_SERVER_CARD_REL_PATH, build_agents_md, build_llms_full_txt, build_llms_txt, build_mcp_server_card_json, build_skill_md};
use crate::scan_util::{is_real_dir, is_regular_file, parse_html_tag_attributes, walk_html_open_tags, walk_rel_files};

pub use crate::pages_site::{CUSTOM_DOMAIN, LANDING_PAGES, SITE_BASE_URL};

pub const NOT_FOUND_REL_PATH: &str = "docs/404.html";
const SHARED_FOOTER_START: &str = "<!-- shared-footer:start -->";
const SHARED_FOOTER_END: &str = "<!-- shared-footer:end -->";
const SHARED_ORG_META_START: &str = "<!-- shared-org-meta:start -->";
const SHARED_ORG_META_END: &str = "<!-- shared-org-meta:end -->";
const ORG_META_PAGES: &[&str] = &["index.html", "faq.html", "linux.html", "releases.html"];

#[must_use]
pub fn published_url(docs_rel: &str) -> String {
    if docs_rel == "index.html" { SITE_BASE_URL.to_owned() } else { format!("{SITE_BASE_URL}{docs_rel}") }
}

#[must_use]
pub fn manual_canonical_url(rel_path: &str) -> String {
    format!("{SITE_BASE_URL}manual/latest/{}", rel_path.trim_start_matches('/'))
}

#[must_use]
pub fn canonical_link_tag(docs_rel: &str) -> String {
    format!("<link rel=\"canonical\" href=\"{}\">", published_url(docs_rel))
}

pub fn validate_site_config(site_base_url: &str, custom_domain: Option<&str>) -> Result<(), String> {
    let has_bad = |s: &str| s.chars().any(|c| c.is_whitespace() || c.is_ascii_control() || matches!(c, '"' | '\'' | '<' | '>' | '&'));
    if !site_base_url.starts_with("https://") || !site_base_url.ends_with('/') || has_bad(site_base_url) {
        return Err(format!("SITE_BASE_URL `{site_base_url}` must start with `https://`, end with `/`, and contain no metacharacters"));
    }
    if let Some(domain) = custom_domain {
        let trimmed = domain.trim();
        if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains("://") || has_bad(trimmed) {
            return Err(format!("CUSTOM_DOMAIN `{domain}` must be a bare hostname without scheme, path, or HTML metacharacters"));
        }
        let expected_base = format!("https://{trimmed}/");
        if site_base_url != expected_base {
            return Err(format!("CUSTOM_DOMAIN `{trimmed}` requires SITE_BASE_URL `{expected_base}`, found `{site_base_url}`"));
        }
    }
    Ok(())
}

pub fn build_sitemap_for_manual_pages(root: &Path, snapshot_sub: &str, manual_rel_pages: &[String]) -> Result<String, String> {
    let docs_dir = root.join("docs");
    let mut rel_paths = Vec::new();
    for &page in LANDING_PAGES {
        if !is_regular_file(&docs_dir.join(page)) {
            return Err(format!("docs/{page} is listed in LANDING_PAGES but missing"));
        }
        rel_paths.push(page.to_owned());
    }
    let mut snap_pages: Vec<String> = manual_rel_pages.iter().filter(|p| p.ends_with(".html")).cloned().collect();
    snap_pages.sort();
    snap_pages.dedup();
    rel_paths.extend(snap_pages.into_iter().map(|p| format!("manual/{snapshot_sub}/{p}")));

    let (git_dates, head_date, manual_fallback) = git_lastmod_index(root);
    let guide_sources: BTreeMap<&str, &str> = super::sitemap::MANUAL_GUIDES.iter().map(|g| (g.rel_path, g.repo_path)).collect();
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for rel in &rel_paths {
        if !rel.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'/' | b'-' | b'_')) {
            return Err(format!("docs/{rel}: page path must be plain ASCII (letters, digits, `.`, `/`, `-`, `_`) to appear in the sitemap"));
        }
        let lastmod = if let Some(manual_rel) = rel.strip_prefix(&format!("manual/{snapshot_sub}/")) {
            guide_sources.get(manual_rel).and_then(|src| git_dates.get(*src)).or(manual_fallback.as_ref()).or(head_date.as_ref())
        } else {
            git_dates.get(&format!("docs/{rel}")).or(head_date.as_ref())
        };
        let url = published_url(rel);
        match lastmod {
            Some(date) => out.push_str(&format!("  <url><loc>{url}</loc><lastmod>{date}</lastmod></url>\n")),
            None => out.push_str(&format!("  <url><loc>{url}</loc></url>\n")),
        }
    }
    out.push_str("</urlset>\n");
    Ok(out)
}

fn is_iso_date(s: &str) -> bool {
    let Ok([y0, y1, y2, y3, b'-', m0, m1, b'-', d0, d1]) = <[u8; 10]>::try_from(s.as_bytes()) else { return false };
    [y0, y1, y2, y3, m0, m1, d0, d1].iter().all(u8::is_ascii_digit)
}

fn parse_git_lastmod_log(raw: &str) -> (BTreeMap<String, String>, Option<String>) {
    let (mut dates, mut head_date, mut cur_date) = (BTreeMap::new(), None, None);
    for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(date) = line.strip_prefix("@@") {
            cur_date = is_iso_date(date).then(|| date.to_owned());
            if head_date.is_none() {
                head_date.clone_from(&cur_date);
            }
        } else if let Some(ref date) = cur_date {
            dates.entry(line.to_owned()).or_insert_with(|| date.clone());
        }
    }
    (dates, head_date)
}

fn git_lastmod_index(root: &Path) -> (BTreeMap<String, String>, Option<String>, Option<String>) {
    let out = crate::dev_tool_command("git")
        .current_dir(root)
        .args(["log", "--format=@@%cs", "--name-only", "--", "docs/", "xtask/src/docs_site/"])
        .wall_timeout(Duration::from_secs(30))
        .idle_timeout(Duration::from_secs(10))
        .run()
        .ok()
        .filter(|o| o.success);
    let Some(out) = out else {
        return (BTreeMap::new(), None, None);
    };
    let (dates, head_date) = parse_git_lastmod_log(&String::from_utf8_lossy(&out.stdout));
    let manual_fallback =
        dates.iter().filter(|(k, _)| k.starts_with("docs/reference/") || k.starts_with("xtask/src/docs_site/")).map(|(_, v)| v).max().cloned();
    (dates, head_date, manual_fallback)
}

pub fn build_sitemap_with_manual(root: &Path, manual_dir: Option<&Path>) -> Result<String, String> {
    let resolved = manual_dir.map(Path::to_path_buf).or_else(|| {
        let def = crate::pages_site::default_manual_dir(root);
        if is_real_dir(&def) {
            Some(def)
        } else {
            let leg = root.join("docs/manual");
            is_real_dir(&leg).then_some(leg)
        }
    });
    if let Some(manual_root) = resolved {
        let (latest, latest_m) = (manual_root.join("latest"), manual_root.join("latest/manifest.json"));
        for (p, label) in [(&latest, "`latest/` directory"), (&latest_m, "`manifest.json`")] {
            if std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!("{}: symlinked {label} is forbidden in sitemap", p.display()));
            }
        }
        let snapshot_sub = if is_real_dir(&latest) && is_regular_file(&latest_m) {
            Some(String::from("latest"))
        } else if is_real_dir(&manual_root) {
            super::verify::collect_snapshot_dirs(&manual_root, Some(" in sitemap"))?.pop().map(|(_, n)| n)
        } else {
            None
        };
        if let Some(snapshot) = snapshot_sub {
            let (snap_root, mut snap_pages) = (manual_root.join(&snapshot), Vec::new());
            walk_rel_files(&snap_root, &snap_root, &|_| false, &|p| p.extension().is_some_and(|e| e == "html"), &mut snap_pages)?;
            return build_sitemap_for_manual_pages(root, &snapshot, &snap_pages);
        }
        if manual_dir.is_some() {
            return Err(format!("manual directory `{}` has no `latest/` or `v<major>.<minor>/` snapshot for sitemap", manual_root.display()));
        }
    }
    build_sitemap_for_manual_pages(root, "latest", &[])
}

pub fn write_sitemap_into(root: &Path, manual_dir: Option<&Path>, out_dir: &Path) -> Result<String, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    let xml = build_sitemap_with_manual(root, manual_dir)?;
    let path = out_dir.join("sitemap.xml");
    write_atomic(&path, xml.as_bytes()).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(xml)
}

pub fn write_not_found_page(root: &Path) -> Result<(), String> {
    let html = super::template::render_not_found_page(crate::pages_site::site_base_path());
    write_atomic(&root.join(NOT_FOUND_REL_PATH), html.as_bytes()).map_err(|e| format!("write {NOT_FOUND_REL_PATH}: {e}"))
}

fn replace_shared_marker_block(page: &str, html: &str, start_m: &str, end_m: &str, kind: &str, replacement: &str) -> Result<String, String> {
    let start = html.find(start_m).ok_or_else(|| format!("docs/{page}: missing `{start_m}` marker in {kind}"))?;
    let end_rel = html.get(start..).and_then(|s| s.find(end_m)).ok_or_else(|| format!("docs/{page}: missing `{end_m}` marker in {kind}"))?;
    let end = start + end_rel + end_m.len();
    if html.get(end..).is_some_and(|rest| rest.contains(start_m) || rest.contains(end_m)) {
        return Err(format!("docs/{page}: duplicate {kind} markers"));
    }
    let mut out = String::with_capacity(html.len() + 64);
    out.push_str(html.get(..start).unwrap_or(""));
    out.push_str(replacement);
    out.push_str(html.get(end..).unwrap_or(""));
    Ok(out)
}

fn replace_shared_footer_block(page: &str, html: &str) -> Result<String, String> {
    replace_shared_marker_block(page, html, SHARED_FOOTER_START, SHARED_FOOTER_END, "footer", &super::template::render_shared_footer_block())
}

fn replace_shared_org_meta_block(page: &str, html: &str) -> Result<String, String> {
    replace_shared_marker_block(
        page,
        html,
        SHARED_ORG_META_START,
        SHARED_ORG_META_END,
        "shared-org-meta",
        &super::template::render_shared_org_meta_block(),
    )
}

pub fn sync_landing_page_footers(root: &Path) -> Result<usize, String> {
    let mut updated = 0usize;
    for &page in LANDING_PAGES {
        let path = root.join("docs").join(page);
        let actual = std::fs::read_to_string(&path).map_err(|e| format!("read docs/{page}: {e}"))?;
        let synced = replace_shared_footer_block(page, &actual)?;
        if synced != actual {
            write_atomic(&path, synced.as_bytes()).map_err(|e| format!("write docs/{page}: {e}"))?;
            updated += 1;
        }
    }
    Ok(updated)
}

pub fn sync_landing_page_org_meta(root: &Path) -> Result<usize, String> {
    let mut updated = 0usize;
    for &page in LANDING_PAGES {
        let path = root.join("docs").join(page);
        let actual = std::fs::read_to_string(&path).map_err(|e| format!("read docs/{page}: {e}"))?;
        if !ORG_META_PAGES.contains(&page) && !actual.contains(SHARED_ORG_META_START) {
            continue;
        }
        let synced = replace_shared_org_meta_block(page, &actual)?;
        if synced != actual {
            write_atomic(&path, synced.as_bytes()).map_err(|e| format!("write docs/{page}: {e}"))?;
            updated += 1;
        }
    }
    Ok(updated)
}

#[cfg(test)]
pub fn check_search_metadata_with_manual(root: &Path, manual_dir: Option<&Path>) -> Result<(), String> {
    check_search_metadata_with_built(root, manual_dir, None)
}

pub(crate) fn check_search_metadata_with_built(
    root: &Path,
    manual_dir: Option<&Path>,
    prebuilt: Option<&super::BuiltManualFiles>,
) -> Result<(), String> {
    validate_site_config(SITE_BASE_URL, CUSTOM_DOMAIN)?;
    let generated_root =
        manual_dir.map(Path::to_path_buf).unwrap_or_else(|| crate::pages_site::default_manual_dir(root)).join(crate::pages_site::MANUAL_ROOT_SUBDIR);
    let owned;
    let files = match prebuilt {
        Some(p) => p,
        None => {
            owned = super::BuiltManualFiles {
                sitemap: build_sitemap_with_manual(root, manual_dir)?,
                releases_xml: build_atom_feed(root)?,
                llms_txt: build_llms_txt(root)?,
                llms_full: build_llms_full_txt(root)?,
                agents_md: build_agents_md(root)?,
                skill_md: build_skill_md(root)?,
                mcp_server_card: build_mcp_server_card_json(root, None)?,
            };
            &owned
        }
    };
    for (name, expected, reason) in [
        ("sitemap.xml", files.sitemap.as_str(), "is out of date with the published pages"),
        (ATOM_FEED_REL_PATH, files.releases_xml.as_str(), "is out of date with docs/releases.html"),
        ("llms.txt", files.llms_txt.as_str(), "is out of date"),
        ("llms-full.txt", files.llms_full.as_str(), "is out of date"),
        ("agents.md", files.agents_md.as_str(), "is out of date"),
        ("skill.md", files.skill_md.as_str(), "is out of date"),
        (MCP_SERVER_CARD_REL_PATH, files.mcp_server_card.as_str(), "is out of date"),
    ] {
        let path = generated_root.join(name);
        let actual = std::fs::read_to_string(&path)
            .map_err(|e| format!("read {}: {e} (run `cargo run -p xtask --features docs-site -- docs-site --build-manual`)", path.display()))?;
        if actual != expected {
            return Err(format!("{} {reason}; rebuild with `docs-site --build-manual`", path.display()));
        }
    }
    let expected_404 = super::template::render_not_found_page(crate::pages_site::site_base_path());
    let committed_404 = std::fs::read_to_string(root.join(NOT_FOUND_REL_PATH))
        .map_err(|e| format!("read {NOT_FOUND_REL_PATH}: {e} (run `cargo xtask docs-site --sitemap`)"))?;
    if committed_404 != expected_404 {
        return Err(format!("{NOT_FOUND_REL_PATH} is out of date; run `cargo xtask docs-site --sitemap`"));
    }
    for &page in LANDING_PAGES {
        let html = std::fs::read_to_string(root.join("docs").join(page)).map_err(|e| format!("read docs/{page}: {e}"))?;
        if replace_shared_footer_block(page, &html)? != html {
            return Err(format!(
                "docs/{page}: shared footer is out of date with `template.rs`; run `cargo run -p xtask --features docs-site -- docs-site --sitemap`"
            ));
        }
        if (ORG_META_PAGES.contains(&page) || html.contains(SHARED_ORG_META_START)) && replace_shared_org_meta_block(page, &html)? != html {
            return Err(format!(
                "docs/{page}: shared org-meta block is out of date with `template.rs`; run `cargo run -p xtask --features docs-site -- docs-site --sitemap`"
            ));
        }
        let expected_url = published_url(page);
        let (canonical_hrefs, metas) = extract_seo_tags(page, &html)?;
        if !matches!(canonical_hrefs.as_slice(), [href] if href == &expected_url) {
            return Err(format!("docs/{page}: expected exactly one canonical link `{}`", canonical_link_tag(page)));
        }
        check_landing_page_social_meta(root, page, &expected_url, &metas)?;
    }
    Ok(())
}

fn extract_seo_tags(page: &str, html: &str) -> Result<(Vec<String>, BTreeMap<String, String>), String> {
    let (mut canonicals, mut metas, mut seen_social) = (Vec::new(), BTreeMap::new(), BTreeSet::new());
    walk_html_open_tags(html, |tag_lower, trimmed| {
        if tag_lower == "link" {
            let (mut rel, mut href) = (None, None);
            for (k, v) in parse_html_tag_attributes(trimmed) {
                if k.eq_ignore_ascii_case("rel") {
                    if rel.replace(v).is_some() {
                        return Err(format!("docs/{page}: duplicate `rel` attribute on `<link>`"));
                    }
                } else if k.eq_ignore_ascii_case("href") && href.replace(v).is_some() {
                    return Err(format!("docs/{page}: duplicate `href` attribute on `<link>`"));
                }
            }
            if rel.as_deref().is_some_and(|r| r.split_whitespace().any(|t| t.eq_ignore_ascii_case("canonical"))) {
                canonicals.push(href.unwrap_or_default());
            }
        } else if tag_lower == "meta" {
            let (mut key, mut content) = (None, None);
            for (k, v) in parse_html_tag_attributes(trimmed) {
                if (k.eq_ignore_ascii_case("property") || k.eq_ignore_ascii_case("name")) && key.is_none() {
                    key = Some(v.to_ascii_lowercase());
                } else if k.eq_ignore_ascii_case("content") && content.replace(v).is_some() {
                    return Err(format!("docs/{page}: duplicate `content` attribute on `<meta>`"));
                }
            }
            if let (Some(k), Some(c)) = (key, content) {
                if (k.starts_with("og:") || k.starts_with("twitter:")) && !seen_social.insert(k.clone()) {
                    return Err(format!("docs/{page}: duplicate `<meta>` tag for `{k}`"));
                }
                metas.entry(k).or_insert(c);
            }
        }
        Ok(())
    })
    .map_err(|e| format!("docs/{page}: {e}"))?;
    Ok((canonicals, metas))
}

fn check_landing_page_social_meta(root: &Path, page: &str, expected_url: &str, metas: &BTreeMap<String, String>) -> Result<(), String> {
    let meta_s = |k: &str| metas.get(k).map(String::as_str).unwrap_or("");
    for req in ["og:type", "og:title", "og:description", "og:url", "og:image", "og:image:alt", "og:image:width", "og:image:height", "twitter:card"] {
        if meta_s(req).trim().is_empty() {
            return Err(format!("docs/{page}: missing or empty `<meta>` tag for `{req}`"));
        }
    }
    for dim in ["og:image:width", "og:image:height"] {
        if !meta_s(dim).trim().parse::<u32>().is_ok_and(|n| n > 0) {
            return Err(format!("docs/{page}: `{dim}` must be a positive integer, found `{}`", meta_s(dim)));
        }
    }
    if meta_s("og:url") != expected_url {
        return Err(format!("docs/{page}: `og:url` is `{}`, expected `{expected_url}`", meta_s("og:url")));
    }
    let og_image = meta_s("og:image");
    let rel_img =
        og_image.strip_prefix(SITE_BASE_URL).ok_or_else(|| format!("docs/{page}: `og:image` `{og_image}` must start with `{SITE_BASE_URL}`"))?;
    let img_path = root.join("docs").join(rel_img);
    if !rel_img.starts_with("images/") || rel_img.split('/').any(|s| s.is_empty() || s == "..") || !is_regular_file(&img_path) {
        return Err(format!("docs/{page}: `og:image` `{og_image}` must point to an existing file under `docs/images/`"));
    }
    if !rel_img.to_ascii_lowercase().ends_with(".png") {
        return Err(format!("docs/{page}: `og:image` `docs/{rel_img}` must be a PNG so its declared dimensions can be checked"));
    }
    let bytes = std::fs::read(&img_path).map_err(|e| format!("docs/{page}: read `docs/{rel_img}`: {e}"))?;
    let (width, height) = crate::ico::png_dimensions(&bytes).map_err(|e| format!("docs/{page}: `og:image` `docs/{rel_img}`: {e}"))?;
    for (dim, actual) in [("og:image:width", width), ("og:image:height", height)] {
        let declared = meta_s(dim).trim();
        if declared != actual.to_string() {
            return Err(format!("docs/{page}: `{dim}` is `{declared}` but `docs/{rel_img}` is {width}x{height}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::atom::write_atom_feed_into;
    use super::super::llms::write_llms_files_into;
    use super::*;
    use crate::scan_util::test_support::TestDir;

    fn valid_landing(page: &str) -> String {
        let org_meta = if ORG_META_PAGES.contains(&page) { super::super::template::render_shared_org_meta_block() } else { String::new() };
        let release_body = if page == "releases.html" {
            "<section id=\"v0-4-0\"><p class=\"eyebrow\">Current · 2026-12-27</p><h2>CurveBook v0.4.0</h2><p>Release lead.</p></section>"
        } else {
            ""
        };
        format!(
            "<html><head>{}<meta property=\"og:type\" content=\"website\"><meta property=\"og:title\" content=\"CurveBook\"><meta property=\"og:description\" content=\"CurveBook.\"><meta property=\"og:url\" content=\"{}\"><meta property=\"og:image\" content=\"{SITE_BASE_URL}images/a.png\"><meta property=\"og:image:alt\" content=\"Preview.\"><meta property=\"og:image:width\" content=\"1440\"><meta property=\"og:image:height\" content=\"900\"><meta name=\"twitter:card\" content=\"summary_large_image\"></head><body>{org_meta}{release_body}<footer>{}</footer></body></html>",
            canonical_link_tag(page),
            published_url(page),
            super::super::template::render_shared_footer_block(),
        )
    }

    /// A PNG signature plus a leading IHDR chunk is all the dimension check reads.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&width.to_be_bytes());
        png.extend_from_slice(&height.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png
    }

    #[test]
    fn site_config_sitemap_snapshots_and_social_meta_guards() {
        assert!(validate_site_config(SITE_BASE_URL, CUSTOM_DOMAIN).is_ok());
        for (u, d) in [("http://curvebook.org/", None), ("https://a.org/", Some("b.org")), ("https://a.org/\"x/", None)] {
            assert!(validate_site_config(u, d).is_err());
        }
        let root = TestDir::new("docs-seo");
        std::fs::create_dir_all(root.join("docs/images")).unwrap();
        std::fs::write(root.join("docs/images/a.png"), png_header(1440, 900)).unwrap();
        for page in LANDING_PAGES {
            root.write(&format!("docs/{page}"), &valid_landing(page));
        }
        for (rel, body) in [
            ("target/docs-manual/v0.1/manifest.json", "{}"),
            ("target/docs-manual/v0.1/index.html", "old"),
            ("target/docs-manual/v0.2/manifest.json", "{}"),
            ("target/docs-manual/v0.2/index.html", "new"),
        ] {
            root.write(rel, body);
        }
        assert!(build_sitemap_with_manual(root.path(), None).unwrap().contains("/manual/v0.2/index.html"));
        root.write("target/docs-manual/latest/manifest.json", "{}");
        root.write("target/docs-manual/latest/index.html", "latest");
        assert!(build_sitemap_with_manual(root.path(), None).unwrap().contains("/manual/latest/index.html"));

        let out_dir = root.join("target/docs-manual/_root");
        write_sitemap_into(root.path(), None, &out_dir).unwrap();
        write_atom_feed_into(root.path(), &out_dir).unwrap();
        write_not_found_page(root.path()).unwrap();
        write_llms_files_into(root.path(), &out_dir, None).unwrap();
        assert!(check_search_metadata_with_manual(root.path(), None).is_ok());

        // Drift in releases.xml must fail check_search_metadata_with_manual.
        root.write("target/docs-manual/_root/releases.xml", "<feed/>\n");
        assert!(check_search_metadata_with_manual(root.path(), None).unwrap_err().contains("releases.xml"));
        write_atom_feed_into(root.path(), &out_dir).unwrap();

        // Drift in shared-org-meta must fail and sync_landing_page_org_meta must repair it.
        let faq_orig = valid_landing("faq.html");
        root.write("docs/faq.html", &faq_orig.replace("Jakob Madsen", "Stale Author"));
        assert!(check_search_metadata_with_manual(root.path(), None).unwrap_err().contains("shared org-meta"));
        assert_eq!(sync_landing_page_org_meta(root.path()).unwrap(), 1);
        assert!(check_search_metadata_with_manual(root.path(), None).is_ok());

        let base = valid_landing("privacy.html");
        for bad in [
            base.replace(&canonical_link_tag("privacy.html"), &format!("<!-- {} -->", canonical_link_tag("privacy.html"))),
            base.replace("<meta property=\"og:url\"", "<meta/property=\"og:url\"/content=\"https://evil.example/\"><meta property=\"og:url\""),
            base.replace("a.png", "missing.png"),
            base.replace("content=\"1440\"", "content=\"0\""),
            base.replace("content=\"1440\"", "content=\"1200\""),
            base.replace("content=\"900\"", "content=\"630\""),
            base.replace("<head>", "<head><!--><link rel=\"canonical\" href=\"https://evil.example/\"><!-- -->"),
            base.replace("<head>", "<head><title><!--</title><meta property=\"og:url\" content=\"https://evil.example/\"><!-- -->"),
            base.replace(super::super::template::FOOTER_TEXT, "stale footer"),
            base.replace(SHARED_FOOTER_START, ""),
        ] {
            root.write("docs/privacy.html", &bad);
            assert!(check_search_metadata_with_manual(root.path(), None).is_err());
        }
        root.write("docs/privacy.html", &base.replace(super::super::template::FOOTER_TEXT, "stale footer"));
        assert_eq!(sync_landing_page_footers(root.path()).unwrap(), 1);
        assert!(check_search_metadata_with_manual(root.path(), None).is_ok());

        let (dates, head) =
            parse_git_lastmod_log("@@2026-12-08\ndocs/index.html\n\n@@2026-12-01\ndocs/index.html\ndocs/faq.html\n@@not-a-date\ndocs/bad.html\n");
        assert_eq!(head.as_deref(), Some("2026-12-08"));
        assert_eq!(dates.get("docs/index.html").map(String::as_str), Some("2026-12-08"));
        assert_eq!(dates.get("docs/faq.html").map(String::as_str), Some("2026-12-01"));
        assert!(!dates.contains_key("docs/bad.html"));
        assert!(is_iso_date("2026-12-08") && !is_iso_date("2026-12-8") && !is_iso_date("2026/12/08"));
    }
}
