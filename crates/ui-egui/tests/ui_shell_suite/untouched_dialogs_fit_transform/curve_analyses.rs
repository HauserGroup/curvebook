#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Systematic non-default untouched-dialog guard tests for curve-fitting & transform-family
//! analysis dialogs hosted in `stat_params`:
//! - `LinearRegression` (OLS + Deming Model II + range/plot bounds/segments)
//! - `FitSplineLowess` (all 5 methods + custom segments/knots/df/LOWESS fraction/plot bounds)
//! - `CurveCalculus` (Smooth Savitzky-Golay / Moving Average / LOWESS, 1st/2nd Derivative, Cumulative Integral)
//! - `FractionOfTotal` (all 4 denominators, percent/fraction, all 3 CI methods)
//! - `RowStatistics` (all 11 summary kinds + custom percentile)
//! - `AreaUnderCurve` (Fixed tiny/negative baseline, FirstPoint, X bounds, replicate modes, peak filters)
//! - `SimpleLogisticRegression` (custom cutoff, plot bounds, segments, flags)

use curvebook_doc::{
    AnalysisKind, AreaUnderCurveSpec, AucBaseline, AucReplicateMode, CurveCalculusOp, CurveCalculusSpec, DemingErrorSpec, FractionDenominator,
    FractionOfTotalSpec, LinearRegressionSpec, LowessPreset, ProportionCiMethod, ReplicateFitMode, RowStatisticsSpec, RowSummaryKind,
    SimpleLogisticSpec, SplineLowessMethod, SplineLowessSpec, StudyIntent,
};
use curvebook_math::PValueFormat;

use super::{
    SHEET_COL_4, SHEET_GRP_3X4, SHEET_XY_BINARY, SHEET_XY_DUP_XY, SHEET_XY_LINEAR_CONC, SHEET_XY_LOG_4PL, SavedDialogCase, SpecMetaOverrides,
    run_case_batch,
};

fn witness_deming_error(e: DemingErrorSpec) -> &'static str {
    match e {
        DemingErrorSpec::EqualError => "EqualError",
        DemingErrorSpec::StandardDeviations { .. } => "StandardDeviations",
        DemingErrorSpec::VarianceRatio { .. } => "VarianceRatio",
    }
}

fn witness_spline_method(m: SplineLowessMethod) -> &'static str {
    match m {
        SplineLowessMethod::NaturalCubicSpline => "NaturalCubicSpline",
        SplineLowessMethod::AkimaSubspline => "AkimaSubspline",
        SplineLowessMethod::SmoothingSpline => "SmoothingSpline",
        SplineLowessMethod::Lowess => "Lowess",
        SplineLowessMethod::PointToPoint => "PointToPoint",
    }
}

fn witness_lowess_preset(p: LowessPreset) -> &'static str {
    match p {
        LowessPreset::Coarse => "Coarse",
        LowessPreset::Medium => "Medium",
        LowessPreset::Fine => "Fine",
    }
}

fn witness_curve_calc_op(op: CurveCalculusOp) -> &'static str {
    match op {
        CurveCalculusOp::FirstDerivative => "FirstDerivative",
        CurveCalculusOp::SecondDerivative => "SecondDerivative",
        CurveCalculusOp::CumulativeIntegral { .. } => "CumulativeIntegral",
        CurveCalculusOp::SmoothSavitzkyGolay { .. } => "SmoothSavitzkyGolay",
        CurveCalculusOp::SmoothMovingAverage { .. } => "SmoothMovingAverage",
        CurveCalculusOp::SmoothLowess { .. } => "SmoothLowess",
    }
}

fn witness_fraction_denom(d: FractionDenominator) -> &'static str {
    match d {
        FractionDenominator::ColumnTotal => "ColumnTotal",
        FractionDenominator::RowTotal => "RowTotal",
        FractionDenominator::GrandTotal => "GrandTotal",
        FractionDenominator::AllThree => "AllThree",
    }
}

fn witness_proportion_ci(c: ProportionCiMethod) -> &'static str {
    match c {
        ProportionCiMethod::None => "None",
        ProportionCiMethod::Wilson => "Wilson",
        ProportionCiMethod::ClopperPearson => "ClopperPearson",
    }
}

fn witness_row_summary(k: RowSummaryKind) -> &'static str {
    match k {
        RowSummaryKind::MeanSd => "MeanSd",
        RowSummaryKind::MeanSem => "MeanSem",
        RowSummaryKind::MeanCv => "MeanCv",
        RowSummaryKind::MeanCi => "MeanCi",
        RowSummaryKind::MeanMinMax => "MeanMinMax",
        RowSummaryKind::Total => "Total",
        RowSummaryKind::MedianQuartiles => "MedianQuartiles",
        RowSummaryKind::MedianMinMax => "MedianMinMax",
        RowSummaryKind::MedianPercentiles => "MedianPercentiles",
        RowSummaryKind::GeometricMeanSd => "GeometricMeanSd",
        RowSummaryKind::GeometricMeanCi => "GeometricMeanCi",
    }
}

fn witness_auc_baseline(b: AucBaseline) -> &'static str {
    match b {
        AucBaseline::Fixed { .. } => "Fixed",
        AucBaseline::FirstPoint => "FirstPoint",
    }
}

fn witness_auc_rep_mode(m: AucReplicateMode) -> &'static str {
    match m {
        AucReplicateMode::RowMeanOnly => "RowMeanOnly",
        AucReplicateMode::IndependentCohortsBailer => "IndependentCohortsBailer",
        AucReplicateMode::PerSubject => "PerSubject",
    }
}

fn build_linear_and_spline_cases() -> Vec<SavedDialogCase> {
    let mut cases = Vec::new();

    // 1. LinearRegression — OLS with fixed point (tiny + exact), working_hotelling_bands, range/plot/segments, row means.
    {
        let lin = LinearRegressionSpec {
            deming_model_ii: false,
            force_through_origin: false,
            fixed_point: Some((1e-12, -1.0 / 3.0)),
            standard_addition: true,
            extend_line_to_x_intercept: true,
            deming_error: DemingErrorSpec::EqualError,
            deming_error_from_duplicates: false,
            confidence_bands: true,
            working_hotelling_bands: true,
            prediction_bands: true,
            interpolate_unknowns: true,
            x_range_filter: Some((Some(1.0 / 3.0), Some(50.0 / 3.0))),
            plot_x_min: Some(1.0 / 7.0),
            plot_x_max: Some(64.5),
            plot_segments: Some(250),
            replicate_fit_mode: ReplicateFitMode::RowMeansOnly,
        };
        let _ = witness_deming_error(lin.deming_error);
        cases.push(
            SavedDialogCase::new("lin_ols_fixed_point_range_wh_bands", SHEET_XY_LINEAR_CONC, AnalysisKind::LinearRegression(lin))
                .with_min_tabs(4)
                .with_meta(SpecMetaOverrides {
                    custom_title: Some(String::from("OLS Fixed Range")),
                    confidence_percent: Some(99.0),
                    selected_data_sets: vec![0, 2],
                    p_value_format: Some(PValueFormat::Apa),
                    show_significance_stars: Some(true),
                    experimental_unit: Some(String::from("Sample")),
                    target_estimand: Some(String::from("Slope")),
                    study_intent: Some(StudyIntent::Exploratory),
                }),
        );
    }
    // 2. LinearRegression — OLS through origin.
    {
        let lin = LinearRegressionSpec { force_through_origin: true, confidence_bands: false, ..LinearRegressionSpec::default() };
        cases.push(SavedDialogCase::new("lin_ols_force_origin", SHEET_XY_LINEAR_CONC, AnalysisKind::LinearRegression(lin)).with_min_tabs(4));
    }
    // 3. LinearRegression — Deming Model II with StandardDeviations (very small SDs).
    {
        let lin = LinearRegressionSpec {
            deming_model_ii: true,
            deming_error: DemingErrorSpec::StandardDeviations { sd_x: 1e-6, sd_y: 2.5e-5 },
            extend_line_to_x_intercept: true,
            prediction_bands: true,
            ..LinearRegressionSpec::default()
        };
        let _ = witness_deming_error(lin.deming_error);
        cases.push(SavedDialogCase::new("lin_deming_tiny_sds", SHEET_XY_LINEAR_CONC, AnalysisKind::LinearRegression(lin)).with_min_tabs(4));
    }
    // 4. LinearRegression — Deming Model II with VarianceRatio and separate duplicates case (mutually exclusive per same-everywhere).
    {
        let lin = LinearRegressionSpec {
            deming_model_ii: true,
            deming_error: DemingErrorSpec::VarianceRatio { lambda: 0.000_125 },
            deming_error_from_duplicates: false,
            ..LinearRegressionSpec::default()
        };
        let _ = witness_deming_error(lin.deming_error);
        cases.push(SavedDialogCase::new("lin_deming_variance_ratio", SHEET_XY_LINEAR_CONC, AnalysisKind::LinearRegression(lin)).with_min_tabs(4));
    }
    {
        let lin = LinearRegressionSpec {
            deming_model_ii: true,
            deming_error: DemingErrorSpec::EqualError,
            deming_error_from_duplicates: true,
            ..LinearRegressionSpec::default()
        };
        cases.push(SavedDialogCase::new("lin_deming_duplicates", SHEET_XY_DUP_XY, AnalysisKind::LinearRegression(lin)).with_min_tabs(4));
    }

    // 5. FitSplineLowess — all 5 methods with non-default segments, knots/df, LOWESS preset/fraction/iters, plot bounds.
    let spline_specs: &[(&str, SplineLowessSpec)] = &[
        (
            "spline_natural_cubic_custom",
            SplineLowessSpec {
                method: SplineLowessMethod::NaturalCubicSpline,
                segment_count: 350,
                plot_x_min: Some(0.5),
                plot_x_max: Some(60.0),
                emit_curve_coordinates_tab: true,
                interpolate_unknowns: true,
                ..SplineLowessSpec::default()
            },
        ),
        (
            "spline_akima",
            SplineLowessSpec {
                method: SplineLowessMethod::AkimaSubspline,
                segment_count: 120,
                emit_curve_coordinates_tab: true,
                ..SplineLowessSpec::default()
            },
        ),
        (
            "spline_smoothing_df",
            SplineLowessSpec {
                method: SplineLowessMethod::SmoothingSpline,
                segment_count: 180,
                smoothing_knots: None,
                smoothing_df: Some(4.5),
                ..SplineLowessSpec::default()
            },
        ),
        (
            "spline_smoothing_knots",
            SplineLowessSpec {
                method: SplineLowessMethod::SmoothingSpline,
                segment_count: 180,
                smoothing_knots: Some(6),
                smoothing_df: None,
                ..SplineLowessSpec::default()
            },
        ),
        (
            "spline_lowess_custom_fraction",
            SplineLowessSpec {
                method: SplineLowessMethod::Lowess,
                segment_count: 400,
                lowess_preset: LowessPreset::Fine,
                lowess_fraction: Some(0.375),
                lowess_robustness_iters: 5,
                emit_curve_coordinates_tab: true,
                ..SplineLowessSpec::default()
            },
        ),
        (
            "spline_point_to_point",
            SplineLowessSpec {
                method: SplineLowessMethod::PointToPoint,
                segment_count: 500,
                lowess_preset: LowessPreset::Coarse,
                interpolate_unknowns: true,
                ..SplineLowessSpec::default()
            },
        ),
    ];
    let _ = witness_lowess_preset(LowessPreset::Medium);
    for (label, sp) in spline_specs {
        let _ = witness_spline_method(sp.method);
        let _ = witness_lowess_preset(sp.lowess_preset);
        cases.push(SavedDialogCase::new(*label, SHEET_XY_LINEAR_CONC, AnalysisKind::FitSplineLowess(sp.clone())).with_min_tabs(3));
    }

    // 6. SimpleLogisticRegression — custom cutoff, plot bounds, plot_segments, flags flipped.
    {
        let sl = SimpleLogisticSpec {
            emit_row_classification: false,
            confidence_bands: false,
            classification_cutoff: 1.0 / 3.0,
            plot_x_min: Some(1.0 / 7.0),
            plot_x_max: Some(11.75),
            plot_segments: Some(150),
        };
        cases.push(
            SavedDialogCase::new("simple_logistic_nondefault", SHEET_XY_BINARY, AnalysisKind::SimpleLogisticRegression(sl))
                .with_min_tabs(3)
                .with_meta(SpecMetaOverrides { confidence_percent: Some(97.5), ..Default::default() }),
        );
    }

    cases
}

fn build_curve_ops_fraction_row_auc_cases() -> Vec<SavedDialogCase> {
    let mut cases = Vec::new();

    // 1. CurveCalculus — all 6 operations (Smooth SG, Smooth MA, Smooth LOWESS with small span, 1st/2nd Derivative, Integral with tiny baseline).
    let calc_ops: &[(&str, CurveCalculusOp)] = &[
        ("cc_first_deriv", CurveCalculusOp::FirstDerivative),
        ("cc_second_deriv", CurveCalculusOp::SecondDerivative),
        ("cc_integral_tiny_baseline", CurveCalculusOp::CumulativeIntegral { baseline: 1e-6 }),
        ("cc_integral_neg_precise_baseline", CurveCalculusOp::CumulativeIntegral { baseline: -0.000_123_456 }),
        ("cc_smooth_sg_7_3", CurveCalculusOp::SmoothSavitzkyGolay { window: 7, order: 3 }),
        ("cc_smooth_ma_4", CurveCalculusOp::SmoothMovingAverage { window: 4 }),
        ("cc_smooth_lowess_custom", CurveCalculusOp::SmoothLowess { span: 0.425, robustness_iters: 4 }),
    ];
    for &(label, op) in calc_ops {
        let _ = witness_curve_calc_op(op);
        cases.push(
            SavedDialogCase::new(label, SHEET_XY_LINEAR_CONC, AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: op })).with_min_tabs(2),
        );
    }

    // 2. FractionOfTotal — all 4 denominators x percent/fraction x all 3 CI methods.
    let frac_specs: &[(&str, &str, FractionOfTotalSpec)] = &[
        (
            "fot_col_fraction_wilson",
            SHEET_COL_4,
            FractionOfTotalSpec { denominator: FractionDenominator::ColumnTotal, output_percent: false, ci_method: ProportionCiMethod::Wilson },
        ),
        (
            "fot_row_percent_clopper",
            SHEET_COL_4,
            FractionOfTotalSpec { denominator: FractionDenominator::RowTotal, output_percent: true, ci_method: ProportionCiMethod::ClopperPearson },
        ),
        (
            "fot_grand_fraction_none",
            SHEET_COL_4,
            FractionOfTotalSpec { denominator: FractionDenominator::GrandTotal, output_percent: false, ci_method: ProportionCiMethod::None },
        ),
        (
            "fot_all_three_wilson",
            SHEET_COL_4,
            FractionOfTotalSpec { denominator: FractionDenominator::AllThree, output_percent: true, ci_method: ProportionCiMethod::Wilson },
        ),
    ];
    for &(label, sheet, fot) in frac_specs {
        let _ = witness_fraction_denom(fot.denominator);
        let _ = witness_proportion_ci(fot.ci_method);
        cases.push(SavedDialogCase::new(label, sheet, AnalysisKind::FractionOfTotal(fot)).with_min_tabs(2));
    }

    // 3. RowStatistics — all 11 RowSummaryKind variants + non-default fractional upper_percentile.
    let row_stat_specs: &[(&str, RowSummaryKind, Option<f64>)] = &[
        ("row_stats_mean_sd", RowSummaryKind::MeanSd, None),
        ("row_stats_mean_sem", RowSummaryKind::MeanSem, None),
        ("row_stats_mean_cv", RowSummaryKind::MeanCv, None),
        ("row_stats_mean_ci", RowSummaryKind::MeanCi, None),
        ("row_stats_mean_min_max", RowSummaryKind::MeanMinMax, None),
        ("row_stats_total", RowSummaryKind::Total, None),
        ("row_stats_median_quartiles", RowSummaryKind::MedianQuartiles, None),
        ("row_stats_median_min_max", RowSummaryKind::MedianMinMax, None),
        ("row_stats_median_percentiles_custom", RowSummaryKind::MedianPercentiles, Some(92.5)),
        ("row_stats_geomean_sd", RowSummaryKind::GeometricMeanSd, None),
        ("row_stats_geomean_ci", RowSummaryKind::GeometricMeanCi, None),
    ];
    for &(label, summary, upper_percentile) in row_stat_specs {
        let _ = witness_row_summary(summary);
        cases.push(
            SavedDialogCase::new(label, SHEET_GRP_3X4, AnalysisKind::RowStatistics(RowStatisticsSpec { summary, upper_percentile })).with_min_tabs(2),
        );
    }

    // 4. AreaUnderCurve — Fixed tiny/negative baseline, FirstPoint, X bounds, all 3 replicate modes, peak filters.
    let auc_specs: &[(&str, &str, AreaUnderCurveSpec)] = &[
        (
            "auc_fixed_tiny_baseline_bailer",
            SHEET_XY_LINEAR_CONC,
            AreaUnderCurveSpec {
                baseline: AucBaseline::Fixed { value: 1e-6 },
                x_min: Some(0.5),
                x_max: Some(32.5),
                independent_time_points: true,
                replicate_mode: Some(AucReplicateMode::IndependentCohortsBailer),
                min_peak_height: 0.000_5,
                min_area_fraction: 0.075,
            },
        ),
        (
            "auc_first_point_per_subject",
            SHEET_XY_LINEAR_CONC,
            AreaUnderCurveSpec {
                baseline: AucBaseline::FirstPoint,
                x_min: Some(1.0),
                x_max: None,
                independent_time_points: false,
                replicate_mode: Some(AucReplicateMode::PerSubject),
                min_peak_height: 2.25,
                min_area_fraction: 0.15,
            },
        ),
        (
            "auc_neg_baseline_row_mean",
            SHEET_XY_LOG_4PL,
            AreaUnderCurveSpec {
                baseline: AucBaseline::Fixed { value: -0.000_123_456 },
                x_min: Some(-10.5),
                x_max: Some(-5.5),
                independent_time_points: false,
                replicate_mode: Some(AucReplicateMode::RowMeanOnly),
                min_peak_height: 1.5,
                min_area_fraction: 0.05,
            },
        ),
    ];
    for (label, sheet, auc) in auc_specs {
        let _ = witness_auc_baseline(auc.baseline);
        if let Some(m) = auc.replicate_mode {
            let _ = witness_auc_rep_mode(m);
        }
        cases.push(SavedDialogCase::new(*label, *sheet, AnalysisKind::AreaUnderCurve(auc.clone())).with_min_tabs(3));
    }

    cases
}

#[test]
fn untouched_linear_spline_logistic_dialogs_dot_comma_and_cancel() {
    let cases = build_linear_and_spline_cases();
    run_case_batch("curve-lin-spl", &cases, "en", true);
}

#[test]
fn untouched_linear_spline_logistic_dialogs_comma_semicolon() {
    let cases = build_linear_and_spline_cases();
    run_case_batch("curve-lin-spl-de", &cases, "de", false);
}

#[test]
fn untouched_curve_calculus_fraction_row_auc_dialogs_dot_comma_and_cancel() {
    let cases = build_curve_ops_fraction_row_auc_cases();
    run_case_batch("curve-ops", &cases, "en", true);
}

#[test]
fn untouched_curve_calculus_fraction_row_auc_dialogs_comma_semicolon() {
    let cases = build_curve_ops_fraction_row_auc_cases();
    run_case_batch("curve-ops-de", &cases, "de", false);
}
