//! Factorial ANOVA and nested hierarchical analysis narratives.

use curvebook_doc::{
    ChecklistStatus, DataSheet, FactorialAnovaSpec, FactorialComparisonFamilyMode, MultiplicityMethod, MultiplicitySpec, NestedAnalysisSpec,
    RemlZeroVariancePolicy, RepeatedMeasuresDesign, ResidualCovariance, ResultCell, ResultSheet, ResultTabKind, RmSphericityCorrection,
    SumOfSquaresType, TableArchetype,
};

use super::super::{ReportBlock, TextRun, column_title_at, para, plain, push_code_list, push_labeled_code, push_selected_pairs_clause};
use super::anova::{
    RmEstimator, UNDEFINED_EFFECT_SIZES, append_control_clause, describe_posthoc_with_dunnett_fallback, df_method_label,
    is_unstructured_shrinkage_fallback,
};
use super::correlation::{describe_multiplicity_runs, effective_multiplicity_spec, result_has_posthoc_ci};

fn is_mv_three_way_rm(s: &FactorialAnovaSpec) -> bool {
    !s.multifactor_columns.is_empty() && s.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&f| f))
}

fn reml_hit_zero_boundary(res: &ResultSheet) -> bool {
    if !res.is_computed_readable() {
        return true;
    }
    let checklist_boundary = res.checklist.iter().any(|c| {
        c.assumption == "REML convergence and variance boundaries" && matches!(c.status, ChecklistStatus::Info | ChecklistStatus::Warn) && {
            let lower = c.explanation.to_ascii_lowercase();
            lower.contains("boundary") || lower.contains("singular") || lower.contains("at zero") || lower.contains("sigma^2 = 0")
        }
    });
    let footnote_boundary = res.tabs.iter().filter(|t| t.id == "mixed-reml").flat_map(|t| t.footnotes.iter()).any(|f| {
        f.contains("DropZeroRandomTerm policy") || f.contains("LegacyFallback policy") || f.contains("zero boundary") || f.contains("at zero")
    });
    checklist_boundary || footnote_boundary
}

fn resolve_factorial_rm_estimator(s: &FactorialAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> RmEstimator {
    if is_mv_three_way_rm(s) {
        return RmEstimator::ClassicalBalancedOls;
    }
    if !s.has_repeated_measures() || !s.multifactor_columns.is_empty() {
        return RmEstimator::None;
    }
    if is_unstructured_shrinkage_fallback(res) {
        return RmEstimator::UnstructuredShrinkageFallback;
    }
    let has_est_diag = |needle: &str| {
        res.checklist
            .iter()
            .any(|c| c.assumption == "Repeated-measures estimator" && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains(needle)))
    };
    if res.tabs.iter().any(|t| t.id == "ar1-reml" || t.id == "ar1-reml-covariance" || t.id == "ar1-reml-correlation") || has_est_diag("AR(1)") {
        return RmEstimator::Ar1Reml;
    }
    if res.tabs.iter().any(|t| t.id == "unstructured-reml-covariance" || t.id == "unstructured-reml-correlation") || has_est_diag("Unstructured") {
        return RmEstimator::UnstructuredReml;
    }
    if res.tabs.iter().any(|t| t.id == "mixed-reml") || has_est_diag("Compound Symmetry") {
        return RmEstimator::CompoundSymmetryReml;
    }
    if res.tabs.iter().any(|t| t.id == "rm-sphericity") || has_est_diag("Classical") {
        return RmEstimator::ClassicalBalancedOls;
    }
    if s.residual_covariance == ResidualCovariance::Ar1 {
        return RmEstimator::Ar1Reml;
    }
    if s.residual_covariance == ResidualCovariance::Unstructured {
        return RmEstimator::UnstructuredReml;
    }
    if s.mixed_effects_reml || (s.three_way && s.three_way_rm_factors.is_none() && s.sphericity_correction == RmSphericityCorrection::None) {
        return RmEstimator::CompoundSymmetryReml;
    }
    if s.fit_reml_on_missing
        && let Some(TableArchetype::Grouped(grouped)) = source_ds.map(|ds| &ds.archetype)
        && grouped.has_missing_replicates()
    {
        return RmEstimator::CompoundSymmetryReml;
    }
    RmEstimator::ClassicalBalancedOls
}

pub(crate) fn describe_factorial_anova(s: &FactorialAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let mv_three_way_rm = is_mv_three_way_rm(s);
    let design_label = if !s.multifactor_columns.is_empty() {
        let order = if s.formula.is_none() {
            if mv_three_way_rm && s.max_interaction_order < 3 {
                format!(
                    " (full 3-way factorial model including the 3-way interaction; requested interaction-order limit of {} overridden by classical 3-way RM ANOVA)",
                    s.max_interaction_order
                )
            } else {
                format!(" (up to order-{} interactions)", s.max_interaction_order)
            }
        } else {
            String::new()
        };
        format!("multifactor {}-way general linear model{order}", s.multifactor_columns.len())
    } else if s.three_way {
        String::from("three-way factorial ANOVA")
    } else {
        String::from("two-way factorial ANOVA")
    };
    let grouped_three_way_rm_by_flags =
        s.multifactor_columns.is_empty() && s.three_way && s.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&f| f));
    let rm_label = if mv_three_way_rm || (grouped_three_way_rm_by_flags && s.repeated_measures == RepeatedMeasuresDesign::None) {
        "repeated measures on the specified within-subject factor(s)"
    } else {
        match s.repeated_measures {
            RepeatedMeasuresDesign::None => "no repeated-measures matching (all factors between-subjects)",
            RepeatedMeasuresDesign::RowFactorMatched => "repeated measures matched across the row factor",
            RepeatedMeasuresDesign::ColumnFactorMatched => "repeated measures matched across the column factor",
            RepeatedMeasuresDesign::BothFactorsMatched => "repeated measures matched across both row and column factors",
        }
    };
    let df_lbl = df_method_label(s.df_method);
    let rm_estimator = resolve_factorial_rm_estimator(s, res, source_ds);
    let is_reml = matches!(rm_estimator, RmEstimator::UnstructuredReml | RmEstimator::CompoundSymmetryReml | RmEstimator::Ar1Reml);
    let is_shrinkage_fallback = rm_estimator == RmEstimator::UnstructuredShrinkageFallback;
    let ss_label = match s.ss_type {
        // REML and shrinkage-fallback fits test every term adjusted for all others, whatever type is requested.
        SumOfSquaresType::TypeI if !is_reml && !is_shrinkage_fallback => "Type I (sequential)",
        SumOfSquaresType::TypeI | SumOfSquaresType::TypeIII => "Type III (partial / marginal)",
    };
    let reml_text = match rm_estimator {
        RmEstimator::None => String::new(),
        RmEstimator::Ar1Reml => format!(
            " Repeated-measures correlations were modeled with a first-order autoregressive AR(1) residual covariance structure (corr = rho^|i-j|) estimated by restricted maximum likelihood (REML) with {df_lbl} degrees of freedom."
        ),
        RmEstimator::UnstructuredReml => format!(
            " Repeated-measures correlations were modeled with an unstructured residual covariance matrix estimated by Cholesky restricted maximum likelihood (REML) with {df_lbl} degrees of freedom."
        ),
        RmEstimator::UnstructuredShrinkageFallback => String::from(
            " Unstructured residual-covariance REML was skipped due to insufficient subjects or residual degrees of freedom; repeated-measures correlations were modeled with a regularized symmetric positive-definite (SPD) moment shrinkage fallback covariance and conservative between-subject denominator degrees of freedom (REML AIC/BIC and Kenward-Roger/Satterthwaite degrees of freedom were omitted).",
        ),
        RmEstimator::CompoundSymmetryReml => format!(
            " Repeated-measures mixed-effects restricted maximum likelihood (REML) with compound-symmetry covariance and {df_lbl} degrees of freedom was fitted."
        ),
        RmEstimator::ClassicalBalancedOls => String::from(
            " Complete repeated-measures cells were analyzed using classical balanced repeated-measures ANOVA (OLS) with Mauchly, Greenhouse-Geisser, and Huynh-Feldt sphericity diagnostics.",
        ),
    };
    let mut runs = vec![plain(format!("Factorial comparisons used {design_label} with {ss_label} sums of squares and {rm_label}.{reml_text}"))];
    if let Some(resp) = s.response_column {
        push_labeled_code(&mut runs, " Response variable: ", column_title_at(source_ds, resp), ".");
    }
    if rm_estimator == RmEstimator::ClassicalBalancedOls
        && let Some(msg) = match s.sphericity_correction {
            RmSphericityCorrection::None => None,
            RmSphericityCorrection::GreenhouseGeisser => {
                Some(" Repeated-measures F-test P values applied the Greenhouse-Geisser (1959) epsilon sphericity correction.")
            }
            RmSphericityCorrection::HuynhFeldt => {
                Some(" Repeated-measures F-test P values applied the Huynh-Feldt / Lecoutre epsilon sphericity correction.")
            }
        }
    {
        runs.push(plain(msg));
    }
    if rm_estimator == RmEstimator::CompoundSymmetryReml
        && let Some(msg) = match s.reml_zero_variance_policy {
            RemlZeroVariancePolicy::BoundAtZero => None,
            RemlZeroVariancePolicy::Unbounded => Some(" REML random-effect variance components were estimated without a lower zero bound."),
            RemlZeroVariancePolicy::DropZeroRandomTerm if reml_hit_zero_boundary(res) => {
                Some(" Zero random-effect variance components in REML were dropped and the reduced model was refitted.")
            }
            RemlZeroVariancePolicy::LegacyFallback if reml_hit_zero_boundary(res) => {
                Some(" REML zero-variance boundary fits fell back to ordinary OLS fixed-effects ANOVA.")
            }
            RemlZeroVariancePolicy::DropZeroRandomTerm | RemlZeroVariancePolicy::LegacyFallback => None,
        }
    {
        runs.push(plain(msg));
    }
    if let Some(flags) = s.three_way_rm_factors {
        runs.push(plain(format!(
            " Explicit three-way repeated-measures topology flags [factor_0={}, factor_1={}, factor_2={}] were applied.",
            flags[0], flags[1], flags[2]
        )));
    }
    append_fitted_terms(&mut runs, s, res, rm_estimator);
    let mode_uses_factor_target = factorial_mode_uses_factor_target(s.comparison_family_mode);
    append_factorial_family_mode_run(&mut runs, s, mode_uses_factor_target);
    for (enabled, msg) in [
        (s.swap_direction, " Pairwise contrast direction was reversed (B - A)."),
        (
            s.heteroscedasticity_test,
            " Residual heteroscedasticity was assessed via Spearman rank correlation of |residual| against predicted values.",
        ),
        (s.emit_consolidated_data_tab, " A consolidated tidy data tab was emitted."),
    ] {
        if enabled {
            runs.push(plain(msg));
        }
    }
    if s.compute_effect_sizes {
        let eta_cell = |t: &curvebook_doc::ResultTab| {
            let col = t.column_headers.iter().position(|h| h == "Partial eta squared")?;
            Some(t.rows.iter().any(|row| matches!(row.get(col), Some(ResultCell::Number { .. }))))
        };
        let undefined = res.is_computed_readable() && res.tabs.iter().find_map(eta_cell) == Some(false);
        let constant = res.tabs.iter().any(|t| t.footnotes.iter().any(|f| f.starts_with("The response does not vary")));
        runs.push(plain(if undefined && constant {
            UNDEFINED_EFFECT_SIZES
        } else if undefined {
            " Effect sizes are not reported, because they could not be computed for this design (for example when a combination of factor levels has no data)."
        } else if is_reml {
            " Effect sizes are not reported for REML mixed-effects fits."
        } else if is_shrinkage_fallback {
            " Effect sizes are not reported for regularized covariance shrinkage fallback fits."
        } else {
            " Partial eta-squared and eta-squared effect sizes were calculated."
        }));
    }
    append_factorial_posthoc_runs(&mut runs, s, res, source_ds, mode_uses_factor_target);
    para(runs)
}

const fn factorial_mode_uses_factor_target(mode: FactorialComparisonFamilyMode) -> bool {
    matches!(
        mode,
        FactorialComparisonFamilyMode::Standard | FactorialComparisonFamilyMode::TwoFactorFamilies | FactorialComparisonFamilyMode::PerSliceFamilies
    )
}

fn append_factorial_family_mode_run(runs: &mut Vec<TextRun>, s: &FactorialAnovaSpec, mode_uses_factor_target: bool) {
    let has_single_target_factor = s.multiplicity.method != MultiplicityMethod::None
        && mode_uses_factor_target
        && (s.multiplicity.effective_control_column().is_some() || s.multiplicity.selected_pairs.is_some() || s.all_pairs_factor.is_some());
    match s.comparison_family_mode {
        FactorialComparisonFamilyMode::Standard => {}
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => {
            runs.push(plain(" Post-hoc comparisons restricted contrasts to cell means differing in one factor level."));
        }
        FactorialComparisonFamilyMode::PerSliceFamilies => {
            runs.push(plain(" Post-hoc multiplicity correction partitioned comparisons into per-slice simple-effect families."));
        }
        FactorialComparisonFamilyMode::TwoFactorFamilies => {
            if has_single_target_factor {
                runs.push(plain(" Post-hoc multiplicity correction pooled simple-effect comparisons for the targeted factor into a single family."));
            } else {
                runs.push(plain(
                    " Post-hoc multiplicity correction pooled simple-effect within-level comparisons into one family per varying factor (no marginal-mean contrasts).",
                ));
            }
        }
        FactorialComparisonFamilyMode::SingleGrandFamily => {
            runs.push(plain(" Post-hoc multiplicity correction pooled all contrasts into a single grand family."));
        }
        FactorialComparisonFamilyMode::PreselectedPairs => {
            runs.push(plain(format!(" Post-hoc comparisons evaluated {} preselected cell pair(s).", s.preselected_pairs.len())));
        }
    }
}

fn append_factorial_scheffe_or_posthoc_runs(runs: &mut Vec<TextRun>, eff_mult: &MultiplicitySpec, res: &ResultSheet, has_ci: bool) {
    if eff_mult.method == MultiplicityMethod::Scheffe && res.is_computed_readable() {
        let mc_tabs: Vec<&curvebook_doc::ResultTab> = res.tabs.iter().filter(|t| t.kind == ResultTabKind::MultipleComparisons).collect();
        let tab_replaced_with_sidak = |t: &curvebook_doc::ResultTab| {
            t.footnotes.iter().any(|f| f.contains("Scheffe correction was replaced with Sidak"))
                || t.column_headers.iter().any(|h| h.eq_ignore_ascii_case("Sidak Adjusted P"))
        };
        if !mc_tabs.is_empty() && mc_tabs.iter().all(|t| tab_replaced_with_sidak(t)) {
            let sidak_mult = MultiplicitySpec { method: MultiplicityMethod::Sidak, ..eff_mult.clone() };
            runs.extend(describe_multiplicity_runs(&sidak_mult, has_ci));
            runs.push(plain(" Sidak was automatically substituted for 2-level simple effects (1 df per slice)."));
            return;
        }
        if mc_tabs.iter().any(|t| tab_replaced_with_sidak(t)) {
            runs.extend(describe_multiplicity_runs(eff_mult, has_ci));
            runs.push(plain(" For 2-level simple-effect families (1 df per slice), Sidak FWER correction was substituted."));
            return;
        }
    }
    runs.extend(describe_posthoc_with_dunnett_fallback(eff_mult, res, has_ci));
}

fn append_factorial_posthoc_runs(
    runs: &mut Vec<TextRun>,
    s: &FactorialAnovaSpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    mode_uses_factor_target: bool,
) {
    runs.push(plain(" "));
    if s.multiplicity.method == MultiplicityMethod::None {
        runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
        return;
    }
    let eff_mult = effective_multiplicity_spec(&s.multiplicity, res);
    append_factorial_scheffe_or_posthoc_runs(runs, &eff_mult, res, result_has_posthoc_ci(res));
    if !mode_uses_factor_target {
        return;
    }
    if !s.multifactor_columns.is_empty()
        && let Some(TableArchetype::MultipleVariables(mv)) = source_ds.map(|ds| &ds.archetype)
    {
        append_mv_factorial_control_clause(runs, s, mv, &res.analysis.level_numbering);
    } else if let Some(ctrl_idx) = s.multiplicity.effective_control_column() {
        append_grouped_factorial_control_clause(runs, s, ctrl_idx, res, source_ds);
    } else if let Some(pairs) = s.multiplicity.selected_pairs.as_deref() {
        let is_three_way = s.three_way;
        let factor_desc = match (is_three_way, s.control_factor) {
            (false, Some(0)) | (true, Some(2)) => "row-factor",
            (false, Some(1)) => "column-factor",
            _ => "factor",
        };
        runs.push(plain(format!(" Planned pairwise comparisons evaluated {} selected {factor_desc} pair(s).", pairs.len())));
    } else if let Some(target_f) = s.all_pairs_factor {
        append_grouped_factorial_all_pairs_target_clause(runs, s, target_f, source_ds);
    }
}

/// Name the terms of the fitted model when they are not simply all main effects and interactions.
fn append_fitted_terms(runs: &mut Vec<TextRun>, s: &FactorialAnovaSpec, res: &ResultSheet, rm_estimator: RmEstimator) {
    if s.multifactor_columns.is_empty()
        && s.three_way
        && rm_estimator == RmEstimator::ClassicalBalancedOls
        && s.formula.is_none()
        && s.max_interaction_order < 3
    {
        runs.push(plain(format!(
            " Classical balanced 3-way RM ANOVA fitted the full 3-way factorial model including the 3-way interaction (requested interaction-order limit of {} was overridden).",
            s.max_interaction_order
        )));
        return;
    }
    let reduced_order = s.multifactor_columns.is_empty() && s.max_interaction_order < if s.three_way { 3 } else { 2 };
    if s.formula.is_none() && !reduced_order {
        return;
    }
    let terms: Vec<String> = if res.is_computed_readable() {
        res.scalars.iter().filter_map(|sc| sc.key.strip_suffix(": F")).map(String::from).collect()
    } else {
        Vec::new()
    };
    if !terms.is_empty() {
        runs.push(plain(" The fitted model contained only these terms: "));
        push_code_list(runs, terms);
        runs.push(plain("."));
    } else if s.formula.is_some() {
        runs.push(plain(" An explicit model formula selects the main effects and interactions in the model."));
    }
}

fn extract_executed_factorial_control_target(res: &ResultSheet) -> Option<(usize, String)> {
    if !res.is_computed_readable() {
        return None;
    }
    for tab in &res.tabs {
        let target_f = if tab.id == "multiple-comparisons-factor-a" {
            Some(0)
        } else if tab.id == "multiple-comparisons-factor-b" {
            Some(1)
        } else if let Some(rest) = tab.id.strip_prefix("multiple-comparisons-factor-") {
            rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
        } else if let Some(rest) = tab.id.strip_prefix("multiple-comparisons-family-factor-") {
            rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
        } else if let Some(rest) = tab.id.strip_prefix("multiple-comparisons-per-slice-factor-") {
            rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
        } else {
            None
        };
        let Some(f_idx) = target_f else {
            continue;
        };
        for note in &tab.footnotes {
            if let Some(after) = note.split_once("against control level `").map(|(_, r)| r)
                && let Some((lbl, _)) = after.rsplit_once("` (index ")
            {
                return Some((f_idx, lbl.to_owned()));
            }
            if let Some(after) = note.split_once(" against `").map(|(_, r)| r)
                && let Some((lbl, _)) = after.rsplit_once('`')
            {
                return Some((f_idx, lbl.to_owned()));
            }
        }
    }
    None
}

fn append_grouped_factorial_control_clause(
    runs: &mut Vec<TextRun>,
    s: &FactorialAnovaSpec,
    ctrl_idx: usize,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
) {
    // CB-1555: Prefer the exact resolved factor & control label recorded on the computed result
    // sheet (after dropping blank rows and applying 3-way factor order). When uncomputed and
    // `control_factor` is `None`, emit no clause rather than guessing from raw table dimensions.
    let is_three_way = s.three_way;
    if let Some((target_f, ctrl_lbl)) = extract_executed_factorial_control_target(res) {
        if is_three_way {
            match target_f {
                2 => push_labeled_code(runs, " Control row-factor level for post-hoc comparisons: ", ctrl_lbl, "."),
                f => push_labeled_code(runs, &format!(" Control factor-{} level for post-hoc comparisons: ", f + 1), ctrl_lbl, "."),
            }
        } else {
            match target_f {
                0 => push_labeled_code(runs, " Control row-factor level for post-hoc comparisons: ", ctrl_lbl, "."),
                1 => push_labeled_code(runs, " Control column-factor level for post-hoc comparisons: ", ctrl_lbl, "."),
                f => push_labeled_code(runs, &format!(" Control factor-{} level for post-hoc comparisons: ", f + 1), ctrl_lbl, "."),
            }
        }
        return;
    }

    match s.control_factor {
        Some(0) if !is_three_way => {
            let ctrl_lbl = match source_ds.map(|ds| &ds.archetype) {
                Some(TableArchetype::Grouped(g)) => {
                    g.row_titles.get(ctrl_idx).filter(|t| !t.trim().is_empty()).cloned().unwrap_or_else(|| format!("Row {}", ctrl_idx + 1))
                }
                _ => format!("Level {}", ctrl_idx + 1),
            };
            push_labeled_code(runs, " Control row-factor level for post-hoc comparisons: ", ctrl_lbl, ".");
        }
        Some(1) if !is_three_way => {
            push_labeled_code(runs, " Control column-factor level for post-hoc comparisons: ", column_title_at(source_ds, ctrl_idx), ".");
        }
        Some(f) => runs.push(plain(format!(" Control level {} targeted factor {}.", ctrl_idx + 1, f + 1))),
        None => {}
    }
}

fn append_grouped_factorial_all_pairs_target_clause(runs: &mut Vec<TextRun>, s: &FactorialAnovaSpec, target_f: usize, source_ds: Option<&DataSheet>) {
    let is_three_way = s.three_way;
    let prefix = if s.comparison_family_mode == FactorialComparisonFamilyMode::Standard {
        " All-pairwise marginal-mean comparisons targeted"
    } else {
        " Simple-effect comparisons targeted"
    };
    let factor_desc: String = if is_three_way {
        match (target_f, source_ds.map(|ds| &ds.archetype)) {
            (0, Some(TableArchetype::Grouped(g))) => g
                .three_way_grouping
                .as_ref()
                .map(|t| t.factor_1_name.trim())
                .filter(|n| !n.is_empty())
                .map_or_else(|| String::from("Factor A"), str::to_owned),
            (1, Some(TableArchetype::Grouped(g))) => g
                .three_way_grouping
                .as_ref()
                .map(|t| t.factor_2_name.trim())
                .filter(|n| !n.is_empty())
                .map_or_else(|| String::from("Factor B"), str::to_owned),
            (2, _) => String::from("the row factor"),
            _ => String::from("the selected factor"),
        }
    } else {
        match target_f {
            0 => String::from("the row factor"),
            1 => String::from("the column factor"),
            _ => String::from("the selected factor"),
        }
    };
    runs.push(plain(format!("{prefix} {factor_desc} (factor {}).", target_f + 1)));
}

fn append_mv_factorial_control_clause(
    runs: &mut Vec<TextRun>,
    s: &FactorialAnovaSpec,
    mv: &curvebook_doc::MultipleVariablesTable,
    numbering: &[curvebook_doc::LevelNumbering],
) {
    let factor_levels: Vec<Vec<String>> = s
        .multifactor_columns
        .iter()
        .enumerate()
        .map(|(factor, &col_idx)| {
            // The stored numbers count the stored numbering.
            if let Some(stored) = numbering.get(factor).filter(|n| n.columns == [col_idx]) {
                return stored.labels();
            }
            mv.variables
                .get(col_idx)
                .map(|var| var.ordered_levels_with(&var.level_order).into_iter().map(|lv| lv.level).collect())
                .unwrap_or_default()
        })
        .collect();

    if let Some(ctrl_idx) = s.multiplicity.effective_control_column() {
        let (target_f, ctrl_lbl) = if let Some(f) = s.control_factor {
            let lbl = factor_levels.get(f).and_then(|lv| lv.get(ctrl_idx)).cloned().unwrap_or_else(|| format!("Level {}", ctrl_idx + 1));
            (f, lbl)
        } else if let Some((f, lbl)) =
            factor_levels.iter().enumerate().find_map(|(f, lv)| (lv.len() >= 2).then(|| lv.get(ctrl_idx).cloned().map(|lbl| (f, lbl))).flatten())
        {
            (f, lbl)
        } else {
            (0, format!("Level {}", ctrl_idx + 1))
        };
        push_labeled_code(runs, &format!(" Control factor-{} level for post-hoc comparisons: ", target_f + 1), ctrl_lbl, ".");
    } else if let Some(pairs) = s.multiplicity.selected_pairs.as_deref() {
        let (target_f, levels) = if let Some(f) = s.control_factor {
            (Some(f), factor_levels.get(f))
        } else if let Some((f, lv)) =
            factor_levels.iter().enumerate().find(|(_, lv)| lv.len() >= 2 && pairs.iter().all(|&(a, b)| lv.get(a).is_some() && lv.get(b).is_some()))
        {
            (Some(f), Some(lv))
        } else {
            (None, None)
        };
        let factor_desc = target_f.map_or_else(|| String::from("factor"), |f| format!("factor-{}", f + 1));
        push_selected_pairs_clause(
            runs,
            format!(" Planned pairwise comparisons evaluated {} selected {factor_desc} pair(s): ", pairs.len()),
            pairs,
            |idx| levels.and_then(|lv| lv.get(idx)).cloned().unwrap_or_else(|| format!("Level {}", idx + 1)),
        );
    } else if let Some(target_f) = s.all_pairs_factor {
        let prefix = if s.comparison_family_mode == FactorialComparisonFamilyMode::Standard {
            " All-pairwise marginal-mean comparisons targeted"
        } else {
            " Simple-effect comparisons targeted"
        };
        if let Some(title) = s.multifactor_columns.get(target_f).and_then(|&c| mv.variables.get(c)).map(|v| v.title.trim()).filter(|t| !t.is_empty())
        {
            push_labeled_code(runs, &format!("{prefix} factor "), title.to_owned(), &format!(" (factor {}).", target_f + 1));
        } else {
            runs.push(plain(format!("{prefix} factor {}.", target_f + 1)));
        }
    }
}

pub(crate) fn describe_nested(s: &NestedAnalysisSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let test_name = if s.two_group_t_test { "nested hierarchical t-test" } else { "nested hierarchical one-way ANOVA" };
    let df_lbl = df_method_label(s.df_method);
    let mut runs = vec![plain(format!(
        "Subcolumn technical/biological replicates nested within clusters were analyzed via a {test_name} (mixed-effects REML variance decomposition of cluster vs. residual variance with {df_lbl} denominator degrees of freedom). "
    ))];
    if s.two_group_t_test {
        runs.push(plain("Post-hoc pairwise comparisons were not computed because the nested t-test compares only two groups."));
        return vec![ReportBlock::Paragraph(runs)];
    }
    if s.multiplicity.method == MultiplicityMethod::None {
        runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
        return vec![ReportBlock::Paragraph(runs)];
    }
    let has_posthoc_tab = res.tabs.iter().any(|t| t.id == "multiple-comparisons" || t.id == "linear-trend");
    let fewer_than_three = if res.is_computed_readable() {
        !has_posthoc_tab
    } else if let Some(ds) = source_ds {
        let count = if res.analysis.selected_data_sets.is_empty() { ds.archetype.column_count() } else { res.analysis.selected_data_sets.len() };
        count < 3
    } else {
        false
    };
    if fewer_than_three {
        runs.push(plain("Post-hoc pairwise comparisons were not computed because fewer than three groups were analyzed."));
    } else if s.multiplicity.method == MultiplicityMethod::LinearTrend {
        runs.push(plain("A post-hoc test for linear trend across ordered group means was performed."));
    } else {
        append_control_clause(&mut runs, &s.multiplicity, source_ds);
        if s.multiplicity.effective_control_column().is_some() || s.multiplicity.selected_pairs.is_some() {
            runs.push(plain(" "));
        }
        let eff_mult = effective_multiplicity_spec(&s.multiplicity, res);
        runs.extend(describe_posthoc_with_dunnett_fallback(&eff_mult, res, result_has_posthoc_ci(res)));
    }
    vec![ReportBlock::Paragraph(runs)]
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DataSheet, FactorialAnovaSpec, GroupedTable, MultiplicityMethod, MultiplicitySpec, ProjectDocument, ResultSheet,
        SheetId, SubcolumnMode, TableArchetype, ThreeWayColumnGrouping,
    };

    use crate::{ReportFormat, generate_methods_report};

    #[test]
    fn f45_two_way_factorial_ignores_three_way_grouping_on_grouped_sheet() -> Result<(), Box<dyn std::error::Error>> {
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 2)?;
        grp.three_way_grouping = Some(ThreeWayColumnGrouping {
            factor_1_name: "Drug".into(),
            factor_2_name: "Dose".into(),
            factor_1_levels: ["A".into(), "B".into()],
            factor_2_levels: ["Low".into(), "High".into()],
        });
        let mut doc = ProjectDocument::new("TwoWayWithThreeWayMeta")?;
        doc.add_data_sheet(DataSheet::new("g-1", "G1", TableArchetype::Grouped(grp))?)?;

        let all_pairs_spec = AnalysisSpec::new(
            "fac-ap",
            "g-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                three_way: false,
                all_pairs_factor: Some(0),
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
                ..FactorialAnovaSpec::default()
            }),
        )?;
        doc.add_result_sheet(ResultSheet::new(all_pairs_spec)?)?;
        let ap_txt = generate_methods_report(&doc, &SheetId::new("fac-ap"), ReportFormat::PlainText)?;
        assert!(ap_txt.contains("targeted the row factor (factor 1)."), "2-way all_pairs_factor=0 must name row factor, not 3-way Drug: {ap_txt}");
        assert!(!ap_txt.contains("targeted Drug"), "{ap_txt}");

        let all_pairs_col_spec = AnalysisSpec::new(
            "fac-ap-col",
            "g-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                three_way: false,
                all_pairs_factor: Some(1),
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
                ..FactorialAnovaSpec::default()
            }),
        )?;
        doc.add_result_sheet(ResultSheet::new(all_pairs_col_spec)?)?;
        let ap_col_txt = generate_methods_report(&doc, &SheetId::new("fac-ap-col"), ReportFormat::PlainText)?;
        assert!(
            ap_col_txt.contains("targeted the column factor (factor 2)."),
            "2-way all_pairs_factor=1 must name column factor, not 3-way Dose: {ap_col_txt}"
        );
        assert!(!ap_col_txt.contains("targeted Dose"), "{ap_col_txt}");

        for (ctrl_factor, expected) in [(0, "selected row-factor pair(s)"), (1, "selected column-factor pair(s)")] {
            let id = format!("fac-sp-{ctrl_factor}");
            let sp_spec = AnalysisSpec::new(
                id.as_str(),
                "g-1",
                AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                    three_way: false,
                    control_factor: Some(ctrl_factor),
                    multiplicity: MultiplicitySpec {
                        method: MultiplicityMethod::Bonferroni,
                        selected_pairs: Some(vec![(0, 1)]),
                        ..MultiplicitySpec::default()
                    },
                    ..FactorialAnovaSpec::default()
                }),
            )?;
            doc.add_result_sheet(ResultSheet::new(sp_spec)?)?;
            let sp_txt = generate_methods_report(&doc, &SheetId::new(id), ReportFormat::PlainText)?;
            assert!(sp_txt.contains(expected), "2-way selected_pairs control_factor={ctrl_factor} must say '{expected}': {sp_txt}");
        }
        Ok(())
    }

    #[test]
    fn factorial_empty_cell_effect_size_text_does_not_claim_constant_response() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{ResultCell, ResultStatus, ResultTab, ResultTabKind};

        let grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
        let mut doc = ProjectDocument::new("FactorialEmptyCell")?;
        doc.add_data_sheet(DataSheet::new("g-empty", "GEmpty", TableArchetype::Grouped(grp))?)?;

        let empty_cell_spec = AnalysisSpec::new(
            "fac-empty-cell",
            "g-empty",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { compute_effect_sizes: true, ..FactorialAnovaSpec::default() }),
        )?;
        let mut empty_cell_res = ResultSheet::new(empty_cell_spec)?;
        empty_cell_res.status = ResultStatus::UpToDate;
        empty_cell_res.tabs.push(ResultTab {
            id: String::from("anova-table"),
            title: String::from("ANOVA table"),
            kind: ResultTabKind::AnovaTable,
            column_headers: vec![String::from("Source"), String::from("Partial eta squared")],
            row_labels: vec![String::from("Row Factor")],
            rows: vec![vec![ResultCell::Text(String::from("Row Factor")), ResultCell::Empty]],
            footnotes: Vec::new(),
        });
        doc.add_result_sheet(empty_cell_res)?;

        let empty_txt = generate_methods_report(&doc, &SheetId::new("fac-empty-cell"), ReportFormat::PlainText)?;
        assert!(
            !empty_txt.contains("response does not vary"),
            "blank effect sizes from an empty cell must not claim the response does not vary: {empty_txt}"
        );
        assert!(
            empty_txt.contains("could not be computed for this design"),
            "blank effect sizes from an empty cell must explain they could not be computed for this design: {empty_txt}"
        );

        let const_spec = AnalysisSpec::new(
            "fac-constant",
            "g-empty",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { compute_effect_sizes: true, ..FactorialAnovaSpec::default() }),
        )?;
        let mut const_res = ResultSheet::new(const_spec)?;
        const_res.status = ResultStatus::UpToDate;
        const_res.tabs.push(ResultTab {
            id: String::from("anova-table"),
            title: String::from("ANOVA table"),
            kind: ResultTabKind::AnovaTable,
            column_headers: vec![String::from("Source"), String::from("Partial eta squared")],
            row_labels: vec![String::from("Row Factor")],
            rows: vec![vec![ResultCell::Text(String::from("Row Factor")), ResultCell::Empty]],
            footnotes: vec![String::from("The response does not vary across observations.")],
        });
        doc.add_result_sheet(const_res)?;

        let const_txt = generate_methods_report(&doc, &SheetId::new("fac-constant"), ReportFormat::PlainText)?;
        assert!(
            const_txt.contains("because the response does not vary"),
            "constant-response factorial fit must still report the constant-response reason: {const_txt}"
        );
        Ok(())
    }
}
