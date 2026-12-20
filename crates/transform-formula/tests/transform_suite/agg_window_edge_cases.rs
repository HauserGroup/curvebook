use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, TableArchetype};
use curvebook_transform_formula::{
    FormulaEvalBudget, FormulaValue, TableEvalContext, TransformError, eval_column_expr_with_budget, evaluate_calculated_variables,
    evaluate_formula_for_sheet, parse_formula,
};

use crate::common::{ExpectVal, assert_approx, assert_formula_rows, mv_sheet, mv_table, num, txt};

#[test]
fn swag_combine_preserves_neumaier_compensation_for_sum_mean_and_geomean() {
    // HV-060: sliding window over outlier-spiked data triggers SwagWindow::pop stack transfers.
    // Preserving Neumaier compensation via `merge` recovers exact cancellation `1e16 + 1 + 1 - 1e16 = 2`.
    let vals = [num(1e16), num(1.0), num(1.0), num(-1e16), num(1e16), num(3.0), num(4.0), num(-1e16)];
    let s = mv_sheet("swag-comp", &[("X", &vals)]);
    assert_formula_rows(&s, None, "rolling_sum(X, 4)", &[(3, ExpectVal::Num(2.0)), (7, ExpectVal::Num(7.0))], 1e-12);
    assert_formula_rows(&s, None, "rolling_mean(X, 4)", &[(3, ExpectVal::Num(0.5)), (7, ExpectVal::Num(1.75))], 1e-12);

    // Framed geo_mean with huge/tiny cancelling factors triggers GeoMeanAgg::combine Neumaier merge.
    let gvals = [num(1e150), num(2.0), num(4.0), num(1e-150), num(1e150), num(8.0), num(2.0), num(1e-150)];
    let sg = mv_sheet("swag-geo", &[("G", &gvals)]);
    let expected_row3 = 8.0_f64.powf(0.25);
    let expected_row7 = 16.0_f64.powf(0.25);
    assert_formula_rows(
        &sg,
        None,
        "geo_mean(G) OVER (ROWS BETWEEN 3 PRECEDING AND CURRENT ROW)",
        &[(3, ExpectVal::Num(expected_row3)), (7, ExpectVal::Num(expected_row7))],
        1e-11,
    );
}

#[test]
fn streaming_geomean_and_unstable_sort_quantiles_match_exact_values() {
    // HV-263: streaming Neumaier GeoMean and unstable-sorted Median / IQR / Percentile.
    let vals = [num(8.0), num(2.0), num(32.0), num(4.0), num(16.0)];
    let s = mv_sheet("agg-quant", &[("X", &vals)]);
    assert_formula_rows(&s, None, "geo_mean(X)", &[(0, ExpectVal::Num(8.0))], 1e-12);
    assert_formula_rows(&s, None, "median(X)", &[(0, ExpectVal::Num(8.0))], 1e-12);
    assert_formula_rows(&s, None, "iqr(X, 7)", &[(0, ExpectVal::Num(12.0))], 1e-12);
    assert_formula_rows(&s, None, "percentile(X, 50, 7)", &[(0, ExpectVal::Num(8.0))], 1e-12);
    assert_formula_rows(
        &s,
        None,
        "median(X) OVER (ROWS BETWEEN 2 PRECEDING AND CURRENT ROW)",
        &[(2, ExpectVal::Num(8.0)), (4, ExpectVal::Num(16.0))],
        1e-12,
    );

    let non_pos = mv_sheet("geo-neg", &[("X", &[num(4.0), num(0.0), num(16.0)])]);
    assert_formula_rows(&non_pos, None, "geo_mean(X)", &[(0, ExpectVal::Missing)], 1e-12);
}

#[test]
fn cumprod_unframed_and_framed_handle_intermediate_overflow_underflow_and_zero() {
    // HV-310: [1e200, 1e200, 1e-200] must recover 1e200 at row 2; [1e200, 1e200, 0.0] must yield 0.0.
    let s_ovf = mv_sheet("cp-ovf", &[("X", &[num(1e200), num(1e200), num(1e-200)])]);
    for formula in ["cumprod(X)", "cumprod(X) OVER (ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)"] {
        let out = evaluate_formula_for_sheet(formula, &s_ovf, None).unwrap();
        assert_approx(out[0].as_finite_f64().unwrap(), 1e200, 1e188);
        assert_eq!(out[1], FormulaValue::Missing);
        let r2 = out[2].as_finite_f64().expect("row 2 must recover finite 1e200");
        assert!((r2 - 1e200).abs() <= 1e-12 * 1e200, "{formula}: got {r2:e}");
    }

    let s_zero = mv_sheet("cp-zero", &[("X", &[num(1e200), num(1e200), num(0.0)])]);
    for formula in ["cumprod(X)", "cumprod(X) OVER (ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)"] {
        let out = evaluate_formula_for_sheet(formula, &s_zero, None).unwrap();
        assert_eq!(out[2], FormulaValue::Number(0.0), "{formula}: expected 0.0 at row 2");
    }

    let s_sign = mv_sheet("cp-sign", &[("X", &[num(-1e200), num(1e200), num(1e-200)])]);
    let out_sign = evaluate_formula_for_sheet("cumprod(X)", &s_sign, None).unwrap();
    let r2 = out_sign[2].as_finite_f64().unwrap();
    assert!((r2 - (-1e200)).abs() <= 1e-12 * 1e200, "got {r2:e}");

    let s_exact = mv_sheet("cp-exact", &[("X", &[num(2.0), num(3.0), num(-4.0)])]);
    assert_formula_rows(&s_exact, None, "cumprod(X)", &[(0, ExpectVal::Num(2.0)), (1, ExpectVal::Num(6.0)), (2, ExpectVal::Num(-24.0))], 0.0);
}

#[test]
fn rolling_mean_and_sum_reject_both_width_and_explicit_window_frame() {
    // HV-311: specifying both explicit width W and ROWS window frame must return InvalidSpec.
    let s = mv_sheet("roll-err", &[("X", &[num(1.0), num(2.0), num(3.0)]), ("T", &[num(1.0), num(2.0), num(3.0)])]);
    for expr in [
        "rolling_mean(X, 2) OVER (ORDER BY T ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)",
        "rolling_sum(X, 2) OVER (ORDER BY T ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)",
    ] {
        assert!(matches!(evaluate_formula_for_sheet(expr, &s, None), Err(TransformError::InvalidSpec { .. })), "expected InvalidSpec for `{expr}`");
    }
    // Single-argument rolling_mean/rolling_sum with explicit frame remains valid.
    assert_formula_rows(
        &s,
        None,
        "rolling_mean(X) OVER (ORDER BY T ROWS BETWEEN 1 PRECEDING AND CURRENT ROW)",
        &[(0, ExpectVal::Num(1.0)), (1, ExpectVal::Num(1.5)), (2, ExpectVal::Num(2.5))],
        1e-12,
    );
}

#[test]
fn blank_and_whitespace_text_is_consistently_missing_in_valid_partition_and_order_by() {
    // HV-312: empty/whitespace FormulaValue::Text must be treated as Missing in is_valid, PARTITION BY, and ORDER BY.
    assert!(!FormulaValue::Text(String::new()).is_valid());
    assert!(!FormulaValue::Text(String::from("   \t ")).is_valid());
    assert!(FormulaValue::Text(String::from("A")).is_valid());

    let s = mv_sheet("blank-order", &[("S", &[txt("b"), txt("a"), txt("c")]), ("Flag", &[num(1.0), num(0.0), num(1.0)])]);
    // Construct computed empty string "" on row 1 via if(Flag, S, "") so ORDER BY sees FormulaValue::Text("").
    let out_last = evaluate_formula_for_sheet("row_number() OVER (ORDER BY if(Flag, S, \"\") ASC NULLS LAST)", &s, None).unwrap();
    // "b" -> 1, "c" -> 2, "" (missing, NULLS LAST) -> 3.
    assert_eq!(out_last[0], FormulaValue::Number(1.0));
    assert_eq!(out_last[2], FormulaValue::Number(2.0));
    assert_eq!(out_last[1], FormulaValue::Number(3.0));

    let out_first = evaluate_formula_for_sheet("row_number() OVER (ORDER BY if(Flag, S, \"\") ASC NULLS FIRST)", &s, None).unwrap();
    assert_eq!(out_first[1], FormulaValue::Number(1.0));
    assert_eq!(out_first[0], FormulaValue::Number(2.0));
    assert_eq!(out_first[2], FormulaValue::Number(3.0));
}

#[test]
fn calculated_variables_dag_threads_rng_counter_across_columns() {
    // HV-439: two calculated columns using gauss()/rnd() must not receive identical draws.
    let mut mv = MultipleVariablesTable::new(4, 20).unwrap();
    mv.variables[0].title = String::from("NoiseA");
    mv.variables[1].title = String::from("NoiseB");
    mv.variables[2].title = String::from("RndA");
    mv.variables[3].title = String::from("RndB");
    mv.variables[0].set_calculated_formula("=gauss(0, 1)");
    mv.variables[1].set_calculated_formula("=gauss(0, 1)");
    mv.variables[2].set_calculated_formula("=rnd()");
    mv.variables[3].set_calculated_formula("=rnd()");

    evaluate_calculated_variables(&mut mv, None).unwrap();
    let a: Vec<f64> = mv.variables[0].cells.iter().filter_map(Cell::active_number).collect();
    let b: Vec<f64> = mv.variables[1].cells.iter().filter_map(Cell::active_number).collect();
    assert_eq!(a.len(), 20);
    assert_ne!(a, b, "NoiseA and NoiseB must receive independent gauss() streams");

    let ra: Vec<f64> = mv.variables[2].cells.iter().filter_map(Cell::active_number).collect();
    let rb: Vec<f64> = mv.variables[3].cells.iter().filter_map(Cell::active_number).collect();
    assert_eq!(ra.len(), 20);
    assert_ne!(ra, rb, "RndA and RndB must receive independent rnd() streams");
}

#[test]
fn coalesce_short_circuits_once_all_rows_are_valid() {
    // HV-442: coalesce(Populated, fallback_1, fallback_2) must not evaluate or charge ops for fallbacks
    // once all rows are already valid.
    let n = 100;
    let pop: Vec<Cell> = (0..n).map(|i| num(i as f64 + 1.0)).collect();
    let mv = mv_table(&[("Pop", &pop)]);
    let sheet = DataSheet::new("coal-sc", "Coalesce SC", TableArchetype::MultipleVariables(mv)).unwrap();
    let ctx = TableEvalContext::new(&sheet, None);

    let short_expr = parse_formula("coalesce(Pop, sin(Pop) + cos(Pop) + exp(Pop), sqrt(Pop) + ln(Pop))").unwrap();
    let one_arg_expr = parse_formula("coalesce(Pop)").unwrap();

    let mut b_short = FormulaEvalBudget::default();
    let out_short = eval_column_expr_with_budget(&short_expr, &ctx, None, &mut b_short).unwrap();
    let mut b_one = FormulaEvalBudget::default();
    let out_one = eval_column_expr_with_budget(&one_arg_expr, &ctx, None, &mut b_one).unwrap();

    assert_eq!(out_short, out_one);
    assert_eq!(b_short.ops_used(), b_one.ops_used(), "short-circuited coalesce must not charge ops for unevaluated fallbacks");
}
