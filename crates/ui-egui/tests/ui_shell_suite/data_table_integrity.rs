//! Integration tests for Data Table non-coercion guardrails (`DPD12`, `R36.8`),
//! document-revision-cached per-column profiling cues, header badges, trailing studio
//! column profile summaries, and `ui_inspect` §9.1 accessibility checks.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_format::{CsvOptions, import_csv_to_datasheet};
use curvebook_ui_egui::egui_shell::color32_to_rgba8;
use curvebook_ui_egui::egui_shell::data_grid::{GridInlineEditTarget, commit_standard_inline_edit};
use curvebook_ui_egui::egui_shell::ui_kit::placeholder_text_color;
use curvebook_ui_egui::inspect::UiTreeSnapshot;

fn ensure(cond: bool, msg: impl Into<String>) -> TestRes {
    if cond { Ok(()) } else { Err(msg.into()) }
}

const NON_COERCION_TOKENS: &[&str] = &["Na", "NA", "N/A", "nan", "1e2", "1.5", "2024-01-02", "MARCH1", "OCT4", "SEPT2", "*tag"];

fn build_integrity_demo_app() -> UiApp {
    let mut mv = MultipleVariablesTable::new(5, 6).unwrap();
    mv.variables[0].title = String::from("GeneID");
    mv.variables[0].lock_role(VariableRole::Label);
    mv.variables[1].title = String::from("Element");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Dose");
    mv.variables[2].lock_role(VariableRole::Continuous);
    mv.variables[3].title = String::from("Response");
    mv.variables[3].lock_role(VariableRole::Continuous);
    mv.variables[4].title = String::from("Clean");
    mv.variables[4].lock_role(VariableRole::Continuous);

    for (r, v) in [1.0, 2.5, 5.0, 10.0].into_iter().enumerate() {
        let row = if r >= 2 { r + 1 } else { r };
        mv.variables[2].cells[row] = Cell::number(v);
    }
    mv.variables[3].cells[0] = Cell::number(12.4);
    mv.variables[3].cells[1] = Cell::excluded_number(99.5);
    mv.variables[3].cells[2] = Cell::text("oops");
    mv.variables[3].cells[3] = Cell::number(18.2);
    mv.variables[3].cells[4] = Cell::number(21.0);
    for (r, v) in [10.0, 11.0, 12.0, 13.0, 14.0].into_iter().enumerate() {
        mv.variables[4].cells[r] = Cell::number(v);
    }

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 6).unwrap();
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    col.data_sets[2].title = String::from("Clean Ref");
    for (r, cell) in [Cell::number(10.2), Cell::number(11.4), Cell::empty(), Cell::number(12.1), Cell::number(10.8)].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = cell;
    }
    for (r, cell) in
        [Cell::number(14.5), Cell::excluded_number(88.0), Cell::text("flagged"), Cell::number(15.2), Cell::number(16.0)].into_iter().enumerate()
    {
        col.data_sets[1].cells[r][0] = cell;
    }
    for (r, v) in [9.8, 10.1, 10.4, 9.9, 10.2].into_iter().enumerate() {
        col.data_sets[2].cells[r][0] = Cell::number(v);
    }

    let mut doc = ProjectDocument::new("Data Table Integrity").unwrap();
    doc.data_sheets.push(DataSheet::new(SheetId::new("mv-demo"), "Biomarker Cohort", TableArchetype::MultipleVariables(mv)).unwrap());
    doc.data_sheets.push(DataSheet::new(SheetId::new("col-demo"), "Assay Groups", TableArchetype::Column(col)).unwrap());
    doc.active_sheet_id = Some(SheetId::new("mv-demo"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();

    for (r, token) in ["MARCH1", "OCT4", "SEPT2", "2024-01-02", "*tag"].into_iter().enumerate() {
        let _ = exec(&mut app, "table.setCell", json!({ "sheet_id": "mv-demo", "row": r, "col": 0, "value": token }));
    }
    for (r, token) in ["Na", "NA", "N/A", "1e2", "*tag"].into_iter().enumerate() {
        let _ = exec(&mut app, "table.setCell", json!({ "sheet_id": "mv-demo", "row": r, "col": 1, "value": token }));
    }
    app.sync_views();
    app
}

#[test]
fn inline_edit_paste_and_import_never_coerce_text_or_categorical_columns() -> TestRes {
    let mut mv = MultipleVariablesTable::new(3, NON_COERCION_TOKENS.len()).unwrap();
    mv.variables[0].title = String::from("GeneID");
    mv.variables[0].lock_role(VariableRole::Label);
    mv.variables[1].title = String::from("Group");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Conc");
    mv.variables[2].lock_role(VariableRole::Continuous);

    let mut doc = ProjectDocument::new("NonCoercion").unwrap();
    let sid = SheetId::new("mv-nc");
    doc.data_sheets.push(DataSheet::new(sid.clone(), "MV", TableArchetype::MultipleVariables(mv)).unwrap());
    doc.active_sheet_id = Some(sid.clone());
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();

    // 1. Inline grid edit path (`commit_standard_inline_edit` -> `table.setCell`) preserves all
    //    literal strings in Label & Categorical columns, while Numeric parses numbers & `*` exclusions.
    for (r, &tok) in NON_COERCION_TOKENS.iter().enumerate() {
        for col in [0_usize, 1_usize] {
            let mut intents = PendingUiIntents::default();
            let ds = app.document().data_sheet(&sid).unwrap().clone();
            commit_standard_inline_edit(&app, &ds, GridInlineEditTarget::Cell(GridCellCoord::new(r, col, 0)), tok.to_owned(), &mut intents);
            let batch = intents.commit_all_if_settled(&mut app, false);
            ensure(batch.first_error().is_none(), format!("inline edit error on `{tok}`: {:?}", batch.first_error()))?;
            let stored = app.document().data_sheet(&sid).unwrap().cell(CellCoord::new(r, col, 0)).unwrap();
            ensure(stored == &Cell::text(tok), format!("inline edit col {col} row {r} coerced `{tok}` to {stored:?}"))?;
        }
    }

    // Row title inline edit preserves verbatim strings too.
    for (r, &tok) in ["Na", "1e2", "MARCH1", "*tag"].iter().enumerate() {
        let mut intents = PendingUiIntents::default();
        let ds = app.document().data_sheet(&sid).unwrap().clone();
        commit_standard_inline_edit(&app, &ds, GridInlineEditTarget::RowTitle { row: r }, tok.to_owned(), &mut intents);
        let batch = intents.commit_all_if_settled(&mut app, false);
        ensure(batch.first_error().is_none(), format!("row title edit error on `{tok}`: {:?}", batch.first_error()))?;
        let TableArchetype::MultipleVariables(ref mv_ref) = app.document().data_sheet(&sid).unwrap().archetype else {
            return Err("expected MV".into());
        };
        ensure(mv_ref.row_titles.get(r).map(String::as_str) == Some(tok), format!("row title {r} did not preserve `{tok}`"))?;
    }

    // Numeric column still parses numbers, missing sentinels, and `*` exclusions cleanly.
    for (r, raw, expected) in [
        (0, "1e2", Cell::number(100.0)),
        (1, "45.6*", Cell::excluded_number(45.6)),
        (2, "*12.5", Cell::excluded_number(12.5)),
        (3, "NA", Cell::empty()),
        (4, "1.5", Cell::number(1.5)),
    ] {
        let mut intents = PendingUiIntents::default();
        let ds = app.document().data_sheet(&sid).unwrap().clone();
        commit_standard_inline_edit(&app, &ds, GridInlineEditTarget::Cell(GridCellCoord::new(r, 2, 0)), raw.to_owned(), &mut intents);
        let batch = intents.commit_all_if_settled(&mut app, false);
        ensure(batch.first_error().is_none(), format!("numeric inline edit error on `{raw}`: {:?}", batch.first_error()))?;
        let stored = app.document().data_sheet(&sid).unwrap().cell(CellCoord::new(r, 2, 0)).unwrap();
        ensure(stored == &expected, format!("numeric inline edit row {r} `{raw}` expected {expected:?}, got {stored:?}"))?;
    }

    // 2. Clipboard TSV paste via `table.paste` across mixed roles.
    let paste_tsv = "MARCH1\tNa\t1e2\nOCT4\tNA\t45.6*\nSEPT2\tN/A\t*12.5\n2024-01-02\tnan\tNA\n*tag\t1e2\t1.5\n*tag\t*tag\t3.0";

    exec(
        &mut app,
        "table.paste",
        json!({
            "sheet_id": "mv-nc",
            "text": paste_tsv,
            "start_row": 0,
            "start_col": 0,
            "delimiter": "\t",
            "decimal_separator": ".",
            "propagate_title_header": false,
        }),
    )?;
    let ds_after_paste = app.document().data_sheet(&sid).unwrap();
    for (r, exp0, exp1, exp2) in [
        (0, Cell::text("MARCH1"), Cell::text("Na"), Cell::number(100.0)),
        (1, Cell::text("OCT4"), Cell::text("NA"), Cell::excluded_number(45.6)),
        (2, Cell::text("SEPT2"), Cell::text("N/A"), Cell::excluded_number(12.5)),
        (3, Cell::text("2024-01-02"), Cell::text("nan"), Cell::empty()),
        (4, Cell::text("*tag"), Cell::text("1e2"), Cell::number(1.5)),
        (5, Cell::text("*tag"), Cell::text("*tag"), Cell::number(3.0)),
    ] {
        ensure(ds_after_paste.cell(CellCoord::new(r, 0, 0)) == Some(&exp0), format!("paste row {r} col 0 mismatch"))?;
        ensure(ds_after_paste.cell(CellCoord::new(r, 1, 0)) == Some(&exp1), format!("paste row {r} col 1 mismatch"))?;
        ensure(ds_after_paste.cell(CellCoord::new(r, 2, 0)) == Some(&exp2), format!("paste row {r} col 2 mismatch"))?;
    }

    // 3. JSON `rows` paste into existing MV table respects target roles.
    exec(
        &mut app,
        "table.paste",
        json!({
            "sheet_id": "mv-nc",
            "rows": [["Na", "1.5", "2.5*"], ["1e2", "*tag", "NA"]],
            "start_row": 0,
            "start_col": 0,
            "propagate_title_header": false,
        }),
    )?;
    let ds_json_paste = app.document().data_sheet(&sid).unwrap();
    ensure(ds_json_paste.cell(CellCoord::new(0, 0, 0)) == Some(&Cell::text("Na")), "json paste row 0 col 0")?;
    ensure(ds_json_paste.cell(CellCoord::new(0, 1, 0)) == Some(&Cell::text("1.5")), "json paste row 0 col 1")?;
    ensure(ds_json_paste.cell(CellCoord::new(0, 2, 0)) == Some(&Cell::excluded_number(2.5)), "json paste row 0 col 2")?;
    ensure(ds_json_paste.cell(CellCoord::new(1, 0, 0)) == Some(&Cell::text("1e2")), "json paste row 1 col 0")?;
    ensure(ds_json_paste.cell(CellCoord::new(1, 1, 0)) == Some(&Cell::text("*tag")), "json paste row 1 col 1")?;
    ensure(ds_json_paste.cell(CellCoord::new(1, 2, 0)) == Some(&Cell::empty()), "json paste row 1 col 2")?;

    // 4. CSV import into a new `MultipleVariables` table preserves text/categorical columns verbatim.
    let csv = concat!("Gene,Element,Tag,Conc\n", "MARCH1,Na,*tag,1e2\n", "OCT4,K,NA,45.6*\n", "SEPT2,Ca,1e2,NA\n", "2024-01-02,Mg,1.5,3.5\n",);
    let imported = import_csv_to_datasheet("mv-imp", "Imported MV", csv, TableKind::MultipleVariables, SubcolumnMode::Single, &CsvOptions::csv())
        .map_err(|e| e.to_string())?;
    let TableArchetype::MultipleVariables(ref imp_mv) = imported.archetype else {
        return Err("expected MultipleVariables".into());
    };
    ensure(imp_mv.variables[0].cells[0] == Cell::text("MARCH1"), "csv col 0 MARCH1")?;
    ensure(imp_mv.variables[0].cells[3] == Cell::text("2024-01-02"), "csv col 0 date")?;
    ensure(imp_mv.variables[1].cells[0] == Cell::text("Na"), "csv col 1 Na preserved verbatim")?;
    ensure(imp_mv.variables[2].cells[0] == Cell::text("*tag"), "csv col 2 *tag preserved verbatim")?;
    ensure(imp_mv.variables[2].cells[1] == Cell::text("NA"), "csv col 2 NA preserved verbatim")?;
    ensure(imp_mv.variables[2].cells[2] == Cell::text("1e2"), "csv col 2 1e2 preserved verbatim")?;
    ensure(imp_mv.variables[2].cells[3] == Cell::text("1.5"), "csv col 2 1.5 preserved verbatim")?;
    ensure(imp_mv.variables[3].cells[0] == Cell::number(100.0), "csv col 3 1e2 numeric")?;
    ensure(imp_mv.variables[3].cells[1] == Cell::excluded_number(45.6), "csv col 3 45.6* excluded numeric")?;
    ensure(imp_mv.variables[3].cells[2] == Cell::empty(), "csv col 3 NA empty in numeric column")?;
    ensure(imp_mv.variables[3].cells[3] == Cell::number(3.5), "csv col 3 3.5 numeric")?;
    Ok(())
}

#[test]
fn saved_project_cells_load_byte_for_byte_unchanged() -> TestRes {
    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].lock_role(VariableRole::Continuous);
    // Simulate legacy saved cells (including a numeric cell and an empty cell inside Categorical).
    mv.variables[0].cells[0] = Cell::number(100.0);
    mv.variables[0].cells[1] = Cell::empty();
    mv.variables[0].cells[2] = Cell::text("Na");
    mv.variables[0].cells[3] = Cell::excluded_text("tag");
    mv.variables[1].cells[0] = Cell::number(1.5);
    mv.variables[1].cells[1] = Cell::text("raw_note");
    mv.variables[1].cells[2] = Cell::excluded_number(42.0);
    mv.variables[1].cells[3] = Cell::empty();

    let mut doc = ProjectDocument::new("SavedProject").unwrap();
    doc.data_sheets.push(DataSheet::new(SheetId::new("mv-saved"), "Legacy", TableArchetype::MultipleVariables(mv)).unwrap());
    let serialized = serde_json::to_string(&doc).map_err(|e| e.to_string())?;
    let reloaded: ProjectDocument = serde_json::from_str(&serialized).map_err(|e| e.to_string())?;
    ensure(reloaded.data_sheets[0].archetype == doc.data_sheets[0].archetype, "saved project cells must load identically without coercion")?;
    Ok(())
}

#[test]
fn revision_cached_column_profiles_avoid_per_frame_scans_and_invalidate_on_edit_and_undo() -> TestRes {
    let app = build_integrity_demo_app();
    let mut state = ShellTestState::new(app);
    state.views.trailing_collapsed_rail = false;
    state.views.trailing_studio.mv.selected_col = 3;
    let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), "en");
    let mut driver = make_shell_driver_with_state(state, ViewportMetrics::new(1280.0, 800.0, 1.0), tokens);
    driver.run_settled();

    let count_after_initial = driver.state().views.column_profiles.recompute_count;
    let col_scans_initial = driver.state().views.column_profiles.column_scan_count;
    ensure(count_after_initial == 1, format!("expected 1 initial sheet scan shared by grid + studio, got {count_after_initial}"))?;
    ensure(col_scans_initial == 5, format!("expected 5 visible MV columns scanned once, got {col_scans_initial}"))?;

    // Pump 6 additional frames without editing: ZERO additional sheet or column scans!
    for _ in 0..6 {
        driver.step_single_frame();
    }
    ensure(
        driver.state().views.column_profiles.recompute_count == 1 && driver.state().views.column_profiles.column_scan_count == col_scans_initial,
        format!(
            "repeated frames must hit revision cache; count={}, col_scans={}",
            driver.state().views.column_profiles.recompute_count,
            driver.state().views.column_profiles.column_scan_count
        ),
    )?;

    // Edit cell (2, 3) from text `"oops"` to numeric `15.0`: cache invalidates and scans once.
    exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": "mv-demo", "row": 2, "col": 3, "value": 15.0 }))?;
    driver.run_settled();
    let count_after_edit = driver.state().views.column_profiles.recompute_count;
    let col_scans_after_edit = driver.state().views.column_profiles.column_scan_count;
    ensure(count_after_edit == 2, format!("edit should trigger exactly 1 recompute, got {count_after_edit}"))?;
    ensure(col_scans_after_edit == 10, format!("edit should rescan visible columns once, got {col_scans_after_edit}"))?;
    let cue_after_edit = driver.frame_meta().find_by_widget_id("grid.col_profile_cue.3").ok_or("expected cue for excluded cell")?;
    ensure(
        cue_after_edit.value.as_ref().and_then(|v| v.get("mixed_types")).and_then(serde_json::Value::as_u64) == Some(0),
        "mixed_types should be 0 after edit",
    )?;
    ensure(
        cue_after_edit.value.as_ref().and_then(|v| v.get("severity")).and_then(serde_json::Value::as_str) == Some("info"),
        "severity should step down from warning to info",
    )?;

    // Repeated frames after edit hit cache with zero extra scans.
    for _ in 0..4 {
        driver.step_single_frame();
    }
    ensure(
        driver.state().views.column_profiles.recompute_count == 2 && driver.state().views.column_profiles.column_scan_count == col_scans_after_edit,
        "post-edit frames must not rescan",
    )?;

    // Undo restores `"oops"` and bumps revision -> recomputes once back to Warning!
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    driver.run_settled();
    let count_after_undo = driver.state().views.column_profiles.recompute_count;
    ensure(count_after_undo == 3, format!("undo should trigger exactly 1 recompute, got {count_after_undo}"))?;
    ensure(driver.state().views.column_profiles.column_scan_count == 15, "undo should rescan visible columns once")?;
    let cue_after_undo = driver.frame_meta().find_by_widget_id("grid.col_profile_cue.3").ok_or("expected warning cue after undo")?;
    ensure(
        cue_after_undo.value.as_ref().and_then(|v| v.get("mixed_types")).and_then(serde_json::Value::as_u64) == Some(1),
        "mixed_types must return to 1 after undo",
    )?;
    ensure(
        cue_after_undo.value.as_ref().and_then(|v| v.get("severity")).and_then(serde_json::Value::as_str) == Some("warning"),
        "severity must return to warning after undo",
    )?;
    Ok(())
}

#[test]
fn header_cues_and_studio_column_profiles_pass_geometry_a11y_and_locale_checks() -> TestRes {
    let app = build_integrity_demo_app();
    let mut state = ShellTestState::new(app);
    state.views.trailing_collapsed_rail = false;
    state.views.trailing_studio.mv.selected_col = 3;
    state.app.grid.select_single_for_sheet(&SheetId::new("mv-demo"), GridCellCoord::new(0, 3, 0));
    let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), "en");
    let mut driver = make_shell_driver_with_state(state, ViewportMetrics::new(1280.0, 800.0, 1.0), tokens);
    driver.run_settled();

    // 1. MultipleVariables: clean columns (`GeneID` 0, `Element` 1, `Clean` 4) MUST NOT render header cues.
    for clean_col in [0, 1, 4] {
        let wid = format!("grid.col_profile_cue.{clean_col}");
        ensure(driver.frame_meta().find_by_widget_id(&wid).is_none(), format!("clean column {clean_col} must not render clutter cue `{wid}`"))?;
    }
    // Notable columns (`Dose` 2 = missing info, `Response` 3 = mixed+excluded warning) render cleanly without overlapping titles.
    for (col, expected_sev, expected_missing, expected_mixed) in [(2, "info", 1_u64, 0_u64), (3, "warning", 0_u64, 1_u64)] {
        let title_meta = driver.frame_meta().find_by_widget_id(&format!("grid.col_title.{col}")).ok_or("missing col_title")?;
        let cue_meta = driver.frame_meta().find_by_widget_id(&format!("grid.col_profile_cue.{col}")).ok_or("missing col_profile_cue")?;
        ensure(cue_meta.role == "status", format!("cue {col} role expected status, got {}", cue_meta.role))?;
        ensure(!cue_meta.label.trim().is_empty(), format!("cue {col} must have non-empty AccessKit label"))?;
        let overlap = title_meta.unclipped_rect.intersect(cue_meta.unclipped_rect);
        ensure(overlap.width() <= 0.5 || overlap.height() <= 0.5, format!("cue {col} overlaps col_title: {overlap:?}"))?;
        ensure(!title_meta.ellipsized, format!("col {col} title `{}` must not ellipsize beside its header cue", title_meta.label))?;
        let val = cue_meta.value.as_ref().ok_or("missing cue value json")?;
        ensure(val.get("severity").and_then(serde_json::Value::as_str) == Some(expected_sev), format!("col {col} severity mismatch: {val}"))?;
        ensure(val.get("missing").and_then(serde_json::Value::as_u64) == Some(expected_missing), format!("col {col} missing mismatch: {val}"))?;
        ensure(val.get("mixed_types").and_then(serde_json::Value::as_u64) == Some(expected_mixed), format!("col {col} mixed mismatch: {val}"))?;
    }
    // MV studio profile card for Response (col 3) + unclipped bottom `Search functions` input (`R36.8` QA).
    let mv_card = driver.frame_meta().find_by_widget_id("inspector.table.column_profile").ok_or("missing MV inspector.table.column_profile")?;
    ensure(mv_card.role == "status" && !mv_card.label.trim().is_empty(), "MV profile card must expose status role + accessible label")?;
    ensure(
        mv_card.value.as_ref().and_then(|v| v.get("valid_n")).and_then(serde_json::Value::as_u64) == Some(3),
        format!("MV Response valid_n mismatch: {:?}", mv_card.value),
    )?;
    let fn_filter = driver.frame_meta().find_by_widget_id("inspector.mv.fn_filter").ok_or("missing MV Search functions input")?;
    ensure(
        fn_filter.clipped_rect.height() + 0.5 >= fn_filter.unclipped_rect.height(),
        format!(
            "Search functions input must not be sliced off at inspector bottom: clipped={:?}, unclipped={:?}",
            fn_filter.clipped_rect, fn_filter.unclipped_rect
        ),
    )?;
    ensure(driver.frame_meta().find_by_widget_id("inspector.mv.new_calc_col").is_some(), "missing + New action chip")?;

    // P1 #5: In-grid mixed-type cell indicator on `oops` (Response Row 3 = `grid.cell.2.3.0`),
    // never on clean numeric cells (`grid.cell.0.3.0`) or categorical/label text cells (`grid.cell.0.0.0`).
    let oops_cell = driver.frame_meta().find_by_widget_id("grid.cell.2.3.0").ok_or("missing oops cell grid.cell.2.3.0")?;
    ensure(
        oops_cell.value.as_ref().and_then(|v| v.get("mixed_type")).and_then(serde_json::Value::as_bool) == Some(true),
        format!("oops cell in numeric Response column must flag mixed_type=true: {:?}", oops_cell.value),
    )?;
    let clean_num_cell = driver.frame_meta().find_by_widget_id("grid.cell.0.3.0").ok_or("missing clean numeric cell grid.cell.0.3.0")?;
    ensure(
        clean_num_cell.value.as_ref().and_then(|v| v.get("mixed_type")).is_none(),
        format!("clean numeric cell must not flag mixed_type: {:?}", clean_num_cell.value),
    )?;
    let label_text_cell = driver.frame_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing label text cell grid.cell.0.0.0")?;
    ensure(
        label_text_cell.value.as_ref().and_then(|v| v.get("mixed_type")).is_none(),
        format!("label text cell must not flag mixed_type: {:?}", label_text_cell.value),
    )?;

    // P2 #5: MV trailing studio header uses non-duplicating `"Column & Formula"` while keeping
    // `"fx Editor"` and `"Role & Levels"` as the two sub-tab labels.
    let fx_tab = driver.frame_meta().find_by_widget_id("inspector.mv.sub_tab.formula").ok_or("missing fx Editor sub-tab")?;
    let role_tab = driver.frame_meta().find_by_widget_id("inspector.mv.sub_tab.roles").ok_or("missing Role & Levels sub-tab")?;
    ensure(fx_tab.label == "fx Editor", format!("expected `fx Editor` tab label, got `{}`", fx_tab.label))?;
    ensure(role_tab.label == "Role & Levels", format!("expected `Role & Levels` tab label, got `{}`", role_tab.label))?;
    ensure(
        curvebook_ui_egui::tr("en", "inspector.surface.column_formula") == "Column & Formula",
        "MV studio header title must resolve to `Column & Formula`",
    )?;

    // Placeholder ink must be visibly muted vs entered `text_primary` while clearing WCAG AA (>= 4.5:1) on `surface_card`.
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let tok = Tokens::from_theme_spec(&UiThemeSpec::for_mode(mode), "en");
        let hint_col = placeholder_text_color(&tok);
        ensure(hint_col != tok.text_primary, format!("{mode:?}: placeholder ink must be distinct from entered text_primary"))?;
        let cr = color32_to_rgba8(hint_col).contrast_ratio(color32_to_rgba8(tok.surface_card));
        ensure(cr >= 4.5, format!("{mode:?}: placeholder ink contrast on surface_card {cr:.2}:1 below WCAG AA 4.5:1"))?;
    }

    // 2. Switch to Column table (`col-demo`) and select column 1 (`Treated`) -> `table_selection.rs` profile card + header cues!
    exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": "col-demo" }))?;
    driver.state_mut().app.grid.select_single_for_sheet(&SheetId::new("col-demo"), GridCellCoord::new(0, 1, 0));
    driver.run_settled();

    ensure(driver.frame_meta().find_by_widget_id("grid.col_profile_cue.2").is_none(), "clean Column `Clean Ref` must have zero header cue")?;
    let c0_cue = driver.frame_meta().find_by_widget_id("grid.col_profile_cue.0").ok_or("missing col 0 missingness cue")?;
    ensure(c0_cue.value.as_ref().and_then(|v| v.get("missing")).and_then(serde_json::Value::as_u64) == Some(1), "Control missing=1")?;
    let c1_cue = driver.frame_meta().find_by_widget_id("grid.col_profile_cue.1").ok_or("missing col 1 warning cue")?;
    ensure(c1_cue.value.as_ref().and_then(|v| v.get("mixed_types")).and_then(serde_json::Value::as_u64) == Some(1), "Treated mixed=1")?;
    ensure(c1_cue.value.as_ref().and_then(|v| v.get("excluded")).and_then(serde_json::Value::as_u64) == Some(1), "Treated excluded=1")?;

    let col_card = driver.frame_meta().find_by_widget_id("inspector.table.column_profile").ok_or("missing table_selection column profile card")?;
    ensure(col_card.role == "status" && !col_card.label.trim().is_empty(), "table_selection profile card must expose status role + non-empty label")?;
    let col_val = col_card.value.as_ref().ok_or("missing table_selection profile json")?;
    ensure(col_val.get("column").and_then(serde_json::Value::as_str) == Some("Treated"), format!("expected Treated, got {col_val}"))?;
    ensure(col_val.get("valid_n").and_then(serde_json::Value::as_u64) == Some(3), format!("expected valid_n=3, got {col_val}"))?;
    ensure(col_val.get("excluded").and_then(serde_json::Value::as_u64) == Some(1), format!("expected excluded=1, got {col_val}"))?;
    ensure(col_val.get("mixed_types").and_then(serde_json::Value::as_u64) == Some(1), format!("expected mixed_types=1, got {col_val}"))?;
    ensure(
        driver.state().views.trailing_studio.selected_subset_rows_summary == "Row 1 \u{00b7} Col 2",
        format!(
            "expected human-readable single-cell summary `Row 1 · Col 2`, got `{}`",
            driver.state().views.trailing_studio.selected_subset_rows_summary
        ),
    )?;
    ensure(
        !driver.state().views.trailing_studio.selected_subset_rows_summary.contains(".."),
        "selection summary must never expose developer `..` range syntax",
    )?;
    let single_subcol = driver.frame_meta().find_by_widget_id("inspector.table.subcol.single").ok_or("missing Single (Y) readout")?;
    ensure(single_subcol.role == "radio" && !single_subcol.enabled, "Single (Y) readout must preserve radio role and disabled contract")?;
    ensure(driver.frame_meta().find_by_widget_id("inspector.table.excluded_count_indicator").is_some(), "missing unified excluded badge")?;
    let auto_dec = driver.frame_meta().find_by_widget_id("inspector.table.decimals.auto").ok_or("missing Display Decimals Auto toggle")?;
    ensure(auto_dec.label == "Auto", format!("unexpected Auto label: {}", auto_dec.label))?;

    // Verify AccessKit tree exposes non-empty accessible names on the exact nodes for cues and profile card (§9.1).
    let ak = driver.accesskit_tree().ok_or("missing AccessKit update")?;
    for (wid, meta_node, needle) in [
        ("grid.col_profile_cue.0", c0_cue, "Column Profile: Control"),
        ("grid.col_profile_cue.1", c1_cue, "Column Profile: Treated"),
        ("inspector.table.column_profile", col_card, "Column Profile: Treated"),
    ] {
        let ak_node = ak
            .nodes
            .iter()
            .find(|(id, _)| *id == meta_node.accesskit_id)
            .map(|(_, n)| n)
            .ok_or_else(|| format!("AccessKit tree missing node for `{wid}` ({:?})", meta_node.accesskit_id))?;
        let name = accesskit_accessible_name(ak_node).unwrap_or("");
        ensure(name.contains(needle), format!("AccessKit node `{wid}` accessible name `{name}` missing `{needle}`"))?;
    }

    // Verify `ui.inspect` (§9.1) on the exact same Column state reports grid cues with AccessKit role, label, value, and non-zero bounds.
    let inspect_col_val = dispatch_gui_action(&mut driver.state_mut().app, "ui.inspect", json!({ "scope": "all", "include_bounds": true }))
        .map_err(|e| e.to_string())?;
    let snap: UiTreeSnapshot = serde_json::from_value(inspect_col_val).map_err(|e| format!("UiTreeSnapshot decode: {e}"))?;
    for expected_wid in ["grid.col_profile_cue.0", "grid.col_profile_cue.1"] {
        let node = snap.find_widget(expected_wid).ok_or_else(|| format!("ui.inspect missing `{expected_wid}`"))?;
        ensure(node.role == "label" || node.role == "status", format!("ui.inspect `{expected_wid}` unexpected role: {node:?}"))?;
        ensure(node.label.contains("Column Profile:"), format!("ui.inspect `{expected_wid}` missing profile label: {}", node.label))?;
        let b = node.bounds.ok_or_else(|| format!("ui.inspect `{expected_wid}` missing bounds"))?;
        ensure(b[2] > 0.0 && b[3] > 0.0, format!("ui.inspect `{expected_wid}` zero bounds: {b:?}"))?;
    }
    ensure(snap.find_widget("grid.col_profile_cue.2").is_none(), "ui.inspect must not list cue for clean column 2")?;

    // Verify multi-cell range uses human-readable en-dash `Rows 1–3 · Cols 2–3` without `..`.
    let col_ds = driver.state().app.document().data_sheet(&SheetId::new("col-demo")).unwrap().clone();
    driver.state_mut().app.grid.extend_shift_range(&col_ds, GridCellCoord::new(2, 2, 0));
    driver.run_settled();
    ensure(
        driver.state().views.trailing_studio.selected_subset_rows_summary == "Rows 1\u{2013}3 \u{00b7} Cols 2\u{2013}3",
        format!("expected `Rows 1–3 · Cols 2–3`, got `{}`", driver.state().views.trailing_studio.selected_subset_rows_summary),
    )?;
    driver.state_mut().app.grid.select_single_for_sheet(&SheetId::new("col-demo"), GridCellCoord::new(0, 1, 0));
    driver.run_settled();

    // Verify German locale translates profile cues cleanly with zero English fallback regressions.
    driver.state_mut().app.set_locale("de");
    driver.set_tokens(Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), "de"));
    driver.run_settled();
    let de_card = driver.frame_meta().find_by_widget_id("inspector.table.column_profile").ok_or("missing German profile card")?;
    ensure(
        de_card.label.contains("Spaltenprofil") && de_card.label.contains("Gemischte Typen"),
        format!("expected German profile label, got `{}`", de_card.label),
    )?;
    Ok(())
}

#[test]
fn switching_mv_role_to_continuous_reparses_numeric_text_without_coercing_tokens() -> TestRes {
    let mut mv = MultipleVariablesTable::new(1, 8).unwrap();
    mv.variables[0].title = String::from("Mixed");
    mv.variables[0].lock_role(VariableRole::Categorical);
    let mut doc = ProjectDocument::new("RoleSwitch").unwrap();
    let sid = SheetId::new("mv-role");
    doc.data_sheets.push(DataSheet::new(sid.clone(), "MV", TableArchetype::MultipleVariables(mv)).unwrap());
    doc.active_sheet_id = Some(sid.clone());
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();

    exec(
        &mut app,
        "table.paste",
        json!({
            "sheet_id": "mv-role",
            "text": "10\n-9\n1e2\n45.6*\nNa\nNA\n*tag\noops",
            "start_row": 0,
            "start_col": 0,
            "delimiter": "\t",
            "decimal_separator": ".",
            "propagate_title_header": false,
        }),
    )?;

    exec(&mut app, "table.setVariableRole", json!({ "sheet_id": "mv-role", "col": 0, "role": "continuous" }))?;
    let ds_after = app.document().data_sheet(&sid).unwrap();
    let expected_after = [
        Cell::number(10.0),
        Cell::number(-9.0),
        Cell::number(100.0),
        Cell::excluded_number(45.6),
        Cell::text("Na"),
        Cell::text("NA"),
        Cell::text("*tag"),
        Cell::text("oops"),
    ];
    for (r, exp) in expected_after.iter().enumerate() {
        ensure(
            ds_after.cell(CellCoord::new(r, 0, 0)) == Some(exp),
            format!("row {r} after role switch expected {exp:?}, got {:?}", ds_after.cell(CellCoord::new(r, 0, 0))),
        )?;
    }

    exec(&mut app, "edit.undo", json!({}))?;
    let ds_undone = app.document().data_sheet(&sid).unwrap();
    let TableArchetype::MultipleVariables(ref mv_undone) = ds_undone.archetype else {
        return Err("expected MV after undo".into());
    };
    ensure(mv_undone.variables[0].role == VariableRole::Categorical, "undo must restore Categorical role")?;
    for (r, raw) in ["10", "-9", "1e2", "45.6*", "Na", "NA", "*tag", "oops"].iter().enumerate() {
        ensure(
            ds_undone.cell(CellCoord::new(r, 0, 0)) == Some(&Cell::text(*raw)),
            format!("row {r} after undo expected literal text `{raw}`, got {:?}", ds_undone.cell(CellCoord::new(r, 0, 0))),
        )?;
    }
    Ok(())
}

#[test]
#[ignore = "manual screenshot capture helper; set CURVEBOOK_R36_8_DUMP_DIR and run with -- --ignored (CB-1979)"]
fn capture_data_table_integrity_screenshots_when_env_set() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = std::env::var("CURVEBOOK_R36_8_DUMP_DIR").map_err(|_| "set CURVEBOOK_R36_8_DUMP_DIR when running manual screenshot capture")?;
    let dir = std::path::PathBuf::from(out_dir);
    std::fs::create_dir_all(&dir)?;

    let spec = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };
    for (slug, mode) in [("light", UiThemeMode::Light), ("dark", UiThemeMode::Dark), ("high_contrast", UiThemeMode::HighContrast)] {
        let mut app = build_integrity_demo_app();
        app.set_theme_mode(mode);
        app.egui_views.trailing_collapsed_rail = false;
        app.egui_views.trailing_studio.mv.selected_col = 3;
        app.grid.select_single_for_sheet(&SheetId::new("mv-demo"), GridCellCoord::new(0, 3, 0));
        let (mv_png, _, _) = app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(dir.join(format!("mv_{slug}.png")), mv_png)?;

        exec(&mut app, "sheet.select", json!({ "sheet_id": "col-demo" }))?;
        app.egui_views.trailing_collapsed_rail = false;
        app.grid.select_single_for_sheet(&SheetId::new("col-demo"), GridCellCoord::new(0, 1, 0));
        app.sync_views();
        let (col_png, _, _) = app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(dir.join(format!("col_{slug}.png")), col_png)?;
    }
    Ok(())
}

#[test]
fn display_decimals_stay_per_column_and_inline_edit_flushes_before_commands_cb1811_cb1831() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-a", "title": "A", "kind": "column", "cols": 2, "rows": 2, "auto_graph": false }))?;
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-b", "title": "B", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false }))?;
    exec(&mut app, "table.setCell", json!({ "sheet_id": "ds-a", "row": 0, "col": 0, "value": 1.23456 }))?;
    exec(&mut app, "table.setCell", json!({ "sheet_id": "ds-a", "row": 0, "col": 1, "value": 9.87654 }))?;
    exec(&mut app, "table.setCell", json!({ "sheet_id": "ds-b", "row": 0, "col": 0, "value": 4.56789 }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "ds-a" }))?;
    // Set display decimals ONLY on column 0 of ds-a.
    exec(&mut app, "table.setDisplayDecimals", json!({ "sheet_id": "ds-a", "col": 0, "decimals": 2 }))?;

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    driver.state_mut().views.trailing_collapsed_rail = false;
    // Select col 0 -> inspector reports 2 decimals.
    driver.state_mut().app.grid.select_single_for_sheet(&SheetId::new("ds-a"), GridCellCoord::new(0, 0, 0));
    driver.run_settled();
    ensure(driver.state().views.trailing_studio.table_decimals == Some(2), "col 0 must show 2 decimals")?;

    // Switch to col 1 -> inspector must revert to Auto (None), NOT inherit 2 (`CB-1811`).
    driver.state_mut().app.grid.select_single_for_sheet(&SheetId::new("ds-a"), GridCellCoord::new(0, 1, 0));
    driver.run_settled();
    ensure(driver.state().views.trailing_studio.table_decimals.is_none(), "col 1 must stay Auto (None)")?;

    // Switch to table B -> must also be Auto (None).
    exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": "ds-b" }))?;
    driver.state_mut().app.grid.select_single_for_sheet(&SheetId::new("ds-b"), GridCellCoord::new(0, 0, 0));
    driver.run_settled();
    ensure(driver.state().views.trailing_studio.table_decimals.is_none(), "table B must stay Auto (None)")?;

    // Active egui grid inline edit is flushed by `take_active_grid_inline_edit_intents` (`CB-1831`).
    driver.state_mut().app.egui_views.column_grid.inline_edit = Some(curvebook_ui_egui::egui_shell::data_grid::GridInlineEditBuffer {
        sheet_id: SheetId::new("ds-b"),
        target: curvebook_ui_egui::egui_shell::data_grid::GridInlineEditTarget::Cell(GridCellCoord::new(1, 0, 0)),
        draft: String::from("42.25"),
        focused_once: true,
    });
    let mut intents = curvebook_ui_egui::egui_shell::data_grid::take_active_grid_inline_edit_intents(&mut driver.state_mut().app, None);
    let _ = intents.commit_all_if_settled(&mut driver.state_mut().app, false);
    let ds_b = driver.state().app.document().data_sheet(&SheetId::new("ds-b")).ok_or("missing ds-b")?;
    ensure(
        ds_b.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()) == Some(42.25),
        "flushing active grid inline edit must commit typed value to document",
    )?;
    Ok(())
}

#[test]
fn plate_blank_toggle_keeps_hand_assigned_roles_and_never_auto_blanks_row_a_cb1833_cb1834() -> TestRes {
    let app = UiApp::new();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    driver.state_mut().intents.push_ui("ui.import.reshape.open", json!({ "mode": "plate_96" }));
    let _ = commit_shell_intents(&mut driver);

    // Assign custom hand-edited roles with zero Blank wells.
    let custom_roles: Vec<serde_json::Value> = (0..96)
        .map(|idx| json!({ "role": "treatment", "group_name": format!("Drug{}", idx / 12), "dilution_x": (idx % 12 + 1) as f64, "replicate": 1 }))
        .collect();
    driver.state_mut().app.grid.import_reshape.plate_roles = custom_roles.clone();
    sync_app_to_driver(&mut driver);

    // Ticking "Subtract blank well mean" must preserve all 96 custom roles and surface a status error (`CB-1833`).
    driver.click_widget_id("import.subtract_blank_mean")?;
    let ir = &driver.state().app.grid.import_reshape;
    ensure(ir.subtract_blank_mean, "subtract_blank_mean must be toggled on")?;
    ensure(ir.plate_roles == custom_roles, "ticking subtract_blank_mean must preserve hand-assigned plate_roles")?;
    ensure(
        matches!(ir.plate_status_message, Some((curvebook_ui_egui::import_state::PlateStatusKind::Error, ref msg)) if msg.contains("Blank")),
        format!("expected warning/error asking for Blank wells, got {:?}", ir.plate_status_message),
    )?;

    // Pasting plate values while `subtract_blank_mean == true` and roles uninitialized must NOT mark row A as Blank (`CB-1834`).
    driver.state_mut().app.grid.import_reshape.plate_roles.clear();
    let vals = (1..=96).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    driver.state_mut().intents.push(UiIntent::SetImportReshapePlateValuesText { text: vals, ensure_default_roles: true });
    let _ = commit_shell_intents(&mut driver);
    let roles_after = &driver.state().app.grid.import_reshape.plate_roles;
    ensure(roles_after.len() == 96, "expected 96 initialized roles")?;
    ensure(!roles_after.iter().any(|r| r.as_str() == Some("Blank")), "default plate initialization must never silently assign Row A as Blank")?;
    Ok(())
}

/// Inserting a column must not turn a formula draft against another column.
#[test]
fn formula_draft_stays_with_its_variable_when_a_column_is_inserted() -> TestRes {
    use crate::studio_and_footer::click_studio_inspector;
    let titles = |driver: &EguiHumanPathDriver<'_, ShellTestState>| -> Vec<(String, bool)> {
        let TableArchetype::MultipleVariables(mv) = &driver.state().app.session().document().data_sheets[0].archetype else {
            panic!("variables table")
        };
        mv.variables.iter().map(|v| (v.title.clone(), matches!(v.source, curvebook_doc::VariableSource::Calculated { .. }))).collect()
    };
    // `None` is a new calculated column.
    for (chip, target) in [("inspector.mv.new_calc_col", None), ("inspector.mv.col.4", Some("Clean")), ("inspector.mv.col.2", Some("Dose"))] {
        for at in [0, 2, 5] {
            let mut driver = make_commit_driver(build_integrity_demo_app());
            driver.run_settled();
            click_studio_inspector(&mut driver, chip)?;
            click_studio_inspector(&mut driver, "inspector.mv.formula_input")?;
            driver.type_text("[Response] * 2")?;
            let before = titles(&driver);
            exec(&mut driver.state_mut().app, "table.insertColumn", json!({ "sheet_id": "mv-demo", "at_col": at, "title": "Inserted" }))?;
            driver.run_settled();
            click_studio_inspector(&mut driver, "inspector.mv.apply_formula")?;
            driver.run_settled();
            if target.is_some() {
                ensure(
                    driver.state().views.trailing_studio.mv.overwrite_confirm.is_some(),
                    format!("applying formula to nonempty entered column must prompt for confirmation; {chip}, insert at {at}"),
                )?;
                driver.click_widget_id("mv.overwrite_confirm.overwrite")?;
                driver.run_settled();
            }
            let after = titles(&driver);
            let calculated: Vec<&str> = after.iter().filter(|(_, calc)| *calc).map(|(title, _)| title.as_str()).collect();
            let case = format!("{chip}, insert at {at}: {after:?}");
            ensure(calculated.len() == 1, format!("one formula is stored; {case}"))?;
            match target {
                Some(title) => ensure(calculated == [title] && after.len() == before.len() + 1, format!("the formula belongs to {title}; {case}"))?,
                None => {
                    ensure(after.len() == before.len() + 2, format!("the formula makes a new column; {case}"))?;
                    ensure(after.last().is_some_and(|(_, calc)| *calc), format!("the new column comes last; {case}"))?;
                    // The added column is then the selected one.
                    let selected = driver.state().views.trailing_studio.mv.selected_col;
                    ensure(selected + 1 == after.len(), format!("column {selected} is selected; {case}"))?;
                }
            }
            for (title, _) in &before {
                ensure(after.iter().any(|(t, _)| t == title), format!("{title} is still there; {case}"))?;
            }
        }
    }
    Ok(())
}

/// R39.4 (`EW-A06` + `EW-A07`): Rendered AccessKit test covering the overwrite confirmation modal
/// (safe new-column-first default, Cancel, Create New, Overwrite + Undo, Formula Bar path, immediate
/// empty/calculated path) and searchable variable/function insertion, rename, and syntax errors.
#[test]
fn formula_overwrite_confirm_and_searchable_insertion_workflow() -> TestRes {
    use crate::studio_and_footer::click_studio_inspector;
    use curvebook_doc::{CellCoord, CellValue, VariableSource};

    let mut app = build_integrity_demo_app();
    // Mark two cells in `Dose` (col 2) excluded (one with a note) to verify SP5.1 disclosure and Undo restoration.
    exec(
        &mut app,
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "mv-demo", "row": 0, "col": 2, "reason_tag": "outlier", "note": "keep note" }),
    )?;
    exec(&mut app, "table.excludeCellsWithReason", json!({ "sheet_id": "mv-demo", "row": 1, "col": 2, "reason_tag": "technical" }))?;
    let mut driver = make_commit_driver(app);
    driver.run_settled();

    // 1. EW-A06 via Trailing Studio: nonempty Entered column `Dose` (col 2) opens confirm modal.
    click_studio_inspector(&mut driver, "inspector.mv.col.2")?;
    click_studio_inspector(&mut driver, "inspector.mv.formula_input")?;
    driver.type_text("[Response] * 2")?;
    click_studio_inspector(&mut driver, "inspector.mv.apply_formula")?;
    driver.run_settled();

    let modal = driver.frame_meta().find_by_widget_id("dialog.mv_formula_overwrite_confirm").ok_or("missing overwrite confirm modal")?;
    ensure(modal.role == "dialog" && !modal.label.trim().is_empty(), "overwrite modal must expose dialog role + label")?;
    ensure(
        driver.frame_meta().find_by_widget_id("mv.overwrite_confirm.create_new").is_some()
            && driver.frame_meta().find_by_widget_id("mv.overwrite_confirm.overwrite").is_some()
            && driver.frame_meta().find_by_widget_id("mv.overwrite_confirm.cancel").is_some(),
        "overwrite modal must render Create New Calculated Column, Overwrite Column, and Cancel",
    )?;
    // Safe default `Create New Calculated Column` is active first / primary.
    let create_new_btn = driver.frame_meta().find_by_widget_id("mv.overwrite_confirm.create_new").ok_or("missing create_new")?;
    let overwrite_btn = driver.frame_meta().find_by_widget_id("mv.overwrite_confirm.overwrite").ok_or("missing overwrite")?;
    ensure(create_new_btn.enabled && overwrite_btn.enabled, "modal action buttons must be enabled")?;
    ensure(
        driver.state().views.trailing_studio.mv.overwrite_confirm.as_ref().is_some_and(|c| c.excluded_cell_count == 2),
        "overwrite confirm modal must record 2 excluded cells in Dose",
    )?;
    let ak_has_warning = driver.accesskit_tree().is_some_and(|tree| {
        tree.nodes.iter().any(|(_, node)| {
            node.label().is_some_and(|l| l.contains("2 exclusions in this column will be cleared."))
                || node.value().is_some_and(|v| v.contains("2 exclusions in this column will be cleared."))
        })
    });
    ensure(ak_has_warning, "overwrite confirm modal must disclose cleared exclusions count")?;

    // 1a. Cancel dismisses modal, keeps draft intact, and leaves `Dose` untouched.
    driver.click_widget_id("mv.overwrite_confirm.cancel")?;
    driver.run_settled();
    ensure(driver.state().views.trailing_studio.mv.overwrite_confirm.is_none(), "cancel must clear overwrite modal")?;
    ensure(driver.state().views.trailing_studio.mv.formula_draft.contains("[Response]"), "cancel must keep formula draft intact")?;
    {
        let TableArchetype::MultipleVariables(mv) = &driver.state().app.session().document().data_sheets[0].archetype else {
            return Err(String::from("expected MultipleVariables"));
        };
        ensure(mv.variables[2].source == VariableSource::Entered, "cancel must leave Dose as Entered")?;
    }

    // 1b. Create New Calculated Column appends a calculated column and leaves `Dose` untouched.
    click_studio_inspector(&mut driver, "inspector.mv.apply_formula")?;
    driver.run_settled();
    driver.click_widget_id("mv.overwrite_confirm.create_new")?;
    driver.run_settled();
    {
        let TableArchetype::MultipleVariables(mv) = &driver.state().app.session().document().data_sheets[0].archetype else {
            return Err(String::from("expected MultipleVariables"));
        };
        ensure(mv.variables[2].source == VariableSource::Entered, "Create New must leave Dose intact")?;
        ensure(
            mv.variables.last().is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. })),
            "Create New must append a Calculated column",
        )?;
    }

    // 1c. Overwrite Column replaces `Dose` in one undoable transaction; Undo restores cell + exclusion note.
    click_studio_inspector(&mut driver, "inspector.mv.col.2")?;
    click_studio_inspector(&mut driver, "inspector.mv.formula_input")?;
    driver.press_key("a", KeyModifiers { ctrl: true, ..Default::default() })?;
    driver.type_text("[Response] * 3")?;
    click_studio_inspector(&mut driver, "inspector.mv.apply_formula")?;
    driver.run_settled();
    driver.click_widget_id("mv.overwrite_confirm.overwrite")?;
    driver.run_settled();
    {
        let ds = &driver.state().app.session().document().data_sheets[0];
        let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
            return Err(String::from("expected MV"));
        };
        ensure(matches!(mv.variables[2].source, VariableSource::Calculated { .. }), "Overwrite must convert Dose to Calculated")?;
    }
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    driver.run_settled();
    {
        let ds = &driver.state().app.session().document().data_sheets[0];
        let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
            return Err(String::from("expected MV"));
        };
        ensure(mv.variables[2].source == VariableSource::Entered, "Undo must restore Dose as Entered")?;
        ensure(mv.variables[2].cells[0].excluded, "Undo must restore excluded flag on Dose[0]")?;
        ensure(matches!(mv.variables[2].cells[0].value, CellValue::Number(_)), "Undo must restore numeric value on Dose[0]")?;
        ensure(ds.exclusion_note(CellCoord::new(0, 2, 0)).map(|n| n.note.as_str()) == Some("keep note"), "Undo must restore exclusion note")?;
    }

    // 1d. Formula Bar path also prompts instead of overwriting entered data immediately.
    {
        let app = &mut driver.state_mut().app;
        let doc = app.session().document().clone();
        let ds = &doc.data_sheets[0];
        app.grid.formula_bar.open_for_column(ds, 2, Some(&doc));
        app.grid.formula_bar.set_input("= [Response] + 1", None, &doc);
    }
    driver.state_mut().intents.push(UiIntent::CommitFormulaBar);
    let _ = commit_shell_intents(&mut driver);
    driver.run_settled();
    ensure(
        driver.state().views.trailing_studio.mv.overwrite_confirm.as_ref().is_some_and(|c| c.close_formula_bar_on_commit),
        "formula bar commit on nonempty Entered col must open overwrite confirm modal",
    )?;
    driver.click_widget_id("mv.overwrite_confirm.cancel")?;
    driver.run_settled();
    ensure(driver.state().app.grid.formula_bar.active, "cancelling overwrite confirm must keep formula bar open")?;

    // 2. EW-A07 separately verified: searchable variable list (with Col ref + role badge), function filter, caret insertion & syntax error.
    click_studio_inspector(&mut driver, "inspector.mv.new_calc_col")?;
    driver.state_mut().views.trailing_studio.mv.var_filter = String::from("Col C");
    driver.run_settled();
    let var_chip = driver.frame_meta().find_by_widget_id("inspector.mv.insert_var.2").ok_or("expected Col C (Dose) chip")?;
    ensure(var_chip.label.contains("Col C") && var_chip.label.contains("[Dose]"), format!("expected Col C + [Dose] in label: {}", var_chip.label))?;
    ensure(driver.frame_meta().find_by_widget_id("inspector.mv.insert_var.0").is_none(), "var_filter must hide non-matching Col A")?;

    // Seed formula, insert filtered `Col C` (`Dose`) token at caret index 0 without discarding existing text.
    driver.state_mut().views.trailing_studio.mv.formula_draft = String::from("+ 1");
    driver.state_mut().views.trailing_studio.mv.formula_caret = Some(0);
    driver.run_settled();
    click_studio_inspector(&mut driver, "inspector.mv.insert_var.2")?;
    driver.run_settled();
    ensure(
        driver.state().views.trailing_studio.mv.formula_draft.starts_with("[Dose]")
            && driver.state().views.trailing_studio.mv.formula_draft.ends_with("+ 1"),
        format!("caret insertion must preserve existing text: {:?}", driver.state().views.trailing_studio.mv.formula_draft),
    )?;
    driver.state_mut().views.trailing_studio.mv.var_filter.clear();

    // Syntax error surfaces inline and disables apply.
    driver.state_mut().views.trailing_studio.mv.formula_draft = String::from("log10(");
    driver.run_settled();
    let apply_bad = driver.frame_meta().find_by_widget_id("inspector.mv.apply_formula").ok_or("missing apply button")?;
    ensure(!apply_bad.enabled, "apply button must stay disabled on syntax error")?;
    Ok(())
}
