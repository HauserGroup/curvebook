//! Honest bubble area mapping and shared bubble size guide (`docs/figure-design.md` `F5.1`).
//!
//! Both bubble scatter marks and the bubble size guide call [`BubbleSizeScale::map`] so areas on
//! the plot and areas in the guide are governed by one mapping function.

use curvebook_math::SafeClamp;
use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_text::RichText;

use crate::figure_style::ResolvedFigureStyle;
use crate::markers::emit_marker;
use crate::scales::format_scalar_clean;
use crate::scene::{ChartScene, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor};

/// Fixed small dot radius (in points) for exact-zero bubble values (`F5.1`).
pub const ZERO_DOT_RADIUS_PT: f64 = 1.2;

/// Fixed radius (in points) for missing/excluded size values drawn as a no-size cross (`F5.1`).
pub const NO_SIZE_RADIUS_PT: f64 = 2.4;

/// Neutral stroke colour for missing/excluded no-size markers (`F5.1`).
pub const NO_SIZE_STROKE_COLOR: Rgba8 = Rgba8::rgb(96, 102, 112);

/// Guide swatch fill colour for positive bubble examples.
const GUIDE_FILL_COLOR: Rgba8 = Rgba8::rgba(110, 120, 134, 150);

/// Guide swatch stroke colour.
const GUIDE_STROKE_COLOR: Rgba8 = Rgba8::rgb(45, 50, 58);

/// Resolved mark geometry for a single bubble size input (`F5.1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BubbleMarkKind {
    /// Positive value: filled bubble with area proportional to `value`.
    Positive {
        /// Mapped circle radius in points.
        radius_pt: f64,
        /// `true` when the proportional radius fell below `min_radius_pt` and was clamped.
        clamped_to_min: bool,
    },
    /// Negative value: open (stroked, unfilled) bubble with area proportional to `|value|`.
    Negative {
        /// Mapped circle radius in points.
        radius_pt: f64,
        /// `true` when the proportional radius fell below `min_radius_pt` and was clamped.
        clamped_to_min: bool,
    },
    /// Exact zero (or all-zero dataset): small fixed dot, never a bubble.
    Zero {
        /// Fixed dot radius in points.
        radius_pt: f64,
    },
    /// Missing or excluded size cell: distinct no-size cross marker, never substituted with `1`.
    Missing {
        /// Fixed no-size marker radius in points.
        radius_pt: f64,
    },
}

impl BubbleMarkKind {
    /// Radius in points for this mapped mark.
    #[must_use]
    pub const fn radius_pt(self) -> f64 {
        match self {
            Self::Positive { radius_pt, .. } | Self::Negative { radius_pt, .. } | Self::Zero { radius_pt } | Self::Missing { radius_pt } => radius_pt,
        }
    }
}

/// Shared area-proportional bubble size scale (`F5.1`).
///
/// Positive values map to filled bubbles (`r = r_max * sqrt(v / max_abs)`), negative values map
/// to open bubbles of radius `r_max * sqrt(|v| / max_abs)`, zero maps to a small fixed dot,
/// missing/excluded values map to a distinct no-size cross marker, and small non-zero values
/// below `min_radius_pt` clamp to `min_radius_pt` with the threshold recorded for the size guide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BubbleSizeScale {
    /// Minimum visible bubble radius in points (`>= 1.2`).
    pub min_radius_pt: f64,
    /// Maximum bubble radius in points (`>= min_radius_pt`).
    pub max_radius_pt: f64,
    /// Maximum finite magnitude `max(|v|)` across active size values (`0.0` when all zero/empty).
    pub max_abs: f64,
    /// Fixed radius for exact-zero dots.
    pub zero_dot_r: f64,
    /// Fixed radius for missing/excluded no-size cross markers.
    pub no_size_r: f64,
    /// `true` if at least one active size value is strictly positive.
    pub has_positive: bool,
    /// `true` if at least one active size value is strictly negative.
    pub has_negative: bool,
    /// `true` if at least one active size value is exact zero (or all active values are zero).
    pub has_zero: bool,
    /// `true` if at least one non-zero value had proportional radius `< min_radius_pt`.
    pub has_clamped_small: bool,
    /// Count of observations with missing, non-finite, or excluded size values.
    pub missing_count: usize,
}

impl BubbleSizeScale {
    /// Build a [`BubbleSizeScale`] from an iterator of optional observation size values.
    #[must_use]
    pub fn from_values<I>(values: I, min_radius_pt: f64, max_radius_pt: f64) -> Self
    where
        I: IntoIterator<Item = Option<f64>>,
    {
        let lo_raw = if min_radius_pt.is_finite() { min_radius_pt } else { 2.0 };
        let hi_raw = if max_radius_pt.is_finite() { max_radius_pt } else { 12.0 };
        let lo = lo_raw.min(hi_raw).max(1.2);
        let hi = hi_raw.max(lo_raw).max(lo);

        let mut finite_vals = Vec::new();
        let mut max_abs = 0.0_f64;
        let mut has_positive = false;
        let mut has_negative = false;
        let mut has_zero = false;
        let mut missing_count = 0_usize;

        for opt in values {
            match opt.filter(|v| v.is_finite()) {
                Some(v) => {
                    finite_vals.push(v);
                    if v > 0.0 {
                        has_positive = true;
                        max_abs = max_abs.max(v);
                    } else if v < 0.0 {
                        has_negative = true;
                        max_abs = max_abs.max(-v);
                    } else {
                        has_zero = true;
                    }
                }
                None => {
                    missing_count += 1;
                }
            }
        }

        let mut has_clamped_small = false;
        if max_abs > 0.0 {
            for v in finite_vals {
                if v != 0.0 {
                    let raw_r = hi * (v.abs() / max_abs).sqrt();
                    if raw_r < lo {
                        has_clamped_small = true;
                        break;
                    }
                }
            }
        }

        Self {
            min_radius_pt: lo,
            max_radius_pt: hi,
            max_abs,
            zero_dot_r: ZERO_DOT_RADIUS_PT,
            no_size_r: NO_SIZE_RADIUS_PT,
            has_positive,
            has_negative,
            has_zero,
            has_clamped_small,
            missing_count,
        }
    }

    /// Map a single optional size value to its bubble mark kind and radius.
    #[must_use]
    pub fn map(&self, value: Option<f64>) -> BubbleMarkKind {
        let Some(v) = value.filter(|x| x.is_finite()) else {
            return BubbleMarkKind::Missing { radius_pt: self.no_size_r };
        };
        if v == 0.0 || self.max_abs <= 0.0 {
            return BubbleMarkKind::Zero { radius_pt: self.zero_dot_r };
        }
        let raw_r = self.max_radius_pt * (v.abs() / self.max_abs).sqrt();
        let clamped_to_min = raw_r < self.min_radius_pt;
        let radius_pt = crate::clamp_f64_safe(raw_r, self.min_radius_pt, self.max_radius_pt);
        if v > 0.0 { BubbleMarkKind::Positive { radius_pt, clamped_to_min } } else { BubbleMarkKind::Negative { radius_pt, clamped_to_min } }
    }

    /// Data magnitude below which non-zero values clamp to `min_radius_pt`:
    /// `max_abs * (min_radius_pt / max_radius_pt)^2`.
    #[must_use]
    pub fn min_threshold_value(&self) -> f64 {
        if self.max_abs <= 0.0 || self.max_radius_pt <= 0.0 {
            return 0.0;
        }
        let ratio = crate::clamp_f64_safe(self.min_radius_pt / self.max_radius_pt, 0.0, 1.0);
        self.max_abs * ratio * ratio
    }
}

/// Compute evenly spaced discrete bubble radius in `[min_radius_pt, max_radius_pt]` for
/// a categorical level at zero-based index `level_idx` out of `level_count`.
#[must_use]
pub fn categorical_bubble_radius(level_idx: usize, level_count: usize, min_radius_pt: f64, max_radius_pt: f64) -> f64 {
    let lo_raw = if min_radius_pt.is_finite() { min_radius_pt } else { 2.0 };
    let hi_raw = if max_radius_pt.is_finite() { max_radius_pt } else { 12.0 };
    let lo = lo_raw.min(hi_raw).max(1.2);
    let hi = hi_raw.max(lo_raw).max(lo);
    if level_count <= 1 {
        return 0.5 * (lo + hi);
    }
    let t = (level_idx.min(level_count - 1) as f64) / ((level_count - 1) as f64);
    lo + (hi - lo) * t
}

fn build_guide_rows_with_categories(scale: &BubbleSizeScale, categories: Option<&[(String, f64)]>) -> Vec<GuideRow> {
    if let Some(cats) = categories
        && !cats.is_empty()
    {
        let mut rows: Vec<GuideRow> = cats
            .iter()
            .map(|(label, radius_pt)| GuideRow {
                mark: BubbleMarkKind::Positive { radius_pt: *radius_pt, clamped_to_min: false },
                label: label.clone(),
            })
            .collect();
        if scale.missing_count > 0 {
            rows.push(GuideRow { mark: scale.map(None), label: String::from("No size") });
        }
        return rows;
    }
    build_guide_rows(scale)
}

fn build_guide_rows(scale: &BubbleSizeScale) -> Vec<GuideRow> {
    let mut rows: Vec<GuideRow> = Vec::new();
    if scale.max_abs > 0.0 {
        let sign_both = scale.has_positive && scale.has_negative;
        let hi_val = scale.max_abs;
        let mid_val = scale.max_abs * 0.25;
        let thresh = scale.min_threshold_value();

        if scale.has_positive {
            let prefix = if sign_both { "+" } else { "" };
            rows.push(GuideRow { mark: scale.map(Some(hi_val)), label: format!("{prefix}{}", format_scalar_clean(hi_val)) });
            if !scale.has_clamped_small && mid_val > thresh * 1.1 {
                rows.push(GuideRow { mark: scale.map(Some(mid_val)), label: format!("{prefix}{}", format_scalar_clean(mid_val)) });
            }
            if scale.has_clamped_small {
                rows.push(GuideRow { mark: scale.map(Some(thresh * 0.5)), label: format!("\u{2264} {}", format_scalar_clean(thresh)) });
            }
        }

        if scale.has_negative {
            rows.push(GuideRow { mark: scale.map(Some(-hi_val)), label: format!("\u{2212}{}", format_scalar_clean(hi_val)) });
            if !scale.has_positive && !scale.has_clamped_small && mid_val > thresh * 1.1 {
                rows.push(GuideRow { mark: scale.map(Some(-mid_val)), label: format!("\u{2212}{}", format_scalar_clean(mid_val)) });
            }
            if !scale.has_positive && scale.has_clamped_small {
                rows.push(GuideRow { mark: scale.map(Some(-thresh * 0.5)), label: format!("\u{2265} \u{2212}{}", format_scalar_clean(thresh)) });
            }
        }
    }

    if scale.has_zero || scale.max_abs <= 0.0 {
        rows.push(GuideRow { mark: scale.map(Some(0.0)), label: String::from("0") });
    }
    if scale.missing_count > 0 {
        rows.push(GuideRow { mark: scale.map(None), label: String::from("No size") });
    }
    rows
}

/// Reserve width in points for the bubble size guide in the right gutter.
#[must_use]
pub fn bubble_size_guide_width_pt(scale: &BubbleSizeScale, title: &str) -> f64 {
    bubble_size_guide_width_pt_with_categories(scale, title, None)
}

/// Reserve width in points for a continuous or categorical bubble size guide in the right gutter.
#[must_use]
pub fn bubble_size_guide_width_pt_with_categories(scale: &BubbleSizeScale, title: &str, categories: Option<&[(String, f64)]>) -> f64 {
    let typography = curvebook_text::ExportTypography::bundled_only();
    let heading = if title.trim().is_empty() { "Size" } else { title.trim() };
    let title_w = curvebook_text::measure_text_pt_with_typography(&RichText::plain(heading), 8.5, typography, None).width_pt;
    let rows = build_guide_rows_with_categories(scale, categories);
    let max_mark_r = rows.iter().map(|row| row.mark.radius_pt()).fold(scale.max_radius_pt.max(2.0), f64::max);
    let max_label_w = rows
        .iter()
        .map(|row| curvebook_text::measure_text_pt_with_typography(&RichText::plain(&row.label), 7.5, typography, None).width_pt)
        .fold(0.0_f64, f64::max);
    let row_w = 1.0 + max_mark_r * 2.0 + 5.0 + max_label_w + 4.0;
    row_w.max(title_w + 8.0).max(66.0)
}

struct GuideRow {
    mark: BubbleMarkKind,
    label: String,
}

/// Draw the bubble size guide using the exact same [`BubbleSizeScale::map`] function as plot marks (`F5.1`).
pub fn draw_bubble_size_guide(scene: &mut ChartScene, scale: &BubbleSizeScale, title: &str, rect: RectPt, style: &ResolvedFigureStyle) {
    draw_bubble_size_guide_with_categories(scene, scale, title, None, rect, style);
}

/// Draw a continuous or discrete categorical bubble size guide (`F5.1`).
pub fn draw_bubble_size_guide_with_categories(
    scene: &mut ChartScene,
    scale: &BubbleSizeScale,
    title: &str,
    categories: Option<&[(String, f64)]>,
    rect: RectPt,
    style: &ResolvedFigureStyle,
) {
    let rows = build_guide_rows_with_categories(scale, categories);
    if rows.is_empty() {
        return;
    }

    let gx = rect.x.clamp_or_lo(0.0, scene.width_pt.max(0.0));
    let gy = rect.y.clamp_or_lo(0.0, scene.height_pt.max(0.0));
    let gw = rect.width.min((scene.width_pt - gx).max(0.0)).max(0.0);
    let gh = rect.height.min((scene.height_pt - gy).max(0.0)).max(0.0);
    if gw < 12.0 || gh < 12.0 {
        return;
    }
    let guide_rect = RectPt::new(gx, gy, gw, gh);
    let typography = curvebook_text::ExportTypography::bundled_only();

    let mut label_pt = style.dense_pt.max(6.0);
    let mut title_pt = style.legend_pt.max(6.0);
    let mut heading_gap = 6.0_f64;
    let mut row_gap = 3.0_f64;

    let calc_total_h = |tp: f64, lp: f64, hg: f64, rg: f64| -> f64 {
        let rows_h: f64 = rows.iter().map(|row| (row.mark.radius_pt() * 2.0).max(lp + 2.0)).sum();
        tp + hg + rows_h + (rows.len().saturating_sub(1) as f64) * rg
    };
    if calc_total_h(title_pt, label_pt, heading_gap, row_gap) > gh {
        heading_gap = 2.5;
        row_gap = 1.0;
        let need_h = calc_total_h(title_pt, label_pt, heading_gap, row_gap);
        if need_h > gh && need_h > 0.0 {
            let scale_f = (gh / need_h).clamp_or_lo(0.70, 1.0);
            title_pt = (title_pt * scale_f).max(5.5);
            label_pt = (label_pt * scale_f).max(5.5);
        }
    }

    scene.primitives.push(ScenePrimitive::PushClip { rect: guide_rect });

    let mut y = gy + title_pt;
    let heading_raw = if title.trim().is_empty() { "Size" } else { title.trim() };
    let heading = super::truncate_plain_to_width_pt(heading_raw, (gw - 2.0).max(8.0), title_pt, typography);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(heading),
        anchor_pt: PointPt::new(gx, y),
        anchor: TextAnchor::Start,
        font_size_pt: title_pt,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    y += heading_gap;

    let max_mark_r = rows.iter().map(|row| row.mark.radius_pt()).fold(2.0_f64, f64::max);
    let cx = gx + max_mark_r + 1.0;
    let label_x = cx + max_mark_r + 5.0;
    let avail_label_w = (guide_rect.right() - label_x - 1.0).max(8.0);

    for row in rows {
        let r_pt = row.mark.radius_pt();
        let row_h = (r_pt * 2.0).max(label_pt + 2.0);
        if y + row_h > guide_rect.bottom() + 0.5 {
            break;
        }
        let cy = y + row_h * 0.5;
        let center = PointPt::new(cx, cy);

        let marker = match row.mark {
            BubbleMarkKind::Positive { radius_pt, .. } => MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Filled,
                size_pt: radius_pt * 2.0,
                fill_color: GUIDE_FILL_COLOR,
                stroke_color: GUIDE_STROKE_COLOR,
                stroke_width_pt: 0.75,
            },
            BubbleMarkKind::Negative { radius_pt, .. } => MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Open,
                size_pt: radius_pt * 2.0,
                fill_color: Rgba8::TRANSPARENT,
                stroke_color: GUIDE_STROKE_COLOR,
                stroke_width_pt: 1.0,
            },
            BubbleMarkKind::Zero { radius_pt } => MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Filled,
                size_pt: radius_pt * 2.0,
                fill_color: GUIDE_STROKE_COLOR,
                stroke_color: GUIDE_STROKE_COLOR,
                stroke_width_pt: 0.5,
            },
            BubbleMarkKind::Missing { radius_pt } => MarkerStyle {
                shape: MarkerShape::Cross,
                fill_mode: MarkerFillMode::Open,
                size_pt: radius_pt * 2.0,
                fill_color: Rgba8::TRANSPARENT,
                stroke_color: NO_SIZE_STROKE_COLOR,
                stroke_width_pt: 1.0,
            },
        };
        emit_marker(&mut scene.primitives, center, &marker, Some(guide_rect));

        if label_x < guide_rect.right() - 2.0 {
            let fitted = super::truncate_plain_to_width_pt(&row.label, avail_label_w, label_pt, typography);
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain(fitted),
                anchor_pt: PointPt::new(label_x, cy + label_pt * 0.35),
                anchor: TextAnchor::Start,
                font_size_pt: label_pt,
                rotation_deg: 0.0,
                color: Rgba8::rgb(40, 44, 52),
            }));
        }

        y += row_h + row_gap;
    }

    scene.primitives.push(ScenePrimitive::PopClip);
}
