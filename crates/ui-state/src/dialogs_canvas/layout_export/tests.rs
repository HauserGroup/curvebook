use super::*;
use curvebook_doc::FigureStyleProfile;

#[test]
fn composer_preserves_style_profile_and_share_linked_grid_labels() {
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    spec.style_profile = FigureStyleProfile::UnifiedV1;
    spec.share_linked_grid_labels = false;
    let layout = LayoutSheet::new(SheetId::new("lay-1"), "Unified Layout", spec).expect("layout");

    let mut composer = PageLayoutComposerState::default();
    composer.sync_from_layout(&layout);
    let out = composer.to_layout_spec();
    assert_eq!(out.style_profile, FigureStyleProfile::UnifiedV1);
    assert!(!out.share_linked_grid_labels);
}

#[test]
fn cb_1866_export_dimensions_clamp_proportionally_and_surface_note() {
    let mut doc = curvebook_doc::ProjectDocument::new("Export Aspect").expect("doc");
    let col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 3).expect("col");
    let ds = curvebook_doc::DataSheet::new("d-1", "Data", curvebook_doc::TableArchetype::Column(col)).expect("ds");
    let mut gs = curvebook_doc::GraphSheet::new_uninitialized_for_data("g-1", &ds).expect("gs");
    // 6 in x 4 in canvas (432 pt x 288 pt, aspect 3:2) at 2400 DPI -> raw 14400 x 9600 px.
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(432.0, 288.0);
    let gid = gs.id.clone();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_graph_sheet(gs).expect("add gs");

    let mut st = ExportFigureState { dpi: 2400, ..ExportFigureState::default() };
    st.seed_from_sheet(&doc, &gid);
    assert_eq!(st.width_px, 9600);
    assert_eq!(st.height_px, 6400, "aspect ratio 3:2 must be preserved when clamping at 9600 px");
    assert!(st.dimension_clamp_note.is_some());

    // Dropping DPI to 300 clears the clamp note and restores exact 1800 x 1200 px.
    st.dpi = 300;
    st.seed_from_sheet(&doc, &gid);
    assert_eq!((st.width_px, st.height_px), (1800, 1200));
    assert!(st.dimension_clamp_note.is_none());

    // Setting locked height above limit scales both sides proportionally.
    st.set_height_preserving_aspect(8000, 1.5);
    assert_eq!(st.width_px, 9600);
    assert_eq!(st.height_px, 6400);
    assert!(st.dimension_clamp_note.is_some());
}

/// Two overlapping panels, a callout, and every layout feature the Page Layout dialog has no control for.
fn feature_rich_layout_session() -> (curvebook_engine::Session, SheetId) {
    let mut doc = curvebook_doc::ProjectDocument::new("Layout dialog").expect("doc");
    for n in 1..=2 {
        let col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 3).expect("col");
        let ds = curvebook_doc::DataSheet::new(format!("d-{n}"), "Data", curvebook_doc::TableArchetype::Column(col)).expect("ds");
        let gs = curvebook_doc::GraphSheet::new_uninitialized_for_data(format!("g-{n}"), &ds).expect("gs");
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_graph_sheet(gs).expect("add gs");
    }
    let graph = |id: &str, gid: &str, x: f64, y: f64| LayoutItem::LiveGraph {
        id: id.to_owned(),
        graph_sheet_id: SheetId::new(gid),
        bounds_pt: RectPt::new(x, y, 150.0, 100.0),
        scale_percent: 80.0,
        badge_override: None,
    };
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    (spec.width, spec.height, spec.unit) = (400.0, 300.0, PhysicalUnit::Points);
    spec.grid_template = None;
    spec.background_fill = None;
    // `second` is offset by a few points, which `layout.alignOrigins` would snap.
    spec.items = vec![
        graph("first", "g-1", 200.0, 20.0),
        graph("second", "g-2", 20.0, 27.0),
        LayoutItem::TextCallout {
            id: String::from("note"),
            markdown: String::from("Note"),
            bounds_pt: RectPt::new(20.0, 200.0, 120.0, 30.0),
            font_size_pt: 9.0,
        },
    ];
    spec.shared_legend.enabled = true;
    spec.protrusion_grid.enabled = true;
    spec.protrusion_grid.tight_fit = true;
    spec.protrusion_grid.placements = vec![
        curvebook_doc::GridPanelPlacement::new("first", 0, 1),
        curvebook_doc::GridPanelPlacement::new("second", 0, 0),
        curvebook_doc::GridPanelPlacement::new("note", 1, 0),
    ];
    spec.row_labels = vec![String::from("Row A")];
    spec.col_labels = vec![String::from("Left"), String::from("Right")];
    spec.keep_own_axis_label_panel_ids = vec![String::from("second")];
    let id = SheetId::new("lay-1");
    doc.add_layout_sheet(LayoutSheet::new(id.clone(), "Layout", spec).expect("layout")).expect("add layout");
    (curvebook_engine::Session::from_document(doc), id)
}

fn stored_spec(session: &curvebook_engine::Session, id: &SheetId) -> LayoutSpec {
    session.document().layout_sheet(id).expect("layout").spec.clone()
}

/// Open the dialog on `id`, apply `edit`, and confirm as one undoable step.
fn confirm_after(session: &mut curvebook_engine::Session, id: &SheetId, edit: impl FnOnce(&mut PageLayoutComposerState)) -> LayoutSpec {
    let mut composer = PageLayoutComposerState::default();
    composer.sync_from_layout(session.document().layout_sheet(id).expect("layout"));
    edit(&mut composer);
    session
        .execute_atomic_group(|s| {
            for intent in composer.commit_intents() {
                s.execute(&intent.command_id, intent.params)?;
            }
            Ok::<_, curvebook_engine::EngineError>(())
        })
        .expect("commit");
    composer.to_layout_spec()
}

#[test]
fn confirming_the_page_layout_dialog_without_an_edit_changes_nothing() {
    let (mut session, id) = feature_rich_layout_session();
    let before = stored_spec(&session, &id);
    let draft = confirm_after(&mut session, &id, |_| {});
    assert_eq!(draft, before);
    assert_eq!(stored_spec(&session, &id), before);
    assert_eq!(session.undo_depth(), 0, "an unedited confirm must not add an undo step");
}

#[test]
fn page_layout_dialog_changes_only_the_edited_setting_and_undo_restores_it() {
    let (mut session, id) = feature_rich_layout_session();
    let before = stored_spec(&session, &id);
    confirm_after(&mut session, &id, |c| c.panel_badges = PanelBadgeStyle::LowerCaseLetters);
    assert_eq!(stored_spec(&session, &id), LayoutSpec { panel_badges: PanelBadgeStyle::LowerCaseLetters, ..before.clone() });
    session.execute("edit.undo", json!({})).expect("undo");
    assert_eq!(stored_spec(&session, &id), before);

    let draft = confirm_after(&mut session, &id, |c| {
        c.apply_preset(JournalWidthPreset::A4Portrait);
        c.rows = 2;
    });
    let after = stored_spec(&session, &id);
    assert_eq!((after.width, after.height, after.unit, after.orientation), (210.0, 297.0, PhysicalUnit::Millimeters, PageOrientation::Portrait));
    assert_eq!(after.grid_template, Some((2, 2)));
    assert_eq!((&after.shared_legend, &after.protrusion_grid), (&before.shared_legend, &before.protrusion_grid));
    assert_eq!((&after.row_labels, &after.col_labels), (&before.row_labels, &before.col_labels));
    assert_eq!(after.keep_own_axis_label_panel_ids, before.keep_own_axis_label_panel_ids);
    assert_eq!(draft.page_size_pt(), after.page_size_pt());
    session.execute("edit.undo", json!({})).expect("undo");
    assert_eq!(stored_spec(&session, &id), before);
}

#[test]
fn arranging_a_custom_page_fills_it_and_keeps_panel_identity() {
    let (mut session, id) = feature_rich_layout_session();
    let draft = confirm_after(&mut session, &id, |c| c.arrange_grid(&[SheetId::new("g-1"), SheetId::new("g-2")], 24.0, 12.0));
    let after = stored_spec(&session, &id);
    assert_eq!(after, draft);
    let bounds = |item_id: &str| after.items.iter().find(|i| i.id() == item_id).map(LayoutItem::bounds_pt);
    // (400 - 2 * 24 - 12) / 2 = 170 wide, 300 - 2 * 24 = 252 high.
    assert_eq!(bounds("first"), Some(RectPt::new(24.0, 24.0, 170.0, 252.0)));
    assert_eq!(bounds("second"), Some(RectPt::new(206.0, 24.0, 170.0, 252.0)));
    assert_eq!(after.grid_template, Some((1, 2)));
    assert_eq!(after.keep_own_axis_label_panel_ids, [String::from("second")]);
    // Old cells would override the new arrangement; the callout was not arranged and keeps its cell.
    assert_eq!(after.protrusion_grid.placements, [curvebook_doc::GridPanelPlacement::new("note", 1, 0)]);
    assert!(after.protrusion_grid.enabled && after.shared_legend.enabled);
}

#[test]
fn raising_then_lowering_dpi_restores_the_physical_export_size() {
    let mut st = ExportFigureState { unit: String::from("in"), width_px: 1800, height_px: 1200, dpi: 300, ..ExportFigureState::default() };
    st.set_dpi_rescaling_physical(2400, 1.5);
    assert_eq!((st.width_px, st.height_px), (9600, 6400));
    assert!(st.dimension_clamp_note.is_some());
    st.set_dpi_rescaling_physical(300, 1.5);
    assert_eq!((st.width_px, st.height_px, st.dimension_clamp_note.as_deref()), (1800, 1200, None));

    // A size typed after clamping replaces the remembered one.
    st.set_dpi_rescaling_physical(2400, 1.5);
    st.set_width_f64_preserving_aspect(3.0 * 2400.0, 1.5);
    st.set_dpi_rescaling_physical(300, 1.5);
    assert_eq!((st.width_px, st.height_px), (900, 600));

    // In pixels the pixel count is the chosen size, so later unit changes start from it.
    st.set_width_f64_preserving_aspect(14_400.0, 1.5);
    st.unit = String::from("px");
    st.set_dpi_rescaling_physical(600, 1.5);
    assert_eq!((st.width_px, st.height_px), (9600, 6400));
    st.unit = String::from("in");
    st.set_dpi_rescaling_physical(300, 1.5);
    assert_eq!((st.width_px, st.height_px), (4800, 3200));
}

#[test]
fn export_dimensions_stay_within_the_renderer_pixel_budget() {
    let budget = curvebook_render::MAX_RASTER_PIXELS;
    let mut st = ExportFigureState::default();
    st.set_width_f64_preserving_aspect(9000.0, 1.0);
    assert_eq!((st.width_px, st.height_px), (8192, 8192));
    assert!(st.dimension_clamp_note.as_deref().is_some_and(|n| n.contains("8192 x 8192")));

    st.lock_aspect_ratio = false;
    st.set_width_f64_preserving_aspect(9600.0, 1.0);
    assert!(u64::from(st.width_px) * u64::from(st.height_px) <= budget, "{} x {}", st.width_px, st.height_px);
    assert!(st.dimension_clamp_note.is_some());

    let mut exact = ExportFigureState::default();
    exact.set_width_f64_preserving_aspect(8192.0, 1.0);
    assert_eq!((exact.width_px, exact.height_px, exact.dimension_clamp_note.as_deref()), (8192, 8192, None));
}

#[test]
fn equalize_scaling_names_panels_by_their_printed_letters() {
    let (session, id) = feature_rich_layout_session();
    let layout = session.document().layout_sheet(&id).expect("layout");
    let mut dialog = crate::dialogs_canvas::EqualizeScalingDialogState::default();
    dialog.open_for_layout(session.document(), layout);
    let letters: Vec<(&str, &str)> =
        dialog.available_panels.iter().map(|(pid, label)| (pid.as_str(), label.split(':').next().unwrap_or_default())).collect();
    // `second` is drawn to the left of `first`, so the page prints A on it.
    assert_eq!(letters, [("first", "B"), ("second", "A")]);
}

#[test]
fn export_pptx_and_docx_seed_for_doc_reset_draft_options() {
    let (session, _) = feature_rich_layout_session();
    let doc = session.document();

    let mut pptx = ExportPptxState {
        slide_size: PptxSlideSizeChoice::Standard4x3,
        include_titles: false,
        vector_mode: OoxmlVectorMode::Png,
        ..ExportPptxState::default()
    };
    pptx.seed_for_doc(doc, &[]);
    assert_eq!(pptx.slide_size, PptxSlideSizeChoice::Widescreen16x9);
    assert!(pptx.include_titles);
    assert_eq!(pptx.vector_mode, OoxmlVectorMode::Svg);

    let mut docx = ExportDocxState { vector_mode: OoxmlVectorMode::Emf, ..ExportDocxState::default() };
    docx.seed_for_doc(doc);
    assert_eq!(docx.vector_mode, OoxmlVectorMode::Svg);
}
