//! Independent D1 oracle tests closing coverage gaps in `curvebook-transform`.
//!
//! Provenance:
//! - Black-box reference values were computed in base R 4.5.2 (`mean`, `sd`, `qt`, `binom.test`,
//!   `prop.test(..., correct=FALSE)`, `splinefun(..., method="natural")` + `uniroot`) and exact
//!   analytical calculus / Yeh & Kwan (1978) trapezoidal AUC + Bailer (1988) variance formulas.

use crate::common::{col_nums, num, sheet, xy_single};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CurveCalculusOp, CurveCalculusSpec, FractionDenominator, FractionOfTotalSpec, ProportionCiMethod, ResultCell,
    ResultStatus, RowStatisticsSpec, RowSummaryKind, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_testkit::oracle::CaseFile;
use curvebook_transform::curve::{AucWindowOptions, compute_windowed_auc, execute_curve_calculus};
use curvebook_transform::ops::{TransformContext, execute_fraction_of_total, execute_row_statistics};
use curvebook_transform::spline::fit_natural_cubic_spline;

const CORE_GAP_ORACLES: &str = include_str!("../oracles/core_gap_oracles.json");
const LINEWEAVER_BURK_ORACLES: &str = include_str!("../oracles/lineweaver_burk.json");
const WINDOW_PRUNE_ORACLES: &str = include_str!("../oracles/transform_window_prune_oracles.json");
const SIMULATE_PHARMA_ORACLES: &str = include_str!("../oracles/transform_simulate_and_pharma_oracles.json");

fn load_core_gap_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/transform/tests/oracles/core_gap_oracles.json", CORE_GAP_ORACLES).unwrap()
}

fn load_window_prune_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/transform/tests/oracles/transform_window_prune_oracles.json", WINDOW_PRUNE_ORACLES).unwrap()
}

fn load_simulate_pharma_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/transform/tests/oracles/transform_simulate_and_pharma_oracles.json", SIMULATE_PHARMA_ORACLES).unwrap()
}

fn cell_f64(cell: &ResultCell) -> Option<f64> {
    match *cell {
        ResultCell::Number { value, .. } => Some(value),
        _ => None,
    }
}

#[test]
fn execute_row_statistics_matches_r_4_5_2_arithmetic_and_geometric_summaries() {
    let cf = load_core_gap_oracles();
    let case = cf.case("row_statistics_arithmetic_and_geometric").unwrap();
    let row_vals = case.input_f64_vec(&cf.file, "row_vals").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(5), 1, 1).unwrap();
    xy.x_cells[0][0] = num(1.0);
    for (s, &v) in row_vals.iter().enumerate() {
        xy.data_sets[0].cells[0][s] = num(v);
    }
    let data_sheet = sheet("ds-row-stats", TableArchetype::Xy(xy));
    let ctx = TransformContext::default();

    let run_kind = |summary: RowSummaryKind| {
        let spec = RowStatisticsSpec { summary, upper_percentile: None };
        let analysis = AnalysisSpec::new("a-rs", "Row Stats", AnalysisKind::RowStatistics(spec.clone())).unwrap();
        let res = execute_row_statistics(&data_sheet, &analysis, &spec, &ctx).unwrap();
        assert_eq!(res.status, ResultStatus::UpToDate);
        res.tabs[0].rows[0].clone()
    };

    let row_sd = run_kind(RowSummaryKind::MeanSd);
    let row_sem = run_kind(RowSummaryKind::MeanSem);
    let row_ci = run_kind(RowSummaryKind::MeanCi);
    let row_gsd = run_kind(RowSummaryKind::GeometricMeanSd);
    let row_gci = run_kind(RowSummaryKind::GeometricMeanCi);

    cf.assert_case(
        "row_statistics_arithmetic_and_geometric",
        &[
            ("row_mean", cell_f64(&row_sd[0]).unwrap().into()),
            ("row_sd", cell_f64(&row_sd[1]).unwrap().into()),
            ("row_sem", cell_f64(&row_sem[1]).unwrap().into()),
            ("row_ci_lo", cell_f64(&row_ci[1]).unwrap().into()),
            ("row_ci_hi", cell_f64(&row_ci[2]).unwrap().into()),
            ("row_gmean", cell_f64(&row_gsd[0]).unwrap().into()),
            ("row_gsd", cell_f64(&row_gsd[1]).unwrap().into()),
            ("row_gci_lo", cell_f64(&row_gci[1]).unwrap().into()),
            ("row_gci_hi", cell_f64(&row_gci[2]).unwrap().into()),
        ],
    );
}

#[test]
fn execute_fraction_of_total_matches_r_4_5_2_clopper_pearson_and_wilson_cis() {
    let cf = load_core_gap_oracles();
    let case = cf.case("fraction_of_total_clopper_pearson_and_wilson").unwrap();
    let counts = case.input_f64_vec(&cf.file, "counts").unwrap();
    let data_sheet = col_nums("ds-fot", &[("Counts", &counts)]);
    let ctx = TransformContext::default();

    let cp_spec =
        FractionOfTotalSpec { denominator: FractionDenominator::ColumnTotal, output_percent: false, ci_method: ProportionCiMethod::ClopperPearson };
    let cp_analysis = AnalysisSpec::new("a-cp", "FoT CP", AnalysisKind::FractionOfTotal(cp_spec)).unwrap();
    let cp_res = execute_fraction_of_total(&data_sheet, &cp_analysis, &cp_spec, &ctx).unwrap();
    let cp_row = &cp_res.tabs[0].rows[0];

    let w_spec = FractionOfTotalSpec { denominator: FractionDenominator::ColumnTotal, output_percent: false, ci_method: ProportionCiMethod::Wilson };
    let w_analysis = AnalysisSpec::new("a-w", "FoT Wilson", AnalysisKind::FractionOfTotal(w_spec)).unwrap();
    let w_res = execute_fraction_of_total(&data_sheet, &w_analysis, &w_spec, &ctx).unwrap();
    let w_row = &w_res.tabs[0].rows[0];

    cf.assert_case(
        "fraction_of_total_clopper_pearson_and_wilson",
        &[
            ("fot_cp_frac", cell_f64(&cp_row[0]).unwrap().into()),
            ("fot_cp_lo", cell_f64(&cp_row[1]).unwrap().into()),
            ("fot_cp_hi", cell_f64(&cp_row[2]).unwrap().into()),
            ("fot_w_lo", cell_f64(&w_row[1]).unwrap().into()),
            ("fot_w_hi", cell_f64(&w_row[2]).unwrap().into()),
        ],
    );
}

#[test]
fn compute_windowed_auc_execute_curve_calculus_and_spline_solve_inverse_match_oracles() {
    let cf = load_core_gap_oracles();

    // 1. Partial-window AUC on y = 2x + 1 over x in [0, 4], clipped to window [0.5, 3.5].
    let auc_case = cf.case("windowed_auc_linear_exact").unwrap();
    let ax = auc_case.input_f64_vec(&cf.file, "x").unwrap();
    let ay = auc_case.input_f64_vec(&cf.file, "y").unwrap();
    let ase = auc_case.input_f64_vec(&cf.file, "se").unwrap();
    let pts: Vec<(f64, f64, Option<f64>)> = ax.into_iter().zip(ay).zip(ase).map(|((x, y), s)| (x, y, Some(s))).collect();
    let opts = AucWindowOptions {
        x_min: Some(auc_case.setting_f64(&cf.file, "x_min").unwrap()),
        x_max: Some(auc_case.setting_f64(&cf.file, "x_max").unwrap()),
        ..AucWindowOptions::default()
    };
    let auc = compute_windowed_auc(&pts, &opts).unwrap();
    cf.assert_single("windowed_auc_linear_exact", auc.auc.total_area);

    // 2. execute_curve_calculus: FirstDerivative and CumulativeIntegral on y = 3x + 2.
    let calc_case = cf.case("curve_calculus_linear_exact").unwrap();
    let xs = calc_case.input_f64_vec(&cf.file, "x").unwrap();
    let ys = calc_case.input_f64_vec(&cf.file, "y").unwrap();
    let data_sheet = xy_single("ds-calc", &xs, &[&ys]);
    let ctx = TransformContext::default();

    let d_spec = CurveCalculusSpec { operation: CurveCalculusOp::FirstDerivative };
    let d_an = AnalysisSpec::new("a-deriv", "Deriv", AnalysisKind::CurveCalculus(d_spec)).unwrap();
    let d_res = execute_curve_calculus(&data_sheet, &d_an, &d_spec, &ctx).unwrap();
    assert_eq!(d_res.status, ResultStatus::UpToDate);
    let coord_tab = d_res.tabs.iter().find(|t| t.rows.len() == 5).unwrap();

    let i_spec = CurveCalculusSpec { operation: CurveCalculusOp::CumulativeIntegral { baseline: 0.0 } };
    let i_an = AnalysisSpec::new("a-int", "Int", AnalysisKind::CurveCalculus(i_spec)).unwrap();
    let i_res = execute_curve_calculus(&data_sheet, &i_an, &i_spec, &ctx).unwrap();
    let int_tab = i_res.tabs.iter().find(|t| t.rows.len() == 5).unwrap();

    cf.assert_case(
        "curve_calculus_linear_exact",
        &[("deriv_interior", cell_f64(&coord_tab.rows[2][1]).unwrap().into()), ("cum_int_end", cell_f64(&int_tab.rows[4][1]).unwrap().into())],
    );

    // 3. Natural cubic spline solve_inverse against R 4.5.2 splinefun(..., method="natural") + uniroot.
    let sp_case = cf.case("natural_cubic_spline_solve_inverse").unwrap();
    let spx = sp_case.input_f64_vec(&cf.file, "x").unwrap();
    let spy = sp_case.input_f64_vec(&cf.file, "y").unwrap();
    let spline_pts: Vec<(f64, f64)> = spx.into_iter().zip(spy).collect();
    let spline = fit_natural_cubic_spline(&spline_pts).unwrap();
    let roots_2 = spline.solve_inverse(2.0, 0.0, 4.0);
    let roots_4 = spline.solve_inverse(4.0, 0.0, 4.0);
    assert_eq!(roots_2.len(), 1);
    assert_eq!(roots_4.len(), 1);
    cf.assert_case("natural_cubic_spline_solve_inverse", &[("spline_inv_2", roots_2[0].into()), ("spline_inv_4", roots_4[0].into())]);
    assert!(spline.solve_inverse(f64::NAN, 0.0, 4.0).is_empty());
    assert!(spline.solve_inverse(2.0, 4.0, 0.0).is_empty());
}

#[test]
fn d1_oracle_lineweaver_burk_exact_and_noisy_match_r_4_5_2() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, DataSheet, ErrorPropagationMode, PharmacologyTransformPreset, SheetId, TableArchetype,
        TransformAnalysisSpec, XyTable,
    };
    use curvebook_testkit::assert_approx_eq;
    use curvebook_transform::{TransformContext, execute_analysis_transform};

    let cf = CaseFile::from_json_str("crates/transform/tests/oracles/lineweaver_burk.json", LINEWEAVER_BURK_ORACLES).unwrap();

    // 1. Exact Michaelis-Menten curve with S = 0 boundary row: v = 100 * S / (2 + S) -> blanked at S = 0.
    let exact_s = cf.case("lineweaver_burk_exact_mm").unwrap().input_f64_vec(&cf.file, "s").unwrap();
    let mut xy0 = XyTable::new(SubcolumnMode::Single, 1, exact_s.len()).unwrap();
    xy0.x_title = String::from("[S]");
    xy0.data_sets[0].title = String::from("Velocity");
    for (r, &s) in exact_s.iter().enumerate() {
        xy0.set_x_cell(r, Cell::number(s)).unwrap();
        let v = if s == 0.0 { 0.0 } else { 100.0 * s / (2.0 + s) };
        xy0.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let sheet0 = DataSheet::new(SheetId::new("xy-lb-exact"), "MM Exact", TableArchetype::Xy(xy0)).unwrap();
    let lb_kind = AnalysisKind::Transform(TransformAnalysisSpec::Math {
        x_transform: None,
        y_transform: None,
        error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
        pharmacology_preset: Some(PharmacologyTransformPreset::LineweaverBurk),
        interchange_xy: false,
        zero_x_substitute: None,
        asymmetric_ci_policy: Default::default(),
    });
    let rs0 = execute_analysis_transform(
        &sheet0,
        &AnalysisSpec::new(SheetId::new("res-lb0"), sheet0.id.clone(), lb_kind.clone()).unwrap(),
        &TransformContext::default(),
    )
    .unwrap();
    let TableArchetype::Xy(out0) = &rs0.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected XY");
    };
    assert_eq!(out0.x_title, "1 / [S]");
    assert!(out0.x_summary_at(0).unwrap().is_none() && out0.data_sets[0].cells[0][0].active_number().is_none());
    cf.assert_case(
        "lineweaver_burk_exact_mm",
        &[
            ("apparent_vmax", rs0.lookup_scalar("Apparent Vmax", Some(0)).unwrap().into()),
            ("apparent_km", rs0.lookup_scalar("Apparent Km", Some(0)).unwrap().into()),
            ("r_squared", rs0.lookup_scalar("Lineweaver-Burk R squared", Some(0)).unwrap().into()),
        ],
    );
    assert!(rs0.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("distortion")));

    // 2. Noisy kinetics verified against R 4.6.1 `stats::lm(I(1/v) ~ I(1/s))`.
    let noisy_case = cf.case("lineweaver_burk_noisy_r461").unwrap();
    let s_lb = noisy_case.input_f64_vec(&cf.file, "s").unwrap();
    let v_lb = noisy_case.input_f64_vec(&cf.file, "v").unwrap();
    let xy_n = xy_single("xy-lb-noisy", &s_lb, &[&v_lb]);
    let rs_n = execute_analysis_transform(
        &xy_n,
        &AnalysisSpec::new(SheetId::new("res-lbn"), xy_n.id.clone(), lb_kind.clone()).unwrap(),
        &TransformContext::default(),
    )
    .unwrap();
    let TableArchetype::Xy(out_n) = &rs_n.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected XY");
    };
    for (r, (&s, &v)) in s_lb.iter().zip(v_lb.iter()).enumerate() {
        assert_approx_eq(out_n.x_summary_at(r).unwrap().unwrap(), 1.0 / s, 1e-14, 1e-14, "1/S cell");
        assert_approx_eq(out_n.data_sets[0].cells[r][0].active_number().unwrap(), 1.0 / v, 1e-14, 1e-14, "1/v cell");
    }
    cf.assert_case(
        "lineweaver_burk_noisy_r461",
        &[
            ("apparent_vmax", rs_n.lookup_scalar("Apparent Vmax", Some(0)).unwrap().into()),
            ("apparent_km", rs_n.lookup_scalar("Apparent Km", Some(0)).unwrap().into()),
            ("r_squared", rs_n.lookup_scalar("Lineweaver-Burk R squared", Some(0)).unwrap().into()),
        ],
    );

    // 3. A constant rate leaves nothing for 1/S to explain, so R squared (1 - SSE/SST = 0/0) is undefined.
    let flat = xy_single("xy-lb-flat", &[1.0, 2.0, 4.0, 8.0], &[&[0.1; 4]]);
    let spec = AnalysisSpec::new(SheetId::new("res-lbf"), flat.id.clone(), lb_kind).unwrap();
    let rs_f = execute_analysis_transform(&flat, &spec, &TransformContext::default()).unwrap();
    assert_eq!(rs_f.lookup_scalar("Lineweaver-Burk R squared", Some(0)), None);
    assert_approx_eq(rs_f.lookup_scalar("Apparent Vmax", Some(0)).unwrap(), 0.1, 1e-14, 1e-14, "flat Vmax");
}

#[test]
fn execute_analysis_transform_dispatches_curve_and_spline_analyses() {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::{AreaUnderCurveSpec, SplineLowessSpec};
    use curvebook_transform::{TransformContext, TransformError, execute_analysis_transform, execute_analysis_transform_cancellable};

    let sheet = xy_single("xy-dispatch", &[0.0, 1.0, 2.0, 3.0], &[&[0.0, 2.0, 4.0, 6.0]]);
    let ctx = TransformContext::default();

    let auc_an = AnalysisSpec::new("an-auc", "xy-dispatch", AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default())).unwrap();
    let auc_res = execute_analysis_transform(&sheet, &auc_an, &ctx).unwrap();
    // oracle: analytical trapezoid integral of y = 2x over [0, 3] equals 9.0
    assert!((auc_res.lookup_scalar("NetArea", Some(0)).unwrap() - 9.0).abs() < 1e-12);

    let spline_an = AnalysisSpec::new("an-sp", "xy-dispatch", AnalysisKind::FitSplineLowess(SplineLowessSpec::default())).unwrap();
    let spline_res = execute_analysis_transform(&sheet, &spline_an, &ctx).unwrap();
    assert_eq!(spline_res.status, ResultStatus::UpToDate);

    let calc_an =
        AnalysisSpec::new("an-calc", "xy-dispatch", AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::FirstDerivative }))
            .unwrap();
    let cancelled = AtomicBool::new(true);
    assert_eq!(execute_analysis_transform_cancellable(&sheet, &calc_an, &ctx, Some(&cancelled)), Err(TransformError::Cancelled));
}

#[test]
fn x_axis_title_names_the_transformed_quantity() {
    use curvebook_doc::{ErrorPropagationMode, MathTransformPreset as Preset, TransformAnalysisSpec};
    let long = "D".repeat(curvebook_doc::MAX_TITLE_BYTES);
    let log_m = Some(Preset::ConcentrationToLogM { molar_unit_factor: 1e-6 });
    for (title, preset, expected) in [
        ("Dose (uM)", log_m, "log10[Dose (M)]"),
        ("Dose (\u{b5}M)", log_m, "log10[Dose (M)]"),
        ("Agonist (R) (nM)", log_m, "log10[Agonist (R) (M)]"),
        ("Dose", log_m, "log10[Dose (M)]"),
        ("", log_m, "log10[M]"),
        ("Dose (nM)", Some(Preset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-9 }), "-log10[Dose (M)]"),
        ("Dose (uM)", Some(Preset::Log10), "log10(Dose (uM))"),
        ("Dose", Some(Preset::Reciprocal), "1 / Dose"),
        ("Dose (uM)", None, "Dose (uM)"),
        (long.as_str(), Some(Preset::Ln), ""),
    ] {
        let mut source = xy_single("xy-title", &[0.01, 1.0, 10.0], &[&[1.0, 2.0, 3.0]]);
        let TableArchetype::Xy(xy) = &mut source.archetype else { panic!("expected XY") };
        xy.x_title = title.to_owned();
        let spec = TransformAnalysisSpec::Math {
            x_transform: preset,
            y_transform: None,
            error_propagation: ErrorPropagationMode::FirstOrderDeltaMethod,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: Default::default(),
        };
        let out = curvebook_transform::execute_transform(&source, &spec, &TransformContext::default()).unwrap();
        let TableArchetype::Xy(xy) = &out.data_sheet.archetype else { panic!("expected XY") };
        assert!(xy.x_title.len() <= curvebook_doc::MAX_TITLE_BYTES);
        if !expected.is_empty() {
            assert_eq!(xy.x_title, expected);
        }
    }
}

#[test]
fn formula_window_functions_match_pandas_3_1_2() {
    use curvebook_doc::{Cell, VariableRole};
    use curvebook_transform::{FormulaValue, evaluate_formula_for_sheet};

    use crate::common::{mv_sheet_roles, txt};

    let cf = load_window_prune_oracles();
    let case = cf.case("formula_window_functions_pandas").unwrap();
    let g_vals = case.input_str_vec(&cf.file, "G").unwrap();
    let x_vals = case.input_f64_vec(&cf.file, "X").unwrap();
    let y_vals = case.input_f64_vec(&cf.file, "Y").unwrap();
    let sentinel = case.setting_f64(&cf.file, "rolling_missing_sentinel").unwrap();

    let g_cells: Vec<Cell> = g_vals.iter().map(|s| txt(s)).collect();
    let x_cells: Vec<Cell> = x_vals.iter().copied().map(num).collect();
    let y_cells: Vec<Cell> = y_vals.iter().copied().map(num).collect();
    let sheet = mv_sheet_roles(
        "mv-win-oracle",
        &[("G", VariableRole::Categorical, &g_cells), ("X", VariableRole::Continuous, &x_cells), ("Y", VariableRole::Continuous, &y_cells)],
    );

    let eval_finite_vec = |expr: &str| -> Vec<f64> {
        evaluate_formula_for_sheet(expr, &sheet, None)
            .unwrap_or_else(|e| panic!("formula `{expr}` failed: {e:?}"))
            .into_iter()
            .map(|v| v.as_finite_f64().unwrap_or_else(|| panic!("`{expr}` produced non-finite/missing {v:?}")))
            .collect()
    };

    let eval_rolling_vec = |expr: &str| -> Vec<f64> {
        let vals = evaluate_formula_for_sheet(expr, &sheet, None).unwrap_or_else(|e| panic!("formula `{expr}` failed: {e:?}"));
        assert_eq!(vals[0], FormulaValue::Missing, "`{expr}` row 0 warm-up must be Missing");
        assert_eq!(vals[1], FormulaValue::Missing, "`{expr}` row 1 warm-up must be Missing");
        vals.into_iter().map(|v| v.as_finite_f64().unwrap_or(sentinel)).collect()
    };

    cf.assert_case(
        "formula_window_functions_pandas",
        &[
            ("row_number_over_g_x", eval_finite_vec("row_number() OVER (PARTITION BY G ORDER BY X)").into()),
            ("rank_midrank_y", eval_finite_vec("rank(Y)").into()),
            ("rank_sql_over_y", eval_finite_vec("rank() OVER (ORDER BY Y)").into()),
            ("dense_rank_y", eval_finite_vec("dense_rank(Y)").into()),
            ("zscore_y", eval_finite_vec("zscore(Y)").into()),
            ("cumprod_over_g_x", eval_finite_vec("cumprod(Y) OVER (PARTITION BY G ORDER BY X)").into()),
            ("cummean_over_g_x", eval_finite_vec("cummean(Y) OVER (PARTITION BY G ORDER BY X)").into()),
            ("lag_y_1_default", eval_finite_vec("lag(Y, 1, -99)").into()),
            ("lead_y_2_default", eval_finite_vec("lead(Y, 2, -99)").into()),
            ("rolling_mean_y_3", eval_rolling_vec("rolling_mean(Y, 3)").into()),
            ("rolling_sum_y_3", eval_rolling_vec("rolling_sum(Y, 3)").into()),
        ],
    );
}

#[test]
fn formula_conditional_aggregates_match_pandas_and_numpy() {
    use curvebook_doc::{Cell, VariableRole};
    use curvebook_transform::evaluate_formula_for_sheet;

    use crate::common::{empty, mv_sheet_roles, txt};

    let cf = load_window_prune_oracles();
    let case = cf.case("formula_conditional_aggregates_pandas").unwrap();
    let x_vals = case.input_f64_vec(&cf.file, "X").unwrap();
    let y_vals = case.input_opt_f64_vec(&cf.file, "Y").unwrap();
    let label_arr = case.input_value(&cf.file, "Label").unwrap().as_array().unwrap();

    let x_cells: Vec<Cell> = x_vals.iter().copied().map(num).collect();
    let y_cells: Vec<Cell> = y_vals.iter().map(|opt| opt.map_or_else(empty, num)).collect();
    let label_cells: Vec<Cell> = label_arr.iter().map(|v| v.as_str().map_or_else(empty, txt)).collect();

    let sheet = mv_sheet_roles(
        "mv-cond-agg-oracle",
        &[("X", VariableRole::Continuous, &x_cells), ("Y", VariableRole::Continuous, &y_cells), ("Label", VariableRole::Categorical, &label_cells)],
    );

    let eval_agg = |expr: &str| -> f64 {
        let vals = evaluate_formula_for_sheet(expr, &sheet, None).unwrap_or_else(|e| panic!("formula `{expr}` failed: {e:?}"));
        let first = vals[0].as_finite_f64().unwrap_or_else(|| panic!("`{expr}` missing at row 0"));
        for (r, v) in vals.iter().enumerate() {
            assert_eq!(v.as_finite_f64(), Some(first), "`{expr}` broadcast mismatch at row {r}");
        }
        first
    };

    cf.assert_case(
        "formula_conditional_aggregates_pandas",
        &[
            ("countif_y_x_gt_2", eval_agg("countif(Y, X > 2)").into()),
            ("countaif_label_x_gt_2", eval_agg("countaif(Label, X > 2)").into()),
            ("sumif_y_x_gt_2", eval_agg("sumif(Y, X > 2)").into()),
            ("meanif_y_x_gt_2", eval_agg("meanif(Y, X > 2)").into()),
            ("minif_y_x_gt_2", eval_agg("minif(Y, X > 2)").into()),
            ("maxif_y_x_gt_2", eval_agg("maxif(Y, X > 2)").into()),
            ("sdif_y_x_gt_2", eval_agg("sdif(Y, X > 2)").into()),
            ("semif_y_x_gt_2", eval_agg("semif(Y, X > 2)").into()),
            ("var_y", eval_agg("var(Y)").into()),
            ("percentile_y_30_type6", eval_agg("percentile(Y, 30, 6)").into()),
            ("percentile_y_30_type7", eval_agg("percentile(Y, 30, 7)").into()),
        ],
    );
}

#[test]
fn formula_scalar_builtins_match_scipy_and_mpmath() {
    use curvebook_testkit::oracle::ActualValue;
    use curvebook_transform::{ScalarEnv, eval_scalar_expr, parse_formula};

    let cf = load_window_prune_oracles();
    let env = ScalarEnv::default();
    let exprs: &[(&str, &str)] = &[
        ("log2_12", "log2(12)"),
        ("exp10_1_5", "exp10(1.5)"),
        ("logit_0_2", "logit(0.2)"),
        ("probit_0_975", "probit(0.975)"),
        ("norm_ppf_0_975", "norm_ppf(0.975)"),
        ("arcsin_sqrt_0_25", "arcsin_sqrt(0.25)"),
        ("asin_0_5", "asin(0.5)"),
        ("acos_0_5", "acos(0.5)"),
        ("atan_1", "atan(1)"),
        ("atan2_1_neg1", "atan2(1, -1)"),
        ("sinh_1_2", "sinh(1.2)"),
        ("cosh_1_2", "cosh(1.2)"),
        ("tanh_1_2", "tanh(1.2)"),
        ("arcsinh_2", "arcsinh(2)"),
        ("arccosh_2", "arccosh(2)"),
        ("arctanh_0_5", "arctanh(0.5)"),
        ("cbrt_neg27", "cbrt(-27)"),
        ("erf_0_7", "erf(0.7)"),
        ("erfc_0_7", "erfc(0.7)"),
        ("gammaln_5_5", "gammaln(5.5)"),
        ("psi_3_5", "psi(3.5)"),
        ("hyp1f1_1_5_2_5_0_8", "hyp1f1(1.5, 2.5, 0.8)"),
        ("confluent_u_1_5_2_5_1_2", "confluent_u(1.5, 2.5, 1.2)"),
        ("hyp2f1_0_5_1_5_2_5_0_4", "hyp2f1(0.5, 1.5, 2.5, 0.4)"),
    ];

    let actuals: Vec<(&str, ActualValue)> = exprs
        .iter()
        .map(|&(name, src)| {
            let ast = parse_formula(src).unwrap_or_else(|e| panic!("parse `{src}` failed: {e:?}"));
            let val = eval_scalar_expr(&ast, &env)
                .unwrap_or_else(|e| panic!("eval `{src}` failed: {e:?}"))
                .as_finite_f64()
                .unwrap_or_else(|| panic!("`{src}` returned missing/non-finite"));
            (name, ActualValue::from(val))
        })
        .collect();

    cf.assert_case("formula_scalar_builtins_scipy_mpmath", &actuals);
}

#[test]
fn simulate_xy_noiseless_curves_match_r_4_6_1_ss_models() {
    use curvebook_doc::SimulationNoise;
    use curvebook_transform::{XySimulationSpec, simulate_xy_sheet};

    use crate::common::as_xy;

    let cf = load_simulate_pharma_oracles();
    let case = cf.case("simulate_xy_noiseless_curves_r_ss").unwrap();
    let x_4pl = case.input_f64_vec(&cf.file, "x_4pl").unwrap();
    let x_mm = case.input_f64_vec(&cf.file, "x_mm").unwrap();
    let x_decay = case.input_f64_vec(&cf.file, "x_decay").unwrap();

    let run_sim = |id: &str, xs: &[f64], eq_id: &str, params: &[(&str, f64)]| -> Vec<f64> {
        let owned: Vec<(String, f64)> = params.iter().map(|&(k, v)| (k.to_owned(), v)).collect();
        let spec = XySimulationSpec {
            row_count: xs.len(),
            replicates: 1,
            x_min: xs[0],
            x_max: xs[xs.len() - 1],
            equation_id: eq_id,
            parameters: &owned,
            noise: SimulationNoise::None,
        };
        let sheet = simulate_xy_sheet(id, id, 42, &spec).unwrap();
        let xy = as_xy(&sheet);
        for (r, &x_exp) in xs.iter().enumerate() {
            let x_got = xy.x_summary_at(r).unwrap().unwrap();
            assert!((x_got - x_exp).abs() < 1e-12, "{id} x[{r}]: {x_got} != {x_exp}");
        }
        (0..xs.len()).map(|r| xy.data_sets[0].cells[r][0].active_number().unwrap()).collect()
    };

    let y_4pl = run_sim(
        "sim-4pl",
        &x_4pl,
        "log_agonist_vs_response_4pl",
        &[
            ("Bottom", case.setting_f64(&cf.file, "four_pl_bottom").unwrap()),
            ("Top", case.setting_f64(&cf.file, "four_pl_top").unwrap()),
            ("LogEC50", case.setting_f64(&cf.file, "four_pl_log_ec50").unwrap()),
            ("HillSlope", case.setting_f64(&cf.file, "four_pl_hill_slope").unwrap()),
        ],
    );
    let y_mm = run_sim(
        "sim-mm",
        &x_mm,
        "michaelis_menten",
        &[("Vmax", case.setting_f64(&cf.file, "mm_vmax").unwrap()), ("Km", case.setting_f64(&cf.file, "mm_km").unwrap())],
    );
    let y_decay = run_sim(
        "sim-decay",
        &x_decay,
        "one_phase_decay",
        &[
            ("Y0", case.setting_f64(&cf.file, "decay_y0").unwrap()),
            ("Plateau", case.setting_f64(&cf.file, "decay_plateau").unwrap()),
            ("K", case.setting_f64(&cf.file, "decay_k").unwrap()),
        ],
    );

    cf.assert_case(
        "simulate_xy_noiseless_curves_r_ss",
        &[("log_agonist_4pl_y", y_4pl.into()), ("michaelis_menten_y", y_mm.into()), ("one_phase_decay_y", y_decay.into())],
    );
}

#[test]
fn pharmacology_linearizing_transforms_recover_r_4_6_1_lm_lines() {
    use curvebook_doc::{ErrorPropagationMode, PharmacologyTransformPreset};
    use curvebook_transform::{MathTransformOptions, execute_math_transform_with_options};

    use crate::common::as_xy;

    let cf = load_simulate_pharma_oracles();
    let case = cf.case("pharmacology_linearizing_recovery_r_ss_lm").unwrap();
    let s_mm = case.input_f64_vec(&cf.file, "s_mm").unwrap();
    let v_mm = case.input_f64_vec(&cf.file, "v_mm").unwrap();
    let l_sc = case.input_f64_vec(&cf.file, "l_sc").unwrap();
    let b_sc = case.input_f64_vec(&cf.file, "b_sc").unwrap();
    let c_hill = case.input_f64_vec(&cf.file, "c_hill").unwrap();
    let y_hill = case.input_f64_vec(&cf.file, "y_hill").unwrap();
    let hill_y_max = case.setting_f64(&cf.file, "hill_y_max").unwrap();

    let ols_transformed = |id: &str, xs: &[f64], ys: &[f64], preset: PharmacologyTransformPreset| -> (f64, f64) {
        let src = xy_single(id, xs, &[ys]);
        let opts = MathTransformOptions { pharmacology_preset: Some(preset), ..MathTransformOptions::default() };
        let out =
            execute_math_transform_with_options(&src, None, None, ErrorPropagationMode::FirstOrderDeltaMethod, &opts, &TransformContext::default())
                .unwrap();
        let xy = as_xy(&out.data_sheet);
        let pairs: Vec<(f64, f64)> =
            (0..xy.row_count()).map(|r| (xy.x_summary_at(r).unwrap().unwrap(), xy.data_sets[0].cells[r][0].active_number().unwrap())).collect();
        let n = pairs.len() as f64;
        let mx = pairs.iter().map(|&(x, _)| x).sum::<f64>() / n;
        let my = pairs.iter().map(|&(_, y)| y).sum::<f64>() / n;
        let sxx: f64 = pairs.iter().map(|&(x, _)| (x - mx).powi(2)).sum();
        let sxy: f64 = pairs.iter().map(|&(x, y)| (x - mx) * (y - my)).sum();
        let slope = sxy / sxx;
        let intercept = my - slope * mx;
        (intercept, slope)
    };

    let (eh_int, eh_slp) = ols_transformed("ph-eh", &s_mm, &v_mm, PharmacologyTransformPreset::EadieHofstee);
    let (hw_int, hw_slp) = ols_transformed("ph-hw", &s_mm, &v_mm, PharmacologyTransformPreset::HanesWoolf);
    let (sc_int, sc_slp) = ols_transformed("ph-sc", &l_sc, &b_sc, PharmacologyTransformPreset::Scatchard);
    let (hl_int, hl_slp) = ols_transformed("ph-hill", &c_hill, &y_hill, PharmacologyTransformPreset::Hill { y_max: Some(hill_y_max) });

    cf.assert_case(
        "pharmacology_linearizing_recovery_r_ss_lm",
        &[
            ("eadie_hofstee.intercept", eh_int.into()),
            ("eadie_hofstee.slope", eh_slp.into()),
            ("hanes_woolf.intercept", hw_int.into()),
            ("hanes_woolf.slope", hw_slp.into()),
            ("scatchard.intercept", sc_int.into()),
            ("scatchard.slope", sc_slp.into()),
            ("hill.intercept", hl_int.into()),
            ("hill.slope", hl_slp.into()),
        ],
    );
}

#[test]
fn elementary_prune_normalize_baseline_and_math_presets_exact_unit_checks() {
    use curvebook_doc::{BaselineOperation, ErrorPropagationMode, MathTransformPreset, NormalizeAnchor};
    use curvebook_testkit::assert_approx_eq;
    use curvebook_transform::ops::{
        BaselineKind, MathTransformOp, PruneMethod, execute_math_op, execute_normalize, execute_prune, execute_remove_baseline,
        execute_remove_baseline_kind,
    };

    use crate::common::as_xy;

    let ctx = TransformContext::default();

    // 1. Prune: EveryNth, AverageBins, MinMaxBins, LogarithmicSpacing
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let ys = [10.0, 30.0, 20.0, 40.0, 50.0, 10.0, 80.0, 60.0];
    let src = xy_single("xy-prune", &xs, &[&ys]);

    let nth = as_xy(&execute_prune(&src, PruneMethod::EveryNth(2), &ctx).unwrap().data_sheet).clone();
    let nth_y: Vec<f64> = (0..nth.row_count()).map(|r| nth.data_sets[0].cells[r][0].active_number().unwrap()).collect();
    assert_eq!(nth_y, vec![10.0, 20.0, 50.0, 80.0]);

    let avg = as_xy(&execute_prune(&src, PruneMethod::AverageBins(2), &ctx).unwrap().data_sheet).clone();
    let avg_y: Vec<f64> = (0..avg.row_count()).map(|r| avg.data_sets[0].cells[r][0].active_number().unwrap()).collect();
    assert_eq!(avg_y, vec![20.0, 30.0, 30.0, 70.0]);

    let mm = as_xy(&execute_prune(&src, PruneMethod::MinMaxBins(4), &ctx).unwrap().data_sheet).clone();
    let mm_y: Vec<f64> = (0..mm.row_count()).map(|r| mm.data_sets[0].cells[r][0].active_number().unwrap()).collect();
    assert_eq!(mm_y, vec![10.0, 40.0, 10.0, 80.0]);

    let xs_log: Vec<f64> = (1..=32).map(|i| i as f64).collect();
    let ys_log: Vec<f64> = xs_log.iter().map(|&x| 2.0 * x).collect();
    let log_out = as_xy(
        &execute_prune(&xy_single("xy-logp", &xs_log, &[&ys_log]), PruneMethod::LogarithmicSpacing { target_points: 5 }, &ctx).unwrap().data_sheet,
    )
    .clone();
    assert!(log_out.row_count() >= 3 && log_out.row_count() <= 5);
    assert_approx_eq(log_out.x_summary_at(0).unwrap().unwrap(), 1.0, 1e-12, 0.0, "log prune start");
    assert_approx_eq(log_out.x_summary_at(log_out.row_count() - 1).unwrap().unwrap(), 32.0, 1e-12, 0.0, "log prune end");

    // 2. Normalize: fixed 0% and 100% anchors
    let norm =
        as_xy(&execute_normalize(&src, &NormalizeAnchor::FixedValue(10.0), &NormalizeAnchor::FixedValue(50.0), true, true, &ctx).unwrap().data_sheet)
            .clone();
    assert_approx_eq(norm.data_sets[0].cells[0][0].active_number().unwrap(), 0.0, 1e-12, 0.0, "norm 0%");
    assert_approx_eq(norm.data_sets[0].cells[1][0].active_number().unwrap(), 50.0, 1e-12, 0.0, "norm 50%");
    assert_approx_eq(norm.data_sets[0].cells[4][0].active_number().unwrap(), 100.0, 1e-12, 0.0, "norm 100%");

    // 3. RemoveBaseline: column subtraction and first/last linear baseline
    let base_src = xy_single("xy-base", &[0.0, 1.0, 2.0], &[&[2.0, 4.0, 6.0], &[12.0, 24.0, 36.0]]);
    let base_col = as_xy(&execute_remove_baseline(&base_src, &[0], BaselineOperation::Difference, &ctx).unwrap().data_sheet).clone();
    let base_vals: Vec<f64> = (0..3).map(|r| base_col.data_sets[1].cells[r][0].active_number().unwrap()).collect();
    assert_eq!(base_vals, vec![10.0, 20.0, 30.0]);

    let base_lin = as_xy(
        &execute_remove_baseline_kind(
            &xy_single("xy-blin", &[0.0, 1.0, 2.0], &[&[2.0, 9.0, 6.0]]),
            &BaselineKind::FirstAndLastLinear { first_k: 1, last_k: 1 },
            BaselineOperation::Difference,
            &ctx,
        )
        .unwrap()
        .data_sheet,
    )
    .clone();
    assert_approx_eq(base_lin.data_sets[0].cells[1][0].active_number().unwrap(), 5.0, 1e-12, 0.0, "linear baseline midpoint");

    // 4. Elementary math presets: Log2, Exp10, LinearScale, ConcentrationToLogM, ConcentrationToNegativeLogM
    let m_src = xy_single("xy-mp", &[1.0, 2.0, 3.0], &[&[8.0, 1.0, 100.0]]);
    let run_y_preset = |preset: MathTransformPreset| -> Vec<f64> {
        let out = execute_math_op(&m_src, &MathTransformOp::Preset(preset), ErrorPropagationMode::FirstOrderDeltaMethod, &ctx).unwrap();
        let xy = as_xy(&out.data_sheet);
        (0..3).map(|r| xy.data_sets[0].cells[r][0].active_number().unwrap()).collect()
    };
    let v_log2 = run_y_preset(MathTransformPreset::Log2);
    assert_approx_eq(v_log2[0], 3.0, 1e-12, 0.0, "log2(8)");
    assert_approx_eq(v_log2[1], 0.0, 1e-12, 0.0, "log2(1)");

    let v_exp10 = run_y_preset(MathTransformPreset::Exp10);
    assert_approx_eq(v_exp10[1], 10.0, 1e-12, 0.0, "exp10(1)");

    let v_lin = run_y_preset(MathTransformPreset::LinearScale { slope: 2.5, intercept: -4.0 });
    assert_approx_eq(v_lin[0], 16.0, 1e-12, 0.0, "linear scale");
    assert_approx_eq(v_lin[1], -1.5, 1e-12, 0.0, "linear scale 2");

    let v_logm = run_y_preset(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-6 });
    assert_approx_eq(v_logm[1], -6.0, 1e-12, 0.0, "1 uM -> -6 log10(M)");
    assert_approx_eq(v_logm[2], -4.0, 1e-12, 0.0, "100 uM -> -4 log10(M)");

    let v_nlogm = run_y_preset(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: 1e-9 });
    assert_approx_eq(v_nlogm[1], 9.0, 1e-12, 0.0, "1 nM -> 9 pC");
    assert_approx_eq(v_nlogm[2], 7.0, 1e-12, 0.0, "100 nM -> 7 pC");
}
