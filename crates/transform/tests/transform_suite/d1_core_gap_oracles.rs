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
