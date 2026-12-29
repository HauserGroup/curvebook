#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Pass-2 Closure Wave guard tests covering findings `F25`–`F53` and Step-5 reviewer/blind-searcher
//! gaps across Fit, Stats, ANOVA, Regression, Multivariate/Categorical/Survival, Transform, Chart,
//! and Methods Report surfaces.
//!
//! Every test drives CurveBook through public `Session::execute` JSON commands (plus the portable
//! `execute_math_op` helper for `UserExpression` error-bar propagation) and runs deterministically.

use curvebook_transform::{MathTransformOp, TransformContext, execute_math_op};

use super::empty_sparse_and_error_bars::{export_svg_and_preflight, extract_error_bar_group, extract_svg_y_coords};
use super::{
    AuditOpts, MvCol, Report, ViolationKind, audit_result_sheet, check_no_silent_cell_drop, create_column_nums, create_contingency_sheet,
    create_grouped_replicates, create_mv_sheet, create_nested_sheet, create_survival_sheet, create_xy_single, create_xy_subcols, new_session,
    run_allow_failed,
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

fn find_tab_cell<'a>(sheet: &'a ResultSheet, tab_id: &str, row_substr: &str, col_substr: &str) -> Option<&'a ResultCell> {
    let tab = sheet.tabs.iter().find(|t| t.id == tab_id)?;
    let r_idx = tab.row_labels.iter().position(|r| r.to_ascii_lowercase().contains(&row_substr.to_ascii_lowercase()))?;
    let c_idx = tab.column_headers.iter().position(|c| c.to_ascii_lowercase().contains(&col_substr.to_ascii_lowercase()))?;
    tab.rows.get(r_idx)?.get(c_idx)
}

// ---------------------------------------------------------------------------
// 1. Fit & Fit-Models Gaps (F25–F31 + Review B #1/#3/#4/#5/#6/#7)
// ---------------------------------------------------------------------------

#[test]
fn pass2_fit_and_fit_models_gaps() {
    let mut report = Report::default();
    audit_p2_linear_tiny_scale_const_lines_and_bands(&mut report);
    audit_p2_nonlinear_contrasts_and_comparisons(&mut report);
    audit_p2_nonlinear_lof_wls_poly_homo_and_deming(&mut report);
    report.finish("pass2_fit_and_fit_models_gaps");
}

fn audit_p2_linear_tiny_scale_const_lines_and_bands(report: &mut Report) {
    // F25: Linear OLS & compare_linear_lines at Y ~ 1e-162 (non-significant noisy data).
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let y_noisy_a = [1.0e-162, 5.0e-162, 2.0e-162, 4.0e-162, 1.5e-162, 3.5e-162];
    let y_noisy_b = [2.0e-162, 1.0e-162, 4.5e-162, 2.5e-162, 5.0e-162, 1.5e-162];
    let mut s = new_session();
    create_xy_single(&mut s, "xy-tiny", &xs, &[&y_noisy_a, &y_noisy_b]);
    let case_lin = "p2/fit/linear_tiny_1e-162_noisy";
    if let Some(sheet) =
        run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy-tiny", "sheet_id": "r1", "kind": "linear" }), case_lin, report)
    {
        audit_result_sheet(&sheet, case_lin, AuditOpts::basic_hygiene(), report);
        if let Some(r2) = sheet.lookup_scalar("R2", Some(0))
            && r2 > 0.5
        {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_lin, format!("noisy 1e-162 linear fit fabricated R2={r2}"));
        }
        if let Some(p) = sheet.lookup_scalar("PValue", Some(0))
            && p < 0.05
        {
            report.push(ViolationKind::FalseSignificance, case_lin, format!("noisy 1e-162 linear fit fabricated P={p}"));
        }
    }

    // F26: Two constant lines [5;4] vs [10;4] must NOT emit P = 0 elevation test.
    let xs4 = [1.0, 2.0, 3.0, 4.0];
    create_xy_single(&mut s, "xy-clines", &xs4, &[&[5.0; 4], &[10.0; 4]]);
    let case_cl = "p2/fit/compare_linear_lines_const_5_vs_10";
    if let Some(sheet) =
        run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy-clines", "sheet_id": "r2", "kind": "linear" }), case_cl, report)
    {
        audit_result_sheet(&sheet, case_cl, AuditOpts::constant_distinct_groups(), report);
        if let Some(ResultCell::PValue { raw, .. }) = find_tab_cell(&sheet, "linear_comparison", "elevation", "p value")
            && *raw == 0.0
        {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_cl, "elevation ANCOVA emitted P = 0.0 for constant lines [5;4] vs [10;4]");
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
    let case_band = "p2/fit/linear_const_y_bands_and_interp";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({
            "source_sheet_id": "xy-band", "sheet_id": "r3", "kind": "linear",
            "confidence_bands": true, "prediction_bands": true, "interpolate_unknowns": true
        }),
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

fn audit_p2_nonlinear_contrasts_and_comparisons(report: &mut Report) {
    let xs4 = [1.0, 2.0, 3.0, 4.0];
    let mut s = new_session();
    create_xy_single(&mut s, "nl-c", &xs4, &[&[5.0; 4], &[10.0; 4]]);
    let case_ctr = "p2/fit/nonlinear_shared_contrasts_const_5_vs_10";
    if let Some(sheet) = run_allow_failed(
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
    ) {
        audit_result_sheet(&sheet, case_ctr, AuditOpts::constant_distinct_groups(), report);
        if let Some(inf_hit) = has_literal_inf_paren(&sheet) {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_ctr, inf_hit);
        }
    }

    // Noisy Y ~ 1e-160 contrasts: must have non-zero SE and non-zero P (no collapse to P = 0 / SE = 0).
    let y_a = [2.1e-160, 4.2e-160, 5.9e-160, 8.3e-160, 9.8e-160];
    let y_b = [2.3e-160, 4.0e-160, 6.2e-160, 7.9e-160, 10.1e-160];
    create_xy_single(&mut s, "nl-t", &[1.0, 2.0, 3.0, 4.0, 5.0], &[&y_a, &y_b]);
    let case_tc = "p2/fit/nonlinear_contrasts_tiny_1e-160";
    if let Some(sheet) = run_allow_failed(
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
    ) {
        audit_result_sheet(&sheet, case_tc, AuditOpts::basic_hygiene(), report);
        if let Some(tab) = sheet.tabs.iter().find(|t| t.id.contains("contrast"))
            && let Some(se_c) = tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("se"))
            && tab.rows.iter().any(|r| r.get(se_c).and_then(ResultCell::as_f64) == Some(0.0))
        {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_tc, "1e-160 nonlinear contrast underflowed SE to 0.0");
        }
    }

    // Extra-SS F & AICc on [5;4] vs [10;4], all-zero Y=[0;6], and noisy 1e-162.
    create_xy_single(&mut s, "nl-z", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[&[0.0; 6]]);
    let y162 = [2.1e-162, 4.3e-162, 5.8e-162, 8.2e-162, 9.9e-162, 12.1e-162];
    create_xy_single(&mut s, "nl-162", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[&y162]);
    for (tag, src, eq_alt, opts) in [
        ("const_5_10", "nl-c", "polynomial_2", AuditOpts::constant_distinct_groups()),
        ("all_zero", "nl-z", "polynomial_2", AuditOpts::constant_null()),
        ("noisy_1e-162", "nl-162", "polynomial_2", AuditOpts::basic_hygiene()),
    ] {
        for method in ["extra_sum_of_squares_f", "aicc"] {
            let case = format!("p2/fit/nonlinear_cmp_{method}/{tag}");
            if let Some(sheet) = run_allow_failed(
                &mut s,
                "fit.run",
                json!({
                    "source_sheet_id": src, "sheet_id": "rcmp", "kind": "nonlinear",
                    "equation_id": "straight_line",
                    "comparison": { "method": method, "question": { "AlternativeEquation": { "equation_id": eq_alt } } }
                }),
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
}

fn audit_p2_nonlinear_lof_wls_poly_homo_and_deming(report: &mut Report) {
    // Lack-of-fit at 1e-120: scale-invariant F/P vs s=1.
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
    let b_lof = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-lof1", "sheet_id": "blof", "kind": "nonlinear", "equation_id": "straight_line" }),
        "p2/fit/lof_base",
        report,
    );
    let case_lof = "p2/fit/nonlinear_lof_1e-120";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-lof2", "sheet_id": "slof", "kind": "nonlinear", "equation_id": "straight_line" }),
        case_lof,
        report,
    ) {
        audit_result_sheet(&sheet, case_lof, AuditOpts::basic_hygiene(), report);
        if let Some(base) = &b_lof {
            check_no_silent_cell_drop(base, &sheet, case_lof, report);
            if let (Some(bf), Some(sf)) = (
                find_tab_cell(base, "nonlinear_diagnostics", "lack of fit", "value").and_then(ResultCell::as_f64),
                find_tab_cell(&sheet, "nonlinear_diagnostics", "lack of fit", "value").and_then(ResultCell::as_f64),
            ) && (bf - sf).abs() > 1e-3 * bf.abs().max(1.0)
            {
                report.push(ViolationKind::ScaleEquivarianceFailure, case_lof, format!("lack-of-fit F drifted: base={bf}, scaled={sf}"));
            }
        }
    }

    // 1/Y^2 noisy fit at y ~ 1e16 with one exact r == 0 point must NOT collapse comparison to F=0, P=1.
    let xs_w = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys_w = [1.0e16, 2.0e16, 3.2e16, 3.9e16, 5.1e16, 6.0e16];
    create_xy_single(&mut s, "xy-w16", &xs_w, &[&ys_w]);
    let case_w16 = "p2/fit/nonlinear_wls_1_over_y2_1e16";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-w16", "sheet_id": "rw16", "kind": "nonlinear", "equation_id": "straight_line", "weighting": "inv_y_sq" }),
        case_w16,
        report,
    ) {
        audit_result_sheet(&sheet, case_w16, AuditOpts::basic_hygiene(), report);
        if let Some(r2) = sheet.lookup_scalar("WeightedR2", None)
            && r2 < 0.9
        {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_w16, format!("1/Y^2 fit at 1e16 collapsed WeightedR2={r2}"));
        }
    }

    // polynomial_3 at X ~ 1e160: must NOT emit B3 = 0, SE = 0, CI = [0, 0].
    let xs_p3 = [1e160, 2e160, 3e160, 4e160, 5e160, 6e160];
    let ys_p3 = [1.0, 8.2, 26.8, 64.5, 124.2, 216.9];
    create_xy_single(&mut s, "xy-p3", &xs_p3, &[&ys_p3]);
    let case_p3 = "p2/fit/polynomial_3_x_1e160";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-p3", "sheet_id": "rp3", "kind": "nonlinear", "equation_id": "polynomial_3" }),
        case_p3,
        report,
    ) {
        audit_result_sheet(&sheet, case_p3, AuditOpts::basic_hygiene(), report);
    }

    // Homoscedasticity on n = 3: must NOT emit P = 0.0.
    create_xy_single(&mut s, "xy-n3", &[1.0, 2.0, 3.0], &[&[1.1, 2.5, 2.9]]);
    let case_h3 = "p2/fit/nonlinear_homoscedasticity_n3";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "fit.run",
        json!({ "source_sheet_id": "xy-n3", "sheet_id": "rh3", "kind": "nonlinear", "equation_id": "straight_line" }),
        case_h3,
        report,
    ) {
        audit_result_sheet(&sheet, case_h3, AuditOpts::basic_hygiene(), report);
        if let Some(ResultCell::PValue { raw, .. }) = find_tab_cell(&sheet, "nonlinear_diagnostics", "homoscedasticity", "p")
            && *raw == 0.0
        {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_h3, "homoscedasticity emitted P = 0.0 at n = 3");
        }
    }

    // Deming at Y ~ 1e-165: sy_x must stay non-zero (scale-equivariant).
    let yd = [2.1e-165, 4.3e-165, 5.8e-165, 8.2e-165, 9.9e-165];
    let xd = [1.0e-165, 2.0e-165, 3.0e-165, 4.0e-165, 5.0e-165];
    create_xy_single(&mut s, "xy-dem", &xd, &[&yd]);
    let case_dem = "p2/fit/deming_tiny_1e-165";
    if let Some(sheet) =
        run_allow_failed(&mut s, "fit.run", json!({ "source_sheet_id": "xy-dem", "sheet_id": "rdem", "kind": "deming" }), case_dem, report)
    {
        audit_result_sheet(&sheet, case_dem, AuditOpts::basic_hygiene(), report);
        if let Some(syx) = sheet.lookup_scalar("Sy.x", Some(0)).or_else(|| sheet.lookup_scalar("Sy.x", None))
            && syx == 0.0
        {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_dem, "Deming Sy.x underflowed to 0.0 at 1e-165");
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Stats & Normality Gaps (F32–F35 + Review A #2/#5/#8/#12)
// ---------------------------------------------------------------------------

#[test]
fn pass2_stats_and_normality_gaps() {
    let mut report = Report::default();
    let mut s = new_session();

    // F34: Normality battery on [0.3; 9, 0.1+0.2] must NOT emit P < 0.5.
    let mut norm_v = vec![0.3; 9];
    norm_v.push(0.1_f64 + 0.2_f64);
    create_column_nums(&mut s, "col-norm", "unpaired", &[&norm_v]);
    let case_norm = "p2/stats/normality_ulp_constant";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-norm", "sheet_id": "rn", "kind": "normality" }), case_norm, &mut report)
    {
        audit_result_sheet(&sheet, case_norm, AuditOpts::constant_null(), &mut report);
    }

    // F33: Bootstrap Percentile on [5; 5] & BCa on [0.3; 4, 0.1+0.2] must NOT emit zero-width CI.
    create_column_nums(&mut s, "col-b5", "unpaired", &[&[5.0; 5]]);
    let b_ulp = [0.3, 0.3, 0.3, 0.3, 0.1_f64 + 0.2_f64];
    create_column_nums(&mut s, "col-bu", "unpaired", &[&b_ulp]);
    for (tag, src, method) in [("const_5_percentile", "col-b5", "percentile"), ("ulp_bca", "col-bu", "bca")] {
        let case = format!("p2/stats/bootstrap_{tag}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({
                "source_sheet_id": src, "sheet_id": "rb", "kind": "descriptive_stats",
                "bootstrap_ci": { "method": method, "resamples": 400, "seed": 42 }
            }),
            &case,
            &mut report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), &mut report);
        }
    }

    // F35: ShiftFunction on [5; 4] vs [2; 4]: Excludes Zero must be Empty when CI omitted (not Bool(true)).
    create_column_nums(&mut s, "col-sf", "unpaired", &[&[5.0; 4], &[2.0; 4]]);
    let case_sf = "p2/stats/shift_function_const_5_vs_2";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-sf", "sheet_id": "rsf", "kind": "shift_function" }),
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
        let case = format!("p2/stats/{kind}_n2_no_inf_levene");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-n2", "sheet_id": "rn2", "kind": kind }), &case, &mut report)
        {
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
        let case = format!("p2/stats/{kind}_1ulp_within");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-lv", "sheet_id": "rlv", "kind": kind }), &case, &mut report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), &mut report);
        }
    }

    // Review A #2: Hodges-Lehmann with 1e17 distant outlier preserves genuine shift (~-297) & finite CI.
    create_column_nums(&mut s, "col-hl", "unpaired", &[&[1.0, 2.0, 3.0, 4.0, 5.0, 1e17], &[100.0, 200.0, 300.0, 400.0, 500.0, 1e17]]);
    let case_hl = "p2/stats/hodges_lehmann_1e17_outlier";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-hl", "sheet_id": "rhl", "kind": "mann_whitney" }), case_hl, &mut report)
    {
        audit_result_sheet(&sheet, case_hl, AuditOpts::basic_hygiene(), &mut report);
        let hl_est = find_tab_cell(&sheet, "mann-whitney", "hodges-lehmann", "vs").and_then(ResultCell::as_f64);
        if hl_est.is_none_or(|v| (v + 297.0).abs() > 15.0) {
            report.push(
                ViolationKind::ScaleEquivarianceFailure,
                case_hl,
                format!("Hodges-Lehmann shift snapped/drifted with 1e17 outlier: got {hl_est:?}, expected ~-297"),
            );
        }
        if !matches!(find_tab_cell(&sheet, "mann-whitney", "ci of", "vs"), Some(ResultCell::ConfidenceInterval { .. })) {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_hl, "Hodges-Lehmann CI falsely dropped under 1e17 outlier");
        }
    }

    report.finish("pass2_stats_and_normality_gaps");
}

// ---------------------------------------------------------------------------
// 3. ANOVA Gaps (F36–F37 + Review A #1/#6)
// ---------------------------------------------------------------------------

#[test]
fn pass2_anova_gaps() {
    let mut report = Report::default();
    audit_p2_anova_rm_and_per_group_ulp(&mut report);
    audit_p2_anova_scales_and_games_howell(&mut report);
    report.finish("pass2_anova_gaps");
}

fn audit_p2_anova_rm_and_per_group_ulp(report: &mut Report) {
    // Review A #1: Additive O(1) RM One-Way (zero residual MSE) must omit contrasts instead of
    // fabricating bogus SEs from between-subject column SDs.
    let mut s = new_session();
    create_column_nums(&mut s, "col-rm-add", "paired", &[&[10.0, 20.0, 30.0, 40.0], &[15.0, 25.0, 35.0, 45.0], &[20.0, 30.0, 40.0, 50.0]]);
    for mult in ["tukey", "linear_trend"] {
        let case = format!("p2/anova/rm_additive_zero_mse/{mult}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "col-rm-add", "sheet_id": "r", "kind": "rm_one_way_anova", "geisser_greenhouse": false, "multiplicity": mult }),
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

    // Review A #6: Per-group 1-ULP constant distinct groups under Welch & Ordinary post-hoc.
    let g_a = [0.3, 0.3, 0.1_f64 + 0.2_f64, 0.1_f64 + 0.2_f64];
    let g_b = [1.3, 1.3, 1.1_f64 + 0.2_f64, 1.1_f64 + 0.2_f64];
    create_column_nums(&mut s, "col-pg-ulp", "unpaired", &[&g_a, &g_b]);
    let case_w = "p2/anova/per_group_1ulp_welch";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-pg-ulp", "sheet_id": "rw", "kind": "welch_anova" }), case_w, report)
    {
        audit_result_sheet(&sheet, case_w, AuditOpts::constant_distinct_groups(), report);
        if sheet.is_computed_up_to_date() {
            report.push(
                ViolationKind::ZeroSeInfiniteStatOrZeroP,
                case_w,
                "Welch ANOVA succeeded on per-group 1-ULP constant groups instead of failing",
            );
        }
    }
    let case_o = "p2/anova/per_group_1ulp_ordinary_tukey";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-pg-ulp", "sheet_id": "ro", "kind": "ordinary_one_way_anova", "multiplicity": "tukey" }),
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

    // F36: RM non-sphericity constant diffs ([1, 1.1, 1.2]..[4, 4.1, 4.2]).
    create_column_nums(&mut s, "col-rm-ns", "paired", &[&[1.0, 2.0, 3.0, 4.0], &[1.1, 2.1, 3.1, 4.1], &[1.2, 2.2, 3.2, 4.2]]);
    let case_ns = "p2/anova/rm_nonsphericity_const_diffs";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-rm-ns", "sheet_id": "rns", "kind": "rm_one_way_anova", "geisser_greenhouse": true, "multiplicity": "tukey" }),
        case_ns,
        report,
    ) {
        audit_result_sheet(&sheet, case_ns, AuditOpts::constant_distinct_groups(), report);
    }
}

fn audit_p2_anova_scales_and_games_howell(report: &mut Report) {
    let mut s = new_session();
    // F36: Ordinary + Games-Howell on [5,5,5], [2,2,2], [1,2,3]: omit A vs. B while preserving A vs. C / B vs. C.
    create_column_nums(&mut s, "col-gh", "unpaired", &[&[5.0, 5.0, 5.0], &[2.0, 2.0, 2.0], &[1.0, 2.0, 3.0]]);
    let case_gh = "p2/anova/games_howell_mixed_zero_se";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "col-gh", "sheet_id": "rgh", "kind": "ordinary_one_way_anova", "multiplicity": "games_howell" }),
        case_gh,
        report,
    ) {
        audit_result_sheet(&sheet, case_gh, AuditOpts::constant_distinct_groups(), report);
        if sheet.pairwise_comparisons.iter().any(|p| (p.label_a == "A" && p.label_b == "B") || (p.label_a == "B" && p.label_b == "A")) {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_gh, "Games-Howell emitted undefined zero-SE pair `A vs. B`");
        }
    }

    // F36: Run-blocked & RM 2-way post-hoc at 1e-170 (scale-invariant vs s=1).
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
        let case = format!("p2/anova/{tag}_1e-170");
        let base = run_allow_failed(&mut s1, "stats.run", params.clone(), &format!("{case}/base"), report);
        if let Some(sheet) = run_allow_failed(&mut s170, "stats.run", params, &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if let Some(b) = &base {
                check_no_silent_cell_drop(b, &sheet, &case, report);
            }
        }
    }

    // F37: Welch ANOVA at 1e308 & Nested ANOVA at 1e160.
    create_column_nums(&mut s, "col-w308", "unpaired", &[&[1e307, 2e307, 3e307], &[1e308, 1.1e308, 1.2e308]]);
    let case_w308 = "p2/anova/welch_1e308";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "col-w308", "sheet_id": "rw308", "kind": "welch_anova" }), case_w308, report)
    {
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
    let case_nst = "p2/anova/nested_1e160";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "nst-160", "sheet_id": "rnst", "kind": "nested_anova" }), case_nst, report)
    {
        audit_result_sheet(&sheet, case_nst, AuditOpts::basic_hygiene(), report);
        if sheet.is_computed_up_to_date() && sheet.tabs.iter().any(|t| t.rows.iter().any(|r| r.iter().all(|c| matches!(c, ResultCell::Empty)))) {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_nst, "nested ANOVA at 1e160 silently dropped cells under UpToDate");
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Regression Gaps (F38–F41)
// ---------------------------------------------------------------------------

#[test]
fn pass2_regression_gaps() {
    let mut report = Report::default();
    audit_p2_glm_ulp_pred_and_hc1(&mut report);
    audit_p2_glm_ratio_ci_and_passing_bablok(&mut report);
    report.finish("pass2_regression_gaps");
}

fn audit_p2_glm_ulp_pred_and_hc1(report: &mut Report) {
    // F38: 1-ULP constant predictor [0.3; 5, 0.1+0.2; 5] in Logistic/Poisson/NB2 must fail cleanly.
    let mut x_ulp = vec![Some(0.3); 5];
    x_ulp.extend(vec![Some(0.1_f64 + 0.2_f64); 5]);
    let y_bin: Vec<Option<f64>> = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0].into_iter().map(Some).collect();
    let y_cnt: Vec<Option<f64>> = [1.0, 2.0, 1.0, 3.0, 2.0, 8.0, 9.0, 7.0, 10.0, 8.0].into_iter().map(Some).collect();
    let mut s = new_session();
    create_mv_sheet(&mut s, "mv-bin", &[MvCol::Num("Y", &y_bin), MvCol::Num("X", &x_ulp)]);
    create_mv_sheet(&mut s, "mv-cnt", &[MvCol::Num("Y", &y_cnt), MvCol::Num("X", &x_ulp)]);
    for (kind, src) in [("logistic_glm", "mv-bin"), ("poisson_glm", "mv-cnt"), ("negbin_glm", "mv-cnt")] {
        let case = format!("p2/reg/ulp_constant_predictor/{kind}");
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
        let case = format!("p2/reg/linear_glm_hc1_oos/{lbl}");
        if let Some(sheet) = run_allow_failed(
            &mut sr,
            "stats.run",
            json!({
                "source_sheet_id": "mv-hc1", "sheet_id": "r", "kind": "glm",
                "response_column": 0, "predictor_columns": [1],
                "dispersion_mode": "robust_sandwich", "emit_influence_diagnostics": true
            }),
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
}

fn audit_p2_glm_ratio_ci_and_passing_bablok(report: &mut Report) {
    // F40: Logistic/Poisson/NB2/SimpleLogistic at x ~ 1e17 must NOT emit collapsed [1.0, 1.0] ratio CI.
    let xs17 = [1e17, 2e17, 3e17, 4e17, 5e17, 6e17, 7e17, 8e17, 9e17, 10e17];
    let x_opt: Vec<Option<f64>> = xs17.iter().copied().map(Some).collect();
    let y_bin = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let y_bin_opt: Vec<Option<f64>> = y_bin.iter().copied().map(Some).collect();
    let y_cnt_opt: Vec<Option<f64>> = [2.0, 3.0, 4.0, 5.0, 7.0, 8.0, 11.0, 12.0, 15.0, 18.0].into_iter().map(Some).collect();
    let mut s = new_session();
    create_mv_sheet(&mut s, "mv-b17", &[MvCol::Num("Y", &y_bin_opt), MvCol::Num("X", &x_opt)]);
    create_mv_sheet(&mut s, "mv-c17", &[MvCol::Num("Y", &y_cnt_opt), MvCol::Num("X", &x_opt)]);
    for (kind, src) in [("logistic_glm", "mv-b17"), ("poisson_glm", "mv-c17"), ("negbin_glm", "mv-c17")] {
        let case = format!("p2/reg/ratio_ci_x_1e17/{kind}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": src, "sheet_id": "r", "kind": kind, "response_column": 0, "predictor_columns": [1] }),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
        }
    }
    create_xy_single(&mut s, "xy-sl17", &xs17, &[&y_bin]);
    let case_sl = "p2/reg/ratio_ci_x_1e17/simple_logistic";
    if let Some(sheet) =
        run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "xy-sl17", "sheet_id": "rsl", "kind": "simple_logistic" }), case_sl, report)
    {
        audit_result_sheet(&sheet, case_sl, AuditOpts::basic_hygiene(), report);
    }

    // F41: Passing-Bablok on exact linear y = 2x + 1 (no zero-width CI/band/false bias) & [-1e308, 0, 1e308].
    create_xy_single(&mut s, "xy-pb-ex", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[&[3.0, 5.0, 7.0, 9.0, 11.0, 13.0]]);
    let case_pbe = "p2/reg/passing_bablok_exact_linear";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "xy-pb-ex", "sheet_id": "rpbe", "kind": "passing_bablok" }),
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
        if let Some(ResultCell::Text(t)) = find_tab_cell(&sheet, "pb-parameters", "slope", "identity")
            && t.to_ascii_lowercase().contains("ci excludes")
        {
            report.push(ViolationKind::FalseSignificance, case_pbe, format!("exact-linear Passing-Bablok claimed `{t}`"));
        }
    }

    create_xy_single(&mut s, "xy-pb-big", &[-1e308, 0.0, 1e308], &[&[-1e308, 0.0, 1e308]]);
    let case_pbb = "p2/reg/passing_bablok_extreme_1e308";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "xy-pb-big", "sheet_id": "rpbb", "kind": "passing_bablok" }),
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

// ---------------------------------------------------------------------------
// 5. Multivariate / Categorical / Survival Gaps (F42–F45 + Review A #3/#7/#9/#11)
// ---------------------------------------------------------------------------

#[test]
fn pass2_multivariate_categorical_and_survival_gaps() {
    let mut report = Report::default();
    audit_p2_kmeans_kappa_mice_and_pcr(&mut report);
    audit_p2_survival_ties_cox_and_overlays(&mut report);
    report.finish("pass2_multivariate_categorical_and_survival_gaps");
}

fn audit_p2_kmeans_kappa_mice_and_pcr(report: &mut Report) {
    let mut s = new_session();
    // Review A #3: kmeans_anova on constant clusters [0.3;3] vs [1.0;3] (no F=3e32 / R^2=1).
    let v1: Vec<Option<f64>> = [0.3, 0.3, 0.3, 1.0, 1.0, 1.0].into_iter().map(Some).collect();
    let v2: Vec<Option<f64>> = [0.3, 0.3, 0.3, 1.0, 1.0, 1.0].into_iter().map(Some).collect();
    create_mv_sheet(&mut s, "mv-kmc", &[MvCol::Num("V1", &v1), MvCol::Num("V2", &v2)]);
    let case_km = "p2/multi/kmeans_anova_const_clusters";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-kmc", "sheet_id": "rkm", "kind": "kmeans", "k_means_k": 2, "emit_anova_tab": true }),
        case_km,
        report,
    ) {
        audit_result_sheet(&sheet, case_km, AuditOpts::constant_distinct_groups(), report);
        if let Some(f) = find_tab_cell(&sheet, "kmeans-anova", "v1", "f (descriptive)").and_then(ResultCell::as_f64)
            && f.abs() > 1e12
        {
            report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, case_km, format!("kmeans-anova fabricated F={f:.3e} on constant clusters"));
        }
    }

    // Review A #7: Cohen's Kappa [[1,0,0],[0,4,0],[0,0,1]] & I_6, Fleiss's Kappa [[1,4,1]; 3]: CI Unavailable/Empty.
    create_contingency_sheet(&mut s, "ct-k3", &[&[1.0, 0.0, 0.0], &[0.0, 4.0, 0.0], &[0.0, 0.0, 1.0]]);
    create_contingency_sheet(
        &mut s,
        "ct-i6",
        &[
            &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            &[0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        ],
    );
    create_contingency_sheet(&mut s, "ct-fl3", &[&[1.0, 4.0, 1.0], &[1.0, 4.0, 1.0], &[1.0, 4.0, 1.0]]);
    for (tag, src, kind) in [("cohen_141", "ct-k3", "cohen_kappa"), ("cohen_i6", "ct-i6", "cohen_kappa"), ("fleiss_141", "ct-fl3", "fleiss_kappa")] {
        let case = format!("p2/cat/{tag}");
        if let Some(sheet) = run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": src, "sheet_id": "rk", "kind": kind }), &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::agreement_perfect(), report);
            if let Some(ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi), .. }) =
                find_tab_cell(&sheet, "contingency-kappa", "kappa", "ci")
            {
                report.push(ViolationKind::InferentialZeroWidthCi, &case, format!("degenerate kappa emitted finite CI [{lo}, {hi}]"));
            }
        }
    }

    // F43: MICE at 1e-170 preserves non-zero Pooled SE.
    let sc = 1e-170;
    let mx: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].into_iter().map(|v| Some(v * sc)).collect();
    let my: Vec<Option<f64>> =
        [Some(2.1 * sc), Some(4.3 * sc), None, Some(8.2 * sc), Some(9.8 * sc), None, Some(14.1 * sc), Some(15.9 * sc)].to_vec();
    create_mv_sheet(&mut s, "mv-mice", &[MvCol::Num("X", &mx), MvCol::Num("Y", &my)]);
    let case_mi = "p2/multi/mice_1e-170";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({
            "source_sheet_id": "mv-mice", "sheet_id": "rmi", "kind": "mice",
            "imputations_m": 5, "max_iters": 5, "seed": 42, "response_column": 1, "predictor_columns": [0]
        }),
        case_mi,
        report,
    ) {
        audit_result_sheet(&sheet, case_mi, AuditOpts::basic_hygiene(), report);
        if let Some(se) = find_tab_cell(&sheet, "mi-pooled-means", "y", "pooled se").and_then(ResultCell::as_f64)
            && se == 0.0
        {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_mi, "MICE Pooled SE underflowed to 0.0 at 1e-170");
        }
    }

    // F44: PCR at X ~ 1e165 (Y ~ 1) and Y ~ 1e-165 (X ~ 1) preserve non-zero representable SE (~1e-165).
    let x1_u = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let x2_u = [2.0, 1.0, 4.0, 3.0, 6.0, 5.0, 8.0, 7.0];
    let y_u = [1.5, 3.1, 4.2, 6.0, 7.1, 8.9, 10.2, 12.1];
    for &(tag, sx, sy) in &[("x_1e165", 1e165, 1.0), ("y_1e-165", 1.0, 1e-165)] {
        let px1: Vec<Option<f64>> = x1_u.iter().map(|v| Some(v * sx)).collect();
        let px2: Vec<Option<f64>> = x2_u.iter().map(|v| Some(v * sx)).collect();
        let py: Vec<Option<f64>> = y_u.iter().map(|v| Some(v * sy)).collect();
        let mut sp = new_session();
        create_mv_sheet(&mut sp, "mv-pcr", &[MvCol::Num("Y", &py), MvCol::Num("X1", &px1), MvCol::Num("X2", &px2)]);
        let case_pcr = format!("p2/multi/pcr_{tag}");
        if let Some(sheet) = run_allow_failed(
            &mut sp,
            "stats.run",
            json!({
                "source_sheet_id": "mv-pcr", "sheet_id": "rpcr", "kind": "pcr",
                "pcr_outcome_column": 0, "selected_data_sets": [1, 2], "parallel_analysis_seed": 42
            }),
            &case_pcr,
            report,
        ) {
            audit_result_sheet(&sheet, &case_pcr, AuditOpts::basic_hygiene(), report);
            if let Some(se) = find_tab_cell(&sheet, "pcr-predictors", "x1", "se").and_then(ResultCell::as_f64)
                && se == 0.0
            {
                report.push(ViolationKind::ScaleEquivarianceFailure, &case_pcr, format!("PCR predictor SE underflowed to 0.0 ({tag})"));
            }
        }
    }
}

fn audit_p2_survival_ties_cox_and_overlays(report: &mut Report) {
    let mut s = new_session();
    // F42: Log-rank, Gray's, and Cox PH on 1-ULP tied times (0.3 vs 0.1+0.2): NO P < 0.5!
    let t_a = 0.3_f64;
    let t_b = 0.1_f64 + 0.2_f64;
    create_survival_sheet(
        &mut s,
        "sv-ulp",
        &[t_a, t_a, t_a, t_a, t_b, t_b, t_b, t_b],
        &[
            &[Some(1.0), Some(1.0), Some(1.0), Some(1.0), None, None, None, None],
            &[None, None, None, None, Some(1.0), Some(1.0), Some(1.0), Some(1.0)],
        ],
    );
    for (tag, kind) in [("km_logrank", "kaplan_meier"), ("competing_risks_gray", "competing_risks")] {
        let case = format!("p2/surv/1ulp_tied_times/{tag}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "sv-ulp", "sheet_id": "r", "kind": kind }), &case, report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
        }
    }
    let t_mv: Vec<Option<f64>> = [t_a, t_a, t_a, t_a, t_b, t_b, t_b, t_b].into_iter().map(Some).collect();
    let e_mv: Vec<Option<f64>> = [1.0; 8].into_iter().map(Some).collect();
    let g_mv: Vec<Option<f64>> = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0].into_iter().map(Some).collect();
    create_mv_sheet(&mut s, "mv-cox-ulp", &[MvCol::Num("T", &t_mv), MvCol::Num("E", &e_mv), MvCol::Num("G", &g_mv)]);
    let case_cu = "p2/surv/1ulp_tied_times/cox_ph";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({ "source_sheet_id": "mv-cox-ulp", "sheet_id": "rcu", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2] }),
        case_cu,
        report,
    ) {
        audit_result_sheet(&sheet, case_cu, AuditOpts::constant_null(), report);
    }

    // Cox ProfileLikelihood at x ~ 1e17 (no [1.0, 1.0]) & x ~ 1e13 (genuine finite CI preserved).
    // Non-monotonic covariate order avoids complete partial-likelihood separation.
    let ts: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0].into_iter().map(Some).collect();
    let ev: Vec<Option<f64>> = [1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0].into_iter().map(Some).collect();
    let x_raw = [1.0, 4.0, 2.0, 7.0, 3.0, 9.0, 5.0, 10.0, 6.0, 8.0];
    let x17: Vec<Option<f64>> = x_raw.iter().map(|&v| Some(v * 1e17)).collect();
    let x13: Vec<Option<f64>> = x_raw.iter().map(|&v| Some(v * 1e13)).collect();
    create_mv_sheet(&mut s, "mv-c17", &[MvCol::Num("T", &ts), MvCol::Num("E", &ev), MvCol::Num("X", &x17)]);
    create_mv_sheet(&mut s, "mv-c13", &[MvCol::Num("T", &ts), MvCol::Num("E", &ev), MvCol::Num("X", &x13)]);
    let case_c17 = "p2/surv/cox_profile_ci_x_1e17";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({
            "source_sheet_id": "mv-c17", "sheet_id": "rc17", "kind": "cox_ph",
            "time_column": 0, "status_column": 1, "predictor_columns": [2], "ci_method": "profile_likelihood"
        }),
        case_c17,
        report,
    ) {
        audit_result_sheet(&sheet, case_c17, AuditOpts::basic_hygiene(), report);
    }
    let case_c13 = "p2/surv/cox_profile_ci_x_1e13_preserved";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "stats.run",
        json!({
            "source_sheet_id": "mv-c13", "sheet_id": "rc13", "kind": "cox_ph",
            "time_column": 0, "status_column": 1, "predictor_columns": [2], "ci_method": "profile_likelihood"
        }),
        case_c13,
        report,
    ) {
        audit_result_sheet(&sheet, case_c13, AuditOpts::basic_hygiene(), report);
        if !matches!(
            find_tab_cell(&sheet, "cox-beta-cis", "x", "95% ci (hr)"),
            Some(ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_), .. })
        ) {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_c13, "Cox ProfileLikelihood HR CI at x~1e13 was falsely dropped");
        }
    }

    // F45: Cox Efron & Breslow on all-tied t = [5; 100]: no finite HR CI, converged == 0 or Failed.
    let t100 = vec![Some(5.0); 100];
    let e100 = vec![Some(1.0); 100];
    let x100: Vec<Option<f64>> = (0..100).map(|i| Some((i % 7) as f64)).collect();
    create_mv_sheet(&mut s, "mv-t100", &[MvCol::Num("T", &t100), MvCol::Num("E", &e100), MvCol::Num("X", &x100)]);
    for tie in ["efron", "breslow"] {
        let case = format!("p2/surv/cox_all_tied_100/{tie}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "stats.run",
            json!({
                "source_sheet_id": "mv-t100", "sheet_id": "rt", "kind": "cox_ph",
                "time_column": 0, "status_column": 1, "predictor_columns": [2], "tie_method": tie
            }),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if sheet.is_computed_up_to_date() && sheet.lookup_scalar("Converged", None) == Some(1.0) {
                report.push(ViolationKind::DegenerateSparseOrRankFailure, &case, format!("Cox {tie} claimed Converged=1 on all-tied t=[5;100]"));
            }
            if matches!(
                find_tab_cell(&sheet, "cox-beta-cis", "x", "95% ci (hr)"),
                Some(ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_), .. })
            ) {
                report.push(ViolationKind::InferentialZeroWidthCi, &case, format!("Cox {tie} emitted finite HR CI on all-tied t=[5;100]"));
            }
        }
    }

    // All-censored KM & CIF fitted_curves overlays must have ci_lower == None && ci_upper == None.
    create_survival_sheet(&mut s, "sv-ac", &[1.0, 2.0, 3.0, 4.0], &[&[Some(0.0), Some(0.0), Some(0.0), Some(0.0)]]);
    for kind in ["kaplan_meier", "competing_risks"] {
        let case = format!("p2/surv/all_censored_overlay_ci/{kind}");
        if let Some(sheet) =
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "sv-ac", "sheet_id": "rac", "kind": kind }), &case, report)
        {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            for fc in &sheet.fitted_curves {
                if fc.points.iter().any(|pt| pt.ci_lower.is_some() || pt.ci_upper.is_some()) {
                    report.push(ViolationKind::InferentialZeroWidthCi, &case, format!("all-censored {kind} emitted zero-width overlay CI"));
                    break;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 6. Transform, Chart, and Methods Report Gaps (F46–F53 + Review B #2/#8)
// ---------------------------------------------------------------------------

#[test]
fn pass2_transform_chart_and_methods_report_gaps() {
    let mut report = Report::default();
    audit_p2_transforms(&mut report);
    audit_p2_charts_and_methods_report(&mut report);
    report.finish("pass2_transform_chart_and_methods_report_gaps");
}

fn audit_p2_transforms(report: &mut Report) {
    // Review B #2 & #8: UserExpression even-order poles, tiny-scale pole, edge asymptote, piecewise turning point.
    let ctx = TransformContext::default();
    let expr_cases: &[(&str, &str, f64, f64, ErrorPropagationMode)] = &[
        ("even_pole_0.03_delta", "1/(Y-0.03)^2", 0.0, 1.0, ErrorPropagationMode::FirstOrderDeltaMethod),
        ("even_pole_0.03_endpt", "1/(Y-0.03)^2", 0.0, 1.0, ErrorPropagationMode::ReplicateEndpoints),
        ("even_pole_0.35_delta", "1/(Y-0.35)^2", 0.0, 1.0, ErrorPropagationMode::FirstOrderDeltaMethod),
        ("even_pole_0.35_endpt", "1/(Y-0.35)^2", 0.0, 1.0, ErrorPropagationMode::ReplicateEndpoints),
        ("tiny_pole_1_over_y", "1/Y", 1e-18, 2e-18, ErrorPropagationMode::FirstOrderDeltaMethod),
        ("edge_asymptote_inv_sqrt", "1/sqrt(Y)", 1.0, 1.0, ErrorPropagationMode::FirstOrderDeltaMethod),
        ("piecewise_tp_y2", "if(Y>=0, Y^2, nan)", 1e-16, 1.0, ErrorPropagationMode::FirstOrderDeltaMethod),
    ];
    for &(tag, expr, mean, sd, ep_mode) in expr_cases {
        let mut s = new_session();
        let row = [Some(mean), Some(sd), Some(5.0)];
        create_xy_subcols(&mut s, "xy", "mean_sd_n", None, &[1.0], &[&[&row]]);
        let src = s.document().data_sheet(&SheetId::new("xy")).unwrap().clone();
        let op = MathTransformOp::UserExpression(expr.to_owned());
        let case = format!("p2/xfer/user_expr/{tag}");
        if let Ok(out) = execute_math_op(&src, &op, ep_mode, &ctx)
            && let TableArchetype::Xy(xy) = &out.data_sheet.archetype
            && let Some(sub) = xy.data_sets.first().and_then(|ds| ds.cells.first())
        {
            let spread = sub.get(1).and_then(Cell::active_number);
            if let Some(sp) = spread {
                report.push(
                    ViolationKind::ImpossibleTransformErrorBar,
                    &case,
                    format!("UserExpression(`{expr}`) emitted finite spread={sp:.4e} across pole/asymptote/turning-point"),
                );
            }
        }
    }

    // F46: PerSubject AUC on constant curves must NOT emit zero-width CI.
    let mut s = new_session();
    let r = [Some(5.0), Some(5.0), Some(5.0)];
    create_xy_subcols(&mut s, "xy-auc", "raw_replicates", Some(3), &[0.0, 1.0, 2.0], &[&[&r, &r, &r]]);
    let case_auc = "p2/xfer/auc_per_subject_constant";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "transform.run",
        json!({ "source_sheet_id": "xy-auc", "sheet_id": "rauc", "kind": "auc", "replicate_mode": "per_subject" }),
        case_auc,
        report,
    ) {
        audit_result_sheet(&sheet, case_auc, AuditOpts { is_curve_auc: true, ..AuditOpts::basic_hygiene() }, report);
    }

    // F47: AsymmetricEndpoints on SD = 0 must blank degenerate zero-width asymmetric CI.
    let r0 = [Some(10.0), Some(0.0), Some(5.0)];
    create_xy_subcols(&mut s, "xy-ae", "mean_sd_n", None, &[1.0], &[&[&r0]]);
    let case_ae = "p2/xfer/math_asymmetric_endpoints_sd0";
    if let Some(sheet) = run_allow_failed(
        &mut s,
        "transform.run",
        json!({ "source_sheet_id": "xy-ae", "sheet_id": "rae", "kind": "math", "y_transform": "ln", "error_propagation": "asymmetric_endpoints" }),
        case_ae,
        report,
    ) {
        audit_result_sheet(&sheet, case_ae, AuditOpts::basic_hygiene(), report);
        if let Some(ad) = &sheet.analyzable_data
            && let TableArchetype::Xy(xy) = &ad.archetype
            && let Some(sub) = xy.data_sets.first().and_then(|ds| ds.cells.first())
            && (sub.get(1).and_then(Cell::active_number).is_some() || sub.get(2).and_then(Cell::active_number).is_some())
        {
            report.push(ViolationKind::ImpossibleTransformErrorBar, case_ae, format!("AsymmetricEndpoints kept zero-width CI on SD=0: {sub:?}"));
        }
    }

    // F48: FitSplineLowess inverse on constant Y = 5 must emit Empty unknown X (not X = x_0).
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "xy-inv", "kind": "xy", "cols": 1, "rows": 5 }));
    ok_cmd(
        &mut s,
        "table.setXCells",
        json!({ "sheet_id": "xy-inv", "edits": [
        { "row": 0, "value": 1.0 }, { "row": 1, "value": 2.0 }, { "row": 2, "value": 3.0 }, { "row": 3, "value": 4.0 }
    ] }),
    );
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({ "sheet_id": "xy-inv", "edits": [
        { "row": 0, "col": 0, "subcol": 0, "value": 5.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 5.0 },
        { "row": 2, "col": 0, "subcol": 0, "value": 5.0 }, { "row": 3, "col": 0, "subcol": 0, "value": 5.0 },
        { "row": 4, "col": 0, "subcol": 0, "value": 5.0 },
    ] }),
    );
    for kind in ["spline", "lowess"] {
        let case = format!("p2/xfer/inverse_const_y5/{kind}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "transform.run",
            json!({ "source_sheet_id": "xy-inv", "sheet_id": "rinv", "kind": kind, "interpolate_unknowns": true }),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            if let Some(tab) = sheet.tabs.iter().find(|t| t.id.contains("interpolat"))
                && let Some(x_col) = tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("interpolated x"))
                && tab.rows.iter().any(|r| r.get(x_col).and_then(ResultCell::as_f64).is_some())
            {
                report.push(ViolationKind::DegenerateSparseOrRankFailure, &case, format!("{kind} inverted constant Y=5 to arbitrary finite X"));
            }
        }
    }
}

fn audit_p2_charts_and_methods_report(report: &mut Report) {
    let mut s = new_session();
    // F49: Linear auto-ranging on 1e12 + {0, 1, 2} (non-zero-anchored XY / aligned dot) must visibly render error bars.
    let off_row = [Some(1e12), Some(1e12 + 1.0), Some(1e12 + 2.0)];
    create_xy_subcols(&mut s, "xy-off", "raw_replicates", Some(3), &[1.0], &[&[&off_row]]);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-off", "data_sheet_id": "xy-off", "kind": "xy" }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g-off", "all_series": true, "y_error_bars": { "metric": "sd" } }));
    let case_off = "p2/chart/auto_range_1e12_visible_error_bars";
    if let Some((svg, _)) = export_svg_and_preflight(&mut s, "g-off", case_off, report) {
        let span = extract_error_bar_group(&svg).map(|g| {
            let ys = extract_svg_y_coords(g);
            if ys.len() < 2 { 0.0 } else { ys.iter().copied().fold(f64::NEG_INFINITY, f64::max) - ys.iter().copied().fold(f64::INFINITY, f64::min) }
        });
        if span.is_none_or(|sp| sp < 1.0) {
            report.push(ViolationKind::ImpossibleChartErrorBar, case_off, format!("1e12+{{0,1,2}} error bars collapsed in SVG (span={span:?})"));
        }
    }

    // F50: Unclipped Violin & Raincloud on [10; 5] emit `degenerate_constant_kde` warning.
    create_column_nums(&mut s, "c-k10", "unpaired", &[&[10.0; 5]]);
    for (gid, opt_id) in [("g-vio", "col.violin"), ("g-rc", "col.raincloud")] {
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": "c-k10", "kind": "column", "option_id": opt_id }));
        let case = format!("p2/chart/constant_kde/{opt_id}");
        if let Some((_svg, warnings)) = export_svg_and_preflight(&mut s, gid, &case, report)
            && !warnings.iter().any(|w| w.to_ascii_lowercase().contains("degenerate_constant_kde"))
        {
            report.push(
                ViolationKind::ImpossibleChartErrorBar,
                &case,
                format!("{opt_id} on [10;5] missing `degenerate_constant_kde` warning (warnings={warnings:?})"),
            );
        }
    }

    // F51: EstimationPlot on constant [5;3] vs [8,9,10] (valid finite SVG, no crash) & 1e-165 / 1e160.
    for (tag, a, b) in [
        ("const_vs_vary", [5.0, 5.0, 5.0], [8.0, 9.0, 10.0]),
        ("tiny_1e-165", [1.0e-165, 2.0e-165, 3.0e-165], [5.0e-165, 6.0e-165, 7.0e-165]),
        ("huge_1e160", [1.0e160, 2.0e160, 3.0e160], [5.0e160, 6.0e160, 7.0e160]),
    ] {
        let mut se = new_session();
        create_column_nums(&mut se, "c", "unpaired", &[&a, &b]);
        ok_cmd(&mut se, "graph.create", json!({ "sheet_id": "ge", "data_sheet_id": "c" }));
        ok_cmd(
            &mut se,
            "graph.setKind",
            json!({ "sheet_id": "ge", "option_id": "diag.estimation_plot", "kind": { "Diagnostic": "EstimationPlot" } }),
        );
        let _ = export_svg_and_preflight(&mut se, "ge", &format!("p2/chart/estimation_plot/{tag}"), report);
    }

    // F52: ParameterCorrelationHeatmap on 1-col n=1 & constant: emits empty_correlation_heatmap & NO "1.00".
    for (tag, vals) in [("n1", vec![5.0]), ("const", vec![5.0; 4])] {
        let mut sp = new_session();
        create_column_nums(&mut sp, "c", "unpaired", &[&vals]);
        ok_cmd(&mut sp, "graph.create", json!({ "sheet_id": "gp", "data_sheet_id": "c", "kind": "param_corr_heatmap" }));
        let case = format!("p2/chart/param_corr_heatmap_1col/{tag}");
        if let Some((svg, warnings)) = export_svg_and_preflight(&mut sp, "gp", &case, report) {
            if !warnings.iter().any(|w| w.to_ascii_lowercase().contains("empty_correlation_heatmap")) {
                report.push(
                    ViolationKind::ImpossibleChartErrorBar,
                    &case,
                    format!("1-col {tag} heatmap missing `empty_correlation_heatmap` warning (warnings={warnings:?})"),
                );
            }
            if svg.contains(">1.00<") {
                report.push(ViolationKind::FalsePerfectFit, &case, "1-col degenerate heatmap fabricated `1.00` correlation cell");
            }
        }
    }

    // F53: MethodsReport (`result.generateReport`) on constant-Y 4PL must NOT claim Wald CIs were computed or contain "inf (".
    create_xy_single(&mut s, "xy-4pl", &[0.01, 0.1, 1.0, 10.0, 100.0, 1000.0], &[&[5.0; 6]]);
    for prof in [false, true] {
        let rid = format!("r4pl-{prof}");
        let case = format!("p2/methods_report/const_4pl_profile_{prof}");
        if let Some(sheet) = run_allow_failed(
            &mut s,
            "fit.run",
            json!({
                "source_sheet_id": "xy-4pl", "sheet_id": rid, "kind": "nonlinear",
                "equation_id": "log_agonist_vs_response_4pl", "profile_likelihood_ci": prof
            }),
            &case,
            report,
        ) && sheet.is_computed_up_to_date()
        {
            for scope in ["full_report", "methods"] {
                let res = ok_cmd(&mut s, "result.generateReport", json!({ "result_sheet_id": rid, "format": "markdown", "scope": scope }));
                let text =
                    res.payload.get("content").and_then(Value::as_str).or_else(|| res.payload.get("report").and_then(Value::as_str)).unwrap_or("");
                let low = text.to_ascii_lowercase();
                if low.contains("inf (") {
                    report.push(ViolationKind::ZeroSeInfiniteStatOrZeroP, &case, format!("methods report ({scope}) contained literal `inf (`"));
                }
                if !prof && low.contains("symmetric asymptotic") && low.contains("were computed from the jacobian") {
                    report.push(
                        ViolationKind::CoherenceViolation,
                        &case,
                        format!("methods report ({scope}) falsely claimed Wald CIs were computed on constant-Y 4PL"),
                    );
                }
                if prof && low.contains("venzon") && low.contains("were computed") && !low.contains("omitted") {
                    report.push(
                        ViolationKind::CoherenceViolation,
                        &case,
                        format!("methods report ({scope}) falsely claimed Venzon-Moolgavkar CIs were computed on constant-Y 4PL"),
                    );
                }
            }
        }
    }
}
