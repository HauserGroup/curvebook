#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End-to-end public-command (`Session::execute` JSON) class-wide statistical-philosophy guard.
//!
//! Covers all statistical-philosophy invariants audited in `v0.5.0..HEAD`:
//! 1. **F1 + #13:** Column ROC with `evaluation_scope: "ApparentInSample"` and
//!    `prespecified_cutpoint` keeps descriptive counts/cutpoint and omits Wilson CIs and
//!    `"Confirmatory"` wording in both the result sheet and methods report (`result.generateReport`).
//! 2. **F2:** Column ROC with `evaluation_scope: "ExternalValidation"` and `ci_method: "DeLong"` on
//!    perfectly separated `[1,2]` vs `[3,4]` and singleton groups preserves AUC and omits invalid
//!    inference consistently with the typed guard.
//! 3. **F3 + F4:** MV paired t-test by `subject_variable` (a) excluding a subject ID counts
//!    1 excluded + 1 orphaned partner = 2 omitted rows (never 3, never calling the excluded ID
//!    blank/missing), and (b) inferring group/response columns preserves exclusion reasons in
//!    `result.generateReport` identically to explicit columns.
//! 4. **F5:** Nonlinear regression 3-curve potency contrasts with Holm correction plotted as a
//!    contrast forest uses adjusted P (never shadowed by preceding `"Unadjusted P"`) for display
//!    and emphasis.
//! 5. **F6:** Kaplan–Meier survival table with numeric event/censor codes + nonnumeric text status
//!    ignores the nonnumeric row consistently in both the estimator and the rendered chart scene
//!    (risk table and censor marks).
//! 6. **F8 + F11:** Figure captions report executed multiplicity adjustment (KM Tukey HSD ->
//!    Bonferroni; Factorial ANOVA 2-level simple-effect Scheffé -> Šídák), never the unexecuted
//!    requested method.
//! 7. **F9:** Nonlinear curve-parallelism checklist warning states the factual diagnostic
//!    consequence (potency varies with response level) without prescriptive model-change
//!    recommendations (`SP3.3`).
//! 8. **F10 + F12:** Pre-summarized (`MeanSdN`) tables read only the central-tendency subcolumn in
//!    figure descriptions and captions (never averaging SD/N into means or triple-counting), and
//!    `FigureCompanion` counts only visible live brackets (excluding hidden non-significant
//!    brackets) and honors `comparison_selection_rule`.
//! 9. **F13:** Figure captions suppress `ExecutedAdjustment` when no multiplicity-adjusted
//!    comparison family was executed (2-cohort Kaplan–Meier and 1-df `LinearTrend` ANOVA).
//! 10. **F14:** Joint parallelism F-test footnote formats tiny P values with the `P < 0.0001` floor
//!     (never `P = 0.000`) and omits binary significance-verdict prose.
//! 11. **F15:** Gap statistic diagnostic plot point summaries label `SE =` explicitly without bare
//!     `±` (`SP1.2`).
//! 12. **F16:** Rank-deficient raw polynomial `Parameter identifiability` checklist states the
//!     collinearity/ill-conditioning consequence without prescriptive `centered_poly` recommendations
//!     (`SP3.3`).

use crate::prelude::*;
use curvebook_chart::{FigureCompanion, ScenePrimitive, compile_graph};

fn find_tab<'a>(sheet: &'a ResultSheet, id: &str) -> &'a ResultTab {
    sheet.tabs.iter().find(|t| t.id == id).unwrap_or_else(|| panic!("missing tab `{id}` in `{}`", sheet.id.as_str()))
}

fn find_scalar(sheet: &ResultSheet, name: &str) -> Option<f64> {
    sheet.lookup_scalar(name, None)
}

fn generate_report_text(session: &mut Session, result_sheet_id: &str, scope: &str, figure_sheet_id: Option<&str>) -> Value {
    let mut params = json!({
        "result_sheet_id": result_sheet_id,
        "format": "markdown",
        "scope": scope,
        "return_bytes": true,
    });
    if let Some(gid) = figure_sheet_id {
        params.as_object_mut().unwrap().insert(String::from("figure_sheet_id"), json!(gid));
    }
    ok_cmd(session, "result.generateReport", params).payload
}

fn four_pl(x: f64, bottom: f64, top: f64, log_ec50: f64, hill_slope: f64) -> f64 {
    bottom + (top - bottom) / (1.0 + 10.0_f64.powf((log_ec50 - x) * hill_slope))
}

#[test]
fn sp_guard_f1_roc_apparent_prespecified_cutpoint_omits_wilson_ci_and_confirmatory_wording() {
    let mut doc = ProjectDocument::new("SP Guard F1").unwrap();
    doc.add_data_sheet(col_sheet("roc-sep", "ROC Sep", &[("Controls", &[1.0, 2.0]), ("Cases", &[3.0, 4.0])])).unwrap();
    doc.add_data_sheet(col_sheet("roc-ovl", "ROC Overlap", &[("Controls", &[1.0, 3.0, 5.0, 7.0]), ("Cases", &[2.0, 4.0, 6.0, 8.0])])).unwrap();
    let mut session = Session::from_document(doc);

    // 1. ApparentInSample + prespecified_cutpoint on separated data: descriptive counts/cutpoint
    //    retained, Wilson CIs and "Confirmatory" wording omitted in both sheet and methods report.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-roc-app-sep",
            "source_sheet_id": "roc-sep",
            "kind": "roc",
            "ci_method": "DeLong",
            "evaluation_scope": "ApparentInSample",
            "prespecified_cutpoint": 2.5,
        }),
    );

    let res_app = session.document().result_sheet(&SheetId::new("res-roc-app-sep")).unwrap();
    let pre_tab = find_tab(res_app, "roc-prespecified-cutpoint");
    assert!(!pre_tab.title.to_ascii_lowercase().contains("confirmatory"), "apparent tab title must not say Confirmatory: {}", pre_tab.title);
    assert!(
        pre_tab.column_headers.iter().all(|h| !h.to_ascii_lowercase().contains("confirmatory")),
        "apparent headers must not say Confirmatory: {:?}",
        pre_tab.column_headers
    );
    let row = pre_tab.rows.first().expect("prespecified cutpoint row");
    assert!(matches!(row.first(), Some(ResultCell::Number { value, .. }) if (*value - 2.5).abs() < 1e-12), "cutpoint must be 2.5: {row:?}");
    assert!(
        matches!(row.get(2), Some(ResultCell::Text(s)) if s.to_ascii_lowercase().contains("omitted") && s.to_ascii_lowercase().contains("apparent")),
        "apparent sensitivity CI must be omitted with apparent explanation: {:?}",
        row.get(2)
    );
    assert!(
        matches!(row.get(4), Some(ResultCell::Text(s)) if s.to_ascii_lowercase().contains("omitted") && s.to_ascii_lowercase().contains("apparent")),
        "apparent specificity CI must be omitted with apparent explanation: {:?}",
        row.get(4)
    );
    assert_eq!(row.get(6), Some(&ResultCell::Text(String::from("2 / 2"))));
    assert_eq!(row.get(7), Some(&ResultCell::Text(String::from("2 / 2"))));
    assert!(
        pre_tab.footnotes.iter().any(|f| f.contains("Apparent") && f.contains("TP = 2, FN = 0, TN = 2, FP = 0")),
        "apparent footnote must report descriptive counts: {:?}",
        pre_tab.footnotes
    );
    assert!(
        pre_tab.footnotes.iter().all(|f| !f.to_ascii_lowercase().contains("confirmatory")),
        "apparent footnotes must never say confirmatory: {:?}",
        pre_tab.footnotes
    );

    for scope in ["methods", "full"] {
        let payload = generate_report_text(&mut session, "res-roc-app-sep", scope, None);
        let report = payload.get("report").and_then(Value::as_str).expect("report text");
        let lower = report.to_ascii_lowercase();
        assert!(!lower.contains("confirmatory"), "apparent methods report ({scope}) must omit confirmatory wording:\n{report}");
        assert!(
            !report.contains("Wilson (1927) score confidence intervals were evaluated"),
            "apparent methods report ({scope}) must not claim Wilson CIs were evaluated:\n{report}"
        );
        assert!(
            lower.contains("wilson") && (lower.contains("omitted") || lower.contains("withheld")),
            "apparent methods report ({scope}) must disclose Wilson CI omission:\n{report}"
        );
    }

    // 2. Contrast: ExternalValidation at prespecified_cutpoint retains Wilson CIs and confirmatory wording.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-roc-ext-ovl",
            "source_sheet_id": "roc-ovl",
            "kind": "roc",
            "ci_method": "DeLong",
            "evaluation_scope": "ExternalValidation",
            "prespecified_cutpoint": 4.0,
        }),
    );
    let res_ext = session.document().result_sheet(&SheetId::new("res-roc-ext-ovl")).unwrap();
    let pre_ext = find_tab(res_ext, "roc-prespecified-cutpoint");
    let ext_row = pre_ext.rows.first().expect("ext row");
    assert!(matches!(ext_row.get(2), Some(ResultCell::ConfidenceInterval { .. })), "external sensitivity CI expected: {ext_row:?}");
    assert!(matches!(ext_row.get(4), Some(ResultCell::ConfidenceInterval { .. })), "external specificity CI expected: {ext_row:?}");
    assert!(pre_ext.footnotes.iter().any(|f| f.contains("Confirmatory") && f.contains("Wilson (1927)")));

    let ext_payload = generate_report_text(&mut session, "res-roc-ext-ovl", "methods", None);
    let ext_report = ext_payload.get("report").and_then(Value::as_str).expect("ext report");
    assert!(ext_report.contains("Wilson (1927)"), "external validation report must cite Wilson (1927):\n{ext_report}");
}

#[test]
fn sp_guard_f2_roc_external_delong_boundary_honors_typed_guard() {
    let mut doc = ProjectDocument::new("SP Guard F2").unwrap();
    doc.add_data_sheet(col_sheet("roc-f2-sep", "Sep", &[("Controls", &[1.0, 2.0]), ("Cases", &[3.0, 4.0])])).unwrap();
    doc.add_data_sheet(col_sheet("roc-f2-s-case", "SingleCase", &[("Controls", &[1.0, 2.0, 3.0]), ("Cases", &[2.5])])).unwrap();
    doc.add_data_sheet(col_sheet("roc-f2-s-ctrl", "SingleCtrl", &[("Controls", &[2.5]), ("Cases", &[1.0, 2.0, 3.0])])).unwrap();
    doc.add_data_sheet(col_sheet("roc-f2-ok", "Ok", &[("Controls", &[1.0, 2.0, 4.0, 5.0]), ("Cases", &[3.0, 4.0, 6.0, 7.0])])).unwrap();
    let mut session = Session::from_document(doc);

    // 1. Perfect separation (AUC = 1.0 and reverse AUC = 0.0): preserves AUC, omits SE/CI/P.
    for (res_id, dir, expected_auc) in [("res-sep-hi", "HigherIsPositive", 1.0), ("res-sep-lo", "LowerIsPositive", 0.0)] {
        ok_cmd(
            &mut session,
            "analysis.run",
            json!({
                "sheet_id": res_id,
                "source_sheet_id": "roc-f2-sep",
                "kind": "roc",
                "ci_method": "DeLong",
                "abnormal_direction": dir,
                "evaluation_scope": "ExternalValidation",
            }),
        );
        let rs = session.document().result_sheet(&SheetId::new(res_id)).unwrap();
        let auc = find_scalar(rs, "Area under ROC curve (AUC)").expect("AUC scalar");
        approx_eq(auc, expected_auc, 1e-12, res_id);
        assert!(find_scalar(rs, "AUC Std. Error").is_none(), "{res_id} must omit SE");
        assert!(find_scalar(rs, "P value (vs. 0.5)").is_none(), "{res_id} must omit P");
        assert_eq!(rs.p_value_method, None, "{res_id} must not record Mann-Whitney p_value_method");
        let sum = find_tab(rs, "roc-summary");
        let row = sum.rows.first().expect("summary row");
        for idx in [1, 2, 3, 8] {
            assert!(
                matches!(row.get(idx), Some(ResultCell::Text(s)) if s.to_ascii_lowercase().contains("perfect separation") && !s.contains("Wilson")),
                "{res_id} col {idx} must report perfect separation without Wilson fallback: {:?}",
                row.get(idx)
            );
        }
        assert_eq!(row.get(9), Some(&ResultCell::Text(String::from("Omitted"))));
        assert!(
            rs.checklist.iter().any(|c| c.assumption == "ROC inference omitted" && c.explanation.to_ascii_lowercase().contains("perfect separation")),
            "{res_id} missing ROC inference omitted checklist entry"
        );
    }

    // 2. Singleton groups preserve AUC and omit inference (no hard error).
    for (res_id, src_id, expected_auc) in [("res-s-case", "roc-f2-s-case", 2.0 / 3.0), ("res-s-ctrl", "roc-f2-s-ctrl", 1.0 / 3.0)] {
        ok_cmd(
            &mut session,
            "analysis.run",
            json!({
                "sheet_id": res_id,
                "source_sheet_id": src_id,
                "kind": "roc",
                "ci_method": "DeLong",
                "evaluation_scope": "ExternalValidation",
            }),
        );
        let rs = session.document().result_sheet(&SheetId::new(res_id)).unwrap();
        let auc = find_scalar(rs, "Area under ROC curve (AUC)").expect("singleton AUC");
        approx_eq(auc, expected_auc, 1e-12, res_id);
        assert!(find_scalar(rs, "AUC Std. Error").is_none(), "{res_id} must omit SE");
        assert!(find_scalar(rs, "P value (vs. 0.5)").is_none(), "{res_id} must omit P");
        assert_eq!(rs.p_value_method, None);
        let sum = find_tab(rs, "roc-summary");
        let row = sum.rows.first().expect("summary row");
        assert!(
            matches!(row.get(2), Some(ResultCell::Text(s)) if s.to_ascii_lowercase().contains("insufficient group size")),
            "{res_id} must state insufficient group size: {:?}",
            row.get(2)
        );
        assert_eq!(row.get(9), Some(&ResultCell::Text(String::from("Omitted"))));
    }

    // 3. Non-degenerate external DeLong computes full inference.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-ok",
            "source_sheet_id": "roc-f2-ok",
            "kind": "roc",
            "ci_method": "DeLong",
            "evaluation_scope": "ExternalValidation",
        }),
    );
    let rs_ok = session.document().result_sheet(&SheetId::new("res-ok")).unwrap();
    assert!(find_scalar(rs_ok, "AUC Std. Error").is_some(), "non-degenerate external DeLong must compute SE");
    assert!(find_scalar(rs_ok, "P value (vs. 0.5)").is_some(), "non-degenerate external DeLong must compute P");
}

#[test]
fn sp_guard_f3_f4_mv_paired_t_exclusion_accounting_and_inferred_columns() {
    let mut doc = ProjectDocument::new("SP Guard F3+F4").unwrap();
    // 4 complete subjects (S1..S4) x 2 groups (Pre, Post) = 8 rows.
    doc.add_data_sheet(mv_sheet(
        "mv-f3",
        "Paired Subject Exclusion",
        &[],
        &[
            (
                "Subject",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("S1"),
                    Cell::text("S1"),
                    Cell::text("S2"),
                    Cell::text("S2"),
                    Cell::text("S3"),
                    Cell::text("S3"),
                    Cell::text("S4"),
                    Cell::text("S4"),
                ],
            ),
            (
                "Condition",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("Pre"),
                    Cell::text("Post"),
                    Cell::text("Pre"),
                    Cell::text("Post"),
                    Cell::text("Pre"),
                    Cell::text("Post"),
                    Cell::text("Pre"),
                    Cell::text("Post"),
                ],
            ),
            (
                "Response",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(10.0),
                    Cell::number(14.0),
                    Cell::number(12.0),
                    Cell::number(17.0),
                    Cell::number(11.0),
                    Cell::number(15.0),
                    Cell::number(13.0),
                    Cell::number(19.0),
                ],
            ),
        ],
    ))
    .unwrap();
    doc.add_data_sheet(mv_sheet(
        "mv-f4",
        "Paired Response Exclusion",
        &[],
        &[
            (
                "Subject",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("S1"),
                    Cell::text("S1"),
                    Cell::text("S2"),
                    Cell::text("S2"),
                    Cell::text("S3"),
                    Cell::text("S3"),
                    Cell::text("S4"),
                    Cell::text("S4"),
                ],
            ),
            (
                "Condition",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("Pre"),
                    Cell::text("Post"),
                    Cell::text("Pre"),
                    Cell::text("Post"),
                    Cell::text("Pre"),
                    Cell::text("Post"),
                    Cell::text("Pre"),
                    Cell::text("Post"),
                ],
            ),
            (
                "Response",
                Some(VariableRole::Continuous),
                &[
                    Cell::number(10.0),
                    Cell::number(14.0),
                    Cell::number(12.0),
                    Cell::number(17.0),
                    Cell::number(11.0),
                    Cell::number(15.0),
                    Cell::number(13.0),
                    Cell::number(19.0),
                ],
            ),
        ],
    ))
    .unwrap();
    let mut session = Session::from_document(doc);

    // F3: Exclude S1's Subject ID cell (row 0, col 0).
    ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": "mv-f3",
            "row": 0,
            "col": 0,
            "reason_tag": "Protocol",
            "note": "Mislabeled tube",
        }),
    );
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-f3",
            "source_sheet_id": "mv-f3",
            "kind": "paired_t",
            "subject_variable": 0,
            "mv_group_column": 1,
            "mv_response_column": 2,
        }),
    );
    let rs_f3 = session.document().result_sheet(&SheetId::new("res-f3")).unwrap();
    let acc_f3 = rs_f3.observation_accounting().expect("F3 accounting");
    assert_eq!(acc_f3.analyzed, 3, "3 complete pairs analyzed");
    assert_eq!(acc_f3.omitted_excluded, 1, "1 excluded subject-ID row");
    assert_eq!(acc_f3.omitted_missing, 1, "only 1 orphaned partner row (never 2 from double-counting excluded subject ID)");
    assert_eq!(acc_f3.rows_omitted(), 2, "1 excluded + 1 orphaned partner = 2 omitted rows, never 3");

    let f3_report = generate_report_text(&mut session, "res-f3", "methods", None);
    let f3_text = f3_report.get("report").and_then(Value::as_str).expect("F3 report");
    assert!(!f3_text.contains("3 omitted"), "F3 report must not double-count excluded subject ID as 3 omitted:\n{f3_text}");
    assert!(
        !f3_text.to_ascii_lowercase().contains("blank/missing subject"),
        "F3 report must never label excluded subject ID as blank/missing:\n{f3_text}"
    );

    // F4: Exclude S1's Response cell (row 0, col 2) and compare inferred vs explicit columns.
    ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": "mv-f4",
            "row": 0,
            "col": 2,
            "reason_tag": "Protocol",
            "note": "Instrument fault",
        }),
    );
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-f4-explicit",
            "source_sheet_id": "mv-f4",
            "kind": "paired_t",
            "subject_variable": 0,
            "mv_group_column": 1,
            "mv_response_column": 2,
        }),
    );
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-f4-inferred",
            "source_sheet_id": "mv-f4",
            "kind": "paired_t",
            "subject_variable": 0,
        }),
    );

    for scope in ["methods", "full"] {
        let exp = generate_report_text(&mut session, "res-f4-explicit", scope, None);
        let inf = generate_report_text(&mut session, "res-f4-inferred", scope, None);
        let exp_txt = exp.get("report").and_then(Value::as_str).expect("explicit report");
        let inf_txt = inf.get("report").and_then(Value::as_str).expect("inferred report");
        assert!(exp_txt.contains("Response (1: Protocol: Instrument fault)"), "explicit {scope} report must include exclusion reason:\n{exp_txt}");
        assert!(
            inf_txt.contains("Response (1: Protocol: Instrument fault)"),
            "inferred {scope} report must preserve exclusion reason identically:\n{inf_txt}"
        );
    }
}

#[test]
fn sp_guard_f5_nonlinear_potency_contrast_forest_uses_adjusted_p() {
    // 3 dose-response curves with identical Top/Bottom/HillSlope and LogEC50s chosen so that
    // Drug A vs Ctrl is strongly significant (Holm adj P << 0.05), Drug B vs Drug A has
    // unadjusted P < 0.05 but Holm-adjusted P >= 0.05 (or clearly distinct unadjusted vs adjusted P),
    // and Drug B vs Ctrl is strongly significant.
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let noise_a = [0.8, -0.9, 1.1, -0.7, 0.9, -1.0, 0.6, -0.8, 0.7, -0.5, 0.4];
    let noise_b = [-0.7, 0.8, -0.9, 1.0, -0.6, 0.8, -0.9, 0.5, -0.6, 0.7, -0.4];
    let noise_c = [0.5, -0.6, 0.7, -0.8, 0.9, -0.7, 0.8, -0.6, 0.5, -0.4, 0.6];

    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(1), 3, xs.len()).unwrap();
    xy.data_sets[0].title = String::from("Ctrl");
    xy.data_sets[1].title = String::from("Drug A");
    xy.data_sets[2].title = String::from("Drug B");
    for (r, &x) in xs.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(four_pl(x, 0.0, 100.0, -7.00, 1.0) + noise_a[r] * 3.0);
        xy.data_sets[1].cells[r][0] = Cell::number(four_pl(x, 0.0, 100.0, -6.00, 1.0) + noise_b[r] * 3.0);
        xy.data_sets[2].cells[r][0] = Cell::number(four_pl(x, 0.0, 100.0, -5.98, 1.0) + noise_c[r] * 3.0);
    }
    let mut doc = ProjectDocument::new("SP Guard F5").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-f5"), "DoseResponse", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    ok_cmd(
        &mut session,
        "fit.run",
        json!({
            "sheet_id": "res-f5",
            "source_sheet_id": "xy-f5",
            "kind": "nonlinear",
            "equation_id": "log_agonist_vs_response_4pl",
            "parameter_rules": [
                { "name": "Bottom", "scope": "shared_global" },
                { "name": "Top", "scope": "shared_global" },
                { "name": "HillSlope", "scope": "shared_global" },
            ],
            "parameter_contrasts": {
                "family": "all_pairs",
                "adjustment": "holm",
                "prefer_profile_ci": false,
            },
        }),
    );

    let rs = session.document().result_sheet(&SheetId::new("res-f5")).unwrap();
    let tab = find_tab(rs, "curve_parameter_contrasts");
    let unadj_col = tab.column_headers.iter().position(|h| h == "Unadjusted P").expect("Unadjusted P column");
    let adj_col = tab.column_headers.iter().position(|h| h == "Adjusted P").expect("Adjusted P column");
    assert!(unadj_col < adj_col, "precondition: Unadjusted P ({unadj_col}) precedes Adjusted P ({adj_col})");

    // Extract actual unadjusted and adjusted P values from the result tab.
    let mut row_pvals: Vec<(String, f64, f64)> = Vec::new();
    for (r_idx, row) in tab.rows.iter().enumerate() {
        let label = tab.row_labels.get(r_idx).cloned().unwrap_or_default();
        let u = match row.get(unadj_col) {
            Some(ResultCell::Number { value, .. }) => *value,
            Some(ResultCell::PValue { raw, .. }) => *raw,
            other => panic!("unexpected unadj P cell in row {r_idx}: {other:?}"),
        };
        let a = match row.get(adj_col) {
            Some(ResultCell::Number { value, .. }) => *value,
            Some(ResultCell::PValue { raw, .. }) => *raw,
            other => panic!("unexpected adj P cell in row {r_idx}: {other:?}"),
        };
        row_pvals.push((label, u, a));
    }
    assert_eq!(row_pvals.len(), 3, "3-curve all-pairs produces 3 contrasts");

    // Plot as contrast forest with `forest_significant_only = true`.
    ok_cmd(
        &mut session,
        "graph.create",
        json!({
            "sheet_id": "g-f5",
            "data_sheet_id": "res-f5",
            "kind": "forest_plot",
        }),
    );
    ok_cmd(&mut session, "graph.setSpec", json!({ "sheet_id": "g-f5", "forest_significant_only": true }));

    let gs = session.document().graph_sheet(&SheetId::new("g-f5")).unwrap();
    let scene = compile_graph(gs, session.document()).expect("compile contrast forest");
    let texts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();

    assert!(texts.iter().any(|t| t.contains("adj. P")), "contrast forest must label adjusted P: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("unadj. P")), "Holm contrast forest must not label unadjusted P: {texts:?}");

    // Verify emphasis matches adjusted P < 0.05 (not unadjusted P).
    let expected_sig = row_pvals.iter().filter(|(_, _, a)| *a < 0.05).count();
    assert!(expected_sig < 3, "fixture must include at least one non-significant Holm pair: {row_pvals:?}");
    let dimmed_rows: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.color.a < 180 => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    for (label, _, adj_p) in &row_pvals {
        let is_dimmed = dimmed_rows.iter().any(|t| t.contains(label.as_str()));
        assert_eq!(is_dimmed, *adj_p >= 0.05, "row `{label}` (adj_p={adj_p}) dimming mismatch: dimmed={is_dimmed}, texts={texts:?}");
    }

    // Verify public SVG export succeeds and embeds the adjusted P labels.
    let svg_out = ok_cmd(&mut session, "graph.exportSvg", json!({ "sheet_id": "g-f5", "return_bytes": true })).payload;
    let svg = svg_out.get("svg").and_then(Value::as_str).expect("svg text");
    assert!(svg.contains("adj. P"), "exported contrast forest SVG must display adj. P");
}

#[test]
fn sp_guard_f6_km_survival_nonnumeric_status_ignored_in_estimator_and_scene() {
    let mut surv = SurvivalTable::new(1, 3).unwrap();
    surv.cohorts[0].title = String::from("Arm A");
    surv.times[0] = Cell::number(1.0);
    surv.cohorts[0].cells[0][0] = Cell::number(1.0);
    surv.times[1] = Cell::number(2.0);
    surv.cohorts[0].cells[1][0] = Cell::number(0.0);
    surv.times[2] = Cell::number(3.0);
    surv.cohorts[0].cells[2][0] = Cell::text("lost_to_followup");

    let mut doc = ProjectDocument::new("SP Guard F6").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("surv-f6"), "SurvF6", TableArchetype::Survival(surv)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-f6",
            "source_sheet_id": "surv-f6",
            "kind": "kaplan_meier",
            "event_code": 1.0,
            "censored_code": 0.0,
            "treat_other_as": "censor",
        }),
    );

    let rs = session.document().result_sheet(&SheetId::new("res-f6")).unwrap();
    let acc = rs.observation_accounting().expect("KM accounting");
    assert_eq!(acc.analyzed, 2, "estimator must analyze only the 2 numeric-status rows");
    assert_eq!(acc.omitted_non_numeric, 1, "estimator must omit the nonnumeric status row");

    ok_cmd(
        &mut session,
        "graph.create",
        json!({
            "sheet_id": "g-f6",
            "data_sheet_id": "surv-f6",
            "kind": "survival",
        }),
    );
    ok_cmd(&mut session, "graph.setSpec", json!({ "sheet_id": "g-f6", "survival_number_at_risk": true }));

    let gs = session.document().graph_sheet(&SheetId::new("g-f6")).unwrap();
    let scene = compile_graph(gs, session.document()).expect("compile KM scene");

    assert_eq!(scene.plotted_points.len(), 2, "scene must emit exactly 2 plotted points (1 event, 1 censor)");
    assert!(
        scene.plotted_points.iter().all(|p| p.source_cell.row != 2),
        "ignored nonnumeric row 2 must never emit a censor mark or plotted point: {:?}",
        scene.plotted_points
    );

    let nar_row_y = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "Arm A" && t.anchor_pt.y > scene.plot_rect_pt.bottom() => Some(t.anchor_pt.y),
            _ => None,
        })
        .expect("number-at-risk row for Arm A");
    let nar_counts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if (t.anchor_pt.y - nar_row_y).abs() < 1.0 && t.anchor_pt.x >= scene.plot_rect_pt.x - 2.0 => {
                Some(t.rich.plain_text())
            }
            _ => None,
        })
        .collect();
    assert_eq!(nar_counts.first().map(String::as_str), Some("2"), "at-risk count at t=0 must be 2, not 3: {nar_counts:?}");
    assert!(!nar_counts.iter().any(|c| c == "3"), "ignored row must never inflate number-at-risk to 3: {nar_counts:?}");
}

#[test]
fn sp_guard_f8_f11_figure_captions_report_executed_multiplicity_adjustment() {
    // F8: 3-cohort SurvivalTable requesting Tukey HSD on Kaplan-Meier -> executed Bonferroni.
    let mut surv = SurvivalTable::new(3, 3).unwrap();
    for (c, name) in ["Cohort A", "Cohort B", "Cohort C"].into_iter().enumerate() {
        surv.cohorts[c].title = String::from(name);
    }
    for (r, t) in [2.0, 5.0, 8.0].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
        surv.cohorts[1].cells[r][0] = Cell::number(if r == 2 { 0.0 } else { 1.0 });
        surv.cohorts[2].cells[r][0] = Cell::number(if r == 0 { 1.0 } else { 0.0 });
    }

    // F11: 2x2 GroupedTable (3 replicates per cell) requesting Scheffe on Factorial ANOVA simple effects -> executed Sidak.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    grp.row_titles = vec![String::from("Control"), String::from("Treated")];
    grp.data_sets[0].title = String::from("Low");
    grp.data_sets[1].title = String::from("High");
    let cell_data = [([10.0, 11.0, 12.0], [18.0, 19.0, 20.0]), ([11.0, 12.0, 13.0], [28.0, 29.0, 30.0])];
    for (r, (col0, col1)) in cell_data.into_iter().enumerate() {
        for s in 0..3 {
            grp.data_sets[0].cells[r][s] = Cell::number(col0[s]);
            grp.data_sets[1].cells[r][s] = Cell::number(col1[s]);
        }
    }

    let kw_col = col_sheet("col-kw-f11", "KwF11", &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[5.0, 6.0, 7.0, 8.0]), ("C", &[12.0, 13.0, 14.0, 15.0])]);

    let mut doc = ProjectDocument::new("SP Guard F8+F11").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("surv-f8"), "SurvF8", TableArchetype::Survival(surv)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("grp-f11"), "GrpF11", TableArchetype::Grouped(grp)).unwrap()).unwrap();
    doc.add_data_sheet(kw_col).unwrap();
    let mut session = Session::from_document(doc);

    // Run F8 KM with Tukey HSD requested.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-km-f8",
            "source_sheet_id": "surv-f8",
            "kind": "kaplan_meier",
            "multiplicity": "tukey_hsd",
        }),
    );
    ok_cmd(
        &mut session,
        "graph.create",
        json!({
            "sheet_id": "g-km-f8",
            "data_sheet_id": "res-km-f8",
            "kind": "survival",
        }),
    );
    let km_rep = generate_report_text(&mut session, "res-km-f8", "methods", Some("g-km-f8"));
    let km_cap = km_rep.get("figure_caption").and_then(Value::as_str).expect("KM figure_caption");
    assert!(km_cap.contains("Multiplicity adjustment executed: Bonferroni (alpha = 0.05)."), "KM caption must report Bonferroni: {km_cap}");
    assert!(!km_cap.contains("Tukey HSD"), "KM caption must never report unexecuted Tukey HSD: {km_cap}");

    // Run F11a: Kruskal-Wallis with Tukey HSD requested -> executed Dunn in figure caption.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-kw-f11",
            "source_sheet_id": "col-kw-f11",
            "kind": "kruskal_wallis",
            "multiplicity": "tukey_hsd",
        }),
    );
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-kw-f11", "data_sheet_id": "col-kw-f11", "kind": "column" }));
    ok_cmd(&mut session, "graph.addComparisonBrackets", json!({ "sheet_id": "g-kw-f11", "result_sheet_id": "res-kw-f11" }));
    let kw_rep = generate_report_text(&mut session, "res-kw-f11", "methods", Some("g-kw-f11"));
    let kw_cap = kw_rep.get("figure_caption").and_then(Value::as_str).expect("KW figure_caption");
    assert!(kw_cap.contains("Multiplicity adjustment executed: Dunn rank-sum (alpha = 0.05)."), "KW caption must report Dunn rank-sum: {kw_cap}");
    assert!(!kw_cap.contains("Tukey HSD"), "KW caption must never report unexecuted Tukey HSD: {kw_cap}");

    // Run F11b: Factorial ANOVA 2x2 with Scheffe requested -> simple-effect tabs and methods report disclose Sidak substitution.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-fac-f11",
            "source_sheet_id": "grp-f11",
            "kind": "factorial_anova",
            "multiplicity": "scheffe",
        }),
    );
    let fac_rs = session.document().result_sheet(&SheetId::new("res-fac-f11")).unwrap();
    assert!(
        fac_rs.tabs.iter().any(|t| t.footnotes.iter().any(|f| f.contains("Scheffe correction was replaced with Sidak"))),
        "2x2 factorial simple effects must record Sidak substitution"
    );
    ok_cmd(
        &mut session,
        "graph.create",
        json!({
            "sheet_id": "g-fac-f11",
            "data_sheet_id": "grp-f11",
            "kind": "grouped",
        }),
    );
    ok_cmd(
        &mut session,
        "graph.addComparisonBrackets",
        json!({
            "sheet_id": "g-fac-f11",
            "result_sheet_id": "res-fac-f11",
        }),
    );
    let fac_rep = generate_report_text(&mut session, "res-fac-f11", "methods", Some("g-fac-f11"));
    let fac_text = fac_rep.get("report").and_then(Value::as_str).expect("Factorial methods report");
    assert!(
        fac_text.contains("Sidak FWER correction was substituted"),
        "Factorial methods report must disclose Sidak substitution for 2-level simple effects:\n{fac_text}"
    );
}

#[test]
fn sp_guard_f9_nonlinear_parallelism_checklist_factual_without_prescriptive_remediation() {
    // Two dose-response curves with markedly different Hill slopes (1.0 vs 3.5) so the joint
    // parallelism check warns.
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5, -4.0];
    let noise_a = [0.4, -0.3, 0.5, -0.4, 0.3, -0.5, 0.4, -0.3, 0.2, -0.4, 0.3];
    let noise_b = [-0.3, 0.4, -0.5, 0.3, -0.4, 0.5, -0.3, 0.4, -0.2, 0.3, -0.4];

    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(1), 2, xs.len()).unwrap();
    xy.data_sets[0].title = String::from("Shallow");
    xy.data_sets[1].title = String::from("Steep");
    for (r, &x) in xs.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(four_pl(x, 0.0, 100.0, -6.5, 0.8) + noise_a[r]);
        xy.data_sets[1].cells[r][0] = Cell::number(four_pl(x, 0.0, 100.0, -6.0, 3.5) + noise_b[r]);
    }
    let mut doc = ProjectDocument::new("SP Guard F9").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-f9"), "NonParallel", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    ok_cmd(
        &mut session,
        "fit.run",
        json!({
            "sheet_id": "res-f9",
            "source_sheet_id": "xy-f9",
            "kind": "nonlinear",
            "equation_id": "log_agonist_vs_response_4pl",
            "parameter_contrasts": {
                "family": "all_pairs",
                "adjustment": "holm",
                "prefer_profile_ci": false,
                "include_parallelism_test": true,
            },
        }),
    );

    let rs = session.document().result_sheet(&SheetId::new("res-f9")).unwrap();
    let par_items: Vec<&ChecklistItem> = rs.checklist.iter().filter(|c| c.assumption.to_ascii_lowercase().contains("parallel")).collect();
    assert!(!par_items.is_empty(), "expected parallelism checklist warning on non-parallel curves: {:?}", rs.checklist);

    for item in par_items {
        assert_eq!(item.status, ChecklistStatus::Warn, "non-parallelism item must be Warn: {item:?}");
        assert_eq!(item.remediation, None, "SP3.3: parallelism warning must not attach prescriptive remediation: {item:?}");
        let expl_low = item.explanation.to_ascii_lowercase();
        assert!(
            expl_low.contains("potency") && expl_low.contains("response level"),
            "parallelism warning must state factual diagnostic consequence (potency varies with response level): {}",
            item.explanation
        );
        for forbidden in ["remediation:", "refit", "share hillslope", "switch model", "consider using"] {
            assert!(!expl_low.contains(forbidden), "SP3.3: parallelism warning must not contain `{forbidden}`: {}", item.explanation);
        }
    }

    // F14: Joint parallelism F-test footnote uses P < 0.0001 floor (never P = 0.000) and omits
    // binary significance-verdict prose.
    let contrasts_tab = find_tab(rs, "curve_parameter_contrasts");
    let par_fn = contrasts_tab.footnotes.iter().find(|f| f.contains("Joint parallelism F-test")).expect("expected Joint parallelism F-test footnote");
    assert!(par_fn.contains("P < 0.0001"), "F14: tiny parallelism P must use `P < 0.0001` floor: {par_fn}");
    assert!(!par_fn.contains("P = 0.000"), "F14: parallelism P must never round to `P = 0.000`: {par_fn}");
    assert!(
        !par_fn.to_ascii_lowercase().contains("significant departure"),
        "F14: parallelism footnote must omit binary significance-verdict prose: {par_fn}"
    );

    // Verify `inspect_document_control_json` exposes the same checklist entries without remediation.
    let insp = curvebook_engine::services::inspect_document_control_json(session.document(), false, None, Some(&SheetId::new("res-f9")), true)
        .expect("inspect res-f9");
    let entries = insp.get("checklist_entries").and_then(Value::as_array).expect("checklist_entries");
    assert!(
        entries.iter().any(|e| {
            e.get("assumption").and_then(Value::as_str).is_some_and(|a| a.to_ascii_lowercase().contains("parallel"))
                && e.get("remediation").is_none_or(Value::is_null)
        }),
        "inspect must surface parallelism warning with null remediation: {entries:?}"
    );
}

#[test]
fn sp_guard_f10_f12_presummarized_tables_and_figure_companion_brackets() {
    // F10: MeanSdN XY table (1 row: Series A [10, 2, 6], Series B [4, 1, 6]) and MeanSdN Grouped table (2 rows).
    let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 2, 1).unwrap();
    xy.data_sets[0].title = String::from("Series A");
    xy.data_sets[1].title = String::from("Series B");
    xy.x_cells[0][0] = Cell::number(1.0);
    for (col_idx, vals) in [(0, [10.0, 2.0, 6.0]), (1, [4.0, 1.0, 6.0])] {
        for (sub, v) in vals.into_iter().enumerate() {
            xy.data_sets[col_idx].cells[0][sub] = Cell::number(v);
        }
    }

    let mut grp = GroupedTable::new(SubcolumnMode::MeanSdN, 1, 2).unwrap();
    grp.data_sets[0].title = String::from("Treated");
    for r in 0..2 {
        for (sub, v) in [10.0 + r as f64, 1.5, 5.0].into_iter().enumerate() {
            grp.data_sets[0].cells[r][sub] = Cell::number(v);
        }
    }

    // F12: 3-group ColumnTable where only 1 of 3 Tukey pairs is significant (G0 vs G2).
    let col_f12 = col_sheet(
        "col-f12",
        "ThreeGroups",
        &[("G0", &[10.0, 11.0, 12.0, 13.0]), ("G1", &[12.0, 13.0, 14.0, 15.0]), ("G2", &[14.5, 15.5, 16.5, 17.5])],
    );

    let mut doc = ProjectDocument::new("SP Guard F10+F12").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-f10"), "XyMeanSdN", TableArchetype::Xy(xy)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("grp-f10"), "GrpMeanSdN", TableArchetype::Grouped(grp)).unwrap()).unwrap();
    doc.add_data_sheet(col_f12).unwrap();
    let mut session = Session::from_document(doc);

    // F10 checks via public `graph.create` + `inspect_document_control_json` (which builds `FigureDescription`).
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-xy-f10", "data_sheet_id": "xy-f10", "kind": "xy" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-grp-f10", "data_sheet_id": "grp-f10", "kind": "grouped" }));

    let xy_focus = curvebook_engine::services::inspect_document_control_json(session.document(), false, None, Some(&SheetId::new("g-xy-f10")), false)
        .expect("inspect g-xy-f10");
    let xy_cap = xy_focus.get("caption").and_then(Value::as_str).expect("xy caption");
    assert!(
        xy_cap.contains("Series A (n = 1 summary entries), Series B (n = 1 summary entries)."),
        "MeanSdN XY caption must not triple-count SD/N: {xy_cap}"
    );
    let cmps = xy_focus.get("signed_comparisons").and_then(Value::as_array).expect("signed_comparisons");
    assert!(!cmps.is_empty(), "expected signed comparison between Series A and Series B");
    let first_cmp = cmps.first().unwrap();
    let val_a = first_cmp.get("value_a").and_then(Value::as_f64).expect("value_a");
    let val_b = first_cmp.get("value_b").and_then(Value::as_f64).expect("value_b");
    let diff = first_cmp.get("signed_diff").and_then(Value::as_f64).expect("signed_diff");
    approx_eq(val_a, 10.0, 1e-12, "F10 value_a must be mean 10.0, not avg(10,2,6)=6.0");
    approx_eq(val_b, 4.0, 1e-12, "F10 value_b must be mean 4.0, not avg(4,1,6)=3.667");
    approx_eq(diff, 6.0, 1e-12, "F10 signed_diff must be +6.0");

    let grp_focus =
        curvebook_engine::services::inspect_document_control_json(session.document(), false, None, Some(&SheetId::new("g-grp-f10")), false)
            .expect("inspect g-grp-f10");
    let grp_cap = grp_focus.get("caption").and_then(Value::as_str).expect("grp caption");
    assert!(grp_cap.contains("Treated (n = 2 summary entries)."), "MeanSdN Grouped caption must count 2 entries, not 6: {grp_cap}");
    let exact_vals = grp_focus.get("exact_values").and_then(Value::as_array).expect("exact_values");
    assert_eq!(exact_vals.len(), 2, "MeanSdN Grouped exact_values must emit only the 2 central means, not SD/N: {exact_vals:?}");

    // F12 checks via `analysis.run` + `graph.create` + `graph.addComparisonBrackets` + `FigureCompanion::build`.
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-f12",
            "source_sheet_id": "col-f12",
            "kind": "one_way_anova",
            "multiplicity": "tukey_hsd",
        }),
    );
    let rs_f12 = session.document().result_sheet(&SheetId::new("res-f12")).unwrap();
    let sig_count = rs_f12.pairwise_comparisons.iter().filter(|p| p.significant).count();
    assert_eq!(sig_count, 1, "precondition: exactly 1 of 3 Tukey pairs must be significant: {:?}", rs_f12.pairwise_comparisons);
    assert_eq!(rs_f12.pairwise_comparisons.len(), 3);

    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-f12", "data_sheet_id": "col-f12", "kind": "column" }));

    // 1. Attach all 3 brackets with hide_if_non_significant = true -> FigureCompanion counts only 1 visible bracket.
    ok_cmd(
        &mut session,
        "graph.addComparisonBrackets",
        json!({
            "sheet_id": "g-f12",
            "result_sheet_id": "res-f12",
            "hide_if_non_significant": true,
        }),
    );
    let gs_hidden = session.document().graph_sheet(&SheetId::new("g-f12")).unwrap();
    let scene_hidden = compile_graph(gs_hidden, session.document()).expect("compile g-f12 hidden");
    let comp_hidden = FigureCompanion::build(gs_hidden, &scene_hidden, session.document(), 1);
    assert!(
        comp_hidden.caption.contains("1 of 3 comparisons shown; significant only"),
        "FigureCompanion must exclude hidden non-significant brackets: {}",
        comp_hidden.caption
    );

    // 2. Replace with a single author-picked bracket -> FigureCompanion honors comparison_selection_rule.
    ok_cmd(
        &mut session,
        "graph.addComparisonBrackets",
        json!({
            "sheet_id": "g-f12",
            "result_sheet_id": "res-f12",
            "clear_existing": true,
            "group_a": 0,
            "group_b": 2,
        }),
    );
    let gs_rule = session.document().graph_sheet(&SheetId::new("g-f12")).unwrap();
    let scene_rule = compile_graph(gs_rule, session.document()).expect("compile g-f12 rule");
    let comp_rule = FigureCompanion::build(gs_rule, &scene_rule, session.document(), 2);
    assert!(
        comp_rule.caption.contains("1 of 3 comparisons shown; author-picked pairs"),
        "FigureCompanion must honor comparison_selection_rule: {}",
        comp_rule.caption
    );
}

#[test]
fn sp_guard_f13_caption_suppresses_unexecuted_adjustment_on_two_cohort_km_and_linear_trend() {
    // 2-cohort SurvivalTable: requesting Tukey HSD executes only a single 2-group log-rank test
    // (no multiplicity-adjusted comparison family).
    let mut surv = SurvivalTable::new(2, 3).unwrap();
    surv.cohorts[0].title = String::from("Arm A");
    surv.cohorts[1].title = String::from("Arm B");
    for (r, t) in [2.0, 5.0, 8.0].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
        surv.cohorts[1].cells[r][0] = Cell::number(if r == 2 { 0.0 } else { 1.0 });
    }

    // 3-group ColumnTable: LinearTrend is a single 1-df orthogonal contrast, not a multiplicity adjustment.
    let col = col_sheet(
        "col-f13",
        "DoseTrend",
        &[("Low", &[10.0, 11.0, 12.0, 13.0]), ("Mid", &[14.0, 15.0, 16.0, 17.0]), ("High", &[18.0, 19.0, 20.0, 21.0])],
    );

    let mut doc = ProjectDocument::new("SP Guard F13").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("surv-f13"), "SurvF13", TableArchetype::Survival(surv)).unwrap()).unwrap();
    doc.add_data_sheet(col).unwrap();
    let mut session = Session::from_document(doc);

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-km-f13",
            "source_sheet_id": "surv-f13",
            "kind": "kaplan_meier",
            "multiplicity": "tukey_hsd",
        }),
    );
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-km-f13", "data_sheet_id": "res-km-f13", "kind": "survival" }));
    let km_rep = generate_report_text(&mut session, "res-km-f13", "methods", Some("g-km-f13"));
    let km_cap = km_rep.get("figure_caption").and_then(Value::as_str).expect("2-cohort KM figure_caption");
    assert!(!km_cap.contains("Multiplicity adjustment executed"), "F13: 2-cohort KM caption must suppress ExecutedAdjustment: {km_cap}");
    assert!(!km_cap.contains("Tukey HSD") && !km_cap.contains("Bonferroni"), "F13: 2-cohort KM caption must not name an adjustment: {km_cap}");

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-lt-f13",
            "source_sheet_id": "col-f13",
            "kind": "one_way_anova",
            "multiplicity": "linear_trend",
        }),
    );
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-lt-f13", "data_sheet_id": "col-f13", "kind": "column" }));
    let lt_rep = generate_report_text(&mut session, "res-lt-f13", "methods", Some("g-lt-f13"));
    let lt_cap = lt_rep.get("figure_caption").and_then(Value::as_str).expect("LinearTrend figure_caption");
    assert!(!lt_cap.contains("Multiplicity adjustment executed"), "F13: 1-df LinearTrend caption must suppress ExecutedAdjustment: {lt_cap}");
}

#[test]
fn sp_guard_f15_f16_gap_statistic_se_label_and_raw_poly_identifiability() {
    // F15: Gap statistic XY table (k, Gap, SE).
    let mut xy_gap = XyTable::new(SubcolumnMode::Single, 2, 3).unwrap();
    xy_gap.data_sets[0].title = String::from("Gap");
    xy_gap.data_sets[1].title = String::from("SE");
    for (r, (k, gap, se)) in [(1.0, 0.12, 0.04), (2.0, 0.45, 0.08), (3.0, 0.39, 0.06)].into_iter().enumerate() {
        xy_gap.x_cells[r][0] = Cell::number(k);
        xy_gap.data_sets[0].cells[r][0] = Cell::number(gap);
        xy_gap.data_sets[1].cells[r][0] = Cell::number(se);
    }

    // F16: Rank-deficient raw polynomial design (only 2 distinct offset X values for degree 2).
    let mut xy_poly = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    xy_poly.data_sets[0].title = String::from("Y");
    for (r, (x, y)) in [(1990.0, 1.0), (1990.0, 1.1), (1991.0, 2.0), (1991.0, 2.2)].into_iter().enumerate() {
        xy_poly.x_cells[r][0] = Cell::number(x);
        xy_poly.data_sets[0].cells[r][0] = Cell::number(y);
    }

    let mut doc = ProjectDocument::new("SP Guard F15+F16").unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-f15"), "GapData", TableArchetype::Xy(xy_gap)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-f16"), "RankDefPoly", TableArchetype::Xy(xy_poly)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    // F15: Gap statistic plot point summaries label SE explicitly without bare `±`.
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-f15", "data_sheet_id": "xy-f15", "kind": "gap_statistic" }));
    let gs = session.document().graph_sheet(&SheetId::new("g-f15")).unwrap();
    let scene = compile_graph(gs, session.document()).expect("compile gap statistic scene");
    assert_eq!(scene.plotted_points.len(), 3, "F15: expected 3 gap statistic plotted points");
    for pt in &scene.plotted_points {
        assert!(pt.value_summary.contains("SE ="), "F15: gap statistic summary must label `SE =`: {}", pt.value_summary);
        assert!(!pt.value_summary.contains('±'), "F15: gap statistic summary must not use bare `±`: {}", pt.value_summary);
    }

    // F16: Raw polynomial identifiability checklist states collinearity consequence without prescribing centered_poly.
    ok_cmd(
        &mut session,
        "fit.run",
        json!({
            "sheet_id": "res-f16",
            "source_sheet_id": "xy-f16",
            "kind": "nonlinear",
            "equation_id": "polynomial_2",
        }),
    );
    let rs = session.document().result_sheet(&SheetId::new("res-f16")).unwrap();
    let id_item =
        rs.checklist.iter().find(|c| c.assumption == "Parameter identifiability").expect("F16: expected Parameter identifiability checklist item");
    assert_eq!(id_item.status, ChecklistStatus::Violated, "F16: identifiability item must be Violated: {id_item:?}");
    assert_eq!(id_item.remediation, None, "F16: SP3.3 forbids prescriptive remediation: {id_item:?}");
    let expl = id_item.explanation.to_ascii_lowercase();
    assert!(
        expl.contains("collinear") && expl.contains("ill-conditioned"),
        "F16: must explain basis collinearity/ill-conditioning: {}",
        id_item.explanation
    );
    assert!(!expl.contains("centered_poly") && !expl.contains("consider"), "F16: SP3.3 forbids prescribing centered_poly: {}", id_item.explanation);

    let insp = curvebook_engine::services::inspect_document_control_json(session.document(), false, None, Some(&SheetId::new("res-f16")), true)
        .expect("inspect res-f16");
    let entries = insp.get("checklist_entries").and_then(Value::as_array).expect("checklist_entries");
    assert!(
        entries.iter().any(|e| {
            e.get("assumption").and_then(Value::as_str) == Some("Parameter identifiability")
                && e.get("remediation").is_none_or(Value::is_null)
                && e.get("explanation").and_then(Value::as_str).is_some_and(|s| !s.contains("centered_poly"))
        }),
        "F16: inspect must surface identifiability checklist without centered_poly recommendation: {entries:?}"
    );
}

#[test]
fn guard_f7_recalculated_legacy_result_stamps_current_producer_and_preserves_advisory_origin() {
    use curvebook_doc::{LegacyAdvisoryOrigin, ProducerRevision};
    use curvebook_engine::{ProvenanceCertainty, assess_result_producer_provenance, audit_project, current_producer_revision};

    let mut doc = ProjectDocument::new("SP Guard F7").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col.data_sets[0].title = String::from("Group A");
    col.data_sets[1].title = String::from("Group B");
    for (r, (a, b)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 4.0)].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(a);
        col.data_sets[1].cells[r][0] = Cell::number(b);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("col-f7"), "Groups", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-f7",
            "source_sheet_id": "col-f7",
            "kind": "unpaired_t",
        }),
    );

    let old_rev = ProducerRevision::new("0.3.0", 12, None);
    let current = current_producer_revision();
    let mut doc = session.document().clone();
    doc.result_sheet_mut(&SheetId::new("res-f7")).unwrap().producer_revision = Some(old_rev.clone());
    let mut session = Session::from_document(doc);

    // Live edit updates estimate and stamps current producer_revision while preserving legacy_advisory_origin.
    ok_cmd(&mut session, "table.setCells", json!({ "sheet_id": "col-f7", "start_row": 0, "start_col": 0, "rows": [[10.0]] }));
    let rs_edited = session.document().result_sheet(&SheetId::new("res-f7")).unwrap();
    assert_eq!(rs_edited.producer_revision.as_ref(), Some(&current), "F7: live edit must stamp current producer_revision");
    assert_eq!(
        rs_edited.legacy_advisory_origin.as_ref(),
        Some(&LegacyAdvisoryOrigin::Confirmed { revision: old_rev.clone() }),
        "F7: live edit must preserve Confirmed legacy_advisory_origin"
    );
    let assess_edited = assess_result_producer_provenance(rs_edited);
    assert_eq!(assess_edited.producer_revision.as_ref(), Some(&current));
    assert_eq!(assess_edited.advisories.len(), 1);
    assert_eq!(assess_edited.advisories[0].certainty, ProvenanceCertainty::ConfirmedFromProducerRevision);
    assert!(audit_project(session.document()).findings.iter().any(|f| f.rule_id == "AUDIT-16" && f.sheet_id == "res-f7"));

    // Explicit `project.recalculate` keeps current producer_revision and legacy_advisory_origin.
    ok_cmd(&mut session, "project.recalculate", json!({ "sheet_id": "res-f7" }));
    let rs_recalc = session.document().result_sheet(&SheetId::new("res-f7")).unwrap();
    assert_eq!(rs_recalc.producer_revision.as_ref(), Some(&current));
    assert_eq!(rs_recalc.legacy_advisory_origin.as_ref(), Some(&LegacyAdvisoryOrigin::Confirmed { revision: old_rev }));

    // Confirming settings via `analysis.updateParams` clears legacy_advisory_origin and AUDIT-16.
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-f7" }));
    let rs_confirmed = session.document().result_sheet(&SheetId::new("res-f7")).unwrap();
    assert_eq!(rs_confirmed.producer_revision.as_ref(), Some(&current));
    assert_eq!(rs_confirmed.legacy_advisory_origin, None);
    assert!(!audit_project(session.document()).findings.iter().any(|f| f.rule_id == "AUDIT-16" && f.sheet_id == "res-f7"));
}
