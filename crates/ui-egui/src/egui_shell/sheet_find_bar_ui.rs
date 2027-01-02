//! Floating in-sheet Find bar UI controls and rendering.

use egui::{CornerRadius, Id, Key, Modifiers, Order, Rect, RichText, Stroke, Ui, WidgetInfo, pos2, vec2};
use serde_json::json;

use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::i18n::LocalePreset;
use crate::inspect::ZLayer;

use super::{SheetFindBarState, active_find_locale_for, clear_active_find_locale, set_active_find_locale};

struct FindWidgetMeta<'a> {
    widget_id: &'a str,
    role: &'a str,
    label: &'a str,
    value: Option<serde_json::Value>,
    enabled: bool,
}

fn record_find_widget(ui: &Ui, meta: &mut FrameInspectMeta, resp: &egui::Response, spec: FindWidgetMeta<'_>) {
    meta.record_response(
        ui,
        resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: spec.role,
            label: spec.label,
            command_id: None,
            value: spec.value,
            enabled: spec.enabled,
            disabled_reason: (!spec.enabled).then_some("no matches"),
            z_layer: ZLayer::FloatingOverlay,
            ellipsized: false,
            full_label: None,
        },
    );
}

fn render_toggle_pill(
    ui: &mut Ui,
    widget_id: &str,
    label: &str,
    tooltip: &str,
    active: &mut bool,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) -> bool {
    let role = if *active { crate::egui_shell::ui_kit::ButtonRole::Toggle } else { crate::egui_shell::ui_kit::ButtonRole::Ghost };
    let resp = ui.add_sized(
        vec2(0.0, 24.0),
        crate::egui_shell::ui_kit::egui_button(ui, RichText::new(label).small(), role, *active)
            .corner_radius(CornerRadius::same(tokens.metrics.radius_sm)),
    );
    let ak_label = tooltip.to_owned();
    let is_active = *active;
    resp.widget_info(move || WidgetInfo::selected(egui::Role::Button, true, is_active, ak_label.clone()));
    record_find_widget(ui, meta, &resp, FindWidgetMeta { widget_id, role: "button", label, value: Some(json!(is_active)), enabled: true });
    let clicked = resp.clicked();
    let _ = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(tooltip));
    if clicked {
        *active = !*active;
    }
    clicked
}

struct FindBarRowFlags {
    is_data_sheet: bool,
    is_result_sheet: bool,
    match_count: usize,
    query_id: Id,
}

struct FindBarRowOutcome {
    replace_requested: bool,
    query_or_toggle_changed: bool,
}

fn render_find_bar_controls(
    ui: &mut Ui,
    flags: FindBarRowFlags,
    state: &mut SheetFindBarState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> FindBarRowOutcome {
    let mut out = FindBarRowOutcome { replace_requested: false, query_or_toggle_changed: false };
    let locale = tokens.locale;
    let query_label = crate::i18n::tr(locale, "find.in_sheet");
    let previous_label = crate::i18n::tr(locale, "find.btn.previous");
    let next_label = crate::i18n::tr(locale, "find.btn.next");
    let replace_label = crate::i18n::tr(locale, "find.replace");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;

        let query_resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.query).id(flags.query_id).desired_width(156.0).hint_text(query_label))
        });
        if state.request_focus {
            query_resp.request_focus();
            if !ui.ctx().will_discard() {
                state.request_focus = false;
            }
        }
        query_resp.widget_info(move || WidgetInfo::labeled(egui::Role::TextInput, true, query_label));
        record_find_widget(
            ui,
            meta,
            &query_resp,
            FindWidgetMeta { widget_id: "sheet_find.query", role: "textbox", label: query_label, value: Some(json!(state.query)), enabled: true },
        );
        if query_resp.changed() {
            out.query_or_toggle_changed = true;
        }

        let match_count = flags.match_count;
        let count_text = if match_count == 0 {
            String::from("0 / 0")
        } else if state.last_matches_truncated {
            format!("{} / {match_count}+", state.active_match_index + 1)
        } else {
            format!("{} / {match_count}", state.active_match_index + 1)
        };
        let count_col = if !state.query.is_empty() && match_count == 0 { tokens.error } else { tokens.text_muted };
        let count_resp = ui.add(egui::Label::new(RichText::new(&count_text).small().monospace().color(count_col)));
        record_find_widget(
            ui,
            meta,
            &count_resp,
            FindWidgetMeta { widget_id: "sheet_find.count", role: "label", label: &count_text, value: Some(json!(match_count)), enabled: true },
        );

        let has_matches = match_count > 0;
        let prev_resp = ui.add_enabled(
            has_matches,
            crate::egui_shell::ui_kit::egui_button(
                ui,
                RichText::new("↑").size(tokens.metrics.font_ui_body_pt),
                crate::egui_shell::ui_kit::ButtonRole::Ghost,
                false,
            )
            .min_size(vec2(24.0, 24.0)),
        );
        prev_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, has_matches, previous_label));
        record_find_widget(
            ui,
            meta,
            &prev_resp,
            FindWidgetMeta { widget_id: "sheet_find.prev", role: "button", label: previous_label, value: None, enabled: has_matches },
        );
        if prev_resp.clicked() {
            state.step_prev(match_count);
        }
        let _ = crate::egui_shell::ui_kit::show_tooltip(
            &prev_resp,
            tokens,
            crate::egui_shell::ui_kit::TooltipSpec::new(&format!("{previous_label} (Shift+Enter)")),
        );

        let next_resp = ui.add_enabled(
            has_matches,
            crate::egui_shell::ui_kit::egui_button(
                ui,
                RichText::new("↓").size(tokens.metrics.font_ui_body_pt),
                crate::egui_shell::ui_kit::ButtonRole::Ghost,
                false,
            )
            .min_size(vec2(24.0, 24.0)),
        );
        next_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, has_matches, next_label));
        record_find_widget(
            ui,
            meta,
            &next_resp,
            FindWidgetMeta { widget_id: "sheet_find.next", role: "button", label: next_label, value: None, enabled: has_matches },
        );
        if next_resp.clicked() {
            state.step_next(match_count);
        }
        let _ = crate::egui_shell::ui_kit::show_tooltip(
            &next_resp,
            tokens,
            crate::egui_shell::ui_kit::TooltipSpec::new(&format!("{next_label} (Enter)")),
        );

        if render_toggle_pill(ui, "sheet_find.match_case", "Aa", crate::i18n::tr(locale, "find.match_case"), &mut state.match_case, tokens, meta) {
            out.query_or_toggle_changed = true;
        }
        if render_toggle_pill(
            ui,
            "sheet_find.entire_cell",
            "[]",
            crate::i18n::tr(locale, "find.match_entire_cell"),
            &mut state.match_entire_cell,
            tokens,
            meta,
        ) {
            out.query_or_toggle_changed = true;
        }
        if flags.is_result_sheet
            && render_toggle_pill(
                ui,
                "sheet_find.all_tabs",
                crate::i18n::tr(locale, "find.all_tabs"),
                crate::i18n::tr(locale, "find.all_tabs_tip"),
                &mut state.all_result_tabs,
                tokens,
                meta,
            )
        {
            out.query_or_toggle_changed = true;
        }
        if flags.is_data_sheet {
            let repl_resp = ui.add_sized(
                vec2(0.0, 24.0),
                crate::egui_shell::ui_kit::egui_button(
                    ui,
                    RichText::new(replace_label).size(tokens.metrics.font_ui_body_pt),
                    crate::egui_shell::ui_kit::ButtonRole::Ghost,
                    false,
                ),
            );
            repl_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, true, replace_label));
            record_find_widget(
                ui,
                meta,
                &repl_resp,
                FindWidgetMeta { widget_id: "sheet_find.replace", role: "button", label: replace_label, value: None, enabled: true },
            );
            if repl_resp.clicked() {
                let initial_query = (!state.query.is_empty()).then(|| state.query.clone());
                intents.push(UiIntent::OpenFindReplace { initial_query });
                state.close();
                out.replace_requested = true;
            }
        }

        let (_, close_alloc) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
        let close_resp = crate::egui_shell::ui_kit::paint_icon_button_named(
            ui,
            close_alloc,
            crate::egui_shell::icons::IconId::X,
            "Close Find Bar",
            "Close (Esc)",
            false,
        );
        record_find_widget(
            ui,
            meta,
            &close_resp,
            FindWidgetMeta { widget_id: "sheet_find.close", role: "button", label: "Close Find Bar", value: None, enabled: true },
        );
        if close_resp.clicked() {
            state.close();
        }
    });
    out
}

fn handle_find_bar_keys(ctx: &egui::Context, query_focused: bool, match_count: usize, state: &mut SheetFindBarState) {
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        state.close();
        return;
    }
    if !query_focused {
        return;
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::SHIFT, Key::Enter) {
        state.step_prev(match_count);
    } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter) {
        state.step_next(match_count);
    }
}

/// Sheet-level context passed to [`render_sheet_find_bar`].
pub struct SheetFindBarContext {
    pub anchor_rect: Rect,
    pub is_data_sheet: bool,
    pub is_result_sheet: bool,
    pub match_count: usize,
}

/// Render the non-blocking floating in-sheet Find bar anchored top-right inside `sheet.anchor_rect`.
///
/// Returns `true` while the Find bar remains open (`state.open`), and `false` once dismissed via
/// `Esc`, `×`, or the `Replace…` handoff (`UiIntent::OpenFindReplace`).
pub fn render_sheet_find_bar(
    ctx: &egui::Context,
    sheet: SheetFindBarContext,
    state: &mut SheetFindBarState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let SheetFindBarContext { anchor_rect, is_data_sheet, is_result_sheet, match_count } = sheet;
    if !state.open || !anchor_rect.is_positive() {
        clear_active_find_locale();
        return false;
    }
    if is_data_sheet
        && let Some(ref sid) = state.last_sheet_id
        && active_find_locale_for(sid).is_none()
        && set_active_find_locale(sid, &LocalePreset::for_locale(tokens.locale))
    {
        ctx.request_repaint();
    }
    state.sync_match_count(match_count);

    let query_id = Id::unique("egui_shell.sheet_find.query");
    let query_focused = ctx.memory(|m| m.focused()) == Some(query_id);
    handle_find_bar_keys(ctx, query_focused, match_count, state);
    if !state.open {
        return false;
    }

    let est_w = if is_data_sheet || is_result_sheet { 480.0_f32 } else { 400.0_f32 };
    let bar_w = est_w.min((anchor_rect.width() - 16.0).max(240.0));
    let pos_x = (anchor_rect.right() - bar_w - 12.0).max(anchor_rect.left() + 8.0);
    let pos_y = anchor_rect.top() + 8.0;

    let mut outcome = FindBarRowOutcome { replace_requested: false, query_or_toggle_changed: false };
    let area_id = Id::unique("egui_shell.sheet_find.area");
    egui::Area::new(area_id).fixed_pos(pos2(pos_x, pos_y)).order(Order::Foreground).fade_in(false).show(ctx, |ui| {
        egui::Frame::popup(ui.style())
            .fill(tokens.panel_bg)
            .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
            .corner_radius(CornerRadius::same(tokens.metrics.radius_lg))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                outcome = render_find_bar_controls(
                    ui,
                    FindBarRowFlags { is_data_sheet, is_result_sheet, match_count, query_id },
                    state,
                    tokens,
                    meta,
                    intents,
                );
            });
    });

    if outcome.query_or_toggle_changed {
        state.active_match_index = 0;
        if !state.query.is_empty() {
            state.pending_scroll_to_active = true;
        }
    }

    state.open
}
