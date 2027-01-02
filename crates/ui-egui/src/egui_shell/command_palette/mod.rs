//! Native `egui` `Cmd/Ctrl+K` Command Palette modal overlay (`docs/planning/gui-layout-spec.md` §3, `R15.3`, `R36.6`).

use curvebook_math::SafeClamp;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{CommandOrigin, CommandPaletteEntry};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::menus::format_shortcut_for_platform_locale;
use crate::search_engine::{
    SearchRecents, SearchScopeFilter, UnifiedQueryCache, UnifiedSearchAction, UnifiedSearchItem, UnifiedSearchKind, compute_ghost_completion,
    parse_scoped_query,
};
use crate::tr;

mod routing;
#[cfg(test)]
mod tests;

use routing::is_palette_command_listed;
pub(crate) use routing::{
    PaletteCommandRoute, commit_unified_search_item, commit_unified_search_item_with_live, resolve_palette_route, resolve_shell_command_route,
};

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
    pub badge_ellipsized: bool,
}

/// Canonical two-line Command Palette row height derived from design tokens (`I4.3`, `R36.6`).
#[must_use]
pub(crate) fn palette_two_line_row_height(tokens: &Tokens) -> f32 {
    tokens.metrics.line_height_ui_body_pt + tokens.metrics.line_height_ui_small_pt + tokens.metrics.space_sm + tokens.metrics.space_xs
}

/// Canonical two-line detail footer height derived from design tokens (`R36.6`).
#[must_use]
pub(crate) fn palette_footer_height(tokens: &Tokens) -> f32 {
    tokens.metrics.line_height_ui_small_pt * 2.0 + tokens.metrics.space_xs
}

#[derive(Clone)]
struct CachedBadgeRailWidth {
    locale: String,
    font_pt_bits: u32,
    space_sm_bits: u32,
    space_xs_bits: u32,
    ppp_bits: u32,
    width: f32,
}

/// Width required for Rail 1 so none of the six localized kind badges ever ellipsize (`R36.6`).
#[must_use]
pub(crate) fn palette_kind_badge_rail_width(painter: &egui::Painter, tokens: &Tokens) -> f32 {
    let m = tokens.metrics;
    let font_pt_bits = m.font_ui_small_pt.to_bits();
    let space_sm_bits = m.space_sm.to_bits();
    let space_xs_bits = m.space_xs.to_bits();
    let ppp_bits = painter.pixels_per_point().to_bits();
    let cache_id = Id::unique("cb_palette_kind_badge_rail_width");
    if let Some(cached) = painter.ctx().data(|d| d.get_temp::<CachedBadgeRailWidth>(cache_id))
        && cached.locale == tokens.locale
        && cached.font_pt_bits == font_pt_bits
        && cached.space_sm_bits == space_sm_bits
        && cached.space_xs_bits == space_xs_bits
        && cached.ppp_bits == ppp_bits
    {
        return cached.width;
    }

    let font_id = FontId::proportional(m.font_ui_small_pt);
    let mut max_text_w = 0.0_f32;
    for kind in UnifiedSearchKind::ALL {
        let label = kind.localized_badge(tokens.locale);
        let w = painter.layout_no_wrap(label.to_owned(), font_id.clone(), tokens.text_muted).size().x;
        max_text_w = max_text_w.max(w);
    }
    let width = (max_text_w + m.space_sm * 2.0 + m.space_xs).ceil().max(48.0);
    painter.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedBadgeRailWidth { locale: tokens.locale.to_owned(), font_pt_bits, space_sm_bits, space_xs_bits, ppp_bits, width },
        );
    });
    width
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
        let empty_sub = tr(tokens.locale, "palette.empty_subtitle");
        let sub_text = if empty_sub.is_empty() { SEARCH_EMPTY_SUBTITLE } else { empty_sub };
        ui.add(egui::Label::new(egui::RichText::new(sub_text).size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted)).wrap());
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
    last_rendered_frame: Option<u64>,
    scope_pill_ids: Vec<Id>,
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

fn normalize_palette_title_key(label: &str) -> String {
    label.trim().trim_end_matches('\u{2026}').trim_end_matches("...").trim().to_lowercase()
}

fn palette_entry_rank(entry: &CommandPaletteEntry, menu_labels: &HashMap<&'static str, &'static str>) -> (bool, bool, bool, bool, bool, i32) {
    (
        entry.enabled,
        menu_labels.contains_key(entry.id),
        matches!(entry.origin, CommandOrigin::Ui),
        !entry.shortcut.is_empty(),
        entry.label.ends_with('\u{2026}'),
        entry.score,
    )
}

/// Filter and rank live Engine + UI commands matching `query` via `app.canvas_dialogs.command_palette`.
///
/// Every command surfaced in the curated menu bar displays its verbatim localized menu label
/// (`docs/interface-design.md` I6.1). Parameterised commands that have a dialog or active-sheet
/// route are retained and dispatched through that route; low-level parameterised commands that
/// cannot run from `{}` without extra interactive arguments are hidden (`R15-GUI-18`). Near-duplicate
/// Engine/UI twins sharing the same normalized display title (such as `analysis.updateParams` and
/// `ui.editParams.open`) collapse into a single canonical row preserving the highest match score.
#[must_use]
pub fn filter_palette_commands(app: &UiApp, query: &str, max_rows: usize) -> Vec<CommandPaletteEntry> {
    let menu_labels = curated_menu_labels(app);
    let mut palette = app.canvas_dialogs.command_palette.clone();
    palette.sync_shortcuts(&app.shortcuts);
    palette.query = query.trim().to_owned();
    let raw_entries: Vec<CommandPaletteEntry> = palette
        .matches_with_menu_labels(Some(app.session()), &app.shortcuts, &menu_labels, &app.locale)
        .into_iter()
        .filter(|entry| entry.id == "sheet.delete" || is_palette_command_listed(app, entry.id, matches!(entry.origin, CommandOrigin::Ui)))
        .map(|mut entry| {
            let is_ui = matches!(entry.origin, CommandOrigin::Ui);
            let tooltip_enabled = crate::menus::command_tooltip(app, entry.id).map_or(entry.enabled, |t| t.enabled);
            let route_ready = entry.id == "sheet.delete" || resolve_palette_route(app, entry.id, is_ui).is_some();
            entry.enabled = entry.enabled && entry.id != "ui.result.applyRemediation" && tooltip_enabled && route_ready;
            entry
        })
        .collect();

    let mut dedup_idx: HashMap<String, usize> = HashMap::with_capacity(raw_entries.len());
    let mut entries: Vec<CommandPaletteEntry> = Vec::with_capacity(raw_entries.len());
    for entry in raw_entries {
        let key = normalize_palette_title_key(entry.label);
        if let Some(&slot) = dedup_idx.get(&key) {
            let existing = &mut entries[slot];
            let best_score = existing.score.max(entry.score);
            let replace = palette_entry_rank(&entry, &menu_labels) > palette_entry_rank(existing, &menu_labels)
                || (palette_entry_rank(&entry, &menu_labels) == palette_entry_rank(existing, &menu_labels) && entry.id < existing.id);
            if replace {
                *existing = entry;
            }
            existing.score = best_score;
        } else {
            dedup_idx.insert(key, entries.len());
            entries.push(entry);
        }
    }
    entries.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(b.id)));
    entries.truncate(max_rows.max(1));
    entries
}

fn query_palette_items(app: &UiApp, cache: &mut UnifiedQueryCache, query: &str, max_rows: usize, recents: &SearchRecents) -> Vec<UnifiedSearchItem> {
    let cached = cache.query(app, query, max_rows, recents);
    let mut items = (*cached).clone();
    for item in &mut items {
        if let UnifiedSearchAction::RunCommand { command_id, is_ui_command } = &item.action {
            let tooltip_ok = crate::menus::command_tooltip(app, command_id).map_or(item.enabled, |t| t.enabled);
            let route_ok = command_id == "sheet.delete" || resolve_palette_route(app, command_id, *is_ui_command).is_some();
            item.enabled = command_id != "ui.result.applyRemediation" && tooltip_ok && route_ok;
        }
    }
    items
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
    let palette_modal_id = Id::unique("egui_shell.command_palette.window");
    let active_sheet_id_str = app.document().active_sheet_id.as_ref().map(curvebook_doc::SheetId::as_str);
    super::ui_kit::capture_modal_opener_focus(ctx, palette_modal_id, active_sheet_id_str);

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
        let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }

    let frame_nr = ctx.cumulative_frame_nr();
    if state.last_rendered_frame.is_none_or(|prev| frame_nr.saturating_sub(prev) > 1) {
        state.just_opened = true;
    }
    state.last_rendered_frame = Some(frame_nr);

    let mut query = app.canvas_dialogs.command_palette.query.clone();
    let mut selected_index = app.canvas_dialogs.command_palette.selected_index;
    if state.just_opened {
        state.hovered_index = None;
    }

    let mut items = query_palette_items(app, &mut state.query_cache, &query, 24, recents);
    report.match_count = items.len();
    clamp_palette_selection(&mut selected_index, state, items.len());

    let query_widget_id = Id::unique("egui_shell.palette.query");
    let query_focused = ctx.memory(|m| m.focused()) == Some(query_widget_id);
    let ghost_suffix = compute_ghost_completion(&query, ghost_target_item(&items, selected_index));
    let mut focus_ring_ids = Vec::with_capacity(1 + state.scope_pill_ids.len());
    focus_ring_ids.push(query_widget_id);
    focus_ring_ids.extend(state.scope_pill_ids.iter().copied());
    let key_nav = consume_palette_keys(
        ctx,
        PaletteKeyNavInput { app, items: &items, ghost_suffix: ghost_suffix.as_deref(), query_focused, focus_ring_ids: &focus_ring_ids },
        &mut query,
        &mut selected_index,
        intents,
    );
    if key_nav.accepted_ghost {
        push_palette_query_patch(&query, intents);
        items = query_palette_items(app, &mut state.query_cache, &query, 24, recents);
        report.match_count = items.len();
        clamp_palette_selection(&mut selected_index, state, items.len());
    }

    let top_offset = (screen_rect.height() * 0.10).clamp_or_lo(16.0, 56.0);
    let card_w = (screen_rect.width() - 32.0).clamp_or_lo(280.0, 600.0);
    let max_card_h = (screen_rect.height() - top_offset - tokens.metrics.space_xl).clamp_or_lo(180.0, 460.0);

    let win_resp = egui::Window::new(tr(&app.locale, "inspector.command_palette"))
        .id(Id::unique("egui_shell.command_palette.window"))
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .fade_in(false)
        .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, top_offset))
        .min_width(card_w)
        .max_width(card_w)
        .max_height(max_card_h)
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
            ui.set_width((card_w - tokens.metrics.space_lg * 2.0).max(160.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            let content_top = ui.cursor().top();
            let prev_query = query.clone();
            let plat_shortcut = format_shortcut_for_platform_locale(app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"), &app.locale);
            let hint = tr(&app.locale, "palette.search_hint").replace("{shortcut}", &plat_shortcut);
            let query_output = super::ui_kit::input_border_scope(ui, tokens, |ui| {
                super::ui_kit::singleline_text_edit(&mut query).id(query_widget_id).hint_text(hint).desired_width(f32::INFINITY).show(ui)
            });
            let query_resp = query_output.response.clone();
            let q_a11y_lbl = tr(&app.locale, "palette.search_label").to_owned();
            query_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, q_a11y_lbl.clone()));
            if state.just_opened {
                query_resp.request_focus();
                state.just_opened = false;
            }
            if query != prev_query {
                push_palette_query_patch(&query, intents);
                items = query_palette_items(app, &mut state.query_cache, &query, 24, recents);
                report.match_count = items.len();
                selected_index = items.iter().position(|r| r.enabled).unwrap_or(0);
            }
            if let Some(suffix) = compute_ghost_completion(&query, ghost_target_item(&items, selected_index)) {
                paint_inline_ghost_completion(ui, &query_output, &query, &suffix, tokens);
            }
            meta.record_response(
                ui,
                &query_resp,
                FrameInspectEntryInput {
                    widget_id: "palette.query",
                    role: "textbox",
                    label: tr(&app.locale, "palette.search_label"),
                    command_id: None,
                    value: Some(json!(query)),
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::ModalDialog,
                    ellipsized: false,
                    full_label: None,
                },
            );

            ui.add_space(tokens.metrics.space_sm);
            let (scope_changed, pill_ids) = render_palette_scope_pills(ui, &app.locale, &mut query, tokens, meta);
            state.scope_pill_ids = pill_ids;
            if scope_changed {
                push_palette_query_patch(&query, intents);
                items = query_palette_items(app, &mut state.query_cache, &query, 24, recents);
                report.match_count = items.len();
                selected_index = items.iter().position(|r| r.enabled).unwrap_or(0);
                query_resp.request_focus();
            }

            paint_palette_divider(ui, tokens);

            let used_header_h = (ui.cursor().top() - content_top).max(0.0);
            let card_pad_v = tokens.metrics.space_lg * 2.0;
            let divider_h = palette_divider_height(tokens);
            let footer_h = palette_footer_height(tokens);
            let palette_row_h = palette_two_line_row_height(tokens);
            let max_list_h = (max_card_h - card_pad_v - used_header_h - divider_h - footer_h).max(palette_row_h);
            let whole_rows = (max_list_h / palette_row_h).floor().max(1.0);
            let list_h = if items.is_empty() {
                (whole_rows.min(5.0) * palette_row_h).max(140.0).min(max_list_h)
            } else {
                #[allow(clippy::cast_precision_loss)]
                let visible_rows = whole_rows.min(items.len() as f32).max(1.0);
                visible_rows * palette_row_h
            };

            let mut selected_title_ellipsized = false;
            ui.allocate_ui(Vec2::new(ui.available_width(), list_h), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if items.is_empty() {
                    render_search_empty_state(ui, tokens, &query, false);
                } else {
                    let saved_scroll = super::ui_kit::apply_muted_scroll_visuals(ui, tokens);
                    egui::ScrollArea::vertical()
                        .id_salt("egui_shell.palette.scroll")
                        .animated(false)
                        .max_height(list_h)
                        .auto_shrink([false, false])
                        .show_rows(ui, palette_row_h, items.len(), |ui, row_range| {
                            saved_scroll.restore(ui);
                            if key_nav.moved {
                                #[allow(clippy::cast_precision_loss)]
                                let y = ui.min_rect().top() + (selected_index as f32 - row_range.start as f32) * palette_row_h;
                                let target = egui::Rect::from_min_size(
                                    egui::pos2(ui.min_rect().left(), y),
                                    Vec2::new(ui.available_width().max(1.0), palette_row_h),
                                );
                                ui.scroll_to_rect(target, None);
                            }
                            selected_title_ellipsized = render_palette_rows(
                                ui,
                                PaletteRowsRenderCtx { app, items: &items, row_range, row_h: palette_row_h, tokens },
                                state,
                                &mut selected_index,
                                meta,
                                intents,
                            );
                        });
                    saved_scroll.restore(ui);
                }
            });

            paint_palette_divider(ui, tokens);
            render_palette_footer(ui, app, items.get(selected_index), selected_title_ellipsized, tokens);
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

    if !key_nav.dismissed && !report.outside_click_captured {
        let cur_focused = ctx.memory(|m| m.focused());
        let focus_inside = cur_focused.is_some_and(|fid| fid == query_widget_id || state.scope_pill_ids.contains(&fid));
        if cur_focused.is_some() && !focus_inside {
            ctx.memory_mut(|m| m.request_focus(query_widget_id));
        }
    }

    if intents.intents().iter().any(|it| matches!(it, UiIntent::SetPaletteOpen { open: false })) {
        state.last_rendered_frame = None;
    }

    report
}

struct PaletteKeyNavResult {
    moved: bool,
    accepted_ghost: bool,
    dismissed: bool,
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
    focus_ring_ids: &'a [Id],
}

fn cycle_palette_focus(ctx: &egui::Context, focus_ring_ids: &[Id], backward: bool) {
    if focus_ring_ids.is_empty() {
        return;
    }
    let cur = ctx.memory(|m| m.focused());
    let next_idx = match cur.and_then(|fid| focus_ring_ids.iter().position(|&id| id == fid)) {
        Some(idx) if backward => {
            if idx == 0 {
                focus_ring_ids.len() - 1
            } else {
                idx - 1
            }
        }
        Some(idx) => (idx + 1) % focus_ring_ids.len(),
        None if backward => focus_ring_ids.len() - 1,
        None => 0,
    };
    ctx.memory_mut(|m| {
        m.request_focus(focus_ring_ids[next_idx]);
        // egui already recorded this Tab press as its own focus move; without the reset it would
        // step once more from the widget focused above and skip a stop.
        m.move_focus(egui::FocusDirection::None);
    });
}

fn consume_palette_keys(
    ctx: &egui::Context,
    input: PaletteKeyNavInput<'_>,
    query: &mut String,
    selected_index: &mut usize,
    intents: &mut PendingUiIntents,
) -> PaletteKeyNavResult {
    let PaletteKeyNavInput { app, items, ghost_suffix, query_focused, focus_ring_ids } = input;
    let mut moved = false;
    let mut accepted_ghost = false;
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::SetPaletteOpen { open: false });
        let _ = super::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        return PaletteKeyNavResult { moved, accepted_ghost, dismissed: true };
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::SHIFT, Key::Tab) {
        cycle_palette_focus(ctx, focus_ring_ids, true);
        return PaletteKeyNavResult { moved, accepted_ghost, dismissed: false };
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Tab) {
        if let Some(suffix) = ghost_suffix
            && !suffix.is_empty()
        {
            query.push_str(suffix);
            accepted_ghost = true;
        } else {
            cycle_palette_focus(ctx, focus_ring_ids, false);
        }
        return PaletteKeyNavResult { moved, accepted_ghost, dismissed: false };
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
        let _ = super::ui_kit::restore_modal_opener_focus(ctx, app.document().active_sheet_id.as_ref().map(curvebook_doc::SheetId::as_str), true);
        commit_unified_search_item(app, item, intents);
        return PaletteKeyNavResult { moved, accepted_ghost, dismissed: true };
    }
    PaletteKeyNavResult { moved, accepted_ghost, dismissed: false }
}

const SCOPE_PILLS: [(SearchScopeFilter, &str, &str); 5] = [
    (SearchScopeFilter::All, "palette.scope.all", "palette.scope.all"),
    (SearchScopeFilter::Sheets, "palette.scope.sheets", "palette.scope.sheets"),
    (SearchScopeFilter::AnalysesAndEquations, "palette.scope.analyses", "palette.scope.analyses"),
    (SearchScopeFilter::Commands, "palette.scope.commands", "palette.scope.commands"),
    (SearchScopeFilter::Columns, "palette.scope.columns", "palette.scope.columns"),
];

fn palette_divider_height(tokens: &Tokens) -> f32 {
    tokens.metrics.space_md + tokens.metrics.stroke_thin_pt
}

fn paint_palette_divider(ui: &mut egui::Ui, tokens: &Tokens) {
    let h = palette_divider_height(tokens);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(1.0), h), Sense::hover());
    super::ui_kit::paint_hline_snapped(
        ui.painter(),
        rect.left(),
        rect.right(),
        rect.center().y,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border),
    );
}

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

fn render_palette_scope_pills(ui: &mut egui::Ui, locale: &str, query: &mut String, tokens: &Tokens, meta: &mut FrameInspectMeta) -> (bool, Vec<Id>) {
    let (active_scope, _) = parse_scoped_query(query);
    let mut changed = false;
    let mut pill_ids = Vec::with_capacity(SCOPE_PILLS.len());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
        ui.spacing_mut().item_spacing.y = tokens.metrics.space_xs;
        for (scope, i18n_key, wid) in SCOPE_PILLS {
            let label = tr(locale, i18n_key);
            let selected = active_scope == scope;
            let (resp_opt, clicked) = super::ui_kit::toggle_button(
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
            if let Some(resp) = resp_opt {
                pill_ids.push(resp.id);
            }
            if clicked && !selected {
                apply_scope_filter_prefix(query, scope);
                changed = true;
            }
        }
    });
    (changed, pill_ids)
}

/// Paint inline ghost-text completion suffix right after the typed characters in a `TextEdit`,
/// anchored to `text_edit_out.galley_pos` and preserving leading whitespace explicitly.
pub(crate) fn paint_inline_ghost_completion(
    ui: &egui::Ui,
    text_edit_out: &egui::text_edit::TextEditOutput,
    typed_query: &str,
    ghost_suffix: &str,
    tokens: &Tokens,
) {
    if typed_query.is_empty() || ghost_suffix.is_empty() {
        return;
    }
    let font_id = ui.style().text_styles.get(&egui::TextStyle::Body).cloned().unwrap_or_else(|| FontId::proportional(tokens.metrics.font_ui_body_pt));
    let end_cursor = egui::text::CCursor::new(typed_query.chars().count());
    let end_rect = text_edit_out.galley.pos_from_cursor(end_cursor);
    let start_x = text_edit_out.galley_pos.x + end_rect.min.x;
    let inner_clip = text_edit_out.response.rect.shrink2(Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xxs)).intersect(ui.clip_rect());
    let ghost_color = tokens.text_muted.gamma_multiply(0.65);

    // Measure any leading spaces explicitly via `"a<spaces>a" - "aa"` so `TextWrapping` never
    // collapses the space between `typed_query` and `ghost_suffix`.
    let trimmed_suffix = ghost_suffix.trim_start_matches(' ');
    let leading_spaces = ghost_suffix.len().saturating_sub(trimmed_suffix.len());
    let lead_w = if leading_spaces > 0 {
        let spaces = " ".repeat(leading_spaces);
        let pair_w = ui.painter().layout_no_wrap(format!("a{spaces}a"), font_id.clone(), ghost_color).size().x;
        let aa_w = ui.painter().layout_no_wrap(String::from("aa"), font_id.clone(), ghost_color).size().x;
        (pair_w - aa_w).max(0.0)
    } else {
        0.0
    };

    let draw_x = start_x + lead_w;
    let avail_w = inner_clip.right() - draw_x;
    if avail_w < tokens.metrics.space_md || trimmed_suffix.is_empty() {
        return;
    }
    let (ghost_galley, _) = layout_palette_line(ui.painter(), trimmed_suffix, avail_w, ghost_color, font_id.size);
    let pos = Pos2::new(draw_x, text_edit_out.galley_pos.y);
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
        UnifiedSearchKind::Column | UnifiedSearchKind::Recent | UnifiedSearchKind::Sheet | UnifiedSearchKind::Command => StatusBadgeTone::Neutral,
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

    // 1. Category badge on Rail 1 (localized kind tag, dynamically sized so it never ellipsizes,
    //    and proportionally dimmed on disabled rows).
    let badge_tone = category_badge_tone(item.kind);
    let badge_font = FontId::proportional(m.font_ui_small_pt);
    let badge_text_w = ui.painter().layout_no_wrap(item.category_badge.clone(), badge_font, tokens.text_muted).size().x;
    let natural_badge_w = (badge_text_w + m.space_sm * 2.0 + m.space_xs).ceil().max(48.0);
    let rail_w =
        if two_line && rect.width() >= 260.0 { palette_kind_badge_rail_width(ui.painter(), tokens).max(natural_badge_w) } else { natural_badge_w };
    let badge_w = if two_line && rect.width() >= 260.0 { rail_w } else { natural_badge_w };
    let leading_pad = m.space_sm.max(8.0);
    let badge_h = m.line_height_ui_body_pt;
    let badge_rect =
        Rect::from_min_size(Pos2::new(rect.left() + leading_pad, (rect.center().y - badge_h * 0.5).round()), Vec2::new(badge_w, badge_h));
    let badge_ellipsized = badge_text_w > (badge_rect.width() - m.space_sm * 2.0) + 0.5;
    crate::egui_shell::ui_kit::paint_status_badge_in_rect(
        &painter,
        badge_rect,
        tokens,
        crate::egui_shell::ui_kit::StatusBadgeSpec::new(&item.category_badge, badge_tone).with_disabled(!item.enabled),
    );

    // 2. Optional trailing shortcut pill on Rail 3 (dimmed proportionally on disabled rows)
    let mut right_limit = rect.right() - m.space_md;
    if !item.shortcut.is_empty() {
        let plat_sc = format_shortcut_for_platform_locale(&item.shortcut, tokens.locale);
        let pill_rect = crate::egui_shell::ui_kit::paint_shortcut_pill_right_aligned(
            &painter,
            rect,
            right_limit,
            badge_rect.right() + m.space_xxl + m.space_xl,
            &plat_sc,
            tokens,
            item.enabled,
        );
        right_limit = pill_rect.left() - m.space_md;
    }

    // 3. Rail 2: aligned title + persistent muted description
    let text_left = rect.left() + leading_pad + rail_w + m.space_md;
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
        return PaintedSearchRow { title_ellipsized, subtitle_visible: true, subtitle_ellipsized, badge_ellipsized };
    }

    if item.subtitle.is_empty() {
        let (title_galley, title_ellipsized) =
            layout_highlighted_search_title(ui.painter(), &item.title, &item.match_spans, avail_w, title_color, hi_color, m.font_ui_body_pt);
        painter.galley(Pos2::new(text_left, (rect.center().y - title_galley.size().y * 0.5).round()), title_galley, title_color);
        return PaintedSearchRow { title_ellipsized, subtitle_visible: false, subtitle_ellipsized: false, badge_ellipsized };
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
        PaintedSearchRow { title_ellipsized: false, subtitle_visible: true, subtitle_ellipsized, badge_ellipsized }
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
        PaintedSearchRow { title_ellipsized, subtitle_visible: true, subtitle_ellipsized, badge_ellipsized }
    } else {
        painter.galley(Pos2::new(text_left, (rect.center().y - full_title_galley.size().y * 0.5).round()), full_title_galley, title_color);
        PaintedSearchRow { title_ellipsized: full_ellipsized, subtitle_visible: false, subtitle_ellipsized: false, badge_ellipsized }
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
) -> bool {
    let PaletteRowsRenderCtx { app, items, row_range, row_h, tokens } = ctx;
    let mut selected_title_ellipsized = false;
    for idx in row_range {
        let Some(item) = items.get(idx) else {
            continue;
        };
        let is_selected = idx == *selected_index;
        let row_w = ui.available_width().max(120.0);
        let (slot_rect, slot_resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
        let visible_rect = slot_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
        if visible_rect.height() < row_h * 0.5 || visible_rect.width() < 12.0 {
            continue;
        }
        let rect = slot_rect.shrink2(Vec2::new(0.0, 1.0));
        let resp = ui.interact(rect, slot_resp.id.with(idx), if item.enabled { Sense::click() } else { Sense::hover() });
        if resp.hovered() {
            state.hovered_index = Some(idx);
        }

        let bg = if is_selected {
            if item.enabled { tokens.active_bg } else { tokens.surface_card.lerp_to_gamma(tokens.active_bg, 0.78) }
        } else if !item.enabled {
            Color32::TRANSPARENT
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            tokens.surface_bg
        };
        let border = if is_selected {
            let stroke_col = if item.enabled { tokens.accent } else { tokens.accent.gamma_multiply(0.75) };
            Stroke::new(tokens.metrics.stroke_thin_pt, stroke_col)
        } else {
            Stroke::NONE
        };
        let row_clip = rect.intersect(ui.clip_rect());
        let row_radius = CornerRadius::same(tokens.metrics.radius_sm);
        ui.painter().with_clip_rect(row_clip).rect_filled(rect, row_radius, bg);
        if border != Stroke::NONE {
            ui.painter().with_clip_rect(row_clip).rect_stroke(rect, row_radius, border, StrokeKind::Inside);
        }
        if is_selected {
            let bar_col = if item.enabled { tokens.accent } else { tokens.accent.gamma_multiply(0.75) };
            let bar_rect = Rect::from_min_max(
                Pos2::new(rect.left() + 1.5, rect.top() + 5.0),
                Pos2::new(rect.left() + 4.5, (rect.bottom() - 5.0).max(rect.top() + 6.0)),
            );
            ui.painter().with_clip_rect(row_clip).rect_filled(bar_rect, CornerRadius::same(2), bar_col);
        }

        let row_paint = paint_unified_search_row_content(ui, rect, item, tokens);
        if is_selected {
            selected_title_ellipsized = row_paint.title_ellipsized;
        }

        let command_id_opt = match &item.action {
            UnifiedSearchAction::RunCommand { command_id, .. } => Some(command_id.as_str()),
            _ => None,
        };
        let reason = (!item.enabled).then(|| disabled_reason_for_item(app, item));
        let include_subtitle_in_name = matches!(item.action, UnifiedSearchAction::ActivateSheet(_) | UnifiedSearchAction::JumpToColumn { .. })
            && !item.subtitle.trim().is_empty();
        let ak_label = if include_subtitle_in_name { format!("{} — {}", item.title, item.subtitle) } else { item.title.clone() };
        let ak_label_for_info = ak_label.clone();
        resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, item.enabled, is_selected, ak_label_for_info.clone()));
        let ak_desc = match (reason, item.subtitle.is_empty() || include_subtitle_in_name) {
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
        let inspect_label = if include_subtitle_in_name { ak_label.as_str() } else { item.title.as_str() };
        meta.record_ranked_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: &wid,
                role: "button",
                label: inspect_label,
                command_id: command_id_opt,
                value: row_paint.subtitle_visible.then(|| json!(item.subtitle)),
                enabled: item.enabled,
                disabled_reason: reason,
                z_layer: ZLayer::ModalDialog,
                ellipsized: row_paint.title_ellipsized,
                full_label: row_paint.title_ellipsized.then_some(inspect_label),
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
            let _ = super::ui_kit::restore_modal_opener_focus(
                ui.ctx(),
                app.document().active_sheet_id.as_ref().map(curvebook_doc::SheetId::as_str),
                true,
            );
            commit_unified_search_item(app, item, intents);
        }
    }
    selected_title_ellipsized
}

fn render_palette_footer(ui: &mut egui::Ui, app: &UiApp, selected: Option<&UnifiedSearchItem>, selected_title_ellipsized: bool, tokens: &Tokens) {
    let preview_w = ui.available_width().max(80.0);
    let max_w = (preview_w - tokens.metrics.space_sm).max(40.0);
    let font_size = tokens.metrics.font_ui_small_pt;
    let (galley, fallback_color) = match selected {
        Some(item) if !item.enabled => {
            let disabled_line = format!("{}: {}", tr(&app.locale, "palette.disabled_prefix"), disabled_reason_for_item(app, item));
            if item.subtitle.is_empty() {
                (layout_palette_wrapped(ui.painter(), &disabled_line, max_w, tokens.text_muted, font_size, 2), tokens.text_muted)
            } else {
                let detail = if selected_title_ellipsized { format!("{} — {}", item.title, item.subtitle) } else { item.subtitle.clone() };
                let (_, detail_ellipsized) = layout_palette_line(ui.painter(), &detail, max_w, tokens.text_primary, font_size);
                let mut job = egui::text::LayoutJob::default();
                let desc_fmt = egui::TextFormat::simple(FontId::proportional(font_size), tokens.text_primary);
                let reason_fmt = egui::TextFormat::simple(FontId::proportional(font_size), tokens.text_muted);
                if !detail_ellipsized {
                    job.append(&detail, 0.0, desc_fmt);
                    job.append("\n", 0.0, reason_fmt.clone());
                    job.append(&disabled_line, 0.0, reason_fmt);
                } else {
                    job.append(&disabled_line, 0.0, reason_fmt.clone());
                    job.append(" — ", 0.0, reason_fmt);
                    job.append(&detail, 0.0, desc_fmt);
                }
                job.wrap =
                    egui::text::TextWrapping { max_width: max_w.max(8.0), max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
                (ui.painter().layout_job(job), tokens.text_primary)
            }
        }
        Some(item) if !item.subtitle.is_empty() => {
            let detail = if selected_title_ellipsized { format!("{} — {}", item.title, item.subtitle) } else { item.subtitle.clone() };
            (layout_palette_wrapped(ui.painter(), &detail, max_w, tokens.text_primary, font_size, 2), tokens.text_primary)
        }
        _ => {
            (layout_palette_wrapped(ui.painter(), tr(&app.locale, "palette.footer_hint"), max_w, tokens.text_muted, font_size, 2), tokens.text_muted)
        }
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(preview_w, palette_footer_height(tokens)), Sense::hover());
    ui.painter().with_clip_rect(rect).galley(
        Pos2::new(rect.left() + tokens.metrics.space_xxs, (rect.center().y - galley.size().y * 0.5).max(rect.top()).round()),
        galley,
        fallback_color,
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

fn ghost_target_item(items: &[UnifiedSearchItem], selected_index: usize) -> Option<&UnifiedSearchItem> {
    items.get(selected_index).filter(|r| r.enabled).or_else(|| items.iter().find(|r| r.enabled))
}

fn push_palette_query_patch(query: &str, intents: &mut PendingUiIntents) {
    intents.push(UiIntent::SetCommandPaletteQuery { query: query.to_owned() });
}

fn layout_palette_line(painter: &egui::Painter, text: &str, max_width: f32, color: Color32, font_size: f32) -> (Arc<egui::Galley>, bool) {
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), egui::TextFormat::simple(FontId::proportional(font_size), color));
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(8.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    let ellipsized = galley.elided;
    (galley, ellipsized)
}

fn layout_palette_wrapped(painter: &egui::Painter, text: &str, max_width: f32, color: Color32, font_size: f32, max_rows: usize) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), egui::TextFormat::simple(FontId::proportional(font_size), color));
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(8.0), max_rows, break_anywhere: false, overflow_character: Some('…') };
    painter.layout_job(job)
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
