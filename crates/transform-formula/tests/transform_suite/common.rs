#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{Cell, CellValue, ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, InfoSheet, MultipleVariablesTable, TableArchetype};
use curvebook_testkit::assert_close;
use curvebook_transform_formula::{FormulaValue, evaluate_formula_for_sheet};

pub fn assert_approx(actual: f64, expected: f64, tol: f64) {
    assert_close(actual, expected, tol, "value");
}

pub fn num(v: f64) -> Cell {
    Cell::number(v)
}

pub fn excl(v: f64) -> Cell {
    Cell::excluded_number(v)
}

pub fn txt(s: &str) -> Cell {
    Cell::text(s)
}

pub fn empty() -> Cell {
    Cell::empty()
}

pub fn as_mv(sheet: &DataSheet) -> &MultipleVariablesTable {
    match &sheet.archetype {
        TableArchetype::MultipleVariables(t) => t,
        other => panic!("expected MultipleVariables, got {:?}", other.kind()),
    }
}

pub fn as_mv_mut(sheet: &mut DataSheet) -> &mut MultipleVariablesTable {
    match &mut sheet.archetype {
        TableArchetype::MultipleVariables(t) => t,
        other => panic!("expected MultipleVariables, got {:?}", other.kind()),
    }
}

pub fn sheet(id: &str, archetype: TableArchetype) -> DataSheet {
    DataSheet::new(id, format!("Sheet {id}"), archetype).unwrap()
}

pub fn col_empty(id: &str, n_cols: usize, n_rows: usize) -> DataSheet {
    sheet(id, TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, n_cols, n_rows).unwrap()))
}

pub fn col_sheet(id: &str, cols: &[(&str, &[Cell])]) -> DataSheet {
    let n_rows = cols.first().map_or(0, |(_, cells)| cells.len());
    let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols.len().max(1), n_rows).unwrap();
    for (c, (title, cells)) in cols.iter().enumerate() {
        tbl.data_sets[c].title = (*title).to_owned();
        for (r, cell) in cells.iter().enumerate() {
            tbl.data_sets[c].cells[r][0] = cell.clone();
        }
    }
    sheet(id, TableArchetype::Column(tbl))
}

pub fn col_nums(id: &str, cols: &[(&str, &[f64])]) -> DataSheet {
    let owned: Vec<(&str, Vec<Cell>)> = cols.iter().map(|&(t, vs)| (t, vs.iter().copied().map(Cell::number).collect())).collect();
    let refs: Vec<(&str, &[Cell])> = owned.iter().map(|(t, cs)| (*t, cs.as_slice())).collect();
    col_sheet(id, &refs)
}

pub fn mv_table(cols: &[(&str, &[Cell])]) -> MultipleVariablesTable {
    let n_rows = cols.first().map_or(0, |(_, cells)| cells.len());
    let mut mv = MultipleVariablesTable::new(cols.len(), n_rows).unwrap();
    for (c, (title, cells)) in cols.iter().enumerate() {
        if !title.is_empty() {
            mv.variables[c].title = (*title).to_owned();
        }
        mv.variables[c].cells = cells.to_vec().into();
    }
    mv
}

pub fn mv_sheet(id: &str, cols: &[(&str, &[Cell])]) -> DataSheet {
    sheet(id, TableArchetype::MultipleVariables(mv_table(cols)))
}

pub fn mv_empty(id: &str, n_vars: usize, n_rows: usize) -> DataSheet {
    sheet(id, TableArchetype::MultipleVariables(MultipleVariablesTable::new(n_vars, n_rows).unwrap()))
}

pub fn info_with_numbers(id: &str, entries: &[(&str, f64)]) -> InfoSheet {
    let mut info = InfoSheet::new_preseeded(id, format!("Info {id}")).unwrap();
    for &(k, v) in entries {
        info.set_constant(k, ConstantValue::Number(v), None).unwrap();
    }
    info
}

#[derive(Clone, Copy, Debug)]
pub enum ExpectVal {
    Num(f64),
    Missing,
}

pub type RowCheck = (usize, ExpectVal);
pub type FormulaInfoCase<'a> = (&'a str, bool, &'a [RowCheck]);

pub fn assert_formula_rows(sheet: &DataSheet, info: Option<&InfoSheet>, expr: &str, checks: &[RowCheck], tol: f64) {
    let out = evaluate_formula_for_sheet(expr, sheet, info).unwrap_or_else(|e| panic!("formula `{expr}` failed: {e:?}"));
    for &(row, expected) in checks {
        match expected {
            ExpectVal::Num(v) => {
                let got = out[row].as_finite_f64().unwrap_or_else(|| panic!("`{expr}` row {row}: expected {v}, got {:?}", out[row]));
                assert_close(got, v, tol, &format!("`{expr}` row {row}"));
            }
            ExpectVal::Missing => assert_eq!(out[row], FormulaValue::Missing, "`{expr}` row {row}: expected Missing"),
        }
    }
}

pub fn assert_formula_first(sheet: &DataSheet, info: Option<&InfoSheet>, expr: &str, expected: ExpectVal, tol: f64) {
    assert_formula_rows(sheet, info, expr, &[(0, expected)], tol);
}

#[allow(dead_code)]
fn _keep_cell_value_used(_: &CellValue) {}
