//! Clamped `FloatingNote` overlays, inline editing, drag headers, and resize handles.

use super::{
    ActiveWorkspacePane, BTreeMap, CenterStageEguiState, Color32, CornerRadius, EguiShellViewState, FLOATING_NOTE_EDIT_MIN_H_PT,
    FLOATING_NOTE_HEADER_H_PT, FLOATING_NOTE_MARGIN_PT, FLOATING_NOTE_MIN_H_PT, FLOATING_NOTE_MIN_W_PT, FloatingNote, FloatingNoteEditDraft, FontId,
    FrameInspectMeta, Id, Key, Order, PendingUiIntents, ProjectDocument, Rect, SafeClamp, Sense, SheetId, Stroke, StrokeKind, Tokens, UiApp,
    UiIntent, Vec2, ZLayer, expand_template_hooks, inspect_input, json, pos2, record_region_meta, rgba8_to_color32, tr_or_fallback, vec2,
};

pub(super) struct VisibleFloatingNote<'a> {
    pub(super) sheet_id: SheetId,
    pub(super) note: &'a FloatingNote,
    pub(super) pinned: bool,
}

pub(super) fn collect_visible_floating_notes<'a>(
    doc: &'a curvebook_doc::ProjectDocument,
    active_sheet_id: Option<&SheetId>,
    note_pinned: &BTreeMap<(SheetId, String), bool>,
) -> Vec<VisibleFloatingNote<'a>> {
    let mut visible = Vec::new();
    let has_pinned = note_pinned.values().any(|&p| p);
    if let Some(active_id) = active_sheet_id {
        for note in active_sheet_floating_notes(doc, active_id) {
            let pinned = has_pinned && note_pinned.iter().any(|((sid, nid), &p)| p && sid == active_id && nid == note.id.as_str());
            visible.push(VisibleFloatingNote { sheet_id: active_id.clone(), note, pinned });
        }
    }
    if has_pinned {
        for ((owner_id, note_id), &is_pinned) in note_pinned {
            if !is_pinned || active_sheet_id == Some(owner_id) {
                continue;
            }
            if let Some(note) = active_sheet_floating_notes(doc, owner_id).iter().find(|n| n.id.as_str() == note_id.as_str()) {
                visible.push(VisibleFloatingNote { sheet_id: owner_id.clone(), note, pinned: true });
            }
        }
    }
    // Render unpinned notes first so pinned notes stack cleanly above them inside Order::Middle.
    visible.sort_by_key(|item| item.pinned);
    visible
}

pub(super) struct FloatingNotesSpec<'a> {
    pub(super) notes: Vec<VisibleFloatingNote<'a>>,
    pub(super) stage_bounds: Rect,
    pub(super) tokens: &'a Tokens,
    pub(super) enabled: bool,
    pub(super) notes_pane_focused: bool,
}

pub(super) fn next_floating_note_color(current: curvebook_palette::Rgba8) -> &'static str {
    let rgb = (current.r, current.g, current.b);
    if current.a == 0 || rgb == (FloatingNote::DEFAULT_FILL.r, FloatingNote::DEFAULT_FILL.g, FloatingNote::DEFAULT_FILL.b) {
        "blue"
    } else if rgb == (FloatingNote::BLUE_FILL.r, FloatingNote::BLUE_FILL.g, FloatingNote::BLUE_FILL.b) {
        "green"
    } else if rgb == (FloatingNote::GREEN_FILL.r, FloatingNote::GREEN_FILL.g, FloatingNote::GREEN_FILL.b) {
        "red"
    } else if rgb == (FloatingNote::RED_FILL.r, FloatingNote::RED_FILL.g, FloatingNote::RED_FILL.b) {
        "gray"
    } else {
        "yellow"
    }
}

const fn floating_note_preset_rgba(color_name: &str) -> curvebook_palette::Rgba8 {
    if color_name.eq_ignore_ascii_case("blue") {
        FloatingNote::BLUE_FILL
    } else if color_name.eq_ignore_ascii_case("green") {
        FloatingNote::GREEN_FILL
    } else if color_name.eq_ignore_ascii_case("red") {
        FloatingNote::RED_FILL
    } else if color_name.eq_ignore_ascii_case("gray") {
        FloatingNote::GRAY_FILL
    } else {
        FloatingNote::DEFAULT_FILL
    }
}

fn attach_note_button_tooltip(resp: &egui::Response, tokens: &Tokens, title: &str, enabled: bool, disabled_reason: Option<&str>) {
    let mut spec = crate::egui_shell::ui_kit::TooltipSpec::new(title);
    if !enabled && let Some(reason) = disabled_reason {
        spec = spec.with_disabled_reason(reason);
    }
    let _ = crate::egui_shell::ui_kit::show_tooltip(resp, tokens, spec);
}

fn render_floating_note_inline_editor(
    area_ui: &mut egui::Ui,
    views: &mut EguiShellViewState,
    cx: &FloatingNoteCardCtx<'_>,
    body_rect: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FloatingNoteCardCtx { sheet_id, note_id, locale, tokens, enabled, can_mutate, mutate_disabled_reason, .. } = *cx;
    let edit_label = tr_or_fallback(locale, "floating_note.edit", "Edit Note");
    let save_label = tr_or_fallback(locale, "floating_note.save", "Save");
    let cancel_label = tr_or_fallback(locale, "floating_note.cancel", "Cancel");

    let actions_h = tokens.metrics.min_hit_target_pt;
    let gap = 4.0_f32;
    let actions_rect = Rect::from_min_max(pos2(body_rect.left(), (body_rect.bottom() - actions_h).max(body_rect.top())), body_rect.max);
    let editor_rect = Rect::from_min_max(body_rect.min, pos2(body_rect.right(), (actions_rect.top() - gap).max(body_rect.top() + 24.0)));

    let editor_id = Id::unique(("floating_note_editor", sheet_id.as_str(), note_id));
    let editor_focused = area_ui.ctx().memory(|m| m.focused() == Some(editor_id));
    let save_shortcut = can_mutate
        && editor_focused
        && (crate::egui_shell::ui_kit::consume_key_if(area_ui, true, egui::Modifiers::COMMAND, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if(area_ui, true, egui::Modifiers::CTRL, Key::Enter));
    let cancel_shortcut = enabled && editor_focused && crate::egui_shell::ui_kit::consume_key_if(area_ui, true, egui::Modifiers::NONE, Key::Escape);

    let mut draft_text = views
        .center_stage
        .editing_floating_note
        .as_ref()
        .filter(|e| &e.sheet_id == sheet_id && e.note_id == note_id)
        .map(|e| e.draft_text.clone())
        .unwrap_or_default();

    let mut editor_ui = area_ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("floating_note_editor_wrap", sheet_id.as_str(), note_id))
            .max_rect(editor_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    editor_ui.set_clip_rect(editor_rect);
    let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(&mut editor_ui, tokens);
    let scroll_out = egui::ScrollArea::vertical()
        .id_salt(("floating_note_editor_scroll", sheet_id.as_str(), note_id))
        .max_height(editor_rect.height())
        .auto_shrink([false, false])
        .show(&mut editor_ui, |scroll_ui| {
            saved_scroll.restore(scroll_ui);
            let te_w = (editor_rect.width() - 12.0).max(40.0);
            let te_h = (editor_rect.height() - 4.0).max(28.0);
            let mut te =
                crate::egui_shell::ui_kit::multiline_text_edit(&mut draft_text).id(editor_id).desired_width(te_w).desired_rows(3).lock_focus(true);
            if !can_mutate {
                te = te.interactive(false);
            }
            scroll_ui.add_sized(vec2(te_w, te_h), te)
        });
    saved_scroll.restore(&mut editor_ui);
    crate::egui_shell::ui_kit::paint_vertical_scroll_overflow_cue(
        &editor_ui,
        tokens,
        scroll_out.inner_rect,
        scroll_out.content_size,
        scroll_out.state.clamped_offset(),
    );
    let editor_resp = scroll_out.inner;
    let editor_ak = edit_label.to_owned();
    editor_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, can_mutate, editor_ak.clone()));
    if views.center_stage.pending_floating_note_edit_focus.as_ref().is_some_and(|(sid, nid)| sid == sheet_id && nid == note_id) {
        if can_mutate {
            editor_resp.request_focus();
        }
        views.center_stage.pending_floating_note_edit_focus = None;
    }
    let editor_wid = format!("floating_note.{}.{}.editor", sheet_id.as_str(), note_id);
    let mut editor_meta = inspect_input(&editor_wid, "textbox", edit_label, None, Some(json!(draft_text)), can_mutate, ZLayer::FloatingOverlay);
    editor_meta.disabled_reason = mutate_disabled_reason;
    meta.record_response(&editor_ui, &editor_resp, editor_meta);

    let mut actions_ui = area_ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("floating_note_actions", sheet_id.as_str(), note_id))
            .max_rect(actions_rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    actions_ui.set_clip_rect(actions_rect);
    actions_ui.spacing_mut().item_spacing.x = tokens.metrics.space_sm;

    let save_wid = format!("floating_note.{}.{}.save", sheet_id.as_str(), note_id);
    let save_clicked = render_note_editor_btn(
        &mut actions_ui,
        tokens,
        meta,
        NoteEditorBtnSpec {
            widget_id: &save_wid,
            label: save_label,
            command_id: Some("sheet.updateFloatingNote"),
            min_w: 52.0,
            primary: true,
            enabled: can_mutate,
            disabled_reason: mutate_disabled_reason,
        },
    );

    let cancel_wid = format!("floating_note.{}.{}.cancel", sheet_id.as_str(), note_id);
    let cancel_clicked = render_note_editor_btn(
        &mut actions_ui,
        tokens,
        meta,
        NoteEditorBtnSpec {
            widget_id: &cancel_wid,
            label: cancel_label,
            command_id: None,
            min_w: 56.0,
            primary: false,
            enabled,
            disabled_reason: (!enabled).then_some("Blocked by modal"),
        },
    );

    if (save_clicked || save_shortcut) && can_mutate {
        intents.push_engine(
            "sheet.updateFloatingNote",
            json!({ "sheet_id": sheet_id.as_str(), "note_id": note_id, "body_markdown": draft_text, "minimized": false }),
        );
        clear_floating_note_edit(&mut views.center_stage);
        area_ui.ctx().request_repaint();
    } else if (cancel_clicked || cancel_shortcut) && enabled {
        clear_floating_note_edit(&mut views.center_stage);
        area_ui.ctx().request_repaint();
    } else if let Some(edit) = views.center_stage.editing_floating_note.as_mut()
        && &edit.sheet_id == sheet_id
        && edit.note_id == note_id
    {
        edit.draft_text = draft_text;
    }
}

struct NoteEditorBtnSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    min_w: f32,
    primary: bool,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

fn render_note_editor_btn(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: NoteEditorBtnSpec<'_>) -> bool {
    let role = if spec.primary { crate::egui_shell::ui_kit::ButtonRole::Primary } else { crate::egui_shell::ui_kit::ButtonRole::Secondary };
    crate::egui_shell::ui_kit::button(
        ui,
        tokens,
        Some(meta),
        role,
        crate::egui_shell::ui_kit::ButtonSpec {
            widget_id: spec.widget_id,
            command_id: spec.command_id,
            width: crate::egui_shell::ui_kit::ButtonWidth::FitText { min_w: spec.min_w, max_w: 98.0, pad_x: 12.0 },
            height: tokens.metrics.min_hit_target_pt,
            font_size: tokens.metrics.font_ui_body_pt,
            radius: Some(tokens.metrics.radius_sm),
            enabled: spec.enabled,
            disabled_reason: spec.disabled_reason,
            z_layer: ZLayer::FloatingOverlay,
            ..crate::egui_shell::ui_kit::ButtonSpec::new(spec.label)
        },
    )
    .1
}

fn clear_floating_note_edit(cs: &mut CenterStageEguiState) {
    cs.editing_floating_note = None;
    cs.pending_floating_note_edit_focus = None;
}

fn push_floating_note_bounds_intent(intents: &mut PendingUiIntents, sheet_id: &SheetId, note_id: &str, [x, y, width, height]: [f64; 4]) {
    intents.push_engine(
        "sheet.updateFloatingNote",
        json!({ "sheet_id": sheet_id.as_str(), "note_id": note_id, "bounds_pt": { "x": x, "y": y, "width": width, "height": height } }),
    );
}

struct FloatingNoteCardCtx<'a> {
    doc: &'a ProjectDocument,
    file_path: Option<&'a std::path::Path>,
    sheet_id: &'a SheetId,
    note: &'a FloatingNote,
    note_id: &'a str,
    idx: usize,
    key: &'a (SheetId, String),
    sheet_frozen: bool,
    locale: &'a str,
    locale_preset: &'a crate::i18n::LocalePreset,
    tokens: &'a Tokens,
    enabled: bool,
    can_mutate: bool,
    mutate_disabled_reason: Option<&'a str>,
    is_editing: bool,
    collapsed: bool,
    pinned: bool,
    pos: egui::Pos2,
    card_w: f32,
    card_h: f32,
    min_h: f32,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
    stage_bounds: Rect,
    note_ink: Color32,
}

fn render_floating_note_drag_header(
    area_ui: &mut egui::Ui,
    views: &mut EguiShellViewState,
    cx: &FloatingNoteCardCtx<'_>,
    drag_rect: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let drag_resp = area_ui.interact(
        drag_rect,
        Id::unique(("floating_note_drag", cx.sheet_id.as_str(), cx.note_id)),
        if cx.enabled { Sense::click_and_drag() } else { Sense::hover() },
    );
    let enabled = cx.enabled;
    drag_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Move Floating Note"));
    if drag_resp.clicked() && cx.enabled {
        views.center_stage.focused_floating_note_id = Some(cx.key.clone());
        intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::FloatingNotes });
    }
    if drag_resp.drag_started() && cx.enabled {
        views.center_stage.active_floating_note_drag = Some((cx.sheet_id.clone(), cx.idx));
    }
    if drag_resp.dragged() && cx.enabled {
        let delta = drag_resp.drag_delta();
        let next_x = (cx.pos.x + delta.x).clamp_or_lo(cx.min_x, cx.max_x) - cx.stage_bounds.left();
        let next_y = (cx.pos.y + delta.y).clamp_or_lo(cx.min_y, cx.max_y) - cx.stage_bounds.top();
        views.center_stage.note_positions_pt.insert(cx.key.clone(), [next_x, next_y]);
    }
    if drag_resp.drag_stopped() {
        views.center_stage.active_floating_note_drag = None;
        if cx.enabled
            && let Some([nx, ny]) = views.center_stage.note_positions_pt.get(cx.key).copied()
        {
            if cx.sheet_frozen {
                intents.push(UiIntent::SetFloatingNotePosition {
                    sheet_id: cx.sheet_id.clone(),
                    note_id: cx.note_id.to_owned(),
                    pos_pt: [f64::from(nx), f64::from(ny)],
                });
            } else {
                let [persist_w, persist_h] = views
                    .center_stage
                    .note_sizes_pt
                    .get(cx.key)
                    .copied()
                    .map_or([cx.note.bounds_pt.width, cx.note.bounds_pt.height], |[w, h]| [f64::from(w), f64::from(h)]);
                push_floating_note_bounds_intent(intents, cx.sheet_id, cx.note_id, [f64::from(nx), f64::from(ny), persist_w, persist_h]);
            }
        }
    }

    let title_text = format!("Note · {}", cx.note_id);
    let title_max_w = (drag_rect.width() - cx.tokens.metrics.space_sm - 2.0).max(12.0);
    let (title_galley, _) = crate::egui_shell::ui_kit::elided_galley(
        area_ui.painter(),
        &title_text,
        FontId::proportional(cx.tokens.metrics.font_ui_small_pt),
        cx.note_ink,
        title_max_w,
        false,
    );
    let title_pos = pos2(drag_rect.left() + cx.tokens.metrics.space_sm, drag_rect.center().y - title_galley.size().y * 0.5);
    area_ui.painter().with_clip_rect(drag_rect).galley(title_pos, title_galley, cx.note_ink);

    let drag_wid = format!("floating_note.{}.{}.drag_handle", cx.sheet_id.as_str(), cx.note_id);
    meta.record_response(
        area_ui,
        &drag_resp,
        inspect_input(&drag_wid, "button", "Move Floating Note", None, None, cx.enabled, ZLayer::FloatingOverlay),
    );
}

struct NoteHeaderBtnSpec<'a> {
    salt: &'static str,
    rect: Rect,
    widget_suffix: &'static str,
    label: &'a str,
    icon: Option<crate::egui_shell::icons::IconId>,
    swatch_fill: Option<Color32>,
    command_id: Option<&'a str>,
    value: Option<serde_json::Value>,
    active: bool,
    enabled: bool,
    disabled_reason: Option<&'a str>,
    ink: Color32,
}

impl<'a> NoteHeaderBtnSpec<'a> {
    fn mutating(
        cx: &FloatingNoteCardCtx<'a>,
        salt: &'static str,
        rect: Rect,
        widget_suffix: &'static str,
        label: &'a str,
        icon: crate::egui_shell::icons::IconId,
    ) -> Self {
        let ink = if cx.can_mutate { cx.note_ink } else { cx.tokens.text_disabled };
        Self {
            salt,
            rect,
            widget_suffix,
            label,
            icon: Some(icon),
            swatch_fill: None,
            command_id: None,
            value: None,
            active: false,
            enabled: cx.can_mutate,
            disabled_reason: cx.mutate_disabled_reason,
            ink,
        }
    }

    fn nav(
        cx: &FloatingNoteCardCtx<'a>,
        salt: &'static str,
        rect: Rect,
        widget_suffix: &'static str,
        label: &'a str,
        icon: crate::egui_shell::icons::IconId,
    ) -> Self {
        Self {
            salt,
            rect,
            widget_suffix,
            label,
            icon: Some(icon),
            swatch_fill: None,
            command_id: None,
            value: None,
            active: false,
            enabled: cx.enabled,
            disabled_reason: (!cx.enabled).then_some("Blocked by modal"),
            ink: cx.note_ink,
        }
    }

    const fn swatch(mut self, fill: Color32) -> Self {
        self.icon = None;
        self.swatch_fill = Some(fill);
        self
    }

    const fn cmd(mut self, command_id: Option<&'a str>) -> Self {
        self.command_id = command_id;
        self
    }

    fn value(mut self, value: serde_json::Value) -> Self {
        self.value = Some(value);
        self
    }

    const fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
}

fn render_note_header_button(area_ui: &mut egui::Ui, cx: &FloatingNoteCardCtx<'_>, spec: NoteHeaderBtnSpec<'_>, meta: &mut FrameInspectMeta) -> bool {
    let resp = area_ui.interact(
        spec.rect,
        Id::unique((spec.salt, cx.sheet_id.as_str(), cx.note_id)),
        if spec.enabled { Sense::click() } else { Sense::hover() },
    );
    let ak_label = spec.label.to_owned();
    let enabled = spec.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_label.clone()));

    let note_tokens = Tokens::for_mode(crate::theme::UiThemeMode::Light);
    let bg = if spec.active {
        note_tokens.active_bg
    } else if resp.hovered() && spec.enabled {
        note_tokens.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        area_ui.painter().rect_filled(spec.rect, CornerRadius::same(cx.tokens.metrics.radius_sm), bg);
    }
    if let Some(swatch) = spec.swatch_fill {
        let swatch_rect = Rect::from_center_size(spec.rect.center(), Vec2::splat(10.0));
        area_ui.painter().rect(swatch_rect, CornerRadius::same(2), swatch, Stroke::new(1.2, spec.ink), StrokeKind::Inside);
    } else if let Some(icon_id) = spec.icon {
        let weight = if spec.active { crate::egui_shell::icons::IconWeight::Fill } else { crate::egui_shell::icons::IconWeight::Regular };
        crate::egui_shell::icons::paint_icon_at(
            area_ui.painter(),
            spec.rect.center(),
            crate::egui_shell::icons::ICON_INLINE_PT,
            icon_id,
            weight,
            spec.ink,
        );
    }
    attach_note_button_tooltip(&resp, cx.tokens, spec.label, spec.enabled, spec.disabled_reason);

    let wid = format!("floating_note.{}.{}.{}", cx.sheet_id.as_str(), cx.note_id, spec.widget_suffix);
    let mut entry = inspect_input(&wid, "button", spec.label, spec.command_id, spec.value, spec.enabled, ZLayer::FloatingOverlay);
    entry.disabled_reason = (!spec.enabled).then_some(spec.disabled_reason).flatten();
    meta.record_response(area_ui, &resp, entry);
    resp.clicked() && spec.enabled
}

fn render_floating_note_header(
    area_ui: &mut egui::Ui,
    views: &mut EguiShellViewState,
    cx: &FloatingNoteCardCtx<'_>,
    hdr_rect: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let btn_side = cx.tokens.metrics.min_hit_target_pt;
    let btn_gap = 2.0_f32;
    let btn_top = hdr_rect.top() + ((FLOATING_NOTE_HEADER_H_PT - btn_side) * 0.5).max(0.0);
    let btn_size = Vec2::splat(btn_side);
    let btn_rect = |slot_from_right: f32| {
        let x = hdr_rect.right() - 2.0 - btn_side - slot_from_right * (btn_side + btn_gap);
        Rect::from_min_size(pos2(x, btn_top), btn_size)
    };
    let [delete_rect, col_rect, pin_rect, color_rect, edit_rect] = [0.0, 1.0, 2.0, 3.0, 4.0].map(btn_rect);
    let drag_rect = Rect::from_min_max(hdr_rect.min, pos2((edit_rect.left() - btn_gap).max(hdr_rect.left() + 24.0), hdr_rect.bottom()));

    render_floating_note_drag_header(area_ui, views, cx, drag_rect, meta, intents);

    let edit_label = tr_or_fallback(cx.locale, "floating_note.edit", "Edit Note");
    if render_note_header_button(
        area_ui,
        cx,
        NoteHeaderBtnSpec::mutating(cx, "floating_note_edit", edit_rect, "edit", edit_label, crate::egui_shell::icons::IconId::PencilSimple)
            .cmd(Some("sheet.updateFloatingNote"))
            .value(json!({ "editing": cx.is_editing }))
            .active(cx.is_editing),
        meta,
    ) {
        views.center_stage.editing_floating_note =
            Some(FloatingNoteEditDraft { sheet_id: cx.sheet_id.clone(), note_id: cx.note_id.to_owned(), draft_text: cx.note.body_markdown.clone() });
        views.center_stage.pending_floating_note_edit_focus = Some(cx.key.clone());
        views.center_stage.note_collapsed.insert(cx.key.clone(), false);
        views.center_stage.focused_floating_note_id = Some(cx.key.clone());
        area_ui.ctx().request_repaint();
    }

    let color_label = tr_or_fallback(cx.locale, "floating_note.color", "Cycle Note Color");
    let next_color = next_floating_note_color(cx.note.fill_color);
    let swatch_fill = if cx.can_mutate { rgba8_to_color32(floating_note_preset_rgba(next_color)) } else { cx.tokens.panel_bg };
    if render_note_header_button(
        area_ui,
        cx,
        NoteHeaderBtnSpec::mutating(cx, "floating_note_color", color_rect, "color", color_label, crate::egui_shell::icons::IconId::Palette)
            .swatch(swatch_fill)
            .cmd(Some("sheet.updateFloatingNote"))
            .value(json!({ "next_color": next_color })),
        meta,
    ) {
        intents.push_engine("sheet.updateFloatingNote", json!({ "sheet_id": cx.sheet_id.as_str(), "note_id": cx.note_id, "fill_color": next_color }));
    }

    if render_note_header_button(
        area_ui,
        cx,
        NoteHeaderBtnSpec::nav(cx, "floating_note_pin", pin_rect, "pin", "Pin Floating Note", crate::egui_shell::icons::IconId::PushPin)
            .active(cx.pinned),
        meta,
    ) {
        views.center_stage.note_pinned.insert(cx.key.clone(), !cx.pinned);
    }

    let col_label = if cx.collapsed { "Expand Note" } else { "Collapse Note" };
    if render_note_header_button(
        area_ui,
        cx,
        NoteHeaderBtnSpec::nav(
            cx,
            "floating_note_col",
            col_rect,
            "collapse",
            col_label,
            if cx.collapsed { crate::egui_shell::icons::IconId::Plus } else { crate::egui_shell::icons::IconId::Minus },
        )
        .cmd((!cx.sheet_frozen).then_some("sheet.updateFloatingNote")),
        meta,
    ) {
        let next_collapsed = !cx.collapsed;
        views.center_stage.note_collapsed.insert(cx.key.clone(), next_collapsed);
        if next_collapsed && cx.is_editing {
            clear_floating_note_edit(&mut views.center_stage);
        }
        if cx.sheet_frozen {
            intents.push(UiIntent::ToggleFloatingNoteCollapsed { sheet_id: cx.sheet_id.clone(), note_id: cx.note_id.to_owned() });
        } else {
            intents.push_engine(
                "sheet.updateFloatingNote",
                json!({ "sheet_id": cx.sheet_id.as_str(), "note_id": cx.note_id, "minimized": next_collapsed }),
            );
        }
    }

    let delete_label = tr_or_fallback(cx.locale, "floating_note.delete", "Delete Note");
    if render_note_header_button(
        area_ui,
        cx,
        NoteHeaderBtnSpec::mutating(cx, "floating_note_delete", delete_rect, "delete", delete_label, crate::egui_shell::icons::IconId::X)
            .cmd(Some("sheet.deleteFloatingNote")),
        meta,
    ) {
        if cx.is_editing {
            clear_floating_note_edit(&mut views.center_stage);
        }
        intents.push_engine("sheet.deleteFloatingNote", json!({ "sheet_id": cx.sheet_id.as_str(), "note_id": cx.note_id }));
    }
}

fn render_floating_note_body_and_resize(
    area_ui: &mut egui::Ui,
    views: &mut EguiShellViewState,
    cx: &FloatingNoteCardCtx<'_>,
    frame_rect: Rect,
    hdr_rect: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let body_rect = Rect::from_min_max(
        pos2(frame_rect.left() + cx.tokens.metrics.space_md, hdr_rect.bottom() + cx.tokens.metrics.space_xs),
        pos2(frame_rect.right() - cx.tokens.metrics.space_md, frame_rect.bottom() - 14.0),
    );
    if cx.is_editing {
        render_floating_note_inline_editor(area_ui, views, cx, body_rect, meta, intents);
    } else {
        let owning_info = cx.doc.info_sheet(cx.sheet_id).or_else(|| cx.doc.paired_info_sheet_id(cx.sheet_id).and_then(|id| cx.doc.info_sheet(id)));
        let sheet_name = cx.doc.sheet_title(cx.sheet_id);
        let expanded = expand_template_hooks(&cx.note.body_markdown, |tok| {
            crate::egui_shell::info_view::resolve_hook_preview_with_context(
                cx.doc,
                owning_info,
                cx.locale_preset,
                cx.file_path,
                None,
                sheet_name,
                tok,
            )
        });
        let mut body_job = egui::text::LayoutJob::single_section(
            expanded,
            egui::TextFormat {
                font_id: FontId::proportional(cx.tokens.metrics.font_ui_body_pt),
                color: cx.note_ink,
                line_height: Some(cx.tokens.metrics.line_height_ui_body_pt),
                ..Default::default()
            },
        );
        body_job.wrap.max_width = body_rect.width().max(40.0);
        let body_galley = area_ui.painter().layout_job(body_job);
        area_ui.painter().with_clip_rect(body_rect).galley(body_rect.min, body_galley, cx.note_ink);
    }

    let resize_rect = Rect::from_min_max(pos2(frame_rect.right() - 14.0, frame_rect.bottom() - 14.0), frame_rect.max);
    let resize_resp = area_ui.interact(
        resize_rect,
        Id::unique(("floating_note_resize", cx.sheet_id.as_str(), cx.note_id)),
        if cx.enabled { Sense::drag() } else { Sense::hover() },
    );
    let enabled = cx.enabled;
    resize_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Resize Note"));
    area_ui.painter().line_segment(
        [pos2(resize_rect.left() + 3.0, resize_rect.bottom() - 3.0), pos2(resize_rect.right() - 3.0, resize_rect.top() + 3.0)],
        Stroke::new(1.2, cx.tokens.text_muted),
    );
    if resize_resp.dragged() && cx.enabled {
        let d = resize_resp.drag_delta();
        let avail_max_w = (cx.stage_bounds.right() - cx.pos.x - FLOATING_NOTE_MARGIN_PT).max(FLOATING_NOTE_MIN_W_PT);
        let avail_max_h = (cx.stage_bounds.bottom() - cx.pos.y - FLOATING_NOTE_MARGIN_PT).max(cx.min_h);
        let next_w = (cx.card_w + d.x).clamp_or_lo(FLOATING_NOTE_MIN_W_PT.min(avail_max_w), avail_max_w);
        let next_h = (cx.card_h + d.y).clamp_or_lo(cx.min_h.min(avail_max_h), avail_max_h);
        views.center_stage.note_sizes_pt.insert(cx.key.clone(), [next_w, next_h]);
        views.center_stage.active_floating_note_resize = Some((cx.sheet_id.clone(), cx.idx));
    }
    if resize_resp.drag_stopped() {
        views.center_stage.active_floating_note_resize = None;
        if cx.enabled && !cx.sheet_frozen {
            let [nx, ny] = views
                .center_stage
                .note_positions_pt
                .get(cx.key)
                .copied()
                .unwrap_or([cx.pos.x - cx.stage_bounds.left(), cx.pos.y - cx.stage_bounds.top()]);
            let [nw, nh] = views.center_stage.note_sizes_pt.get(cx.key).copied().unwrap_or([cx.card_w, cx.card_h]);
            push_floating_note_bounds_intent(intents, cx.sheet_id, cx.note_id, [f64::from(nx), f64::from(ny), f64::from(nw), f64::from(nh)]);
        }
    }
    let resize_wid = format!("floating_note.{}.{}.resize_handle", cx.sheet_id.as_str(), cx.note_id);
    meta.record_response(area_ui, &resize_resp, inspect_input(&resize_wid, "button", "Resize Note", None, None, cx.enabled, ZLayer::FloatingOverlay));
}

pub(super) fn render_floating_notes_overlay(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    spec: FloatingNotesSpec<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FloatingNotesSpec { notes, stage_bounds, tokens, enabled, notes_pane_focused } = spec;
    if stage_bounds.width() < 180.0 || stage_bounds.height() < 60.0 {
        return;
    }
    let doc = app.document();
    let locale = app.locale.as_str();

    let mutation_seq = app.mutation_seq();
    if views.center_stage.last_note_sync_mutation_seq.is_some_and(|prev| prev != mutation_seq) {
        let note_exists = |sid: &SheetId, nid: &str| active_sheet_floating_notes(doc, sid).iter().any(|n| n.id.as_str() == nid);
        let retain_frozen = |sid: &SheetId, nid: &str| doc.data_sheet(sid).is_some_and(|ds| ds.frozen) && note_exists(sid, nid);
        views.center_stage.note_pinned.retain(|(sid, nid), _| note_exists(sid, nid));
        if views.center_stage.active_floating_note_drag.is_none() {
            views.center_stage.note_positions_pt.retain(|(sid, nid), _| retain_frozen(sid, nid));
        }
        if views.center_stage.active_floating_note_resize.is_none() {
            views.center_stage.note_sizes_pt.retain(|(sid, nid), _| retain_frozen(sid, nid));
        }
        views.center_stage.note_collapsed.retain(|(sid, nid), _| retain_frozen(sid, nid));
    }
    views.center_stage.last_note_sync_mutation_seq = Some(mutation_seq);

    if let Some(edit) = views.center_stage.editing_floating_note.clone() {
        let edit_sheet_frozen = doc.data_sheet(&edit.sheet_id).is_some_and(|ds| ds.frozen);
        let edit_still_visible = notes.iter().any(|item| item.sheet_id == edit.sheet_id && item.note.id.as_str() == edit.note_id);
        if edit_sheet_frozen || !edit_still_visible {
            if !edit_sheet_frozen
                && let Some(orig) = active_sheet_floating_notes(doc, &edit.sheet_id).iter().find(|n| n.id.as_str() == edit.note_id)
                && orig.body_markdown != edit.draft_text
            {
                intents.push_engine(
                    "sheet.updateFloatingNote",
                    json!({ "sheet_id": edit.sheet_id.as_str(), "note_id": edit.note_id, "body_markdown": edit.draft_text, "minimized": false }),
                );
            }
            clear_floating_note_edit(&mut views.center_stage);
        }
    }

    let first_key = notes.first().map(|n| (n.sheet_id.clone(), n.note.id.as_str().to_owned()));
    if views
        .center_stage
        .focused_floating_note_id
        .as_ref()
        .is_none_or(|(sid, nid)| !notes.iter().any(|n| &n.sheet_id == sid && n.note.id.as_str() == nid))
    {
        views.center_stage.focused_floating_note_id = first_key;
    }

    let note_ink = rgba8_to_color32(crate::theme::UiThemeSpec::light().text_primary);
    for (idx, item) in notes.iter().enumerate() {
        let sheet_id = &item.sheet_id;
        let note = item.note;
        let note_id = note.id.as_str().to_owned();
        let key = (sheet_id.clone(), note_id.clone());
        let sheet_frozen = doc.data_sheet(sheet_id).is_some_and(|ds| ds.frozen);
        let can_mutate = enabled && !sheet_frozen;
        let mutate_disabled_reason = if !enabled {
            Some("Blocked by modal")
        } else if sheet_frozen {
            Some("Data sheet is frozen (read-only)")
        } else {
            None
        };

        let is_editing = views.center_stage.editing_floating_note.as_ref().is_some_and(|e| &e.sheet_id == sheet_id && e.note_id == note_id);
        let collapsed = if is_editing {
            false
        } else if sheet_frozen {
            views
                .center_stage
                .note_collapsed
                .get(&key)
                .copied()
                .or_else(|| app.nav.floating_notes_collapsed.get(&key).copied())
                .unwrap_or(note.minimized)
        } else {
            views.center_stage.note_collapsed.get(&key).copied().unwrap_or(note.minimized)
        };
        let pinned = item.pinned;

        let [raw_w, raw_h] =
            views.center_stage.note_sizes_pt.get(&key).copied().unwrap_or([note.bounds_pt.width as f32, note.bounds_pt.height as f32]);
        let min_h = if is_editing { FLOATING_NOTE_EDIT_MIN_H_PT } else { FLOATING_NOTE_MIN_H_PT };
        let max_w = (stage_bounds.width() - FLOATING_NOTE_MARGIN_PT * 2.0).max(FLOATING_NOTE_MIN_W_PT);
        let max_h = (stage_bounds.height() - FLOATING_NOTE_MARGIN_PT * 2.0).max(min_h);
        let card_w = raw_w.clamp_or_lo(FLOATING_NOTE_MIN_W_PT.min(max_w), max_w);
        let card_h = if collapsed { FLOATING_NOTE_HEADER_H_PT } else { raw_h.max(min_h).clamp_or_lo(min_h.min(max_h), max_h) };

        let [rel_x, rel_y] = views.center_stage.note_positions_pt.get(&key).copied().unwrap_or([note.bounds_pt.x as f32, note.bounds_pt.y as f32]);

        let min_x = stage_bounds.left() + FLOATING_NOTE_MARGIN_PT;
        let max_x = (stage_bounds.right() - card_w - FLOATING_NOTE_MARGIN_PT).max(min_x);
        let min_y = stage_bounds.top() + FLOATING_NOTE_MARGIN_PT;
        let max_y = (stage_bounds.bottom() - card_h - FLOATING_NOTE_MARGIN_PT).max(min_y);

        let pos = pos2((stage_bounds.left() + rel_x).clamp_or_lo(min_x, max_x), (stage_bounds.top() + rel_y).clamp_or_lo(min_y, max_y));

        let card_rect = Rect::from_min_size(pos, vec2(card_w, card_h));
        let fill = if note.fill_color.a == 0 { rgba8_to_color32(FloatingNote::DEFAULT_FILL) } else { rgba8_to_color32(note.fill_color) };
        let is_focused = notes_pane_focused && views.center_stage.focused_floating_note_id.as_ref() == Some(&key);

        let cx = FloatingNoteCardCtx {
            doc,
            file_path: app.session.file_path(),
            sheet_id,
            note,
            note_id: &note_id,
            idx,
            key: &key,
            sheet_frozen,
            locale,
            locale_preset: &app.locale_preset,
            tokens,
            enabled,
            can_mutate,
            mutate_disabled_reason,
            is_editing,
            collapsed,
            pinned,
            pos,
            card_w,
            card_h,
            min_h,
            min_x,
            max_x,
            min_y,
            max_y,
            stage_bounds,
            note_ink,
        };

        let order = if enabled { Order::Middle } else { Order::Background };
        let area_resp = egui::Area::new(Id::unique(("center_stage_floating_note", sheet_id.as_str(), note_id.as_str())))
            .order(order)
            .fixed_pos(card_rect.min)
            .fade_in(false)
            .interactable(enabled)
            .constrain_to(stage_bounds)
            .show(ui.ctx(), |area_ui| {
                area_ui.set_min_size(card_rect.size());
                area_ui.set_max_size(card_rect.size());

                let (frame_rect, frame_resp) = area_ui.allocate_exact_size(card_rect.size(), Sense::hover());
                let card_ak = format!("Floating Note {note_id}");
                frame_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Region, enabled, card_ak.clone()));
                let card_radius = CornerRadius::same(tokens.metrics.radius_sm);
                area_ui.painter().rect(
                    frame_rect,
                    card_radius,
                    fill,
                    if is_focused { Stroke::NONE } else { Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border) },
                    StrokeKind::Inside,
                );
                if is_focused {
                    crate::egui_shell::ui_kit::paint_focus_ring_snapped(area_ui.painter(), frame_rect, card_radius, tokens);
                }

                let hdr_rect = Rect::from_min_max(frame_rect.min, pos2(frame_rect.right(), frame_rect.top() + FLOATING_NOTE_HEADER_H_PT));
                render_floating_note_header(area_ui, views, &cx, hdr_rect, meta, intents);
                if !collapsed {
                    render_floating_note_body_and_resize(area_ui, views, &cx, frame_rect, hdr_rect, meta, intents);
                }

                let card_wid = format!("floating_note.{}.{}.card", sheet_id.as_str(), note_id);
                record_region_meta(
                    meta,
                    area_ui,
                    &frame_resp,
                    inspect_input(&card_wid, "region", &note_id, None, None, enabled, ZLayer::FloatingOverlay),
                );
            });
        if enabled && pinned {
            ui.ctx().move_to_top(area_resp.response.layer_id);
        }
    }
}

pub(super) fn active_sheet_floating_notes<'a>(doc: &'a ProjectDocument, id: &SheetId) -> &'a [FloatingNote] {
    if let Some(ds) = doc.data_sheet(id) {
        &ds.floating_notes
    } else if let Some(info) = doc.info_sheet(id) {
        &info.floating_notes
    } else if let Some(rs) = doc.result_sheet(id) {
        &rs.floating_notes
    } else if let Some(gs) = doc.graph_sheet(id) {
        &gs.floating_notes
    } else if let Some(ls) = doc.layout_sheet(id) {
        &ls.floating_notes
    } else {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ConstantValue, InfoConstant, InfoSheet, ProjectDocument, ResultScalarEntry, ResultSheet, ResultStatus,
    };

    use crate::egui_shell::info_view::resolve_hook_preview_with_file;
    use crate::i18n::LocalePreset;

    #[test]
    fn shared_hook_preview_localizes_small_values_and_resolves_secondary_info_sheets() {
        let mut doc = ProjectDocument::new("hooks").unwrap();
        let info1 = InfoSheet::new_preseeded("info-1", "Info 1").unwrap();
        let mut info2 = InfoSheet::new_preseeded("info-2", "Info 2").unwrap();
        info2.constants.push(InfoConstant::new("Dose", ConstantValue::Number(2.5e-6), None).unwrap());

        let mut rs = ResultSheet::new(AnalysisSpec::new("res-1", "ds-1", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
        rs.status = ResultStatus::UpToDate;
        rs.scalars.push(ResultScalarEntry { key: String::from("IC50"), data_set_index: None, value: 1.23e-6, units: None });
        doc.info_sheets = vec![info1, info2];
        doc.result_sheets = vec![rs];

        let de = LocalePreset::comma_semicolon("de");
        // Resolves secondary info sheet constant (not just info_sheets[0]) with German comma decimal.
        let info_out = resolve_hook_preview_with_file(&doc, Some(&doc.info_sheets[1]), &de, None, "info:Dose").expect("info hook");
        assert_eq!(info_out, "0,0000025");

        // Resolves small result value (< 5e-5) without collapsing to 0.0000 and with German comma decimal.
        let res_out = resolve_hook_preview_with_file(&doc, None, &de, None, "result:res-1:IC50").expect("result hook");
        assert!(res_out.contains("1,23") && res_out.contains('e'), "expected localized scientific notation in `{res_out}`");

        // Resolves dynamic FileConstant hooks from active project path and document counts.
        let path = std::path::Path::new("/lab/qpcr_run3.curvebook");
        assert_eq!(resolve_hook_preview_with_file(&doc, None, &de, Some(path), "file:name").as_deref(), Some("qpcr_run3.curvebook"));
        assert_eq!(resolve_hook_preview_with_file(&doc, None, &de, Some(path), "file:stem").as_deref(), Some("qpcr_run3"));
        assert_eq!(resolve_hook_preview_with_file(&doc, None, &de, Some(path), "file:data_sheets").as_deref(), Some("0"));
        assert_eq!(resolve_hook_preview_with_file(&doc, None, &de, Some(path), "file:graphs").as_deref(), Some("0"));
        assert!(resolve_hook_preview_with_file(&doc, None, &de, None, "file:version").is_some());
    }

    #[test]
    fn collect_visible_floating_notes_skips_other_sheets_when_unpinned_and_includes_cross_sheet_pinned() {
        use std::collections::BTreeMap;

        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, FloatingNote, RectPt, SheetId, TableArchetype};

        use super::collect_visible_floating_notes;

        let mut doc = ProjectDocument::new("notes").unwrap();
        let mut ds1 = DataSheet::new(
            SheetId::new("ds-1"),
            "Data 1",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap()),
        )
        .unwrap();
        ds1.floating_notes.push(FloatingNote::new("n1", RectPt::new(0.0, 0.0, 100.0, 80.0), "local"));
        let mut ds2 = DataSheet::new(
            SheetId::new("ds-2"),
            "Data 2",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap()),
        )
        .unwrap();
        ds2.floating_notes.push(FloatingNote::new("n2", RectPt::new(0.0, 0.0, 100.0, 80.0), "remote"));
        doc.data_sheets = vec![ds1, ds2];

        let mut pinned = BTreeMap::new();
        let unpinned_vis = collect_visible_floating_notes(&doc, Some(&SheetId::new("ds-1")), &pinned);
        assert_eq!(unpinned_vis.len(), 1);
        assert_eq!(unpinned_vis[0].note.id.as_str(), "n1");
        assert!(!unpinned_vis[0].pinned);

        pinned.insert((SheetId::new("ds-2"), String::from("n2")), true);
        let pinned_vis = collect_visible_floating_notes(&doc, Some(&SheetId::new("ds-1")), &pinned);
        assert_eq!(pinned_vis.len(), 2);
        assert!(!pinned_vis[0].pinned);
        assert!(pinned_vis[1].pinned);
        assert_eq!(pinned_vis[1].sheet_id.as_str(), "ds-2");
    }
}
