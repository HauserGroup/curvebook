//! Acyclic recursive dist-tree and nested ZIP-container walker (`scan_util` -> `dist_walker`).
//!
//! Each hygiene scanner (`brands`, `cleanroom`, `assets`) and the combined release/docs-site
//! scanner implements [`DistScanVisitor`] so no scanner depends back on `release_scan`.

use std::path::Path;

use crate::scan_util::{DistScanStats, MAX_DIST_SCAN_BYTES, ZipOpenError, is_zip_container, open_zip_at_depth, walk_dist_entries};
use crate::zip_read::ZipArchive;

/// Visitor hooks driven by [`walk_dist_tree`], [`walk_bytes`], and [`walk_zip_bytes`].
pub(crate) trait DistScanVisitor {
    /// Per-file / per-entry state threaded from head checks into leaf and nested-ZIP traversal.
    type FileToken;

    /// Inspect a top-level file's relative path before reading its bytes.
    /// Return `None` to skip reading the file.
    fn on_file_head(&mut self, rel: &str) -> Option<Self::FileToken>;

    /// Handle an I/O or size-cap error reading a top-level file.
    fn on_read_error(&mut self, rel: &str, _token: &Self::FileToken, err: String) -> Result<(), String> {
        Err(format!("read file `{rel}`: {err}"))
    }

    /// Inspect top-level file bytes before recursive leaf/ZIP traversal (e.g., text secret scan).
    fn on_top_level_bytes(&mut self, _rel: &str, _full: &Path, _bytes: &[u8], _token: &Self::FileToken) -> Result<(), String> {
        Ok(())
    }

    /// Inspect leaf bytes at `depth`. Returns `Some(zip_token)` if ZIP recursion should proceed
    /// when `is_zip` is `true` (or for extra-ZIP extensions).
    fn on_leaf_bytes(
        &mut self,
        display: &str,
        bytes: &[u8],
        depth: usize,
        is_zip: bool,
        token: &Self::FileToken,
    ) -> Result<Option<Self::FileToken>, String>;

    /// Handle a failed ZIP open when `is_zip` was `true`.
    fn on_zip_error(
        &mut self,
        display: &str,
        _bytes: &[u8],
        _token: &Self::FileToken,
        _zip_token: &Option<Self::FileToken>,
        err: ZipOpenError,
    ) -> Result<(), String> {
        Err(format_zip_open_err(display, err))
    }

    /// Inspect non-ZIP leaf bytes at `depth`.
    fn on_non_zip_bytes(&mut self, _display: &str, _bytes: &[u8], _depth: usize, _token: &Self::FileToken) -> Result<(), String> {
        Ok(())
    }

    /// Return `Some(token)` if a non-standard ZIP extension should still be opened as a ZIP.
    fn extra_zip_token(&self, _display: &str, _token: &Self::FileToken, _zip_token: &Option<Self::FileToken>) -> Option<Self::FileToken> {
        None
    }

    /// Handle a failed ZIP open for an extra-ZIP extension.
    fn on_extra_zip_error(&mut self, display: &str, err: ZipOpenError) -> Result<(), String> {
        Err(format_zip_open_err(display, err))
    }

    /// Inspect archive and entry comments on an opened ZIP container.
    fn on_zip_comments(&mut self, _display: &str, _zip: &ZipArchive, _token: &Self::FileToken) {}

    /// Whether entries inside this ZIP container increment `DistScanStats::archive_entries`.
    fn count_archive_entry(&self, _token: &Self::FileToken) -> bool {
        true
    }

    /// Inspect a ZIP member path before recursing into its bytes.
    /// Return `None` to skip recursing into the member's bytes.
    fn on_zip_entry_head(&mut self, entry_display: &str, entry_name: &str, parent_token: &Self::FileToken) -> Option<Self::FileToken>;
}

/// Format a [`ZipOpenError`] with the canonical dist-scanner diagnostic wording.
pub(crate) fn format_zip_open_err(display: &str, err: ZipOpenError) -> String {
    match err {
        ZipOpenError::MaxDepth => format!("{display}: nested archive depth exceeded (max depth 2)"),
        ZipOpenError::Invalid(e) => format!("cannot inspect archive `{display}`: {e}"),
    }
}

/// Walk regular files under `dist_dir`, invoking `visitor` on each included file and recursing
/// into nested ZIP containers.
pub(crate) fn walk_dist_tree<V: DistScanVisitor>(
    dist_dir: &Path,
    include_rel: impl Fn(&str) -> bool,
    visitor: &mut V,
) -> Result<DistScanStats, String> {
    let mut stats = DistScanStats::default();
    walk_dist_entries(dist_dir, |rel, full| {
        if !include_rel(rel) {
            return Ok(());
        }
        stats.files += 1;
        let Some(token) = visitor.on_file_head(rel) else {
            return Ok(());
        };
        let bytes = match curvebook_platform::fs::read_regular_file_bytes(full, MAX_DIST_SCAN_BYTES) {
            Ok(b) => b,
            Err(e) => return visitor.on_read_error(rel, &token, e.to_string()),
        };
        visitor.on_top_level_bytes(rel, full, &bytes, &token)?;
        walk_bytes(rel, &bytes, 0, token, visitor, &mut stats)
    })?;
    Ok(stats)
}

/// [`walk_dist_tree`] for the `cleanroom`/`brands` gates' `dist/` scans, minus release tarballs
/// (`*.tar.gz`/`*.tgz`): `cargo xtask release-scan` unpacks those and scans every member, while these
/// gates can only see the compressed stream and failed on every real package (CB-1131).
pub(crate) fn walk_dist_tree_except_release_tarballs<V: DistScanVisitor>(dist_dir: &Path, visitor: &mut V) -> Result<DistScanStats, String> {
    let skipped = std::cell::Cell::new(0usize);
    let stats = walk_dist_tree(
        dist_dir,
        |rel| {
            let tarball = [".tar.gz", ".tgz"].iter().any(|ext| rel.to_ascii_lowercase().ends_with(ext));
            skipped.set(skipped.get() + usize::from(tarball));
            !tarball
        },
        visitor,
    )?;
    if skipped.get() > 0 {
        eprintln!("note: skipped {} release tarball(s) in {}; scan them with `cargo xtask release-scan <dir>`", skipped.get(), dist_dir.display());
    }
    Ok(stats)
}

/// Open `bytes` directly as a ZIP container at `depth` and walk its children with `visitor`.
pub(crate) fn walk_zip_bytes<V: DistScanVisitor>(
    display: &str,
    bytes: &[u8],
    depth: usize,
    token: V::FileToken,
    visitor: &mut V,
    stats: &mut DistScanStats,
) -> Result<(), String> {
    let zip = open_zip_at_depth(bytes, depth).map_err(|e| format_zip_open_err(display, e))?;
    walk_zip_children(display, &zip, depth, token, visitor, stats)
}

/// Inspect `bytes` at `depth` with `visitor`, descending into ZIP containers when detected.
pub(crate) fn walk_bytes<V: DistScanVisitor>(
    display: &str,
    bytes: &[u8],
    depth: usize,
    token: V::FileToken,
    visitor: &mut V,
    stats: &mut DistScanStats,
) -> Result<(), String> {
    let is_zip = is_zip_container(display, bytes, &[]);
    let zip_token = visitor.on_leaf_bytes(display, bytes, depth, is_zip, &token)?;
    if is_zip {
        match open_zip_at_depth(bytes, depth) {
            Ok(zip) => {
                if let Some(zt) = zip_token {
                    walk_zip_children(display, &zip, depth, zt, visitor, stats)?;
                }
            }
            Err(err) => visitor.on_zip_error(display, bytes, &token, &zip_token, err)?,
        }
        return Ok(());
    }
    visitor.on_non_zip_bytes(display, bytes, depth, &token)?;
    if let Some(extra_zt) = visitor.extra_zip_token(display, &token, &zip_token) {
        match open_zip_at_depth(bytes, depth) {
            Ok(zip) => walk_zip_children(display, &zip, depth, extra_zt, visitor, stats)?,
            Err(err) => visitor.on_extra_zip_error(display, err)?,
        }
    }
    Ok(())
}

fn walk_zip_children<V: DistScanVisitor>(
    display: &str,
    zip: &ZipArchive,
    depth: usize,
    token: V::FileToken,
    visitor: &mut V,
    stats: &mut DistScanStats,
) -> Result<(), String> {
    visitor.on_zip_comments(display, zip, &token);
    for (name, entry_bytes) in zip.iter() {
        if visitor.count_archive_entry(&token) {
            stats.archive_entries += 1;
        }
        let entry_display = format!("{display}!{name}");
        if let Some(child_token) = visitor.on_zip_entry_head(&entry_display, name, &token) {
            walk_bytes(&entry_display, entry_bytes, depth + 1, child_token, visitor, stats)?;
        }
    }
    Ok(())
}
