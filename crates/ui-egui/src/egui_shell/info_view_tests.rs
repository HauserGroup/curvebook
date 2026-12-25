use super::*;

#[test]
fn iso_date_shape_validation_accepts_valid_and_rejects_edges() {
    assert!(is_valid_iso_date("2026-11-20"));
    assert!(is_valid_iso_date("0001-01-01"));
    assert!(is_valid_iso_date("9999-12-31"));
    assert!(is_valid_iso_date("2026-01-31"));

    assert!(!is_valid_iso_date("+123-01-01"));
    assert!(!is_valid_iso_date("-123-01-01"));
    assert!(!is_valid_iso_date("0000-12-31"));
    assert!(!is_valid_iso_date("10000-01-01"));
    assert!(!is_valid_iso_date("2026-13-01"));
    assert!(!is_valid_iso_date("2026-00-01"));
    assert!(!is_valid_iso_date("2026-01-00"));
    assert!(!is_valid_iso_date("2026-01-32"));
    assert!(!is_valid_iso_date("2026-1-01"));
    assert!(!is_valid_iso_date("2026/01/01"));
    assert!(!is_valid_iso_date("2026-+1-01"));
    assert!(!is_valid_iso_date("2026-01-+1"));
    assert!(!is_valid_iso_date(""));
}

#[test]
fn next_unused_constant_name_avoids_case_insensitive_collisions() {
    let mut info = InfoSheet::new_preseeded("info-test", "Test").unwrap();
    info.constants.clear();
    assert_eq!(next_unused_constant_name(&info), "Constant 1");

    info.constants.push(InfoConstant::new("Constant 2", ConstantValue::Number(2.0), None).unwrap());
    info.constants.push(InfoConstant::new("Constant 3", ConstantValue::Number(3.0), None).unwrap());
    assert_eq!(next_unused_constant_name(&info), "Constant 1");

    info.constants.push(InfoConstant::new("constant 1", ConstantValue::Number(1.0), None).unwrap());
    assert_eq!(next_unused_constant_name(&info), "Constant 4");
}

#[test]
fn localized_number_draft_validation_accepts_comma_decimals_in_de_locale() {
    let de = LocalePreset::for_locale("de");
    assert!(validate_constant_draft(InfoConstantKind::Number, "1,5", &de));
    assert!(validate_constant_draft(InfoConstantKind::Number, "-1.234,5", &de));
    assert!(!validate_constant_draft(InfoConstantKind::Number, "abc", &de));
}

#[test]
fn format_localized_constant_value_delegates_numbers_to_locale_draft_formatter() {
    let us = LocalePreset::for_locale("en");
    let de = LocalePreset::for_locale("de");
    assert_eq!(format_localized_constant_value(&ConstantValue::Number(-0.0), &us), "0");
    assert_eq!(format_localized_constant_value(&ConstantValue::Number(1.25), &us), "1.25");
    assert_eq!(format_localized_constant_value(&ConstantValue::Number(1.25), &de), "1,25");
    assert_eq!(format_localized_constant_value(&ConstantValue::Text(String::from("PBS")), &de), "PBS");
    assert_eq!(format_localized_constant_value(&ConstantValue::Empty, &de), "");
}

#[test]
fn render_info_view_shares_arc_ref_index_and_attaches_row_widget_info() {
    let mut doc = ProjectDocument::new("Info View Test").unwrap();
    let mut info = InfoSheet::new_preseeded("info-1", "Protocol").unwrap();
    info.constants.clear();
    info.constants.push(InfoConstant::new("Temperature", ConstantValue::Number(37.5), Some(String::from("°C"))).unwrap());
    doc.info_sheets.push(info);
    doc.active_sheet_id = Some(SheetId::new("info-1"));
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tokens = Tokens::default();
    let mut state = InfoViewEguiState { selected_row: Some(0), ..Default::default() };
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::default();
    let raw = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 600.0))), ..Default::default() };

    let mut out1 = ctx.run_ui(raw(), |ui| {
        let _ = render_info_view(ui, &app, &mut state, &tokens, true, &mut meta, &mut intents);
    });
    out1.textures_delta.clear();

    let ptr1 = state.ref_index_cache.as_ref().map(|(_, _, arc)| Arc::as_ptr(arc)).expect("cache populated");
    let mut out2 = ctx.run_ui(raw(), |ui| {
        let _ = render_info_view(ui, &app, &mut state, &tokens, true, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
    });
    out2.textures_delta.clear();
    let ptr2 = state.ref_index_cache.as_ref().map(|(_, _, arc)| Arc::as_ptr(arc)).expect("cache reused");
    assert_eq!(ptr1, ptr2, "Arc<InfoSheetRefIndex> must be reused across repaints with unchanged mutation_seq");

    let update = out1.platform_output.accesskit_update.expect("accesskit update");
    let has_named_row = update.nodes.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::Button && node.label().is_some_and(|l| l.contains("Temperature") && l.contains("37.5"))
    });
    assert!(has_named_row, "Info View constant row must expose a descriptive Button label in AccessKit");
}

#[test]
fn cb_1867_edited_constant_flushes_on_row_switch_sheet_switch_and_command() {
    let mut doc = ProjectDocument::new("CB1867").unwrap();
    let mut info1 = InfoSheet::new_preseeded("info-1", "Protocol 1").unwrap();
    info1.constants.clear();
    info1.constants.push(InfoConstant::new("Dilution", ConstantValue::Number(10.0), Some(String::from("x"))).unwrap());
    info1.constants.push(InfoConstant::new("Buffer", ConstantValue::Text(String::from("PBS")), None).unwrap());
    let mut info2 = InfoSheet::new_preseeded("info-2", "Protocol 2").unwrap();
    info2.constants.clear();
    info2.constants.push(InfoConstant::new("Temp", ConstantValue::Number(25.0), None).unwrap());
    doc.info_sheets.push(info1);
    doc.info_sheets.push(info2);
    doc.active_sheet_id = Some(SheetId::new("info-1"));
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let preset = app.locale_preset.clone();

    // 1. Switching to another row via `begin_constant_edit` commits the previous edited constant.
    let mut state = InfoViewEguiState::default();
    let mut intents = PendingUiIntents::default();
    let c0 = app.document().info_sheet(&SheetId::new("info-1")).unwrap().constants[0].clone();
    let c1 = app.document().info_sheet(&SheetId::new("info-1")).unwrap().constants[1].clone();
    begin_constant_edit(app.document(), &mut state, &SheetId::new("info-1"), &c0, &preset, &mut intents);
    state.editing_value = String::from("20");
    begin_constant_edit(app.document(), &mut state, &SheetId::new("info-1"), &c1, &preset, &mut intents);
    assert!(intents.commit_if_settled(&mut app, false).is_ok(), "switching rows must emit valid info.setConstant");
    assert_eq!(app.document().info_sheet(&SheetId::new("info-1")).unwrap().get_constant("Dilution").unwrap().value, ConstantValue::Number(20.0));

    // 2. Switching to another InfoSheet via `sync_notes_draft_with_sheet` commits the edited constant.
    state.notes_draft = Some((SheetId::new("info-1"), String::new()));
    state.editing_value = String::from("TBS");
    let info2_snap = app.document().info_sheet(&SheetId::new("info-2")).unwrap().clone();
    sync_notes_draft_with_sheet(app.document(), &mut state, &info2_snap, &preset, &mut intents);
    intents.commit_if_settled(&mut app, false).expect("commit sheet switch");
    assert_eq!(
        app.document().info_sheet(&SheetId::new("info-1")).unwrap().get_constant("Buffer").unwrap().value,
        ConstantValue::Text(String::from("TBS"))
    );

    // 3. Running `sheet.select` to leave the InfoSheet flushes an open valid constant automatically.
    let doc_snap = app.document().clone();
    let c0_now = doc_snap.info_sheet(&SheetId::new("info-1")).unwrap().constants[0].clone();
    begin_constant_edit(&doc_snap, &mut app.egui_views.info_view, &SheetId::new("info-1"), &c0_now, &preset, &mut intents);
    app.egui_views.info_view.editing_value = String::from("50");
    app.execute_command("sheet.select", json!({ "sheet_id": "info-2" })).expect("select info-2");
    assert_eq!(app.document().info_sheet(&SheetId::new("info-1")).unwrap().get_constant("Dilution").unwrap().value, ConstantValue::Number(50.0));
    assert!(app.egui_views.info_view.editing_key.is_none());
}

fn app_with_dilution_editor_open() -> UiApp {
    let mut doc = ProjectDocument::new("Info constants").unwrap();
    let mut info = InfoSheet::new_preseeded("info-1", "Protocol").unwrap();
    info.constants.clear();
    info.constants.push(InfoConstant::new("Dilution", ConstantValue::Number(5.0), None).unwrap());
    let constant = info.constants[0].clone();
    doc.info_sheets.push(info);
    doc.active_sheet_id = Some(SheetId::new("info-1"));
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let doc = app.document().clone();
    let preset = app.locale_preset.clone();
    begin_constant_edit(&doc, &mut app.egui_views.info_view, &SheetId::new("info-1"), &constant, &preset, &mut PendingUiIntents::default());
    app
}

fn dilution(app: &UiApp) -> ConstantValue {
    app.document().info_sheet(&SheetId::new("info-1")).unwrap().get_constant("Dilution").unwrap().value.clone()
}

#[test]
fn untouched_constant_editor_never_overwrites_a_newer_value() {
    let mut app = app_with_dilution_editor_open();
    app.execute_command("info.setConstant", json!({ "sheet_id": "info-1", "name": "Dilution", "value": 10.0 })).expect("set constant");
    app.execute_command("sheet.rename", json!({ "sheet_id": "info-1", "title": "Renamed" })).expect("unrelated command");
    assert_eq!(dilution(&app), ConstantValue::Number(10.0));
}

#[test]
fn half_typed_constant_stays_open_when_another_command_runs() {
    let mut app = app_with_dilution_editor_open();
    app.egui_views.info_view.editing_value = String::from("1");
    app.execute_command("sheet.rename", json!({ "sheet_id": "info-1", "title": "Renamed" })).expect("unrelated command");
    assert!(app.egui_views.info_view.editing_key.is_some(), "the editor must stay open while the user is typing");
    assert_eq!(app.egui_views.info_view.editing_value, "1");
    app.egui_views.info_view.editing_value = String::from("15");
    app.execute_command("sheet.rename", json!({ "sheet_id": "info-1", "title": "Renamed again" })).expect("unrelated command");
    assert_eq!(dilution(&app), ConstantValue::Number(15.0));
}
