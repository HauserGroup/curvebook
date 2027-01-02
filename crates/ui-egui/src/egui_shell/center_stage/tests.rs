use super::*;
use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, RectPt};
use curvebook_engine::Session;

fn make_app_with_note(frozen: bool) -> UiApp {
    let mut doc = ProjectDocument::new("Notes Test").unwrap();
    let mut ds =
        DataSheet::new("data-1", "Test Sheet", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap()))
            .unwrap();
    ds.frozen = frozen;
    ds.floating_notes.push(FloatingNote::new("n1", RectPt::new(20.0, 24.0, 180.0, 90.0), "Initial note text"));
    doc.data_sheets.push(ds);
    doc.active_sheet_id = Some(SheetId::new("data-1"));
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    app
}

fn run_overlay_pass(
    ctx: &egui::Context,
    app: &UiApp,
    views: &mut EguiShellViewState,
    raw_input: egui::RawInput,
) -> (FrameInspectMeta, PendingUiIntents) {
    let tokens = Tokens::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::new();
    let stage_bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0));
    let mut input = raw_input;
    input.screen_rect = Some(stage_bounds);
    let mut out = ctx.run_ui(input, |ui| {
        let notes = collect_visible_floating_notes(app.document(), app.document().active_sheet_id.as_ref(), &views.center_stage.note_pinned);
        render_floating_notes_overlay(
            ui,
            app,
            views,
            FloatingNotesSpec { notes, stage_bounds, tokens: &tokens, enabled: true, notes_pane_focused: true },
            &mut meta,
            &mut intents,
        );
    });
    out.textures_delta.clear();
    (meta, intents)
}

fn click_raw(pos: egui::Pos2) -> [egui::RawInput; 2] {
    let mut down = egui::RawInput::default();
    down.events.push(egui::Event::PointerMoved(pos));
    down.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
    let mut up = egui::RawInput::default();
    up.events.push(egui::Event::PointerMoved(pos));
    up.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
    [down, up]
}

fn click_widget(ctx: &egui::Context, app: &UiApp, views: &mut EguiShellViewState, widget_id: &str) -> (FrameInspectMeta, PendingUiIntents) {
    let _ = run_overlay_pass(ctx, app, views, egui::RawInput::default());
    let (meta0, _) = run_overlay_pass(ctx, app, views, egui::RawInput::default());
    let rect = meta0.find_by_widget_id(widget_id).unwrap_or_else(|| panic!("missing widget {widget_id}")).clipped_rect;
    let [down, up] = click_raw(rect.center());
    let _ = run_overlay_pass(ctx, app, views, down);
    run_overlay_pass(ctx, app, views, up)
}

#[test]
fn floating_note_color_cycle_covers_all_presets() {
    assert_eq!(next_floating_note_color(FloatingNote::DEFAULT_FILL), "blue");
    assert_eq!(next_floating_note_color(FloatingNote::BLUE_FILL), "green");
    assert_eq!(next_floating_note_color(FloatingNote::GREEN_FILL), "red");
    assert_eq!(next_floating_note_color(FloatingNote::RED_FILL), "gray");
    assert_eq!(next_floating_note_color(FloatingNote::GRAY_FILL), "yellow");
    assert_eq!(next_floating_note_color(curvebook_palette::Rgba8::rgba(0, 0, 0, 0)), "blue");
    assert_eq!(next_floating_note_color(curvebook_palette::Rgba8::rgb(12, 34, 56)), "yellow");
}

#[test]
fn floating_note_header_buttons_do_not_overlap_and_emit_authoring_commands() {
    let app = make_app_with_note(false);
    let mut views = EguiShellViewState::default();
    let ctx = egui::Context::default();

    let (meta, _) = run_overlay_pass(&ctx, &app, &mut views, egui::RawInput::default());
    let card = meta.find_by_widget_id("floating_note.data-1.n1.card").expect("card");
    assert!(card.clipped_rect.width() >= 220.0, "card width={}", card.clipped_rect.width());

    let header_ids = [
        "floating_note.data-1.n1.drag_handle",
        "floating_note.data-1.n1.edit",
        "floating_note.data-1.n1.color",
        "floating_note.data-1.n1.pin",
        "floating_note.data-1.n1.collapse",
        "floating_note.data-1.n1.delete",
    ];
    let rects: Vec<Rect> = header_ids
        .iter()
        .map(|id| {
            let node = meta.find_by_widget_id(id).unwrap_or_else(|| panic!("missing {id}"));
            assert_eq!(node.z_layer, ZLayer::FloatingOverlay);
            assert!(node.enabled, "{id} should be enabled");
            if !id.ends_with(".drag_handle") {
                assert!(node.clipped_rect.width() >= 24.0 && node.clipped_rect.height() >= 24.0, "{id} hitbox too small");
            }
            node.clipped_rect
        })
        .collect();
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            let inter = rects[i].intersect(rects[j]);
            assert!(!inter.is_positive(), "header controls {} and {} overlap: {:?}", header_ids[i], header_ids[j], inter);
        }
    }

    // Cycle color emits sheet.updateFloatingNote with fill_color: "blue".
    let (_, color_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-1.n1.color");
    assert!(color_intents.intents().iter().any(|i| matches!(
        i,
        UiIntent::EngineCommand { command_id, params }
            if command_id == "sheet.updateFloatingNote"
                && params["sheet_id"] == json!("data-1")
                && params["note_id"] == json!("n1")
                && params["fill_color"] == json!("blue")
    )));

    // Delete emits sheet.deleteFloatingNote.
    let (_, del_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-1.n1.delete");
    assert!(del_intents.intents().iter().any(|i| matches!(
        i,
        UiIntent::EngineCommand { command_id, params }
            if command_id == "sheet.deleteFloatingNote"
                && params["sheet_id"] == json!("data-1")
                && params["note_id"] == json!("n1")
    )));

    // Edit opens inline editor with Save & Cancel; Save emits sheet.updateFloatingNote.
    let _ = click_widget(&ctx, &app, &mut views, "floating_note.data-1.n1.edit");
    assert!(views.center_stage.editing_floating_note.is_some());
    if let Some(edit) = views.center_stage.editing_floating_note.as_mut() {
        edit.draft_text = String::from("Updated observation");
    }
    let (edit_meta, _) = run_overlay_pass(&ctx, &app, &mut views, egui::RawInput::default());
    let ed_rect = edit_meta.find_by_widget_id("floating_note.data-1.n1.editor").expect("editor").clipped_rect;
    let save_rect = edit_meta.find_by_widget_id("floating_note.data-1.n1.save").expect("save").clipped_rect;
    let cancel_rect = edit_meta.find_by_widget_id("floating_note.data-1.n1.cancel").expect("cancel").clipped_rect;
    let resize_rect = edit_meta.find_by_widget_id("floating_note.data-1.n1.resize_handle").expect("resize").clipped_rect;
    assert!(!ed_rect.intersect(save_rect).is_positive());
    assert!(!save_rect.intersect(cancel_rect).is_positive());
    assert!(!save_rect.intersect(resize_rect).is_positive());

    let (_, save_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-1.n1.save");
    assert!(views.center_stage.editing_floating_note.is_none());
    assert!(save_intents.intents().iter().any(|i| matches!(
        i,
        UiIntent::EngineCommand { command_id, params }
            if command_id == "sheet.updateFloatingNote"
                && params["sheet_id"] == json!("data-1")
                && params["note_id"] == json!("n1")
                && params["body_markdown"] == json!("Updated observation")
    )));

    // Cancel exits edit mode without emitting an engine mutation.
    let _ = click_widget(&ctx, &app, &mut views, "floating_note.data-1.n1.edit");
    assert!(views.center_stage.editing_floating_note.is_some());
    let (_, cancel_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-1.n1.cancel");
    assert!(views.center_stage.editing_floating_note.is_none());
    assert!(cancel_intents.is_empty());

    // Collapse on unfrozen sheet persists via sheet.updateFloatingNote.
    let (_, col_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-1.n1.collapse");
    assert!(col_intents.intents().iter().any(|i| matches!(
        i,
        UiIntent::EngineCommand { command_id, params }
            if command_id == "sheet.updateFloatingNote"
                && params["sheet_id"] == json!("data-1")
                && params["note_id"] == json!("n1")
                && params["minimized"] == json!(true)
    )));
}

#[test]
fn floating_note_frozen_sheet_disables_mutating_actions_and_uses_ephemeral_collapse() {
    let app = make_app_with_note(true);
    let mut views = EguiShellViewState::default();
    let ctx = egui::Context::default();

    let (meta, _) = run_overlay_pass(&ctx, &app, &mut views, egui::RawInput::default());
    for id in ["floating_note.data-1.n1.edit", "floating_note.data-1.n1.color", "floating_note.data-1.n1.delete"] {
        let node = meta.find_by_widget_id(id).unwrap_or_else(|| panic!("missing {id}"));
        assert!(!node.enabled, "{id} must be disabled on frozen sheet");
        assert!(node.disabled_reason.as_deref().is_some_and(|r| !r.is_empty()), "{id} must explain frozen disabled reason");
    }
    assert!(meta.find_by_widget_id("floating_note.data-1.n1.pin").expect("pin").enabled);
    assert!(meta.find_by_widget_id("floating_note.data-1.n1.collapse").expect("collapse").enabled);

    let (_, col_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-1.n1.collapse");
    assert!(col_intents.intents().iter().any(|i| matches!(
        i,
        UiIntent::ToggleFloatingNoteCollapsed { sheet_id, note_id }
            if sheet_id.as_str() == "data-1" && note_id == "n1"
    )));
    assert!(!col_intents.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { .. })));
}

#[test]
fn floating_note_frozen_nav_collapse_does_not_trap_unfrozen_note_1_collapsed() {
    let mut doc = ProjectDocument::new("Frozen Collapse Isolation").unwrap();
    let mut frozen_ds =
        DataSheet::new("data-frozen", "Frozen Sheet", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap()))
            .unwrap();
    frozen_ds.floating_notes.push(FloatingNote::new("note-1", RectPt::new(20.0, 24.0, 240.0, 110.0), "Frozen note"));
    frozen_ds.frozen = true;

    let mut live_ds =
        DataSheet::new("data-live", "Live Sheet", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap()))
            .unwrap();
    live_ds.floating_notes.push(FloatingNote::new("note-1", RectPt::new(20.0, 24.0, 240.0, 110.0), "Live note"));

    doc.data_sheets.extend([frozen_ds, live_ds]);
    doc.active_sheet_id = Some(SheetId::new("data-frozen"));
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();

    let mut views = EguiShellViewState::default();
    let ctx = egui::Context::default();

    // 1. Collapse "note-1" on the frozen sheet (writes ("note-1", true) into app.nav.floating_notes_collapsed).
    let (_, mut frozen_col_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-frozen.note-1.collapse");
    assert!(frozen_col_intents.commit_if_settled(&mut app, false).is_ok());
    assert_eq!(app.nav.floating_notes_collapsed.get(&(SheetId::new("data-frozen"), String::from("note-1"))).copied(), Some(true));

    // 2. Switch to unfrozen "data-live" which also has auto-generated "note-1": it must render expanded.
    app.execute_command("sheet.select", json!({ "sheet_id": "data-live" })).unwrap();
    app.sync_views();
    let (meta_live, _) = run_overlay_pass(&ctx, &app, &mut views, egui::RawInput::default());
    let live_card = meta_live.find_by_widget_id("floating_note.data-live.note-1.card").expect("live card");
    assert!(live_card.clipped_rect.height() >= FLOATING_NOTE_MIN_H_PT, "stale frozen nav collapse trapped unfrozen note-1");

    // 3. Collapse then expand "note-1" on "data-live" via persisted engine updates; expand must stay expanded after mutation_seq sync.
    let (_, mut live_col_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-live.note-1.collapse");
    assert!(live_col_intents.commit_if_settled(&mut app, false).is_ok());
    assert!(app.document().data_sheet(&SheetId::new("data-live")).unwrap().floating_notes[0].minimized);
    let (meta_min, _) = run_overlay_pass(&ctx, &app, &mut views, egui::RawInput::default());
    assert!(meta_min.find_by_widget_id("floating_note.data-live.note-1.card").expect("collapsed live").clipped_rect.height() <= 28.0);

    let (_, mut live_exp_intents) = click_widget(&ctx, &app, &mut views, "floating_note.data-live.note-1.collapse");
    assert!(live_exp_intents.commit_if_settled(&mut app, false).is_ok());
    assert!(!app.document().data_sheet(&SheetId::new("data-live")).unwrap().floating_notes[0].minimized);
    let (meta_exp, _) = run_overlay_pass(&ctx, &app, &mut views, egui::RawInput::default());
    assert!(
        meta_exp.find_by_widget_id("floating_note.data-live.note-1.card").expect("expanded live").clipped_rect.height() >= FLOATING_NOTE_MIN_H_PT,
        "expanded unfrozen note-1 snapped back to collapsed via app.nav.floating_notes_collapsed"
    );

    // 4. Unfreezing "data-frozen" itself also restores authoritative persisted minimized=false state.
    app.execute_command("sheet.select", json!({ "sheet_id": "data-frozen" })).unwrap();
    app.execute_command("sheet.unfreeze", json!({ "sheet_id": "data-frozen" })).unwrap();
    app.sync_views();
    let (meta_unfrozen, _) = run_overlay_pass(&ctx, &app, &mut views, egui::RawInput::default());
    assert!(
        meta_unfrozen.find_by_widget_id("floating_note.data-frozen.note-1.card").expect("unfrozen card").clipped_rect.height()
            >= FLOATING_NOTE_MIN_H_PT,
        "unfrozen sheet note-1 must follow persisted minimized=false"
    );
}

#[test]
fn mv_formula_bar_renders_in_secondary_split_pane_for_target_sheet() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;

    let mut doc = ProjectDocument::new("MV Split Formula Bar").unwrap();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    doc.add_data_sheet(DataSheet::new("col-1", "Col", TableArchetype::Column(col)).unwrap()).unwrap();
    let mv = MultipleVariablesTable::new(2, 3).unwrap();
    doc.add_data_sheet(DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("sheet.select", json!({ "sheet_id": "col-1" })).unwrap();
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::new("col-1"));
    app.split.secondary_sheet_id = Some(SheetId::new("mv-1"));
    app.grid.formula_bar.active = true;
    app.grid.formula_bar.target_sheet_id = Some(SheetId::new("mv-1"));
    app.grid.formula_bar.target_column = Some(1);
    app.grid.formula_bar.target_title = String::from("Calc");
    app.sync_views();

    let ctx = egui::Context::default();
    let mut views = EguiShellViewState::default();
    let mut run_shell = |app_ref: &UiApp| -> FrameInspectMeta {
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::new();
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = crate::egui_shell::inspect_bridge::render_egui_shell_frame(ui, app_ref, &mut views, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
        meta
    };

    let meta1 = run_shell(&app);
    let fb_rect = meta1.find_by_widget_id("formula_bar.input").expect("formula_bar.input missing in Secondary split pane").clipped_rect;
    let sec_rect = meta1.find_by_widget_id("center.pane.secondary").expect("center.pane.secondary missing").clipped_rect;
    let pri_rect = meta1.find_by_widget_id("center.pane.primary").expect("center.pane.primary missing").clipped_rect;
    assert!(sec_rect.intersects(fb_rect) && !pri_rect.intersects(fb_rect), "formula bar must render in Secondary pane {sec_rect:?}, got {fb_rect:?}");

    // Even when active_sheet_id == mv-1 and target_sheet_id == None, the bar must still render inside Secondary.
    app.execute_command("sheet.select", json!({ "sheet_id": "mv-1" })).unwrap();
    app.split.primary_sheet_id = Some(SheetId::new("col-1"));
    app.split.secondary_sheet_id = Some(SheetId::new("mv-1"));
    app.grid.formula_bar.target_sheet_id = None;
    app.sync_views();

    let meta2 = run_shell(&app);
    let fb_rect2 = meta2.find_by_widget_id("formula_bar.input").expect("formula_bar.input missing with target_sheet_id=None").clipped_rect;
    let sec_rect2 = meta2.find_by_widget_id("center.pane.secondary").expect("center.pane.secondary missing").clipped_rect;
    let pri_rect2 = meta2.find_by_widget_id("center.pane.primary").expect("center.pane.primary missing").clipped_rect;
    assert!(sec_rect2.intersects(fb_rect2) && !pri_rect2.intersects(fb_rect2), "formula bar must stay in Secondary pane, got {fb_rect2:?}");
}

#[test]
fn split_header_disambiguation_and_graph_upstream_caches_reuse_until_mutation() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::Arc;

    use super::split_stage::{cached_graph_upstream_deps, cached_split_header_disambiguation};

    let mut app = UiApp::new();
    let d1_out = app.execute_command("sheet.createData", json!({ "title": "Shared Name", "kind": "xy", "auto_graph": false }))?;
    let d1 = SheetId::new(d1_out.payload.get("sheet_id").and_then(serde_json::Value::as_str).ok_or("d1")?);
    let d2_out = app.execute_command("sheet.createData", json!({ "title": "Shared Name", "kind": "xy", "auto_graph": false }))?;
    let d2 = SheetId::new(d2_out.payload.get("sheet_id").and_then(serde_json::Value::as_str).ok_or("d2")?);
    let g1_out = app.execute_command("graph.create", json!({ "data_sheet_id": d1.as_str(), "title": "Plot 1" }))?;
    let g1 = SheetId::new(g1_out.payload.get("sheet_id").and_then(serde_json::Value::as_str).ok_or("g1")?);
    app.sync_views();

    let ctx = egui::Context::default();
    let dis1 = cached_split_header_disambiguation(&ctx, &app);
    let dis2 = cached_split_header_disambiguation(&ctx, &app);
    assert!(Arc::ptr_eq(&dis1, &dis2), "steady split panes must share one cached disambiguation map");
    assert!(dis1.disambig.get(&d1).is_some_and(|info| info.has_duplicate_title));
    assert!(dis1.disambig.get(&d2).is_some_and(|info| info.has_duplicate_title));

    let deps1 = cached_graph_upstream_deps(&ctx, &app);
    let deps2 = cached_graph_upstream_deps(&ctx, &app);
    assert!(Arc::ptr_eq(&deps1, &deps2), "steady frames must reuse cached graph upstream dependencies");
    assert!(deps1.graph_depends_on(&g1, &d1));
    assert!(!deps1.graph_depends_on(&g1, &d2));

    // Renaming one duplicate sheet bumps mutation_seq and invalidates both caches.
    app.execute_command("sheet.rename", json!({ "sheet_id": d2.as_str(), "title": "Distinct Name" }))?;
    app.sync_views();
    let dis3 = cached_split_header_disambiguation(&ctx, &app);
    assert!(!Arc::ptr_eq(&dis2, &dis3), "mutation_seq bump must invalidate split header disambiguation cache");
    assert!(dis3.disambig.get(&d1).is_some_and(|info| !info.has_duplicate_title));
    let deps3 = cached_graph_upstream_deps(&ctx, &app);
    assert!(!Arc::ptr_eq(&deps2, &deps3), "mutation_seq bump must invalidate graph upstream dependency cache");
    Ok(())
}

#[test]
fn split_header_chrome_uses_workspace_header_bg() {
    let tokens = Tokens::for_mode(crate::theme::UiThemeMode::Light);
    assert_ne!(tokens.workspace_header_bg, tokens.surface_backdrop, "Light workspace_header_bg must differ from surface_backdrop");
    let ctx = egui::Context::default();
    let header_rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(480.0, tokens.metrics.panel_header_h));
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(header_rect), ..Default::default() }, |ui| {
        super::split_stage::paint_split_header_chrome(ui, header_rect, &tokens, true);
    });
    out.textures_delta.clear();
    let mut has_bg = false;
    let mut has_divider = false;
    let mut has_focus = false;
    for clipped in &out.shapes {
        match &clipped.shape {
            egui::Shape::Rect(r) if r.fill == tokens.workspace_header_bg && r.rect == header_rect => has_bg = true,
            egui::Shape::LineSegment { stroke, .. } if stroke.color == tokens.divider => has_divider = true,
            egui::Shape::LineSegment { stroke, .. } if stroke.color == tokens.accent => has_focus = true,
            egui::Shape::Vec(children) => {
                for ch in children {
                    match ch {
                        egui::Shape::Rect(r) if r.fill == tokens.workspace_header_bg && r.rect == header_rect => has_bg = true,
                        egui::Shape::LineSegment { stroke, .. } if stroke.color == tokens.divider => has_divider = true,
                        egui::Shape::LineSegment { stroke, .. } if stroke.color == tokens.accent => has_focus = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    assert!(has_bg, "split header chrome must fill with tokens.workspace_header_bg");
    assert!(has_divider, "split header chrome must preserve internal bottom divider");
    assert!(has_focus, "focused split header chrome must preserve top accent indicator");
}
