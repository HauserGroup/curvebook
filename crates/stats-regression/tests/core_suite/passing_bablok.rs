//! Passing–Bablok nonparametric method-comparison regression oracle and invariance tests.
//!
//! Reference provenance (clean-room Decision D1):
//! - Passing, H., & Bablok, W. (1983), *Journal of Clinical Chemistry and Clinical Biochemistry*, 21(11), 709–720.
//! - Passing, H., & Bablok, W. (1984), *Journal of Clinical Chemistry and Clinical Biochemistry*, 22(6), 431–445, Table 1.
//! - Dufey, F. (2020), *International Journal of Biostatistics*, 16(2), 20190157, Table 1.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{AnalysisKind, Cell, ColumnDesignHint, PassingBablokSpec, ResultTabKind, VariableRole};
use curvebook_math::ConfidenceLevel;
use curvebook_math::rng::DeterministicRng;
use curvebook_stats_regression::regression::{passing_bablok_regression, run_passing_bablok_analysis};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

use crate::common::{col_sheet_hint, mv_cells_sheet, run_kind, scalar as scalar_by_key, tab_by_kind, xy_multi_sheet};

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/stats/tests/oracles/barnard_pb_mi.json", include_str!("../../../stats/tests/oracles/barnard_pb_mi.json")).unwrap()
}

#[test]
fn passing_bablok_oracle_benchmark_and_collinear_baseline() {
    let oracles = load_oracles();
    let c = oracles.case("passing_bablok_16pt_benchmark").unwrap();
    let xs = c.input_f64_vec(&oracles.file, "xs").unwrap();
    let ys = c.input_f64_vec(&oracles.file, "ys").unwrap();
    let pb = passing_bablok_regression(&xs, &ys, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!((pb.n, pb.valid_slopes, pb.k_offset), (16, 120, 0));
    oracles.assert_case(
        "passing_bablok_16pt_benchmark",
        &[
            ("slope", pb.slope.into()),
            ("slope_ci_lo", pb.slope_ci.0.into()),
            ("slope_ci_hi", pb.slope_ci.1.into()),
            ("intercept", pb.intercept.into()),
            ("intercept_ci_lo", pb.intercept_ci.0.into()),
            ("intercept_ci_hi", pb.intercept_ci.1.into()),
            ("cusum_h", pb.cusum_h.into()),
            ("cusum_p", pb.cusum_p_value.into()),
        ],
    );
    assert_approx_eq(pb.cusum_statistic, 1.0 / 14.0_f64.sqrt(), 1e-12, 1e-12, "PB16 CUSUM statistic H / sqrt(L + l)");
    assert!(pb.linearity_passed);

    let x_exact = [1.0, 2.0, 3.0, 5.0, 8.0, 11.0];
    let y_exact: Vec<f64> = x_exact.iter().map(|&x| 2.5 * x - 3.0).collect();
    let pb_exact = passing_bablok_regression(&x_exact, &y_exact, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx_eq(pb_exact.slope, 2.5, 1e-12, 1e-12, "exact line slope");
    assert_approx_eq(pb_exact.intercept, -3.0, 1e-12, 1e-12, "exact line intercept");
    assert_approx_eq(pb_exact.cusum_h, 0.0, 1e-12, 1e-12, "exact line CUSUM H");
    assert_approx_eq(pb_exact.cusum_p_value, 1.0, 1e-12, 1e-12, "exact line CUSUM P");
}

#[test]
fn passing_bablok_k_offset_symmetry_permutation_and_nonlinear_cusum() {
    let oracles = load_oracles();
    let conf = ConfidenceLevel::DEFAULT_95;
    let pb = passing_bablok_regression(&[1.0, 2.0, 2.0, 4.0, 4.0, 5.0, 6.0, 8.0], &[14.0, 8.0, 8.0, 5.0, 11.0, 7.0, 1.0, 4.0], conf).unwrap();
    assert!(pb.k_offset > 0 && pb.valid_slopes < 28 && pb.slope.is_finite() && pb.intercept.is_finite());

    let ax = [1.2, 2.5, 3.8, 5.1, 6.9, 8.4, 10.2, 12.7, 15.0, 18.3];
    let ay = [2.9, 4.8, 7.1, 8.9, 11.7, 13.8, 16.5, 20.1, 23.4, 28.6];
    let (pb_xy, pb_yx) = (passing_bablok_regression(&ax, &ay, conf).unwrap(), passing_bablok_regression(&ay, &ax, conf).unwrap());
    assert_approx_eq(pb_yx.slope, 1.0 / pb_xy.slope, 1e-11, 1e-11, "Passing-Bablok X<->Y inverse slope");
    assert_approx_eq(pb_yx.intercept, -pb_xy.intercept / pb_xy.slope, 1e-10, 1e-10, "Passing-Bablok X<->Y inverse intercept");

    let perm = [7, 2, 9, 0, 5, 1, 8, 3, 6, 4];
    let (px, py): (Vec<f64>, Vec<f64>) = perm.iter().map(|&i| (ax[i], ay[i])).unzip();
    let pb_perm = passing_bablok_regression(&px, &py, conf).unwrap();
    assert_approx_eq(pb_perm.slope, pb_xy.slope, 1e-12, 1e-12, "row permutation slope invariance");
    assert_approx_eq(pb_perm.intercept, pb_xy.intercept, 1e-12, 1e-12, "row permutation intercept invariance");
    assert_approx_eq(pb_perm.cusum_p_value, pb_xy.cusum_p_value, 1e-12, 1e-12, "row permutation CUSUM invariance");

    let qx: Vec<f64> = (1..=36).map(f64::from).collect();
    let qy: Vec<f64> = qx.iter().map(|&x| 0.25 * x * x + 0.5 * x + 1.0).collect();
    let pb_quad = passing_bablok_regression(&qx, &qy, conf).unwrap();
    assert_approx_eq(pb_quad.cusum_statistic, 9.0 / 36.0_f64.sqrt(), 1e-9, 1e-9, "quadratic CUSUM statistic H / sqrt(L + l)");
    assert!(pb_quad.cusum_p_value < 0.05 && !pb_quad.linearity_passed);

    let kc = oracles.case("passing_bablok_kpos_and_quadratic_cusum").unwrap();
    let pb_kpos =
        passing_bablok_regression(&kc.input_f64_vec(&oracles.file, "xs").unwrap(), &kc.input_f64_vec(&oracles.file, "ys").unwrap(), conf).unwrap();
    assert_eq!((pb_kpos.n, pb_kpos.valid_slopes, pb_kpos.k_offset), (10, 45, 1));
    oracles.assert_case(
        "passing_bablok_kpos_and_quadratic_cusum",
        &[
            ("quad_cusum_h", pb_quad.cusum_h.into()),
            ("quad_cusum_p", pb_quad.cusum_p_value.into()),
            ("kpos_slope", pb_kpos.slope.into()),
            ("kpos_slope_ci_lo", pb_kpos.slope_ci.0.into()),
            ("kpos_slope_ci_hi", pb_kpos.slope_ci.1.into()),
            ("kpos_intercept", pb_kpos.intercept.into()),
            ("kpos_intercept_ci_lo", pb_kpos.intercept_ci.0.into()),
            ("kpos_intercept_ci_hi", pb_kpos.intercept_ci.1.into()),
            ("kpos_cusum_h", pb_kpos.cusum_h.into()),
            ("kpos_cusum_p", pb_kpos.cusum_p_value.into()),
        ],
    );

    assert!(passing_bablok_regression(&[1.0, 2.0], &[3.0, 4.0], conf).is_err());
    assert!(passing_bablok_regression(&[1.0, 2.0, 3.0], &[1.0, f64::NAN, 3.0], conf).is_err());
}

/// Slope, intercept, and CUSUM linearity test against independent `scipy` routes: the slope as the
/// root of Kendall's tau between `x + y` and `y - m x` (Dufey 2020, Table 1) and the CUSUM as a
/// scaled two-sample Kolmogorov-Smirnov test (Passing & Bablok 1983, pp. 719-720).
#[test]
fn passing_bablok_regression_matches_scipy_kendall_root_and_ks_cusum() {
    let oracles = load_oracles();
    let tool_cases: Vec<_> = oracles.cases.iter().filter(|c| c.id.starts_with("passing_bablok_tau_")).collect();
    assert_eq!(tool_cases.len(), 8, "every Passing-Bablok tool case is exercised");
    for case in tool_cases {
        let xs = case.input_f64_vec(&oracles.file, "xs").unwrap();
        let ys = case.input_f64_vec(&oracles.file, "ys").unwrap();
        let pb = passing_bablok_regression(&xs, &ys, ConfidenceLevel::DEFAULT_95).unwrap();
        oracles.assert_case(
            &case.id,
            &[
                ("slope", pb.slope.into()),
                ("intercept", pb.intercept.into()),
                ("cusum_statistic", pb.cusum_statistic.into()),
                ("cusum_p", pb.cusum_p_value.into()),
            ],
        );
    }
}

/// False-positive rates of the 95% intervals when the methods agree (alpha = 0, beta = 1) under the
/// simulation model of Passing & Bablok (1984, p. 434), equal CVs.
///
/// - Slope: against the published rates in Passing & Bablok (1984), Table 1.
/// - Intercept: no published rate exists for the 1983 interval (the median of `y - b x` at the slope
///   interval's endpoints), and Dufey (2020, Table 2) calibrates a different, derived interval. This is
///   a null-calibration check instead: the interval must not be anti-conservative (rate at most the
///   nominal 0.05 plus three Monte Carlo standard errors, `sqrt(0.05 * 0.95 / 4000)`) and must not
///   collapse towards always covering (rate at least 0.02). Seeded runs give 0.032-0.047.
#[test]
fn passing_bablok_regression_slope_and_intercept_ci_false_positive_rates() {
    let oracles = load_oracles();
    let case_id = "passing_bablok_false_positive_rate_equal_cvs";
    let case = oracles.case(case_id).unwrap();
    let n = usize::try_from(case.input_i64(&oracles.file, "n").unwrap()).unwrap();
    let reps = usize::try_from(case.input_i64(&oracles.file, "replications").unwrap()).unwrap();
    let seed = u64::try_from(case.input_i64(&oracles.file, "seed").unwrap()).unwrap();
    let ranges = case.input_f64_vec(&oracles.file, "range_c").unwrap();
    let cvs = case.input_f64_vec(&oracles.file, "cv_percent").unwrap();
    let intercept_upper = 0.05 + 3.0 * (0.05 * 0.95 / reps as f64).sqrt();
    let mut rng = DeterministicRng::from_seed(seed);
    for (&c, &cv_percent) in ranges.iter().zip(&cvs) {
        let cv = cv_percent / 100.0;
        let lo = 1.0 / c;
        let truth: Vec<f64> = (0..n).map(|i| lo + (1.0 - lo) * i as f64 / (n - 1) as f64).collect();
        let (mut slope_rejections, mut intercept_rejections) = (0usize, 0usize);
        for _ in 0..reps {
            let x: Vec<f64> = truth.iter().map(|&t| t + cv * t * rng.standard_normal()).collect();
            let y: Vec<f64> = truth.iter().map(|&t| t + cv * t * rng.standard_normal()).collect();
            let pb = passing_bablok_regression(&x, &y, ConfidenceLevel::DEFAULT_95).unwrap();
            if !(pb.slope_ci.0 <= 1.0 && 1.0 <= pb.slope_ci.1) {
                slope_rejections += 1;
            }
            if !(pb.intercept_ci.0 <= 0.0 && 0.0 <= pb.intercept_ci.1) {
                intercept_rejections += 1;
            }
        }
        oracles.assert_assertion(case_id, &format!("rate_c{c}_cv{cv_percent}"), slope_rejections as f64 / reps as f64);
        let intercept_rate = intercept_rejections as f64 / reps as f64;
        assert!(
            (0.02..=intercept_upper).contains(&intercept_rate),
            "intercept interval false-positive rate {intercept_rate} outside [0.02, {intercept_upper}] for c = {c}, CV = {cv_percent}%"
        );
    }
}

#[test]
fn passing_bablok_execute_and_run_analysis_across_all_archetypes() {
    let xs = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0];
    let ys = [5.1, 8.9, 13.2, 16.8, 21.0, 25.1, 28.9, 33.0];

    let col_sheet = col_sheet_hint("pb-col", ColumnDesignHint::PairedRepeatedMeasures, &[("RefMethod", &xs), ("NewMethod", &ys)]);
    let pb_spec = PassingBablokSpec { x_column: 0, y_column: 1 };
    let mut pb_analysis = curvebook_doc::AnalysisSpec::new("passing-bablok", col_sheet.id.clone(), AnalysisKind::PassingBablok(pb_spec)).unwrap();
    pb_analysis.confidence_level = ConfidenceLevel::DEFAULT_95;
    let res_exec = run_passing_bablok_analysis(&col_sheet, &pb_analysis, &pb_spec).unwrap();
    assert_approx_eq(scalar_by_key(&res_exec, "Slope"), 2.0, 0.05, 0.05, "Column execute slope");
    assert_approx_eq(scalar_by_key(&res_exec, "Intercept"), 1.0, 0.4, 0.4, "Column execute intercept");
    assert_eq!(tab_by_kind(&res_exec, ResultTabKind::ParametersAndConfidenceIntervals).row_labels.len(), 2);
    assert_eq!(tab_by_kind(&res_exec, ResultTabKind::Residuals).rows.len(), xs.len());
    assert!(!res_exec.fitted_curves.is_empty());

    let xy_sheet = xy_multi_sheet("pb-xy", &xs, &[("Unused", &[999.0; 8]), ("TestY", &ys)]);
    let res_xy = run_kind(&xy_sheet, AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 2 })).unwrap();
    assert_approx_eq(scalar_by_key(&res_xy, "Slope"), 2.0, 0.05, 0.05, "XY col 2 slope");

    let mut id_c: Vec<Cell> = (0..xs.len()).map(|r| Cell::text(format!("S{r}"))).collect();
    let mut x_c: Vec<Cell> = xs.iter().map(|&v| Cell::number(v)).collect();
    let mut y_c: Vec<Cell> = ys.iter().map(|&v| Cell::number(v)).collect();
    id_c.push(Cell::text("OutlierExcluded"));
    x_c.push(Cell::number(100.0));
    y_c.push(Cell::excluded_number(-500.0));
    let mv_sheet = mv_cells_sheet("pb-mv", &[("SampleId", Some(VariableRole::Label), &id_c), ("Ref", None, &x_c), ("Assay", None, &y_c)]);
    let res_mv = run_kind(&mv_sheet, AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 1, y_column: 2 })).unwrap();
    assert_approx_eq(scalar_by_key(&res_mv, "N"), xs.len() as f64, 1e-12, 1e-12, "excluded row skipped");
    assert_approx_eq(scalar_by_key(&res_mv, "Slope"), 2.0, 0.05, 0.05, "MV col 1 vs 2 slope");
}

#[test]
fn passing_bablok_cusum_scale_invariance_generated_seq_accounting_and_checklist_format() {
    use curvebook_doc::{DataSheet, SequenceProgression, SheetId, SubcolumnMode, TableArchetype, XColumnMode, XyTable};

    // Strongly nonlinear quadratic curve at unit scale vs picomolar (1e-12) and 1e-160 scales.
    // Removing `1.0 +` tolerance floors preserves exact CUSUM H, z_H, and P across scales.
    let n = 100_usize;
    let x_unit: Vec<f64> = (1..=n).map(|i| i as f64).collect();
    let y_unit: Vec<f64> = x_unit.iter().map(|&x| x * x).collect();
    let base = passing_bablok_regression(&x_unit, &y_unit, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(!base.linearity_passed && base.cusum_p_value < 1e-4, "unit quadratic must fail CUSUM linearity: p={}", base.cusum_p_value);

    for scale in [1e-12_f64, 1e-160_f64] {
        let xs: Vec<f64> = x_unit.iter().map(|&v| v * scale).collect();
        let ys: Vec<f64> = y_unit.iter().map(|&v| v * scale).collect();
        let scaled = passing_bablok_regression(&xs, &ys, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!(!scaled.linearity_passed, "scale={scale:e} nonlinear data must fail CUSUM linearity");
        assert_approx_eq(scaled.cusum_h, base.cusum_h, 1e-10, 1e-10, "CUSUM H scale invariance");
        assert_approx_eq(scaled.cusum_statistic, base.cusum_statistic, 1e-10, 1e-10, "CUSUM z_H scale invariance");
        assert_approx_eq(scaled.cusum_p_value, base.cusum_p_value, 1e-10, 1e-10, "CUSUM P scale invariance");
    }

    // huge-slope hypot check: y scaled by 1e160 vs unit x has slope ~ 1e160 and stays finite.
    let y_huge: Vec<f64> = y_unit.iter().map(|&v| v * 1e160).collect();
    let huge = passing_bablok_regression(&x_unit, &y_huge, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(huge.cusum_h.is_finite() && huge.cusum_p_value.is_finite() && !huge.linearity_passed);

    // GeneratedSequence excluded X accounting and adaptive checklist formatting.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, n + 1).unwrap();
    xy.x_mode = XColumnMode::GeneratedSequence { start: 1e-12, step: 1e-12, progression: SequenceProgression::Arithmetic };
    for r in 0..n {
        xy.data_sets[0].cells[r][0] = Cell::number(((r + 1) as f64).powi(2) * 1e-12);
    }
    xy.x_cells[n][0].excluded = true;
    xy.data_sets[0].cells[n][0] = Cell::number(1e-9);
    let ds = DataSheet::new(SheetId::new("pb-gen"), "PB Gen", TableArchetype::Xy(xy)).unwrap();
    let res = run_kind(&ds, AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).unwrap();
    let acc = res.observation_accounting.as_ref().expect("accounting");
    assert_eq!(acc.excluded_cells, 1);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.omitted_missing, 0);

    let cusum_item = res.checklist.iter().find(|c| c.assumption.contains("CUSUM")).expect("CUSUM checklist");
    let cusum_metric = cusum_item.diagnostic_metric.as_deref().expect("metric");
    assert!(cusum_metric.contains("P < 0.0001"), "expected 'P < 0.0001', got: {cusum_metric}");
    assert!(!cusum_metric.contains("P = <"), "must never emit 'P = <', got: {cusum_metric}");

    let eq_item = res.checklist.iter().find(|c| c.assumption.contains("Method equivalence")).expect("equivalence checklist");
    let eq_metric = eq_item.diagnostic_metric.as_deref().expect("metric");
    assert!(!eq_metric.contains("intercept = 0.0000"), "small-scale intercept must not collapse to 0.0000: {eq_metric}");
}

#[test]
fn confidence_band_contains_the_fitted_line_and_covers_the_true_line() {
    let mut rng = DeterministicRng::from_seed(645);
    let reps = 200;
    let mut covered = [0_usize; 3];
    for _ in 0..reps {
        let truth: Vec<f64> = (0..50).map(|i| 10.0 + 90.0 * f64::from(i) / 49.0).collect();
        let xs: Vec<f64> = truth.iter().map(|v| v + 3.0 * rng.standard_normal()).collect();
        let ys: Vec<f64> = truth.iter().map(|v| v + 3.0 * rng.standard_normal()).collect();
        let sheet = col_sheet_hint("pb-band", ColumnDesignHint::PairedRepeatedMeasures, &[("X", &xs), ("Y", &ys)]);
        let result = run_kind(&sheet, AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).unwrap();
        let points = &result.fitted_curves[0].points;
        for p in points {
            let (lo, hi) = (p.ci_lower.unwrap(), p.ci_upper.unwrap());
            assert!(lo - 1e-9 <= p.y && p.y <= hi + 1e-9, "fitted {} outside its band {lo}..{hi} at x = {}", p.y, p.x);
        }
        for (slot, at) in covered.iter_mut().zip([30.0, 55.0, 80.0]) {
            let p = points.iter().min_by(|a, b| (a.x - at).abs().total_cmp(&(b.x - at).abs())).unwrap();
            // The true relation is Y = X.
            *slot += usize::from(p.ci_lower.unwrap() <= p.x && p.x <= p.ci_upper.unwrap());
        }
    }
    assert!(covered.iter().all(|&c| c * 100 >= 95 * reps), "95% band covered the true line in {covered:?} of {reps} samples");
}

#[test]
fn passing_bablok_rejects_constant_and_ulp_jitter_x_or_y_symmetrically() {
    use curvebook_stats_regression::StatsError;

    let ramp = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let const_y = [0.1; 8];
    let ulp_vals = [0.3, 0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64];
    let conf = ConfidenceLevel::DEFAULT_95;

    for (xs, ys, label) in [
        (&ramp[..], &const_y[..], "constant Y = 0.1"),
        (&ramp[..], &ulp_vals[..], "1-ULP jitter Y"),
        (&const_y[..], &ramp[..], "constant X = 0.1"),
        (&ulp_vals[..], &ramp[..], "1-ULP jitter X"),
    ] {
        let err = passing_bablok_regression(xs, ys, conf).expect_err(label);
        assert!(matches!(err, StatsError::ZeroVariance { .. }), "{label}: expected ZeroVariance, got {err:?}");
    }
}

#[test]
fn passing_bablok_handles_1e308_range_without_nan_and_omits_exact_linear_zero_width_cis() {
    use curvebook_doc::ResultCell;

    let conf = ConfidenceLevel::DEFAULT_95;

    // 1. Extreme [-1e308, 1e308] spans must never overflow dx = xj - xi into NaN slopes.
    let x_ext = [-1.0e308, -0.5e308, 0.0, 0.5e308, 1.0e308];
    let y_ext = [-0.9e308, -0.52e308, 0.01e308, 0.48e308, 0.95e308];
    let pb_ext = passing_bablok_regression(&x_ext, &y_ext, conf).expect("extreme 1e308 Passing-Bablok must not push NaN slopes");
    assert!(pb_ext.slope.is_finite() && (pb_ext.slope - 0.95).abs() < 0.15, "slope={}", pb_ext.slope);
    assert_eq!(pb_ext.valid_slopes, 10);

    // 2. Exact linear fit omits zero-width CIs, zero-width confidence bands, and false bias claims.
    let x_exact = [1.0, 2.0, 3.0, 5.0, 8.0, 11.0];
    let y_exact: Vec<f64> = x_exact.iter().map(|&x| 2.5 * x - 3.0).collect();
    let pb_ex = passing_bablok_regression(&x_exact, &y_exact, conf).unwrap();
    assert!(pb_ex.slope_ci.0.is_nan() && pb_ex.slope_ci.1.is_nan(), "exact linear slope_ci must be NaN, got {:?}", pb_ex.slope_ci);
    assert!(pb_ex.intercept_ci.0.is_nan() && pb_ex.intercept_ci.1.is_nan(), "exact linear intercept_ci must be NaN, got {:?}", pb_ex.intercept_ci);

    let sh = col_sheet_hint("pb-exact", ColumnDesignHint::PairedRepeatedMeasures, &[("X", &x_exact), ("Y", &y_exact)]);
    let rs = run_kind(&sh, AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).unwrap();
    let params = rs.tabs.iter().find(|t| t.id == "pb-parameters").expect("pb-parameters");
    assert_eq!(params.rows[0][1], ResultCell::Empty, "exact linear slope CI cell must be Empty");
    assert_eq!(params.rows[1][1], ResultCell::Empty, "exact linear intercept CI cell must be Empty");
    assert!(matches!(&params.rows[0][2], ResultCell::Text(t) if !t.contains("excludes")), "row 0 identity check: {:?}", params.rows[0][2]);
    assert!(matches!(&params.rows[1][2], ResultCell::Text(t) if !t.contains("excludes")), "row 1 identity check: {:?}", params.rows[1][2]);
    assert!(
        rs.fitted_curves[0].points.iter().all(|pt| pt.ci_lower.is_none() && pt.ci_upper.is_none()),
        "exact linear Passing-Bablok overlay must omit zero-width confidence bands"
    );
    assert!(
        !rs.checklist.iter().any(|c| c.assumption == "Method equivalence against Y = X" && c.explanation.contains("indicating method bias")),
        "exact linear Passing-Bablok must not claim statistical bias from zero-width CIs"
    );
}
