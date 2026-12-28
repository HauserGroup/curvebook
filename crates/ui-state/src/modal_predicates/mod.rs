//! Declarative modal conditional enablement & graying predicates (`R1`–`R10`, `docs/gui-workflows.md` §3.2).
//!
//! Single source of truth consumed by live egui dialog widgets (`.add_enabled` + disabled tooltips),
//! `ui.inspect` (`ControlNode { enabled, disabled_reason }`), and `ui.switch_tab`.

use curvebook_doc::{
    AnalysisKind, Cell, CellValue, ColumnDesignHint, MultiplicityMethod, OneWayMethod, PValueFormat, ProjectDocument, RepeatedMeasuresDesign,
    ResidualCovariance, SheetId, TableArchetype, TwoGroupMethod, VariableRole,
};

mod buttons;

use crate::dialogs_canvas::{ActiveDialog, CanvasDialogState, EditAnalysisParametersState, PairwiseComparisonsState};

pub use buttons::{evaluate_dialog_button, evaluate_format_points_button_with_fallback};

pub use curvebook_ui_kit::ControlEnablement;

// ============================================================================
// Rules R1–R10 Predicates (`docs/gui-workflows.md` §3.2)
// ============================================================================

/// R1: ANOVA pairing -> `Repeated Measures` tab enablement.
#[must_use]
pub fn r1_repeated_measures_tab(paired_or_matched: bool) -> ControlEnablement {
    if paired_or_matched {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Repeated Measures tab requires a matched or repeated-measures design.")
    }
}

/// R1b: Sphericity (`Geisser-Greenhouse`) and `Mixed-effects` REML controls require matched/repeated ANOVA.
#[must_use]
pub fn r1_sphericity_or_reml_control(paired_or_matched: bool) -> ControlEnablement {
    if paired_or_matched {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Geisser-Greenhouse sphericity and Mixed-effects REML require matched/repeated measures.")
    }
}

/// R1b: Sphericity corrections (`Geisser-Greenhouse` / `Assume sphericity`) require matched ANOVA and
/// are disabled whenever Mixed-Effects REML (`Kenward-Roger` / `Satterthwaite`) is active.
#[must_use]
pub fn r1b_sphericity_correction(paired_or_matched: bool, reml_active: bool) -> ControlEnablement {
    if !paired_or_matched {
        return r1_sphericity_or_reml_control(false);
    }
    if reml_active {
        ControlEnablement::disabled("Sphericity corrections are disabled when Mixed-Effects REML (Kenward-Roger / Satterthwaite) is active.")
    } else {
        ControlEnablement::enabled()
    }
}

/// Whether a multiplicity adjustment is supported under Mixed-Effects REML (`KenwardRoger` / `Satterthwaite`):
/// Bonferroni, Sidak, Holm-Bonferroni, Hochberg, Hommel, Holm-Sidak, FDR (BH/BKY/BY), Fisher's LSD, or None.
#[must_use]
pub fn r1b_is_reml_allowed_post_hoc(method: MultiplicityMethod) -> bool {
    matches!(
        method,
        MultiplicityMethod::None
            | MultiplicityMethod::Bonferroni
            | MultiplicityMethod::Sidak
            | MultiplicityMethod::HolmBonferroni
            | MultiplicityMethod::Hochberg
            | MultiplicityMethod::Hommel
            | MultiplicityMethod::HolmSidak
            | MultiplicityMethod::BenjaminiHochbergFdr
            | MultiplicityMethod::TwoStageBkyFdr
            | MultiplicityMethod::BenjaminiYekutieliFdr
            | MultiplicityMethod::FisherLsd
    )
}

/// R1b + R2 combined post-hoc option enablement gate.
#[must_use]
pub fn r1b_post_hoc_option_enabled(assume_gaussian: bool, reml_active: bool, method: MultiplicityMethod) -> ControlEnablement {
    if matches!(method, MultiplicityMethod::DunnRankSum) {
        if reml_active {
            return ControlEnablement::disabled("Nonparametric Dunn's comparisons are disabled in Mixed-Effects REML mode.");
        }
        return r2_post_hoc_option_enabled(assume_gaussian, false);
    }
    if matches!(
        method,
        MultiplicityMethod::None
            | MultiplicityMethod::BenjaminiHochbergFdr
            | MultiplicityMethod::TwoStageBkyFdr
            | MultiplicityMethod::BenjaminiYekutieliFdr
    ) {
        return ControlEnablement::enabled();
    }
    let gaussian_gate = r2_post_hoc_option_enabled(assume_gaussian, true);
    if !gaussian_gate.enabled {
        return gaussian_gate;
    }
    if reml_active && !r1b_is_reml_allowed_post_hoc(method) {
        return ControlEnablement::disabled(
            "Mixed-Effects REML (Kenward-Roger / Satterthwaite) restricts post-hoc comparisons to Bonferroni, Sidak, Holm-Bonferroni, Hochberg, Hommel, Holm-Sidak, FDR, and Fisher's LSD.",
        );
    }
    ControlEnablement::enabled()
}

/// Non-allocating check for whether `col` has any row with at least one entry (non-empty or excluded)
/// that is missing an active finite observation in any selected column (`CB-1221`).
fn column_has_incomplete_paired_rows(col: &curvebook_doc::ColumnTable, selected: &[usize]) -> bool {
    let col_count = col.data_sets.len();
    let use_all = selected.is_empty();
    let effective_cols = if use_all { col_count } else { selected.iter().filter(|&&i| i < col_count).count() };
    if effective_cols == 0 {
        return false;
    }
    let rows = col.row_count();
    for r in 0..rows {
        let mut row_has_entry = false;
        let mut complete = true;
        if use_all {
            for ds in &col.data_sets {
                let cell = ds.cell(r, 0);
                if let Some(c) = cell
                    && (c.excluded || !c.value.is_empty())
                {
                    row_has_entry = true;
                }
                if cell.and_then(Cell::active_number).is_none() {
                    complete = false;
                }
                if row_has_entry && !complete {
                    return true;
                }
            }
        } else {
            for &c_idx in selected {
                let Some(ds) = col.data_sets.get(c_idx) else {
                    continue;
                };
                let cell = ds.cell(r, 0);
                if let Some(c) = cell
                    && (c.excluded || !c.value.is_empty())
                {
                    row_has_entry = true;
                }
                if cell.and_then(Cell::active_number).is_none() {
                    complete = false;
                }
                if row_has_entry && !complete {
                    return true;
                }
            }
        }
    }
    false
}

/// Inspect the upstream sheet for missing observations in repeated-measures blocks (`Column` or `Grouped`).
#[must_use]
pub fn table_has_incomplete_rm_blocks(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>, selected: &[usize]) -> bool {
    let Some(ds) = resolve_data_sheet(doc, source_sheet_id) else {
        return false;
    };
    match &ds.archetype {
        TableArchetype::Column(col) => column_has_incomplete_paired_rows(col, selected),
        TableArchetype::Grouped(grouped) => {
            curvebook_stats::anova::grouped_rm_has_incomplete_subjects(grouped, selected, RepeatedMeasuresDesign::BothFactorsMatched)
        }
        _ => false,
    }
}

/// Inspect the upstream sheet for incomplete RM blocks under a specific [`RepeatedMeasuresDesign`] (`CB-1221`).
#[must_use]
pub fn table_has_incomplete_rm_blocks_for_design(
    doc: &ProjectDocument,
    source_sheet_id: Option<&SheetId>,
    selected: &[usize],
    design: RepeatedMeasuresDesign,
) -> bool {
    let Some(ds) = resolve_data_sheet(doc, source_sheet_id) else {
        return false;
    };
    match &ds.archetype {
        TableArchetype::Column(col) => column_has_incomplete_paired_rows(col, selected),
        TableArchetype::Grouped(grouped) => curvebook_stats::anova::grouped_rm_has_incomplete_subjects(grouped, selected, design),
        _ => false,
    }
}

/// Whether `edit` currently executes a Mixed-Effects REML repeated-measures model (`Kenward-Roger` / `Satterthwaite`).
#[must_use]
pub fn is_reml_mixed_effects_active(edit: &EditAnalysisParametersState, doc: &ProjectDocument) -> bool {
    let Some(spec) = edit.draft.as_ref() else {
        return false;
    };
    match &spec.kind {
        AnalysisKind::OneWayAnova(a) => {
            matches!(a.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. })
                && (a.mixed_effects_reml
                    || a.residual_covariance != ResidualCovariance::CompoundSymmetry
                    || table_has_incomplete_rm_blocks(doc, spec.source_sheet_id.as_ref(), &spec.selected_data_sets))
        }
        AnalysisKind::FactorialAnova(f) => {
            let any_rm = f.repeated_measures != RepeatedMeasuresDesign::None
                || (f.three_way && f.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&v| v)));
            let is_mv =
                resolve_data_sheet(doc, spec.source_sheet_id.as_ref()).is_some_and(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_)));
            any_rm
                && !is_mv
                && (f.mixed_effects_reml
                    || f.residual_covariance != ResidualCovariance::CompoundSymmetry
                    || (f.three_way && f.three_way_rm_factors.is_none() && f.sphericity_correction == curvebook_doc::RmSphericityCorrection::None)
                    || (f.fit_reml_on_missing
                        && table_has_incomplete_rm_blocks_for_design(
                            doc,
                            spec.source_sheet_id.as_ref(),
                            &spec.selected_data_sets,
                            if f.three_way { RepeatedMeasuresDesign::BothFactorsMatched } else { f.repeated_measures },
                        )))
        }
        _ => false,
    }
}

/// R2: Gaussian toggle -> Parametric post-hoc methods vs nonparametric `Dunn's` rank comparisons.
#[must_use]
pub fn r2_parametric_post_hoc_method(assume_gaussian: bool, method: MultiplicityMethod) -> ControlEnablement {
    let is_parametric_posthoc = !matches!(method, MultiplicityMethod::None | MultiplicityMethod::DunnRankSum);
    if !assume_gaussian && is_parametric_posthoc {
        ControlEnablement::disabled("Parametric post-hoc tests are disabled when Assume Gaussian is No; use Dunn's rank comparisons.")
    } else {
        ControlEnablement::enabled()
    }
}

/// R2b: Individual parametric post-hoc option enablement given `assume_gaussian`.
#[must_use]
pub fn r2_post_hoc_option_enabled(assume_gaussian: bool, option_is_parametric: bool) -> ControlEnablement {
    if !assume_gaussian && option_is_parametric {
        ControlEnablement::disabled("Requires Assume Gaussian = Yes; nonparametric mode uses Dunn's comparisons.")
    } else if assume_gaussian && !option_is_parametric {
        ControlEnablement::disabled("Dunn's rank comparisons are only active when Assume Gaussian = No.")
    } else {
        ControlEnablement::enabled()
    }
}

/// Apply Rule R2 automatically when toggling `assume_gaussian` on a draft [`AnalysisKind`],
/// preserving compatible sub-methods (`WelchT`, `RatioPairedT`, `LognormalUnpairedT`, `LognormalWelchT`,
/// `OneSampleRatioT`, `KolmogorovSmirnov`, `PairedSignTest`, `BrownForsytheAndWelch`, `LognormalOrdinary`,
/// `LognormalWelchBf`, `RepeatedMeasures`, `LognormalRepeatedMeasures`) and REML settings (`RV-78`).
pub fn apply_r2_gaussian_toggle(kind: &mut AnalysisKind, assume_gaussian: bool, matched: bool) {
    match kind {
        AnalysisKind::OneWayAnova(spec) => {
            if assume_gaussian {
                if matched {
                    if !matches!(
                        spec.method,
                        curvebook_doc::OneWayMethod::RepeatedMeasures { .. } | curvebook_doc::OneWayMethod::LognormalRepeatedMeasures { .. }
                    ) {
                        spec.method = curvebook_doc::OneWayMethod::RepeatedMeasures { geisser_greenhouse: true };
                    }
                } else if !matches!(
                    spec.method,
                    curvebook_doc::OneWayMethod::OrdinaryAnova
                        | curvebook_doc::OneWayMethod::WelchAnova
                        | curvebook_doc::OneWayMethod::BrownForsytheAndWelch
                        | curvebook_doc::OneWayMethod::LognormalOrdinary
                        | curvebook_doc::OneWayMethod::LognormalWelch
                        | curvebook_doc::OneWayMethod::LognormalWelchBf
                        | curvebook_doc::OneWayMethod::TrimmedMeansAnova
                ) {
                    spec.method = curvebook_doc::OneWayMethod::WelchAnova;
                }
                if spec.multiplicity.method == MultiplicityMethod::DunnRankSum {
                    spec.multiplicity.method =
                        if spec.multiplicity.selected_pairs.is_some() { MultiplicityMethod::Sidak } else { MultiplicityMethod::TukeyHsd };
                }
            } else {
                spec.method = if matched { curvebook_doc::OneWayMethod::Friedman } else { curvebook_doc::OneWayMethod::KruskalWallis };
                spec.multiplicity.method = MultiplicityMethod::DunnRankSum;
            }
        }
        AnalysisKind::TwoGroupComparison(spec) => {
            spec.method = match spec.method {
                TwoGroupMethod::OneSampleRatioT { hypothetical } => {
                    if assume_gaussian {
                        TwoGroupMethod::OneSampleRatioT { hypothetical }
                    } else {
                        TwoGroupMethod::OneSampleWilcoxon { hypothetical }
                    }
                }
                TwoGroupMethod::OneSampleT { hypothetical } | TwoGroupMethod::OneSampleWilcoxon { hypothetical } => {
                    if assume_gaussian {
                        TwoGroupMethod::OneSampleT { hypothetical }
                    } else {
                        TwoGroupMethod::OneSampleWilcoxon { hypothetical }
                    }
                }
                method if method.is_gaussian() == assume_gaussian && method.is_paired() == matched => method,
                _ => match (assume_gaussian, matched) {
                    (true, false) => TwoGroupMethod::UnpairedT,
                    (true, true) => TwoGroupMethod::PairedT,
                    (false, false) => TwoGroupMethod::MannWhitneyU,
                    (false, true) => TwoGroupMethod::WilcoxonSignedRank,
                },
            };
            sanitize_two_group_method_options(spec);
        }
        _ => {}
    }
}

/// Clear optional two-group sub-specs (`equivalence`, `bayes_factor`, `bootstrap_ci`) that are
/// not supported by the currently selected `spec.method`.
pub fn sanitize_two_group_method_options(spec: &mut curvebook_doc::TwoGroupSpec) {
    if !curvebook_stats::two_group::two_group_method_supports_tost(spec.method) {
        spec.equivalence = None;
    }
    if !curvebook_stats::two_group::two_group_method_supports_jzs_bayes_factor(spec.method) {
        spec.bayes_factor = None;
    }
    if !curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(spec.method) {
        spec.bootstrap_ci = None;
    }
    if !spec.method.is_one_sample() {
        spec.multiplicity = curvebook_doc::MultiplicitySpec::default();
    }
}

/// R3: Control-group contrast -> control-column picker enablement (`Dunnett` recommended).
#[must_use]
pub fn r3_control_column_picker(compare_against_control: bool, method: MultiplicityMethod) -> ControlEnablement {
    if compare_against_control || matches!(method, MultiplicityMethod::Dunnett { .. } | MultiplicityMethod::DunnettT3) {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Control-column picker is only active when comparing against a control group (Dunnett).")
    }
}

/// R4a: Two-group test mode -> `Graph differences` (paired designs only).
#[must_use]
pub fn r4_two_group_graph_differences(method: TwoGroupMethod) -> ControlEnablement {
    if method.is_paired() {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Graph differences requires a paired or matched-pairs two-group test.")
    }
}

/// R4b: Two-group test mode -> `Graph ranks` & `Hodges-Lehmann CI` (nonparametric tests only).
#[must_use]
pub fn r4_two_group_nonparametric_options(method: TwoGroupMethod) -> ControlEnablement {
    let is_nonparametric_rank = !method.is_gaussian() && !matches!(method, TwoGroupMethod::ShiftFunction);
    if is_nonparametric_rank {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Graph ranks and Hodges-Lehmann CI are only available for nonparametric rank tests.")
    }
}

/// R4c: Two-group test mode -> `Welch's correction` (unpaired parametric tests only).
#[must_use]
pub fn r4_two_group_welch_correction(method: TwoGroupMethod) -> ControlEnablement {
    let allows_welch =
        matches!(method, TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT | TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT);
    if allows_welch {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Welch's unequal-variance correction applies only to unpaired parametric t-tests.")
    }
}

/// R4d: Two-group test mode -> `Diagnostics / Residuals` disabled under unequal-variance Welch tests (`WelchT` and `LognormalWelchT`).
#[must_use]
pub fn r4_two_group_diagnostics(method: TwoGroupMethod) -> ControlEnablement {
    if matches!(method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT) {
        ControlEnablement::disabled("Diagnostics / Residuals are disabled under Welch's unequal-variance t-test.")
    } else {
        ControlEnablement::enabled()
    }
}

/// R4f: Two-group test mode -> Default JZS Bayes factor (one-sample, paired, and pooled unpaired
/// Student *t*-tests only; disabled for Welch unequal-variance *t*-tests and nonparametric tests).
#[must_use]
pub fn r4_two_group_bayes_factor(method: TwoGroupMethod) -> ControlEnablement {
    if matches!(method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT) {
        ControlEnablement::disabled("Bayes factor (JZS) is disabled for Welch's unequal-variance t-test because it has no standard JZS form.")
    } else if curvebook_stats::two_group::two_group_method_supports_jzs_bayes_factor(method) {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Bayes factor (JZS) is only available for one-sample, paired, and pooled unpaired Student t-tests.")
    }
}

/// R4e: Multiple row t-tests -> lognormal/ratio-paired transform requires parametric mode.
#[must_use]
pub fn r4_row_t_lognormal_mode(nonparametric: bool) -> ControlEnablement {
    if nonparametric {
        ControlEnablement::disabled("Lognormal and ratio paired modes are disabled when nonparametric rank testing is enabled.")
    } else {
        ControlEnablement::enabled()
    }
}

/// R5a: Contingency table dimensions -> 2x2-specific clinical effect sizes
/// (`Odds ratio`, `Relative risk`, `Attributable risk`, `Sensitivity/Specificity`).
#[must_use]
pub fn r5_contingency_2x2_effect_sizes(rows: usize, cols: usize) -> ControlEnablement {
    if rows == 2 && cols == 2 {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled(format!(
            "2x2-specific effect sizes (OR, RR, Attributable Risk, Sensitivity/Specificity) are disabled for {rows}x{cols} tables."
        ))
    }
}

/// R5b: Contingency table dimensions -> `Cochran-Armitage trend test` (`R >= 3 x 2` or `2 x C >= 3`).
#[must_use]
pub fn r5_contingency_cochran_armitage_trend(rows: usize, cols: usize) -> ControlEnablement {
    if (rows >= 3 && cols == 2) || (rows == 2 && cols >= 3) {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled(format!(
            "Cochran-Armitage trend test requires an ordered Rx2 (R >= 3) or 2xC (C >= 3) table (got {rows}x{cols})."
        ))
    }
}

/// R6: Contingency effect-size checkbox -> CI method selectors
/// (`Baptista-Pike`/`Woolf`, `Koopman`, `Newcombe-Wilson`, `Wilson-Brown`).
#[must_use]
pub fn r6_contingency_ci_selector(rows: usize, cols: usize, effect_checkbox_checked: bool, ci_family_label: &str) -> ControlEnablement {
    let dim_gate = r5_contingency_2x2_effect_sizes(rows, cols);
    if !dim_gate.enabled {
        return dim_gate;
    }
    if effect_checkbox_checked {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled(format!("Check the corresponding 2x2 effect-size box before selecting `{ci_family_label}` CI."))
    }
}

/// R7: Correlation mode -> `Create correlation heatmap` toggle (`Correlation matrix` only).
#[must_use]
pub fn r7_correlation_heatmap_toggle(all_pairs_matrix: bool) -> ControlEnablement {
    if all_pairs_matrix {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Correlation heatmap requires all-pairs Correlation matrix mode (disabled for X vs. every Y).")
    }
}

/// R8: Single-subcolumn table -> Replicate-subcolumn aggregation radios (`Normality` / `Descriptive`).
#[must_use]
pub fn r8_subcolumn_aggregation(max_subcolumns: usize) -> ControlEnablement {
    if max_subcolumns > 1 {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Replicate-subcolumn aggregation is disabled because the upstream table has no replicate subcolumns.")
    }
}

/// R9: P-value formatting style -> custom precision `[N]` digits spinner.
#[must_use]
pub fn r9_pvalue_precision_spinner(format: &PValueFormat) -> ControlEnablement {
    if matches!(format, PValueFormat::Custom { .. }) {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Custom decimal-digit precision spinner is disabled unless Custom P-value format is selected.")
    }
}

/// Count survival cohorts on `Survival` (cohort count) or distinct active levels in the MV grouping column.
#[must_use]
pub fn survival_group_count(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>, mv_group_col: Option<usize>) -> usize {
    let Some(ds) = resolve_data_sheet(doc, source_sheet_id) else {
        return 2;
    };
    match &ds.archetype {
        TableArchetype::Survival(s) => s.cohorts.len(),
        TableArchetype::MultipleVariables(mv) => {
            let col = mv_group_col.or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Categorical));
            let Some(var) = col.and_then(|c| mv.variables.get(c)) else {
                return mv.variables.len();
            };
            let mut text_levels: std::collections::HashSet<&str> = std::collections::HashSet::new();
            let mut num_levels: std::collections::HashSet<u64> = std::collections::HashSet::new();
            for cell in &var.cells {
                if cell.excluded {
                    continue;
                }
                match &cell.value {
                    CellValue::Text(s) => {
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            text_levels.insert(trimmed);
                        }
                    }
                    CellValue::Number(v) if v.is_finite() => {
                        let norm = if *v == 0.0 { 0.0 } else { *v };
                        num_levels.insert(norm.to_bits());
                    }
                    _ => {}
                }
            }
            if text_levels.is_empty() {
                return num_levels.len();
            }
            if num_levels.is_empty() {
                return text_levels.len();
            }
            let mut count = text_levels.len();
            let mut buf = String::with_capacity(32);
            for bits in num_levels {
                buf.clear();
                let _ = std::fmt::Write::write_fmt(&mut buf, format_args!("{}", f64::from_bits(bits)));
                if !text_levels.contains(buf.as_str()) {
                    count += 1;
                }
            }
            count
        }
        other => other.column_count(),
    }
}

/// R11: Kaplan-Meier Log-rank test for trend requires >= 3 ordered cohorts/groups.
#[must_use]
pub fn r_km_trend_test(survival_groups: usize) -> ControlEnablement {
    if survival_groups >= 3 {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled(format!("Log-rank test for trend requires 3 or more ordered cohorts (got {survival_groups})."))
    }
}

/// R10: PCA input checklist -> Leakage-safe `PCR` outcome picker (forbids any checked PCA predictor).
#[must_use]
pub fn r10_pcr_outcome_column(col_index: usize, pca_checked_predictors: &[usize]) -> ControlEnablement {
    if pca_checked_predictors.contains(&col_index) {
        ControlEnablement::disabled(format!(
            "Column {col_index} is checked as a PCA input predictor and cannot be selected as the PCR dependent variable (target leakage guard)."
        ))
    } else {
        ControlEnablement::enabled()
    }
}

// ============================================================================
// Aggregated Dialog Control, Tab & Button Predicates
// ============================================================================

/// Evaluate enablement for any named modal tab inside `EditAnalysisParameters`.
#[must_use]
pub fn evaluate_edit_params_tab(state: &EditAnalysisParametersState, tab_id: &str) -> ControlEnablement {
    let norm = buttons::normalize_key(tab_id);
    if norm == "repeatedmeasures" {
        return r1_repeated_measures_tab(state.paired_or_matched);
    }
    if (norm == "diagnostics" || norm == "residuals" || norm == "diagnosticsresiduals")
        && let Some(AnalysisKind::TwoGroupComparison(two)) = state.draft.as_ref().map(|d| &d.kind)
    {
        return r4_two_group_diagnostics(two.method);
    }
    ControlEnablement::enabled()
}

/// Evaluate contingency dimensions `(rows, cols)` and max subcolumn count for the upstream table
/// of a `ResultSheet` or active [`AnalyzeDialogState`](crate::dialogs_canvas::AnalyzeDialogState).
#[must_use]
pub fn source_table_shape(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>) -> (usize, usize, usize) {
    let Some(id) = source_sheet_id else {
        return (2, 2, 1);
    };
    let ds = doc
        .data_sheet(id)
        .or_else(|| doc.result_sheet(id).and_then(|rs| rs.analyzable_data.as_ref()))
        .or_else(|| doc.result_sheet(id).and_then(|rs| rs.analysis.source_sheet_id.as_ref().and_then(|src| doc.data_sheet(src))));
    let Some(sheet) = ds else {
        return (2, 2, 1);
    };
    let max_sub = max_subcolumn_count(&sheet.archetype);
    match &sheet.archetype {
        TableArchetype::Contingency(cont) => (cont.row_count(), cont.data_sets.len(), max_sub),
        other => (other.row_count(), other.column_count(), max_sub),
    }
}

fn max_subcolumn_count(arch: &TableArchetype) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count(),
        TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count(),
        TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) | TableArchetype::MultipleVariables(_) | TableArchetype::Survival(_) => 1,
        TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count(),
        TableArchetype::Nested(t) => t.groups.first().map_or(1, |g| g.subcolumn_titles.len().max(1)),
    }
}

fn resolve_data_sheet<'a>(doc: &'a ProjectDocument, id: Option<&SheetId>) -> Option<&'a curvebook_doc::DataSheet> {
    let id = id?;
    doc.data_sheet(id)
        .or_else(|| doc.result_sheet(id).and_then(|rs| rs.analyzable_data.as_ref()))
        .or_else(|| doc.result_sheet(id).and_then(|rs| rs.analysis.source_sheet_id.as_ref().and_then(|src| doc.data_sheet(src))))
}

/// Whether `source_sheet_id` (data sheet or result sheet source) is a pre-summarized `Column` table (`MeanSdN`, `MeanSemN`, `MeanCvN`).
#[must_use]
pub fn is_pre_summarized_column_table(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>) -> bool {
    matches!(resolve_data_sheet(doc, source_sheet_id).map(|ds| &ds.archetype), Some(TableArchetype::Column(col)) if col.subcolumn_mode.is_pre_summarized())
}

/// Pre-summarized Column table gate for nonparametric mode (`assume_gaussian = false`).
#[must_use]
pub fn r2_assume_gaussian_allowed(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>) -> ControlEnablement {
    if is_pre_summarized_column_table(doc, source_sheet_id) {
        ControlEnablement::disabled(
            "Nonparametric rank tests are disabled for pre-summarized (Mean +/- SD/SEM/%CV + n) Column tables; use raw replicates.",
        )
    } else {
        ControlEnablement::enabled()
    }
}

/// One-Way ANOVA lognormal (`ln Y`) gate: requires parametric (`assume_gaussian = true`) mode and raw replicates.
#[must_use]
pub fn r2_one_way_lognormal_allowed(assume_gaussian: bool, doc: &ProjectDocument, source_sheet_id: Option<&SheetId>) -> ControlEnablement {
    if !assume_gaussian {
        ControlEnablement::disabled("Lognormal transformation requires Assume Gaussian = Yes; disabled for nonparametric tests.")
    } else if is_pre_summarized_column_table(doc, source_sheet_id) {
        ControlEnablement::disabled(
            "Lognormal transformation is disabled for pre-summarized (Mean +/- SD/SEM/%CV + n) Column tables; use raw replicates.",
        )
    } else {
        ControlEnablement::enabled()
    }
}

/// Two-group lognormal & ratio *t*-test gate: disabled for pre-summarized (`Mean +/- SD/SEM/%CV + n`) `Column` tables (`UIS-6`).
#[must_use]
pub fn r2_two_group_lognormal_allowed(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>) -> ControlEnablement {
    if is_pre_summarized_column_table(doc, source_sheet_id) {
        ControlEnablement::disabled(
            "Lognormal and ratio t-tests require raw replicates; disabled for pre-summarized (Mean +/- SD/SEM/%CV + n) Column tables.",
        )
    } else {
        ControlEnablement::enabled()
    }
}

/// Raw-observations gate for trimmed means, robust spread (`MAD`, `Sn`, `Qn`), and Harrell–Davis quantiles (`R26.13`, `R26.14`, `R26.19`).
#[must_use]
pub fn r2_trimmed_or_robust_raw_allowed(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>) -> ControlEnablement {
    let is_pre_sum = resolve_data_sheet(doc, source_sheet_id)
        .is_some_and(|ds| ds.archetype.primary_subcolumn_mode().is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized));
    if is_pre_sum {
        ControlEnablement::disabled(
            "Trimmed-mean, robust spread (MAD/Sn/Qn), and Harrell\u{2013}Davis quantile methods require raw observations rather than pre-summarized Mean/SD/N columns.",
        )
    } else {
        ControlEnablement::enabled()
    }
}

/// One-Way ANOVA lognormal gate accounting for [`OneWayMethod::TrimmedMeansAnova`] (`R26.13`, `R26.19`).
#[must_use]
pub fn r2_one_way_lognormal_allowed_for_method(
    assume_gaussian: bool,
    method: OneWayMethod,
    doc: &ProjectDocument,
    source_sheet_id: Option<&SheetId>,
) -> ControlEnablement {
    if method == OneWayMethod::TrimmedMeansAnova {
        return ControlEnablement::disabled("Lognormal transformation is not combined with trimmed-means one-way ANOVA.");
    }
    r2_one_way_lognormal_allowed(assume_gaussian, doc, source_sheet_id)
}

/// R4g: Two-group trimming proportion input enablement (`YuenT` and `PairedYuenT` only; `R26.13`, `R26.19`).
#[must_use]
pub fn r4_two_group_trim_controls(method: TwoGroupMethod) -> ControlEnablement {
    if matches!(method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT) {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Trimming percentage applies only to Yuen's trimmed-mean t-test and Paired Yuen's test.")
    }
}

/// R4h: Paired Yuen estimand selector enablement (`PairedYuenT` only; `R26.13`, `R26.19`).
#[must_use]
pub fn r4_two_group_paired_yuen_estimand(method: TwoGroupMethod) -> ControlEnablement {
    if method == TwoGroupMethod::PairedYuenT {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Paired trimmed-mean estimand applies only when Paired Yuen trimmed t is selected.")
    }
}

/// Power Studio Gelman–Carlin design analysis (retrodesign) family gate (`R26.15`, `R26.19`).
#[must_use]
pub fn r_power_retrodesign_family(family: curvebook_stats::power::PowerTestFamily) -> ControlEnablement {
    if curvebook_stats::power::design_analysis_supports_family(family) {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled(format!(
            "Gelman\u{2013}Carlin retrodesign applies to t-test and simple linear regression slope families (not {}).",
            family.label()
        ))
    }
}

/// Nonlinear fit pairwise curve parameter contrasts gate (`R26.16`, `R26.19`).
#[must_use]
pub fn r_fit_parameter_contrasts(dataset_count: usize) -> ControlEnablement {
    if dataset_count >= 2 {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled("Curve parameter contrasts require at least two fitted datasets.")
    }
}

/// Nonlinear fit contrast control-dataset picker gate (`R26.16`, `R26.19`).
#[must_use]
pub fn r_fit_contrast_control_picker(contrasts_enabled: bool, is_vs_control: bool) -> ControlEnablement {
    if !contrasts_enabled {
        ControlEnablement::disabled("Enable pairwise curve parameter contrasts first.")
    } else if !is_vs_control {
        ControlEnablement::disabled("Select \"Compare vs. control\" to choose a reference control dataset.")
    } else {
        ControlEnablement::enabled()
    }
}

/// Enablement predicate for `analyze.factorial.three_way` in `Analyze Data...` picker.
#[must_use]
pub fn r_factorial_three_way_analyze_allowed(
    doc: &ProjectDocument,
    source_sheet_id: Option<&SheetId>,
    selected_data_sets: &[usize],
) -> ControlEnablement {
    let Some(ds) = resolve_data_sheet(doc, source_sheet_id) else {
        return ControlEnablement::disabled("Select a Grouped (4 columns) or Multiple Variables (>= 3 factor columns) table for three-way ANOVA.");
    };
    match &ds.archetype {
        TableArchetype::Grouped(grp) => {
            let selected_count = if selected_data_sets.is_empty() {
                grp.data_sets.len()
            } else {
                selected_data_sets.iter().filter(|&&c| c < grp.data_sets.len()).count()
            };
            if selected_count == 4 {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled(format!(
                    "Three-way ANOVA (2\u{00d7}2\u{00d7}R) on a Grouped table requires exactly 4 selected data-set columns (currently {selected_count} selected)."
                ))
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            let is_ticked = |c: usize| selected_data_sets.is_empty() || selected_data_sets.contains(&c);
            let factors = mv.variables.iter().enumerate().filter(|&(c, v)| v.role == VariableRole::Categorical && is_ticked(c)).count();
            if factors >= 3 {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled(format!(
                    "Three-way ANOVA on a Multiple Variables table requires 3 selected categorical columns (currently {factors} selected)."
                ))
            }
        }
        _ => ControlEnablement::disabled("Three-way ANOVA requires a 4-column Grouped table or a Multiple Variables table with at least 3 factors."),
    }
}

/// Settings of a factorial analysis with three-way analysis switched, naming the same control group
/// and compared cells; `None` when these have no equivalent in the other design.
#[must_use]
pub fn three_way_toggled(
    doc: &ProjectDocument,
    spec: &curvebook_doc::AnalysisSpec,
    f: &curvebook_doc::FactorialAnovaSpec,
) -> Option<curvebook_doc::FactorialAnovaSpec> {
    let mut pinned = f.clone();
    let Some(ds) = resolve_data_sheet(doc, spec.source_sheet_id.as_ref()).filter(|ds| matches!(ds.archetype, TableArchetype::Grouped(_))) else {
        pinned.three_way = !f.three_way;
        return Some(pinned);
    };
    if pinned.names_levels() && pinned.control_factor.is_none() {
        pinned.control_factor = curvebook_stats::anova::resolve_reference_factor(&ds.archetype, &spec.selected_data_sets, f);
    }
    pinned.with_three_way(!f.three_way, ds.archetype.row_count(), ds.archetype.column_count(), &spec.selected_data_sets)
}

/// Enablement predicate for `edit.fac.three_way` inside `Parameters: Factorial / Multifactor ANOVA`.
#[must_use]
pub fn r_factorial_three_way_edit_allowed(
    doc: &ProjectDocument,
    spec: &curvebook_doc::AnalysisSpec,
    f: &curvebook_doc::FactorialAnovaSpec,
) -> ControlEnablement {
    let Some(ds) = resolve_data_sheet(doc, spec.source_sheet_id.as_ref()) else {
        return ControlEnablement::disabled("Three-way ANOVA requires a compatible source data table.");
    };
    if three_way_toggled(doc, spec, f).is_none() {
        return ControlEnablement::disabled(curvebook_i18n::tr("en", "stat_params.fac.reference_blocks_change"));
    }
    match &ds.archetype {
        TableArchetype::Grouped(grp) => {
            let selected_count = if spec.selected_data_sets.is_empty() {
                grp.data_sets.len()
            } else {
                spec.selected_data_sets.iter().filter(|&&c| c < grp.data_sets.len()).count()
            };
            if selected_count == 4 || f.three_way {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled(format!(
                    "Three-way ANOVA (2 \u{00d7} 2 column factors \u{00d7} row factor) requires exactly 4 selected data-set columns (currently {selected_count} selected)."
                ))
            }
        }
        TableArchetype::MultipleVariables(_) => {
            if f.multifactor_columns.len() == 3 || f.three_way {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled(format!(
                    "Three-way ANOVA on a Multiple Variables table requires exactly 3 selected factor columns (currently {} selected).",
                    f.multifactor_columns.len()
                ))
            }
        }
        _ => ControlEnablement::disabled("Three-way ANOVA requires a 4-column Grouped table or a Multiple Variables table with 3 selected factors."),
    }
}

/// R1 predicate for `edit.paired_or_matched`: on `Column` tables, requires raw replicates and `>= 2`
/// data columns; for `ColumnDesignHint::PairedRepeatedMeasures`, incomplete-block RM tables remain
/// selectable for mixed-effects REML (`>= 2` active columns, `>= 2` subject rows, total obs > columns),
/// while `UnpairedReplicates` still requires equal replicate counts (`>= 2` complete blocks).
#[must_use]
pub fn r1_paired_or_matched_allowed(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>) -> ControlEnablement {
    r1_paired_or_matched_allowed_for_selection(doc, source_sheet_id, &[])
}

/// R1 predicate for `edit.paired_or_matched` scoped to `selected_data_sets` when non-empty (`CB-1937`),
/// so unselected columns with different counts or missing cells do not block paired/RM analyses.
#[must_use]
pub fn r1_paired_or_matched_allowed_for_selection(
    doc: &ProjectDocument,
    source_sheet_id: Option<&SheetId>,
    selected_data_sets: &[usize],
) -> ControlEnablement {
    let Some(ds) = resolve_data_sheet(doc, source_sheet_id) else {
        return ControlEnablement::enabled();
    };
    if let TableArchetype::Grouped(grp) = &ds.archetype {
        if grp.subcolumn_mode.is_pre_summarized() {
            return ControlEnablement::disabled(
                "Paired and repeated-measures designs are disabled for pre-summarized (Mean +/- SD/SEM/%CV + n) Grouped tables.",
            );
        }
        return ControlEnablement::enabled();
    }
    let TableArchetype::Column(col) = &ds.archetype else {
        return ControlEnablement::enabled();
    };
    if col.subcolumn_mode.is_pre_summarized() {
        return ControlEnablement::disabled(
            "Paired and repeated-measures designs are disabled for pre-summarized (Mean +/- SD/SEM/%CV + n) Column tables.",
        );
    }
    let checked_cols: Vec<_> = if selected_data_sets.is_empty() {
        col.data_sets.iter().collect()
    } else {
        let mut seen = Vec::new();
        for &idx in selected_data_sets {
            if !seen.contains(&idx) && idx < col.data_sets.len() {
                seen.push(idx);
            }
        }
        seen.into_iter().filter_map(|idx| col.data_sets.get(idx)).collect()
    };
    if checked_cols.len() < 2 {
        return ControlEnablement::disabled("Paired or repeated-measures analysis requires at least 2 data columns.");
    }
    let mut active_cols = 0usize;
    let mut total_obs = 0usize;
    let mut first_n: Option<usize> = None;
    let mut all_equal_counts = true;
    for ds_col in &checked_cols {
        let count = ds_col.cells.iter().filter(|subs| subs.first().and_then(Cell::active_number).is_some()).count();
        if count >= 1 {
            active_cols += 1;
        }
        total_obs += count;
        match first_n {
            None => first_n = Some(count),
            Some(expected) if count != expected => all_equal_counts = false,
            Some(_) => {}
        }
    }
    if col.design_hint == ColumnDesignHint::PairedRepeatedMeasures {
        if active_cols < 2 || total_obs <= active_cols {
            return ControlEnablement::disabled(
                "Incomplete-block repeated-measures analysis requires at least 2 active columns, 2 subject rows, and more total observations than conditions.",
            );
        }
        let mut rows_with_any = 0usize;
        for r in 0..col.row_count() {
            if checked_cols.iter().any(|ds_col| ds_col.cell(r, 0).and_then(Cell::active_number).is_some()) {
                rows_with_any += 1;
                if rows_with_any >= 2 {
                    break;
                }
            }
        }
        if rows_with_any < 2 {
            return ControlEnablement::disabled(
                "Incomplete-block repeated-measures analysis requires at least 2 active columns, 2 subject rows, and more total observations than conditions.",
            );
        }
        return ControlEnablement::enabled();
    }
    let first_n = first_n.unwrap_or(0);
    if first_n < 2 || !all_equal_counts {
        return ControlEnablement::disabled(
            "Paired or repeated-measures analysis requires equal replicate counts (>= 2 rows) across all selected Column data sets.",
        );
    }
    let mut complete_rows = 0usize;
    for r in 0..col.row_count() {
        if checked_cols.iter().all(|ds_col| ds_col.cell(r, 0).and_then(Cell::active_number).is_some()) {
            complete_rows += 1;
            if complete_rows >= 2 {
                break;
            }
        }
    }
    if complete_rows < 2 {
        return ControlEnablement::disabled(
            "Paired or repeated-measures analysis requires equal replicate counts (>= 2 rows) across all selected Column data sets.",
        );
    }
    ControlEnablement::enabled()
}

/// Evaluate a control widget by `widget_id` inside the currently active dialog.
#[must_use]
pub fn evaluate_dialog_widget<P>(dialogs: &CanvasDialogState<P>, doc: &ProjectDocument, widget_id: &str) -> ControlEnablement {
    let id = widget_id.trim();
    if let Some(button_res) = evaluate_dialog_button(dialogs, doc, id) {
        return button_res;
    }

    match &dialogs.active_dialog {
        ActiveDialog::EditAnalysisParameters { result_sheet_id } => {
            let (rows, cols, max_sub) = buttons::edit_params_shape(dialogs, doc, result_sheet_id);
            buttons::evaluate_edit_params_widget(&dialogs.edit_params, doc, rows, cols, max_sub, id)
        }
        ActiveDialog::AnalyzeSheet { source_sheet_id } => buttons::evaluate_analyze_widget(&dialogs.analyze, doc, Some(source_sheet_id), id),
        ActiveDialog::PairwiseComparisons { .. } => evaluate_pairwise_widget(&dialogs.pairwise, id),
        ActiveDialog::PowerAndSampleSize => buttons::evaluate_power_wizard_widget(&dialogs.power_wizard, id),
        _ => ControlEnablement::enabled(),
    }
}

fn evaluate_pairwise_widget(pw: &PairwiseComparisonsState, widget_id: &str) -> ControlEnablement {
    match widget_id {
        "pairwise.cld_ordering"
        | "pairwise.cld_uppercase"
        | "pairwise.cld_alpha_override"
        | "pairwise.cld_font_size"
        | "pairwise.cld_font_size_pt"
        | "pairwise.cld_offset"
        | "pairwise.cld_offset_pt" => {
            if pw.cld_enabled {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled("Enable Compact Letter Display to configure letter ordering and typography.")
            }
        }
        _ => ControlEnablement::enabled(),
    }
}

#[cfg(test)]
mod tests;
