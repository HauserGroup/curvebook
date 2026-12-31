//! Shared validation, data-extraction, and draft-sync helpers for `fit_modal`.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, FitMethod, NonlinearFitSpec, ParameterRule, ParameterScope, ProjectDocument, SheetId, TableArchetype,
    WeightingScheme, WeightingSource,
};
use curvebook_fit::{DataPoint, extract_datasets_from_sheet_multi, summarize_active_constraints};

use crate::dialogs_canvas::EditAnalysisParametersState;
use crate::grid_view::{format_localized_draft_f64, localize_decimal_str, parse_localized_number_input};
use crate::i18n::{LocalePreset, tr};

use super::super::form_ctx::edit_analysis_draft;
use super::super::{FitUserEquationIntent, PendingUiIntents, UiIntent};
use super::{FitModalEguiState, FitModalTab};

/// Return `true` when `nl` uses fixed-weight [`WeightingSource::PredictedY`] IRLS,
/// under which Gaussian likelihood criteria (`AICc`, `BIC`, `LRT`) and model comparisons
/// are withheld (`R30.11`).
pub(super) const fn uses_predicted_y_irls(nl: &NonlinearFitSpec) -> bool {
    matches!(nl.weighting_source, WeightingSource::PredictedY)
        && matches!(nl.weighting, WeightingScheme::RelativeSquare | WeightingScheme::Relative | WeightingScheme::GeneralPowerY(_))
        && matches!(nl.method, FitMethod::LeastSquares | FitMethod::RoutOutlierElimination { .. })
}

/// Clone `spec`, mutate its [`NonlinearFitSpec`] payload, and enqueue [`UiIntent::SetEditParamsDraft`].
pub(super) fn edit_fit_draft(spec: &AnalysisSpec, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut NonlinearFitSpec)) {
    edit_analysis_draft(spec, intents, |kind| {
        if let AnalysisKind::NonlinearRegression(fit) = kind {
            mutate(fit);
        }
    });
}

/// Format a finite floating-point fit parameter or domain bound concisely without
/// truncating small scientific values (for example `1e-7`) to `0.000`, honoring
/// `preset.decimal_separator` (`CB-394`).
pub(super) fn format_fit_number(value: f64, preset: &LocalePreset) -> String {
    if !value.is_finite() {
        return format!("{value}");
    }
    if value == 0.0 {
        return String::from("0");
    }
    let abs = value.abs();
    let formatted = if !(1e-4..1e6).contains(&abs) {
        let raw = format!("{value:.6e}");
        if let Some((mantissa, exp)) = raw.split_once('e') {
            let trimmed_m = mantissa.trim_end_matches('0').trim_end_matches('.');
            format!("{trimmed_m}e{exp}")
        } else {
            raw
        }
    } else {
        let raw = format!("{value:.6}");
        let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" || trimmed.is_empty() { String::from("0") } else { trimmed.to_owned() }
    };
    localize_decimal_str(formatted, preset)
}

pub(super) fn parse_fit_number(raw: &str, preset: &LocalePreset) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    parse_localized_number_input(trimmed, preset).filter(|v| v.is_finite())
}

pub(super) fn resolve_fit_source_sheet<'a>(doc: &'a ProjectDocument, spec: &curvebook_doc::AnalysisSpec) -> Option<&'a curvebook_doc::DataSheet> {
    spec.source_sheet_id.as_ref().and_then(|src| super::super::stats_modals::resolve_source_data_sheet(doc, src))
}

pub(super) fn extract_fit_data_points(doc: &ProjectDocument, spec: &curvebook_doc::AnalysisSpec, nl: &NonlinearFitSpec) -> Vec<DataPoint> {
    let Some(sheet) = resolve_fit_source_sheet(doc, spec) else {
        return Vec::new();
    };
    let y_cols = nl.effective_mv_y_columns();
    let Ok(datasets) = extract_datasets_from_sheet_multi(sheet, &spec.selected_data_sets, &nl.mv_group_columns, &nl.mv_x_columns, &y_cols) else {
        return Vec::new();
    };
    datasets.into_iter().flat_map(|d| d.points.into_iter()).filter(|p| p.x0().is_finite() && p.y.is_finite()).collect()
}

fn extract_source_x_range(doc: &ProjectDocument, spec: &curvebook_doc::AnalysisSpec, nl: &NonlinearFitSpec) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for p in extract_fit_data_points(doc, spec, nl) {
        let x = p.x0();
        if x.is_finite() {
            lo = lo.min(x);
            hi = hi.max(x);
        }
    }
    if lo.is_finite() && hi.is_finite() {
        return Some((lo, hi));
    }
    let sheet = resolve_fit_source_sheet(doc, spec)?;
    if let TableArchetype::Xy(xy) = &sheet.archetype {
        for r in 0..xy.row_count() {
            if let Some(x) = xy.raw_x_value_at(r)
                && x.is_finite()
            {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
    }
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

pub(super) fn seed_x_domain_bounds(doc: &ProjectDocument, spec: &curvebook_doc::AnalysisSpec, nl: &NonlinearFitSpec) -> (f64, f64) {
    match extract_source_x_range(doc, spec, nl) {
        Some((lo, hi)) if lo < hi => (lo, hi),
        Some((lo, _)) => (lo, lo + 1.0),
        None => (0.0, 100.0),
    }
}

pub(super) struct FitSyncCtx<'a> {
    pub(super) result_sheet_id: &'a SheetId,
    pub(super) doc: &'a ProjectDocument,
    pub(super) ep: &'a EditAnalysisParametersState,
    pub(super) spec: &'a AnalysisSpec,
    pub(super) nl: &'a NonlinearFitSpec,
    pub(super) preset: &'a LocalePreset,
}

fn sync_localized_fit_drafts(effective_nl: &NonlinearFitSpec, preset: &LocalePreset, state: &mut FitModalEguiState) {
    state.r2_threshold_draft = effective_nl.flag_r_squared_below.map_or_else(String::new, |v| format_localized_draft_f64(v, preset));
    let (xmin_str, xmax_str) = match effective_nl.x_range_filter {
        Some((lo, hi)) => {
            (lo.map_or_else(String::new, |v| format_fit_number(v, preset)), hi.map_or_else(String::new, |v| format_fit_number(v, preset)))
        }
        None => (String::new(), String::new()),
    };
    state.x_min_draft = xmin_str;
    state.x_max_draft = xmax_str;
    state.compare_theoretical_draft = match effective_nl.effective_comparison() {
        Some((_, curvebook_doc::ModelComparisonQuestion::ParameterEqualsTheoretical { theoretical_value, .. })) => {
            format_fit_number(theoretical_value, preset)
        }
        _ => String::new(),
    };
    state.initial_override_drafts.clear();
    state.lower_bound_drafts.clear();
    state.upper_bound_drafts.clear();
    state.constant_drafts.clear();
    state.relational_margin_drafts = effective_nl.relational_constraints.iter().map(|rc| format_fit_number(rc.margin, preset)).collect();
    for rule in &effective_nl.parameter_rules {
        if let ParameterScope::Constant(val) = rule.scope {
            state.constant_drafts.insert(rule.name.clone(), format_fit_number(val, preset));
            state.remembered_constants.insert(rule.name.clone(), val);
        }
        if let Some(init) = rule.initial_override {
            state.initial_override_drafts.insert(rule.name.clone(), format_fit_number(init, preset));
        }
        if let Some(lo) = rule.lower_bound {
            state.lower_bound_drafts.insert(rule.name.clone(), format_fit_number(lo, preset));
        }
        if let Some(hi) = rule.upper_bound {
            state.upper_bound_drafts.insert(rule.name.clone(), format_fit_number(hi, preset));
        }
    }
}

pub(super) fn sync_fit_modal_state(sync_ctx: FitSyncCtx<'_>, state: &mut FitModalEguiState, intents: &mut PendingUiIntents) {
    let FitSyncCtx { result_sheet_id, doc, ep, spec, nl, preset } = sync_ctx;
    let is_create_mode = doc.result_sheet(result_sheet_id).is_none();
    let session_changed =
        state.open_session_sheet_id.as_deref() != Some(result_sheet_id.as_str()) || state.last_open_session_seq != ep.open_session_seq;
    let sep_changed = state.open_session_decimal_sep != Some(preset.decimal_separator);
    if session_changed {
        super::reset_session_drafts(state);
        state.open_session_sheet_id = Some(result_sheet_id.as_str().to_owned());
        state.last_open_session_seq = ep.open_session_seq;
        state.open_session_decimal_sep = Some(preset.decimal_separator);
        state.open_generation = state.open_generation.wrapping_add(1);
        state.active_tab = FitModalTab::from_slug(&ep.active_tab).unwrap_or(FitModalTab::Model);
        state.custom_dsl_enabled = nl.custom_dsl.is_some();
        state.last_builtin_equation_id =
            if super::builtin_catalog().iter().any(|e| e.id == nl.equation_id) { Some(nl.equation_id.clone()) } else { None };
        state.output_advanced_open = !is_create_mode && super::output::count_output_advanced_modifications(spec, nl) > 0;
        state.weight_advanced_open = !is_create_mode && super::range_weight::count_weight_advanced_modifications(nl) > 0;
        state.custom_equation_draft =
            nl.custom_dsl.clone().unwrap_or_else(|| String::from("Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope))"));
        if let FitMethod::RoutOutlierElimination { fdr_q_percent } = nl.method {
            state.remembered_rout_fdr_q_percent = Some(fdr_q_percent);
        }
        intents.push(UiIntent::FitUserEquation(FitUserEquationIntent::List));
        sync_localized_fit_drafts(nl, preset, state);
    } else if sep_changed {
        state.open_session_decimal_sep = Some(preset.decimal_separator);
        state.inline_hook_options_cache = None;
        sync_localized_fit_drafts(nl, preset, state);
    }
}

pub(super) fn resolve_parameter_names(nl: &NonlinearFitSpec, cache: &std::cell::RefCell<super::DslCompileCache>) -> Vec<String> {
    if let Some(dsl) = &nl.custom_dsl
        && let Ok(summary) = super::cached_dsl_compile(cache, dsl)
    {
        return summary.param_names;
    }
    if let Some(model) = curvebook_fit::get_builtin_model(&nl.equation_id) {
        return model.param_names().to_vec();
    }
    nl.parameter_rules.iter().map(|r| r.name.clone()).collect()
}

fn check_draft_numeric_alerts(
    nl: &NonlinearFitSpec,
    params: &[String],
    state: &FitModalEguiState,
    preset: &LocalePreset,
    alerts: &mut Vec<String>,
    blocking: &mut Option<String>,
) {
    let mut record_blocking = |msg: String| {
        if blocking.is_none() {
            *blocking = Some(msg.clone());
        }
        alerts.push(msg);
    };
    if !state.r2_threshold_draft.trim().is_empty() {
        match parse_fit_number(&state.r2_threshold_draft, preset) {
            Some(v) if (0.0..=1.0).contains(&v) => {}
            _ => record_blocking(format!("Output alert: R² flag threshold (`{}`) must lie in [0, 1].", state.r2_threshold_draft.trim())),
        }
    }
    if nl.x_range_filter.is_some() {
        if !state.x_min_draft.trim().is_empty() && parse_fit_number(&state.x_min_draft, preset).is_none() {
            record_blocking(format!("Range alert: X min (`{}`) must be a finite number.", state.x_min_draft.trim()));
        }
        if !state.x_max_draft.trim().is_empty() && parse_fit_number(&state.x_max_draft, preset).is_none() {
            record_blocking(format!("Range alert: X max (`{}`) must be a finite number.", state.x_max_draft.trim()));
        }
    }
    if let Some((_, curvebook_doc::ModelComparisonQuestion::ParameterEqualsTheoretical { param, .. })) = nl.effective_comparison() {
        let raw = state.compare_theoretical_draft.trim();
        if raw.is_empty() {
            if state.open_session_sheet_id.is_some() {
                record_blocking(format!("Comparison alert on {param}: enter a finite numeric theoretical value."));
            }
        } else if parse_fit_number(raw, preset).is_none() {
            record_blocking(format!("Comparison alert on {param}: theoretical value \u{201c}{raw}\u{201d} must be a finite number."));
        }
    }
    if state.custom_dsl_enabled
        && let Err(err) = super::cached_dsl_compile(&state.dsl_compile_cache, &state.custom_equation_draft)
    {
        record_blocking(format!("DSL equation alert: {err}"));
    }
    for p in params {
        if nl.parameter_rules.iter().any(|r| r.name == *p && matches!(r.scope, ParameterScope::Constant(_)))
            && let Some(raw) = state.constant_drafts.get(p)
            && parse_fit_number(raw, preset).is_none()
        {
            record_blocking(format!("Constraint alert on `{p}`: constant value `{}` must be a finite number.", raw.trim()));
        }
        if let Some(raw) = state.initial_override_drafts.get(p)
            && !raw.trim().is_empty()
            && parse_fit_number(raw, preset).is_none()
        {
            record_blocking(format!("Initial value alert on `{p}`: `{}` is not a finite number.", raw.trim()));
        }
        if let Some(raw) = state.lower_bound_drafts.get(p)
            && !raw.trim().is_empty()
            && parse_fit_number(raw, preset).is_none()
        {
            record_blocking(format!("Constraint alert on `{p}`: lower bound `{}` is not a finite number.", raw.trim()));
        }
        if let Some(raw) = state.upper_bound_drafts.get(p)
            && !raw.trim().is_empty()
            && parse_fit_number(raw, preset).is_none()
        {
            record_blocking(format!("Constraint alert on `{p}`: upper bound `{}` is not a finite number.", raw.trim()));
        }
    }
    for (idx, rc) in nl.relational_constraints.iter().enumerate() {
        if rc.lhs_param == rc.rhs_param {
            record_blocking(format!("Relational constraint #{} cannot compare parameter `{}` against itself.", idx + 1, rc.lhs_param));
        }
        if !params.iter().any(|p| p == &rc.lhs_param) || !params.iter().any(|p| p == &rc.rhs_param) {
            record_blocking(format!("Relational constraint #{} references unknown parameter (`{}` vs `{}`).", idx + 1, rc.lhs_param, rc.rhs_param));
        }
        if let Some(raw) = state.relational_margin_drafts.get(idx)
            && !raw.trim().is_empty()
        {
            match parse_fit_number(raw, preset) {
                Some(v) if v >= 0.0 => {}
                _ => record_blocking(format!("Relational constraint #{} margin (`{}`) must be finite and >= 0.", idx + 1, raw.trim())),
            }
        } else if !rc.margin.is_finite() || rc.margin < 0.0 {
            record_blocking(format!("Relational constraint #{} margin must be finite and >= 0.", idx + 1));
        }
    }
}

pub(super) fn compute_fit_alerts(
    nl: &NonlinearFitSpec,
    params: &[String],
    state: &FitModalEguiState,
    preset: &LocalePreset,
) -> (Vec<String>, Option<String>) {
    let mut alerts = Vec::new();
    let mut blocking: Option<String> = state.confidence_error.clone();
    if let Some(ref err) = state.confidence_error {
        alerts.push(err.clone());
    }
    check_draft_numeric_alerts(nl, params, state, preset, &mut alerts, &mut blocking);

    if let Some((Some(xmin), Some(xmax))) = nl.x_range_filter
        && xmin >= xmax
    {
        let msg = format!(
            "Range alert: X min ({}) must be strictly less than X max ({}).",
            format_fit_number(xmin, preset),
            format_fit_number(xmax, preset)
        );
        if blocking.is_none() {
            blocking = Some(msg.clone());
        }
        alerts.push(msg);
    }
    if let Some((Some(ymin), Some(ymax))) = nl.y_range_filter
        && ymin >= ymax
    {
        let msg = format!("Range alert: Y min ({ymin}) must be strictly less than Y max ({ymax}).");
        if blocking.is_none() {
            blocking = Some(msg.clone());
        }
        alerts.push(msg);
    }
    if let (Some(pmin), Some(pmax)) = (nl.plot_x_min, nl.plot_x_max)
        && pmin >= pmax
    {
        let msg = format!("Plot domain alert: Plot X min ({pmin}) must be less than Plot X max ({pmax}).");
        if blocking.is_none() {
            blocking = Some(msg.clone());
        }
        alerts.push(msg);
    }
    let mut fixed_count = 0usize;
    for rule in &nl.parameter_rules {
        if params.iter().any(|p| p == &rule.name)
            && matches!(rule.scope, ParameterScope::Constant(_) | ParameterScope::HookedConstant(_) | ParameterScope::ColumnTitleConstant)
        {
            fixed_count += 1;
        }
        if let (Some(lo), Some(hi)) = (rule.lower_bound, rule.upper_bound)
            && lo >= hi
        {
            let msg = format!(
                "Constraint conflict on `{}`: lower bound ({}) >= upper bound ({}).",
                rule.name,
                format_fit_number(lo, preset),
                format_fit_number(hi, preset)
            );
            if blocking.is_none() {
                blocking = Some(msg.clone());
            }
            alerts.push(msg);
        }
        if let Some(init) = rule.initial_override {
            if let Some(lo) = rule.lower_bound
                && init < lo
            {
                alerts.push(format!(
                    "Identifiability warning: `{}` initial ({}) < lower bound ({}).",
                    rule.name,
                    format_fit_number(init, preset),
                    format_fit_number(lo, preset)
                ));
            }
            if let Some(hi) = rule.upper_bound
                && init > hi
            {
                alerts.push(format!(
                    "Identifiability warning: `{}` initial ({}) > upper bound ({}).",
                    rule.name,
                    format_fit_number(init, preset),
                    format_fit_number(hi, preset)
                ));
            }
        }
    }
    if !params.is_empty() && fixed_count >= params.len() && !nl.plot_function_only {
        alerts.push(String::from("Identifiability alert: all parameters are fixed; enable Plot Function Only or unfix >= 1 parameter."));
    }
    if uses_predicted_y_irls(nl) && nl.effective_comparison().is_some() {
        let msg = String::from(
            "Comparison alert: Extra-SS F, AICc, and Likelihood Ratio Test model comparisons are withheld under fixed-weight Predicted-Y IRLS weighting (not exact heteroscedastic MLE). Disable comparison on the Compare tab or switch to Observed-Y / unweighted least squares on the Weight tab.",
        );
        if blocking.is_none() {
            blocking = Some(msg.clone());
        }
        alerts.push(msg);
    } else if let Some((method, curvebook_doc::ModelComparisonQuestion::AlternativeEquation { alternative_equation_id })) = nl.effective_comparison()
    {
        let display_eq_name =
            |id: &str| -> String { super::builtin_catalog().iter().find(|e| e.id == id).map_or_else(|| id.replace('_', " "), |e| e.name.clone()) };
        let alt_name = display_eq_name(&alternative_equation_id);
        if nl.custom_dsl.is_none() && alternative_equation_id == nl.equation_id {
            let msg = format!(
                "Comparison alert: alternative equation cannot be the same as the primary equation ({alt_name}). Select a different alternative equation on the Compare tab."
            );
            if blocking.is_none() {
                blocking = Some(msg.clone());
            }
            alerts.push(msg);
        } else if matches!(
            method,
            curvebook_doc::ModelComparisonMethod::ExtraSumOfSquaresF | curvebook_doc::ModelComparisonMethod::LikelihoodRatioTest
        ) && (nl.custom_dsl.is_some() || curvebook_fit::builtin_nesting_relation(&nl.equation_id, &alternative_equation_id).is_none())
        {
            let primary_name = if nl.custom_dsl.is_some() { String::from("Custom equation") } else { display_eq_name(&nl.equation_id) };
            let msg = format!(
                "Comparison alert: Extra-SS F-test and Likelihood Ratio Test require nested models ({primary_name} vs. {alt_name} are not nested). Switch to AICc or pick a nested equation."
            );
            if blocking.is_none() {
                blocking = Some(msg.clone());
            }
            alerts.push(msg);
        }
    }
    (alerts, blocking)
}

pub(super) fn clear_fit_parameter_drafts(state: &mut FitModalEguiState) {
    state.initial_override_drafts.clear();
    state.lower_bound_drafts.clear();
    state.upper_bound_drafts.clear();
    state.constant_drafts.clear();
    state.remembered_constants.clear();
    state.remembered_comparison = super::RememberedFitComparison::default();
    state.relational_margin_drafts.clear();
    state.inline_hook_param = None;
}

pub(super) fn sync_summary_parameter_for_fit(fit: &mut NonlinearFitSpec, cache: &std::cell::RefCell<super::DslCompileCache>) {
    let params = resolve_parameter_names(fit, cache);
    if let Some(cur) = &fit.summary_parameter
        && !params.iter().any(|p| p == cur)
    {
        fit.summary_parameter = if fit.create_summary_graph { params.first().cloned() } else { None };
    } else if fit.create_summary_graph && fit.summary_parameter.is_none() {
        fit.summary_parameter = params.first().cloned();
    }
}

/// Collect active finite predictor `X` values from a sheet for `EXT-01` log-X scale checks.
pub(crate) fn collect_sheet_active_x_values(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    x_range_filter: Option<(Option<f64>, Option<f64>)>,
    mv_x_columns: &[usize],
) -> Vec<f64> {
    let Some(ds) = doc.data_sheet(sheet_id).or_else(|| doc.result_sheet(sheet_id).and_then(|rs| rs.analyzable_data.as_ref())) else {
        return Vec::new();
    };
    let in_range = |x: f64| -> bool {
        if !x.is_finite() {
            return false;
        }
        match x_range_filter {
            Some((lo, hi)) => lo.is_none_or(|a| x >= a) && hi.is_none_or(|b| x <= b),
            None => true,
        }
    };
    let mut xs = Vec::new();
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            for row in 0..xy.row_count() {
                if let Some(x) = xy.x_summary_at(row).ok().flatten()
                    && in_range(x)
                {
                    xs.push(x);
                }
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            let cols: Vec<usize> = if mv_x_columns.is_empty() {
                mv.variables
                    .iter()
                    .enumerate()
                    .find(|(_, v)| !matches!(v.role, curvebook_doc::VariableRole::Label | curvebook_doc::VariableRole::Categorical))
                    .map(|(i, _)| vec![i])
                    .unwrap_or_default()
            } else {
                mv_x_columns.to_vec()
            };
            for col in cols {
                if let Some(var) = mv.variables.get(col) {
                    for cell in &var.cells {
                        if let Some(x) = cell.active_number()
                            && in_range(x)
                        {
                            xs.push(x);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    xs
}

/// Resolve the solver's effective default [`ParameterRule`] for `param_name` on `nl` (`CB-1909`),
/// preserving model-defined defaults such as `ParameterScope::SharedGlobal` or `ColumnTitleConstant`
/// (e.g., Schild `pA2`, `AgonistLogConc`) rather than hardcoding `ParameterScope::Local`.
pub(super) fn default_param_rule_for_model(nl: &NonlinearFitSpec, param_name: &str) -> ParameterRule {
    if let Ok(model) = curvebook_fit::resolve_model_from_spec(nl)
        && let Some(rule) = model.default_parameter_rules(&[]).into_iter().find(|r| r.name == param_name)
    {
        return rule;
    }
    ParameterRule { name: param_name.to_owned(), scope: ParameterScope::Local, initial_override: None, lower_bound: None, upper_bound: None }
}

/// Remove stale parameter rules, relational constraints, and comparison references that point to
/// parameter names no longer present in `fit` (`CB-1910`, `CB-1911`).
pub(super) fn prune_fit_stale_parameter_refs(fit: &mut NonlinearFitSpec, cache: &std::cell::RefCell<super::DslCompileCache>) {
    let params = resolve_parameter_names(fit, cache);
    fit.parameter_rules.retain(|r| params.iter().any(|p| p == &r.name));
    fit.relational_constraints.retain(|rc| params.iter().any(|p| p == &rc.lhs_param) && params.iter().any(|p| p == &rc.rhs_param));
    if let Some(question) = &mut fit.comparison_question {
        let mut clear_comparison = false;
        match question {
            curvebook_doc::ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params } => {
                shared_params.retain(|p| params.iter().any(|valid| valid == p));
                if shared_params.is_empty() {
                    clear_comparison = true;
                }
            }
            curvebook_doc::ModelComparisonQuestion::ParameterEqualsTheoretical { param, .. } => {
                if !params.iter().any(|valid| valid == param) {
                    clear_comparison = true;
                }
            }
            curvebook_doc::ModelComparisonQuestion::AlternativeEquation { alternative_equation_id } => {
                if fit.custom_dsl.is_none() && *alternative_equation_id == fit.equation_id {
                    clear_comparison = true;
                }
            }
            curvebook_doc::ModelComparisonQuestion::SingleGlobalCurveVsSeparate => {}
        }
        if clear_comparison {
            fit.comparison_question = None;
            fit.comparison_method = None;
            fit.comparison = None;
        }
    }
    if fit.custom_dsl.is_none()
        && let Some(
            curvebook_doc::ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id }
            | curvebook_doc::ModelComparisonSpec::Aicc { alternative_equation_id }
            | curvebook_doc::ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id },
        ) = &fit.comparison
        && *alternative_equation_id == fit.equation_id
    {
        fit.comparison = None;
        fit.comparison_method = None;
        fit.comparison_question = None;
    }
}

pub(super) fn count_tab_modifications(tab: FitModalTab, spec: &AnalysisSpec, nl: &NonlinearFitSpec) -> usize {
    match tab {
        FitModalTab::Data | FitModalTab::Model => 0,
        FitModalTab::Compare => {
            usize::from(nl.effective_comparison().is_some()) + usize::from(nl.parameter_contrasts.is_some()) + usize::from(nl.prefer_well_defined_fit)
        }
        FitModalTab::Constrain => summarize_active_constraints(nl).count,
        FitModalTab::InitialValues => nl.parameter_rules.iter().filter(|r| r.initial_override.is_some()).count(),
        FitModalTab::Range => {
            usize::from(nl.x_range_filter.is_some())
                + usize::from(nl.y_range_filter.is_some())
                + usize::from(nl.plot_function_only)
                + usize::from(nl.max_iters != NonlinearFitSpec::DEFAULT_MAX_ITERS)
        }
        FitModalTab::Weight => {
            usize::from(!matches!(nl.method, FitMethod::LeastSquares))
                + usize::from(nl.weighting != WeightingScheme::None)
                + super::range_weight::count_weight_advanced_modifications(nl)
        }
        FitModalTab::Output => {
            usize::from(!nl.profile_likelihood_ci)
                + usize::from((spec.confidence_level.percent() - 95.0).abs() > 0.05)
                + usize::from(!nl.confidence_bands)
                + usize::from(nl.prediction_bands)
                + usize::from(nl.interpolate_unknowns)
                + usize::from(nl.normality_of_residuals)
                + usize::from(!nl.emit_residuals_tab)
                + super::output::count_output_advanced_modifications(spec, nl)
        }
    }
}

pub(super) fn format_active_constraints_banner_clause(nl: &NonlinearFitSpec, locale: &str, preset: &LocalePreset) -> Option<String> {
    let summary = summarize_active_constraints(nl);
    if summary.is_empty() {
        return None;
    }
    let compact = localize_decimal_str(summary.compact_clause_list(2), preset);
    if summary.count == 1 {
        Some(tr(locale, "fit.banner.constraints_one").replace("{summary}", &compact))
    } else {
        Some(tr(locale, "fit.banner.constraints_many").replace("{n}", &summary.count.to_string()).replace("{summary}", &compact))
    }
}

pub(super) fn update_param_rule<F: FnOnce(&mut ParameterRule)>(
    spec: &curvebook_doc::AnalysisSpec,
    param_name: &str,
    mutate: F,
    intents: &mut PendingUiIntents,
) {
    edit_fit_draft(spec, intents, |fit| {
        if let Some(existing) = fit.parameter_rules.iter_mut().find(|r| r.name == param_name) {
            mutate(existing);
        } else {
            let mut created = default_param_rule_for_model(fit, param_name);
            mutate(&mut created);
            fit.parameter_rules.push(created);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{compute_fit_alerts, format_fit_number, parse_fit_number, seed_x_domain_bounds, uses_predicted_y_irls};
    use crate::egui_shell::fit_modal::FitModalEguiState;
    use crate::i18n::LocalePreset;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, FitMethod, ModelComparisonSpec, NonlinearFitSpec, ParameterRule, ParameterScope,
        ProjectDocument, SheetId, SubcolumnMode, TableArchetype, WeightingScheme, WeightingSource, XyTable,
    };

    #[test]
    fn format_fit_number_preserves_scientific_values() {
        let us = LocalePreset::for_locale("en");
        let de = LocalePreset::for_locale("de");
        assert_eq!(format_fit_number(0.0, &us), "0");
        assert_eq!(format_fit_number(-0.0, &us), "0");
        assert_eq!(format_fit_number(1e-7, &us), "1e-7");
        assert_eq!(format_fit_number(2.5e-8, &us), "2.5e-8");
        assert_eq!(format_fit_number(-9.0, &us), "-9");
        assert_eq!(format_fit_number(-4.5, &us), "-4.5");
        assert_eq!(format_fit_number(100.0, &us), "100");
        // CB-394: comma-decimal locale formats and round-trips 3-decimal values without 1000x corruption
        assert_eq!(format_fit_number(1.125, &de), "1,125");
        assert_eq!(format_fit_number(12.345, &de), "12,345");
        assert_eq!(format_fit_number(2.5e-8, &de), "2,5e-8");
        assert!((parse_fit_number(&format_fit_number(1.125, &de), &de).unwrap() - 1.125).abs() < 1e-12);
        assert!((parse_fit_number(&format_fit_number(12.345, &de), &de).unwrap() - 12.345).abs() < 1e-12);
        assert!(parse_fit_number("-0.5", &de).is_none());
    }

    #[test]
    fn parse_fit_number_supports_scientific_and_comma_decimal_locales() {
        let us = LocalePreset::for_locale("en");
        let de = LocalePreset::for_locale("de");
        assert!((parse_fit_number("1e-7", &us).unwrap() - 1e-7).abs() < 1e-18);
        assert!((parse_fit_number("-9.5", &us).unwrap() - (-9.5)).abs() < 1e-12);
        assert!((parse_fit_number("-4,25", &de).unwrap() - (-4.25)).abs() < 1e-12);
        assert!(parse_fit_number("not-a-number", &us).is_none());
        assert!(parse_fit_number("", &us).is_none());
    }

    #[test]
    fn seed_x_domain_bounds_uses_actual_xy_data_range_and_falls_back_when_empty() {
        let mut doc = ProjectDocument::new("Fit Range Seed").unwrap();
        let xy_id = SheetId::try_new("xy-dose").unwrap();
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
        for (r, x) in [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0].into_iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(x);
            *xy.data_sets[0].cell_mut(r, 0).unwrap() = Cell::number(10.0 + r as f64 * 15.0);
        }
        doc.data_sheets.push(DataSheet::new(xy_id.clone(), "Dose", TableArchetype::Xy(xy)).unwrap());

        let nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        let spec = AnalysisSpec::new("fit-1", xy_id, AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        assert_eq!(seed_x_domain_bounds(&doc, &spec, &nl), (-9.0, -4.0));

        let empty_id = SheetId::try_new("xy-empty").unwrap();
        let empty_xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
        doc.data_sheets.push(DataSheet::new(empty_id.clone(), "Empty", TableArchetype::Xy(empty_xy)).unwrap());
        let empty_spec = AnalysisSpec::new("fit-empty", empty_id, AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        assert_eq!(seed_x_domain_bounds(&doc, &empty_spec, &nl), (0.0, 100.0));
    }

    #[test]
    fn compute_fit_alerts_blocks_inverted_x_domain_and_inverted_bounds() {
        let us = LocalePreset::for_locale("en");
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.x_range_filter = Some((Some(-4.0), Some(-9.0)));
        let state = FitModalEguiState { x_min_draft: String::from("-4"), x_max_draft: String::from("-9"), ..Default::default() };
        let (alerts, blocking) = compute_fit_alerts(&nl, &[String::from("Bottom")], &state, &us);
        assert!(!alerts.is_empty());
        assert!(blocking.is_some());

        nl.x_range_filter = Some((Some(-9.0), Some(-4.0)));
        nl.parameter_rules.push(ParameterRule {
            name: String::from("Bottom"),
            scope: ParameterScope::Local,
            initial_override: Some(1e-7),
            lower_bound: Some(10.0),
            upper_bound: Some(5.0),
        });
        let valid_x_state = FitModalEguiState { x_min_draft: String::from("-9"), x_max_draft: String::from("-4"), ..Default::default() };
        let (alerts2, blocking2) = compute_fit_alerts(&nl, &[String::from("Bottom")], &valid_x_state, &us);
        assert!(alerts2.iter().any(|a| a.contains("Constraint conflict")));
        assert!(blocking2.is_some());
    }

    #[test]
    fn issue_cb908_invalid_r2_threshold_and_inverted_y_plot_bounds_block_commit() {
        let us = LocalePreset::for_locale("en");
        let params = [String::from("Bottom")];
        let nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        let state = FitModalEguiState { r2_threshold_draft: String::from("1.5"), ..Default::default() };
        assert!(compute_fit_alerts(&nl, &params, &state, &us).1.is_some());

        let mut nl_y = nl.clone();
        nl_y.y_range_filter = Some((Some(5.0), Some(1.0)));
        assert!(compute_fit_alerts(&nl_y, &params, &FitModalEguiState::default(), &us).1.is_some());

        let mut nl_p = nl;
        nl_p.plot_x_min = Some(5.0);
        nl_p.plot_x_max = Some(1.0);
        assert!(compute_fit_alerts(&nl_p, &params, &FitModalEguiState::default(), &us).1.is_some());
    }

    #[test]
    fn compute_fit_alerts_blocks_predicted_y_irls_with_model_comparison_only() {
        let us = LocalePreset::for_locale("en");
        let state = FitModalEguiState::default();
        let params = vec![String::from("Slope"), String::from("YIntercept")];

        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.weighting = WeightingScheme::RelativeSquare;
        nl.weighting_source = WeightingSource::PredictedY;
        assert!(uses_predicted_y_irls(&nl));

        // Without model comparison, Predicted-Y IRLS fits are allowed cleanly.
        let (alerts_plain, blocking_plain) = compute_fit_alerts(&nl, &params, &state, &us);
        assert!(alerts_plain.is_empty(), "plain Predicted-Y IRLS fit should not raise alerts: {alerts_plain:?}");
        assert!(blocking_plain.is_none());

        // With any comparison method (F, AICc, LRT), Predicted-Y IRLS raises a blocking comparison alert.
        for cmp in [
            ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: String::from("quadratic") },
            ModelComparisonSpec::Aicc { alternative_equation_id: String::from("quadratic") },
            ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: String::from("quadratic") },
        ] {
            nl.comparison = Some(cmp);
            let (alerts, blocking) = compute_fit_alerts(&nl, &params, &state, &us);
            assert!(alerts.iter().any(|a| a.contains("Predicted-Y IRLS")), "expected Predicted-Y IRLS comparison alert, got {alerts:?}");
            assert!(blocking.is_some(), "expected blocking alert under Predicted-Y IRLS comparison");
        }

        // Switching to Observed-Y weighting lifts the Predicted-Y IRLS block.
        nl.weighting_source = WeightingSource::ObservedY;
        assert!(!uses_predicted_y_irls(&nl));
        let (alerts_obs, blocking_obs) = compute_fit_alerts(&nl, &params, &state, &us);
        assert!(alerts_obs.is_empty(), "Observed-Y nested LRT should not alert: {alerts_obs:?}");
        assert!(blocking_obs.is_none());

        // Poisson deviance ignores weighting_source and does not trigger Predicted-Y IRLS withholding.
        nl.weighting_source = WeightingSource::PredictedY;
        nl.method = FitMethod::PoissonDeviance;
        assert!(!uses_predicted_y_irls(&nl));
        let (alerts_pois, blocking_pois) = compute_fit_alerts(&nl, &params, &state, &us);
        assert!(alerts_pois.is_empty(), "Poisson deviance should not trigger Predicted-Y IRLS block: {alerts_pois:?}");
        assert!(blocking_pois.is_none());
    }

    #[test]
    fn sync_fit_modal_state_reformats_drafts_on_decimal_separator_change() {
        let doc = ProjectDocument::new("Fit Locale Sync").unwrap();
        let res_id = SheetId::try_new("res-fit").unwrap();
        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.flag_r_squared_below = Some(0.95);
        nl.x_range_filter = Some((Some(0.5), Some(10.25)));
        nl.parameter_rules.push(ParameterRule {
            name: String::from("Slope"),
            scope: ParameterScope::Constant(1.5),
            initial_override: Some(2.25),
            lower_bound: Some(-0.5),
            upper_bound: Some(5.5),
        });
        let spec =
            AnalysisSpec::new(res_id.clone(), SheetId::try_new("xy-1").unwrap(), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        let ep = crate::dialogs_canvas::EditAnalysisParametersState::default();
        let us = LocalePreset::for_locale("en");
        let de = LocalePreset::for_locale("de");
        let mut state = FitModalEguiState::default();
        let mut intents = crate::egui_shell::PendingUiIntents::default();

        super::sync_fit_modal_state(
            super::FitSyncCtx { result_sheet_id: &res_id, doc: &doc, ep: &ep, spec: &spec, nl: &nl, preset: &us },
            &mut state,
            &mut intents,
        );
        assert_eq!(state.r2_threshold_draft, "0.95");
        assert_eq!(state.x_min_draft, "0.5");
        assert_eq!(state.constant_drafts.get("Slope").map(String::as_str), Some("1.5"));
        assert_eq!(state.open_generation, 1);

        super::sync_fit_modal_state(
            super::FitSyncCtx { result_sheet_id: &res_id, doc: &doc, ep: &ep, spec: &spec, nl: &nl, preset: &de },
            &mut state,
            &mut intents,
        );
        assert_eq!(state.r2_threshold_draft, "0,95");
        assert_eq!(state.x_min_draft, "0,5");
        assert_eq!(state.x_max_draft, "10,25");
        assert_eq!(state.constant_drafts.get("Slope").map(String::as_str), Some("1,5"));
        assert_eq!(state.initial_override_drafts.get("Slope").map(String::as_str), Some("2,25"));
        assert_eq!(state.lower_bound_drafts.get("Slope").map(String::as_str), Some("-0,5"));
        assert_eq!(state.upper_bound_drafts.get("Slope").map(String::as_str), Some("5,5"));
        let (alerts, blocking) = compute_fit_alerts(&nl, &[String::from("Slope"), String::from("YIntercept")], &state, &de);
        assert!(alerts.is_empty(), "reformatted comma drafts must produce zero alerts: {alerts:?}");
        assert!(blocking.is_none());
    }

    #[test]
    fn cb_1909_and_cb_1910_default_param_rule_preserves_shared_global_and_prunes_stale_comparison() {
        use std::cell::RefCell;

        // CB-1909: Gaddum/Schild model defines pA2 as SharedGlobal by default; UI seed must preserve it.
        let schild_nl = NonlinearFitSpec::new("ec50_shift_gaddum_schild");
        let rule = super::default_param_rule_for_model(&schild_nl, "pA2");
        assert_eq!(rule.scope, ParameterScope::SharedGlobal, "Schild pA2 must default to SharedGlobal, not Local");

        // CB-1910 / CB-1911: Switching equations prunes stale comparison questions referencing old params.
        let mut nl = NonlinearFitSpec::new("one_phase_decay");
        nl.comparison_question =
            Some(curvebook_doc::ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("LogEC50"), theoretical_value: -6.0 });
        nl.comparison_method = Some(curvebook_doc::ModelComparisonMethod::ExtraSumOfSquaresF);
        let cache = RefCell::new(crate::egui_shell::fit_modal::DslCompileCache::default());
        super::prune_fit_stale_parameter_refs(&mut nl, &cache);
        assert!(nl.comparison_question.is_none(), "stale LogEC50 comparison must be cleared for one_phase_decay");
        assert!(nl.comparison_method.is_none());
    }
}
