//! Generated `honest-methods` guard tests for `LinearRegression`, `SimpleLogisticRegression`,
//! `BlandAltman`, `PassingBablok`, `FitSplineLowess`, and `GeneralizedLinearModel`.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BlandAltmanSpec, Cell, ConfidenceLevel, DataSheet, DemingErrorSpec, FormulaTerm, GlmDispersionMode, GlmFamily,
    GlmSpec, GlmWeightSpec, LinearRegressionSpec, LowessPreset, ModelFormulaSpec, PassingBablokSpec, RegressionCiMethod, ReplicateFitMode,
    ResultSheet, ResultStatus, SheetId, SimpleLogisticSpec, SplineLowessMethod, SplineLowessSpec, SubcolumnMode, TableArchetype, VariableRole,
    WeightingScheme, XColumnMode, XyTable,
};

use super::{
    SeededGen, assert_no_violations, build_mv_sheet, check_universal_honesty, doc_session, exec_spec, fetch_plain_reports, methods_prose_only,
    push_if_missing, push_if_present, tab_by_id, tab_col_texts, tab_has_footnote_containing, tab_has_text_cell,
};
use crate::common::{xy_rep_sheet, xy_sheet};

fn make_linear_and_curve_sheets(rng: &mut SeededGen) -> Vec<DataSheet> {
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let ya: Vec<f64> = xs.iter().map(|&x| 3.2 + 2.1 * x + rng.jitter(0.35)).collect();
    let yb: Vec<f64> = xs.iter().map(|&x| 1.5 + 1.8 * x + rng.jitter(0.35)).collect();
    let ds_lin = xy_sheet("xy-lin", "Linear Assay", "Dose", &xs, &[("AssayA", &ya), ("AssayB", &yb)]);

    // Replicate XY with X replicates too for Deming duplicates + RowMeansOnly.
    let mut dup_xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 8).expect("dup xy");
    dup_xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) };
    dup_xy.x_cells = vec![vec![Cell::empty(); 2]; 8].into();
    dup_xy.x_title = String::from("RefMethod");
    dup_xy.data_sets[0].title = String::from("TestMethod");
    for r in 0..8 {
        let base = 10.0 + (r as f64) * 5.0;
        dup_xy.x_cells[r][0] = Cell::number(base + rng.jitter(0.4));
        dup_xy.x_cells[r][1] = Cell::number(base + rng.jitter(0.4));
        dup_xy.data_sets[0].cells[r][0] = Cell::number(1.05 * base + 1.2 + rng.jitter(0.6));
        dup_xy.data_sets[0].cells[r][1] = Cell::number(1.05 * base + 1.2 + rng.jitter(0.6));
    }
    let ds_dup = DataSheet::new(SheetId::new("xy-dup"), "Duplicate Pairs", TableArchetype::Xy(dup_xy)).expect("dup sheet");

    let mut rep_rows: Vec<Vec<f64>> = Vec::new();
    for &x in &xs {
        let mu = 2.0 + 1.5 * x;
        rep_rows.push(vec![mu + rng.jitter(0.4), mu + rng.jitter(0.4), mu + rng.jitter(0.4)]);
    }
    let rep_slices: Vec<&[f64]> = rep_rows.iter().map(Vec::as_slice).collect();
    let ds_rep = xy_rep_sheet("xy-rep", "Replicate Linear", "Conc", &xs, &[("Signal", &rep_slices)]);

    // Simple logistic: normal overlapping vs complete separation.
    let xs_log: Vec<f64> = (1..=16).map(|i| i as f64).collect();
    let y_log_ok = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    let y_log_sep = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let ds_log_ok = xy_sheet("xy-log-ok", "Binary Outcome", "Biomarker", &xs_log, &[("Response", &y_log_ok)]);
    let ds_log_sep = xy_sheet("xy-log-sep", "Separated Outcome", "Biomarker", &xs_log, &[("Response", &y_log_sep)]);

    // Single-Y XY for Bland-Altman X vs Y0.
    let ds_ba_1y = xy_sheet("xy-ba1", "Single-Y Agreement", "GoldStd", &xs, &[("NewAssay", &ya)]);

    // Spline/LOWESS nonlinear wavy dataset (24 points so LOWESS >= 20 recommendation holds, plus 10-pt short set).
    let xs_sp: Vec<f64> = (0..24).map(|i| (i as f64) * 0.5).collect();
    let ys_sp: Vec<f64> = xs_sp.iter().map(|&x| 10.0 + 4.0 * (x * 0.6).sin() + 0.3 * x + rng.jitter(0.25)).collect();
    let ds_sp = xy_sheet("xy-sp", "Spline Curve", "Time", &xs_sp, &[("Trace", &ys_sp)]);

    vec![ds_lin, ds_dup, ds_rep, ds_log_ok, ds_log_sep, ds_ba_1y, ds_sp]
}

#[test]
fn honest_models_linear_deming_logistic_ba_pb_and_spline_lowess() {
    let mut rng = SeededGen::new(0x5245_4701);
    let mut session = doc_session("Honest Regression & Agreement", make_linear_and_curve_sheets(&mut rng));
    let mut violations = Vec::new();

    // 1. LinearRegression: OLS variants + Deming variants.
    let lin_cases: Vec<(&str, &str, LinearRegressionSpec, f64)> = vec![
        ("lin-ols-default", "xy-lin", LinearRegressionSpec::default(), 95.0),
        (
            "lin-ols-origin-90",
            "xy-lin",
            LinearRegressionSpec { force_through_origin: true, confidence_bands: true, working_hotelling_bands: true, ..Default::default() },
            90.0,
        ),
        (
            "lin-ols-fixed-pt",
            "xy-lin",
            LinearRegressionSpec {
                fixed_point: Some((1.0, 5.0)),
                prediction_bands: true,
                extend_line_to_x_intercept: true,
                x_range_filter: Some((Some(1.0), Some(9.0))),
                ..Default::default()
            },
            95.0,
        ),
        (
            "lin-ols-std-add-99",
            "xy-lin",
            LinearRegressionSpec { standard_addition: true, confidence_bands: false, working_hotelling_bands: true, ..Default::default() },
            99.0,
        ),
        ("lin-ols-row-means", "xy-rep", LinearRegressionSpec { replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..Default::default() }, 95.0),
        (
            "lin-deming-equal",
            "xy-lin",
            LinearRegressionSpec { deming_model_ii: true, deming_error: DemingErrorSpec::EqualError, ..Default::default() },
            95.0,
        ),
        (
            "lin-deming-sds",
            "xy-lin",
            LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::StandardDeviations { sd_x: 0.4, sd_y: 0.8 },
                ..Default::default()
            },
            95.0,
        ),
        (
            "lin-deming-ratio",
            "xy-lin",
            LinearRegressionSpec { deming_model_ii: true, deming_error: DemingErrorSpec::VarianceRatio { lambda: 2.5 }, ..Default::default() },
            99.0,
        ),
        ("lin-deming-dups", "xy-dup", LinearRegressionSpec { deming_model_ii: true, deming_error_from_duplicates: true, ..Default::default() }, 95.0),
    ];

    for (id, src, lspec, conf_pct) in lin_cases {
        let mut spec = AnalysisSpec::new(id, src, AnalysisKind::LinearRegression(lspec)).expect("lin spec");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let is_legacy_inapplicable = !lspec.confidence_bands && lspec.working_hotelling_bands;
        let (sheet, reports) = if is_legacy_inapplicable {
            let (mut legacy_session, s) = super::exec_legacy_saved_spec(&mut session, &spec);
            let r = fetch_plain_reports(&mut legacy_session, id);
            (s, r)
        } else {
            let s = exec_spec(&mut session, &spec);
            let r = fetch_plain_reports(&mut session, id);
            (s, r)
        };
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            if lspec.deming_model_ii {
                push_if_missing(&mut violations, id, scope, txt, "Deming", "Deming regression must name Deming");
                push_if_present(&mut violations, id, scope, txt, "Ordinary least-squares", "Deming must not claim OLS");
                if lspec.deming_error_from_duplicates {
                    push_if_missing(&mut violations, id, scope, txt, "Dahlberg", "Deming duplicates must name Dahlberg repeatability");
                }
            } else {
                push_if_missing(&mut violations, id, scope, txt, "Ordinary least-squares", "OLS must name ordinary least squares");
                if lspec.effective_fixed_point() == Some((0.0, 0.0)) {
                    push_if_missing(&mut violations, id, scope, txt, "origin", "forced-origin OLS must state origin constraint");
                    push_if_present(
                        &mut violations,
                        id,
                        scope,
                        txt,
                        "slopes and intercepts",
                        "forced-origin OLS must not claim ANCOVA of intercepts",
                    );
                    if lspec.standard_addition {
                        push_if_present(
                            &mut violations,
                            id,
                            scope,
                            txt,
                            "with Fieller CI",
                            "forced-origin standard-addition must not claim Fieller CI",
                        );
                    }
                } else if lspec.fixed_point.is_some() {
                    push_if_missing(&mut violations, id, scope, txt, "fixed point", "fixed-point OLS must state fixed point");
                    push_if_present(&mut violations, id, scope, txt, "ANCOVA", "non-origin fixed-point OLS must not claim ANCOVA");
                }
                if lspec.standard_addition {
                    push_if_missing(&mut violations, id, scope, txt, "standard-addition", "standard-addition OLS must mention standard addition");
                }
                if !lspec.confidence_bands {
                    push_if_present(
                        &mut violations,
                        id,
                        scope,
                        txt,
                        "Working-Hotelling",
                        "disabled confidence_bands must not claim Working-Hotelling bands",
                    );
                } else if lspec.working_hotelling_bands {
                    push_if_missing(&mut violations, id, scope, txt, "Working-Hotelling", "Working-Hotelling bands must be named");
                }
            }
        }
    }

    // 2. SimpleLogisticRegression (normal + complete separation + non-default cutoff/confidence).
    let log_cases = [
        ("slog-ok", "xy-log-ok", SimpleLogisticSpec { classification_cutoff: 0.35, confidence_bands: true, ..Default::default() }, 95.0),
        ("slog-sep", "xy-log-sep", SimpleLogisticSpec { classification_cutoff: 0.5, confidence_bands: false, ..Default::default() }, 99.0),
    ];
    for (id, src, sl_spec, conf_pct) in log_cases {
        let mut spec = AnalysisSpec::new(id, src, AnalysisKind::SimpleLogisticRegression(sl_spec)).expect("slog spec");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        // If separation caused profile-likelihood CIs to be unavailable/omitted on the ResultSheet,
        // methods prose must NOT unconditionally claim profile-likelihood CIs were reported!
        let sep_flagged = sheet.lookup_scalar("Converged", None).is_some_and(|v| v == 0.0)
            || sheet.tabs.iter().any(|t| tab_has_footnote_containing(t, "separation"));
        let params_have_ci =
            sheet.tabs.iter().any(|t| t.kind == curvebook_doc::ResultTabKind::ParametersAndConfidenceIntervals && super::tab_has_any_ci_cell(t));
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, "logistic regression", "SimpleLogistic must name logistic regression");
            if sep_flagged && !params_have_ci {
                push_if_present(
                    &mut violations,
                    id,
                    scope,
                    txt,
                    "included asymptotic standard errors, Wald Z-tests, likelihood-ratio G^2 test against the intercept-only null, asymmetrical profile-likelihood confidence intervals",
                    "separated SimpleLogistic without finite CIs must not claim profile-likelihood CIs were computed",
                );
            } else if !sep_flagged {
                push_if_present(
                    &mut violations,
                    id,
                    scope,
                    txt,
                    "Separation or collinearity (",
                    "healthy non-separated SimpleLogistic must NOT falsely claim separation (F31)",
                );
                push_if_missing(
                    &mut violations,
                    id,
                    scope,
                    txt,
                    "apparent in-sample ROC AUC (inferential DeLong CI and P omitted)",
                    "healthy SimpleLogistic must honestly report apparent in-sample ROC AUC without inferential DeLong CI/P",
                );
            }
        }
    }

    // 3. BlandAltman (difference vs percent, X-vs-Y vs Y-vs-Y, 90% and 99% LoA CI).
    let ba_cases = [
        (
            "ba-diff-yy-95",
            "xy-lin",
            BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, xy_compare_x_vs_y: Some(false), ..Default::default() },
            95.0,
            "AssayA",
            "AssayB",
        ),
        (
            "ba-pct-yy-99",
            "xy-lin",
            BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: true, xy_compare_x_vs_y: Some(false), ..Default::default() },
            99.0,
            "AssayA",
            "AssayB",
        ),
        (
            "ba-diff-xy-90",
            "xy-ba1",
            BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, xy_compare_x_vs_y: Some(true), ..Default::default() },
            90.0,
            "GoldStd",
            "NewAssay",
        ),
    ];
    for (id, src, ba_spec, conf_pct, lbl_a, lbl_b) in ba_cases {
        let mut spec = AnalysisSpec::new(id, src, AnalysisKind::BlandAltman(ba_spec)).expect("ba spec");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, lbl_a, "Bland-Altman must name method A");
            push_if_missing(&mut violations, id, scope, txt, lbl_b, "Bland-Altman must name method B");
            if ba_spec.percent_difference {
                push_if_missing(&mut violations, id, scope, txt, "percentage differences", "percent BA must state percentage differences");
            } else {
                push_if_missing(&mut violations, id, scope, txt, "raw paired differences", "raw BA must state raw paired differences");
            }
        }
    }

    // 4. PassingBablok (on XY and non-default confidence).
    for (id, conf_pct) in [("pb-95", 95.0), ("pb-99", 99.0)] {
        let mut spec = AnalysisSpec::new(id, "xy-lin", AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).expect("pb spec");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, "Passing-Bablok", "PB must name Passing-Bablok");
            push_if_missing(&mut violations, id, scope, txt, "against the fitted regression line", "PB CUSUM must be against fitted line");
            push_if_present(&mut violations, id, scope, txt, "against the identity line", "PB CUSUM must not say identity line");
        }
    }

    // 5. FitSplineLowess (all 5 methods + smoothing df/knots + LOWESS preset/custom + vertex count honesty).
    let spline_cases: Vec<(&str, SplineLowessSpec, &str)> = vec![
        (
            "sp-cubic",
            SplineLowessSpec { method: SplineLowessMethod::NaturalCubicSpline, emit_curve_coordinates_tab: true, ..Default::default() },
            "natural cubic spline",
        ),
        ("sp-akima", SplineLowessSpec { method: SplineLowessMethod::AkimaSubspline, ..Default::default() }, "Akima subspline"),
        (
            "sp-smooth-df",
            SplineLowessSpec { method: SplineLowessMethod::SmoothingSpline, smoothing_df: Some(6.0), ..Default::default() },
            "df = 6.000",
        ),
        (
            "sp-smooth-df-clamped",
            SplineLowessSpec {
                method: SplineLowessMethod::SmoothingSpline,
                smoothing_df: Some(50.0),
                plot_x_min: Some(1.0),
                plot_x_max: Some(10.0),
                ..Default::default()
            },
            "exact interpolating cubic spline limit",
        ),
        (
            "sp-smooth-knots",
            SplineLowessSpec { method: SplineLowessMethod::SmoothingSpline, smoothing_knots: Some(8), ..Default::default() },
            "8 effective knots",
        ),
        (
            "sp-lowess-fine",
            SplineLowessSpec {
                method: SplineLowessMethod::Lowess,
                lowess_preset: LowessPreset::Fine,
                lowess_robustness_iters: 2,
                segment_count: 50,
                ..Default::default()
            },
            "Fine",
        ),
        (
            "sp-lowess-custom",
            SplineLowessSpec { method: SplineLowessMethod::Lowess, lowess_fraction: Some(0.4), segment_count: 200, ..Default::default() },
            "0.400",
        ),
        ("sp-p2p", SplineLowessSpec { method: SplineLowessMethod::PointToPoint, segment_count: 150, ..Default::default() }, "point-to-point"),
    ];
    for (id, sp_spec, needle) in spline_cases {
        let spec = AnalysisSpec::new(id, "xy-sp", AnalysisKind::FitSplineLowess(sp_spec.clone())).expect("spline spec");
        let sheet = exec_spec(&mut session, &spec);
        let reports = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet, &reports, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
            push_if_missing(&mut violations, id, scope, txt, needle, "FitSplineLowess must name executed method/parameter");
        }
        // Check executed vertex count vs reported vertex count when LOWESS enforces >= 4 * N.
        if let Some(curve) = sheet.fitted_curves.first() {
            let actual_pts = curve.points.len();
            if sp_spec.method == SplineLowessMethod::Lowess && actual_pts > sp_spec.segment_count {
                let wrong_claim = format!("configured to {} vertices", sp_spec.segment_count);
                // Acceptable only if text also clarifies >= 4 * N floor, which it does; verify floor is mentioned.
                for (scope, txt) in [("full", methods_prose_only(&reports.full_plain)), ("methods", reports.methods_plain.as_str())] {
                    if txt.contains(&wrong_claim) && !txt.contains("4 * N") {
                        violations.push(format!(
                            "[{id}][{scope}] claimed {} vertices without noting 4*N floor (actual={actual_pts})",
                            sp_spec.segment_count
                        ));
                    }
                }
            }
        }
    }

    assert_no_violations("honest_models_linear_ba_pb_spline", &violations);
}

fn make_glm_sheets(rng: &mut SeededGen) -> Vec<DataSheet> {
    let n = 24_usize;
    let mut y_lin = Vec::with_capacity(n);
    let mut y_bin = Vec::with_capacity(n);
    let mut y_bin_sep = Vec::with_capacity(n);
    let mut y_pois = Vec::with_capacity(n);
    let mut y_nb_od = Vec::with_capacity(n);
    let mut x1 = Vec::with_capacity(n);
    let mut x2 = Vec::with_capacity(n);
    let mut x_collinear = Vec::with_capacity(n);
    let mut w_col = Vec::with_capacity(n);
    let mut grp = Vec::with_capacity(n);

    for i in 0..n {
        let a = 1.0 + (i as f64) * 0.5;
        let b = ((i * 7 + 3) % 11) as f64 * 0.4 + 0.5;
        let is_treat = i % 2 == 1;
        let treat_num = if is_treat { 1.0 } else { 0.0 };

        x1.push(Cell::number(a));
        x2.push(Cell::number(b));
        // Exact linear combination of x1 and x2 to force collinear/aliased predictor detection!
        x_collinear.push(Cell::number(2.0 * a + 3.0 * b));
        w_col.push(Cell::number(1.0 + (i % 4) as f64 * 0.5));
        grp.push(Cell::text(if is_treat { "Treated" } else { "Control" }));

        y_lin.push(Cell::number(4.0 + 1.8 * a - 0.7 * b + 0.25 * a * b + 2.5 * treat_num + rng.jitter(0.6)));

        // Non-separated binary outcome.
        let p = 1.0 / (1.0 + (-(-2.2 + 0.35 * a + 0.25 * b + 0.4 * treat_num)).exp());
        let ev = if rng.next_unit() < p || (i >= 18 && i % 3 != 0) { 1.0 } else { 0.0 };
        y_bin.push(Cell::number(ev));
        // Completely separated binary outcome on x1.
        y_bin_sep.push(Cell::number(if i < n / 2 { 0.0 } else { 1.0 }));

        // Equidispersed-ish small counts (often hits NB2 Poisson limit or close to it).
        let mu_p = (0.6 + 0.14 * a + 0.1 * b).exp();
        let cnt_p = (mu_p + rng.jitter(mu_p.sqrt() * 0.4)).max(0.0).round();
        y_pois.push(Cell::number(cnt_p));

        // Strongly overdispersed counts for Negative Binomial NB2.
        let mult = if i % 3 == 0 {
            0.35
        } else if i % 3 == 1 {
            1.0
        } else {
            2.4
        };
        let cnt_nb = (mu_p * mult).max(0.0).round();
        y_nb_od.push(Cell::number(cnt_nb));
    }

    // Cols: 0=Y_lin, 1=Y_bin, 2=Y_bin_sep, 3=Y_pois, 4=Y_nb, 5=X1, 6=X2, 7=X_collinear, 8=Weight, 9=Arm
    let ds = build_mv_sheet(
        "mv-glm",
        "GLM Cohort",
        &[
            ("Y_lin", None, y_lin),
            ("Y_bin", None, y_bin),
            ("Y_bin_sep", None, y_bin_sep),
            ("Y_pois", None, y_pois),
            ("Y_nb", None, y_nb_od),
            ("X1", None, x1),
            ("X2", None, x2),
            ("X_collinear", None, x_collinear),
            ("Weight", None, w_col),
            ("Arm", Some(VariableRole::Categorical), grp),
        ],
    );
    vec![ds]
}

fn check_glm_logistic_separation_honesty(case_label: &str, glm: &GlmSpec, sheet: &ResultSheet, full_m: &str, ms: &str, violations: &mut Vec<String>) {
    if glm.family != GlmFamily::Logistic {
        return;
    }
    let has_real_separation = tab_by_id(sheet, "glm-logistic-params").is_some_and(|t| {
        t.footnotes.iter().any(|f| {
            let fl = f.to_ascii_lowercase();
            fl.contains("separation") && !fl.contains("without separation")
        })
    }) || sheet.checklist.iter().any(|c| {
        let exp = c.explanation.to_ascii_lowercase();
        c.status != curvebook_doc::ChecklistStatus::Info
            && c.assumption.to_ascii_lowercase().contains("separation")
            && exp.contains("separation")
            && !exp.contains("without separation")
    });
    if has_real_separation {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            if !txt.to_ascii_lowercase().contains("separation") {
                violations.push(format!(
                    "[{case_label}][{scope}][glm_logistic_separation] Logistic GLM detected separation (ridge safeguard applied) on ResultSheet, but methods prose omits separation disclosure:\n{txt}"
                ));
            }
        }
    } else {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "ridge-penalized",
                "F61 healthy Logistic GLM must not claim separation ridge safeguard",
            );
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "separation was detected",
                "F61 healthy Logistic GLM must not claim separation was detected",
            );
        }
    }
}

fn check_glm_honesty(case_label: &str, glm: &GlmSpec, sheet: &ResultSheet, reports: &super::RenderedReports, violations: &mut Vec<String>) {
    check_universal_honesty(case_label, sheet, reports, violations);
    if sheet.status != ResultStatus::UpToDate {
        return;
    }

    let full_m = methods_prose_only(&reports.full_plain);
    let ms = reports.methods_plain.as_str();

    // 1. Aliased / dropped collinear predictor disclosure!
    let aliased_in_sheet = tab_by_id(sheet, "glm-linear-params").is_some_and(|t| tab_has_text_cell(t, "Aliased"))
        || sheet.checklist.iter().any(|c| c.assumption.to_ascii_lowercase().contains("aliased"));
    if aliased_in_sheet {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            let lower = txt.to_ascii_lowercase();
            let discloses_aliasing = lower.contains("aliased")
                || lower.contains("rank-deficient")
                || lower.contains("linearly dependent")
                || lower.contains("exact linear dependence")
                || lower.contains("dropped from estimation")
                || lower.contains("omitted from estimation");
            if !discloses_aliasing {
                violations.push(format!(
                    "[{case_label}][{scope}][glm_aliased] result sheet dropped/aliased collinear predictor(s), but methods prose omits aliasing/rank-deficiency disclosure:\n{txt}"
                ));
            }
        }
    }

    // 2. Non-nested / non-estimable nested comparison disclosure!
    if let Some(nc_tab) = tab_by_id(sheet, "glm-nested-comparison") {
        let nested_stat_non_finite =
            sheet.scalars.iter().any(|sc| (sc.key == "Nested F" || sc.key == "Nested LRT P") && sc.data_set_index.is_none() && !sc.value.is_finite())
                || nc_tab.row_labels.iter().zip(&nc_tab.rows).any(|(lbl, row)| {
                    matches!(lbl.as_str(), "Extra-SS F" | "LRT chi-square" | "Quasi-F statistic")
                        && !matches!(row.first(), Some(curvebook_doc::ResultCell::Number { value, .. }) if value.is_finite())
                });
        if tab_has_footnote_containing(nc_tab, "omitted") || nested_stat_non_finite {
            for (scope, txt) in [("full", full_m), ("methods", ms)] {
                let lower = txt.to_ascii_lowercase();
                let discloses_omission = lower.contains("omitted because")
                    || lower.contains("not nested")
                    || lower.contains("non-nested")
                    || lower.contains("lrt omitted")
                    || lower.contains("f-test omitted");
                if !discloses_omission || lower.contains("nested model comparison tested a reduced formula") {
                    violations.push(format!(
                        "[{case_label}][{scope}][glm_non_nested] glm-nested-comparison omitted the nested F/LRT test (footnote: {:?}), but methods prose failed to disclose omission or claimed it ran:\n{txt}",
                        nc_tab.footnotes
                    ));
                }
            }
        }
    }

    // 2b. F61 converse guard: healthy non-separated Logistic GLM must NEVER falsely claim separation / ridge safeguard!
    check_glm_logistic_separation_honesty(case_label, glm, sheet, full_m, ms, violations);

    // 3. Profile vs Wald CI honesty from `glm-*-ratios` tab `CI method` column!
    let ratios_tab_id = match glm.family {
        GlmFamily::Logistic => Some("glm-logistic-ratios"),
        GlmFamily::Poisson => Some("glm-poisson-ratios"),
        GlmFamily::NegativeBinomial => Some("glm-negbin-ratios"),
        GlmFamily::Linear => None,
    };
    if let Some(tid) = ratios_tab_id
        && let Some(rtab) = tab_by_id(sheet, tid)
    {
        let methods_used = tab_col_texts(rtab, "CI method");
        let used_profile = methods_used.iter().any(|m| m.eq_ignore_ascii_case("Profile likelihood"));
        let used_wald = methods_used.iter().any(|m| m.eq_ignore_ascii_case("Wald"));
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            if used_wald && !used_profile {
                push_if_present(
                    violations,
                    case_label,
                    scope,
                    txt,
                    "profile likelihood",
                    "GLM executed Wald CIs but methods prose claimed profile likelihood",
                );
            }
            if used_profile && !used_wald && glm.ci_method == RegressionCiMethod::ProfileLikelihood {
                push_if_missing(
                    violations,
                    case_label,
                    scope,
                    txt,
                    "profile likelihood",
                    "GLM executed profile-likelihood CIs but methods prose omitted profile likelihood",
                );
            }
        }
    }

    // 4. Classification cutoff must NOT be claimed on non-Logistic families!
    if glm.family != GlmFamily::Logistic && glm.classification_cutoff.is_some() {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "Logistic classification used probability cutoff",
                "non-Logistic GLM must not claim Logistic classification cutoff was used",
            );
        }
    }

    // 5. Negative Binomial Poisson-limit reached honesty!
    if glm.family == GlmFamily::NegativeBinomial && sheet.lookup_scalar("Poisson limit reached", None) == Some(1.0) {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            let lower = txt.to_ascii_lowercase();
            if !(lower.contains("poisson limit") || lower.contains("poisson boundary")) {
                violations.push(format!(
                    "[{case_label}][{scope}][glm_nb_poisson_limit] NB2 hit Poisson limit (theta -> inf) on ResultSheet, but methods prose does not disclose Poisson-limit fallback:\n{txt}"
                ));
            }
        }
    }

    // 6. Effect-size presence honesty: verify computed family effect sizes are mentioned.
    for (scope, txt) in [("full", full_m), ("methods", ms)] {
        match glm.family {
            GlmFamily::Linear => push_if_missing(violations, case_label, scope, txt, "R^2", "Linear GLM must mention R^2"),
            GlmFamily::Logistic => {
                push_if_missing(violations, case_label, scope, txt, "odds ratios", "Logistic GLM must mention odds ratios");
                push_if_missing(violations, case_label, scope, txt, "McFadden", "Logistic GLM must mention pseudo-R^2");
            }
            GlmFamily::Poisson => {
                push_if_missing(violations, case_label, scope, txt, "incidence rate ratios", "Poisson GLM must mention IRR");
            }
            GlmFamily::NegativeBinomial => {
                push_if_missing(violations, case_label, scope, txt, "incidence rate ratios", "NB2 GLM must mention IRR");
            }
        }
    }

    // 7. Quasi-Poisson dispersion honesty: check that quasi-Poisson dispersion mentions phi_hat and
    //    doesn't mislabel Quasi-F / QAICc as standard Poisson LRT / AICc when nested comparison runs.
    if glm.dispersion_mode == GlmDispersionMode::QuasiPoisson {
        let has_quasi_nested = tab_by_id(sheet, "glm-nested-comparison").is_some_and(|t| {
            t.title.to_ascii_lowercase().contains("quasi") || t.row_labels.iter().any(|s| s.contains("QAICc") || s.contains("Quasi-F"))
        });
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, "quasi-Poisson", "QuasiPoisson must be named");
            if has_quasi_nested {
                let low = txt.to_ascii_lowercase();
                if !(low.contains("quasi-f") && low.contains("qaicc")) {
                    violations.push(format!(
                        "[{case_label}][{scope}][glm_quasi_nested] Quasi-Poisson nested comparison executed Quasi-F & QAICc on ResultSheet, but methods prose mislabels it without Quasi-F / QAICc:\n{txt}"
                    ));
                }
            }
        }
    }
}

#[test]
fn honest_models_glm_families_formulas_collinearity_dispersion_and_comparisons() {
    let mut rng = SeededGen::new(0x474C_4D01);
    let mut session = doc_session("Honest GLM Suite", make_glm_sheets(&mut rng));
    let mut violations = Vec::new();

    let formula_inter = ModelFormulaSpec {
        include_intercept: true,
        terms: vec![FormulaTerm::Main(5), FormulaTerm::Main(6), FormulaTerm::Interaction2(5, 6), FormulaTerm::Main(9)],
    };
    let formula_reduced_nested = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(5)] };
    // Non-nested reduced formula (contains X2^2 which is NOT in linear span of {1, X1, X2})!
    let formula_non_nested = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Power { column: 6, degree: 2 }] };

    let cases: Vec<(&str, GlmSpec, f64)> = vec![
        (
            "glm-lin-basic",
            GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![5, 6, 9],
                emit_influence_diagnostics: true,
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-lin-formula-nested-99",
            GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![5, 6, 9],
                formula: Some(formula_inter.clone()),
                nested_comparison: Some(formula_reduced_nested.clone()),
                weights: GlmWeightSpec::Column(8),
                ..Default::default()
            },
            99.0,
        ),
        (
            "glm-lin-collinear-aliased",
            GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![5, 6, 7], // X_collinear = 2*X1 + 3*X2 -> aliased!
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-lin-non-nested-cmp",
            GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![5, 6],
                formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(5), FormulaTerm::Main(6)] }),
                nested_comparison: Some(formula_non_nested.clone()),
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-lin-sandwich-wls",
            GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![5, 6],
                weights: GlmWeightSpec::Scheme(WeightingScheme::InverseX),
                dispersion_mode: GlmDispersionMode::RobustSandwich,
                ci_method: RegressionCiMethod::ProfileLikelihood, // Linear always uses Student-t
                classification_cutoff: Some(0.3),                 // Ignored on Linear!
                ..Default::default()
            },
            90.0,
        ),
        (
            "glm-log-profile",
            GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 1,
                predictor_columns: vec![5, 6],
                ci_method: RegressionCiMethod::ProfileLikelihood,
                classification_cutoff: Some(0.4),
                emit_influence_diagnostics: true,
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-log-sep-profile-fallback",
            GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 2, // Complete separation!
                predictor_columns: vec![5],
                ci_method: RegressionCiMethod::ProfileLikelihood,
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-log-sandwich-wald",
            GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 1,
                predictor_columns: vec![5, 6],
                dispersion_mode: GlmDispersionMode::RobustSandwich,
                ci_method: RegressionCiMethod::ProfileLikelihood,
                nested_comparison: Some(formula_reduced_nested.clone()),
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-pois-canonical",
            GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 3,
                predictor_columns: vec![5, 6],
                ci_method: RegressionCiMethod::ProfileLikelihood,
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-pois-quasi-nested",
            GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 4,
                predictor_columns: vec![5, 6],
                dispersion_mode: GlmDispersionMode::QuasiPoisson,
                ci_method: RegressionCiMethod::ProfileLikelihood,
                nested_comparison: Some(formula_reduced_nested.clone()),
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-pois-non-nested",
            GlmSpec {
                family: GlmFamily::Poisson,
                response_column: 3,
                predictor_columns: vec![5, 6],
                formula: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(5), FormulaTerm::Main(6)] }),
                nested_comparison: Some(formula_non_nested),
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-nb-overdispersed",
            GlmSpec {
                family: GlmFamily::NegativeBinomial,
                response_column: 4,
                predictor_columns: vec![5, 6],
                ci_method: RegressionCiMethod::ProfileLikelihood,
                nested_comparison: Some(formula_reduced_nested),
                ..Default::default()
            },
            95.0,
        ),
        (
            "glm-nb-poisson-limit",
            GlmSpec {
                family: GlmFamily::NegativeBinomial,
                response_column: 3, // Equidispersed -> triggers Poisson limit!
                predictor_columns: vec![5, 6],
                ci_method: RegressionCiMethod::Wald,
                ..Default::default()
            },
            95.0,
        ),
    ];

    for (id, glm, conf_pct) in cases {
        let mut spec = AnalysisSpec::new(id, "mv-glm", AnalysisKind::GeneralizedLinearModel(glm.clone())).expect("glm spec");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let is_legacy_inapplicable = glm.family != GlmFamily::Logistic && glm.classification_cutoff.is_some();
        let (sheet, reports) = if is_legacy_inapplicable {
            let (mut legacy_session, s) = super::exec_legacy_saved_spec(&mut session, &spec);
            let r = fetch_plain_reports(&mut legacy_session, id);
            (s, r)
        } else {
            let s = exec_spec(&mut session, &spec);
            let r = fetch_plain_reports(&mut session, id);
            (s, r)
        };
        check_glm_honesty(id, &glm, &sheet, &reports, &mut violations);
    }

    assert_no_violations("honest_models_glm", &violations);
}

#[test]
fn honest_models_round2_glm_xy_weights_and_zero_rss() {
    use curvebook_doc::{FormulaTerm, GlmFamily, GlmSpec, GlmWeightSpec, ModelFormulaSpec, ResultCell, WeightingScheme};

    // F68a: GLM on XyTable must name xy.x_title ("Dose") as predictor, never Y1 ("RespA")!
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let y1 = [2.2, 4.1, 5.9, 8.3, 10.0, 12.1, 13.8, 16.2];
    let y2 = [1.0, 3.5, 5.0, 7.2, 9.5, 11.1, 13.0, 15.4];
    let ds_xy = crate::common::xy_sheet("xy-glm-r2", "XY GLM", "Dose", &xs, &[("RespA", &y1), ("RespB", &y2)]);

    // F71a & F79a: exact-fit linear data (full.rss == 0) + WeightingScheme::None!
    let x1_vals: Vec<f64> = (1..=10).map(|i| i as f64).collect();
    let x2_vals: Vec<f64> = (1..=10).map(|i| ((i * 3) % 7) as f64).collect();
    let y_exact: Vec<f64> = x1_vals.iter().zip(&x2_vals).map(|(&a, &b)| 1.5 + 2.0 * a + 3.0 * b).collect();
    let ds_mv = build_mv_sheet(
        "mv-glm-r2",
        "MV GLM R2",
        &[
            ("YExact", None, y_exact.iter().map(|&v| Cell::number(v)).collect()),
            ("X1", None, x1_vals.iter().map(|&v| Cell::number(v)).collect()),
            ("X2", None, x2_vals.iter().map(|&v| Cell::number(v)).collect()),
        ],
    );

    let mut session = doc_session("Round2 GLM Guards", vec![ds_xy, ds_mv]);
    let mut violations = Vec::new();

    // F68a: XyTable GLM names predictor `Dose`, not `RespA`.
    let glm_xy = GlmSpec { family: GlmFamily::Linear, response_column: 0, predictor_columns: vec![0], ..Default::default() };
    let spec_xy = AnalysisSpec::new("glm-r2-xy", "xy-glm-r2", AnalysisKind::GeneralizedLinearModel(glm_xy.clone())).expect("spec");
    let sheet_xy = exec_spec(&mut session, &spec_xy);
    let rep_xy = fetch_plain_reports(&mut session, "glm-r2-xy");
    check_glm_honesty("glm-r2-xy", &glm_xy, &sheet_xy, &rep_xy, &mut violations);
    for (scope, txt) in [("full", methods_prose_only(&rep_xy.full_plain)), ("methods", rep_xy.methods_plain.as_str())] {
        push_if_missing(&mut violations, "glm-r2-xy", scope, txt, "on predictors (Dose)", "F68a Xy GLM must name X title as predictor");
        push_if_present(&mut violations, "glm-r2-xy", scope, txt, "on predictors (RespA)", "F68a Xy GLM must not repeat Y1 as predictor");
    }

    // F79a: GlmWeightSpec::Scheme(WeightingScheme::None) runs unweighted OLS — must NOT claim WLS!
    let glm_w_none = GlmSpec {
        family: GlmFamily::Linear,
        response_column: 0,
        predictor_columns: vec![1, 2],
        weights: GlmWeightSpec::Scheme(WeightingScheme::None),
        ..Default::default()
    };
    let spec_wn = AnalysisSpec::new("glm-r2-w-none", "mv-glm-r2", AnalysisKind::GeneralizedLinearModel(glm_w_none.clone())).expect("spec");
    let sheet_wn = exec_spec(&mut session, &spec_wn);
    let rep_wn = fetch_plain_reports(&mut session, "glm-r2-w-none");
    check_glm_honesty("glm-r2-w-none", &glm_w_none, &sheet_wn, &rep_wn, &mut violations);
    for (scope, txt) in [("full", methods_prose_only(&rep_wn.full_plain)), ("methods", rep_wn.methods_plain.as_str())] {
        push_if_present(&mut violations, "glm-r2-w-none", scope, txt, "Weighted least squares", "F79a WeightingScheme::None must not claim WLS");
        push_if_present(&mut violations, "glm-r2-w-none", scope, txt, "(WLS)", "F79a WeightingScheme::None must not claim WLS");
    }

    // F71a: Linear GLM with exact fit (full.rss == 0) + nested comparison -> non-finite Extra-SS F -> must disclose omission!
    let glm_zero_rss = GlmSpec {
        family: GlmFamily::Linear,
        response_column: 0,
        predictor_columns: vec![1, 2],
        nested_comparison: Some(ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(1)] }),
        ..Default::default()
    };
    let spec_zr = AnalysisSpec::new("glm-r2-zero-rss", "mv-glm-r2", AnalysisKind::GeneralizedLinearModel(glm_zero_rss.clone())).expect("spec");
    let sheet_zr = exec_spec(&mut session, &spec_zr);
    let rep_zr = fetch_plain_reports(&mut session, "glm-r2-zero-rss");
    check_glm_honesty("glm-r2-zero-rss", &glm_zero_rss, &sheet_zr, &rep_zr, &mut violations);
    let nc_tab = tab_by_id(&sheet_zr, "glm-nested-comparison").expect("glm-nested-comparison tab");
    let f_is_non_finite = nc_tab
        .row_labels
        .iter()
        .zip(&nc_tab.rows)
        .any(|(lbl, row)| lbl == "Extra-SS F" && !matches!(row.first(), Some(ResultCell::Number { value, .. }) if value.is_finite()));
    assert!(f_is_non_finite, "F71a exact-fit fixture must produce non-finite Extra-SS F");
    for (scope, txt) in [("full", methods_prose_only(&rep_zr.full_plain)), ("methods", rep_zr.methods_plain.as_str())] {
        push_if_missing(&mut violations, "glm-r2-zero-rss", scope, txt, "omitted because", "F71a zero-RSS Linear GLM must disclose omitted F-test");
    }

    // Round-3 P3 #2: NB2 with `Poisson limit reached = 0.0` and intercept-only null-model footnote
    // must NOT falsely claim the full NB2 model reached the Poisson limit!
    let mut doc_nb = session.document().clone();
    let nb_spec = AnalysisSpec::new(
        "glm-r3-nb-null-limit",
        "mv-glm-r2",
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::NegativeBinomial,
            response_column: 0,
            predictor_columns: vec![1, 2],
            ..Default::default()
        }),
    )
    .expect("nb spec");
    let mut nb_rs = ResultSheet::new(nb_spec).expect("nb rs");
    nb_rs.status = ResultStatus::UpToDate;
    nb_rs.scalars.push(curvebook_doc::ResultScalarEntry {
        key: String::from("Poisson limit reached"),
        data_set_index: None,
        value: 0.0,
        units: None,
    });
    nb_rs.tabs.push(curvebook_doc::ResultTab {
        id: String::from("glm-negbin-params"),
        title: String::from("Negative Binomial (NB2) regression incidence rate ratios"),
        kind: curvebook_doc::ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Estimate")],
        row_labels: vec![String::from("X1")],
        rows: vec![vec![ResultCell::Number { value: 0.4, prefix: None, units: None }]],
        footnotes: vec![String::from(
            "Omnibus LR test compares the full NB2 model against the freely fitted intercept-only null model (Poisson limit); conditional null deviance is evaluated at the full-model theta.",
        )],
    });
    doc_nb.add_result_sheet(nb_rs).expect("add nb");
    let mut sess_nb = curvebook_engine::Session::from_document(doc_nb);
    let rep_nb = fetch_plain_reports(&mut sess_nb, "glm-r3-nb-null-limit");
    for (scope, txt) in [("full", methods_prose_only(&rep_nb.full_plain)), ("methods", rep_nb.methods_plain.as_str())] {
        push_if_present(
            &mut violations,
            "glm-r3-nb-null-limit",
            scope,
            txt,
            "reached the Poisson limit",
            "NB2 null-model Poisson-limit footnote must not trigger full-model Poisson limit disclosure",
        );
    }

    assert_no_violations("honest_models_round2_glm_xy_weights_and_zero_rss", &violations);
}
