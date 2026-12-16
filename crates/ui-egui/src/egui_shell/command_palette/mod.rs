//! Native `egui` `Cmd/Ctrl+K` Command Palette modal overlay (`docs/planning/gui-layout-spec.md` §3, `R15.3`, `R36.6`).

use curvebook_math::SafeClamp;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_engine::cmd as engine_cmd;
use egui::{Color32, CornerRadius, FontId, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::control_io::host_routing::{
    build_brush_point_params, build_canvas_preset_params, build_shared_sheet_engine_params, build_sort_rows_params, cycling_ui_command_params,
    resolve_data_sheet_id, resolve_graph_sheet_id, resolve_layout_sheet_id, resolve_mv_sheet_id, resolve_renderable_sheet_id,
    resolve_result_sheet_id, resolve_sheet_target, shared_engine_to_ui_route, sheet_id_obj_or_empty as sheet_id_param, ui_command_sheet_target,
};
use crate::dialogs_canvas::{CommandOrigin, CommandPaletteEntry};
use crate::egui_shell::app_modals::PreferencesCategory;
use crate::egui_shell::transform_modals::TransformModalKind;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens, UiIntent};
use crate::grid_view::ImportOriginKind;
use crate::inspect::ZLayer;
use crate::menus::format_shortcut_for_platform;
use crate::search_engine::{
    SearchRecents, SearchScopeFilter, UnifiedQueryCache, UnifiedSearchAction, UnifiedSearchItem, UnifiedSearchKind, compute_ghost_completion,
    parse_scoped_query,
};
use crate::tr;

#[cfg(test)]
mod tests;

/// Ten Monty Python-inspired empty-state quips rotated deterministically per normalized query.
pub(crate) const SEARCH_EMPTY_QUIPS: [&str; 10] = [
    "Zero results? Luxury. In my day we got negative results.",
    "Always look on the bright side: zero results, zero false positives.",
    "The search engine responsible has been sacked.",
    "None shall match.",
    "Amongst our results are such diverse elements as\u{2026} none.",
    "No, sir. We don't have that one. Never have, in fact.",
    "Is this the right room for a result? I'm afraid not.",
    "No results. Bring us\u{2026} a shrubbery. Or a shorter search term.",
    "Not even a wafer-thin result.",
    "It's only a model\u{2026} and we didn't find that one either.",
];

/// Muted explanatory sub-line shown below the empty-state quip.
pub(crate) const SEARCH_EMPTY_SUBTITLE: &str = "No matching results. Try rephrasing or a shorter term.";

/// Layout outcome returned by [`paint_unified_search_row_content`] for accessibility and `ui_inspect`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PaintedSearchRow {
    pub title_ellipsized: bool,
    pub subtitle_visible: bool,
    pub subtitle_ellipsized: bool,
}

/// Canonical two-line Command Palette row height derived from design tokens (`I4.3`, `R36.6`).
#[must_use]
pub(crate) fn palette_two_line_row_height(tokens: &Tokens) -> f32 {
    tokens.metrics.line_height_ui_body_pt + tokens.metrics.line_height_ui_small_pt + tokens.metrics.space_sm + tokens.metrics.space_xs
}

/// Deterministically select one of [`SEARCH_EMPTY_QUIPS`] using a 64-bit FNV-1a hash over the
/// normalized query so the quip never flickers across frames and is reproducible across runs.
#[must_use]
pub(crate) fn select_empty_search_quip(query: &str) -> &'static str {
    let norm = crate::search_match::normalize_text(query);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in norm.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    #[allow(clippy::cast_possible_truncation)]
    let idx = (hash as usize) % SEARCH_EMPTY_QUIPS.len();
    SEARCH_EMPTY_QUIPS.get(idx).copied().unwrap_or("None shall match.")
}

/// Render the branded zero-results empty state for both the `Cmd/Ctrl+K` Command Palette
/// (`compact = false`, vertically centered) and the Top-Chrome Quick Search dropdown (`compact = true`).
pub(crate) fn render_search_empty_state(ui: &mut egui::Ui, tokens: &Tokens, query: &str, compact: bool) {
    render_search_empty_state_with_quip(ui, tokens, select_empty_search_quip(query), compact);
}

fn render_search_empty_state_with_quip(ui: &mut egui::Ui, tokens: &Tokens, quip: &str, compact: bool) {
    let avail = ui.available_size();
    let tight = compact || avail.y < 120.0;
    let mark_size = if tight { super::brand::TOOLBAR_MARK_SIZE } else { super::brand::WELCOME_MARK_SIZE };
    let gap_logo = if tight { 6.0 } else { 8.0 };
    let gap_text = if tight { 2.0 } else { 4.0 };
    let headline_lines = if avail.x < 420.0 { 2.0 } else { 1.0 };
    let est_content_h =
        mark_size.y + gap_logo + (tokens.metrics.font_ui_body_pt + 4.0) * headline_lines + gap_text + tokens.metrics.font_ui_small_pt + 4.0;

    ui.vertical_centered(|ui| {
        let top_pad = if compact { 4.0 } else { ((avail.y - est_content_h) * 0.42).max(4.0) };
        ui.add_space(top_pad);
        let (mark_rect, _) = ui.allocate_exact_size(mark_size, Sense::hover());
        super::brand::paint_mark(ui, mark_rect);
        ui.add_space(gap_logo);
        ui.add(egui::Label::new(egui::RichText::new(quip).size(tokens.metrics.font_ui_body_pt).color(tokens.text_primary)).wrap());
        ui.add_space(gap_text);
        ui.add(egui::Label::new(egui::RichText::new(SEARCH_EMPTY_SUBTITLE).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted)).wrap());
        if compact {
            ui.add_space(4.0);
        }
    });
}

/// Persistent `egui_shell` state for the `Cmd/Ctrl+K` Command Palette overlay.
///
/// Search text (`query`) and selection (`selected_index`) live solely on
/// [`crate::dialogs_canvas::CommandPaletteState`] (`app.canvas_dialogs.command_palette`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandPaletteEguiState {
    pub hovered_index: Option<usize>,
    pub just_opened: bool,
    query_cache: UnifiedQueryCache,
}

/// Per-frame layout & backdrop capture report emitted by [`render_command_palette`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandPaletteFrameReport {
    pub dialog_rect_pt: Option<egui::Rect>,
    pub outside_click_captured: bool,
    pub outside_wheel_captured: bool,
    pub match_count: usize,
}

/// Collect each command's verbatim localized menu label from [`crate::menus::curated_menu_bar`]
/// (`docs/interface-design.md` I6.1).
fn curated_menu_labels(app: &UiApp) -> HashMap<&'static str, &'static str> {
    let mut map = HashMap::new();
    for sec in crate::menus::curated_menu_bar(app) {
        for tip in sec.flat_actions() {
            let static_label = match tip.localized_label {
                std::borrow::Cow::Borrowed(s) => s,
                std::borrow::Cow::Owned(_) => crate::i18n::command_label(&app.locale, tip.command_id, tip.label),
            };
            map.entry(tip.command_id).or_insert(static_label);
        }
    }
    // Include OS-adaptive app-menu items (`app.preferences`, `app.about`, `app.quit`) even when
    // `app.host_draws_menu_bar == true` on macOS, so the Command Palette always shows their
    // verbatim menu label.
    map.entry("app.preferences").or_insert(app.tr("menu.edit.settings"));
    map.entry("app.about").or_insert(app.tr("menu.help.about"));
    map.entry("app.quit").or_insert(app.tr("menu.file.quit"));
    map
}

/// Filter and rank live Engine + UI commands matching `query` via `app.canvas_dialogs.command_palette`.
///
/// Every command surfaced in the curated menu bar displays its verbatim localized menu label
/// (`docs/interface-design.md` I6.1). Parameterised commands that have a dialog or active-sheet
/// route are retained and dispatched through that route; low-level parameterised commands that
/// cannot run from `{}` without extra interactive arguments are hidden (`R15-GUI-18`).
#[must_use]
pub fn filter_palette_commands(app: &UiApp, query: &str, max_rows: usize) -> Vec<CommandPaletteEntry> {
    let menu_labels = curated_menu_labels(app);
    let mut palette = app.canvas_dialogs.command_palette.clone();
    palette.sync_shortcuts(&app.shortcuts);
    palette.query = query.trim().to_owned();
    let mut entries: Vec<CommandPaletteEntry> = palette
        .matches_with_menu_labels(Some(app.session()), &app.shortcuts, &menu_labels, &app.locale)
        .into_iter()
        .filter(|entry| entry.id == "sheet.delete" || resolve_palette_route(app, entry.id, matches!(entry.origin, CommandOrigin::Ui)).is_some())
        .map(|mut entry| {
            entry.enabled &= entry.id != "ui.result.applyRemediation";
            entry
        })
        .collect();
    entries.truncate(max_rows.max(1));
    entries
}

/// Render the unified `Cmd/Ctrl+K` Command Palette overlay (`ZLayer::ModalDialog`) with `100%`
/// `ZLayer::ModalBackdrop` click + wheel capture, scope filter pills, inline ghost-text `Tab`
/// completion, category badges, persistent two-line descriptions (`I4.3`), match-span highlighting,
/// and `ArrowUp`/`ArrowDown`/`Enter`/`Esc` keyboard navigation.
pub fn render_command_palette(
    ctx: &egui::Context,
    app: &UiApp,
    state: &mut CommandPaletteEguiState,
    recents: &SearchRecents,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> CommandPaletteFrameReport {
    let mut report = CommandPaletteFrameReport::default();
    let screen_rect = ctx.content_rect();
    let scrim = tokens.scrim;

    let backdrop_resp = egui::Area::new(Id::unique("egui_shell.palette.backdrop"))
        .fixed_pos(screen_rect.min)
        .order(Order::Middle)
        .fade_in(false)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen_rect.size(), Sense::click_and_drag());
            ui.painter().rect_filled(rect, CornerRadius::ZERO, scrim);
            resp
        })
        .inner;

    meta.record(FrameInspectNodeMeta {
        egui_id: backdrop_resp.id,
        accesskit_id: backdrop_resp.id.accesskit_id(),
        widget_id: String::from("modal.backdrop"),
        role: String::from("backdrop"),
        label: String::from("Command Palette Backdrop"),
        command_id: None,
        value: None,
        enabled: true,
        disabled_reason: None,
        unclipped_rect: screen_rect,
        clipped_rect: screen_rect,
        z_layer: ZLayer::ModalBackdrop,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });

    if backdrop_resp.clicked() {
        report.outside_click_captured = true;
        intents.push(UiIntent::SetPaletteOpen { open: false });
    }

    let mut query = app.canvas_dialogs.command_palette.query.clone();
    let mut selected_index = app.canvas_dialogs.command_palette.selected_index;
    if state.just_opened {
        state.hovered_index = None;
    }

    let mut items = state.query_cache.query(app, &query, 24, recents);
    report.match_count = items.len();
    clamp_palette_selection(&mut selected_index, state, items.len());

    let query_widget_id = Id::unique("egui_shell.palette.query");
    let query_focused = ctx.memory(|m| m.focused()) == Some(query_widget_id);
    let ghost_suffix = compute_ghost_completion(&query, ghost_target_item(&items, selected_index));
    let key_nav = consume_palette_keys(
        ctx,
        PaletteKeyNavInput { app, items: &items, ghost_suffix: ghost_suffix.as_deref(), query_focused },
        &mut query,
        &mut selected_index,
        intents,
    );
    if key_nav.accepted_ghost {
        push_palette_query_patch(&query, intents);
        items = state.query_cache.query(app, &query, 24, recents);
        report.match_count = items.len();
        clamp_palette_selection(&mut selected_index, state, items.len());
    }

    let top_offset = (screen_rect.height() * 0.10).clamp_or_lo(16.0, 56.0);
    let card_w = (screen_rect.width() - 32.0).clamp_or_lo(280.0, 600.0);
    let card_h = (screen_rect.height() - top_offset - 16.0).clamp_or_lo(180.0, 460.0);

    let win_resp = egui::Window::new(tr(&app.locale, "inspector.command_palette"))
        .id(Id::unique("egui_shell.command_palette.window"))
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .fade_in(false)
        .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, top_offset))
        .fixed_size(Vec2::new(card_w, card_h))
        .order(Order::Foreground)
        .frame(
            egui::Frame::NONE
                .fill(tokens.surface_card)
                .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, super::ui_kit::float_edge_color(tokens)))
                .shadow(tokens.elevation_modal.ambient)
                .corner_radius(CornerRadius::same(tokens.metrics.radius_lg))
                .inner_margin(egui::Margin::same(tokens.metrics.space_lg as i8)),
        )
        .show(ctx, |ui| {
            let prev_query = query.clone();
            let plat_shortcut = format_shortcut_for_platform(app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"));
            let hint = format!("Search sheets, analyses, equations, commands ({plat_shortcut})");
            let query_resp = super::ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add(super::ui_kit::singleline_text_edit(&mut query).id(query_widget_id).hint_text(hint).desired_width(f32::INFINITY))
            });
            if state.just_opened {
                query_resp.request_focus();
                state.just_opened = false;
            }
            if query != prev_query {
                push_palette_query_patch(&query, intents);
                items = state.query_cache.query(app, &query, 24, recents);
                report.match_count = items.len();
                selected_index = items.iter().position(|r| r.enabled).unwrap_or(0);
            }
            if let Some(suffix) = compute_ghost_completion(&query, ghost_target_item(&items, selected_index)) {
                paint_inline_ghost_completion(ui, &query_resp, &query, &suffix, tokens);
            }
            meta.record_response(
                ui,
                &query_resp,
                FrameInspectEntryInput {
                    widget_id: "palette.query",
                    role: "textbox",
                    label: "Search commands",
                    command_id: None,
                    value: Some(json!(query)),
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::ModalDialog,
                    ellipsized: false,
                    full_label: None,
                },
            );

            ui.add_space(tokens.metrics.space_xs);
            if render_palette_scope_pills(ui, &mut query, tokens, meta) {
                push_palette_query_patch(&query, intents);
                items = state.query_cache.query(app, &query, 24, recents);
                report.match_count = items.len();
                selected_index = items.iter().position(|r| r.enabled).unwrap_or(0);
                query_resp.request_focus();
            }

            ui.separator();
            let footer_h = tokens.metrics.panel_header_h + tokens.metrics.space_xxs;
            let list_h = (ui.available_height() - footer_h).max(tokens.metrics.panel_header_h + tokens.metrics.space_xl + tokens.metrics.space_sm);
            let palette_row_h = palette_two_line_row_height(tokens);
            ui.allocate_ui(Vec2::new(ui.available_width(), list_h), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if items.is_empty() {
                    render_search_empty_state(ui, tokens, &query, false);
                } else {
                    let saved_scroll = super::ui_kit::apply_muted_scroll_visuals(ui, tokens);
                    egui::ScrollArea::vertical().id_salt("egui_shell.palette.scroll").animated(false).auto_shrink([false, false]).show_rows(
                        ui,
                        palette_row_h,
                        items.len(),
                        |ui, row_range| {
                            saved_scroll.restore(ui);
                            if key_nav.moved {
                                #[allow(clippy::cast_precision_loss)]
                                let y = ui.min_rect().top() + (selected_index as f32 - row_range.start as f32) * palette_row_h;
                                let target = egui::Rect::from_min_size(
                                    egui::pos2(ui.min_rect().left(), y),
                                    Vec2::new(ui.available_width().max(1.0), palette_row_h),
                                );
                                ui.scroll_to_rect(target, Some(egui::Align::Center));
                            }
                            render_palette_rows(
                                ui,
                                PaletteRowsRenderCtx { app, items: &items, row_range, row_h: palette_row_h, tokens },
                                state,
                                &mut selected_index,
                                meta,
                                intents,
                            );
                        },
                    );
                    saved_scroll.restore(ui);
                }
            });

            ui.separator();
            render_palette_footer(ui, app, items.get(selected_index), tokens);
        });

    if selected_index != app.canvas_dialogs.command_palette.selected_index {
        intents.push(UiIntent::SetCommandPaletteSelection { selected_index });
    }

    if let Some(inner) = win_resp {
        let dialog_rect = inner.response.rect;
        report.dialog_rect_pt = Some(dialog_rect);
        meta.record(FrameInspectNodeMeta {
            egui_id: inner.response.id,
            accesskit_id: inner.response.id.accesskit_id(),
            widget_id: String::from("palette.dialog"),
            role: String::from("dialog"),
            label: tr(&app.locale, "inspector.command_palette").to_owned(),
            command_id: None,
            value: Some(json!(selected_index)),
            enabled: true,
            disabled_reason: None,
            unclipped_rect: dialog_rect,
            clipped_rect: dialog_rect,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
            action_rank: None,
        });
        capture_outside_pointer_and_wheel(ctx, dialog_rect, &mut report);
    }

    report
}

struct PaletteKeyNavResult {
    moved: bool,
    accepted_ghost: bool,
}

fn clamp_palette_selection(selected_index: &mut usize, state: &mut CommandPaletteEguiState, item_count: usize) {
    if item_count == 0 {
        *selected_index = 0;
        state.hovered_index = None;
    } else if *selected_index >= item_count {
        *selected_index = item_count - 1;
    }
}

struct PaletteKeyNavInput<'a> {
    app: &'a UiApp,
    items: &'a [UnifiedSearchItem],
    ghost_suffix: Option<&'a str>,
    query_focused: bool,
}

fn consume_palette_keys(
    ctx: &egui::Context,
    input: PaletteKeyNavInput<'_>,
    query: &mut String,
    selected_index: &mut usize,
    intents: &mut PendingUiIntents,
) -> PaletteKeyNavResult {
    let PaletteKeyNavInput { app, items, ghost_suffix, query_focused } = input;
    let mut moved = false;
    let mut accepted_ghost = false;
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::SetPaletteOpen { open: false });
        return PaletteKeyNavResult { moved, accepted_ghost };
    }
    if let Some(suffix) = ghost_suffix
        && !suffix.is_empty()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Tab)
    {
        query.push_str(suffix);
        accepted_ghost = true;
        return PaletteKeyNavResult { moved, accepted_ghost };
    }
    let home_end_nav_allowed = !query_focused || query.is_empty();
    if !items.is_empty() {
        if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::ArrowDown) {
            *selected_index = (*selected_index + 1) % items.len();
            moved = true;
        } else if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::ArrowUp) {
            *selected_index = if *selected_index == 0 { items.len() - 1 } else { *selected_index - 1 };
            moved = true;
        } else if home_end_nav_allowed && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Home) {
            *selected_index = 0;
            moved = true;
        } else if home_end_nav_allowed && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::End) {
            *selected_index = items.len() - 1;
            moved = true;
        }
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
        && let Some(item) = items.get(*selected_index)
        && item.enabled
    {
        commit_unified_search_item(app, item, intents);
    }
    PaletteKeyNavResult { moved, accepted_ghost }
}

const SCOPE_PILLS: [(SearchScopeFilter, &str, &str); 5] = [
    (SearchScopeFilter::All, "All", "palette.scope.all"),
    (SearchScopeFilter::Sheets, "@ Sheets", "palette.scope.sheets"),
    (SearchScopeFilter::AnalysesAndEquations, "= Analyses & Eq", "palette.scope.analyses"),
    (SearchScopeFilter::Commands, "> Commands", "palette.scope.commands"),
    (SearchScopeFilter::Columns, "# Columns", "palette.scope.columns"),
];

fn apply_scope_filter_prefix(query: &mut String, target: SearchScopeFilter) {
    let (_, effective) = parse_scoped_query(query);
    let body = effective.to_owned();
    match target.prefix() {
        Some(prefix) => {
            if body.is_empty() {
                *query = prefix.to_string();
            } else {
                *query = format!("{prefix}{body}");
            }
        }
        None => *query = body,
    }
}

fn render_palette_scope_pills(ui: &mut egui::Ui, query: &mut String, tokens: &Tokens, meta: &mut FrameInspectMeta) -> bool {
    let (active_scope, _) = parse_scoped_query(query);
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (scope, label, wid) in SCOPE_PILLS {
            let selected = active_scope == scope;
            let (_, clicked) = super::ui_kit::toggle_button(
                ui,
                tokens,
                Some(meta),
                super::ui_kit::ButtonSpec {
                    widget_id: wid,
                    role: "button",
                    a11y_selectable: true,
                    width: super::ui_kit::ButtonWidth::FitText { min_w: 32.0, max_w: f32::INFINITY, pad_x: 16.0 },
                    height: tokens.metrics.min_hit_target_pt,
                    font_size: tokens.metrics.font_ui_small_pt,
                    radius: Some(tokens.metrics.radius_md),
                    selected,
                    enabled: true,
                    value: Some(json!(selected)),
                    z_layer: ZLayer::ModalDialog,
                    ..super::ui_kit::ButtonSpec::new(label)
                },
            );
            if clicked && !selected {
                apply_scope_filter_prefix(query, scope);
                changed = true;
            }
        }
    });
    changed
}

/// Paint inline ghost-text completion suffix right after the typed characters in a `TextEdit`.
pub(crate) fn paint_inline_ghost_completion(ui: &egui::Ui, text_edit_resp: &egui::Response, typed_query: &str, ghost_suffix: &str, tokens: &Tokens) {
    if typed_query.is_empty() || ghost_suffix.is_empty() {
        return;
    }
    let font_id = ui.style().text_styles.get(&egui::TextStyle::Body).cloned().unwrap_or_else(|| FontId::proportional(tokens.metrics.font_ui_body_pt));
    let typed_galley = ui.painter().layout_no_wrap(typed_query.to_owned(), font_id.clone(), tokens.text_primary);
    let ghost_color = tokens.text_muted.gamma_multiply(0.65);
    let inner_clip = text_edit_resp.rect.shrink2(Vec2::new(4.0, 2.0)).intersect(ui.clip_rect());
    let start_x = text_edit_resp.rect.left() + 4.0 + typed_galley.size().x;
    let avail_w = inner_clip.right() - start_x;
    if avail_w < 10.0 {
        return;
    }
    let (ghost_galley, _) = layout_palette_line(ui.painter(), ghost_suffix, avail_w, ghost_color, font_id.size);
    let pos = Pos2::new(start_x, super::ui_kit::centered_singleline_text_y(ui.painter(), text_edit_resp.rect, &ghost_galley));
    ui.painter().with_clip_rect(inner_clip).galley(pos, ghost_galley, ghost_color);
}

/// Build a single-line [`egui::text::LayoutJob`] highlighting UTF-8 byte `spans` in `text`.
pub(crate) fn layout_highlighted_search_title(
    painter: &egui::Painter,
    text: &str,
    spans: &[Range<usize>],
    max_width: f32,
    base_color: Color32,
    highlight_color: Color32,
    font_size: f32,
) -> (Arc<egui::Galley>, bool) {
    let mut job = egui::text::LayoutJob::default();
    let base_fmt = egui::TextFormat::simple(FontId::proportional(font_size), base_color);
    let hi_font = if super::fonts::has_bold_font(painter.ctx()) {
        FontId::new(font_size, egui::FontFamily::Name(Arc::from(super::fonts::BOLD_FONT_FAMILY)))
    } else {
        FontId::proportional(font_size)
    };
    let mut hi_fmt = egui::TextFormat::simple(hi_font, highlight_color);
    hi_fmt.background = highlight_color.gamma_multiply(0.14);

    let mut cursor = 0_usize;
    for span in spans {
        let start = span.start.min(text.len());
        let end = span.end.min(text.len());
        if start >= end || start < cursor || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        if let Some(prefix) = text.get(cursor..start)
            && !prefix.is_empty()
        {
            job.append(prefix, 0.0, base_fmt.clone());
        }
        if let Some(matched) = text.get(start..end)
            && !matched.is_empty()
        {
            job.append(matched, 0.0, hi_fmt.clone());
        }
        cursor = end;
    }
    if let Some(tail) = text.get(cursor..)
        && !tail.is_empty()
    {
        job.append(tail, 0.0, base_fmt);
    }
    if job.sections.is_empty() {
        job.append(text, 0.0, egui::TextFormat::simple(FontId::proportional(font_size), base_color));
    }
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(8.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    let ellipsized = galley.elided;
    (galley, ellipsized)
}

const fn category_badge_tone(kind: UnifiedSearchKind) -> crate::egui_shell::ui_kit::StatusBadgeTone {
    use crate::egui_shell::ui_kit::StatusBadgeTone;
    match kind {
        UnifiedSearchKind::Analysis | UnifiedSearchKind::Equation => StatusBadgeTone::Provenance,
        UnifiedSearchKind::Column => StatusBadgeTone::Warning,
        UnifiedSearchKind::Recent | UnifiedSearchKind::Sheet | UnifiedSearchKind::Command => StatusBadgeTone::Neutral,
    }
}

/// Paint a unified search item row (category badge + match-highlighted title + persistent subtitle
/// + shortcut pill) into `rect`, returning title/subtitle ellipsization and visibility flags.
///
/// In standard two-line Command Palette rows (`rect.height() >= 38.0`), the title occupies Line 1
/// and the description (`item.subtitle`) always renders cleanly on Line 2 even when the title
/// ellipsizes (`I4.3`, `R36.6`). In compact single-line dropdowns (`rect.height() < 38.0`), a long
/// title reserves a trailing budget for the subtitle instead of silently dropping it.
pub(crate) fn paint_unified_search_row_content(ui: &egui::Ui, rect: Rect, item: &UnifiedSearchItem, tokens: &Tokens) -> PaintedSearchRow {
    let m = tokens.metrics;
    let row_clip = rect.shrink2(Vec2::new(m.space_xs, m.space_xxs)).intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(row_clip);
    let two_line = !item.subtitle.is_empty() && rect.height() >= 38.0;

    // 1. Category badge on Rail 1 (canonical `status_badge` tint + HighContrast outline)
    let badge_tone = category_badge_tone(item.kind);
    let (badge_fg, _) = badge_tone.colors(tokens);
    let (badge_galley, _) = layout_palette_line(ui.painter(), &item.category_badge, 66.0, badge_fg, m.font_ui_small_pt);
    let badge_w = (badge_galley.size().x + m.space_sm * 2.0).clamp_or_lo(42.0, 72.0);
    let badge_h = m.line_height_ui_body_pt;
    let badge_rect = Rect::from_min_size(Pos2::new(rect.left() + m.space_sm, (rect.center().y - badge_h * 0.5).round()), Vec2::new(badge_w, badge_h));
    crate::egui_shell::ui_kit::paint_status_badge_in_rect(
        &painter,
        badge_rect,
        tokens,
        crate::egui_shell::ui_kit::StatusBadgeSpec::new(&item.category_badge, badge_tone),
    );

    // 2. Optional trailing shortcut pill on Rail 3
    let mut right_limit = rect.right() - m.space_md;
    if !item.shortcut.is_empty() {
        let plat_sc = format_shortcut_for_platform(&item.shortcut);
        let (sc_galley, _) = layout_palette_line(ui.painter(), &plat_sc, 96.0, tokens.text_muted, crate::egui_shell::fonts::SHORTCUT_PILL_FONT_PT);
        let pill_w = sc_galley.size().x + m.space_md + m.space_xxs;
        let pill_h = m.line_height_ui_title_pt;
        let pill_rect = Rect::from_min_size(
            Pos2::new((right_limit - pill_w).max(badge_rect.right() + 40.0), (rect.center().y - pill_h * 0.5).round()),
            Vec2::new(pill_w, pill_h),
        );
        painter.rect_filled(pill_rect, CornerRadius::same(m.radius_sm), tokens.panel_bg);
        painter.rect_stroke(pill_rect, CornerRadius::same(m.radius_sm), Stroke::new(m.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        painter.galley(
            Pos2::new(pill_rect.center().x - sc_galley.size().x * 0.5, pill_rect.center().y - sc_galley.size().y * 0.5),
            sc_galley,
            tokens.text_muted,
        );
        right_limit = pill_rect.left() - m.space_md;
    }

    // 3. Rail 2: aligned title + persistent muted description
    let fixed_badge_rail = if two_line && rect.width() >= 260.0 { 72.0 } else { badge_w };
    let text_left = rect.left() + m.space_sm + fixed_badge_rail + m.space_md;
    let avail_w = (right_limit - text_left).max(40.0);
    let title_color = if item.enabled { tokens.text_strong } else { tokens.text_disabled };
    let hi_color = if item.enabled { tokens.text_strong } else { tokens.text_disabled };
    let sub_color = if item.enabled { tokens.text_muted } else { tokens.text_disabled };

    if two_line {
        let (title_galley, title_ellipsized) =
            layout_highlighted_search_title(ui.painter(), &item.title, &item.match_spans, avail_w, title_color, hi_color, m.font_ui_body_pt);
        let (sub_galley, subtitle_ellipsized) = layout_palette_line(ui.painter(), &item.subtitle, avail_w, sub_color, m.font_ui_small_pt);
        let line_gap = m.space_xxs;
        let total_h = title_galley.size().y + line_gap + sub_galley.size().y;
        let title_y = (rect.center().y - total_h * 0.5).max(rect.top() + m.space_xxs).round();
        let sub_y = (title_y + title_galley.size().y + line_gap).round();
        painter.galley(Pos2::new(text_left, title_y), title_galley, title_color);
        painter.galley(Pos2::new(text_left, sub_y), sub_galley, sub_color);
        return PaintedSearchRow { title_ellipsized, subtitle_visible: true, subtitle_ellipsized };
    }

    if item.subtitle.is_empty() {
        let (title_galley, title_ellipsized) =
            layout_highlighted_search_title(ui.painter(), &item.title, &item.match_spans, avail_w, title_color, hi_color, m.font_ui_body_pt);
        painter.galley(Pos2::new(text_left, (rect.center().y - title_galley.size().y * 0.5).round()), title_galley, title_color);
        return PaintedSearchRow { title_ellipsized, subtitle_visible: false, subtitle_ellipsized: false };
    }

    // Compact single-line fallback: keep the brief description visible even when the title is long.
    let (full_title_galley, full_ellipsized) =
        layout_highlighted_search_title(ui.painter(), &item.title, &item.match_spans, avail_w, title_color, hi_color, m.font_ui_body_pt);
    let natural_sub_left = text_left + full_title_galley.size().x + m.space_md;
    let natural_sub_avail = right_limit - natural_sub_left;

    if !full_ellipsized && natural_sub_avail >= 48.0 {
        let sub_text = format!("· {}", item.subtitle);
        let (sub_galley, subtitle_ellipsized) = layout_palette_line(ui.painter(), &sub_text, natural_sub_avail, sub_color, m.font_ui_small_pt);
        painter.galley(Pos2::new(text_left, (rect.center().y - full_title_galley.size().y * 0.5).round()), full_title_galley, title_color);
        painter.galley(Pos2::new(natural_sub_left, (rect.center().y - sub_galley.size().y * 0.5).round()), sub_galley, sub_color);
        PaintedSearchRow { title_ellipsized: false, subtitle_visible: true, subtitle_ellipsized }
    } else if avail_w >= 110.0 {
        let sub_budget = (avail_w * 0.36).clamp_or_lo(44.0, 140.0);
        let title_budget = (avail_w - sub_budget - m.space_md).max(48.0);
        let (title_galley, title_ellipsized) =
            layout_highlighted_search_title(ui.painter(), &item.title, &item.match_spans, title_budget, title_color, hi_color, m.font_ui_body_pt);
        let sub_left = text_left + title_galley.size().x.min(title_budget) + m.space_md;
        let sub_avail = (right_limit - sub_left).max(36.0);
        let sub_text = format!("· {}", item.subtitle);
        let (sub_galley, subtitle_ellipsized) = layout_palette_line(ui.painter(), &sub_text, sub_avail, sub_color, m.font_ui_small_pt);
        painter.galley(Pos2::new(text_left, (rect.center().y - title_galley.size().y * 0.5).round()), title_galley, title_color);
        painter.galley(Pos2::new(sub_left, (rect.center().y - sub_galley.size().y * 0.5).round()), sub_galley, sub_color);
        PaintedSearchRow { title_ellipsized, subtitle_visible: true, subtitle_ellipsized }
    } else {
        painter.galley(Pos2::new(text_left, (rect.center().y - full_title_galley.size().y * 0.5).round()), full_title_galley, title_color);
        PaintedSearchRow { title_ellipsized: full_ellipsized, subtitle_visible: false, subtitle_ellipsized: false }
    }
}

struct PaletteRowsRenderCtx<'a> {
    app: &'a UiApp,
    items: &'a [UnifiedSearchItem],
    row_range: std::ops::Range<usize>,
    row_h: f32,
    tokens: &'a Tokens,
}

fn render_palette_rows(
    ui: &mut egui::Ui,
    ctx: PaletteRowsRenderCtx<'_>,
    state: &mut CommandPaletteEguiState,
    selected_index: &mut usize,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let PaletteRowsRenderCtx { app, items, row_range, row_h, tokens } = ctx;
    for idx in row_range {
        let Some(item) = items.get(idx) else {
            continue;
        };
        let is_selected = idx == *selected_index;
        let row_w = ui.available_width().max(120.0);
        let (slot_rect, slot_resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
        let visible_rect = slot_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
        if visible_rect.height() < 12.0 || visible_rect.width() < 12.0 {
            continue;
        }
        let rect = slot_rect.shrink2(Vec2::new(0.0, 1.0));
        let resp = ui.interact(rect, slot_resp.id.with(idx), if item.enabled { Sense::click() } else { Sense::hover() });
        if resp.hovered() {
            state.hovered_index = Some(idx);
        }

        let bg = if !item.enabled {
            if is_selected { tokens.panel_bg } else { Color32::TRANSPARENT }
        } else if is_selected {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            tokens.surface_bg
        };
        let border = if is_selected { Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent) } else { Stroke::NONE };
        let row_clip = rect.intersect(ui.clip_rect());
        let row_radius = CornerRadius::same(tokens.metrics.radius_sm);
        ui.painter().with_clip_rect(row_clip).rect_filled(rect, row_radius, bg);
        if border != Stroke::NONE {
            ui.painter().with_clip_rect(row_clip).rect_stroke(rect, row_radius, border, StrokeKind::Inside);
        }

        let row_paint = paint_unified_search_row_content(ui, rect, item, tokens);

        let command_id_opt = match &item.action {
            UnifiedSearchAction::RunCommand { command_id, .. } => Some(command_id.as_str()),
            _ => None,
        };
        let reason = (!item.enabled).then(|| disabled_reason_for_item(app, item));
        let ak_label = item.title.clone();
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, item.enabled, ak_label.clone()));
        let ak_desc = match (reason, item.subtitle.is_empty()) {
            (Some(rsn), false) => Some(format!("{} — {rsn}", item.subtitle)),
            (Some(rsn), true) => Some(rsn.to_owned()),
            (None, false) => Some(item.subtitle.clone()),
            (None, true) => None,
        };
        if let Some(desc) = ak_desc {
            ui.ctx().accesskit_node_builder(resp.id, |node| {
                node.set_description(desc);
            });
        }
        let wid = format!("palette.item.{idx}");
        meta.record_ranked_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label: &item.title,
                command_id: command_id_opt,
                value: row_paint.subtitle_visible.then(|| json!(item.subtitle)),
                enabled: item.enabled,
                disabled_reason: reason,
                z_layer: ZLayer::ModalDialog,
                ellipsized: row_paint.title_ellipsized,
                full_label: row_paint.title_ellipsized.then_some(item.title.as_str()),
            },
            crate::egui_shell::ActionRank::Secondary,
        );
        if reason.is_some() || row_paint.title_ellipsized || row_paint.subtitle_ellipsized {
            let mut tip = super::ui_kit::TooltipSpec::new(&item.title);
            if let Some(rsn) = reason {
                tip = tip.with_disabled_reason(rsn);
            } else if !item.subtitle.is_empty() {
                tip = tip.with_summary(&item.subtitle);
            }
            let _ =
                super::ui_kit::show_menu_item_tooltip(&resp, tokens, &item.title, row_paint.title_ellipsized || row_paint.subtitle_ellipsized, tip);
        }
        if resp.clicked() && item.enabled {
            *selected_index = idx;
            commit_unified_search_item(app, item, intents);
        }
    }
}

fn render_palette_footer(ui: &mut egui::Ui, app: &UiApp, selected: Option<&UnifiedSearchItem>, tokens: &Tokens) {
    let preview_w = ui.available_width().max(80.0);
    let (msg, color) = match selected {
        Some(item) if !item.enabled => {
            (format!("{}: {}", tr(&app.locale, "palette.disabled_prefix"), disabled_reason_for_item(app, item)), tokens.text_muted)
        }
        Some(item) if !item.subtitle.is_empty() => (format!("[{}] {} — {}", item.category_badge, item.title, item.subtitle), tokens.text_primary),
        _ => (String::from("↑↓ Navigate · Tab Autocomplete · Enter Execute · Esc Dismiss"), tokens.text_muted),
    };
    let (galley, _) =
        layout_palette_line(ui.painter(), &msg, (preview_w - tokens.metrics.space_md).max(40.0), color, tokens.metrics.font_ui_small_pt);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(preview_w, tokens.metrics.line_height_ui_title_pt), Sense::hover());
    ui.painter().with_clip_rect(rect).galley(
        Pos2::new(rect.left() + tokens.metrics.space_xxs, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

/// Resolve the localized actionable disabled reason for a [`UnifiedSearchItem`] in `app.locale`.
///
/// Routes every command through [`crate::menus::command_disabled_reason_for_app`] so menus and the
/// Command Palette share a single localized source of truth (`I5.9`, `R36.6`).
#[must_use]
pub(crate) fn disabled_reason_for_item(app: &UiApp, item: &UnifiedSearchItem) -> &'static str {
    match &item.action {
        UnifiedSearchAction::RunCommand { command_id, .. } => crate::menus::command_disabled_reason_for_app(app, command_id),
        UnifiedSearchAction::OpenAnalysis { .. } | UnifiedSearchAction::OpenEquation { .. } => tr(&app.locale, "nav.disabled_need_data"),
        _ => tr(&app.locale, "tooltip.disabled.select_command_sheet"),
    }
}

pub(crate) enum PaletteCommandRoute {
    UiCommand { command_id: String, params: Value },
    EngineCommand { command_id: String, params: Value },
    DirectIntent(UiIntent),
}

fn resolve_palette_ui_route(app: &UiApp, command_id: &str) -> Option<PaletteCommandRoute> {
    let doc = app.document();
    if let Some(params) = cycling_ui_command_params(app, command_id, None, false) {
        return Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params });
    }
    if let Some(target_kind) = ui_command_sheet_target(command_id) {
        let params = sheet_id_param(resolve_sheet_target(doc, target_kind));
        return Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params });
    }
    match command_id {
        "ui.event.dispatch" | "ui.screenshot" | "ui.result.applyRemediation" => None,
        "ui.canvas.applyPreset" => Some(PaletteCommandRoute::UiCommand {
            command_id: String::from("ui.canvas.applyPreset"),
            params: build_canvas_preset_params(resolve_renderable_sheet_id(doc), None, "SingleColumn88mm"),
        }),
        "ui.shortcut.set" => {
            Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenPreferences { category: Some(PreferencesCategory::KeyboardShortcuts) }))
        }
        "app.preferences" => Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenPreferences { category: None })),
        "ui.brush.point" => {
            Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.brush.point"), params: build_brush_point_params(app, false) })
        }
        "ui.table.sortRowsAsc" | "ui.table.sortRowsDesc" | "ui.table.sortByRowTitles" => {
            Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params: build_sort_rows_params(app, command_id, None) })
        }
        "ui.import.data.open" => Some(PaletteCommandRoute::DirectIntent(UiIntent::RequestSpreadsheetImport(
            crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::CommandPalette),
        ))),
        "ui.sheet.find" => {
            let searchable = doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some());
            searchable.then(|| PaletteCommandRoute::UiCommand { command_id: String::from("ui.sheet.find"), params: json!({}) })
        }
        _ => Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params: json!({}) }),
    }
}

fn ghost_target_item(items: &[UnifiedSearchItem], selected_index: usize) -> Option<&UnifiedSearchItem> {
    items.get(selected_index).filter(|r| r.enabled).or_else(|| items.iter().find(|r| r.enabled))
}

fn push_palette_query_patch(query: &str, intents: &mut PendingUiIntents) {
    intents.push(UiIntent::SetCommandPaletteQuery { query: query.to_owned() });
}

fn resolve_palette_dialog_engine_route(doc: &ProjectDocument, command_id: &str) -> Option<PaletteCommandRoute> {
    let ui_route =
        |ui_cmd: &str, sheet: Option<SheetId>| Some(PaletteCommandRoute::UiCommand { command_id: ui_cmd.to_owned(), params: sheet_id_param(sheet) });
    if let Some((ui_cmd, params)) = shared_engine_to_ui_route(doc, command_id, None) {
        return Some(PaletteCommandRoute::UiCommand { command_id: ui_cmd, params });
    }
    match command_id {
        "transform.run" => match resolve_data_sheet_id(doc) {
            Some(sheet_id) => {
                Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenTransformModal { sheet_id, kind: TransformModalKind::TransformValues }))
            }
            None => ui_route("ui.analyze.open", None),
        },
        "analysis.updateParams" => ui_route("ui.editParams.open", resolve_result_sheet_id(doc)),
        "analysis.retargetData" => match resolve_result_sheet_id(doc) {
            Some(result_sheet_id) => {
                Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenRetargetDialog { result_sheet_id, target_data_sheet_id: None }))
            }
            None => ui_route("ui.editParams.open", None),
        },
        "graph.applyStyleFrom" => ui_route("ui.applyStyleFrom.open", resolve_graph_sheet_id(doc)),
        "sheet.applyPipeline" => ui_route("ui.applyPipeline.open", resolve_data_sheet_id(doc)),
        "layout.equalizeScaling" => ui_route("ui.layout.equalizeScaling.open", resolve_layout_sheet_id(doc)),
        "table.setVariableRole" | "table.recodeLevels" | "table.setCategoricalOrder" => match resolve_mv_sheet_id(doc) {
            Some(sheet_id) => Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenManageVariables { sheet_id, column: None })),
            None => ui_route("ui.table.openFormulaBar", None),
        },
        "table.paste" => Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenImportWizard {
            origin: ImportOriginKind::Clipboard,
            is_live_link: false,
            target_sheet_id: resolve_data_sheet_id(doc),
        })),
        "table.pasteTranspose" => Some(PaletteCommandRoute::DirectIntent(UiIntent::GridPasteTransposeFromClipboard { start_coord: None })),
        "table.sortRows" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.table.sortRowsAsc"), params: json!({}) }),
        "table.pasteLink" => Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenImportWizard {
            origin: ImportOriginKind::Clipboard,
            is_live_link: true,
            target_sheet_id: resolve_data_sheet_id(doc),
        })),
        "ui.import.data.open" | "table.importCsv" | "table.importXlsx" => Some(PaletteCommandRoute::DirectIntent(
            UiIntent::RequestSpreadsheetImport(crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::CommandPalette)),
        )),
        "project.instantiateTemplate" | "sheet.createData" => Some(PaletteCommandRoute::DirectIntent(UiIntent::SetLauncherOpen { open: true })),
        "project.createCheckpoint" | "project.listCheckpoints" | "project.restoreCheckpoint" | "project.deleteCheckpoint" => {
            Some(PaletteCommandRoute::DirectIntent(UiIntent::OpenCheckpointsDialog))
        }
        "project.exportPzfx" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.export.pzfx.open"), params: json!({}) }),
        "project.exportPrism" => Some(PaletteCommandRoute::UiCommand { command_id: String::from("ui.export.archive.open"), params: json!({}) }),
        _ => None,
    }
}

fn resolve_palette_sheet_engine_route(doc: &ProjectDocument, command_id: &str) -> Option<PaletteCommandRoute> {
    if command_id == "sheet.delete" {
        return doc.active_sheet_id.clone().map(|sheet_id| PaletteCommandRoute::DirectIntent(UiIntent::RequestDeleteSheet { sheet_id }));
    }
    if let Ok(Some(params)) = build_shared_sheet_engine_params(doc, command_id, false) {
        return Some(PaletteCommandRoute::EngineCommand { command_id: command_id.to_owned(), params });
    }
    if crate::menus::is_desktop_host_routed_command(command_id) {
        return Some(PaletteCommandRoute::UiCommand { command_id: command_id.to_owned(), params: json!({}) });
    }
    None
}

fn is_palette_hidden_engine_command(command_id: &str) -> bool {
    matches!(
        command_id,
        "sheet.rename"
            | "sheet.reorder"
            | "project.saveTemplate"
            | "table.setCell"
            | "table.setCells"
            | "table.setXCells"
            | "table.clearCells"
            | "table.excludeCells"
            | "table.setRowTitles"
            | "table.setGroupTitles"
            | "table.setTitles"
            | "table.setSubcolumnTitles"
            | "info.setNote"
            | "info.setConstant"
            | "info.removeConstant"
            | "edit.pasteImage"
            | "edit.pasteResultTable"
            | "graph.insertImage"
            | "graph.updateImage"
            | "layout.insertImage"
            | "layout.updateImage"
            | "layout.reorderPanel"
    )
}

fn resolve_engine_route_with_policy(app: &UiApp, command_id: &str, allow_palette_hidden: bool) -> Option<PaletteCommandRoute> {
    if !allow_palette_hidden && is_palette_hidden_engine_command(command_id) {
        return None;
    }
    let doc = app.document();
    if let Some(route) = resolve_palette_dialog_engine_route(doc, command_id) {
        return Some(route);
    }
    if let Some(route) = resolve_palette_sheet_engine_route(doc, command_id) {
        return Some(route);
    }
    if allow_palette_hidden {
        let eng = |params: Value| Some(PaletteCommandRoute::EngineCommand { command_id: command_id.to_owned(), params });
        match command_id {
            "project.saveTemplate" => return eng(json!({ "return_bytes": true })),
            "edit.pasteImage" => {
                if let Some(sid) = resolve_renderable_sheet_id(doc) {
                    return Some(PaletteCommandRoute::DirectIntent(UiIntent::PasteImageFromClipboard { target_sheet_id: sid, anchor_pt: None }));
                }
            }
            "edit.pasteResultTable" => {
                if let Some(gid) = resolve_graph_sheet_id(doc) {
                    return Some(PaletteCommandRoute::DirectIntent(UiIntent::CanvasPaste { target_sheet_id: gid, anchor_pt: None }));
                }
            }
            "graph.insertImage" => return eng(sheet_id_param(resolve_graph_sheet_id(doc))),
            "layout.insertImage" => return eng(sheet_id_param(resolve_layout_sheet_id(doc))),
            "table.clearCells" => {
                let params = match resolve_data_sheet_id(doc) {
                    Some(id) => json!({ "sheet_id": id.as_str(), "all": true }),
                    None => json!({}),
                };
                return eng(params);
            }
            _ => {}
        }
    }
    // Only surface remaining engine commands when their schema has no required parameters
    // (so they can safely execute from `{}` without failing due to missing fields).
    let spec = engine_cmd::registry().get(command_id)?;
    let has_required = (spec.input_schema)().get("required").and_then(Value::as_array).is_some_and(|arr| !arr.is_empty());
    if has_required { None } else { Some(PaletteCommandRoute::EngineCommand { command_id: command_id.to_owned(), params: json!({}) }) }
}

fn resolve_palette_route(app: &UiApp, command_id: &str, is_ui_command: bool) -> Option<PaletteCommandRoute> {
    if is_ui_command { resolve_palette_ui_route(app, command_id) } else { resolve_engine_route_with_policy(app, command_id, false) }
}

/// Resolve a menu or shell command invocation into an interactive UI/dialog route or parameterized
/// engine command payload (`R15-GUI-30`).
pub(crate) fn resolve_shell_command_route(app: &UiApp, command_id: &str, is_ui_command: bool) -> Option<PaletteCommandRoute> {
    if is_ui_command { resolve_palette_ui_route(app, command_id) } else { resolve_engine_route_with_policy(app, command_id, true) }
}

/// Route a selected [`UnifiedSearchItem`] to its corresponding sheet, column, analysis, equation,
/// or command intent, record it in [`SearchRecents`], and close the Command Palette.
pub(crate) fn commit_unified_search_item(app: &UiApp, item: &UnifiedSearchItem, intents: &mut PendingUiIntents) {
    intents.push(UiIntent::SetPaletteOpen { open: false });
    if !matches!(item.action, UnifiedSearchAction::EasterEgg(_)) {
        intents.push(UiIntent::RecordSearchRecent(Box::new(item.clone())));
    }
    match &item.action {
        UnifiedSearchAction::ActivateSheet(sheet_id) => {
            intents.push(UiIntent::SetLauncherOpen { open: false });
            intents.push_engine("sheet.select", json!({ "sheet_id": sheet_id.as_str() }));
        }
        UnifiedSearchAction::JumpToColumn { sheet_id, col } => {
            intents.push(UiIntent::JumpToDataColumn { sheet_id: sheet_id.clone(), col: *col });
        }
        UnifiedSearchAction::OpenAnalysis { catalog_id } => {
            intents.push(UiIntent::OpenAnalyzeWithCatalog { catalog_id: (*catalog_id).to_owned() });
        }
        UnifiedSearchAction::OpenEquation { equation_id } => {
            intents.push(UiIntent::OpenFitWithEquation { equation_id: equation_id.clone() });
        }
        UnifiedSearchAction::RunCommand { command_id, is_ui_command } => {
            commit_palette_command(app, command_id, *is_ui_command, intents);
        }
        UnifiedSearchAction::EasterEgg(egg) => {
            intents.push(UiIntent::TriggerEasterEgg(*egg));
        }
    }
}

fn commit_palette_command(app: &UiApp, command_id: &str, is_ui_command: bool, intents: &mut PendingUiIntents) {
    match resolve_palette_route(app, command_id, is_ui_command) {
        Some(PaletteCommandRoute::UiCommand { command_id, params }) => intents.push_ui(command_id, params),
        Some(PaletteCommandRoute::EngineCommand { command_id, params }) => intents.push_engine(command_id, params),
        Some(PaletteCommandRoute::DirectIntent(intent)) => intents.push(intent),
        None => {}
    }
}

fn layout_palette_line(painter: &egui::Painter, text: &str, max_width: f32, color: Color32, font_size: f32) -> (Arc<egui::Galley>, bool) {
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), egui::TextFormat::simple(FontId::proportional(font_size), color));
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(8.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    let ellipsized = galley.elided;
    (galley, ellipsized)
}

fn capture_outside_pointer_and_wheel(ctx: &egui::Context, dialog_rect: egui::Rect, report: &mut CommandPaletteFrameReport) {
    let has_wheel = ctx.input(|input| {
        let pointer_outside = input.pointer.latest_pos().or_else(|| input.pointer.interact_pos()).is_some_and(|p| !dialog_rect.contains(p));
        if pointer_outside && (input.pointer.any_pressed() || input.pointer.any_click()) {
            report.outside_click_captured = true;
        }
        pointer_outside && (input.smooth_scroll_delta.length_sq() > 0.0 || input.events.iter().any(|ev| matches!(ev, egui::Event::MouseWheel { .. })))
    });
    if has_wheel {
        ctx.input_mut(|i| {
            i.smooth_scroll_delta = Vec2::ZERO;
            i.events.retain(|ev| !matches!(ev, egui::Event::MouseWheel { .. }));
        });
        report.outside_wheel_captured = true;
    }
}
#[cfg(test)]
mod tests;
