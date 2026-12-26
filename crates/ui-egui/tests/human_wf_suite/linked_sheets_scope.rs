//! Human-path `WorkflowRun` verification for Linked sheets scope stability and grouping (`§9.1`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use curvebook_doc::{AnalysisKind, GraphSheet, NonlinearFitSpec, ProjectDocument, SheetId};
use curvebook_testkit::wf_datasets::dose_response_4pl;
use serde_json::json;

use crate::human_wf_common::{
    TestRes,
    workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun},
};

fn graph_id_set(doc: &ProjectDocument) -> BTreeSet<SheetId> {
    doc.graph_sheets.iter().map(|g| g.id.clone()).collect()
}

fn diff_new_graph_for_source(doc: &ProjectDocument, before: &BTreeSet<SheetId>, source_id: &SheetId) -> Result<SheetId, String> {
    let matches: Vec<&GraphSheet> =
        doc.graph_sheets.iter().filter(|g| !before.contains(&g.id) && &g.spec.primary_source_sheet_id == source_id).collect();
    if matches.len() != 1 {
        return Err(format!("expected exactly 1 newly created GraphSheet for source `{}`, found {}", source_id.as_str(), matches.len()));
    }
    Ok(matches[0].id.clone())
}

#[test]
fn linked_sheets_human_workflow_table_fit_graph_scope_and_groups() -> TestRes {
    let mut run = WorkflowRun::start("LINKED-SHEETS-PR1");
    let graphs_before = graph_id_set(run.document());
    let fx = dose_response_4pl();

    // Stage 1 (Create): Create an XY data table via the Welcome Hub (auto-creates a linked Graph sheet).
    let data_id = run.create_table_via_welcome("welcome.arch.xy", "Dose Screen", &["welcome.stepper.cols.dec", "welcome.subcol.raw"])?;
    let graph_id = diff_new_graph_for_source(run.document(), &graphs_before, &data_id)?;

    // Stage 2 (Enter): Paste 4PL dose-response fixture values through the real grid UI.
    let data_tsv: String = fx
        .rows
        .iter()
        .map(|row| {
            let mut cols = vec![format!("{}", row.x)];
            for series in &row.series_replicates {
                for &v in series {
                    cols.push(format!("{v}"));
                }
            }
            cols.join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n");
    run.click("grid.xcell.0.0")?;
    run.paste_clipboard(&data_tsv)?;

    // Stage 3 (Configure): Run Nonlinear Regression (4PL) via the real Analyze dialog.
    let fit_id = run.run_analyze_entry("nonlinear", "analyze.entry.fit.nonlinear")?;
    run.open_cmd_t()?;
    run.click("fit.tab.model")?;
    run.click("fit.eq.item.log_agonist_vs_response_4pl")?;
    run.commit_modal_ok()?;

    // Stage 4 (Verify): Verify fit result against an independent headless Session oracle.
    let ref_sheet = fx.to_data_sheet("ref-linked").map_err(|e| e.to_string())?;
    let ref_nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    let nl_kind = serde_json::to_value(AnalysisKind::NonlinearRegression(Box::new(ref_nl))).map_err(|e| e.to_string())?;
    let ref_spec = ReferenceSpec::for_result(fit_id.clone(), move |session| {
        session
            .execute(
                "analysis.run",
                json!({
                    "sheet_id": "ref-fit",
                    "source_sheet_id": "ref-linked",
                    "kind": nl_kind,
                }),
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    })
    .with_reference_sheet(ref_sheet)?
    .ref_result_id(SheetId::new("ref-fit"))
    .scalar("LogEC50", Some(0), 1e-3, 1e-2);
    run.verify_reference(ref_spec)?;

    // Stage 5 (LiveEdit): Edit one data cell and confirm reactive fit update.
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(data_id.clone(), 4, 0, 0, "45.0"),
        LiveEditExpectation::scalar_changed(fit_id.clone(), "LogEC50", Some(0), 1e-4),
    )?;

    // PR 1 Check 3: Scope on the Graph sheet via Navigator -> scoped sheet excluded from list,
    // header count excludes scoped sheet, and `Sources` shows the Data sheet (and paired Info if any).
    let nav_graph_wid = format!("nav.sheet.{}", graph_id.as_str());
    run.click(&nav_graph_wid)?;
    assert_eq!(run.document().family_anchor_sheet_id.as_ref(), Some(&graph_id));
    let fam_graph_wid = format!("family.node.{}", graph_id.as_str());
    assert!(run.frame_meta().find_by_widget_id(&fam_graph_wid).is_none(), "scoped graph sheet must NOT appear as an Anchor row in Linked sheets");
    let scope_target = run.frame_meta().find_by_widget_id("family.scope.target").ok_or("missing family.scope.target")?;
    assert_eq!(scope_target.role, "label", "expected family.scope.target role=label when active == scoped");
    let fam_data_wid = format!("family.node.{}", data_id.as_str());
    let fam_data_entry = run.frame_meta().find_by_widget_id(&fam_data_wid).ok_or("missing data row under Sources")?;
    assert_eq!(
        fam_data_entry.value.as_ref().and_then(|v| v.get("relation")).and_then(|v| v.as_str()),
        Some("upstream"),
        "Data row must appear under Sources (upstream)"
    );
    let header_entry = run.frame_meta().find_by_widget_id("family.header.toggle").ok_or("missing family.header.toggle")?;
    let expected_linked_count = run.app().nav.family_nodes.len() as u64;
    assert_eq!(
        header_entry.value.as_ref().and_then(|v| v.get("count")).and_then(|v| v.as_u64()),
        Some(expected_linked_count),
        "header count must match linked sheets count excluding scoped sheet"
    );

    // PR 1 Check 1: Clicking the upstream Data row in Linked sheets opens it with `mode: "family"`
    // WITHOUT re-scoping! `family.scope.target` becomes a Return button and `family.scope.use_current` appears.
    run.click(&fam_data_wid)?;
    assert_eq!(run.document().active_sheet_id.as_ref(), Some(&data_id));
    assert_eq!(run.document().family_anchor_sheet_id.as_ref(), Some(&graph_id), "clicking Data row in Linked sheets must keep scope stable on graph");
    let scope_btn = run.frame_meta().find_by_widget_id("family.scope.target").ok_or("missing Return scope button")?;
    assert_eq!(scope_btn.role, "button", "expected family.scope.target role=button when active != scoped");
    let _use_cur = run.frame_meta().find_by_widget_id("family.scope.use_current").ok_or("missing family.scope.use_current")?;

    // Clicking `Use current sheet` re-scopes to the open Data sheet; Fit and Graph appear under `Used by` (Results before Graphs).
    run.click("family.scope.use_current")?;
    assert_eq!(run.document().family_anchor_sheet_id.as_ref(), Some(&data_id));
    let fam_fit_wid = format!("family.node.{}", fit_id.as_str());
    let fit_top = run.frame_meta().find_by_widget_id(&fam_fit_wid).ok_or("missing fit row under Used by")?.clipped_rect.top();
    let graph_top = run.frame_meta().find_by_widget_id(&fam_graph_wid).ok_or("missing graph row under Used by")?.clipped_rect.top();
    assert!(fit_top < graph_top, "expected Results row (y={fit_top:.1}) above Graphs row (y={graph_top:.1}) under Used by");

    // Clicking Fit row keeps scope on Data sheet; clicking `Return to <Data>` navigates back to Data without changing scope.
    run.click(&fam_fit_wid)?;
    assert_eq!(run.document().active_sheet_id.as_ref(), Some(&fit_id));
    assert_eq!(run.document().family_anchor_sheet_id.as_ref(), Some(&data_id));
    run.click("family.scope.target")?;
    assert_eq!(run.document().active_sheet_id.as_ref(), Some(&data_id));
    assert_eq!(run.document().family_anchor_sheet_id.as_ref(), Some(&data_id));

    run.finish()
}
