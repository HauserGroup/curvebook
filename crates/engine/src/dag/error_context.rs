//! Human-readable group, column, row, and level context enrichment for analysis failure messages.
//!
//! Translates low-level numeric indices (`control_column = 1`, `group_n = 1`, `reference_levels = 1`,
//! `selected_pairs = 3`, `MissingColumn`, `EmptyInput`, `InsufficientSampleSize`, `ZeroVariance`) into
//! messages naming the exact missing, excluded, unselected, or degenerate group/column/level while
//! preserving existing diagnostic parameter tokens for programmatic callers.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineKind, Cell, CurveContrastFamily, DataSheet, ErrorCode, FactorialAnovaSpec, HookSource, MAX_DATA_SETS,
    MultipleVariablesTable, NormalizeAnchor, ParameterScope, SurvivalAnalysisSpec, TableArchetype, TransformAnalysisSpec, VariableRole,
};
use curvebook_fit::FitError;
use curvebook_stats::StatsError;
use curvebook_transform::TransformError;

#[path = "error_context_pinned.rs"]
mod pinned;

/// Enrich a [`StatsError`] message with human-readable group, column, row, and level names
/// resolved from `source_ds` and `analysis`.
pub(super) fn enrich_stats_error(source_ds: &DataSheet, analysis: &AnalysisSpec, err: &StatsError, base_message: String) -> String {
    match err {
        // F6: preserve the exact three-way column count message without adding raw parameter names.
        StatsError::InvalidParameter { name: "three_way_column_count", .. }
        | StatsError::ReferenceLevelWithoutData { .. }
        | StatsError::DuplicateSubjectGroupEntry { .. }
        | StatsError::ZeroVarianceGroups { .. } => base_message,
        StatsError::InvalidParameter { name, value } => {
            if let Some(context) = describe_stats_invalid_parameter(source_ds, analysis, name, *value) {
                if as_nonneg_usize(*value).is_some_and(|v| v > MAX_DATA_SETS) {
                    format!("{context} (invalid parameter `{name}`)")
                } else {
                    format!("{context} ({base_message})")
                }
            } else {
                base_message
            }
        }
        StatsError::MissingColumn { index } => {
            if *index > MAX_DATA_SETS {
                String::from("referenced column was invalidated by an earlier table edit or conversion")
            } else {
                format!(
                    "referenced column {} is out of range for `{}` ({} column(s)) ({base_message})",
                    index.saturating_add(1),
                    source_ds.title,
                    source_ds.archetype.column_count()
                )
            }
        }
        StatsError::EmptyInput => {
            if let Some(context) = describe_missing_or_insufficient_groups(source_ds, analysis, 1) {
                format!("{context} ({base_message})")
            } else {
                base_message
            }
        }
        StatsError::InsufficientSampleSize { required, .. } => {
            if let Some(context) = describe_missing_or_insufficient_groups(source_ds, analysis, *required) {
                format!("{context} ({base_message})")
            } else {
                base_message
            }
        }
        StatsError::ZeroVariance { .. } => {
            if let Some(context) = describe_zero_variance_groups(source_ds, analysis) {
                format!("{context} ({base_message})")
            } else {
                base_message
            }
        }
        StatsError::DimensionMismatch { expected, actual } => {
            if let Some(context) = describe_dimension_mismatch_groups(source_ds, analysis, *expected, *actual) {
                format!("{context} ({base_message})")
            } else {
                base_message
            }
        }
        _ => base_message,
    }
}

/// Enrich a [`FitError`] message with human-readable curve, column, and MV group names.
pub(super) fn enrich_fit_error(source_ds: &DataSheet, analysis: &AnalysisSpec, err: &FitError, base_message: String) -> String {
    match err {
        FitError::InvalidParameter { name, .. } => {
            if let Some(context) = describe_fit_invalid_parameter(source_ds, analysis, name) {
                format!("{context} ({base_message})")
            } else {
                base_message
            }
        }
        FitError::EmptyInput => {
            if let Some(context) = describe_fit_missing_groups(source_ds, analysis, 1) {
                format!("{context} ({base_message})")
            } else {
                base_message
            }
        }
        FitError::InsufficientData { required, .. } => {
            if let Some(context) = describe_fit_missing_groups(source_ds, analysis, *required) {
                format!("{context} ({base_message})")
            } else {
                base_message
            }
        }
        _ => base_message,
    }
}

/// Enrich a [`TransformError`] message with named out-of-range or empty column context when not
/// already present in `base_message`.
pub(super) fn enrich_transform_error(source_ds: &DataSheet, analysis: &AnalysisSpec, err: &TransformError, base_message: String) -> String {
    if !matches!(err, TransformError::InvalidSpec { .. } | TransformError::InvalidInput { .. } | TransformError::MissingHook { .. }) {
        return base_message;
    }
    if !base_message.contains("invalidated") && !base_message.contains("deleted") {
        match &analysis.kind {
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
                if [zero_anchor, hundred_anchor]
                    .into_iter()
                    .any(|a| matches!(a, NormalizeAnchor::ControlColumnMean { column } if *column > MAX_DATA_SETS))
                {
                    return String::from("control column was deleted or invalidated by an earlier table edit or conversion");
                }
                let poisoned_hook = [zero_anchor, hundred_anchor].into_iter().any(|a| {
                    matches!(
                        a,
                        NormalizeAnchor::Hooked(
                            HookSource::ColumnTitleValue { data_set_index, .. }
                                | HookSource::ResultScalar { data_set_index: Some(data_set_index), .. }
                        ) if *data_set_index > MAX_DATA_SETS
                    )
                });
                if poisoned_hook {
                    return String::from("hooked anchor column was deleted or invalidated by an earlier table edit or conversion");
                }
            }
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, baseline_kind, .. }) => {
                let poisoned_cols = baseline_columns.iter().any(|&c| c > MAX_DATA_SETS)
                    || matches!(
                        baseline_kind,
                        Some(BaselineKind::ColumnsRowWise(cols) | BaselineKind::ColumnsMean(cols))
                            if cols.iter().any(|&c| c > MAX_DATA_SETS)
                    );
                if poisoned_cols {
                    return String::from("baseline column was deleted or invalidated by an earlier table edit or conversion");
                }
            }
            _ => {}
        }
    }
    if matches!(err, TransformError::MissingHook { .. }) {
        return base_message;
    }
    let col_count = source_ds.archetype.column_count();
    let oob_selected: Vec<String> = analysis
        .selected_data_sets
        .iter()
        .copied()
        .filter(|&c| c >= col_count)
        .map(|c| if c > MAX_DATA_SETS { String::from("an invalidated column") } else { format!("column {}", c.saturating_add(1)) })
        .collect();
    if !oob_selected.is_empty() && !base_message.contains("invalidated") && !base_message.contains("table column count") {
        return format!("selected {} out of range for `{}` ({col_count} column(s)) ({base_message})", oob_selected.join(", "), source_ds.title);
    }
    base_message
}

/// Enrich solver-emitted `ResultStatus::Failed` messages (such as unconverged/empty nonlinear fits)
/// with missing or excluded group/column names when identifiable.
pub(super) fn enrich_solver_failed_message(source_ds: &DataSheet, analysis: &AnalysisSpec, code: ErrorCode, base_message: String) -> String {
    if !matches!(code, ErrorCode::InsufficientData | ErrorCode::BadInput | ErrorCode::SolverFailed) {
        return base_message;
    }
    if matches!(analysis.kind, AnalysisKind::NonlinearRegression(_))
        && (code == ErrorCode::InsufficientData
            || base_message.contains("no valid observations")
            || base_message.contains("insufficient")
            || base_message.contains("Insufficient")
            || base_message.contains("zero active"))
        && let Some(context) = describe_fit_missing_groups(source_ds, analysis, 1)
    {
        return format!("{context} ({base_message})");
    }
    base_message
}

fn describe_stats_invalid_parameter(source_ds: &DataSheet, analysis: &AnalysisSpec, name: &str, value: f64) -> Option<String> {
    let arch = &source_ds.archetype;
    let idx_opt = as_nonneg_usize(value);
    match name {
        "control_column" => {
            let idx = idx_opt?;
            Some(describe_missing_control_group(source_ds, analysis, idx))
        }
        "selected_pairs" => Some(describe_invalid_selected_pairs(source_ds, analysis, idx_opt)),
        "preselected_pairs" => describe_invalid_preselected_pairs(source_ds, analysis, idx_opt),
        "group_n" => describe_invalid_group_n(source_ds, analysis, value),
        "reference_levels" => {
            let col = idx_opt?;
            Some(describe_missing_reference_level(source_ds, analysis, col))
        }
        "covariate_profile_level" | "covariate_profile_column" => {
            let col = idx_opt?;
            Some(describe_invalid_covariate_profile(source_ds, analysis, name, col))
        }
        "mv_group_level" => pinned::describe_missing_mv_group_level(source_ds, analysis, value),
        "exposure_level" | "outcome_level" => pinned::describe_missing_cmh_level(source_ds, analysis, name, value),
        "exposure_levels_must_be_2" | "outcome_levels_must_be_2" => describe_invalid_cmh_levels(source_ds, analysis, name, value),
        "logistic_text_levels" => pinned::describe_invalid_logistic_outcome_levels(source_ds, analysis, value),
        "singleton_group_size" => describe_roc_singleton_group(source_ds, analysis),
        "nested_t_test_groups" => {
            let names = format_analyzed_column_names(arch, &analysis.selected_data_sets);
            let actual = idx_opt.unwrap_or(0);
            if names.is_empty() {
                Some(format!("nested t-test requires exactly 2 groups, got {actual}"))
            } else {
                Some(format!("nested t-test requires exactly 2 groups, got {actual} ({names})"))
            }
        }
        "selected_data_sets" | "paired_selected_columns" => describe_invalid_selected_data_sets(source_ds, analysis, name, idx_opt),
        "control_factor" | "all_pairs_factor" | "reference_condition" => {
            let idx = idx_opt?;
            let role = match name {
                "control_factor" => "control factor",
                "all_pairs_factor" => "all-pairs factor",
                _ => "reference condition",
            };
            if idx > MAX_DATA_SETS {
                Some(format!("{role} was invalidated by an earlier table edit or conversion"))
            } else {
                Some(format!("{role} {} is out of range for `{}`", idx.saturating_add(1), source_ds.title))
            }
        }
        "nnt_treatment_row" => Some(describe_invalid_row_parameter(source_ds, "nnt treatment row", value)),
        "group_column"
        | "response_column"
        | "response_columns"
        | "covariate_columns"
        | "predictor_columns"
        | "time_column"
        | "status_column"
        | "mv_group_column"
        | "mv_response_column"
        | "mv_time_column"
        | "mv_status_column"
        | "xy_y_column"
        | "column_b"
        | "pcr_outcome_column"
        | "multifactor_columns"
        | "nnt_outcome_column"
        | "exposure_column"
        | "outcome_column"
        | "stratum_column"
        | "count_column" => Some(describe_invalid_column_parameter(source_ds, name, value)),
        _ => None,
    }
}

fn describe_missing_control_group(source_ds: &DataSheet, analysis: &AnalysisSpec, idx: usize) -> String {
    if idx > MAX_DATA_SETS {
        return String::from("control group references a column invalidated by an earlier table edit or conversion");
    }
    let arch = &source_ds.archetype;
    let group_label = resolve_group_name(source_ds, analysis, idx);
    if !matches!(arch, TableArchetype::MultipleVariables(_)) && !matches!(analysis.kind, AnalysisKind::FactorialAnova(_)) {
        if !analysis.selected_data_sets.is_empty() && !analysis.selected_data_sets.contains(&idx) && idx < arch.column_count() {
            let name = group_label.unwrap_or_else(|| col_name(arch, idx));
            return format!("control group {name} is not among the selected data sets");
        }
        if idx < arch.column_count() && active_numeric_count(arch, idx) == 0 {
            let name = group_label.unwrap_or_else(|| col_name(arch, idx));
            return format!("control group {name} has no active observations (all cells blank or excluded)");
        }
    }
    match group_label {
        Some(name) => format!("control group {name} is missing, unselected, or has no active observations"),
        None => format!("control group #{} is out of range for the analyzed groups", idx.saturating_add(1)),
    }
}

fn describe_invalid_selected_pairs(source_ds: &DataSheet, analysis: &AnalysisSpec, offending_idx: Option<usize>) -> String {
    let Some(mult) = analysis.kind.multiplicity_spec() else {
        return match offending_idx.and_then(|i| resolve_group_name(source_ds, analysis, i)) {
            Some(name) => format!("selected comparison pair references missing or unusable group {name}"),
            None => String::from("selected comparison pairs reference a missing or out-of-range group"),
        };
    };
    let Some(pairs) = mult.selected_pairs.as_deref() else {
        return String::from("selected comparison pairs are missing");
    };
    if pairs.is_empty() {
        return String::from("no comparison pairs are selected");
    }
    let group_fallback = |idx: usize| -> String {
        if idx > MAX_DATA_SETS { String::from("an invalidated group") } else { format!("group #{}", idx.saturating_add(1)) }
    };
    let mut bad_items: Vec<String> = Vec::new();
    for &(a, b) in pairs {
        let name_a = resolve_group_name(source_ds, analysis, a).unwrap_or_else(|| group_fallback(a));
        let name_b = resolve_group_name(source_ds, analysis, b).unwrap_or_else(|| group_fallback(b));
        if a == b {
            bad_items.push(format!("{name_a} vs {name_a} (self-comparison)"));
            continue;
        }
        let a_bad = offending_idx == Some(a) || is_group_index_unavailable(source_ds, analysis, a);
        let b_bad = offending_idx == Some(b) || is_group_index_unavailable(source_ds, analysis, b);
        if a_bad || b_bad {
            bad_items.push(format!("{name_a} vs {name_b}"));
        }
    }
    if !bad_items.is_empty() {
        let target_note = offending_idx
            .and_then(|i| resolve_group_name(source_ds, analysis, i))
            .map(|n| format!(" ({n} is missing, unselected, or has no active observations)"))
            .unwrap_or_default();
        return format!("selected comparison pair(s) {} cannot be computed{target_note}", bad_items.join(", "));
    }
    match offending_idx.and_then(|i| resolve_group_name(source_ds, analysis, i)) {
        Some(name) => format!("selected comparison pair references missing or unusable group {name}"),
        None => String::from("selected comparison pairs contain an invalid or missing group"),
    }
}

fn describe_invalid_preselected_pairs(source_ds: &DataSheet, analysis: &AnalysisSpec, offending_idx: Option<usize>) -> Option<String> {
    let AnalysisKind::FactorialAnova(fac) = &analysis.kind else {
        return None;
    };
    if fac.preselected_pairs.is_empty() {
        return Some(String::from("no preselected factorial cell pairs are configured"));
    }
    let cell_label = |cell: usize| -> String {
        if cell > MAX_DATA_SETS {
            return String::from("an invalidated cell");
        }
        curvebook_stats::anova::factorial_cell_label(&source_ds.archetype, &analysis.selected_data_sets, fac, &analysis.level_numbering, cell)
            .map(|lbl| format!("`{lbl}`"))
            .unwrap_or_else(|| format!("cell #{}", cell.saturating_add(1)))
    };
    let mut bad_pairs: Vec<String> = Vec::new();
    for &(a, b) in &fac.preselected_pairs {
        if a == b {
            let la = cell_label(a);
            bad_pairs.push(format!("{la} vs {la} (self-comparison)"));
        } else if offending_idx == Some(a) || offending_idx == Some(b) {
            bad_pairs.push(format!("{} vs {}", cell_label(a), cell_label(b)));
        }
    }
    if !bad_pairs.is_empty() {
        return Some(format!("preselected factorial cell pair(s) {} reference a missing or empty cell", bad_pairs.join(", ")));
    }
    offending_idx.map(|cell| format!("preselected factorial cell {} is missing or out of range", cell_label(cell)))
}

fn describe_invalid_group_n(source_ds: &DataSheet, analysis: &AnalysisSpec, value: f64) -> Option<String> {
    let arch = &source_ds.archetype;
    let analyzed = analyzed_columns(arch, &analysis.selected_data_sets);
    if (value - 1.0).abs() <= 1e-12 {
        let singletons: Vec<String> = analyzed.iter().copied().filter(|&c| active_numeric_count(arch, c) == 1).map(|c| col_name(arch, c)).collect();
        if !singletons.is_empty() {
            let verb = if singletons.len() == 1 { "has" } else { "have" };
            return Some(format!("group(s) {} {verb} only 1 active observation (at least 2 required)", singletons.join(", ")));
        }
    } else if value == 0.0 {
        let empties: Vec<String> = analyzed.iter().copied().filter(|&c| active_numeric_count(arch, c) == 0).map(|c| col_name(arch, c)).collect();
        if !empties.is_empty() {
            let verb = if empties.len() == 1 { "has" } else { "have" };
            return Some(format!("group(s) {} {verb} no active observations", empties.join(", ")));
        }
    }
    if let TableArchetype::Column(col_tab) = arch
        && col_tab.subcolumn_mode.supports_parametric_moments()
    {
        let bad_cols: Vec<String> = analyzed
            .iter()
            .copied()
            .filter(|&c| {
                col_tab.data_sets.get(c).is_some_and(|ds| {
                    ds.cells.iter().any(|subs| {
                        subs.get(2).is_some_and(|cell| match cell.value {
                            curvebook_doc::CellValue::Number(n) if !cell.excluded => !n.is_finite() || n < 1.0 || (n - value).abs() <= 1e-12,
                            _ => false,
                        })
                    })
                })
            })
            .map(|c| col_name(arch, c))
            .collect();
        if !bad_cols.is_empty() {
            return Some(format!("group(s) {} contain invalid sample size N = {value}", bad_cols.join(", ")));
        }
    }
    None
}

fn describe_missing_reference_level(source_ds: &DataSheet, analysis: &AnalysisSpec, col: usize) -> String {
    let col_label = col_name(&source_ds.archetype, col);
    let configured_level: Option<String> = match &analysis.kind {
        AnalysisKind::GeneralizedLinearModel(glm) => glm.reference_levels.iter().find(|(c, _)| *c == col).map(|(_, lvl)| lvl.clone()),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { reference_levels, .. }) => {
            reference_levels.iter().find(|(c, _)| *c == col).map(|(_, lvl)| lvl.clone())
        }
        _ => None,
    }
    .or_else(|| match &source_ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            mv.variables.get(col).and_then(|v| v.ordered_levels_with(&v.level_order).into_iter().next().map(|s| s.level))
        }
        _ => None,
    });
    let active_note = match &source_ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let active = active_mv_levels(mv, col);
            if active.is_empty() { String::from("; no active levels remain") } else { format!("; remaining active level(s): {}", active.join(", ")) }
        }
        _ => String::new(),
    };
    match configured_level {
        Some(level) => format!("reference level `{level}` for predictor {col_label} is missing or has no active complete cases{active_note}"),
        None => format!("reference level override for predictor {col_label} is missing or has no active complete cases{active_note}"),
    }
}

fn describe_invalid_covariate_profile(source_ds: &DataSheet, analysis: &AnalysisSpec, name: &str, col: usize) -> String {
    let col_label = col_name(&source_ds.archetype, col);
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { covariate_profiles, .. }) = &analysis.kind {
        for profile in covariate_profiles {
            if name == "covariate_profile_level"
                && let Some((_, lvl)) = profile.categorical_values.iter().find(|(c, _)| *c == col)
            {
                return format!("covariate profile `{}` references missing or unobserved level `{lvl}` for predictor {col_label}", profile.label);
            }
            if name == "covariate_profile_column"
                && (profile.numeric_values.iter().any(|(c, _)| *c == col) || profile.categorical_values.iter().any(|(c, _)| *c == col))
            {
                return format!("covariate profile `{}` references predictor {col_label}, which is not in the Cox model", profile.label);
            }
        }
    }
    if name == "covariate_profile_level" {
        format!("covariate profile references a missing or unobserved level for predictor {col_label}")
    } else {
        format!("covariate profile references predictor {col_label}, which is not in the Cox model")
    }
}

fn describe_invalid_cmh_levels(source_ds: &DataSheet, analysis: &AnalysisSpec, name: &str, value: f64) -> Option<String> {
    let TableArchetype::MultipleVariables(mv) = &source_ds.archetype else {
        return None;
    };
    let AnalysisKind::CochranMantelHaenszel(cmh) = &analysis.kind else {
        return None;
    };
    let is_exposure = name == "exposure_levels_must_be_2";
    let cat_cols: Vec<usize> = mv.variables.iter().enumerate().filter(|(_, v)| v.role == VariableRole::Categorical).map(|(i, _)| i).collect();
    let col = if is_exposure {
        cmh.exposure_column.or_else(|| cat_cols.first().copied())
    } else {
        cmh.outcome_column.or_else(|| cat_cols.get(1).copied())
    }?;
    let role = if is_exposure { "exposure" } else { "outcome" };
    let col_label = col_name(&source_ds.archetype, col);
    let actual = as_nonneg_usize(value).unwrap_or(0);
    let active = active_mv_levels(mv, col);
    let excluded = excluded_mv_levels(mv, col);
    let mut details = Vec::new();
    if !active.is_empty() {
        details.push(format!("active: {}", active.join(", ")));
    }
    if !excluded.is_empty() {
        details.push(format!("excluded: {}", excluded.join(", ")));
    }
    let suffix = if details.is_empty() { String::new() } else { format!(" ({})", details.join("; ")) };
    Some(format!("CMH {role} column {col_label} has {actual} active level(s){suffix}, but requires exactly 2"))
}

fn describe_roc_singleton_group(source_ds: &DataSheet, analysis: &AnalysisSpec) -> Option<String> {
    let arch = &source_ds.archetype;
    let analyzed = analyzed_columns(arch, &analysis.selected_data_sets);
    let singletons: Vec<String> =
        analyzed.iter().copied().take(2).filter(|&c| active_numeric_count(arch, c) < 2).map(|c| col_name(arch, c)).collect();
    if singletons.is_empty() {
        None
    } else {
        Some(format!(
            "ROC DeLong confidence interval requires at least 2 observations per group; {} has fewer than 2 active observations",
            singletons.join(", ")
        ))
    }
}

fn describe_invalid_selected_data_sets(source_ds: &DataSheet, analysis: &AnalysisSpec, name: &str, idx_opt: Option<usize>) -> Option<String> {
    let arch = &source_ds.archetype;
    let col_count = match (arch, &analysis.kind) {
        (TableArchetype::Xy(_), AnalysisKind::Multivariate(_)) => arch.column_count().saturating_add(1),
        _ => arch.column_count(),
    };
    let oob: Vec<String> = analysis
        .selected_data_sets
        .iter()
        .copied()
        .filter(|&c| c >= col_count)
        .map(|c| if c > MAX_DATA_SETS { String::from("invalidated column") } else { format!("column {}", c.saturating_add(1)) })
        .collect();
    if !oob.is_empty() {
        return Some(format!("selected data set(s) {} are out of range for `{}` ({col_count} column(s))", oob.join(", "), source_ds.title));
    }
    if name == "paired_selected_columns" || (analysis.selected_data_sets.len() == 1 && idx_opt == Some(1)) {
        let chosen = format_analyzed_column_names(arch, &analysis.selected_data_sets);
        if !chosen.is_empty() {
            return Some(format!("exactly 2 columns are required, but only {chosen} is selected"));
        }
    }
    None
}

fn describe_invalid_row_parameter(source_ds: &DataSheet, role: &str, value: f64) -> String {
    match as_nonneg_usize(value) {
        Some(row) if row > MAX_DATA_SETS => format!("{role} references a row deleted or invalidated by an earlier table edit or conversion"),
        Some(row) if row < source_ds.archetype.row_count() => {
            let empty_row = source_ds
                .archetype
                .data_set_columns()
                .is_some_and(|cols| cols.iter().all(|ds| ds.cells.get(row).is_none_or(|subs| subs.iter().all(|c| c.active_number().is_none()))));
            if empty_row {
                format!("{role} {} has no active observations (all cells blank or excluded)", row_name(&source_ds.archetype, row))
            } else {
                format!("{role} {} is invalid or incompatible for this analysis", row_name(&source_ds.archetype, row))
            }
        }
        Some(row) => {
            format!("{role} {} is out of range for `{}` ({} row(s))", row.saturating_add(1), source_ds.title, source_ds.archetype.row_count())
        }
        None => format!("{role} has invalid value {value}"),
    }
}

fn describe_invalid_column_parameter(source_ds: &DataSheet, name: &str, value: f64) -> String {
    let role = name.replace('_', " ");
    if value < 0.0 {
        return format!("could not automatically identify a valid {role} in `{}`", source_ds.title);
    }
    match as_nonneg_usize(value) {
        Some(col) if col > MAX_DATA_SETS => format!("{role} references a column invalidated by an earlier table edit or conversion"),
        Some(col) if col < source_ds.archetype.column_count() => {
            if active_numeric_count(&source_ds.archetype, col) == 0 {
                format!("{role} {} has no active observations (all cells blank or excluded)", col_name(&source_ds.archetype, col))
            } else {
                format!("{role} {} is invalid or incompatible for this analysis", col_name(&source_ds.archetype, col))
            }
        }
        Some(col) => format!(
            "{role} column {} is out of range for `{}` ({} column(s))",
            col.saturating_add(1),
            source_ds.title,
            source_ds.archetype.column_count()
        ),
        None => format!("{role} has invalid value {value}"),
    }
}

fn describe_missing_or_insufficient_groups(source_ds: &DataSheet, analysis: &AnalysisSpec, required: usize) -> Option<String> {
    let arch = &source_ds.archetype;
    if let TableArchetype::MultipleVariables(mv) = arch
        && let Some(msg) = describe_mv_excluded_or_empty_levels(mv, analysis)
    {
        return Some(msg);
    }
    let analyzed = analyzed_columns(arch, &analysis.selected_data_sets);
    match &analysis.kind {
        AnalysisKind::TwoGroupComparison(_) | AnalysisKind::RocCurve(_) => {
            let min_needed = if required >= 2 { 2 } else { 1 };
            let pair: Vec<usize> = analyzed.into_iter().take(2).collect();
            let weak: Vec<String> = pair
                .iter()
                .copied()
                .filter_map(|c| {
                    let n = active_numeric_count(arch, c);
                    (n < min_needed).then(|| format!("{} (n = {n})", col_name(arch, c)))
                })
                .collect();
            if !weak.is_empty() {
                return Some(format!("group(s) with insufficient active observations: {}", weak.join(", ")));
            }
        }
        AnalysisKind::OneWayAnova(_)
        | AnalysisKind::NestedComparison(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. })
        | AnalysisKind::CompetingRisks(_) => {
            let empty_cols: Vec<String> = analyzed
                .iter()
                .copied()
                .filter_map(|c| {
                    let n = active_numeric_count(arch, c);
                    (n == 0).then(|| format!("{} (0 active)", col_name(arch, c)))
                })
                .collect();
            if !empty_cols.is_empty() && empty_cols.len() < analyzed.len() {
                return Some(format!("group(s) with no active observations: {}", empty_cols.join(", ")));
            }
            if !empty_cols.is_empty() && analyzed.len() <= 4 {
                return Some(format!("no active observations in {}", empty_cols.join(", ")));
            }
            if required >= 2 {
                let small_cols: Vec<String> = analyzed
                    .iter()
                    .copied()
                    .filter_map(|c| {
                        let n = active_numeric_count(arch, c);
                        (n < 2).then(|| format!("{} (n = {n})", col_name(arch, c)))
                    })
                    .collect();
                if !small_cols.is_empty() {
                    return Some(format!("group(s) with insufficient active observations: {}", small_cols.join(", ")));
                }
            }
        }
        AnalysisKind::Ancova(_) if matches!(arch, TableArchetype::Xy(_)) => {
            let weak: Vec<String> = analyzed
                .iter()
                .copied()
                .filter_map(|c| {
                    let n = active_numeric_count(arch, c);
                    (n < 2).then(|| format!("{} (n = {n})", col_name(arch, c)))
                })
                .collect();
            if !weak.is_empty() {
                return Some(format!("ANCOVA group(s) with too few active observations: {}", weak.join(", ")));
            }
        }
        AnalysisKind::FactorialAnova(_) if matches!(arch, TableArchetype::Grouped(_)) => {
            let empty_cols: Vec<String> =
                analyzed.iter().copied().filter(|&c| active_numeric_count(arch, c) == 0).map(|c| col_name(arch, c)).collect();
            if !empty_cols.is_empty() {
                return Some(format!("column group(s) with no active observations: {}", empty_cols.join(", ")));
            }
        }
        _ => {}
    }
    None
}

fn describe_mv_excluded_or_empty_levels(mv: &MultipleVariablesTable, analysis: &AnalysisSpec) -> Option<String> {
    let arch_mv = TableArchetype::MultipleVariables(mv.clone());
    let group_cols: Vec<usize> = match &analysis.kind {
        AnalysisKind::TwoGroupComparison(tg) => tg
            .mv_group_column
            .or_else(|| mv.variables.iter().enumerate().find(|(_, v)| v.role == VariableRole::Categorical).map(|(i, _)| i))
            .into_iter()
            .collect(),
        AnalysisKind::Ancova(anc) => vec![anc.group_column],
        AnalysisKind::FactorialAnova(fac) => fac.multifactor_columns.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, mv_group_columns, .. }) => {
            if !mv_group_columns.is_empty() {
                mv_group_columns.clone()
            } else {
                (*mv_group_column).into_iter().collect()
            }
        }
        AnalysisKind::CompetingRisks(cr) => cr.group_column.into_iter().collect(),
        AnalysisKind::GeneralizedLinearModel(glm) => {
            glm.predictor_columns.iter().copied().filter(|&c| mv.variables.get(c).is_some_and(|v| v.role == VariableRole::Categorical)).collect()
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { predictor_columns, .. }) => {
            predictor_columns.iter().copied().filter(|&c| mv.variables.get(c).is_some_and(|v| v.role == VariableRole::Categorical)).collect()
        }
        AnalysisKind::CochranMantelHaenszel(cmh) => [cmh.exposure_column, cmh.outcome_column, cmh.stratum_column].into_iter().flatten().collect(),
        AnalysisKind::NonlinearRegression(nl) => nl.mv_group_columns.clone(),
        _ => Vec::new(),
    };
    let mut notes: Vec<String> = Vec::new();
    for col in group_cols {
        let excluded = excluded_mv_levels(mv, col);
        if !excluded.is_empty() {
            let active = active_mv_levels(mv, col);
            let label = col_name(&arch_mv, col);
            if active.is_empty() {
                notes.push(format!("all levels of {label} are excluded ({})", excluded.join(", ")));
            } else {
                notes.push(format!("{label} has excluded level(s) {} (remaining active: {})", excluded.join(", "), active.join(", ")));
            }
        }
    }
    if !notes.is_empty() {
        return Some(notes.join("; "));
    }
    None
}

fn describe_dimension_mismatch_groups(source_ds: &DataSheet, analysis: &AnalysisSpec, expected: usize, actual: usize) -> Option<String> {
    let arch = &source_ds.archetype;
    if let (TableArchetype::MultipleVariables(mv), AnalysisKind::TwoGroupComparison(tg)) = (arch, &analysis.kind) {
        let col =
            tg.mv_group_column.or_else(|| mv.variables.iter().enumerate().find(|(_, v)| v.role == VariableRole::Categorical).map(|(i, _)| i))?;
        let active = active_mv_levels(mv, col);
        let excluded = excluded_mv_levels(mv, col);
        let mut details = Vec::new();
        if !active.is_empty() {
            details.push(format!("active: {}", active.join(", ")));
        }
        if !excluded.is_empty() {
            details.push(format!("excluded: {}", excluded.join(", ")));
        }
        let detail_str = if details.is_empty() { String::new() } else { format!(" ({})", details.join("; ")) };
        return Some(format!("grouping column {} has {actual} active level(s){detail_str}, but requires exactly {expected}", col_name(arch, col)));
    }
    describe_missing_or_insufficient_groups(source_ds, analysis, expected)
}

fn describe_zero_variance_groups(source_ds: &DataSheet, analysis: &AnalysisSpec) -> Option<String> {
    let arch = &source_ds.archetype;
    if let TableArchetype::MultipleVariables(mv) = arch {
        let pred_cols: Vec<usize> = match &analysis.kind {
            AnalysisKind::GeneralizedLinearModel(glm) => glm.predictor_columns.clone(),
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { predictor_columns, .. }) => predictor_columns.clone(),
            AnalysisKind::TwoGroupComparison(tg) => tg.mv_group_column.into_iter().collect(),
            _ => Vec::new(),
        };
        let mut collapsed = Vec::new();
        for col in pred_cols {
            let Some(var) = mv.variables.get(col) else {
                continue;
            };
            if var.role == VariableRole::Categorical {
                let active = active_mv_levels(mv, col);
                if active.len() <= 1 {
                    let excluded = excluded_mv_levels(mv, col);
                    let excl_note = if excluded.is_empty() { String::new() } else { format!("; excluded level(s): {}", excluded.join(", ")) };
                    let active_str = if active.is_empty() { String::from("none") } else { active.join(", ") };
                    collapsed.push(format!("{} has only {} active level ({active_str}{excl_note})", col_name(arch, col), active.len()));
                }
            } else if column_is_constant(arch, col) {
                collapsed.push(format!("{} is constant across active observations", col_name(arch, col)));
            }
        }
        if !collapsed.is_empty() {
            return Some(format!("zero variance in {}", collapsed.join("; ")));
        }
    }
    let analyzed = analyzed_columns(arch, &analysis.selected_data_sets);
    let constant_cols: Vec<String> = analyzed.iter().copied().filter(|&c| column_is_constant(arch, c)).map(|c| col_name(arch, c)).collect();
    if !constant_cols.is_empty() {
        return Some(format!("constant (zero-variance) values in {}", constant_cols.join(", ")));
    }
    None
}

fn describe_fit_invalid_parameter(source_ds: &DataSheet, analysis: &AnalysisSpec, name: &str) -> Option<String> {
    let arch = &source_ds.archetype;
    if let AnalysisKind::NonlinearRegression(nl) = &analysis.kind {
        if (name == "control_dataset_index" || name == "parameter_contrasts")
            && let Some(contrasts) = &nl.parameter_contrasts
            && let CurveContrastFamily::VsControl { control_dataset_index } = contrasts.family
        {
            if control_dataset_index > MAX_DATA_SETS {
                return Some(String::from("control curve references a dataset deleted or invalidated by an earlier table edit or conversion"));
            }
            let label = resolve_group_name(source_ds, analysis, control_dataset_index)
                .unwrap_or_else(|| format!("curve #{}", control_dataset_index.saturating_add(1)));
            return Some(format!("control curve {label} is missing, unselected, or has no active data"));
        }
        if name == "parameter_rules" {
            for rule in &nl.parameter_rules {
                if let ParameterScope::PerDatasetConstant(constants) = &rule.scope {
                    for &(curve_idx, _) in constants {
                        if curve_idx > MAX_DATA_SETS {
                            return Some(format!(
                                "per-curve fixed parameter `{}` references a curve deleted or invalidated by an earlier table edit or conversion",
                                rule.name
                            ));
                        }
                        if is_group_index_unavailable(source_ds, analysis, curve_idx) {
                            let label = resolve_group_name(source_ds, analysis, curve_idx)
                                .unwrap_or_else(|| format!("curve #{}", curve_idx.saturating_add(1)));
                            return Some(format!("per-curve fixed parameter `{}` references missing or unselected curve {label}", rule.name));
                        }
                    }
                }
            }
        }
        if name == "selected_data_sets" {
            if matches!(arch, TableArchetype::MultipleVariables(_)) && !analysis.level_numbering.is_empty() {
                let names: Vec<String> =
                    analysis.selected_data_sets.iter().copied().filter_map(|idx| resolve_group_name(source_ds, analysis, idx)).collect();
                if !names.is_empty() {
                    return Some(format!("selected curve(s) {} are missing or have no active observations", names.join(", ")));
                }
            }
            return describe_invalid_selected_data_sets(source_ds, analysis, name, None);
        }
        if matches!(name, "mv_group_columns" | "mv_x_columns" | "mv_y_column" | "mv_y_columns") {
            let cols: Vec<usize> = match name {
                "mv_group_columns" => nl.mv_group_columns.clone(),
                "mv_x_columns" => nl.mv_x_columns.clone(),
                "mv_y_column" => nl.mv_y_column.into_iter().collect(),
                _ => nl.mv_y_columns.clone(),
            };
            let labels: Vec<String> = cols.into_iter().map(|c| col_name(arch, c)).collect();
            if !labels.is_empty() {
                return Some(format!("invalid regression column mapping for {}", labels.join(", ")));
            }
        }
    }
    None
}

fn describe_fit_missing_groups(source_ds: &DataSheet, analysis: &AnalysisSpec, required: usize) -> Option<String> {
    let arch = &source_ds.archetype;
    if let TableArchetype::MultipleVariables(mv) = arch
        && let Some(msg) = describe_mv_excluded_or_empty_levels(mv, analysis)
    {
        return Some(msg);
    }
    let min_needed = if required >= 2 { 2 } else { 1 };
    let analyzed = analyzed_columns(arch, &analysis.selected_data_sets);
    let weak: Vec<String> = analyzed
        .iter()
        .copied()
        .filter_map(|c| {
            let n = active_numeric_count(arch, c);
            (n < min_needed).then(|| format!("{} (n = {n})", col_name(arch, c)))
        })
        .collect();
    if !weak.is_empty() {
        return Some(format!("dataset(s) with insufficient active points: {}", weak.join(", ")));
    }
    None
}

fn resolve_group_name(source_ds: &DataSheet, analysis: &AnalysisSpec, idx: usize) -> Option<String> {
    let arch = &source_ds.archetype;
    match &analysis.kind {
        AnalysisKind::FactorialAnova(fac) => resolve_factorial_group_name(arch, analysis, fac, idx),
        AnalysisKind::Ancova(anc) => match arch {
            TableArchetype::MultipleVariables(mv) => analysis
                .level_numbering
                .first()
                .and_then(|ln| ln.label(idx))
                .or_else(|| mv.variables.get(anc.group_column).and_then(|v| v.ordered_levels().get(idx).map(|l| l.level.clone())))
                .map(|s| format!("`{s}`")),
            TableArchetype::Xy(_) => {
                let sel = analyzed_columns(arch, &analysis.selected_data_sets);
                sel.get(idx).copied().map(|c| col_name(arch, c))
            }
            _ => Some(col_name(arch, idx)),
        },
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, .. }) => match arch {
            TableArchetype::MultipleVariables(mv) => analysis
                .level_numbering
                .first()
                .and_then(|ln| ln.label(idx))
                .or_else(|| mv_group_column.and_then(|gc| mv.variables.get(gc)).and_then(|v| v.ordered_levels().get(idx).map(|l| l.level.clone())))
                .map(|s| format!("`{s}`")),
            _ => Some(col_name(arch, idx)),
        },
        AnalysisKind::NonlinearRegression(_) => match arch {
            TableArchetype::MultipleVariables(_) => analysis.level_numbering.first().and_then(|ln| ln.label(idx)).map(|s| format!("`{s}`")),
            _ => Some(col_name(arch, idx)),
        },
        _ => match arch {
            TableArchetype::MultipleVariables(_) if !analysis.level_numbering.is_empty() => {
                analysis.level_numbering.first().and_then(|ln| ln.label(idx)).map(|s| format!("`{s}`"))
            }
            _ => (idx < arch.column_count()).then(|| col_name(arch, idx)),
        },
    }
}

fn resolve_factorial_group_name(arch: &TableArchetype, analysis: &AnalysisSpec, fac: &FactorialAnovaSpec, idx: usize) -> Option<String> {
    match arch {
        TableArchetype::Grouped(gt) => {
            let factor = fac.control_factor.or_else(|| curvebook_stats::anova::resolve_reference_factor(arch, &analysis.selected_data_sets, fac));
            if fac.three_way {
                match factor {
                    Some(0) => gt
                        .three_way_grouping
                        .as_ref()
                        .and_then(|g| g.factor_1_levels.get(idx))
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(|s| format!("`{s}`")),
                    Some(1) => gt
                        .three_way_grouping
                        .as_ref()
                        .and_then(|g| g.factor_2_levels.get(idx))
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(|s| format!("`{s}`")),
                    Some(2) => (idx < arch.row_count()).then(|| row_name(arch, idx)),
                    _ => None,
                }
            } else {
                match factor {
                    Some(0) => (idx < arch.row_count()).then(|| row_name(arch, idx)),
                    Some(1) => (idx < arch.column_count()).then(|| col_name(arch, idx)),
                    _ => None,
                }
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            let f = fac.control_factor.or(fac.all_pairs_factor).unwrap_or(0);
            analysis
                .level_numbering
                .get(f)
                .and_then(|ln| ln.label(idx))
                .or_else(|| {
                    fac.multifactor_columns
                        .get(f)
                        .and_then(|&c| mv.variables.get(c))
                        .and_then(|v| v.ordered_levels().get(idx).map(|l| l.level.clone()))
                })
                .map(|s| format!("`{s}`"))
        }
        _ => None,
    }
}

fn is_group_index_unavailable(source_ds: &DataSheet, analysis: &AnalysisSpec, idx: usize) -> bool {
    let arch = &source_ds.archetype;
    if idx > MAX_DATA_SETS {
        return true;
    }
    if matches!(arch, TableArchetype::MultipleVariables(_)) || matches!(analysis.kind, AnalysisKind::FactorialAnova(_)) {
        return resolve_group_name(source_ds, analysis, idx).is_none();
    }
    if idx >= arch.column_count() {
        return true;
    }
    if !analysis.selected_data_sets.is_empty() && !analysis.selected_data_sets.contains(&idx) {
        return true;
    }
    active_numeric_count(arch, idx) == 0
}

fn col_name(arch: &TableArchetype, col: usize) -> String {
    if col > MAX_DATA_SETS {
        return String::from("an invalidated column");
    }
    match arch.column_title(col).map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => format!("`{title}` (column {})", col.saturating_add(1)),
        None if col < arch.column_count() => format!("column {}", col.saturating_add(1)),
        None => format!("column {} (table has {} column(s))", col.saturating_add(1), arch.column_count()),
    }
}

fn row_name(arch: &TableArchetype, row: usize) -> String {
    match arch.row_title(row).map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => format!("`{title}` (row {})", row.saturating_add(1)),
        None if row < arch.row_count() => format!("row {}", row.saturating_add(1)),
        None => format!("row {} (table has {} row(s))", row.saturating_add(1), arch.row_count()),
    }
}

fn as_nonneg_usize(v: f64) -> Option<usize> {
    (v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= usize::MAX as f64).then_some(v as usize)
}

fn analyzed_columns(arch: &TableArchetype, selected: &[usize]) -> Vec<usize> {
    let n = arch.column_count();
    if selected.is_empty() { (0..n).collect() } else { selected.iter().copied().filter(|&c| c < n).collect() }
}

fn format_analyzed_column_names(arch: &TableArchetype, selected: &[usize]) -> String {
    analyzed_columns(arch, selected).into_iter().map(|c| col_name(arch, c)).collect::<Vec<_>>().join(", ")
}

fn active_numeric_count(arch: &TableArchetype, col: usize) -> usize {
    match arch {
        TableArchetype::Xy(t) => count_dataset_col_active(t.data_sets.get(col)),
        TableArchetype::Column(t) => count_dataset_col_active(t.data_sets.get(col)),
        TableArchetype::Grouped(t) => count_dataset_col_active(t.data_sets.get(col)),
        TableArchetype::Contingency(t) => count_dataset_col_active(t.data_sets.get(col)),
        TableArchetype::PartsOfWhole(t) => count_dataset_col_active(t.data_sets.get(col)),
        TableArchetype::Survival(t) => count_dataset_col_active(t.cohorts.get(col)),
        TableArchetype::Nested(t) => {
            t.groups.get(col).map_or(0, |g| g.cells.iter().flat_map(|row| row.iter()).filter(|c| c.active_number().is_some()).count())
        }
        TableArchetype::MultipleVariables(mv) => mv.variables.get(col).map_or(0, |v| v.cells.iter().filter(|c| c.active_number().is_some()).count()),
    }
}

fn count_dataset_col_active(col: Option<&curvebook_doc::DataSetColumn>) -> usize {
    col.map_or(0, |ds| ds.cells.iter().flat_map(|row| row.iter()).filter(|c| c.active_number().is_some()).count())
}

fn column_is_constant(arch: &TableArchetype, col: usize) -> bool {
    let mut first: Option<f64> = None;
    let mut count = 0_usize;
    let mut visit = |cell: &Cell| -> bool {
        if let Some(v) = cell.active_number() {
            count = count.saturating_add(1);
            match first {
                None => first = Some(v),
                Some(f) if (v - f).abs() > 0.0 => return false,
                Some(_) => {}
            }
        }
        true
    };
    let all_eq = match arch {
        TableArchetype::Xy(t) => t.data_sets.get(col).is_some_and(|ds| ds.cells.iter().flat_map(|r| r.iter()).all(&mut visit)),
        TableArchetype::Column(t) => t.data_sets.get(col).is_some_and(|ds| ds.cells.iter().flat_map(|r| r.iter()).all(&mut visit)),
        TableArchetype::Grouped(t) => t.data_sets.get(col).is_some_and(|ds| ds.cells.iter().flat_map(|r| r.iter()).all(&mut visit)),
        TableArchetype::Contingency(t) => t.data_sets.get(col).is_some_and(|ds| ds.cells.iter().flat_map(|r| r.iter()).all(&mut visit)),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col).is_some_and(|ds| ds.cells.iter().flat_map(|r| r.iter()).all(&mut visit)),
        TableArchetype::Survival(t) => t.cohorts.get(col).is_some_and(|ds| ds.cells.iter().flat_map(|r| r.iter()).all(&mut visit)),
        TableArchetype::Nested(t) => t.groups.get(col).is_some_and(|g| g.cells.iter().flat_map(|r| r.iter()).all(&mut visit)),
        TableArchetype::MultipleVariables(mv) => mv.variables.get(col).is_some_and(|v| v.cells.iter().all(&mut visit)),
    };
    all_eq && count >= 2
}

fn active_mv_levels(mv: &MultipleVariablesTable, col: usize) -> Vec<String> {
    mv.variables
        .get(col)
        .map(|v| v.ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| format!("`{}`", l.level)).collect())
        .unwrap_or_default()
}

fn excluded_mv_levels(mv: &MultipleVariablesTable, col: usize) -> Vec<String> {
    mv.variables
        .get(col)
        .map(|v| v.ordered_levels().into_iter().filter(|l| l.included_count == 0 && l.excluded_count > 0).map(|l| format!("`{}`", l.level)).collect())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "error_context_tests.rs"]
mod round2_error_context_tests;
