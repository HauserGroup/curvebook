//! Pixel-snapped `egui::Context` icon & thumbnail texture cache and painting helpers (`V6.7`, `V8.2`).

use std::collections::BTreeMap;

use curvebook_math::SafeClamp;
use egui::{Color32, ColorImage, Context, Id, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2};

use super::catalog::{IconId, IconWeight, thumbnail_spec};
use super::raster::{IconPalette, MAX_ICON_PX, rasterize_icon, rasterize_icon_colored, rasterize_thumbnail};
use super::svg_parser::SvgIconError;

/// Maximum cached per-size icon textures retained in `egui::Context` temporary storage.
const MAX_CACHED_ICON_TEXTURES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum IconCacheTarget {
    Icon(IconId, IconWeight),
    Thumbnail(crate::dialogs_canvas::ThumbnailGlyphKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct IconCacheKey {
    target: IconCacheTarget,
    palette: Option<IconPalette>,
    phys_w: u16,
    phys_h: u16,
}

#[derive(Clone, Default)]
struct IconTextureCache {
    map: BTreeMap<IconCacheKey, TextureHandle>,
    lru_order: Vec<IconCacheKey>,
}

impl IconTextureCache {
    fn get(&self, key: IconCacheKey) -> Option<TextureHandle> {
        self.map.get(&key).cloned()
    }

    fn insert(&mut self, key: IconCacheKey, handle: TextureHandle) {
        if self.map.contains_key(&key) {
            self.lru_order.retain(|k| *k != key);
        } else if self.map.len() >= MAX_CACHED_ICON_TEXTURES
            && let Some(oldest) = self.lru_order.first().copied()
        {
            let _ = self.lru_order.remove(0);
            let _ = self.map.remove(&oldest);
        }
        self.lru_order.push(key);
        let _ = self.map.insert(key, handle);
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

    if let Some(tex) = ctx.data_mut(|d| d.get_temp_mut_or_default::<IconTextureCache>(cache_id).get(key)) {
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
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextureCache>(cache_id).insert(key, tex.clone());
    });
    Ok(tex)
}

/// Return (or upload and cache) the alpha-mask [`TextureHandle`] for `(id, effective_weight, phys_w, phys_h)`
/// stored in `egui::Context` temporary storage (following [`crate::egui_shell::brand`]'s caching pattern).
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
    kind: crate::dialogs_canvas::ThumbnailGlyphKind,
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
    kind: crate::dialogs_canvas::ThumbnailGlyphKind,
    tokens: &crate::egui_shell::Tokens,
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
pub fn paint_thumbnail(painter: &Painter, rect: Rect, kind: crate::dialogs_canvas::ThumbnailGlyphKind, tokens: &crate::egui_shell::Tokens) {
    let _ = try_paint_thumbnail(painter, rect, kind, tokens);
}

/// Expose the cached [`egui::TextureId`] for a given `(IconId, IconWeight, phys_w, phys_h)` in tests.
#[cfg(test)]
pub(crate) fn texture_id_for_icon(ctx: &Context, id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<egui::TextureId, SvgIconError> {
    icon_texture(ctx, id, weight, phys_w, phys_h).map(|tex| tex.id())
}
