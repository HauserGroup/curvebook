use curvebook_doc::{
    AnalysisSpec, Cell, DataSheet, FormulaTerm, GlmFamily, GlmSpec, GlmWeightSpec, LevelNumbering, ModelFormulaSpec, ObservationAccounting,
    ObservationAccountingKind, TableArchetype, VariableColumn, VariableRole, WeightingScheme, XColumnMode,
};

use crate::glm_ext::resolve_glm_weights;
use curvebook_math::linalg::DenseMatrix;
use curvebook_stats_core::common::{is_ignored_non_numeric_cell, record_omitted_row_reason, validate_selected_data_sets};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::formula_design::{
    AssembledMvPredictors, CategoricalCoding, FormulaPredictorColumn, OwnedFormulaPred, RetainedMvPred, assemble_mv_owned_predictors,
    build_level_index_map, collect_formula_columns, compile_formula_design, encode_binary_outcome_column_with_pinned, extract_mv_pred_cell,
    pinned_binary_levels, remap_formula_columns, resolve_mv_categorical_levels, validate_formula_predictor_columns,
};

// ============================================================================
// Design Matrix Builder & ResultSheet Builder
// ============================================================================

pub(super) struct GlmFactorSpan {
    pub(super) label: String,
    pub(super) col_start: usize,
    pub(super) col_end: usize,
}

pub(super) struct NestedReducedDesign {
    pub(super) x_mat: DenseMatrix,
    pub(super) term_names: Vec<String>,
    pub(super) has_intercept: bool,
}

pub(super) struct GlmDesignMatrix {
    pub(super) x_mat: DenseMatrix,
    pub(super) y_vec: Vec<f64>,
    pub(super) row_labels: Vec<String>,
    pub(super) term_names: Vec<String>,
    pub(super) factor_spans: Vec<GlmFactorSpan>,
    pub(super) has_intercept: bool,
    pub(super) weights: Option<Vec<f64>>,
    pub(super) nested_reduced: Option<NestedReducedDesign>,
    pub(super) oos_x_mat: Option<DenseMatrix>,
    pub(super) oos_row_labels: Vec<String>,
    pub(super) oos_first_cont_x: Option<Vec<f64>>,
    pub(super) oos_explicit_weights: Option<Vec<Option<f64>>>,
    pub(super) binary_outcome_labels: Option<(String, String)>,
    pub(super) skipped_rows: usize,
    pub(super) ignored_non_numeric: Vec<(String, usize)>,
    pub(super) accounting: ObservationAccounting,
}

pub(super) fn cell_has_entry(cell: Option<&Cell>) -> bool {
    cell.is_some_and(|c| !c.is_empty() || c.excluded)
}

fn cell_is_blank_unexcluded(cell: Option<&Cell>) -> bool {
    cell.is_none_or(|c| c.is_empty() && !c.excluded)
}

struct MvGlmRows {
    retained_rows: Vec<(usize, f64, Vec<Option<RetainedMvPred>>)>,
    explicit_weights: Option<Vec<f64>>,
    oos_rows: Vec<(usize, Vec<Option<RetainedMvPred>>, Option<f64>)>,
    binary_outcome_labels: Option<(String, String)>,
    skipped_rows: usize,
    ignored_non_numeric: Vec<(String, usize)>,
    accounting: ObservationAccounting,
}

fn extract_mv_glm_pred(var: &VariableColumn, row: usize, n_rows: usize, is_cat: bool) -> Result<Option<RetainedMvPred>, StatsError> {
    let cell = var.cells.get(row).ok_or(StatsError::DimensionMismatch { expected: n_rows, actual: var.cells.len() })?;
    Ok(extract_mv_pred_cell(cell, is_cat))
}

fn collect_mv_glm_rows(
    mv: &curvebook_doc::MultipleVariablesTable,
    glm_spec: &GlmSpec,
    level_numbering: &[LevelNumbering],
    pred_cols: &[usize],
    required_mask: &[bool],
    is_cat: &[bool],
    explicit_weight_col: Option<usize>,
) -> Result<MvGlmRows, StatsError> {
    let resp_var = &mv.variables[glm_spec.response_column];
    let n_rows = mv.row_count();
    let pinned_outcome = if glm_spec.family == GlmFamily::Logistic { pinned_binary_levels(level_numbering, glm_spec.response_column) } else { None };
    let binary_enc = if glm_spec.family == GlmFamily::Logistic {
        Some(encode_binary_outcome_column_with_pinned(resp_var, n_rows, pinned_outcome.as_ref()).map_err(|err| match err {
            StatsError::InvalidParameter { name: "logistic_text_levels", .. } if pinned_outcome.is_some() => {
                StatsError::InvalidParameter { name: "logistic_text_levels", value: glm_spec.response_column as f64 }
            }
            other => other,
        })?)
    } else {
        None
    };
    let binary_outcome_labels = binary_enc.as_ref().filter(|e| e.from_text).map(|e| (e.negative_label.clone(), e.positive_label.clone()));

    let Some(end_row) = (0..n_rows).rfind(|&r| {
        cell_has_entry(resp_var.cells.get(r))
            || pred_cols.iter().enumerate().any(|(pos, &pc)| required_mask[pos] && cell_has_entry(mv.variables[pc].cells.get(r)))
            || explicit_weight_col.is_some_and(|wc| cell_has_entry(mv.variables[wc].cells.get(r)))
    }) else {
        return Ok(MvGlmRows {
            retained_rows: Vec::new(),
            explicit_weights: explicit_weight_col.map(|_| Vec::new()),
            oos_rows: Vec::new(),
            binary_outcome_labels,
            skipped_rows: 0,
            ignored_non_numeric: Vec::new(),
            accounting: ObservationAccounting::new(ObservationAccountingKind::Regression, 0),
        });
    };

    let mut retained_rows = Vec::new();
    let mut explicit_weights = explicit_weight_col.map(|_| Vec::new());
    let mut oos_rows = Vec::new();
    let mut skipped_rows = 0_usize;
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Regression, 0);
    let mut resp_non_num = 0_usize;
    let mut weight_non_num = 0_usize;
    let mut pred_non_num = vec![0_usize; pred_cols.len()];
    let resp_is_text_binary = binary_enc.as_ref().is_some_and(|e| e.from_text);

    for r in 0..=end_row {
        let rc = resp_var.cells.get(r);
        let has_entry = cell_has_entry(rc)
            || pred_cols.iter().enumerate().any(|(pos, &pc)| required_mask[pos] && cell_has_entry(mv.variables[pc].cells.get(r)))
            || explicit_weight_col.is_some_and(|wc| cell_has_entry(mv.variables[wc].cells.get(r)));
        if !has_entry {
            continue;
        }
        let mut row_has_excluded = false;
        let mut row_has_non_numeric = false;
        if rc.is_some_and(|c| c.excluded) {
            row_has_excluded = true;
            accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
        }
        if !resp_is_text_binary && rc.is_some_and(is_ignored_non_numeric_cell) {
            resp_non_num += 1;
            row_has_non_numeric = true;
        }
        if let Some(wc) = explicit_weight_col {
            let wc_cell = mv.variables[wc].cells.get(r);
            if wc_cell.is_some_and(|c| c.excluded) {
                row_has_excluded = true;
                accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
            }
            if wc_cell.is_some_and(is_ignored_non_numeric_cell) {
                weight_non_num += 1;
                row_has_non_numeric = true;
            }
        }
        for (pos, &pc) in pred_cols.iter().enumerate() {
            if required_mask[pos] {
                let pc_cell = mv.variables[pc].cells.get(r);
                if pc_cell.is_some_and(|c| c.excluded) {
                    row_has_excluded = true;
                    accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
                }
                if !is_cat[pos] && pc_cell.is_some_and(is_ignored_non_numeric_cell) {
                    pred_non_num[pos] += 1;
                    row_has_non_numeric = true;
                }
            }
        }

        let mut row_preds: Vec<Option<RetainedMvPred>> = Vec::with_capacity(pred_cols.len());
        let mut preds_ok = true;
        for (pos, &pc) in pred_cols.iter().enumerate() {
            if !required_mask[pos] {
                row_preds.push(None);
                continue;
            }
            let pred_var = mv.variables.get(pc).ok_or(StatsError::MissingColumn { index: pc })?;
            let Some(pred) = extract_mv_glm_pred(pred_var, r, n_rows, is_cat[pos])? else {
                preds_ok = false;
                break;
            };
            row_preds.push(Some(pred));
        }

        let yv_opt = match &binary_enc {
            Some(enc) => enc.values.get(r).copied().flatten(),
            None => rc.and_then(Cell::active_number),
        };
        if let Some(yv) = yv_opt {
            if !preds_ok {
                skipped_rows += 1;
                record_omitted_row_reason(&mut accounting, row_has_excluded, row_has_non_numeric, false);
                continue;
            }
            if let (Some(wc), Some(w_buf)) = (explicit_weight_col, explicit_weights.as_mut()) {
                let Some(wv) = mv.variables[wc].cells.get(r).and_then(Cell::active_number) else {
                    skipped_rows += 1;
                    record_omitted_row_reason(&mut accounting, row_has_excluded, row_has_non_numeric, false);
                    continue;
                };
                w_buf.push(wv);
            }
            retained_rows.push((r + 1, yv, row_preds));
        } else if cell_is_blank_unexcluded(rc) && preds_ok {
            let oos_w = explicit_weight_col.and_then(|wc| mv.variables[wc].cells.get(r).and_then(Cell::active_number));
            oos_rows.push((r + 1, row_preds, oos_w));
        } else {
            skipped_rows += 1;
            record_omitted_row_reason(&mut accounting, row_has_excluded, row_has_non_numeric, false);
        }
    }

    let mut ignored_non_numeric = Vec::new();
    let mut ignored_total = 0_usize;
    if resp_non_num > 0 {
        ignored_non_numeric.push((resp_var.title.clone(), resp_non_num));
        ignored_total += resp_non_num;
    }
    if let Some(wc) = explicit_weight_col
        && weight_non_num > 0
    {
        ignored_non_numeric.push((mv.variables[wc].title.clone(), weight_non_num));
        ignored_total += weight_non_num;
    }
    for (pos, &pc) in pred_cols.iter().enumerate() {
        if pred_non_num[pos] > 0 {
            ignored_non_numeric.push((mv.variables[pc].title.clone(), pred_non_num[pos]));
            ignored_total += pred_non_num[pos];
        }
    }
    if pinned_outcome.is_some() && !retained_rows.is_empty() {
        let has_neg = retained_rows.iter().any(|(_, y, _)| *y == 0.0);
        let has_pos = retained_rows.iter().any(|(_, y, _)| *y == 1.0);
        if !has_neg || !has_pos {
            return Err(StatsError::InvalidParameter { name: "logistic_text_levels", value: glm_spec.response_column as f64 });
        }
    }
    accounting.analyzed = retained_rows.len();
    accounting.ignored_non_numeric_cells = ignored_total;
    Ok(MvGlmRows { retained_rows, explicit_weights, oos_rows, binary_outcome_labels, skipped_rows, ignored_non_numeric, accounting })
}

type GlmCatLevel = Option<Vec<String>>;

enum OosColStorage {
    Continuous(Vec<f64>),
    Categorical(Vec<usize>),
}

impl OosColStorage {
    fn as_col<'a>(&'a self, name: &'a str, levels: Option<&'a [String]>) -> FormulaPredictorColumn<'a> {
        match (self, levels) {
            (Self::Categorical(indices), Some(lvls)) => FormulaPredictorColumn::Categorical { name, levels: lvls, level_indices: indices.as_slice() },
            (Self::Continuous(vals), _) => FormulaPredictorColumn::Continuous { name, values: vals.as_slice() },
            (Self::Categorical(_), None) => FormulaPredictorColumn::Continuous { name, values: &[] },
        }
    }

    fn as_single_row_col<'a>(&'a self, name: &'a str, levels: Option<&'a [String]>, row_idx: usize) -> FormulaPredictorColumn<'a> {
        match (self, levels) {
            (Self::Categorical(indices), Some(lvls)) => {
                FormulaPredictorColumn::Categorical { name, levels: lvls, level_indices: indices.get(row_idx..=row_idx).unwrap_or(&[]) }
            }
            (Self::Continuous(vals), _) => FormulaPredictorColumn::Continuous { name, values: vals.get(row_idx..=row_idx).unwrap_or(&[]) },
            (Self::Categorical(_), None) => FormulaPredictorColumn::Continuous { name, values: &[] },
        }
    }
}

type RetainedOosRow = (usize, Vec<Option<RetainedMvPred>>, Option<f64>);

fn filter_finite_oos_matrix(
    compiled: DenseMatrix,
    valid_indices: &[usize],
    oos_rows: &[RetainedOosRow],
) -> (Option<DenseMatrix>, Vec<String>, Vec<usize>) {
    let n_rows = compiled.nrows();
    let ncols = compiled.ncols();
    if compiled.as_slice().iter().all(|v| v.is_finite()) {
        let kept_labels = valid_indices.iter().map(|&ri| format!("Row {}", oos_rows[ri].0)).collect();
        return (Some(compiled), kept_labels, valid_indices.to_vec());
    }
    let mut kept_labels = Vec::with_capacity(n_rows);
    let mut kept_indices = Vec::with_capacity(n_rows);
    let mut flat_rows = Vec::with_capacity(n_rows * ncols);
    for (r, &ri) in valid_indices.iter().enumerate() {
        let row_start = r * ncols;
        let Some(row_slice) = compiled.as_slice().get(row_start..(row_start + ncols)) else {
            continue;
        };
        if row_slice.iter().all(|v| v.is_finite()) {
            flat_rows.extend_from_slice(row_slice);
            kept_labels.push(format!("Row {}", oos_rows[ri].0));
            kept_indices.push(ri);
        }
    }
    if kept_labels.is_empty() {
        return (None, Vec::new(), Vec::new());
    }
    match DenseMatrix::from_row_major(kept_labels.len(), ncols, flat_rows) {
        Ok(mat) => (Some(mat), kept_labels, kept_indices),
        Err(_) => (None, Vec::new(), Vec::new()),
    }
}

fn compile_mv_oos_fallback_per_row(
    mv: &curvebook_doc::MultipleVariablesTable,
    pred_cols: &[usize],
    cat_levels: &[GlmCatLevel],
    primary_local: &ModelFormulaSpec,
    oos_rows: &[RetainedOosRow],
    valid_indices: &[usize],
    col_storage: &[OosColStorage],
) -> (Option<DenseMatrix>, Vec<String>, Vec<usize>) {
    let mut kept_labels = Vec::new();
    let mut kept_indices = Vec::new();
    let mut flat_rows = Vec::new();
    let mut expected_cols: Option<usize> = None;
    let mut refs: Vec<FormulaPredictorColumn<'_>> = Vec::with_capacity(pred_cols.len());
    for (i, &ri) in valid_indices.iter().enumerate() {
        refs.clear();
        for (pos, &pc) in pred_cols.iter().enumerate() {
            refs.push(col_storage[pos].as_single_row_col(mv.variables[pc].title.as_str(), cat_levels[pos].as_deref(), i));
        }
        let Ok(compiled) = compile_formula_design(&refs, primary_local, CategoricalCoding::ReferenceFirstNoInterceptFull) else {
            continue;
        };
        let p = compiled.matrix.ncols();
        if expected_cols.is_some_and(|exp| exp != p) {
            continue;
        }
        let Some(row_slice) = compiled.matrix.as_slice().get(..p) else {
            continue;
        };
        if !row_slice.iter().all(|v| v.is_finite()) {
            continue;
        }
        expected_cols = Some(p);
        flat_rows.extend_from_slice(row_slice);
        kept_labels.push(format!("Row {}", oos_rows[ri].0));
        kept_indices.push(ri);
    }
    let Some(ncols) = expected_cols else {
        return (None, Vec::new(), Vec::new());
    };
    match DenseMatrix::from_row_major(kept_labels.len(), ncols, flat_rows) {
        Ok(mat) => (Some(mat), kept_labels, kept_indices),
        Err(_) => (None, Vec::new(), Vec::new()),
    }
}

fn compile_mv_oos_matrix(
    mv: &curvebook_doc::MultipleVariablesTable,
    pred_cols: &[usize],
    required_mask: &[bool],
    cat_levels: &[GlmCatLevel],
    primary_local: &ModelFormulaSpec,
    oos_rows: &[RetainedOosRow],
) -> (Option<DenseMatrix>, Vec<String>, Vec<usize>) {
    if oos_rows.is_empty() {
        return (None, Vec::new(), Vec::new());
    }
    let level_maps: Vec<Option<std::collections::HashMap<&str, usize>>> =
        cat_levels.iter().map(|opt| opt.as_deref().map(build_level_index_map)).collect();

    let mut valid_indices = Vec::new();
    for (row_i, (_, preds, _)) in oos_rows.iter().enumerate() {
        let mut ok = true;
        for pos in 0..pred_cols.len() {
            if !required_mask[pos] {
                continue;
            }
            if let Some(level_map) = &level_maps[pos] {
                let found =
                    matches!(preds.get(pos).and_then(Option::as_ref), Some(RetainedMvPred::Categorical(tok)) if level_map.contains_key(tok.as_str()));
                if !found {
                    ok = false;
                    break;
                }
            } else if !matches!(preds.get(pos).and_then(Option::as_ref), Some(RetainedMvPred::Numeric(v)) if v.is_finite()) {
                ok = false;
                break;
            }
        }
        if ok {
            valid_indices.push(row_i);
        }
    }
    if valid_indices.is_empty() {
        return (None, Vec::new(), Vec::new());
    }

    let n_valid = valid_indices.len();
    let mut col_storage = Vec::with_capacity(pred_cols.len());
    for pos in 0..pred_cols.len() {
        if !required_mask[pos] {
            col_storage.push(OosColStorage::Continuous(vec![0.0; n_valid]));
        } else if let Some(level_map) = &level_maps[pos] {
            let mut lidx = Vec::with_capacity(n_valid);
            for &ri in &valid_indices {
                let tok = match oos_rows[ri].1[pos].as_ref() {
                    Some(RetainedMvPred::Categorical(s)) => s.as_str(),
                    _ => "",
                };
                lidx.push(level_map.get(tok).copied().unwrap_or(0));
            }
            col_storage.push(OosColStorage::Categorical(lidx));
        } else {
            let mut vals = Vec::with_capacity(n_valid);
            for &ri in &valid_indices {
                let v = match oos_rows[ri].1[pos].as_ref() {
                    Some(RetainedMvPred::Numeric(x)) => *x,
                    _ => 0.0,
                };
                vals.push(v);
            }
            col_storage.push(OosColStorage::Continuous(vals));
        }
    }

    let refs: Vec<FormulaPredictorColumn<'_>> =
        pred_cols.iter().enumerate().map(|(pos, &pc)| col_storage[pos].as_col(mv.variables[pc].title.as_str(), cat_levels[pos].as_deref())).collect();
    if let Ok(compiled) = compile_formula_design(&refs, primary_local, CategoricalCoding::ReferenceFirstNoInterceptFull) {
        return filter_finite_oos_matrix(compiled.matrix, &valid_indices, oos_rows);
    }
    compile_mv_oos_fallback_per_row(mv, pred_cols, cat_levels, primary_local, oos_rows, &valid_indices, &col_storage)
}

fn build_mv_glm_design(
    mv: &curvebook_doc::MultipleVariablesTable,
    selected: &[usize],
    level_numbering: &[LevelNumbering],
    glm_spec: &GlmSpec,
) -> Result<GlmDesignMatrix, StatsError> {
    validate_selected_data_sets(selected, mv.variables.len())?;
    if glm_spec.response_column >= mv.variables.len() {
        return Err(StatsError::MissingColumn { index: glm_spec.response_column });
    }
    let has_weights = !matches!(glm_spec.weights, GlmWeightSpec::None | GlmWeightSpec::Scheme(WeightingScheme::None));
    if has_weights && glm_spec.family != GlmFamily::Linear {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "Linear GLM family for observation weights" });
    }
    let explicit_weight_col = match glm_spec.weights {
        GlmWeightSpec::Column(wc) => {
            if wc >= mv.variables.len() {
                return Err(StatsError::MissingColumn { index: wc });
            }
            Some(wc)
        }
        _ => None,
    };

    let mut pred_cols = glm_spec.predictor_columns.clone();
    if pred_cols.is_empty()
        && let Some(formula) = &glm_spec.formula
    {
        for c in collect_formula_columns(formula).into_iter().chain(glm_spec.nested_comparison.iter().flat_map(collect_formula_columns)) {
            if !pred_cols.contains(&c) {
                pred_cols.push(c);
            }
        }
    }
    if pred_cols.is_empty() {
        return Err(StatsError::InsufficientSampleSize { context: "GLM predictors", required: 1, actual: 0 });
    }
    for &(ref_col, _) in &glm_spec.reference_levels {
        if ref_col >= mv.variables.len() {
            return Err(StatsError::MissingColumn { index: ref_col });
        }
    }
    let mut is_cat = Vec::with_capacity(pred_cols.len());
    for &pc in &pred_cols {
        let var = mv.variables.get(pc).ok_or(StatsError::MissingColumn { index: pc })?;
        is_cat.push(var.role == VariableRole::Categorical);
    }

    let primary_local = match &glm_spec.formula {
        Some(f) => {
            validate_formula_predictor_columns(f, &pred_cols)?;
            remap_formula_columns(f, &pred_cols)?
        }
        None => ModelFormulaSpec { include_intercept: true, terms: (0..pred_cols.len()).map(FormulaTerm::Main).collect() },
    };
    let nested_local = glm_spec
        .nested_comparison
        .as_ref()
        .map(|nf| {
            validate_formula_predictor_columns(nf, &pred_cols)?;
            remap_formula_columns(nf, &pred_cols)
        })
        .transpose()?;

    let mut required_mask = vec![false; pred_cols.len()];
    for c in collect_formula_columns(&primary_local).into_iter().chain(nested_local.iter().flat_map(collect_formula_columns)) {
        if let Some(slot) = required_mask.get_mut(c) {
            *slot = true;
        }
    }

    let MvGlmRows { retained_rows, explicit_weights, oos_rows, binary_outcome_labels, skipped_rows, ignored_non_numeric, accounting } =
        collect_mv_glm_rows(mv, glm_spec, level_numbering, &pred_cols, &required_mask, &is_cat, explicit_weight_col)?;
    let cat_levels =
        resolve_mv_categorical_levels(mv, &pred_cols, &required_mask, &is_cat, &glm_spec.reference_levels, &retained_rows, |(_, _, p)| p)?;

    let n_obs = retained_rows.len();
    if n_obs == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "GLM observations", required: 2, actual: 0 });
    }
    let y_vec: Vec<f64> = retained_rows.iter().map(|(_, yv, _)| *yv).collect();
    let row_labels: Vec<String> = retained_rows.iter().map(|(rn, _, _)| format!("Row {rn}")).collect();
    let AssembledMvPredictors { owned_preds, first_cont_idx, .. } =
        assemble_mv_owned_predictors(mv, &pred_cols, &required_mask, &cat_levels, &retained_rows, |(_, _, p)| p);

    let pred_refs: Vec<FormulaPredictorColumn<'_>> = owned_preds.iter().map(OwnedFormulaPred::as_col).collect();
    let compiled = compile_formula_design(&pred_refs, &primary_local, CategoricalCoding::ReferenceFirstNoInterceptFull)?;
    let n_cols = compiled.matrix.ncols();
    if compiled.has_intercept && n_cols <= 1 && !primary_local.terms.is_empty() {
        return Err(StatsError::ZeroVariance { context: "GLM categorical predictor has fewer than 2 levels after complete-case filtering" });
    }
    if n_obs <= n_cols {
        return Err(StatsError::InsufficientSampleSize { context: "GLM observations", required: n_cols + 1, actual: n_obs });
    }

    let factor_spans: Vec<GlmFactorSpan> = compiled
        .term_spans
        .iter()
        .filter(|s| s.col_count > 0)
        .map(|s| GlmFactorSpan {
            label: if s.col_count == 1 { compiled.column_names[s.col_start].clone() } else { s.name.clone() },
            col_start: s.col_start,
            col_end: s.col_start + s.col_count,
        })
        .collect();

    let nested_reduced = if let Some(nf) = &nested_local {
        let red_c = compile_formula_design(&pred_refs, nf, CategoricalCoding::ReferenceFirstNoInterceptFull)?;
        Some(NestedReducedDesign { x_mat: red_c.matrix, term_names: red_c.column_names, has_intercept: red_c.has_intercept })
    } else {
        None
    };

    let first_cont_slice = first_cont_idx.and_then(|pos| match &owned_preds[pos] {
        OwnedFormulaPred::Continuous { values, .. } => Some(values.as_slice()),
        OwnedFormulaPred::Categorical { .. } => None,
    });
    let weights = resolve_glm_weights(glm_spec.weights, &y_vec, first_cont_slice, explicit_weights.as_deref())?;
    let (oos_x_mat, oos_row_labels, oos_kept) = compile_mv_oos_matrix(mv, &pred_cols, &required_mask, &cat_levels, &primary_local, &oos_rows);
    let oos_first_cont_x = first_cont_idx.map(|pos| {
        oos_kept
            .iter()
            .map(|&ri| match oos_rows[ri].1.get(pos).and_then(Option::as_ref) {
                Some(RetainedMvPred::Numeric(v)) => *v,
                _ => f64::NAN,
            })
            .collect()
    });
    let oos_explicit_weights = explicit_weight_col.map(|_| oos_kept.iter().map(|&ri| oos_rows[ri].2).collect());

    Ok(GlmDesignMatrix {
        x_mat: compiled.matrix,
        y_vec,
        row_labels,
        term_names: compiled.column_names,
        factor_spans,
        has_intercept: compiled.has_intercept,
        weights,
        nested_reduced,
        oos_x_mat,
        oos_row_labels,
        oos_first_cont_x,
        oos_explicit_weights,
        binary_outcome_labels,
        skipped_rows,
        ignored_non_numeric,
        accounting,
    })
}

fn build_xy_oos_design(
    x_title: &str,
    oos_xs: &[f64],
    oos_labels: Vec<String>,
    primary_local: &ModelFormulaSpec,
) -> (Option<DenseMatrix>, Vec<String>, Vec<f64>) {
    if oos_xs.is_empty() {
        return (None, Vec::new(), Vec::new());
    }
    let mut kept_labels = Vec::new();
    let mut kept_xs = Vec::new();
    let mut flat_rows = Vec::new();
    let mut expected_cols: Option<usize> = None;
    for (&x_val, lbl) in oos_xs.iter().zip(oos_labels) {
        let single = [x_val];
        let oos_pred = [FormulaPredictorColumn::Continuous { name: x_title, values: &single }];
        let Ok(c) = compile_formula_design(&oos_pred, primary_local, CategoricalCoding::ReferenceFirstNoInterceptFull) else {
            continue;
        };
        let p = c.matrix.ncols();
        if expected_cols.is_some_and(|exp| exp != p) {
            continue;
        }
        let mut row_vals = Vec::with_capacity(p);
        let mut all_finite = true;
        for j in 0..p {
            let v = c.matrix.get(0, j).unwrap_or(f64::NAN);
            if !v.is_finite() {
                all_finite = false;
                break;
            }
            row_vals.push(v);
        }
        if !all_finite {
            continue;
        }
        expected_cols = Some(p);
        flat_rows.extend_from_slice(&row_vals);
        kept_labels.push(lbl);
        kept_xs.push(x_val);
    }
    match expected_cols.and_then(|ncols| DenseMatrix::from_row_major(kept_labels.len(), ncols, flat_rows).ok()) {
        Some(mat) => (Some(mat), kept_labels, kept_xs),
        None => (None, Vec::new(), Vec::new()),
    }
}

fn build_xy_glm_design(xy: &curvebook_doc::XyTable, selected: &[usize], glm_spec: &GlmSpec) -> Result<GlmDesignMatrix, StatsError> {
    if xy.y_subcolumn_mode.is_pre_summarized() || matches!(&xy.x_mode, XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.is_pre_summarized())
    {
        return Err(StatsError::RequiresRawReplicates);
    }
    if xy.data_sets.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let has_weights = !matches!(glm_spec.weights, GlmWeightSpec::None | GlmWeightSpec::Scheme(WeightingScheme::None));
    if has_weights && glm_spec.family != GlmFamily::Linear {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "Linear GLM family for observation weights" });
    }
    if matches!(glm_spec.weights, GlmWeightSpec::Column(_)) {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "MultipleVariables table for explicit GLM weight column" });
    }
    validate_selected_data_sets(selected, xy.data_sets.len())?;
    if glm_spec.response_column >= xy.data_sets.len() {
        return Err(StatsError::MissingColumn { index: glm_spec.response_column });
    }
    let y_idx = if selected.is_empty() {
        glm_spec.response_column
    } else if selected.len() == 1 {
        let sel = selected[0];
        if glm_spec.response_column == 0 || glm_spec.response_column == sel {
            sel
        } else {
            return Err(StatsError::InvalidParameter { name: "response_column", value: glm_spec.response_column as f64 });
        }
    } else if selected.contains(&glm_spec.response_column) {
        glm_spec.response_column
    } else {
        return Err(StatsError::InvalidParameter { name: "response_column", value: glm_spec.response_column as f64 });
    };

    if glm_spec.predictor_columns.is_empty() {
        return Err(StatsError::InsufficientSampleSize { context: "GLM predictors", required: 1, actual: 0 });
    }
    for &pc in &glm_spec.predictor_columns {
        if pc >= xy.data_sets.len().max(2) {
            return Err(StatsError::MissingColumn { index: pc });
        }
    }
    if glm_spec.predictor_columns.len() != 1 {
        return Err(StatsError::InvalidParameter { name: "predictor_columns", value: glm_spec.predictor_columns.len() as f64 });
    }
    let pred_col = glm_spec.predictor_columns[0];
    if pred_col >= 2 {
        return Err(StatsError::InvalidParameter { name: "predictor_columns", value: pred_col as f64 });
    }

    let ds = xy.data_sets.get(y_idx).ok_or(StatsError::MissingColumn { index: y_idx })?;
    let n_subcols = xy.y_subcolumn_mode.subcolumn_count().max(1);
    let is_gen_seq = matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. });
    let active_end = (0..xy.row_count()).rfind(|&r| {
        let x_active =
            if is_gen_seq { xy.x_cell_audit_at(r).0 } else { xy.x_cells.get(r).is_some_and(|s| s.iter().any(|c| cell_has_entry(Some(c)))) };
        x_active || ds.cells.get(r).is_some_and(|subs| subs.iter().any(|c| !c.is_empty() || c.excluded))
    });
    let mut x_vals = Vec::new();
    let mut y_vec = Vec::new();
    let mut row_labels = Vec::new();
    let mut oos_xs = Vec::new();
    let mut oos_labels = Vec::new();
    let mut skipped_rows = 0_usize;
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Regression, 0);
    let mut x_non_num = 0_usize;
    let mut y_non_num = 0_usize;

    if let Some(end_row) = active_end {
        for r in 0..=end_row {
            let mut x_has_excluded = false;
            let mut x_has_non_num = false;
            let x_explicit = if is_gen_seq {
                let (excl, _, _) = xy.x_cell_audit_at(r);
                if excl {
                    x_has_excluded = true;
                    accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
                }
                false
            } else {
                let x_subs = xy.x_cells.get(r).map(Vec::as_slice).unwrap_or(&[]);
                for xc in x_subs {
                    if xc.excluded {
                        x_has_excluded = true;
                        accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
                    }
                    if is_ignored_non_numeric_cell(xc) {
                        x_non_num += 1;
                        x_has_non_num = true;
                    }
                }
                x_subs.iter().any(|c| cell_has_entry(Some(c)))
            };
            let xv_opt = xy.x_summary_at(r)?;
            let row_len = ds.cells.get(r).map_or(0, Vec::len);
            let all_y_blank = (0..row_len).all(|sub| cell_is_blank_unexcluded(ds.cell(r, sub)));
            if let Some(xv) = xv_opt
                && x_explicit
                && all_y_blank
            {
                oos_xs.push(xv);
                oos_labels.push(format!("Row {}", r + 1));
                continue;
            }
            for sub in 0..row_len {
                let yc = ds.cell(r, sub);
                if yc.is_some_and(|c| c.excluded) {
                    accounting.excluded_cells = accounting.excluded_cells.saturating_add(1);
                }
                let y_is_non_num = yc.is_some_and(is_ignored_non_numeric_cell);
                if y_is_non_num {
                    y_non_num += 1;
                }
                let y_explicit = cell_has_entry(yc);
                if let (Some(xv), Some(yv)) = (xv_opt, yc.and_then(Cell::active_number)) {
                    let lbl = if n_subcols > 1 { format!("Row {} (rep {})", r + 1, sub + 1) } else { format!("Row {}", r + 1) };
                    row_labels.push(lbl);
                    x_vals.push(xv);
                    y_vec.push(yv);
                } else if y_explicit || (sub == 0 && (x_explicit || x_has_excluded)) {
                    skipped_rows += 1;
                    record_omitted_row_reason(
                        &mut accounting,
                        x_has_excluded || yc.is_some_and(|c| c.excluded),
                        x_has_non_num || y_is_non_num,
                        false,
                    );
                }
            }
        }
    }
    let n_obs = y_vec.len();
    if n_obs < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "GLM XY observations", required: 3, actual: n_obs });
    }
    accounting.analyzed = n_obs;
    accounting.ignored_non_numeric_cells = x_non_num.saturating_add(y_non_num);
    let mut ignored_non_numeric = Vec::new();
    if x_non_num > 0 {
        ignored_non_numeric.push((xy.x_title.clone(), x_non_num));
    }
    if y_non_num > 0 {
        ignored_non_numeric.push((ds.title.clone(), y_non_num));
    }

    let xy_pred_source = [pred_col];
    let primary_local = match &glm_spec.formula {
        Some(f) => {
            validate_formula_predictor_columns(f, &xy_pred_source)?;
            remap_formula_columns(f, &xy_pred_source)?
        }
        None => ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0)] },
    };
    let pred_cols = [FormulaPredictorColumn::Continuous { name: xy.x_title.as_str(), values: x_vals.as_slice() }];
    let compiled = compile_formula_design(&pred_cols, &primary_local, CategoricalCoding::ReferenceFirstNoInterceptFull)?;
    let n_cols = compiled.matrix.ncols();
    if n_obs <= n_cols {
        return Err(StatsError::InsufficientSampleSize { context: "GLM XY observations", required: n_cols + 1, actual: n_obs });
    }
    let factor_spans: Vec<GlmFactorSpan> = compiled
        .term_spans
        .iter()
        .filter(|s| s.col_count > 0)
        .map(|s| GlmFactorSpan {
            label: if s.col_count == 1 { compiled.column_names[s.col_start].clone() } else { s.name.clone() },
            col_start: s.col_start,
            col_end: s.col_start + s.col_count,
        })
        .collect();
    let nested_reduced = if let Some(nf) = &glm_spec.nested_comparison {
        validate_formula_predictor_columns(nf, &xy_pred_source)?;
        let nf_local = remap_formula_columns(nf, &xy_pred_source)?;
        let red_c = compile_formula_design(&pred_cols, &nf_local, CategoricalCoding::ReferenceFirstNoInterceptFull)?;
        Some(NestedReducedDesign { x_mat: red_c.matrix, term_names: red_c.column_names, has_intercept: red_c.has_intercept })
    } else {
        None
    };
    let weights = resolve_glm_weights(glm_spec.weights, &y_vec, Some(x_vals.as_slice()), None)?;
    let (oos_x_mat, oos_row_labels, oos_kept_xs) = build_xy_oos_design(xy.x_title.as_str(), &oos_xs, oos_labels, &primary_local);
    let oos_first_cont_x = oos_x_mat.as_ref().map(|_| oos_kept_xs);

    Ok(GlmDesignMatrix {
        x_mat: compiled.matrix,
        y_vec,
        row_labels,
        term_names: compiled.column_names,
        factor_spans,
        has_intercept: compiled.has_intercept,
        weights,
        nested_reduced,
        oos_x_mat,
        oos_row_labels,
        oos_first_cont_x,
        oos_explicit_weights: None,
        binary_outcome_labels: None,
        skipped_rows,
        ignored_non_numeric,
        accounting,
    })
}

/// Assemble `(X, y, row_labels, term_names, factor_spans)` from a `MultipleVariablesTable`
/// (with categorical reference-level dummy encoding derived strictly after complete-case filtering)
/// or an `XyTable`.
pub(super) fn build_glm_design_with_factors(sheet: &DataSheet, spec: &AnalysisSpec, glm_spec: &GlmSpec) -> Result<GlmDesignMatrix, StatsError> {
    match &sheet.archetype {
        TableArchetype::MultipleVariables(mv) => build_mv_glm_design(mv, &spec.selected_data_sets, &spec.level_numbering, glm_spec),
        TableArchetype::Xy(xy) => build_xy_glm_design(xy, &spec.selected_data_sets, glm_spec),
        other => Err(StatsError::IncompatibleTable { analysis: "generalized linear model", actual: other.kind() }),
    }
}
