//! In-situ statistical term definitions with subtle visual scent, instant non-occluding
//! popovers, and keyboard-reachable in-app Method Reference drill-up links (`DP5`, `I5.10`, `R36.7`).

use curvebook_math::SafeClamp;
use egui::{
    Color32, Context, CornerRadius, FontId, Id, Key, LayerId, Modifiers, Order, Pos2, Rect, Response, Role, Sense, Stroke, Ui, Vec2, WidgetInfo,
};
use serde_json::json;

use crate::egui_shell::ui_kit::{
    LinkButtonSpec, TooltipMode, consume_key_if, consume_key_if_ctx, link_button, paint_focus_ring_snapped, record_visible_viewport,
    show_float_frame, snap_px, snap_stroke_px,
};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::i18n::tr;
use crate::inspect::ZLayer;

const ACTIVE_POPOVER_ID: &str = "cb_active_term_def_popover_v1";
const PENDING_DRILL_UP_ID: &str = "cb_pending_term_def_drill_up_v1";
const POPOVER_AREA_ID: &str = "cb_term_def_popover_area_v1";

/// Widget ID for the currently open in-situ term definition popover card.
pub const TERM_DEF_POPOVER_WIDGET_ID: &str = "dialog.term_def.popover";
/// Widget ID for the term title label inside the open definition popover.
pub const TERM_DEF_TITLE_WIDGET_ID: &str = "dialog.term_def.title";
/// Widget ID for the 1–2 sentence scientific definition body inside the open popover.
pub const TERM_DEF_BODY_WIDGET_ID: &str = "dialog.term_def.body";
/// Widget ID for the keyboard-reachable **Method Reference** drill-up link inside the popover.
pub const TERM_DEF_METHOD_REF_WIDGET_ID: &str = "dialog.term_def.method_ref";

/// Concise in-situ statistical term definition and optional deeper reference context (`DP5`, `I5.10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermDefinitionSpec<'a> {
    /// Canonical statistical term or method name (e.g., `"Holm–Šídák"`).
    pub term: &'a str,
    /// 1–2 sentence plain-language scientific explanation of what the term/method does and when to choose it.
    pub definition: &'a str,
    /// Optional deeper citation or formula detail surfaced when drilling up to Method Reference.
    pub reference_detail: Option<&'a str>,
}

impl<'a> TermDefinitionSpec<'a> {
    /// Construct an in-situ term definition spec with `term` and plain-language `definition`.
    #[must_use]
    pub const fn new(term: &'a str, definition: &'a str) -> Self {
        Self { term, definition, reference_detail: None }
    }

    /// Attach deeper citation or equation context displayed when the user drills up to Method Reference.
    #[must_use]
    pub const fn with_reference_detail(mut self, reference_detail: &'a str) -> Self {
        self.reference_detail = Some(reference_detail);
        self
    }
}

/// Focused term context delivered when the user activates the **Method Reference** drill-up link
/// inside an in-situ definition popover (`I5.10`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodReferenceDrillUp {
    pub term: String,
    pub detail: String,
}

#[derive(Clone, Debug)]
struct ActiveTermPopover {
    trigger_egui_id: Id,
    trigger_widget_id: String,
    anchor_rect: Rect,
    control_rect: Rect,
    term: String,
    definition: String,
    reference_detail: Option<String>,
    pinned: bool,
    was_trigger_focused: bool,
    was_link_focused: bool,
    link_egui_id: Option<Id>,
    last_popover_rect: Option<Rect>,
    last_seen_pass: u64,
    opened_pass: u64,
    locale: &'static str,
}

/// Clear any open in-situ term definition popover (for example when closing a modal dialog).
pub(in crate::egui_shell) fn dismiss_active_term_definition_popover(ctx: &Context) {
    ctx.data_mut(|d| {
        d.remove::<ActiveTermPopover>(Id::unique(ACTIVE_POPOVER_ID));
    });
}

/// Take any pending in-app Method Reference drill-up request emitted by the open definition popover.
#[must_use]
pub(in crate::egui_shell) fn take_method_reference_drill_up(ctx: &Context) -> Option<MethodReferenceDrillUp> {
    ctx.data_mut(|d| {
        let key = Id::unique(PENDING_DRILL_UP_ID);
        let item = d.get_temp::<MethodReferenceDrillUp>(key);
        if item.is_some() {
            d.remove::<MethodReferenceDrillUp>(key);
        }
        item
    })
}

fn request_method_reference_drill_up(ctx: &Context, term: String, detail: String) {
    ctx.data_mut(|d| {
        d.insert_temp(Id::unique(PENDING_DRILL_UP_ID), MethodReferenceDrillUp { term, detail });
    });
    ctx.request_repaint();
}

/// Paint a calm dotted hairline visual scent directly beneath a term label (`DP5`, `I5.10`).
pub(super) fn paint_term_scent_underline(painter: &egui::Painter, tokens: &Tokens, x_start: f32, x_end: f32, y: f32) {
    if x_end <= x_start {
        return;
    }
    let ppp = painter.pixels_per_point();
    let stroke_w = snap_stroke_px(tokens.metrics.stroke_thin_pt, ppp);
    let col = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.text_muted } else { tokens.input_border };
    let stroke = Stroke::new(stroke_w, col);
    let ys = snap_px(y, ppp);
    let dot_len = 1.25_f32;
    let step = 3.25_f32;
    let mut x = snap_px(x_start, ppp);
    while x < x_end {
        let x1 = (x + dot_len).min(x_end);
        painter.line_segment([Pos2::new(x, ys), Pos2::new(x1, ys)], stroke);
        x += step;
    }
}

/// Build the localized accessible name for a term-definition trigger (`"Definition of <term>"`).
fn localized_trigger_label(locale: &str, term: &str) -> String {
    let tpl = tr(locale, "term_def.trigger_label");
    if tpl.contains("{term}") { tpl.replace("{term}", term) } else { format!("{tpl}: {term}") }
}

/// Render a calm, keyboard-reachable `24×24 pt` circular `i` visual-scent trigger beside a
/// statistical control (`DP5`, `I5.10`, WCAG 2.5.8).
///
/// - Zero harsh resting blue boxes (`V2.3`, `V3.6`): quiet circular hairline outline and muted `i`
///   at rest, neutral hover fill, accent ring only while its popover is open, and `2 pt` focus ring
///   when keyboard-focused (`V7.3`).
/// - Instant `0 ms` hover reveal AND click / `Enter` / `Space` toggle (consuming `Enter`/`Space`
///   when focused so the enclosing modal never submits accidentally).
/// - Exposes AccessKit `Role::Button`, localized label, scientific definition description, and
///   `expanded` state (`I9.2`, `I9.3`).
pub(in crate::egui_shell) fn term_definition_trigger(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    control_rect: Rect,
    def: TermDefinitionSpec<'_>,
    z_layer: ZLayer,
) -> Response {
    let m = tokens.metrics;
    let side = m.min_hit_target_pt;
    let size = Vec2::splat(side);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top > vis_clip.bottom() || row_top + side < vis_clip.top() {
        let (_, resp) = ui.allocate_exact_size(size, Sense::hover());
        return resp;
    }

    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    let ctx = ui.ctx();
    let pass_nr = ctx.cumulative_pass_nr();
    let state_key = Id::unique(ACTIVE_POPOVER_ID);
    let existing = ctx.data(|d| d.get_temp::<ActiveTermPopover>(state_key)).filter(|p| pass_nr <= p.last_seen_pass.saturating_add(2));
    let is_this_open = existing.as_ref().is_some_and(|p| p.trigger_egui_id == resp.id);
    let is_this_pinned = existing.as_ref().is_some_and(|p| p.trigger_egui_id == resp.id && p.pinned);

    let kb_activate =
        resp.has_focus() && (consume_key_if(ui, true, Modifiers::NONE, Key::Enter) || consume_key_if(ui, true, Modifiers::NONE, Key::Space));
    let activated = resp.clicked() || kb_activate;
    let pointer_down = ctx.input(|i| i.pointer.any_down());

    let mut now_open = is_this_open;
    if activated {
        if is_this_pinned {
            ctx.data_mut(|d| d.remove::<ActiveTermPopover>(state_key));
            now_open = false;
        } else {
            let next = ActiveTermPopover {
                trigger_egui_id: resp.id,
                trigger_widget_id: widget_id.to_owned(),
                anchor_rect: rect,
                control_rect,
                term: def.term.to_owned(),
                definition: def.definition.to_owned(),
                reference_detail: def.reference_detail.map(str::to_owned),
                pinned: true,
                was_trigger_focused: resp.has_focus(),
                was_link_focused: false,
                link_egui_id: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.link_egui_id),
                last_popover_rect: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.last_popover_rect),
                last_seen_pass: pass_nr,
                opened_pass: pass_nr,
                locale: tokens.locale,
            };
            ctx.data_mut(|d| d.insert_temp(state_key, next));
            now_open = true;
        }
        ctx.request_repaint();
    } else if resp.hovered() && !pointer_down {
        let other_pinned = existing.as_ref().is_some_and(|p| p.trigger_egui_id != resp.id && p.pinned);
        if !other_pinned {
            let preserve_pinned = is_this_pinned;
            let next = ActiveTermPopover {
                trigger_egui_id: resp.id,
                trigger_widget_id: widget_id.to_owned(),
                anchor_rect: rect,
                control_rect,
                term: def.term.to_owned(),
                definition: def.definition.to_owned(),
                reference_detail: def.reference_detail.map(str::to_owned),
                pinned: preserve_pinned,
                was_trigger_focused: resp.has_focus(),
                was_link_focused: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).is_some_and(|p| p.was_link_focused),
                link_egui_id: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.link_egui_id),
                last_popover_rect: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.last_popover_rect),
                last_seen_pass: pass_nr,
                opened_pass: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).map_or(pass_nr, |p| p.opened_pass),
                locale: tokens.locale,
            };
            ctx.data_mut(|d| d.insert_temp(state_key, next));
            now_open = true;
        }
    } else if is_this_open {
        ctx.data_mut(|d| {
            if let Some(mut cur) = d.get_temp::<ActiveTermPopover>(state_key)
                && cur.trigger_egui_id == resp.id
            {
                cur.anchor_rect = rect;
                cur.control_rect = control_rect;
                cur.last_seen_pass = pass_nr;
                cur.locale = tokens.locale;
                d.insert_temp(state_key, cur);
            }
        });
    }

    if ui.is_rect_visible(rect) {
        let ppp = ui.painter().pixels_per_point();
        let center = Pos2::new(snap_px(rect.center().x, ppp), snap_px(rect.center().y, ppp));
        let radius = 6.5_f32;
        let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let stroke_w = snap_stroke_px(m.stroke_thin_pt, ppp);

        let (circle_fill, circle_stroke, glyph_fg) = if now_open {
            (tokens.active_bg, Stroke::new(stroke_w, tokens.accent), tokens.text_strong)
        } else if pressed {
            (tokens.pressed_bg, Stroke::new(stroke_w, tokens.hover_border), tokens.text_strong)
        } else if hovered {
            (tokens.hover_bg, Stroke::new(stroke_w, if is_hc { tokens.text_primary } else { tokens.hover_border }), tokens.text_strong)
        } else {
            let quiet_stroke = if is_hc { tokens.text_primary } else { tokens.text_muted };
            (Color32::TRANSPARENT, Stroke::new(stroke_w, quiet_stroke), if is_hc { tokens.text_primary } else { tokens.text_muted })
        };

        ui.painter().circle(center, radius, circle_fill, circle_stroke);
        let dot_y = snap_px(center.y - 2.75, ppp);
        ui.painter().circle_filled(Pos2::new(center.x, dot_y), 0.95, glyph_fg);
        let stem_w = snap_stroke_px(1.25, ppp);
        ui.painter().line_segment(
            [Pos2::new(center.x, snap_px(center.y - 0.75, ppp)), Pos2::new(center.x, snap_px(center.y + 3.25, ppp))],
            Stroke::new(stem_w, glyph_fg),
        );

        if resp.has_focus() {
            paint_focus_ring_snapped(ui.painter(), rect.shrink(1.0), CornerRadius::same(m.radius_sm), tokens);
        }
    }

    let trigger_label = localized_trigger_label(tokens.locale, def.term);
    let ak_label = trigger_label.clone();
    resp.widget_info(move || WidgetInfo::labeled(Role::Button, true, ak_label.clone()));
    let ak_desc = def.definition.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(ak_desc);
        node.set_expanded(now_open);
    });

    record_visible_viewport(
        ui,
        meta,
        &resp,
        FrameInspectEntryInput {
            widget_id,
            role: "button",
            label: &trigger_label,
            command_id: None,
            value: Some(json!({ "open": now_open, "term": def.term })),
            enabled: true,
            disabled_reason: None,
            z_layer,
            ellipsized: false,
            full_label: None,
        },
    );
    resp
}

/// Compute a non-occluding top-left position for a popover of size `(outer_w, est_h)` so it never
/// overlaps `avoid_rect` (the union of the explained control and its `i` trigger).
#[must_use]
pub(crate) fn compute_non_occluding_popover_pos(avoid_rect: Rect, outer_w: f32, est_h: f32, safe_viewport: Rect, gap: f32) -> Pos2 {
    let max_x = (safe_viewport.right() - outer_w).max(safe_viewport.left());
    let aligned_x = avoid_rect.left().clamp_or_lo(safe_viewport.left(), max_x);

    // 1. Prefer directly below the explained control.
    let below_y = avoid_rect.bottom() + gap;
    if below_y + est_h <= safe_viewport.bottom() {
        return Pos2::new(aligned_x.round(), below_y.round());
    }
    // 2. Flip cleanly above the explained control when near the bottom edge.
    let above_y = avoid_rect.top() - gap - est_h;
    if above_y >= safe_viewport.top() {
        return Pos2::new(aligned_x.round(), above_y.round());
    }
    // 3. Place to the right of the control when vertical space is tight.
    let right_x = avoid_rect.right() + gap;
    let max_y = (safe_viewport.bottom() - est_h).max(safe_viewport.top());
    let clamped_y = avoid_rect.top().clamp_or_lo(safe_viewport.top(), max_y);
    if right_x + outer_w <= safe_viewport.right() {
        return Pos2::new(right_x.round(), clamped_y.round());
    }
    // 4. Place to the left of the control.
    let left_x = avoid_rect.left() - gap - outer_w;
    if left_x >= safe_viewport.left() {
        return Pos2::new(left_x.round(), clamped_y.round());
    }
    // 5. Fallback inside safe viewport preferring whichever vertical side has more clearance.
    let room_below = (safe_viewport.bottom() - avoid_rect.bottom()).max(0.0);
    let room_above = (avoid_rect.top() - safe_viewport.top()).max(0.0);
    let fallback_y =
        if room_below >= room_above { below_y.clamp_or_lo(safe_viewport.top(), max_y) } else { above_y.clamp_or_lo(safe_viewport.top(), max_y) };
    Pos2::new(aligned_x.round(), fallback_y.round())
}

fn pointer_in_hover_bridge(pointer: Pos2, anchor: Rect, popover: Rect, pad: f32) -> bool {
    if anchor.expand(pad).contains(pointer) || popover.expand(pad).contains(pointer) {
        return true;
    }
    let corridor_left = anchor.left().min(popover.left()) - pad;
    let corridor_right = anchor.right().max(popover.right()) + pad;
    let corridor_top = anchor.top().min(popover.top()) - pad;
    let corridor_bottom = anchor.bottom().max(popover.bottom()) + pad;
    let min_x = anchor.left().max(popover.left()).min(corridor_right) - pad * 2.0;
    let max_x = anchor.right().min(popover.right()).max(corridor_left) + pad * 2.0;
    let bridge = Rect::from_min_max(Pos2::new(min_x.max(corridor_left), corridor_top), Pos2::new(max_x.min(corridor_right), corridor_bottom));
    bridge.contains(pointer)
}

/// Render the currently open in-situ statistical term definition popover on top of the active modal
/// (`Order::Foreground`, `.fade_in(false)`, `ZLayer::ModalDropdown`), handling `Esc` dismissal
/// (with focus restoration to the opening trigger per `I3.2`), click-outside dismissal, hover bridge
/// retention, and the keyboard-reachable **Method Reference** drill-up link (`I5.10`).
pub(in crate::egui_shell) fn render_active_term_definition_popover(ctx: &Context, tokens: &Tokens, meta: &mut FrameInspectMeta) {
    let state_key = Id::unique(ACTIVE_POPOVER_ID);
    let Some(mut active) = ctx.data(|d| d.get_temp::<ActiveTermPopover>(state_key)) else {
        return;
    };
    let pass_nr = ctx.cumulative_pass_nr();
    if active.last_seen_pass != pass_nr {
        ctx.data_mut(|d| d.remove::<ActiveTermPopover>(state_key));
        return;
    }

    // `I3.3` / `I3.2`: `Esc` dismisses the innermost popover first and restores focus to its trigger.
    if consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        let trigger_id = active.trigger_egui_id;
        ctx.data_mut(|d| d.remove::<ActiveTermPopover>(state_key));
        ctx.memory_mut(|mem| mem.request_focus(trigger_id));
        ctx.request_repaint();
        return;
    }

    // WAI-ARIA APG keyboard flow: pressing Tab once from the focused trigger while its popover is
    // open jumps directly to the drill-up Method Reference link; Shift+Tab from the link returns
    // to the trigger.
    let (tab_forward, tab_backward) = ctx.input(|i| (i.key_pressed(Key::Tab) && !i.modifiers.shift, i.key_pressed(Key::Tab) && i.modifiers.shift));
    if active.pinned
        && tab_forward
        && active.was_trigger_focused
        && let Some(link_id) = active.link_egui_id
    {
        ctx.memory_mut(|mem| mem.request_focus(link_id));
    } else if active.pinned && tab_backward && active.was_link_focused {
        let trigger_id = active.trigger_egui_id;
        ctx.memory_mut(|mem| mem.request_focus(trigger_id));
    }

    let m = tokens.metrics;
    let viewport = ctx.content_rect();
    let safe = viewport.shrink(m.space_md);
    #[allow(clippy::cast_possible_truncation)]
    let pad_i8 = m.space_md.round() as i8;
    let frame_pad = (f32::from(pad_i8) + m.stroke_thin_pt) * 2.0;
    let max_outer_w = (safe.width() - m.space_md).clamp_or_lo(200.0, 304.0);
    let inner_w = (max_outer_w - frame_pad).max(160.0);

    let title_font = crate::egui_shell::fonts::section_heading_font_id(ctx, tokens);
    let body_font = FontId::proportional(m.font_ui_small_pt);
    let (title_h, body_h) = ctx.fonts_mut(|fonts| {
        let tg = fonts.layout(active.term.clone(), title_font.clone(), tokens.text_strong, inner_w);
        let bg = fonts.layout(active.definition.clone(), body_font.clone(), tokens.text_primary, inner_w);
        (tg.size().y, bg.size().y)
    });
    let est_h = (frame_pad + title_h + m.space_xs + body_h + m.space_xs + m.min_hit_target_pt + m.space_xs).ceil();
    let avoid_rect = active.control_rect.union(active.anchor_rect);
    let pos = compute_non_occluding_popover_pos(avoid_rect, max_outer_w, est_h, safe, m.space_xs);

    let area_id = Id::unique(POPOVER_AREA_ID);
    ctx.move_to_top(LayerId::new(Order::Foreground, area_id));

    let drill_up_label = tr(active.locale, "term_def.drill_up");
    let mut drill_up_activated = false;
    let mut link_egui_id: Option<Id> = None;

    let area =
        egui::Area::new(area_id).order(Order::Foreground).interactable(true).fixed_pos(pos).constrain_to(safe).fade_in(false).show(ctx, |area_ui| {
            show_float_frame(area_ui, tokens, egui::Margin::same(pad_i8), CornerRadius::same(m.radius_lg), |ui| {
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = m.space_xs;
                    let title_resp = ui.add(egui::Label::new(egui::RichText::new(&active.term).font(title_font).color(tokens.text_strong)).wrap());
                    let title_a11y = active.term.clone();
                    title_resp.widget_info(move || WidgetInfo::labeled(Role::Label, true, title_a11y.clone()));
                    record_visible_viewport(
                        ui,
                        meta,
                        &title_resp,
                        FrameInspectEntryInput {
                            widget_id: TERM_DEF_TITLE_WIDGET_ID,
                            role: "label",
                            label: &active.term,
                            command_id: None,
                            value: Some(json!(active.term)),
                            enabled: true,
                            disabled_reason: None,
                            z_layer: ZLayer::ModalDropdown,
                            ellipsized: false,
                            full_label: None,
                        },
                    );

                    let body_resp = ui.add(
                        egui::Label::new(
                            egui::RichText::new(&active.definition)
                                .size(m.font_ui_small_pt)
                                .line_height(Some(m.line_height_ui_small_pt))
                                .color(tokens.text_primary),
                        )
                        .wrap(),
                    );
                    let body_a11y = active.definition.clone();
                    body_resp.widget_info(move || WidgetInfo::labeled(Role::Label, true, body_a11y.clone()));
                    record_visible_viewport(
                        ui,
                        meta,
                        &body_resp,
                        FrameInspectEntryInput {
                            widget_id: TERM_DEF_BODY_WIDGET_ID,
                            role: "label",
                            label: &active.definition,
                            command_id: None,
                            value: Some(json!(active.definition)),
                            enabled: true,
                            disabled_reason: None,
                            z_layer: ZLayer::ModalDropdown,
                            ellipsized: false,
                            full_label: None,
                        },
                    );

                    let link_resp = link_button(
                        ui,
                        tokens,
                        meta,
                        LinkButtonSpec {
                            font_size: m.font_ui_small_pt,
                            min_height: m.min_hit_target_pt,
                            pad_x: m.space_xxs,
                            max_width: Some(inner_w),
                            tooltip_mode: TooltipMode::ModalAlwaysOpen,
                            ..LinkButtonSpec::new(TERM_DEF_METHOD_REF_WIDGET_ID, drill_up_label, ZLayer::ModalDropdown)
                        },
                    );
                    link_egui_id = Some(link_resp.id);
                    let link_kb = link_resp.has_focus()
                        && (consume_key_if(ui, true, Modifiers::NONE, Key::Enter) || consume_key_if(ui, true, Modifiers::NONE, Key::Space));
                    if link_resp.clicked() || link_kb {
                        drill_up_activated = true;
                    }
                });
            });
        });

    let popover_rect = area.response.rect;
    let pop_title = active.term.clone();
    let pop_desc = active.definition.clone();
    area.response.widget_info(move || WidgetInfo::labeled(Role::Tooltip, true, pop_title.clone()));
    ctx.accesskit_node_builder(area.response.id, |node| {
        node.set_description(pop_desc);
    });
    let clipped = if meta.viewport_rect.is_positive() { meta.viewport_rect.intersect(popover_rect) } else { popover_rect };
    if clipped.is_positive() {
        meta.record(crate::egui_shell::FrameInspectNodeMeta {
            egui_id: area.response.id,
            accesskit_id: area.response.id.accesskit_id(),
            widget_id: String::from(TERM_DEF_POPOVER_WIDGET_ID),
            role: String::from("tooltip"),
            label: active.term.clone(),
            command_id: None,
            value: Some(json!({
                "term": active.term,
                "trigger_widget_id": active.trigger_widget_id,
                "pinned": active.pinned,
                "avoid_rect": [avoid_rect.min.x, avoid_rect.min.y, avoid_rect.max.x, avoid_rect.max.y],
            })),
            enabled: true,
            disabled_reason: None,
            unclipped_rect: popover_rect,
            clipped_rect: clipped,
            z_layer: ZLayer::ModalDropdown,
            ellipsized: false,
            full_label: None,
            action_rank: None,
        });
    }

    if drill_up_activated {
        let detail = active.reference_detail.clone().unwrap_or_else(|| active.definition.clone());
        request_method_reference_drill_up(ctx, active.term, detail);
        ctx.data_mut(|d| d.remove::<ActiveTermPopover>(state_key));
        return;
    }

    let focused_id = ctx.memory(|mem| mem.focused());
    let focused_inside = focused_id.is_some_and(|fid| Some(fid) == link_egui_id);
    active.link_egui_id = link_egui_id;
    active.was_trigger_focused = focused_id == Some(active.trigger_egui_id);
    active.was_link_focused = focused_inside;
    let (primary_pressed, pointer_pos) = ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.hover_pos().or(i.pointer.interact_pos())));

    let clicked_outside =
        pass_nr > active.opened_pass && primary_pressed && pointer_pos.is_some_and(|p| !popover_rect.contains(p) && !active.anchor_rect.contains(p));
    if clicked_outside {
        ctx.data_mut(|d| d.remove::<ActiveTermPopover>(state_key));
        ctx.request_repaint();
        return;
    }

    if !active.pinned && !focused_inside {
        let still_hovering = pointer_pos.is_some_and(|p| pointer_in_hover_bridge(p, active.anchor_rect, popover_rect, m.space_md));
        if !still_hovering {
            ctx.data_mut(|d| d.remove::<ActiveTermPopover>(state_key));
            ctx.request_repaint();
            return;
        }
    }

    active.last_popover_rect = Some(popover_rect);
    ctx.data_mut(|d| d.insert_temp(state_key, active));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_occluding_popover_never_intersects_control_rect() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let safe = viewport.shrink(8.0);
        let cases = [
            // Normal mid-modal control -> opens cleanly below
            Rect::from_min_size(Pos2::new(320.0, 260.0), Vec2::new(180.0, 24.0)),
            // Near bottom edge -> flips cleanly above
            Rect::from_min_size(Pos2::new(320.0, 720.0), Vec2::new(180.0, 24.0)),
            // Near right edge -> clamps left while staying below
            Rect::from_min_size(Pos2::new(1080.0, 260.0), Vec2::new(160.0, 24.0)),
            // Near top edge -> opens cleanly below
            Rect::from_min_size(Pos2::new(120.0, 16.0), Vec2::new(180.0, 24.0)),
        ];
        for avoid in cases {
            let pos = compute_non_occluding_popover_pos(avoid, 288.0, 120.0, safe, 4.0);
            let pop = Rect::from_min_size(pos, Vec2::new(288.0, 120.0));
            assert!(!pop.intersects(avoid), "popover {pop:?} must never occlude control {avoid:?}");
            assert!(safe.contains_rect(pop), "popover {pop:?} must stay inside safe viewport {safe:?}");
        }
    }
}
