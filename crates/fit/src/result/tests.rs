use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, CiBound, DataSheet, LinearRegressionSpec, NonlinearFitSpec, ParameterRule, ParameterScope,
    ResultCell, ResultStatus, ResultTabKind, SubcolumnMode, TableArchetype, WeightingScheme, XyTable,
};
use curvebook_math::ConfidenceLevel;

use super::auc::compute_curve_overlay_auc;
use super::execute_analysis;
use super::tabs::append_nonlinear_parameter_tab;
use curvebook_fit_models::library::get_builtin_model;
use curvebook_fit_models::types::HookContext;

fn hill_4pl(log_x: f64, bottom: f64, top: f64, log_ec50: f64, slope: f64) -> f64 {
    bottom + (top - bottom) / (1.0 + 10_f64.powf((log_ec50 - log_x) * slope))
}

fn inhib_4pl(log_x: f64, bottom: f64, top: f64, log_ic50: f64, slope: f64) -> f64 {
    bottom + (top - bottom) / (1.0 + 10_f64.powf((log_ic50 - log_x) * (-slope)))
}

fn build_4pl_sheet_with_unknowns(extra_out_of_range_y: Option<f64>) -> DataSheet {
    let std_xs = [-9.0, -8.0, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let extra_rows = if extra_out_of_range_y.is_some() { 4 } else { 3 };
    let xy = XyTable::new(SubcolumnMode::Single, 1, std_xs.len() + extra_rows).unwrap();
    let mut sheet = DataSheet::new("dose-4pl", "4PL Standard Curve", TableArchetype::Xy(xy)).unwrap();

    for (r, &lx) in std_xs.iter().enumerate() {
        let noise = if r % 2 == 0 { 0.0005 } else { -0.0005 };
        let y = hill_4pl(lx, 5.0, 100.0, -6.0, 1.15) + noise;
        sheet.set_x_or_time_cell(r, 0, Cell::number(lx)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(y)).unwrap();
    }

    // Rows 8..10: blank X with known Y (inverse X from Y), then row 10: known X with blank Y (forward Y from X).
    let base = std_xs.len();
    sheet.set_cell(CellCoord::new(base, 0, 0), Cell::number(hill_4pl(-6.2, 5.0, 100.0, -6.0, 1.15))).unwrap();
    sheet.set_cell(CellCoord::new(base + 1, 0, 0), Cell::number(hill_4pl(-5.4, 5.0, 100.0, -6.0, 1.15))).unwrap();
    sheet.set_x_or_time_cell(base + 2, 0, Cell::number(-6.0)).unwrap();
    if let Some(bad_y) = extra_out_of_range_y {
        sheet.set_cell(CellCoord::new(base + 3, 0, 0), Cell::number(bad_y)).unwrap();
    }

    sheet
}

fn make_4pl_spec(id: &str, interpolate_unknowns: bool) -> AnalysisSpec {
    let nl = NonlinearFitSpec { weighting: WeightingScheme::None, interpolate_unknowns, ..NonlinearFitSpec::new("log_agonist_vs_response_4pl") };
    let mut spec = AnalysisSpec::new(id, "dose-4pl", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    spec.confidence_level = ConfidenceLevel::DEFAULT_95;
    spec
}

fn assert_num_cell_approx(cell: &ResultCell, expected: f64, tol: f64, ctx: &str) {
    let Some(value) = cell.as_f64() else {
        panic!("{ctx}: expected numeric cell, got {cell:?}");
    };
    assert!((value - expected).abs() <= tol, "{ctx}: got {value}, expected {expected} (tol {tol})");
}

#[test]
fn nonlinear_identifiability_and_r_squared_threshold_reach_result_sheet() {
    let xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    let mut sheet = DataSheet::new("xy", "Trend", TableArchetype::Xy(xy)).unwrap();
    for (row, (x, y)) in [(10.0, 24.0), (12.0, 26.0), (14.0, 30.0), (16.0, 36.0)].into_iter().enumerate() {
        sheet.set_x_or_time_cell(row, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(row, 0, 0), Cell::number(y)).unwrap();
    }

    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.profile_likelihood_ci = false;
    nl.identify_unstable_parameters = true;
    nl.flag_r_squared_below = Some(0.96);
    let run = |nl| {
        let spec = AnalysisSpec::new("fit", "xy", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
        execute_analysis(&spec, &sheet, &HookContext::default())
    };
    let result = run(nl.clone()).unwrap();
    // The residuals [1, -1, -1, 1] are orthogonal to both columns of the design.
    // RSS = 4 and TSS = 84, giving R² = 20/21 (Draper & Smith, Applied Regression Analysis).
    assert!((result.lookup_scalar("R2", None).unwrap() - 20.0 / 21.0).abs() < 1e-10);
    assert!(result.checklist.iter().any(|item| item.assumption == "R squared below threshold" && item.remediation.is_none()));
    assert!(result.checklist.iter().all(|item| !item.assumption.contains("Ambiguous")));

    nl.flag_r_squared_below = Some(0.95);
    let in_range = run(nl.clone()).unwrap();
    assert!(in_range.checklist.iter().all(|item| item.assumption != "R squared below threshold"));

    nl.x_range_filter = Some((None, Some(12.0)));
    let saturated = run(nl.clone()).unwrap();
    assert!(saturated.checklist.iter().any(|item| item.explanation == "Residual degrees of freedom are zero."));
    let params = saturated.tabs.iter().find(|tab| tab.kind == ResultTabKind::ParametersAndConfidenceIntervals).unwrap();
    assert_eq!(params.row_labels.iter().filter(|label| label.ends_with("(Unstable)")).count(), 2);
    assert!(params.rows.iter().all(|row| !matches!(row.first(), Some(ResultCell::Number { prefix: Some(prefix), .. }) if prefix == "~")));
    assert!(saturated.fitted_curves.iter().all(|overlay| overlay.ambiguous));

    nl.flag_r_squared_below = Some(f64::NAN);
    assert!(AnalysisSpec::new("fit", "xy", AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).is_err());
    let mut mutated_spec =
        AnalysisSpec::new("fit", "xy", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line")))).unwrap();
    mutated_spec.kind = AnalysisKind::NonlinearRegression(Box::new(nl));
    assert!(execute_analysis(&mutated_spec, &sheet, &HookContext::default()).is_err());
}

#[test]
fn nonlinear_midpoint_extrapolation_uses_fitted_observations_and_model_scale() {
    // Inverting the normalized one-parameter Hill equation gives the known LogEC50
    // or LogIC50 exactly. The numerical fit must recover it within 1e-7 log units.
    // Sebaugh (2011), doi:10.1002/pst.426, describes concentration coverage at midpoints.
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.0, -5.5];
    let midpoint = -6.5;
    for (equation_id, param_name, sign) in
        [("log_agonist_vs_response_normalized", "LogEC50", 1.0), ("log_inhibitor_vs_response_normalized", "LogIC50", -1.0)]
    {
        let xy = XyTable::new(SubcolumnMode::Single, 1, xs.len()).unwrap();
        let mut sheet = DataSheet::new("dose", "Dose Response", TableArchetype::Xy(xy)).unwrap();
        for (row, x) in xs.into_iter().enumerate() {
            let y = 100.0 / (1.0 + 10_f64.powf(sign * (midpoint - x)));
            sheet.set_x_or_time_cell(row, 0, Cell::number(x)).unwrap();
            sheet.set_cell(CellCoord::new(row, 0, 0), Cell::number(y)).unwrap();
        }
        let mut nl = NonlinearFitSpec::new(equation_id);
        nl.profile_likelihood_ci = false;
        nl.x_range_filter = Some((None, Some(-6.75)));
        nl.plot_x_max = Some(-5.0);
        let make_spec = |nl| AnalysisSpec::new("fit", "dose", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
        let restricted = execute_analysis(&make_spec(nl.clone()), &sheet, &HookContext::default()).unwrap();
        let estimate = restricted.lookup_scalar(param_name, Some(0)).unwrap();
        assert!((estimate - midpoint).abs() < 1e-7, "{param_name}: {estimate}");
        let warning = restricted.checklist.iter().find(|c| c.assumption.starts_with(&format!("{param_name} outside observed X range"))).unwrap();
        assert_eq!(warning.status, curvebook_doc::ChecklistStatus::Warn);
        assert!(warning.diagnostic_metric.as_deref().is_some_and(|metric| metric.contains("observed X [-9, -7]")));
        assert!(warning.remediation.is_none());

        nl.x_range_filter = None;
        let bracketed = execute_analysis(&make_spec(nl), &sheet, &HookContext::default()).unwrap();
        assert!(bracketed.checklist.iter().all(|c| !c.assumption.contains("outside observed X range")));
    }
}

#[test]
fn replicated_unknowns_use_mean_response_and_keep_actual_subcolumns() {
    let xy = XyTable::new(SubcolumnMode::RawReplicates(4), 1, 6).unwrap();
    let mut sheet = DataSheet::new("xy", "Standard Curve", TableArchetype::Xy(xy)).unwrap();
    for row in 0..5 {
        let x = row as f64;
        sheet.set_x_or_time_cell(row, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(row, 0, 0), Cell::number(3.0 + 2.0 * x - 0.25)).unwrap();
        sheet.set_cell(CellCoord::new(row, 0, 2), Cell::number(3.0 + 2.0 * x + 0.25)).unwrap();
    }
    sheet.set_cell(CellCoord::new(5, 0, 0), Cell::number(6.0)).unwrap();
    sheet.set_cell(CellCoord::new(5, 0, 2), Cell::number(8.0)).unwrap();
    let mut excluded = Cell::number(1000.0);
    excluded.excluded = true;
    sheet.set_cell(CellCoord::new(5, 0, 3), excluded).unwrap();

    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.interpolate_unknowns = true;
    nl.profile_likelihood_ci = false;
    let spec = AnalysisSpec::new("fit", "xy", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let result = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    let mean = result.tabs.iter().find(|t| t.title == "Interpolated Mean X").unwrap();
    let reps = result.tabs.iter().find(|t| t.title == "Interpolated Replicates").unwrap();
    assert_eq!(mean.rows.len(), 1);
    assert_eq!(reps.rows.len(), 2);
    assert!(reps.row_labels[0].ends_with("replicate 1)"));
    assert!(reps.row_labels[1].ends_with("replicate 3)"));
    assert_num_cell_approx(&mean.rows[0][0], 7.0, 1e-12, "mean response");
    assert_num_cell_approx(&mean.rows[0][1], 2.0, 1e-9, "inverse of mean response");
    assert_num_cell_approx(&reps.rows[0][1], 1.5, 1e-9, "inverse replicate 1");
    assert_num_cell_approx(&reps.rows[1][1], 2.5, 1e-9, "inverse replicate 3");

    // NIST/SEMATECH e-Handbook 4.5.2.1 and Seber & Lee (2003), §6.1.3.
    // For mean Y = ybar, invert the prediction band analytically:
    // (b² - t²s²/Sxx)(X - xbar)² = t²s²(1/m + 1/n).
    let t_squared_s_squared = 2.306_004_135_204_166_f64.powi(2) * (0.625 / 8.0);
    let half = (t_squared_s_squared * (1.0 / 2.0 + 1.0 / 10.0) / (4.0 - t_squared_s_squared / 20.0)).sqrt();
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lower), upper: CiBound::Finite(upper) } = mean.rows[0][3] else {
        panic!("expected finite inverse prediction interval for mean response");
    };
    assert!((lower - (2.0 - half)).abs() < 1e-7 && (upper - (2.0 + half)).abs() < 1e-7);
}

#[test]
fn nonlinear_4pl_unknown_interpolation_emits_interpolated_unknowns_tab() {
    let sheet = build_4pl_sheet_with_unknowns(None);
    let spec = make_4pl_spec("fit-4pl-interp", true);

    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(res.status, ResultStatus::UpToDate);
    assert!(res.analyzable_data.is_none());
    assert!(res.tabs.iter().any(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals));
    assert!(res.tabs.iter().any(|t| t.kind == ResultTabKind::MainSummary));

    let interp_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::InterpolatedUnknowns).expect("InterpolatedUnknowns tab");
    assert_eq!(interp_tab.id, "nonlinear_interpolated");
    assert_eq!(interp_tab.title, "Interpolated Unknowns");
    assert_eq!(
        interp_tab.column_headers,
        vec!["Input", "Interpolated", "Mean-Response CI", "Calibration / Prediction Interval", "Direction", "Dataset"]
    );
    assert_eq!(interp_tab.rows.len(), 3);
    assert_eq!(interp_tab.row_labels.len(), 3);
    assert!(interp_tab.footnotes.is_empty());

    for (idx, expected_x) in [-6.2_f64, -5.4_f64].iter().enumerate() {
        assert!(interp_tab.row_labels[idx].contains("X from Y="));
        let ResultCell::Number { value, .. } = interp_tab.rows[idx][1] else {
            panic!("expected numeric interpolated X in row {idx}");
        };
        assert!((value - expected_x).abs() < 1e-4, "row {idx}: got {value}, expected {expected_x}");
        assert_eq!(interp_tab.rows[idx][4], ResultCell::Text("X from Y".to_owned()));
        assert_eq!(interp_tab.rows[idx][5], ResultCell::Text("A".to_owned()));
    }

    assert!(interp_tab.row_labels[2].contains("Y from X="));
    let ResultCell::Number { value: est_y, .. } = interp_tab.rows[2][1] else {
        panic!("expected numeric interpolated Y in row 2");
    };
    assert!((est_y - 52.5).abs() < 1e-4, "expected Y=52.5 at LogEC50, got {est_y}");
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = interp_tab.rows[2][2] else {
        panic!("expected finite Mean-Response CI for interpolated Y");
    };
    let ResultCell::ConfidenceInterval { lower: CiBound::Finite(plo), upper: CiBound::Finite(phi) } = interp_tab.rows[2][3] else {
        panic!("expected finite Calibration / Prediction Interval for interpolated Y");
    };
    assert!(plo <= lo && lo <= est_y && est_y <= hi && hi <= phi);
    assert_eq!(interp_tab.rows[2][4], ResultCell::Text("Y from X".to_owned()));
    assert_eq!(interp_tab.rows[2][5], ResultCell::Text("A".to_owned()));
}

#[test]
fn nonlinear_without_interpolate_unknowns_omits_interpolated_tab() {
    let sheet = build_4pl_sheet_with_unknowns(None);
    let spec = make_4pl_spec("fit-4pl-no-interp", false);

    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(res.tabs.len(), 5);
    assert!(res.tabs.iter().any(|t| t.id == "nonlinear_derived" && t.kind == ResultTabKind::ParametersAndConfidenceIntervals));
    assert!(res.tabs.iter().any(|t| t.kind == ResultTabKind::Residuals));
    assert!(res.tabs.iter().any(|t| t.id == "fit_auc" && t.kind == ResultTabKind::Diagnostics));
    assert!(res.tabs.iter().all(|t| t.kind != ResultTabKind::InterpolatedUnknowns));
}

#[test]
fn nonlinear_out_of_range_unknown_sanitizes_estimate_and_records_footnote() {
    let sheet = build_4pl_sheet_with_unknowns(Some(500.0));
    let spec = make_4pl_spec("fit-4pl-oor", true);

    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    let interp_tab = res.tabs.iter().find(|t| t.kind == ResultTabKind::InterpolatedUnknowns).expect("InterpolatedUnknowns tab");
    assert_eq!(interp_tab.rows.len(), 4);
    assert_eq!(interp_tab.rows[2][1], ResultCell::Empty);
    assert_eq!(interp_tab.rows[2][2], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    assert_eq!(interp_tab.rows[2][3], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    assert_eq!(interp_tab.footnotes.len(), 1);
    assert!(interp_tab.footnotes[0].contains("outside fitted curve range"));
}

#[test]
fn linear_regression_emits_auc_scalars_and_fit_auc_tab() {
    // Multi-dataset XY table with unsorted X and duplicate-X replicates in DS0, plus scatter in DS1.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4).unwrap();
    xy.data_sets[0].title = "Exact Line Replicates".to_owned();
    xy.data_sets[1].title = "Scattered Line".to_owned();
    let mut sheet = DataSheet::new("lin-auc-ds", "Linear AUC", TableArchetype::Xy(xy)).unwrap();

    // Unsorted non-uniform X rows with duplicate X = 1.0 across datasets:
    // DS0: (3, 7), (0, 1), (1, 2), (1, 4) [mean at x=1 is 3.0], exact line y = 2x + 1 -> emp & fit AUC = 12.0.
    // DS1: (3, 4), (0, 1), (1, 9), (1, 11) [mean at x=1 is 10.0] -> emp AUC = 19.5 != fitted line AUC (~18.87).
    let x_rows = [3.0, 0.0, 1.0, 1.0];
    let y0_rows = [7.0, 1.0, 2.0, 4.0];
    let y1_rows = [4.0, 1.0, 9.0, 11.0];
    for r in 0..4 {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x_rows[r])).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(y0_rows[r])).unwrap();
        sheet.set_cell(CellCoord::new(r, 1, 0), Cell::number(y1_rows[r])).unwrap();
    }

    // Test with confidence_bands = false to ensure fitted curve overlay & AUC still emit for OLS.
    let lin_spec = LinearRegressionSpec { confidence_bands: false, prediction_bands: false, ..LinearRegressionSpec::default() };
    let spec = AnalysisSpec::new("lin-auc-1", "lin-auc-ds", AnalysisKind::LinearRegression(lin_spec)).unwrap();
    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();

    // linear_summary preserves R18.5 rows 0..=11 and appends SC-A4.1..3 rows unconditionally without AUC rows.
    let summary = res.tabs.iter().find(|t| t.id == "linear_summary").expect("linear_summary tab");
    assert_eq!(summary.rows.len(), 18);
    assert_eq!(summary.row_labels[0], "Slope");
    assert_eq!(summary.row_labels[9], "Runs test P value");
    assert_eq!(summary.row_labels[10], "X-intercept");
    assert_eq!(summary.row_labels[11], "95% CI X-intercept");
    assert_eq!(summary.row_labels[12], "95% CI Y-intercept");
    assert_eq!(summary.row_labels[13], "F (DFn, DFd)");
    assert_eq!(summary.row_labels[14], "Equation");
    assert_eq!(summary.row_labels[15], "Observations analyzed");
    assert_eq!(summary.row_labels[16], "Excluded by X range");
    assert_eq!(summary.row_labels[17], "Residual degrees of freedom");
    assert!(!summary.row_labels.iter().any(|lbl| lbl.contains("AUC")));

    // Exact scalar keys per dataset index.
    let ds0_emp = res.scalars.iter().find(|s| s.key == "AUC (trapezoidal)" && s.data_set_index == Some(0)).expect("DS0 AUC (trapezoidal)");
    let ds0_fit = res.scalars.iter().find(|s| s.key == "AUC (fitted curve)" && s.data_set_index == Some(0)).expect("DS0 AUC (fitted curve)");
    assert!((ds0_emp.value - 12.0).abs() < 1e-12);
    assert!((ds0_fit.value - 12.0).abs() < 1e-10);

    let slope1 = res.lookup_scalar("Slope", Some(1)).unwrap();
    let int1 = res.lookup_scalar("YIntercept", Some(1)).unwrap();
    let expected_fit1 = 0.5 * ((int1 + slope1 * 0.0) + (int1 + slope1 * 3.0)) * 3.0;
    let ds1_emp = res.scalars.iter().find(|s| s.key == "AUC (trapezoidal)" && s.data_set_index == Some(1)).expect("DS1 AUC (trapezoidal)");
    let ds1_fit = res.scalars.iter().find(|s| s.key == "AUC (fitted curve)" && s.data_set_index == Some(1)).expect("DS1 AUC (fitted curve)");
    assert!((ds1_emp.value - 19.5).abs() < 1e-12);
    assert!((ds1_fit.value - expected_fit1).abs() < 1e-10);
    assert!((ds1_emp.value - ds1_fit.value).abs() > 0.5);

    // fit_auc tab assertions.
    let auc_tab = res.tabs.iter().find(|t| t.id == "fit_auc").expect("fit_auc tab");
    assert_eq!(auc_tab.kind, ResultTabKind::Diagnostics);
    assert_eq!(auc_tab.column_headers, vec!["Exact Line Replicates", "Scattered Line"]);
    assert_eq!(auc_tab.row_labels, vec!["Trapezoidal AUC", "Fitted curve AUC", "X min", "X max"]);
    assert_eq!(auc_tab.rows.len(), 4);
    assert_num_cell_approx(&auc_tab.rows[0][0], 12.0, 1e-12, "DS0 emp tab");
    assert_num_cell_approx(&auc_tab.rows[1][0], 12.0, 1e-10, "DS0 fit tab");
    assert_num_cell_approx(&auc_tab.rows[2][0], 0.0, 1e-12, "DS0 xmin");
    assert_num_cell_approx(&auc_tab.rows[3][0], 3.0, 1e-12, "DS0 xmax");
    assert_num_cell_approx(&auc_tab.rows[0][1], 19.5, 1e-12, "DS1 emp tab");
    assert_num_cell_approx(&auc_tab.rows[1][1], expected_fit1, 1e-10, "DS1 fit tab");
    assert_num_cell_approx(&auc_tab.rows[2][1], 0.0, 1e-12, "DS1 xmin");
    assert_num_cell_approx(&auc_tab.rows[3][1], 3.0, 1e-12, "DS1 xmax");

    // Deming Model II emits a default FittedCurveOverlay (AUD-13-17), so both trapezoidal and fitted-curve AUC emit.
    let dem_spec = AnalysisSpec::new(
        "dem-auc",
        "lin-auc-ds",
        AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii: true, ..LinearRegressionSpec::default() }),
    )
    .unwrap();
    let dem_res = execute_analysis(&dem_spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(dem_res.fitted_curves.len(), 2, "default Deming emits FittedCurveOverlay for every dataset");
    assert!(dem_res.scalars.iter().any(|s| s.key == "AUC (trapezoidal)" && s.data_set_index == Some(0)));
    assert!(dem_res.scalars.iter().any(|s| s.key == "AUC (fitted curve)" && s.data_set_index == Some(0)));
    let dem_slope0 = dem_res.lookup_scalar("Slope", Some(0)).unwrap();
    let dem_int0 = dem_res.lookup_scalar("YIntercept", Some(0)).unwrap();
    let expected_dem_fit0 = 0.5 * ((dem_int0 + dem_slope0 * 0.0) + (dem_int0 + dem_slope0 * 3.0)) * 3.0;
    let dem_auc_tab = dem_res.tabs.iter().find(|t| t.id == "fit_auc").expect("Deming fit_auc tab");
    assert_num_cell_approx(&dem_auc_tab.rows[0][0], 12.0, 1e-12, "Deming DS0 emp");
    assert_num_cell_approx(&dem_auc_tab.rows[1][0], expected_dem_fit0, 1e-10, "Deming DS0 fit");
}

#[test]
fn nonlinear_4pl_ic50_unconstrained_vs_constrained_auc_and_fit_auc_tab() {
    // Partial inhibition dose-response with replicate scatter at identical log[Inhibitor] values.
    // True partial bottom = 0.25, top = 0.95 -> constrained Bottom=0, Top=1 shifts IC50 and fitted-curve AUC
    // while keeping empirical trapezoidal AUC identical.
    let log_concs = [-9.0, -8.0, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, log_concs.len()).unwrap();
    xy.data_sets[0].title = "Inhibitor".to_owned();
    let mut sheet = DataSheet::new("ic50-auc-ds", "IC50 4PL", TableArchetype::Xy(xy)).unwrap();

    let mut expected_emp_auc = 0.0_f64;
    let mut prev: Option<(f64, f64)> = None;
    for (r, &lx) in log_concs.iter().enumerate() {
        let y_true = inhib_4pl(lx, 0.25, 0.95, -6.0, 1.1);
        let y0 = y_true - 0.01;
        let y1 = y_true + 0.01;
        sheet.set_x_or_time_cell(r, 0, Cell::number(lx)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(y0)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 1), Cell::number(y1)).unwrap();
        if let Some((px, py)) = prev {
            expected_emp_auc += 0.5 * (py + y_true) * (lx - px);
        }
        prev = Some((lx, y_true));
    }

    // 1. Unconstrained 4PL IC50 fit.
    let nl_free = NonlinearFitSpec { profile_likelihood_ci: false, ..NonlinearFitSpec::new("log_inhibitor_vs_response_4pl") };
    let spec_free = AnalysisSpec::new("fit-ic50-free", "ic50-auc-ds", AnalysisKind::NonlinearRegression(Box::new(nl_free))).unwrap();
    let res_free = execute_analysis(&spec_free, &sheet, &HookContext::default()).unwrap();
    assert_eq!(res_free.status, ResultStatus::UpToDate);

    // Verify nonlinear_parameters row indices stay intact.
    let param_tab_free = res_free.tabs.iter().find(|t| t.id == "nonlinear_parameters").expect("nonlinear_parameters");
    assert_eq!(param_tab_free.row_labels, vec!["Bottom", "Top", "LogIC50", "HillSlope"]);

    let ic50_free = res_free.lookup_scalar("IC50", Some(0)).expect("unconstrained IC50");
    assert!((ic50_free - 1e-6).abs() < 1e-8, "expected free IC50 ~ 1e-6, got {ic50_free}");

    let emp_free =
        res_free.scalars.iter().find(|s| s.key == "AUC (trapezoidal)" && s.data_set_index == Some(0)).expect("free AUC (trapezoidal)").value;
    let fit_auc_free =
        res_free.scalars.iter().find(|s| s.key == "AUC (fitted curve)" && s.data_set_index == Some(0)).expect("free AUC (fitted curve)").value;
    assert!((emp_free - expected_emp_auc).abs() < 1e-12);

    // Verify fitted-curve AUC matches fine Simpson/trapezoidal numerical integral of the fitted 4PL model.
    let model = get_builtin_model("log_inhibitor_vs_response_4pl").unwrap();
    let free_params = [
        res_free.lookup_scalar("Bottom", Some(0)).unwrap(),
        res_free.lookup_scalar("Top", Some(0)).unwrap(),
        res_free.lookup_scalar("LogIC50", Some(0)).unwrap(),
        res_free.lookup_scalar("HillSlope", Some(0)).unwrap(),
    ];
    let fine_n = 2_000_usize;
    let mut fine_auc_free = 0.0_f64;
    for i in 0..fine_n {
        let x0 = -9.0 + 5.0 * (i as f64) / (fine_n as f64);
        let x1 = -9.0 + 5.0 * ((i + 1) as f64) / (fine_n as f64);
        let y0 = model.eval(&[x0], &free_params, 0).unwrap();
        let y1 = model.eval(&[x1], &free_params, 0).unwrap();
        fine_auc_free += 0.5 * (y0 + y1) * (x1 - x0);
    }
    assert!((fit_auc_free - fine_auc_free).abs() < 1e-4, "fit_auc_free={fit_auc_free}, fine={fine_auc_free}");

    // 2. Constrained Bottom = 0.0, Top = 1.0 4PL IC50 fit.
    let mut nl_const = NonlinearFitSpec { profile_likelihood_ci: false, ..NonlinearFitSpec::new("log_inhibitor_vs_response_4pl") };
    nl_const.parameter_rules = vec![
        ParameterRule {
            name: "Bottom".to_owned(),
            scope: ParameterScope::Constant(0.0),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        },
        ParameterRule { name: "Top".to_owned(), scope: ParameterScope::Constant(1.0), initial_override: None, lower_bound: None, upper_bound: None },
    ];
    let spec_const = AnalysisSpec::new("fit-ic50-const", "ic50-auc-ds", AnalysisKind::NonlinearRegression(Box::new(nl_const))).unwrap();
    let res_const = execute_analysis(&spec_const, &sheet, &HookContext::default()).unwrap();
    assert_eq!(res_const.status, ResultStatus::UpToDate);

    let param_tab_const = res_const.tabs.iter().find(|t| t.id == "nonlinear_parameters").expect("constrained nonlinear_parameters");
    assert_eq!(param_tab_const.row_labels, vec!["LogIC50", "HillSlope", "Bottom (Constant)", "Top (Constant)"]);

    let ic50_const = res_const.lookup_scalar("IC50", Some(0)).expect("constrained IC50");
    assert!(ic50_const > ic50_free * 1.2, "forcing Bottom=0 on partial inhibition shifts IC50 rightward: free={ic50_free}, const={ic50_const}");

    let emp_const =
        res_const.scalars.iter().find(|s| s.key == "AUC (trapezoidal)" && s.data_set_index == Some(0)).expect("constrained AUC (trapezoidal)").value;
    let fit_auc_const = res_const
        .scalars
        .iter()
        .find(|s| s.key == "AUC (fitted curve)" && s.data_set_index == Some(0))
        .expect("constrained AUC (fitted curve)")
        .value;
    assert!((emp_const - emp_free).abs() < 1e-12, "empirical trapezoidal AUC must be identical");
    let const_params =
        [0.0_f64, 1.0_f64, res_const.lookup_scalar("LogIC50", Some(0)).unwrap(), res_const.lookup_scalar("HillSlope", Some(0)).unwrap()];
    let mut fine_auc_const = 0.0_f64;
    for i in 0..fine_n {
        let x0 = -9.0 + 5.0 * (i as f64) / (fine_n as f64);
        let x1 = -9.0 + 5.0 * ((i + 1) as f64) / (fine_n as f64);
        let y0 = model.eval(&[x0], &const_params, 0).unwrap();
        let y1 = model.eval(&[x1], &const_params, 0).unwrap();
        fine_auc_const += 0.5 * (y0 + y1) * (x1 - x0);
    }
    assert!((fit_auc_const - fine_auc_const).abs() < 1e-4, "fit_auc_const={fit_auc_const}, fine={fine_auc_const}");
    assert!(
        (fit_auc_const - fit_auc_free).abs() > 0.02,
        "constrained Bottom=0/Top=1 curve changes fitted-curve AUC: free={fit_auc_free}, const={fit_auc_const}"
    );

    let auc_tab = res_const.tabs.iter().find(|t| t.id == "fit_auc").expect("fit_auc tab");
    assert_eq!(auc_tab.kind, ResultTabKind::Diagnostics);
    assert_eq!(auc_tab.column_headers, vec!["Inhibitor"]);
    assert_eq!(auc_tab.row_labels, vec!["Trapezoidal AUC", "Fitted curve AUC", "X min", "X max"]);
    assert_num_cell_approx(&auc_tab.rows[0][0], emp_const, 1e-12, "constrained tab emp AUC");
    assert_num_cell_approx(&auc_tab.rows[1][0], fit_auc_const, 1e-12, "constrained tab fit AUC");
    assert_num_cell_approx(&auc_tab.rows[2][0], -9.0, 1e-12, "constrained tab X min");
    assert_num_cell_approx(&auc_tab.rows[3][0], -4.0, 1e-12, "constrained tab X max");
}

#[test]
fn auc_handles_plot_x_bounds_and_skips_insufficient_datasets() {
    // Two datasets: DS0 has 5 points on [0, 4], DS1 has only 1 finite point (plus 1 NaN/excluded).
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    xy.data_sets[0].title = "Valid".to_owned();
    xy.data_sets[1].title = "TooFew".to_owned();
    let mut sheet = DataSheet::new("edge-auc-ds", "Edge AUC", TableArchetype::Xy(xy)).unwrap();

    for (r, &x) in [0.0, 1.0, 2.0, 3.0, 4.0].iter().enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(2.0 * x + 1.0)).unwrap();
    }
    sheet.set_cell(CellCoord::new(0, 1, 0), Cell::number(10.0)).unwrap();
    sheet.set_cell(CellCoord::new(1, 1, 0), Cell { excluded: true, ..Cell::number(20.0) }).unwrap();

    // Wider plot_x_min / plot_x_max must still integrate fitted curve across data [X min, X max] = [0, 4].
    let mut nl = NonlinearFitSpec { profile_likelihood_ci: false, ..NonlinearFitSpec::new("straight_line") };
    nl.plot_x_min = Some(-5.0);
    nl.plot_x_max = Some(10.0);
    nl.parameter_rules = vec![ParameterRule {
        name: "Slope".to_owned(),
        scope: ParameterScope::SharedGlobal,
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    }];
    let mut spec = AnalysisSpec::new("fit-edge-auc", "edge-auc-ds", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    // Fit only DS0 with plot_x bounds, or let DS0 & DS1 run: DS1 has 1 finite point so must be skipped by AUC.
    spec.selected_data_sets = vec![0, 1];
    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();

    // DS0 AUC on [0, 4] for y = 2x + 1 is 0.5 * (1 + 9) * 4 = 20.0 (not integrated over [-5, 10]!).
    let ds0_emp = res.lookup_scalar("AUC (trapezoidal)", Some(0)).expect("DS0 emp AUC");
    let ds0_fit = res.lookup_scalar("AUC (fitted curve)", Some(0)).expect("DS0 fit AUC");
    assert!((ds0_emp - 20.0).abs() < 1e-12);
    assert!((ds0_fit - 20.0).abs() < 1e-10);

    // DS1 has < 2 finite points -> no AUC scalars emitted for DS1, only DS0 column in fit_auc tab.
    assert!(res.lookup_scalar("AUC (trapezoidal)", Some(1)).is_none());
    assert!(res.lookup_scalar("AUC (fitted curve)", Some(1)).is_none());
    let auc_tab = res.tabs.iter().find(|t| t.id == "fit_auc").expect("fit_auc tab");
    assert_eq!(auc_tab.column_headers, vec!["Valid"]);
    assert_num_cell_approx(&auc_tab.rows[2][0], 0.0, 1e-12, "X min");
    assert_num_cell_approx(&auc_tab.rows[3][0], 4.0, 1e-12, "X max");
}

#[test]
fn clipped_overlay_auc_matches_exact_original_point_weights() {
    use curvebook_doc::{CurveSamplePoint, FittedCurveOverlay};
    use curvebook_testkit::assert_approx_eq;

    let xs = [0.0, 2.0, 5.0, 9.0];
    let mut scratch = Vec::new();
    let mut collapsed = Vec::new();
    let mut integrate = |ys: [f64; 4]| {
        let overlay = FittedCurveOverlay {
            data_set_index: 0,
            equation_id: "straight_line".to_owned(),
            converged: true,
            ambiguous: false,
            points: xs
                .into_iter()
                .zip(ys)
                .map(|(x, y)| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None })
                .collect(),
        };
        compute_curve_overlay_auc(&overlay, 0.5, 7.5, &mut scratch, &mut collapsed).expect("both limits lie inside the overlay")
    };

    // Integrate the linear basis functions on [0.5, 2], [2, 5], and [5, 7.5].
    // Their contributions are [9/16, 15/16], [3/2, 3/2], and [55/32, 25/32].
    // With baseline-relative ordinates [-2, 3, -1, 2], the dot product is 145/32.
    let abs_tol = 1e-12;
    assert_approx_eq(integrate([-2.0, 3.0, -1.0, 2.0]), 145.0 / 32.0, abs_tol, 0.0, "clipped signed area");
    for (i, weight) in [9.0 / 16.0, 39.0 / 16.0, 103.0 / 32.0, 25.0 / 32.0].into_iter().enumerate() {
        let mut basis = [0.0; 4];
        basis[i] = 1.0;
        assert_approx_eq(integrate(basis), weight, abs_tol, 0.0, &format!("clipped coefficient at x={}", xs[i]));
    }
}

#[test]
fn compute_curve_overlay_auc_rejects_narrowed_or_disjoint_overlays() {
    use curvebook_doc::{CurveSamplePoint, FittedCurveOverlay};

    let pt = |x: f64, y: f64| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    let narrowed = FittedCurveOverlay {
        data_set_index: 0,
        equation_id: "constant".to_owned(),
        converged: true,
        ambiguous: false,
        points: vec![pt(5.0, 2.0), pt(7.5, 2.0), pt(10.0, 2.0)],
    };
    let mut scratch = Vec::new();
    let mut collapsed = Vec::new();

    // Full [0, 10] requested while overlay only covers [5, 10] -> must return None (not truncated 10.0).
    assert_eq!(compute_curve_overlay_auc(&narrowed, 0.0, 10.0, &mut scratch, &mut collapsed), None);
    // Right-truncated overlay on [0, 5] while [0, 10] requested -> None.
    let left_only = FittedCurveOverlay { points: vec![pt(0.0, 2.0), pt(2.5, 2.0), pt(5.0, 2.0)], ..narrowed.clone() };
    assert_eq!(compute_curve_overlay_auc(&left_only, 0.0, 10.0, &mut scratch, &mut collapsed), None);
    // Disjoint [20, 30] requested when overlay spans [5, 10] -> None (not 0.0).
    assert_eq!(compute_curve_overlay_auc(&narrowed, 20.0, 30.0, &mut scratch, &mut collapsed), None);
    // Degenerate single-point interval outside overlay -> None.
    assert_eq!(compute_curve_overlay_auc(&narrowed, 0.0, 0.0, &mut scratch, &mut collapsed), None);
    // Matching sub-interval [5, 10] covered by overlay -> exact trapezoidal area 10.0.
    let covered = compute_curve_overlay_auc(&narrowed, 5.0, 10.0, &mut scratch, &mut collapsed).expect("covered [5, 10]");
    assert!((covered - 10.0).abs() < 1e-12);

    // Unsorted / duplicate-X overlay must also enforce coverage after collapse.
    let unsorted_partial = FittedCurveOverlay { points: vec![pt(8.0, 2.0), pt(5.0, 2.0), pt(8.0, 2.0)], ..narrowed };
    assert_eq!(compute_curve_overlay_auc(&unsorted_partial, 0.0, 10.0, &mut scratch, &mut collapsed), None);
}

#[test]
fn r19_6_append_nonlinear_parameter_tab_applies_abs_and_empty_for_nan_across_all_branches() {
    use curvebook_doc::{IdentifiabilityMode, ResultSheet};

    use crate::diagnostics::CovarianceDiagnostics;
    use crate::solver::{FittedParameterSummary, InferenceAvailability, LikelihoodCriteriaAvailability, NonlinearFitResult};
    use curvebook_fit_models::error::{FitIdentifiability, FitStatus, ParameterNote};

    let make_param = |slot_index: usize, name: &str, hougaard_g1: f64, notes: Vec<ParameterNote>| FittedParameterSummary {
        slot_index,
        name: name.to_owned(),
        dataset_index: None,
        estimate: 1.5,
        se: 0.25,
        ci_lower: CiBound::Finite(1.0),
        ci_upper: CiBound::Finite(2.0),
        symmetric_ci_lower: 1.0,
        symmetric_ci_upper: 2.0,
        dependency: 0.2,
        hougaard_g1,
        notes,
        inference_availability: InferenceAvailability::Available,
    };

    let fit = NonlinearFitResult {
        equation_id: "test_eq".to_owned(),
        equation_name: "Test Eq".to_owned(),
        fit_method: curvebook_doc::FitMethod::LeastSquares,
        inference_availability: InferenceAvailability::Available,
        status: FitStatus::Converged,
        identifiability: FitIdentifiability::Identifiable,
        iterations: 5,
        n_obs: 10,
        n_outliers_excluded: 0,
        k_free: 4,
        df: 6,
        rss: 1.0,
        weighted_ss: 1.0,
        predicted_y_neg_log_weight_sum: None,
        rsd: (1.0_f64 / 6.0).sqrt(),
        rsdr: None,
        r_squared: 0.99,
        adj_r_squared: 0.985,
        rmse: (1.0_f64 / 10.0).sqrt(),
        weighted_r_squared: None,
        weighted_adj_r_squared: None,
        weighted_rmse: None,
        weighted_sy_x: None,
        poisson_gof: None,
        aic_c: Some(10.0),
        bic: Some(11.0),
        likelihood_criteria_availability: LikelihoodCriteriaAvailability::Available,
        parameters: vec![
            make_param(0, "NegNormal", -13.0577, Vec::new()),
            make_param(1, "NanNormal", f64::NAN, Vec::new()),
            make_param(2, "NegUnstable", -4.25, vec![ParameterNote::Unstable]),
            make_param(3, "NanUnstable", f64::NAN, vec![ParameterNote::Unstable]),
        ],
        fixed_constants: Vec::new(),
        covariance: CovarianceDiagnostics {
            standard_errors: vec![0.25; 4],
            symmetric_ci_lower: vec![1.0; 4],
            symmetric_ci_upper: vec![2.0; 4],
            covariance_matrix: Vec::new(),
            correlation_matrix: Vec::new(),
            dependencies: vec![0.2; 4],
            numerical_rank: 4,
            ambiguous: false,
        },
        datasets: Vec::new(),
        derived_scalars: Vec::new(),
        runs_test: None,
        lack_of_fit: None,
        normality: None,
        normality_anderson_darling: None,
        normality_lilliefors_ks: None,
        homoscedasticity: None,
        rout: None,
        interpolated_x: Vec::new(),
        interpolated_y: Vec::new(),
        curvature: None,
        relative_offset_orthogonality: None,
        has_shared_parameters: false,
    };

    for (profile_ci, expected_cols) in [(false, 5_usize), (true, 4_usize)] {
        let mut nl = NonlinearFitSpec::new("test_eq");
        nl.profile_likelihood_ci = profile_ci;
        nl.identifiability_mode = Some(IdentifiabilityMode::IdentifyUnstableParameters);
        let spec = AnalysisSpec::new("r196-unit", "ds1", AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        let mut res = ResultSheet::new(spec).unwrap();
        append_nonlinear_parameter_tab(&mut res, &fit, &nl);
        let tab = res.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
        assert_eq!(tab.column_headers.len(), expected_cols);
        let hc = tab.column_headers.iter().position(|h| h == "Hougaard |g1|").unwrap();

        let res_oracles = curvebook_testkit::oracle::CaseFile::from_json_str(
            "crates/fit/tests/oracles/result_synthetic_regression.json",
            include_str!("../../tests/oracles/result_synthetic_regression.json"),
        )
        .expect("valid result_synthetic_regression.json");
        let ResultCell::Number { value: g1_norm, .. } = tab.rows[0][hc] else { panic!("expected numeric g1") };
        assert_eq!(tab.rows[1][hc], ResultCell::Empty, "normal NaN g1 rendered as Empty");
        let ResultCell::Number { value: g1_unst, .. } = tab.rows[2][hc] else { panic!("expected numeric unstable g1") };
        assert_eq!(tab.rows[3][hc], ResultCell::Empty, "unstable NaN g1 rendered as Empty");
        res_oracles.assert_case(
            "hougaard_abs_g1_passthrough",
            &[
                ("normal_abs_g1", curvebook_testkit::oracle::ActualValue::from(g1_norm)),
                ("unstable_abs_g1", curvebook_testkit::oracle::ActualValue::from(g1_unst)),
            ],
        );
    }
}

fn build_partial_decay_fixture() -> (DataSheet, AnalysisSpec, curvebook_doc::ResultSheet) {
    let xs = [0.0_f64, 1.0, 2.0, 4.0, 8.0, 12.0];
    let mut xy = XyTable::new(SubcolumnMode::Single, 4, 7).unwrap();
    xy.data_sets[0].title = "CleanA".to_owned();
    xy.data_sets[1].title = "TooFew".to_owned();
    xy.data_sets[2].title = "CleanB".to_owned();
    xy.data_sets[3].title = "CleanC".to_owned();
    let mut sheet = DataSheet::new("partial-decay", "PartialDecay", TableArchetype::Xy(xy)).unwrap();
    for (r, &x) in xs.iter().enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(10.0 + 90.0 * (-0.35 * x).exp())).unwrap();
        if r < 2 {
            sheet.set_cell(CellCoord::new(r, 1, 0), Cell::number(50.0 - 5.0 * x)).unwrap();
        }
        sheet.set_cell(CellCoord::new(r, 2, 0), Cell::number(5.0 + 80.0 * (-0.25 * x).exp())).unwrap();
        sheet.set_cell(CellCoord::new(r, 3, 0), Cell::number(15.0 + 70.0 * (-0.45 * x).exp())).unwrap();
    }
    sheet.set_cell(CellCoord::new(6, 0, 0), Cell::number(50.0)).unwrap();
    sheet.set_cell(CellCoord::new(6, 1, 0), Cell::number(40.0)).unwrap();

    let nl = NonlinearFitSpec {
        profile_likelihood_ci: false,
        identify_unstable_parameters: true,
        interpolate_unknowns: true,
        emit_residuals_tab: true,
        emit_covariance_tab: true,
        summary_parameter: Some("K".to_owned()),
        ..NonlinearFitSpec::new("one_phase_decay")
    };
    let spec = AnalysisSpec::new("fit-partial-1", "partial-decay", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    (sheet, spec, res)
}

#[test]
fn partial_independent_convergence_quarantines_params_scalars_and_gof() {
    let (_, _, res) = build_partial_decay_fixture();

    assert_eq!(res.status, ResultStatus::UpToDate);
    assert_eq!(res.fitted_curves.len(), 4);
    assert!(res.fitted_curves[0].converged && !res.fitted_curves[0].points.is_empty());
    assert!(!res.fitted_curves[1].converged && res.fitted_curves[1].points.is_empty());
    assert!(res.fitted_curves[2].converged && res.fitted_curves[3].converged);

    let res_oracles = curvebook_testkit::oracle::CaseFile::from_json_str(
        "crates/fit/tests/oracles/result_synthetic_regression.json",
        include_str!("../../tests/oracles/result_synthetic_regression.json"),
    )
    .expect("valid result_synthetic_regression.json");
    assert!(res.lookup_scalar("K", Some(1)).is_none());
    assert!(res.lookup_scalar("HalfLife", Some(0)).is_some() && res.lookup_scalar("HalfLife", Some(1)).is_none());
    assert!(res.lookup_scalar("AUC (fitted curve)", Some(0)).is_some() && res.lookup_scalar("AUC (fitted curve)", Some(1)).is_none());
    assert!(res.lookup_scalar("AUC (trapezoidal)", Some(1)).is_some());

    let param_tab = res.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
    let clean_k_row = param_tab.row_labels.iter().position(|l| l == "K [CleanA]").unwrap();
    let ResultCell::Number { value: clean_k_val, .. } = param_tab.rows[clean_k_row][0] else { panic!("expected numeric CleanA K") };
    res_oracles.assert_case(
        "partial_decay_synthetic_k_recovery",
        &[
            ("clean_a_k", curvebook_testkit::oracle::ActualValue::from(res.lookup_scalar("K", Some(0)).unwrap())),
            ("clean_b_k", curvebook_testkit::oracle::ActualValue::from(res.lookup_scalar("K", Some(2)).unwrap())),
            ("clean_c_k", curvebook_testkit::oracle::ActualValue::from(res.lookup_scalar("K", Some(3)).unwrap())),
            ("clean_a_tab_k", curvebook_testkit::oracle::ActualValue::from(clean_k_val)),
        ],
    );
    assert_eq!(param_tab.rows[clean_k_row][2], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    let bad_k_row = param_tab.row_labels.iter().position(|l| l == "K [TooFew]").unwrap();
    assert_eq!(param_tab.rows[bad_k_row][0], ResultCell::Text("Failed (insufficient data)".to_owned()));
    assert_eq!(param_tab.rows[bad_k_row][2], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    assert!(res.cell_details.iter().any(|d| d.tab_id == "nonlinear_parameters" && d.row == bad_k_row && d.detail.contains("insufficient")));

    let gof_tab = res.tabs.iter().find(|t| t.id == "nonlinear_gof").unwrap();
    assert_eq!(gof_tab.row_labels[0], "Fit status");
    assert_eq!(gof_tab.rows[0][0], ResultCell::Text("Converged".to_owned()));
    assert_eq!(gof_tab.rows[0][1], ResultCell::Text("Failed (insufficient data)".to_owned()));
    let r2_idx = gof_tab.row_labels.iter().position(|l| l == "R squared").unwrap();
    assert!(matches!(gof_tab.rows[r2_idx][0], ResultCell::Number { value, .. } if value > 0.999));
    assert_eq!(gof_tab.rows[r2_idx][1], ResultCell::Empty);
    let n_idx = gof_tab.row_labels.iter().position(|l| l == "Number of points analyzed").unwrap();
    assert_num_cell_approx(&gof_tab.rows[n_idx][1], 2.0, 1e-12, "TooFew analyzed points");
}

#[test]
fn partial_independent_convergence_quarantines_summary_residuals_cov_unknowns_and_horizontal() {
    use curvebook_doc::ChecklistStatus;

    use crate::solver::HorizontalLineClassification;

    let (sheet, spec, res) = build_partial_decay_fixture();

    let summary_tab = res.tabs.iter().find(|t| t.id == "nonlinear_parameter_summary").unwrap();
    assert_eq!(summary_tab.rows[1][0], ResultCell::Text("Failed (insufficient data)".to_owned()));
    let TableArchetype::Column(col) = &res.analyzable_data.as_ref().expect("analyzable_data").archetype else {
        panic!("expected Column analyzable_data");
    };
    assert!(matches!(col.data_sets[0].cells[0][0].value, curvebook_doc::CellValue::Number(_)));
    assert!(col.data_sets[1].cells[0][0].is_empty());
    assert!(matches!(col.data_sets[2].cells[0][0].value, curvebook_doc::CellValue::Number(_)));

    let resid_tab = res.tabs.iter().find(|t| t.id == "nonlinear_residuals").unwrap();
    assert_eq!(resid_tab.rows.len(), 18);
    assert!(resid_tab.footnotes.iter().any(|f| f.contains("TooFew")));
    let cov_tab = res.tabs.iter().find(|t| t.id == "nonlinear_covariance").unwrap();
    assert_eq!(cov_tab.column_headers.len(), 9);
    assert!(cov_tab.column_headers.iter().all(|h| !h.contains("TooFew")));

    let interp_tab = res.tabs.iter().find(|t| t.id == "nonlinear_interpolated").unwrap();
    assert_eq!(interp_tab.rows.len(), 6);
    assert!(matches!(interp_tab.rows[0][1], ResultCell::Number { value, .. } if value.is_finite()));
    assert_eq!(interp_tab.rows[0][2], ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable });
    assert!(interp_tab.rows[1..].iter().all(|row| {
        row[1] == ResultCell::Text("Failed (insufficient data)".to_owned())
            && row[2] == ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable }
    }));

    let conv = res.checklist.iter().find(|c| c.assumption == "Solver convergence").expect("Solver convergence item");
    assert_eq!(conv.status, ChecklistStatus::Violated);
    assert!(conv.explanation.contains("1 of 4 datasets (TooFew)"));
    assert!(res.checklist.iter().any(|c| c.assumption == "Parameter identifiability"
        && c.status == ChecklistStatus::Info
        && c.explanation.starts_with("No identifiability problem")));

    let h_cmp = super::compare_nonlinear_analysis_vs_horizontal_line(&spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(h_cmp.per_dataset.len(), 4);
    assert_eq!(h_cmp.per_dataset[1].classification, HorizontalLineClassification::PrimaryFitDidNotConverge);
    assert_ne!(h_cmp.per_dataset[0].classification, HorizontalLineClassification::PrimaryFitDidNotConverge);
}

#[test]
fn partial_independent_convergence_handles_weights_diverged_rout_and_all_failed() {
    use curvebook_fit_models::error::FitError;

    // 1. Hard ImpossibleWeights (Y = 0 under 1/Y^2) on 1 of 3 datasets leaves the other 2 converged.
    let mut xy_w = XyTable::new(SubcolumnMode::Single, 3, 5).unwrap();
    xy_w.data_sets[0].title = "PosA".to_owned();
    xy_w.data_sets[1].title = "ZeroY".to_owned();
    xy_w.data_sets[2].title = "PosB".to_owned();
    let mut sheet_w = DataSheet::new("partial-w", "PartialW", TableArchetype::Xy(xy_w)).unwrap();
    for r in 0..5 {
        let x = (r + 1) as f64;
        sheet_w.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet_w.set_cell(CellCoord::new(r, 0, 0), Cell::number(2.0 + 3.0 * x)).unwrap();
        sheet_w.set_cell(CellCoord::new(r, 1, 0), Cell::number(if r == 2 { 0.0 } else { 2.0 + 3.0 * x })).unwrap();
        sheet_w.set_cell(CellCoord::new(r, 2, 0), Cell::number(5.0 + 2.0 * x)).unwrap();
    }
    let nl_w =
        NonlinearFitSpec { weighting: WeightingScheme::RelativeSquare, profile_likelihood_ci: false, ..NonlinearFitSpec::new("straight_line") };
    let spec_w = AnalysisSpec::new("fit-partial-w", "partial-w", AnalysisKind::NonlinearRegression(Box::new(nl_w))).unwrap();
    let res_w = execute_analysis(&spec_w, &sheet_w, &HookContext::default()).unwrap();
    assert_eq!(res_w.status, ResultStatus::UpToDate);
    assert!(res_w.fitted_curves[0].converged && !res_w.fitted_curves[1].converged && res_w.fitted_curves[2].converged);
    assert!(res_w.lookup_scalar("Slope", Some(0)).is_some() && res_w.lookup_scalar("Slope", Some(1)).is_none());

    // 2. Optimizer Diverged on 1 of 2 datasets using custom DSL -> ResultStatus::UpToDate with clean dataset intact.
    let mut xy_d = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    xy_d.data_sets[0].title = "CleanLine".to_owned();
    xy_d.data_sets[1].title = "DivergedLine".to_owned();
    let mut sheet_d = DataSheet::new("partial-div", "PartialDiv", TableArchetype::Xy(xy_d)).unwrap();
    for r in 0..5 {
        let x = (r + 1) as f64;
        sheet_d.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet_d.set_cell(CellCoord::new(r, 0, 0), Cell::number(0.5 * x)).unwrap();
        sheet_d.set_cell(CellCoord::new(r, 1, 0), Cell::number(3.0 * x)).unwrap();
    }
    let mut nl_d = NonlinearFitSpec::new("custom_div");
    nl_d.custom_dsl = Some("Y = A * X + 0.0 * sqrt(1.0 - A)".to_owned());
    nl_d.profile_likelihood_ci = false;
    nl_d.parameter_rules = vec![ParameterRule {
        name: "A".to_owned(),
        scope: ParameterScope::Local,
        initial_override: Some(0.99),
        lower_bound: None,
        upper_bound: None,
    }];
    let spec_d = AnalysisSpec::new("fit-partial-d", "partial-div", AnalysisKind::NonlinearRegression(Box::new(nl_d))).unwrap();
    let res_d = execute_analysis(&spec_d, &sheet_d, &HookContext::default()).unwrap();
    assert_eq!(res_d.status, ResultStatus::UpToDate);
    assert!(res_d.fitted_curves[0].converged && !res_d.fitted_curves[1].converged && res_d.fitted_curves[1].points.is_empty());
    assert!((res_d.lookup_scalar("A", Some(0)).unwrap() - 0.5).abs() < 1e-4 && res_d.lookup_scalar("A", Some(1)).is_none());

    // 3. ROUT prefilter tolerates 1 dataset failing InsufficientData while cleaning & fitting the other dataset.
    let mut xy_r = XyTable::new(SubcolumnMode::Single, 2, 7).unwrap();
    xy_r.data_sets[0].title = "RoutGood".to_owned();
    xy_r.data_sets[1].title = "RoutShort".to_owned();
    let mut sheet_r = DataSheet::new("partial-rout", "PartialRout", TableArchetype::Xy(xy_r)).unwrap();
    for r in 0..7 {
        let x = (r + 1) as f64;
        sheet_r.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet_r.set_cell(CellCoord::new(r, 0, 0), Cell::number(if r == 3 { 200.0 } else { 1.0 + 2.0 * x })).unwrap();
        if r < 2 {
            sheet_r.set_cell(CellCoord::new(r, 1, 0), Cell::number(1.0 + x)).unwrap();
        }
    }
    let nl_r = NonlinearFitSpec {
        method: curvebook_doc::FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        profile_likelihood_ci: false,
        ..NonlinearFitSpec::new("straight_line")
    };
    let spec_r = AnalysisSpec::new("fit-partial-r", "partial-rout", AnalysisKind::NonlinearRegression(Box::new(nl_r))).unwrap();
    let res_r = execute_analysis(&spec_r, &sheet_r, &HookContext::default()).unwrap();
    assert_eq!(res_r.status, ResultStatus::UpToDate);
    assert!(res_r.fitted_curves[0].converged && !res_r.fitted_curves[1].converged);
    assert!((res_r.lookup_scalar("Slope", Some(0)).unwrap() - 2.0).abs() < 1e-2 && res_r.lookup_scalar("Slope", Some(1)).is_none());

    // 4. All-failed multi-dataset still returns Err(InsufficientData).
    let xy_all_bad = XyTable::new(SubcolumnMode::Single, 2, 2).unwrap();
    let mut sheet_all_bad = DataSheet::new("all-short", "AllShort", TableArchetype::Xy(xy_all_bad)).unwrap();
    for r in 0..2 {
        sheet_all_bad.set_x_or_time_cell(r, 0, Cell::number(r as f64)).unwrap();
        sheet_all_bad.set_cell(CellCoord::new(r, 0, 0), Cell::number((r + 1) as f64)).unwrap();
        sheet_all_bad.set_cell(CellCoord::new(r, 1, 0), Cell::number((r + 2) as f64)).unwrap();
    }
    let spec_all_bad =
        AnalysisSpec::new("fit-all-short", "all-short", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("one_phase_decay"))))
            .unwrap();
    assert!(matches!(execute_analysis(&spec_all_bad, &sheet_all_bad, &HookContext::default()), Err(FitError::InsufficientData { .. })));
}

#[test]
fn integer_count_and_df_cells_emit_exact_result_cell_integer() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    xy.data_sets[0].title = String::from("Signal");
    let mut sheet = DataSheet::new("xy-int", "Signal", TableArchetype::Xy(xy)).unwrap();
    for (r, x) in [1.0, 2.0, 3.0, 4.0, 10.0].into_iter().enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(2.0 * x + 1.0)).unwrap();
    }
    let lin_spec = AnalysisSpec::new(
        "fit-lin-int",
        "xy-int",
        AnalysisKind::LinearRegression(LinearRegressionSpec { x_range_filter: Some((Some(1.0), Some(5.0))), ..LinearRegressionSpec::default() }),
    )
    .unwrap();
    let lin_res = execute_analysis(&lin_spec, &sheet, &HookContext::default()).unwrap();
    let lin_tab = lin_res.tabs.iter().find(|t| t.id == "linear_summary").expect("linear_summary tab");
    let row_cell = |lbl: &str| {
        let idx = lin_tab.row_labels.iter().position(|r| r == lbl).unwrap_or_else(|| panic!("missing `{lbl}`"));
        &lin_tab.rows[idx][0]
    };
    assert_eq!(row_cell("Observations analyzed"), &ResultCell::Integer(4));
    assert_eq!(row_cell("Excluded by X range"), &ResultCell::Integer(1));
    assert_eq!(row_cell("Residual degrees of freedom"), &ResultCell::Integer(2));

    let nl_spec = AnalysisSpec::new(
        "fit-nl-int",
        "xy-int",
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
            output_significant_digits: Some(2),
            profile_likelihood_ci: false,
            ..NonlinearFitSpec::new("straight_line")
        })),
    )
    .unwrap();
    let nl_res = execute_analysis(&nl_spec, &sheet, &HookContext::default()).unwrap();
    let gof = nl_res.tabs.iter().find(|t| t.id == "nonlinear_gof").expect("nonlinear_gof tab");
    let gof_cell = |lbl: &str| {
        let idx = gof.row_labels.iter().position(|r| r == lbl).unwrap_or_else(|| panic!("missing `{lbl}`"));
        &gof.rows[idx][0]
    };
    assert_eq!(gof_cell("Degrees of Freedom"), &ResultCell::Integer(3));
    assert_eq!(gof_cell("Number of points analyzed"), &ResultCell::Integer(5));
}

#[test]
fn single_dataset_presummarized_poisson_gof_matches_grouped_means_label_and_footnote() {
    let mut table = XyTable::new(SubcolumnMode::MeanSdN, 1, 4).unwrap();
    table.data_sets[0].title = "Counts".to_owned();
    let mut sheet = DataSheet::new("xy-pois-presum", "Pre-summarized Poisson", TableArchetype::Xy(table)).unwrap();
    for (r, (x, mean, sd, n)) in [(1.0, 10.0, 3.0, 4.0), (2.0, 16.0, 4.0, 4.0), (3.0, 22.0, 5.0, 4.0), (4.0, 28.0, 5.0, 4.0)].into_iter().enumerate()
    {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(mean)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 1), Cell::number(sd)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 2), Cell::number(n)).unwrap();
    }
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.method = curvebook_doc::FitMethod::PoissonDeviance;
    nl.profile_likelihood_ci = false;
    let spec = AnalysisSpec::new("fit-pois-presum", "xy-pois-presum", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(
        res.residual_definition.as_ref().map(|d| d.kind),
        Some(curvebook_doc::ResidualKind::GlmPearson),
        "Poisson curve fits must record Pearson residuals (GlmPearson), matching results.rs",
    );
    let gof = res.tabs.iter().find(|t| t.id == "nonlinear_gof").expect("nonlinear_gof tab");
    assert!(
        gof.row_labels.iter().any(|lbl| lbl == "Poisson Deviance (grouped means)"),
        "expected unified grouped-means Poisson deviance row label, got {:?}",
        gof.row_labels
    );
    assert!(
        gof.footnotes.iter().any(|f| f.contains("Pre-summarized Poisson input uses the grouped-count likelihood")),
        "expected unified pre-summarized Poisson footnote, got {:?}",
        gof.footnotes
    );
}

#[test]
fn partial_independent_k_free_plot_only_counts_and_poisson_row_means_range_accounting() {
    use curvebook_doc::{FitMethod, ReplicateFitMode};
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries};

    // (a): partial independent convergence pools k_free and ObservationAccounting.analyzed.
    let mut table = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    table.data_sets[0].title = "Good".to_owned();
    table.data_sets[1].title = "Broken".to_owned();
    let mut sheet = DataSheet::new("xy-partial-ind", "Partial", TableArchetype::Xy(table)).unwrap();
    for (r, x) in [1.0, 2.0, 3.0, 4.0, 5.0].into_iter().enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(2.0 * x + 1.0)).unwrap();
    }
    // Dataset 1 has only 1 point -> InsufficientData while dataset 0 converges.
    sheet.set_cell(CellCoord::new(0, 1, 0), Cell::number(5.0)).unwrap();

    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.profile_likelihood_ci = false;
    let spec = AnalysisSpec::new("fit-partial-ind", "xy-partial-ind", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    let acc = res.observation_accounting.as_ref().expect("observation_accounting");
    assert_eq!(acc.analyzed, 5, "failed dataset's points must not inflate ObservationAccounting::analyzed");

    let model = get_builtin_model("straight_line").unwrap();
    let ds_good = DatasetSeries {
        data_set_index: 0,
        label: "Good".to_owned(),
        points: (1..=5).map(|i| DataPoint::xy(i as f64, 2.0 * (i as f64) + 1.0)).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let ds_bad = DatasetSeries {
        data_set_index: 1,
        label: "Broken".to_owned(),
        points: vec![DataPoint::xy(1.0, 5.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let fit = crate::solver::fit_nonlinear(
        model.as_ref(),
        &[ds_good, ds_bad],
        &HookContext::default(),
        &crate::solver::SolverConfig { compute_profile_ci: false, compute_bands: false, ..crate::solver::SolverConfig::default() },
    )
    .unwrap();
    assert_eq!(fit.n_obs, 5);
    assert_eq!(fit.k_free, 2, "pooled k_free must exclude failed dataset's parameters");
    assert_eq!(fit.n_obs - fit.k_free, fit.df);

    // plot_function_only with an out-of-domain point keeps per-dataset n_obs/k_free/df consistent.
    let log_model =
        curvebook_fit_models::dsl::CompiledDslModel::compile("plot_only_log", "Y = A * log(X) + B\n[InitialValues]\nA = 2\nB = 1").unwrap();
    let ds_dom = DatasetSeries {
        data_set_index: 0,
        label: "Dom".to_owned(),
        points: vec![DataPoint::xy(-1.0, 0.0), DataPoint::xy(1.0, 1.0), DataPoint::xy(2.0, 2.5), DataPoint::xy(4.0, 3.8)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let fit_plot = crate::solver::fit_nonlinear(
        &log_model,
        &[ds_dom],
        &HookContext::default(),
        &crate::solver::SolverConfig {
            plot_function_only: true,
            compute_profile_ci: false,
            compute_bands: false,
            ..crate::solver::SolverConfig::default()
        },
    )
    .unwrap();
    assert_eq!(fit_plot.n_obs, 3);
    assert_eq!(fit_plot.k_free, 2);
    assert_eq!(fit_plot.df, 1);
    let ds0 = &fit_plot.datasets[0];
    assert_eq!(ds0.n_obs, 3);
    assert_eq!(ds0.y_hat.len(), 3);
    assert_eq!(ds0.k_free, 2);
    assert_eq!(ds0.df, 1);
    assert_eq!(ds0.effective_k_free, Some(2.0));
    assert_eq!(ds0.effective_df, Some(1.0));

    // (b): PoissonDeviance + RowMeansOnly + x_range_filter preserves replicate count in omitted_out_of_range.
    let mut rep_xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 5).unwrap();
    rep_xy.data_sets[0].title = "Counts".to_owned();
    let mut rep_sheet = DataSheet::new("xy-pois-rm", "PoisRM", TableArchetype::Xy(rep_xy)).unwrap();
    for (r, x) in [1.0, 2.0, 3.0, 4.0, 10.0].into_iter().enumerate() {
        rep_sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        for s in 0..3 {
            rep_sheet.set_cell(CellCoord::new(r, 0, s), Cell::number(2.0 * x + 5.0 + (s as f64))).unwrap();
        }
    }
    let mut nl_pois = NonlinearFitSpec::new("straight_line");
    nl_pois.method = FitMethod::PoissonDeviance;
    nl_pois.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
    nl_pois.x_range_filter = Some((Some(1.0), Some(5.0)));
    nl_pois.profile_likelihood_ci = false;
    let spec_pois = AnalysisSpec::new("fit-pois-rm", "xy-pois-rm", AnalysisKind::NonlinearRegression(Box::new(nl_pois))).unwrap();
    let res_pois = execute_analysis(&spec_pois, &rep_sheet, &HookContext::default()).unwrap();
    let acc_pois = res_pois.observation_accounting.as_ref().expect("poisson accounting");
    assert_eq!(acc_pois.omitted_out_of_range, 3, "row of 3 replicates excluded by range must count as 3 in Poisson RowMeansOnly");
    assert_eq!(acc_pois.analyzed, 12);
}

#[test]
fn residuals_qq_ranks_weighted_residuals_and_maps_nan_to_empty() {
    use curvebook_doc::WeightingScheme;

    // (a): under 1/Y^2 weighting, Q-Q normal quantiles must rank weighted residuals, not raw residuals.
    let mut table = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    table.data_sets[0].title = "Hetero".to_owned();
    let mut sheet = DataSheet::new("xy-qq-w", "Hetero", TableArchetype::Xy(table)).unwrap();
    for (r, (x, y)) in [(1.0, 1.4), (2.0, 2.0), (3.0, 3.0), (10.0, 10.5), (50.0, 50.0), (100.0, 99.0)].into_iter().enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(y)).unwrap();
    }
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.weighting = WeightingScheme::RelativeSquare;
    nl.profile_likelihood_ci = false;
    let spec = AnalysisSpec::new("fit-qq-w", "xy-qq-w", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    let tab = res.tabs.iter().find(|t| t.id == "nonlinear_residuals").expect("residuals tab");
    let mut pairs: Vec<(f64, f64)> = tab
        .rows
        .iter()
        .map(|row| match (&row[2], &row[4]) {
            (ResultCell::Number { value: wr, .. }, ResultCell::Number { value: qq, .. }) => (*wr, *qq),
            other => panic!("expected numeric weighted residual and qq, got {other:?}"),
        })
        .collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    for w in pairs.windows(2) {
        assert!(w[0].1 <= w[1].1, "Q-Q quantiles must be non-decreasing in weighted residual: {pairs:?}");
    }

    // (b): NaN residual must yield ResultCell::Empty (not a finite top normal quantile).
    let model = curvebook_fit_models::library::get_builtin_model("straight_line").unwrap();
    let ds = curvebook_fit_models::types::DatasetSeries {
        data_set_index: 0,
        label: "A".to_owned(),
        points: vec![
            curvebook_fit_models::types::DataPoint::xy(1.0, 2.1),
            curvebook_fit_models::types::DataPoint::xy(2.0, 3.9),
            curvebook_fit_models::types::DataPoint::xy(3.0, 6.2),
            curvebook_fit_models::types::DataPoint::xy(4.0, 7.8),
        ],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let mut fit = crate::solver::fit_nonlinear(
        model.as_ref(),
        &[ds],
        &HookContext::default(),
        &crate::solver::SolverConfig { compute_profile_ci: false, compute_bands: false, ..crate::solver::SolverConfig::default() },
    )
    .unwrap();
    fit.datasets[0].residuals[1] = f64::NAN;
    fit.datasets[0].weighted_residuals[1] = f64::NAN;
    let mut out = curvebook_doc::ResultSheet::new(spec).unwrap();
    super::aux_tabs::append_nonlinear_residuals_tab(&mut out, &fit);
    let rtab = out.tabs.iter().find(|t| t.id == "nonlinear_residuals").expect("residuals tab");
    assert_eq!(rtab.rows[1][4], ResultCell::Empty, "NaN residual must not receive a finite Q-Q quantile");
    assert!(matches!(rtab.rows[0][4], ResultCell::Number { value: v, .. } if v.is_finite()));
}

#[test]
fn adaptive_scalar_p_value_formatting_and_dataset_display_names() {
    // nanomolar fit footnotes must not collapse to 0.000000 and checklist P-values must never emit "p = < 0.0001".
    assert_eq!(super::format_p_eq_or_lt(1e-8), "p < 0.0001");
    assert_eq!(super::format_p_eq_or_lt(0.0423), "p = 0.0423");
    assert!(!super::format_p_eq_or_lt(0.0).contains("p = <"));

    let mut nano_xy = XyTable::new(SubcolumnMode::Single, 1, 8).unwrap();
    nano_xy.data_sets[0].title = "Nano".to_owned();
    let mut nano_sheet = DataSheet::new("xy-nano-fmt", "Nano", TableArchetype::Xy(nano_xy)).unwrap();
    let noise = [1e-10, -2e-10, 1.5e-10, -1e-10, 2e-10, -1.5e-10, 0.5e-10, -0.5e-10];
    for (r, &e) in noise.iter().enumerate() {
        let x = (r + 1) as f64;
        nano_sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        nano_sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number((1.0 + 2.0 * x) * 1e-9 + e)).unwrap();
    }
    let mut nl_nano = NonlinearFitSpec::new("straight_line");
    nl_nano.profile_likelihood_ci = false;
    let spec_nano = AnalysisSpec::new("fit-nano-fmt", "xy-nano-fmt", AnalysisKind::NonlinearRegression(Box::new(nl_nano))).unwrap();
    let res_nano = execute_analysis(&spec_nano, &nano_sheet, &HookContext::default()).unwrap();
    let ptab = res_nano.tabs.iter().find(|t| t.id == "nonlinear_parameters").expect("params tab");
    assert!(ptab.footnotes.iter().all(|f| !f.contains("0.000000")), "nanomolar fit footnote collapsed to 0.000000: {:?}", ptab.footnotes);

    // blank and duplicate dataset titles resolve via dataset_display_names in GOF, Residuals, Interpolated, and Checklist.
    let mut dup_xy = XyTable::new(SubcolumnMode::Single, 3, 6).unwrap();
    dup_xy.data_sets[0].title = String::new();
    dup_xy.data_sets[1].title = "Rep".to_owned();
    dup_xy.data_sets[2].title = "Rep".to_owned();
    let mut dup_sheet = DataSheet::new("xy-dup-lbl", "Dup", TableArchetype::Xy(dup_xy)).unwrap();
    for r in 0..5 {
        let x = (r + 1) as f64;
        dup_sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        dup_sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(2.0 * x + 1.0)).unwrap();
        dup_sheet.set_cell(CellCoord::new(r, 1, 0), Cell::number(2.0 * x + 2.0)).unwrap();
        dup_sheet.set_cell(CellCoord::new(r, 2, 0), Cell::number(2.0 * x + 3.0)).unwrap();
    }
    // Row 5: unknown Y for interpolation.
    dup_sheet.set_cell(CellCoord::new(5, 0, 0), Cell::number(7.0)).unwrap();
    let mut nl_dup = NonlinearFitSpec::new("straight_line");
    nl_dup.profile_likelihood_ci = false;
    nl_dup.interpolate_unknowns = true;
    nl_dup.parameter_rules.push(curvebook_doc::ParameterRule {
        name: "Slope".to_owned(),
        scope: curvebook_doc::ParameterScope::SharedGlobal,
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });
    let spec_dup = AnalysisSpec::new("fit-dup-lbl", "xy-dup-lbl", AnalysisKind::NonlinearRegression(Box::new(nl_dup))).unwrap();
    let res_dup = execute_analysis(&spec_dup, &dup_sheet, &HookContext::default()).unwrap();

    let gof = res_dup.tabs.iter().find(|t| t.id == "nonlinear_gof").expect("gof tab");
    assert!(gof.row_labels.iter().all(|l| !l.contains("()")), "blank label leaked into GOF: {:?}", gof.row_labels);
    assert!(gof.row_labels.iter().any(|l| l.contains("DS1")), "expected DS1 in GOF runs labels: {:?}", gof.row_labels);

    let rtab = res_dup.tabs.iter().find(|t| t.id == "nonlinear_residuals").expect("residuals tab");
    assert!(rtab.row_labels.iter().all(|l| !l.starts_with(" #")), "blank label leaked into Residuals: {:?}", rtab.row_labels);
    assert!(rtab.row_labels.iter().any(|l| l.starts_with("DS1 #")), "expected DS1 #1 in Residuals");

    let itab = res_dup.tabs.iter().find(|t| t.id == "nonlinear_interpolated").expect("interpolated tab");
    assert!(itab.row_labels.iter().any(|l| l.starts_with("DS1 ")), "expected DS1 in Interpolated tab: {:?}", itab.row_labels);

    assert!(res_dup.checklist.iter().all(|c| !c.assumption.contains("()")), "blank label leaked into checklist: {:?}", res_dup.checklist);
}

#[test]
fn weighted_objective_detection_and_cleaned_data_row_counts_handle_small_ss_and_generated_x() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CellCoord, DataSheet, GroupedTable, NonlinearFitSpec, ResultSheet, SequenceProgression, SubcolumnMode,
        TableArchetype, XColumnMode, XyTable,
    };
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use super::aux_tabs::append_cleaned_data_tab_and_analyzable_sheet;
    use super::tabs::nonlinear_uses_weighted_objective;

    // Sub-micromolar explicit weights (rss ~ 1e-18, weighted_ss ~ 4e-18) must report as weighted.
    let mut nl_w = NonlinearFitSpec::new("straight_line");
    nl_w.profile_likelihood_ci = false;
    let mut fit_dummy = crate::solver::fit_nonlinear(
        get_builtin_model("straight_line").unwrap().as_ref(),
        &[DatasetSeries {
            data_set_index: 0,
            label: "A".to_owned(),
            points: (1..=5)
                .map(|i| {
                    let mut p = DataPoint::xy(i as f64, (1.0 + 2.0 * i as f64) * 1e-9 + if i % 2 == 0 { 1e-10 } else { -1e-10 });
                    p.explicit_weight = Some(4.0);
                    p
                })
                .collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }],
        &HookContext::default(),
        &crate::solver::SolverConfig { compute_profile_ci: false, compute_bands: false, curve_overlay_segments: 0, ..Default::default() },
    )
    .unwrap();
    assert!(fit_dummy.rss < 1e-15 && fit_dummy.weighted_ss > fit_dummy.rss);
    assert!(nonlinear_uses_weighted_objective(&fit_dummy, &nl_w));
    fit_dummy.weighted_ss = fit_dummy.rss;
    assert!(!nonlinear_uses_weighted_objective(&fit_dummy, &nl_w));

    // GeneratedSequence Xy table (x_cells empty) and Grouped table with empty row_titles
    // must still populate all `row_count()` rows in the `cleaned_data` tab.
    let mut xy_gen = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    xy_gen.x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: 2.0, progression: SequenceProgression::Arithmetic };
    let mut sheet_gen = DataSheet::new("xy-genx", "GenX", TableArchetype::Xy(xy_gen)).unwrap();
    for r in 0..5 {
        sheet_gen.set_cell(CellCoord::new(r, 0, 0), Cell::number((r + 1) as f64 * 10.0)).unwrap();
    }
    if let TableArchetype::Xy(xy) = &mut sheet_gen.archetype {
        xy.x_cells.clear();
    }
    let spec_xy = AnalysisSpec::new("res-genx-xy", "xy-genx", AnalysisKind::NonlinearRegression(Box::new(nl_w.clone()))).unwrap();
    let mut rs_xy = ResultSheet::new(spec_xy).unwrap();
    append_cleaned_data_tab_and_analyzable_sheet(&mut rs_xy, &sheet_gen, &[]);
    let cleaned_xy = rs_xy.tabs.iter().find(|t| t.id == "cleaned_data").expect("cleaned_data tab");
    assert_eq!(cleaned_xy.rows.len(), 5, "GeneratedSequence Xy cleaned_data must have all 5 rows");

    let grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 1, 4).unwrap();
    let mut sheet_grp = DataSheet::new("grp-notitles", "NoTitles", TableArchetype::Grouped(grp)).unwrap();
    for r in 0..4 {
        sheet_grp.set_cell(CellCoord::new(r, 0, 0), Cell::number((r + 1) as f64)).unwrap();
    }
    if let TableArchetype::Grouped(g) = &mut sheet_grp.archetype {
        g.row_titles.clear();
    }
    let spec_grp = AnalysisSpec::new("res-notitles-grp", "grp-notitles", AnalysisKind::NonlinearRegression(Box::new(nl_w))).unwrap();
    let mut rs_grp = ResultSheet::new(spec_grp).unwrap();
    append_cleaned_data_tab_and_analyzable_sheet(&mut rs_grp, &sheet_grp, &[]);
    let cleaned_grp = rs_grp.tabs.iter().find(|t| t.id == "cleaned_data").expect("cleaned_data tab");
    assert_eq!(cleaned_grp.title, "Cleaned Data");
    assert_eq!(cleaned_grp.rows.len(), 4, "Grouped table with empty row_titles must have all 4 rows");
}

#[test]
fn result_tab_titles_follow_title_case_i6_2() {
    // 1. Nonlinear 4PL emits Title Case parameter, derived, goodness-of-fit, and AUC tabs.
    let xy_nl = build_4pl_sheet_with_unknowns(None);
    let nl_res = execute_analysis(&make_4pl_spec("res-tc-nl", true), &xy_nl, &HookContext::default()).unwrap();
    fn tab_title<'a>(rs: &'a curvebook_doc::ResultSheet, id: &str) -> Option<&'a str> {
        rs.tabs.iter().find(|t| t.id == id).map(|t| t.title.as_str())
    }
    assert_eq!(tab_title(&nl_res, "nonlinear_parameters"), Some("Best-Fit Values & Confidence Intervals"));
    assert_eq!(tab_title(&nl_res, "nonlinear_derived"), Some("Derived Values & Confidence Intervals"));
    assert_eq!(tab_title(&nl_res, "nonlinear_gof"), Some("Goodness of Fit"));
    assert_eq!(tab_title(&nl_res, "nonlinear_interpolated"), Some("Interpolated Unknowns"));

    // 2. Simple linear & Deming (Model II) regression emit Title Case summary and interpolated tabs.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for (r, (x, y)) in [(1.0, 2.1), (2.0, 4.0), (3.0, 6.2), (4.0, 7.9), (5.0, 10.1)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    xy.data_sets[0].cells[5][0] = Cell::number(5.0);
    let sheet = DataSheet::new("xy-lin-tc", "Lin", TableArchetype::Xy(xy)).unwrap();
    let lin_spec = AnalysisSpec::new(
        "res-tc-lin",
        "xy-lin-tc",
        AnalysisKind::LinearRegression(LinearRegressionSpec { interpolate_unknowns: true, ..Default::default() }),
    )
    .unwrap();
    let lin_res = execute_analysis(&lin_spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(tab_title(&lin_res, "linear_summary"), Some("Best-Fit Values"));
    assert_eq!(tab_title(&lin_res, "linear_interpolated"), Some("Interpolated Unknowns"));

    let dem_spec = AnalysisSpec::new(
        "res-tc-dem",
        "xy-lin-tc",
        AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii: true, ..Default::default() }),
    )
    .unwrap();
    let dem_res = execute_analysis(&dem_spec, &sheet, &HookContext::default()).unwrap();
    assert_eq!(tab_title(&dem_res, "deming_summary"), Some("Deming (Model II) Linear Regression"));
}

/// A flat response leaves R squared blank with its reason in linear and nonlinear fits alike.
#[test]
fn constant_response_leaves_r_squared_blank_and_says_why() {
    let mut sheet = DataSheet::new("xy", "Flat", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 6).unwrap())).unwrap();
    for row in 0..6 {
        sheet.set_x_or_time_cell(row, 0, Cell::number((row + 1) as f64)).unwrap();
        sheet.set_cell(CellCoord::new(row, 0, 0), Cell::number(0.1)).unwrap();
    }
    for kind in [
        AnalysisKind::LinearRegression(LinearRegressionSpec::default()),
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line"))),
    ] {
        let result = execute_analysis(&AnalysisSpec::new("fit", "xy", kind).unwrap(), &sheet, &HookContext::default()).unwrap();
        assert_eq!(result.lookup_scalar("R2", Some(0)).or(result.lookup_scalar("R2", None)), None);
        let tab = result.tabs.iter().find(|t| t.row_labels.iter().any(|l| l == "R squared")).unwrap();
        let row = tab.row_labels.iter().position(|l| l == "R squared").unwrap();
        assert_eq!(tab.rows[row][0], ResultCell::Empty);
        assert!(tab.footnotes.iter().any(|n| n == super::UNDEFINED_R_SQUARED_NOTE), "{:?}", tab.footnotes);
    }
}

#[test]
fn nonlinear_ci_header_identifiability_path_and_constraint_disclosure() {
    // Clean 9-point 4PL curve whose unconstrained Bottom ~ 3.56, Top ~ 98.4, LogEC50 ~ -8.0, HillSlope ~ 1.03.
    let pairs = [(-11.0, 3.4), (-10.0, 4.1), (-9.0, 12.1), (-8.5, 26.8), (-8.0, 50.8), (-7.5, 75.2), (-7.0, 89.6), (-6.0, 97.1), (-5.0, 98.4)];
    let xy = XyTable::new(SubcolumnMode::Single, 1, pairs.len()).unwrap();
    let mut sheet = DataSheet::new("xy-4pl-disc", "XY", TableArchetype::Xy(xy)).unwrap();
    for (r, (x, y)) in pairs.into_iter().enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(y)).unwrap();
    }

    // 1. Routine unconstrained 4PL at 95% and 90% confidence levels.
    for (pct, expected_hdr) in [(95.0, "95% Confidence Interval"), (90.0, "90% Confidence Interval")] {
        let mut spec = AnalysisSpec::new(
            "res-routine",
            "xy-4pl-disc",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .unwrap();
        spec.confidence_level = ConfidenceLevel::from_percent(pct).unwrap();
        let res = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
        let ptab = res.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
        assert!(ptab.column_headers.iter().any(|h| h == expected_hdr), "expected `{expected_hdr}` in {:?}", ptab.column_headers);
        assert!(
            ptab.footnotes.iter().any(|f| f.contains("Output \u{203a} Advanced in Parameters")),
            "SE footnote must cite Output › Advanced: {:?}",
            ptab.footnotes
        );
        assert!(
            ptab.footnotes.iter().all(|f| !f.contains("Active constraints:")),
            "routine unconstrained fit must not emit active-constraint footnote: {:?}",
            ptab.footnotes
        );
        let ident = res.checklist.iter().find(|c| c.assumption == "Parameter identifiability").unwrap();
        assert!(
            ident.explanation.contains("Output \u{203a} Advanced in Parameters") && !ident.explanation.contains("Diagnostics \u{203a}"),
            "identifiability card must cite Output › Advanced, got: {}",
            ident.explanation
        );
        assert!(res.checklist.iter().all(|c| c.assumption != "Constraint boundary reached" && c.assumption != "Active parameter constraints"));
    }

    // 2. Specialist constrained 4PL hitting lower bound Bottom >= 5.
    let mut nl_hit = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_hit.parameter_rules.push(ParameterRule {
        name: String::from("Bottom"),
        scope: ParameterScope::Local,
        initial_override: None,
        lower_bound: Some(5.0),
        upper_bound: None,
    });
    let hit_spec = AnalysisSpec::new("res-hit", "xy-4pl-disc", AnalysisKind::NonlinearRegression(Box::new(nl_hit))).unwrap();
    let hit_res = execute_analysis(&hit_spec, &sheet, &HookContext::default()).unwrap();
    let hit_ptab = hit_res.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
    assert!(
        hit_ptab.footnotes.iter().any(|f| f.contains("Active constraints: Bottom >= 5") && f.contains("Boundary reached: Bottom (at lower bound)")),
        "constrained boundary-hit footnote must disclose Bottom >= 5 and boundary hit: {:?}",
        hit_ptab.footnotes
    );
    let boundary_card = hit_res.checklist.iter().find(|c| c.assumption == "Constraint boundary reached").expect("boundary-hit checklist card");
    assert_eq!(boundary_card.status, curvebook_doc::ChecklistStatus::Warn);
    assert_eq!(boundary_card.diagnostic_metric.as_deref(), Some("Bottom"));
    assert!(boundary_card.explanation.contains("Bottom >= 5"));

    // 3. Interior constrained 4PL (Bottom >= 0, does not hit bound).
    let mut nl_int = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_int.parameter_rules.push(ParameterRule {
        name: String::from("Bottom"),
        scope: ParameterScope::Local,
        initial_override: None,
        lower_bound: Some(0.0),
        upper_bound: None,
    });
    let int_spec = AnalysisSpec::new("res-int", "xy-4pl-disc", AnalysisKind::NonlinearRegression(Box::new(nl_int))).unwrap();
    let int_res = execute_analysis(&int_spec, &sheet, &HookContext::default()).unwrap();
    let int_ptab = int_res.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
    assert!(int_ptab.footnotes.iter().any(|f| f.contains("Active constraints: Bottom >= 0") && !f.contains("Boundary reached:")));
    assert!(int_res.checklist.iter().any(|c| c.assumption == "Active parameter constraints" && c.status == curvebook_doc::ChecklistStatus::Info));
    assert!(int_res.checklist.iter().all(|c| c.assumption != "Constraint boundary reached"));
}

#[test]
fn nonlinear_parameter_footnotes_split_key_metrics_from_se_omission_note() {
    let std_xs = [-9.0, -8.0, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let xy = XyTable::new(SubcolumnMode::Single, 1, std_xs.len()).unwrap();
    let mut sheet = DataSheet::new("dose-4pl", "4PL Standard Curve", TableArchetype::Xy(xy)).unwrap();
    for (r, &lx) in std_xs.iter().enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(lx)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(hill_4pl(lx, 5.0, 100.0, -6.0, 1.15))).unwrap();
    }

    // 1. Default profile-likelihood CI without explicit SE column emits two scannable footnotes.
    let spec_profile = make_4pl_spec("fit-fn-profile", false);
    let res_profile = execute_analysis(&spec_profile, &sheet, &HookContext::default()).unwrap();
    let ptab = res_profile.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
    assert_eq!(ptab.footnotes.len(), 3, "expected metrics + SE omission + exact-fit precision footnotes: {:?}", ptab.footnotes);

    let metrics_line = &ptab.footnotes[0];
    let expected_order = ["Status: ", "R\u{00b2} = ", "DF = ", "Sy.x = ", "RSS = ", "Iterations = "];
    let positions: Vec<usize> = expected_order
        .iter()
        .map(|tok| metrics_line.find(tok).unwrap_or_else(|| panic!("missing `{tok}` in metrics footnote: {metrics_line}")))
        .collect();
    assert!(positions.windows(2).all(|w| w[0] < w[1]), "key metrics must appear in scannable order: {metrics_line}");
    assert!(metrics_line.contains(" \u{00b7} "), "metrics footnote must use middle-dot separators: {metrics_line}");
    assert!(!metrics_line.contains("Asymptotic SEs omitted"), "SE explanation must be a separate footnote: {metrics_line}");

    assert_eq!(
        ptab.footnotes[1],
        "Asymptotic SEs omitted under profile-likelihood CIs (enable \"Show Std. Error column\" under Output \u{203a} Advanced in Parameters or switch to Wald CIs to display)."
    );

    assert!(
        ptab.footnotes[2].starts_with("Fit precision classification: A: exact zero-residual fit (df > 0)"),
        "expected exact-fit precision footnote, got: {:?}",
        ptab.footnotes[2]
    );

    // 2. Wald CIs (or explicit show_standard_errors) omit the SE-omission footnote while retaining exact-fit precision note.
    let mut nl_wald = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_wald.profile_likelihood_ci = false;
    let spec_wald = AnalysisSpec::new("fit-fn-wald", "dose-4pl", AnalysisKind::NonlinearRegression(Box::new(nl_wald))).unwrap();
    let res_wald = execute_analysis(&spec_wald, &sheet, &HookContext::default()).unwrap();
    let wtab = res_wald.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
    assert_eq!(wtab.footnotes.len(), 2, "Wald CI fit must omit SE-omission footnote while keeping exact-fit note: {:?}", wtab.footnotes);
    assert!(wtab.footnotes[1].starts_with("Fit precision classification: A: exact zero-residual fit (df > 0)"));
}
