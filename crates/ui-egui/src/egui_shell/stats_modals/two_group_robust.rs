//! Shared trimmed-mean percentage input and Yuen / shift-function robust controls (`R26.13`, `R26.14`, `R26.19`).

use std::collections::BTreeMap;

use curvebook_doc::{AnalysisKind, AnalysisSpec, MultiplicityMethod, PairedTrimmedEstimand, SheetId, TwoGroupMethod, TwoGroupSpec};
use egui::Id;

use crate::UiApp;
use crate::i18n::{LocalePreset, tr};

use crate::egui_shell::PendingUiIntents;
use crate::egui_shell::form_ctx::{CheckItem, FormCtx, NumericBounds, NumericFieldSpec, RadioItem, edit_analysis_draft};

use super::StatsModalsEguiState;

/// Widget ID and error key for the Two-Group Yuen trimming percentage input.
pub(super) const TWO_GROUP_TRIM_ERR_KEY: &str = "edit.tg.trim_percent";
/// Widget ID and error key for the Brunner–Munzel permutation count input.
pub(super) const TWO_GROUP_BM_COUNT_ERR_KEY: &str = "edit.tg.bm_permutation_count";
/// Widget ID and error key for the Brunner–Munzel permutation seed input.
pub(super) const TWO_GROUP_BM_SEED_ERR_KEY: &str = "edit.tg.bm_permutation_seed";

const BM_MIN_PERMS: u32 = curvebook_stats::two_group::BRUNNER_MUNZEL_MIN_PERMUTATIONS;
const BM_MAX_PERMS: u32 = curvebook_stats::two_group::BRUNNER_MUNZEL_MAX_PERMUTATIONS;
const BM_DEFAULT_PERMS: u32 = 10_000;

pub(super) fn alternative_selector_labels(
    method: TwoGroupMethod,
    direction: curvebook_doc::DifferenceDirection,
) -> (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str) {
    let swapped = matches!(direction, curvebook_doc::DifferenceDirection::SecondMinusFirst);
    match method {
        TwoGroupMethod::BrunnerMunzel => (
            "edit.tg.bm_alt.two_sided",
            "Two-sided (p \u{2260} 0.5)",
            "edit.tg.bm_alt.greater",
            if swapped { "Greater (A > B)" } else { "Greater (B > A)" },
            "edit.tg.bm_alt.less",
            if swapped { "Less (A < B)" } else { "Less (B < A)" },
        ),
        TwoGroupMethod::OneSampleRatioT { .. } => (
            "edit.tg.alt.two_sided",
            "Two-sided (GM \u{2260} hyp.)",
            "edit.tg.alt.greater",
            "Greater (GM > hyp.)",
            "edit.tg.alt.less",
            "Less (GM < hyp.)",
        ),
        TwoGroupMethod::OneSampleT { .. } => (
            "edit.tg.alt.two_sided",
            "Two-sided (mean \u{2260} hyp.)",
            "edit.tg.alt.greater",
            "Greater (mean > hyp.)",
            "edit.tg.alt.less",
            "Less (mean < hyp.)",
        ),
        TwoGroupMethod::OneSampleWilcoxon { .. } => (
            "edit.tg.alt.two_sided",
            "Two-sided (median \u{2260} hyp.)",
            "edit.tg.alt.greater",
            "Greater (median > hyp.)",
            "edit.tg.alt.less",
            "Less (median < hyp.)",
        ),
        _ if swapped => {
            ("edit.tg.alt.two_sided", "Two-sided (B \u{2260} A)", "edit.tg.alt.greater", "Greater (B > A)", "edit.tg.alt.less", "Less (B < A)")
        }
        _ => ("edit.tg.alt.two_sided", "Two-sided (A \u{2260} B)", "edit.tg.alt.greater", "Greater (A > B)", "edit.tg.alt.less", "Less (A < B)"),
    }
}

/// Return `true` when `method` is staged inside the collapsed "More methods" disclosure (`I5.6`).
#[must_use]
pub(super) const fn is_specialist_two_group_method(method: TwoGroupMethod) -> bool {
    !matches!(
        method,
        TwoGroupMethod::WelchT
            | TwoGroupMethod::UnpairedT
            | TwoGroupMethod::PairedT
            | TwoGroupMethod::MannWhitneyU
            | TwoGroupMethod::WilcoxonSignedRank
            | TwoGroupMethod::OneSampleT { .. }
    )
}

/// Return the display label of an active specialist two-group method for the collapsed
/// `"More methods: <choice>"` disclosure header (`I5.6`, `R36.13`).
pub(super) fn specialist_two_group_method_label(locale: &str, method: TwoGroupMethod) -> Option<&'static str> {
    match method {
        TwoGroupMethod::LognormalWelchT => Some(tr(locale, "two_group.method.lognormal_welch")),
        TwoGroupMethod::LognormalUnpairedT => Some("Lognormal t"),
        TwoGroupMethod::RatioPairedT => Some("Ratio paired t"),
        TwoGroupMethod::OneSampleRatioT { .. } => Some(tr(locale, "two_group.method.one_sample_ratio_t")),
        TwoGroupMethod::YuenT => Some("Yuen's trimmed t"),
        TwoGroupMethod::PairedYuenT => Some("Paired Yuen trimmed t"),
        TwoGroupMethod::ShiftFunction => Some("Doksum shift function (deciles)"),
        TwoGroupMethod::BrunnerMunzel => Some(tr(locale, "two_group.method.brunner_munzel")),
        TwoGroupMethod::OneSampleWilcoxon { .. } => Some("One-sample Wilcoxon"),
        TwoGroupMethod::KolmogorovSmirnov => Some("Kolmogorov\u{2013}Smirnov"),
        TwoGroupMethod::PairedSignTest => Some("Paired binomial sign"),
        TwoGroupMethod::WelchT
        | TwoGroupMethod::UnpairedT
        | TwoGroupMethod::PairedT
        | TwoGroupMethod::MannWhitneyU
        | TwoGroupMethod::WilcoxonSignedRank
        | TwoGroupMethod::OneSampleT { .. } => None,
    }
}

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

/// Return `true` when `method` is staged under the multi-column one-sample `More methods` disclosure (`I5.6`).
pub(super) const fn is_secondary_one_sample_multiplicity_method(method: MultiplicityMethod) -> bool {
    matches!(
        method,
        MultiplicityMethod::Bonferroni
            | MultiplicityMethod::Sidak
            | MultiplicityMethod::Hochberg
            | MultiplicityMethod::Hommel
            | MultiplicityMethod::BenjaminiYekutieliFdr
            | MultiplicityMethod::TwoStageBkyFdr
    )
}

/// Render the multiplicity-adjustment selector for multi-column one-sample tests (`#3.1b`, `SP8.4`, `I5.6`).
pub(super) fn render_one_sample_multiplicity_controls(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    t: &TwoGroupSpec,
    selected_col_count: usize,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    if !t.method.is_one_sample() || selected_col_count < 2 {
        return;
    }
    let m = form.tokens.metrics;
    form.ui.add_space(m.space_xs);
    form.section_title_with_tooltip(tr(locale, "two_group.multiplicity.section"), tr(locale, "two_group.multiplicity.tooltip"));
    let summary = format!("{} (m = {selected_col_count})", tr(locale, "two_group.multiplicity.hint"));
    form.ui.add(egui::Label::new(egui::RichText::new(summary).size(m.font_ui_small_pt).color(form.tokens.text_muted)).wrap());
    let cur = t.multiplicity.method;
    let apply_method = |method: MultiplicityMethod, intents: &mut PendingUiIntents| {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::TwoGroupComparison(tg) = kind {
                tg.multiplicity.method = method;
                tg.multiplicity.control_column = None;
                tg.multiplicity.selected_pairs = None;
            }
        });
    };

    let primary_items = [
        ("holm_bonferroni", tr(locale, "stat_params.post_hoc.holm_bonferroni_desc"), MultiplicityMethod::HolmBonferroni),
        ("holm_sidak", tr(locale, "stat_params.post_hoc.holm_sidak"), MultiplicityMethod::HolmSidak),
        ("bh", tr(locale, "stat_params.post_hoc.bh"), MultiplicityMethod::BenjaminiHochbergFdr),
        ("none", tr(locale, "stat_params.post_hoc.none"), MultiplicityMethod::None),
    ]
    .into_iter()
    .map(|(slug, lbl, method)| RadioItem::new(format!("edit.tg.mult.{slug}"), lbl, method));
    if let Some(method) = form.radio_two_col(primary_items, |&cand| cur == cand) {
        apply_method(method, intents);
    }

    form.ui.add_space(m.space_xs);
    let secondary_modified = usize::from(is_secondary_one_sample_multiplicity_method(cur));
    if form.modal_disclosure_with_tooltip(
        "edit.tg.mult.more_toggle",
        tr(locale, "stat_params.post_hoc.more_methods"),
        state.stat_more_post_hoc_open,
        secondary_modified,
        "Show additional FWER, step-up, and FDR multiplicity methods.",
    ) {
        state.stat_more_post_hoc_open = !state.stat_more_post_hoc_open;
    }
    if state.stat_more_post_hoc_open {
        form.ui.add_space(m.space_xs);
        let secondary_items = [
            ("bonferroni", tr(locale, "stat_params.post_hoc.bonferroni"), MultiplicityMethod::Bonferroni),
            ("sidak", tr(locale, "stat_params.post_hoc.sidak"), MultiplicityMethod::Sidak),
            ("hochberg", tr(locale, "stat_params.post_hoc.hochberg_desc"), MultiplicityMethod::Hochberg),
            ("hommel", tr(locale, "stat_params.post_hoc.hommel_desc"), MultiplicityMethod::Hommel),
            ("by", tr(locale, "stat_params.post_hoc.by"), MultiplicityMethod::BenjaminiYekutieliFdr),
            ("bky", tr(locale, "stat_params.post_hoc.bky"), MultiplicityMethod::TwoStageBkyFdr),
        ]
        .into_iter()
        .map(|(slug, lbl, method)| RadioItem::new(format!("edit.tg.mult.{slug}"), lbl, method));
        if let Some(method) = form.radio_two_col(secondary_items, |&cand| cur == cand) {
            apply_method(method, intents);
        }
    }
}

/// Render Brunner–Munzel permutation P-value toggle, count, and optional RNG seed controls.
pub(super) fn render_brunner_munzel_permutation_controls(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    t: &TwoGroupSpec,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    if t.method != TwoGroupMethod::BrunnerMunzel {
        state.numeric_field_errors.remove(TWO_GROUP_BM_COUNT_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_BM_SEED_ERR_KEY);
        return;
    }
    form.ui.add_space(4.0);
    let perm_label = tr(locale, "two_group.bm.permutation_p");
    form.check_list([CheckItem::new("edit.tg.bm_permutation_p", perm_label, t.permutation_p, ())], |()| {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::TwoGroupComparison(tg) = kind {
                tg.permutation_p = !t.permutation_p;
                if !tg.permutation_p {
                    tg.permutation_count = None;
                    tg.permutation_seed = None;
                }
            }
        });
    });
    if !t.permutation_p {
        state.numeric_field_errors.remove(TWO_GROUP_BM_COUNT_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_BM_SEED_ERR_KEY);
        return;
    }
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    let count_key = Id::unique(("edit_tg_bm_perm_count", spec.id.as_str(), sid, state.open_generation));
    let seed_key = Id::unique(("edit_tg_bm_perm_seed", spec.id.as_str(), sid, state.open_generation));
    let cur_count = t.permutation_count.unwrap_or(BM_DEFAULT_PERMS);
    let count_label = tr(locale, "two_group.bm.permutation_count");
    let seed_label = tr(locale, "two_group.bm.permutation_seed");

    form.horizontal_wrapped(|row| {
        if let Some(parsed) = row.u32_input(
            crate::egui_shell::form_ctx::U32InputSpec {
                widget_id: TWO_GROUP_BM_COUNT_ERR_KEY,
                error_key: TWO_GROUP_BM_COUNT_ERR_KEY,
                draft_id: count_key,
                label: count_label,
                width_pt: 76.0,
                current_value: cur_count,
                min: BM_MIN_PERMS,
                max: BM_MAX_PERMS,
                invalid_message: tr(locale, "two_group.bm.permutation_count_err"),
            },
            &mut state.numeric_field_errors,
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::TwoGroupComparison(tg) = kind {
                    tg.permutation_count = Some(parsed);
                }
            });
        }

        row.ui.add_space(8.0);
        if let Some(new_seed) = row.optional_u64_input(
            crate::egui_shell::form_ctx::OptionalU64Spec {
                widget_id: TWO_GROUP_BM_SEED_ERR_KEY,
                error_key: TWO_GROUP_BM_SEED_ERR_KEY,
                draft_id: seed_key,
                label: seed_label,
                width_pt: 88.0,
                current_value: t.permutation_seed,
                invalid_message: tr(locale, "two_group.bm.permutation_seed_err"),
            },
            &mut state.numeric_field_errors,
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::TwoGroupComparison(tg) = kind {
                    tg.permutation_seed = new_seed;
                }
            });
        }
    });

    for (err_key, wid) in
        [(TWO_GROUP_BM_COUNT_ERR_KEY, "edit.tg.bm_permutation_count.error"), (TWO_GROUP_BM_SEED_ERR_KEY, "edit.tg.bm_permutation_seed.error")]
    {
        if let Some(err) = state.numeric_field_errors.get(err_key) {
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&err_resp, crate::egui_shell::FrameInspectEntryInput::new(wid, "alert", err));
        }
    }
}
