//! Multiple-variables table commands: variable roles, level recoding, categorical ordering, and calculated variables.

use std::collections::BTreeMap;

use curvebook_doc::{
    AnalysisKind, CellCoord, CellValue, DataSheet, LevelOrderKind, LevelOrderSpec, MultipleVariablesTable, ProjectDocument, ResultSheet,
    SheetCellRange, SheetId, SurvivalAnalysisSpec, TableArchetype, TransformAnalysisSpec, VariableColumn, VariableRole, VariableSource,
    parse_numeric_text_cell, validate_project_cells, validate_title,
};
use curvebook_transform::{evaluate_data_sheet_calculated_variables_cancellable, unlink_calculated_variable, validate_no_formula_cycle};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::cells::{
    ensure_mv_columns_editable, mutate_data_sheet_and_recalc, mutate_doc_data_sheet_and_recalc,
    mutate_doc_data_sheet_and_recalc_with_evaluated_formulas,
};
use super::schema::{ColRef, ensure_range_outside_linked_regions, parse_explicit_decimal_opt};
use super::titles::{
    collect_downstream_mv_formulas, collect_downstream_mv_role_names, propagate_mv_variable_renames, validate_mv_title_edits_no_formula_collision,
};
use crate::cmd::helpers::{
    bad_input, ensure_sheet_not_frozen, parse_sheet_id, require_data_sheet, require_unfrozen_data_sheet_mut, resolve_info_sheet_for_data_sheet,
};
use crate::cmd::{Caller, Ctx};
use crate::{CommandOutcome, EngineError, ErrorCode};

fn resolve_mv_variable_index(mv: &MultipleVariablesTable, col_ref: Option<&ColRef>, fallback_title: Option<&str>) -> Result<usize, EngineError> {
    if col_ref.is_some() && fallback_title.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/title", "cannot specify both `col` and `title`; supply only one variable selector"));
    }
    match col_ref {
        Some(ColRef::Index(idx)) => Ok(*idx),
        Some(ColRef::Title(title)) => {
            mv.find_variable(title).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("variable `{title}` not found")))
        }
        None => {
            if let Some(title) = fallback_title {
                mv.find_variable(title).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("variable `{title}` not found")))
            } else {
                Err(bad_input("missing required `col` variable index or title")
                    .with_remediation("Identify the variable by zero-based index or title."))
            }
        }
    }
}

fn require_mv_table_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<&'a mut MultipleVariablesTable, EngineError> {
    let ds = require_unfrozen_data_sheet_mut(doc, id)?;
    ds_mv_table_mut(ds)
}

fn ds_mv_table_mut(ds: &mut DataSheet) -> Result<&mut MultipleVariablesTable, EngineError> {
    match &mut ds.archetype {
        TableArchetype::MultipleVariables(mv) => Ok(mv),
        _ => Err(bad_input(format!("sheet `{}` is not a MultipleVariables table", ds.id)).with_remediation("Select a MultipleVariables data sheet.")),
    }
}

pub(super) use crate::cmd::helpers::parse_variable_role;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetVariableRoleParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based variable index or column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Fallback variable column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Role: continuous, categorical, label, calculated, or auto.
    #[schemars(length(min = 1))]
    pub role: String,
    /// Decimal separator for text cells re-read as numbers: `.` (default) or `,`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
}

pub(crate) fn exec_set_variable_role(ctx: &mut Ctx<'_>, p: SetVariableRoleParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let dec = parse_explicit_decimal_opt(p.decimal_separator.as_deref())?.unwrap_or('.');
    let thousands = (dec == ',').then_some('.');
    let (id, (col_idx, final_role, role_inferred), recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let col_idx = {
            let TableArchetype::MultipleVariables(ref mv) = ds.archetype else {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("sheet `{}` is `{}` rather than MultipleVariables", ds.id.as_str(), ds.kind().label()),
                ));
            };
            let col_idx = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?;
            ensure_mv_columns_editable(ds, std::iter::once(col_idx))?;
            col_idx
        };
        let is_auto = p.role.eq_ignore_ascii_case("auto") || p.role.eq_ignore_ascii_case("inferred");
        let requested_role = if is_auto {
            None
        } else {
            let parsed_role = parse_variable_role(&p.role)?;
            if parsed_role == VariableRole::Calculated {
                return Err(bad_input("cannot assign role `Calculated` directly on an entered variable; use `table.setCalculatedVariable`")
                    .with_remediation(
                        "Set a calculated formula via `table.setCalculatedVariable`, or choose `continuous`, `categorical`, `label`, or `auto`.",
                    ));
            }
            if p.decimal_separator.is_some() && matches!(parsed_role, VariableRole::Categorical | VariableRole::Label) {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    "/decimal_separator",
                    format!("`decimal_separator` applies only to `continuous` or `auto` roles, not `{}`", p.role),
                ));
            }
            Some(parsed_role)
        };
        let mv = ds_mv_table_mut(ds)?;
        let var = mv.variables.get_mut(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;

        let prev_role = var.role;
        if let Some(role) = requested_role {
            var.lock_role(role);
            if role == VariableRole::Continuous && matches!(prev_role, VariableRole::Categorical | VariableRole::Label) {
                var.reparse_numeric_text_cells(dec, thousands);
            }
        } else {
            var.role_inferred = true;
            if matches!(prev_role, VariableRole::Categorical | VariableRole::Label) {
                let all_non_empty_numeric = var.cells.iter().filter(|c| !c.is_empty()).all(|c| match &c.value {
                    CellValue::Number(_) => true,
                    CellValue::Text(raw) => {
                        !curvebook_doc::is_leading_zero_integer_token(raw, true) && parse_numeric_text_cell(raw, dec, thousands).is_some()
                    }
                    CellValue::Empty => true,
                });
                if all_non_empty_numeric {
                    var.reparse_numeric_text_cells(dec, thousands);
                }
            }
            var.refresh_inferred_role();
        }
        Ok((col_idx, var.role, var.role_inferred))
    })?;
    Ok(recalc.outcome(
        "table.setVariableRole",
        "updated variable role",
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "role": format!("{final_role:?}"),
            "role_inferred": role_inferred,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecodeEntryInput {
    /// Existing level text.
    pub from: String,
    /// Replacement level text.
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RecodeMappingsInput {
    Pairs(Vec<RecodeEntryInput>),
    Map(BTreeMap<String, String>),
}

impl RecodeMappingsInput {
    fn into_pairs(self) -> Vec<(String, String)> {
        match self {
            Self::Pairs(items) => items.into_iter().map(|i| (i.from, i.to)).collect(),
            Self::Map(map) => map.into_iter().collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecodeLevelsParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based variable index or column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Fallback variable column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Recode mapping: object `{ old: new }` or array of `{ from, to }`.
    pub mappings: RecodeMappingsInput,
}

pub(crate) fn exec_recode_levels(ctx: &mut Ctx<'_>, p: RecodeLevelsParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();
    let pairs = p.mappings.into_pairs();
    let (id, (col_idx, recoded_count, updated_reference_levels, updated_formula_literals), recalc) =
        mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
            if let Some(ds) = doc.data_sheet(id)
                && let TableArchetype::MultipleVariables(ref mv) = ds.archetype
                && let Ok(col_idx) = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())
            {
                ensure_mv_columns_editable(ds, std::iter::once(col_idx))?;
                let rows = ds.archetype.row_count();
                if rows > 0 {
                    let col_range = curvebook_doc::SheetCellRange::new(CellCoord::new(0, col_idx, 0), CellCoord::new(rows - 1, col_idx, 0));
                    ensure_range_outside_linked_regions(ds, col_range, "recode")?;
                }
            }
            let mv = require_mv_table_mut(doc, id)?;
            let col_idx = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?;
            let col_titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
            let (observed_levels_before, recoded_count) = {
                let var = mv.variables.get_mut(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;
                let mut observed: Vec<String> = Vec::new();
                for cell in &var.cells {
                    // The canonical tokenizer `recode_levels` uses, so `-0.0` and `0.0` are the same level
                    // for cells and formula literals alike (`CB-1120`).
                    let token = cell.value.categorical_token().map(std::borrow::Cow::into_owned);
                    if let Some(tok) = token
                        && !observed.iter().any(|existing| existing == &tok)
                    {
                        observed.push(tok);
                    }
                }
                (observed, var.recode_levels(&pairs))
            };
            let mut updated_formula_literals = 0_usize;
            for var in &mut mv.variables {
                if let VariableSource::Calculated { formula } = &mut var.source
                    && let Some(rewritten) = curvebook_transform::formula::rewrite_formula_recoded_level_literals(
                        formula,
                        &col_titles,
                        col_idx,
                        &observed_levels_before,
                        &pairs,
                    )
                {
                    *formula = rewritten;
                    updated_formula_literals += 1;
                }
            }
            if let Some(ds) = doc.data_sheet_mut(id)
                && let Some(sd) = &mut ds.study_design
            {
                sd.rename_levels(col_idx, &pairs);
            }
            let mut updated_reference_levels = 0_usize;
            for (sheet_id, column) in super::convert::columns_showing_variable(doc, id, col_idx) {
                for gs in &mut doc.graph_sheets {
                    gs.spec.recode_variable_levels(&sheet_id, column, &pairs);
                }
                let sheet_titles: Vec<String> = crate::dag::resolve_source_table(doc, &sheet_id)
                    .ok()
                    .and_then(|ds| match &ds.archetype {
                        TableArchetype::MultipleVariables(m) => Some(m.variables.iter().map(|v| v.title.clone()).collect()),
                        _ => None,
                    })
                    .unwrap_or_else(|| col_titles.clone());
                for rs in doc.result_sheets.iter_mut().filter(|rs| !rs.frozen && rs.analysis.source_sheet_id.as_ref() == Some(&sheet_id)) {
                    rs.analysis.level_numbering.iter_mut().for_each(|n| n.rename_levels(column, &pairs));
                    if let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) =
                        &mut rs.analysis.kind
                    {
                        if let Some(f) = filter_formula.as_mut()
                            && let Some(rewritten) = curvebook_transform::formula::rewrite_formula_recoded_level_literals(
                                f,
                                &sheet_titles,
                                column,
                                &observed_levels_before,
                                &pairs,
                            )
                        {
                            *f = rewritten;
                            updated_formula_literals += 1;
                        }
                        for dc in derived_columns {
                            if let Some(rewritten) = curvebook_transform::formula::rewrite_formula_recoded_level_literals(
                                &dc.formula,
                                &sheet_titles,
                                column,
                                &observed_levels_before,
                                &pairs,
                            ) {
                                dc.formula = rewritten;
                                updated_formula_literals += 1;
                            }
                        }
                    }
                }
                for ds_other in &mut doc.data_sheets {
                    if ds_other.frozen {
                        continue;
                    }
                    for region in &mut ds_other.linked_regions {
                        if let curvebook_doc::LinkSource::InternalSheet { sheet_id: ref src_id, kind, range, .. } = region.spec.source
                            && *src_id == sheet_id
                        {
                            if let Some(pred) = region.spec.filter.exclude_row_predicate.as_mut()
                                && let Some(rewritten) = curvebook_transform::formula::rewrite_formula_recoded_level_literals(
                                    pred,
                                    &sheet_titles,
                                    column,
                                    &observed_levels_before,
                                    &pairs,
                                )
                            {
                                *pred = rewritten;
                                updated_formula_literals += 1;
                            }
                            if matches!(kind, curvebook_doc::InternalLinkKind::DataSheet | curvebook_doc::InternalLinkKind::AnalyzableResultSheet)
                                && let Some(row_match) = region.spec.filter.row_match.as_mut()
                            {
                                let range_start = range.start.col.min(range.end.col);
                                let win_start = region.spec.filter.col_window.map_or(0, |(s, _)| s);
                                if range_start.saturating_add(win_start).saturating_add(row_match.column) == column {
                                    let needle = row_match.equals.trim();
                                    for (from, to) in &pairs {
                                        if (row_match.equals == *from || needle == from.trim()) && from != to {
                                            let canonical = to.trim();
                                            row_match.equals = if canonical.is_empty() { to.clone() } else { canonical.to_owned() };
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                updated_reference_levels += recode_analysis_reference_levels(&mut doc.result_sheets, &sheet_id, column, &pairs);
            }
            Ok((col_idx, recoded_count, updated_reference_levels, updated_formula_literals))
        })?;
    Ok(recalc.outcome(
        "table.recodeLevels",
        "recoded variable levels",
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "recoded_count": recoded_count,
            "updated_reference_levels": updated_reference_levels,
            "updated_formula_literals": updated_formula_literals,
        }),
    ))
}

fn recode_reference_pairs(reference_levels: &mut [(usize, String)], col_idx: usize, mappings: &[(String, String)]) -> usize {
    let mut updated = 0;
    for (ref_col, level) in reference_levels.iter_mut() {
        if *ref_col != col_idx {
            continue;
        }
        for (from, to) in mappings {
            if (*level == *from || level.trim() == from.trim()) && from != to {
                let canonical = to.trim();
                *level = if canonical.is_empty() { to.clone() } else { canonical.to_owned() };
                updated += 1;
                break;
            }
        }
    }
    updated
}

fn recode_analysis_reference_levels(
    result_sheets: &mut [ResultSheet],
    source_sheet_id: &SheetId,
    col_idx: usize,
    mappings: &[(String, String)],
) -> usize {
    if mappings.is_empty() {
        return 0;
    }
    let mut updated = 0;
    for rs in result_sheets {
        if rs.frozen || rs.analysis.source_sheet_id.as_ref() != Some(source_sheet_id) {
            continue;
        }
        match &mut rs.analysis.kind {
            AnalysisKind::GeneralizedLinearModel(spec) => {
                updated += recode_reference_pairs(&mut spec.reference_levels, col_idx, mappings);
            }
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { reference_levels, covariate_profiles, .. }) => {
                updated += recode_reference_pairs(reference_levels, col_idx, mappings);
                for profile in covariate_profiles {
                    updated += recode_reference_pairs(&mut profile.categorical_values, col_idx, mappings);
                }
            }
            _ => {}
        }
    }
    updated
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum OrderParamValue {
    Explicit(Vec<String>),
    Kind(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCategoricalOrderParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based variable index or column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Fallback variable column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Serialized LevelOrderSpec.
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_spec: Option<Value>,
    /// Explicit category order list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<Vec<String>>,
    /// Explicit array of levels or order mode (`entry_order`, `alphabetical`, `frequency_descending`, `frequency_ascending`, `explicit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<OrderParamValue>,
    /// Reverse resulting level ordering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reversed: Option<bool>,
    /// Optional reference category label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_level: Option<String>,
}

fn parse_level_order_from_params(p: &SetCategoricalOrderParams) -> Result<LevelOrderSpec, EngineError> {
    if let Some(spec_val) = &p.order_spec {
        if p.levels.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/levels", "`levels` cannot be combined with `order_spec`"));
        }
        if p.order.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/order", "`order` cannot be combined with `order_spec`"));
        }
        if p.reversed.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/reversed", "`reversed` cannot be combined with `order_spec`"));
        }
        if let Ok(parsed) = crate::cmd::params::deserialize_strict::<LevelOrderSpec>(spec_val, "/order_spec") {
            return Ok(parsed);
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct NestedOrderSpec {
            levels: Option<Vec<String>>,
            order: Option<OrderParamValue>,
            reversed: Option<bool>,
        }
        let nested: NestedOrderSpec = crate::cmd::params::deserialize_strict(spec_val, "/order_spec")
            .map_err(|err| crate::cmd::helpers::bad_input_ptr("/order_spec", format!("invalid `order_spec`: {}", err.message)))?;
        return resolve_level_order_fields(nested.levels.as_deref(), nested.order.as_ref(), nested.reversed.unwrap_or(false));
    }
    resolve_level_order_fields(p.levels.as_deref(), p.order.as_ref(), p.reversed.unwrap_or(false))
}

fn resolve_level_order_fields(levels: Option<&[String]>, order: Option<&OrderParamValue>, reversed: bool) -> Result<LevelOrderSpec, EngineError> {
    if let Some(arr) = levels {
        match order {
            None => {}
            Some(OrderParamValue::Kind(kind_str)) => {
                let norm: String = kind_str.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
                if norm != "explicit" {
                    return Err(crate::cmd::helpers::bad_input_ptr(
                        "/levels",
                        format!("`levels` cannot be combined with `order: \"{kind_str}\"` (use `order: \"explicit\"` or omit `order`)"),
                    ));
                }
            }
            Some(OrderParamValue::Explicit(_)) => {
                return Err(crate::cmd::helpers::bad_input_ptr("/levels", "cannot specify both `levels` and an explicit array in `order`"));
            }
        }
        return Ok(LevelOrderSpec { order: LevelOrderKind::Explicit(arr.to_vec()), reversed });
    }
    if let Some(OrderParamValue::Explicit(arr)) = order {
        return Ok(LevelOrderSpec { order: LevelOrderKind::Explicit(arr.clone()), reversed });
    }
    let Some(OrderParamValue::Kind(kind_str)) = order else {
        return Err(bad_input("table.setCategoricalOrder requires `order`, `levels`, or `order_spec`")
            .with_remediation("Provide an explicit `order` array or an order mode string."));
    };
    let norm: String = kind_str.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let kind = match norm.as_str() {
        "entryorder" | "entry" => LevelOrderKind::EntryOrder,
        "alphabetical" | "alpha" => LevelOrderKind::Alphabetical,
        "frequencydescending" | "freqdesc" => LevelOrderKind::FrequencyDescending,
        "frequencyascending" | "freqasc" => LevelOrderKind::FrequencyAscending,
        "explicit" => {
            return Err(bad_input("explicit categorical order requires `levels` array"));
        }
        _ => {
            return Err(bad_input(format!("unknown level order `{kind_str}`")));
        }
    };
    Ok(LevelOrderSpec { order: kind, reversed })
}

pub(crate) fn exec_set_categorical_order(ctx: &mut Ctx<'_>, p: SetCategoricalOrderParams) -> Result<CommandOutcome, EngineError> {
    let _ = parse_sheet_id(&p.sheet_id)?;
    let ref_level = match p.reference_level.as_deref() {
        Some(raw_ref) => {
            let trimmed = raw_ref.trim();
            if trimmed.is_empty() {
                return Err(bad_input("`reference_level` cannot be empty"));
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };
    let explicit_spec = if p.order_spec.is_some() || p.levels.is_some() || p.order.is_some() {
        Some(parse_level_order_from_params(&p)?)
    } else {
        if ref_level.is_none() {
            return Err(bad_input("table.setCategoricalOrder requires `order`, `levels`, `order_spec`, or `reference_level`")
                .with_remediation("Provide an explicit `order`, `levels`, `order_spec`, or `reference_level`."));
        }
        None
    };

    let levels_given = explicit_spec.is_some();
    let raw_id = p.sheet_id.clone();
    let (id, (col_idx, applied_levels), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let (col_idx, applied_levels) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let mv = ds_mv_table_mut(ds)?;
            let col_idx = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?;
            let var = mv.variables.get_mut(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;

            let observed_levels: Vec<String> = var.ordered_levels_with(&LevelOrderSpec::default()).into_iter().map(|s| s.level).collect();
            let observed_set: std::collections::HashSet<&str> = observed_levels.iter().map(String::as_str).collect();
            let format_available = || {
                if observed_levels.is_empty() { String::from("(none)") } else { observed_levels.join(", ") }
            };

            let base_spec = match explicit_spec {
                Some(spec) => spec,
                None => {
                    let mut spec = var.level_order.clone();
                    if let Some(rev) = p.reversed {
                        spec.reversed = rev;
                    }
                    spec
                }
            };
            // A stored order may name levels no longer in the data; only levels given in this call are checked.
            if levels_given && let LevelOrderKind::Explicit(ref list) = base_spec.order {
                let unknown: Vec<&str> = list.iter().map(String::as_str).filter(|lvl| !observed_set.contains(lvl)).collect();
                if !unknown.is_empty() {
                    return Err(bad_input(format!(
                        "unknown categorical level(s) in explicit order: {}; observed levels are: {}",
                        unknown.join(", "),
                        format_available()
                    ))
                    .with_remediation(
                        "Pass level names matching observed values in the column (quote names containing commas or pass a JSON array).",
                    ));
                }
            }
            if let Some(ref ref_lvl) = ref_level
                && !observed_set.contains(ref_lvl.as_str())
            {
                return Err(bad_input(format!("unknown `reference_level` `{ref_lvl}`; observed levels are: {}", format_available()))
                    .with_remediation("Choose a `reference_level` present in the column's observed categorical levels."));
            }
            var.level_order = if let Some(ref_lvl) = ref_level {
                let mut levels: Vec<String> = match base_spec.order {
                    LevelOrderKind::Explicit(mut list) => {
                        if base_spec.reversed {
                            list.reverse();
                        }
                        for seen in var.ordered_levels_with(&LevelOrderSpec::default()) {
                            if !list.contains(&seen.level) {
                                list.push(seen.level);
                            }
                        }
                        list
                    }
                    _ => var.ordered_levels_with(&base_spec).into_iter().map(|s| s.level).collect(),
                };
                levels.retain(|lvl| lvl != &ref_lvl);
                levels.insert(0, ref_lvl);
                LevelOrderSpec { order: LevelOrderKind::Explicit(levels), reversed: false }
            } else {
                base_spec
            };

            let applied_levels: Vec<String> = var.ordered_levels().into_iter().map(|s| s.level).collect();
            (col_idx, applied_levels)
        };
        Ok((col_idx, applied_levels))
    })?;
    Ok(recalc.outcome(
        "table.setCategoricalOrder",
        "updated categorical level order",
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "levels": applied_levels,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCalculatedVariableParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Existing variable index or name (optional when `title` creates or matches a column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Variable column title (creates a new column if not found and `col` is omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Formula expression, e.g. `= log10([Dose])` or `log10(ConcRaw)`.
    pub formula: String,
    /// Explicitly allow replacing manually entered cells when targeting an existing `Entered` column (default `false`).
    #[serde(default)]
    pub overwrite_entered: bool,
}

pub(crate) fn exec_set_calculated_variable(ctx: &mut Ctx<'_>, p: SetCalculatedVariableParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    let raw_id = p.sheet_id.clone();
    let formula = p.formula.clone();
    let overwrite_entered = p.overwrite_entered;
    let is_replay = ctx.caller == Caller::Replay;
    let cancelled = ctx.cancelled;

    let (id, (col_idx, cleared_exclusions), recalc) = mutate_doc_data_sheet_and_recalc_with_evaluated_formulas(ctx, &raw_id, false, |doc, id| {
        let other_cells = doc.total_allocated_cells()?.saturating_sub(doc.data_sheet(id).map_or(0, |d| d.archetype.allocated_cell_slots()));
        let info_snapshot = doc.data_sheet(id).and_then(|ds| resolve_info_sheet_for_data_sheet(doc, ds)).cloned();
        let (resolved_col_idx, created_new, row_count, cur_slots, old_titles) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let cur_slots = ds.archetype.allocated_cell_slots();
            let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
                return Err(
                    bad_input(format!("sheet `{id}` is not a MultipleVariables table")).with_remediation("Select a MultipleVariables data sheet.")
                );
            };
            let old_titles: Vec<String> = mv.variables.iter().map(|v| v.title.clone()).collect();
            if let Some(ref col_ref) = p.col {
                (resolve_mv_variable_index(mv, Some(col_ref), None)?, false, mv.row_count(), cur_slots, old_titles)
            } else if let Some(ref title) = p.title {
                if let Some(existing) = mv.find_variable(title) {
                    (existing, false, mv.row_count(), cur_slots, old_titles)
                } else {
                    (mv.variables.len(), true, mv.row_count(), cur_slots, old_titles)
                }
            } else {
                return Err(bad_input("table.setCalculatedVariable requires `col` or `title`")
                    .with_remediation("Specify a target column index or a `title` for the calculated variable."));
            }
        };
        if !created_new
            && !overwrite_entered
            && !is_replay
            && let Some(ds) = doc.data_sheet(id)
            && let TableArchetype::MultipleVariables(mv) = &ds.archetype
            && let Some(var) = mv.variables.get(resolved_col_idx)
            && matches!(var.source, VariableSource::Entered)
        {
            let entered_count = var.cells.iter().filter(|c| c.has_entry()).count();
            if entered_count > 0 {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!(
                        "column `{}` contains {entered_count} manually entered cell(s); refusing to overwrite with a formula",
                        var.title
                    ),
                )
                .with_details(json!({
                    "sheet_id": id.as_str(),
                    "column": resolved_col_idx,
                    "title": var.title,
                    "entered_cell_count": entered_count,
                }))
                .with_remediation(
                    "Create a new calculated column (omit `col` and pass a distinct `title`), or pass `overwrite_entered: true` to replace the entered values (undoable).",
                ));
            }
        }
        let pending_mv_rewrites = if created_new {
            curvebook_doc::validate_data_sets(old_titles.len().saturating_add(1))?;
            let next_slots = cur_slots.saturating_add(row_count);
            curvebook_doc::validate_sheet_cells(next_slots)?;
            validate_project_cells(other_cells, next_slots)?;
            if let Some(ref new_title) = p.title
                && let Some(ds) = doc.data_sheet(id)
                && let TableArchetype::MultipleVariables(ref mv) = ds.archetype
            {
                Some(super::structure::plan_mv_formula_rewrites_on_insert_column(doc, id, mv, old_titles.len(), new_title)?)
            } else {
                None
            }
        } else {
            if let Some(ref new_title) = p.title
                && old_titles.get(resolved_col_idx).is_some_and(|old| old != new_title)
            {
                let mut proposed_titles = old_titles.clone();
                if let Some(slot) = proposed_titles.get_mut(resolved_col_idx) {
                    *slot = new_title.clone();
                }
                let downstream_formulas = collect_downstream_mv_formulas(doc, id);
                let downstream_role_names = collect_downstream_mv_role_names(doc, id);
                if let Some(ds) = doc.data_sheet(id)
                    && let TableArchetype::MultipleVariables(mv) = &ds.archetype
                {
                    validate_mv_title_edits_no_formula_collision(mv, &downstream_formulas, &downstream_role_names, &old_titles, &proposed_titles)?;
                }
            }
            None
        };
        let (col_idx, cleared_exclusions) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            if !created_new {
                ensure_range_outside_linked_regions(
                    ds,
                    SheetCellRange::new(CellCoord::new(0, resolved_col_idx, 0), CellCoord::new(row_count.saturating_sub(1), resolved_col_idx, 0)),
                    "convert to calculated variable",
                )?;
            }

            let TableArchetype::MultipleVariables(mv) = &mut ds.archetype else {
                return Err(bad_input(format!("sheet `{id}` is not a MultipleVariables table")));
            };
            let col_idx = if created_new {
                let title = p.title.as_deref().ok_or_else(|| bad_input("missing `title` for new calculated variable"))?;
                let col = VariableColumn::new(title, row_count)?;
                mv.variables.push(col);
                mv.variables.len().saturating_sub(1)
            } else {
                resolved_col_idx
            };

            if col_idx >= mv.variables.len() {
                return Err(bad_input(format!("variable column {col_idx} out of range")));
            }
            let prev_title = if let Some(title) = &p.title {
                let var = mv.variables.get_mut(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;
                let old = var.title.clone();
                var.title = title.clone();
                Some(old)
            } else {
                None
            };
            if let Err(err) = validate_no_formula_cycle(mv, col_idx, &p.formula) {
                if created_new {
                    mv.variables.pop();
                } else if let Some(old) = prev_title
                    && let Some(var) = mv.variables.get_mut(col_idx)
                {
                    var.title = old;
                }
                return Err(err.into());
            }
            let was_entered = mv.variables.get(col_idx).is_some_and(|v| matches!(v.source, VariableSource::Entered));
            let mut cleared_exclusions = 0_usize;
            if let Some(var) = mv.variables.get_mut(col_idx) {
                if was_entered {
                    for cell in &mut var.cells {
                        if cell.excluded {
                            cleared_exclusions = cleared_exclusions.saturating_add(1);
                        }
                        cell.excluded = false;
                    }
                }
                var.set_calculated_formula(&p.formula);
            }
            ds.plate_well_origins.retain(|o| o.coord.col != col_idx);
            (col_idx, cleared_exclusions)
        };

        if let Some(rewrites) = pending_mv_rewrites {
            super::structure::apply_mv_insert_formula_rewrites(doc, id, rewrites);
        }

        {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            evaluate_data_sheet_calculated_variables_cancellable(ds, info_snapshot.as_ref(), Some(cancelled))?;
            ds.prune_stale_cell_metadata();
            ds.prune_stale_exclusion_notes();
        }
        if !created_new && p.title.is_some() {
            propagate_mv_variable_renames(doc, id, &old_titles);
        }
        Ok((col_idx, cleared_exclusions))
    })?;
    Ok(recalc.outcome(
        "table.setCalculatedVariable",
        "updated calculated variable",
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "formula": formula,
            "cleared_exclusions": cleared_exclusions,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnlinkCalculatedVariableParams {
    /// Target MultipleVariables sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based variable index or column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<ColRef>,
    /// Fallback variable column title when `col` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub(crate) fn exec_unlink_calculated_variable(ctx: &mut Ctx<'_>, p: UnlinkCalculatedVariableParams) -> Result<CommandOutcome, EngineError> {
    let raw_id = p.sheet_id.clone();

    // Validate target sheet, frozen guard, and column index before mutating so an already-entered column is a clean no-op.
    {
        let id = parse_sheet_id(&raw_id)?;
        let ds = require_data_sheet(&ctx.session.doc, &id)?;
        ensure_sheet_not_frozen(ds)?;
        let TableArchetype::MultipleVariables(ref mv) = ds.archetype else {
            return Err(
                bad_input(format!("sheet `{id}` is not a MultipleVariables table")).with_remediation("Select a MultipleVariables data sheet.")
            );
        };
        let col_idx = resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?;
        if let Some(var) = mv.variables.get(col_idx)
            && !matches!(var.source, VariableSource::Calculated { .. })
        {
            return Ok(CommandOutcome::read_only(
                "table.unlinkCalculatedVariable",
                "variable was already unlinked (entered)",
                json!({
                    "sheet_id": id.as_str(),
                    "column": col_idx,
                    "title": var.title,
                    "unlinked": false,
                    "previous_formula": Value::Null,
                    "role": format!("{:?}", var.role),
                    "recalculated_sheets": 0,
                }),
            ));
        }
    }

    let (id, (col_idx, col_title, previous_formula, final_role), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let ds = require_unfrozen_data_sheet_mut(doc, id)?;
        let col_idx = {
            let TableArchetype::MultipleVariables(ref mv) = ds.archetype else {
                return Err(
                    bad_input(format!("sheet `{id}` is not a MultipleVariables table")).with_remediation("Select a MultipleVariables data sheet.")
                );
            };
            resolve_mv_variable_index(mv, p.col.as_ref(), p.title.as_deref())?
        };
        let previous = unlink_calculated_variable(ds, col_idx)?;
        let TableArchetype::MultipleVariables(ref mv) = ds.archetype else {
            return Err(bad_input(format!("sheet `{id}` is not a MultipleVariables table")));
        };
        let var = mv.variables.get(col_idx).ok_or_else(|| bad_input(format!("variable column {col_idx} out of range")))?;
        Ok((col_idx, var.title.clone(), previous, var.role))
    })?;

    let msg = if previous_formula.is_some() {
        "unlinked calculated variable into static entered values"
    } else {
        "variable was already unlinked (entered)"
    };
    Ok(recalc.outcome(
        "table.unlinkCalculatedVariable",
        msg,
        json!({
            "sheet_id": id.as_str(),
            "column": col_idx,
            "title": col_title,
            "unlinked": previous_formula.is_some(),
            "previous_formula": previous_formula,
            "role": format!("{final_role:?}"),
        }),
    ))
}

#[cfg(test)]
mod f18_tests {
    use curvebook_doc::{
        CellCoord, CellValue, ColorChannelMapping, LevelOrderKind, LevelOrderSpec, MultivariateGraphEncoding, MultivariatePlotMode, SheetId,
        SizeChannelMapping,
    };
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f18_recode_levels_updates_live_link_row_match_and_derived_mv_graph_encodings() {
        let mut s = Session::new();
        s.execute(
            "table.importCsv",
            json!({ "sheet_id": "mv1", "archetype": "multiple_variables", "csv": "Group,X,Y\nCtrl,1,10\nCtrl,2,12\nDrug,3,30\nDrug,4,32\n" }),
        )
        .unwrap();
        s.execute("sheet.createData", json!({ "sheet_id": "d2", "kind": "column", "cols": 2, "rows": 4 })).unwrap();
        s.execute(
            "table.pasteLink",
            json!({
                "source_sheet_id": "mv1",
                "target_sheet_id": "d2",
                "filter": { "row_match": { "column": 0, "equals": "Ctrl", "drop_column": true } }
            }),
        )
        .unwrap();
        assert_eq!(s.document().data_sheet(&SheetId::new("d2")).unwrap().cell(CellCoord::new(0, 1, 0)).unwrap().value, CellValue::Number(10.0));

        // Derived MV transform + MV graph with categorical level-order override on the derived sheet.
        s.execute("transform.run", json!({ "sheet_id": "tr1", "source_sheet_id": "mv1", "kind": "prune_rows", "every_k_rows": 1 })).unwrap();
        s.execute("graph.create", json!({ "sheet_id": "gmv", "data_sheet_id": "tr1", "kind": "multiple_variables" })).unwrap();
        let mut doc = s.document().clone();
        doc.graph_sheet_mut(&SheetId::new("gmv")).unwrap().spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 1,
            y_column: 2,
            color: ColorChannelMapping::Categorical {
                column: 0,
                level_order_override: Some(LevelOrderSpec {
                    order: LevelOrderKind::Explicit(vec![String::from("Ctrl"), String::from("Drug")]),
                    reversed: false,
                }),
                palette: curvebook_palette::PaletteId::OkabeIto,
            },
            size: SizeChannelMapping::Constant { radius_pt: 5.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let mut s = Session::from_document(doc);

        s.execute("table.recodeLevels", json!({ "sheet_id": "mv1", "col": 0, "mappings": { "Ctrl": "Vehicle" } })).unwrap();
        let d2 = s.document().data_sheet(&SheetId::new("d2")).unwrap();
        assert_eq!(d2.linked_regions[0].spec.filter.row_match.as_ref().unwrap().equals, "Vehicle");
        assert_eq!(d2.cell(CellCoord::new(0, 1, 0)).unwrap().value, CellValue::Number(10.0), "live link must still keep recoded rows");

        let mv_spec = s.document().graph_sheet(&SheetId::new("gmv")).unwrap().spec.multivariate.as_ref().unwrap();
        let ColorChannelMapping::Categorical { level_order_override: Some(spec), .. } = &mv_spec.color else {
            panic!("expected categorical color override");
        };
        assert_eq!(spec.order, LevelOrderKind::Explicit(vec![String::from("Vehicle"), String::from("Drug")]));
    }
}
