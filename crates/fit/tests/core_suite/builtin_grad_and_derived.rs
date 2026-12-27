//! Parameterized D1 sweep across all built-in parametric models in `crates/fit/src/library/`:
//! 1. Verifies every model with an analytical `ParametricModel::grad` matches central finite
//!    differences `(f(theta + h e_k) - f(theta - h e_k)) / (2h)` at valid interior parameters.
//! 2. Verifies every model with `derived_transforms` / `derived_transforms_for_dataset` returns
//!    non-empty, strictly finite [`DerivedScalar`] values at valid interior parameters.
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Motulsky, H. J. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear
//!   and Nonlinear Regression*. Oxford University Press.

use crate::common::assert_grad_matches_fd;
use curvebook_fit::{ParametricModel, get_builtin_model, list_builtin_equations};

/// Build a valid interior parameter vector for `model` respecting its `default_bounds()`
/// and parameter-name conventions so both `eval`, central-difference `grad`, and
/// `derived_transforms` stay strictly inside the mathematical domain.
fn interior_params_for(model: &dyn ParametricModel) -> Vec<f64> {
    let names = model.param_names();
    let bounds = model.default_bounds();
    let mut params = Vec::with_capacity(names.len());
    for (idx, name) in names.iter().enumerate() {
        let lower_name = name.to_ascii_lowercase();
        let mut val = if lower_name.starts_with("log") {
            -6.0 + 0.4 * (idx as f64)
        } else if lower_name.contains("frac") || lower_name == "f" || lower_name == "percentfast" {
            if lower_name == "percentfast" { 40.0 } else { 0.4 }
        } else if lower_name.contains("hill") || lower_name == "nh" || lower_name == "s" {
            1.25
        } else if lower_name == "kfast" || lower_name == "k1" {
            1.2
        } else if lower_name == "kslow" || lower_name == "k2" {
            0.25
        } else if lower_name == "x0" || lower_name == "xcenter" || lower_name == "mean" || lower_name == "center" || lower_name == "mid" {
            1.0
        } else if lower_name == "bottom" || lower_name == "ns" || lower_name == "y0" || lower_name == "basal" {
            5.0
        } else if lower_name == "top"
            || lower_name == "plateau"
            || lower_name == "bmax"
            || lower_name == "vmax"
            || lower_name == "emax"
            || lower_name == "ym"
            || lower_name == "span"
        {
            100.0
        } else if lower_name == "hotnm" || lower_name == "radioligand" || lower_name == "conc" {
            2.0
        } else {
            1.3 + 0.37 * (idx as f64)
        };

        if let Some(&(lo, hi)) = bounds.get(idx) {
            match (lo, hi) {
                (Some(l), Some(u)) if u > l => {
                    let margin = 0.2 * (u - l);
                    val = val.max(l + margin).min(u - margin);
                }
                (Some(l), None) if val <= l + 0.25 => {
                    val = l + 1.0 + 0.25 * (idx as f64);
                }
                (None, Some(u)) if val >= u - 0.25 => {
                    val = u - 1.0 - 0.25 * (idx as f64);
                }
                _ => {}
            }
        }
        params.push(val);
    }

    // Equation-specific interior adjustments where domain constraints couple parameters.
    match model.id() {
        "absolute_ic50_4pl" => return vec![5.0, 100.0, -6.0, 1.25, 0.0, 100.0],
        "absolute_ic50_4pl_conc" => return vec![5.0, 100.0, 2.0, 1.25, 0.0, 100.0],
        "beta_growth_then_decay" => return vec![100.0, 4.0, 2.0],
        "nist_boxbod" | "nist_chwirut1" | "nist_chwirut2" | "nist_danwood" | "nist_enigma" | "nist_eckerle4" | "nist_gauss1" | "nist_gauss2"
        | "nist_gauss3" | "nist_hahn1" | "nist_kirby2" | "nist_lanczos1" | "nist_lanczos2" | "nist_lanczos3" | "nist_mgh09" | "nist_mgh10"
        | "nist_mgh17" | "nist_misra1a" | "nist_misra1b" | "nist_misra1c" | "nist_misra1d" | "nist_nelson" | "nist_rat42" | "nist_rat43"
        | "nist_roszman1" | "nist_thurber" => {
            // Keep NIST parameters modest so exponentials do not overflow at x in [0.5, 2.5].
            for (i, p) in params.iter_mut().enumerate() {
                *p = 0.5 + 0.15 * (i as f64);
            }
        }
        _ => {}
    }

    params
}

/// Find a valid interior predictor `x` for `(model, params, ds)` where `eval` is finite
/// and both-sided finite-difference perturbations succeed.
fn find_valid_x(model: &dyn ParametricModel, params: &[f64], ds: usize) -> Option<Vec<f64>> {
    let candidates: &[&[f64]] = &[&[2.5], &[0.5], &[-5.5], &[0.25], &[5.0], &[10.0], &[1.5], &[0.75], &[2.5, 1.5], &[0.5, 0.5]];
    for &x in candidates {
        let Some(y0) = model.eval(x, params, ds) else {
            continue;
        };
        if !y0.is_finite() {
            continue;
        }
        let fd_ok = (0..params.len()).all(|k| {
            let h = if params[k] == 0.0 { 1e-6 } else { 1e-6 * params[k].abs() };
            let mut pp = params.to_vec();
            let mut pm = params.to_vec();
            pp[k] += h;
            pm[k] -= h;
            model.eval(x, &pp, ds).is_some_and(f64::is_finite) || model.eval(x, &pm, ds).is_some_and(f64::is_finite)
        });
        if fd_ok {
            return Some(x.to_vec());
        }
    }
    None
}

#[test]
fn all_builtin_models_analytic_grad_matches_fd_and_derived_transforms_are_finite() {
    let catalog = list_builtin_equations();
    assert!(!catalog.is_empty(), "builtin catalog must not be empty");

    let mut analytic_grad_models: Vec<String> = Vec::new();
    let mut derived_models: Vec<String> = Vec::new();
    let mut derived_for_ds_models: Vec<String> = Vec::new();
    let mut missing_x: Vec<String> = Vec::new();

    for entry in &catalog {
        let model = get_builtin_model(&entry.id).unwrap_or_else(|| panic!("missing builtin {}", entry.id));
        let params = interior_params_for(model.as_ref());
        let Some(x) = find_valid_x(model.as_ref(), &params, 0) else {
            missing_x.push(format!("{} (params={:?} names={:?})", entry.id, params, model.param_names()));
            continue;
        };

        // 1. Check analytic gradient against central finite differences at ds = 0 (and ds = 1 if valid).
        let mut g = vec![0.0_f64; model.param_count()];
        if model.grad(&x, &params, 0, &mut g) {
            assert_grad_matches_fd(model.as_ref(), &x, &params, 0, 1e-4);
            analytic_grad_models.push(entry.id.clone());
            if let Some(x1) = find_valid_x(model.as_ref(), &params, 1) {
                let mut g1 = vec![0.0_f64; model.param_count()];
                if model.grad(&x1, &params, 1, &mut g1) {
                    assert_grad_matches_fd(model.as_ref(), &x1, &params, 1, 1e-4);
                }
            }
        }

        // 2. Check derived_transforms and derived_transforms_for_dataset produce strictly finite scalars.
        let derived = model.derived_transforms(&params);
        for s in &derived {
            assert!(!s.name.is_empty(), "{}: empty derived scalar name", entry.id);
            assert!(s.value.is_finite(), "{}: non-finite derived scalar {} = {}", entry.id, s.name, s.value);
        }
        if !derived.is_empty() {
            derived_models.push(entry.id.clone());
        }

        let derived_ds0 = model.derived_transforms_for_dataset(&params, 0);
        let derived_ds1 = model.derived_transforms_for_dataset(&params, 1);
        for s in derived_ds0.iter().chain(derived_ds1.iter()) {
            assert!(!s.name.is_empty(), "{}: empty dataset derived scalar name", entry.id);
            assert!(s.value.is_finite(), "{}: non-finite dataset derived scalar {} = {}", entry.id, s.name, s.value);
        }
        if !derived_ds0.is_empty() || !derived_ds1.is_empty() {
            derived_for_ds_models.push(entry.id.clone());
        }
    }

    // Guard against any model's `grad` or `derived_transforms` silently regressing to `false`/`vec![]`
    // without pinning brittle literal model counts.
    assert!(missing_x.is_empty(), "missing valid x for {} models: {missing_x:?}", missing_x.len());
    assert!(!analytic_grad_models.is_empty(), "expected built-in models with analytic gradients across {}", catalog.len());
    assert!(!derived_models.is_empty(), "expected built-in models with derived_transforms across {}", catalog.len());
    assert_eq!(
        derived_models.len(),
        derived_for_ds_models.len(),
        "every model with derived_transforms must also expose derived_transforms_for_dataset"
    );
}

#[test]
fn builtin_eval_matches_formulas_dsl_for_every_compilable_equation() {
    use curvebook_fit::{CompiledDslModel, builtin_equation_formula};

    let catalog = list_builtin_equations();
    let mut checked = 0_usize;
    let mut mismatches: Vec<String> = Vec::new();

    for entry in &catalog {
        let Some(formula) = builtin_equation_formula(&entry.id) else {
            continue;
        };
        // Skip implicit equations (no `Y =` assignment) and ODE templates (`dY/d`).
        let body = formula.dsl_body.as_str();
        if body.contains("dY/d") || (!body.contains("Y =") && !body.contains("y =")) {
            continue;
        }
        let Ok(dsl) = CompiledDslModel::compile(format!("dsl_{}", entry.id), body) else {
            continue;
        };
        let model = get_builtin_model(&entry.id).unwrap_or_else(|| panic!("missing builtin {}", entry.id));
        let params = interior_params_for(model.as_ref());
        // Map DSL parameter names to built-in parameter values (case-insensitive).
        let mut dsl_params = Vec::with_capacity(dsl.param_count());
        let mut all_mapped = true;
        for dp in dsl.param_names() {
            if let Some(pos) = model.param_names().iter().position(|bp| bp.eq_ignore_ascii_case(dp)) {
                dsl_params.push(params[pos]);
            } else {
                all_mapped = false;
                break;
            }
        }
        if !all_mapped {
            continue;
        }
        let Some(x) = find_valid_x(model.as_ref(), &params, 0) else {
            continue;
        };
        if x.len() != 1 {
            continue;
        }
        let max_ds = if body.contains("<~A>") { 2 } else { 1 };
        for ds in 0..max_ds {
            let (Some(y_builtin), Some(y_dsl)) = (model.eval(&x, &params, ds), dsl.eval(&x, &dsl_params, ds)) else {
                continue;
            };
            checked += 1;
            let scale = y_builtin.abs().max(y_dsl.abs()).max(1.0);
            if (y_builtin - y_dsl).abs() > 1e-9 * scale {
                mismatches.push(format!("{} (ds={ds}, x={x:?}): builtin={y_builtin:e} vs dsl={y_dsl:e} | body=`{body}`", entry.id));
            }
        }
    }

    assert!(checked >= 50, "expected at least 50 built-in equations verified against formulas.rs DSL, got {checked}");
    assert!(mismatches.is_empty(), "builtin eval() vs formulas.rs DSL mismatches ({}):\n{}", mismatches.len(), mismatches.join("\n"));
}

#[test]
fn all_builtin_models_analytic_grad_survives_extreme_corners() {
    let catalog = list_builtin_equations();
    let mut checked_corners = 0_usize;
    let mut failures: Vec<String> = Vec::new();

    for entry in &catalog {
        let model = get_builtin_model(&entry.id).unwrap_or_else(|| panic!("missing builtin {}", entry.id));
        let params = interior_params_for(model.as_ref());
        let Some(x_nom) = find_valid_x(model.as_ref(), &params, 0) else {
            continue;
        };
        let mut g_nom = vec![0.0_f64; model.param_count()];
        if !model.grad(&x_nom, &params, 0, &mut g_nom) {
            continue;
        }

        // Build model-aware corner probes: tiny positive x, large positive x, and c ≈ c50*(1 + 1e-8).
        let mut corners: Vec<(String, Vec<f64>, Vec<f64>)> = Vec::new();
        if x_nom.len() == 1 {
            corners.push(("tiny_x".to_owned(), vec![1e-7], params.clone()));
            corners.push(("large_x".to_owned(), vec![25.0], params.clone()));
            for (idx, name) in model.param_names().iter().enumerate() {
                let low = name.to_ascii_lowercase();
                if (low == "ec50" || low == "ic50" || low == "kd" || low == "km" || low == "khalf") && params[idx] > 0.0 {
                    corners.push((format!("near_{name}"), vec![params[idx] * (1.0 + 1e-8)], params.clone()));
                }
            }
        }

        for (label, xc, pc) in corners {
            let Some(y0) = model.eval(&xc, &pc, 0) else {
                continue;
            };
            if !y0.is_finite() || y0.abs() > 1e100 {
                continue;
            }
            let mut g = vec![0.0_f64; model.param_count()];
            if !model.grad(&xc, &pc, 0, &mut g) {
                failures.push(format!("{} @ {label}: eval={y0:e} succeeded but grad() returned false", entry.id));
                continue;
            }
            if !g.iter().all(|v| v.is_finite()) {
                failures.push(format!("{} @ {label}: grad() returned non-finite {:?}", entry.id, g));
                continue;
            }
            checked_corners += 1;
        }
    }

    assert!(checked_corners >= 50, "expected >= 50 extreme-corner grad checks, got {checked_corners}");
    assert!(failures.is_empty(), "extreme-corner grad() failures ({}):\n{}", failures.len(), failures.join("\n"));
}
