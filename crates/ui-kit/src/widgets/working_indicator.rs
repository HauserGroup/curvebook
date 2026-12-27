//! Procedural Flexoki fanned-sigmoid working indicator (`Ribbon Trace`) and desktop busy card.
//!
//! Renders CurveBook's five-curve Flexoki brand silhouette (`Red → Orange → Yellow → Cyan → Blue`)
//! using arc-length-parameterized vector strokes so all five sigmoids glide at a uniform visual
//! speed, hold together briefly as the complete fanned mark, and lift off in cascade.
//!
//! Respects `docs/design-language.md` §9 (`V9.4`): continuous motion runs only while a task is
//! active, stops as soon as the task ends, and holds still as a static mark when OS reduce-motion
//! is enabled (`tokens.reduced_motion`).

use std::sync::OnceLock;

use curvebook_math::SafeClamp;
use egui::{Align, Align2, Area, Color32, Context, FontId, Id, Label, Layout, Margin, Order, Pos2, Rect, RichText, Sense, Stroke, Vec2, WidgetInfo};

use super::buttons::{ButtonSpec, ButtonWidth, secondary_button};
use crate::Tokens;
use crate::icons::IconPalette;
use crate::z_layer::ZLayer;

/// Number of uniform `x` samples per curve used to build the arc-length lookup table.
const ARC_SAMPLES: usize = 128;

/// Full animation cycle duration in seconds (draw-in + full-icon hold + cascade lift-off).
pub const RIBBON_CYCLE_SECS: f64 = 3.2;

/// Number of polylines sampled along each active curve segment.
const SEGMENT_MAX_STEPS: usize = 44;

/// Static geometry and cascade phase for one of the five fanned sigmoids.
#[derive(Debug, Clone, Copy)]
struct CurveDef {
    k: f64,
    amp: f64,
    phase: f64,
}

/// Five fanned sigmoids crossing smoothly at `(0.5, 0.5)`, ordered Blue -> Red to match
/// `IconPalette::brand_duotone`, with phases reversed so Red (steepest) leads the cascade.
const CURVES: [CurveDef; 5] = [
    CurveDef { k: 1.9, amp: 0.16, phase: 0.32 }, // Blue (outermost shallow)
    CurveDef { k: 2.8, amp: 0.25, phase: 0.24 }, // Cyan
    CurveDef { k: 4.0, amp: 0.34, phase: 0.16 }, // Yellow
    CurveDef { k: 5.6, amp: 0.42, phase: 0.08 }, // Orange
    CurveDef { k: 7.8, amp: 0.49, phase: 0.00 }, // Red (steepest, leads)
];

/// Precomputed arc-length lookup table for one sigmoid in unit `[0, 1] × [0, 1]` coordinates.
struct CurveArcLut {
    pts: [[f32; 2]; ARC_SAMPLES + 1],
    cum: [f32; ARC_SAMPLES + 1],
}

impl CurveArcLut {
    fn build(def: CurveDef) -> Self {
        let mut pts = [[0.0_f32; 2]; ARC_SAMPLES + 1];
        let mut cum = [0.0_f32; ARC_SAMPLES + 1];
        let denom = (def.k * 0.5).tanh();
        let safe_denom = if denom.abs() > 1e-9 { denom } else { 1.0 };

        let eval = |u: f64| -> [f32; 2] {
            let s = 2.0 * u - 1.0;
            let norm = (def.k * s * 0.5).tanh() / safe_denom;
            #[allow(clippy::cast_possible_truncation)]
            let x = u as f32;
            #[allow(clippy::cast_possible_truncation)]
            let y = (0.5 - def.amp * norm) as f32;
            [x, y]
        };

        let mut prev = eval(0.0);
        if let Some(first_pt) = pts.first_mut() {
            *first_pt = prev;
        }
        let mut acc = 0.0_f64;
        for (i, (pt_slot, cum_slot)) in pts.iter_mut().zip(cum.iter_mut()).enumerate().skip(1) {
            #[allow(clippy::cast_precision_loss)]
            let u = (i as f64) / (ARC_SAMPLES as f64);
            let cur = eval(u);
            let dx = f64::from(cur[0] - prev[0]);
            let dy = f64::from(cur[1] - prev[1]);
            acc += dx.hypot(dy);
            *pt_slot = cur;
            #[allow(clippy::cast_possible_truncation)]
            {
                *cum_slot = acc as f32;
            }
            prev = cur;
        }

        let total = if acc > 1e-9 { acc } else { 1.0 };
        for c in &mut cum {
            #[allow(clippy::cast_possible_truncation)]
            {
                *c = (f64::from(*c) / total) as f32;
            }
        }
        if let Some(last) = cum.last_mut() {
            *last = 1.0;
        }
        Self { pts, cum }
    }

    /// Evaluate the point at normalized arc-length fraction `frac ∈ [0, 1]` inside `rect`.
    fn sample_in_rect(&self, frac: f32, rect: Rect) -> Pos2 {
        let f = frac.clamp_or_lo(0.0, 1.0);
        let mut lo = 0_usize;
        let mut hi = ARC_SAMPLES;
        while lo + 1 < hi {
            let mid = lo + (hi - lo) / 2;
            let mid_val = self.cum.get(mid).copied().unwrap_or(1.0);
            if mid_val < f {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let c_lo = self.cum.get(lo).copied().unwrap_or(0.0);
        let c_hi = self.cum.get(hi).copied().unwrap_or(1.0);
        let span = c_hi - c_lo;
        let t = if span > 1e-6 { ((f - c_lo) / span).clamp_or_lo(0.0, 1.0) } else { 0.0 };
        let p_lo = self.pts.get(lo).copied().unwrap_or([0.0, 0.5]);
        let p_hi = self.pts.get(hi).copied().unwrap_or([1.0, 0.5]);
        let ux = p_lo[0] + (p_hi[0] - p_lo[0]) * t;
        let uy = p_lo[1] + (p_hi[1] - p_lo[1]) * t;

        let side = rect.width().min(rect.height());
        let pad = side * 0.12;
        let inner = (side - 2.0 * pad).max(1.0);
        let origin_x = rect.center().x - inner * 0.5;
        let origin_y = rect.center().y - inner * 0.5;
        Pos2::new(origin_x + ux * inner, origin_y + uy * inner)
    }
}

fn curve_arc_luts() -> &'static [CurveArcLut; 5] {
    static LUTS: OnceLock<[CurveArcLut; 5]> = OnceLock::new();
    LUTS.get_or_init(|| {
        [
            CurveArcLut::build(CURVES[0]),
            CurveArcLut::build(CURVES[1]),
            CurveArcLut::build(CURVES[2]),
            CurveArcLut::build(CURVES[3]),
            CurveArcLut::build(CURVES[4]),
        ]
    })
}

#[must_use]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let span = edge1 - edge0;
    if span <= 1e-9 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / span).clamp_or_lo(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Canonical five-color Flexoki brand palette (`Blue`, `Cyan`, `Yellow`, `Orange`, `Red`)
/// derived directly from [`IconPalette::brand_duotone`] so the working indicator stays in sync
/// with the toolbar brand mark across Light, Dark, and High Contrast themes.
#[must_use]
pub fn flexoki_brand_colors(tokens: &Tokens) -> [Color32; 5] {
    let pal = IconPalette::brand_duotone(tokens, tokens.text_primary, true);
    match pal.brand {
        Some(slots) => slots.map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)), // design-token-exempt: unpacks canonical Flexoki brand_duotone slots from IconPalette
        None => [tokens.icon_ink_blue, tokens.icon_ink_cyan, tokens.stale, tokens.icon_ink_orange, tokens.icon_ink_red],
    }
}

/// Normalized `(tail, head, alpha)` trace window for one curve at cycle fraction `cycle ∈ [0, 1)`.
#[must_use]
pub fn ribbon_curve_window(phase: f64, cycle: f64) -> (f32, f32, f32) {
    let draw_start = phase;
    let draw_end = draw_start + 0.24;
    let erase_start = 0.68 + phase * 0.45;
    let erase_end = erase_start + 0.15;
    let head = smoothstep(draw_start, draw_end, cycle);
    let tail = smoothstep(erase_start, erase_end, cycle);
    let alpha = 1.0 - smoothstep(erase_end - 0.05, erase_end + 0.01, cycle) * 0.65;
    #[allow(clippy::cast_possible_truncation)]
    (tail as f32, head as f32, alpha as f32)
}

fn paint_curve_segment(painter: &egui::Painter, lut: &CurveArcLut, rect: Rect, s_start: f32, s_end: f32, stroke: Stroke) {
    if s_end <= s_start + 0.002 || stroke.color.a() == 0 {
        return;
    }
    let span = (s_end - s_start).clamp_or_lo(0.0, 1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let steps = ((span * (SEGMENT_MAX_STEPS as f32)).round() as usize).clamp_or_lo(10, SEGMENT_MAX_STEPS);
    let mut points = Vec::with_capacity(steps + 1);
    for s in 0..=steps {
        #[allow(clippy::cast_precision_loss)]
        let frac = s_start + span * ((s as f32) / (steps as f32));
        points.push(lut.sample_in_rect(frac, rect));
    }
    painter.add(egui::Shape::line(points, stroke));
}

/// Paint CurveBook's procedural Flexoki `Ribbon Trace` working animation into `rect`.
///
/// When `tokens.reduced_motion` is `true` (`V9.4`), draws all five curves statically with no
/// continuous motion.
pub fn paint_flexoki_ribbon_trace(painter: &egui::Painter, rect: Rect, tokens: &Tokens, elapsed_secs: f64) {
    let side = rect.width().min(rect.height());
    if side <= 1.0 {
        return;
    }
    let colors = flexoki_brand_colors(tokens);
    let luts = curve_arc_luts();
    let stroke_w = (side * 0.056).max(1.35);
    let safe_elapsed = if elapsed_secs.is_finite() && elapsed_secs >= 0.0 { elapsed_secs } else { 0.0 };
    let cycle = (safe_elapsed / RIBBON_CYCLE_SECS).rem_euclid(1.0);

    for ((def, lut), color) in CURVES.iter().zip(luts.iter()).zip(colors.iter().copied()) {
        if tokens.reduced_motion {
            paint_curve_segment(painter, lut, rect, 0.0, 1.0, Stroke::new(stroke_w, color.gamma_multiply(0.72)));
            continue;
        }
        // Subtle ghost guide track so the fanned silhouette stays anchored between waves.
        paint_curve_segment(painter, lut, rect, 0.0, 1.0, Stroke::new(stroke_w * 0.65, color.gamma_multiply(0.11)));
        let (tail, head, alpha) = ribbon_curve_window(def.phase, cycle);
        if alpha > 0.01 {
            paint_curve_segment(painter, lut, rect, tail, head, Stroke::new(stroke_w, color.gamma_multiply(alpha.clamp_or_lo(0.0, 1.0))));
        }
    }
}

/// Configuration for the bottom-center desktop busy card (`I8.2`, `V9.4`).
#[derive(Debug, Clone, Copy)]
pub struct BusyCardSpec<'a> {
    /// Short plain-English activity label (for example `"Fitting curves…"` or `"Cancelling…"`).
    pub title: &'a str,
    /// Optional concise secondary detail line.
    pub detail: Option<&'a str>,
    /// Elapsed wall-clock seconds since the task started (drives animation + elapsed readout).
    pub elapsed_secs: f64,
    /// Whether this task supports cooperative cancellation.
    pub can_cancel: bool,
    /// Whether the user has already requested cancellation and we are waiting for rollback/stop.
    pub cancelling: bool,
    /// Localized label for the Cancel button (defaults to `"Cancel"` when empty).
    pub cancel_label: &'a str,
    /// Vertical lift in points above the bottom edge (e.g. to sit cleanly above an active toast).
    pub bottom_offset_pt: f32,
}

/// Interaction output from [`show_busy_card`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BusyCardResponse {
    /// `true` when the user clicked the **Cancel** button this frame.
    pub cancel_clicked: bool,
}

/// Render the non-blocking bottom-center desktop busy card with CurveBook's Flexoki `Ribbon Trace`
/// animation and an optional bordered **Cancel** button (`I8.2`, `V9.4`).
#[must_use]
pub fn show_busy_card(ctx: &Context, tokens: &Tokens, spec: BusyCardSpec<'_>) -> BusyCardResponse {
    let mut out = BusyCardResponse::default();
    let m = &tokens.metrics;
    let body_font = FontId::proportional(m.font_ui_body_pt);
    let small_font = FontId::proportional(m.font_ui_small_pt);
    let btn_h = 24.0_f32;
    let rect = ctx.content_rect();
    let max_card_w = (rect.width() - 48.0).clamp_or_lo(240.0, 460.0);
    let cancel_lbl = if spec.cancel_label.trim().is_empty() { curvebook_i18n::tr(tokens.locale, "btn.cancel") } else { spec.cancel_label };
    let status_text =
        if let Some(detail) = spec.detail.filter(|d| !d.trim().is_empty()) { format!("{} — {detail}", spec.title) } else { spec.title.to_owned() };

    Area::new(Id::unique("desktop.busy_card"))
        .order(Order::Tooltip)
        .fade_in(false)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -(14.0 + spec.bottom_offset_pt.max(0.0))))
        .show(ctx, |ui| {
            #[allow(clippy::cast_possible_truncation)]
            let card_margin = Margin::symmetric(m.space_lg as i8, m.space_md as i8);
            let frame_resp = super::show_float_frame(ui, tokens, card_margin, egui::CornerRadius::same(m.radius_lg), |row| {
                row.set_max_width(max_card_w);
                row.with_layout(Layout::left_to_right(Align::Center), |h| {
                    h.spacing_mut().item_spacing.x = m.space_md;
                    let (anim_rect, _) = h.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                    paint_flexoki_ribbon_trace(h.painter(), anim_rect, tokens, spec.elapsed_secs);

                    let text_max_w = (max_card_w - 140.0).max(120.0);
                    h.scope(|text_ui| {
                        text_ui.set_max_width(text_max_w);
                        text_ui.vertical(|col| {
                            col.spacing_mut().item_spacing.y = m.space_xxs;
                            col.add(Label::new(RichText::new(spec.title).font(body_font.clone()).color(tokens.text_primary)).wrap());
                            let subline = match (spec.detail.filter(|d| !d.trim().is_empty()), spec.elapsed_secs >= 1.0) {
                                (Some(detail), true) => Some(format!("{detail} · {:.1} s", spec.elapsed_secs)),
                                (Some(detail), false) => Some(detail.to_owned()),
                                (None, true) => Some(format!("{:.1} s", spec.elapsed_secs)),
                                (None, false) => None,
                            };
                            if let Some(sub) = subline {
                                col.add(Label::new(RichText::new(sub).font(small_font.clone()).color(tokens.text_muted)).wrap());
                            }
                        });
                    });

                    if spec.can_cancel {
                        h.add_space(m.space_xs);
                        let mut cancel_spec = ButtonSpec::new(cancel_lbl).with_widget_id("desktop.busy_card.cancel");
                        cancel_spec.width = ButtonWidth::FitText { min_w: 64.0, max_w: 140.0, pad_x: 20.0 };
                        cancel_spec.height = btn_h;
                        cancel_spec.font_size = m.font_ui_body_pt;
                        cancel_spec.enabled = !spec.cancelling;
                        cancel_spec.disabled_reason = spec.cancelling.then_some(spec.title);
                        cancel_spec.z_layer = ZLayer::Tooltip;
                        let (cancel_resp, hit) = secondary_button(h, tokens, None, cancel_spec);
                        if let Some(resp) = cancel_resp.as_ref() {
                            ctx.accesskit_node_builder(resp.id, |node| {
                                node.set_label(cancel_lbl);
                                if spec.cancelling {
                                    node.set_description(spec.title.to_owned());
                                }
                            });
                        }
                        out.cancel_clicked |= hit;
                    }
                });
            });

            let live_id = Id::unique("desktop.busy_card.live");
            let live_resp = ui.interact(Rect::from_min_size(frame_resp.response.rect.min, Vec2::splat(1.0)), live_id, Sense::hover());
            live_resp.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, status_text.clone()));
            ctx.accesskit_node_builder(live_resp.id, |node| {
                node.set_role(egui::accesskit::Role::Status);
                node.set_label(status_text.clone());
                node.set_live(egui::accesskit::Live::Polite);
            });
        });

    if !tokens.reduced_motion {
        ctx.request_repaint();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{CURVES, flexoki_brand_colors, paint_flexoki_ribbon_trace, ribbon_curve_window};
    use crate::Tokens;
    use crate::theme::UiThemeMode;

    #[test]
    fn ribbon_trace_holds_all_five_curves_together_during_hold_beat() {
        // At cycle = 0.62 (inside the 0.56..0.68 hold beat), every curve must be fully drawn.
        for def in CURVES {
            let (tail, head, alpha) = ribbon_curve_window(def.phase, 0.62);
            assert!(tail <= 1e-6, "expected tail=0 during hold beat, got {tail}");
            assert!((head - 1.0).abs() <= 1e-6, "expected head=1 during hold beat, got {head}");
            assert!((alpha - 1.0).abs() <= 1e-6, "expected full alpha during hold beat, got {alpha}");
        }
    }

    #[test]
    fn ribbon_trace_red_leads_blue_on_draw_in() {
        let red_phase = CURVES[4].phase;
        let blue_phase = CURVES[0].phase;
        assert!(red_phase < blue_phase, "Red must lead Blue");
        let (_, red_head, _) = ribbon_curve_window(red_phase, 0.18);
        let (_, blue_head, _) = ribbon_curve_window(blue_phase, 0.18);
        assert!(red_head > 0.5 && blue_head == 0.0, "Red should be mid-draw before Blue begins");
    }

    #[test]
    fn flexoki_brand_colors_switch_between_light_and_high_contrast() {
        let light = flexoki_brand_colors(&Tokens::for_mode(UiThemeMode::Light));
        let hc = flexoki_brand_colors(&Tokens::for_mode(UiThemeMode::HighContrast));
        assert_ne!(light, hc, "Light (400) and HighContrast (300) Flexoki brand ramps should differ");
    }

    #[test]
    fn reduced_motion_paints_static_curves_without_panicking() {
        let ctx = egui::Context::default();
        let tokens = Tokens::for_mode(UiThemeMode::Light).with_reduced_motion(true);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(28.0));
            paint_flexoki_ribbon_trace(ui.painter(), rect, &tokens, 0.5);
            paint_flexoki_ribbon_trace(ui.painter(), rect, &tokens, f64::NAN);
        });
        out.textures_delta.clear();
    }
}
