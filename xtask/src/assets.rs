//! `cargo xtask assets`: every non-code asset must be attributed in `ASSETS.md` (and
//! `ATTRIBUTION.md` for third-party / attribution-bearing works) with an allowlisted permissive
//! licence, and zero font binaries may be tracked in the repository.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

use crate::brands::{
    ADAPTED_UPSTREAM_BRAND, BRANDS, PRE_RENAME_ASSET_BRANDS, detect_binary_asset_magic, is_attribution_or_notice_path, is_corpus_path,
    is_forbidden_bundled_dir, is_plan_prism_path, mask_attributed_upstream_url, scan_binary_or_svg_asset_metadata_checked,
};
use crate::scan_util::{
    MAX_DIST_SCAN_BYTES, ZipOpenError, archive_leaf_name, contains_ascii_word, format_error_list, has_ext_ci, is_md_table_separator, is_regular_file,
    is_zip_container, iter_markdown_lines_outside_fences, lower_ext, open_zip_at_depth, read_non_symlink_regular_bytes, split_md_table_cells,
    words_has,
};

const FONT_EXT: &str = "ttf otf ttc otc woff woff2 eot pfb pfa dfont sfnt bdf pcf fon fnt";
const EXTRA_ZIP_ARCHIVE_EXTS: &[&str] = &["docx", "odt", "jar", "whl"];
const VISUAL_ASSET_EXT: &str = "png jpg jpeg gif webp bmp tif tiff ico icns svg svgz avif pdf eps cur ani";
const ORIGINAL_PROVENANCE_PREFIXES: &str =
    "assets/app-icon/ assets/ui/ assets/icons/ assets/diagrams/ assets/schematics/ assets/thumbnails/ assets/screenshots/ docs/images/";
const THIRD_PARTY_BASE_ICON_PREFIXES: &[&str] = &["assets/ui/icons/base/", "assets/ui/icons/brand/", "assets/ui/icons/material/"];
const THIRD_PARTY_BASE_ICON_LICENCES: &str = "MIT Apache-2.0 BSD-2-Clause BSD-3-Clause ISC Zlib CC0-1.0 CC-BY-4.0";
const ORIGINAL_PROVENANCE_KEYWORDS: &str = "icon logo schematic diagram thumb screenshot archetype baseline cursor toolbar badge splash";
const FORBIDDEN_PROVENANCE_PHRASES: &str = "reference frame|reference video|video frame|reference screenshot|reference app|reference application|copied from|scraped from|extracted from|traced from|captured from|derived from vendor|derived from reference|stock icon|proprietary software|competitor screenshot|vendor screenshot|vendor sample|vendor guide|plan/prism";
const PROVENANCE_SUITE_BRANDS: &[&str] = &["artcraft", "storytold", "storyteller"];
const ASSET_EXT: &str = "png jpg jpeg gif webp bmp tif tiff ico icns svg svgz avif pdf eps icc icm cur ani ase aco gpl ttf otf ttc otc woff woff2 eot pfb pfa dfont sfnt bdf pcf fon fnt curvebook cbtemplate prism pzfx pzf xlsx mp4 wav mp3";
const ALLOWED_ASSET_LICENCES: &str = "MIT Apache-2.0 BSD-2-Clause BSD-3-Clause ISC Zlib Unicode-3.0 CC0-1.0 LicenseRef-Public-Domain CC-BY-4.0 CC-BY-SA-4.0 OFL-1.1 Ubuntu-font-1.0 Bitstream-Vera";
const ATTRIBUTION_REQUIRED_LICENCES: &[&str] = &["CC-BY-4.0", "CC-BY-SA-4.0"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct AssetRow {
    path: String,
    author: String,
    source: String,
    licence_tokens: Vec<String>,
    licence_note_path: Option<String>,
    notes: String,
}

#[must_use]
pub fn is_font_file(path: &str) -> bool {
    words_has(FONT_EXT, &lower_ext(path))
}

#[must_use]
pub fn has_font_magic(bytes: &[u8]) -> bool {
    if [b"OTTO", b"ttcf", b"wOFF", b"wOF2"].iter().any(|m| bytes.starts_with(*m)) {
        return true;
    }
    // CB-1139: also sniff Apple `true` and `typ1` SFNTs, and check the table directory structurally
    // (sane `numTables`, records in bounds with ASCII tags, a `head`/`bhed`/`cmap` table) rather than
    // requiring exact binary-search header fields that some font tools write wrongly.
    if bytes.len() < 12 || ![&[0x00, 0x01, 0x00, 0x00][..], b"true", b"typ1"].iter().any(|m| bytes.starts_with(m)) {
        return false;
    }
    let Some([b4, b5]) = bytes.get(4..6).and_then(|s| <[u8; 2]>::try_from(s).ok()) else {
        return false;
    };
    let num_tables = usize::from(u16::from_be_bytes([b4, b5]));
    let Some(records) = bytes.get(12..12 + num_tables * 16).filter(|_| (1..=256).contains(&num_tables)) else {
        return false;
    };
    let mut tags = records.as_chunks::<16>().0.iter().map(|r| &r[..4]);
    tags.clone().all(|t| t.iter().all(|b| (0x20..=0x7E).contains(b))) && tags.any(|t| matches!(t, b"head" | b"bhed" | b"cmap"))
}

/// `GPL-*`, `AGPL-*` and `LGPL-*` SPDX ids, in any version or `WITH` variant, are banned (`docs/licences.md`).
pub(crate) fn is_copyleft_spdx(id: &str) -> bool {
    let upper = id.to_ascii_uppercase();
    ["GPL", "AGPL", "LGPL"].iter().any(|p| upper.starts_with(p))
}

#[must_use]
pub fn is_asset(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    ["assets/", "docs/images/", "examples/"].iter().any(|d| lower.starts_with(d)) || words_has(ASSET_EXT, &lower_ext(path))
}
fn is_third_party_base_icon(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    THIRD_PARTY_BASE_ICON_PREFIXES.iter().any(|prefix| lower.starts_with(prefix))
}

#[must_use]
pub fn is_original_only_visual_asset(path: &str) -> bool {
    if is_third_party_base_icon(path) {
        return false;
    }
    let ext = lower_ext(path);
    if !words_has(VISUAL_ASSET_EXT, &ext) {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    matches!(ext.as_str(), "cur" | "ani")
        || ORIGINAL_PROVENANCE_PREFIXES.split_ascii_whitespace().any(|p| lower.starts_with(p))
        || ORIGINAL_PROVENANCE_KEYWORDS.split_ascii_whitespace().any(|kw| lower.contains(kw))
}

fn verify_third_party_base_icon(row: &AssetRow, attr_rows: &BTreeMap<String, AssetRow>) -> Result<(), String> {
    check_row_safety(row)?;
    let lower = row.path.to_ascii_lowercase();
    let is_license_doc = THIRD_PARTY_BASE_ICON_PREFIXES.iter().any(|p| lower == format!("{p}license.txt") || lower == format!("{p}license"));
    if lower_ext(&row.path) != "svg" && !is_license_doc {
        return Err(format!("{}: third-party base icon folder allows only .svg icons and LICENSE.txt", row.path));
    }
    let attr_row = attr_rows.get(&row.path).ok_or_else(|| format!("{}: third-party base icon asset lacks an ATTRIBUTION.md row", row.path))?;
    check_row_safety(attr_row)?;
    for (label, r) in [("third-party base icon", row), ("ATTRIBUTION.md row for base icon", attr_row)] {
        if let Some(tok) = r.licence_tokens.iter().find(|tok| !words_has(THIRD_PARTY_BASE_ICON_LICENCES, tok)) {
            return Err(format!("{}: {label} requires a permissive licence (got `{tok}`)", row.path));
        }
    }
    Ok(())
}
fn is_placeholder_cell(cell: &str) -> bool {
    matches!(cell.trim().to_ascii_lowercase().as_str(), "" | "-" | "--" | "---" | "?" | "n/a" | "na" | "none" | "tbd" | "unknown")
}

fn is_safe_relative_licence_note(note: &str) -> bool {
    if note.is_empty()
        || note.starts_with('/')
        || note.contains(['\\', '\0'])
        || note.chars().any(char::is_whitespace)
        || !note.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_'))
        || Path::new(note).components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return false;
    }
    let lower = note.to_ascii_lowercase();
    let copyleft = lower.contains("licenseref-")
        || lower.contains("cc-by-sa")
        || lower.contains("cc_by_sa")
        || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| {
            ["gpl", "agpl", "lgpl", "mpl", "sspl"]
                .iter()
                .any(|p| tok == *p || tok.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit() || c == 'v')))
        });
    let fname = lower.rsplit('/').next().unwrap_or(lower.as_str());
    !copyleft
        && (["license", "licence", "copying", "notice"].iter().any(|p| fname.starts_with(p)) || fname.ends_with(".txt") || fname.ends_with(".md"))
}

fn split_trailing_licence_note(raw: &str) -> (&str, Option<&str>) {
    let trimmed = raw.trim();
    trimmed
        .strip_suffix("`)")
        .and_then(|s| s.rsplit_once(" (`"))
        .filter(|(_, n)| is_safe_relative_licence_note(n))
        .map_or((trimmed, None), |(h, n)| (h.trim(), Some(n)))
}

fn validate_licence_expression(raw: &str) -> Result<Vec<String>, String> {
    let expr = split_trailing_licence_note(raw).0;
    if expr.is_empty() {
        return Err(String::from("empty licence cell"));
    }
    let (mut ids, mut expect_id) = (Vec::new(), true);
    for tok in expr.split_whitespace().map(|t| t.trim_matches(['(', ')'])).filter(|t| !t.is_empty()) {
        if expect_id {
            if is_copyleft_spdx(tok) {
                return Err(format!("copyleft licence `{tok}` is forbidden"));
            }
            if !words_has(ALLOWED_ASSET_LICENCES, tok) {
                return Err(format!("disallowed or unknown licence `{tok}`"));
            }
            ids.push(tok.to_owned());
            expect_id = false;
        } else if matches!(tok, "OR" | "AND") {
            expect_id = true;
        } else {
            return Err(format!("unexpected token `{tok}` in licence expression `{expr}`"));
        }
    }
    if expect_id || ids.is_empty() { Err(format!("incomplete licence expression `{expr}`")) } else { Ok(ids) }
}

fn parse_attribution_table(md: &str, table_name: &str) -> Result<BTreeMap<String, AssetRow>, String> {
    let mut rows = BTreeMap::new();
    for (line_no, line) in iter_markdown_lines_outside_fences(md) {
        let trimmed = line.trim();
        if !(trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() > 1) {
            continue;
        }
        if is_md_table_separator(trimmed) {
            continue;
        }
        let cells: Vec<&str> = split_md_table_cells(trimmed).into_iter().map(str::trim).collect();
        let is_hdr =
            cells.first().is_some_and(|s| s.eq_ignore_ascii_case("asset")) && cells.get(3).is_some_and(|s| s.to_ascii_lowercase().contains("licen"));
        if is_hdr {
            continue;
        }
        let [asset_cell, author_cell, source_cell, licence_cell, ..] = cells.as_slice() else {
            return Err(format!("{table_name}:{line_no}: expected at least 4 table columns (Asset | Author | Source | Licence)"));
        };
        let Some(path) = asset_cell.strip_prefix('`').and_then(|s| s.strip_suffix('`')).map(str::trim).filter(|p| !p.is_empty()) else {
            return Err(format!("{table_name}:{line_no}: asset cell `{asset_cell}` must be a non-empty backticked path"));
        };
        if is_placeholder_cell(author_cell) {
            return Err(format!("{table_name}:{line_no} (`{path}`): missing or placeholder author `{author_cell}`"));
        }
        if is_placeholder_cell(source_cell) {
            return Err(format!("{table_name}:{line_no} (`{path}`): missing or placeholder source `{source_cell}`"));
        }
        let (_, licence_note) = split_trailing_licence_note(licence_cell);
        let licence_tokens = validate_licence_expression(licence_cell).map_err(|e| format!("{table_name}:{line_no} (`{path}`): {e}"))?;
        if rows.contains_key(path) {
            return Err(format!("{table_name}:{line_no}: duplicate row for `{path}`"));
        }
        rows.insert(
            path.to_owned(),
            AssetRow {
                path: path.to_owned(),
                author: (*author_cell).to_owned(),
                source: (*source_cell).to_owned(),
                licence_tokens,
                licence_note_path: licence_note.map(str::to_owned),
                notes: cells.get(4).map(|s| (*s).trim().to_owned()).unwrap_or_default(),
            },
        );
    }
    Ok(rows)
}

fn row_requires_attribution_entry(row: &AssetRow) -> bool {
    !row.author.to_ascii_lowercase().contains("curvebook") || row.licence_tokens.iter().any(|t| ATTRIBUTION_REQUIRED_LICENCES.contains(&t.as_str()))
}

fn find_forbidden_provenance_brand(lower: &str) -> Option<&'static str> {
    BRANDS
        .split_ascii_whitespace()
        .chain(PRE_RENAME_ASSET_BRANDS.split_ascii_whitespace())
        .chain(PROVENANCE_SUITE_BRANDS.iter().copied())
        .find(|b| contains_ascii_word(lower, b))
}

fn check_row_safety(row: &AssetRow) -> Result<(), String> {
    for (field, val) in [("author", row.author.as_str()), ("source", row.source.as_str()), ("notes", row.notes.as_str())] {
        let lower = val.to_ascii_lowercase();
        if let Some(phrase) = FORBIDDEN_PROVENANCE_PHRASES.split('|').find(|p| lower.contains(p)) {
            return Err(format!("{}: {field} contains forbidden non-original provenance phrase `{phrase}`", row.path));
        }
        if let Some(brand) = find_forbidden_provenance_brand(&lower) {
            return Err(format!("{}: {field} references forbidden external product or vendor `{brand}`", row.path));
        }
    }
    Ok(())
}

fn check_licence_note_file(root: &Path, row: &AssetRow) -> Result<(), String> {
    if let Some(note_path) = &row.licence_note_path {
        reject_symlink_path_components(root, note_path, "licence note file")?;
        if !is_regular_file(&root.join(note_path)) {
            return Err(format!("{}: referenced licence note `{note_path}` must exist as a regular non-symlink file", row.path));
        }
    }
    Ok(())
}

fn extract_backticked_asset_refs(mut rest: &str) -> Vec<&str> {
    let mut refs = Vec::new();
    while let Some((_, after)) = rest.split_once('`') {
        let Some((tok, tail)) = after.split_once('`') else { break };
        if tok.trim().contains('/') {
            refs.push(tok.trim());
        }
        rest = tail;
    }
    refs
}

fn is_direct_original_source(source: &str) -> bool {
    let l = source.to_ascii_lowercase();
    ["original", "cargo xtask screenshots", "generated in code", "rendered in-process"].iter().any(|k| l.contains(k))
        || (l.contains("curvebook")
            && ["approved", "artwork", "generated", "created", "drawn", "authored", "rendered", "user-supplied"].iter().any(|k| l.contains(k)))
}

fn verify_original_provenance_chain(row: &AssetRow, all_rows: &BTreeMap<String, AssetRow>, visited: &mut BTreeSet<String>) -> Result<(), String> {
    if !visited.insert(row.path.clone()) {
        return Err(format!("{}: circular asset provenance chain in ASSETS.md", row.path));
    }
    check_row_safety(row)?;
    if !row.author.to_ascii_lowercase().contains("curvebook") {
        return Err(format!(
            "{}: UI icon, schematic, thumbnail, or screenshot baseline must declare CurveBook authorship (got `{}`)",
            row.path, row.author
        ));
    }
    if [row.source.as_str(), row.notes.as_str()]
        .iter()
        .any(|s| s.to_ascii_lowercase().contains("http://") || s.to_ascii_lowercase().contains("https://"))
    {
        return Err(format!("{}: UI icon, schematic, thumbnail, or screenshot baseline cannot cite external URLs in ASSETS.md", row.path));
    }
    let parents = extract_backticked_asset_refs(&row.source);
    if !parents.is_empty() {
        for p in parents {
            let parent = all_rows.get(p).ok_or_else(|| format!("{}: cites parent asset `{p}` missing from ASSETS.md", row.path))?;
            verify_original_provenance_chain(parent, all_rows, visited)?;
        }
    } else if !is_direct_original_source(&row.source) {
        return Err(format!(
            "{}: UI icon, schematic, thumbnail, or screenshot baseline must declare original CurveBook provenance in ASSETS.md (source: `{}`)",
            row.path, row.source
        ));
    }
    visited.remove(&row.path);
    Ok(())
}

pub fn verify_assets(files: &[String], assets_md: &str, attribution_md: &str) -> Result<usize, String> {
    let fonts: Vec<&str> = files.iter().map(String::as_str).filter(|f| is_font_file(f)).collect();
    if !fonts.is_empty() {
        return Err(format_error_list("committed font file(s) forbidden by zero-bundled-fonts policy", &fonts));
    }
    let (asset_rows, attr_rows, mut errors) =
        (parse_attribution_table(assets_md, "ASSETS.md")?, parse_attribution_table(attribution_md, "ATTRIBUTION.md")?, Vec::new());
    errors.extend(asset_rows.values().chain(attr_rows.values()).filter_map(|r| check_row_safety(r).err()));
    errors.extend(
        asset_rows
            .values()
            .filter(|r| is_original_only_visual_asset(&r.path))
            .filter_map(|r| verify_original_provenance_chain(r, &asset_rows, &mut BTreeSet::new()).err()),
    );
    errors
        .extend(asset_rows.values().filter(|r| is_third_party_base_icon(&r.path)).filter_map(|r| verify_third_party_base_icon(r, &attr_rows).err()));
    let mut count = 0usize;
    for file in files.iter().filter(|f| is_asset(f)) {
        count += 1;
        match asset_rows.get(file.as_str()) {
            None => errors.push(format!("{file}: missing valid ASSETS.md table row (author, source, allowlisted licence)")),
            Some(row) if row_requires_attribution_entry(row) && !attr_rows.contains_key(&row.path) => {
                errors.push(format!("{file}: third-party or attribution-licensed asset lacks an ATTRIBUTION.md row"))
            }
            Some(_) => {}
        }
    }
    errors.sort();
    errors.dedup();
    if errors.is_empty() { Ok(count) } else { Err(format_error_list("asset attribution error(s)", &errors)) }
}

fn check_document_prose(doc_name: &str, text: &str, allow_packaged: bool) -> Result<(), String> {
    let masked = mask_attributed_upstream_url(doc_name, text, allow_packaged);
    let check_vc = !is_attribution_or_notice_path(doc_name, allow_packaged);
    for (idx, line) in masked.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        if let Some(p) = FORBIDDEN_PROVENANCE_PHRASES.split('|').find(|p| lower.contains(p)) {
            return Err(format!("{doc_name}:{}: contains forbidden provenance phrase `{p}`", idx + 1));
        }
        if let Some(b) = find_forbidden_provenance_brand(&lower) {
            return Err(format!("{doc_name}:{}: references forbidden vendor or suite `{b}`", idx + 1));
        }
        if check_vc && contains_ascii_word(&lower, ADAPTED_UPSTREAM_BRAND) {
            return Err(format!("{doc_name}:{}: references adapted source brand `{ADAPTED_UPSTREAM_BRAND}` outside ATTRIBUTION.md/NOTICE", idx + 1));
        }
    }
    Ok(())
}

fn scan_repo_zip_for_fonts(display_path: &str, bytes: &[u8], depth: usize, errors: &mut Vec<String>) {
    match open_zip_at_depth(bytes, depth) {
        Ok(zip) => {
            for (name, entry_bytes) in zip.iter() {
                let nested = format!("{display_path}!{name}");
                if is_font_file(name) || has_font_magic(entry_bytes) {
                    errors.push(format!("{nested}: bundled font file forbidden by zero-bundled-fonts policy"));
                } else if is_zip_container(name, entry_bytes, EXTRA_ZIP_ARCHIVE_EXTS) {
                    scan_repo_zip_for_fonts(&nested, entry_bytes, depth + 1, errors);
                }
            }
        }
        Err(ZipOpenError::MaxDepth) => errors.push(format!("{display_path}: nested archive depth exceeded while inspecting for bundled fonts")),
        Err(ZipOpenError::Invalid(err)) => errors.push(format!("{display_path}: corrupt ZIP archive while checking bundled fonts: {err}")),
    }
}

fn check_asset_embedded_metadata(display_path: &str, bytes: &[u8], violations: &mut Vec<String>) {
    match scan_binary_or_svg_asset_metadata_checked(display_path, bytes) {
        Ok(hits) => hits.into_iter().for_each(|h| violations.push(format!("{}:{}: embedded metadata mentions `{}`", h.path, h.line, h.brand))),
        Err(e) => violations.push(e),
    }
}

fn reject_symlink_path_components(root: &Path, rel: &str, label: &str) -> Result<(), String> {
    let mut cur = root.to_path_buf();
    for comp in Path::new(rel).components() {
        if let Component::Normal(seg) = comp {
            cur.push(seg);
            if std::fs::symlink_metadata(&cur).map_err(|e| format!("{label} `{rel}`: {e}"))?.file_type().is_symlink() {
                return Err(format!("{label} `{rel}` must not traverse symlink `{}`", cur.display()));
            }
        }
    }
    Ok(())
}

fn read_provenance_docs(root: &Path) -> Result<(String, String, String), String> {
    let r = |n: &str| std::fs::read_to_string(root.join(n)).map_err(|e| format!("{n}: {e}"));
    Ok((r("ASSETS.md")?, r("ATTRIBUTION.md")?, r("NOTICE")?))
}

pub fn verify_repo_provenance(root: &Path, files: &[String], assets_md: &str, attribution_md: &str, notice: &str) -> Result<usize, String> {
    let count = verify_assets(files, assets_md, attribution_md)?;
    let mut errors = Vec::new();
    for path in files {
        if is_plan_prism_path(path) {
            errors.push(format!("{path}: committed `plan/prism` reference directory is forbidden"));
        }
        if is_corpus_path(path) {
            errors.push(format!("{path}: committed `corpus/` directory is forbidden"));
        }
    }
    let tracked: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let (asset_rows, attr_rows) = (parse_attribution_table(assets_md, "ASSETS.md")?, parse_attribution_table(attribution_md, "ATTRIBUTION.md")?);
    asset_rows
        .keys()
        .filter(|p| !tracked.contains(p.as_str()))
        .for_each(|p| errors.push(format!("ASSETS.md: orphan entry `{p}` does not match any tracked file")));
    for path in attr_rows.keys() {
        if !tracked.contains(path.as_str()) {
            errors.push(format!("ATTRIBUTION.md: orphan entry `{path}` does not match any tracked file"));
        }
        if !asset_rows.contains_key(path.as_str()) {
            errors.push(format!("ATTRIBUTION.md: entry `{path}` missing corresponding ASSETS.md row"));
        }
    }
    errors.extend(asset_rows.values().chain(attr_rows.values()).filter_map(|r| check_licence_note_file(root, r).err()));
    errors.extend(
        [("ASSETS.md", assets_md), ("ATTRIBUTION.md", attribution_md), ("NOTICE", notice)]
            .into_iter()
            .filter_map(|(n, b)| check_document_prose(n, b, false).err()),
    );
    for path in files {
        let full = root.join(path);
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.file_type().is_symlink() => {
                errors.push(format!("{path}: tracked symlink is forbidden by asset provenance policy"));
                continue;
            }
            Ok(meta) if meta.is_dir() => continue,
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                errors.push(format!("{path}: unsupported non-regular tracked file (cannot verify zero-font/archive policy)"));
                continue;
            }
            Err(err) => {
                errors.push(format!("{path}: cannot stat tracked file ({err}); cannot verify zero-font/archive policy"));
                continue;
            }
        }
        let ext = lower_ext(path);
        let is_meta_ext =
            matches!(ext.as_str(), "svg" | "svgz" | "pdf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "tif" | "tiff" | "ico" | "icns" | "avif");
        let is_arch = is_zip_container(path, &[], EXTRA_ZIP_ARCHIVE_EXTS);
        let Ok(bytes) = curvebook_platform::fs::read_regular_file_bytes(&full, MAX_DIST_SCAN_BYTES) else {
            errors.push(format!(
                "{path}: {}",
                if is_arch || is_meta_ext || is_asset(path) {
                    "unreadable or oversized asset file"
                } else {
                    "unreadable or oversized tracked file (cannot verify zero-font/archive policy)"
                }
            ));
            continue;
        };
        if has_font_magic(&bytes) {
            errors.push(format!("{path}: committed font binary (font magic header) forbidden by zero-bundled-fonts policy"));
            continue;
        }
        if is_zip_container(path, &bytes, EXTRA_ZIP_ARCHIVE_EXTS) {
            scan_repo_zip_for_fonts(path, &bytes, 0, &mut errors);
        }
        if is_meta_ext || detect_binary_asset_magic(&bytes).is_some() {
            check_asset_embedded_metadata(path, &bytes, &mut errors);
        }
    }
    errors.sort();
    errors.dedup();
    if errors.is_empty() { Ok(count) } else { Err(format_error_list("asset provenance error(s)", &errors)) }
}

pub fn run(root: &Path) -> Result<(), String> {
    let files = crate::repo_files(root)?;
    let (md, attr_md, notice) = read_provenance_docs(root)?;
    let count = verify_repo_provenance(root, &files, &md, &attr_md, &notice)?;
    println!("assets: all {count} asset files attributed in ASSETS.md with clean provenance and allowlisted licences");
    Ok(())
}

#[derive(Debug, Clone)]
pub(crate) struct RepoAssetCatalog {
    allowed_sha256: BTreeSet<[u8; 32]>,
}

fn validate_catalog_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains(['\\', '\0']) || Path::new(rel).components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!("ASSETS.md: unsafe asset path `{rel}`"));
    }
    Ok(())
}

pub(crate) fn load_repo_asset_catalog(root: &Path) -> Result<RepoAssetCatalog, String> {
    let (assets_md, attr_md, notice) = read_provenance_docs(root)?;
    for (name, body) in [("ASSETS.md", assets_md.as_str()), ("ATTRIBUTION.md", attr_md.as_str()), ("NOTICE", notice.as_str())] {
        check_document_prose(name, body, false)?;
    }
    let (asset_rows, attr_rows) = (parse_attribution_table(&assets_md, "ASSETS.md")?, parse_attribution_table(&attr_md, "ATTRIBUTION.md")?);
    for row in asset_rows.values().chain(attr_rows.values()) {
        check_row_safety(row)?;
        check_licence_note_file(root, row)?;
    }
    let mut allowed_sha256 = BTreeSet::new();
    for row in asset_rows.values() {
        validate_catalog_rel_path(&row.path)?;
        if row_requires_attribution_entry(row) && !attr_rows.contains_key(&row.path) {
            return Err(format!("{}: third-party or attribution-licensed asset lacks an ATTRIBUTION.md row", row.path));
        }
        if is_original_only_visual_asset(&row.path) {
            verify_original_provenance_chain(row, &asset_rows, &mut BTreeSet::new())?;
        } else if is_third_party_base_icon(&row.path) {
            verify_third_party_base_icon(row, &attr_rows)?;
        }
        reject_symlink_path_components(root, &row.path, "ASSETS.md attributed file")?;
        let bytes = read_non_symlink_regular_bytes(&root.join(&row.path), MAX_DIST_SCAN_BYTES, &format!("ASSETS.md attributed file `{}`", row.path))?;
        allowed_sha256.insert(curvebook_platform::sha256::sha256_bytes(&bytes));
    }
    Ok(RepoAssetCatalog { allowed_sha256 })
}

pub(crate) fn check_dist_forbidden_dir(rel: &str, display_path: &str, violations: &mut Vec<String>) -> bool {
    if is_corpus_path(rel) {
        violations.push(format!("{display_path}: bundled `corpus/` directory is forbidden"));
        true
    } else if is_forbidden_bundled_dir(rel) {
        violations.push(format!("{display_path}: bundled reference or historical audit directory is forbidden"));
        true
    } else {
        false
    }
}

pub(crate) fn is_extra_zip_ext(path: &str) -> bool {
    has_ext_ci(Path::new(path), EXTRA_ZIP_ARCHIVE_EXTS)
}

pub(crate) fn handle_dist_zip_error(display_path: &str, err: &ZipOpenError, violations: &mut Vec<String>) {
    match err {
        ZipOpenError::MaxDepth => violations.push(format!("{display_path}: nested archive depth exceeded (max depth 2)")),
        ZipOpenError::Invalid(e) => violations.push(format!("{display_path}: cannot inspect nested archive: {e}")),
    }
}

pub(crate) fn scan_dist_leaf_bytes(
    catalog: &RepoAssetCatalog,
    display_path: &str,
    bytes: &[u8],
    checked: &mut usize,
    violations: &mut Vec<String>,
) -> bool {
    if is_font_file(display_path) || has_font_magic(bytes) {
        *checked += 1;
        violations.push(format!("{display_path}: bundled font file forbidden by zero-bundled-fonts policy"));
        return false;
    }
    check_bundled_attribution_doc(display_path, bytes, violations);
    if is_asset(display_path) {
        *checked += 1;
        check_asset_embedded_metadata(display_path, bytes, violations);
        if !catalog.allowed_sha256.contains(&curvebook_platform::sha256::sha256_bytes(bytes)) {
            violations
                .push(format!("{display_path}: unattributed asset in release package (SHA-256 does not match any attributed entry in ASSETS.md)"));
        }
    } else if detect_binary_asset_magic(bytes).is_some() {
        check_asset_embedded_metadata(display_path, bytes, violations);
    }
    true
}

#[cfg(test)]
struct AssetDistVisitor<'a> {
    catalog: &'a RepoAssetCatalog,
    checked_assets: usize,
    violations: Vec<String>,
}

#[cfg(test)]
impl crate::dist_walker::DistScanVisitor for AssetDistVisitor<'_> {
    type FileToken = ();

    fn on_file_head(&mut self, rel: &str) -> Option<()> {
        (!check_dist_forbidden_dir(rel, rel, &mut self.violations)).then_some(())
    }

    fn on_leaf_bytes(&mut self, display: &str, bytes: &[u8], _depth: usize, _is_zip: bool, _token: &()) -> Result<Option<()>, String> {
        Ok(scan_dist_leaf_bytes(self.catalog, display, bytes, &mut self.checked_assets, &mut self.violations).then_some(()))
    }

    fn on_zip_error(
        &mut self,
        display: &str,
        _bytes: &[u8],
        _token: &(),
        zip_token: &Option<()>,
        err: crate::scan_util::ZipOpenError,
    ) -> Result<(), String> {
        if zip_token.is_some() {
            handle_dist_zip_error(display, &err, &mut self.violations);
        }
        Ok(())
    }

    fn extra_zip_token(&self, display: &str, _token: &(), zip_token: &Option<()>) -> Option<()> {
        (zip_token.is_some() && is_extra_zip_ext(display)).then_some(())
    }

    fn on_extra_zip_error(&mut self, display: &str, err: crate::scan_util::ZipOpenError) -> Result<(), String> {
        handle_dist_zip_error(display, &err, &mut self.violations);
        Ok(())
    }

    fn count_archive_entry(&self, _token: &()) -> bool {
        false
    }

    fn on_zip_entry_head(&mut self, entry_display: &str, entry_name: &str, _parent_token: &()) -> Option<()> {
        (!check_dist_forbidden_dir(entry_name, entry_display, &mut self.violations)).then_some(())
    }
}

#[cfg(test)]
pub(crate) fn scan_dist_artefacts(catalog: &RepoAssetCatalog, dist_dir: &Path) -> Result<(usize, Vec<String>), String> {
    let mut visitor = AssetDistVisitor { catalog, checked_assets: 0, violations: Vec::new() };
    let _ = crate::dist_walker::walk_dist_tree(dist_dir, |_| true, &mut visitor)?;
    visitor.violations.sort();
    visitor.violations.dedup();
    Ok((visitor.checked_assets, visitor.violations))
}

fn check_bundled_attribution_doc(display_path: &str, bytes: &[u8], violations: &mut Vec<String>) {
    let name = archive_leaf_name(display_path);
    if !matches!(name, "ASSETS.md" | "ATTRIBUTION.md" | "NOTICE") {
        return;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return violations.push(format!("{display_path}: bundled {name} is not valid UTF-8"));
    };
    if let Err(err) = check_document_prose(display_path, text, true) {
        violations.push(err);
    }
    if matches!(name, "ASSETS.md" | "ATTRIBUTION.md") {
        match parse_attribution_table(text, display_path) {
            Ok(rows) => rows.values().for_each(|r| {
                if let Err(e) = check_row_safety(r) {
                    violations.push(format!("{display_path}: {e}"));
                }
            }),
            Err(err) => violations.push(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan_util::test_support::{TestDir, zip_bytes};

    fn zip_single(name: &str, body: &[u8]) -> Vec<u8> {
        zip_bytes(&[(name, body)])
    }

    #[test]
    fn enforces_fonts_licences_attribution_and_original_provenance() {
        for font in ["a.ttf", "b.otf", "c.woff2", "d.ttc", "e.sfnt"] {
            assert!(is_font_file(font) && verify_assets(&[font.to_owned()], "", "").unwrap_err().contains("committed font file"));
        }
        assert!(has_font_magic(b"OTTO\x00\x01") && has_font_magic(b"wOF2\x00\x01") && is_asset("ASSETS/APP-ICON/ICON.PNG"));
        // CB-1139: Apple `true`/`typ1` tags and off-spec binary-search fields are still fonts; text and
        // directories with non-ASCII tags or no `head`/`cmap` are not.
        let sfnt = |tag: &[u8], search: [u8; 6], tables: &[&[u8; 4]]| {
            let mut b = [tag, &u16::try_from(tables.len()).unwrap().to_be_bytes()[..], &search].concat();
            tables.iter().for_each(|t| b.extend_from_slice(&[&t[..], &[0u8; 12]].concat()));
            b
        };
        for tag in [&[0u8, 1, 0, 0][..], b"true", b"typ1"] {
            assert!(has_font_magic(&sfnt(tag, [0, 32, 0, 1, 0, 0], &[b"cmap", b"glyf"])), "{tag:?}");
            assert!(has_font_magic(&sfnt(tag, [0xFF; 6], &[b"head", b"maxp", b"cmap", b"glyf", b"loca"])), "{tag:?} off-spec search fields");
            assert!(!has_font_magic(&sfnt(tag, [0, 32, 0, 1, 0, 0], &[b"abcd", b"efgh"])), "{tag:?} without head/cmap");
            assert!(!has_font_magic(&sfnt(tag, [0, 32, 0, 1, 0, 0], &[b"he\0d", b"cmap"])), "{tag:?} non-ASCII tag");
            assert!(!has_font_magic(&sfnt(tag, [0, 32, 0, 1, 0, 0], &[b"cmap"])[..20]), "{tag:?} truncated directory");
        }
        assert!(!has_font_magic(b"true, \"cmap\": \"head\" is not a font"));
        assert!(is_original_only_visual_asset("docs/images/welcome.png") && is_forbidden_bundled_dir("docs/history/audit/x"));

        let good_files: Vec<_> = ["assets/ui/xy.svg", "assets/thumbnails/t.png", "docs/images/w.png"].into_iter().map(String::from).collect();
        let good_md = "| Asset | Author | Source | Licence | Notes |\n|---|---|---|---|---|\n\
            | `assets/ui/xy.svg` | CurveBook contributors | Original SVG | MIT OR Apache-2.0 | icon |\n\
            | `assets/thumbnails/t.png` | CurveBook contributors | Rendered from `assets/ui/xy.svg` | MIT OR Apache-2.0 | thumb |\n\
            | `docs/images/w.png` | CurveBook contributors | Generated by cargo xtask screenshots | MIT OR Apache-2.0 | shot |\n";
        assert_eq!(verify_assets(&good_files, good_md, "").unwrap(), 3);

        for (files, md, attr, needle) in [
            (vec!["assets/third.svg"], "| `assets/third.svg` | Upstream | https://e.org | CC-BY-4.0 | t |\n", "", "ATTRIBUTION.md"),
            (
                vec!["assets/ui/a.svg"],
                "| `assets/ui/a.svg` | Upstream | https://e.org | CC-BY-4.0 | t |\n",
                "| `assets/ui/a.svg` | Upstream | https://e.org | CC-BY-4.0 | t |\n",
                "CurveBook authorship",
            ),
            (
                vec!["docs/images/f.png"],
                "| `docs/images/f.png` | CurveBook | Derived from reference frame 1 | MIT | s |\n",
                "",
                "non-original provenance phrase",
            ),
            (
                vec!["assets/ui/a.png", "assets/ui/b.png"],
                "| `assets/ui/a.png` | CurveBook | From `assets/ui/b.png` | MIT | a |\n| `assets/ui/b.png` | CurveBook | From `assets/ui/a.png` | MIT | b |\n",
                "",
                "circular",
            ),
            (vec!["assets/x.png"], "| `assets/x.png` | CurveBook | Original | GPL-3.0-only | x |\n", "", "copyleft"),
            (vec!["assets/x.png"], "| `assets/x.png` | CurveBook | Original | MIT (`GPL-3.0-only`) | x |\n", "", "unexpected token"),
            (
                vec!["assets/ui/icons/base/x.svg"],
                "| `assets/ui/icons/base/x.svg` | Phosphor Icons | @phosphor-icons/core | MIT | close |\n",
                "",
                "ATTRIBUTION.md",
            ),
            (
                vec!["assets/ui/icons/base/x.svg"],
                "| `assets/ui/icons/base/x.svg` | Phosphor Icons | @phosphor-icons/core | CC-BY-SA-4.0 | close |\n",
                "| `assets/ui/icons/base/x.svg` | Phosphor Icons | @phosphor-icons/core | CC-BY-SA-4.0 | close |\n",
                "permissive licence",
            ),
            (
                vec!["assets/ui/icons/custom.svg"],
                "| `assets/ui/icons/custom.svg` | Phosphor Icons | @phosphor-icons/core | MIT | custom |\n",
                "| `assets/ui/icons/custom.svg` | Phosphor Icons | @phosphor-icons/core | MIT | custom |\n",
                "CurveBook authorship",
            ),
        ] {
            let err = verify_assets(&files.into_iter().map(String::from).collect::<Vec<_>>(), md, attr).unwrap_err();
            assert!(err.contains(needle), "expected `{needle}` in `{err}`");
        }

        let base_files = vec![String::from("assets/ui/icons/base/magnifying-glass.svg")];
        let base_md = "| `assets/ui/icons/base/magnifying-glass.svg` | Phosphor Icons | @phosphor-icons/core v2.1.1 | MIT | search |\n";
        assert_eq!(verify_assets(&base_files, base_md, base_md).unwrap(), 1);
    }

    #[test]
    fn enforces_repo_provenance_zip_fonts_pdf_svg_and_dist_catalog() {
        let root = TestDir::new("assets-prov");
        root.write("assets/ui/icon.svg", "<svg><title>CurveBook</title></svg>");
        let ok_md = "| Asset | Author | Source | Licence | Notes |\n|---|---|---|---|---|\n| `assets/ui/icon.svg` | CurveBook contributors | Original SVG | MIT | ok |\n";
        assert_eq!(verify_repo_provenance(root.path(), &[String::from("assets/ui/icon.svg")], ok_md, "", "CurveBook").unwrap(), 1);

        let url = format!("https://github.com/{}/{}", ["sto", "ry", "told"].concat(), ["vec", "tor", "craft"].concat());
        assert_eq!(check_document_prose("ATTRIBUTION.md", &format!("## Attributed Source Code\nFrom VectorCraft (`{url}`).\n"), false), Ok(()));
        assert!(check_document_prose("ASSETS.md", &format!("From {url}\n"), false).is_err());

        root.write_bytes("examples/book.xlsx", &zip_single("xl/fonts/Hidden.ttf", b"font"));
        root.write_bytes("assets/renamed.bin", b"wOF2font");
        root.write_bytes("assets/ui/bad.pdf", b"%PDF-1.4\n<< /Creator (GraphPad Prism) >>\n");
        let md = "| `examples/book.xlsx` | CurveBook | Original | MIT | x |\n| `assets/renamed.bin` | CurveBook | Original | MIT | b |\n| `assets/ui/bad.pdf` | CurveBook | Original | MIT | p |\n";
        let err = verify_repo_provenance(
            root.path(),
            &["examples/book.xlsx", "assets/renamed.bin", "assets/ui/bad.pdf"].map(String::from),
            md,
            "",
            "CurveBook",
        )
        .unwrap_err();
        assert!(err.contains("Hidden.ttf") && err.contains("font magic") && (err.contains("graphpad") || err.contains("prism")), "{err}");

        root.write("ASSETS.md", "| `../escape.png` | CurveBook | Original | MIT | x |\n");
        root.write("ATTRIBUTION.md", "");
        root.write("NOTICE", "CurveBook\n");
        assert!(load_repo_asset_catalog(root.path()).unwrap_err().contains("unsafe asset path"));

        let dist = TestDir::new("assets-dist");
        dist.write_bytes("corrupt.zip", b"NOT_A_ZIP");
        let (_, errs) = scan_dist_artefacts(&RepoAssetCatalog { allowed_sha256: Default::default() }, dist.path()).unwrap();
        assert!(errs.iter().any(|e| e.contains("corrupt.zip")), "{errs:?}");
    }

    #[test]
    fn corpus_gate_rejects_tracked_and_packaged_corpus_while_allowing_untracked_local_files() {
        // 1. Tracked corpus/ file fails verify_repo_provenance.
        let tracked_root = TestDir::new("assets-corpus-tracked");
        tracked_root.write("corpus/sample.txt", "clean");
        let tracked_err = super::verify_repo_provenance(tracked_root.path(), &[String::from("corpus/sample.txt")], "", "", "CurveBook").unwrap_err();
        assert!(tracked_err.contains("corpus/"), "tracked corpus file must fail assets gate: {tracked_err}");

        // 2. Bundled corpus/ file and archived corpus/ entry fail scan_dist_artefacts.
        let dist_root = TestDir::new("assets-corpus-dist");
        dist_root.write("app/corpus/sample.txt", "clean");
        dist_root.write_bytes("pkg.zip", &zip_single("corpus/nested.txt", b"clean"));
        let cat = super::RepoAssetCatalog { allowed_sha256: std::collections::BTreeSet::new() };
        let (_, dist_errs) = super::scan_dist_artefacts(&cat, dist_root.path()).unwrap();
        assert!(dist_errs.iter().any(|e| e.contains("app/corpus/sample.txt") && e.contains("corpus/")), "{dist_errs:?}");
        assert!(dist_errs.iter().any(|e| e.contains("pkg.zip!corpus/nested.txt") && e.contains("corpus/")), "{dist_errs:?}");

        // 3. Untracked gitignored local corpus/ files must NOT fail assets::run.
        let git_root = TestDir::git_repo("assets-corpus-untracked");
        git_root.write(".gitignore", "/corpus\n");
        git_root.write("ASSETS.md", "| Asset | Author | Source | Licence | Notes |\n|---|---|---|---|---|\n");
        git_root.write("ATTRIBUTION.md", "| Asset | Author | Source | Licence | Notes |\n|---|---|---|---|---|\n");
        git_root.write("NOTICE", "CurveBook\n");
        git_root.git_add_all();
        git_root.write("corpus/third-party-prism/local.pzfx", "<PrismFile/>");
        assert!(super::run(git_root.path()).is_ok(), "untracked local corpus/ files must not fail assets gate");
    }

    #[test]
    fn t2e1_assets_provenance_scans_raster_and_polyglot_metadata() {
        let mut bad_png = b"\x89PNG\r\n\x1a\n".to_vec();
        let chunk = b"Software\x00OriginPro";
        bad_png.extend_from_slice(&u32::try_from(chunk.len()).unwrap().to_be_bytes());
        bad_png.extend_from_slice(b"tEXt");
        bad_png.extend_from_slice(chunk);
        bad_png.extend_from_slice(&[0u8; 4]);

        let mut clean_png = b"\x89PNG\r\n\x1a\n".to_vec();
        let ok_chunk = b"Software\x00CurveBook";
        clean_png.extend_from_slice(&u32::try_from(ok_chunk.len()).unwrap().to_be_bytes());
        clean_png.extend_from_slice(b"tEXt");
        clean_png.extend_from_slice(ok_chunk);
        clean_png.extend_from_slice(&[0u8; 4]);

        let root = TestDir::new("assets-raster-prov");
        root.write_bytes("assets/ui/bad.png", &bad_png);
        root.write_bytes("assets/ui/ok.png", &clean_png);
        root.write("assets/ui/data.svg", "<svg><image href=\"data:image/svg+xml;base64,PHN2Zz48dGl0bGU+R3JhcGhQYWQ8L3RpdGxlPjwvc3ZnPg==\"/></svg>");
        let md = "| Asset | Author | Source | Licence | Notes |\n|---|---|---|---|---|\n\
            | `assets/ui/bad.png` | CurveBook | Original | MIT | b |\n\
            | `assets/ui/ok.png` | CurveBook | Original | MIT | o |\n\
            | `assets/ui/data.svg` | CurveBook | Original | MIT | s |\n";
        let err = verify_repo_provenance(
            root.path(),
            &["assets/ui/bad.png", "assets/ui/ok.png", "assets/ui/data.svg"].map(String::from),
            md,
            "",
            "CurveBook",
        )
        .unwrap_err();
        assert!(err.contains("bad.png") && err.contains("originpro") && err.contains("data.svg") && err.contains("graphpad"), "{err}");
        assert!(!err.contains("ok.png"), "clean PNG must pass: {err}");

        let dist = TestDir::new("assets-raster-dist");
        dist.write_bytes("app/ok.png", &clean_png);
        dist.write_bytes("app/poly.bin", &bad_png);
        let cat = RepoAssetCatalog { allowed_sha256: BTreeSet::from([curvebook_platform::sha256::sha256_bytes(&clean_png)]) };
        let (_, dist_errs) = scan_dist_artefacts(&cat, dist.path()).unwrap();
        assert!(dist_errs.iter().any(|e| e.contains("poly.bin") && e.contains("originpro")), "{dist_errs:?}");
        assert!(!dist_errs.iter().any(|e| e.contains("ok.png")), "clean attributed PNG must pass dist scan: {dist_errs:?}");
    }

    #[test]
    fn verify_repo_provenance_rejects_missing_and_symlinked_tracked_files() {
        let root = TestDir::new("assets-provenance");
        let err_missing = verify_repo_provenance(root.path(), &[String::from("src/ghost.rs")], "", "", "CurveBook").unwrap_err();
        assert!(err_missing.contains("src/ghost.rs") && err_missing.contains("cannot stat tracked file"), "{err_missing}");

        #[cfg(unix)]
        {
            root.write_bytes("target_font.bin", b"wOF2font");
            std::os::unix::fs::symlink(root.join("target_font.bin"), root.join("linked.bin")).unwrap();
            let err_sym = verify_repo_provenance(root.path(), &[String::from("linked.bin")], "", "", "CurveBook").unwrap_err();
            assert!(err_sym.contains("linked.bin") && err_sym.contains("tracked symlink is forbidden"), "{err_sym}");
        }
    }
}
