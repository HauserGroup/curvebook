//! Parts-of-whole figure builders (pie, donut, and stacked fraction bar).

use std::f64::consts::PI;

use curvebook_doc::{GraphSheet, GraphSpec, GraphicalDataObject, PartsOfWholeLayout, ProjectDocument, SeriesSpec, TableArchetype};
use curvebook_palette::{FillPattern, LineDashStyle, Rgba8};
use curvebook_text::{RichText, parse_markup};

use super::shared::{PlotMarginConfig, resolve_fresh_data_sheet_or_upstream, solid_stroke, update_plot_rect_for_labels, wedge_path};
use crate::markers::MarkerSizingMode;
use crate::scales::{LegendEntry, LegendPlacement, render_legend_with_placement};
use crate::scene::{ChartError, ChartScene, ChartWarning, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor};

// ============================================================================
// 3. Parts-of-Whole (Pie, Donut, StackedFractionBar)
// ============================================================================

pub(super) fn compile_parts_of_whole(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let (layout_mode, show_center_total) = resolve_parts_of_whole_style(&graph.spec.series);
    let slices = extract_parts_of_whole_slices(graph, doc, &mut scene.warnings);
    if slices.is_empty() {
        scene.warnings.push(ChartWarning::new("empty_parts_of_whole", "no non-negative parts-of-whole slices available"));
        return Ok(());
    }

    let style = crate::resolve_figure_style(doc, &graph.spec);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let slice_count = slices.len();
    let mut legend_entries = Vec::with_capacity(slice_count);
    for (idx, slice) in slices.iter().enumerate() {
        let color = graph.spec.palette.color_at(idx);
        let pattern = resolve_slice_fill_pattern(&graph.spec, idx, slice_count, legacy_v1);
        let name = if slice.label.trim().is_empty() { format!("Slice {}", idx + 1) } else { slice.label.clone() };
        legend_entries.push(LegendEntry::patterned_box_swatch(
            format!("{name} ({:.1}%)", slice.fraction * 100.0),
            color,
            Some(Rgba8::BLACK),
            pattern,
        ));
    }

    let info_id = doc.paired_info_sheet_id(&graph.spec.primary_source_sheet_id);
    let legend_box_width_pt =
        crate::scales::auto_legend_box_width_pt(&graph.spec.legend, legend_entries.iter().map(|e| e.label.as_str()), doc, info_id, typography);
    let _ = update_plot_rect_for_labels(
        scene,
        &graph.spec,
        &[],
        PlotMarginConfig { has_legend: true, legend_box_width_pt, suppress_y_axis_labels: true, ..PlotMarginConfig::default() },
        typography,
    );

    match layout_mode {
        PartsOfWholeLayout::Pie => render_pie_or_donut(scene, &graph.spec, &style, &slices, 0.0, false),
        PartsOfWholeLayout::Donut => render_pie_or_donut(scene, &graph.spec, &style, &slices, 0.56, show_center_total),
        PartsOfWholeLayout::StackedFractionBar => render_stacked_fraction_bar(scene, &graph.spec, &style, &slices),
    }

    scene.with_group("legend", |scene| {
        let _ = render_legend_with_placement(
            &graph.spec.legend,
            &legend_entries,
            doc,
            info_id,
            LegendPlacement {
                outside_right: true,
                marker_sizing: MarkerSizingMode::from_profile(style.profile),
                style: Some(style),
                ..Default::default()
            },
            scene,
            typography,
        );
    });
    Ok(())
}

fn resolve_slice_fill_pattern(spec: &GraphSpec, idx: usize, slice_count: usize, legacy_v1: bool) -> FillPattern {
    let explicit = spec
        .series
        .get(idx)
        .map(|s| s.fill_pattern)
        .filter(|&p| p != FillPattern::Solid)
        .or_else(|| {
            if spec.palette == curvebook_palette::PaletteId::MonochromePrint && !legacy_v1 {
                None
            } else {
                spec.series.first().map(|s| s.fill_pattern).filter(|&p| p != FillPattern::Solid)
            }
        })
        .unwrap_or(FillPattern::Solid);
    crate::hatching::resolve_fill_pattern(explicit, spec.palette, idx, slice_count, legacy_v1)
}

fn resolve_parts_of_whole_style(series: &[SeriesSpec]) -> (PartsOfWholeLayout, bool) {
    for s in series {
        if let GraphicalDataObject::PartsOfWhole { layout, show_center_total } = s.gdo {
            return (layout, show_center_total);
        }
    }
    (PartsOfWholeLayout::Donut, true)
}

fn extract_parts_of_whole_slices(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Vec<curvebook_doc::SliceFraction> {
    let Some(ds) = resolve_fresh_data_sheet_or_upstream(doc, &graph.spec.primary_source_sheet_id, warnings) else { return Vec::new() };
    let series_idx = graph.spec.series.first().map_or(0, |s| s.data_set_index);
    match &ds.archetype {
        TableArchetype::PartsOfWhole(pow) => match pow.fractions_for_series(series_idx) {
            Ok(slices) => slices,
            Err(err) => {
                warnings.push(ChartWarning::new("invalid_slice_value", format!("figure not drawn: {err}")));
                Vec::new()
            }
        },
        TableArchetype::Column(col) => {
            let Some(col_data) = col.data_sets.get(series_idx) else { return Vec::new() };
            let mut raw = Vec::new();
            let mut max_val = 0.0_f64;
            let mut negative = 0_usize;
            for (r, subs) in col_data.cells.iter().enumerate() {
                if let Some(val) = subs.first().and_then(|c| c.active_number())
                    && val.is_finite()
                    && val >= 0.0
                {
                    if val > max_val {
                        max_val = val;
                    }
                    let lbl = col.row_titles.get(r).cloned().unwrap_or_else(|| format!("Item {}", r + 1));
                    raw.push((r, lbl, val));
                } else if subs.first().and_then(|c| c.active_number()).is_some() {
                    negative += 1;
                }
            }
            if negative > 0 {
                let message = format!("{negative} value(s) left out of the figure: a slice cannot be negative");
                warnings.push(ChartWarning::new("negative_slices_omitted", message));
            }
            let scaled_total = if max_val > 0.0 {
                let scaled: Vec<f64> = raw.iter().map(|(_, _, val)| *val / max_val).collect();
                curvebook_math::sum::sum(&scaled)
            } else {
                0.0
            };
            raw.into_iter()
                .map(|(row, label, value)| curvebook_doc::SliceFraction {
                    row,
                    label,
                    value,
                    fraction: if max_val > 0.0 && scaled_total > 0.0 && scaled_total.is_finite() { (value / max_val) / scaled_total } else { 0.0 },
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

fn render_pie_or_donut(
    scene: &mut ChartScene,
    spec: &GraphSpec,
    style: &crate::ResolvedFigureStyle,
    slices: &[curvebook_doc::SliceFraction],
    inner_ratio: f64,
    show_center_total: bool,
) {
    let r = scene.plot_rect_pt;
    let cx = r.x + r.width * 0.5;
    let cy = r.y + r.height * 0.5;
    let r_outer = (r.width.min(r.height) * 0.43).max(16.0);
    let r_inner = r_outer * inner_ratio;
    let border = solid_stroke(Rgba8::WHITE, 1.0, LineDashStyle::Solid);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let slice_count = slices.len();

    let mut angle = -PI * 0.5;
    let mut total_val = 0.0;
    for (idx, slice) in slices.iter().enumerate() {
        total_val += slice.value;
        let sweep = slice.fraction * 2.0 * PI;
        if sweep <= 1e-6 {
            continue;
        }
        let end_angle = angle + sweep;
        let path = wedge_path(cx, cy, r_outer, r_inner, angle, end_angle);
        let fill_color = spec.palette.color_at(idx);
        let pattern = resolve_slice_fill_pattern(spec, idx, slice_count, legacy_v1);
        let group_id = crate::cartesian::series_group_id(idx, &slice.label);
        scene.with_group(group_id, |scene| {
            crate::hatching::emit_patterned_path(
                &mut scene.primitives,
                path,
                fill_color,
                pattern,
                Some(border),
                None,
                crate::hatching::HatchMetrics::PLOT,
            );
        });
        angle = end_angle;
    }

    if show_center_total && inner_ratio > 0.05 {
        if total_val.is_finite() {
            let num_str = crate::xy::format_point_value(total_val);
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: parse_markup(&format!("<b>Total: {num_str}</b>")),
                anchor_pt: PointPt::new(cx, cy + 3.5),
                anchor: TextAnchor::Middle,
                font_size_pt: style.donut_center_pt,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        } else if !scene.warnings.iter().any(|w| w.code == "parts_of_whole_total_overflow") {
            scene.warnings.push(ChartWarning::new(
                "parts_of_whole_total_overflow",
                "parts-of-whole slice sum overflowed finite f64 range; donut center total omitted",
            ));
        }
    }
}

fn render_stacked_fraction_bar(
    scene: &mut ChartScene,
    spec: &GraphSpec,
    style: &crate::ResolvedFigureStyle,
    slices: &[curvebook_doc::SliceFraction],
) {
    let r = scene.plot_rect_pt;
    let max_bottom = (scene.height_pt - 2.0).max(r.y + 12.0);
    let avail_h = (max_bottom - r.y).max(12.0);
    let mut bar_h = crate::clamp_f64_safe(r.height * 0.36, 24.0, 56.0);
    let mut axis_gap = 10.0;
    let mut tick_len = 3.5;
    let mut tick_font_pt = style.tick_pt;
    let mut label_offset = 12.0;
    let mut desc = (tick_font_pt * 0.28).max(2.0);
    let mut bar_y = r.y + (r.height - bar_h) * 0.5;
    let total_below_bar = axis_gap + label_offset + desc;
    if bar_y + bar_h + total_below_bar > max_bottom {
        if bar_h + total_below_bar <= avail_h {
            bar_y = (max_bottom - bar_h - total_below_bar).max(r.y);
        } else {
            let scale = crate::clamp_f64_safe(avail_h / (bar_h + total_below_bar), 0.25, 1.0);
            tick_font_pt = crate::clamp_f64_safe(style.tick_pt * scale, 5.0, style.tick_pt);
            desc = (tick_font_pt * 0.25).max(1.5);
            axis_gap = (10.0 * scale).max(2.0);
            tick_len = (3.5 * scale).max(1.5);
            label_offset = (tick_font_pt + tick_len + 1.0).min((12.0 * scale).max(tick_font_pt + 1.0));
            let chrome_h = axis_gap + label_offset + desc;
            bar_h = (avail_h - chrome_h).max(4.0);
            bar_y = r.y;
            if bar_y + bar_h + chrome_h > max_bottom {
                let excess = bar_y + bar_h + chrome_h - max_bottom;
                bar_y = (bar_y - excess).max(1.0);
            }
        }
    }
    let border = solid_stroke(Rgba8::WHITE, style.data_line_pt, LineDashStyle::Solid);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let slice_count = slices.len();

    let mut cursor_x = r.x;
    for (idx, slice) in slices.iter().enumerate() {
        let seg_w = slice.fraction * r.width;
        if !seg_w.is_finite() || seg_w <= 0.0 {
            continue;
        }
        let x0 = cursor_x;
        cursor_x += seg_w;
        if seg_w <= 0.5 {
            continue;
        }
        let rect = RectPt::new(x0, bar_y, seg_w, bar_h);
        let pattern = resolve_slice_fill_pattern(spec, idx, slice_count, legacy_v1);
        crate::hatching::emit_patterned_rect(
            &mut scene.primitives,
            rect,
            spec.palette.color_at(idx),
            pattern,
            Some(border),
            None,
            crate::hatching::HatchMetrics::PLOT,
        );
    }

    let axis_y = bar_y + bar_h + axis_gap;
    let axis_stroke = solid_stroke(Rgba8::BLACK, style.axis_pt, LineDashStyle::Solid);
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(r.x, axis_y), PointPt::new(r.right(), axis_y)),
        fill: None,
        stroke: Some(axis_stroke),
        clip: None,
    });
    for pct in [0, 25, 50, 75, 100] {
        let x = r.x + ((pct as f64) / 100.0) * r.width;
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(x, axis_y), PointPt::new(x, axis_y + tick_len)),
            fill: None,
            stroke: Some(axis_stroke),
            clip: None,
        });
        let anchor = if pct == 0 && x < 8.0 {
            TextAnchor::Start
        } else if pct == 100 && scene.width_pt - x < 12.0 {
            TextAnchor::End
        } else {
            TextAnchor::Middle
        };
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(format!("{pct}%")),
            anchor_pt: PointPt::new(x, axis_y + label_offset),
            anchor,
            font_size_pt: tick_font_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        Cell, DataSheet, GraphKind, GraphSheet, GraphicalDataObject, PartsOfWholeLayout, PartsOfWholeTable, ProjectDocument, SheetId, SizePt,
        SurvivalTable, TableArchetype,
    };
    use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

    use crate::{ScenePrimitive, TextAnchor, compile_graph};

    #[test]
    fn stacked_fraction_bar_and_ticks_fit_short_canvas() {
        let mut pow = PartsOfWholeTable::new(1, 3).expect("pow table");
        pow.slice_labels = vec!["Alpha".into(), "Beta".into(), "Gamma".into()];
        for (r, v) in [30.0, 45.0, 25.0].into_iter().enumerate() {
            pow.data_sets[0].cells[r][0] = Cell::number(v);
        }
        let ds = DataSheet::new(SheetId::new("pow-short"), "PowShort", TableArchetype::PartsOfWhole(pow)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pow-short"), &ds).expect("gs");
        gs.spec.kind = GraphKind::PartsOfWhole;
        gs.spec.canvas_size_pt = SizePt { width: 240.0, height: 72.0 };
        gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, show_center_total: false };
        let scene = compile_graph(&gs, &doc).expect("compile");
        let mut saw_ticks = 0;
        for p in &scene.primitives {
            if let ScenePrimitive::Text(t) = p
                && t.rich.plain_text().ends_with('%')
            {
                saw_ticks += 1;
                assert!(t.anchor_pt.y <= scene.height_pt, "tick '{}' baseline {} > height {}", t.rich.plain_text(), t.anchor_pt.y, scene.height_pt);
            }
        }
        assert_eq!(saw_ticks, 5);
    }

    #[test]
    fn survival_nar_rows_and_long_cohort_labels_stay_within_canvas() {
        let mut surv = SurvivalTable::new(8, 4).expect("surv");
        for c in 0..8 {
            surv.cohorts[c].title = format!("Very Long Cohort Treatment Arm Label {c}");
            for r in 0..4 {
                surv.times[r] = Cell::number((r + 1) as f64 * 5.0);
                surv.cohorts[c].cells[r][0] = Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 });
            }
        }
        let ds = DataSheet::new(SheetId::new("surv-tight"), "SurvTight", TableArchetype::Survival(surv)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-surv-tight"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Survival;
        gs.spec.survival_number_at_risk = true;
        gs.spec.canvas_size_pt = SizePt { width: 220.0, height: 180.0 };
        let scene = compile_graph(&gs, &doc).expect("compile");
        let typo = ExportTypography::default();
        for p in &scene.primitives {
            if let ScenePrimitive::Text(t) = p
                && t.rotation_deg == 0.0
                && t.anchor == TextAnchor::End
                && t.anchor_pt.y > scene.plot_rect_pt.bottom()
            {
                let w = measure_text_pt_with_typography(&t.rich, t.font_size_pt, &typo, None).width_pt;
                assert!(t.anchor_pt.x - w >= -0.5, "NAR label '{}' clipped left: x={} w={}", t.rich.plain_text(), t.anchor_pt.x, w);
                assert!(t.anchor_pt.y <= scene.height_pt, "NAR row '{}' clipped bottom: y={}", t.rich.plain_text(), t.anchor_pt.y);
            }
        }
    }

    #[test]
    fn cb_1742_thin_slices_still_advance_stacked_fraction_bar_position() {
        let mut pow = PartsOfWholeTable::new(1, 51).expect("pow table");
        pow.slice_labels = (0..50).map(|i| format!("Rare{i}")).chain(std::iter::once(String::from("Major"))).collect();
        for r in 0..50 {
            pow.data_sets[0].cells[r][0] = Cell::number(0.1);
        }
        pow.data_sets[0].cells[50][0] = Cell::number(95.0);
        let ds = DataSheet::new(SheetId::new("pow-thin"), "PowThin", TableArchetype::PartsOfWhole(pow)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pow-thin"), &ds).expect("gs");
        gs.spec.kind = GraphKind::PartsOfWhole;
        gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, show_center_total: false };
        let scene = compile_graph(&gs, &doc).expect("compile");
        let r = scene.plot_rect_pt;
        let major_rect = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(_), stroke: Some(_), .. } => path.tight_bounds_pt(),
                _ => None,
            })
            .max_by(|a, b| a.width.total_cmp(&b.width))
            .expect("major 95% slice rect");
        let expected_x = r.x + 0.05 * r.width;
        assert!((major_rect.x - expected_x).abs() < 0.5, "95% slice should start at 5% ({expected_x}), got {}", major_rect.x);
        assert!((major_rect.right() - r.right()).abs() < 0.5, "95% slice should end at 100% ({}), got {}", r.right(), major_rect.right());
    }

    #[test]
    fn extreme_scale_parts_of_whole_scales_fractions_and_omits_inf_donut_total() {
        use curvebook_doc::{ColumnDesignHint, ColumnTable};

        // 1. Column table with [1e308, 1e308] must report 50.0% slices (not 0.0%) and omit "Total: inf".
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col");
        col.row_titles = vec![String::from("Alpha"), String::from("Beta")];
        col.data_sets[0].cells[0][0] = Cell::number(1e308);
        col.data_sets[0].cells[1][0] = Cell::number(1e308);
        let ds_col = DataSheet::new(SheetId::new("col-big"), "ColBig", TableArchetype::Column(col)).expect("ds");

        // 2. PartsOfWhole table with [1e308, 1e308] must likewise report 50.0% and omit "Total: inf".
        let mut pow = PartsOfWholeTable::new(1, 2).expect("pow");
        pow.slice_labels = vec![String::from("Alpha"), String::from("Beta")];
        pow.data_sets[0].cells[0][0] = Cell::number(1e308);
        pow.data_sets[0].cells[1][0] = Cell::number(1e308);
        let ds_pow = DataSheet::new(SheetId::new("pow-big"), "PowBig", TableArchetype::PartsOfWhole(pow)).expect("ds");

        for (tag, ds) in [("column", ds_col), ("pow", ds_pow)] {
            let mut doc = ProjectDocument::default();
            doc.add_data_sheet(ds.clone()).expect("add ds");
            let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{tag}")), &ds).expect("gs");
            gs.spec.kind = GraphKind::PartsOfWhole;
            gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true };
            let scene = compile_graph(&gs, &doc).expect("compile");
            let texts: Vec<String> =
                scene.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect();
            assert!(texts.iter().any(|t| t == "Alpha (50.0%)"), "{tag}: expected Alpha (50.0%), got {texts:?}");
            assert!(texts.iter().any(|t| t == "Beta (50.0%)"), "{tag}: expected Beta (50.0%), got {texts:?}");
            assert!(!texts.iter().any(|t| t.to_ascii_lowercase().contains("inf")), "{tag}: donut center must never render inf: {texts:?}");
            assert!(
                scene.warnings.iter().any(|w| w.code == "parts_of_whole_total_overflow"),
                "{tag}: expected parts_of_whole_total_overflow warning, got {:?}",
                scene.warnings
            );
        }

        // 3. Subnormal [5e-324, 5e-324] Column slices still compute exact 50.0% fractions without underflow.
        let mut sub = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("sub");
        sub.row_titles = vec![String::from("Lo"), String::from("Hi")];
        sub.data_sets[0].cells[0][0] = Cell::number(5e-324);
        sub.data_sets[0].cells[1][0] = Cell::number(5e-324);
        let ds_sub = DataSheet::new(SheetId::new("col-sub"), "ColSub", TableArchetype::Column(sub)).expect("ds");
        let mut doc_sub = ProjectDocument::default();
        doc_sub.add_data_sheet(ds_sub.clone()).expect("add ds");
        let mut gs_sub = GraphSheet::new_uninitialized_for_data(SheetId::new("g-sub"), &ds_sub).expect("gs");
        gs_sub.spec.kind = GraphKind::PartsOfWhole;
        gs_sub.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Pie, show_center_total: false };
        let sc_sub = compile_graph(&gs_sub, &doc_sub).expect("compile");
        let sub_texts: Vec<String> =
            sc_sub.primitives.iter().filter_map(|p| if let ScenePrimitive::Text(t) = p { Some(t.rich.plain_text()) } else { None }).collect();
        assert!(sub_texts.iter().any(|t| t == "Lo (50.0%)"), "subnormal Lo: {sub_texts:?}");
        assert!(sub_texts.iter().any(|t| t == "Hi (50.0%)"), "subnormal Hi: {sub_texts:?}");
    }
}
