//! Integration tests for Package C: semantic `palette_slot` binding, clipped vector
//! `FillPattern` hatching across plot types & legends (`F4.7`), and `Raincloud` GDO (`F4.1`, `F4.2`).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use curvebook_chart::{ChartScene, PathCmd, ScenePrimitive, compile_graph, preflight_check_scene};
use curvebook_doc::{
    AxisScale, CartesianOrientation, Cell, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, FigureStyleProfile, GraphSheet,
    GraphicalDataObject, GroupedArrangement, GroupedTable, HistogramSpec, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode,
    NestedTable, PartsOfWholeLayout, PartsOfWholeTable, ProjectDocument, ReplicateOverlayStyle, SheetId, SizePt, SubcolumnMode, TableArchetype,
    VariableRole, WhiskerMethod,
};
use curvebook_palette::{FillPattern, PaletteId, Rgba8};

use super::common::{assert_all_primitives_finite, assert_scenes_bit_identical, compile_guarded};

fn make_graph(id: &str, ds: &DataSheet) -> GraphSheet {
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(id), ds).expect("graph sheet");
    gs.initialized = true;
    gs.spec.canvas_size_pt = SizePt::new(420.0, 280.0);
    gs
}

fn column_doc(cols: &[(&str, &[f64])]) -> (ProjectDocument, SheetId) {
    let n_rows = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(0);
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols.len().max(1), n_rows.max(1)).expect("column table");
    for (ci, (title, vals)) in cols.iter().enumerate() {
        table.data_sets[ci].title = (*title).to_owned();
        for (ri, &v) in vals.iter().enumerate() {
            table.data_sets[ci].cells[ri][0] = Cell::number(v);
        }
    }
    let id = SheetId::new("col-ve");
    let mut doc = ProjectDocument::new("Visual Encoding Test").expect("doc");
    doc.add_data_sheet(DataSheet::new(id.clone(), "Data", TableArchetype::Column(table)).expect("ds")).expect("add");
    (doc, id)
}

fn path_bbox(path: &curvebook_chart::Path2D) -> Option<(f64, f64, f64, f64)> {
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    let mut any = false;
    for cmd in &path.commands {
        let pts: [curvebook_chart::PointPt; 3] = match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => [p, p, p],
            PathCmd::QuadTo { control, to } => [control, to, to],
            PathCmd::CubicTo { c1, c2, to } => [c1, c2, to],
            PathCmd::Close => continue,
        };
        for p in pts {
            any = true;
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
    }
    any.then_some((x0, y0, x1, y1))
}

fn count_hatch_segments_in_bounds(scene: &ChartScene, bounds: (f64, f64, f64, f64)) -> usize {
    let (bx0, by0, bx1, by1) = bounds;
    let eps = 0.05;
    let mut count = 0;
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: None, stroke: Some(st), .. } = prim {
            // Vector hatches pack `MoveTo` + `LineTo` segments (>= 2 commands) with width >= 0.25 pt.
            let mut segs = 0usize;
            let mut all_inside = !path.commands.is_empty();
            let mut i = 0;
            while i + 1 < path.commands.len() {
                if let (PathCmd::MoveTo(a), PathCmd::LineTo(b)) = (path.commands[i], path.commands[i + 1]) {
                    let inside_a = a.x >= bx0 - eps && a.x <= bx1 + eps && a.y >= by0 - eps && a.y <= by1 + eps;
                    let inside_b = b.x >= bx0 - eps && b.x <= bx1 + eps && b.y >= by0 - eps && b.y <= by1 + eps;
                    if inside_a && inside_b {
                        segs += 1;
                    } else {
                        all_inside = false;
                    }
                    i += 2;
                } else {
                    all_inside = false;
                    break;
                }
            }
            let is_hatch_width = (st.width_pt - 0.75).abs() < 1e-4 || (st.width_pt - 0.6).abs() < 1e-4;
            if all_inside && segs > 0 && is_hatch_width && st.width_pt >= 0.25 {
                count += segs;
            }
        }
    }
    count
}

#[test]
fn palette_slot_binding_switches_to_monochrome_print_with_hatch_encoding() {
    let (doc, _id) = column_doc(&[("Ctrl", &[10.0, 12.0, 14.0, 16.0]), ("Drug", &[18.0, 20.0, 22.0, 24.0])]);
    let mut gs = make_graph("g-slot", &doc.data_sheets[0]);
    for (idx, s) in gs.spec.series.iter_mut().enumerate() {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: curvebook_doc::SummaryMeasure::Mean,
            fill_color: gs.spec.palette.color_at(idx).with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
    // Bind series 0 semantically to slot 3 (instead of positional index 0) and leave series 1 custom.
    gs.spec.series[0].bind_palette_slot(gs.spec.palette, 3);
    let custom = Rgba8::rgb(17, 99, 200);
    gs.spec.series[1].set_custom_color(custom);

    gs.spec.set_palette(PaletteId::MonochromePrint);
    gs.spec.figure_style.profile = FigureStyleProfile::UnifiedV1;
    let scene = compile_guarded(doc, gs);
    assert_all_primitives_finite(&scene);

    let expected_slot3 = PaletteId::MonochromePrint.color_at(3);
    let plot = scene.plot_rect_pt;
    let bar_fills: Vec<Rgba8> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. } => {
                let (x0, y0, x1, y1) = path_bbox(path)?;
                (x0 >= plot.x && x1 <= plot.right() && (x1 - x0) > 8.0 && (y1 - y0) > 8.0).then_some(f.color)
            }
            _ => None,
        })
        .collect();
    assert!(
        bar_fills.iter().any(|c| c.with_alpha(255) == expected_slot3.with_alpha(255)),
        "expected slot-3 MonochromePrint fill {expected_slot3:?}, got {bar_fills:?}"
    );
    assert!(bar_fills.iter().any(|c| c.with_alpha(255) == custom.with_alpha(255)), "expected preserved custom fill {custom:?}, got {bar_fills:?}");

    // MonochromePrint under UnifiedV1 should emit hatch strokes in the plot area automatically.
    assert!(count_hatch_segments_in_bounds(&scene, (plot.x, plot.y, plot.right(), plot.bottom())) > 0);
}

#[test]
fn fill_pattern_all_variants_emit_bounded_clipped_vectors_and_pass_preflight() {
    for pat in FillPattern::ALL {
        let (doc, _id) = column_doc(&[("A", &[12.0, 14.0, 16.0, 18.0]), ("B", &[20.0, 22.0, 24.0, 26.0])]);
        let mut gs = make_graph("g-pat", &doc.data_sheets[0]);
        for (idx, s) in gs.spec.series.iter_mut().enumerate() {
            s.gdo = GraphicalDataObject::BarWithReplicates {
                summary: curvebook_doc::SummaryMeasure::Mean,
                fill_color: gs.spec.palette.color_at(idx).with_alpha(210),
                border_color: Rgba8::BLACK,
                border_width_pt: 1.0,
                replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
            };
        }
        gs.spec.series[0].fill_pattern = pat;
        gs.spec.series[1].fill_pattern = pat;
        gs.spec.legend.visible = true;
        let scene = compile_graph(&gs, &doc).expect("compile");
        assert_all_primitives_finite(&scene);
        assert!(preflight_check_scene(&scene).is_empty(), "preflight issues for {pat:?}");

        let plot = scene.plot_rect_pt;
        let bar_rects: Vec<(f64, f64, f64, f64)> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } => {
                    let bb = path_bbox(path)?;
                    (bb.0 >= plot.x && bb.2 <= plot.right() && (bb.2 - bb.0) > 10.0 && (bb.3 - bb.1) > 10.0).then_some(bb)
                }
                _ => None,
            })
            .collect();
        assert_eq!(bar_rects.len(), 2, "expected 2 bar rects for {pat:?}");

        for &rect in &bar_rects {
            let segs = count_hatch_segments_in_bounds(&scene, rect);
            if pat == FillPattern::Solid {
                assert_eq!(segs, 0, "Solid must not emit hatch strokes");
            } else {
                assert!(segs > 0, "pattern {pat:?} must emit hatch strokes bounded in {rect:?}");
            }
        }
        // Legend swatches live outside the plot rect; non-Solid patterns also hatch legend boxes.
        if pat != FillPattern::Solid {
            let whole_scene_hatches = count_hatch_segments_in_bounds(&scene, (0.0, 0.0, scene.width_pt, scene.height_pt));
            let plot_hatches = count_hatch_segments_in_bounds(&scene, (plot.x, plot.y, plot.right(), plot.bottom()));
            assert!(whole_scene_hatches > plot_hatches, "legend swatches should also emit hatch lines for {pat:?}");
        }
    }
}

#[test]
fn fill_pattern_applies_to_box_whisker_parts_of_whole_contingency_and_legacy_gate() {
    // 1. BoxAndWhisker + Cross hatch
    let (doc, _id) = column_doc(&[("Box1", &[2.0, 4.0, 6.0, 8.0, 10.0, 12.0])]);
    let mut gs = make_graph("g-box", &doc.data_sheets[0]);
    gs.spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
        fill_color: Rgba8::rgba(86, 180, 233, 180),
        stroke_color: Rgba8::BLACK,
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        show_outliers: true,
        show_all_points: false,
    };
    gs.spec.series[0].fill_pattern = FillPattern::Cross;
    let box_scene = compile_guarded(doc, gs);
    let plot = box_scene.plot_rect_pt;
    assert!(count_hatch_segments_in_bounds(&box_scene, (plot.x, plot.y, plot.right(), plot.bottom())) >= 2);

    // 2. PartsOfWhole (Pie + Donut + StackedFractionBar) under MonochromePrint: UnifiedV1 hatches, LegacyV1 stays solid.
    let mut pow = PartsOfWholeTable::new(1, 3).expect("pow");
    pow.slice_labels = vec![String::from("S0"), String::from("S1"), String::from("S2")];
    pow.data_sets[0].cells[0][0] = Cell::number(40.0);
    pow.data_sets[0].cells[1][0] = Cell::number(35.0);
    pow.data_sets[0].cells[2][0] = Cell::number(25.0);
    let mut doc_pow = ProjectDocument::new("PoW").expect("doc");
    doc_pow.add_data_sheet(DataSheet::new("pow-1", "Slices", TableArchetype::PartsOfWhole(pow)).expect("ds")).expect("add");
    for layout in [PartsOfWholeLayout::Pie, PartsOfWholeLayout::Donut, PartsOfWholeLayout::StackedFractionBar] {
        let mut g_uni = make_graph("g-pow", &doc_pow.data_sheets[0]);
        g_uni.spec.palette = PaletteId::MonochromePrint;
        g_uni.spec.figure_style.profile = FigureStyleProfile::UnifiedV1;
        g_uni.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout, show_center_total: false };
        let s_uni = compile_guarded(doc_pow.clone(), g_uni.clone());
        let hatch_uni = count_hatch_segments_in_bounds(&s_uni, (0.0, 0.0, s_uni.width_pt, s_uni.height_pt));
        assert!(hatch_uni > 0, "{layout:?} under MonochromePrint UnifiedV1 should emit hatch vectors");

        let mut g_leg = g_uni;
        g_leg.spec.figure_style.profile = FigureStyleProfile::LegacyV1;
        let s_leg = compile_guarded(doc_pow.clone(), g_leg);
        let hatch_leg = count_hatch_segments_in_bounds(&s_leg, (0.0, 0.0, s_leg.width_pt, s_leg.height_pt));
        assert_eq!(hatch_leg, 0, "{layout:?} under LegacyV1 must preserve unhatched output");
    }

    // 3. Contingency stacked bars with explicit FillPattern
    let mut ctab = ContingencyTable::new(2, 2).expect("cont");
    ctab.data_sets[0].cells[0][0] = Cell::number(15.0);
    ctab.data_sets[0].cells[1][0] = Cell::number(30.0);
    ctab.data_sets[1].cells[0][0] = Cell::number(25.0);
    ctab.data_sets[1].cells[1][0] = Cell::number(10.0);
    let mut doc_cont = ProjectDocument::new("Contingency").expect("doc");
    doc_cont.add_data_sheet(DataSheet::new("ct-1", "Counts", TableArchetype::Contingency(ctab)).expect("ds")).expect("add");
    let mut g_cont = make_graph("g-ct", &doc_cont.data_sheets[0]);
    g_cont.spec.grouped_arrangement = GroupedArrangement::Stacked;
    g_cont.spec.series[0].fill_pattern = FillPattern::ForwardDiagonal;
    g_cont.spec.series[1].fill_pattern = FillPattern::Horizontal;
    let s_cont = compile_guarded(doc_cont, g_cont);
    let cp = s_cont.plot_rect_pt;
    assert!(count_hatch_segments_in_bounds(&s_cont, (cp.x, cp.y, cp.right(), cp.bottom())) > 0);
}

#[test]
fn raincloud_gdo_vertical_and_horizontal_have_non_overlapping_bands_and_determinism() {
    let vals_a = [3.0, 4.2, 4.5, 4.8, 5.0, 5.1, 5.5, 6.0, 6.4, 7.8];
    let vals_b = [6.0, 6.5, 7.0, 7.2, 7.3, 7.8, 8.1, 8.5, 9.0, 10.2];
    let (doc, _id) = column_doc(&[("Baseline", &vals_a), ("Treated", &vals_b)]);

    for (orient, style) in [
        (CartesianOrientation::Vertical, ReplicateOverlayStyle::DeterministicBeeswarm),
        (CartesianOrientation::Horizontal, ReplicateOverlayStyle::AlignedColumn),
    ] {
        let mut gs = make_graph("g-rc", &doc.data_sheets[0]);
        gs.spec.orientation = orient;
        for s in &mut gs.spec.series {
            s.gdo = GraphicalDataObject::Raincloud {
                fill_color: Rgba8::rgba(86, 180, 233, 180),
                stroke_color: Rgba8::BLACK,
                whiskers: WhiskerMethod::Tukey1_5Iqr,
                clip_to_observed_range: true,
                point_style: style,
                marker: None,
            };
        }

        let s1 = compile_guarded(doc.clone(), gs.clone());
        let s2 = compile_guarded(doc.clone(), gs);
        assert_scenes_bit_identical(&s1, &s2);
        assert_all_primitives_finite(&s1);
        assert!(preflight_check_scene(&s1).is_empty());

        let plot = s1.plot_rect_pt;
        // Violin polygons have many vertices (> 20); compact boxes are filled 4-vertex rects; raw dots are plotted points.
        assert_eq!(s1.plotted_points.len(), vals_a.len() + vals_b.len(), "all raw observations should be plotted");

        let mut violin_polys = Vec::new();
        let mut box_rects = Vec::new();
        for prim in &s1.primitives {
            if let ScenePrimitive::Path { path, fill: Some(_), clip: Some(_), .. } = prim
                && let Some((x0, y0, x1, y1)) = path_bbox(path)
                && x0 >= plot.x - 1.0
                && x1 <= plot.right() + 1.0
                && y0 >= plot.y - 1.0
                && y1 <= plot.bottom() + 1.0
            {
                let has_curves = path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. } | PathCmd::QuadTo { .. }));
                if path.commands.len() > 20 || (has_curves && path.commands.len() > 6) {
                    violin_polys.push((x0, y0, x1, y1));
                } else if !has_curves && path.commands.len() <= 6 && (x1 - x0) > 1.5 && (y1 - y0) > 1.5 {
                    box_rects.push((x0, y0, x1, y1));
                }
            }
        }
        assert_eq!(violin_polys.len(), 2, "expected 2 half-violin polygons for {orient:?}");
        assert_eq!(box_rects.len(), 2, "expected 2 compact IQR boxes for {orient:?}");

        // Verify transverse separation between violin polygon, compact box, and every raw point in each group.
        let half_split = if orient == CartesianOrientation::Vertical { 0.5 * (plot.x + plot.right()) } else { 0.5 * (plot.y + plot.bottom()) };
        for g in 0..2 {
            let in_group = |coord: f64| if g == 0 { coord < half_split } else { coord >= half_split };
            let vp = violin_polys
                .iter()
                .copied()
                .find(|bb| in_group(if orient == CartesianOrientation::Vertical { 0.5 * (bb.0 + bb.2) } else { 0.5 * (bb.1 + bb.3) }))
                .expect("group violin");
            let bx = box_rects
                .iter()
                .copied()
                .find(|bb| in_group(if orient == CartesianOrientation::Vertical { 0.5 * (bb.0 + bb.2) } else { 0.5 * (bb.1 + bb.3) }))
                .expect("group box");
            if orient == CartesianOrientation::Vertical {
                // Points lie left of box; box lies left of half-violin.
                assert!(bx.2 <= vp.0 + 0.05, "box right {} should not overlap violin left {}", bx.2, vp.0);
                let group_pts: Vec<f64> = s1.plotted_points.iter().map(|p| p.center_pt.x).filter(|&x| in_group(x)).collect();
                assert_eq!(group_pts.len(), 10);
                for px in group_pts {
                    assert!(px < bx.0, "dot x {px} must stay left of box left {}", bx.0);
                }
            } else {
                // Horizontal: points lie outside box Y band; box is disjoint from violin on Y.
                let disjoint_bv = bx.1 >= vp.3 - 0.05 || bx.3 <= vp.1 + 0.05;
                assert!(disjoint_bv, "horizontal box {bx:?} and violin {vp:?} must not overlap on Y");
                let group_pts: Vec<f64> = s1.plotted_points.iter().map(|p| p.center_pt.y).filter(|&y| in_group(y)).collect();
                assert_eq!(group_pts.len(), 10);
                for py in group_pts {
                    assert!(py < bx.1 || py > bx.3, "dot y {py} must stay outside box Y range [{}, {}]", bx.1, bx.3);
                }
            }
        }
    }
}

#[test]
fn raincloud_gdo_supports_grouped_nested_multivariate_and_degenerate_inputs() {
    // 1. Grouped Raincloud
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(5), 2, 2).expect("grp");
    for (ci, ds) in grp.data_sets.iter_mut().enumerate() {
        for (ri, row) in ds.cells.iter_mut().enumerate() {
            for (si, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(5.0 + (ci as f64) * 3.0 + (ri as f64) * 2.0 + (si as f64) * 0.4);
            }
        }
    }
    let mut doc_grp = ProjectDocument::new("Grouped Raincloud").expect("doc");
    doc_grp.add_data_sheet(DataSheet::new("grp-1", "Grouped", TableArchetype::Grouped(grp)).expect("ds")).expect("add");
    let mut g_grp = make_graph("g-grp", &doc_grp.data_sheets[0]);
    for s in &mut g_grp.spec.series {
        s.gdo = GraphicalDataObject::Raincloud {
            fill_color: Rgba8::rgba(0, 158, 115, 180),
            stroke_color: Rgba8::BLACK,
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            clip_to_observed_range: false,
            point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
            marker: None,
        };
    }
    let s_grp = compile_guarded(doc_grp, g_grp);
    assert_all_primitives_finite(&s_grp);
    assert_eq!(s_grp.plotted_points.len(), 20);

    // 2. Nested Raincloud
    let mut nest = NestedTable::new(2, 2, 4).expect("nested");
    for (ci, grp_col) in nest.groups.iter_mut().enumerate() {
        for (ri, row) in grp_col.cells.iter_mut().enumerate() {
            for (si, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(2.0 + (ci as f64) * 4.0 + (ri as f64) + (si as f64) * 0.3);
            }
        }
    }
    let mut doc_nest = ProjectDocument::new("Nested Raincloud").expect("doc");
    doc_nest.add_data_sheet(DataSheet::new("nest-1", "Nested", TableArchetype::Nested(nest)).expect("ds")).expect("add");
    let mut g_nest = make_graph("g-nest", &doc_nest.data_sheets[0]);
    for s in &mut g_nest.spec.series {
        s.gdo = GraphicalDataObject::Raincloud {
            fill_color: Rgba8::rgba(213, 94, 0, 180),
            stroke_color: Rgba8::BLACK,
            whiskers: WhiskerMethod::MinToMax,
            clip_to_observed_range: true,
            point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
            marker: None,
        };
    }
    let s_nest = compile_guarded(doc_nest, g_nest);
    assert_all_primitives_finite(&s_nest);
    // 2 groups × 2 biological units = 4 biological unit summaries plotted as nested observations.
    assert_eq!(s_nest.plotted_points.len(), 4);

    // 3. Multivariate CategoricalSummary with Raincloud
    let mut mv = MultipleVariablesTable::new(2, 8).expect("mv");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].lock_role(VariableRole::Continuous);
    for r in 0..8 {
        mv.variables[0].cells[r] = Cell::text(if r < 4 { "A" } else { "B" });
        mv.variables[1].cells[r] = Cell::number(10.0 + (r as f64) * 1.3);
    }
    let mut doc_mv = ProjectDocument::new("MV Raincloud").expect("doc");
    doc_mv.add_data_sheet(DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");
    let mut g_mv = make_graph("g-mv", &doc_mv.data_sheets[0]);
    g_mv.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary {
            gdo: GraphicalDataObject::Raincloud {
                fill_color: Rgba8::rgba(86, 180, 233, 180),
                stroke_color: Rgba8::BLACK,
                whiskers: WhiskerMethod::Tukey1_5Iqr,
                clip_to_observed_range: true,
                point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
                marker: None,
            },
            y_error_bars: None,
        },
        ..g_mv.spec.multivariate.clone().expect("mv enc")
    });
    let s_mv = compile_guarded(doc_mv, g_mv);
    assert_all_primitives_finite(&s_mv);
    assert_eq!(s_mv.plotted_points.len(), 8);

    // 4. Degenerate column cases: empty, n=1, constant, NaN/Inf, Log10, and PreSummarized fallback
    let mut deg_table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 3).expect("deg");
    deg_table.data_sets[0].title = String::from("Empty");
    deg_table.data_sets[1].title = String::from("Single");
    deg_table.data_sets[1].cells[0][0] = Cell::number(4.0);
    deg_table.data_sets[2].title = String::from("Constant");
    deg_table.data_sets[2].cells = vec![vec![Cell::number(7.5)]; 3].into();
    deg_table.data_sets[3].title = String::from("NonFinite");
    deg_table.data_sets[3].cells = vec![vec![Cell::number(f64::NAN)], vec![Cell::number(f64::INFINITY)], vec![Cell::number(9.0)]].into();
    let mut doc_deg = ProjectDocument::new("Degenerate RC").expect("doc");
    doc_deg.add_data_sheet(DataSheet::new("deg-1", "Deg", TableArchetype::Column(deg_table)).expect("ds")).expect("add");
    let mut g_deg = make_graph("g-deg", &doc_deg.data_sheets[0]);
    g_deg.spec.y_axis.segments[0].scale = AxisScale::Log10;
    for s in &mut g_deg.spec.series {
        s.gdo = GraphicalDataObject::Raincloud {
            fill_color: Rgba8::rgba(86, 180, 233, 180),
            stroke_color: Rgba8::BLACK,
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            clip_to_observed_range: true,
            point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
            marker: None,
        };
    }
    let s_deg = compile_guarded(doc_deg, g_deg);
    assert_all_primitives_finite(&s_deg);

    // 5. Histogram bars with FillPattern
    let (doc_hist, _id) = column_doc(&[("Samples", &[1.0, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0])]);
    let mut g_hist = make_graph("g-hist", &doc_hist.data_sheets[0]);
    g_hist.spec.kind = curvebook_doc::GraphKind::Histogram;
    g_hist.spec.histogram = HistogramSpec::default();
    g_hist.spec.series[0].fill_pattern = FillPattern::Vertical;
    let s_hist = compile_guarded(doc_hist, g_hist);
    let hp = s_hist.plot_rect_pt;
    assert!(count_hatch_segments_in_bounds(&s_hist, (hp.x, hp.y, hp.right(), hp.bottom())) > 0);

    // 6. Pre-summarized column with Raincloud falls back honestly to interval + warning
    let mut presum = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 1, 1).expect("presum");
    presum.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(2.0), Cell::number(6.0)];
    let mut doc_ps = ProjectDocument::new("PreSum RC").expect("doc");
    doc_ps.add_data_sheet(DataSheet::new("ps-1", "PreSum", TableArchetype::Column(presum)).expect("ds")).expect("add");
    let mut g_ps = make_graph("g-ps", &doc_ps.data_sheets[0]);
    g_ps.spec.series[0].gdo = GraphicalDataObject::Raincloud {
        fill_color: Rgba8::rgba(86, 180, 233, 180),
        stroke_color: Rgba8::BLACK,
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        clip_to_observed_range: true,
        point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
        marker: None,
    };
    let s_ps = compile_guarded(doc_ps, g_ps);
    assert_all_primitives_finite(&s_ps);
    assert!(
        s_ps.warnings.iter().any(|w| w.code == "raincloud_unsupported_pre_summarized"),
        "expected presummarized fallback warning, got {:?}",
        s_ps.warnings
    );
}

#[test]
fn raincloud_draws_points_with_series_marker_shape_and_fill() {
    use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle, PaletteId};

    let (doc, _id) = column_doc(&[("GroupA", &[1.0, 2.0, 2.5, 3.0, 4.0, 5.0])]);
    let mut gs = make_graph("g-rc-marker", &doc.data_sheets[0]);
    let cloud_fill = gs.spec.palette.color_at(0).with_alpha(180);
    let point_fill = Rgba8::rgb(204, 121, 167);
    gs.spec.series[0].gdo = GraphicalDataObject::Raincloud {
        fill_color: cloud_fill,
        stroke_color: Rgba8::BLACK,
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        clip_to_observed_range: true,
        point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
        marker: Some(MarkerStyle {
            shape: MarkerShape::TriangleUp,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 4.0,
            fill_color: point_fill,
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 0.6,
        }),
    };

    let scene = compile_guarded(doc.clone(), gs.clone());
    assert_eq!(scene.plotted_points.len(), 6);
    // Every triangle marker is a closed 3-vertex polygon (MoveTo + 2 LineTo + Close = 4 cmds) filled with `point_fill`.
    let tri_count = scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { path, fill: Some(fill), clip: Some(_), .. }
                    if fill.color == point_fill
                        && path.commands.len() == 4
                        && matches!(path.commands.first(), Some(PathCmd::MoveTo(_)))
                        && matches!(path.commands.last(), Some(PathCmd::Close))
            )
        })
        .count();
    assert_eq!(tri_count, 6, "expected all 6 raincloud points to render as TriangleUp filled with series marker fill_color");

    // Apply Graph Style palette switch carries over to both cloud fill and marker fill while preserving shape.
    let mut donor = gs.spec.clone();
    donor.palette = PaletteId::PaulTolBright;
    gs.spec.apply_style_from(&donor);
    let expected_swatch = PaletteId::PaulTolBright.color_at(0);
    let m = gs.spec.series[0].gdo.marker_style().expect("raincloud marker style");
    assert_eq!(m.shape, MarkerShape::TriangleUp);
    assert_eq!(m.fill_color.with_alpha(255), expected_swatch.with_alpha(255));
}

#[test]
fn figure_style_group3_and_group4_roles_produce_measurable_scene_changes() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, ErrorBarMetric, ErrorBarSpec, FigureStyle, OneWayAnovaSpec, PairwiseBracketSpec,
        PairwiseComparisonRecord, ResultSheet, SubcolumnMode, XyTable,
    };
    use curvebook_palette::MarkerShape;

    // 1. XY graph with 2 series, Y error bars, and visible legend -> verify error_bar_pt,
    //    error_cap_width_pt, marker_diameter_pt, marker_outline_pt, shape_cycle, legend_pt, and spacing roles.
    let mut doc = ProjectDocument::new("FigureStyleRoles").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 3).unwrap();
    xy.data_sets[0].title = String::from("Control Vehicle");
    xy.data_sets[1].title = String::from("Treated 10 uM");
    for r in 0..3 {
        xy.set_x_cell(r, Cell::number((r + 1) as f64)).unwrap();
        for (s, ds) in xy.data_sets.iter_mut().enumerate() {
            for (rep, cell) in ds.cells[r].iter_mut().enumerate() {
                let y = (r + 1) as f64 * (s + 2) as f64 + (rep as f64 - 1.0) * 0.4;
                *cell = Cell::number(y);
            }
        }
    }
    let ds_xy = DataSheet::new("ds-xy", "XY", TableArchetype::Xy(xy)).unwrap();
    let mut gs_xy = make_graph("g-xy-roles", &ds_xy);
    gs_xy.spec.figure_style = FigureStyle::unified_v1();
    gs_xy.spec.legend.visible = true;
    gs_xy.spec.legend.mode = curvebook_doc::LegendMode::LegendOnly;
    for s in &mut gs_xy.spec.series {
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    }
    doc.add_data_sheet(ds_xy).unwrap();

    let base_scene = compile_guarded(doc.clone(), gs_xy.clone());

    let mut styled_xy = gs_xy.clone();
    styled_xy.spec.figure_style.stroke_roles.error_bar_pt = Some(2.6);
    styled_xy.spec.figure_style.stroke_roles.error_cap_width_pt = Some(9.0);
    styled_xy.spec.figure_style.marker_role.diameter_pt = Some(10.0);
    styled_xy.spec.figure_style.marker_role.outline_pt = Some(2.4);
    styled_xy.spec.figure_style.marker_role.shape_cycle = Some(vec![MarkerShape::Diamond, MarkerShape::Cross]);
    styled_xy.spec.figure_style.type_roles.legend_pt = Some(11.5);
    styled_xy.spec.figure_style.spacing.xl_pt = Some(22.0);
    styled_xy.spec.figure_style.spacing.md_pt = Some(12.0);
    let styled_scene = compile_guarded(doc.clone(), styled_xy);

    let has_stroke_width = |scene: &curvebook_chart::ChartScene, target: f64| {
        scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(s), .. } if (s.width_pt - target).abs() < 1e-6))
    };
    assert!(!has_stroke_width(&base_scene, 2.6), "baseline should not emit 2.6 pt error bars");
    assert!(has_stroke_width(&styled_scene, 2.6), "stroke_roles.error_bar_pt override must affect error bar strokes");
    assert!(!has_stroke_width(&base_scene, 2.4), "baseline should not emit 2.4 pt marker outlines");
    assert!(has_stroke_width(&styled_scene, 2.4), "marker_role.outline_pt override must affect marker outlines");

    // Horizontal error-bar cap segments span error_cap_width_pt = 9.0 pt.
    let has_cap_span = |scene: &curvebook_chart::ChartScene, width_pt: f64| {
        scene.primitives.iter().any(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(s), .. } if (s.width_pt - 2.6).abs() < 1e-6 => {
                path.commands.windows(2).any(|w| match (w[0], w[1]) {
                    (PathCmd::MoveTo(a), PathCmd::LineTo(b)) => (a.y - b.y).abs() < 1e-6 && ((b.x - a.x).abs() - width_pt).abs() < 1e-4,
                    _ => false,
                })
            }
            _ => false,
        })
    };
    assert!(has_cap_span(&styled_scene, 9.0), "stroke_roles.error_cap_width_pt override must widen error bar caps to 9.0 pt");

    // Larger marker_diameter_pt + Diamond shape_cycle produces wider marker bounding boxes.
    let max_marker_span = |scene: &curvebook_chart::ChartScene| {
        scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(_), stroke: Some(_), clip: Some(_) } => {
                    let mut min_x = f64::INFINITY;
                    let mut max_x = f64::NEG_INFINITY;
                    for cmd in &path.commands {
                        if let PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) = cmd {
                            min_x = min_x.min(pt.x);
                            max_x = max_x.max(pt.x);
                        }
                    }
                    (min_x.is_finite() && max_x.is_finite()).then_some(max_x - min_x)
                }
                _ => None,
            })
            .fold(0.0_f64, f64::max)
    };
    assert!(
        max_marker_span(&styled_scene) > max_marker_span(&base_scene) + 3.0,
        "marker_role.diameter_pt + shape_cycle override must enlarge/reshape markers ({} vs {})",
        max_marker_span(&styled_scene),
        max_marker_span(&base_scene)
    );

    // Legend font size and right gutter spacing respond to legend_pt and spacing_xl_pt.
    assert!(
        styled_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if (t.font_size_pt - 11.5).abs() < 1e-6)),
        "type_roles.legend_pt override must change legend text font size to 11.5 pt"
    );
    assert!(
        (styled_scene.plot_rect_pt.width - base_scene.plot_rect_pt.width).abs() > 1.0,
        "spacing_xl_pt + legend_pt overrides must adjust reserved right legend gutter"
    );

    // 2. Column graph pairwise bracket vertical step responds to spacing.xl_pt when brackets stack.
    let (mut col_doc, col_id) = column_doc(&[("Ctrl", &[4.0, 4.5, 5.0]), ("Drug", &[4.1, 4.6, 5.1]), ("High", &[4.2, 4.7, 5.2])]);
    let mut rs = ResultSheet::new(AnalysisSpec::new("res-pw", col_id, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap()).unwrap();
    rs.pairwise_comparisons = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("Ctrl"),
            label_b: String::from("Drug"),
            estimate_diff: Some(-3.0),
            raw_p_or_q: 0.02,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 2,
            label_a: String::from("Ctrl"),
            label_b: String::from("High"),
            estimate_diff: Some(-6.0),
            raw_p_or_q: 0.002,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
    ];
    col_doc.add_result_sheet(rs).unwrap();
    let mut gs_col = make_graph("g-col-spacing", &col_doc.data_sheets[0]);
    gs_col.spec.figure_style = FigureStyle::unified_v1();
    gs_col.spec.y_axis.segments[0].min = Some(0.0);
    gs_col.spec.y_axis.segments[0].max = Some(15.0);
    gs_col.spec.comparisons = vec![
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res-pw"),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::SummaryStars,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 8.5,
            bracket_step_pt: None,
            cells: None,
        },
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res-pw"),
            group_a: 0,
            group_b: 2,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::SummaryStars,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 8.5,
            bracket_step_pt: None,
            cells: None,
        },
    ];
    let col_base = compile_guarded(col_doc.clone(), gs_col.clone());
    let mut gs_col_wide = gs_col;
    gs_col_wide.spec.figure_style.spacing.xl_pt = Some(28.0);
    let col_wide = compile_guarded(col_doc, gs_col_wide);

    let bracket_y = |scene: &curvebook_chart::ChartScene, label: &str| {
        scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text() == label => Some(t.anchor_pt.y),
                _ => None,
            })
            .expect("bracket label text")
    };
    let step_base = (bracket_y(&col_base, "*") - bracket_y(&col_base, "**")).abs();
    let step_wide = (bracket_y(&col_wide, "*") - bracket_y(&col_wide, "**")).abs();
    assert!(
        step_wide > step_base + 5.0,
        "spacing.xl_pt override must widen stacked comparison bracket vertical step ({step_wide:.2} vs {step_base:.2})"
    );
}

#[test]
fn f46_xy_default_color_and_survival_km_fallback_follow_palette_slot() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CurveSamplePoint, DataSheet, FittedCurveOverlay, GraphKind, GraphSheet, GraphicalDataObject,
        NonlinearFitSpec, ProjectDocument, RegressionOverlaySpec, ReplicateLineMode, ResultSheet, ResultStatus, SheetId, SubcolumnMode,
        SurvivalTable, TableArchetype, XyTable,
    };
    use curvebook_palette::PaletteId;

    // 1. XY series default_color (inherited by fitted curve overlay) uses palette_slot.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3).expect("xy");
    for r in 0..3 {
        xy.set_x_cell(r, Cell::number((r + 1) as f64)).expect("x");
        xy.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[1].cells[r][0] = Cell::number((r + 2) as f64);
    }
    let ds_xy = DataSheet::new(SheetId::new("xy-ps"), "XyPs", TableArchetype::Xy(xy)).expect("ds");
    let mut rs_fit = ResultSheet::new(
        AnalysisSpec::new("res-xy-ps", "xy-ps", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("straight_line")))).expect("spec"),
    )
    .expect("rs");
    rs_fit.status = ResultStatus::UpToDate;
    rs_fit.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 1,
        equation_id: "straight_line".into(),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 1.0, y: 2.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 3.0, y: 4.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    let mut gs_xy = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-ps"), &ds_xy).expect("gs");
    gs_xy.spec.set_palette(PaletteId::OkabeIto);
    gs_xy.spec.series.try_remove(0); // Only data_set_index = 1 remains at idx = 0.
    gs_xy.spec.series[0].palette_slot = Some(4);
    gs_xy.spec.series[0].gdo =
        GraphicalDataObject::ScatterAndLine { marker: None, line: None, replicate_lines: ReplicateLineMode::default(), area_fill: None };
    gs_xy.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: rs_fit.id.clone(),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let mut doc_xy = ProjectDocument::default();
    doc_xy.add_data_sheet(ds_xy).expect("add ds");
    doc_xy.add_result_sheet(rs_fit).expect("add rs");
    let sc_xy = curvebook_chart::compile_graph(&gs_xy, &doc_xy).expect("compile xy");
    let want_xy = gs_xy.spec.palette.color_at(4);
    let wrong_xy = gs_xy.spec.palette.color_at(0);
    assert!(
        sc_xy.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), .. } if st.color == want_xy)),
        "XY default_color must render palette_slot 4 ({want_xy:?})"
    );
    assert!(
        !sc_xy.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), .. } if st.color == wrong_xy)),
        "XY default_color must not use raw idx 0 ({wrong_xy:?})"
    );

    // 2. Survival km_series_style fallback uses palette_slot when GDO is non-KaplanMeierStep.
    let mut surv = SurvivalTable::new(2, 3).expect("surv");
    surv.cohorts[0].title = "Inserted".into();
    surv.cohorts[1].title = "CohortB".into();
    for (r, t) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[1].cells[r][0] = Cell::number(1.0);
    }
    let ds_surv = DataSheet::new(SheetId::new("surv-ps"), "SurvPs", TableArchetype::Survival(surv)).expect("ds");
    let mut gs_surv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-surv-ps"), &ds_surv).expect("gs");
    gs_surv.spec.kind = GraphKind::Survival;
    gs_surv.spec.set_palette(PaletteId::OkabeIto);
    gs_surv.spec.series.try_remove(0); // Only cohort index 1 remains at position 0.
    gs_surv.spec.series[0].palette_slot = Some(4);
    gs_surv.spec.series[0].gdo =
        GraphicalDataObject::ScatterAndLine { marker: None, line: None, replicate_lines: ReplicateLineMode::default(), area_fill: None };
    let mut doc_surv = ProjectDocument::default();
    doc_surv.add_data_sheet(ds_surv).expect("add ds");
    let sc_surv = curvebook_chart::compile_graph(&gs_surv, &doc_surv).expect("compile surv");
    let want_surv = gs_surv.spec.palette.color_at(4);
    let wrong_surv = gs_surv.spec.palette.color_at(0);
    assert!(
        sc_surv.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), .. } if st.color == want_surv)),
        "Survival KM fallback color must use palette_slot 4 ({want_surv:?})"
    );
    assert!(
        !sc_surv.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { stroke: Some(st), .. } if st.color == wrong_surv)),
        "Survival KM fallback color must not use fallback_idx 0 ({wrong_surv:?})"
    );
}
