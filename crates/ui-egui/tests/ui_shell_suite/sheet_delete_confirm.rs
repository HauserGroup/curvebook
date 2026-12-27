#![forbid(unsafe_code)]
//! Dependent-sheet delete confirmation parity across in-window Menu Bar and Command Palette (`R10.52`).

use crate::prelude::*;
use curvebook_engine::cmd::sheet::preview_sheet_delete_dependents;
use curvebook_ui_egui::egui_shell::command_palette::filter_palette_commands;

struct DeleteConfirmHarnessState {
    app: UiApp,
}

fn render_delete_confirm_harness(ui: &mut egui::Ui, meta: &mut FrameInspectMeta, state: &mut DeleteConfirmHarnessState) {
    let mut intents = PendingUiIntents::new();
    let mut views = std::mem::take(&mut state.app.egui_views);
    let _ = render_egui_shell_frame(ui, &state.app, &mut views, meta, &mut intents);
    state.app.egui_views = views;
    let _ = intents.commit_if_settled(&mut state.app, ui.ctx().will_discard());
}

fn make_driver(app: UiApp) -> EguiHumanPathDriver<'static, DeleteConfirmHarnessState> {
    let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), "en");
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        DeleteConfirmHarnessState { app },
        ViewportMetrics::new(1440.0, 800.0, 1.0),
        tokens,
        build_driver_font_definitions(),
        render_delete_confirm_harness,
    );
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver
}

#[test]
fn dependent_sheet_delete_confirmation_across_menu_bar_and_command_palette() -> TestRes {
    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;
    assert_eq!(app.set_locale("en"), "en");

    // Create a DataSheet with auto_family (paired Info + Graph), a downstream ResultSheet, and a Layout embedding the Graph.
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-root", "title": "Assay Data", "kind": "column", "cols": 2, "rows": 3, "auto_family": true }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("table.setCells", json!({ "sheet_id": "ds-root", "rows": [[10.0, 20.0], [12.0, 22.0], [11.0, 21.0]] }))
        .map_err(|e| e.to_string())?;
    app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-root", "kind": "descriptive_stats", "title": "Summary Stats" }))
        .map_err(|e| e.to_string())?;
    let graph_id = app.document().graph_sheets.first().map(|g| g.id.clone()).ok_or("missing auto graph")?;
    let info_id = app.document().data_sheet(&SheetId::new("ds-root")).and_then(|d| d.info_sheet_id.clone()).ok_or("missing paired info")?;
    let result_id = app.document().result_sheets.first().map(|r| r.id.clone()).ok_or("missing result")?;
    app.execute_command("layout.create", json!({ "sheet_id": "lay-keep", "title": "Surviving Layout" })).map_err(|e| e.to_string())?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "lay-keep", "graph_sheet_id": graph_id.as_str() })).map_err(|e| e.to_string())?;
    // Also add an independent leaf DataSheet (no paired info, no auto graph).
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-leaf", "title": "Leaf Table", "kind": "column", "cols": 1, "rows": 2, "auto_family": false, "auto_graph": false }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-root" })).map_err(|e| e.to_string())?;

    let expected_deps = preview_sheet_delete_dependents(app.document(), &SheetId::new("ds-root"));
    assert!(expected_deps.contains(&info_id), "paired unshared info must be in preview: {expected_deps:?}");
    assert!(expected_deps.contains(&result_id), "downstream result must be in preview: {expected_deps:?}");
    assert!(expected_deps.contains(&graph_id), "downstream graph must be in preview: {expected_deps:?}");
    assert!(!expected_deps.contains(&SheetId::new("lay-keep")), "surviving layout must not be in preview: {expected_deps:?}");
    assert!(!expected_deps.contains(&SheetId::new("ds-leaf")), "unrelated leaf must not be in preview: {expected_deps:?}");

    let mut driver = make_driver(app);

    // (a) Menu Bar Edit -> Delete Sheet opens NavigatorDeleteConfirmState without mutating the document; Cancel preserves all sheets.
    driver.click_widget_id("menu.edit")?;
    driver.click_widget_id("menu.sheet.delete")?;
    let confirm = driver.state().app.egui_views.leading_dock.delete_confirm.clone().ok_or("expected delete_confirm modal from Menu Bar")?;
    let listed_ids: Vec<SheetId> = confirm.dependents.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(listed_ids, expected_deps, "modal dependents must exactly match engine cascade preview");
    assert_dependent_kind_suffixes(&confirm.dependents, &graph_id, &result_id, &info_id);
    assert!(driver.state().app.document().data_sheet(&SheetId::new("ds-root")).is_some(), "document must not mutate before confirm");
    assert!(driver.frame_meta().find_by_widget_id("dialog.nav_delete_confirm").is_some());

    driver.click_widget_id("nav.delete_confirm.cancel")?;
    assert!(driver.state().app.egui_views.leading_dock.delete_confirm.is_none());
    assert!(driver.state().app.document().data_sheet(&SheetId::new("ds-root")).is_some());
    assert!(driver.state().app.document().info_sheet(&info_id).is_some());
    assert!(driver.state().app.document().result_sheet(&result_id).is_some());
    assert!(driver.state().app.document().graph_sheet(&graph_id).is_some());

    // (b) Command Palette "Delete Sheet" opens modal with exact list.
    // I5.2 / I4.5: Bare Enter MUST NOT trigger destructive cascade deletion; explicit Confirm click deletes exact listed set + root while keeping lay-keep & ds-leaf.
    driver.click_widget_id("toolbar.command_palette")?;
    driver.type_text("sheet.delete")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    let confirm_pal =
        driver.state().app.egui_views.leading_dock.delete_confirm.clone().ok_or("expected delete_confirm modal from Command Palette")?;
    let pal_listed_ids: Vec<SheetId> = confirm_pal.dependents.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(pal_listed_ids, expected_deps);

    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(
        driver.state().app.egui_views.leading_dock.delete_confirm.is_some(),
        "I5.2: bare Enter must NOT confirm dependent-sheet destructive deletion"
    );
    assert!(
        driver.state().app.document().data_sheet(&SheetId::new("ds-root")).is_some(),
        "I5.2: bare Enter must NOT delete ds-root or its dependents"
    );

    let confirm_btn = driver.frame_meta().find_by_widget_id("nav.delete_confirm.confirm").ok_or("missing nav.delete_confirm.confirm")?;
    assert_eq!(confirm_btn.label, "Delete Sheet", "I4.5: single-sheet confirm button must use named destructive label");

    driver.click_widget_id("nav.delete_confirm.confirm")?;
    assert!(driver.state().app.egui_views.leading_dock.delete_confirm.is_none());
    let doc_after = driver.state().app.document();
    assert!(doc_after.data_sheet(&SheetId::new("ds-root")).is_none());
    for dep in &expected_deps {
        assert!(doc_after.sheet_section(dep).is_none(), "expected dependent `{dep}` deleted");
    }
    assert!(doc_after.layout_sheet(&SheetId::new("lay-keep")).is_some(), "surviving layout must remain");
    assert!(doc_after.data_sheet(&SheetId::new("ds-leaf")).is_some(), "unrelated leaf must remain");

    // (c) I4.5: Leaf sheet with zero downstream dependents executes immediately via engine (NO modal) and is 100% undoable via Edit > Undo.
    assert_immediate_undoable_leaf_delete(&mut driver)?;

    // (d) With no active sheet (even when lay-keep still exists), Menu Bar and Command Palette entries for sheet.delete are disabled.
    let mut no_active_doc = driver.state().app.document().clone();
    no_active_doc.active_sheet_id = None;
    *driver.state_mut().app.session_mut() = Session::from_document(no_active_doc);
    driver.run_settled();
    let tip = curvebook_ui_egui::menus::command_tooltip(&driver.state().app, "sheet.delete").ok_or("missing sheet.delete tooltip")?;
    assert!(!tip.enabled, "sheet.delete tooltip must be disabled when active_sheet_id is None");
    driver.click_widget_id("menu.edit")?;
    let menu_entry = driver.frame_meta().find_by_widget_id("menu.sheet.delete").ok_or("missing menu.sheet.delete")?;
    assert!(!menu_entry.enabled, "menu.sheet.delete must be disabled when active_sheet_id is None");
    let pal_rows = filter_palette_commands(&driver.state().app, "sheet.delete", 16);
    let pal_del = pal_rows.iter().find(|r| r.id == "sheet.delete").ok_or("missing sheet.delete in palette rows")?;
    assert!(!pal_del.enabled, "palette sheet.delete must be disabled when active_sheet_id is None");
    assert!(driver.state().app.document().layout_sheet(&SheetId::new("lay-keep")).is_some(), "no fallback sheet may be deleted");
    Ok(())
}

fn assert_dependent_kind_suffixes(dependents: &[(SheetId, String)], graph_id: &SheetId, result_id: &SheetId, info_id: &SheetId) {
    let label_for = |target: &SheetId| -> Option<&str> { dependents.iter().find(|(id, _)| id == target).map(|(_, l)| l.as_str()) };
    assert_eq!(label_for(graph_id), Some("Assay Data (Graph)"), "dependent graph must carry (Graph) kind suffix");
    assert_eq!(label_for(result_id), Some("Summary Stats (Result)"), "dependent result must carry (Result) kind suffix");
    assert!(
        label_for(info_id).is_some_and(|lbl| lbl.ends_with(" (Info)")),
        "dependent info sheet must carry (Info) kind suffix, got {:?}",
        label_for(info_id)
    );
}

fn assert_immediate_undoable_leaf_delete(driver: &mut EguiHumanPathDriver<'static, DeleteConfirmHarnessState>) -> TestRes {
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "ds-leaf" })).map_err(|e| e.to_string())?;
    driver.run_settled();
    driver.click_widget_id("menu.edit")?;
    driver.click_widget_id("menu.sheet.delete")?;
    assert!(
        driver.state().app.egui_views.leading_dock.delete_confirm.is_none(),
        "I4.5: zero-dependent leaf sheet delete must NOT pop a confirmation modal"
    );
    assert!(driver.state().app.document().data_sheet(&SheetId::new("ds-leaf")).is_none(), "I4.5: leaf sheet must be deleted immediately");
    let notice = driver.state().app.canvas_dialogs.active_notice().ok_or("I4.5: immediate leaf delete must publish an Undo status notice")?;
    assert!(notice.message.contains("Leaf Table"), "notice must name the deleted sheet: {:?}", notice.message);
    assert!(notice.remediation.as_deref().unwrap_or("").contains("Undo"), "notice must remind the scientist of Undo: {:?}", notice.remediation);

    driver.click_widget_id("menu.edit")?;
    driver.click_widget_id("menu.edit.undo")?;
    driver.run_settled();
    assert!(
        driver.state().app.document().data_sheet(&SheetId::new("ds-leaf")).is_some(),
        "I4.5: Edit > Undo must restore immediately deleted leaf sheet"
    );
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "ds-leaf" })).map_err(|e| e.to_string())?;
    driver.run_settled();
    driver.click_widget_id("menu.edit")?;
    driver.click_widget_id("menu.sheet.delete")?;
    assert!(driver.state().app.document().data_sheet(&SheetId::new("ds-leaf")).is_none(), "second leaf delete must also succeed immediately");
    Ok(())
}

#[test]
fn paired_info_delete_prompts_affected_surviving_and_batch_table_plus_layout_deletes_both() -> TestRes {
    use curvebook_ui_egui::interaction::PointerButton;

    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;
    assert_eq!(app.set_locale("en"), "en");

    // Seed DataSheet with paired Info + Graph, plus a Layout embedding that Graph.
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-pair", "title": "Paired Data", "kind": "column", "cols": 1, "rows": 2, "auto_family": true }),
    )
    .map_err(|e| e.to_string())?;
    let info_id = app.document().data_sheet(&SheetId::new("ds-pair")).and_then(|d| d.info_sheet_id.clone()).ok_or("missing paired info")?;
    let graph_id = app.document().graph_sheets.first().map(|g| g.id.clone()).ok_or("missing paired graph")?;
    app.execute_command("layout.create", json!({ "sheet_id": "lay-pair", "title": "Paired Layout" })).map_err(|e| e.to_string())?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "lay-pair", "graph_sheet_id": graph_id.as_str() })).map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": info_id.as_str() })).map_err(|e| e.to_string())?;

    let mut driver = make_driver(app);

    // CB-029: RequestDeleteSheet on paired Info opens confirmation listing ds-pair as affected surviving; Cancel preserves association.
    driver.click_widget_id("menu.edit")?;
    driver.click_widget_id("menu.sheet.delete")?;
    let confirm_info =
        driver.state().app.egui_views.leading_dock.delete_confirm.clone().ok_or("expected delete_confirm modal for paired Info sheet")?;
    assert!(confirm_info.dependents.is_empty(), "paired Info does not cascade-delete DataSheet");
    assert!(
        confirm_info.affected_surviving.iter().any(|(id, lbl)| *id == SheetId::new("ds-pair") && lbl == "Paired Data (Data Table)"),
        "paired DataSheet must appear in affected_surviving with (Data Table) kind suffix: {:?}",
        confirm_info.affected_surviving
    );
    assert!(driver.state().app.document().info_sheet(&info_id).is_some(), "Info sheet must remain before confirm");
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(
        driver.state().app.egui_views.leading_dock.delete_confirm.is_some() && driver.state().app.document().info_sheet(&info_id).is_some(),
        "I5.2: bare Enter must NOT confirm paired Info deletion"
    );
    driver.click_widget_id("nav.delete_confirm.cancel")?;
    assert_eq!(
        driver.state().app.document().data_sheet(&SheetId::new("ds-pair")).and_then(|d| d.info_sheet_id.as_ref()),
        Some(&info_id),
        "Cancel must preserve Info association"
    );

    // CB-030: Multi-selecting ds-pair + lay-pair in Navigator and deleting via context menu includes lay-pair in roots and deletes BOTH on confirm.
    driver.state_mut().app.egui_views.leading_dock.selected_sheet_ids = [SheetId::new("ds-pair"), SheetId::new("lay-pair")].into_iter().collect();
    driver.run_settled();
    let ds_pos = driver.frame_meta().find_by_widget_id("nav.sheet.ds-pair").ok_or("missing nav.sheet.ds-pair")?.clipped_rect.center();
    driver.click_at_button(ds_pos, PointerButton::Secondary, curvebook_ui_egui::interaction::KeyModifiers::default())?;
    driver.click_widget_id("nav.ctx.delete")?;

    let confirm_batch = driver.state().app.egui_views.leading_dock.delete_confirm.clone().ok_or("expected batch delete_confirm modal")?;
    assert!(
        confirm_batch.sheet_ids.contains(&SheetId::new("ds-pair")) && confirm_batch.sheet_ids.contains(&SheetId::new("lay-pair")),
        "batch delete roots must retain explicitly selected layout alongside data table: {:?}",
        confirm_batch.sheet_ids
    );
    let batch_btn = driver.frame_meta().find_by_widget_id("nav.delete_confirm.confirm").ok_or("missing batch confirm button")?;
    assert_eq!(batch_btn.label, "Delete 2 Sheets", "I4.5: multi-sheet confirm button must name sheet count");
    driver.click_widget_id("nav.delete_confirm.confirm")?;

    let doc_after = driver.state().app.document();
    assert!(doc_after.data_sheet(&SheetId::new("ds-pair")).is_none(), "ds-pair must be deleted");
    assert!(doc_after.graph_sheet(&graph_id).is_none(), "cascade graph must be deleted");
    assert!(doc_after.layout_sheet(&SheetId::new("lay-pair")).is_none(), "explicitly selected layout must ALSO be deleted");
    Ok(())
}

#[test]
fn cb_1276_multi_select_delete_parent_and_dependents_succeeds_without_redundant_modal_or_orphans() -> TestRes {
    use curvebook_ui_egui::interaction::PointerButton;

    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;
    assert_eq!(app.set_locale("en"), "en");

    // Case A: DataSheet + GraphSheet both selected in Navigator -> delete via context menu must delete BOTH with zero conflict or redundant modal.
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-a", "title": "Assay A", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": true, "auto_info": false }),
    )
    .map_err(|e| e.to_string())?;
    let gs_a = app.document().graph_sheets.first().map(|g| g.id.clone()).ok_or("missing gs_a")?;

    // Case B: DataSheet + paired InfoSheet (no Graph) both selected -> RequestDeleteSheets must delete BOTH (no orphan Info).
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-b", "title": "Assay B", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": true }),
    )
    .map_err(|e| e.to_string())?;
    let info_b = app.document().data_sheet(&SheetId::new("ds-b")).and_then(|d| d.info_sheet_id.clone()).ok_or("missing info_b")?;

    // Case C: DataSheet + GraphSheet both selected in Portfolio Gallery -> delete must delete BOTH with zero redundant modal.
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-c", "title": "Assay C", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": true, "auto_info": false }),
    )
    .map_err(|e| e.to_string())?;
    let gs_c = app.document().graph_sheets.iter().find(|g| g.id != gs_a).map(|g| g.id.clone()).ok_or("missing gs_c")?;

    let mut driver = make_driver(app);

    // (A) Navigator multi-select [ds-a, gs-a] -> context menu Delete.
    driver.state_mut().app.egui_views.leading_dock.selected_sheet_ids = [SheetId::new("ds-a"), gs_a.clone()].into_iter().collect();
    driver.run_settled();
    let ds_a_pos = driver.frame_meta().find_by_widget_id("nav.sheet.ds-a").ok_or("missing nav.sheet.ds-a")?.clipped_rect.center();
    driver.click_at_button(ds_a_pos, PointerButton::Secondary, curvebook_ui_egui::interaction::KeyModifiers::default())?;
    driver.click_widget_id("nav.ctx.delete")?;
    assert!(
        driver.state().app.egui_views.leading_dock.delete_confirm.is_none(),
        "CB-1276: selecting parent + all dependents must not pop redundant delete_confirm modal"
    );
    assert!(driver.state().app.document().data_sheet(&SheetId::new("ds-a")).is_none(), "CB-1276: ds-a must be deleted");
    assert!(driver.state().app.document().graph_sheet(&gs_a).is_none(), "CB-1276: gs_a must be deleted");

    // (B) Direct RequestDeleteSheets on [ds-b, info-b].
    let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::new();
    intents.push(curvebook_ui_egui::egui_shell::UiIntent::RequestDeleteSheets { sheet_ids: vec![SheetId::new("ds-b"), info_b.clone()] });
    let _ = intents.commit_if_settled(&mut driver.state_mut().app, false).map_err(|e| e.to_string())?;
    driver.run_settled();
    assert!(driver.state().app.egui_views.leading_dock.delete_confirm.is_none(), "CB-1276: [ds-b, info-b] must execute immediately without modal");
    assert!(driver.state().app.document().data_sheet(&SheetId::new("ds-b")).is_none(), "CB-1276: ds-b must be deleted");
    assert!(driver.state().app.document().info_sheet(&info_b).is_none(), "CB-1276: paired info_b must NOT be left orphaned");

    // (C) Portfolio Gallery multi-select [ds-c, gs-c] -> delete.
    driver.state_mut().app.nav.gallery.open = true;
    driver.state_mut().app.nav.gallery.selected_ids = [SheetId::new("ds-c"), gs_c.clone()].into_iter().collect();
    driver.run_settled();
    driver.click_widget_id("gallery.batch.delete")?;
    assert!(
        driver.state().app.egui_views.leading_dock.delete_confirm.is_none(),
        "CB-1276: gallery delete of parent + all dependents must not pop redundant modal"
    );
    assert!(driver.state().app.document().data_sheet(&SheetId::new("ds-c")).is_none(), "CB-1276: ds-c must be deleted");
    assert!(driver.state().app.document().graph_sheet(&gs_c).is_none(), "CB-1276: gs_c must be deleted");

    Ok(())
}

#[test]
fn nav_delete_confirm_avoids_dirty_bullet_glyph_and_restores_focus_on_cancel() -> TestRes {
    let mut app = ShellFixture::rich_workspace_app();
    app.nav.navigator_open = true;
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-xy" })).map_err(|e| e.to_string())?;
    app.sync_views();
    let mut driver = ShellFixture::driver_at(app, 1280.0, 800.0);
    let opener_id = driver.frame_meta().find_by_widget_id("toolbar.sheet_delete").ok_or("missing toolbar.sheet_delete")?.egui_id;
    driver.ctx().memory_mut(|m| m.request_focus(opener_id));
    driver.run_settled();

    driver.click_widget_id("toolbar.sheet_delete")?;
    assert!(driver.frame_meta().find_by_widget_id("dialog.nav_delete_confirm").is_some(), "expected NavDeleteConfirm modal");

    // V8.5: `•` is reserved exclusively for dirty document indicator; list bullets must not use `•`.
    fn has_dirty_bullet_in_rect(shape: &egui::Shape, target: egui::Rect) -> bool {
        match shape {
            egui::Shape::Text(t) => target.contains(t.visual_bounding_rect().center()) && t.galley.text().trim_start().starts_with('•'),
            egui::Shape::Vec(v) => v.iter().any(|c| has_dirty_bullet_in_rect(c, target)),
            _ => false,
        }
    }
    let dlg_rect = driver.frame_meta().find_by_widget_id("dialog.nav_delete_confirm").ok_or("missing dialog")?.unclipped_rect;
    assert!(
        !driver.clipped_shapes().iter().any(|cs| has_dirty_bullet_in_rect(&cs.shape, dlg_rect)),
        "V8.5: NavDeleteConfirm must not reuse dirty-indicator `•` for list bullets"
    );

    driver.click_widget_id("nav.delete_confirm.cancel")?;
    assert!(driver.frame_meta().find_by_widget_id("dialog.nav_delete_confirm").is_none());
    assert!(driver.ctx().memory(|m| m.has_focus(opener_id)), "I3.2: Cancel must restore opener focus");
    Ok(())
}
