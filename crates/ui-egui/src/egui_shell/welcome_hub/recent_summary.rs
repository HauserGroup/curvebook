//! Cached per-path project summary and embedded thumbnail extraction for the
//! Welcome Hub recent-files list (`R36.10`, `DP6`, `pitfalls.md` #20).
//!
//! Guarantees zero per-frame disk I/O: each path is probed at most once per
//! cache epoch (e.g., Welcome Hub open or document mutation), and archive
//! bytes are only re-read when the file's `(byte_len, mtime)` fingerprint changes.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use curvebook_doc::{ResultStatus, SheetSection};
use curvebook_engine::ExternalPathPolicy;
use curvebook_format::thumbnail::{MAX_THUMBNAIL_ARCHIVE_BYTES, extract_embedded_preview_png_bytes, extract_embedded_preview_png_file};
use curvebook_format::zip::{ZipIndex, ZipReadOptions};
use curvebook_format::{ArchiveManifest, MAX_MANIFEST_BYTES, is_unpacked_project_dir, native_archive_zip_limits};
use serde::Deserialize;

use crate::tr;

/// Maximum `.curvebook` / `.cbtemplate` archive size read in full for manifest + stale probing (`16 MiB`).
const MAX_RECENT_ARCHIVE_PROBE_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum `document.json` uncompressed size parsed for stale result counting (`8 MiB`).
const MAX_RECENT_DOC_PROBE_BYTES: u64 = 8 * 1024 * 1024;

/// Maximum pixel edge length for decoded Welcome Hub recent-project thumbnails.
pub(super) const RECENT_THUMBNAIL_PX: u32 = 96;

/// Maximum number of cached recent-path entries retained in memory.
const MAX_CACHED_ENTRIES: usize = 32;

/// Cheap OS metadata fingerprint used to avoid re-reading unchanged archives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RecentFileFingerprint {
    pub byte_len: u64,
    pub modified_nanos: Option<u128>,
}

/// Concise sheet and stale-result counts extracted from a recent `.curvebook` project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RecentProjectCounts {
    pub data: usize,
    pub info: usize,
    pub results: usize,
    pub graphs: usize,
    pub layouts: usize,
    pub stale: usize,
}

impl RecentProjectCounts {
    #[must_use]
    pub(crate) const fn is_empty(&self) -> bool {
        self.data == 0 && self.info == 0 && self.results == 0 && self.graphs == 0 && self.layouts == 0
    }
}

/// Cached summary + optional decoded RGBA thumbnail for one recent project path.
#[derive(Clone)]
pub(crate) struct RecentProjectSummary {
    pub fingerprint: Option<RecentFileFingerprint>,
    pub counts: Option<RecentProjectCounts>,
    pub thumbnail: Option<Arc<egui::ColorImage>>,
    pub file_available: bool,
    checked_epoch: u64,
}

impl RecentProjectSummary {
    fn fallback(file_available: bool, checked_epoch: u64) -> Self {
        Self { fingerprint: None, counts: None, thumbnail: None, file_available, checked_epoch }
    }
}

/// Session-scoped cache of [`RecentProjectSummary`] entries keyed by path string.
#[derive(Clone, Default)]
pub(crate) struct RecentSummaryCache {
    entries: HashMap<String, RecentProjectSummary>,
    textures: HashMap<String, (Option<RecentFileFingerprint>, egui::TextureHandle)>,
    #[cfg(test)]
    fs_probe_count: usize,
}

impl RecentSummaryCache {
    /// Look up or refresh the cached summary for `raw_path` under `epoch`.
    ///
    /// When `raw_path` was already checked at `epoch`, returns immediately with **zero**
    /// filesystem syscalls (`pitfalls.md` #20). When `epoch` advances, stats the file once
    /// and re-reads the archive only if `(byte_len, mtime)` changed.
    pub(crate) fn get_or_probe(&mut self, raw_path: &str, epoch: u64, policy: &ExternalPathPolicy) -> &RecentProjectSummary {
        if let Some(existing) = self.entries.get(raw_path)
            && existing.checked_epoch == epoch
        {
            return self.entries.get(raw_path).unwrap_or_else(|| unreachable_fallback());
        }

        if self.entries.len() >= MAX_CACHED_ENTRIES && !self.entries.contains_key(raw_path) {
            self.entries.clear();
            self.textures.clear();
        }

        let resolved_path = match resolve_readable_path(raw_path, policy) {
            Some(path) => path,
            None => {
                let entry = RecentProjectSummary::fallback(true, epoch);
                self.entries.insert(raw_path.to_owned(), entry);
                return self.entries.get(raw_path).unwrap_or_else(|| unreachable_fallback());
            }
        };

        #[cfg(test)]
        {
            self.fs_probe_count = self.fs_probe_count.saturating_add(1);
        }

        let current_fp = stat_fingerprint(&resolved_path);
        if let Some(existing) = self.entries.get_mut(raw_path)
            && existing.fingerprint == current_fp
            && existing.file_available == current_fp.is_some()
        {
            existing.checked_epoch = epoch;
            return self.entries.get(raw_path).unwrap_or_else(|| unreachable_fallback());
        }

        let probed = probe_recent_project_summary(&resolved_path, current_fp, epoch);
        self.entries.insert(raw_path.to_owned(), probed);
        self.entries.get(raw_path).unwrap_or_else(|| unreachable_fallback())
    }

    /// Resolve or lazily upload the `egui::TextureHandle` for a cached summary thumbnail.
    pub(crate) fn texture_for(&mut self, ctx: &egui::Context, raw_path: &str) -> Option<egui::TextureHandle> {
        let entry = self.entries.get(raw_path)?;
        let img = entry.thumbnail.as_ref()?;
        let fp = entry.fingerprint;
        if let Some((cached_fp, handle)) = self.textures.get(raw_path)
            && *cached_fp == fp
        {
            return Some(handle.clone());
        }
        let tex_name = format!("welcome_recent_thumb:{raw_path}");
        let handle = ctx.load_texture(tex_name, (**img).clone(), egui::TextureOptions::LINEAR);
        self.textures.insert(raw_path.to_owned(), (fp, handle.clone()));
        Some(handle)
    }

    #[cfg(test)]
    pub(crate) const fn fs_probe_count(&self) -> usize {
        self.fs_probe_count
    }
}

fn unreachable_fallback() -> &'static RecentProjectSummary {
    static FALLBACK: RecentProjectSummary =
        RecentProjectSummary { fingerprint: None, counts: None, thumbnail: None, file_available: false, checked_epoch: 0 };
    &FALLBACK
}

/// Fetch, update, and return the cached summary + optional thumbnail texture from `ctx` temp data.
pub(super) fn resolve_recent_card_data(
    ctx: &egui::Context,
    raw_path: &str,
    epoch: u64,
    policy: &ExternalPathPolicy,
) -> (RecentProjectSummary, Option<egui::TextureHandle>) {
    let cache_id = egui::Id::unique("egui_shell.welcome_recent_summary_cache");
    let mut cache = ctx.data_mut(|d| d.remove_temp::<RecentSummaryCache>(cache_id)).unwrap_or_default();
    let summary = cache.get_or_probe(raw_path, epoch, policy).clone();
    let texture = cache.texture_for(ctx, raw_path);
    ctx.data_mut(|d| d.insert_temp(cache_id, cache));
    (summary, texture)
}

fn resolve_readable_path(raw_path: &str, policy: &ExternalPathPolicy) -> Option<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    match policy {
        ExternalPathPolicy::Unconstrained => Some(PathBuf::from(trimmed)),
        ExternalPathPolicy::RejectExternal => None,
        ExternalPathPolicy::Workdir(guard) => guard.resolve(trimmed).ok(),
        ExternalPathPolicy::SplitRoots(roots) => roots.resolve_read(trimmed).ok(),
    }
}

fn stat_fingerprint(path: &Path) -> Option<RecentFileFingerprint> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        return None;
    }
    if ft.is_file() {
        let modified_nanos = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos());
        return Some(RecentFileFingerprint { byte_len: meta.len(), modified_nanos });
    }
    if ft.is_dir() && is_unpacked_project_dir(path) {
        let manifest_meta = std::fs::symlink_metadata(path.join("manifest.json")).ok()?;
        if manifest_meta.file_type().is_symlink() || !manifest_meta.file_type().is_file() {
            return None;
        }
        let modified_nanos = manifest_meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos());
        return Some(RecentFileFingerprint { byte_len: manifest_meta.len(), modified_nanos });
    }
    None
}

#[derive(Deserialize)]
struct DocumentStaleProbe {
    #[serde(default)]
    result_sheets: Vec<ResultStatusProbe>,
}

#[derive(Deserialize)]
struct ResultStatusProbe {
    #[serde(default)]
    status: ResultStatus,
}

fn counts_from_manifest(manifest: &ArchiveManifest) -> RecentProjectCounts {
    let mut counts = RecentProjectCounts::default();
    for entry in &manifest.sheets {
        match entry.section {
            SheetSection::Data => counts.data = counts.data.saturating_add(1),
            SheetSection::Info => counts.info = counts.info.saturating_add(1),
            SheetSection::Analyses => counts.results = counts.results.saturating_add(1),
            SheetSection::Graphs => counts.graphs = counts.graphs.saturating_add(1),
            SheetSection::Layouts => counts.layouts = counts.layouts.saturating_add(1),
        }
    }
    counts
}

fn count_stale_in_document_json(doc_bytes: &[u8]) -> usize {
    let Ok(probe) = serde_json::from_slice::<DocumentStaleProbe>(doc_bytes) else {
        return 0;
    };
    probe.result_sheets.iter().filter(|rs| matches!(rs.status, ResultStatus::Dirty | ResultStatus::ImportedStale)).count()
}

fn decode_png_to_color_image(png_bytes: &[u8]) -> Option<Arc<egui::ColorImage>> {
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let width = usize::try_from(info.width).ok()?;
    let height = usize::try_from(info.height).ok()?;
    if width == 0 || height == 0 || width > 256 || height > 256 {
        return None;
    }
    let buf_size = reader.output_buffer_size()?;
    if buf_size > 256 * 256 * 4 {
        return None;
    }
    let mut buf = vec![0_u8; buf_size];
    let frame = reader.next_frame(&mut buf).ok()?;
    let pixels = buf.get(..frame.buffer_size())?;
    let image = match frame.color_type {
        png::ColorType::Rgba => egui::ColorImage::from_rgba_unmultiplied([width, height], pixels),
        png::ColorType::Rgb => egui::ColorImage::from_rgb([width, height], pixels),
        png::ColorType::Grayscale => {
            let mut rgba = Vec::with_capacity(width.saturating_mul(height).saturating_mul(4));
            for &g in pixels {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
            egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba)
        }
        png::ColorType::GrayscaleAlpha => {
            let mut rgba = Vec::with_capacity(width.saturating_mul(height).saturating_mul(4));
            for &[g, a] in pixels.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[g, g, g, a]);
            }
            egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba)
        }
        png::ColorType::Indexed => return None,
    };
    Some(Arc::new(image))
}

fn is_native_archive_extension(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("curvebook") || ext.eq_ignore_ascii_case("cbtemplate"))
}

fn is_thumbnail_archive_extension(path: &Path) -> bool {
    is_native_archive_extension(path) || path.file_name().and_then(|n| n.to_str()).is_some_and(|name| name.to_ascii_lowercase().ends_with(".prism"))
}

pub(crate) fn probe_recent_project_summary(path: &Path, fingerprint: Option<RecentFileFingerprint>, checked_epoch: u64) -> RecentProjectSummary {
    let Some(fp) = fingerprint else {
        return RecentProjectSummary::fallback(false, checked_epoch);
    };

    if is_unpacked_project_dir(path) {
        return probe_unpacked_dir(path, fp, checked_epoch);
    }

    if is_native_archive_extension(path) && fp.byte_len <= MAX_RECENT_ARCHIVE_PROBE_BYTES {
        if let Ok(bytes) = std::fs::read(path) {
            let (counts, thumbnail) = probe_native_archive_bytes(&bytes);
            return RecentProjectSummary { fingerprint: Some(fp), counts, thumbnail, file_available: true, checked_epoch };
        }
        return RecentProjectSummary::fallback(false, checked_epoch);
    }

    let thumbnail = if is_thumbnail_archive_extension(path) && fp.byte_len <= MAX_THUMBNAIL_ARCHIVE_BYTES as u64 {
        extract_embedded_preview_png_file(path, RECENT_THUMBNAIL_PX).ok().flatten().and_then(|png| decode_png_to_color_image(&png))
    } else {
        None
    };

    RecentProjectSummary { fingerprint: Some(fp), counts: None, thumbnail, file_available: true, checked_epoch }
}

fn probe_unpacked_dir(dir: &Path, fp: RecentFileFingerprint, checked_epoch: u64) -> RecentProjectSummary {
    let Ok(confined) = curvebook_platform::confined_fs::ConfinedDir::open_ambient(dir) else {
        return RecentProjectSummary::fallback(false, checked_epoch);
    };
    let max_manifest = usize::try_from(MAX_MANIFEST_BYTES).unwrap_or(usize::MAX);
    let manifest_bytes = match confined.read_regular_file_bytes(Path::new("manifest.json"), max_manifest) {
        Ok(bytes) => bytes,
        Err(_) => return RecentProjectSummary { fingerprint: Some(fp), counts: None, thumbnail: None, file_available: true, checked_epoch },
    };
    let Ok(manifest) = serde_json::from_slice::<ArchiveManifest>(&manifest_bytes) else {
        return RecentProjectSummary { fingerprint: Some(fp), counts: None, thumbnail: None, file_available: true, checked_epoch };
    };
    let mut counts = counts_from_manifest(&manifest);
    if counts.results > 0
        && let Ok(doc_bytes) = confined.read_regular_file_bytes(Path::new("document.json"), MAX_RECENT_DOC_PROBE_BYTES as usize)
    {
        counts.stale = count_stale_in_document_json(&doc_bytes);
    }
    RecentProjectSummary { fingerprint: Some(fp), counts: Some(counts), thumbnail: None, file_available: true, checked_epoch }
}

fn probe_native_archive_bytes(bytes: &[u8]) -> (Option<RecentProjectCounts>, Option<Arc<egui::ColorImage>>) {
    let counts = ZipIndex::from_bytes_with_options(bytes, native_archive_zip_limits(), ZipReadOptions::strict()).ok().and_then(|mut zip| {
        let manifest_bytes = zip.read_entry_bounded("manifest.json", MAX_MANIFEST_BYTES).ok()??;
        let manifest: ArchiveManifest = serde_json::from_slice(&manifest_bytes).ok()?;
        let mut counts = counts_from_manifest(&manifest);
        if counts.results > 0
            && let Ok(Some(doc_bytes)) = zip.read_entry_bounded("document.json", MAX_RECENT_DOC_PROBE_BYTES)
        {
            counts.stale = count_stale_in_document_json(&doc_bytes);
        }
        Some(counts)
    });

    let thumbnail = extract_embedded_preview_png_bytes(bytes, RECENT_THUMBNAIL_PX).ok().flatten().and_then(|png| decode_png_to_color_image(&png));

    (counts, thumbnail)
}

fn format_count_part(count: usize, one_key: &str, many_key: &str, locale: &str) -> String {
    if count == 1 { tr(locale, one_key).to_owned() } else { tr(locale, many_key).replace("{n}", &count.to_string()) }
}

/// Format a concise, localized single-line summary for a recent project card.
#[must_use]
pub(crate) fn format_recent_summary_line(summary: &RecentProjectSummary, parent_hint: Option<&str>, locale: &str) -> String {
    if let Some(counts) = summary.counts {
        if counts.is_empty() {
            return tr(locale, "welcome.recent.empty_project").to_owned();
        }
        let mut parts = Vec::with_capacity(4);
        if counts.data > 0 {
            parts.push(format_count_part(counts.data, "welcome.recent.count_data_one", "welcome.recent.count_data", locale));
        }
        if counts.results > 0 {
            parts.push(format_count_part(counts.results, "welcome.recent.count_results_one", "welcome.recent.count_results", locale));
        }
        if counts.graphs > 0 {
            parts.push(format_count_part(counts.graphs, "welcome.recent.count_graphs_one", "welcome.recent.count_graphs", locale));
        }
        if counts.layouts > 0 {
            parts.push(format_count_part(counts.layouts, "welcome.recent.count_layouts_one", "welcome.recent.count_layouts", locale));
        }
        if !parts.is_empty() {
            return parts.join(" · ");
        }
        return tr(locale, "welcome.recent.empty_project").to_owned();
    }

    if !summary.file_available {
        return match parent_hint {
            Some(parent) if !parent.is_empty() => parent.to_owned(),
            _ => tr(locale, "welcome.recent.file_unavailable").to_owned(),
        };
    }

    parent_hint.unwrap_or_default().to_owned()
}

/// Format the localized stale-count badge text (e.g., `"2 stale"`), or `None` when zero.
#[must_use]
pub(crate) fn format_recent_stale_badge(summary: &RecentProjectSummary, locale: &str) -> Option<String> {
    let stale = summary.counts?.stale;
    if stale == 0 {
        return None;
    }
    Some(tr(locale, "welcome.recent.stale_badge").replace("{n}", &stale.to_string()))
}

/// Format the right-aligned status pill badge for a recent card: `(label, is_warning)`.
/// Returns a warning-toned stale badge when `stale > 0`, or a muted unavailable badge when
/// the file is missing/unreadable so status is never clipped by long folder paths.
#[must_use]
pub(crate) fn format_recent_status_badge(summary: &RecentProjectSummary, locale: &str) -> Option<(String, bool)> {
    if let Some(stale) = format_recent_stale_badge(summary, locale) {
        return Some((stale, true));
    }
    if !summary.file_available {
        return Some((tr(locale, "welcome.recent.unavailable_badge").to_owned(), false));
    }
    None
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use curvebook_doc::ResultStatus;
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_format::save_project_file_with_preview;
    use serde_json::json;

    use super::{RecentSummaryCache, format_recent_stale_badge, format_recent_status_badge, format_recent_summary_line};

    fn tiny_valid_png() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(Cursor::new(&mut out), 4, 4);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            if let Ok(mut writer) = encoder.write_header() {
                let data = [64_u8, 128, 220, 255].repeat(16);
                let _ = writer.write_image_data(&data);
            }
        }
        out
    }

    #[test]
    fn recent_summary_extracts_counts_stale_and_thumbnail_with_zero_per_frame_io() {
        let dir = std::env::temp_dir().join(format!("cb_r36_10_recent_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("assay.curvebook");

        let mut session = Session::new();
        let _ = session
            .execute(
                "sheet.createData",
                json!({ "sheet_id": "data-1", "title": "Dose Data", "kind": "xy", "cols": 2, "rows": 4, "auto_graph": true, "auto_info": false }),
            )
            .expect("create data");
        let _ = session.execute("table.setXCells", json!({ "sheet_id": "data-1", "values": [1.0, 2.0, 3.0, 4.0] })).expect("set x");
        let _ = session
            .execute(
                "table.setCells",
                json!({
                    "sheet_id": "data-1",
                    "edits": [
                        { "row": 0, "col": 0, "value": 10.0 },
                        { "row": 1, "col": 0, "value": 25.0 },
                        { "row": 2, "col": 0, "value": 48.0 },
                        { "row": 3, "col": 0, "value": 76.0 }
                    ]
                }),
            )
            .expect("set y");
        let _ = session
            .execute("analysis.run", json!({ "source_sheet_id": "data-1", "sheet_id": "res-1", "kind": "linear_regression" }))
            .expect("run analysis");
        let mut doc = session.document().clone();
        if let Some(rs) = doc.result_sheets.first_mut() {
            rs.status = ResultStatus::Dirty;
        }

        let png = tiny_valid_png();
        save_project_file_with_preview(&path, &doc, Some(&png)).expect("save archive");

        let path_str = path.to_string_lossy().into_owned();
        let mut cache = RecentSummaryCache::default();
        let policy = ExternalPathPolicy::Unconstrained;

        let first = cache.get_or_probe(&path_str, 1, &policy).clone();
        assert!(first.file_available);
        assert!(first.thumbnail.is_some());
        let counts = first.counts.expect("counts");
        assert_eq!(counts.data, 1);
        assert_eq!(counts.results, 1);
        assert_eq!(counts.graphs, 1);
        assert_eq!(counts.layouts, 0);
        assert_eq!(counts.stale, 1);
        assert_eq!(cache.fs_probe_count(), 1);

        // 20 subsequent frames at the same epoch perform zero filesystem syscalls.
        for _ in 0..20 {
            let cached = cache.get_or_probe(&path_str, 1, &policy);
            assert_eq!(cached.counts, Some(counts));
        }
        assert_eq!(cache.fs_probe_count(), 1);

        let en_line = format_recent_summary_line(&first, Some("assays"), "en");
        assert_eq!(en_line, "1 data · 1 result · 1 graph");
        let de_line = format_recent_summary_line(&first, Some("assays"), "de");
        assert_eq!(de_line, "1 Datentabelle · 1 Ergebnis · 1 Diagramm");
        assert_eq!(format_recent_stale_badge(&first, "en").as_deref(), Some("1 stale"));
        assert_eq!(format_recent_stale_badge(&first, "de").as_deref(), Some("1 veraltet"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_summary_falls_back_gracefully_for_missing_file_and_reject_policy() {
        let mut cache = RecentSummaryCache::default();
        let missing = "/nonexistent/curvebook_r36_10_missing.curvebook";
        let summary = cache.get_or_probe(missing, 1, &ExternalPathPolicy::Unconstrained).clone();
        assert!(!summary.file_available);
        assert!(summary.counts.is_none());
        assert!(summary.thumbnail.is_none());
        let line = format_recent_summary_line(&summary, Some("nonexistent"), "en");
        assert_eq!(line, "nonexistent");
        assert_eq!(format_recent_status_badge(&summary, "en"), Some((String::from("Unavailable"), false)));
        assert_eq!(format_recent_status_badge(&summary, "de"), Some((String::from("Nicht verfügbar"), false)));
        assert!(format_recent_stale_badge(&summary, "en").is_none());

        // RejectExternal never touches the filesystem.
        let mut guarded_cache = RecentSummaryCache::default();
        let guarded = guarded_cache.get_or_probe(missing, 1, &ExternalPathPolicy::RejectExternal).clone();
        assert_eq!(guarded_cache.fs_probe_count(), 0);
        assert_eq!(format_recent_summary_line(&guarded, Some("folder"), "en"), "folder");
    }
}
