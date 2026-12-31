//! Pre-refactor schema-v11 scene-equivalence baselines (`R24.4a` / `F2.11` / `FD1`).
//!
//! Covers every graph family (XY, Column, Grouped, Contingency, Parts-of-Whole, Survival,
//! Histogram, Multivariate bubble + categorical, and Diagnostic plots) plus a multi-panel
//! `LayoutSheet`, asserting that compiled `ChartScene` positions and sizes stay within `1e-9 pt`
//! of the frozen pre-refactor v11 baselines.

use std::collections::BTreeMap;
use std::path::PathBuf;

use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, compile_graph, compile_layout};
use curvebook_doc::{
    Cell, ColorChannelMapping, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, DiagnosticPlotKind, ErrorBarSpec, FigureStyle,
    GraphAnnotation, GraphKind, GraphSheet, GroupedTable, HistogramDisplayStyle, LayoutItem, LayoutSheet, LayoutSpec, MultipleVariablesTable,
    MultivariateGraphEncoding, MultivariatePlotMode, PartsOfWholeTable, ProjectDocument, RectPt as DocRectPt, SheetId, SizeChannelMapping, SizePt,
    SubcolumnMode, SurvivalTable, TableArchetype, VariableRole, XyTable,
};
use curvebook_palette::{ColorRamp, ColormapId, LineDashStyle, PaletteId};

use crate::common::{TestResult, assert_all_primitives_finite};

const TOL_PT: f64 = 1e-9;

fn baseline_fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy_v11_scenes.json")
}

fn assert_f64_near(expected: f64, actual: f64, ctx: &str) {
    assert!(
        expected.is_finite() && actual.is_finite() && (expected - actual).abs() <= TOL_PT,
        "{ctx}: expected {expected:.12}, got {actual:.12} (diff={:.3e} > {TOL_PT:.1e})",
        (expected - actual).abs()
    );
}

fn assert_point_near(expected: PointPt, actual: PointPt, ctx: &str) {
    assert_f64_near(expected.x, actual.x, &format!("{ctx}.x"));
    assert_f64_near(expected.y, actual.y, &format!("{ctx}.y"));
}

fn assert_rect_near(expected: RectPt, actual: RectPt, ctx: &str) {
    assert_f64_near(expected.x, actual.x, &format!("{ctx}.x"));
    assert_f64_near(expected.y, actual.y, &format!("{ctx}.y"));
    assert_f64_near(expected.width, actual.width, &format!("{ctx}.width"));
    assert_f64_near(expected.height, actual.height, &format!("{ctx}.height"));
}

fn assert_path_near(expected: &Path2D, actual: &Path2D, ctx: &str) {
    assert_eq!(expected.commands.len(), actual.commands.len(), "{ctx}: path command count mismatch");
    for (i, (ea, eb)) in expected.commands.iter().zip(&actual.commands).enumerate() {
        let loc = format!("{ctx} cmd[{i}]");
        match (ea, eb) {
            (PathCmd::MoveTo(a), PathCmd::MoveTo(b)) | (PathCmd::LineTo(a), PathCmd::LineTo(b)) => {
                assert_point_near(*a, *b, &loc);
            }
            (PathCmd::QuadTo { control: c1, to: t1 }, PathCmd::QuadTo { control: c2, to: t2 }) => {
                assert_point_near(*c1, *c2, &format!("{loc}.control"));
                assert_point_near(*t1, *t2, &format!("{loc}.to"));
            }
            (PathCmd::CubicTo { c1: a1, c2: a2, to: t1 }, PathCmd::CubicTo { c1: b1, c2: b2, to: t2 }) => {
                assert_point_near(*a1, *b1, &format!("{loc}.c1"));
                assert_point_near(*a2, *b2, &format!("{loc}.c2"));
                assert_point_near(*t1, *t2, &format!("{loc}.to"));
            }
            (PathCmd::Close, PathCmd::Close) => {}
            _ => panic!("{loc}: mismatched PathCmd variants: {ea:?} vs {eb:?}"),
        }
    }
}

fn assert_scene_near(name: &str, expected: &ChartScene, actual: &ChartScene) {
    assert_eq!(expected.sheet_id, actual.sheet_id, "{name}: sheet_id mismatch");
    assert_eq!(expected.title, actual.title, "{name}: title mismatch");
    assert_f64_near(expected.width_pt, actual.width_pt, &format!("{name}.width_pt"));
    assert_f64_near(expected.height_pt, actual.height_pt, &format!("{name}.height_pt"));
    assert_eq!(expected.background, actual.background, "{name}: background mismatch");
    assert_rect_near(expected.plot_rect_pt, actual.plot_rect_pt, &format!("{name}.plot_rect_pt"));
    let expected_prims: Vec<&ScenePrimitive> =
        expected.primitives.iter().filter(|p| !matches!(p, ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup)).collect();
    let actual_prims: Vec<&ScenePrimitive> =
        actual.primitives.iter().filter(|p| !matches!(p, ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup)).collect();
    assert_eq!(
        expected_prims.len(),
        actual_prims.len(),
        "{name}: primitive count mismatch (expected {}, got {})",
        expected_prims.len(),
        actual_prims.len()
    );
    for (idx, (&pa, &pb)) in expected_prims.iter().zip(&actual_prims).enumerate() {
        let loc = format!("{name}.prim[{idx}]");
        match (pa, pb) {
            (ScenePrimitive::Text(ta), ScenePrimitive::Text(tb)) => {
                assert_eq!(ta.rich, tb.rich, "{loc}: rich text mismatch");
                assert_point_near(ta.anchor_pt, tb.anchor_pt, &format!("{loc}.anchor_pt"));
                assert_f64_near(ta.font_size_pt, tb.font_size_pt, &format!("{loc}.font_size_pt"));
                assert_f64_near(ta.rotation_deg, tb.rotation_deg, &format!("{loc}.rotation_deg"));
                assert_eq!(ta.anchor, tb.anchor, "{loc}: text anchor mismatch");
                assert_eq!(ta.color, tb.color, "{loc}: text color mismatch");
            }
            (
                ScenePrimitive::Path { path: p1, fill: f1, stroke: s1, clip: c1 },
                ScenePrimitive::Path { path: p2, fill: f2, stroke: s2, clip: c2 },
            ) => {
                assert_eq!(f1, f2, "{loc}: fill mismatch");
                assert_eq!(c1.is_some(), c2.is_some(), "{loc}: clip presence mismatch");
                if let (Some(ra), Some(rb)) = (c1, c2) {
                    assert_rect_near(*ra, *rb, &format!("{loc}.clip"));
                }
                assert_path_near(p1, p2, &loc);
                match (s1, s2) {
                    (Some(sa), Some(sb)) => {
                        assert_eq!(sa.color, sb.color, "{loc}: stroke color mismatch");
                        assert_f64_near(sa.width_pt, sb.width_pt, &format!("{loc}.stroke.width_pt"));
                        assert_eq!(sa.dash, sb.dash, "{loc}: stroke dash mismatch");
                        assert_eq!(sa.cap, sb.cap, "{loc}: stroke cap mismatch");
                        assert_eq!(sa.join, sb.join, "{loc}: stroke join mismatch");
                    }
                    (None, None) => {}
                    _ => panic!("{loc}: stroke presence mismatch"),
                }
            }
            (ScenePrimitive::RasterImage(ia), ScenePrimitive::RasterImage(ib)) => {
                assert_eq!(ia.asset_id, ib.asset_id, "{loc}: asset_id mismatch");
                assert_eq!(ia.pixel_size, ib.pixel_size, "{loc}: pixel_size mismatch");
                assert_rect_near(ia.bounds_pt, ib.bounds_pt, &format!("{loc}.bounds_pt"));
                assert_f64_near(ia.rotation_deg, ib.rotation_deg, &format!("{loc}.rotation_deg"));
            }
            (ScenePrimitive::PushClip { rect: r1 }, ScenePrimitive::PushClip { rect: r2 }) => {
                assert_rect_near(*r1, *r2, &format!("{loc}.push_clip"));
            }
            (ScenePrimitive::PopClip, ScenePrimitive::PopClip) => {}
            _ => panic!("{loc}: primitive variant mismatch: {pa:?} vs {pb:?}"),
        }
    }
}

fn stamp_v11_graph(gs: &mut GraphSheet) {
    gs.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    gs.spec.figure_style = FigureStyle::legacy_v1();
    gs.spec.set_palette(PaletteId::OkabeIto);
    if gs.spec.title.is_empty() {
        gs.spec.title = gs.title.clone();
    }
    for (idx, s) in gs.spec.series.iter_mut().enumerate() {
        if matches!(gs.spec.kind, GraphKind::Column | GraphKind::Grouped | GraphKind::Histogram)
            && matches!(s.gdo, curvebook_doc::GraphicalDataObject::AlignedDotPlot { .. })
        {
            s.gdo = curvebook_doc::GraphicalDataObject::BarWithReplicates {
                summary: curvebook_doc::SummaryMeasure::Mean,
                fill_color: gs.spec.palette.color_at(idx).with_alpha(210),
                border_color: curvebook_palette::Rgba8::BLACK,
                border_width_pt: 1.0,
                replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
            };
        }
        if let Some(eb) = &mut s.y_error_bars {
            eb.metric = curvebook_doc::ErrorBarMetric::Sd;
        }
    }
    if let Some(mv) = &mut gs.spec.multivariate
        && let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mut mv.plot_mode
    {
        if matches!(gdo, curvebook_doc::GraphicalDataObject::AlignedDotPlot { .. }) {
            *gdo = curvebook_doc::GraphicalDataObject::BarWithReplicates {
                summary: curvebook_doc::SummaryMeasure::Mean,
                fill_color: gs.spec.palette.color_at(0).with_alpha(210),
                border_color: curvebook_palette::Rgba8::BLACK,
                border_width_pt: 1.0,
                replicate_overlay: Some(curvebook_doc::ReplicateOverlayStyle::DeterministicBeeswarm),
            };
        }
        if let Some(eb) = y_error_bars {
            eb.metric = curvebook_doc::ErrorBarMetric::Sd;
        }
    }
}

fn build_representative_legacy_scenes() -> TestResult<BTreeMap<String, ChartScene>> {
    let mut doc = ProjectDocument::default();
    let mut scenes = BTreeMap::new();

    // 1. XY scatter + line + replicates + title + arrow annotation
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4)?;
    xy.data_sets[0].title = String::from("Control");
    xy.data_sets[1].title = String::from("Treated");
    for (r, (x, y0, y1)) in
        [(0.0, [1.0, 1.4], [1.2, 1.6]), (2.0, [2.1, 2.5], [3.5, 4.1]), (5.0, [4.2, 4.8], [6.8, 7.4]), (10.0, [7.9, 8.5], [11.2, 12.0])]
            .into_iter()
            .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r] = vec![Cell::number(y0[0]), Cell::number(y0[1])];
        xy.data_sets[1].cells[r] = vec![Cell::number(y1[0]), Cell::number(y1[1])];
    }
    let xy_ds = DataSheet::new(SheetId::new("data-xy"), "Dose Response", TableArchetype::Xy(xy))?;
    let mut xy_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-xy"), &xy_ds)?;
    xy_gs.spec.title = String::from("Dose Response");
    xy_gs.spec.annotations.push(GraphAnnotation::LineOrArrow {
        start_pt: (90.0, 90.0),
        end_pt: (150.0, 70.0),
        arrowhead: true,
        dash: LineDashStyle::Solid,
        color: curvebook_palette::Rgba8::BLACK,
        width_pt: None,
    });
    doc.add_data_sheet(xy_ds)?;
    doc.add_graph_sheet(xy_gs.clone())?;

    // 2. Column bar + replicates
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    col.data_sets[0].title = String::from("Vehicle");
    col.data_sets[1].title = String::from("Low");
    col.data_sets[2].title = String::from("High");
    for (c, vals) in [[2.0, 2.4, 2.8, 2.2], [4.1, 4.5, 4.9, 4.3], [7.0, 7.6, 8.1, 7.4]].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let col_ds = DataSheet::new(SheetId::new("data-col"), "Column Groups", TableArchetype::Column(col))?;
    let col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-col"), &col_ds)?;
    doc.add_data_sheet(col_ds.clone())?;
    doc.add_graph_sheet(col_gs.clone())?;

    // 3. Grouped comparison
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    grp.row_titles = vec![String::from("Day 1"), String::from("Day 7")];
    grp.data_sets[0].title = String::from("Placebo");
    grp.data_sets[1].title = String::from("Drug");
    grp.data_sets[0].cells = vec![vec![Cell::number(3.0), Cell::number(3.4)], vec![Cell::number(4.0), Cell::number(4.6)]].into();
    grp.data_sets[1].cells = vec![vec![Cell::number(3.2), Cell::number(3.6)], vec![Cell::number(7.2), Cell::number(7.8)]].into();
    let grp_ds = DataSheet::new(SheetId::new("data-grp"), "Grouped Study", TableArchetype::Grouped(grp))?;
    let grp_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-grp"), &grp_ds)?;
    doc.add_data_sheet(grp_ds)?;
    doc.add_graph_sheet(grp_gs.clone())?;

    // 4. Contingency
    let mut cont = ContingencyTable::new(2, 2)?;
    cont.row_titles = vec![String::from("Responder"), String::from("Non-responder")];
    cont.data_sets[0].title = String::from("Control");
    cont.data_sets[1].title = String::from("Active");
    cont.data_sets[0].cells = vec![vec![Cell::number(14.0)], vec![Cell::number(26.0)]].into();
    cont.data_sets[1].cells = vec![vec![Cell::number(31.0)], vec![Cell::number(9.0)]].into();
    let cont_ds = DataSheet::new(SheetId::new("data-cont"), "Contingency", TableArchetype::Contingency(cont))?;
    let cont_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-cont"), &cont_ds)?;
    doc.add_data_sheet(cont_ds)?;
    doc.add_graph_sheet(cont_gs.clone())?;

    // 5. Parts of whole
    let mut pow = PartsOfWholeTable::new(1, 3)?;
    pow.slice_labels = vec![String::from("Alpha"), String::from("Beta"), String::from("Gamma")];
    pow.data_sets[0].cells = vec![vec![Cell::number(50.0)], vec![Cell::number(30.0)], vec![Cell::number(20.0)]].into();
    let pow_ds = DataSheet::new(SheetId::new("data-pow"), "Composition", TableArchetype::PartsOfWhole(pow))?;
    let pow_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-pow"), &pow_ds)?;
    doc.add_data_sheet(pow_ds)?;
    doc.add_graph_sheet(pow_gs.clone())?;

    // 6. Survival (Kaplan-Meier)
    let mut surv = SurvivalTable::new(2, 5)?;
    surv.cohorts[0].title = String::from("Control");
    surv.cohorts[1].title = String::from("Treatment");
    for (r, (t, s0, s1)) in [(2.0, 1.0, 0.0), (4.0, 1.0, 1.0), (6.0, 0.0, 0.0), (8.0, 1.0, 1.0), (10.0, 1.0, 0.0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(s0);
        surv.cohorts[1].cells[r][0] = Cell::number(s1);
    }
    let surv_ds = DataSheet::new(SheetId::new("data-surv"), "Overall Survival", TableArchetype::Survival(surv))?;
    let surv_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-surv"), &surv_ds)?;
    doc.add_data_sheet(surv_ds)?;
    doc.add_graph_sheet(surv_gs.clone())?;

    // 7. Histogram
    let mut hist_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-hist"), &col_ds)?;
    hist_gs.spec.kind = GraphKind::Histogram;
    hist_gs.spec.histogram.display_style = HistogramDisplayStyle::Bars;
    hist_gs.spec.histogram.show_gaussian_overlay = true;
    doc.add_graph_sheet(hist_gs.clone())?;

    // 8. Multivariate bubble + 9. Multivariate categorical
    let mut mv_tbl = MultipleVariablesTable::new(5, 4)?;
    mv_tbl.variables[0].title = String::from("Conc");
    mv_tbl.variables[0].role = VariableRole::Continuous;
    mv_tbl.variables[0].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)].into();
    mv_tbl.variables[1].title = String::from("Resp");
    mv_tbl.variables[1].role = VariableRole::Continuous;
    mv_tbl.variables[1].cells = vec![Cell::number(2.5), Cell::number(5.0), Cell::number(7.2), Cell::number(9.1)].into();
    mv_tbl.variables[2].title = String::from("Mass");
    mv_tbl.variables[2].role = VariableRole::Continuous;
    mv_tbl.variables[2].cells = vec![Cell::number(10.0), Cell::number(25.0), Cell::number(40.0), Cell::number(60.0)].into();
    mv_tbl.variables[3].title = String::from("Score");
    mv_tbl.variables[3].role = VariableRole::Continuous;
    mv_tbl.variables[3].cells = vec![Cell::number(0.1), Cell::number(0.4), Cell::number(0.7), Cell::number(0.95)].into();
    mv_tbl.variables[4].title = String::from("Cohort");
    mv_tbl.variables[4].role = VariableRole::Categorical;
    mv_tbl.variables[4].cells = vec![Cell::text("WT"), Cell::text("WT"), Cell::text("KO"), Cell::text("KO")].into();
    let mv_ds = DataSheet::new(SheetId::new("data-mv"), "Multivariate", TableArchetype::MultipleVariables(mv_tbl))?;
    let mut mv_bubble_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-mv-bubble"), &mv_ds)?;
    mv_bubble_gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(3, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None),
        size: SizeChannelMapping::Variable { column: 2, min_radius_pt: 2.5, max_radius_pt: 9.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mut mv_cat_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-mv-cat"), &mv_ds)?;
    mv_cat_gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary { gdo: col_gs.spec.series[0].gdo.clone(), y_error_bars: Some(ErrorBarSpec::default()) },
        x_column: 4,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 4, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Constant { radius_pt: 2.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    doc.add_data_sheet(mv_ds.clone())?;
    doc.add_graph_sheet(mv_bubble_gs.clone())?;
    doc.add_graph_sheet(mv_cat_gs.clone())?;

    // 10. Diagnostic plots: Heatmap, Volcano, BlandAltman, RocCurve, ResidualPlot, NormalQqPlot, EstimationPlot
    let mut diag_graphs = Vec::new();
    for (slug, dkind, source_ds) in [
        ("diag-heatmap", DiagnosticPlotKind::Heatmap, &mv_ds),
        ("diag-volcano", DiagnosticPlotKind::Volcano, &mv_ds),
        ("diag-bland-altman", DiagnosticPlotKind::BlandAltman, &mv_ds),
        ("diag-residual", DiagnosticPlotKind::ResidualPlot, &mv_ds),
        ("diag-qq", DiagnosticPlotKind::NormalQqPlot, &mv_ds),
        ("diag-roc", DiagnosticPlotKind::RocCurve, &col_ds),
        ("diag-estimation", DiagnosticPlotKind::EstimationPlot, &col_ds),
    ] {
        let mut g = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("graph-{slug}")), source_ds)?;
        g.spec.kind = GraphKind::Diagnostic(dkind);
        g.spec.multivariate = None;
        if dkind == DiagnosticPlotKind::Heatmap {
            g.spec.heatmap_labels.annotate_cells = true;
        }
        doc.add_graph_sheet(g.clone())?;
        diag_graphs.push((slug.to_owned(), g));
    }

    // Compile all graphs (stamped as saved v11 LegacyV1 360x260 pt figures)
    for gs in &mut doc.graph_sheets {
        stamp_v11_graph(gs);
    }
    let graph_ids = [
        ("xy", "graph-xy"),
        ("column", "graph-col"),
        ("grouped", "graph-grp"),
        ("contingency", "graph-cont"),
        ("parts_of_whole", "graph-pow"),
        ("survival", "graph-surv"),
        ("histogram", "graph-hist"),
        ("multivariate_bubble", "graph-mv-bubble"),
        ("multivariate_categorical", "graph-mv-cat"),
    ];
    for (name, gid) in graph_ids {
        let g = doc.graph_sheet(&SheetId::new(gid)).expect("graph exists");
        let sc = compile_graph(g, &doc)?;
        assert_all_primitives_finite(&sc);
        scenes.insert(name.to_owned(), sc);
    }
    for (slug, _) in &diag_graphs {
        let g = doc.graph_sheet(&SheetId::new(format!("graph-{slug}"))).expect("diag graph exists");
        let sc = compile_graph(g, &doc)?;
        assert_all_primitives_finite(&sc);
        scenes.insert(slug.clone(), sc);
    }

    // 11. Multi-panel LayoutSheet (a saved pre-R24.6b layout migrates to `LegacyV1`, `F2.11`).
    let mut layout_spec = LayoutSpec { style_profile: curvebook_doc::FigureStyleProfile::LegacyV1, ..LayoutSpec::default() };
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-a"),
        graph_sheet_id: xy_gs.id.clone(),
        bounds_pt: DocRectPt { x: 36.0, y: 36.0, width: 252.0, height: 180.0 },
        scale_percent: 100.0,
        badge_override: None,
    });
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-b"),
        graph_sheet_id: col_gs.id.clone(),
        bounds_pt: DocRectPt { x: 304.0, y: 36.0, width: 252.0, height: 180.0 },
        scale_percent: 100.0,
        badge_override: None,
    });
    let layout = LayoutSheet::new(SheetId::new("layout-legacy"), "Figure 1", layout_spec)?;
    doc.add_layout_sheet(layout.clone())?;
    let layout_scene = compile_layout(&layout, &doc)?;
    assert_all_primitives_finite(&layout_scene);
    scenes.insert(String::from("layout"), layout_scene);

    Ok(scenes)
}

#[test]
fn legacy_v11_scene_equivalence_within_1e_9_pt() -> TestResult {
    let actual = build_representative_legacy_scenes()?;
    let path = baseline_fixture_path();
    if std::env::var("UPDATE_LEGACY_BASELINES").as_deref() == Ok("1") {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string(&actual)?;
        std::fs::write(&path, json)?;
    }

    let raw = std::fs::read_to_string(&path).map_err(|e| {
        format!("missing pre-refactor baseline fixture {}: {e} (run with UPDATE_LEGACY_BASELINES=1 on untouched origin/main)", path.display())
    })?;
    let expected: BTreeMap<String, ChartScene> = serde_json::from_str(&raw)?;
    assert_eq!(expected.len(), actual.len(), "baseline scene key count mismatch");
    for (name, exp_scene) in &expected {
        let act_scene = actual.get(name).ok_or_else(|| format!("missing compiled scene `{name}`"))?;
        assert_scene_near(name, exp_scene, act_scene);
    }
    Ok(())
}

fn unified_baseline_fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unified_v1_baseline_scenes.json")
}

fn build_unified_and_f211_baseline_scenes() -> TestResult<BTreeMap<String, ChartScene>> {
    use curvebook_chart::preflight_check_scene;
    use curvebook_doc::{FigureStyleProfile, GraphAxisScale};

    let mut doc = ProjectDocument::default();
    let mut scenes = BTreeMap::new();

    // 1. UnifiedV1 XY (252 x 180 pt single-column journal size).
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4)?;
    xy.data_sets[0].title = String::from("Control");
    xy.data_sets[1].title = String::from("Treated");
    for (r, (x, y0, y1)) in
        [(1.0, [1.2, 1.5], [1.4, 1.8]), (2.0, [2.1, 2.5], [3.5, 4.1]), (5.0, [4.2, 4.8], [6.8, 7.4]), (10.0, [7.9, 8.5], [11.2, 12.0])]
            .into_iter()
            .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r] = vec![Cell::number(y0[0]), Cell::number(y0[1])];
        xy.data_sets[1].cells[r] = vec![Cell::number(y1[0]), Cell::number(y1[1])];
    }
    let xy_ds = DataSheet::new(SheetId::new("u-data-xy"), "Dose Response", TableArchetype::Xy(xy))?;
    let mut xy_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("u-graph-xy"), &xy_ds)?;
    xy_gs.spec.canvas_size_pt = SizePt::new(252.0, 180.0);
    xy_gs.spec.figure_style = FigureStyle::unified_v1();
    doc.add_data_sheet(xy_ds)?;
    doc.add_graph_sheet(xy_gs.clone())?;

    // 2. UnifiedV1 three-column everyday fixture (Vehicle, Low, High; n = 4 each).
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    col.data_sets[0].title = String::from("Vehicle");
    col.data_sets[1].title = String::from("Low");
    col.data_sets[2].title = String::from("High");
    for (c, vals) in [[2.0, 2.3, 2.7, 2.2], [4.1, 4.5, 4.8, 4.3], [7.0, 7.5, 8.0, 7.3]].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let col_ds = DataSheet::new(SheetId::new("u-data-col"), "Groups", TableArchetype::Column(col))?;
    let mut col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("u-graph-col"), &col_ds)?;
    col_gs.spec.canvas_size_pt = SizePt::new(252.0, 180.0);
    col_gs.spec.figure_style = FigureStyle::unified_v1();
    doc.add_data_sheet(col_ds)?;
    doc.add_graph_sheet(col_gs.clone())?;

    // 3. UnifiedV1 Example a (equal means = 10, equal sample SD = sqrt(54/5)).
    let mut eq = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6)?;
    eq.data_sets[0].title = String::from("Group 1");
    eq.data_sets[1].title = String::from("Group 2");
    for (c, vals) in [[7.0, 7.0, 7.0, 13.0, 13.0, 13.0], [5.0, 9.0, 9.0, 11.0, 11.0, 15.0]].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            eq.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let eq_ds = DataSheet::new(SheetId::new("u-data-eq"), "Equal Means", TableArchetype::Column(eq))?;
    let mut eq_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("u-graph-eq"), &eq_ds)?;
    eq_gs.spec.canvas_size_pt = SizePt::new(252.0, 180.0);
    eq_gs.spec.figure_style = FigureStyle::unified_v1();
    doc.add_data_sheet(eq_ds)?;
    doc.add_graph_sheet(eq_gs.clone())?;

    for (key, gs) in [("unified_xy", &xy_gs), ("unified_column", &col_gs), ("unified_equal_means", &eq_gs)] {
        let sc = compile_graph(gs, &doc)?;
        assert_all_primitives_finite(&sc);
        let issues = preflight_check_scene(&sc);
        assert!(issues.is_empty(), "{key}: expected clean single-column preflight, got {issues:?}");
        scenes.insert(String::from(key), sc);
    }
    assert_eq!(scenes["unified_column"].plotted_points.len(), 12, "three-column fixture must show all 12 replicates");
    assert_eq!(scenes["unified_equal_means"].plotted_points.len(), 12, "Example a must show all 12 individual points");

    // 4. UnifiedV1 two-panel layout baseline.
    let mut layout_spec = LayoutSpec { style_profile: FigureStyleProfile::UnifiedV1, ..LayoutSpec::default() };
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-a"),
        graph_sheet_id: xy_gs.id.clone(),
        bounds_pt: DocRectPt { x: 36.0, y: 36.0, width: 252.0, height: 180.0 },
        scale_percent: 100.0,
        badge_override: None,
    });
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-b"),
        graph_sheet_id: col_gs.id.clone(),
        bounds_pt: DocRectPt { x: 304.0, y: 36.0, width: 252.0, height: 180.0 },
        scale_percent: 100.0,
        badge_override: None,
    });
    let layout = LayoutSheet::new(SheetId::new("u-layout"), "Unified Figure", layout_spec)?;
    doc.add_layout_sheet(layout.clone())?;
    let layout_scene = compile_layout(&layout, &doc)?;
    assert_all_primitives_finite(&layout_scene);
    scenes.insert(String::from("unified_layout"), layout_scene);

    // 5. F2.11 historical LegacyV1 correction-check triplet (affected live, frozen-source copy, unaffected control).
    let mut f_aff_xy = XyTable::new(SubcolumnMode::Single, 1, 5)?;
    f_aff_xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(1.0, -2.0), (2.0, -1.0), (3.0, 0.0), (4.0, 2.0), (5.0, 4.0)].into_iter().enumerate() {
        f_aff_xy.x_cells[r][0] = Cell::number(x);
        f_aff_xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let f_aff_ds = DataSheet::new(SheetId::new("f211-data-live"), "Legacy Log Y", TableArchetype::Xy(f_aff_xy.clone()))?;
    let mut f_aff_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("f211-graph-live"), &f_aff_ds)?;
    stamp_v11_graph(&mut f_aff_gs);
    f_aff_gs.spec.y_axis.segments[0].scale = GraphAxisScale::Log10;
    doc.add_data_sheet(f_aff_ds)?;
    doc.add_graph_sheet(f_aff_gs.clone())?;

    // Frozen-source copy: `sheet.freeze` only supports DataSheet/ResultSheet today, not GraphSheet.
    let mut f_frz_ds = DataSheet::new(SheetId::new("f211-data-frozen"), "Legacy Log Y (Frozen)", TableArchetype::Xy(f_aff_xy))?;
    f_frz_ds.frozen = true;
    let mut f_frz_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("f211-graph-frozen"), &f_frz_ds)?;
    stamp_v11_graph(&mut f_frz_gs);
    f_frz_gs.spec.y_axis.segments[0].scale = GraphAxisScale::Log10;
    doc.add_data_sheet(f_frz_ds)?;
    doc.add_graph_sheet(f_frz_gs.clone())?;

    let mut f_ctl_xy = XyTable::new(SubcolumnMode::Single, 1, 5)?;
    f_ctl_xy.data_sets[0].title = String::from("Control");
    for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0), (4.0, 8.0), (5.0, 10.0)].into_iter().enumerate() {
        f_ctl_xy.x_cells[r][0] = Cell::number(x);
        f_ctl_xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let f_ctl_ds = DataSheet::new(SheetId::new("f211-data-control"), "Legacy Control", TableArchetype::Xy(f_ctl_xy))?;
    let mut f_ctl_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("f211-graph-control"), &f_ctl_ds)?;
    stamp_v11_graph(&mut f_ctl_gs);
    f_ctl_gs.spec.y_axis.segments[0].scale = GraphAxisScale::Log10;
    doc.add_data_sheet(f_ctl_ds)?;
    doc.add_graph_sheet(f_ctl_gs.clone())?;

    let sc_live = compile_graph(&f_aff_gs, &doc)?;
    let sc_frozen = compile_graph(&f_frz_gs, &doc)?;
    let sc_control = compile_graph(&f_ctl_gs, &doc)?;
    for sc in [&sc_live, &sc_frozen, &sc_control] {
        assert_all_primitives_finite(sc);
    }
    assert!(
        sc_live.warnings.iter().any(|w| w.code == "non_positive_on_log_axis"),
        "affected live LegacyV1 graph must flag non-positive log Y values: {:?}",
        sc_live.warnings
    );
    assert_eq!(sc_live.plotted_points.len(), 2, "only positive Y values [2, 4] plot on log Y");
    assert_eq!(sc_frozen.plotted_points.len(), 2, "frozen copy retains identical starting plotted points");
    assert!(
        !sc_control.warnings.iter().any(|w| w.code == "non_positive_on_log_axis"),
        "unaffected control must have zero log-domain warnings: {:?}",
        sc_control.warnings
    );
    assert_eq!(sc_control.plotted_points.len(), 5, "all 5 positive control points plot on log Y");

    scenes.insert(String::from("f211_affected_live"), sc_live);
    scenes.insert(String::from("f211_frozen_copy"), sc_frozen);
    scenes.insert(String::from("f211_unaffected_control"), sc_control);
    Ok(scenes)
}

#[test]
fn unified_v1_and_f211_correction_baselines_within_1e_9_pt() -> TestResult {
    let actual = build_unified_and_f211_baseline_scenes()?;
    let path = unified_baseline_fixture_path();
    if std::env::var("UPDATE_UNIFIED_BASELINES").as_deref() == Ok("1") {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string(&actual)?;
        std::fs::write(&path, json)?;
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("missing UnifiedV1/F2.11 baseline fixture {}: {e} (run with UPDATE_UNIFIED_BASELINES=1)", path.display()))?;
    let expected: BTreeMap<String, ChartScene> = serde_json::from_str(&raw)?;
    assert_eq!(expected.len(), actual.len(), "UnifiedV1/F2.11 baseline scene key count mismatch");
    for (name, exp_scene) in &expected {
        let act_scene = actual.get(name).ok_or_else(|| format!("missing compiled scene `{name}`"))?;
        assert_scene_near(name, exp_scene, act_scene);
    }
    Ok(())
}
