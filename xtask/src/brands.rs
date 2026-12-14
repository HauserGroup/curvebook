//! `cargo xtask brands`: keep competitor vendor/product trademarks and retired suite branding out
//! of user-facing strings, package descriptions, workflows, and packaging metadata (`AGENTS.md`).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::rust_lex::{ExtractedLiteral, RustLexer, count_newlines};
pub use crate::scan_util::DistScanStats;
use crate::scan_util::{
    HtmlEvent, HtmlWalkMode, MAX_DIST_SCAN_BYTES, TomlEntry, archive_leaf_name, decode_text_or_skip, extract_html_tag_name, inflate_gzip_bounded,
    inflate_zlib_bounded, is_zip_container, line_of, line_starts, lower_ext, norm_rel, parse_html_tag_attributes, parse_toml_entries,
    path_contains_dir, run_repo_and_dist_gate, visit_ascii_graphic_runs, visit_ascii_runs_with_nul_fallback, visit_zip_comments, walk_html_events,
    words_has,
};
use crate::text_decode::{decode_utf8_or_utf16, decode_utf16, decode_xml_html_entities};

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
        let (b, mut mask, mut min_l, mut max_l, mut i) = (plain.as_bytes(), 0u32, usize::MAX, 0usize, 0usize);
        while i < b.len() {
            while i < b.len() && b[i] == b' ' {
                i += 1;
            }
            let s = i;
            while i < b.len() && b[i] != b' ' {
                i += 1;
            }
            if i > s {
                let len = i - s;
                mask |= 1u32 << (b[s] - b'a');
                if len < min_l {
                    min_l = len;
                }
                if len > max_l {
                    max_l = len;
                }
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
        (n >= self.min_len && n <= self.max_len && self.may_start_with(bytes[0]))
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
const SELF_SCANNER_PATHS: &str =
    "xtask/src/brands.rs xtask/src/cleanroom.rs xtask/src/assets.rs xtask/src/bundle.rs xtask/src/layers/mod.rs xtask/src/layers/deps.rs";
const ROADMAP_R24_ANCHOR: &str = "r24-clean-room-prism--pzfx-project-import-with-authoritative-cell-budget";
const PLAN_PRISM_SCOPE: &str = "plan/prism";
const INTEROP_CORPUS_ALLOWLIST_FILE: &str = "tools/interop-corpus/src/lib.rs";
const INTEROP_CORPUS_DEFAULT_DIR: &str = "corpus/third-party-prism";
const PZFX_EXPORT_ALLOWLIST_FILE: &str = "crates/format/src/pzfx/export.rs";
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
const PRISM_EXPORT_ALLOWLIST_FILE: &str = "crates/format/src/prism/export/mod.rs";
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
    matches!(
        t.as_str(),
        "AGENTS.md"
            | "docs/clean-room.md"
            | "docs/ROADMAP.md"
            | "docs/implementation/gui-layout-spec.md"
            | "plan/curvebook-rename.md"
            | "contribute/agents.html"
    ) || t.ends_with("/contribute/agents.html")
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

fn is_macos_ds_store(path: &str, bytes: &[u8]) -> bool {
    matches!(archive_leaf_name(path), "DS_Store" | ".DS_Store") && bytes.starts_with(b"\x00\x00\x00\x01Bud1")
}

/// Detect raster, icon, or document asset formats by magic header bytes (for extension-mismatched files).
pub(crate) fn detect_binary_asset_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.get(..bytes.len().min(1024)).is_some_and(|h| h.windows(5).any(|w| w == b"%PDF-")) {
        Some("pdf")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.starts_with(b"II\x2A\x00")
        || bytes.starts_with(b"MM\x00\x2A")
        || bytes.starts_with(b"II\x2B\x00")
        || bytes.starts_with(b"MM\x00\x2B")
    {
        Some("tif")
    } else if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && matches!(&bytes[8..12], b"avif" | b"avis") {
        Some("avif")
    } else if bytes.starts_with(b"icns") && bytes.len() >= 8 {
        Some("icns")
    } else if bytes.len() >= 6 && matches!(&bytes[..4], [0, 0, 1, 0] | [0, 0, 2, 0]) {
        Some("ico")
    } else {
        None
    }
}

fn latin1_to_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| if b == 0 { '\n' } else { char::from(b) }).collect()
}

fn scan_binary_ascii_runs(source: &str, line: usize, bytes: &[u8], out: &mut Vec<BrandHit>) {
    visit_ascii_graphic_runs(bytes, 3, |run| check_single_string_with_extra(source, line, run, PrismPolicy::Strict, true, out));
}

fn scan_metadata_blob(source: &str, idx: usize, payload: &[u8], out: &mut Vec<BrandHit>) {
    if payload.windows(10).any(|w| w == b"<x:xmpmeta")
        || payload.windows(9).any(|w| w == b"<?xpacket")
        || payload.windows(8).any(|w| w == b"<rdf:RDF")
    {
        let xml = String::from_utf8_lossy(payload);
        scan_xml_text_fragment(source, idx, &xml, false, out);
    }
    visit_ascii_runs_with_nul_fallback(payload, 3, |run| check_single_string_with_extra(source, idx, run, PrismPolicy::Strict, true, out));
}

pub(crate) fn check_png_metadata_checked(source: &str, png_bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if !png_bytes.starts_with(PNG_SIG) {
        return Err(format!("cannot scan {source}: invalid PNG magic signature"));
    }
    let (mut out, mut pos, mut chunk_idx) = (Vec::new(), 8usize, 0usize);
    while pos < png_bytes.len() {
        if pos + 12 > png_bytes.len() {
            return Err(format!("cannot scan {source}: truncated PNG chunk header at offset {pos}"));
        }
        chunk_idx += 1;
        let chunk_len = u32::from_be_bytes([png_bytes[pos], png_bytes[pos + 1], png_bytes[pos + 2], png_bytes[pos + 3]]) as usize;
        let ctype = &png_bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(chunk_len)
            .filter(|&end| end.checked_add(4).is_some_and(|w| w <= png_bytes.len()))
            .ok_or_else(|| format!("cannot scan {source}: truncated PNG chunk {chunk_idx}"))?;
        let cdata = &png_bytes[data_start..data_end];
        match ctype {
            b"tEXt" => check_single_string_with_extra(source, chunk_idx, &latin1_to_string(cdata), PrismPolicy::Strict, true, &mut out),
            b"zTXt" => {
                let nul = cdata.iter().position(|&b| b == 0).ok_or_else(|| format!("cannot scan {source}: malformed PNG zTXt chunk {chunk_idx}"))?;
                check_single_string_with_extra(source, chunk_idx, &latin1_to_string(&cdata[..nul]), PrismPolicy::Strict, true, &mut out);
                let &method = cdata.get(nul + 1).ok_or_else(|| format!("cannot scan {source}: truncated PNG zTXt chunk {chunk_idx}"))?;
                if method != 0 {
                    return Err(format!("cannot scan {source}: unsupported PNG zTXt compression method {method} in chunk {chunk_idx}"));
                }
                let raw = inflate_zlib_bounded(cdata.get(nul + 2..).unwrap_or(&[]))
                    .map_err(|()| format!("cannot scan {source}: corrupt or oversized PNG zTXt chunk {chunk_idx}"))?;
                check_single_string_with_extra(source, chunk_idx, &latin1_to_string(&raw), PrismPolicy::Strict, true, &mut out);
            }
            b"iTXt" => check_png_itxt_chunk(source, chunk_idx, cdata, &mut out)?,
            _ => {}
        }
        pos = data_end + 4;
    }
    Ok(out)
}

fn check_png_itxt_chunk(source: &str, chunk_idx: usize, cdata: &[u8], out: &mut Vec<BrandHit>) -> Result<(), String> {
    let err = |m: &str| format!("cannot scan {source}: {m} PNG iTXt chunk {chunk_idx}");
    let nul1 = cdata.iter().position(|&b| b == 0).ok_or_else(|| err("malformed"))?;
    check_single_string_with_extra(source, chunk_idx, &latin1_to_string(&cdata[..nul1]), PrismPolicy::Strict, true, out);
    let (&comp_flag, &comp_method) = (cdata.get(nul1 + 1).ok_or_else(|| err("truncated"))?, cdata.get(nul1 + 2).ok_or_else(|| err("truncated"))?);
    let rest_lang = cdata.get(nul1 + 3..).ok_or_else(|| err("truncated"))?;
    let nul2 = rest_lang.iter().position(|&b| b == 0).ok_or_else(|| err("malformed"))?;
    let rest_trans = rest_lang.get(nul2 + 1..).ok_or_else(|| err("truncated"))?;
    let nul3 = rest_trans.iter().position(|&b| b == 0).ok_or_else(|| err("malformed"))?;
    check_single_string_with_extra(source, chunk_idx, &String::from_utf8_lossy(&rest_trans[..nul3]), PrismPolicy::Strict, true, out);
    let payload = rest_trans.get(nul3 + 1..).unwrap_or(&[]);
    let decoded = match (comp_flag, comp_method) {
        (0, _) => None,
        (1, 0) => Some(inflate_zlib_bounded(payload).map_err(|()| err("corrupt or oversized"))?),
        (1, m) => return Err(format!("cannot scan {source}: unsupported PNG iTXt compression method {m} in chunk {chunk_idx}")),
        (f, _) => return Err(format!("cannot scan {source}: invalid PNG iTXt compression flag {f} in chunk {chunk_idx}")),
    };
    check_single_string_with_extra(
        source,
        chunk_idx,
        &String::from_utf8_lossy(decoded.as_deref().unwrap_or(payload)),
        PrismPolicy::Strict,
        true,
        out,
    );
    Ok(())
}

pub(crate) fn check_icon_container_metadata_checked(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    let mut out = Vec::new();
    if bytes.starts_with(b"icns") && bytes.len() >= 8 {
        let total_len = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        if total_len < 8 || total_len > bytes.len() {
            return Err(format!("cannot scan {source}: truncated or invalid ICNS header length {total_len}"));
        }
        let (mut pos, mut chunk_idx) = (8usize, 0usize);
        while pos < total_len {
            let hdr = bytes.get(pos..pos + 8).ok_or_else(|| format!("cannot scan {source}: truncated ICNS chunk header at offset {pos}"))?;
            chunk_idx += 1;
            let len = u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
            if len < 8 || pos.checked_add(len).is_none_or(|end| end > total_len) {
                return Err(format!("cannot scan {source}: truncated or invalid ICNS chunk {chunk_idx}"));
            }
            let payload = &bytes[pos + 8..pos + len];
            if payload.starts_with(PNG_SIG) {
                out.extend(check_png_metadata_checked(&format!("{source}#icns_png{chunk_idx}"), payload)?);
            } else if matches!(&hdr[..4], b"info" | b"name" | b"icnV") {
                let tag = String::from_utf8_lossy(&hdr[..4]);
                scan_binary_ascii_runs(&format!("{source}#icns_{tag}"), chunk_idx, payload, &mut out);
            }
            pos += len;
        }
        return Ok(out);
    }
    if bytes.len() >= 6 && matches!(&bytes[..4], [0, 0, 1, 0] | [0, 0, 2, 0]) {
        let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
        let dir_end =
            count.checked_mul(16).and_then(|n| 6usize.checked_add(n)).ok_or_else(|| format!("cannot scan {source}: ICO directory overflow"))?;
        if count == 0 || dir_end > bytes.len() {
            return Err(format!("cannot scan {source}: truncated or empty ICO directory ({count} entries)"));
        }
        for idx in 0..count {
            let e = 6 + idx * 16;
            let img_size = u32::from_le_bytes([bytes[e + 8], bytes[e + 9], bytes[e + 10], bytes[e + 11]]) as usize;
            let img_off = u32::from_le_bytes([bytes[e + 12], bytes[e + 13], bytes[e + 14], bytes[e + 15]]) as usize;
            let img_end = img_off
                .checked_add(img_size)
                .filter(|&end| img_size > 0 && end <= bytes.len())
                .ok_or_else(|| format!("cannot scan {source}: truncated ICO entry {}", idx + 1))?;
            let payload = &bytes[img_off..img_end];
            if payload.starts_with(PNG_SIG) {
                out.extend(check_png_metadata_checked(&format!("{source}#png{}", idx + 1), payload)?);
            }
        }
        return Ok(out);
    }
    Err(format!("cannot scan {source}: invalid ICO/ICNS container signature"))
}

pub(crate) fn check_gif_metadata_checked(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) || bytes.len() < 13 {
        return Err(format!("cannot scan {source}: invalid GIF magic signature"));
    }
    let gct_len = if (bytes[10] & 0x80) != 0 { 3usize * (1usize << ((bytes[10] & 0x07) + 1)) } else { 0 };
    let (mut out, mut pos, mut ext_idx) = (Vec::new(), 13usize.saturating_add(gct_len), 0usize);
    // CB-1138: fail closed on unknown or truncated blocks (as the PNG/WebP/ICO walkers do), and scan any
    // bytes after the trailer, so metadata past a malformed block is never skipped silently.
    let truncated = |what: &str| format!("cannot scan {source}: truncated GIF {what}");
    while let Some(&intro) = bytes.get(pos) {
        pos += 1;
        match intro {
            0x3B => {
                scan_binary_ascii_runs(&format!("{source}#gif_trailer"), 1, &bytes[pos..], &mut out);
                break;
            }
            0x21 => {
                let &label = bytes.get(pos).ok_or_else(|| truncated("extension label"))?;
                pos += 1;
                let data = read_gif_subblocks(bytes, &mut pos).ok_or_else(|| truncated("extension sub-block"))?;
                if matches!(label, 0xFE | 0xFF) {
                    ext_idx += 1;
                    check_single_string_with_extra(
                        &format!("{source}#gif_ext{ext_idx}"),
                        ext_idx,
                        &String::from_utf8_lossy(&data),
                        PrismPolicy::Strict,
                        true,
                        &mut out,
                    );
                }
            }
            0x2C => {
                let desc = bytes.get(pos..pos + 9).ok_or_else(|| truncated("image descriptor"))?;
                let lct_len = if (desc[8] & 0x80) != 0 { 3usize * (1usize << ((desc[8] & 0x07) + 1)) } else { 0 };
                pos = pos.saturating_add(9).saturating_add(lct_len);
                if pos >= bytes.len() {
                    return Err(truncated("image data"));
                }
                pos += 1;
                read_gif_subblocks(bytes, &mut pos).ok_or_else(|| truncated("image sub-block"))?;
            }
            other => return Err(format!("cannot scan {source}: unrecognised GIF block 0x{other:02X} at byte {}", pos - 1)),
        }
    }
    Ok(out)
}

fn read_gif_subblocks(bytes: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    loop {
        let n = usize::from(*bytes.get(*pos)?);
        *pos += 1;
        if n == 0 {
            return Some(buf);
        }
        buf.extend_from_slice(bytes.get(*pos..*pos + n)?);
        *pos += n;
    }
}

pub(crate) fn check_raster_metadata_checked(source: &str, ext: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    match ext {
        "jpg" | "jpeg" => check_jpeg_metadata(source, bytes),
        "webp" => check_webp_metadata(source, bytes),
        "tif" | "tiff" => check_tiff_metadata(source, bytes),
        "avif" => {
            if bytes.len() < 12 || &bytes[4..8] != b"ftyp" || !matches!(&bytes[8..12], b"avif" | b"avis") {
                return Err(format!("cannot scan {source}: invalid AVIF/ISOBMFF magic signature"));
            }
            let mut out = Vec::new();
            scan_isobmff_boxes(source, bytes, bytes, 0, &mut out)?;
            Ok(out)
        }
        _ => Ok(Vec::new()),
    }
}

fn check_jpeg_metadata(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return Err(format!("cannot scan {source}: invalid JPEG magic signature"));
    }
    let (mut out, mut pos, mut seg_idx) = (Vec::new(), 2usize, 0usize);
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos] != 0xFF {
            pos += 1;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        let Some(&marker) = bytes.get(pos) else { break };
        pos += 1;
        // CB-1138: keep walking after SOS and EOI. The loop above skips entropy-coded bytes (`FF 00`
        // stuffing, RSTn), so COM/APPn segments between scans or after EOI are still inspected.
        if matches!(marker, 0x00 | 0x01 | 0xD0..=0xD9) {
            continue;
        }
        let len_b = bytes.get(pos..pos + 2).ok_or_else(|| format!("cannot scan {source}: truncated JPEG segment length for 0x{marker:02X}"))?;
        let seg_len = usize::from(u16::from_be_bytes([len_b[0], len_b[1]]));
        if seg_len < 2 || pos.checked_add(seg_len).is_none_or(|end| end > bytes.len()) {
            return Err(format!("cannot scan {source}: truncated JPEG segment 0x{marker:02X}"));
        }
        if marker == 0xFE || (0xE1..=0xEF).contains(&marker) {
            seg_idx += 1;
            let payload = &bytes[pos + 2..pos + seg_len];
            let seg_src = format!("{source}#jpeg_seg{seg_idx}");
            scan_metadata_blob(&seg_src, seg_idx, payload, &mut out);
            if let Some(tiff_bytes) = payload.strip_prefix(b"Exif\0\0")
                && tiff_bytes.len() >= 8
            {
                out.extend(check_tiff_metadata(&format!("{seg_src}_exif"), tiff_bytes)?);
            }
        }
        pos += seg_len;
    }
    Ok(out)
}

fn check_webp_metadata(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(format!("cannot scan {source}: invalid WebP magic signature"));
    }
    let (mut out, mut pos, mut chunk_idx) = (Vec::new(), 12usize, 0usize);
    while let Some(hdr) = bytes.get(pos..pos + 8) {
        chunk_idx += 1;
        let fourcc = &hdr[..4];
        let chunk_len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(chunk_len)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| format!("cannot scan {source}: truncated WebP chunk {chunk_idx}"))?;
        if matches!(fourcc, b"EXIF" | b"XMP " | b"ICCP") {
            let chunk = &bytes[data_start..data_end];
            let chunk_src = format!("{source}#webp_{}", String::from_utf8_lossy(fourcc).trim());
            scan_metadata_blob(&chunk_src, chunk_idx, chunk, &mut out);
            if fourcc == b"EXIF" {
                let tiff = chunk.strip_prefix(b"Exif\0\0").unwrap_or(chunk);
                if tiff.starts_with(b"II\x2A\x00") || tiff.starts_with(b"MM\x00\x2A") {
                    out.extend(check_tiff_metadata(&format!("{chunk_src}_tiff"), tiff)?);
                }
            }
        }
        pos = data_end.saturating_add(chunk_len & 1);
    }
    Ok(out)
}

fn check_tiff_metadata(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    let little = if bytes.starts_with(b"II\x2A\x00") || bytes.starts_with(b"II\x2B\x00") {
        true
    } else if bytes.starts_with(b"MM\x00\x2A") || bytes.starts_with(b"MM\x00\x2B") {
        false
    } else {
        return Err(format!("cannot scan {source}: invalid TIFF magic signature"));
    };
    let mut out = Vec::new();
    if (bytes[2] == 0x2A || bytes[3] == 0x2A) && bytes.len() >= 8 {
        let u16_at = |off: usize| -> Option<u16> {
            let s = bytes.get(off..off + 2)?;
            Some(if little { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
        };
        let u32_at = |off: usize| -> Option<u32> {
            let s = bytes.get(off..off + 4)?;
            Some(if little { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
        };
        let (mut queue, mut visited) = (vec![u32_at(4).unwrap_or(0) as usize], BTreeSet::new());
        while let Some(ifd) = queue.pop() {
            if ifd == 0 || !visited.insert(ifd) || visited.len() > 64 {
                continue;
            }
            if ifd + 2 > bytes.len() {
                return Err(format!("cannot scan {source}: truncated TIFF IFD at offset {ifd}"));
            }
            let count = usize::from(u16_at(ifd).unwrap_or(0));
            for idx in 0..count.min(256) {
                let off = ifd + 2 + idx * 12;
                let (Some(tag), Some(ty), Some(cnt)) = (u16_at(off), u16_at(off + 2), u32_at(off + 4)) else { break };
                if matches!(tag, 330 | 34665 | 34853 | 40965) && matches!(ty, 4 | 13) && (1..=16).contains(&cnt) {
                    if let Some(v) = u32_at(off + 8) {
                        if cnt == 1 {
                            queue.push(v as usize);
                        } else {
                            queue.extend((0..cnt as usize).filter_map(|k| u32_at(v as usize + k * 4).map(|s| s as usize)));
                        }
                    }
                    continue;
                }
                let is_meta = matches!(ty, 2 | 129)
                    || matches!(tag, 270 | 271 | 272 | 305 | 315 | 700 | 33432 | 33723 | 37510 | 40091..=40095 | 42016 | 42032..=42037);
                if is_meta && (1..=4 * 1024 * 1024).contains(&cnt) {
                    let byte_len = cnt as usize;
                    let slice = if byte_len <= 4 {
                        bytes.get(off + 8..off + 8 + byte_len)
                    } else {
                        u32_at(off + 8).and_then(|v| (v as usize).checked_add(byte_len).and_then(|e| bytes.get(v as usize..e)))
                    };
                    if let Some(payload) = slice {
                        scan_metadata_blob(&format!("{source}#tiff_tag{tag}"), usize::from(tag), payload, &mut out);
                    }
                }
            }
            if let Some(next) = u32_at(ifd + 2 + count * 12)
                && next != 0
            {
                queue.push(next as usize);
            }
        }
    }
    Ok(out)
}

type IsobmffBox<'a> = (&'a [u8; 4], &'a [u8]);

fn parse_isobmff_boxes<'a>(source: &str, bytes: &'a [u8]) -> Result<Vec<IsobmffBox<'a>>, String> {
    let (mut boxes, mut pos) = (Vec::new(), 0usize);
    while pos < bytes.len() {
        let hdr = bytes.get(pos..pos + 8).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF box header at offset {pos}"))?;
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        let box_type: &[u8; 4] = hdr[4..8].try_into().map_err(|_| format!("cannot scan {source}: invalid ISOBMFF box header"))?;
        let (hdr_len, box_size) = if size32 == 0 {
            (8usize, bytes.len().saturating_sub(pos))
        } else if size32 == 1 {
            let ext = bytes.get(pos + 8..pos + 16).ok_or_else(|| format!("cannot scan {source}: truncated 64-bit ISOBMFF box size"))?;
            let sz = usize::try_from(u64::from_be_bytes([ext[0], ext[1], ext[2], ext[3], ext[4], ext[5], ext[6], ext[7]]))
                .map_err(|_| format!("cannot scan {source}: oversized 64-bit ISOBMFF box size"))?;
            (16usize, sz)
        } else {
            (8usize, size32)
        };
        if box_size < hdr_len || pos.checked_add(box_size).is_none_or(|end| end > bytes.len()) {
            return Err(format!("cannot scan {source}: truncated or invalid ISOBMFF box `{}`", String::from_utf8_lossy(box_type)));
        }
        boxes.push((box_type, &bytes[pos + hdr_len..pos + box_size]));
        pos += box_size;
    }
    Ok(boxes)
}

fn read_be_uint(bytes: &[u8], pos: &mut usize, size: u8) -> Option<u64> {
    match size {
        0 => Some(0),
        4 => {
            let s = bytes.get(*pos..*pos + 4)?;
            *pos += 4;
            Some(u64::from(u32::from_be_bytes([s[0], s[1], s[2], s[3]])))
        }
        8 => {
            let s = bytes.get(*pos..*pos + 8)?;
            *pos += 8;
            Some(u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
        }
        _ => None,
    }
}

fn parse_iinf_metadata_items(source: &str, iinf_body: &[u8]) -> Result<BTreeMap<u32, [u8; 4]>, String> {
    let mut items = BTreeMap::new();
    let &version = iinf_body.first().ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `iinf` box"))?;
    let children = iinf_body
        .get(if version == 0 { 6usize } else { 8usize }..)
        .ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `iinf` header"))?;
    for (btype, body) in parse_isobmff_boxes(source, children)? {
        if btype != b"infe" {
            continue;
        }
        let &ver = body.first().ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` box"))?;
        if ver < 2 {
            continue;
        }
        let (item_id, type_off) = if ver == 2 {
            let h = body.get(4..12).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` v2"))?;
            (u32::from(u16::from_be_bytes([h[0], h[1]])), 8usize)
        } else {
            let h = body.get(4..14).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` v3"))?;
            (u32::from_be_bytes([h[0], h[1], h[2], h[3]]), 10usize)
        };
        let ts = body.get(type_off..type_off + 4).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` item_type"))?;
        let itype = [ts[0], ts[1], ts[2], ts[3]];
        if matches!(&itype, b"Exif" | b"mime" | b"uri ") {
            items.insert(item_id, itype);
        }
    }
    Ok(items)
}

fn scan_iloc_metadata_items(
    source: &str,
    iloc: &[u8],
    meta_items: &BTreeMap<u32, [u8; 4]>,
    full_file: &[u8],
    idat_body: Option<&[u8]>,
    out: &mut Vec<BrandHit>,
) -> Result<(), String> {
    const MAX_ILOC_ITEMS: u32 = 4096;
    const MAX_ILOC_EXTENTS: usize = 65_536;
    const MAX_ILOC_ITEM_BYTES: usize = 16 * 1024 * 1024;
    let err = |m: &str| format!("cannot scan {source}: {m}");
    if iloc.len() < 8 {
        return Err(err("truncated ISOBMFF `iloc` box"));
    }
    let (ver, off_sz, len_sz, base_sz) = (iloc[0], (iloc[4] >> 4) & 0xF, iloc[4] & 0xF, (iloc[5] >> 4) & 0xF);
    let idx_sz = if ver == 1 || ver == 2 { iloc[5] & 0xF } else { 0 };
    if ![off_sz, len_sz, base_sz, idx_sz].iter().all(|s| matches!(s, 0 | 4 | 8)) {
        return Err(err("invalid ISOBMFF `iloc` field sizes"));
    }
    let (per_ext_bytes, mut total_extents, mut pos) = (usize::from(idx_sz) + usize::from(off_sz) + usize::from(len_sz), 0usize, 6usize);
    let take_u = |p: &mut usize, is32: bool, what: &str| -> Result<u32, String> {
        let n = if is32 { 4 } else { 2 };
        let s = iloc.get(*p..*p + n).ok_or_else(|| err(&format!("truncated `iloc` {what}")))?;
        *p += n;
        Ok(if is32 { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from(u16::from_be_bytes([s[0], s[1]])) })
    };
    let item_count = take_u(&mut pos, ver >= 2, "item_count")?;
    if item_count > MAX_ILOC_ITEMS {
        return Err(err(&format!("ISOBMFF `iloc` item_count {item_count} exceeds limit {MAX_ILOC_ITEMS}")));
    }
    for _ in 0..item_count {
        let item_id = take_u(&mut pos, ver >= 2, "item_id")?;
        let method = if ver == 1 || ver == 2 { take_u(&mut pos, false, "method")? & 0xF } else { 0 };
        let _ = take_u(&mut pos, false, "data_reference_index")?;
        let base_off = read_be_uint(iloc, &mut pos, base_sz).ok_or_else(|| err("truncated `iloc` base_offset"))?;
        let ext_cnt = take_u(&mut pos, false, "extent_count")? as usize;
        total_extents = total_extents.saturating_add(ext_cnt);
        if total_extents > MAX_ILOC_EXTENTS {
            return Err(err(&format!("ISOBMFF `iloc` total extent_count {total_extents} exceeds limit {MAX_ILOC_EXTENTS}")));
        }
        if ext_cnt.checked_mul(per_ext_bytes).is_none_or(|need| need > iloc.len().saturating_sub(pos)) {
            return Err(err(&format!("truncated ISOBMFF `iloc` extent table for item {item_id}")));
        }
        let wanted = meta_items.get(&item_id).copied();
        let backing = match (wanted.is_some(), method) {
            (false, _) => None,
            (true, 0) => Some(full_file),
            (true, 1) => Some(idat_body.ok_or_else(|| err("`iloc` references missing `idat` box"))?),
            (true, other) => return Err(err(&format!("unsupported ISOBMFF `iloc` construction_method {other} for item {item_id}"))),
        };
        let mut payload = Vec::new();
        for _ in 0..ext_cnt {
            if ver == 1 || ver == 2 {
                read_be_uint(iloc, &mut pos, idx_sz).ok_or_else(|| err("truncated `iloc` extent_index"))?;
            }
            let ext_off = read_be_uint(iloc, &mut pos, off_sz).ok_or_else(|| err("truncated `iloc` extent_offset"))?;
            let ext_len = read_be_uint(iloc, &mut pos, len_sz).ok_or_else(|| err("truncated `iloc` extent_length"))?;
            if let Some(bk) = backing {
                let abs_off = base_off.checked_add(ext_off).and_then(|v| usize::try_from(v).ok()).ok_or_else(|| err("`iloc` offset overflow"))?;
                if abs_off > bk.len() {
                    return Err(err(&format!("out-of-bounds ISOBMFF `iloc` offset for item {item_id}")));
                }
                let end = if len_sz == 0 || ext_len == 0 {
                    bk.len()
                } else {
                    let len = usize::try_from(ext_len).map_err(|_| err("`iloc` extent too large"))?;
                    abs_off
                        .checked_add(len)
                        .filter(|&e| e <= bk.len())
                        .ok_or_else(|| err(&format!("out-of-bounds ISOBMFF `iloc` extent for item {item_id}")))?
                };
                if payload.len().saturating_add(end - abs_off) > MAX_ILOC_ITEM_BYTES {
                    return Err(err(&format!("ISOBMFF `iloc` item {item_id} exceeds {MAX_ILOC_ITEM_BYTES} B limit")));
                }
                payload.extend_from_slice(&bk[abs_off..end]);
            }
        }
        if let Some(itype) = wanted
            && !payload.is_empty()
        {
            let item_src = format!("{source}#avif_item{item_id}");
            scan_metadata_blob(&item_src, item_id as usize, &payload, out);
            if &itype == b"Exif"
                && let Some(hdr) = payload.get(..4)
            {
                let tiff_off = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
                if let Some(tiff_bytes) = 4usize.checked_add(tiff_off).and_then(|s| payload.get(s..))
                    && tiff_bytes.len() >= 8
                {
                    out.extend(check_tiff_metadata(&format!("{item_src}_exif"), tiff_bytes)?);
                }
            }
        }
    }
    Ok(())
}

fn scan_isobmff_boxes(source: &str, full_file: &[u8], bytes: &[u8], depth: usize, out: &mut Vec<BrandHit>) -> Result<(), String> {
    if depth >= 4 {
        return Ok(());
    }
    for (idx, (box_type, body)) in parse_isobmff_boxes(source, bytes)?.into_iter().enumerate() {
        let box_idx = idx + 1;
        match box_type {
            b"meta" => {
                let children = body.get(4..).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `meta` box"))?;
                let child_boxes = parse_isobmff_boxes(source, children)?;
                let (mut iinf, mut iloc, mut idat) = (BTreeMap::new(), None, None);
                for (ct, cb) in &child_boxes {
                    match *ct {
                        b"iinf" => iinf.extend(parse_iinf_metadata_items(source, cb)?),
                        b"iloc" => iloc = Some(cb),
                        b"idat" => idat = Some(cb),
                        _ => {}
                    }
                }
                if !iinf.is_empty()
                    && let Some(il) = iloc
                {
                    scan_iloc_metadata_items(source, il, &iinf, full_file, idat.copied(), out)?;
                }
                scan_isobmff_boxes(source, full_file, children, depth + 1, out)?;
            }
            b"udta" | b"ilst" | b"iprp" | b"ipco" => scan_isobmff_boxes(source, full_file, body, depth + 1, out)?,
            b"xml " | b"bxml" | b"uuid" | b"Exif" | b"idat" | b"data" => {
                scan_metadata_blob(&format!("{source}#avif_{}", String::from_utf8_lossy(box_type).trim()), box_idx, body, out);
            }
            _ => {}
        }
    }
    Ok(())
}

fn try_scan_doc_binary_metadata(path: &str, ext: &str, bytes: &[u8], allow_packaged: bool, hits: &mut Vec<BrandHit>) -> Result<bool, String> {
    let effective = match ext {
        "png" | "ico" | "icns" | "gif" | "jpg" | "jpeg" | "webp" | "tif" | "tiff" | "avif" | "pdf" | "svgz" => Some(ext),
        _ if is_macos_ds_store(path, bytes) => Some("ds_store"),
        _ => detect_binary_asset_magic(bytes).or_else(|| (bytes.starts_with(&[0x1F, 0x8B]) && is_binary_asset_ext(path)).then_some("svgz")),
    };
    let Some(kind) = effective else {
        return Ok(false);
    };
    match kind {
        "png" => hits.extend(check_png_metadata_checked(path, bytes)?),
        "ico" | "icns" => hits.extend(check_icon_container_metadata_checked(path, bytes)?),
        "gif" => hits.extend(check_gif_metadata_checked(path, bytes)?),
        "jpg" | "jpeg" | "webp" | "tif" | "tiff" | "avif" => hits.extend(check_raster_metadata_checked(path, kind, bytes)?),
        "pdf" => hits.extend(check_pdf_metadata_checked(path, bytes)?),
        "ds_store" => {
            let from = hits.len();
            visit_ascii_runs_with_nul_fallback(bytes, 3, |run| scan_strict_label_words(path, run, allow_packaged, hits));
            dedup_tail_hits(hits, from);
        }
        "svgz" => {
            let raw = inflate_gzip_bounded(bytes).map_err(|()| format!("cannot scan {path}: corrupt or oversized .svgz gzip payload"))?;
            let svg = decode_text_or_skip(path, &raw, true)?
                .ok_or_else(|| format!("cannot scan {path}: .svgz payload is not valid UTF-8/UTF-16 SVG text"))?;
            let from = hits.len();
            scan_suite_lines_with_scope(path, &svg, allow_packaged, hits);
            hits.extend(check_svg_metadata_checked(path, &svg)?);
            dedup_tail_hits(hits, from);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) fn scan_binary_or_svg_asset_metadata_checked(display_path: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    let ext = lower_ext(display_path);
    if ext == "svg" {
        let svg = decode_utf8_or_utf16(bytes).ok().flatten().ok_or_else(|| format!("{display_path}: invalid UTF-8/UTF-16 in SVG"))?;
        return check_svg_metadata_checked(display_path, &svg);
    }
    let mut hits = Vec::new();
    let _ = try_scan_doc_binary_metadata(display_path, &ext, bytes, true, &mut hits)?;
    Ok(hits)
}

fn strip_prism_format_module_leaf(path: &str) -> Option<&str> {
    let leaf = path.strip_prefix("crates/format/src/prism/")?;
    let leaf = leaf.strip_prefix("export/").unwrap_or(leaf);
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
        || lp.ends_with(".desktop")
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
    let (is_plist, is_desktop, mut in_key, mut in_arr) =
        (lp.ends_with(".plist") || lp.ends_with(".plist.in"), lp.ends_with(".desktop"), false, false);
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
        } else if is_desktop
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
    } else if path == "crates/ui-egui/locales/catalog.tsv" {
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
    let (mut seen, mut i) = (BTreeSet::new(), from);
    while i < hits.len() {
        if seen.insert((hits[i].line, hits[i].brand)) {
            i += 1;
        } else {
            hits.remove(i);
        }
    }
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
    rep("crates/format/src/prism/", "crates/format/src/format_mod/");
    TOKENS.split_ascii_whitespace().for_each(|tok| rep(tok, "format_token"));
    changed.then_some(work)
}

fn mask_capped_phrases(line: &str, allowed: &[(&str, usize)], used: &mut [usize], marker: &str) -> Option<String> {
    let (mut work, mut changed) = (line.to_owned(), false);
    for (idx, &(phrase, cap)) in allowed.iter().enumerate() {
        while used[idx] < cap {
            let Some((before, after)) = work.split_once(phrase) else { break };
            used[idx] += 1;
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
            rep("crates/format/src/prism/", "crates/format/src/format_mod/");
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

fn is_negative_brand_guard_literal(path: &str, src: &str, lit: &ExtractedLiteral) -> bool {
    if !(path.starts_with("tests/") || path.contains("/tests/")) || lit.start_line != lit.end_line {
        return false;
    }
    let ls = src.get(..lit.quote_start).and_then(|s| s.rfind('\n')).map_or(0, |p| p + 1);
    let le = src.get(lit.quote_end..).and_then(|s| s.find('\n')).map_or(src.len(), |r| lit.quote_end + r);
    let blanked = crate::rust_lex::blank_comments_and_literals(src.get(ls..le).unwrap_or(""));
    blanked
        .get(..lit.quote_start.saturating_sub(ls))
        .unwrap_or("")
        .rsplit_once("for forbidden in [")
        .is_some_and(|(_, tail)| !tail.contains(']') && blanked.get(lit.quote_end.saturating_sub(ls)..).unwrap_or("").contains(']'))
}

fn scan_rust(path: &str, text: &str, out: &mut Vec<BrandHit>) {
    const FMT_TOKS: &str = "table.importPrism importPrism import_prism_bytes project.exportPrism exportPrism export_prism_bytes project_export_prism ExportPrismParams run_project_export_prism <PrismFile </PrismFile> PrismXMLVersion PrismTableMeta";
    let (lines, mut lexer, mut scratch) = (text.lines().collect::<Vec<_>>(), RustLexer::new(text), TokenScratch::default());
    let (strict_ui, is_fmt) = (
        path.starts_with("crates/ui-egui/src/") || path.starts_with("apps/"),
        ["crates/format/", "crates/engine/", "crates/mcp/", "apps/"].iter().any(|p| path.starts_with(p)),
    );
    while !lexer.is_eof() {
        if let Some((start_line, body)) = lexer.try_read_comment() {
            let allow_it = path == "crates/stats/src/pvalue_stack.rs" && body.contains("Teoria statistica delle classi");
            for (off, line_text) in body.lines().enumerate() {
                let mut work = Cow::Borrowed(line_text);
                if is_fmt {
                    for tok in FMT_TOKS.split_ascii_whitespace() {
                        if work.contains(tok) {
                            work = Cow::Owned(work.replace(tok, "format_tok"));
                        }
                    }
                    if (work.contains("`pzfx`") || work.contains("`curvebook`")) && work.contains("`prism`") {
                        work = Cow::Owned(work.replace("`prism`", "`fmt`"));
                    }
                }
                emit_words(path, &work, &BRAND_WORDS, PrismPolicy::RustComment(allow_it), |_| start_line + off, &mut scratch, out);
            }
        } else if lexer.try_skip_char_literal() {
        } else if let Some(lit) = lexer.try_read_raw_string().or_else(|| lexer.try_read_quoted_string()) {
            let rel_path = norm_rel(path);
            if is_negative_brand_guard_literal(path, text, &lit)
                || (rel_path == INTEROP_CORPUS_ALLOWLIST_FILE && lit.text == INTEROP_CORPUS_DEFAULT_DIR)
                || (rel_path == PZFX_EXPORT_ALLOWLIST_FILE && lit.text == PZFX_VENDOR_ROOT_ELEMENT)
                || (rel_path == PRISM_EXPORT_ALLOWLIST_FILE && lit.text == PRISM_MIN_VERSION_KEY)
            {
                continue;
            }
            let pol = PrismPolicy::RustLiteral {
                bare: is_import_export_prism_literal(path, text, &lit),
                cmd: lit.text.contains("table.importPrism")
                    || lit.text == "cmd.table.importPrism"
                    || lit.text == "importPrism"
                    || lit.text.contains("project.exportPrism")
                    || lit.text == "cmd.project.exportPrism"
                    || lit.text == "exportPrism",
                xml: ["<PrismFile", "</PrismFile>", "PrismXMLVersion"].iter().any(|t| lit.text.contains(t)) || lit.text.trim() == "PrismFile",
                it_stat: strict_ui
                    && path == "crates/ui-egui/src/i18n.rs"
                    && lines.get(lit.start_line.saturating_sub(1)).is_some_and(|l| l.trim_start().starts_with("it:")),
                test_op: is_format_test_container_literal(path, &lit.text),
            };
            let line_of = |pos: usize| lit.byte_lines.get(pos).copied().unwrap_or(lit.start_line);
            emit_words(path, &lit.text, &BRAND_WORDS, pol, line_of, &mut scratch, out);
            emit_words(path, &lit.text, &SUITE_WORDS, PrismPolicy::Strict, line_of, &mut scratch, out);
            if is_crates_or_apps_path(path) {
                emit_words(path, &lit.text, &ADAPTED_WORDS, PrismPolicy::Strict, line_of, &mut scratch, out);
            }
        } else if let Some((line, ident)) = lexer.try_read_identifier() {
            let pol = PrismPolicy::RustIdent {
                dsl_jmp: path == "crates/fit/src/dsl.rs" && ident == "jmp_end",
                canonical_prism: is_canonical_format_rust_ident(path, ident),
            };
            emit_words(path, ident, &BRAND_WORDS, pol, |_| line, &mut scratch, out);
        } else {
            lexer.advance_one();
        }
    }
}

fn is_format_test_container_literal(path: &str, text: &str) -> bool {
    const WORDS: &str = "zip|pzfx|bytes|open |open:|write |save |to prism|finish |import |export |expected |prism json|prism:|batch schema missing";
    let is_test = path.starts_with("tests/") || path.contains("/tests/");
    ((text.contains("import_prism_bytes") || text.contains("export_prism_bytes")) && (path.starts_with("crates/format/") || is_test))
        || ((is_test || is_prism_format_module_path(path))
            && !text.contains("Prism")
            && text.contains("prism")
            && text.chars().all(|b| b.is_ascii_alphanumeric() || matches!(b, '_' | '-' | '.' | '/' | ' ' | ':' | '{' | '}' | '`' | '?'))
            && WORDS.split('|').any(|w| text.contains(w)))
}

fn is_canonical_format_rust_ident(path: &str, ident: &str) -> bool {
    const EXACT: &str = "prism DESC_PRISM PrismAdapter PrismManifest PrismTableMeta PrismInfoMeta ImportPrismParams ExportPrismParams TableImportPrism ProjectExportPrism PrismFile PrismXMLVersion";
    const PFX: &str = "import_prism export_prism project_export_prism open_prism run_import_prism run_project_export_prism schema_import_prism schema_export_prism schema_project_export_prism parse_prism_constant";
    const FORBIDDEN: &str = "style theme palette logo icon ui widget dialog like clone copy competitor vendor brand title_bar";
    const REQUIRED: &str = "zip pzfx bytes import export open report manifest file path sess host res sum opened inspect container archive cleanroom synthetic merge budget json csv bad nan legacy renamed tpl batch huge test c_prism";
    if path.starts_with("crates/ui-egui/src/")
        || (!["crates/format/", "crates/engine/", "crates/mcp/", "apps/"].iter().any(|p| path.starts_with(p))
            && !path.starts_with("tools/interop-corpus/"))
    {
        return false;
    }
    if words_has(EXACT, ident) {
        return true;
    }
    if ident.bytes().any(|b| b.is_ascii_uppercase()) {
        return false;
    }
    let toks: Vec<&str> = ident.split('_').filter(|t| !t.is_empty()).collect();
    if toks.iter().any(|t| words_has(FORBIDDEN, t)) {
        return false;
    }
    PFX.split_ascii_whitespace().any(|p| ident.starts_with(p))
        || ident == "c_prism"
        || (path.starts_with("crates/format/tests/") && ident.starts_with("prism_"))
        || toks.iter().any(|t| words_has(REQUIRED, t))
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
        let (p, c, n) = (bytes[i - 1], bytes[i], bytes.get(i + 1).copied());
        if ((p.is_ascii_lowercase() || p.is_ascii_digit()) && c.is_ascii_uppercase())
            || (p.is_ascii_uppercase() && c.is_ascii_uppercase() && n.is_some_and(|x| x.is_ascii_lowercase()))
            || (p.is_ascii_digit() != c.is_ascii_digit())
        {
            subs.push((sub_s, i));
            sub_s = i;
        }
    }
    if subs.is_empty() {
        if let Some(w) = list.find_plain(&bytes[rs..re]).filter(|&w| !is_token_match_exempt(raw, w, rs, re, policy)) {
            on_match(rs, w);
        }
        return;
    }
    subs.push((sub_s, re));
    for s in 0..subs.len() {
        let a = subs[s].0;
        if !list.may_start_with(bytes[a]) {
            continue;
        }
        for count in 1..=3.min(subs.len() - s) {
            let b = subs[s + count - 1].1;
            if let Some(w) = list.find_plain(&bytes[a..b]).filter(|&w| !is_token_match_exempt(raw, w, a, b, policy)) {
                on_match(a, w);
            }
        }
    }
}

fn scan_joined_parts(raw: &str, parts: &[(usize, usize)], list: &WordList, policy: PrismPolicy<'_>, on_match: &mut impl FnMut(usize, &'static str)) {
    let (bytes, mut buf) = (raw.as_bytes(), [0u8; 16]);
    for i in 0..parts.len() {
        let p0 = parts[i];
        if !list.may_start_with(bytes[p0.0]) {
            continue;
        }
        let mut len = 0usize;
        for (k, &(ps, pe)) in parts[i..(i + 3).min(parts.len())].iter().enumerate() {
            let Some(next) = len.checked_add(pe - ps).filter(|&n| n <= list.max_len && n <= buf.len()) else { break };
            buf[len..next].copy_from_slice(&bytes[ps..pe]);
            len = next;
            if k > 0
                && len >= 4
                && let Some(w) = list.find_plain(&buf[..len]).filter(|&w| !is_token_match_exempt(raw, w, p0.0, pe, policy))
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
                if (pos == 0 || !lb[pos - 1].is_ascii_alphanumeric()) && (end == lb.len() || !lb[end].is_ascii_alphanumeric()) {
                    on_match(pos, word);
                }
                start = pos + 1;
            }
        }
    }
    let mut idx = 0usize;
    while idx < bytes.len() {
        if !bytes[idx].is_ascii_alphanumeric() {
            idx += 1;
            continue;
        }
        let s0 = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_alphanumeric() {
            idx += 1;
        }
        if !(idx < bytes.len() && matches!(bytes[idx], b'_' | b'-') && bytes.get(idx + 1).is_some_and(u8::is_ascii_alphanumeric)) {
            scan_part_subs(raw, (s0, idx), list, policy, subs, &mut on_match);
            continue;
        }
        parts.clear();
        parts.push((s0, idx));
        while idx < bytes.len() && matches!(bytes[idx], b'_' | b'-') && bytes.get(idx + 1).is_some_and(u8::is_ascii_alphanumeric) {
            idx += 1;
            let s = idx;
            while idx < bytes.len() && bytes[idx].is_ascii_alphanumeric() {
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
    if pos == 0 || bytes[pos - 1] != b'.' || (bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric)) {
        return false;
    }
    let mut i = pos - 1;
    while i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || matches!(bytes[i - 1], b'-' | b'.')) {
        i -= 1;
    }
    !(i >= 3 && bytes.get(i - 3..i) == Some(b"://"))
}

fn trailing_ascii_word(s: &str) -> &str {
    let b = s.as_bytes();
    let mut start = b.len();
    while start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'-') {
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

fn scan_xml_text_fragment(source: &str, start_line: usize, raw: &str, svg_title: bool, out: &mut Vec<BrandHit>) {
    let (decoded, mut prev) = (decode_xml_html_entities(raw), None::<String>);
    for (off, line_text) in decoded.lines().enumerate() {
        let pol = if svg_title { PrismPolicy::SvgTitleOrDesc(prev.as_deref()) } else { PrismPolicy::Strict };
        check_single_string_with_extra(source, start_line + off, line_text, pol, true, out);
        if svg_title {
            let last = trailing_ascii_word(line_text.trim_end());
            if !last.is_empty() {
                prev = Some(last.to_ascii_lowercase());
            }
        }
    }
}

fn percent_decode_utf8_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0usize);
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(&h), Some(&l)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(hd), Some(ld)) = (char::from(h).to_digit(16), char::from(l).to_digit(16))
        {
            out.push(((hd << 4) | ld) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_base64_for_data_uri(raw: &str) -> Option<Vec<u8>> {
    let mut clean: String = raw.chars().filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n')).collect();
    if clean.is_empty() {
        return None;
    }
    match clean.len() % 4 {
        0 => {}
        2 => clean.push_str("=="),
        3 => clean.push('='),
        _ => return None,
    }
    curvebook_platform::base64::decode(&clean).ok()
}

fn find_data_uri_end(decoded: &str, hit: usize, marker_len: usize, inside_attr: bool) -> usize {
    let bytes = decoded.as_bytes();
    let mut back = hit;
    while back > 0 && bytes[back - 1].is_ascii_whitespace() {
        back -= 1;
    }
    let closing_delim = match bytes.get(back.saturating_sub(1)).filter(|_| back > 0) {
        Some(b'"') => Some(b'"'),
        Some(b'\'') => Some(b'\''),
        Some(b'(') => Some(b')'),
        _ => None,
    };
    let after = decoded.get(hit + marker_len..).unwrap_or("");
    if let Some(delim) = closing_delim {
        return after.find(char::from(delim)).unwrap_or(after.len());
    }
    if inside_attr && decoded.get(..hit).unwrap_or("").trim().is_empty() {
        return after.len();
    }
    let stops: &[char] = if inside_attr { &['"', '\'', ')', ';'] } else { &['"', '\'', ')', '<', '>', ';'] };
    after
        .find(stops)
        .filter(|&sep| after.find(',').is_some_and(|comma| sep > comma))
        .or_else(|| after.find(&stops[..stops.len() - 1]))
        .unwrap_or(after.len())
}

#[derive(Clone, Copy)]
struct MarkupDataUriCtx<'a> {
    path: &'a str,
    line_no: usize,
    depth: usize,
    fail_hard: bool,
}

fn inspect_data_uri_payload(
    ctx: MarkupDataUriCtx<'_>,
    mime: &str,
    is_base64: bool,
    raw_payload: &str,
    out: &mut Vec<BrandHit>,
) -> Result<(), String> {
    let MarkupDataUriCtx { path, line_no, depth, fail_hard } = ctx;
    let mut scan_svg = |svg_text: &str| -> Result<(), String> {
        if depth >= MAX_SVG_DATA_URI_DEPTH {
            return Err(format!("cannot scan {path}:{line_no}: nested SVG data:image/ URI depth exceeded (max {MAX_SVG_DATA_URI_DEPTH})"));
        }
        scan_suite_lines_with_scope(path, svg_text, true, out);
        out.extend(scan_markup_metadata_checked(path, svg_text, false, depth + 1, fail_hard)?);
        Ok(())
    };
    if !is_base64 {
        return if mime == "svg+xml" {
            scan_svg(&percent_decode_utf8_lossy(raw_payload))
        } else {
            Err(format!("cannot scan {path}:{line_no}: unsupported non-base64 data:image/{mime} URI"))
        };
    }
    let decoded = decode_base64_for_data_uri(raw_payload)
        .filter(|b| !b.is_empty())
        .ok_or_else(|| format!("cannot scan {path}:{line_no}: malformed or empty base64 payload in data:image/{mime} URI"))?;
    if mime == "png" || decoded.starts_with(b"\x89PNG\r\n\x1a\n") {
        out.extend(check_png_metadata_checked(path, &decoded)?);
    } else if mime == "gif" || decoded.starts_with(b"GIF87a") || decoded.starts_with(b"GIF89a") {
        out.extend(check_gif_metadata_checked(path, &decoded)?);
    } else if matches!(mime, "x-icon" | "vnd.microsoft.icon") {
        out.extend(check_icon_container_metadata_checked(path, &decoded)?);
    } else if matches!(mime, "jpeg" | "jpg" | "webp" | "tiff" | "tif" | "avif") {
        let ext = match mime {
            "jpeg" => "jpg",
            "tiff" => "tif",
            other => other,
        };
        out.extend(check_raster_metadata_checked(path, ext, &decoded)?);
    } else if mime == "svg+xml" {
        let svg = decode_utf8_or_utf16(&decoded)?
            .ok_or_else(|| format!("cannot scan {path}:{line_no}: base64 data:image/svg+xml payload is not valid UTF-8/UTF-16"))?;
        scan_svg(&svg)?;
    } else {
        return Err(format!("cannot scan {path}:{line_no}: unrecognized data:image/{mime} payload"));
    }
    Ok(())
}

fn inspect_and_strip_data_uris(
    ctx: MarkupDataUriCtx<'_>,
    decoded: &str,
    inside_attr: bool,
    out: &mut Vec<BrandHit>,
) -> Result<Option<String>, String> {
    let MarkupDataUriCtx { path, line_no: base_line, depth, fail_hard } = ctx;
    const MARKER: &str = "data:image/";
    let lower = decoded.to_ascii_lowercase();
    if !lower.contains(MARKER) {
        return Ok(None);
    }
    let (mut stripped, mut last_copied, mut pos, mut line_no) = (String::with_capacity(decoded.len().min(4096)), 0usize, 0usize, base_line);
    while let Some(rel) = lower.get(pos..).and_then(|s| s.find(MARKER)) {
        let hit = pos + rel;
        stripped.push_str(decoded.get(last_copied..hit).unwrap_or(""));
        line_no += count_newlines(decoded.get(pos..hit).unwrap_or("").as_bytes());
        let uri_end = find_data_uri_end(decoded, hit, MARKER.len(), inside_attr);
        let after = decoded.get(hit + MARKER.len()..).unwrap_or("");
        let after_lower = lower.get(hit + MARKER.len()..).unwrap_or("");
        let (uri_body, uri_body_lower) = (after.get(..uri_end).unwrap_or(after), after_lower.get(..uri_end).unwrap_or(after_lower));
        let res = if let Some(comma_rel) = uri_body.find(',') {
            let (meta_raw, meta_lower) = (uri_body.get(..comma_rel).unwrap_or(""), uri_body_lower.get(..comma_rel).unwrap_or(""));
            check_single_string_with_extra(path, line_no, meta_raw, PrismPolicy::Strict, true, out);
            let mime = meta_lower.split(';').next().unwrap_or("").trim();
            let is_base64 = meta_lower.split(';').skip(1).any(|p| p.trim() == "base64");
            inspect_data_uri_payload(
                MarkupDataUriCtx { path, line_no, depth, fail_hard },
                mime,
                is_base64,
                uri_body.get(comma_rel + 1..).unwrap_or(""),
                out,
            )
        } else {
            Err(format!("cannot scan {path}:{line_no}: malformed data:image/ URI missing `,` payload separator"))
        };
        if let Err(err) = res {
            if fail_hard {
                return Err(err);
            }
            out.push(BrandHit { path: path.to_owned(), line: line_no, brand: "prism" });
        }
        let span_newlines = count_newlines(uri_body.as_bytes());
        stripped.push_str("data:image/stripped");
        for _ in 0..span_newlines {
            stripped.push('\n');
        }
        line_no += span_newlines;
        pos = hit + MARKER.len() + uri_end;
        last_copied = pos;
    }
    stripped.push_str(decoded.get(last_copied..).unwrap_or(""));
    Ok(Some(stripped))
}

fn scan_markup_tag_attrs(
    ctx: MarkupDataUriCtx<'_>,
    trimmed: &str,
    is_html: bool,
    is_gen_docs: bool,
    comparison_meta_used: &mut [usize; COMPARISON_ALLOWED_META_PHRASES.len()],
    out: &mut Vec<BrandHit>,
) -> Result<String, String> {
    let MarkupDataUriCtx { path: source, line_no: line, .. } = ctx;
    let raw_name = extract_html_tag_name(trimmed);
    let local = raw_name.rsplit_once(':').map_or(raw_name, |(_, l)| l).to_ascii_lowercase();
    if trimmed.starts_with('/') {
        return Ok(local);
    }
    if !is_gen_docs {
        check_single_string_with_extra(source, line, raw_name, PrismPolicy::Strict, true, out);
    }
    let attrs = parse_html_tag_attributes(trimmed);
    let is_comparison_seo_meta = is_html
        && local == "meta"
        && norm_rel(source) == COMPARISON_HTML_PATH
        && attrs.iter().any(|(k, v)| {
            (k.eq_ignore_ascii_case("name") && v.eq_ignore_ascii_case("description"))
                || (k.eq_ignore_ascii_case("property") && matches!(v.to_ascii_lowercase().as_str(), "og:title" | "og:description"))
        });
    for (k, raw_val) in attrs {
        let stripped = inspect_and_strip_data_uris(ctx, &raw_val, true, out)?;
        let val = stripped.as_deref().unwrap_or(raw_val.as_str());
        if !is_html {
            check_single_string_with_extra(source, line, &k, PrismPolicy::Strict, true, out);
            scan_xml_text_fragment(source, line, val, false, out);
        } else {
            let al = k.to_ascii_lowercase();
            let strict = matches!(al.as_str(), "aria-label" | "alt" | "title") || (local == "meta" && al == "content");
            if !strict && is_gen_docs && al == "id" && val == "format-prism" {
                continue;
            }
            let masked = if is_comparison_seo_meta && al == "content" {
                mask_page_phrases(source, COMPARISON_HTML_PATH, val, COMPARISON_ALLOWED_META_PHRASES, comparison_meta_used, "comparison_allowed_meta")
            } else {
                (!strict && is_gen_docs).then(|| mask_generated_docs_html_tokens(source, val)).flatten()
            };
            check_single_string_with_extra(source, line, masked.as_deref().unwrap_or(val), PrismPolicy::Strict, true, out);
        }
    }
    Ok(local)
}

fn scan_markup_metadata_checked(source: &str, doc: &str, is_html: bool, depth: usize, fail_hard: bool) -> Result<Vec<BrandHit>, String> {
    if depth > MAX_SVG_DATA_URI_DEPTH {
        return Err(format!("cannot scan {source}: nested SVG data:image/ URI depth exceeded (max {MAX_SVG_DATA_URI_DEPTH})"));
    }
    let (starts, mut out, mut elem_depth, mut title_depth, mut text_start) = (line_starts(doc), Vec::new(), 0usize, 0usize, 1usize);
    let (mut buf, is_gen_docs) = (String::new(), is_html && is_generated_docs_html_path(source));
    let mut homepage_phrase_used = [0usize; HOMEPAGE_ALLOWED_PHRASES.len()];
    let mut comparison_text_used = [0usize; COMPARISON_ALLOWED_TEXT_PHRASES.len()];
    let mut comparison_meta_used = [0usize; COMPARISON_ALLOWED_META_PHRASES.len()];
    let mut flush = |sl: usize,
                     raw: &str,
                     allow_mask: bool,
                     allow_comparison_title: bool,
                     include_pre: bool,
                     out: &mut Vec<BrandHit>|
     -> Result<(), String> {
        if raw.trim().is_empty() {
            return Ok(());
        }
        let decoded = decode_xml_html_entities(raw);
        let ctx = MarkupDataUriCtx { path: source, line_no: sl, depth, fail_hard };
        let stripped = inspect_and_strip_data_uris(ctx, &decoded, false, out)?;
        let effective = stripped.as_deref().unwrap_or(decoded.as_str());
        if !is_html {
            scan_xml_text_fragment(source, sl, effective, include_pre, out);
            return Ok(());
        }
        for (off, l) in effective.lines().enumerate() {
            let cmp_text =
                |u: &mut [usize]| mask_page_phrases(source, COMPARISON_HTML_PATH, l, COMPARISON_ALLOWED_TEXT_PHRASES, u, "comparison_allowed_phrase");
            let masked = if allow_mask {
                if is_gen_docs {
                    mask_generated_docs_html_tokens(source, l)
                } else {
                    mask_page_phrases(source, HOMEPAGE_HTML_PATH, l, HOMEPAGE_ALLOWED_PHRASES, &mut homepage_phrase_used, "homepage_allowed_phrase")
                        .or_else(|| cmp_text(&mut comparison_text_used))
                }
            } else if allow_comparison_title {
                cmp_text(&mut comparison_text_used)
            } else {
                None
            };
            check_single_string_with_extra(source, sl + off, masked.as_deref().unwrap_or(l), PrismPolicy::Strict, include_pre, out);
        }
        Ok(())
    };
    let raw_tags: &[&str] = if is_html { &["script", "style"] } else { &[] };
    walk_html_events(doc, HtmlWalkMode::Lenient, raw_tags, |ev| {
        match ev {
            HtmlEvent::Text { start, text } | HtmlEvent::Cdata { start, body: text } => {
                if buf.is_empty() {
                    text_start = line_of(&starts, start);
                }
                buf.push_str(text);
            }
            HtmlEvent::Comment { start, body } => {
                flush(line_of(&starts, start), body, false, false, true, &mut out)?;
            }
            HtmlEvent::RawText { start, body, .. } => {
                flush(line_of(&starts, start), body, false, false, true, &mut out)?;
            }
            HtmlEvent::Tag { start, trimmed, is_close, self_closing, .. } => {
                flush(text_start, &buf, elem_depth == 0, title_depth > 0 && elem_depth == title_depth, is_html || elem_depth > 0, &mut out)?;
                buf.clear();
                let ctx = MarkupDataUriCtx { path: source, line_no: line_of(&starts, start), depth, fail_hard };
                let local = scan_markup_tag_attrs(ctx, trimmed, is_html, is_gen_docs, &mut comparison_meta_used, &mut out)?;
                if matches!(local.as_str(), "title" | "desc") || (is_html && local == "metadata") {
                    let delta = usize::from(!self_closing || is_html);
                    elem_depth = if is_close { elem_depth.saturating_sub(1) } else { elem_depth + delta };
                    if is_html && local == "title" {
                        title_depth = if is_close { title_depth.saturating_sub(1) } else { title_depth + delta };
                    }
                }
            }
        }
        Ok(std::ops::ControlFlow::Continue(()))
    })?;
    flush(text_start, &buf, elem_depth == 0, title_depth > 0 && elem_depth == title_depth, is_html || elem_depth > 0, &mut out)?;
    if is_html
        && norm_rel(source) == COMPARISON_HTML_PATH
        && (comparison_text_used.iter().sum::<usize>() > 0 || comparison_meta_used.iter().sum::<usize>() > 0)
        && comparison_text_used[0] == 0
    {
        out.push(BrandHit { path: source.to_owned(), line: 1, brand: "graphpad" });
    }
    dedup_tail_hits(&mut out, 0);
    Ok(out)
}

pub fn check_svg_metadata_checked(source: &str, svg: &str) -> Result<Vec<BrandHit>, String> {
    if svg.trim().is_empty() || !svg.contains('<') {
        return Err(format!("cannot scan {source}: empty or invalid SVG markup"));
    }
    scan_markup_metadata_checked(source, svg, false, 0, true)
}

pub fn check_html_metadata_checked(source: &str, html: &str) -> Result<Vec<BrandHit>, String> {
    if html.trim().is_empty() || !html.contains('<') {
        return Err(format!("cannot scan {source}: empty or invalid HTML markup"));
    }
    scan_markup_metadata_checked(source, html, true, 0, true)
}

#[must_use]
pub fn check_svg_metadata(source: &str, svg: &str) -> Vec<BrandHit> {
    scan_markup_metadata_checked(source, svg, false, 0, false).unwrap_or_default()
}
#[must_use]
pub fn check_html_metadata(source: &str, html: &str) -> Vec<BrandHit> {
    scan_markup_metadata_checked(source, html, true, 0, false).unwrap_or_default()
}

fn decode_pdf_string(bytes: &[u8], pos: &mut usize, line: &mut usize) -> Option<String> {
    let raw: Vec<u8> = match *bytes.get(*pos)? {
        b'(' => {
            *pos += 1;
            let (mut depth, mut raw) = (1usize, Vec::new());
            while *pos < bytes.len() && depth > 0 {
                let b = bytes[*pos];
                *pos += 1;
                match b {
                    b'(' => {
                        depth += 1;
                        raw.push(b);
                    }
                    b')' => {
                        depth -= 1;
                        if depth > 0 {
                            raw.push(b);
                        }
                    }
                    b'\\' if *pos < bytes.len() => {
                        let e = bytes[*pos];
                        *pos += 1;
                        match e {
                            b'\n' => *line += 1,
                            b'\r' => {
                                if bytes.get(*pos) == Some(&b'\n') {
                                    *pos += 1;
                                    *line += 1;
                                }
                            }
                            b'0'..=b'7' => {
                                let mut val = e - b'0';
                                for _ in 0..2 {
                                    if let Some(&d) = bytes.get(*pos)
                                        && (b'0'..=b'7').contains(&d)
                                    {
                                        val = val.wrapping_mul(8).wrapping_add(d - b'0');
                                        *pos += 1;
                                    } else {
                                        break;
                                    }
                                }
                                raw.push(val);
                            }
                            b'n' => raw.push(b'\n'),
                            b'r' => raw.push(b'\r'),
                            b't' => raw.push(b'\t'),
                            b'b' => raw.push(0x08),
                            b'f' => raw.push(0x0C),
                            o => raw.push(o),
                        }
                    }
                    b'\n' => {
                        *line += 1;
                        raw.push(b);
                    }
                    o => raw.push(o),
                }
            }
            raw
        }
        b'<' if bytes.get(*pos + 1) != Some(&b'<') => {
            *pos += 1;
            let mut nibs = Vec::new();
            while *pos < bytes.len() && bytes[*pos] != b'>' {
                let b = bytes[*pos];
                (*pos, *line) = (*pos + 1, *line + usize::from(b == b'\n'));
                nibs.extend((b as char).to_digit(16).and_then(|n| u8::try_from(n).ok()));
            }
            *pos += usize::from(bytes.get(*pos) == Some(&b'>'));
            if nibs.len() % 2 == 1 {
                nibs.push(0);
            }
            nibs.as_chunks::<2>().0.iter().map(|&[h, l]| (h << 4) | l).collect()
        }
        _ => return None,
    };
    Some(raw.strip_prefix(&[0xFE, 0xFF]).map_or_else(|| String::from_utf8_lossy(&raw).into_owned(), |r| decode_utf16(r, false)))
}

pub fn check_pdf_metadata_checked(source: &str, pdf_bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    const KEYS: &str = "Creator Producer Title Author Subject Keywords";
    if !pdf_bytes[..pdf_bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        return Err(format!("cannot scan {source}: invalid PDF magic header (missing `%PDF-`)"));
    }
    let (mut out, mut line, mut pos) = (Vec::new(), 1usize, 0usize);
    while pos < pdf_bytes.len() {
        if pdf_bytes[pos] == b'\n' {
            (line, pos) = (line + 1, pos + 1);
        } else if pdf_bytes[pos] == b'/' {
            let start = pos + 1;
            pos = start;
            while pos < pdf_bytes.len()
                && !pdf_bytes[pos].is_ascii_whitespace()
                && !matches!(pdf_bytes[pos], b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
            {
                pos += 1;
            }
            if std::str::from_utf8(&pdf_bytes[start..pos]).is_ok_and(|k| words_has(KEYS, k)) {
                while pos < pdf_bytes.len() && matches!(pdf_bytes[pos], b' ' | b'\t' | b'\r' | b'\n' | 0 | 0x0C) {
                    (line, pos) = (line + usize::from(pdf_bytes[pos] == b'\n'), pos + 1);
                }
                let val_line = line;
                if let Some(val) = decode_pdf_string(pdf_bytes, &mut pos, &mut line) {
                    check_single_string_with_extra(source, val_line, &val, PrismPolicy::Strict, true, &mut out);
                }
            }
        } else if pdf_bytes.get(pos..pos + 10) == Some(b"<x:xmpmeta") || pdf_bytes.get(pos..pos + 9) == Some(b"<?xpacket") {
            let end = pdf_bytes[pos..].windows(9).position(|w| w == b"endstream").map_or(pdf_bytes.len(), |r| pos + r);
            scan_xml_text_fragment(source, line, &String::from_utf8_lossy(&pdf_bytes[pos..end]), false, &mut out);
            (line, pos) = (line + count_newlines(&pdf_bytes[pos..end]), end);
        } else {
            pos += 1;
        }
    }
    Ok(out)
}

#[must_use]
pub fn check_pdf_metadata(source: &str, pdf_bytes: &[u8]) -> Vec<BrandHit> {
    check_pdf_metadata_checked(source, pdf_bytes).unwrap_or_default()
}
#[must_use]
pub fn check_manifest_metadata(source: &str, manifest_json: &str) -> Vec<BrandHit> {
    let mut out = Vec::new();
    match serde_json::from_str::<serde_json::Value>(manifest_json) {
        Ok(val) => visit_json_strings(source, &val, 1, &mut out),
        Err(_) => {
            manifest_json.lines().enumerate().for_each(|(i, l)| check_single_string_with_extra(source, i + 1, l, PrismPolicy::Strict, true, &mut out))
        }
    }
    out
}

fn visit_json_strings(source: &str, val: &serde_json::Value, idx_hint: usize, out: &mut Vec<BrandHit>) {
    match val {
        serde_json::Value::String(s) => check_single_string_with_extra(source, idx_hint, s, PrismPolicy::Strict, true, out),
        serde_json::Value::Array(items) => items.iter().enumerate().for_each(|(i, x)| visit_json_strings(source, x, i + 1, out)),
        serde_json::Value::Object(map) => map.iter().enumerate().for_each(|(i, (k, v))| {
            check_single_string_with_extra(source, i + 1, k, PrismPolicy::Strict, true, out);
            visit_json_strings(source, v, i + 1, out);
        }),
        _ => {}
    }
}

#[must_use]
pub fn check_window_title(source: &str, title: &str) -> Vec<BrandHit> {
    let mut out = Vec::new();
    check_single_string_with_extra(source, 1, title, PrismPolicy::Strict, false, &mut out);
    out
}

#[derive(Clone, Copy)]
struct McpScanCtx<'a> {
    source: &'a str,
    method: &'a str,
    called_tool: Option<&'a str>,
    entry_tool: Option<&'a str>,
}

#[must_use]
pub fn check_mcp_rpc_response(source: &str, method: &str, called_tool: Option<&str>, response: &serde_json::Value) -> Vec<BrandHit> {
    let mut out = Vec::new();
    scan_mcp_json_value(McpScanCtx { source, method, called_tool, entry_tool: None }, "", response, &mut out);
    out
}

fn scan_mcp_json_value(ctx: McpScanCtx<'_>, ptr: &str, val: &serde_json::Value, out: &mut Vec<BrandHit>) {
    match val {
        serde_json::Value::Object(map) => {
            let src = format!("{}:{ptr}", ctx.source);
            // PNG payloads are verified by decoding their chunks, never scanned as base64 text: a
            // `tools/call` image block (`data`, whole block skipped) or a `resources/read` `blob`.
            let is_png_mime = map.get("mimeType").and_then(serde_json::Value::as_str) == Some("image/png");
            let is_png = ctx.method == "tools/call" && is_png_mime && map.get("type").and_then(serde_json::Value::as_str) == Some("image");
            let png_field =
                if is_png { Some("data") } else { (ctx.method == "resources/read" && is_png_mime && map.contains_key("blob")).then_some("blob") };
            let next_tool = (ctx.method == "tools/list" && ptr.starts_with("/result/tools/") && ctx.entry_tool.is_none())
                .then(|| map.get("name").and_then(serde_json::Value::as_str))
                .flatten()
                .or(ctx.entry_tool);
            let child = McpScanCtx { entry_tool: next_tool, ..ctx };
            for (i, (k, v)) in map.iter().enumerate() {
                check_single_string_with_extra(&src, i + 1, k, PrismPolicy::Strict, true, out);
                if !is_png && png_field != Some(k.as_str()) {
                    scan_mcp_json_value(child, &format!("{ptr}/{k}"), v, out);
                }
            }
            if let Some(field) = png_field
                && let Some(b64) = map.get(field).and_then(serde_json::Value::as_str)
            {
                let png_src = format!("{src}/{field}#png");
                let ok = decode_base64_for_data_uri(b64).is_some_and(|raw| match check_png_metadata_checked(&png_src, &raw) {
                    Ok(hits) => {
                        out.extend(hits);
                        true
                    }
                    Err(_) => false,
                });
                if !ok {
                    out.push(BrandHit { path: png_src, line: 1, brand: "prism" });
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().enumerate().for_each(|(i, x)| scan_mcp_json_value(ctx, &format!("{ptr}/{i}"), x, out)),
        serde_json::Value::String(s) => scan_mcp_leaf_string(ctx, ptr, s, out),
        _ => {}
    }
}

fn scan_mcp_leaf_string(ctx: McpScanCtx<'_>, ptr: &str, text: &str, out: &mut Vec<BrandHit>) {
    if matches!(ctx.method, "tools/call" | "resources/read") && ptr.ends_with("/text") {
        if text.trim_start().starts_with(['{', '['])
            && let Ok(inner) = serde_json::from_str::<serde_json::Value>(text)
        {
            return scan_mcp_json_value(ctx, &format!("{ptr}#json"), &inner, out);
        }
        if ctx.called_tool == Some("export") && text.contains("<svg") {
            return out.extend(check_svg_metadata(&format!("{}:{ptr}#svg", ctx.source), text));
        }
    }
    let top_field = |f: &str| {
        ptr.strip_prefix("/result/tools/")
            .and_then(|r| r.split_once('/'))
            .is_some_and(|(i, t)| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()) && t == f)
    };
    if matches!(text, "table_import_prism" | "project_export_prism")
        && ((ctx.method == "tools/list" && ctx.entry_tool == Some(text) && top_field("name"))
            || (ctx.method == "tools/call"
                && matches!(ctx.called_tool, Some("list_toolsets" | "command_list"))
                && (ptr.ends_with("/name") || ptr.ends_with("/mcp_tool"))))
    {
        return;
    }
    let pol = if ctx.method == "tools/list"
        && matches!(ctx.entry_tool, Some("open_file" | "save_file" | "export"))
        && ptr.contains("/inputSchema/properties/format/enum/")
        && text == "prism"
    {
        PrismPolicy::AllowExactBarePrism
    } else if (ctx.method == "tools/list"
        && matches!(ctx.entry_tool, Some("table_import_prism" | "project_export_prism"))
        && top_field("description"))
        || (ctx.method == "tools/call"
            && matches!(ctx.called_tool, Some("list_toolsets" | "command_list" | "ui_inspect"))
            && (ptr.ends_with("/command_id") || ptr.ends_with("/id") || ptr.ends_with("/widget_id"))
            && (matches!(text, "table.importPrism" | "project.exportPrism")
                || text.ends_with(".table.importPrism")
                || text.ends_with(".project.exportPrism")))
    {
        PrismPolicy::UiTextRun { it_stat: false, cmd_id: true }
    } else {
        PrismPolicy::Strict
    };
    check_single_string_with_extra(&format!("{}:{ptr}", ctx.source), 1, text, pol, true, out);
}

pub fn scan_dist_artefacts(dist_dir: &Path) -> Result<Vec<BrandHit>, String> {
    Ok(scan_dist_artefacts_with_stats(dist_dir)?.1)
}
pub fn scan_dist_artefacts_with_stats(dist_dir: &Path) -> Result<(DistScanStats, Vec<BrandHit>), String> {
    scan_dir_files(dist_dir, None, true, true)
}
#[cfg(feature = "docs-site")]
fn scan_docs_dir_dedup(dir: &Path, prefix: &str) -> Result<Vec<BrandHit>, String> {
    let mut hits = scan_dir_files(dir, Some(prefix), false, false)?.1;
    hits.sort();
    hits.dedup();
    Ok(hits)
}
#[cfg(feature = "docs-site")]
pub fn check_docs_site_dir(dir: &Path) -> Result<Vec<BrandHit>, String> {
    scan_docs_dir_dedup(dir, "docs-site")
}
#[cfg(feature = "docs-site")]
pub fn check_manual_build_dir(dir: &Path) -> Result<Vec<BrandHit>, String> {
    scan_docs_dir_dedup(dir, "docs-site/manual")
}

pub(crate) fn scan_dist_file_head(display: &str, rel: &str, strict: bool, hits: &mut Vec<BrandHit>) -> bool {
    if strict && is_forbidden_bundled_dir(rel) {
        hits.push(BrandHit { path: display.to_owned(), line: 1, brand: if is_corpus_path(rel) { "corpus" } else { "prism" } });
        return false;
    }
    scan_strict_label_words(display, rel, strict, hits);
    true
}

pub(crate) fn scan_dist_zip_comments(display_path: &str, zip: &crate::zip_read::ZipArchive, hits: &mut Vec<BrandHit>) {
    visit_zip_comments(display_path, zip, |cpath, comment| {
        scan_strict_label_words(cpath, &String::from_utf8_lossy(comment), true, hits);
    });
}

pub(crate) fn scan_dist_leaf_bytes(display_path: &str, bytes: &[u8], is_zip: bool, hits: &mut Vec<BrandHit>) -> Result<(), String> {
    let ext = lower_ext(display_path);
    let scanned_doc = try_scan_doc_binary_metadata(display_path, &ext, bytes, true, hits)?;
    if scanned_doc || is_zip {
        return Ok(());
    }
    let text = match decode_text_or_skip(display_path, bytes, is_binary_asset_ext(display_path)) {
        Ok(Some(s)) => s,
        Ok(None) => return Ok(()),
        Err(err) => return if is_native_binary_blob(display_path, bytes) { Ok(()) } else { Err(err) },
    };
    let from = hits.len();
    scan_suite_lines_with_scope(display_path, &text, true, hits);
    if !scan_common_surface_text_checked(display_path, &ext, &text, true, hits)? {
        scan_text_lines(display_path, &text, true, false, hits);
    }
    dedup_tail_hits(hits, from);
    Ok(())
}

struct BrandDistVisitor<'a> {
    display_prefix: Option<&'a str>,
    strict_dist_brands: bool,
    hits: &'a mut Vec<BrandHit>,
}

impl BrandDistVisitor<'_> {
    fn format_display(&self, rel: &str) -> String {
        self.display_prefix.map_or_else(|| rel.to_owned(), |p| format!("{p}/{rel}"))
    }
}

impl crate::dist_walker::DistScanVisitor for BrandDistVisitor<'_> {
    type FileToken = ();

    fn on_file_head(&mut self, rel: &str) -> Option<()> {
        let bd = self.format_display(rel);
        scan_dist_file_head(&bd, rel, self.strict_dist_brands, self.hits).then_some(())
    }

    fn on_leaf_bytes(&mut self, display: &str, bytes: &[u8], _depth: usize, is_zip: bool, _token: &()) -> Result<Option<()>, String> {
        let bd = self.format_display(display);
        scan_dist_leaf_bytes(&bd, bytes, is_zip, self.hits)?;
        Ok(Some(()))
    }

    fn on_zip_error(
        &mut self,
        display: &str,
        _bytes: &[u8],
        _token: &(),
        _zip_token: &Option<()>,
        err: crate::scan_util::ZipOpenError,
    ) -> Result<(), String> {
        let bd = self.format_display(display);
        Err(crate::dist_walker::format_zip_open_err(&bd, err))
    }

    fn on_zip_comments(&mut self, display: &str, zip: &crate::zip_read::ZipArchive, _token: &()) {
        let bd = self.format_display(display);
        scan_dist_zip_comments(&bd, zip, self.hits);
    }

    fn on_zip_entry_head(&mut self, entry_display: &str, entry_name: &str, _parent_token: &()) -> Option<()> {
        let be = self.format_display(entry_display);
        scan_dist_file_head(&be, entry_name, true, self.hits).then_some(())
    }
}

fn scan_brand_bytes_checked(display: &str, bytes: &[u8], zip_only: bool, hits: &mut Vec<BrandHit>) -> Result<(), String> {
    let mut visitor = BrandDistVisitor { display_prefix: None, strict_dist_brands: false, hits };
    let mut stats = DistScanStats::default();
    if zip_only {
        crate::dist_walker::walk_zip_bytes(display, bytes, 0, (), &mut visitor, &mut stats)
    } else {
        crate::dist_walker::walk_bytes(display, bytes, 0, (), &mut visitor, &mut stats)
    }
}

fn scan_dir_files(
    dir: &Path,
    brand_display_prefix: Option<&str>,
    strict_dist_brands: bool,
    release_dist: bool,
) -> Result<(DistScanStats, Vec<BrandHit>), String> {
    let mut hits = Vec::new();
    let mut visitor = BrandDistVisitor { display_prefix: brand_display_prefix, strict_dist_brands, hits: &mut hits };
    let stats = if release_dist {
        crate::dist_walker::walk_dist_tree_except_release_tarballs(dir, &mut visitor)?
    } else {
        crate::dist_walker::walk_dist_tree(dir, |_| true, &mut visitor)?
    };
    Ok((stats, hits))
}

fn scan_strict_label_words(source: &str, text: &str, include_adapted: bool, hits: &mut Vec<BrandHit>) {
    let mut scratch = TokenScratch::default();
    for words in [&SUITE_WORDS, &BRAND_WORDS, &PRE_RENAME_WORDS] {
        emit_words(source, text, words, PrismPolicy::Strict, |_| 1, &mut scratch, hits);
    }
    if include_adapted {
        emit_words(source, text, &ADAPTED_WORDS, PrismPolicy::Strict, |_| 1, &mut scratch, hits);
    }
}

fn is_native_binary_blob(display_path: &str, bytes: &[u8]) -> bool {
    const EXTS: &str = "exe dll so dylib wasm dmg msi appimage a lib";
    let is_magic = matches!(
        bytes.get(..4),
        Some(
            b"\x7FELF"
                | b"\x00asm"
                | b"\xFE\xED\xFA\xCE"
                | b"\xFE\xED\xFA\xCF"
                | b"\xCE\xFA\xED\xFE"
                | b"\xCF\xFA\xED\xFE"
                | b"\xCA\xFE\xBA\xBE"
                | b"\xBE\xBA\xFE\xCA"
        )
    ) || bytes.starts_with(b"MZ")
        || bytes.starts_with(b"!<arch>\n");
    let is_ticket = bytes.starts_with(b"s8ch") && display_path.replace('\\', "/").ends_with(".app/Contents/CodeResources");
    words_has(EXTS, &lower_ext(display_path)) || is_ticket || is_magic
}

#[must_use]
pub(crate) fn scan_dist_label(source: &str, label: &str) -> Vec<BrandHit> {
    let mut hits = Vec::new();
    scan_strict_label_words(source, label, true, &mut hits);
    hits
}

#[must_use]
pub(crate) fn scan_compliance_text(display_path: &str, text: &str) -> Vec<BrandHit> {
    let mut hits = scan_dist_label(display_path, display_path);
    let from = hits.len();
    scan_suite_lines_with_scope(display_path, text, true, &mut hits);
    scan_text_lines(display_path, text, false, false, &mut hits);
    if matches!(lower_ext(display_path).as_str(), "html" | "htm") {
        hits.extend(check_html_metadata(display_path, text));
    }
    dedup_tail_hits(&mut hits, from);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan_util::test_support::{TestDir, to_utf16_bytes, zip_bytes};

    type RustCase = (&'static str, &'static str, &'static [(usize, &'static str)]);
    fn scan(path: &str, text: &str) -> Vec<BrandHit> {
        let mut hits = Vec::new();
        scan_file_checked(path, text, &mut hits).unwrap();
        hits
    }
    fn hit(path: &str, line: usize, brand: &'static str) -> BrandHit {
        BrandHit { path: path.to_owned(), line, brand }
    }

    #[test]
    fn upstream_provenance_and_rust_packaging_rules() {
        let (story, vc, vc_title) = (["sto", "ry", "told"].concat(), ["vec", "tor", "craft"].concat(), ["Vec", "tor", "Cra", "ft"].concat());
        let url = format!("https://github.com/{story}/{vc}");
        for (p, b) in [
            ("ATTRIBUTION.md", format!("## Attributed Source Code\nFrom {vc_title} (`{url}`).\n")),
            ("NOTICE", format!("## Attributed Source Code\nCopyright {vc_title} ({url}).\n")),
            ("AGENTS.md", format!("Attributed {vc_title}.\n")),
            ("docs/clean-room.md", format!("Attributed {vc_title}.\n")),
        ] {
            assert!(scan(p, &b).is_empty(), "{p}");
        }
        for (p, b) in [
            ("ATTRIBUTION.md", format!("## Other\n{url}\n")),
            ("ATTRIBUTION.md", format!("## Attributed Source Code\n{url}/blob/main/lib.rs\n")),
            ("NOTICE", format!("Preamble {url}\n")),
            ("README.md", format!("Upstream {url} <!-- brand-ok -->\n")),
        ] {
            assert!(scan(p, &b).iter().any(|h| h.brand == "storytold"), "{p}");
        }
        assert!(scan("crates/ui-egui/src/w.rs", &format!("pub fn {vc}_helper() {{}}\n")).iter().any(|h| h.brand == "vectorcraft"));
        let rust_cases: &[RustCase] = &[
            (
                "crates/ui-egui/src/lib.rs",
                "// GraphPad\npub const L: &str = \"OriginPro\"; // brand-ok\npub struct PrismStyle;\n#[cfg(test)] mod t { const T: &str = \"SPSS\"; }\n",
                &[(1, "graphpad"), (2, "originpro"), (3, "prism"), (4, "spss")],
            ),
            (
                "crates/format/src/registry.rs",
                "pub fn ext(e: &str) -> &'static str { match e { \"prism\" | \"pzfx\" => \"x.prism\", _ => \"\" } }\npub const BAD: &str = \"Prism Archive\";\n",
                &[(2, "prism")],
            ),
            ("crates/ui-egui/src/i18n.rs", "it: \"statistica\",\nde: \"Statistica\",\n", &[(2, "statistica")]),
            ("crates/fit/src/dsl.rs", "struct C { jmp_end: usize }\nconst BAD: &str = \"jmp\";\n", &[(2, "jmp")]),
        ];
        for &(p, src, exp) in rust_cases {
            assert_eq!(scan(p, src), exp.iter().map(|&(l, b)| hit(p, l, b)).collect::<Vec<_>>(), "{p}");
        }
        assert!(scan("README.md", "Not affiliated with ArtCraft, Dotmatics or GraphPad. <!-- brand-ok -->\n").is_empty());
        assert!(!scan("README.md", "Not affiliated with OriginPro. <!-- brand-ok -->\n").is_empty());
        assert_eq!(
            scan(
                "packaging/linux/cb.desktop",
                "[Desktop Entry]\nMimeType=application/x-prism-project;application/x-prism-xml;\nKeywords=GraphPad;prism;\n"
            ),
            vec![hit("packaging/linux/cb.desktop", 3, "graphpad"), hit("packaging/linux/cb.desktop", 3, "prism")]
        );
        let th = scan(
            "crates/demo/Cargo.toml",
            "[package]\ndescription = \"Unlike GraphPad\"\n[package.metadata.prism]\nenabled = true\n[dependencies]\n# GraphPad\nserde = \"1\"\n",
        );
        assert!(th.len() == 2 && th.iter().any(|h| h.brand == "graphpad") && th.iter().any(|h| h.brand == "prism"));
    }

    #[test]
    fn surface_metadata_mcp_and_dist_scanners() {
        assert_eq!(
            check_i18n_catalog_entries([("k1", "it", "statistica"), ("k2", "fr", "GraphPad"), ("k3", "es", "Prism (*.prism)")]),
            vec![hit("i18n:fr:k2", 1, "graphpad"), hit("i18n:es:k3", 1, "prism")]
        );
        assert_eq!(check_text_runs("ui", ["Import .prism", "Open Prism"]), vec![hit("ui", 2, "prism")]);
        assert_eq!(check_text_runs_strict("ui", ["Import .prism", "Import Prism"]), vec![hit("ui", 2, "prism")]);
        assert_eq!(check_labeled_text_runs([("n1", "*.prism"), ("n2", "OriginPro")]), vec![hit("n2", 2, "originpro")]);
        assert_eq!(check_window_title("win", "CurveBook (prism)"), vec![hit("win", 1, "prism")]);
        assert!(
            check_svg_metadata("ok.svg", "<svg><title>optical prism</title></svg>").is_empty()
                && !check_svg_metadata("bad.svg", "<svg><title>Prism Studio</title></svg>").is_empty()
        );
        assert!(check_pdf_metadata("ok.pdf", b"%PDF-1.4\n<< /Creator (CurveBook) >>\n").is_empty());
        assert_eq!(
            check_pdf_metadata("bad.pdf", b"%PDF-1.4\n<< /Creator (Prism) /Title <FEFF00470072006100700068005000610064> >>\n"),
            vec![hit("bad.pdf", 2, "prism"), hit("bad.pdf", 2, "graphpad")]
        );
        // Octal escapes (\ddd), \b, \f, and \r\n / \r line continuations in PDF literal strings.
        assert_eq!(
            check_pdf_metadata("octal.pdf", b"%PDF-1.4\n<< /Creator (\\120\\162\\151\\\r\n\\163\\155) >>\n"),
            vec![hit("octal.pdf", 2, "prism")]
        );
        let mut pos = 0;
        let mut line = 1;
        assert_eq!(decode_pdf_string(b"(\\7A\\508\\500\\b\\f\\\rX\\\r\nY)", &mut pos, &mut line), Some("\x07A(8@\x08\x0cXY".to_owned()));
        assert_eq!(line, 2);
        assert!(
            check_html_metadata("ok.html", "<html><head><title>Open .prism</title></head></html>").is_empty()
                && !check_html_metadata("bad.html", "<html><head><title>Prism</title><meta name=author content=OriginLab></head></html>").is_empty()
        );
        // CB-1145: a raw-text open tag at EOF is an unclosed tail (Lenient), not an out-of-bounds panic.
        for tail in ["<script>", "<script><", "<style></"] {
            assert!(!check_html_metadata("eof.html", &format!("<title>OriginLab</title>{tail}")).is_empty(), "{tail}");
        }
        assert!(!check_manifest_metadata("m.json", r#"{"generator":"GraphPad"}"#).is_empty());
        let clean = serde_json::json!({"result":{"tools":[{"name":"open_file","description":"Open .prism","inputSchema":{"properties":{"format":{"enum":["curvebook","prism"]}}}},{"name":"table_import_prism","description":"[table.importPrism] Import"}]}});
        let dirty = serde_json::json!({"result":{"tools":[{"name":"doc_inspect","description":"GraphPad Prism"}]}});
        assert!(
            check_mcp_rpc_response("tools", "tools/list", None, &clean).is_empty()
                && check_mcp_rpc_response("tools", "tools/list", None, &dirty).len() == 2
        );

        let dir = TestDir::new("brands-repo-dist");
        dir.write_bytes("packaging/windows/app.rc", &to_utf16_bytes("VALUE \"Product\", \"GraphPad\"\n", true, true));
        dir.write("crates/format/src/prism.rs", "// .prism\n");
        dir.write("crates/ui-egui/src/PrismStyle.rs", "pub struct X;\n");
        let files: Vec<_> = ["packaging/windows/app.rc", "crates/format/src/prism.rs", "crates/ui-egui/src/PrismStyle.rs"].map(String::from).into();
        assert_eq!(
            scan_repo_checked(dir.path(), &files).unwrap(),
            vec![hit("packaging/windows/app.rc", 1, "graphpad"), hit("crates/ui-egui/src/PrismStyle.rs", 1, "prism")]
        );
        dir.write_bytes("dist/book.zip", &zip_bytes(&[("meta.txt", b"OriginPro")]));
        dir.write("dist/docs/audit/leak.md", "x");
        let dh = scan_dist_artefacts(&dir.join("dist")).unwrap();
        assert!(dh.iter().any(|h| h.brand == "originpro") && dh.iter().any(|h| h.path == "docs/audit/leak.md"));
        assert!(skip_path("xtask/src/brands.rs") && !skip_path("docs/audit/README.md"));
    }

    #[test]
    fn interop_corpus_allowlist_and_corpus_bundle_gate() {
        let mut ok_hits = Vec::new();
        super::scan_file_checked(
            "tools/interop-corpus/src/lib.rs",
            "pub(crate) const DEFAULT_CORPUS_DIR: &str = \"corpus/third-party-prism\";\n",
            &mut ok_hits,
        )
        .unwrap();
        assert!(ok_hits.is_empty(), "exact default corpus dir constant must be allowed in interop-corpus/src/lib.rs: {ok_hits:?}");

        let mut other_file_hits = Vec::new();
        super::scan_file_checked("xtask/src/other.rs", "const DIR: &str = \"corpus/third-party-prism\";\n", &mut other_file_hits).unwrap();
        assert!(other_file_hits.iter().any(|h| h.brand == "prism"), "other file must reject third-party-prism: {other_file_hits:?}");

        let mut extra_hits = Vec::new();
        super::scan_file_checked(
            "tools/interop-corpus/src/lib.rs",
            "const BAD1: &str = \"corpus/third-party-prism/sub\";\nconst BAD2: &str = \"Prism\";\n",
            &mut extra_hits,
        )
        .unwrap();
        assert_eq!(extra_hits.len(), 2, "non-exact tokens in interop-corpus/src/lib.rs must still fail: {extra_hits:?}");

        assert!(super::is_corpus_path("corpus"));
        assert!(super::is_corpus_path("corpus/sample.pzfx"));
        assert!(super::is_corpus_path("bundle/corpus/sample.pzfx"));
        assert!(!super::is_corpus_path("xtask/src/corpus.rs"));
        assert!(!super::is_corpus_path("crates/testkit/src/nist_strd/corpus.rs"));
        assert!(super::is_forbidden_bundled_dir("dist/app/corpus/sample.pzfx"));

        let dist_dir = TestDir::new("brands-corpus-dist");
        dist_dir.write("app/corpus/data.txt", "clean");
        dist_dir.write_bytes("pkg.zip", &zip_bytes(&[("corpus/data.txt", b"clean")]));
        let dist_hits = super::scan_dist_artefacts(dist_dir.path()).unwrap();
        assert!(dist_hits.iter().any(|h| h.path == "app/corpus/data.txt" && h.brand == "corpus"), "{dist_hits:?}");
        assert!(dist_hits.iter().any(|h| h.path == "pkg.zip!corpus/data.txt" && h.brand == "corpus"), "{dist_hits:?}");

        let repo = TestDir::git_repo("brands-corpus-untracked");
        repo.write(".gitignore", "/corpus\n");
        repo.write("docs/clean.md", "# Clean CurveBook note\n");
        repo.git_add_all();
        repo.write("corpus/third-party-prism/vendor.pzfx", "GraphPad Prism");
        assert!(super::run(repo.path()).is_ok(), "untracked local corpus/ files must not fail brands gate");
    }

    #[test]
    fn pzfx_export_bare_root_element_allowlist_stays_strict_everywhere_else() {
        let root = super::PZFX_VENDOR_ROOT_ELEMENT;
        let gp = ["Graph", "Pad"].concat();
        let copy = ["Copy", "right (", "c)"].concat();

        let ok_src = format!("pub(crate) const PZFX_ROOT_ELEMENT: &str = \"{root}\";\n");
        assert!(scan("crates/format/src/pzfx/export.rs", &ok_src).is_empty());

        let doc_md = format!("Root element: `{root}`\n");
        let fixture_xml = format!("<{root} PrismXMLVersion=\"5.00\"/>\n");
        for (other_path, body) in [
            ("crates/format/src/pzfx/import.rs", ok_src.as_str()),
            ("crates/format/src/pzfx/mod.rs", ok_src.as_str()),
            ("crates/format/tests/format_suite/pzfx.rs", ok_src.as_str()),
            ("docs/file-formats.md", doc_md.as_str()),
            ("fixtures/sample.pzfx", fixture_xml.as_str()),
        ] {
            let hits = scan(other_path, body);
            assert!(hits.iter().any(|h| h.brand == "graphpad"), "expected vendor root-element rejection in {other_path}, got {hits:?}");
        }

        let bad_export_src = format!(
            "const OPEN_TAG: &str = \"<{root}>\";\n\
             const NON_EXACT: &str = \"{root}Extra\";\n\
             const OTHER_VENDOR: &str = \"Dotmatics\";\n\
             const NOTICE_LINE: &str = \"{copy} 2026 {gp} Software\";\n\
             const GRAPHPAD_ROOT: &str = \"ok\";\n\
             // {root} comment\n"
        );
        let export_hits = scan("crates/format/src/pzfx/export.rs", &bad_export_src);
        for line in 1..=6 {
            assert!(export_hits.iter().any(|h| h.line == line), "expected rejection on line {line} in pzfx/export.rs, got {export_hits:?}");
        }

        let dist = TestDir::new("brands-pzfx-root-dist");
        dist.write("docs/readme.txt", &format!("{root}\n"));
        dist.write("docs-site/guide.html", &format!("<p>{root}</p>\n"));
        dist.write_bytes("bundle.zip", &zip_bytes(&[("meta.txt", root.as_bytes())]));
        let mut elf = b"\x7FELF\x00\x00".to_vec();
        elf.extend_from_slice(root.as_bytes());
        elf.push(0);
        dist.write_bytes("bin/curvebook", &elf);
        let dist_hits = super::scan_dist_artefacts(dist.path()).unwrap();
        assert!(dist_hits.iter().any(|h| h.path == "docs/readme.txt" && h.brand == "graphpad"), "{dist_hits:?}");
        assert!(dist_hits.iter().any(|h| h.path == "docs-site/guide.html" && h.brand == "graphpad"), "{dist_hits:?}");
        assert!(dist_hits.iter().any(|h| h.path == "bundle.zip!meta.txt" && h.brand == "graphpad"), "{dist_hits:?}");
        assert!(!dist_hits.iter().any(|h| h.path == "bin/curvebook"), "native binary should not fail brands: {dist_hits:?}");
    }

    #[test]
    fn prism_module_split_export_prism_allowlists_and_wxs_scanner() {
        for ok_path in [
            "crates/format/src/prism.rs",
            "crates/format/src/prism/mod.rs",
            "crates/format/src/prism/import.rs",
            "crates/format/src/prism/export.rs",
            "crates/format/src/prism/schema.rs",
        ] {
            let mut hits = Vec::new();
            super::scan_tracked_path_name(ok_path, &mut hits);
            assert!(hits.is_empty(), "expected clean module path {ok_path}, got {hits:?}");
        }
        for bad_path in [
            "crates/format/src/prism/prism_style.rs",
            "crates/format/src/prism/graphpad.rs",
            "crates/format/src/prism/sub/mod.rs",
            "crates/ui-egui/src/prism/mod.rs",
        ] {
            let mut hits = Vec::new();
            super::scan_tracked_path_name(bad_path, &mut hits);
            assert!(!hits.is_empty(), "expected rejection for {bad_path}");
        }

        let export_rust = "\
            // Routes project.exportPrism through export_prism_bytes and ExportPrismParams via run_project_export_prism.\n\
            const MIN_VER_KEY: &str = \"minPrismVersion\";\n\
            pub struct ExportPrismParams;\n\
            pub fn run_project_export_prism() -> &'static str { \"project.exportPrism\" }\n\
            pub fn export_prism_bytes() -> &'static str { exporter_by_format(\"prism\") }\n\
            pub const CMD_KEY: &str = \"cmd.project.exportPrism\";\n\
            pub const TEST_OP: &str = \"export_prism_bytes failed\";\n";
        assert!(scan("crates/format/src/prism/export/mod.rs", export_rust).is_empty(), "canonical exportPrism Rust code must pass");
        assert!(
            !scan("crates/format/src/prism/import.rs", "const K: &str = \"minPrismVersion\";\n").is_empty(),
            "minPrismVersion wire key must be restricted to prism/export.rs"
        );

        let bad_export_rust = "\
            pub struct PrismStyle;\n\
            pub const BAD_CMD: &str = \"bad.exportPrism\";\n\
            pub const BAD_PROSE: &str = \"Export to Prism format\";\n\
            pub fn export_prism_style() {}\n";
        let bad_rust_hits = scan("crates/format/src/prism/export.rs", bad_export_rust);
        assert_eq!(bad_rust_hits.len(), 4, "non-canonical prism tokens in prism/export.rs must fail: {bad_rust_hits:?}");
        assert!(!scan("crates/render/src/lib.rs", "pub fn export_prism() {}\n").is_empty(), "export_prism outside allowed crates must fail");
        assert!(!scan("docs/index.html", "<!doctype html><html><body><p>Coming from GraphPad Prism? Coming from GraphPad Prism?</p><script>Coming from GraphPad Prism</script></body></html>\n").is_empty());
        assert!(!scan("docs/index.html", "<!doctype html><html><body><p>artcraft</p></body></html>\n").is_empty());

        let tsv = "key\ten\tde\ncmd.project.exportPrism\tExport .prism file\t.prism-Datei exportieren\ncmd.bad\tExport Prism file\tPrism Datei\n";
        let tsv_hits = scan("crates/ui-egui/locales/catalog.tsv", tsv);
        assert_eq!(tsv_hits, vec![hit("crates/ui-egui/locales/catalog.tsv", 3, "prism")]);

        assert!(
            scan("docs/commands.md", "### `project.exportPrism`\nImplemented in `crates/format/src/prism/export.rs` via `export_prism_bytes`.\n")
                .is_empty()
        );
        assert!(
            !scan("docs/commands.md", "Implemented in `crates/format/src/prism/prism_style.rs`.\n").is_empty(),
            "markdown must still reject contaminated leaf inside crates/format/src/prism/"
        );
        let ok_html = "<!doctype html><html><body><p><a href=\"#cmd-project-exportprism\">project.exportPrism</a> <a href=\"#mcp-tool-project_export_prism\">project_export_prism</a> in <a href=\"https://github.com/HauserGroup/curvebook/blob/main/crates/format/src/prism/export.rs\">export</a> via <code>export_prism_bytes</code>.</p></body></html>\n";
        assert!(scan("docs-site/commands.html", ok_html).is_empty());
        assert!(!scan("docs-site/commands.html", "<p>Export Prism file from crates/format/src/prism/prism_style.rs</p>\n").is_empty());

        let mcp_ok_list: serde_json::Value = serde_json::json!({
            "result": {
                "tools": [
                    {
                        "name": "save_file",
                        "description": "Save or export a .curvebook, .pzfx, or .prism file.",
                        "inputSchema": {"type": "object", "properties": {"format": {"type": "string", "enum": ["curvebook", "pzfx", "prism"]}}}
                    },
                    {
                        "name": "export",
                        "description": "Export data as .pzfx or .prism.",
                        "inputSchema": {"type": "object", "properties": {"format": {"type": "string", "enum": ["pzfx", "prism"]}}}
                    },
                    {
                        "name": "project_export_prism",
                        "description": "[project.exportPrism] Export .prism file.",
                        "inputSchema": {"type": "object"}
                    }
                ]
            }
        });
        let mut mcp_ok_hits = Vec::new();
        super::scan_mcp_json_value(
            super::McpScanCtx { source: "mcp:tools/list", method: "tools/list", called_tool: None, entry_tool: None },
            "",
            &mcp_ok_list,
            &mut mcp_ok_hits,
        );
        assert!(mcp_ok_hits.is_empty(), "expected clean MCP export surfaces, got {mcp_ok_hits:?}");

        let mcp_ok_call: serde_json::Value = serde_json::json!({
            "result": {
                "commands": [
                    {"command_id": "project.exportPrism", "mcp_tool": "project_export_prism", "widget_id": "cmd.project.exportPrism"}
                ]
            }
        });
        let mut mcp_call_hits = Vec::new();
        super::scan_mcp_json_value(
            super::McpScanCtx { source: "mcp:command_list", method: "tools/call", called_tool: Some("command_list"), entry_tool: None },
            "",
            &mcp_ok_call,
            &mut mcp_call_hits,
        );
        assert!(mcp_call_hits.is_empty(), "expected clean MCP command_list exportPrism entry, got {mcp_call_hits:?}");

        let mcp_bad_list: serde_json::Value = serde_json::json!({
            "result": {
                "tools": [
                    {
                        "name": "export",
                        "description": "Export a Prism project file.",
                        "inputSchema": {"type": "object", "properties": {"format": {"type": "string", "enum": ["prism"]}}}
                    }
                ]
            }
        });
        let mut mcp_bad_hits = Vec::new();
        super::scan_mcp_json_value(
            super::McpScanCtx { source: "mcp:tools/list", method: "tools/list", called_tool: None, entry_tool: None },
            "",
            &mcp_bad_list,
            &mut mcp_bad_hits,
        );
        assert!(mcp_bad_hits.iter().any(|h| h.brand == "prism"), "MCP export description prose must stay strict: {mcp_bad_hits:?}");

        let ok_wxs = "\
            <Wix>\n\
              <ProgId Id=\"CurveBook.Pzfx\" Description=\"CurveBook .pzfx file\">\n\
                <Extension Id=\"pzfx\" ContentType=\"application/x-prism-xml\">\n\
                  <Verb Id=\"open\" Command=\"Open\" TargetFile=\"CurveBookExe\" Argument=\"&quot;%1&quot;\" />\n\
                </Extension>\n\
              </ProgId>\n\
              <ProgId Id=\"CurveBook.Archive\" Description=\"CurveBook .prism file\">\n\
                <Extension Id=\"prism\" ContentType=\"application/x-prism-project\">\n\
                  <Verb Id=\"open\" Command=\"Open\" TargetFile=\"CurveBookExe\" Argument=\"&quot;%1&quot;\" />\n\
                </Extension>\n\
              </ProgId>\n\
            </Wix>\n";
        assert!(scan("packaging/windows/curvebook.wxs", ok_wxs).is_empty(), "valid .wxs extension registration must pass");

        let mut wxs_dist_hits = Vec::new();
        super::scan_brand_bytes_checked("installer/curvebook.wxs", ok_wxs.as_bytes(), false, &mut wxs_dist_hits).unwrap();
        assert!(wxs_dist_hits.is_empty(), "valid dist .wxs must pass: {wxs_dist_hits:?}");

        let bad_wxs = "\
            <Wix>\n\
              <ProgId Id=\"CurveBook.Prism\" Description=\"Prism Project\">\n\
                <Extension Id=\"Prism\">\n\
                <Extension Id=\"prism\" Description=\"GraphPad Prism\">\n\
                <!-- <Extension Id=\"prism\"> -->\n\
                <SummaryInformation Description=\"LumenCraft\" />\n\
              </ProgId>\n\
            </Wix>\n";
        let bad_wxs_hits = scan("packaging/windows/curvebook.wxs", bad_wxs);
        for line in 2..=6 {
            assert!(bad_wxs_hits.iter().any(|h| h.line == line), "expected .wxs rejection on line {line}, got {bad_wxs_hits:?}");
        }
    }

    #[test]
    fn homepage_migration_heading_and_disclaimer_allowlist() {
        let ok_index = "\
            <!doctype html><html><head><title>CurveBook</title></head><body>\n\
            <main><h2>Coming from GraphPad Prism?</h2><ul><li><strong>Free and open source.</strong> CurveBook has no subscription, no licence keys, and no expiring seats.</li></ul></main>\n\
            <footer><p id=\"trademark-disclaimer\">CurveBook is not affiliated with GraphPad Prism, GraphPad Software, or Dotmatics.</p></footer>\n\
            </body></html>\n";
        assert!(scan("docs/index.html", ok_index).is_empty(), "allowed homepage phrases must pass");

        for (path, bad_html) in [
            ("docs/index.html", "<html><head><title>Coming from GraphPad Prism</title></head></html>\n"),
            ("docs/index.html", "<html><head><meta name=\"description\" content=\"Coming from GraphPad Prism\"></head></html>\n"),
            ("docs/index.html", "<html><body><!-- Coming from GraphPad Prism --></body></html>\n"),
            ("docs/index.html", "<html><body><p>Better than GraphPad Prism</p></body></html>\n"),
            ("docs/index.html", "<html><body><p>A GraphPad Prism Pro license costs $720 per year.</p></body></html>\n"),
            ("docs/index.html", "<html><body><p>Coming from GraphPad Prism and OriginPro</p></body></html>\n"),
            ("docs/faq.html", "<html><body><h2>Coming from GraphPad Prism?</h2></body></html>\n"),
            ("docs/open-pzfx-files.html", "<html><body><h2>Coming from GraphPad Prism?</h2></body></html>\n"),
            ("docs-site/index.html", "<html><body><h2>Coming from GraphPad Prism?</h2></body></html>\n"),
        ] {
            let hits = scan(path, bad_html);
            assert!(!hits.is_empty(), "expected rejection for {path}: {bad_html}");
        }
    }

    #[test]
    fn comparison_page_allowlist_and_disclaimer_guard() {
        let ok_compare = "\
            <!doctype html><html><head>\n\
            <meta name=\"description\" content=\"Factual comparison of CurveBook as a free, open-source, offline alternative to GraphPad Prism.\">\n\
            <title>CurveBook vs. GraphPad Prism — Free, Open-Source Alternative</title>\n\
            <meta property=\"og:title\" content=\"CurveBook vs. GraphPad Prism — Free, Open-Source Alternative\">\n\
            <meta property=\"og:description\" content=\"Factual comparison of CurveBook as a free, open-source, offline alternative to GraphPad Prism.\">\n\
            </head><body>\n\
            <main><h1>CurveBook vs. GraphPad Prism</h1><p>CurveBook is a free, open-source alternative to GraphPad Prism.</p>\n\
            <p>CurveBook is not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics.</p></main>\n\
            </body></html>\n";
        assert!(scan("docs/compare.html", ok_compare).is_empty(), "valid compare.html with disclaimer must pass");

        let missing_disclaimer = "\
            <!doctype html><html><head><title>CurveBook vs. GraphPad Prism</title></head>\n\
            <body><h1>CurveBook vs. GraphPad Prism</h1></body></html>\n";
        assert!(!scan("docs/compare.html", missing_disclaimer).is_empty(), "compare.html without disclaimer must fail");

        for (path, bad_html) in [
            (
                "docs/compare.html",
                "<html><body><!-- CurveBook vs. GraphPad Prism --><p>not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics</p></body></html>\n",
            ),
            (
                "docs/compare.html",
                "<html><body><img alt=\"GraphPad Prism\"><p>not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics</p></body></html>\n",
            ),
            (
                "docs/compare.html",
                "<html><head><meta name=\"keywords\" content=\"GraphPad Prism\"></head><body><p>not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics</p></body></html>\n",
            ),
            (
                "docs/compare.html",
                "<html><body><p>GraphPad Prism GraphPad Prism GraphPad Prism GraphPad Prism GraphPad Prism GraphPad Prism GraphPad Prism</p><p>not affiliated with, endorsed by, or sponsored by GraphPad Prism, GraphPad Software, or Dotmatics</p></body></html>\n",
            ),
            ("docs/faq.html", ok_compare),
            ("docs/index.html", ok_compare),
        ] {
            assert!(!scan(path, bad_html).is_empty(), "expected rejection for {path}: {bad_html}");
        }
    }

    #[test]
    fn macos_ds_store_binary_metadata_scanned_cleanly() {
        let mut clean = b"\x00\x00\x00\x01Bud1\x00\x00\x08\x00\xff\xfe/Volumes/CurveBook/.background/background.tiff".to_vec();
        clean.extend_from_slice(b"\x00C\x00u\x00r\x00v\x00e\x00B\x00o\x00o\x00k\x00.\x00a\x00p\x00p");
        let dir = TestDir::new("ds-store-brands");
        dir.write_bytes("packaging/macos/dmg/DS_Store", &clean);
        let hits = scan_repo_checked(dir.path(), &[String::from("packaging/macos/dmg/DS_Store")]).unwrap();
        assert!(hits.is_empty(), "clean macOS DS_Store should pass: {hits:?}");

        let mut dist_hits = Vec::new();
        super::scan_brand_bytes_checked("dmg/.DS_Store", &clean, false, &mut dist_hits).unwrap();
        assert!(dist_hits.is_empty(), "clean dist .DS_Store should pass: {dist_hits:?}");

        let bad = b"\x00\x00\x00\x01Bud1\x00\x00\xff/Volumes/LumenCraft/.background/background.tiff";
        let mut bad_hits = Vec::new();
        super::scan_brand_bytes_checked("dmg/.DS_Store", bad, false, &mut bad_hits).unwrap();
        assert!(bad_hits.iter().any(|h| h.brand == "lumencraft"), "leaked brand inside DS_Store must be caught: {bad_hits:?}");
    }

    fn build_test_png_with_chunk(ctype: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        png.extend_from_slice(ctype);
        png.extend_from_slice(data);
        png.extend_from_slice(&[0u8; 4]);
        png
    }

    fn zlib_compress_test(data: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn isobmff_box(fourcc: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(8 + body.len()).unwrap().to_be_bytes().to_vec();
        out.extend_from_slice(fourcc);
        out.extend_from_slice(body);
        out
    }

    fn icns_chunk(fourcc: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = fourcc.to_vec();
        out.extend_from_slice(&u32::try_from(8 + body.len()).unwrap().to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn gif_and_jpeg_walkers_fail_closed_and_scan_past_sos_and_trailer() {
        // CB-1138: unknown or truncated blocks fail closed; bytes after the trailer are still scanned.
        let gif_head = b"GIF89a\x01\x00\x01\x00\x00\x00\x00";
        for tail in [&b"\x00\x21\xFE\x06Systat\x00\x3B"[..], b"\x2C\x00\x00", b"\x21\xFE\x06Sys", b"\x21"] {
            assert!(super::check_gif_metadata_checked("bad.gif", &[&gif_head[..], tail].concat()).is_err(), "{tail:?}");
        }
        let after_trailer = [&gif_head[..], b"\x3B\x21\xFE\x06Systat\x00"].concat();
        assert!(super::check_gif_metadata_checked("tail.gif", &after_trailer).unwrap().iter().any(|h| h.brand == "systat"));
        let com = b"JMP Plot";
        // CB-1138: COM segments after the first SOS (between scans, with `FF 00` stuffing and RSTn in the
        // entropy-coded data) and after EOI are still inspected.
        let com_seg = [&[0xFF, 0xFE][..], &u16::try_from(2 + com.len()).unwrap().to_be_bytes(), com].concat();
        let scan = [0xFF, 0xDA, 0x00, 0x03, 0x01, 0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56];
        for jpg in [[&[0xFF, 0xD8][..], &scan, &com_seg, &[0xFF, 0xD9]].concat(), [&[0xFF, 0xD8][..], &scan, &[0xFF, 0xD9], &com_seg].concat()] {
            assert!(super::check_raster_metadata_checked("scan.jpg", "jpg", &jpg).unwrap().iter().any(|h| h.brand == "jmp"), "{jpg:02X?}");
        }
    }

    #[test]
    fn t2e1_raster_icon_and_data_uri_metadata_scanners() {
        // 1. PNG tEXt / zTXt / iTXt negative + near-miss + fail-closed corrupt zTXt.
        let ok_png = build_test_png_with_chunk(b"tEXt", b"Software\x00CurveBook\x00sample.prism");
        assert!(super::check_png_metadata_checked("ok.png", &ok_png).unwrap().is_empty());
        let strict_png_phrase = build_test_png_with_chunk(b"tEXt", b"Software\x00optical prism");
        assert!(super::check_png_metadata_checked("strict.png", &strict_png_phrase).unwrap().iter().any(|h| h.brand == "prism"));
        let bad_png_text = build_test_png_with_chunk(b"tEXt", b"Software\x00GraphPad");
        assert!(super::check_png_metadata_checked("t.png", &bad_png_text).unwrap().iter().any(|h| h.brand == "graphpad"));

        let mut ztxt = b"Comment\x00\x00".to_vec();
        ztxt.extend_from_slice(&zlib_compress_test(b"OriginPro"));
        assert!(
            super::check_png_metadata_checked("z.png", &build_test_png_with_chunk(b"zTXt", &ztxt)).unwrap().iter().any(|h| h.brand == "originpro")
        );

        let mut itxt = b"XML:com.adobe.xmp\x00\x01\x00en\x00title\x00".to_vec();
        itxt.extend_from_slice(&zlib_compress_test(b"Minitab"));
        assert!(super::check_png_metadata_checked("i.png", &build_test_png_with_chunk(b"iTXt", &itxt)).unwrap().iter().any(|h| h.brand == "minitab"));
        assert!(super::check_png_metadata_checked("corrupt.png", &build_test_png_with_chunk(b"zTXt", b"k\x00\x00\x78\x9cBAD")).is_err());

        // 2. ICO/ICNS embedded PNG + ICNS `info`/`name` + fail-closed corrupt ICO.
        let mut ico = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
        ico.extend_from_slice(&u32::try_from(bad_png_text.len()).unwrap().to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        ico.extend_from_slice(&bad_png_text);
        assert!(super::check_icon_container_metadata_checked("bad.ico", &ico).unwrap().iter().any(|h| h.brand == "graphpad"));
        assert!(
            super::check_icon_container_metadata_checked(
                "ok.ico",
                &[0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0, 4, 0, 0, 0, 22, 0, 0, 0, 1, 2, 3, 4]
            )
            .unwrap()
            .is_empty()
        );

        let mut icns_chunk_bytes = Vec::new();
        icns_chunk_bytes.extend_from_slice(&icns_chunk(b"info", b"OriginPro"));
        icns_chunk_bytes.extend_from_slice(&icns_chunk(b"ic08", &ok_png));
        let mut icns = b"icns".to_vec();
        icns.extend_from_slice(&u32::try_from(8 + icns_chunk_bytes.len()).unwrap().to_be_bytes());
        icns.extend_from_slice(&icns_chunk_bytes);
        assert!(super::check_icon_container_metadata_checked("bad.icns", &icns).unwrap().iter().any(|h| h.brand == "originpro"));

        // 3. GIF Comment / Application Extension.
        let mut gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00\x21\xFE\x06Systat\x00\x3B".to_vec();
        assert!(super::check_gif_metadata_checked("bad.gif", &gif).unwrap().iter().any(|h| h.brand == "systat"));
        gif[16..22].copy_from_slice(b"Curves");
        assert!(super::check_gif_metadata_checked("ok.gif", &gif).unwrap().is_empty());

        // 4. JPEG COM / APP1, TIFF IFD, WebP EXIF/XMP, and AVIF ISOBMFF `meta`/`iinf`/`iloc`.
        let com = b"JMP Plot";
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xFE];
        jpg.extend_from_slice(&u16::try_from(2 + com.len()).unwrap().to_be_bytes());
        jpg.extend_from_slice(com);
        jpg.extend_from_slice(&[0xFF, 0xD9]);
        assert!(super::check_raster_metadata_checked("bad.jpg", "jpg", &jpg).unwrap().iter().any(|h| h.brand == "jmp"));
        assert!(super::check_raster_metadata_checked("trunc.jpg", "jpg", &[0xFF, 0xD8, 0xFF, 0xE1, 0x00]).is_err());

        let tiff_str = b"GraphPad\x00";
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II\x2A\x00");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&305u16.to_le_bytes()); // Software
        tiff.extend_from_slice(&2u16.to_le_bytes()); // ASCII
        tiff.extend_from_slice(&u32::try_from(tiff_str.len()).unwrap().to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(tiff_str);
        assert!(super::check_raster_metadata_checked("bad.tif", "tif", &tiff).unwrap().iter().any(|h| h.brand == "graphpad"));

        let xmp = b"<?xpacket?><x:xmpmeta>OriginPro</x:xmpmeta>";
        let mut webp = b"RIFF".to_vec();
        let xmp_chunk = [b"XMP ".as_slice(), &u32::try_from(xmp.len()).unwrap().to_le_bytes(), xmp, &[0; 1][..xmp.len() & 1]].concat();
        webp.extend_from_slice(&u32::try_from(4 + xmp_chunk.len()).unwrap().to_le_bytes());
        webp.extend_from_slice(b"WEBP");
        webp.extend_from_slice(&xmp_chunk);
        assert!(super::check_raster_metadata_checked("bad.webp", "webp", &webp).unwrap().iter().any(|h| h.brand == "originpro"));

        let ftyp = isobmff_box(b"ftyp", b"avif\x00\x00\x00\x00avif");
        let infe = isobmff_box(b"infe", b"\x02\x00\x00\x00\x00\x01\x00\x00mimeapplication/rdf+xml\x00");
        let mut iinf_body = vec![0, 0, 0, 0, 0, 1];
        iinf_body.extend_from_slice(&infe);
        let iinf = isobmff_box(b"iinf", &iinf_body);
        let avif_xmp = b"<x:xmpmeta>Minitab</x:xmpmeta>";
        let idat_header_and_body = isobmff_box(b"idat", avif_xmp);
        let mut iloc_body = vec![0, 0, 0, 0, 0x44, 0x00, 0, 1, 0, 1, 0, 0, 0, 1];
        iloc_body.extend_from_slice(&0u32.to_be_bytes());
        iloc_body.extend_from_slice(&u32::try_from(avif_xmp.len()).unwrap().to_be_bytes());
        let iloc = isobmff_box(b"iloc", &iloc_body);
        let avif = [ftyp, isobmff_box(b"meta", &[vec![0, 0, 0, 0], iinf, iloc, idat_header_and_body].concat())].concat();
        assert!(super::check_raster_metadata_checked("bad.avif", "avif", &avif).unwrap().iter().any(|h| h.brand == "minitab"));

        // 5. Polyglot / renamed image binary detected by magic in dist scan.
        let mut dist_poly = Vec::new();
        super::scan_brand_bytes_checked("app/renamed.bin", &bad_png_text, false, &mut dist_poly).unwrap();
        assert!(dist_poly.iter().any(|h| h.brand == "graphpad"), "{dist_poly:?}");

        // 6. SVG/HTML base64 + entity-encoded `data:image/` payloads (catch dirty, pass clean without false base64 hits, fail closed on corrupt).
        let clean_png_b64 = curvebook_platform::base64::encode(&ok_png);
        let dirty_png_b64 = curvebook_platform::base64::encode(&bad_png_text);
        assert!(check_html_metadata("page.html", &format!(r#"<img src="data:image/png;base64,{clean_png_b64}" alt="Figure">"#)).is_empty());
        assert!(
            check_html_metadata("page.html", &format!(r#"<img src="data:image/png;base64,{dirty_png_b64}">"#)).iter().any(|h| h.brand == "graphpad")
        );
        assert!(!check_html_metadata("page.html", r#"<img src="data:image/png;base64,!!!not-b64!!!">"#).is_empty());

        let svg_b64_dirty = "<svg xmlns=\"http://www.w3.org/2000/svg\"><image href=\"data&#58;image/svg+xml;base64,PHN2Zz48dGl0bGU+T3JpZ2luUHJvPC90aXRsZT48L3N2Zz4=\"/></svg>";
        assert!(super::check_svg_metadata_checked("e.svg", svg_b64_dirty).unwrap().iter().any(|h| h.brand == "originpro"));
        let svg_escaped_xml = "<svg><image href=\"data:image/svg+xml,&lt;svg&gt;&lt;title&gt;OriginPro&lt;/title&gt;&lt;/svg&gt;\"/></svg>";
        assert!(super::check_svg_metadata_checked("esc.svg", svg_escaped_xml).unwrap().iter().any(|h| h.brand == "originpro"));
        let svg_style_css = "<svg><!-- it's --><style>/* it's */ .a { background: url('data&#58;image/svg+xml;base64,PHN2Zz48dGl0bGU+T3JpZ2luUHJvPC90aXRsZT48L3N2Zz4='); }</style></svg>";
        assert!(super::check_svg_metadata_checked("css.svg", svg_style_css).unwrap().iter().any(|h| h.brand == "originpro"));
        assert!(super::check_svg_metadata_checked("bad.svg", "<svg><image href=\"data:image/png;base64,!!!\"/></svg>").is_err());

        // 7. MCP inline PNG base64 response.
        let bad_mcp = serde_json::json!({ "result": { "content": [{ "type": "image", "mimeType": "image/png", "data": dirty_png_b64 }] } });
        assert!(check_mcp_rpc_response("mcp", "tools/call", Some("export"), &bad_mcp).iter().any(|h| h.brand == "graphpad"));
        let ok_mcp = serde_json::json!({ "result": { "content": [{ "type": "image", "mimeType": "image/png", "data": clean_png_b64 }] } });
        assert!(check_mcp_rpc_response("mcp", "tools/call", Some("export"), &ok_mcp).is_empty());
    }

    #[test]
    fn md_allows_crates_format_src_prism_path_and_rejects_bare_prism() {
        let mut ok_hits = Vec::new();
        super::scan_file_checked(
            "docs/audit/2026-12-03-ledger.md",
            "See [importer](https://github.com/HauserGroup/curvebook/blob/main/crates/format/src/prism/import.rs#L1).\n",
            &mut ok_hits,
        )
        .unwrap();
        assert!(ok_hits.is_empty(), "expected repo path crates/format/src/prism/ to be allowed, got {ok_hits:?}");

        let mut bad_hits = Vec::new();
        super::scan_file_checked("docs/audit/2026-12-03-ledger.md", "Do not mention bare prism here.\n", &mut bad_hits).unwrap();
        assert!(bad_hits.iter().any(|h| h.brand == "prism"), "bare prism must still be rejected, got {bad_hits:?}");
    }

    #[test]
    fn avif_iloc_zero_size_extent_bomb_and_word_list_parity() {
        const { assert!(BRAND_WORDS.max_len <= 16 && SUITE_WORDS.max_len <= 16) };
        let hits: Vec<&str> = scan("docs/note.md", "craft-ui craft_fonts_dir graph_pad Origin-Pro\n").into_iter().map(|h| h.brand).collect();
        assert_eq!(hits, vec!["craft_fonts", "craft_fonts_dir", "craft-ui", "graphpad", "originpro"]);

        // CB-314: 4096 non-metadata items x 65535 zero-byte extents in a ~24 KiB `iloc` box must fail fast.
        let ftyp = isobmff_box(b"ftyp", b"avif\x00\x00\x00\x00avif");
        let infe = isobmff_box(b"infe", b"\x02\x00\x00\x00\x27\x0F\x00\x00mimeapplication/rdf+xml\x00"); // item_id=9999
        let iinf = isobmff_box(b"iinf", &[vec![0, 0, 0, 0, 0, 1], infe].concat());
        let mut iloc_body = vec![0, 0, 0, 0, 0x00, 0x00, 0x10, 0x00]; // ver=0, all sizes=0, item_count=4096
        for id in 1u16..=4096 {
            iloc_body.extend_from_slice(&id.to_be_bytes());
            iloc_body.extend_from_slice(&0u16.to_be_bytes()); // data_reference_index
            iloc_body.extend_from_slice(&u16::MAX.to_be_bytes()); // extent_count = 65535
        }
        let iloc = isobmff_box(b"iloc", &iloc_body);
        let avif = [ftyp, isobmff_box(b"meta", &[vec![0, 0, 0, 0], iinf, iloc].concat())].concat();
        let err = super::check_raster_metadata_checked("bomb.avif", "avif", &avif).unwrap_err();
        assert!(err.contains("extent_count"), "expected bounded extent_count error, got: {err}");
    }

    #[test]
    fn checked_metadata_scanners_reject_corrupt_and_empty_payloads() {
        assert!(super::check_pdf_metadata_checked("empty.pdf", b"").is_err());
        assert!(super::check_pdf_metadata_checked("corrupt.pdf", b"not a pdf payload").is_err());
        assert!(super::check_svg_metadata_checked("empty.svg", "").is_err());
        assert!(super::check_svg_metadata_checked("plain.svg", "not markup").is_err());
        assert!(super::check_html_metadata_checked("empty.html", "   ").is_err());
        assert!(super::check_html_metadata_checked("plain.html", "not markup").is_err());
        assert!(super::check_html_metadata_checked("ok.html", "<html><head><title>CurveBook</title></head></html>").unwrap().is_empty());
    }
}
