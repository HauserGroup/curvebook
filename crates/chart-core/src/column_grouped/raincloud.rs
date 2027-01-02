//! Raincloud GDO renderer composing a half-violin density cloud, a compact quartile
//! box-and-whisker with median rule, and deterministic non-overlapping replicate points in three
//! disjoint transverse bands (`F4.1`, `F4.2`).
//!
//! # References
//! - Allen, M., Poggiali, D., Whitaker, K., Marshall, T. R., & Kievit, R. A. (2019). Raincloud
//!   plots: a multi-platform tool for robust data visualization. *Wellcome Open Research*, 4, 63.
//!   `doi:10.12688/wellcomeopenres.15191.1`.
//! - Silverman, B. W. (1986). *Density Estimation for Statistics and Data Analysis*. Chapman & Hall.
//!   (Gaussian kernel density estimation with rule-of-thumb bandwidth `0.9 * min(s, IQR / 1.34) * n^(-1/5)`, eq. 3.31.)
//! - Tukey, J. W. (1977). *Exploratory Data Analysis*. Addison-Wesley. (1.5 × IQR box-and-whisker fences.)

use curvebook_doc::{GraphicalDataObject, ReplicateOverlayStyle, SubcolumnMode, WhiskerMethod};
use curvebook_palette::{FillPattern, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::common::quartiles_hinge;

use super::items::{
    ItemRenderFlags, PresumIntervalCfg, ReplicateDotCtx, build_kde_profile, compute_box_whiskers, emit_clipped_domain_warning,
    emit_replicate_dots_oriented, render_presummarized_range_box, render_presummarized_summary_interval,
};
use super::summary_bars::{
    SegmentedBoxWhiskerCfg, SegmentedViolinContourCfg, emit_patterned_violin_contour, emit_segmented_box_and_whiskers,
    emit_segmented_violin_contours, maybe_warn_violin_tails_clamped, warn_hidden_center,
};
use super::{CategorySlotItem, ExtractedKind, RawObs, SlotGeom, raw_values, sorted_finite_obs};
use crate::scene::{ChartScene, ChartWarning, StrokePaint};
use crate::xy::SegmentedAxis;

/// Orientation-parameterized raincloud configuration shared across column, grouped, and
/// multivariate categorical summary renderers (`F4.1`).
#[doc(hidden)]
pub struct RaincloudRenderCfg<'a> {
    pub override_idx: &'a crate::PointOverrideIndex<'a>,
    pub override_series_index: Option<usize>,
    pub cx: f64,
    pub half_max_w: f64,
    pub fill_color: Rgba8,
    pub stroke_color: Rgba8,
    pub fill_pattern: FillPattern,
    pub whiskers: WhiskerMethod,
    pub clip_to_observed_range: bool,
    pub point_style: ReplicateOverlayStyle,
    pub marker: Option<MarkerStyle>,
    pub val_axis: &'a SegmentedAxis,
    pub series_label: &'a str,
    pub is_horizontal: bool,
    pub legacy_v1: bool,
    pub cached_unclipped_kde: Option<&'a [(f64, f64)]>,
}

pub(super) fn render_raincloud_item_oriented(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    item: &CategorySlotItem,
    slot: SlotGeom,
    val_axis: &SegmentedAxis,
    flags: ItemRenderFlags,
) -> Option<f64> {
    let ItemRenderFlags { is_horizontal, legacy_v1, style, .. } = flags;
    let GraphicalDataObject::Raincloud { fill_color, stroke_color, whiskers, clip_to_observed_range, point_style, marker } = item.gdo else {
        return None;
    };
    let marker = marker.map(|m| style.resolve_marker_style(m, item.override_series_index, item.style_overrides));
    match &item.payload {
        ExtractedKind::Raw(obs) => {
            let sorted_obs = sorted_finite_obs(obs);
            render_raincloud_obs(
                scene,
                &sorted_obs,
                &RaincloudRenderCfg {
                    override_idx,
                    override_series_index: item.override_series_index,
                    cx: slot.cx,
                    half_max_w: slot.width_pt * 0.48,
                    fill_color,
                    stroke_color,
                    fill_pattern: item.fill_pattern,
                    whiskers,
                    clip_to_observed_range,
                    point_style,
                    marker,
                    val_axis,
                    series_label: &item.match_label,
                    is_horizontal,
                    legacy_v1,
                    cached_unclipped_kde: item.cached_unclipped_kde.as_deref(),
                },
            )
        }
        ExtractedKind::PreSummarized { mode, center, lower, upper, source } => {
            if !scene.warnings.iter().any(|w| w.code == "raincloud_unsupported_pre_summarized") {
                scene.warnings.push(ChartWarning::new(
                    "raincloud_unsupported_pre_summarized",
                    format!(
                        "raincloud density and raw points require raw replicate observations; rendered summary interval instead for pre-summarized ({mode:?}) data"
                    ),
                ));
            }
            let cfg = PresumIntervalCfg {
                override_idx,
                override_series_index: item.override_series_index,
                slot,
                val_axis,
                series_label: &item.match_label,
                is_horizontal,
                fill_color,
                stroke_color,
                fill_pattern: item.fill_pattern,
            };
            if matches!(*mode, SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr) {
                render_presummarized_range_box(scene, *lower, *center, *upper, &cfg)
                    .or_else(|| render_presummarized_summary_interval(scene, *center, *lower, *upper, source, &cfg))
            } else {
                render_presummarized_summary_interval(scene, *center, *lower, *upper, source, &cfg)
            }
        }
    }
}

/// Render a raincloud plot for `sorted_obs` with three strictly disjoint transverse bands:
/// raw points (`[-1.00, -0.24] * dir * half_w`), compact box/median (`[-0.18, +0.04] * dir * half_w`),
/// and half-violin density (`[+0.10, +1.00] * dir * half_w`).
#[doc(hidden)]
pub fn render_raincloud_obs(scene: &mut ChartScene, sorted_obs: &[RawObs], cfg: &RaincloudRenderCfg<'_>) -> Option<f64> {
    if sorted_obs.is_empty() {
        return None;
    }
    let cx = cfg.cx;
    let half_w = if cfg.half_max_w.is_finite() && cfg.half_max_w > 0.0 { cfg.half_max_w } else { 2.0 };
    let val_axis = cfg.val_axis;
    let is_horizontal = cfg.is_horizontal;
    let stroke_color = cfg.stroke_color;
    let clip = scene.plot_rect_pt;
    let sorted = raw_values(sorted_obs);
    let (q1, median, q3) = quartiles_hinge(&sorted)?;

    // Vertical: dots left (-), box center, cloud right (+).
    // Horizontal: cloud top (-), box center, dots bottom (+).
    let dir = if is_horizontal { -1.0 } else { 1.0 };

    let mut extent_pt = if is_horizontal { clip.x } else { clip.bottom() };

    // 1. Half-violin ("cloud") in `[+0.10, +1.00] * dir * half_w`.
    let (profile, unclipped_bounds) = build_kde_profile(&sorted, cfg.clip_to_observed_range, val_axis, cfg.cached_unclipped_kde);
    if !cfg.clip_to_observed_range {
        maybe_warn_violin_tails_clamped(&mut scene.warnings, val_axis, unclipped_bounds, "raincloud");
    }
    if sorted.len() >= 2
        && curvebook_math::sum::varies_only_by_rounding(&sorted)
        && !scene.warnings.iter().any(|w| w.code == "degenerate_constant_kde")
    {
        scene.warnings.push(ChartWarning::new(
            "degenerate_constant_kde",
            "KDE density is undefined for constant observations (zero variance); rendered box/points without density cloud",
        ));
    }
    if profile.len() >= 2 {
        let violin_base = cx + dir * 0.10 * half_w;
        let violin_span = dir * 0.90 * half_w;
        let contour_cfg = SegmentedViolinContourCfg {
            profile: profile.as_ref(),
            base_coord_pt: violin_base,
            left_scale: 0.0,
            right_scale: violin_span,
            val_axis,
            is_horizontal,
            legacy_v1: cfg.legacy_v1,
            clip,
        };
        if let Some(cloud_ext) = emit_segmented_violin_contours(scene, &contour_cfg, |scene, path, seg_clip| {
            emit_patterned_violin_contour(scene, path, cfg.fill_color, cfg.fill_pattern, stroke_color, seg_clip);
        }) {
            extent_pt = if is_horizontal { extent_pt.max(cloud_ext) } else { extent_pt.min(cloud_ext) };
        }
    }

    // 2. Compact Box-and-Whisker + Median in `[-0.18, +0.04] * dir * half_w`.
    let box_cx = cx - dir * 0.07 * half_w;
    let box_w = 0.22 * half_w;
    let (w_lo, w_hi, _) = compute_box_whiskers(&sorted, q1, q3, cfg.whiskers);
    let (_, _, c_q1) = val_axis.map_clamped_to_nearest(q1);
    let (_, _, c_med) = val_axis.map_clamped_to_nearest(median);
    let (_, _, c_q3) = val_axis.map_clamped_to_nearest(q3);
    let (_, _, c_wlo) = val_axis.map_clamped_to_nearest(w_lo);
    let (_, _, c_whi) = val_axis.map_clamped_to_nearest(w_hi);
    if c_q1 || c_med || c_q3 || c_wlo || c_whi {
        emit_clipped_domain_warning(&mut scene.warnings, val_axis, &[q1, median, q3, w_lo, w_hi]);
        warn_hidden_center(&mut scene.warnings, val_axis, cfg.series_label, median);
    }
    let box_ext = emit_segmented_box_and_whiskers(
        scene,
        w_lo,
        q1,
        median,
        q3,
        w_hi,
        &SegmentedBoxWhiskerCfg {
            cx: box_cx,
            box_w,
            cap_half: box_w * 0.36,
            val_axis,
            is_horizontal,
            fill_color: cfg.fill_color,
            fill_pattern: cfg.fill_pattern,
            whisker_stroke: StrokePaint::solid(stroke_color, 0.9),
            box_stroke: StrokePaint::solid(stroke_color, 1.0),
            median_stroke: StrokePaint::solid(stroke_color, 1.6),
        },
    );
    extent_pt = if is_horizontal { extent_pt.max(box_ext) } else { extent_pt.min(box_ext) };

    // 3. Deterministic beeswarm/aligned raw points ("rain") in `[-1.00, -0.24] * dir * half_w`.
    let dots_cx = cx - dir * 0.62 * half_w;
    let dots_band_half = 0.38 * half_w;
    let max_dot_size_pt = (dots_band_half * 1.5).max(1.2);
    let dot_style = if let Some(m) = cfg.marker {
        let size_pt = if m.size_pt.is_finite() && m.size_pt > 0.0 { m.size_pt.min(max_dot_size_pt) } else { 3.2_f64.min(max_dot_size_pt) };
        MarkerStyle { size_pt, ..m }
    } else {
        let dot_size_pt = 3.2_f64.min(max_dot_size_pt);
        let (dot_stroke_color, dot_stroke_width) = if cfg.legacy_v1 { (Rgba8::WHITE, 0.4) } else { (stroke_color, 0.0) };
        MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: dot_size_pt,
            fill_color: cfg.fill_color.with_alpha(255),
            stroke_color: dot_stroke_color,
            stroke_width_pt: dot_stroke_width,
        }
    };
    let dots_max_half_w = (dots_band_half - 0.5 * dot_style.size_pt).max(0.0);
    let dot_ctx = ReplicateDotCtx {
        override_idx: cfg.override_idx,
        override_series_index: cfg.override_series_index,
        cx: dots_cx,
        max_half_w: dots_max_half_w,
        val_axis,
        style: cfg.point_style,
        marker: &dot_style,
        series_label: cfg.series_label,
        is_horizontal,
    };
    if let Some(dot_ext) = emit_replicate_dots_oriented(scene, sorted_obs, &dot_ctx) {
        extent_pt = if is_horizontal { extent_pt.max(dot_ext) } else { extent_pt.min(dot_ext) };
    }

    Some(extent_pt)
}
