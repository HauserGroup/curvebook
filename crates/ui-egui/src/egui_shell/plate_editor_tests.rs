use super::*;

#[test]
fn plate_grid_controls_expose_accessible_button_labels_and_selection_state() {
    let app = UiApp::new();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tokens = Tokens::default();
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::default();
    let mut state = PlateReshapeDraft { sel_anchor: Some((0, 0)), sel_focus: Some((0, 0)), ..Default::default() };
    let mut roles = vec![PlateWellRole::Blank; PlateGeometry::Wells96.well_count()];
    roles[0] = PlateWellRole::PositiveControl;

    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        let mut rcx = super::super::ShellRenderCtx::new(&app, &tokens, &mut meta, &mut intents, crate::inspect::ZLayer::ModalDialog);
        render_plate_interactive_grid_section(ui, &mut rcx, PlateGeometry::Wells96, Some((0, 0, 0, 0)), &roles, &mut state, 860.0);
    });
    out.textures_delta.clear();

    let update = out.platform_output.accesskit_update.expect("accesskit update");
    let button_labels: Vec<&str> =
        update.nodes.iter().filter(|(_, node)| node.role() == egui::accesskit::Role::Button).filter_map(|(_, node)| node.label()).collect();

    assert!(button_labels.iter().any(|l| l.contains("Select plate column 01")), "column header must be named in AccessKit: {button_labels:?}");
    assert!(button_labels.iter().any(|l| l.contains("Select plate row A")), "row header must be named in AccessKit: {button_labels:?}");
    assert!(button_labels.iter().any(|l| l.contains("A01: Positive Control")), "plate well A01 must be named in AccessKit: {button_labels:?}");
    let nameless_buttons = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == egui::accesskit::Role::Button && node.label().is_none_or(|l| l.trim().is_empty()))
        .count();
    assert_eq!(nameless_buttons, 0, "plate grid must emit zero nameless interactive buttons");
}

#[test]
fn treatment_groups_never_share_the_positive_control_colour() {
    let mut used = std::collections::BTreeSet::new();
    for i in 0..500 {
        used.insert(group_color_index(&format!("Compound {i}")));
    }
    assert!(!used.contains(&POSITIVE_CONTROL_COLOR_INDEX));
    assert!(!used.contains(&0), "black is reserved for text");
    assert_eq!(used.len(), OKABE_ITO_SERIES_PALETTE.len() - 2, "every other palette slot stays in use: {used:?}");
}
