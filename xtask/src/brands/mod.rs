//! `cargo xtask brands`: keep competitor vendor/product trademarks and retired suite branding out
//! of user-facing strings, package descriptions, workflows, and packaging metadata (`AGENTS.md`).

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;

use crate::rust_lex::ExtractedLiteral;
pub use crate::scan_util::DistScanStats;
use crate::scan_util::{
    MAX_DIST_SCAN_BYTES, TomlEntry, decode_text_or_skip, is_zip_container, lower_ext, norm_rel, parse_toml_entries, path_contains_dir,
    run_repo_and_dist_gate, words_has,
};

mod binary;
mod dist;
mod markup_pdf;
mod rust_mcp;
#[cfg(test)]
mod tests;

use binary::try_scan_doc_binary_metadata;
pub(crate) use binary::{
    check_gif_metadata_checked, check_icon_container_metadata_checked, check_png_metadata_checked, check_raster_metadata_checked,
    detect_binary_asset_magic, scan_binary_or_svg_asset_metadata_checked, scan_binary_runtime_bytes,
};
use dist::scan_brand_bytes_checked;
#[cfg(feature = "docs-site")]
pub use dist::{check_docs_site_dir, check_manual_build_dir};
pub(crate) use dist::{scan_compliance_text, scan_dist_file_head, scan_dist_label, scan_dist_leaf_bytes, scan_dist_zip_comments};
pub use dist::{scan_dist_artefacts, scan_dist_artefacts_with_stats};
#[cfg(test)]
use markup_pdf::decode_pdf_string;
use markup_pdf::scan_markup_metadata_checked;
pub use markup_pdf::{
    check_html_metadata, check_html_metadata_checked, check_manifest_metadata, check_pdf_metadata, check_pdf_metadata_checked, check_svg_metadata,
    check_svg_metadata_checked,
};
use rust_mcp::scan_rust;
#[cfg(test)]
use rust_mcp::{McpScanCtx, scan_mcp_json_value};
pub use rust_mcp::{check_mcp_rpc_response, check_window_title};

pub(crate) const BRANDS: &str = "graphpad dotmatics prism instat statmate jmp spss minitab originlab originpro sigmaplot systat statistica xlstat";
pub(crate) const PRE_RENAME_ASSET_BRANDS: &str = "lumencraft";
pub(crate) const ADAPTED_UPSTREAM_REPO_URL: &str = "https://github.com/storytold/vectorcraft";
pub(crate) const ADAPTED_UPSTREAM_BRAND: &str = "vectorcraft";

#[derive(Clone, Copy)]
struct WordList {
    plain: &'static str,
    hyphenated: &'static str,
    first_mask: u32,
    min_len: usize,
    max_len: usize,
}

impl WordList {
    const fn new(plain: &'static str, hyphenated: &'static str) -> Self {
        let (mut rest, mut mask, mut min_l, mut max_l) = (plain.as_bytes(), 0u32, usize::MAX, 0usize);
        while let Some((&b, tail)) = rest.split_first() {
            if b == b' ' {
                rest = tail;
                continue;
            }
            let first = b;
            let mut len = 1usize;
            rest = tail;
            while let Some((&c, next)) = rest.split_first() {
                if c == b' ' {
                    break;
                }
                len += 1;
                rest = next;
            }
            mask |= 1u32 << (first - b'a');
            if len < min_l {
                min_l = len;
            }
            if len > max_l {
                max_l = len;
            }
        }
        Self { plain, hyphenated, first_mask: mask, min_len: min_l, max_len: max_l }
    }
    #[inline]
    fn may_start_with(&self, b: u8) -> bool {
        let lc = b.to_ascii_lowercase();
        lc.is_ascii_lowercase() && (self.first_mask & (1u32 << (lc - b'a'))) != 0
    }
    #[inline]
    fn find_plain(&self, bytes: &[u8]) -> Option<&'static str> {
        let n = bytes.len();
        bytes
            .first()
            .is_some_and(|&b0| n >= self.min_len && n <= self.max_len && self.may_start_with(b0))
            .then(|| self.plain.split_ascii_whitespace().find(|w| w.len() == n && w.as_bytes().eq_ignore_ascii_case(bytes)))
            .flatten()
    }
}

const SUITE_PLAIN: &str = "artcraft getartcraft storytold storyteller";
const SUITE_HYPHENATED: &str = "craft-fonts craft_fonts craft_fonts_dir craft-common-actions craft-contrib craft-house-rules craft-ui craft_ui craft-keymap craft-update craft-window";
const BRAND_WORDS: WordList = WordList::new(BRANDS, "");
const BRAND_WORDS_STRICT_DISC: WordList = WordList::new(BRANDS.split_at("graphpad dotmatics ".len()).1, "");
const SUITE_WORDS: WordList = WordList::new(SUITE_PLAIN, SUITE_HYPHENATED);
const SUITE_WORDS_STRICT: WordList = WordList::new(SUITE_PLAIN.split_at("artcraft ".len()).1, SUITE_HYPHENATED);
const PRE_RENAME_WORDS: WordList = WordList::new(PRE_RENAME_ASSET_BRANDS, "");
const ADAPTED_WORDS: WordList = WordList::new(ADAPTED_UPSTREAM_BRAND, "");

#[derive(Default)]
struct TokenScratch {
    parts: Vec<(usize, usize)>,
    subs: Vec<(usize, usize)>,
    seen: BTreeSet<(usize, &'static str)>,
}

const OPTICAL_PRISM_MODIFIERS: &str = "optical refractive triangular glass crystal dispersive dispersion dichroic achromatic";
const ATTRIBUTED_HEADING: &str = "## Attributed Source Code";
const ALLOW_MARKER: &str = "brand-ok";
const SELF_SCANNER_PATHS: &str = "xtask/src/brands/mod.rs xtask/src/brands/binary.rs xtask/src/brands/markup_pdf.rs xtask/src/brands/rust_mcp.rs xtask/src/brands/dist.rs xtask/src/brands/tests.rs xtask/src/cleanroom.rs xtask/src/assets.rs xtask/src/bundle.rs xtask/src/layers/mod.rs xtask/src/layers/deps.rs";
const ROADMAP_R24_ANCHOR: &str = "r24-clean-room-prism--pzfx-project-import-with-authoritative-cell-budget";
const PLAN_PRISM_SCOPE: &str = "plan/prism";
const INTEROP_CORPUS_ALLOWLIST_FILE: &str = "tools/interop-corpus/src/lib.rs";
const INTEROP_CORPUS_DEFAULT_DIR: &str = "corpus/third-party-prism";
const PZFX_EXPORT_ALLOWLIST_FILE: &str = "crates/format-pzfx/src/export.rs";
const PZFX_VENDOR_ROOT_ELEMENT: &str = "GraphPadPrismFile";
const HOMEPAGE_HTML_PATH: &str = "docs/index.html";
const HOMEPAGE_ALLOWED_PHRASES: &[(&str, usize)] = &[
    ("Coming from GraphPad Prism", 1),
    ("an independent, open-source alternative to GraphPad Prism", 1),
    ("not affiliated with GraphPad Prism, GraphPad Software, or Dotmatics", 1),
];
const COMPARISON_HTML_PATH: &str = "docs/compare.html";
const COMPARISON_DISCLAIMER_PHRASE: &str = "not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics";
const COMPARISON_ALLOWED_TEXT_PHRASES: &[(&str, usize)] = &[
    (COMPARISON_DISCLAIMER_PHRASE, 2),
    ("CurveBook vs. GraphPad Prism", 2),
    ("free, open-source alternative to GraphPad Prism", 2),
    ("Switching from GraphPad Prism", 2),
    ("GraphPad Prism", 6),
];
const COMPARISON_ALLOWED_META_PHRASES: &[(&str, usize)] =
    &[("CurveBook vs. GraphPad Prism", 1), ("free, open-source, offline alternative to GraphPad Prism", 2)];
const PRISM_EXPORT_ALLOWLIST_FILE: &str = "crates/format-archive/src/export/mod.rs";
const PRISM_MIN_VERSION_KEY: &str = "minPrismVersion";
const BINARY_ASSET_EXT: &str =
    "png jpg jpeg gif webp bmp tif tiff ico icns avif svgz pdf eps icc icm cur ani ase aco ttf otf ttc woff woff2 eot pfb mp4 wav mp3";
const MAX_SVG_DATA_URI_DEPTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BrandHit {
    pub path: String,
    pub line: usize,
    pub brand: &'static str,
}

impl std::fmt::Display for BrandHit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: `{}`", self.path, self.line, self.brand)
    }
}

pub fn run(root: &Path) -> Result<(), String> {
    run_repo_and_dist_gate(
        root,
        scan_repo_checked,
        scan_dist_artefacts_with_stats,
        "brands: 0 unapproved brand or suite mentions",
        "unapproved brand/suite mention(s)",
    )
}

pub fn scan_repo_checked(root: &Path, files: &[String]) -> Result<Vec<BrandHit>, String> {
    let (mut hits, mut errs) = (Vec::new(), Vec::new());
    for path in files.iter().filter(|p| !skip_path(p)) {
        scan_tracked_path_name(path, &mut hits);
        let Ok(bytes) = curvebook_platform::fs::read_regular_file_bytes(&root.join(path), MAX_DIST_SCAN_BYTES)
            .map_err(|e| errs.push(format!("cannot scan {path}: {e}")))
        else {
            continue;
        };
        let ext = lower_ext(path);
        let handled = try_scan_doc_binary_metadata(path, &ext, &bytes, false, &mut hits).unwrap_or_else(|e| (errs.push(e), true).1);
        if is_zip_container(path, &bytes, &[]) {
            if let Err(e) = scan_brand_bytes_checked(path, &bytes, true, &mut hits) {
                errs.push(e);
            }
        } else if !handled {
            match decode_text_or_skip(path, &bytes, is_binary_asset_ext(path)) {
                Ok(Some(text)) => {
                    if let Err(e) = scan_file_checked(path, &text, &mut hits) {
                        errs.push(e);
                    }
                }
                Ok(None) => {}
                Err(e) => errs.push(e),
            }
        }
    }
    if !errs.is_empty() {
        errs.extend(hits.iter().map(|h| format!("{}:{}: `{}`", h.path, h.line, h.brand)));
        return Err(errs.join("\n  "));
    }
    Ok(hits)
}

pub(crate) fn is_plan_prism_path(path: &str) -> bool {
    path_contains_dir(&norm_rel(path), PLAN_PRISM_SCOPE)
}
pub(crate) fn is_corpus_path(path: &str) -> bool {
    path_contains_dir(&norm_rel(path), "corpus")
}
pub fn contains_vendor_brand_word(text: &str) -> bool {
    let (mut found, mut parts, mut subs) = (false, Vec::new(), Vec::new());
    collect_word_matches(text, &BRAND_WORDS, PrismPolicy::Strict, &mut parts, &mut subs, |_, _| found = true);
    found
}
pub(crate) fn is_forbidden_bundled_dir(rel: &str) -> bool {
    let t = norm_rel(rel);
    ["docs/audit", "docs/history/audit", PLAN_PRISM_SCOPE, "corpus"].iter().any(|d| path_contains_dir(&t, d))
}
pub(crate) fn is_crates_or_apps_path(path: &str) -> bool {
    let t = norm_rel(path);
    t.starts_with("crates/") || t.starts_with("apps/")
}
pub(crate) fn is_legal_policy_doc_path(path: &str) -> bool {
    let t = norm_rel(path);
    matches!(t.as_str(), "AGENTS.md" | "docs/clean-room.md" | "docs/ROADMAP.md" | "docs/implementation/gui-layout-spec.md" | "contribute/agents.html")
        || t.ends_with("/contribute/agents.html")
}
fn matches_root_or_packaged(path: &str, allow_packaged: bool, names: &[&str]) -> bool {
    let t = norm_rel(path);
    names.contains(&t.as_str())
        || (allow_packaged
            && !is_generated_docs_html_path(&t)
            && !t.split(['/', '!', ':']).any(|s| matches!(s, "crates" | "apps"))
            && t.rsplit(['/', ':', '!']).next().is_some_and(|n| names.contains(&n)))
}
pub(crate) fn is_attribution_or_notice_path(path: &str, allow_packaged: bool) -> bool {
    matches_root_or_packaged(path, allow_packaged, &["ATTRIBUTION.md", "NOTICE"])
}
pub(crate) fn is_attributed_source_section_heading(line: &str) -> bool {
    line.trim() == ATTRIBUTED_HEADING
}
pub(crate) fn closes_attributed_source_section(line: &str) -> bool {
    let t = line.trim();
    t != ATTRIBUTED_HEADING && ["# ", "#\t", "## ", "##\t"].iter().any(|p| t.starts_with(p))
}

pub(crate) fn mask_attributed_upstream_url<'a>(path: &str, text: &'a str, allow_packaged: bool) -> Cow<'a, str> {
    if !is_attribution_or_notice_path(path, allow_packaged) || !text.contains(ADAPTED_UPSTREAM_REPO_URL) {
        return Cow::Borrowed(text);
    }
    let is_end = |c: char| c.is_whitespace() || matches!(c, ')' | ']' | '}' | '>' | '`' | '"' | '\'' | ',' | ';');
    let is_pre = |c: char| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '<' | '`' | '"' | '\'' | ':' | ',' | ';');
    let (mut out, mut in_sec) = (String::with_capacity(text.len()), false);
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        in_sec = is_attributed_source_section_heading(bare) || (in_sec && !closes_attributed_source_section(bare));
        if !in_sec || !line.contains(ADAPTED_UPSTREAM_REPO_URL) {
            out.push_str(line);
            continue;
        }
        let mut cur = 0usize;
        while let Some(rel) = line.get(cur..).and_then(|s| s.find(ADAPTED_UPSTREAM_REPO_URL)) {
            let (pos, end) = (cur + rel, cur + rel + ADAPTED_UPSTREAM_REPO_URL.len());
            let mut after = line.get(end..).unwrap_or("").chars();
            let suf_ok = match after.next() {
                None => true,
                Some('.') => after.next().is_none_or(is_end),
                Some(c) => is_end(c),
            };
            if line.get(..pos).and_then(|s| s.chars().next_back()).is_none_or(is_pre) && suf_ok {
                out.push_str(line.get(cur..pos).unwrap_or(""));
                out.push_str("upstream-attributed-repo");
                cur = end;
            } else {
                out.push_str(line.get(cur..pos + 1).unwrap_or(""));
                cur = pos + 1;
            }
        }
        out.push_str(line.get(cur..).unwrap_or(""));
    }
    Cow::Owned(out)
}

fn strip_prism_format_module_leaf(path: &str) -> Option<&str> {
    let leaf = path.strip_prefix("crates/format-archive/src/")?;
    let leaf = leaf.strip_prefix("export/").or_else(|| leaf.strip_prefix("analyses/")).unwrap_or(leaf);
    (!leaf.is_empty() && !leaf.contains('/') && leaf.ends_with(".rs") && leaf != ".rs").then_some(leaf)
}

fn is_prism_format_module_path(path: &str) -> bool {
    let t = norm_rel(path);
    t == "crates/format/src/prism.rs" || strip_prism_format_module_leaf(&t).is_some()
}

fn scan_tracked_path_name(path: &str, out: &mut Vec<BrandHit>) {
    let norm = path.replace('\\', "/");
    if norm == PLAN_PRISM_SCOPE || norm.starts_with("plan/prism/") {
        return out.push(BrandHit { path: path.to_owned(), line: 1, brand: "prism" });
    }
    let (from, mut scratch) = (out.len(), TokenScratch::default());
    collect_line_words(path, 1, &norm, &SUITE_WORDS, PrismPolicy::Strict, &mut scratch, out);
    if is_crates_or_apps_path(&norm) {
        collect_line_words(path, 1, &norm, &ADAPTED_WORDS, PrismPolicy::Strict, &mut scratch, out);
    }
    if let Some(leaf) = strip_prism_format_module_leaf(&norm) {
        collect_line_words(path, 1, leaf, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out);
    } else {
        let pol = if norm == "crates/format/src/prism.rs" { PrismPolicy::AllowExactBarePrism } else { PrismPolicy::Strict };
        collect_line_words(path, 1, &norm, &BRAND_WORDS, pol, &mut scratch, out);
    }
    dedup_tail_hits(out, from);
}

fn is_binary_asset_ext(path: &str) -> bool {
    words_has(BINARY_ASSET_EXT, &lower_ext(path))
}
fn skip_path(path: &str) -> bool {
    words_has(SELF_SCANNER_PATHS, &norm_rel(path))
}

fn scan_common_surface_text_checked(path: &str, ext: &str, text: &str, allow_packaged: bool, out: &mut Vec<BrandHit>) -> Result<bool, String> {
    let lp = path.to_ascii_lowercase();
    if ext == "svg" {
        out.extend(check_svg_metadata_checked(path, text)?);
    } else if matches!(ext, "html" | "htm") {
        out.extend(scan_markup_metadata_checked(path, text, true, 0, true)?);
    } else if ext == "wxs" {
        scan_wxs(path, text, out);
    } else if lp.ends_with(".plist")
        || lp.ends_with(".plist.in")
        || lp.ends_with(".mime.xml")
        || lp.ends_with(".metainfo.xml")
        || lp.ends_with(".metainfo.xml.in")
        || lp.ends_with(".desktop")
        || lp.ends_with(".thumbnailer")
        || (ext == "xml" && path_contains_dir(&lp, "share/mime/packages"))
    {
        scan_packaging_descriptor(path, &lp, text, out);
    } else if allow_packaged && ext == "json" {
        out.extend(check_manifest_metadata(path, text));
    } else {
        return Ok(false);
    }
    Ok(true)
}

fn scan_wxs(path: &str, text: &str, out: &mut Vec<BrandHit>) {
    let mask_ext = |tag: &str| {
        [r#"Id="prism""#, r#"ContentType="application/x-prism-project""#, r#"ContentType="application/x-prism-xml""#]
            .into_iter()
            .fold(tag.to_owned(), |w, a| if w.contains(a) { w.replace(a, r#"Attr="format_ext""#) } else { w })
    };
    let (mut in_comment, mut ext_start_ln, mut ext_buf, mut scratch) = (false, 0usize, String::new(), TokenScratch::default());
    for (idx, line) in text.lines().enumerate() {
        let (ln, t) = (idx + 1, line.trim());
        collect_line_words(path, ln, line, &PRE_RENAME_WORDS, PrismPolicy::Strict, &mut scratch, out);
        if in_comment || t.starts_with("<!--") {
            collect_line_words(path, ln, line, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out);
            in_comment = !line.contains("-->");
        } else if !ext_buf.is_empty() {
            ext_buf.push(' ');
            ext_buf.push_str(t);
            if t.contains('>') {
                collect_line_words(path, ext_start_ln, &mask_ext(&ext_buf), &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out);
                ext_buf.clear();
            }
        } else if t.starts_with("<Extension ") {
            if t.ends_with('>') {
                collect_line_words(path, ln, &mask_ext(t), &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out);
            } else {
                (ext_start_ln, ext_buf) = (ln, t.to_owned());
            }
        } else {
            collect_line_words(path, ln, line, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out);
        }
    }
    if !ext_buf.is_empty() {
        collect_line_words(path, ext_start_ln, &ext_buf, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out);
    }
}

fn scan_packaging_descriptor(path: &str, lp: &str, text: &str, out: &mut Vec<BrandHit>) {
    let (is_plist, is_desktop, is_metainfo, mut in_key, mut in_arr) = (
        lp.ends_with(".plist") || lp.ends_with(".plist.in"),
        lp.ends_with(".desktop") || lp.ends_with(".thumbnailer"),
        lp.ends_with(".metainfo.xml") || lp.ends_with(".metainfo.xml.in"),
        false,
        false,
    );
    let mut scratch = TokenScratch::default();
    for (idx, line) in text.lines().enumerate() {
        let (t, ln) = (line.trim(), idx + 1);
        collect_line_words(path, ln, line, &PRE_RENAME_WORDS, PrismPolicy::Strict, &mut scratch, out);
        if is_plist {
            match t {
                "<key>CFBundleTypeExtensions</key>" => (in_key, in_arr) = (true, false),
                "<array>" if in_key => (in_key, in_arr) = (false, true),
                "</array>" if in_arr => in_arr = false,
                "<string>prism</string>" if in_arr => {}
                _ => (in_key, ()) = (false, collect_line_words(path, ln, line, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out)),
            }
        } else if is_desktop && let Some(vals) = t.strip_prefix("MimeType=") {
            vals.split(';')
                .filter(|x| !matches!(x.trim(), "application/x-prism-project" | "application/x-prism-xml"))
                .for_each(|tok| collect_line_words(path, ln, tok, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out));
        } else if is_metainfo && matches!(t, "<mediatype>application/x-prism-project</mediatype>" | "<mediatype>application/x-prism-xml</mediatype>")
        {
        } else if is_desktop
            || is_metainfo
            || !matches!(
                t,
                "<mime-type type=\"application/x-prism-project\">" | "<mime-type type=\"application/x-prism-xml\">" | "<glob pattern=\"*.prism\"/>"
            )
        {
            collect_line_words(path, ln, line, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out);
        }
    }
}

fn scan_file_checked(path: &str, text: &str, out: &mut Vec<BrandHit>) -> Result<(), String> {
    let (from, ext) = (out.len(), lower_ext(path));
    scan_suite_lines_with_scope(path, text, false, out);
    let is_prov = matches!(Path::new(path).file_name().and_then(|n| n.to_str()), Some("ASSETS.md" | "ATTRIBUTION.md" | "NOTICE"));
    if ext == "rs" {
        scan_rust(path, text, out);
    } else if path == "Cargo.toml" || path.ends_with("/Cargo.toml") {
        scan_cargo_toml(path, text, out);
    } else if path == "Cargo.lock" || scan_common_surface_text_checked(path, &ext, text, false, out)? {
    } else if path == "crates/i18n/locales/catalog.tsv" || path == "crates/ui-egui/locales/catalog.tsv" {
        scan_locale_catalog_tsv(path, text, out);
    } else {
        scan_text_lines(path, text, false, !is_prov && ext == "md", out);
    }
    dedup_tail_hits(out, from);
    Ok(())
}

fn scan_locale_catalog_tsv(path: &str, text: &str, out: &mut Vec<BrandHit>) {
    let (mut it_col, mut saw_header, mut scratch) = (None, false, TokenScratch::default());
    for (idx, line) in text.lines().enumerate() {
        let (t, ln) = (line.trim(), idx + 1);
        if t.is_empty() || t.starts_with('#') || !saw_header {
            if !t.is_empty() && !t.starts_with('#') {
                (saw_header, it_col) = (true, line.split('\t').position(|h| h.trim() == "it"));
            }
            collect_line_words(path, ln, line, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out);
            continue;
        }
        for (col, cell) in line.split('\t').enumerate() {
            let pol = if col == 0 || it_col == Some(col) {
                PrismPolicy::UiTextRun { it_stat: it_col == Some(col), cmd_id: col == 0 }
            } else {
                PrismPolicy::Strict
            };
            collect_line_words(path, ln, cell, &BRAND_WORDS, pol, &mut scratch, out);
        }
    }
}

fn dedup_tail_hits(hits: &mut Vec<BrandHit>, from: usize) {
    let mut seen = BTreeSet::new();
    let mut idx = 0usize;
    hits.retain(|h| {
        let keep = idx < from || seen.insert((h.line, h.brand));
        idx += 1;
        keep
    });
}

fn scan_suite_lines_with_scope(path: &str, text: &str, allow_packaged: bool, out: &mut Vec<BrandHit>) {
    let masked = mask_attributed_upstream_url(path, text, allow_packaged);
    let check_adapted =
        is_crates_or_apps_path(path) || (allow_packaged && !is_attribution_or_notice_path(path, true) && !is_legal_policy_doc_path(path));
    let (is_readme, mut scratch) = (matches_root_or_packaged(path, allow_packaged, &["README.md"]), TokenScratch::default());
    for (idx, line) in masked.lines().enumerate() {
        let words = if is_readme && line.contains(ALLOW_MARKER) { &SUITE_WORDS_STRICT } else { &SUITE_WORDS };
        collect_line_words(path, idx + 1, line, words, PrismPolicy::Strict, &mut scratch, out);
        if check_adapted {
            collect_line_words(path, idx + 1, line, &ADAPTED_WORDS, PrismPolicy::Strict, &mut scratch, out);
        }
    }
}

fn scan_cargo_toml(path: &str, text: &str, out: &mut Vec<BrandHit>) {
    let (mut cur_sec_len, mut scratch) = (0usize, TokenScratch::default());
    for entry in parse_toml_entries(text) {
        let (line, segs, skip, val) = match &entry {
            TomlEntry::Section { line, path } => {
                cur_sec_len = path.len();
                let skip = if path.first().map(String::as_str) == Some("workspace") { 2 } else { 1 };
                (*line, path, skip, None)
            }
            TomlEntry::Leaf { line, path, value } => (*line, path, cur_sec_len, Some(value)),
        };
        let first = segs.first().map(String::as_str);
        if first != Some("package") && !(first == Some("workspace") && matches!(segs.get(1).map(String::as_str), Some("package" | "metadata"))) {
            continue;
        }
        segs.iter().skip(skip).for_each(|seg| collect_line_words(path, line, seg, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out));
        if let Some(value) = val {
            let mut vals = Vec::new();
            value.collect_strings(&mut vals);
            vals.into_iter().for_each(|s| {
                s.lines()
                    .enumerate()
                    .for_each(|(off, l)| collect_line_words(path, line + off, l, &BRAND_WORDS, PrismPolicy::Strict, &mut scratch, out))
            });
        }
    }
}

fn is_generated_docs_html_path(path: &str) -> bool {
    let t = norm_rel(path);
    (t.starts_with("docs-site/") && t != "docs-site/manual/index.html")
        || t.starts_with("target/docs-site/")
        || (t.starts_with("target/docs-manual/") && t != "target/docs-manual/index.html")
}

fn mask_generated_docs_html_tokens(path: &str, line: &str) -> Option<String> {
    const TOKENS: &str = "table.importPrism table_import_prism #cmd-table-importprism #mcp-tool-table_import_prism project.exportPrism project_export_prism #cmd-project-exportprism #mcp-tool-project_export_prism #format-prism id=\"format-prism\" import_prism_bytes export_prism_bytes prism.rs {pzfx,prism, {pzfx,prism} &quot;prism&quot; \"prism\" <code>prism</code> `prism` https://github.com/HauserGroup/curvebook/ http://github.com/HauserGroup/curvebook/";
    let norm = path.replace('\\', "/");
    if norm.ends_with("/registry/formats.html") && line.trim() == "prism" {
        return Some(String::from("format_token"));
    }
    let (mut work, mut changed) = (line.to_owned(), false);
    let mut rep = |needle: &str, to: &str| {
        if work.contains(needle) {
            (work, changed) = (work.replace(needle, to), true);
        }
    };
    rep(ROADMAP_R24_ANCHOR, "r24-clean-room-interchange");
    if norm.ends_with("/contribute/agents.html") && ((line.contains("Scope:") && line.contains(PLAN_PRISM_SCOPE)) || line.trim() == "plan/prism/") {
        rep(PLAN_PRISM_SCOPE, "plan/ref_frames");
    }
    rep("crates/format-archive/src/", "crates/format/src/format_mod/");
    TOKENS.split_ascii_whitespace().for_each(|tok| rep(tok, "format_token"));
    changed.then_some(work)
}

fn mask_capped_phrases(line: &str, allowed: &[(&str, usize)], used: &mut [usize], marker: &str) -> Option<String> {
    let (mut work, mut changed) = (line.to_owned(), false);
    for (&(phrase, cap), count) in allowed.iter().zip(used.iter_mut()) {
        while *count < cap {
            let Some((before, after)) = work.split_once(phrase) else { break };
            *count += 1;
            work = format!("{before}{marker}{after}");
            changed = true;
        }
    }
    changed.then_some(work)
}

fn mask_page_phrases(source: &str, target: &str, line: &str, allowed: &[(&str, usize)], used: &mut [usize], marker: &str) -> Option<String> {
    (norm_rel(source) == target).then(|| mask_capped_phrases(line, allowed, used, marker)).flatten()
}

fn scan_text_lines(path: &str, text: &str, allow_packaged: bool, is_md: bool, out: &mut Vec<BrandHit>) {
    let (is_readme, is_gen_docs) = (matches_root_or_packaged(path, allow_packaged, &["README.md"]), !is_md && is_generated_docs_html_path(path));
    let (is_dev, mut scratch) = (is_md && matches!(path, "docs/commands.md" | "docs/development.md" | "docs/extending.md"), TokenScratch::default());
    for (idx, line) in text.lines().enumerate() {
        let brands = if is_readme && line.contains(ALLOW_MARKER) { &BRAND_WORDS_STRICT_DISC } else { &BRAND_WORDS };
        let mut work = Cow::Borrowed(line);
        if is_gen_docs && let Some(m) = mask_generated_docs_html_tokens(path, line) {
            work = Cow::Owned(m);
        } else if path == "docs/schemas/batch-v1.schema.json" && work.trim() == "\"prism\"," {
            work = Cow::Owned(work.replace("\"prism\",", "\"fmt\","));
        } else if path == "xtask/file-size-baseline.tsv" && work.starts_with("crates/format-archive/src/") {
            work = Cow::Owned(work.replacen("crates/format-archive/src/", "crates/format/src/format_mod/", 1));
        } else if is_md {
            let mut rep = |from: &str, to: &str| {
                if work.contains(from) {
                    work = Cow::Owned(work.replace(from, to));
                }
            };
            rep(ROADMAP_R24_ANCHOR, "r24-clean-room-interchange");
            if matches!(path, "AGENTS.md" | "docs/clean-room.md") && line.contains("Scope:") {
                rep(PLAN_PRISM_SCOPE, "plan/ref_frames");
            }
            rep("crates/format-archive/src/", "crates/format/src/format_mod/");
            for tok in
                ["table.importPrism", "project.exportPrism", "import_prism_bytes", "export_prism_bytes", "prism.rs", "{pzfx,prism,", "{pzfx,prism}"]
            {
                if is_dev || matches!(tok, "table.importPrism" | "project.exportPrism") {
                    rep(tok, "format_importer");
                }
            }
        }
        collect_line_words(path, idx + 1, &work, brands, PrismPolicy::Strict, &mut scratch, out);
    }
}

#[derive(Clone, Copy)]
enum PrismPolicy<'a> {
    Strict,
    AllowExactBarePrism,
    RustComment(bool),
    RustIdent { dsl_jmp: bool, canonical_prism: bool },
    RustLiteral { bare: bool, cmd: bool, xml: bool, it_stat: bool, test_op: bool },
    UiTextRun { it_stat: bool, cmd_id: bool },
    SvgTitleOrDesc(Option<&'a str>),
}

fn emit_words(
    path: &str,
    raw: &str,
    words: &WordList,
    policy: PrismPolicy<'_>,
    line_of: impl Fn(usize) -> usize,
    scratch: &mut TokenScratch,
    out: &mut Vec<BrandHit>,
) {
    let TokenScratch { parts, subs, seen } = scratch;
    collect_word_matches(raw, words, policy, parts, subs, |pos, brand| {
        let line = line_of(pos);
        if seen.insert((line, brand)) {
            out.push(BrandHit { path: path.to_owned(), line, brand });
        }
    });
}

fn collect_line_words(
    path: &str,
    line_no: usize,
    haystack: &str,
    words: &WordList,
    policy: PrismPolicy<'_>,
    scratch: &mut TokenScratch,
    out: &mut Vec<BrandHit>,
) {
    scratch.seen.clear();
    emit_words(path, haystack, words, policy, |_| line_no, scratch, out);
}

fn scan_part_subs(
    raw: &str,
    (rs, re): (usize, usize),
    list: &WordList,
    policy: PrismPolicy<'_>,
    subs: &mut Vec<(usize, usize)>,
    on_match: &mut impl FnMut(usize, &'static str),
) {
    let (bytes, mut sub_s) = (raw.as_bytes(), rs);
    subs.clear();
    for i in (rs + 1)..re {
        let (Some(&p), Some(&c)) = (bytes.get(i - 1), bytes.get(i)) else { continue };
        let n = bytes.get(i + 1).copied();
        if ((p.is_ascii_lowercase() || p.is_ascii_digit()) && c.is_ascii_uppercase())
            || (p.is_ascii_uppercase() && c.is_ascii_uppercase() && n.is_some_and(|x| x.is_ascii_lowercase()))
            || (p.is_ascii_digit() != c.is_ascii_digit())
        {
            subs.push((sub_s, i));
            sub_s = i;
        }
    }
    if subs.is_empty() {
        if let Some(slice) = bytes.get(rs..re)
            && let Some(w) = list.find_plain(slice).filter(|&w| !is_token_match_exempt(raw, w, rs, re, policy))
        {
            on_match(rs, w);
        }
        return;
    }
    subs.push((sub_s, re));
    for (s, &(a, _)) in subs.iter().enumerate() {
        if !bytes.get(a).is_some_and(|&ch| list.may_start_with(ch)) {
            continue;
        }
        for &(_, b) in subs.get(s..(s + 3).min(subs.len())).unwrap_or(&[]) {
            if let Some(slice) = bytes.get(a..b)
                && let Some(w) = list.find_plain(slice).filter(|&w| !is_token_match_exempt(raw, w, a, b, policy))
            {
                on_match(a, w);
            }
        }
    }
}

fn scan_joined_parts(raw: &str, parts: &[(usize, usize)], list: &WordList, policy: PrismPolicy<'_>, on_match: &mut impl FnMut(usize, &'static str)) {
    let (bytes, mut buf) = (raw.as_bytes(), [0u8; 16]);
    for (i, &p0) in parts.iter().enumerate() {
        if !bytes.get(p0.0).is_some_and(|&ch| list.may_start_with(ch)) {
            continue;
        }
        let mut len = 0usize;
        for (k, &(ps, pe)) in parts.get(i..(i + 3).min(parts.len())).unwrap_or(&[]).iter().enumerate() {
            let Some(next) = pe.checked_sub(ps).and_then(|d| len.checked_add(d)).filter(|&n| n <= list.max_len && n <= buf.len()) else { break };
            let (Some(dst), Some(src)) = (buf.get_mut(len..next), bytes.get(ps..pe)) else { break };
            dst.copy_from_slice(src);
            len = next;
            if k > 0
                && len >= 4
                && let Some(slice) = buf.get(..len)
                && let Some(w) = list.find_plain(slice).filter(|&w| !is_token_match_exempt(raw, w, p0.0, pe, policy))
            {
                on_match(p0.0, w);
            }
        }
    }
}

fn collect_word_matches(
    raw: &str,
    list: &WordList,
    policy: PrismPolicy<'_>,
    parts: &mut Vec<(usize, usize)>,
    subs: &mut Vec<(usize, usize)>,
    mut on_match: impl FnMut(usize, &'static str),
) {
    let bytes = raw.as_bytes();
    if bytes.len() < list.min_len {
        return;
    }
    if !list.hyphenated.is_empty() && bytes.windows(5).any(|w| w.eq_ignore_ascii_case(b"craft")) {
        let lower = raw.to_ascii_lowercase();
        let lb = lower.as_bytes();
        for word in list.hyphenated.split_ascii_whitespace() {
            let mut start = 0usize;
            while let Some(rel) = lower.get(start..).and_then(|s| s.find(word)) {
                let (pos, end) = (start + rel, start + rel + word.len());
                if pos.checked_sub(1).and_then(|k| lb.get(k)).is_none_or(|b| !b.is_ascii_alphanumeric())
                    && lb.get(end).is_none_or(|b| !b.is_ascii_alphanumeric())
                {
                    on_match(pos, word);
                }
                start = pos + 1;
            }
        }
    }
    let mut idx = 0usize;
    while let Some(&b) = bytes.get(idx) {
        if !b.is_ascii_alphanumeric() {
            idx += 1;
            continue;
        }
        let s0 = idx;
        while bytes.get(idx).is_some_and(u8::is_ascii_alphanumeric) {
            idx += 1;
        }
        if !(matches!(bytes.get(idx), Some(b'_' | b'-')) && bytes.get(idx + 1).is_some_and(u8::is_ascii_alphanumeric)) {
            scan_part_subs(raw, (s0, idx), list, policy, subs, &mut on_match);
            continue;
        }
        parts.clear();
        parts.push((s0, idx));
        while matches!(bytes.get(idx), Some(b'_' | b'-')) && bytes.get(idx + 1).is_some_and(u8::is_ascii_alphanumeric) {
            idx += 1;
            let s = idx;
            while bytes.get(idx).is_some_and(u8::is_ascii_alphanumeric) {
                idx += 1;
            }
            parts.push((s, idx));
        }
        parts.iter().for_each(|&span| scan_part_subs(raw, span, list, policy, subs, &mut on_match));
        scan_joined_parts(raw, parts, list, policy, &mut on_match);
    }
}

fn is_token_match_exempt(raw: &str, word: &'static str, pos: usize, end: usize, policy: PrismPolicy<'_>) -> bool {
    match word {
        "prism" => {
            if raw.as_bytes().get(pos..end) == Some(b"prism") && is_prism_extension_token(raw.as_bytes(), pos, end) {
                return true;
            }
            let is_cmd = raw.get(pos.saturating_sub(12)..end) == Some("table.importPrism")
                || raw.get(pos.saturating_sub(6)..end) == Some("importPrism")
                || raw.get(pos.saturating_sub(14)..end) == Some("project.exportPrism")
                || raw.get(pos.saturating_sub(6)..end) == Some("exportPrism");
            let is_xml = raw.get(pos..pos + 9) == Some("PrismFile") || raw.get(pos..pos + 15) == Some("PrismXMLVersion");
            match policy {
                PrismPolicy::Strict | PrismPolicy::RustComment(_) => false,
                PrismPolicy::AllowExactBarePrism => raw.as_bytes().get(pos..end) == Some(b"prism"),
                PrismPolicy::RustIdent { canonical_prism, .. } => canonical_prism,
                PrismPolicy::RustLiteral { bare, cmd, xml, test_op, .. } => {
                    (bare && raw == "prism") || (cmd && is_cmd) || (xml && is_xml) || (test_op && raw.as_bytes().get(pos..end) == Some(b"prism"))
                }
                PrismPolicy::UiTextRun { cmd_id, .. } => cmd_id && is_cmd,
                PrismPolicy::SvgTitleOrDesc(prev) => {
                    let t = raw.get(..pos).unwrap_or("").trim_end();
                    let prev_word =
                        if t.is_empty() { Cow::Borrowed(prev.unwrap_or("")) } else { Cow::Owned(trailing_ascii_word(t).to_ascii_lowercase()) };
                    words_has(OPTICAL_PRISM_MODIFIERS, &prev_word)
                }
            }
        }
        "statistica" => {
            raw.get(pos..end) == Some("statistica")
                && matches!(
                    policy,
                    PrismPolicy::RustComment(true) | PrismPolicy::RustLiteral { it_stat: true, .. } | PrismPolicy::UiTextRun { it_stat: true, .. }
                )
        }
        "jmp" => matches!(policy, PrismPolicy::RustIdent { dsl_jmp: true, .. }),
        _ => false,
    }
}

fn is_import_export_prism_literal(path: &str, src: &str, lit: &ExtractedLiteral) -> bool {
    const CALLS: &str = "apply_import_report load_import_report importer_by_format exporter_by_format add_filter open_prism import_prism export_prism project_export_prism handle_native_import_file formatdescriptor file_extensions import_extensions export_extensions format_tag format_id format_opt detect_ext new_imported json";
    const UI_FNS: &str = "label title text button tooltip heading window_title set_title";
    const UI_FLDS: &str = "label title text tooltip summary beginner message placeholder";
    if lit.text != "prism" {
        return false;
    }
    let (before, after) = (src.get(..lit.quote_start).unwrap_or(""), src.get(lit.quote_end..).unwrap_or(""));
    let (bt, at) = (before.trim_end(), after.trim_start());
    let (stmt, tail) = (before.rsplit_once([';', '{', '}']).map_or(before, |(_, a)| a), after.split_once([';', '{', '}']).map_or(after, |(a, _)| a));
    let stmt_lc = stmt.to_ascii_lowercase();
    let in_ext_arr = stmt
        .rsplit_once('[')
        .filter(|(_, ib)| !ib.contains(']'))
        .zip(tail.split_once(']').filter(|(ia, _)| !ia.contains('[')))
        .is_some_and(|((pre, ib), (ia, _))| {
            ["\"pzfx\"", "\"cbtemplate\"", "\"curvebook\"", "\"curvebook.d\"", "\"csv\"", "\"tsv\""].iter().any(|p| ib.contains(p) || ia.contains(p))
                || ["add_filter", "extension", "file_filter", "import", "export", "accept", "format_"]
                    .iter()
                    .any(|m| pre.to_ascii_lowercase().contains(m))
        });
    let ui_ctx = bt.rsplit_once('(').is_some_and(|(bp, _)| words_has(UI_FNS, &trailing_ascii_word(bp.trim_end()).to_ascii_lowercase()))
        || bt.rsplit_once(':').is_some_and(|(bc, _)| words_has(UI_FLDS, &trailing_ascii_word(bc.trim_end()).to_ascii_lowercase()));
    (bt.ends_with("Some(") && at.strip_prefix(')').is_some_and(|r| ["=>", "|", "if "].iter().any(|p| r.trim_start().starts_with(p))))
        || ((bt.ends_with('|') || at.starts_with('|'))
            && (tail.contains("=>")
                || stmt.contains("matches!")
                || ["\"pzfx\"", "\"curvebook\""].iter().any(|p| tail.contains(p) || stmt.contains(p))))
        || ((bt.ends_with("==") || bt.ends_with("!=")) && {
            let part = bt.trim_end_matches(['=', '!']).trim_end();
            let ident = trailing_ascii_word(part).to_ascii_lowercase();
            ["ext", "format", "fmt", "filter", "kind", "importer"].iter().any(|k| ident.contains(k))
                || part.ends_with("[\"format\"]")
                || part.ends_with("[\"id\"]")
        })
        || in_ext_arr
        || (!ui_ctx
            && (CALLS.split_ascii_whitespace().any(|m| stmt_lc.contains(m))
                || (stmt_lc.contains("[\"format\"]") && (bt.ends_with("json!(") || bt.ends_with("Some(") || bt.ends_with("==")))))
        || (path == "crates/format/src/registry.rs" && bt.ends_with("id:") && before.contains("FormatDescriptor"))
        || ((path.starts_with("tests/") || path.contains("/tests/"))
            && (bt.ends_with(".id,")
                || stmt.contains("unique_temp_path")
                || stmt.contains("TempDir::new")
                || (bt.ends_with('(') && tail.contains(".prism\""))
                || (stmt.contains("assert_eq!") && stmt.contains("[\"format\"]"))))
}

fn is_prism_extension_token(bytes: &[u8], pos: usize, end: usize) -> bool {
    if pos.checked_sub(1).and_then(|k| bytes.get(k)) != Some(&b'.')
        || (bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric))
    {
        return false;
    }
    let mut i = pos - 1;
    while i.checked_sub(1).and_then(|k| bytes.get(k)).is_some_and(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.')) {
        i -= 1;
    }
    !(i >= 3 && bytes.get(i - 3..i) == Some(b"://"))
}

fn trailing_ascii_word(s: &str) -> &str {
    let b = s.as_bytes();
    let mut start = b.len();
    while start.checked_sub(1).and_then(|k| b.get(k)).is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'-') {
        start -= 1;
    }
    s.get(start..).unwrap_or("")
}

fn check_single_string_with_extra(
    path: &str,
    line: usize,
    text: &str,
    prism_policy: PrismPolicy<'_>,
    include_pre_rename: bool,
    out: &mut Vec<BrandHit>,
) {
    let mut scratch = TokenScratch::default();
    emit_words(path, text, &SUITE_WORDS, PrismPolicy::Strict, |_| line, &mut scratch, out);
    if !is_legal_policy_doc_path(path) && !is_attribution_or_notice_path(path, true) {
        emit_words(path, text, &ADAPTED_WORDS, PrismPolicy::Strict, |_| line, &mut scratch, out);
    }
    if include_pre_rename {
        emit_words(path, text, &PRE_RENAME_WORDS, PrismPolicy::Strict, |_| line, &mut scratch, out);
    }
    emit_words(path, text, &BRAND_WORDS, prism_policy, |_| line, &mut scratch, out);
}

pub fn check_ui_text_run(path: &str, line: usize, text: &str, it_stat: bool, cmd_id: bool, out: &mut Vec<BrandHit>) {
    check_single_string_with_extra(path, line, text, PrismPolicy::UiTextRun { it_stat, cmd_id }, false, out);
}
#[must_use]
pub fn check_text_runs<I: IntoIterator<Item = S>, S: AsRef<str>>(source: &str, runs: I) -> Vec<BrandHit> {
    let (mut out, pol) = (Vec::new(), PrismPolicy::UiTextRun { it_stat: false, cmd_id: false });
    runs.into_iter().enumerate().for_each(|(i, r)| check_single_string_with_extra(source, i + 1, r.as_ref(), pol, false, &mut out));
    out
}
#[must_use]
pub fn check_text_runs_strict<I: IntoIterator<Item = S>, S: AsRef<str>>(source: &str, runs: I) -> Vec<BrandHit> {
    let mut out = Vec::new();
    runs.into_iter().enumerate().for_each(|(i, r)| check_single_string_with_extra(source, i + 1, r.as_ref(), PrismPolicy::Strict, false, &mut out));
    out
}
#[must_use]
pub fn check_labeled_text_runs<'a, I: IntoIterator<Item = (&'a str, &'a str)>>(runs: I) -> Vec<BrandHit> {
    let (mut out, pol) = (Vec::new(), PrismPolicy::UiTextRun { it_stat: false, cmd_id: false });
    runs.into_iter().enumerate().for_each(|(i, (l, t))| check_single_string_with_extra(l, i + 1, t, pol, false, &mut out));
    out
}
#[must_use]
pub fn check_i18n_catalog_entries<'a, I: IntoIterator<Item = (&'a str, &'a str, &'a str)>>(entries: I) -> Vec<BrandHit> {
    let mut out = Vec::new();
    for (key, locale, text) in entries {
        let pol = PrismPolicy::UiTextRun { it_stat: locale == "it", cmd_id: false };
        check_single_string_with_extra(&format!("i18n:{locale}:{key}"), 1, text, pol, false, &mut out);
    }
    out
}
