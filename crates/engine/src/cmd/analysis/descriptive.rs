//! Descriptive statistics, normality, frequency histograms, outliers, Bland-Altman, Passing-Bablok, P-value stacks, power, Monte Carlo, and result exports/reports.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BlandAltmanSpec, DataSheet, DescriptiveSpec, ErrorCode, FrequencyBinningRule, FrequencyDistributionSpec, GraphKind,
    MAX_SHEETS_PER_PROJECT, MonteCarloHitOp, MonteCarloSpec, OutlierSpec, PValueStackSpec, PassingBablokSpec, PowerAnalysisSpec, PowerEffectSpec,
    PowerOneSidedDirection, PowerTailMode, ProjectDocument, SheetId, TableArchetype, XyTable,
};
use curvebook_format::{
    CsvOptions, export_result_sheet_json, try_export_result_sheet_tidy_csv_with_warnings_and_neutralization,
    try_export_result_tab_csv_with_warnings_and_neutralization,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::super::Ctx;
use super::super::export::de_opt_usize;
use super::super::helpers::{bad_input, bad_input_ptr, check_mcp_inline_return_budget, parse_serde_enum, parse_sheet_id, require_result_sheet};
use super::super::params::deserialize_strict;
use super::regression_fit::AnalysisFitExtrasSchema;
use super::{
    AnalysisDomain, RunAnalysisParams, analysis_kind_schema, apply_enum_field, create_linked_graph_for_result, de_present_opt,
    exec_analysis_with_domain, opt_bool_checked, opt_f64_checked, set_payload_str,
};
use crate::methods_report::{
    FigureDisplayContext, ReportFormat, ReportScope, generate_methods_report_with_figure_display, generate_methods_report_with_scope,
};
use crate::{CommandOutcome, EngineError};

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct AnalysisBaseSchema {
    /// Optional target result sheet ID.
    #[schemars(length(min = 1))]
    sheet_id: Option<String>,
    /// Source data sheet ID.
    #[schemars(length(min = 1))]
    source_sheet_id: Option<String>,
    /// Full serialized AnalysisSpec payload.
    #[schemars(with = "Option<Map<String, Value>>")]
    spec: Option<Value>,
    /// Overwrite an existing result sheet with the same ID.
    overwrite: Option<bool>,
    /// Optional custom title override.
    title: Option<String>,
    /// Confidence percentage in (0, 100).
    #[schemars(range(min = 0.0, max = 100.0))]
    confidence_percent: Option<f64>,
    /// Subset of zero-based dataset column indices to analyze.
    selected_data_sets: Option<Vec<usize>>,
    /// P-value formatting rule (`four_decimal`, `apa`, `nejm`, `scientific`, or object).
    p_value_format: Option<Value>,
    /// Opt-in significance stars (`*`/`ns`) on P-value cells and methods-report alpha/star legend (default `false`).
    show_significance_stars: Option<bool>,
    /// Optional scientist-supplied experimental unit label (e.g. `"mouse"`, `"dish"`).
    experimental_unit: Option<String>,
    /// Optional scientist-supplied target estimand label (e.g. `"mean difference vs. control"`).
    target_estimand: Option<String>,
    /// Optional scientist-declared study intent (`pre_specified` or `exploratory`; unset by default).
    study_intent: Option<String>,
    /// When true, commit the ResultSheet in ResultStatus::Failed instead of rolling back on solver/compute failure and surface the failure notice as a non-blocking warning.
    allow_failed: Option<bool>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct AnalysisStatsExtrasSchema {
    /// Post-hoc multiplicity adjustment method (including short aliases `holm`, `hochberg`, `hommel`, `bonferroni`, `BH`, `fdr`, `BY`).
    multiplicity: Option<String>,
    /// Repeated-measures matching for factorial ANOVA (`none`, `row`, `column`, `both`).
    repeated_measures: Option<String>,
    /// REML residual covariance structure for repeated-measures ANOVA (`compound_symmetry`, `unstructured`, `ar1`).
    residual_covariance: Option<String>,
    /// REML denominator degrees-of-freedom method (`kenward_roger`, `satterthwaite`).
    df_method: Option<String>,
    /// Row-wise lognormal mode (`none`, `lognormal`, `ratio_paired`).
    lognormal_mode: Option<String>,
    /// Run normality/lognormality battery and relative likelihood only.
    normality_only: Option<bool>,
    /// Emit normal and lognormal Q-Q coordinate tabs.
    emit_qq_tabs: Option<bool>,
    /// Per-metric visibility toggles for Descriptive Statistics (`min_max_range`, `quartiles`, `mean_sd_sem`, `ci_of_mean`, `ci_of_sd`, `ci_of_median`, `cv_percent`, `geometric_mean`, `harmonic_mean`, `quadratic_mean`, `skewness_kurtosis`, `sum`, `robust_spread`, `trimmed_mean`).
    visible_metrics: Option<Value>,
    /// Sample quantile estimator for Descriptive Statistics (`hyndman_fan_type6` default or `harrell_davis`).
    quantile_estimator: Option<String>,
    /// Proportion trimmed from each tail in `[0.0, 0.5)` for trimmed-mean descriptive stats, Yuen's test, and trimmed-means one-way ANOVA (default `0.20`).
    #[schemars(range(min = 0.0, max = 0.4999))]
    trim_proportion: Option<f64>,
    /// Target population estimand for paired Yuen's test (`within_pair_differences` or `marginal_trimmed_means`).
    paired_trimmed_estimand: Option<String>,
    /// Displayed significant-digit precision (1..=15) for Descriptive Statistics tables.
    #[schemars(range(min = 1, max = 15))]
    significant_digits: Option<u8>,
    /// Mark Descriptive Statistics configuration to be persisted as the user default.
    save_as_default: Option<bool>,
    /// Include the independent X column alongside selected Y columns in XY Descriptive Statistics (default `false`).
    include_x_column: Option<bool>,
    /// Confidence-interval method for 2x2 diagnostic accuracy proportions (`wilson` default or `clopper_pearson`).
    diagnostic_ci_method: Option<String>,
    /// RM ANOVA sphericity adjustment (`none`, `greenhouse_geisser`, `huynh_feldt`).
    sphericity_correction: Option<String>,
    /// REML zero-variance handling (`bound_at_zero`, `drop_zero_random_term`, `unbounded`, `legacy_fallback`).
    reml_zero_variance_policy: Option<String>,
    /// Evaluate 17-index consensus optimal-k suite with Gap statistic.
    consensus_optimal_k: Option<bool>,
    /// K-means algorithm (`lloyd`, `hartigan_wong`, `macqueen`).
    kmeans_algorithm: Option<String>,
    /// Hierarchical clustering direction (`rows`, `columns`, `both`).
    cluster_direction: Option<String>,
    /// PCA component retention rule.
    retention_rule: Option<Value>,
    /// Log-rank survival power formula (`schoenfeld`, `freedman`).
    survival_method: Option<String>,
    /// Deterministic PRNG seed.
    seed: Option<u64>,
    /// Monte Carlo iteration count (1..=100000).
    #[schemars(range(min = 1, max = 100_000))]
    iterations: Option<usize>,
    /// Downstream ResultSheet ID re-evaluated per Monte Carlo iteration.
    #[schemars(length(min = 1))]
    downstream_result_sheet_id: Option<String>,
    /// Tracked downstream scalars for Monte Carlo simulation.
    tracked_scalars: Option<Vec<Map<String, Value>>>,
    /// Conjunction hit predicates for Monte Carlo simulation.
    hit_rules: Option<Vec<Map<String, Value>>>,
    /// Exclude flagged, ambiguous, or non-converged fits from Monte Carlo summaries.
    exclude_flagged_fits: Option<bool>,
    /// Zero-based categorical grouping factor column index for ANCOVA.
    group_column: Option<usize>,
    /// Zero-based continuous covariate column indices for ANCOVA.
    covariate_columns: Option<Vec<usize>>,
    /// Run group-by-covariate interaction test for homogeneity of regression slopes in ANCOVA.
    test_homogeneity_of_slopes: Option<bool>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct StatsRunSchema {
    #[serde(flatten)]
    base: AnalysisBaseSchema,
    /// Statistical test shorthand (e.g. `unpaired_t`, `welch_t`, `paired_t`, `ratio_paired_t`, `one_sample_ratio_t`, `lognormal_t`, `lognormal_welch_t`, `mann_whitney`, `wilcoxon`, `shift_function`, `one_sample_t`, `one_way_anova`, `welch_anova`, `rm_one_way_anova`, `lognormal_one_way_anova`, `lognormal_welch_anova`, `lognormal_rm_anova`, `kruskal_wallis`, `friedman`, `ancova`, `two_way_anova`, `three_way_anova`, `nested_t`, `nested_anova`, `descriptive`, `normality`, `frequency_distribution`, `rout`, `grubbs`, `levene`, `multiple_row_t_tests`, `contingency`, `fisher_exact`, `barnard_exact`, `cmh`, `kaplan_meier`, `cox_ph`, `competing_risks`, `roc`, `bland_altman`, `passing_bablok`, `pvalue_stack`, `power`, `monte_carlo`, `pca`, `correlation`, `kendall`, `clustering`, `manova`) or typed AnalysisKind object.
    #[serde(default)]
    #[schemars(schema_with = "analysis_kind_schema")]
    kind: Option<Value>,
    #[serde(flatten)]
    stats: AnalysisStatsExtrasSchema,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StatsPvalueStackParams {
    /// Optional target result sheet ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub sheet_id: Option<String>,
    /// Source data sheet ID containing raw P-value column(s).
    #[schemars(length(min = 1))]
    pub source_sheet_id: String,
    /// Multiplicity procedure (`bonferroni`, `holm`, `hochberg`, `hommel`, `sidak`, `holm_sidak`, `benjamini_hochberg` / `BH` / `fdr`, `two_stage_bky`, `benjamini_yekutieli` / `BY`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Significance alpha (FWER) or desired FDR Q strictly in (0, 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub threshold: Option<f64>,
    /// Optional zero-based column index override.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    /// Subset of zero-based column indices to analyze.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<usize>>")]
    pub selected_data_sets: Option<Vec<Value>>,
    /// Overwrite an existing result sheet with the same ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
    /// Optional custom title override.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub title: Option<Option<String>>,
    /// P-value formatting rule (`four_decimal`, `apa`, `nejm`, `scientific`, or object).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p_value_format: Option<Value>,
    /// Opt-in significance stars (`*`/`ns`) on P-value cells and methods-report alpha/star legend (default `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_significance_stars: Option<bool>,
    /// Allow saving a failed result sheet rather than returning an error (default `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_failed: Option<bool>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct AnalysisRunSchema {
    #[serde(flatten)]
    base: AnalysisBaseSchema,
    /// Any analysis kind shorthand or typed AnalysisKind object.
    #[serde(default)]
    #[schemars(schema_with = "analysis_kind_schema")]
    kind: Option<Value>,
    #[serde(flatten)]
    stats: AnalysisStatsExtrasSchema,
    #[serde(flatten)]
    fit: AnalysisFitExtrasSchema,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportResultJsonParams {
    /// Result sheet ID to export.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Pretty-print JSON output (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pretty: Option<bool>,
    /// Optional output `.json` file path.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Include JSON text inline in the response payload (defaults to true when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportResultCsvParams {
    /// Result sheet ID to export.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional specific result tab identifier.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    /// Optional zero-based result tab index.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub tab_index: Option<usize>,
    /// Single-character CSV delimiter (default `,`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Single-character decimal separator (default `.`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Optional output `.csv` file path.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Prefix formula-like text (`=`, `+`, `-`, `@`, `\t`, `\r`) with `'` for spreadsheet safety (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neutralize_formulas: Option<bool>,
    /// Include CSV text inline in the response payload (defaults to true when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GenerateReportParams {
    /// Result sheet ID to document.
    #[schemars(length(min = 1))]
    pub result_sheet_id: String,
    /// Report output format (`plain`, `markdown`, or `latex`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Report scope (`methods` manuscript prose or `full` ARRIVE/ICMJE audit report).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Optional graph sheet ID to attach figure-specific display accounting and reconciliation clauses.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figure_sheet_id: Option<String>,
    /// Append sheet-scoped pre-flight audit notices (and wrap Markdown output with a concise analysis summary header; default `false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_audit: Option<bool>,
    /// Optional output file path.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Include report text inline in the response payload (defaults to true when `path` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_bytes: Option<bool>,
}

pub(crate) fn exec_stats_pvalue_stack(ctx: &mut Ctx<'_>, parsed: StatsPvalueStackParams) -> Result<CommandOutcome, EngineError> {
    let mut extra = parsed.extra;
    if extra.contains_key("kind") {
        return Err(bad_input_ptr("/kind", "`stats.pvalueStack` does not accept a custom `kind` override"));
    }
    if extra.contains_key("spec") {
        return Err(bad_input_ptr("/spec", "`stats.pvalueStack` does not accept a raw `spec` override"));
    }
    if let Some(m) = parsed.method {
        extra.insert(String::from("method"), Value::String(m));
    }
    if let Some(t) = parsed.threshold {
        extra.insert(String::from("threshold"), json!(t));
    }
    if let Some(c) = parsed.column {
        extra.insert(String::from("column"), json!(c));
    }
    let run_params = RunAnalysisParams {
        sheet_id: parsed.sheet_id,
        source_sheet_id: Some(parsed.source_sheet_id),
        spec: None,
        kind: Some(json!("pvalue_stack")),
        overwrite: parsed.overwrite,
        title: parsed.title,
        confidence_percent: None,
        selected_data_sets: parsed.selected_data_sets,
        p_value_format: parsed.p_value_format,
        show_significance_stars: parsed.show_significance_stars,
        experimental_unit: None,
        target_estimand: None,
        study_intent: None,
        create_graph: None,
        graph_sheet_id: None,
        allow_failed: parsed.allow_failed,
        extra,
    };
    exec_analysis_with_domain(ctx, "stats.pvalueStack", run_params, AnalysisDomain::StatsOnly)
}

fn create_histogram_graph_for_result(
    doc: &mut ProjectDocument,
    result_id: &SheetId,
    eff_title: &str,
    fd: &FrequencyDistributionSpec,
) -> Result<SheetId, EngineError> {
    create_linked_graph_for_result(doc, result_id, None, format!("{eff_title} — Histogram"), |graph| {
        graph.spec.kind = GraphKind::Histogram;
        crate::cmd::graph::configure_histogram_from_frequency_spec(&mut graph.spec, fd, false, false);
    })
}

pub(super) fn sync_and_maybe_create_histogram_graph(
    doc: &mut ProjectDocument,
    result_id: &SheetId,
    eff_title: &str,
    prev_fd: Option<&FrequencyDistributionSpec>,
    new_fd: Option<&FrequencyDistributionSpec>,
    payload: &mut Value,
) -> Result<(), EngineError> {
    let Some(fd) = new_fd else {
        return Ok(());
    };
    sync_histogram_graphs_for_result(doc, result_id, prev_fd, fd);
    if fd.create_histogram_graph {
        let has_existing_hist = doc.graph_sheets.iter().any(|g| g.spec.primary_source_sheet_id == *result_id && g.spec.kind == GraphKind::Histogram);
        if !has_existing_hist && doc.total_sheet_count() < MAX_SHEETS_PER_PROJECT {
            let graph_id = create_histogram_graph_for_result(doc, result_id, eff_title, fd)?;
            set_payload_str(payload, "histogram_graph_sheet_id", graph_id.as_str());
        }
    }
    Ok(())
}

fn sync_histogram_graphs_for_result(
    doc: &mut ProjectDocument,
    result_id: &SheetId,
    prev_fd: Option<&FrequencyDistributionSpec>,
    new_fd: &FrequencyDistributionSpec,
) {
    let prev_default_title = prev_fd.map(|p| p.output_mode.label());
    for graph in &mut doc.graph_sheets {
        if graph.spec.kind != GraphKind::Histogram || graph.spec.primary_source_sheet_id != *result_id {
            continue;
        }
        if prev_fd.is_none_or(|p| p.overlay_gaussian != new_fd.overlay_gaussian || graph.spec.histogram.show_gaussian_overlay == p.overlay_gaussian) {
            graph.spec.histogram.show_gaussian_overlay = new_fd.overlay_gaussian;
        }
        if prev_fd.is_none_or(|p| p.output_mode != new_fd.output_mode || graph.spec.histogram.output_mode == p.output_mode) {
            graph.spec.histogram.output_mode = new_fd.output_mode;
            graph.spec.histogram.cumulative = new_fd.output_mode.is_cumulative();
            let cur_y = graph.spec.y_axis.title.trim();
            if cur_y.is_empty()
                || prev_default_title.is_some_and(|prev_lbl| cur_y == prev_lbl)
                || crate::cmd::graph::is_default_frequency_y_title(cur_y)
            {
                graph.spec.y_axis.title = new_fd.output_mode.label().to_owned();
            }
        }
        if prev_fd.is_none_or(|p| p.binning_rule != new_fd.binning_rule || graph.spec.histogram.binning_rule == p.binning_rule) {
            graph.spec.histogram.binning_rule = new_fd.binning_rule;
        }
    }
}

struct TextExportSpec<'a> {
    command_id: &'static str,
    format_id: &'static str,
    inline_key: &'static str,
    message: String,
    path: Option<&'a str>,
    return_bytes: bool,
    text: &'a str,
    warnings: Vec<String>,
}

fn write_export_outcome(ctx: &Ctx<'_>, spec: TextExportSpec<'_>, mut payload: Value) -> Result<CommandOutcome, EngineError> {
    check_mcp_inline_return_budget(ctx.caller, spec.return_bytes, spec.command_id, spec.text.len())?;
    if let Some(p) = spec.path {
        let _ = ctx.session.write_guarded_export(p, spec.text.as_bytes(), spec.format_id)?;
    }
    if spec.return_bytes
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(String::from(spec.inline_key), json!(spec.text));
    }
    Ok(CommandOutcome::read_only(spec.command_id, spec.message, payload).with_warnings(spec.warnings))
}

pub(crate) fn exec_analysis_export_json(ctx: &mut Ctx<'_>, params: ExportResultJsonParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let res = require_result_sheet(ctx.session.document(), &id)?;
    let pretty = params.pretty.unwrap_or(true);
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let json_text = export_result_sheet_json(res, pretty)?;
    let mut warnings = Vec::new();
    if let Some(w) = crate::services::pending_result_sheet_warning(res) {
        warnings.push(format!("{}: {}", w.code, w.message));
    }
    let payload = json!({ "sheet_id": id.as_str(), "byte_len": json_text.len(), "path": params.path });
    write_export_outcome(
        ctx,
        TextExportSpec {
            command_id: "analysis.exportJson",
            format_id: "json",
            inline_key: "json",
            message: format!("exported analysis `{id}` to JSON"),
            path: params.path.as_deref(),
            return_bytes,
            text: &json_text,
            warnings,
        },
        payload,
    )
}

pub(crate) fn exec_analysis_export_csv(ctx: &mut Ctx<'_>, params: ExportResultCsvParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let res = require_result_sheet(ctx.session.document(), &id)?;

    if params.tab_id.is_some() && params.tab_index.is_some() {
        return Err(bad_input("`analysis.exportCsv` cannot combine both `tab_id` and `tab_index`; supply at most one tab selector"));
    }

    let mut opts = CsvOptions::csv();
    if let Some(ref delim) = params.delimiter {
        opts.delimiter = single_char(delim, "delimiter")?;
    }
    if let Some(ref dec) = params.decimal_separator {
        opts.decimal_separator = single_char(dec, "decimal_separator")?;
    }

    let neutralize_formulas = params.neutralize_formulas.unwrap_or(true);
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let (csv, mut warnings) = if let Some(ref tab_id) = params.tab_id {
        let tab = res
            .tabs
            .iter()
            .find(|t| t.id == *tab_id)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result tab `{tab_id}` not found")))?;
        try_export_result_tab_csv_with_warnings_and_neutralization(res, tab, &opts, neutralize_formulas)?
    } else if let Some(tab_index) = params.tab_index {
        let tab = res
            .tabs
            .get(tab_index)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result tab index {tab_index} out of bounds")))?;
        try_export_result_tab_csv_with_warnings_and_neutralization(res, tab, &opts, neutralize_formulas)?
    } else {
        try_export_result_sheet_tidy_csv_with_warnings_and_neutralization(res, &opts, neutralize_formulas)?
    };
    if let Some(w) = crate::services::pending_result_sheet_warning(res) {
        warnings.push(format!("{}: {}", w.code, w.message));
    }

    let payload = json!({ "sheet_id": id.as_str(), "byte_len": csv.len(), "path": params.path });
    write_export_outcome(
        ctx,
        TextExportSpec {
            command_id: "analysis.exportCsv",
            format_id: "csv",
            inline_key: "csv",
            message: format!("exported analysis `{id}` to CSV"),
            path: params.path.as_deref(),
            return_bytes,
            text: &csv,
            warnings,
        },
        payload,
    )
}

pub(crate) fn exec_result_generate_report(ctx: &mut Ctx<'_>, params: GenerateReportParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.result_sheet_id)?;
    let format = match params.format.as_deref() {
        None => ReportFormat::Markdown,
        Some(raw_fmt) => ReportFormat::from_name(raw_fmt).ok_or_else(|| {
            bad_input(format!("unknown report format `{raw_fmt}`"))
                .with_remediation("Use `plain`, `markdown`, or `latex`.")
                .with_details(json!({ "pointer": "/format", "format": raw_fmt }))
        })?,
    };
    let scope = match params.scope.as_deref() {
        None => ReportScope::FullReport,
        Some(raw_scope) => ReportScope::from_name(raw_scope).ok_or_else(|| {
            bad_input(format!("unknown report scope `{raw_scope}`"))
                .with_remediation("Use `methods` or `full`.")
                .with_details(json!({ "pointer": "/scope", "scope": raw_scope }))
        })?,
    };
    let return_bytes = params.return_bytes.unwrap_or(params.path.is_none());
    let include_audit = params.include_audit.unwrap_or(false);
    let doc = ctx.session.document();
    let (base_report, figure_caption, resolved_figure_id) = match params.figure_sheet_id.as_deref() {
        None => (generate_methods_report_with_scope(doc, &id, format, scope)?, None, None),
        Some(raw_gid) => {
            let gid = parse_sheet_id(raw_gid)?;
            let gs = doc.graph_sheet(&gid).ok_or_else(|| {
                EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{gid}` not found"))
                    .with_remediation("Provide an existing graph sheet ID from `sheet.list`.")
                    .with_details(json!({ "pointer": "/figure_sheet_id", "graph_sheet_id": gid.as_str() }))
            })?;
            let scene = curvebook_chart::compile_graph(gs, doc)?;
            let facts = curvebook_chart::FigureCaptionFacts::resolve(gs, &scene, doc);
            let display_ctx = FigureDisplayContext::from_caption_facts(&facts);
            let rendered = generate_methods_report_with_figure_display(doc, &id, format, scope, display_ctx.as_ref())?;
            (rendered, Some(facts.render_english()), Some(gid))
        }
    };
    let report = if include_audit { decorate_report_with_audit(doc, &id, format, base_report) } else { base_report };
    let mut payload = json!({
        "sheet_id": id.as_str(),
        "format": format.as_str(),
        "scope": scope.as_str(),
        "byte_len": report.len(),
        "path": params.path,
    });
    if include_audit && let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("include_audit"), json!(true));
    }
    if let (Some(caption), Some(gid)) = (figure_caption, resolved_figure_id) {
        set_payload_str(&mut payload, "figure_sheet_id", gid.as_str());
        set_payload_str(&mut payload, "figure_caption", &caption);
    }
    write_export_outcome(
        ctx,
        TextExportSpec {
            command_id: "result.generateReport",
            format_id: "report",
            inline_key: "report",
            message: format!("generated {} methods report for `{id}`", format.as_str()),
            path: params.path.as_deref(),
            return_bytes,
            text: &report,
            warnings: Vec::new(),
        },
        payload,
    )
}

fn collect_audit_target_sheet_ids(doc: &ProjectDocument, result_id: &SheetId) -> std::collections::BTreeSet<String> {
    let mut target_ids = std::collections::BTreeSet::new();
    target_ids.insert(result_id.as_str().to_owned());

    let mut visited = std::collections::BTreeSet::new();
    visited.insert(result_id);
    let mut cursor = doc.result_sheet(result_id).and_then(|res| res.analysis.source_sheet_id.as_ref());
    while let Some(sid) = cursor {
        if !visited.insert(sid) {
            break;
        }
        if doc.data_sheet(sid).is_some() {
            target_ids.insert(sid.as_str().to_owned());
            break;
        }
        cursor = doc.result_sheet(sid).and_then(|up| up.analysis.source_sheet_id.as_ref());
    }
    target_ids
}

fn escape_inline_single_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

fn escape_latex_audit_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\textbackslash{}"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '_' => out.push_str("\\_"),
            '%' => out.push_str("\\%"),
            '&' => out.push_str("\\&"),
            '#' => out.push_str("\\#"),
            '$' => out.push_str("\\$"),
            '^' => out.push_str("\\textasciicircum{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            '\r' | '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

fn decorate_report_with_audit(doc: &ProjectDocument, result_id: &SheetId, format: ReportFormat, base_report: String) -> String {
    use std::fmt::Write as _;

    let sheet_title = doc.result_sheet(result_id).map_or_else(|| result_id.as_str(), |res| res.title());
    let audit = crate::preflight_audit::audit_project(doc);
    let target_ids = collect_audit_target_sheet_ids(doc, result_id);
    let matching_findings: Vec<&crate::preflight_audit::AuditFinding> =
        audit.findings.iter().filter(|finding| target_ids.contains(&finding.sheet_id)).collect();
    let partial_notice = audit.partial_sheets.iter().find(|sheet| sheet.sheet_id == result_id.as_str());

    let mut out = match format {
        ReportFormat::Markdown => {
            let header = format!("# CurveBook Analysis Summary \u{2014} {}", escape_inline_single_line(sheet_title));
            if base_report.starts_with("# Statistical Methods and Results Report:") {
                match base_report.split_once('\n') {
                    Some((_, rest)) => format!("{header}\n{rest}"),
                    None => header,
                }
            } else if base_report.starts_with("# ") {
                base_report
            } else {
                format!("{header}\n\n{base_report}")
            }
        }
        ReportFormat::PlainText | ReportFormat::Latex => base_report,
    };

    while out.ends_with('\n') {
        out.pop();
    }

    match format {
        ReportFormat::Markdown => {
            let _ = writeln!(out, "\n\n## Pre-flight Audit Notices\n");
            if matching_findings.is_empty() && partial_notice.is_none() {
                let _ = writeln!(out, "No pre-flight audit notices for this result.");
            } else {
                if let Some(partial) = partial_notice {
                    let _ = writeln!(
                        out,
                        "- **[{}]** {} (`{}`): {}",
                        escape_inline_single_line(&partial.status),
                        escape_inline_single_line(&partial.sheet_title),
                        escape_inline_single_line(&partial.sheet_id),
                        escape_inline_single_line(&partial.reason)
                    );
                }
                for finding in matching_findings {
                    let _ = writeln!(
                        out,
                        "- **[{}]** `{}` ({} `{}`): {} *Evidence:* {}",
                        finding.severity.as_str(),
                        escape_inline_single_line(&finding.rule_id),
                        escape_inline_single_line(&finding.sheet_title),
                        escape_inline_single_line(&finding.sheet_id),
                        escape_inline_single_line(&finding.summary),
                        escape_inline_single_line(&finding.evidence)
                    );
                }
            }
        }
        ReportFormat::PlainText => {
            let _ = writeln!(out, "\n\nPre-flight Audit Notices\n------------------------");
            if matching_findings.is_empty() && partial_notice.is_none() {
                let _ = writeln!(out, "No pre-flight audit notices for this result.");
            } else {
                if let Some(partial) = partial_notice {
                    let _ = writeln!(
                        out,
                        "- [{}] {} ({}): {}",
                        escape_inline_single_line(&partial.status),
                        escape_inline_single_line(&partial.sheet_title),
                        escape_inline_single_line(&partial.sheet_id),
                        escape_inline_single_line(&partial.reason)
                    );
                }
                for finding in matching_findings {
                    let _ = writeln!(
                        out,
                        "- [{}] {} ({} {}): {} [evidence: {}]",
                        finding.severity.as_str(),
                        escape_inline_single_line(&finding.rule_id),
                        escape_inline_single_line(&finding.sheet_title),
                        escape_inline_single_line(&finding.sheet_id),
                        escape_inline_single_line(&finding.summary),
                        escape_inline_single_line(&finding.evidence)
                    );
                }
            }
        }
        ReportFormat::Latex => {
            let _ = writeln!(out, "\n\n\\subsection*{{Pre-flight Audit Notices}}");
            if matching_findings.is_empty() && partial_notice.is_none() {
                let _ = writeln!(out, "No pre-flight audit notices for this result.");
            } else {
                let _ = writeln!(out, "\\begin{{itemize}}");
                if let Some(partial) = partial_notice {
                    let _ = writeln!(
                        out,
                        "  \\item \\textbf{{[{}]}} {} (\\texttt{{{}}}): {}",
                        escape_latex_audit_text(&partial.status),
                        escape_latex_audit_text(&partial.sheet_title),
                        escape_latex_audit_text(&partial.sheet_id),
                        escape_latex_audit_text(&partial.reason)
                    );
                }
                for finding in matching_findings {
                    let _ = writeln!(
                        out,
                        "  \\item \\textbf{{[{}]}} \\texttt{{{}}} ({} \\texttt{{{}}}): {} Evidence: {}",
                        escape_latex_audit_text(finding.severity.as_str()),
                        escape_latex_audit_text(&finding.rule_id),
                        escape_latex_audit_text(&finding.sheet_title),
                        escape_latex_audit_text(&finding.sheet_id),
                        escape_latex_audit_text(&finding.summary),
                        escape_latex_audit_text(&finding.evidence)
                    );
                }
                let _ = writeln!(out, "\\end{{itemize}}");
            }
        }
    }

    out
}

pub(super) fn validate_bland_altman_for_sheet(source_ds: &DataSheet, ba: &BlandAltmanSpec) -> Result<(), EngineError> {
    match &source_ds.archetype {
        TableArchetype::Xy(xy) => {
            if xy.data_sets.is_empty() {
                if ba.xy_y_column.is_some() {
                    return Err(bad_input("Bland-Altman `xy_y_column` is out of range for an XY table with 0 Y data sets"));
                }
                return Ok(());
            }
            validate_xy_bland_altman_params(xy, ba)
        }
        _ => {
            if ba.xy_y_column.is_some() {
                return Err(bad_input(format!(
                    "Bland-Altman `xy_y_column` is only supported on XY tables with `xy_compare_x_vs_y: true` (got `{}` table)",
                    source_ds.kind().label()
                ))
                .with_remediation("Remove `xy_y_column` for non-XY tables and use `column_a` / `column_b` instead."));
            }
            Ok(())
        }
    }
}

pub(super) fn validate_xy_bland_altman_params(xy: &XyTable, ba: &BlandAltmanSpec) -> Result<(), EngineError> {
    if ba.column_a == ba.column_b {
        return Err(bad_input(format!("Bland-Altman requires two distinct columns (`column_a` = {}, `column_b` = {})", ba.column_a, ba.column_b)));
    }
    let compare_x_vs_y = ba.xy_compare_x_vs_y.unwrap_or(xy.data_sets.len() == 1);
    if compare_x_vs_y {
        if ba.column_a != 0 || ba.column_b != 1 {
            let missing = if ba.column_a != 0 { ba.column_a } else { ba.column_b };
            return Err(bad_input(format!(
                "X-vs-Y XY Bland-Altman compares X (0) vs Y[xy_y_column] (canonical column_a = 0, column_b = 1); invalid column index {missing}"
            )));
        }
        let y_col = ba.effective_xy_y_column();
        if y_col >= xy.data_sets.len() {
            return Err(bad_input(format!(
                "X-vs-Y XY Bland-Altman `xy_y_column` {y_col} out of range for XY table with {} Y data set(s)",
                xy.data_sets.len()
            )));
        }
        return Ok(());
    }
    if ba.xy_y_column.is_some() {
        return Err(bad_input(
            "Bland-Altman `xy_y_column` cannot be set when `xy_compare_x_vs_y` is false (Y-vs-Y comparison uses `column_a` and `column_b`)",
        )
        .with_remediation("Set `xy_compare_x_vs_y: true` to compare X against `Y[xy_y_column]`, or omit `xy_y_column`."));
    }
    if ba.column_a >= xy.data_sets.len() || ba.column_b >= xy.data_sets.len() {
        let missing = if ba.column_a >= xy.data_sets.len() { ba.column_a } else { ba.column_b };
        return Err(bad_input(format!("Bland-Altman column index {missing} out of range for XY table with {} Y data sets", xy.data_sets.len())));
    }
    Ok(())
}

pub(super) fn resolve_xy_bland_altman_mode(source_ds: &DataSheet, spec: &mut AnalysisSpec) {
    if let AnalysisKind::BlandAltman(ref mut ba) = spec.kind
        && let TableArchetype::Xy(xy) = &source_ds.archetype
        && ba.xy_compare_x_vs_y.is_none()
    {
        ba.xy_compare_x_vs_y = Some(xy.data_sets.len() == 1);
    }
}

pub(super) fn validate_descriptive_spec_semantics(spec: &AnalysisSpec) -> Result<(), EngineError> {
    match &spec.kind {
        AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent }) => {
            if !fdr_q_percent.is_finite() || *fdr_q_percent <= 0.0 || *fdr_q_percent > 100.0 {
                return Err(bad_input(format!("ROUT `fdr_q_percent` ({fdr_q_percent}) must lie in (0, 100]")));
            }
        }
        AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha, .. }) => {
            if !alpha.is_finite() || *alpha <= 0.0 || *alpha >= 1.0 {
                return Err(bad_input(format!("Grubbs `alpha` ({alpha}) must lie strictly in (0, 1)")));
            }
        }
        AnalysisKind::RowStatistics(rs) => {
            if let Some(p) = rs.upper_percentile
                && (!p.is_finite() || p <= 50.0 || p >= 100.0)
            {
                return Err(bad_input(format!("RowStatistics `upper_percentile` ({p}) must lie strictly in (50, 100)")));
            }
        }
        AnalysisKind::MonteCarloSimulation(mc) => {
            if mc.iterations == 0 || mc.iterations > MonteCarloSpec::MAX_ITERATIONS {
                return Err(bad_input(format!("Monte Carlo `iterations` ({}) must lie in 1..={}", mc.iterations, MonteCarloSpec::MAX_ITERATIONS)));
            }
            for (idx, rule) in mc.hit_rules.iter().enumerate() {
                if !rule.threshold.is_finite() {
                    return Err(bad_input(format!("`hit_rules[{idx}].threshold` must be finite")));
                }
                if rule.op == MonteCarloHitOp::Between {
                    match rule.upper_threshold {
                        Some(hi) if hi.is_finite() && hi >= rule.threshold => {}
                        _ => {
                            return Err(bad_input(format!("`hit_rules[{idx}]` with `Between` requires finite `upper_threshold` >= `threshold`")));
                        }
                    }
                }
            }
        }
        AnalysisKind::FrequencyDistribution(fd) => {
            if let FrequencyBinningRule::ExplicitWidth { width } = fd.binning_rule
                && (!width.is_finite() || width <= 0.0)
            {
                return Err(bad_input(format!("FrequencyDistribution `binning_rule.width` ({width}) must be finite and > 0")));
            }
            if let Some(c0) = fd.first_bin_center
                && !c0.is_finite()
            {
                return Err(bad_input("`first_bin_center` must be finite"));
            }
            if let Some(c1) = fd.last_bin_center
                && !c1.is_finite()
            {
                return Err(bad_input("`last_bin_center` must be finite"));
            }
            if let (Some(c0), Some(c1)) = (fd.first_bin_center, fd.last_bin_center)
                && c0 > c1
            {
                return Err(bad_input(format!("`first_bin_center` ({c0}) must be <= `last_bin_center` ({c1})")));
            }
        }
        AnalysisKind::DescriptiveStats(desc) => {
            if !desc.trim_proportion.is_finite() || !(0.0..0.5).contains(&desc.trim_proportion) {
                return Err(bad_input(format!("DescriptiveStats `trim_proportion` ({}) must be finite and lie in [0.0, 0.5)", desc.trim_proportion)));
            }
            if let Some(d) = desc.significant_digits
                && !(1..=15).contains(&d)
            {
                return Err(bad_input(format!("`significant_digits` ({d}) must lie in 1..=15")));
            }
            if let Some(boot) = desc.bootstrap_ci {
                validate_bootstrap_ci_spec(boot)?;
            }
        }
        AnalysisKind::PValueStack(ps) => {
            if !ps.threshold.is_finite() || ps.threshold <= 0.0 || ps.threshold >= 1.0 {
                return Err(bad_input("`threshold` (`alpha` / `Q`) must be a finite number strictly in (0, 1)"));
            }
            if let Some(col) = ps.column
                && !spec.selected_data_sets.is_empty()
                && spec.selected_data_sets.as_slice() != [col]
            {
                return Err(bad_input(format!(
                    "`PValueStack` `column` ({col}) conflicts with `selected_data_sets` ({:?}); specify only one or match the single selected column",
                    spec.selected_data_sets
                )));
            }
        }
        AnalysisKind::PowerAnalysis(pa) => {
            if let Some(ref info_id) = pa.info_sheet_id {
                let _ = SheetId::try_new(info_id.as_str())?;
            }
            if let Some(d) = pa.assumed_true_effect
                && !d.is_finite()
            {
                return Err(bad_input("`assumed_true_effect` must be a finite number"));
            }
            if let Some([lo, hi]) = pa.assumed_true_effect_range {
                if !lo.is_finite() || !hi.is_finite() {
                    return Err(bad_input("`assumed_true_effect_range` bounds must be finite numbers"));
                }
                if lo > hi {
                    return Err(bad_input("`assumed_true_effect_range` must satisfy min <= max"));
                }
            }
            if let Some(ref src) = pa.assumed_effect_source
                && src.len() > 512
            {
                return Err(bad_input("`assumed_effect_source` must be at most 512 bytes"));
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn validate_bootstrap_ci_spec(boot: curvebook_doc::BootstrapCiSpec) -> Result<(), EngineError> {
    if !(curvebook_doc::BootstrapCiSpec::MIN_RESAMPLES..=curvebook_doc::BootstrapCiSpec::MAX_RESAMPLES).contains(&boot.resamples) {
        return Err(bad_input(format!(
            "`bootstrap_ci.resamples` must be between {} and {} (got {})",
            curvebook_doc::BootstrapCiSpec::MIN_RESAMPLES,
            curvebook_doc::BootstrapCiSpec::MAX_RESAMPLES,
            boot.resamples
        )));
    }
    if boot.seed > curvebook_doc::BootstrapCiSpec::MAX_SEED {
        return Err(bad_input(format!(
            "`bootstrap_ci.seed` must be <= {} (2^53 - 1) for exact scalar representation (got {})",
            curvebook_doc::BootstrapCiSpec::MAX_SEED,
            boot.seed
        )));
    }
    Ok(())
}

pub(super) fn validate_bootstrap_sheet_compatibility(source_ds: &DataSheet, spec: &AnalysisSpec) -> Result<(), EngineError> {
    let is_pre_summarized = source_ds.archetype.primary_subcolumn_mode().is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized);
    if !is_pre_summarized {
        return Ok(());
    }
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(tg) if tg.bootstrap_ci.is_some() => {
            Err(bad_input("`bootstrap_ci` requires raw replicate observations and is not supported for pre-summarized tables"))
        }
        AnalysisKind::DescriptiveStats(desc) if !desc.normality_only && desc.bootstrap_ci.is_some() => {
            Err(bad_input("`bootstrap_ci` requires raw replicate observations and is not supported for pre-summarized tables"))
        }
        _ => Ok(()),
    }
}

fn single_char(raw: &str, name: &str) -> Result<char, EngineError> {
    let mut chars = raw.chars();
    let ch = chars.next().ok_or_else(|| bad_input(format!("`{name}` cannot be empty")))?;
    if chars.next().is_some() {
        return Err(bad_input(format!("`{name}` must be a single character")));
    }
    Ok(ch)
}

pub(super) fn is_key_allowed_for_descriptive(kind: &AnalysisKind, key: &str, desc_accepts: &dyn Fn(&str) -> bool) -> bool {
    match kind {
        AnalysisKind::OutlierDetection(OutlierSpec::Rout { .. }) => matches!(key, "q_percent" | "fdr_q_percent"),
        AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { .. }) => matches!(key, "alpha" | "iterative"),
        AnalysisKind::PowerAnalysis(_) => desc_accepts(key) || matches!(key, "two_tailed" | "effect_size"),
        AnalysisKind::FrequencyDistribution(_) => desc_accepts(key) || matches!(key, "binning" | "bin_width" | "output"),
        _ => desc_accepts(key),
    }
}

pub(super) fn resolve_descriptive_shorthand(name: &str) -> Option<AnalysisKind> {
    let kind = match name {
        "descriptive" | "descriptive_stats" | "column_stats" => AnalysisKind::DescriptiveStats(DescriptiveSpec::for_new_analysis()),
        "normality" | "normality_lognormality" | "lognormality" => AnalysisKind::DescriptiveStats(DescriptiveSpec {
            run_normality_battery: true,
            normality_only: true,
            emit_qq_tabs: true,
            ..DescriptiveSpec::default()
        }),
        "outliers" | "outlier" | "rout" => AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 1.0 }),
        "grubbs" => AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: 0.05, iterative: false }),
        "bland_altman" | "stats.bland_altman" => AnalysisKind::BlandAltman(BlandAltmanSpec::default()),
        "passing_bablok" | "stats.passing_bablok" => AnalysisKind::PassingBablok(PassingBablokSpec::default()),
        "pvalue_stack" | "stats.pvalue_stack" | "p_value_stack" | "pvalues" | "pvaluestack" | "stats.pvaluestack" => {
            AnalysisKind::PValueStack(PValueStackSpec::default())
        }
        "power" | "power_analysis" | "stats.power" | "power_sample_size" => AnalysisKind::PowerAnalysis(PowerAnalysisSpec::default()),
        "monte_carlo" | "monte_carlo_simulation" | "stats.monte_carlo" => AnalysisKind::MonteCarloSimulation(MonteCarloSpec::default()),
        "frequency_distribution" | "frequency" | "histogram" | "freq_dist" | "stats.frequency_distribution" => {
            AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default())
        }
        _ => return None,
    };
    Some(kind)
}

pub(super) fn apply_descriptive_overrides(kind: &mut AnalysisKind, norm: &Value) -> Result<(), EngineError> {
    match kind {
        AnalysisKind::DescriptiveStats(spec) => {
            apply_enum_field(norm, "quantile_estimator", &mut spec.quantile_estimator, "DescriptiveStats `quantile_estimator`")?;
            if let Some(tp) = opt_f64_checked(norm, "trim_proportion")? {
                spec.trim_proportion = tp;
            }
        }
        AnalysisKind::PValueStack(spec) => {
            apply_enum_field(norm, "method", &mut spec.method, "P-value stack `method`")?;
        }
        AnalysisKind::RowStatistics(spec) => {
            apply_enum_field(norm, "summary", &mut spec.summary, "RowStatistics `summary`")?;
        }
        AnalysisKind::FractionOfTotal(spec) => {
            apply_enum_field(norm, "denominator", &mut spec.denominator, "FractionOfTotal `denominator`")?;
            apply_enum_field(norm, "ci_method", &mut spec.ci_method, "FractionOfTotal `ci_method`")?;
        }
        AnalysisKind::PowerAnalysis(spec) => {
            apply_enum_field(norm, "family", &mut spec.family, "power test `family`")?;
            apply_enum_field(norm, "solve_target", &mut spec.solve_target, "power `solve_target`")?;
            apply_enum_field(norm, "survival_method", &mut spec.survival_method, "power `survival_method`")?;
            if let Some(two_tailed) = opt_bool_checked(norm, "two_tailed")? {
                spec.tail_mode = if two_tailed { PowerTailMode::TwoSided } else { PowerTailMode::OneSided(PowerOneSidedDirection::Greater) };
            }
            if let Some(eff) = opt_f64_checked(norm, "effect_size")? {
                spec.effect = PowerEffectSpec::Standardized(eff);
            }
        }
        AnalysisKind::FrequencyDistribution(spec) => {
            if let Some(br_val) = norm.get("binning_rule").or_else(|| norm.get("binning"))
                && !br_val.is_null()
            {
                spec.binning_rule = if br_val.is_object() {
                    deserialize_strict(br_val, "/binning_rule")?
                } else {
                    parse_serde_enum(br_val, "FrequencyDistribution `binning_rule`")?
                };
            }
            if let Some(w) = opt_f64_checked(norm, "bin_width")? {
                spec.binning_rule = FrequencyBinningRule::ExplicitWidth { width: w };
            }
            if let Some(om_val) = norm.get("output_mode").or_else(|| norm.get("output"))
                && !om_val.is_null()
            {
                spec.output_mode = parse_serde_enum(om_val, "FrequencyDistribution `output_mode`")?;
            }
            apply_enum_field(norm, "aggregation", &mut spec.aggregation, "FrequencyDistribution `aggregation`")?;
        }
        _ => {}
    }
    Ok(())
}
