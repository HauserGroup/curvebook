use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, GroupedTable, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};

use super::gallery::{
    dispatch_sample_by_index, dispatch_sample_creation, dispatch_sample_creation_from, ensure_clone_source_default, format_clone_pipeline_summary,
    info_override_capability, sync_clone_replicates_for_source,
};
use super::hero_recent::dispatch_welcome_primary_action;
use super::*;
use crate::workspace_nav::{SAMPLE_FIXTURES, SampleFixtureDescriptor, sample_fixture_instructional_note};

static NO_XY_FIXTURES: &[SampleFixtureDescriptor] = &[SampleFixtureDescriptor {
    id: "unknown-fixture-id",
    title: "Broken",
    kind: TableKind::Column,
    summary: "",
    row_count: 1,
    column_count: 1,
    replicates: 1,
}];

static BROKEN_XY_FIXTURES: &[SampleFixtureDescriptor] = &[SampleFixtureDescriptor {
    id: "no-such-fixture",
    title: "Broken",
    kind: TableKind::Xy,
    summary: "",
    row_count: 1,
    column_count: 1,
    replicates: 1,
}];

#[test]
fn archetype_without_fixture_cannot_dispatch_sample_creation() {
    let app = UiApp::new();
    let schema = WelcomeSchemaDraft { entry_mode_sample: true, ..Default::default() };
    let mut intents = PendingUiIntents::default();
    let res = dispatch_sample_creation_from(&app, NO_XY_FIXTURES, WelcomeArchetypeChoice::Xy, &schema, &mut intents);
    assert_eq!(res, Err(tr(&app.locale, "welcome.sample.unavailable").to_owned()));
    assert!(intents.intents().is_empty(), "no intent (e.g. empty sheet.createData) may be queued");
    assert!(!tr(&app.locale, "welcome.sample.unavailable").is_empty());
    assert_eq!(app.document().total_sheet_count(), 0);
}

#[test]
fn failing_fixture_build_returns_error_and_queues_nothing() {
    let app = UiApp::new();
    let mut state = WelcomeHubEguiState { left_mode: WelcomeLeftMode::NewTableArchetype(WelcomeArchetypeChoice::Xy), ..Default::default() };
    state.schema.entry_mode_sample = true;
    let mut intents = PendingUiIntents::default();
    let res = dispatch_sample_creation_from(&app, BROKEN_XY_FIXTURES, WelcomeArchetypeChoice::Xy, &state.schema, &mut intents);
    let msg = res.expect_err("unknown fixture must fail");
    assert!(msg.starts_with(tr(&app.locale, "welcome.sample.load_failed")), "{msg}");
    assert!(intents.intents().is_empty());
}

#[test]
fn primary_action_in_sample_mode_clears_stale_error_and_queues_group() {
    let app = UiApp::new();
    let mut state = WelcomeHubEguiState { left_mode: WelcomeLeftMode::SampleData, sample_error: Some(String::from("stale")), ..Default::default() };
    let mut intents = PendingUiIntents::default();
    dispatch_welcome_primary_action(&app, &mut state, 1, &mut intents);
    assert_eq!(state.sample_error, None);
    assert!(matches!(intents.intents().first(), Some(UiIntent::EngineCommandGroup { .. })));
}

#[test]
fn normal_sample_still_loads_for_every_archetype() {
    let app = UiApp::new();
    for arch in [
        WelcomeArchetypeChoice::Xy,
        WelcomeArchetypeChoice::Column,
        WelcomeArchetypeChoice::Grouped,
        WelcomeArchetypeChoice::Contingency,
        WelcomeArchetypeChoice::Survival,
        WelcomeArchetypeChoice::PartsOfWhole,
        WelcomeArchetypeChoice::MultipleVariables,
        WelcomeArchetypeChoice::Nested,
    ] {
        let schema = WelcomeSchemaDraft { entry_mode_sample: true, ..Default::default() };
        let mut intents = PendingUiIntents::default();
        assert_eq!(dispatch_sample_creation(&app, arch, &schema, &mut intents), Ok(()));
        assert!(matches!(intents.intents().first(), Some(UiIntent::EngineCommandGroup { .. })));
    }
}

#[test]
fn sample_notes_toggle_appends_floating_note_command_only_when_enabled() {
    let app = UiApp::new();
    for fx in SAMPLE_FIXTURES {
        let without = build_sample_creation_intent_with_options(&app, fx.id, None, false, false, false).expect("build without notes");
        match without {
            UiIntent::EngineCommandGroup { commands } => {
                assert!(!commands.iter().any(|(cmd, _)| cmd == "sheet.addFloatingNote"), "{}: unexpected note", fx.id);
            }
            other => panic!("expected EngineCommandGroup, got {other:?}"),
        }

        let with_note = build_sample_creation_intent_with_options(&app, fx.id, None, false, false, true).expect("build with notes");
        match with_note {
            UiIntent::EngineCommandGroup { commands } => {
                let expected_note = sample_fixture_instructional_note(fx.id).expect("instructional note");
                let (cmd, params) = commands.last().expect("note command");
                assert_eq!(cmd, "sheet.addFloatingNote");
                assert_eq!(params["sheet_id"], json!("data-1"));
                assert_eq!(params["body_markdown"], json!(expected_note));
                assert_eq!(params["bounds_pt"], json!({ "x": 24.0, "y": 24.0, "width": 260.0, "height": 116.0 }));
            }
            other => panic!("expected EngineCommandGroup, got {other:?}"),
        }
    }
}

#[test]
fn sample_data_mode_loads_every_fixture_by_index_and_rejects_empty_catalog() {
    let app = UiApp::new();
    for idx in 0..SAMPLE_FIXTURES.len() {
        let schema = WelcomeSchemaDraft { selected_sample_index: idx, ..Default::default() };
        let mut intents = PendingUiIntents::default();
        assert_eq!(dispatch_sample_by_index(&app, SAMPLE_FIXTURES, &schema, &mut intents), Ok(()));
        assert!(matches!(intents.intents().first(), Some(UiIntent::EngineCommandGroup { .. })));
    }
    let mut intents = PendingUiIntents::default();
    let err = dispatch_sample_by_index(&app, &[], &WelcomeSchemaDraft::default(), &mut intents);
    assert_eq!(err, Err(tr(&app.locale, "welcome.sample.unavailable").to_owned()));
    assert!(intents.intents().is_empty());
}

#[test]
fn welcome_r10_37_left_rail_order_reuse_group_additional_tables_and_frame_parity() {
    use crate::egui_shell::driver::{
        RegionBudgets, TextBleedPolicy, build_driver_font_definitions, check_region_control_budgets, verify_egui_frame_parity,
    };
    use crate::theme::{UiThemeMode, UiThemeSpec};

    let render_once = |app: &UiApp, state: &mut WelcomeHubEguiState, w: f32, h: f32, mode: UiThemeMode, locale: &str| {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(build_driver_font_definitions());
        let spec = UiThemeSpec::for_mode(mode);
        let tokens = Tokens::from_theme_spec(&spec, locale);
        tokens.apply_to_ctx(&ctx);
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
        let mut meta = FrameInspectMeta::default();
        let mut last_out: Option<egui::FullOutput> = None;
        for _ in 0..2 {
            if let Some(mut prev) = last_out.take() {
                prev.textures_delta.clear();
            }
            meta = FrameInspectMeta { viewport_rect: viewport, ..Default::default() };
            let mut intents = PendingUiIntents::new();
            let raw = egui::RawInput { screen_rect: Some(viewport), ..Default::default() };
            let out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = render_welcome_hub(ui, app, state, &tokens, true, &mut meta, &mut intents);
                });
            });
            last_out = Some(out);
        }
        let mut out = last_out.expect("egui pass output");
        let parity = verify_egui_frame_parity(
            out.platform_output.accesskit_update.as_ref(),
            &meta,
            &out.shapes,
            viewport,
            TextBleedPolicy::AllowVerticalScrollClip,
        );
        out.textures_delta.clear();
        let budgets = check_region_control_budgets(&meta, &RegionBudgets::CANONICAL);
        (meta, parity, budgets)
    };

    let app = UiApp::new();
    // 1. Default Welcome: Open, Import, New Data Table, Sample Data come first in left rail,
    //    followed by grouped Reuse an Analysis; Parts of Whole sits under Additional table types.
    let mut st = WelcomeHubEguiState::default();
    let (meta, parity, budgets) = render_once(&app, &mut st, 1280.0, 800.0, UiThemeMode::Light, "en");
    assert!(parity.violations.is_empty(), "default welcome parity violations: {:?}", parity.violations);
    assert!(budgets.is_empty(), "default welcome budget violations: {budgets:?}");

    let rail_ids =
        ["welcome.action.open_existing", "welcome.mode.import", "welcome.mode.new_table", "welcome.mode.sample_data", "welcome.mode.reuse"];
    let mut prev_top = -1.0_f32;
    for wid in rail_ids {
        let entry = meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing rail entry {wid}"));
        assert!(entry.clipped_rect.top() > prev_top, "rail entry {wid} out of vertical order");
        assert!(entry.clipped_rect.height() >= 23.5, "rail entry {wid} below 24pt target size");
        prev_top = entry.clipped_rect.top();
    }
    // Parts of Whole is hidden until Additional table types disclosure is expanded.
    assert!(meta.find_by_widget_id("welcome.arch.additional_toggle").is_some());
    assert!(meta.find_by_widget_id("welcome.arch.parts_of_whole").is_none());

    st.additional_table_types_open = true;
    let (meta_exp, parity_exp, _) = render_once(&app, &mut st, 1280.0, 800.0, UiThemeMode::Light, "en");
    assert!(parity_exp.violations.is_empty(), "expanded additional tables parity: {:?}", parity_exp.violations);
    assert!(meta_exp.find_by_widget_id("welcome.arch.parts_of_whole").is_some());

    // 2. Sweep all modes across narrow/wide viewports, themes, and long-word German locale.
    let modes = [
        WelcomeLeftMode::OpenFile,
        WelcomeLeftMode::ImportData,
        WelcomeLeftMode::NewTableArchetype(WelcomeArchetypeChoice::Column),
        WelcomeLeftMode::OpenExample,
        WelcomeLeftMode::SampleData,
        WelcomeLeftMode::StarterTemplates,
        WelcomeLeftMode::ClonePipeline,
    ];
    for left_mode in modes {
        for (w, h, theme, loc) in [
            (640.0, 420.0, UiThemeMode::Light, "en"),
            (640.0, 420.0, UiThemeMode::Dark, "de"),
            (1280.0, 800.0, UiThemeMode::HighContrast, "de"),
            (1920.0, 1080.0, UiThemeMode::Light, "en"),
        ] {
            let mut mode_app = UiApp::new();
            mode_app.locale = loc.to_owned();
            let mut mode_st = WelcomeHubEguiState { left_mode, ..Default::default() };
            let (m, p, b) = render_once(&mode_app, &mut mode_st, w, h, theme, loc);
            assert!(p.violations.is_empty(), "mode={left_mode:?} {w}x{h} {theme:?} {loc} parity violations: {:?}", p.violations);
            assert!(b.is_empty(), "mode={left_mode:?} {w}x{h} {theme:?} {loc} budget violations: {b:?}");
            if matches!(left_mode, WelcomeLeftMode::StarterTemplates | WelcomeLeftMode::ClonePipeline) {
                assert!(m.find_by_widget_id("welcome.mode.template").is_some());
                assert!(m.find_by_widget_id("welcome.mode.clone").is_some());
            }
            if matches!(left_mode, WelcomeLeftMode::ImportData) {
                assert!(m.find_by_widget_id("welcome.import.data").is_some());
                assert!(m.find_by_widget_id("welcome.import.pzfx").is_some());
                assert!(m.find_by_widget_id("welcome.import.archive").is_some());
                assert!(m.find_by_widget_id("welcome.import.reshape").is_some());
                assert!(m.find_by_widget_id("welcome.import.xlsx").is_none());
                assert!(m.find_by_widget_id("welcome.btn.import").is_some());
            }
        }
    }
}

#[test]
fn clone_override_replicates_capabilities_sync_summary_and_dispatch() {
    let mut doc = ProjectDocument::new("Clone Test").unwrap();
    let xy = DataSheet::new("xy-4", "XY 4 Reps", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(4), 2, 5).unwrap())).unwrap();
    let col =
        DataSheet::new("col-1", "Column", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).unwrap())).unwrap();
    let grp_sum =
        DataSheet::new("grp-sum", "Grouped MeanSDN", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::MeanSdN, 2, 3).unwrap())).unwrap();
    let nested = DataSheet::new("nest-5", "Nested 5 Units", TableArchetype::Nested(curvebook_doc::NestedTable::new(2, 5, 4).unwrap())).unwrap();
    doc.data_sheets.extend([xy, col, grp_sum, nested]);
    doc.active_sheet_id = Some(SheetId::new("xy-4"));
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.sync_views();

    let mut state = WelcomeHubEguiState { left_mode: WelcomeLeftMode::ClonePipeline, ..Default::default() };
    ensure_clone_source_default(&app, &mut state);
    assert_eq!(state.schema.clone_source_sheet_id.as_ref().map(SheetId::as_str), Some("xy-4"));
    assert_eq!(state.schema.clone_override_replicates_count, 4);

    state.schema.clone_override_replicates = true;
    state.schema.clone_override_replicates_count = 6;
    let xy_info = super::gallery::CloneExternalDonorInfo::from_data_sheet(app.document().data_sheet(&SheetId::new("xy-4")).unwrap());
    let summary = format_clone_pipeline_summary(Some(&xy_info), &state.schema, "en");
    assert!(summary.contains("Replicates: 6"), "summary={summary}");

    // CB-1526: external donor summary uses the external donor info even when the ID is absent from the active document.
    let ext_donor = super::gallery::CloneExternalDonorInfo {
        sheet_id: SheetId::new("ext-xy-99"),
        title: String::from("External XY"),
        kind: TableKind::Xy,
        subcolumn_mode: Some(SubcolumnMode::RawReplicates(3)),
        nested_units: None,
    };
    let ext_summary = format_clone_pipeline_summary(Some(&ext_donor), &state.schema, "en");
    assert!(ext_summary.contains("Replicates: 6"), "ext_summary={ext_summary}");

    let mut intents = PendingUiIntents::new();
    dispatch_welcome_primary_action(&app, &mut state, 1, &mut intents);
    let cp = intents
        .intents()
        .iter()
        .find_map(|i| match i {
            UiIntent::EngineCommand { command_id, params } if command_id == "sheet.clonePipeline" => Some(params),
            _ => None,
        })
        .expect("clonePipeline intent");
    assert_eq!(cp["override_replicates"], json!(6));

    // CB-1529: test production `info_override_capability` across Column, Grouped, and Nested donors.
    let col_ds = app.document().data_sheet(&SheetId::new("col-1")).unwrap();
    let col_info = super::gallery::CloneExternalDonorInfo::from_data_sheet(col_ds);
    state.schema.clone_source_sheet_id = Some(col_ds.id.clone());
    sync_clone_replicates_for_source(&mut state.schema, col_ds);
    assert!(!state.schema.clone_override_replicates);
    assert!(info_override_capability(&col_info, false).is_err());
    assert_eq!(info_override_capability(&col_info, true), Ok(1..=3));

    // Pre-summarized Grouped table requires clear_y_values == true.
    let grp_ds = app.document().data_sheet(&SheetId::new("grp-sum")).unwrap();
    let grp_info = super::gallery::CloneExternalDonorInfo::from_data_sheet(grp_ds);
    assert!(info_override_capability(&grp_info, false).is_err());
    assert_eq!(info_override_capability(&grp_info, true), Ok(1..=256));

    // Nested table initializes from biological unit count and clamps to 2..=64.
    let nest_ds = app.document().data_sheet(&SheetId::new("nest-5")).unwrap();
    let nest_info = super::gallery::CloneExternalDonorInfo::from_data_sheet(nest_ds);
    state.schema.clone_source_sheet_id = Some(nest_ds.id.clone());
    sync_clone_replicates_for_source(&mut state.schema, nest_ds);
    assert_eq!(state.schema.clone_override_replicates_count, 5);
    assert_eq!(info_override_capability(&nest_info, false), Ok(2..=64));

    // CB-1523: editing the external donor path without loading blocks clone dispatch.
    state.clone_donor.external = true;
    state.clone_donor.path = Some(String::from("/tmp/loaded.curvebook"));
    state.clone_donor.path_draft = String::from("/tmp/unloaded.curvebook");
    state.clone_donor.donors = vec![ext_donor.clone()];
    state.schema.clone_source_sheet_id = Some(ext_donor.sheet_id.clone());
    assert!(super::gallery::build_clone_pipeline_params(&app, &mut state).is_none());
    state.clone_donor.path_draft = String::from("/tmp/loaded.curvebook");
    assert!(super::gallery::build_clone_pipeline_params(&app, &mut state).is_some());
}

#[test]
fn welcome_hub_renders_sample_notes_toggle_and_clone_override_submodal_controls() {
    let mut doc = ProjectDocument::new("Submodal Render").unwrap();
    let grp_sum =
        DataSheet::new("grp-sum", "Grouped MeanSDN", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::MeanSdN, 2, 3).unwrap())).unwrap();
    doc.data_sheets.push(grp_sum);
    doc.active_sheet_id = Some(SheetId::new("grp-sum"));
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.sync_views();

    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 640.0));

    // 1. Sample Data mode shows welcome.toggle.sample_notes.
    let mut sample_state = WelcomeHubEguiState { left_mode: WelcomeLeftMode::SampleData, ..Default::default() };
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::new();
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        let _ = render_welcome_hub(ui, &app, &mut sample_state, &tokens, true, &mut meta, &mut intents);
    });
    out.textures_delta.clear();
    assert!(meta.find_by_widget_id("welcome.toggle.sample_notes").is_some());

    // 2. Clone Options submodal disables override on pre-summarized Grouped when clear_values == false, enables when true.
    let mut clone_state = WelcomeHubEguiState { left_mode: WelcomeLeftMode::ClonePipeline, clone_options_open: true, ..Default::default() };
    clone_state.schema.clone_source_sheet_id = Some(SheetId::new("grp-sum"));
    clone_state.schema.clone_clear_values = false;
    clone_state.schema.clone_override_replicates = true;
    let mut meta_dis = FrameInspectMeta::default();
    let mut intents_dis = PendingUiIntents::new();
    let mut out_dis = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        let _ = render_welcome_hub(ui, &app, &mut clone_state, &tokens, true, &mut meta_dis, &mut intents_dis);
    });
    out_dis.textures_delta.clear();
    let ov_dis = meta_dis.find_by_widget_id("welcome.clone.override_replicates").expect("override checkbox");
    assert!(!ov_dis.enabled);
    assert!(ov_dis.disabled_reason.as_deref().is_some_and(|r| !r.is_empty()));
    assert!(!clone_state.schema.clone_override_replicates);
    assert!(meta_dis.find_by_widget_id("welcome.clone.override_replicates_count.inc").is_some());

    clone_state.schema.clone_clear_values = true;
    let mut meta_en = FrameInspectMeta::default();
    let mut intents_en = PendingUiIntents::new();
    let mut out_en = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        let _ = render_welcome_hub(ui, &app, &mut clone_state, &tokens, true, &mut meta_en, &mut intents_en);
    });
    out_en.textures_delta.clear();
    let ov_en = meta_en.find_by_widget_id("welcome.clone.override_replicates").expect("override checkbox");
    assert!(ov_en.enabled);
}

#[test]
fn import_mode_dispatches_expected_intents_for_every_source() {
    let app = UiApp::new();
    let mut st_data =
        WelcomeHubEguiState { left_mode: WelcomeLeftMode::ImportData, import_source: WelcomeImportSource::SpreadsheetData, ..Default::default() };
    let mut intents_data = PendingUiIntents::default();
    dispatch_welcome_primary_action(&app, &mut st_data, 1, &mut intents_data);
    assert!(
        intents_data.intents().iter().any(|i| matches!(
            i,
            UiIntent::RequestSpreadsheetImport(req)
                if req.needs_file() && req.trigger == crate::SpreadsheetImportTrigger::WelcomeHub
        )),
        "SpreadsheetData must emit unified RequestSpreadsheetImport, got {:?}",
        intents_data.intents()
    );
    assert!(st_data.pending_open_mutation_seq.is_some());

    for (src, expected_cmd) in [(WelcomeImportSource::Pzfx, Some("table.importPzfx")), (WelcomeImportSource::ArchiveFile, Some("table.importPrism"))]
    {
        let mut st = WelcomeHubEguiState { left_mode: WelcomeLeftMode::ImportData, import_source: src, ..Default::default() };
        let mut intents = PendingUiIntents::default();
        dispatch_welcome_primary_action(&app, &mut st, 1, &mut intents);
        assert!(
            intents.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { command_id, .. } if Some(command_id.as_str()) == expected_cmd)),
            "{src:?}: missing {expected_cmd:?} intent in {:?}",
            intents.intents()
        );
        assert!(st.pending_open_mutation_seq.is_some());
        assert_eq!(st.pending_open_frame_nr, 1);
        assert!(!st.pending_open_is_template);
    }

    let mut st_reshape =
        WelcomeHubEguiState { left_mode: WelcomeLeftMode::ImportData, import_source: WelcomeImportSource::PlateMapEditor, ..Default::default() };
    let mut intents_reshape = PendingUiIntents::default();
    dispatch_welcome_primary_action(&app, &mut st_reshape, 1, &mut intents_reshape);
    assert!(intents_reshape.intents().iter().any(|i| matches!(i, UiIntent::UiCommand { command_id, .. } if command_id == "ui.import.reshape.open")));
}

#[test]
fn pending_open_disarms_on_cancel_ignores_stale_banner_and_routes_template_errors() {
    let run_frame = |ctx: &egui::Context, app: &UiApp, st: &mut WelcomeHubEguiState| -> (u64, FrameInspectMeta, PendingUiIntents) {
        let tokens = Tokens::for_mode(crate::UiThemeMode::Light);
        tokens.apply_to_ctx(ctx);
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let mut frame_nr = 0_u64;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            frame_nr = ui.ctx().cumulative_frame_nr();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = render_welcome_hub(ui, app, st, &tokens, true, &mut meta, &mut intents);
            });
        });
        out.textures_delta.clear();
        (frame_nr, meta, intents)
    };

    // 1. Cancelling a file picker with a pre-existing status banner disarms pending state
    //    on the next settled frame without turning the stale banner into a red error.
    let ctx = egui::Context::default();
    let mut app = UiApp::new();
    app.canvas_dialogs.status_banner = Some(String::from("Exported previous table cleanly"));
    let mut st = WelcomeHubEguiState { left_mode: WelcomeLeftMode::ImportData, ..Default::default() };
    let (dispatch_frame, _, _) = run_frame(&ctx, &app, &mut st);
    begin_pending_open(&app, &mut st, dispatch_frame, false);
    let (next_frame, _, intents_after_cancel) = run_frame(&ctx, &app, &mut st);
    assert!(next_frame > dispatch_frame, "subsequent frame must advance cumulative_frame_nr");
    assert!(st.pending_open_mutation_seq.is_none(), "cancelled file picker must disarm pending_open_mutation_seq");
    assert!(st.open_file_error.is_none(), "pre-existing status banner must not surface as red open_file_error");
    assert!(
        !intents_after_cancel.intents().iter().any(|i| matches!(i, UiIntent::SetLauncherOpen { open: false })),
        "cancelled file picker must not auto-close Welcome"
    );

    // 2. A fresh error banner from `welcome.btn.open_template_file` routes to `template_error`
    //    and renders `welcome.template.error` inside the Starter Templates pane.
    let mut st_tpl = WelcomeHubEguiState { left_mode: WelcomeLeftMode::StarterTemplates, ..Default::default() };
    let (tpl_dispatch_frame, _, _) = run_frame(&ctx, &app, &mut st_tpl);
    begin_pending_open(&app, &mut st_tpl, tpl_dispatch_frame, true);
    app.canvas_dialogs.status_banner = Some(String::from("Template file is corrupted"));
    let (_, meta_tpl, _) = run_frame(&ctx, &app, &mut st_tpl);
    assert!(st_tpl.pending_open_mutation_seq.is_none());
    assert_eq!(st_tpl.template_error.as_deref(), Some("Template file is corrupted"));
    assert!(st_tpl.open_file_error.is_none());
    assert!(meta_tpl.find_by_widget_id("welcome.template.error").is_some(), "template error must be rendered visibly");
}

#[test]
fn welcome_open_file_renders_and_dispatches_recent_files_and_folders() {
    let mut app = UiApp::new();
    app.egui_views.welcome_hub.left_mode = WelcomeLeftMode::OpenFile;
    let tokens = Tokens::for_mode(crate::UiThemeMode::Light);
    let mut driver = crate::egui_shell::driver::EguiHumanPathDriver::new(app, crate::ViewportMetrics::default(), move |ui, meta, app| {
        let mut intents = PendingUiIntents::default();
        egui::CentralPanel::default().show(ui, |ui| {
            let mut hub = std::mem::take(&mut app.egui_views.welcome_hub);
            let _ = render_welcome_hub(ui, app, &mut hub, &tokens, true, meta, &mut intents);
            app.egui_views.welcome_hub = hub;
        });
        let _ = intents.commit_all_if_settled(app, ui.ctx().will_discard());
    });

    // 1. Empty state renders the empty-recents hint.
    let ids: Vec<&str> = driver.frame_meta().entries.iter().map(|e| e.widget_id.as_str()).collect();
    assert!(driver.frame_meta().find_by_widget_id("welcome.open.recent_empty").is_some(), "missing recent_empty; widgets={ids:?}");

    // 2. Populated recents render both recent files and recent folders.
    driver.state_mut().record_recent_file("/lab/experiments/assay_a.curvebook");
    driver.state_mut().record_recent_file("/lab/archive/dose_response.prism");
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("welcome.open.recent_file.0").is_some());
    assert!(driver.frame_meta().find_by_widget_id("welcome.open.recent_file.1").is_some());
    assert!(driver.frame_meta().find_by_widget_id("welcome.open.recent_folder.0").is_some());
    assert!(driver.frame_meta().find_by_widget_id("welcome.open.recent_folder.1").is_some());

    // 3. Clicking a recent folder populates `open_file_path_draft` and requests the native picker
    // starting in that directory (`PR118-03`).
    let before_reqs = driver.state().egui_views.welcome_hub.open_file_request_count;
    driver.click_widget_id("welcome.open.recent_folder.0").unwrap();
    assert_eq!(driver.state().egui_views.welcome_hub.open_file_path_draft, "/lab/archive");
    assert!(driver.state().egui_views.welcome_hub.open_file_request_count > before_reqs);

    // 4. Colliding recent file basenames include their parent folder in visible labels (`PR118-05`).
    driver.state_mut().record_recent_file("/lab/run_a/Results.curvebook");
    driver.state_mut().record_recent_file("/lab/run_b/Results.curvebook");
    driver.run_settled();
    let lbl0 = driver.frame_meta().find_by_widget_id("welcome.open.recent_file.0").unwrap().label.clone();
    let lbl1 = driver.frame_meta().find_by_widget_id("welcome.open.recent_file.1").unwrap().label.clone();
    assert_ne!(lbl0, lbl1, "colliding recent filenames must be disambiguated");
    assert!(lbl0.contains("run_b"), "expected parent folder in `{lbl0}`");
    assert!(lbl1.contains("run_a"), "expected parent folder in `{lbl1}`");

    // 5. Clicking Clear clears both recent files and folders via `UiIntent::ClearRecentItems`.
    driver.click_widget_id("welcome.open.recent_clear").unwrap();
    assert!(driver.state().recent_items().is_empty());
    assert!(driver.frame_meta().find_by_widget_id("welcome.open.recent_empty").is_some());
}

#[test]
fn offscreen_recent_cards_and_clone_backdrop_have_no_unnamed_interactive_a11y_nodes_and_gate_enabled() {
    let mut app = UiApp::new();
    for i in 0..6 {
        app.record_recent_file(&format!("/lab/exp_{i}/assay_{i}.curvebook"));
    }

    // 1. Short viewport pushes lower recent cards offscreen: zero unnamed interactive AccessKit nodes.
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tokens = Tokens::for_mode(crate::UiThemeMode::Light);
    let short_vp = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 260.0));
    let mut st = WelcomeHubEguiState { left_mode: WelcomeLeftMode::OpenFile, ..Default::default() };
    let mut meta = FrameInspectMeta { viewport_rect: short_vp, ..Default::default() };
    let mut intents = PendingUiIntents::default();
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(short_vp), ..Default::default() }, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = render_welcome_hub(ui, &app, &mut st, &tokens, true, &mut meta, &mut intents);
        });
    });
    out.textures_delta.clear();
    if let Some(update) = out.platform_output.accesskit_update.as_ref() {
        for (_, node) in &update.nodes {
            let interactive = matches!(node.role(), egui::accesskit::Role::Button | egui::accesskit::Role::GenericContainer)
                && node.supports_action(egui::accesskit::Action::Click);
            if interactive {
                assert!(node.label().is_some_and(|l| !l.trim().is_empty()), "unexpected unnamed interactive AccessKit node: role={:?}", node.role());
            }
        }
    }

    // 2. Clone Options submodal backdrop has an AccessKit label and ignores clicks when enabled == false.
    let ctx2 = egui::Context::default();
    ctx2.enable_accesskit();
    let vp = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 620.0));
    let mut clone_st = WelcomeHubEguiState { left_mode: WelcomeLeftMode::ClonePipeline, clone_options_open: true, ..Default::default() };
    let mut raw_click = egui::RawInput { screen_rect: Some(vp), ..Default::default() };
    raw_click.events.push(egui::Event::PointerMoved(Pos2::new(4.0, 4.0)));
    raw_click.events.push(egui::Event::PointerButton {
        pos: Pos2::new(4.0, 4.0),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    raw_click.events.push(egui::Event::PointerButton {
        pos: Pos2::new(4.0, 4.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut meta2 = FrameInspectMeta { viewport_rect: vp, ..Default::default() };
    let mut intents2 = PendingUiIntents::default();
    let mut out2_warm = ctx2.run_ui(egui::RawInput { screen_rect: Some(vp), ..Default::default() }, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = render_welcome_hub(ui, &app, &mut clone_st, &tokens, false, &mut meta2, &mut intents2);
        });
    });
    out2_warm.textures_delta.clear();
    let mut out2 = ctx2.run_ui(raw_click, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = render_welcome_hub(ui, &app, &mut clone_st, &tokens, false, &mut meta2, &mut intents2);
        });
    });
    out2.textures_delta.clear();
    assert!(clone_st.clone_options_open, "backdrop click must not dismiss Clone Options while enabled == false");
    if let Some(update) = out2.platform_output.accesskit_update.as_ref() {
        assert!(
            update.nodes.iter().any(|(_, n)| n.role() == egui::accesskit::Role::Dialog && n.label() == Some("Clone Options")),
            "Clone Options Role::Dialog AccessKit node must be present"
        );
    }
}

#[test]
fn welcome_open_file_rejects_out_of_workdir_directory_before_probing() {
    let base = std::env::temp_dir().join(format!("cb_welcome_workdir_{}", std::process::id()));
    let allowed = base.join("allowed");
    let forbidden = base.join("forbidden");
    std::fs::create_dir_all(&allowed).expect("create allowed");
    std::fs::create_dir_all(&forbidden).expect("create forbidden");

    let mut app = UiApp::new();
    let policy = curvebook_engine::ExternalPathPolicy::workdir(&allowed).expect("workdir policy");
    app.session_mut().set_path_policy(policy);

    let mut state = WelcomeHubEguiState {
        left_mode: WelcomeLeftMode::OpenFile,
        open_file_path_draft: forbidden.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let mut intents = PendingUiIntents::default();
    hero_recent::dispatch_welcome_primary_action(&app, &mut state, 1, &mut intents);

    assert!(state.open_file_error.is_some(), "out-of-workdir directory must be rejected with a policy error");
    assert!(intents.is_empty(), "out-of-workdir directory must not emit OpenProjectFile");

    // In-workdir ordinary directory still emits OpenProjectFile with resolved initial_directory.
    let inside_dir = allowed.join("subdir");
    std::fs::create_dir_all(&inside_dir).expect("create subdir");
    state.open_file_path_draft = inside_dir.to_string_lossy().into_owned();
    hero_recent::dispatch_welcome_primary_action(&app, &mut state, 2, &mut intents);
    assert!(state.open_file_error.is_none(), "in-workdir directory should succeed: {:?}", state.open_file_error);
    assert!(
        intents.intents().iter().any(|it| matches!(it, UiIntent::OpenProjectFile { initial_directory: Some(_) })),
        "in-workdir directory must emit OpenProjectFile"
    );

    let _ = std::fs::remove_dir_all(&base);
}
