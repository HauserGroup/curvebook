use super::*;
use crate::analysis::{BootstrapCiMethod, DescriptiveSpec};
use crate::error::MAX_TITLE_BYTES;

fn base_computed_sheet() -> ResultSheet {
    let spec = AnalysisSpec::new("res-guard-1", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
    let mut sheet = ResultSheet::new(spec).expect("sheet");
    sheet.status = ResultStatus::UpToDate;
    sheet
}

fn base_tab(cells: Vec<ResultCell>) -> ResultTab {
    ResultTab {
        id: String::from("tab-1"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Val")],
        row_labels: vec![String::from("Row 1")],
        rows: vec![cells],
        footnotes: Vec::new(),
    }
}

fn base_curve_point() -> CurveSamplePoint {
    CurveSamplePoint { x: 1.0, y: 2.0, ci_lower: Some(1.5), ci_upper: Some(2.5), pred_lower: Some(1.0), pred_upper: Some(3.0) }
}

fn base_bootstrap() -> ResultBootstrapDistribution {
    ResultBootstrapDistribution {
        metric: String::from("mean_diff"),
        estimate: 1.5,
        lower: 0.5,
        upper: 2.5,
        bootstrap_se: 0.4,
        confidence_percent: 95.0,
        resamples: 1_000,
        seed: 42,
        method: BootstrapCiMethod::Bca,
        density_points: vec![(0.5, 0.2), (1.5, 1.0), (2.5, 0.2)],
        support_min: 0.0,
        support_max: 3.0,
    }
}

#[test]
fn validate_imported_provenance_status_guard() {
    let spec = AnalysisSpec::new("res-imp-1", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
    let mut sheet = ResultSheet::new_imported(spec, "pzfx", "Unpaired t test", "snapshot").expect("imported sheet");
    assert!(sheet.validate().is_ok());

    sheet.status = ResultStatus::ImportedStale;
    assert!(sheet.validate().is_ok());

    sheet.status = ResultStatus::Dirty;
    assert!(sheet.validate().is_err());

    sheet.status = ResultStatus::UpToDate;
    assert!(sheet.validate().is_err());
}

#[test]
fn validate_scalars_tab_cells_and_cell_details_single_faults() {
    let mut sheet = base_computed_sheet();
    sheet.scalars.push(ResultScalarEntry { key: String::from("mean"), data_set_index: None, value: 3.5, units: None });
    sheet.tabs.push(base_tab(vec![
        ResultCell::Number { value: 1.25, prefix: None, units: None },
        ResultCell::PValue { raw: 0.04, formatted: String::from("0.04"), stars: String::from("*") },
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.5), upper: CiBound::Finite(2.0) },
    ]));
    sheet.cell_details.push(ResultCellDetail { tab_id: String::from("tab-1"), row: 0, col: 0, raw_value: Some(1.25), detail: String::from("ok") });
    assert!(sheet.validate().is_ok());

    // Scalar non-finite
    let mut s = sheet.clone();
    s.scalars[0].value = f64::NAN;
    assert!(s.validate().is_err());

    // Number cell non-finite
    let mut s = sheet.clone();
    s.tabs.as_mut()[0].rows[0][0] = ResultCell::Number { value: f64::INFINITY, prefix: None, units: None };
    assert!(s.validate().is_err());

    // PValue out of [0, 1] and NaN
    for bad_p in [-0.01, 1.01, f64::NAN] {
        let mut s = sheet.clone();
        s.tabs.as_mut()[0].rows[0][1] = ResultCell::PValue { raw: bad_p, formatted: String::new(), stars: String::new() };
        assert!(s.validate().is_err(), "expected error for p={bad_p}");
    }

    // ConfidenceInterval lower non-finite (upper finite)
    let mut s = sheet.clone();
    s.tabs.as_mut()[0].rows[0][2] = ResultCell::ConfidenceInterval { lower: CiBound::Finite(f64::NAN), upper: CiBound::Finite(2.0) };
    assert!(s.validate().is_err());

    // ConfidenceInterval upper non-finite (lower finite)
    let mut s = sheet.clone();
    s.tabs.as_mut()[0].rows[0][2] = ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.5), upper: CiBound::Finite(f64::NEG_INFINITY) };
    assert!(s.validate().is_err());

    // cell_details.raw_value non-finite
    let mut s = sheet.clone();
    s.cell_details[0].raw_value = Some(f64::NAN);
    assert!(s.validate().is_err());
}

#[test]
fn validate_pairwise_comparisons_single_faults() {
    let mut sheet = base_computed_sheet();
    sheet.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("A"),
        label_b: String::from("B"),
        estimate_diff: Some(1.2),
        raw_p_or_q: 0.03,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    assert!(sheet.validate().is_ok());

    // Clause 1 only: raw_p_or_q out of [0, 1]
    let mut s = sheet.clone();
    s.pairwise_comparisons[0].raw_p_or_q = 1.05;
    assert!(s.validate().is_err());

    // Clause 2 only: estimate_diff non-finite
    let mut s = sheet.clone();
    s.pairwise_comparisons[0].estimate_diff = Some(f64::NAN);
    assert!(s.validate().is_err());
}

#[test]
fn validate_fitted_curve_points_single_faults() {
    let mut sheet = base_computed_sheet();
    sheet.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("straight_line"),
        converged: true,
        ambiguous: false,
        points: vec![base_curve_point()],
    });
    assert!(sheet.validate().is_ok());

    type PointMut = fn(&mut CurveSamplePoint);
    let mutations: [(&str, PointMut); 6] = [
        ("x", |p| p.x = f64::NAN),
        ("y", |p| p.y = f64::INFINITY),
        ("ci_lower", |p| p.ci_lower = Some(f64::NAN)),
        ("ci_upper", |p| p.ci_upper = Some(f64::NEG_INFINITY)),
        ("pred_lower", |p| p.pred_lower = Some(f64::NAN)),
        ("pred_upper", |p| p.pred_upper = Some(f64::INFINITY)),
    ];
    for (label, mutate) in mutations {
        let mut s = sheet.clone();
        mutate(&mut s.fitted_curves.as_mut()[0].points[0]);
        assert!(s.validate().is_err(), "expected error for curve point fault: {label}");
    }
}

#[test]
fn validate_bootstrap_distributions_single_faults() {
    let mut sheet = base_computed_sheet();
    sheet.bootstrap_distributions.push(base_bootstrap());
    assert!(sheet.validate().is_ok());

    type BootMut = fn(&mut ResultBootstrapDistribution);
    let mutations: [(&str, BootMut); 19] = [
        ("metric_empty", |d| d.metric = String::from("   ")),
        ("metric_too_long", |d| d.metric = "a".repeat(MAX_TITLE_BYTES + 1)),
        ("estimate_nan", |d| d.estimate = f64::NAN),
        ("lower_nan", |d| d.lower = f64::NAN),
        ("upper_nan", |d| d.upper = f64::NAN),
        ("lower_gt_upper", |d| {
            d.lower = 3.0;
            d.upper = 2.0;
        }),
        ("bootstrap_se_nan", |d| d.bootstrap_se = f64::NAN),
        ("bootstrap_se_neg", |d| d.bootstrap_se = -0.01),
        ("confidence_nan", |d| d.confidence_percent = f64::NAN),
        ("confidence_zero", |d| d.confidence_percent = 0.0),
        ("confidence_hundred", |d| d.confidence_percent = 100.0),
        ("resamples_zero", |d| d.resamples = 0),
        ("support_min_nan", |d| d.support_min = f64::NAN),
        ("support_max_nan", |d| d.support_max = f64::NAN),
        ("support_min_gt_max", |d| {
            d.support_min = 4.0;
            d.support_max = 3.0;
        }),
        ("density_x_nan", |d| d.density_points[0].0 = f64::NAN),
        ("density_d_nan", |d| d.density_points[0].1 = f64::NAN),
        ("density_d_neg", |d| d.density_points[0].1 = -0.01),
        ("density_d_gt_one", |d| d.density_points[0].1 = 1.1),
    ];
    for (label, mutate) in mutations {
        let mut s = sheet.clone();
        mutate(&mut s.bootstrap_distributions.as_mut()[0]);
        assert!(s.validate().is_err(), "expected error for bootstrap fault: {label}");
    }
}

#[test]
fn validate_result_tab_collection_caps_and_se_context_budget() {
    let mut sheet = base_computed_sheet();
    let mut tab = base_tab(Vec::new());
    tab.column_headers = vec![String::new(); MAX_RESULT_TAB_COLUMNS + 1];
    tab.rows.clear();
    tab.row_labels.clear();
    sheet.tabs.push(tab);
    assert!(matches!(sheet.validate(), Err(DocError::TooManyDataSets { .. })));

    let mut sheet_footnotes = base_computed_sheet();
    let mut tab_fn = base_tab(Vec::new());
    tab_fn.footnotes = vec![String::from("f"); MAX_RESULT_TAB_FOOTNOTES + 1];
    sheet_footnotes.tabs.push(tab_fn);
    assert!(matches!(sheet_footnotes.validate(), Err(DocError::TooManyCells { .. })));

    // Sparse/ragged tab with empty rows whose rectangular rows * column_headers exceeds MAX_RESULT_TAB_CELLS.
    let mut sheet_rect = base_computed_sheet();
    let cols = 2_000;
    let rows = (crate::error::MAX_RESULT_TAB_CELLS / cols) + 2;
    let mut big_headers = vec![String::from("Est"); cols];
    big_headers[0] = String::from("SE");
    let big_tab = ResultTab {
        id: String::from("tab-rect"),
        title: String::from("Rect"),
        kind: ResultTabKind::MainSummary,
        column_headers: big_headers,
        row_labels: Vec::new(),
        rows: vec![Vec::new(); rows],
        footnotes: Vec::new(),
    };
    // ResultTabSeContext::from_tab must safely refuse OOM allocation when num_rows * num_cols > MAX_RESULT_TAB_CELLS.
    let se_ctx = ResultTabSeContext::from_tab(&big_tab);
    assert_eq!(se_ctx.decimals_for_cell(0, 0), None);

    sheet_rect.tabs.push(big_tab);
    assert!(matches!(sheet_rect.validate(), Err(DocError::TooManyCells { .. })));
}

#[test]
fn cell_detail_binary_search_lookup_and_miss_without_linear_scan() {
    let mut sheet = base_computed_sheet();
    for r in (0..500_usize).rev() {
        sheet.cell_details.push(ResultCellDetail {
            tab_id: String::from("tab-1"),
            row: r * 2,
            col: 1,
            raw_value: Some(r as f64),
            detail: format!("row-{r}"),
        });
    }
    sheet.sort_cell_details();
    assert_eq!(sheet.cell_detail("tab-1", 0, 1).and_then(|d| d.raw_value), Some(0.0));
    assert_eq!(sheet.cell_detail("tab-1", 498, 1).and_then(|d| d.raw_value), Some(249.0));
    assert_eq!(sheet.cell_detail("tab-1", 998, 1).and_then(|d| d.raw_value), Some(499.0));
    assert!(sheet.cell_detail("tab-1", 1, 1).is_none());
    assert!(sheet.cell_detail("tab-missing", 0, 1).is_none());
}

#[test]
fn diagnostic_coordinates_bind_by_result_identity_and_track_edges() {
    let num = |v: f64| ResultCell::Number { value: v, prefix: None, units: None };

    // 1. Canonical tab with negative, zero, and omitted rows (never substituted from raw data).
    let mut sheet = base_computed_sheet();
    sheet.residual_definition = Some(ResidualDefinition::new(ResidualKind::PooledRaw, "Test").with_qq_reference_line_for_n(3));
    sheet.tabs.push(ResultTab {
        id: String::from("test-residuals"),
        title: String::from("Residuals"),
        kind: ResultTabKind::Residuals,
        column_headers: ["Observed", "Predicted", "Residual", "Absolute residual", "Row", "Expected normal quantile"]
            .into_iter()
            .map(String::from)
            .collect(),
        row_labels: vec![String::from("r1"), String::from("r2"), String::from("r3"), String::from("r4")],
        rows: vec![
            vec![num(8.0), num(10.0), num(-2.0), num(2.0), ResultCell::Integer(1), num(-1.0)],
            vec![num(10.0), num(10.0), num(0.0), num(0.0), ResultCell::Integer(2), num(0.0)],
            vec![num(12.0), num(10.0), num(2.0), num(2.0), ResultCell::Integer(3), num(1.0)],
            vec![ResultCell::Empty, num(10.0), ResultCell::Empty, ResultCell::Empty, ResultCell::Integer(4), ResultCell::Empty],
        ],
        footnotes: Vec::new(),
    });
    let cs = sheet.diagnostic_coordinates().unwrap();
    assert_eq!(cs.result_sheet_id, sheet.id);
    assert_eq!(cs.source_sheet_id, sheet.analysis.source_sheet_id);
    assert_eq!(cs.tab_id, "test-residuals");
    assert!(cs.constant_predicted);
    assert!(!cs.zero_residual_variance);
    assert!(cs.actual_vs_predicted_identity_line);
    assert_eq!(cs.omitted_row_count, 1);
    assert_eq!(cs.actual_vs_predicted_points(), vec![(10.0, 8.0), (10.0, 10.0), (10.0, 12.0)]);
    assert_eq!(cs.homoscedasticity_points(), vec![(10.0, 2.0), (10.0, 0.0), (10.0, 2.0)]);
    assert_eq!(cs.signed_residual_points(), vec![(10.0, -2.0), (10.0, 0.0), (10.0, 2.0)]);
    assert_eq!(cs.qq_reference_line, Some(QqReferenceLineMode::QuartileLine));

    // 2. Failed result returns None so stale cached tabs never propagate.
    sheet.status = ResultStatus::Failed { code: ErrorCode::SolverFailed, message: String::from("failed") };
    assert!(sheet.diagnostic_coordinates().is_none());

    // 3. Nonlinear residuals reconstruct actual = predicted + unweighted residual strictly for finite rows.
    let mut nl = base_computed_sheet();
    nl.residual_definition = Some(ResidualDefinition::new(ResidualKind::Weighted, "NL").with_qq_reference_line_for_n(2));
    nl.tabs.push(ResultTab {
        id: String::from("nonlinear_residuals"),
        title: String::from("Residuals"),
        kind: ResultTabKind::Residuals,
        column_headers: ["Predicted Y", "Residual", "Weighted Residual", "Studentized Residual", "Q-Q Normal Quantile", "Data Set"]
            .into_iter()
            .map(String::from)
            .collect(),
        row_labels: vec![String::from("Pt 1"), String::from("Pt 2")],
        rows: vec![
            vec![num(4.0), num(-0.5), num(-1.0), num(-1.0), num(-0.5), ResultCell::Text(String::from("A"))],
            vec![num(6.0), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty, ResultCell::Empty, ResultCell::Text(String::from("A"))],
        ],
        footnotes: Vec::new(),
    });
    let nl_cs = nl.diagnostic_coordinates().unwrap();
    assert_eq!(nl_cs.qq_reference_line, None);
    assert_eq!(nl_cs.omitted_row_count, 1);
    assert_eq!(nl_cs.actual_vs_predicted_points(), vec![(4.0, 3.5)]);
    assert_eq!(nl_cs.rows[0].data_set_label.as_deref(), Some("A"));

    // 4. Non-coordinate tab (calibration) and zero-residual series handled safely.
    let mut cal = base_computed_sheet();
    cal.tabs.push(ResultTab {
        id: String::from("glm-logistic-calibration"),
        title: String::from("Cal"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("Observed"), String::from("Predicted")],
        row_labels: vec![String::from("b1")],
        rows: vec![vec![num(0.5), num(0.5)]],
        footnotes: Vec::new(),
    });
    assert!(cal.diagnostic_coordinates().is_none());
}

#[test]
fn fit_precision_classes_roundtrip_and_default_absent_on_legacy_json() {
    let mut sheet = base_computed_sheet();
    let legacy_json = serde_json::to_string(&sheet).expect("serialize legacy sheet");
    assert!(!legacy_json.contains("fit_precision_classes"), "empty fit_precision_classes must be skipped on serialization");
    let legacy_decoded: ResultSheet = serde_json::from_str(&legacy_json).expect("deserialize legacy sheet");
    assert!(legacy_decoded.fit_precision_classes.is_empty());
    assert_eq!(legacy_decoded.fit_precision_for_dataset(0), None, "legacy absent classification must never be synthesized");

    sheet.fit_precision_classes = vec![
        super::DatasetFitPrecision::new(0, super::FitPrecisionClass::ExactZeroResidual),
        super::DatasetFitPrecision::new(1, super::FitPrecisionClass::SaturatedZeroDf),
        super::DatasetFitPrecision::new(2, super::FitPrecisionClass::NearExactNoisy),
    ];
    let encoded = serde_json::to_string(&sheet).expect("serialize classified sheet");
    let decoded: ResultSheet = serde_json::from_str(&encoded).expect("deserialize classified sheet");
    assert_eq!(decoded.fit_precision_for_dataset(0), Some(super::FitPrecisionClass::ExactZeroResidual));
    assert_eq!(decoded.fit_precision_for_dataset(1), Some(super::FitPrecisionClass::SaturatedZeroDf));
    assert_eq!(decoded.fit_precision_for_dataset(2), Some(super::FitPrecisionClass::NearExactNoisy));
    assert!(!super::FitPrecisionClass::SaturatedZeroDf.is_exact_positive_df());
    assert!(!super::FitPrecisionClass::SaturatedZeroDf.supports_bands());
    assert!(!super::FitPrecisionClass::ExactZeroResidual.supports_bands());
    assert!(super::FitPrecisionClass::NearExactNoisy.supports_bands());
    assert!(super::FitPrecisionClass::PositiveDf.supports_bands());
}

#[test]
fn ci_bound_unavailable_serde_roundtrip_is_backwards_compatible() {
    let cell = ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable };
    let encoded = serde_json::to_string(&cell).unwrap();
    let decoded: ResultCell = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, cell);

    let open_cell: ResultCell = serde_json::from_str(r#"{"ConfidenceInterval":{"lower":"Open","upper":{"Finite":2.5}}}"#).unwrap();
    assert_eq!(open_cell, ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.5) });
}

#[test]
fn integer_cell_serde_roundtrip_and_accessors() {
    let cell = ResultCell::Integer(1234);
    assert_eq!(cell.as_i64(), Some(1234));
    assert_eq!(cell.as_f64(), Some(1234.0));

    let encoded = serde_json::to_string(&cell).unwrap();
    let decoded: ResultCell = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, cell);

    let num = ResultCell::Number { value: 12.0, prefix: None, units: None };
    assert_eq!(num.as_i64(), None);
    assert_eq!(num.as_f64(), Some(12.0));
}

#[test]
fn observation_accounting_serde_roundtrip_and_backward_compatibility() {
    let spec = AnalysisSpec::new("res-acc", "ds-1", AnalysisKind::DescriptiveStats(crate::DescriptiveSpec::default())).unwrap();
    let mut sheet = ResultSheet::new(spec).unwrap();
    sheet.status = ResultStatus::UpToDate;

    // Omitted field in legacy JSON deserializes cleanly as `None`.
    let legacy_json = serde_json::to_string(&sheet).unwrap();
    assert!(!legacy_json.contains("observation_accounting"), "None accounting must be skipped on serialization: {legacy_json}");
    let decoded_legacy: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
    assert_eq!(decoded_legacy.observation_accounting(), None);

    // Populated accounting round-trips losslessly and is gated on UpToDate.
    let mut acc = ObservationAccounting::survival(12, 7, 5);
    acc.omitted_excluded = 1;
    acc.omitted_non_numeric = 2;
    acc.omitted_invalid = 1;
    acc.omitted_missing = 3;
    acc.omitted_out_of_range = 0;
    acc.ignored_non_numeric_cells = 2;
    acc.excluded_cells = 1;
    assert_eq!(acc.rows_omitted(), 7);
    sheet.observation_accounting = Some(acc);

    let encoded = serde_json::to_string(&sheet).unwrap();
    let mut decoded: ResultSheet = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.observation_accounting(), Some(&acc));

    decoded.status = ResultStatus::Dirty;
    assert_eq!(decoded.observation_accounting(), None);
    decoded.status = ResultStatus::Imported;
    assert_eq!(decoded.observation_accounting(), None);
}

#[test]
fn runtime_p_value_method_serde_roundtrip_and_backward_compatibility() {
    let spec = AnalysisSpec::new("res-p-method", "ds-1", AnalysisKind::DescriptiveStats(crate::DescriptiveSpec::default())).unwrap();
    let mut sheet = ResultSheet::new(spec).unwrap();
    sheet.status = ResultStatus::UpToDate;

    // Omitted when None (backward-compatible and zero churn for fixed-method tests).
    let legacy_json = serde_json::to_string(&sheet).unwrap();
    assert!(!legacy_json.contains("p_value_method"), "None p_value_method must be skipped on serialization: {legacy_json}");
    let decoded_legacy: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
    assert_eq!(decoded_legacy.runtime_p_value_method(), None);

    // Populated method round-trips losslessly and is gated on UpToDate.
    let method = RuntimePValueMethod::MonteCarloPermutation { evaluations: 10_000, seed: Some(42) };
    sheet.p_value_method = Some(method.clone());

    let encoded = serde_json::to_string(&sheet).unwrap();
    let mut decoded: ResultSheet = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.runtime_p_value_method(), Some(&method));

    decoded.status = ResultStatus::Dirty;
    assert_eq!(decoded.runtime_p_value_method(), None);
    decoded.status = ResultStatus::Imported;
    assert_eq!(decoded.runtime_p_value_method(), None);
}

#[test]
fn fitted_curve_support_roundtrips_and_defaults_absent_on_legacy_json() {
    let mut sheet = base_computed_sheet();
    let legacy_json = serde_json::to_string(&sheet).expect("serialize legacy sheet");
    assert!(!legacy_json.contains("fitted_curve_support"), "empty fitted_curve_support must be skipped on serialization");
    let legacy_decoded: ResultSheet = serde_json::from_str(&legacy_json).expect("deserialize legacy sheet");
    assert_eq!(legacy_decoded.fit_support_for_dataset(0), None);

    sheet.fitted_curve_support.push(super::FittedCurveSupport {
        data_set_index: 0,
        observed_x_range: Some((0.0, 8.0)),
        band_kind: Some(super::FitBandKind::PointwiseConfidenceAndPrediction),
        extrapolated_midpoints: vec![super::ExtrapolatedMidpoint { name: String::from("EC50"), x: 11.2, y: Some(50.0) }],
    });
    let encoded = serde_json::to_string(&sheet).expect("serialize support sheet");
    let decoded: ResultSheet = serde_json::from_str(&encoded).expect("deserialize support sheet");
    let sup = decoded.fit_support_for_dataset(0).expect("support roundtripped");
    assert_eq!(sup.observed_x_range, Some((0.0, 8.0)));
    assert_eq!(sup.band_kind, Some(super::FitBandKind::PointwiseConfidenceAndPrediction));
    assert_eq!(sup.extrapolated_midpoints.len(), 1);
    assert_eq!(sup.extrapolated_midpoints[0].name, "EC50");
}

#[test]
fn ci_bound_unavailable_serde_roundtrip_is_backwards_compatible() {
    let cell = ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable };
    let encoded = serde_json::to_string(&cell).unwrap();
    let decoded: ResultCell = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, cell);

    let open_cell: ResultCell = serde_json::from_str(r#"{"ConfidenceInterval":{"lower":"Open","upper":{"Finite":2.5}}}"#).unwrap();
    assert_eq!(open_cell, ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.5) });
}

#[test]
fn integer_cell_serde_roundtrip_and_accessors() {
    let cell = ResultCell::Integer(1234);
    assert_eq!(cell.as_i64(), Some(1234));
    assert_eq!(cell.as_f64(), Some(1234.0));

    let encoded = serde_json::to_string(&cell).unwrap();
    let decoded: ResultCell = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, cell);

    let num = ResultCell::Number { value: 12.0, prefix: None, units: None };
    assert_eq!(num.as_i64(), None);
    assert_eq!(num.as_f64(), Some(12.0));
}

#[test]
fn observation_accounting_serde_roundtrip_and_backward_compatibility() {
    let spec = AnalysisSpec::new("res-acc", "ds-1", AnalysisKind::DescriptiveStats(crate::DescriptiveSpec::default())).unwrap();
    let mut sheet = ResultSheet::new(spec).unwrap();
    sheet.status = ResultStatus::UpToDate;

    // Omitted field in legacy JSON deserializes cleanly as `None`.
    let legacy_json = serde_json::to_string(&sheet).unwrap();
    assert!(!legacy_json.contains("observation_accounting"), "None accounting must be skipped on serialization: {legacy_json}");
    let decoded_legacy: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
    assert_eq!(decoded_legacy.observation_accounting(), None);

    // Populated accounting round-trips losslessly and is gated on UpToDate.
    let mut acc = ObservationAccounting::survival(12, 7, 5);
    acc.omitted_excluded = 1;
    acc.omitted_non_numeric = 2;
    acc.omitted_invalid = 1;
    acc.omitted_missing = 3;
    acc.omitted_out_of_range = 0;
    acc.ignored_non_numeric_cells = 2;
    acc.excluded_cells = 1;
    assert_eq!(acc.rows_omitted(), 7);
    sheet.observation_accounting = Some(acc);

    let encoded = serde_json::to_string(&sheet).unwrap();
    let mut decoded: ResultSheet = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.observation_accounting(), Some(&acc));

    decoded.status = ResultStatus::Dirty;
    assert_eq!(decoded.observation_accounting(), None);
    decoded.status = ResultStatus::Imported;
    assert_eq!(decoded.observation_accounting(), None);
}

#[test]
fn runtime_p_value_method_serde_roundtrip_and_backward_compatibility() {
    let spec = AnalysisSpec::new("res-p-method", "ds-1", AnalysisKind::DescriptiveStats(crate::DescriptiveSpec::default())).unwrap();
    let mut sheet = ResultSheet::new(spec).unwrap();
    sheet.status = ResultStatus::UpToDate;

    // Omitted when None (backward-compatible and zero churn for fixed-method tests).
    let legacy_json = serde_json::to_string(&sheet).unwrap();
    assert!(!legacy_json.contains("p_value_method"), "None p_value_method must be skipped on serialization: {legacy_json}");
    let decoded_legacy: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
    assert_eq!(decoded_legacy.runtime_p_value_method(), None);

    // Populated method round-trips losslessly and is gated on UpToDate.
    let method = RuntimePValueMethod::MonteCarloPermutation { evaluations: 10_000, seed: Some(42) };
    sheet.p_value_method = Some(method.clone());

    let encoded = serde_json::to_string(&sheet).unwrap();
    let mut decoded: ResultSheet = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.runtime_p_value_method(), Some(&method));

    decoded.status = ResultStatus::Dirty;
    assert_eq!(decoded.runtime_p_value_method(), None);
    decoded.status = ResultStatus::Imported;
    assert_eq!(decoded.runtime_p_value_method(), None);
}
