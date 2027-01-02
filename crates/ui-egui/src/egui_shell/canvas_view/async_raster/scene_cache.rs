//! Compiled `ChartScene` LRU cache, recursive sheet content-revision hashing, and deleted-sheet pruning.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::Arc;

use curvebook_chart::ChartScene;
use curvebook_doc::{ProjectDocument, SheetId};
use egui::Id;

use crate::UiApp;

use super::super::spatial_hover::{PlottedPointSpatialIndex, detect_colorbar_region};
use super::gallery_thumb::{GalleryThumbLruCache, gallery_thumb_lru_id};
use super::{AsyncRasterWorkerHandle, CachedCompiledScene};

const MAX_COMPILED_SCENE_CACHE: usize = 32;
const MAX_COMPILED_SCENE_CACHE_BYTES: usize = 256 << 20;

const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0100_0000_01b3;

struct FnvWriter(u64);

impl FnvWriter {
    const fn new() -> Self {
        Self(FNV1A_OFFSET_BASIS)
    }

    fn write_u64(&mut self, val: u64) {
        let _ = self.write_all(&val.to_le_bytes());
    }

    fn write_tag(&mut self, tag: u8) {
        let _ = self.write_all(&[tag]);
    }
}

impl Write for FnvWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut h = self.0;
        for &b in buf {
            h ^= u64::from(b);
            h = h.wrapping_mul(FNV1A_PRIME);
        }
        self.0 = h;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Default)]
struct SheetContentRevCache {
    mutation_seq: u64,
    /// Project file the cached scenes were compiled for (`{{file:name}}` hooks read it).
    file_path: Option<std::path::PathBuf>,
    global_hash: u64,
    live_sheets_sig: u64,
    live_sheets_initialized: bool,
    revs: HashMap<SheetId, u64>,
}

fn compute_live_canvas_sheets_sig(doc: &ProjectDocument) -> u64 {
    let mut w = FnvWriter::new();
    w.write_u64(doc.graph_sheets.len() as u64);
    for g in &doc.graph_sheets {
        let _ = w.write_all(g.id.as_str().as_bytes());
        w.write_tag(0);
    }
    w.write_u64(doc.layout_sheets.len() as u64);
    for l in &doc.layout_sheets {
        let _ = w.write_all(l.id.as_str().as_bytes());
        w.write_tag(0);
    }
    w.0
}

fn sheet_content_rev_cache_id() -> Id {
    Id::unique("egui_shell.sheet_content_rev_cache")
}

fn hash_global_scene_context(doc: &ProjectDocument) -> u64 {
    let mut w = FnvWriter::new();
    let _ = serde_json::to_writer(&mut w, &doc.figure_style);
    w.write_tag(0xff);
    let _ = serde_json::to_writer(&mut w, &doc.axis_link_groups);
    w.write_tag(0xfe);
    w.write_u64(doc.image_assets.len() as u64);
    for asset in &doc.image_assets {
        let _ = w.write_all(asset.asset_id.as_bytes());
        w.write_u64(asset.bytes.len() as u64);
    }
    w.0
}

fn hash_single_sheet_payload(doc: &ProjectDocument, sheet_id: &SheetId) -> u64 {
    let mut w = FnvWriter::new();
    if let Some(ds) = doc.data_sheet(sheet_id) {
        w.write_tag(1);
        let _ = w.write_all(ds.title.as_bytes());
        w.write_tag(u8::from(ds.frozen));
        let _ = serde_json::to_writer(&mut w, &ds.archetype);
    } else if let Some(info) = doc.info_sheet(sheet_id) {
        w.write_tag(2);
        let _ = w.write_all(info.title.as_bytes());
        let _ = serde_json::to_writer(&mut w, &info.constants);
    } else if let Some(rs) = doc.result_sheet(sheet_id) {
        w.write_tag(3);
        let _ = w.write_all(rs.title().as_bytes());
        let _ = serde_json::to_writer(&mut w, &rs.status);
        let _ = serde_json::to_writer(&mut w, &rs.tabs);
        let _ = serde_json::to_writer(&mut w, &rs.fitted_curves);
        let _ = serde_json::to_writer(&mut w, &rs.pairwise_comparisons);
        let _ = serde_json::to_writer(&mut w, &rs.comparison_cells);
        let _ = serde_json::to_writer(&mut w, &rs.analyzable_data);
    } else if let Some(gs) = doc.graph_sheet(sheet_id) {
        w.write_tag(4);
        let _ = w.write_all(gs.title.as_bytes());
        let _ = serde_json::to_writer(&mut w, &gs.spec);
    } else if let Some(ls) = doc.layout_sheet(sheet_id) {
        w.write_tag(5);
        let _ = w.write_all(ls.title.as_bytes());
        let _ = serde_json::to_writer(&mut w, &ls.spec);
    } else {
        w.write_tag(0);
    }
    w.0
}

fn compute_sheet_content_rev_recursive(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    cache: &mut SheetContentRevCache,
    visiting: &mut HashSet<SheetId>,
) -> u64 {
    if let Some(&cached) = cache.revs.get(sheet_id) {
        return cached;
    }
    if !visiting.insert(sheet_id.clone()) {
        return 0;
    }
    let mut w = FnvWriter::new();
    w.write_u64(cache.global_hash);
    let _ = w.write_all(sheet_id.as_str().as_bytes());
    w.write_u64(hash_single_sheet_payload(doc, sheet_id));

    let mut deps = doc.upstream_dependencies(sheet_id);
    // Include peer graphs in any shared axis link group so linked-axis rescales invalidate this graph,
    // and include ResultSheets sourced from this graph's data table(s) so editing or deleting a
    // survival/volcano/diagnostic analysis invalidates the cached figure (`CB-1840`).
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        for group in &doc.axis_link_groups {
            if group.members.iter().any(|gid| gid == sheet_id) {
                // Hash peers here instead of recursing: linked graphs depend on each other, and a peer
                // visited from inside this graph would be cached without this graph's data.
                for peer in group.members.iter().filter(|peer| *peer != sheet_id) {
                    let _ = w.write_all(peer.as_str().as_bytes());
                    w.write_u64(hash_single_sheet_payload(doc, peer));
                    deps.extend(doc.upstream_dependencies(peer));
                }
            }
        }
        let mut source_data_ids: HashSet<&SheetId> = HashSet::new();
        if doc.data_sheet(&gs.spec.primary_source_sheet_id).is_some() {
            source_data_ids.insert(&gs.spec.primary_source_sheet_id);
        }
        for dep in &deps {
            if doc.data_sheet(dep).is_some() {
                source_data_ids.insert(dep);
            }
        }
        let matching_results: Vec<SheetId> = doc
            .result_sheets
            .iter()
            .filter(|rs| rs.analysis.source_sheet_id.as_ref().is_some_and(|sid| source_data_ids.contains(sid)))
            .map(|rs| rs.id.clone())
            .collect();
        deps.extend(matching_results);
    }
    deps.sort();
    deps.dedup();
    deps.retain(|dep| dep != sheet_id);
    w.write_u64(deps.len() as u64);
    for dep in deps {
        let _ = w.write_all(dep.as_str().as_bytes());
        let dep_rev = compute_sheet_content_rev_recursive(doc, &dep, cache, visiting);
        w.write_u64(dep_rev);
    }
    visiting.remove(sheet_id);
    let rev = w.0;
    cache.revs.insert(sheet_id.clone(), rev);
    rev
}

pub(in crate::egui_shell::canvas_view) fn resolve_sheet_content_rev(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId) -> u64 {
    let seq = app.mutation_seq();
    let doc = app.document();
    let file_path = app.session().file_path();
    let live_sig = compute_live_canvas_sheets_sig(doc);
    let cache_id = sheet_content_rev_cache_id();
    let mut sheet_inventory_changed = false;
    let rev = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<SheetContentRevCache>(cache_id);
        if !cache.live_sheets_initialized || cache.live_sheets_sig != live_sig {
            sheet_inventory_changed = cache.live_sheets_initialized;
            cache.live_sheets_initialized = true;
            cache.live_sheets_sig = live_sig;
        }
        if cache.mutation_seq != seq || cache.revs.is_empty() || cache.file_path.as_deref() != file_path {
            cache.mutation_seq = seq;
            cache.file_path = file_path.map(std::path::Path::to_path_buf);
            let mut w = FnvWriter::new();
            w.write_u64(hash_global_scene_context(doc));
            if let Some(path) = file_path {
                let _ = w.write_all(path.to_string_lossy().as_bytes());
            }
            cache.global_hash = w.0;
            cache.revs.clear();
        }
        if let Some(&rev) = cache.revs.get(sheet_id) {
            return rev;
        }
        let mut visiting = HashSet::new();
        compute_sheet_content_rev_recursive(doc, sheet_id, cache, &mut visiting)
    });
    if sheet_inventory_changed {
        prune_stale_sheet_caches(ctx, app);
        if let Some(worker) = AsyncRasterWorkerHandle::try_get(ctx) {
            worker.prune_deleted_sheets(doc);
        }
    }
    rev
}

fn estimate_scene_bytes(scene: &ChartScene) -> usize {
    4096usize.saturating_add(scene.primitives.len().saturating_mul(256)).saturating_add(scene.plotted_points.len().saturating_mul(320))
}

#[derive(Clone)]
enum CachedSceneValue {
    Ok(CachedCompiledScene),
    Failed,
}

#[derive(Clone)]
struct CachedSceneSlot {
    content_rev: u64,
    decimal_separator: char,
    estimated_bytes: usize,
    gallery_only: bool,
    value: CachedSceneValue,
}

#[derive(Clone, Default)]
pub(super) struct CompiledSceneLruCache {
    entries: Vec<(SheetId, CachedSceneSlot)>,
    total_bytes: usize,
}

impl CompiledSceneLruCache {
    fn get_and_touch(
        &mut self,
        sheet_id: &SheetId,
        content_rev: u64,
        decimal_separator: char,
        promote_non_gallery: bool,
    ) -> Option<CachedSceneValue> {
        let pos = self.entries.iter().position(|(sid, _)| sid == sheet_id)?;
        if self.entries[pos].1.content_rev != content_rev || self.entries[pos].1.decimal_separator != decimal_separator {
            return None;
        }
        let mut item = self.entries.try_remove(pos)?;
        if promote_non_gallery {
            item.1.gallery_only = false;
        }
        let value = item.1.value.clone();
        self.entries.push(item);
        Some(value)
    }

    fn insert(&mut self, sheet_id: SheetId, slot: CachedSceneSlot) {
        if let Some(pos) = self.entries.iter().position(|(sid, _)| *sid == sheet_id)
            && let Some(old) = self.entries.try_remove(pos)
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.1.estimated_bytes);
        }
        self.total_bytes = self.total_bytes.saturating_add(slot.estimated_bytes);
        self.entries.push((sheet_id, slot));
        self.evict_to_budget();
    }

    pub(super) fn evict_gallery_only(&mut self, sheet_id: &SheetId) {
        if let Some(pos) = self.entries.iter().position(|(sid, slot)| sid == sheet_id && slot.gallery_only)
            && let Some(old) = self.entries.try_remove(pos)
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.1.estimated_bytes);
        }
    }

    fn evict_to_budget(&mut self) {
        while self.entries.len() > MAX_COMPILED_SCENE_CACHE || (self.total_bytes > MAX_COMPILED_SCENE_CACHE_BYTES && self.entries.len() > 1) {
            // Prefer evicting gallery-only entries before active canvas scenes (`CB-1207`).
            let evict_idx = self.entries.iter().take(self.entries.len().saturating_sub(1)).position(|(_, slot)| slot.gallery_only).unwrap_or(0);
            let Some(old) = self.entries.try_remove(evict_idx) else {
                break;
            };
            self.total_bytes = self.total_bytes.saturating_sub(old.1.estimated_bytes);
        }
    }

    fn retain_live(&mut self, live: impl Fn(&SheetId) -> bool) {
        self.entries.retain(|(sid, _)| live(sid));
        self.total_bytes = self.entries.iter().map(|(_, slot)| slot.estimated_bytes).sum();
    }

    #[cfg(test)]
    pub(super) fn contains(&self, sheet_id: &SheetId) -> bool {
        self.entries.iter().any(|(sid, _)| sid == sheet_id)
    }
}

pub(super) fn compiled_scene_lru_id() -> Id {
    Id::unique("egui_shell.compiled_scene_lru")
}

/// Drop cached scenes and gallery thumbnails (with their GPU textures) for sheets that no longer
/// exist, so deleted sheets do not pin LRU slots or VRAM.
pub(super) fn prune_stale_sheet_caches(ctx: &egui::Context, app: &UiApp) {
    let doc = app.document();
    let live = |sid: &SheetId| doc.graph_sheet(sid).is_some() || doc.layout_sheet(sid).is_some();
    ctx.data_mut(|d| {
        if let Some(mut cache) = d.remove_temp::<CompiledSceneLruCache>(compiled_scene_lru_id()) {
            cache.retain_live(live);
            d.insert_temp(compiled_scene_lru_id(), cache);
        }
        if let Some(mut cache) = d.remove_temp::<GalleryThumbLruCache>(gallery_thumb_lru_id()) {
            cache.retain_live(live);
            d.insert_temp(gallery_thumb_lru_id(), cache);
        }
    });
}

fn build_cell_point_map(scene: &ChartScene) -> Arc<HashMap<curvebook_doc::SourceCellId, Vec<usize>>> {
    let mut map: HashMap<curvebook_doc::SourceCellId, Vec<usize>> = HashMap::with_capacity(scene.plotted_points.len());
    for (idx, pt) in scene.plotted_points.iter().enumerate() {
        map.entry(pt.source_cell.clone()).or_default().push(idx);
    }
    Arc::new(map)
}

fn build_equation_hit_bounds(doc: &ProjectDocument, sheet_id: &SheetId, scene: &ChartScene) -> Arc<Vec<Option<curvebook_chart::RectPt>>> {
    let Some(gs) = doc.graph_sheet(sheet_id) else {
        return Arc::new(Vec::new());
    };
    let bounds = gs
        .spec
        .annotations
        .iter()
        .map(|ann| match ann {
            curvebook_doc::GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, bordered, .. } => {
                curvebook_chart::equation_box::resolve_model_equation_hit_bounds(scene, *bounds_pt, *font_size_pt, *bordered)
            }
            _ => None,
        })
        .collect();
    Arc::new(bounds)
}

fn resolve_cached_scene_entry_inner(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId, gallery_only: bool) -> Option<CachedCompiledScene> {
    let content_rev = resolve_sheet_content_rev(ctx, app, sheet_id);
    let number_preset = app.number_preset();
    let decimal_separator = number_preset.decimal_separator;
    let cache_id = compiled_scene_lru_id();
    let hit = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).get_and_touch(sheet_id, content_rev, decimal_separator, !gallery_only)
    });
    if let Some(value) = hit {
        return match value {
            CachedSceneValue::Ok(entry) => {
                // If promoted from gallery-only to active canvas, populate HUD indexes lazily once.
                if !gallery_only && entry.point_index.is_none() && !entry.scene.plotted_points.is_empty() {
                    let point_index = PlottedPointSpatialIndex::build(&entry.scene.plotted_points);
                    let cell_point_map = build_cell_point_map(&entry.scene);
                    let colorbar_region = detect_colorbar_region(&entry.scene, &number_preset);
                    let equation_hit_bounds = build_equation_hit_bounds(app.document(), sheet_id, &entry.scene);
                    let estimated_bytes = estimate_scene_bytes(&entry.scene);
                    let upgraded = CachedCompiledScene { scene: entry.scene, point_index, cell_point_map, colorbar_region, equation_hit_bounds };
                    let slot = CachedSceneSlot {
                        content_rev,
                        decimal_separator,
                        estimated_bytes,
                        gallery_only: false,
                        value: CachedSceneValue::Ok(upgraded.clone()),
                    };
                    ctx.data_mut(|d| {
                        d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).insert(sheet_id.clone(), slot);
                    });
                    return Some(upgraded);
                }
                Some(entry)
            }
            CachedSceneValue::Failed => None,
        };
    }

    prune_stale_sheet_caches(ctx, app);
    match app.session().render_sheet_scene(sheet_id) {
        Ok(scene) => {
            let compiled = Arc::new(scene);
            let estimated_bytes = estimate_scene_bytes(&compiled);
            let (point_index, cell_point_map, colorbar_region, equation_hit_bounds) = if gallery_only {
                (None, Arc::new(HashMap::new()), None, Arc::new(Vec::new()))
            } else {
                (
                    PlottedPointSpatialIndex::build(&compiled.plotted_points),
                    build_cell_point_map(&compiled),
                    detect_colorbar_region(&compiled, &number_preset),
                    build_equation_hit_bounds(app.document(), sheet_id, &compiled),
                )
            };
            let entry = CachedCompiledScene { scene: compiled, point_index, cell_point_map, colorbar_region, equation_hit_bounds };
            let slot = CachedSceneSlot { content_rev, decimal_separator, estimated_bytes, gallery_only, value: CachedSceneValue::Ok(entry.clone()) };
            ctx.data_mut(|d| {
                d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).insert(sheet_id.clone(), slot);
            });
            Some(entry)
        }
        Err(_) => {
            // Cache failed compiles so over-budget layouts / invalid graphs are not recompiled every frame (`CB-1201`).
            let slot = CachedSceneSlot { content_rev, decimal_separator, estimated_bytes: 256, gallery_only, value: CachedSceneValue::Failed };
            ctx.data_mut(|d| {
                d.get_temp_mut_or_default::<CompiledSceneLruCache>(cache_id).insert(sheet_id.clone(), slot);
            });
            None
        }
    }
}

pub(in crate::egui_shell::canvas_view) fn resolve_cached_scene_entry(
    ctx: &egui::Context,
    app: &UiApp,
    sheet_id: &SheetId,
) -> Option<CachedCompiledScene> {
    resolve_cached_scene_entry_inner(ctx, app, sheet_id, false)
}

pub(in crate::egui_shell) fn resolve_cached_scene(ctx: &egui::Context, app: &UiApp, sheet_id: &SheetId, slot_tag: &str) -> Option<Arc<ChartScene>> {
    resolve_cached_scene_entry_inner(ctx, app, sheet_id, slot_tag == "gallery_thumb").map(|entry| entry.scene)
}
