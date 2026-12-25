//! Legend entry merging (`merge`: scatter + fit curve + CI band -> one composite swatch),
//! cross-panel deduplication (`unique`), and shared page-level legend layout/rendering (`F2.8`, `F6.4`).

use curvebook_doc::{ProjectDocument, SharedLegendPosition, SharedLegendSpec};
use curvebook_palette::{FillPattern, Rgba8};
use curvebook_text::{ExportTypography, RichText, measure_text_pt_with_typography, parse_markup};

use super::annotations::{LegendEntry, emit_legend_swatch};
use super::ticks::resolve_template_hooks_with_info;
use crate::ResolvedFigureStyle;
use crate::markers::MarkerSizingMode;
use crate::scene::{ChartScene, FillPaint, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};

const SHARED_LEGEND_SWATCH_W_PT: f64 = 18.0;
const SHARED_LEGEND_PAD_PT: f64 = 6.0;
const SHARED_LEGEND_SWATCH_TEXT_GAP_PT: f64 = 6.0;
const SHARED_LEGEND_COL_GAP_PT: f64 = 12.0;

fn same_rgb(a: Rgba8, b: Rgba8) -> bool {
    a.r == b.r && a.g == b.g && a.b == b.b
}

fn entry_primary_rgb(e: &LegendEntry) -> Option<Rgba8> {
    if e.swatch_color.a > 0 {
        Some(e.swatch_color)
    } else if let Some(sc) = e.stroke_color
        && sc.a > 0
    {
        Some(sc)
    } else {
        e.band_color.filter(|bc| bc.a > 0)
    }
}

fn entries_share_rgb(a: &LegendEntry, b: &LegendEntry) -> bool {
    match (entry_primary_rgb(a), entry_primary_rgb(b)) {
        (Some(ca), Some(cb)) => same_rgb(ca, cb),
        _ => true,
    }
}

fn has_band_layer(e: &LegendEntry) -> bool {
    e.band_color.is_some() || e.band_border_dash.is_some() || e.is_box_swatch
}

fn layers_compatible(a: &LegendEntry, b: &LegendEntry) -> bool {
    let marker_ok = match (a.marker_shape, b.marker_shape) {
        (Some(sa), Some(sb)) => sa == sb && a.marker_fill_mode == b.marker_fill_mode,
        _ => true,
    };
    let line_ok = match (a.dash_style, b.dash_style) {
        (Some(da), Some(db)) => da == db,
        _ => true,
    };
    let box_ok = if a.is_box_swatch && b.is_box_swatch { a.fill_pattern == b.fill_pattern } else { true };
    let band_ok = match (a.band_color, b.band_color) {
        (Some(ca), Some(cb)) => ca == cb && a.band_border_dash == b.band_border_dash,
        _ => true,
    };
    marker_ok && line_ok && box_ok && band_ok
}

fn layers_disjoint(a: &LegendEntry, b: &LegendEntry) -> bool {
    let marker_overlap = a.marker_shape.is_some() && b.marker_shape.is_some();
    let line_overlap = a.dash_style.is_some() && b.dash_style.is_some();
    let band_overlap = has_band_layer(a) && has_band_layer(b);
    !marker_overlap && !line_overlap && !band_overlap
}

fn adds_missing_layer(a: &LegendEntry, b: &LegendEntry) -> bool {
    (a.marker_shape.is_none() && b.marker_shape.is_some())
        || (a.dash_style.is_none() && b.dash_style.is_some())
        || (!has_band_layer(a) && has_band_layer(b))
}

fn entries_visually_equal(a: &LegendEntry, b: &LegendEntry) -> bool {
    a.label.trim() == b.label.trim()
        && a.swatch_color == b.swatch_color
        && a.stroke_color == b.stroke_color
        && a.marker_shape == b.marker_shape
        && a.marker_fill_mode == b.marker_fill_mode
        && a.dash_style == b.dash_style
        && a.is_box_swatch == b.is_box_swatch
        && a.fill_pattern == b.fill_pattern
        && a.band_color == b.band_color
        && a.band_border_dash == b.band_border_dash
}

fn merge_entry_into(dst: &mut LegendEntry, src: &LegendEntry) {
    if dst.marker_shape.is_none() && src.marker_shape.is_some() {
        dst.marker_shape = src.marker_shape;
        dst.marker_fill_mode = src.marker_fill_mode;
        if !dst.is_box_swatch && dst.dash_style.is_none() {
            dst.swatch_color = src.swatch_color;
        }
        if dst.stroke_color.is_none() {
            dst.stroke_color = src.stroke_color;
        }
    }
    if dst.dash_style.is_none() && src.dash_style.is_some() {
        dst.dash_style = src.dash_style;
        if dst.stroke_color.is_none() {
            dst.stroke_color = src.stroke_color.or(Some(src.swatch_color));
        }
    }
    if dst.band_color.is_none() && src.band_color.is_some() {
        dst.band_color = src.band_color;
    }
    if dst.band_border_dash.is_none() && src.band_border_dash.is_some() {
        dst.band_border_dash = src.band_border_dash;
    }
    if src.is_box_swatch && !dst.is_box_swatch {
        if src.fill_pattern == FillPattern::Solid && (dst.marker_shape.is_some() || dst.dash_style.is_some()) {
            // Promote a translucent area/CI box layer into a composite band behind line/marker.
            let band = if src.swatch_color.a < 255 { src.swatch_color } else { src.swatch_color.with_alpha(68) };
            dst.band_color = dst.band_color.or(Some(band));
        } else {
            dst.is_box_swatch = true;
            dst.fill_pattern = src.fill_pattern;
            if dst.marker_shape.is_none() && dst.dash_style.is_none() {
                dst.swatch_color = src.swatch_color;
            }
        }
    } else if src.fill_pattern != FillPattern::Solid && dst.fill_pattern == FillPattern::Solid {
        dst.fill_pattern = src.fill_pattern;
    }
}

/// Combine [`LegendEntry`] items according to `merge` (combining multi-layer entries such as
/// scatter + fit curve + CI band sharing the same trimmed label into one composite swatch)
/// and `unique` (deduplicating identical entries across panels in reading order).
#[must_use]
pub fn merge_and_dedupe_legend_entries(entries: &[LegendEntry], merge: bool, unique: bool) -> Vec<LegendEntry> {
    if !merge && !unique {
        return entries.to_vec();
    }
    let mut out: Vec<LegendEntry> = Vec::with_capacity(entries.len());
    for raw in entries {
        let trimmed = raw.label.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut entry = raw.clone();
        if entry.label != trimmed {
            entry.label = trimmed.to_owned();
        }
        if merge
            && let Some(target) = out.iter_mut().find(|existing| {
                existing.label == entry.label
                    && layers_compatible(existing, &entry)
                    && ((unique && (entries_share_rgb(existing, &entry) || layers_disjoint(existing, &entry)))
                        || (!unique
                            && adds_missing_layer(existing, &entry)
                            && (entries_share_rgb(existing, &entry) || layers_disjoint(existing, &entry))))
            })
        {
            merge_entry_into(target, &entry);
            continue;
        }
        if unique && out.iter().any(|existing| entries_visually_equal(existing, &entry)) {
            continue;
        }
        out.push(entry);
    }
    out
}

#[doc(hidden)]
pub struct PreparedSharedLegend {
    pub title: Option<RichText>,
    pub entries: Vec<(LegendEntry, RichText)>,
    pub font_size_pt: f64,
    pub row_h_pt: f64,
    pub title_h_pt: f64,
    pub cols: usize,
    pub rows: usize,
    pub col_w_pt: f64,
    pub box_w_pt: f64,
    pub box_h_pt: f64,
}

fn parse_legend_rich(label: &str) -> RichText {
    if label.contains(['<', '\\', '^', '_', '*', '&', '$']) { parse_markup(label) } else { RichText::plain(label) }
}

/// Largest column count whose shared-legend grid stays within `avail_w` (at least one).
fn fitting_cols(avail_w: f64, item_w: f64) -> usize {
    let inner_avail = (avail_w - SHARED_LEGEND_PAD_PT * 2.0).max(item_w);
    ((inner_avail + SHARED_LEGEND_COL_GAP_PT) / (item_w + SHARED_LEGEND_COL_GAP_PT)).floor().max(1.0) as usize
}

/// Merge, measure, and lay out page-level legend entries.
///
/// Entry labels must already have their template hooks expanded against their own panel's info
/// sheet, because entries from different panels merge by label. A side-docked or free legend uses
/// one column until `max_height_hint_pt` is exceeded, then as many as it needs within
/// `max_width_hint_pt`.
#[doc(hidden)]
pub fn prepare_shared_legend(
    spec: &SharedLegendSpec,
    entries: &[LegendEntry],
    doc: &ProjectDocument,
    style: &ResolvedFigureStyle,
    max_width_hint_pt: Option<f64>,
    max_height_hint_pt: Option<f64>,
    typography: &ExportTypography,
) -> Option<PreparedSharedLegend> {
    if !spec.enabled || entries.is_empty() {
        return None;
    }
    let merged = merge_and_dedupe_legend_entries(entries, spec.merge, spec.unique);
    let prepared_entries: Vec<(LegendEntry, RichText)> = merged
        .into_iter()
        .filter_map(|e| {
            let rich = parse_legend_rich(&e.label);
            (!rich.plain_text().trim().is_empty()).then_some((e, rich))
        })
        .collect();
    if prepared_entries.is_empty() {
        return None;
    }

    let font_size_pt = if style.legend_pt.is_finite() && style.legend_pt > 0.0 { style.legend_pt } else { 8.5 };
    let row_h_pt = (font_size_pt * 1.53).max(12.0);
    let title = spec
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| parse_markup(&format!("<b>{}</b>", resolve_template_hooks_with_info(s, doc, None))));
    let title_w_pt = title.as_ref().map_or(0.0, |t| measure_text_pt_with_typography(t, font_size_pt, typography, None).width_pt);
    let title_h_pt = if title.is_some() { row_h_pt } else { 0.0 };

    let mut max_text_w = 12.0_f64;
    for (_, rich) in &prepared_entries {
        max_text_w = max_text_w.max(measure_text_pt_with_typography(rich, font_size_pt, typography, None).width_pt);
    }
    let item_w = SHARED_LEGEND_SWATCH_W_PT + SHARED_LEGEND_SWATCH_TEXT_GAP_PT + max_text_w;
    let is_horizontal = matches!(spec.position, SharedLegendPosition::Top | SharedLegendPosition::Bottom);
    let n = prepared_entries.len();

    let cols = if is_horizontal {
        let cap = spec.max_cols.map_or(n, |c| usize::from(c).max(1)).min(n).max(1);
        max_width_hint_pt.map_or(cap, |avail_w| fitting_cols(avail_w, item_w).min(cap).max(1))
    } else if let Some(avail_h) = max_height_hint_pt {
        let max_rows = ((avail_h - SHARED_LEGEND_PAD_PT * 2.0 - title_h_pt + 1e-6) / row_h_pt).floor().max(1.0) as usize;
        let cap = max_width_hint_pt.map_or(n, |avail_w| fitting_cols(avail_w, item_w)).min(n);
        n.div_ceil(max_rows).min(cap).max(1)
    } else {
        1
    };
    let rows = n.div_ceil(cols).max(1);
    let grid_w = (cols as f64) * item_w + ((cols.saturating_sub(1)) as f64) * SHARED_LEGEND_COL_GAP_PT;
    let box_w_pt = SHARED_LEGEND_PAD_PT * 2.0 + grid_w.max(title_w_pt);
    let box_h_pt = SHARED_LEGEND_PAD_PT * 2.0 + title_h_pt + (rows as f64) * row_h_pt;

    Some(PreparedSharedLegend {
        title,
        entries: prepared_entries,
        font_size_pt,
        row_h_pt,
        title_h_pt,
        cols,
        rows,
        col_w_pt: item_w,
        box_w_pt,
        box_h_pt,
    })
}

impl PreparedSharedLegend {
    /// Number of entries that are not fully visible when drawn in a box of `width` x `height` points.
    #[must_use]
    pub fn hidden_entry_count(&self, width: f64, height: f64) -> usize {
        const TOL_PT: f64 = 0.5;
        (0..self.entries.len())
            .filter(|idx| {
                let (row, col) = (idx / self.cols.max(1), idx % self.cols.max(1));
                let right = SHARED_LEGEND_PAD_PT + (col as f64) * (self.col_w_pt + SHARED_LEGEND_COL_GAP_PT) + self.col_w_pt;
                let bottom = SHARED_LEGEND_PAD_PT + self.title_h_pt + ((row + 1) as f64) * self.row_h_pt;
                right > width + TOL_PT || bottom > height + TOL_PT
            })
            .count()
    }
}

#[doc(hidden)]
pub fn render_shared_legend_in_rect(
    scene: &mut ChartScene,
    prepared: &PreparedSharedLegend,
    spec: &SharedLegendSpec,
    box_rect: RectPt,
    style: &ResolvedFigureStyle,
    marker_sizing: MarkerSizingMode,
) {
    if spec.bordered {
        let stroke_w = if style.axis_pt.is_finite() && style.axis_pt >= 0.25 { style.axis_pt * 0.8 } else { 0.8 };
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(box_rect),
            fill: Some(FillPaint::solid(Rgba8::rgba(255, 255, 255, 235))),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, stroke_w.max(0.25))),
            clip: None,
        });
    }
    scene.primitives.push(ScenePrimitive::PushClip { rect: box_rect });

    let mut cur_y = box_rect.y + SHARED_LEGEND_PAD_PT;
    if let Some(title) = &prepared.title {
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: title.clone(),
            anchor_pt: PointPt::new(box_rect.x + SHARED_LEGEND_PAD_PT, cur_y + prepared.title_h_pt * 0.5 + prepared.font_size_pt * 0.34),
            anchor: TextAnchor::Start,
            font_size_pt: prepared.font_size_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        cur_y += prepared.title_h_pt;
    }

    for r in 0..prepared.rows {
        let row_cy = cur_y + (r as f64 + 0.5) * prepared.row_h_pt;
        if row_cy - prepared.row_h_pt * 0.5 >= box_rect.bottom() {
            break;
        }
        for c in 0..prepared.cols {
            let idx = r * prepared.cols + c;
            let Some((entry, rich)) = prepared.entries.get(idx) else { continue };
            let sx0 = box_rect.x + SHARED_LEGEND_PAD_PT + (c as f64) * (prepared.col_w_pt + SHARED_LEGEND_COL_GAP_PT);
            emit_legend_swatch(entry, sx0, row_cy, SHARED_LEGEND_SWATCH_W_PT, marker_sizing, scene);
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: rich.clone(),
                anchor_pt: PointPt::new(sx0 + SHARED_LEGEND_SWATCH_W_PT + SHARED_LEGEND_SWATCH_TEXT_GAP_PT, row_cy + prepared.font_size_pt * 0.34),
                anchor: TextAnchor::Start,
                font_size_pt: prepared.font_size_pt,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        }
    }
    scene.primitives.push(ScenePrimitive::PopClip);
}

#[cfg(test)]
mod tests {
    use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

    use super::merge_and_dedupe_legend_entries;
    use crate::scales::LegendEntry;

    #[test]
    fn cb_1717_legend_merge_keeps_distinct_marker_shapes_and_dash_styles_separate() {
        let blue = Rgba8::rgb(0, 114, 178);
        let circle = LegendEntry::marker(
            String::from("Control"),
            MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Filled,
                fill_color: blue,
                stroke_color: blue,
                ..MarkerStyle::default()
            },
        );
        let square = LegendEntry::marker(
            String::from("Control"),
            MarkerStyle {
                shape: MarkerShape::Square,
                fill_mode: MarkerFillMode::Filled,
                fill_color: blue,
                stroke_color: blue,
                ..MarkerStyle::default()
            },
        );
        let merged = merge_and_dedupe_legend_entries(&[circle.clone(), square.clone()], true, true);
        assert_eq!(merged.len(), 2, "distinct marker shapes with same label must not merge into one: {merged:?}");
        assert_eq!(merged[0].marker_shape, Some(MarkerShape::Circle));
        assert_eq!(merged[1].marker_shape, Some(MarkerShape::Square));

        // Identical entries still dedupe, and disjoint marker + line still merge.
        let line = LegendEntry::line(String::from("Control"), blue, LineDashStyle::Solid);
        let composite = merge_and_dedupe_legend_entries(&[circle.clone(), line, circle], true, true);
        assert_eq!(composite.len(), 1);
        assert_eq!(composite[0].marker_shape, Some(MarkerShape::Circle));
        assert_eq!(composite[0].dash_style, Some(LineDashStyle::Solid));
    }
}
