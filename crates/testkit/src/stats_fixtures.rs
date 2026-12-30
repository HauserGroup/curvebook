//! Shared `DataSheet`, `AnalysisSpec`, and `ResultSheet` test fixture builders and
//! inspection helpers for CurveBook statistical test suites.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, GroupedTable,
    MultipleVariablesTable, NestedTable, PartsOfWholeTable, ResultCell, ResultSheet, ResultTab, ResultTabKind, SheetId, SubcolumnMode,
    SurvivalObservation, SurvivalStatus, SurvivalTable, TableArchetype, VariableRole, XyTable,
};

/// Phrases forbidden in diagnostic checklist copy (diagnostics-only policy).
pub const FORBIDDEN_RECOMMENDATION_PHRASES: &[&str] = &[
    "use mann-whitney",
    "use mann\u{2013}whitney",
    "use wilcoxon",
    "use welch",
    "consider welch",
    "consider kruskal",
    "use kruskal",
    "use friedman",
    "consider friedman",
    "consider fisher",
    "prefer fisher",
    "try spearman",
    "apply log",
    "log transform",
    "remove outliers",
    "is recommended",
    "consider enabling",
    "consider brown-forsythe",
    "warrants larger",
];

// ============================================================================
// ResultSheet Assertion Helpers
// ============================================================================

/// Assert every numeric scalar, table cell, pairwise entry, and fitted curve point on `res` is finite.
pub fn assert_all_sheet_numbers_finite(res: &ResultSheet, label: &str) {
    for sc in &res.scalars {
        assert!(sc.value.is_finite(), "{label}: non-finite scalar `{}` = {}", sc.key, sc.value);
    }
    for tab in &res.tabs {
        for (r_idx, row) in tab.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                match cell {
                    ResultCell::Number { value, .. } => {
                        assert!(value.is_finite(), "{label}: non-finite Number at tab `{}`[{r_idx}][{c_idx}]: {value}", tab.id);
                    }
                    ResultCell::ConfidenceInterval { lower, upper } => {
                        if let CiBound::Finite(v) = lower {
                            assert!(v.is_finite(), "{label}: non-finite CI lower at tab `{}`[{r_idx}][{c_idx}]: {v}", tab.id);
                        }
                        if let CiBound::Finite(v) = upper {
                            assert!(v.is_finite(), "{label}: non-finite CI upper at tab `{}`[{r_idx}][{c_idx}]: {v}", tab.id);
                        }
                    }
                    ResultCell::PValue { raw, .. } => {
                        assert!(raw.is_finite() && (0.0..=1.0).contains(raw), "{label}: bad PValue at tab `{}`[{r_idx}][{c_idx}]: {raw}", tab.id);
                    }
                    _ => {}
                }
            }
        }
    }
    for rec in &res.pairwise_comparisons {
        if let Some(d) = rec.estimate_diff {
            assert!(d.is_finite(), "{label}: non-finite pairwise diff = {d}");
        }
        assert!(rec.raw_p_or_q.is_finite(), "{label}: non-finite pairwise p = {}", rec.raw_p_or_q);
    }
    for curve in &res.fitted_curves {
        for pt in &curve.points {
            assert!(pt.x.is_finite() && pt.y.is_finite(), "{label}: non-finite curve pt ({}, {})", pt.x, pt.y);
            assert!(pt.ci_lower.is_none_or(f64::is_finite), "{label}: non-finite ci_lower");
            assert!(pt.ci_upper.is_none_or(f64::is_finite), "{label}: non-finite ci_upper");
            assert!(pt.pred_lower.is_none_or(f64::is_finite), "{label}: non-finite pred_lower");
            assert!(pt.pred_upper.is_none_or(f64::is_finite), "{label}: non-finite pred_upper");
        }
    }
}

/// Assert every diagnostic checklist item on `res` reports findings without prescribing a replacement method.
pub fn assert_diagnostics_only(res: &ResultSheet, context: &str) {
    for item in &res.checklist {
        assert!(item.remediation.is_none(), "{context}: expected remediation: None on {:?}, got {:?}", item.assumption, item.remediation);
        let lower = item.explanation.to_ascii_lowercase();
        for phrase in FORBIDDEN_RECOMMENDATION_PHRASES {
            assert!(
                !lower.contains(phrase),
                "{context}: checklist item {:?} contains forbidden phrase {:?} in {:?}",
                item.assumption,
                phrase,
                item.explanation
            );
        }
    }
}

/// Assert `cell` is a finite `PValue` with no significance stars (`"ns"` or empty).
pub fn assert_p_stars_ns(cell: &ResultCell, ctx: &str) {
    match cell {
        ResultCell::PValue { raw, stars, .. } => {
            assert!(raw.is_finite(), "{ctx}: raw P must be finite");
            assert!(!stars.contains('*') && (stars == "ns" || stars.is_empty()), "{ctx}: expected non-starred P cell for P={raw}, got `{stars}`");
        }
        other => panic!("{ctx}: expected PValue cell, got {other:?}"),
    }
}

// ============================================================================
// Table & DataSheet Builders
// ============================================================================

/// Build an unpaired `Column` [`DataSheet`] from `(title, values)` slices.
pub fn col_sheet(id: &str, cols: &[(&str, &[f64])]) -> DataSheet {
    col_sheet_hint(id, ColumnDesignHint::UnpairedReplicates, cols)
}

/// Build a `Column` [`DataSheet`] with an explicit [`ColumnDesignHint`].
pub fn col_sheet_hint(id: &str, hint: ColumnDesignHint, cols: &[(&str, &[f64])]) -> DataSheet {
    let rows = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(1).max(1);
    let mut t = ColumnTable::new(hint, cols.len(), rows).unwrap();
    for (c, (title, vals)) in cols.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            t.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Column(t)).unwrap()
}

/// Build a `Column` [`DataSheet`] with optional numeric cells (missing values left empty).
pub fn col_sheet_opts(id: &str, hint: ColumnDesignHint, cols: &[(&str, &[Option<f64>])]) -> DataSheet {
    let rows = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(1).max(1);
    let mut t = ColumnTable::new(hint, cols.len(), rows).unwrap();
    for (c, (title, vals)) in cols.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
        for (r, v) in vals.iter().enumerate() {
            if let Some(num) = v {
                t.data_sets[c].cells[r][0] = Cell::number(*num);
            }
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Column(t)).unwrap()
}

/// Build a `Column` [`DataSheet`] from arbitrary [`Cell`] slices.
pub fn col_sheet_cells(id: &str, hint: ColumnDesignHint, cols: &[(&str, &[Cell])]) -> DataSheet {
    let rows = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(1).max(1);
    let mut t = ColumnTable::new(hint, cols.len(), rows).unwrap();
    for (c, (title, cells)) in cols.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
        for (r, cell) in cells.iter().enumerate() {
            t.data_sets[c].cells[r][0] = cell.clone();
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Column(t)).unwrap()
}

/// Build a pre-summarized `Column` [`DataSheet`] with the given [`SubcolumnMode`].
pub fn presum_col_sheet(id: &str, mode: SubcolumnMode, cols: &[(&str, &[&[f64]])]) -> DataSheet {
    let rows = cols.iter().map(|(_, r)| r.len()).max().unwrap_or(1).max(1);
    let mut t = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, mode, cols.len(), rows).unwrap();
    for (c, (title, row_slices)) in cols.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
        for (r, sub) in row_slices.iter().enumerate() {
            for (s, &v) in sub.iter().enumerate() {
                t.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Column(t)).unwrap()
}

/// Build a `Grouped` [`DataSheet`] from row titles and per-column replicate slices.
pub fn grouped_sheet(id: &str, mode: SubcolumnMode, row_titles: &[&str], cols: &[(&str, &[&[f64]])]) -> DataSheet {
    let n_rows = row_titles.len().max(1);
    let mut t = GroupedTable::new(mode, cols.len(), n_rows).unwrap();
    t.row_titles = row_titles.iter().map(|s| (*s).to_owned()).collect();
    for (c, (title, rows)) in cols.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
        for (r, reps) in rows.iter().enumerate() {
            for (s, &v) in reps.iter().enumerate() {
                t.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Grouped(t)).unwrap()
}

/// Build a `Grouped` [`DataSheet`] populated by a `(col, row, subcol) -> Option<f64>` closure.
pub fn grouped_sheet_fill(id: &str, n_sets: usize, n_rows: usize, subs: usize, fill: impl Fn(usize, usize, usize) -> Option<f64>) -> DataSheet {
    let mut t = GroupedTable::new(SubcolumnMode::RawReplicates(subs), n_sets, n_rows).unwrap();
    for (c, ds) in t.data_sets.iter_mut().enumerate().take(n_sets) {
        for (r, row) in ds.cells.iter_mut().enumerate().take(n_rows) {
            for (s, cell) in row.iter_mut().enumerate().take(subs) {
                if let Some(v) = fill(c, r, s) {
                    *cell = Cell::number(v);
                }
            }
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Grouped(t)).unwrap()
}

/// Build a `Grouped` [`DataSheet`] with explicit factor titles and `(sub, col, row, y)` entries.
pub fn grouped_sheet_entries(
    id: &str,
    row_factor: &str,
    col_factor: &str,
    row_titles: &[&str],
    col_titles: &[&str],
    n_reps: usize,
    entries: &[(usize, usize, usize, f64)],
) -> DataSheet {
    let mut t = GroupedTable::new(SubcolumnMode::RawReplicates(n_reps), col_titles.len(), row_titles.len()).unwrap();
    t.row_factor_title = row_factor.to_owned();
    t.column_factor_title = col_factor.to_owned();
    t.row_titles = row_titles.iter().map(|s| (*s).to_owned()).collect();
    for (c, title) in col_titles.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
    }
    for &(s, c, r, y) in entries {
        t.data_sets[c].cells[r][s] = Cell::number(y);
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Grouped(t)).unwrap()
}

/// Build a single-series `XY` [`DataSheet`] from `x` and `y` slices.
pub fn xy_sheet(id: &str, x: &[f64], y: &[f64]) -> DataSheet {
    xy_multi_sheet(id, x, &[("Y", y)])
}

/// Build a multi-series single-replicate `XY` [`DataSheet`].
pub fn xy_multi_sheet(id: &str, x: &[f64], ys: &[(&str, &[f64])]) -> DataSheet {
    let n = x.len().max(1);
    let mut t = XyTable::new(SubcolumnMode::Single, ys.len(), n).unwrap();
    t.x_title = String::from("X");
    for (r, &xv) in x.iter().enumerate() {
        t.set_x_cell(r, Cell::number(xv)).unwrap();
    }
    for (c, (title, vals)) in ys.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
        for (r, &yv) in vals.iter().enumerate() {
            t.data_sets[c].cells[r][0] = Cell::number(yv);
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Xy(t)).unwrap()
}

/// Build a replicate `XY` [`DataSheet`] with the given [`SubcolumnMode`].
pub fn xy_rep_sheet(id: &str, mode: SubcolumnMode, x: &[f64], ys: &[(&str, &[&[f64]])]) -> DataSheet {
    let n = x.len().max(1);
    let mut t = XyTable::new(mode, ys.len(), n).unwrap();
    t.x_title = String::from("X");
    for (r, &xv) in x.iter().enumerate() {
        t.set_x_cell(r, Cell::number(xv)).unwrap();
    }
    for (c, (title, rows)) in ys.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
        for (r, reps) in rows.iter().enumerate() {
            for (s, &yv) in reps.iter().enumerate() {
                t.data_sets[c].cells[r][s] = Cell::number(yv);
            }
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Xy(t)).unwrap()
}

/// Build a `MultipleVariables` [`DataSheet`] from numeric columns.
pub fn mv_num_sheet(id: &str, cols: &[(&str, &[f64])]) -> DataSheet {
    let n = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(1).max(1);
    let mut t = MultipleVariablesTable::new(cols.len(), n).unwrap();
    for (c, (title, vals)) in cols.iter().enumerate() {
        t.variables[c].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            t.variables[c].cells[r] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::MultipleVariables(t)).unwrap()
}

/// Build a `MultipleVariables` [`DataSheet`] with optional numeric cells.
pub fn mv_opt_sheet(id: &str, cols: &[(&str, &[Option<f64>])]) -> DataSheet {
    let n = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(1).max(1);
    let mut t = MultipleVariablesTable::new(cols.len(), n).unwrap();
    for (c, (title, vals)) in cols.iter().enumerate() {
        t.variables[c].title = (*title).to_owned();
        for (r, v) in vals.iter().enumerate() {
            if let Some(num) = v {
                t.variables[c].cells[r] = Cell::number(*num);
            }
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::MultipleVariables(t)).unwrap()
}

/// Build a `MultipleVariables` [`DataSheet`] with explicit variable roles and [`Cell`] slices.
pub fn mv_cells_sheet(id: &str, cols: &[(&str, Option<VariableRole>, &[Cell])]) -> DataSheet {
    let n = cols.iter().map(|(_, _, v)| v.len()).max().unwrap_or(1).max(1);
    let mut t = MultipleVariablesTable::new(cols.len(), n).unwrap();
    for (c, (title, role, cells)) in cols.iter().enumerate() {
        t.variables[c].title = (*title).to_owned();
        for (r, cell) in cells.iter().enumerate() {
            t.variables[c].cells[r] = cell.clone();
        }
        if let Some(rl) = role {
            t.variables[c].lock_role(*rl);
        } else {
            t.variables[c].refresh_inferred_role();
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::MultipleVariables(t)).unwrap()
}

/// Build a `Contingency` [`DataSheet`] from integer count rows.
pub fn contingency_sheet(id: &str, rows: &[&[u64]]) -> DataSheet {
    let n_rows = rows.len().max(1);
    let n_cols = rows.first().map_or(1, |r| r.len()).max(1);
    let mut t = ContingencyTable::new(n_cols, n_rows).unwrap();
    for (r, row) in rows.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            t.data_sets[c].cells[r][0] = Cell::number(v as f64);
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Contingency(t)).unwrap()
}

/// Build a single-column `PartsOfWhole` [`DataSheet`] from `(label, count)` pairs.
pub fn parts_sheet(id: &str, slices: &[(&str, f64)]) -> DataSheet {
    let labels: Vec<&str> = slices.iter().map(|(l, _)| *l).collect();
    let vals: Vec<f64> = slices.iter().map(|(_, v)| *v).collect();
    parts_multi_sheet(id, &labels, &[("Counts", &vals)])
}

/// Build a multi-column `PartsOfWhole` [`DataSheet`].
pub fn parts_multi_sheet(id: &str, labels: &[&str], cols: &[(&str, &[f64])]) -> DataSheet {
    let mut t = PartsOfWholeTable::new(cols.len(), labels.len()).unwrap();
    t.slice_labels = labels.iter().map(|s| (*s).to_owned()).collect();
    for (c, (title, vals)) in cols.iter().enumerate() {
        t.data_sets[c].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            t.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::PartsOfWhole(t)).unwrap()
}

/// Build a `Survival` [`DataSheet`] from per-cohort `(time, event)` pairs.
pub fn survival_sheet(id: &str, cohorts: &[(&str, &[(f64, bool)])]) -> DataSheet {
    let total: usize = cohorts.iter().map(|(_, rows)| rows.len()).sum();
    let mut t = SurvivalTable::new(cohorts.len(), total.max(1)).unwrap();
    let mut row = 0;
    for (c, (title, pairs)) in cohorts.iter().enumerate() {
        t.cohorts[c].title = (*title).to_owned();
        for &(time, ev) in *pairs {
            t.times[row] = Cell::number(time);
            t.cohorts[c].cells[row][0] = Cell::number(if ev { 1.0 } else { 0.0 });
            row += 1;
        }
    }
    DataSheet::new(SheetId::new(id), id, TableArchetype::Survival(t)).unwrap()
}

/// Build a [`NestedTable`] from `(group_title, &[subcluster_replicates])` slices.
pub fn nested_table(groups: &[(&str, &[&[f64]])]) -> NestedTable {
    let max_sub = groups.iter().map(|(_, s)| s.len()).max().unwrap_or(1).max(1);
    let max_rows = groups.iter().flat_map(|(_, s)| s.iter().map(|r| r.len())).max().unwrap_or(1).max(1);
    let mut t = NestedTable::new(groups.len(), max_sub, max_rows).unwrap();
    for (g, (title, subs)) in groups.iter().enumerate() {
        t.groups[g].title = (*title).to_owned();
        for (b, reps) in subs.iter().enumerate() {
            for (r, &v) in reps.iter().enumerate() {
                t.groups[g].cells[r][b] = Cell::number(v);
            }
        }
    }
    t
}

/// Build a `Nested` [`DataSheet`] from `(group_title, &[subcluster_replicates])` slices.
pub fn nested_sheet(id: &str, groups: &[(&str, &[&[f64]])]) -> DataSheet {
    DataSheet::new(SheetId::new(id), id, TableArchetype::Nested(nested_table(groups))).unwrap()
}

/// Convert `(time, event)` pairs into [`SurvivalObservation`] records.
pub fn obs(pairs: &[(f64, bool)]) -> Vec<SurvivalObservation> {
    pairs
        .iter()
        .enumerate()
        .map(|(row, &(time, ev))| SurvivalObservation { row, time, status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored } })
        .collect()
}

// ============================================================================
// Spec Constructors
// ============================================================================

/// Build an [`AnalysisSpec`] with the given ID, source sheet ID, and [`AnalysisKind`].
pub fn spec_for(id: &str, source: &str, kind: AnalysisKind) -> AnalysisSpec {
    AnalysisSpec::new(SheetId::new(id), SheetId::new(source), kind).unwrap()
}

/// Build an [`AnalysisSpec`] targeting `source` with explicit `selected_data_sets`.
pub fn spec_sel(source: &str, kind: AnalysisKind, sel: Vec<usize>) -> AnalysisSpec {
    let mut s = spec_for("res", source, kind);
    s.selected_data_sets = sel;
    s
}

/// Build an [`AnalysisSpec`] targeting `source` with confidence percentage `pct`.
pub fn spec_conf(source: &str, kind: AnalysisKind, pct: f64) -> AnalysisSpec {
    let mut s = spec_for("res", source, kind);
    s.set_confidence_percent(pct).unwrap();
    s
}

// ============================================================================
// Result Inspection Helpers
// ============================================================================

/// Look up a [`ResultTab`] by `id`, panicking with available tab IDs if missing.
pub fn tab_by_id<'a>(res: &'a ResultSheet, id: &str) -> &'a ResultTab {
    res.tabs.iter().find(|t| t.id == id).unwrap_or_else(|| panic!("missing tab `{id}` in {:?}", res.tabs.iter().map(|t| &t.id).collect::<Vec<_>>()))
}

/// Look up the first [`ResultTab`] matching `kind`, panicking if absent.
pub fn tab_by_kind(res: &ResultSheet, kind: ResultTabKind) -> &ResultTab {
    res.tabs.iter().find(|t| t.kind == kind).unwrap_or_else(|| panic!("missing tab kind `{kind:?}`"))
}

/// Look up an optional scalar entry by `key` and `data_set_index`.
pub fn scalar_opt(res: &ResultSheet, key: &str, ds: Option<usize>) -> Option<f64> {
    res.scalars.iter().find(|s| s.key == key && s.data_set_index == ds).map(|s| s.value)
}

/// Look up a required scalar entry by `key`.
pub fn scalar(res: &ResultSheet, key: &str) -> f64 {
    res.scalars.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing scalar `{key}`")).value
}

/// Look up a required scalar entry by `key` and `data_set_index`.
pub fn scalar_ds(res: &ResultSheet, key: &str, ds: Option<usize>) -> f64 {
    scalar_opt(res, key, ds).unwrap_or_else(|| panic!("missing scalar `{key}` (ds={ds:?})"))
}

/// Extract an `f64` from a numeric [`ResultCell`], panicking otherwise.
pub fn cell_num(cell: &ResultCell) -> f64 {
    cell.as_f64().unwrap_or_else(|| panic!("expected Number or Integer cell, got {cell:?}"))
}

/// Extract the raw *P* value from a [`ResultCell::PValue`], panicking otherwise.
pub fn cell_p(cell: &ResultCell) -> f64 {
    match cell {
        ResultCell::PValue { raw, .. } => *raw,
        other => panic!("expected PValue cell, got {other:?}"),
    }
}

/// Extract `(raw, stars)` from a [`ResultCell::PValue`], panicking otherwise.
pub fn cell_p_stars(cell: &ResultCell) -> (f64, &str) {
    match cell {
        ResultCell::PValue { raw, stars, .. } => (*raw, stars.as_str()),
        other => panic!("expected PValue cell, got {other:?}"),
    }
}

/// Extract finite `(lower, upper)` bounds from a [`ResultCell::ConfidenceInterval`], panicking otherwise.
pub fn cell_ci_finite(cell: &ResultCell) -> (f64, f64) {
    match cell {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => (*lo, *hi),
        other => panic!("expected finite ConfidenceInterval cell, got {other:?}"),
    }
}

/// Extract the string slice from a [`ResultCell::Text`], panicking otherwise.
pub fn cell_text(cell: &ResultCell) -> &str {
    match cell {
        ResultCell::Text(s) => s.as_str(),
        other => panic!("expected Text cell, got {other:?}"),
    }
}

/// Extract the boolean value from a [`ResultCell::Boolean`], panicking otherwise.
pub fn cell_bool(cell: &ResultCell) -> bool {
    match cell {
        ResultCell::Boolean(b) => *b,
        other => panic!("expected Boolean cell, got {other:?}"),
    }
}

/// Find the row index of `label` in `tab.row_labels`, panicking if missing.
pub fn row_idx(tab: &ResultTab, label: &str) -> usize {
    tab.row_labels.iter().position(|r| r == label).unwrap_or_else(|| panic!("missing row `{label}` in tab `{}`: {:?}", tab.id, tab.row_labels))
}

/// Return the [`ResultCell`] at `(label, col)` in `tab`.
pub fn row_cell<'a>(tab: &'a ResultTab, label: &str, col: usize) -> &'a ResultCell {
    &tab.rows[row_idx(tab, label)][col]
}

/// Return whether `res.checklist` has an item with `status` matching `substr`.
pub fn has_checklist(res: &ResultSheet, substr: &str, status: ChecklistStatus) -> bool {
    res.checklist.iter().any(|c| c.status == status && (c.assumption.contains(substr) || c.explanation.contains(substr)))
}

/// Return whether `res` reports ignored non-numeric text values in both checklist and footnote.
pub fn has_ignored_text_warn(res: &ResultSheet) -> bool {
    let cl = res.checklist.iter().any(|c| {
        c.status == ChecklistStatus::Warn && c.assumption == "Numeric input validation" && c.explanation.contains("Non-numeric values ignored:")
    });
    let fn_note = res.tabs.first().is_some_and(|t| t.footnotes.iter().any(|f| f.contains("Non-numeric values ignored:")));
    cl && fn_note
}

/// Return whether `res` reports listwise complete-case row alignment in both checklist and footnote.
pub fn has_listwise_info(res: &ResultSheet) -> bool {
    let cl = res.checklist.iter().any(|c| c.status == ChecklistStatus::Info && c.assumption == "Complete-case row alignment");
    let fn_note = res.tabs.first().is_some_and(|t| t.footnotes.iter().any(|f| f.contains("complete-case listwise alignment")));
    cl && fn_note
}
