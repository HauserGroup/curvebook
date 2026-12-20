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
