//! Canvas annotation editing, hit-testing, and tool interaction invariants.

use curvebook_chart::{PointPt, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BracketLabelMode, Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, EquationDisplayMode, ErrorCode,
    ErrorPropagationMode, GraphAnnotation, GraphKind, GraphSheet, GraphSpec, GroupedArrangement, GroupedTable, LinearRegressionSpec, ProjectDocument,
    RectPt as DocRectPt, ResultScalarEntry, ResultSheet, ResultStatus, SheetFolderKind, SheetId, SizePt, SubcolumnMode, TableArchetype,
    TransformAnalysisSpec, XyTable,
};
use curvebook_tools::canvas::{BracketAnchor, CanvasHitTarget, hit_test_category_slot, hit_test_graph, resolve_category_slots};
use curvebook_tools::{CanvasToolMode, CanvasToolState, GridCellCoord, GridToolState, NavigatorDragState};

type TestRes = Result<(), String>;

#[test]
fn r1_s11_10_exclude_selection_decomposes_into_exact_per_group_intents() -> TestRes {
    // Uneven cross-group visual span decomposes without dropping or over-including subcolumns.
    let grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 2).map_err(|e| format!("{e}"))?;
    let ds = DataSheet::new("grp-1", "Grouped 3x3", TableArchetype::Grouped(grp)).map_err(|e| format!("{e}"))?;
    let mut grid2 = GridToolState::default();
    grid2.select_single(GridCellCoord::new(0, 0, 2));
    grid2.extend_selection(GridCellCoord::new(0, 2, 0));
    let intents = grid2.emit_exclude_selection_intents_for_sheet(&ds, true);
    if intents.len() != 3 {
        return Err(format!("expected 3 per-column intents, got {}: {intents:?}", intents.len()));
    }
    let expected_ranges = [(0u64, 2u64, 2u64), (1, 0, 2), (2, 0, 0)];
    for (intent, (col, s0, s1)) in intents.iter().zip(expected_ranges) {
        let s = &intent.params["range"]["start"];
        let e = &intent.params["range"]["end"];
        if s["col"].as_u64() != Some(col) || e["col"].as_u64() != Some(col) || s["subcol"].as_u64() != Some(s0) || e["subcol"].as_u64() != Some(s1) {
            return Err(format!("wrong decomposed subcol intent: {}", intent.params));
        }
    }
    Ok(())
}

#[test]
fn r1_s11_11_navigator_drag_preserves_sheet_id_and_ignores_cross_folder_hover() -> TestRes {
    let mut drag = NavigatorDragState::default();
    drag.begin_drag(SheetFolderKind::Data, "ds-alpha", 0);

    // Hovering a sheet in Graphs must not overwrite Data hover target.
    drag.update_hover_in_folder(SheetFolderKind::Graphs, 4);
    if drag.hover_target_index.is_some() {
        return Err(format!("cross-folder hover mutated index: {:?}", drag.hover_target_index));
    }

    // Hovering back on index 0 still commits `(folder, sheet_id, from_index, to_index)` so live
    // reconciliation detects if mid-drag edits shifted `ds-alpha` away from slot 0.
    drag.update_hover_in_folder(SheetFolderKind::Data, 0);
    let committed = drag.commit_drop_with_sheet().ok_or_else(|| String::from("expected commit_drop_with_sheet result"))?;
    if committed != (SheetFolderKind::Data, String::from("ds-alpha"), 0, 0) {
        return Err(format!("unexpected committed drag tuple: {committed:?}"));
    }
    Ok(())
}

#[test]
fn r1_s11_12_category_slots_resolve_real_coordinates_and_reject_misses() -> TestRes {
    // Column table on a wide canvas where slots are ~200pt wide rather than 48pt.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).map_err(|e| format!("{e}"))?;
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        ds.title = format!("Group {c}");
    }
    let mut ds = DataSheet::new("col-1", "Groups", TableArchetype::Column(col)).map_err(|e| format!("{e}"))?;
    for c in 0..3 {
        for r in 0..4 {
            ds.set_cell(CellCoord::new(r, c, 0), Cell::number((c + 1) as f64 * 10.0 + r as f64)).map_err(|e| format!("{e}"))?;
        }
    }
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.canvas_size_pt = SizePt::new(720.0, 420.0);
    let gs = GraphSheet {
        id: SheetId::new("gr-col"),
        title: String::from("Column"),
        initialized: true,
        spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };

    let mut doc = ProjectDocument::new("Bracket Slots").map_err(|e| format!("{e}"))?;
    doc.add_data_sheet(ds).map_err(|e| format!("{e}"))?;
    doc.add_graph_sheet(gs.clone()).map_err(|e| format!("{e}"))?;

    let scene = compile_graph(&gs, &doc).map_err(|e| format!("compile column graph: {e}"))?;
    let slots = resolve_category_slots(&scene, &gs, &doc);
    if slots.len() != 3 {
        return Err(format!("expected 3 column slots, got {}", slots.len()));
    }
    if slots[0].center_pt <= 48.0 || slots[2].center_pt <= 240.0 {
        return Err(format!("expected wide plot centers beyond 48pt stride: {slots:?}"));
    }

    let mid_y = scene.plot_rect_pt.y + scene.plot_rect_pt.height * 0.5;
    let mut canvas = CanvasToolState { mode: CanvasToolMode::Bracket, ..CanvasToolState::default() };
    canvas.begin_drag(PointPt::new(slots[0].center_pt, mid_y));
    let pair = canvas
        .resolve_bracket_drag_pair(&scene, &gs, &doc, PointPt::new(slots[2].center_pt, mid_y))
        .ok_or_else(|| String::from("expected column slot drag pair (0, 2)"))?;
    if pair != (0, 2) {
        return Err(format!("expected (0, 2), got {pair:?}"));
    }

    // Same-group drag must return None instead of fabricating `(a, a + 1)`.
    canvas.begin_drag(PointPt::new(slots[1].center_pt - 5.0, mid_y));
    if let Some(bad) = canvas.resolve_bracket_drag_pair(&scene, &gs, &doc, PointPt::new(slots[1].center_pt + 5.0, mid_y)) {
        return Err(format!("same-group drag fabricated {bad:?}"));
    }

    // Off-plot vertical or horizontal drags must return None instead of `x / 48.0`.
    canvas.begin_drag(PointPt::new(slots[0].center_pt, scene.plot_rect_pt.y - 20.0));
    if let Some(bad) = canvas.resolve_bracket_drag_pair(&scene, &gs, &doc, PointPt::new(slots[2].center_pt, mid_y)) {
        return Err(format!("above-plot drag fabricated {bad:?}"));
    }
    if hit_test_category_slot(&slots, &scene, PointPt::new(scene.plot_rect_pt.right() + 15.0, mid_y)).is_some() {
        return Err(String::from("off-right hit should return None"));
    }

    // Two-click fallback without resolved `group_index` must return None.
    if canvas
        .click_bracket(
            &gs.id,
            BracketAnchor { pt: PointPt::new(144.0, 90.0), group_index: None, data_value: None, result_sheet_id: None },
            BracketLabelMode::SummaryStars,
        )
        .is_some()
        || canvas.pending_bracket_start.is_some()
    {
        return Err(String::from("click_bracket armed without group_index"));
    }

    // Raw end_drag without scene/graph context must return None in Bracket mode.
    canvas.begin_drag(PointPt::new(48.0, 90.0));
    if canvas.end_drag(&gs.id, PointPt::new(192.0, 90.0)).is_some() {
        return Err(String::from("raw end_drag guessed brackets without compiled scene"));
    }

    // Grouped Interleaved and Separated graphs resolve sub-group slot indices accurately.
    let grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).map_err(|e| format!("{e}"))?;
    let mut grp_ds = DataSheet::new("grp-1", "TwoFactor", TableArchetype::Grouped(grp)).map_err(|e| format!("{e}"))?;
    for c in 0..2 {
        for r in 0..2 {
            grp_ds.set_cell(CellCoord::new(r, c, 0), Cell::number((r * 10 + c + 1) as f64)).map_err(|e| format!("{e}"))?;
            grp_ds.set_cell(CellCoord::new(r, c, 1), Cell::number((r * 10 + c + 2) as f64)).map_err(|e| format!("{e}"))?;
        }
    }
    let mut grp_doc = ProjectDocument::new("Grouped Slots").map_err(|e| format!("{e}"))?;
    grp_doc.add_data_sheet(grp_ds.clone()).map_err(|e| format!("{e}"))?;

    for (arrangement, expected_last) in [(GroupedArrangement::Interleaved, 3usize), (GroupedArrangement::Separated, 3usize)] {
        let mut gspec = GraphSpec::default_for_data_sheet(&grp_ds);
        gspec.grouped_arrangement = arrangement;
        let gsheet = GraphSheet {
            id: SheetId::new(format!("gr-{arrangement:?}")),
            title: String::from("Grouped"),
            initialized: true,
            spec: gspec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        grp_doc.add_graph_sheet(gsheet.clone()).map_err(|e| format!("{e}"))?;
        let gscene = compile_graph(&gsheet, &grp_doc).map_err(|e| format!("compile grouped: {e}"))?;
        let gslots = resolve_category_slots(&gscene, &gsheet, &grp_doc);
        if gslots.len() != 4 {
            return Err(format!("expected 4 grouped slots for {arrangement:?}, got {}", gslots.len()));
        }
        let gy = gscene.plot_rect_pt.y + gscene.plot_rect_pt.height * 0.5;
        canvas.begin_drag(PointPt::new(gslots[0].center_pt, gy));
        let gpair = canvas
            .resolve_bracket_drag_pair(&gscene, &gsheet, &grp_doc, PointPt::new(gslots[expected_last].center_pt, gy))
            .ok_or_else(|| format!("expected grouped drag pair for {arrangement:?}"))?;
        if gpair != (0, 3) {
            return Err(format!("unexpected grouped pair {gpair:?} for {arrangement:?}"));
        }
    }

    // XY graph must have no category slots.
    let xy = XyTable::new(SubcolumnMode::Single, 1, 3).map_err(|e| format!("{e}"))?;
    let xy_ds = DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).map_err(|e| format!("{e}"))?;
    let xy_spec = GraphSpec::default_for_data_sheet(&xy_ds);
    let xy_gs = GraphSheet {
        id: SheetId::new("gr-xy"),
        title: String::from("XY"),
        initialized: true,
        spec: xy_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let mut xy_doc = ProjectDocument::new("XY").map_err(|e| format!("{e}"))?;
    xy_doc.add_data_sheet(xy_ds).map_err(|e| format!("{e}"))?;
    xy_doc.add_graph_sheet(xy_gs.clone()).map_err(|e| format!("{e}"))?;
    let xy_scene = compile_graph(&xy_gs, &xy_doc).map_err(|e| format!("compile xy: {e}"))?;
    if !resolve_category_slots(&xy_scene, &xy_gs, &xy_doc).is_empty() {
        return Err(String::from("XY graph must not produce comparison category slots"));
    }

    Ok(())
}

#[test]
fn category_slots_resolve_analyzable_data_and_reject_failed_results() -> TestRes {
    let wrap_tx = |id: &str, src: &str, ds: DataSheet| -> Result<ResultSheet, String> {
        let spec = AnalysisSpec::new(
            SheetId::new(id),
            SheetId::new(src),
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                x_transform: None,
                y_transform: None,
                error_propagation: ErrorPropagationMode::default(),
                pharmacology_preset: None,
                interchange_xy: false,
                zero_x_substitute: None,
                asymmetric_ci_policy: Default::default(),
            }),
        )
        .map_err(|e| format!("{e}"))?;
        let mut res = ResultSheet::new(spec).map_err(|e| format!("{e}"))?;
        res.status = ResultStatus::UpToDate;
        res.analyzable_data = Some(ds);
        Ok(res)
    };
    let retarget = |g: &mut GraphSheet, src_id: &str| {
        g.spec.primary_source_sheet_id = SheetId::new(src_id);
        for s in &mut g.spec.series {
            s.source_sheet_id = SheetId::new(src_id);
        }
    };

    // Raw 1-column source sheet vs transformed 3-column analyzable_data result sheet.
    let mut raw_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).map_err(|e| format!("{e}"))?;
    raw_col.data_sets[0].title = String::from("RawOnly");
    for r in 0..3 {
        raw_col.data_sets[0].cells[r][0] = Cell::number(1.0 + r as f64);
    }
    let raw_ds = DataSheet::new(SheetId::new("raw-col"), "Raw", TableArchetype::Column(raw_col)).map_err(|e| format!("{e}"))?;

    let mut tx_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 3).map_err(|e| format!("{e}"))?;
    for (c, title) in ["Ctrl", "Low", "High"].into_iter().enumerate() {
        tx_col.data_sets[c].title = String::from(title);
        for r in 0..3 {
            tx_col.data_sets[c].cells[r][0] = Cell::number(10.0 * (c + 1) as f64 + r as f64);
        }
    }
    let tx_ds = DataSheet::new(SheetId::new("tx-col-data"), "Transformed", TableArchetype::Column(tx_col)).map_err(|e| format!("{e}"))?;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(raw_ds).map_err(|e| format!("{e}"))?;
    doc.add_result_sheet(wrap_tx("res-tx-col", "raw-col", tx_ds.clone())?).map_err(|e| format!("{e}"))?;

    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-tx-col"), &tx_ds).map_err(|e| format!("{e}"))?;
    graph.spec.kind = GraphKind::Column;
    retarget(&mut graph, "res-tx-col");
    let scene = compile_graph(&graph, &doc).map_err(|e| format!("{e}"))?;
    let slots = resolve_category_slots(&scene, &graph, &doc);
    assert_eq!(slots.len(), 3, "expected 3 category slots from analyzable_data, got {slots:?}");
    assert_eq!(hit_test_category_slot(&slots, &scene, PointPt::new(slots[1].center_pt, scene.plot_rect_pt.y + 12.0)), Some(1));

    // Failed ResultSheet must yield zero slots (never leak stale/raw upstream data).
    doc.result_sheets[0].status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("failed") };
    assert!(resolve_category_slots(&scene, &graph, &doc).is_empty(), "failed result sheet must yield no slots");

    // Grouped table inside analyzable_data resolves all 4 interleaved (2x2) slots cleanly.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2).map_err(|e| format!("{e}"))?;
    grp.row_titles = vec![String::from("Week 1"), String::from("Week 2")];
    grp.data_sets[0].title = String::from("Vehicle");
    grp.data_sets[1].title = String::from("Drug");
    for r in 0..2 {
        grp.data_sets[0].cells[r][0] = Cell::number(5.0 + r as f64);
        grp.data_sets[1].cells[r][0] = Cell::number(12.0 + r as f64);
    }
    let grp_ds = DataSheet::new(SheetId::new("tx-grp-data"), "Transformed Grouped", TableArchetype::Grouped(grp)).map_err(|e| format!("{e}"))?;
    doc.add_result_sheet(wrap_tx("res-tx-grp", "raw-col", grp_ds.clone())?).map_err(|e| format!("{e}"))?;

    let mut grp_graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-tx-grp"), &grp_ds).map_err(|e| format!("{e}"))?;
    grp_graph.spec = GraphSpec { kind: GraphKind::Grouped, grouped_arrangement: GroupedArrangement::Interleaved, ..grp_graph.spec };
    retarget(&mut grp_graph, "res-tx-grp");
    let grp_scene = compile_graph(&grp_graph, &doc).map_err(|e| format!("{e}"))?;
    let grp_slots = resolve_category_slots(&grp_scene, &grp_graph, &doc);
    assert_eq!(grp_slots.len(), 4, "expected 4 interleaved (2x2) grouped category slots from analyzable_data, got {grp_slots:?}");
    Ok(())
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn build_doc_with_equation(ann: GraphAnnotation) -> Result<(ProjectDocument, GraphSheet), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("AutoSizeEq")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    for r in 0..4 {
        xy.set_x_cell(r, Cell::number((r + 1) as f64))?;
        *xy.data_sets.first_mut().and_then(|ds| ds.cells.get_mut(r)).and_then(|row| row.first_mut()).ok_or("missing xy cell")? =
            Cell::number(2.0 * ((r + 1) as f64) + 1.5);
    }
    let ds = DataSheet::new(SheetId::new("xy-1"), "XY", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(ds)?;

    let lin_spec = AnalysisSpec::new(SheetId::new("res-lin"), SheetId::new("xy-1"), AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    let mut res = ResultSheet::new(lin_spec)?;
    res.status = ResultStatus::UpToDate;
    res.scalars = vec![
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 2.0, units: None },
        ResultScalarEntry { key: String::from("YIntercept"), data_set_index: Some(0), value: 1.5, units: None },
    ];
    doc.add_result_sheet(res)?;

    let ds_ref = doc.data_sheet(&SheetId::new("xy-1")).ok_or("missing xy-1")?;
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), ds_ref)?;
    graph.spec.annotations.push(ann);
    Ok((doc, graph))
}

#[test]
fn r2_s11_16_auto_sized_model_equation_boxes_hit_test_across_bordered_unbordered_and_single_axis() -> TestResult {
    for (bordered, bounds) in [
        (true, DocRectPt::new(80.0, 50.0, 0.0, 0.0)),
        (false, DocRectPt::new(80.0, 50.0, 0.0, 0.0)),
        (true, DocRectPt::new(80.0, 50.0, 120.0, 0.0)),
        (false, DocRectPt::new(80.0, 50.0, 0.0, 26.0)),
    ] {
        let ann = GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-lin"),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: bounds,
            font_size_pt: 10.0,
            bordered,
        };
        let (doc, graph) = build_doc_with_equation(ann)?;
        let scene = compile_graph(&graph, &doc)?;

        // Interior point right over the compiled auto-sized equation (`x=105`, `y=60`).
        assert_eq!(
            hit_test_graph(&scene, &graph.spec, PointPt::new(105.0, 60.0), 2.0),
            Some(CanvasHitTarget::Annotation { index: 0 }),
            "expected hit on auto-sized ModelEquation (bordered={bordered}, bounds={bounds:?})"
        );
        // Point well outside the equation box must not falsely hit annotation 0.
        assert_ne!(
            hit_test_graph(&scene, &graph.spec, PointPt::new(260.0, 180.0), 2.0),
            Some(CanvasHitTarget::Annotation { index: 0 }),
            "unexpected hit far outside ModelEquation (bordered={bordered}, bounds={bounds:?})"
        );
    }
    Ok(())
}

#[test]
fn cb_752_hit_test_disambiguates_y2_min_vs_x_max_on_dual_y_plot() -> TestResult {
    use curvebook_doc::AxisSpec;
    use curvebook_tools::canvas::{AxisEndpointKind, AxisKind};

    let mut doc = ProjectDocument::new("CB-752 Dual Y")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4)?;
    for r in 0..4 {
        xy.set_x_cell(r, Cell::number((r + 1) as f64))?;
        for c in 0..2 {
            *xy.data_sets.get_mut(c).and_then(|ds| ds.cells.get_mut(r)).and_then(|row| row.first_mut()).ok_or("missing cell")? =
                Cell::number(((r + 1) * (c + 1)) as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-dual"), "XY", TableArchetype::Xy(xy))?)?;
    let ds_ref = doc.data_sheet(&SheetId::new("xy-dual")).ok_or("missing xy-dual")?;
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dual"), ds_ref)?;
    graph.spec.y2_axis = Some(AxisSpec::linear("Y2"));
    if let Some(s1) = graph.spec.series.get_mut(1) {
        s1.bind_to_right_y2 = true;
    }
    let scene = compile_graph(&graph, &doc)?;
    let r = scene.plot_rect_pt;
    let tol = 6.0;

    // Approaching bottom-right along the Y2 axis (above plot_rect.bottom()) must select Y2 Min.
    assert_eq!(
        hit_test_graph(&scene, &graph.spec, PointPt::new(r.right(), r.bottom() - 4.0), tol),
        Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::Y2, end: AxisEndpointKind::Min })
    );
    // Approaching bottom-right along the X axis (to the left of plot_rect.right()) must select X Max.
    assert_eq!(
        hit_test_graph(&scene, &graph.spec, PointPt::new(r.right() - 4.0, r.bottom()), tol),
        Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::X, end: AxisEndpointKind::Max })
    );
    // Exact bottom-right corner continues to select X Max.
    assert_eq!(
        hit_test_graph(&scene, &graph.spec, PointPt::new(r.right(), r.bottom()), tol),
        Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::X, end: AxisEndpointKind::Max })
    );
    Ok(())
}

fn dual_y_graph() -> Result<(ProjectDocument, GraphSheet), String> {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).map_err(|e| format!("{e}"))?;
    for r in 0..3 {
        xy.x_cells[r] = vec![Cell::number((r + 1) as f64)];
        xy.data_sets[0].cells[r] = vec![Cell::number((r + 1) as f64 * 10.0)];
        xy.data_sets[1].cells[r] = vec![Cell::number((r + 1) as f64 * 2.0)];
    }
    let ds = DataSheet::new("ds-y2", "Dual", TableArchetype::Xy(xy)).map_err(|e| format!("{e}"))?;
    let mut graph = GraphSheet::new_uninitialized_for_data("g-y2", &ds).map_err(|e| format!("{e}"))?;
    graph.spec.y2_axis = Some(curvebook_doc::AxisSpec::linear("Y2"));
    graph.spec.series[1].bind_to_right_y2 = true;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).map_err(|e| format!("{e}"))?;
    doc.add_graph_sheet(graph.clone()).map_err(|e| format!("{e}"))?;
    Ok((doc, graph))
}

#[test]
fn issue_cb958_y2_min_endpoint_is_reachable_at_shared_bottom_right_corner() -> TestRes {
    use curvebook_tools::canvas::{AxisEndpointKind, AxisKind};
    let (doc, graph) = dual_y_graph()?;
    let scene = compile_graph(&graph, &doc).map_err(|e| format!("{e}"))?;
    let (rx, by) = (scene.plot_rect_pt.right(), scene.plot_rect_pt.bottom());
    let hit = |x: f64, y: f64| hit_test_graph(&scene, &graph.spec, PointPt::new(x, y), 4.0);
    assert_eq!(hit(rx, by - 4.0), Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::Y2, end: AxisEndpointKind::Min }));
    assert_eq!(hit(rx - 4.0, by), Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::X, end: AxisEndpointKind::Max }));
    assert_eq!(hit(rx, by), Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::X, end: AxisEndpointKind::Max }));
    Ok(())
}

#[test]
fn issue_cb959_comparison_bracket_intent_carries_exactly_one_bracket() {
    use curvebook_doc::{BracketStyle, PairwiseBracketSpec};
    let spec = PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-1"),
        group_a: 0,
        group_b: 2,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 9.0,
        bracket_step_pt: Some(12.0),
        cells: None,
    };
    let intent = curvebook_tools::canvas::build_add_comparison_brackets_intent(&SheetId::new("g"), &spec);
    assert_eq!(intent.command_id, "graph.addComparisonBrackets");
    assert_eq!(intent.params["sheet_id"], "g");
    assert_eq!(intent.params["result_sheet_id"], "res-1");
    assert_eq!(intent.params["group_b"], 2);
}

#[test]
fn issue_cb960_visible_window_keeps_highlight_when_endpoint_is_out_of_bounds() -> TestRes {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).map_err(|e| format!("{e}"))?;
    for r in 0..3 {
        xy.x_cells[r] = vec![Cell::number(r as f64)];
    }
    let sheet = DataSheet::new("ds-sel", "Sel", TableArchetype::Xy(xy)).map_err(|e| format!("{e}"))?;
    let mut grid = GridToolState::default();
    grid.select_single(GridCellCoord::new(0, 0, 0));
    // Column 9 no longer exists (e.g. deleted trailing column); the selection must still highlight what remains.
    grid.extend_selection(GridCellCoord::new(1, 9, 0));
    let frame = grid.format_visible_window(&sheet);
    assert!(frame.cells.iter().any(|c| c.is_selected), "selection highlight vanished for out-of-bounds endpoint");
    Ok(())
}

#[test]
fn canvas_viewport_transforms_pan_zoom_and_bracket_cancel() {
    let mut canvas = CanvasToolState::default();
    canvas.set_zoom(2.0);
    canvas.pan_by(30.0, -15.0);
    assert_eq!(canvas.pan_pt, PointPt::new(30.0, -15.0));

    // Non-finite pan deltas are ignored.
    canvas.pan_by(f64::NAN, f64::INFINITY);
    assert_eq!(canvas.pan_pt, PointPt::new(30.0, -15.0));

    // scene_to_screen and screen_to_scene are exact inverses.
    let scene_pt = PointPt::new(12.5, 40.0);
    let screen_pt = canvas.scene_to_screen(scene_pt);
    assert!((screen_pt.x - 55.0).abs() < 1e-12);
    assert!((screen_pt.y - 65.0).abs() < 1e-12);
    let roundtrip = canvas.screen_to_scene(screen_pt);
    assert!((roundtrip.x - scene_pt.x).abs() < 1e-12);
    assert!((roundtrip.y - scene_pt.y).abs() < 1e-12);

    // scene_rect_to_screen transforms origin and scales dimensions by zoom.
    let rect_screen = canvas.scene_rect_to_screen(curvebook_chart::RectPt::new(10.0, 20.0, 50.0, 25.0));
    assert!((rect_screen.x - 50.0).abs() < 1e-12);
    assert!((rect_screen.y - 25.0).abs() < 1e-12);
    assert!((rect_screen.width - 100.0).abs() < 1e-12);
    assert!((rect_screen.height - 50.0).abs() < 1e-12);

    // zoom_by_at scales zoom while pinning the anchor screen point to the same scene point.
    let anchor = PointPt::new(100.0, 80.0);
    let scene_before = canvas.screen_to_scene(anchor);
    canvas.zoom_by_at(1.5, anchor);
    assert!((canvas.zoom - 3.0).abs() < 1e-12);
    let scene_after = canvas.screen_to_scene(anchor);
    assert!((scene_before.x - scene_after.x).abs() < 1e-9);
    assert!((scene_before.y - scene_after.y).abs() < 1e-9);

    // Invalid zoom_by_at inputs leave state unchanged.
    let prev_zoom = canvas.zoom;
    let prev_pan = canvas.pan_pt;
    canvas.zoom_by_at(0.0, anchor);
    canvas.zoom_by_at(f64::NAN, anchor);
    canvas.zoom_by_at(2.0, PointPt::new(f64::INFINITY, 10.0));
    assert_eq!(canvas.zoom, prev_zoom);
    assert_eq!(canvas.pan_pt, prev_pan);

    // cancel_bracket clears an armed first-click anchor so the next click re-arms instead of committing.
    let sheet_id = SheetId::new("g-1");
    let first = BracketAnchor { pt: PointPt::new(20.0, 50.0), group_index: Some(0), data_value: None, result_sheet_id: Some(SheetId::new("r-1")) };
    let second = BracketAnchor { pt: PointPt::new(80.0, 50.0), group_index: Some(1), data_value: None, result_sheet_id: Some(SheetId::new("r-1")) };
    assert!(canvas.click_bracket(&sheet_id, first, BracketLabelMode::NumericPOrQ).is_none());
    assert!(canvas.pending_bracket_start.is_some());
    canvas.cancel_bracket();
    assert!(canvas.pending_bracket_start.is_none());
    assert!(canvas.click_bracket(&sheet_id, second, BracketLabelMode::NumericPOrQ).is_none());
    assert!(canvas.pending_bracket_start.is_some());
}

#[test]
fn grid_drain_intents_returns_queued_intents_in_fifo_order_and_empties_queue() -> TestRes {
    let grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).map_err(|e| format!("{e}"))?;
    let ds = DataSheet::new("grp-drain", "Grouped", TableArchetype::Grouped(grp)).map_err(|e| format!("{e}"))?;
    let mut grid = GridToolState::default();
    grid.select_single(GridCellCoord::new(0, 0, 0));
    grid.extend_selection(GridCellCoord::new(0, 1, 1));
    let emitted = grid.emit_exclude_selection_intents_for_sheet(&ds, true);
    assert_eq!(emitted.len(), 2);

    let drained = grid.drain_intents();
    assert_eq!(drained, emitted);
    assert!(grid.drain_intents().is_empty());
    Ok(())
}
