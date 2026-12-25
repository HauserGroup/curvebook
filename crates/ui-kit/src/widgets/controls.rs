//! Modern `R10.60` / `V7.4`–`V7.5` desktop controls and status badges (`switch_row`, `tick_slider`,
//! `settings_card`, `settings_row`, and `status_badge`).

use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use serde_json::{Value, json};

use super::{
    ControlTooltipSpec, TooltipMode, TooltipSpec, centered_singleline_text_y, elided_galley, paint_focus_ring_snapped, paint_hline_snapped,
    paint_rect_snapped, paint_vline_snapped, record_visible_viewport, show_card_frame, show_domain_tooltip, show_resolved_tooltip, snap_px,
    snap_rect_px, snap_stroke_px,
};
use crate::icons::{ICON_BADGE_PT, ICON_INLINE_PT, IconId, IconWeight, paint_icon_at};
use crate::z_layer::ZLayer;
use crate::{FrameInspectEntryInput, FrameInspectMeta, Tokens};

/// Configuration for [`switch_row`] (`docs/design-language.md` §7 `V7.4`, `V2.9`, `V6.1`).
///
/// Strictly for live-apply panel bodies (Trailing Studio Inspector) where changes take effect
/// immediately with no Cancel/OK rollback (`C2`). Dialogs and Preferences keep checkboxes.
pub struct SwitchRowSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub checked: bool,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub tooltip: Option<&'a str>,
    pub font_size: f32,
    pub row_height: f32,
    pub z_layer: ZLayer,
    pub value: Value,
    pub tooltip_mode: TooltipMode,
}

/// Render a live-apply Inspector switch row: sentence-case label on the leading side,
/// pill track (`radius = height / 2`, `V6.1`) on the trailing edge (`V7.4`, `V2.9`, `V6.7`).
pub fn switch_row(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: SwitchRowSpec<'_>) -> bool {
    let m = tokens.metrics;
    let track_w = 32.0_f32;
    let track_h = 18.0_f32;
    let avail_w = ui.available_width().max(track_w + m.min_hit_target_pt * 2.0);
    let row_h = spec.row_height.max(m.min_hit_target_pt);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top > vis_clip.bottom() || row_top + row_h < vis_clip.top() {
        ui.allocate_space(Vec2::new(avail_w, row_h));
        return false;
    }

    let fg = if spec.enabled { tokens.text_primary } else { tokens.text_disabled };
    let label_max_w = (avail_w - track_w - m.space_md).max(16.0);
    let (galley, ellipsized) = elided_galley(ui.painter(), spec.label, FontId::proportional(spec.font_size), fg, label_max_w, false);

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), if spec.enabled { Sense::click() } else { Sense::hover() });
    let resp = if spec.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };

    if ui.is_rect_visible(rect) {
        let ppp = ui.painter().pixels_per_point();
        let label_rect = Rect::from_min_max(rect.min, Pos2::new((rect.right() - track_w - m.space_md).max(rect.left()), rect.bottom()));
        let text_y = centered_singleline_text_y(ui.painter(), label_rect, &galley);
        ui.painter().with_clip_rect(label_rect.intersect(ui.clip_rect())).galley(Pos2::new(label_rect.left(), text_y), galley, fg);

        let track_rect =
            snap_rect_px(Rect::from_min_size(Pos2::new(rect.right() - track_w, rect.center().y - track_h * 0.5), Vec2::new(track_w, track_h)), ppp);
        #[allow(clippy::cast_possible_truncation)]
        let pill_r = CornerRadius::same((track_h * 0.5).round() as u8);
        let high_contrast = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
        let hovered = spec.enabled && resp.hovered();
        let pressed = spec.enabled && resp.is_pointer_button_down_on();
        let (track_fill, track_stroke, thumb_fill, thumb_stroke) = if !spec.enabled {
            let stroke = if high_contrast { Stroke::new(m.stroke_thin_pt, tokens.divider) } else { Stroke::NONE };
            (tokens.divider, stroke, tokens.surface_card, Stroke::NONE)
        } else if spec.checked {
            let fill = if pressed {
                tokens.accent_pressed
            } else if hovered {
                tokens.accent_hover
            } else {
                tokens.accent_strong
            };
            let stroke = if high_contrast { Stroke::new(m.stroke_thin_pt, tokens.accent) } else { Stroke::NONE };
            let rim = if high_contrast { Stroke::NONE } else { Stroke::new(0.5, tokens.border.gamma_multiply(0.35)) };
            (fill, stroke, tokens.on_accent, rim)
        } else if high_contrast {
            let border_col = if hovered || pressed { tokens.text_primary } else { tokens.button_border };
            let fill = if pressed {
                tokens.pressed_bg
            } else if hovered {
                tokens.hover_bg
            } else {
                tokens.surface_recessed
            };
            (fill, Stroke::new(m.stroke_thin_pt, border_col), tokens.text_primary, Stroke::NONE)
        } else {
            let fill = if pressed {
                tokens.input_border.lerp_to_gamma(tokens.text_primary, 0.22)
            } else if hovered {
                tokens.input_border
            } else {
                tokens.button_border
            };
            (fill, Stroke::NONE, tokens.on_accent, Stroke::new(0.5, tokens.border.gamma_multiply(0.45)))
        };
        paint_rect_snapped(ui.painter(), track_rect, pill_r, track_fill, track_stroke, StrokeKind::Inside);

        let thumb_r = 7.0_f32;
        let thumb_inset = track_rect.height() * 0.5;
        let thumb_cx = if spec.checked { track_rect.right() - thumb_inset } else { track_rect.left() + thumb_inset };
        let thumb_center = Pos2::new(thumb_cx, track_rect.center().y);
        ui.painter().circle(thumb_center, thumb_r, thumb_fill, thumb_stroke);

        if spec.enabled && resp.has_focus() {
            #[allow(clippy::cast_possible_truncation)]
            let focus_r = CornerRadius::same(((track_h + 6.0) * 0.5).round() as u8);
            paint_focus_ring_snapped(ui.painter(), track_rect.expand(3.0), focus_r, tokens);
        }
    }

    let ak_name = spec.label.to_owned();
    let enabled = spec.enabled;
    let checked = spec.checked;
    resp.widget_info(move || WidgetInfo::selected(Role::CheckBox, enabled, checked, ak_name.clone()));
    if !spec.enabled
        && let Some(reason) = spec.disabled_reason
    {
        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(reason.to_owned()));
    }

    let resp = show_resolved_tooltip(
        tokens,
        resp,
        ControlTooltipSpec {
            enabled: spec.enabled,
            disabled_reason: spec.disabled_reason,
            ellipsized,
            label: spec.label,
            custom_tip: spec.tooltip,
            mode: spec.tooltip_mode,
        },
    );

    record_visible_viewport(
        ui,
        meta,
        &resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: "checkbox",
            label: spec.label,
            command_id: None,
            value: Some(spec.value),
            enabled: spec.enabled,
            disabled_reason: spec.disabled_reason,
            z_layer: spec.z_layer,
            ellipsized,
            full_label: ellipsized.then_some(spec.label),
        },
    );
    spec.enabled && resp.clicked()
}

/// One labelled stop along a [`tick_slider`] (`docs/design-language.md` §7 `V7.4`).
pub struct TickSliderStop<'a> {
    pub value: f64,
    pub label: &'a str,
    pub widget_id: Option<&'a str>,
}

/// Configuration for [`tick_slider`] (`V7.4`, `V2.9`, WCAG 2.2 SC 2.5.7).
pub struct TickSliderSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub value_text: &'a str,
    pub ticks: &'a [TickSliderStop<'a>],
    pub width: Option<f32>,
    pub compact: bool,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub tooltip: Option<&'a str>,
    pub z_layer: ZLayer,
}

fn quantize_to_step(candidate: f64, lo: f64, hi: f64, step: f64) -> f64 {
    if !step.is_finite() || step <= 0.0 {
        return candidate.clamp_or_lo(lo, hi);
    }
    let steps = ((candidate - lo) / step).round();
    let mut q = (lo + steps * step).clamp_or_lo(lo, hi);
    let log10 = step.log10();
    if log10.is_finite() {
        #[allow(clippy::cast_possible_truncation)]
        let dec = (-log10).ceil().clamp_or_lo(0.0, 14.0) as i32;
        if dec > 0 {
            let pow = 10.0_f64.powi(dec);
            let snapped = (q * pow).round() / pow;
            if (snapped - q).abs() <= step * 1e-9 {
                q = snapped.clamp_or_lo(lo, hi);
            }
        }
    }
    if q == 0.0 { 0.0 } else { q }
}

/// Render a bounded continuous slider with labelled ticks, visible value, arrow-key stepping,
/// and click-to-tick (`V7.4`, `V2.9`, WCAG 2.2 SC 2.5.7). Returns `Some(new_value)` when changed.
pub fn tick_slider(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: &TickSliderSpec<'_>) -> Option<f64> {
    let m = tokens.metrics;
    let lo = spec.min.min(spec.max);
    let hi = spec.min.max(spec.max);
    let raw_span = hi - lo;
    let span = if raw_span.is_finite() && raw_span > 0.0 { raw_span } else { 1.0 };
    let clamped_val = spec.value.clamp_or_lo(lo, hi);
    let step = if spec.step.is_finite() && spec.step > 0.0 { spec.step } else { span / 20.0 };
    let update_eps = (span * 1e-9).min(step * 0.01).max(f64::MIN_POSITIVE);
    let total_w = spec.width.unwrap_or_else(|| ui.available_width()).max(96.0);
    let row_h = m.min_hit_target_pt;

    let val_font = FontId::proportional(m.font_ui_body_pt);
    let val_fg = if spec.enabled { tokens.text_strong } else { tokens.text_disabled };
    let val_galley = ui.painter().layout_no_wrap(spec.value_text.to_owned(), val_font, val_fg);
    let val_w = if spec.value_text.is_empty() { 0.0 } else { val_galley.size().x + m.space_md };
    let track_hit_w = (total_w - val_w).max(64.0);

    let mut next_val: Option<f64> = None;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let slider_id = ui.make_persistent_id(("egui_shell.tick_slider", spec.widget_id));
    let is_focused = ui.ctx().memory(|mem| mem.has_focus(slider_id));

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = m.space_xxs;

        let track_top = ui.cursor().top();
        let track_offscreen = !is_focused && (track_top >= vis_clip.bottom() || track_top + row_h <= vis_clip.top());
        let display_val = if track_offscreen {
            ui.allocate_space(Vec2::new(total_w, row_h));
            clamped_val
        } else {
            // Top row: interactive track + visible value readout.
            let (row_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());
            let track_hit_rect = Rect::from_min_size(row_rect.min, Vec2::new(track_hit_w, row_h));
            let mut resp = ui.interact(track_hit_rect, slider_id, if spec.enabled { Sense::click_and_drag() } else { Sense::hover() });

            let thumb_r = 6.0_f32;
            let rail_left = track_hit_rect.left() + thumb_r;
            let rail_right = (track_hit_rect.right() - thumb_r).max(rail_left + 1.0);
            let rail_w = rail_right - rail_left;
            let rail_y = track_hit_rect.center().y;
            let rail_h = 4.0_f32;

            // Pointer click / drag on track (snap to nearby tick within 6 pt on pure click).
            if spec.enabled
                && (resp.clicked() || resp.dragged())
                && let Some(pos) = resp.interact_pointer_pos()
            {
                if resp.clicked() && !resp.dragged() {
                    resp.request_focus();
                }
                let frac = f64::from(((pos.x - rail_left) / rail_w).clamp_or_lo(0.0, 1.0));
                let mut candidate = lo + frac * span;
                let mut snapped_to_tick = false;
                if resp.clicked() && !resp.dragged() {
                    for stop in spec.ticks {
                        let sx = rail_left + (((stop.value.clamp_or_lo(lo, hi) - lo) / span) as f32) * rail_w;
                        if (pos.x - sx).abs() <= 6.0 {
                            candidate = stop.value.clamp_or_lo(lo, hi);
                            snapped_to_tick = true;
                            break;
                        }
                    }
                }
                if !snapped_to_tick {
                    candidate = quantize_to_step(candidate, lo, hi, step);
                }
                if (candidate - clamped_val).abs() > update_eps {
                    next_val = Some(candidate);
                }
            }

            // Keyboard arrow / Home / End support (SC 2.5.7); lock arrows while focused (CB-1944).
            if spec.enabled && resp.has_focus() {
                ui.memory_mut(|mem| {
                    mem.set_focus_lock_filter(
                        slider_id,
                        egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: false },
                    );
                });
                let delta = if super::consume_key_if(ui, spec.enabled, egui::Modifiers::NONE, egui::Key::ArrowRight)
                    || super::consume_key_if(ui, spec.enabled, egui::Modifiers::NONE, egui::Key::ArrowUp)
                {
                    Some(quantize_to_step(clamped_val + step, lo, hi, step))
                } else if super::consume_key_if(ui, spec.enabled, egui::Modifiers::NONE, egui::Key::ArrowLeft)
                    || super::consume_key_if(ui, spec.enabled, egui::Modifiers::NONE, egui::Key::ArrowDown)
                {
                    Some(quantize_to_step(clamped_val - step, lo, hi, step))
                } else if super::consume_key_if(ui, spec.enabled, egui::Modifiers::NONE, egui::Key::Home) {
                    Some(lo)
                } else if super::consume_key_if(ui, spec.enabled, egui::Modifiers::NONE, egui::Key::End) {
                    Some(hi)
                } else {
                    None
                };
                if let Some(d) = delta {
                    let candidate = d.clamp_or_lo(lo, hi);
                    if (candidate - clamped_val).abs() > update_eps {
                        next_val = Some(candidate);
                    }
                }
            }

            let display_val = next_val.unwrap_or(clamped_val);
            let t = ((display_val - lo) / span).clamp_or_lo(0.0, 1.0) as f32;
            let thumb_x = rail_left + t * rail_w;

            if ui.is_rect_visible(row_rect) {
                let ppp = ui.painter().pixels_per_point();
                let rail_rect =
                    snap_rect_px(Rect::from_min_max(Pos2::new(rail_left, rail_y - rail_h * 0.5), Pos2::new(rail_right, rail_y + rail_h * 0.5)), ppp);
                let rail_r = CornerRadius::same(2);
                let border_col = if spec.enabled { tokens.input_border } else { tokens.divider };
                paint_rect_snapped(
                    ui.painter(),
                    rail_rect,
                    rail_r,
                    tokens.surface_recessed,
                    Stroke::new(m.stroke_thin_pt, border_col),
                    StrokeKind::Inside,
                );

                let active_fill_col = if !spec.enabled {
                    tokens.text_disabled
                } else if resp.hovered() || resp.dragged() {
                    tokens.accent_hover
                } else {
                    tokens.accent_strong
                };
                if thumb_x > rail_rect.left() + 1.0 {
                    let fill_rect = Rect::from_min_max(
                        Pos2::new(rail_rect.left() + 1.0, rail_rect.top() + 1.0),
                        Pos2::new(snap_px(thumb_x, ppp).min(rail_rect.right() - 1.0), rail_rect.bottom() - 1.0),
                    );
                    if fill_rect.width() > 0.0 && fill_rect.height() > 0.0 {
                        ui.painter().rect_filled(fill_rect, CornerRadius::same(1), active_fill_col);
                    }
                }

                // Pixel-snapped 1 pt tick marks beneath the track (`V6.7`).
                let tick_col = if spec.enabled { tokens.icon } else { tokens.text_disabled };
                let tick_stroke = Stroke::new(m.stroke_thin_pt, tick_col);
                let y0 = rail_rect.bottom() + 2.0;
                let y1 = y0 + 4.0;
                for stop in spec.ticks {
                    let st = ((stop.value.clamp_or_lo(lo, hi) - lo) / span).clamp_or_lo(0.0, 1.0) as f32;
                    let tx = rail_rect.left() + st * rail_rect.width();
                    paint_vline_snapped(ui.painter(), tx, y0, y1, tick_stroke);
                }

                // Thumb (`V2.9`: accent_strong fill + 1 pt accent ring + on_accent inner dot >= 3:1 on all themes).
                let thumb_center = Pos2::new(snap_px(thumb_x, ppp), rail_rect.center().y);
                let thumb_ring = Stroke::new(snap_stroke_px(m.stroke_thin_pt, ppp), if spec.enabled { tokens.accent } else { tokens.divider });
                ui.painter().circle(thumb_center, thumb_r, active_fill_col, thumb_ring);
                ui.painter().circle_filled(thumb_center, 2.0, if spec.enabled { tokens.on_accent } else { tokens.panel_bg });

                if spec.enabled && resp.has_focus() {
                    ui.painter().circle_stroke(thumb_center, thumb_r + 2.5, Stroke::new(snap_stroke_px(m.stroke_focus_pt, ppp), tokens.focus_ring));
                }

                // Visible value readout beside the slider.
                if !spec.value_text.is_empty() {
                    let val_x = row_rect.right() - val_galley.size().x;
                    let val_y = centered_singleline_text_y(ui.painter(), row_rect, &val_galley);
                    ui.painter().galley(Pos2::new(val_x, val_y), val_galley, val_fg);
                }
            }

            let acc_lbl = spec.label.to_owned();
            let en = spec.enabled;
            resp.widget_info(move || WidgetInfo::slider(en, display_val, acc_lbl.clone()));
            resp = show_resolved_tooltip(
                tokens,
                resp,
                ControlTooltipSpec {
                    enabled: spec.enabled,
                    disabled_reason: spec.disabled_reason,
                    ellipsized: false,
                    label: spec.label,
                    custom_tip: spec.tooltip,
                    mode: TooltipMode::Standard,
                },
            );
            record_visible_viewport(
                ui,
                meta,
                &resp,
                FrameInspectEntryInput {
                    widget_id: spec.widget_id,
                    role: "slider",
                    label: spec.label,
                    command_id: None,
                    value: Some(json!(display_val)),
                    enabled: spec.enabled,
                    disabled_reason: spec.disabled_reason,
                    z_layer: spec.z_layer,
                    ellipsized: false,
                    full_label: None,
                },
            );
            display_val
        };

        // Labelled click-to-tick row (non-compact mode) for single-pointer jumps (SC 2.5.7).
        if !spec.compact
            && !spec.ticks.is_empty()
            && let Some(jumped) =
                render_tick_slider_stops(ui, tokens, meta, spec, TickSliderStopsLayout { vis_clip, track_hit_w, lo, hi, step, display_val })
        {
            next_val = Some(jumped);
        }
    });

    next_val
}

struct TickSliderStopsLayout {
    vis_clip: Rect,
    track_hit_w: f32,
    lo: f64,
    hi: f64,
    step: f64,
    display_val: f64,
}

fn render_tick_slider_stops(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &TickSliderSpec<'_>,
    layout: TickSliderStopsLayout,
) -> Option<f64> {
    let TickSliderStopsLayout { vis_clip, track_hit_w, lo, hi, step, display_val } = layout;
    let m = tokens.metrics;
    let tick_h = m.min_hit_target_pt;
    let ticks_top = ui.cursor().top();
    if ticks_top >= vis_clip.bottom() || ticks_top + tick_h <= vis_clip.top() {
        ui.allocate_space(Vec2::new(track_hit_w, tick_h));
        return None;
    }
    let mut jumped = None;
    let (ticks_rect, _) = ui.allocate_exact_size(Vec2::new(track_hit_w, tick_h), Sense::hover());
    let raw_span = hi - lo;
    let span = if raw_span.is_finite() && raw_span > 0.0 { raw_span } else { 1.0 };
    let stop_tol = (step * 0.25).min(span * 1e-2).max(span * 1e-9);
    let thumb_r = 6.0_f32;
    let rail_left = ticks_rect.left() + thumb_r;
    let rail_right = (ticks_rect.right() - thumb_r).max(rail_left + 1.0);
    let rail_w = rail_right - rail_left;

    // Compute proportional tick x-coordinates matching the tick marks painted beneath the rail.
    let stop_xs: Vec<(f64, f32, f32)> = spec
        .ticks
        .iter()
        .map(|stop| {
            let stop_val = stop.value.clamp_or_lo(lo, hi);
            let frac = ((stop_val - lo) / span).clamp_or_lo(0.0, 1.0) as f32;
            (stop_val, frac, rail_left + frac * rail_w)
        })
        .collect();

    let mut prev_right = ticks_rect.left();
    for (idx, stop) in spec.ticks.iter().enumerate() {
        let Some(&(stop_val, frac, tx)) = stop_xs.get(idx) else {
            continue;
        };
        let is_active = (display_val - stop_val).abs() <= stop_tol;
        let right_bound = stop_xs.get(idx + 1).map_or(ticks_rect.right(), |next| (tx + next.2) * 0.5);
        let left_bound = if idx == 0 { ticks_rect.left() } else { prev_right.max(ticks_rect.left()) };
        let avail_slot = (right_bound - left_bound).max(m.min_hit_target_pt.min(track_hit_w));

        let tick_fg = if !spec.enabled {
            tokens.text_disabled
        } else if is_active {
            tokens.text_strong
        } else {
            tokens.text_muted
        };
        let (galley, ellipsized) =
            elided_galley(ui.painter(), stop.label, FontId::proportional(m.font_ui_small_pt), tick_fg, avail_slot.max(8.0), false);
        let target_w = (galley.size().x + 4.0).max(m.min_hit_target_pt).min(avail_slot);

        let (cell_left, cell_right) = if frac <= 0.02 {
            (left_bound, (left_bound + target_w).min(right_bound))
        } else if frac >= 0.98 {
            ((right_bound - target_w).max(left_bound), right_bound)
        } else {
            let half = (target_w * 0.5).min(tx - left_bound).min(right_bound - tx);
            if half * 2.0 >= m.min_hit_target_pt.min(avail_slot) {
                (tx - half, tx + half)
            } else {
                let l = (tx - target_w * 0.5).clamp_or_lo(left_bound, (right_bound - target_w).max(left_bound));
                (l, (l + target_w).min(right_bound))
            }
        };
        prev_right = cell_right;
        let cell_rect = Rect::from_min_max(Pos2::new(cell_left, ticks_rect.top()), Pos2::new(cell_right, ticks_rect.bottom()));
        let tick_id = ui.make_persistent_id(("egui_shell.tick_slider.stop", spec.widget_id, idx));
        let tick_resp = ui.interact(cell_rect, tick_id, if spec.enabled { Sense::click() } else { Sense::hover() });
        if ui.is_rect_visible(cell_rect) {
            if spec.enabled && tick_resp.is_pointer_button_down_on() && !is_active {
                paint_rect_snapped(
                    ui.painter(),
                    cell_rect.shrink(1.0),
                    CornerRadius::same(m.radius_sm),
                    tokens.pressed_bg,
                    Stroke::NONE,
                    StrokeKind::Inside,
                );
            } else if spec.enabled && tick_resp.hovered() && !is_active {
                paint_rect_snapped(
                    ui.painter(),
                    cell_rect.shrink(1.0),
                    CornerRadius::same(m.radius_sm),
                    tokens.hover_bg,
                    Stroke::NONE,
                    StrokeKind::Inside,
                );
            }
            if spec.enabled && tick_resp.has_focus() {
                paint_focus_ring_snapped(ui.painter(), cell_rect.shrink(1.0), CornerRadius::same(m.radius_sm), tokens);
            }
            let text_x = cell_rect.center().x - galley.size().x * 0.5;
            let text_y = centered_singleline_text_y(ui.painter(), cell_rect, &galley);
            ui.painter().with_clip_rect(cell_rect).galley(Pos2::new(text_x, text_y), galley, tick_fg);
        }
        let stop_lbl = stop.label.to_owned();
        let en = spec.enabled;
        tick_resp.widget_info(move || WidgetInfo::selected(Role::Button, en, is_active, stop_lbl.clone()));
        if let Some(wid) = stop.widget_id {
            record_visible_viewport(
                ui,
                meta,
                &tick_resp,
                FrameInspectEntryInput {
                    widget_id: wid,
                    role: "button",
                    label: stop.label,
                    command_id: None,
                    value: Some(json!({ "selected": is_active })),
                    enabled: spec.enabled,
                    disabled_reason: spec.disabled_reason,
                    z_layer: spec.z_layer,
                    ellipsized,
                    full_label: ellipsized.then_some(stop.label),
                },
            );
        }
        if spec.enabled && !is_active && tick_resp.clicked() {
            jumped = Some(stop_val);
        }
    }
    jumped
}

/// Grouped settings card on `radius_lg` (`8 pt`, `C3`) with `surface_card`, `card_edge`,
/// two-layer `elevation_card`, and optional `Section` heading (`V3.3`, `V7.5`, `V4.10`).
pub fn settings_card(ui: &mut Ui, tokens: &Tokens, title: Option<&str>, add_contents: impl FnOnce(&mut Ui)) {
    let m = tokens.metrics;
    if let Some(heading) = title
        && !heading.trim().is_empty()
    {
        let font = crate::font_roles::section_heading_font_id(ui.ctx(), tokens);
        ui.label(egui::RichText::new(heading).font(font).color(tokens.text_strong));
        ui.add_space(m.space_xs);
    }
    #[allow(clippy::cast_possible_truncation)]
    let margin = egui::Margin::symmetric(m.space_lg as i8, m.space_md as i8);
    show_card_frame(ui, tokens, margin, CornerRadius::same(m.radius_lg), tokens.elevation_card, |ui| {
        ui.set_width(ui.available_width());
        add_contents(ui);
    });
}

/// Quiet `1 pt` pixel-snapped divider between rows inside a [`settings_card`] (`V7.5`, `V6.2`, `V6.7`).
pub fn settings_row_divider(ui: &mut Ui, tokens: &Tokens) {
    let m = tokens.metrics;
    ui.add_space(m.space_xs);
    let w = ui.available_width().max(m.min_hit_target_pt);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, m.stroke_thin_pt), Sense::hover());
    paint_hline_snapped(ui.painter(), rect.left(), rect.right(), rect.center().y, Stroke::new(m.stroke_thin_pt, tokens.divider));
    ui.add_space(m.space_xs);
}

/// Configuration for [`settings_row`] (`V7.5`, `C3`, `C4`).
pub struct SettingsRowSpec<'a> {
    pub title: &'a str,
    pub description: Option<&'a str>,
    pub tooltip: Option<&'a str>,
    pub enabled: bool,
    pub compact: bool,
}

/// Render a full (Preferences/dialog) or compact (Inspector) settings row (`V7.5`, `C4`).
pub fn settings_row<R>(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: SettingsRowSpec<'_>,
    add_control: impl FnOnce(&mut Ui, &mut FrameInspectMeta) -> R,
) -> R {
    let m = tokens.metrics;
    let title_col = if spec.enabled { tokens.text_primary } else { tokens.text_disabled };
    if spec.compact {
        return ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = m.space_md;
                let resp = ui.label(egui::RichText::new(spec.title).size(m.font_ui_body_pt).color(title_col));
                if let Some(tip) = spec.tooltip {
                    let _ = show_domain_tooltip(&resp, tokens, spec.title, false, TooltipSpec::new(spec.title).with_summary(tip));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| add_control(ui, meta)).inner
            })
            .inner;
    }

    let avail_w = ui.available_width().max(120.0);
    if avail_w < 380.0 {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = m.space_xs;
            let title_resp = ui.label(egui::RichText::new(spec.title).size(m.font_ui_body_pt).color(title_col));
            if let Some(tip) = spec.tooltip {
                let _ = show_domain_tooltip(&title_resp, tokens, spec.title, false, TooltipSpec::new(spec.title).with_summary(tip));
            }
            if let Some(desc) = spec.description
                && !desc.trim().is_empty()
            {
                super::wrapped_prose(
                    ui,
                    egui::RichText::new(desc).size(m.font_ui_small_pt).line_height(Some(m.line_height_ui_small_pt)).color(tokens.text_muted),
                );
            }
            add_control(ui, meta)
        })
        .inner
    } else {
        let lead_w = (avail_w * 0.46).clamp_or_lo(140.0, 260.0).min(super::PROSE_MAX_WIDTH_PT);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = m.space_lg;
            ui.allocate_ui_with_layout(Vec2::new(lead_w, m.min_hit_target_pt), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = m.space_xxs;
                let title_resp = ui.add(egui::Label::new(egui::RichText::new(spec.title).size(m.font_ui_body_pt).color(title_col)).wrap());
                if let Some(tip) = spec.tooltip {
                    let _ = show_domain_tooltip(&title_resp, tokens, spec.title, false, TooltipSpec::new(spec.title).with_summary(tip));
                }
                if let Some(desc) = spec.description
                    && !desc.trim().is_empty()
                {
                    super::wrapped_prose(
                        ui,
                        egui::RichText::new(desc).size(m.font_ui_small_pt).line_height(Some(m.line_height_ui_small_pt)).color(tokens.text_muted),
                    );
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| add_control(ui, meta)).inner
        })
        .inner
    }
}

/// Semantic tone for [`status_badge`] (`V1.1`, `V2.5`, `V2.8`, `V7.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBadgeTone {
    /// Neutral metadata or role badge (`text_muted` on `surface_recessed`).
    Neutral,
    /// Error or broken-link badge (`error` on `error_bg`).
    Error,
    /// Warning or assumption notice badge (`warning` on `warning_bg`).
    Warning,
    /// Out-of-date/stale downstream badge (`stale` on `stale_bg`).
    Stale,
    /// Live provenance / formula / pass badge (`link_green` on `provenance_bg`).
    Provenance,
    /// Categorical variable role badge (`role_cat` on `role_cat_bg`).
    RoleCat,
}

impl StatusBadgeTone {
    /// Resolve `(foreground, background)` colour pair from `tokens` (`>= 4.5:1` WCAG AA).
    #[must_use]
    pub const fn colors(self, tokens: &Tokens) -> (Color32, Color32) {
        match self {
            Self::Neutral => (tokens.text_muted, tokens.surface_recessed),
            Self::Error => (tokens.error, tokens.error_bg),
            Self::Warning => (tokens.warning, tokens.warning_bg),
            Self::Stale => (tokens.stale, tokens.stale_bg),
            Self::Provenance => (tokens.link_green, tokens.provenance_bg),
            Self::RoleCat => (tokens.role_cat, tokens.role_cat_bg),
        }
    }
}

/// Non-colour secondary visual cue paired with [`status_badge`] (`V2.5`, `V2.6`, `V8.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusBadgeCue {
    /// Label text alone (when the label itself carries the semantic state).
    #[default]
    None,
    /// Filled provenance/status dot in the tone's foreground colour.
    Dot,
    /// Leading `12 pt` vector icon from [`IconId`] (`V8.1`, `V8.2`).
    Icon(IconId),
}

/// Specification for [`status_badge`] (`V7.1`).
#[derive(Debug, Clone, Copy)]
pub struct StatusBadgeSpec<'a> {
    pub label: &'a str,
    pub tone: StatusBadgeTone,
    pub cue: StatusBadgeCue,
    pub font_size: Option<f32>,
    pub tooltip: Option<&'a str>,
    pub dashed_border: bool,
    pub disabled: bool,
}

impl<'a> StatusBadgeSpec<'a> {
    /// Construct a badge specification with the given `label` and semantic `tone`.
    #[must_use]
    pub const fn new(label: &'a str, tone: StatusBadgeTone) -> Self {
        Self { label, tone, cue: StatusBadgeCue::None, font_size: None, tooltip: None, dashed_border: false, disabled: false }
    }

    /// Attach a non-colour visual cue (`V2.5`).
    #[must_use]
    pub const fn with_cue(mut self, cue: StatusBadgeCue) -> Self {
        self.cue = cue;
        self
    }

    /// Draw a dashed outline around the badge.
    #[must_use]
    pub const fn with_dashed_border(mut self, dashed_border: bool) -> Self {
        self.dashed_border = dashed_border;
        self
    }

    /// Dim the badge proportionally when rendered inside a disabled row (`R36.6`).
    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

fn paint_dashed_badge_outline(painter: &egui::Painter, rect: Rect, stroke: Stroke) {
    let dash = 4.0_f32;
    let gap = 3.0_f32;
    let step = dash + gap;
    let draw_edge = |a: egui::Pos2, b: egui::Pos2| {
        let delta = b - a;
        let len = delta.length();
        if len <= f32::EPSILON {
            return;
        }
        let dir = delta / len;
        let mut t = 0.0_f32;
        while t < len {
            let end = (t + dash).min(len);
            painter.line_segment([a + dir * t, a + dir * end], stroke);
            t += step;
        }
    };
    draw_edge(rect.left_top(), rect.right_top());
    draw_edge(rect.right_top(), rect.right_bottom());
    draw_edge(rect.right_bottom(), rect.left_bottom());
    draw_edge(rect.left_bottom(), rect.left_top());
}

/// Paint a canonical status or provenance pill badge into an explicit `rect` (`V1.1`, `V2.5`, `V2.8`, `V7.1`).
///
/// Shared by [`status_badge`] and fixed-geometry custom painters (command-palette category chips,
/// data-grid role chips, and clipped header status pills) so every badge uses the same OKLCH tint
/// fills, `HighContrast` 1 pt semantic outline, dashed border, and non-colour cues.
pub fn paint_status_badge_in_rect(painter: &egui::Painter, rect: Rect, tokens: &Tokens, spec: StatusBadgeSpec<'_>) {
    let high_contrast = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    let (fg, bg) = if spec.disabled {
        let dim_bg = if high_contrast { tokens.surface_bg } else { Color32::TRANSPARENT };
        (tokens.text_disabled, dim_bg)
    } else if matches!(spec.tone, StatusBadgeTone::Neutral) && tokens.dark && !high_contrast {
        (tokens.text_muted, tokens.header_bg)
    } else {
        spec.tone.colors(tokens)
    };
    let font_pt = spec.font_size.unwrap_or(tokens.metrics.font_ui_small_pt);
    let font_id = FontId::proportional(font_pt);
    let pad_x = tokens.metrics.space_sm;
    let cue_gap = tokens.metrics.space_xs;
    let badge_icon = match spec.cue {
        StatusBadgeCue::Icon(id) => Some(id),
        StatusBadgeCue::None | StatusBadgeCue::Dot => None,
    };
    let cue_w = match spec.cue {
        StatusBadgeCue::None => 0.0,
        StatusBadgeCue::Dot => tokens.metrics.space_sm + cue_gap,
        StatusBadgeCue::Icon(_) => ICON_BADGE_PT + cue_gap,
    };
    let text_max_w = (rect.width() - pad_x * 2.0 - cue_w).max(tokens.metrics.space_md);
    let (text_galley, _) = elided_galley(painter, spec.label, font_id, fg, text_max_w, true);

    let radius = CornerRadius::same(tokens.metrics.radius_sm);
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, radius, bg);
    }

    let use_dashed = spec.dashed_border;
    if use_dashed {
        paint_dashed_badge_outline(painter, rect.shrink(0.5), Stroke::new(tokens.metrics.stroke_thin_pt, fg));
    } else if high_contrast {
        painter.rect_stroke(rect, radius, Stroke::new(tokens.metrics.stroke_thin_pt, fg), StrokeKind::Inside);
    } else if spec.disabled {
        painter.rect_stroke(rect, radius, Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider.gamma_multiply(0.55)), StrokeKind::Inside);
    } else if matches!(spec.tone, StatusBadgeTone::Neutral) {
        painter.rect_stroke(rect, radius, Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border.gamma_multiply(0.75)), StrokeKind::Inside);
    }

    let content_w = cue_w + text_galley.size().x;
    let mut cursor_x = (rect.center().x - content_w * 0.5).max(rect.left() + pad_x);
    let clipped = painter.with_clip_rect(rect.shrink2(egui::vec2(tokens.metrics.space_xxs, 0.0)).intersect(painter.clip_rect()));
    if let Some(icon_id) = badge_icon {
        let icon_center = egui::pos2(cursor_x + ICON_BADGE_PT * 0.5, rect.center().y);
        paint_icon_at(&clipped, icon_center, ICON_BADGE_PT, icon_id, IconWeight::Regular, fg);
        cursor_x += cue_w;
    } else if matches!(spec.cue, StatusBadgeCue::Dot) {
        clipped.circle_filled(egui::pos2(cursor_x + 3.0, rect.center().y), 3.0, fg);
        cursor_x += cue_w;
    }
    let text_pos = egui::pos2(cursor_x, centered_singleline_text_y(painter, rect, &text_galley));
    clipped.galley(text_pos, text_galley, fg);
}

/// Render a canonical status or provenance pill badge (`V1.1`, `V2.5`, `V2.8`, `V7.1`).
///
/// Uses low-chroma OKLCH tint fills (`error_bg`, `warning_bg`, `stale_bg`, `provenance_bg`,
/// `role_cat_bg`, `surface_recessed`) in `Light` and `Dark`, and an explicit `1 pt` semantic
/// outline on `surface_bg` in `HighContrast` (`V2.10`).
pub fn status_badge(ui: &mut Ui, tokens: &Tokens, spec: StatusBadgeSpec<'_>) -> Response {
    let (fg, _) = spec.tone.colors(tokens);
    let font_pt = spec.font_size.unwrap_or(tokens.metrics.font_ui_small_pt);
    let font_id = FontId::proportional(font_pt);
    let text_galley = ui.painter().layout_no_wrap(spec.label.to_owned(), font_id, fg);

    let pad_x = tokens.metrics.space_sm;
    let pad_y = tokens.metrics.space_xxs;
    let cue_gap = tokens.metrics.space_xs;
    let cue_w = match spec.cue {
        StatusBadgeCue::None => 0.0,
        StatusBadgeCue::Dot => tokens.metrics.space_sm + cue_gap,
        StatusBadgeCue::Icon(_) => ICON_BADGE_PT + cue_gap,
    };

    let width = (pad_x * 2.0 + cue_w + text_galley.size().x).ceil();
    let height = (text_galley.size().y + pad_y * 2.0).max(18.0).ceil();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());

    if ui.is_rect_visible(rect) {
        paint_status_badge_in_rect(ui.painter(), rect, tokens, spec);
    }

    let acc_label = spec.label.to_owned();
    resp.widget_info(move || WidgetInfo::labeled(Role::Label, true, acc_label.clone()));
    if let Some(tip) = spec.tooltip { super::show_tooltip(&resp, tokens, super::TooltipSpec::new(tip)) } else { resp }
}

/// Paint a styled keyboard shortcut pill right-aligned against `right_edge_x` inside `row_rect`
/// (`type.small` `11.5 pt`, `radius_sm`, `header_bg`/`panel_bg` fill, `1 pt` `border` inside stroke)
/// and return the painted pill [`Rect`].
pub fn paint_shortcut_pill_right_aligned(
    painter: &egui::Painter,
    row_rect: Rect,
    right_edge_x: f32,
    min_left_x: f32,
    text: &str,
    tokens: &Tokens,
    enabled: bool,
) -> Rect {
    let m = tokens.metrics;
    let fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let fill = if enabled { if tokens.dark { tokens.header_bg } else { tokens.panel_bg } } else { Color32::TRANSPARENT };
    let border = if enabled { tokens.border } else { tokens.divider.gamma_multiply(0.55) };
    let pad_x = m.space_md + m.space_xxs;
    let max_text_w = (right_edge_x - min_left_x - pad_x).max(m.min_hit_target_pt);
    let (galley, _) = elided_galley(painter, text, FontId::proportional(m.font_ui_small_pt), fg, max_text_w, false);
    let pill_w = (galley.size().x + pad_x).ceil();
    let pill_h = m.line_height_ui_title_pt;
    let left_x = (right_edge_x - pill_w).max(min_left_x);
    let pill_rect = Rect::from_min_size(Pos2::new(left_x, (row_rect.center().y - pill_h * 0.5).round()), Vec2::new(pill_w, pill_h));
    let stroke = Stroke::new(m.stroke_thin_pt, border);
    paint_rect_snapped(painter, pill_rect, CornerRadius::same(m.radius_sm), fill, stroke, StrokeKind::Inside);
    let text_pos = Pos2::new(pill_rect.center().x - galley.size().x * 0.5, centered_singleline_text_y(painter, pill_rect, &galley));
    painter.galley(text_pos, galley, fg);
    pill_rect
}

/// AccessKit metadata helper for icon buttons.
#[must_use]
pub fn icon_button_info(enabled: bool, selected: bool, name: &str) -> WidgetInfo {
    WidgetInfo { selected: selected.then_some(true), ..WidgetInfo::labeled(Role::Button, enabled, name) }
}

/// Square ghost SVG icon button (`docs/design-language.md` §7, V8.2, V8.7); `selected` draws `active_bg` and fill weight.
pub fn icon_button(ui: &mut Ui, icon: IconId, tip: &str, selected: bool, size: f32) -> Response {
    let (_, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let text = curvebook_i18n::tr_or(Tokens::get(ui.ctx()).locale, tip).into_owned();
    paint_icon_button_named(ui, resp, icon, &text, &text, selected)
}

/// Draw a ghost SVG icon button onto an existing `resp` with explicit `enabled` state, screen-reader `name`, and hover `tip` (`V8.1`, `V8.2`, `V8.7`).
pub fn paint_icon_button_state(ui: &mut Ui, resp: Response, icon: IconId, name: &str, tip: &str, selected: bool, enabled: bool) -> Response {
    let t = Tokens::get(ui.ctx());
    let rect = resp.rect;
    let size = rect.width();
    super::paint_interactive_chrome_with_focus(
        ui,
        rect,
        &t,
        super::InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: enabled && resp.hovered(),
            selected,
            pressed: enabled && resp.is_pointer_button_down_on(),
            enabled,
        },
        enabled && resp.has_focus(),
    );
    let icon_side = ICON_INLINE_PT.min((size - t.metrics.space_xs).max(ICON_BADGE_PT));
    let weight = if selected { IconWeight::Fill } else { IconWeight::Regular };
    let fg = if !enabled {
        t.text_disabled
    } else if selected {
        t.selected_accent_text()
    } else {
        t.icon
    };
    paint_icon_at(ui.painter(), rect.center(), icon_side, icon, weight, fg);
    let accessible_name = name.to_owned();
    resp.widget_info(move || icon_button_info(enabled, selected, &accessible_name));
    if tip.is_empty() { resp } else { super::show_tooltip(&resp, &t, super::TooltipSpec::new(tip)) }
}

/// Draw a ghost SVG icon button onto an existing `resp` with explicit screen-reader `name` and hover `tip` (`V8.1`, `V8.2`, `V8.7`).
pub fn paint_icon_button_named(ui: &mut Ui, resp: Response, icon: IconId, name: &str, tip: &str, selected: bool) -> Response {
    let enabled = ui.is_enabled();
    paint_icon_button_state(ui, resp, icon, name, tip, selected, enabled)
}

/// Draw a ghost sidebar rail collapse/expand toggle button (`<<` / `>>`) (`V3.6`, `V6.3`, `V7.3`).
pub fn paint_rail_toggle_button(ui: &mut Ui, resp: Response, icon: IconId, name: &str, tip: &str, enabled: bool) -> Response {
    let t = Tokens::get(ui.ctx());
    let rect = resp.rect;
    let is_hc = matches!(t.mode, crate::theme::UiThemeMode::HighContrast);
    super::paint_interactive_chrome_with_focus(
        ui,
        rect,
        &t,
        super::InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: if is_hc { t.button_bg } else { Color32::TRANSPARENT },
            base_border: is_hc.then_some(t.button_border),
            hovered: enabled && resp.hovered(),
            selected: false,
            pressed: enabled && resp.is_pointer_button_down_on(),
            enabled,
        },
        enabled && resp.has_focus(),
    );
    let icon_side = ICON_INLINE_PT.min((rect.width() - t.metrics.space_xs).max(ICON_BADGE_PT));
    let fg = if enabled { t.text_primary } else { t.text_disabled };
    paint_icon_at(ui.painter(), rect.center(), icon_side, icon, IconWeight::Regular, fg);
    let accessible_name = name.to_owned();
    resp.widget_info(move || icon_button_info(enabled, false, &accessible_name));
    if tip.is_empty() { resp } else { super::show_tooltip(&resp, &t, super::TooltipSpec::new(tip)) }
}

/// Vector page-orientation picker button (`portrait` / `landscape`, §7 swatch/card picker); returns `true` when clicked.
pub fn orientation_button(ui: &mut Ui, landscape: bool, selected: bool, tip: &str) -> bool {
    let t = Tokens::get(ui.ctx());
    let label = curvebook_i18n::tr_or(t.locale, tip).into_owned();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let enabled = ui.is_enabled();
    super::paint_interactive_chrome_with_focus(
        ui,
        rect,
        &t,
        super::InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
        enabled && resp.has_focus(),
    );
    let size = if landscape { egui::vec2(16.0, 12.0) } else { egui::vec2(12.0, 16.0) };
    let page = Rect::from_center_size(rect.center(), size);
    let color = if !enabled {
        t.text_disabled
    } else if selected {
        t.accent
    } else {
        t.icon
    };
    let fold = 4.0;
    let outline = vec![
        page.left_top(),
        page.right_top() - egui::vec2(fold, 0.0),
        page.right_top() + egui::vec2(0.0, fold),
        page.right_bottom(),
        page.left_bottom(),
    ];
    let fill = if selected { if enabled { t.accent } else { t.text_disabled } } else { Color32::TRANSPARENT };
    ui.painter().add(egui::Shape::convex_polygon(outline, fill, Stroke::new(1.2, color)));
    let corner = [page.right_top() - egui::vec2(fold, 0.0), page.right_top() + egui::vec2(-fold, fold), page.right_top() + egui::vec2(0.0, fold)];
    ui.painter().add(egui::Shape::line(corner.to_vec(), Stroke::new(1.2, if selected { t.panel_bg } else { color })));
    let accessible = label.clone();
    resp.widget_info(move || WidgetInfo::selected(Role::Button, enabled, selected, accessible.clone()));
    super::show_tooltip(&resp, &t, super::TooltipSpec::new(&label)).clicked()
}

/// Grid arrangement preview picker button drawing mini panel tiles and flow order (§7 swatch/card picker).
pub fn layout_button(ui: &mut Ui, tiles: &[(u8, u8)], selected: bool, tip: &str) -> bool {
    let t = Tokens::get(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let enabled = ui.is_enabled();
    super::paint_interactive_chrome_with_focus(
        ui,
        rect,
        &t,
        super::InteractiveChromeSpec {
            radius: CornerRadius::same(t.metrics.radius_md),
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
        enabled && resp.has_focus(),
    );
    let color = if !enabled {
        t.text_disabled
    } else if selected {
        t.accent
    } else {
        t.icon
    };
    let (cols, rows) = tiles.iter().fold((1u8, 1u8), |(c, r), &(x, y)| (c.max(x.saturating_add(1)), r.max(y.saturating_add(1))));
    let cell = egui::vec2((20.0 / f32::from(cols)).min(10.0), (20.0 / f32::from(rows)).min(10.0));
    let origin = rect.center() - egui::vec2(f32::from(cols) * cell.x, f32::from(rows) * cell.y) / 2.0;
    let centre = |&(x, y): &(u8, u8)| origin + egui::vec2((f32::from(x) + 0.5) * cell.x, (f32::from(y) + 0.5) * cell.y);
    for tile in tiles {
        ui.painter().rect_filled(Rect::from_center_size(centre(tile), cell - egui::vec2(2.0, 2.0)), 1.0, color.gamma_multiply(0.35));
    }
    let path: Vec<Pos2> = tiles.iter().map(centre).collect();
    if let ([first, ..], [.., from, to]) = (path.as_slice(), path.as_slice()) {
        let (first, from, to) = (*first, *from, *to);
        let dir = (to - from).normalized();
        let side = dir.rot90() * 2.5;
        let head = vec![to + dir * 1.5, to - dir * 2.5 + side, to - dir * 2.5 - side];
        ui.painter().circle_filled(first, 1.6, color);
        ui.painter().add(egui::Shape::line(path, Stroke::new(1.2, color)));
        ui.painter().add(egui::Shape::convex_polygon(head, color, Stroke::NONE));
    }
    let accessible = tip.to_owned();
    resp.widget_info(move || WidgetInfo::selected(Role::Button, enabled, selected, accessible.clone()));
    super::show_tooltip(&resp, &t, super::TooltipSpec::new(tip)).clicked()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::frame_meta::FrameInspectMeta;
    use crate::tokens::Tokens;
    use crate::widgets::TooltipMode;

    use super::{SwitchRowSpec, TickSliderSpec, TickSliderStop, ZLayer, switch_row, tick_slider};

    #[test]
    fn tick_slider_handles_nanomolar_range_without_collapsing() {
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut meta = FrameInspectMeta::default();
        let stops = [
            TickSliderStop { widget_id: Some("conc.0"), value: 0.0, label: "0" },
            TickSliderStop { widget_id: Some("conc.half"), value: 5.0e-11, label: "50 pM" },
            TickSliderStop { widget_id: Some("conc.one"), value: 1.0e-10, label: "100 pM" },
        ];
        let spec = TickSliderSpec {
            widget_id: "conc_slider",
            label: "Conc",
            value: 2.0e-11,
            min: 0.0,
            max: 1.0e-10,
            step: 1.0e-11,
            value_text: "20 pM",
            ticks: &stops,
            width: Some(160.0),
            compact: false,
            enabled: true,
            disabled_reason: None,
            tooltip: None,
            z_layer: ZLayer::Workspace,
        };
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let changed = tick_slider(ui, &tokens, &mut meta, &spec);
            assert!(changed.is_none());
        });
        out.textures_delta.clear();
        let slider_rect = meta.entries.iter().find(|e| e.widget_id == "conc_slider").expect("conc_slider entry").clipped_rect;

        // CB-1563: simulate dragging to the midpoint of a sub-1e-9 track and assert a real value update.
        let mid_pos = slider_rect.center();
        let mut observed: Option<f64> = None;
        for pressed in [true, false] {
            let mut raw = egui::RawInput::default();
            raw.events.push(egui::Event::PointerMoved(mid_pos));
            raw.events.push(egui::Event::PointerButton {
                pos: mid_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let mut drag_meta = FrameInspectMeta::default();
            let mut out_drag = ctx.run_ui(raw, |ui| {
                if let Some(v) = tick_slider(ui, &tokens, &mut drag_meta, &spec) {
                    observed = Some(v);
                }
            });
            out_drag.textures_delta.clear();
        }
        let val = observed.expect("dragging sub-1e-9 tick_slider must emit a new value");
        assert!((val - 5.0e-11).abs() <= 1.5e-11, "expected value near 5e-11 after midpoint click, got {val:e}");

        // CB-1940: step quantization rounds drag positions cleanly to step (e.g. 0.01 power slider).
        assert_eq!((super::quantize_to_step(0.8037, 0.50, 0.99, 0.01), super::quantize_to_step(0.8061, 0.50, 0.99, 0.01)), (0.80, 0.81));
        // CB-1944: focused slider locks arrow keys and steps without losing focus to neighbor widgets.
        let mut arrow_step = None;
        let mut raw_arrow = egui::RawInput::default();
        raw_arrow.events.push(egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut arrow_meta = FrameInspectMeta::default();
        let mut out_arrow = ctx.run_ui(raw_arrow, |ui| {
            let _ = ui.button("Sibling");
            arrow_step = tick_slider(ui, &tokens, &mut arrow_meta, &spec);
        });
        out_arrow.textures_delta.clear();
        assert!((arrow_step.expect("arrow step") - 3.0e-11).abs() <= 1e-18);
        assert!(ctx.memory(|m| m.has_focus(arrow_meta.entries.iter().find(|e| e.widget_id == "conc_slider").expect("slider").egui_id)));
    }

    #[test]
    fn switch_row_propagates_disabled_reason_to_accesskit() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let tokens = Tokens::default();
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let spec = SwitchRowSpec {
                widget_id: "test.log_scale",
                label: "Log scale",
                checked: false,
                enabled: false,
                disabled_reason: Some("Requires positive values"),
                tooltip: None,
                font_size: tokens.metrics.font_ui_body_pt,
                row_height: tokens.metrics.min_hit_target_pt,
                z_layer: ZLayer::Workspace,
                value: json!(false),
                tooltip_mode: TooltipMode::Standard,
            };
            let _ = switch_row(ui, &tokens, &mut meta, spec);
        });
        out.textures_delta.clear();
        let update = out.platform_output.accesskit_update.expect("accesskit update");
        let found = update.nodes.iter().any(|(_, node)| {
            node.label().is_some_and(|l| l.contains("Log scale")) && node.description().is_some_and(|d| d.contains("Requires positive values"))
        });
        assert!(found, "disabled switch_row must expose disabled_reason as AccessKit description");
    }
}
