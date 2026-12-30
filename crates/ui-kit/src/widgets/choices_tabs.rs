//! Choice rows, segmented controls, and underline tab bars.

use super::{
    ControlTooltipSpec, CornerRadius, FontId, FrameInspectEntryInput, FrameInspectMeta, Pos2, Rect, Role, Sense, Stroke, StrokeKind,
    TermDefinitionSpec, TermTriggerSpec, Tokens, TooltipMode, TooltipSpec, Ui, Value, Vec2, WidgetInfo, ZLayer, centered_singleline_text_y,
    elided_galley, json, nested_corner_radius, paint_focus_ring_snapped, paint_hline_snapped, paint_rect_snapped, record_visible_viewport,
    show_domain_help_tooltip, show_resolved_tooltip, show_tooltip_for_control, snap_px, snap_rect_px, snap_stroke_px, term_definition_trigger,
};

/// Configuration for [`choice_row`] (checkbox or radio button with elided label).
pub struct ChoiceRowSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub checked: bool,
    pub is_radio: bool,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub font_size: f32,
    pub row_height: f32,
    pub z_layer: ZLayer,
    pub value: Value,
    pub tooltip_mode: TooltipMode,
}

impl<'a> ChoiceRowSpec<'a> {
    /// Render this choice row as an indeterminate (mixed / partial) checkbox (`—`).
    pub fn show_indeterminate(self, ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta) -> bool {
        choice_row_inner(ui, tokens, meta, self, None, None, true)
    }
}

/// Render a token-styled checkbox or radio choice row with elided label, AccessKit metadata, and `FrameInspectMeta`.
pub fn choice_row(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: ChoiceRowSpec<'_>) -> bool {
    choice_row_with_definition(ui, tokens, meta, spec, None, None)
}

/// Render a token-styled checkbox or radio choice row with an optional concise hover-help tooltip.
pub fn choice_row_with_tooltip(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: ChoiceRowSpec<'_>, custom_tip: Option<&str>) -> bool {
    choice_row_with_definition(ui, tokens, meta, spec, custom_tip, None)
}

/// Render a token-styled checkbox or radio choice row with an optional concise hover tooltip and an
/// optional in-situ statistical term definition visual scent + popover trigger (`DP5`, `I5.10`).
pub fn choice_row_with_definition(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: ChoiceRowSpec<'_>,
    custom_tip: Option<&str>,
    term_def: Option<TermDefinitionSpec<'_>>,
) -> bool {
    choice_row_inner(ui, tokens, meta, spec, custom_tip, term_def, false)
}

fn choice_row_inner(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: ChoiceRowSpec<'_>,
    custom_tip: Option<&str>,
    term_def: Option<TermDefinitionSpec<'_>>,
    indeterminate: bool,
) -> bool {
    let row_height = spec.row_height.max(tokens.metrics.min_hit_target_pt);
    let avail_w = ui.available_width().max(48.0);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    let row_bot = row_top + row_height;
    if row_top > vis_clip.bottom() || row_bot < vis_clip.top() {
        ui.allocate_space(Vec2::new(0.0, row_height));
        return false;
    }

    let scent_w = if term_def.is_some() { tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs } else { 0.0 };
    let fg = if spec.enabled { tokens.text_primary } else { tokens.text_disabled };
    let indicator_size = 15.0_f32;
    let lead_w = 24.0_f32;
    let (galley, ellipsized) =
        elided_galley(ui.painter(), spec.label, FontId::proportional(spec.font_size), fg, (avail_w - lead_w - scent_w).max(16.0), false);
    let row_w = (lead_w + galley.size().x).min((avail_w - scent_w).max(lead_w + 16.0));

    let paint_control = |target_ui: &mut Ui, meta: &mut FrameInspectMeta| -> (Rect, bool) {
        let (rect, resp) = target_ui.allocate_exact_size(Vec2::new(row_w, row_height), if spec.enabled { Sense::click() } else { Sense::hover() });
        let resp = if spec.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
        let ppp = target_ui.painter().pixels_per_point();
        let bx =
            snap_rect_px(Rect::from_min_size(Pos2::new(rect.left() + 1.0, rect.center().y - indicator_size * 0.5), Vec2::splat(indicator_size)), ppp);
        let hovered = spec.enabled && resp.hovered();
        let pressed = spec.enabled && resp.is_pointer_button_down_on();
        let active = spec.checked || (!spec.is_radio && indeterminate);
        let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);

        let fill = if !spec.enabled {
            tokens.surface_recessed
        } else if active && pressed {
            tokens.accent_pressed
        } else if active && hovered {
            tokens.accent_hover
        } else if active {
            tokens.accent_strong
        } else if pressed {
            tokens.pressed_bg
        } else if hovered {
            tokens.hover_bg
        } else {
            tokens.input_bg
        };
        let border = if !spec.enabled {
            tokens.disabled_control_border()
        } else if active && (hovered || pressed) {
            tokens.accent_hover
        } else if active {
            tokens.accent
        } else if hovered || pressed {
            if is_hc { tokens.text_primary } else { tokens.hover_border }
        } else {
            tokens.input_border
        };

        if spec.is_radio {
            let c = Pos2::new(snap_px(bx.center().x, ppp), snap_px(bx.center().y, ppp));
            // V6.8 round overshoot: 16 pt radio circle paired with 15 pt checkbox square.
            let r = 8.0_f32;
            target_ui.painter().circle(c, r, fill, Stroke::new(snap_stroke_px(tokens.metrics.stroke_thin_pt, ppp), border));
            if spec.checked {
                target_ui.painter().circle_filled(c, 3.0, if spec.enabled { tokens.on_accent } else { tokens.text_disabled });
            }
            if spec.enabled && resp.has_focus() {
                target_ui.painter().circle_stroke(c, r + 2.5, Stroke::new(snap_stroke_px(tokens.metrics.stroke_focus_pt, ppp), tokens.focus_ring));
            }
        } else {
            let radius = CornerRadius::same(tokens.metrics.radius_sm);
            paint_rect_snapped(target_ui.painter(), bx, radius, fill, Stroke::new(tokens.metrics.stroke_thin_pt, border), StrokeKind::Inside);
            if spec.checked {
                let ck = if spec.enabled { tokens.on_accent } else { tokens.text_disabled };
                let p0 = Pos2::new(bx.left() + 3.5, bx.center().y + 0.25);
                let p1 = Pos2::new(bx.center().x - 1.0, bx.bottom() - 3.75);
                let p2 = Pos2::new(bx.right() - 3.25, bx.top() + 3.75);
                target_ui.painter().line_segment([p0, p1], Stroke::new(1.75, ck));
                target_ui.painter().line_segment([p1, p2], Stroke::new(1.75, ck));
            } else if indeterminate {
                let dash = if spec.enabled { tokens.on_accent } else { tokens.text_disabled };
                paint_hline_snapped(target_ui.painter(), bx.left() + 3.5, bx.right() - 3.5, bx.center().y, Stroke::new(1.75, dash));
            }
            if spec.enabled && resp.has_focus() {
                paint_focus_ring_snapped(target_ui.painter(), bx.expand(2.0), CornerRadius::same(tokens.metrics.radius_sm.saturating_add(2)), tokens);
            }
        }

        let text_x = bx.right() + tokens.metrics.space_md;
        let text_rect = Rect::from_min_max(Pos2::new(text_x, rect.top()), rect.max);
        let text_y = centered_singleline_text_y(target_ui.painter(), rect, &galley);
        let text_painter = target_ui.painter().with_clip_rect(text_rect.intersect(target_ui.clip_rect()));
        text_painter.galley(Pos2::new(text_x, text_y), galley, fg);

        let ak_role = if spec.is_radio { Role::RadioButton } else { Role::CheckBox };
        let ak_name = spec.label.to_owned();
        let enabled = spec.enabled;
        let checked = spec.checked;
        resp.widget_info(move || {
            if !spec.is_radio && indeterminate {
                WidgetInfo::labeled(ak_role, enabled, ak_name.clone())
            } else {
                WidgetInfo::selected(ak_role, enabled, checked, ak_name.clone())
            }
        });
        if !spec.enabled
            && let Some(reason) = spec.disabled_reason.map(str::trim).filter(|s| !s.is_empty())
        {
            target_ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(reason.to_owned()));
        }

        let effective_tip = custom_tip.or_else(|| term_def.map(|d| d.definition));
        let resp = show_domain_help_tooltip(
            tokens,
            resp,
            ControlTooltipSpec {
                enabled: spec.enabled,
                disabled_reason: spec.disabled_reason,
                ellipsized,
                label: spec.label,
                custom_tip: effective_tip,
                mode: spec.tooltip_mode,
            },
        );

        record_visible_viewport(
            target_ui,
            meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: if spec.is_radio { "radio" } else { "checkbox" },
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
        let enter_only_on_checkbox = !spec.is_radio
            && resp.has_focus()
            && !resp.clicked_by(egui::PointerButton::Primary)
            && target_ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.key_pressed(egui::Key::Space));
        if spec.enabled && resp.has_focus() && (!spec.is_radio || spec.checked) {
            super::mark_modal_enter_passthrough_focus(target_ui.ctx(), resp.id);
        }
        (rect, spec.enabled && resp.clicked() && !enter_only_on_checkbox)
    };

    if let Some(def) = term_def {
        let mut clicked = false;
        let trigger_wid = format!("{}.info", spec.widget_id);
        ui.horizontal(|row_ui| {
            row_ui.spacing_mut().item_spacing.x = tokens.metrics.space_xxs;
            let (ctrl_rect, hit) = paint_control(row_ui, meta);
            clicked = hit;
            let _ = term_definition_trigger(
                row_ui,
                tokens,
                meta,
                TermTriggerSpec { widget_id: &trigger_wid, control_rect: ctrl_rect, def, parent_enabled: spec.enabled, z_layer: spec.z_layer },
            );
        });
        clicked
    } else {
        paint_control(ui, meta).1
    }
}

/// Maximum short options permitted on a single-line [`segmented_control`] (`V7.4`).
pub const MAX_SEGMENTED_OPTIONS: usize = 4;

/// Configuration for [`segmented_control`] (`docs/design-language.md` §7).
pub struct SegmentedOption<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
    pub value: Option<Value>,
    pub disabled_reason: Option<&'a str>,
}

/// Render an equal-width segmented control on a shared `surface_recessed` track with `FrameInspectMeta` recording.
///
/// Enforces `V7.4` (`<= 4` short options on one line; falls back to a vertical radio stack when
/// given more than 4 options) and exposes per-segment `disabled_reason` via tooltip,
/// `FrameInspectMeta`, and AccessKit description (`I5.9`).
pub fn segmented_control(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    options: &[SegmentedOption<'_>],
    selected: usize,
    enabled: bool,
    z_layer: ZLayer,
) -> Option<usize> {
    segmented_control_with_rects(ui, tokens, meta, options, selected, enabled, z_layer).0
}

/// [`segmented_control`] that also returns each segment's rectangle, for callers that align
/// companion widgets under individual segments.
///
/// The list is empty when no segment track was laid out: no options, the vertical fallback for more
/// than 4 options, or a row scrolled out of view.
pub fn segmented_control_with_rects(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    options: &[SegmentedOption<'_>],
    selected: usize,
    enabled: bool,
    z_layer: ZLayer,
) -> (Option<usize>, Vec<Rect>) {
    if options.is_empty() {
        return (None, Vec::new());
    }
    let m = tokens.metrics;
    let tooltip_mode = if z_layer == ZLayer::ModalDialog { TooltipMode::ModalAlwaysOpen } else { TooltipMode::Standard };
    if options.len() > MAX_SEGMENTED_OPTIONS {
        let mut clicked = None;
        for (idx, opt) in options.iter().enumerate() {
            let opt_reason = opt.disabled_reason.map(str::trim).filter(|s| !s.is_empty());
            let seg_enabled = enabled && opt_reason.is_none();
            let is_sel = idx == selected;
            let hit = choice_row_with_tooltip(
                ui,
                tokens,
                meta,
                ChoiceRowSpec {
                    widget_id: opt.widget_id,
                    label: opt.label,
                    checked: is_sel,
                    is_radio: true,
                    enabled: seg_enabled,
                    disabled_reason: (!seg_enabled).then_some(opt_reason).flatten(),
                    font_size: m.font_ui_body_pt,
                    row_height: m.min_hit_target_pt,
                    z_layer,
                    value: opt.value.clone().unwrap_or_else(|| json!({ "selected": is_sel })),
                    tooltip_mode,
                },
                opt.tooltip,
            );
            if hit && !is_sel {
                clicked = Some(idx);
            }
        }
        return (clicked, Vec::new());
    }
    let count = options.len();
    let total_w = ui.available_width().max(m.min_hit_target_pt * (count as f32) + m.space_xs);
    let track_h = m.min_hit_target_pt + m.space_xs;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + track_h <= vis_clip.top() {
        ui.allocate_space(Vec2::new(total_w, track_h));
        return (None, Vec::new());
    }
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, track_h), Sense::hover());
    let track_r = CornerRadius::same(m.radius_md);
    let track_stroke =
        if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { Stroke::new(m.stroke_thin_pt, tokens.border) } else { Stroke::NONE };
    paint_rect_snapped(ui.painter(), track_rect, track_r, tokens.surface_recessed, track_stroke, StrokeKind::Inside);
    let inner = track_rect.shrink(m.space_xxs);
    let eq_seg_w = (inner.width() / (count as f32)).max(m.min_hit_target_pt);
    let seg_pad = m.space_sm;
    let body_font = FontId::proportional(m.font_ui_body_pt);
    let measure_nat = |font: &FontId| -> Vec<f32> {
        options
            .iter()
            .map(|opt| {
                let text_w = ui.painter().layout_no_wrap(opt.label.to_owned(), font.clone(), tokens.text_primary).size().x;
                (text_w + seg_pad).max(m.min_hit_target_pt)
            })
            .collect()
    };
    let nat_body = measure_nat(&body_font);
    let max_nat_body = nat_body.iter().copied().fold(0.0_f32, f32::max);
    let sum_nat_body: f32 = nat_body.iter().sum();
    let (label_font, seg_widths) = if max_nat_body <= eq_seg_w {
        (body_font, vec![eq_seg_w; count])
    } else {
        let small_font = FontId::proportional(m.font_ui_small_pt);
        let nat_small = measure_nat(&small_font);
        let max_nat_small = nat_small.iter().copied().fold(0.0_f32, f32::max);
        let sum_nat_small: f32 = nat_small.iter().sum();
        if max_nat_small <= eq_seg_w {
            (small_font, vec![eq_seg_w; count])
        } else if sum_nat_body <= inner.width() {
            let extra = (inner.width() - sum_nat_body) / (count as f32);
            (body_font, nat_body.iter().map(|&w| w + extra).collect())
        } else if sum_nat_small <= inner.width() {
            let extra = (inner.width() - sum_nat_small) / (count as f32);
            (small_font, nat_small.iter().map(|&w| w + extra).collect())
        } else {
            (small_font, vec![eq_seg_w; count])
        }
    };
    let ppp = ui.painter().pixels_per_point();
    let seg_r = nested_corner_radius(m.radius_md, m.space_xxs, tokens);
    let mut clicked = None;
    let mut focus_targets: Vec<(egui::Id, bool)> = Vec::with_capacity(count);
    let mut seg_rects: Vec<Rect> = Vec::with_capacity(count);
    let mut cursor_x = inner.left();
    for (idx, opt) in options.iter().enumerate() {
        let opt_reason = opt.disabled_reason.map(str::trim).filter(|s| !s.is_empty());
        let seg_enabled = enabled && opt_reason.is_none();
        let disabled_reason = (!seg_enabled).then_some(opt_reason).flatten();
        let Some(&seg_w) = seg_widths.get(idx) else {
            continue;
        };
        let seg_right = if idx + 1 == count { inner.right().max(cursor_x + seg_w) } else { cursor_x + seg_w };
        let seg_rect = Rect::from_min_max(Pos2::new(cursor_x, inner.top()), Pos2::new(seg_right, inner.bottom()));
        cursor_x = seg_right;
        seg_rects.push(seg_rect);
        let mut resp = ui.interact(
            seg_rect,
            ui.make_persistent_id(("egui_shell.seg", opt.widget_id)),
            if seg_enabled { Sense::click() } else { Sense::hover() },
        );
        focus_targets.push((resp.id, seg_enabled));
        let is_sel = idx == selected;
        resp = if seg_enabled && !is_sel {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            resp.on_hover_cursor(egui::CursorIcon::Default)
        };
        if is_sel {
            let border_col = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.accent } else { tokens.card_edge };
            paint_rect_snapped(ui.painter(), seg_rect, seg_r, tokens.surface_card, Stroke::new(m.stroke_thin_pt, border_col), StrokeKind::Inside);
        } else if seg_enabled && resp.is_pointer_button_down_on() {
            paint_rect_snapped(ui.painter(), seg_rect, seg_r, tokens.pressed_bg, Stroke::NONE, StrokeKind::Inside);
        } else if seg_enabled && resp.hovered() {
            paint_rect_snapped(ui.painter(), seg_rect, seg_r, tokens.hover_bg, Stroke::NONE, StrokeKind::Inside);
        }
        if seg_enabled && resp.has_focus() {
            paint_focus_ring_snapped(ui.painter(), seg_rect, seg_r, tokens);
            if is_sel {
                super::mark_modal_enter_passthrough_focus(ui.ctx(), resp.id);
            }
        }
        let fg = if !seg_enabled {
            tokens.text_disabled
        } else if is_sel {
            tokens.text_strong
        } else {
            tokens.text_primary
        };
        let snapped_seg = snap_rect_px(seg_rect, ppp);
        let (galley, ellipsized) = elided_galley(ui.painter(), opt.label, label_font.clone(), fg, (snapped_seg.width() - seg_pad).max(8.0), false);
        let text_x = snap_px(snapped_seg.center().x - galley.size().x * 0.5, ppp);
        let text_y = centered_singleline_text_y(ui.painter(), snapped_seg, &galley);
        ui.painter().with_clip_rect(snapped_seg.shrink(m.space_xxs).intersect(ui.clip_rect())).galley(Pos2::new(text_x, text_y), galley, fg);
        let a11y_label = opt.label.to_owned();
        resp.widget_info(move || WidgetInfo::selected(Role::RadioButton, seg_enabled, is_sel, a11y_label.clone()));
        if !seg_enabled && let Some(reason) = disabled_reason {
            ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(reason.to_owned()));
        }
        resp = show_resolved_tooltip(
            tokens,
            resp,
            ControlTooltipSpec { enabled: seg_enabled, disabled_reason, ellipsized, label: opt.label, custom_tip: opt.tooltip, mode: tooltip_mode },
        );
        record_visible_viewport(
            ui,
            meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: opt.widget_id,
                role: "radio",
                label: opt.label,
                command_id: None,
                value: opt.value.clone().or_else(|| Some(json!({ "selected": is_sel }))),
                enabled: seg_enabled,
                disabled_reason,
                z_layer,
                ellipsized,
                full_label: ellipsized.then_some(opt.label),
            },
        );
        if seg_enabled && !is_sel && resp.clicked() {
            clicked = Some(idx);
        }
    }
    if clicked.is_none()
        && let Some(next_idx) = handle_horizontal_apg_nav(ui, &focus_targets)
        && next_idx != selected
    {
        clicked = Some(next_idx);
    }
    (clicked, seg_rects)
}

/// Shared WAI-ARIA APG horizontal arrow / `Home` / `End` keyboard navigation helper for
/// `radiogroup` ([`segmented_control`]) and `tablist` ([`underline_tab_bar`]) (`I2`).
fn handle_horizontal_apg_nav(ui: &Ui, targets: &[(egui::Id, bool)]) -> Option<usize> {
    let ctx = ui.ctx();
    let focused_idx = ctx.memory(|mem| targets.iter().position(|(id, enabled)| *enabled && mem.has_focus(*id)))?;
    if let Some(&(focused_id, true)) = targets.get(focused_idx) {
        ctx.memory_mut(|mem| {
            mem.set_focus_lock_filter(focused_id, egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: false, escape: false });
        });
    }
    let step_enabled = |start: usize, step: isize| -> Option<usize> {
        let len = targets.len();
        let mut cur = start as isize;
        for _ in 0..len {
            cur = (cur + step).rem_euclid(len as isize);
            let idx = cur as usize;
            if targets.get(idx).is_some_and(|(_, en)| *en) {
                return Some(idx);
            }
        }
        None
    };

    let target_idx = if super::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::ArrowRight) {
        step_enabled(focused_idx, 1)
    } else if super::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::ArrowLeft) {
        step_enabled(focused_idx, -1)
    } else if super::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Home) {
        targets.iter().position(|(_, en)| *en)
    } else if super::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::End) {
        targets.iter().rposition(|(_, en)| *en)
    } else {
        None
    };

    if let Some(idx) = target_idx
        && let Some(&(id, true)) = targets.get(idx)
    {
        ctx.memory_mut(|mem| mem.request_focus(id));
        ctx.request_repaint();
        return Some(idx);
    }
    None
}

/// Specification for one tab inside [`underline_tab_bar`].
pub struct UnderlineTabSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
}

/// Specification for one tab inside [`modal_underline_tab_bar`].
pub struct ModalUnderlineTabSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
}

impl<'a> ModalUnderlineTabSpec<'a> {
    /// Construct an enabled modal underline tab with no tooltip or disabled reason.
    #[must_use]
    pub const fn new(widget_id: &'a str, label: &'a str) -> Self {
        Self { widget_id, label, tooltip: None, enabled: true, disabled_reason: None }
    }
}

struct UnderlineTabItem<'a> {
    widget_id: &'a str,
    label: &'a str,
    tooltip: Option<&'a str>,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

struct UnderlineTabBarStyle {
    z_layer: ZLayer,
    draw_bottom_hairline: bool,
    tooltip_mode: TooltipMode,
}

/// Render borderless full-word underline panel tabs with a `2 pt` bottom accent indicator (`R20.2` / `R20.4`).
pub fn underline_tab_bar(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    tabs: &[UnderlineTabSpec<'_>],
    current: usize,
    z_layer: ZLayer,
) -> Option<usize> {
    underline_tab_bar_with_enabled(ui, tokens, meta, tabs, current, ui.is_enabled(), z_layer)
}

/// Render borderless full-word underline panel tabs with explicit modal-occlusion enablement so
/// occluded studio/inspector tabs always expose `"modal dialog is active"` to AccessKit (`I5.9`, `I9.3`).
pub fn underline_tab_bar_with_enabled(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    tabs: &[UnderlineTabSpec<'_>],
    current: usize,
    enabled: bool,
    z_layer: ZLayer,
) -> Option<usize> {
    let eff_enabled = enabled && ui.is_enabled();
    let disabled_reason = (!eff_enabled).then_some("modal dialog is active");
    let items: Vec<UnderlineTabItem<'_>> = tabs
        .iter()
        .map(|tab| UnderlineTabItem { widget_id: tab.widget_id, label: tab.label, tooltip: tab.tooltip, enabled: eff_enabled, disabled_reason })
        .collect();
    underline_tab_bar_inner(
        ui,
        tokens,
        meta,
        &items,
        current,
        UnderlineTabBarStyle { z_layer, draw_bottom_hairline: false, tooltip_mode: TooltipMode::Standard },
    )
}

/// Render borderless full-word underline modal tabs with a `2 pt` bottom accent indicator,
/// a `1 pt` `tokens.divider` bottom hairline, and per-tab enablement/disabled-reason tooltips.
pub fn modal_underline_tab_bar(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    tabs: &[ModalUnderlineTabSpec<'_>],
    current: usize,
    z_layer: ZLayer,
) -> Option<usize> {
    let items: Vec<UnderlineTabItem<'_>> = tabs
        .iter()
        .map(|tab| UnderlineTabItem {
            widget_id: tab.widget_id,
            label: tab.label,
            tooltip: tab.tooltip,
            enabled: tab.enabled,
            disabled_reason: tab.disabled_reason,
        })
        .collect();
    underline_tab_bar_inner(
        ui,
        tokens,
        meta,
        &items,
        current,
        UnderlineTabBarStyle { z_layer, draw_bottom_hairline: true, tooltip_mode: TooltipMode::ModalAlwaysOpen },
    )
}

fn underline_tab_bar_inner(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    tabs: &[UnderlineTabItem<'_>],
    current: usize,
    style: UnderlineTabBarStyle,
) -> Option<usize> {
    let UnderlineTabBarStyle { z_layer, draw_bottom_hairline, tooltip_mode } = style;
    if tabs.is_empty() {
        return None;
    }
    let m = tokens.metrics;
    let mut clicked = None;
    let avail_w = ui.available_width().max(m.min_hit_target_pt);
    let tab_h = if draw_bottom_hairline { m.min_hit_target_pt } else { m.min_toolbar_target_pt };
    let gap = m.space_md;
    let total_gaps = gap * (tabs.len().saturating_sub(1) as f32);
    let measured: Vec<f32> = tabs
        .iter()
        .map(|tab| {
            let g = ui.painter().layout_no_wrap(tab.label.to_owned(), FontId::proportional(m.font_ui_body_pt), tokens.text_primary);
            (g.size().x + m.space_xs).max(m.min_hit_target_pt)
        })
        .collect();
    let sum_w: f32 = measured.iter().sum::<f32>() + total_gaps;
    let compact = sum_w > avail_w;
    let font_pt = if compact { m.font_ui_small_pt } else { m.font_ui_body_pt };
    let used_gap = if compact { m.space_xs } else { gap };

    // Measure actual widths at `font_pt` and partition into rows strictly bounded by `avail_w`
    // so long localized tab labels wrap cleanly without widening the parent dock (`R10.55`).
    let tab_widths: Vec<f32> = tabs
        .iter()
        .map(|tab| {
            let g = ui.painter().layout_no_wrap(tab.label.to_owned(), FontId::proportional(font_pt), tokens.text_primary);
            (g.size().x + m.space_xs).max(m.min_hit_target_pt).min(avail_w)
        })
        .collect();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut cur_row: Vec<usize> = Vec::new();
    let mut cur_w = 0.0_f32;
    for (idx, &w) in tab_widths.iter().enumerate() {
        let next_w = if cur_row.is_empty() { w } else { cur_w + used_gap + w };
        if !cur_row.is_empty() && next_w > avail_w {
            rows.push(std::mem::take(&mut cur_row));
            cur_w = w;
            cur_row.push(idx);
        } else {
            cur_w = next_w;
            cur_row.push(idx);
        }
    }
    if !cur_row.is_empty() {
        rows.push(cur_row);
    }

    let mut focus_targets: Vec<(egui::Id, bool)> = vec![(egui::Id::NULL, false); tabs.len()];
    for row in rows {
        if draw_bottom_hairline {
            let row_min = ui.cursor().min;
            paint_hline_snapped(
                ui.painter(),
                row_min.x,
                row_min.x + avail_w,
                row_min.y + tab_h - m.stroke_thin_pt * 0.5,
                Stroke::new(m.stroke_thin_pt, tokens.divider),
            );
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = used_gap;
            for idx in row {
                let (Some(tab), Some(&w)) = (tabs.get(idx), tab_widths.get(idx)) else {
                    continue;
                };
                let tab_enabled = tab.enabled && ui.is_enabled();
                let tab_disabled_reason = if tab_enabled { None } else { tab.disabled_reason.or(Some("modal dialog is active")) };
                let sel = idx == current;
                let sense = if tab_enabled { Sense::click() } else { Sense::hover() };
                let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, tab_h), sense);
                if let Some(slot) = focus_targets.get_mut(idx) {
                    *slot = (resp.id, tab_enabled);
                }
                resp = if tab_enabled && !sel {
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                } else {
                    resp.on_hover_cursor(egui::CursorIcon::Default)
                };
                let fg = if !tab_enabled {
                    tokens.text_disabled
                } else if sel || resp.hovered() {
                    tokens.text_strong
                } else {
                    tokens.text_muted
                };
                if tab_enabled && !sel && resp.is_pointer_button_down_on() {
                    paint_rect_snapped(
                        ui.painter(),
                        rect.shrink(m.space_xxs),
                        CornerRadius::same(m.radius_sm),
                        tokens.pressed_bg,
                        Stroke::NONE,
                        StrokeKind::Inside,
                    );
                } else if tab_enabled && !sel && resp.hovered() {
                    paint_rect_snapped(
                        ui.painter(),
                        rect.shrink(m.space_xxs),
                        CornerRadius::same(m.radius_sm),
                        tokens.hover_bg,
                        Stroke::NONE,
                        StrokeKind::Inside,
                    );
                }
                let text_budget = (w - m.space_xs).max(m.space_md);
                let (galley, ellipsized) = elided_galley(ui.painter(), tab.label, FontId::proportional(font_pt), fg, text_budget, false);
                let text_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.bottom() - m.stroke_focus_pt));
                let text_x = snap_px(rect.center().x - galley.size().x * 0.5, ui.painter().pixels_per_point());
                let text_y = centered_singleline_text_y(ui.painter(), text_rect, &galley);
                ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(Pos2::new(text_x, text_y), galley, fg);
                if sel && tab_enabled {
                    let bar_rect = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - m.stroke_focus_pt), rect.right_bottom());
                    paint_rect_snapped(ui.painter(), bar_rect, CornerRadius::ZERO, tokens.accent, Stroke::NONE, StrokeKind::Inside);
                }
                if tab_enabled && resp.has_focus() {
                    paint_focus_ring_snapped(ui.painter(), rect, CornerRadius::same(m.radius_sm), tokens);
                    if sel && z_layer == ZLayer::ModalDialog {
                        super::mark_modal_enter_passthrough_focus(ui.ctx(), resp.id);
                    }
                }
                let a11y_label = tab.label.to_owned();
                let a11y_enabled = tab_enabled;
                resp.widget_info(move || WidgetInfo::selected(Role::Tab, a11y_enabled, sel, a11y_label.clone()));
                if !tab_enabled && let Some(reason) = tab_disabled_reason.map(str::trim).filter(|s| !s.is_empty()) {
                    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(reason.to_owned()));
                }
                if !tab_enabled || draw_bottom_hairline {
                    resp = show_resolved_tooltip(
                        tokens,
                        resp,
                        ControlTooltipSpec {
                            enabled: tab_enabled,
                            disabled_reason: tab_disabled_reason,
                            ellipsized,
                            label: tab.label,
                            custom_tip: tab.tooltip,
                            mode: tooltip_mode,
                        },
                    );
                } else if let Some(tip) = tab.tooltip {
                    resp = show_tooltip_for_control(&resp, tokens, tab.label, ellipsized, TooltipSpec::new(tab.label).with_summary(tip));
                } else if ellipsized {
                    resp = show_tooltip_for_control(&resp, tokens, tab.label, true, TooltipSpec::new(tab.label));
                }
                record_visible_viewport(
                    ui,
                    meta,
                    &resp,
                    FrameInspectEntryInput {
                        widget_id: tab.widget_id,
                        role: "tab",
                        label: tab.label,
                        command_id: None,
                        value: Some(json!({ "selected": sel })),
                        enabled: tab_enabled,
                        disabled_reason: tab_disabled_reason,
                        z_layer,
                        ellipsized,
                        full_label: ellipsized.then_some(tab.label),
                    },
                );
                if tab_enabled && resp.clicked() {
                    clicked = Some(idx);
                }
            }
        });
    }
    if clicked.is_none()
        && let Some(next_idx) = handle_horizontal_apg_nav(ui, &focus_targets)
        && next_idx != current
    {
        clicked = Some(next_idx);
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::UiThemeMode;

    #[test]
    fn offscreen_choice_row_culls_before_text_layout_and_reserves_height() {
        let ctx = egui::Context::default();
        let tokens = Tokens::for_mode(UiThemeMode::Light);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 200.0))), ..Default::default() };
        let mut meta = FrameInspectMeta { viewport_rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 40.0)), ..Default::default() };
        let mut delta_y = 0.0_f32;
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            ui.add_space(100.0);
            let before_y = ui.cursor().top();
            let clicked = choice_row(
                ui,
                &tokens,
                &mut meta,
                ChoiceRowSpec {
                    widget_id: "tabs.offscreen",
                    label: "Offscreen choice label that should not shape",
                    checked: false,
                    is_radio: false,
                    enabled: true,
                    disabled_reason: None,
                    font_size: tokens.metrics.font_ui_body_pt,
                    row_height: 28.0,
                    z_layer: ZLayer::Workspace,
                    value: json!(false),
                    tooltip_mode: TooltipMode::Standard,
                },
            );
            assert!(!clicked);
            delta_y = ui.cursor().top() - before_y;
        });
        out.textures_delta.clear();
        assert!(delta_y >= 28.0, "offscreen choice_row must reserve row height, got {delta_y}");
        assert!(meta.entries.is_empty(), "offscreen choice_row must not record visible inspect entry");
        // CB-1563: culling must skip painting/shaping text shapes completely when offscreen.
        let has_text_shape = out.shapes.iter().any(|cs| matches!(cs.shape, egui::Shape::Text(_)));
        assert!(!has_text_shape, "offscreen choice_row must cull before painting any text galley");

        // Contrast with an onscreen choice_row, which must paint text and record inspect metadata.
        let mut onscreen_meta = FrameInspectMeta { viewport_rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 200.0)), ..Default::default() };
        let mut onscreen_out = ctx.run_ui(raw, |ui| {
            let _ = choice_row(
                ui,
                &tokens,
                &mut onscreen_meta,
                ChoiceRowSpec {
                    widget_id: "tabs.onscreen",
                    label: "Visible choice label",
                    checked: false,
                    is_radio: false,
                    enabled: true,
                    disabled_reason: None,
                    font_size: tokens.metrics.font_ui_body_pt,
                    row_height: 28.0,
                    z_layer: ZLayer::Workspace,
                    value: json!(false),
                    tooltip_mode: TooltipMode::Standard,
                },
            );
        });
        onscreen_out.textures_delta.clear();
        assert!(onscreen_out.shapes.iter().any(|cs| matches!(cs.shape, egui::Shape::Text(_))), "onscreen choice_row must shape and paint text");
        assert!(onscreen_meta.entries.iter().any(|e| e.widget_id == "tabs.onscreen"));
    }
}
