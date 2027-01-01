//! Survival analysis, competing risks, ROC, GLM, simple logistic, PCA, correlation, clustering, MI, and MANOVA.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ClusterDirection, ClusterDistance, ClusterLinkage, CmhSpec, CompetingRisksSpec, CorrelationMethod, CoxTieMethod,
    ErrorCode, GlmFamily, GlmSpec, KMeansAlgorithm, ManovaSpec, MultipleVariablesTable, MultiplicitySpec, MultivariateSpec, PcaRetentionRule,
    RegressionCiMethod, RocSpec, SimpleLogisticSpec, SurvivalAnalysisSpec, SurvivalDisplayMetric, SurvivalOtherValuePolicy, SurvivalStatusCode,
    SurvivalStatusCodes, VariableColumn, VariableRole, XyTable,
};
use serde_json::Value;

use super::super::helpers::{bad_input, parse_serde_enum};
use super::compare_groups::{apply_multiplicity_override, is_key_allowed_for_multiplicity};
use super::{apply_enum_field, apply_opt_enum_field, norm_alnum_lower, parse_usize_json_value};
use crate::EngineError;

pub(super) fn default_multivariate_numeric_columns(mv: &curvebook_doc::MultipleVariablesTable) -> Vec<usize> {
    let continuous: Vec<usize> = mv
        .variables
        .iter()
        .enumerate()
        .filter(|(_, v)| v.role == VariableRole::Continuous && v.cells.iter().any(|c| c.active_number().is_some_and(f64::is_finite)))
        .map(|(i, _)| i)
        .collect();
    if continuous.len() >= 2 {
        return continuous;
    }
    let numeric: Vec<usize> = mv
        .variables
        .iter()
        .enumerate()
        .filter(|(_, v)| {
            !matches!(v.role, VariableRole::Categorical | VariableRole::Label)
                && v.cells.iter().any(|c| c.active_number().is_some_and(f64::is_finite))
        })
        .map(|(i, _)| i)
        .collect();
    if numeric.len() >= 2 {
        return numeric;
    }
    Vec::new()
}

pub(super) fn validate_survival_multivariate_spec_semantics(spec: &AnalysisSpec) -> Result<(), EngineError> {
    match &spec.kind {
        AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: Some(outcome_col), .. }) => {
            if spec.selected_data_sets.contains(outcome_col) {
                return Err(bad_input(format!(
                    "PCR `pcr_outcome_column` ({outcome_col}) cannot overlap `selected_data_sets` predictors (target leakage)"
                )));
            }
        }
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { imputations_m, max_iters, .. }) => {
            if !(2..=50).contains(imputations_m) {
                return Err(bad_input(format!("multiple imputation `imputations_m` ({imputations_m}) must be in 2..=50")));
            }
            if !(1..=100).contains(max_iters) {
                return Err(bad_input(format!("multiple imputation `max_iters` ({max_iters}) must be in 1..=100")));
            }
        }
        AnalysisKind::Multivariate(MultivariateSpec::Clustering { k_means_k, k_sweep_max, cut_height, .. }) => {
            if let Some(k) = k_means_k
                && *k < 2
            {
                return Err(bad_input("`k_means_k` must be >= 2"));
            }
            if let Some(k_max) = k_sweep_max
                && *k_max < 2
            {
                return Err(bad_input("`k_sweep_max` must be >= 2"));
            }
            if let Some(h) = cut_height
                && (!h.is_finite() || *h < 0.0)
            {
                return Err(bad_input("`cut_height` must be finite and >= 0"));
            }
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            if let Some(c) = glm.classification_cutoff
                && (!c.is_finite() || c <= 0.0 || c >= 1.0)
            {
                return Err(bad_input(format!("GLM `classification_cutoff` ({c}) must lie strictly in (0, 1)")));
            }
        }
        AnalysisKind::SimpleLogisticRegression(sl) => {
            if !sl.classification_cutoff.is_finite() || sl.classification_cutoff <= 0.0 || sl.classification_cutoff >= 1.0 {
                return Err(bad_input(format!("simple logistic `classification_cutoff` ({}) must lie strictly in (0, 1)", sl.classification_cutoff)));
            }
            if sl.plot_x_min.is_some_and(|lo| !lo.is_finite()) {
                return Err(bad_input("`plot_x_min` must be finite"));
            }
            if sl.plot_x_max.is_some_and(|hi| !hi.is_finite()) {
                return Err(bad_input("`plot_x_max` must be finite"));
            }
            if let (Some(lo), Some(hi)) = (sl.plot_x_min, sl.plot_x_max)
                && hi <= lo
            {
                return Err(bad_input("`plot_x_max` must be strictly greater than `plot_x_min`"));
            }
            if let Some(seg) = sl.plot_segments
                && !(1..=SimpleLogisticSpec::MAX_PLOT_SEGMENTS).contains(&seg)
            {
                return Err(bad_input(format!("`plot_segments` ({seg}) must be in 1..={}", SimpleLogisticSpec::MAX_PLOT_SEGMENTS)));
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            multiplicity,
            compute_rmst,
            rmst_horizon,
            event_code,
            censored_code,
            status_codes,
            ..
        }) => {
            super::compare_groups::validate_multiplicity_spec_semantics(multiplicity, true, true)?;
            if *compute_rmst && rmst_horizon.is_none() {
                return Err(bad_input("`rmst_horizon` is required when `compute_rmst` is true; enter a finite positive time horizon (tau > 0)"));
            }
            if let Some(tau) = rmst_horizon
                && (!tau.is_finite() || *tau <= 0.0)
            {
                return Err(bad_input("`rmst_horizon` must be a finite positive time horizon (tau > 0)"));
            }
            validate_survival_status_pair(*event_code, *censored_code, status_codes.as_ref())?;
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { event_code, censored_code, status_codes, .. }) => {
            validate_survival_status_pair(*event_code, *censored_code, status_codes.as_ref())?;
        }
        AnalysisKind::CompetingRisks(cr) if !cr.gray_rho.is_finite() => {
            return Err(bad_input("`gray_rho` must be finite"));
        }
        _ => {}
    }
    Ok(())
}

fn validate_survival_status_pair(
    event_code: Option<f64>,
    censored_code: Option<f64>,
    status_codes: Option<&SurvivalStatusCodes>,
) -> Result<(), EngineError> {
    let ev = status_codes.and_then(|sc| sc.event.clone()).unwrap_or_else(|| SurvivalStatusCode::Number(event_code.unwrap_or(1.0)));
    let cen = status_codes.and_then(|sc| sc.censored.clone()).unwrap_or_else(|| SurvivalStatusCode::Number(censored_code.unwrap_or(0.0)));
    if !ev.is_valid() {
        return Err(bad_input("`event_code` must be a finite number or non-empty text"));
    }
    if !cen.is_valid() {
        return Err(bad_input("`censored_code` must be a finite number or non-empty text"));
    }
    if ev.conflicts_with(&cen) {
        return Err(bad_input(format!("`event_code` ({}) and `censored_code` ({}) must be distinct", ev.display_label(), cen.display_label())));
    }
    Ok(())
}

fn apply_survival_code_override(
    raw: &Value,
    field_name: &str,
    legacy_slot: &mut Option<f64>,
    typed_slot: &mut Option<SurvivalStatusCode>,
) -> Result<(), EngineError> {
    if raw.is_null() {
        *legacy_slot = None;
        *typed_slot = None;
        return Ok(());
    }
    if let Some(n) = raw.as_f64() {
        if !n.is_finite() {
            return Err(bad_input(format!("`{field_name}` must be finite")));
        }
        *legacy_slot = Some(n);
        *typed_slot = None;
        return Ok(());
    }
    if let Some(s) = raw.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err(bad_input(format!("`{field_name}` must not be empty or whitespace")));
        }
        *legacy_slot = None;
        *typed_slot = Some(SurvivalStatusCode::Text(trimmed.to_owned()));
        return Ok(());
    }
    Err(bad_input(format!("`{field_name}` must be a finite number, non-empty string, or null")))
}

fn apply_survival_status_overrides(
    norm: &Value,
    event_code: &mut Option<f64>,
    censored_code: &mut Option<f64>,
    status_codes: &mut Option<SurvivalStatusCodes>,
) -> Result<(), EngineError> {
    let touched = norm.get("status_codes").is_some() || norm.get("event_code").is_some() || norm.get("censored_code").is_some();
    if !touched {
        return Ok(());
    }
    let mut next_typed = status_codes.clone().unwrap_or_default();
    if let Some(raw_sc) = norm.get("status_codes") {
        if raw_sc.is_null() {
            next_typed = SurvivalStatusCodes::default();
        } else {
            next_typed =
                serde_json::from_value::<SurvivalStatusCodes>(raw_sc.clone()).map_err(|err| bad_input(format!("invalid `status_codes`: {err}")))?;
            if let Some(ev) = &next_typed.event
                && !ev.is_valid()
            {
                return Err(bad_input("`status_codes.event` must be a finite number or non-empty text"));
            }
            if let Some(cen) = &next_typed.censored
                && !cen.is_valid()
            {
                return Err(bad_input("`status_codes.censored` must be a finite number or non-empty text"));
            }
        }
    }
    if let Some(raw_ev) = norm.get("event_code") {
        apply_survival_code_override(raw_ev, "event_code", event_code, &mut next_typed.event)?;
    }
    if let Some(raw_cen) = norm.get("censored_code") {
        apply_survival_code_override(raw_cen, "censored_code", censored_code, &mut next_typed.censored)?;
    }
    *status_codes = (!next_typed.is_empty()).then_some(next_typed);
    validate_survival_status_pair(*event_code, *censored_code, status_codes.as_ref())
}

fn is_binary_status_col(mv: &MultipleVariablesTable, col_idx: usize, event: &SurvivalStatusCode, censored: &SurvivalStatusCode) -> bool {
    let Some(var) = mv.variables.get(col_idx) else { return false };
    let mut count = 0_usize;
    for cell in &var.cells {
        if cell.excluded || cell.is_empty() {
            continue;
        }
        if event.matches_cell(cell) || censored.matches_cell(cell) {
            count += 1;
        } else {
            return false;
        }
    }
    count > 0
}

pub(super) fn persist_mv_km_defaults(mv: &MultipleVariablesTable, selected: &[usize], surv: &mut SurvivalAnalysisSpec) {
    let SurvivalAnalysisSpec::KaplanMeier {
        mv_time_column,
        mv_status_column,
        mv_group_column,
        mv_status_columns,
        mv_group_columns,
        event_code,
        censored_code,
        status_codes,
        ..
    } = surv
    else {
        return;
    };
    let (ev_code, cen_code) = match status_codes.as_ref() {
        Some(sc) => (sc.resolve_event(*event_code), sc.resolve_censored(*censored_code)),
        None => (SurvivalStatusCode::Number(event_code.unwrap_or(1.0)), SurvivalStatusCode::Number(censored_code.unwrap_or(0.0))),
    };
    let n_vars = mv.variables.len();
    if mv_time_column.is_some_and(|t| t >= n_vars)
        || mv_status_column.is_some_and(|s| s >= n_vars)
        || mv_group_column.is_some_and(|g| g >= n_vars)
        || mv_status_columns.iter().any(|&s| s >= n_vars)
        || mv_group_columns.iter().any(|&g| g >= n_vars)
    {
        return;
    }
    let was_time_none = mv_time_column.is_none();
    let has_explicit_status = mv_status_column.is_some() || !mv_status_columns.is_empty();
    let has_explicit_group = mv_group_column.is_some() || !mv_group_columns.is_empty();
    let pool: Vec<usize> = if selected.is_empty() { (0..n_vars).collect() } else { selected.iter().copied().filter(|&i| i < n_vars).collect() };
    let is_group_col = |i: usize| Some(i) == *mv_group_column || mv_group_columns.contains(&i);
    if !has_explicit_status {
        let candidates: Vec<usize> = pool
            .iter()
            .copied()
            .filter(|&i| Some(i) != *mv_time_column && !is_group_col(i) && is_binary_status_col(mv, i, &ev_code, &cen_code))
            .collect();
        let preferred = candidates.iter().copied().find(|&i| {
            mv.variables.get(i).is_some_and(|v| {
                let lower = v.title.to_ascii_lowercase();
                ["status", "event", "censor", "death"].iter().any(|h| lower.contains(h))
            })
        });
        let Some(chosen) = preferred.or_else(|| candidates.first().copied()) else { return };
        *mv_status_column = Some(chosen);
    }
    let is_status_col = |i: usize| Some(i) == *mv_status_column || mv_status_columns.contains(&i);
    let time_col = match *mv_time_column {
        Some(t) => t,
        None => {
            let candidates: Vec<usize> = pool
                .iter()
                .copied()
                .filter(|&i| {
                    !is_status_col(i)
                        && !is_group_col(i)
                        && mv.variables.get(i).is_some_and(|v| {
                            v.role != VariableRole::Categorical && v.cells.iter().filter_map(|c| c.active_number()).any(|x| x >= 0.0)
                        })
                })
                .collect();
            let preferred = candidates.iter().copied().find(|&i| {
                mv.variables.get(i).is_some_and(|v| {
                    let lower = v.title.to_ascii_lowercase();
                    ["time", "surv", "follow", "dur", "day", "month", "year"].iter().any(|h| lower.contains(h))
                })
            });
            let Some(chosen) = preferred.or_else(|| candidates.first().copied()) else { return };
            *mv_time_column = Some(chosen);
            chosen
        }
    };
    if is_status_col(time_col) {
        return;
    }
    if !has_explicit_group && (was_time_none || !has_explicit_status || !selected.is_empty()) {
        *mv_group_column = pool
            .iter()
            .copied()
            .find(|&i| i != time_col && !is_status_col(i) && mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical));
    }
}

fn manova_column_is_numeric(col: &VariableColumn) -> bool {
    matches!(col.role, VariableRole::Continuous | VariableRole::Calculated)
        || (col.role != VariableRole::Label && col.cells.iter().any(|c| c.active_number().is_some()))
}

pub(super) fn persist_mv_manova_defaults(mv: &MultipleVariablesTable, selected: &[usize], manova: &mut ManovaSpec) {
    let n_vars = mv.variables.len();
    if n_vars < 3 || manova.group_column.is_some_and(|g| g >= n_vars) || manova.response_columns.iter().any(|&c| c >= n_vars) {
        return;
    }
    let group_col_idx = match manova.group_column {
        Some(idx) => idx,
        None => {
            let Some(inferred) = mv
                .variables
                .iter()
                .position(|v| v.role == VariableRole::Categorical)
                .or_else(|| mv.variables.iter().position(|v| !manova_column_is_numeric(v)))
            else {
                return;
            };
            if manova.response_columns.contains(&inferred) {
                return;
            }
            inferred
        }
    };
    if manova.response_columns.is_empty() {
        let raw_responses: Vec<usize> = if !selected.is_empty() {
            selected.iter().copied().filter(|&c| c < n_vars && c != group_col_idx).collect()
        } else {
            (0..n_vars).filter(|&c| c != group_col_idx && mv.variables.get(c).is_some_and(manova_column_is_numeric)).collect()
        };
        let mut deduped = Vec::with_capacity(raw_responses.len());
        for c in raw_responses {
            if !deduped.contains(&c) {
                deduped.push(c);
            }
        }
        if deduped.len() < 2 {
            return;
        }
        manova.response_columns = deduped;
    }
    if manova.group_column.is_none() {
        manova.group_column = Some(group_col_idx);
    }
}

fn cmh_is_count_like_title(title: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    matches!(
        t.as_str(),
        "count"
            | "counts"
            | "freq"
            | "frequency"
            | "frequencies"
            | "n"
            | "weight"
            | "weights"
            | "cases"
            | "subjects"
            | "total"
            | "obs"
            | "observations"
    ) || t.contains("count")
        || t.contains("freq")
}

fn cmh_column_is_valid_auto_count(col: &VariableColumn) -> bool {
    const TWO_POW_64: f64 = (1_u128 << 64) as f64;
    if !matches!(col.role, VariableRole::Continuous | VariableRole::Calculated) || !cmh_is_count_like_title(&col.title) {
        return false;
    }
    let mut saw_active = false;
    for cell in &col.cells {
        if let Some(v) = cell.active_number() {
            if !v.is_finite() || v < 0.0 || v.fract() != 0.0 || v >= TWO_POW_64 {
                return false;
            }
            saw_active = true;
        }
    }
    saw_active
}

pub(super) fn persist_mv_cmh_defaults(mv: &MultipleVariablesTable, cmh: &mut CmhSpec) {
    let n_vars = mv.variables.len();
    if n_vars < 3
        || cmh.exposure_column.is_some_and(|i| i >= n_vars)
        || cmh.outcome_column.is_some_and(|i| i >= n_vars)
        || cmh.stratum_column.is_some_and(|i| i >= n_vars)
        || cmh.count_column.is_some_and(|i| i >= n_vars)
    {
        return;
    }
    let cat_cols: Vec<usize> = (0..n_vars).filter(|&i| mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical)).collect();
    let pick_cat = |explicit: Option<usize>, used: &[usize]| -> Option<usize> {
        if let Some(idx) = explicit { (!used.contains(&idx)).then_some(idx) } else { cat_cols.iter().copied().find(|c| !used.contains(c)) }
    };
    let Some(exp_col) = pick_cat(cmh.exposure_column, &[]) else { return };
    let Some(out_col) = pick_cat(cmh.outcome_column, &[exp_col]) else { return };
    let Some(str_col) = pick_cat(cmh.stratum_column, &[exp_col, out_col]) else { return };
    if cmh.count_column.is_some_and(|c| c == exp_col || c == out_col || c == str_col) {
        return;
    }
    let cnt_col = cmh.count_column.or_else(|| {
        (0..n_vars).find(|&i| i != exp_col && i != out_col && i != str_col && mv.variables.get(i).is_some_and(cmh_column_is_valid_auto_count))
    });
    cmh.exposure_column = Some(exp_col);
    cmh.outcome_column = Some(out_col);
    cmh.stratum_column = Some(str_col);
    if cmh.count_column.is_none() {
        cmh.count_column = cnt_col;
    }
}

fn cr_column_is_numeric_candidate(col: &VariableColumn) -> bool {
    !matches!(col.role, VariableRole::Categorical | VariableRole::Label)
        && (matches!(col.role, VariableRole::Continuous | VariableRole::Calculated) || col.cells.iter().any(|c| c.active_number().is_some()))
}

fn title_matches_any_hint(title: &str, hints: &[&str]) -> bool {
    let lower = title.to_ascii_lowercase();
    hints.iter().any(|h| lower.contains(h))
}

pub(super) fn persist_mv_competing_risks_defaults(mv: &MultipleVariablesTable, selected: &[usize], cr: &mut CompetingRisksSpec) {
    let n_vars = mv.variables.len();
    if n_vars < 2
        || cr.time_column.is_some_and(|i| i >= n_vars)
        || cr.status_column.is_some_and(|i| i >= n_vars)
        || cr.group_column.is_some_and(|i| i >= n_vars)
    {
        return;
    }
    let selected_pool: Vec<usize> =
        if selected.is_empty() { (0..n_vars).collect() } else { selected.iter().copied().filter(|&i| i < n_vars).collect() };
    let numeric_cols: Vec<usize> =
        selected_pool.iter().copied().filter(|&i| mv.variables.get(i).is_some_and(cr_column_is_numeric_candidate)).collect();
    let Some(time_col) = cr.time_column.or_else(|| {
        numeric_cols
            .iter()
            .copied()
            .find(|&i| mv.variables.get(i).is_some_and(|v| title_matches_any_hint(&v.title, &["time", "surv", "follow", "dur"])))
            .or_else(|| numeric_cols.first().copied())
    }) else {
        return;
    };
    let status_col = match cr.status_column {
        Some(idx) if idx != time_col => idx,
        Some(_) => return,
        None => {
            let Some(inferred) = numeric_cols
                .iter()
                .copied()
                .find(|&i| {
                    i != time_col && mv.variables.get(i).is_some_and(|v| title_matches_any_hint(&v.title, &["status", "event", "cause", "censor"]))
                })
                .or_else(|| numeric_cols.iter().copied().find(|&i| i != time_col))
            else {
                return;
            };
            inferred
        }
    };
    let group_col = match cr.group_column {
        Some(idx) if idx != time_col && idx != status_col => Some(idx),
        Some(_) => return,
        None => selected_pool
            .iter()
            .copied()
            .find(|&i| i != time_col && i != status_col && mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical)),
    };
    cr.time_column = Some(time_col);
    cr.status_column = Some(status_col);
    if cr.group_column.is_none() {
        cr.group_column = group_col;
    }
}

/// Apply the `SP8.4` Holm–Bonferroni pairwise multiplicity default to a newly created
/// Kaplan–Meier analysis with `>= 3` cohorts when the caller omitted `multiplicity`
/// (leaving 1- and 2-cohort analyses unadjusted as `MultiplicityMethod::None`).
pub(super) fn apply_default_km_multiplicity_for_sheet(source_ds: &curvebook_doc::DataSheet, selected_data_sets: &[usize], kind: &mut AnalysisKind) {
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        multiplicity,
        mv_time_column,
        mv_status_column,
        mv_status_columns,
        mv_group_column,
        mv_group_columns,
        ..
    }) = kind
    {
        let infer_mv_group =
            mv_time_column.is_none() || (mv_status_column.is_none() && mv_status_columns.is_empty()) || !selected_data_sets.is_empty();
        multiplicity.method =
            SurvivalAnalysisSpec::default_km_multiplicity_method(source_ds, selected_data_sets, *mv_group_column, mv_group_columns, infer_mv_group);
    }
}

pub(super) fn validate_mv_km_selected_columns(source_ds: &curvebook_doc::DataSheet, spec: &AnalysisSpec) -> Result<(), EngineError> {
    let curvebook_doc::TableArchetype::MultipleVariables(_) = &source_ds.archetype else {
        return Ok(());
    };
    let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        mv_time_column,
        mv_status_column,
        mv_status_columns,
        mv_group_column,
        mv_group_columns,
        ..
    }) = &spec.kind
    else {
        return Ok(());
    };
    if spec.selected_data_sets.is_empty() {
        return Ok(());
    }
    let mut used: Vec<usize> = Vec::new();
    for &c in mv_time_column
        .iter()
        .chain(mv_status_column.iter())
        .chain(mv_status_columns.iter())
        .chain(mv_group_column.iter())
        .chain(mv_group_columns.iter())
    {
        if !used.contains(&c) {
            used.push(c);
        }
    }
    if used.is_empty() {
        return Ok(());
    }
    let extras: Vec<usize> = spec.selected_data_sets.iter().copied().filter(|c| !used.contains(c)).collect();
    let missing: Vec<usize> = used.iter().copied().filter(|c| !spec.selected_data_sets.contains(c)).collect();
    if !extras.is_empty() || !missing.is_empty() {
        return Err(bad_input(format!("`selected_data_sets` {:?} does not match the Kaplan-Meier columns {used:?}", spec.selected_data_sets))
            .with_remediation(
                "Select only the time, status, and optional grouping columns, or omit `selected_data_sets` when naming columns explicitly.",
            ));
    }
    Ok(())
}

pub(super) fn is_key_allowed_for_survival_multivariate(kind: &AnalysisKind, key: &str) -> bool {
    match kind {
        AnalysisKind::Multivariate(mv) => is_key_allowed_for_multivariate(mv, key),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            matches!(
                key,
                "log_rank_mantel_cox"
                    | "gehan_breslow_wilcoxon"
                    | "trend_test"
                    | "asymmetrical_greenwood_ci"
                    | "mv_time_column"
                    | "mv_status_column"
                    | "mv_group_column"
                    | "event_code"
                    | "censored_code"
                    | "status_codes"
                    | "treat_other_as"
                    | "ratio_median_ci"
                    | "mv_status_columns"
                    | "mv_group_columns"
                    | "compute_rmst"
                    | "rmst_horizon"
                    | "reference_group"
                    | "display_metric"
            ) || is_key_allowed_for_multiplicity(multiplicity, key, true, true)
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. }) => matches!(
            key,
            "time_column"
                | "status_column"
                | "predictor_columns"
                | "reference_levels"
                | "tie_method"
                | "formula"
                | "covariate_profiles"
                | "nested_comparison"
                | "emit_cox_snell_residuals"
                | "ci_method"
                | "event_code"
                | "censored_code"
                | "status_codes"
                | "treat_other_as"
        ),
        _ => false,
    }
}

fn is_key_allowed_for_multivariate(mv: &MultivariateSpec, key: &str) -> bool {
    match mv {
        MultivariateSpec::Pca { .. } => {
            matches!(key, "standardize" | "parallel_analysis_seed" | "pcr_outcome_column" | "retention_rule" | "emit_extra_matrices")
        }
        MultivariateSpec::CorrelationMatrix { .. } => {
            matches!(key, "spearman" | "spearman_rank" | "method")
        }
        MultivariateSpec::Clustering { .. } => matches!(
            key,
            "k_means_k"
                | "k_clusters"
                | "distance"
                | "linkage"
                | "k_sweep_max"
                | "consensus_optimal_k"
                | "kmeans_algorithm"
                | "cluster_direction"
                | "cut_height"
                | "emit_anova_tab"
        ),
        MultivariateSpec::MultipleImputation { .. } => {
            matches!(key, "imputations_m" | "max_iters" | "seed" | "response_column" | "predictor_columns")
        }
    }
}

pub(super) fn validate_xy_glm_params(xy: &XyTable, selected_data_sets: &[usize], glm: &GlmSpec) -> Result<(), EngineError> {
    if xy.y_subcolumn_mode.is_pre_summarized() {
        return Err(bad_input("XY GLM requires raw replicate or single-Y values rather than pre-summarized statistics"));
    }
    for &idx in selected_data_sets {
        if idx >= xy.data_sets.len() {
            return Err(bad_input(format!("selected dataset index {idx} out of range for XY table with {} Y data sets", xy.data_sets.len())));
        }
    }
    if glm.response_column >= xy.data_sets.len() {
        return Err(bad_input(format!(
            "GLM `response_column` {} out of range for XY table with {} Y data sets",
            glm.response_column,
            xy.data_sets.len()
        )));
    }
    if selected_data_sets.len() > 1 {
        return Err(bad_input(format!(
            "`selected_data_sets` {selected_data_sets:?} selects {} Y data sets, but XY GLM fits a single Y response column",
            selected_data_sets.len()
        ))
        .with_remediation("Select a single Y data set index in `selected_data_sets`, or omit `selected_data_sets`."));
    }
    if let [only_ds] = selected_data_sets
        && glm.response_column != 0
        && glm.response_column != *only_ds
    {
        return Err(bad_input(format!("GLM `response_column` {} does not match selected XY dataset {}", glm.response_column, only_ds)));
    }
    if glm.predictor_columns.is_empty() {
        return Err(EngineError::with_code(ErrorCode::InsufficientData, "XY GLM requires one X predictor column in `predictor_columns`"));
    }
    let max_pred_space = xy.data_sets.len().max(2);
    for &pc in &glm.predictor_columns {
        if pc >= max_pred_space {
            return Err(bad_input(format!("GLM predictor column {pc} out of range for XY table")));
        }
    }
    if !matches!(glm.predictor_columns.as_slice(), &[pc] if pc < 2) {
        return Err(bad_input("XY GLM supports a single X predictor (`predictor_columns: [0]` or `[1]`)"));
    }
    Ok(())
}

pub(super) fn resolve_survival_multivariate_shorthand(name: &str) -> Option<AnalysisKind> {
    let kind = match name {
        "kaplan_meier" | "survival" | "log_rank" => AnalysisKind::Survival(default_km_survival()),
        "cox_ph" | "cox" => AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            reference_levels: Vec::new(),
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: SurvivalOtherValuePolicy::default(),
            status_codes: None,
        }),
        "roc" => AnalysisKind::RocCurve(RocSpec::default()),
        "glm" | "linear_glm" | "multiple_linear" => AnalysisKind::GeneralizedLinearModel(default_glm(GlmFamily::Linear)),
        "logistic_glm" | "multiple_logistic" => AnalysisKind::GeneralizedLinearModel(default_glm(GlmFamily::Logistic)),
        "poisson_glm" | "multiple_poisson" => AnalysisKind::GeneralizedLinearModel(default_glm(GlmFamily::Poisson)),
        "negbin_glm" | "negative_binomial_glm" => AnalysisKind::GeneralizedLinearModel(default_glm(GlmFamily::NegativeBinomial)),
        "simple_logistic" | "simple_logistic_regression" | "stats.simple_logistic" | "xy_logistic" => {
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())
        }
        "pca" | "stats.pca" | "principal_components" | "pcr" | "stats.pcr" | "principal_component_regression" => {
            AnalysisKind::Multivariate(default_pca())
        }
        "correlation" | "correlation_matrix" => {
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None })
        }
        "kendall" | "kendall_tau_b" | "kendall_correlation" => {
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::KendallTauB) })
        }
        "clustering" | "kmeans" => AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: (name == "kmeans").then_some(3),
            distance: ClusterDistance::default(),
            linkage: ClusterLinkage::default(),
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: KMeansAlgorithm::default(),
            cluster_direction: ClusterDirection::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
        "multiple_imputation" | "stats.multiple_imputation" | "mice" => AnalysisKind::Multivariate(default_multiple_imputation(42)),
        "manova" | "one_way_manova" | "stats.manova" => AnalysisKind::Manova(ManovaSpec::default()),
        "competing_risks" | "competing_risk" | "cif" | "aalen_johansen" | "gray_test" | "stats.competing_risks" => {
            AnalysisKind::CompetingRisks(CompetingRisksSpec::default())
        }
        _ => return None,
    };
    Some(kind)
}

pub(super) fn apply_survival_multivariate_overrides(kind: &mut AnalysisKind, norm: &Value) -> Result<(), EngineError> {
    match kind {
        AnalysisKind::Survival(spec) => match spec {
            SurvivalAnalysisSpec::KaplanMeier {
                multiplicity,
                event_code,
                censored_code,
                status_codes,
                treat_other_as,
                reference_group,
                display_metric,
                ..
            } => {
                apply_enum_field(norm, "treat_other_as", treat_other_as, "`treat_other_as`")?;
                if let Some(raw_dm) = norm.get("display_metric") {
                    if raw_dm.is_null() {
                        *display_metric = None;
                    } else {
                        let parsed: SurvivalDisplayMetric = parse_serde_enum(raw_dm, "KM `display_metric`")?;
                        *display_metric = Some(parsed);
                    }
                }
                apply_survival_status_overrides(norm, event_code, censored_code, status_codes)?;
                apply_multiplicity_override(multiplicity, norm, true, true)?;
                if let Some(val) = norm.get("reference_group") {
                    *reference_group = if val.is_null() {
                        None
                    } else {
                        Some(serde_json::from_value(val.clone()).map_err(|e| bad_input(format!("invalid `reference_group`: {e}")))?)
                    };
                }
            }
            SurvivalAnalysisSpec::CoxProportionalHazards {
                reference_levels,
                tie_method,
                ci_method,
                event_code,
                censored_code,
                status_codes,
                treat_other_as,
                ..
            } => {
                apply_reference_levels(norm, reference_levels)?;
                apply_enum_field(norm, "tie_method", tie_method, "Cox `tie_method`")?;
                apply_enum_field(norm, "ci_method", ci_method, "Cox `ci_method`")?;
                apply_enum_field(norm, "treat_other_as", treat_other_as, "Cox `treat_other_as`")?;
                apply_survival_status_overrides(norm, event_code, censored_code, status_codes)?;
            }
        },
        AnalysisKind::RocCurve(spec) => {
            apply_enum_field(norm, "ci_method", &mut spec.ci_method, "ROC `ci_method`")?;
            apply_enum_field(norm, "abnormal_direction", &mut spec.abnormal_direction, "ROC `abnormal_direction`")?;
            apply_opt_enum_field(norm, "evaluation_scope", &mut spec.evaluation_scope, "ROC `evaluation_scope`")?;
            if let Some(raw) = norm.get("prespecified_cutpoint") {
                if raw.is_null() {
                    spec.prespecified_cutpoint = None;
                } else if let Some(v) = raw.as_f64() {
                    if !v.is_finite() {
                        return Err(bad_input("ROC `prespecified_cutpoint` must be finite"));
                    }
                    spec.prespecified_cutpoint = Some(v);
                } else {
                    return Err(bad_input("ROC `prespecified_cutpoint` must be a finite number or null"));
                }
            }
        }
        AnalysisKind::GeneralizedLinearModel(spec) => {
            apply_enum_field(norm, "family", &mut spec.family, "GLM `family`")?;
            apply_enum_field(norm, "dispersion_mode", &mut spec.dispersion_mode, "GLM `dispersion_mode`")?;
            apply_enum_field(norm, "ci_method", &mut spec.ci_method, "GLM `ci_method`")?;
            apply_reference_levels(norm, &mut spec.reference_levels)?;
        }
        AnalysisKind::Multivariate(spec) => apply_multivariate_custom_overrides(spec, norm)?,
        AnalysisKind::CompetingRisks(spec) if !spec.gray_rho.is_finite() => {
            return Err(bad_input("`gray_rho` must be finite"));
        }
        _ => {}
    }
    Ok(())
}

fn apply_reference_levels(norm: &Value, target: &mut Vec<(usize, String)>) -> Result<(), EngineError> {
    if let Some(rl) = norm.get("reference_levels") {
        *target = if rl.is_null() { Vec::new() } else { parse_reference_levels(rl)? };
    }
    Ok(())
}

fn apply_multivariate_custom_overrides(spec: &mut MultivariateSpec, norm: &Value) -> Result<(), EngineError> {
    match spec {
        MultivariateSpec::Clustering { distance, linkage, kmeans_algorithm, cluster_direction, .. } => {
            apply_enum_field(norm, "distance", distance, "cluster `distance`")?;
            apply_enum_field(norm, "linkage", linkage, "cluster `linkage`")?;
            apply_enum_field(norm, "kmeans_algorithm", kmeans_algorithm, "`kmeans_algorithm`")?;
            apply_enum_field(norm, "cluster_direction", cluster_direction, "`cluster_direction`")?;
        }
        MultivariateSpec::MultipleImputation { .. } => {}
        MultivariateSpec::Pca { retention_rule, .. } => {
            apply_enum_field(norm, "retention_rule", retention_rule, "PCA `retention_rule`")?;
        }
        MultivariateSpec::CorrelationMatrix { spearman_rank, method } => {
            if let Some(m_val) = norm.get("method") {
                if m_val.is_null() {
                    *method = None;
                } else {
                    let parsed = match m_val.as_str().map(norm_alnum_lower).as_deref() {
                        Some("pearson" | "r") => CorrelationMethod::Pearson,
                        Some("spearman" | "spearmanrank" | "rho") => CorrelationMethod::Spearman,
                        Some("kendall" | "kendalltaub" | "taub") => CorrelationMethod::KendallTauB,
                        _ => parse_serde_enum(m_val, "correlation `method`")?,
                    };
                    *method = Some(parsed);
                    *spearman_rank = parsed == CorrelationMethod::Spearman;
                }
            } else if norm.get("spearman_rank").is_some_and(|v| !v.is_null()) {
                *method = Some(if *spearman_rank { CorrelationMethod::Spearman } else { CorrelationMethod::Pearson });
            }
        }
    }
    Ok(())
}

pub(super) fn default_km_survival() -> SurvivalAnalysisSpec {
    SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: SurvivalOtherValuePolicy::default(),
        status_codes: None,
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    }
}

fn default_multiple_imputation(seed: u64) -> MultivariateSpec {
    MultivariateSpec::MultipleImputation { imputations_m: 5, max_iters: 10, seed, response_column: None, predictor_columns: Vec::new() }
}

fn parse_reference_levels(val: &Value) -> Result<Vec<(usize, String)>, EngineError> {
    let arr = val.as_array().ok_or_else(|| bad_input("`reference_levels` must be an array of `[column_index, level]` pairs"))?;
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        if let Some(pair) = item.as_array() {
            let [col_val, lvl_val] = pair.as_slice() else {
                return Err(bad_input(format!("`reference_levels[{idx}]` must be a `[column_index, level]` pair")));
            };
            let col = parse_usize_json_value(col_val, "reference_levels column")?;
            let lvl = lvl_val
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| bad_input(format!("`reference_levels[{idx}][1]` must be a non-empty string")))?;
            out.push((col, lvl.to_owned()));
        } else if let Some(obj) = item.as_object() {
            if let Some(unknown) = obj.keys().find(|k| !matches!(k.as_str(), "column" | "level")) {
                return Err(bad_input(format!("unknown field `{unknown}` in `reference_levels[{idx}]`")));
            }
            let col_val = obj.get("column").ok_or_else(|| bad_input(format!("`reference_levels[{idx}]` missing `column` index")))?;
            let col = parse_usize_json_value(col_val, "reference_levels column")?;
            let lvl = obj
                .get("level")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| bad_input(format!("`reference_levels[{idx}]` missing non-empty `level`")))?;
            out.push((col, lvl.to_owned()));
        } else {
            return Err(bad_input(format!("`reference_levels[{idx}]` must be `[column_index, level]` or `{{ column, level }}`")));
        }
    }
    Ok(out)
}

fn default_glm(family: GlmFamily) -> GlmSpec {
    GlmSpec { family, response_column: 0, predictor_columns: vec![1], ..GlmSpec::default() }
}

pub(super) fn default_pca() -> MultivariateSpec {
    MultivariateSpec::Pca {
        standardize: true,
        parallel_analysis_seed: Some(42),
        pcr_outcome_column: None,
        retention_rule: PcaRetentionRule::default(),
        emit_extra_matrices: false,
    }
}
