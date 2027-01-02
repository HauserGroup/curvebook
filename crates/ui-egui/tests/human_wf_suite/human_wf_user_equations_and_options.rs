#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

//! Five-stage human-path workflow tests covering User Equation Library, relational parameter
//! constraints, and Survival / Factorial / PCA / Clustering modal options.

use curvebook_doc::{
    AnalysisKind, ClusterDirection, FactorialAnovaSpec, FactorialComparisonFamilyMode, KMeansAlgorithm, MultiplicityMethod, MultiplicitySpec,
    MultivariateSpec, NonlinearFitSpec, PcaRetentionRule, RelationalConstraint, RelationalConstraintOp, RepeatedMeasuresDesign, SheetId,
    SurvivalAnalysisSpec, SurvivalOtherValuePolicy,
};
use curvebook_engine::Session;
use curvebook_testkit::wf_datasets;
use serde_json::{Value, json};

use curvebook_ui_egui::inspect::ScreenshotRegionTarget;

use crate::human_wf_common::{
    TestRes, ensure,
    workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun},
};

fn maybe_capture_shot(run: &mut WorkflowRun, slug: &str) -> TestRes {
    let Ok(dir) = std::env::var("CB_R34_13_SCREENSHOT_DIR") else {
        return Ok(());
    };
    if dir.trim().is_empty() {
        return Ok(());
    }
    let out_dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let png = run.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
    std::fs::write(out_dir.join(format!("{slug}.png")), png).map_err(|e| e.to_string())?;
    let entries: Vec<Value> = run
        .frame_meta()
        .entries
        .iter()
        .map(|n| {
            json!({
                "widget_id": n.widget_id,
                "role": n.role,
                "label": n.label,
                "enabled": n.enabled,
                "disabled_reason": n.disabled_reason,
                "ellipsized": n.ellipsized,
                "full_label": n.full_label,
                "value": n.value,
                "z_layer": format!("{:?}", n.z_layer),
            })
        })
        .collect();
    let inspect_json = serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join(format!("{slug}_inspect.json")), inspect_json).map_err(|e| e.to_string())?;
    Ok(())
}

fn exec(sess: &mut Session, cmd: &str, params: Value) -> Result<Value, String> {
    sess.execute(cmd, params).map(|o| o.payload).map_err(|e| format!("{cmd} failed: {e}"))
}

fn payload_sheet_id(payload: &Value) -> Result<String, String> {
    payload["sheet_id"].as_str().map(str::to_owned).ok_or_else(|| format!("missing `sheet_id` in command payload: {payload}"))
}

fn mv_data_tsv(fixture: &wf_datasets::MvFixture) -> String {
    fixture.rows.iter().map(|row| row.iter().map(wf_datasets::MvCellValue::as_token).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n")
}

fn enter_mv_fixture(run: &mut WorkflowRun, fixture: &wf_datasets::MvFixture) -> Result<SheetId, String> {
    let mut extra_clicks = vec!["welcome.stepper.cols.inc"; fixture.columns.len().saturating_sub(3)];
    extra_clicks.extend(std::iter::repeat_n("welcome.stepper.rows.inc", fixture.rows.len().saturating_sub(12)));
    let ds_id = run.create_table_via_welcome("welcome.arch.multiple_variables", fixture.title, &extra_clicks)?;
    run.click("grid.cell.0.0.0")?;
    run.paste_clipboard(&mv_data_tsv(fixture))?;
    for (c, col) in fixture.columns.iter().enumerate() {
        run.enter_column_title(c, col.title)?;
        run.set_mv_role(c, col.role_slug)?;
    }
    Ok(ds_id)
}

fn click_to_select(run: &mut WorkflowRun, wid: &str, desired_selected: bool) -> TestRes {
    let entry = run.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing widget `{wid}`"))?;
    let cur = match entry.value.as_ref() {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => s == "true",
        _ => false,
    };
    if cur != desired_selected {
        run.click(wid)?;
    }
    Ok(())
}

#[test]
fn wf_human_user_equation_library_and_relational_constraints() -> TestRes {
    let workdir = std::env::temp_dir().join(format!("cb_wf_user_eq_lib_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&workdir);
    std::fs::create_dir_all(&workdir).map_err(|e| e.to_string())?;

    let result = (|| -> TestRes {
        let mut run = WorkflowRun::start_with_workdir("WF-EQ-LIB", &workdir)?;

        // Stage 1 (Create): empty UiApp -> XY table via Welcome Hub.
        let ds_id = run.create_table_via_welcome("welcome.arch.xy", "Binding Kinetics", &[])?;

        // Stage 2 (Enter): populate binding curve (X = concentration, Y = binding).
        let xs = [0.5_f64, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
        let ys = [19.8_f64, 33.5, 50.1, 71.2, 83.4, 90.8, 96.1, 98.2];
        for (row, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
            run.enter_x_cell(row, 0, &x.to_string())?;
            run.enter_grid_cell(row, 0, 0, &y.to_string())?;
        }
        run.enter_column_title(0, "Receptor")?;

        // Stage 3 (Configure): Nonlinear Fit -> save custom equation, reload via picker, add relational constraint.
        let rs_id = run.run_analyze_entry("Nonlinear", "analyze.entry.fit.nonlinear")?;
        run.select_sheet(&rs_id)?;
        run.open_cmd_t()?;
        run.click("fit.eq.custom_toggle")?;
        run.click("fit.eq.dsl.explicit")?;
        run.replace_textbox("fit.eq.user.name", "Custom Binding")?;
        run.click("fit.eq.user.save")?;

        // Switch to Built-in library, clone a built-in equation, then switch back to Custom Binding via picker.
        run.click("fit.eq.mode.builtin")?;
        run.click("fit.eq.user.clone_builtin")?;
        run.click("fit.eq.user.picker")?;
        run.click("fit.eq.user.opt.custom_binding")?;
        maybe_capture_shot(&mut run, "r34_13_fit_user_eq_library_light")?;

        // Add relational constraint `Top > Kd` (margin 1.0) on Constrain tab.
        run.click("fit.tab.constraints")?;
        run.click("fit.con.rel.add")?;
        run.replace_textbox("fit.con.rel.0.margin", "1")?;
        maybe_capture_shot(&mut run, "r34_13_fit_relational_constraints_light")?;
        run.commit_modal_ok()?;

        // Verify wired spec on ResultSheet.
        {
            let rs = run.document().result_sheet(&rs_id).ok_or("missing fit result sheet")?;
            let AnalysisKind::NonlinearRegression(nl) = &rs.analysis.kind else {
                return Err(String::from("expected NonlinearRegression analysis"));
            };
            ensure(nl.equation_id == "custom_binding", format!("expected equation_id custom_binding, got {}", nl.equation_id))?;
            ensure(nl.custom_dsl.as_deref() == Some("Y = Top * X / (Kd + X)"), "expected saved custom DSL on result spec")?;
            ensure(nl.relational_constraints.len() == 1, format!("expected 1 relational constraint, got {}", nl.relational_constraints.len()))?;
            let rc = &nl.relational_constraints[0];
            ensure(
                rc.lhs_param == "Top" && rc.op == RelationalConstraintOp::GreaterThan && rc.rhs_param == "Kd" && (rc.margin - 1.0).abs() < 1e-12,
                format!("unexpected relational constraint: {rc:?}"),
            )?;
        }

        // Stage 4 (Verify): cross-check GUI fit scalars against headless Session oracle.
        let oracle_spec = NonlinearFitSpec {
            equation_id: String::from("custom_binding"),
            custom_dsl: Some(String::from("Y = Top * X / (Kd + X)")),
            relational_constraints: vec![RelationalConstraint {
                lhs_param: String::from("Top"),
                op: RelationalConstraintOp::GreaterThan,
                rhs_param: String::from("Kd"),
                margin: 1.0,
            }],
            ..NonlinearFitSpec::new("custom_binding")
        };
        run.verify_reference(
            ReferenceSpec::for_result(rs_id.clone(), move |sess| {
                let ds_out = exec(sess, "sheet.createData", json!({ "kind": "Xy", "title": "Ref Binding", "cols": 1, "rows": 8 }))?;
                let ref_ds_id = payload_sheet_id(&ds_out)?;
                let _ = exec(sess, "table.setXCells", json!({ "sheet_id": ref_ds_id, "values": xs }))?;
                for (r, &y) in ys.iter().enumerate() {
                    let _ = exec(sess, "table.setCell", json!({ "sheet_id": ref_ds_id, "row": r, "col": 0, "subcol": 0, "value": y }))?;
                }
                let _ = exec(
                    sess,
                    "analysis.run",
                    json!({ "source_sheet_id": ref_ds_id, "kind": AnalysisKind::NonlinearRegression(Box::new(oracle_spec)) }),
                )?;
                Ok(())
            })
            .scalar("Top", Some(0), 1e-4, 1e-4)
            .scalar("Kd", Some(0), 1e-4, 1e-4)
            .scalar("R2", None, 1e-5, 1e-5),
        )?;

        // Stage 5 (LiveEdit): perturb a Y value and confirm reactive recompute.
        run.live_edit(LiveEditTarget::sheet_grid_cell(ds_id, 7, 0, 0, "140"), LiveEditExpectation::scalar_changed(rs_id, "Top", Some(0), 1.0))?;

        run.finish()
    })();

    let _ = std::fs::remove_dir_all(&workdir);
    result
}

#[test]
fn wf_human_survival_km_custom_status_coding_and_ratio_median_ci() -> TestRes {
    let mut run = WorkflowRun::start("WF-KM-CODING");

    // Stage 1 & 2 (Create + Enter): MV survival table (0 = event, 1 = censored under reverse-KM).
    let ds_id = run.create_table_via_welcome("welcome.arch.multiple_variables", "Custom Coded Survival", &[])?;
    let tsv = "\
5\t0\tControl
8\t0\tControl
12\t1\tControl
14\t0\tControl
18\t0\tControl
22\t1\tControl
10\t0\tTreated
16\t1\tTreated
20\t0\tTreated
26\t0\tTreated
32\t0\tTreated
35\t1\tTreated";
    run.click("grid.cell.0.0.0")?;
    run.paste_clipboard(tsv)?;
    run.enter_column_title(0, "Time")?;
    run.enter_column_title(1, "Status")?;
    run.enter_column_title(2, "Arm")?;
    run.set_mv_role(0, "continuous")?;
    run.set_mv_role(1, "continuous")?;
    run.set_mv_role(2, "categorical")?;

    // Stage 3 (Configure): KM analysis with reverse-KM codes (event_code=0, censored_code=1), treat_other_as=Censor, ratio_median_ci=true.
    let rs_id = run.run_analyze_entry("Kaplan", "analyze.entry.stats.survival_km")?;
    run.select_sheet(&rs_id)?;
    run.open_cmd_t()?;
    run.click("edit.tab.data")?;
    run.click("edit.km.time.0")?;
    run.click("edit.km.status.1")?;
    click_to_select(&mut run, "edit.km.group.2", true)?;
    run.click("edit.tab.experimental_design")?;
    click_to_select(&mut run, "edit.km.ratio_median_ci", true)?;
    run.replace_textbox("edit.surv.event_code", "0")?;
    run.replace_textbox("edit.surv.censored_code", "1")?;
    run.click("edit.surv.other.censor")?;
    run.commit_modal_ok()?;

    {
        let rs = run.document().result_sheet(&rs_id).ok_or("missing KM result sheet")?;
        ensure(
            matches!(
                &rs.analysis.kind,
                AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                    mv_group_column: Some(2),
                    treat_other_as: SurvivalOtherValuePolicy::Censor,
                    status_codes: Some(sc),
                    ratio_median_ci: true,
                    ..
                }) if matches!(sc.event, Some(curvebook_doc::SurvivalStatusCode::Number(ev)) if (ev - 0.0).abs() < 1e-12)
                    && matches!(sc.censored, Some(curvebook_doc::SurvivalStatusCode::Number(cen)) if (cen - 1.0).abs() < 1e-12)
            ),
            format!("unexpected KM spec: {:?}", rs.analysis.kind),
        )?;
    }

    // Stage 4 (Verify): compare against fresh headless Session oracle.
    let rows_ref = [
        (5.0, 0.0, "Control"),
        (8.0, 0.0, "Control"),
        (12.0, 1.0, "Control"),
        (14.0, 0.0, "Control"),
        (18.0, 0.0, "Control"),
        (22.0, 1.0, "Control"),
        (10.0, 0.0, "Treated"),
        (16.0, 1.0, "Treated"),
        (20.0, 0.0, "Treated"),
        (26.0, 0.0, "Treated"),
        (32.0, 0.0, "Treated"),
        (35.0, 1.0, "Treated"),
    ];
    let oracle_kind = AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: Some(0),
        mv_status_column: Some(1),
        mv_group_column: Some(2),
        treat_other_as: SurvivalOtherValuePolicy::Censor,
        status_codes: Some(curvebook_doc::SurvivalStatusCodes {
            event: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
            censored: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
        }),
        ratio_median_ci: true,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    });
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), move |sess| {
            let ds_out = exec(sess, "sheet.createData", json!({ "kind": "MultipleVariables", "title": "Ref Surv", "cols": 3, "rows": 12 }))?;
            let ref_ds_id = payload_sheet_id(&ds_out)?;
            for (r, &(t, st, arm)) in rows_ref.iter().enumerate() {
                let _ = exec(sess, "table.setCell", json!({ "sheet_id": ref_ds_id, "row": r, "col": 0, "subcol": 0, "value": t }))?;
                let _ = exec(sess, "table.setCell", json!({ "sheet_id": ref_ds_id, "row": r, "col": 1, "subcol": 0, "value": st }))?;
                let _ = exec(sess, "table.setCell", json!({ "sheet_id": ref_ds_id, "row": r, "col": 2, "subcol": 0, "value": arm }))?;
            }
            let _ = exec(sess, "analysis.run", json!({ "source_sheet_id": ref_ds_id, "kind": oracle_kind }))?;
            Ok(())
        })
        .scalar("Log-rank chi-square", None, 1e-6, 1e-6)
        .scalar("Log-rank P value", None, 1e-6, 1e-6)
        .scalar("Median survival ratio (A/B)", None, 1e-6, 1e-6),
    )?;

    // Stage 5 (LiveEdit): change an event row's status to unrecognized code `9` (treated as Censored per treat_other_as=Censor).
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(ds_id, 0, 1, 0, "9"),
        LiveEditExpectation::scalar_changed(rs_id, "Log-rank chi-square", None, 1e-4),
    )?;

    run.finish()
}

#[test]
fn wf_human_pca_retention_and_clustering_wired_options() -> TestRes {
    let mut run = WorkflowRun::start("WF-PCA-CLUST-OPTS");
    let fixture = wf_datasets::clustering_three_clusters();
    let ds_id = enter_mv_fixture(&mut run, &fixture)?;

    // Configure PCA with retention_rule = FixedCount(2) and parallel_analysis_seed = Some(123).
    let pca_id = run.run_analyze_entry("Principal Component", "analyze.entry.stats.pca")?;
    run.select_sheet(&pca_id)?;
    run.open_cmd_t()?;
    run.replace_textbox("edit.pca.parallel_seed", "123")?;
    run.click("edit.pca.retention_rule")?;
    run.click("edit.pca.retention.fixed")?;
    run.commit_modal_ok()?;
    {
        let rs = run.document().result_sheet(&pca_id).ok_or("missing PCA result sheet")?;
        ensure(
            matches!(
                &rs.analysis.kind,
                AnalysisKind::Multivariate(MultivariateSpec::Pca {
                    parallel_analysis_seed: Some(123),
                    retention_rule: PcaRetentionRule::FixedCount(2),
                    ..
                })
            ),
            format!("unexpected PCA spec: {:?}", rs.analysis.kind),
        )?;
    }

    // Configure Clustering with Hartigan-Wong, Rows orientation, cut_height = 2.5, consensus_optimal_k = true, k = 3.
    run.select_sheet(&ds_id)?;
    let cl_id = run.run_analyze_entry("Cluster", "analyze.entry.stats.clustering")?;
    run.select_sheet(&cl_id)?;
    run.open_cmd_t()?;
    run.click("edit.cluster.dir.rows")?;
    run.click("edit.cluster.advanced_toggle")?;
    run.replace_textbox("edit.cluster.cut_height", "2.5")?;
    run.click("edit.cluster.kmeans_alg.hartigan_wong")?;
    run.click("edit.cluster.consensus_optimal_k")?;
    maybe_capture_shot(&mut run, "r34_13_clustering_options_light")?;
    run.commit_modal_ok()?;

    let cl_spec_clone = {
        let rs = run.document().result_sheet(&cl_id).ok_or("missing Clustering result sheet")?;
        ensure(
            matches!(
                &rs.analysis.kind,
                AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                    consensus_optimal_k: true,
                    kmeans_algorithm: KMeansAlgorithm::HartiganWong,
                    cluster_direction: ClusterDirection::Rows,
                    cut_height: Some(h),
                    ..
                }) if (*h - 2.5).abs() < 1e-12
            ),
            format!("unexpected Clustering spec: {:?}", rs.analysis.kind),
        )?;
        rs.analysis.kind.clone()
    };

    // Verify Clustering against fresh headless Session oracle.
    let ref_sheet = fixture.to_data_sheet("ref-cl-ds").map_err(|e| e.to_string())?;
    let ref_ds_id = ref_sheet.id.clone();
    run.verify_reference(
        ReferenceSpec::for_result(cl_id.clone(), move |sess| {
            let _ = exec(sess, "analysis.run", json!({ "source_sheet_id": ref_ds_id.as_str(), "kind": cl_spec_clone }))?;
            Ok(())
        })
        .with_reference_sheet(ref_sheet)?
        .scalar("Mean silhouette", None, 1e-6, 1e-6),
    )?;

    // LiveEdit: shift a feature value and verify reactive recompute.
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(ds_id, 0, 1, 0, "45.0"),
        LiveEditExpectation::scalar_changed(cl_id, "Mean silhouette", None, 1e-4),
    )?;

    run.finish()
}

#[test]
fn wf_human_factorial_anova_family_mode_preselected_and_reml_missing() -> TestRes {
    let mut run = WorkflowRun::start("WF-FAC-FAMILY");

    // Stage 1 & 2 (Create + Enter): Grouped 2x2 table with 3 replicates.
    let ds_id = run.create_table_via_welcome("welcome.arch.grouped", "Two-Way Dose Drug", &["welcome.subcol.raw", "welcome.stepper.cols.dec"])?;
    let tsv = "\
10.2\t11.1\t10.6\t14.5\t15.2\t14.8
18.1\t19.0\t18.4\t28.5\t29.4\t28.9";
    run.click("grid.cell.0.0.0")?;
    run.paste_clipboard(tsv)?;
    run.enter_row_title(0, "Low")?;
    run.enter_row_title(1, "High")?;
    run.enter_column_title(0, "Vehicle")?;
    run.enter_column_title(1, "Drug")?;

    // Stage 3 (Configure): Factorial ANOVA -> toggle fit_reml_on_missing on RM tab + PreselectedPairs on Comparisons tab.
    let rs_id = run.run_analyze_entry("Two-Way", "analyze.entry.stats.factorial_anova")?;
    run.select_sheet(&rs_id)?;
    run.open_cmd_t()?;
    run.click("edit.paired_or_matched")?;
    run.click("edit.tab.repeated_measures")?;
    run.click("edit.fac.rm.row")?;
    run.click("edit.fac.fit_reml_on_missing")?;
    run.click("edit.tab.multiple_comparisons")?;
    run.click("edit.fac.question.all_pairs")?;
    run.click("edit.post_hoc.tukey")?;
    run.click("edit.fac.comparison_family_mode")?;
    run.click("edit.fac.family.preselected")?;
    run.click("edit.fac.preselected.add")?;
    run.commit_modal_ok()?;

    {
        let rs = run.document().result_sheet(&rs_id).ok_or("missing Factorial result sheet")?;
        let AnalysisKind::FactorialAnova(f) = &rs.analysis.kind else {
            return Err(String::from("expected FactorialAnova analysis"));
        };
        ensure(f.repeated_measures == RepeatedMeasuresDesign::RowFactorMatched, "expected RowFactorMatched RM")?;
        ensure(!f.fit_reml_on_missing, "expected fit_reml_on_missing toggled to false")?;
        ensure(
            f.comparison_family_mode == FactorialComparisonFamilyMode::PreselectedPairs,
            format!("expected PreselectedPairs, got {:?}", f.comparison_family_mode),
        )?;
        ensure(f.preselected_pairs == vec![(0, 1), (0, 2)], format!("expected pairs [(0,1),(0,2)], got {:?}", f.preselected_pairs))?;
    }

    // Stage 4 (Verify): compare against fresh headless Session oracle.
    let oracle_fac = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        fit_reml_on_missing: false,
        comparison_family_mode: FactorialComparisonFamilyMode::PreselectedPairs,
        preselected_pairs: vec![(0, 1), (0, 2)],
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
        ..Default::default()
    };
    let rows_vals = [[10.2_f64, 11.1, 10.6, 14.5, 15.2, 14.8], [18.1, 19.0, 18.4, 28.5, 29.4, 28.9]].map(|row| row.map(Some));
    // The family mode only shows in the adjusted P values, so compare those of both preselected pairs.
    let (tab, col) = adjusted_p_location(&run, &rs_id, 2)?;
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), factorial_reference(rows_vals, oracle_fac.clone()))
            .scalar("MS residual", None, 1e-6, 1e-6)
            .tab_cell(tab, 0, col, 1e-9, 1e-6)
            .tab_cell(tab, 1, col, 1e-9, 1e-6),
    )?;

    // Stage 5 (LiveEdit): edit one cell and verify reactive recompute.
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(ds_id.clone(), 1, 1, 0, "40.0"),
        LiveEditExpectation::scalar_changed(rs_id.clone(), "MS residual", None, 1e-2),
    )?;

    // With the REML option back on, a missing cell must give the mixed-model estimates.
    run.select_sheet(&rs_id)?;
    run.open_cmd_t()?;
    run.click("edit.tab.repeated_measures")?;
    run.click("edit.fac.fit_reml_on_missing")?;
    run.commit_modal_ok()?;
    run.select_sheet(&ds_id)?;
    run.click("grid.cell.1.1.2")?;
    run.press_egui_key(egui::Key::Delete, egui::Modifiers::NONE)?;
    let mut with_missing = rows_vals;
    with_missing[1][3] = Some(40.0);
    with_missing[1][5] = None;
    let (tab, col) = adjusted_p_location(&run, &rs_id, 2)?;
    run.verify_reference(
        ReferenceSpec::for_result(rs_id, factorial_reference(with_missing, FactorialAnovaSpec { fit_reml_on_missing: true, ..oracle_fac }))
            .scalar("REML sigma^2 (residual)", None, 1e-6, 1e-6)
            .scalar("REML log-likelihood", None, 1e-6, 1e-6)
            .tab_cell(tab, 0, col, 1e-9, 1e-6)
            .tab_cell(tab, 1, col, 1e-9, 1e-6),
    )?;

    run.finish()
}

/// Build the headless 2x2 reference table (3 replicates, `None` = missing) and run `spec` on it.
fn factorial_reference(rows: [[Option<f64>; 6]; 2], spec: FactorialAnovaSpec) -> impl FnOnce(&mut Session) -> Result<(), String> {
    move |sess| {
        let ds_out = exec(sess, "sheet.createData", json!({ "kind": "Grouped", "title": "Ref Fac", "cols": 2, "rows": 2, "replicates": 3 }))?;
        let ref_ds_id = payload_sheet_id(&ds_out)?;
        for (r, vals) in rows.iter().enumerate() {
            for (i, value) in vals.iter().enumerate().filter_map(|(i, v)| v.map(|v| (i, v))) {
                let _ = exec(sess, "table.setCell", json!({ "sheet_id": ref_ds_id, "row": r, "col": i / 3, "subcol": i % 3, "value": value }))?;
            }
        }
        let _ = exec(sess, "analysis.run", json!({ "source_sheet_id": ref_ds_id, "kind": AnalysisKind::FactorialAnova(spec) }))?;
        Ok(())
    }
}

/// Locate `(tab, column)` of the adjusted *P* values and require exactly `pairs` comparison rows.
fn adjusted_p_location(run: &WorkflowRun, rs_id: &SheetId, pairs: usize) -> Result<(usize, usize), String> {
    let rs = run.document().result_sheet(rs_id).ok_or("missing Factorial result sheet")?;
    let found = rs.tabs.iter().enumerate().find_map(|(t, tab)| {
        let col = tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("adjusted p"))?;
        Some((t, col, tab.rows.len()))
    });
    let (tab, col, rows) = found.ok_or_else(|| {
        format!("no adjusted P column in {:?}", rs.tabs.iter().map(|t| (t.title.as_str(), t.column_headers.clone())).collect::<Vec<_>>())
    })?;
    ensure(rows == pairs, format!("expected {pairs} preselected comparisons, got {rows}"))?;
    Ok((tab, col))
}
