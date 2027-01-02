//! Native `egui` multi-tab reactive `ResultSheet` viewer (`docs/planning/gui-layout-spec.md` §8.10, `R15.3`).

mod banners;
#[cfg(test)]
mod card_and_banner_tests;
mod formatting;
mod header_links;
mod keyboard_nav;
mod state;
mod table_layout;
mod table_paint;
mod term_help;
#[cfg(test)]
mod tests;

use curvebook_doc::{AnalysisKind, ResultSheet, ResultStatus, ResultTabKind, SheetId};
use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, FontId, Id, Key, Modifiers, Rect, Stroke, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::AssumptionDiagnosticBanner;
use crate::egui_shell::sheet_find_bar::ResultFindMatchKind;
use crate::egui_shell::ui_kit::{
    ButtonBorder, PROSE_MAX_WIDTH_PT, TooltipSpec, card_surface_shapes, secondary_button, show_tooltip, underline_tab_button,
};
use crate::egui_shell::{ExcludedCellCountCache, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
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

use banners::{
    render_ambiguity_callout, render_empty_or_failed_result_body, render_failed_result_banner, render_frozen_result_banner,
    render_imported_result_banner, render_standalone_nl_diagnostic_banner,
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
use table_layout::{TableLayoutInput, estimate_result_table_preferred_width_pt};
use table_paint::{cached_result_visible_rows, render_focused_cell_full_value_readout, render_result_tab_table};

/// Available linked residual diagnostic plot actions for an up-to-date result sheet (`R38.39`).
///
/// Never exposes actions when the result is stale (`Dirty`), failed, or lacks finite linked
/// coordinates in [`ResultSheet::diagnostic_coordinates`].
fn available_residual_diagnostic_actions(rs: &ResultSheet) -> Vec<(&'static str, &'static str, &'static str, curvebook_doc::DiagnosticPlotKind)> {
    if !matches!(rs.status, ResultStatus::UpToDate) {
        return Vec::new();
    }
    let Some(coords) = rs.diagnostic_coordinates() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if coords.normal_qq_points().len() >= 3 {
        out.push(("result.create_diag_normal_qq", "results.create_diag_normal_qq", "Normal Q–Q", curvebook_doc::DiagnosticPlotKind::NormalQqPlot));
    }
    if !coords.signed_residual_points().is_empty() {
        out.push((
            "result.create_diag_residuals",
            "results.create_diag_residuals",
            "Residuals vs Predicted",
            curvebook_doc::DiagnosticPlotKind::ResidualPlot,
        ));
    }
    if !coords.homoscedasticity_points().is_empty() {
        out.push((
            "result.create_diag_abs_residuals",
            "results.create_diag_abs_residuals",
            "|Residual| vs Predicted",
            curvebook_doc::DiagnosticPlotKind::HomoscedasticityPlot,
        ));
    }
    if !coords.actual_vs_predicted_points().is_empty() {
        out.push((
            "result.create_diag_actual_vs_pred",
            "results.create_diag_actual_vs_pred",
            "Actual vs Predicted",
            curvebook_doc::DiagnosticPlotKind::ActualVsPredictedPlot,
        ));
    }
    out
}

/// Recognizable resting inline text action button (`V3.6`, `V4.6`, §7 Inline / Banner action).
pub(super) fn inline_action_button(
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
    let (resp, clicked) = secondary_button(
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
            border: ButtonBorder::QuietHairline,
            radius: Some(m.radius_md),
            value: selected.then(|| json!({ "selected": true })),
            width: super::ui_kit::ButtonWidth::FitText {
                min_w: m.min_hit_target_pt,
                max_w: ui.available_width().max(m.min_hit_target_pt),
                pad_x: m.space_lg,
            },
            height: m.min_hit_target_pt,
            disabled_reason: (!enabled).then_some("modal dialog is active"),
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
    if let Some(rest) = title.strip_prefix("Multiple Comparisons (") {
        return std::borrow::Cow::Owned(format!("Comparisons ({rest}"));
    }
    if title == "Test for Homogeneity of Variances" {
        return std::borrow::Cow::Borrowed("Variance Homogeneity");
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
    let mut active_tab_rendered = false;
    let mut scroll_offset_x = 0.0_f32;
    let mut scroll_content_w = all_sum;
    let mut scroll_viewport_w = scroll_strip_rect.width();

    let view_w_q = view_w.round().max(0.0) as u32;
    let active_x: f32 = natural_widths.iter().take(*active_idx).sum::<f32>() + gap * (*active_idx as f32);
    let active_w = natural_widths.get(*active_idx).copied().unwrap_or(0.0);
    let active_right = active_x + active_w;
    let target_changed =
        state.last_scrolled_tab.as_ref().is_none_or(|(sid, tidx, prev_w)| sid != &rs.id || *tidx != *active_idx || prev_w.abs_diff(view_w_q) > 1);
    if target_changed {
        state.tab_strip_scroll_retries = 0;
    }
    let needs_auto_scroll = target_changed || (1..=2).contains(&state.tab_strip_scroll_retries);
    let desired_scroll_x = if needs_auto_scroll {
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
        // Disable kinetic rubber-banding on the single-row tab strip so programmatic
        // horizontal_scroll_offset updates on viewport resize are not pulled back by
        // the previous frame's max_offset bounds.
        ui.spacing_mut().scroll.kinetic.rubber_band = false;
        let mut scroll_area = egui::ScrollArea::horizontal()
            .id_salt(("egui_shell.results.tab_strip", rs.id.as_str()))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .animated(false)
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
                    // Allow minor ScrollArea right-edge clamping (~2-4 pt) or left-aligned narrow tabs
                    // to keep the selected tab rendered instead of dropping it into overflow.
                    let selected_edge_fit =
                        selected && x_cursor >= viewport.min.x - 1.0 && (tab_right <= viewport.max.x + 8.0 || x_cursor <= viewport.min.x + 4.0);
                    let first_tab_fallback = !painted_any && x_cursor >= viewport.min.x - 1.0 && x_cursor < viewport.max.x - 1.0;
                    if fully_in_viewport || selected_edge_fit || first_tab_fallback {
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
                        if selected {
                            active_tab_rendered = true;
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
    state.last_scrolled_tab = Some((rs.id.clone(), *active_idx, view_w_q));
    if needs_auto_scroll {
        // Verify both that the active tab rendered this frame and that ScrollArea's persisted
        // post-step offset keeps it in view (on the first frame of a viewport resize, ScrollArea
        // clamps against the prior frame's max_offset and needs one follow-up frame once updated).
        let active_in_final_offset =
            active_x >= scroll_offset_x - 1.0 && (active_right <= scroll_offset_x + scroll_viewport_w + 8.0 || active_x <= scroll_offset_x + 4.0);
        if active_tab_rendered && active_in_final_offset {
            state.tab_strip_scroll_retries = 0;
        } else if state.tab_strip_scroll_retries < 2 {
            state.tab_strip_scroll_retries = state.tab_strip_scroll_retries.saturating_add(1);
            ui.ctx().request_repaint();
        } else {
            state.tab_strip_scroll_retries = 3;
        }
    }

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
            let (mut ov_resp, ov_clicked) = inline_action_button(ui, rcx, "result.tabs.overflow", &badge_lbl, None, state.tab_overflow_open, enabled);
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

/// Read-only inputs for rendering a specific [`curvebook_doc::ResultSheet`] via
/// [`render_results_view_for_sheet`].
#[derive(Clone, Copy)]
pub struct ResultsViewRenderInput<'a> {
    pub app: &'a UiApp,
    pub sheet_id: Option<&'a SheetId>,
    pub tokens: &'a Tokens,
    pub enabled: bool,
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
    render_results_view_for_sheet(ui, ResultsViewRenderInput { app, sheet_id: active_id.as_ref(), tokens, enabled }, state, meta, intents)
}

/// Render a specific [`curvebook_doc::ResultSheet`] inside `ui`.
pub fn render_results_view_for_sheet(
    ui: &mut egui::Ui,
    input: ResultsViewRenderInput<'_>,
    state: &mut ResultsViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ResultsViewFrameReport {
    let ResultsViewRenderInput { app, sheet_id, tokens, enabled } = input;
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

    // Dismiss any open workspace-level Results term popover when a modal opens or when switching
    // Result sheets or sub-tabs (safe when a modal is open: never clears modal term popovers).
    let current_sheet_tab = (rs.id.clone(), active_idx);
    if !enabled || state.last_rendered_sheet_tab.as_ref() != Some(&current_sheet_tab) {
        super::ui_kit::dismiss_workspace_term_definition_popover(ui.ctx());
        state.last_rendered_sheet_tab = Some(current_sheet_tab);
    }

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
    let edit_shortcut = crate::menus::format_shortcut_for_platform(app.shortcuts.active_combo("ui.editParams.open").unwrap_or("Cmd+Shift+R"));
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
    let residual_diag_actions = available_residual_diagnostic_actions(rs);
    let residual_diag_lbl = tr_or_fallback(&app.locale, "results.create_residual_diagnostics", "Diagnostics");
    let residual_diag_w = if !residual_diag_actions.is_empty() { measure_action_w(ui.ctx(), residual_diag_lbl) } else { 0.0 };
    let gap = tokens.metrics.space_xs;
    let diag_w = diag_graph_btn.map_or(0.0, |(_, lbl, _)| measure_action_w(ui.ctx(), lbl));
    let action_count = usize::from(show_pane_edit_params) + usize::from(diag_graph_btn.is_some()) + usize::from(!residual_diag_actions.is_empty());
    let has_right_actions = action_count > 0;
    let divider_pad = 10.0_f32;
    let right_group_w = if has_right_actions {
        let total_gaps = (action_count.saturating_sub(1) as f32) * gap;
        (edit_w + diag_w + residual_diag_w + total_gaps).min((hdr_inner.width() * 0.62).max(120.0))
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
                    inline_action_button(ui, rcx, "result.edit_params", edit_lbl, Some("ui.editParams.open"), false, edit_enabled);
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
                let (diag_resp, diag_clicked) = inline_action_button(ui, rcx, wid, lbl, Some("graph.create"), false, enabled);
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
            if !residual_diag_actions.is_empty() {
                let (menu_resp, _) = inline_action_button(ui, rcx, "result.create_residual_diagnostics", residual_diag_lbl, None, false, enabled);
                if enabled {
                    egui::Popup::menu(&menu_resp).show(|ui| {
                        ui.set_min_width(180.0);
                        for (wid, key, fallback, diag_kind) in &residual_diag_actions {
                            let item_lbl = tr_or_fallback(&app.locale, key, fallback);
                            let btn = ui.add(egui::Button::new(item_lbl).frame(false));
                            btn.widget_info({
                                let ak = item_lbl.to_owned();
                                move || egui::WidgetInfo::labeled(egui::Role::MenuItem, true, ak.clone())
                            });
                            let mut entry =
                                crate::egui_shell::FrameInspectEntryInput::new(wid, "menuitem", item_lbl).command_id(Some("graph.create"));
                            entry.z_layer = ZLayer::DropdownMenu;
                            rcx.meta.record_response(ui, &btn, entry);
                            if btn.clicked() {
                                rcx.intents.push(UiIntent::EngineCommand {
                                    command_id: String::from("graph.create"),
                                    params: json!({
                                        "data_sheet_id": rs.id.as_str(),
                                        "kind": curvebook_doc::GraphKind::Diagnostic(*diag_kind),
                                        "initialized": true,
                                    }),
                                });
                                ui.close();
                            }
                        }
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

    // Paint window backdrop behind the bounded Results card so the card edge & elevation shadow stand out (`V3.1`, `V3.3`).
    ui.painter().rect_filled(body_rect, CornerRadius::ZERO, tokens.surface_backdrop);

    let outer_margin = if body_rect.width() > 240.0 && body_rect.height() > 140.0 {
        tokens.metrics.space_md
    } else if body_rect.width() > 160.0 && body_rect.height() > 100.0 {
        tokens.metrics.space_xs
    } else {
        0.0
    };
    let max_card_rect = if outer_margin > 0.0 { body_rect.shrink(outer_margin) } else { body_rect };
    let inner_pad = if body_rect.width() > 240.0 && body_rect.height() > 140.0 { tokens.metrics.space_md } else { tokens.metrics.space_xs };
    let max_inner_rect = max_card_rect.shrink(inner_pad);
    if !max_inner_rect.is_positive() {
        return report;
    }

    let active_tab_opt = rs.tabs.get(active_idx);
    let is_nonlinear = matches!(rs.analysis.kind, AnalysisKind::NonlinearRegression(_));
    let standalone_nl_banner = if is_nonlinear && !suppress_nl_banner {
        AssumptionDiagnosticBanner::from_result_localized(rs, &app.locale).filter(|banner| {
            let key = crate::egui_shell::center_stage::result_diagnostic_banner_key(banner);
            let entry = (rs.id.clone(), key);
            !state.standalone_dismissed_banners.contains(&entry) && !app.egui_views.center_stage.dismissed_banner_keys.contains(&entry)
        })
    } else {
        None
    };

    let (show_ambiguity, ambig_key) = resolve_ambiguity_callout_state(app, rs, active_tab_opt, is_nonlinear, state);
    report.has_ambiguity_callout = show_ambiguity;

    let has_card_banner = rs.is_imported()
        || rs.frozen
        || matches!(rs.status, ResultStatus::Failed { .. })
        || standalone_nl_banner.is_some()
        || show_ambiguity
        || state.full_value_reveal_open;

    let card_inner_w = compute_results_card_inner_width(ui, rcx, rs, (active_idx, max_inner_rect, has_card_banner), &body_font, state);

    let card_w = (card_inner_w + inner_pad * 2.0).min(max_card_rect.width());
    let card_slot_rect = Rect::from_min_size(max_card_rect.min, vec2(card_w, max_card_rect.height()));
    let content_max_rect = Rect::from_min_size(card_slot_rect.min + vec2(inner_pad, inner_pad), vec2(card_inner_w, max_inner_rect.height()));

    // Pre-allocate shape slot behind the card interior so the Tier-1 card hugs measured content height cleanly.
    let card_bg_idx = ui.painter().add(egui::Shape::Noop);
    let mut card_content_bottom = content_max_rect.top();

    let inner_scope = ui.scope_builder(egui::UiBuilder::new().max_rect(content_max_rect), |ui| {
        ui.set_clip_rect(content_max_rect);

        let plot_ready_tab = active_tab_opt.filter(|tab| ResultTabCategory::for_tab(tab) == ResultTabCategory::PlotReadyMatrix);
        let mut fallback_cache = ExcludedCellCountCache::default();
        let cache = excluded_cache.unwrap_or(&mut fallback_cache);
        render_result_links_and_tab_bar(ui, rcx, rs, plot_ready_tab, state, cache, enabled);

        if rs.is_imported() {
            render_imported_result_banner(ui, rs, tokens, enabled, rcx.meta, rcx.intents);
        } else if rs.frozen {
            render_frozen_result_banner(ui, rs, tokens, enabled, rcx.meta, rcx.intents);
        }
        if matches!(rs.status, ResultStatus::Failed { .. }) && !rs.tabs.is_empty() {
            render_failed_result_banner(ui, rs, tokens, enabled, rcx.meta, rcx.intents);
        }

        let Some(tab) = active_tab_opt else {
            render_empty_or_failed_result_body(ui, rs, tokens, enabled, rcx.meta, rcx.intents);
            card_content_bottom = ui.min_rect().bottom();
            return;
        };

        let category = ResultTabCategory::for_tab(tab);
        report.active_tab_category = Some(category);

        let is_survival_summary = matches!(rs.analysis.kind, AnalysisKind::Survival(_)) && matches!(tab.kind, ResultTabKind::MainSummary);
        let tab_target = ResultTabTarget { rs, tab, tab_idx: active_idx, enabled, is_survival_summary };
        if let Some(ref banner) = standalone_nl_banner {
            render_standalone_nl_diagnostic_banner(ui, rcx, rs, banner, state, enabled);
        } else if show_ambiguity {
            render_ambiguity_callout(ui, rcx, rs, &ambig_key, state, enabled);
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
            .auto_shrink([false, true]);
        if let Some(target_y) = scroll_to_y {
            scroll_area = scroll_area.vertical_scroll_offset(target_y);
        }
        if let Some(target_x) = scroll_to_x {
            scroll_area = scroll_area.horizontal_scroll_offset(target_x);
        }
        let saved_scroll = super::ui_kit::apply_muted_scroll_visuals(ui, tokens);
        let high_contrast = app.theme.mode == crate::UiThemeMode::HighContrast;
        let scroll_out = scroll_area.show_viewport(ui, |ui, viewport| {
            saved_scroll.restore(ui);
            let natural_w = render_result_tab_table(ui, rcx, tab_target, (pane_focused, high_contrast), viewport, state);
            report.natural_table_width_pt = natural_w;
            if !tab.footnotes.is_empty() {
                render_result_footnotes(ui, rcx, rs, tab, state, enabled);
            }
        });
        saved_scroll.restore(ui);
        super::ui_kit::paint_scroll_overflow_cue(ui, tokens, scroll_out.inner_rect, scroll_out.content_size, scroll_out.state.clamped_offset());
        state.scroll_offset_y = scroll_out.state.clamped_offset().y;
        state.scroll_offset_x = scroll_out.state.clamped_offset().x;
        let scroll_used_h = scroll_out.content_size.y.min(scroll_out.inner_rect.height());
        let h_sb_extra = if scroll_out.content_size.x > scroll_out.inner_rect.width() + 0.5 { ui.spacing().scroll.allocated_width() } else { 0.0 };
        card_content_bottom = (scroll_out.inner_rect.top() + scroll_used_h + h_sb_extra).min(content_max_rect.bottom());
        if scroll_out.content_size.y > scroll_out.inner_rect.height() + 0.5 {
            let bar_w = ui.spacing().scroll.bar_width.max(tokens.metrics.scroll_bar_hover_thickness);
            report.scrollbar_rect_pt = Some(Rect::from_min_max(
                pos2((scroll_out.inner_rect.right() + 2.0).min(card_slot_rect.right()), scroll_out.inner_rect.top()),
                pos2((scroll_out.inner_rect.right() + 2.0 + bar_w).min(card_slot_rect.right()), scroll_out.inner_rect.bottom()),
            ));
        }
    });

    let _ = inner_scope;
    let card_bottom = (card_content_bottom + inner_pad).min(max_card_rect.bottom()).max((max_card_rect.top() + 64.0).min(max_card_rect.bottom()));
    let body_card_rect = Rect::from_min_max(card_slot_rect.min, pos2(card_slot_rect.right(), card_bottom));
    let ppp = ui.painter().pixels_per_point();
    let card_shapes = card_surface_shapes(ppp, body_card_rect, CornerRadius::same(tokens.metrics.radius_lg), tokens, tokens.elevation_card);
    ui.painter().set(card_bg_idx, egui::Shape::Vec(card_shapes));
    report.card_rect_pt = Some(body_card_rect);

    report
}

fn resolve_ambiguity_callout_state(
    app: &UiApp,
    rs: &ResultSheet,
    active_tab_opt: Option<&curvebook_doc::ResultTab>,
    is_nonlinear: bool,
    state: &ResultsViewEguiState,
) -> (bool, String) {
    let Some(tab) = active_tab_opt.filter(|_| !is_nonlinear) else {
        return (false, String::new());
    };
    let is_survival_summary = matches!(rs.analysis.kind, AnalysisKind::Survival(_)) && matches!(tab.kind, ResultTabKind::MainSummary);
    let tab_has_ambig_cell = tab_contains_ambiguity(tab, rs.analysis.p_value_format, is_survival_summary);
    let curve_ambiguous = matches!(tab.kind, ResultTabKind::MainSummary | ResultTabKind::ParametersAndConfidenceIntervals)
        && rs.fitted_curves.iter().any(|c| c.ambiguous);
    let has_ambiguity = tab_has_ambig_cell || curve_ambiguous;
    let key = format!("ambiguity:{}:{}:{}", tab.id, tab_has_ambig_cell, curve_ambiguous);
    let entry = (rs.id.clone(), key.clone());
    let dismissed = state.standalone_dismissed_banners.contains(&entry) || app.egui_views.center_stage.dismissed_banner_keys.contains(&entry);
    (has_ambiguity && !dismissed, key)
}

fn compute_results_card_inner_width(
    ui: &egui::Ui,
    rcx: &super::ShellRenderCtx<'_>,
    rs: &ResultSheet,
    card_ctx: (usize, Rect, bool),
    body_font: &FontId,
    state: &mut ResultsViewEguiState,
) -> f32 {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let (active_idx, max_inner_rect, has_card_banner) = card_ctx;
    let Some(tab) = rs.tabs.get(active_idx) else {
        return PROSE_MAX_WIDTH_PT.min(max_inner_rect.width());
    };
    let is_survival_summary = matches!(rs.analysis.kind, AnalysisKind::Survival(_)) && matches!(tab.kind, ResultTabKind::MainSummary);
    let vis_rows = cached_result_visible_rows(ui.ctx(), ui.scope_id(), &rs.id, active_idx, app.mutation_seq(), tab, state);
    let manual_row_stub_width = state.manual_row_stub_widths.get(&(rs.id.clone(), active_idx)).copied();
    let table_pref_w = estimate_result_table_preferred_width_pt(
        ui,
        &TableLayoutInput {
            app,
            rs,
            active_tab_idx: active_idx,
            tab,
            is_survival_summary,
            num_cols: vis_rows.num_cols(),
            avail_w: max_inner_rect.width(),
            vis_row_start: 0,
            tokens,
            manual_col_widths: &state.manual_col_widths,
            manual_row_stub_width,
            manual_col_widths_rev: state.manual_col_widths_rev,
        },
        &mut state.observed_numeric_widths,
    );
    #[allow(clippy::cast_precision_loss)]
    let est_table_h = ((vis_rows.len() + 1) as f32) * (24.0 + ui.spacing().item_spacing.y);
    let v_sb_pad = if est_table_h > max_inner_rect.height() { ui.spacing().scroll.allocated_width() + 2.0 } else { 2.0 };
    let mut desired_w = table_pref_w + v_sb_pad;
    if !tab.footnotes.is_empty() {
        let fn_natural_w = ui.ctx().fonts_mut(|f| {
            tab.footnotes
                .iter()
                .take(16)
                .map(|note| f.layout_no_wrap(note.clone(), body_font.clone(), tokens.text_muted).size().x)
                .fold(0.0_f32, f32::max)
        });
        desired_w = desired_w.max((fn_natural_w + 4.0).min(PROSE_MAX_WIDTH_PT));
    }
    if has_card_banner {
        desired_w = desired_w.max((PROSE_MAX_WIDTH_PT + 320.0).min(max_inner_rect.width()));
    }
    let plot_ready = ResultTabCategory::for_tab(tab) == ResultTabCategory::PlotReadyMatrix;
    if plot_ready || rs.analyzable_data.is_some() || !rs.pairwise_comparisons.is_empty() {
        desired_w = desired_w.max(360.0_f32.min(max_inner_rect.width()));
    }
    desired_w.clamp_or_lo(240.0_f32.min(max_inner_rect.width()), max_inner_rect.width())
}

fn render_result_footnotes(
    ui: &mut egui::Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    rs: &ResultSheet,
    tab: &curvebook_doc::ResultTab,
    state: &mut ResultsViewEguiState,
    enabled: bool,
) {
    const MAX_COLLAPSED_FOOTNOTES: usize = 16;
    let app = rcx.app;
    let tokens = rcx.tokens;
    ui.add_space(tokens.metrics.space_md);
    let clip_r = ui.clip_rect();
    let fn_max_w = (clip_r.width() - 4.0).min(ui.available_width()).clamp_or_lo(80.0, PROSE_MAX_WIDTH_PT);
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
        ui.add_space(tokens.metrics.space_xs);
        paint_clipped_note(ui, idx + 1, note, tokens.text_muted, false);
    }
    if total_footnotes > MAX_COLLAPSED_FOOTNOTES {
        ui.add_space(tokens.metrics.space_xs);
        let toggle_lbl = if is_expanded {
            String::from("Show fewer footnotes")
        } else {
            format!("Show all {total_footnotes} footnotes ({} more)", total_footnotes - MAX_COLLAPSED_FOOTNOTES)
        };
        let (_, toggle_clicked) = inline_action_button(ui, rcx, "result.footnotes.toggle", &toggle_lbl, None, is_expanded, enabled);
        if toggle_clicked {
            if is_expanded {
                state.expanded_footnotes.remove(&fn_key);
            } else {
                state.expanded_footnotes.insert(fn_key);
            }
        }
    }
}
