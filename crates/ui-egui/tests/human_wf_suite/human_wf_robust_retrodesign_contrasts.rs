#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

//! Five-stage human-path workflow tests covering trimmed means & Yuen tests (`R26.13`),
//! robust spread / Harrell–Davis quantiles / shift function (`R26.14`), Gelman–Carlin
//! design analysis / retrodesign + companion graph (`R26.15`), and direct curve parameter
//! contrasts (`R26.16`) via desktop GUI modals (`R26.19`).

use curvebook_doc::{
    AnalysisKind, CurveContrastAdjustment, CurveContrastFamily, CurveParameterContrastSpec, DataSheet, DescriptiveMetricVisibility, DescriptiveSpec,
    MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, PairedTrimmedEstimand, PowerAnalysisSpec, PowerEffectSpec,
    PowerSolveTarget, PowerTailMode, PowerTestFamily, QuantileEstimator, SubcolumnMode, TableArchetype, TwoGroupMethod, TwoGroupSpec, XyTable,
};
use curvebook_engine::Session;
use serde_json::{Value, json};

use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::inspect::ScreenshotRegionTarget;

use crate::human_wf_common::{
    TestRes, ensure,
    workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun},
};

fn widget_enabled(run: &WorkflowRun, wid: &str) -> Result<bool, String> {
    run.frame_meta().find_by_widget_id(wid).map(|n| n.enabled).ok_or_else(|| format!("missing widget `{wid}`"))
}

fn maybe_capture_shot(run: &mut WorkflowRun, slug: &str) -> TestRes {
    let Ok(dir) = std::env::var("CB_ROBUST_GUI_SCREENSHOT_DIR") else {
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

#[test]
fn wf_human_descriptive_trimmed_mean_robust_spread_and_harrell_davis() -> TestRes {
    let mut run = WorkflowRun::start("WF-DESC-ROBUST");

    // Stage 1 (Create): Column table via Welcome Hub.
    let ds_id = run.create_table_via_welcome("welcome.arch.column", "Assay Distribution", &[])?;

    // Stage 2 (Enter): Populate asymmetric / heavy-tailed values across two columns.
    let col_a = [10.2, 11.4, 12.1, 12.8, 13.5, 14.2, 15.0, 16.3, 18.7, 42.5];
    let col_b = [20.1, 21.0, 21.8, 22.4, 23.1, 24.5, 25.0, 26.2, 29.4, 61.0];
    run.enter_column_title(0, "Control")?;
    run.enter_column_title(1, "Treated")?;
    for (r, (&a, &b)) in col_a.iter().zip(col_b.iter()).enumerate() {
        run.enter_grid_cell(r, 0, 0, &a.to_string())?;
        run.enter_grid_cell(r, 1, 0, &b.to_string())?;
    }

    // Stage 3 (Configure): Search Analyze by Harrell-Davis keyword -> Descriptive Stats -> Cmd+T.
    let rs_id = run.run_analyze_entry("Harrell-Davis", "analyze.entry.stats.descriptive")?;
    run.select_sheet(&rs_id)?;
    run.open_cmd_t()?;

    let anchor_pt = run.widget_center("edit.desc.normality_only")?;
    run.wheel_until_visible(anchor_pt, egui::vec2(0.0, -200.0), "edit.desc.more_metrics_toggle", 12)?;
    run.click("edit.desc.more_metrics_toggle")?;
    run.wheel_until_visible(anchor_pt, egui::vec2(0.0, -200.0), "edit.desc.metric.robust_spread", 12)?;
    run.click("edit.desc.metric.robust_spread")?;
    run.wheel_until_visible(anchor_pt, egui::vec2(0.0, -200.0), "edit.desc.metric.trimmed_mean", 12)?;
    run.click("edit.desc.metric.trimmed_mean")?;
    run.wheel_until_visible(anchor_pt, egui::vec2(0.0, -200.0), "edit.desc.trim_percent", 12)?;
    run.replace_textbox("edit.desc.trim_percent", "10")?;
    run.wheel_until_visible(anchor_pt, egui::vec2(0.0, -200.0), "edit.desc.quantile.harrell_davis", 12)?;
    run.click("edit.desc.quantile.harrell_davis")?;

    let rs_label =
        run.frame_meta().find_by_widget_id("edit.desc.metric.robust_spread").ok_or("missing edit.desc.metric.robust_spread")?.label.clone();
    ensure(rs_label.contains("data spread"), format!("robust spread checkbox must explicitly label metrics as data spread, got `{rs_label}`"))?;
    maybe_capture_shot(&mut run, "descriptive_robust_light")?;
    run.commit_modal_ok()?;

    // Verify wired spec on ResultSheet.
    {
        let rs = run.document().result_sheet(&rs_id).ok_or("missing descriptive result sheet")?;
        let AnalysisKind::DescriptiveStats(ds) = &rs.analysis.kind else {
            return Err(String::from("expected DescriptiveStats analysis"));
        };
        ensure(ds.visible_metrics.robust_spread, "expected robust_spread=true")?;
        ensure(ds.visible_metrics.trimmed_mean, "expected trimmed_mean=true")?;
        ensure((ds.trim_proportion - 0.10).abs() < 1e-12, format!("expected trim_proportion=0.10, got {}", ds.trim_proportion))?;
        ensure(ds.quantile_estimator == QuantileEstimator::HarrellDavis, "expected HarrellDavis quantile estimator")?;
    }

    // Stage 4 (Verify): Compare GUI scalars against headless Session oracle.
    let vm = DescriptiveMetricVisibility { robust_spread: true, trimmed_mean: true, ..DescriptiveMetricVisibility::default_for_new_analysis() };
    let ref_desc = DescriptiveSpec {
        visible_metrics: vm,
        trim_proportion: 0.10,
        quantile_estimator: QuantileEstimator::HarrellDavis,
        ..DescriptiveSpec::for_new_analysis()
    };
    let rows_data: Vec<Vec<f64>> = col_a.iter().zip(col_b.iter()).map(|(&a, &b)| vec![a, b]).collect();
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), move |sess| {
            let ds_out = exec(sess, "sheet.createData", json!({ "kind": "Column", "title": "Ref Desc", "cols": 2, "rows": 10 }))?;
            let ref_ds_id = payload_sheet_id(&ds_out)?;
            exec(sess, "table.setTitles", json!({ "sheet_id": &ref_ds_id, "titles": ["Control", "Treated"] }))?;
            exec(sess, "table.setCells", json!({ "sheet_id": &ref_ds_id, "rows": rows_data }))?;
            exec(sess, "analysis.run", json!({ "source_sheet_id": &ref_ds_id, "kind": AnalysisKind::DescriptiveStats(ref_desc) }))?;
            Ok(())
        })
        .scalar("TrimmedMean", Some(0), 1e-9, 1e-9)
        .scalar("TrimmedMean", Some(1), 1e-9, 1e-9)
        .scalar("MadScaled", Some(0), 1e-9, 1e-9)
        .scalar("RobustSn", Some(0), 1e-9, 1e-9)
        .scalar("RobustQn", Some(0), 1e-9, 1e-9)
        .scalar("Median", Some(0), 1e-9, 1e-9),
    )?;

    // Stage 5 (LiveEdit): Edit an interior value in Control and assert TrimmedMean updates cleanly.
    run.live_edit(LiveEditTarget::sheet_grid_cell(ds_id, 4, 0, 0, "19.5"), LiveEditExpectation::scalar_changed(rs_id, "TrimmedMean", Some(0), 0.1))?;
    run.finish()
}

#[test]
fn wf_human_two_group_paired_yuen_and_one_way_trimmed_anova() -> TestRes {
    let mut run = WorkflowRun::start("WF-YUEN-TRIM-ANOVA");

    // Stage 1 (Create): 3-column table via Welcome Hub (default Column table has 3 columns).
    let ds_id = run.create_table_via_welcome("welcome.arch.column", "Dose Groups", &[])?;

    // Stage 2 (Enter): Populate 3 columns x 10 matched rows.
    let col_a = [10.0, 11.2, 12.1, 12.5, 13.0, 13.8, 14.1, 14.9, 15.5, 32.0];
    let col_b = [14.1, 15.0, 15.8, 16.4, 17.2, 18.0, 18.6, 19.3, 20.1, 41.0];
    let col_c = [21.0, 22.3, 23.1, 24.0, 24.8, 25.2, 26.0, 26.9, 27.5, 55.0];
    run.enter_column_title(0, "Baseline")?;
    run.enter_column_title(1, "Low Dose")?;
    run.enter_column_title(2, "High Dose")?;
    for r in 0..10 {
        run.enter_grid_cell(r, 0, 0, &col_a[r].to_string())?;
        run.enter_grid_cell(r, 1, 0, &col_b[r].to_string())?;
        run.enter_grid_cell(r, 2, 0, &col_c[r].to_string())?;
    }

    // Stage 3a (Configure Two-Group Paired Yuen): Search "Yuen" in Analyze -> open Cmd+T.
    let tg_id = run.run_analyze_entry("Yuen", "analyze.entry.stats.two_group")?;
    run.select_sheet(&tg_id)?;
    run.open_cmd_t()?;

    run.click("edit.tg.more_methods_toggle")?;
    let tg_anchor = run.widget_center("edit.tg.welch_t")?;
    run.wheel_until_visible(tg_anchor, egui::vec2(0.0, -200.0), "edit.tg.shift_function", 12)?;
    run.click("edit.tg.shift_function")?;
    run.wheel_until_visible(tg_anchor, egui::vec2(0.0, -180.0), "edit.tg.shift_function.note", 10)?;
    ensure(run.frame_meta().find_by_widget_id("edit.tg.shift_function.note").is_some(), "ShiftFunction must render decile/bootstrap guidance note")?;

    run.wheel_until_visible(tg_anchor, egui::vec2(0.0, 180.0), "edit.tg.paired_yuen_t", 10)?;
    run.click("edit.tg.paired_yuen_t")?;
    run.wheel_until_visible(tg_anchor, egui::vec2(0.0, -180.0), "edit.tg.trim_percent", 10)?;
    run.replace_textbox("edit.tg.trim_percent", "15")?;
    run.wheel_until_visible(tg_anchor, egui::vec2(0.0, -180.0), "edit.tg.paired_estimand.marginal", 10)?;
    run.click("edit.tg.paired_estimand.marginal")?;
    maybe_capture_shot(&mut run, "two_group_paired_yuen_light")?;
    run.commit_modal_ok()?;

    // Stage 4a (Verify Two-Group Paired Yuen): Cross-check against headless Session oracle.
    let ref_tg = TwoGroupSpec {
        method: TwoGroupMethod::PairedYuenT,
        trim_proportion: 0.15,
        paired_trimmed_estimand: PairedTrimmedEstimand::MarginalTrimmedMeans,
        ..TwoGroupSpec::default()
    };
    let rows_3col: Vec<Vec<f64>> = (0..10).map(|r| vec![col_a[r], col_b[r], col_c[r]]).collect();
    let rows_3col_tg = rows_3col.clone();
    run.verify_reference(
        ReferenceSpec::for_result(tg_id.clone(), move |sess| {
            let ds_out = exec(sess, "sheet.createData", json!({ "kind": "Column", "title": "Ref Yuen", "cols": 3, "rows": 10 }))?;
            let ref_ds_id = payload_sheet_id(&ds_out)?;
            exec(sess, "table.setTitles", json!({ "sheet_id": &ref_ds_id, "titles": ["Baseline", "Low Dose", "High Dose"] }))?;
            exec(sess, "table.setCells", json!({ "sheet_id": &ref_ds_id, "rows": rows_3col_tg }))?;
            exec(sess, "analysis.run", json!({ "source_sheet_id": &ref_ds_id, "kind": AnalysisKind::TwoGroupComparison(ref_tg) }))?;
            Ok(())
        })
        .scalar("TrimProportion", None, 1e-12, 1e-12)
        .scalar("TStatistic", None, 1e-9, 1e-9)
        .scalar("PValue", None, 1e-9, 1e-9)
        .scalar("PairedTrimmedEstimandCode", None, 0.0, 0.0),
    )?;

    // Stage 3b (Configure One-Way ANOVA Trimmed Means): Switch to data sheet -> search "trimmed means".
    run.select_sheet(&ds_id)?;
    let anova_id = run.run_analyze_entry("trimmed means", "analyze.entry.stats.one_way_anova")?;
    run.select_sheet(&anova_id)?;
    run.open_cmd_t()?;

    run.click("edit.anova.trimmed")?;
    ensure(!widget_enabled(&run, "edit.anova.lognormal")?, "Lognormal must be disabled when Trimmed Means ANOVA is selected")?;
    run.replace_textbox("edit.anova.trim_percent", "15")?;
    maybe_capture_shot(&mut run, "anova_trimmed_means_light")?;
    run.commit_modal_ok()?;

    // Stage 4b (Verify One-Way Trimmed Means ANOVA): Cross-check against headless Session oracle.
    let ref_anova = OneWayAnovaSpec {
        method: OneWayMethod::TrimmedMeansAnova,
        trim_proportion: 0.15,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::default()
    };
    run.verify_reference(
        ReferenceSpec::for_result(anova_id.clone(), move |sess| {
            let ds_out = exec(sess, "sheet.createData", json!({ "kind": "Column", "title": "Ref Trimmed ANOVA", "cols": 3, "rows": 10 }))?;
            let ref_ds_id = payload_sheet_id(&ds_out)?;
            exec(sess, "table.setTitles", json!({ "sheet_id": &ref_ds_id, "titles": ["Baseline", "Low Dose", "High Dose"] }))?;
            exec(sess, "table.setCells", json!({ "sheet_id": &ref_ds_id, "rows": rows_3col }))?;
            exec(sess, "analysis.run", json!({ "source_sheet_id": &ref_ds_id, "kind": AnalysisKind::OneWayAnova(ref_anova) }))?;
            Ok(())
        })
        .scalar("TrimmedAnovaF", None, 1e-9, 1e-9)
        .scalar("P value", None, 1e-9, 1e-9)
        .scalar("TrimProportion", None, 1e-12, 1e-12),
    )?;

    // Stage 5 (LiveEdit): Mutate an interior observation and verify TrimmedAnovaF updates live.
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(ds_id, 4, 2, 0, "40.0"),
        LiveEditExpectation::scalar_changed(anova_id, "TrimmedAnovaF", None, 0.05),
    )?;
    run.finish()
}

#[test]
fn wf_human_power_studio_retrodesign_and_companion_graph() -> TestRes {
    let mut run = WorkflowRun::start("WF-POWER-RETRODESIGN");

    // Stage 1 & 2 (Create + Configure via Power & Sample Size Studio):
    run.open_power_wizard()?;
    ensure(matches!(run.active_dialog(), ActiveDialog::PowerAndSampleSize), "expected PowerAndSampleSize dialog")?;
    run.click("power.family.two_sample_t")?;
    run.power_wizard_next()?;
    run.replace_textbox("power.pilot.std.input", "0.80")?;
    run.power_wizard_stage(4)?;

    // Open Stage 4 Design Analysis (Retrodesign) tab and configure assumed true effect + source.
    run.click("power.tab.retrodesign")?;
    run.click("power.retrodesign.enable")?;
    ensure(
        run.frame_meta().find_by_widget_id("power.retrodesign.empty_prompt").is_some(),
        "enabling retrodesign without an assumed true effect must show calm guidance prompt",
    )?;
    run.replace_textbox("power.retrodesign.assumed_effect", "0.25")?;
    run.replace_textbox("power.retrodesign.source", "Published meta-analysis")?;

    // Verify live readouts (tab + sidebar) and companion graph are present.
    let type_s_val =
        run.frame_meta().find_by_widget_id("power.retrodesign.readout.type_s").ok_or("missing retrodesign Type S readout")?.label.clone();
    let exag_val =
        run.frame_meta().find_by_widget_id("power.retrodesign.readout.exaggeration").ok_or("missing retrodesign exaggeration readout")?.label.clone();
    ensure(type_s_val.contains('%'), format!("expected percentage Type S readout, got `{type_s_val}`"))?;
    ensure(exag_val.contains('\u{00d7}'), format!("expected multiplier exaggeration readout, got `{exag_val}`"))?;
    ensure(run.frame_meta().find_by_widget_id("power.sidebar.retrodesign.type_s").is_some(), "missing sidebar Type S readout")?;
    ensure(run.frame_meta().find_by_widget_id("power.sidebar.retrodesign.exaggeration").is_some(), "missing sidebar exaggeration readout")?;

    let retro_anchor = run.widget_center("power.retrodesign.enable")?;
    run.wheel_until_visible(retro_anchor, egui::vec2(0.0, -220.0), "power.retrodesign.graph", 12)?;
    run.hover("power.retrodesign.graph")?;
    let graph_meta = run.frame_meta().find_by_widget_id("power.retrodesign.graph").ok_or("missing power.retrodesign.graph")?;
    let curve_pts = graph_meta.value.as_ref().and_then(|v| v.get("curve_points")).and_then(|v| v.as_u64()).unwrap_or(0);
    ensure(curve_pts >= 5, format!("companion retrodesign graph must plot curve sweep points, got {curve_pts}"))?;

    // Toggle X-axis to Sample size (N) and back to Power, then capture Light screenshot showing inputs, readouts, and full companion graph.
    run.click("power.retrodesign.xaxis.n")?;
    run.click("power.retrodesign.xaxis.power")?;
    maybe_capture_shot(&mut run, "power_studio_retrodesign_light")?;

    let eff_val = run
        .app()
        .canvas_dialogs
        .power_wizard
        .derived_standardized_effect()
        .or(run.app().canvas_dialogs.power_wizard.standardized_effect)
        .ok_or("missing standardized effect")?;
    let alpha_val = run.app().canvas_dialogs.power_wizard.alpha;
    let target_power_val = run.app().canvas_dialogs.power_wizard.target_power;
    let rs_id = run.power_wizard_create()?;

    // Stage 4 (Verify): Compare GUI retrodesign scalars against headless Session oracle.
    let ref_spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::TwoSided,
        alpha: alpha_val,
        target_power: Some(target_power_val),
        effect: PowerEffectSpec::Standardized(eff_val),
        assumed_true_effect: Some(0.25),
        assumed_effect_source: Some(String::from("Published meta-analysis")),
        ..PowerAnalysisSpec::default()
    };
    let ref_power_xy =
        DataSheet::new("ref-power-retro", "Ref Power XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).map_err(|e| e.to_string())?))
            .map_err(|e| e.to_string())?;
    let power_kind = serde_json::to_value(AnalysisKind::PowerAnalysis(ref_spec)).map_err(|e| e.to_string())?;
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), move |sess| {
            sess.execute("analysis.run", json!({ "source_sheet_id": "ref-power-retro", "kind": power_kind })).map(|_| ()).map_err(|e| e.to_string())
        })
        .with_reference_sheet(ref_power_xy)?
        .scalar("AssumedTrueEffect", None, 1e-12, 1e-12)
        .scalar("DesignPower", None, 1e-9, 1e-9)
        .scalar("TypeSErrorRate", None, 1e-9, 1e-9)
        .scalar("ExaggerationRatio", None, 1e-9, 1e-9),
    )?;

    // Stage 5 (LiveEdit): Re-open Cmd+T on the Power ResultSheet and update assumed true effect -> ExaggerationRatio changes.
    run.live_edit(
        LiveEditTarget::gui(|run| {
            run.open_cmd_t()?;
            run.power_wizard_stage(4)?;
            run.click("power.tab.retrodesign")?;
            run.replace_textbox("power.retrodesign.assumed_effect", "0.50")?;
            run.commit_modal_ok()?;
            Ok(())
        }),
        LiveEditExpectation::scalar_changed(rs_id, "ExaggerationRatio", None, 0.05),
    )?;
    run.finish()
}

#[test]
fn wf_human_fit_compare_parameter_contrasts() -> TestRes {
    let mut run = WorkflowRun::start("WF-FIT-CONTRASTS");

    // Stage 1 (Create): 3-dataset XY table via Welcome Hub.
    let ds_id = run.create_table_via_welcome("welcome.arch.xy", "Dose Response Contrasts", &["welcome.stepper.cols.inc"])?;

    // Stage 2 (Enter): Populate 3 dose-response curves (Vehicle, Drug A, Drug B) with distinct LogEC50.
    let xs = [-9.0_f64, -8.0, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let log_ec50s = [-6.0_f64, -7.0, -5.5];
    run.enter_column_title(0, "Vehicle")?;
    run.enter_column_title(1, "Drug A")?;
    run.enter_column_title(2, "Drug B")?;
    let mut ref_rows: Vec<Vec<f64>> = Vec::with_capacity(xs.len());
    for (r, &x) in xs.iter().enumerate() {
        run.enter_x_cell(r, 0, &x.to_string())?;
        let mut row_vals = Vec::with_capacity(3);
        for (c, &ec50) in log_ec50s.iter().enumerate() {
            let y = 100.0 / (1.0 + 10.0_f64.powf(ec50 - x));
            let y_round = (y * 100.0).round() / 100.0;
            run.enter_grid_cell(r, c, 0, &format!("{y_round:.2}"))?;
            row_vals.push(y_round);
        }
        ref_rows.push(row_vals);
    }

    // Stage 3 (Configure): Search "parameter contrast" -> Nonlinear Fit -> Compare tab -> enable contrasts.
    let rs_id = run.run_analyze_entry("parameter contrast", "analyze.entry.fit.nonlinear")?;
    run.select_sheet(&rs_id)?;
    run.open_cmd_t()?;
    run.click("fit.tab.compare")?;

    let cmp_anchor = run.widget_center("fit.cmp.none")?;
    run.wheel_until_visible(cmp_anchor, egui::vec2(0.0, -220.0), "fit.cmp.contrast.enable", 12)?;
    run.click("fit.cmp.contrast.enable")?;
    run.wheel_until_visible(cmp_anchor, egui::vec2(0.0, -220.0), "fit.cmp.contrast.control_dataset", 12)?;
    ensure(!widget_enabled(&run, "fit.cmp.contrast.control_dataset")?, "control dataset picker must be disabled under AllPairs")?;
    run.click("fit.cmp.contrast.family.vs_control")?;
    ensure(widget_enabled(&run, "fit.cmp.contrast.control_dataset")?, "control dataset picker must be enabled under VsControl")?;
    run.wheel_until_visible(cmp_anchor, egui::vec2(0.0, -220.0), "fit.cmp.contrast.adj.bh_fdr", 12)?;
    run.click("fit.cmp.contrast.adj.bh_fdr")?;
    maybe_capture_shot(&mut run, "fit_compare_contrasts_light")?;
    run.commit_modal_ok()?;

    // Verify wired spec & emitted curve_parameter_contrasts tab.
    {
        let rs = run.document().result_sheet(&rs_id).ok_or("missing fit result sheet")?;
        let AnalysisKind::NonlinearRegression(nl) = &rs.analysis.kind else {
            return Err(String::from("expected NonlinearRegression analysis"));
        };
        let pc = nl.parameter_contrasts.as_ref().ok_or("expected parameter_contrasts=Some")?;
        ensure(pc.family == CurveContrastFamily::VsControl { control_dataset_index: 0 }, format!("unexpected contrast family: {:?}", pc.family))?;
        ensure(pc.adjustment == CurveContrastAdjustment::BenjaminiHochbergFdr, format!("unexpected adjustment: {:?}", pc.adjustment))?;
        let tab = rs.tabs.iter().find(|t| t.id == "curve_parameter_contrasts").ok_or("missing curve_parameter_contrasts tab")?;
        ensure(!tab.rows.is_empty(), "curve_parameter_contrasts tab must contain pairwise contrast rows")?;
    }

    // Stage 4 (Verify): Compare fitted LogEC50 scalars against headless Session oracle.
    let ref_nl = NonlinearFitSpec {
        parameter_contrasts: Some(CurveParameterContrastSpec {
            family: CurveContrastFamily::VsControl { control_dataset_index: 0 },
            adjustment: CurveContrastAdjustment::BenjaminiHochbergFdr,
            prefer_profile_ci: true,
            ..CurveParameterContrastSpec::default()
        }),
        ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
    };
    let xs_vec = xs.to_vec();
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), move |sess| {
            let ds_out = exec(sess, "sheet.createData", json!({ "kind": "Xy", "title": "Ref Contrasts", "cols": 3, "rows": 8 }))?;
            let ref_ds_id = payload_sheet_id(&ds_out)?;
            exec(sess, "table.setTitles", json!({ "sheet_id": &ref_ds_id, "titles": ["Vehicle", "Drug A", "Drug B"] }))?;
            exec(sess, "table.setXCells", json!({ "sheet_id": &ref_ds_id, "values": xs_vec }))?;
            exec(sess, "table.setCells", json!({ "sheet_id": &ref_ds_id, "rows": ref_rows }))?;
            exec(sess, "analysis.run", json!({ "source_sheet_id": &ref_ds_id, "kind": AnalysisKind::NonlinearRegression(Box::new(ref_nl)) }))?;
            Ok(())
        })
        .scalar("LogEC50", Some(0), 1e-4, 1e-4)
        .scalar("LogEC50", Some(1), 1e-4, 1e-4)
        .scalar("LogEC50", Some(2), 1e-4, 1e-4),
    )?;

    // Stage 5 (LiveEdit): Shift Drug A midpoint response and assert LogEC50 recalculates cleanly.
    run.live_edit(LiveEditTarget::sheet_grid_cell(ds_id, 2, 1, 0, "15.0"), LiveEditExpectation::scalar_changed(rs_id, "LogEC50", Some(1), 0.02))?;
    run.finish()
}
