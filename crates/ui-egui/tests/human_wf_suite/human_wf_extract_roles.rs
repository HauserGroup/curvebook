#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

//! Five-stage human-path acceptance workflows for Extract & Rearrange explicit variable roles (`R17.12`).

use curvebook_doc::{
    AnalysisKind, ColumnDesignHint, ExtractColumnRef, ExtractRoleBindings, MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, OneWayAnovaSpec,
    OneWayMethod, ResultSheet, ResultTabKind, SheetId, TableArchetype, TableKind, TransformAnalysisSpec,
};
use curvebook_ui_egui::egui_shell::transform_modals::GroupedSubcolRoleMode;
use serde_json::json;

use crate::common::temp_dir;
use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::human_wf_common::{TestRes, ensure};

fn find_col_in_tab(rs: &ResultSheet, tab_id: &str, col_name: &str) -> Result<(usize, usize), String> {
    let tab_idx = rs.tabs.iter().position(|t| t.id == tab_id).ok_or_else(|| format!("missing tab `{tab_id}` in `{}`", rs.id))?;
    let col_idx =
        rs.tabs[tab_idx].column_headers.iter().position(|h| h == col_name).ok_or_else(|| format!("missing col `{col_name}` in `{tab_id}`"))?;
    Ok((tab_idx, col_idx))
}

fn find_row_col_in_tab(rs: &ResultSheet, tab_id: &str, row_label: &str, col_name: &str) -> Result<(usize, usize, usize), String> {
    let (tab_idx, col_idx) = find_col_in_tab(rs, tab_id, col_name)?;
    let row_idx =
        rs.tabs[tab_idx].row_labels.iter().position(|r| r == row_label).ok_or_else(|| format!("missing row `{row_label}` in `{tab_id}`"))?;
    Ok((tab_idx, row_idx, col_idx))
}

fn create_mv_table_via_welcome(run: &mut WorkflowRun, title: &str, roles: &[&str], col_titles: &[&str], tsv: &str) -> Result<SheetId, String> {
    run.click("welcome.arch.multiple_variables")?;
    for _ in 3..roles.len() {
        run.click("welcome.stepper.cols.inc")?;
    }
    let ds_id = run.create_table_via_welcome("welcome.arch.multiple_variables", title, &[])?;
    run.click("grid.cell.0.0.0")?;
    run.paste_clipboard(tsv)?;
    run.click("mv_formula.role_badge.0")?;
    run.click("mv_formula.role_manage.0")?;
    for (col_idx, &title_text) in col_titles.iter().enumerate() {
        run.click(&format!("mv_formula.vars.col.{col_idx}"))?;
        run.replace_textbox("mv_formula.vars.title_input", title_text)?;
        run.click("mv_formula.vars.meta.apply")?;
        run.click(&format!("mv_formula.vars.role.{}", roles[col_idx]))?;
    }
    run.click("mv_formula.vars.close")?;
    Ok(ds_id)
}

fn pick_extract_role(run: &mut WorkflowRun, slot: &str, opt_suffix: &str) -> TestRes {
    run.click(&format!("edit.transform.extract.role.{slot}"))?;
    run.click(&format!("edit.transform.extract.role.{slot}.opt.{opt_suffix}"))
}

// ============================================================================
// (a) Dose-Response Long Format (Treatment × Concentration × Repeat + Ignored Col -> XY -> 4PL)
// ============================================================================

#[test]
fn extract_roles_dose_response_4pl_workflow() -> TestRes {
    let mut run = WorkflowRun::start("R17.12-A");
    let tsv = "\
Vehicle\t-9\t1\t5.2\tOp1
Vehicle\t-9\t2\t5.8\tOp2
Vehicle\t-8\t1\t6.4\tOp1
Vehicle\t-8\t2\t6.8\tOp2
Vehicle\t-7\t1\t16.8\tOp1
Vehicle\t-7\t2\t17.2\tOp2
Vehicle\t-6\t1\t42.8\tOp1
Vehicle\t-6\t2\t43.2\tOp2
Vehicle\t-5\t1\t53.2\tOp1
Vehicle\t-5\t2\t53.8\tOp2
Vehicle\t-4\t1\t54.7\tOp1
Vehicle\t-4\t2\t54.9\tOp2
Agonist\t-9\t1\t10.1\tOp1
Agonist\t-9\t2\t10.5\tOp2
Agonist\t-8\t1\t10.8\tOp1
Agonist\t-8\t2\t11.1\tOp2
Agonist\t-7\t1\t18.0\tOp1
Agonist\t-7\t2\t18.4\tOp2
Agonist\t-6\t1\t54.8\tOp1
Agonist\t-6\t2\t55.2\tOp2
Agonist\t-5\t1\t91.5\tOp1
Agonist\t-5\t2\t92.1\tOp2
Agonist\t-4\t1\t98.8\tOp1
Agonist\t-4\t2\t99.2\tOp2";

    let mv_ds_id = create_mv_table_via_welcome(
        &mut run,
        "Long Dose Response",
        &["categorical", "continuous", "continuous", "continuous", "label"],
        &["Treatment", "Concentration", "Repeat", "Response", "Operator"],
        tsv,
    )?;

    run.click("toolbar.extract_rearrange")?;
    run.click("edit.transform.target_archetype.xy")?;
    run.click("edit.tab.data_arrangement")?;
    pick_extract_role(&mut run, "x", "1")?;
    pick_extract_role(&mut run, "response", "3")?;
    pick_extract_role(&mut run, "group", "0")?;
    pick_extract_role(&mut run, "replicate", "2")?;

    let preview = run.frame_meta().find_by_widget_id("edit.transform.extract.preview").ok_or("missing preview")?.label.clone();
    ensure(preview.contains("XY") && preview.contains("6 rows"), format!("unexpected XY preview: {preview}"))?;
    let rs_before = run.document().result_sheets.len();
    run.click("modal.ok")?;
    ensure(run.document().result_sheets.len() == rs_before + 1, "expected Extract & Rearrange ResultSheet")?;
    let ext_id = run.document().result_sheets.last().ok_or("missing extract rs")?.id.clone();

    {
        let ext_rs = run.document().result_sheet(&ext_id).ok_or("missing extract rs")?;
        let TableArchetype::Xy(xy) = &ext_rs.analyzable_data.as_ref().ok_or("missing extracted XY table")?.archetype else {
            return Err(String::from("expected XY archetype from Extract & Rearrange"));
        };
        ensure(
            xy.data_sets.len() == 2 && xy.x_cells.len() == 6 && xy.data_sets[0].cells[0].len() == 2,
            format!(
                "expected 6 rows x 2 datasets x 2 replicates, got {}x{}x{}",
                xy.x_cells.len(),
                xy.data_sets.len(),
                xy.data_sets[0].cells[0].len()
            ),
        )?;
    }

    // Cmd+T edit reopen preserves all 4 role bindings.
    run.select_sheet(&ext_id)?;
    run.open_cmd_t()?;
    ensure(
        run.state().views.transform_modals.extract_roles.x == Some(ExtractColumnRef::Name(String::from("Concentration")))
            && run.state().views.transform_modals.extract_roles.response == Some(ExtractColumnRef::Name(String::from("Response")))
            && run.state().views.transform_modals.extract_roles.group == Some(ExtractColumnRef::Name(String::from("Treatment")))
            && run.state().views.transform_modals.extract_roles.replicate == Some(ExtractColumnRef::Name(String::from("Repeat"))),
        "Cmd+T reopen must restore XY role bindings",
    )?;
    run.click("modal.cancel")?;

    // Run 4PL agonist-response fit on the extracted XY result sheet.
    run.select_sheet(&ext_id)?;
    run.click("toolbar.analyze")?;
    run.replace_textbox("analyze.search", "nonlinear")?;
    run.click("analyze.entry.fit.nonlinear")?;
    run.click("modal.ok")?;
    run.click("fit.eq.item.log_agonist_vs_response_4pl")?;
    run.commit_modal_ok()?;
    let fit_id = run.document().result_sheets.last().ok_or("missing 4PL fit result")?.id.clone();

    let ref_mv = run.document().data_sheet(&mv_ds_id).ok_or("missing mv_ds")?.clone();
    let ref_mv_id = ref_mv.id.clone();
    let expected_roles = ExtractRoleBindings {
        x: Some(ExtractColumnRef::Name(String::from("Concentration"))),
        response: Some(ExtractColumnRef::Name(String::from("Response"))),
        group: Some(ExtractColumnRef::Name(String::from("Treatment"))),
        replicate: Some(ExtractColumnRef::Name(String::from("Repeat"))),
        ..Default::default()
    };
    run.verify_reference(
        ReferenceSpec::for_result(fit_id.clone(), move |sess| {
            let sel_kind = serde_json::to_value(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                filter_formula: None,
                target_archetype: TableKind::Xy,
                derived_columns: Vec::new(),
                complete_rows_only: false,
                subject_column: None,
                row_title_column: None,
                contingency_count_column: None,
                include_variable_name_prefixes: false,
                roles: Some(expected_roles),
            }))
            .map_err(|e| e.to_string())?;
            let sel_out = sess
                .execute("analysis.run", json!({ "source_sheet_id": ref_mv_id.as_str(), "kind": sel_kind, "selected_data_sets": [1, 3, 0, 2] }))
                .map_err(|e| e.to_string())?;
            let xy_sid = sel_out.payload["sheet_id"].as_str().ok_or("missing ref extract sheet_id")?;
            let fit_kind = serde_json::to_value(AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
                .map_err(|e| e.to_string())?;
            sess.execute("analysis.run", json!({ "source_sheet_id": xy_sid, "kind": fit_kind })).map_err(|e| e.to_string())?;
            Ok(())
        })
        .with_reference_sheet(ref_mv)?
        .scalar("LogEC50", Some(0), 1e-4, 1e-4)
        .scalar("LogEC50", Some(1), 1e-4, 1e-4),
    )?;

    // Live edit on MV Response cell updates downstream 4PL LogEC50.
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(mv_ds_id.clone(), 16, 3, 0, "48.0"),
        LiveEditExpectation::scalar_changed(fit_id.clone(), "LogEC50", Some(1), 1e-3),
    )?;
    let logec50_after_edit =
        run.document().result_sheet(&fit_id).and_then(|r| r.lookup_scalar("LogEC50", Some(1))).ok_or("missing LogEC50 after edit")?;

    // Undo / Redo reverts and restores downstream fit.
    run.open_menu_and_click("menu.edit", &[], "menu.edit.undo")?;
    let logec50_after_undo =
        run.document().result_sheet(&fit_id).and_then(|r| r.lookup_scalar("LogEC50", Some(1))).ok_or("missing LogEC50 after undo")?;
    ensure((logec50_after_undo - logec50_after_edit).abs() > 1e-3, "undo must revert LogEC50")?;
    run.open_menu_and_click("menu.edit", &[], "menu.edit.redo")?;
    let logec50_after_redo =
        run.document().result_sheet(&fit_id).and_then(|r| r.lookup_scalar("LogEC50", Some(1))).ok_or("missing LogEC50 after redo")?;
    ensure((logec50_after_redo - logec50_after_edit).abs() < 1e-9, "redo must restore LogEC50")?;

    // .curvebook Save & Reopen preserves roles and fit.
    let tmp = temp_dir("r17-12-dose-response")?;
    let archive_path = tmp.path().join("dose_response_extract.curvebook");
    run.script_file_dialog_for("project.save", Some(archive_path.clone()));
    run.open_menu_and_click("menu.file", &[], "menu.project.save")?;
    ensure(archive_path.is_file(), "expected saved .curvebook archive")?;
    run.script_file_dialog_for("project.open", Some(archive_path));
    run.open_menu_and_click("menu.file", &[], "menu.project.open")?;
    run.select_sheet(&ext_id)?;
    run.open_cmd_t()?;
    ensure(
        run.state().views.transform_modals.extract_roles.replicate == Some(ExtractColumnRef::Name(String::from("Repeat"))),
        "reopened .curvebook must preserve replicate role binding",
    )?;
    run.click("modal.cancel")?;
    run.finish()
}

// ============================================================================
// (b) Two-Factor Grouped (Unbalanced Replicates, No Subject -> Two-Way ANOVA)
// ============================================================================

#[test]
fn extract_roles_grouped_two_way_anova_workflow() -> TestRes {
    let mut run = WorkflowRun::start("R17.12-B");
    let tsv = "\
Low\tWT\t82.0
Low\tWT\t84.5
Low\tWT\t81.5
Low\tKO\t70.0
Low\tKO\t72.0
High\tWT\t52.0
High\tWT\t54.0
High\tWT\t50.5
High\tKO\t30.0
High\tKO\t32.5";

    let mv_ds_id = create_mv_table_via_welcome(
        &mut run,
        "Unbalanced Two-Way MV",
        &["categorical", "categorical", "continuous"],
        &["DoseLevel", "Genotype", "Viability"],
        tsv,
    )?;

    run.click("toolbar.extract_rearrange")?;
    run.click("edit.transform.target_archetype.grouped")?;
    run.click("edit.transform.extract.include_prefixes")?;
    run.click("edit.tab.data_arrangement")?;
    pick_extract_role(&mut run, "row_factor", "0")?;
    pick_extract_role(&mut run, "column_factor", "1")?;
    pick_extract_role(&mut run, "response", "2")?;
    run.click("edit.transform.extract.grouped_subcol.none")?;

    let preview = run.frame_meta().find_by_widget_id("edit.transform.extract.preview").ok_or("missing preview")?.label.clone();
    ensure(preview.contains("Grouped") && preview.contains("2 rows"), format!("unexpected Grouped preview: {preview}"))?;
    let rs_before = run.document().result_sheets.len();
    run.click("modal.ok")?;
    ensure(run.document().result_sheets.len() == rs_before + 1, "expected Grouped Extract & Rearrange ResultSheet")?;
    let ext_id = run.document().result_sheets.last().ok_or("missing Grouped extract rs")?.id.clone();

    {
        let ext_rs = run.document().result_sheet(&ext_id).ok_or("missing extract rs")?;
        let TableArchetype::Grouped(grp) = &ext_rs.analyzable_data.as_ref().ok_or("missing extracted Grouped table")?.archetype else {
            return Err(String::from("expected Grouped archetype from Extract & Rearrange"));
        };
        ensure(
            grp.data_sets.len() == 2 && grp.row_titles.len() == 2 && grp.row_titles[0] == "DoseLevel: Low",
            format!("expected 2x2 prefixed Grouped table, got {:?}", grp.row_titles),
        )?;
    }

    run.select_sheet(&ext_id)?;
    run.open_cmd_t()?;
    ensure(
        run.state().views.transform_modals.extract_include_prefixes
            && run.state().views.transform_modals.extract_grouped_subcol_mode == GroupedSubcolRoleMode::None
            && run.state().views.transform_modals.extract_roles.row_factor == Some(ExtractColumnRef::Name(String::from("DoseLevel")))
            && run.state().views.transform_modals.extract_roles.column_factor == Some(ExtractColumnRef::Name(String::from("Genotype")))
            && run.state().views.transform_modals.extract_roles.response == Some(ExtractColumnRef::Name(String::from("Viability"))),
        "Cmd+T must restore Grouped role bindings and prefix option",
    )?;
    run.click("modal.cancel")?;

    run.select_sheet(&ext_id)?;
    let anova_id = run.run_analyze_entry("Two-Way", "analyze.entry.stats.factorial_anova")?;
    let (tab_idx, f_row, f_col) = {
        let rs = run.document().result_sheet(&anova_id).ok_or("missing anova rs")?;
        find_row_col_in_tab(rs, "factorial-anova", "DoseLevel", "F")?
    };

    let ref_mv = run.document().data_sheet(&mv_ds_id).ok_or("missing mv_ds")?.clone();
    let ref_mv_id = ref_mv.id.clone();
    let expected_roles = ExtractRoleBindings {
        row_factor: Some(ExtractColumnRef::Name(String::from("DoseLevel"))),
        column_factor: Some(ExtractColumnRef::Name(String::from("Genotype"))),
        response: Some(ExtractColumnRef::Name(String::from("Viability"))),
        ..Default::default()
    };
    run.verify_reference(
        ReferenceSpec::for_result(anova_id.clone(), move |sess| {
            let sel_kind = serde_json::to_value(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                filter_formula: None,
                target_archetype: TableKind::Grouped,
                derived_columns: Vec::new(),
                complete_rows_only: false,
                subject_column: None,
                row_title_column: None,
                contingency_count_column: None,
                include_variable_name_prefixes: true,
                roles: Some(expected_roles),
            }))
            .map_err(|e| e.to_string())?;
            let sel_out = sess
                .execute("analysis.run", json!({ "source_sheet_id": ref_mv_id.as_str(), "kind": sel_kind, "selected_data_sets": [0, 1, 2] }))
                .map_err(|e| e.to_string())?;
            let grp_sid = sel_out.payload["sheet_id"].as_str().ok_or("missing ref extract sheet_id")?;
            sess.execute("analysis.run", json!({ "source_sheet_id": grp_sid, "kind": "factorial_anova" })).map_err(|e| e.to_string())?;
            Ok(())
        })
        .with_reference_sheet(ref_mv)?
        .tab_cell(tab_idx, f_row, f_col, 1e-6, 1e-6),
    )?;

    run.live_edit(
        LiveEditTarget::sheet_grid_cell(mv_ds_id, 0, 2, 0, "95.0"),
        LiveEditExpectation::tab_cell_changed(anova_id.clone(), tab_idx, f_row, f_col),
    )?;
    let cell_after_edit =
        run.document().result_sheet(&anova_id).and_then(|r| r.tabs.get(tab_idx)).and_then(|t| t.rows.get(f_row)).and_then(|r| r.get(f_col)).cloned();

    run.open_menu_and_click("menu.edit", &[], "menu.edit.undo")?;
    let cell_after_undo =
        run.document().result_sheet(&anova_id).and_then(|r| r.tabs.get(tab_idx)).and_then(|t| t.rows.get(f_row)).and_then(|r| r.get(f_col)).cloned();
    ensure(cell_after_undo != cell_after_edit, "undo must revert Two-Way ANOVA F statistic")?;
    run.open_menu_and_click("menu.edit", &[], "menu.edit.redo")?;
    let cell_after_redo =
        run.document().result_sheet(&anova_id).and_then(|r| r.tabs.get(tab_idx)).and_then(|t| t.rows.get(f_row)).and_then(|r| r.get(f_col)).cloned();
    ensure(cell_after_redo == cell_after_edit, "redo must restore Two-Way ANOVA F statistic")?;

    let tmp = temp_dir("r17-12-grouped-anova")?;
    let archive_path = tmp.path().join("grouped_extract.curvebook");
    run.script_file_dialog_for("project.save", Some(archive_path.clone()));
    run.open_menu_and_click("menu.file", &[], "menu.project.save")?;
    run.script_file_dialog_for("project.open", Some(archive_path));
    run.open_menu_and_click("menu.file", &[], "menu.project.open")?;
    run.select_sheet(&ext_id)?;
    run.open_cmd_t()?;
    ensure(
        run.state().views.transform_modals.extract_roles.row_factor == Some(ExtractColumnRef::Name(String::from("DoseLevel"))),
        "reopened .curvebook must preserve Grouped row_factor binding",
    )?;
    run.click("modal.cancel")?;
    run.finish()
}

// ============================================================================
// (c) Matched Column (Donor × Condition × Readout with Subject = Donor -> Friedman + Dunn)
// ============================================================================

#[test]
fn extract_roles_matched_column_friedman_workflow() -> TestRes {
    let mut run = WorkflowRun::start("R17.12-C");
    let tsv = "\
D1\tBaseline\t1.0
D1\tMid\t2.4
D1\tPeak\t5.5
D2\tBaseline\t1.5
D2\tMid\t3.0
D2\tPeak\t7.2
D3\tBaseline\t2.0
D3\tMid\t3.8
D3\tPeak\t9.4
D4\tBaseline\t1.8
D4\tMid\t3.2
D4\tPeak\t14.5
D5\tBaseline\t2.2
D5\tMid\t4.1
D5\tPeak\t42.0
D6\tBaseline\t2.5
D6\tMid\t4.6
D6\tPeak\t110.0";

    let mv_ds_id =
        create_mv_table_via_welcome(&mut run, "Donor Repeated MV", &["label", "categorical", "continuous"], &["Donor", "Condition", "Readout"], tsv)?;

    run.click("toolbar.extract_rearrange")?;
    run.click("edit.transform.target_archetype.column")?;
    run.click("edit.tab.data_arrangement")?;
    pick_extract_role(&mut run, "group", "1")?;
    pick_extract_role(&mut run, "response", "2")?;
    pick_extract_role(&mut run, "subject", "0")?;

    let preview = run.frame_meta().find_by_widget_id("edit.transform.extract.preview").ok_or("missing preview")?.label.clone();
    ensure(preview.contains("Column") && preview.contains("6 rows"), format!("unexpected Column preview: {preview}"))?;
    let rs_before = run.document().result_sheets.len();
    run.click("modal.ok")?;
    ensure(run.document().result_sheets.len() == rs_before + 1, "expected Column Extract & Rearrange ResultSheet")?;
    let ext_id = run.document().result_sheets.last().ok_or("missing Column extract rs")?.id.clone();

    {
        let ext_rs = run.document().result_sheet(&ext_id).ok_or("missing extract rs")?;
        let TableArchetype::Column(col_tbl) = &ext_rs.analyzable_data.as_ref().ok_or("missing extracted Column table")?.archetype else {
            return Err(String::from("expected Column archetype from Extract & Rearrange"));
        };
        ensure(
            col_tbl.design_hint == ColumnDesignHint::PairedRepeatedMeasures && col_tbl.data_sets.len() == 3 && col_tbl.row_titles.len() == 6,
            format!(
                "expected PairedRepeatedMeasures 6x3 Column table, got {:?} {}x{}",
                col_tbl.design_hint,
                col_tbl.row_titles.len(),
                col_tbl.data_sets.len()
            ),
        )?;
    }

    run.select_sheet(&ext_id)?;
    run.open_cmd_t()?;
    ensure(
        run.state().views.transform_modals.extract_roles.group == Some(ExtractColumnRef::Name(String::from("Condition")))
            && run.state().views.transform_modals.extract_roles.response == Some(ExtractColumnRef::Name(String::from("Readout")))
            && run.state().views.transform_modals.extract_roles.subject == Some(ExtractColumnRef::Name(String::from("Donor"))),
        "Cmd+T must restore Column role bindings including subject",
    )?;
    run.click("modal.cancel")?;

    run.select_sheet(&ext_id)?;
    let anova_id = run.run_analyze_entry("One-Way", "analyze.entry.stats.one_way_anova")?;
    run.select_sheet(&anova_id)?;
    run.open_cmd_t()?;
    run.click("edit.paired_or_matched")?;
    run.click("edit.assume_gaussian")?;
    run.click("edit.tab.multiple_comparisons")?;
    run.click("edit.post_hoc.dunn")?;
    run.commit_modal_ok()?;

    {
        let rs = run.document().result_sheet(&anova_id).ok_or("missing Friedman rs")?;
        ensure(
            matches!(
                &rs.analysis.kind,
                AnalysisKind::OneWayAnova(a) if a.method == OneWayMethod::Friedman && a.multiplicity.method == MultiplicityMethod::DunnRankSum
            ),
            "expected Friedman + DunnRankSum",
        )?;
        ensure(rs.tabs.iter().any(|t| t.kind == ResultTabKind::MultipleComparisons), "expected Dunn MultipleComparisons tab")?;
    }

    let (mc_tab_idx, mc_row, mc_col) = {
        let rs = run.document().result_sheet(&anova_id).ok_or("missing Friedman rs")?;
        let tab_idx = rs.tabs.iter().position(|t| t.kind == ResultTabKind::MultipleComparisons).ok_or("missing MC tab")?;
        let col_idx = rs.tabs[tab_idx].column_headers.len().saturating_sub(1);
        (tab_idx, 0usize, col_idx)
    };

    let ref_mv = run.document().data_sheet(&mv_ds_id).ok_or("missing mv_ds")?.clone();
    let ref_mv_id = ref_mv.id.clone();
    let expected_roles = ExtractRoleBindings {
        group: Some(ExtractColumnRef::Name(String::from("Condition"))),
        response: Some(ExtractColumnRef::Name(String::from("Readout"))),
        subject: Some(ExtractColumnRef::Name(String::from("Donor"))),
        ..Default::default()
    };
    run.verify_reference(
        ReferenceSpec::for_result(anova_id.clone(), move |sess| {
            let sel_kind = serde_json::to_value(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                filter_formula: None,
                target_archetype: TableKind::Column,
                derived_columns: Vec::new(),
                complete_rows_only: false,
                subject_column: None,
                row_title_column: None,
                contingency_count_column: None,
                include_variable_name_prefixes: false,
                roles: Some(expected_roles),
            }))
            .map_err(|e| e.to_string())?;
            let sel_out = sess
                .execute("analysis.run", json!({ "source_sheet_id": ref_mv_id.as_str(), "kind": sel_kind, "selected_data_sets": [1, 2, 0] }))
                .map_err(|e| e.to_string())?;
            let col_sid = sel_out.payload["sheet_id"].as_str().ok_or("missing ref extract sheet_id")?;
            let fr_kind = serde_json::to_value(AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::Friedman,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::DunnRankSum, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }))
            .map_err(|e| e.to_string())?;
            sess.execute("analysis.run", json!({ "source_sheet_id": col_sid, "kind": fr_kind })).map_err(|e| e.to_string())?;
            Ok(())
        })
        .with_reference_sheet(ref_mv)?
        .scalar("Friedman Q", None, 1e-9, 1e-9)
        .scalar("Kendall's W", None, 1e-9, 1e-9)
        .tab_cell(mc_tab_idx, mc_row, mc_col, 1e-6, 1e-6),
    )?;

    // Live edit: swap D6 Baseline above Peak so Friedman Q changes.
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(mv_ds_id, 15, 2, 0, "200.0"),
        LiveEditExpectation::scalar_changed(anova_id.clone(), "Friedman Q", None, 0.1),
    )?;
    let q_after_edit =
        run.document().result_sheet(&anova_id).and_then(|r| r.lookup_scalar("Friedman Q", None)).ok_or("missing Friedman Q after edit")?;

    run.open_menu_and_click("menu.edit", &[], "menu.edit.undo")?;
    let q_after_undo =
        run.document().result_sheet(&anova_id).and_then(|r| r.lookup_scalar("Friedman Q", None)).ok_or("missing Friedman Q after undo")?;
    ensure((q_after_undo - q_after_edit).abs() > 0.1, "undo must revert Friedman Q")?;
    run.open_menu_and_click("menu.edit", &[], "menu.edit.redo")?;
    let q_after_redo =
        run.document().result_sheet(&anova_id).and_then(|r| r.lookup_scalar("Friedman Q", None)).ok_or("missing Friedman Q after redo")?;
    ensure((q_after_redo - q_after_edit).abs() < 1e-9, "redo must restore Friedman Q")?;

    let tmp = temp_dir("r17-12-matched-friedman")?;
    let archive_path = tmp.path().join("matched_friedman_extract.curvebook");
    run.script_file_dialog_for("project.save", Some(archive_path.clone()));
    run.open_menu_and_click("menu.file", &[], "menu.project.save")?;
    run.script_file_dialog_for("project.open", Some(archive_path));
    run.open_menu_and_click("menu.file", &[], "menu.project.open")?;
    run.select_sheet(&ext_id)?;
    run.open_cmd_t()?;
    ensure(
        run.state().views.transform_modals.extract_roles.subject == Some(ExtractColumnRef::Name(String::from("Donor"))),
        "reopened .curvebook must preserve subject role binding",
    )?;
    run.click("modal.cancel")?;
    run.finish()
}
