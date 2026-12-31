//! Exhaustive summary-mode matrix enforcement and D1 textbook reference oracles for `curvebook-fit`
//! across `Xy` and `Grouped` tables × all eight pre-summarized `SubcolumnMode` layouts.
//!
//! # References
//!
//! - Draper, N. R., & Smith, H. (1998). *Applied Regression Analysis* (3rd ed.). Wiley.
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall. Ch. 17.
//! - Seber, G. A. F., & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.
//! - Motulsky, H. J., & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear
//!   and Nonlinear Regression*. Oxford University Press. Ch. 16.
//! - Deming, W. E. (1943). *Statistical Adjustment of Data*. Wiley.
//! - Motulsky, H. J., & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear
//!   regression – a new method based on robust nonlinear regression and the false discovery rate.
//!   *BMC Bioinformatics* 7:123.

use curvebook_doc::{
    AnalysisDomainKind, AnalysisKind, AnalysisSpec, Cell, DataSheet, FitMethod, GroupedTable, LinearRegressionSpec, NonlinearFitSpec,
    OutlierHandling, ResultStatus, SUMMARY_SUBCOLUMN_MODES, SubcolumnMode, SummaryModeProcedure, SummaryModeRefusalReason, SummaryModeSupport,
    TableArchetype, TableKind, WeightingScheme, XyTable, summary_mode_matrix_rows,
};
use curvebook_fit::{FitError, HookContext, execute_analysis};
use curvebook_math::sum::SummaryMoments;
use curvebook_testkit::assert_close;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

fn summary_cells_for_mode(mode: SubcolumnMode, mean: f64, sd: f64, n: f64) -> Vec<Cell> {
    match mode {
        SubcolumnMode::MeanSdN => vec![Cell::number(mean), Cell::number(sd), Cell::number(n)],
        SubcolumnMode::MeanSemN => vec![Cell::number(mean), Cell::number(sd / n.sqrt()), Cell::number(n)],
        SubcolumnMode::MeanCvN => vec![Cell::number(mean), Cell::number((sd / mean.abs()) * 100.0), Cell::number(n)],
        SubcolumnMode::MeanSd => vec![Cell::number(mean), Cell::number(sd)],
        SubcolumnMode::MeanSem => vec![Cell::number(mean), Cell::number(sd / n.sqrt())],
        SubcolumnMode::MeanLowHigh => vec![Cell::number(mean), Cell::number(sd), Cell::number(1.5 * sd)],
        SubcolumnMode::UpperLowerLimits => vec![Cell::number(mean), Cell::number(mean - sd), Cell::number(mean + 1.5 * sd)],
        SubcolumnMode::MedianIqr => vec![Cell::number(mean), Cell::number(mean - 0.5 * sd), Cell::number(mean + 0.5 * sd)],
        SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) => panic!("expected summary mode"),
    }
}

fn make_fit_sheet(table_kind: TableKind, mode: SubcolumnMode, xs: &[f64], ys: &[f64], sds: &[f64], ns: &[f64]) -> DataSheet {
    match table_kind {
        TableKind::Xy => {
            let mut xy = XyTable::new(mode, 1, xs.len()).unwrap();
            xy.data_sets[0].title = String::from("Curve");
            for r in 0..xs.len() {
                xy.x_cells[r] = vec![Cell::number(xs[r])];
                xy.data_sets[0].cells[r] = summary_cells_for_mode(mode, ys[r], sds[r], ns[r]);
            }
            DataSheet::new("xy-fit", "XY Fit", TableArchetype::Xy(xy)).unwrap()
        }
        TableKind::Grouped => {
            let mut grp = GroupedTable::new(mode, 1, xs.len()).unwrap();
            grp.data_sets[0].title = String::from("Curve");
            grp.row_titles = xs.iter().map(|x| format!("{x}")).collect();
            grp.row_numeric_spacing = Some(xs.iter().copied().map(Some).collect());
            for r in 0..xs.len() {
                grp.data_sets[0].cells[r] = summary_cells_for_mode(mode, ys[r], sds[r], ns[r]);
            }
            DataSheet::new("grp-fit", "Grouped Fit", TableArchetype::Grouped(grp)).unwrap()
        }
        other => panic!("unexpected fit table kind {other:?}"),
    }
}

fn representative_fit_kinds(proc_id: SummaryModeProcedure) -> Vec<AnalysisKind> {
    match proc_id {
        SummaryModeProcedure::LinearRegressionOls => vec![AnalysisKind::LinearRegression(LinearRegressionSpec::default())],
        SummaryModeProcedure::LinearRegressionDeming => {
            vec![AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii: true, ..LinearRegressionSpec::default() })]
        }
        SummaryModeProcedure::NonlinearRegressionStandard => vec![
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { profile_likelihood_ci: false, ..NonlinearFitSpec::new("straight_line") })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                method: FitMethod::PoissonDeviance,
                weighting: WeightingScheme::None,
                profile_likelihood_ci: false,
                ..NonlinearFitSpec::new("straight_line")
            })),
        ],
        SummaryModeProcedure::NonlinearRegressionObservedSdWeighted => vec![AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
            weighting: WeightingScheme::ObservedSd,
            profile_likelihood_ci: false,
            ..NonlinearFitSpec::new("straight_line")
        }))],
        SummaryModeProcedure::NonlinearRegressionRobustOrOutlier => vec![
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                method: FitMethod::RobustCauchy,
                profile_likelihood_ci: false,
                ..NonlinearFitSpec::new("straight_line")
            })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                method: FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
                profile_likelihood_ci: false,
                ..NonlinearFitSpec::new("straight_line")
            })),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                method: FitMethod::LeastSquares,
                outlier_handling: OutlierHandling::Eliminate,
                profile_likelihood_ci: false,
                ..NonlinearFitSpec::new("straight_line")
            })),
        ],
        other => panic!("unexpected non-fit procedure {other:?}"),
    }
}

#[test]
fn exhaustive_fit_summary_mode_matrix_matches_runtime_verdicts() {
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0];
    let ys = [5.0, 7.0, 9.0, 11.0, 13.0];
    let sds = [0.5, 0.8, 0.6, 1.0, 0.7];
    let ns = [4.0, 4.0, 4.0, 4.0, 4.0];

    let mut supported_cells = 0_usize;
    let mut refused_cells = 0_usize;

    for row in summary_mode_matrix_rows().iter().filter(|r| r.analysis_kind_id.descriptor().domain == AnalysisDomainKind::Fit) {
        let kinds = representative_fit_kinds(row.procedure);
        for &table_kind in row.table_kinds {
            for mode in SUMMARY_SUBCOLUMN_MODES {
                let expected = row.support_for(mode).expect("every summary mode has a verdict");
                let sheet = make_fit_sheet(table_kind, mode, &xs, &ys, &sds, &ns);

                for kind in &kinds {
                    let spec = AnalysisSpec::new("fit-m", sheet.id.as_str(), kind.clone()).unwrap();
                    let outcome = execute_analysis(&spec, &sheet, &HookContext::default());
                    match expected {
                        SummaryModeSupport::Supported(_) => {
                            let res = outcome.unwrap_or_else(|e| {
                                panic!("expected Supported for {:?} on {table_kind:?}/{mode:?}, got error: {e:?}", row.procedure)
                            });
                            assert_eq!(res.status, ResultStatus::UpToDate);
                            assert!(res.validate().is_ok());
                            supported_cells += 1;
                        }
                        SummaryModeSupport::Refused(SummaryModeRefusalReason::RequiresRawReplicates) => {
                            assert!(
                                matches!(outcome, Err(FitError::RequiresRawReplicates { .. })),
                                "expected RequiresRawReplicates for {:?} on {table_kind:?}/{mode:?}, got {outcome:?}",
                                row.procedure
                            );
                            refused_cells += 1;
                        }
                        SummaryModeSupport::Refused(reason) => {
                            assert!(
                                matches!(
                                    outcome,
                                    Err(FitError::UnsupportedSubcolumnMode { table_kind: actual_tk, mode: actual_mode, .. })
                                        if actual_tk == table_kind && actual_mode == mode
                                ),
                                "expected UnsupportedSubcolumnMode ({reason:?}) for {:?} on {table_kind:?}/{mode:?}, got {outcome:?}",
                                row.procedure
                            );
                            refused_cells += 1;
                        }
                    }
                }
            }
        }
    }

    assert!(supported_cells > 0 && refused_cells > 0);
}

#[test]
fn d1_oracle_linear_and_nonlinear_parametric_vs_raw_and_observed_sd_wls() {
    // 1. Exact raw-replicate equivalence for Model I OLS & Michaelis-Menten nonlinear regression
    //    across MeanSdN, MeanSemN, MeanCvN (Draper & Smith 1998; Motulsky & Christopoulos 2004 Ch. 16).
    let xs = [0.5, 1.0, 2.0, 5.0, 10.0, 20.0];
    let raw_reps: [[f64; 3]; 6] =
        [[16.2, 17.1, 16.7], [28.1, 29.0, 28.6], [43.8, 44.9, 44.5], [66.0, 67.2, 66.8], [79.5, 80.6, 79.9], [88.2, 89.4, 89.0]];
    let mut raw_xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, xs.len()).unwrap();
    for (r, (&x, reps)) in xs.iter().zip(raw_reps.iter()).enumerate() {
        raw_xy.x_cells[r] = vec![Cell::number(x)];
        raw_xy.data_sets[0].cells[r] = reps.iter().map(|&v| Cell::number(v)).collect();
    }
    let raw_sheet = DataSheet::new("raw-mm", "Raw MM", TableArchetype::Xy(raw_xy)).unwrap();

    let raw_lin = execute_analysis(
        &AnalysisSpec::new("rl", "raw-mm", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
        &raw_sheet,
        &HookContext::default(),
    )
    .unwrap();
    let raw_nl = execute_analysis(
        &AnalysisSpec::new(
            "rn",
            "raw-mm",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                profile_likelihood_ci: false,
                ..NonlinearFitSpec::new("michaelis_menten")
            })),
        )
        .unwrap(),
        &raw_sheet,
        &HookContext::default(),
    )
    .unwrap();

    let means: Vec<f64> = raw_reps.iter().map(|r| SummaryMoments::from_slice(r).unwrap().mean).collect();
    let sds: Vec<f64> = raw_reps.iter().map(|r| SummaryMoments::from_slice(r).unwrap().sample_sd().unwrap()).collect();
    let ns = vec![3.0; xs.len()];

    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let sum_sheet = make_fit_sheet(TableKind::Xy, mode, &xs, &means, &sds, &ns);
        let sum_lin = execute_analysis(
            &AnalysisSpec::new("sl", sum_sheet.id.as_str(), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
            &sum_sheet,
            &HookContext::default(),
        )
        .unwrap();
        for key in ["Slope", "YIntercept", "R2"] {
            assert_close(
                sum_lin.lookup_scalar(key, Some(0)).unwrap(),
                raw_lin.lookup_scalar(key, Some(0)).unwrap(),
                1e-11,
                &format!("Linear OLS eq {mode:?} {key}"),
            );
        }
        // Verify SEs and CIs on linear_summary match raw replicate OLS (reconstructed from N, Mean, SD).
        let raw_lin_tab = raw_lin.tabs.iter().find(|t| t.id == "linear_summary").unwrap();
        let sum_lin_tab = sum_lin.tabs.iter().find(|t| t.id == "linear_summary").unwrap();
        let lin_row_val = |tab: &curvebook_doc::ResultTab, lbl: &str| -> f64 {
            let idx = tab.row_labels.iter().position(|r| r == lbl).unwrap();
            tab.rows[idx][0].as_f64().unwrap_or_else(|| panic!("expected numeric cell in {lbl}, got {:?}", tab.rows[idx][0]))
        };
        let lin_row_ci = |tab: &curvebook_doc::ResultTab, lbl: &str| -> (f64, f64) {
            let idx = tab.row_labels.iter().position(|r| r == lbl).unwrap();
            match &tab.rows[idx][0] {
                curvebook_doc::ResultCell::ConfidenceInterval {
                    lower: curvebook_doc::CiBound::Finite(lo),
                    upper: curvebook_doc::CiBound::Finite(hi),
                } => (*lo, *hi),
                other => panic!("expected finite CI in {lbl}, got {other:?}"),
            }
        };
        assert_close(lin_row_val(sum_lin_tab, "SE of Slope"), lin_row_val(raw_lin_tab, "SE of Slope"), 1e-11, &format!("Lin SE Slope {mode:?}"));
        assert_close(
            lin_row_val(sum_lin_tab, "SE of Intercept"),
            lin_row_val(raw_lin_tab, "SE of Intercept"),
            1e-11,
            &format!("Lin SE Int {mode:?}"),
        );
        let (raw_lo, raw_hi) = lin_row_ci(raw_lin_tab, "95% CI Slope");
        let (sum_lo, sum_hi) = lin_row_ci(sum_lin_tab, "95% CI Slope");
        assert_close(sum_lo, raw_lo, 1e-10, &format!("Lin CI lo {mode:?}"));
        assert_close(sum_hi, raw_hi, 1e-10, &format!("Lin CI hi {mode:?}"));

        let sum_nl = execute_analysis(
            &AnalysisSpec::new(
                "sn",
                sum_sheet.id.as_str(),
                AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                    profile_likelihood_ci: false,
                    ..NonlinearFitSpec::new("michaelis_menten")
                })),
            )
            .unwrap(),
            &sum_sheet,
            &HookContext::default(),
        )
        .unwrap();
        for key in ["Vmax", "Km"] {
            assert_close(
                sum_nl.lookup_scalar(key, Some(0)).unwrap(),
                raw_nl.lookup_scalar(key, Some(0)).unwrap(),
                1e-7,
                &format!("Nonlinear MM eq {mode:?} {key}"),
            );
        }
        let raw_gof = raw_nl.tabs.iter().find(|t| t.id == "nonlinear_gof").unwrap();
        let sum_gof = sum_nl.tabs.iter().find(|t| t.id == "nonlinear_gof").unwrap();
        let gof_num = |tab: &curvebook_doc::ResultTab, lbl: &str| -> f64 {
            let idx = tab.row_labels.iter().position(|r| r == lbl).unwrap();
            tab.rows[idx][0].as_f64().unwrap_or_else(|| panic!("expected numeric cell in {lbl}, got {:?}", tab.rows[idx][0]))
        };
        assert_close(gof_num(sum_gof, "Degrees of Freedom"), 16.0, 1e-12, &format!("NL DF eq {mode:?}"));
        assert_close(gof_num(sum_gof, "Degrees of Freedom"), gof_num(raw_gof, "Degrees of Freedom"), 1e-12, &format!("NL DF raw vs sum {mode:?}"));
        assert_close(gof_num(sum_gof, "Sum of Squares (RSS)"), gof_num(raw_gof, "Sum of Squares (RSS)"), 1e-6, &format!("NL RSS {mode:?}"));
        assert_close(gof_num(sum_gof, "R squared"), gof_num(raw_gof, "R squared"), 1e-9, &format!("NL R2 {mode:?}"));

        let raw_ptab = raw_nl.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
        let sum_ptab = sum_nl.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
        for pname in ["Vmax", "Km"] {
            let r_i = raw_ptab.row_labels.iter().position(|r| r == pname).unwrap();
            let s_i = sum_ptab.row_labels.iter().position(|r| r == pname).unwrap();
            let (curvebook_doc::ResultCell::Number { value: r_se, .. }, curvebook_doc::ResultCell::Number { value: s_se, .. }) =
                (&raw_ptab.rows[r_i][1], &sum_ptab.rows[s_i][1])
            else {
                panic!("missing SE cell for {pname}");
            };
            assert_close(*s_se, *r_se, 1e-7, &format!("NL SE {pname} {mode:?}"));
            let (
                curvebook_doc::ResultCell::ConfidenceInterval {
                    lower: curvebook_doc::CiBound::Finite(r_lo),
                    upper: curvebook_doc::CiBound::Finite(r_hi),
                },
                curvebook_doc::ResultCell::ConfidenceInterval {
                    lower: curvebook_doc::CiBound::Finite(s_lo),
                    upper: curvebook_doc::CiBound::Finite(s_hi),
                },
            ) = (&raw_ptab.rows[r_i][2], &sum_ptab.rows[s_i][2])
            else {
                panic!("missing CI cell for {pname}");
            };
            assert_close(*s_lo, *r_lo, 1e-6, &format!("NL CI lo {pname} {mode:?}"));
            assert_close(*s_hi, *r_hi, 1e-6, &format!("NL CI hi {pname} {mode:?}"));
        }
    }

    // 2. Independent R `stats::lm(wys ~ wxs, weights = 1 / wsds^2)` & `stats::confint` WLS oracle
    // (`crates/fit/tests/oracles/summary_mode_wls.json`, generated via `fit_edge_and_core_oracles.R` §7).
    let wls_oracles = CaseFile::from_json_str("crates/fit/tests/oracles/summary_mode_wls.json", include_str!("../oracles/summary_mode_wls.json"))
        .expect("valid summary_mode_wls.json");
    let wxs = [1.0, 2.0, 3.0, 4.0, 5.0];
    let wys = [3.1, 5.4, 6.8, 9.6, 10.5];
    let wsds = [0.2, 0.5, 0.25, 1.0, 0.4];
    let wns = [4.0, 6.0, 5.0, 3.0, 8.0];

    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let sheet = make_fit_sheet(TableKind::Xy, mode, &wxs, &wys, &wsds, &wns);
        let nl_spec = NonlinearFitSpec {
            weighting: WeightingScheme::ObservedSd,
            profile_likelihood_ci: false,
            emit_extra_gof: true,
            ..NonlinearFitSpec::new("straight_line")
        };
        let res = execute_analysis(
            &AnalysisSpec::new("wls", sheet.id.as_str(), AnalysisKind::NonlinearRegression(Box::new(nl_spec))).unwrap(),
            &sheet,
            &HookContext::default(),
        )
        .unwrap();
        let gof = res.tabs.iter().find(|t| t.id == "nonlinear_gof").unwrap();
        let gof_val = |lbl: &str| -> f64 {
            let idx = gof.row_labels.iter().position(|r| r == lbl).unwrap();
            gof.rows[idx][0].as_f64().unwrap_or_else(|| panic!("expected numeric cell in {lbl}, got {:?}", gof.rows[idx][0]))
        };
        let ptab = res.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
        let extract_se_ci = |pname: &str| -> (f64, f64, f64) {
            let idx = ptab.row_labels.iter().position(|r| r == pname).unwrap();
            let curvebook_doc::ResultCell::Number { value: got_se, .. } = ptab.rows[idx][1] else { panic!("missing SE") };
            let curvebook_doc::ResultCell::ConfidenceInterval {
                lower: curvebook_doc::CiBound::Finite(lo),
                upper: curvebook_doc::CiBound::Finite(hi),
            } = ptab.rows[idx][2]
            else {
                panic!("missing CI");
            };
            (got_se, lo, hi)
        };
        let (se_slope, ci_slope_lo, ci_slope_hi) = extract_se_ci("Slope");
        let (se_intercept, ci_intercept_lo, ci_intercept_hi) = extract_se_ci("YIntercept");
        assert_close(res.lookup_scalar("WeightedR2", None).unwrap(), gof_val("Weighted R squared"), 1e-12, &format!("WLS WR2 parity {mode:?}"));
        wls_oracles.assert_case(
            "observed_sd_wls_straight_line",
            &[
                ("slope", ActualValue::from(res.lookup_scalar("Slope", Some(0)).unwrap())),
                ("intercept", ActualValue::from(res.lookup_scalar("YIntercept", Some(0)).unwrap())),
                ("weighted_r2", ActualValue::from(res.lookup_scalar("WeightedR2", None).unwrap())),
                ("df", ActualValue::from(gof_val("Degrees of Freedom"))),
                ("weighted_ss", ActualValue::from(gof_val("Weighted Sum of Squares"))),
                ("se_slope", ActualValue::from(se_slope)),
                ("se_intercept", ActualValue::from(se_intercept)),
                ("ci_slope_lo", ActualValue::from(ci_slope_lo)),
                ("ci_slope_hi", ActualValue::from(ci_slope_hi)),
                ("ci_intercept_lo", ActualValue::from(ci_intercept_lo)),
                ("ci_intercept_hi", ActualValue::from(ci_intercept_hi)),
            ],
        );
    }

    // 3. MeanLowHigh, UpperLowerLimits, MedianIqr explicitly fit central location values (subcolumn 0 only).
    let exact_mm_ys: Vec<f64> = xs.iter().map(|&x| 100.0 * x / (2.5 + x)).collect();
    for mode in [SubcolumnMode::MeanLowHigh, SubcolumnMode::UpperLowerLimits, SubcolumnMode::MedianIqr] {
        let sheet = make_fit_sheet(TableKind::Xy, mode, &xs, &exact_mm_ys, &[1.0; 6], &[4.0; 6]);
        let nl = execute_analysis(
            &AnalysisSpec::new(
                "cent",
                sheet.id.as_str(),
                AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                    profile_likelihood_ci: false,
                    ..NonlinearFitSpec::new("michaelis_menten")
                })),
            )
            .unwrap(),
            &sheet,
            &HookContext::default(),
        )
        .unwrap();
        assert_close(nl.lookup_scalar("Vmax", Some(0)).unwrap(), 100.0, 1e-6, &format!("Central MM {mode:?} Vmax"));
        assert_close(nl.lookup_scalar("Km", Some(0)).unwrap(), 2.5, 1e-6, &format!("Central MM {mode:?} Km"));
    }
}

#[test]
fn cb070_poisson_pre_summarized_and_row_means_match_raw_fisher_se_n_df() {
    use curvebook_doc::ReplicateFitMode;

    // 5 doses with 4 replicate Poisson counts per dose (exact CB-070 exponential_growth fixture).
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0];
    let counts: [[f64; 4]; 5] =
        [[3.0, 5.0, 4.0, 6.0], [7.0, 9.0, 6.0, 8.0], [13.0, 15.0, 14.0, 16.0], [26.0, 29.0, 24.0, 28.0], [49.0, 55.0, 47.0, 52.0]];

    let mut raw_xy = XyTable::new(SubcolumnMode::RawReplicates(4), 1, xs.len()).unwrap();
    let mut sum_xy = XyTable::new(SubcolumnMode::MeanSdN, 1, xs.len()).unwrap();
    for (r, (&x, reps)) in xs.iter().zip(counts.iter()).enumerate() {
        let m = reps.iter().sum::<f64>() / 4.0;
        let sd = (reps.iter().map(|&y| (y - m) * (y - m)).sum::<f64>() / 3.0).sqrt();
        raw_xy.x_cells[r] = vec![Cell::number(x)];
        raw_xy.data_sets[0].cells[r] = reps.iter().map(|&v| Cell::number(v)).collect();
        sum_xy.x_cells[r] = vec![Cell::number(x)];
        sum_xy.data_sets[0].cells[r] = vec![Cell::number(m), Cell::number(sd), Cell::number(4.0)];
    }

    let raw_sheet = DataSheet::new("raw-pois", "Raw Poisson", TableArchetype::Xy(raw_xy)).unwrap();
    let sum_sheet = DataSheet::new("sum-pois", "Sum Poisson", TableArchetype::Xy(sum_xy)).unwrap();

    let pois_se_spec =
        NonlinearFitSpec { method: FitMethod::PoissonDeviance, profile_likelihood_ci: false, ..NonlinearFitSpec::new("exponential_growth") };
    let raw_res = execute_analysis(
        &AnalysisSpec::new("r", "raw-pois", AnalysisKind::NonlinearRegression(Box::new(pois_se_spec.clone()))).unwrap(),
        &raw_sheet,
        &HookContext::default(),
    )
    .unwrap();
    let sum_res = execute_analysis(
        &AnalysisSpec::new("s", "sum-pois", AnalysisKind::NonlinearRegression(Box::new(pois_se_spec.clone()))).unwrap(),
        &sum_sheet,
        &HookContext::default(),
    )
    .unwrap();
    let rowmean_spec = NonlinearFitSpec { replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..pois_se_spec };
    let rowmean_res = execute_analysis(
        &AnalysisSpec::new("rm", "raw-pois", AnalysisKind::NonlinearRegression(Box::new(rowmean_spec))).unwrap(),
        &raw_sheet,
        &HookContext::default(),
    )
    .unwrap();

    let extract = |res: &curvebook_doc::ResultSheet| {
        let gof = res.tabs.iter().find(|t| t.id == "nonlinear_gof").unwrap();
        let gof_val = |lbl: &str| -> f64 {
            let idx = gof.row_labels.iter().position(|r| r == lbl).unwrap();
            gof.rows[idx][0].as_f64().unwrap()
        };
        let ptab = res.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
        let param_se = |name: &str| -> (f64, f64) {
            let idx = ptab.row_labels.iter().position(|r| r == name).unwrap();
            (ptab.rows[idx][0].as_f64().unwrap(), ptab.rows[idx][1].as_f64().unwrap())
        };
        (gof_val("Degrees of Freedom"), gof_val("Number of points analyzed"), param_se("Y0"), param_se("k"))
    };

    let (raw_df, raw_n, (raw_y0, raw_se_y0), (raw_k, raw_se_k)) = extract(&raw_res);
    let (sum_df, sum_n, (sum_y0, sum_se_y0), (sum_k, sum_se_k)) = extract(&sum_res);
    let (rm_df, rm_n, (rm_y0, rm_se_y0), (rm_k, rm_se_k)) = extract(&rowmean_res);

    assert_close(raw_df, 18.0, 1e-12, "raw Poisson df");
    assert_close(raw_n, 20.0, 1e-12, "raw Poisson n");
    assert_close(sum_df, raw_df, 1e-12, "Mean/SD/N Poisson df");
    assert_close(sum_n, raw_n, 1e-12, "Mean/SD/N Poisson n");
    assert_close(rm_df, raw_df, 1e-12, "RowMeansOnly Poisson df");
    assert_close(rm_n, raw_n, 1e-12, "RowMeansOnly Poisson n");

    for (tag, y0, se_y0, k, se_k) in [("Mean/SD/N", sum_y0, sum_se_y0, sum_k, sum_se_k), ("RowMeansOnly", rm_y0, rm_se_y0, rm_k, rm_se_k)] {
        assert_close(y0, raw_y0, 1e-8, &format!("{tag} Poisson Y0"));
        assert_close(k, raw_k, 1e-8, &format!("{tag} Poisson k"));
        assert_close(se_y0, raw_se_y0, 1e-8, &format!("{tag} Poisson SE(Y0)"));
        assert_close(se_k, raw_se_k, 1e-8, &format!("{tag} Poisson SE(k)"));
    }

    // Profile likelihood CIs (deviance ratio) also scale by N so Mean/SD/N and RowMeansOnly match raw CIs.
    let pois_prof_spec =
        NonlinearFitSpec { method: FitMethod::PoissonDeviance, profile_likelihood_ci: true, ..NonlinearFitSpec::new("exponential_growth") };
    let raw_prof = execute_analysis(
        &AnalysisSpec::new("rp", "raw-pois", AnalysisKind::NonlinearRegression(Box::new(pois_prof_spec.clone()))).unwrap(),
        &raw_sheet,
        &HookContext::default(),
    )
    .unwrap();
    let sum_prof = execute_analysis(
        &AnalysisSpec::new("sp", "sum-pois", AnalysisKind::NonlinearRegression(Box::new(pois_prof_spec))).unwrap(),
        &sum_sheet,
        &HookContext::default(),
    )
    .unwrap();
    let extract_ci = |res: &curvebook_doc::ResultSheet, pname: &str| -> (f64, f64) {
        let ptab = res.tabs.iter().find(|t| t.id == "nonlinear_parameters").unwrap();
        let idx = ptab.row_labels.iter().position(|r| r == pname).unwrap();
        let curvebook_doc::ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } =
            ptab.rows[idx][1]
        else {
            panic!("missing profile CI for {pname}");
        };
        (lo, hi)
    };
    for pname in ["Y0", "k"] {
        let (r_lo, r_hi) = extract_ci(&raw_prof, pname);
        let (s_lo, s_hi) = extract_ci(&sum_prof, pname);
        assert_close(s_lo, r_lo, 1e-6, &format!("Poisson profile CI lo {pname}"));
        assert_close(s_hi, r_hi, 1e-6, &format!("Poisson profile CI hi {pname}"));
    }
}

#[test]
fn cb071_observed_sd_row_mean_semantics_footnote_and_matrix_verdict() {
    use curvebook_doc::SummaryModeSemantics;

    // 1. Summary matrix explicitly labels ObservedSd weighting as RowMeanObservedSdWeights (not ParametricMoments).
    let row = summary_mode_matrix_rows().iter().find(|r| r.procedure == SummaryModeProcedure::NonlinearRegressionObservedSdWeighted).unwrap();
    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        assert_eq!(row.support_for(mode), Some(SummaryModeSupport::Supported(SummaryModeSemantics::RowMeanObservedSdWeights)));
    }

    // 2. When SD is uniform across rows and N = 1 (or single points), ObservedSd agrees exactly with WeightingScheme::None,
    //    and GOF footnotes explicitly disclose single-point row-mean weighting (n = rows rather than sum(N)).
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0];
    let ys = [2.9, 5.3, 6.8, 9.4, 10.1];
    let sds = [1.0; 5];
    let ns_one = [1.0; 5];
    let sheet_n1 = make_fit_sheet(TableKind::Xy, SubcolumnMode::MeanSdN, &xs, &ys, &sds, &ns_one);
    let unw = execute_analysis(
        &AnalysisSpec::new(
            "unw",
            sheet_n1.id.as_str(),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec { profile_likelihood_ci: false, ..NonlinearFitSpec::new("straight_line") })),
        )
        .unwrap(),
        &sheet_n1,
        &HookContext::default(),
    )
    .unwrap();
    let wsd = execute_analysis(
        &AnalysisSpec::new(
            "wsd",
            sheet_n1.id.as_str(),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                weighting: WeightingScheme::ObservedSd,
                profile_likelihood_ci: false,
                ..NonlinearFitSpec::new("straight_line")
            })),
        )
        .unwrap(),
        &sheet_n1,
        &HookContext::default(),
    )
    .unwrap();
    assert_close(wsd.lookup_scalar("Slope", Some(0)).unwrap(), unw.lookup_scalar("Slope", Some(0)).unwrap(), 1e-12, "equal SD n=1 slope");
    assert_close(wsd.lookup_scalar("YIntercept", Some(0)).unwrap(), unw.lookup_scalar("YIntercept", Some(0)).unwrap(), 1e-12, "equal SD n=1 int");
    let gof = wsd.tabs.iter().find(|t| t.id == "nonlinear_gof").unwrap();
    assert!(
        gof.footnotes.iter().any(|f| f.contains("single observation") && f.contains("rather than sum(N)")),
        "ObservedSd GOF footnote should clarify row-mean weighting semantics: {:?}",
        gof.footnotes
    );
}

#[test]
fn polynomial_auc_centered_under_custom_plot_bounds() {
    use curvebook_doc::{Cell, DataSheet, TableArchetype, XyTable};

    // CB-218: y = 2 + 0.05 * (x - offset)^6 at 10 consecutive integer points offset + 0..=9.
    // Exact integral over [0, 9]: 2 * 9 + 0.05 * 9^7 / 7 = 18 + 0.05 * 4_782_969 / 7 = 34_182.06428571429.
    let exact_auc = 18.0 + 0.05 * 9.0_f64.powi(7) / 7.0;

    for &offset in &[0.0_f64, 1.7e9_f64] {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
        for i in 0..10 {
            let t = i as f64;
            let x = offset + t;
            let y = 2.0 + 0.05 * t.powi(6);
            xy.set_x_cell(i, Cell::number(x)).unwrap();
            xy.data_sets[0].cells[i][0] = Cell::number(y);
        }
        let sheet = DataSheet::new("poly6", "Poly6", TableArchetype::Xy(xy)).unwrap();

        let base_spec = NonlinearFitSpec { profile_likelihood_ci: false, ..NonlinearFitSpec::new("polynomial_6") };
        let res_default = execute_analysis(
            &AnalysisSpec::new("d", "poly6", AnalysisKind::NonlinearRegression(Box::new(base_spec.clone()))).unwrap(),
            &sheet,
            &HookContext::default(),
        )
        .unwrap();
        let res_same_bounds = execute_analysis(
            &AnalysisSpec::new(
                "s",
                "poly6",
                AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                    plot_x_min: Some(offset),
                    plot_x_max: Some(offset + 9.0),
                    ..base_spec.clone()
                })),
            )
            .unwrap(),
            &sheet,
            &HookContext::default(),
        )
        .unwrap();
        let res_wider_bounds = execute_analysis(
            &AnalysisSpec::new(
                "w",
                "poly6",
                AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                    plot_x_min: Some(offset - 2.0),
                    plot_x_max: Some(offset + 11.0),
                    ..base_spec
                })),
            )
            .unwrap(),
            &sheet,
            &HookContext::default(),
        )
        .unwrap();

        for (tag, res) in [("default", &res_default), ("same_bounds", &res_same_bounds), ("wider_bounds", &res_wider_bounds)] {
            let auc = res.lookup_scalar("AUC (fitted curve)", Some(0)).unwrap();
            assert!(auc.is_finite(), "offset={offset:.1e} {tag}: AUC not finite: {auc}");
            assert_close(auc, exact_auc, 1e-4, &format!("offset={offset:.1e} {tag} polynomial_6 AUC"));
        }
    }
}

#[test]
fn poisson_row_means_preserves_overdispersion_and_aicc() {
    use curvebook_doc::{Cell, DataSheet, ReplicateFitMode, TableArchetype, XyTable};

    // CB-231: overdispersed Poisson counts at X = 0..5.
    let pairs: [(f64, [f64; 2]); 6] =
        [(0.0, [0.0, 8.0]), (1.0, [0.0, 14.0]), (2.0, [1.0, 23.0]), (3.0, [2.0, 38.0]), (4.0, [3.0, 63.0]), (5.0, [5.0, 105.0])];
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 6).unwrap();
    for (r, &(x, [y0, y1])) in pairs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y0);
        xy.data_sets[0].cells[r][1] = Cell::number(y1);
    }
    let sheet = DataSheet::new("pois-od", "Poisson Overdispersed", TableArchetype::Xy(xy)).unwrap();

    let ind_spec = NonlinearFitSpec {
        method: FitMethod::PoissonDeviance,
        profile_likelihood_ci: false,
        replicate_fit_mode: ReplicateFitMode::IndividualReplicates,
        ..NonlinearFitSpec::new("exponential_growth")
    };
    let rm_spec = NonlinearFitSpec { replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..ind_spec.clone() };

    let ind_res = execute_analysis(
        &AnalysisSpec::new("ind", "pois-od", AnalysisKind::NonlinearRegression(Box::new(ind_spec))).unwrap(),
        &sheet,
        &HookContext::default(),
    )
    .unwrap();
    let rm_res = execute_analysis(
        &AnalysisSpec::new("rm", "pois-od", AnalysisKind::NonlinearRegression(Box::new(rm_spec))).unwrap(),
        &sheet,
        &HookContext::default(),
    )
    .unwrap();

    let gof_val = |res: &curvebook_doc::ResultSheet, lbl: &str| -> f64 {
        let gof = res.tabs.iter().find(|t| t.id == "nonlinear_gof").unwrap();
        let idx = gof.row_labels.iter().position(|r| r == lbl).unwrap();
        gof.rows[idx][0].as_f64().unwrap()
    };

    for metric in ["Poisson Deviance", "Poisson Dispersion (phi)", "Poisson Deviance Pseudo-R squared", "AICc", "BIC"] {
        let v_ind = gof_val(&ind_res, metric);
        let v_rm = gof_val(&rm_res, metric);
        assert_close(v_rm, v_ind, 1e-8, &format!("RowMeansOnly vs IndividualReplicates {metric}"));
    }
    // Check against R 4.6.1 reference values from CB-231:
    assert_close(gof_val(&rm_res, "Poisson Deviance"), 273.9656, 1e-3, "Poisson Deviance vs R");
    assert_close(gof_val(&rm_res, "Poisson Dispersion (phi)"), 22.0006, 1e-3, "Poisson Dispersion vs R");
}

#[test]
fn poisson_row_means_rejects_negative_raw_count_and_accepts_excluded() {
    use curvebook_doc::{Cell, DataSheet, ReplicateFitMode, TableArchetype, XyTable};

    // CB-232: first count is -2 paired with 8 (row mean = +3 > 0).
    let pairs: [(f64, [f64; 2]); 6] =
        [(0.0, [-2.0, 8.0]), (1.0, [0.0, 14.0]), (2.0, [1.0, 23.0]), (3.0, [2.0, 38.0]), (4.0, [3.0, 63.0]), (5.0, [5.0, 105.0])];
    let mut xy_neg = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 6).unwrap();
    for (r, &(x, [y0, y1])) in pairs.iter().enumerate() {
        xy_neg.set_x_cell(r, Cell::number(x)).unwrap();
        xy_neg.data_sets[0].cells[r][0] = Cell::number(y0);
        xy_neg.data_sets[0].cells[r][1] = Cell::number(y1);
    }
    let sheet_neg = DataSheet::new("pois-neg", "Poisson Neg", TableArchetype::Xy(xy_neg.clone())).unwrap();
    let rm_spec = NonlinearFitSpec {
        method: FitMethod::PoissonDeviance,
        profile_likelihood_ci: false,
        replicate_fit_mode: ReplicateFitMode::RowMeansOnly,
        ..NonlinearFitSpec::new("exponential_growth")
    };
    let err = execute_analysis(
        &AnalysisSpec::new("rm-neg", "pois-neg", AnalysisKind::NonlinearRegression(Box::new(rm_spec.clone()))).unwrap(),
        &sheet_neg,
        &HookContext::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("non-negative counts"), "expected non-negative counts rejection under RowMeansOnly, got: {err}");

    // Explicitly excluding the negative cell allows the fit to succeed cleanly.
    xy_neg.data_sets[0].cells[0][0] = Cell::excluded_number(-2.0);
    let sheet_excl = DataSheet::new("pois-excl", "Poisson Excl", TableArchetype::Xy(xy_neg)).unwrap();
    let ok = execute_analysis(
        &AnalysisSpec::new("rm-excl", "pois-excl", AnalysisKind::NonlinearRegression(Box::new(rm_spec))).unwrap(),
        &sheet_excl,
        &HookContext::default(),
    )
    .unwrap();
    assert!(ok.fitted_curves.iter().all(|fc| fc.converged));
}

#[test]
fn resolved_membership_distinguishes_two_fits_summary_only_and_stale_results() {
    use curvebook_doc::{
        CountingUnit, LinearRegressionSpec, MembershipIdentityState, MembershipMismatch, MembershipResultState, ProjectDocument, ResolvedMembership,
        ResultStatus,
    };

    // 1. Two different fits on the exact same 10-row XY selection with 2 exclusions.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    for (r, (x, y)) in [(1.0, 4.0), (2.0, 6.0), (3.0, -2.0), (4.0, -1.0), (5.0, 0.0), (6.0, 2.0), (7.0, 4.0), (8.0, 6.0), (9.0, 8.0), (10.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = if r < 2 { Cell::excluded_number(y) } else { Cell::number(y) };
    }
    let ds = DataSheet::new("xy-two-fits", "Responses", TableArchetype::Xy(xy)).unwrap();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).unwrap();

    let fit_full = execute_analysis(
        &AnalysisSpec::new("fit-full", "xy-two-fits", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
        &ds,
        &HookContext::default(),
    )
    .unwrap();
    let fit_range = execute_analysis(
        &AnalysisSpec::new(
            "fit-range",
            "xy-two-fits",
            AnalysisKind::LinearRegression(LinearRegressionSpec { x_range_filter: Some((Some(4.0), Some(9.0))), ..LinearRegressionSpec::default() }),
        )
        .unwrap(),
        &ds,
        &HookContext::default(),
    )
    .unwrap();

    let m_full = ResolvedMembership::resolve_for_result(&fit_full, &doc);
    let m_range = ResolvedMembership::resolve_for_result(&fit_range, &doc);
    assert_eq!(m_full.recorded_rows, Some(10));
    assert_eq!(m_range.recorded_rows, Some(10));
    assert_eq!(m_full.counting_unit, CountingUnit::FittedObservations);
    assert_eq!(m_full.identities, MembershipIdentityState::Unavailable);
    assert_eq!(m_full.accounting.map(|a| (a.analyzed, a.omitted_excluded, a.omitted_out_of_range)), Some((8, 2, 0)));
    assert_eq!(m_range.accounting.map(|a| (a.analyzed, a.omitted_excluded, a.omitted_out_of_range)), Some((6, 2, 2)));
    let diff = m_full.reconcile_counts(&m_range).unwrap();
    assert_eq!(diff.analyzed_delta, 2);
    assert_eq!(diff.omitted_delta, -2);

    // 2. Stale result hides accounting.
    let mut stale = fit_full;
    stale.status = ResultStatus::Dirty;
    let m_stale = ResolvedMembership::resolve_for_result(&stale, &doc);
    assert_eq!(m_stale.result_state, MembershipResultState::Stale);
    assert_eq!(m_stale.accounting, None);

    // 3. Summary-only table classifies counting unit as SummaryValues and refuses subtraction vs raw fit.
    let mut sum_xy = XyTable::new(SubcolumnMode::MeanSdN, 1, 4).unwrap();
    for (r, (x, m, sd, n)) in [(1.0, 2.0, 0.2, 3.0), (2.0, 4.0, 0.3, 3.0), (3.0, 6.0, 0.4, 3.0), (4.0, 8.0, 0.3, 3.0)].into_iter().enumerate() {
        sum_xy.x_cells[r][0] = Cell::number(x);
        sum_xy.data_sets[0].cells[r] = vec![Cell::number(m), Cell::number(sd), Cell::number(n)];
    }
    let sum_ds = DataSheet::new("xy-sum", "Summary", TableArchetype::Xy(sum_xy)).unwrap();
    doc.add_data_sheet(sum_ds.clone()).unwrap();
    let fit_sum = execute_analysis(
        &AnalysisSpec::new("fit-sum", "xy-sum", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
        &sum_ds,
        &HookContext::default(),
    )
    .unwrap();
    let m_sum = ResolvedMembership::resolve_for_result(&fit_sum, &doc);
    assert!(m_sum.summary_only);
    assert_eq!(m_sum.counting_unit, CountingUnit::SummaryValues);
    assert!(matches!(m_range.reconcile_counts(&m_sum), Err(MembershipMismatch::UnitMismatch { .. })));
}
