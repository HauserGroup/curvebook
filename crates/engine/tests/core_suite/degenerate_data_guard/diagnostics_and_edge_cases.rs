#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Degenerate-data diagnostics, exact-fit, extreme-scale, and boundary edge-case guards across
//! Fit (`linear`, `deming`, `nonlinear`), Stats (`normality`, `bootstrap`, `shift_function`,
//! `levene`, `mann_whitney`), ANOVA/ANCOVA, and Regression/GLM (including OOS & Passing–Bablok).
//!
//! All tests drive CurveBook strictly through public `Session::execute` JSON commands and verify
//! that expected sheets and target tab cells are actually produced (no silent no-op assertions).

use super::{
    AuditOpts, MvCol, Report, ViolationKind, audit_result_sheet, check_no_silent_cell_drop, create_column_nums, create_grouped_replicates,
    create_mv_sheet, create_nested_sheet, create_xy_single, create_xy_subcols, find_tab_cell, new_session, require_tab_cell, run_allow_failed,
};
use crate::prelude::*;

fn has_literal_inf_paren(sheet: &ResultSheet) -> Option<String> {
    for tab in &sheet.tabs {
        for (r_idx, row) in tab.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                if let ResultCell::Text(t) = cell
                    && t.to_ascii_lowercase().contains("inf (")
                {
                    let rlbl = tab.row_labels.get(r_idx).map_or("?", String::as_str);
                    let clbl = tab.column_headers.get(c_idx).map_or("?", String::as_str);
                    return Some(format!("tab `{}` row `{rlbl}` col `{clbl}` emitted `{t}`", tab.id));
                }
            }
        }
    }
    None
}

fn require_sheet(opt: Option<ResultSheet>, case: &str, report: &mut Report) -> Option<ResultSheet> {
    if opt.is_none() {
        report.push(ViolationKind::UnexpectedCommandError, case, "command returned None instead of an UpToDate/Failed ResultSheet");
    }
    opt
}

fn parse_checklist_f_stat(metric: &str) -> Option<f64> {
    let (_, after) = metric.split_once("F = ")?;
    let tok = after.split([',', ' ']).next()?;
    tok.parse::<f64>().ok()
}

// ---------------------------------------------------------------------------
// 1. Fit & Fit-Models Diagnostics, Contrasts, Tiny Scales & Exact-Fit Edges
// ---------------------------------------------------------------------------

#[test]
fn fit_diagnostics_contrasts_and_exact_edges() {
    let mut report = Report::default();
    audit_linear_tiny_subnormal_const_and_bands(&mut report);
    audit_nonlinear_contrasts_comparisons_and_exact_2x(&mut report);
    audit_nonlinear_lof_wls_poly_homo_and_deming(&mut report);
    report.finish("fit_diagnostics_contrasts_and_exact_edges");
}

fn audit_linear_tiny_subnormal_const_and_bands(report: &mut Report) {
    // F25: Linear OLS & compare_linear_lines at Y ~ 1e-162 (non-significant noisy data).
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let y_noisy_a = [1.0e-162, 5.0e-162, 2.0e-162, 4.0e-162, 1.5e-162, 3.5e-162];
    let y_noisy_b = [2.0e-162, 1.0e-162, 4.5e-162, 2.5e-162, 5.0e-162, 1.5e-162];
    let mut s = new_session();
    create_xy_single(&mut s, "xy-tiny", &xs, &[&y_noisy_a, &y_noisy_b]);
    let case_lin = "diag/fit/linear_tiny_1e-162_noisy";
    if let Some(sheet) = require_sheet(
        run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy-tiny", "sheet_id": "r1", "kind": "linear" }), case_lin, report),
        case_lin,
        report,
    ) {
        audit_result_sheet(&sheet, case_lin, AuditOpts::basic_hygiene(), report);
        if let Some(r2) = sheet.lookup_scalar("R2", Some(0))
            && r2 > 0.5
        {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_lin, format!("noisy 1e-162 linear fit fabricated R2={r2}"));
        }
        if let Some(ResultCell::PValue { raw, .. }) = require_tab_cell(&sheet, "linear_summary", "p value", "a", case_lin, report)
            && *raw < 0.05
        {
            report.push(ViolationKind::FalseSignificance, case_lin, format!("noisy 1e-162 linear fit fabricated P={raw}"));
        }
    }

    // Pass-3 Review #6: Simple linear on subnormal X=[1e-310..4e-310], Y=[2e-310, 3.9e-310, 6.1e-310, 8e-310].
    create_xy_single(&mut s, "xy-sub", &[1e-310, 2e-310, 3e-310, 4e-310], &[&[2e-310, 3.9e-310, 6.1e-310, 8e-310]]);
    let case_sub = "diag/fit/linear_subnormal_1e-310";
    if let Some(sheet) = require_sheet(
        run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy-sub", "sheet_id": "rsub", "kind": "linear" }), case_sub, report),
        case_sub,
        report,
    ) {
        audit_result_sheet(&sheet, case_sub, AuditOpts::basic_hygiene(), report);
        if !sheet.is_computed_up_to_date() {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_sub, format!("subnormal linear fit failed: {:?}", sheet.status));
        } else {
            let slope = require_tab_cell(&sheet, "linear_summary", "slope", "a", case_sub, report).and_then(ResultCell::as_f64);
            let se = require_tab_cell(&sheet, "linear_summary", "se of slope", "a", case_sub, report).and_then(ResultCell::as_f64);
            if slope.is_none_or(|v| (v - 2.02).abs() > 0.05) || se.is_none_or(|v| (v - 0.0424).abs() > 0.01) {
                report.push(
                    ViolationKind::ScaleEquivarianceFailure,
                    case_sub,
                    format!("subnormal linear fit drifted: slope={slope:?}, se_slope={se:?}"),
                );
            }
        }
    }

    // F26: Two constant lines [5;4] vs [10;4] must NOT emit P = 0 elevation ("Are intercepts equal?") test.
    let xs4 = [1.0, 2.0, 3.0, 4.0];
    create_xy_single(&mut s, "xy-clines", &xs4, &[&[5.0; 4], &[10.0; 4]]);
    let case_cl = "diag/fit/compare_linear_lines_const_5_vs_10";
    if let Some(sheet) = require_sheet(
        run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy-clines", "sheet_id": "r2", "kind": "linear" }), case_cl, report),
        case_cl,
        report,
    ) {
        audit_result_sheet(&sheet, case_cl, AuditOpts::constant_distinct_groups(), report);
        if !sheet.tabs.iter().any(|t| t.id == "linear_comparison") {
            report.push(ViolationKind::CoherenceViolation, case_cl, "missing `linear_comparison` tab");
        }
        if let Some(ResultCell::PValue { raw, .. }) = find_tab_cell(&sheet, "linear_comparison", "are intercepts equal?", "p value")
            && *raw == 0.0
        {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_cl, "intercepts ANCOVA emitted P = 0.0 for constant lines [5;4] vs [10;4]");
        }
    }

    // F26: Constant-Y linear confidence/prediction bands & forward interpolation CIs omitted (not [5, 5]).
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy-band", "kind": "xy", "cols": 1, "rows": 5 }));
    ok_cmd(
        &mut s,
        "table.setXCells",
        json!({ "sheet_id": "xy-band", "edits": [
            { "row": 0, "value": 1.0 }, { "row": 1, "value": 2.0 }, { "row": 2, "value": 3.0 },
            { "row": 3, "value": 4.0 }, { "row": 4, "value": 2.5 },
        ] }),
    );
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "xy-band", "edits": [
            { "row": 0, "col": 0, "subcol": 0, "value": 5.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 5.0 },
            { "row": 2, "col": 0, "subcol": 0, "value": 5.0 }, { "row": 3, "col": 0, "subcol": 0, "value": 5.0 },
        ] }),
    );
    let case_band = "diag/fit/linear_const_y_bands_and_interp";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "fit.run",
            json!({
                "source_sheet_id": "xy-band", "sheet_id": "r3", "kind": "linear",
                "confidence_bands": true, "prediction_bands": true, "interpolate_unknowns": true
            }),
            case_band,
            report,
        ),
        case_band,
        report,
    ) {
        audit_result_sheet(&sheet, case_band, AuditOpts::constant_null(), report);
        for fc in &sheet.fitted_curves {
            if fc.points.iter().any(|pt| pt.ci_lower.is_some() || pt.ci_upper.is_some()) {
                report.push(ViolationKind::InferentialZeroWidthCi, case_band, "constant-Y linear fit emitted non-None confidence/prediction bands");
                break;
            }
        }
    }
}

fn audit_nonlinear_contrasts_comparisons_and_exact_2x(report: &mut Report) {
    let xs4 = [1.0, 2.0, 3.0, 4.0];
    let mut s = new_session();
    create_xy_single(&mut s, "nl-c", &xs4, &[&[5.0; 4], &[10.0; 4]]);
    let case_ctr = "diag/fit/nonlinear_shared_contrasts_const_5_vs_10";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "fit.run",
            json!({
                "source_sheet_id": "nl-c", "sheet_id": "r1", "kind": "nonlinear",
                "equation_id": "straight_line",
                "parameter_rules": [{ "name": "Slope", "scope": "shared_global" }],
                "parameter_contrasts": { "family": "all_pairs", "adjustment": "holm", "prefer_profile_ci": false }
            }),
            case_ctr,
            report,
        ),
        case_ctr,
        report,
    ) {
        audit_result_sheet(&sheet, case_ctr, AuditOpts::constant_distinct_groups(), report);
        if let Some(inf_hit) = has_literal_inf_paren(&sheet) {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_ctr, inf_hit);
        }
    }

    // Noisy Y ~ 1e-160 contrasts: non-zero SE and non-zero P.
    let y_a = [2.1e-160, 4.2e-160, 5.9e-160, 8.3e-160, 9.8e-160];
    let y_b = [2.3e-160, 4.0e-160, 6.2e-160, 7.9e-160, 10.1e-160];
    create_xy_single(&mut s, "nl-t", &[1.0, 2.0, 3.0, 4.0, 5.0], &[&y_a, &y_b]);
    let case_tc = "diag/fit/nonlinear_contrasts_tiny_1e-160";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "fit.run",
            json!({
                "source_sheet_id": "nl-t", "sheet_id": "r2", "kind": "nonlinear",
                "equation_id": "straight_line",
                "parameter_rules": [{ "name": "Slope", "scope": "shared_global" }],
                "parameter_contrasts": { "family": "all_pairs", "adjustment": "holm", "prefer_profile_ci": false }
            }),
            case_tc,
            report,
        ),
        case_tc,
        report,
    ) {
        audit_result_sheet(&sheet, case_tc, AuditOpts::basic_hygiene(), report);
        let Some(tab) = sheet.tabs.iter().find(|t| t.id.contains("contrast")) else {
            report.push(ViolationKind::CoherenceViolation, case_tc, "missing nonlinear contrasts tab");
            return;
        };
        if let Some(se_c) = tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("se"))
            && tab.rows.iter().any(|r| r.get(se_c).and_then(ResultCell::as_f64) == Some(0.0))
        {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_tc, "1e-160 nonlinear contrast underflowed SE to 0.0");
        }
    }

    // Extra-SS F & AICc on [5;4] vs [10;4], all-zero Y=[0;6], and noisy 1e-162 (using exact `alternative_equation_id`!).
    create_xy_single(&mut s, "nl-z", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[&[0.0; 6]]);
    let y162 = [2.1e-162, 4.3e-162, 5.8e-162, 8.2e-162, 9.9e-162, 12.1e-162];
    create_xy_single(&mut s, "nl-162", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[&y162]);
    for (tag, src, eq_alt, opts) in [
        ("const_5_10", "nl-c", "polynomial_2", AuditOpts::constant_distinct_groups()),
        ("all_zero", "nl-z", "polynomial_2", AuditOpts::constant_null()),
        ("noisy_1e-162", "nl-162", "polynomial_2", AuditOpts::basic_hygiene()),
    ] {
        for method in ["extra_sum_of_squares_f", "aicc"] {
            let case = format!("diag/fit/nonlinear_cmp_{method}/{tag}");
            if let Some(sheet) = require_sheet(
                run_allow_failed(
                    &mut s,
                    "fit.run",
                    json!({
                        "source_sheet_id": src, "sheet_id": "rcmp", "kind": "nonlinear",
                        "equation_id": "straight_line",
                        "comparison": { "method": method, "alternative_equation_id": eq_alt }
                    }),
                    &case,
                    report,
                ),
                &case,
                report,
            ) {
                audit_result_sheet(&sheet, &case, opts, report);
                if let Some(inf_hit) = has_literal_inf_paren(&sheet) {
                    report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, &case, inf_hit);
                }
            }
        }
    }

    // Pass-3 Blind F57: 2-distinct-X exact fit X=[0,0,0,0,1e12], Y=[5,5,5,5,10] + unknown Y=7.5.
    // Both simple linear & nonlinear straight_line must omit zero-width parameter & inverse CIs/PIs.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy-2x", "kind": "xy", "cols": 1, "rows": 6 }));
    ok_cmd(
        &mut s,
        "table.setXCells",
        json!({ "sheet_id": "xy-2x", "edits": [
            { "row": 0, "value": 0.0 }, { "row": 1, "value": 0.0 }, { "row": 2, "value": 0.0 },
            { "row": 3, "value": 0.0 }, { "row": 4, "value": 1e12 },
        ] }),
    );
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "xy-2x", "edits": [
            { "row": 0, "col": 0, "subcol": 0, "value": 5.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 5.0 },
            { "row": 2, "col": 0, "subcol": 0, "value": 5.0 }, { "row": 3, "col": 0, "subcol": 0, "value": 5.0 },
            { "row": 4, "col": 0, "subcol": 0, "value": 10.0 }, { "row": 5, "col": 0, "subcol": 0, "value": 7.5 },
        ] }),
    );
    for (tag, params) in [
        ("linear", json!({ "source_sheet_id": "xy-2x", "sheet_id": "r2xl", "kind": "linear", "interpolate_unknowns": true })),
        (
            "nonlinear_straight",
            json!({ "source_sheet_id": "xy-2x", "sheet_id": "r2xn", "kind": "nonlinear", "equation_id": "straight_line", "interpolate_unknowns": true }),
        ),
    ] {
        let case = format!("diag/fit/exact_2_distinct_x/{tag}");
        if let Some(sheet) = require_sheet(run_allow_failed(&mut s, "fit.run", params, &case, report), &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_distinct_groups(), report);
            if !sheet.tabs.iter().any(|t| t.id.contains("interpolat")) {
                report.push(ViolationKind::CoherenceViolation, &case, "missing interpolation tab for unknown Y=7.5");
            }
        }
    }
}

fn audit_nonlinear_lof_wls_poly_homo_and_deming(report: &mut Report) {
    // Lack-of-fit at 1e-120: scale-invariant F vs s=1 via `replicates_lack_of_fit_test: true`.
    let mut s = new_session();
    let r1 = [Some(2.1), Some(2.3)];
    let r2 = [Some(4.0), Some(4.2)];
    let r3 = [Some(6.2), Some(5.9)];
    let r4 = [Some(8.1), Some(8.3)];
    create_xy_subcols(&mut s, "xy-lof1", "raw_replicates", Some(2), &[1.0, 2.0, 3.0, 4.0], &[&[&r1, &r2, &r3, &r4]]);
    let sc = 1e-120;
    let s1 = [Some(2.1 * sc), Some(2.3 * sc)];
    let s2 = [Some(4.0 * sc), Some(4.2 * sc)];
    let s3 = [Some(6.2 * sc), Some(5.9 * sc)];
    let s4 = [Some(8.1 * sc), Some(8.3 * sc)];
    create_xy_subcols(&mut s, "xy-lof2", "raw_replicates", Some(2), &[1.0, 2.0, 3.0, 4.0], &[&[&s1, &s2, &s3, &s4]]);
    let b_lof = require_sheet(
        run_allow_failed(
            &mut s,
            "fit.run",
            json!({ "source_sheet_id": "xy-lof1", "sheet_id": "blof", "kind": "nonlinear", "equation_id": "straight_line", "replicates_lack_of_fit_test": true }),
            "diag/fit/lof_base",
            report,
        ),
        "diag/fit/lof_base",
        report,
    );
    let case_lof = "diag/fit/nonlinear_lof_1e-120";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "fit.run",
            json!({ "source_sheet_id": "xy-lof2", "sheet_id": "slof", "kind": "nonlinear", "equation_id": "straight_line", "replicates_lack_of_fit_test": true }),
            case_lof,
            report,
        ),
        case_lof,
        report,
    ) {
        audit_result_sheet(&sheet, case_lof, AuditOpts::basic_hygiene(), report);
        let _ = require_tab_cell(&sheet, "nonlinear_gof", "r squared", "", case_lof, report);
        if let Some(base) = &b_lof {
            check_no_silent_cell_drop(base, &sheet, case_lof, report);
            let bf = base
                .checklist
                .iter()
                .find(|c| c.assumption.to_ascii_lowercase().contains("lack of fit"))
                .and_then(|c| c.diagnostic_metric.as_deref())
                .and_then(parse_checklist_f_stat);
            let sf = sheet
                .checklist
                .iter()
                .find(|c| c.assumption.to_ascii_lowercase().contains("lack of fit"))
                .and_then(|c| c.diagnostic_metric.as_deref())
                .and_then(parse_checklist_f_stat);
            match (bf, sf) {
                (Some(b_val), Some(s_val)) if (b_val - s_val).abs() > 1e-2 * b_val.abs().max(1.0) => {
                    report.push(ViolationKind::ScaleEquivarianceFailure, case_lof, format!("lack-of-fit F drifted: base={b_val}, scaled={s_val}"));
                }
                (None, _) | (_, None) => {
                    report.push(
                        ViolationKind::CoherenceViolation,
                        case_lof,
                        format!("missing lack-of-fit checklist metric (base={bf:?}, scaled={sf:?})"),
                    );
                }
                _ => {}
            }
        }
    }

    // 1/Y^2 (`weighting: "inverse_y2"`) noisy fit at y ~ 1e16 with one exact r == 0 point.
    let xs_w = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys_w = [1.0e16, 2.0e16, 3.2e16, 3.9e16, 5.1e16, 6.0e16];
    create_xy_single(&mut s, "xy-w16", &xs_w, &[&ys_w]);
    let case_w16 = "diag/fit/nonlinear_wls_1_over_y2_1e16";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "fit.run",
            json!({ "source_sheet_id": "xy-w16", "sheet_id": "rw16", "kind": "nonlinear", "equation_id": "straight_line", "weighting": "inverse_y2" }),
            case_w16,
            report,
        ),
        case_w16,
        report,
    ) {
        audit_result_sheet(&sheet, case_w16, AuditOpts::basic_hygiene(), report);
        let wr2 = sheet.lookup_scalar("WeightedR2", None);
        if wr2.is_none_or(|v| v < 0.9) {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_w16, format!("1/Y^2 fit at 1e16 failed/collapsed WeightedR2={wr2:?}"));
        }
    }

    // polynomial_3 at X ~ 1e160: clean DomainError OR UpToDate without B3 = 0, SE = 0, CI = [0, 0].
    create_xy_single(&mut s, "xy-p3", &[1e160, 2e160, 3e160, 4e160, 5e160, 6e160], &[&[1.0, 8.2, 26.8, 64.5, 124.2, 216.9]]);
    let case_p3 = "diag/fit/polynomial_3_x_1e160";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-p3", "sheet_id": "rp3", "kind": "nonlinear", "equation_id": "polynomial_3" }),
        case_p3,
        report,
    ) {
        audit_result_sheet(&sheet, case_p3, AuditOpts::basic_hygiene(), report);
    }

    // Homoscedasticity on n = 3 (`homoscedasticity_test: true`): must omit P (never P = 0.0 in `nonlinear_gof`).
    create_xy_single(&mut s, "xy-n3", &[1.0, 2.0, 3.0], &[&[1.1, 2.5, 2.9]]);
    let case_h3 = "diag/fit/nonlinear_homoscedasticity_n3";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "fit.run",
            json!({ "source_sheet_id": "xy-n3", "sheet_id": "rh3", "kind": "nonlinear", "equation_id": "straight_line", "homoscedasticity_test": true }),
            case_h3,
            report,
        ),
        case_h3,
        report,
    ) {
        audit_result_sheet(&sheet, case_h3, AuditOpts::basic_hygiene(), report);
        let _ = require_tab_cell(&sheet, "nonlinear_gof", "r squared", "", case_h3, report);
        if let Some(ResultCell::PValue { raw, .. }) = find_tab_cell(&sheet, "nonlinear_gof", "homoscedasticity p value", "")
            && *raw == 0.0
        {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_h3, "homoscedasticity emitted P = 0.0 in `nonlinear_gof` at n = 3");
        }
    }

    // Deming at Y ~ 1e-165: `deming_summary` row `Sy.x` must be found and strictly > 0.0.
    let yd = [2.1e-165, 4.3e-165, 5.8e-165, 8.2e-165, 9.9e-165];
    let xd = [1.0e-165, 2.0e-165, 3.0e-165, 4.0e-165, 5.0e-165];
    create_xy_single(&mut s, "xy-dem", &xd, &[&yd]);
    let case_dem = "diag/fit/deming_tiny_1e-165";
    if let Some(sheet) = require_sheet(
        run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy-dem", "sheet_id": "rdem", "kind": "deming" }), case_dem, report),
        case_dem,
        report,
    ) {
        audit_result_sheet(&sheet, case_dem, AuditOpts::basic_hygiene(), report);
        let syx = require_tab_cell(&sheet, "deming_summary", "sy.x", "a", case_dem, report).and_then(ResultCell::as_f64);
        if syx.is_none_or(|v| v <= 0.0 || !v.is_finite()) {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_dem, format!("Deming Sy.x underflowed/missing at 1e-165: {syx:?}"));
        }
    }

    // Overdetermined noiseless nonlinear exact fit (`n_distinct_x = 5 > p_free = 2`, `sigma == 0`)
    // must omit zero-width `[x, x]` parameter and inverse-interpolated CIs/PIs.
    create_xy_subcols(
        &mut s,
        "xy-nl-exact5",
        "single",
        None,
        &[1.0, 2.0, 3.0, 4.0, 5.0, f64::NAN],
        &[&[&[Some(2.0)], &[Some(4.0)], &[Some(6.0)], &[Some(8.0)], &[Some(10.0)], &[Some(5.0)]]],
    );
    let case_ex5 = "diag/fit/nonlinear_overdetermined_noiseless_exact_fit";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "fit.run",
            json!({
                "source_sheet_id": "xy-nl-exact5",
                "sheet_id": "rex5",
                "kind": "nonlinear",
                "equation_id": "straight_line",
                "profile_likelihood_ci": false,
                "interpolate_unknowns": true
            }),
            case_ex5,
            report,
        ),
        case_ex5,
        report,
    ) {
        audit_result_sheet(&sheet, case_ex5, AuditOpts::basic_hygiene(), report);
        for (tab_id, row_pat, col_pat) in [
            ("nonlinear_parameters", "slope", "confidence interval"),
            ("nonlinear_interpolated", "", "mean-response ci"),
            ("nonlinear_interpolated", "", "calibration"),
        ] {
            if let Some(cell) = require_tab_cell(&sheet, tab_id, row_pat, col_pat, case_ex5, report)
                && matches!(cell, ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_) })
            {
                report.push(
                    ViolationKind::InferentialZeroWidthCi,
                    case_ex5,
                    format!("noiseless exact fit tab `{tab_id}` col `{col_pat}` emitted finite zero-width CI {cell:?}"),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Stats, Normality, Bootstrap, ShiftFunction & Levene Edges
// ---------------------------------------------------------------------------

#[test]
fn stats_normality_bootstrap_and_levene_edges() {
    let mut report = Report::default();
    let mut s = new_session();

    // F34: Normality battery on [0.3; 9, 0.1+0.2] must NOT emit P < 0.5.
    let mut norm_v = vec![0.3; 9];
    norm_v.push(0.1_f64 + 0.2_f64);
    create_column_nums(&mut s, "col-norm", "unpaired", &[&norm_v]);
    let case_norm = "diag/stats/normality_ulp_constant";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-norm", "sheet_id": "rn", "kind": "normality" }),
            case_norm,
            &mut report,
        ),
        case_norm,
        &mut report,
    ) {
        audit_result_sheet(&sheet, case_norm, AuditOpts::constant_null(), &mut report);
    }

    // F33: Bootstrap Percentile on [5; 5] & BCa on [0.3; 4, 0.1+0.2] must NOT emit zero-width CI.
    create_column_nums(&mut s, "col-b5", "unpaired", &[&[5.0; 5]]);
    let b_ulp = [0.3, 0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64];
    create_column_nums(&mut s, "col-bu", "unpaired", &[&b_ulp]);
    for (tag, src, method) in [("const_5_percentile", "col-b5", "percentile"), ("ulp_bca", "col-bu", "bca")] {
        let case = format!("diag/stats/bootstrap_{tag}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut s,
                "stats.run",
                json!({
                    "source_sheet_id": src, "sheet_id": "rb", "kind": "descriptive_stats",
                    "bootstrap_ci": { "method": method, "resamples": 400, "seed": 42 }
                }),
                &case,
                &mut report,
            ),
            &case,
            &mut report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), &mut report);
        }
    }

    // F35: ShiftFunction on [5; 4] vs [2; 4]: Excludes Zero must be Empty when CI omitted.
    create_column_nums(&mut s, "col-sf", "unpaired", &[&[5.0; 4], &[2.0; 4]]);
    let case_sf = "diag/stats/shift_function_const_5_vs_2";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-sf", "sheet_id": "rsf", "kind": "shift_function" }),
            case_sf,
            &mut report,
        ),
        case_sf,
        &mut report,
    ) {
        audit_result_sheet(&sheet, case_sf, AuditOpts::constant_distinct_groups(), &mut report);
        if let Some(tab) = sheet.tabs.iter().find(|t| t.id == "shift-function")
            && let Some(ez_c) = tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("excludes zero"))
            && tab.rows.iter().any(|r| matches!(r.get(ez_c), Some(ResultCell::Boolean(true))))
        {
            report.push(ViolationKind::FalseSignificance, case_sf, "shift-function reported Excludes Zero=true despite omitted zero-SE CI");
        }
    }

    // F32: Unpaired/Welch t-test on n = 2 [0, 1] vs [0, 1.0001] must NOT warn Levene F=inf / p<0.0001.
    create_column_nums(&mut s, "col-n2", "unpaired", &[&[0.0, 1.0], &[0.0, 1.0001]]);
    for kind in ["unpaired_t", "welch_t"] {
        let case = format!("diag/stats/{kind}_n2_no_inf_levene");
        if let Some(sheet) = require_sheet(
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-n2", "sheet_id": "rn2", "kind": kind }), &case, &mut report),
            &case,
            &mut report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), &mut report);
            for item in &sheet.checklist {
                let text =
                    format!("{} {} {}", item.assumption, item.explanation, item.diagnostic_metric.as_deref().unwrap_or("")).to_ascii_lowercase();
                if text.contains("levene") && (text.contains("inf") || text.contains("< 0.0001")) {
                    report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, &case, format!("checklist emitted degenerate Levene warning: {text}"));
                }
            }
        }
    }

    // F32: Levene on 1-ULP [0.3; 10] vs [0.3; 5, 0.1+0.2; 5] must NOT emit P < 0.5.
    let mut lv_b = vec![0.3; 5];
    lv_b.extend(vec![0.1_f64 + 0.2_f64; 5]);
    create_column_nums(&mut s, "col-lv", "unpaired", &[&[0.3; 10], &lv_b]);
    for kind in ["levene_median", "levene_mean"] {
        let case = format!("diag/stats/{kind}_1ulp_within");
        if let Some(sheet) = require_sheet(
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-lv", "sheet_id": "rlv", "kind": kind }), &case, &mut report),
            &case,
            &mut report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), &mut report);
        }
    }

    // Review A #2: Hodges-Lehmann with 1e17 distant outlier preserves genuine shift (~-297) & finite CI.
    create_column_nums(&mut s, "col-hl", "unpaired", &[&[1.0, 2.0, 3.0, 4.0, 5.0, 1e17], &[100.0, 200.0, 300.0, 400.0, 500.0, 1e17]]);
    let case_hl = "diag/stats/hodges_lehmann_1e17_outlier";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-hl", "sheet_id": "rhl", "kind": "mann_whitney" }),
            case_hl,
            &mut report,
        ),
        case_hl,
        &mut report,
    ) {
        audit_result_sheet(&sheet, case_hl, AuditOpts::basic_hygiene(), &mut report);
        let hl_est = require_tab_cell(&sheet, "mann-whitney", "hodges-lehmann", "vs", case_hl, &mut report).and_then(ResultCell::as_f64);
        if hl_est.is_none_or(|v| (v + 297.0).abs() > 15.0) {
            report.push(
                ViolationKind::ScaleEquivarianceFailure,
                case_hl,
                format!("Hodges-Lehmann shift snapped/drifted with 1e17 outlier: got {hl_est:?}, expected ~-297"),
            );
        }
        if !matches!(require_tab_cell(&sheet, "mann-whitney", "ci of", "vs", case_hl, &mut report), Some(ResultCell::ConfidenceInterval { .. })) {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_hl, "Hodges-Lehmann CI falsely dropped under 1e17 outlier");
        }
    }

    report.finish("stats_normality_bootstrap_and_levene_edges");
}

// ---------------------------------------------------------------------------
// 3. ANOVA & ANCOVA Degenerate, Subnormal & Exact-Fit Edges
// ---------------------------------------------------------------------------

#[test]
fn anova_and_ancova_degenerate_edges() {
    let mut report = Report::default();
    audit_anova_rm_per_group_ulp_and_subnormal(&mut report);
    audit_anova_scales_games_howell_and_ancova_exact(&mut report);
    report.finish("anova_and_ancova_degenerate_edges");
}

fn audit_anova_rm_per_group_ulp_and_subnormal(report: &mut Report) {
    let mut s = new_session();
    // Additive O(1) RM One-Way (zero residual MSE) omits contrasts instead of fabricating bogus SEs.
    create_column_nums(&mut s, "col-rm-add", "paired", &[&[10.0, 20.0, 30.0, 40.0], &[15.0, 25.0, 35.0, 45.0], &[20.0, 30.0, 40.0, 50.0]]);
    for mult in ["tukey", "linear_trend"] {
        let case = format!("diag/anova/rm_additive_zero_mse/{mult}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut s,
                "stats.run",
                json!({ "source_sheet_id": "col-rm-add", "sheet_id": "r", "kind": "rm_one_way_anova", "geisser_greenhouse": false, "multiplicity": mult }),
                &case,
                report,
            ),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_distinct_groups(), report);
            if !sheet.pairwise_comparisons.is_empty() {
                report.push(
                    ViolationKind::ZeroSeInfiniteStatOrZeroP,
                    &case,
                    format!("additive zero-MSE RM ANOVA fabricated {} pairwise contrast(s) from column SDs", sheet.pairwise_comparisons.len()),
                );
            }
        }
    }

    // Per-group 1-ULP constant distinct groups under Welch & Ordinary post-hoc.
    let g_a = [0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64];
    let g_b = [1.3, 1.3, 1.1_f64 + 0.2_f64, 1.1_f64 + 0.2_f64];
    create_column_nums(&mut s, "col-pg-ulp", "unpaired", &[&g_a, &g_b]);
    let case_w = "diag/anova/per_group_1ulp_welch";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-pg-ulp", "sheet_id": "rw", "kind": "welch_anova" }), case_w, report)
    {
        audit_result_sheet(&sheet, case_w, AuditOpts::constant_distinct_groups(), report);
        if sheet.is_computed_up_to_date() {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_w, "Welch ANOVA succeeded on per-group 1-ULP constant groups");
        }
    }
    let case_o = "diag/anova/per_group_1ulp_ordinary_tukey";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-pg-ulp", "sheet_id": "ro", "kind": "ordinary_one_way_anova", "multiplicity": "tukey" }),
            case_o,
            report,
        ),
        case_o,
        report,
    ) {
        audit_result_sheet(&sheet, case_o, AuditOpts::constant_distinct_groups(), report);
        if !sheet.pairwise_comparisons.is_empty() {
            report.push(
                ViolationKind::ZeroSeInfiniteStatOrZeroP,
                case_o,
                "ordinary ANOVA emitted undefined post-hoc on per-group 1-ULP constant groups",
            );
        }
    }

    // Pass-3 Review #1: Subnormal 10-group ANOVA & RM ANOVA with non-constant within-group
    // variation (`[3, 5, 3, 5] * 5e-324` alternating with `[5, 3, 5, 3] * 5e-324`): every column
    // and subject has identical mean `4 * 5e-324` with non-zero residual variance, exercising
    // `scaled_weighted_mean` and requiring exact F == 0, P == 1 across both designs.
    let sub_even = [3.0 * 5e-324, 5.0 * 5e-324, 3.0 * 5e-324, 5.0 * 5e-324];
    let sub_odd = [5.0 * 5e-324, 3.0 * 5e-324, 5.0 * 5e-324, 3.0 * 5e-324];
    let ten_cols: Vec<&[f64]> = (0..10).map(|i| if i % 2 == 0 { &sub_even[..] } else { &sub_odd[..] }).collect();
    create_column_nums(&mut s, "col-sub10", "paired", &ten_cols);
    for (tag, f_key, check_full_audit, params) in [
        (
            "ordinary_10grp",
            "F",
            false, // non-zero within-group variance with exact F=0 yields mathematically exact Steiger [0, 0] noncentral-F CI
            json!({ "source_sheet_id": "col-sub10", "sheet_id": "rs10o", "kind": "ordinary_one_way_anova", "multiplicity": "none" }),
        ),
        (
            "rm_10grp",
            "F (treatment)",
            true,
            json!({ "source_sheet_id": "col-sub10", "sheet_id": "rs10r", "kind": "rm_one_way_anova", "geisser_greenhouse": false, "multiplicity": "none" }),
        ),
    ] {
        let case = format!("diag/anova/subnormal_5e-324/{tag}");
        if let Some(sheet) = require_sheet(run_allow_failed(&mut s, "stats.run", params, &case, report), &case, report) {
            if check_full_audit {
                audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
            } else {
                for v in curvebook_testkit::metamorphic::check_result_sheet_coherence(&sheet) {
                    report.push(ViolationKind::CoherenceViolation, &case, format!("[{}] {}", v.code, v.detail));
                }
            }
            if sheet.lookup_scalar(f_key, None) != Some(0.0) || sheet.lookup_scalar("P value", None) != Some(1.0) {
                report.push(
                    ViolationKind::FalseSignificance,
                    &case,
                    format!(
                        "subnormal 10-group identical ANOVA expected {f_key}=0, P=1, got F={:?}, P={:?}",
                        sheet.lookup_scalar(f_key, None),
                        sheet.lookup_scalar("P value", None)
                    ),
                );
            }
        }
    }

    // Pass-3 final polish: Unbalanced opposite-sign extreme-scale ordinary one-way ANOVA
    // (Group A n=10: [-1.6e308, -1.4e308] x 5 vs Group B n=2: [+1.4e308, +1.6e308]) must not
    // overflow `m_i - grand_mean` into NaN/InternalError; returns clean `anova_ss_overflow` or finite UpToDate.
    let g_neg = [-1.6e308, -1.4e308, -1.6e308, -1.4e308, -1.6e308, -1.4e308, -1.6e308, -1.4e308, -1.6e308, -1.4e308];
    let g_pos = [1.4e308, 1.6e308];
    create_column_nums(&mut s, "col-unbal-308", "unpaired", &[&g_neg, &g_pos]);
    let case_u308 = "diag/anova/unbalanced_opposite_1e308_ordinary";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-unbal-308", "sheet_id": "ru308", "kind": "ordinary_one_way_anova", "multiplicity": "none" }),
        case_u308,
        report,
    ) {
        audit_result_sheet(&sheet, case_u308, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date()
            && let Some(tab) = sheet.tabs.iter().find(|t| t.id == "anova-table")
            && tab.rows.iter().any(|r| r.iter().all(|c| matches!(c, ResultCell::Empty)))
        {
            report.push(
                ViolationKind::ScaleEquivarianceFailure,
                case_u308,
                "unbalanced opposite-sign 1e308 ANOVA silently dropped cells under UpToDate",
            );
        }
    }

    // Pass-3 Review #2: RM subject linear trend with 1e17-baseline subject (preserves genuine slope & P < 0.01) & 1e308 scale.
    create_column_nums(
        &mut s,
        "col-rm-b17",
        "paired",
        &[&[1e17, 10.0, 20.0, 30.0, 40.0], &[1e17 + 10.0, 21.0, 29.0, 41.0, 49.0], &[1e17 + 20.0, 31.0, 39.0, 51.0, 59.0]],
    );
    let case_b17 = "diag/anova/rm_linear_trend_1e17_baseline";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-rm-b17", "sheet_id": "rb17", "kind": "rm_one_way_anova", "geisser_greenhouse": true, "multiplicity": "linear_trend" }),
            case_b17,
            report,
        ),
        case_b17,
        report,
    ) {
        audit_result_sheet(&sheet, case_b17, AuditOpts::basic_hygiene(), report);
        let trend_p = find_tab_cell(&sheet, "multiple-comparisons", "linear", "p value")
            .or_else(|| find_tab_cell(&sheet, "linear-trend", "linear", "p value"))
            .and_then(|c| if let ResultCell::PValue { raw, .. } = *c { Some(raw) } else { c.as_f64() });
        if trend_p.is_none_or(|p| p >= 0.01) {
            report.push(
                ViolationKind::ScaleEquivarianceFailure,
                case_b17,
                format!("RM linear trend with 1e17-baseline subject lost genuine trend (P={trend_p:?})"),
            );
        }
    }
    create_column_nums(
        &mut s,
        "col-rm-308",
        "paired",
        &[&[1e307, 2e307, 3e307, 4e307], &[3e307, 4.1e307, 4.9e307, 6.1e307], &[5e307, 6.2e307, 6.8e307, 8.2e307]],
    );
    let case_308 = "diag/anova/rm_linear_trend_1e308_scale";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-rm-308", "sheet_id": "r308", "kind": "rm_one_way_anova", "geisser_greenhouse": true, "multiplicity": "linear_trend" }),
            case_308,
            report,
        ),
        case_308,
        report,
    ) {
        audit_result_sheet(&sheet, case_308, AuditOpts::basic_hygiene(), report);
    }

    // Pass-3 Review #7: Unbalanced unequal-length Welch post-hoc [0.3; 3] vs [0.1+0.2; 4] vs [1, 2, 3].
    create_column_nums(&mut s, "col-unbal", "unpaired", &[&[0.3; 3], &[0.1_f64 + 0.2_f64; 4], &[1.0, 2.0, 3.0]]);
    let case_ub = "diag/anova/unequal_len_ulp_games_howell";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-unbal", "sheet_id": "rub", "kind": "ordinary_one_way_anova", "multiplicity": "games_howell" }),
            case_ub,
            report,
        ),
        case_ub,
        report,
    ) {
        audit_result_sheet(&sheet, case_ub, AuditOpts::constant_distinct_groups(), report);
        if let Some(ab) = sheet.pairwise_comparisons.iter().find(|p| (p.label_a == "A" && p.label_b == "B") || (p.label_a == "B" && p.label_b == "A"))
            && (ab.estimate_diff.is_some_and(|d| d != 0.0) || ab.raw_p_or_q < 0.99)
        {
            report.push(
                ViolationKind::FalseSignificance,
                case_ub,
                format!("unequal-length ULP pair A vs B had diff={:?}, p={}", ab.estimate_diff, ab.raw_p_or_q),
            );
        }
    }

    // RM non-sphericity constant diffs ([1, 1.1, 1.2]..[4, 4.1, 4.2]).
    create_column_nums(&mut s, "col-rm-ns", "paired", &[&[1.0, 2.0, 3.0, 4.0], &[1.1, 2.1, 3.1, 4.1], &[1.2, 2.2, 3.2, 4.2]]);
    let case_ns = "diag/anova/rm_nonsphericity_const_diffs";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-rm-ns", "sheet_id": "rns", "kind": "rm_one_way_anova", "geisser_greenhouse": true, "multiplicity": "tukey" }),
            case_ns,
            report,
        ),
        case_ns,
        report,
    ) {
        audit_result_sheet(&sheet, case_ns, AuditOpts::constant_distinct_groups(), report);
    }
}

fn audit_anova_scales_games_howell_and_ancova_exact(report: &mut Report) {
    let mut s = new_session();
    // Games-Howell on [5,5,5], [2,2,2], [1,2,3]: omit zero-SE A vs. B.
    create_column_nums(&mut s, "col-gh", "unpaired", &[&[5.0, 5.0, 5.0], &[2.0, 2.0, 2.0], &[1.0, 2.0, 3.0]]);
    let case_gh = "diag/anova/games_howell_mixed_zero_se";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-gh", "sheet_id": "rgh", "kind": "ordinary_one_way_anova", "multiplicity": "games_howell" }),
            case_gh,
            report,
        ),
        case_gh,
        report,
    ) {
        audit_result_sheet(&sheet, case_gh, AuditOpts::constant_distinct_groups(), report);
        if sheet.pairwise_comparisons.iter().any(|p| (p.label_a == "A" && p.label_b == "B") || (p.label_a == "B" && p.label_b == "A")) {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_gh, "Games-Howell emitted undefined zero-SE pair `A vs. B`");
        }
    }

    // Run-blocked & RM 2-way post-hoc at 1e-170.
    let mk_grp = |sc: f64| -> Session {
        let mut sg = new_session();
        let a0 = [Some(10.0 * sc), Some(11.3 * sc), Some(9.7 * sc)];
        let a1 = [Some(14.2 * sc), Some(15.4 * sc), Some(13.8 * sc)];
        let b0 = [Some(12.1 * sc), Some(13.5 * sc), Some(11.6 * sc)];
        let b1 = [Some(19.3 * sc), Some(21.0 * sc), Some(18.5 * sc)];
        create_grouped_replicates(&mut sg, "g", 3, &[&[&a0, &a1], &[&b0, &b1]]);
        sg
    };
    let mut s1 = mk_grp(1.0);
    let mut s170 = mk_grp(1e-170);
    for (tag, params) in [
        (
            "run_blocked",
            json!({ "source_sheet_id": "g", "sheet_id": "r", "kind": "rm_one_way_anova", "geisser_greenhouse": false, "multiplicity": "tukey" }),
        ),
        (
            "rm_2way_posthoc",
            json!({ "source_sheet_id": "g", "sheet_id": "r", "kind": "two_way_anova", "repeated_measures": "row_factor_matched", "sphericity_correction": "none", "multiplicity": "tukey" }),
        ),
    ] {
        let case = format!("diag/anova/{tag}_1e-170");
        let base = run_allow_failed(&mut s1, "stats.run", params.clone(), &format!("{case}/base"), report);
        if let Some(sheet) = require_sheet(run_allow_failed(&mut s170, "stats.run", params, &case, report), &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if let Some(b) = &base {
                check_no_silent_cell_drop(b, &sheet, &case, report);
            }
        }
    }

    // Welch ANOVA at 1e308 & Nested ANOVA at 1e160 (checking SS/MS columns directly when UpToDate).
    create_column_nums(&mut s, "col-w308", "unpaired", &[&[1e307, 2e307, 3e307], &[1e308, 1.1e308, 1.2e308]]);
    let case_w308 = "diag/anova/welch_1e308";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-w308", "sheet_id": "rw308", "kind": "welch_anova" }),
            case_w308,
            report,
        ),
        case_w308,
        report,
    ) {
        audit_result_sheet(&sheet, case_w308, AuditOpts::basic_hygiene(), report);
        if !sheet.is_computed_up_to_date() {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_w308, format!("Welch ANOVA failed at 1e308: {:?}", sheet.status));
        }
    }

    let n_sc = 1e160;
    create_nested_sheet(
        &mut s,
        "nst-160",
        2,
        &[
            &[&[Some(1.0 * n_sc), Some(1.1 * n_sc)], &[Some(1.2 * n_sc), Some(1.3 * n_sc)], &[Some(0.9 * n_sc), Some(1.0 * n_sc)]],
            &[&[Some(5.0 * n_sc), Some(5.1 * n_sc)], &[Some(5.2 * n_sc), Some(5.4 * n_sc)], &[Some(4.8 * n_sc), Some(4.9 * n_sc)]],
        ],
    );
    let case_nst = "diag/anova/nested_1e160";
    // Nested ANOVA at 1e160 either returns typed DomainError (`nested_anova_ss_overflow`) or UpToDate with non-empty SS/MS.
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "nst-160", "sheet_id": "rnst", "kind": "nested_anova" }), case_nst, report)
    {
        audit_result_sheet(&sheet, case_nst, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date()
            && let Some(tab) = sheet.tabs.iter().find(|t| t.id == "nested-anova")
        {
            for hdr in ["SS", "MS"] {
                if let Some(ci) = tab.column_headers.iter().position(|h| h == hdr)
                    && tab.rows.iter().any(|r| matches!(r.get(ci), Some(ResultCell::Empty)))
                {
                    report.push(
                        ViolationKind::ScaleEquivarianceFailure,
                        case_nst,
                        format!("nested-anova at 1e160 silently dropped `{hdr}` cell to Empty under UpToDate"),
                    );
                }
            }
        }
    }

    // Pass-3 Blind F58: ANCOVA exact zero-residual fit X=[0, 0, 1e12] across 2 groups omits blank-F P<0.0001 and SE=0.
    let y_ex: Vec<Option<f64>> = [1.0, 1.0, 1.0 + 1e12, 3.0, 3.0, 3.0 + 1e12].into_iter().map(Some).collect();
    let x_ex: Vec<Option<f64>> = [0.0, 0.0, 1e12, 0.0, 0.0, 1e12].into_iter().map(Some).collect();
    let g_ex = ["A", "A", "A", "B", "B", "B"];
    create_mv_sheet(&mut s, "mv-anc-ex", &[MvCol::Num("Y", &y_ex), MvCol::Cat("G", &g_ex), MvCol::Num("X", &x_ex)]);
    let case_anc = "diag/ancova/exact_zero_resid_1e12";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv-anc-ex", "sheet_id": "ranc", "kind": "ancova", "response_column": 0, "group_column": 1, "covariate_columns": [2] }),
            case_anc,
            report,
        ),
        case_anc,
        report,
    ) {
        audit_result_sheet(&sheet, case_anc, AuditOpts::constant_distinct_groups(), report);
        if let Some(ResultCell::PValue { raw, .. }) = find_tab_cell(&sheet, "ancova-table", "g", "p value")
            && *raw < 1e-4
        {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_anc, format!("exact-fit ANCOVA emitted blank-F P={raw}"));
        }
        if let Some(se) = find_tab_cell(&sheet, "ancova-adjusted-means", "a", "se").and_then(ResultCell::as_f64)
            && se == 0.0
        {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_anc, "exact-fit ANCOVA emitted adjusted-means SE = 0.0");
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Regression, GLM Type III / Nested / OOS & Passing-Bablok Edges
// ---------------------------------------------------------------------------

#[test]
fn regression_glm_oos_and_passing_bablok_edges() {
    let mut report = Report::default();
    audit_glm_ulp_pred_hc1_type3_and_nested(&mut report);
    audit_glm_oos_ratio_ci_and_passing_bablok(&mut report);
    report.finish("regression_glm_oos_and_passing_bablok_edges");
}

fn audit_glm_ulp_pred_hc1_type3_and_nested(report: &mut Report) {
    // F38: 1-ULP constant predictor [0.3; 5, 0.1+0.2; 5] in Logistic/Poisson/NB2 must fail cleanly.
    let mut x_ulp = vec![Some(0.3); 5];
    x_ulp.extend(vec![Some(0.1_f64 + 0.2_f64); 5]);
    let y_bin: Vec<Option<f64>> = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0].into_iter().map(Some).collect();
    let y_cnt: Vec<Option<f64>> = [1.0, 2.0, 1.0, 3.0, 2.0, 8.0, 9.0, 7.0, 10.0, 8.0].into_iter().map(Some).collect();
    let mut s = new_session();
    create_mv_sheet(&mut s, "mv-bin", &[MvCol::Num("Y", &y_bin), MvCol::Num("X", &x_ulp)]);
    create_mv_sheet(&mut s, "mv-cnt", &[MvCol::Num("Y", &y_cnt), MvCol::Num("X", &x_ulp)]);
    for (kind, src) in [("logistic_glm", "mv-bin"), ("poisson_glm", "mv-cnt"), ("negbin_glm", "mv-cnt")] {
        let case = format!("diag/reg/ulp_constant_predictor/{kind}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": src, "sheet_id": "r", "kind": kind, "response_column": 0, "predictor_columns": [1] }),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
            if sheet.is_computed_up_to_date() {
                report.push(ViolationKind::DegenerateSparseOrRankFailure, &case, format!("{kind} succeeded on 1-ULP constant predictor"));
            }
        }
    }

    // F39: RobustSandwich linear GLM + OOS at 1e-170 & 1e160: finite non-zero SE, no false "Exact linear fit".
    let x_base = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 4.5];
    let y_base = [Some(2.1), Some(4.3), Some(5.8), Some(8.2), Some(9.9), Some(12.4), Some(13.8), Some(16.1), None];
    for &(lbl, sc) in &[("1e-170", 1e-170), ("1e160", 1e160)] {
        let xs: Vec<Option<f64>> = x_base.iter().map(|v| Some(*v)).collect();
        let ys: Vec<Option<f64>> = y_base.iter().map(|o| o.map(|v| v * sc)).collect();
        let mut sr = new_session();
        create_mv_sheet(&mut sr, "mv-hc1", &[MvCol::Num("Y", &ys), MvCol::Num("X", &xs)]);
        let case = format!("diag/reg/linear_glm_hc1_oos/{lbl}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut sr,
                "stats.run",
                json!({
                    "source_sheet_id": "mv-hc1", "sheet_id": "r", "kind": "glm",
                    "response_column": 0, "predictor_columns": [1],
                    "dispersion_mode": "robust_sandwich", "emit_influence_diagnostics": true
                }),
                &case,
                report,
            ),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if let Some(tab) = sheet.tabs.iter().find(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals) {
                if tab.footnotes.iter().any(|f| f.to_ascii_lowercase().contains("exact linear fit")) {
                    report.push(ViolationKind::ScaleEquivarianceFailure, &case, "HC1 linear GLM emitted false `Exact linear fit` footnote");
                }
                if let Some(se_c) = tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("se"))
                    && tab.rows.iter().any(|r| r.get(se_c).and_then(ResultCell::as_f64) == Some(0.0))
                {
                    report.push(ViolationKind::ScaleEquivarianceFailure, &case, "HC1 linear GLM underflowed SE to 0.0");
                }
            }
        }
    }

    // Pass-3 Review #4: Linear GLM Type III mixed magnitude [1e-160..3e-160], [1e-160..3e-160], [0.1; 3] -> finite SS_drop ~ 0.02.
    let y_mix: Vec<Option<f64>> = [1e-160, 2e-160, 3e-160, 1e-160, 2e-160, 3e-160, 0.1, 0.1, 0.1].into_iter().map(Some).collect();
    let g_mix = ["Low", "Low", "Low", "Mid", "Mid", "Mid", "High", "High", "High"];
    create_mv_sheet(&mut s, "mv-mix", &[MvCol::Num("Y", &y_mix), MvCol::Cat("G", &g_mix)]);
    let case_mix = "diag/reg/linear_glm_type3_mixed_magnitude";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv-mix", "sheet_id": "rmix", "kind": "glm", "response_column": 0, "predictor_columns": [1] }),
            case_mix,
            report,
        ),
        case_mix,
        report,
    ) {
        audit_result_sheet(&sheet, case_mix, AuditOpts::basic_hygiene(), report);
        let ss_drop = require_tab_cell(&sheet, "glm-linear-type-iii", "g", "ss", case_mix, report).and_then(ResultCell::as_f64);
        if ss_drop.is_none_or(|v| (v - 0.02).abs() > 1e-3) {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_mix, format!("mixed-magnitude Type III SS_drop drifted: {ss_drop:?}"));
        }
    }

    // Pass-3 Blind F56: 3-level categorical 1-ULP constant Y Type III + nested F (F == 0, P == 1) & 1e-170/1e160 nested F.
    let y_3ulp: Vec<Option<f64>> =
        [0.3, 0.3, 0.1_f64 + 0.2_f64, 0.3, 0.1_f64 + 0.2_f64, 0.3, 0.1_f64 + 0.2_f64, 0.3, 0.3].into_iter().map(Some).collect();
    let g_3 = ["A", "A", "A", "B", "B", "B", "C", "C", "C"];
    let x_3: Vec<Option<f64>> = [1.0, 2.0, 3.0, 1.5, 2.5, 3.5, 1.2, 2.2, 3.2].into_iter().map(Some).collect();
    create_mv_sheet(&mut s, "mv-3ulp", &[MvCol::Num("Y", &y_3ulp), MvCol::Cat("G", &g_3), MvCol::Num("X", &x_3)]);
    let case_3u = "diag/reg/linear_glm_3cat_ulp_type3_nested";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({
                "source_sheet_id": "mv-3ulp", "sheet_id": "r3u", "kind": "glm",
                "response_column": 0, "predictor_columns": [1, 2],
                "nested_comparison": { "include_intercept": true, "terms": [{ "Main": 2 }] }
            }),
            case_3u,
            report,
        ),
        case_3u,
        report,
    ) {
        audit_result_sheet(&sheet, case_3u, AuditOpts::constant_null(), report);
    }

    let y_n0 = [2.1, 4.2, 5.9, 7.1, 9.4, 11.0, 12.2, 14.5, 15.9];
    let mk_nest = |sc: f64| -> Session {
        let mut sn = new_session();
        let ys: Vec<Option<f64>> = y_n0.iter().map(|v| Some(v * sc)).collect();
        create_mv_sheet(&mut sn, "mv-n", &[MvCol::Num("Y", &ys), MvCol::Cat("G", &g_3), MvCol::Num("X", &x_3)]);
        sn
    };
    let nest_params = json!({
        "source_sheet_id": "mv-n", "sheet_id": "rn", "kind": "glm",
        "response_column": 0, "predictor_columns": [1, 2],
        "nested_comparison": { "include_intercept": true, "terms": [{ "Main": 2 }] }
    });
    let mut sn1 = mk_nest(1.0);
    let base_nest =
        require_sheet(run_allow_failed(&mut sn1, "stats.run", nest_params.clone(), "diag/reg/nested_base", report), "diag/reg/nested_base", report);
    for &(lbl, sc) in &[("1e-170", 1e-170), ("1e160", 1e160)] {
        let mut sn = mk_nest(sc);
        let case = format!("diag/reg/linear_glm_nested_f/{lbl}");
        if let Some(sheet) = require_sheet(run_allow_failed(&mut sn, "stats.run", nest_params.clone(), &case, report), &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if let Some(base) = &base_nest {
                let bf = base.lookup_scalar("Nested F", None);
                let sf = sheet.lookup_scalar("Nested F", None);
                match (bf, sf) {
                    (Some(b), Some(v)) if (b - v).abs() > 1e-3 * b.abs().max(1.0) => {
                        report.push(ViolationKind::ScaleEquivarianceFailure, &case, format!("Nested F drifted: base={b}, scaled={v}"));
                    }
                    (None, _) | (_, None) => {
                        report.push(ViolationKind::CoherenceViolation, &case, format!("missing Nested F scalar (base={bf:?}, scaled={sf:?})"));
                    }
                    _ => {}
                }
            }
        }
    }
}

fn audit_glm_oos_ratio_ci_and_passing_bablok(report: &mut Report) {
    // Pass-3 Blind F54: constant QuasiPoisson/RobustSandwich OOS omits SE(eta) & CI; distant x_new=1e12 omits collapsed CI.
    let mut s = new_session();
    let x_c: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 3.5].into_iter().map(Some).collect();
    let y_c = [Some(5.0), Some(5.0), Some(5.0), Some(5.0), Some(5.0), Some(5.0), None];
    create_mv_sheet(&mut s, "mv-qp-oos", &[MvCol::Num("Y", &y_c), MvCol::Num("X", &x_c)]);
    for mode in ["quasi_poisson", "robust_sandwich"] {
        let case = format!("diag/reg/const_poisson_oos/{mode}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut s,
                "stats.run",
                json!({ "source_sheet_id": "mv-qp-oos", "sheet_id": "rqo", "kind": "poisson_glm", "response_column": 0, "predictor_columns": [1], "dispersion_mode": mode }),
                &case,
                report,
            ),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
            if let Some(tab) = sheet.tabs.iter().find(|t| t.id.contains("oos") || t.id.contains("predict"))
                && let Some(se_c) = tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("se"))
                && tab.rows.iter().any(|r| r.get(se_c).and_then(ResultCell::as_f64) == Some(0.0))
            {
                report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, &case, "constant Poisson OOS emitted SE(eta) = 0.0");
            }
        }
    }

    let x_far: Vec<Option<f64>> = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 1e12].into_iter().map(Some).collect();
    let y_fb = [Some(0.0), Some(0.0), Some(1.0), Some(0.0), Some(1.0), Some(1.0), Some(1.0), Some(1.0), None];
    let y_fc = [Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(6.0), Some(9.0), Some(12.0), Some(17.0), None];
    create_mv_sheet(&mut s, "mv-fb-oos", &[MvCol::Num("Y", &y_fb), MvCol::Num("X", &x_far)]);
    create_mv_sheet(&mut s, "mv-fc-oos", &[MvCol::Num("Y", &y_fc), MvCol::Num("X", &x_far)]);
    for (kind, src) in [("logistic_glm", "mv-fb-oos"), ("poisson_glm", "mv-fc-oos"), ("negbin_glm", "mv-fc-oos")] {
        let case = format!("diag/reg/distant_x_oos_1e12/{kind}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut s,
                "stats.run",
                json!({ "source_sheet_id": src, "sheet_id": "rf", "kind": kind, "response_column": 0, "predictor_columns": [1] }),
                &case,
                report,
            ),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
        }
    }

    // F40: Logistic/Poisson/NB2/SimpleLogistic at x ~ 1e17 must NOT emit collapsed [1.0, 1.0] ratio CI.
    let xs17 = [1e17, 2e17, 3e17, 4e17, 5e17, 6e17, 7e17, 8e17, 9e17, 10e17];
    let x_opt: Vec<Option<f64>> = xs17.iter().copied().map(Some).collect();
    let y_bin = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let y_bin_opt: Vec<Option<f64>> = y_bin.iter().copied().map(Some).collect();
    let y_cnt_opt: Vec<Option<f64>> = [2.0, 3.0, 4.0, 5.0, 7.0, 8.0, 11.0, 12.0, 15.0, 18.0].into_iter().map(Some).collect();
    create_mv_sheet(&mut s, "mv-b17", &[MvCol::Num("Y", &y_bin_opt), MvCol::Num("X", &x_opt)]);
    create_mv_sheet(&mut s, "mv-c17", &[MvCol::Num("Y", &y_cnt_opt), MvCol::Num("X", &x_opt)]);
    for (kind, src) in [("logistic_glm", "mv-b17"), ("poisson_glm", "mv-c17"), ("negbin_glm", "mv-c17")] {
        let case = format!("diag/reg/ratio_ci_x_1e17/{kind}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut s,
                "stats.run",
                json!({ "source_sheet_id": src, "sheet_id": "r", "kind": kind, "response_column": 0, "predictor_columns": [1] }),
                &case,
                report,
            ),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
        }
    }
    create_xy_single(&mut s, "xy-sl17", &xs17, &[&y_bin]);
    let case_sl = "diag/reg/ratio_ci_x_1e17/simple_logistic";
    if let Some(sheet) = require_sheet(
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "xy-sl17", "sheet_id": "rsl", "kind": "simple_logistic" }), case_sl, report),
        case_sl,
        report,
    ) {
        audit_result_sheet(&sheet, case_sl, AuditOpts::basic_hygiene(), report);
    }

    // F41: Passing-Bablok on exact linear y = 2x + 1 & [-1e308, 0, 1e308].
    create_xy_single(&mut s, "xy-pb-ex", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[&[3.0, 5.0, 7.0, 9.0, 11.0, 13.0]]);
    let case_pbe = "diag/reg/passing_bablok_exact_linear";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "xy-pb-ex", "sheet_id": "rpbe", "kind": "passing_bablok" }),
            case_pbe,
            report,
        ),
        case_pbe,
        report,
    ) {
        audit_result_sheet(&sheet, case_pbe, AuditOpts::constant_distinct_groups(), report);
        for fc in &sheet.fitted_curves {
            if fc.points.iter().any(|pt| pt.ci_lower.is_some() || pt.ci_upper.is_some()) {
                report.push(ViolationKind::InferentialZeroWidthCi, case_pbe, "exact-linear Passing-Bablok emitted zero-width fitted band");
                break;
            }
        }
        if let Some(ResultCell::Text(t)) = require_tab_cell(&sheet, "pb-parameters", "slope", "identity", case_pbe, report)
            && t.to_ascii_lowercase().contains("ci excludes")
        {
            report.push(ViolationKind::FalseSignificance, case_pbe, format!("exact-linear Passing-Bablok claimed `{t}`"));
        }
    }

    create_xy_single(&mut s, "xy-pb-big", &[-1e308, 0.0, 1e308], &[&[-1e308, 0.0, 1e308]]);
    let case_pbb = "diag/reg/passing_bablok_extreme_1e308";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "xy-pb-big", "sheet_id": "rpbb", "kind": "passing_bablok" }),
            case_pbb,
            report,
        ),
        case_pbb,
        report,
    ) {
        audit_result_sheet(&sheet, case_pbb, AuditOpts::basic_hygiene(), report);
        if !sheet.is_computed_up_to_date() {
            report.push(
                ViolationKind::ScaleEquivarianceFailure,
                case_pbb,
                format!("Passing-Bablok failed on [-1e308, 0, 1e308]: {:?}", sheet.status),
            );
        }
    }
}
