//! Lossless round-trip, preview-to-execution parity, and row/value conservation invariants
//! for `mv_pivot.rs` (`R28.10`).

use curvebook_doc::{
    Cell, CellValue, DataSheet, ExtractColumnRef, ExtractRoleBindings, MultipleVariablesTable, SheetId, TableArchetype, TableKind, VariableRole,
};
use curvebook_math::rng::DeterministicRng;
use curvebook_math::sum::sum;
use curvebook_testkit::assert_approx_eq;
use curvebook_transform::{
    MvPivotOptions, TargetArchetypeKind, convert_datasheet_archetype, execute_mv_pivot, mv_pivot_plan_bound_cols, preview_mv_extract_shape,
    resolve_mv_pivot_plan,
};

fn build_mv_table(cols: &[(&str, VariableRole, &[Cell])]) -> MultipleVariablesTable {
    let n_rows = cols.iter().map(|(_, _, cells)| cells.len()).max().unwrap_or(0);
    let mut mv = MultipleVariablesTable::new(cols.len(), n_rows).unwrap();
    for (c, &(title, role, cells)) in cols.iter().enumerate() {
        mv.variables[c].title = title.to_owned();
        mv.variables[c].role = role;
        mv.variables[c].role_inferred = false;
        mv.variables[c].cells = cells.to_vec().into();
    }
    mv
}

fn permute_mv_rows(mv: &MultipleVariablesTable, seed: u64) -> MultipleVariablesTable {
    let n_rows = mv.variables.iter().map(|v| v.cells.len()).max().unwrap_or(0);
    let mut order: Vec<usize> = (0..n_rows).collect();
    DeterministicRng::from_seed(seed).shuffle(&mut order);

    let mut out = mv.clone();
    for var in &mut out.variables {
        let orig = var.cells.clone();
        var.cells = order.iter().map(|&r| orig.get(r).cloned().unwrap_or_default()).collect();
    }
    if !out.row_titles.is_empty() {
        let orig_titles = out.row_titles.clone();
        out.row_titles = order.iter().map(|&r| orig_titles.get(r).cloned().unwrap_or_default()).collect();
    }
    out
}

fn collect_numeric_cells(archetype: &TableArchetype) -> Vec<(f64, bool)> {
    let mut vals = Vec::new();
    match archetype {
        TableArchetype::Column(t) => {
            for ds in &t.data_sets {
                for row in &ds.cells {
                    for cell in row {
                        if let CellValue::Number(v) = cell.value {
                            vals.push((v, cell.excluded));
                        }
                    }
                }
            }
        }
        TableArchetype::Grouped(t) => {
            for ds in &t.data_sets {
                for row in &ds.cells {
                    for cell in row {
                        if let CellValue::Number(v) = cell.value {
                            vals.push((v, cell.excluded));
                        }
                    }
                }
            }
        }
        TableArchetype::Xy(t) => {
            for ds in &t.data_sets {
                for row in &ds.cells {
                    for cell in row {
                        if let CellValue::Number(v) = cell.value {
                            vals.push((v, cell.excluded));
                        }
                    }
                }
            }
        }
        TableArchetype::Contingency(t) => {
            for ds in &t.data_sets {
                for row in &ds.cells {
                    for cell in row {
                        if let CellValue::Number(v) = cell.value {
                            vals.push((v, cell.excluded));
                        }
                    }
                }
            }
        }
        _ => {}
    }
    vals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    vals
}

fn archetype_dimensions(archetype: &TableArchetype) -> (usize, usize, usize) {
    match archetype {
        TableArchetype::Xy(t) => (t.row_count(), t.data_sets.len(), t.data_sets.first().and_then(|d| d.cells.first()).map_or(1, Vec::len)),
        TableArchetype::Column(t) => (t.row_count(), t.data_sets.len(), t.data_sets.first().and_then(|d| d.cells.first()).map_or(1, Vec::len)),
        TableArchetype::Grouped(t) => (t.row_count(), t.data_sets.len(), t.data_sets.first().and_then(|d| d.cells.first()).map_or(1, Vec::len)),
        TableArchetype::Contingency(t) => (t.row_count(), t.data_sets.len(), 1),
        _ => (0, 0, 0),
    }
}

#[test]
fn mv_pivot_preview_matches_execution_and_conserves_values_under_row_permutation() {
    let opts = MvPivotOptions::default();

    // 1. Column pivot (Group + Subject + Response, including an excluded observation).
    let mut excl_cell = Cell::number(14.5);
    excl_cell.excluded = true;
    let mv_col = build_mv_table(&[
        (
            "Group",
            VariableRole::Categorical,
            &[Cell::text("Ctrl"), Cell::text("Ctrl"), Cell::text("Ctrl"), Cell::text("Drug"), Cell::text("Drug"), Cell::text("Drug")],
        ),
        (
            "Subject",
            VariableRole::Label,
            &[Cell::text("S1"), Cell::text("S2"), Cell::text("S3"), Cell::text("S1"), Cell::text("S2"), Cell::text("S3")],
        ),
        (
            "Response",
            VariableRole::Continuous,
            &[Cell::number(10.25), Cell::number(11.5), Cell::number(9.75), Cell::number(13.0), excl_cell, Cell::number(12.25)],
        ),
    ]);
    let roles_col = ExtractRoleBindings {
        group: Some(ExtractColumnRef::Name(String::from("Group"))),
        subject: Some(ExtractColumnRef::Name(String::from("Subject"))),
        response: Some(ExtractColumnRef::Name(String::from("Response"))),
        ..Default::default()
    };
    let plan_col = resolve_mv_pivot_plan(&mv_col, TableKind::Column, &roles_col, None).unwrap();
    assert_eq!(mv_pivot_plan_bound_cols(&plan_col), vec![0, 2, 1]);
    let prev_col = preview_mv_extract_shape(&mv_col, TableKind::Column, &roles_col, &opts).unwrap();
    let out_col = execute_mv_pivot(&mv_col, plan_col, &opts).unwrap();
    assert_eq!(
        (prev_col.row_count, prev_col.dataset_count, prev_col.subcolumn_count),
        archetype_dimensions(&out_col.archetype),
        "Column preview shape must match executed archetype"
    );
    assert!(!out_col.schema_lossy && out_col.dropped_cells == 0 && out_col.preserved_exclusions == 1);

    let vals_col = collect_numeric_cells(&out_col.archetype);
    let expected_col_sum = sum(&[10.25, 11.5, 9.75, 13.0, 14.5, 12.25]);
    assert_approx_eq(sum(&vals_col.iter().map(|&(v, _)| v).collect::<Vec<_>>()), expected_col_sum, 1e-12, 1e-12, "Column value sum conservation");

    for seed in [1_u64, 7, 42] {
        let perm_mv = permute_mv_rows(&mv_col, seed);
        let perm_out = execute_mv_pivot(&perm_mv, plan_col, &opts).unwrap();
        assert_eq!(collect_numeric_cells(&perm_out.archetype), vals_col, "Column pivot must conserve values & exclusions under row permutation");
        assert_eq!(perm_out.preserved_cells, out_col.preserved_cells);
        assert_eq!(perm_out.preserved_exclusions, out_col.preserved_exclusions);
        assert_eq!(perm_out.dropped_cells, 0);
    }

    // 2. Grouped pivot (RowFactor + ColFactor + Replicate + Response).
    let mv_grp = build_mv_table(&[
        (
            "Time",
            VariableRole::Categorical,
            &[
                Cell::text("0h"),
                Cell::text("0h"),
                Cell::text("0h"),
                Cell::text("0h"),
                Cell::text("24h"),
                Cell::text("24h"),
                Cell::text("24h"),
                Cell::text("24h"),
            ],
        ),
        (
            "Dose",
            VariableRole::Categorical,
            &[
                Cell::text("Low"),
                Cell::text("Low"),
                Cell::text("High"),
                Cell::text("High"),
                Cell::text("Low"),
                Cell::text("Low"),
                Cell::text("High"),
                Cell::text("High"),
            ],
        ),
        (
            "Rep",
            VariableRole::Continuous,
            &[
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
            ],
        ),
        (
            "Signal",
            VariableRole::Continuous,
            &[
                Cell::number(1.2),
                Cell::number(1.4),
                Cell::number(2.1),
                Cell::number(2.3),
                Cell::number(3.5),
                Cell::number(3.7),
                Cell::number(5.0),
                Cell::number(5.2),
            ],
        ),
    ]);
    let roles_grp = ExtractRoleBindings {
        row_factor: Some(ExtractColumnRef::Index(0)),
        column_factor: Some(ExtractColumnRef::Index(1)),
        replicate: Some(ExtractColumnRef::Index(2)),
        response: Some(ExtractColumnRef::Index(3)),
        ..Default::default()
    };
    let plan_grp = resolve_mv_pivot_plan(&mv_grp, TableKind::Grouped, &roles_grp, None).unwrap();
    assert_eq!(mv_pivot_plan_bound_cols(&plan_grp), vec![0, 1, 3, 2]);
    let prev_grp = preview_mv_extract_shape(&mv_grp, TableKind::Grouped, &roles_grp, &opts).unwrap();
    let out_grp = execute_mv_pivot(&mv_grp, plan_grp, &opts).unwrap();
    assert_eq!((prev_grp.row_count, prev_grp.dataset_count, prev_grp.subcolumn_count), archetype_dimensions(&out_grp.archetype));
    assert!(!out_grp.schema_lossy && out_grp.dropped_cells == 0);
    let vals_grp = collect_numeric_cells(&out_grp.archetype);
    for seed in [11_u64, 29] {
        let perm_out = execute_mv_pivot(&permute_mv_rows(&mv_grp, seed), plan_grp, &opts).unwrap();
        assert_eq!(collect_numeric_cells(&perm_out.archetype), vals_grp, "Grouped pivot must conserve values under row permutation");
    }

    // 3. XY pivot (X + Group + Replicate + Response).
    let mv_xy = build_mv_table(&[
        (
            "Conc",
            VariableRole::Continuous,
            &[
                Cell::number(0.1),
                Cell::number(0.1),
                Cell::number(1.0),
                Cell::number(1.0),
                Cell::number(0.1),
                Cell::number(0.1),
                Cell::number(1.0),
                Cell::number(1.0),
            ],
        ),
        (
            "Strain",
            VariableRole::Categorical,
            &[
                Cell::text("WT"),
                Cell::text("WT"),
                Cell::text("WT"),
                Cell::text("WT"),
                Cell::text("KO"),
                Cell::text("KO"),
                Cell::text("KO"),
                Cell::text("KO"),
            ],
        ),
        (
            "Rep",
            VariableRole::Continuous,
            &[
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
            ],
        ),
        (
            "Activity",
            VariableRole::Continuous,
            &[
                Cell::number(12.0),
                Cell::number(12.5),
                Cell::number(45.0),
                Cell::number(46.5),
                Cell::number(8.0),
                Cell::number(8.5),
                Cell::number(22.0),
                Cell::number(23.0),
            ],
        ),
    ]);
    let roles_xy = ExtractRoleBindings {
        x: Some(ExtractColumnRef::Name(String::from("Conc"))),
        group: Some(ExtractColumnRef::Name(String::from("Strain"))),
        replicate: Some(ExtractColumnRef::Name(String::from("Rep"))),
        response: Some(ExtractColumnRef::Name(String::from("Activity"))),
        ..Default::default()
    };
    let plan_xy = resolve_mv_pivot_plan(&mv_xy, TableKind::Xy, &roles_xy, None).unwrap();
    let prev_xy = preview_mv_extract_shape(&mv_xy, TableKind::Xy, &roles_xy, &opts).unwrap();
    let out_xy = execute_mv_pivot(&mv_xy, plan_xy, &opts).unwrap();
    assert_eq!((prev_xy.row_count, prev_xy.dataset_count, prev_xy.subcolumn_count), archetype_dimensions(&out_xy.archetype));
    assert!(!out_xy.schema_lossy && out_xy.dropped_cells == 0);
    let vals_xy = collect_numeric_cells(&out_xy.archetype);
    for seed in [101_u64, 202] {
        let perm_out = execute_mv_pivot(&permute_mv_rows(&mv_xy, seed), plan_xy, &opts).unwrap();
        assert_eq!(collect_numeric_cells(&perm_out.archetype), vals_xy, "XY pivot must conserve values under row permutation");
    }

    // 4. Contingency pivot (RowFactor + ColFactor, both unweighted counts and weighted counts).
    let mv_cont = build_mv_table(&[
        ("Treatment", VariableRole::Categorical, &[Cell::text("A"), Cell::text("A"), Cell::text("A"), Cell::text("B"), Cell::text("B")]),
        ("Outcome", VariableRole::Categorical, &[Cell::text("Pass"), Cell::text("Pass"), Cell::text("Fail"), Cell::text("Pass"), Cell::text("Fail")]),
        ("Count", VariableRole::Continuous, &[Cell::number(3.0), Cell::number(2.0), Cell::number(4.0), Cell::number(7.0), Cell::number(1.0)]),
    ]);
    let roles_unweighted =
        ExtractRoleBindings { row_factor: Some(ExtractColumnRef::Index(0)), column_factor: Some(ExtractColumnRef::Index(1)), ..Default::default() };
    let plan_unw = resolve_mv_pivot_plan(&mv_cont, TableKind::Contingency, &roles_unweighted, None).unwrap();
    let prev_unw = preview_mv_extract_shape(&mv_cont, TableKind::Contingency, &roles_unweighted, &opts).unwrap();
    let out_unw = execute_mv_pivot(&mv_cont, plan_unw, &opts).unwrap();
    assert_eq!((prev_unw.row_count, prev_unw.dataset_count, prev_unw.subcolumn_count), archetype_dimensions(&out_unw.archetype));
    let total_unw: f64 = collect_numeric_cells(&out_unw.archetype).iter().map(|&(v, _)| v).sum();
    assert_approx_eq(total_unw, 5.0, 1e-12, 1e-12, "Unweighted contingency total equals row count");

    let roles_weighted = ExtractRoleBindings {
        row_factor: Some(ExtractColumnRef::Index(0)),
        column_factor: Some(ExtractColumnRef::Index(1)),
        response: Some(ExtractColumnRef::Index(2)),
        ..Default::default()
    };
    let plan_w = resolve_mv_pivot_plan(&mv_cont, TableKind::Contingency, &roles_weighted, None).unwrap();
    let out_w = execute_mv_pivot(&mv_cont, plan_w, &opts).unwrap();
    let total_w: f64 = collect_numeric_cells(&out_w.archetype).iter().map(|&(v, _)| v).sum();
    assert_approx_eq(total_w, 17.0, 1e-12, 1e-12, "Weighted contingency total equals sum of count column");
    let perm_w = execute_mv_pivot(&permute_mv_rows(&mv_cont, 77), plan_w, &opts).unwrap();
    assert_eq!(collect_numeric_cells(&perm_w.archetype), collect_numeric_cells(&out_w.archetype), "Contingency pivot permutation invariance");
}

#[test]
fn mv_pivot_lossless_round_trip_via_multiple_variables_conversion() {
    let opts = MvPivotOptions::default();

    // Build a clean long-format Grouped dataset, pivot to Grouped, convert back to MultipleVariables,
    // and re-pivot back to Grouped — asserting lossless conservation of every value and exclusion.
    let mut excl = Cell::number(4.25);
    excl.excluded = true;
    let mv_src = build_mv_table(&[
        (
            "Condition",
            VariableRole::Categorical,
            &[
                Cell::text("Base"),
                Cell::text("Base"),
                Cell::text("Base"),
                Cell::text("Base"),
                Cell::text("Stim"),
                Cell::text("Stim"),
                Cell::text("Stim"),
                Cell::text("Stim"),
            ],
        ),
        (
            "Genotype",
            VariableRole::Categorical,
            &[
                Cell::text("WT"),
                Cell::text("WT"),
                Cell::text("Mut"),
                Cell::text("Mut"),
                Cell::text("WT"),
                Cell::text("WT"),
                Cell::text("Mut"),
                Cell::text("Mut"),
            ],
        ),
        (
            "Replicate",
            VariableRole::Continuous,
            &[
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
                Cell::number(1.0),
                Cell::number(2.0),
            ],
        ),
        (
            "Value",
            VariableRole::Continuous,
            &[
                Cell::number(1.5),
                Cell::number(2.0),
                Cell::number(3.25),
                excl,
                Cell::number(5.5),
                Cell::number(6.0),
                Cell::number(7.75),
                Cell::number(8.25),
            ],
        ),
    ]);

    let roles_src = ExtractRoleBindings {
        row_factor: Some(ExtractColumnRef::Name(String::from("Condition"))),
        column_factor: Some(ExtractColumnRef::Name(String::from("Genotype"))),
        replicate: Some(ExtractColumnRef::Name(String::from("Replicate"))),
        response: Some(ExtractColumnRef::Name(String::from("Value"))),
        ..Default::default()
    };
    let plan_src = resolve_mv_pivot_plan(&mv_src, TableKind::Grouped, &roles_src, None).unwrap();
    let pivoted = execute_mv_pivot(&mv_src, plan_src, &opts).unwrap();
    assert!(!pivoted.schema_lossy && pivoted.dropped_cells == 0 && pivoted.preserved_exclusions == 1);

    let grouped_sheet = DataSheet::new(SheetId::new("rt-grouped"), "RTGrouped", pivoted.archetype.clone()).unwrap();
    let (mv_roundtrip_sheet, preview_back) = convert_datasheet_archetype(&grouped_sheet, TargetArchetypeKind::MultipleVariables, false).unwrap();
    assert!(!preview_back.lossy && preview_back.dropped_cells == 0, "Grouped -> MultipleVariables round-trip must be lossless");

    let TableArchetype::MultipleVariables(mv_back) = &mv_roundtrip_sheet.archetype else {
        panic!("expected MultipleVariables archetype after conversion");
    };
    assert_eq!(mv_back.variables.len(), 4, "Grouped -> MV should produce Row, Group, Replicate, Value columns");
    let roles_back = ExtractRoleBindings {
        row_factor: Some(ExtractColumnRef::Index(0)),
        column_factor: Some(ExtractColumnRef::Index(1)),
        replicate: Some(ExtractColumnRef::Index(2)),
        response: Some(ExtractColumnRef::Index(3)),
        ..Default::default()
    };
    let plan_back = resolve_mv_pivot_plan(mv_back, TableKind::Grouped, &roles_back, None).unwrap();
    let repivoted = execute_mv_pivot(mv_back, plan_back, &opts).unwrap();
    assert!(!repivoted.schema_lossy && repivoted.dropped_cells == 0 && repivoted.preserved_exclusions == 1);
    assert_eq!(
        collect_numeric_cells(&repivoted.archetype),
        collect_numeric_cells(&pivoted.archetype),
        "MV -> Grouped -> MV -> Grouped round-trip must preserve every value and exclusion flag"
    );
    assert_eq!(archetype_dimensions(&repivoted.archetype), archetype_dimensions(&pivoted.archetype));
}
