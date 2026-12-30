//! Unit tests for `graph_modals` covering AUD-10/AUD-13 `pub(super)` contracts.

use curvebook_chart::{Path2D, PathCmd, PointPt};
use curvebook_doc::{
    Cell, ColorChannelMapping, CropInsetsPt, DataSheet, GraphSheet, JournalWidthPreset, LayoutItem, PageOrientation, PhysicalUnit, ProjectDocument,
    RectPt, SheetId, SubcolumnMode, TableArchetype, VariableRole, XyTable,
};
use curvebook_engine::Session;
use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect};

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, BubblePlotInspectorState, FormatImageDialogState, PageLayoutComposerState, VariableCandidate};
use crate::egui_shell::unit_spinners::ScrubUnitKind;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::i18n::LocalePreset;

use super::bubble_plot::cycle_bubble_color_column;
use super::canvas_modals::{
    apply_format_image_height, apply_format_image_width, apply_format_image_x, apply_format_image_y, clamp_image_crop_to_bounds,
    format_drag_value_localized, format_image_unit_suffix, parse_drag_value_localized, signed_points_to_unit, signed_unit_to_points,
};
use super::change_graph_type::{flatten_path_subpaths, get_or_compile_preview, triangulate_polygon_ear_clip};
use super::helpers::convert_committed_length_to_pt;
use super::page_layout::next_unique_callout_id;
use super::{GraphModalEguiState, GraphTypeFamily, evaluate_graph_modal_button, render_graph_modal, reset_graph_modal_on_close};

fn build_xy_app() -> (UiApp, SheetId, SheetId) {
    let mut doc = ProjectDocument::new("test").expect("doc");
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4).expect("xy");
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(((r + 1) * 2) as f64);
        xy.data_sets[1].cells[r][0] = Cell::number(((r + 1) * 3) as f64);
    }
    let (ds_id, g_id) = (SheetId::new("ds-xy"), SheetId::new("g-xy"));
    let ds = DataSheet::new(ds_id.clone(), "XY", TableArchetype::Xy(xy)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(g_id.clone(), &ds).expect("gs");
    gs.initialized = true;
    doc.add_data_sheet(ds).expect("ds");
    doc.add_graph_sheet(gs).expect("gs");
    doc.active_sheet_id = Some(g_id.clone());
    (UiApp::from_session(Session::from_document(doc)), ds_id, g_id)
}

fn run_frame(ctx: &Context, app: &UiApp, state: &mut GraphModalEguiState, events: Vec<Event>) -> (FrameInspectMeta, PendingUiIntents) {
    let (mut meta, mut intents) = (FrameInspectMeta::default(), PendingUiIntents::default());
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 720.0))), events, ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        meta.begin_pass(ui.ctx());
        let _ = render_graph_modal(ui.ctx(), app, state, &tokens, &mut meta, &mut intents);
    });
    out.textures_delta.clear();
    (meta, intents)
}

#[test]
fn aud_10_pure_math_locale_image_and_geometry_invariants() {
    assert!((convert_committed_length_to_pt(8.0, ScrubUnitKind::Points, 1.0, 24.0) - 8.0).abs() < 1e-9);
    assert!((convert_committed_length_to_pt(10.0, ScrubUnitKind::Millimeters, 1.0, 100.0) - 10.0 * (72.0 / 25.4)).abs() < 1e-6);

    let mut fi = FormatImageDialogState {
        pixel_size: None,
        bounds_pt: RectPt::new(0.0, 0.0, 200.0, 100.0),
        lock_aspect_ratio: true,
        crop: CropInsetsPt { left_pt: 60.0, right_pt: 60.0, top_pt: 40.0, bottom_pt: 40.0 },
        ..Default::default()
    };
    apply_format_image_width(&mut fi, 300.0);
    assert!((fi.bounds_pt.width - 300.0).abs() < 1e-6 && (fi.bounds_pt.height - 150.0).abs() < 1e-6);
    apply_format_image_width(&mut fi, 100.0);
    assert!(fi.crop.left_pt + fi.crop.right_pt <= fi.bounds_pt.width - 2.0 + 1e-9);
    assert!(fi.crop.top_pt + fi.crop.bottom_pt <= fi.bounds_pt.height - 2.0 + 1e-9);
    apply_format_image_height(&mut fi, 100.0);
    assert!((fi.bounds_pt.width - 200.0).abs() < 1e-6);
    let mut bad_crop = CropInsetsPt { left_pt: 80.0, right_pt: 40.0, top_pt: 0.0, bottom_pt: 0.0 };
    clamp_image_crop_to_bounds(&mut bad_crop, 62.0, 62.0);
    assert!((bad_crop.left_pt - 40.0).abs() < 1e-6 && (bad_crop.right_pt - 20.0).abs() < 1e-6);

    for loc in ["de", "es", "fr", "pt-BR", "it", "nl", "pl", "ru", "tr", "da"] {
        let p = LocalePreset::for_locale(loc);
        assert!(p.decimal_separator == ',' && format_drag_value_localized(7.5, &p) == "7,5");
        assert_eq!(parse_drag_value_localized("7,5 pt", " pt", &p), Some(7.5));
        assert_eq!(parse_drag_value_localized("125,25%", "%", &p), Some(125.25));
    }
    let en = LocalePreset::for_locale("en");
    assert!(format_drag_value_localized(7.5, &en) == "7.5" && parse_drag_value_localized("7.5 pt", " pt", &en) == Some(7.5));
}

#[test]
fn aud_10_53_54_layout_preview_triangulation_and_bubble_invariants() {
    let callout =
        LayoutItem::TextCallout { id: "callout-2".into(), markdown: "x".into(), bounds_pt: RectPt::new(0.0, 0.0, 50.0, 20.0), font_size_pt: 10.0 };
    assert_eq!(next_unique_callout_id(&[callout]), "callout-3");
    let mut pl = PageLayoutComposerState {
        preset: JournalWidthPreset::A4Portrait,
        orientation: PageOrientation::Landscape,
        rows: 1,
        cols: 2,
        ..Default::default()
    };
    let land = pl.to_layout_spec().page_size_pt();
    assert!(land.width > land.height);
    pl.arrange_grid(&[SheetId::new("g-1"), SheetId::new("g-2")], 24.0, 12.0);
    assert!(matches!(&pl.items[1], LayoutItem::LiveGraph { bounds_pt, .. } if bounds_pt.x + bounds_pt.width > 650.0));

    let mut st = GraphModalEguiState {
        page_callout_draft: "n".into(),
        graph_type_family: GraphTypeFamily::Xy,
        graph_type_show_all: true,
        ..Default::default()
    };
    reset_graph_modal_on_close(&mut st);
    assert!(st.page_callout_draft.is_empty() && st.graph_type_family == GraphTypeFamily::Recommended && !st.graph_type_show_all);

    let (mut app, _, g_id) = build_xy_app();
    let doc = app.document().clone();
    app.canvas_dialogs.change_graph_type.open_for_graph(doc.graph_sheet(&g_id).expect("gs"), &doc);
    let mut cgt = app.canvas_dialogs.change_graph_type.clone();
    assert!(matches!(get_or_compile_preview(&mut st, &app, &cgt), (Some(_), true)));
    assert!(matches!(get_or_compile_preview(&mut st, &app, &cgt), (Some(_), false)));
    cgt.selected_option_id = "xy.scatter_line".into();
    assert!(get_or_compile_preview(&mut st, &app, &cgt).1);

    let path = Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(0.0, 0.0)),
            PathCmd::QuadTo { control: PointPt::new(5.0, 10.0), to: PointPt::new(10.0, 0.0) },
            PathCmd::CubicTo { c1: PointPt::new(12.0, 8.0), c2: PointPt::new(18.0, 8.0), to: PointPt::new(20.0, 0.0) },
        ],
    };
    let sub = flatten_path_subpaths(&path, |p| Pos2::new(p.x as f32, p.y as f32));
    assert!(sub.len() == 1 && sub[0].0.len() >= 19);

    let concave =
        [(0.0, 0.0), (10.0, 0.0), (10.0, 3.0), (4.0, 3.0), (4.0, 7.0), (10.0, 7.0), (10.0, 10.0), (0.0, 10.0)].map(|(x, y)| Pos2::new(x, y)).to_vec();
    let (verts, tris) = triangulate_polygon_ear_clip(&concave);
    assert_eq!(tris.len(), 6);
    for [a, b, c] in tris {
        let cx = (verts[a as usize].x + verts[b as usize].x + verts[c as usize].x) / 3.0;
        let cy = (verts[a as usize].y + verts[b as usize].y + verts[c as usize].y) / 3.0;
        assert!(!(cx > 4.05 && cx < 9.95 && cy > 3.05 && cy < 6.95));
    }

    let mut bp = BubblePlotInspectorState::default();
    assert!(!cycle_bubble_color_column(&mut bp));
    bp.available_columns = [(0, "Dose", VariableRole::Continuous), (1, "Group", VariableRole::Categorical)]
        .into_iter()
        .map(|(col_index, t, role)| VariableCandidate { col_index, title: t.into(), role, role_inferred: false, selected: true, is_response: false })
        .collect();
    assert!(cycle_bubble_color_column(&mut bp) && matches!(bp.color_channel, ColorChannelMapping::Continuous { column: 0, .. }));
    assert!(cycle_bubble_color_column(&mut bp) && matches!(bp.color_channel, ColorChannelMapping::Categorical { column: 1, .. }));
}

#[test]
fn aud_10_30_32_33_34_frame_render_footer_and_escape_invariants() {
    let (mut app, _, g_id) = build_xy_app();
    let doc = app.document().clone();
    let gs = doc.graph_sheet(&g_id).expect("gs").clone();
    let ctx = Context::default();

    app.canvas_dialogs.insert_model_equation.result_sheet_id = None;
    app.canvas_dialogs.active_dialog = ActiveDialog::InsertModelEquation { graph_sheet_id: g_id.clone() };
    assert!(!evaluate_graph_modal_button(&app, &GraphModalEguiState::default(), "ok").0);

    app.canvas_dialogs.change_graph_type.open_for_graph(&gs, &doc);
    app.canvas_dialogs.active_dialog = ActiveDialog::ChangeGraphType { graph_sheet_id: g_id.clone() };
    let mut cgt_st = GraphModalEguiState::default();
    let _ = run_frame(&ctx, &app, &mut cgt_st, Vec::new());
    let (cgt_meta, _) = run_frame(&ctx, &app, &mut cgt_st, Vec::new());
    assert!(cgt_meta.find_by_widget_id("modal.apply").is_some() && cgt_meta.find_by_widget_id("graph_type.apply").is_none());

    let esc = || vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
    let mut st = GraphModalEguiState::default();
    assert!(
        run_frame(&ctx, &app, &mut st, esc()).1.intents().iter().any(|i| matches!(i, UiIntent::DialogButtonAction { action } if action == "cancel"))
    );

    st.eq_font_spinner.editing = true;
    st.eq_font_spinner.draft_text = "36".into();
    st.pts_size_spinner.dragging = true;
    reset_graph_modal_on_close(&mut st);
    assert!(!st.any_spinner_editing() && st.eq_font_spinner.draft_text.is_empty() && !st.pts_size_spinner.dragging);
}

fn assert_signed_unit_conversion_roundtrips() {
    for (unit, expected_pos, expected_neg) in [
        (PhysicalUnit::Points, 72.0_f64, -72.0_f64),
        (PhysicalUnit::Millimeters, 25.4, -25.4),
        (PhysicalUnit::Centimeters, 2.54, -2.54),
        (PhysicalUnit::Inches, 1.0, -1.0),
    ] {
        assert!((signed_points_to_unit(72.0, unit) - expected_pos).abs() < 1e-12, "{unit:?}");
        assert!((signed_points_to_unit(-72.0, unit) - expected_neg).abs() < 1e-12, "{unit:?}");
        assert!((signed_unit_to_points(expected_pos, unit) - 72.0).abs() < 1e-12, "{unit:?}");
        assert!((signed_unit_to_points(expected_neg, unit) - -72.0).abs() < 1e-12, "{unit:?}");
        for pt in [-4800.0, -144.25, -18.5, 0.0, 36.75, 1234.5] {
            let back = signed_unit_to_points(signed_points_to_unit(pt, unit), unit);
            assert!((back - pt).abs() < 1e-9, "round-trip failed for {pt} pt in {unit:?}: got {back}");
        }
        assert_eq!(signed_points_to_unit(f64::NAN, unit), 0.0);
        assert_eq!(signed_points_to_unit(f64::INFINITY, unit), 0.0);
        assert_eq!(signed_unit_to_points(f64::NEG_INFINITY, unit), 0.0);
        assert_eq!(signed_points_to_unit(-0.0, unit), 0.0);
    }
}

fn assert_localized_unit_drag_parsing() {
    for loc in ["de", "es", "fr", "pt-BR", "it", "nl", "pl", "ru", "tr", "da"] {
        let p = LocalePreset::for_locale(loc);
        assert_eq!(format_drag_value_localized(-25.4, &p), "-25,4");
        assert_eq!(format_drag_value_localized(-1.25, &p), "-1,25");
        for (unit, raw, expected) in [
            (PhysicalUnit::Points, "-72,5 pt", -72.5),
            (PhysicalUnit::Millimeters, "-25,4 mm", -25.4),
            (PhysicalUnit::Centimeters, "-2,54 cm", -2.54),
            (PhysicalUnit::Inches, "-1,25 in", -1.25),
        ] {
            assert_eq!(parse_drag_value_localized(raw, format_image_unit_suffix(unit), &p), Some(expected), "{loc} {raw}");
        }
    }
    let en = LocalePreset::for_locale("en");
    assert_eq!(parse_drag_value_localized("-25.4 mm", format_image_unit_suffix(PhysicalUnit::Millimeters), &en), Some(-25.4));
    assert_eq!(parse_drag_value_localized("-1.5 in", format_image_unit_suffix(PhysicalUnit::Inches), &en), Some(-1.5));
}

#[test]
fn r10_31_format_image_signed_units_locale_and_crop_invariants() {
    let def = FormatImageDialogState::default();
    assert_eq!(def.display_unit, PhysicalUnit::Points);
    let mut legacy_json = serde_json::to_value(&def).expect("serialize");
    legacy_json.as_object_mut().expect("obj").remove("display_unit");
    let decoded: FormatImageDialogState = serde_json::from_value(legacy_json).expect("deserialize legacy");
    assert_eq!(decoded.display_unit, PhysicalUnit::Points);

    assert_signed_unit_conversion_roundtrips();
    assert_localized_unit_drag_parsing();

    let mut fi = FormatImageDialogState {
        sheet_id: Some(SheetId::new("g-1")),
        target_index: 0,
        is_layout: false,
        pixel_size: Some((40, 20)),
        bounds_pt: RectPt::new(24.0, 24.0, 200.0, 100.0),
        display_unit: PhysicalUnit::Inches,
        lock_aspect_ratio: true,
        crop: CropInsetsPt { left_pt: 50.0, right_pt: 50.0, top_pt: 25.0, bottom_pt: 25.0 },
        ..Default::default()
    };
    apply_format_image_x(&mut fi, signed_unit_to_points(-1.0, PhysicalUnit::Inches));
    apply_format_image_y(&mut fi, signed_unit_to_points(-0.5, PhysicalUnit::Inches));
    assert!((fi.bounds_pt.x - -72.0).abs() < 1e-9 && (fi.bounds_pt.y - -36.0).abs() < 1e-9);
    apply_format_image_x(&mut fi, -9999.0);
    assert!((fi.bounds_pt.x - -5000.0).abs() < 1e-9);
    apply_format_image_x(&mut fi, f64::NAN);
    assert!((fi.bounds_pt.x - -5000.0).abs() < 1e-9);
    apply_format_image_x(&mut fi, -72.0);

    apply_format_image_width(&mut fi, signed_unit_to_points(1.0, PhysicalUnit::Inches));
    assert!((fi.bounds_pt.width - 72.0).abs() < 1e-9 && (fi.bounds_pt.height - 36.0).abs() < 1e-9);
    assert!(fi.crop.left_pt + fi.crop.right_pt <= fi.bounds_pt.width - 2.0 + 1e-9);
    assert!(fi.crop.top_pt + fi.crop.bottom_pt <= fi.bounds_pt.height - 2.0 + 1e-9);

    let intent = fi.commit_intent().expect("commit intent");
    assert_eq!(intent.command_id, "graph.updateImage");
    let rect = intent.params["bounds_pt"].as_array().expect("bounds_pt array");
    let expected = [-72.0_f64, -36.0, 72.0, 36.0];
    for (idx, exp) in expected.iter().enumerate() {
        assert!((rect[idx].as_f64().expect("coord") - exp).abs() < 1e-9);
    }
}

#[test]
fn large_polygon_ear_clip_caps_vertices_and_preview_caches_triangulated_meshes() {
    use super::change_graph_type::{MAX_EAR_CLIP_VERTICES, get_or_compile_preview, paint_cached_preview_scene, triangulate_polygon_ear_clip};

    // 2,000-vertex concave polygon must be decimated <= MAX_EAR_CLIP_VERTICES (512) so triangulation stays bounded.
    let n = 2000usize;
    let pts: Vec<Pos2> = (0..n)
        .map(|i| {
            let angle = (i as f32) * std::f32::consts::TAU / (n as f32);
            let r = if i % 2 == 0 { 100.0 } else { 70.0 };
            Pos2::new(r * angle.cos(), r * angle.sin())
        })
        .collect();
    let (verts, tris) = triangulate_polygon_ear_clip(&pts);
    assert!(verts.len() <= MAX_EAR_CLIP_VERTICES, "triangulator must cap vertices at {MAX_EAR_CLIP_VERTICES}, got {}", verts.len());
    assert!(!tris.is_empty());

    // Live Change Graph Type preview caches triangulated meshes across repeated frames / shifted paper origin.
    let (mut app, _, g_id) = build_xy_app();
    let doc = app.document().clone();
    let gs = doc.graph_sheet(&g_id).expect("gs").clone();
    app.canvas_dialogs.change_graph_type.open_for_graph(&gs, &doc);
    let mut state = GraphModalEguiState::default();
    let (_, rebuilt) = get_or_compile_preview(&mut state, &app, &app.canvas_dialogs.change_graph_type);
    assert!(rebuilt);
    assert_eq!(state.mesh_rebuild_count, 0);

    let ctx = Context::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let p = ui.painter();
        paint_cached_preview_scene(p, &mut state, Rect::from_min_size(Pos2::new(10.0, 10.0), egui::Vec2::new(220.0, 84.0)));
        paint_cached_preview_scene(p, &mut state, Rect::from_min_size(Pos2::new(30.0, 50.0), egui::Vec2::new(220.0, 84.0)));
        paint_cached_preview_scene(p, &mut state, Rect::from_min_size(Pos2::new(10.0, 10.0), egui::Vec2::new(220.0, 84.0)));
    });
    out.textures_delta.clear();
    assert_eq!(state.mesh_rebuild_count, 1, "triangulated preview mesh must build once per compiled preview + paper size");
}

#[test]
fn cb_1920_typing_image_width_defers_commit_until_blur_and_preserves_crop() {
    use super::render_graph_modal;
    use crate::dialogs_canvas::{ActiveDialog, FormatImageDialogState};
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
    use curvebook_doc::{CropInsetsPt, RectPt};

    let (mut app, _, g_id) = build_xy_app();
    app.canvas_dialogs.active_dialog = ActiveDialog::FormatImage { sheet_id: g_id.clone(), target_index: 0, is_layout: false };
    app.canvas_dialogs.format_image = FormatImageDialogState {
        sheet_id: Some(g_id),
        target_index: 0,
        is_layout: false,
        asset_id: String::from("img-1"),
        bounds_pt: RectPt::new(10.0, 10.0, 200.0, 120.0),
        crop: CropInsetsPt { left_pt: 40.0, right_pt: 40.0, top_pt: 0.0, bottom_pt: 0.0 },
        lock_aspect_ratio: false,
        ..FormatImageDialogState::default()
    };

    let ctx = Context::default();
    let tokens = Tokens::default();
    let mut state = GraphModalEguiState::default();
    let run_frame = |app: &mut crate::UiApp, state: &mut GraphModalEguiState, events: Vec<egui::Event>| {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 820.0))), events, ..Default::default() };
        let (mut meta, mut intents) = (FrameInspectMeta::default(), PendingUiIntents::default());
        let mut out = ctx.run_ui(raw, |ui| {
            render_graph_modal(ui.ctx(), app, state, &tokens, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
        for intent in intents.intents() {
            if let UiIntent::UpdateFormatImageState(next) = intent {
                app.canvas_dialogs.format_image = (**next).clone();
            }
        }
        meta
    };

    let _ = run_frame(&mut app, &mut state, Vec::new());
    let meta = run_frame(&mut app, &mut state, Vec::new());
    let w_rect = meta.find_by_widget_id("format_image.width_pt").expect("width_pt").clipped_rect;
    let w_pos = w_rect.center();
    let click = |pos: Pos2, pressed: bool| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };

    // Focus width input, select all, and type "2" -> "25" -> "250" on separate frames.
    let _ = run_frame(&mut app, &mut state, vec![egui::Event::PointerMoved(w_pos), click(w_pos, true)]);
    let _ = run_frame(&mut app, &mut state, vec![click(w_pos, false)]);
    let _ = run_frame(
        &mut app,
        &mut state,
        vec![
            egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND },
            egui::Event::Text(String::from("2")),
        ],
    );
    assert!((app.canvas_dialogs.format_image.bounds_pt.width - 200.0).abs() < 1e-9, "intermediate '2' must not commit width early");
    assert!((app.canvas_dialogs.format_image.crop.left_pt - 40.0).abs() < 1e-9, "intermediate '2' must not shrink 40 pt crop");

    let _ = run_frame(&mut app, &mut state, vec![egui::Event::Text(String::from("5"))]);
    assert!((app.canvas_dialogs.format_image.crop.left_pt - 40.0).abs() < 1e-9);
    let _ = run_frame(&mut app, &mut state, vec![egui::Event::Text(String::from("0"))]);
    assert!((app.canvas_dialogs.format_image.crop.left_pt - 40.0).abs() < 1e-9);

    // Click outside the input to blur -> commits 250 pt while keeping the 40 pt crop intact.
    let outside = Pos2::new(w_rect.left() - 24.0, w_rect.top() - 24.0);
    let _ = run_frame(&mut app, &mut state, vec![egui::Event::PointerMoved(outside), click(outside, true)]);
    let _ = run_frame(&mut app, &mut state, vec![click(outside, false)]);
    assert!(
        (app.canvas_dialogs.format_image.bounds_pt.width - 250.0).abs() < 1e-9,
        "blur must commit typed width 250 pt, got {}",
        app.canvas_dialogs.format_image.bounds_pt.width
    );
    assert!(
        (app.canvas_dialogs.format_image.crop.left_pt - 40.0).abs() < 1e-9,
        "40 pt crop must stay intact after typing 250 pt, got {}",
        app.canvas_dialogs.format_image.crop.left_pt
    );
}

#[test]
fn bubble_plot_x_cycle_clears_stale_x_level_order_override() {
    use super::render_graph_modal;
    use crate::dialogs_canvas::ActiveDialog;
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
    use curvebook_doc::{DataSheet, GraphKind, GraphSheet, LevelOrderKind, LevelOrderSpec, MultipleVariablesTable, ProjectDocument, TableArchetype};
    use curvebook_engine::Session;

    let mut doc = ProjectDocument::new("Bubble").expect("doc");
    let mut mv = MultipleVariablesTable::new(3, 3).expect("mv");
    mv.variables[0].title = String::from("GroupA");
    mv.variables[1].title = String::from("GroupB");
    mv.variables[2].title = String::from("Value");
    let ds = DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds");
    doc.add_data_sheet(ds.clone()).expect("add ds");
    let mut gs = GraphSheet::new_uninitialized_for_data("g-mv", &ds).expect("gs");
    gs.spec.kind = GraphKind::MultipleVariables;
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    let mut app = crate::UiApp::from_session(Session::from_document(doc));
    let doc_clone = app.document().clone();
    app.canvas_dialogs.active_dialog = ActiveDialog::BubblePlotInspector { graph_sheet_id: gs.id.clone() };
    app.canvas_dialogs.bubble_plot.sync_from_graph(&gs, &doc_clone);
    app.canvas_dialogs.bubble_plot.x_column = 0;
    app.canvas_dialogs.bubble_plot.x_level_order_override =
        Some(LevelOrderSpec { order: LevelOrderKind::Explicit(vec![String::from("OldLvl")]), reversed: false });

    let ctx = Context::default();
    let tokens = Tokens::default();
    let mut state = GraphModalEguiState::default();
    let run = |app: &mut crate::UiApp, state: &mut GraphModalEguiState, events: Vec<egui::Event>| {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 820.0))), events, ..Default::default() };
        let (mut meta, mut intents) = (FrameInspectMeta::default(), PendingUiIntents::default());
        let mut out = ctx.run_ui(raw, |ui| {
            render_graph_modal(ui.ctx(), app, state, &tokens, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
        for intent in intents.intents() {
            if let UiIntent::UpdateBubblePlotState(next) = intent {
                app.canvas_dialogs.bubble_plot = (**next).clone();
            }
        }
        meta
    };
    let _ = run(&mut app, &mut state, Vec::new());
    let meta = run(&mut app, &mut state, Vec::new());
    let pos = meta.find_by_widget_id("bubble.x_next").expect("bubble.x_next").clipped_rect.center();
    let click = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let _ = run(&mut app, &mut state, vec![egui::Event::PointerMoved(pos), click(true)]);
    let _ = run(&mut app, &mut state, vec![click(false)]);
    assert_eq!(app.canvas_dialogs.bubble_plot.x_column, 1);
    assert_eq!(app.canvas_dialogs.bubble_plot.x_level_order_override, None, "cycling X column must clear stale x_level_order_override");
}
