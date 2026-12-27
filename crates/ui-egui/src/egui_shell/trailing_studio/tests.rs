use super::*;
use crate::egui_shell::layout::ShellLayoutInput;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, ConnectingLineStyle, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet,
    GraphSpec, GraphicalDataObject, LayoutItem, LayoutSheet, LayoutSpec, LineConnectionKind, MultipleRowTestsSpec, ProjectDocument, RectPt,
    ResultSheet, SeriesStyleOverrideFlags, SheetId, SubcolumnMode, TableArchetype, VolcanoSpec, XyTable,
};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use egui::{Pos2, Rect, Vec2};

#[test]
fn r20_21_inspector_tooltips_structured_with_shortcut_pill_and_no_echo() {
    let mut doc = ProjectDocument::new("Studio").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds-1"), "Table 1", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).expect("xy"))).expect("ds");
    doc.data_sheets.push(ds);
    doc.active_sheet_id = Some(SheetId::new("ds-1"));
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let mut state = TrailingStudioEguiState::default();

    fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
        for cs in shapes {
            collect_rec(&cs.shape, out);
        }
    }
    fn collect_rec(s: &egui::epaint::Shape, out: &mut Vec<String>) {
        match s {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::epaint::Shape::Vec(v) => {
                for c in v {
                    collect_rec(c, out);
                }
            }
            _ => {}
        }
    }

    let mut run_pass = |events: Vec<egui::Event>, time: f64| -> (Vec<String>, Rect, Rect) {
        let mut c_rect = Rect::NOTHING;
        let mut d_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                let mut meta = FrameInspectMeta::new();
                let mut intents = PendingUiIntents::new();
                meta.begin_pass(ui.ctx());
                let layout = tokens.metrics.solve_shell_layout(ShellLayoutInput {
                    viewport_w_pt: 1280.0,
                    viewport_h_pt: 720.0,
                    empty_workspace: false,
                    navigator_open: true,
                    inspector_open: true,
                    family_open: true,
                    leading_user_collapsed: false,
                    trailing_user_collapsed: false,
                    leading_width_override_pt: None,
                    trailing_width_override_pt: None,
                    host_draws_menu_bar: false,
                    is_rtl: false,
                });
                let _ = render_trailing_studio(
                    ui,
                    &app,
                    &mut state,
                    TrailingStudioContext {
                        tokens: &tokens,
                        layout,
                        enabled: true,
                        focused: false,
                        selected_panel_index: None,
                        selected_graph_annotation: None,
                    },
                    &mut meta,
                    &mut intents,
                );
                if let Some(c) = meta.find_by_widget_id("inspector.collapse_rail") {
                    c_rect = c.clipped_rect;
                }
                if let Some(d) = meta.find_by_widget_id("inspector.table.decimals.auto") {
                    d_rect = d.clipped_rect;
                }
            },
        );
        out.textures_delta.clear();
        let mut texts = Vec::new();
        collect_shape_texts(&out.shapes, &mut texts);
        (texts, c_rect, d_rect)
    };

    let (_, collapse_rect, auto_dec_rect) = run_pass(Vec::new(), 0.0);
    let _ = run_pass(vec![egui::Event::PointerMoved(collapse_rect.center())], 1.0);
    let _ = run_pass(Vec::new(), 1.50);
    let (col_tips, _, _) = run_pass(Vec::new(), 1.55);
    assert!(col_tips.iter().any(|t| t == "Collapse Studio"), "missing Collapse Studio title: {col_tips:?}");
    assert!(
        col_tips.iter().any(|t| t.contains('I') && !t.contains('(')),
        "Inspector shortcut should render in structured keycap pill rather than inline parens: {col_tips:?}"
    );

    let _ = run_pass(vec![egui::Event::PointerMoved(auto_dec_rect.center())], 2.0);
    let _ = run_pass(Vec::new(), 2.50);
    let (dec_tips, _, _) = run_pass(Vec::new(), 2.55);
    assert!(
        dec_tips.iter().any(|t| t.to_ascii_lowercase().contains("decimal places based on the value")),
        "missing Display Decimals tooltip: {dec_tips:?}"
    );
}

#[test]
fn cb_1809_all_series_size_and_width_only_patch_series_that_have_feature() {
    let mut doc = ProjectDocument::new("cb1809").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds-1"), "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 3).expect("xy"))).expect("ds");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    // Series 0: points only (no line); Series 1: line only (no marker).
    spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle::default()),
        line: None,
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::SummaryCenter,
    };
    spec.series[1].gdo = GraphicalDataObject::ScatterAndLine {
        marker: None,
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.5,
            color: Rgba8::BLACK,
        }),
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::SummaryCenter,
    };
    let gs_id = SheetId::new("gs-1");
    doc.data_sheets.push(ds);
    doc.graph_sheets.push(GraphSheet {
        id: gs_id.clone(),
        title: String::from("G"),
        initialized: true,
        spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    });

    let line_op = PendingStudioEditOp::GraphSeries {
        sheet_id: gs_id.clone(),
        series_index: 0,
        apply_all: true,
        field: "line_width_pt",
        value: 2.5,
        anchor: 1.5,
    };
    let (cmd, params) = build_pending_op_command(&doc, &line_op).expect("line width command");
    assert_eq!(cmd, "graph.setSeries");
    assert!(params.get("all_series").is_none(), "must not broadcast line width to marker-only series: {params}");
    let patches = params["series"].as_array().expect("per-series patches");
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0]["series_index"], serde_json::json!(1));

    let sym_op =
        PendingStudioEditOp::GraphSeries { sheet_id: gs_id, series_index: 0, apply_all: true, field: "symbol_size_pt", value: 7.0, anchor: 5.0 };
    let (_, sym_params) = build_pending_op_command(&doc, &sym_op).expect("symbol size command");
    assert!(sym_params.get("all_series").is_none(), "must not broadcast symbol size to line-only series: {sym_params}");
    let sym_patches = sym_params["series"].as_array().expect("per-series patches");
    assert_eq!(sym_patches.len(), 1);
    assert_eq!(sym_patches[0]["series_index"], serde_json::json!(0));
}

#[test]
fn cb_1812_margin_skips_freeform_layouts_and_restores_natural_graph_size() {
    let mut doc = ProjectDocument::new("cb1812").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds-1"), "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 3).expect("col")))
        .expect("ds");
    let mut gspec = GraphSpec::default_for_data_sheet(&ds);
    gspec.canvas_size_pt = curvebook_doc::SizePt::new(360.0, 260.0);
    let gs_id = SheetId::new("gs-1");
    doc.data_sheets.push(ds);
    doc.graph_sheets.push(GraphSheet {
        id: gs_id.clone(),
        title: String::from("G1"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    });

    // 1. Freeform layout (`grid_template: None`) must NOT be rearranged by margin edits.
    let mut freeform = LayoutSpec::from_preset(curvebook_doc::JournalWidthPreset::SingleColumn85Mm);
    freeform.grid_template = None;
    freeform.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: gs_id.clone(),
        bounds_pt: RectPt::new(30.0, 40.0, 120.0, 90.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    let free_id = SheetId::new("lay-free");
    doc.layout_sheets.push(LayoutSheet {
        id: free_id.clone(),
        title: String::from("Freeform"),
        spec: freeform,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    });
    let free_op = PendingStudioEditOp::LayoutMargin { sheet_id: free_id, margin_mm: 12, anchor_margin_mm: 8 };
    assert!(build_pending_op_command(&doc, &free_op).is_none(), "CB-1812: freeform layout must ignore margin reflow");

    // 2. Grid layout: shrinking to 40 mm then returning to 8 mm grows the graph back using its natural canvas_size_pt.
    let mut grid_spec = LayoutSpec::from_preset(curvebook_doc::JournalWidthPreset::DoubleColumn183Mm);
    grid_spec.grid_template = Some((1, 2));
    grid_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: gs_id,
        bounds_pt: RectPt::new(100.0, 100.0, 80.0, 60.0), // already small from an earlier 40 mm margin
        scale_percent: 100.0,
        badge_override: None,
    });
    let grid_id = SheetId::new("lay-grid");
    doc.layout_sheets.push(LayoutSheet {
        id: grid_id.clone(),
        title: String::from("Grid"),
        spec: grid_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    });
    let grow_op = PendingStudioEditOp::LayoutMargin { sheet_id: grid_id, margin_mm: 8, anchor_margin_mm: 40 };
    let (_, params) = build_pending_op_command(&doc, &grow_op).expect("grid margin command");
    let items: Vec<LayoutItem> = serde_json::from_value(params["spec"]["items"].clone()).expect("items");
    let w = items[0].bounds_pt().width;
    assert!(w > 200.0, "CB-1812: returning margin to 8 mm must let graph grow back from 80 pt toward natural size, got {w}");
}

#[test]
fn cb_1808_volcano_fc_cutoffs_handle_difference_asymmetry_and_no_cutoff() {
    let mut doc = ProjectDocument::new("cb1808").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds-1"), "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 3).expect("col")))
        .expect("ds");
    let analysis_spec = AnalysisSpec::new("res-diff", "ds-1", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).expect("spec");
    let mut rs = ResultSheet::new(analysis_spec).expect("rs");
    rs.status = curvebook_doc::ResultStatus::UpToDate;
    let gs = GraphSheet {
        id: SheetId::new("gs-v"),
        title: String::from("Volcano"),
        initialized: true,
        spec: GraphSpec {
            kind: GraphKind::Diagnostic(DiagnosticPlotKind::Volcano),
            primary_source_sheet_id: SheetId::new("res-diff"),
            ..GraphSpec::default_for_data_sheet(&ds)
        },
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.data_sheets.push(ds);
    doc.result_sheets.push(rs);

    // Plain-difference volcano defaults to NO cutoff (`None`), never 1.0.
    assert_eq!(graph_inspector::resolve_volcano_fc_cutoffs_for_test(&doc, &gs, &VolcanoSpec::default()), None);
    // Explicit `(0.0, 0.0)` sentinel represents "No cutoff" (`None`), never falls back to ±1.0.
    let no_cut = VolcanoSpec { fc_lower: Some(0.0), fc_upper: Some(0.0), ..VolcanoSpec::default() };
    assert_eq!(graph_inspector::resolve_volcano_fc_cutoffs_for_test(&doc, &gs, &no_cut), None);
    // Asymmetric cutoffs are preserved intact on both sides.
    let asym = VolcanoSpec { fc_lower: Some(-0.5), fc_upper: Some(2.0), ..VolcanoSpec::default() };
    assert_eq!(graph_inspector::resolve_volcano_fc_cutoffs_for_test(&doc, &gs, &asym), Some((-0.5, 2.0)));
    // Stepping upper side preserves asymmetric lower side.
    let op = PendingStudioEditOp::GraphSpec { sheet_id: gs.id.clone(), field: "volcano_fc_cutoff", value: 2.5, anchor: 2.0 };
    let overlaid = overlay_pending_volcano(&gs.id, &asym, Some((-0.5, 2.0)), Some(&dummy_pending_edit(&op)));
    assert_eq!((overlaid.fc_lower, overlaid.fc_upper), (Some(-0.5), Some(2.5)));
}

#[test]
fn cb_1807_1813_1817_1818_studio_helpers_match_drawn_state() {
    // CB-1807: 0..100 heatmap auto-range seeds from (0.0, 100.0), never (-1.0, 1.0).
    let mut doc = ProjectDocument::new("cb1807").expect("doc");
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, 2).expect("col");
    col.data_sets[0].cells[0][0] = Cell::number(0.0);
    col.data_sets[0].cells[1][0] = Cell::number(50.0);
    col.data_sets[1].cells[0][0] = Cell::number(75.0);
    col.data_sets[1].cells[1][0] = Cell::number(100.0);
    let ds = DataSheet::new(SheetId::new("ds-hm"), "HM", TableArchetype::Column(col)).expect("ds");
    let gs_hm = GraphSheet {
        id: SheetId::new("gs-hm"),
        title: String::from("HM"),
        initialized: true,
        spec: GraphSpec { kind: GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap), ..GraphSpec::default_for_data_sheet(&ds) },
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.data_sheets.push(ds);
    assert_eq!(graph_inspector::compute_drawn_heatmap_range_for_test(&doc, &gs_hm), (0.0, 100.0));

    // CB-1813: default UnifiedV1 XY line (stored 1.5 pt, not overridden) resolves to drawn 1.0 pt.
    let xy_ds = DataSheet::new(SheetId::new("ds-xy"), "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy"))).expect("ds");
    let xy_spec = GraphSpec::default_for_data_sheet(&xy_ds);
    let resolved = curvebook_chart::resolve_figure_style(&doc, &xy_spec);
    assert!((resolved.resolve_data_line_pt(1.5, 1.5, false) - 1.0).abs() < 1e-9);

    // CB-1817: restoring a hidden marker without user overrides emits NO shape/size_pt/stroke_width_pt.
    let mut state = TrailingStudioEguiState::default();
    let mut series = xy_spec.series[0].clone();
    series.gdo = GraphicalDataObject::ScatterAndLine {
        marker: None,
        line: None,
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::SummaryCenter,
    };
    state.graph_inspector.saved_series_marker.insert(
        (SheetId::new("gs-1"), 0),
        (
            MarkerStyle { shape: MarkerShape::Circle, size_pt: 5.0, fill_mode: MarkerFillMode::Filled, ..MarkerStyle::default() },
            SeriesStyleOverrideFlags::default(),
        ),
    );
    let patch_no_ov = graph_inspector::restore_or_default_marker_patch_for_test(&SheetId::new("gs-1"), 0, &series, &state);
    assert!(patch_no_ov.get("shape").is_none());
    assert!(patch_no_ov.get("size_pt").is_none());
    assert!(patch_no_ov.get("stroke_width_pt").is_none());
    // With explicit size override, size_pt IS preserved while un-overridden default shape stays omitted.
    let ov = SeriesStyleOverrideFlags { marker_size_pt: true, ..SeriesStyleOverrideFlags::default() };
    state.graph_inspector.saved_series_marker.insert(
        (SheetId::new("gs-1"), 0),
        (MarkerStyle { shape: MarkerShape::Circle, size_pt: 8.5, fill_mode: MarkerFillMode::Open, ..MarkerStyle::default() }, ov),
    );
    let patch_size_ov = graph_inspector::restore_or_default_marker_patch_for_test(&SheetId::new("gs-1"), 0, &series, &state);
    assert_eq!(patch_size_ov.get("size_pt"), Some(&serde_json::json!(8.5)));
    assert!(patch_size_ov.get("shape").is_none());

    // CB-1818: Survival, Contingency, PartsOfWhole do not show raw-data or error-bar controls.
    assert!(!graph_inspector::graph_kind_supports_raw_data_for_test(GraphKind::Survival));
    assert!(!graph_inspector::graph_kind_supports_raw_data_for_test(GraphKind::Contingency));
    assert!(!graph_inspector::graph_kind_supports_raw_data_for_test(GraphKind::PartsOfWhole));
    assert!(!graph_inspector::graph_kind_supports_error_bars_for_test(GraphKind::Survival));
    assert!(!graph_inspector::graph_kind_supports_error_bars_for_test(GraphKind::Contingency));
    assert!(!graph_inspector::graph_kind_supports_error_bars_for_test(GraphKind::PartsOfWhole));
    assert!(graph_inspector::graph_kind_supports_raw_data_for_test(GraphKind::Xy));
    assert!(graph_inspector::graph_kind_supports_error_bars_for_test(GraphKind::Column));
}

#[test]
fn cb_1810_regression_overlay_all_series_clear_and_shaded_ribbon_preserve() {
    use curvebook_doc::{FittedCurveOverlay, LinearRegressionSpec, RegressionOverlaySpec, ResultStatus};

    let mut doc = ProjectDocument::new("cb1810").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds-xy"), "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 4).expect("xy"))).expect("ds");
    let make_fit_rs = |id: &str, ds_idx: usize| -> ResultSheet {
        let mut spec = AnalysisSpec::new(id, "ds-xy", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("spec");
        spec.selected_data_sets = vec![ds_idx];
        let mut rs = ResultSheet::new(spec).expect("rs");
        rs.status = ResultStatus::UpToDate;
        rs.fitted_curves.push(FittedCurveOverlay {
            data_set_index: ds_idx,
            equation_id: String::from("linear"),
            converged: true,
            ambiguous: false,
            points: vec![
                curvebook_doc::CurveSamplePoint { x: 0.0, y: 0.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
                curvebook_doc::CurveSamplePoint { x: 1.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            ],
        });
        rs
    };
    let rs_a = make_fit_rs("fit-a", 0);
    let rs_b = make_fit_rs("fit-b", 1);
    let rs_c = make_fit_rs("fit-c", 0);

    let mut gspec = GraphSpec::default_for_data_sheet(&ds);
    gspec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-a"),
        sample_segments: 512,
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    gspec.series[1].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-b"),
        sample_segments: 256,
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let gs = GraphSheet {
        id: SheetId::new("gs-1"),
        title: String::from("XY Graph"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.data_sheets.push(ds);
    doc.result_sheets.push(rs_a);
    doc.result_sheets.push(rs_b);
    doc.result_sheets.push(rs_c);
    doc.graph_sheets.push(gs.clone());
    doc.active_sheet_id = Some(gs.id.clone());

    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let mut state = TrailingStudioEguiState { graph_tab: GraphStudioTab::Data, ..TrailingStudioEguiState::default() };
    state.graph_inspector.series_scope_sheet = Some(gs.id.clone());
    state.graph_inspector.apply_all_series = true;

    let run_studio = |events: Vec<egui::Event>, state: &mut TrailingStudioEguiState| -> (FrameInspectMeta, PendingUiIntents) {
        let mut meta = FrameInspectMeta::new();
        let mut intents = PendingUiIntents::new();
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 1600.0))), events, ..Default::default() },
            |ui| {
                meta.begin_pass(ui.ctx());
                let layout = tokens.metrics.solve_shell_layout(ShellLayoutInput {
                    viewport_w_pt: 1280.0,
                    viewport_h_pt: 1600.0,
                    empty_workspace: false,
                    navigator_open: false,
                    inspector_open: true,
                    family_open: false,
                    leading_user_collapsed: false,
                    trailing_user_collapsed: false,
                    leading_width_override_pt: None,
                    trailing_width_override_pt: None,
                    host_draws_menu_bar: false,
                    is_rtl: false,
                });
                graph_inspector::render_graph_inspector_studio(
                    ui,
                    &app,
                    &gs,
                    state,
                    TrailingStudioContext {
                        tokens: &tokens,
                        layout,
                        enabled: true,
                        focused: false,
                        selected_panel_index: None,
                        selected_graph_annotation: None,
                    },
                    &mut meta,
                    &mut intents,
                );
            },
        );
        out.textures_delta.clear();
        (meta, intents)
    };

    let (meta0, _) = run_studio(Vec::new(), &mut state);
    let fit_a_rect = meta0.find_by_widget_id("inspector.graph.overlay.attach.0").expect("fit-a chip").clipped_rect;
    let fit_c_rect = meta0.find_by_widget_id("inspector.graph.overlay.attach.2").expect("fit-c chip").clipped_rect;

    // (a) Click Fit A chip (currently selected on series 0) with "All series" ON:
    // must emit clear ONLY for series_index 0 (leaving series 1's Fit B intact, never `all_series: true`).
    let click_at = |pos: Pos2| {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ]
    };
    let (_, intents_clear) = run_studio(click_at(fit_a_rect.center()), &mut state);
    let clear_intent = intents_clear
        .intents()
        .iter()
        .find_map(|it| match it {
            crate::egui_shell::UiIntent::EngineCommand { command_id, params } if command_id == "graph.setRegressionOverlay" => Some(params.clone()),
            _ => None,
        })
        .expect("fit-a clear intent");
    assert_eq!(clear_intent.get("clear"), Some(&serde_json::json!(true)));
    assert_eq!(clear_intent.get("series_index"), Some(&serde_json::json!(0)));
    assert_eq!(clear_intent.get("result_sheet_id"), Some(&serde_json::json!("fit-a")));
    assert!(clear_intent.get("all_series").is_none(), "CB-1810: clearing fit-a must not wipe series 1's fit-b: {clear_intent}");

    // (b) Click Fit C chip to replace Fit A on series 0: must forward `shaded_ribbon: true` and `sample_segments: 512`.
    let (_, intents_replace) = run_studio(click_at(fit_c_rect.center()), &mut state);
    let replace_intent = intents_replace
        .intents()
        .iter()
        .find_map(|it| match it {
            crate::egui_shell::UiIntent::EngineCommand { command_id, params } if command_id == "graph.setRegressionOverlay" => Some(params.clone()),
            _ => None,
        })
        .expect("fit-c replace intent");
    assert_eq!(replace_intent.get("result_sheet_id"), Some(&serde_json::json!("fit-c")));
    assert_eq!(replace_intent.get("shaded_ribbon"), Some(&serde_json::json!(true)), "CB-1810: must preserve shaded_ribbon: {replace_intent}");
    assert_eq!(replace_intent.get("sample_segments"), Some(&serde_json::json!(512)), "CB-1810: must preserve sample_segments: {replace_intent}");
}

#[test]
fn cb_1816_custom_legend_position_and_unclamped_mv_color_state() {
    use curvebook_doc::{ColorChannelMapping, ColorScale, MultipleVariablesTable};
    use curvebook_palette::{ColorRamp, ColormapId};

    // 1. Default GraphInspectorEguiState starts with mv_out_of_range == Omit (never ClampToBounds).
    assert_eq!(graph_inspector::GraphInspectorEguiState::default().mv_out_of_range, graph_inspector::InspectorMvOorPolicy::Omit);

    // 2. Hand-placed legend (`position_pt` matching no preset) displays "Custom", NOT "Auto".
    let mut doc_leg = ProjectDocument::new("cb1816-leg").expect("doc");
    let ds_xy = DataSheet::new(SheetId::new("ds-xy"), "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy"))).expect("ds");
    let mut gspec = GraphSpec::default_for_data_sheet(&ds_xy);
    gspec.legend.visible = true;
    gspec.legend.position_pt = Some((123.0, 77.0));
    let gs_leg = GraphSheet {
        id: SheetId::new("gs-leg"),
        title: String::from("Legend"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc_leg.data_sheets.push(ds_xy);
    doc_leg.graph_sheets.push(gs_leg.clone());
    doc_leg.active_sheet_id = Some(gs_leg.id.clone());

    let app_leg = UiApp::from_session(curvebook_engine::Session::from_document(doc_leg));
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);

    let mut state_leg = TrailingStudioEguiState { graph_tab: GraphStudioTab::Legends, ..TrailingStudioEguiState::default() };
    let mut legend_val = None;
    let mut out =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 1200.0))), ..Default::default() }, |ui| {
            let mut meta = FrameInspectMeta::new();
            let mut intents = PendingUiIntents::new();
            meta.begin_pass(ui.ctx());
            let layout = tokens.metrics.solve_shell_layout(ShellLayoutInput {
                viewport_w_pt: 1280.0,
                viewport_h_pt: 1200.0,
                empty_workspace: false,
                navigator_open: false,
                inspector_open: true,
                family_open: false,
                leading_user_collapsed: false,
                trailing_user_collapsed: false,
                leading_width_override_pt: None,
                trailing_width_override_pt: None,
                host_draws_menu_bar: false,
                is_rtl: false,
            });
            graph_inspector::render_graph_inspector_studio(
                ui,
                &app_leg,
                &gs_leg,
                &mut state_leg,
                TrailingStudioContext {
                    tokens: &tokens,
                    layout,
                    enabled: true,
                    focused: false,
                    selected_panel_index: None,
                    selected_graph_annotation: None,
                },
                &mut meta,
                &mut intents,
            );
            legend_val = meta.find_by_widget_id("inspector.graph.legend_pos").and_then(|e| e.value.clone());
        });
    out.textures_delta.clear();
    assert_eq!(legend_val, Some(serde_json::json!("Custom")), "CB-1816: hand-placed legend must display Custom, not Auto: {legend_val:?}");

    // 3. Unclamped MV continuous color graph must show Omit selected and ClampToBounds unselected,
    // even if a previous graph left ClampToBounds cached or after clicking Clamp with empty drafts.
    let mut doc_mv = ProjectDocument::new("cb1816-mv").expect("doc");
    let mv_tbl = MultipleVariablesTable::new(3, 4).expect("mv");
    let ds_mv = DataSheet::new(SheetId::new("ds-mv"), "MV", TableArchetype::MultipleVariables(mv_tbl)).expect("ds");
    let mut mv_spec = GraphSpec::default_for_data_sheet(&ds_mv);
    if let Some(ref mut enc) = mv_spec.multivariate {
        enc.color = ColorChannelMapping::Continuous {
            column: 2,
            ramp: ColorRamp::Named { id: ColormapId::Viridis, reversed: false },
            domain_clamp: None,
            scale: ColorScale::Linear,
            color_bins: None,
            lowclip: None,
            highclip: None,
            nan_color: None,
            center: None,
        };
    }
    let gs_mv = GraphSheet {
        id: SheetId::new("gs-mv"),
        title: String::from("MV"),
        initialized: true,
        spec: mv_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc_mv.data_sheets.push(ds_mv);
    doc_mv.graph_sheets.push(gs_mv.clone());
    doc_mv.active_sheet_id = Some(gs_mv.id.clone());

    let app_mv = UiApp::from_session(curvebook_engine::Session::from_document(doc_mv));
    let mut state_mv = TrailingStudioEguiState { graph_tab: GraphStudioTab::Data, ..TrailingStudioEguiState::default() };
    state_mv.graph_inspector.data_advanced_open = true;
    // Simulate stale state from a previously viewed clamped graph.
    state_mv.graph_inspector.mv_out_of_range = graph_inspector::InspectorMvOorPolicy::ClampToBounds;

    let run_mv = |events: Vec<egui::Event>, st: &mut TrailingStudioEguiState| -> FrameInspectMeta {
        let mut meta = FrameInspectMeta::new();
        let mut intents = PendingUiIntents::new();
        let mut out_mv = ctx.run_ui(
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 1600.0))), events, ..Default::default() },
            |ui| {
                meta.begin_pass(ui.ctx());
                let layout = tokens.metrics.solve_shell_layout(ShellLayoutInput {
                    viewport_w_pt: 1280.0,
                    viewport_h_pt: 1600.0,
                    empty_workspace: false,
                    navigator_open: false,
                    inspector_open: true,
                    family_open: false,
                    leading_user_collapsed: false,
                    trailing_user_collapsed: false,
                    leading_width_override_pt: None,
                    trailing_width_override_pt: None,
                    host_draws_menu_bar: false,
                    is_rtl: false,
                });
                graph_inspector::render_graph_inspector_studio(
                    ui,
                    &app_mv,
                    &gs_mv,
                    st,
                    TrailingStudioContext {
                        tokens: &tokens,
                        layout,
                        enabled: true,
                        focused: false,
                        selected_panel_index: None,
                        selected_graph_annotation: None,
                    },
                    &mut meta,
                    &mut intents,
                );
            },
        );
        out_mv.textures_delta.clear();
        meta
    };

    let meta_mv = run_mv(Vec::new(), &mut state_mv);
    let clamp_entry = meta_mv.find_by_widget_id("inspector.graph.mv.oor_clamp").expect("oor_clamp chip");
    let omit_entry = meta_mv.find_by_widget_id("inspector.graph.mv.oor_omit").expect("oor_omit chip");
    assert_eq!(clamp_entry.value, Some(serde_json::json!({ "selected": false })), "CB-1816: unclamped MV must not select ClampToBounds");
    assert_eq!(omit_entry.value, Some(serde_json::json!({ "selected": true })), "CB-1816: unclamped MV must select Omit/Auto-scale");

    // Clicking "Clamp to bounds" while min/max drafts are empty must NOT flip the chip to selected.
    let pos = clamp_entry.clipped_rect.center();
    let _ = run_mv(
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
        &mut state_mv,
    );
    let meta_after = run_mv(Vec::new(), &mut state_mv);
    assert_eq!(
        meta_after.find_by_widget_id("inspector.graph.mv.oor_clamp").and_then(|e| e.value.clone()),
        Some(serde_json::json!({ "selected": false })),
        "CB-1816: clicking Clamp with empty drafts must stay unselected while domain_clamp is None"
    );
}

#[test]
fn stepping_one_volcano_cutoff_keeps_the_other_side_where_it_is_drawn() {
    let mut doc = ProjectDocument::new("Volcano").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds"), "D", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 2).expect("col")))
        .expect("ds");
    let volcano_graph = |volcano: VolcanoSpec| GraphSheet {
        id: SheetId::new("gs"),
        title: String::from("V"),
        initialized: true,
        spec: GraphSpec { kind: GraphKind::Diagnostic(DiagnosticPlotKind::Volcano), volcano, ..GraphSpec::default_for_data_sheet(&ds) },
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.data_sheets.push(ds.clone());
    // Only one side is stored; the figure mirrors it to -2..2.
    let only_upper = VolcanoSpec { fc_upper: Some(2.0), ..VolcanoSpec::default() };
    let only_lower = VolcanoSpec { fc_lower: Some(-2.0), ..VolcanoSpec::default() };
    for (stored, field, value, expected) in [(only_upper, "volcano_fc_cutoff", 2.1, (-2.0, 2.1)), (only_lower, "volcano_fc_lower", -2.1, (-2.1, 2.0))]
    {
        doc.graph_sheets = vec![volcano_graph(stored)];
        let op = PendingStudioEditOp::GraphSpec { sheet_id: SheetId::new("gs"), field, value, anchor: 2.0 };
        let (_, params) = build_pending_op_command(&doc, &op).expect("command");
        assert_eq!((params["volcano"]["fc_lower"].as_f64(), params["volcano"]["fc_upper"].as_f64()), (Some(expected.0), Some(expected.1)), "{field}");
    }
}

#[test]
fn switching_a_bar_series_to_points_uses_the_shape_of_its_slot() {
    let ds = DataSheet::new(SheetId::new("ds-xy"), "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 4, 2).expect("xy"))).expect("ds");
    let spec = GraphSpec::default_for_data_sheet(&ds);
    let mut state = TrailingStudioEguiState::default();
    let id = SheetId::new("gs");
    for (idx, shape) in [MarkerShape::Circle, MarkerShape::Square, MarkerShape::TriangleUp, MarkerShape::TriangleDown].into_iter().enumerate() {
        let mut series = spec.series[idx].clone();
        series.gdo = graph_inspector::restore_or_build_display_gdo_for_test(&id, idx, &series, true, &mut TrailingStudioEguiState::default());
        let points = graph_inspector::restore_or_build_display_gdo_for_test(&id, idx, &series, false, &mut state);
        assert_eq!(points.marker_style().map(|m| m.shape), Some(shape), "series {idx}");
    }
}
