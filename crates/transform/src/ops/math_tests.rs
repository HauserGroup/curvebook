use curvebook_doc::{
    Cell, CellCoord, CellValue, DataSheet, DocError, ErrorPropagationMode as Epm, MAX_TITLE_BYTES, MathTransformPreset, MultipleVariablesTable,
    PartsOfWholeTable, SubcolumnMode, SurvivalTable, TableArchetype, TableKind, VariableRole, VariableSource, XyTable,
};

use super::{MathTransformOp as Op, execute_math_op, execute_math_transform};
use crate::error::TransformError;
use crate::formula::evaluate_calculated_variables;
use crate::ops::{TransformContext, TransformOutput};
use crate::test_helpers as th;

fn run(s: &DataSheet, op: Op, mode: Epm) -> Result<TransformOutput, TransformError> {
    execute_math_op(s, &op, mode, &TransformContext::default())
}

fn delta(s: &DataSheet, op: Op) -> Result<TransformOutput, TransformError> {
    run(s, op, Epm::FirstOrderDeltaMethod)
}

#[test]
fn aud04_09_math_rejects_survival_y_allows_nonneg_survival_time_and_rejects_negative_pow() {
    let ctx = TransformContext::default();
    let mut srv = SurvivalTable::new(1, 3).unwrap();
    srv.times = th::nums(&[10.0, 20.0, 30.0]).into();
    srv.cohorts[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(0.0)], vec![Cell::number(1.0)]].into();
    let srv_s = DataSheet::new("srv-1", "Survival", TableArchetype::Survival(srv)).unwrap();

    assert!(matches!(delta(&srv_s, Op::Log10), Err(TransformError::IncompatibleTable { operation: "math_transform_y", kind: TableKind::Survival })));
    let ok_x = execute_math_transform(&srv_s, Some(&Op::MultiplyByConstant(24.0)), None, Epm::FirstOrderDeltaMethod, &ctx).unwrap();
    let TableArchetype::Survival(out_srv) = &ok_x.data_sheet.archetype else { panic!("expected Survival") };
    assert_eq!((th::num(&out_srv.times[0]), th::num(&out_srv.cohorts[0].cells[0][0]), th::num(&out_srv.cohorts[0].cells[1][0])), (240.0, 1.0, 0.0));
    let bad_x = execute_math_transform(&srv_s, Some(&Op::AddConstant(-15.0)), None, Epm::FirstOrderDeltaMethod, &ctx);
    assert!(matches!(bad_x, Err(TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::Survival, row: 0, .. }))));

    let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
    pow.data_sets[0].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(15.0)]].into();
    let pow_s = DataSheet::new("pow-1", "Slices", TableArchetype::PartsOfWhole(pow)).unwrap();
    assert!(matches!(
        delta(&pow_s, Op::SubtractConstant(10.0)),
        Err(TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::PartsOfWhole, row: 0, .. }))
    ));
    let ok_pow = delta(&pow_s, Op::MultiplyByConstant(2.0)).unwrap();
    let TableArchetype::PartsOfWhole(out_pow) = &ok_pow.data_sheet.archetype else { panic!("expected PartsOfWhole") };
    assert_eq!(out_pow.data_sets[0].cells[0][0].active_number(), Some(10.0));
}

#[test]
fn aud04_10_math_mean_cv_zero_input_mean_blanks_cv_with_warning() {
    let rows = vec![th::nums(&[0.0, 25.0, 5.0]), vec![Cell::number(0.0), Cell::excluded_number(25.0), Cell::number(5.0)]];
    let sheet = th::xy_sheet("cv-zero-in", SubcolumnMode::MeanCvN, &[1.0, 2.0], &[rows]);
    for mode in [Epm::FirstOrderDeltaMethod, Epm::ReplicateEndpoints] {
        let out = run(&sheet, Op::AddConstant(10.0), mode).unwrap();
        let cells = &th::as_xy(&out.data_sheet).data_sets[0].cells;
        assert_eq!((cells[0][0].active_number(), &cells[0][1].value, cells[0][2].active_number()), (Some(10.0), &CellValue::Empty, Some(5.0)));
        assert!(cells[1][1].value == CellValue::Empty && cells[1][1].excluded);
        assert!(out.warnings.len() == 1 && out.warnings[0].contains("input mean is zero"), "{:?}", out.warnings);
    }
}

#[test]
fn aud04_14_math_snapshots_all_calculated_mv_variables() {
    let mut mv = MultipleVariablesTable::new(3, 2).unwrap();
    for (i, t) in ["A", "B", "Tag"].into_iter().enumerate() {
        mv.variables[i].title = String::from(t);
    }
    mv.variables[0].cells = th::nums(&[10.0, 100.0]).into();
    mv.variables[1].set_calculated_formula("=A * 2");
    mv.variables[2].set_calculated_formula("=if(A > 50, \"Hi\", \"Lo\")");
    evaluate_calculated_variables(&mut mv, None).unwrap();
    let sheet = DataSheet::new("mv-math", "MV Math", TableArchetype::MultipleVariables(mv)).unwrap();
    let ctx = TransformContext { selected_data_sets: vec![0], ..TransformContext::default() };
    let mut out_mv = th::into_mv(execute_math_op(&sheet, &Op::Log10, Epm::FirstOrderDeltaMethod, &ctx).unwrap().data_sheet);
    assert_eq!((out_mv.variables[1].source.clone(), out_mv.variables[1].role), (VariableSource::Entered, VariableRole::Continuous));
    assert_eq!((out_mv.variables[2].source.clone(), out_mv.variables[2].role), (VariableSource::Entered, VariableRole::Categorical));
    assert!(evaluate_calculated_variables(&mut out_mv, None).unwrap().is_empty());
    assert_eq!((out_mv.variables[1].cells[0].active_number(), out_mv.variables[2].cells[1].active_text()), (Some(20.0), Some("Hi")));
}

#[test]
fn aud04_38_math_batched_swapped_error_notes_exact() {
    let row = vec![Cell::number(10.0), Cell::excluded_number(1.0), Cell::number(2.0)];
    let mut sheet = th::xy_sheet("mlh-swap", SubcolumnMode::MeanLowHigh, &[1.0, 2.0, 3.0, 4.0], &[vec![row; 4]]);
    sheet.exclusion_notes.extend((0..4).map(|r| th::excl_note(r, 0, 1, "qc", &format!("r{r}"))));
    let out = delta(&sheet, Op::Preset(MathTransformPreset::LinearScale { slope: -1.0, intercept: 0.0 })).unwrap();
    let coords: Vec<_> = out.data_sheet.exclusion_notes.iter().map(|n| n.coord).collect();
    assert_eq!(coords, (0..4).map(|r| CellCoord::new(r, 0, 2)).collect::<Vec<_>>());
}

#[test]
fn aud04_45_math_validates_output_sheet_and_bounds_long_titles() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 1).unwrap();
    xy.set_x_cell(0, Cell::number(1.0)).unwrap();
    xy.data_sets[0].cells[0][0] = Cell::number(10.0);
    let sheet = DataSheet::new("s-long", "T".repeat(MAX_TITLE_BYTES), TableArchetype::Xy(xy)).unwrap();
    let ok = delta(&sheet, Op::Log10).unwrap();
    assert!(ok.data_sheet.validate().is_ok() && ok.data_sheet.title.len() <= MAX_TITLE_BYTES);
    let bad_ctx = TransformContext { output_id: Some(String::from("bad\0id")), ..TransformContext::default() };
    assert!(matches!(
        execute_math_op(&sheet, &Op::Log10, Epm::FirstOrderDeltaMethod, &bad_ctx),
        Err(TransformError::Doc(DocError::InvalidIdentifier { .. }))
    ));
}

#[test]
fn aud04_48_math_concentration_log_and_cv_avoid_premature_underflow_overflow() {
    let col = vec![vec![Cell::number(1e-305)], vec![Cell::number(1e-316)], vec![Cell::number(1e305)]];
    let sheet = th::xy_sheet("conc-ext", SubcolumnMode::Single, &[1.0, 2.0, 3.0], &[col]);
    for (factor, row, expected, tol) in [(1e-25, 0, 330.0, 1e-12), (1e-9, 1, 325.0, 1e-7), (1e9, 2, -314.0, 1e-12)] {
        let op = Op::Preset(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: factor });
        th::assert_close(th::num(&th::into_xy(delta(&sheet, op).unwrap().data_sheet).data_sets[0].cells[row][0]), expected, tol);
    }
    let cv_s = th::xy_sheet("cv-big", SubcolumnMode::MeanCvN, &[1.0], &[vec![th::nums(&[1e308, 5.0, 3.0])]]);
    th::assert_close(th::num(&th::into_xy(delta(&cv_s, Op::MultiplyByConstant(1.0)).unwrap().data_sheet).data_sets[0].cells[0][1]), 5.0, 1e-12);
}

#[test]
fn aud04_50_user_expr_relative_derivative_and_mean_low_high_overflow_warning() {
    let nano_s = th::xy_sheet("nano", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&[1e-9, 1e-10, 3.0])]]);
    let nano = delta(&nano_s, Op::UserExpression(String::from("-log10(y)"))).unwrap();
    assert!(nano.warnings.is_empty(), "unexpected warnings: {:?}", nano.warnings);
    let r0 = &th::as_xy(&nano.data_sheet).data_sets[0].cells[0];
    th::assert_close(th::num(&r0[0]), 9.0, 1e-12);
    th::assert_close(th::num(&r0[1]), 0.1 / std::f64::consts::LN_10, 1e-8);

    let bnd_s = th::xy_sheet("bnd", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&[0.0, 0.01, 3.0])]]);
    let bnd = delta(&bnd_s, Op::UserExpression(String::from("if(y >= 0, 2 * y, nan)"))).unwrap();
    assert!(bnd.warnings.is_empty(), "{:?}", bnd.warnings);
    th::assert_close(th::num(&th::as_xy(&bnd.data_sheet).data_sets[0].cells[0][1]), 0.02, 1e-9);

    let lh_s = th::xy_sheet("lh-ovf", SubcolumnMode::MeanLowHigh, &[1.0], &[vec![th::nums(&[1e307, 2e307, 1e306])]]);
    let lh = run(&lh_s, Op::MultiplyByConstant(10.0), Epm::ReplicateEndpoints).unwrap();
    assert_eq!(th::as_xy(&lh.data_sheet).data_sets[0].cells[0][1].value, CellValue::Empty);
    assert!(lh.warnings.iter().any(|w| w.contains("overflowed")), "{:?}", lh.warnings);
}

#[test]
fn interchange_xy_swaps_display_decimals() {
    // CB-381: x_display_decimals must swap with target_ds.display_decimals.
    let mut sheet = th::xy_sheet("swap-dec", SubcolumnMode::Single, &[1.0, 2.0], &[vec![th::nums(&[10.0]), th::nums(&[20.0])]]);
    if let TableArchetype::Xy(xy) = &mut sheet.archetype {
        xy.x_display_decimals = Some(4);
        xy.data_sets[0].display_decimals = Some(1);
    }
    let opts = super::MathTransformOptions { interchange_xy: true, ..super::MathTransformOptions::default() };
    let out =
        super::execute_math_transform_with_options(&sheet, None, None, Epm::ReplicateEndpoints, &opts, &crate::ops::TransformContext::default())
            .unwrap();
    let xy = th::as_xy(&out.data_sheet);
    assert_eq!(xy.x_display_decimals, Some(1));
    assert_eq!(xy.data_sets[0].display_decimals, Some(4));
}

#[test]
fn user_expression_gauss_and_rnd_draw_independent_values_per_row() {
    let xs: Vec<f64> = (1..=100).map(|i| i as f64).collect();
    let ys: Vec<Vec<Cell>> = (1..=100).map(|i| vec![Cell::number(i as f64 * 10.0)]).collect();
    let sheet = th::xy_sheet("gauss-rng", SubcolumnMode::Single, &xs, &[ys]);

    let out = delta(&sheet, Op::UserExpression(String::from("y + gauss(0, 1)"))).unwrap();
    let out_xy = th::as_xy(&out.data_sheet);
    let diffs: Vec<f64> = (0..100).map(|r| th::num(&out_xy.data_sets[0].cells[r][0]) - ((r + 1) as f64 * 10.0)).collect();
    let first = diffs[0];
    let distinct = diffs.iter().filter(|&&d| (d - first).abs() > 1e-12).count();
    assert!(distinct >= 90, "expected independent gauss() draws across 100 rows, got only {distinct} distinct differences");
}

#[test]
fn large_out_of_domain_burst_aggregates_warnings_per_column_and_caps_footnotes() {
    let xs: Vec<f64> = (1..=200).map(|i| i as f64).collect();
    let col_a: Vec<Vec<Cell>> = (0..200).map(|_| vec![Cell::number(-1.0)]).collect();
    let col_b: Vec<Vec<Cell>> = (0..200).map(|_| vec![Cell::number(0.0)]).collect();
    let sheet = th::xy_sheet("ood-burst", SubcolumnMode::Single, &xs, &[col_a, col_b]);

    let out = delta(&sheet, Op::Log10).unwrap();
    assert_eq!(out.warnings.len(), 2, "expected 1 aggregated warning per column, got {:?}", out.warnings);
    assert!(out.warnings[0].contains("200 cells"), "{:?}", out.warnings);
    assert!(out.warnings[1].contains("200 cells"), "{:?}", out.warnings);
    assert!(out.summary_tab.footnotes.len() <= crate::ops::MAX_SUMMARY_FOOTNOTES);
}

#[test]
fn user_expr_column_excludes_excluded_cells_from_reductions_and_propagates_errors() {
    // (a) excluded cells must not contaminate column reductions like `y - mean(y)` on Single, RawReplicates, or MV.
    let col = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::excluded_number(999.0)]];
    let xy_s = th::xy_sheet("expr-excl-xy", SubcolumnMode::Single, &[1.0, 2.0, 3.0], &[col]);
    let out_xy = delta(&xy_s, Op::UserExpression(String::from("y - mean(y)"))).unwrap();
    let ds = &th::as_xy(&out_xy.data_sheet).data_sets[0];
    th::assert_close(th::num(&ds.cells[0][0]), -5.0, 1e-12);
    th::assert_close(th::num(&ds.cells[1][0]), 5.0, 1e-12);
    assert!(ds.cells[2][0].excluded && ds.cells[2][0].value == CellValue::Empty);

    let mv = th::mv_sheet("expr-excl-mv", &[("Y", None, vec![Cell::number(10.0), Cell::number(20.0), Cell::excluded_number(999.0)])]);
    let out_mv = delta(&mv, Op::UserExpression(String::from("y - mean(y)"))).unwrap();
    let mv_cells = &th::as_mv(&out_mv.data_sheet).variables[0].cells;
    th::assert_close(th::num(&mv_cells[0]), -5.0, 1e-12);
    th::assert_close(th::num(&mv_cells[1]), 5.0, 1e-12);
    assert!(mv_cells[2].excluded);

    // (b) Runtime errors (e.g. arity mismatch or unknown variable) must propagate as Err instead of blanking every cell.
    assert!(delta(&xy_s, Op::UserExpression(String::from("sin(y, 2)"))).is_err());
    assert!(delta(&xy_s, Op::UserExpression(String::from("nonexistent_var + 1"))).is_err());
}

#[test]
fn pharmacology_presets_preserve_x_exclusions_and_use_x_replicate_mean() {
    // EadieHofstee, Scatchard, and HanesWoolf must use x_summary_at (not raw_x_value_at)
    // and preserve row-level X exclusion flags without un-excluding excluded X points.
    use curvebook_doc::{PharmacologyTransformPreset, XColumnMode};

    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) }, SubcolumnMode::Single, 1, 3).unwrap();
    // Row 0: X replicates [2.0, 6.0] -> mean 4.0, Y = 20.0
    // Row 1: X replicates all excluded [10.0*, 10.0*], Y = 50.0 (active)
    // Row 2: X replicates [empty, 8.0] -> mean 8.0, Y = 40.0
    xy.x_cells = vec![
        vec![Cell::number(2.0), Cell::number(6.0)],
        vec![Cell::excluded_number(10.0), Cell::excluded_number(10.0)],
        vec![Cell::empty(), Cell::number(8.0)],
    ]
    .into();
    xy.data_sets[0].cells = vec![vec![Cell::number(20.0)], vec![Cell::number(50.0)], vec![Cell::number(40.0)]].into();
    let sheet = DataSheet::new("pharma-x", "Pharma X", TableArchetype::Xy(xy)).unwrap();
    let ctx = TransformContext::default();

    let run_preset = |preset: PharmacologyTransformPreset| {
        let opts = super::MathTransformOptions { pharmacology_preset: Some(preset), ..Default::default() };
        super::execute_math_transform_with_options(&sheet, None, None, Epm::FirstOrderDeltaMethod, &opts, &ctx).unwrap()
    };

    // Eadie-Hofstee: X = Y / X_mean -> row 0: 20/4 = 5, row 1: Empty + excluded=true, row 2: 40/8 = 5.
    let eh = run_preset(PharmacologyTransformPreset::EadieHofstee);
    let eh_xy = th::as_xy(&eh.data_sheet);
    th::assert_close(th::num(&eh_xy.x_cells[0][0]), 5.0, 1e-12);
    assert!(eh_xy.x_cells[1][0].excluded && eh_xy.x_cells[1][0].value == CellValue::Empty);
    th::assert_close(th::num(&eh_xy.x_cells[2][0]), 5.0, 1e-12);

    // Scatchard: X = Bound (Y) with preserved X exclusion on row 1, Y = Y / X_mean (row 1 blanked because X excluded).
    let sc = run_preset(PharmacologyTransformPreset::Scatchard);
    let sc_xy = th::as_xy(&sc.data_sheet);
    th::assert_close(th::num(&sc_xy.x_cells[0][0]), 20.0, 1e-12);
    assert!(sc_xy.x_cells[1][0].excluded);
    th::assert_close(th::num(&sc_xy.data_sets[0].cells[0][0]), 5.0, 1e-12);
    assert_eq!(sc_xy.data_sets[0].cells[1][0].value, CellValue::Empty);
    th::assert_close(th::num(&sc_xy.data_sets[0].cells[2][0]), 5.0, 1e-12);

    // Hanes-Woolf: Y = X_mean / Y -> row 0: 4/20 = 0.2, row 1: Empty (excluded X not fed), row 2: 8/40 = 0.2.
    let hw = run_preset(PharmacologyTransformPreset::HanesWoolf);
    let hw_xy = th::as_xy(&hw.data_sheet);
    th::assert_close(th::num(&hw_xy.data_sets[0].cells[0][0]), 0.2, 1e-12);
    assert_eq!(hw_xy.data_sets[0].cells[1][0].value, CellValue::Empty);
    th::assert_close(th::num(&hw_xy.data_sets[0].cells[2][0]), 0.2, 1e-12);
}

#[test]
fn excluded_cells_bind_actual_row_and_index_in_elementwise_user_expressions() {
    // CB-1550: `$row` (1-based) and `$index` (0-based) must use the actual row location for excluded cells.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8).unwrap();
    for r in 0..8 {
        xy.x_cells[r][0] = if r == 6 { Cell::excluded_number(10.0) } else { Cell::number(10.0) };
        xy.data_sets[0].cells[r][0] = if r == 6 { Cell::excluded_number(20.0) } else { Cell::number(20.0) };
    }
    let sheet = DataSheet::new("excl-row", "Excl Row", TableArchetype::Xy(xy)).unwrap();
    let ctx = TransformContext::default();

    let out_row = execute_math_op(&sheet, &Op::UserExpression(String::from("y - 0.5 * $row")), Epm::FirstOrderDeltaMethod, &ctx).unwrap();
    let out_row_xy = th::as_xy(&out_row.data_sheet);
    assert!(out_row_xy.data_sets[0].cells[6][0].excluded);
    th::assert_close(out_row_xy.data_sets[0].cells[6][0].value.finite_f64().unwrap(), 20.0 - 0.5 * 7.0, 1e-12);

    let y_idx = Op::UserExpression(String::from("y + $index"));
    let x_row = Op::UserExpression(String::from("x + $row"));
    let out_idx = super::execute_math_transform_with_options(
        &sheet,
        Some(&x_row),
        Some(&y_idx),
        Epm::FirstOrderDeltaMethod,
        &super::MathTransformOptions::default(),
        &ctx,
    )
    .unwrap();
    let out_idx_xy = th::as_xy(&out_idx.data_sheet);
    assert!(out_idx_xy.data_sets[0].cells[6][0].excluded);
    th::assert_close(out_idx_xy.data_sets[0].cells[6][0].value.finite_f64().unwrap(), 26.0, 1e-12);
    assert!(out_idx_xy.x_cells[6][0].excluded);
    th::assert_close(out_idx_xy.x_cells[6][0].value.finite_f64().unwrap(), 17.0, 1e-12);
}

#[test]
fn d1_concentration_to_log_m_oracles_uncertainty_and_degenerates() {
    // Analytical oracle (JCGM 100:2008 / GUM §5.1.2):
    // g(v) = log10(v * f) = log10(v) + log10(f), strictly increasing on (0, +inf) with
    // g'(v) = 1 / (v * ln(10)).
    let ctx = TransformContext::default();

    // 1. Exact unit factors across all 5 molar scales (M, mM, uM, nM, pM) + zero_x_substitute.
    let unit_cases = [(1.0, 0.0), (1e-3, -3.0), (1e-6, -6.0), (1e-9, -9.0), (1e-12, -12.0)];
    for (factor, expected_at_one) in unit_cases {
        let sheet = th::xy_sheet(
            "conc-logm",
            SubcolumnMode::Single,
            &[0.0, 1.0, 10.0, 0.1],
            &[vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)], vec![Cell::number(4.0)]]],
        );
        let op = Op::Preset(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: factor });
        let opts = super::MathTransformOptions { zero_x_substitute: Some(1e-3), ..Default::default() };
        let out = super::execute_math_transform_with_options(&sheet, Some(&op), None, Epm::ReplicateEndpoints, &opts, &ctx).unwrap();
        let xy = th::as_xy(&out.data_sheet);
        th::assert_close(th::num(&xy.x_cells[0][0]), expected_at_one - 3.0, 1e-12);
        th::assert_close(th::num(&xy.x_cells[1][0]), expected_at_one, 1e-12);
        th::assert_close(th::num(&xy.x_cells[2][0]), expected_at_one + 1.0, 1e-12);
        th::assert_close(th::num(&xy.x_cells[3][0]), expected_at_one - 1.0, 1e-12);
    }

    // 2. Extreme exponents avoid premature underflow/overflow and negate ConcentrationToNegativeLogM exactly.
    let ext_col = vec![vec![Cell::number(1e-305)], vec![Cell::number(1e-316)], vec![Cell::number(1e305)]];
    let ext_sheet = th::xy_sheet("conc-logm-ext", SubcolumnMode::Single, &[1.0, 2.0, 3.0], &[ext_col]);
    for (factor, row, expected, tol) in [(1e-25, 0, -330.0, 1e-12), (1e-9, 1, -325.0, 1e-7), (1e9, 2, 314.0, 1e-12)] {
        let log_op = Op::Preset(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: factor });
        let neg_op = Op::Preset(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: factor });
        let log_v = th::num(&th::into_xy(delta(&ext_sheet, log_op).unwrap().data_sheet).data_sets[0].cells[row][0]);
        let neg_v = th::num(&th::into_xy(delta(&ext_sheet, neg_op).unwrap().data_sheet).data_sets[0].cells[row][0]);
        th::assert_close(log_v, expected, tol);
        th::assert_close(log_v, -neg_v, 1e-12);
    }

    // 3. Uncertainty propagation on MeanSdN & UpperLowerLimits: strictly increasing preserves bound order.
    let mean = 2.5_f64;
    let sd = 0.35_f64;
    let factor = 1e-6_f64;
    let op = Op::Preset(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: factor });

    let sd_sheet = th::xy_sheet("conc-sd", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&[mean, sd, 6.0])]]);
    let sd_delta = delta(&sd_sheet, op.clone()).unwrap();
    let sd_ep = run(&sd_sheet, op.clone(), Epm::ReplicateEndpoints).unwrap();
    let expected_mean = mean.log10() + factor.log10();
    let expected_delta_sd = sd / (mean * std::f64::consts::LN_10);
    let expected_ep_sd = 0.5 * ((mean + sd).log10() - (mean - sd).log10());
    th::assert_close(th::num(&th::as_xy(&sd_delta.data_sheet).data_sets[0].cells[0][0]), expected_mean, 1e-12);
    th::assert_close(th::num(&th::as_xy(&sd_delta.data_sheet).data_sets[0].cells[0][1]), expected_delta_sd, 1e-12);
    th::assert_close(th::num(&th::as_xy(&sd_ep.data_sheet).data_sets[0].cells[0][0]), expected_mean, 1e-12);
    th::assert_close(th::num(&th::as_xy(&sd_ep.data_sheet).data_sets[0].cells[0][1]), expected_ep_sd, 1e-12);

    // UpperLowerLimits: strictly increasing must NOT swap lower/upper exclusion notes or bounds.
    let mut ul_sheet = th::xy_sheet("conc-ul", SubcolumnMode::UpperLowerLimits, &[1.0], &[vec![th::nums(&[2.0, 1.0, 4.0])]]);
    ul_sheet.exclusion_notes.push(th::excl_note(0, 0, 1, "qc", "lower-note"));
    let ul_out = run(&ul_sheet, op.clone(), Epm::ReplicateEndpoints).unwrap();
    let ul_row = &th::as_xy(&ul_out.data_sheet).data_sets[0].cells[0];
    th::assert_close(th::num(&ul_row[0]), 2.0_f64.log10() - 6.0, 1e-12);
    th::assert_close(th::num(&ul_row[1]), 1.0_f64.log10() - 6.0, 1e-12);
    th::assert_close(th::num(&ul_row[2]), 4.0_f64.log10() - 6.0, 1e-12);
    assert_eq!(ul_out.data_sheet.exclusion_notes[0].coord, CellCoord::new(0, 0, 1));

    // 4. Degenerate inputs (v <= 0 -> blanked with warning; non-positive / NaN / Inf factor -> InvalidSpec).
    let deg_sheet = th::xy_sheet(
        "conc-deg",
        SubcolumnMode::Single,
        &[1.0, 2.0, 3.0],
        &[vec![vec![Cell::number(0.0)], vec![Cell::number(-5.0)], vec![Cell::number(1.0)]]],
    );
    let deg_out = run(&deg_sheet, op, Epm::ReplicateEndpoints).unwrap();
    let deg_cells = &th::as_xy(&deg_out.data_sheet).data_sets[0].cells;
    assert_eq!(deg_cells[0][0].value, CellValue::Empty);
    assert_eq!(deg_cells[1][0].value, CellValue::Empty);
    th::assert_close(th::num(&deg_cells[2][0]), -6.0, 1e-12);
    assert!(!deg_out.warnings.is_empty(), "expected domain warnings for v <= 0");

    for bad_factor in [0.0, -1e-6, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let bad_op = Op::Preset(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: bad_factor });
        assert!(matches!(delta(&deg_sheet, bad_op), Err(TransformError::InvalidSpec { .. })), "bad_factor={bad_factor}");
    }
}

/// A first-order slope says nothing about offsets around a stationary point or across a pole, so
/// mean with low and high offsets is blanked with a warning, as mean with SD is.
#[test]
fn delta_method_blanks_low_high_offsets_at_a_stationary_point_or_across_a_pole() {
    let row = |v: &[f64]| th::xy_sheet("mlh", SubcolumnMode::MeanLowHigh, &[1.0], &[vec![th::nums(v)]]);
    for (op, cells, mean_out, reason) in [
        (MathTransformPreset::Square, [0.0, 1.0, 2.0], 0.0, "stationary turning point"),
        (MathTransformPreset::Reciprocal, [1.0, 2.0, 3.0], 1.0, "discontinuity"),
        (MathTransformPreset::Reciprocal, [-1.0, 0.5, 1.0], -1.0, "discontinuity"),
    ] {
        let out = delta(&row(&cells), Op::Preset(op)).unwrap();
        let (r, w) = (th::into_xy(out.data_sheet).data_sets[0].cells[0].clone(), format!("{:?}", out.warnings));
        assert_eq!(
            (r[0].value.clone(), r[1].value.clone(), r[2].value.clone()),
            (CellValue::Number(mean_out), CellValue::Empty, CellValue::Empty),
            "{op:?}"
        );
        assert!(w.contains(reason), "{op:?}: {w}");
    }
    // Zero offsets are exact, and offsets clear of the pole keep the exact slope |-1/4| (sides swap).
    let exact = delta(&row(&[0.0, 0.0, 0.0]), Op::Preset(MathTransformPreset::Square)).unwrap();
    assert!(exact.warnings.is_empty(), "{:?}", exact.warnings);
    let clear = delta(&row(&[2.0, 1.0, 0.5]), Op::Preset(MathTransformPreset::Reciprocal)).unwrap();
    let r = th::into_xy(clear.data_sheet).data_sets[0].cells[0].clone();
    assert_eq!((r[1].active_number(), r[2].active_number()), (Some(0.125), Some(0.25)));
}

#[test]
fn delta_method_blanks_near_turning_point_square_and_user_expr_poles() {
    // Near-stationary Square (mean = 1e-16, spread = 1.0) straddles 0 across all summary modes.
    for (mode, cells) in [
        (SubcolumnMode::MeanLowHigh, vec![1e-16, 1.0, 1.0]),
        (SubcolumnMode::MeanSdN, vec![1e-16, 1.0, 5.0]),
        (SubcolumnMode::MeanSemN, vec![1e-16, 1.0, 5.0]),
        (SubcolumnMode::MeanSd, vec![1e-16, 1.0]),
        (SubcolumnMode::MeanSem, vec![1e-16, 1.0]),
    ] {
        let sheet = th::xy_sheet("sq-near-0", mode, &[1.0], &[vec![th::nums(&cells)]]);
        let out = delta(&sheet, Op::Preset(MathTransformPreset::Square)).unwrap();
        let row = &th::as_xy(&out.data_sheet).data_sets[0].cells[0];
        assert_eq!(row[1].value, CellValue::Empty, "{mode:?} spread must be blanked");
        if mode == SubcolumnMode::MeanLowHigh {
            assert_eq!(row[2].value, CellValue::Empty, "MeanLowHigh high offset must be blanked");
        }
        assert!(out.warnings.iter().any(|w| w.contains("stationary turning point")), "{mode:?}: {:?}", out.warnings);
    }

    // UserExpression with interior pole, endpoint pole, sign-flip pole, even-order pole, and turning point.
    for (expr, cells, expected_reason) in [
        ("1/Y", [1.0, 2.0, 5.0], "discontinuity"),
        ("1/Y", [1.0, 1.0, 5.0], "discontinuity"),
        ("1/(Y - 0.37)", [1.0, 1.0, 5.0], "discontinuity"),
        ("1/(Y - 0.37)^2", [1.0, 1.0, 5.0], "discontinuity"),
        ("Y^2", [1e-16, 1.0, 5.0], "stationary turning point"),
    ] {
        let sheet = th::xy_sheet("ue-deg", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&cells)]]);
        let out = delta(&sheet, Op::UserExpression(String::from(expr))).unwrap();
        let row = &th::as_xy(&out.data_sheet).data_sets[0].cells[0];
        assert_eq!(row[1].value, CellValue::Empty, "expr={expr} must blank spread");
        assert!(out.warnings.iter().any(|w| w.contains(expected_reason)), "expr={expr}: {:?}", out.warnings);
    }

    // Smooth monotonic UserExpression clear of its pole must still propagate finite-difference slope.
    let clear = th::xy_sheet("ue-ok", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&[2.0, 0.5, 5.0])]]);
    let out_ok = delta(&clear, Op::UserExpression(String::from("1/Y"))).unwrap();
    assert!(out_ok.warnings.is_empty(), "{:?}", out_ok.warnings);
    th::assert_close(th::num(&th::as_xy(&out_ok.data_sheet).data_sets[0].cells[0][1]), 0.125, 1e-10);
}

#[test]
fn user_expr_scale_free_poles_even_order_poles_one_sided_turning_and_zero_sd_asymmetric_ci() {
    use curvebook_doc::AsymmetricCiTransformPolicy;

    // 1. Scale-free sign-flip pole at 1e-10, edge asymptote 1/sqrt(Y) (normal & tiny scale),
    //    and even-order interior poles 1/(Y - 0.03)^2 & 1/(Y - 0.35)^2 across both delta & endpoints.
    for (expr, cells) in [
        ("1e-10 / (Y - 1e-10)", [1.5e-10, 1.0e-10, 5.0]),
        ("1 / sqrt(Y)", [1.0, 1.0, 5.0]),
        ("1e-10 / sqrt(Y)", [1.0, 1.0, 5.0]),
        ("1 / (Y - 0.03)^2", [1.0, 1.0, 5.0]),
        ("1 / (Y - 0.35)^2", [1.0, 1.0, 5.0]),
    ] {
        let sheet = th::xy_sheet("ue-pole2", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&cells)]]);
        for mode in [Epm::FirstOrderDeltaMethod, Epm::ReplicateEndpoints] {
            let out = run(&sheet, Op::UserExpression(String::from(expr)), mode).unwrap();
            let row = &th::as_xy(&out.data_sheet).data_sets[0].cells[0];
            assert_eq!(row[1].value, CellValue::Empty, "expr={expr} mode={mode:?} must blank spread");
            assert!(!out.warnings.is_empty(), "expr={expr} mode={mode:?} must emit warning");
        }
    }

    // 2. One-sided domain turning point `if(Y >= 0, Y^2, nan)` at mean = 1e-16, sd = 1.0 blanks spread.
    let one_sided = th::xy_sheet("ue-1s", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&[1e-16, 1.0, 5.0])]]);
    let out_1s = delta(&one_sided, Op::UserExpression(String::from("if(Y >= 0, Y^2, nan)"))).unwrap();
    assert_eq!(th::as_xy(&out_1s.data_sheet).data_sets[0].cells[0][1].value, CellValue::Empty);
    assert!(out_1s.warnings.iter().any(|w| w.contains("stationary turning point")), "{:?}", out_1s.warnings);

    // 3. F47: AsymmetricEndpoints on zero SD blanks CI bounds with warning instead of [g(m), g(m)].
    let zero_sd = th::xy_sheet("asym-zsd", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&[5.0, 0.0, 4.0])]]);
    let opts = super::MathTransformOptions {
        asymmetric_ci_policy: AsymmetricCiTransformPolicy::AsymmetricEndpoints,
        ..super::MathTransformOptions::default()
    };
    let out_asym =
        super::execute_math_transform_with_options(&zero_sd, None, Some(&Op::Log10), Epm::FirstOrderDeltaMethod, &opts, &TransformContext::default())
            .unwrap();
    let row = &th::as_xy(&out_asym.data_sheet).data_sets[0].cells[0];
    assert_eq!(row[1].value, CellValue::Empty, "zero-SD asymmetric lower CI must be blank");
    assert_eq!(row[2].value, CellValue::Empty, "zero-SD asymmetric upper CI must be blank");
    assert!(out_asym.warnings.iter().any(|w| w.contains("input spread is zero")), "{:?}", out_asym.warnings);
}
