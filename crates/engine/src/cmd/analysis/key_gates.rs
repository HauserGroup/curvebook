//! Mode-, method-, and table-kind-aware parameter key gating, contradictory alias refusal,
//! and full-object semantic checks for analysis commands (`same-everywhere`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AucReplicateMode, ContingencyMethod, DataSheet, DemingErrorSpec, DescriptiveSpec, FactorialAnovaSpec,
    FactorialComparisonFamilyMode, FitMethod, GlmFamily, LognormalRowTestMode, MonteCarloHitOp, MultiplicityMethod, MultivariateSpec,
    OutlierHandling, PowerSolveTarget, PowerTestFamily, RegressionCiMethod, RmSphericityCorrection, RowSummaryKind, SimulationMode,
    SplineLowessMethod, SplineLowessSpec, SurvivalAnalysisSpec, TableKind, TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec, WeightingScheme,
};
use serde_json::{Map, Value, json};

use super::super::helpers::bad_input;
use super::compare_groups::MULTIPLICITY_GATED_KEYS;
use super::{compare_groups, descriptive, regression_fit, survival_multivariate};
use crate::EngineError;

fn has_non_null(map: &Map<String, Value>, key: &str) -> bool {
    map.get(key).is_some_and(|v| !v.is_null())
}

fn reject_pair(a: &str, b: &str, reason: &str) -> Result<(), EngineError> {
    Err(bad_input(format!("cannot combine `{a}` and `{b}` ({reason})")).with_remediation(format!("Supply only one of `{a}` or `{b}`.")))
}

/// Refuse contradictory alias or mutually exclusive parameter pairs supplied together in one request
/// (`A-SYS-10`), evaluated against the raw caller map before canonical alias normalization.
pub(super) fn validate_contradictory_params(kind: &AnalysisKind, map: &Map<String, Value>) -> Result<(), EngineError> {
    match kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { .. }) => {
            if has_non_null(map, "output_percent") && has_non_null(map, "as_fraction") {
                return reject_pair("output_percent", "as_fraction", "aliases for the same output scale");
            }
        }
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { .. }) => {
            if has_non_null(map, "baseline_kind") && has_non_null(map, "baseline_columns") {
                return reject_pair("baseline_kind", "baseline_columns", "mutually exclusive baseline selectors");
            }
        }
        AnalysisKind::OutlierDetection(curvebook_doc::OutlierSpec::Rout { .. }) => {
            if has_non_null(map, "q_percent") && has_non_null(map, "fdr_q_percent") {
                return reject_pair("q_percent", "fdr_q_percent", "aliases for the ROUT false discovery rate Q");
            }
        }
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. }) => {
            if has_non_null(map, "method") && has_non_null(map, "spearman") {
                return reject_pair("method", "spearman", "aliases for the correlation method");
            }
            if has_non_null(map, "method") && has_non_null(map, "spearman_rank") {
                return reject_pair("method", "spearman_rank", "aliases for the correlation method");
            }
            if has_non_null(map, "spearman") && has_non_null(map, "spearman_rank") {
                return reject_pair("spearman", "spearman_rank", "aliases for Spearman rank correlation");
            }
        }
        AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. }) => {
            if has_non_null(map, "k_clusters") && has_non_null(map, "k_means_k") {
                return reject_pair("k_clusters", "k_means_k", "aliases for K-means cluster count");
            }
        }
        AnalysisKind::OneWayAnova(_) => {
            if has_non_null(map, "geisser_greenhouse") && has_non_null(map, "sphericity_correction") {
                return reject_pair("geisser_greenhouse", "sphericity_correction", "mutually exclusive sphericity controls");
            }
        }
        AnalysisKind::PowerAnalysis(_) => {
            if has_non_null(map, "two_tailed") && has_non_null(map, "tail_mode") {
                return reject_pair("two_tailed", "tail_mode", "aliases for sidedness");
            }
            if has_non_null(map, "effect_size") && has_non_null(map, "effect") {
                return reject_pair("effect_size", "effect", "aliases for effect specification");
            }
        }
        AnalysisKind::FrequencyDistribution(_) => {
            if has_non_null(map, "binning_rule") && has_non_null(map, "binning") {
                return reject_pair("binning_rule", "binning", "aliases for binning rule");
            }
            if has_non_null(map, "binning_rule") && has_non_null(map, "bin_width") {
                return reject_pair("binning_rule", "bin_width", "mutually exclusive binning selectors");
            }
            if has_non_null(map, "binning") && has_non_null(map, "bin_width") {
                return reject_pair("binning", "bin_width", "mutually exclusive binning selectors");
            }
            if has_non_null(map, "output_mode") && has_non_null(map, "output") {
                return reject_pair("output_mode", "output", "aliases for histogram output mode");
            }
        }
        AnalysisKind::NonlinearRegression(_) => {
            if has_non_null(map, "identifiability_mode") && has_non_null(map, "identify_unstable_parameters") {
                return reject_pair("identifiability_mode", "identify_unstable_parameters", "mutually exclusive identifiability controls");
            }
            if has_non_null(map, "comparison") && has_non_null(map, "comparison_question") {
                return reject_pair("comparison", "comparison_question", "mutually exclusive model comparison specs");
            }
            if has_non_null(map, "mv_y_column") && has_non_null(map, "mv_y_columns") {
                return reject_pair("mv_y_column", "mv_y_columns", "single vs multi-column Y response selectors");
            }
        }
        AnalysisKind::LinearRegression(_) => {
            if map.get("force_through_origin") == Some(&Value::Bool(true)) && has_non_null(map, "fixed_point") {
                return reject_pair("force_through_origin", "fixed_point", "origin constraint conflicts with custom fixed_point");
            }
            if has_non_null(map, "deming") && has_non_null(map, "deming_model_ii") {
                return reject_pair("deming", "deming_model_ii", "aliases for Model II Deming regression");
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }) => {
            if has_non_null(map, "mv_status_column") && has_non_null(map, "mv_status_columns") {
                return reject_pair("mv_status_column", "mv_status_columns", "single vs multi-column status selectors");
            }
            if has_non_null(map, "mv_group_column") && has_non_null(map, "mv_group_columns") {
                return reject_pair("mv_group_column", "mv_group_columns", "single vs multi-column group selectors");
            }
            if let Some(sc) = map.get("status_codes").and_then(Value::as_object) {
                if has_non_null(sc, "event") && has_non_null(map, "event_code") {
                    return reject_pair("status_codes.event", "event_code", "typed status_codes.event conflicts with legacy event_code");
                }
                if has_non_null(sc, "censored") && has_non_null(map, "censored_code") {
                    return reject_pair("status_codes.censored", "censored_code", "typed status_codes.censored conflicts with legacy censored_code");
                }
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. }) => {
            if let Some(sc) = map.get("status_codes").and_then(Value::as_object) {
                if has_non_null(sc, "event") && has_non_null(map, "event_code") {
                    return reject_pair("status_codes.event", "event_code", "typed status_codes.event conflicts with legacy event_code");
                }
                if has_non_null(sc, "censored") && has_non_null(map, "censored_code") {
                    return reject_pair("status_codes.censored", "censored_code", "typed status_codes.censored conflicts with legacy censored_code");
                }
            }
        }
        AnalysisKind::FitSplineLowess(_) => {
            if has_non_null(map, "smoothing_knots") && has_non_null(map, "smoothing_df") {
                return reject_pair("smoothing_knots", "smoothing_df", "mutually exclusive smoothing spline complexity controls");
            }
            if has_non_null(map, "lowess_preset") && has_non_null(map, "lowess_fraction") {
                return reject_pair("lowess_preset", "lowess_fraction", "mutually exclusive LOWESS bandwidth controls");
            }
        }
        AnalysisKind::Contingency(_)
            if map.get("compute_odds_and_risk_ratios") == Some(&Value::Bool(false))
                && (has_non_null(map, "nnt_treatment_row")
                    || has_non_null(map, "nnt_outcome_column")
                    || has_non_null(map, "nnt_outcome_is_adverse")) =>
        {
            return reject_pair("compute_odds_and_risk_ratios", "nnt_*", "NNT orientation options require odds/risk ratio computation");
        }
        _ => {}
    }
    Ok(())
}

/// Validate that every key in `map` is recognized and applicable to the resolved `kind` and `table_kind`.
pub(super) fn validate_map_keys_for_kind(
    kind: &AnalysisKind,
    table_kind: TableKind,
    map: &Map<String, Value>,
    context_label: &str,
) -> Result<(), EngineError> {
    let invalid: Vec<&str> =
        map.iter().filter(|(k, v)| !is_key_entry_allowed_for_kind(kind, table_kind, k.as_str(), v)).map(|(k, _)| k.as_str()).collect();
    if invalid.is_empty() {
        return Ok(());
    }
    Err(bad_input(format!("unrecognized or inapplicable {context_label}(s) {} for `{}`", invalid.join(", "), kind.derive_auto_title()))
        .with_remediation("Remove parameters that do not apply to the resolved analysis kind, mode, or table type, or check field spelling.")
        .with_details(json!({ "invalid_keys": invalid, "analysis": kind.derive_auto_title() })))
}

/// Structural key allowlist independent of table kind and value (used by `spec_build::is_omitted_optional_field`).
pub(super) fn is_key_structurally_allowed(kind: &AnalysisKind, key: &str) -> bool {
    let desc_accepts = |k: &str| kind.descriptor().accepts_canonical_param_key(k);
    match kind {
        AnalysisKind::ImportedSnapshot(_) => false,
        AnalysisKind::Transform(_) | AnalysisKind::LinearRegression(_) | AnalysisKind::NonlinearRegression(_) => {
            regression_fit::is_key_allowed_for_regression_fit(kind, key, &desc_accepts)
        }
        AnalysisKind::OutlierDetection(_) | AnalysisKind::PowerAnalysis(_) | AnalysisKind::FrequencyDistribution(_) => {
            descriptive::is_key_allowed_for_descriptive(kind, key, &desc_accepts)
        }
        AnalysisKind::Multivariate(_) | AnalysisKind::Survival(_) => survival_multivariate::is_key_allowed_for_survival_multivariate(kind, key),
        AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::Contingency(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::Ancova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::NestedComparison(_) => compare_groups::is_key_allowed_for_compare_groups(kind, key, &desc_accepts),
        _ => desc_accepts(key),
    }
}

fn is_two_group_effect_size_method(method: TwoGroupMethod) -> bool {
    matches!(
        method,
        TwoGroupMethod::UnpairedT
            | TwoGroupMethod::WelchT
            | TwoGroupMethod::LognormalUnpairedT
            | TwoGroupMethod::LognormalWelchT
            | TwoGroupMethod::PairedT
            | TwoGroupMethod::RatioPairedT
    )
}

fn is_contingency_2x2_assoc_method(table_kind: TableKind, method: ContingencyMethod) -> bool {
    table_kind == TableKind::Contingency
        && !matches!(method, ContingencyMethod::ExactBinomial | ContingencyMethod::CohenKappa { .. } | ContingencyMethod::FleissKappa)
}

fn is_key_entry_allowed_for_kind(kind: &AnalysisKind, table_kind: TableKind, key: &str, val: &Value) -> bool {
    if !is_key_structurally_allowed(kind, key) {
        return false;
    }
    match kind {
        AnalysisKind::TwoGroupComparison(_)
        | AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::BlandAltman(_)
        | AnalysisKind::MultipleRowTTests(_)
        | AnalysisKind::OneWayAnova(_)
        | AnalysisKind::FactorialAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::Contingency(_) => is_compare_or_anova_key_allowed(kind, table_kind, key, val),
        AnalysisKind::Transform(tr) => is_transform_key_allowed(tr, table_kind, key),
        _ => is_regression_or_survival_key_allowed(kind, table_kind, key, val),
    }
}

fn is_compare_or_anova_key_allowed(kind: &AnalysisKind, table_kind: TableKind, key: &str, val: &Value) -> bool {
    match kind {
        AnalysisKind::TwoGroupComparison(tg) => match key {
            "permutation_count" | "permutation_seed" => matches!(tg.method, TwoGroupMethod::BrunnerMunzel) && tg.permutation_p,
            "two_tailed" | "one_tailed" | "alternative" => !matches!(tg.method, TwoGroupMethod::KolmogorovSmirnov | TwoGroupMethod::ShiftFunction),
            "difference_direction" => !tg.method.is_one_sample(),
            "compute_effect_sizes" => is_two_group_effect_size_method(tg.method),
            "mv_group_column" => table_kind == TableKind::MultipleVariables && !tg.method.is_one_sample(),
            "mv_response_column" => table_kind == TableKind::MultipleVariables,
            "subject_variable" => table_kind == TableKind::MultipleVariables && tg.method.is_paired(),
            _ => true,
        },
        AnalysisKind::DescriptiveStats(desc) => match key {
            "custom_upper_percentile" | "hypothetical_value" | "visible_metrics" | "bootstrap_ci" | "quantile_estimator" | "significant_digits" => {
                !desc.normality_only
            }
            "trim_proportion" => !desc.normality_only && desc.visible_metrics.trimmed_mean,
            "include_x_column" => table_kind == TableKind::Xy,
            _ => true,
        },
        AnalysisKind::BlandAltman(ba) => match key {
            "xy_compare_x_vs_y" => table_kind == TableKind::Xy,
            "xy_y_column" => table_kind == TableKind::Xy && ba.xy_compare_x_vs_y != Some(false),
            _ => true,
        },
        AnalysisKind::MultipleRowTTests(mr) => match key {
            "assume_equal_sd" => !mr.paired && !mr.nonparametric && mr.lognormal_mode != LognormalRowTestMode::RatioPaired,
            "paired" => !(mr.lognormal_mode == LognormalRowTestMode::RatioPaired && val == &Value::Bool(false)),
            "report_confidence_intervals" => false,
            _ => true,
        },
        AnalysisKind::OneWayAnova(spec) => match key {
            "geisser_greenhouse" | "sphericity_correction" => !spec.mixed_effects_reml,
            _ => true,
        },
        AnalysisKind::FactorialAnova(fac) => match key {
            "mixed_effects_reml" | "fit_reml_on_missing" => fac.has_repeated_measures() || val == &Value::Bool(false),
            "df_method" | "residual_covariance" | "sphericity_correction" | "reml_zero_variance_policy" => fac.has_repeated_measures(),
            "three_way_rm_factors" => fac.three_way,
            "multifactor_columns" | "response_column" => table_kind == TableKind::MultipleVariables,
            "preselected_pairs" => {
                fac.multiplicity.method != MultiplicityMethod::None && fac.comparison_family_mode == FactorialComparisonFamilyMode::PreselectedPairs
            }
            "control_factor" => {
                fac.multiplicity.method != MultiplicityMethod::None
                    && (fac.multiplicity.effective_control_column().is_some() || fac.multiplicity.selected_pairs.is_some())
            }
            "all_pairs_factor" => {
                fac.multiplicity.method != MultiplicityMethod::None
                    && fac.multiplicity.effective_control_column().is_none()
                    && fac.multiplicity.selected_pairs.is_none()
            }
            "comparison_family_mode" | "swap_direction" | "report_confidence_intervals" => fac.multiplicity.method != MultiplicityMethod::None,
            "max_interaction_order" => fac.formula.is_none(),
            _ => true,
        },
        AnalysisKind::NestedComparison(nested) => {
            if key == "difference_direction" {
                nested.two_group_t_test
            } else {
                !(nested.two_group_t_test && (MULTIPLICITY_GATED_KEYS.contains(&key) || key == "alpha"))
            }
        }
        AnalysisKind::Contingency(c) => {
            let assoc = is_contingency_2x2_assoc_method(table_kind, c.method);
            match key {
                "null_proportion" => matches!(c.method, ContingencyMethod::ExactBinomial),
                "expected_proportions" | "expected_input_mode" => {
                    table_kind == TableKind::PartsOfWhole && matches!(c.method, ContingencyMethod::PearsonChiSquare { .. })
                }
                "compute_odds_and_risk_ratios" | "compute_sensitivity_specificity" | "compute_phi_and_cramers_v" => assoc,
                "diagnostic_ci_method" => assoc && c.compute_sensitivity_specificity,
                "nnt_treatment_row" | "nnt_outcome_column" | "nnt_outcome_is_adverse" => assoc,
                _ => true,
            }
        }
        _ => true,
    }
}

fn is_regression_or_survival_key_allowed(kind: &AnalysisKind, table_kind: TableKind, key: &str, val: &Value) -> bool {
    match kind {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { compute_rmst, .. }) => match key {
            "rmst_horizon" => *compute_rmst,
            "mv_time_column" | "mv_status_column" | "mv_group_column" | "mv_status_columns" | "mv_group_columns" => {
                table_kind == TableKind::MultipleVariables
            }
            _ => true,
        },
        AnalysisKind::GeneralizedLinearModel(glm) => match key {
            "classification_cutoff" => glm.family == GlmFamily::Logistic,
            "ci_method" => !(glm.family == GlmFamily::Linear && glm.ci_method == RegressionCiMethod::ProfileLikelihood),
            _ => true,
        },
        AnalysisKind::LinearRegression(lr) => match key {
            "working_hotelling_bands" => !lr.deming_model_ii && (lr.confidence_bands || val != &Value::Bool(true)),
            "prediction_bands" | "confidence_bands" => !lr.deming_model_ii,
            "deming_error" => lr.deming_model_ii && !lr.deming_error_from_duplicates,
            "deming_error_from_duplicates" => lr.deming_model_ii,
            "replicate_fit_mode" => !(lr.deming_model_ii && lr.deming_error_from_duplicates),
            _ => true,
        },
        AnalysisKind::NonlinearRegression(nl) => match key {
            "weighting_source" => {
                matches!(nl.weighting, WeightingScheme::Relative | WeightingScheme::RelativeSquare | WeightingScheme::GeneralPowerY(_))
            }
            "outlier_handling" => !matches!(nl.method, FitMethod::PoissonDeviance | FitMethod::RobustCauchy),
            "emit_cleaned_data_tab" => {
                val != &Value::Bool(true)
                    || matches!(nl.method, FitMethod::RoutOutlierElimination { .. })
                    || !matches!(nl.outlier_handling, OutlierHandling::None)
            }
            "comparison_method" => nl.comparison.is_some() || nl.comparison_question.is_some(),
            "prefer_well_defined_fit" => val != &Value::Bool(true) || nl.comparison.is_some() || nl.comparison_question.is_some(),
            "mv_x_columns" | "mv_y_column" | "mv_y_columns" | "mv_group_columns" => table_kind == TableKind::MultipleVariables,
            "create_summary_graph" => val != &Value::Bool(true) || nl.summary_parameter.is_some(),
            _ => true,
        },
        AnalysisKind::PowerAnalysis(pa) => match key {
            "num_groups" => pa.family == PowerTestFamily::OneWayAnova,
            "chi_square_df" => pa.family == PowerTestFamily::ChiSquare,
            "two_proportions_mode" | "continuity_correction" => pa.family == PowerTestFamily::TwoProportions,
            "correlation_method" => pa.family == PowerTestFamily::Correlation,
            "survival_method" | "event_prob_group1" | "event_prob_group2" => pa.family == PowerTestFamily::LogRankSurvival,
            "allocation_ratio" => {
                matches!(pa.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival)
            }
            "target_power" => pa.solve_target != PowerSolveTarget::Power,
            "sample_size" => pa.solve_target != PowerSolveTarget::SampleSize,
            "assumed_effect_source" => pa.assumed_true_effect.is_some() || pa.assumed_true_effect_range.is_some(),
            _ => true,
        },
        AnalysisKind::FitSplineLowess(sp) => match key {
            "smoothing_knots" | "smoothing_df" => sp.method == SplineLowessMethod::SmoothingSpline,
            "lowess_preset" | "lowess_fraction" | "lowess_robustness_iters" => sp.method == SplineLowessMethod::Lowess,
            _ => true,
        },
        AnalysisKind::RowStatistics(rs) => match key {
            "upper_percentile" => rs.summary == RowSummaryKind::MedianPercentiles,
            _ => true,
        },
        AnalysisKind::Ancova(_) => match key {
            "response_column" | "group_column" | "covariate_columns" => table_kind == TableKind::MultipleVariables,
            _ => true,
        },
        AnalysisKind::CompetingRisks(_) => match key {
            "time_column" | "status_column" | "group_column" => table_kind == TableKind::MultipleVariables,
            _ => true,
        },
        AnalysisKind::CochranMantelHaenszel(_) => match key {
            "exposure_column" | "outcome_column" | "stratum_column" | "count_column" => table_kind == TableKind::MultipleVariables,
            _ => true,
        },
        _ => true,
    }
}

fn is_transform_key_allowed(tr: &TransformAnalysisSpec, table_kind: TableKind, key: &str) -> bool {
    match tr {
        TransformAnalysisSpec::Math { .. } => match key {
            "x_transform" | "zero_x_substitute" => table_kind == TableKind::Xy,
            _ => true,
        },
        TransformAnalysisSpec::Simulate { simulation_mode, .. } => match simulation_mode {
            Some(SimulationMode::Contingency2x2(_)) => {
                !matches!(key, "row_count" | "replicates" | "x_min" | "x_max" | "equation_id" | "parameters" | "noise")
            }
            Some(SimulationMode::Column(_)) => !matches!(key, "replicates" | "x_min" | "x_max" | "equation_id" | "parameters" | "noise"),
            None | Some(SimulationMode::XyCurve) => true,
        },
        TransformAnalysisSpec::SelectAndTransform { target_archetype, roles, .. } => match key {
            "contingency_count_column" => {
                table_kind == TableKind::MultipleVariables && *target_archetype == TableKind::Contingency && roles.is_none()
            }
            _ => true,
        },
        TransformAnalysisSpec::RandomSample { stratify_column, .. } => match key {
            "proportional_allocation" => stratify_column.is_some(),
            _ => true,
        },
        _ => true,
    }
}

/// Mode- and table-kind-aware semantic validation that runs on BOTH flat shorthand specs and full
/// `kind: {...}` / `spec: {...}` objects (`A-SYS-3`).
///
/// Only rejects `Some(...)` or non-default `true` values when their governing toggle/mode is off,
/// so serialized struct defaults round-trip cleanly across UI dialogs and saved projects.
pub(super) fn validate_spec_mode_semantics(source_ds: &DataSheet, spec: &AnalysisSpec) -> Result<(), EngineError> {
    let table_kind = source_ds.kind();
    match &spec.kind {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            compute_rmst,
            rmst_horizon,
            mv_time_column,
            mv_status_column,
            mv_group_column,
            mv_status_columns,
            mv_group_columns,
            ..
        }) => {
            if !*compute_rmst && rmst_horizon.is_some() {
                return Err(bad_input("`rmst_horizon` cannot be set when `compute_rmst` is false"));
            }
            if mv_status_column.is_some() && !mv_status_columns.is_empty() {
                return reject_pair("mv_status_column", "mv_status_columns", "single vs multi-column status selectors");
            }
            if mv_group_column.is_some() && !mv_group_columns.is_empty() {
                return reject_pair("mv_group_column", "mv_group_columns", "single vs multi-column group selectors");
            }
            if table_kind != TableKind::MultipleVariables
                && (mv_time_column.is_some()
                    || mv_status_column.is_some()
                    || mv_group_column.is_some()
                    || !mv_status_columns.is_empty()
                    || !mv_group_columns.is_empty())
            {
                return Err(bad_input("multivariable Kaplan-Meier column selectors (`mv_*`) only apply to Multiple Variables tables"));
            }
        }
        AnalysisKind::LinearRegression(lr) => {
            if lr.force_through_origin && lr.fixed_point.is_some() {
                return reject_pair("force_through_origin", "fixed_point", "origin constraint conflicts with custom fixed_point");
            }
            if !lr.deming_model_ii {
                if lr.deming_error_from_duplicates {
                    return Err(bad_input("`deming_error_from_duplicates` requires `deming_model_ii: true`"));
                }
                if lr.deming_error != DemingErrorSpec::default() {
                    return Err(bad_input("`deming_error` requires `deming_model_ii: true`"));
                }
                if !lr.confidence_bands && lr.working_hotelling_bands {
                    return Err(bad_input("`working_hotelling_bands: true` requires `confidence_bands: true`"));
                }
            } else if lr.deming_error_from_duplicates && lr.deming_error != DemingErrorSpec::default() {
                return Err(bad_input("cannot combine explicit `deming_error` with `deming_error_from_duplicates: true`"));
            }
        }
        AnalysisKind::AreaUnderCurve(auc) => {
            if let Some(mode) = auc.replicate_mode
                && auc.independent_time_points
                && !matches!(mode, AucReplicateMode::IndependentCohortsBailer)
            {
                return Err(bad_input(format!("`independent_time_points: true` conflicts with `replicate_mode: {mode:?}`")));
            }
        }
        AnalysisKind::BlandAltman(ba) => {
            if table_kind != TableKind::Xy && ba.xy_compare_x_vs_y.is_some() {
                return Err(bad_input("`xy_compare_x_vs_y` is only supported for XY tables"));
            }
            if table_kind != TableKind::Xy && ba.xy_y_column.is_some() {
                return Err(bad_input("`xy_y_column` is only supported for XY tables"));
            }
        }
        AnalysisKind::MonteCarloSimulation(mc) => {
            for (idx, rule) in mc.hit_rules.iter().enumerate() {
                if rule.op != MonteCarloHitOp::Between && rule.upper_threshold.is_some() {
                    return Err(bad_input(format!("`hit_rules[{idx}].upper_threshold` is only valid when `op` is `Between`")));
                }
            }
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            if glm.family != GlmFamily::Logistic && glm.classification_cutoff.is_some() {
                return Err(bad_input("`classification_cutoff` is only supported for logistic GLM"));
            }
        }
        AnalysisKind::NonlinearRegression(nl) => {
            if nl.mv_y_column.is_some() && !nl.mv_y_columns.is_empty() {
                return reject_pair("mv_y_column", "mv_y_columns", "single vs multi-column Y response selectors");
            }
            if nl.comparison.is_some() && nl.comparison_question.is_some() {
                return reject_pair("comparison", "comparison_question", "mutually exclusive model comparison specs");
            }
            if nl.comparison.is_none() && nl.comparison_question.is_none() {
                if nl.comparison_method.is_some() {
                    return Err(bad_input("`comparison_method` requires `comparison` or `comparison_question`"));
                }
                if nl.prefer_well_defined_fit {
                    return Err(bad_input("`prefer_well_defined_fit: true` requires `comparison` or `comparison_question`"));
                }
            }
            if matches!(nl.method, FitMethod::PoissonDeviance | FitMethod::RobustCauchy) && !matches!(nl.outlier_handling, OutlierHandling::None) {
                return Err(bad_input("`outlier_handling` is not supported with Poisson deviance or robust Cauchy fitting"));
            }
            if nl.emit_cleaned_data_tab
                && !matches!(nl.method, FitMethod::RoutOutlierElimination { .. })
                && matches!(nl.outlier_handling, OutlierHandling::None)
            {
                return Err(bad_input("`emit_cleaned_data_tab: true` requires ROUT outlier detection or elimination"));
            }
            if table_kind != TableKind::MultipleVariables
                && (!nl.mv_x_columns.is_empty() || nl.mv_y_column.is_some() || !nl.mv_y_columns.is_empty() || !nl.mv_group_columns.is_empty())
            {
                return Err(bad_input("multivariable nonlinear column selectors (`mv_*`) only apply to Multiple Variables tables"));
            }
        }
        AnalysisKind::FitSplineLowess(sp) => {
            if sp.method != SplineLowessMethod::SmoothingSpline && (sp.smoothing_knots.is_some() || sp.smoothing_df.is_some()) {
                return Err(bad_input("`smoothing_knots` and `smoothing_df` only apply to `SmoothingSpline`"));
            }
            if sp.smoothing_knots.is_some() && sp.smoothing_df.is_some() {
                return reject_pair("smoothing_knots", "smoothing_df", "mutually exclusive smoothing spline complexity controls");
            }
            if sp.method != SplineLowessMethod::Lowess && sp.lowess_fraction.is_some() {
                return Err(bad_input("`lowess_fraction` only applies to `Lowess`"));
            }
        }
        AnalysisKind::RowStatistics(rs) => {
            if rs.summary != RowSummaryKind::MedianPercentiles && rs.upper_percentile.is_some() {
                return Err(bad_input("`upper_percentile` only applies when `summary` is `MedianPercentiles`"));
            }
        }
        AnalysisKind::TwoGroupComparison(tg) => {
            if matches!(tg.method, TwoGroupMethod::BrunnerMunzel) {
                if !tg.permutation_p && (tg.permutation_count.is_some() || tg.permutation_seed.is_some()) {
                    return Err(bad_input("`permutation_count` and `permutation_seed` require `permutation_p: true`"));
                }
            } else if tg.permutation_p || tg.permutation_count.is_some() || tg.permutation_seed.is_some() {
                return Err(bad_input("permutation options only apply to `BrunnerMunzel`"));
            }
            if table_kind != TableKind::MultipleVariables
                && (tg.mv_group_column.is_some() || tg.mv_response_column.is_some() || tg.subject_variable.is_some())
            {
                return Err(bad_input("`mv_group_column`, `mv_response_column`, and `subject_variable` only apply to Multiple Variables tables"));
            }
            if tg.method.is_one_sample() && tg.mv_group_column.is_some() {
                return Err(bad_input("`mv_group_column` is not supported for one-sample tests"));
            }
            if tg.subject_variable.is_some() && !tg.method.is_paired() {
                return Err(bad_input("`subject_variable` is only supported for paired two-group comparisons"));
            }
        }
        AnalysisKind::DescriptiveStats(desc) => {
            if table_kind != TableKind::Xy && desc.include_x_column {
                return Err(bad_input("`include_x_column: true` is only supported for XY tables"));
            }
            if desc.normality_only
                && (desc.custom_upper_percentile.is_some()
                    || desc.hypothetical_value.is_some()
                    || desc.bootstrap_ci.is_some()
                    || desc.significant_digits.is_some())
            {
                return Err(bad_input(
                    "descriptive summary options (`custom_upper_percentile`, `hypothetical_value`, `bootstrap_ci`, `significant_digits`) cannot be combined with `normality_only: true`",
                ));
            }
        }
        AnalysisKind::Contingency(c) => {
            if !matches!(c.method, ContingencyMethod::ExactBinomial) && c.null_proportion.is_some() {
                return Err(bad_input("`null_proportion` only applies to `ExactBinomial`"));
            }
            if (table_kind != TableKind::PartsOfWhole || !matches!(c.method, ContingencyMethod::PearsonChiSquare { .. }))
                && (c.expected_proportions.is_some() || c.expected_input_mode.is_some())
            {
                return Err(bad_input(
                    "`expected_proportions` and `expected_input_mode` only apply to chi-square goodness-of-fit on Parts of Whole tables",
                ));
            }
            let assoc = is_contingency_2x2_assoc_method(table_kind, c.method);
            if !assoc && (c.nnt_treatment_row.is_some() || c.nnt_outcome_column.is_some() || c.nnt_outcome_is_adverse.is_some()) {
                return Err(bad_input("`nnt_treatment_row`, `nnt_outcome_column`, and `nnt_outcome_is_adverse` only apply to 2x2 contingency tests"));
            }
        }
        AnalysisKind::FactorialAnova(fac) => {
            if fac.comparison_family_mode != FactorialComparisonFamilyMode::PreselectedPairs && !fac.preselected_pairs.is_empty() {
                return Err(bad_input("`preselected_pairs` requires `comparison_family_mode: PreselectedPairs`"));
            }
            if fac.all_pairs_factor.is_some() && (fac.multiplicity.effective_control_column().is_some() || fac.multiplicity.selected_pairs.is_some())
            {
                return Err(bad_input("`all_pairs_factor` cannot be combined with `control_column`, `Dunnett`, or `selected_pairs`"));
            }
            if fac.multiplicity.method == MultiplicityMethod::None
                && (fac.control_factor.is_some() || fac.all_pairs_factor.is_some() || !fac.preselected_pairs.is_empty())
            {
                return Err(bad_input("post-hoc factor/pair selectors require a multiple-comparisons `multiplicity` method"));
            }
            if !fac.three_way && fac.three_way_rm_factors.is_some() {
                return Err(bad_input("`three_way_rm_factors` requires `three_way: true`"));
            }
            if table_kind != TableKind::MultipleVariables && (!fac.multifactor_columns.is_empty() || fac.response_column.is_some()) {
                return Err(bad_input("`multifactor_columns` and `response_column` only apply to Multiple Variables tables"));
            }
        }
        AnalysisKind::PowerAnalysis(pa) => {
            if pa.assumed_effect_source.is_some() && pa.assumed_true_effect.is_none() && pa.assumed_true_effect_range.is_none() {
                return Err(bad_input("`assumed_effect_source` requires `assumed_true_effect` or `assumed_true_effect_range`"));
            }
            if pa.family != PowerTestFamily::OneWayAnova && pa.num_groups.is_some() {
                return Err(bad_input("`num_groups` only applies to `OneWayAnova` power analysis"));
            }
            if pa.family != PowerTestFamily::LogRankSurvival && (pa.event_prob_group1.is_some() || pa.event_prob_group2.is_some()) {
                return Err(bad_input("`event_prob_group1` and `event_prob_group2` only apply to `LogRankSurvival` power analysis"));
            }
        }
        AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, zero_x_substitute, .. })
            if table_kind != TableKind::Xy && (x_transform.is_some() || zero_x_substitute.is_some()) =>
        {
            return Err(bad_input("`x_transform` and `zero_x_substitute` only apply to XY tables"));
        }
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype, roles, contingency_count_column, .. })
            if contingency_count_column.is_some()
                && (table_kind != TableKind::MultipleVariables || *target_archetype != TableKind::Contingency || roles.is_some()) =>
        {
            return Err(bad_input(
                "`contingency_count_column` only applies to Multiple Variables tables targeting `Contingency` without explicit `roles`",
            ));
        }
        AnalysisKind::CompetingRisks(cr)
            if table_kind != TableKind::MultipleVariables
                && (cr.time_column.is_some() || cr.status_column.is_some() || cr.group_column.is_some()) =>
        {
            return Err(bad_input("`time_column`, `status_column`, and `group_column` only apply to Multiple Variables tables"));
        }
        AnalysisKind::CochranMantelHaenszel(cmh)
            if table_kind != TableKind::MultipleVariables
                && (cmh.exposure_column.is_some() || cmh.outcome_column.is_some() || cmh.stratum_column.is_some() || cmh.count_column.is_some()) =>
        {
            return Err(bad_input(
                "`exposure_column`, `outcome_column`, `stratum_column`, and `count_column` only apply to Multiple Variables tables",
            ));
        }
        _ => {}
    }
    Ok(())
}

fn clear_opt_if_absent<T>(patch: &Map<String, Value>, key: &str, field: &mut Option<T>) {
    if !patch.contains_key(key) {
        *field = None;
    }
}

fn reset_if_absent<T>(patch: &Map<String, Value>, key: &str, field: &mut T, default_val: T) {
    if !patch.contains_key(key) {
        *field = default_val;
    }
}

/// Clear stored dependent fields that became inapplicable after a flat `analysis.updateParams`
/// disabled a mode or switched a method, **only** when the caller did not explicitly supply the
/// dependent field in `patch` (so explicit contradictory combinations are still refused).
pub(super) fn clear_stale_dependent_fields_on_update(kind: &mut AnalysisKind, patch: &Map<String, Value>) {
    match kind {
        AnalysisKind::TwoGroupComparison(tg) => clear_stale_two_group(tg, patch),
        AnalysisKind::DescriptiveStats(desc) if desc.normality_only => {
            clear_opt_if_absent(patch, "custom_upper_percentile", &mut desc.custom_upper_percentile);
            clear_opt_if_absent(patch, "hypothetical_value", &mut desc.hypothetical_value);
            clear_opt_if_absent(patch, "significant_digits", &mut desc.significant_digits);
            reset_if_absent(patch, "trim_proportion", &mut desc.trim_proportion, DescriptiveSpec::default().trim_proportion);
            clear_opt_if_absent(patch, "bootstrap_ci", &mut desc.bootstrap_ci);
        }
        AnalysisKind::OneWayAnova(spec) if spec.mixed_effects_reml => {
            clear_opt_if_absent(patch, "sphericity_correction", &mut spec.sphericity_correction);
        }
        AnalysisKind::FactorialAnova(fac) => clear_stale_factorial_anova(fac, patch),
        AnalysisKind::Contingency(c) => clear_stale_contingency(c, patch),
        AnalysisKind::LinearRegression(lr) => clear_stale_linear_regression(lr, patch),
        AnalysisKind::NonlinearRegression(nl) => clear_stale_nonlinear_regression(nl, patch),
        AnalysisKind::FitSplineLowess(sp) => clear_stale_spline_lowess(sp, patch),
        AnalysisKind::RowStatistics(rs) if rs.summary != RowSummaryKind::MedianPercentiles => {
            clear_opt_if_absent(patch, "upper_percentile", &mut rs.upper_percentile);
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { compute_rmst, rmst_horizon, .. }) if !*compute_rmst => {
            clear_opt_if_absent(patch, "rmst_horizon", rmst_horizon);
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            if glm.family != GlmFamily::Logistic {
                clear_opt_if_absent(patch, "classification_cutoff", &mut glm.classification_cutoff);
            }
            if glm.family == GlmFamily::Linear && glm.ci_method == RegressionCiMethod::ProfileLikelihood {
                reset_if_absent(patch, "ci_method", &mut glm.ci_method, RegressionCiMethod::default());
            }
        }
        AnalysisKind::PowerAnalysis(pa) => clear_stale_power_analysis(pa, patch),
        AnalysisKind::AreaUnderCurve(auc)
            if auc.independent_time_points && auc.replicate_mode.is_some_and(|mode| !matches!(mode, AucReplicateMode::IndependentCohortsBailer)) =>
        {
            reset_if_absent(patch, "independent_time_points", &mut auc.independent_time_points, false);
        }
        AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { stratify_column, proportional_allocation, .. })
            if stratify_column.is_none() =>
        {
            reset_if_absent(patch, "proportional_allocation", proportional_allocation, false);
        }
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { target_archetype, roles, contingency_count_column, .. })
            if *target_archetype != TableKind::Contingency || roles.is_some() =>
        {
            clear_opt_if_absent(patch, "contingency_count_column", contingency_count_column);
        }
        _ => {}
    }
}

fn clear_stale_two_group(tg: &mut TwoGroupSpec, patch: &Map<String, Value>) {
    if !matches!(tg.method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT) {
        reset_if_absent(patch, "trim_proportion", &mut tg.trim_proportion, TwoGroupSpec::default().trim_proportion);
    }
    if !matches!(tg.method, TwoGroupMethod::PairedYuenT) {
        reset_if_absent(patch, "paired_trimmed_estimand", &mut tg.paired_trimmed_estimand, Default::default());
    }
    if !matches!(tg.method, TwoGroupMethod::BrunnerMunzel) {
        reset_if_absent(patch, "permutation_p", &mut tg.permutation_p, false);
        clear_opt_if_absent(patch, "permutation_count", &mut tg.permutation_count);
        clear_opt_if_absent(patch, "permutation_seed", &mut tg.permutation_seed);
    } else if !tg.permutation_p {
        clear_opt_if_absent(patch, "permutation_count", &mut tg.permutation_count);
        clear_opt_if_absent(patch, "permutation_seed", &mut tg.permutation_seed);
    }
    if tg.method.is_one_sample() {
        clear_opt_if_absent(patch, "mv_group_column", &mut tg.mv_group_column);
    }
}

fn clear_stale_factorial_anova(fac: &mut FactorialAnovaSpec, patch: &Map<String, Value>) {
    if fac.multiplicity.method == MultiplicityMethod::None {
        clear_opt_if_absent(patch, "control_factor", &mut fac.control_factor);
        clear_opt_if_absent(patch, "all_pairs_factor", &mut fac.all_pairs_factor);
        if !patch.contains_key("preselected_pairs") {
            fac.preselected_pairs.clear();
        }
    }
    if fac.comparison_family_mode != FactorialComparisonFamilyMode::PreselectedPairs && !patch.contains_key("preselected_pairs") {
        fac.preselected_pairs.clear();
    }
    if fac.multiplicity.effective_control_column().is_some() || fac.multiplicity.selected_pairs.is_some() {
        clear_opt_if_absent(patch, "all_pairs_factor", &mut fac.all_pairs_factor);
    }
    if !fac.has_repeated_measures() {
        let def = FactorialAnovaSpec::default();
        reset_if_absent(patch, "mixed_effects_reml", &mut fac.mixed_effects_reml, def.mixed_effects_reml);
        reset_if_absent(patch, "fit_reml_on_missing", &mut fac.fit_reml_on_missing, def.fit_reml_on_missing);
        reset_if_absent(patch, "df_method", &mut fac.df_method, def.df_method);
        reset_if_absent(patch, "residual_covariance", &mut fac.residual_covariance, def.residual_covariance);
        reset_if_absent(patch, "sphericity_correction", &mut fac.sphericity_correction, RmSphericityCorrection::None);
        reset_if_absent(patch, "reml_zero_variance_policy", &mut fac.reml_zero_variance_policy, def.reml_zero_variance_policy);
    }
    if !fac.three_way {
        clear_opt_if_absent(patch, "three_way_rm_factors", &mut fac.three_way_rm_factors);
    }
}

fn clear_stale_contingency(c: &mut curvebook_doc::ContingencySpec, patch: &Map<String, Value>) {
    let non_2x2_assoc = matches!(c.method, ContingencyMethod::ExactBinomial | ContingencyMethod::CohenKappa { .. } | ContingencyMethod::FleissKappa);
    if !c.compute_odds_and_risk_ratios || non_2x2_assoc {
        clear_opt_if_absent(patch, "nnt_treatment_row", &mut c.nnt_treatment_row);
        clear_opt_if_absent(patch, "nnt_outcome_column", &mut c.nnt_outcome_column);
        clear_opt_if_absent(patch, "nnt_outcome_is_adverse", &mut c.nnt_outcome_is_adverse);
    }
    if !c.compute_sensitivity_specificity || non_2x2_assoc {
        reset_if_absent(patch, "diagnostic_ci_method", &mut c.diagnostic_ci_method, Default::default());
    }
    if !matches!(c.method, ContingencyMethod::ExactBinomial) {
        clear_opt_if_absent(patch, "null_proportion", &mut c.null_proportion);
    }
    if !matches!(c.method, ContingencyMethod::PearsonChiSquare { .. }) {
        clear_opt_if_absent(patch, "expected_proportions", &mut c.expected_proportions);
        clear_opt_if_absent(patch, "expected_input_mode", &mut c.expected_input_mode);
    }
}

fn clear_stale_linear_regression(lr: &mut curvebook_doc::LinearRegressionSpec, patch: &Map<String, Value>) {
    if !lr.deming_model_ii {
        reset_if_absent(patch, "deming_error", &mut lr.deming_error, DemingErrorSpec::default());
        reset_if_absent(patch, "deming_error_from_duplicates", &mut lr.deming_error_from_duplicates, false);
        if !lr.confidence_bands {
            reset_if_absent(patch, "working_hotelling_bands", &mut lr.working_hotelling_bands, false);
        }
    } else {
        if lr.deming_error_from_duplicates {
            reset_if_absent(patch, "deming_error", &mut lr.deming_error, DemingErrorSpec::default());
        }
        reset_if_absent(patch, "working_hotelling_bands", &mut lr.working_hotelling_bands, false);
    }
    if patch.contains_key("force_through_origin") && lr.force_through_origin {
        clear_opt_if_absent(patch, "fixed_point", &mut lr.fixed_point);
    }
    if patch.contains_key("fixed_point") && lr.fixed_point.is_some() {
        reset_if_absent(patch, "force_through_origin", &mut lr.force_through_origin, false);
    }
}

fn clear_stale_nonlinear_regression(nl: &mut curvebook_doc::NonlinearFitSpec, patch: &Map<String, Value>) {
    if nl.comparison.is_none() && nl.comparison_question.is_none() {
        reset_if_absent(patch, "prefer_well_defined_fit", &mut nl.prefer_well_defined_fit, false);
        clear_opt_if_absent(patch, "comparison_method", &mut nl.comparison_method);
    }
    if nl.summary_parameter.is_none() {
        reset_if_absent(patch, "create_summary_graph", &mut nl.create_summary_graph, false);
    }
    if matches!(nl.method, FitMethod::PoissonDeviance | FitMethod::RobustCauchy) {
        reset_if_absent(patch, "outlier_handling", &mut nl.outlier_handling, OutlierHandling::None);
    }
    if !matches!(nl.method, FitMethod::RoutOutlierElimination { .. }) && matches!(nl.outlier_handling, OutlierHandling::None) {
        reset_if_absent(patch, "emit_cleaned_data_tab", &mut nl.emit_cleaned_data_tab, false);
    }
}

fn clear_stale_spline_lowess(sp: &mut SplineLowessSpec, patch: &Map<String, Value>) {
    if sp.method != SplineLowessMethod::SmoothingSpline {
        clear_opt_if_absent(patch, "smoothing_knots", &mut sp.smoothing_knots);
        clear_opt_if_absent(patch, "smoothing_df", &mut sp.smoothing_df);
    } else {
        if patch.contains_key("smoothing_knots") && sp.smoothing_knots.is_some() {
            clear_opt_if_absent(patch, "smoothing_df", &mut sp.smoothing_df);
        }
        if patch.contains_key("smoothing_df") && sp.smoothing_df.is_some() {
            clear_opt_if_absent(patch, "smoothing_knots", &mut sp.smoothing_knots);
        }
    }
    if sp.method != SplineLowessMethod::Lowess {
        let def = SplineLowessSpec::default();
        reset_if_absent(patch, "lowess_preset", &mut sp.lowess_preset, def.lowess_preset);
        clear_opt_if_absent(patch, "lowess_fraction", &mut sp.lowess_fraction);
        reset_if_absent(patch, "lowess_robustness_iters", &mut sp.lowess_robustness_iters, def.lowess_robustness_iters);
    }
}

fn clear_stale_power_analysis(pa: &mut curvebook_doc::PowerAnalysisSpec, patch: &Map<String, Value>) {
    if pa.family != PowerTestFamily::OneWayAnova {
        clear_opt_if_absent(patch, "num_groups", &mut pa.num_groups);
    }
    if pa.family != PowerTestFamily::LogRankSurvival {
        clear_opt_if_absent(patch, "event_prob_group1", &mut pa.event_prob_group1);
        clear_opt_if_absent(patch, "event_prob_group2", &mut pa.event_prob_group2);
    }
    if pa.assumed_true_effect.is_none() && pa.assumed_true_effect_range.is_none() {
        clear_opt_if_absent(patch, "assumed_effect_source", &mut pa.assumed_effect_source);
    }
}
