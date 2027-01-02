use super::*;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSetColumn, DescriptiveSpec, ResultStatus, ResultTab, ResultTabKind,
};

fn sample_data_sheet() -> DataSheet {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).expect("column table");
    table.data_sets[0] = DataSetColumn {
        title: String::from("Control"),
        cells: vec![vec![Cell::number(12.5)], vec![Cell::text("Alpha")], vec![Cell::text("alpha")]].into(),
        subcolumn_titles: Vec::new(),
        display_decimals: None,
    };
    table.data_sets[1] = DataSetColumn {
        title: String::from("Treated"),
        cells: vec![vec![Cell::number(125.0)], vec![Cell::text("Beta")], vec![Cell::text("AlphaBeta")]].into(),
        subcolumn_titles: Vec::new(),
        display_decimals: None,
    };
    table.row_titles = vec![String::from("Baseline"), String::from("Peak"), String::from("Recovery")];
    DataSheet::new("ds_find", "Dose Table", TableArchetype::Column(table)).expect("data sheet")
}

fn sample_result_sheet() -> ResultSheet {
    let tab0 = ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Estimate"), String::from("P Value")],
        row_labels: vec![String::from("Slope"), String::from("Intercept")],
        rows: vec![
            vec![ResultCell::Number { value: 2.5, prefix: None, units: None }, ResultCell::Text(String::from("Significant"))],
            vec![ResultCell::Number { value: 0.75, prefix: None, units: None }, ResultCell::Text(String::from("ns"))],
        ],
        footnotes: Vec::new(),
    };
    let tab1 = ResultTab {
        id: String::from("diag"),
        title: String::from("Diagnostics"),
        kind: ResultTabKind::Diagnostics,
        column_headers: vec![String::from("Metric")],
        row_labels: vec![String::from("Slope Check")],
        rows: vec![vec![ResultCell::Text(String::from("Significant drift"))]],
        footnotes: Vec::new(),
    };
    let spec = AnalysisSpec::new("rs_find", "ds_find", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis spec");
    let mut rs = ResultSheet::new(spec).expect("result sheet");
    rs.status = ResultStatus::UpToDate;
    rs.tabs = vec![tab0, tab1].into();
    rs
}

#[test]
fn data_sheet_find_case_and_entire_cell() {
    let ds = sample_data_sheet();

    let ci_sub = find_matches_in_data_sheet(&ds, "alpha", false, false);
    assert_eq!(
        ci_sub,
        vec![
            DataSheetFindMatch::Cell(GridCellCoord::new(1, 0, 0)),
            DataSheetFindMatch::Cell(GridCellCoord::new(2, 0, 0)),
            DataSheetFindMatch::Cell(GridCellCoord::new(2, 1, 0)),
        ]
    );

    let cs_sub = find_matches_in_data_sheet(&ds, "Alpha", true, false);
    assert_eq!(cs_sub, vec![DataSheetFindMatch::Cell(GridCellCoord::new(1, 0, 0)), DataSheetFindMatch::Cell(GridCellCoord::new(2, 1, 0)),]);

    let cs_exact = find_matches_in_data_sheet(&ds, "Alpha", true, true);
    assert_eq!(cs_exact, vec![DataSheetFindMatch::Cell(GridCellCoord::new(1, 0, 0))]);

    let title_matches = find_matches_in_data_sheet(&ds, "control", false, true);
    assert_eq!(title_matches, vec![DataSheetFindMatch::ColumnTitle { col: 0 }]);

    let row_matches = find_matches_in_data_sheet(&ds, "peak", false, true);
    assert_eq!(row_matches, vec![DataSheetFindMatch::RowTitle { row: 1 }]);
}

#[test]
fn result_sheet_find_active_tab_vs_all_tabs() {
    let rs = sample_result_sheet();

    let active_only = find_matches_in_result_sheet(&rs, 0, false, "significant", false, false);
    assert_eq!(active_only, vec![ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 1 }]);

    let all_tabs = find_matches_in_result_sheet(&rs, 0, true, "significant", false, false);
    assert_eq!(
        all_tabs,
        vec![
            ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 1 },
            ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 0 },
        ]
    );

    let exact = find_matches_in_result_sheet(&rs, 0, true, "Significant", true, true);
    assert_eq!(exact, vec![ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 1 }]);

    let row_hdr = find_matches_in_result_sheet(&rs, 0, true, "slope", false, false);
    assert_eq!(
        row_hdr,
        vec![
            ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::RowLabel, row_idx: 0, col_idx: 0 },
            ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::RowLabel, row_idx: 0, col_idx: 0 },
        ]
    );
}

#[test]
fn result_sheet_find_keeps_colliding_header_row_label_and_cell_distinct() {
    let mut rs = sample_result_sheet();
    rs.tabs[0].column_headers[0] = String::from("Mean");
    rs.tabs[0].row_labels[0] = String::from("Mean");
    rs.tabs[0].rows[0][0] = ResultCell::Text(String::from("Mean"));

    let matches = find_matches_in_result_sheet(&rs, 0, false, "Mean", true, true);
    assert_eq!(
        matches,
        vec![
            ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::Header, row_idx: 0, col_idx: 0 },
            ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::RowLabel, row_idx: 0, col_idx: 0 },
            ResultSheetFindMatch { tab_idx: 0, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 0 },
        ]
    );

    let overlay = ResultSheetFindOverlay::from_matches(&matches, 1);
    let hl = overlay.to_results_highlight(0);
    assert!(hl.matching_headers.contains(&0) && hl.active_header.is_none());
    assert!(hl.matching_row_labels.contains(&0) && hl.active_row_label == Some(0));
    assert!(hl.matching_cells.contains(&(0, 0)) && hl.active_match.is_none());
}

#[test]
fn wrap_around_navigation_and_overlays() {
    let mut state = SheetFindBarState::default();
    assert!(!state.all_result_tabs);
    state.step_next(3);
    assert_eq!(state.active_match_index, 1);
    assert!(state.pending_scroll_to_active);
    state.step_next(3);
    assert_eq!(state.active_match_index, 2);
    state.step_next(3);
    assert_eq!(state.active_match_index, 0);
    state.step_prev(3);
    assert_eq!(state.active_match_index, 2);

    let matches = vec![
        DataSheetFindMatch::ColumnTitle { col: 1 },
        DataSheetFindMatch::RowTitle { row: 2 },
        DataSheetFindMatch::Cell(GridCellCoord::new(0, 1, 0)),
    ];
    let overlay = DataSheetFindOverlay::from_matches(&matches, 2);
    let grid_hl = overlay.to_grid_highlight();
    assert_eq!(grid_hl.active_cell, Some(GridCellCoord::new(0, 1, 0)));
    assert!(grid_hl.matching_col_titles.contains(&1));
    assert!(grid_hl.matching_row_titles.contains(&2));
    assert!(grid_hl.matching_cells.contains(&GridCellCoord::new(0, 1, 0)));
}

#[test]
fn find_bar_focus_survives_discarded_pass_and_clears_on_settled_pass() {
    let mut state = SheetFindBarState::default();
    state.open_for_sheet(Some(SheetId::new("ds_find")));
    assert!(state.open);
    assert!(state.request_focus);

    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_egui_fonts(&ctx);
    let tokens = crate::egui_shell::Tokens::default();
    let anchor_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1024.0, 720.0));
    let query_id = egui::Id::unique("egui_shell.sheet_find.query");

    let mut pass = 0usize;
    let mut saw_discarded_pass = false;
    let mut saw_settled_pass = false;
    let mut meta = crate::egui_shell::FrameInspectMeta::default();
    let mut intents = crate::egui_shell::PendingUiIntents::default();

    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(anchor_rect), ..Default::default() }, |ui| {
        pass += 1;
        if pass == 1 {
            ui.ctx().request_discard("simulated first layout pass");
        }
        let still_open = render_sheet_find_bar(
            ui.ctx(),
            SheetFindBarContext { anchor_rect, is_data_sheet: true, is_result_sheet: false, match_count: 0 },
            &mut state,
            &tokens,
            &mut meta,
            &mut intents,
        );
        assert!(still_open);
        if ui.ctx().will_discard() {
            saw_discarded_pass = true;
            assert!(state.request_focus, "request_focus must stay armed across a discarded layout pass");
        } else {
            saw_settled_pass = true;
            assert!(!state.request_focus, "request_focus must clear once layout settles");
        }
    });
    out.textures_delta.clear();

    assert!(saw_discarded_pass, "expected at least one discarded pass");
    assert!(saw_settled_pass, "expected a settled pass after discard");
    assert!(!state.request_focus);
    assert_eq!(ctx.memory(|m| m.focused()), Some(query_id), "find bar query textbox must hold focus after settled pass");
}

#[test]
fn find_bar_open_and_close_paths_manage_request_focus() -> Result<(), String> {
    let mut app = crate::UiApp::new();
    let _ =
        app.execute_session_ui_cmd("sheet.createData", serde_json::json!({ "kind": "Column", "title": "FindTest" })).map_err(|e| e.to_string())?;
    app.egui_views.launcher_open = false;
    app.nav.welcome.open = false;

    // 1. `ui.sheet.find` command path.
    let _ = crate::control_io::dispatch_ui_command_as_ui(&mut app, "ui.sheet.find", &serde_json::json!({})).map_err(|e| e.to_string())?;
    assert!(app.egui_views.sheet_find.open);
    assert!(app.egui_views.sheet_find.request_focus, "ui.sheet.find must arm request_focus");

    // Close via UiIntent::CloseSheetFind clears request_focus.
    let mut intents = crate::egui_shell::PendingUiIntents::default();
    intents.push(crate::egui_shell::UiIntent::CloseSheetFind);
    intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    assert!(!app.egui_views.sheet_find.open);
    assert!(!app.egui_views.sheet_find.request_focus, "CloseSheetFind must clear request_focus");

    // 2. `UiIntent::OpenSheetFind` path.
    intents.push(crate::egui_shell::UiIntent::OpenSheetFind);
    intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    assert!(app.egui_views.sheet_find.open);
    assert!(app.egui_views.sheet_find.request_focus, "OpenSheetFind must arm request_focus");

    app.egui_views.sheet_find.close();
    assert!(!app.egui_views.sheet_find.open);
    assert!(!app.egui_views.sheet_find.request_focus, "SheetFindBarState::close must clear request_focus");
    Ok(())
}
