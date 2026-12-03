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
use curvebook_transform::curve::{AucWindowOptions, compute_windowed_auc, execute_curve_calculus};
use curvebook_transform::ops::{TransformContext, execute_fraction_of_total, execute_row_statistics};
use curvebook_transform::spline::fit_natural_cubic_spline;

fn assert_close(label: &str, actual: f64, expected: f64, rel_tol: f64, abs_tol: f64) {
    assert!(actual.is_finite(), "{label}: expected finite {expected:.16e}, got {actual:?}");
    let err = (actual - expected).abs();
    let limit = abs_tol.max(rel_tol * expected.abs());
    assert!(err <= limit, "{label}: actual={actual:.16e}, expected={expected:.16e}, err={err:.3e} > limit={limit:.3e}");
}

fn cell_f64(cell: &ResultCell) -> Option<f64> {
    match *cell {
        ResultCell::Number { value, .. } => Some(value),
        _ => None,
    }
}

#[test]
fn execute_row_statistics_matches_r_4_5_2_arithmetic_and_geometric_summaries() {
    // 1-row XY table with 5 replicates: c(10, 12, 15, 18, 25).
    let row_vals = [10.0, 12.0, 15.0, 18.0, 25.0];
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

    // oracle: R 4.5.2 mean=16, sd=5.873670062235365, sem=2.6267851073127391,
    //   95% CI=(8.7068753463950852, 23.293124653604913)
    let row_sd = run_kind(RowSummaryKind::MeanSd);
    assert_close("row_mean", cell_f64(&row_sd[0]).unwrap(), 16.0, 1e-13, 1e-14);
    assert_close("row_sd", cell_f64(&row_sd[1]).unwrap(), 5.873_670_062_235_365, 1e-12, 1e-13);

    let row_sem = run_kind(RowSummaryKind::MeanSem);
    assert_close("row_sem", cell_f64(&row_sem[1]).unwrap(), 2.626_785_107_312_739, 1e-12, 1e-13);

    let row_ci = run_kind(RowSummaryKind::MeanCi);
    assert_close("row_ci_lo", cell_f64(&row_ci[1]).unwrap(), 8.706_875_346_395_085, 1e-10, 1e-11);
    assert_close("row_ci_hi", cell_f64(&row_ci[2]).unwrap(), 23.293_124_653_604_913, 1e-10, 1e-11);

    // oracle: R 4.5.2 gmean=15.194870523363546, gsd=1.4279092141795726,
    //   95% gCI=(9.7636194333755189, 23.647387303169417)
    let row_gsd = run_kind(RowSummaryKind::GeometricMeanSd);
    assert_close("row_gmean", cell_f64(&row_gsd[0]).unwrap(), 15.194_870_523_363_546, 1e-12, 1e-13);
    assert_close("row_gsd", cell_f64(&row_gsd[1]).unwrap(), 1.427_909_214_179_572_6, 1e-12, 1e-13);

    let row_gci = run_kind(RowSummaryKind::GeometricMeanCi);
    assert_close("row_gci_lo", cell_f64(&row_gci[1]).unwrap(), 9.763_619_433_375_519, 1e-10, 1e-11);
    assert_close("row_gci_hi", cell_f64(&row_gci[2]).unwrap(), 23.647_387_303_169_417, 1e-10, 1e-11);
}

#[test]
fn execute_fraction_of_total_matches_r_4_5_2_clopper_pearson_and_wilson_cis() {
    // Column table with 1 column: [15, 35] -> total 50 -> fraction 0.30 and 0.70.
    let data_sheet = col_nums("ds-fot", &[("Counts", &[15.0, 35.0])]);
    let ctx = TransformContext::default();

    // Clopper-Pearson 95% CI for 15/50.
    let cp_spec =
        FractionOfTotalSpec { denominator: FractionDenominator::ColumnTotal, output_percent: false, ci_method: ProportionCiMethod::ClopperPearson };
    let cp_analysis = AnalysisSpec::new("a-cp", "FoT CP", AnalysisKind::FractionOfTotal(cp_spec)).unwrap();
    let cp_res = execute_fraction_of_total(&data_sheet, &cp_analysis, &cp_spec, &ctx).unwrap();
    let cp_row = &cp_res.tabs[0].rows[0];
    // oracle: R 4.5.2 binom.test(15, 50)$conf.int = (0.1786178456641469, 0.44608232566117834)
    assert_close("fot_cp_frac", cell_f64(&cp_row[0]).unwrap(), 0.30, 1e-13, 1e-14);
    assert_close("fot_cp_lo", cell_f64(&cp_row[1]).unwrap(), 0.178_617_845_664_146_9, 1e-10, 1e-11);
    assert_close("fot_cp_hi", cell_f64(&cp_row[2]).unwrap(), 0.446_082_325_661_178_34, 1e-10, 1e-11);

    // Wilson 95% CI for 15/50.
    let w_spec = FractionOfTotalSpec { denominator: FractionDenominator::ColumnTotal, output_percent: false, ci_method: ProportionCiMethod::Wilson };
    let w_analysis = AnalysisSpec::new("a-w", "FoT Wilson", AnalysisKind::FractionOfTotal(w_spec)).unwrap();
    let w_res = execute_fraction_of_total(&data_sheet, &w_analysis, &w_spec, &ctx).unwrap();
    let w_row = &w_res.tabs[0].rows[0];
    // oracle: R 4.5.2 prop.test(15, 50, correct = FALSE)$conf.int = (0.19103553500880949, 0.43750350464453397)
    assert_close("fot_w_lo", cell_f64(&w_row[1]).unwrap(), 0.191_035_535_008_809_5, 1e-10, 1e-11);
    assert_close("fot_w_hi", cell_f64(&w_row[2]).unwrap(), 0.437_503_504_644_533_97, 1e-10, 1e-11);
}

#[test]
fn compute_windowed_auc_execute_curve_calculus_and_spline_solve_inverse_match_oracles() {
    // 1. Partial-window AUC on y = 2x + 1 over x in [0, 4], clipped to window [0.5, 3.5].
    //    Exact integral int_{0.5}^{3.5} (2x + 1) dx = [x^2 + x]_{0.5}^{3.5} = 15.75 - 0.75 = 15.0.
    let pts = [(0.0, 1.0, Some(0.1)), (2.0, 5.0, Some(0.2)), (4.0, 9.0, Some(0.1))];
    let opts = AucWindowOptions { x_min: Some(0.5), x_max: Some(3.5), ..AucWindowOptions::default() };
    let auc = compute_windowed_auc(&pts, &opts).unwrap();
    // oracle: exact analytical trapezoidal integral of y = 2x + 1 over [0.5, 3.5] = 15.0
    assert_close("windowed_auc", auc.auc.total_area, 15.0, 1e-12, 1e-13);

    // 2. execute_curve_calculus: FirstDerivative and CumulativeIntegral on y = 3x + 2.
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0];
    let ys = [2.0, 5.0, 8.0, 11.0, 14.0];
    let data_sheet = xy_single("ds-calc", &xs, &[&ys]);
    let ctx = TransformContext::default();

    let d_spec = CurveCalculusSpec { operation: CurveCalculusOp::FirstDerivative };
    let d_an = AnalysisSpec::new("a-deriv", "Deriv", AnalysisKind::CurveCalculus(d_spec)).unwrap();
    let d_res = execute_curve_calculus(&data_sheet, &d_an, &d_spec, &ctx).unwrap();
    assert_eq!(d_res.status, ResultStatus::UpToDate);
    // oracle: exact analytical d/dx (3x + 2) = 3.0 at interior points
    let coord_tab = d_res.tabs.iter().find(|t| t.rows.len() == 5).unwrap();
    assert_close("deriv_interior", cell_f64(&coord_tab.rows[2][1]).unwrap(), 3.0, 1e-12, 1e-13);

    let i_spec = CurveCalculusSpec { operation: CurveCalculusOp::CumulativeIntegral { baseline: 0.0 } };
    let i_an = AnalysisSpec::new("a-int", "Int", AnalysisKind::CurveCalculus(i_spec)).unwrap();
    let i_res = execute_curve_calculus(&data_sheet, &i_an, &i_spec, &ctx).unwrap();
    // oracle: exact analytical int_0^4 (3x + 2) dx = 1.5 * 16 + 8 = 32.0
    let int_tab = i_res.tabs.iter().find(|t| t.rows.len() == 5).unwrap();
    assert_close("cum_int_end", cell_f64(&int_tab.rows[4][1]).unwrap(), 32.0, 1e-12, 1e-13);

    // 3. Natural cubic spline solve_inverse against R 4.5.2 splinefun(..., method="natural") + uniroot.
    let spline_pts = [(0.0, 0.0), (1.0, 1.2), (2.0, 3.5), (3.0, 4.1), (4.0, 6.0)];
    let spline = fit_natural_cubic_spline(&spline_pts).unwrap();
    let roots_2 = spline.solve_inverse(2.0, 0.0, 4.0);
    let roots_4 = spline.solve_inverse(4.0, 0.0, 4.0);
    assert_eq!(roots_2.len(), 1);
    assert_eq!(roots_4.len(), 1);
    // oracle: R 4.5.2 uniroot(function(x) splinefun(xs, ys, method="natural")(x) - y0, c(0, 4))
    assert_close("spline_inv(2.0)", roots_2[0], 1.333_843_697_497_702_2, 1e-10, 1e-11);
    assert_close("spline_inv(4.0)", roots_4[0], 2.865_784_613_589_861, 1e-10, 1e-11);
    assert!(spline.solve_inverse(f64::NAN, 0.0, 4.0).is_empty());
    assert!(spline.solve_inverse(2.0, 4.0, 0.0).is_empty());
}
