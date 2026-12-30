#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Extreme-scale multivariate, categorical, survival, math-transform, chart/SVG, and methods-report
//! degenerate-data guards (`F42`–`F60` and Pass-3 surgical closure invariants).
//!
//! All tests drive CurveBook through public `Session::execute` JSON commands (plus portable
//! `execute_math_op` for `UserExpression` error-bar propagation) and assert non-empty sheets,
//! expected tab cells, and real SVG/warning outcomes (zero silent no-ops).

use curvebook_transform::{MathTransformOp, TransformContext, execute_math_op};

use super::empty_sparse_and_error_bars::{export_svg_and_preflight, extract_error_bar_group, extract_svg_y_coords};
use super::{
    AuditOpts, MvCol, Report, ViolationKind, audit_result_sheet, create_column_nums, create_contingency_sheet, create_mv_sheet, create_pow_sheet,
    create_survival_sheet, create_xy_single, create_xy_subcols, find_tab_cell, new_session, require_tab_cell, run_allow_failed,
};
use crate::prelude::*;

fn require_sheet(opt: Option<ResultSheet>, case: &str, report: &mut Report) -> Option<ResultSheet> {
    if opt.is_none() {
        report.push(ViolationKind::UnexpectedCommandError, case, "command returned None instead of an UpToDate/Failed ResultSheet");
    }
    opt
}

// ---------------------------------------------------------------------------
// 1. Multivariate, Categorical & Survival Edge Cases
// ---------------------------------------------------------------------------

#[test]
fn multivariate_categorical_and_survival_edges() {
    let mut report = Report::default();
    audit_kmeans_consensus_kappa_mice_and_pcr(&mut report);
    audit_survival_ties_cox_and_overlays(&mut report);
    report.finish("multivariate_categorical_and_survival_edges");
}

fn audit_kmeans_consensus_kappa_mice_and_pcr(report: &mut Report) {
    let mut s = new_session();
    // Constant clusters [0.3;3] vs [1.0;3] (no F=3e32 / R^2=1).
    let v1: Vec<Option<f64>> = [0.3, 0.3, 0.3, 1.0, 1.0, 1.0].into_iter().map(Some).collect();
    let v2: Vec<Option<f64>> = [0.3, 0.3, 0.3, 1.0, 1.0, 1.0].into_iter().map(Some).collect();
    create_mv_sheet(&mut s, "mv-kmc", &[MvCol::Num("V1", &v1), MvCol::Num("V2", &v2)]);
    let case_km = "chart_multi/kmeans_anova_const_clusters";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv-kmc", "sheet_id": "rkm", "kind": "kmeans", "k_means_k": 2, "emit_anova_tab": true }),
            case_km,
            report,
        ),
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

    // Pass-3 Blind F59: Consensus optimal-k & Gap statistic at 1e-305 and 1e200 match 1.0 optimal_k with positive Gap/SE.
    let c1_raw = [0.0, 0.1, -0.1, 0.05, -0.05, 10.0, 10.1, 9.9, 10.05, 9.95];
    let c2_raw = [0.0, -0.1, 0.1, 0.05, -0.05, 10.0, 9.9, 10.1, 10.05, 9.95];
    let run_cons = |sc: f64, case: &str, rpt: &mut Report| -> Option<ResultSheet> {
        let mut sk = new_session();
        let a: Vec<Option<f64>> = c1_raw.iter().map(|v| Some(v * sc)).collect();
        let b: Vec<Option<f64>> = c2_raw.iter().map(|v| Some(v * sc)).collect();
        create_mv_sheet(&mut sk, "mv-cons", &[MvCol::Num("X1", &a), MvCol::Num("X2", &b)]);
        require_sheet(
            run_allow_failed(
                &mut sk,
                "stats.run",
                json!({ "source_sheet_id": "mv-cons", "sheet_id": "rc", "kind": "kmeans", "k_means_k": 2, "k_sweep_max": 4, "consensus_optimal_k": true }),
                case,
                rpt,
            ),
            case,
            rpt,
        )
    };
    let base_cons = run_cons(1.0, "chart_multi/consensus_gap/base", report);
    let base_opt_k = base_cons.as_ref().and_then(|b| b.lookup_scalar("Consensus optimal k", None));
    for &(lbl, sc) in &[("1e-305", 1e-305), ("1e200", 1e200)] {
        let case = format!("chart_multi/consensus_gap/{lbl}");
        if let Some(sheet) = run_cons(sc, &case, report) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            let opt_k = sheet.lookup_scalar("Consensus optimal k", None);
            if base_opt_k.is_some() && opt_k != base_opt_k {
                report.push(
                    ViolationKind::ScaleEquivarianceFailure,
                    &case,
                    format!("consensus optimal_k drifted: base={base_opt_k:?}, scaled={opt_k:?}"),
                );
            }
            let gap2 = require_tab_cell(&sheet, "gap-statistic", "k = 2", "gap(k)", &case, report).and_then(ResultCell::as_f64);
            let se2 = require_tab_cell(&sheet, "gap-statistic", "k = 2", "se(sim)", &case, report).and_then(ResultCell::as_f64);
            if gap2.is_none_or(|v| !v.is_finite() || v <= 0.0) || se2.is_none_or(|v| !v.is_finite() || v <= 0.0) {
                report.push(
                    ViolationKind::ScaleEquivarianceFailure,
                    &case,
                    format!("gap-statistic collapsed at {lbl}: gap={gap2:?}, se_sim={se2:?}"),
                );
            }
        }
    }

    // Cohen's Kappa [[1,0,0],[0,4,0],[0,0,1]] & I_6, Fleiss's Kappa [[1,4,1]; 3]: CI Unavailable/Empty.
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
        let case = format!("chart_multi/kappa/{tag}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": src, "sheet_id": "rk", "kind": kind }), &case, report),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::agreement_perfect(), report);
            if let Some(ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi), .. }) =
                require_tab_cell(&sheet, "contingency-kappa", "kappa", "ci", &case, report)
            {
                report.push(ViolationKind::InferentialZeroWidthCi, &case, format!("degenerate kappa emitted finite CI [{lo}, {hi}]"));
            }
        }
    }

    // MICE at 1e-170 AND Pass-3 Review #8 opposite extreme scales Y ~ 1e160, X ~ 1e-150.
    for &(tag, sx, sy) in &[("1e-170", 1e-170, 1e-170), ("y1e160_x1e-150", 1e-150, 1e160)] {
        let mut sm = new_session();
        let mx: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].into_iter().map(|v| Some(v * sx)).collect();
        let my: Vec<Option<f64>> =
            [Some(2.1 * sy), Some(4.3 * sy), None, Some(8.2 * sy), Some(9.8 * sy), None, Some(14.1 * sy), Some(15.9 * sy)].to_vec();
        create_mv_sheet(&mut sm, "mv-mice", &[MvCol::Num("X", &mx), MvCol::Num("Y", &my)]);
        let case_mi = format!("chart_multi/mice/{tag}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut sm,
                "stats.run",
                json!({
                    "source_sheet_id": "mv-mice", "sheet_id": "rmi", "kind": "mice",
                    "imputations_m": 5, "max_iters": 5, "seed": 42, "response_column": 1, "predictor_columns": [0]
                }),
                &case_mi,
                report,
            ),
            &case_mi,
            report,
        ) {
            audit_result_sheet(&sheet, &case_mi, AuditOpts::basic_hygiene(), report);
            let se = require_tab_cell(&sheet, "mi-pooled-means", "y", "pooled se", &case_mi, report).and_then(ResultCell::as_f64);
            if se.is_none_or(|v| v <= 0.0 || !v.is_finite()) {
                report.push(ViolationKind::ScaleEquivarianceFailure, &case_mi, format!("MICE Pooled SE collapsed/overflowed ({tag}): {se:?}"));
            }
        }
    }

    // F44: PCR at X ~ 1e165 (Y ~ 1) and Y ~ 1e-165 (X ~ 1).
    let x1_u = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    let x2_u = [2.0, 1.0, 4.0, 3.0, 6.0, 5.0, 8.0, 7.0];
    let y_u = [1.5, 3.1, 4.2, 6.0, 7.1, 8.9, 10.2, 12.1];
    for &(tag, sx, sy) in &[("x_1e165", 1e165, 1.0), ("y_1e-165", 1.0, 1e-165)] {
        let px1: Vec<Option<f64>> = x1_u.iter().map(|v| Some(v * sx)).collect();
        let px2: Vec<Option<f64>> = x2_u.iter().map(|v| Some(v * sx)).collect();
        let py: Vec<Option<f64>> = y_u.iter().map(|v| Some(v * sy)).collect();
        let mut sp = new_session();
        create_mv_sheet(&mut sp, "mv-pcr", &[MvCol::Num("Y", &py), MvCol::Num("X1", &px1), MvCol::Num("X2", &px2)]);
        let case_pcr = format!("chart_multi/pcr/{tag}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut sp,
                "stats.run",
                json!({
                    "source_sheet_id": "mv-pcr", "sheet_id": "rpcr", "kind": "pcr",
                    "pcr_outcome_column": 0, "selected_data_sets": [1, 2], "parallel_analysis_seed": 42
                }),
                &case_pcr,
                report,
            ),
            &case_pcr,
            report,
        ) {
            audit_result_sheet(&sheet, &case_pcr, AuditOpts::basic_hygiene(), report);
            let se = require_tab_cell(&sheet, "pcr-predictors", "x1", "se", &case_pcr, report).and_then(ResultCell::as_f64);
            if se.is_none_or(|v| v <= 0.0 || !v.is_finite()) {
                report.push(ViolationKind::ScaleEquivarianceFailure, &case_pcr, format!("PCR predictor SE underflowed ({tag}): {se:?}"));
            }
        }
    }

    // Pass-3 Blind F55: PCR collinear zero-signal X1=[1..6], X2=0.3*X1, Y=[5,-1,-4,-4,-1,5] with SelectAll.
    let cx1: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0].into_iter().map(Some).collect();
    let cx2: Vec<Option<f64>> = [0.3, 0.6, 0.9, 1.2, 1.5, 1.8].into_iter().map(Some).collect();
    let cy: Vec<Option<f64>> = [5.0, -1.0, -4.0, -4.0, -1.0, 5.0].into_iter().map(Some).collect();
    let mut spc = new_session();
    create_mv_sheet(&mut spc, "mv-pcr-col", &[MvCol::Num("Y", &cy), MvCol::Num("X1", &cx1), MvCol::Num("X2", &cx2)]);
    let case_pc = "chart_multi/pcr/collinear_zero_signal_select_all";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut spc,
            "stats.run",
            json!({
                "source_sheet_id": "mv-pcr-col", "sheet_id": "rpcc", "kind": "pcr",
                "pcr_outcome_column": 0, "selected_data_sets": [1, 2], "retention_rule": "select_all", "parallel_analysis_seed": 42
            }),
            case_pc,
            report,
        ),
        case_pc,
        report,
    ) {
        audit_result_sheet(&sheet, case_pc, AuditOpts::constant_null(), report);
        let r2 = sheet.lookup_scalar("PCR R squared", None).or_else(|| sheet.lookup_scalar("R squared", None));
        if r2.is_none_or(|v| v > 1e-10) {
            report.push(ViolationKind::FalsePerfectFit, case_pc, format!("collinear zero-signal PCR leaked SVD dust into R2={r2:?}"));
        }
        if let Some(b1) = require_tab_cell(&sheet, "pcr-predictors", "x1", "estimate", case_pc, report).and_then(ResultCell::as_f64)
            && b1.abs() > 1e-6
        {
            report.push(ViolationKind::FalseSignificance, case_pc, format!("collinear zero-signal PCR fabricated slope={b1:.3e}"));
        }
    }
}

fn audit_survival_ties_cox_and_overlays(report: &mut Report) {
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
        let case = format!("chart_multi/surv_1ulp_ties/{tag}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "sv-ulp", "sheet_id": "r", "kind": kind }), &case, report),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::constant_null(), report);
        }
    }
    let t_mv: Vec<Option<f64>> = [t_a, t_a, t_a, t_a, t_b, t_b, t_b, t_b].into_iter().map(Some).collect();
    let e_mv: Vec<Option<f64>> = [1.0; 8].into_iter().map(Some).collect();
    let g_mv: Vec<Option<f64>> = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0].into_iter().map(Some).collect();
    create_mv_sheet(&mut s, "mv-cox-ulp", &[MvCol::Num("T", &t_mv), MvCol::Num("E", &e_mv), MvCol::Num("G", &g_mv)]);
    let case_cu = "chart_multi/surv_1ulp_ties/cox_ph";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "mv-cox-ulp", "sheet_id": "rcu", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2] }),
            case_cu,
            report,
        ),
        case_cu,
        report,
    ) {
        audit_result_sheet(&sheet, case_cu, AuditOpts::constant_null(), report);
    }

    // Cox ProfileLikelihood at x ~ 1e17 (no [1.0, 1.0]) & x ~ 1e13 (genuine finite CI preserved).
    let ts: Vec<Option<f64>> = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0].into_iter().map(Some).collect();
    let ev: Vec<Option<f64>> = [1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0].into_iter().map(Some).collect();
    let x_raw = [1.0, 4.0, 2.0, 7.0, 3.0, 9.0, 5.0, 10.0, 6.0, 8.0];
    let x17: Vec<Option<f64>> = x_raw.iter().map(|&v| Some(v * 1e17)).collect();
    let x13: Vec<Option<f64>> = x_raw.iter().map(|&v| Some(v * 1e13)).collect();
    create_mv_sheet(&mut s, "mv-c17", &[MvCol::Num("T", &ts), MvCol::Num("E", &ev), MvCol::Num("X", &x17)]);
    create_mv_sheet(&mut s, "mv-c13", &[MvCol::Num("T", &ts), MvCol::Num("E", &ev), MvCol::Num("X", &x13)]);
    let case_c17 = "chart_multi/surv/cox_profile_ci_x_1e17";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({
                "source_sheet_id": "mv-c17", "sheet_id": "rc17", "kind": "cox_ph",
                "time_column": 0, "status_column": 1, "predictor_columns": [2], "ci_method": "profile_likelihood"
            }),
            case_c17,
            report,
        ),
        case_c17,
        report,
    ) {
        audit_result_sheet(&sheet, case_c17, AuditOpts::basic_hygiene(), report);
    }
    let case_c13 = "chart_multi/surv/cox_profile_ci_x_1e13_preserved";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "stats.run",
            json!({
                "source_sheet_id": "mv-c13", "sheet_id": "rc13", "kind": "cox_ph",
                "time_column": 0, "status_column": 1, "predictor_columns": [2], "ci_method": "profile_likelihood"
            }),
            case_c13,
            report,
        ),
        case_c13,
        report,
    ) {
        audit_result_sheet(&sheet, case_c13, AuditOpts::basic_hygiene(), report);
        if !matches!(
            require_tab_cell(&sheet, "cox-beta-cis", "x", "95% ci (hr)", case_c13, report),
            Some(ResultCell::ConfidenceInterval { lower: CiBound::Finite(_), upper: CiBound::Finite(_), .. })
        ) {
            report.push(ViolationKind::ScaleEquivarianceFailure, case_c13, "Cox ProfileLikelihood HR CI at x~1e13 was falsely dropped");
        }
    }

    // F45: Cox Efron & Breslow on all-tied t = [5; 100]: converged == 0 or Failed, no finite HR CI.
    let t100 = vec![Some(5.0); 100];
    let e100 = vec![Some(1.0); 100];
    let x100: Vec<Option<f64>> = (0..100).map(|i| Some((i % 7) as f64)).collect();
    create_mv_sheet(&mut s, "mv-t100", &[MvCol::Num("T", &t100), MvCol::Num("E", &e100), MvCol::Num("X", &x100)]);
    for tie in ["efron", "breslow"] {
        let case = format!("chart_multi/surv/cox_all_tied_100/{tie}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut s,
                "stats.run",
                json!({
                    "source_sheet_id": "mv-t100", "sheet_id": "rt", "kind": "cox_ph",
                    "time_column": 0, "status_column": 1, "predictor_columns": [2], "tie_method": tie
                }),
                &case,
                report,
            ),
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
        let case = format!("chart_multi/surv/all_censored_overlay_ci/{kind}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(&mut s, "stats.run", json!({ "source_sheet_id": "sv-ac", "sheet_id": "rac", "kind": kind }), &case, report),
            &case,
            report,
        ) {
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
// 2. Transforms, Charts (Auto-Range, KDE, Estimation, Heatmap, PoW, Forest) & Methods Report
// ---------------------------------------------------------------------------

#[test]
fn transforms_charts_and_methods_report_edges() {
    let mut report = Report::default();
    audit_transform_poles_auc_asymmetric_and_inverse(&mut report);
    audit_charts_estimation_pow_forest_and_methods_report(&mut report);
    report.finish("transforms_charts_and_methods_report_edges");
}

fn audit_transform_poles_auc_asymmetric_and_inverse(report: &mut Report) {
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
        let case = format!("chart_multi/xfer/user_expr/{tag}");
        if let Ok(out) = execute_math_op(&src, &op, ep_mode, &ctx)
            && let TableArchetype::Xy(xy) = &out.data_sheet.archetype
            && let Some(sub) = xy.data_sets.first().and_then(|ds| ds.cells.first())
            && let Some(sp) = sub.get(1).and_then(Cell::active_number)
        {
            report.push(
                ViolationKind::ImpossibleTransformErrorBar,
                &case,
                format!("UserExpression(`{expr}`) emitted finite spread={sp:.4e} across pole/asymptote/turning-point"),
            );
        }
    }

    // F46: PerSubject AUC on constant curves must NOT emit zero-width CI.
    let mut s = new_session();
    let r = [Some(5.0), Some(5.0), Some(5.0)];
    create_xy_subcols(&mut s, "xy-auc", "raw_replicates", Some(3), &[0.0, 1.0, 2.0], &[&[&r, &r, &r]]);
    let case_auc = "chart_multi/xfer/auc_per_subject_constant";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "transform.run",
            json!({ "source_sheet_id": "xy-auc", "sheet_id": "rauc", "kind": "auc", "replicate_mode": "per_subject" }),
            case_auc,
            report,
        ),
        case_auc,
        report,
    ) {
        audit_result_sheet(&sheet, case_auc, AuditOpts { is_curve_auc: true, ..AuditOpts::basic_hygiene() }, report);
    }

    // F47: `asymmetric_ci_policy: "asymmetric_endpoints"` on SD = 0 must blank degenerate zero-width asymmetric CI.
    let r0 = [Some(10.0), Some(0.0), Some(5.0)];
    create_xy_subcols(&mut s, "xy-ae", "mean_sd_n", None, &[1.0], &[&[&r0]]);
    let case_ae = "chart_multi/xfer/math_asymmetric_endpoints_sd0";
    if let Some(sheet) = require_sheet(
        run_allow_failed(
            &mut s,
            "transform.run",
            json!({
                "source_sheet_id": "xy-ae", "sheet_id": "rae", "kind": "math",
                "y_transform": "ln", "error_propagation": "replicate_endpoints", "asymmetric_ci_policy": "asymmetric_endpoints"
            }),
            case_ae,
            report,
        ),
        case_ae,
        report,
    ) {
        audit_result_sheet(&sheet, case_ae, AuditOpts::basic_hygiene(), report);
        let Some(ad) = &sheet.analyzable_data else {
            report.push(ViolationKind::CoherenceViolation, case_ae, "missing analyzable_data from asymmetric math transform");
            return;
        };
        if let TableArchetype::Xy(xy) = &ad.archetype
            && let Some(sub) = xy.data_sets.first().and_then(|ds| ds.cells.first())
            && (sub.get(1).and_then(Cell::active_number).is_some() || sub.get(2).and_then(Cell::active_number).is_some())
        {
            report.push(ViolationKind::ImpossibleTransformErrorBar, case_ae, format!("AsymmetricEndpoints kept zero-width CI on SD=0: {sub:?}"));
        }
    }

    // F48: FitSplineLowess inverse on constant Y = 5: `"Interpolated value"` column exists and is Empty!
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
        let case = format!("chart_multi/xfer/inverse_const_y5/{kind}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut s,
                "transform.run",
                json!({ "source_sheet_id": "xy-inv", "sheet_id": "rinv", "kind": kind, "interpolate_unknowns": true }),
                &case,
                report,
            ),
            &case,
            report,
        ) {
            audit_result_sheet(&sheet, &case, AuditOpts::basic_hygiene(), report);
            let Some(tab) = sheet.tabs.iter().find(|t| t.id.contains("interpolat")) else {
                report.push(ViolationKind::CoherenceViolation, &case, format!("{kind} missing interpolation tab"));
                continue;
            };
            let Some(val_col) = tab.column_headers.iter().position(|h| h == "Interpolated value") else {
                report.push(
                    ViolationKind::CoherenceViolation,
                    &case,
                    format!("{kind} interpolation tab missing `Interpolated value` column (headers={:?})", tab.column_headers),
                );
                continue;
            };
            if tab.rows.iter().any(|r| r.get(val_col).and_then(ResultCell::as_f64).is_some()) {
                report.push(ViolationKind::DegenerateSparseOrRankFailure, &case, format!("{kind} inverted constant Y=5 to arbitrary finite X"));
            }
        }
    }
}

fn audit_charts_estimation_pow_forest_and_methods_report(report: &mut Report) {
    let mut s = new_session();
    // F49: Linear auto-ranging on 1e12 + {0, 1, 2} (XY replicates) visibly renders error bars.
    let off_row = [Some(1e12), Some(1e12 + 1.0), Some(1e12 + 2.0)];
    create_xy_subcols(&mut s, "xy-off", "raw_replicates", Some(3), &[1.0], &[&[&off_row]]);
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-off", "data_sheet_id": "xy-off", "kind": "xy" }));
    ok_cmd(&mut s, "graph.setSeries", json!({ "sheet_id": "g-off", "all_series": true, "y_error_bars": { "metric": "sd" } }));
    let case_off = "chart_multi/chart/auto_range_1e12_visible_error_bars";
    if let Some((svg, _)) = export_svg_and_preflight(&mut s, "g-off", case_off, report) {
        let span = extract_error_bar_group(&svg).map(|g| {
            let ys = extract_svg_y_coords(g);
            if ys.len() < 2 { 0.0 } else { ys.iter().copied().fold(f64::NEG_INFINITY, f64::max) - ys.iter().copied().fold(f64::INFINITY, f64::min) }
        });
        if span.is_none_or(|sp| sp < 1.0) {
            report.push(ViolationKind::ImpossibleChartErrorBar, case_off, format!("1e12+{{0,1,2}} error bars collapsed in SVG (span={span:?})"));
        }
    }

    // F50: Violin & Raincloud on [10; 5] emit `degenerate_constant_kde` warning.
    create_column_nums(&mut s, "c-k10", "unpaired", &[&[10.0; 5]]);
    for (gid, opt_id) in [("g-vio", "col.violin"), ("g-rc", "col.raincloud")] {
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": gid, "data_sheet_id": "c-k10", "kind": "column", "option_id": opt_id }));
        let case = format!("chart_multi/chart/constant_kde/{opt_id}");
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

    // F51: EstimationPlot on const_vs_vary, tiny_1e-165, huge_1e160 — verify non-empty valid SVG & real whiskers/labels.
    for (tag, a, b, expect_ci_label) in [
        ("const_vs_vary", [5.0, 5.0, 5.0], [8.0, 9.0, 10.0], true),
        ("tiny_1e-165", [1.0e-165, 2.0e-165, 3.0e-165], [5.0e-165, 6.0e-165, 7.0e-165], true),
        ("huge_1e160", [1.0e160, 2.0e160, 3.0e160], [5.0e160, 6.0e160, 7.0e160], true),
    ] {
        let mut se = new_session();
        create_column_nums(&mut se, "c", "unpaired", &[&a, &b]);
        ok_cmd(&mut se, "graph.create", json!({ "sheet_id": "ge", "data_sheet_id": "c" }));
        ok_cmd(
            &mut se,
            "graph.setKind",
            json!({ "sheet_id": "ge", "option_id": "diag.estimation_plot", "kind": { "Diagnostic": "EstimationPlot" } }),
        );
        let case = format!("chart_multi/chart/estimation_plot/{tag}");
        let Some((svg, _warnings)) = export_svg_and_preflight(&mut se, "ge", &case, report) else {
            report.push(ViolationKind::ImpossibleChartErrorBar, &case, "EstimationPlot exportSvg returned None");
            continue;
        };
        if !svg.contains("<svg") || !svg.contains("<path") {
            report.push(ViolationKind::ImpossibleChartErrorBar, &case, "EstimationPlot produced empty/missing SVG geometry");
        }
        if expect_ci_label && !svg.contains("95% CI") {
            report.push(ViolationKind::ImpossibleChartErrorBar, &case, "EstimationPlot omitted genuine 95% CI axis/caption");
        }
    }

    // Pass-3 Review #3: Paired EstimationPlot on 1-ULP constant diffs [1.1..5.1] vs [1.0..5.0] must NOT fabricate CI or g_z ~ 4e14.
    {
        let mut sep = new_session();
        create_column_nums(&mut sep, "c-p1", "paired", &[&[1.1, 2.1, 3.1, 4.1, 5.1], &[1.0, 2.0, 3.0, 4.0, 5.0]]);
        ok_cmd(&mut sep, "graph.create", json!({ "sheet_id": "gep", "data_sheet_id": "c-p1" }));
        ok_cmd(
            &mut sep,
            "graph.setKind",
            json!({ "sheet_id": "gep", "option_id": "diag.estimation_plot", "kind": { "Diagnostic": "EstimationPlot" } }),
        );
        ok_cmd(
            &mut sep,
            "graph.setSpec",
            json!({ "sheet_id": "gep", "estimation": { "effect_size": "HedgesG", "comparison_mode": "PairedRepeated", "show_bootstrap_curve": true } }),
        );
        let case = "chart_multi/chart/estimation_plot_paired_1ulp_diffs";
        if let Some((svg, _warnings)) = export_svg_and_preflight(&mut sep, "gep", case, report)
            && (svg.contains("e14") || svg.contains("e+14") || svg.contains("95% CI"))
        {
            report.push(
                ViolationKind::ImpossibleChartErrorBar,
                case,
                "paired EstimationPlot on 1-ULP constant diffs fabricated bootstrap 95% CI or ~1e14 Hedges' g_z",
            );
        }
    }

    // F52: ParameterCorrelationHeatmap 1-col n=1 & constant: empty_correlation_heatmap & NO ">1.00<".
    for (tag, vals) in [("n1", vec![5.0]), ("const", vec![5.0; 4])] {
        let mut sp = new_session();
        create_column_nums(&mut sp, "c", "unpaired", &[&vals]);
        ok_cmd(&mut sp, "graph.create", json!({ "sheet_id": "gp", "data_sheet_id": "c", "kind": "param_corr_heatmap" }));
        let case = format!("chart_multi/chart/param_corr_heatmap_1col/{tag}");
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

    // Pass-3 Blind F60a: Parts-of-Whole donut on [1e308, 1e308] -> 50.0% slices, NO "Total: inf", overflow warning!
    {
        let mut spow = new_session();
        create_pow_sheet(&mut spow, "pow-big", &[1e308, 1e308]);
        ok_cmd(
            &mut spow,
            "graph.create",
            json!({ "sheet_id": "gpow", "data_sheet_id": "pow-big", "kind": "parts_of_whole", "option_id": "parts.donut" }),
        );
        let case_pow = "chart_multi/chart/parts_of_whole_1e308_donut";
        if let Some((svg, warnings)) = export_svg_and_preflight(&mut spow, "gpow", case_pow, report) {
            if svg.to_ascii_lowercase().contains("total: inf") || svg.contains(">0.0%<") || !svg.contains("50.0%") {
                report.push(
                    ViolationKind::ImpossibleChartErrorBar,
                    case_pow,
                    "Parts-of-Whole donut emitted `Total: inf`, `0.0%`, or missed `50.0%` on [1e308, 1e308]",
                );
            }
            if !warnings.iter().any(|w| w.to_ascii_lowercase().contains("parts_of_whole_total_overflow")) {
                report.push(
                    ViolationKind::ImpossibleChartErrorBar,
                    case_pow,
                    format!("Parts-of-Whole [1e308, 1e308] missing `parts_of_whole_total_overflow` warning (warnings={warnings:?})"),
                );
            }
        }
    }

    // Pass-3 Blind F60b: Forest plot zero-width CI [5.0, 5.0] omitted cleanly with `invalid_forest_interval` warning.
    {
        let mut sf = new_session();
        let est: Vec<Option<f64>> = [Some(5.0), Some(2.0)].to_vec();
        let lo: Vec<Option<f64>> = [Some(5.0), Some(1.0)].to_vec();
        let hi: Vec<Option<f64>> = [Some(5.0), Some(3.0)].to_vec();
        let study = ["ZeroWidth", "Valid"];
        create_mv_sheet(
            &mut sf,
            "mv-for",
            &[MvCol::Cat("Study", &study), MvCol::Num("Estimate", &est), MvCol::Num("Lower", &lo), MvCol::Num("Upper", &hi)],
        );
        ok_cmd(&mut sf, "graph.create", json!({ "sheet_id": "gfor", "data_sheet_id": "mv-for", "kind": "diagnostic", "option_id": "diag.forest" }));
        let case_for = "chart_multi/chart/forest_plot_zero_width_ci";
        if let Some((_svg, warnings)) = export_svg_and_preflight(&mut sf, "gfor", case_for, report)
            && !warnings.iter().any(|w| w.to_ascii_lowercase().contains("invalid_forest_interval"))
        {
            report.push(
                ViolationKind::ImpossibleChartErrorBar,
                case_for,
                format!("Forest plot with zero-width CI [5.0, 5.0] missing `invalid_forest_interval` warning (warnings={warnings:?})"),
            );
        }
    }

    // F53: MethodsReport (`result.generateReport`) on constant-Y 4PL must NOT claim Wald/VM CIs were computed or contain "inf (".
    create_xy_single(&mut s, "xy-4pl", &[0.01, 0.1, 1.0, 10.0, 100.0, 1000.0], &[&[5.0; 6]]);
    for prof in [false, true] {
        let rid = format!("r4pl-{prof}");
        let case = format!("chart_multi/methods_report/const_4pl_profile_{prof}");
        if let Some(sheet) = require_sheet(
            run_allow_failed(
                &mut s,
                "fit.run",
                json!({
                    "source_sheet_id": "xy-4pl", "sheet_id": rid, "kind": "nonlinear",
                    "equation_id": "log_agonist_vs_response_4pl", "profile_likelihood_ci": prof
                }),
                &case,
                report,
            ),
            &case,
            report,
        ) && sheet.is_computed_up_to_date()
        {
            for scope in ["full_report", "methods"] {
                let res = ok_cmd(&mut s, "result.generateReport", json!({ "result_sheet_id": rid, "format": "markdown", "scope": scope }));
                let text =
                    res.payload.get("content").and_then(Value::as_str).or_else(|| res.payload.get("report").and_then(Value::as_str)).unwrap_or("");
                if text.trim().is_empty() {
                    report.push(ViolationKind::CoherenceViolation, &case, format!("methods report ({scope}) returned empty text"));
                    continue;
                }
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
