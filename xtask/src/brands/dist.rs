//! Packaged distribution artefact and compliance-text brand scanners.

use std::path::Path;

use crate::scan_util::{DistScanStats, decode_text_or_skip, lower_ext, visit_zip_comments, words_has};

use super::{
    ADAPTED_WORDS, BRAND_WORDS, BrandHit, PRE_RENAME_WORDS, PrismPolicy, SUITE_WORDS, TokenScratch, check_html_metadata, dedup_tail_hits, emit_words,
    is_binary_asset_ext, is_corpus_path, is_forbidden_bundled_dir, scan_common_surface_text_checked, scan_suite_lines_with_scope, scan_text_lines,
    try_scan_doc_binary_metadata,
};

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

pub(super) fn scan_brand_bytes_checked(display: &str, bytes: &[u8], zip_only: bool, hits: &mut Vec<BrandHit>) -> Result<(), String> {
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

pub(super) fn scan_strict_label_words(source: &str, text: &str, include_adapted: bool, hits: &mut Vec<BrandHit>) {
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
