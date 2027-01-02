//! In-situ statistical term definitions with quiet `ⓘ` visual scent, instant non-occluding
//! popovers, and keyboard-reachable in-app Method Reference drill-up links (`DP5`, `I5.10`, `R36.7`).

use curvebook_math::SafeClamp;
use egui::{
    Color32, Context, CornerRadius, FontId, Id, Key, LayerId, Modifiers, Order, Pos2, Rect, Response, Role, Sense, Stroke, Ui, Vec2, WidgetInfo,
};
use serde_json::json;

use crate::widgets::{
    LinkButtonSpec, TooltipMode, consume_key_if, consume_key_if_ctx, link_button, paint_focus_ring_snapped, record_visible_viewport,
    show_float_frame, snap_px, snap_stroke_px,
};
use crate::z_layer::ZLayer;
use crate::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use curvebook_i18n::tr;

const ACTIVE_POPOVER_ID: &str = "cb_active_term_def_popover_v1";
const PENDING_DRILL_UP_ID: &str = "cb_pending_term_def_drill_up_v1";
const PENDING_MANUAL_LINK_ID: &str = "cb_pending_term_def_manual_link_v1";
const POPOVER_AREA_ID: &str = "cb_term_def_popover_area_v1";
const SUPPRESSED_HOVER_TRIGGER_ID: &str = "cb_suppressed_term_def_hover_v1";
const MODAL_OPTION_HINTS_ID: &str = "cb_modal_option_placement_hints_v1";

#[derive(Clone, Default)]
struct ModalOptionPlacementHints {
    pass_nr: u64,
    selected_radios: Vec<Rect>,
    option_rects: Vec<Rect>,
}

/// Record modal option / selected-radio placement hints per pass in `ctx.data` so term popovers
/// avoid selected options and option cards even on desktop frames where `FrameInspectMeta::recording`
/// is disabled (`CB-1311`).
pub fn record_modal_option_placement_hint(ctx: &Context, unclipped_rect: Rect, input: &FrameInspectEntryInput<'_>) {
    if input.z_layer != ZLayer::ModalDialog || !matches!(input.role, "radio" | "checkbox" | "button") {
        return;
    }
    let is_option = !input.widget_id.starts_with("dialog.button.") && !input.widget_id.ends_with(".info");
    let is_selected_radio = input.role == "radio"
        && input
            .value
            .as_ref()
            .is_some_and(|v| *v == serde_json::Value::Bool(true) || v.get("selected").and_then(serde_json::Value::as_bool) == Some(true));
    if !is_option && !is_selected_radio {
        return;
    }
    let pass_nr = ctx.cumulative_pass_nr();
    let hints_id = Id::unique(MODAL_OPTION_HINTS_ID);
    ctx.data_mut(|d| {
        let hints = d.get_temp_mut_or_default::<ModalOptionPlacementHints>(hints_id);
        if hints.pass_nr != pass_nr {
            hints.pass_nr = pass_nr;
            hints.selected_radios.clear();
            hints.option_rects.clear();
        }
        if is_option {
            hints.option_rects.push(unclipped_rect);
        }
        if is_selected_radio {
            hints.selected_radios.push(unclipped_rect);
        }
    });
}

/// Widget ID for the currently open in-situ term definition popover card.
pub const TERM_DEF_POPOVER_WIDGET_ID: &str = "dialog.term_def.popover";
/// Widget ID for the term title label inside the open definition popover.
pub const TERM_DEF_TITLE_WIDGET_ID: &str = "dialog.term_def.title";
/// Widget ID for the 1–2 sentence scientific definition body inside the open popover.
pub const TERM_DEF_BODY_WIDGET_ID: &str = "dialog.term_def.body";
/// Widget ID for the keyboard-reachable **Method Reference** drill-up link inside the popover.
pub const TERM_DEF_METHOD_REF_WIDGET_ID: &str = "dialog.term_def.method_ref";
/// Widget ID for the keyboard-reachable **Read full guide ↗** manual deep-link inside the popover.
pub const TERM_DEF_MANUAL_LINK_WIDGET_ID: &str = "dialog.term_def.manual_link";

/// Concise in-situ statistical term definition and optional deeper reference context (`DP5`, `I5.10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermDefinitionSpec<'a> {
    /// Canonical statistical term or method name (e.g., `"Holm–Šídák"`).
    pub term: &'a str,
    /// 1–2 sentence plain-language scientific explanation of what the term/method does and when to choose it.
    pub definition: &'a str,
    /// Optional deeper citation or formula detail surfaced when drilling up to Method Reference.
    pub reference_detail: Option<&'a str>,
    /// Optional allowlisted CurveBook online manual deep-link URL (`ManualTopic::url()`).
    pub manual_url: Option<&'a str>,
}

impl<'a> TermDefinitionSpec<'a> {
    /// Construct an in-situ term definition spec with `term` and plain-language `definition`.
    #[must_use]
    pub const fn new(term: &'a str, definition: &'a str) -> Self {
        Self { term, definition, reference_detail: None, manual_url: None }
    }

    /// Attach deeper citation or equation context displayed when the user drills up to Method Reference.
    #[must_use]
    pub const fn with_reference_detail(mut self, reference_detail: &'a str) -> Self {
        self.reference_detail = Some(reference_detail);
        self
    }

    /// Attach an allowlisted online manual deep-link URL surfaced as a "Read full guide ↗" link.
    #[must_use]
    pub const fn with_manual_url(mut self, manual_url: &'a str) -> Self {
        self.manual_url = Some(manual_url);
        self
    }
}

/// Focused term context delivered when the user activates the **Method Reference** drill-up link
/// inside an in-situ definition popover (`I5.10`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodReferenceDrillUp {
    pub term: String,
    pub detail: String,
    pub manual_url: Option<String>,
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
    manual_url: Option<String>,
    popover_z_layer: ZLayer,
    show_method_ref_link: bool,
    pinned: bool,
    was_trigger_focused: bool,
    was_link_focused: bool,
    was_manual_link_focused: bool,
    link_egui_id: Option<Id>,
    manual_link_egui_id: Option<Id>,
    last_popover_rect: Option<Rect>,
    last_seen_pass: u64,
    opened_pass: u64,
    locale: &'static str,
}

/// Clear any open in-situ term definition popover (for example when closing a modal dialog).
pub fn dismiss_active_term_definition_popover(ctx: &Context) {
    ctx.data_mut(|d| {
        d.remove::<ActiveTermPopover>(Id::unique(ACTIVE_POPOVER_ID));
        d.remove::<Id>(Id::unique(SUPPRESSED_HOVER_TRIGGER_ID));
    });
}

/// Clear any open workspace-level (non-modal) term definition popover without disturbing an active
/// modal dialog's own term popover (safe to call on Results tab/sheet switch or when a modal opens).
pub fn dismiss_workspace_term_definition_popover(ctx: &Context) {
    let state_key = Id::unique(ACTIVE_POPOVER_ID);
    let is_workspace = ctx.data(|d| d.get_temp::<ActiveTermPopover>(state_key)).is_some_and(|p| p.popover_z_layer == ZLayer::FloatingOverlay);
    if is_workspace {
        dismiss_active_term_definition_popover(ctx);
    }
}

/// Return the most recently rendered bounding rectangle of the active term definition popover, if open.
#[doc(hidden)]
#[must_use]
pub fn active_term_popover_rect(ctx: &Context) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<ActiveTermPopover>(Id::unique(ACTIVE_POPOVER_ID))).and_then(|p| p.last_popover_rect)
}

/// Take any pending in-app Method Reference drill-up request emitted by the open definition popover.
#[must_use]
pub fn take_method_reference_drill_up(ctx: &Context) -> Option<MethodReferenceDrillUp> {
    ctx.data_mut(|d| {
        let key = Id::unique(PENDING_DRILL_UP_ID);
        let item = d.get_temp::<MethodReferenceDrillUp>(key);
        if item.is_some() {
            d.remove::<MethodReferenceDrillUp>(key);
        }
        item
    })
}

fn request_method_reference_drill_up(ctx: &Context, term: String, detail: String, manual_url: Option<String>) {
    ctx.data_mut(|d| {
        d.insert_temp(Id::unique(PENDING_DRILL_UP_ID), MethodReferenceDrillUp { term, detail, manual_url });
    });
    ctx.request_repaint();
}

/// Take any pending online manual deep-link request emitted by an open definition popover
/// or in-app Method Reference card.
#[must_use]
pub fn take_term_manual_link_request(ctx: &Context) -> Option<String> {
    ctx.data_mut(|d| {
        let key = Id::unique(PENDING_MANUAL_LINK_ID);
        let item = d.get_temp::<String>(key);
        if item.is_some() {
            d.remove::<String>(key);
        }
        item
    })
}

/// Queue an allowlisted online manual deep-link URL to be opened by the shell frame loop.
pub fn request_term_manual_link(ctx: &Context, url: String) {
    ctx.data_mut(|d| {
        d.insert_temp(Id::unique(PENDING_MANUAL_LINK_ID), url);
    });
    ctx.request_repaint();
}

/// Resolve the resting `(circle_stroke, glyph_fg)` colors for an in-situ `ⓘ` trigger.
///
/// When the explained control is disabled (`!parent_enabled`), the trigger itself stays interactive
/// so scientists can still read *what* a gated option is, while its resting ink dims to match the
/// disabled option label rather than flaring at full brightness beside dimmed text.
#[must_use]
pub fn term_trigger_resting_colors(tokens: &Tokens, parent_enabled: bool) -> (Color32, Color32) {
    let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    if !parent_enabled {
        let stroke = if is_hc { tokens.text_disabled } else { tokens.divider.lerp_to_gamma(tokens.text_disabled, 0.72) };
        (stroke, tokens.text_disabled)
    } else if is_hc {
        (tokens.text_primary, tokens.text_primary)
    } else {
        (tokens.text_muted, tokens.text_muted)
    }
}

/// Build the localized accessible name for a term-definition trigger (`"Definition of <term>"`).
fn localized_trigger_label(locale: &str, term: &str) -> String {
    let tpl = tr(locale, "term_def.trigger_label");
    if tpl.contains("{term}") { tpl.replace("{term}", term) } else { format!("{tpl}: {term}") }
}

/// Configuration for [`drive_term_definition_popover`] on custom trigger surfaces (such as
/// Results-sheet metric labels that stay clean at rest and reveal a subtle hover/focus cue).
#[derive(Debug, Clone, Copy)]
pub struct TermPopoverTriggerInput<'a> {
    pub widget_id: &'a str,
    pub anchor_rect: Rect,
    pub control_rect: Rect,
    pub def: TermDefinitionSpec<'a>,
    pub popover_z_layer: ZLayer,
    pub allow_hover_open: bool,
    pub show_method_ref_link: bool,
}

/// Drive the shared in-situ term definition popover state machine for a trigger `Response`.
///
/// Handles click and keyboard (`Enter`/`Space`) toggle (consuming `Enter`/`Space` when focused),
/// optional instant hover reveal (`allow_hover_open`), and per-pass anchor/control rect updates.
/// Returns `true` when this trigger's popover is currently open.
pub fn drive_term_definition_popover(ui: &Ui, tokens: &Tokens, resp: &Response, input: TermPopoverTriggerInput<'_>) -> bool {
    let TermPopoverTriggerInput { widget_id, anchor_rect, control_rect, def, popover_z_layer, allow_hover_open, show_method_ref_link } = input;
    let ctx = ui.ctx();
    let pass_nr = ctx.cumulative_pass_nr();
    let state_key = Id::unique(ACTIVE_POPOVER_ID);
    let suppressed_key = Id::unique(SUPPRESSED_HOVER_TRIGGER_ID);
    let hover_suppressed = ctx.data(|d| d.get_temp::<Id>(suppressed_key)) == Some(resp.id);
    if hover_suppressed && !resp.hovered() {
        ctx.data_mut(|d| d.remove::<Id>(suppressed_key));
    }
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
            ctx.data_mut(|d| {
                d.remove::<ActiveTermPopover>(state_key);
                d.insert_temp(suppressed_key, resp.id);
            });
            now_open = false;
        } else {
            let next = ActiveTermPopover {
                trigger_egui_id: resp.id,
                trigger_widget_id: widget_id.to_owned(),
                anchor_rect,
                control_rect,
                term: def.term.to_owned(),
                definition: def.definition.to_owned(),
                reference_detail: def.reference_detail.map(str::to_owned),
                manual_url: def.manual_url.map(str::to_owned),
                popover_z_layer,
                show_method_ref_link,
                pinned: true,
                was_trigger_focused: resp.has_focus(),
                was_link_focused: false,
                was_manual_link_focused: false,
                link_egui_id: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.link_egui_id),
                manual_link_egui_id: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.manual_link_egui_id),
                last_popover_rect: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.last_popover_rect),
                last_seen_pass: pass_nr,
                opened_pass: pass_nr,
                locale: tokens.locale,
            };
            ctx.data_mut(|d| {
                d.remove::<Id>(suppressed_key);
                d.insert_temp(state_key, next);
            });
            now_open = true;
        }
        ctx.request_repaint();
    } else if allow_hover_open && resp.hovered() && !pointer_down && !hover_suppressed {
        let other_pinned = existing.as_ref().is_some_and(|p| p.trigger_egui_id != resp.id && p.pinned);
        if !other_pinned {
            let preserve_pinned = is_this_pinned;
            let next = ActiveTermPopover {
                trigger_egui_id: resp.id,
                trigger_widget_id: widget_id.to_owned(),
                anchor_rect,
                control_rect,
                term: def.term.to_owned(),
                definition: def.definition.to_owned(),
                reference_detail: def.reference_detail.map(str::to_owned),
                manual_url: def.manual_url.map(str::to_owned),
                popover_z_layer,
                show_method_ref_link,
                pinned: preserve_pinned,
                was_trigger_focused: resp.has_focus(),
                was_link_focused: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).is_some_and(|p| p.was_link_focused),
                was_manual_link_focused: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).is_some_and(|p| p.was_manual_link_focused),
                link_egui_id: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.link_egui_id),
                manual_link_egui_id: existing.as_ref().filter(|p| p.trigger_egui_id == resp.id).and_then(|p| p.manual_link_egui_id),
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
                cur.anchor_rect = anchor_rect;
                cur.control_rect = control_rect;
                cur.last_seen_pass = pass_nr;
                cur.locale = tokens.locale;
                d.insert_temp(state_key, cur);
            }
        });
    }
    now_open
}

/// Configuration for [`term_definition_trigger`] (`DP5`, `I5.10`).
#[derive(Debug, Clone, Copy)]
pub struct TermTriggerSpec<'a> {
    pub widget_id: &'a str,
    pub control_rect: Rect,
    pub def: TermDefinitionSpec<'a>,
    pub parent_enabled: bool,
    pub z_layer: ZLayer,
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
pub fn term_definition_trigger(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: TermTriggerSpec<'_>) -> Response {
    let TermTriggerSpec { widget_id, control_rect, def, parent_enabled, z_layer } = spec;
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

    let popover_z_layer = if z_layer == ZLayer::Workspace { ZLayer::FloatingOverlay } else { ZLayer::ModalDropdown };
    let now_open = drive_term_definition_popover(
        ui,
        tokens,
        &resp,
        TermPopoverTriggerInput {
            widget_id,
            anchor_rect: rect,
            control_rect,
            def,
            popover_z_layer,
            allow_hover_open: true,
            show_method_ref_link: z_layer != ZLayer::Workspace,
        },
    );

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
            let (quiet_stroke, quiet_glyph) = term_trigger_resting_colors(tokens, parent_enabled);
            (Color32::TRANSPARENT, Stroke::new(stroke_w, quiet_stroke), quiet_glyph)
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
        node.set_has_popup(egui::accesskit::HasPopup::Dialog);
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
            value: Some(json!({ "open": now_open, "term": def.term, "parent_enabled": parent_enabled })),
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
/// overlaps `avoid_rect` (the union of the explained control and its `i` trigger) and avoids
/// covering any currently selected radio options (`selected_rects`), preferring placement beside/to
/// the right of the trigger (or below the enclosing option card if right overflows).
#[must_use]
pub fn compute_non_occluding_popover_pos_avoiding(
    avoid_rect: Rect,
    selected_rects: &[Rect],
    card_bottom: Option<f32>,
    outer_w: f32,
    est_h: f32,
    safe_viewport: Rect,
    gap: f32,
) -> Pos2 {
    let max_x = (safe_viewport.right() - outer_w).max(safe_viewport.left());
    let max_y = (safe_viewport.bottom() - est_h).max(safe_viewport.top());
    let aligned_x = avoid_rect.left().clamp_or_lo(safe_viewport.left(), max_x);
    let aligned_y = avoid_rect.top().clamp_or_lo(safe_viewport.top(), max_y);

    let fits = |pos: Pos2, avoid_selected: bool| -> bool {
        let pop = Rect::from_min_size(pos, Vec2::new(outer_w, est_h));
        safe_viewport.contains_rect(pop) && !pop.intersects(avoid_rect) && (!avoid_selected || !selected_rects.iter().any(|r| pop.intersects(*r)))
    };

    let right_pos = Pos2::new((avoid_rect.right() + gap).round(), aligned_y.round());
    let below_pos = Pos2::new(aligned_x.round(), (avoid_rect.bottom() + gap).round());
    let below_card_pos = card_bottom.map(|cb| Pos2::new(aligned_x.round(), (cb.max(avoid_rect.bottom()) + gap * 2.0).round()));
    let above_pos = Pos2::new(aligned_x.round(), (avoid_rect.top() - gap - est_h).round());
    let left_pos = Pos2::new((avoid_rect.left() - gap - outer_w).round(), aligned_y.round());

    // Pass 1: strictly avoid both the explained control+trigger AND any selected radio options.
    // Order: beside/right of trigger -> directly below -> below entire card -> above -> left.
    for cand in [Some(right_pos), Some(below_pos), below_card_pos, Some(above_pos), Some(left_pos)].into_iter().flatten() {
        if fits(cand, true) {
            return cand;
        }
    }

    // Pass 2: if viewport is too tight to clear distant selected radios, still strictly clear `avoid_rect`.
    for cand in [right_pos, below_pos, above_pos, left_pos] {
        if fits(cand, false) {
            return cand;
        }
    }

    // Fallback inside safe viewport preferring whichever vertical side has more clearance.
    let room_below = (safe_viewport.bottom() - avoid_rect.bottom()).max(0.0);
    let room_above = (avoid_rect.top() - safe_viewport.top()).max(0.0);
    let fallback_y = if room_below >= room_above {
        (avoid_rect.bottom() + gap).clamp_or_lo(safe_viewport.top(), max_y)
    } else {
        (avoid_rect.top() - gap - est_h).clamp_or_lo(safe_viewport.top(), max_y)
    };
    Pos2::new(aligned_x.round(), fallback_y.round())
}

/// Compute a non-occluding top-left position for a popover of size `(outer_w, est_h)` so it never
/// overlaps `avoid_rect` (the union of the explained control and its `i` trigger).
#[must_use]
#[allow(dead_code)]
pub fn compute_non_occluding_popover_pos(avoid_rect: Rect, outer_w: f32, est_h: f32, safe_viewport: Rect, gap: f32) -> Pos2 {
    compute_non_occluding_popover_pos_avoiding(avoid_rect, &[], None, outer_w, est_h, safe_viewport, gap)
}

fn pointer_in_hover_bridge(pointer: Pos2, anchor: Rect, popover: Rect, pad: f32) -> bool {
    if anchor.expand(pad).contains(pointer) || popover.expand(pad).contains(pointer) {
        return true;
    }
    let corridor_left = anchor.left().min(popover.left()) - pad;
    let corridor_right = anchor.right().max(popover.right()) + pad;
    let corridor_top = anchor.top().min(popover.top()) - pad;
    let corridor_bottom = anchor.bottom().max(popover.bottom()) + pad;
    if popover.left() >= anchor.right() || popover.right() <= anchor.left() {
        let min_y = anchor.top().max(popover.top()).min(corridor_bottom) - pad * 2.0;
        let max_y = anchor.bottom().min(popover.bottom()).max(corridor_top) + pad * 2.0;
        let bridge = Rect::from_min_max(Pos2::new(corridor_left, min_y.max(corridor_top)), Pos2::new(corridor_right, max_y.min(corridor_bottom)));
        return bridge.contains(pointer);
    }
    let min_x = anchor.left().max(popover.left()).min(corridor_right) - pad * 2.0;
    let max_x = anchor.right().min(popover.right()).max(corridor_left) + pad * 2.0;
    let bridge = Rect::from_min_max(Pos2::new(min_x.max(corridor_left), corridor_top), Pos2::new(max_x.min(corridor_right), corridor_bottom));
    bridge.contains(pointer)
}

fn modal_option_group_bottom_from_rects(mut rows: Vec<Rect>, avoid_rect: Rect) -> Option<f32> {
    rows.retain(|r| r.top() >= avoid_rect.top() - 4.0);
    rows.sort_by(|a, b| a.top().total_cmp(&b.top()));
    let mut cur_bottom = avoid_rect.bottom();
    let mut found = false;
    for r in rows {
        if r.top() <= cur_bottom + 24.0 && r.bottom() > cur_bottom {
            cur_bottom = r.bottom();
            found = true;
        }
    }
    found.then_some(cur_bottom)
}

/// Estimate the bottom edge of the contiguous modal option group containing `avoid_rect` so a
/// below-card fallback clears sibling options and disclosures in the same card.
fn modal_option_group_bottom(meta: &FrameInspectMeta, avoid_rect: Rect) -> Option<f32> {
    let rows: Vec<Rect> = meta
        .entries
        .iter()
        .filter(|e| {
            e.z_layer == ZLayer::ModalDialog
                && matches!(e.role.as_str(), "radio" | "checkbox" | "button")
                && !e.widget_id.starts_with("dialog.button.")
                && !e.widget_id.ends_with(".info")
                && e.unclipped_rect.top() >= avoid_rect.top() - 4.0
        })
        .map(|e| e.unclipped_rect)
        .collect();
    modal_option_group_bottom_from_rects(rows, avoid_rect)
}

/// Render the currently open in-situ statistical term definition popover on top of the active modal
/// (`Order::Foreground`, `.fade_in(false)`, `ZLayer::ModalDropdown`), handling `Esc` dismissal
/// (with focus restoration to the opening trigger per `I3.2`), click-outside dismissal, hover bridge
/// retention, and the keyboard-reachable **Method Reference** drill-up link (`I5.10`).
pub fn render_active_term_definition_popover(ctx: &Context, tokens: &Tokens, meta: &mut FrameInspectMeta) {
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
        ctx.data_mut(|d| {
            d.remove::<ActiveTermPopover>(state_key);
            d.insert_temp(Id::unique(SUPPRESSED_HOVER_TRIGGER_ID), trigger_id);
        });
        ctx.memory_mut(|mem| mem.request_focus(trigger_id));
        ctx.request_repaint();
        return;
    }

    // WAI-ARIA APG keyboard flow: pressing plain Tab once from the focused trigger while its
    // popover is open jumps directly to the first action link inside the popover; Shift+Tab steps
    // cleanly back. Use exact modifier matching via `consume_key_if_ctx` so modal shortcuts like
    // `Ctrl+Tab` / `Ctrl+Shift+Tab` are never consumed.
    let first_link_id = active.link_egui_id.or(active.manual_link_egui_id);
    if let Some(first_id) = first_link_id
        && consume_key_if_ctx(ctx, active.pinned && active.was_trigger_focused, Modifiers::NONE, Key::Tab)
    {
        ctx.memory_mut(|mem| mem.request_focus(first_id));
    } else if let Some(manual_id) = active.manual_link_egui_id
        && consume_key_if_ctx(ctx, active.pinned && active.was_link_focused, Modifiers::NONE, Key::Tab)
    {
        ctx.memory_mut(|mem| mem.request_focus(manual_id));
    } else if let Some(link_id) = active.link_egui_id
        && consume_key_if_ctx(ctx, active.pinned && active.was_manual_link_focused, Modifiers::SHIFT, Key::Tab)
    {
        ctx.memory_mut(|mem| mem.request_focus(link_id));
    } else if consume_key_if_ctx(
        ctx,
        active.pinned && (active.was_link_focused || (active.link_egui_id.is_none() && active.was_manual_link_focused)),
        Modifiers::SHIFT,
        Key::Tab,
    ) {
        let trigger_id = active.trigger_egui_id;
        ctx.memory_mut(|mem| mem.request_focus(trigger_id));
    }

    let m = tokens.metrics;
    let viewport = ctx.content_rect();
    let safe = viewport.shrink(m.space_md);
    #[allow(clippy::cast_possible_truncation)]
    let pad_i8 = m.space_md.round() as i8;
    let frame_pad = (f32::from(pad_i8) + m.stroke_thin_pt) * 2.0;
    let max_outer_w = (safe.width() - m.space_md).clamp_or_lo(200.0, 280.0);
    let inner_w = (max_outer_w - frame_pad).max(160.0);

    let title_font = crate::font_roles::section_heading_font_id(ctx, tokens);
    let body_font = FontId::proportional(m.font_ui_small_pt);
    let (title_h, body_h) = ctx.fonts_mut(|fonts| {
        let tg = fonts.layout(active.term.clone(), title_font.clone(), tokens.text_strong, inner_w);
        let bg = fonts.layout(active.definition.clone(), body_font.clone(), tokens.text_primary, inner_w);
        (tg.size().y, bg.size().y)
    });
    let est_h = (frame_pad + title_h + m.space_xs + body_h + m.space_xs + m.min_hit_target_pt + m.space_xs).ceil();
    let avoid_rect = active.control_rect.union(active.anchor_rect);
    let pass_hints = ctx
        .data(|d| d.get_temp::<ModalOptionPlacementHints>(Id::unique(MODAL_OPTION_HINTS_ID)))
        .filter(|h| h.pass_nr == pass_nr && (!h.selected_radios.is_empty() || !h.option_rects.is_empty()));
    let (selected_radios, card_bottom) = if let Some(hints) = pass_hints {
        let bottom = modal_option_group_bottom_from_rects(hints.option_rects, avoid_rect);
        (hints.selected_radios, bottom)
    } else {
        let radios: Vec<Rect> = meta
            .entries
            .iter()
            .filter(|e| {
                e.z_layer == ZLayer::ModalDialog
                    && e.role == "radio"
                    && (e.value == Some(json!(true))
                        || e.value.as_ref().and_then(|v| v.get("selected")).and_then(serde_json::Value::as_bool) == Some(true))
            })
            .map(|e| e.unclipped_rect)
            .collect();
        (radios, modal_option_group_bottom(meta, avoid_rect))
    };
    let pos = compute_non_occluding_popover_pos_avoiding(avoid_rect, &selected_radios, card_bottom, max_outer_w, est_h, safe, m.space_xs);

    let area_id = Id::unique(POPOVER_AREA_ID);
    ctx.move_to_top(LayerId::new(Order::Foreground, area_id));

    let drill_up_label = tr(active.locale, "term_def.drill_up");
    let mut drill_up_activated = false;
    let mut manual_link_activated = false;
    let mut link_egui_id: Option<Id> = None;
    let mut manual_link_egui_id: Option<Id> = None;

    let popover_z = active.popover_z_layer;
    let show_method_ref = active.show_method_ref_link;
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
                            z_layer: popover_z,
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
                            z_layer: popover_z,
                            ellipsized: false,
                            full_label: None,
                        },
                    );

                    if !show_method_ref
                        && let Some(ref detail) = active.reference_detail
                        && !detail.trim().is_empty()
                    {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(detail)
                                    .size(m.font_ui_small_pt)
                                    .line_height(Some(m.line_height_ui_small_pt))
                                    .color(tokens.text_muted),
                            )
                            .wrap(),
                        );
                    }

                    if show_method_ref || active.manual_url.is_some() {
                        ui.horizontal_wrapped(|row_ui| {
                            row_ui.spacing_mut().item_spacing.x = m.space_sm;
                            if show_method_ref {
                                let link_resp = link_button(
                                    row_ui,
                                    tokens,
                                    meta,
                                    LinkButtonSpec {
                                        font_size: m.font_ui_small_pt,
                                        min_height: m.min_hit_target_pt,
                                        pad_x: m.space_xxs,
                                        max_width: Some(inner_w),
                                        tooltip_mode: TooltipMode::ModalAlwaysOpen,
                                        ..LinkButtonSpec::new(TERM_DEF_METHOD_REF_WIDGET_ID, drill_up_label, popover_z)
                                    },
                                );
                                link_egui_id = Some(link_resp.id);
                                let link_kb = link_resp.has_focus()
                                    && (consume_key_if(row_ui, true, Modifiers::NONE, Key::Enter)
                                        || consume_key_if(row_ui, true, Modifiers::NONE, Key::Space));
                                if link_resp.clicked() || link_kb {
                                    drill_up_activated = true;
                                }
                            }

                            if active.manual_url.is_some() {
                                let manual_resp = link_button(
                                    row_ui,
                                    tokens,
                                    meta,
                                    LinkButtonSpec {
                                        font_size: m.font_ui_small_pt,
                                        min_height: m.min_hit_target_pt,
                                        pad_x: m.space_xxs,
                                        max_width: Some(inner_w),
                                        tooltip_mode: TooltipMode::ModalAlwaysOpen,
                                        ..LinkButtonSpec::new(TERM_DEF_MANUAL_LINK_WIDGET_ID, "Read full guide \u{2197}", popover_z)
                                    },
                                );
                                manual_link_egui_id = Some(manual_resp.id);
                                let manual_kb = manual_resp.has_focus()
                                    && (consume_key_if(row_ui, true, Modifiers::NONE, Key::Enter)
                                        || consume_key_if(row_ui, true, Modifiers::NONE, Key::Space));
                                if manual_resp.clicked() || manual_kb {
                                    manual_link_activated = true;
                                }
                            }
                        });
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
        meta.record(crate::FrameInspectNodeMeta {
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
            z_layer: popover_z,
            ellipsized: false,
            full_label: None,
            action_rank: None,
        });
    }

    if manual_link_activated && let Some(url) = active.manual_url.clone() {
        request_term_manual_link(ctx, url);
        ctx.data_mut(|d| d.remove::<ActiveTermPopover>(state_key));
        return;
    }

    if drill_up_activated {
        let detail = active.reference_detail.clone().unwrap_or_else(|| active.definition.clone());
        request_method_reference_drill_up(ctx, active.term, detail, active.manual_url);
        ctx.data_mut(|d| d.remove::<ActiveTermPopover>(state_key));
        return;
    }

    let focused_id = ctx.memory(|mem| mem.focused());
    let focused_inside = focused_id.is_some_and(|fid| Some(fid) == link_egui_id || Some(fid) == manual_link_egui_id);
    active.link_egui_id = link_egui_id;
    active.manual_link_egui_id = manual_link_egui_id;
    active.was_trigger_focused = focused_id == Some(active.trigger_egui_id);
    active.was_link_focused = focused_id.is_some() && focused_id == link_egui_id;
    active.was_manual_link_focused = focused_id.is_some() && focused_id == manual_link_egui_id;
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
    use crate::theme::UiThemeMode;

    #[test]
    fn non_occluding_popover_never_intersects_control_rect() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let safe = viewport.shrink(8.0);
        let cases = [
            // Normal mid-modal control -> opens cleanly beside/to the right of trigger
            Rect::from_min_size(Pos2::new(320.0, 260.0), Vec2::new(180.0, 24.0)),
            // Near bottom edge -> opens cleanly to the right (or flips above when right overflows)
            Rect::from_min_size(Pos2::new(320.0, 720.0), Vec2::new(180.0, 24.0)),
            // Near right edge -> falls back below while staying inside safe viewport
            Rect::from_min_size(Pos2::new(1080.0, 260.0), Vec2::new(160.0, 24.0)),
            // Near top edge -> opens cleanly to the right
            Rect::from_min_size(Pos2::new(120.0, 16.0), Vec2::new(180.0, 24.0)),
        ];
        for avoid in cases {
            let pos = compute_non_occluding_popover_pos(avoid, 280.0, 120.0, safe, 4.0);
            let pop = Rect::from_min_size(pos, Vec2::new(280.0, 120.0));
            assert!(!pop.intersects(avoid), "popover {pop:?} must never occlude control {avoid:?}");
            assert!(safe.contains_rect(pop), "popover {pop:?} must stay inside safe viewport {safe:?}");
        }
    }

    #[test]
    fn popover_prefers_right_of_trigger_and_never_covers_selected_radio() {
        let safe = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)).shrink(8.0);
        // Holm-Sidak in row 2 col 1, active selected BH FDR directly below in row 3 col 1.
        let holm_avoid = Rect::from_min_size(Pos2::new(270.0, 234.0), Vec2::new(250.0, 24.0));
        let bh_selected = Rect::from_min_size(Pos2::new(270.0, 262.0), Vec2::new(225.0, 24.0));
        let pos = compute_non_occluding_popover_pos_avoiding(holm_avoid, &[bh_selected], Some(320.0), 280.0, 120.0, safe, 4.0);
        let pop = Rect::from_min_size(pos, Vec2::new(280.0, 120.0));
        assert!(pop.left() >= holm_avoid.right(), "expected popover beside/to the right of trigger, got {pop:?}");
        assert!(!pop.intersects(holm_avoid), "popover must not occlude explained control");
        assert!(!pop.intersects(bh_selected), "popover must not occlude active selected radio {bh_selected:?}");

        // Narrower viewport where right placement overflows: drops cleanly below the entire card
        // instead of covering the selected radio directly below.
        let narrow_safe = Rect::from_min_size(Pos2::ZERO, Vec2::new(720.0, 800.0)).shrink(8.0);
        let pos_narrow = compute_non_occluding_popover_pos_avoiding(holm_avoid, &[bh_selected], Some(320.0), 280.0, 120.0, narrow_safe, 4.0);
        let pop_narrow = Rect::from_min_size(pos_narrow, Vec2::new(280.0, 120.0));
        assert!(pop_narrow.top() >= 320.0, "expected below-card fallback when right overflows, got {pop_narrow:?}");
        assert!(!pop_narrow.intersects(bh_selected), "below-card fallback must clear selected radio");
    }

    #[test]
    fn disabled_parent_dims_info_trigger_across_all_themes() {
        for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
            let tokens = Tokens::for_mode(mode);
            let (en_stroke, en_glyph) = term_trigger_resting_colors(&tokens, true);
            let (dis_stroke, dis_glyph) = term_trigger_resting_colors(&tokens, false);
            assert_ne!(en_stroke, dis_stroke, "{mode:?}: disabled row info stroke must dim compared to enabled row");
            assert_ne!(en_glyph, dis_glyph, "{mode:?}: disabled row info glyph must dim compared to enabled row");
        }
    }

    #[test]
    fn hover_bridge_covers_horizontal_and_vertical_corridors() {
        let anchor = Rect::from_min_size(Pos2::new(500.0, 234.0), Vec2::new(24.0, 24.0));
        let right_pop = Rect::from_min_size(Pos2::new(528.0, 234.0), Vec2::new(280.0, 120.0));
        assert!(pointer_in_hover_bridge(Pos2::new(526.0, 246.0), anchor, right_pop, 8.0));
        let below_pop = Rect::from_min_size(Pos2::new(270.0, 328.0), Vec2::new(280.0, 120.0));
        assert!(pointer_in_hover_bridge(Pos2::new(512.0, 290.0), anchor, below_pop, 8.0));
    }

    #[test]
    fn ctrl_tab_does_not_steal_focus_into_pinned_term_popover() {
        let ctx = Context::default();
        let tokens = Tokens::for_mode(UiThemeMode::Light);
        let trigger_id = Id::unique("term_def_trigger");
        let link_id = Id::unique("term_def_link");
        let state_key = Id::unique(ACTIVE_POPOVER_ID);

        let seed_active = |pass_nr: u64, was_trigger_focused: bool, was_link_focused: bool| ActiveTermPopover {
            trigger_widget_id: String::from("term.trigger"),
            trigger_egui_id: trigger_id,
            link_egui_id: Some(link_id),
            manual_link_egui_id: None,
            term: String::from("Holm-Sidak"),
            definition: String::from("Step-down multiple-comparisons correction."),
            reference_detail: None,
            manual_url: None,
            popover_z_layer: ZLayer::ModalDropdown,
            show_method_ref_link: true,
            locale: "en",
            anchor_rect: Rect::from_min_size(Pos2::new(300.0, 200.0), Vec2::new(20.0, 20.0)),
            control_rect: Rect::from_min_size(Pos2::new(120.0, 200.0), Vec2::new(176.0, 20.0)),
            pinned: true,
            opened_pass: 0,
            last_seen_pass: pass_nr,
            last_popover_rect: None,
            was_trigger_focused,
            was_link_focused,
            was_manual_link_focused: false,
        };

        // Ctrl+Tab with trigger focused must NOT move focus to the popover link.
        let mut ctrl_tab = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0))),
            events: vec![egui::Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::CTRL }],
            ..Default::default()
        };
        let mut out1 = ctx.run_ui(ctrl_tab.take(), |ui| {
            let ctx = ui.ctx();
            ctx.memory_mut(|m| m.request_focus(trigger_id));
            let pass_nr = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| d.insert_temp(state_key, seed_active(pass_nr, true, false)));
            let mut meta = FrameInspectMeta::default();
            render_active_term_definition_popover(ctx, &tokens, &mut meta);
        });
        out1.textures_delta.clear();
        assert_eq!(ctx.memory(|m| m.focused()), Some(trigger_id), "Ctrl+Tab must not jump focus to popover link");

        // Plain Tab with trigger focused DOES move focus to the popover link.
        let mut plain_tab = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0))),
            events: vec![egui::Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            ..Default::default()
        };
        let mut out2 = ctx.run_ui(plain_tab.take(), |ui| {
            let ctx = ui.ctx();
            let pass_nr = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| d.insert_temp(state_key, seed_active(pass_nr, true, false)));
            let mut meta = FrameInspectMeta::default();
            render_active_term_definition_popover(ctx, &tokens, &mut meta);
        });
        out2.textures_delta.clear();
        assert_eq!(ctx.memory(|m| m.focused()), Some(link_id), "plain Tab must jump focus to popover link");
    }

    #[test]
    fn with_manual_url_renders_guide_link_and_dispatches_request() {
        let url = "https://curvebook.org/manual/latest/analyses/column.html#analysis-one-way-anova";
        let spec = TermDefinitionSpec::new("Welch's ANOVA", "Variance-weighted ANOVA.").with_reference_detail("Welch (1951).").with_manual_url(url);
        assert_eq!(spec.manual_url, Some(url));
        assert_eq!(TermDefinitionSpec::new("Plain", "No manual URL.").manual_url, None);

        let ctx = Context::default();
        let tokens = Tokens::for_mode(UiThemeMode::Light);
        let state_key = Id::unique(ACTIVE_POPOVER_ID);
        let trigger_id = Id::unique("manual_link_trigger");

        let mut meta_with_url = FrameInspectMeta::new();
        meta_with_url.viewport_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0));
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 768.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw.take(), |ui| {
            let ctx = ui.ctx();
            let pass_nr = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| {
                d.insert_temp(
                    state_key,
                    ActiveTermPopover {
                        trigger_widget_id: String::from("term.welch"),
                        trigger_egui_id: trigger_id,
                        link_egui_id: None,
                        manual_link_egui_id: None,
                        term: String::from(spec.term),
                        definition: String::from(spec.definition),
                        reference_detail: spec.reference_detail.map(str::to_owned),
                        manual_url: spec.manual_url.map(str::to_owned),
                        popover_z_layer: ZLayer::ModalDropdown,
                        show_method_ref_link: true,
                        locale: "en",
                        anchor_rect: Rect::from_min_size(Pos2::new(300.0, 200.0), Vec2::new(24.0, 24.0)),
                        control_rect: Rect::from_min_size(Pos2::new(120.0, 200.0), Vec2::new(176.0, 24.0)),
                        pinned: true,
                        opened_pass: 0,
                        last_seen_pass: pass_nr,
                        last_popover_rect: None,
                        was_trigger_focused: false,
                        was_link_focused: false,
                        was_manual_link_focused: false,
                    },
                );
            });
            render_active_term_definition_popover(ctx, &tokens, &mut meta_with_url);
        });
        out.textures_delta.clear();
        let manual_entry = meta_with_url.find_by_widget_id(TERM_DEF_MANUAL_LINK_WIDGET_ID);
        assert!(manual_entry.is_some(), "popover with manual_url must render {TERM_DEF_MANUAL_LINK_WIDGET_ID}");
        assert!(manual_entry.is_some_and(|e| e.label.contains("Read full guide")), "manual link label must show Read full guide");

        // Request and take once; subsequent take returns None.
        assert_eq!(take_term_manual_link_request(&ctx), None);
        request_term_manual_link(&ctx, String::from(url));
        assert_eq!(take_term_manual_link_request(&ctx).as_deref(), Some(url));
        assert_eq!(take_term_manual_link_request(&ctx), None);
    }
}
