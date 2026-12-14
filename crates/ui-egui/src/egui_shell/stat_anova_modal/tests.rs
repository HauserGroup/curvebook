use super::multiple_comparisons::pair_positions_at;
use super::{
    AnovaModalEguiState, AnovaModalTab, FrameInspectMeta, PendingUiIntents, Tokens, render_one_way_anova_modal, resolve_one_way_anova_banner,
};
use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, MultiplicityMethod, OneWayAnovaSpec, ProjectDocument, SheetId,
    TableArchetype,
};
use curvebook_engine::Session;

#[test]
fn anova_modal_tabs_and_default_banner_resolve_cleanly() {
    assert_eq!(AnovaModalTab::ALL.len(), 5);
    assert_eq!(AnovaModalTab::from_slug("assumptions"), Some(AnovaModalTab::AssumptionsAndTest));
    assert_eq!(AnovaModalTab::from_slug("repeated_measures"), Some(AnovaModalTab::AssumptionsAndTest));
    let state = AnovaModalEguiState::default();
    assert_eq!(state.active_tab, AnovaModalTab::ExperimentalDesign);
    let app = UiApp::new();
    assert!(resolve_one_way_anova_banner(&app).contains("ANOVA"));
}

#[test]
fn selected_pairs_picker_virtualizes_250_plus_columns_and_filters_in_o_visible_bounds() {
    // Verify unranking bijection on small table first.
    let expected_4: Vec<(usize, usize)> = (0..4).flat_map(|a| ((a + 1)..4).map(move |b| (a, b))).collect();
    let actual_4: Vec<(usize, usize)> = (0..6).map(|k| pair_positions_at(4, k).expect("pair")).collect();
    assert_eq!(actual_4, expected_4);
    assert_eq!(pair_positions_at(1024, 523_775), Some((1022, 1023)));
    assert_eq!(pair_positions_at(1024, 523_776), None);

    for num_cols in [250usize, 1024usize] {
        let mut doc = ProjectDocument::new("Wide ANOVA").expect("doc");
        let sheet_id = SheetId::try_new("col-wide").expect("sheet id");
        let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, num_cols, 3).expect("column table");
        for (i, col) in tbl.data_sets.iter_mut().enumerate() {
            col.title = format!("Col{i}");
        }
        let ds = DataSheet::new(sheet_id.clone(), "Wide Table", TableArchetype::Column(tbl)).expect("datasheet");
        doc.add_data_sheet(ds).expect("add data sheet");
        let mut app = UiApp::from_session(Session::from_document(doc));
        let res_id = SheetId::try_new("res-wide").expect("res id");
        let mut spec = AnalysisSpec::new(res_id.clone(), sheet_id, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec");
        if let AnalysisKind::OneWayAnova(anova) = &mut spec.kind {
            anova.multiplicity.method = MultiplicityMethod::Sidak;
            anova.multiplicity.selected_pairs = Some(vec![(0, 1)]);
        }
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params =
            EditAnalysisParametersState { draft: Some(spec), active_tab: String::from("multiple_comparisons"), ..Default::default() };

        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut state = AnovaModalEguiState::default();
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            render_one_way_anova_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut intents);
        });
        out.textures_delta.clear();

        let pair_entries: Vec<&str> = meta.entries.iter().map(|e| e.widget_id.as_str()).filter(|id| id.starts_with("edit.selected_pair.")).collect();
        assert!(!pair_entries.is_empty(), "visible selected-pair chips must still render");
        assert!(pair_entries.len() <= 30, "expected O(visible) bounded inspect entries for {num_cols} columns, got {}", pair_entries.len());
        assert!(meta.entries.iter().any(|e| e.widget_id == "edit.selected_pairs.filter"));

        // Filter narrows to matching pairs (Col240 vs. ...) in O(visible) bounds.
        state.selected_pairs_filter = String::from("Col240");
        let mut meta_filtered = FrameInspectMeta::default();
        let mut intents_filtered = PendingUiIntents::default();
        let raw_filtered =
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut out_filtered = ctx.run_ui(raw_filtered, |ui| {
            render_one_way_anova_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta_filtered, &mut intents_filtered);
        });
        out_filtered.textures_delta.clear();
        let cached = state.selected_pairs_cache.as_ref().expect("filter cache populated");
        assert_eq!(cached.pairs.len(), num_cols - 1);
        let filtered_entries: Vec<&str> =
            meta_filtered.entries.iter().map(|e| e.widget_id.as_str()).filter(|id| id.starts_with("edit.selected_pair.")).collect();
        assert!(filtered_entries.len() <= 30);
        assert!(filtered_entries.iter().all(|id| id.contains(".240")));
    }
}
