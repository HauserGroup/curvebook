#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Five-stage `WorkflowRun` human-path acceptance test for the Import Wizard `thousands_separator`
//! selector, conflict guard, and preset save/reopen (`R34.8`).

use std::sync::Arc;

use curvebook_doc::{CellCoord, CellValue, ResultStatus};
use curvebook_ui_egui::dialogs_canvas::{ImportThousandsSeparator, WizardBlockReshape};
use curvebook_ui_egui::inspect::ScreenshotRegionTarget;
use curvebook_ui_egui::inspect_ui_tree;
use curvebook_ui_egui::os_integration::StubPlatformClipboardAdapter;
use serde_json::json;

use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::human_wf_common::{TestRes, ensure};

#[test]
fn wf_import_wizard_thousands_separator_and_preset_five_stage() -> TestRes {
    // Seed clipboard with thousands-grouped integers separated by tabs.
    let tsv = "Control\tTreated\n1,200\t2,400\n1,500\t3,000\n1,800\t3,600\n";
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    clip.seed_text(tsv);
    let mut run = WorkflowRun::start_with_clipboard("WF-IW-R348", clip);

    // 1. Create: create a Column table via Welcome Hub.
    let sheet_id = run.create_table_via_welcome("welcome.arch.column", "Thousands Assay", &[])?;

    // 2. Enter: open Import & Paste Special via Edit > Paste Special submenu, paste clipboard,
    // verify Period (.) thousands separator is disabled while Period (.) decimal is active,
    // pick Comma (,) thousands separator, save preset on Stage 5, and commit Import.
    run.open_menu_and_click("menu.edit", &["menu.edit.paste_special"], "menu.table.paste")?;
    run.click("import_paste.btn.paste_clipboard")?;
    run.click("import_paste.delim.tab")?;
    run.click("import_paste.decimal.dot")?;

    run.click("import_paste.opt.thousands_sep")?;
    let period_opt = run
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id == "import_paste.opt.thousands_sep.period")
        .ok_or("missing import_paste.opt.thousands_sep.period menuitem")?;
    ensure(!period_opt.enabled && period_opt.disabled_reason.is_some(), "Period thousands option must be disabled when decimal separator is `.`")?;
    run.click("import_paste.opt.thousands_sep.comma")?;

    // Inspect AccessKit / ui.inspect snapshot of the Import Wizard modal (`§9.1` check).
    let tree = inspect_ui_tree(run.app(), Some("dialog"), true);
    let ts_node = tree.find_widget("import_paste.opt.thousands_sep").ok_or("missing import_paste.opt.thousands_sep in ui.inspect dialog tree")?;
    ensure(
        ts_node.role == "combobox" && !ts_node.label.trim().is_empty() && ts_node.enabled,
        format!("unexpected thousands_sep ui.inspect node: {ts_node:?}"),
    )?;
    if let Some(ref dlg) = tree.dialog {
        let unnamed: Vec<&str> = dlg
            .tabs
            .iter()
            .chain(dlg.controls.iter())
            .chain(dlg.buttons.iter())
            .filter(|w| w.label.trim().is_empty())
            .map(|w| w.widget_id.as_str())
            .collect();
        ensure(unnamed.is_empty(), format!("unnamed interactive controls in Import Wizard dialog: {unnamed:?}"))?;
    }
    if let Some(shot_path) = std::env::var_os("CB_CAPTURE_IMPORT_WIZARD_SCREENSHOT") {
        let png = run.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(&shot_path, png).map_err(|e| format!("failed to write screenshot: {e}"))?;
    }

    // Navigate to Stage 5 (Metadata), save preset, then commit Import.
    run.click("import_paste.tab.notes")?;
    run.click("import_paste.btn.save_default")?;
    if let Some(shot_path) = std::env::var_os("CB_CAPTURE_IMPORT_WIZARD_PRESET_SCREENSHOT") {
        let png = run.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(&shot_path, png).map_err(|e| format!("failed to write preset screenshot: {e}"))?;
    }
    let saved = run.app().saved_import_wizard_preset().ok_or("expected saved ImportWizardSavedPreset on UiApp after Save Preset")?;
    ensure(
        saved.delimiter == '\t'
            && saved.decimal_separator == '.'
            && saved.thousands_separator == ImportThousandsSeparator::Comma
            && saved.block_reshape == WizardBlockReshape::None,
        format!("unexpected saved preset: {saved:?}"),
    )?;

    run.click("modal.ok")?;

    let ds = run.document().data_sheet(&sheet_id).ok_or("imported column sheet missing")?;
    ensure(
        ds.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value) == Some(&CellValue::Number(1200.0))
            && ds.cell(CellCoord::new(2, 1, 0)).map(|c| &c.value) == Some(&CellValue::Number(3600.0)),
        "expected thousands-grouped values 1,200 and 3,600 to import as finite numbers 1200 and 3600",
    )?;

    // 3. Configure: run Descriptive Statistics on the imported sheet via Analyze Data.
    let res_id = run.run_analyze_entry("Descriptive", "analyze.entry.stats.descriptive")?;

    // 4. Verify: compare GUI Descriptive Statistics scalars against a fresh headless Session oracle.
    let tsv_ref = tsv.to_owned();
    let spec = ReferenceSpec::for_result(res_id.clone(), move |session| {
        let created = session
            .execute(
                "table.importCsv",
                json!({
                    "sheet_id": "ref-col",
                    "title": "Ref",
                    "archetype": "Column",
                    "csv": tsv_ref,
                    "delimiter": "\t",
                    "decimal_separator": ".",
                    "thousands_separator": ",",
                    "has_header": true
                }),
            )
            .map_err(|e| e.to_string())?;
        let ref_sid = created.payload["sheet_id"].as_str().unwrap_or("ref-col").to_owned();
        let _ = session
            .execute(
                "stats.run",
                json!({
                    "source_sheet_id": ref_sid,
                    "kind": "descriptive_stats"
                }),
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    })
    .scalar("mean", Some(0), 1e-9, 1e-9)
    .scalar("mean", Some(1), 1e-9, 1e-9)
    .scalar("sd", Some(0), 1e-9, 1e-9);
    run.verify_reference(spec)?;

    // 5. LiveEdit: edit row 0, col 0 from 1200 -> 2400 and verify Descriptive Statistics mean updates.
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(sheet_id, 0, 0, 0, "2400"),
        LiveEditExpectation::scalar_changed(res_id.clone(), "mean", Some(0), 300.0),
    )?;

    let rs = run.document().result_sheet(&res_id).ok_or("result sheet missing after live edit")?;
    ensure(rs.status == ResultStatus::UpToDate, "expected UpToDate status after live edit")?;
    run.finish()
}
