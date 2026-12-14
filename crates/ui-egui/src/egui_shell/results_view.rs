//! Native `egui` multi-tab reactive `ResultSheet` viewer (`docs/planning/gui-layout-spec.md` §8.10, `R15.3`).

mod formatting;
mod header_links;
mod keyboard_nav;
mod state;
mod table_layout;
mod table_paint;
#[cfg(test)]
mod tests;

use curvebook_doc::{AnalysisKind, ResultSheet, ResultStatus, ResultTabKind, SheetId};
use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, FontId, Id, Key, Modifiers, Rect, RichText, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::AssumptionDiagnosticBanner;
use crate::egui_shell::sheet_find_bar::ResultFindMatchKind;
use crate::egui_shell::ui_kit::{
    StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, TooltipSpec, egui_button, ghost_button, show_tooltip, status_badge, underline_tab_button,
};
use crate::egui_shell::{ExcludedCellCountCache, FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::i18n::tr_or_fallback;
use crate::inspect::ZLayer;
use crate::tr;

pub use formatting::{format_result_cell_accessible_label, format_result_cell_display_text, format_result_cell_display_text_into};
pub(crate) use header_links::disambiguated_sheet_choice_labels;
pub(super) use header_links::{render_horizontal_line_comparison_popup, trigger_horizontal_line_comparison};
pub use header_links::{resolve_linked_graphs, resolve_linked_source_sheets, resolve_result_excluded_counts};
pub use state::{
    CachedResultTableLayout, HorizontalLineReadout, ObservedNumericColWidths, ResultTabCategory, ResultVisibleRows, ResultsFindHighlight,
    ResultsViewEguiState, ResultsViewFrameReport, VisibleResultRow,
};

use formatting::tab_contains_ambiguity;
#[cfg(test)]
use formatting::{
    format_result_cell_semantic, format_result_cell_semantic_localized, is_fdr_or_bky_result_cell, pvalue_s_value_note, result_cell_is_ambiguous,
};
use header_links::{render_result_links_and_tab_bar, render_result_tabs_overflow_popup};
use keyboard_nav::handle_focused_cell_reveal_keys;
use state::ResultTabTarget;
pub(in crate::egui_shell) use state::ResultsViewOptions;
#[cfg(test)]
use table_layout::collect_bounded_sample_rows;
use table_paint::{render_focused_cell_full_value_readout, render_result_tab_table};

pub(super) fn ghost_action_button(
    ui: &mut egui::Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    widget_id: &str,
    label: &str,
    command_id: Option<&str>,
    selected: bool,
    enabled: bool,
) -> (egui::Response, bool) {
    let tokens = rcx.tokens;
    let m = tokens.metrics;
    let (resp, clicked) = ghost_button(
        ui,
        tokens,
        Some(rcx.meta),
        super::ui_kit::ButtonSpec {
            widget_id,
            command_id,
            selected,
            enabled,
            accent_text_when_selected: true,
            a11y_selectable: selected,
            value: selected.then(|| json!({ "selected": true })),
            width: super::ui_kit::ButtonWidth::FitText {
                min_w: m.min_hit_target_pt,
                max_w: ui.available_width().max(m.min_hit_target_pt),
                pad_x: m.space_lg,
            },
            height: m.min_hit_target_pt,
            z_layer: rcx.z_layer,
            action_rank: Some(crate::menus::ActionRank::Secondary),
            ..super::ui_kit::ButtonSpec::new(label)
        },
    );
    let resp = resp.unwrap_or_else(|| ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover()));
    (resp, clicked)
}

fn select_result_tab_for_sheet(
    state: &mut ResultsViewEguiState,
    sheet_id: &SheetId,
    new_idx: usize,
    is_primary_sheet: bool,
    intents: &mut PendingUiIntents,
) {
    state.per_sheet_active_tab.insert(sheet_id.clone(), new_idx);
    state.selection_anchor = None;
    state.selected_cell = None;
    state.discontiguous_cells = None;
    if is_primary_sheet {
        state.last_synced_primary_tab = Some((sheet_id.clone(), new_idx));
    }
    intents.push(UiIntent::SelectResultTab { index: new_idx, sheet_id: Some(sheet_id.clone()) });
}

/// Shorten verbose repeated tab prefixes so adjacent tabs remain visually distinct without truncation (`#34`).
fn concise_result_tab_label(title: &str) -> std::borrow::Cow<'_, str> {
    if let Some(rest) = title.strip_prefix("Multiple comparisons: ") {
        return std::borrow::Cow::Owned(format!("Comparisons: {rest}"));
    }
    std::borrow::Cow::Borrowed(title)
}

/// Paint a subtle horizontal edge-fade cue at the left or right edge of a scrollable tab strip (`#34`).
fn paint_tab_strip_edge_fade(painter: &egui::Painter, rect: Rect, bg: Color32, fade_left: bool) {
    const STEPS: usize = 4;
    let fade_w = 16.0_f32.min(rect.width() * 0.25);
    if fade_w < 4.0 {
        return;
    }
    let step_w = fade_w / (STEPS as f32);
    let alphas: [u8; STEPS] = [215, 145, 80, 28];
    let [r, g, b, _] = bg.to_array();
    for (i, &alpha) in alphas.iter().enumerate() {
        let idx = i as f32;
        let x0 = if fade_left { rect.left() + idx * step_w } else { rect.right() - (idx + 1.0) * step_w };
        let strip = Rect::from_min_size(pos2(x0, rect.top()), vec2(step_w + 0.5, rect.height()));
        painter.rect_filled(strip, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(r, g, b, alpha));
    }
}

/// Paint the horizontally scrollable Results tab strip with subtle edge fades and overflow jumper (`#34`).
fn render_results_tab_strip(
    ui: &mut egui::Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    rs: &ResultSheet,
    state: &mut ResultsViewEguiState,
    active_idx: &mut usize,
    flags: (bool, bool),
    geom: (Rect, Rect, &FontId, f32),
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let (enabled, is_primary_sheet) = flags;
    let (hdr_rect, tabs_area_rect, body_font, gap) = geom;
    let tab_count = rs.tabs.len();
    let avail_strip_w = tabs_area_rect.width().max(0.0);
    let bold_tab_font = if super::fonts::has_bold_font(ui.ctx()) {
        FontId::new(tokens.metrics.font_ui_body_pt, egui::FontFamily::Name(super::fonts::BOLD_FONT_FAMILY.into()))
    } else {
        body_font.clone()
    };
    let tab_pad_x = tokens.metrics.space_sm.max(8.0);
    let min_tab_w = tokens.metrics.min_hit_target_pt.max(48.0);

    let mut tab_labels: Vec<String> = Vec::with_capacity(tab_count);
    let mut natural_widths = Vec::with_capacity(tab_count);
    for (idx, tab) in rs.tabs.iter().enumerate() {
        let lbl = concise_result_tab_label(&tab.title);
        let f = if idx == *active_idx { bold_tab_font.clone() } else { body_font.clone() };
        let g = ui.fonts_mut(|fonts| fonts.layout_no_wrap(lbl.to_string(), f, tokens.text_primary));
        let w = (g.size().x + tab_pad_x * 2.0 + 2.0).max(min_tab_w);
        tab_labels.push(lbl.into_owned());
        natural_widths.push(w);
    }

    let gap_sum = gap * (tab_count.saturating_sub(1) as f32);
    let overflow_btn_w = 54.0_f32;
    let needs_overflow = tab_count > 1 && natural_widths.iter().sum::<f32>() + gap_sum > avail_strip_w + 0.5;
    let show_overflow = needs_overflow && avail_strip_w >= overflow_btn_w + gap + min_tab_w;
    let scroll_strip_rect = if show_overflow {
        Rect::from_min_max(tabs_area_rect.min, pos2(tabs_area_rect.right() - overflow_btn_w - gap, tabs_area_rect.bottom()))
    } else {
        tabs_area_rect
    };
    let overflow_rect =
        if show_overflow { Some(Rect::from_min_max(pos2(scroll_strip_rect.right() + gap, tabs_area_rect.top()), tabs_area_rect.max)) } else { None };
    let view_w = scroll_strip_rect.width().max(1.0);
    for width in &mut natural_widths {
        *width = width.min(view_w.max(tokens.metrics.min_hit_target_pt));
    }
    let all_sum = natural_widths.iter().sum::<f32>() + gap_sum;

    let tab_h = hdr_rect.height();
    let mut overflow_tabs: Vec<(usize, String, String)> = Vec::new();
    let mut scroll_offset_x = 0.0_f32;
    let mut scroll_content_w = all_sum;
    let mut scroll_viewport_w = scroll_strip_rect.width();

    let desired_scroll_x = if state.last_scrolled_tab.as_ref().is_none_or(|(sid, tidx)| sid != &rs.id || *tidx != *active_idx) {
        state.last_scrolled_tab = Some((rs.id.clone(), *active_idx));
        let active_x: f32 = natural_widths.iter().take(*active_idx).sum::<f32>() + gap * (*active_idx as f32);
        let active_w = natural_widths.get(*active_idx).copied().unwrap_or(0.0);
        let active_right = active_x + active_w;
        let cur_x = state.tab_strip_scroll_x;
        let max_scroll = (all_sum - view_w).max(0.0);
        if active_x < cur_x || active_w >= view_w {
            Some(active_x.max(0.0).min(max_scroll))
        } else if active_right > cur_x + view_w {
            Some((active_right - view_w).max(0.0).min(max_scroll))
        } else {
            None
        }
    } else {
        None
    };

    ui.scope_builder(egui::UiBuilder::new().max_rect(scroll_strip_rect).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.set_clip_rect(scroll_strip_rect.intersect(hdr_rect));
        let mut scroll_area = egui::ScrollArea::horizontal()
            .id_salt(("egui_shell.results.tab_strip", rs.id.as_str()))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, true]);
        if let Some(target_x) = desired_scroll_x {
            scroll_area = scroll_area.horizontal_scroll_offset(target_x);
        }
        let scroll_out = scroll_area.show_viewport(ui, |ui, viewport| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let mut x_cursor = 0.0_f32;
                let mut painted_any = false;
                for (idx, tab) in rs.tabs.iter().enumerate() {
                    let selected = idx == *active_idx;
                    let w = natural_widths[idx];
                    let tab_right = x_cursor + w;
                    let fully_in_viewport = x_cursor >= viewport.min.x - 1.0 && tab_right <= viewport.max.x + 1.0;
                    if fully_in_viewport || (!painted_any && x_cursor >= viewport.min.x - 1.0 && x_cursor < viewport.max.x - 1.0) {
                        let render_w = if fully_in_viewport { w } else { (viewport.max.x - x_cursor).max(min_tab_w).min(w) };
                        let wid = format!("result.tab.{}", tab.id);
                        let (_, clicked) = underline_tab_button(
                            ui,
                            tokens,
                            rcx.meta,
                            super::ui_kit::TabButtonSpec {
                                widget_id: &wid,
                                label: &tab_labels[idx],
                                full_label: &tab.title,
                                width_pt: render_w,
                                height_pt: tab_h,
                                selected,
                                enabled,
                                value: Some(json!({ "selected": selected, "index": idx, "tab_id": tab.id })),
                            },
                        );
                        if render_w < w {
                            ui.allocate_space(vec2((w - render_w).max(0.0), tab_h));
                        }
                        if clicked && !selected {
                            *active_idx = idx;
                            select_result_tab_for_sheet(state, &rs.id, idx, is_primary_sheet, rcx.intents);
                        }
                        painted_any = true;
                    } else {
                        ui.allocate_space(vec2(w, tab_h));
                        overflow_tabs.push((idx, tab.id.clone(), tab.title.clone()));
                    }
                    x_cursor = tab_right + gap;
                }
            });
        });
        scroll_offset_x = scroll_out.state.clamped_offset().x;
        scroll_content_w = scroll_out.content_size.x;
        scroll_viewport_w = scroll_out.inner_rect.width();
    });
    state.tab_strip_scroll_x = scroll_offset_x;

    if needs_overflow {
        let fade_painter = ui.painter().with_clip_rect(scroll_strip_rect.intersect(hdr_rect));
        if scroll_offset_x > 1.0 {
            paint_tab_strip_edge_fade(&fade_painter, scroll_strip_rect, tokens.surface_backdrop, true);
        }
        if scroll_offset_x + scroll_viewport_w < scroll_content_w - 1.0 {
            paint_tab_strip_edge_fade(&fade_painter, scroll_strip_rect, tokens.surface_backdrop, false);
        }
        if overflow_tabs.is_empty() {
            for (idx, tab) in rs.tabs.iter().enumerate() {
                if idx != *active_idx {
                    overflow_tabs.push((idx, tab.id.clone(), tab.title.clone()));
                }
            }
        }
    }

    if let Some(ov_rect) = overflow_rect
        && !overflow_tabs.is_empty()
    {
        ui.scope_builder(egui::UiBuilder::new().max_rect(ov_rect).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.set_clip_rect(ov_rect.intersect(hdr_rect));
            let badge_lbl = format!("⋯ +{}", overflow_tabs.len());
            let ov_tip = format!("{} (+{})", tr(&app.locale, "toolbar.overflow"), overflow_tabs.len());
            let (mut ov_resp, ov_clicked) = ghost_action_button(ui, rcx, "result.tabs.overflow", &badge_lbl, None, state.tab_overflow_open, enabled);
            ov_resp = show_tooltip(
                &ov_resp,
                tokens,
                TooltipSpec {
                    title: tr(&app.locale, "toolbar.overflow"),
                    shortcut: None,
                    summary: Some(&ov_tip),
                    disabled_reason: (!enabled).then_some("modal dialog is active"),
                },
            );
            let anchor_rect = ov_resp.rect;
            if ov_clicked {
                state.tab_overflow_open = !state.tab_overflow_open;
                if state.tab_overflow_open {
                    state.source_picker_open_sheet = None;
                    state.graph_picker_open_sheet = None;
                }
            }
            if !enabled {
                state.tab_overflow_open = false;
            } else if state.tab_overflow_open
                && let Some(picked_idx) =
                    render_result_tabs_overflow_popup(ui.ctx(), rcx, ui.scope_id(), rs.id.as_str(), state, &overflow_tabs, (*active_idx, anchor_rect))
            {
                *active_idx = picked_idx;
                select_result_tab_for_sheet(state, &rs.id, picked_idx, is_primary_sheet, rcx.intents);
            }
        });
    } else {
        state.tab_overflow_open = false;
    }
}

/// Render the active [`curvebook_doc::ResultSheet`] with borderless underline tabs, quiet header actions,
/// consolidated diagnostic banner, and CI-first auto-sized table body.
pub fn render_results_view(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut ResultsViewEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ResultsViewFrameReport {
    let active_id = app.document().active_sheet_id.clone();
    render_results_view_for_sheet(ui, app, active_id.as_ref(), state, tokens, enabled, meta, intents)
}

/// Render a specific [`curvebook_doc::ResultSheet`] inside `ui`.
#[allow(clippy::too_many_arguments)]
pub fn render_results_view_for_sheet(
    ui: &mut egui::Ui,
    app: &UiApp,
    sheet_id: Option<&SheetId>,
    state: &mut ResultsViewEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ResultsViewFrameReport {
    let mut rcx = super::ShellRenderCtx::new(app, tokens, meta, intents, ZLayer::Workspace);
    render_results_view_for_sheet_with_options(
        ui,
        &mut rcx,
        sheet_id,
        state,
        None,
        ResultsViewOptions { enabled, pane_focused: true, suppress_nl_banner: false },
    )
}

/// Render a specific [`curvebook_doc::ResultSheet`] with explicit `pane_focused` and CenterStage banner coordination.
pub(super) fn render_results_view_for_sheet_with_options(
    ui: &mut egui::Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    sheet_id: Option<&SheetId>,
    state: &mut ResultsViewEguiState,
    excluded_cache: Option<&mut ExcludedCellCountCache>,
    opts: ResultsViewOptions,
) -> ResultsViewFrameReport {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let ResultsViewOptions { enabled, pane_focused, suppress_nl_banner } = opts;
    let mut report = ResultsViewFrameReport::default();
    let doc = app.document();
    let Some(target_id) = sheet_id else {
        return report;
    };
    let Some(rs) = doc.result_sheet(target_id) else {
        return report;
    };

    super::ui_kit::apply_platform_scroll_style(ui, tokens);

    let tab_count = rs.tabs.len();
    let is_primary_sheet = doc.active_sheet_id.as_ref() == Some(&rs.id);
    let shared_tab = if tab_count == 0 { 0 } else { app.canvas_dialogs.result_view.active_tab_index.min(tab_count - 1) };
    let mut active_idx = if tab_count == 0 {
        0
    } else if is_primary_sheet {
        let shared_changed = state.last_synced_primary_tab.as_ref().is_none_or(|(sid, idx)| sid != &rs.id || *idx != shared_tab);
        if shared_changed {
            state.per_sheet_active_tab.insert(rs.id.clone(), shared_tab);
            state.last_synced_primary_tab = Some((rs.id.clone(), shared_tab));
            shared_tab
        } else {
            state.per_sheet_active_tab.get(&rs.id).copied().unwrap_or(shared_tab).min(tab_count - 1)
        }
    } else {
        state.per_sheet_active_tab.get(&rs.id).copied().unwrap_or(0).min(tab_count - 1)
    };

    // Ctrl+PageUp / Ctrl+PageDown keyboard switching across sub-tabs (only when pane is focused).
    if pane_focused && enabled && tab_count > 1 && !ui.ctx().egui_wants_keyboard_input() {
        let prev_pressed = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::CTRL, Key::PageUp)
            || crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::COMMAND, Key::PageUp);
        let next_pressed = crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::CTRL, Key::PageDown)
            || crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::COMMAND, Key::PageDown);
        if prev_pressed {
            active_idx = if active_idx == 0 { tab_count - 1 } else { active_idx - 1 };
            select_result_tab_for_sheet(state, &rs.id, active_idx, is_primary_sheet, rcx.intents);
        } else if next_pressed {
            active_idx = (active_idx + 1) % tab_count;
            select_result_tab_for_sheet(state, &rs.id, active_idx, is_primary_sheet, rcx.intents);
        }
    }
    report.active_tab_index = active_idx;

    let avail = ui.available_rect_before_wrap();
    if avail.width() < 40.0 || avail.height() < 40.0 {
        return report;
    }

    let hdr_h = 32.0_f32.min(avail.height());
    let hdr_rect = Rect::from_min_size(avail.min, vec2(avail.width(), hdr_h));
    report.header_rect_pt = Some(hdr_rect);

    ui.painter().rect_filled(hdr_rect, CornerRadius::ZERO, tokens.surface_backdrop);
    super::ui_kit::paint_hline_snapped(
        ui.painter(),
        hdr_rect.left(),
        hdr_rect.right(),
        hdr_rect.bottom(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );

    let pad_h = tokens.metrics.space_sm;
    let hdr_inner = Rect::from_min_max(pos2(hdr_rect.left() + pad_h, hdr_rect.top()), pos2(hdr_rect.right() - pad_h, hdr_rect.bottom()));

    // Same short label as the toolbar and inspector buttons for `ui.editParams.open`; this button stands in for the toolbar one (R27.2).
    let edit_lbl = tr(&app.locale, "results.parameters");
    let edit_shortcut = crate::menus::format_shortcut_for_platform(app.shortcuts.active_combo("ui.editParams.open").unwrap_or("Cmd+Alt+P"));
    let edit_summary = crate::menus::command_tooltip(app, "ui.editParams.open").map(|t| t.summary).unwrap_or("");

    let body_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
    let measure_action_w = |ctx: &egui::Context, text: &str| -> f32 {
        let g = ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), body_font.clone(), tokens.text_primary));
        (g.size().x + tokens.metrics.space_lg + 4.0).max(tokens.metrics.min_hit_target_pt)
    };
    let toolbar_targets_this_result = crate::interaction::resolve_result_sheet_for_shortcut(app, true).as_ref() == Some(&rs.id);
    // R27.2: Only render a pane-local Parameters button when the toolbar cannot target this editable result (e.g. secondary split pane).
    let show_pane_edit_params = !toolbar_targets_this_result && !rs.is_imported();
    let edit_w = if show_pane_edit_params { measure_action_w(ui.ctx(), edit_lbl) } else { 0.0 };
    let diag_graph_btn: Option<(&'static str, &str, curvebook_doc::DiagnosticPlotKind)> = if matches!(rs.status, ResultStatus::UpToDate) {
        match &rs.analysis.kind {
            AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::Pca { .. }) => Some((
                "result.create_pca_biplot",
                tr_or_fallback(&app.locale, "results.create_pca_biplot", "PCA Biplot"),
                curvebook_doc::DiagnosticPlotKind::PcaBiplot,
            )),
            AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::Clustering { .. }) => Some((
                "result.create_dendrogram",
                tr_or_fallback(&app.locale, "results.create_dendrogram", "Dendrogram"),
                curvebook_doc::DiagnosticPlotKind::Dendrogram,
            )),
            _ => None,
        }
    } else {
        None
    };
    let gap = tokens.metrics.space_xs;
    let diag_w = diag_graph_btn.map_or(0.0, |(_, lbl, _)| measure_action_w(ui.ctx(), lbl));
    let has_right_actions = show_pane_edit_params || diag_graph_btn.is_some();
    let divider_pad = 10.0_f32;
    let right_group_w = if has_right_actions {
        let both_gap = if show_pane_edit_params && diag_graph_btn.is_some() { gap } else { 0.0 };
        (edit_w + diag_w + both_gap).min((hdr_inner.width() * 0.62).max(120.0))
    } else {
        0.0
    };
    let right_rect = Rect::from_min_max(pos2((hdr_inner.right() - right_group_w).max(hdr_inner.left()), hdr_inner.top()), hdr_inner.max);
    let divider_x = (right_rect.left() - divider_pad * 0.5).max(hdr_inner.left());
    let tabs_area_rect = if has_right_actions {
        Rect::from_min_max(hdr_inner.min, pos2((divider_x - divider_pad * 0.5).max(hdr_inner.left()), hdr_inner.bottom()))
    } else {
        hdr_inner
    };

    if has_right_actions && right_rect.left() > hdr_inner.left() + 8.0 {
        let div_top = hdr_rect.top() + 5.0;
        let div_bot = hdr_rect.bottom() - 5.0;
        if div_bot > div_top {
            ui.painter().line_segment([pos2(divider_x, div_top), pos2(divider_x, div_bot)], Stroke::new(1.0, tokens.divider));
        }
    }

    if has_right_actions {
        ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.set_clip_rect(right_rect.intersect(hdr_rect));
            ui.spacing_mut().item_spacing.x = gap;

            if show_pane_edit_params {
                let edit_enabled = enabled && !rs.is_imported();
                let (mut edit_resp, edit_clicked) =
                    ghost_action_button(ui, rcx, "result.edit_params", edit_lbl, Some("ui.editParams.open"), false, edit_enabled);
                let edit_disabled_reason = if !enabled {
                    Some("modal dialog is active")
                } else if rs.is_imported() {
                    Some("imported result snapshots are read-only")
                } else {
                    None
                };
                edit_resp = show_tooltip(
                    &edit_resp,
                    tokens,
                    TooltipSpec {
                        title: edit_lbl,
                        shortcut: (!edit_shortcut.is_empty()).then_some(edit_shortcut.as_str()),
                        summary: (!edit_summary.is_empty()).then_some(edit_summary),
                        disabled_reason: edit_disabled_reason,
                    },
                );
                let _ = edit_resp;
                if edit_clicked && edit_enabled {
                    rcx.intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str() }));
                }
            }
            if let Some((wid, lbl, diag_kind)) = diag_graph_btn {
                let (diag_resp, diag_clicked) = ghost_action_button(ui, rcx, wid, lbl, Some("graph.create"), false, enabled);
                let _ = show_tooltip(
                    &diag_resp,
                    tokens,
                    TooltipSpec { title: lbl, shortcut: None, summary: Some(lbl), disabled_reason: (!enabled).then_some("modal dialog is active") },
                );
                if diag_clicked && enabled {
                    rcx.intents.push(UiIntent::EngineCommand {
                        command_id: String::from("graph.create"),
                        params: json!({
                            "data_sheet_id": rs.id.as_str(),
                            "kind": curvebook_doc::GraphKind::Diagnostic(diag_kind),
                            "initialized": true,
                        }),
                    });
                }
            }
        });
    }

    render_results_tab_strip(ui, rcx, rs, state, &mut active_idx, (enabled, is_primary_sheet), (hdr_rect, tabs_area_rect, &body_font, gap));
    report.active_tab_index = active_idx;

    let body_rect = Rect::from_min_max(pos2(avail.left(), hdr_rect.bottom()), avail.max);
    report.body_rect_pt = body_rect.is_positive().then_some(body_rect);
    if !body_rect.is_positive() {
        return report;
    }

    let body_card_rect = if body_rect.width() > 160.0 && body_rect.height() > 100.0 { body_rect.shrink(tokens.metrics.space_xs) } else { body_rect };
    super::ui_kit::paint_card_surface(ui.painter(), body_card_rect, CornerRadius::same(tokens.metrics.radius_lg), tokens, tokens.elevation_card);

    ui.scope_builder(egui::UiBuilder::new().max_rect(body_card_rect.shrink(tokens.metrics.space_xs)), |ui| {
        ui.set_clip_rect(body_card_rect.shrink(tokens.metrics.space_xs));

        let plot_ready_tab = rs.tabs.get(active_idx).filter(|tab| ResultTabCategory::for_tab(tab) == ResultTabCategory::PlotReadyMatrix);
        let mut fallback_cache = ExcludedCellCountCache::default();
        let cache = excluded_cache.unwrap_or(&mut fallback_cache);
        render_result_links_and_tab_bar(ui, rcx, rs, plot_ready_tab, state, cache, enabled);

        if rs.is_imported() {
            render_imported_result_banner(ui, rs, tokens, enabled, rcx.meta, rcx.intents);
        }
        if matches!(rs.status, ResultStatus::Failed { .. }) && !rs.tabs.is_empty() {
            render_failed_result_banner(ui, rs, tokens, enabled, rcx.meta, rcx.intents);
        }

        let Some(tab) = rs.tabs.get(active_idx) else {
            render_empty_or_failed_result_body(ui, rs, tokens, enabled, rcx.meta, rcx.intents);
            return;
        };

        let category = ResultTabCategory::for_tab(tab);
        report.active_tab_category = Some(category);

        let is_survival_summary = matches!(rs.analysis.kind, AnalysisKind::Survival(_)) && matches!(tab.kind, ResultTabKind::MainSummary);
        let tab_target = ResultTabTarget { rs, tab, tab_idx: active_idx, enabled, is_survival_summary };
        let is_nonlinear = matches!(rs.analysis.kind, AnalysisKind::NonlinearRegression(_));
        if is_nonlinear {
            report.has_ambiguity_callout = false;
            if !suppress_nl_banner
                && !state.standalone_dismissed_banners.contains(&rs.id)
                && !app.egui_views.center_stage.dismissed_banner_sheets.contains(&rs.id)
                && let Some(banner) = AssumptionDiagnosticBanner::from_result_localized(rs, &app.locale)
            {
                render_standalone_nl_diagnostic_banner(ui, rcx, rs, &banner, state, enabled);
            }
        } else {
            let tab_has_ambig_cell = tab_contains_ambiguity(tab, rs.analysis.p_value_format, is_survival_summary);
            let curve_ambiguous = matches!(tab.kind, ResultTabKind::MainSummary | ResultTabKind::ParametersAndConfidenceIntervals)
                && rs.fitted_curves.iter().any(|c| c.ambiguous);
            let has_ambiguity = tab_has_ambig_cell || curve_ambiguous;
            report.has_ambiguity_callout = has_ambiguity;

            if has_ambiguity {
                render_ambiguity_callout(ui, rcx, rs, enabled);
            }
        }

        handle_focused_cell_reveal_keys(ui, rs, active_idx, enabled, pane_focused, state);
        if state.full_value_reveal_open {
            render_focused_cell_full_value_readout(ui, rcx, tab_target, state);
        }

        let (scroll_to_y, scroll_to_x) = if state.pending_scroll_to_match.as_ref().is_some_and(|(sid, t, _, _, _)| sid == &rs.id && *t == active_idx)
        {
            state.pending_scroll_to_match.take().map_or((None, None), |(_, _, target_kind, target_row, target_col)| {
                let row_stride = 24.0_f32 + ui.spacing().item_spacing.y;
                let y = if target_kind == ResultFindMatchKind::Header {
                    0.0
                } else {
                    let visible = ResultVisibleRows::expand_for_raw_row(&rs.id, tab, target_row, &mut state.collapsed_sections);
                    let vis_row = visible.visible_index_of_raw(target_row).unwrap_or(0);
                    #[allow(clippy::cast_precision_loss)]
                    ((vis_row as f32) * row_stride - row_stride * 2.0).max(0.0)
                };
                let cached_layout: Option<CachedResultTableLayout> =
                    ui.ctx().data(|d| d.get_temp(Id::unique(("cb_results_col_layout", rs.id.as_str(), active_idx))));
                let cached_x = if target_kind == ResultFindMatchKind::RowLabel {
                    Some(0.0)
                } else {
                    cached_layout
                        .as_ref()
                        .filter(|c| c.sheet_id == rs.id && c.tab_idx == active_idx)
                        .and_then(|c| c.col_x_offsets.get(target_col).map(|&x_left| (x_left - 12.0).max(0.0)))
                };
                let x = cached_x.unwrap_or_else(|| if target_kind == ResultFindMatchKind::RowLabel { 0.0 } else { (target_col as f32) * 128.0 });
                if cached_x.is_some() {
                    state.pending_scroll_to_match_col = None;
                }
                state.scroll_offset_y = y;
                state.scroll_offset_x = x;
                (Some(y), Some(x))
            })
        } else {
            (None, None)
        };

        let mut scroll_area = egui::ScrollArea::both()
            .id_salt(("egui_shell.results.body", rs.id.as_str(), &tab.id))
            .scroll_bar_visibility(if enabled {
                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
            } else {
                egui::scroll_area::ScrollBarVisibility::AlwaysHidden
            })
            .auto_shrink([false, false]);
        if let Some(target_y) = scroll_to_y {
            scroll_area = scroll_area.vertical_scroll_offset(target_y);
        }
        if let Some(target_x) = scroll_to_x {
            scroll_area = scroll_area.horizontal_scroll_offset(target_x);
        }
        let style = ui.style_mut();
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.bar_inner_margin = 2.0;
        style.spacing.scroll.bar_outer_margin = 2.0;
        style.spacing.scroll.foreground_color = false;
        style.visuals.widgets.inactive.bg_fill = tokens.border;
        style.visuals.widgets.hovered.bg_fill = tokens.text_muted;
        style.visuals.widgets.active.bg_fill = tokens.text_primary;
        let high_contrast = app.theme.mode == crate::UiThemeMode::HighContrast;
        let scroll_out = scroll_area.show_viewport(ui, |ui, viewport| {
            let natural_w = render_result_tab_table(ui, rcx, tab_target, (pane_focused, high_contrast), viewport, state);
            report.natural_table_width_pt = natural_w;
            if !tab.footnotes.is_empty() {
                const MAX_COLLAPSED_FOOTNOTES: usize = 16;
                ui.add_space(6.0);
                let fn_max_w = (body_rect.width() - 24.0).max(80.0);
                let clip_r = ui.clip_rect();
                let paint_clipped_note = |ui: &mut egui::Ui, salt: usize, text: &str, color: Color32, bold: bool| {
                    let mut fmt = egui::TextFormat::simple(FontId::proportional(tokens.metrics.font_ui_body_pt), color);
                    fmt.line_height = Some(tokens.metrics.line_height_ui_body_pt);
                    if bold {
                        fmt.font_id = super::fonts::section_heading_font_id(ui.ctx(), tokens);
                    }
                    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), fmt);
                    job.wrap = egui::text::TextWrapping { max_width: fn_max_w, ..Default::default() };
                    let galley = ui.painter().layout_job(job);
                    let raw_r = ui.allocate_space(vec2(fn_max_w, galley.size().y.max(14.0))).1;
                    let vis_r = raw_r.intersect(clip_r);
                    if vis_r.width() >= 2.0 && vis_r.height() >= 2.0 {
                        let n_resp = ui.interact(vis_r, Id::unique(("res_fn", rs.id.as_str(), &tab.id, salt)), super::ui_kit::static_text_sense(ui));
                        super::ui_kit::paint_static_text(ui, &n_resp, raw_r.min, galley, color);
                        let ak_txt = text.to_owned();
                        n_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_txt.clone()));
                    }
                };
                let fn_lbl = tr_or_fallback(&app.locale, "results.footnotes", "Footnotes");
                paint_clipped_note(ui, 0, fn_lbl, tokens.text_strong, true);
                let total_footnotes = tab.footnotes.len();
                let fn_key = (rs.id.clone(), tab.id.clone());
                let is_expanded = total_footnotes <= MAX_COLLAPSED_FOOTNOTES || state.expanded_footnotes.contains(&fn_key);
                let visible_count = if is_expanded { total_footnotes } else { MAX_COLLAPSED_FOOTNOTES };
                for (idx, note) in tab.footnotes.iter().take(visible_count).enumerate() {
                    paint_clipped_note(ui, idx + 1, note, tokens.text_muted, false);
                }
                if total_footnotes > MAX_COLLAPSED_FOOTNOTES {
                    let toggle_lbl = if is_expanded {
                        String::from("Show fewer footnotes")
                    } else {
                        format!("Show all {total_footnotes} footnotes ({} more)", total_footnotes - MAX_COLLAPSED_FOOTNOTES)
                    };
                    if ui
                        .add(
                            super::ui_kit::egui_button(ui, RichText::new(&toggle_lbl).small().color(tokens.accent), super::ui_kit::ButtonRole::Ghost, false)
                                .corner_radius(CornerRadius::same(tokens.metrics.radius_sm)),
                        )
                        .clicked()
                    {
                        if is_expanded {
                            state.expanded_footnotes.remove(&fn_key);
                        } else {
                            state.expanded_footnotes.insert(fn_key);
                        }
                    }
                }
            }
        });
        state.scroll_offset_y = scroll_out.state.clamped_offset().y;
        state.scroll_offset_x = scroll_out.state.clamped_offset().x;
        if scroll_out.content_size.y > scroll_out.inner_rect.height() + 0.5 {
            let bar_w = ui.spacing().scroll.bar_width.max(10.0);
            report.scrollbar_rect_pt = Some(Rect::from_min_max(
                pos2((scroll_out.inner_rect.right() + 2.0).min(body_rect.right()), scroll_out.inner_rect.top()),
                pos2((scroll_out.inner_rect.right() + 2.0 + bar_w).min(body_rect.right()), scroll_out.inner_rect.bottom()),
            ));
        }
    });

    report
}

fn render_standalone_nl_diagnostic_banner(
    ui: &mut egui::Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    rs: &ResultSheet,
    banner: &AssumptionDiagnosticBanner,
    state: &mut ResultsViewEguiState,
    enabled: bool,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let locale = app.locale.as_str();
    let banner_h = 32.0_f32;
    let banner_rect = ui.allocate_space(vec2(ui.available_width().max(1.0), banner_h)).1;
    let fill = tokens.warning_bg;
    super::ui_kit::paint_rect_snapped(
        ui.painter(),
        banner_rect,
        CornerRadius::ZERO,
        fill,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.warning),
        StrokeKind::Inside,
    );

    let pad_x = tokens.metrics.space_sm;
    let inner = Rect::from_min_max(pos2(banner_rect.left() + pad_x, banner_rect.top()), pos2(banner_rect.right() - pad_x, banner_rect.bottom()));
    let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    bar_ui.set_clip_rect(banner_rect);

    let constraints_lbl = tr_or_fallback(locale, "results.banner.constraints", "Constraints");
    let compare_lbl = tr_or_fallback(locale, "results.banner.compare_horizontal", "Compare vs. Horizontal Line");
    let why_lbl = tr_or_fallback(locale, "results.banner.why", "Why?");
    let dismiss_lbl = tr_or_fallback(locale, "results.banner.dismiss", "Dismiss");

    let body_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
    let gap = tokens.metrics.space_xs;
    let buttons_w: f32 = ui.ctx().fonts_mut(|f| {
        [constraints_lbl, compare_lbl, why_lbl, dismiss_lbl]
            .iter()
            .map(|lbl| {
                let gw = f.layout_no_wrap((*lbl).to_owned(), body_font.clone(), tokens.text_primary).size().x;
                (gw + tokens.metrics.space_lg + 4.0).max(tokens.metrics.min_hit_target_pt) + gap
            })
            .sum()
    });
    let text_budget = (inner.width() - buttons_w - tokens.metrics.space_sm).max(80.0);
    let lbl_resp = bar_ui.add_sized(
        [text_budget, inner.height()],
        egui::Label::new(RichText::new(&banner.summary).size(tokens.metrics.font_ui_body_pt).color(tokens.text_strong)).truncate().selectable(true),
    );
    let lbl_resp = show_tooltip(&lbl_resp, tokens, TooltipSpec::new(&banner.summary));
    rcx.meta.record_response(
        &bar_ui,
        &lbl_resp,
        FrameInspectEntryInput {
            widget_id: "result.diagnostic_banner",
            role: "status",
            label: &banner.summary,
            command_id: Some("ui.result.inspectDiagnostics"),
            value: None,
            enabled,
            disabled_reason: (!enabled).then_some("modal dialog is active"),
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );

    bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |btns| {
        let (_, dismiss_clicked) = ghost_action_button(btns, rcx, "result.diagnostic_banner.dismiss", dismiss_lbl, None, false, enabled);
        if dismiss_clicked {
            state.standalone_dismissed_banners.insert(rs.id.clone());
            if state.standalone_banner_why_open.as_ref() == Some(&rs.id) {
                state.standalone_banner_why_open = None;
            }
            if state.compare_horizontal_open_sheet.as_ref() == Some(&rs.id) {
                state.compare_horizontal_open_sheet = None;
            }
            rcx.intents.push(UiIntent::DismissDiagnosticBanner { sheet_id: rs.id.clone() });
        }

        let why_open = state.standalone_banner_why_open.as_ref() == Some(&rs.id);
        let (_, why_clicked) = ghost_action_button(btns, rcx, "result.diagnostic_banner.why", why_lbl, None, why_open, enabled);
        if why_clicked {
            state.compare_horizontal_open_sheet = None;
            state.standalone_banner_why_open = if why_open { None } else { Some(rs.id.clone()) };
        }

        let cmp_open = state.compare_horizontal_open_sheet.as_ref() == Some(&rs.id);
        let (_, cmp_clicked) = ghost_action_button(btns, rcx, "result.diagnostic_banner.compare_horizontal", compare_lbl, None, cmp_open, enabled);
        if cmp_clicked {
            state.standalone_banner_why_open = None;
            trigger_horizontal_line_comparison(app.document(), app.mutation_seq(), &rs.id, state, locale);
        }

        let (_, constraints_clicked) =
            ghost_action_button(btns, rcx, "result.diagnostic_banner.constraints", constraints_lbl, Some("ui.editParams.open"), false, enabled);
        if constraints_clicked {
            rcx.intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str(), "tab": "constraints" }));
        }
    });

    if enabled && state.standalone_banner_why_open.as_ref() == Some(&rs.id) && !banner.limitation_note.is_empty() {
        let pop_w = (banner_rect.width() - 16.0).clamp_or_lo(200.0, 520.0);
        if super::ui_kit::show_why_explanation_popup(
            ui.ctx(),
            tokens,
            rcx.meta,
            super::ui_kit::WhyPopupSpec {
                area_id: Id::unique(("results_standalone_why", rs.id.as_str())),
                close_widget_id: "result.diagnostic_banner.why_close",
                pos: pos2(banner_rect.left() + 8.0, banner_rect.bottom() + 2.0),
                width: pop_w,
                summary: &banner.summary,
                detail: &banner.limitation_note,
                border_color: tokens.warning,
                copy_label: tr(tokens.locale, "results.methods_copy"),
                close_tooltip: tr_or_fallback(tokens.locale, "btn.close", "Close"),
                order: egui::Order::Middle,
            },
        ) {
            state.standalone_banner_why_open = None;
        }
    }
    render_horizontal_line_comparison_popup(ui, tokens, banner_rect, (false, enabled), &rs.id, state, rcx.meta);
}

fn render_imported_result_banner(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let is_stale = matches!(rs.status, ResultStatus::ImportedStale);
    let accent = if is_stale { tokens.stale } else { tokens.link_blue };
    let banner_rect = ui.allocate_space(vec2(ui.available_width().max(1.0), 28.0)).1;
    let fill = if is_stale { tokens.stale_bg } else { tokens.surface_recessed };
    ui.painter().rect_filled(banner_rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(banner_rect, CornerRadius::ZERO, Stroke::new(tokens.metrics.stroke_thin_pt, accent), StrokeKind::Inside);

    let prefix = tr_or_fallback(tokens.locale, "results.imported.banner_prefix", "Read-only imported result");
    let not_computed = tr_or_fallback(tokens.locale, "results.imported.not_computed", "not computed by CurveBook");
    let stale_suffix = tr_or_fallback(tokens.locale, "results.imported.stale_suffix", "stale: upstream data changed");
    let msg = match &rs.provenance {
        curvebook_doc::ResultProvenance::Imported { source_format, original_kind_label, .. } => {
            if is_stale {
                format!("{prefix} ({source_format}: {original_kind_label}) — {stale_suffix}.")
            } else {
                format!("{prefix} ({source_format}: {original_kind_label}; {not_computed}).")
            }
        }
        curvebook_doc::ResultProvenance::Computed => format!("{prefix} ({not_computed})."),
    };

    let banner_inner = banner_rect.shrink2(vec2(tokens.metrics.space_md, tokens.metrics.space_xxs));
    let btn_lbl = tr_or_fallback(tokens.locale, "results.imported.rerun_analysis", "Re-run as a CurveBook analysis");
    let body_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
    let btn_w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(btn_lbl.to_owned(), body_font, tokens.text_primary).size().x) + tokens.metrics.space_lg;
    let badge_reserve = if is_stale { 64.0 } else { 0.0 };
    let text_budget = (banner_inner.width() - btn_w - badge_reserve - tokens.metrics.space_sm).max(60.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(banner_inner), |ui| {
        ui.set_clip_rect(banner_rect);
        ui.expand_to_include_rect(banner_rect);
        ui.horizontal(|ui| {
            if is_stale {
                let _ = status_badge(ui, tokens, StatusBadgeSpec::new("Stale", StatusBadgeTone::Stale).with_cue(StatusBadgeCue::Dot));
            }
            let lbl = ui.add_sized(
                [text_budget, banner_inner.height()],
                egui::Label::new(RichText::new(&msg).size(tokens.metrics.font_ui_body_pt).color(tokens.text_strong)).truncate().selectable(true),
            );
            meta.record_response(
                ui,
                &lbl,
                FrameInspectEntryInput {
                    widget_id: "result.imported_banner",
                    role: "label",
                    label: &msg,
                    command_id: None,
                    value: None,
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
            lbl.on_hover_text(&msg);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let btn = ui.add_enabled(
                    enabled,
                    egui_button(ui, RichText::new(btn_lbl).size(tokens.metrics.font_ui_body_pt), super::ui_kit::ButtonRole::Ghost, false),
                );
                meta.record_response(
                    ui,
                    &btn,
                    FrameInspectEntryInput {
                        widget_id: "result.imported.rerun_analysis",
                        role: "button",
                        label: btn_lbl,
                        command_id: Some("ui.analyze.open"),
                        value: None,
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if btn.clicked() && enabled {
                    let params = match rs.analysis.source_sheet_id.as_ref() {
                        Some(src) => json!({ "sheet_id": src.as_str() }),
                        None => json!({}),
                    };
                    intents.push_ui("ui.analyze.open", params);
                }
            });
        });
    });
}

fn render_ambiguity_callout(ui: &mut egui::Ui, rcx: &mut super::ShellRenderCtx<'_>, rs: &ResultSheet, enabled: bool) {
    let locale = rcx.app.locale.as_str();
    let tokens = rcx.tokens;
    let banner_h = 28.0_f32;
    let banner_rect = ui.allocate_space(vec2(ui.available_width().max(1.0), banner_h)).1;
    let fill = tokens.warning_bg;
    let border = tokens.warning;
    ui.painter().rect_filled(banner_rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(banner_rect, CornerRadius::ZERO, Stroke::new(tokens.metrics.stroke_thin_pt, border), StrokeKind::Inside);

    let banner_inner = banner_rect.shrink2(vec2(tokens.metrics.space_md, tokens.metrics.space_xxs));
    let msg = tr_or_fallback(
        locale,
        "results.banner.ambiguous_summary",
        "Ambiguous / unbounded fit: profile-likelihood bounds did not close or parameters are unstable.",
    );
    let btn_lbl = tr_or_fallback(locale, "results.banner.constraints", "Constraints");
    let body_font = FontId::proportional(tokens.metrics.font_ui_body_pt);
    let btn_w =
        ui.ctx().fonts_mut(|f| f.layout_no_wrap(btn_lbl.to_owned(), body_font.clone(), tokens.text_primary).size().x) + tokens.metrics.space_lg;
    let text_budget = (banner_inner.width() - btn_w - tokens.metrics.space_sm).max(60.0);
    let msg_w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(msg.to_owned(), body_font, tokens.text_strong).size().x);
    let msg_ellipsized = msg_w > text_budget;

    ui.scope_builder(egui::UiBuilder::new().max_rect(banner_inner), |ui| {
        ui.set_clip_rect(banner_rect);
        ui.expand_to_include_rect(banner_rect);
        ui.horizontal(|ui| {
            let lbl = ui.add_sized(
                [text_budget, banner_inner.height()],
                egui::Label::new(RichText::new(msg).size(tokens.metrics.font_ui_body_pt).color(tokens.text_strong)).truncate().selectable(true),
            );
            rcx.meta.record_response(
                ui,
                &lbl,
                FrameInspectEntryInput {
                    widget_id: "result.ambiguity_callout",
                    role: "label",
                    label: msg,
                    command_id: None,
                    value: None,
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::Workspace,
                    ellipsized: msg_ellipsized,
                    full_label: msg_ellipsized.then_some(msg),
                },
            );
            let _ = show_tooltip(&lbl, tokens, TooltipSpec::new(msg));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (_, clicked) =
                    ghost_action_button(ui, rcx, "result.ambiguity_callout.constraints", btn_lbl, Some("ui.editParams.open"), false, enabled);
                if clicked {
                    rcx.intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str(), "tab": "constraints" }));
                }
            });
        });
    });
}

fn render_failed_result_banner(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ResultStatus::Failed { code, message } = &rs.status else {
        return;
    };
    let failed_prefix = tr(tokens.locale, "results.analysis_failed");
    let fail_msg = format!("{failed_prefix} ({}): {message}", code.as_str());
    let banner_h = 30.0_f32;
    let banner_rect = ui.allocate_space(vec2(ui.available_width().max(1.0), banner_h)).1;
    let fill = tokens.error_bg;
    ui.painter().rect_filled(banner_rect, CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(banner_rect, CornerRadius::ZERO, Stroke::new(tokens.metrics.stroke_thin_pt, tokens.error), StrokeKind::Inside);

    let inner = banner_rect.shrink2(vec2(tokens.metrics.space_md, tokens.metrics.space_xxs));
    let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    bar_ui.set_clip_rect(banner_rect);

    let _ = status_badge(
        &mut bar_ui,
        tokens,
        StatusBadgeSpec::new("Error", StatusBadgeTone::Error).with_cue(StatusBadgeCue::Icon(crate::egui_shell::icons::IconId::XCircle)),
    );
    let text_budget = (inner.width() - 248.0).max(80.0);
    let lbl = bar_ui
        .allocate_ui_with_layout(vec2(text_budget, inner.height()), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(&fail_msg).size(tokens.metrics.font_ui_body_pt).color(tokens.error)).truncate().selectable(true))
        })
        .inner;
    let lbl = show_tooltip(&lbl, tokens, TooltipSpec::new(&fail_msg));
    meta.record_response(
        &bar_ui,
        &lbl,
        FrameInspectEntryInput {
            widget_id: "result.failed_banner",
            role: "status",
            label: &fail_msg,
            command_id: None,
            value: Some(json!(&fail_msg)),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );

    bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |btns| {
        let edit_lbl = tr(tokens.locale, "results.edit_params");
        let edit_btn = btns.add_enabled(
            enabled,
            egui_button(btns, RichText::new(edit_lbl).size(tokens.metrics.font_ui_body_pt), super::ui_kit::ButtonRole::Ghost, false),
        );
        meta.record_response(
            btns,
            &edit_btn,
            FrameInspectEntryInput {
                widget_id: "result.failed.edit_params",
                role: "button",
                label: edit_lbl,
                command_id: Some("ui.editParams.open"),
                value: None,
                enabled,
                disabled_reason: (!enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if edit_btn.clicked() && enabled {
            intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str() }));
        }
        let copy_lbl = tr(tokens.locale, "results.methods_copy");
        let copy_btn = btns.add_enabled(
            enabled,
            egui_button(btns, RichText::new(copy_lbl).size(tokens.metrics.font_ui_body_pt), super::ui_kit::ButtonRole::Ghost, false),
        );
        meta.record_response(
            btns,
            &copy_btn,
            FrameInspectEntryInput {
                widget_id: "result.failed.copy",
                role: "button",
                label: copy_lbl,
                command_id: None,
                value: None,
                enabled,
                disabled_reason: (!enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if copy_btn.clicked() && enabled {
            btns.ctx().copy_text(fail_msg.clone());
        }
    });
}

fn render_empty_or_failed_result_body(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(12.0);
        match &rs.status {
            ResultStatus::Failed { code, message } => {
                let failed_prefix = tr(tokens.locale, "results.analysis_failed");
                let fail_msg = format!("{failed_prefix} ({}): {message}", code.as_str());
                let lbl = ui.add(egui::Label::new(RichText::new(&fail_msg).color(tokens.link_red)).wrap().selectable(true));
                meta.record_response(
                    ui,
                    &lbl,
                    FrameInspectEntryInput {
                        widget_id: "result.failed.message",
                        role: "status",
                        label: &fail_msg,
                        command_id: None,
                        value: Some(json!(&fail_msg)),
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                let copy_lbl = tr(tokens.locale, "results.methods_copy");
                let copy_btn = ui.add_enabled(enabled, egui_button(ui, copy_lbl, super::ui_kit::ButtonRole::Ghost, false));
                meta.record_response(
                    ui,
                    &copy_btn,
                    FrameInspectEntryInput {
                        widget_id: "result.failed.copy",
                        role: "button",
                        label: copy_lbl,
                        command_id: None,
                        value: None,
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if copy_btn.clicked() && enabled {
                    ui.ctx().copy_text(fail_msg);
                }
                let edit_lbl = tr(tokens.locale, "results.edit_params");
                let btn = ui.add_enabled(enabled, egui_button(ui, edit_lbl, super::ui_kit::ButtonRole::Ghost, false));
                meta.record_response(
                    ui,
                    &btn,
                    FrameInspectEntryInput {
                        widget_id: "result.failed.edit_params",
                        role: "button",
                        label: edit_lbl,
                        command_id: Some("ui.editParams.open"),
                        value: None,
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if btn.clicked() && enabled {
                    intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str() }));
                }
            }
            ResultStatus::Dirty => {
                ui.colored_label(tokens.text_muted, tr_or_fallback(tokens.locale, "w6.view.results.status_pending", "Status: Recalculation pending"));
            }
            ResultStatus::UpToDate => {
                ui.colored_label(tokens.text_muted, tr(tokens.locale, "results.no_tabular_output"));
            }
            ResultStatus::Imported => {
                ui.colored_label(
                    tokens.text_muted,
                    tr_or_fallback(tokens.locale, "results.imported.empty_body", "Imported result snapshot (no tabular output stored)."),
                );
            }
            ResultStatus::ImportedStale => {
                ui.horizontal_wrapped(|ui| {
                    let _ = status_badge(ui, tokens, StatusBadgeSpec::new("Stale", StatusBadgeTone::Stale).with_cue(StatusBadgeCue::Dot));
                    ui.colored_label(
                        tokens.stale,
                        tr_or_fallback(
                            tokens.locale,
                            "results.imported.empty_stale_body",
                            "Imported result snapshot is stale (upstream data changed; no tabular output stored).",
                        ),
                    );
                });
            }
        }
    });
}
