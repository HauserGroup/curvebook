//! Dialog footer button enablement and per-widget evaluators (`R1`–`R10`).

use curvebook_doc::{
    AnalysisKind, ContingencySpec, MultiplicityMethod, ProjectDocument, RepeatedMeasuresDesign, SheetId, SurvivalAnalysisSpec, TwoGroupMethod,
};

use super::{
    ControlEnablement, is_reml_mixed_effects_active, r_km_trend_test, r_power_retrodesign_family, r1_paired_or_matched_allowed_for_selection,
    r1_repeated_measures_tab, r1_sphericity_or_reml_control, r1b_post_hoc_option_enabled, r1b_sphericity_correction, r2_assume_gaussian_allowed,
    r2_one_way_lognormal_allowed, r2_one_way_lognormal_allowed_for_method, r2_post_hoc_option_enabled, r2_trimmed_or_robust_raw_allowed,
    r2_two_group_lognormal_allowed, r3_control_column_picker, r4_row_t_lognormal_mode, r4_two_group_bayes_factor, r4_two_group_diagnostics,
    r4_two_group_graph_differences, r4_two_group_nonparametric_options, r4_two_group_paired_yuen_estimand, r4_two_group_trim_controls,
    r4_two_group_welch_correction, r5_contingency_2x2_effect_sizes, r5_contingency_cochran_armitage_trend, r6_contingency_ci_selector,
    r7_correlation_heatmap_toggle, r8_subcolumn_aggregation, r9_pvalue_precision_spinner, r10_pcr_outcome_column, source_table_shape,
    survival_group_count,
};
use crate::dialogs_canvas::{ActiveDialog, AnalyzeDialogState, CanvasDialogState, EditAnalysisParametersState};
use crate::power_wizard::PowerWizardStage;

fn dialog_supports_action(active: &ActiveDialog, norm: &str) -> bool {
    match active {
        ActiveDialog::None => true,
        ActiveDialog::PowerAndSampleSize => matches!(norm, "ok" | "create" | "next" | "back"),
        ActiveDialog::EditAnalysisParameters { .. }
        | ActiveDialog::ChangeGraphType { .. }
        | ActiveDialog::PairwiseComparisons { .. }
        | ActiveDialog::FormatEmbeddedTable { .. }
        | ActiveDialog::FormatImage { .. } => matches!(norm, "ok" | "apply"),
        ActiveDialog::ConvertArchetype { .. } => matches!(norm, "ok" | "preview"),
        _ => norm == "ok",
    }
}

/// Evaluate dialog footer buttons (`ok`, `apply`, `cancel`, `back`, `next`, `create`, `preview`)
/// for `ui.inspect` and dialog action validation.
#[must_use]
pub fn evaluate_dialog_button<P>(dialogs: &CanvasDialogState<P>, doc: &ProjectDocument, action: &str) -> Option<ControlEnablement> {
    let norm = action.trim().to_ascii_lowercase();
    match norm.as_str() {
        "cancel" => return Some(ControlEnablement::enabled()),
        "ok" | "apply" | "create" | "next" | "back" | "preview" => {}
        _ => return None,
    }
    if !dialog_supports_action(&dialogs.active_dialog, &norm) {
        return None;
    }

    Some(match &dialogs.active_dialog {
        ActiveDialog::None => ControlEnablement::disabled("No modal dialog is currently open."),
        ActiveDialog::PowerAndSampleSize => evaluate_power_button(dialogs, &norm),
        ActiveDialog::FormatSelectedPoints { graph_sheet_id } => evaluate_format_points_button(dialogs, doc, graph_sheet_id, &norm),
        ActiveDialog::AnalyzeSheet { .. } => evaluate_analyze_button(&dialogs.analyze, &norm),
        ActiveDialog::EditAnalysisParameters { result_sheet_id } => evaluate_edit_params_button(&dialogs.edit_params, doc, result_sheet_id, &norm),
        ActiveDialog::ChangeDataAnalyzed { .. } => {
            if dialogs.change_data.selected_target_id.is_some() {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled("Select a compatible upstream data table before confirming.")
            }
        }
        ActiveDialog::DuplicateAnalysisPrompt { .. } => ControlEnablement::enabled(),
        ActiveDialog::InsertModelEquation { .. } => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.insert_model_equation.result_sheet_id.is_none() {
                ControlEnablement::disabled("Select an upstream linear, nonlinear, or GLM result sheet first.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::RandomizeGroups => {
            if matches!(norm.as_str(), "ok" | "apply")
                && !crate::dialogs_canvas::RandomizeGroupsDialogState::is_valid_seed(dialogs.randomize_groups.seed)
            {
                ControlEnablement::disabled("Seed must be a whole number from 1 to 9007199254740991.")
            } else if matches!(norm.as_str(), "ok" | "apply") && dialogs.randomize_groups.commit_intent().is_none() {
                ControlEnablement::disabled("Specify at least one group arm and subject count >= 1.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::RandomSampleRows { .. } => {
            if matches!(norm.as_str(), "ok" | "apply")
                && !crate::dialogs_canvas::RandomizeGroupsDialogState::is_valid_seed(dialogs.random_sample_rows.seed)
            {
                ControlEnablement::disabled("Seed must be a whole number from 1 to 9007199254740991.")
            } else if matches!(norm.as_str(), "ok" | "apply") && dialogs.random_sample_rows.commit_intent().is_none() {
                ControlEnablement::disabled("Select a valid source table and positive sample size.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::SimulateDistributions => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.simulate_distributions.commit_intent().is_none() {
                ControlEnablement::disabled("Specify at least one simulated column and n_rows >= 1.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::PairwiseComparisons { .. } => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.pairwise.cld_enabled && dialogs.pairwise.selected_result_sheet_id.is_none() {
                ControlEnablement::disabled("Select a source ResultSheet with pairwise comparisons before enabling Compact Letter Display.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::ApplyPipeline { .. } => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.apply_pipeline.commit_intent().is_none() {
                ControlEnablement::disabled(
                    "Select a donor table with a live pipeline, at least one compatible target table, and at least one option to apply.",
                )
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::ApplyStyleFrom { .. } => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.apply_style.commit_intent().is_none() {
                ControlEnablement::disabled("Select a donor graph and at least one target graph.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::ChangeGraphType { .. }
        | ActiveDialog::BubblePlotInspector { .. }
        | ActiveDialog::PageLayoutComposer { .. }
        | ActiveDialog::ExportFigure { .. }
        | ActiveDialog::ConvertArchetype { .. }
        | ActiveDialog::ImportReshape
        | ActiveDialog::ImportDataPreview
        | ActiveDialog::ExcludeWithReason { .. }
        | ActiveDialog::ConstantHookPicker { .. }
        | ActiveDialog::Print { .. }
        | ActiveDialog::CommandPalette
        | ActiveDialog::Checkpoints
        | ActiveDialog::About
        | ActiveDialog::Cite
        | ActiveDialog::ImportWarnings
        | ActiveDialog::ImportProjectMode { .. }
        | ActiveDialog::CsvExportOptions(_)
        | ActiveDialog::ExportAllTablesExistingFiles { .. }
        | ActiveDialog::PzfxExportConfirm { .. }
        | ActiveDialog::ArchiveExportConfirm { .. } => ControlEnablement::enabled(),
        ActiveDialog::ExportPptx => {
            evaluate_confirm_dialog_button(dialogs.export_pptx.can_export(doc), &norm, "Select at least one graph or layout to export.")
        }
        ActiveDialog::ExportDocx => evaluate_confirm_dialog_button(
            dialogs.export_docx.can_export(doc),
            &norm,
            "Select at least one figure, result table, or methods report to export.",
        ),
        ActiveDialog::CreateGraph { .. } => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.create_graph.commit_intent().is_none() {
                ControlEnablement::disabled("Select a source data table first.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::EqualizeScaling { .. } => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.equalize_scaling.commit_intent().is_none() {
                ControlEnablement::disabled("This layout has no live graph panels to equalize.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::FormatEmbeddedTable { .. } => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.format_embedded_table.commit_intent(doc).is_none() {
                ControlEnablement::disabled("Target embedded table annotation or panel no longer exists.")
            } else {
                ControlEnablement::enabled()
            }
        }
        ActiveDialog::FormatImage { .. } => {
            if matches!(norm.as_str(), "ok" | "apply") && dialogs.format_image.commit_intent().is_none() {
                ControlEnablement::disabled("Target embedded image no longer exists.")
            } else {
                ControlEnablement::enabled()
            }
        }
    })
}

fn evaluate_confirm_dialog_button(can_commit: bool, action: &str, disabled_reason: &'static str) -> ControlEnablement {
    if matches!(action, "ok" | "apply") && !can_commit { ControlEnablement::disabled(disabled_reason) } else { ControlEnablement::enabled() }
}

fn evaluate_power_button<P>(dialogs: &CanvasDialogState<P>, button: &str) -> ControlEnablement {
    let pw = &dialogs.power_wizard;
    match button {
        "back" => {
            if pw.stage == PowerWizardStage::ExperimentDesign {
                ControlEnablement::disabled("Already on Stage 1 (Experiment Design).")
            } else {
                ControlEnablement::enabled()
            }
        }
        "next" => {
            if pw.stage == PowerWizardStage::Results {
                ControlEnablement::disabled("Already on the final Stage 4 (Results).")
            } else if let Err(reason) = pw.can_advance() {
                ControlEnablement::disabled(reason)
            } else {
                ControlEnablement::enabled()
            }
        }
        "create" | "ok" => {
            if let Some(prompt) = pw.awaiting_effect_prompt() {
                ControlEnablement::disabled(prompt)
            } else if pw.stage != PowerWizardStage::Results {
                ControlEnablement::disabled("Complete stages 1-3 and advance to Stage 4 Results before creating output sheets.")
            } else if let Some(ref err) = pw.validation_error {
                ControlEnablement::disabled(err.clone())
            } else if pw.result.is_none() {
                ControlEnablement::disabled("Power calculation has no valid solved result.")
            } else {
                ControlEnablement::enabled()
            }
        }
        _ => ControlEnablement::enabled(),
    }
}

fn evaluate_format_points_button<P>(dialogs: &CanvasDialogState<P>, doc: &ProjectDocument, graph_id: &SheetId, button: &str) -> ControlEnablement {
    evaluate_format_points_button_with_fallback(dialogs, doc, graph_id, button, false)
}

/// Evaluate `FormatSelectedPoints` dialog buttons with an explicit fallback-target flag.
#[must_use]
pub fn evaluate_format_points_button_with_fallback<P>(
    dialogs: &CanvasDialogState<P>,
    doc: &ProjectDocument,
    graph_id: &SheetId,
    button: &str,
    has_brushed_fallback: bool,
) -> ControlEnablement {
    if button != "ok" {
        return ControlEnablement::enabled();
    }
    if doc.graph_sheet(graph_id).is_none() {
        return ControlEnablement::disabled("Target graph sheet does not exist.");
    }
    let fp = &dialogs.format_points;
    if fp.selected_points.is_empty() && !has_brushed_fallback {
        return ControlEnablement::disabled("Select at least one data point before applying point formatting.");
    }
    let has_override = fp.had_existing_overrides
        || fp.clear_overrides
        || fp.show_row_labels
        || fp.color.is_some()
        || fp.fill_color.is_some()
        || fp.symbol.is_some()
        || fp.size_pt.is_some()
        || fp.border_width_pt.is_some()
        || fp.fill_mode.is_some()
        || fp.hidden.is_some();
    if !has_override {
        return ControlEnablement::disabled("Specify at least one visual override (color, shape, size, border, or row labels) or Clear.");
    }
    ControlEnablement::enabled()
}

fn evaluate_analyze_button(analyze: &AnalyzeDialogState, button: &str) -> ControlEnablement {
    if !matches!(button, "ok" | "apply") {
        return ControlEnablement::enabled();
    }
    if analyze.selected_entry_id.is_none() {
        return ControlEnablement::disabled("Choose an analysis from the catalog before running.");
    }
    if analyze.selected_entry_id.as_deref() == Some("stats.pcr")
        && let Some(outcome_col) = analyze.mv_corr.pcr_outcome_column
    {
        let gate = r10_pcr_outcome_column(outcome_col, &analyze.selected_data_sets);
        if !gate.enabled {
            return gate;
        }
    }
    if let Some(err) = analyze.validation_error() {
        return ControlEnablement::disabled(err);
    }
    ControlEnablement::enabled()
}

pub(super) fn edit_params_shape<P>(dialogs: &CanvasDialogState<P>, doc: &ProjectDocument, result_sheet_id: &SheetId) -> (usize, usize, usize) {
    let target = doc
        .result_sheet(result_sheet_id)
        .map_or_else(|| dialogs.edit_params.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()), |_| Some(result_sheet_id));
    source_table_shape(doc, target)
}

pub(super) fn evaluate_edit_params_button(
    edit: &EditAnalysisParametersState,
    doc: &ProjectDocument,
    result_sheet_id: &SheetId,
    button: &str,
) -> ControlEnablement {
    if !matches!(button, "ok" | "apply") {
        return ControlEnablement::enabled();
    }
    let Some(spec) = edit.draft.as_ref() else {
        return ControlEnablement::disabled("No active analysis specification loaded.");
    };
    if edit.pending_create && button == "apply" {
        return ControlEnablement::disabled("Apply is only available after the analysis sheet has been created.");
    }
    let shape_id = doc.result_sheet(result_sheet_id).map_or(spec.source_sheet_id.as_ref(), |_| Some(result_sheet_id));
    let (rows, cols, _max_sub) = source_table_shape(doc, shape_id);
    let is_pre_summarized = spec
        .source_sheet_id
        .as_ref()
        .and_then(|src| doc.data_sheet(src))
        .is_some_and(|ds| ds.archetype.primary_subcolumn_mode().is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized));
    if let AnalysisKind::TwoGroupComparison(two) = &spec.kind {
        if let TwoGroupMethod::OneSampleRatioT { hypothetical } = two.method
            && (!hypothetical.is_finite() || hypothetical <= 0.0)
        {
            return ControlEnablement::disabled("Hypothetical geometric mean must be strictly greater than 0.");
        }
        if let Some(ref eq) = two.equivalence {
            if !curvebook_stats::two_group::two_group_method_supports_tost(two.method) {
                return ControlEnablement::disabled("TOST equivalence testing is only available for Student, Welch, Paired, and One-sample t-tests.");
            }
            if !eq.lower.is_finite() || !eq.upper.is_finite() || eq.lower >= eq.upper {
                return ControlEnablement::disabled("TOST equivalence bounds must be finite with Lower < Upper.");
            }
        }
        if let Some(boot) = two.bootstrap_ci {
            if !curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(two.method) {
                return ControlEnablement::disabled("Bootstrap confidence intervals are only available for two-group comparisons.");
            }
            if let Some(disabled) = validate_bootstrap_ci(boot, is_pre_summarized) {
                return disabled;
            }
        }
        if let Some(bf) = two.bayes_factor {
            let gate = r4_two_group_bayes_factor(two.method);
            if !gate.enabled {
                return gate;
            }
            if !bf.prior_scale_r.is_finite() || bf.prior_scale_r <= 0.0 {
                return ControlEnablement::disabled("JZS prior scale r must be a finite number strictly greater than 0.");
            }
        }
        if matches!(two.method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT)
            && (!two.trim_proportion.is_finite() || !(0.0..0.5).contains(&two.trim_proportion))
        {
            return ControlEnablement::disabled("Trimming per tail must be >= 0% and strictly less than 50%.");
        }
    }
    if let AnalysisKind::OneWayAnova(anova) = &spec.kind
        && anova.method == curvebook_doc::OneWayMethod::TrimmedMeansAnova
        && (!anova.trim_proportion.is_finite() || !(0.0..0.5).contains(&anova.trim_proportion))
    {
        return ControlEnablement::disabled("Trimming per tail must be >= 0% and strictly less than 50%.");
    }
    if let AnalysisKind::DescriptiveStats(desc) = &spec.kind
        && !desc.normality_only
    {
        if desc.visible_metrics.trimmed_mean && (!desc.trim_proportion.is_finite() || !(0.0..0.5).contains(&desc.trim_proportion)) {
            return ControlEnablement::disabled("Trimming per tail must be >= 0% and strictly less than 50%.");
        }
        if let Some(boot) = desc.bootstrap_ci
            && let Some(disabled) = validate_bootstrap_ci(boot, is_pre_summarized)
        {
            return disabled;
        }
    }
    if let AnalysisKind::Contingency(cont) = &spec.kind {
        if cont.method == curvebook_doc::ContingencyMethod::CochranArmitageTrend {
            let trend = r5_contingency_cochran_armitage_trend(rows, cols);
            if !trend.enabled {
                return trend;
            }
        }
        if (cont.compute_odds_and_risk_ratios || cont.compute_sensitivity_specificity) && !(rows == 2 && cols == 2) {
            return r5_contingency_2x2_effect_sizes(rows, cols);
        }
    }
    if let AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { compute_rmst: true, rmst_horizon, .. }) = &spec.kind {
        let saved_had_default_rmst = doc.result_sheet(&spec.id).is_some_and(|existing| {
            matches!(
                &existing.analysis.kind,
                AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { compute_rmst: true, rmst_horizon: None, .. })
            )
        });
        match rmst_horizon {
            Some(tau) if tau.is_finite() && *tau > 0.0 => {}
            None if saved_had_default_rmst => {}
            _ => {
                return ControlEnablement::disabled("RMST requires a finite positive time horizon (tau > 0).");
            }
        }
    }
    if let Some(err) = edit.dunnett_control_error(doc) {
        return ControlEnablement::disabled(err);
    }
    ControlEnablement::enabled()
}

fn validate_bootstrap_ci(boot: curvebook_doc::BootstrapCiSpec, is_pre_summarized: bool) -> Option<ControlEnablement> {
    if is_pre_summarized {
        return Some(ControlEnablement::disabled("Bootstrap confidence intervals require raw replicate observations."));
    }
    if !(curvebook_doc::BootstrapCiSpec::MIN_RESAMPLES..=curvebook_doc::BootstrapCiSpec::MAX_RESAMPLES).contains(&boot.resamples) {
        return Some(ControlEnablement::disabled("Bootstrap resample count must be between 200 and 50,000."));
    }
    if boot.seed > curvebook_doc::BootstrapCiSpec::MAX_SEED {
        return Some(ControlEnablement::disabled("Bootstrap RNG seed must not exceed 2^53 - 1."));
    }
    None
}

pub(super) fn evaluate_edit_params_widget(
    edit: &EditAnalysisParametersState,
    doc: &ProjectDocument,
    rows: usize,
    cols: usize,
    max_sub: usize,
    widget_id: &str,
) -> ControlEnablement {
    let norm = normalize_key(widget_id);
    if norm == "editpairedormatched" || norm == "pairedormatched" || norm == "matched" {
        let selected = edit.draft.as_ref().map_or(&[][..], |d| d.selected_data_sets.as_slice());
        return r1_paired_or_matched_allowed_for_selection(doc, edit.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()), selected);
    }
    if norm == "editassumegaussian" || norm == "assumegaussian" {
        return r2_assume_gaussian_allowed(doc, edit.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()));
    }
    if norm == "editanovalognormal" {
        let src = edit.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
        if let Some(AnalysisKind::OneWayAnova(anova)) = edit.draft.as_ref().map(|d| &d.kind) {
            return r2_one_way_lognormal_allowed_for_method(edit.assume_gaussian, anova.method, doc, src);
        }
        return r2_one_way_lognormal_allowed(edit.assume_gaussian, doc, src);
    }
    if widget_id == "edit.anova.trimmed"
        || matches!(widget_id, "edit.desc.metric.trimmed_mean" | "edit.desc.metric.robust_spread" | "edit.desc.quantile.harrell_davis")
    {
        return r2_trimmed_or_robust_raw_allowed(doc, edit.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()));
    }
    if norm.starts_with("editrowtlognormal")
        && let Some(AnalysisKind::MultipleRowTTests(m)) = edit.draft.as_ref().map(|s| &s.kind)
    {
        return r4_row_t_lognormal_mode(m.nonparametric);
    }
    if norm.contains("repeatedmeasures") && norm.contains("tab") {
        return r1_repeated_measures_tab(edit.paired_or_matched);
    }
    if widget_id == "edit.fac.three_way"
        && let Some(spec) = edit.draft.as_ref()
        && let AnalysisKind::FactorialAnova(f) = &spec.kind
    {
        return super::r_factorial_three_way_edit_allowed(doc, spec, f);
    }
    if widget_id.starts_with("edit.fac.sphericity.")
        || norm.contains("geissergreenhouse")
        || norm.contains("assumesphericity")
        || norm == "editsphericity"
        || norm == "sphericity"
    {
        return r1b_sphericity_correction(edit.paired_or_matched, is_reml_mixed_effects_active(edit, doc));
    }
    let is_df_button = matches!(widget_id, "edit.rm.df.kr" | "edit.rm.df.sat") || norm.contains("dfkenwardroger") || norm.contains("dfsatterthwaite");
    if is_df_button {
        if matches!(edit.draft.as_ref().map(|s| &s.kind), Some(AnalysisKind::NestedComparison(_))) {
            return ControlEnablement::enabled();
        }
        return r1_sphericity_or_reml_control(edit.paired_or_matched);
    }
    if norm.contains("reml") || norm.contains("residualcov") {
        return r1_sphericity_or_reml_control(edit.paired_or_matched);
    }
    if let Some(en) = evaluate_edit_params_post_hoc_widget(edit, doc, widget_id, &norm) {
        return en;
    }
    if let Some(AnalysisKind::TwoGroupComparison(two)) = edit.draft.as_ref().map(|s| &s.kind) {
        if widget_id == "edit.tg.welch_t" {
            return ControlEnablement::enabled();
        }
        if widget_id == "edit.tg.lognormal_welch" {
            return r2_two_group_lognormal_allowed(doc, edit.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()));
        }
        if norm.contains("tabdiagnostics") || norm.starts_with("editdiag") {
            return r4_two_group_diagnostics(two.method);
        }
        if norm.contains("graphdifferences") {
            return r4_two_group_graph_differences(two.method);
        }
        if norm.contains("graphranks") || norm.contains("hodgeslehmann") {
            return r4_two_group_nonparametric_options(two.method);
        }
        if widget_id == "edit.two_group.welch" || (norm.contains("welch") && !widget_id.starts_with("edit.tg.")) {
            return r4_two_group_welch_correction(two.method);
        }
        if widget_id == "edit.two_group.bayes_factor" || widget_id.starts_with("edit.tg.bf_") || norm.contains("bayesfactor") {
            return r4_two_group_bayes_factor(two.method);
        }
        if widget_id == "edit.tg.trim_percent" {
            return r4_two_group_trim_controls(two.method);
        }
        if widget_id.starts_with("edit.tg.paired_estimand.") {
            return r4_two_group_paired_yuen_estimand(two.method);
        }
    }
    if norm.starts_with("editcont")
        || norm.contains("contingency")
        || norm.contains("cochranarmitage")
        || norm.starts_with("editci")
        || norm.contains("baptistapike")
        || norm.contains("koopman")
        || norm.contains("newcombewilson")
        || norm.contains("wilsonbrown")
    {
        let cont = match edit.draft.as_ref().map(|s| &s.kind) {
            Some(AnalysisKind::Contingency(c)) => c.clone(),
            _ => ContingencySpec::default(),
        };
        if norm.contains("cochranarmitage") || norm.contains("trend") {
            return r5_contingency_cochran_armitage_trend(rows, cols);
        }
        if norm.contains("baptistapike") || norm.contains("woolf") {
            return r6_contingency_ci_selector(
                rows,
                cols,
                edit.contingency_odds_ratio_checked || cont.compute_odds_and_risk_ratios,
                "Baptista-Pike / Woolf",
            );
        }
        if norm.contains("koopman") {
            return r6_contingency_ci_selector(rows, cols, edit.contingency_relative_risk_checked || cont.compute_odds_and_risk_ratios, "Koopman");
        }
        if norm.contains("newcombewilson") {
            return r6_contingency_ci_selector(
                rows,
                cols,
                edit.contingency_odds_ratio_checked || edit.contingency_relative_risk_checked || cont.compute_odds_and_risk_ratios,
                "Newcombe-Wilson",
            );
        }
        if norm.contains("wilsonbrown") {
            return r6_contingency_ci_selector(rows, cols, cont.compute_sensitivity_specificity, "Wilson-Brown");
        }
        if norm.contains("oddsratio")
            || norm.contains("relativerisk")
            || norm.contains("attributablerisk")
            || norm.contains("sensitivity")
            || norm.contains("mcnemar")
            || norm.contains("yates")
            || norm.contains("barnard")
            || norm.contains("orrr")
            || norm.contains("sensspec")
        {
            return r5_contingency_2x2_effect_sizes(rows, cols);
        }
    }
    if norm.contains("heatmap") {
        return r7_correlation_heatmap_toggle(edit.mv_corr.correlation_all_pairs);
    }
    if norm.contains("subcolumnagg")
        || norm.contains("replicatesubcolumn")
        || widget_id.starts_with("edit.freq.agg.")
        || matches!(widget_id, "edit.desc.row_means" | "edit.desc.per_subcol" | "edit.desc.pooled")
    {
        return r8_subcolumn_aggregation(max_sub);
    }
    if (norm == "editkmtrend" || norm == "editkmtrendtest" || norm == "editkmlogrankfortrend" || norm == "trendtest")
        && let Some(spec) = &edit.draft
        && let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, .. }) = spec.kind
    {
        return r_km_trend_test(survival_group_count(doc, spec.source_sheet_id.as_ref(), mv_group_column));
    }
    if let Some(rest) = widget_id.strip_prefix("edit.pcr.outcome.")
        && let Ok(col_idx) = rest.parse::<usize>()
    {
        let selected = edit.draft.as_ref().map_or(&[][..], |d| d.selected_data_sets.as_slice());
        return r10_pcr_outcome_column(col_idx, selected);
    }
    if (norm.contains("pvaluedigits") || norm.contains("pvaluespinner"))
        && let Some(spec) = &edit.draft
    {
        return r9_pvalue_precision_spinner(&spec.p_value_format);
    }
    ControlEnablement::enabled()
}

struct PostHocMethodEntry {
    slugs: &'static [&'static str],
    norm_tokens: &'static [&'static str],
    norm_exclude: Option<&'static str>,
    method: MultiplicityMethod,
}

const POST_HOC_METHOD_TABLE: &[PostHocMethodEntry] = &[
    PostHocMethodEntry { slugs: &["bh"], norm_tokens: &["benjaminihochberg"], norm_exclude: None, method: MultiplicityMethod::BenjaminiHochbergFdr },
    PostHocMethodEntry { slugs: &["bky"], norm_tokens: &["twostagebky"], norm_exclude: None, method: MultiplicityMethod::TwoStageBkyFdr },
    PostHocMethodEntry {
        slugs: &["by"],
        norm_tokens: &["benjaminiyekutieli"],
        norm_exclude: None,
        method: MultiplicityMethod::BenjaminiYekutieliFdr,
    },
    PostHocMethodEntry { slugs: &["dunn"], norm_tokens: &["dunn"], norm_exclude: Some("dunnett"), method: MultiplicityMethod::DunnRankSum },
    PostHocMethodEntry { slugs: &["tukey"], norm_tokens: &["tukey"], norm_exclude: None, method: MultiplicityMethod::TukeyHsd },
    PostHocMethodEntry { slugs: &["dunnett_t3"], norm_tokens: &["dunnettt3"], norm_exclude: None, method: MultiplicityMethod::DunnettT3 },
    PostHocMethodEntry {
        slugs: &["dunnett"],
        norm_tokens: &["dunnett"],
        norm_exclude: None,
        method: MultiplicityMethod::Dunnett { control_column: 0 },
    },
    PostHocMethodEntry { slugs: &["games_howell"], norm_tokens: &["gameshowell"], norm_exclude: None, method: MultiplicityMethod::GamesHowell },
    PostHocMethodEntry { slugs: &["tamhane_t2"], norm_tokens: &["tamhanet2"], norm_exclude: None, method: MultiplicityMethod::TamhaneT2 },
    PostHocMethodEntry {
        slugs: &["holm_bonferroni"],
        norm_tokens: &["holmbonferroni"],
        norm_exclude: None,
        method: MultiplicityMethod::HolmBonferroni,
    },
    PostHocMethodEntry { slugs: &["hochberg"], norm_tokens: &["hochberg"], norm_exclude: Some("benjamini"), method: MultiplicityMethod::Hochberg },
    PostHocMethodEntry { slugs: &["hommel"], norm_tokens: &["hommel"], norm_exclude: None, method: MultiplicityMethod::Hommel },
    PostHocMethodEntry { slugs: &["bonferroni"], norm_tokens: &["bonferroni"], norm_exclude: None, method: MultiplicityMethod::Bonferroni },
    PostHocMethodEntry { slugs: &["newman_keuls"], norm_tokens: &["newmankeuls"], norm_exclude: None, method: MultiplicityMethod::NewmanKeuls },
    PostHocMethodEntry { slugs: &["duncan"], norm_tokens: &["duncan"], norm_exclude: None, method: MultiplicityMethod::Duncan },
    PostHocMethodEntry { slugs: &["linear_trend"], norm_tokens: &["lineartrend"], norm_exclude: None, method: MultiplicityMethod::LinearTrend },
    PostHocMethodEntry { slugs: &["holm_sidak"], norm_tokens: &["holmsidak"], norm_exclude: None, method: MultiplicityMethod::HolmSidak },
    PostHocMethodEntry { slugs: &["sidak"], norm_tokens: &["sidak"], norm_exclude: None, method: MultiplicityMethod::Sidak },
    PostHocMethodEntry {
        slugs: &["fisher_lsd", "lsd"],
        norm_tokens: &["fisherlsd", "lsd"],
        norm_exclude: None,
        method: MultiplicityMethod::FisherLsd,
    },
    PostHocMethodEntry { slugs: &["scheffe"], norm_tokens: &["scheffe"], norm_exclude: None, method: MultiplicityMethod::Scheffe },
    PostHocMethodEntry { slugs: &["none"], norm_tokens: &[], norm_exclude: None, method: MultiplicityMethod::None },
];

pub(super) fn classify_post_hoc_widget_method(widget_id: &str, norm: &str) -> Option<MultiplicityMethod> {
    if let Some(slug) = widget_id.strip_prefix("edit.post_hoc.")
        && let Some(entry) = POST_HOC_METHOD_TABLE.iter().find(|entry| entry.slugs.contains(&slug))
    {
        return Some(entry.method);
    }
    POST_HOC_METHOD_TABLE
        .iter()
        .find(|entry| entry.norm_tokens.iter().any(|tok| norm.contains(tok)) && entry.norm_exclude.is_none_or(|excluded| !norm.contains(excluded)))
        .map(|entry| entry.method)
}

fn evaluate_edit_params_post_hoc_widget(
    edit: &EditAnalysisParametersState,
    doc: &ProjectDocument,
    widget_id: &str,
    norm: &str,
) -> Option<ControlEnablement> {
    if widget_id.starts_with("edit.post_hoc.control_col.") || norm.contains("controlcolumn") {
        let method = match edit.draft.as_ref().map(|s| &s.kind) {
            Some(AnalysisKind::OneWayAnova(a)) => a.multiplicity.method,
            Some(AnalysisKind::FactorialAnova(f)) => f.multiplicity.method,
            Some(AnalysisKind::NestedComparison(n)) => n.multiplicity.method,
            Some(AnalysisKind::Ancova(a)) => a.multiplicity.method,
            _ => MultiplicityMethod::None,
        };
        return Some(r3_control_column_picker(edit.compare_against_control, method));
    }
    if let Some(m) = classify_post_hoc_widget_method(widget_id, norm) {
        return Some(r1b_post_hoc_option_enabled(edit.assume_gaussian, is_reml_mixed_effects_active(edit, doc), m));
    }
    if norm.contains("posthoc") {
        return Some(r2_post_hoc_option_enabled(edit.assume_gaussian, true));
    }
    None
}

pub(super) fn evaluate_analyze_widget(
    analyze: &AnalyzeDialogState,
    doc: &ProjectDocument,
    source_sheet_id: Option<&SheetId>,
    widget_id: &str,
) -> ControlEnablement {
    let norm = normalize_key(widget_id);
    let (_rows, _cols, max_sub) = source_table_shape(doc, source_sheet_id);
    if norm == "analyzepairedormatched" || norm == "pairedormatched" || norm == "matched" {
        return r1_paired_or_matched_allowed_for_selection(doc, source_sheet_id, &analyze.selected_data_sets);
    }
    if norm == "analyzeassumegaussian" || norm == "assumegaussian" {
        return r2_assume_gaussian_allowed(doc, source_sheet_id);
    }
    if norm == "analyzekmtrendtest" || norm == "analyzekmlogrankfortrend" {
        return r_km_trend_test(survival_group_count(doc, source_sheet_id, analyze.mv_group_column));
    }
    if norm == "analyzefactorialthreeway" {
        return super::r_factorial_three_way_analyze_allowed(doc, source_sheet_id, &analyze.selected_data_sets);
    }
    if norm == "analyzefactorialresidualcovariance" {
        if analyze.factorial_three_way {
            return ControlEnablement::disabled(
                "Configure three-way repeated-measures covariance in Parameters: Factorial ANOVA after choosing factors.",
            );
        }
        return r1_sphericity_or_reml_control(analyze.factorial_repeated_measures != RepeatedMeasuresDesign::None);
    }
    if norm.contains("heatmap") {
        return r7_correlation_heatmap_toggle(analyze.mv_corr.correlation_all_pairs);
    }
    if norm.contains("subcolumnagg") || norm.contains("replicatesubcolumn") {
        return r8_subcolumn_aggregation(max_sub);
    }
    if let Some(rest) = widget_id.strip_prefix("analyze.pcr.outcome.")
        && let Ok(col_idx) = rest.parse::<usize>()
    {
        return r10_pcr_outcome_column(col_idx, &analyze.selected_data_sets);
    }
    ControlEnablement::enabled()
}

pub(super) fn evaluate_power_wizard_widget(pw: &crate::power_wizard::PowerWizardState, widget_id: &str) -> ControlEnablement {
    if widget_id == "power.compute_defaults" {
        if let Some(prompt) = pw.awaiting_effect_prompt() {
            return ControlEnablement::disabled(prompt);
        }
        if let Some(ref err) = pw.validation_error {
            return ControlEnablement::disabled(err.clone());
        }
        return ControlEnablement::enabled();
    }
    let norm = normalize_key(widget_id);
    if (norm.contains("onetailed") || norm.contains("onesided")) && !pw.family.supports_one_sided() {
        return ControlEnablement::disabled(format!("{} supports two-tailed significance testing only.", pw.family.label()));
    }
    if widget_id.starts_with("power.retrodesign.") {
        return r_power_retrodesign_family(pw.family);
    }
    ControlEnablement::enabled()
}

pub(super) fn normalize_key(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}
