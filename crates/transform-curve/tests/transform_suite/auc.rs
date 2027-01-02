//! R17.7 / R19.2 Area Under the Curve (AUC) verification suite:
//! partial-window integration, exact Bailer (1988) SE knot weights, `FirstPoint` covariance
//! weight adjustment, sampling-design gating, `n = 1` knot reporting, `1e-12` boundary tolerance,
//! one-sided & unwindowed comparability warnings, clipped peak detection, interior missing/excluded
//! row bridging (Yeh & Kwan 1978), and unavailable row retention in `auc-summary` & `analyzable_data`.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, AucBaseline, Cell, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, ResultCell,
    ResultSheet, ResultStatus, ResultTab, SubcolumnMode, TableArchetype, VariableRole, XyTable,
};
use curvebook_testkit::assert_approx_eq;
use curvebook_transform_curve::curve::{AucWindowOptions, compute_windowed_auc, execute_area_under_curve};
use curvebook_transform_curve::{AucOptions, TransformError, compute_auc, compute_auc_with_se, compute_sheet_auc};

const TOL: f64 = 1e-12;

fn make_xy_single(id: &str, xs: &[f64], series: &[(&str, &[Option<f64>])]) -> Result<DataSheet, curvebook_doc::DocError> {
    let mut xy = XyTable::new(SubcolumnMode::Single, series.len(), xs.len())?;
    for (r, &x) in xs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
    }
    for (c, &(title, ys)) in series.iter().enumerate() {
        xy.data_sets[c].title = title.to_owned();
        for (r, &y_opt) in ys.iter().enumerate() {
            if let Some(y) = y_opt {
                xy.data_sets[c].cells[r][0] = Cell::number(y);
            }
        }
    }
    DataSheet::new(id, id, TableArchetype::Xy(xy))
}

type MeanSdNRow = (f64, f64, f64, f64);

fn make_xy_mean_sd_n(id: &str, series: &[(&str, &[MeanSdNRow])]) -> Result<DataSheet, curvebook_doc::DocError> {
    let rows = series.first().map_or(0, |(_, pts)| pts.len());
    let mut xy = XyTable::new(SubcolumnMode::MeanSdN, series.len(), rows)?;
    for (c, &(title, pts)) in series.iter().enumerate() {
        xy.data_sets[c].title = title.to_owned();
        for (r, &(x, mean, sd, n)) in pts.iter().enumerate() {
            if c == 0 {
                xy.set_x_cell(r, Cell::number(x))?;
            }
            xy.data_sets[c].cells[r] = vec![Cell::number(mean), Cell::number(sd), Cell::number(n)];
        }
    }
    DataSheet::new(id, id, TableArchetype::Xy(xy))
}

pub(crate) fn auc_spec(source_id: &str, spec: AreaUnderCurveSpec) -> Result<AnalysisSpec, curvebook_doc::DocError> {
    AnalysisSpec::new("auc-1", source_id, AnalysisKind::AreaUnderCurve(spec))
}

fn run_auc(sheet: &DataSheet, spec: AreaUnderCurveSpec) -> ResultSheet {
    execute_area_under_curve(sheet, &auc_spec(sheet.id.as_str(), spec.clone()).unwrap(), &spec).unwrap()
}

fn win_opts(baseline: AucBaseline, x_min: Option<f64>, x_max: Option<f64>) -> AucWindowOptions {
    AucWindowOptions { baseline, x_min, x_max, compute_bailer_se: true, min_peak_height: 0.0, min_area_fraction: 0.0 }
}

fn eq_tol(got: f64, exp: f64, label: &str) {
    assert_approx_eq(got, exp, TOL, 0.0, label);
}

fn assert_weights(got: &[(f64, f64)], exp: &[f64], label: &str) {
    assert_eq!(got.len(), exp.len());
    for ((_, g), &e) in got.iter().zip(exp) {
        eq_tol(*g, e, label);
    }
}

fn tab<'a>(res: &'a ResultSheet, id: &str) -> &'a ResultTab {
    res.tabs.iter().find(|t| t.id == id).unwrap()
}

fn cell_number(cell: &ResultCell) -> Option<f64> {
    match cell {
        ResultCell::Number { value, .. } => Some(*value),
        _ => None,
    }
}

fn cell_text(cell: &ResultCell) -> Option<&str> {
    match cell {
        ResultCell::Text(s) => Some(s.as_str()),
        _ => None,
    }
}

#[test]
fn unit_width_constant_curve_knot_weights_sum_to_one() {
    // Multi-segment non-uniform constant curve clipped to unit width [0.2, 1.2].
    let pts = [(0.0, 7.0, Some(0.5)), (0.3, 7.0, Some(0.4)), (0.9, 7.0, Some(0.3)), (1.5, 7.0, Some(0.2))];
    let res = compute_windowed_auc(&pts, &win_opts(AucBaseline::Fixed { value: 0.0 }, Some(0.2), Some(1.2))).unwrap();
    eq_tol(res.span, 1.0, "unit span");
    eq_tol(res.knot_weights.iter().map(|&(_, w)| w).sum(), 1.0, "multi-segment unit-width weight sum must equal 1.0");
    eq_tol(res.auc.net_area, 7.0, "constant curve area on unit window");

    // Exact analytic weights:
    // seg [0.0, 0.3] clipped [0.2, 0.3]: L=0.1, t_a=2/3, t_b=1, m=5/6 => w0=1/60, w1+=5/60
    // seg [0.3, 0.9] clipped [0.3, 0.9]: L=0.6, m=1/2 => w1+=0.3, w2+=0.3
    // seg [0.9, 1.5] clipped [0.9, 1.2]: L=0.3, t_a=0, t_b=1/2, m=1/4 => w2+=0.225, w3=0.075
    let expected_w = [1.0 / 60.0, 5.0 / 60.0 + 0.3, 0.3 + 0.225, 0.075];
    assert_weights(&res.knot_weights, &expected_w, "exact clipped knot weight");
    let exp_se = expected_w.iter().zip([0.5_f64, 0.4, 0.3, 0.2]).map(|(w, s)| (w * s).powi(2)).sum::<f64>().sqrt();
    eq_tol(res.auc.standard_error.unwrap(), exp_se, "unit-width Bailer SE");

    // Single-segment constant curve clipped strictly inside [0, 10] -> [3, 4].
    let single_seg = [(0.0, 5.0, Some(0.4)), (10.0, 5.0, Some(0.6))];
    let res_single = compute_windowed_auc(&single_seg, &win_opts(AucBaseline::Fixed { value: 0.0 }, Some(3.0), Some(4.0))).unwrap();
    eq_tol(res_single.knot_weights.iter().map(|&(_, w)| w).sum(), 1.0, "single-segment unit-width weight sum must equal 1.0");
    assert_weights(&res_single.knot_weights, &[0.65, 0.35], "single-segment knot weight");
    eq_tol(res_single.auc.net_area, 5.0, "single-segment constant area");
    let exp_single_se = (0.65_f64 * 0.4).hypot(0.35_f64 * 0.6);
    eq_tol(res_single.auc.standard_error.unwrap(), exp_single_se, "single-segment Bailer SE");
}

#[test]
fn partial_auc_and_bailer_se_match_exact_rational_oracle() {
    // Non-uniform knots with interior interpolated bounds [1.0, 10.5] and Fixed baseline 2.0.
    // Cross-checked via exact rational arithmetic (Python fractions.Fraction).
    let pts = [(0.0, 1.0, Some(0.2)), (2.0, 7.0, Some(0.3)), (5.0, -2.0, Some(0.4)), (9.0, 6.0, Some(0.25)), (12.0, 2.0, Some(0.5))];
    let res = compute_windowed_auc(&pts, &win_opts(AucBaseline::Fixed { value: 2.0 }, Some(1.0), Some(10.5))).unwrap();
    assert_eq!(res.n_points, 5);
    for (got, exp, lbl) in [
        (res.start_x, 1.0, "start_x"),
        (res.end_x, 10.5, "end_x"),
        (res.span, 9.5, "span"),
        (res.resolved_baseline, 2.0, "fixed baseline"),
        (res.auc.positive_area, 97.0 / 6.0, "positive area"),
        (res.auc.negative_area, 20.0 / 3.0, "negative area"),
        (res.auc.net_area, 9.5, "net area"),
        (res.auc.total_area, 137.0 / 6.0, "total area"),
    ] {
        eq_tol(got, exp, lbl);
    }
    assert_weights(&res.knot_weights, &[0.25, 2.25, 3.5, 25.0 / 8.0, 3.0 / 8.0], "partial-AUC knot weight");
    let expected_se = (78_429.0_f64 / 25_600.0).sqrt();
    eq_tol(res.auc.standard_error.unwrap(), expected_se, "partial-AUC Bailer SE");

    // End-to-end execution through execute_analysis_transform on a MeanSdN XyTable (N = 4 => SD = 2 * SE).
    let mean_sd_n_rows: Vec<(f64, f64, f64, f64)> = pts.iter().map(|&(x, y, se)| (x, y, se.unwrap() * 2.0, 4.0)).collect();
    let sheet = make_xy_mean_sd_n("kinetic-sd", &[("Well A01", &mean_sd_n_rows)]).unwrap();
    let spec = AreaUnderCurveSpec {
        baseline: AucBaseline::Fixed { value: 2.0 },
        x_min: Some(1.0),
        x_max: Some(10.5),
        replicate_mode: curvebook_doc::AucReplicateMode::IndependentCohortsBailer,
        ..AreaUnderCurveSpec::default()
    };
    let analysis = auc_spec("kinetic-sd", spec.clone()).unwrap();
    let result = execute_area_under_curve(&sheet, &analysis, &spec).unwrap();
    result.validate().unwrap();
    assert_eq!(result.status, ResultStatus::UpToDate);
    for (name, exp) in
        [("PositiveArea", 97.0 / 6.0), ("NegativeArea", 20.0 / 3.0), ("NetArea", 9.5), ("TotalArea", 137.0 / 6.0), ("NetAreaSe", expected_se)]
    {
        eq_tol(result.lookup_scalar(name, Some(0)).unwrap(), exp, name);
    }

    let summary = tab(&result, "auc-summary");
    assert_eq!(
        summary.column_headers,
        vec![
            "Start X",
            "End X",
            "Span",
            "N Points",
            "Baseline",
            "Positive Area",
            "Negative Area",
            "Net Area",
            "Total Area",
            "Net Area SE (Bailer, indep.)",
            "Peak Count",
            "Peak X",
            "Peak Y",
            "Status",
        ]
    );
    assert_eq!(summary.row_labels, vec!["Well A01"]);
    eq_tol(cell_number(&summary.rows[0][7]).unwrap(), 9.5, "summary Net Area");
    eq_tol(cell_number(&summary.rows[0][9]).unwrap(), expected_se, "summary Net Area SE");
    assert_eq!(cell_text(&summary.rows[0][13]), Some("OK"));

    let TableArchetype::MultipleVariables(mv) = &result.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected MultipleVariables analyzable_data");
    };
    let col_titles: Vec<&str> = mv.variables.iter().map(|v| v.title.as_str()).collect();
    assert_eq!(
        col_titles,
        vec!["Series", "Start X", "End X", "Span", "N Points", "Baseline", "Positive Area", "Negative Area", "Net Area", "Total Area", "Net Area SE"]
    );
    assert_eq!(mv.variables[0].role, VariableRole::Label);
    assert_eq!(mv.variables[0].cells[0].active_text(), Some("Well A01"));
    eq_tol(mv.variables[8].cells[0].active_number().unwrap(), 9.5, "analyzable Net Area");
    eq_tol(mv.variables[10].cells[0].active_number().unwrap(), expected_se, "analyzable Net Area SE");
}

#[test]
fn first_point_baseline_weights_sum_to_zero_and_match_exact_se_oracle() {
    // Interpolated window start x_min = 1.0 shares knots (0, 2) with the integral!
    let pts = [(0.0, 1.0, Some(0.2)), (2.0, 7.0, Some(0.3)), (5.0, -2.0, Some(0.4)), (9.0, 6.0, Some(0.25)), (12.0, 2.0, Some(0.5))];
    let res = compute_windowed_auc(&pts, &win_opts(AucBaseline::FirstPoint, Some(1.0), Some(10.5))).unwrap();
    eq_tol(res.resolved_baseline, 4.0, "interpolated FirstPoint baseline y(1.0)");
    eq_tol(res.knot_weights.iter().map(|&(_, w)| w).sum(), 0.0, "FirstPoint adjusted weights must sum to 0");
    assert_weights(&res.knot_weights, &[-4.5, -2.5, 3.5, 25.0 / 8.0, 3.0 / 8.0], "FirstPoint adjusted knot weight");

    let linear_functional_net: f64 = res.knot_weights.iter().zip(pts.iter()).map(|(&(_, w), &(_, y, _))| w * y).sum();
    for (got, exp, lbl) in [
        (res.auc.net_area, -9.5, "FirstPoint net area"),
        (linear_functional_net, res.auc.net_area, "FirstPoint linear functional identity"),
        (res.auc.positive_area, 5.5, "FirstPoint positive area"),
        (res.auc.negative_area, 15.0, "FirstPoint negative area"),
        (res.auc.total_area, 20.5, "FirstPoint total area"),
        (res.auc.standard_error.unwrap(), (101_837.0_f64 / 25_600.0).sqrt(), "FirstPoint Bailer SE"),
    ] {
        eq_tol(got, exp, lbl);
    }

    // Exact-knot start x_min = 2.0, x_max = 9.0: knot 0 (x=0) and knot 4 (x=12) must not contribute.
    let res_exact = compute_windowed_auc(&pts, &win_opts(AucBaseline::FirstPoint, Some(2.0), Some(9.0))).unwrap();
    assert_eq!(res_exact.n_points, 3);
    eq_tol(res_exact.resolved_baseline, 7.0, "exact knot FirstPoint baseline");
    eq_tol(res_exact.knot_weights.iter().map(|&(_, w)| w).sum(), 0.0, "exact-knot FirstPoint weight sum == 0");
    // Unadjusted weights on [2, 5, 9]: [1.5, 3.5, 2.0]; subtract span=7 from knot at x=2 => [-5.5, 3.5, 2.0].
    assert_weights(&res_exact.knot_weights, &[-5.5, 3.5, 2.0], "exact-knot FirstPoint weight");
    let exp_exact_se = ((-5.5_f64 * 0.3).powi(2) + (3.5_f64 * 0.4).powi(2) + (2.0_f64 * 0.25).powi(2)).sqrt();
    eq_tol(res_exact.auc.standard_error.unwrap(), exp_exact_se, "exact-knot FirstPoint SE");
}

#[test]
fn sampling_design_gating_and_n_equals_one_knot_diagnostics() {
    // 2 series with 3 replicates per row; Series B loses 2 replicates at X = 4.0 (n = 1).
    let xs = [0.0, 2.0, 4.0, 6.0];
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, xs.len()).unwrap();
    xy.data_sets[0].title = String::from("Series A");
    xy.data_sets[1].title = String::from("Series B");
    for (r, &x) in xs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        let base = (r as f64 + 1.0) * 2.0;
        let trio = vec![Cell::number(base - 0.5), Cell::number(base), Cell::number(base + 0.5)];
        xy.data_sets[0].cells[r] = trio.clone();
        xy.data_sets[1].cells[r] = if r == 2 { vec![Cell::number(base), Cell::empty(), Cell::excluded_number(base + 10.0)] } else { trio };
    }
    let sheet = DataSheet::new("rep-sheet", "Replicates", TableArchetype::Xy(xy)).unwrap();

    // 1. Default RowMeanOnly suppresses NetAreaSe for all series + emits Info note.
    let spec_dep = AreaUnderCurveSpec::default();
    assert_eq!(spec_dep.replicate_mode, curvebook_doc::AucReplicateMode::RowMeanOnly);
    let res_dep = run_auc(&sheet, spec_dep);
    res_dep.validate().unwrap();
    assert_eq!(res_dep.lookup_scalar("NetAreaSe", Some(0)), None);
    assert_eq!(res_dep.lookup_scalar("NetAreaSe", Some(1)), None);
    let summary_dep = tab(&res_dep, "auc-summary");
    assert_eq!(summary_dep.rows[0][9], ResultCell::Empty);
    assert_eq!(summary_dep.rows[1][9], ResultCell::Empty);
    let dep_info = res_dep
        .checklist
        .iter()
        .find(|i| i.status == ChecklistStatus::Info && i.assumption.contains("Bailer SE"))
        .expect("expected Bailer SE Info checklist item");
    assert_eq!(dep_info.remediation, None);
    assert!(
        dep_info.explanation.contains("either direction") && dep_info.explanation.contains("FirstPoint"),
        "explanation: {}",
        dep_info.explanation
    );

    // 2. IndependentCohortsBailer emits NetAreaSe for Series A, leaves Series B blank (n = 1 at X = 4).
    let spec_indep =
        AreaUnderCurveSpec { replicate_mode: curvebook_doc::AucReplicateMode::IndependentCohortsBailer, ..AreaUnderCurveSpec::default() };
    let res_indep = run_auc(&sheet, spec_indep.clone());
    res_indep.validate().unwrap();
    assert!(res_indep.lookup_scalar("NetAreaSe", Some(0)).is_some());
    assert_eq!(res_indep.lookup_scalar("NetAreaSe", Some(1)), None);
    let n1_info = res_indep
        .checklist
        .iter()
        .find(|i| i.status == ChecklistStatus::Info && i.explanation.contains("Series B") && i.explanation.contains('4'))
        .expect("expected Info checklist item naming Series B and n = 1 knot X = 4");
    assert_eq!(n1_info.remediation, None);

    // 3. Windowing to [0.0, 2.0] excludes the n = 1 knot at X = 4.0, so Series B DOES get NetAreaSe!
    let res_sub = run_auc(
        &sheet,
        AreaUnderCurveSpec {
            x_min: Some(0.0),
            x_max: Some(2.0),
            replicate_mode: curvebook_doc::AucReplicateMode::IndependentCohortsBailer,
            ..Default::default()
        },
    );
    assert!(res_sub.lookup_scalar("NetAreaSe", Some(1)).is_some());
    assert!(!res_sub.checklist.iter().any(|i| i.assumption.contains("n = 1")));

    // 4. Single-replicate sheet with independent_time_points = true emits None + Info note naming knots.
    let single_sheet = make_xy_single("sgl", &[0.0, 5.0, 10.0], &[("SingleWell", &[Some(1.0), Some(3.0), Some(2.0)])]).unwrap();
    let res_sgl = run_auc(&single_sheet, spec_indep.clone());
    assert_eq!(res_sgl.lookup_scalar("NetAreaSe", Some(0)), None);
    let sgl_info = res_sgl
        .checklist
        .iter()
        .find(|i| i.status == ChecklistStatus::Info && i.explanation.contains("SingleWell"))
        .expect("expected Info checklist item for single-replicate series");
    assert_eq!(sgl_info.remediation, None);
    assert!(sgl_info.explanation.contains('0') && sgl_info.explanation.contains('5') && sgl_info.explanation.contains("10"));

    // 5. MeanSdN with N = 1 at one knot treats that knot as missing point SE.
    let msn_sheet = make_xy_mean_sd_n("msn-n1", &[("ParamN1", &[(0.0, 1.0, 0.2, 4.0), (5.0, 3.0, 0.0, 1.0), (10.0, 2.0, 0.2, 4.0)])]).unwrap();
    let res_msn = run_auc(&msn_sheet, spec_indep);
    assert_eq!(res_msn.lookup_scalar("NetAreaSe", Some(0)), None);
    assert!(res_msn.checklist.iter().any(|i| i.status == ChecklistStatus::Info && i.explanation.contains("ParamN1") && i.explanation.contains('5')));
}

#[test]
fn boundary_tolerance_snaps_jitter_and_retains_unavailable_truncated_rows() {
    // Jitter within 1e-12 * max(1, |bound|) snaps cleanly; genuine truncation marks series unavailable.
    let xs = [30.000_000_000_000_004, 60.0, 65.0, 89.999_999_999_999_99];
    let sheet = make_xy_single(
        "jitter-trunc",
        &xs,
        &[
            ("JitterOK", &[Some(2.0), Some(4.0), Some(4.0), Some(2.0)]),
            ("TruncatedStart", &[None, None, Some(3.0), Some(5.0)]),
            ("TruncatedEnd", &[Some(2.0), Some(4.0), None, None]),
            ("SinglePoint", &[Some(5.0), None, None, None]),
        ],
    )
    .unwrap();

    let spec =
        AreaUnderCurveSpec { baseline: AucBaseline::Fixed { value: 0.0 }, x_min: Some(30.0), x_max: Some(90.0), ..AreaUnderCurveSpec::default() };
    let res = run_auc(&sheet, spec.clone());
    res.validate().unwrap();
    assert_eq!(res.status, ResultStatus::UpToDate);

    let summary = tab(&res, "auc-summary");
    assert_eq!(summary.row_labels, vec!["JitterOK", "TruncatedStart", "TruncatedEnd", "SinglePoint"]);
    // Trapezoid over (30,2)-(60,4)-(65,4)-(90,2): 30*3 + 5*4 + 25*3 = 90 + 20 + 75 = 185.
    for (col, exp, lbl) in [(0, 30.0, "snapped Start X"), (1, 90.0, "snapped End X"), (2, 60.0, "snapped Span"), (7, 185.0, "snapped Net Area")] {
        eq_tol(cell_number(&summary.rows[0][col]).unwrap(), exp, lbl);
    }
    assert_eq!(cell_text(&summary.rows[0][13]), Some("OK"));

    assert_eq!(summary.rows.len(), 4);
    for (row_idx, row) in summary.rows.iter().enumerate().skip(1) {
        assert!(row[..13].iter().all(|c| *c == ResultCell::Empty), "row {row_idx} numeric cells must be empty");
        assert!(cell_text(&row[13]).unwrap().starts_with("Unavailable:"));
    }

    let TableArchetype::MultipleVariables(mv) = &res.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected MultipleVariables");
    };
    assert_eq!(mv.row_count(), 4);
    for (r, name) in ["JitterOK", "TruncatedStart", "TruncatedEnd", "SinglePoint"].into_iter().enumerate() {
        assert_eq!(mv.variables[0].cells[r].active_text(), Some(name));
    }
    eq_tol(mv.variables[8].cells[0].active_number().unwrap(), 185.0, "analyzable JitterOK Net Area");
    for row_idx in 1..=3 {
        assert!((1..mv.variables.len()).all(|v| mv.variables[v].cells[row_idx].is_empty()));
    }

    assert!(res.lookup_scalar("NetArea", Some(0)).is_some());
    for ds in 1..=3 {
        assert_eq!(res.lookup_scalar("NetArea", Some(ds)), None);
    }

    // Zero selected series succeeding must fail the entire ResultSheet.
    let mut only_trunc = auc_spec("jitter-trunc", spec.clone()).unwrap();
    only_trunc.selected_data_sets = vec![1, 2, 3];
    assert!(matches!(execute_area_under_curve(&sheet, &only_trunc, &spec).unwrap_err(), TransformError::InvalidInput { .. }));
    assert!(res.checklist.iter().all(|item| item.remediation.is_none()));
}

#[test]
fn one_sided_and_unwindowed_unequal_spans_emit_comparability_warning() {
    // Well Short ends at 8, Well Long ends at 10.
    let sheet = make_xy_single(
        "spans",
        &[0.0, 2.0, 8.0, 10.0],
        &[("Well Short", &[Some(1.0), Some(2.0), Some(4.0), None]), ("Well Long", &[Some(1.0), Some(2.0), Some(4.0), Some(6.0)])],
    )
    .unwrap();

    // 1. One-sided bound: x_min = Some(2.0), x_max = None -> effective spans 6 vs 8 -> Warn!
    let res_one = run_auc(&sheet, AreaUnderCurveSpec { x_min: Some(2.0), x_max: None, ..Default::default() });
    let summary_one = tab(&res_one, "auc-summary");
    for (r, vals) in [(0, [2.0, 8.0, 6.0]), (1, [2.0, 10.0, 8.0])] {
        for (c, exp) in vals.into_iter().enumerate() {
            eq_tol(cell_number(&summary_one.rows[r][c]).unwrap(), exp, "effective window");
        }
    }
    let warn_one = res_one
        .checklist
        .iter()
        .find(|i| i.status == ChecklistStatus::Warn && i.assumption.contains("Comparable integration windows"))
        .expect("expected unequal effective-window Warn for one-sided x_min=2, x_max=None");
    assert_eq!(warn_one.remediation, None);
    assert!(warn_one.explanation.contains("Well Short") && warn_one.explanation.contains("Well Long"));
    assert!(warn_one.explanation.contains("span 6") && warn_one.explanation.contains("span 8"));

    // 2. Unwindowed: x_min = None, x_max = None -> spans 8 vs 10 -> Warn!
    let res_unwin = run_auc(&sheet, AreaUnderCurveSpec::default());
    let warn_unwin = res_unwin
        .checklist
        .iter()
        .find(|i| i.status == ChecklistStatus::Warn && i.assumption.contains("Comparable integration windows"))
        .expect("expected unequal effective-window Warn for unwindowed uneven spans");
    assert_eq!(warn_unwin.remediation, None);
    assert!(warn_unwin.explanation.contains("span 8") && warn_unwin.explanation.contains("span 10"));

    // 3. One-sided bound where effective windows ARE equal (x_min = None, x_max = Some(8.0) -> both [0, 8]) -> NO Warn!
    let res_equal = run_auc(&sheet, AreaUnderCurveSpec { x_min: None, x_max: Some(8.0), ..Default::default() });
    assert!(!res_equal.checklist.iter().any(|i| i.status == ChecklistStatus::Warn));
}

#[test]
fn peaks_under_clipped_window_and_first_point_stay_within_effective_bounds() {
    // Three peaks at X=1 (outside), X=4 (clipped on left at x_min=3), and X=9 (clipped on right at x_max=10).
    let pts = [(0.0, 0.0), (1.0, 10.0), (2.0, 0.0), (4.0, 6.0), (6.0, 0.0), (7.0, -2.0), (9.0, 8.0), (11.0, 0.0)];
    let xs: Vec<f64> = pts.iter().map(|&(x, _)| x).collect();
    let ys: Vec<Option<f64>> = pts.iter().map(|&(_, y)| Some(y)).collect();
    let sheet = make_xy_single("peaks-clip", &xs, &[("Trace", &ys)]).unwrap();

    let spec =
        AreaUnderCurveSpec { baseline: AucBaseline::Fixed { value: 1.0 }, x_min: Some(3.0), x_max: Some(10.0), ..AreaUnderCurveSpec::default() };
    let res = run_auc(&sheet, spec.clone());
    let peaks_tab = tab(&res, "auc-peaks");
    assert_eq!(peaks_tab.rows.len(), 2, "outside peak at X=1 must not appear");

    let win_range = (3.0 - TOL)..=(10.0 + TOL);
    for row in &peaks_tab.rows {
        let peak_x = cell_number(&row[2]).unwrap();
        let start_x = cell_number(&row[5]).unwrap();
        let end_x = cell_number(&row[6]).unwrap();
        assert!(win_range.contains(&start_x) && win_range.contains(&peak_x) && win_range.contains(&end_x));
        assert!(start_x <= peak_x && peak_x <= end_x);
    }
    // Peak 1 starts at x_min=3.0 (y(3)=3.0 > 1.0), apex at (4, 6), crosses y=1 at x = 4 + 5/6 * 2 = 17/3.
    // Peak 2 ends at x_max=10.0 (y(10)=4.0 > 1.0), apex at (9, 8).
    eq_tol(cell_number(&peaks_tab.rows[0][5]).unwrap(), 3.0, "clipped peak 1 start_x");
    eq_tol(cell_number(&peaks_tab.rows[0][6]).unwrap(), 17.0 / 3.0, "clipped peak 1 end_x");
    eq_tol(cell_number(&peaks_tab.rows[1][6]).unwrap(), 10.0, "clipped peak 2 end_x");

    let summary = tab(&res, "auc-summary");
    for (col, exp, lbl) in [(10, 2.0, "Peak Count"), (11, 9.0, "Dominant Peak X"), (12, 8.0, "Dominant Peak Y")] {
        eq_tol(cell_number(&summary.rows[0][col]).unwrap(), exp, lbl);
    }

    // FirstPoint baseline on [3.0, 10.0]: y(3.0) = 3.0 => Peak 1 [3.0, 5.0], Peak 2 [8.0, 10.0].
    let res_fp = run_auc(&sheet, AreaUnderCurveSpec { baseline: AucBaseline::FirstPoint, x_min: Some(3.0), x_max: Some(10.0), ..Default::default() });
    let fp_peaks = tab(&res_fp, "auc-peaks");
    assert_eq!(fp_peaks.rows.len(), 2);
    for (r, s, e) in [(0, 3.0, 5.0), (1, 8.0, 10.0)] {
        eq_tol(cell_number(&fp_peaks.rows[r][5]).unwrap(), s, "FP peak start_x");
        eq_tol(cell_number(&fp_peaks.rows[r][6]).unwrap(), e, "FP peak end_x");
    }

    // When min_peak_height filters out all peaks, auc-peaks tab is omitted.
    let res_high = run_auc(&sheet, AreaUnderCurveSpec { min_peak_height: 100.0, ..spec });
    assert!(!res_high.tabs.iter().any(|t| t.id == "auc-peaks"));
}

#[test]
fn interior_missing_and_excluded_rows_bridge_linearly_and_report_in_checklist() {
    // X = [0, 1, 2, 3, 4, 5, 6]: row 2 empty, row 4 excluded (99*), row 6 trailing empty (not bridged).
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 7).unwrap();
    xy.data_sets[0].title = String::from("BridgedWell");
    for (r, (x, cell)) in [
        (0.0, Cell::number(0.0)),
        (1.0, Cell::number(2.0)),
        (2.0, Cell::empty()),
        (3.0, Cell::number(6.0)),
        (4.0, Cell::excluded_number(99.0)),
        (5.0, Cell::number(10.0)),
        (6.0, Cell::empty()),
    ]
    .into_iter()
    .enumerate()
    {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = cell;
    }
    let sheet = DataSheet::new("bridge-xy", "Bridge", TableArchetype::Xy(xy)).unwrap();

    // Linear y = 2*x across [0, 5] => bridged integral = 0.5 * 5 * 10 = 25.0.
    let res = run_auc(&sheet, AreaUnderCurveSpec::default());
    eq_tol(res.lookup_scalar("NetArea", Some(0)).unwrap(), 25.0, "bridged linear area");
    let bridge_item = res
        .checklist
        .iter()
        .find(|i| i.status == ChecklistStatus::Info && i.assumption.contains("Interior missing or excluded"))
        .expect("expected Info checklist item counting bridged rows");
    assert_eq!(bridge_item.remediation, None);
    assert!(bridge_item.explanation.contains("BridgedWell: 2 bridged rows"), "got: {}", bridge_item.explanation);

    // Partial window [0, 3] only bridges row 2 (X=2), NOT row 4 (X=4).
    let res_sub = run_auc(&sheet, AreaUnderCurveSpec { x_min: Some(0.0), x_max: Some(3.0), ..Default::default() });
    eq_tol(res_sub.lookup_scalar("NetArea", Some(0)).unwrap(), 9.0, "partial bridged area [0, 3]");
    let sub_item =
        res_sub.checklist.iter().find(|i| i.assumption.contains("Interior missing or excluded")).expect("expected Info checklist item for [0, 3]");
    assert!(sub_item.explanation.contains("BridgedWell: 1 bridged row"), "got: {}", sub_item.explanation);

    // Excluded X cell at an interior coordinate (X = 2* with active Y) is also bridged and counted.
    let mut xy_ex_x = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    xy_ex_x.data_sets[0].title = String::from("ExcludedX");
    for (r, (xc, y)) in
        [(Cell::number(0.0), 0.0), (Cell::excluded_number(2.0), 999.0), (Cell::number(4.0), 4.0), (Cell::number(6.0), 6.0)].into_iter().enumerate()
    {
        xy_ex_x.set_x_cell(r, xc).unwrap();
        xy_ex_x.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let sheet_ex_x = DataSheet::new("bridge-ex-x", "Bridge ExX", TableArchetype::Xy(xy_ex_x)).unwrap();
    let res_ex_x = run_auc(&sheet_ex_x, AreaUnderCurveSpec::default());
    eq_tol(res_ex_x.lookup_scalar("NetArea", Some(0)).unwrap(), 18.0, "excluded-X bridged area");
    assert!(res_ex_x.checklist.iter().any(|i| i.explanation.contains("ExcludedX: 1 bridged row")));
}

#[test]
fn validation_non_numeric_x_selection_and_backwards_compat_apis() {
    // 1. Incompatible table archetype fails cleanly.
    let col_sheet =
        DataSheet::new("col-1", "Column", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap())).unwrap();
    let err = execute_area_under_curve(&col_sheet, &auc_spec("col-1", Default::default()).unwrap(), &Default::default()).unwrap_err();
    assert!(matches!(err, TransformError::IncompatibleTable { .. }));

    // 2. Invalid spec parameters reject with InvalidSpec (and AnalysisSpec::new rejects non-finite floats).
    let valid_sheet =
        make_xy_single("ok", &[0.0, 2.0, 4.0], &[("A", &[Some(1.0), Some(3.0), Some(2.0)]), ("B", &[Some(2.0), Some(4.0), Some(1.0)])]).unwrap();
    let base_analysis = auc_spec("ok", AreaUnderCurveSpec::default()).unwrap();
    for bad_spec in [
        AreaUnderCurveSpec { baseline: AucBaseline::Fixed { value: f64::NAN }, ..Default::default() },
        AreaUnderCurveSpec { x_min: Some(f64::INFINITY), ..Default::default() },
        AreaUnderCurveSpec { x_max: Some(f64::NAN), ..Default::default() },
        AreaUnderCurveSpec { x_min: Some(4.0), x_max: Some(2.0), ..Default::default() },
        AreaUnderCurveSpec { x_min: Some(2.0), x_max: Some(2.0), ..Default::default() },
        AreaUnderCurveSpec { min_peak_height: -0.1, ..Default::default() },
        AreaUnderCurveSpec { min_area_fraction: 1.1, ..Default::default() },
    ] {
        let err = execute_area_under_curve(&valid_sheet, &base_analysis, &bad_spec).unwrap_err();
        assert!(matches!(err, TransformError::InvalidSpec { .. }), "expected InvalidSpec for {bad_spec:?}, got {err:?}");
    }
    assert!(
        AnalysisSpec::new("bad-nan", "ok", AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec { x_min: Some(f64::NAN), ..Default::default() })).is_err()
    );

    // 3. selected_data_sets preserves upstream data_set_index on scalars.
    let mut sub_analysis = auc_spec("ok", AreaUnderCurveSpec::default()).unwrap();
    sub_analysis.selected_data_sets = vec![1];
    let sub_res = execute_area_under_curve(&valid_sheet, &sub_analysis, &AreaUnderCurveSpec::default()).unwrap();
    assert_eq!(sub_res.lookup_scalar("NetArea", Some(0)), None);
    // Series B: (0,2)-(2,4)-(4,1) => 2*3 + 2*2.5 = 11.0.
    eq_tol(sub_res.lookup_scalar("NetArea", Some(1)).unwrap(), 11.0, "selected dataset index 1 NetArea");

    // 4. Non-numeric hh:mm:ss text X cells are rejected cleanly rather than integrated as garbage.
    let mut txt_xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    txt_xy.data_sets[0].title = String::from("TimeText");
    for (r, ts) in ["00:00:00", "00:01:00", "00:02:00"].into_iter().enumerate() {
        txt_xy.set_x_cell(r, Cell::text(ts)).unwrap();
        txt_xy.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
    }
    let txt_sheet = DataSheet::new("txt-x", "Text X", TableArchetype::Xy(txt_xy)).unwrap();
    let msg = execute_area_under_curve(&txt_sheet, &auc_spec("txt-x", Default::default()).unwrap(), &Default::default()).unwrap_err().to_string();
    assert!(msg.contains("numeric X"), "expected numeric-X guidance, got: {msg}");

    // 4b. Mixed numeric and non-numeric text X rows ignore text rows and emit a QOL-7 Warn.
    let mut mixed_xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    mixed_xy.data_sets[0].title = String::from("MixedX");
    for (r, (xc, y)) in
        [(Cell::number(0.0), 0.0), (Cell::text("00:01:00"), 999.0), (Cell::number(2.0), 2.0), (Cell::number(4.0), 4.0)].into_iter().enumerate()
    {
        mixed_xy.set_x_cell(r, xc).unwrap();
        mixed_xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let mixed_sheet = DataSheet::new("mixed-x", "Mixed X", TableArchetype::Xy(mixed_xy)).unwrap();
    let mixed_res = run_auc(&mixed_sheet, AreaUnderCurveSpec::default());
    eq_tol(mixed_res.lookup_scalar("NetArea", Some(0)).unwrap(), 8.0, "mixed-X numeric area");
    let mixed_warn = mixed_res
        .checklist
        .iter()
        .find(|i| i.status == ChecklistStatus::Warn && i.assumption.contains("Numeric X"))
        .expect("expected Numeric X Warn checklist item");
    assert_eq!(mixed_warn.remediation, None);

    // 5. Legacy AucOptions / compute_auc / compute_auc_with_se / compute_sheet_auc remain intact.
    let legacy_opts = AucOptions { baseline: 0.0, min_peak_height: 0.0, min_area_fraction: 0.0 };
    eq_tol(compute_auc(&[(0.0, 1.0), (2.0, 3.0), (4.0, 2.0)], &legacy_opts).unwrap().net_area, 9.0, "legacy compute_auc");
    assert!(compute_auc_with_se(&[(0.0, 1.0, 0.1), (2.0, 3.0, 0.2), (4.0, 2.0, 0.1)], &legacy_opts).unwrap().standard_error.is_some());
    eq_tol(compute_sheet_auc(&valid_sheet, 0, &legacy_opts).unwrap().net_area, 9.0, "legacy compute_sheet_auc");
    assert!(matches!(compute_sheet_auc(&valid_sheet, 0, &AucOptions { baseline: f64::NAN, ..legacy_opts }), Err(TransformError::InvalidSpec { .. })));
}

#[test]
fn auc_rejects_malformed_summary_rows_per_series_without_aborting_siblings() {
    // CB-379: Series A has an invalid MeanSdN row (N = 0), while Series B is valid.
    // Malformed summary rows must reject Series A (not silently bridge across them) while leaving
    // sibling Series B unaffected.
    let sheet = make_xy_mean_sd_n(
        "auc-bad-row",
        &[
            ("HasBadRow", &[(0.0, 1.0, 0.2, 4.0), (2.0, 99.0, 0.5, 0.0), (4.0, 3.0, 0.2, 4.0)]),
            ("Clean", &[(0.0, 2.0, 0.2, 4.0), (2.0, 4.0, 0.2, 4.0), (4.0, 2.0, 0.2, 4.0)]),
        ],
    )
    .unwrap();
    assert!(matches!(compute_sheet_auc(&sheet, 0, &AucOptions::default()), Err(TransformError::SummaryPoint(_))));
    let res = run_auc(&sheet, AreaUnderCurveSpec::default());
    assert!(res.lookup_scalar("NetArea", Some(0)).is_none(), "malformed summary row must reject Series A");
    assert!(
        res.checklist.iter().any(|item| item.status == ChecklistStatus::Warn && item.explanation.contains("HasBadRow")),
        "expected unavailable-series warning for HasBadRow"
    );
    eq_tol(res.lookup_scalar("NetArea", Some(1)).unwrap(), 12.0, "series B unaffected");
}

#[test]
fn auc_window_boundary_tolerance_rejects_sub_unit_coverage_gap() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    xy.data_sets[0].title = String::from("Series");
    for (r, (x, y)) in [(0.5, 1.0), (1.0, 2.0), (2.0, 2.0), (3.5, 1.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let sheet = DataSheet::new("auc-tol", "AUC Tol", TableArchetype::Xy(xy)).unwrap();

    // Lower coverage gap of 0.5 (> 1e-12, < 1.0) must fail coverage check.
    let spec_lo = AreaUnderCurveSpec { x_min: Some(0.0), x_max: Some(3.0), ..AreaUnderCurveSpec::default() };
    let err_lo = execute_area_under_curve(&sheet, &auc_spec(sheet.id.as_str(), spec_lo.clone()).unwrap(), &spec_lo).unwrap_err();
    assert!(matches!(err_lo, TransformError::InvalidInput { ref message } if message.contains("lower X coverage failed")), "got {err_lo:?}");

    // Upper coverage gap of 0.5 (> 1e-12, < 1.0) must also fail coverage check.
    let spec_hi = AreaUnderCurveSpec { x_min: Some(1.0), x_max: Some(4.0), ..AreaUnderCurveSpec::default() };
    let err_hi = execute_area_under_curve(&sheet, &auc_spec(sheet.id.as_str(), spec_hi.clone()).unwrap(), &spec_hi).unwrap_err();
    assert!(matches!(err_hi, TransformError::InvalidInput { ref message } if message.contains("upper X coverage failed")), "got {err_hi:?}");
}

#[test]
fn auc_picomolar_boundary_tol_rejects_missing_coverage_and_warns_unequal_spans() {
    // picomolar/femtomolar X domains must scale boundary_tol by actual span, not 1.0.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    xy.data_sets[0].title = String::from("Short");
    xy.data_sets[1].title = String::from("Long");
    for (r, x) in [1e-14_f64, 2e-14, 3e-14].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = if r < 2 { Cell::number(1.0) } else { Cell::empty() };
        xy.data_sets[1].cells[r][0] = Cell::number(1.0);
    }
    let sheet = DataSheet::new("auc-pico", "AUC Pico", TableArchetype::Xy(xy)).unwrap();

    // Missing lower coverage on [0.0, 3e-14] (gap = 1e-14 << 1e-12) must fail!
    let spec_lo = AreaUnderCurveSpec { x_min: Some(0.0), x_max: Some(3e-14), ..AreaUnderCurveSpec::default() };
    let err_lo = execute_area_under_curve(&sheet, &auc_spec(sheet.id.as_str(), spec_lo.clone()).unwrap(), &spec_lo).unwrap_err();
    assert!(matches!(err_lo, TransformError::InvalidInput { ref message } if message.contains("lower X coverage failed")), "got {err_lo:?}");

    // Unequal spans [1e-14, 2e-14] vs [1e-14, 3e-14] must emit Comparable integration windows warning.
    let res = run_auc(&sheet, AreaUnderCurveSpec::default());
    assert!(
        res.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("Comparable integration windows")),
        "expected unequal-span warning on picomolar X domain, got {:?}",
        res.checklist
    );
}

#[test]
fn auc_bailer_se_and_tie_collapsing_are_scale_invariant_at_extreme_scales() {
    // scaled Bailer SE, replicate tie-collapsing SE, and parametric tie-collapsing SE
    // must neither underflow to 0.0 at 1e-160 nor overflow to +Inf at 1e160/1e308.
    let base_pts = [(0.0_f64, 1.0_f64, 0.2_f64), (1.0, 3.0, 0.4), (2.0, 2.0, 0.3)];
    let base_se = compute_auc_with_se(&base_pts, &AucOptions::default()).unwrap().standard_error.unwrap();
    for scale in [1e-160_f64, 1e160] {
        // Keep X at unit scale and scale Y & SE by `scale` -> SE scales linearly by `scale`.
        let scaled: Vec<(f64, f64, f64)> = base_pts.iter().map(|&(x, y, s)| (x, y * scale, s * scale)).collect();
        let got_se = compute_auc_with_se(&scaled, &AucOptions::default()).unwrap().standard_error.unwrap();
        let exp_se = base_se * scale;
        assert!(got_se.is_finite() && got_se > 0.0, "scale={scale:e}: got_se={got_se:e}");
        assert!((got_se - exp_se).abs() <= 1e-12 * exp_se, "scale={scale:e}: got={got_se:e} exp={exp_se:e}");
    }

    // Tie-collapsing SE (duplicate X): two tied points with SE = s collapse to SE = sqrt(2)*s / 2 = s / sqrt(2).
    for scale in [1e-160_f64, 1e160, 1e307] {
        let tied = [(0.0, 0.0, scale), (0.0, 0.0, scale), (1.0, 0.0, scale), (1.0, 0.0, scale)];
        let got = compute_auc_with_se(&tied, &AucOptions::default()).unwrap().standard_error.unwrap();
        // Weights w0 = 0.5, w1 = 0.5, collapsed SE = scale / sqrt(2) -> total SE = sqrt(2 * (0.5 * scale / sqrt(2))^2) = 0.5 * scale.
        let exp = 0.5 * scale;
        assert!(got.is_finite() && got > 0.0, "tied scale={scale:e}: got={got:e}");
        assert!((got - exp).abs() <= 1e-12 * exp, "tied scale={scale:e}: got={got:e} exp={exp:e}");
    }

    // Parametric tie-collapsing (MeanSdN with duplicate X) at 1e-160 and large scale (mean ~ 1e160, sd ~ 1e150,
    // where unscaled pt.n * d^2 = 4e320 overflows while SummarizedPoint::reconstruct's sd^2 stays finite).
    let base_sheet = make_xy_mean_sd_n("param-base", &[("S", &[(0.0, 1.0, 0.2, 4.0), (0.0, 3.0, 0.4, 4.0), (2.0, 2.0, 0.3, 4.0)])]).unwrap();
    let base_param_se = compute_sheet_auc(&base_sheet, 0, &AucOptions::default()).unwrap().standard_error.unwrap();
    let tiny_sheet =
        make_xy_mean_sd_n("param-tiny", &[("S", &[(0.0, 1e-160, 0.2e-160, 4.0), (0.0, 3e-160, 0.4e-160, 4.0), (2.0, 2e-160, 0.3e-160, 4.0)])])
            .unwrap();
    let got_tiny = compute_sheet_auc(&tiny_sheet, 0, &AucOptions::default()).unwrap().standard_error.unwrap();
    let exp_tiny = base_param_se * 1e-160;
    assert!(got_tiny.is_finite() && got_tiny > 0.0, "param tiny: got={got_tiny:e}");
    assert!((got_tiny - exp_tiny).abs() <= 1e-12 * exp_tiny, "param tiny: got={got_tiny:e} exp={exp_tiny:e}");

    let base_hi_ratio =
        make_xy_mean_sd_n("param-hi-base", &[("S", &[(0.0, 1.0, 1e-10, 4.0), (0.0, 3.0, 1e-10, 4.0), (2.0, 2.0, 1e-10, 4.0)])]).unwrap();
    let base_hi_se = compute_sheet_auc(&base_hi_ratio, 0, &AucOptions::default()).unwrap().standard_error.unwrap();
    let huge_sheet =
        make_xy_mean_sd_n("param-huge", &[("S", &[(0.0, 1e160, 1e150, 4.0), (0.0, 3e160, 1e150, 4.0), (2.0, 2e160, 1e150, 4.0)])]).unwrap();
    let got_huge = compute_sheet_auc(&huge_sheet, 0, &AucOptions::default()).unwrap().standard_error.unwrap();
    let exp_huge = base_hi_se * 1e160;
    assert!(got_huge.is_finite() && got_huge > 0.0, "param huge: got={got_huge:e}");
    assert!((got_huge - exp_huge).abs() <= 1e-12 * exp_huge, "param huge: got={got_huge:e} exp={exp_huge:e}");
}

#[test]
fn auc_guards_non_finite_cells_long_sheet_id_and_populates_observation_accounting() {
    //
    // 1. Symmetric huge-magnitude Y that fits in f64 total_area avoids spurious (d0 + d1) overflow
    //    and yields exact finite net_area = 0.0.
    let safe_huge = compute_auc(&[(0.0, 0.9e308), (0.5, 0.9e308), (1.0, -0.9e308), (1.5, -0.9e308)], &AucOptions::default()).unwrap();
    assert!(safe_huge.net_area.is_finite() && safe_huge.net_area == 0.0);
    assert!(safe_huge.total_area.is_finite() && safe_huge.total_area > 0.0);

    // 2. Genuine total_area overflow rejects with InvalidInput instead of returning NaN net_area.
    assert!(matches!(
        compute_auc(&[(0.0, 1e308), (1.0, 1e308), (2.0, -1e308), (3.0, -1e308)], &AucOptions::default()),
        Err(TransformError::InvalidInput { .. })
    ));

    // 3. Overflowed solo series fails cleanly; paired with a valid sibling, zero non-finite values leak.
    let mut solo_xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    solo_xy.data_sets[0].title = String::from("Huge");
    for (r, (x, y)) in [(0.0_f64, 1e200_f64), (1e200, 1e200), (2e200, -1e200)].into_iter().enumerate() {
        solo_xy.set_x_cell(r, Cell::number(x)).unwrap();
        solo_xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let solo_sheet = DataSheet::new("auc-huge-solo", "Huge", TableArchetype::Xy(solo_xy)).unwrap();
    let solo_spec = AreaUnderCurveSpec::default();
    assert!(matches!(
        execute_area_under_curve(&solo_sheet, &auc_spec("auc-huge-solo", solo_spec.clone()).unwrap(), &solo_spec),
        Err(TransformError::InvalidInput { .. })
    ));

    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    xy.data_sets[0].title = String::from("Normal");
    xy.data_sets[1].title = String::from("Huge");
    for (r, (x, y_norm, y_huge)) in [(0.0_f64, 1.0_f64, 1e200_f64), (1e200, 2.0, 1e200), (2e200, 1.0, -1e200)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y_norm);
        xy.data_sets[1].cells[r][0] = Cell::number(y_huge);
    }
    let huge_sheet = DataSheet::new("auc-huge", "Huge", TableArchetype::Xy(xy)).unwrap();
    let res = run_auc(&huge_sheet, AreaUnderCurveSpec::default());
    for tab in &res.tabs {
        for row in &tab.rows {
            for cell in row {
                if let ResultCell::Number { value, .. } = cell {
                    assert!(value.is_finite(), "non-finite ResultCell::Number in tab {}: {value}", tab.id);
                }
            }
        }
    }
    assert!(res.scalars.iter().all(|s| s.value.is_finite()), "non-finite scalar in AUC result");
    let ad = res.analyzable_data.as_ref().expect("analyzable_data");
    if let TableArchetype::MultipleVariables(mv) = &ad.archetype {
        for var in &mv.variables {
            for cell in &var.cells {
                if let curvebook_doc::CellValue::Number(v) = cell.value {
                    assert!(v.is_finite(), "non-finite Cell::number in analyzable_data: {v}");
                }
            }
        }
    }

    // analysis.id at MAX_SHEET_ID_BYTES must not collide with analyzable_data.id,
    // and sheet.observation_accounting must be populated accurately.
    let mut xy2 = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    xy2.data_sets[0].title = String::from("Curve");
    xy2.set_x_cell(0, Cell::number(0.0)).unwrap();
    xy2.set_x_cell(1, Cell::number(1.0)).unwrap();
    xy2.set_x_cell(2, Cell::number(2.0)).unwrap();
    xy2.set_x_cell(3, Cell::text("bad-x")).unwrap();
    xy2.set_x_cell(4, Cell::number(4.0)).unwrap();
    xy2.data_sets[0].cells[0][0] = Cell::number(1.0);
    xy2.data_sets[0].cells[1][0] = Cell { value: curvebook_doc::CellValue::Number(2.0), excluded: true };
    xy2.data_sets[0].cells[2][0] = Cell::number(3.0);
    xy2.data_sets[0].cells[3][0] = Cell::number(4.0);
    xy2.data_sets[0].cells[4][0] = Cell::number(5.0);
    let src2 = DataSheet::new("auc-acc", "AUC Acc", TableArchetype::Xy(xy2)).unwrap();
    let long_id = "a".repeat(curvebook_doc::error::MAX_SHEET_ID_BYTES);
    let spec = AreaUnderCurveSpec::default();
    let analysis = AnalysisSpec::new(long_id.clone(), src2.id.clone(), AnalysisKind::AreaUnderCurve(spec.clone())).unwrap();
    let res2 = execute_area_under_curve(&src2, &analysis, &spec).unwrap();
    let ad2 = res2.analyzable_data.as_ref().expect("analyzable_data");
    assert_ne!(ad2.id.as_str(), long_id.as_str(), "analyzable_data ID must not collide with analysis.id");
    assert!(ad2.id.as_str().len() <= curvebook_doc::error::MAX_SHEET_ID_BYTES);
    let acc = res2.observation_accounting.expect("AUC must populate observation_accounting");
    assert_eq!(acc.analyzed, 3);
    assert_eq!(acc.excluded_cells, 1);
    assert_eq!(acc.ignored_non_numeric_cells, 1);
    assert_eq!(acc.omitted_excluded, 1);
    assert_eq!(acc.omitted_non_numeric, 1);
}

#[test]
fn auc_observation_accounting_counts_replicates_and_out_of_window_points() {
    // CB-1549: 10 X values in triplicate with 1 excluded replicate -> 29 analyzed, 1 omitted_excluded.
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 10).unwrap();
    for r in 0..10 {
        xy.set_x_cell(r, Cell::number(r as f64)).unwrap();
        for (s, cell) in xy.data_sets[0].cells[r].iter_mut().enumerate() {
            *cell = Cell::number((r * 3 + s + 1) as f64);
        }
    }
    xy.data_sets[0].cells[4][1].excluded = true;
    let src = DataSheet::new("auc-triplicate", "AUC Triplicate", TableArchetype::Xy(xy)).unwrap();

    let spec_full = AreaUnderCurveSpec::default();
    let an_full = AnalysisSpec::new("an-auc-full", src.id.clone(), AnalysisKind::AreaUnderCurve(spec_full.clone())).unwrap();
    let res_full = execute_area_under_curve(&src, &an_full, &spec_full).unwrap();
    let acc_full = res_full.observation_accounting.expect("observation_accounting");
    assert_eq!(acc_full.analyzed, 29);
    assert_eq!(acc_full.excluded_cells, 1);
    assert_eq!(acc_full.omitted_excluded, 1);
    assert_eq!(acc_full.omitted_out_of_range, 0);

    // X window [2.0, 7.0]: 6 rows inside (18 replicates - 1 excluded = 17 analyzed), 4 rows outside (12 out-of-range).
    let spec_win = AreaUnderCurveSpec { x_min: Some(2.0), x_max: Some(7.0), ..AreaUnderCurveSpec::default() };
    let an_win = AnalysisSpec::new("an-auc-win", src.id.clone(), AnalysisKind::AreaUnderCurve(spec_win.clone())).unwrap();
    let res_win = execute_area_under_curve(&src, &an_win, &spec_win).unwrap();
    let acc_win = res_win.observation_accounting.expect("windowed observation_accounting");
    assert_eq!(acc_win.analyzed, 17);
    assert_eq!(acc_win.excluded_cells, 1);
    assert_eq!(acc_win.omitted_excluded, 1);
    assert_eq!(acc_win.omitted_out_of_range, 12);
}

#[test]
fn auc_discloses_repeated_tied_x_rows_and_does_not_flag_replicates() {
    // D1 oracle: Yeh & Kwan (1978), Bailer (1988).
    // Unsorted duplicate X rows at X = 1.0 (Y = 2.0 and Y = 6.0 -> mean Y = 4.0).
    // Integral over (0,0)-(1,4)-(2,2) = 0.5*1*(0+4) + 0.5*1*(4+2) = 5.0.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    xy.data_sets[0].title = String::from("TiedSeries");
    for (r, (x, y)) in [(2.0, 2.0), (1.0, 2.0), (0.0, 0.0), (1.0, 6.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let src = DataSheet::new("auc-tied-x", "AUC Tied X", TableArchetype::Xy(xy)).unwrap();

    for mode in [curvebook_doc::AucReplicateMode::RowMeanOnly, curvebook_doc::AucReplicateMode::IndependentCohortsBailer] {
        let spec = AreaUnderCurveSpec { replicate_mode: mode, ..AreaUnderCurveSpec::default() };
        let an = AnalysisSpec::new("an-auc-tied", src.id.clone(), AnalysisKind::AreaUnderCurve(spec.clone())).unwrap();
        let res = execute_area_under_curve(&src, &an, &spec).unwrap();
        let net = res.scalars.iter().find(|s| s.key == "NetArea").unwrap().value;
        assert!((net - 5.0).abs() < 1e-12, "expected net AUC 5.0, got {net}");
        let tied = res.scalars.iter().find(|s| s.key == "RepeatedXValuesAveraged").expect("RepeatedXValuesAveraged scalar").value;
        assert!((tied - 1.0).abs() < 1e-12, "expected 1 duplicate X row collapsed, got {tied}");
        let tab = res.tabs.iter().find(|t| t.id == "auc-summary").unwrap();
        assert!(tab.footnotes.iter().any(|f| f.contains("Repeated/tied X values averaged") && f.contains("Yeh & Kwan 1978")));
        let chk = res.checklist.iter().find(|c| c.assumption == "Repeated/tied X values averaged").expect("tied X checklist item");
        assert_eq!(chk.status, ChecklistStatus::Info);
        assert!(chk.explanation.contains("TiedSeries") && chk.explanation.contains("X = 1"));
    }

    // Normal triplicate table with distinct X rows must NOT emit RepeatedXValuesAveraged.
    let mut xy_rep = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 3).unwrap();
    for r in 0..3 {
        xy_rep.set_x_cell(r, Cell::number(r as f64)).unwrap();
        for (s, cell) in xy_rep.data_sets[0].cells[r].iter_mut().enumerate().take(3) {
            *cell = Cell::number((r + s) as f64);
        }
    }
    let src_rep = DataSheet::new("auc-distinct-rep", "AUC Rep", TableArchetype::Xy(xy_rep)).unwrap();
    let spec_rep = AreaUnderCurveSpec::default();
    let an_rep = AnalysisSpec::new("an-auc-rep", src_rep.id.clone(), AnalysisKind::AreaUnderCurve(spec_rep.clone())).unwrap();
    let res_rep = execute_area_under_curve(&src_rep, &an_rep, &spec_rep).unwrap();
    assert!(res_rep.scalars.iter().all(|s| s.key != "RepeatedXValuesAveraged"));
    assert!(res_rep.checklist.iter().all(|c| c.assumption != "Repeated/tied X values averaged"));

    // All-identical X rows must return an error rather than fabricating a zero-width AUC.
    let mut xy_same = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    for (r, y) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        xy_same.set_x_cell(r, Cell::number(5.0)).unwrap();
        xy_same.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let src_same = DataSheet::new("auc-all-same-x", "AUC Same X", TableArchetype::Xy(xy_same)).unwrap();
    let an_same = AnalysisSpec::new("an-auc-same", src_same.id.clone(), AnalysisKind::AreaUnderCurve(spec_rep.clone())).unwrap();
    assert!(execute_area_under_curve(&src_same, &an_same, &spec_rep).is_err());

    // Per-subject mode with a repeated timestamp within subjects must also disclose tied X.
    let mut xy_ps = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 4).unwrap();
    xy_ps.data_sets[0].title = String::from("Longitudinal");
    for (r, (x, y0, y1)) in [(0.0, 0.0, 0.0), (1.0, 2.0, 4.0), (1.0, 6.0, 8.0), (2.0, 2.0, 2.0)].into_iter().enumerate() {
        xy_ps.set_x_cell(r, Cell::number(x)).unwrap();
        xy_ps.data_sets[0].cells[r][0] = Cell::number(y0);
        xy_ps.data_sets[0].cells[r][1] = Cell::number(y1);
    }
    let src_ps = DataSheet::new("auc-ps-tied", "AUC PS Tied", TableArchetype::Xy(xy_ps)).unwrap();
    let spec_ps = AreaUnderCurveSpec { replicate_mode: curvebook_doc::AucReplicateMode::PerSubject, ..AreaUnderCurveSpec::default() };
    let an_ps = AnalysisSpec::new("an-auc-ps", src_ps.id.clone(), AnalysisKind::AreaUnderCurve(spec_ps.clone())).unwrap();
    let res_ps = execute_area_under_curve(&src_ps, &an_ps, &spec_ps).unwrap();
    let ps_tied = res_ps.scalars.iter().find(|s| s.key == "RepeatedXValuesAveraged").expect("per-subject tied X scalar").value;
    assert!((ps_tied - 2.0).abs() < 1e-12, "expected 2 duplicate subject-timepoint observations collapsed, got {ps_tied}");
    let ps_tab = res_ps.tabs.iter().find(|t| t.id == "auc-summary").unwrap();
    assert!(ps_tab.footnotes.iter().any(|f| f.contains("Repeated/tied X values averaged") && f.contains("within each subject")));
    assert!(res_ps.checklist.iter().any(|c| c.assumption == "Repeated/tied X values averaged"));
}
