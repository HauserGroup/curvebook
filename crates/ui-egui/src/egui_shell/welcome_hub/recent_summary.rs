//! Cached per-path project summary and embedded thumbnail extraction for the
//! Welcome Hub recent-files list (`R36.10`, `DP6`, `pitfalls.md` #20).
//!
//! Guarantees zero per-frame disk I/O: each path is probed at most once per
//! cache epoch (e.g., Welcome Hub open or document mutation), and archive
//! bytes are only re-read when the file's `(byte_len, mtime)` fingerprint changes.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::UNIX_EPOCH;

use curvebook_doc::{ResultStatus, SheetSection};
use curvebook_engine::ExternalPathPolicy;
use curvebook_format::thumbnail::{MAX_THUMBNAIL_ARCHIVE_BYTES, extract_embedded_preview_png_bytes, extract_embedded_preview_png_file};
use curvebook_format::zip::{ZipIndex, ZipReadOptions};
use curvebook_format::{ArchiveManifest, MAX_MANIFEST_BYTES, is_unpacked_project_dir, native_archive_zip_limits};
use curvebook_platform::PlatformError;
use curvebook_platform::sync::RwLock;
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct RecentFileFingerprint {
    pub byte_len: u64,
    pub modified_nanos: Option<u128>,
    pub doc_byte_len: Option<u64>,
    pub doc_modified_nanos: Option<u128>,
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
        let Some(entry) = self.entries.get(raw_path) else {
            self.textures.remove(raw_path);
            return None;
        };
        let Some(img) = entry.thumbnail.as_ref() else {
            self.textures.remove(raw_path);
            return None;
        };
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

enum RecentProbeOutcome {
    Probed { raw_path: String, summary: RecentProjectSummary },
    Unchanged { raw_path: String, epoch: u64 },
}

struct PendingProbeGuard(Arc<AtomicUsize>);

impl PendingProbeGuard {
    fn acquire(counter: &Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(Arc::clone(counter))
    }
}

impl Drop for PendingProbeGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

struct RecentProbeRequest {
    raw_path: String,
    resolved_path: PathBuf,
    epoch: u64,
    prev_fp: Option<RecentFileFingerprint>,
    prev_available: Option<bool>,
    ctx_wake: egui::Context,
    _job_guard: PendingProbeGuard,
}

#[derive(Default)]
struct RecentProbeWorkerResults {
    completed: Vec<RecentProbeOutcome>,
    in_flight: HashSet<(String, u64)>,
}

struct RecentProbeWorkerOwner {
    tx: RwLock<Option<mpsc::SyncSender<RecentProbeRequest>>>,
    results: Arc<RwLock<RecentProbeWorkerResults>>,
    pending_jobs: Arc<AtomicUsize>,
    join: RwLock<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for RecentProbeWorkerOwner {
    fn drop(&mut self) {
        if let Ok(mut tx_guard) = self.tx.write_or_recover() {
            let _ = tx_guard.take();
        }
        let handle = self.join.write_or_recover().ok().and_then(|mut guard| guard.take());
        if let Some(join_handle) = handle
            && join_handle.thread().id() != std::thread::current().id()
        {
            let _ = join_handle.join();
        }
    }
}

#[derive(Clone)]
struct RecentProbeWorkerHandle {
    owner: Arc<RecentProbeWorkerOwner>,
}

impl RecentProbeWorkerHandle {
    fn try_get(ctx: &egui::Context) -> Option<Self> {
        ctx.data(|d| d.get_temp::<Self>(egui::Id::unique("egui_shell.welcome_recent_probe_worker")))
    }

    fn get_or_spawn(ctx: &egui::Context) -> Option<Self> {
        let worker_id = egui::Id::unique("egui_shell.welcome_recent_probe_worker");
        if let Some(existing) = ctx.data(|d| d.get_temp::<Self>(worker_id)) {
            return Some(existing);
        }
        let (tx, rx) = mpsc::sync_channel::<RecentProbeRequest>(MAX_CACHED_ENTRIES);
        let results = Arc::new(RwLock::named("welcome_recent_probe_results", RecentProbeWorkerResults::default()));
        let results_bg = Arc::clone(&results);
        let pending_jobs = Arc::new(AtomicUsize::new(0));
        let join_handle = std::thread::Builder::new()
            .name(String::from("cb-welcome-recent-probe"))
            .spawn(move || {
                while let Ok(req) = rx.recv() {
                    let key = (req.raw_path.clone(), req.epoch);
                    let current_fp = stat_fingerprint(&req.resolved_path);
                    let unchanged = req.prev_fp.is_some() && req.prev_fp == current_fp && req.prev_available == Some(current_fp.is_some());
                    let outcome = if unchanged {
                        RecentProbeOutcome::Unchanged { raw_path: req.raw_path, epoch: req.epoch }
                    } else {
                        let summary = probe_recent_project_summary(&req.resolved_path, current_fp, req.epoch);
                        RecentProbeOutcome::Probed { raw_path: req.raw_path, summary }
                    };
                    if let Ok(mut guard) = results_bg.write_or_recover() {
                        guard.in_flight.remove(&key);
                        if guard.completed.len() >= MAX_CACHED_ENTRIES {
                            let _ = guard.completed.try_remove(0);
                        }
                        guard.completed.push(outcome);
                    }
                    req.ctx_wake.request_repaint();
                }
            })
            .ok()?;
        let handle = Self {
            owner: Arc::new(RecentProbeWorkerOwner {
                tx: RwLock::named("welcome_recent_probe_tx", Some(tx)),
                results,
                pending_jobs,
                join: RwLock::named("welcome_recent_probe_join", Some(join_handle)),
            }),
        };
        ctx.data_mut(|d| d.insert_temp(worker_id, handle.clone()));
        Some(handle)
    }

    fn drain_completed(&self, cache: &mut RecentSummaryCache) {
        let Ok(mut guard) = self.owner.results.write_or_recover() else {
            return;
        };
        if guard.completed.is_empty() {
            return;
        }
        for outcome in guard.completed.drain(..) {
            match outcome {
                RecentProbeOutcome::Probed { raw_path, summary } => {
                    if cache.entries.len() >= MAX_CACHED_ENTRIES && !cache.entries.contains_key(&raw_path) {
                        cache.entries.clear();
                        cache.textures.clear();
                    }
                    if summary.thumbnail.is_none() {
                        cache.textures.remove(&raw_path);
                    }
                    cache.entries.insert(raw_path, summary);
                }
                RecentProbeOutcome::Unchanged { raw_path, epoch } => {
                    if let Some(existing) = cache.entries.get_mut(&raw_path) {
                        existing.checked_epoch = epoch;
                    }
                }
            }
        }
    }

    fn enqueue_if_idle(
        &self,
        raw_path: &str,
        resolved_path: PathBuf,
        epoch: u64,
        prev_fp: Option<RecentFileFingerprint>,
        prev_available: Option<bool>,
        ctx: &egui::Context,
    ) {
        let key = (raw_path.to_owned(), epoch);
        {
            let Ok(mut guard) = self.owner.results.write_or_recover() else {
                return;
            };
            if guard.in_flight.contains(&key) || guard.in_flight.len() >= MAX_CACHED_ENTRIES {
                return;
            }
            guard.in_flight.insert(key.clone());
        }
        let req = RecentProbeRequest {
            raw_path: raw_path.to_owned(),
            resolved_path,
            epoch,
            prev_fp,
            prev_available,
            ctx_wake: ctx.clone(),
            _job_guard: PendingProbeGuard::acquire(&self.owner.pending_jobs),
        };
        let sent = self.owner.tx.read_or_recover().ok().and_then(|tx| tx.as_ref().map(|sender| sender.try_send(req).is_ok())).unwrap_or(false);
        if !sent && let Ok(mut guard) = self.owner.results.write_or_recover() {
            guard.in_flight.remove(&key);
        }
    }
}

/// Return `true` when any Welcome Hub recent-project background probe is in flight or awaiting UI drain.
#[must_use]
pub fn welcome_recent_probe_busy(ctx: &egui::Context) -> bool {
    let Some(worker) = RecentProbeWorkerHandle::try_get(ctx) else {
        return false;
    };
    if worker.owner.pending_jobs.load(Ordering::Acquire) > 0 {
        return true;
    }
    worker.owner.results.read_or_recover().is_ok_and(|g| !g.in_flight.is_empty() || !g.completed.is_empty())
}

/// Fetch, update, and return the cached summary + optional thumbnail texture from `ctx` temp data.
///
/// Offloads filesystem metadata/archive probing to a bounded background worker thread (`CB-1287`)
/// unless synchronous probing is explicitly requested for deterministic headless screenshots.
pub(super) fn resolve_recent_card_data(
    ctx: &egui::Context,
    raw_path: &str,
    epoch: u64,
    policy: &ExternalPathPolicy,
) -> (RecentProjectSummary, Option<egui::TextureHandle>) {
    let cache_id = egui::Id::unique("egui_shell.welcome_recent_summary_cache");
    let mut cache = ctx.data_mut(|d| d.remove_temp::<RecentSummaryCache>(cache_id)).unwrap_or_default();
    let sync_probe = ctx.data(|d| d.get_temp::<bool>(egui::Id::NULL.with("cb.welcome_sync_probe"))).unwrap_or(false);
    let summary = if sync_probe {
        cache.get_or_probe(raw_path, epoch, policy).clone()
    } else {
        let worker = RecentProbeWorkerHandle::get_or_spawn(ctx);
        if let Some(ref w) = worker {
            w.drain_completed(&mut cache);
        }
        if let Some(existing) = cache.entries.get(raw_path)
            && existing.checked_epoch == epoch
        {
            existing.clone()
        } else if let Some(resolved_path) = resolve_readable_path(raw_path, policy) {
            let prev = cache.entries.get(raw_path).cloned();
            if let Some(ref w) = worker {
                w.enqueue_if_idle(
                    raw_path,
                    resolved_path,
                    epoch,
                    prev.as_ref().and_then(|p| p.fingerprint),
                    prev.as_ref().map(|p| p.file_available),
                    ctx,
                );
                prev.unwrap_or_else(|| RecentProjectSummary::fallback(true, epoch))
            } else {
                cache.get_or_probe(raw_path, epoch, policy).clone()
            }
        } else {
            let entry = RecentProjectSummary::fallback(true, epoch);
            if cache.entries.len() >= MAX_CACHED_ENTRIES && !cache.entries.contains_key(raw_path) {
                cache.entries.clear();
                cache.textures.clear();
            }
            cache.entries.insert(raw_path.to_owned(), entry.clone());
            entry
        }
    };
    let texture = cache.texture_for(ctx, raw_path);
    crate::egui_shell::insert_temp_gc(ctx, cache_id, cache);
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
        return Some(RecentFileFingerprint { byte_len: meta.len(), modified_nanos, doc_byte_len: None, doc_modified_nanos: None });
    }
    if ft.is_dir() && is_unpacked_project_dir(path) {
        let manifest_meta = std::fs::symlink_metadata(path.join("manifest.json")).ok()?;
        if manifest_meta.file_type().is_symlink() || !manifest_meta.file_type().is_file() {
            return None;
        }
        let modified_nanos = manifest_meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos());
        let (doc_byte_len, doc_modified_nanos) = match std::fs::symlink_metadata(path.join("document.json")) {
            Ok(doc_meta) => {
                let dft = doc_meta.file_type();
                if dft.is_symlink() || !dft.is_file() {
                    return None;
                }
                let doc_mod = doc_meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos());
                (Some(doc_meta.len()), doc_mod)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (None, None),
            Err(_) => return None,
        };
        return Some(RecentFileFingerprint { byte_len: manifest_meta.len(), modified_nanos, doc_byte_len, doc_modified_nanos });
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
        match curvebook_platform::fs::read_regular_file_bytes_no_symlink_if_exists(path, MAX_RECENT_ARCHIVE_PROBE_BYTES as usize) {
            Ok(Some(bytes)) => {
                let (counts, thumbnail) = probe_native_archive_bytes(&bytes);
                return RecentProjectSummary { fingerprint: Some(fp), counts, thumbnail, file_available: true, checked_epoch };
            }
            Err(PlatformError::FileTooLarge { .. }) => {
                return RecentProjectSummary { fingerprint: Some(fp), counts: None, thumbnail: None, file_available: true, checked_epoch };
            }
            Ok(None) | Err(_) => {
                return RecentProjectSummary::fallback(false, checked_epoch);
            }
        }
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

    #[test]
    fn cb_1318_unpacked_dir_fingerprint_tracks_document_json() {
        let dir = std::env::temp_dir().join(format!("cb_1318_unpacked_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let proj_dir = dir.join("study.curvebook.d");
        let _ = std::fs::create_dir_all(&proj_dir);

        let mut session = Session::new();
        let _ = session
            .execute(
                "sheet.createData",
                json!({ "sheet_id": "data-1", "title": "Data", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
            )
            .expect("create data");
        let _ = session.execute("table.setXCells", json!({ "sheet_id": "data-1", "values": [1.0, 2.0, 3.0] })).expect("set x");
        let _ = session.execute("table.setCells", json!({ "sheet_id": "data-1", "rows": [[2.0], [4.0], [6.0]] })).expect("set y");
        let _ = session
            .execute("analysis.run", json!({ "source_sheet_id": "data-1", "sheet_id": "res-1", "kind": "linear_regression" }))
            .expect("run analysis");

        let mut doc = session.document().clone();
        if let Some(rs) = doc.result_sheets.first_mut() {
            rs.status = ResultStatus::Dirty;
        }
        curvebook_format::save_project_unpacked_dir(&doc, &proj_dir).expect("save unpacked dir");

        let path_str = proj_dir.to_string_lossy().into_owned();
        let mut cache = RecentSummaryCache::default();
        let policy = ExternalPathPolicy::Unconstrained;

        let first = cache.get_or_probe(&path_str, 1, &policy).clone();
        assert_eq!(first.counts.expect("counts").stale, 1);

        // Update only document.json to UpToDate without modifying manifest.json.
        if let Some(rs) = doc.result_sheets.first_mut() {
            rs.status = ResultStatus::UpToDate;
        }
        let doc_json = serde_json::to_vec(&doc).expect("serialize doc");
        std::fs::write(proj_dir.join("document.json"), doc_json).expect("overwrite document.json");

        let second = cache.get_or_probe(&path_str, 2, &policy).clone();
        assert_eq!(second.counts.expect("counts").stale, 0, "CB-1318: document.json update must invalidate unpacked-dir fingerprint");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn cb_1281_probe_rejects_toctou_symlink_swap() {
        let dir = std::env::temp_dir().join(format!("cb_1281_toctou_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let target_archive = dir.join("real.curvebook");
        let symlink_path = dir.join("swapped.curvebook");

        let mut session = Session::new();
        let _ =
            session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "xy", "cols": 1, "rows": 2 })).expect("create data");
        curvebook_format::save_project_file(&target_archive, session.document()).expect("save archive");
        std::os::unix::fs::symlink(&target_archive, &symlink_path).expect("symlink");

        // Simulate TOCTOU: fingerprint was captured before the path was swapped to a symlink.
        let fake_fp = super::RecentFileFingerprint { byte_len: 128, ..Default::default() };
        let summary = super::probe_recent_project_summary(&symlink_path, Some(fake_fp), 1);
        assert!(!summary.file_available, "CB-1281: probe must reject symlinked archive without following it");
        assert!(summary.counts.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cb_1287_resolve_recent_card_data_offloads_to_background_worker() {
        let dir = std::env::temp_dir().join(format!("cb_1287_async_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("bg_probe.curvebook");

        let mut session = Session::new();
        let _ =
            session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "xy", "cols": 1, "rows": 2 })).expect("create data");
        let png = tiny_valid_png();
        save_project_file_with_preview(&path, session.document(), Some(&png)).expect("save archive");

        let path_str = path.to_string_lossy().into_owned();
        let ctx = egui::Context::default();
        let policy = ExternalPathPolicy::Unconstrained;

        // First call returns immediately with placeholder (never blocks UI thread on ZIP/PNG decode) and starts worker.
        let (initial, _) = super::resolve_recent_card_data(&ctx, &path_str, 1, &policy);
        assert!(initial.file_available);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while super::welcome_recent_probe_busy(&ctx) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let _ = super::resolve_recent_card_data(&ctx, &path_str, 1, &policy);
        }
        let (ready, tex) = super::resolve_recent_card_data(&ctx, &path_str, 1, &policy);
        assert_eq!(ready.counts.expect("counts").data, 1);
        assert!(tex.is_some(), "CB-1287: background probe must deliver decoded thumbnail");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_summary_drops_stale_texture_preserves_full_cache_updates_and_gcs_on_leave() {
        let ctx = egui::Context::default();
        crate::egui_shell::EguiMemoryGc::ensure_registered(&ctx);
        let mut cache = RecentSummaryCache::default();
        let img = std::sync::Arc::new(egui::ColorImage::filled([4, 4], egui::Color32::WHITE));
        let path_a = String::from("/tmp/recent_a.curvebook");
        cache.entries.insert(
            path_a.clone(),
            super::RecentProjectSummary {
                fingerprint: Some(super::RecentFileFingerprint { byte_len: 10, ..Default::default() }),
                counts: None,
                thumbnail: Some(img),
                file_available: true,
                checked_epoch: 1,
            },
        );
        assert!(cache.texture_for(&ctx, &path_a).is_some());
        assert!(cache.textures.contains_key(&path_a));

        // Removing thumbnail from entry must evict stale TextureHandle on next `texture_for`.
        if let Some(entry) = cache.entries.get_mut(&path_a) {
            entry.thumbnail = None;
        }
        assert!(cache.texture_for(&ctx, &path_a).is_none());
        assert!(!cache.textures.contains_key(&path_a), "stale TextureHandle must be removed when entry.thumbnail is None");

        // Fill cache to MAX_CACHED_ENTRIES and verify `drain_completed` updates an existing path
        // (both Unchanged and Probed) without wiping the cache.
        for idx in 1..super::MAX_CACHED_ENTRIES {
            let p = format!("/tmp/recent_{idx}.curvebook");
            cache.entries.insert(p, super::RecentProjectSummary::fallback(true, 1));
        }
        assert_eq!(cache.entries.len(), super::MAX_CACHED_ENTRIES);

        let worker = super::RecentProbeWorkerHandle::get_or_spawn(&ctx).expect("spawn recent worker");
        if let Ok(mut guard) = worker.owner.results.write_or_recover() {
            guard.completed.push(super::RecentProbeOutcome::Unchanged { raw_path: path_a.clone(), epoch: 2 });
            guard
                .completed
                .push(super::RecentProbeOutcome::Probed { raw_path: path_a.clone(), summary: super::RecentProjectSummary::fallback(true, 3) });
        }
        worker.drain_completed(&mut cache);
        assert_eq!(cache.entries.len(), super::MAX_CACHED_ENTRIES, "updating an existing path at cap must not wipe cache");
        assert_eq!(cache.entries.get(&path_a).map(|e| e.checked_epoch), Some(3));

        // Registering via `resolve_recent_card_data` puts RecentSummaryCache under EguiMemoryGc so
        // leaving Welcome Hub frees it after an omitted frame.
        let cache_id = egui::Id::unique("egui_shell.welcome_recent_summary_cache");
        let policy = ExternalPathPolicy::RejectExternal;
        let mut out1 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = super::resolve_recent_card_data(ui.ctx(), &path_a, 1, &policy);
        });
        out1.textures_delta.clear();
        assert!(ctx.data(|d| d.get_temp::<RecentSummaryCache>(cache_id).is_some()));

        let mut out2 = ctx.run_ui(egui::RawInput::default(), |_ui| {});
        out2.textures_delta.clear();
        assert!(
            ctx.data(|d| d.get_temp::<RecentSummaryCache>(cache_id).is_none()),
            "EguiMemoryGc must evict RecentSummaryCache after leaving Welcome Hub"
        );
    }
}
