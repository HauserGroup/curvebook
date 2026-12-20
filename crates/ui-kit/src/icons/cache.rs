//! Pixel-snapped `egui::Context` icon & thumbnail texture cache and painting helpers (`V6.7`, `V8.2`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use curvebook_math::SafeClamp;
use curvebook_platform::sync::RwLock;
use egui::{Color32, ColorImage, Context, Id, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2};

use super::catalog::{IconId, IconWeight, thumbnail_spec};
use super::raster::{IconPalette, MAX_ICON_PX, rasterize_icon, rasterize_icon_colored, rasterize_thumbnail};
use super::svg_parser::SvgIconError;

/// Maximum cached per-size icon textures retained in `egui::Context` temporary storage.
const MAX_CACHED_ICON_TEXTURES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum IconCacheTarget {
    Icon(IconId, IconWeight),
    Thumbnail(crate::thumbnail_glyph::ThumbnailGlyphKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct IconCacheKey {
    target: IconCacheTarget,
    palette: Option<IconPalette>,
    phys_w: u16,
    phys_h: u16,
}

struct IconCacheEntry {
    handle: TextureHandle,
    last_used: AtomicU64,
}

#[derive(Default)]
struct IconTextureCache {
    map: BTreeMap<IconCacheKey, IconCacheEntry>,
    access_clock: AtomicU64,
}

impl IconTextureCache {
    fn next_tick(&self) -> u64 {
        self.access_clock.fetch_add(1, Ordering::Relaxed).saturating_add(1)
    }

    fn get(&self, key: IconCacheKey) -> Option<TextureHandle> {
        let entry = self.map.get(&key)?;
        entry.last_used.store(self.next_tick(), Ordering::Relaxed);
        Some(entry.handle.clone())
    }

    fn insert(&mut self, key: IconCacheKey, handle: TextureHandle) {
        let tick = self.next_tick();
        if let Some(existing) = self.map.get_mut(&key) {
            existing.handle = handle;
            existing.last_used.store(tick, Ordering::Relaxed);
            return;
        }
        if self.map.len() >= MAX_CACHED_ICON_TEXTURES
            && let Some(lru_key) = self.map.iter().min_by_key(|(_, entry)| entry.last_used.load(Ordering::Relaxed)).map(|(k, _)| *k)
        {
            let _ = self.map.remove(&lru_key);
        }
        let _ = self.map.insert(key, IconCacheEntry { handle, last_used: AtomicU64::new(tick) });
    }
}

/// Cheaply cloneable handle stored in `egui::Context` temporary storage so cache hits only take
/// read locks (`ctx.data` + `RwLock::read`) and never clone the map or contend on `ctx.data_mut`.
#[derive(Clone, Default)]
struct SharedIconTextureCache(Arc<RwLock<IconTextureCache>>);

impl SharedIconTextureCache {
    fn get(&self, key: IconCacheKey) -> Option<TextureHandle> {
        self.0.read().ok().and_then(|guard| guard.get(key))
    }

    fn insert(&self, key: IconCacheKey, handle: TextureHandle) {
        if let Ok(mut guard) = self.0.write() {
            guard.insert(key, handle);
        }
    }
}

fn cached_rasterized_icon_image(key: IconCacheKey, rasterize: impl FnOnce() -> Result<ColorImage, SvgIconError>) -> Result<ColorImage, SvgIconError> {
    use curvebook_platform::sync::Mutex;
    use std::collections::HashMap;
    use std::sync::OnceLock;

    static IMAGE_CACHE: OnceLock<Mutex<HashMap<IconCacheKey, ColorImage>>> = OnceLock::new();
    let cache = IMAGE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(img) = guard.get(&key)
    {
        return Ok(img.clone());
    }
    let img = rasterize()?;
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_CACHED_ICON_TEXTURES.saturating_mul(2) {
            guard.clear();
        }
        guard.insert(key, img.clone());
    }
    Ok(img)
}

fn icon_cache_id() -> Id {
    Id::unique("curvebook-svg-icon-cache")
}

const fn weight_tag(weight: IconWeight) -> &'static str {
    match weight {
        IconWeight::Regular => "regular",
        IconWeight::Fill => "fill",
        IconWeight::Toolbar => "toolbar",
    }
}

fn get_or_insert_cached_texture(
    ctx: &Context,
    key: IconCacheKey,
    tex_name: impl FnOnce() -> String,
    rasterize: impl FnOnce() -> Result<ColorImage, SvgIconError>,
) -> Result<TextureHandle, SvgIconError> {
    let cache_id = icon_cache_id();

    let existing_cache = ctx.data(|d| d.get_temp::<SharedIconTextureCache>(cache_id));
    if let Some(tex) = existing_cache.as_ref().and_then(|cache| cache.get(key)) {
        return Ok(tex);
    }

    let img = cached_rasterized_icon_image(key, rasterize)?;
    let options = TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: None,
    };
    let tex = ctx.load_texture(tex_name(), img, options);
    let cache = existing_cache.unwrap_or_else(|| ctx.data_mut(|d| d.get_temp_mut_or_default::<SharedIconTextureCache>(cache_id).clone()));
    cache.insert(key, tex.clone());
    Ok(tex)
}

/// Return (or upload and cache) the alpha-mask [`TextureHandle`] for `(id, effective_weight, phys_w, phys_h)`
/// stored in `egui::Context` temporary storage.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn icon_texture(ctx: &Context, id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<TextureHandle, SvgIconError> {
    let eff_weight = id.effective_weight(weight);
    let key = IconCacheKey { target: IconCacheTarget::Icon(id, eff_weight), palette: None, phys_w, phys_h };
    get_or_insert_cached_texture(
        ctx,
        key,
        || format!("curvebook-icon-{}-{}-{phys_w}x{phys_h}", id.name(), weight_tag(eff_weight)),
        || rasterize_icon(id, eff_weight, phys_w, phys_h),
    )
}

/// Return (or upload and cache) a multi-slot coloured [`TextureHandle`] for `(id, weight, palette, phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn icon_texture_colored(
    ctx: &Context,
    id: IconId,
    weight: IconWeight,
    palette: IconPalette,
    phys_w: u16,
    phys_h: u16,
) -> Result<TextureHandle, SvgIconError> {
    let eff_weight = id.effective_weight(weight);
    let key = IconCacheKey { target: IconCacheTarget::Icon(id, eff_weight), palette: Some(palette), phys_w, phys_h };
    get_or_insert_cached_texture(
        ctx,
        key,
        || format!("curvebook-icon-pal-{}-{}-{phys_w}x{phys_h}", id.name(), weight_tag(eff_weight)),
        || rasterize_icon_colored(id, eff_weight, palette, phys_w, phys_h),
    )
}

fn safe_pixels_per_point(ctx: &Context) -> f32 {
    let ppp = ctx.pixels_per_point();
    if ppp.is_finite() { ppp.clamp_or_lo(0.5, 8.0) } else { 1.0 }
}

/// Compute the exact physical-pixel target dimensions `(phys_w, phys_h)` and pixel-snapped
/// logical painting rectangle inside `rect` for the current `pixels_per_point` (`V6.7`).
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn snap_icon_rect(ctx: &Context, rect: Rect) -> Option<(Rect, u16, u16)> {
    if !rect.is_finite() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let ppp = safe_pixels_per_point(ctx);
    let phys_w = (rect.width() * ppp).round().clamp_or_lo(1.0, f32::from(MAX_ICON_PX)) as u16;
    let phys_h = (rect.height() * ppp).round().clamp_or_lo(1.0, f32::from(MAX_ICON_PX)) as u16;

    let snapped_w_pt = f32::from(phys_w) / ppp;
    let snapped_h_pt = f32::from(phys_h) / ppp;
    let ideal_min_x = rect.center().x - snapped_w_pt * 0.5;
    let ideal_min_y = rect.center().y - snapped_h_pt * 0.5;
    let snapped_min_x = (ideal_min_x * ppp).round() / ppp;
    let snapped_min_y = (ideal_min_y * ppp).round() / ppp;

    let snapped_rect = Rect::from_min_size(pos2(snapped_min_x, snapped_min_y), Vec2::new(snapped_w_pt, snapped_h_pt));
    Some((snapped_rect, phys_w, phys_h))
}

/// Paint `id` at `weight` inside `rect`, rasterized at exact device pixels, placed at a
/// pixel-snapped origin (`V6.7`), and tinted with a single token colour `tint` (`V8.2`).
///
/// # Errors
/// Returns [`SvgIconError`] if SVG parsing or rasterization fails.
pub fn try_paint_icon(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, tint: Color32) -> Result<(), SvgIconError> {
    let Some((paint_rect, phys_w, phys_h)) = snap_icon_rect(painter.ctx(), rect) else {
        return Ok(());
    };
    let tex = icon_texture(painter.ctx(), id, weight, phys_w, phys_h)?;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), paint_rect, uv, tint);
    Ok(())
}

/// Paint `id` at `weight` inside `rect` with single-token `tint`, failing silently on invalid rect.
pub fn paint_icon(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, tint: Color32) {
    let _ = try_paint_icon(painter, rect, id, weight, tint);
}

/// Paint `id` at `weight` centered on `center` with square logical extent `size_pt` and single-token `tint`.
pub fn paint_icon_at(painter: &Painter, center: egui::Pos2, size_pt: f32, id: IconId, weight: IconWeight, tint: Color32) {
    paint_icon(painter, Rect::from_center_size(center, Vec2::splat(size_pt)), id, weight, tint);
}

/// Paint `id` at `weight` inside `rect` using multi-slot [`IconPalette`] (`V8.2`).
///
/// # Errors
/// Returns [`SvgIconError`] if SVG parsing or rasterization fails.
pub fn try_paint_icon_with_palette(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, palette: IconPalette) -> Result<(), SvgIconError> {
    let Some((paint_rect, phys_w, phys_h)) = snap_icon_rect(painter.ctx(), rect) else {
        return Ok(());
    };
    let tex = icon_texture_colored(painter.ctx(), id, weight, palette, phys_w, phys_h)?;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), paint_rect, uv, Color32::WHITE);
    Ok(())
}

/// Paint `id` at `weight` inside `rect` with multi-slot `palette`, failing silently on invalid rect.
pub fn paint_icon_with_palette(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, palette: IconPalette) {
    let _ = try_paint_icon_with_palette(painter, rect, id, weight, palette);
}

/// Paint `id` at `weight` centered on `center` with square logical extent `size_pt` and multi-slot `palette`.
pub fn paint_icon_with_palette_at(painter: &Painter, center: egui::Pos2, size_pt: f32, id: IconId, weight: IconWeight, palette: IconPalette) {
    paint_icon_with_palette(painter, Rect::from_center_size(center, Vec2::splat(size_pt)), id, weight, palette);
}

/// Return (or upload and cache) the two-colour [`TextureHandle`] for `(kind, palette, phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn thumbnail_texture(
    ctx: &Context,
    kind: crate::thumbnail_glyph::ThumbnailGlyphKind,
    palette: IconPalette,
    phys_w: u16,
    phys_h: u16,
) -> Result<TextureHandle, SvgIconError> {
    let key = IconCacheKey { target: IconCacheTarget::Thumbnail(kind), palette: Some(palette), phys_w, phys_h };
    get_or_insert_cached_texture(
        ctx,
        key,
        || format!("curvebook-thumb-{}-{phys_w}x{phys_h}", thumbnail_spec(kind).name),
        || rasterize_thumbnail(kind, palette, phys_w, phys_h),
    )
}

/// Paint schematic graph-type thumbnail `kind` inside `rect` using the theme's two-colour data palette.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn try_paint_thumbnail(
    painter: &Painter,
    rect: Rect,
    kind: crate::thumbnail_glyph::ThumbnailGlyphKind,
    tokens: &crate::tokens::Tokens,
) -> Result<(), SvgIconError> {
    let Some((paint_rect, phys_w, phys_h)) = snap_icon_rect(painter.ctx(), rect) else {
        return Ok(());
    };
    let palette = IconPalette::graph_thumbnail(tokens);
    let tex = thumbnail_texture(painter.ctx(), kind, palette, phys_w, phys_h)?;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), paint_rect, uv, Color32::WHITE);
    Ok(())
}

/// Paint schematic graph-type thumbnail `kind` inside `rect`, failing silently on invalid rect.
pub fn paint_thumbnail(painter: &Painter, rect: Rect, kind: crate::thumbnail_glyph::ThumbnailGlyphKind, tokens: &crate::tokens::Tokens) {
    let _ = try_paint_thumbnail(painter, rect, kind, tokens);
}

/// Expose the cached [`egui::TextureId`] for a given `(IconId, IconWeight, phys_w, phys_h)` in tests.
#[cfg(test)]
pub(crate) fn texture_id_for_icon(ctx: &Context, id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<egui::TextureId, SvgIconError> {
    icon_texture(ctx, id, weight, phys_w, phys_h).map(|tex| tex.id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key(n: u16) -> IconCacheKey {
        IconCacheKey { target: IconCacheTarget::Icon(IconId::ALL[0], IconWeight::Regular), palette: None, phys_w: n, phys_h: 16 }
    }

    #[test]
    fn icon_texture_cache_evicts_lru_not_fifo() {
        let ctx = Context::default();
        let make_handle = |idx: u16| ctx.load_texture(format!("test-icon-{idx}"), ColorImage::filled([1, 1], Color32::WHITE), TextureOptions::LINEAR);

        let mut cache = IconTextureCache::default();
        let hot_key = test_key(1);
        let cold_key = test_key(2);
        cache.insert(hot_key, make_handle(1));
        cache.insert(cold_key, make_handle(2));
        for i in 3..=(MAX_CACHED_ICON_TEXTURES as u16) {
            cache.insert(test_key(i), make_handle(i));
        }
        assert_eq!(cache.map.len(), MAX_CACHED_ICON_TEXTURES);

        // Touch the first-inserted entry so it becomes most-recently used; the untouched second
        // entry (`cold_key`) must now be the eviction victim instead of `hot_key`.
        assert!(cache.get(hot_key).is_some());
        let overflow_key = test_key((MAX_CACHED_ICON_TEXTURES as u16) + 1);
        cache.insert(overflow_key, make_handle((MAX_CACHED_ICON_TEXTURES as u16) + 1));

        assert_eq!(cache.map.len(), MAX_CACHED_ICON_TEXTURES);
        assert!(cache.get(hot_key).is_some(), "hot recently-used icon must survive LRU eviction");
        assert!(cache.get(cold_key).is_none(), "least-recently-used icon must be evicted");
        assert!(cache.get(overflow_key).is_some());
    }
}
