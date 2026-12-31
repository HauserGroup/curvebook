//! Unit tests for five-stage Import Wizard steps, live-link block reshape forwarding,
//! thousands-separator parsing & conflict rejection, and preset persistence helpers.

use std::borrow::Cow;
use std::sync::Arc;

use curvebook_doc::{CellCoord, CellValue, ErrorCode, ImportReshapeMode, SheetCellRange, SheetId};
use curvebook_engine::ExternalPathPolicy;

use super::commit::{commit_wizard_import, validate_decimate_draft, validate_opt_window};
use super::preview::prepare_wizard_import_data;
use super::steps::{render_step_placement, reset_wizard_defaults, sync_wizard_filter_from_drafts, wizard_block_reshape_to_import_reshape_mode};
use crate::UiApp;
use crate::dialogs_canvas::{ImportThousandsSeparator, ImportWizardSavedPreset, WizardBlockReshape, WizardColumnSplitMode};
use crate::egui_shell::import_wizard::{ImportModalCtx, ImportWizardEguiState, ImportWizardPipelineDraft, ImportWizardStep};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
use crate::grid_view::ImportOriginKind;
use crate::import_state::{ImportState, SpreadsheetFileKind, XlsxSheetInfo};
use crate::workspace_prefs::{extract_import_wizard_preset_from_preferences_extra, write_import_wizard_preset_to_preferences_extra};

#[test]
fn reset_wizard_defaults_preserves_source_identity_and_path_policy() {
    let mut draft = ImportWizardPipelineDraft {
        active_step: ImportWizardStep::Metadata,
        filter_predicate_draft: String::from("PASS"),
        block_reshape: WizardBlockReshape::Plate96,
        ..ImportWizardPipelineDraft::default()
    };
    let bytes: Arc<[u8]> = Arc::from([1_u8, 2, 3, 4]);
    let sheet_info = XlsxSheetInfo { index: 0, name: String::from("Assay"), rows: 10, cols: 4, hidden: false, selected: true };
    let mut wiz = ImportState {
        open: true,
        revision: 7,
        origin_kind: ImportOriginKind::XlsxWorkbook,
        file_kind: SpreadsheetFileKind::Xlsx,
        file_path: String::from("/data/assay.xlsx"),
        file_name: String::from("assay.xlsx"),
        raw_text: String::from("A,B\n1,2\n"),
        raw_bytes_cache: Arc::clone(&bytes),
        xlsx_loaded_from_path: true,
        path_policy: ExternalPathPolicy::RejectExternal,
        source_sheet_id: Some(SheetId::new("src-1")),
        source_tab_id: Some(String::from("tab-0")),
        source_range: SheetCellRange::default(),
        xlsx_sheets: vec![sheet_info.clone()],
        active_preview_sheet_index: 0,
        target_sheet_id: Some(SheetId::new("dst-1")),
        delimiter: ';',
        decimal_separator: ',',
        thousands_separator: ImportThousandsSeparator::Period,
        skip_rows: 3,
        provenance_note: String::from("custom note"),
        ..ImportState::default()
    };

    reset_wizard_defaults(&mut draft, &mut wiz);

    assert_eq!(wiz.origin_kind, ImportOriginKind::XlsxWorkbook);
    assert_eq!(wiz.file_kind, SpreadsheetFileKind::Xlsx);
    assert_eq!(wiz.file_path, "/data/assay.xlsx");
    assert_eq!(wiz.file_name, "assay.xlsx");
    assert_eq!(wiz.raw_text, "A,B\n1,2\n");
    assert_eq!(&*wiz.raw_bytes_cache, &[1_u8, 2, 3, 4]);
    assert!(wiz.xlsx_loaded_from_path);
    assert_eq!(wiz.path_policy, ExternalPathPolicy::RejectExternal);
    assert_eq!(wiz.source_sheet_id, Some(SheetId::new("src-1")));
    assert_eq!(wiz.source_tab_id.as_deref(), Some("tab-0"));
    assert_eq!(wiz.xlsx_sheets, vec![sheet_info]);
    assert_eq!(wiz.target_sheet_id, Some(SheetId::new("dst-1")));
    assert_eq!(wiz.revision, 8);
    assert_eq!(wiz.delimiter, '\t');
    assert_eq!(wiz.decimal_separator, '.');
    assert_eq!(wiz.thousands_separator, ImportThousandsSeparator::Auto);
    assert_eq!(wiz.skip_rows, 0);
    assert!(wiz.provenance_note.is_empty());
    assert_eq!(draft.block_reshape, WizardBlockReshape::None);

    // `CB-1566`: Resetting defaults on a loaded CSV or decimal-comma source must re-detect
    // delimiter, decimal separator, and header rows instead of collapsing to tab + dot.
    let mut csv_wiz = ImportState {
        open: true,
        origin_kind: ImportOriginKind::ExternalDelimitedFile,
        file_kind: SpreadsheetFileKind::Csv,
        file_name: String::from("assay.csv"),
        raw_text: String::from("A,B\n1,2\n3,4\n"),
        delimiter: '\t',
        decimal_separator: ',',
        ..ImportState::default()
    };
    reset_wizard_defaults(&mut draft, &mut csv_wiz);
    assert_eq!(csv_wiz.delimiter, ',');
    assert_eq!(csv_wiz.decimal_separator, '.');
    assert_eq!(csv_wiz.header_rows, 1);

    let mut semi_wiz = ImportState {
        open: true,
        origin_kind: ImportOriginKind::ExternalDelimitedFile,
        file_kind: SpreadsheetFileKind::Csv,
        file_name: String::from("de.csv"),
        raw_text: String::from("X;Y\n1,5;2,5\n3,0;4,25\n"),
        delimiter: '\t',
        decimal_separator: '.',
        ..ImportState::default()
    };
    reset_wizard_defaults(&mut draft, &mut semi_wiz);
    assert_eq!(semi_wiz.delimiter, ';');
    assert_eq!(semi_wiz.decimal_separator, ',');
    assert_eq!(semi_wiz.header_rows, 1);
}

#[test]
fn stage4_hides_block_dimension_inputs_for_fixed_plate_presets() {
    let app = UiApp::new();
    let tokens = Tokens::default();
    let ctx = egui::Context::default();

    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    for (mode, expect_inputs) in [
        (WizardBlockReshape::None, false),
        (WizardBlockReshape::Plate96, false),
        (WizardBlockReshape::Plate384, false),
        (WizardBlockReshape::RowWrapBlock, true),
    ] {
        let mut state = ImportWizardEguiState::default();
        state.wizard.block_reshape = mode;
        let mut meta = FrameInspectMeta { viewport_rect: viewport, ..Default::default() };
        let mut intents = PendingUiIntents::default();
        let raw = egui::RawInput { screen_rect: Some(viewport), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut modal_cx = ImportModalCtx {
                    app: &app,
                    state: &mut state,
                    wiz: Cow::Borrowed(&app.grid.import),
                    wiz_dirty: false,
                    tokens: &tokens,
                    meta: &mut meta,
                    intents: &mut intents,
                };
                render_step_placement(ui, &mut modal_cx);
            });
        });
        out.textures_delta.clear();
        let has_vals = meta.entries.iter().any(|e| e.widget_id == "import_paste.input.plate_values_per_row");
        let has_rows = meta.entries.iter().any(|e| e.widget_id == "import_paste.input.plate_rows_per_dataset");
        assert_eq!(has_vals, expect_inputs, "mode={mode:?} plate_values_per_row visibility");
        assert_eq!(has_rows, expect_inputs, "mode={mode:?} plate_rows_per_dataset visibility");
    }
}

#[test]
fn row_filters_preserve_header_and_invalid_windows_return_err_cb1821_cb1836() {
    let app = UiApp::new();
    let mut wiz = ImportState {
        open: true,
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        header_rows: 1,
        raw_text: String::from("Group,Val\nA,10\nB,20\nA,30\nB,40\n"),
        ..ImportState::default()
    };
    let mut draft = ImportWizardPipelineDraft { filter_predicate_draft: String::from("A"), ..ImportWizardPipelineDraft::default() };
    let prep_text = prepare_wizard_import_data(&app, &wiz, &draft, false);
    assert_eq!(prep_text.grid.len(), 3, "header + 2 matching rows");
    assert_eq!(prep_text.grid[0][0], curvebook_doc::Cell::text("Group"), "text filter must preserve header row");

    // Row window & decimate must also preserve header row (`CB-1821`).
    draft.filter_predicate_draft.clear();
    wiz.filter.row_window = Some((1, 2));
    wiz.filter.decimate_every_k = Some(2);
    let prep_win = prepare_wizard_import_data(&app, &wiz, &draft, false);
    assert_eq!(prep_win.grid.len(), 2, "header + decimated data row");
    assert_eq!(prep_win.grid[0][0], curvebook_doc::Cell::text("Group"), "row_window + decimate must preserve header row");
    assert_eq!(prep_win.grid[1][0], curvebook_doc::Cell::text("B"));

    // Invalid ranges (`20..10`, `abc`, decimate `0`) must error instead of importing everything (`CB-1836`).
    assert!(validate_opt_window("Row range", "20", "10").is_err());
    assert!(validate_opt_window("Row range", "abc", "").is_err());
    assert!(validate_opt_window("Column range", "", "xyz").is_err());
    assert!(validate_decimate_draft("0").is_err());
    assert!(validate_decimate_draft("bad").is_err());
    assert_eq!(validate_opt_window("Row range", "2", "5").expect("valid"), Some((2, 5)));
}

#[test]
fn split_import_preserves_all_data_rows_for_1_2_and_3_header_rows_cb1923() {
    let cases = [
        (1_usize, "Dose,Resp,Grp\n1,10,a\n2,20,a\n3,30,b\n4,40,b\n"),
        (2_usize, "Dose,Resp,Grp\nLow,High,Tag\n1,10,a\n2,20,a\n3,30,b\n4,40,b\n"),
        (3_usize, "Exp,Exp,Meta\nDose,Resp,Grp\nLow,High,Tag\n1,10,a\n2,20,a\n3,30,b\n4,40,b\n"),
    ];
    for (hdr_n, csv) in cases {
        let mut app = UiApp::new();
        let mut wiz = ImportState {
            open: true,
            origin_kind: ImportOriginKind::Clipboard,
            delimiter: ',',
            raw_text: String::from(csv),
            split_by_column: Some(2),
            ..ImportState::default()
        };
        wiz.set_header_rows(hdr_n);
        let mut state = ImportWizardEguiState::default();
        state.wizard.split_filter_mode = WizardColumnSplitMode::SplitByColumn;
        state.wizard.split_filter_col_draft = String::from("2");
        let tokens = Tokens::default();
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::new();
        let mut cx = ImportModalCtx {
            app: &app,
            state: &mut state,
            wiz: Cow::Owned(wiz),
            wiz_dirty: false,
            tokens: &tokens,
            meta: &mut meta,
            intents: &mut intents,
        };
        commit_wizard_import(&mut cx);
        let commit_state = state.wizard.pending_commit.as_ref().and_then(|p| p.commit_state.as_deref()).expect("pending commit state");
        assert_eq!(commit_state.header_rows, 1, "merged grid must clamp header_rows to 1 for hdr_n={hdr_n}");
        app.grid.import = commit_state.clone();
        crate::import_state::commit_import(&mut app, crate::import_state::ImportCommitMode::Wizard).expect("commit split import");
        let sheet_a = app
            .document()
            .data_sheets
            .iter()
            .find(|s| s.title.ends_with("— a") || s.title.contains("(a)") || s.title == "a" || s.title.contains("a"))
            .expect("split sheet a");
        assert_eq!(
            sheet_a.archetype.row_count(),
            2,
            "hdr_n={hdr_n}: group `a` must keep both data rows (got {} sheets: {:?})",
            app.document().data_sheets.len(),
            app.document().data_sheets.iter().map(|s| &s.title).collect::<Vec<_>>()
        );
        let title0 = sheet_a.archetype.column_title(0).unwrap_or("");
        assert!(!title0.contains('1'), "hdr_n={hdr_n}: first data row must not leak into column title `{title0}`");
        assert_eq!(sheet_a.x_or_time_cell(0, 0).map(|c| &c.value), Some(&CellValue::Number(1.0)));
        assert_eq!(sheet_a.x_or_time_cell(1, 0).map(|c| &c.value), Some(&CellValue::Number(2.0)));
        assert_eq!(sheet_a.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(10.0)));
        assert_eq!(sheet_a.cell(CellCoord::new(1, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(20.0)));
    }
}

#[test]
fn default_import_state_propagates_header_and_syncs_missing_sentinels_cb1924_cb1925() {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", serde_json::json!({ "title": "Target", "kind": "column", "cols": 2, "rows": 4 })).expect("create target");
    let target_id = app.document().data_sheets[0].id.clone();

    // CB-1924: Default ImportState shows 1 header row and must paste header as column titles, not row 0 data.
    let mut wiz = ImportState {
        open: true,
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: ',',
        raw_text: String::from("A,B\n1,2\n3,4\n"),
        target_existing_sheet: true,
        target_sheet_id: Some(target_id.clone()),
        ..ImportState::default()
    };
    assert!(wiz.has_header_row());
    assert!(wiz.placement.propagate_title_header);
    let intent = wiz.build_command_intent(&target_id, Some(app.document()));
    assert_eq!(intent.params["propagate_title_header"], serde_json::json!(true));
    app.grid.import = wiz.clone();
    crate::import_state::commit_import_paste_dialog(&mut app).expect("paste with default header");
    let ds = app.document().data_sheet(&target_id).expect("target");
    assert_eq!(ds.archetype.column_title(0), Some("A"));
    assert_eq!(ds.archetype.column_title(1), Some("B"));
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(1.0)));

    // CB-1925: Missing sentinels typed in wizard draft must populate `filter.missing_sentinels`
    // and execute end-to-end through `table.pasteLink` via both `build_command_intent` and
    // `commit_import_paste_dialog` (live external CSV with `-99` -> `CellValue::Empty`).
    let tmp = curvebook_testkit::TempDirGuard::new("cb1925_live_link").expect("temp dir");
    let csv_path = tmp.path().join("sentinels.csv");
    std::fs::write(&csv_path, "A,B\n-99,2\n3,4\n").expect("write csv");
    let csv_path_str = csv_path.to_string_lossy().into_owned();
    app.session.set_path_policy(ExternalPathPolicy::unconstrained());

    wiz.origin_kind = ImportOriginKind::ExternalDelimitedFile;
    wiz.file_path = csv_path_str.clone();
    wiz.raw_text = String::from("A,B\n-99,2\n3,4\n");
    wiz.is_live_link = true;
    wiz.link_id = String::from("link-intent");
    let draft = ImportWizardPipelineDraft { missing_tokens_draft: String::from("-99, N/A, ."), ..ImportWizardPipelineDraft::default() };
    sync_wizard_filter_from_drafts(&mut wiz, &draft).expect("sync filter drafts");
    let spec = wiz.to_link_spec(Some(app.document()));
    assert_eq!(spec.filter.missing_sentinels, vec![String::from("-99"), String::from("N/A"), String::from(".")]);

    // Path 1: wizard `build_command_intent` -> `table.pasteLink`.
    app.execute_command("sheet.createData", serde_json::json!({ "title": "LinkIntent", "kind": "column", "cols": 2, "rows": 4 }))
        .expect("create intent target");
    let intent_target = app.document().data_sheets[1].id.clone();
    let link_intent = wiz.build_command_intent(&intent_target, Some(app.document()));
    assert_eq!(link_intent.command_id, "table.pasteLink");
    app.execute_command(&link_intent.command_id, link_intent.params).expect("execute wizard pasteLink");
    let ds_intent = app.document().data_sheet(&intent_target).expect("intent target");
    assert_eq!(ds_intent.archetype.column_title(0), Some("A"));
    assert_eq!(ds_intent.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Empty));
    assert_eq!(ds_intent.cell(CellCoord::new(0, 1, 0)).map(|c| &c.value), Some(&CellValue::Number(2.0)));

    // Path 2: `commit_import_paste_dialog` live-link (both populated `raw_text` and empty `raw_text` -> `commit_external_csv_live`).
    for (idx, raw_text) in [String::from("A,B\n-99,2\n3,4\n"), String::new()].into_iter().enumerate() {
        app.execute_command("sheet.createData", serde_json::json!({ "title": format!("LinkCommit{idx}"), "kind": "column", "cols": 2, "rows": 4 }))
            .expect("create commit target");
        let commit_target = app.document().data_sheets.last().expect("commit target").id.clone();
        let mut commit_wiz = wiz.clone();
        commit_wiz.raw_text = raw_text;
        commit_wiz.target_sheet_id = Some(commit_target.clone());
        commit_wiz.link_id = format!("link-commit-{idx}");
        app.grid.import = commit_wiz;
        crate::import_state::commit_import_paste_dialog(&mut app).expect("commit live link with custom missing_sentinels");
        let ds_commit = app.document().data_sheet(&commit_target).expect("commit target");
        assert_eq!(ds_commit.archetype.column_title(0), Some("A"));
        assert_eq!(ds_commit.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Empty));
        assert_eq!(ds_commit.cell(CellCoord::new(0, 1, 0)).map(|c| &c.value), Some(&CellValue::Number(2.0)));
    }
}

#[test]
fn live_link_block_reshape_maps_all_modes_and_preserves_shape_on_refresh() {
    // 1. Verify exact mapping for every WizardBlockReshape variant.
    let mut d = ImportWizardPipelineDraft::default();
    assert_eq!(wizard_block_reshape_to_import_reshape_mode(&d), ImportReshapeMode::None);
    d.block_reshape = WizardBlockReshape::Plate96;
    assert_eq!(wizard_block_reshape_to_import_reshape_mode(&d), ImportReshapeMode::ByRows { values_per_row: 12, wrap_after_rows: Some(8) });
    d.block_reshape = WizardBlockReshape::Plate384;
    assert_eq!(wizard_block_reshape_to_import_reshape_mode(&d), ImportReshapeMode::ByRows { values_per_row: 24, wrap_after_rows: Some(16) });
    d.block_reshape = WizardBlockReshape::RowWrapBlock;
    d.plate_values_per_row_draft = String::from("3");
    d.plate_rows_per_dataset_draft = String::from("2");
    assert_eq!(wizard_block_reshape_to_import_reshape_mode(&d), ImportReshapeMode::ByRows { values_per_row: 3, wrap_after_rows: Some(2) });

    // 2. End-to-end live-linked CSV with RowWrapBlock (3 cols x 2 rows per block -> 2 side-by-side blocks = 6 cols x 2 rows).
    let tmp = curvebook_testkit::TempDirGuard::new("r348_live_reshape").expect("temp dir");
    let csv_path = tmp.path().join("plate_blocks.csv");
    std::fs::write(&csv_path, "1,2,3,4,5,6,7,8,9,10,11,12\n").expect("write initial csv");

    let mut app = UiApp::new();
    app.session.set_path_policy(ExternalPathPolicy::unconstrained());
    app.execute_command("sheet.createData", serde_json::json!({ "title": "LiveReshaped", "kind": "column", "cols": 6, "rows": 2 }))
        .expect("create target");
    let target_id = app.document().data_sheets[0].id.clone();

    let mut wiz = ImportState {
        open: true,
        origin_kind: ImportOriginKind::ExternalDelimitedFile,
        file_path: csv_path.to_string_lossy().into_owned(),
        raw_text: String::from("1,2,3,4,5,6,7,8,9,10,11,12\n"),
        delimiter: ',',
        decimal_separator: '.',
        is_live_link: true,
        link_id: String::from("reshaped-link"),
        target_sheet_id: Some(target_id.clone()),
        ..ImportState::default()
    };
    wiz.set_header_rows(0);

    let mut state = ImportWizardEguiState::default();
    state.wizard.block_reshape = WizardBlockReshape::RowWrapBlock;
    state.wizard.plate_values_per_row_draft = String::from("3");
    state.wizard.plate_rows_per_dataset_draft = String::from("2");

    let tokens = Tokens::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::new();
    let mut cx = ImportModalCtx {
        app: &app,
        state: &mut state,
        wiz: Cow::Owned(wiz),
        wiz_dirty: false,
        tokens: &tokens,
        meta: &mut meta,
        intents: &mut intents,
    };
    commit_wizard_import(&mut cx);
    app.egui_views.import_wizard = state;
    crate::import_state::commit_import(&mut app, crate::import_state::ImportCommitMode::Wizard).expect("commit live reshaped import");

    let ds = app.document().data_sheet(&target_id).expect("target sheet");
    assert_eq!(ds.linked_regions.len(), 1);
    assert_eq!(
        ds.linked_regions[0].spec.placement.reshape,
        ImportReshapeMode::ByRows { values_per_row: 3, wrap_after_rows: Some(2) },
        "live link must persist block_reshape as ImportReshapeMode"
    );
    // Block 0: [[1,2,3], [4,5,6]] in cols 0..3; Block 1: [[7,8,9], [10,11,12]] in cols 3..6.
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(1.0)));
    assert_eq!(ds.cell(CellCoord::new(1, 2, 0)).map(|c| &c.value), Some(&CellValue::Number(6.0)));
    assert_eq!(ds.cell(CellCoord::new(0, 3, 0)).map(|c| &c.value), Some(&CellValue::Number(7.0)));
    assert_eq!(ds.cell(CellCoord::new(1, 5, 0)).map(|c| &c.value), Some(&CellValue::Number(12.0)));

    // 3. Mutate the external CSV on disk and refresh the live link: reshape must be preserved!
    std::fs::write(&csv_path, "101,102,103,104,105,106,107,108,109,110,111,112\n").expect("update csv");
    app.execute_command("project.recalculate", serde_json::json!({ "include_external_links": true })).expect("refresh reshaped live link");
    let ds_after = app.document().data_sheet(&target_id).expect("target sheet after refresh");
    assert_eq!(ds_after.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(101.0)));
    assert_eq!(ds_after.cell(CellCoord::new(1, 2, 0)).map(|c| &c.value), Some(&CellValue::Number(106.0)));
    assert_eq!(ds_after.cell(CellCoord::new(0, 3, 0)).map(|c| &c.value), Some(&CellValue::Number(107.0)));
    assert_eq!(ds_after.cell(CellCoord::new(1, 5, 0)).map(|c| &c.value), Some(&CellValue::Number(112.0)));
}

#[test]
fn thousands_separator_preview_import_and_conflict_rejection() {
    let mut app = UiApp::new();
    let draft = ImportWizardPipelineDraft::default();

    // 1. Preview parsing with explicit Comma, None, Period (comma-decimal), and Space.
    let mut wiz = ImportState {
        open: true,
        origin_kind: ImportOriginKind::Clipboard,
        delimiter: '\t',
        decimal_separator: '.',
        thousands_separator: ImportThousandsSeparator::Comma,
        raw_text: String::from("Val\n1,234\n5,678.5\n"),
        ..ImportState::default()
    };
    let prep_comma = prepare_wizard_import_data(&app, &wiz, &draft, false);
    assert_eq!(prep_comma.grid[1][0].value, CellValue::Number(1234.0));
    assert_eq!(prep_comma.grid[2][0].value, CellValue::Number(5678.5));

    // Selecting None leaves "1,234" ungrouped (as literal text rather than 1234.0).
    wiz.thousands_separator = ImportThousandsSeparator::None;
    let prep_none = prepare_wizard_import_data(&app, &wiz, &draft, false);
    assert_eq!(prep_none.grid[1][0].value, CellValue::Text(String::from("1,234")));

    // Space thousands separator under comma-decimal mode ("1 234,5" -> 1234.5).
    wiz.decimal_separator = ',';
    wiz.thousands_separator = ImportThousandsSeparator::Space;
    wiz.raw_text = String::from("Val\n1 234,5\n2 500\n");
    let prep_space = prepare_wizard_import_data(&app, &wiz, &draft, false);
    assert_eq!(prep_space.grid[1][0].value, CellValue::Number(1234.5));
    assert_eq!(prep_space.grid[2][0].value, CellValue::Number(2500.0));

    // Period thousands separator under comma-decimal mode ("1.234" -> 1234.0 vs None -> 1.234).
    wiz.thousands_separator = ImportThousandsSeparator::Period;
    wiz.raw_text = String::from("Val\n1.234\n");
    let prep_eu = prepare_wizard_import_data(&app, &wiz, &draft, false);
    assert_eq!(prep_eu.grid[1][0].value, CellValue::Number(1234.0));
    wiz.thousands_separator = ImportThousandsSeparator::None;
    let prep_eu_none = prepare_wizard_import_data(&app, &wiz, &draft, false);
    assert_eq!(prep_eu_none.grid[1][0].value, CellValue::Number(1.234));

    // 2. UI conflict guards: cannot pick thousands == decimal, and switching decimal auto-resets conflicting thousands.
    wiz.decimal_separator = '.';
    assert!(!wiz.choose_thousands_separator(ImportThousandsSeparator::Period), "Period must be rejected when decimal is `.`");
    assert!(wiz.choose_thousands_separator(ImportThousandsSeparator::Comma));
    assert_eq!(wiz.thousands_separator, ImportThousandsSeparator::Comma);
    wiz.choose_decimal_separator(',');
    assert_eq!(wiz.thousands_separator, ImportThousandsSeparator::None, "switching decimal to `,` must auto-reset conflicting `,` thousands");
    assert!(!wiz.choose_thousands_separator(ImportThousandsSeparator::Comma), "Comma must be rejected when decimal is `,`");

    // 3. Engine `table.importCsv` & `table.paste` one-off `thousands_separator` and conflict rejection.
    let res_csv = app
        .execute_command(
            "table.importCsv",
            serde_json::json!({
                "sheet_id": "ts-csv",
                "title": "Thousands CSV",
                "archetype": "Column",
                "csv": "Val\n1,234\n2,500\n",
                "delimiter": "\t",
                "decimal_separator": ".",
                "thousands_separator": ",",
                "has_header": true
            }),
        )
        .expect("table.importCsv with thousands_separator=,");
    assert!(res_csv.mutated);
    let ds_csv = app.document().data_sheet(&SheetId::new("ts-csv")).expect("ts-csv");
    assert_eq!(ds_csv.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(1234.0)));
    assert_eq!(ds_csv.cell(CellCoord::new(1, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(2500.0)));

    let err_csv = app
        .execute_command(
            "table.importCsv",
            serde_json::json!({
                "title": "Bad Conflict",
                "archetype": "Column",
                "csv": "Val\n1,234\n",
                "delimiter": "\t",
                "decimal_separator": ",",
                "thousands_separator": ","
            }),
        )
        .expect_err("table.importCsv must reject thousands == decimal");
    assert_eq!(err_csv.code, ErrorCode::BadInput);
    assert_eq!(err_csv.details.as_ref().and_then(|d| d.get("pointer")).and_then(|p| p.as_str()), Some("/thousands_separator"));

    app.execute_command(
        "table.paste",
        serde_json::json!({
            "sheet_id": "ts-csv",
            "text": "1 500,25\n3 000\n",
            "delimiter": "\t",
            "decimal_separator": ",",
            "thousands_separator": " ",
            "anchor": { "row": 0, "col": 0, "subcol": 0 }
        }),
    )
    .expect("table.paste with space thousands separator");
    let ds_pasted = app.document().data_sheet(&SheetId::new("ts-csv")).expect("ts-csv after paste");
    assert_eq!(ds_pasted.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(1500.25)));
    assert_eq!(ds_pasted.cell(CellCoord::new(1, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(3000.0)));

    let err_paste = app
        .execute_command(
            "table.paste",
            serde_json::json!({
                "sheet_id": "ts-csv",
                "text": "1.234\n",
                "delimiter": "\t",
                "decimal_separator": ".",
                "thousands_separator": "."
            }),
        )
        .expect_err("table.paste must reject thousands == decimal");
    assert_eq!(err_paste.code, ErrorCode::BadInput);
    assert_eq!(err_paste.details.as_ref().and_then(|d| d.get("pointer")).and_then(|p| p.as_str()), Some("/thousands_separator"));
}

#[test]
fn import_wizard_preset_preferences_extra_round_trip_and_malformed_rejection() {
    let mut extra = serde_json::Map::new();
    assert_eq!(extract_import_wizard_preset_from_preferences_extra(&extra), Ok(None));

    let preset = ImportWizardSavedPreset {
        delimiter: ';',
        decimal_separator: ',',
        thousands_separator: ImportThousandsSeparator::Period,
        encoding_name: String::from("Latin-1"),
        missing_tokens_draft: String::from("ND, BLQ"),
        block_reshape: WizardBlockReshape::Plate96,
        extract_info_metadata: true,
        ..ImportWizardSavedPreset::default()
    };
    write_import_wizard_preset_to_preferences_extra(&mut extra, Some(&preset));
    assert_eq!(extract_import_wizard_preset_from_preferences_extra(&extra), Ok(Some(preset)));

    // Clearing removes the key completely.
    write_import_wizard_preset_to_preferences_extra(&mut extra, None);
    assert!(!extra.contains_key("import_wizard_preset"));

    // Malformed types and conflicting separators fail cleanly without panicking.
    extra.insert(String::from("import_wizard_preset"), serde_json::json!("not-an-object"));
    assert!(extract_import_wizard_preset_from_preferences_extra(&extra).is_err());

    extra.insert(
        String::from("import_wizard_preset"),
        serde_json::json!({ "delimiter": ",", "decimal_separator": ",", "thousands_separator": "comma" }),
    );
    assert!(extract_import_wizard_preset_from_preferences_extra(&extra).is_err());

    extra.insert(String::from("import_wizard_preset"), serde_json::json!({ "delimiter": ",", "decimal_separator": "x" }));
    assert!(extract_import_wizard_preset_from_preferences_extra(&extra).is_err());
}

#[test]
fn wizard_sentinel_controls_expose_accesskit_and_reject_conflicting_tokens() {
    let mut wiz = ImportState { raw_text: String::from("A,B,C\n0,ND,QC_FAIL\n"), delimiter: ',', decimal_separator: '.', ..ImportState::default() };
    let mut state = ImportWizardPipelineDraft {
        missing_tokens_draft: String::from("ND, NA"),
        excluded_tokens_draft: String::from("QC_FAIL"),
        ..ImportWizardPipelineDraft::default()
    };
    assert!(super::steps::validate_wizard_filter_drafts(&wiz, &state).is_ok());
    super::steps::sync_wizard_filter_from_drafts(&mut wiz, &state).expect("non-conflicting sentinels sync cleanly");
    assert_eq!(wiz.filter.missing_sentinels, vec![String::from("ND"), String::from("NA")]);
    assert_eq!(wiz.filter.excluded_sentinels, vec![String::from("QC_FAIL")]);

    // Conflicting token blocks validation and sync with an explicit message naming the token.
    state.excluded_tokens_draft = String::from("na, QC_FAIL");
    let err = super::steps::validate_wizard_filter_drafts(&wiz, &state).expect_err("overlapping token must be rejected");
    assert!(err.contains("na"), "expected offending token in error, got {err}");

    // Render Stage 1 Source step and verify AccessKit nodes for both sentinel inputs.
    let ctx = egui::Context::default();
    let app = UiApp::new();
    let tokens = crate::egui_shell::Tokens::default();
    let mut meta = crate::egui_shell::FrameInspectMeta::default();
    let mut intents = crate::egui_shell::PendingUiIntents::default();
    let mut egui_state = crate::egui_shell::import_wizard::ImportWizardEguiState {
        wizard: ImportWizardPipelineDraft {
            missing_tokens_draft: String::from("ND"),
            excluded_tokens_draft: String::from("nd"),
            ..ImportWizardPipelineDraft::default()
        },
        ..Default::default()
    };
    let mut cx = super::super::ImportModalCtx {
        app: &app,
        state: &mut egui_state,
        wiz: std::borrow::Cow::Owned(wiz),
        wiz_dirty: false,
        tokens: &tokens,
        meta: &mut meta,
        intents: &mut intents,
    };
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0))), ..Default::default() };
    let mut full_output = ctx.run_ui(raw, |ui| {
        super::source::render_step_source(ui, &mut cx, 1000.0);
    });
    full_output.textures_delta.clear();
    let m_node = cx.meta.find_by_widget_id("import_paste.input.missing_tokens").expect("missing tokens textbox");
    let e_node = cx.meta.find_by_widget_id("import_paste.input.excluded_tokens").expect("excluded tokens textbox");
    assert_eq!(m_node.role, "textbox");
    assert_eq!(m_node.label, "Missing Sentinels");
    assert_eq!(e_node.role, "textbox");
    assert_eq!(e_node.label, "Excluded Sentinels");
    assert!(
        cx.state.wizard.parse_error.as_deref().is_some_and(|msg| msg.contains("Conflicting") && msg.contains("nd")),
        "expected inline conflict error on rendered source step, got {:?}",
        cx.state.wizard.parse_error
    );
}

#[test]
fn wizard_preview_and_serialize_preserve_numeric_excluded_sentinel_for_clipboard_and_csv() {
    let app = UiApp::new();
    for origin in [ImportOriginKind::Clipboard, ImportOriginKind::ExternalDelimitedFile] {
        let wiz = ImportState {
            origin_kind: origin,
            raw_text: String::from("X,Y\n1,-99\n2,5\n"),
            delimiter: ',',
            decimal_separator: '.',
            ..ImportState::default()
        };
        let draft = ImportWizardPipelineDraft { excluded_tokens_draft: String::from("-99"), ..ImportWizardPipelineDraft::default() };
        let prepared = super::preview::prepare_wizard_import_data(&app, &wiz, &draft, true);
        assert_eq!(prepared.grid.len(), 3);
        let excl_cell = &prepared.grid[1][1];
        assert!(excl_cell.excluded, "expected -99 cell to be marked excluded for {origin:?}, got {excl_cell:?}");
        assert_eq!(excl_cell.value, CellValue::Number(-99.0));
        let serialized = super::preview::serialize_grid_for_import(&prepared.grid, ',', '.', true);
        assert!(serialized.contains("-99*"), "expected serialized excluded marker for {origin:?}, got `{serialized}`");
    }
}
