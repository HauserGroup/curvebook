//! Read-only side-by-side Sensitivity Comparison modal (`R26.12`, `SP5.4`).
//!
//! Displays the baseline analysis alongside narrow, explicit perturbation branches
//! (with vs. without excluded points, parametric vs. rank-based with explicit different-estimand
//! labelling, and nonlinear regression weighting / robust Cauchy error models) without mutating
//! the project document.

use curvebook_engine::{
    SensitivityBranch, SensitivityBranchStatus, SensitivityCi, SensitivityCiBound, SensitivityComparisonReport, SensitivityHeadlineSummary,
    format_sensitivity_report_plain_text,
};
use curvebook_math::format_exact_float;
use egui::{FontId, RichText, Stroke, Ui, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::ui_kit::{self, StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, status_badge};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use super::about_cite::{modal_card_frame, secondary_text_color};
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, render_trailing_modal_footer};

/// Persistent transient state for the read-only `Sensitivity Comparison` modal.
#[derive(Debug, Clone, PartialEq)]
pub struct SensitivityComparisonModalState {
    pub report: SensitivityComparisonReport,
    pub copied_summary: bool,
}

fn format_scalar(v: f64) -> String {
    if !v.is_finite() {
        return String::from("unavailable");
    }
    let exact = format_exact_float(v);
    if v.fract() == 0.0 && v.abs() < 1e12 {
        return exact;
    }
    let clean = if v == 0.0 { 0.0 } else { v };
    if clean != 0.0 && (clean.abs() < 1e-4 || clean.abs() >= 1e7) {
        if exact.len() <= 11 { exact } else { format!("{clean:.4e}") }
    } else if exact.len() <= 9 {
        exact
    } else {
        format!("{clean:.4}")
    }
}

fn format_bound_compact(bound: SensitivityCiBound) -> String {
    match bound {
        SensitivityCiBound::Finite(v) if v.is_finite() => format_scalar(v),
        SensitivityCiBound::Finite(_) | SensitivityCiBound::Unavailable => String::from("unavailable"),
        SensitivityCiBound::Open => String::from("unbounded"),
    }
}

fn format_ci(ci: Option<SensitivityCi>) -> String {
    match ci {
        Some(c) => {
            let lo = format_bound_compact(c.lower);
            let hi = format_bound_compact(c.upper);
            if lo == "unavailable" && hi == "unavailable" { String::from("Unavailable") } else { format!("{lo} to {hi}") }
        }
        None => String::from("\u{2014}"),
    }
}

fn format_est_with_ci_compact(est: f64, ci: Option<SensitivityCi>, pct: &str) -> String {
    let est_str = format_scalar(est);
    match ci {
        Some(c) => {
            let ci_str = format_ci(Some(c));
            if ci_str == "Unavailable" { format!("{est_str} ({pct}% CI unavailable)") } else { format!("{est_str} ({pct}% CI {ci_str})") }
        }
        None => format!("{est_str} ({pct}% CI unavailable)"),
    }
}

fn format_p(hl: Option<&SensitivityHeadlineSummary>) -> String {
    let Some(h) = hl else {
        return String::from("\u{2014}");
    };
    if let Some(fmt) = &h.p_value_formatted {
        return fmt.clone();
    }
    h.p_value.map_or_else(|| String::from("\u{2014}"), |p| format!("{p:.4}"))
}

fn format_opt_scalar(v: Option<f64>) -> String {
    v.map_or_else(|| String::from("\u{2014}"), format_scalar)
}

fn render_badge_with_meta(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    tone: StatusBadgeTone,
    value: Option<serde_json::Value>,
) {
    let cue = match tone {
        StatusBadgeTone::Warning | StatusBadgeTone::Error => StatusBadgeCue::Dot,
        _ => StatusBadgeCue::None,
    };
    let mut spec = StatusBadgeSpec::new(label, tone);
    spec.cue = cue;
    let resp = status_badge(ui, tokens, spec);
    let a11y_label = label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y_label.clone()));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id,
            role: "status",
            label,
            command_id: None,
            value,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

fn render_left_cell(ui: &mut Ui, width: f32, text: RichText, selectable: bool) {
    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(width);
        let mut lbl = egui::Label::new(text).wrap();
        if selectable {
            lbl = lbl.selectable(true);
        }
        ui.add(lbl);
    });
}

fn render_metric_row(ui: &mut Ui, tokens: &Tokens, metric: &str, base_val: &str, branch_val: &str, col_w: (f32, f32, f32)) {
    let body_pt = tokens.metrics.font_ui_body_pt;
    let body_lh = tokens.metrics.line_height_ui_body_pt;
    render_left_cell(ui, col_w.0, RichText::new(metric).size(body_pt).line_height(Some(body_lh)).color(secondary_text_color(tokens)), false);
    render_left_cell(ui, col_w.1, RichText::new(base_val).size(body_pt).line_height(Some(body_lh)).color(tokens.text_primary), true);
    render_left_cell(ui, col_w.2, RichText::new(branch_val).size(body_pt).line_height(Some(body_lh)).color(tokens.text_strong), true);
    ui.end_row();
}

fn render_baseline_card(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, locale: &str, report: &SensitivityComparisonReport) {
    let m = tokens.metrics;
    let pct = format_exact_float(report.confidence_percent);
    modal_card_frame(tokens, m.space_sm).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = m.space_sm;
            render_badge_with_meta(
                ui,
                tokens,
                meta,
                "dialog.sensitivity.baseline.badge",
                tr(locale, "dialog.sensitivity.baseline"),
                StatusBadgeTone::Neutral,
                None,
            );
            ui.label(RichText::new(&report.baseline.method_label).size(m.font_ui_body_pt).strong().color(tokens.text_strong));
            ui.label(
                RichText::new(format!("\u{00b7}   {}: {}", tr(locale, "dialog.sensitivity.target_estimand"), report.baseline.estimand_label))
                    .size(m.font_ui_small_pt)
                    .color(secondary_text_color(tokens)),
            );
        });
        match &report.baseline.status {
            SensitivityBranchStatus::Failed { code, reason } => {
                ui.add_space(m.space_xs);
                let err_lbl = format!("{} ({code})", tr(locale, "results.status.failed"));
                render_badge_with_meta(
                    ui,
                    tokens,
                    meta,
                    "dialog.sensitivity.baseline.failed",
                    &err_lbl,
                    StatusBadgeTone::Error,
                    Some(json!({ "code": format!("{code}") })),
                );
                ui.add(egui::Label::new(RichText::new(reason).size(m.font_ui_small_pt).color(tokens.error)).wrap());
            }
            SensitivityBranchStatus::Ok => {
                if let Some(hl) = &report.baseline.headline {
                    ui.add_space(m.space_xs);
                    let mut summary_parts = Vec::new();
                    if let Some(est) = hl.primary_estimate {
                        let lbl = hl.primary_estimate_label.as_deref().unwrap_or("Estimate");
                        summary_parts.push(format!("{lbl}: {}", format_est_with_ci_compact(est, hl.primary_ci, &pct)));
                    }
                    if hl.p_value.is_some() || hl.p_value_formatted.is_some() {
                        let p_str = format_p(Some(hl));
                        if p_str.starts_with('<') || p_str.starts_with('>') {
                            summary_parts.push(format!("P {p_str}"));
                        } else {
                            summary_parts.push(format!("P = {p_str}"));
                        }
                    }
                    if let Some(aicc) = hl.aicc {
                        summary_parts.push(format!("AICc = {}", format_scalar(aicc)));
                    } else if let Some(note) = &hl.aicc_note {
                        summary_parts.push(format!("AICc: {note}"));
                    }
                    if let Some(n) = hl.n_analyzed {
                        summary_parts.push(format!("n = {n}"));
                    }
                    if !summary_parts.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(summary_parts.join("   \u{00b7}   ")).size(m.font_ui_body_pt).color(tokens.text_primary))
                                .wrap()
                                .selectable(true),
                        );
                    }
                }
            }
        }
    });
}

fn render_branch_card(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    report: &SensitivityComparisonReport,
    branch: &SensitivityBranch,
) {
    let m = tokens.metrics;
    let pct = format_exact_float(report.confidence_percent);
    modal_card_frame(tokens, m.space_sm).show(ui, |ui| {
        let card_w = ui.available_width().max(240.0);
        ui.set_width(card_w);

        // Card header: Branch label + explicit Same/Different Estimand badge (`SP5.4`, `R26.12`).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = m.space_sm;
            ui.label(RichText::new(&branch.label).size(m.font_ui_body_pt).strong().color(tokens.text_strong));
            let (badge_lbl, badge_tone) = if branch.same_estimand {
                (tr(locale, "dialog.sensitivity.same_estimand"), StatusBadgeTone::Provenance)
            } else {
                (tr(locale, "dialog.sensitivity.different_estimand"), StatusBadgeTone::Warning)
            };
            let badge_wid = format!("dialog.sensitivity.branch.{}.estimand", branch.id);
            render_badge_with_meta(
                ui,
                tokens,
                meta,
                &badge_wid,
                badge_lbl,
                badge_tone,
                Some(json!({ "same_estimand": branch.same_estimand, "branch_id": branch.id })),
            );
        });

        ui.add_space(m.space_xs);
        ui.add(
            egui::Label::new(
                RichText::new(&branch.estimand_note)
                    .size(m.font_ui_small_pt)
                    .line_height(Some(m.line_height_ui_small_pt))
                    .color(secondary_text_color(tokens)),
            )
            .wrap(),
        );
        ui.add_space(m.space_sm);

        match &branch.status {
            SensitivityBranchStatus::Failed { code, reason } => {
                let fail_wid = format!("dialog.sensitivity.branch.{}.failed", branch.id);
                let fail_lbl = format!("{} ({code})", tr(locale, "dialog.sensitivity.branch_failed"));
                render_badge_with_meta(
                    ui,
                    tokens,
                    meta,
                    &fail_wid,
                    &fail_lbl,
                    StatusBadgeTone::Error,
                    Some(json!({ "code": format!("{code}"), "branch_id": branch.id })),
                );
                ui.add_space(m.space_xs);
                ui.add(
                    egui::Label::new(RichText::new(reason).size(m.font_ui_body_pt).line_height(Some(m.line_height_ui_body_pt)).color(tokens.error))
                        .wrap()
                        .selectable(true),
                );
            }
            SensitivityBranchStatus::Ok => {
                let base_hl = report.baseline.headline.as_ref();
                let branch_hl = branch.headline.as_ref();
                let spacing = m.space_md;
                let usable_w = (card_w - spacing * 2.0 - 4.0).max(200.0);
                let col0 = (usable_w * 0.36).max(120.0);
                let col1 = (usable_w * 0.32).max(110.0);
                let col2 = (usable_w - col0 - col1).max(110.0);
                let col_w = (col0, col1, col2);

                egui::Grid::new(egui::Id::unique(("dialog.sensitivity.grid", branch.id.as_str())))
                    .num_columns(3)
                    .spacing(Vec2::new(spacing, m.space_xs))
                    .striped(true)
                    .show(ui, |ui| {
                        let hdr_font = FontId::proportional(m.font_ui_small_pt);
                        render_left_cell(
                            ui,
                            col0,
                            RichText::new(tr(locale, "dialog.sensitivity.col_metric"))
                                .font(hdr_font.clone())
                                .strong()
                                .color(secondary_text_color(tokens)),
                            false,
                        );
                        render_left_cell(
                            ui,
                            col1,
                            RichText::new(tr(locale, "dialog.sensitivity.baseline"))
                                .font(hdr_font.clone())
                                .strong()
                                .color(secondary_text_color(tokens)),
                            false,
                        );
                        render_left_cell(
                            ui,
                            col2,
                            RichText::new(tr(locale, "dialog.sensitivity.col_branch")).font(hdr_font).strong().color(secondary_text_color(tokens)),
                            false,
                        );
                        ui.end_row();

                        let is_fit = base_hl.is_some_and(|h| !h.fit_parameters.is_empty()) || branch_hl.is_some_and(|h| !h.fit_parameters.is_empty());

                        if is_fit {
                            render_fit_comparison_rows(ui, tokens, base_hl, branch_hl, &pct, col_w);
                        } else {
                            render_stat_comparison_rows(
                                ui,
                                tokens,
                                StatComparisonView { locale, same_estimand: branch.same_estimand, base_hl, branch_hl, pct: &pct, col_w },
                            );
                        }
                    });
            }
        }
    });
}

fn format_fit_param_cell(param: Option<&curvebook_engine::SensitivityFitParam>, pct: &str) -> String {
    let Some(p) = param else {
        return String::from("\u{2014}");
    };
    match p.estimate {
        Some(est) => match p.ci {
            Some(ci) => format_est_with_ci_compact(est, Some(ci), pct),
            None => match p.status_note.as_deref() {
                Some(note) => format!("{} ({note})", format_scalar(est)),
                None => format_scalar(est),
            },
        },
        None => p.status_note.clone().unwrap_or_else(|| String::from("Unavailable")),
    }
}

fn format_aicc_cell(hl: Option<&SensitivityHeadlineSummary>) -> String {
    let Some(h) = hl else {
        return String::from("\u{2014}");
    };
    if let Some(v) = h.aicc {
        format_scalar(v)
    } else if let Some(note) = &h.aicc_note {
        note.clone()
    } else {
        String::from("\u{2014}")
    }
}

fn render_fit_comparison_rows(
    ui: &mut Ui,
    tokens: &Tokens,
    base_hl: Option<&SensitivityHeadlineSummary>,
    branch_hl: Option<&SensitivityHeadlineSummary>,
    pct: &str,
    col_w: (f32, f32, f32),
) {
    let mut param_names: Vec<String> = Vec::new();
    if let Some(h) = base_hl {
        for p in &h.fit_parameters {
            if !param_names.contains(&p.name) {
                param_names.push(p.name.clone());
            }
        }
    }
    if let Some(h) = branch_hl {
        for p in &h.fit_parameters {
            if !param_names.contains(&p.name) {
                param_names.push(p.name.clone());
            }
        }
    }
    for name in &param_names {
        let base_p = base_hl.and_then(|h| h.fit_parameters.iter().find(|p| p.name == *name));
        let branch_p = branch_hl.and_then(|h| h.fit_parameters.iter().find(|p| p.name == *name));
        render_metric_row(ui, tokens, name, &format_fit_param_cell(base_p, pct), &format_fit_param_cell(branch_p, pct), col_w);
    }

    let base_aicc = format_aicc_cell(base_hl);
    let branch_aicc = format_aicc_cell(branch_hl);
    if base_aicc != "\u{2014}" || branch_aicc != "\u{2014}" {
        render_metric_row(ui, tokens, "AICc", &base_aicc, &branch_aicc, col_w);
    }

    let base_res = base_hl.and_then(|h| h.residual_scale.map(|v| (h.residual_scale_label.as_deref().unwrap_or("Sy.x"), v)));
    let branch_res = branch_hl.and_then(|h| h.residual_scale.map(|v| (h.residual_scale_label.as_deref().unwrap_or("Sy.x"), v)));
    if base_res.is_some() || branch_res.is_some() {
        let b_str = base_res.map_or_else(|| String::from("\u{2014}"), |(l, v)| format!("{l}: {}", format_scalar(v)));
        let br_str = branch_res.map_or_else(|| String::from("\u{2014}"), |(l, v)| format!("{l}: {}", format_scalar(v)));
        render_metric_row(ui, tokens, "Residual scale", &b_str, &br_str, col_w);
    }

    let base_r2 = base_hl.and_then(|h| h.r_squared);
    let branch_r2 = branch_hl.and_then(|h| h.r_squared);
    if base_r2.is_some() || branch_r2.is_some() {
        render_metric_row(ui, tokens, "R\u{00b2} (unweighted)", &format_opt_scalar(base_r2), &format_opt_scalar(branch_r2), col_w);
    }

    let base_n = base_hl.and_then(|h| h.n_analyzed);
    let branch_n = branch_hl.and_then(|h| h.n_analyzed);
    if base_n != branch_n {
        let b_n = base_n.map_or_else(|| String::from("\u{2014}"), |n| n.to_string());
        let br_n = branch_n.map_or_else(|| String::from("\u{2014}"), |n| n.to_string());
        render_metric_row(ui, tokens, "Points analyzed", &b_n, &br_n, col_w);
    }
}

struct StatComparisonView<'a> {
    locale: &'a str,
    same_estimand: bool,
    base_hl: Option<&'a SensitivityHeadlineSummary>,
    branch_hl: Option<&'a SensitivityHeadlineSummary>,
    pct: &'a str,
    col_w: (f32, f32, f32),
}

fn render_stat_comparison_rows(ui: &mut Ui, tokens: &Tokens, view: StatComparisonView<'_>) {
    let StatComparisonView { locale, same_estimand, base_hl, branch_hl, pct, col_w } = view;
    let base_est = base_hl.and_then(|h| h.primary_estimate);
    let branch_est = branch_hl.and_then(|h| h.primary_estimate);
    if base_est.is_some() || branch_est.is_some() {
        if same_estimand {
            let metric = base_hl
                .and_then(|h| h.primary_estimate_label.as_deref())
                .or_else(|| branch_hl.and_then(|h| h.primary_estimate_label.as_deref()))
                .unwrap_or("Primary estimate");
            render_metric_row(ui, tokens, metric, &format_opt_scalar(base_est), &format_opt_scalar(branch_est), col_w);
        } else {
            let b_val = match (base_hl.and_then(|h| h.primary_estimate_label.as_deref()), base_est) {
                (Some(lbl), Some(v)) => format!("{lbl}: {}", format_scalar(v)),
                (None, Some(v)) => format_scalar(v),
                _ => String::from("\u{2014}"),
            };
            let br_val = match (branch_hl.and_then(|h| h.primary_estimate_label.as_deref()), branch_est) {
                (Some(lbl), Some(v)) => format!("{lbl}: {}", format_scalar(v)),
                (None, Some(v)) => format_scalar(v),
                _ => String::from("\u{2014}"),
            };
            render_metric_row(ui, tokens, tr(locale, "dialog.sensitivity.row_primary_estimate"), &b_val, &br_val, col_w);
        }
    }

    let base_ci = base_hl.and_then(|h| h.primary_ci);
    let branch_ci = branch_hl.and_then(|h| h.primary_ci);
    if base_ci.is_some() || branch_ci.is_some() {
        let ci_hdr = format!("{pct}% CI");
        render_metric_row(ui, tokens, &ci_hdr, &format_ci(base_ci), &format_ci(branch_ci), col_w);
    }

    if base_hl.is_some_and(|h| h.p_value.is_some() || h.p_value_formatted.is_some())
        || branch_hl.is_some_and(|h| h.p_value.is_some() || h.p_value_formatted.is_some())
    {
        render_metric_row(ui, tokens, "P value", &format_p(base_hl), &format_p(branch_hl), col_w);
    }

    let base_es = base_hl.and_then(|h| h.effect_size.map(|v| (h.effect_size_label.as_deref().unwrap_or("Effect size"), v)));
    let branch_es = branch_hl.and_then(|h| h.effect_size.map(|v| (h.effect_size_label.as_deref().unwrap_or("Effect size"), v)));
    if base_es.is_some() || branch_es.is_some() {
        let same_lbl = base_es.map(|(l, _)| l) == branch_es.map(|(l, _)| l);
        if same_lbl && let Some((lbl, _)) = base_es {
            render_metric_row(ui, tokens, lbl, &format_opt_scalar(base_es.map(|(_, v)| v)), &format_opt_scalar(branch_es.map(|(_, v)| v)), col_w);
        } else {
            let b_str = base_es.map_or_else(|| String::from("\u{2014}"), |(l, v)| format!("{l}: {}", format_scalar(v)));
            let br_str = branch_es.map_or_else(|| String::from("\u{2014}"), |(l, v)| format!("{l}: {}", format_scalar(v)));
            render_metric_row(ui, tokens, tr(locale, "dialog.sensitivity.row_effect_size"), &b_str, &br_str, col_w);
        }
    }

    let base_stat = base_hl.and_then(|h| h.test_statistic.map(|v| (h.test_statistic_label.as_deref().unwrap_or("Statistic"), v)));
    let branch_stat = branch_hl.and_then(|h| h.test_statistic.map(|v| (h.test_statistic_label.as_deref().unwrap_or("Statistic"), v)));
    if base_stat.is_some() || branch_stat.is_some() {
        let b_str = base_stat.map_or_else(|| String::from("\u{2014}"), |(l, v)| format!("{l} = {}", format_scalar(v)));
        let br_str = branch_stat.map_or_else(|| String::from("\u{2014}"), |(l, v)| format!("{l} = {}", format_scalar(v)));
        render_metric_row(ui, tokens, tr(locale, "dialog.sensitivity.row_test_stat"), &b_str, &br_str, col_w);
    }

    let base_n = base_hl.and_then(|h| h.n_analyzed);
    let branch_n = branch_hl.and_then(|h| h.n_analyzed);
    if base_n != branch_n {
        let b_n = base_n.map_or_else(|| String::from("\u{2014}"), |n| n.to_string());
        let br_n = branch_n.map_or_else(|| String::from("\u{2014}"), |n| n.to_string());
        render_metric_row(ui, tokens, tr(locale, "dialog.sensitivity.row_n_analyzed"), &b_n, &br_n, col_w);
    }
}

/// Render the scrollable body of the Sensitivity Comparison modal.
pub(super) fn render_sensitivity_comparison_body(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    state: &SensitivityComparisonModalState,
) {
    let m = tokens.metrics;
    let report = &state.report;
    let pct = format_exact_float(report.confidence_percent);

    // Context subtitle strip.
    let mut ctx_parts =
        vec![report.result_title.clone(), format!("{}: {}", tr(locale, "dialog.sensitivity.source"), report.source_title), format!("{pct}% CI")];
    if report.excluded_count > 0 {
        ctx_parts.push(format!("{} {}", report.excluded_count, tr(locale, "dialog.sensitivity.excluded_suffix")));
    }
    ui.add(egui::Label::new(RichText::new(ctx_parts.join("   \u{00b7}   ")).size(m.font_ui_small_pt).strong().color(tokens.text_primary)).wrap());
    ui.add_space(m.space_xs);
    ui.add(
        egui::Label::new(
            RichText::new(tr(locale, "dialog.sensitivity.subtitle"))
                .size(m.font_ui_small_pt)
                .line_height(Some(m.line_height_ui_small_pt))
                .color(secondary_text_color(tokens)),
        )
        .wrap(),
    );
    ui.add_space(m.space_sm);

    render_baseline_card(ui, tokens, meta, locale, report);
    ui.add_space(m.space_sm);

    for (idx, branch) in report.branches.iter().enumerate() {
        if idx > 0 {
            ui.add_space(m.space_sm);
        }
        render_branch_card(ui, tokens, meta, locale, report, branch);
    }

    if !report.notes.is_empty() {
        ui.add_space(m.space_md);
        ui.painter().hline(ui.available_rect_before_wrap().x_range(), ui.cursor().top(), Stroke::new(m.stroke_thin_pt, tokens.divider));
        ui.add_space(m.space_sm);
        for note in &report.notes {
            ui.add(
                egui::Label::new(
                    RichText::new(note).size(m.font_ui_small_pt).line_height(Some(m.line_height_ui_small_pt)).color(secondary_text_color(tokens)),
                )
                .wrap(),
            );
            ui.add_space(m.space_xs);
        }
    }
}

/// Render the read-only footer (`Copy Summary` + `Close`) for the Sensitivity Comparison modal.
pub(super) fn render_sensitivity_comparison_footer(
    ui: &mut Ui,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    body_w: f32,
    state: &mut SensitivityComparisonModalState,
) -> bool {
    let copy_lbl = tr(locale, "dialog.sensitivity.copy_summary");
    let close_lbl = tr(locale, "btn.close");
    let mut close_clicked = false;
    ui.add_space(tokens.metrics.space_sm);
    let leading: &[&str] = &[copy_lbl];
    let trailing: &[&str] = &[close_lbl];
    let mut footer_ctx = (state, &mut close_clicked);
    render_trailing_modal_footer(
        ui,
        meta,
        TrailingModalFooterSpec { body_w, leading_labels: leading, trailing_labels: trailing, tokens },
        &mut footer_ctx,
        |ui, meta, (st, _)| {
            if app_button(
                ui,
                meta,
                AppBtn {
                    widget_id: "dialog.sensitivity.copy",
                    label: copy_lbl,
                    command_id: None,
                    selected: false,
                    enabled: true,
                    disabled_reason: None,
                    role: AppBtnRole::FooterSecondary,
                },
                tokens,
            )
            .clicked()
            {
                let summary = format_sensitivity_report_plain_text(&st.report);
                if !app.is_human_path_only() {
                    ui.ctx().copy_text(summary);
                }
                st.copied_summary = true;
            }
            if st.copied_summary {
                ui.add_space(tokens.metrics.space_xs);
                ui_kit::status_badge(ui, tokens, StatusBadgeSpec::new(tr(locale, "dialog.sensitivity.copied"), StatusBadgeTone::Provenance));
            }
        },
        |ui, meta, (_, close_ref)| {
            if app_button(
                ui,
                meta,
                AppBtn {
                    widget_id: "modal.close",
                    label: close_lbl,
                    command_id: None,
                    selected: true,
                    enabled: true,
                    disabled_reason: None,
                    role: AppBtnRole::Primary,
                },
                tokens,
            )
            .clicked()
            {
                **close_ref = true;
            }
        },
    );
    close_clicked
}
