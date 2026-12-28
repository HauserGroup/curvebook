//! Five-stage human-path GUI workflow test for creating an Info sheet via `Insert › New Info Sheet`
//! and Navigator `+`, pairing with a data table, defining a constant, hooking it into a nonlinear
//! regression analysis, verifying against a headless `Session` oracle, and live-editing the constant.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook_doc::{AnalysisKind, ConstantValue, HookSource, NonlinearFitSpec, ParameterRule, ParameterScope, ResultStatus};
use curvebook_testkit::wf_datasets;
use curvebook_ui_egui::inspect_ui_tree;
use serde_json::json;

use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::human_wf_common::{TestRes, ensure};

fn enter_xy_replicate_fixture(run: &mut WorkflowRun, fx: &wf_datasets::XyReplicateFixture) -> TestRes {
    for (c, title) in fx.series_titles.iter().enumerate() {
        run.enter_column_title(c, title)?;
    }
    for (r, row) in fx.rows.iter().enumerate() {
        run.enter_x_cell(r, 0, &format!("{}", row.x))?;
        for (c, reps) in row.series_replicates.iter().enumerate() {
            for (s, &val) in reps.iter().enumerate() {
                run.enter_grid_cell(r, c, s, &format!("{val}"))?;
            }
        }
    }
    Ok(())
}

#[test]
fn desktop_workflow_info_sheet_create_pair_constant_hook_and_live_recalc() -> TestRes {
    let mut run = WorkflowRun::start("WF-INFO-SHEET-CREATE");
    let fx = wf_datasets::michaelis_menten();

    // Stage 1 (Create): Create an XY table via Welcome Hub and enter kinetic dataset.
    let enz_id = run.create_table_via_welcome(
        "welcome.arch.xy",
        fx.title,
        &["welcome.subcol.raw", "welcome.stepper.replicates.dec", "welcome.stepper.cols.dec"],
    )?;

    // Stage 2 (Enter): Populate XY data, create a new Info sheet via `Insert › New Info Sheet`,
    // confirm Navigator `+` also creates an Info sheet, pair the Info sheet via Paired Data Table
    // dropdown, and set numeric constant `VmaxRef = 120.0`.
    enter_xy_replicate_fixture(&mut run, &fx)?;
    run.select_sheet(&enz_id)?;

    let info_count_before = run.document().info_sheets.len();
    run.open_menu_and_click("menu.insert", &[], "menu.ui.info.create")?;
    ensure(
        run.document().info_sheets.len() == info_count_before + 1,
        format!("Insert › New Info Sheet must create a new InfoSheet (before={info_count_before})"),
    )?;
    let info_id = run.document().active_sheet_id.clone().ok_or("missing active newly created InfoSheet")?;
    ensure(run.document().info_sheet(&info_id).is_some(), format!("active sheet `{info_id}` must be an InfoSheet"))?;

    // Also verify Navigator `+` creates an additional standalone Info sheet cleanly.
    run.click("nav.new.info")?;
    ensure(run.document().info_sheets.len() == info_count_before + 2, "Navigator `+` on Info section must create an additional InfoSheet")?;
    let nav_info_id = run.document().active_sheet_id.clone().ok_or("missing Navigator-created InfoSheet")?;
    ensure(nav_info_id != info_id, "Navigator `+` must create a distinct InfoSheet")?;

    // Switch back to our primary Info sheet and explicitly pair it with the XY table via dropdown.
    run.select_sheet(&info_id)?;
    run.click("info.paired_data_table")?;
    run.click("info.paired_table.opt.0")?;
    ensure(
        run.document().data_sheet(&enz_id).and_then(|d| d.info_sheet_id.as_ref()) == Some(&info_id),
        "Paired Data Table dropdown must pair XY table with InfoSheet",
    )?;

    // Enter a new numeric constant `VmaxRef = 120.0` via the Metadata & Hooks Inspector.
    run.replace_textbox("inspector.info.name_input", "VmaxRef")?;
    run.replace_textbox("inspector.info.value_input", "120.0")?;
    run.click("inspector.info.save_const")?;
    ensure(
        run.document().info_sheet(&info_id).and_then(|i| i.get_constant("VmaxRef")).is_some_and(|c| c.value == ConstantValue::Number(120.0)),
        "Inspector Save Constant must persist VmaxRef = 120.0",
    )?;

    // AccessKit + shell health check on the Info sheet view.
    let inspect_tree = inspect_ui_tree(run.app(), None, true);
    ensure(
        inspect_tree.active_sheet_id.as_deref() == Some(info_id.as_str()),
        format!("ui_inspect must report active InfoSheet `{info_id}`, got {:?}", inspect_tree.active_sheet_id),
    )?;
    run.assert_shell_health("info_sheet_paired_with_constant")?;

    // Stage 3 (Configure): Run Nonlinear Regression (Michaelis-Menten) and hook Vmax to `VmaxRef`.
    run.select_sheet(&enz_id)?;
    let rs_id = run.run_analyze_entry("Nonlinear", "analyze.entry.fit.nonlinear")?;
    run.select_sheet(&rs_id)?;
    run.open_cmd_t()?;
    run.click("fit.eq.search")?;
    run.type_text("michaelis")?;
    run.click("fit.eq.item.michaelis_menten")?;
    run.click("fit.tab.constraints")?;
    run.click("fit.con.hook.Vmax")?;
    let hook_opt_wid = run
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("fit.con.hook_opt.Vmax.") && e.widget_id.contains("VmaxRef"))
        .map(|e| e.widget_id.clone())
        .ok_or("missing inline hook option for Info constant VmaxRef in Fit constraints tab")?;
    run.click(&hook_opt_wid)?;
    run.commit_modal_ok()?;

    {
        let rs = run.document().result_sheet(&rs_id).ok_or("missing nonlinear ResultSheet")?;
        ensure(matches!(rs.status, ResultStatus::UpToDate), format!("fit result must be UpToDate, got {:?}", rs.status))?;
        ensure(
            matches!(
                &rs.analysis.kind,
                AnalysisKind::NonlinearRegression(nl)
                    if nl.parameter_rules.iter().any(|r| {
                        r.name == "Vmax"
                            && matches!(&r.scope, ParameterScope::HookedConstant(HookSource::InfoConstant { constant_name, .. }) if constant_name == "VmaxRef")
                    })
            ),
            "Michaelis-Menten Vmax must be hooked to InfoConstant VmaxRef",
        )?;
        let vmax = rs.lookup_scalar("Vmax", None).ok_or_else(|| format!("missing Vmax scalar (available: {:?})", rs.scalars))?;
        ensure((vmax - 120.0).abs() < 1e-6, format!("expected hooked Vmax = 120.0, got {vmax}"))?;
    }

    // Stage 4 (Verify): Cross-check against a fresh headless `Session` oracle using `info.create`.
    let ref_enz = fx.to_data_sheet("ref-mm").map_err(|e| e.to_string())?;
    let mut ref_nl = NonlinearFitSpec::new("michaelis_menten");
    ref_nl.parameter_rules = vec![ParameterRule {
        name: String::from("Vmax"),
        scope: ParameterScope::HookedConstant(HookSource::InfoConstant {
            info_sheet_id: Some(curvebook_doc::SheetId::new("ref-info")),
            constant_name: String::from("VmaxRef"),
        }),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    }];
    let ref_kind = serde_json::to_value(AnalysisKind::NonlinearRegression(Box::new(ref_nl))).map_err(|e| e.to_string())?;
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), move |sess| {
            sess.execute("info.create", json!({ "sheet_id": "ref-info", "title": "Ref Info", "linked_data_sheet_id": "ref-mm", "select": false }))
                .map_err(|e| e.to_string())?;
            sess.execute("info.setConstant", json!({ "sheet_id": "ref-info", "name": "VmaxRef", "value": 120.0 })).map_err(|e| e.to_string())?;
            sess.execute("analysis.run", json!({ "source_sheet_id": "ref-mm", "kind": ref_kind })).map(|_| ()).map_err(|e| e.to_string())
        })
        .with_reference_sheet(ref_enz)?
        .scalar("Vmax", None, 1e-6, 1e-6)
        .scalar("Km", Some(0), 1e-6, 1e-6),
    )?;

    // Stage 5 (LiveEdit): Edit `VmaxRef` in the Info sheet from 120.0 -> 240.0 and assert live recalculation!
    let info_id_edit = info_id.clone();
    let rs_id_check = rs_id.clone();
    run.live_edit(
        LiveEditTarget::gui(move |wf| {
            wf.select_sheet(&info_id_edit)?;
            wf.replace_textbox("inspector.info.name_input", "VmaxRef")?;
            wf.replace_textbox("inspector.info.value_input", "240.0")?;
            wf.click("inspector.info.save_const")?;
            Ok(())
        }),
        LiveEditExpectation::scalar_changed(rs_id, "Km", Some(0), 0.1),
    )?;
    let updated_vmax = run.document().result_sheet(&rs_id_check).and_then(|rs| rs.lookup_scalar("Vmax", None)).ok_or("missing updated Vmax")?;
    ensure((updated_vmax - 240.0).abs() < 1e-6, format!("expected live-updated Vmax = 240.0, got {updated_vmax}"))?;

    run.finish()
}
