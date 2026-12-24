//! Reusable tabular and info data-layer comparison helpers for `.pzfx` round-trip and re-export
//! fidelity verification (§4.3 / §6.2).

use curvebook_doc::{
    Cell, CellValue, ConstantValue, DataSetColumn, DataSheet, FloatingNote, InfoSheet, ProjectDocument, SheetId, TableArchetype, VariableRole,
    XColumnMode,
};

use crate::richtext::color_to_pzfx_highlighted;

/// Single discrepancy recorded by [`compare_pzfx_data_layer`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PzfxDataLayerDifference {
    pub location: String,
    pub expected: String,
    pub actual: String,
}

/// Normalized tabular and info data-layer comparison result for `.pzfx` round-trip and re-export
/// fidelity verification (§4.3, §6.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PzfxDataLayerDiff {
    pub tables_compared: usize,
    pub cells_compared: usize,
    pub info_sheets_compared: usize,
    pub differences: Vec<PzfxDataLayerDifference>,
}

impl PzfxDataLayerDiff {
    /// `true` when zero data-layer discrepancies were detected.
    #[must_use]
    pub fn is_identical(&self) -> bool {
        self.differences.is_empty()
    }

    fn push(&mut self, location: impl Into<String>, expected: impl Into<String>, actual: impl Into<String>) {
        self.differences.push(PzfxDataLayerDifference { location: location.into(), expected: expected.into(), actual: actual.into() });
    }
}

/// Compare the representable tabular data layer, exclusions, display metadata, floating notes,
/// info sheets, and active selection between `expected` and `actual` (§4.3 / §6.2).
#[must_use]
pub fn compare_pzfx_data_layer(expected: &ProjectDocument, actual: &ProjectDocument) -> PzfxDataLayerDiff {
    let mut diff = PzfxDataLayerDiff::default();

    if expected.data_sheets.len() != actual.data_sheets.len() {
        diff.push("data_sheets.len", expected.data_sheets.len().to_string(), actual.data_sheets.len().to_string());
    }
    for (idx, (exp_ds, act_ds)) in expected.data_sheets.iter().zip(actual.data_sheets.iter()).enumerate() {
        diff.tables_compared += 1;
        compare_data_sheet(idx, exp_ds, act_ds, &mut diff);
    }

    if expected.info_sheets.len() != actual.info_sheets.len() {
        diff.push("info_sheets.len", expected.info_sheets.len().to_string(), actual.info_sheets.len().to_string());
    }
    for (idx, (exp_info, act_info)) in expected.info_sheets.iter().zip(actual.info_sheets.iter()).enumerate() {
        diff.info_sheets_compared += 1;
        compare_info_sheet(idx, exp_info, act_info, &mut diff);
    }

    if let Some(exp_active) = &expected.active_sheet_id
        && (expected.data_sheet(exp_active).is_some() || expected.info_sheet(exp_active).is_some())
        && actual.active_sheet_id.as_ref() != Some(exp_active)
    {
        diff.push("active_sheet_id", exp_active.as_str(), actual.active_sheet_id.as_ref().map_or("<none>", SheetId::as_str));
    }

    diff
}

fn compare_data_sheet(idx: usize, exp: &DataSheet, act: &DataSheet, diff: &mut PzfxDataLayerDiff) {
    let prefix = format!("data[{idx}:{}]", exp.id);
    if exp.id != act.id {
        diff.push(format!("{prefix}.id"), exp.id.as_str(), act.id.as_str());
    }
    if exp.title != act.title {
        diff.push(format!("{prefix}.title"), &exp.title, &act.title);
    }
    if exp.kind() != act.kind() {
        diff.push(format!("{prefix}.kind"), format!("{:?}", exp.kind()), format!("{:?}", act.kind()));
        return;
    }

    compare_floating_notes(&prefix, &exp.floating_notes, &act.floating_notes, diff);
    if let Some(exp_color) = exp.color_tag {
        let (exp_hl, _) = color_to_pzfx_highlighted(exp_color);
        let act_hl = act.color_tag.map(|c| color_to_pzfx_highlighted(c).0);
        if act_hl != Some(exp_hl) {
            diff.push(format!("{prefix}.color_tag"), exp_hl, act_hl.unwrap_or("<none>"));
        }
    }

    match (&exp.archetype, &act.archetype) {
        (TableArchetype::Xy(e), TableArchetype::Xy(a)) => compare_xy_table(&prefix, e, a, diff),
        (TableArchetype::Column(e), TableArchetype::Column(a)) => {
            if e.subcolumn_mode != a.subcolumn_mode {
                diff.push(format!("{prefix}.subcolumn_mode"), format!("{:?}", e.subcolumn_mode), format!("{:?}", a.subcolumn_mode));
            }
            compare_row_titles(&prefix, &e.row_titles, &a.row_titles, diff);
            compare_dataset_columns(&prefix, &e.data_sets, &a.data_sets, diff);
        }
        (TableArchetype::Grouped(e), TableArchetype::Grouped(a)) => {
            if e.subcolumn_mode != a.subcolumn_mode {
                diff.push(format!("{prefix}.subcolumn_mode"), format!("{:?}", e.subcolumn_mode), format!("{:?}", a.subcolumn_mode));
            }
            compare_row_titles(&prefix, &e.row_titles, &a.row_titles, diff);
            compare_dataset_columns(&prefix, &e.data_sets, &a.data_sets, diff);
        }
        (TableArchetype::Contingency(e), TableArchetype::Contingency(a)) => {
            compare_row_titles(&prefix, &e.row_titles, &a.row_titles, diff);
            compare_dataset_columns(&prefix, &e.data_sets, &a.data_sets, diff);
        }
        (TableArchetype::Survival(e), TableArchetype::Survival(a)) => compare_survival_table(&prefix, e, a, diff),
        (TableArchetype::PartsOfWhole(e), TableArchetype::PartsOfWhole(a)) => {
            compare_row_titles(&prefix, &e.slice_labels, &a.slice_labels, diff);
            compare_dataset_columns(&prefix, &e.data_sets, &a.data_sets, diff);
        }
        (TableArchetype::MultipleVariables(e), TableArchetype::MultipleVariables(a)) => compare_mv_table(&prefix, e, a, diff),
        (TableArchetype::Nested(e), TableArchetype::Nested(a)) => compare_nested_table(&prefix, e, a, diff),
        _ => {}
    }
}

fn compare_xy_table(prefix: &str, e: &curvebook_doc::XyTable, a: &curvebook_doc::XyTable, diff: &mut PzfxDataLayerDiff) {
    if e.x_title != a.x_title {
        diff.push(format!("{prefix}.x_title"), &e.x_title, &a.x_title);
    }
    if let Some(dec) = e.x_display_decimals
        && a.x_display_decimals != Some(dec)
    {
        diff.push(format!("{prefix}.x_display_decimals"), dec.to_string(), format!("{:?}", a.x_display_decimals));
    }
    if e.y_subcolumn_mode != a.y_subcolumn_mode {
        diff.push(format!("{prefix}.y_subcolumn_mode"), format!("{:?}", e.y_subcolumn_mode), format!("{:?}", a.y_subcolumn_mode));
    }
    let x_mode_matches = match (&e.x_mode, &a.x_mode) {
        (XColumnMode::GeneratedSequence { .. }, _) => true,
        (XColumnMode::DateOrElapsedTime { unit_label: e_unit }, XColumnMode::DateOrElapsedTime { unit_label: a_unit }) => {
            e_unit == a_unit || (e_unit != &e.x_title && a_unit == &e.x_title)
        }
        _ => e.x_mode == a.x_mode,
    };
    if !x_mode_matches {
        diff.push(format!("{prefix}.x_mode"), format!("{:?}", e.x_mode), format!("{:?}", a.x_mode));
    }
    compare_row_titles(prefix, &e.row_titles, &a.row_titles, diff);
    let rows = e.row_count().max(a.row_count());
    let x_subs = match &e.x_mode {
        XColumnMode::GeneratedSequence { .. } => 1,
        other => other.subcolumn_count(),
    };
    for r in 0..rows {
        for s in 0..x_subs {
            let e_cell = match &e.x_mode {
                XColumnMode::GeneratedSequence { .. } => e.materialized_x_cell_at(r),
                _ => e.x_cells.get(r).and_then(|row| row.get(s)).cloned().unwrap_or_else(Cell::empty),
            };
            let a_cell = a.x_cells.get(r).and_then(|row| row.get(s)).cloned().unwrap_or_else(Cell::empty);
            compare_cell(&format!("{prefix}.x[{r}][{s}]"), &e_cell, &a_cell, diff);
        }
    }
    compare_dataset_columns(prefix, &e.data_sets, &a.data_sets, diff);
}

fn compare_survival_table(prefix: &str, e: &curvebook_doc::SurvivalTable, a: &curvebook_doc::SurvivalTable, diff: &mut PzfxDataLayerDiff) {
    if e.time_title != a.time_title {
        diff.push(format!("{prefix}.time_title"), &e.time_title, &a.time_title);
    }
    compare_row_titles(prefix, &e.row_titles, &a.row_titles, diff);
    let rows = e.times.len().max(a.times.len());
    for r in 0..rows {
        let e_cell = e.times.get(r).cloned().unwrap_or_else(Cell::empty);
        let a_cell = a.times.get(r).cloned().unwrap_or_else(Cell::empty);
        compare_cell(&format!("{prefix}.time[{r}]"), &e_cell, &a_cell, diff);
    }
    compare_dataset_columns(prefix, &e.cohorts, &a.cohorts, diff);
}

fn compare_mv_table(
    prefix: &str,
    e: &curvebook_doc::MultipleVariablesTable,
    a: &curvebook_doc::MultipleVariablesTable,
    diff: &mut PzfxDataLayerDiff,
) {
    compare_row_titles(prefix, &e.row_titles, &a.row_titles, diff);
    if e.variables.len() != a.variables.len() {
        diff.push(format!("{prefix}.variables.len"), e.variables.len().to_string(), a.variables.len().to_string());
    }
    for (c, (ev, av)) in e.variables.iter().zip(a.variables.iter()).enumerate() {
        if ev.title != av.title {
            diff.push(format!("{prefix}.var[{c}].title"), &ev.title, &av.title);
        }
        if let Some(dec) = ev.display_decimals
            && av.display_decimals != Some(dec)
        {
            diff.push(format!("{prefix}.var[{c}].display_decimals"), dec.to_string(), format!("{:?}", av.display_decimals));
        }
        if matches!(ev.role, VariableRole::Continuous | VariableRole::Categorical) && ev.role != av.role {
            diff.push(format!("{prefix}.var[{c}].role"), format!("{:?}", ev.role), format!("{:?}", av.role));
        }
        let rows = ev.cells.len().max(av.cells.len());
        for r in 0..rows {
            let e_cell = ev.cells.get(r).cloned().unwrap_or_else(Cell::empty);
            let a_cell = av.cells.get(r).cloned().unwrap_or_else(Cell::empty);
            compare_cell(&format!("{prefix}.var[{c}][{r}]"), &e_cell, &a_cell, diff);
        }
    }
}

fn compare_nested_table(prefix: &str, e: &curvebook_doc::NestedTable, a: &curvebook_doc::NestedTable, diff: &mut PzfxDataLayerDiff) {
    compare_row_titles(prefix, &e.row_titles, &a.row_titles, diff);
    if e.groups.len() != a.groups.len() {
        diff.push(format!("{prefix}.groups.len"), e.groups.len().to_string(), a.groups.len().to_string());
    }
    for (g, (eg, ag)) in e.groups.iter().zip(a.groups.iter()).enumerate() {
        if eg.title != ag.title {
            diff.push(format!("{prefix}.group[{g}].title"), &eg.title, &ag.title);
        }
        if eg.subcolumn_titles != ag.subcolumn_titles {
            diff.push(format!("{prefix}.group[{g}].subcolumn_titles"), format!("{:?}", eg.subcolumn_titles), format!("{:?}", ag.subcolumn_titles));
        }
        let rows = eg.cells.len().max(ag.cells.len());
        let subs = eg.biological_unit_count().max(ag.biological_unit_count());
        for r in 0..rows {
            for s in 0..subs {
                let e_cell = eg.cells.get(r).and_then(|row| row.get(s)).cloned().unwrap_or_else(Cell::empty);
                let a_cell = ag.cells.get(r).and_then(|row| row.get(s)).cloned().unwrap_or_else(Cell::empty);
                compare_cell(&format!("{prefix}.group[{g}][{r}][{s}]"), &e_cell, &a_cell, diff);
            }
        }
    }
}

fn compare_dataset_columns(prefix: &str, exp_cols: &[DataSetColumn], act_cols: &[DataSetColumn], diff: &mut PzfxDataLayerDiff) {
    if exp_cols.len() != act_cols.len() {
        diff.push(format!("{prefix}.cols.len"), exp_cols.len().to_string(), act_cols.len().to_string());
    }
    for (c, (ec, ac)) in exp_cols.iter().zip(act_cols.iter()).enumerate() {
        if ec.title != ac.title {
            diff.push(format!("{prefix}.col[{c}].title"), &ec.title, &ac.title);
        }
        if !ec.subcolumn_titles.is_empty() && ec.subcolumn_titles != ac.subcolumn_titles {
            diff.push(format!("{prefix}.col[{c}].subcolumn_titles"), format!("{:?}", ec.subcolumn_titles), format!("{:?}", ac.subcolumn_titles));
        }
        if let Some(dec) = ec.display_decimals
            && ac.display_decimals != Some(dec)
        {
            diff.push(format!("{prefix}.col[{c}].display_decimals"), dec.to_string(), format!("{:?}", ac.display_decimals));
        }
        let rows = ec.row_count().max(ac.row_count());
        let subs = ec.subcolumn_count().max(ac.subcolumn_count());
        for r in 0..rows {
            for s in 0..subs {
                let e_cell = ec.cell(r, s).cloned().unwrap_or_else(Cell::empty);
                let a_cell = ac.cell(r, s).cloned().unwrap_or_else(Cell::empty);
                compare_cell(&format!("{prefix}.col[{c}][{r}][{s}]"), &e_cell, &a_cell, diff);
            }
        }
    }
}

fn compare_row_titles(prefix: &str, exp: &[String], act: &[String], diff: &mut PzfxDataLayerDiff) {
    let rows = exp.len().max(act.len());
    for r in 0..rows {
        let e = exp.get(r).map_or("", String::as_str);
        let a = act.get(r).map_or("", String::as_str);
        if e != a {
            diff.push(format!("{prefix}.row_title[{r}]"), e, a);
        }
    }
}

fn compare_floating_notes(prefix: &str, exp: &[FloatingNote], act: &[FloatingNote], diff: &mut PzfxDataLayerDiff) {
    let exp_non_empty: Vec<&FloatingNote> = exp.iter().filter(|n| !n.body_markdown.trim().is_empty()).collect();
    let act_non_empty: Vec<&FloatingNote> = act.iter().filter(|n| !n.body_markdown.trim().is_empty()).collect();
    if exp_non_empty.len() != act_non_empty.len() {
        diff.push(format!("{prefix}.floating_notes.len"), exp_non_empty.len().to_string(), act_non_empty.len().to_string());
        return;
    }
    for (idx, (en, an)) in exp_non_empty.iter().zip(act_non_empty.iter()).enumerate() {
        if en.body_markdown.trim() != an.body_markdown.trim() {
            diff.push(format!("{prefix}.floating_notes[{idx}].body"), en.body_markdown.trim(), an.body_markdown.trim());
        }
    }
}

fn compare_info_sheet(idx: usize, exp: &InfoSheet, act: &InfoSheet, diff: &mut PzfxDataLayerDiff) {
    let prefix = format!("info[{idx}:{}]", exp.id);
    if exp.id != act.id {
        diff.push(format!("{prefix}.id"), exp.id.as_str(), act.id.as_str());
    }
    if exp.title != act.title {
        diff.push(format!("{prefix}.title"), &exp.title, &act.title);
    }
    if exp.notes_markdown.trim() != act.notes_markdown.trim() {
        diff.push(format!("{prefix}.notes_markdown"), exp.notes_markdown.trim(), act.notes_markdown.trim());
    }
    if exp.constants.len() != act.constants.len() {
        diff.push(format!("{prefix}.constants.len"), exp.constants.len().to_string(), act.constants.len().to_string());
    }
    for (c_idx, (ec, ac)) in exp.constants.iter().zip(act.constants.iter()).enumerate() {
        if ec.name != ac.name {
            diff.push(format!("{prefix}.constant[{c_idx}].name"), &ec.name, &ac.name);
        }
        if !constant_values_equal(&ec.value, &ac.value) {
            diff.push(format!("{prefix}.constant[{c_idx}].value"), format!("{:?}", ec.value), format!("{:?}", ac.value));
        }
    }
}

fn compare_cell(location: &str, exp: &Cell, act: &Cell, diff: &mut PzfxDataLayerDiff) {
    diff.cells_compared += 1;
    if exp.excluded != act.excluded {
        diff.push(format!("{location}.excluded"), exp.excluded.to_string(), act.excluded.to_string());
    }
    if !cell_values_equal(&exp.value, &act.value) {
        diff.push(location, format!("{:?}", exp.value), format!("{:?}", act.value));
    }
}

fn cell_values_equal(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Empty, CellValue::Empty) => true,
        (CellValue::Number(x), CellValue::Number(y)) => floats_close(*x, *y),
        (CellValue::Text(x), CellValue::Text(y)) => x == y,
        _ => false,
    }
}

fn constant_values_equal(a: &ConstantValue, b: &ConstantValue) -> bool {
    match (a, b) {
        (ConstantValue::Empty, ConstantValue::Empty) => true,
        (ConstantValue::Number(x), ConstantValue::Number(y)) => floats_close(*x, *y),
        (ConstantValue::Date(x), ConstantValue::Date(y)) => x == y,
        (ConstantValue::Text(x), ConstantValue::Text(y)) => x.trim() == y.trim(),
        _ => false,
    }
}

pub(crate) fn floats_close(a: f64, b: f64) -> bool {
    let (a, b) = (if a == 0.0 { 0.0 } else { a }, if b == 0.0 { 0.0 } else { b });
    a == b || (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
}
