//! Five-stage human-path GUI workflow test for live external `.xlsx` linking, focus-time disk
//! change detection, paired `InfoSheet` basename provenance + File & Linked Sources summary,
//! relinking, unlinking, and AccessKit `ui_inspect` audit.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;

use curvebook_doc::{AnalysisKind, CellCoord, CellValue, ConstantValue, LinkSource, OneWayAnovaSpec, ResultStatus, TableArchetype, XlsxLinkTarget};
use curvebook_format::zip::ZipWriter;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::inspect_ui_tree;
use serde_json::json;

use crate::common::temp_dir;
use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::human_wf_common::{TestRes, ensure};

fn build_qpcr_table_xlsx(table_name: &str, rows: &[(&str, f64, f64, f64)]) -> Result<Vec<u8>, String> {
    let mut rows_xml = String::from(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>qPCR Run 3</t></is></c></row>
<row r="2">
  <c r="B2" t="inlineStr"><is><t>Sample</t></is></c>
  <c r="C2" t="inlineStr"><is><t>Control</t></is></c>
  <c r="D2" t="inlineStr"><is><t>DrugA</t></is></c>
  <c r="E2" t="inlineStr"><is><t>DrugB</t></is></c>
</row>"#,
    );
    for (idx, (sample, ctrl, a, b)) in rows.iter().enumerate() {
        let r = idx + 3;
        rows_xml.push_str(&format!(
            r#"<row r="{r}">
  <c r="B{r}" t="inlineStr"><is><t>{sample}</t></is></c>
  <c r="C{r}"><v>{ctrl}</v></c>
  <c r="D{r}"><f>C{r}+2.0</f><v>{a}</v></c>
  <c r="E{r}"><f>C{r}+5.0</f><v>{b}</v></c>
</row>"#
        ));
    }
    let last_row = rows.len() + 2;
    let table_ref = format!("B2:E{last_row}");

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="dCt" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheetData>{rows_xml}</sheetData>
  <tableParts count="1"><tablePart r:id="rIdT1"/></tableParts>
</worksheet>"#
    );
    let sheet1_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdT1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/>
</Relationships>"#;
    let table1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="{table_name}" displayName="{table_name}" ref="{table_ref}" headerRowCount="1">
  <tableColumns count="4">
    <tableColumn id="1" name="Sample"/>
    <tableColumn id="2" name="Control"/>
    <tableColumn id="3" name="DrugA"/>
    <tableColumn id="4" name="DrugB"/>
  </tableColumns>
</table>"#
    );

    let mut zw = ZipWriter::new();
    for (name, content) in [
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", sheet1.as_str()),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet1_rels),
        ("xl/tables/table1.xml", table1.as_str()),
    ] {
        zw.add_file(name, content.as_bytes().to_vec()).map_err(|e| format!("zip add {name}: {e}"))?;
    }
    zw.finish().map_err(|e| format!("zip finish: {e}"))
}

#[test]
fn desktop_workflow_live_xlsx_table_import_focus_refresh_info_provenance_relink_and_unlink() -> TestRes {
    let dir = temp_dir("wf-live-xlsx")?;
    let xlsx_v1 = dir.path().join("qpcr_run3.xlsx");
    let xlsx_v2 = dir.path().join("qpcr_run3_relinked.xlsx");
    let rows_v1 = [("R1", 1.0, 3.1, 6.2), ("R2", 1.2, 3.3, 6.5), ("R3", 1.1, 3.2, 6.4)];
    fs::write(&xlsx_v1, build_qpcr_table_xlsx("dCt_Summary", &rows_v1)?).map_err(|e| e.to_string())?;

    let mut run = WorkflowRun::start("WF-XLSX-LIVE-LINK");

    // Stage 1: Open File > Import via Welcome Hub onto `qpcr_run3.xlsx`.
    run.script_file_dialog_for("ui.import.data.open", Some(xlsx_v1.clone()));
    run.click("welcome.mode.import")?;
    run.click("welcome.import.data")?;
    run.click("welcome.btn.import")?;
    ensure(
        matches!(run.active_dialog(), ActiveDialog::ImportDataPreview),
        format!("expected ImportDataPreview dialog, got {:?}", run.active_dialog()),
    )?;

    // Confirm Excel target picker exposes the structured Table mode; select Tables mode to pick `dCt_Summary`.
    ensure(
        run.frame_meta().entries.iter().any(|e| e.widget_id == "import_preview.xlsx_mode.table"),
        "expected Excel Tables target mode pill in Import Data preview",
    )?;
    run.click("import_preview.xlsx_mode.table")?;
    ensure(
        run.frame_meta().entries.iter().any(|e| e.widget_id == "import_preview.xlsx_table.0"),
        "expected dCt_Summary table choice pill in Import Data preview",
    )?;
    ensure(
        run.frame_meta().entries.iter().any(|e| e.widget_id == "import_preview.xlsx_cached_formulas"),
        "expected cached Excel formulas badge in Import Data preview",
    )?;

    let range = run.frame_meta().find_by_widget_id("import_preview.input.cell_range").ok_or("missing range box")?;
    ensure(
        !range.enabled && range.disabled_reason.as_deref() == Some(curvebook_ui_egui::tr("en", "import_preview.cell_range.named_target")),
        format!("the range box must be disabled with a reason for a named table, got {:?}", range.disabled_reason),
    )?;

    // Select Column archetype + row titles, expand More options, enable live linking (auto-enables record_source_constants).
    run.click("import_preview.kind.column")?;
    run.click("import_preview.opt.row_titles")?;
    run.click("import_preview.more_options.toggle")?;
    run.click("import_preview.opt.link_source")?;
    run.assert_shell_health("import_preview_xlsx_live_link")?;
    run.click("modal.ok")?;

    // Stage 2: Verify live ExternalXlsx region, linked-region bottom banner, and ui_inspect AccessKit tree.
    let ds_id = run.document().data_sheets.first().ok_or("missing imported data sheet")?.id.clone();
    let ds = run.document().data_sheet(&ds_id).ok_or("missing data sheet")?;
    ensure(ds.linked_regions.len() == 1, format!("expected 1 linked region, got {}", ds.linked_regions.len()))?;
    ensure(
        matches!(
            &ds.linked_regions[0].spec.source,
            LinkSource::ExternalXlsx { target: XlsxLinkTarget::Table { table_name, .. }, .. } if table_name == "dCt_Summary"
        ),
        format!("expected ExternalXlsx Table dCt_Summary, got {:?}", ds.linked_regions[0].spec.source),
    )?;
    ensure(
        run.frame_meta().entries.iter().any(|e| e.widget_id == "canvas.linked_banner.refresh"),
        "expected Refresh button on external linked-region bottom banner",
    )?;
    ensure(
        run.frame_meta().entries.iter().any(|e| e.widget_id == "canvas.linked_banner.relink"),
        "expected Relink button on external linked-region bottom banner",
    )?;

    // Audit ui_inspect on the live-linked data view.
    let inspect_tree = inspect_ui_tree(run.app(), None, true);
    ensure(
        inspect_tree.active_sheet_id.as_deref() == Some(ds_id.as_str()),
        format!("ui_inspect must reflect active live-linked sheet `{ds_id}`, got {:?}", inspect_tree.active_sheet_id),
    )?;
    run.assert_shell_health("live_linked_data_grid")?;

    // Verify paired InfoSheet has basename-only Source File / Source Location constants and File & Linked Sources section.
    let info_id = run.document().paired_info_sheet_id(&ds_id).ok_or("expected paired InfoSheet")?.clone();
    let info = run.document().info_sheet(&info_id).ok_or("missing paired InfoSheet")?;
    ensure(
        info.get_constant("Source File").is_some_and(|c| c.value == ConstantValue::Text(String::from("qpcr_run3.xlsx"))),
        "paired InfoSheet must carry basename-only Source File = qpcr_run3.xlsx",
    )?;
    ensure(
        info.get_constant("Source Location").is_some_and(|c| c.value.display_text().contains("dCt_Summary")),
        "paired InfoSheet must carry Source Location referencing dCt_Summary",
    )?;
    run.select_sheet(&info_id)?;
    run.assert_shell_health("paired_info_sheet_file_sources")?;
    run.select_sheet(&ds_id)?;

    // Stage 3 & 4: Run One-Way ANOVA downstream and verify against headless Session oracle.
    let anova_id = run.run_analyze_entry("One-Way ANOVA", "analyze.entry.stats.one_way_anova")?;
    ensure(
        run.document().result_sheet(&anova_id).is_some_and(|rs| matches!(rs.status, ResultStatus::UpToDate)),
        "One-Way ANOVA result sheet must be UpToDate",
    )?;
    let xlsx_for_oracle = xlsx_v1.clone();
    let anova_kind = serde_json::to_value(AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).map_err(|e| e.to_string())?;
    run.verify_reference(
        ReferenceSpec::for_result(anova_id.clone(), move |sess| {
            let imp = sess
                .execute(
                    "table.importXlsx",
                    json!({
                        "path": xlsx_for_oracle.to_string_lossy(),
                        "archetype": "Column",
                        "table_name": "dCt_Summary",
                        "has_row_titles": true,
                        "link": true
                    }),
                )
                .map_err(|e| format!("oracle table.importXlsx failed: {e}"))?;
            let ref_ds = imp.payload["imported_sheet_ids"][0].as_str().ok_or("oracle missing sheet id")?.to_owned();
            sess.execute("analysis.run", json!({ "source_sheet_id": ref_ds, "kind": anova_kind }))
                .map(|_| ())
                .map_err(|e| format!("oracle OneWayAnova failed: {e}"))
        })
        .scalar("Welch W", None, 1e-6, 1e-6),
    )?;

    // Stage 5: Modify `.xlsx` on disk (grow 3 -> 4 rows + shift DrugA), trigger focus-time disk-change
    // banner, click Refresh Now, and verify both table & downstream ANOVA recalculate live!
    let rows_v1_updated = [("R1", 1.0, 9.5, 6.2), ("R2", 1.2, 9.8, 6.5), ("R3", 1.1, 9.6, 6.4), ("R4", 1.3, 9.7, 6.6)];
    let ds_id_for_edit = ds_id.clone();
    let xlsx_v1_for_edit = xlsx_v1.clone();
    run.live_edit(
        LiveEditTarget::gui(move |wf| {
            wf.select_sheet(&ds_id_for_edit)?;
            fs::write(&xlsx_v1_for_edit, build_qpcr_table_xlsx("dCt_Summary", &rows_v1_updated)?).map_err(|e| e.to_string())?;
            let detected = wf.simulate_window_focus();
            ensure(detected, "focus-time probe must detect on-disk update to authorized qpcr_run3.xlsx")?;
            ensure(
                wf.frame_meta().entries.iter().any(|e| e.widget_id == "canvas.external_changed_banner.refresh"),
                "expected ExternalFileChanged banner with Refresh Now button",
            )?;
            wf.click("canvas.external_changed_banner.refresh")?;
            Ok(())
        }),
        LiveEditExpectation::scalar_changed(anova_id.clone(), "Welch W", None, 1e-3),
    )?;

    let ds_after_refresh = run.document().data_sheet(&ds_id).ok_or("missing refreshed data sheet")?;
    ensure(
        ds_after_refresh.archetype.row_count() == 4,
        format!("expected 4 rows after Excel Table growth refresh, got {}", ds_after_refresh.archetype.row_count()),
    )?;
    ensure(
        ds_after_refresh.archetype.data_cell(CellCoord::new(3, 1, 0)).map(|c| &c.value) == Some(&CellValue::Number(9.7)),
        "row 4 DrugA value must match refreshed Excel cached formula",
    )?;
    if let TableArchetype::Column(col) = &ds_after_refresh.archetype {
        ensure(col.row_titles.get(3).map(String::as_str) == Some("R4"), "expected R4 row title after refresh")?;
    }

    // Relink to a second workbook (`qpcr_run3_relinked.xlsx`, table `RenamedTable`) via the Relink modal.
    let rows_v2 = [("S1", 20.0, 25.0, 30.0), ("S2", 21.0, 26.0, 31.0), ("S3", 22.0, 27.0, 32.0)];
    fs::write(&xlsx_v2, build_qpcr_table_xlsx("RenamedTable", &rows_v2)?).map_err(|e| e.to_string())?;
    run.select_sheet(&ds_id)?;
    run.click("canvas.linked_banner.relink")?;
    run.replace_textbox("dialog.relink.path", &xlsx_v2.display().to_string())?;
    run.click("dialog.relink.inspect")?;
    run.click("dialog.relink.table.0")?;
    run.click("modal.ok")?;
    ensure(
        run.document().data_sheet(&ds_id).and_then(|s| s.archetype.data_cell(CellCoord::new(0, 0, 0))).map(|c| &c.value)
            == Some(&CellValue::Number(20.0)),
        "Relink modal should refresh table values from qpcr_run3_relinked.xlsx",
    )?;

    // Unlink via the bottom banner and verify link metadata detaches while cached values stay intact.
    run.click("canvas.linked_banner.unlink")?;
    let ds_unlinked = run.document().data_sheet(&ds_id).ok_or("missing unlinked data sheet")?;
    ensure(ds_unlinked.linked_regions.is_empty(), "expected 0 linked regions after Unlink")?;
    ensure(
        ds_unlinked.archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value) == Some(&CellValue::Number(20.0)),
        "Unlink must preserve cached values as regular editable cells",
    )?;
    run.assert_shell_health("after_unlink")?;
    run.finish()
}
