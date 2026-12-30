use curvebook_doc::{
    BaselineOperation as Bo, Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, DataSheet, DocError, MAX_TITLE_BYTES, MultipleVariablesTable,
    NormalizeAnchor as Na, PartsOfWholeTable, SubcolumnMode, SurvivalTable, TableArchetype, TableKind, VariableRole, VariableSource,
};

use super::{BaselineKind as Bk, execute_normalize, execute_remove_baseline_kind};
use crate::error::TransformError;
use crate::formula::evaluate_calculated_variables;
use crate::ops::{TransformContext, TransformOutput};
use crate::test_helpers as th;

fn norm(s: &DataSheet, lo: Na, hi: Na, pct: bool, per_ds: bool) -> Result<TransformOutput, TransformError> {
    execute_normalize(s, &lo, &hi, pct, per_ds, &TransformContext::default())
}

fn base(s: &DataSheet, kind: Bk, op: Bo) -> Result<TransformOutput, TransformError> {
    execute_remove_baseline_kind(s, &kind, op, &TransformContext::default())
}

#[test]
fn aud04_08_normalize_mean_cv_row_normalizes_mean_when_cv_empty() {
    let rows = vec![th::nums(&[10.0, 5.0, 3.0]), vec![Cell::number(50.0), Cell::empty(), Cell::number(1.0)], th::nums(&[90.0, 10.0, 3.0])];
    let sheet = th::xy_sheet("cv-empty", SubcolumnMode::MeanCvN, &[1.0, 2.0, 3.0], &[rows]);
    let out_xy = th::into_xy(norm(&sheet, Na::ColumnMin, Na::ColumnMax, false, true).unwrap().data_sheet);
    for (r, exp) in [(0, 0.0), (1, 0.5), (2, 1.0)] {
        th::assert_close(th::num(&out_xy.data_sets[0].cells[r][0]), exp, 1e-12);
    }
    assert_eq!(out_xy.data_sets[0].cells[1][1].value, CellValue::Empty);
}

#[test]
fn aud04_09_normalize_and_baseline_reject_survival_and_negative_parts_of_whole() {
    let mut srv = SurvivalTable::new(1, 2).unwrap();
    (srv.times, srv.cohorts[0].cells) = (th::nums(&[5.0, 10.0]).into(), vec![vec![Cell::number(1.0)], vec![Cell::number(0.0)]].into());
    let srv_s = DataSheet::new("srv", "Survival", TableArchetype::Survival(srv)).unwrap();
    assert!(matches!(
        norm(&srv_s, Na::ColumnMin, Na::ColumnMax, false, true),
        Err(TransformError::IncompatibleTable { operation: "Normalize", kind: TableKind::Survival })
    ));
    assert!(matches!(
        base(&srv_s, Bk::Constant(1.0), Bo::Difference),
        Err(TransformError::IncompatibleTable { operation: "RemoveBaseline", kind: TableKind::Survival })
    ));

    let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
    pow.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(30.0)]].into();
    let pow_s = DataSheet::new("pow", "Slices", TableArchetype::PartsOfWhole(pow)).unwrap();
    assert!(matches!(
        norm(&pow_s, Na::FixedValue(20.0), Na::FixedValue(30.0), true, true),
        Err(TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::PartsOfWhole, row: 0, .. }))
    ));
    assert!(matches!(
        base(&pow_s, Bk::Constant(20.0), Bo::Difference),
        Err(TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::PartsOfWhole, row: 0, .. }))
    ));
}

#[test]
fn aud04_10_normalize_and_baseline_mean_cv_zero_input_mean_blanks_cv_with_warning() {
    let sheet = th::xy_sheet("cv-z", SubcolumnMode::MeanCvN, &[1.0], &[vec![th::nums(&[0.0, 25.0, 5.0])]]);
    for (out, exp_mean) in [
        (norm(&sheet, Na::FixedValue(-10.0), Na::FixedValue(10.0), true, true).unwrap(), 50.0),
        (base(&sheet, Bk::Constant(-5.0), Bo::Difference).unwrap(), 5.0),
    ] {
        let row0 = &th::as_xy(&out.data_sheet).data_sets[0].cells[0];
        th::assert_close(th::num(&row0[0]), exp_mean, 1e-12);
        assert_eq!(row0[1].value, CellValue::Empty);
        assert!(out.warnings.iter().any(|w| w.contains("input mean is zero")), "{:?}", out.warnings);
    }
}

#[test]
fn aud04_14_normalize_and_baseline_snapshot_all_calculated_mv_variables() {
    let mut mv = MultipleVariablesTable::new(2, 2).unwrap();
    (mv.variables[0].title, mv.variables[1].title) = (String::from("X"), String::from("Double"));
    mv.variables[0].cells = th::nums(&[10.0, 20.0]).into();
    mv.variables[1].set_calculated_formula("=X * 2");
    evaluate_calculated_variables(&mut mv, None).unwrap();
    let sheet = DataSheet::new("mv-nb", "MV NB", TableArchetype::MultipleVariables(mv)).unwrap();
    let ctx = TransformContext { selected_data_sets: vec![0], ..TransformContext::default() };
    for out in [
        execute_normalize(&sheet, &Na::ColumnMin, &Na::ColumnMax, true, true, &ctx).unwrap(),
        execute_remove_baseline_kind(&sheet, &Bk::Constant(5.0), Bo::Difference, &ctx).unwrap(),
    ] {
        let v1 = &th::as_mv(&out.data_sheet).variables[1];
        assert_eq!((v1.source.clone(), v1.role), (VariableSource::Entered, VariableRole::Continuous));
    }
}

#[test]
fn aud04_31_linear_baseline_overflow_safe_and_non_finite_baseline_guards() {
    let kind = Bk::FirstAndLastLinear { first_k: 1, last_k: 1 };
    let out = th::into_col(base(&th::col_sheet("lin-big", &[th::nums(&[-1e308, 5e307, 1e308])]), kind.clone(), Bo::Ratio).unwrap().data_sheet);
    th::assert_close(th::num(&out.data_sets[0].cells[0][0]), 1.0, 1e-12);
    assert_eq!(out.data_sets[0].cells[1][0].value, CellValue::Empty);
    th::assert_close(th::num(&out.data_sets[0].cells[2][0]), 1.0, 1e-12);

    let one = th::into_col(base(&th::col_sheet("lin-one", &[th::nums(&[1e308])]), kind, Bo::Ratio).unwrap().data_sheet);
    th::assert_close(th::num(&one.data_sets[0].cells[0][0]), 1.0, 1e-12);
}

#[test]
fn aud04_36_normalize_first_and_last_row_anchors_scan_non_empty_rows() {
    // Unexcluded blank padding rows are still scanned past for ragged/padded tables.
    let c0 = vec![Cell::empty(), Cell::number(10.0), Cell::number(20.0), Cell::number(30.0), Cell::empty(), Cell::empty()];
    let out_col =
        th::into_col(norm(&th::col_sheet("first-last", std::slice::from_ref(&c0)), Na::FirstRow, Na::LastRow, true, true).unwrap().data_sheet);
    for (r, exp) in [(1, 0.0), (2, 50.0), (3, 100.0)] {
        th::assert_close(th::num(&out_col.data_sets[0].cells[r][0]), exp, 1e-12);
    }

    // F44b (Decision #4): Excluding the first non-blank boundary row hard-fails naming row 1 and the column.
    let c1 = vec![Cell::excluded_number(999.0), Cell::number(100.0), Cell::number(200.0), Cell::empty(), Cell::empty(), Cell::empty()];
    let err = norm(&th::col_sheet("first-last-excl", &[c0, c1]), Na::FirstRow, Na::LastRow, true, true)
        .expect_err("excluded first boundary row must hard-fail");
    let msg = err.to_string();
    assert!(msg.contains("row 1") && msg.contains("column 2") && msg.contains("excluded"), "expected row 1 and column 2 in error, got: {msg}");

    // F44b (Decision #4): LastRow also hard-fails when the last non-blank row (even before trailing blanks) is excluded.
    let c_last = vec![Cell::number(10.0), Cell::number(20.0), Cell::excluded_number(30.0), Cell::empty()];
    let last_err = norm(&th::col_sheet("last-excl", &[c_last]), Na::FirstRow, Na::LastRow, true, true)
        .expect_err("excluded last non-blank boundary row must hard-fail");
    let last_msg = last_err.to_string();
    assert!(
        last_msg.contains("row 3") && last_msg.contains("column 1") && last_msg.contains("excluded"),
        "expected row 3 and column 1 in error, got: {last_msg}"
    );
}

#[test]
fn aud04_38_normalize_and_baseline_batched_swapped_notes() {
    let row = vec![Cell::number(10.0), Cell::excluded_number(1.0), Cell::number(2.0)];
    let mut sheet = th::xy_sheet("nb-swap", SubcolumnMode::MeanLowHigh, &[1.0, 2.0], &[vec![row.clone(); 2], vec![row; 2]]);
    sheet.exclusion_notes.extend([th::excl_note(0, 0, 1, "qc", "c0"), th::excl_note(1, 1, 1, "qc", "c1")]);
    let out = norm(&sheet, Na::FixedValue(20.0), Na::FixedValue(0.0), true, false).unwrap();
    let coords: Vec<_> = out.data_sheet.exclusion_notes.iter().map(|n| n.coord).collect();
    assert_eq!(coords, vec![CellCoord::new(0, 0, 2), CellCoord::new(1, 1, 2)]);
}

#[test]
fn aud04_45_normalize_and_baseline_validate_output_sheet_and_bound_long_titles() {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    col.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    let sheet = DataSheet::new("nb-long", "T".repeat(MAX_TITLE_BYTES), TableArchetype::Column(col)).unwrap();
    let out = norm(&sheet, Na::ColumnMin, Na::ColumnMax, true, true).unwrap();
    assert!(out.data_sheet.validate().is_ok() && out.data_sheet.title.len() <= MAX_TITLE_BYTES);
    let bad_ctx = TransformContext { output_id: Some(String::from("bad\0id")), ..TransformContext::default() };
    assert!(matches!(
        execute_remove_baseline_kind(&sheet, &Bk::Constant(1.0), Bo::Difference, &bad_ctx),
        Err(TransformError::Doc(DocError::InvalidIdentifier { .. }))
    ));
}

#[test]
fn aud04_48_baseline_percent_change_and_cv_avoid_premature_overflow() {
    let out = base(&th::col_sheet("pct-big", &[th::nums(&[1e308])]), Bk::Constant(1e307), Bo::PercentChange).unwrap();
    th::assert_close(th::num(&th::as_col(&out.data_sheet).data_sets[0].cells[0][0]), 900.0, 1e-10);
    let cv_sheet = th::xy_sheet("cv-norm-big", SubcolumnMode::MeanCvN, &[1.0], &[vec![th::nums(&[1e308, 5.0, 4.0])]]);
    let out_cv = norm(&cv_sheet, Na::FixedValue(0.0), Na::FixedValue(1e308), false, true).unwrap();
    th::assert_close(th::num(&th::as_xy(&out_cv.data_sheet).data_sets[0].cells[0][1]), 5.0, 1e-12);
}

#[test]
fn validate_baseline_cols_rejects_empty_and_out_of_bounds() {
    assert!(matches!(super::validate_baseline_cols(&[], 3), Err(TransformError::InvalidSpec { .. })));
    assert!(matches!(super::validate_baseline_cols(&[0, 3], 3), Err(TransformError::InvalidSpec { .. })));
    assert!(super::validate_baseline_cols(&[0, 2], 3).is_ok());
}

#[test]
fn linear_baseline_scales_extreme_x_without_collapsing_slope_to_zero() {
    // |X| >= 1e154 or |dx| < 1e-154 must normalize dx/dy before squaring instead of collapsing slope to 0.0.
    for x_scale in [1e160_f64, 1e-160_f64] {
        let xs = [1.0 * x_scale, 2.0 * x_scale, 3.0 * x_scale, 4.0 * x_scale];
        let ys = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::number(30.0)], vec![Cell::number(40.0)]];
        let sheet = th::xy_sheet("lin-scale", SubcolumnMode::Single, &xs, &[ys]);
        let out = base(&sheet, Bk::OlsLinearWithX { first_k: 2, last_k: 2 }, Bo::Difference).unwrap();
        let out_xy = th::as_xy(&out.data_sheet);
        for r in 0..4 {
            th::assert_close(th::num(&out_xy.data_sets[0].cells[r][0]), 0.0, 1e-10);
        }
    }
}

#[test]
fn normalize_rejects_one_ulp_anchor_span_and_preserves_nanomolar_scales() {
    let ulp_rows = vec![vec![Cell::number(0.1 + 0.2)], vec![Cell::number(0.1 + 0.2)], vec![Cell::number(0.1 + 0.2)]];
    let ulp_sheet = th::xy_sheet("norm-ulp", SubcolumnMode::Single, &[1.0, 2.0, 3.0], &[ulp_rows]);
    let err = norm(&ulp_sheet, Na::FixedValue(0.3), Na::ColumnMax, true, true);
    assert!(matches!(err, Err(TransformError::InvalidSpec { .. })), "expected InvalidSpec for 1-ULP anchor span, got {err:?}");

    // Genuine nanomolar and offset high-scale spans must still normalize cleanly.
    let nm_rows = vec![vec![Cell::number(1e-9)], vec![Cell::number(1.5e-9)], vec![Cell::number(2e-9)]];
    let nm_sheet = th::xy_sheet("norm-nm", SubcolumnMode::Single, &[1.0, 2.0, 3.0], &[nm_rows]);
    let nm_out = th::into_xy(norm(&nm_sheet, Na::ColumnMin, Na::ColumnMax, true, true).unwrap().data_sheet);
    th::assert_close(th::num(&nm_out.data_sets[0].cells[1][0]), 50.0, 1e-10);

    let hi_rows = vec![vec![Cell::number(1e6)], vec![Cell::number(1e6 + 2.0_f64.powi(-10))], vec![Cell::number(1e6 + 2.0_f64.powi(-9))]];
    let hi_sheet = th::xy_sheet("norm-hi", SubcolumnMode::Single, &[1.0, 2.0, 3.0], &[hi_rows]);
    let hi_out = th::into_xy(norm(&hi_sheet, Na::ColumnMin, Na::ColumnMax, true, true).unwrap().data_sheet);
    th::assert_close(th::num(&hi_out.data_sets[0].cells[1][0]), 50.0, 1e-12);
}
