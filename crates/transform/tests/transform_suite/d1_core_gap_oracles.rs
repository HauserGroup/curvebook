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

fn load_core_gap_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/transform/tests/oracles/core_gap_oracles.json", CORE_GAP_ORACLES).unwrap()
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
