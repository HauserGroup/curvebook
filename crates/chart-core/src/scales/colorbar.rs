//! Shared continuous colour-mapping evaluation (`ColorScale`, `color_bins`, `lowclip`,
//! `highclip`, `nan_color`) and vertical colorbar rendering with optional triangular clip caps.

use curvebook_doc::{ColorChannelMapping, ColorScale, TickLabelFormat};
use curvebook_math::{AxisScale, SafeClamp};
use curvebook_palette::{ColorRamp, ColormapKind, Rgba8};
use curvebook_text::{ExportTypography, LocaleNumberPolicy, measure_text_pt_with_typography, parse_markup};

use super::segments::sanitize_linear_range;
use super::ticks::format_tick_markup;
use super::{LOG_POSITIVE_FLOOR_DEFAULT, truncate_rich_to_width_pt};
use crate::scene::{ChartScene, ChartWarning, FillPaint, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};
use crate::survival_cat::normalize_domain_fraction;

const COLORBAR_STEPS: usize = 48;
const MAX_COLORBAR_LOG_TICKS: usize = 256;

/// Resolved continuous colour mapping specification shared by heatmaps and multivariate plots.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct ContinuousColorSpec {
    pub ramp: ColorRamp,
    pub dom_lo: f64,
    pub dom_hi: f64,
    pub scale: ColorScale,
    pub color_bins: Option<u8>,
    pub lowclip: Option<Rgba8>,
    pub highclip: Option<Rgba8>,
    pub nan_color: Option<Rgba8>,
    pub center: Option<f64>,
}

/// Return `true` when `ramp` is a named diverging colour map (`F4.13`).
#[must_use]
#[doc(hidden)]
pub fn is_diverging_ramp(ramp: &ColorRamp) -> bool {
    matches!(ramp, ColorRamp::Named { id, .. } if id.kind() == ColormapKind::Diverging)
}

/// Apply symmetric diverging centring (`center ± half_width`) when `ramp` is diverging and
/// `center` is `Some(c)` (`F4.13`, `FD19`).
///
/// When every observation equals `center` (`half_width == 0.0`), returns `center ± 1.0` (or
/// `center * 0.1..center * 10.0` on `Log10` when `center > 0`) so all values map cleanly to `0.5`
/// without dividing by zero. When `center` is `None` (legacy `F2.11`) or `ramp` is not diverging,
/// returns `(lo, hi)` unchanged.
#[must_use]
#[doc(hidden)]
pub fn apply_diverging_center_domain(ramp: &ColorRamp, scale: ColorScale, center: Option<f64>, lo: f64, hi: f64) -> (f64, f64) {
    if !is_diverging_ramp(ramp) {
        return (lo, hi);
    }
    let Some(c) = center.filter(|v| v.is_finite()) else {
        return (lo, hi);
    };
    match scale {
        ColorScale::Log10 => {
            if c <= 0.0 || !lo.is_finite() || !hi.is_finite() || lo <= 0.0 || hi <= 0.0 {
                return if c > 0.0 && (!lo.is_finite() || !hi.is_finite()) { (c * 0.1, c * 10.0) } else { (lo, hi) };
            }
            let log_c = c.log10();
            let half_log = (lo.log10() - log_c).abs().max((hi.log10() - log_c).abs());
            if !half_log.is_finite() || half_log == 0.0 {
                (c * 0.1, c * 10.0)
            } else {
                (10.0_f64.powf(log_c - half_log), 10.0_f64.powf(log_c + half_log))
            }
        }
        ColorScale::Linear => {
            if !lo.is_finite() || !hi.is_finite() {
                return (c - 1.0, c + 1.0);
            }
            let half_width = (lo - c).abs().max((hi - c).abs());
            if !half_width.is_finite() || half_width == 0.0 { (c - 1.0, c + 1.0) } else { (c - half_width, c + half_width) }
        }
        ColorScale::Symlog10 { linthresh } => {
            let eff_lt = if linthresh.is_finite() && linthresh > 0.0 { linthresh } else { 1.0 };
            let symlog = ColorScale::Symlog10 { linthresh: eff_lt };
            let axis_scale = curvebook_doc::AxisScale::Symlog10 { linthresh: eff_lt };
            let inv_pair = |a: f64, b: f64| match (crate::scales::scale_inverse(axis_scale, a), crate::scales::scale_inverse(axis_scale, b)) {
                (Some(x), Some(y)) if x.is_finite() && y.is_finite() && x < y => (x, y),
                _ => (lo, hi),
            };
            let Some(t_c) = symlog.transform(c) else {
                return (lo, hi);
            };
            if !lo.is_finite() || !hi.is_finite() {
                return inv_pair(t_c - 1.0, t_c + 1.0);
            }
            let (Some(t_lo), Some(t_hi)) = (symlog.transform(lo), symlog.transform(hi)) else {
                return inv_pair(t_c - 1.0, t_c + 1.0);
            };
            let half_t = (t_lo - t_c).abs().max((t_hi - t_c).abs());
            if !half_t.is_finite() || half_t == 0.0 { inv_pair(t_c - 1.0, t_c + 1.0) } else { inv_pair(t_c - half_t, t_c + half_t) }
        }
    }
}

impl ContinuousColorSpec {
    /// Construct a default linear unbinned spec over `[dom_lo, dom_hi]` with no clip/NaN overrides.
    #[must_use]
    pub fn linear_default(ramp: ColorRamp, dom_lo: f64, dom_hi: f64) -> Self {
        Self { ramp, dom_lo, dom_hi, scale: ColorScale::Linear, color_bins: None, lowclip: None, highclip: None, nan_color: None, center: None }
    }

    /// Extract a [`ContinuousColorSpec`] from a [`ColorChannelMapping::Continuous`] with placeholder
    /// bounds `(0.0, 1.0)` before domain resolution.
    #[must_use]
    pub fn from_channel(mapping: &ColorChannelMapping) -> Option<Self> {
        let ColorChannelMapping::Continuous { ramp, scale, color_bins, lowclip, highclip, nan_color, center, .. } = mapping else {
            return None;
        };
        Some(Self {
            ramp: ramp.clone(),
            dom_lo: 0.0,
            dom_hi: 1.0,
            scale: *scale,
            color_bins: *color_bins,
            lowclip: *lowclip,
            highclip: *highclip,
            nan_color: *nan_color,
            center: *center,
        })
    }

    /// Return a copy of `self` with domain `[dom_lo, dom_hi]`.
    #[must_use]
    pub fn with_domain(mut self, dom_lo: f64, dom_hi: f64) -> Self {
        self.dom_lo = dom_lo;
        self.dom_hi = dom_hi;
        self
    }

    /// Return a copy of `self` with diverging reference `center`.
    #[must_use]
    pub fn with_center(mut self, center: Option<f64>) -> Self {
        self.center = center;
        self
    }
}

/// Result of evaluating a scalar value through a [`ContinuousColorSpec`].
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorEvalResult {
    /// Resolved fill colour, or `None` when the value is missing/`NaN`/non-positive-on-log and `nan_color` is unset.
    pub color: Option<Rgba8>,
    /// True when the value was `<= 0.0` under [`ColorScale::Log10`].
    pub non_positive_log: bool,
}

/// Sanitize a `(min_v, max_v)` domain pair for `scale`, recording an advisory warning when a
/// `Log10` or `Symlog10` domain parameter is invalid and must fall back.
#[doc(hidden)]
pub fn sanitize_color_domain(scale: ColorScale, min_v: f64, max_v: f64, fallback: (f64, f64), warnings: &mut Vec<ChartWarning>) -> (f64, f64) {
    match scale {
        ColorScale::Linear => sanitize_linear_range(min_v, max_v, fallback),
        ColorScale::Symlog10 { linthresh } => {
            if !linthresh.is_finite() || linthresh <= 0.0 {
                warnings.push(ChartWarning::new(
                    "invalid_symlog_linthresh",
                    "symlog10 color scale linthresh must be finite and > 0; using fallback threshold 1.0",
                ));
            }
            sanitize_linear_range(min_v, max_v, fallback)
        }
        ColorScale::Log10 => sanitize_log10_color_domain(min_v, max_v, fallback, warnings),
    }
}

fn sanitize_log10_color_domain(min_v: f64, max_v: f64, fallback: (f64, f64), warnings: &mut Vec<ChartWarning>) -> (f64, f64) {
    let valid_fallback =
        if fallback.0.is_finite() && fallback.1.is_finite() && fallback.0 > 0.0 && fallback.1 > fallback.0 { fallback } else { (1.0, 100.0) };
    if !min_v.is_finite() || !max_v.is_finite() {
        return valid_fallback;
    }
    let (a, b) = if min_v <= max_v { (min_v, max_v) } else { (max_v, min_v) };
    if a > 0.0 && b > 0.0 {
        let span = b.log10() - a.log10();
        if span.is_finite() && span.abs() > 1e-12 {
            return (a, b);
        }
        let lo = a * 0.1;
        let hi = a * 10.0;
        if lo.is_finite() && hi.is_finite() && lo > 0.0 && lo < hi {
            return (lo, hi);
        }
        return valid_fallback;
    }
    warnings.push(ChartWarning::new(
        "invalid_log_color_domain",
        "log10 color scale requires strictly positive domain bounds; clamped to positive fallback",
    ));
    if b > 0.0 {
        let lo = (b * 1e-3).clamp_or_lo(LOG_POSITIVE_FLOOR_DEFAULT, 1.0);
        if lo < b {
            return (lo, b);
        }
    }
    valid_fallback
}

/// Discretize normalized fraction `t` in `[0.0, 1.0]` into `N` crisp bands when `color_bins` is set.
#[must_use]
pub(crate) fn quantize_t(t: f64, color_bins: Option<u8>) -> f64 {
    let clamped = if t.is_finite() { t.clamp_or_lo(0.0, 1.0) } else { 0.0 };
    match color_bins {
        None | Some(0) => clamped,
        Some(1) => 0.5,
        Some(n) => {
            let idx = ((clamped * f64::from(n)).floor() as usize).min(usize::from(n) - 1);
            (idx as f64) / f64::from(n - 1)
        }
    }
}

fn effective_scale(scale: ColorScale) -> ColorScale {
    match scale {
        ColorScale::Symlog10 { linthresh } if !linthresh.is_finite() || linthresh <= 0.0 => ColorScale::Symlog10 { linthresh: 1.0 },
        other => other,
    }
}

/// Evaluate a scalar value through `spec` (handling `NaN`, non-positive `Log10` values, `lowclip`,
/// `highclip`, nonlinear `ColorScale`, and `color_bins` discretization).
#[must_use]
#[doc(hidden)]
pub fn evaluate_continuous_color(val: f64, spec: &ContinuousColorSpec) -> ColorEvalResult {
    if !val.is_finite() {
        return ColorEvalResult { color: spec.nan_color, non_positive_log: false };
    }
    let scale = effective_scale(spec.scale);
    if matches!(scale, ColorScale::Log10) && val <= 0.0 {
        return ColorEvalResult { color: spec.nan_color, non_positive_log: true };
    }
    if val < spec.dom_lo {
        let color = spec.lowclip.unwrap_or_else(|| spec.ramp.sample(quantize_t(0.0, spec.color_bins)));
        return ColorEvalResult { color: Some(color), non_positive_log: false };
    }
    if val > spec.dom_hi {
        let color = spec.highclip.unwrap_or_else(|| spec.ramp.sample(quantize_t(1.0, spec.color_bins)));
        return ColorEvalResult { color: Some(color), non_positive_log: false };
    }
    let (Some(g_v), Some(g_lo), Some(g_hi)) = (scale.transform(val), scale.transform(spec.dom_lo), scale.transform(spec.dom_hi)) else {
        return ColorEvalResult { color: spec.nan_color, non_positive_log: matches!(scale, ColorScale::Log10) && val <= 0.0 };
    };
    let t = normalize_domain_fraction(g_v, g_lo, g_hi);
    let q = quantize_t(t, spec.color_bins);
    ColorEvalResult { color: Some(spec.ramp.sample(q)), non_positive_log: false }
}

/// Emit a single summary `ChartWarning` when non-positive values are skipped/masked on a `Log10` color scale (`F4.3`).
#[doc(hidden)]
pub fn emit_non_positive_log_color_warning(count: usize, warnings: &mut Vec<ChartWarning>) {
    if count > 0 {
        warnings.push(ChartWarning::new("non_positive_on_log_color_scale", format!("masked {count} non-positive value(s) on Log10 colour scale")));
    }
}

/// Render a colour-bar guide for `spec` inside `bar_rect` (`F2.8`), supporting stepped `color_bins`,
/// nonlinear `ColorScale` ticks, and triangular `lowclip` / `highclip` end-caps.
#[doc(hidden)]
pub fn draw_colorbar(scene: &mut ChartScene, spec: &ContinuousColorSpec, title: &str, bar_rect: RectPt, style: &crate::ResolvedFigureStyle) {
    let typography = ExportTypography::bundled_only();
    let cap_h_raw = (bar_rect.width * 0.8).clamp_or_lo(4.5, (bar_rect.height * 0.16).max(4.5));
    let n_caps = usize::from(spec.highclip.is_some()) + usize::from(spec.lowclip.is_some());
    let cap_h = if n_caps > 0 {
        let max_cap_total = (bar_rect.height - 8.0).max(0.0);
        cap_h_raw.min(max_cap_total / (n_caps as f64))
    } else {
        0.0
    };
    let top_cap_h = if spec.highclip.is_some() { cap_h } else { 0.0 };
    let bot_cap_h = if spec.lowclip.is_some() { cap_h } else { 0.0 };
    let grad_rect = RectPt::new(bar_rect.x, bar_rect.y + top_cap_h, bar_rect.width, (bar_rect.height - top_cap_h - bot_cap_h).max(1.0));

    match spec.color_bins {
        Some(n) if n >= 2 => {
            let count = usize::from(n);
            let band_h = grad_rect.height / f64::from(n);
            for i in 0..count {
                let bin_idx = count - 1 - i;
                let color = spec.ramp.sample((bin_idx as f64) / f64::from(n - 1));
                let y = grad_rect.y + (i as f64) * band_h;
                let h = if i + 1 == count { (grad_rect.bottom() - y).max(0.5) } else { band_h + 0.25 };
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::rect(RectPt::new(grad_rect.x, y, grad_rect.width, h)),
                    fill: Some(FillPaint::solid(color)),
                    stroke: None,
                    clip: None,
                });
            }
        }
        Some(1) => {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::rect(grad_rect),
                fill: Some(FillPaint::solid(spec.ramp.sample(0.5))),
                stroke: None,
                clip: None,
            });
        }
        _ => {
            let clamp_last_slice = !matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
            let step_h = grad_rect.height / (COLORBAR_STEPS as f64);
            for i in 0..COLORBAR_STEPS {
                let color = spec.ramp.sample(1.0 - ((i as f64) + 0.5) / (COLORBAR_STEPS as f64));
                let y = grad_rect.y + (i as f64) * step_h;
                let h = if clamp_last_slice && i + 1 == COLORBAR_STEPS { (grad_rect.bottom() - y).max(0.5) } else { step_h + 0.5 };
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::rect(RectPt::new(grad_rect.x, y, grad_rect.width, h)),
                    fill: Some(FillPaint::solid(color)),
                    stroke: None,
                    clip: None,
                });
            }
        }
    }

    let border_w = if style.reference_pt.is_finite() && style.reference_pt > 0.0 { style.reference_pt } else { 1.0 };
    let border_stroke = Some(StrokePaint::solid(Rgba8::BLACK, border_w));
    scene.primitives.push(ScenePrimitive::Path { path: Path2D::rect(grad_rect), fill: None, stroke: border_stroke, clip: None });

    if let Some(hc) = spec.highclip
        && top_cap_h > 0.0
    {
        let tri = Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(grad_rect.x, grad_rect.y)),
                PathCmd::LineTo(PointPt::new(bar_rect.x + bar_rect.width * 0.5, bar_rect.y)),
                PathCmd::LineTo(PointPt::new(grad_rect.right(), grad_rect.y)),
                PathCmd::Close,
            ],
        };
        scene.primitives.push(ScenePrimitive::Path { path: tri, fill: Some(FillPaint::solid(hc)), stroke: border_stroke, clip: None });
    }

    if let Some(lc) = spec.lowclip
        && bot_cap_h > 0.0
    {
        let tri = Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(grad_rect.x, grad_rect.bottom())),
                PathCmd::LineTo(PointPt::new(bar_rect.x + bar_rect.width * 0.5, bar_rect.bottom())),
                PathCmd::LineTo(PointPt::new(grad_rect.right(), grad_rect.bottom())),
                PathCmd::Close,
            ],
        };
        scene.primitives.push(ScenePrimitive::Path { path: tri, fill: Some(FillPaint::solid(lc)), stroke: border_stroke, clip: None });
    }

    if !title.trim().is_empty() {
        let title_rich = parse_markup(title);
        let tm = measure_text_pt_with_typography(&title_rich, style.colorbar_title_pt, typography, None);
        let half_w = tm.width_pt * 0.5;
        let tx = (bar_rect.x + bar_rect.width * 0.5).clamp_or_lo(half_w + 2.0, (scene.width_pt - half_w - 2.0).max(half_w + 2.0));
        let min_ty = tm.ascent_pt.max(style.colorbar_title_pt * 0.85) + 1.0;
        let ty = (bar_rect.y - 5.0).max(min_ty).min((scene.height_pt - 2.0).max(min_ty));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: title_rich,
            anchor_pt: PointPt::new(tx, ty),
            anchor: TextAnchor::Middle,
            font_size_pt: style.colorbar_title_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }

    let mut unused_warn = Vec::new();
    let scale = effective_scale(spec.scale);
    let (lo, hi) = sanitize_color_domain(scale, spec.dom_lo, spec.dom_hi, (0.0, 1.0), &mut unused_warn);
    let policy = LocaleNumberPolicy::default();
    let tick_x = bar_rect.right() + 4.0;
    let avail_tick_w = (scene.width_pt - tick_x - 2.0).max(8.0);
    let fmt_scale = if matches!(scale, ColorScale::Log10) { AxisScale::Log10 } else { AxisScale::Linear };
    let fmt = |v: f64| if v.is_finite() { format_tick_markup(v, fmt_scale, TickLabelFormat::Decimal, &policy) } else { String::new() };

    let diverging_center = is_diverging_ramp(&spec.ramp).then_some(spec.center).flatten().filter(|c| c.is_finite() && *c > lo && *c < hi);
    let candidates = colorbar_tick_candidates(scale, lo, hi, diverging_center);
    let max_tick_w = candidates
        .iter()
        .map(|(v, _)| measure_text_pt_with_typography(&parse_markup(&fmt(*v)), style.colorbar_tick_pt, typography, None).width_pt)
        .fold(0.0_f64, f64::max);
    let tick_fs = if max_tick_w > avail_tick_w && max_tick_w > 0.0 {
        (style.colorbar_tick_pt * (avail_tick_w / max_tick_w)).clamp_or_lo(5.5, style.colorbar_tick_pt)
    } else {
        style.colorbar_tick_pt
    };

    let y_for_t = |t: f64| -> f64 {
        let tc = t.clamp_or_lo(0.0, 1.0);
        let offset = 4.0 * tc * (2.0 - tc);
        grad_rect.bottom() - tc * grad_rect.height + offset
    };
    let filtered = thin_colorbar_ticks(candidates, &y_for_t, tick_fs, diverging_center);
    let min_y = tick_fs + 1.0;
    let max_y = (scene.height_pt - 2.0).max(min_y);
    for (val, t) in filtered {
        let rich = parse_markup(&fmt(val));
        let fitted = truncate_rich_to_width_pt(&rich, avail_tick_w, tick_fs, typography);
        let y = y_for_t(t);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: fitted,
            anchor_pt: PointPt::new(tick_x.min((scene.width_pt - 2.0).max(0.0)), y.clamp_or_lo(min_y, max_y)),
            anchor: TextAnchor::Start,
            font_size_pt: tick_fs,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
}

fn colorbar_tick_candidates(scale: ColorScale, lo: f64, hi: f64, diverging_center: Option<f64>) -> Vec<(f64, f64)> {
    match scale {
        ColorScale::Linear => {
            if let Some(c) = diverging_center.filter(|v| v.is_finite() && *v > lo && *v < hi) {
                let tc = normalize_domain_fraction(c, lo, hi);
                vec![(hi, 1.0), (c, tc), (lo, 0.0)]
            } else {
                vec![(hi, 1.0), (lo * 0.5 + hi * 0.5, 0.5), (lo, 0.0)]
            }
        }
        ColorScale::Log10 => {
            let (Some(g_lo), Some(g_hi)) = (scale.transform(lo), scale.transform(hi)) else {
                return vec![(hi, 1.0), (lo, 0.0)];
            };
            let span = g_hi - g_lo;
            if !span.is_finite() || span <= 0.0 {
                return vec![(hi, 1.0), (lo, 0.0)];
            }
            let k_min = g_lo.ceil() as i32;
            let k_max = g_hi.floor() as i32;
            let mut out = vec![(hi, 1.0)];
            let mut interior = Vec::new();
            if let Some(c) = diverging_center.filter(|v| v.is_finite() && *v > lo && *v < hi)
                && let Some(g_c) = scale.transform(c)
            {
                let tc = (g_c - g_lo) / span;
                if tc > 0.03 && tc < 0.97 {
                    interior.push((c, tc));
                }
            }
            if k_max >= k_min && k_min.abs_diff(k_max) <= MAX_COLORBAR_LOG_TICKS as u32 {
                for k in (k_min..=k_max).rev() {
                    let v = 10.0_f64.powi(k);
                    let t = (f64::from(k) - g_lo) / span;
                    if v.is_finite() && t > 0.03 && t < 0.97 && interior.iter().all(|&(_, it)| (it - t).abs() > 1e-6) {
                        interior.push((v, t));
                    }
                }
            }
            if interior.is_empty()
                && let Some(mid) = scale.inverse(0.5 * (g_lo + g_hi))
            {
                interior.push((mid, 0.5));
            }
            interior.sort_by(|a, b| b.1.total_cmp(&a.1));
            out.extend(interior);
            out.push((lo, 0.0));
            out
        }
        ColorScale::Symlog10 { linthresh } => {
            let lt = if linthresh.is_finite() && linthresh > 0.0 { linthresh } else { 1.0 };
            let eff = ColorScale::Symlog10 { linthresh: lt };
            let (Some(g_lo), Some(g_hi)) = (eff.transform(lo), eff.transform(hi)) else {
                return vec![(hi, 1.0), (lo * 0.5 + hi * 0.5, 0.5), (lo, 0.0)];
            };
            let span = g_hi - g_lo;
            if !span.is_finite() || span <= 0.0 {
                return vec![(hi, 1.0), (lo, 0.0)];
            }
            let mut interior = Vec::new();
            if let Some(c) = diverging_center.filter(|v| v.is_finite() && *v > lo && *v < hi)
                && let Some(g_c) = eff.transform(c)
            {
                let tc = (g_c - g_lo) / span;
                if tc > 0.03 && tc < 0.97 {
                    interior.push((c, tc));
                }
            }
            if lo < 0.0 && hi > 0.0 {
                let t0 = (-g_lo) / span;
                if t0 > 0.03 && t0 < 0.97 && interior.iter().all(|&(_, it)| (it - t0).abs() > 1e-6) {
                    interior.push((0.0, t0));
                }
            }
            let max_abs = lo.abs().max(hi.abs());
            let mut mag = lt;
            for _ in 0..64 {
                if !mag.is_finite() || mag > max_abs {
                    break;
                }
                for signed in [mag, -mag] {
                    if signed > lo
                        && signed < hi
                        && let Some(g_v) = eff.transform(signed)
                    {
                        let t = (g_v - g_lo) / span;
                        if t > 0.03 && t < 0.97 && interior.iter().all(|&(_, it)| (it - t).abs() > 1e-6) {
                            interior.push((signed, t));
                        }
                    }
                }
                mag *= 10.0;
            }
            if interior.is_empty()
                && let Some(mid) = eff.inverse(0.5 * (g_lo + g_hi))
            {
                interior.push((mid, 0.5));
            }
            interior.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut out = vec![(hi, 1.0)];
            out.extend(interior);
            out.push((lo, 0.0));
            out
        }
    }
}

fn thin_colorbar_ticks(candidates: Vec<(f64, f64)>, y_for_t: &impl Fn(f64) -> f64, tick_fs: f64, priority_val: Option<f64>) -> Vec<(f64, f64)> {
    if candidates.len() <= 3 {
        return candidates;
    }
    let min_gap = (tick_fs * 1.35).max(8.5);
    let Some(&top) = candidates.first() else {
        return candidates;
    };
    let Some(&bot) = candidates.last() else {
        return candidates;
    };
    let y_top = y_for_t(top.1);
    let y_bot = y_for_t(bot.1);

    let mut kept = vec![top];
    let interior = candidates.get(1..candidates.len().saturating_sub(1)).unwrap_or(&[]);
    // Preserve exact diverging center (or 0.0 on Symlog10) if present and non-overlapping with ends.
    let target_val = priority_val.unwrap_or(0.0);
    let priority_opt = interior
        .iter()
        .copied()
        .find(|&(v, t)| (v - target_val).abs() <= 1e-12 && (y_for_t(t) - y_top).abs() >= min_gap && (y_bot - y_for_t(t)).abs() >= min_gap);
    if let Some(p) = priority_opt {
        kept.push(p);
    }
    for &(v, t) in interior {
        let y = y_for_t(t);
        if (y - y_top).abs() < min_gap || (y_bot - y).abs() < min_gap {
            continue;
        }
        if kept.iter().all(|&(_, kt)| (y - y_for_t(kt)).abs() >= min_gap) {
            kept.push((v, t));
        }
    }
    kept.push(bot);
    kept.sort_by(|a, b| b.1.total_cmp(&a.1));
    kept
}

#[cfg(test)]
mod tests {
    use super::colorbar_tick_candidates;
    use curvebook_doc::ColorScale;
    use curvebook_math::AxisScale;

    #[test]
    fn symlog10_colorbar_ticks_match_axis_scale_normalized_positions() {
        for (lo, hi, linthresh) in [(-100.0, 100.0, 1.0), (-10.0, 1000.0, 0.5), (-5.0, 5.0, 0.01)] {
            let color_ticks = colorbar_tick_candidates(ColorScale::Symlog10 { linthresh }, lo, hi, None);
            assert!(color_ticks.len() >= 3, "expected interior ticks for [{lo}, {hi}] linthresh={linthresh}");
            let axis_scale = AxisScale::Symlog10 { linthresh };
            for (val, t_color) in color_ticks {
                let t_axis = axis_scale.normalize_in_domain(val, lo, hi).expect("axis normalize_in_domain");
                assert!(
                    (t_color - t_axis).abs() < 1e-14,
                    "tick {val} on [{lo}, {hi}] linthresh={linthresh}: colorbar t={t_color} != axis t={t_axis}"
                );
            }
        }
    }

    #[test]
    fn symlog_diverging_center_maps_reference_to_midpoint() {
        let ramp = curvebook_palette::ColorRamp::Named { id: curvebook_palette::ColormapId::DivergingBlueRed, reversed: false };
        let scale = curvebook_doc::ColorScale::Symlog10 { linthresh: 1.0 };
        let (lo, hi) = super::apply_diverging_center_domain(&ramp, scale, Some(10.0), 0.0, 20.0);
        let t_lo = scale.transform(lo).expect("t_lo");
        let t_hi = scale.transform(hi).expect("t_hi");
        let t_c = scale.transform(10.0).expect("t_c");
        let t_5 = scale.transform(5.0).expect("t_5");
        let frac_c = (t_c - t_lo) / (t_hi - t_lo);
        let frac_5 = (t_5 - t_lo) / (t_hi - t_lo);
        assert!((frac_c - 0.5).abs() < 1e-12, "center=10 must map to midpoint 0.5, got {frac_c}");
        assert!(frac_5 < 0.5, "value=5 below center=10 must map below 0.5, got {frac_5}");
    }
}
