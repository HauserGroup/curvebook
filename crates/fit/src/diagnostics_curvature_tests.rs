//! Focused unit tests for Bates & Watts (1980, 1988) RMS curvature and relative-offset
//! orthogonality diagnostics.

use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, CellCoord, DataSheet, FitMethod, NonlinearFitSpec, SubcolumnMode, TableArchetype, XyTable};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::f_isf;
use curvebook_math::linalg::DenseMatrix;

use super::*;
use crate::diagnostics::compute_hougaard_skewness;
use crate::dsl::CompiledDslModel;
use crate::result::execute_analysis;
use crate::solver::{SolverConfig, fit_nonlinear};
use crate::types::{DataPoint, DatasetSeries, HookContext};
use curvebook_fit_models::error::FitStatus;
use curvebook_fit_models::library::get_builtin_model;

fn make_series(idx: usize, label: &str, xs: &[f64], ys: &[f64]) -> DatasetSeries {
    DatasetSeries {
        data_set_index: idx,
        label: label.to_owned(),
        points: xs.iter().zip(ys.iter()).enumerate().map(|(r, (&x, &y))| DataPoint { row: r, data_set_index: idx, ..DataPoint::xy(x, y) }).collect(),
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }
}

#[test]
fn linear_model_has_zero_intrinsic_and_parameter_effects_curvature() {
    let model = CompiledDslModel::compile("lin_curv", "Y = a + b * X").unwrap();
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let noise = [0.15, -0.22, 0.08, 0.19, -0.14, -0.09, 0.03];
    let ys: Vec<f64> = xs.iter().zip(noise).map(|(&x, e)| 2.5 + 1.8 * x + e).collect();
    let fit = fit_nonlinear(&model, &[make_series(0, "A", &xs, &ys)], &HookContext::default(), &SolverConfig::default()).unwrap();
    assert_eq!(fit.status, FitStatus::Converged);
    let curv = fit.curvature.as_ref().expect("linear fit curvature populated");
    assert!(curv.intrinsic_rms < 1e-10, "expected c_iota ~ 0, got {}", curv.intrinsic_rms);
    assert!(curv.parameter_effects_rms < 1e-10, "expected c_theta ~ 0, got {}", curv.parameter_effects_rms);
    assert_eq!(curv.df_num, 2);
    assert_eq!(curv.df_den, 5);
    let ro = fit.relative_offset_orthogonality.expect("relative offset populated");
    assert!(ro < 1e-8, "converged linear fit relative offset should be tiny, got {ro}");

    // Row-order reversal on a linear model must remain exact zero (no sub-roundoff amplification).
    let xs_rev: Vec<f64> = xs.iter().copied().rev().collect();
    let ys_rev: Vec<f64> = ys.iter().copied().rev().collect();
    let fit_rev = fit_nonlinear(&model, &[make_series(0, "A", &xs_rev, &ys_rev)], &HookContext::default(), &SolverConfig::default()).unwrap();
    let curv_rev = fit_rev.curvature.as_ref().expect("reversed linear fit curvature populated");
    assert_eq!(curv.intrinsic_rms, 0.0, "expected exact 0.0 c_iota on linear model");
    assert_eq!(curv.parameter_effects_rms, 0.0, "expected exact 0.0 c_theta on linear model");
    assert_eq!(curv_rev.intrinsic_rms, 0.0, "expected exact 0.0 c_iota on reversed linear model");
    assert_eq!(curv_rev.parameter_effects_rms, 0.0, "expected exact 0.0 c_theta on reversed linear model");
}

#[test]
fn planar_nonlinear_model_has_zero_intrinsic_and_exact_param_effects_curvature() {
    // y = a^2 + b * x has a flat expectation surface spanned by {1, x}, so c^iota == 0,
    // while the curved coordinate `a^2` gives nonzero c^theta.
    let xs = [-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0];
    let n = xs.len();
    let a = 2.0_f64;
    let b = 1.5_f64;
    let sigma = 0.4_f64;
    let df = n - 2;

    // Because sum(x) = 0, columns [2a * 1] and [x] are orthogonal!
    // Exact c^theta for y = a^2 + b*x at orthogonal design:
    // d_0 = 2 a sqrt(n), V_{..00} = 2 * 1 => U_{:,0,0} = sqrt(2) * sigma * 2 * 1 / (4 a^2 n)
    // A^theta_{0,0,0} = Q_1[:,0]^T U_{:,0,0} = sqrt(2) * sigma / (2 a^2 sqrt(n)).
    // c^theta = sqrt((2 * A^2 + A^2) / (p*(p+2))) = sqrt(3 / 8) * A_000 = sqrt(3/4) * sigma / (2 a^2 sqrt(n)).
    let mut j = DenseMatrix::zeros(n, 2).unwrap();
    for (r, &x) in xs.iter().enumerate() {
        j.set(r, 0, 2.0 * a).unwrap();
        j.set(r, 1, x).unwrap();
    }
    let sw = vec![1.0; n];
    let curv = compute_bates_watts_curvature(&[a, b], &sw, &j, sigma, df, ConfidenceLevel::DEFAULT_95, |th| {
        Some(xs.iter().map(|&x| th[0] * th[0] + th[1] * x).collect())
    })
    .expect("planar nonlinear curvature");

    let expected_c_theta = (3.0_f64 / 4.0).sqrt() * sigma / (2.0 * a * a * (n as f64).sqrt());
    assert!(curv.intrinsic_rms < 1e-12, "planar surface must have c^iota = 0, got {}", curv.intrinsic_rms);
    assert!(
        (curv.parameter_effects_rms - expected_c_theta).abs() < 1e-10 * expected_c_theta,
        "c^theta={} expected={expected_c_theta}",
        curv.parameter_effects_rms
    );
}

#[test]
fn one_param_parabola_matches_exact_geometric_curvature_and_hougaard_identity() {
    // 1D expectation curve eta(theta) = (theta, 0.5 * kappa * theta^2, 0, 0, 0) at theta = 0:
    // geometric curvature = kappa, so intrinsic c^iota = kappa * sigma, c^theta = 0.
    let n = 5;
    let kappa = 0.35_f64;
    let sigma = 0.6_f64;
    let df = n - 1;
    let mut j = DenseMatrix::zeros(n, 1).unwrap();
    j.set(0, 0, 1.0).unwrap();
    let sw = vec![1.0; n];
    let curv = compute_bates_watts_curvature(&[0.0], &sw, &j, sigma, df, ConfidenceLevel::DEFAULT_95, |th| {
        Some(vec![th[0], 0.5 * kappa * th[0] * th[0], 0.0, 0.0, 0.0])
    })
    .expect("1D parabola curvature");

    let f_crit = f_isf(0.05, 1.0, df as f64).unwrap();
    let expected_iota = kappa * sigma;
    assert!((curv.intrinsic_rms - expected_iota).abs() < 1e-10, "c_iota={} expected={expected_iota}", curv.intrinsic_rms);
    assert!(curv.parameter_effects_rms < 1e-12, "c_theta={} expected 0", curv.parameter_effects_rms);
    assert!((curv.intrinsic_scaled - expected_iota * f_crit.sqrt()).abs() < 1e-10);
    assert!((curv.critical_curvature - 1.0 / (2.0 * f_crit.sqrt())).abs() < 1e-12);

    // 1D parameter-effects curve y_i = theta^2 at theta = a > 0:
    // exact identity |g_1| = 3 * c^theta and c^iota = 0.
    let a = 3.0_f64;
    let mut j2 = DenseMatrix::zeros(n, 1).unwrap();
    for r in 0..n {
        j2.set(r, 0, 2.0 * a).unwrap();
    }
    let curv2 =
        compute_bates_watts_curvature(&[a], &sw, &j2, sigma, df, ConfidenceLevel::DEFAULT_95, |th| Some(vec![th[0] * th[0]; n])).expect("1D y=a^2");
    let mut cov_u = DenseMatrix::zeros(1, 1).unwrap();
    cov_u.set(0, 0, 1.0 / (4.0 * a * a * (n as f64))).unwrap();
    let g1 = compute_hougaard_skewness(&[a], &sw, &j2, &cov_u, sigma, |th| Some(vec![th[0] * th[0]; n]));
    let expected_theta = sigma / (2.0 * a * a * (n as f64).sqrt());
    assert!(curv2.intrinsic_rms < 1e-12);
    assert!((curv2.parameter_effects_rms - expected_theta).abs() < 1e-10);
    assert!((g1[0].abs() - 3.0 * curv2.parameter_effects_rms).abs() < 1e-10);
}

#[test]
fn extreme_scale_invariance_from_1e_neg120_to_1e_pos120() {
    let xs_base = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
    let n = xs_base.len();
    let vmax = 10.0_f64;
    let km = 1.5_f64;
    let sigma = 0.25_f64;
    let df = n - 2;
    let sw = vec![1.0; n];

    let eval_curv = |scale_y: f64, scale_x: f64| -> BatesWattsCurvature {
        let th = [vmax * scale_y, km * scale_x];
        let xs: Vec<f64> = xs_base.iter().map(|&x| x * scale_x).collect();
        let mut j = DenseMatrix::zeros(n, 2).unwrap();
        for (r, &x) in xs.iter().enumerate() {
            let denom = th[1] + x;
            j.set(r, 0, x / denom).unwrap();
            j.set(r, 1, -th[0] * x / (denom * denom)).unwrap();
        }
        compute_bates_watts_curvature(&th, &sw, &j, sigma * scale_y, df, ConfidenceLevel::DEFAULT_95, |p| {
            Some(xs.iter().map(|&x| p[0] * x / (p[1] + x)).collect())
        })
        .expect("extreme scale curvature must succeed")
    };

    let base = eval_curv(1.0, 1.0);
    for (sy, sx) in [(1e-120, 1e-120), (1e120, 1e120), (1e-120, 1e120), (1e120, 1e-120)] {
        let scaled = eval_curv(sy, sx);
        assert!(
            (scaled.intrinsic_rms - base.intrinsic_rms).abs() < 1e-5 * base.intrinsic_rms.max(1e-12),
            "scale=({sy:e},{sx:e}): c_iota={} base={}",
            scaled.intrinsic_rms,
            base.intrinsic_rms
        );
        assert!(
            (scaled.parameter_effects_rms - base.parameter_effects_rms).abs() < 1e-5 * base.parameter_effects_rms.max(1e-12),
            "scale=({sy:e},{sx:e}): c_theta={} base={}",
            scaled.parameter_effects_rms,
            base.parameter_effects_rms
        );
    }
}

#[test]
fn degenerate_inputs_return_none_cleanly() {
    let mut j = DenseMatrix::zeros(5, 2).unwrap();
    for r in 0..5 {
        j.set(r, 0, 1.0).unwrap();
        j.set(r, 1, r as f64).unwrap();
    }
    let sw = vec![1.0; 5];
    let eval_lin = |th: &[f64]| Some((0..5).map(|r| th[0] + th[1] * (r as f64)).collect());

    // p == 0
    let j0 = DenseMatrix::zeros(5, 0).unwrap();
    assert!(compute_bates_watts_curvature(&[], &sw, &j0, 1.0, 5, ConfidenceLevel::DEFAULT_95, |_| Some(vec![0.0; 5])).is_none());
    // df == 0
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw, &j, 1.0, 0, ConfidenceLevel::DEFAULT_95, eval_lin).is_none());
    // n <= p
    let j_sq = DenseMatrix::zeros(2, 2).unwrap();
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &[1.0, 1.0], &j_sq, 1.0, 1, ConfidenceLevel::DEFAULT_95, |_| Some(vec![0.0; 2])).is_none());
    // sigma_w <= 0 or NaN / Inf
    for bad_s in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw, &j, bad_s, 3, ConfidenceLevel::DEFAULT_95, eval_lin).is_none());
    }
    // p > 10
    let mut j11 = DenseMatrix::zeros(15, 11).unwrap();
    for c in 0..11 {
        j11.set(c, c, 1.0).unwrap();
    }
    assert!(compute_bates_watts_curvature(&[1.0; 11], &[1.0; 15], &j11, 1.0, 4, ConfidenceLevel::DEFAULT_95, |_| Some(vec![0.0; 15])).is_none());
    // Rank-deficient J (duplicate columns)
    let mut j_sing = DenseMatrix::zeros(5, 2).unwrap();
    for r in 0..5 {
        j_sing.set(r, 0, 1.0).unwrap();
        j_sing.set(r, 1, 2.0).unwrap();
    }
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw, &j_sing, 1.0, 3, ConfidenceLevel::DEFAULT_95, eval_lin).is_none());
    assert!(compute_relative_offset_orthogonality(&j_sing, &[0.1, -0.1, 0.2, -0.2, 0.0], 3).is_none());
    // Zero residual vector -> None (0/0)
    assert!(compute_relative_offset_orthogonality(&j, &[0.0; 5], 3).is_none());
    // Non-finite residual -> None
    assert!(compute_relative_offset_orthogonality(&j, &[0.1, f64::NAN, 0.2, -0.1, 0.0], 3).is_none());
}

#[test]
fn relative_offset_orthogonality_zero_for_orthogonal_and_increases_with_tangential_perturbation() {
    let mut j = DenseMatrix::zeros(6, 2).unwrap();
    for r in 0..6 {
        j.set(r, 0, 1.0).unwrap();
        j.set(r, 1, (r as f64) - 2.5).unwrap();
    }
    // Purely normal residual: orthogonal to both [1,1,1,1,1,1] and [-2.5,-1.5,-0.5,0.5,1.5,2.5].
    let r_orth = [1.0, -2.0, 1.0, 1.0, -2.0, 1.0];
    let ro_orth = compute_relative_offset_orthogonality(&j, &r_orth, 4).expect("orthogonal residual");
    assert!(ro_orth < 1e-12, "orthogonal residual must have ~0 relative offset, got {ro_orth}");

    // Add tangential component `0.5 * col_0` (norm^2 = 0.25 * 6 = 1.5; normal norm^2 = 12).
    // Exact rel_offset = sqrt((1.5 / 2) / (12.0 / 4)) = sqrt(0.75 / 3.0) = 0.5.
    let r_pert: Vec<f64> = r_orth.iter().map(|&v| v + 0.5).collect();
    let ro_pert = compute_relative_offset_orthogonality(&j, &r_pert, 4).expect("perturbed residual");
    assert!((ro_pert - 0.5).abs() < 1e-12, "expected exact 0.5, got {ro_pert}");

    // Scale invariance at 1e-120 and 1e+120.
    for scale in [1e-120, 1e120] {
        let r_s: Vec<f64> = r_pert.iter().map(|&v| v * scale).collect();
        let ro_s = compute_relative_offset_orthogonality(&j, &r_s, 4).expect("scaled residual");
        assert!((ro_s - 0.5).abs() < 1e-12, "scale={scale:e} got {ro_s}");
    }
}

#[test]
fn solver_skips_curvature_for_robust_poisson_and_exact_zero_var_and_propagates_result_sheet() {
    let model = get_builtin_model("michaelis_menten").unwrap();
    let xs = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
    let ys_exact: Vec<f64> = xs.iter().map(|&x| 100.0 * x / (2.0 + x)).collect();
    let ys_noisy: Vec<f64> = xs.iter().zip([2.5, -3.1, 1.8, -2.4, 3.0, -1.9]).map(|(&x, e)| 100.0 * x / (2.0 + x) + e).collect();

    // Exact zero-residual fit -> None
    let fit_exact =
        fit_nonlinear(model.as_ref(), &[make_series(0, "Exact", &xs, &ys_exact)], &HookContext::default(), &SolverConfig::default()).unwrap();
    assert!(fit_exact.curvature.is_none());
    assert!(fit_exact.relative_offset_orthogonality.is_none());

    // RobustCauchy -> None
    let fit_robust = fit_nonlinear(
        model.as_ref(),
        &[make_series(0, "Noisy", &xs, &ys_noisy)],
        &HookContext::default(),
        &SolverConfig { method: FitMethod::RobustCauchy, ..SolverConfig::default() },
    )
    .unwrap();
    assert!(fit_robust.curvature.is_none());
    assert!(fit_robust.relative_offset_orthogonality.is_none());

    // PoissonDeviance -> None
    let ys_counts = [18.0, 32.0, 51.0, 68.0, 79.0, 89.0];
    let fit_poisson = fit_nonlinear(
        model.as_ref(),
        &[make_series(0, "Counts", &xs, &ys_counts)],
        &HookContext::default(),
        &SolverConfig { method: FitMethod::PoissonDeviance, ..SolverConfig::default() },
    )
    .unwrap();
    assert!(fit_poisson.curvature.is_none());
    assert!(fit_poisson.relative_offset_orthogonality.is_none());

    // Converged least squares -> populated on NonlinearFitResult, FittedDatasetResult, and ResultSheet
    let fit_ls =
        fit_nonlinear(model.as_ref(), &[make_series(0, "Noisy", &xs, &ys_noisy)], &HookContext::default(), &SolverConfig::default()).unwrap();
    assert!(fit_ls.curvature.is_some());
    assert!(fit_ls.datasets[0].curvature.is_some());
    assert!(fit_ls.relative_offset_orthogonality.is_some());

    // End-to-end ResultSheet emits GOF rows and scalars, and zero warning banner when scaled <= 0.5
    let xy = XyTable::new(SubcolumnMode::Single, 1, xs.len()).unwrap();
    let mut sheet = DataSheet::new("sheet-curv", "MM", TableArchetype::Xy(xy)).unwrap();
    for (r, (&x, &y)) in xs.iter().zip(ys_noisy.iter()).enumerate() {
        sheet.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        sheet.set_cell(CellCoord::new(r, 0, 0), Cell::number(y)).unwrap();
    }
    let nl = NonlinearFitSpec::new("michaelis_menten");
    let spec = AnalysisSpec::new("fit-curv", "sheet-curv", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let out = execute_analysis(&spec, &sheet, &HookContext::default()).unwrap();
    let gof = out.tabs.iter().find(|t| t.id == "nonlinear_gof").expect("GOF tab");
    assert!(gof.row_labels.iter().any(|l| l == "Intrinsic curvature (Bates-Watts c_iota)"));
    assert!(gof.row_labels.iter().any(|l| l == "Parameter-effects curvature (Bates-Watts c_theta)"));
    assert!(out.lookup_scalar("bates_watts_c_intrinsic", None).is_some());
    assert!(out.lookup_scalar("bates_watts_c_param_effects", None).is_some());
    assert!(out.lookup_scalar("relative_offset_orthogonality", None).is_some());
    // Low-curvature Michaelis-Menten fit should not emit a curvature warning banner.
    assert!(!out.checklist.iter().any(|c| c.assumption.contains("Bates-Watts")));
}

#[test]
fn checklist_warning_emits_only_above_guide_and_has_no_remediation() {
    let low = BatesWattsCurvature {
        intrinsic_rms: 0.05,
        parameter_effects_rms: 0.10,
        intrinsic_scaled: 0.20,
        parameter_effects_scaled: 0.49,
        critical_curvature: 0.25,
        df_num: 2,
        df_den: 10,
    };
    assert!(build_curvature_checklist_item(&low, None).is_none());

    let high_param = BatesWattsCurvature { parameter_effects_scaled: 0.85, ..low.clone() };
    let item_p = build_curvature_checklist_item(&high_param, None).expect("param-effects warning");
    assert_eq!(item_p.status, ChecklistStatus::Warn);
    assert!(item_p.remediation.is_none());
    assert!(item_p.explanation.contains("Parameter-effects curvature"));

    let high_iota = BatesWattsCurvature { intrinsic_scaled: 0.72, ..low.clone() };
    let item_i = build_curvature_checklist_item(&high_iota, Some("Curve A")).expect("intrinsic warning");
    assert_eq!(item_i.status, ChecklistStatus::Warn);
    assert!(item_i.remediation.is_none());
    assert!(item_i.assumption.contains("(Curve A)"));
    assert!(item_i.explanation.contains("Expectation-surface (intrinsic) curvature"));

    let high_both = BatesWattsCurvature { intrinsic_scaled: 0.72, parameter_effects_scaled: 1.15, ..low };
    let item_b = build_curvature_checklist_item(&high_both, None).expect("both warning");
    assert_eq!(item_b.status, ChecklistStatus::Warn);
    assert!(item_b.remediation.is_none());
    assert!(item_b.explanation.contains("Both intrinsic"));
}
