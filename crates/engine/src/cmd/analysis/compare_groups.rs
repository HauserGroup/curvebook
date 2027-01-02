//! Two-group tests, one-way/factorial/nested ANOVA, ANCOVA, multiplicity, and contingency commands.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AncovaSpec, CmhSpec, ContingencyMethod, ContingencySpec, DataSheet, ExpectedInputMode, FactorialAnovaSpec,
    KappaWeighting, LeveneCenter, LeveneTestSpec, MultipleRowTestsSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec,
    NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResultSheet, RmSphericityCorrection, SumOfSquaresType,
    SurvivalAnalysisSpec, TableArchetype, TwoGroupMethod, TwoGroupSpec, VariableRole,
};
use serde_json::Value;

use super::super::helpers::{bad_input, parse_serde_enum};
use super::super::params::deserialize_strict;
use super::descriptive::validate_bootstrap_ci_spec;
use super::{
    apply_bool_opt_checked, apply_enum_field, apply_opt_enum_field, apply_usize_field, is_mv_numeric_var, norm_alnum_lower, opt_bool_checked,
    opt_f64_checked, parse_usize_json_value,
};
use crate::EngineError;

pub(super) fn validate_multiple_row_tests_spec(source_ds: &DataSheet, spec: &AnalysisSpec) -> Result<(), EngineError> {
    let AnalysisKind::MultipleRowTTests(mr) = &spec.kind else {
        return Ok(());
    };
    match &source_ds.archetype {
        TableArchetype::Grouped(g) => validate_grouped_or_xy_row_tests("Grouped", g.data_sets.len(), &spec.selected_data_sets, mr.is_paired()),
        TableArchetype::Xy(xy) => validate_grouped_or_xy_row_tests("XY", xy.data_sets.len(), &spec.selected_data_sets, mr.is_paired()),
        TableArchetype::Column(col) => {
            let count = if spec.selected_data_sets.is_empty() { col.data_sets.len() } else { spec.selected_data_sets.len() };
            if mr.is_paired() && !count.is_multiple_of(2) {
                return Err(bad_input(format!("paired row-wise tests on Column tables require an even number of selected columns (got {count})")));
            }
            Ok(())
        }
        TableArchetype::MultipleVariables(mv) => {
            let count = if spec.selected_data_sets.is_empty() {
                mv.variables.iter().filter(|v| !matches!(v.role, VariableRole::Categorical | VariableRole::Label)).count()
            } else {
                spec.selected_data_sets.iter().filter(|&&i| mv.variables.get(i).is_some_and(super::is_mv_numeric_var)).count()
            };
            if mr.is_paired() && !count.is_multiple_of(2) {
                return Err(bad_input(format!(
                    "paired row-wise tests on Multiple Variables tables require an even number of numeric columns (got {count})"
                )));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_grouped_or_xy_row_tests(label: &str, total: usize, selected: &[usize], paired: bool) -> Result<(), EngineError> {
    let count = if selected.is_empty() { total } else { selected.len() };
    if paired && count != 2 {
        return Err(bad_input(format!("paired row-wise tests on {label} tables require exactly 2 data sets (`selected_data_sets`), got {count}")));
    }
    if !selected.is_empty() && count != 2 {
        return Err(bad_input(format!(
            "explicit `selected_data_sets` for multiple row tests on {label} tables must select 2 data sets, got {count}"
        )));
    }
    Ok(())
}

pub(super) fn validate_compare_groups_spec_semantics(spec: &AnalysisSpec) -> Result<(), EngineError> {
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(tg) => validate_two_group_spec_semantics(tg),
        AnalysisKind::OneWayAnova(spec) => {
            if !spec.trim_proportion.is_finite() || !(0.0..0.5).contains(&spec.trim_proportion) {
                return Err(bad_input(format!("OneWayAnova `trim_proportion` ({}) must be finite and lie in [0.0, 0.5)", spec.trim_proportion)));
            }
            validate_multiplicity_spec_semantics(&spec.multiplicity, true, true)
        }
        AnalysisKind::Ancova(spec) => validate_multiplicity_spec_semantics(&spec.multiplicity, true, true),
        AnalysisKind::FactorialAnova(spec) => validate_multiplicity_spec_semantics(&spec.multiplicity, true, true),
        AnalysisKind::NestedComparison(spec) => validate_multiplicity_spec_semantics(&spec.multiplicity, true, true),
        AnalysisKind::MultipleRowTTests(spec) => {
            if spec.nonparametric && !spec.lognormal_mode.is_none() {
                return Err(bad_input("nonparametric row-wise rank tests cannot be combined with lognormal or ratio-paired parametric tests"));
            }
            validate_multiplicity_spec_semantics(&spec.multiplicity, false, false)
        }
        AnalysisKind::Contingency(spec) => validate_contingency_spec_semantics(spec),
        _ => Ok(()),
    }
}

fn validate_two_group_spec_semantics(spec: &TwoGroupSpec) -> Result<(), EngineError> {
    if !spec.trim_proportion.is_finite() || !(0.0..0.5).contains(&spec.trim_proportion) {
        return Err(bad_input(format!("TwoGroupComparison `trim_proportion` ({}) must be finite and lie in [0.0, 0.5)", spec.trim_proportion)));
    }
    if spec.method.is_one_sample() {
        validate_multiplicity_spec_semantics(&spec.multiplicity, false, false)?;
        curvebook_stats::multiplicity::validate_raw_p_procedure(spec.multiplicity.method.into())
            .map_err(|e| bad_input(format!("one-sample `multiplicity`: {e}")))?;
    }
    if let Some(count) = spec.permutation_count
        && !(curvebook_stats::two_group::BRUNNER_MUNZEL_MIN_PERMUTATIONS..=curvebook_stats::two_group::BRUNNER_MUNZEL_MAX_PERMUTATIONS)
            .contains(&count)
    {
        return Err(bad_input(format!(
            "`permutation_count` must be between {} and {} (got {count})",
            curvebook_stats::two_group::BRUNNER_MUNZEL_MIN_PERMUTATIONS,
            curvebook_stats::two_group::BRUNNER_MUNZEL_MAX_PERMUTATIONS
        )));
    }
    if let Some(ref eq) = spec.equivalence {
        if !eq.lower.is_finite() || !eq.upper.is_finite() {
            return Err(bad_input("`equivalence` lower and upper bounds must be finite numbers"));
        }
        if eq.lower >= eq.upper {
            return Err(bad_input(format!("`equivalence.lower` ({}) must be strictly less than `equivalence.upper` ({})", eq.lower, eq.upper)));
        }
        if !curvebook_stats::two_group::two_group_method_supports_tost(spec.method) {
            return Err(bad_input("`equivalence` (TOST) is only supported for UnpairedT, WelchT, PairedT, and OneSampleT"));
        }
        if let Some(ref reason) = eq.reason {
            curvebook_doc::validate_title(reason)?;
        }
    }
    if let Some(boot) = spec.bootstrap_ci {
        validate_bootstrap_ci_spec(boot)?;
        if !curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(spec.method) {
            return Err(bad_input("`bootstrap_ci` is only supported for two-group comparisons (not one-sample tests)"));
        }
    }
    if let Some(bf) = spec.bayes_factor {
        if matches!(spec.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT) {
            return Err(bad_input("`bayes_factor` is not supported for Welch unequal-variance t-tests (no standard JZS form)"));
        }
        if !curvebook_stats::two_group::two_group_method_supports_jzs_bayes_factor(spec.method) {
            return Err(bad_input("`bayes_factor` is only supported for one-sample, paired, and pooled unpaired Student t-tests"));
        }
        if !bf.prior_scale_r.is_finite() || bf.prior_scale_r <= 0.0 {
            return Err(bad_input("`bayes_factor.prior_scale_r` must be a finite number strictly greater than 0"));
        }
    }
    Ok(())
}

fn validate_selected_pairs_list(pairs: &[(usize, usize)]) -> Result<(), EngineError> {
    if pairs.is_empty() {
        return Err(bad_input("`selected_pairs` must contain at least one pair"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for &(a, b) in pairs {
        if a == b {
            return Err(bad_input(format!("`selected_pairs` cannot contain self-pair [{a}, {b}]")));
        }
        if !seen.insert((a.min(b), a.max(b))) {
            return Err(bad_input(format!("`selected_pairs` contains duplicate pair [{a}, {b}]")));
        }
    }
    Ok(())
}

pub(super) fn validate_multiplicity_spec_semantics(
    mult: &MultiplicitySpec,
    allow_selected_pairs: bool,
    allow_control_column: bool,
) -> Result<(), EngineError> {
    if !mult.threshold.is_finite() || mult.threshold <= 0.0 || mult.threshold >= 1.0 {
        return Err(bad_input("`multiplicity.threshold` / `alpha` must lie strictly in (0, 1)"));
    }
    if !allow_control_column && (mult.control_column.is_some() || matches!(mult.method, MultiplicityMethod::Dunnett { .. })) {
        return Err(bad_input("`control_column` and `Dunnett` are not supported for this analysis kind"));
    }
    if let Some(pairs) = mult.selected_pairs.as_deref() {
        if !allow_selected_pairs {
            return Err(bad_input("`selected_pairs` is not supported for this analysis kind"));
        }
        if mult.effective_control_column().is_some() {
            return Err(bad_input("`selected_pairs` cannot be combined with `control_column` or `Dunnett`"));
        }
        if !MultiplicitySpec::supports_selected_pairs(mult.method) {
            return Err(bad_input(
                "`selected_pairs` is only supported for Bonferroni, Sidak, HolmBonferroni, Hochberg, Hommel, HolmSidak, DunnRankSum, FisherLsd, Scheffe, DunnettT3, TamhaneT2, or FDR multiplicity methods",
            ));
        }
        validate_selected_pairs_list(pairs)?;
    }
    if let MultiplicityMethod::Dunnett { control_column } = mult.method {
        if let Some(extra) = mult.control_column
            && extra != control_column
        {
            return Err(bad_input("`control_column` disagrees with Dunnett control index"));
        }
    } else if mult.control_column.is_some() && !MultiplicitySpec::supports_control_column(mult.method) {
        return Err(bad_input(CONTROL_COLUMN_UNSUPPORTED_MSG));
    }
    Ok(())
}

const CONTROL_COLUMN_UNSUPPORTED_MSG: &str = "`control_column` is only supported for Dunnett, Bonferroni, Sidak, HolmBonferroni, Hochberg, Hommel, HolmSidak, DunnRankSum, FisherLsd, Scheffe, DunnettT3, TamhaneT2, or FDR multiplicity methods";

fn select_default_mv_response_col(mv: &MultipleVariablesTable, candidates: &[usize]) -> Option<usize> {
    if candidates.len() <= 1 {
        return candidates.first().copied();
    }
    let active: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&idx| mv.variables.get(idx).is_some_and(|v| v.cells.iter().any(|c| c.active_number().is_some())))
        .collect();
    active
        .iter()
        .copied()
        .rfind(|&idx| mv.variables.get(idx).is_some_and(|v| v.role == VariableRole::Calculated))
        .or_else(|| active.last().copied())
        .or_else(|| candidates.last().copied())
}

pub(super) fn persist_mv_two_group_defaults(mv: &MultipleVariablesTable, selected: &mut Vec<usize>, tg: &mut TwoGroupSpec) {
    let n_vars = mv.variables.len();
    let pool: Vec<usize> = if selected.is_empty() { (0..n_vars).collect() } else { selected.iter().copied().filter(|&i| i < n_vars).collect() };
    if matches!(tg.method, TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. }) {
        if tg.mv_response_column.is_none() && selected.is_empty() {
            let num_cols: Vec<usize> = pool.into_iter().filter(|&i| mv.variables.get(i).is_some_and(is_mv_numeric_var)).collect();
            if let Some(&first_num) = num_cols.first() {
                *selected = vec![first_num];
            }
        }
        return;
    }
    if tg.mv_group_column.is_some() || tg.mv_response_column.is_some() {
        if tg.mv_group_column.is_some_and(|g| g >= n_vars) || tg.mv_response_column.is_some_and(|r| r >= n_vars) {
            return;
        }
        if tg.mv_group_column.is_none() {
            let cat_cands: Vec<usize> = pool
                .iter()
                .copied()
                .filter(|&i| Some(i) != tg.mv_response_column && mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
                .collect();
            if let [only] = cat_cands.as_slice() {
                tg.mv_group_column = Some(*only);
            }
        }
        if tg.mv_response_column.is_none()
            && let Some(g_col) = tg.mv_group_column
        {
            let num_cands: Vec<usize> = pool.into_iter().filter(|&i| i != g_col && mv.variables.get(i).is_some_and(is_mv_numeric_var)).collect();
            tg.mv_response_column = select_default_mv_response_col(mv, &num_cands);
        }
        return;
    }
    let cat_cols: Vec<usize> = pool.iter().copied().filter(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical)).collect();
    let num_cols: Vec<usize> = pool.iter().copied().filter(|&i| mv.variables.get(i).is_some_and(is_mv_numeric_var)).collect();
    if let [only_cat] = cat_cols.as_slice()
        && let Some(r_col) = select_default_mv_response_col(mv, &num_cols)
    {
        tg.mv_group_column = Some(*only_cat);
        tg.mv_response_column = Some(r_col);
    } else if selected.is_empty()
        && let [first, second, ..] = num_cols.as_slice()
    {
        *selected = vec![*first, *second];
    }
}

pub(super) fn validate_two_group_selected_columns(source_ds: &DataSheet, spec: &AnalysisSpec) -> Result<(), EngineError> {
    let AnalysisKind::TwoGroupComparison(tg) = &spec.kind else {
        return Ok(());
    };
    if spec.selected_data_sets.is_empty() {
        return Ok(());
    }
    let is_one_sample = tg.method.is_one_sample();
    match &source_ds.archetype {
        TableArchetype::Column(_) => {
            if !is_one_sample && spec.selected_data_sets.len() != 2 {
                return Err(bad_input(format!(
                    "`selected_data_sets` for two-group/one-sample test `{:?}` on Column tables must select exactly 2 column(s) (got {})",
                    tg.method,
                    spec.selected_data_sets.len()
                )));
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            if is_one_sample {
                if let Some(resp_col) = tg.mv_response_column {
                    if spec.selected_data_sets.as_slice() != [resp_col] {
                        return Err(bad_input(format!(
                            "`selected_data_sets` {:?} conflicts with `mv_response_column` ({resp_col})",
                            spec.selected_data_sets
                        )));
                    }
                } else {
                    let num_count = spec.selected_data_sets.iter().filter(|&&i| mv.variables.get(i).is_some_and(is_mv_numeric_var)).count();
                    if num_count == 0 {
                        return Err(bad_input(format!(
                            "`selected_data_sets` for `{:?}` on Multiple Variables tables must select at least 1 numeric column (got 0)",
                            tg.method,
                        )));
                    }
                }
            } else if tg.mv_group_column.is_some() || tg.mv_response_column.is_some() {
                let mut expected: Vec<usize> = Vec::with_capacity(2);
                if let Some(g) = tg.mv_group_column {
                    expected.push(g);
                }
                if let Some(r) = tg.mv_response_column {
                    expected.push(r);
                }
                let extras = spec.selected_data_sets.iter().any(|c| !expected.contains(c));
                let missing = expected.iter().any(|c| !spec.selected_data_sets.contains(c));
                if extras || missing {
                    return Err(bad_input(format!(
                        "`selected_data_sets` {:?} does not match the two-group columns (group={:?}, response={:?})",
                        spec.selected_data_sets, tg.mv_group_column, tg.mv_response_column
                    )));
                }
            } else {
                let cat_count =
                    spec.selected_data_sets.iter().filter(|&&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical)).count();
                let num_count = spec.selected_data_sets.iter().filter(|&&i| mv.variables.get(i).is_some_and(is_mv_numeric_var)).count();
                if cat_count == 0 && num_count != 2 {
                    return Err(bad_input(format!(
                        "`selected_data_sets` for `{:?}` on Multiple Variables tables without a categorical grouping column must select exactly 2 numeric columns (got {num_count})",
                        tg.method,
                    )));
                }
                if cat_count >= 1 && (cat_count != 1 || num_count != 1) {
                    return Err(bad_input(format!(
                        "`selected_data_sets` for `{:?}` on Multiple Variables tables with a categorical grouping column must select 1 categorical and 1 numeric column (got {cat_count} categorical, {num_count} numeric)",
                        tg.method,
                    )));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) const MULTIPLICITY_GATED_KEYS: &[&str] = &["multiplicity", "report_confidence_intervals", "control_column", "selected_pairs"];

pub(super) fn is_key_allowed_for_multiplicity(mult: &MultiplicitySpec, key: &str, allow_selected_pairs: bool, allow_control_column: bool) -> bool {
    matches!(key, "multiplicity" | "report_confidence_intervals" | "alpha")
        || (allow_control_column && MultiplicitySpec::supports_control_column(mult.method) && key == "control_column")
        || (allow_selected_pairs && MultiplicitySpec::supports_selected_pairs(mult.method) && key == "selected_pairs")
}

pub(super) fn is_key_allowed_for_compare_groups(kind: &AnalysisKind, key: &str, desc_accepts: &dyn Fn(&str) -> bool) -> bool {
    match kind {
        AnalysisKind::TwoGroupComparison(tg) => {
            (!matches!(
                key,
                "method"
                    | "hypothetical"
                    | "multiplicity"
                    | "alpha"
                    | "trim_proportion"
                    | "paired_trimmed_estimand"
                    | "permutation_p"
                    | "permutation_count"
                    | "permutation_seed"
            ) && desc_accepts(key))
                || key == "one_tailed"
                || (tg.method.is_one_sample() && matches!(key, "hypothetical" | "multiplicity" | "alpha"))
                || (matches!(tg.method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT) && key == "trim_proportion")
                || (matches!(tg.method, TwoGroupMethod::PairedYuenT) && key == "paired_trimmed_estimand")
                || (matches!(tg.method, TwoGroupMethod::BrunnerMunzel) && matches!(key, "permutation_p" | "permutation_count" | "permutation_seed"))
        }
        AnalysisKind::Contingency(c) => {
            (!matches!(key, "yates_continuity" | "weighting") && desc_accepts(key))
                || (matches!(c.method, ContingencyMethod::PearsonChiSquare { .. }) && key == "yates_continuity")
                || (matches!(c.method, ContingencyMethod::CohenKappa { .. }) && key == "weighting")
        }
        AnalysisKind::MultipleRowTTests(mr) => {
            (!MULTIPLICITY_GATED_KEYS.contains(&key) && desc_accepts(key)) || is_key_allowed_for_multiplicity(&mr.multiplicity, key, false, false)
        }
        AnalysisKind::OneWayAnova(spec) => {
            (!MULTIPLICITY_GATED_KEYS.contains(&key)
                && !matches!(
                    key,
                    "method"
                        | "geisser_greenhouse"
                        | "sphericity_correction"
                        | "mixed_effects_reml"
                        | "df_method"
                        | "residual_covariance"
                        | "trim_proportion"
                )
                && desc_accepts(key))
                || (matches!(spec.method, OneWayMethod::RepeatedMeasures | OneWayMethod::LognormalRepeatedMeasures)
                    && matches!(key, "geisser_greenhouse" | "sphericity_correction" | "mixed_effects_reml" | "df_method" | "residual_covariance"))
                || (matches!(spec.method, OneWayMethod::TrimmedMeansAnova) && key == "trim_proportion")
                || is_key_allowed_for_multiplicity(&spec.multiplicity, key, true, true)
        }
        AnalysisKind::Ancova(AncovaSpec { multiplicity, .. })
        | AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity, .. })
        | AnalysisKind::NestedComparison(NestedAnalysisSpec { multiplicity, .. }) => {
            (!MULTIPLICITY_GATED_KEYS.contains(&key) && desc_accepts(key)) || is_key_allowed_for_multiplicity(multiplicity, key, true, true)
        }
        _ => desc_accepts(key),
    }
}

pub(super) fn resolve_two_group_or_anova_shorthand(name: &str, params: &Value) -> Result<Option<AnalysisKind>, EngineError> {
    let hyp_opt = opt_f64_checked(params, "hypothetical")?;
    let hyp = hyp_opt.unwrap_or(0.0);
    let kind = match name {
        "t_test" => AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()),
        "unpaired_t" | "unpaired_t_test" | "student_t" => two_group_kind(TwoGroupMethod::UnpairedT),
        "welch_t" | "welch_t_test" => two_group_kind(TwoGroupMethod::WelchT),
        "paired_t" | "paired_t_test" => two_group_kind(TwoGroupMethod::PairedT),
        "ratio_paired_t" => two_group_kind(TwoGroupMethod::RatioPairedT),
        "lognormal_t" | "lognormal_unpaired_t" => two_group_kind(TwoGroupMethod::LognormalUnpairedT),
        "lognormal_welch_t" => two_group_kind(TwoGroupMethod::LognormalWelchT),
        "yuen_t" | "yuen" | "yuen_test" => two_group_kind(TwoGroupMethod::YuenT),
        "paired_yuen_t" | "paired_yuen" | "yuen_paired" => two_group_kind(TwoGroupMethod::PairedYuenT),
        "mann_whitney" | "mann_whitney_u" => two_group_kind(TwoGroupMethod::MannWhitneyU),
        "brunner_munzel" => two_group_kind(TwoGroupMethod::BrunnerMunzel),
        "wilcoxon" | "wilcoxon_matched_pairs" | "wilcoxon_signed_rank" => two_group_kind(TwoGroupMethod::WilcoxonSignedRank),
        "paired_sign_test" | "paired_sign" | "sign_test" => two_group_kind(TwoGroupMethod::PairedSignTest),
        "kolmogorov_smirnov" | "ks" | "ks_two_sample" => two_group_kind(TwoGroupMethod::KolmogorovSmirnov),
        "one_sample_t" => two_group_kind(TwoGroupMethod::OneSampleT { hypothetical: hyp }),
        "one_sample_wilcoxon" => two_group_kind(TwoGroupMethod::OneSampleWilcoxon { hypothetical: hyp }),
        "one_sample_ratio_t" => two_group_kind(TwoGroupMethod::OneSampleRatioT { hypothetical: hyp_opt.unwrap_or(1.0) }),
        "shift_function" | "doksum_shift_function" => two_group_kind(TwoGroupMethod::ShiftFunction),
        "ordinary_one_way_anova" | "ordinary_anova" => AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::OrdinaryAnova)),
        "one_way_anova" | "anova" => AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()),
        "welch_anova" => AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::WelchAnova)),
        "brown_forsythe" | "brown_forsythe_and_welch" => AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::BrownForsytheAndWelch)),
        "rm_one_way_anova" | "repeated_measures_anova" => {
            let gg = opt_bool_checked(params, "geisser_greenhouse")?.unwrap_or(true);
            let mut spec = default_one_way_anova(OneWayMethod::RepeatedMeasures);
            spec.sphericity_correction = if gg { RmSphericityCorrection::GreenhouseGeisser } else { RmSphericityCorrection::None };
            AnalysisKind::OneWayAnova(spec)
        }
        "kruskal_wallis" => AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::KruskalWallis)),
        "friedman" => AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::Friedman)),
        "lognormal_one_way_anova" => AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::LognormalOrdinary)),
        "lognormal_welch_anova" | "lognormal_welch" => AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::LognormalWelch)),
        "lognormal_welch_bf" => AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::LognormalWelchBf)),
        "lognormal_rm_anova" => {
            let gg = opt_bool_checked(params, "geisser_greenhouse")?.unwrap_or(true);
            let mut spec = default_one_way_anova(OneWayMethod::LognormalRepeatedMeasures);
            spec.sphericity_correction = if gg { RmSphericityCorrection::GreenhouseGeisser } else { RmSphericityCorrection::None };
            AnalysisKind::OneWayAnova(spec)
        }
        "trimmed_means_anova" | "trimmed_anova" | "yuen_anova" | "t1way" => {
            AnalysisKind::OneWayAnova(default_one_way_anova(OneWayMethod::TrimmedMeansAnova))
        }
        "two_way_anova" | "factorial_anova" => AnalysisKind::FactorialAnova(default_factorial_anova(false)),
        "three_way_anova" => AnalysisKind::FactorialAnova(default_factorial_anova(true)),
        _ => return Ok(None),
    };
    Ok(Some(kind))
}

pub(super) fn resolve_compare_groups_shorthand(name: &str) -> Option<AnalysisKind> {
    let kind = match name {
        "nested_t" | "nested_anova" | "nested" => {
            AnalysisKind::NestedComparison(NestedAnalysisSpec { two_group_t_test: name == "nested_t", ..NestedAnalysisSpec::default() })
        }
        "multiple_row_t_tests" | "stats.multiple_row_t_tests" | "multiple_row_tests" | "multiple_t_tests" => {
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())
        }
        "contingency"
        | "chi_square"
        | "fisher_exact"
        | "barnard_exact"
        | "stats.barnard_exact"
        | "cohen_kappa"
        | "kappa"
        | "fleiss_kappa"
        | "exact_binomial"
        | "binomial" => {
            let method = match name {
                "fisher_exact" => ContingencyMethod::FisherExact,
                "barnard_exact" | "stats.barnard_exact" => ContingencyMethod::BarnardExact,
                "cohen_kappa" | "kappa" => ContingencyMethod::CohenKappa { weighting: KappaWeighting::default() },
                "fleiss_kappa" => ContingencyMethod::FleissKappa,
                "exact_binomial" | "binomial" => ContingencyMethod::ExactBinomial,
                _ => ContingencyMethod::PearsonChiSquare { yates_continuity: false },
            };
            AnalysisKind::Contingency(ContingencySpec { method, ..ContingencySpec::default() })
        }
        "levene_mean" => AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Mean }),
        "levene"
        | "levene_test"
        | "stats.levene"
        | "levene_median"
        | "brown_forsythe_variance"
        | "brown_forsythe_levene"
        | "variance_homogeneity"
        | "equal_variance_test" => AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Median }),
        "ancova" | "stats.ancova" | "general_ancova" | "one_way_ancova" | "analysis_of_covariance" => AnalysisKind::Ancova(AncovaSpec::default()),
        "cmh" | "cochran_mantel_haenszel" | "mantel_haenszel" | "stratified_contingency" | "stats.cmh" => {
            AnalysisKind::CochranMantelHaenszel(CmhSpec::default())
        }
        _ => return None,
    };
    Some(kind)
}

pub(super) fn apply_compare_groups_overrides(kind: &mut AnalysisKind, norm: &Value) -> Result<(), EngineError> {
    match kind {
        AnalysisKind::TwoGroupComparison(spec) => {
            let has_two_tailed = opt_bool_checked(norm, "two_tailed")?;
            let has_one_tailed = opt_bool_checked(norm, "one_tailed")?;
            if let (Some(tt), Some(ot)) = (has_two_tailed, has_one_tailed)
                && tt == ot
            {
                return Err(bad_input("`two_tailed` and `one_tailed` contradict each other")
                    .with_remediation("Supply only one of `two_tailed`, `one_tailed`, or `alternative`."));
            }
            let explicit_tailed = has_two_tailed.or_else(|| has_one_tailed.map(|ot| !ot));
            if let Some(two_tailed) = explicit_tailed {
                spec.two_tailed = two_tailed;
            }
            if let Some(alt_val) = norm.get("alternative") {
                apply_opt_enum_field(norm, "alternative", &mut spec.alternative, "`alternative`")?;
                if let Some(alt) = spec.alternative {
                    let alt_is_two_sided = matches!(alt, curvebook_doc::analysis::AlternativeHypothesis::TwoSided);
                    if let Some(two_tailed) = explicit_tailed {
                        if two_tailed != alt_is_two_sided {
                            return Err(bad_input(format!("`two_tailed: {two_tailed}` conflicts with `alternative: {alt:?}`")).with_remediation(
                                "Set `two_tailed` / `one_tailed` consistently with `alternative`, or omit the boolean tail flag.",
                            ));
                        }
                    } else {
                        spec.two_tailed = alt_is_two_sided;
                    }
                } else if alt_val.is_null() && explicit_tailed.is_none() {
                    spec.two_tailed = true;
                }
            } else if explicit_tailed.is_some() {
                spec.alternative = None;
            }
            apply_opt_enum_field(norm, "difference_direction", &mut spec.difference_direction, "`difference_direction`")?;
            if let Some(tp) = opt_f64_checked(norm, "trim_proportion")? {
                spec.trim_proportion = tp;
            }
            apply_enum_field(norm, "paired_trimmed_estimand", &mut spec.paired_trimmed_estimand, "`paired_trimmed_estimand`")?;
            if let Some(h) = opt_f64_checked(norm, "hypothetical")? {
                match &mut spec.method {
                    TwoGroupMethod::OneSampleT { hypothetical }
                    | TwoGroupMethod::OneSampleWilcoxon { hypothetical }
                    | TwoGroupMethod::OneSampleRatioT { hypothetical } => {
                        *hypothetical = h;
                    }
                    _ => {}
                }
            }
            if spec.method.is_one_sample() {
                apply_multiplicity_override(&mut spec.multiplicity, norm, false, false)?;
            }
        }
        AnalysisKind::MultipleRowTTests(spec) => {
            apply_enum_field(norm, "lognormal_mode", &mut spec.lognormal_mode, "`lognormal_mode`")?;
            apply_opt_enum_field(norm, "difference_direction", &mut spec.difference_direction, "`difference_direction`")?;
            apply_multiplicity_override(&mut spec.multiplicity, norm, false, false)?;
        }
        AnalysisKind::OneWayAnova(spec) => {
            if matches!(spec.method, OneWayMethod::RepeatedMeasures | OneWayMethod::LognormalRepeatedMeasures) {
                if let Some(sph_val) = norm.get("sphericity_correction") {
                    if sph_val.is_null() {
                        spec.sphericity_correction = RmSphericityCorrection::None;
                    } else {
                        apply_enum_field(norm, "sphericity_correction", &mut spec.sphericity_correction, "`sphericity_correction`")?;
                    }
                } else if let Some(gg) = opt_bool_checked(norm, "geisser_greenhouse")? {
                    spec.sphericity_correction = if gg { RmSphericityCorrection::GreenhouseGeisser } else { RmSphericityCorrection::None };
                }
            }
            if let Some(tp) = opt_f64_checked(norm, "trim_proportion")? {
                spec.trim_proportion = tp;
            }
            apply_enum_field(norm, "df_method", &mut spec.df_method, "`df_method`")?;
            apply_enum_field(norm, "residual_covariance", &mut spec.residual_covariance, "`residual_covariance`")?;
            let is_new_kind = norm.get("kind").is_some();
            let has_explicit_mult = norm.get("multiplicity").is_some_and(|v| !v.is_null());
            if is_new_kind && !has_explicit_mult {
                if let Some(ctrl_val) = norm.get("control_column")
                    && !ctrl_val.is_null()
                    && !norm.get("selected_pairs").is_some_and(|v| !v.is_null())
                {
                    let ctrl = parse_usize_json_value(ctrl_val, "control_column")?;
                    let mut vs_ctrl = spec.method.default_vs_control_multiplicity(ctrl);
                    vs_ctrl.threshold = spec.multiplicity.threshold;
                    vs_ctrl.report_confidence_intervals = spec.multiplicity.report_confidence_intervals;
                    spec.multiplicity = vs_ctrl;
                } else if norm.get("selected_pairs").is_some_and(|v| !v.is_null())
                    && !MultiplicitySpec::supports_selected_pairs(spec.multiplicity.method)
                {
                    spec.multiplicity.method = if matches!(spec.method, OneWayMethod::KruskalWallis | OneWayMethod::Friedman) {
                        MultiplicityMethod::DunnRankSum
                    } else {
                        MultiplicityMethod::HolmBonferroni
                    };
                }
            }
            apply_multiplicity_override(&mut spec.multiplicity, norm, true, true)?;
            if let Some(val) = norm.get("reference_group") {
                spec.reference_group = if val.is_null() {
                    None
                } else {
                    Some(serde_json::from_value(val.clone()).map_err(|e| bad_input(format!("invalid `reference_group`: {e}")))?)
                };
            }
        }
        AnalysisKind::Ancova(spec) => {
            apply_enum_field(norm, "ss_type", &mut spec.ss_type, "ANCOVA `ss_type`")?;
            apply_multiplicity_override(&mut spec.multiplicity, norm, true, true)?;
        }
        AnalysisKind::NestedComparison(spec) => {
            apply_enum_field(norm, "df_method", &mut spec.df_method, "`df_method`")?;
            apply_opt_enum_field(norm, "difference_direction", &mut spec.difference_direction, "`difference_direction`")?;
            apply_multiplicity_override(&mut spec.multiplicity, norm, true, true)?;
        }
        AnalysisKind::FactorialAnova(spec) => {
            apply_enum_field(norm, "ss_type", &mut spec.ss_type, "`ss_type`")?;
            apply_enum_field(norm, "repeated_measures", &mut spec.repeated_measures, "`repeated_measures`")?;
            apply_enum_field(norm, "df_method", &mut spec.df_method, "`df_method`")?;
            apply_enum_field(norm, "residual_covariance", &mut spec.residual_covariance, "`residual_covariance`")?;
            apply_enum_field(norm, "sphericity_correction", &mut spec.sphericity_correction, "`sphericity_correction`")?;
            apply_enum_field(norm, "reml_zero_variance_policy", &mut spec.reml_zero_variance_policy, "`reml_zero_variance_policy`")?;
            apply_enum_field(norm, "comparison_family_mode", &mut spec.comparison_family_mode, "`comparison_family_mode`")?;
            let is_new_shorthand = norm.get("kind").is_some_and(|v| !v.is_object());
            let has_explicit_mult = norm.get("multiplicity").is_some_and(|v| !v.is_null());
            let has_explicit_family = norm.get("comparison_family_mode").is_some_and(|v| !v.is_null());
            let opted_into_question = norm.get("control_column").is_some_and(|v| !v.is_null())
                || norm.get("selected_pairs").is_some_and(|v| !v.is_null())
                || norm.get("all_pairs_factor").is_some_and(|v| !v.is_null());
            if is_new_shorthand && !has_explicit_mult && opted_into_question && spec.multiplicity.method == MultiplicityMethod::None {
                spec.multiplicity.method = MultiplicityMethod::HolmBonferroni;
                if !has_explicit_family {
                    spec.comparison_family_mode = curvebook_doc::FactorialComparisonFamilyMode::TwoFactorFamilies;
                }
            }
            apply_multiplicity_override(&mut spec.multiplicity, norm, true, true)?;
        }
        AnalysisKind::Contingency(spec) => apply_contingency_custom_overrides(spec, norm)?,
        _ => {}
    }
    Ok(())
}

fn apply_contingency_custom_overrides(spec: &mut ContingencySpec, norm: &Value) -> Result<(), EngineError> {
    if let Some(m_val) = norm.get("method") {
        spec.method = parse_contingency_method_value(m_val)?;
    }
    if let ContingencyMethod::PearsonChiSquare { yates_continuity } = &mut spec.method {
        apply_bool_opt_checked(norm, "yates_continuity", yates_continuity)?;
    }
    if let ContingencyMethod::CohenKappa { weighting } = &mut spec.method {
        apply_enum_field(norm, "weighting", weighting, "kappa `weighting`")?;
    }
    if let Some(ep_val) = norm.get("expected_proportions") {
        spec.expected_proportions = parse_opt_expected_proportions(ep_val)?;
    }
    apply_opt_enum_field(norm, "expected_input_mode", &mut spec.expected_input_mode, "`expected_input_mode`")?;
    apply_enum_field(norm, "diagnostic_ci_method", &mut spec.diagnostic_ci_method, "`diagnostic_ci_method`")?;
    Ok(())
}

fn validate_contingency_spec_semantics(spec: &ContingencySpec) -> Result<(), EngineError> {
    if let Some(p0) = spec.null_proportion
        && (!p0.is_finite() || p0 <= 0.0 || p0 >= 1.0)
    {
        return Err(bad_input("`null_proportion` must lie strictly in (0, 1)"));
    }
    if let Some(ref props) = spec.expected_proportions
        && (props.is_empty() || props.iter().any(|p| !p.is_finite() || *p <= 0.0))
    {
        return Err(bad_input("`expected_proportions` must be a non-empty list of finite positive numbers"));
    }
    match (spec.expected_input_mode, spec.expected_proportions.is_some()) {
        (Some(ExpectedInputMode::Equal), true) => {
            return Err(bad_input("`expected_proportions` cannot be supplied when `expected_input_mode` is `Equal`"));
        }
        (Some(ExpectedInputMode::Proportions | ExpectedInputMode::Counts), false) => {
            return Err(bad_input("`expected_proportions` is required when `expected_input_mode` is `Proportions` or `Counts`"));
        }
        _ => {}
    }
    validate_contingency_nnt_indices(spec)
}

fn validate_contingency_nnt_indices(spec: &ContingencySpec) -> Result<(), EngineError> {
    if let Some(row) = spec.nnt_treatment_row
        && row > 1
    {
        return Err(bad_input(format!("`nnt_treatment_row` ({row}) must be 0 or 1 for a 2x2 table")));
    }
    if let Some(col) = spec.nnt_outcome_column
        && col > 1
    {
        return Err(bad_input(format!("`nnt_outcome_column` ({col}) must be 0 or 1 for a 2x2 table")));
    }
    Ok(())
}

fn parse_selected_pairs_json(val: &Value) -> Result<Vec<(usize, usize)>, EngineError> {
    let Some(arr) = val.as_array() else {
        return Err(bad_input("`selected_pairs` must be an array of [col_a, col_b] integer pairs"));
    };
    let mut pairs = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let Some(pair) = item.as_array() else {
            return Err(bad_input(format!("`selected_pairs[{idx}]` must be a two-element array [col_a, col_b]")));
        };
        let [first, second] = pair.as_slice() else {
            return Err(bad_input(format!("`selected_pairs[{idx}]` must contain exactly 2 indices, got {}", pair.len())));
        };
        let a = parse_usize_json_value(first, "selected_pairs")?;
        let b = parse_usize_json_value(second, "selected_pairs")?;
        pairs.push((a, b));
    }
    validate_selected_pairs_list(&pairs)?;
    Ok(pairs)
}

pub(super) fn apply_multiplicity_override(
    mult: &mut MultiplicitySpec,
    params: &Value,
    allow_selected_pairs: bool,
    allow_control_column: bool,
) -> Result<(), EngineError> {
    if let Some(m_val) = params.get("multiplicity")
        && !m_val.is_null()
    {
        let prev_control = match mult.method {
            MultiplicityMethod::Dunnett { control_column } => Some(control_column),
            _ => mult.control_column,
        };
        if m_val.is_object() {
            if m_val.as_object().is_some_and(|o| o.contains_key("method")) {
                *mult = deserialize_strict(m_val, "/multiplicity")?;
            } else {
                mult.method = deserialize_strict(m_val, "/multiplicity")?;
                mult.control_column = None;
                mult.selected_pairs = None;
            }
        } else if m_val.as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("dunnett")) {
            if !allow_control_column {
                return Err(bad_input("`Dunnett` is not supported for this analysis kind"));
            }
            mult.method = MultiplicityMethod::Dunnett { control_column: prev_control.unwrap_or(0) };
            mult.control_column = None;
            mult.selected_pairs = None;
        } else {
            if m_val.as_str().is_some_and(|s| matches!(norm_alnum_lower(s).as_str(), "holm" | "holmbonferroni")) {
                mult.method = MultiplicityMethod::HolmBonferroni;
            } else if m_val.as_str().is_some_and(|s| matches!(norm_alnum_lower(s).as_str(), "hochberg" | "hochberg1988")) {
                mult.method = MultiplicityMethod::Hochberg;
            } else if m_val.as_str().is_some_and(|s| matches!(norm_alnum_lower(s).as_str(), "hommel" | "hommel1988")) {
                mult.method = MultiplicityMethod::Hommel;
            } else if m_val.as_str().is_some_and(|s| matches!(norm_alnum_lower(s).as_str(), "duncan" | "duncanmrt" | "duncanmultiplerange")) {
                mult.method = MultiplicityMethod::Duncan;
            } else {
                mult.method = parse_serde_enum(m_val, "`multiplicity`")?;
            }
            if let MultiplicityMethod::Dunnett { ref mut control_column } = mult.method {
                if let Some(ctrl) = prev_control {
                    *control_column = ctrl;
                }
                mult.control_column = None;
                mult.selected_pairs = None;
            } else {
                if allow_control_column && MultiplicitySpec::supports_control_column(mult.method) {
                    if mult.control_column.is_none() {
                        mult.control_column = prev_control;
                    }
                } else {
                    mult.control_column = None;
                }
                if !MultiplicitySpec::supports_selected_pairs(mult.method) {
                    mult.selected_pairs = None;
                }
            }
        }
    }
    if !allow_control_column && matches!(mult.method, MultiplicityMethod::Dunnett { .. }) {
        return Err(bad_input("`Dunnett` is not supported for this analysis kind"));
    }
    let has_non_null_ctrl = params.get("control_column").is_some_and(|v| !v.is_null());
    let has_non_null_pairs = params.get("selected_pairs").is_some_and(|v| !v.is_null());
    if has_non_null_ctrl && has_non_null_pairs {
        return Err(bad_input("`control_column` and `selected_pairs` are mutually exclusive"));
    }
    if let MultiplicityMethod::Dunnett { ref mut control_column } = mult.method {
        apply_usize_field(params, "control_column", control_column)?;
        mult.control_column = None;
    } else if let Some(ctrl_val) = params.get("control_column") {
        if ctrl_val.is_null() {
            mult.control_column = None;
        } else if !allow_control_column {
            return Err(bad_input("`control_column` is not supported for this analysis kind"));
        } else if MultiplicitySpec::supports_control_column(mult.method) {
            mult.control_column = Some(parse_usize_json_value(ctrl_val, "control_column")?);
            mult.selected_pairs = None;
        } else {
            return Err(bad_input(CONTROL_COLUMN_UNSUPPORTED_MSG));
        }
    }
    if let Some(pairs_val) = params.get("selected_pairs") {
        if pairs_val.is_null() {
            mult.selected_pairs = None;
        } else if !allow_selected_pairs {
            return Err(bad_input("`selected_pairs` is not supported for this analysis kind"));
        } else if MultiplicitySpec::supports_selected_pairs(mult.method) {
            let pairs = parse_selected_pairs_json(pairs_val)?;
            mult.selected_pairs = Some(pairs);
            mult.control_column = None;
        } else {
            return Err(bad_input(
                "`selected_pairs` is only supported for Bonferroni, Sidak, HolmBonferroni, Hochberg, Hommel, HolmSidak, DunnRankSum, FisherLsd, Scheffe, DunnettT3, TamhaneT2, or FDR multiplicity methods",
            ));
        }
    }
    apply_bool_opt_checked(params, "report_confidence_intervals", &mut mult.report_confidence_intervals)?;
    if let Some(t) = opt_f64_checked(params, "alpha")? {
        mult.threshold = t;
    }
    Ok(())
}

fn two_group_kind(method: TwoGroupMethod) -> AnalysisKind {
    AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..TwoGroupSpec::default() })
}

/// Analysis of a Column table when a command names none: matched columns get a matched test.
pub(super) fn default_column_kind(col: &curvebook_doc::ColumnTable) -> AnalysisKind {
    AnalysisKind::OneWayAnova(if col.is_matched() {
        let mut spec = default_one_way_anova(OneWayMethod::RepeatedMeasures);
        spec.sphericity_correction = RmSphericityCorrection::GreenhouseGeisser;
        spec
    } else {
        OneWayAnovaSpec::default()
    })
}

/// Tell the caller when a test compared the matched columns of a table as independent groups.
pub(super) fn matched_table_warning(doc: &curvebook_doc::ProjectDocument, res: &curvebook_doc::ResultSheet) -> Option<String> {
    let source = res.analysis.source_sheet_id.as_ref().and_then(|id| doc.data_sheet(id))?;
    if !matches!(&source.archetype, TableArchetype::Column(col) if col.is_matched()) || !res.is_computed_readable() {
        return None;
    }
    let matched_test = match &res.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => match spec.method {
            OneWayMethod::OrdinaryAnova | OneWayMethod::WelchAnova | OneWayMethod::BrownForsytheAndWelch | OneWayMethod::TrimmedMeansAnova => {
                "rm_one_way_anova"
            }
            OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelch | OneWayMethod::LognormalWelchBf => "lognormal_rm_anova",
            OneWayMethod::KruskalWallis => "friedman",
            OneWayMethod::RepeatedMeasures | OneWayMethod::LognormalRepeatedMeasures | OneWayMethod::Friedman => return None,
        },
        AnalysisKind::TwoGroupComparison(spec) => match spec.method {
            TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT => "paired_t",
            TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT => "ratio_paired_t",
            TwoGroupMethod::YuenT => "paired_yuen_t",
            TwoGroupMethod::MannWhitneyU | TwoGroupMethod::BrunnerMunzel | TwoGroupMethod::KolmogorovSmirnov => "wilcoxon",
            _ => return None,
        },
        _ => return None,
    };
    Some(format!(
        "this table is marked as matched, but this test compares its columns as independent groups; {matched_test} compares matched columns"
    ))
}

pub(super) fn default_one_way_anova(method: OneWayMethod) -> OneWayAnovaSpec {
    OneWayAnovaSpec::for_method(method)
}

pub(super) fn default_factorial_anova(three_way: bool) -> FactorialAnovaSpec {
    FactorialAnovaSpec {
        three_way,
        max_interaction_order: if three_way { 3 } else { 2 },
        ss_type: SumOfSquaresType::TypeIII,
        repeated_measures: RepeatedMeasuresDesign::None,
        ..FactorialAnovaSpec::default()
    }
}

/// Apply the new-analysis Holm–Bonferroni multiplicity default (`SP8.4`, `#3.1b`) for newly
/// created multi-column one-sample analyses without altering explicit choices or saved projects.
pub(super) fn apply_new_one_sample_multiplicity_default(spec: &mut AnalysisSpec, source_ds: &DataSheet, params: &Value) {
    let AnalysisKind::TwoGroupComparison(ref mut tg) = spec.kind else {
        return;
    };
    if !tg.method.is_one_sample() || params.get("multiplicity").is_some_and(|v| !v.is_null()) {
        return;
    }
    if tg.multiplicity.method != MultiplicityMethod::None {
        return;
    }
    let selected_count = match &source_ds.archetype {
        TableArchetype::Column(_) => spec.selected_data_sets.len(),
        TableArchetype::MultipleVariables(mv) if tg.mv_response_column.is_none() => {
            spec.selected_data_sets.iter().filter(|&&i| mv.variables.get(i).is_some_and(is_mv_numeric_var)).count()
        }
        _ => 0,
    };
    if selected_count >= 2 {
        let prev_threshold = tg.multiplicity.threshold;
        tg.multiplicity = MultiplicitySpec::holm_default();
        tg.multiplicity.threshold = if params.get("alpha").is_some_and(|v| !v.is_null()) { prev_threshold } else { spec.confidence_level.alpha() };
    }
}

/// Which repeated-measures settings of a factorial command were written out by the caller.
#[derive(Clone, Copy)]
pub(super) struct GivenRmSettings {
    /// The command names the analysis, so new-analysis defaults apply.
    pub(super) new_analysis: bool,
    pub(super) sphericity: bool,
    pub(super) reml: bool,
}

/// Complete the repeated-measures settings of a factorial command (`SP4.4`).
///
/// A new analysis uses classical ANOVA with the Greenhouse–Geisser correction when that model has
/// exactly the requested terms, and mixed-effects REML otherwise. The sphericity setting alone never
/// chooses the estimator: asking for no correction gives uncorrected classical ANOVA. An update keeps
/// the estimator of `previous` and never adds a correction.
pub(super) fn apply_factorial_rm_defaults(kind: &mut AnalysisKind, previous: Option<&AnalysisKind>, given: GivenRmSettings) {
    let AnalysisKind::FactorialAnova(spec) = kind else {
        return;
    };
    if !spec.has_repeated_measures() {
        if !given.sphericity {
            spec.sphericity_correction = RmSphericityCorrection::None;
        }
        return;
    }
    let uncorrected = spec.sphericity_correction == RmSphericityCorrection::None;
    if given.new_analysis {
        if uncorrected && !given.reml && spec.multifactor_columns.is_empty() && !curvebook_stats::anova::classical_rm_fits_requested_terms(spec) {
            spec.mixed_effects_reml = true;
        } else if uncorrected && !given.sphericity {
            spec.sphericity_correction = RmSphericityCorrection::GreenhouseGeisser;
        } else if uncorrected {
            spec.record_three_way_rm_factors();
        }
    } else if uncorrected
        && let Some(AnalysisKind::FactorialAnova(before)) = previous
        && before.sphericity_correction != RmSphericityCorrection::None
    {
        spec.record_three_way_rm_factors();
    }
}

fn parse_contingency_method_value(val: &Value) -> Result<ContingencyMethod, EngineError> {
    if val.is_object() {
        return deserialize_strict(val, "");
    }
    if let Some(raw) = val.as_str() {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pearson" | "chi_square" | "pearson_chi_square" => return Ok(ContingencyMethod::PearsonChiSquare { yates_continuity: false }),
            "yates" | "yates_chi_square" => return Ok(ContingencyMethod::PearsonChiSquare { yates_continuity: true }),
            "cohen_kappa" | "kappa" | "cohen_kappa_unweighted" => {
                return Ok(ContingencyMethod::CohenKappa { weighting: KappaWeighting::Unweighted });
            }
            "cohen_kappa_linear" => return Ok(ContingencyMethod::CohenKappa { weighting: KappaWeighting::Linear }),
            "cohen_kappa_quadratic" => return Ok(ContingencyMethod::CohenKappa { weighting: KappaWeighting::Quadratic }),
            _ => {}
        }
    }
    parse_serde_enum(val, "contingency `method`")
}

fn parse_opt_expected_proportions(val: &Value) -> Result<Option<Vec<f64>>, EngineError> {
    if val.is_null() {
        return Ok(None);
    }
    let arr = val.as_array().ok_or_else(|| bad_input("`expected_proportions` must be an array of positive numbers or null"))?;
    if arr.is_empty() {
        return Err(bad_input("`expected_proportions` must not be empty"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let num = item
            .as_f64()
            .filter(|x| x.is_finite() && *x > 0.0)
            .ok_or_else(|| bad_input(format!("`expected_proportions[{idx}]` must be finite and > 0")))?;
        out.push(num);
    }
    let sum: f64 = out.iter().sum();
    if !sum.is_finite() || sum <= 0.0 {
        return Err(bad_input("`expected_proportions` must have positive sum"));
    }
    Ok(Some(out))
}

/// The requested multiple-comparisons method and the one that ran, or `None` when the result holds
/// no multiple comparisons.
pub(super) fn multiplicity_methods(res: &ResultSheet) -> Option<(MultiplicityMethod, MultiplicityMethod)> {
    if res.pairwise_comparisons.is_empty() {
        return None;
    }
    match &res.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => Some((spec.multiplicity.method, curvebook_stats::anova::executed_one_way_multiplicity_method(spec))),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            Some((multiplicity.method, curvebook_stats::survival::executed_survival_multiplicity_method(multiplicity)))
        }
        // These refuse a method they cannot run, so the requested one is the one that ran.
        AnalysisKind::Ancova(spec) => Some((spec.multiplicity.method, spec.multiplicity.method)),
        AnalysisKind::FactorialAnova(spec) => Some((spec.multiplicity.method, spec.multiplicity.method)),
        AnalysisKind::NestedComparison(spec) => Some((spec.multiplicity.method, spec.multiplicity.method)),
        AnalysisKind::MultipleRowTTests(spec) => Some((spec.multiplicity.method, spec.multiplicity.method)),
        _ => None,
    }
}

/// Tell the caller when an analysis replaced the requested multiple-comparisons method.
pub(super) fn replaced_multiplicity_warning(res: &ResultSheet) -> Option<String> {
    let (requested, executed) = multiplicity_methods(res).filter(|(requested, executed)| requested != executed)?;
    let name = |method: MultiplicityMethod| format!("{method:?}").split(' ').next().unwrap_or_default().to_owned();
    let used = if executed == MultiplicityMethod::None { String::from("no adjustment") } else { name(executed) };
    Some(format!("multiple comparisons used {used}: this test does not support the requested {}", name(requested)))
}
