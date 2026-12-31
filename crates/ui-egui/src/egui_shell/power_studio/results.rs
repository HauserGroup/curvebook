//! Stage 4 results pane: Narrative Report, Interactive Power Curve plot, and Sensitivity Matrix table.

use curvebook_math::SafeClamp;
use curvebook_stats::power::{POWER_PLANNING_ONLY_NOTE, PowerAnalysisResult, PowerSolveTarget};
use egui::{Align2, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;
use crate::power_wizard::PowerWizardState;

use super::super::form_ctx::{FormCtx, SegmentItem};
use super::super::stats_modals::{ModalActionButtonSpec, render_modal_action_button};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::retrodesign::render_retrodesign_tab;
use super::{PowerResultsSubTab, PowerStudioEguiState, edit_power_state, render_calm_next_step_card};

pub(super) fn render_stage4_results(
    ui: &mut Ui,
    app: &UiApp,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    if let Some(tab) = form.segmented_row([
        SegmentItem::new(
            "power.tab.narrative",
            tr(locale, "pw.results.tab_narrative"),
            PowerResultsSubTab::NarrativeReport,
            state.results_tab == PowerResultsSubTab::NarrativeReport,
        ),
        SegmentItem::new(
            "power.tab.curve",
            tr(locale, "pw.results.tab_curve"),
            PowerResultsSubTab::PowerCurve,
            state.results_tab == PowerResultsSubTab::PowerCurve,
        ),
        SegmentItem::new(
            "power.tab.sensitivity",
            tr(locale, "pw.results.tab_sensitivity"),
            PowerResultsSubTab::SensitivityMatrix,
            state.results_tab == PowerResultsSubTab::SensitivityMatrix,
        ),
        SegmentItem::new(
            "power.tab.retrodesign",
            tr(locale, "power.retrodesign.tab"),
            PowerResultsSubTab::DesignAnalysis,
            state.results_tab == PowerResultsSubTab::DesignAnalysis,
        ),
    ]) {
        state.results_tab = tab;
    }
    form.ui.add_space(6.0);

    let Some(res) = &pw.result else {
        if let Some(prompt) = pw.awaiting_effect_prompt() {
            render_calm_next_step_card(
                &mut form,
                "power.results.empty_prompt",
                prompt,
                Some("Return to Step 2 (Effect Size) to specify an expected effect size or pilot data."),
            );
        } else if let Some(err) = pw.validation_error.as_deref() {
            let resp = form.ui.add(egui::Label::new(egui::RichText::new(err).color(tokens.error)).wrap().selectable(true));
            form.record_if_visible(
                &resp,
                crate::egui_shell::FrameInspectEntryInput::new("power.validation_error", "alert", err).value(Some(json!(err))),
            );
        } else {
            form.ui.label(tr(tokens.locale, "pw.solving"));
        }
        return;
    };

    match state.results_tab {
        PowerResultsSubTab::NarrativeReport => {
            let narrative = build_narrative_paragraph_with_preset(pw, res, &app.locale_preset);
            if state.last_copied_narrative.as_deref() != Some(narrative.as_str()) {
                state.narrative_copied = false;
            }
            egui::Frame::NONE
                .fill(tokens.panel_bg)
                .stroke(Stroke::new(1.0, tokens.border))
                .corner_radius(CornerRadius::same(tokens.metrics.radius_md))
                .inner_margin(Vec2::new(10.0, 8.0))
                .show(form.ui, |ui| {
                    let mut card = FormCtx::modal(ui, tokens, form.meta);
                    card.ui.label(
                        egui::RichText::new(tr(locale, "pw.results.narrative_heading"))
                            .font(crate::egui_shell::fonts::section_heading_font_id(card.ui.ctx(), tokens))
                            .strong()
                            .color(tokens.text_strong),
                    );
                    card.ui.add_space(4.0);
                    let resp = card.ui.label(egui::RichText::new(&narrative).color(tokens.text_primary));
                    card.record_if_visible(
                        &resp,
                        crate::egui_shell::FrameInspectEntryInput::new("power.narrative.text", "label", &narrative).value(Some(json!(narrative))),
                    );
                });
            form.ui.add_space(6.0);
            if render_modal_action_button(
                form.ui,
                tokens,
                form.meta,
                ModalActionButtonSpec {
                    widget_id: "power.copy_narrative",
                    label: if state.narrative_copied { tr(locale, "pw.results.copied_btn") } else { tr(locale, "pw.results.copy_btn") },
                    primary: false,
                    selected: state.narrative_copied,
                    enablement: &ControlEnablement::enabled(),
                },
            ) {
                match app.write_clipboard_text(&narrative) {
                    Ok(status) if status.available => {
                        state.narrative_copied = true;
                        state.last_copied_narrative = Some(narrative);
                        state.narrative_copy_error = None;
                    }
                    Ok(status) => {
                        state.narrative_copied = false;
                        state.last_copied_narrative = None;
                        let detail = if status.detail.trim().is_empty() { "OS clipboard unavailable" } else { status.detail.as_str() };
                        state.narrative_copy_error = Some(format!("Could not copy narrative report to OS clipboard ({detail})."));
                    }
                    Err(err) => {
                        state.narrative_copied = false;
                        state.last_copied_narrative = None;
                        state.narrative_copy_error = Some(format!("Failed to copy narrative report to OS clipboard: {err}"));
                    }
                }
            }
            if let Some(copy_err) = state.narrative_copy_error.as_deref() {
                form.ui.add_space(4.0);
                let err_resp = form.ui.label(egui::RichText::new(copy_err).color(tokens.error).size(tokens.metrics.font_ui_section_pt));
                form.record_if_visible(
                    &err_resp,
                    crate::egui_shell::FrameInspectEntryInput::new("power.copy_narrative.error", "status", copy_err).value(Some(json!(copy_err))),
                );
            }
        }
        PowerResultsSubTab::PowerCurve => {
            render_power_curve_plot(&mut form, res, &app.locale_preset, state);
        }
        PowerResultsSubTab::SensitivityMatrix => {
            render_sensitivity_matrix_table(&mut form, pw, res, &app.locale_preset, intents);
        }
        PowerResultsSubTab::DesignAnalysis => {
            render_retrodesign_tab(&mut form, app, pw, res, state, intents);
        }
    }
}

fn render_power_curve_plot(form: &mut FormCtx<'_>, res: &PowerAnalysisResult, preset: &crate::i18n::LocalePreset, state: &mut PowerStudioEguiState) {
    let tokens = form.tokens;
    form.section_title_with_tooltip(
        tr(tokens.locale, "pw.results.curve_title"),
        "Visualizes how statistical power scales with sample size; hover points to inspect exact N and power pairs.",
    );
    let w = form.ui.available_width().clamp_or_lo(200.0, 560.0);
    let h = 210.0_f32;
    let (rect, resp) = form.ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    form.ui.painter().rect_filled(rect, CornerRadius::same(6), tokens.panel_bg);
    form.ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, tokens.border), StrokeKind::Inside);

    let plot = Rect::from_min_max(Pos2::new(rect.left() + 38.0, rect.top() + 14.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 24.0));
    form.ui.painter().line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0, tokens.text_muted));
    form.ui.painter().line_segment([plot.left_top(), plot.left_bottom()], Stroke::new(1.0, tokens.text_muted));

    let min_n = res.power_curve.first().map_or(2.0, |p| p.n).max(1.0);
    let max_n = res.power_curve.last().map_or((res.n_per_group as f64 * 2.0).max(20.0), |p| p.n).max(min_n + 1.0);
    let to_screen = |n: f64, pwr: f64| -> Pos2 {
        let fx = ((n - min_n) / (max_n - min_n)).clamp_or_lo(0.0, 1.0) as f32;
        let fy = pwr.clamp_or_lo(0.0, 1.0) as f32;
        Pos2::new(plot.left() + fx * plot.width(), plot.bottom() - fy * plot.height())
    };

    // Target power horizontal threshold
    if let Some(tp) = res.target_power {
        let y_tp = plot.bottom() - (tp.clamp_or_lo(0.0, 1.0) as f32) * plot.height();
        form.ui.painter().line_segment([Pos2::new(plot.left(), y_tp), Pos2::new(plot.right(), y_tp)], Stroke::new(1.0, tokens.accent));
    }

    // Power curve polyline
    if res.power_curve.len() >= 2 {
        let pts: Vec<Pos2> = res.power_curve.iter().map(|pt| to_screen(pt.n, pt.power)).collect();
        form.ui.painter().add(egui::Shape::line(pts, Stroke::new(2.2, tokens.accent)));
    }

    // Solved (n_per_group, achieved_power) focal dot
    let solved_pt = to_screen(res.n_per_group as f64, res.achieved_power);
    form.ui.painter().circle_filled(solved_pt, 4.5, tokens.accent);

    // Interactive pointer crosshair hover
    let solved_pwr = crate::grid_view::localize_decimal_str(format!("{:.1}", res.achieved_power * 100.0), preset);
    let mut hover_desc = format!("Solved: N = {}, Power = {solved_pwr}%", res.n_per_group);
    if let Some(pos) = resp.hover_pos().filter(|p| plot.contains(*p)) {
        let frac = ((pos.x - plot.left()) / plot.width().max(1.0)).clamp_or_lo(0.0, 1.0);
        let n_hover = min_n + f64::from(frac) * (max_n - min_n);
        let nearest = res.power_curve.iter().min_by(|a, b| (a.n - n_hover).abs().total_cmp(&(b.n - n_hover).abs()));
        if let Some(pt) = nearest {
            let hp = to_screen(pt.n, pt.power);
            state.hover_n = Some(pt.n.round().max(1.0) as u32);
            form.ui.painter().line_segment([Pos2::new(hp.x, plot.top()), Pos2::new(hp.x, plot.bottom())], Stroke::new(1.0, tokens.border));
            form.ui.painter().circle_filled(hp, 4.0, tokens.accent);
            let pt_pwr = crate::grid_view::localize_decimal_str(format!("{:.1}", pt.power * 100.0), preset);
            hover_desc = format!("N = {:.0}, Power = {pt_pwr}%", pt.n);
        }
    }

    form.ui.painter().text(
        Pos2::new(plot.right(), plot.top() + 2.0),
        Align2::RIGHT_TOP,
        &hover_desc,
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_strong,
    );
    form.ui.painter().text(
        Pos2::new(plot.left(), plot.bottom() + 4.0),
        Align2::LEFT_TOP,
        format!("N={min_n:.0}"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
    );
    form.ui.painter().text(
        Pos2::new(plot.right(), plot.bottom() + 4.0),
        Align2::RIGHT_TOP,
        format!("N={max_n:.0}"),
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        tokens.text_muted,
    );

    let ak_label = format!("{}: {hover_desc}", tr(tokens.locale, "pw.results.curve_title"));
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Image, true, ak_label.clone()));
    form.record_if_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new("power.curve_hover", "image", &hover_desc)
            .value(Some(json!({ "hover_n": state.hover_n, "sensitivity_len": res.sensitivity_table.len() }))),
    );
}

fn render_sensitivity_matrix_table(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    res: &PowerAnalysisResult,
    preset: &crate::i18n::LocalePreset,
    intents: &mut PendingUiIntents,
) {
    let tokens = form.tokens;
    let en = ControlEnablement::enabled();
    let heading = tr(tokens.locale, "pw.section.sensitivity");
    form.section_title_with_tooltip(
        heading,
        "Explore how required sample size or power shifts across a range of plausible effect sizes or dropout rates.",
    );
    let num_font = super::super::fonts::aligned_numeral_font_id(form.ui.ctx(), tokens);
    let hdr_font = super::super::fonts::section_heading_font_id(form.ui.ctx(), tokens);
    let col_gap = tokens.metrics.space_md;
    let row_h = tokens.metrics.min_hit_target_pt;
    let col_widths = [64.0_f32, 64.0, 72.0, 72.0, 84.0];
    let headers = ["α", "Power", "N/group", "Total N", "Select"];
    let row_count = res.sensitivity_table.len() + 1;

    form.ui.scope_builder(
        egui::UiBuilder::new().id_salt("power_sensitivity_grid").accessibility_role(egui::accesskit::Role::Grid).accessibility_label(heading),
        |grid_ui| {
            let grid_id = grid_ui.unique_id();
            grid_ui.ctx().accesskit_node_builder(grid_id, |node| {
                node.set_row_count(row_count);
                node.set_column_count(headers.len());
            });

            grid_ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt("power_sensitivity_hdr_row")
                    .accessibility_role(egui::accesskit::Role::Row)
                    .accessibility_parent(grid_id),
                |row_ui| {
                    row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| node.set_row_index(0));
                    row_ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = col_gap;
                        for (col_i, (&hdr, &col_w)) in headers.iter().zip(col_widths.iter()).enumerate() {
                            let layout = if col_i < 4 {
                                egui::Layout::right_to_left(egui::Align::Center)
                            } else {
                                egui::Layout::left_to_right(egui::Align::Center)
                            };
                            let r = ui
                                .allocate_ui_with_layout(egui::vec2(col_w, row_h), layout, |cui| {
                                    cui.label(egui::RichText::new(hdr).font(hdr_font.clone()).color(tokens.text_strong))
                                })
                                .inner;
                            r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, hdr.to_owned()));
                            ui.ctx().accesskit_node_builder(r.id, |node| {
                                node.set_row_index(0);
                                node.set_column_index(col_i);
                            });
                        }
                    });
                },
            );

            for (idx, cell) in res.sensitivity_table.iter().enumerate() {
                let stripe_bg = if idx % 2 == 1 { tokens.surface_recessed } else { egui::Color32::TRANSPARENT };
                let alpha_txt = crate::grid_view::localize_decimal_str(format!("{:.3}", cell.alpha), preset);
                let pwr_txt = format!("{:.0}%", cell.target_power * 100.0);
                let n_grp_txt = cell.sample_size.to_string();
                let total_n_txt = cell.total_n.to_string();
                let active = (pw.alpha - cell.alpha).abs() < 1e-4 && (pw.target_power - cell.target_power).abs() < 1e-3;
                grid_ui.scope_builder(
                    egui::UiBuilder::new()
                        .id_salt(("power_sensitivity_row", idx))
                        .accessibility_role(egui::accesskit::Role::Row)
                        .accessibility_parent(grid_id),
                    |row_ui| {
                        row_ui.ctx().accesskit_node_builder(row_ui.unique_id(), |node| node.set_row_index(idx + 1));
                        egui::Frame::NONE.fill(stripe_bg).show(row_ui, |row_ui| {
                            row_ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = col_gap;
                                for (col_i, (txt, &col_w)) in
                                    [alpha_txt, pwr_txt, n_grp_txt, total_n_txt].into_iter().zip(col_widths.iter()).enumerate()
                                {
                                    let acc = txt.clone();
                                    let r = ui
                                        .allocate_ui_with_layout(egui::vec2(col_w, row_h), egui::Layout::right_to_left(egui::Align::Center), |cui| {
                                            cui.label(egui::RichText::new(&txt).font(num_font.clone()).color(tokens.text_primary))
                                        })
                                        .inner;
                                    r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Cell, true, acc.clone()));
                                    ui.ctx().accesskit_node_builder(r.id, |node| {
                                        node.set_row_index(idx + 1);
                                        node.set_column_index(col_i);
                                    });
                                }
                                ui.allocate_ui_with_layout(
                                    egui::vec2(col_widths[4], row_h),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |cui| {
                                        let mut cell_form = FormCtx::modal(cui, tokens, form.meta);
                                        if cell_form.modal_seg_btn(&format!("power.sensitivity.row.{idx}"), "Apply", active, &en) {
                                            edit_power_state(pw, intents, |next| {
                                                next.alpha = cell.alpha;
                                                next.target_power = cell.target_power;
                                            });
                                        }
                                    },
                                );
                            });
                        });
                    },
                );
            }
        },
    );
}

/// Format the human-readable methods paragraph for the active power calculation result.
#[must_use]
pub fn build_narrative_paragraph(pw: &PowerWizardState, res: &PowerAnalysisResult) -> String {
    build_narrative_paragraph_with_preset(pw, res, &crate::i18n::LocalePreset::default())
}

/// Format the human-readable methods paragraph for the active power calculation result using `preset`.
#[must_use]
pub fn build_narrative_paragraph_with_preset(pw: &PowerWizardState, res: &PowerAnalysisResult, preset: &crate::i18n::LocalePreset) -> String {
    let tail = if pw.two_tailed { "two-tailed" } else { "one-tailed" };
    let power_lbl = res.planned_power_label();
    let loc = |raw: String| crate::grid_view::localize_decimal_str(raw, preset);
    let alpha_s = loc(format!("{:.3}", res.alpha));
    let target_s = loc(format!("{:.1}", pw.target_power * 100.0));
    let eff_s = loc(format!("{:.3}", res.effect_size));
    let achieved_s = loc(format!("{:.1}", res.achieved_power * 100.0));
    let crit_s = loc(format!("{:.3}", res.critical_value));
    let n_desc = match res.n_group2 {
        Some(n2) if n2 != res.n_per_group => format!("{} in group 1 and {n2} in group 2 (total N = {})", res.n_per_group, res.total_n),
        _ => format!("{} per group (total N = {})", res.n_per_group, res.total_n),
    };
    match pw.solve_target {
        PowerSolveTarget::SampleSize => format!(
            "For a {} {} test at α = {alpha_s} targeting {target_s}% statistical power with standardized effect {} = {eff_s}, a required sample size of {n_desc} gives {achieved_s}% power ({}; critical threshold = {crit_s}). {}",
            tail,
            res.family.label(),
            pw.family.default_effect_label(),
            power_lbl,
            POWER_PLANNING_ONLY_NOTE,
        ),
        PowerSolveTarget::Power => format!(
            "For a {} {} test at α = {alpha_s} with a fixed sample size of {n_desc} and standardized effect {} = {eff_s}, the planned statistical power ({}) is {achieved_s}% (critical threshold = {crit_s}). {}",
            tail,
            res.family.label(),
            pw.family.default_effect_label(),
            power_lbl,
            POWER_PLANNING_ONLY_NOTE,
        ),
        PowerSolveTarget::DetectableEffect => format!(
            "For a {} {} test at α = {alpha_s} targeting {target_s}% power with {n_desc}, the minimum detectable standardized effect is {} = {eff_s} (critical threshold = {crit_s}). {}",
            tail,
            res.family.label(),
            pw.family.default_effect_label(),
            POWER_PLANNING_ONLY_NOTE,
        ),
    }
}
