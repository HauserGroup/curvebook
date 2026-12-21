//! Redesigned `Settings › Keyboard Shortcuts` tab (`V4.6`, `V4.11`, `V4.12`, `V7.4`, `V7.5`, `I5.9`, `I6.8`).

use curvebook_math::SafeClamp;
use egui::scroll_area::ScrollBarVisibility;
use egui::{Context, CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{command_label, tr};
use crate::inspect::ZLayer;
use crate::menus::shortcuts::{ShortcutBinding, ShortcutRegistry, format_shortcut_for_platform_locale, normalize_shortcut_combo};
use crate::menus::{command_aliases, localized_command_synonyms, ui_command_menu_info};
use crate::theme::UiThemeMode;

use super::super::fonts::section_heading_font_id;
use super::super::form_ctx::FormCtx;
use super::super::ui_kit::{
    self, ButtonSpec, ButtonWidth, SegmentedOption, StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, TooltipMode, TooltipSpec,
    apply_muted_scroll_visuals, centered_singleline_text_y, elided_galley, ghost_button, input_border_scope, paint_focus_ring_snapped,
    paint_hline_snapped, paint_scroll_overflow_cue, paint_shortcut_pill_right_aligned, paint_status_badge_in_rect, segmented_control, settings_card,
    show_card_frame, show_tooltip_with_mode, singleline_text_edit, toggle_button,
};
use super::super::widgets::paint_hover_row;
use super::super::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use super::{AppModalsEguiState, ShortcutFilterMode};

#[derive(Clone, Copy)]
pub(super) struct ShortcutsTabCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) locale: &'a str,
    pub(super) body_w: f32,
    pub(super) body_max_h: f32,
    pub(super) tokens: &'a Tokens,
}

#[derive(Clone, Copy)]
struct ShortcutRowEntry<'a> {
    binding: &'a ShortcutBinding,
    category_label: &'static str,
    localized_label: &'a str,
}

struct PreparedShortcutRow<'a> {
    binding: &'a ShortcutBinding,
    category_rank: u8,
    category_label: &'static str,
    localized_label: String,
    sort_label: String,
    display_combo: String,
}

/// Resolve a scientist-domain category rank and i18n key for `command_id` (matching `I4.3` / `DP2.1`).
fn shortcut_category_key(command_id: &str) -> (u8, &'static str) {
    let raw_menu_path = curvebook_engine::cmd::registry().get(command_id).map(|spec| spec.menu_path).filter(|path| !path.is_empty()).or_else(|| {
        let (_bucket, path) = ui_command_menu_info(command_id);
        (path != "UI").then_some(path)
    });

    if let Some(path) = raw_menu_path {
        let top = path.split('/').next().unwrap_or(path).split('>').next().unwrap_or(path).trim();
        match top {
            "File" => return (0, "menu.file"),
            "Edit" => return (1, "menu.edit"),
            "View" | "Tools" => return (2, "menu.view"),
            "Data" | "Table" | "Sheet" => return (3, "menu.data"),
            "Insert" => return (4, "menu.insert"),
            "Analyze" | "Analysis" => return (5, "menu.analyze"),
            "Graph" | "Change" => return (6, "menu.graph"),
            "Arrange" | "Layout" => return (7, "menu.arrange"),
            "Family" => return (8, "menu.family"),
            "Window" => return (9, "menu.window"),
            "Help" => return (10, "menu.help"),
            _ => {}
        }
    }

    if command_id.starts_with("project.") || command_id.starts_with("file.") || command_id.starts_with("export.") {
        (0, "menu.file")
    } else if command_id.starts_with("edit.") || command_id.starts_with("app.preferences") {
        (1, "menu.edit")
    } else if command_id.starts_with("view.") || command_id.starts_with("ui.zoom.") || command_id.starts_with("ui.navigator.") {
        (2, "menu.view")
    } else if command_id.starts_with("table.") || command_id.starts_with("sheet.") || command_id.starts_with("info.") {
        (3, "menu.data")
    } else if command_id.starts_with("analysis.")
        || command_id.starts_with("analyze.")
        || command_id.starts_with("fit.")
        || command_id.starts_with("stats.")
        || command_id.starts_with("transform.")
        || command_id.starts_with("result.")
    {
        (5, "menu.analyze")
    } else if command_id.starts_with("graph.") || command_id.starts_with("ui.graph.") {
        (6, "menu.graph")
    } else if command_id.starts_with("layout.") || command_id.starts_with("ui.layout.") {
        (7, "menu.arrange")
    } else if command_id.starts_with("ui.family.") {
        (8, "menu.family")
    } else if command_id.starts_with("window.") || command_id.starts_with("ui.pane.") || command_id.starts_with("ui.split.") {
        (9, "menu.window")
    } else if command_id.starts_with("help.") || command_id.starts_with("app.") {
        (10, "menu.help")
    } else {
        (2, "menu.view")
    }
}

/// Produce a diacritic-folded lowercase sort key so German umlauts (`ö` before `s`, `ä` with `a`,
/// `ü` with `u`, `ß` as `ss`) and accented Latin labels sort in natural alphabetical order.
fn sort_fold_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars().flat_map(char::to_lowercase) {
        match ch {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'ß' => out.push_str("ss"),
            other => out.push(other),
        }
    }
    out
}

/// Format a canonical shortcut string for the editable combo text input so Windows/Linux users
/// see `Ctrl+S` (English) or `Strg+S` (German) matching the shortcut pills and conflict text.
fn format_combo_for_editor(canonical: &str, locale: &str) -> String {
    if canonical.is_empty() {
        String::new()
    } else if cfg!(target_os = "macos") {
        canonical.to_owned()
    } else {
        format_shortcut_for_platform_locale(canonical, locale)
    }
}

/// Swap `Ctrl+` and `Cmd+` on non-macOS platforms so conflict checks treat `Ctrl+Z` (typed by a
/// Linux/Windows user) as conflicting with canonical `Cmd+Z` (`edit.undo`).
fn non_macos_primary_modifier_sibling(normalized: &str) -> Option<String> {
    if cfg!(target_os = "macos") || normalized.is_empty() {
        return None;
    }
    let has_cmd = normalized.split('+').any(|p| p == "Cmd");
    let has_ctrl = normalized.split('+').any(|p| p == "Ctrl");
    if has_cmd == has_ctrl {
        return None;
    }
    let swapped = if has_ctrl { normalized.replacen("Ctrl+", "Cmd+", 1) } else { normalized.replacen("Cmd+", "Ctrl+", 1) };
    normalize_shortcut_combo(&swapped).ok()
}

fn find_platform_conflict<'a>(
    active_shortcuts: &'a ShortcutRegistry,
    normalized: &str,
    binding_opt: Option<&ShortcutBinding>,
    cmd_id: &str,
) -> Option<&'a str> {
    let check = |candidate: &str| match binding_opt.map(|b| b.scope) {
        Some(sc) => active_shortcuts.find_conflict_with_scope(candidate, sc, Some(cmd_id)),
        None => active_shortcuts.find_conflict(candidate, Some(cmd_id)),
    };
    check(normalized).or_else(|| non_macos_primary_modifier_sibling(normalized).and_then(|sib| check(&sib)))
}

fn localized_command_name(locale: &str, active_shortcuts: &ShortcutRegistry, command_id: &str) -> String {
    let fallback = active_shortcuts.get(command_id).map_or(command_id, |b| b.label.as_str());
    command_label(locale, command_id, fallback).to_owned()
}

fn format_localized_conflict(active_shortcuts: &ShortcutRegistry, normalized_combo: &str, other_cmd: &str, locale: &str) -> String {
    let display_combo = format_shortcut_for_platform_locale(normalized_combo, locale);
    let other_name = localized_command_name(locale, active_shortcuts, other_cmd);
    tr(locale, "prefs.shortcuts.conflict").replace("{combo}", &display_combo).replace("{command}", &other_name)
}

fn matches_search_needle(
    binding: &ShortcutBinding,
    localized_label: &str,
    display_combo: &str,
    category_label: &str,
    locale: &str,
    needle: &str,
) -> bool {
    if needle.is_empty() {
        return true;
    }
    if localized_label.to_lowercase().contains(needle)
        || binding.label.to_lowercase().contains(needle)
        || binding.command_id.to_lowercase().contains(needle)
        || binding.active_combo.to_lowercase().contains(needle)
        || display_combo.to_lowercase().contains(needle)
        || category_label.to_lowercase().contains(needle)
    {
        return true;
    }
    if command_aliases(&binding.command_id).iter().any(|alias| alias.to_lowercase().contains(needle)) {
        return true;
    }
    localized_command_synonyms(locale, &binding.command_id).is_some_and(|syns| syns.to_lowercase().contains(needle))
}

fn measure_button_w(ui: &Ui, tokens: &Tokens, label: &str) -> f32 {
    let m = tokens.metrics;
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(m.font_ui_body_pt), tokens.text_primary);
    (galley.size().x + m.space_xl).ceil().max(m.min_hit_target_pt * 2.0)
}

fn measure_segmented_w(ui: &Ui, tokens: &Tokens, labels: &[&str]) -> f32 {
    let m = tokens.metrics;
    let font = FontId::proportional(m.font_ui_body_pt);
    let max_cell = labels
        .iter()
        .map(|lbl| ui.painter().layout_no_wrap((*lbl).to_owned(), font.clone(), tokens.text_primary).size().x + m.space_lg)
        .fold(m.min_hit_target_pt * 2.0, f32::max);
    #[allow(clippy::cast_precision_loss)]
    let total = max_cell * (labels.len() as f32) + m.space_xs * 2.0;
    total.ceil()
}

fn high_contrast_ghost_border(tokens: &Tokens, enabled: bool) -> Option<egui::Color32> {
    matches!(tokens.mode, UiThemeMode::HighContrast).then_some(if enabled { tokens.button_border } else { tokens.divider })
}

fn show_shortcut_card(ui: &mut Ui, tokens: &Tokens, compact: bool, add_contents: impl FnOnce(&mut Ui)) {
    let m = tokens.metrics;
    if compact {
        #[allow(clippy::cast_possible_truncation)]
        let margin = egui::Margin::symmetric(m.space_lg as i8, m.space_xs as i8);
        show_card_frame(ui, tokens, margin, CornerRadius::same(m.radius_lg), tokens.elevation_card, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    } else {
        settings_card(ui, tokens, None, add_contents);
    }
}

#[derive(Clone, Copy)]
struct ToolbarLayoutSpec<'a> {
    tokens: &'a Tokens,
    active_shortcuts: &'a ShortcutRegistry,
    locale: &'a str,
    body_w: f32,
    single_row: bool,
    seg_w: f32,
    reset_all_w: f32,
    has_any_customized: bool,
}

#[derive(Clone, Copy)]
struct RowRenderLayout<'a> {
    tokens: &'a Tokens,
    locale: &'a str,
    row_w: f32,
    row_h: f32,
    is_last: bool,
}

#[derive(Clone, Copy)]
struct EditorCardLayout<'a> {
    tokens: &'a Tokens,
    active_shortcuts: &'a ShortcutRegistry,
    locale: &'a str,
    compact_height: bool,
    editor_inner_h: f32,
    editor_head_gap: f32,
    editor_input_w: f32,
    editor_btn_gap: f32,
    wrap_controls: bool,
}

pub(super) fn render_prefs_shortcuts(
    ui: &mut Ui,
    ctx: ShortcutsTabCtx<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ShortcutsTabCtx { app, locale, body_w, body_max_h, tokens } = ctx;
    let m = tokens.metrics;
    let active_shortcuts = state.preferences.effective_shortcuts(&app.shortcuts).clone();
    let has_any_customized = active_shortcuts.bindings().any(ShortcutBinding::is_customized);

    let ctrl_h = m.min_toolbar_target_pt;
    let seg_labels =
        [tr(locale, "prefs.shortcuts.filter_all"), tr(locale, "prefs.shortcuts.filter_assigned"), tr(locale, "prefs.shortcuts.filter_modified")];
    let reset_all_lbl = tr(locale, "prefs.shortcuts.reset_all");
    let seg_w = measure_segmented_w(ui, tokens, &seg_labels).min(body_w);
    let reset_all_w = measure_button_w(ui, tokens, reset_all_lbl).min(body_w);
    let search_min_w = m.min_hit_target_pt * 5.0; // 120 pt so German fits on 1 row at 640x420
    let single_row_toolbar = search_min_w + m.space_md + seg_w + m.space_md + reset_all_w <= body_w;
    let toolbar_h = if single_row_toolbar { ctrl_h } else { ctrl_h * 2.0 + m.space_md };

    let compact_height = body_max_h < m.navigator_default_w + m.space_xl;
    let section_gap = if compact_height { m.space_md } else { m.space_lg };
    let card_pad_v = if compact_height { m.space_xs } else { m.space_md };

    // Use zero implicit `item_spacing.y` across the three top-level zones so vertical heights stay
    // exact down to the pixel and compact `640x420` viewports never clip or spawn nested scrollbars.
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        // 1. Top filter & toolbar row aligned to the modal's leading/trailing rails (`V4.11`, `V7.4`, `V3.6`).
        render_shortcuts_toolbar(
            ui,
            ToolbarLayoutSpec {
                tokens,
                active_shortcuts: &active_shortcuts,
                locale,
                body_w,
                single_row: single_row_toolbar,
                seg_w,
                reset_all_w,
                has_any_customized,
            },
            state,
            meta,
            intents,
        );

        ui.add_space(section_gap);

        // Compute fixed editor slot geometry deterministically from `body_w`, `body_max_h`, and locale so
        // selecting a row or showing a conflict error never shifts the list or resizes the modal (`V4.12`).
        let card_inner_w = (body_w - m.space_lg * 2.0).max(m.navigator_min_w);
        let editor_input_w =
            if card_inner_w < m.split_center_preferred_w * 0.76 { m.min_hit_target_pt * 4.0 } else { m.navigator_min_w - m.space_xl };
        let editor_btn_gap = if card_inner_w < m.split_center_preferred_w * 0.76 { m.space_xs } else { m.space_md };
        let editor_controls_wrap = editor_controls_need_two_rows(ui, tokens, locale, card_inner_w, editor_input_w, editor_btn_gap);
        let editor_ctrl_block_h = if editor_controls_wrap { ctrl_h * 2.0 + m.space_xs } else { ctrl_h };
        let editor_head_gap = if compact_height { m.space_xs } else { m.space_md };
        let feedback_slot_h = m.line_height_ui_small_pt * 2.0;
        let editor_inner_h = m.line_height_ui_body_pt + editor_head_gap + editor_ctrl_block_h + m.space_xs + feedback_slot_h;
        let editor_card_outer_h = editor_inner_h + card_pad_v * 2.0 + m.stroke_thin_pt * 2.0;

        // 2. Command list inside a `radius_lg` `settings_card` (`V7.5`, `V4.6`, `V4.11`).
        let row_h = if compact_height { m.min_toolbar_target_pt } else { m.panel_header_h }; // 28 pt compact / 32 pt desktop (>= 24 pt WCAG 2.5.8)
        let non_list_h = toolbar_h + section_gap + card_pad_v * 2.0 + m.stroke_thin_pt * 2.0 + section_gap + editor_card_outer_h;
        let min_list_h = if compact_height { row_h * 2.0 } else { row_h * 4.0 };
        let max_list_h = row_h * 10.0;
        let raw_list_h = (body_max_h - non_list_h).clamp_or_lo(min_list_h, max_list_h);
        let list_viewport_h = ((raw_list_h / row_h).floor() * row_h).max(min_list_h);

        let matching = collect_matching_shortcuts(&active_shortcuts, &state.preferences.shortcut_search, state.preferences.shortcut_filter, locale);

        let list_card_top = ui.cursor().top();
        show_shortcut_card(ui, tokens, compact_height, |ui| {
            let inner_w = ui.available_width().max(m.navigator_min_w);
            if matching.is_empty() {
                let empty_msg = match state.preferences.shortcut_filter {
                    ShortcutFilterMode::Modified if state.preferences.shortcut_search.trim().is_empty() => {
                        tr(locale, "prefs.shortcuts.empty_modified")
                    }
                    _ => tr(locale, "prefs.shortcuts.empty_filter"),
                };
                let (empty_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, list_viewport_h), Sense::hover());
                let font = FontId::proportional(m.font_ui_body_pt);
                let (galley, _) =
                    elided_galley(ui.painter(), empty_msg, font, tokens.text_muted, (inner_w - m.space_xl).max(m.min_hit_target_pt), false);
                let pos = Pos2::new(empty_rect.center().x - galley.size().x * 0.5, centered_singleline_text_y(ui.painter(), empty_rect, &galley));
                ui.painter().galley(pos, galley, tokens.text_muted);
                return;
            }

            let scroll_gutter = m.scroll_bar_hover_thickness + m.space_md;
            let row_w = (inner_w - scroll_gutter).max(m.navigator_min_w - m.space_xl);
            let saved_scroll = apply_muted_scroll_visuals(ui, tokens);
            let scroll_out = egui::ScrollArea::vertical()
                .id_salt("prefs.shortcuts.list")
                .min_scrolled_height(list_viewport_h)
                .max_height(list_viewport_h)
                .auto_shrink([false, false])
                .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                .show_rows(ui, row_h, matching.len(), |ui, row_range| {
                    saved_scroll.restore(ui);
                    ui.set_width(row_w);
                    ui.set_max_width(row_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for idx in row_range {
                        let Some(row) = matching.get(idx) else {
                            continue;
                        };
                        let is_last = idx + 1 == matching.len();
                        render_shortcut_list_row(ui, RowRenderLayout { tokens, locale, row_w, row_h, is_last }, row, state, meta);
                    }
                });
            saved_scroll.restore(ui);
            paint_scroll_overflow_cue(ui, tokens, scroll_out.inner_rect, scroll_out.content_size, scroll_out.state.clamped_offset());
        });
        let list_card_bottom = ui.cursor().top();
        let list_rect =
            Rect::from_min_max(Pos2::new(ui.min_rect().left(), list_card_top), Pos2::new(ui.min_rect().left() + body_w, list_card_bottom));
        let list_id = ui.make_persistent_id("prefs.shortcuts.list.region");
        let list_resp = ui.interact(list_rect, list_id, Sense::hover());
        let list_lbl = tr(locale, "prefs.cat.shortcuts").to_owned();
        list_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::List, true, list_lbl.clone()));
        FormCtx::modal(ui, tokens, meta).record_if_visible(
            &list_resp,
            FrameInspectEntryInput::new("prefs.shortcuts.list", "list", tr(locale, "prefs.cat.shortcuts"))
                .value(Some(json!({ "count": matching.len() }))),
        );

        ui.add_space(section_gap);

        // 3. Fixed-slot shortcut editor card below the list (constant height -> zero layout jump, `V4.12`).
        render_shortcut_editor_card(
            ui,
            EditorCardLayout {
                tokens,
                active_shortcuts: &active_shortcuts,
                locale,
                compact_height,
                editor_inner_h,
                editor_head_gap,
                editor_input_w,
                editor_btn_gap,
                wrap_controls: editor_controls_wrap,
            },
            state,
            meta,
            intents,
        );
    });
}

fn render_shortcuts_toolbar(
    ui: &mut Ui,
    spec: ToolbarLayoutSpec<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ToolbarLayoutSpec { tokens, active_shortcuts, locale, body_w, single_row, seg_w, reset_all_w, has_any_customized } = spec;
    let m = tokens.metrics;
    let ctrl_h = m.min_toolbar_target_pt;
    let render_search = |ui: &mut Ui, meta: &mut FrameInspectMeta, state: &mut AppModalsEguiState, width: f32| {
        let placeholder = tr(locale, "prefs.shortcuts.search_placeholder");
        let search_resp = input_border_scope(ui, tokens, |ui| {
            ui.add(
                singleline_text_edit(&mut state.preferences.shortcut_search)
                    .hint_text(placeholder)
                    .desired_width(width)
                    .min_size(Vec2::new(width, ctrl_h)),
            )
        });
        FormCtx::modal(ui, tokens, meta).record_input(&search_resp, "prefs.shortcuts.search", placeholder, &state.preferences.shortcut_search, true);
    };

    let render_filter = |ui: &mut Ui, meta: &mut FrameInspectMeta, state: &mut AppModalsEguiState, width: f32| {
        let options = [
            SegmentedOption {
                widget_id: "prefs.shortcuts.filter.all",
                label: tr(locale, "prefs.shortcuts.filter_all"),
                tooltip: None,
                value: Some(json!("all")),
                disabled_reason: None,
            },
            SegmentedOption {
                widget_id: "prefs.shortcuts.filter.assigned",
                label: tr(locale, "prefs.shortcuts.filter_assigned"),
                tooltip: None,
                value: Some(json!("assigned")),
                disabled_reason: None,
            },
            SegmentedOption {
                widget_id: "prefs.shortcuts.filter.modified",
                label: tr(locale, "prefs.shortcuts.filter_modified"),
                tooltip: None,
                value: Some(json!("modified")),
                disabled_reason: None,
            },
        ];
        let active_idx = match state.preferences.shortcut_filter {
            ShortcutFilterMode::All => 0,
            ShortcutFilterMode::Assigned => 1,
            ShortcutFilterMode::Modified => 2,
        };
        ui.allocate_ui_with_layout(Vec2::new(width, ctrl_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            if let Some(chosen) = segmented_control(ui, tokens, meta, &options, active_idx, true, ZLayer::ModalDialog)
                && let Some(&mode) = ShortcutFilterMode::ALL.get(chosen)
            {
                state.preferences.shortcut_filter = mode;
            }
        });
    };

    let render_reset_all = |ui: &mut Ui, meta: &mut FrameInspectMeta, state: &mut AppModalsEguiState, intents: &mut PendingUiIntents| {
        let disabled_reason = (!has_any_customized).then(|| tr(locale, "prefs.shortcuts.reset_all_disabled"));
        let (_, clicked) = ghost_button(
            ui,
            tokens,
            Some(meta),
            ButtonSpec {
                widget_id: "prefs.shortcuts.reset_all",
                tooltip: Some(tr(locale, "tooltip.app.prefs.shortcut_reset_all")),
                width: ButtonWidth::Fixed(reset_all_w),
                height: ctrl_h,
                enabled: has_any_customized,
                disabled_reason,
                border_override: high_contrast_ghost_border(tokens, has_any_customized),
                z_layer: ZLayer::ModalDialog,
                tooltip_mode: TooltipMode::ModalAlwaysOpen,
                ..ButtonSpec::new(tr(locale, "prefs.shortcuts.reset_all"))
            },
        );
        if clicked {
            state.preferences.shortcut_conflict_error = None;
            state.preferences.shortcut_capture_armed = false;
            if let Some(sel_id) = state.preferences.selected_shortcut_command.as_deref()
                && let Some(binding) = active_shortcuts.get(sel_id)
            {
                state.preferences.shortcut_combo_draft = format_combo_for_editor(&binding.default_combo, locale);
            }
            intents.push(UiIntent::ResetShortcutBinding { command_id: None });
        }
    };

    if single_row {
        let search_w = (body_w - seg_w - reset_all_w - m.space_md * 2.0).max(m.min_hit_target_pt * 4.0);
        ui.allocate_ui_with_layout(Vec2::new(body_w, ctrl_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = m.space_md;
            render_search(ui, meta, state, search_w);
            render_filter(ui, meta, state, seg_w);
            render_reset_all(ui, meta, state, intents);
        });
    } else {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = m.space_md;
            render_search(ui, meta, state, body_w);
            ui.allocate_ui_with_layout(Vec2::new(body_w, ctrl_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = m.space_md;
                let clamped_seg_w = seg_w.min((body_w - reset_all_w - m.space_md).max(m.min_hit_target_pt * 3.0));
                render_filter(ui, meta, state, clamped_seg_w);
                let spacer = (body_w - clamped_seg_w - reset_all_w - m.space_md * 2.0).max(0.0);
                if spacer > 0.0 {
                    ui.add_space(spacer);
                }
                render_reset_all(ui, meta, state, intents);
            });
        });
    }
}

fn collect_matching_shortcuts<'a>(
    active_shortcuts: &'a ShortcutRegistry,
    search: &str,
    filter: ShortcutFilterMode,
    locale: &str,
) -> Vec<PreparedShortcutRow<'a>> {
    let needle = search.trim().to_lowercase();
    let mut rows: Vec<PreparedShortcutRow<'a>> = active_shortcuts
        .bindings()
        .filter_map(|binding| {
            match filter {
                ShortcutFilterMode::All => {}
                ShortcutFilterMode::Assigned => {
                    if binding.active_combo.is_empty() {
                        return None;
                    }
                }
                ShortcutFilterMode::Modified => {
                    if !binding.is_customized() {
                        return None;
                    }
                }
            }
            let (category_rank, category_key) = shortcut_category_key(&binding.command_id);
            let category_label = tr(locale, category_key);
            let localized_label = command_label(locale, &binding.command_id, &binding.label).to_owned();
            let display_combo =
                if binding.active_combo.is_empty() { String::new() } else { format_shortcut_for_platform_locale(&binding.active_combo, locale) };
            if !matches_search_needle(binding, &localized_label, &display_combo, category_label, locale, &needle) {
                return None;
            }
            let sort_label = sort_fold_label(&localized_label);
            Some(PreparedShortcutRow { binding, category_rank, category_label, localized_label, sort_label, display_combo })
        })
        .collect();

    // Default ordering: assigned shortcuts first, then scientist task/menu domain, then diacritic-folded localized label.
    rows.sort_by(|a, b| {
        let a_unbound = a.binding.active_combo.is_empty();
        let b_unbound = b.binding.active_combo.is_empty();
        a_unbound
            .cmp(&b_unbound)
            .then_with(|| a.category_rank.cmp(&b.category_rank))
            .then_with(|| a.sort_label.cmp(&b.sort_label))
            .then_with(|| a.binding.command_id.cmp(&b.binding.command_id))
    });
    rows
}

fn render_shortcut_list_row(
    ui: &mut Ui,
    layout: RowRenderLayout<'_>,
    row: &PreparedShortcutRow<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
) {
    let RowRenderLayout { tokens, locale, row_w, row_h, is_last } = layout;
    let m = tokens.metrics;
    let binding = row.binding;
    let selected = state.preferences.selected_shortcut_command.as_deref() == Some(binding.command_id.as_str());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
    let hovered = resp.hovered();

    let mut pill_rect = Rect::NOTHING;
    let mut label_ellipsized = false;

    if ui.is_rect_visible(rect) {
        paint_hover_row(ui, rect, CornerRadius::same(m.radius_md), hovered, selected, tokens);
        if resp.has_focus() {
            paint_focus_ring_snapped(ui.painter(), rect, CornerRadius::same(m.radius_md), tokens);
        }
        if !is_last && !selected && !hovered {
            paint_hline_snapped(
                ui.painter(),
                rect.left() + m.space_md,
                rect.right() - m.space_md,
                rect.bottom(),
                Stroke::new(m.stroke_thin_pt, tokens.divider),
            );
        }

        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let trailing_right = rect.right() - m.space_md;
        let label_left = rect.left() + m.space_lg;
        let min_pill_left = label_left + m.navigator_min_w * 0.5;

        // Trailing rail: styled shortcut pill or muted "Not set" label.
        let mut right_limit = if row.display_combo.is_empty() {
            let not_set = tr(locale, "prefs.shortcuts.not_set");
            let font = FontId::proportional(m.font_ui_small_pt);
            let galley = ui.painter().layout_no_wrap(not_set.to_owned(), font, tokens.text_muted);
            let left_x = (trailing_right - galley.size().x).max(min_pill_left);
            let pos = Pos2::new(left_x, centered_singleline_text_y(ui.painter(), rect, &galley));
            painter.galley(pos, galley, tokens.text_muted);
            pill_rect = Rect::from_min_max(Pos2::new(left_x - m.space_xs, rect.top()), Pos2::new(trailing_right, rect.bottom()));
            left_x - m.space_md
        } else {
            pill_rect = paint_shortcut_pill_right_aligned(&painter, rect, trailing_right, min_pill_left, &row.display_combo, tokens, true);
            pill_rect.left() - m.space_md
        };

        // Non-colour-only semantic cue for customized bindings (`V2.5`: dot + text, never raw ` *`).
        if binding.is_customized() {
            let mod_lbl = tr(locale, "prefs.shortcuts.modified");
            let badge_font = FontId::proportional(m.font_ui_small_pt);
            let text_w = ui.painter().layout_no_wrap(mod_lbl.to_owned(), badge_font, tokens.link_green).size().x;
            let badge_w = (text_w + m.space_md * 2.0 + m.space_md + m.space_xs).ceil();
            let badge_h = m.line_height_ui_body_pt;
            let badge_left = right_limit - badge_w;
            if badge_left > min_pill_left {
                let badge_rect = Rect::from_min_size(Pos2::new(badge_left, (rect.center().y - badge_h * 0.5).round()), Vec2::new(badge_w, badge_h));
                paint_status_badge_in_rect(
                    &painter,
                    badge_rect,
                    tokens,
                    StatusBadgeSpec::new(mod_lbl, StatusBadgeTone::Provenance).with_cue(StatusBadgeCue::Dot),
                );
                right_limit = badge_rect.left() - m.space_md;
            }
        }

        // Rail 2 (aligned domain column when viewport width comfortably supports 3 rails, `V4.11`).
        let trailing_zone_w = m.navigator_min_w + m.space_md;
        let cat_col_w = m.macos_traffic_lights_inset_w + m.space_md;
        let show_category_col = row_w >= m.split_center_preferred_w * 0.6;
        let label_right_limit = if show_category_col {
            let cat_left = (trailing_right - trailing_zone_w - cat_col_w).max(label_left + m.navigator_min_w);
            let cat_avail = (right_limit - cat_left - m.space_md).min(cat_col_w);
            if cat_avail >= m.min_hit_target_pt * 1.5 {
                let (cat_galley, _) =
                    elided_galley(ui.painter(), row.category_label, FontId::proportional(m.font_ui_small_pt), tokens.text_muted, cat_avail, false);
                let cat_y = centered_singleline_text_y(ui.painter(), rect, &cat_galley);
                painter.galley(Pos2::new(cat_left, cat_y), cat_galley, tokens.text_muted);
                (cat_left - m.space_md).min(right_limit)
            } else {
                right_limit
            }
        } else {
            right_limit
        };

        // Rail 1 (Leading): localized command label in `type.body`, Semibold when selected (`V5.4`).
        let label_max_w = (label_right_limit - label_left).max(m.min_hit_target_pt * 2.0);
        let label_font = if selected { section_heading_font_id(ui.ctx(), tokens) } else { FontId::proportional(m.font_ui_body_pt) };
        let label_color = if selected { tokens.text_strong } else { tokens.text_primary };
        let (label_galley, elided) = elided_galley(ui.painter(), &row.localized_label, label_font, label_color, label_max_w, false);
        label_ellipsized = elided;
        let label_y = centered_singleline_text_y(ui.painter(), rect, &label_galley);
        painter.galley(Pos2::new(label_left, label_y), label_galley, label_color);
    }

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp = if label_ellipsized {
        show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(&row.localized_label), TooltipMode::ModalAlwaysOpen)
    } else {
        resp
    };

    let a11y_label = format_row_accessible_label(
        ShortcutRowEntry { binding, category_label: row.category_label, localized_label: &row.localized_label },
        &row.display_combo,
        locale,
    );
    let ak_label = a11y_label.clone();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, ak_label.clone()));

    let row_widget_id = format!("prefs.shortcuts.row.{}", binding.command_id);
    let mut entry =
        FrameInspectEntryInput::new(&row_widget_id, "option", &a11y_label).command_id(Some(binding.command_id.as_str())).value(Some(json!({
            "combo": binding.active_combo,
            "is_ui": binding.is_ui,
            "selected": selected,
            "customized": binding.is_customized(),
            "category": row.category_label,
        })));
    if label_ellipsized {
        entry.ellipsized = true;
        entry.full_label = Some(&a11y_label);
    }
    FormCtx::modal(ui, tokens, meta).record_if_visible(&resp, entry);

    let enter_pressed = resp.has_focus() && ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter);
    if resp.double_clicked() || enter_pressed {
        state.preferences.selected_shortcut_command = Some(binding.command_id.clone());
        state.preferences.shortcut_combo_draft = format_combo_for_editor(&binding.active_combo, locale);
        state.preferences.shortcut_conflict_error = None;
        state.preferences.shortcut_capture_armed = true;
    } else if resp.clicked() {
        let clicked_pill_on_selected = selected && resp.interact_pointer_pos().is_some_and(|p| pill_rect.is_positive() && pill_rect.contains(p));
        state.preferences.selected_shortcut_command = Some(binding.command_id.clone());
        state.preferences.shortcut_combo_draft = format_combo_for_editor(&binding.active_combo, locale);
        state.preferences.shortcut_conflict_error = None;
        state.preferences.shortcut_capture_armed = clicked_pill_on_selected;
    }
}

fn format_row_accessible_label(row: ShortcutRowEntry<'_>, display_combo: &str, locale: &str) -> String {
    let combo_text = if display_combo.is_empty() { tr(locale, "prefs.shortcuts.not_set") } else { display_combo };
    if row.binding.is_customized() {
        format!("{}, {} — {} ({})", row.localized_label, row.category_label, combo_text, tr(locale, "prefs.shortcuts.modified"))
    } else {
        format!("{}, {} — {}", row.localized_label, row.category_label, combo_text)
    }
}

fn editor_controls_need_two_rows(ui: &Ui, tokens: &Tokens, locale: &str, card_inner_w: f32, input_w: f32, btn_gap: f32) -> bool {
    let cap_w = measure_button_w(ui, tokens, tr(locale, "prefs.shortcuts.capture_keys")).max(measure_button_w(
        ui,
        tokens,
        tr(locale, "prefs.shortcuts.listening"),
    ));
    let apply_w = measure_button_w(ui, tokens, tr(locale, "prefs.shortcuts.apply"));
    let clear_w = measure_button_w(ui, tokens, tr(locale, "prefs.shortcuts.clear"));
    let reset_w = measure_button_w(ui, tokens, tr(locale, "btn.reset"));
    let needed = input_w + cap_w + apply_w + clear_w + reset_w + btn_gap * 4.0;
    needed > card_inner_w
}

fn render_shortcut_editor_card(
    ui: &mut Ui,
    layout: EditorCardLayout<'_>,
    state: &mut AppModalsEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let EditorCardLayout {
        tokens,
        active_shortcuts,
        locale,
        compact_height,
        editor_inner_h,
        editor_head_gap,
        editor_input_w,
        editor_btn_gap,
        wrap_controls,
    } = layout;
    let m = tokens.metrics;
    let ctrl_h = m.min_toolbar_target_pt;
    show_shortcut_card(ui, tokens, compact_height, |ui| {
        let inner_w = ui.available_width().max(m.navigator_min_w);
        ui.allocate_ui_with_layout(Vec2::new(inner_w, editor_inner_h), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_height(editor_inner_h);
            ui.set_max_height(editor_inner_h);
            ui.spacing_mut().item_spacing.y = 0.0;

            let Some(sel_id) = state.preferences.selected_shortcut_command.clone() else {
                // Vertically centre the empty-state prompt inside the reserved slot so it feels balanced.
                let (slot_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, editor_inner_h), Sense::hover());
                let hint = tr(locale, "prefs.shortcuts.select_hint");
                let font = FontId::proportional(m.font_ui_body_pt);
                let (galley, _) = elided_galley(ui.painter(), hint, font, tokens.text_muted, (inner_w - m.space_md).max(m.min_hit_target_pt), false);
                let pos = Pos2::new(slot_rect.center().x - galley.size().x * 0.5, centered_singleline_text_y(ui.painter(), slot_rect, &galley));
                ui.painter().galley(pos, galley, tokens.text_muted);
                return;
            };

            let binding_opt = active_shortcuts.get(&sel_id);
            let selected_name = localized_command_name(locale, active_shortcuts, &sel_id);
            let is_customized = binding_opt.is_some_and(ShortcutBinding::is_customized);
            let is_bound = binding_opt.is_some_and(|b| !b.active_combo.is_empty());

            // Row 1: localized editing heading + optional muted default hint (`I6.8`).
            ui.allocate_ui_with_layout(Vec2::new(inner_w, m.line_height_ui_body_pt), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let heading = tr(locale, "prefs.shortcuts.editing").replace("{command}", &selected_name);
                let heading_resp = ui.label(egui::RichText::new(&heading).font(section_heading_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
                FormCtx::modal(ui, tokens, meta).record_text(&heading_resp, "prefs.shortcuts.editing_heading", &heading);
                if is_customized && let Some(binding) = binding_opt {
                    let def_disp = if binding.default_combo.is_empty() {
                        tr(locale, "prefs.shortcuts.not_set").to_owned()
                    } else {
                        format_shortcut_for_platform_locale(&binding.default_combo, locale)
                    };
                    let def_txt = tr(locale, "prefs.shortcuts.default_label").replace("{combo}", &def_disp);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(def_txt).size(m.font_ui_small_pt).color(tokens.text_muted));
                    });
                }
            });

            ui.add_space(editor_head_gap);

            // Row 2: shortcut input + Capture Keys (Toggle) + Apply / Clear / Reset (Ghost, `V3.6`, `V1.3`, `I4.1`).
            let input_w = editor_input_w.min(inner_w);
            let cap_lbl = if state.preferences.shortcut_capture_armed {
                tr(locale, "prefs.shortcuts.listening")
            } else {
                tr(locale, "prefs.shortcuts.capture_keys")
            };
            let cap_w = measure_button_w(ui, tokens, cap_lbl);
            let apply_w = measure_button_w(ui, tokens, tr(locale, "prefs.shortcuts.apply"));
            let clear_w = measure_button_w(ui, tokens, tr(locale, "prefs.shortcuts.clear"));
            let reset_w = measure_button_w(ui, tokens, tr(locale, "btn.reset"));

            let render_input_and_capture =
                |ui: &mut Ui, meta: &mut FrameInspectMeta, state: &mut AppModalsEguiState, intents: &mut PendingUiIntents| {
                    let combo_hint = tr(locale, "prefs.shortcuts.key_combo");
                    let combo_resp = input_border_scope(ui, tokens, |ui| {
                        ui.add(
                            singleline_text_edit(&mut state.preferences.shortcut_combo_draft)
                                .hint_text(combo_hint)
                                .desired_width(input_w)
                                .min_size(Vec2::new(input_w, ctrl_h)),
                        )
                    });
                    FormCtx::modal(ui, tokens, meta).record_input(
                        &combo_resp,
                        "prefs.shortcuts.combo_input",
                        combo_hint,
                        &state.preferences.shortcut_combo_draft,
                        true,
                    );
                    if combo_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        validate_and_queue_shortcut(active_shortcuts, state, &sel_id, binding_opt, locale, intents);
                    }

                    let (_, cap_clicked) = toggle_button(
                        ui,
                        tokens,
                        Some(meta),
                        ButtonSpec {
                            widget_id: "prefs.shortcuts.capture",
                            tooltip: Some(tr(locale, "tooltip.app.prefs.shortcut_capture")),
                            width: ButtonWidth::Fixed(cap_w),
                            height: ctrl_h,
                            selected: state.preferences.shortcut_capture_armed,
                            z_layer: ZLayer::ModalDialog,
                            tooltip_mode: TooltipMode::ModalAlwaysOpen,
                            ..ButtonSpec::new(cap_lbl)
                        },
                    );
                    if cap_clicked {
                        state.preferences.shortcut_capture_armed = !state.preferences.shortcut_capture_armed;
                        if state.preferences.shortcut_capture_armed {
                            state.preferences.shortcut_conflict_error = None;
                        }
                    }
                };

            let render_action_buttons = |ui: &mut Ui, meta: &mut FrameInspectMeta, state: &mut AppModalsEguiState, intents: &mut PendingUiIntents| {
                let (_, apply_clicked) = ghost_button(
                    ui,
                    tokens,
                    Some(meta),
                    ButtonSpec {
                        widget_id: "prefs.shortcuts.apply",
                        width: ButtonWidth::Fixed(apply_w),
                        height: ctrl_h,
                        strong_text: true,
                        border_override: high_contrast_ghost_border(tokens, true),
                        z_layer: ZLayer::ModalDialog,
                        tooltip_mode: TooltipMode::ModalAlwaysOpen,
                        ..ButtonSpec::new(tr(locale, "prefs.shortcuts.apply"))
                    },
                );
                if apply_clicked {
                    state.preferences.shortcut_capture_armed = false;
                    validate_and_queue_shortcut(active_shortcuts, state, &sel_id, binding_opt, locale, intents);
                }

                let can_clear = is_bound || !state.preferences.shortcut_combo_draft.trim().is_empty();
                let clear_disabled_reason = (!can_clear).then(|| tr(locale, "prefs.shortcuts.clear_disabled"));
                let (_, clear_clicked) = ghost_button(
                    ui,
                    tokens,
                    Some(meta),
                    ButtonSpec {
                        widget_id: "prefs.shortcuts.clear",
                        tooltip: Some(tr(locale, "tooltip.app.prefs.shortcut_clear")),
                        width: ButtonWidth::Fixed(clear_w),
                        height: ctrl_h,
                        enabled: can_clear,
                        disabled_reason: clear_disabled_reason,
                        border_override: high_contrast_ghost_border(tokens, can_clear),
                        z_layer: ZLayer::ModalDialog,
                        tooltip_mode: TooltipMode::ModalAlwaysOpen,
                        ..ButtonSpec::new(tr(locale, "prefs.shortcuts.clear"))
                    },
                );
                if clear_clicked {
                    state.preferences.shortcut_capture_armed = false;
                    state.preferences.shortcut_conflict_error = None;
                    state.preferences.shortcut_combo_draft.clear();
                    intents.push(UiIntent::SetShortcutBinding { command_id: sel_id.clone(), combo: String::new() });
                }

                let reset_disabled_reason = (!is_customized).then(|| tr(locale, "prefs.shortcuts.reset_one_disabled"));
                let (_, reset_clicked) = ghost_button(
                    ui,
                    tokens,
                    Some(meta),
                    ButtonSpec {
                        widget_id: "prefs.shortcuts.reset_one",
                        tooltip: Some(tr(locale, "tooltip.app.prefs.shortcut_reset_one")),
                        width: ButtonWidth::Fixed(reset_w),
                        height: ctrl_h,
                        enabled: is_customized,
                        disabled_reason: reset_disabled_reason,
                        border_override: high_contrast_ghost_border(tokens, is_customized),
                        z_layer: ZLayer::ModalDialog,
                        tooltip_mode: TooltipMode::ModalAlwaysOpen,
                        ..ButtonSpec::new(tr(locale, "btn.reset"))
                    },
                );
                if reset_clicked {
                    state.preferences.shortcut_capture_armed = false;
                    if let Some(binding) = binding_opt {
                        if let Some(other_cmd) = find_platform_conflict(active_shortcuts, &binding.default_combo, Some(binding), &sel_id) {
                            state.preferences.shortcut_conflict_error =
                                Some(format_localized_conflict(active_shortcuts, &binding.default_combo, other_cmd, locale));
                        } else {
                            state.preferences.shortcut_conflict_error = None;
                            state.preferences.shortcut_combo_draft = format_combo_for_editor(&binding.default_combo, locale);
                            intents.push(UiIntent::ResetShortcutBinding { command_id: Some(sel_id.clone()) });
                        }
                    } else {
                        state.preferences.shortcut_conflict_error = None;
                        intents.push(UiIntent::ResetShortcutBinding { command_id: Some(sel_id.clone()) });
                    }
                }
            };

            if wrap_controls {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = m.space_xs;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = editor_btn_gap;
                        render_input_and_capture(ui, meta, state, intents);
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = editor_btn_gap;
                        render_action_buttons(ui, meta, state, intents);
                    });
                });
            } else {
                ui.allocate_ui_with_layout(Vec2::new(inner_w, ctrl_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = editor_btn_gap;
                    render_input_and_capture(ui, meta, state, intents);
                    render_action_buttons(ui, meta, state, intents);
                });
            }

            ui.add_space(m.space_xs);

            // Row 3: Reserved fixed-height feedback slot (conflict error with icon cue `V2.5`, or capture hint).
            if let Some(err) = state.preferences.shortcut_conflict_error.clone() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = m.space_xs;
                    let icon_side = m.line_height_ui_small_pt;
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(icon_side), Sense::hover());
                    curvebook_ui_kit::icons::paint_icon_at(
                        ui.painter(),
                        icon_rect.center(),
                        curvebook_ui_kit::icons::ICON_BADGE_PT,
                        curvebook_ui_kit::icons::IconId::WarningTriangle,
                        curvebook_ui_kit::icons::IconWeight::Regular,
                        tokens.error,
                    );
                    let err_resp = ui.add(
                        egui::Label::new(
                            egui::RichText::new(&err).size(m.font_ui_small_pt).line_height(Some(m.line_height_ui_small_pt)).color(tokens.error),
                        )
                        .wrap(),
                    );
                    FormCtx::modal(ui, tokens, meta).record_text(&err_resp, "prefs.shortcuts.conflict", &err);
                });
            } else if state.preferences.shortcut_capture_armed {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(tr(locale, "prefs.shortcuts.capture_hint"))
                            .size(m.font_ui_small_pt)
                            .line_height(Some(m.line_height_ui_small_pt))
                            .color(tokens.text_muted),
                    )
                    .wrap(),
                );
            }
        });
    });
}

pub(super) fn apply_captured_shortcut(app: &UiApp, state: &mut AppModalsEguiState, combo: String, locale: &str, intents: &mut PendingUiIntents) {
    state.preferences.shortcut_combo_draft = combo;
    state.preferences.shortcut_capture_armed = false;
    state.preferences.shortcut_conflict_error = None;
    if let Some(sel_id) = state.preferences.selected_shortcut_command.clone() {
        let active_shortcuts = state.preferences.effective_shortcuts(&app.shortcuts).clone();
        let binding_opt = active_shortcuts.get(&sel_id);
        validate_and_queue_shortcut(&active_shortcuts, state, &sel_id, binding_opt, locale, intents);
    }
}

pub(super) fn validate_and_queue_shortcut(
    active_shortcuts: &ShortcutRegistry,
    state: &mut AppModalsEguiState,
    cmd_id: &str,
    binding_opt: Option<&ShortcutBinding>,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    match normalize_shortcut_combo(&state.preferences.shortcut_combo_draft) {
        Err(syntax_err) => {
            state.preferences.shortcut_conflict_error = Some(syntax_err);
        }
        Ok(normalized) => {
            if let Some(other_cmd) = find_platform_conflict(active_shortcuts, &normalized, binding_opt, cmd_id) {
                state.preferences.shortcut_conflict_error = Some(format_localized_conflict(active_shortcuts, &normalized, other_cmd, locale));
            } else {
                state.preferences.shortcut_conflict_error = None;
                state.preferences.shortcut_combo_draft = format_combo_for_editor(&normalized, locale);
                intents.push(UiIntent::SetShortcutBinding { command_id: cmd_id.into(), combo: normalized });
            }
        }
    }
}

pub(super) fn capture_keyboard_combo(ctx: &Context) -> Option<String> {
    let captured = ctx.input(|input| {
        for ev in &input.events {
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                if *key == Key::Escape && modifiers.is_none() {
                    return None;
                }
                if let Some(key_name) = crate::egui_shell::inspect_bridge::map_egui_key_to_shortcut_name(*key) {
                    let mut parts = Vec::new();
                    if modifiers.mac_cmd || (modifiers.command && !modifiers.ctrl) {
                        parts.push("Cmd");
                    }
                    if modifiers.ctrl {
                        parts.push("Ctrl");
                    }
                    if modifiers.alt {
                        parts.push("Alt");
                    }
                    if modifiers.shift {
                        parts.push("Shift");
                    }
                    parts.push(key_name);
                    return Some((*modifiers, *key, parts.join("+")));
                }
            }
        }
        None
    });
    if let Some((modifiers, key, combo)) = captured {
        let _ = ui_kit::consume_key_if_ctx(ctx, true, modifiers, key);
        Some(combo)
    } else {
        None
    }
}
