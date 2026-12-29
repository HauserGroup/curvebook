#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Distant-X predictor guards (`CB-2031` & siblings) and extreme-scale / huge-offset equivariance
//! guards across statistical tests, regressions, curve fits, multivariate analyses, and transforms.

use super::{
    AuditOpts, ExpectedFinding, MvCol, Report, ViolationKind, audit_result_sheet, check_no_silent_cell_drop, create_column_nums,
    create_grouped_replicates, create_mv_sheet, create_xy_single, create_xy_subcols, new_session, run_allow_failed,
};
use crate::prelude::*;

// ---------------------------------------------------------------------------
// First-order MLE score-equation helpers (D1-pure optimality, zero magic floats)
// ---------------------------------------------------------------------------

fn extract_glm_beta_se(sheet: &ResultSheet) -> Option<(f64, f64, Option<f64>, Option<f64>)> {
    let tab = sheet.tabs.iter().find(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals)?;
    let beta_col = tab.column_headers.iter().position(|h| {
        let l = h.trim().to_ascii_lowercase();
        l == "beta" || l == "estimate" || l == "coefficient"
    })?;
    let se_col = tab.column_headers.iter().position(|h| {
        let l = h.trim().to_ascii_lowercase();
        l == "se (beta)" || l == "se" || l == "std. error"
    });
    let b0 = tab.rows.first()?.get(beta_col)?.as_f64()?;
    let b1 = tab.rows.get(1)?.get(beta_col)?.as_f64()?;
    let se0 = se_col.and_then(|c| tab.rows.first().and_then(|r| r.get(c)).and_then(ResultCell::as_f64));
    let se1 = se_col.and_then(|c| tab.rows.get(1).and_then(|r| r.get(c)).and_then(ResultCell::as_f64));
    Some((b0, b1, se0, se1))
}

fn logistic_score_residual(xs: &[f64], ys: &[f64], b0: f64, b1: f64) -> (f64, f64) {
    let (mut g0, mut g1, mut scale1) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let eta = b0 + b1 * x;
        let p = if eta >= 0.0 {
            1.0 / (1.0 + (-eta).exp())
        } else {
            let e = eta.exp();
            e / (1.0 + e)
        };
        let r = y - p;
        g0 += r;
        g1 += x * r;
        scale1 += (x * y).abs();
    }
    (g0.abs() / (xs.len() as f64).max(1.0), g1.abs() / scale1.max(1.0))
}

fn poisson_score_residual(xs: &[f64], ys: &[f64], b0: f64, b1: f64) -> (f64, f64) {
    let (mut g0, mut g1, mut sy, mut sxy) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let eta = b0 + b1 * x;
        let mu = if eta < -745.0 { 0.0 } else { eta.exp() };
        let r = y - mu;
        g0 += r;
        g1 += x * r;
        sy += y.abs();
        sxy += (x * y).abs();
    }
    (g0.abs() / sy.max(1.0), g1.abs() / sxy.max(1.0))
}

fn negbin_score_residual(xs: &[f64], ys: &[f64], b0: f64, b1: f64, theta: f64) -> (f64, f64) {
    let (mut g0, mut g1, mut swy, mut swxy) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let eta = b0 + b1 * x;
        let mu = if eta < -745.0 { 0.0 } else { eta.exp() };
        let w = theta / (theta + mu);
        let r = (y - mu) * w;
        g0 += r;
        g1 += x * r;
        swy += (y * w).abs();
        swxy += (x * y * w).abs();
    }
    (g0.abs() / swy.max(1.0), g1.abs() / swxy.max(1.0))
}

// ---------------------------------------------------------------------------
// 1. Distant X (Non-Separating MLE Score Optimality, Separation, Constant Y)
// ---------------------------------------------------------------------------

#[test]
fn distant_x_non_separating_mle_separation_and_constant_y() {
    let mut report = Report::default();
    for &x_far in &[3_000.0, 1e4, 1e8] {
        audit_distant_x_logistic_pair(x_far, &mut report);
        audit_distant_x_count_glms(x_far, &mut report);
    }
    audit_distant_x_other_models(&mut report);
    audit_distant_x_separated_logistic(&mut report);
    audit_distant_x_constant_y(&mut report);
    const EXPECTED: &[ExpectedFinding] = &[ExpectedFinding {
        id: "F15",
        kind: ViolationKind::SeparatedDataFakeWaldInference,
        case: "distant_x/separated/logistic_glm",
        expected_count: 3,
        pinned_by: "crates/stats-regression/tests/core_suite/regression.rs:396-397, 1194-1227",
    }];
    report.finish_with_expected("distant_x_non_separating_mle_separation_and_constant_y", EXPECTED);
}

fn audit_distant_x_logistic_pair(x_far: f64, report: &mut Report) {
    let xs_log = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 4.0, 4.0, 4.0, 8.0, 8.0, 8.0, 16.0, 16.0, 16.0, x_far];
    let ys_log = vec![1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let xs_opt: Vec<Option<f64>> = xs_log.iter().copied().map(Some).collect();
    let ys_opt: Vec<Option<f64>> = ys_log.iter().copied().map(Some).collect();

    let mut s = new_session();
    create_mv_sheet(&mut s, "mv", &[MvCol::Num("Y", &ys_opt), MvCol::Num("X", &xs_opt)]);
    let case_glm = format!("distant_x/logistic_glm/xfar_{x_far:.0e}");
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "r", "kind": "logistic_glm", "response_column": 0, "predictor_columns": [1] }),
        &case_glm,
        report,
    ) {
        audit_result_sheet(&sheet, &case_glm, AuditOpts::basic_hygiene(), report);
        if !sheet.is_computed_up_to_date() || sheet.lookup_scalar("Converged", None) != Some(1.0) {
            report.push(
                ViolationKind::DistantXEarlyStopOrBadScore,
                &case_glm,
                format!("failed to converge (status={:?}, converged={:?})", sheet.status, sheet.lookup_scalar("Converged", None)),
            );
        } else if let Some((b0, b1, se0, se1)) = extract_glm_beta_se(&sheet) {
            let (r0, r1) = logistic_score_residual(&xs_log, &ys_log, b0, b1);
            if !b0.is_finite() || !b1.is_finite() || se0.is_none_or(|v| !v.is_finite() || v <= 0.0) || se1.is_none_or(|v| !v.is_finite() || v <= 0.0)
            {
                report.push(
                    ViolationKind::DistantXEarlyStopOrBadScore,
                    &case_glm,
                    format!("non-finite/zero SE: b=({b0},{b1}), se=({se0:?},{se1:?})"),
                );
            } else if r0 > 1e-4 || r1 > 1e-3 {
                report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_glm, format!("MLE score not zero: |g0|/n={r0:.3e}, |g1|/s={r1:.3e}"));
            }
        } else {
            report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_glm, "missing finite beta estimates");
        }
    }

    let mut s_sl = new_session();
    create_xy_single(&mut s_sl, "xy", &xs_log, &[&ys_log]);
    let case_sl = format!("distant_x/simple_logistic/xfar_{x_far:.0e}");
    if let Some(sheet) =
        run_allow_failed(&mut s_sl, "stats.run", json!({ "source_sheet_id": "xy", "sheet_id": "r", "kind": "simple_logistic" }), &case_sl, report)
    {
        audit_result_sheet(&sheet, &case_sl, AuditOpts::basic_hygiene(), report);
        let b0 = sheet.lookup_scalar("Beta0", Some(0));
        let b1 = sheet.lookup_scalar("Beta1", Some(0));
        let se1 = sheet.lookup_scalar("SE_Beta1", Some(0));
        if !sheet.is_computed_up_to_date() || b0.is_none() || b1.is_none() || se1.is_none_or(|v| !v.is_finite() || v <= 0.0) {
            report.push(
                ViolationKind::DistantXEarlyStopOrBadScore,
                &case_sl,
                format!("failed or missing SE on finite-MLE distant-X data (status={:?}, b0={b0:?}, b1={b1:?}, se1={se1:?})", sheet.status),
            );
        } else if let (Some(b0), Some(b1)) = (b0, b1) {
            let (r0, r1) = logistic_score_residual(&xs_log, &ys_log, b0, b1);
            if r0 > 1e-4 || r1 > 1e-3 {
                report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_sl, format!("MLE score not zero: |g0|/n={r0:.3e}, |g1|/s={r1:.3e}"));
            }
        }
    }
}

fn audit_distant_x_count_glms(x_far: f64, report: &mut Report) {
    let xs_cnt = vec![0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 4.0, 4.0, 8.0, 8.0, 24.0, 24.0, 48.0, 48.0, 96.0, 96.0, 240.0, 240.0, x_far];
    let ys_pois = vec![100.0, 95.0, 62.0, 58.0, 36.0, 40.0, 14.0, 12.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let ys_nb = vec![130.0, 60.0, 90.0, 31.0, 20.0, 55.0, 22.0, 6.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let xc_opt: Vec<Option<f64>> = xs_cnt.iter().copied().map(Some).collect();
    let yp_opt: Vec<Option<f64>> = ys_pois.iter().copied().map(Some).collect();
    let ynb_opt: Vec<Option<f64>> = ys_nb.iter().copied().map(Some).collect();

    let mut sp = new_session();
    create_mv_sheet(&mut sp, "mv", &[MvCol::Num("Y", &yp_opt), MvCol::Num("X", &xc_opt)]);
    let case_p = format!("distant_x/poisson_glm/xfar_{x_far:.0e}");
    if let Some(sheet) = run_allow_failed(
        &mut sp,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "r", "kind": "poisson_glm", "response_column": 0, "predictor_columns": [1] }),
        &case_p,
        report,
    ) {
        audit_result_sheet(&sheet, &case_p, AuditOpts::basic_hygiene(), report);
        if !sheet.is_computed_up_to_date() || sheet.lookup_scalar("Converged", None) != Some(1.0) {
            report.push(
                ViolationKind::DistantXEarlyStopOrBadScore,
                &case_p,
                format!("did not converge (status={:?}, converged={:?})", sheet.status, sheet.lookup_scalar("Converged", None)),
            );
        } else if let Some((b0, b1, se0, se1)) = extract_glm_beta_se(&sheet) {
            let (r0, r1) = poisson_score_residual(&xs_cnt, &ys_pois, b0, b1);
            if se0.is_none_or(|v| !v.is_finite() || v <= 0.0) || se1.is_none_or(|v| !v.is_finite() || v <= 0.0) {
                report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_p, format!("missing/non-positive SE: ({se0:?}, {se1:?})"));
            } else if r0 > 1e-4 || r1 > 1e-3 {
                report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_p, format!("MLE score not zero: |g0|/sy={r0:.3e}, |g1|/sxy={r1:.3e}"));
            }
        } else {
            report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_p, "missing beta estimates");
        }
    }

    let mut sn = new_session();
    create_mv_sheet(&mut sn, "mv", &[MvCol::Num("Y", &ynb_opt), MvCol::Num("X", &xc_opt)]);
    let case_nb = format!("distant_x/negbin_glm/xfar_{x_far:.0e}");
    if let Some(sheet) = run_allow_failed(
        &mut sn,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "r", "kind": "negbin_glm", "response_column": 0, "predictor_columns": [1] }),
        &case_nb,
        report,
    ) {
        audit_result_sheet(&sheet, &case_nb, AuditOpts::basic_hygiene(), report);
        if !sheet.is_computed_up_to_date() || sheet.lookup_scalar("Converged", None) != Some(1.0) {
            report.push(
                ViolationKind::DistantXEarlyStopOrBadScore,
                &case_nb,
                format!("did not converge (status={:?}, converged={:?})", sheet.status, sheet.lookup_scalar("Converged", None)),
            );
        } else if let (Some((b0, b1, se0, se1)), Some(theta)) = (extract_glm_beta_se(&sheet), sheet.lookup_scalar("Dispersion (theta)", None)) {
            let (r0, r1) = negbin_score_residual(&xs_cnt, &ys_nb, b0, b1, theta);
            if se0.is_none_or(|v| !v.is_finite() || v <= 0.0) || se1.is_none_or(|v| !v.is_finite() || v <= 0.0) {
                report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_nb, format!("missing/non-positive SE: ({se0:?}, {se1:?})"));
            } else if r0 > 1e-3 || r1 > 5e-3 {
                report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_nb, format!("NB2 score not zero: |g0|={r0:.3e}, |g1|={r1:.3e}"));
            }
        } else {
            report.push(ViolationKind::DistantXEarlyStopOrBadScore, &case_nb, "missing beta/theta estimates");
        }
    }
}

fn audit_distant_x_other_models(report: &mut Report) {
    let xs_far = [0.0, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 3_000.0];
    let ys_exp = [100.0, 61.0, 37.0, 13.5, 1.8, 0.05, 0.01, 0.0];
    let mut s = new_session();
    create_xy_single(&mut s, "xy-far", &xs_far, &[&ys_exp]);
    for (cmd, params, name) in [
        ("fit.run", json!({ "source_sheet_id": "xy-far", "sheet_id": "r1", "kind": "linear" }), "linear"),
        ("fit.run", json!({ "source_sheet_id": "xy-far", "sheet_id": "r2", "kind": "nonlinear", "equation_id": "straight_line" }), "nl_straight"),
        (
            "fit.run",
            json!({ "source_sheet_id": "xy-far", "sheet_id": "r3", "kind": "nonlinear", "equation_id": "exponential_one_phase_decay" }),
            "nl_exp_decay",
        ),
    ] {
        let case = format!("distant_x/{name}/xfar_3000");
        if let Some(sheet) = run_allow_failed(&mut s, cmd, params, &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
        }
    }
    let times: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].into_iter().map(Some).collect();
    let status: Vec<Option<f64>> = [1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0].into_iter().map(Some).collect();
    let x_cox: Vec<Option<f64>> = xs_far.iter().copied().map(Some).collect();
    create_mv_sheet(&mut s, "mv-cox", &[MvCol::Num("T", &times), MvCol::Num("S", &status), MvCol::Num("X", &x_cox)]);
    let case_cox = "distant_x/cox_ph/xfar_3000";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-cox", "sheet_id": "rcox", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2] }),
        case_cox,
        report,
    ) {
        audit_result_sheet(&sheet, case_cox, AuditOpts::basic_hygiene(), report);
    }
    let case_corr = "distant_x/correlation/xfar_3000";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-cox", "sheet_id": "rcorr", "kind": "correlation", "method": "pearson", "selected_data_sets": [0, 2] }),
        case_corr,
        report,
    ) {
        audit_result_sheet(&sheet, case_corr, AuditOpts::basic_hygiene(), report);
    }
}

fn audit_distant_x_separated_logistic(report: &mut Report) {
    let xs_sep = [-3.0, -2.0, -1.0, 1.0, 2.0, 3.0, 1e4];
    let ys_sep = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let xs_opt: Vec<Option<f64>> = xs_sep.iter().copied().map(Some).collect();
    let ys_opt: Vec<Option<f64>> = ys_sep.iter().copied().map(Some).collect();
    let mut s = new_session();
    create_mv_sheet(&mut s, "mv-sep", &[MvCol::Num("Y", &ys_opt), MvCol::Num("X", &xs_opt)]);
    let case_glm = "distant_x/separated/logistic_glm";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-sep", "sheet_id": "rg", "kind": "logistic_glm", "response_column": 0, "predictor_columns": [1] }),
        case_glm,
        report,
    ) {
        audit_result_sheet(&sheet, case_glm, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date() {
            check_no_fake_wald_on_separated(&sheet, case_glm, report);
        }
    }
    create_xy_single(&mut s, "xy-sep", &xs_sep, &[&ys_sep]);
    let case_sl = "distant_x/separated/simple_logistic";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "xy-sep", "sheet_id": "rs", "kind": "simple_logistic" }), case_sl, report)
    {
        audit_result_sheet(&sheet, case_sl, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date() {
            if let Some(wp) = sheet.lookup_scalar("Wald_P", Some(0))
                && wp < 0.05
            {
                report.push(ViolationKind::SeparatedDataFakeWaldInference, case_sl, format!("separated data published significant Wald_P={wp}"));
            }
            check_no_fake_wald_on_separated(&sheet, case_sl, report);
        }
    }
}

fn audit_distant_x_constant_y(report: &mut Report) {
    let xs_far = [1.0, 2.0, 3.0, 4.0, 5.0, 1e8];
    let ys_const = [0.1; 6];
    let mut s = new_session();
    create_xy_single(&mut s, "xy-cy", &xs_far, &[&ys_const]);
    for (cmd, params, name) in [
        ("fit.run", json!({ "source_sheet_id": "xy-cy", "sheet_id": "r1", "kind": "linear" }), "linear"),
        ("fit.run", json!({ "source_sheet_id": "xy-cy", "sheet_id": "r2", "kind": "nonlinear", "equation_id": "straight_line" }), "nl_straight"),
    ] {
        let case = format!("distant_x/const_y/{name}");
        if let Some(sheet) = run_allow_failed(&mut s, cmd, params, &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
        }
    }
    let xo: Vec<Option<f64>> = xs_far.iter().copied().map(Some).collect();
    let yo: Vec<Option<f64>> = ys_const.iter().copied().map(Some).collect();
    create_mv_sheet(&mut s, "mv-cy", &[MvCol::Num("Y", &yo), MvCol::Num("X", &xo)]);
    for (kind, extra, opts) in [
        ("linear_glm", json!({ "response_column": 0, "predictor_columns": [1] }), AuditOpts::constant_null_continuous_model()),
        ("correlation", json!({ "method": "pearson" }), AuditOpts::constant_null()),
    ] {
        let mut p = extra;
        p["source_sheet_id"] = json!("mv-cy");
        p["sheet_id"] = json!("r");
        p["kind"] = json!(kind);
        let case = format!("distant_x/const_y/{kind}");
        if let Some(sheet) = run_allow_failed(&mut s, "stats.run", p, &case, report) {
            audit_result_sheet(&sheet, &case, opts, report);
        }
    }
}

fn check_no_fake_wald_on_separated(sheet: &ResultSheet, case: &str, report: &mut Report) {
    for tab in &sheet.tabs {
        if tab.kind != ResultTabKind::ParametersAndConfidenceIntervals {
            continue;
        }
        for (r_idx, row) in tab.rows.iter().enumerate() {
            let row_lbl = tab.row_labels.get(r_idx).map_or("", String::as_str);
            if row_lbl.to_ascii_lowercase().contains("intercept") || row_lbl.eq_ignore_ascii_case("beta0") {
                continue;
            }
            for (c_idx, cell) in row.iter().enumerate() {
                let col_hdr = tab.column_headers.get(c_idx).map_or("", String::as_str);
                match cell {
                    ResultCell::PValue { raw, .. } if *raw < 0.05 => {
                        report.push(
                            ViolationKind::SeparatedDataFakeWaldInference,
                            case,
                            format!(
                                "tab `{}` row `{row_lbl}` col `{col_hdr}` published significant Wald P={raw} on completely separated data",
                                tab.id
                            ),
                        );
                    }
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => {
                        report.push(
                            ViolationKind::SeparatedDataFakeWaldInference,
                            case,
                            format!(
                                "tab `{}` row `{row_lbl}` col `{col_hdr}` published finite Wald CI [{lo}, {hi}] on completely separated data",
                                tab.id
                            ),
                        );
                    }
                    _ => {}
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Extreme Scales & Huge-Offset Tiny-Spread Equivariance
// ---------------------------------------------------------------------------

fn check_scale_invariant_scalar(base: &ResultSheet, scaled: &ResultSheet, key: &str, ds_idx: Option<usize>, case: &str, report: &mut Report) {
    if !scaled.is_computed_up_to_date() {
        return;
    }
    let Some(b_val) = base.lookup_scalar(key, ds_idx) else {
        if base.is_computed_up_to_date() {
            report.push(
                ViolationKind::ScaleEquivarianceFailure,
                case,
                format!("baseline sheet is UpToDate but missing expected scalar `{key}` (ds_idx={ds_idx:?}) — key mismatch"),
            );
        }
        return;
    };
    let Some(s_val) = scaled.lookup_scalar(key, ds_idx) else {
        report.push(
            ViolationKind::ScaleEquivarianceFailure,
            case,
            format!("scalar `{key}` silently vanished to Empty under UpToDate (base={b_val:.6e})"),
        );
        return;
    };
    let tol = 1e-4 * b_val.abs().max(1.0);
    if !s_val.is_finite() || (s_val - b_val).abs() > tol {
        report.push(
            ViolationKind::ScaleEquivarianceFailure,
            case,
            format!("scalar `{key}` broke scale equivariance: base={b_val:.8e}, scaled={s_val:.8e}"),
        );
    }
}

#[test]
fn extreme_scales_and_huge_offset_equivariance() {
    let mut report = Report::default();
    audit_scale_one_way_and_two_group(&mut report);
    audit_scale_factorial_ancova_manova(&mut report);
    audit_scale_regression_multivariate_and_cox(&mut report);
    audit_scale_frequency_row_stats_and_normalize(&mut report);
    report.finish("extreme_scales_and_huge_offset_equivariance");
}

fn audit_scale_one_way_and_two_group(report: &mut Report) {
    let g0 = [10.0, 11.0, 9.0, 12.0, 10.0, 12.0];
    let g1 = [13.0, 15.0, 12.0, 16.0, 14.0, 15.0];
    let g2 = [18.0, 20.0, 17.0, 21.0, 19.0, 20.0];
    let scales: &[(&str, f64)] = &[
        ("1e-12", 1e-12),
        ("1e-9", 1e-9),
        ("1e-100", 1e-100),
        ("1e-160", 1e-160),
        ("1e-300", 1e-300),
        ("min_pos", f64::MIN_POSITIVE),
        ("5e-324", 5e-324),
        ("1e12", 1e12),
        ("1e150", 1e150),
        ("1e160", 1e160),
        ("2^900", 2.0_f64.powi(900)),
    ];

    let mut s_base = new_session();
    create_column_nums(&mut s_base, "d", "paired", &[&g0, &g1, &g2]);
    let one_way_specs: &[(&str, Value, &str)] = &[
        ("ordinary", json!({ "kind": "ordinary_one_way_anova", "multiplicity": "none" }), "P value"),
        ("welch", json!({ "kind": "welch_anova", "multiplicity": "none" }), "P value"),
        ("rm", json!({ "kind": "rm_one_way_anova", "geisser_greenhouse": false, "multiplicity": "none" }), "P value"),
        ("rm_reml", json!({ "kind": "rm_one_way_anova", "mixed_effects_reml": true, "multiplicity": "none" }), "P value"),
    ];
    let bases: Vec<Option<ResultSheet>> = one_way_specs
        .iter()
        .map(|(n, p, _)| {
            let mut params = p.clone();
            params["source_sheet_id"] = json!("d");
            params["sheet_id"] = json!(format!("b-{n}"));
            run_allow_failed(&mut s_base, "stats.run", params, &format!("scale/one_way/{n}/base"), report)
        })
        .collect();

    for &(s_lbl, scale) in scales {
        let s0: Vec<f64> = g0.iter().map(|v| v * scale).collect();
        let s1: Vec<f64> = g1.iter().map(|v| v * scale).collect();
        let s2: Vec<f64> = g2.iter().map(|v| v * scale).collect();
        if s0.iter().chain(&s1).chain(&s2).any(|v| !v.is_finite()) {
            continue;
        }
        let mut s = new_session();
        create_column_nums(&mut s, "d", "paired", &[&s0, &s1, &s2]);
        for (idx, (n, p, p_key)) in one_way_specs.iter().enumerate() {
            let mut params = p.clone();
            params["source_sheet_id"] = json!("d");
            params["sheet_id"] = json!("r");
            let case = format!("scale/one_way/{n}/{s_lbl}");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", params, &case, report) {
                audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
                if let Some(base) = &bases[idx] {
                    // At 5e-324, IEEE-754 subnormals have only ~4 bits of mantissa, so exact mean
                    // rounding can legitimately shift P slightly; check strict 1e-4 equivariance on
                    // all normal scales (down to f64::MIN_POSITIVE) and non-collapse + cell retention on 5e-324.
                    if s_lbl != "5e-324" {
                        check_scale_invariant_scalar(base, &sheet, p_key, None, &case, report);
                    }
                    check_no_silent_cell_drop(base, &sheet, &case, report);
                }
            }
        }
    }

    // Huge offset tiny spread: 1e12 + {0, 1, 2}-scale data.
    let o0: Vec<f64> = g0.iter().map(|v| 1e12 + (v - 10.0)).collect();
    let o1: Vec<f64> = g1.iter().map(|v| 1e12 + (v - 10.0)).collect();
    let o2: Vec<f64> = g2.iter().map(|v| 1e12 + (v - 10.0)).collect();
    let mut s_off = new_session();
    create_column_nums(&mut s_off, "d", "paired", &[&o0, &o1, &o2]);
    for (idx, (n, p, p_key)) in one_way_specs.iter().enumerate() {
        let mut params = p.clone();
        params["source_sheet_id"] = json!("d");
        params["sheet_id"] = json!("r");
        let case = format!("offset_1e12/one_way/{n}");
        if let Some(sheet) = run_allow_failed(&mut s_off, "stats.run", params, &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &bases[idx] {
                check_scale_invariant_scalar(base, &sheet, p_key, None, &case, report);
            }
        }
    }

    // TwoGroupComparison (integer-valued baseline so exact 5e-324 multiples have zero quantization).
    let mut sb = new_session();
    create_column_nums(&mut sb, "d", "paired", &[&g0, &g1]);
    let methods = ["unpaired_t", "welch_t", "paired_t"];
    let tg_bases: Vec<Option<ResultSheet>> = methods
        .iter()
        .map(|m| run_allow_failed(&mut sb, "stats.run", json!({ "source_sheet_id": "d", "sheet_id": m, "kind": m }), m, report))
        .collect();
    for &(s_lbl, scale) in
        &[("1e-160", 1e-160), ("1e-300", 1e-300), ("min_pos", f64::MIN_POSITIVE), ("5e-324", 5e-324), ("1e160", 1e160), ("2^900", 2.0_f64.powi(900))]
    {
        let s0: Vec<f64> = g0.iter().map(|v| v * scale).collect();
        let s1: Vec<f64> = g1.iter().map(|v| v * scale).collect();
        if s0.iter().chain(&s1).any(|v| !v.is_finite()) {
            continue;
        }
        let mut s = new_session();
        create_column_nums(&mut s, "d", "paired", &[&s0, &s1]);
        for (i, m) in methods.iter().enumerate() {
            let case = format!("scale/two_group/{m}/{s_lbl}");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "d", "sheet_id": "r", "kind": m }), &case, report) {
                audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
                if let Some(base) = &tg_bases[i] {
                    check_scale_invariant_scalar(base, &sheet, "PValue", None, &case, report);
                    check_no_silent_cell_drop(base, &sheet, &case, report);
                }
            }
        }
    }
}

fn audit_scale_factorial_ancova_manova(report: &mut Report) {
    let mk_grouped = |scale: f64| -> Session {
        let mut s = new_session();
        let a0 = [Some(10.0 * scale), Some(11.2 * scale), Some(9.8 * scale), Some(10.5 * scale)];
        let a1 = [Some(14.1 * scale), Some(15.3 * scale), Some(13.9 * scale), Some(14.7 * scale)];
        let b0 = [Some(12.2 * scale), Some(13.4 * scale), Some(11.8 * scale), Some(12.9 * scale)];
        let b1 = [Some(19.5 * scale), Some(21.1 * scale), Some(18.7 * scale), Some(20.2 * scale)];
        create_grouped_replicates(&mut s, "g", 4, &[&[&a0, &a1], &[&b0, &b1]]);
        s
    };
    let mut sb = mk_grouped(1.0);
    let b_ord = run_allow_failed(
        &mut sb,
        "stats.run",
        json!({ "source_sheet_id": "g", "sheet_id": "bo", "kind": "two_way_anova", "repeated_measures": "none" }),
        "fac_base_ord",
        report,
    );
    let b_rm = run_allow_failed(
        &mut sb,
        "stats.run",
        json!({ "source_sheet_id": "g", "sheet_id": "br", "kind": "two_way_anova", "repeated_measures": "row_factor_matched", "sphericity_correction": "none" }),
        "fac_base_rm",
        report,
    );
    for &(s_lbl, scale) in &[("1e-160", 1e-160), ("1e160", 1e160)] {
        let mut s = mk_grouped(scale);
        for (tag, base_opt, params) in [
            ("ordinary", &b_ord, json!({ "source_sheet_id": "g", "sheet_id": "ro", "kind": "two_way_anova", "repeated_measures": "none" })),
            (
                "rm_row",
                &b_rm,
                json!({ "source_sheet_id": "g", "sheet_id": "rr", "kind": "two_way_anova", "repeated_measures": "row_factor_matched", "sphericity_correction": "none" }),
            ),
        ] {
            let case = format!("scale/factorial/{tag}/{s_lbl}");
            if let Some(sheet) = run_allow_failed(&mut s, "stats.run", params, &case, report) {
                audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
                if let Some(base) = base_opt {
                    if let Some(first_p) = base.scalars.iter().find(|sc| sc.key.ends_with(": P")) {
                        check_scale_invariant_scalar(base, &sheet, &first_p.key, first_p.data_set_index, &case, report);
                    }
                    check_no_silent_cell_drop(base, &sheet, &case, report);
                }
            }
        }
    }

    let cov_vals = [1.0, 2.0, 3.0, 4.0, 5.0, 1.5, 2.5, 3.5, 4.5, 5.5];
    let y_vals = [2.1, 4.3, 5.8, 8.2, 9.9, 6.2, 8.0, 10.4, 12.1, 14.3];
    let y2_vals = [5.0, 6.1, 5.5, 7.2, 6.8, 12.1, 13.4, 11.9, 14.2, 13.8];
    let grp = ["A", "A", "A", "A", "A", "B", "B", "B", "B", "B"];
    let cov_opt: Vec<Option<f64>> = cov_vals.iter().copied().map(Some).collect();
    let y_base: Vec<Option<f64>> = y_vals.iter().copied().map(Some).collect();
    let y2_base: Vec<Option<f64>> = y2_vals.iter().copied().map(Some).collect();

    let mut s_am = new_session();
    create_mv_sheet(&mut s_am, "mv", &[MvCol::Num("Y", &y_base), MvCol::Cat("G", &grp), MvCol::Num("Cov", &cov_opt), MvCol::Num("Y2", &y2_base)]);
    let b_anc = run_allow_failed(
        &mut s_am,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "ba", "kind": "ancova", "response_column": 0, "group_column": 1, "covariate_columns": [2] }),
        "ancova_base",
        report,
    );
    let b_man = run_allow_failed(
        &mut s_am,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "bm", "kind": "manova", "group_column": 1, "response_columns": [0, 3] }),
        "manova_base",
        report,
    );
    for &(s_lbl, scale) in &[("1e-160", 1e-160), ("1e-170", 1e-170), ("1e160", 1e160)] {
        let ys: Vec<Option<f64>> = y_vals.iter().map(|v| Some(v * scale)).collect();
        let y2s: Vec<Option<f64>> = y2_vals.iter().map(|v| Some(v * scale)).collect();
        let mut s = new_session();
        create_mv_sheet(&mut s, "mv", &[MvCol::Num("Y", &ys), MvCol::Cat("G", &grp), MvCol::Num("Cov", &cov_opt), MvCol::Num("Y2", &y2s)]);
        let case_a = format!("scale/ancova/{s_lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv", "sheet_id": "ra", "kind": "ancova", "response_column": 0, "group_column": 1, "covariate_columns": [2] }),
            &case_a,
            report,
        ) {
            audit_result_sheet(&sheet, &case_a, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &b_anc {
                check_scale_invariant_scalar(base, &sheet, "Group P value", None, &case_a, report);
                check_no_silent_cell_drop(base, &sheet, &case_a, report);
            }
        }
        let case_m = format!("scale/manova/{s_lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv", "sheet_id": "rm", "kind": "manova", "group_column": 1, "response_columns": [0, 3] }),
            &case_m,
            report,
        ) {
            audit_result_sheet(&sheet, &case_m, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &b_man {
                check_scale_invariant_scalar(base, &sheet, "Pillai P", None, &case_m, report);
                check_no_silent_cell_drop(base, &sheet, &case_m, report);
            }
        }
    }
}

fn audit_scale_regression_multivariate_and_cox(report: &mut Report) {
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys = [2.2, 4.1, 6.3, 7.9, 10.2, 12.0];
    let mut sb = new_session();
    create_xy_single(&mut sb, "xy", &xs, &[&ys]);
    let b_lin = run_allow_failed(&mut sb, "fit.run", json!({ "source_sheet_id": "xy", "sheet_id": "bl", "kind": "linear" }), "lin_base", report);
    let b_nl = run_allow_failed(
        &mut sb,
        "fit.run",
        json!({ "source_sheet_id": "xy", "sheet_id": "bn", "kind": "nonlinear", "equation_id": "straight_line" }),
        "nl_base",
        report,
    );

    for &(s_lbl, scale) in &[("1e-13", 1e-13), ("1e-160", 1e-160), ("1e160", 1e160)] {
        let xs_s: Vec<f64> = xs.iter().map(|v| v * scale).collect();
        let ys_s: Vec<f64> = ys.iter().map(|v| v * scale).collect();
        let mut s = new_session();
        create_xy_single(&mut s, "xy", &xs_s, &[&ys_s]);
        let case_l = format!("scale/linear/{s_lbl}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy", "sheet_id": "rl", "kind": "linear" }), &case_l, report)
        {
            audit_result_sheet(&sheet, &case_l, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &b_lin {
                check_scale_invariant_scalar(base, &sheet, "R2", Some(0), &case_l, report);
                check_no_silent_cell_drop(base, &sheet, &case_l, report);
            }
        }
        let case_n = format!("scale/nonlinear_straight_line/{s_lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "fit.run",
            json!({ "source_sheet_id": "xy", "sheet_id": "rn", "kind": "nonlinear", "equation_id": "straight_line" }),
            &case_n,
            report,
        ) {
            audit_result_sheet(&sheet, &case_n, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &b_nl {
                check_scale_invariant_scalar(base, &sheet, "R2", None, &case_n, report);
                check_no_silent_cell_drop(base, &sheet, &case_n, report);
            }
        }
    }

    let v1_b = [1.0, 1.2, 0.9, 1.1, 10.0, 10.3, 9.8, 10.1];
    let v2_b = [2.0, 2.3, 1.8, 2.1, 20.1, 19.7, 20.4, 19.9];
    let o1: Vec<Option<f64>> = v1_b.iter().copied().map(Some).collect();
    let o2: Vec<Option<f64>> = v2_b.iter().copied().map(Some).collect();
    let mut s_mvb = new_session();
    create_mv_sheet(&mut s_mvb, "mv", &[MvCol::Num("V1", &o1), MvCol::Num("V2", &o2)]);
    let b_corr = run_allow_failed(
        &mut s_mvb,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "bc", "kind": "correlation", "method": "pearson" }),
        "corr_base",
        report,
    );
    let b_pca_t = run_allow_failed(
        &mut s_mvb,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "bpt", "kind": "pca", "standardize": true, "emit_extra_matrices": true, "parallel_analysis_seed": 42 }),
        "pca_t_base",
        report,
    );
    let b_pca_f = run_allow_failed(
        &mut s_mvb,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "bpf", "kind": "pca", "standardize": false, "emit_extra_matrices": true, "parallel_analysis_seed": 42 }),
        "pca_f_base",
        report,
    );
    let b_km = run_allow_failed(
        &mut s_mvb,
        "stats.run",
        json!({ "source_sheet_id": "mv", "sheet_id": "bk", "kind": "kmeans", "k_means_k": 2, "emit_anova_tab": true }),
        "km_base",
        report,
    );

    for &(s_lbl, scale) in &[("1e-16", 1e-16), ("1e-40", 1e-40), ("1e-160", 1e-160), ("1e160", 1e160)] {
        let s1: Vec<Option<f64>> = v1_b.iter().map(|v| Some(v * scale)).collect();
        let s2: Vec<Option<f64>> = v2_b.iter().map(|v| Some(v * scale)).collect();
        let mut s = new_session();
        create_mv_sheet(&mut s, "mv", &[MvCol::Num("V1", &s1), MvCol::Num("V2", &s2)]);
        let case_c = format!("scale/correlation/{s_lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv", "sheet_id": "rc", "kind": "correlation", "method": "pearson" }),
            &case_c,
            report,
        ) {
            audit_result_sheet(&sheet, &case_c, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &b_corr {
                check_no_silent_cell_drop(base, &sheet, &case_c, report);
                if sheet.is_computed_up_to_date() {
                    let rb = base.tabs.iter().find(|t| t.id == "corr-matrix-r").and_then(|t| t.rows.first()?.get(1)?.as_f64());
                    let rs_v = sheet.tabs.iter().find(|t| t.id == "corr-matrix-r").and_then(|t| t.rows.first()?.get(1)?.as_f64());
                    if let (Some(a), Some(b)) = (rb, rs_v)
                        && (a - b).abs() > 1e-4
                    {
                        report.push(ViolationKind::ScaleEquivarianceFailure, &case_c, format!("r[0,1] drifted: base={a}, scaled={b}"));
                    }
                }
            }
        }
        for (std_flag, base_pca) in [(true, &b_pca_t), (false, &b_pca_f)] {
            let case_p = format!("scale/pca_std_{std_flag}/{s_lbl}");
            if let Some(sheet) = run_allow_failed(
                &mut s,
                "stats.run",
                json!({ "source_sheet_id": "mv", "sheet_id": "rp", "kind": "pca", "standardize": std_flag, "emit_extra_matrices": true, "parallel_analysis_seed": 42 }),
                &case_p,
                report,
            ) {
                audit_result_sheet(&sheet, &case_p, AuditOpts::basic_hygiene(), report);
                if let Some(base) = base_pca {
                    check_no_silent_cell_drop(base, &sheet, &case_p, report);
                }
            }
        }
        let case_k = format!("scale/kmeans_anova/{s_lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv", "sheet_id": "rk", "kind": "kmeans", "k_means_k": 2, "emit_anova_tab": true }),
            &case_k,
            report,
        ) {
            audit_result_sheet(&sheet, &case_k, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &b_km {
                check_no_silent_cell_drop(base, &sheet, &case_k, report);
                if sheet.is_computed_up_to_date() {
                    check_kmeans_anova_scale_invariance(base, &sheet, &case_k, report);
                }
            }
        }
    }

    // Cox PH at extreme predictor scales (x * 1e200 and x * 1e-200).
    let times: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].into_iter().map(Some).collect();
    let status: Vec<Option<f64>> = [1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0].into_iter().map(Some).collect();
    let x_raw = [0.2, 0.5, 0.8, 1.1, 1.5, 1.9, 2.2, 2.6];
    let x_base_opt: Vec<Option<f64>> = x_raw.iter().copied().map(Some).collect();
    let mut s_cb = new_session();
    create_mv_sheet(&mut s_cb, "mv-cox", &[MvCol::Num("T", &times), MvCol::Num("S", &status), MvCol::Num("X", &x_base_opt)]);
    let b_cox = run_allow_failed(
        &mut s_cb,
        "stats.run",
        json!({ "source_sheet_id": "mv-cox", "sheet_id": "bc", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2] }),
        "cox_base",
        report,
    );
    for &(s_lbl, scale) in &[("1e200", 1e200), ("1e-200", 1e-200)] {
        let xs_cox: Vec<Option<f64>> = x_raw.iter().map(|v| Some(v * scale)).collect();
        let mut s = new_session();
        create_mv_sheet(&mut s, "mv-cox", &[MvCol::Num("T", &times), MvCol::Num("S", &status), MvCol::Num("X", &xs_cox)]);
        let case = format!("scale/cox_ph/{s_lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv-cox", "sheet_id": "rcox", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2] }),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &b_cox {
                check_no_silent_cell_drop(base, &sheet, &case, report);
            }
        }
    }
}

fn audit_scale_frequency_row_stats_and_normalize(report: &mut Report) {
    // FrequencyDistribution at huge offset 1e13 + 0..9.
    let vals: Vec<f64> = (0..10).map(|i| 1e13 + i as f64).collect();
    let mut s = new_session();
    create_column_nums(&mut s, "col-fd", "unpaired", &[&vals]);
    let case = "offset_1e13/frequency_distribution";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-fd", "sheet_id": "rfd", "kind": "frequency_distribution" }),
        case,
        report,
    ) {
        audit_result_sheet(&sheet, case, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date()
            && let Some(tab) = sheet.tabs.first()
        {
            let non_zero_bins = tab.rows.iter().filter(|r| r.get(1).and_then(ResultCell::as_f64).is_some_and(|c| c > 0.0)).count();
            if non_zero_bins <= 1 {
                report.push(
                    ViolationKind::ScaleEquivarianceFailure,
                    case,
                    format!("histogram collapsed 10 distinct values at 1e13+0..9 into {non_zero_bins} non-empty bin(s)"),
                );
            }
        }
    }

    // RowStatistics on strictly positive subnormals: geometric mean / geometric CI lower bound must NOT underflow to 0.0!
    let row = [Some(1e-320), Some(1e-310)];
    let mut sr = new_session();
    create_xy_subcols(&mut sr, "xy-sub", "raw_replicates", Some(2), &[1.0], &[&[&row]]);
    for summary in ["geometric_mean_sd", "geometric_mean_ci"] {
        let case_rs = format!("scale/row_statistics/{summary}/subnormal");
        if let Some(sheet) = run_allow_failed(
            &mut sr,
            "transform.run",
            json!({ "source_sheet_id": "xy-sub", "sheet_id": "rrs", "kind": "row_statistics", "summary": summary }),
            &case_rs,
            report,
        ) {
            audit_result_sheet(&sheet, &case_rs, AuditOpts::basic_hygiene(), report);
            if sheet.is_computed_up_to_date() {
                for tab in &sheet.tabs {
                    for (c_idx, hdr) in tab.column_headers.iter().enumerate() {
                        let hl = hdr.to_ascii_lowercase();
                        if (hl.contains("geometric mean") || hl.contains("lower ci"))
                            && let Some(row0) = tab.rows.first()
                            && row0.get(c_idx).and_then(ResultCell::as_f64) == Some(0.0)
                        {
                            report.push(
                                ViolationKind::ScaleEquivarianceFailure,
                                &case_rs,
                                format!("subnormal positive values [1e-320, 1e-310] underflowed `{hdr}` to 0.0"),
                            );
                        }
                    }
                }
            }
        }
    }

    // Normalize 1-ULP anchor span dust: FixedValue(0.3) vs ControlColumnMean of [0.1+0.2; 3] must NOT explode to +-1e18!
    let mut sn = new_session();
    create_column_nums(&mut sn, "col-n", "unpaired", &[&[0.1_f64 + 0.2_f64; 3], &[0.2, 0.3, 0.4]]);
    let case_n = "scale/normalize/1_ulp_anchor_span";
    if let Some(sheet) = run_allow_failed(
        &mut sn,
        "transform.run",
        json!({
            "source_sheet_id": "col-n",
            "sheet_id": "rn",
            "kind": "normalize",
            "zero_anchor": { "FixedValue": 0.3 },
            "hundred_anchor": { "ControlColumnMean": { "column": 0 } },
            "per_data_set": false
        }),
        case_n,
        report,
    ) {
        audit_result_sheet(&sheet, case_n, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date()
            && let Some(ad) = &sheet.analyzable_data
            && let TableArchetype::Column(col) = &ad.archetype
        {
            for ds_col in &col.data_sets {
                for r in &ds_col.cells {
                    if let Some(v) = r.first().and_then(Cell::active_number)
                        && v.abs() > 1e12
                    {
                        report.push(
                            ViolationKind::ScaleEquivarianceFailure,
                            case_n,
                            format!("Normalize exploded to {v:.3e} from 1-ULP anchor span dust"),
                        );
                        return;
                    }
                }
            }
        }
    }
}

fn check_kmeans_anova_scale_invariance(base: &ResultSheet, scaled: &ResultSheet, case: &str, report: &mut Report) {
    let Some(btab) = base.tabs.iter().find(|t| t.id == "kmeans-anova") else {
        report.push(ViolationKind::ScaleEquivarianceFailure, case, "baseline missing `kmeans-anova` tab");
        return;
    };
    let Some(stab) = scaled.tabs.iter().find(|t| t.id == "kmeans-anova") else {
        report.push(ViolationKind::ScaleEquivarianceFailure, case, "scaled result missing `kmeans-anova` tab");
        return;
    };
    for hdr in ["F (descriptive)", "R squared"] {
        let Some(bc) = btab.column_headers.iter().position(|h| h == hdr) else {
            report.push(ViolationKind::ScaleEquivarianceFailure, case, format!("`kmeans-anova` missing column `{hdr}`"));
            continue;
        };
        let Some(sc) = stab.column_headers.iter().position(|h| h == hdr) else {
            report.push(ViolationKind::ScaleEquivarianceFailure, case, format!("scaled `kmeans-anova` missing column `{hdr}`"));
            continue;
        };
        for (r_idx, brow) in btab.rows.iter().enumerate() {
            let Some(bv) = brow.get(bc).and_then(ResultCell::as_f64) else {
                continue;
            };
            let Some(sv) = stab.rows.get(r_idx).and_then(|r| r.get(sc)).and_then(ResultCell::as_f64) else {
                report.push(
                    ViolationKind::ScaleEquivarianceFailure,
                    case,
                    format!("`kmeans-anova` row {r_idx} col `{hdr}` vanished (base={bv:.4e})"),
                );
                continue;
            };
            let tol = 1e-3 * bv.abs().max(1.0);
            if !sv.is_finite() || (sv - bv).abs() > tol {
                report.push(
                    ViolationKind::ScaleEquivarianceFailure,
                    case,
                    format!("`kmeans-anova` row {r_idx} col `{hdr}` drifted: base={bv:.6e}, scaled={sv:.6e}"),
                );
            }
        }
    }
}
