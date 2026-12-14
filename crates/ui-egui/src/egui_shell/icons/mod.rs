//! Declarative SVG icon registry, bounded subset parser, `curvebook-render` rasterizer,
//! and pixel-snapped `egui::Context` texture cache (`docs/design-language.md` §8, V6.7, V8.2, V8.7).

mod cache;
mod catalog;
mod raster;
mod svg_parser;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use cache::texture_id_for_icon;
pub use cache::{
    icon_texture, icon_texture_colored, paint_icon, paint_icon_at, paint_icon_with_palette, paint_icon_with_palette_at, paint_thumbnail,
    snap_icon_rect, thumbnail_texture, try_paint_icon, try_paint_icon_with_palette, try_paint_thumbnail,
};
pub use catalog::{
    ICON_BADGE_PT, ICON_INLINE_PT, ICON_REGISTRY, ICON_TEXT_PT, ICON_TOOLBAR_ANCHOR_PT, ICON_TOOLBAR_HERO_PT, ICON_TOOLBAR_PT, IconId, IconSpec,
    IconWeight, THUMBNAIL_REGISTRY, TOOLBAR_DISABLED_ALPHA, ThumbnailSpec, ToolbarIconInk, graph_sheet_icon, sheet_section_icon, thumbnail_spec,
    toolbar_disabled_alpha,
};
pub use raster::{
    IconPalette, MAX_ICON_PX, rasterize_icon, rasterize_icon_colored, rasterize_svg_icon, rasterize_svg_icon_colored, rasterize_thumbnail,
};
pub use svg_parser::{
    MAX_PATH_ELEMENTS, MAX_SVG_BYTES, MAX_SVG_COORD, MAX_SVG_DEPTH, MAX_SVG_ELEMENTS, MIN_VIEWBOX_EXTENT, PaintSlot, ParsedSvgIcon, SvgDrawCommand,
    SvgFillStyle, SvgIconError, SvgStrokeStyle, parse_svg_icon,
};
