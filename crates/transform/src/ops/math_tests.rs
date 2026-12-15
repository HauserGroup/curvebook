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
