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

#[test]
fn friedman_nonparametric_disables_rm_tab_and_sphericity_reml_controls() {
    use super::design_tab::render_tab_repeated_measures;
    use super::{TabRenderCtx, tab_enablement};
    use curvebook_doc::{OneWayMethod, PValueFormat};

    let mut ep = EditAnalysisParametersState { paired_or_matched: true, assume_gaussian: false, ..Default::default() };
    let tab_en = tab_enablement(&ep, AnovaModalTab::AssumptionsAndTest);
    assert!(!tab_en.enabled, "RM/Sphericity tab must be disabled for Friedman");
    assert!(tab_en.disabled_reason.as_deref().is_some_and(|r| r.contains("parametric")));

    let anova = OneWayAnovaSpec { method: OneWayMethod::Friedman, mixed_effects_reml: true, ..Default::default() };
    let doc = ProjectDocument::new("Friedman Gate").expect("doc");
    let res_id = SheetId::try_new("res-friedman").expect("res id");
    let spec = AnalysisSpec::new(res_id.clone(), SheetId::try_new("col-1").expect("col"), AnalysisKind::OneWayAnova(anova.clone())).expect("spec");
    ep.draft = Some(spec);

    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::default();
    let preset = crate::i18n::LocalePreset::for_locale("en");
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        let mut form = super::super::form_ctx::FormCtx::modal(ui, &tokens, &mut meta);
        render_tab_repeated_measures(
            &mut form,
            TabRenderCtx {
                ep: &ep,
                anova: &anova,
                doc: &doc,
                result_sheet_id: &res_id,
                locale: "en",
                locale_preset: &preset,
                spec_p_fmt: PValueFormat::FourDecimal,
                spec_show_stars: true,
                conf_pct: 95.0,
            },
            &mut intents,
        );
    });
    out.textures_delta.clear();

    for wid in [
        "edit.sphericity.geisser_greenhouse",
        "edit.rm.assume_sphericity",
        "edit.rm.mixed_effects_reml",
        "edit.rm.df_kenward_roger",
        "edit.rm.df_satterthwaite",
        "edit.reml.cov.cs",
    ] {
        let entry = meta.entries.iter().find(|e| e.widget_id == wid).unwrap_or_else(|| panic!("expected widget `{wid}`"));
        assert!(!entry.enabled, "widget `{wid}` must be disabled under Friedman");
        assert!(entry.disabled_reason.as_deref().is_some_and(|r| r.contains("parametric")));
    }
    let gg = meta.entries.iter().find(|e| e.widget_id == "edit.sphericity.geisser_greenhouse").expect("gg");
    assert_eq!(gg.value, Some(serde_json::json!(false)), "GG must not show checked for Friedman");
    let sph = meta.entries.iter().find(|e| e.widget_id == "edit.rm.assume_sphericity").expect("sph");
    assert_eq!(sph.value, Some(serde_json::json!(false)), "Assume sphericity must not show checked for Friedman");
}

#[test]
fn reml_block_info_formats_localized_df_label_without_rust_debug_ident() {
    use super::TabRenderCtx;
    use super::design_tab::render_tab_repeated_measures;
    use curvebook_doc::{MixedModelDfMethod, OneWayMethod, PValueFormat};

    let anova = OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
        mixed_effects_reml: true,
        df_method: MixedModelDfMethod::KenwardRoger,
        ..Default::default()
    };
    let doc = ProjectDocument::new("REML Label").expect("doc");
    let res_id = SheetId::try_new("res-reml").expect("res id");
    let spec = AnalysisSpec::new(res_id.clone(), SheetId::try_new("col-1").expect("col"), AnalysisKind::OneWayAnova(anova.clone())).expect("spec");
    let ep = EditAnalysisParametersState { paired_or_matched: true, assume_gaussian: true, draft: Some(spec), ..Default::default() };

    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::default();
    let preset = crate::i18n::LocalePreset::for_locale("en");
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        let mut form = super::super::form_ctx::FormCtx::modal(ui, &tokens, &mut meta);
        render_tab_repeated_measures(
            &mut form,
            TabRenderCtx {
                ep: &ep,
                anova: &anova,
                doc: &doc,
                result_sheet_id: &res_id,
                locale: "en",
                locale_preset: &preset,
                spec_p_fmt: PValueFormat::FourDecimal,
                spec_show_stars: true,
                conf_pct: 95.0,
            },
            &mut intents,
        );
    });
    out.textures_delta.clear();

    let info = meta.entries.iter().find(|e| e.widget_id == "edit.rm.block_info").expect("edit.rm.block_info");
    assert!(info.label.contains("Kenward\u{2013}Roger"), "expected human Kenward–Roger label, got `{}`", info.label);
    assert!(!info.label.contains("KenwardRoger"), "must not leak raw Rust Debug enum `KenwardRoger`");
}

#[test]
fn newman_keuls_visibility_is_latched_on_open_and_explains_withdrawal() {
    use super::TabRenderCtx;
    use super::multiple_comparisons::render_tab_multiple_comparisons;
    use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, OneWayMethod, PValueFormat};

    let render_mc = |state: &mut AnovaModalEguiState, anova: &OneWayAnovaSpec| -> FrameInspectMeta {
        let doc = ProjectDocument::new("NK Latch").expect("doc");
        let res_id = SheetId::try_new("res-nk").expect("res id");
        let spec =
            AnalysisSpec::new(res_id.clone(), SheetId::try_new("col-1").expect("col"), AnalysisKind::OneWayAnova(anova.clone())).expect("spec");
        let ep = EditAnalysisParametersState { assume_gaussian: true, draft: Some(spec), ..Default::default() };
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let preset = crate::i18n::LocalePreset::for_locale("en");
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let mut form = super::super::form_ctx::FormCtx::modal(ui, &tokens, &mut meta);
            render_tab_multiple_comparisons(
                &mut form,
                TabRenderCtx {
                    ep: &ep,
                    anova,
                    doc: &doc,
                    result_sheet_id: &res_id,
                    locale: "en",
                    locale_preset: &preset,
                    spec_p_fmt: PValueFormat::FourDecimal,
                    spec_show_stars: true,
                    conf_pct: 95.0,
                },
                state,
                &mut intents,
            );
        });
        out.textures_delta.clear();
        meta
    };

    // Opened with legacy NK, then switched to Tukey within the same session -> NK stays visible with withdrawal tooltip.
    let tukey_anova = OneWayAnovaSpec {
        method: OneWayMethod::OrdinaryAnova,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
        ..Default::default()
    };
    let mut legacy_state = AnovaModalEguiState { more_post_hoc_open: true, opened_with_legacy_nk: true, ..Default::default() };
    let meta_legacy = render_mc(&mut legacy_state, &tukey_anova);
    let nk_entry = meta_legacy.entries.iter().find(|e| e.widget_id == "edit.post_hoc.newman_keuls").expect("NK must remain visible during session");
    assert!(nk_entry.label.contains("legacy"), "expected legacy label, got `{}`", nk_entry.label);

    // Opened without legacy NK -> NK stays hidden.
    let mut fresh_state = AnovaModalEguiState { more_post_hoc_open: true, opened_with_legacy_nk: false, ..Default::default() };
    let meta_fresh = render_mc(&mut fresh_state, &tukey_anova);
    assert!(meta_fresh.entries.iter().all(|e| e.widget_id != "edit.post_hoc.newman_keuls"), "NK must stay hidden for non-legacy analyses");
}
