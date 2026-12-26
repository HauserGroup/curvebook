//! Read-only side-by-side Sensitivity Comparison modal (`R26.12`, `SP5.4`).
//!
//! Displays the baseline analysis alongside narrow, explicit perturbation branches
//! (with vs. without excluded points, parametric vs. rank-based with explicit different-estimand
//! labelling, and nonlinear regression weighting / robust Cauchy error models) without mutating
//! the project document.

use curvebook_doc::{format_significant_digits, format_with_decimal_places, se_decimal_places};
use curvebook_engine::{
    SensitivityBranch, SensitivityBranchStatus, SensitivityCi, SensitivityCiBound, SensitivityComparisonReport, SensitivityFailureKind,
    SensitivityHeadlineSummary, SensitivityPerturbationKind, classify_sensitivity_failure_reason, format_sensitivity_report_plain_text,
    humanize_sensitivity_failure_reason,
};
use curvebook_math::format_exact_float;
use egui::{Color32, CornerRadius, FontId, Margin, RichText, Stroke, Ui};
use serde_json::json;

use crate::UiApp;
use crate::i18n::{LocalePreset, tr, tr_or_fallback};
use crate::inspect::ZLayer;

use super::super::ui_kit::{StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, status_badge};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use super::about_cite::{modal_card_frame, secondary_text_color};
use super::helpers::{AppBtn, AppBtnRole, TrailingModalFooterSpec, app_button, render_trailing_modal_footer};

/// Persistent transient state for the read-only `Sensitivity Comparison` modal.
#[derive(Debug, Clone, PartialEq)]
pub struct SensitivityComparisonModalState {
    pub report: SensitivityComparisonReport,
    pub copied_summary: bool,
}

#[derive(Debug, Clone, Copy)]
struct LocaleNumFmt<'a> {
    locale: &'a str,
    dec_sep: char,
}

impl<'a> LocaleNumFmt<'a> {
    fn for_app(app: &UiApp, locale: &'a str) -> Self {
        let dec_sep = if app.locale_preset.locale.eq_ignore_ascii_case(locale) {
            app.locale_preset.decimal_separator
        } else {
            LocalePreset::for_locale(locale).decimal_separator
        };
        Self { locale, dec_sep }
    }

    fn apply_sep(self, text: String) -> String {
        if self.dec_sep == '.' { text } else { text.replace('.', &self.dec_sep.to_string()) }
    }

    fn unavailable(self) -> &'a str {
        tr_or_fallback(self.locale, "results.ci.unavailable", "Unavailable")
    }

    fn unbounded(self) -> &'a str {
        tr_or_fallback(self.locale, "results.ci.unbounded", "unbounded")
    }

    fn scalar(self, v: f64) -> String {
        if !v.is_finite() {
            return self.unavailable().to_owned();
        }
        let exact = format_exact_float(v);
        let raw = if v.fract() == 0.0 && v.abs() < 1e12 {
            exact
        } else {
            let clean = if v == 0.0 { 0.0 } else { v };
            if clean != 0.0 && (clean.abs() < 1e-4 || clean.abs() >= 1e7) {
                if exact.len() <= 11 { exact } else { format!("{clean:.4e}") }
            } else if exact.len() <= 9 {
                exact
            } else {
                format!("{clean:.4}")
            }
        };
        self.apply_sep(raw)
    }

    /// Format an estimate or CI bound matching the ResultSheet's `SP1.6` uncertainty-driven
    /// precision (`output_significant_digits` -> `se_decimals` -> fallback scalar) and active
    /// locale decimal separator (`I6.10`).
    fn rounded(self, v: f64, sig_figs: Option<u8>, se_decimals: Option<usize>) -> String {
        if !v.is_finite() {
            return self.unavailable().to_owned();
        }
        let raw = if let Some(d) = sig_figs {
            format_significant_digits(v, d)
        } else if let Some(d) = se_decimals {
            let display_val = if d <= 10 && v.abs() < 1e-12 { 0.0 } else { v };
            format_with_decimal_places(display_val, d)
        } else {
            return self.scalar(v);
        };
        self.apply_sep(raw)
    }

    fn opt_scalar(self, v: Option<f64>) -> String {
        v.map_or_else(|| String::from("\u{2014}"), |val| self.scalar(val))
    }

    fn ci_bound(self, bound: SensitivityCiBound, sig_figs: Option<u8>, se_decimals: Option<usize>) -> String {
        match bound {
            SensitivityCiBound::Finite(v) if v.is_finite() => self.rounded(v, sig_figs, se_decimals),
            SensitivityCiBound::Finite(_) | SensitivityCiBound::Unavailable => self.unavailable().to_owned(),
            SensitivityCiBound::Open => self.unbounded().to_owned(),
        }
    }

    fn ci(self, ci: Option<SensitivityCi>, sig_figs: Option<u8>, se_decimals: Option<usize>) -> String {
        match ci {
            Some(c) => {
                if matches!(c.lower, SensitivityCiBound::Unavailable) && matches!(c.upper, SensitivityCiBound::Unavailable) {
                    return self.unavailable().to_owned();
                }
                let lo = self.ci_bound(c.lower, sig_figs, se_decimals);
                let hi = self.ci_bound(c.upper, sig_figs, se_decimals);
                let sep = if self.dec_sep == ',' { "; " } else { ", " };
                format!("[{lo}{sep}{hi}]")
            }
            None => String::from("\u{2014}"),
        }
    }

    fn est_with_ci_compact(self, est: f64, ci: Option<SensitivityCi>, pct: &str, sig_figs: Option<u8>, se_decimals: Option<usize>) -> String {
        let est_str = self.rounded(est, sig_figs, se_decimals);
        let unavail = self.unavailable();
        match ci {
            Some(c) => {
                let ci_str = self.ci(Some(c), sig_figs, se_decimals);
                if ci_str == unavail { format!("{est_str} ({pct}% CI {unavail})") } else { format!("{est_str} ({pct}% CI {ci_str})") }
            }
            None => format!("{est_str} ({pct}% CI {unavail})"),
        }
    }

    fn p_value(self, hl: Option<&SensitivityHeadlineSummary>) -> String {
        let Some(h) = hl else {
            return String::from("\u{2014}");
        };
        if let Some(fmt) = &h.p_value_formatted {
            return self.apply_sep(fmt.clone());
        }
        h.p_value.map_or_else(|| String::from("\u{2014}"), |p| self.apply_sep(format!("{p:.4}")))
    }
}

fn localized_branch_label(locale: &str, report: &SensitivityComparisonReport, branch: &SensitivityBranch) -> String {
    if branch.id == "include_excluded" {
        return tr(locale, "dialog.sensitivity.branch.include_excluded").replace("{n}", &report.excluded_count.to_string());
    }
    let key = format!("dialog.sensitivity.branch.{}", branch.id);
    tr_or_fallback(locale, &key, &branch.label).to_owned()
}

fn localized_branch_note(locale: &str, report: &SensitivityComparisonReport, branch: &SensitivityBranch) -> String {
    match branch.perturbation {
        SensitivityPerturbationKind::IncludeExcludedPoints => {
            tr(locale, "dialog.sensitivity.note.include_excluded").replace("{n}", &report.excluded_count.to_string())
        }
        SensitivityPerturbationKind::ParametricVsRankBased => {
            if locale.starts_with("en") {
                branch.estimand_note.clone()
            } else {
                tr(locale, "dialog.sensitivity.note.different_estimand").to_owned()
            }
        }
        SensitivityPerturbationKind::NonlinearWeightingOrRobust => {
            let key = format!("dialog.sensitivity.note.{}", branch.id);
            tr_or_fallback(locale, &key, &branch.estimand_note).to_owned()
        }
    }
}

fn localized_footer_notes(locale: &str, report: &SensitivityComparisonReport) -> Vec<String> {
    let mut out = Vec::with_capacity(report.notes.len());
    let has_nonlinear = report.branches.iter().any(|b| b.perturbation == SensitivityPerturbationKind::NonlinearWeightingOrRobust);
    if has_nonlinear {
        out.push(tr(locale, "dialog.sensitivity.footer.aicc_withheld").to_owned());
    }
    out.push(tr(locale, "dialog.sensitivity.footer.readonly").to_owned());
    out
}

/// Rewrite low-level engine/stats error messages into localized scientist-facing prose using
/// `curvebook_engine`'s canonical classifier (`I6.8`, `I7.3`, `DP1`).
fn humanize_branch_failure_reason(locale: &str, raw_reason: &str) -> String {
    match classify_sensitivity_failure_reason(raw_reason) {
        SensitivityFailureKind::PositiveValuesRequired => tr(locale, "dialog.sensitivity.err.positive_required").to_owned(),
        SensitivityFailureKind::ZeroVariance => tr(locale, "dialog.sensitivity.err.zero_variance").to_owned(),
        SensitivityFailureKind::Other => humanize_sensitivity_failure_reason(raw_reason),
    }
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

fn render_live_status_badge_with_meta(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    tone: StatusBadgeTone,
) {
    let resp = status_badge(ui, tokens, StatusBadgeSpec::new(label, tone));
    let a11y_label = label.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_live(egui::accesskit::Live::Polite);
        node.set_label(a11y_label);
    });
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id,
            role: "status",
            label,
            command_id: None,
            value: Some(json!({ "live": "polite" })),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Cell content for one column of a comparison row: either a single primary string or a muted
/// label stacked cleanly above the bold numeric value (preventing long labels from colliding or
/// truncating numeric values when comparing different estimands).
struct TableCellContent {
    caption: Option<String>,
    value: String,
}

impl TableCellContent {
    fn plain(value: impl Into<String>) -> Self {
        Self { caption: None, value: value.into() }
    }

    fn labeled(caption: impl Into<String>, value: impl Into<String>) -> Self {
        Self { caption: Some(caption.into()), value: value.into() }
    }
}

struct ComparisonTableRow {
    metric: String,
    baseline: TableCellContent,
    branch: TableCellContent,
}

/// Render a dynamic-height 3-column comparison table where each row owns its own padded `Frame`
/// zebra band. Every wrapped cell expands its row height cleanly with zero overlap, zero baseline
/// shift, and zero mid-string clipping.
fn render_comparison_table(ui: &mut Ui, tokens: &Tokens, locale: &str, card_w: f32, rows: &[ComparisonTableRow]) {
    const PAD_X_I8: i8 = 6;
    let m = tokens.metrics;
    let pad_x = f32::from(PAD_X_I8);
    let col_gap = m.space_md;
    let inner_w = (card_w - pad_x * 2.0 - col_gap * 2.0).max(180.0);
    let col0 = (inner_w * 0.34).max(96.0);
    let col1 = (inner_w * 0.33).max(96.0);
    let col2 = (inner_w - col0 - col1).max(96.0);

    let hdr_font = FontId::proportional(m.font_ui_small_pt);
    let body_pt = m.font_ui_body_pt;
    let body_lh = m.line_height_ui_body_pt;
    let small_pt = m.font_ui_small_pt;
    let small_lh = m.line_height_ui_small_pt;
    let muted = secondary_text_color(tokens);

    // Header row.
    egui::Frame::new().inner_margin(Margin::symmetric(PAD_X_I8, 3)).show(ui, |ui| {
        ui.set_width((card_w - pad_x * 2.0).max(180.0));
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = col_gap;
            for (w, text) in [
                (col0, tr(locale, "dialog.sensitivity.col_metric")),
                (col1, tr(locale, "dialog.sensitivity.baseline")),
                (col2, tr(locale, "dialog.sensitivity.col_branch")),
            ] {
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.add(egui::Label::new(RichText::new(text).font(hdr_font.clone()).strong().color(muted)).wrap());
                });
            }
        });
    });

    ui.painter().hline(ui.available_rect_before_wrap().x_range(), ui.cursor().top(), Stroke::new(m.stroke_thin_pt, tokens.divider));
    ui.add_space(m.space_xxs);

    // Data rows: each row renders inside its own auto-sizing Frame so alternating zebra bands
    // always align pixel-accurately to wrapped multi-line content.
    for (idx, row) in rows.iter().enumerate() {
        let fill = if idx % 2 == 0 { tokens.surface_recessed } else { Color32::TRANSPARENT };
        egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(3)).inner_margin(Margin::symmetric(PAD_X_I8, 3)).show(ui, |ui| {
            ui.set_width((card_w - pad_x * 2.0).max(180.0));
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = col_gap;
                ui.vertical(|ui| {
                    ui.set_width(col0);
                    ui.add(egui::Label::new(RichText::new(&row.metric).size(body_pt).line_height(Some(body_lh)).color(muted)).wrap());
                });
                for (w, cell, value_color) in [(col1, &row.baseline, tokens.text_primary), (col2, &row.branch, tokens.text_strong)] {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if let Some(cap) = &cell.caption {
                            ui.add(
                                egui::Label::new(RichText::new(cap).size(small_pt).line_height(Some(small_lh)).color(muted)).wrap().selectable(true),
                            );
                        }
                        ui.add(
                            egui::Label::new(RichText::new(&cell.value).size(body_pt).line_height(Some(body_lh)).color(value_color))
                                .wrap()
                                .selectable(true),
                        );
                    });
                }
            });
        });
    }
}

fn render_baseline_card(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, fmt: LocaleNumFmt<'_>, report: &SensitivityComparisonReport) {
    let m = tokens.metrics;
    let locale = fmt.locale;
    let pct = fmt.apply_sep(format_exact_float(report.confidence_percent));
    modal_card_frame(tokens, m.space_md).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = m.space_md;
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
            SensitivityBranchStatus::Failed { reason, .. } => {
                ui.add_space(m.space_xs);
                let err_lbl = tr(locale, "results.status.failed");
                render_badge_with_meta(ui, tokens, meta, "dialog.sensitivity.baseline.failed", err_lbl, StatusBadgeTone::Error, None);
                let human = humanize_branch_failure_reason(locale, reason);
                ui.add(egui::Label::new(RichText::new(human).size(m.font_ui_small_pt).color(tokens.error)).wrap());
            }
            SensitivityBranchStatus::Ok => {
                if let Some(hl) = &report.baseline.headline {
                    ui.add_space(m.space_xs);
                    let mut summary_parts = Vec::new();
                    if let Some(est) = hl.primary_estimate {
                        let lbl = hl.primary_estimate_label.as_deref().unwrap_or("Estimate");
                        summary_parts.push(format!(
                            "{lbl}: {}",
                            fmt.est_with_ci_compact(est, hl.primary_ci, &pct, hl.output_significant_digits, hl.primary_se_decimals)
                        ));
                    }
                    if hl.p_value.is_some() || hl.p_value_formatted.is_some() {
                        let p_str = fmt.p_value(Some(hl));
                        if p_str.starts_with('<') || p_str.starts_with('>') {
                            summary_parts.push(format!("P {p_str}"));
                        } else {
                            summary_parts.push(format!("P = {p_str}"));
                        }
                    }
                    if let Some(aicc) = hl.aicc {
                        summary_parts.push(format!("AICc = {}", fmt.scalar(aicc)));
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
    fmt: LocaleNumFmt<'_>,
    report: &SensitivityComparisonReport,
    branch: &SensitivityBranch,
) {
    let m = tokens.metrics;
    let locale = fmt.locale;
    let pct = fmt.apply_sep(format_exact_float(report.confidence_percent));
    modal_card_frame(tokens, m.space_md).show(ui, |ui| {
        let card_w = ui.available_width().max(240.0);
        ui.set_width(card_w);

        // Card header: Localized branch label + explicit Same/Different Estimand badge (`SP5.4`, `R26.12`).
        let title_text = localized_branch_label(locale, report, branch);
        let note_text = localized_branch_note(locale, report, branch);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = m.space_md;
            ui.label(RichText::new(&title_text).size(m.font_ui_body_pt).strong().color(tokens.text_strong));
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
                Some(json!({
                    "same_estimand": branch.same_estimand,
                    "branch_id": branch.id,
                    "branch_title": title_text,
                    "note": note_text,
                })),
            );
        });

        ui.add_space(m.space_xs);
        ui.add(
            egui::Label::new(
                RichText::new(&note_text).size(m.font_ui_small_pt).line_height(Some(m.line_height_ui_small_pt)).color(secondary_text_color(tokens)),
            )
            .wrap(),
        );
        ui.add_space(m.space_xs);

        match &branch.status {
            SensitivityBranchStatus::Failed { reason, .. } => {
                let fail_wid = format!("dialog.sensitivity.branch.{}.failed", branch.id);
                let fail_lbl = tr(locale, "dialog.sensitivity.branch_failed");
                let human = humanize_branch_failure_reason(locale, reason);
                render_badge_with_meta(
                    ui,
                    tokens,
                    meta,
                    &fail_wid,
                    fail_lbl,
                    StatusBadgeTone::Error,
                    Some(json!({ "branch_id": branch.id, "reason": human })),
                );
                ui.add_space(m.space_xs);
                ui.add(
                    egui::Label::new(RichText::new(human).size(m.font_ui_body_pt).line_height(Some(m.line_height_ui_body_pt)).color(tokens.error))
                        .wrap()
                        .selectable(true),
                );
            }
            SensitivityBranchStatus::Ok => {
                let base_hl = report.baseline.headline.as_ref();
                let branch_hl = branch.headline.as_ref();
                let is_fit = base_hl.is_some_and(|h| !h.fit_parameters.is_empty()) || branch_hl.is_some_and(|h| !h.fit_parameters.is_empty());
                let rows = if is_fit {
                    build_fit_comparison_rows(fmt, base_hl, branch_hl, &pct)
                } else {
                    build_stat_comparison_rows(fmt, branch.same_estimand, base_hl, branch_hl, &pct)
                };
                render_comparison_table(ui, tokens, locale, card_w, &rows);
            }
        }
    });
}

fn format_fit_param_cell(
    fmt: LocaleNumFmt<'_>,
    param: Option<&curvebook_engine::SensitivityFitParam>,
    sig_figs: Option<u8>,
    pct: &str,
) -> TableCellContent {
    let Some(p) = param else {
        return TableCellContent::plain("\u{2014}");
    };
    let se_dec = p.se.and_then(se_decimal_places);
    match p.estimate {
        Some(est) => match p.ci {
            Some(ci) => TableCellContent::plain(fmt.est_with_ci_compact(est, Some(ci), pct, sig_figs, se_dec)),
            None => match p.status_note.as_deref() {
                Some(note) => TableCellContent::plain(format!("{} ({note})", fmt.rounded(est, sig_figs, se_dec))),
                None => TableCellContent::plain(fmt.rounded(est, sig_figs, se_dec)),
            },
        },
        None => TableCellContent::plain(p.status_note.clone().unwrap_or_else(|| fmt.unavailable().to_owned())),
    }
}

fn format_aicc_cell(fmt: LocaleNumFmt<'_>, hl: Option<&SensitivityHeadlineSummary>) -> String {
    let Some(h) = hl else {
        return String::from("\u{2014}");
    };
    if let Some(v) = h.aicc {
        fmt.scalar(v)
    } else if let Some(note) = &h.aicc_note {
        note.clone()
    } else {
        String::from("\u{2014}")
    }
}

fn build_fit_comparison_rows(
    fmt: LocaleNumFmt<'_>,
    base_hl: Option<&SensitivityHeadlineSummary>,
    branch_hl: Option<&SensitivityHeadlineSummary>,
    pct: &str,
) -> Vec<ComparisonTableRow> {
    let locale = fmt.locale;
    let base_sig = base_hl.and_then(|h| h.output_significant_digits);
    let branch_sig = branch_hl.and_then(|h| h.output_significant_digits);
    let mut rows = Vec::new();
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
    for name in param_names {
        let base_p = base_hl.and_then(|h| h.fit_parameters.iter().find(|p| p.name == name));
        let branch_p = branch_hl.and_then(|h| h.fit_parameters.iter().find(|p| p.name == name));
        rows.push(ComparisonTableRow {
            metric: name,
            baseline: format_fit_param_cell(fmt, base_p, base_sig, pct),
            branch: format_fit_param_cell(fmt, branch_p, branch_sig, pct),
        });
    }

    let base_aicc = format_aicc_cell(fmt, base_hl);
    let branch_aicc = format_aicc_cell(fmt, branch_hl);
    if base_aicc != "\u{2014}" || branch_aicc != "\u{2014}" {
        rows.push(ComparisonTableRow {
            metric: String::from("AICc"),
            baseline: TableCellContent::plain(base_aicc),
            branch: TableCellContent::plain(branch_aicc),
        });
    }

    let base_res = base_hl.and_then(|h| h.residual_scale.map(|v| (h.residual_scale_label.as_deref().unwrap_or("Sy.x"), v)));
    let branch_res = branch_hl.and_then(|h| h.residual_scale.map(|v| (h.residual_scale_label.as_deref().unwrap_or("Sy.x"), v)));
    if base_res.is_some() || branch_res.is_some() {
        let baseline = base_res.map_or_else(|| TableCellContent::plain("\u{2014}"), |(l, v)| TableCellContent::labeled(l, fmt.scalar(v)));
        let branch = branch_res.map_or_else(|| TableCellContent::plain("\u{2014}"), |(l, v)| TableCellContent::labeled(l, fmt.scalar(v)));
        rows.push(ComparisonTableRow { metric: tr(locale, "dialog.sensitivity.row_residual_scale").to_owned(), baseline, branch });
    }

    let base_r2 = base_hl.and_then(|h| h.r_squared);
    let branch_r2 = branch_hl.and_then(|h| h.r_squared);
    if base_r2.is_some() || branch_r2.is_some() {
        rows.push(ComparisonTableRow {
            metric: String::from("R\u{00b2}"),
            baseline: TableCellContent::plain(fmt.opt_scalar(base_r2)),
            branch: TableCellContent::plain(fmt.opt_scalar(branch_r2)),
        });
    }

    let base_n = base_hl.and_then(|h| h.n_analyzed);
    let branch_n = branch_hl.and_then(|h| h.n_analyzed);
    if base_n != branch_n {
        rows.push(ComparisonTableRow {
            metric: tr(locale, "dialog.sensitivity.row_points_analyzed").to_owned(),
            baseline: TableCellContent::plain(base_n.map_or_else(|| String::from("\u{2014}"), |n| n.to_string())),
            branch: TableCellContent::plain(branch_n.map_or_else(|| String::from("\u{2014}"), |n| n.to_string())),
        });
    }
    rows
}

fn build_stat_comparison_rows(
    fmt: LocaleNumFmt<'_>,
    same_estimand: bool,
    base_hl: Option<&SensitivityHeadlineSummary>,
    branch_hl: Option<&SensitivityHeadlineSummary>,
    pct: &str,
) -> Vec<ComparisonTableRow> {
    let locale = fmt.locale;
    let base_sig = base_hl.and_then(|h| h.output_significant_digits);
    let branch_sig = branch_hl.and_then(|h| h.output_significant_digits);
    let base_se_dec = base_hl.and_then(|h| h.primary_se_decimals);
    let branch_se_dec = branch_hl.and_then(|h| h.primary_se_decimals);

    let mut rows = Vec::new();
    let base_est = base_hl.and_then(|h| h.primary_estimate);
    let branch_est = branch_hl.and_then(|h| h.primary_estimate);
    if base_est.is_some() || branch_est.is_some() {
        if same_estimand {
            let metric = base_hl
                .and_then(|h| h.primary_estimate_label.as_deref())
                .or_else(|| branch_hl.and_then(|h| h.primary_estimate_label.as_deref()))
                .unwrap_or_else(|| tr(locale, "dialog.sensitivity.row_primary_estimate"));
            rows.push(ComparisonTableRow {
                metric: metric.to_owned(),
                baseline: TableCellContent::plain(base_est.map_or_else(|| String::from("\u{2014}"), |v| fmt.rounded(v, base_sig, base_se_dec))),
                branch: TableCellContent::plain(branch_est.map_or_else(|| String::from("\u{2014}"), |v| fmt.rounded(v, branch_sig, branch_se_dec))),
            });
        } else {
            let baseline = match (base_hl.and_then(|h| h.primary_estimate_label.as_deref()), base_est) {
                (Some(lbl), Some(v)) => TableCellContent::labeled(lbl, fmt.rounded(v, base_sig, base_se_dec)),
                (None, Some(v)) => TableCellContent::plain(fmt.rounded(v, base_sig, base_se_dec)),
                _ => TableCellContent::plain("\u{2014}"),
            };
            let branch = match (branch_hl.and_then(|h| h.primary_estimate_label.as_deref()), branch_est) {
                (Some(lbl), Some(v)) => TableCellContent::labeled(lbl, fmt.rounded(v, branch_sig, branch_se_dec)),
                (None, Some(v)) => TableCellContent::plain(fmt.rounded(v, branch_sig, branch_se_dec)),
                _ => TableCellContent::plain("\u{2014}"),
            };
            rows.push(ComparisonTableRow { metric: tr(locale, "dialog.sensitivity.row_primary_estimate").to_owned(), baseline, branch });
        }
    }

    let base_ci = base_hl.and_then(|h| h.primary_ci);
    let branch_ci = branch_hl.and_then(|h| h.primary_ci);
    if base_ci.is_some() || branch_ci.is_some() {
        rows.push(ComparisonTableRow {
            metric: format!("{pct}% CI"),
            baseline: TableCellContent::plain(fmt.ci(base_ci, base_sig, base_se_dec)),
            branch: TableCellContent::plain(fmt.ci(branch_ci, branch_sig, branch_se_dec)),
        });
    }

    if base_hl.is_some_and(|h| h.p_value.is_some() || h.p_value_formatted.is_some())
        || branch_hl.is_some_and(|h| h.p_value.is_some() || h.p_value_formatted.is_some())
    {
        rows.push(ComparisonTableRow {
            metric: tr(locale, "dialog.sensitivity.row_p_value").to_owned(),
            baseline: TableCellContent::plain(fmt.p_value(base_hl)),
            branch: TableCellContent::plain(fmt.p_value(branch_hl)),
        });
    }

    let base_es = base_hl.and_then(|h| h.effect_size.map(|v| (h.effect_size_label.as_deref().unwrap_or("Effect size"), v)));
    let branch_es = branch_hl.and_then(|h| h.effect_size.map(|v| (h.effect_size_label.as_deref().unwrap_or("Effect size"), v)));
    if base_es.is_some() || branch_es.is_some() {
        let same_lbl = base_es.map(|(l, _)| l) == branch_es.map(|(l, _)| l);
        if same_lbl && let Some((lbl, _)) = base_es {
            rows.push(ComparisonTableRow {
                metric: lbl.to_owned(),
                baseline: TableCellContent::plain(fmt.opt_scalar(base_es.map(|(_, v)| v))),
                branch: TableCellContent::plain(fmt.opt_scalar(branch_es.map(|(_, v)| v))),
            });
        } else {
            let baseline = base_es.map_or_else(|| TableCellContent::plain("\u{2014}"), |(l, v)| TableCellContent::labeled(l, fmt.scalar(v)));
            let branch = branch_es.map_or_else(|| TableCellContent::plain("\u{2014}"), |(l, v)| TableCellContent::labeled(l, fmt.scalar(v)));
            rows.push(ComparisonTableRow { metric: tr(locale, "dialog.sensitivity.row_effect_size").to_owned(), baseline, branch });
        }
    }

    let base_stat = base_hl.and_then(|h| h.test_statistic.map(|v| (h.test_statistic_label.as_deref().unwrap_or("Statistic"), v)));
    let branch_stat = branch_hl.and_then(|h| h.test_statistic.map(|v| (h.test_statistic_label.as_deref().unwrap_or("Statistic"), v)));
    if base_stat.is_some() || branch_stat.is_some() {
        let baseline =
            base_stat.map_or_else(|| TableCellContent::plain("\u{2014}"), |(l, v)| TableCellContent::plain(format!("{l} = {}", fmt.scalar(v))));
        let branch =
            branch_stat.map_or_else(|| TableCellContent::plain("\u{2014}"), |(l, v)| TableCellContent::plain(format!("{l} = {}", fmt.scalar(v))));
        rows.push(ComparisonTableRow { metric: tr(locale, "dialog.sensitivity.row_test_stat").to_owned(), baseline, branch });
    }

    let base_n = base_hl.and_then(|h| h.n_analyzed);
    let branch_n = branch_hl.and_then(|h| h.n_analyzed);
    if base_n != branch_n {
        rows.push(ComparisonTableRow {
            metric: tr(locale, "dialog.sensitivity.row_n_analyzed").to_owned(),
            baseline: TableCellContent::plain(base_n.map_or_else(|| String::from("\u{2014}"), |n| n.to_string())),
            branch: TableCellContent::plain(branch_n.map_or_else(|| String::from("\u{2014}"), |n| n.to_string())),
        });
    }
    rows
}

/// Render the scrollable body of the Sensitivity Comparison modal.
pub(super) fn render_sensitivity_comparison_body(
    ui: &mut Ui,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    state: &SensitivityComparisonModalState,
) {
    let m = tokens.metrics;
    let fmt = LocaleNumFmt::for_app(app, locale);
    let report = &state.report;
    let pct = fmt.apply_sep(format_exact_float(report.confidence_percent));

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
    ui.add_space(m.space_xs);

    render_baseline_card(ui, tokens, meta, fmt, report);
    ui.add_space(m.space_xs);

    for (idx, branch) in report.branches.iter().enumerate() {
        if idx > 0 {
            ui.add_space(m.space_xs);
        }
        render_branch_card(ui, tokens, meta, fmt, report, branch);
    }

    let footer_notes = localized_footer_notes(locale, report);
    if !footer_notes.is_empty() {
        ui.add_space(m.space_md);
        ui.painter().hline(ui.available_rect_before_wrap().x_range(), ui.cursor().top(), Stroke::new(m.stroke_thin_pt, tokens.divider));
        ui.add_space(m.space_md);
        for note in footer_notes {
            ui.add(
                egui::Label::new(
                    RichText::new(note).size(m.font_ui_small_pt).line_height(Some(m.line_height_ui_small_pt)).color(secondary_text_color(tokens)),
                )
                .wrap(),
            );
            ui.add_space(m.space_xs);
        }
    }
    ui.add_space(m.space_xs);
}

/// Render the read-only footer (`Copy Summary` + `Close`) for the Sensitivity Comparison modal.
/// The hairline divider above the footer is painted by `ModalShellSpec::footer_separator`.
pub(super) fn render_sensitivity_comparison_footer(
    ui: &mut Ui,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    body_w: f32,
    state: &mut SensitivityComparisonModalState,
) -> bool {
    let m = tokens.metrics;
    let copy_lbl = tr(locale, "dialog.sensitivity.copy_summary");
    let copied_lbl = tr(locale, "dialog.sensitivity.copied");
    let close_lbl = tr(locale, "btn.close");
    let mut close_clicked = false;
    let leading_with_copied: [&str; 2] = [copy_lbl, copied_lbl];
    let leading: &[&str] = if state.copied_summary { &leading_with_copied } else { &[copy_lbl] };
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
                ui.add_space(m.space_xs);
                render_live_status_badge_with_meta(ui, tokens, meta, "dialog.sensitivity.copied", copied_lbl, StatusBadgeTone::Provenance);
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
