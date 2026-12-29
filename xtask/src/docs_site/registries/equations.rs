//! Generated parametric curve-fitting equations, solver methods, weighting schemes, and scopes registry.

use std::fmt::Write as _;

use curvebook_doc::{FitMethod, ParameterScope, WeightingScheme};
use curvebook_fit::{DataPoint, EquationCategory, format_model_equation_tex, get_builtin_model, list_builtin_equations};

use super::super::markdown::{escape_html as eh, render_math_html};
use super::{AzEntry, ExpectedCoverage, PageBuilder, RegistryPageSpec, code};

pub(super) fn describe_fit_method(method: FitMethod) -> (&'static str, &'static str) {
    match method {
        FitMethod::LeastSquares => ("least_squares", "Trust-region Levenberg–Marquardt sum-of-squares minimization."),
        FitMethod::PoissonDeviance => ("poisson_deviance", "Poisson log-likelihood deviance IRLS for non-negative count responses."),
        FitMethod::RobustCauchy => ("robust_cauchy", "Cauchy/Lorentzian M-estimator IRLS minimizing outlier leverage without deletion."),
        FitMethod::RoutOutlierElimination { .. } => {
            ("rout_outlier_elimination", "Two-stage Cauchy robust fit + Benjamini–Hochberg FDR outlier masking followed by OLS/weighted refit.")
        }
    }
}

pub(super) fn describe_weighting_scheme(weighting: WeightingScheme) -> (&'static str, &'static str) {
    match weighting {
        WeightingScheme::None => ("none", "Uniform weight w = 1 (homoscedastic constant-SD assumption)."),
        WeightingScheme::RelativeSquare => ("relative_square", "1 / Y^2 weighting (constant %CV proportional scatter)."),
        WeightingScheme::Relative => ("relative", "1 / |Y| weighting (Poisson-like variance proportional to mean)."),
        WeightingScheme::GeneralPowerY(_) => ("general_power_y", "General power-of-Y weighting 1 / |Y|^k."),
        WeightingScheme::InverseX => ("inverse_x", "1 / |X| inverse predictor weighting."),
        WeightingScheme::InverseX2 => ("inverse_x2", "1 / X^2 inverse squared predictor weighting."),
        WeightingScheme::ObservedSd => ("observed_sd", "Empirical replicate variance weighting 1 / SD_i^2."),
    }
}

fn describe_parameter_scope(scope: &ParameterScope) -> (&'static str, &'static str) {
    match scope {
        ParameterScope::Local => ("local", "Estimate independently per dataset."),
        ParameterScope::SharedGlobal => ("shared_global", "Jointly optimize a single shared value across all datasets."),
        ParameterScope::Constant(_) => ("constant", "Fix to a constant scalar value (0 free degrees of freedom)."),
        ParameterScope::HookedConstant(_) => ("hooked_constant", "Fix dynamically to an upstream InfoSheet or ResultSheet scalar hook."),
        ParameterScope::PerDatasetConstant(_) => ("per_dataset_constant", "Fix per-dataset constants while leaving unlisted datasets free."),
        ParameterScope::ColumnTitleConstant => ("column_title_constant", "Fix per dataset from the numeric token in each column header."),
    }
}

pub(super) fn format_bound_f64(val: f64) -> String {
    if val == 0.0 {
        String::from("0")
    } else if val.is_finite() && !(1e-4..1e6).contains(&val.abs()) {
        format!("{val:e}")
    } else {
        val.to_string()
    }
}

pub(super) fn build_equations_page(az: &mut Vec<AzEntry>, expected: &mut ExpectedCoverage) -> RegistryPageSpec {
    const CATS: &[(EquationCategory, &str, &str)] = &[
        (EquationCategory::DoseResponseStimulation, "cat-dose-response-stimulation", "Dose-Response — Stimulation"),
        (EquationCategory::DoseResponseInhibition, "cat-dose-response-inhibition", "Dose-Response — Inhibition"),
        (EquationCategory::ReceptorBinding, "cat-receptor-binding", "Receptor Binding"),
        (EquationCategory::EnzymeKinetics, "cat-enzyme-kinetics", "Enzyme Kinetics"),
        (EquationCategory::Exponential, "cat-exponential", "Exponential Decay & Association"),
        (EquationCategory::Polynomial, "cat-polynomial", "Polynomials"),
        (EquationCategory::Gaussian, "cat-gaussian", "Gaussian Distributions"),
        (EquationCategory::SineWave, "cat-sine-wave", "Sine & Damped Waves"),
        (EquationCategory::Growth, "cat-growth", "Growth Models"),
        (EquationCategory::Peak, "cat-peak", "Peak & Chromatographic Shapes"),
        (EquationCategory::StandardCurve, "cat-standard-curve", "Standard Curves & Power Laws"),
        (EquationCategory::Radiobiology, "cat-radiobiology", "Radiobiology"),
        (EquationCategory::NistBenchmark, "cat-nist-benchmark", "NIST StRD Regression Benchmarks"),
        (EquationCategory::UserDefined, "cat-user-defined", "User-Defined Equation DSL"),
    ];
    let entries = list_builtin_equations();
    let sample_pts: Vec<_> =
        [(0.1, 1.0), (1.0, 2.5), (10.0, 6.0), (100.0, 9.0), (1000.0, 9.8), (10_000.0, 10.0)].into_iter().map(|(x, y)| DataPoint::xy(x, y)).collect();
    let mut p = PageBuilder::new(
        "registry/equations.html",
        "Parametric equations and fitting registry",
        "Complete built-in curve fitting equations, formulas, parameter bounds, fitting methods, and weighting schemes.",
        49_152,
        az,
    );
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Complete catalog of <strong>{}</strong> built-in parametric models compiled from <code>curvebook_fit::list_builtin_equations()</code>, together with fitting methods, weighting schemes, and solver defaults.</p>\n<p>See <a href=\"../fitting.html\">Curve fitting reference</a> for statistical theory, custom DSL equations, ODE models, and outlier handling, and <a href=\"defaults.html#solver-defaults\">Defaults and rationales registry</a> for all compiled solver defaults.</p>",
        entries.len()
    );
    for &(cat, cat_id, cat_title) in CATS {
        let cat_items: Vec<_> = entries.iter().filter(|e| e.category == cat).collect();
        if cat_items.is_empty() {
            continue;
        }
        p.heading(2, cat_id, &format!("{cat_title} ({})", cat_items.len()));
        p.table(&["Equation ID", "Name", "Formula", "TeX", "Parameters &amp; Default Bounds", "Analytical Gradient &amp; Initial Guess"], |p| {
            for entry in cat_items {
                let anchor =
                    p.record(&mut expected.fit_equations, format!("eq-{}", entry.id), entry.name.clone(), format!("Fit Equation ({cat_title})"));
                p.az(entry.id.clone(), format!("Fit Equation ID ({cat_title})"), &anchor);
                let tex = format_model_equation_tex(&entry.id, None, &[], false, 4);
                let (param_summary, grad_initial) = if let Some(model) = get_builtin_model(&entry.id) {
                    let (bounds, guesses) = (model.default_bounds(), model.initial_guess(&sample_pts));
                    let has_grad = model.grad(&[1.0, 1.0, 1.0, 1.0], &guesses, 0, &mut vec![0.0; model.param_count()]);
                    let init_ok = guesses.len() == model.param_count() && guesses.iter().all(|v| v.is_finite());
                    let params = model
                        .param_names()
                        .iter()
                        .enumerate()
                        .map(|(i, name)| match bounds.get(i).copied().unwrap_or((None, None)) {
                            (None, None) => (*name).clone(),
                            (Some(lo), None) => format!("{name} (>= {})", format_bound_f64(lo)),
                            (None, Some(hi)) => format!("{name} (<= {})", format_bound_f64(hi)),
                            (Some(lo), Some(hi)) => format!("{name} ([{}, {}])", format_bound_f64(lo), format_bound_f64(hi)),
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    (
                        params,
                        format!(
                            "{}; initial heuristic: {}",
                            if has_grad { "analytical Jacobian" } else { "central finite differences" },
                            if init_ok { "finite sample estimate" } else { "domain-dependent estimate" }
                        ),
                    )
                } else {
                    (entry.param_names.join(", "), String::from("central finite differences"))
                };
                p.tr(
                    Some(&anchor),
                    &[&code(&entry.id), &eh(&entry.name), &render_math_html(&tex), &code(&tex), &eh(&param_summary), &eh(&grad_initial)],
                );
            }
        });
    }
    p.heading(2, "fitting-methods", "Fitting Methods, Weighting & Solver Defaults");
    let cfg = curvebook_fit::SolverConfig::default();
    let (def_method_k, _) = describe_fit_method(cfg.method);
    let (def_weight_k, _) = describe_weighting_scheme(cfg.weighting);
    let _ = writeln!(
        p.body,
        "<p>Default <code>SolverConfig</code>: method <code>{}</code>, weighting <code>{}</code>, confidence <code>{}%</code>, max iterations <code>{}</code>, profile CIs enabled ({}), Hougaard skewness enabled ({}), confidence bands enabled ({}), simplex warm start enabled ({}), curve overlay segments <code>{}</code>.</p>",
        eh(def_method_k),
        eh(def_weight_k),
        cfg.confidence.percent(),
        cfg.max_iters,
        cfg.compute_profile_ci,
        cfg.compute_hougaard,
        cfg.compute_bands,
        cfg.use_simplex_warm_start,
        cfg.curve_overlay_segments
    );
    p.table(&["FitMethod", "Key", "Description"], |p| {
        for m in
            [FitMethod::LeastSquares, FitMethod::PoissonDeviance, FitMethod::RobustCauchy, FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 }]
        {
            let (k, d) = describe_fit_method(m);
            let label_cell = if m == cfg.method { format!("{} <span class=\"badge\">default</span>", code(k)) } else { code(k) };
            p.tr(None, &[&label_cell, &format!("<code>FitMethod::{k}</code>"), &eh(d)]);
        }
    });
    p.heading(2, "weighting-schemes", "Weighting Schemes & Parameter Scopes");
    p.table(&["WeightingScheme", "Formula / Rule"], |p| {
        for w in [
            WeightingScheme::None,
            WeightingScheme::RelativeSquare,
            WeightingScheme::Relative,
            WeightingScheme::GeneralPowerY(2.0),
            WeightingScheme::InverseX,
            WeightingScheme::InverseX2,
            WeightingScheme::ObservedSd,
        ] {
            let (k, d) = describe_weighting_scheme(w);
            let label_cell = if w == cfg.weighting { format!("{} <span class=\"badge\">default</span>", code(k)) } else { code(k) };
            p.tr(None, &[&label_cell, &eh(d)]);
        }
    });
    p.table(&["ParameterScope", "Behavior"], |p| {
        let hook =
            curvebook_doc::HookSource::InfoConstant { info_sheet_id: Some(curvebook_doc::SheetId::new("info-1")), constant_name: String::from("K") };
        for s in [
            ParameterScope::Local,
            ParameterScope::SharedGlobal,
            ParameterScope::Constant(0.0),
            ParameterScope::HookedConstant(hook),
            ParameterScope::PerDatasetConstant(Vec::new()),
            ParameterScope::ColumnTitleConstant,
        ] {
            let (k, d) = describe_parameter_scope(&s);
            let label_cell = if matches!(s, ParameterScope::Local) { format!("{} <span class=\"badge\">default</span>", code(k)) } else { code(k) };
            p.tr(None, &[&label_cell, &eh(d)]);
        }
    });
    p.finish()
}
