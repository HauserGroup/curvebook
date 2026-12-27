//! Shared trimmed-mean percentage input and Yuen / shift-function robust controls (`R26.13`, `R26.14`, `R26.19`).

use std::collections::BTreeMap;

use curvebook_doc::{AnalysisKind, AnalysisSpec, PairedTrimmedEstimand, SheetId, TwoGroupMethod, TwoGroupSpec};
use egui::Id;

use crate::UiApp;
use crate::i18n::{LocalePreset, tr};

use crate::egui_shell::PendingUiIntents;
use crate::egui_shell::form_ctx::{FormCtx, NumericBounds, NumericFieldSpec, RadioItem, edit_analysis_draft};

use super::StatsModalsEguiState;

/// Widget ID and error key for the Two-Group Yuen trimming percentage input.
pub(super) const TWO_GROUP_TRIM_ERR_KEY: &str = "edit.tg.trim_percent";

/// Context for rendering a localized per-tail trimming percentage input (`[0%, 50%)`).
pub(in crate::egui_shell) struct TrimPercentFieldCtx<'a> {
    pub(in crate::egui_shell) widget_id: &'a str,
    pub(in crate::egui_shell) draft_salt: &'a str,
    pub(in crate::egui_shell) spec_id: &'a str,
    pub(in crate::egui_shell) source_id: &'a str,
    pub(in crate::egui_shell) open_generation: u64,
    pub(in crate::egui_shell) trim_proportion: f64,
    pub(in crate::egui_shell) locale: &'a str,
    pub(in crate::egui_shell) locale_preset: &'a LocalePreset,
}

/// Render a localized per-tail trimming percentage input (`0% <= trim < 50%`) and return the
/// updated `trim_proportion` in `[0.0, 0.5)` whenever the user commits a valid edit.
pub(in crate::egui_shell) fn render_trim_percent_input(
    form: &mut FormCtx<'_>,
    ctx: TrimPercentFieldCtx<'_>,
    errors: &mut BTreeMap<String, String>,
) -> Option<f64> {
    let draft_id = Id::unique((ctx.draft_salt, ctx.spec_id, ctx.source_id, ctx.open_generation));
    let current_pct = if ctx.trim_proportion.is_finite() { ((ctx.trim_proportion * 100.0) * 1e6).round() / 1e6 } else { f64::NAN };
    let label = tr(ctx.locale, "stats.trimmed.percent_label");
    let err_msg = tr(ctx.locale, "stats.trimmed.percent_err");
    let hint = tr(ctx.locale, "stats.trimmed.percent_hint");

    let mut updated = None;
    form.horizontal_wrapped(|row| {
        if let Some(parsed_pct) = row.f64_input(
            NumericFieldSpec {
                widget_id: ctx.widget_id,
                error_key: ctx.widget_id,
                draft_id,
                label,
                width_pt: 72.0,
                bounds: NumericBounds::HalfOpenRange(0.0, 50.0),
                invalid_message: err_msg.into(),
            },
            current_pct,
            ctx.locale_preset,
            errors,
        ) {
            updated = Some(parsed_pct / 100.0);
        }
        row.ui.label(egui::RichText::new(hint).small().color(row.tokens.text_muted));
    });

    if (!ctx.trim_proportion.is_finite() || !(0.0..0.5).contains(&ctx.trim_proportion)) && !errors.contains_key(ctx.widget_id) {
        errors.insert(ctx.widget_id.to_owned(), err_msg.to_owned());
    }
    if let Some(err) = errors.get(ctx.widget_id) {
        let err_wid = format!("{}.error", ctx.widget_id);
        form.inline_field_error(&err_wid, err);
    }
    updated
}

/// Render Yuen / Paired Yuen trimming % + paired estimand selector, or the Doksum shift-function
/// deciles / simultaneous bootstrap guidance note in `two_group.rs`.
pub(super) fn render_yuen_and_shift_controls(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    t: &TwoGroupSpec,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    if matches!(t.method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT) {
        form.ui.add_space(form.tokens.metrics.space_xs);
        let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
        if let Some(next_prop) = render_trim_percent_input(
            form,
            TrimPercentFieldCtx {
                widget_id: TWO_GROUP_TRIM_ERR_KEY,
                draft_salt: "edit_tg_trim_pct",
                spec_id: spec.id.as_str(),
                source_id: sid,
                open_generation: state.open_generation,
                trim_proportion: t.trim_proportion,
                locale,
                locale_preset: &app.locale_preset,
            },
            &mut state.numeric_field_errors,
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::TwoGroupComparison(tg) = kind {
                    tg.trim_proportion = next_prop;
                }
            });
        }
        if t.method == TwoGroupMethod::PairedYuenT {
            form.ui.add_space(form.tokens.metrics.space_xs);
            form.section_title_with_tooltip(tr(locale, "stats.trimmed.paired_estimand_heading"), tr(locale, "stats.trimmed.paired_estimand_tooltip"));
            if let Some(estimand) = form.radio_grid(
                [
                    RadioItem::new(
                        "edit.tg.paired_estimand.within_pair",
                        tr(locale, "stats.trimmed.estimand_within_pair"),
                        PairedTrimmedEstimand::WithinPairDifferences,
                    ),
                    RadioItem::new(
                        "edit.tg.paired_estimand.marginal",
                        tr(locale, "stats.trimmed.estimand_marginal"),
                        PairedTrimmedEstimand::MarginalTrimmedMeans,
                    ),
                ],
                |&cand| t.paired_trimmed_estimand == cand,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::TwoGroupComparison(tg) = kind {
                        tg.paired_trimmed_estimand = estimand;
                    }
                });
            }
        }
    } else {
        state.numeric_field_errors.remove(TWO_GROUP_TRIM_ERR_KEY);
    }

    if t.method == TwoGroupMethod::ShiftFunction {
        form.ui.add_space(form.tokens.metrics.space_xs);
        let note = tr(locale, "stats.trimmed.shift_note");
        let resp = form.ui.add(egui::Label::new(egui::RichText::new(note).small().color(form.tokens.text_muted)).wrap());
        form.record_visible(&resp, crate::egui_shell::FrameInspectEntryInput::new("edit.tg.shift_function.note", "label", note));
    }
}
