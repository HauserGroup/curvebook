//! Integration tests for Package D:
//! - Protrusions-based multi-panel grid layout solver (`Protrusions`, core `plot_rect` alignment,
//!   `tell_width`/`tell_height`, separate row/column gutters, `tight_fit` canvas sizing, `F6.3`, `F6.6`)
//! - Shared & merged page-level `Legend` (`merge` + `unique` building on `F6.4`, composite swatches
//!   combining scatter + fit curve + CI band, and `LegacyV1` preservation `F2.11`).

use curvebook_chart::scales::LegendEntry;
use curvebook_chart::scene::{ChartScene, PathCmd, ScenePrimitive};
use curvebook_chart::{compile_graph, compile_layout, merge_and_dedupe_legend_entries, preflight_check_scene};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AspectMode, AxisSlot, AxisSpec, Cell, ColorChannelMapping, ConstantValue, CurveSamplePoint, DataSheet,
    FigureStyleProfile, FittedCurveOverlay, GraphSheet, GraphicalDataObject, GridPanelPlacement, InfoSheet, JournalWidthPreset, LayoutItem,
    LayoutSheet, LayoutSpec, LegendMode, LinearRegressionSpec, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode,
    PageOrientation, PhysicalUnit, ProjectDocument, ProtrusionGridSpec, Protrusions, RectPt as DocRectPt, RegressionOverlaySpec, ReplicateLineMode,
    ResultSheet, ResultStatus, SharedLegendPosition, SharedLegendSpec, SheetId, SizeChannelMapping, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_palette::{ColorRamp, ColormapId, LineDashStyle, MarkerShape, MarkerStyle, Rgba8};
use curvebook_text::SpanWeight;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn make_xy_panel_doc(prefix: &str, col_titles: &[&str], y_scale: f64, with_fit: bool) -> TestResult<(DataSheet, GraphSheet, Option<ResultSheet>)> {
    let mut xy = XyTable::new(SubcolumnMode::Single, col_titles.len(), 4)?;
    for (c, title) in col_titles.iter().enumerate() {
        xy.data_sets[c].title = (*title).to_owned();
    }
    for (r, x_row) in xy.x_cells.iter_mut().enumerate() {
        let x = (r + 1) as f64;
        x_row[0] = Cell::number(x);
        for (c, ds) in xy.data_sets.iter_mut().enumerate() {
            ds.cells[r][0] = Cell::number(x * y_scale * ((c + 1) as f64));
        }
    }
    let ds = DataSheet::new(SheetId::new(format!("ds-{prefix}")), format!("Data {prefix}"), TableArchetype::Xy(xy))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{prefix}")), &ds)?;
    gs.initialized = true;
    gs.spec.x_axis = AxisSpec::linear("Time (min)");
    gs.spec.y_axis = AxisSpec::linear("Response (AU)");
    gs.spec.legend.mode = LegendMode::LegendOnly;

    let mut res_opt = None;
    if with_fit {
        let res_id = SheetId::new(format!("res-{prefix}"));
        let aspec = AnalysisSpec::new(res_id.clone(), ds.id.clone(), AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
        let mut res = ResultSheet::new(aspec)?;
        res.status = ResultStatus::UpToDate;
        for c in 0..col_titles.len() {
            let slope = y_scale * ((c + 1) as f64);
            let pts: Vec<CurveSamplePoint> = (1..=4)
                .map(|i| {
                    let xv = i as f64;
                    let yv = xv * slope;
                    CurveSamplePoint {
                        x: xv,
                        y: yv,
                        ci_lower: Some(yv - 0.5 * slope),
                        ci_upper: Some(yv + 0.5 * slope),
                        pred_lower: None,
                        pred_upper: None,
                    }
                })
                .collect();
            res.fitted_curves.push(FittedCurveOverlay {
                data_set_index: c,
                equation_id: String::from("Linear"),
                points: pts,
                converged: true,
                ambiguous: false,
            });
            if let Some(s) = gs.spec.series.get_mut(c) {
                s.regression_overlay = Some(RegressionOverlaySpec {
                    result_sheet_id: res_id.clone(),
                    sample_segments: 256,
                    show_confidence_band: true,
                    show_prediction_band: false,
                    shaded_ribbon: true,
                });
            }
        }
        res_opt = Some(res);
    }
    Ok((ds, gs, res_opt))
}

fn find_plot_frames_in_layout(scene: &ChartScene) -> Vec<(f64, f64, f64, f64)> {
    // Detect each panel's L-frame spines: a vertical line segment of length > 30pt and a matching
    // horizontal line segment meeting at (x0, y_bottom).
    let mut verticals = Vec::new();
    let mut horizontals = Vec::new();
    for p in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: None } = p
            && st.color == Rgba8::BLACK
            && path.commands.len() == 2
            && let (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) = (path.commands.first(), path.commands.get(1))
        {
            if (a.x - b.x).abs() < 1e-4 && (b.y - a.y).abs() > 30.0 {
                verticals.push((a.x, a.y.min(b.y), a.y.max(b.y), st.width_pt));
            } else if (a.y - b.y).abs() < 1e-4 && (b.x - a.x).abs() > 30.0 {
                horizontals.push((a.y, a.x.min(b.x), a.x.max(b.x)));
            }
        }
    }
    let mut frames = Vec::new();
    for &(vx, vy0, vy1, vw) in &verticals {
        if let Some(&(_, _, hx1)) = horizontals.iter().find(|&&(hy, hx0, _)| (hy - vy1).abs() < 0.5 && (hx0 - vx).abs() <= 0.5 * vw + 1e-4) {
            frames.push((vx, vy0, hx1 - vx, vy1 - vy0));
        }
    }
    frames.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.total_cmp(&b.0)));
    frames
}

#[test]
fn protrusion_grid_aligns_core_plot_rects_despite_wide_ticks_and_colorbar_f6_3() -> TestResult {
    let mut doc = ProjectDocument::default();
    // p00: narrow Y ticks (1..4)
    let (d00, g00, _) = make_xy_panel_doc("p00", &["A"], 1.0, false)?;
    // p10: wide Y ticks (100,000..400,000) + two-line Y title + rotated X ticks
    let (d10, mut g10, _) = make_xy_panel_doc("p10", &["A"], 100_000.0, false)?;
    g10.spec.y_axis.title = String::from("Signal Intensity\n(counts/sec)");
    g10.spec.x_axis.tick_angle_deg = -45.0;
    // p01: Multivariate continuous bubble scatter WITH wide right colorbar
    let mut mv = MultipleVariablesTable::new(3, 4)?;
    mv.variables[0].title = String::from("X");
    mv.variables[1].title = String::from("Y");
    mv.variables[2].title = String::from("Intensity");
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
        mv.variables[1].cells[r] = Cell::number((r + 1) as f64 * 2.0);
        mv.variables[2].cells[r] = Cell::number((r + 1) as f64 * 10.0);
    }
    let d01 = DataSheet::new(SheetId::new("ds-p01"), "MV", TableArchetype::MultipleVariables(mv))?;
    let mut g01 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-p01"), &d01)?;
    g01.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(2, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None),
        size: SizeChannelMapping::Constant { radius_pt: 4.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    // p11: simple XY without colorbar or legend
    let (d11, mut g11, _) = make_xy_panel_doc("p11", &["A"], 2.0, false)?;
    g11.spec.legend.visible = false;

    for ds in [d00, d10, d01, d11] {
        doc.add_data_sheet(ds)?;
    }
    for gs in [&g00, &g10, &g01, &g11] {
        doc.add_graph_sheet(gs.clone())?;
    }

    // Confirm standalone sub-scenes have very different plot_rect widths/origins before layout!
    let sc00 = compile_graph(&g00, &doc)?;
    let sc10 = compile_graph(&g10, &doc)?;
    let sc01 = compile_graph(&g01, &doc)?;
    let sc11 = compile_graph(&g11, &doc)?;
    assert!(sc10.plot_rect_pt.x > sc00.plot_rect_pt.x + 5.0);
    assert!(sc01.plot_rect_pt.width + 20.0 < sc11.plot_rect_pt.width);

    let mut lspec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    lspec.grid_template = Some((2, 2));
    lspec.protrusion_grid = ProtrusionGridSpec {
        enabled: true,
        col_gap_pt: Some(12.0),
        row_gap_pt: Some(8.0),
        page_margins_pt: Protrusions::uniform(12.0),
        default_tell_width: false,
        default_tell_height: false,
        tight_fit: false,
        placements: vec![
            GridPanelPlacement::new("p00", 0, 0).with_tell(false, false),
            GridPanelPlacement::new("p01", 0, 1).with_tell(false, false),
            GridPanelPlacement::new("p10", 1, 0).with_tell(false, false),
            GridPanelPlacement::new("p11", 1, 1).with_tell(false, false),
        ],
    };
    let dummy_bounds = DocRectPt::new(0.0, 0.0, 200.0, 140.0);
    lspec.items = vec![
        LayoutItem::LiveGraph {
            id: String::from("p00"),
            graph_sheet_id: g00.id,
            bounds_pt: dummy_bounds,
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveGraph {
            id: String::from("p01"),
            graph_sheet_id: g01.id,
            bounds_pt: dummy_bounds,
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveGraph {
            id: String::from("p10"),
            graph_sheet_id: g10.id,
            bounds_pt: dummy_bounds,
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveGraph {
            id: String::from("p11"),
            graph_sheet_id: g11.id,
            bounds_pt: dummy_bounds,
            scale_percent: 100.0,
            badge_override: None,
        },
    ];
    let layout = LayoutSheet::new(SheetId::new("lay-prot"), "Protrusions Grid", lspec)?;
    let page = compile_layout(&layout, &doc)?;

    let frames = find_plot_frames_in_layout(&page);
    assert_eq!(frames.len(), 4, "expected 4 panel frames, got {frames:?}");
    let [f00, f01, f10, f11] = [frames[0], frames[1], frames[2], frames[3]];

    // Core plot_rect left edges align down each column!
    assert!((f00.0 - f10.0).abs() < 1e-4, "col 0 plot_rect.x misaligned: {} vs {}", f00.0, f10.0);
    assert!((f01.0 - f11.0).abs() < 1e-4, "col 1 plot_rect.x misaligned: {} vs {}", f01.0, f11.0);
    // Core plot_rect top edges align across each row!
    assert!((f00.1 - f01.1).abs() < 1e-4, "row 0 plot_rect.y misaligned: {} vs {}", f00.1, f01.1);
    assert!((f10.1 - f11.1).abs() < 1e-4, "row 1 plot_rect.y misaligned: {} vs {}", f10.1, f11.1);
    // All 4 panels share identical plot_rect width and height (colorbar & wide ticks sit in gutters!).
    assert!((f00.2 - f10.2).abs() < 1e-4 && (f01.2 - f11.2).abs() < 1e-4 && (f00.2 - f01.2).abs() < 1e-4, "widths differ: {frames:?}");
    assert!((f00.3 - f01.3).abs() < 1e-4 && (f10.3 - f11.3).abs() < 1e-4 && (f00.3 - f10.3).abs() < 1e-4, "heights differ: {frames:?}");

    // Panel badges A, B, C, D align at uniform row Y / col X offsets.
    let badges: Vec<(String, f64, f64)> = page
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.spans.iter().any(|s| s.weight == SpanWeight::Bold) => {
                Some((t.rich.plain_text(), t.anchor_pt.x, t.anchor_pt.y))
            }
            _ => None,
        })
        .collect();
    assert_eq!(badges.len(), 4, "expected 4 panel badges, got {badges:?}");
    assert!((badges[0].1 - badges[2].1).abs() < 1e-4, "col 0 badges X mismatch: {badges:?}");
    assert!((badges[1].1 - badges[3].1).abs() < 1e-4, "col 1 badges X mismatch: {badges:?}");
    assert!((badges[0].2 - badges[1].2).abs() < 1e-4, "row 0 badges Y mismatch: {badges:?}");
    assert!((badges[2].2 - badges[3].2).abs() < 1e-4, "row 1 badges Y mismatch: {badges:?}");

    Ok(())
}

#[test]
fn protrusion_grid_tight_fit_tell_width_tell_height_and_linked_f6_6() -> TestResult {
    let mut doc = ProjectDocument::default();
    let mut g_ids = Vec::new();
    for i in 0..4 {
        let (ds, gs, _) = make_xy_panel_doc(&format!("tf{i}"), &["Ctrl"], (i + 1) as f64, false)?;
        g_ids.push(gs.id.clone());
        doc.add_data_sheet(ds)?;
        doc.add_graph_sheet(gs)?;
    }
    doc.axis_link_groups.push(curvebook_doc::AxisLinkGroup {
        id: String::from("lx"),
        name: String::from("X"),
        axis_slot: AxisSlot::X,
        members: g_ids.clone(),
        manual_limits: None,
    });
    doc.axis_link_groups.push(curvebook_doc::AxisLinkGroup {
        id: String::from("ly"),
        name: String::from("Y"),
        axis_slot: AxisSlot::Y,
        members: g_ids.clone(),
        manual_limits: None,
    });

    let make_spec = |share_labels: bool, tight_fit: bool| -> LayoutSpec {
        let mut spec = LayoutSpec::from_preset(JournalWidthPreset::A4Portrait);
        spec.grid_template = Some((2, 2));
        spec.share_linked_grid_labels = share_labels;
        spec.protrusion_grid = ProtrusionGridSpec {
            enabled: true,
            col_gap_pt: Some(6.0),
            row_gap_pt: Some(12.0),
            page_margins_pt: Protrusions::uniform(10.0),
            default_tell_width: true,
            default_tell_height: true,
            tight_fit,
            placements: vec![
                GridPanelPlacement::new("p0", 0, 0),
                GridPanelPlacement::new("p1", 0, 1),
                GridPanelPlacement::new("p2", 1, 0),
                GridPanelPlacement::new("p3", 1, 1),
            ],
        };
        let b = DocRectPt::new(0.0, 0.0, 200.0, 150.0);
        spec.items = g_ids
            .iter()
            .enumerate()
            .map(|(i, gid)| LayoutItem::LiveGraph {
                id: format!("p{i}"),
                graph_sheet_id: gid.clone(),
                bounds_pt: b,
                scale_percent: 100.0,
                badge_override: None,
            })
            .collect();
        spec
    };

    // 1. tight_fit shrinks oversized A4 canvas down tightly around the 2x2 grid.
    let lay_unshared = LayoutSheet::new(SheetId::new("l-tf-unshared"), "Tight Unshared", make_spec(false, true))?;
    let sc_unshared = compile_layout(&lay_unshared, &doc)?;
    assert!(
        sc_unshared.width_pt < 560.0 && sc_unshared.height_pt < 500.0,
        "tight_fit should shrink A4 canvas: {}x{}",
        sc_unshared.width_pt,
        sc_unshared.height_pt
    );

    // 2. Enabling F6.6 inner-label suppression shrinks the inner protrusion gutters -> smaller tight_fit canvas,
    // while keeping core plot_rect sizes unchanged!
    let lay_shared = LayoutSheet::new(SheetId::new("l-tf-shared"), "Tight Shared", make_spec(true, true))?;
    let sc_shared = compile_layout(&lay_shared, &doc)?;
    assert!(
        sc_shared.width_pt < sc_unshared.width_pt - 10.0,
        "expected narrower tight_fit canvas after dropping inner Y labels: {} vs {}",
        sc_shared.width_pt,
        sc_unshared.width_pt
    );
    assert!(
        sc_shared.height_pt < sc_unshared.height_pt - 10.0,
        "expected shorter tight_fit canvas after dropping inner X labels: {} vs {}",
        sc_shared.height_pt,
        sc_unshared.height_pt
    );

    let frames_unshared = find_plot_frames_in_layout(&sc_unshared);
    let frames_shared = find_plot_frames_in_layout(&sc_shared);
    assert_eq!(frames_unshared.len(), 4);
    assert_eq!(frames_shared.len(), 4);
    for (a, b) in frames_unshared.iter().zip(&frames_shared) {
        assert!((a.2 - b.2).abs() < 1e-4 && (a.3 - b.3).abs() < 1e-4, "plot_rect size shifted after F6.6 suppression: {a:?} vs {b:?}");
    }

    // 3. tell_width = true on col 0 + tell_width = false on col 1 inside fixed page: col 1 absorbs remaining width.
    let mut asym_spec = make_spec(false, false);
    asym_spec.orientation = curvebook_doc::PageOrientation::Landscape;
    asym_spec.width = 620.0;
    asym_spec.height = 460.0;
    asym_spec.unit = curvebook_doc::PhysicalUnit::Points;
    asym_spec.protrusion_grid.placements = vec![
        GridPanelPlacement::new("p0", 0, 0).with_tell(true, true),
        GridPanelPlacement::new("p1", 0, 1).with_tell(false, true),
        GridPanelPlacement::new("p2", 1, 0).with_tell(true, false),
        GridPanelPlacement::new("p3", 1, 1).with_tell(false, false),
    ];
    let lay_asym = LayoutSheet::new(SheetId::new("l-asym"), "Asym Tell", asym_spec)?;
    let sc_asym = compile_layout(&lay_asym, &doc)?;
    let asym_frames = find_plot_frames_in_layout(&sc_asym);
    assert_eq!(asym_frames.len(), 4);
    // Col 0 kept smaller intrinsic tell_width; col 1 stretched to fill remaining width!
    assert!(asym_frames[1].2 > asym_frames[0].2 + 10.0, "tell_width=false col should expand: {asym_frames:?}");
    // Row 0 kept smaller intrinsic tell_height; row 1 stretched to fill remaining height!
    assert!(asym_frames[2].3 > asym_frames[0].3 + 10.0, "tell_height=false row should expand: {asym_frames:?}");

    let issues = preflight_check_scene(&sc_shared);
    assert!(
        !issues.iter().any(|i| i.code == "text_outside_canvas" || i.code == "path_outside_canvas"),
        "unexpected preflight clipping issues: {issues:?}"
    );
    Ok(())
}

#[test]
fn shared_legend_merges_multilayer_composite_swatches_and_deduplicates_across_panels() -> TestResult {
    // 1. Direct merge_and_dedupe_legend_entries check: scatter + fit curve + CI band -> 1 composite swatch.
    let c_drug = Rgba8::rgb(0, 114, 178);
    let c_ctrl = Rgba8::rgb(213, 94, 0);
    let raw = vec![
        LegendEntry::marker(
            String::from("Drug A"),
            MarkerStyle { shape: MarkerShape::Square, fill_color: c_drug, stroke_color: c_drug, ..MarkerStyle::default() },
        ),
        LegendEntry::line(String::from("Drug A"), c_drug, LineDashStyle::Solid),
        LegendEntry::ci_band(String::from("Drug A"), c_drug.with_alpha(68), None),
        LegendEntry::marker(
            String::from("Control"),
            MarkerStyle { shape: MarkerShape::Circle, fill_color: c_ctrl, stroke_color: c_ctrl, ..MarkerStyle::default() },
        ),
        LegendEntry::marker(
            String::from("Drug A"),
            MarkerStyle { shape: MarkerShape::Square, fill_color: c_drug, stroke_color: c_drug, ..MarkerStyle::default() },
        ),
    ];
    let merged_unique = merge_and_dedupe_legend_entries(&raw, true, true);
    assert_eq!(merged_unique.len(), 2, "expected 2 merged+unique entries, got {merged_unique:?}");
    let drug = &merged_unique[0];
    assert_eq!(drug.label, "Drug A");
    assert_eq!(drug.marker_shape, Some(MarkerShape::Square));
    assert_eq!(drug.dash_style, Some(LineDashStyle::Solid));
    assert_eq!(drug.band_color, Some(c_drug.with_alpha(68)));

    let unmerged_unique = merge_and_dedupe_legend_entries(&raw, false, true);
    assert_eq!(unmerged_unique.len(), 4, "unique without merge should keep distinct layers");

    // 2. Full layout page: Panel 1 has ["Control", "Drug"] scatter, Panel 2 has ["Drug", "Control", "Vehicle"]
    // with fit curve + CI band on Drug & Vehicle -> F6.4 unifies colours/markers, SharedLegend merges + deduplicates!
    let mut doc = ProjectDocument::default();
    let (d1, g1, _) = make_xy_panel_doc("s1", &["Control", "Drug"], 1.0, false)?;
    let (d2, mut g2, r2) = make_xy_panel_doc("s2", &["Drug", "Control", "Vehicle"], 2.0, true)?;
    // Strip marker from g2's "Drug" series (index 0) so Panel 1 supplies scatter and Panel 2 supplies fit+CI!
    if let Some(s) = g2.spec.series.get_mut(0) {
        s.gdo = GraphicalDataObject::ScatterAndLine { marker: None, line: None, area_fill: None, replicate_lines: ReplicateLineMode::SummaryCenter };
        s.show_raw_data = false;
    }
    doc.add_data_sheet(d1)?;
    doc.add_data_sheet(d2)?;
    if let Some(res) = r2 {
        doc.add_result_sheet(res)?;
    }
    doc.add_graph_sheet(g1.clone())?;
    doc.add_graph_sheet(g2.clone())?;

    let mut lspec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    lspec.grid_template = Some((1, 2));
    lspec.protrusion_grid = ProtrusionGridSpec {
        enabled: true,
        col_gap_pt: Some(12.0),
        row_gap_pt: Some(12.0),
        page_margins_pt: Protrusions::uniform(12.0),
        default_tell_width: false,
        default_tell_height: false,
        tight_fit: true,
        placements: vec![GridPanelPlacement::new("p1", 0, 0), GridPanelPlacement::new("p2", 0, 1)],
    };
    lspec.shared_legend = SharedLegendSpec {
        enabled: true,
        merge: true,
        unique: true,
        position: SharedLegendPosition::Right,
        explicit_position_pt: None,
        bordered: true,
        title: Some(String::from("Group")),
        max_cols: None,
        tell_size: true,
    };
    let b = DocRectPt::new(0.0, 0.0, 220.0, 160.0);
    lspec.items = vec![
        LayoutItem::LiveGraph { id: String::from("p1"), graph_sheet_id: g1.id, bounds_pt: b, scale_percent: 100.0, badge_override: None },
        LayoutItem::LiveGraph { id: String::from("p2"), graph_sheet_id: g2.id, bounds_pt: b, scale_percent: 100.0, badge_override: None },
    ];
    let layout = LayoutSheet::new(SheetId::new("lay-shared-leg"), "Shared Legend", lspec.clone())?;
    let page = compile_layout(&layout, &doc)?;

    let count_text = |sc: &ChartScene, lbl: &str| -> usize {
        sc.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == lbl)).count()
    };
    assert_eq!(count_text(&page, "Control"), 1, "Control should appear once in shared legend");
    assert_eq!(count_text(&page, "Drug"), 1, "Drug should be merged + deduplicated to once in shared legend");
    assert_eq!(count_text(&page, "Vehicle"), 1, "Vehicle should appear once in shared legend");
    assert_eq!(count_text(&page, "Group"), 1, "shared legend title should appear once");

    // Verify a translucent band swatch rect exists in the shared legend region (to the right of panel 2).
    let frames = find_plot_frames_in_layout(&page);
    assert_eq!(frames.len(), 2);
    let p2_right = frames[1].0 + frames[1].2;
    let has_composite_band_in_legend = page.primitives.iter().any(|p| match p {
        ScenePrimitive::Path { path, fill: Some(f), stroke: None, .. } if f.color.a > 0 && f.color.a < 200 => {
            path.commands.iter().any(|c| matches!(c, PathCmd::MoveTo(pt) if pt.x > p2_right))
        }
        _ => false,
    });
    assert!(has_composite_band_in_legend, "expected composite CI band fill inside shared legend swatch");

    // LegacyV1 layout preserves per-panel behavior and ignores protrusion_grid / shared_legend (F2.11).
    let mut legacy_spec = lspec.clone();
    legacy_spec.style_profile = FigureStyleProfile::LegacyV1;
    let legacy_lay = LayoutSheet::new(SheetId::new("lay-leg"), "Legacy", legacy_spec)?;
    let legacy_page = compile_layout(&legacy_lay, &doc)?;
    assert_eq!(count_text(&legacy_page, "Group"), 0, "LegacyV1 must ignore shared_legend");
    assert!(count_text(&legacy_page, "Control") >= 2, "LegacyV1 must keep per-panel legends");

    // Bottom-docked shared legend + edge labels + separate gutters + tight_fit.
    let mut bottom_spec = lspec;
    bottom_spec.col_labels = vec![String::from("Cohort 1"), String::from("Cohort 2")];
    bottom_spec.row_labels = vec![String::from("Assay")];
    bottom_spec.protrusion_grid.col_gap_pt = Some(4.0);
    bottom_spec.protrusion_grid.row_gap_pt = Some(16.0);
    bottom_spec.shared_legend.position = SharedLegendPosition::Bottom;
    bottom_spec.shared_legend.max_cols = Some(3);
    let bottom_lay = LayoutSheet::new(SheetId::new("lay-bottom"), "Bottom Shared", bottom_spec)?;
    let bottom_page = compile_layout(&bottom_lay, &doc)?;
    assert_eq!(count_text(&bottom_page, "Control"), 1);
    assert_eq!(count_text(&bottom_page, "Drug"), 1);
    assert_eq!(count_text(&bottom_page, "Vehicle"), 1);
    assert_eq!(count_text(&bottom_page, "Cohort 1"), 1);
    assert_eq!(count_text(&bottom_page, "Assay"), 1);
    let bottom_issues = preflight_check_scene(&bottom_page);
    assert!(
        !bottom_issues.iter().any(|i| i.code == "text_outside_canvas" || i.code == "path_outside_canvas"),
        "bottom shared legend clipped: {bottom_issues:?}"
    );

    Ok(())
}

#[test]
fn protrusion_grid_handles_empty_items_spanning_panel_and_unmerged_legend_modes() -> TestResult {
    // 1. Empty layout with protrusion_grid + tight_fit compiles cleanly without panic or OOB.
    let doc = ProjectDocument::default();
    let mut empty_spec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    empty_spec.protrusion_grid = ProtrusionGridSpec {
        enabled: true,
        tight_fit: true,
        page_margins_pt: Protrusions::new(-5.0, f64::NAN, 10.0, 10.0),
        ..ProtrusionGridSpec::default()
    };
    assert_eq!(empty_spec.protrusion_grid.page_margins_pt, Protrusions::new(0.0, 0.0, 10.0, 10.0));
    let empty_lay = LayoutSheet::new(SheetId::new("lay-empty"), "Empty Grid", empty_spec)?;
    let empty_sc = compile_layout(&empty_lay, &doc)?;
    assert!(empty_sc.width_pt >= 1.0 && empty_sc.height_pt >= 1.0);

    // 2. merge=false, unique=false preserves duplicate entries verbatim.
    let c = Rgba8::rgb(0, 114, 178);
    let entries = vec![
        LegendEntry::marker(String::from("A"), MarkerStyle { fill_color: c, stroke_color: c, ..MarkerStyle::default() }),
        LegendEntry::marker(String::from("A"), MarkerStyle { fill_color: c, stroke_color: c, ..MarkerStyle::default() }),
    ];
    assert_eq!(merge_and_dedupe_legend_entries(&entries, false, false).len(), 2);
    assert_eq!(merge_and_dedupe_legend_entries(&entries, false, true).len(), 1);

    // 3. Spanning panel across 2 columns aligns outer edges with row below.
    let mut doc2 = ProjectDocument::default();
    let (d0, g0, _) = make_xy_panel_doc("sp0", &["S"], 1.0, false)?;
    let (d1, g1, _) = make_xy_panel_doc("sp1", &["S"], 2.0, false)?;
    let (d2, g2, _) = make_xy_panel_doc("sp2", &["S"], 3.0, false)?;
    for d in [d0, d1, d2] {
        doc2.add_data_sheet(d)?;
    }
    for g in [&g0, &g1, &g2] {
        doc2.add_graph_sheet(g.clone())?;
    }
    let mut span_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    span_spec.protrusion_grid = ProtrusionGridSpec {
        enabled: true,
        col_gap_pt: Some(8.0),
        row_gap_pt: Some(12.0),
        page_margins_pt: Protrusions::uniform(12.0),
        default_tell_width: false,
        default_tell_height: false,
        tight_fit: false,
        placements: vec![
            GridPanelPlacement::new("top-span", 0, 0).with_span(1, 2).with_tell(false, false),
            GridPanelPlacement::new("bot-left", 1, 0).with_tell(false, false),
            GridPanelPlacement::new("bot-right", 1, 1).with_tell(false, false),
        ],
    };
    let b = DocRectPt::new(0.0, 0.0, 180.0, 120.0);
    span_spec.items = vec![
        LayoutItem::LiveGraph { id: String::from("top-span"), graph_sheet_id: g0.id, bounds_pt: b, scale_percent: 100.0, badge_override: None },
        LayoutItem::LiveGraph { id: String::from("bot-left"), graph_sheet_id: g1.id, bounds_pt: b, scale_percent: 100.0, badge_override: None },
        LayoutItem::LiveGraph { id: String::from("bot-right"), graph_sheet_id: g2.id, bounds_pt: b, scale_percent: 100.0, badge_override: None },
    ];
    let span_lay = LayoutSheet::new(SheetId::new("lay-span"), "Span", span_spec)?;
    let span_sc = compile_layout(&span_lay, &doc2)?;
    let frames = find_plot_frames_in_layout(&span_sc);
    assert_eq!(frames.len(), 3, "expected 3 frames, got {frames:?}");
    let [top, bot_l, bot_r] = [frames[0], frames[1], frames[2]];
    assert!((top.0 - bot_l.0).abs() < 1e-4, "spanning panel left edge must align with bot-left: {frames:?}");
    assert!(((top.0 + top.2) - (bot_r.0 + bot_r.2)).abs() < 1e-4, "spanning panel right edge must align with bot-right: {frames:?}");
    Ok(())
}

#[test]
fn embedded_image_in_protrusion_grid_preserves_aspect_when_locked() -> TestResult {
    use curvebook_doc::{CropInsetsPt, ImageMimeKind, ProjectImageAsset, content_addressed_asset_id};
    use image::{DynamicImage, GrayImage, ImageFormat, Luma};
    use std::io::Cursor;

    let mut doc = ProjectDocument::default();
    let (d0, g0, _) = make_xy_panel_doc("imgp", &["S"], 1.0, false)?;
    doc.add_data_sheet(d0)?;
    doc.add_graph_sheet(g0.clone())?;

    let gray = GrayImage::from_pixel(40, 20, Luma([128]));
    let mut bytes = Vec::new();
    DynamicImage::ImageLuma8(gray).write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)?;
    let asset_id = content_addressed_asset_id(&bytes);
    doc.upsert_image_asset(ProjectImageAsset { asset_id: asset_id.clone(), media_type: ImageMimeKind::Png, pixel_size: (40, 20), bytes })?;

    let make_layout = |id: &str, lock_aspect_ratio: bool| -> TestResult<ChartScene> {
        let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
        spec.protrusion_grid = ProtrusionGridSpec {
            enabled: true,
            col_gap_pt: Some(8.0),
            row_gap_pt: Some(8.0),
            page_margins_pt: Protrusions::uniform(12.0),
            default_tell_width: false,
            default_tell_height: false,
            tight_fit: false,
            placements: vec![
                GridPanelPlacement::new("p0", 0, 0).with_tell(false, false),
                GridPanelPlacement::new("img0", 0, 1).with_tell(false, false),
            ],
        };
        spec.items = vec![
            LayoutItem::LiveGraph {
                id: String::from("p0"),
                graph_sheet_id: g0.id.clone(),
                bounds_pt: DocRectPt::new(0.0, 0.0, 180.0, 220.0),
                scale_percent: 100.0,
                badge_override: None,
            },
            LayoutItem::EmbeddedImage {
                id: String::from("img0"),
                asset_id: asset_id.clone(),
                bounds_pt: DocRectPt::new(0.0, 0.0, 200.0, 100.0),
                crop: CropInsetsPt::default(),
                rotation_deg: 0.0,
                lock_aspect_ratio,
                badge_override: None,
                border: None,
            },
        ];
        let lay = LayoutSheet::new(SheetId::new(id), "Image Grid", spec)?;
        Ok(compile_layout(&lay, &doc)?)
    };

    let locked_sc = make_layout("lay-locked", true)?;
    let locked_img = locked_sc
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::RasterImage(img) => Some(img.bounds_pt),
            _ => None,
        })
        .ok_or("missing RasterImage in locked grid")?;
    let locked_ratio = locked_img.width / locked_img.height;
    assert!((locked_ratio - 2.0).abs() < 1e-4, "locked image must preserve 2:1 aspect ratio, got {locked_img:?}");

    let free_sc = make_layout("lay-free", false)?;
    let free_img = free_sc
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::RasterImage(img) => Some(img.bounds_pt),
            _ => None,
        })
        .ok_or("missing RasterImage in unlocked grid")?;
    assert!(free_img.height > locked_img.height + 1.0, "unlocked image should fill tall cell ({free_img:?} vs {locked_img:?})");
    Ok(())
}

fn live_graph(id: &str, graph: &GraphSheet, bounds: DocRectPt) -> LayoutItem {
    LayoutItem::LiveGraph { id: id.to_owned(), graph_sheet_id: graph.id.clone(), bounds_pt: bounds, scale_percent: 100.0, badge_override: None }
}

fn grid_spec(placements: Vec<GridPanelPlacement>) -> ProtrusionGridSpec {
    ProtrusionGridSpec {
        enabled: true,
        col_gap_pt: Some(12.0),
        row_gap_pt: Some(8.0),
        page_margins_pt: Protrusions::uniform(12.0),
        default_tell_width: false,
        default_tell_height: false,
        tight_fit: false,
        placements,
    }
}

#[test]
fn protrusion_grid_plot_rect_wins_over_panel_aspect_mode() -> TestResult {
    let mut doc = ProjectDocument::default();
    let (d0, g0, _) = make_xy_panel_doc("asp0", &["A"], 1.0, false)?;
    let (d1, mut g1, _) = make_xy_panel_doc("asp1", &["A"], 1.0, false)?;
    // A tall fixed aspect would shrink the pinned grid rectangle and break column/row alignment.
    g1.spec.aspect_mode = AspectMode::Fixed(0.3);
    for d in [d0, d1] {
        doc.add_data_sheet(d)?;
    }
    for g in [&g0, &g1] {
        doc.add_graph_sheet(g.clone())?;
    }
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    spec.protrusion_grid = grid_spec(vec![
        GridPanelPlacement::new("left", 0, 0).with_tell(false, false),
        GridPanelPlacement::new("right", 0, 1).with_tell(false, false),
    ]);
    let b = DocRectPt::new(0.0, 0.0, 200.0, 140.0);
    spec.items = vec![live_graph("left", &g0, b), live_graph("right", &g1, b)];
    let page = compile_layout(&LayoutSheet::new(SheetId::new("lay-aspect"), "Aspect", spec)?, &doc)?;
    let frames = find_plot_frames_in_layout(&page);
    assert_eq!(frames.len(), 2, "expected 2 frames, got {frames:?}");
    let (l, r) = (frames[0], frames[1]);
    assert!((l.1 - r.1).abs() < 1e-4 && (l.3 - r.3).abs() < 1e-4, "row alignment broken by aspect mode: {frames:?}");
    assert!((l.2 - r.2).abs() < 1e-4, "grid cell width must win over aspect shrink: {frames:?}");
    Ok(())
}

#[test]
fn protrusion_grid_auto_panels_skip_cells_claimed_by_explicit_placements() -> TestResult {
    let mut doc = ProjectDocument::default();
    let (d0, g0, _) = make_xy_panel_doc("col0", &["A"], 1.0, false)?;
    let (d1, g1, _) = make_xy_panel_doc("col1", &["A"], 2.0, false)?;
    for d in [d0, d1] {
        doc.add_data_sheet(d)?;
    }
    for g in [&g0, &g1] {
        doc.add_graph_sheet(g.clone())?;
    }
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    // Only "a" is placed explicitly, onto column 1: the cell the bounds-derived bands give "b".
    spec.protrusion_grid = grid_spec(vec![GridPanelPlacement::new("a", 0, 1).with_tell(false, false)]);
    spec.items = vec![live_graph("a", &g0, DocRectPt::new(0.0, 0.0, 200.0, 140.0)), live_graph("b", &g1, DocRectPt::new(220.0, 0.0, 200.0, 140.0))];
    let page = compile_layout(&LayoutSheet::new(SheetId::new("lay-collide"), "Collide", spec)?, &doc)?;
    let frames = find_plot_frames_in_layout(&page);
    assert_eq!(frames.len(), 2, "expected 2 frames, got {frames:?}");
    let (a, b) = (frames[0], frames[1]);
    let ow = (a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0);
    let oh = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
    assert!(ow <= 0.5 || oh <= 0.5, "auto-placed panel stacked onto an explicit placement: {frames:?}");
    Ok(())
}

#[test]
fn freeform_shared_legend_warns_when_it_must_cover_a_panel() -> TestResult {
    let mut doc = ProjectDocument::default();
    let (d, g, _) = make_xy_panel_doc("fl", &["Control", "Drug"], 1.0, false)?;
    doc.add_data_sheet(d)?;
    doc.add_graph_sheet(g.clone())?;
    let compile_with_width = |id: &str, panel_w: f64| -> TestResult<ChartScene> {
        let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
        spec.shared_legend = SharedLegendSpec { enabled: true, position: SharedLegendPosition::Right, ..SharedLegendSpec::default() };
        spec.items = vec![live_graph("p", &g, DocRectPt::new(0.0, 0.0, panel_w, 160.0))];
        Ok(compile_layout(&LayoutSheet::new(SheetId::new(id), "Freeform", spec)?, &doc)?)
    };
    let page_w = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm).page_size_pt().width;
    let overlapping = |sc: &ChartScene| sc.warnings.iter().filter(|w| w.code == "shared_legend_overlaps_panel").count();

    let full = compile_with_width("lay-full", page_w)?;
    assert_eq!(overlapping(&full), 1, "full-width panel leaves no room, so the legend overlap must be reported");
    assert!(preflight_check_scene(&full).iter().any(|i| i.code == "shared_legend_overlaps_panel"));

    let roomy = compile_with_width("lay-roomy", 0.5 * page_w)?;
    assert_eq!(overlapping(&roomy), 0, "legend beside a half-width panel must not warn");
    Ok(())
}

#[test]
fn protrusion_grid_rejects_invalid_coordinates_and_deduplicates_identical_panel_compiles() -> TestResult {
    let mut doc = ProjectDocument::default();
    let (d0, g0, _) = make_xy_panel_doc("pgv", &["S"], 1.0, false)?;
    doc.add_data_sheet(d0)?;
    doc.add_graph_sheet(g0.clone())?;

    // 1. Mutating protrusion_grid after construction with excessive row/col coordinates must fail cleanly via InvalidSpec.
    let mut invalid_spec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    invalid_spec.items = vec![live_graph("p0", &g0, DocRectPt::new(0.0, 0.0, 120.0, 90.0))];
    let mut invalid_lay = LayoutSheet::new(SheetId::new("lay-invalid-grid"), "Invalid Grid", invalid_spec)?;
    invalid_lay.spec.protrusion_grid = ProtrusionGridSpec {
        enabled: true,
        placements: vec![GridPanelPlacement::new("p0", curvebook_doc::MAX_LAYOUT_ITEMS + 5, 0)],
        ..ProtrusionGridSpec::default()
    };
    let err = compile_layout(&invalid_lay, &doc).expect_err("oversized grid coordinate must return Err(InvalidSpec)");
    assert!(matches!(err, curvebook_chart::ChartError::InvalidSpec { .. }), "expected InvalidSpec, got {err:?}");

    // 2. Repeated identical panels (same graph_sheet_id, cell rect, suppression) compile bit-identically with matching frames.
    let mut dup_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    dup_spec.protrusion_grid =
        grid_spec(vec![GridPanelPlacement::new("a", 0, 0).with_tell(false, false), GridPanelPlacement::new("b", 0, 1).with_tell(false, false)]);
    let b = DocRectPt::new(0.0, 0.0, 180.0, 120.0);
    dup_spec.items = vec![live_graph("a", &g0, b), live_graph("b", &g0, b)];
    let dup_lay = LayoutSheet::new(SheetId::new("lay-dup-panels"), "Dup Panels", dup_spec)?;
    let dup_sc = compile_layout(&dup_lay, &doc)?;
    let frames = find_plot_frames_in_layout(&dup_sc);
    assert_eq!(frames.len(), 2);
    assert!((frames[0].2 - frames[1].2).abs() < 1e-6 && (frames[0].3 - frames[1].3).abs() < 1e-6);
    Ok(())
}

#[test]
fn protrusion_grid_explicit_col_gap_overrides_gutter_while_none_inherits() -> TestResult {
    let mut doc = ProjectDocument::default();
    let (d0, g0, _) = make_xy_panel_doc("gg0", &["A"], 1.0, false)?;
    doc.add_data_sheet(d0)?;
    doc.add_graph_sheet(g0.clone())?;

    let make_gap = |override_gap: Option<f64>| -> TestResult<f64> {
        let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
        spec.col_gutter_pt = 4.0;
        spec.row_gutter_pt = 4.0;
        spec.protrusion_grid = ProtrusionGridSpec {
            enabled: true,
            col_gap_pt: override_gap,
            row_gap_pt: None,
            page_margins_pt: Protrusions::uniform(12.0),
            default_tell_width: false,
            default_tell_height: false,
            tight_fit: false,
            placements: vec![GridPanelPlacement::new("a", 0, 0).with_tell(false, false), GridPanelPlacement::new("b", 0, 1).with_tell(false, false)],
        };
        let b = DocRectPt::new(0.0, 0.0, 160.0, 110.0);
        spec.items = vec![live_graph("a", &g0, b), live_graph("b", &g0, b)];
        let sc = compile_layout(&LayoutSheet::new(SheetId::new("lay-gap"), "Gap", spec)?, &doc)?;
        let frames = find_plot_frames_in_layout(&sc);
        assert_eq!(frames.len(), 2);
        Ok(frames[1].0 - (frames[0].0 + frames[0].2))
    };

    let inherited_sep = make_gap(None)?;
    let explicit_12_sep = make_gap(Some(12.0))?;
    assert!(explicit_12_sep > inherited_sep + 6.0, "explicit Some(12.0) gap ({explicit_12_sep}) must exceed inherited 4.0 gutter ({inherited_sep})");
    Ok(())
}

#[test]
fn panel_metrics_are_keyed_by_layout_item_position() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::default();
    let mut items = vec![LayoutItem::TextCallout {
        id: String::from("title"),
        markdown: String::from("Title"),
        bounds_pt: DocRectPt::new(20.0, 2.0, 200.0, 16.0),
        font_size_pt: 9.0,
    }];
    for (idx, width) in [220.0, 320.0].into_iter().enumerate() {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2)?;
        for r in 0..2 {
            xy.x_cells[r][0] = Cell::number(r as f64);
            xy.data_sets[0].cells[r][0] = Cell::number(r as f64);
        }
        let ds = DataSheet::new(SheetId::new(format!("d{idx}")), "D", TableArchetype::Xy(xy))?;
        doc.add_data_sheet(ds.clone())?;
        let gs = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g{idx}")), &ds)?;
        items.push(LayoutItem::LiveGraph {
            id: format!("p{idx}"),
            graph_sheet_id: gs.id.clone(),
            bounds_pt: DocRectPt::new(20.0, 20.0 + 200.0 * idx as f64, width, 180.0),
            scale_percent: 100.0,
            badge_override: None,
        });
        doc.add_graph_sheet(gs)?;
    }
    let mut layout = LayoutSheet::new(SheetId::new("lay"), "Layout", LayoutSpec::default())?;
    layout.spec.items = items;
    for grid in [false, true] {
        layout.spec.protrusion_grid.enabled = grid;
        let metrics = curvebook_chart::resolve_layout_panel_metrics(&layout, &doc)?;
        assert_eq!(metrics.len(), 2, "grid={grid}");
        for m in &metrics {
            assert_eq!(layout.spec.items.get(m.panel_index).map(LayoutItem::id), Some(m.panel_id.as_str()), "grid={grid}: {m:?}");
        }
    }
    Ok(())
}

fn count_plain_text(scene: &ChartScene, label: &str) -> usize {
    scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == label)).count()
}

fn legend_cut_off_warnings(scene: &ChartScene) -> usize {
    scene.warnings.iter().filter(|w| w.code == "shared_legend_entries_cut_off").count()
}

#[test]
fn tall_side_legend_continues_in_extra_columns_and_warns_only_when_entries_do_not_fit() -> TestResult {
    let compile_series = |n: usize, position: SharedLegendPosition| -> TestResult<(Vec<String>, ChartScene)> {
        let titles: Vec<String> = (0..n).map(|i| format!("Dose {i:02}")).collect();
        let refs: Vec<&str> = titles.iter().map(String::as_str).collect();
        let mut doc = ProjectDocument::default();
        let (d, g, _) = make_xy_panel_doc("tall", &refs, 1.0, false)?;
        doc.add_data_sheet(d)?;
        doc.add_graph_sheet(g.clone())?;
        let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
        (spec.width, spec.height, spec.unit) = (170.0, 60.0, PhysicalUnit::Millimeters);
        spec.orientation = PageOrientation::Landscape;
        spec.protrusion_grid = grid_spec(vec![GridPanelPlacement::new("p", 0, 0)]);
        spec.protrusion_grid.tight_fit = false;
        spec.shared_legend = SharedLegendSpec { enabled: true, position, ..SharedLegendSpec::default() };
        spec.items = vec![live_graph("p", &g, DocRectPt::new(0.0, 0.0, 220.0, 120.0))];
        let scene = compile_layout(&LayoutSheet::new(SheetId::new("lay-tall"), "Tall", spec)?, &doc)?;
        Ok((titles, scene))
    };
    for position in [SharedLegendPosition::Right, SharedLegendPosition::Left] {
        let (titles, scene) = compile_series(18, position)?;
        let missing: Vec<&String> = titles.iter().filter(|t| count_plain_text(&scene, t) != 1).collect();
        assert!(missing.is_empty(), "{position:?} legend lost {missing:?}");
        assert_eq!(legend_cut_off_warnings(&scene), 0, "{:?}", scene.warnings);
    }
    let (_, crowded) = compile_series(80, SharedLegendPosition::Right)?;
    assert_eq!(legend_cut_off_warnings(&crowded), 1, "entries that cannot fit must be reported: {:?}", crowded.warnings);
    Ok(())
}

#[test]
fn shared_legend_expands_info_hooks_per_panel_before_merging() -> TestResult {
    let mut doc = ProjectDocument::default();
    let mut items = Vec::new();
    for (idx, (prefix, compound)) in [("i1", "Aspirin"), ("i2", "Ibuprofen"), ("i3", "Aspirin")].into_iter().enumerate() {
        let (mut d, mut g, _) = make_xy_panel_doc(prefix, &["Y"], 1.0, false)?;
        let mut info = InfoSheet::new_preseeded(SheetId::new(format!("info-{prefix}")), "Info")?;
        info.set_constant("Compound", ConstantValue::Text(compound.to_owned()), None)?;
        d.info_sheet_id = Some(info.id.clone());
        g.spec.series[0].legend_label = Some(String::from("{{info:Compound}}"));
        items.push(live_graph(prefix, &g, DocRectPt::new(150.0 * idx as f64, 0.0, 130.0, 120.0)));
        doc.add_info_sheet(info)?;
        doc.add_data_sheet(d)?;
        doc.add_graph_sheet(g)?;
    }
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    spec.shared_legend = SharedLegendSpec { enabled: true, position: SharedLegendPosition::Bottom, ..SharedLegendSpec::default() };
    spec.items = items;
    let scene = compile_layout(&LayoutSheet::new(SheetId::new("lay-info"), "Info", spec)?, &doc)?;
    assert_eq!((count_plain_text(&scene, "Aspirin"), count_plain_text(&scene, "Ibuprofen")), (1, 1));
    // Different compounds also take different vocabulary colours across the panels.
    let swatch = |label: &str| -> Option<Rgba8> {
        let (before, _) = scene.primitives.split_once(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == label))?;
        before.iter().rev().find_map(|p| match p {
            ScenePrimitive::Path { fill: Some(f), .. } => Some(f.color),
            ScenePrimitive::Path { stroke: Some(s), .. } => Some(s.color),
            _ => None,
        })
    };
    assert!(swatch("Aspirin").is_some());
    assert_ne!(swatch("Aspirin"), swatch("Ibuprofen"));
    Ok(())
}

#[test]
fn protrusion_grid_panel_letters_follow_grid_cells_not_stored_bounds() -> TestResult {
    let mut doc = ProjectDocument::default();
    let (d, g, _) = make_xy_panel_doc("swap", &["A1"], 1.0, false)?;
    doc.add_data_sheet(d)?;
    doc.add_graph_sheet(g.clone())?;
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    // Stored left-to-right as first, second; the grid draws them the other way round.
    spec.items =
        vec![live_graph("first", &g, DocRectPt::new(0.0, 0.0, 180.0, 120.0)), live_graph("second", &g, DocRectPt::new(200.0, 0.0, 180.0, 120.0))];
    spec.protrusion_grid = grid_spec(vec![GridPanelPlacement::new("first", 0, 1), GridPanelPlacement::new("second", 0, 0)]);
    let layout = LayoutSheet::new(SheetId::new("lay-swap"), "Swap", spec)?;
    let scene = compile_layout(&layout, &doc)?;
    let badge_x = |letter: &str| {
        scene.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == letter && t.rich.spans.iter().any(|s| s.weight == SpanWeight::Bold) => {
                Some(t.anchor_pt.x)
            }
            _ => None,
        })
    };
    let (a, b) = (badge_x("A").ok_or("no A")?, badge_x("B").ok_or("no B")?);
    assert!(a < b, "left panel must be A: A at {a}, B at {b}");
    assert_eq!(curvebook_chart::multivariate_layout::layout_panel_badges(&layout), [Some(String::from("B")), Some(String::from("A"))]);
    Ok(())
}

#[test]
fn text_callout_is_drawn_in_its_solved_grid_cell() -> TestResult {
    let mut doc = ProjectDocument::default();
    let (d, g, _) = make_xy_panel_doc("callout", &["A1"], 1.0, false)?;
    doc.add_data_sheet(d)?;
    doc.add_graph_sheet(g.clone())?;
    let callout_x = |placements: Vec<GridPanelPlacement>| -> Result<Option<f64>, Box<dyn std::error::Error>> {
        let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
        spec.items = vec![
            live_graph("graph", &g, DocRectPt::new(10.0, 10.0, 200.0, 150.0)),
            LayoutItem::TextCallout {
                id: String::from("note"),
                markdown: String::from("CALLOUT"),
                bounds_pt: DocRectPt::new(0.0, 0.0, 100.0, 40.0),
                font_size_pt: 9.0,
            },
        ];
        spec.protrusion_grid = grid_spec(placements);
        let scene = compile_layout(&LayoutSheet::new(SheetId::new("lay-callout"), "Callout", spec)?, &doc)?;
        Ok(scene.primitives.iter().find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text().contains("CALLOUT") => Some(t.anchor_pt.x),
            _ => None,
        }))
    };
    let placed = callout_x(vec![GridPanelPlacement::new("graph", 0, 0), GridPanelPlacement::new("note", 0, 1)])?.ok_or("no callout")?;
    assert!(placed > 200.0, "callout must be drawn right of the 200 pt wide panel, got x = {placed}");
    // Without a cell the callout stays where it was put.
    assert_eq!(callout_x(vec![GridPanelPlacement::new("graph", 0, 0)])?, Some(0.0));
    Ok(())
}
