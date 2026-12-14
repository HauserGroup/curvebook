//! Native `egui` `Cmd/Ctrl+K` Command Palette modal overlay (`docs/planning/gui-layout-spec.md` §3, `R15.3`).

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
    SearchRecents, SearchScopeFilter, UnifiedSearchAction, UnifiedSearchItem, UnifiedSearchKind, compute_ghost_completion, parse_scoped_query,
    query_unified,
};
use crate::tr;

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

#[derive(Debug, Clone, PartialEq, Eq)]
struct PaletteQueryCacheKey {
    query: String,
    mutation_seq: u64,
    locale: String,
    active_sheet_id: Option<SheetId>,
    recents: SearchRecents,
}

/// Persistent `egui_shell` state for the `Cmd/Ctrl+K` Command Palette overlay.
///
/// Search text (`query`) and selection (`selected_index`) live solely on
/// [`crate::dialogs_canvas::CommandPaletteState`] (`app.canvas_dialogs.command_palette`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandPaletteEguiState {
    pub hovered_index: Option<usize>,
    pub just_opened: bool,
    query_cache: Option<(PaletteQueryCacheKey, Arc<Vec<UnifiedSearchItem>>)>,
}

fn cached_query_unified(state: &mut CommandPaletteEguiState, app: &UiApp, query: &str, recents: &SearchRecents) -> Arc<Vec<UnifiedSearchItem>> {
    let mutation_seq = app.mutation_seq();
    let active_sheet_id = app.document().active_sheet_id.as_ref();
    if let Some((key, items)) = state.query_cache.as_ref()
        && key.query == query
        && key.mutation_seq == mutation_seq
        && key.locale == app.locale
        && key.active_sheet_id.as_ref() == active_sheet_id
        && &key.recents == recents
    {
        return Arc::clone(items);
    }
    let items = Arc::new(query_unified(app, query, 24, recents));
    let key = PaletteQueryCacheKey {
        query: query.to_owned(),
        mutation_seq,
        locale: app.locale.clone(),
        active_sheet_id: active_sheet_id.cloned(),
        recents: recents.clone(),
    };
    state.query_cache = Some((key, Arc::clone(&items)));
    items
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
            map.entry(tip.command_id).or_insert(tip.localized_label);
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
/// completion, category badges, match-span highlighting, and `ArrowUp`/`ArrowDown`/`Enter`/`Esc`
/// keyboard navigation.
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

    let mut items = cached_query_unified(state, app, &query, recents);
    report.match_count = items.len();
    clamp_palette_selection(&mut selected_index, state, items.len());

    let query_widget_id = Id::unique("egui_shell.palette.query");
    let query_focused = ctx.memory(|m| m.focused()) == Some(query_widget_id);
    let ghost_suffix = compute_ghost_completion(&query, ghost_target_item(&items, selected_index));
    let key_nav = consume_palette_keys(ctx, app, &mut query, &mut selected_index, &items, ghost_suffix.as_deref(), query_focused, intents);
    if key_nav.accepted_ghost {
        push_palette_query_patch(&query, intents);
        items = cached_query_unified(state, app, &query, recents);
        report.match_count = items.len();
        clamp_palette_selection(&mut selected_index, state, items.len());
    }

    let top_offset = (screen_rect.height() * 0.10).clamp_or_lo(16.0, 56.0);
    let card_w = (screen_rect.width() - 32.0).clamp_or_lo(280.0, 600.0);
    let card_h = (screen_rect.height() - top_offset - 16.0).clamp_or_lo(180.0, 420.0);

    let win_resp = egui::Window::new(tr(&app.locale, "inspector.command_palette"))
        .id(Id::unique("egui_shell.command_palette.window"))
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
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
                items = cached_query_unified(state, app, &query, recents);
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
                items = cached_query_unified(state, app, &query, recents);
                report.match_count = items.len();
                selected_index = items.iter().position(|r| r.enabled).unwrap_or(0);
                query_resp.request_focus();
            }

            ui.separator();
            let footer_h = tokens.metrics.panel_header_h + tokens.metrics.space_xxs;
            let list_h = (ui.available_height() - footer_h).max(tokens.metrics.panel_header_h + tokens.metrics.space_xl + tokens.metrics.space_sm);
            let palette_row_h = tokens.metrics.panel_header_h;
            ui.allocate_ui(Vec2::new(ui.available_width(), list_h), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if items.is_empty() {
                    render_search_empty_state(ui, tokens, &query, false);
                } else {
                    let saved_scroll = super::ui_kit::apply_muted_scroll_visuals(ui, tokens);
                    egui::ScrollArea::vertical().id_salt("egui_shell.palette.scroll").auto_shrink([false, false]).show_rows(
                        ui,
                        palette_row_h,
                        items.len(),
                        |ui, row_range| {
                            saved_scroll.restore(ui);
                            if key_nav.moved {
                                #[allow(clippy::cast_precision_loss)]
                                let y = ui.min_rect().top() + selected_index as f32 * palette_row_h;
                                let target = egui::Rect::from_min_size(
                                    egui::pos2(ui.min_rect().left(), y),
                                    Vec2::new(ui.available_width().max(1.0), palette_row_h),
                                );
                                ui.scroll_to_rect(target, Some(egui::Align::Center));
                            }
                            render_palette_rows(
                                ui,
                                PaletteRowsRenderCtx { app, items: &items, row_range, tokens },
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

#[allow(clippy::too_many_arguments)]
fn consume_palette_keys(
    ctx: &egui::Context,
    app: &UiApp,
    query: &mut String,
    selected_index: &mut usize,
    items: &[UnifiedSearchItem],
    ghost_suffix: Option<&str>,
    query_focused: bool,
    intents: &mut PendingUiIntents,
) -> PaletteKeyNavResult {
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
    let pos = Pos2::new(start_x, super::ui_kit::centered_singleline_text_y(text_edit_resp.rect, &ghost_galley));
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

/// Paint a unified search item row (category badge + match-highlighted title + subtitle + shortcut
/// pill) into `rect`, returning whether the title was ellipsized.
pub(crate) fn paint_unified_search_row_content(ui: &egui::Ui, rect: Rect, item: &UnifiedSearchItem, tokens: &Tokens) -> bool {
    let row_clip = rect.shrink2(Vec2::new(4.0, 2.0)).intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(row_clip);

    // 1. Category badge on the left (canonical `status_badge` tint + HighContrast outline)
    let badge_tone = category_badge_tone(item.kind);
    let (badge_fg, _) = badge_tone.colors(tokens);
    let (badge_galley, _) = layout_palette_line(ui.painter(), &item.category_badge, 66.0, badge_fg, tokens.metrics.font_ui_small_pt);
    let badge_w = (badge_galley.size().x + tokens.metrics.space_sm * 2.0).clamp_or_lo(42.0, 72.0);
    let badge_h = 18.0;
    let badge_rect = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.center().y - badge_h * 0.5), Vec2::new(badge_w, badge_h));
    crate::egui_shell::ui_kit::paint_status_badge_in_rect(
        &painter,
        badge_rect,
        tokens,
        crate::egui_shell::ui_kit::StatusBadgeSpec::new(&item.category_badge, badge_tone),
    );

    // 2. Optional trailing shortcut pill on the right
    let mut right_limit = rect.right() - 8.0;
    if !item.shortcut.is_empty() {
        let plat_sc = format_shortcut_for_platform(&item.shortcut);
        let (sc_galley, _) = layout_palette_line(ui.painter(), &plat_sc, 96.0, tokens.text_muted, crate::egui_shell::fonts::SHORTCUT_PILL_FONT_PT);
        let pill_w = sc_galley.size().x + 10.0;
        let pill_h = 20.0;
        let pill_rect = Rect::from_min_size(
            Pos2::new((right_limit - pill_w).max(badge_rect.right() + 40.0), rect.center().y - pill_h * 0.5),
            Vec2::new(pill_w, pill_h),
        );
        painter.rect_filled(pill_rect, CornerRadius::same(4), tokens.panel_bg);
        painter.rect_stroke(pill_rect, CornerRadius::same(4), Stroke::new(1.0, tokens.border), StrokeKind::Inside);
        painter.galley(
            Pos2::new(pill_rect.center().x - sc_galley.size().x * 0.5, pill_rect.center().y - sc_galley.size().y * 0.5),
            sc_galley,
            tokens.text_muted,
        );
        right_limit = pill_rect.left() - 8.0;
    }

    // 3. Highlighted title + muted subtitle in the remaining middle budget
    let text_left = badge_rect.right() + 8.0;
    let avail_w = (right_limit - text_left).max(40.0);
    let title_color = if item.enabled { tokens.text_strong } else { tokens.text_disabled };
    let hi_color = if item.enabled { tokens.text_strong } else { tokens.text_disabled };
    let (title_galley, ellipsized) =
        layout_highlighted_search_title(ui.painter(), &item.title, &item.match_spans, avail_w, title_color, hi_color, tokens.metrics.font_ui_body_pt);
    let title_w = title_galley.size().x;
    painter.galley(Pos2::new(text_left, rect.center().y - title_galley.size().y * 0.5), title_galley, title_color);

    if !item.subtitle.is_empty() && !ellipsized {
        let sub_left = text_left + title_w + 8.0;
        let sub_avail = right_limit - sub_left;
        if sub_avail >= 36.0 {
            let sub_text = format!("· {}", item.subtitle);
            let (sub_galley, _) = layout_palette_line(ui.painter(), &sub_text, sub_avail, tokens.text_muted, 11.0);
            painter.galley(Pos2::new(sub_left, rect.center().y - sub_galley.size().y * 0.5), sub_galley, tokens.text_muted);
        }
    }

    ellipsized
}

struct PaletteRowsRenderCtx<'a> {
    app: &'a UiApp,
    items: &'a [UnifiedSearchItem],
    row_range: std::ops::Range<usize>,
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
    let PaletteRowsRenderCtx { app, items, row_range, tokens } = ctx;
    for idx in row_range {
        let Some(item) = items.get(idx) else {
            continue;
        };
        let is_selected = idx == *selected_index;
        let row_w = ui.available_width().max(120.0);
        let (slot_rect, slot_resp) = ui.allocate_exact_size(Vec2::new(row_w, 32.0), Sense::hover());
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
        let border = if is_selected { Stroke::new(1.0, tokens.accent) } else { Stroke::NONE };
        let row_clip = rect.intersect(ui.clip_rect());
        ui.painter().with_clip_rect(row_clip).rect_filled(rect, CornerRadius::same(4), bg);
        if border != Stroke::NONE {
            ui.painter().with_clip_rect(row_clip).rect_stroke(rect, CornerRadius::same(4), border, StrokeKind::Inside);
        }

        let ellipsized = paint_unified_search_row_content(ui, rect, item, tokens);

        let command_id_opt = match &item.action {
            UnifiedSearchAction::RunCommand { command_id, .. } => Some(command_id.as_str()),
            _ => None,
        };
        let reason = (!item.enabled).then(|| disabled_reason_for_item(app, item));
        let ak_label = item.title.clone();
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, item.enabled, ak_label.clone()));
        let wid = format!("palette.item.{idx}");
        meta.record_ranked_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label: &item.title,
                command_id: command_id_opt,
                value: Some(json!(item.enabled)),
                enabled: item.enabled,
                disabled_reason: reason.as_deref(),
                z_layer: ZLayer::ModalDialog,
                ellipsized,
                full_label: ellipsized.then_some(item.title.as_str()),
            },
            crate::egui_shell::ActionRank::Secondary,
        );
        if let Some(ref rsn) = reason {
            resp.on_hover_text(rsn);
        } else if resp.clicked() && item.enabled {
            *selected_index = idx;
            commit_unified_search_item(app, item, intents);
        }
    }
}

fn render_palette_footer(ui: &mut egui::Ui, app: &UiApp, selected: Option<&UnifiedSearchItem>, tokens: &Tokens) {
    let preview_w = ui.available_width().max(80.0);
    let (msg, color) = match selected {
        Some(item) if !item.enabled => (format!("Disabled: {}", disabled_reason_for_item(app, item)), tokens.text_muted),
        Some(item) if !item.subtitle.is_empty() => (format!("[{}] {} — {}", item.category_badge, item.title, item.subtitle), tokens.text_primary),
        _ => (String::from("↑↓ Navigate · Tab Autocomplete · Enter Execute · Esc Dismiss"), tokens.text_muted),
    };
    let (galley, _) = layout_palette_line(ui.painter(), &msg, (preview_w - 8.0).max(40.0), color, 11.5);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(preview_w, 20.0), Sense::hover());
    ui.painter().with_clip_rect(rect).galley(Pos2::new(rect.left() + 2.0, rect.center().y - galley.size().y * 0.5), galley, color);
}

fn disabled_reason_for_item(app: &UiApp, item: &UnifiedSearchItem) -> String {
    let doc = app.document();
    match &item.action {
        UnifiedSearchAction::RunCommand { command_id, .. } => match command_id.as_str() {
            "analysis.updateParams"
            | "ui.editParams.open"
            | "ui.result.copyMethodsReport"
            | "ui.result.inspectDiagnostics"
            | "ui.result.applyRemediation" => String::from("Open a Result sheet first"),
            "ui.result.appendClusterColumn" => String::from("Requires a Clustering ResultSheet"),
            "ui.table.openFormulaBar" => String::from("Requires a Multiple Variables table"),
            "ui.layout.composer.open" | "ui.layout.equalizeScaling.open" => String::from("Open a LayoutSheet first"),
            "ui.embeddedTable.format.open" => String::from("Paste a ResultSheet table onto a graph or layout first"),
            "ui.image.format.open" => String::from("Insert or paste an image onto a graph or layout first"),
            "ui.inspector.open" | "ui.changeGraphType.open" | "ui.formatPoints.open" => String::from("Requires at least one GraphSheet"),
            "edit.undo" => String::from("Nothing to undo"),
            "edit.redo" => String::from("Nothing to redo"),
            "table.pasteTranspose" => {
                if doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| ds.frozen) {
                    String::from("Data sheet is frozen (read-only).")
                } else {
                    String::from("Select an unfrozen DataSheet first")
                }
            }
            "sheet.addFloatingNote" => {
                if doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| ds.frozen) {
                    String::from("Data sheet is frozen (read-only).")
                } else {
                    String::from("Open or select a sheet first")
                }
            }
            "sheet.delete" => String::from("Open or select a sheet first"),
            "table.sortRows" | "ui.table.sortRowsAsc" | "ui.table.sortRowsDesc" | "ui.table.sortByRowTitles" => {
                if doc.active_sheet_id.is_none() {
                    String::from("Select a DataSheet first")
                } else {
                    crate::menus::tooltips::sort_rows_disabled_reason(doc).unwrap_or("Requires an unfrozen DataSheet with at least 2 rows").to_owned()
                }
            }
            _ if doc.data_sheets.is_empty() => String::from("Requires a DataSheet in the active project"),
            _ => String::from("Preconditions not met for active sheet"),
        },
        UnifiedSearchAction::OpenAnalysis { .. } | UnifiedSearchAction::OpenEquation { .. } => {
            String::from("Requires at least one DataSheet in the active project")
        }
        _ => String::from("Unavailable for active project"),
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
mod unified_search_integration_tests {
    use super::*;
    use crate::dialogs_canvas::ActiveDialog;
    use crate::egui_shell::data_grid::DataGridScrollTarget;
    use crate::egui_shell::inspect_bridge::inspect_live_egui_snapshot;
    use crate::interaction::ViewportMetrics;
    use crate::search_engine::{SearchRecents, UnifiedSearchAction, UnifiedSearchItem, UnifiedSearchKind};
    use curvebook_doc::{Cell, CellCoord, CellValue, TableArchetype};

    fn app_with_populated_data_sheet() -> Result<(UiApp, SheetId), String> {
        let mut app = UiApp::new();
        let created =
            app.execute_session_ui_cmd("sheet.createData", json!({ "kind": "Column", "title": "Dose Response" })).map_err(|e| e.to_string())?;
        let sheet_id_str = created.payload.get("sheet_id").and_then(Value::as_str).ok_or_else(|| String::from("missing sheet_id"))?;
        let sheet_id = SheetId::try_new(sheet_id_str).map_err(|e| e.to_string())?;
        let _ = app
            .execute_session_ui_cmd("table.setTitles", json!({ "sheet_id": sheet_id.as_str(), "titles": ["Control", "DrugA"] }))
            .map_err(|e| e.to_string())?;
        let _ = app
            .execute_session_ui_cmd("table.setCell", json!({ "sheet_id": sheet_id.as_str(), "row": 0, "col": 1, "subcol": 0, "value": 42.5 }))
            .map_err(|e| e.to_string())?;
        let _ = app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": sheet_id.as_str() })).map_err(|e| e.to_string())?;
        app.egui_views.launcher_open = false;
        app.nav.welcome.open = false;
        Ok((app, sheet_id))
    }

    #[test]
    fn scope1_unified_palette_routing_and_recents() -> Result<(), String> {
        let (mut app, sheet_id) = app_with_populated_data_sheet()?;

        // 1. Scope prefix toggling preserves body text
        let mut q = String::from("anova");
        apply_scope_filter_prefix(&mut q, SearchScopeFilter::AnalysesAndEquations);
        assert_eq!(q, "=anova");
        apply_scope_filter_prefix(&mut q, SearchScopeFilter::Commands);
        assert_eq!(q, ">anova");
        apply_scope_filter_prefix(&mut q, SearchScopeFilter::All);
        assert_eq!(q, "anova");

        // 2. OpenAnalysis routing via commit_unified_search_item
        let analysis_item = UnifiedSearchItem {
            kind: UnifiedSearchKind::Analysis,
            title: String::from("One-way ANOVA"),
            subtitle: String::from("Column Analyses"),
            category_badge: String::from("Analysis"),
            shortcut: String::new(),
            match_spans: Vec::new(),
            enabled: true,
            score: 5_000,
            action: UnifiedSearchAction::OpenAnalysis { catalog_id: "stats.oneWayAnova" },
            completion_text: String::from("One-way ANOVA"),
        };
        let mut intents = PendingUiIntents::default();
        commit_unified_search_item(&app, &analysis_item, &mut intents);
        let report = intents.commit_all_if_settled(&mut app, false);
        assert!(report.results.iter().all(Result::is_ok), "analysis commit errors: {:?}", report.results);
        assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
        assert_eq!(app.canvas_dialogs.analyze.selected_entry_id.as_deref(), Some("stats.oneWayAnova"));
        assert_eq!(app.egui_views.search_recents.len(), 1);

        // 3. OpenEquation routing
        let eq_item = UnifiedSearchItem {
            kind: UnifiedSearchKind::Equation,
            title: String::from("Michaelis-Menten"),
            subtitle: String::from("Enzyme Kinetics"),
            category_badge: String::from("Equation"),
            shortcut: String::new(),
            match_spans: Vec::new(),
            enabled: true,
            score: 5_000,
            action: UnifiedSearchAction::OpenEquation { equation_id: String::from("michaelis_menten") },
            completion_text: String::from("Michaelis-Menten"),
        };
        let mut intents = PendingUiIntents::default();
        commit_unified_search_item(&app, &eq_item, &mut intents);
        let report = intents.commit_all_if_settled(&mut app, false);
        assert!(report.results.iter().all(Result::is_ok));
        assert_eq!(app.canvas_dialogs.analyze.selected_entry_id.as_deref(), Some("fit.nonlinear"));
        assert_eq!(app.canvas_dialogs.analyze.equation_id, "michaelis_menten");
        app.canvas_dialogs.close_dialog();

        // 4. JumpToColumn routing
        let col_item = UnifiedSearchItem {
            kind: UnifiedSearchKind::Column,
            title: String::from("DrugA"),
            subtitle: String::from("Dose Response"),
            category_badge: String::from("Column"),
            shortcut: String::new(),
            match_spans: Vec::new(),
            enabled: true,
            score: 5_000,
            action: UnifiedSearchAction::JumpToColumn { sheet_id: sheet_id.clone(), col: 1 },
            completion_text: String::from("DrugA"),
        };
        let mut intents = PendingUiIntents::default();
        commit_unified_search_item(&app, &col_item, &mut intents);
        let report = intents.commit_all_if_settled(&mut app, false);
        assert!(report.results.iter().all(Result::is_ok));
        assert_eq!(app.document().active_sheet_id.as_ref(), Some(&sheet_id));
        assert_eq!(app.egui_views.column_grid.pending_scroll_target, Some(DataGridScrollTarget::ColumnTitle { col: 1 }));
        assert_eq!(app.grid.tool.active, Some(curvebook_tools::GridCellCoord::new(0, 1, 0)));

        // 5. OpenPaletteWithQuery preserves carried query across open & render
        let mut intents = PendingUiIntents::default();
        intents.push(UiIntent::OpenPaletteWithQuery { query: String::from("=anova") });
        let _ = intents.commit_all_if_settled(&mut app, false);
        assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
        assert_eq!(app.canvas_dialogs.command_palette.query, "=anova");
        let snap_query = inspect_live_egui_snapshot(&app, ViewportMetrics::new(1280.0, 800.0, 1.0), None, true);
        assert_eq!(snap_query.active_dialog, "command_palette");
        assert_eq!(app.canvas_dialogs.command_palette.query, "=anova");

        Ok(())
    }

    #[test]
    fn scope2_top_bar_search_and_palette_compat() -> Result<(), String> {
        let (mut app, _) = app_with_populated_data_sheet()?;
        let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

        app.host_draws_menu_bar = false;
        let in_window = inspect_live_egui_snapshot(&app, metrics, None, true);
        assert!(in_window.find_widget("toolbar.command_palette").is_some());
        assert!(in_window.find_widget("toolbar.search_input").is_none());

        // Both native-menu and in-window-menu hosts show the single toolbar Search icon (no inline search field).
        app.host_draws_menu_bar = true;
        let snap = inspect_live_egui_snapshot(&app, metrics, None, true);
        assert!(snap.find_widget("toolbar.search_input").is_none());
        assert!(snap.find_widget("toolbar.command_palette").is_some(), "expected toolbar.command_palette icon button");

        // Opening full palette renders CommandPalette dialog and palette.query.
        let mut intents = PendingUiIntents::default();
        intents.push(UiIntent::SetPaletteOpen { open: true });
        let _ = intents.commit_all_if_settled(&mut app, false);
        let snap_pal = inspect_live_egui_snapshot(&app, metrics, None, true);
        assert_eq!(snap_pal.active_dialog, "command_palette");
        assert!(snap_pal.find_widget("palette.query").is_some());

        Ok(())
    }

    #[test]
    fn scope3_in_sheet_find_bar_and_replace_handoff() -> Result<(), String> {
        let (mut app, sheet_id) = app_with_populated_data_sheet()?;
        let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

        // OpenSheetFind activates the floating find bar on the active DataSheet.
        let mut intents = PendingUiIntents::default();
        intents.push(UiIntent::OpenSheetFind);
        let _ = intents.commit_all_if_settled(&mut app, false);
        assert!(app.egui_views.sheet_find.open);
        assert_eq!(app.egui_views.sheet_find.last_sheet_id.as_ref(), Some(&sheet_id));

        // Verify matching query produces DataGridFindHighlight via sync_sheet_find_before_stage.
        app.egui_views.sheet_find.query = String::from("42.5");
        let ds = app.document().data_sheet(&sheet_id).ok_or_else(|| String::from("missing data sheet"))?;
        assert!(matches!(ds.archetype, TableArchetype::Column(_)));
        assert_eq!(ds.archetype.data_cell(CellCoord::new(0, 1, 0)).map(|c: &Cell| &c.value), Some(&CellValue::Number(42.5)));

        let _snap = inspect_live_egui_snapshot(&app, metrics, None, true);
        // Also verify `OpenFindReplace { initial_query }` handoff and `CloseSheetFind` cleanup.
        let mut intents = PendingUiIntents::default();
        intents.push(UiIntent::OpenFindReplace { initial_query: Some(String::from("42.5")) });
        let _ = intents.commit_all_if_settled(&mut app, false);
        assert!(app.egui_views.app_modals.find_replace_open);
        assert_eq!(app.egui_views.app_modals.find_replace.find_query, "42.5");

        let mut intents = PendingUiIntents::default();
        intents.push(UiIntent::CloseSheetFind);
        let _ = intents.commit_all_if_settled(&mut app, false);
        assert!(!app.egui_views.sheet_find.open);
        assert!(app.egui_views.column_grid.active_find_matches.is_none());
        assert!(app.egui_views.results_view.active_find_matches.is_none());

        // Verify SearchRecents is wired cleanly on EguiShellViewState.
        let _recents: &SearchRecents = &app.egui_views.search_recents;
        Ok(())
    }

    #[test]
    fn r20_13_shortcut_pills_render_at_least_11_5_pt_in_search_capsule_and_palette() -> Result<(), String> {
        let (mut app, _) = app_with_populated_data_sheet()?;
        app.host_draws_menu_bar = true;
        let tokens = Tokens::default();
        let ctx = egui::Context::default();
        crate::egui_shell::fonts::install_egui_fonts(&ctx);

        let mut views = crate::egui_shell::EguiShellViewState::default();
        let mut intents = PendingUiIntents::default();
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))), ..Default::default() },
            |ui| {
                let mut meta = FrameInspectMeta::default();
                let _ = crate::egui_shell::inspect_bridge::render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
            },
        );
        out.textures_delta.clear();

        let expected_palette_sc = format_shortcut_for_platform(app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"));
        let mut found_capsule_sc = false;
        fn walk_shapes(shapes: &[egui::Shape], target: &str, found: &mut bool) {
            for shape in shapes {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == target => {
                        let min_pt = t.galley.job.sections.iter().map(|s| s.format.font_id.size).fold(f32::INFINITY, f32::min);
                        assert!(min_pt >= 11.5, "search capsule shortcut pill `{target}` font size {min_pt} < 11.5 pt");
                        *found = true;
                    }
                    egui::Shape::Vec(v) => walk_shapes(v, target, found),
                    _ => {}
                }
            }
        }
        for clipped in &out.shapes {
            walk_shapes(std::slice::from_ref(&clipped.shape), &expected_palette_sc, &mut found_capsule_sc);
        }
        assert!(found_capsule_sc, "expected search capsule shortcut pill `{expected_palette_sc}` in painted shapes");

        // Also check Command Palette row shortcut pill font size directly.
        let mut found_row_sc = false;
        let item = UnifiedSearchItem {
            kind: UnifiedSearchKind::Command,
            title: String::from("Command Palette"),
            subtitle: String::from("Search"),
            category_badge: String::from("Command"),
            shortcut: String::from("Cmd+Shift+P"),
            match_spans: Vec::new(),
            enabled: true,
            score: 100,
            action: UnifiedSearchAction::RunCommand { command_id: String::from("ui.palette.open"), is_ui_command: true },
            completion_text: String::from("Command Palette"),
        };
        let expected_row_sc = format_shortcut_for_platform("Cmd+Shift+P");
        let mut row_out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 100.0))), ..Default::default() },
            |ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(560.0, 32.0));
                let _ = paint_unified_search_row_content(ui, rect, &item, &tokens);
            },
        );
        row_out.textures_delta.clear();
        for clipped in &row_out.shapes {
            walk_shapes(std::slice::from_ref(&clipped.shape), &expected_row_sc, &mut found_row_sc);
        }
        assert!(found_row_sc, "expected command palette row shortcut pill `{expected_row_sc}` in painted shapes");
        Ok(())
    }

    #[test]
    fn commit_easter_egg_triggers_toast_and_icon_without_recents_or_doc_mutation() {
        let mut app = UiApp::new();
        let before_doc = app.document().clone();
        let recents = SearchRecents::new();
        let hits = query_unified(&app, "robin hood", 10, &recents);
        let egg_item = hits.first().expect("robin hood hit");

        let mut intents = PendingUiIntents::new();
        commit_unified_search_item(&app, egg_item, &mut intents);
        assert!(!intents.intents().iter().any(|i| matches!(i, UiIntent::RecordSearchRecent(_))), "easter eggs must not be recorded in SearchRecents");
        assert!(
            intents.intents().iter().any(|i| matches!(i, UiIntent::TriggerEasterEgg(crate::search_engine::SearchEasterEgg::GrantFunding))),
            "expected TriggerEasterEgg(GrantFunding)"
        );

        let batch = intents.commit_all_if_settled(&mut app, false);
        assert!(batch.results.iter().all(Result::is_ok));
        assert_eq!(app.egui_views.active_easter_egg, Some(crate::search_engine::SearchEasterEgg::GrantFunding));
        assert!(app.egui_views.search_recents.items().is_empty());
        assert_eq!(app.canvas_dialogs.notice.as_ref().map(|n| n.message.as_str()), Some("+1000 grant funding"));
        assert_eq!(app.document(), &before_doc, "easter egg must never mutate project document");
    }

    #[test]
    fn select_empty_search_quip_is_deterministic_and_rotates_across_queries() {
        let q1 = select_empty_search_quip("zzzzzz");
        assert_eq!(q1, select_empty_search_quip("zzzzzz"));
        assert_eq!(q1, select_empty_search_quip("  ZZZZZZ  "));
        assert!(SEARCH_EMPTY_QUIPS.contains(&q1));

        let mut seen = std::collections::HashSet::new();
        for probe in ["zzzzzz", "qwerty", "blarg", "xyzzy", "foo bar", "shrubbery", "ni!", "camelot", "spam", "ex-parrot", "waffle", "monty"] {
            seen.insert(select_empty_search_quip(probe));
        }
        assert!(seen.len() >= 4, "expected rotation across multiple quips, got only {}", seen.len());
    }

    #[test]
    fn search_empty_state_renders_brand_mark_and_copy_without_clipping() -> Result<(), String> {
        let (mut app, _) = app_with_populated_data_sheet()?;
        app.canvas_dialogs.active_dialog = ActiveDialog::CommandPalette;
        app.canvas_dialogs.command_palette.query = String::from("zzzzzz");
        let expected_quip = select_empty_search_quip("zzzzzz");
        let recents = SearchRecents::new();
        let ctx = egui::Context::default();
        crate::egui_shell::fonts::install_egui_fonts(&ctx);

        fn walk_empty_shapes(
            shapes: &[egui::Shape],
            dialog_rect: Rect,
            expected_headline: &str,
            found_headline: &mut bool,
            found_subtitle: &mut bool,
            found_mark: &mut bool,
        ) {
            for shape in shapes {
                match shape {
                    egui::Shape::Text(t) => {
                        let txt = t.galley.text();
                        let bounds = t.visual_bounding_rect();
                        if txt.contains(expected_headline) {
                            assert!(dialog_rect.expand(2.0).contains_rect(bounds), "headline clipped: {bounds:?} vs {dialog_rect:?}");
                            *found_headline = true;
                        }
                        if txt.contains(SEARCH_EMPTY_SUBTITLE) {
                            assert!(dialog_rect.expand(2.0).contains_rect(bounds), "subtitle clipped: {bounds:?} vs {dialog_rect:?}");
                            *found_subtitle = true;
                        }
                    }
                    egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => {
                        let bounds = m.calc_bounds();
                        if dialog_rect.expand(2.0).contains_rect(bounds) {
                            *found_mark = true;
                        }
                    }
                    egui::Shape::Vec(v) => walk_empty_shapes(v, dialog_rect, expected_headline, found_headline, found_subtitle, found_mark),
                    _ => {}
                }
            }
        }

        // Verify both full (1280x800) and compact (640x420) viewports in light and dark themes.
        for (viewport, dark) in [(Vec2::new(1280.0, 800.0), false), (Vec2::new(640.0, 420.0), true)] {
            let tokens = if dark { Tokens::for_mode(crate::theme::UiThemeMode::Dark) } else { Tokens::default() };
            let mut pal_state = CommandPaletteEguiState::default();
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let mut report = CommandPaletteFrameReport::default();
            let mut out = egui::FullOutput::default();
            for _ in 0..2 {
                out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)), ..Default::default() }, |ui| {
                    report = render_command_palette(ui.ctx(), &app, &mut pal_state, &recents, &tokens, &mut meta, &mut intents);
                });
                out.textures_delta.clear();
            }
            assert_eq!(report.match_count, 0, "expected 0 matches for zzzzzz");
            let dialog_rect = report.dialog_rect_pt.ok_or_else(|| String::from("missing dialog_rect_pt"))?;
            let (mut found_headline, mut found_subtitle, mut found_mark) = (false, false, false);
            for clipped in &out.shapes {
                walk_empty_shapes(
                    std::slice::from_ref(&clipped.shape),
                    dialog_rect,
                    expected_quip,
                    &mut found_headline,
                    &mut found_subtitle,
                    &mut found_mark,
                );
            }
            assert!(found_headline, "expected empty headline in Command Palette ({viewport:?}, dark={dark})");
            assert!(found_subtitle, "expected empty subtitle in Command Palette ({viewport:?}, dark={dark})");
            assert!(found_mark, "expected CurveBook brand mark in Command Palette ({viewport:?}, dark={dark})");
        }

        // Also verify the longest quip fits cleanly in both Cmd+K list area and compact 340x132 dropdown.
        let longest_quip = SEARCH_EMPTY_QUIPS.iter().copied().max_by_key(|q| q.len()).unwrap_or(SEARCH_EMPTY_QUIPS[0]);
        let tokens = Tokens::default();
        for (rect, compact) in
            [(Rect::from_min_size(Pos2::ZERO, Vec2::new(560.0, 220.0)), false), (Rect::from_min_size(Pos2::ZERO, Vec2::new(340.0, 132.0)), true)]
        {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                ui.allocate_ui(rect.size(), |ui| {
                    render_search_empty_state_with_quip(ui, &tokens, longest_quip, compact);
                });
            });
            out.textures_delta.clear();
            let (mut found_headline, mut found_subtitle, mut found_mark) = (false, false, false);
            for clipped in &out.shapes {
                walk_empty_shapes(
                    std::slice::from_ref(&clipped.shape),
                    rect,
                    longest_quip,
                    &mut found_headline,
                    &mut found_subtitle,
                    &mut found_mark,
                );
            }
            assert!(found_headline, "expected longest quip in rect {rect:?} (compact={compact})");
            assert!(found_subtitle, "expected subtitle in rect {rect:?} (compact={compact})");
            assert!(found_mark, "expected brand mark in rect {rect:?} (compact={compact})");
        }
        Ok(())
    }
}
