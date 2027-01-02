//! Generated `honest-methods` guard tests for `AnalysisKind::NonlinearRegression`.
//!
//! Covers built-in models (4PL, Michaelis-Menten, 1-phase/2-phase decay, polynomial, Gaussian),
//! custom DSL (explicit, implicit, ODE), parameter rules & relational constraints, weighting
//! (including ObservedY vs PredictedY IRLS and PoissonDeviance weighting interaction), ROUT
//! (Eliminate vs IdentifyAndCountOnly vs 0 outliers), RobustCauchy, Profile vs Wald CI, model
//! comparisons (Extra-SS F, AICc, LRT, NotNested, parameter invariance, global vs separate,
//! theoretical parameter), curve parameter contrasts, interpolation, `plot_function_only`,
//! `plot_distribution`, and non-default confidence levels (`90%`, `99%`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ConfidenceLevel, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, DataSheet,
    FitMethod, ModelComparisonMethod, ModelComparisonQuestion, NonlinearFitSpec, OutlierHandling, ParameterRule, ParameterScope,
    RelationalConstraint, RelationalConstraintOp, ReplicateFitMode, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype,
    TheoreticalDistributionFamily, TheoreticalDistributionSpec, WeightingScheme, WeightingSource, XyTable,
};
use curvebook_engine::Session;

use super::{
    SeededGen, assert_no_violations, check_universal_honesty, doc_session, exec_report, exec_spec, fetch_plain_reports, methods_prose_only,
    push_if_missing, push_if_present, tab_by_id,
};
use crate::common::{xy_rep_sheet, xy_sheet};

fn make_nonlinear_datasets(rng: &mut SeededGen) -> Vec<DataSheet> {
    // 1. Two-dataset 4PL dose-response with slight deterministic jitter + blank rows for interpolation.
    let xs_4pl = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0, -3.5];
    let y4_a: Vec<f64> = xs_4pl.iter().map(|&x| 8.0 + 92.0 / (1.0 + 10_f64.powf((-6.5 - x) * 1.1)) + rng.jitter(0.4)).collect();
    let y4_b: Vec<f64> = xs_4pl.iter().map(|&x| 8.0 + 92.0 / (1.0 + 10_f64.powf((-5.8 - x) * 1.1)) + rng.jitter(0.4)).collect();
    let y4_c: Vec<f64> = xs_4pl.iter().map(|&x| 8.0 + 92.0 / (1.0 + 10_f64.powf((-6.1 - x) * 1.05)) + rng.jitter(0.4)).collect();
    let ds_4pl = xy_sheet("xy-4pl", "Dose Response", "log[M]", &xs_4pl, &[("Ctrl", &y4_a), ("Drug B", &y4_b), ("Drug C", &y4_c)]);

    // 2. 4PL with a clear single outlier for ROUT testing.
    let mut y4_out = y4_a.clone();
    y4_out[6] += 85.0;
    let ds_rout = xy_sheet("xy-rout", "Dose With Outlier", "log[M]", &xs_4pl, &[("Response", &y4_out)]);

    // 3. Michaelis-Menten with replicates (for 1/SD^2 and RowMeansOnly).
    let xs_mm = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0];
    let mut mm_reps: Vec<Vec<f64>> = Vec::new();
    for &x in &xs_mm {
        let mu = 120.0 * x / (6.0 + x);
        mm_reps.push(vec![mu + rng.jitter(1.2), mu + rng.jitter(1.2), mu + rng.jitter(1.2)]);
    }
    let mm_slices: Vec<&[f64]> = mm_reps.iter().map(Vec::as_slice).collect();
    let ds_mm = xy_rep_sheet("xy-mm", "Enzyme Kinetics", "[S] (uM)", &xs_mm, &[("Velocity", &mm_slices)]);

    // 3b. Pre-summarized Mean/SD/N Michaelis-Menten for ObservedSd (1/SD^2) weighting.
    let mut mm_sdn_rows = Vec::new();
    for &x in &xs_mm {
        let mu = 120.0 * x / (6.0 + x) + rng.jitter(0.5);
        mm_sdn_rows.push(vec![mu, 2.5 + 0.03 * mu, 3.0]);
    }
    let ds_mm_sdn = super::build_presummarized_xy("xy-mm-sdn", "Enzyme Kinetics Summary", SubcolumnMode::MeanSdN, &xs_mm, &mm_sdn_rows);

    // 4. Decay (works for 1-phase, 2-phase, and ODE dY/dX = -k * Y).
    let xs_dec: [f64; 12] = [0.0, 0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 12.0, 18.0, 25.0, 35.0, 50.0];
    let y_dec: Vec<f64> = xs_dec.iter().map(|&x| 10.0 + 60.0 * (-0.5 * x).exp() + 30.0 * (-0.06 * x).exp() + rng.jitter(0.15)).collect();
    let ds_dec = xy_sheet("xy-dec", "Exponential Decay", "Time (min)", &xs_dec, &[("Signal", &y_dec)]);

    // 5. Positive integer counts (for PoissonDeviance nonlinear regression).
    let xs_cnt: [f64; 10] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let y_cnt: Vec<f64> = xs_cnt.iter().map(|&x| (25.0 * (0.22 * x).exp()).round()).collect();
    let ds_cnt = xy_sheet("xy-cnt", "Count Growth", "Day", &xs_cnt, &[("Counts", &y_cnt)]);

    // 6. Polynomial + Gaussian curve.
    let xs_g: [f64; 11] = [-4.0, -3.0, -2.0, -1.0, -0.5, 0.0, 0.5, 1.0, 2.0, 3.0, 4.0];
    let y_g: Vec<f64> = xs_g.iter().map(|&x| 50.0 * (-0.5 * ((x - 0.3) / 1.4).powi(2)).exp() + rng.jitter(0.2)).collect();
    let y_poly: Vec<f64> = xs_g.iter().map(|&x| 4.0 + 2.5 * x - 0.8 * x * x + rng.jitter(0.15)).collect();
    let ds_gauss = xy_sheet("xy-gauss", "Gaussian Peak", "Shift", &xs_g, &[("Peak", &y_g)]);
    let ds_poly = xy_sheet("xy-poly", "Quadratic Response", "X", &xs_g, &[("PolyY", &y_poly)]);

    // 7. Implicit DSL dataset: Y + 0.5 * exp(Y) = A * X + B -> pick Y first, compute X.
    let mut imp_xy = XyTable::new(SubcolumnMode::Single, 1, 10).expect("imp xy");
    imp_xy.x_title = String::from("X");
    imp_xy.data_sets[0].title = String::from("Y");
    for r in 0..10 {
        let y_true = 0.2 + (r as f64) * 0.22;
        let x_val = (y_true + 0.5 * y_true.exp() - 0.4) / 1.5;
        imp_xy.x_cells[r][0] = Cell::number(x_val);
        imp_xy.data_sets[0].cells[r][0] = Cell::number(y_true + rng.jitter(0.005));
    }
    let ds_imp = DataSheet::new(SheetId::new("xy-imp"), "Implicit Curve", TableArchetype::Xy(imp_xy)).expect("imp sheet");

    // 8. Interpolation dataset (adds unknown X and unknown Y rows).
    let mut interp_xy = XyTable::new(SubcolumnMode::Single, 1, xs_mm.len() + 2).expect("interp xy");
    interp_xy.x_title = String::from("Conc");
    interp_xy.data_sets[0].title = String::from("Signal");
    for (r, &x) in xs_mm.iter().enumerate() {
        interp_xy.x_cells[r][0] = Cell::number(x);
        interp_xy.data_sets[0].cells[r][0] = Cell::number(120.0 * x / (6.0 + x) + rng.jitter(0.3));
    }
    interp_xy.x_cells[xs_mm.len()][0] = Cell::number(10.0);
    interp_xy.data_sets[0].cells[xs_mm.len() + 1][0] = Cell::number(60.0);
    let ds_interp = DataSheet::new(SheetId::new("xy-interp"), "Standard Curve", TableArchetype::Xy(interp_xy)).expect("interp sheet");

    vec![ds_4pl, ds_rout, ds_mm, ds_mm_sdn, ds_dec, ds_cnt, ds_gauss, ds_poly, ds_imp, ds_interp]
}

fn check_nonlinear_honesty(case_label: &str, nl: &NonlinearFitSpec, sheet: &ResultSheet, session: &mut Session, violations: &mut Vec<String>) {
    let reports = fetch_plain_reports(session, sheet.id.as_str());
    check_universal_honesty(case_label, sheet, &reports, violations);
    if sheet.status != ResultStatus::UpToDate {
        return;
    }

    let full_m = methods_prose_only(&reports.full_plain);
    let ms = reports.methods_plain.as_str();

    // 1. plot_distribution / plot_function_only must NEVER claim fitted parameters or CIs/P values!
    if nl.plot_distribution.is_some() {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, "Theoretical", "plot_distribution must state theoretical distribution");
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "confidence intervals and P values",
                "plot_distribution lead sentence must not claim confidence intervals and P values",
            );
            push_if_present(violations, case_label, scope, txt, "Levenberg-Marquardt", "plot_distribution must not claim LM fitting ran");
        }
        return;
    }
    if nl.plot_function_only {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, "without fitting to data", "plot_function_only must disclose no fitting");
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "confidence intervals and P values",
                "plot_function_only lead sentence must not claim confidence intervals and P values",
            );
            push_if_present(violations, case_label, scope, txt, "Levenberg-Marquardt", "plot_function_only must not claim LM fitting ran");
        }
        return;
    }

    // 2. Custom DSL equation text appears verbatim and is not mislabelled as unrelated built-in.
    if let Some(dsl) = nl.custom_dsl.as_deref().filter(|d| !d.trim().is_empty()) {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, dsl, "custom DSL source must appear in methods prose");
        }
    }

    // 3. RobustCauchy: must never claim least-squares CIs, confidence bands, or F/AICc/LRT comparisons.
    if nl.method == FitMethod::RobustCauchy {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, "Cauchy", "RobustCauchy must name Cauchy robust objective");
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "confidence intervals and P values",
                "RobustCauchy lead must not claim CIs and P values",
            );
            push_if_present(violations, case_label, scope, txt, "Venzon-Moolgavkar", "RobustCauchy must not claim profile-likelihood CIs");
        }
    } else if nl.method == FitMethod::PoissonDeviance {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, "Poisson deviance", "PoissonDeviance must name Poisson deviance objective");
            push_if_missing(violations, case_label, scope, txt, "1/mu_i", "PoissonDeviance must state 1/mu_i internal IRLS weighting (F53)");
            push_if_present(violations, case_label, scope, txt, "Equal weighting", "PoissonDeviance must not claim equal weighting (F53)");
            if !nl.profile_likelihood_ci {
                push_if_missing(violations, case_label, scope, txt, "normal z", "PoissonDeviance Wald CI must state normal z critical value (F53)");
                push_if_present(violations, case_label, scope, txt, "Student's t", "PoissonDeviance Wald CI must not claim Student's t (F53)");
            }
            if nl.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
                push_if_present(
                    violations,
                    case_label,
                    scope,
                    txt,
                    "unweighted row means",
                    "PoissonDeviance RowMeansOnly preserves replicate count weights (F53)",
                );
            }
        }
        // PoissonDeviance ignores residual weighting (`WeightingScheme` doc: "ignored by PoissonDeviance"):
        // if a non-None weighting scheme was configured, methods text must NOT falsely claim observations
        // were weighted by that scheme!
        if nl.weighting != WeightingScheme::None {
            for (scope, txt) in [("full", full_m), ("methods", ms)] {
                push_if_present(
                    violations,
                    case_label,
                    scope,
                    txt,
                    "Observations were weighted by",
                    "PoissonDeviance ignores residual weighting and must not claim observations were weighted by WeightingScheme",
                );
            }
        }
    } else {
        // LeastSquares or ROUT: verify CI method wording matches profile_likelihood_ci.
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            if nl.profile_likelihood_ci {
                push_if_missing(violations, case_label, scope, txt, "profile-likelihood", "profile CI must be stated");
            } else {
                push_if_missing(violations, case_label, scope, txt, "Jacobian covariance", "Wald CI must name Jacobian covariance");
                push_if_present(violations, case_label, scope, txt, "Venzon-Moolgavkar", "Wald CI must not claim Venzon-Moolgavkar profile CI");
            }
        }
    }

    // 4. ROUT post-selection honesty: caveat iff outliers were actually eliminated.
    let actually_eliminated = !sheet.eliminated_outliers.is_empty();
    let eff_outlier = nl.effective_outlier_handling();
    if eff_outlier == OutlierHandling::Eliminate && actually_eliminated {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(
                violations,
                case_label,
                scope,
                txt,
                "may understate uncertainty",
                "ROUT with eliminated outliers must include post-selection caveat",
            );
        }
    } else {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "may understate uncertainty",
                "ROUT with 0 eliminated outliers or count-only must not emit post-selection caveat",
            );
        }
    }

    // 5. Relational constraints disclosed in BOTH full and manuscript scopes when configured!
    if !nl.relational_constraints.is_empty() {
        for rc in &nl.relational_constraints {
            let op_sym = match rc.op {
                RelationalConstraintOp::GreaterThan => ">",
                RelationalConstraintOp::GreaterOrEqual => ">=",
                RelationalConstraintOp::LessThan => "<",
                RelationalConstraintOp::LessOrEqual => "<=",
            };
            let expr = format!("{} {op_sym} {}", rc.lhs_param, rc.rhs_param);
            for (scope, txt) in [("full", full_m), ("methods", ms)] {
                if !txt.contains(&expr) {
                    violations.push(format!(
                        "[{case_label}][{scope}][relational_constraint] configured constraint `{expr}` omitted from methods prose:\n{txt}"
                    ));
                }
            }
        }
    }

    check_nonlinear_comparison_and_contrasts(case_label, nl, sheet, full_m, ms, violations);
}

fn check_nonlinear_comparison_and_contrasts(
    case_label: &str,
    nl: &NonlinearFitSpec,
    sheet: &ResultSheet,
    full_m: &str,
    ms: &str,
    violations: &mut Vec<String>,
) {
    // 6. Predicted-Y IRLS withholding honesty.
    let withheld_py = sheet
        .checklist
        .iter()
        .any(|c| c.diagnostic_metric.as_deref().is_some_and(|m| m == "WithheldInPredictedYIrls" || m == "NotApplicableInPredictedYIrls"));
    if withheld_py {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, "withheld", "Predicted-Y IRLS must disclose withheld likelihood criteria");
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "using the extra-sum-of-squares F-test",
                "withheld Predicted-Y IRLS must not claim Extra-SS F ran",
            );
        }
    }

    // 7. Model comparison runtime honesty (NotNested / skipped / AICc wording).
    let is_not_nested =
        sheet.checklist.iter().any(|c| c.assumption == "Model comparison nesting" && c.status == curvebook_doc::ChecklistStatus::Violated);
    if is_not_nested {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, "not nested", "NotNested comparison must disclose non-nesting");
            push_if_present(
                violations,
                case_label,
                scope,
                txt,
                "extra-sum-of-squares F-test",
                "NotNested comparison must not claim Extra-SS F-test ran",
            );
        }
    } else if let Some((ModelComparisonMethod::Aicc, _)) = nl.effective_comparison()
        && nl.method != FitMethod::RobustCauchy
        && !withheld_py
        && tab_by_id(sheet, "model_comparison_well_defined").is_none()
    {
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            push_if_missing(violations, case_label, scope, txt, "Akaike weights", "AICc comparison must name Akaike weights");
            push_if_present(violations, case_label, scope, txt, "tested whether", "AICc comparison must not use hypothesis-testing verbs");
        }
    }

    // 8. Curve parameter contrasts: executed m & executed CI method vs methods text.
    if tab_by_id(sheet, "curve_parameter_contrasts").is_some() {
        let m = sheet.lookup_scalar("contrast_family_size", None).map_or(0, |v| v.round() as usize);
        let prof_n = sheet.lookup_scalar("contrast_profile_ci_count", None).map_or(0, |v| v.round() as usize);
        let wald_n = sheet.lookup_scalar("contrast_wald_ci_count", None).map_or(0, |v| v.round() as usize);
        let m_needle = format!("family size m = {m}");
        for (scope, txt) in [("full", full_m), ("methods", ms)] {
            if m > 0 {
                push_if_missing(violations, case_label, scope, txt, &m_needle, "curve parameter contrast family size m must match executed sheet");
            }
            if prof_n == 0 && wald_n > 0 {
                push_if_missing(violations, case_label, scope, txt, "joint-covariance Wald", "Wald-only contrasts must report joint-covariance Wald");
                push_if_present(
                    violations,
                    case_label,
                    scope,
                    txt,
                    "reparameterized profile-likelihood",
                    "Wald-only contrasts must not claim profile-likelihood CIs",
                );
            } else if prof_n > 0 && wald_n == 0 {
                push_if_missing(
                    violations,
                    case_label,
                    scope,
                    txt,
                    "reparameterized profile-likelihood",
                    "profile-only contrasts must report profile-likelihood CIs",
                );
            }
        }
    }

    // 9. Interpolate unknowns & residual normality test execution (F54)!
    if nl.interpolate_unknowns && tab_by_id(sheet, "interpolated_unknowns").is_some() {
        push_if_missing(violations, case_label, "full", full_m, "interpolation", "full report must mention unknown interpolation");
    }
    if nl.normality_of_residuals
        && let Some(gof) = tab_by_id(sheet, "nonlinear_gof")
    {
        let ran_dp = gof.row_labels.iter().any(|l| l.contains("D'Agostino"));
        if !ran_dp {
            for (scope, txt) in [("full", full_m), ("methods", ms)] {
                push_if_present(
                    violations,
                    case_label,
                    scope,
                    txt,
                    "D'Agostino-Pearson",
                    "nonlinear normality with 3 <= n <= 5000 skips D'Agostino-Pearson and must not claim it ran (F54)",
                );
            }
        }
    }
    // 10. Clean alpha formatting at 99.9% (F34): never emit IEEE-754 dust like `0.0009999`.
    for (scope, txt) in [("full", full_m), ("methods", ms)] {
        push_if_present(violations, case_label, scope, txt, "0.0009999", "alpha must not leak IEEE-754 float dust (F34)");
    }
}

#[test]
fn honest_models_nonlinear_builtin_dsl_weighting_outliers_and_comparisons() {
    let mut rng = SeededGen::new(0x4E4C_0001);
    let mut session = doc_session("Honest Nonlinear Suite", make_nonlinear_datasets(&mut rng));
    let mut violations = Vec::new();

    // A. Built-in models + confidence levels + profile vs Wald CI.
    let builtin_cases: Vec<(&str, &str, NonlinearFitSpec, f64)> = vec![
        (
            "nl-4pl-prof-95",
            "xy-4pl",
            {
                let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
                s.normality_of_residuals = true;
                s
            },
            95.0,
        ),
        (
            "nl-contrasts-999-clean-alpha",
            "xy-4pl",
            {
                let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
                s.profile_likelihood_ci = false;
                s.parameter_contrasts = Some(CurveParameterContrastSpec {
                    family: CurveContrastFamily::AllPairs,
                    adjustment: CurveContrastAdjustment::Holm,
                    prefer_profile_ci: false,
                    ..CurveParameterContrastSpec::default()
                });
                s
            },
            99.9,
        ),
        (
            "nl-poisson-wald-rowmeans",
            "xy-cnt",
            {
                let mut s = NonlinearFitSpec::new("exponential_growth");
                s.method = FitMethod::PoissonDeviance;
                s.profile_likelihood_ci = false;
                s.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
                s
            },
            95.0,
        ),
        (
            "nl-4pl-wald-90",
            "xy-4pl",
            {
                let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
                s.profile_likelihood_ci = false;
                s
            },
            90.0,
        ),
        (
            "nl-mm-obs-sd-99",
            "xy-mm-sdn",
            {
                let mut s = NonlinearFitSpec::new("michaelis_menten");
                s.weighting = WeightingScheme::ObservedSd;
                s.profile_likelihood_ci = false;
                s
            },
            99.0,
        ),
        (
            "nl-mm-row-means",
            "xy-mm",
            {
                let mut s = NonlinearFitSpec::new("michaelis_menten");
                s.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
                s.profile_likelihood_ci = false;
                s
            },
            95.0,
        ),
        (
            "nl-1phase-rel2",
            "xy-dec",
            {
                let mut s = NonlinearFitSpec::new("one_phase_decay");
                s.weighting = WeightingScheme::RelativeSquare;
                s.profile_likelihood_ci = false;
                s
            },
            95.0,
        ),
        (
            "nl-1phase-predy-irls",
            "xy-dec",
            {
                let mut s = NonlinearFitSpec::new("one_phase_decay");
                s.weighting = WeightingScheme::Relative;
                s.weighting_source = WeightingSource::PredictedY;
                s.profile_likelihood_ci = false;
                s.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
                s.comparison_question =
                    Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("two_phase_decay") });
                s
            },
            95.0,
        ),
        (
            "nl-2phase-relational",
            "xy-dec",
            {
                let mut s = NonlinearFitSpec::new("two_phase_decay");
                s.profile_likelihood_ci = false;
                s.relational_constraints.push(RelationalConstraint {
                    lhs_param: String::from("KFast"),
                    op: RelationalConstraintOp::GreaterThan,
                    rhs_param: String::from("KSlow"),
                    margin: 0.01,
                });
                s
            },
            95.0,
        ),
        (
            "nl-poly-quad",
            "xy-poly",
            {
                let mut s = NonlinearFitSpec::new("quadratic");
                s.profile_likelihood_ci = false;
                s
            },
            95.0,
        ),
        (
            "nl-gauss",
            "xy-gauss",
            {
                let mut s = NonlinearFitSpec::new("gaussian");
                s.profile_likelihood_ci = false;
                s
            },
            95.0,
        ),
        (
            "nl-poisson",
            "xy-cnt",
            {
                let mut s = NonlinearFitSpec::new("exponential_growth");
                s.method = FitMethod::PoissonDeviance;
                s.weighting = WeightingScheme::None;
                s.profile_likelihood_ci = false;
                s
            },
            95.0,
        ),
    ];

    // Verify PoissonDeviance refuses incompatible least-squares weighting rather than silently ignoring it.
    {
        let mut bad_pois = NonlinearFitSpec::new("exponential_growth");
        bad_pois.method = FitMethod::PoissonDeviance;
        bad_pois.weighting = WeightingScheme::RelativeSquare;
        let bad_spec = AnalysisSpec::new("nl-pois-bad-w", "xy-cnt", AnalysisKind::NonlinearRegression(Box::new(bad_pois))).expect("bad spec");
        let _ = crate::common::err_cmd(&mut session, "analysis.run", serde_json::json!({ "spec": bad_spec }));
    }

    for (id, src, nl, conf_pct) in builtin_cases {
        let mut spec = AnalysisSpec::new(id, src, AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).expect("spec");
        spec.confidence_level = ConfidenceLevel::from_percent(conf_pct).expect("conf");
        let sheet = exec_spec(&mut session, &spec);
        check_nonlinear_honesty(id, &nl, &sheet, &mut session, &mut violations);
    }

    // B. Custom DSL: explicit, implicit, and ODE.
    let dsl_cases: Vec<(&str, &str, &str)> = vec![
        ("nl-dsl-explicit", "xy-mm", "Y = Vmax * X / (Km + X)"),
        ("nl-dsl-implicit", "xy-imp", "Y + 0.5 * exp(Y) = A * X + B"),
        ("nl-dsl-ode", "xy-dec", "Y0 = A0\ndY/dX = -k * Y"),
    ];
    for (id, src, dsl) in dsl_cases {
        let mut nl = NonlinearFitSpec::new("custom_dsl");
        nl.custom_dsl = Some(dsl.to_owned());
        nl.profile_likelihood_ci = false;
        let spec = AnalysisSpec::new(id, src, AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).expect("dsl spec");
        let sheet = exec_spec(&mut session, &spec);
        check_nonlinear_honesty(id, &nl, &sheet, &mut session, &mut violations);
    }

    // C. Constraints (Constant / SharedGlobal / Bounds), ROUT (Eliminate / CountOnly / Clean), RobustCauchy.
    let robust_and_rout: Vec<(&str, &str, NonlinearFitSpec)> = vec![
        ("nl-rout-elim", "xy-rout", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
            s.outlier_handling = OutlierHandling::Eliminate;
            s.profile_likelihood_ci = false;
            s
        }),
        ("nl-rout-count-only", "xy-rout", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
            s.outlier_handling = OutlierHandling::IdentifyAndCountOnly;
            s.profile_likelihood_ci = false;
            s
        }),
        ("nl-robust-cauchy-cmp", "xy-rout", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.method = FitMethod::RobustCauchy;
            s.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
            s.comparison_question =
                Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("log_agonist_vs_response_3pl") });
            s
        }),
        ("nl-constraints-combo", "xy-4pl", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.profile_likelihood_ci = false;
            s.parameter_rules = vec![
                ParameterRule {
                    name: String::from("Bottom"),
                    scope: ParameterScope::Constant(8.0),
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
                ParameterRule {
                    name: String::from("HillSlope"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: Some(0.2),
                    upper_bound: Some(5.0),
                },
            ];
            s
        }),
    ];
    for (id, src, nl) in robust_and_rout {
        let spec = AnalysisSpec::new(id, src, AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).expect("spec");
        let sheet = exec_spec(&mut session, &spec);
        check_nonlinear_honesty(id, &nl, &sheet, &mut session, &mut violations);
    }

    // D. Model comparisons (nested F, AICc, non-nested F -> NotNested, parameter vs theoretical),
    //    curve parameter contrasts (AllPairs/VsControl x Holm/BH/Unadjusted x profile/Wald),
    //    interpolation, plot_function_only, and plot_distribution.
    let comparison_and_special: Vec<(&str, &str, NonlinearFitSpec)> = vec![
        ("nl-cmp-nested-f", "xy-4pl", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.profile_likelihood_ci = false;
            s.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
            s.comparison_question =
                Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("log_agonist_vs_response_3pl") });
            s
        }),
        ("nl-cmp-non-nested-f", "xy-dec", {
            let mut s = NonlinearFitSpec::new("one_phase_decay");
            s.profile_likelihood_ci = false;
            s.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
            s.comparison_question = Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("gaussian") });
            s
        }),
        ("nl-cmp-aicc-theoretical", "xy-4pl", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.profile_likelihood_ci = false;
            s.comparison_method = Some(ModelComparisonMethod::Aicc);
            s.comparison_question =
                Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("HillSlope"), theoretical_value: 1.0 });
            s
        }),
        ("nl-contrasts-allpairs-holm", "xy-4pl", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.profile_likelihood_ci = false;
            s.parameter_rules = vec![
                ParameterRule {
                    name: String::from("Bottom"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
                ParameterRule {
                    name: String::from("Top"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
                ParameterRule {
                    name: String::from("HillSlope"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
            ];
            s.parameter_contrasts = Some(CurveParameterContrastSpec {
                family: CurveContrastFamily::AllPairs,
                adjustment: CurveContrastAdjustment::Holm,
                prefer_profile_ci: false,
                ..CurveParameterContrastSpec::default()
            });
            s
        }),
        ("nl-contrasts-vscontrol-bh-prof", "xy-4pl", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.profile_likelihood_ci = true;
            s.parameter_rules = vec![
                ParameterRule {
                    name: String::from("Bottom"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
                ParameterRule {
                    name: String::from("Top"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
                ParameterRule {
                    name: String::from("HillSlope"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
            ];
            s.parameter_contrasts = Some(CurveParameterContrastSpec {
                family: CurveContrastFamily::VsControl { control_dataset_index: 0 },
                adjustment: CurveContrastAdjustment::BenjaminiHochbergFdr,
                prefer_profile_ci: true,
                ..CurveParameterContrastSpec::default()
            });
            s
        }),
        ("nl-contrasts-unadj", "xy-4pl", {
            let mut s = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            s.profile_likelihood_ci = false;
            s.parameter_rules = vec![
                ParameterRule {
                    name: String::from("Bottom"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
                ParameterRule {
                    name: String::from("Top"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
                ParameterRule {
                    name: String::from("HillSlope"),
                    scope: ParameterScope::SharedGlobal,
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
            ];
            s.parameter_contrasts = Some(CurveParameterContrastSpec {
                family: CurveContrastFamily::AllPairs,
                adjustment: CurveContrastAdjustment::Unadjusted,
                prefer_profile_ci: false,
                ..CurveParameterContrastSpec::default()
            });
            s
        }),
        ("nl-interp", "xy-interp", {
            let mut s = NonlinearFitSpec::new("michaelis_menten");
            s.profile_likelihood_ci = false;
            s.interpolate_unknowns = true;
            s
        }),
        ("nl-plot-only", "xy-mm", {
            let mut s = NonlinearFitSpec::new("michaelis_menten");
            s.plot_function_only = true;
            s.plot_x_min = Some(0.0);
            s.plot_x_max = Some(50.0);
            s.parameter_rules = vec![
                ParameterRule {
                    name: String::from("Vmax"),
                    scope: ParameterScope::Constant(100.0),
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
                ParameterRule {
                    name: String::from("Km"),
                    scope: ParameterScope::Constant(5.0),
                    initial_override: None,
                    lower_bound: None,
                    upper_bound: None,
                },
            ];
            s
        }),
        ("nl-plot-dist", "xy-mm", {
            let mut s = NonlinearFitSpec::new("straight_line");
            s.plot_function_only = true;
            s.plot_distribution = Some(TheoreticalDistributionSpec {
                family: TheoreticalDistributionFamily::Normal,
                parameters: vec![0.0, 1.0],
                ..TheoreticalDistributionSpec::default()
            });
            s
        }),
    ];

    for (id, src, nl) in comparison_and_special {
        let spec = AnalysisSpec::new(id, src, AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).expect("spec");
        let sheet = exec_spec(&mut session, &spec);
        check_nonlinear_honesty(id, &nl, &sheet, &mut session, &mut violations);
    }

    // Spot-check Markdown & LaTeX format rendering on representative nonlinear sheets.
    for id in ["nl-4pl-prof-95", "nl-cmp-non-nested-f", "nl-plot-only"] {
        for fmt in ["markdown", "latex"] {
            for scope in ["full", "methods"] {
                let text = exec_report(&mut session, id, fmt, scope);
                let sheet = session.document().result_sheet(&SheetId::new(id)).expect("sheet");
                for v in curvebook_testkit::metamorphic::check_methods_report_honesty(sheet, &text) {
                    violations.push(format!("[{id}][{fmt}/{scope}][oracle:{}] {}", v.code, v.detail));
                }
            }
        }
    }

    assert_no_violations("honest_models_nonlinear", &violations);
}

#[test]
fn honest_models_round2_nonlinear_profile_ci_df_and_cleaned_data() {
    use curvebook_doc::{FitMethod, IdentifiabilityMode, NonlinearFitSpec, OutlierHandling, ResultCell, ResultTab, ResultTabKind};

    // Rank-deficient / ambiguous data: only 3 distinct X points for 4-parameter 4PL (or collinear custom DSL Y = (A + B)*X).
    let xs_collinear = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys_collinear = [2.1, 4.0, 6.2, 7.9, 10.1, 12.0];
    let ds_collinear = crate::common::xy_sheet("xy-r2-collinear", "Collinear DSL", "X", &xs_collinear, &[("Y", &ys_collinear)]);
    let ds_healthy = crate::common::xy_sheet(
        "xy-r2-healthy",
        "Healthy MM",
        "S",
        &[1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0],
        &[("V", &[16.5, 28.4, 50.1, 66.8, 79.9, 91.0, 95.3])],
    );
    let mut session = doc_session("Round2 Nonlinear Guards", vec![ds_collinear, ds_healthy]);
    let mut violations = Vec::new();

    // F63a: Default / IdentifyAmbiguousFits rank-deficient fit with profile_likelihood_ci=true -> Status: Ambiguous -> Wald fallback!
    let mut nl_ambig = NonlinearFitSpec::new("custom_collinear");
    nl_ambig.custom_dsl = Some(String::from("Y = (A + B) * X"));
    nl_ambig.profile_likelihood_ci = true;
    nl_ambig.identifiability_mode = Some(IdentifiabilityMode::IdentifyAmbiguousFits);
    let spec_ambig = AnalysisSpec::new("nl-r2-ambig-prof", "xy-r2-collinear", AnalysisKind::NonlinearRegression(Box::new(nl_ambig))).expect("spec");
    let sheet_ambig = exec_spec(&mut session, &spec_ambig);
    let rep_ambig = fetch_plain_reports(&mut session, "nl-r2-ambig-prof");
    check_universal_honesty("nl-r2-ambig-prof", &sheet_ambig, &rep_ambig, &mut violations);
    for (scope, txt) in [("full", methods_prose_only(&rep_ambig.full_plain)), ("methods", rep_ambig.methods_plain.as_str())] {
        push_if_missing(&mut violations, "nl-r2-ambig-prof", scope, txt, "asymptotic Wald", "F63 ambiguous profile_ci must disclose Wald fallback");
        push_if_present(
            &mut violations,
            "nl-r2-ambig-prof",
            scope,
            txt,
            "Venzon-Moolgavkar",
            "F63 ambiguous profile_ci must not claim Venzon-Moolgavkar ran",
        );
    }

    // F63b: IdentifiabilityMode::ReportAll with rank-deficient Jacobian & profile_likelihood_ci=true -> Wald fallback (both with & without covariance tab)!
    for (id, emit_cov) in [("nl-r2-rall-prof", true), ("nl-r2-rall-prof-nocov", false)] {
        let mut nl_rall = NonlinearFitSpec::new("custom_collinear_rall");
        nl_rall.custom_dsl = Some(String::from("Y = A * X + 0 * B"));
        nl_rall.profile_likelihood_ci = true;
        nl_rall.identifiability_mode = Some(IdentifiabilityMode::ReportAll);
        nl_rall.emit_covariance_tab = emit_cov;
        let spec_rall = AnalysisSpec::new(id, "xy-r2-collinear", AnalysisKind::NonlinearRegression(Box::new(nl_rall))).expect("spec");
        let sheet_rall = exec_spec(&mut session, &spec_rall);
        let rep_rall = fetch_plain_reports(&mut session, id);
        check_universal_honesty(id, &sheet_rall, &rep_rall, &mut violations);
        for (scope, txt) in [("full", methods_prose_only(&rep_rall.full_plain)), ("methods", rep_rall.methods_plain.as_str())] {
            push_if_missing(
                &mut violations,
                id,
                scope,
                txt,
                "asymptotic Wald",
                "F63 rank-deficient ReportAll profile_ci must disclose Wald fallback",
            );
            push_if_present(
                &mut violations,
                id,
                scope,
                txt,
                "Venzon-Moolgavkar",
                "F63 rank-deficient ReportAll must not claim Venzon-Moolgavkar ran",
            );
        }
    }

    // F63c + F83: Non-converged fit with `DF = 10 · Sy.x = N/A (DF = 0)` must NOT falsely claim DF = 0,
    // and must disclose CIs were omitted due to non-convergence for BOTH profile_likelihood_ci=false and true!
    let mut doc_nc = session.document().clone();
    for (id, prof) in [("nl-r2-nonconv-df10-wald", false), ("nl-r2-nonconv-df10-prof", true)] {
        let nl_nc_spec = NonlinearFitSpec { profile_likelihood_ci: prof, ..NonlinearFitSpec::new("michaelis_menten") };
        let mut rs_nc =
            ResultSheet::new(AnalysisSpec::new(id, "xy-r2-healthy", AnalysisKind::NonlinearRegression(Box::new(nl_nc_spec))).expect("spec"))
                .expect("rs");
        rs_nc.status = ResultStatus::UpToDate;
        rs_nc.tabs.push(ResultTab {
            id: String::from("nonlinear_parameters"),
            title: String::from("Best-Fit Values & Confidence Intervals"),
            kind: ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("Best-fit value")],
            row_labels: vec![String::from("Vmax")],
            rows: vec![vec![ResultCell::Text(String::from("Not converged"))]],
            footnotes: vec![String::from(
                "Status: HitMaxIters \u{00b7} R\u{00b2} = N/A \u{00b7} DF = 10 \u{00b7} Sy.x = N/A (DF = 0) \u{00b7} RSS = N/A",
            )],
        });
        doc_nc.add_result_sheet(rs_nc).expect("add");
    }
    let mut sess_nc = Session::from_document(doc_nc);
    for id in ["nl-r2-nonconv-df10-wald", "nl-r2-nonconv-df10-prof"] {
        let rep_nc = fetch_plain_reports(&mut sess_nc, id);
        for (scope, txt) in [("full", methods_prose_only(&rep_nc.full_plain)), ("methods", rep_nc.methods_plain.as_str())] {
            push_if_present(&mut violations, id, scope, txt, "DF = 0", "F63 non-converged DF=10 must not claim DF=0");
            push_if_present(&mut violations, id, scope, txt, "Venzon-Moolgavkar", "F83 non-converged must not claim Venzon-Moolgavkar ran");
            push_if_present(&mut violations, id, scope, txt, "Jacobian covariance matrix", "F83 non-converged must not claim Wald CIs were computed");
            push_if_missing(
                &mut violations,
                id,
                scope,
                txt,
                "omitted because the nonlinear fit did not converge",
                "F83 non-converged must disclose omitted CIs",
            );
        }
    }

    // F79b: emit_cleaned_data_tab=true without ROUT (LeastSquares+None & RobustCauchy) is refused on
    // new `analysis.run` (`same-everywhere`), and when recalculated from a saved legacy project must
    // NOT claim Cleaned Data table was emitted; converse with RoutOutlierElimination DOES report it!
    for (id, method, outlier_handling, expect_cleaned) in [
        ("nl-r2-clean-none", FitMethod::LeastSquares, OutlierHandling::None, false),
        ("nl-r2-clean-robust", FitMethod::RobustCauchy, OutlierHandling::None, false),
        ("nl-r2-clean-rout", FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }, OutlierHandling::Eliminate, true),
    ] {
        let mut nl = NonlinearFitSpec::new("michaelis_menten");
        nl.method = method;
        nl.outlier_handling = outlier_handling;
        nl.emit_cleaned_data_tab = true;
        nl.profile_likelihood_ci = false;
        let spec = AnalysisSpec::new(id, "xy-r2-healthy", AnalysisKind::NonlinearRegression(Box::new(nl))).expect("spec");
        let (sheet, rep) = if expect_cleaned {
            let s = exec_spec(&mut session, &spec);
            let r = fetch_plain_reports(&mut session, id);
            (s, r)
        } else {
            let (mut legacy_session, s) = super::exec_legacy_saved_spec(&mut session, &spec);
            let r = fetch_plain_reports(&mut legacy_session, id);
            (s, r)
        };
        check_universal_honesty(id, &sheet, &rep, &mut violations);
        let full_m = methods_prose_only(&rep.full_plain);
        if expect_cleaned {
            assert!(sheet.tabs.iter().any(|t| t.id == "cleaned_data"), "{id} should emit cleaned_data tab");
            push_if_missing(&mut violations, id, "full", full_m, "Cleaned Data table", "F79b ROUT should report emitted Cleaned Data table");
        } else {
            assert!(!sheet.tabs.iter().any(|t| t.id == "cleaned_data"), "{id} must not emit cleaned_data tab");
            push_if_present(
                &mut violations,
                id,
                "full",
                full_m,
                "Cleaned Data table",
                "F79b non-ROUT must not falsely claim Cleaned Data table was emitted",
            );
        }
    }

    assert_no_violations("honest_models_round2_nonlinear_profile_ci_df_and_cleaned_data", &violations);
}
