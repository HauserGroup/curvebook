//! Resolution-independent `curvebook-render` rasterization and multi-slot icon palettes.

use curvebook_chart::{ChartScene, FillPaint, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_render::{RenderOptions, RenderTargetSpec, render_scene_with_options};
use egui::{Color32, ColorImage};

use super::catalog::{IconId, IconWeight, ToolbarIconInk, thumbnail_spec, toolbar_disabled_alpha};
use super::svg_parser::{MIN_VIEWBOX_EXTENT, PaintSlot, ParsedSvgIcon, SvgIconError, parse_svg_icon};

/// Maximum rasterized physical icon dimension in pixels per axis.
pub const MAX_ICON_PX: u16 = 512;

/// Multi-slot theme palette used to rasterize toolbar icons, brand mark, and graph thumbnails (`V8.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IconPalette {
    pub primary: [u8; 4],
    pub secondary: [u8; 4],
    pub muted: [u8; 4],
    pub brand: Option<[[u8; 4]; 5]>,
}

impl IconPalette {
    /// Build an [`IconPalette`] from three `egui::Color32` theme tokens.
    #[must_use]
    pub const fn from_colors(primary: Color32, secondary: Color32, muted: Color32) -> Self {
        Self { primary: primary.to_array(), secondary: secondary.to_array(), muted: muted.to_array(), brand: None }
    }

    /// Canonical two-colour data palette for schematic graph-type thumbnails (`V8.2`).
    #[must_use]
    pub const fn graph_thumbnail(tokens: &crate::egui_shell::Tokens) -> Self {
        Self::from_colors(tokens.graph_thumb_primary, tokens.graph_thumb_secondary, tokens.graph_thumb_muted)
    }

    /// Canonical solid single-colour palette for captioned toolbar-band glyphs (`docs/design-language.md` §2, §8).
    ///
    /// Every slot resolves to the group's Flexoki ink so the glyph reads as one full-strength silhouette
    /// (the squint rule). Disabled glyphs keep their ink at `35%` opacity instead of switching to grey,
    /// and the primary CTA renders `on_accent` over its filled button.
    #[must_use]
    pub fn toolbar_solid(tokens: &crate::egui_shell::Tokens, ink: ToolbarIconInk, enabled: bool, primary_cta: bool) -> Self {
        let disabled_alpha = toolbar_disabled_alpha(tokens.mode);
        let color = if primary_cta && enabled {
            tokens.on_accent
        } else if primary_cta {
            tokens.on_accent.gamma_multiply(disabled_alpha)
        } else if enabled {
            ink.color(tokens)
        } else {
            ink.color(tokens).gamma_multiply(disabled_alpha)
        };
        Self::from_colors(color, color, color)
    }

    /// Canonical 5-pane Flexoki palette for CurveBook's toolbar brand mark.
    ///
    /// Pairs a neutral outline (`outline`) with Flexoki Blue, Cyan, Yellow, Orange, and
    /// Red across the five panes (`--cb-brand-1` .. `--cb-brand-5`), echoing the cool-to-warm
    /// seven-pane emblem in the toolbar's Flexoki palette.
    #[must_use]
    pub const fn brand_duotone(tokens: &crate::egui_shell::Tokens, outline: Color32, enabled: bool) -> Self {
        if !enabled {
            let d = tokens.text_disabled.to_array();
            Self { primary: d, secondary: d, muted: d, brand: Some([d, d, d, d, d]) }
        } else {
            // Flexoki 400 luminous fills keep all four panes crisp and distinct inside the neutral outline in both Light and Dark.
            let brand_colors = match tokens.mode {
                crate::theme::UiThemeMode::HighContrast => [
                    [0x66, 0xA0, 0xC8, 0xFF], // Flexoki blue-300
                    [0x5A, 0xBD, 0xAC, 0xFF], // Flexoki cyan-300
                    [0xEC, 0xCB, 0x60, 0xFF], // Flexoki yellow-300
                    [0xEC, 0x8B, 0x49, 0xFF], // Flexoki orange-300
                    [0xE8, 0x70, 0x5F, 0xFF], // Flexoki red-300
                ],
                crate::theme::UiThemeMode::Light | crate::theme::UiThemeMode::Dark => [
                    [0x43, 0x85, 0xBE, 0xFF], // Flexoki blue-400
                    [0x3A, 0xA9, 0x9F, 0xFF], // Flexoki cyan-400
                    [0xD0, 0xA2, 0x15, 0xFF], // Flexoki yellow-400
                    [0xDA, 0x70, 0x2C, 0xFF], // Flexoki orange-400
                    [0xD1, 0x4D, 0x41, 0xFF], // Flexoki red-400
                ],
            };
            Self {
                primary: outline.to_array(),
                secondary: tokens.icon_ink_blue.to_array(),
                muted: tokens.icon_ink_orange.to_array(),
                brand: Some(brand_colors),
            }
        }
    }

    /// Canonical palette for 14–20 pt Navigator and Family-tree graph icons (`V8.2`).
    ///
    /// Resting unselected rows pair neutral foreground ink with the restrained primary data tone
    /// and muted axes; disabled, active, and lineage-highlighted rows collapse to their state
    /// colour with dimmed scaffolding so selection and provenance cues stay unambiguous (`V2.3`).
    #[must_use]
    pub fn navigator_graph(tokens: &crate::egui_shell::Tokens, enabled: bool, active: bool, in_chain: bool) -> Self {
        if !enabled {
            Self::from_colors(tokens.text_disabled, tokens.text_disabled, tokens.text_disabled.gamma_multiply(0.55))
        } else if active {
            let fg = tokens.selected_accent_text();
            Self::from_colors(fg, fg, fg.gamma_multiply(0.55))
        } else if in_chain {
            Self::from_colors(tokens.accent, tokens.accent, tokens.accent.gamma_multiply(0.55))
        } else {
            Self::from_colors(tokens.icon, tokens.graph_thumb_primary, tokens.graph_thumb_muted)
        }
    }

    fn color_for(self, slot: PaintSlot, alpha_scale: f32) -> RenderRgba {
        let [r, g, b, a] = match slot {
            PaintSlot::Primary => self.primary,
            PaintSlot::Secondary => self.secondary,
            PaintSlot::Muted => self.muted,
            PaintSlot::Brand(idx) => self.brand.and_then(|arr| arr.get(usize::from(idx)).copied()).unwrap_or(self.secondary),
        };
        let [sr, sg, sb, sa] = Color32::from_rgba_premultiplied(r, g, b, a).to_srgba_unmultiplied(); // design-token-exempt: unpremultiply resolved IconPalette token bytes
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let eff_a = (f32::from(sa) * alpha_scale.clamp_or_lo(0.0, 1.0)).round().clamp_or_lo(0.0, 255.0) as u8;
        Rgba8::rgba(sr, sg, sb, eff_a) // design-token-exempt: bridge resolved theme token color to curvebook_render Rgba8
    }
}

type RenderRgba = Rgba8;

/// Rasterize a [`ParsedSvgIcon`] as an alpha-mask [`ColorImage`] at exact physical pixel
/// dimensions `(phys_w, phys_h)`.
///
/// Pixels are premultiplied white (`[a, a, a, a]`) so `egui::Painter::image` applies any single
/// token tint cleanly without color-channel fringing. Shapes referencing `PaintSlot::Muted`
/// automatically dim to 50% alpha so structural scaffolding (axes, guides) recedes cleanly even
/// under single-token tinting.
///
/// # Errors
/// Returns [`SvgIconError`] when pixel dimensions are zero/oversized or stroke geometry exceeds
/// safe bounds.
pub fn rasterize_svg_icon(parsed: &ParsedSvgIcon, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    rasterize_svg_icon_inner(parsed, None, phys_w, phys_h)
}

/// Rasterize a [`ParsedSvgIcon`] into a premultiplied RGBA [`ColorImage`] resolving semantic
/// [`PaintSlot`]s against `palette` at exact physical pixel dimensions `(phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] when pixel dimensions are zero/oversized or stroke geometry exceeds
/// safe bounds.
pub fn rasterize_svg_icon_colored(parsed: &ParsedSvgIcon, palette: IconPalette, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    rasterize_svg_icon_inner(parsed, Some(palette), phys_w, phys_h)
}

fn transform_point(pt: PointPt, vb: RectPt, scale: f64, tx: f64, ty: f64) -> PointPt {
    PointPt::new((pt.x - vb.x) * scale + tx, (pt.y - vb.y) * scale + ty)
}

fn transform_path(path: &Path2D, vb: RectPt, scale: f64, tx: f64, ty: f64) -> Path2D {
    let mut commands = Vec::with_capacity(path.commands.len());
    for cmd in &path.commands {
        let mapped = match *cmd {
            PathCmd::MoveTo(p) => PathCmd::MoveTo(transform_point(p, vb, scale, tx, ty)),
            PathCmd::LineTo(p) => PathCmd::LineTo(transform_point(p, vb, scale, tx, ty)),
            PathCmd::QuadTo { control, to } => {
                PathCmd::QuadTo { control: transform_point(control, vb, scale, tx, ty), to: transform_point(to, vb, scale, tx, ty) }
            }
            PathCmd::CubicTo { c1, c2, to } => PathCmd::CubicTo {
                c1: transform_point(c1, vb, scale, tx, ty),
                c2: transform_point(c2, vb, scale, tx, ty),
                to: transform_point(to, vb, scale, tx, ty),
            },
            PathCmd::Close => PathCmd::Close,
        };
        commands.push(mapped);
    }
    Path2D { commands }
}

fn map_dasharray(dash_pattern: &[f64], stroke_width: f64) -> LineDashStyle {
    let Some(&first) = dash_pattern.first() else {
        return LineDashStyle::Solid;
    };
    if first <= 0.0 {
        return LineDashStyle::Solid;
    }
    let ratio = if stroke_width > 0.0 { first / stroke_width } else { first };
    if dash_pattern.len() >= 4 {
        if dash_pattern.len() >= 6 { LineDashStyle::DashDotDot } else { LineDashStyle::DashDot }
    } else if ratio <= 1.2 {
        LineDashStyle::Dotted
    } else if ratio >= 5.5 {
        LineDashStyle::LongDash
    } else {
        LineDashStyle::Dashed
    }
}

fn rasterize_svg_icon_inner(parsed: &ParsedSvgIcon, palette: Option<IconPalette>, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    if phys_w == 0 || phys_h == 0 || phys_w > MAX_ICON_PX || phys_h > MAX_ICON_PX {
        return Err(SvgIconError::InvalidPixelSize { width: phys_w, height: phys_h });
    }
    let vb = parsed.view_box;
    if !vb.x.is_finite()
        || !vb.y.is_finite()
        || !vb.width.is_finite()
        || !vb.height.is_finite()
        || vb.width < MIN_VIEWBOX_EXTENT
        || vb.height < MIN_VIEWBOX_EXTENT
    {
        return Err(SvgIconError::InvalidViewBox { detail: String::from("non-finite or degenerate viewBox") });
    }

    let scale_x = f64::from(phys_w) / vb.width;
    let scale_y = f64::from(phys_h) / vb.height;
    let scale = scale_x.min(scale_y);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(SvgIconError::NonFiniteGeometry);
    }
    let tx = (f64::from(phys_w) - vb.width * scale) * 0.5;
    let ty = (f64::from(phys_h) - vb.height * scale) * 0.5;

    let max_stroke_px = f64::from(MAX_ICON_PX) * 4.0;
    for cmd in &parsed.commands {
        if let Some(stroke) = &cmd.stroke {
            let eff_px = stroke.width * scale;
            if !eff_px.is_finite() || eff_px > max_stroke_px {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let width_px = eff_px.min(f64::from(u32::MAX)).max(0.0) as u32;
                return Err(SvgIconError::StrokeTooWideForTarget { width_px });
            }
        }
    }

    let resolve_paint = |slot: PaintSlot, alpha: f32| -> RenderRgba {
        if let Some(pal) = palette {
            pal.color_for(slot, alpha)
        } else {
            let eff_a = if slot == PaintSlot::Muted { alpha * 0.50 } else { alpha };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let a = (eff_a.clamp_or_lo(0.0, 1.0) * 255.0).round().clamp_or_lo(0.0, 255.0) as u8;
            Rgba8::rgba(255, 255, 255, a) // design-token-exempt: white alpha mask for egui::Painter::image token tinting
        }
    };

    let mut scene = ChartScene::new("svg-icon", "icon", f64::from(phys_w), f64::from(phys_h), None);
    for cmd in &parsed.commands {
        let path = transform_path(&cmd.path, vb, scale, tx, ty);
        let fill = cmd.fill.map(|f| FillPaint::with_rule(resolve_paint(f.slot, f.alpha), f.rule));
        let stroke = cmd.stroke.as_ref().map(|s| StrokePaint {
            color: resolve_paint(s.slot, s.alpha),
            width_pt: s.width * scale,
            dash: map_dasharray(&s.dash_pattern, s.width),
            cap: s.cap,
            join: s.join,
        });
        scene.primitives.push(ScenePrimitive::Path { path, fill, stroke, clip: None });
    }

    let target = RenderTargetSpec { width_px: u32::from(phys_w), height_px: u32::from(phys_h), dpi: 72 };
    let raster = render_scene_with_options(&scene, target, RenderOptions { transparent_bg: true, ..RenderOptions::default() })
        .map_err(|_| SvgIconError::NonFiniteGeometry)?;

    Ok(ColorImage::from_rgba_unmultiplied([usize::from(phys_w), usize::from(phys_h)], &raster.rgba))
}

/// Parse and rasterize one registered [`IconId`] at exact physical pixel dimensions `(phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn rasterize_icon(id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    let parsed = parse_svg_icon(id.svg_source(weight))?;
    rasterize_svg_icon(&parsed, phys_w, phys_h)
}

/// Parse and rasterize one registered [`IconId`] with an explicit multi-slot [`IconPalette`].
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn rasterize_icon_colored(id: IconId, weight: IconWeight, palette: IconPalette, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    let parsed = parse_svg_icon(id.svg_source(weight))?;
    rasterize_svg_icon_inner(&parsed, Some(palette), phys_w, phys_h)
}

/// Parse and rasterize one schematic graph-type thumbnail SVG with `palette` at exact physical pixels.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn rasterize_thumbnail(
    kind: crate::dialogs_canvas::ThumbnailGlyphKind,
    palette: IconPalette,
    phys_w: u16,
    phys_h: u16,
) -> Result<ColorImage, SvgIconError> {
    let parsed = parse_svg_icon(thumbnail_spec(kind).svg)?;
    rasterize_svg_icon_colored(&parsed, palette, phys_w, phys_h)
}
