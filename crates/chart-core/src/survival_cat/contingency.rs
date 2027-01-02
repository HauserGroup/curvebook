//! Contingency grouped and stacked bar builders (raw counts and 100% proportions).

use curvebook_doc::{
    CategoricalTickSource, GraphSheet, GraphSpec, GraphicalDataObject, GroupedArrangement, ProjectDocument, TableArchetype, TickLabelFormat,
};
use curvebook_palette::{FillPattern, LineDashStyle, Rgba8};

use super::shared::{
    PlotMarginConfig, SegmentedFrameSpec, draw_empty_open_frame, layout_and_render_segmented_chrome, resolve_fresh_data_sheet_or_upstream,
    solid_stroke,
};
use crate::markers::MarkerSizingMode;
use crate::scales::{LegendEntry, LegendPlacement, render_legend_with_placement};
use crate::scene::{ChartError, ChartScene, ChartWarning, RectPt};

// ============================================================================
// 2. Contingency Grouped & Stacked Bars (Counts & 100% Proportions)
// ============================================================================

struct ContingencyMatrix {
    category_labels: Vec<String>,
    series_labels: Vec<String>,
    series_colors: Vec<Rgba8>,
    series_patterns: Vec<FillPattern>,
    /// `counts[cat_idx][series_idx]`; `None` marks an invalid cell omitted with a warning (`CB-1748`).
    counts: Vec<Vec<Option<f64>>>,
}

fn contingency_bar_width_override(spec: &GraphSpec, s_idx: usize) -> Option<f64> {
    spec.series
        .iter()
        .find(|s| s.data_set_index == s_idx)
        .or_else(|| spec.series.first())
        .and_then(|s| s.bar_width_override_pt)
        .filter(|v| v.is_finite() && *v > 0.0)
}

pub(super) fn compile_contingency(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let Some(mat) = extract_contingency_matrix(graph, doc, &mut scene.warnings) else {
        scene.warnings.push(ChartWarning::new("empty_contingency_data", "no contingency counts found"));
        draw_empty_open_frame(scene);
        return Ok(());
    };

    let proportion_scale = detect_proportion_scale(&graph.spec);
    let is_stacked = matches!(graph.spec.grouped_arrangement, GroupedArrangement::Stacked);
    let is_superimposed = matches!(graph.spec.grouped_arrangement, GroupedArrangement::Superimposed);

    let mut values = mat.counts.clone();
    if let Some(scale_top) = proportion_scale {
        for row in &mut values {
            let row_sum: f64 = row.iter().flatten().copied().sum();
            if row_sum > 0.0 {
                for v in row.iter_mut().flatten() {
                    *v = (*v / row_sum) * scale_top;
                }
            }
        }
    }

    let data_max = if let Some(scale_top) = proportion_scale {
        if is_stacked {
            scale_top
        } else {
            let obs_max = values.iter().flat_map(|r| r.iter().flatten()).copied().fold(0.0_f64, f64::max);
            if obs_max > 0.0 { obs_max } else { 1.0 }
        }
    } else if is_stacked {
        values.iter().map(|r| r.iter().flatten().copied().sum::<f64>()).fold(0.0_f64, f64::max).max(1.0)
    } else {
        values.iter().flat_map(|r| r.iter().flatten()).copied().fold(0.0_f64, f64::max).max(1.0)
    };

    let y_hi_bound = if proportion_scale.is_some() && is_stacked { data_max } else { data_max * 1.1 };
    let n_cats = mat.category_labels.len().max(1);
    let x_cat_positions: Vec<(f64, String)> = mat.category_labels.iter().enumerate().map(|(idx, lbl)| ((idx as f64) + 0.5, lbl.clone())).collect();

    let info_id = doc.paired_info_sheet_id(&graph.spec.primary_source_sheet_id);
    let legend_box_width_pt =
        crate::scales::auto_legend_box_width_pt(&graph.spec.legend, mat.series_labels.iter().map(String::as_str), doc, info_id, typography);
    let (x_axis, y_axis, _) = layout_and_render_segmented_chrome(
        scene,
        graph,
        doc,
        &SegmentedFrameSpec {
            x_bounds: (0.0, n_cats as f64),
            y_bounds: (0.0, y_hi_bound),
            y2_bounds: None,
            cat_x: Some(&x_cat_positions),
            cat_y: None,
            margins: PlotMarginConfig { has_legend: !mat.series_labels.is_empty(), legend_box_width_pt, ..PlotMarginConfig::default() },
        },
        typography,
    );

    let r = scene.plot_rect_pt;
    let bar_border = solid_stroke(Rgba8::BLACK, 0.75, LineDashStyle::Solid);
    let mut warned_log_clip = false;
    // Bars that end, or for a stacked bar also start, where the axis has no place for the value.
    let mut cut_bars = 0_usize;
    let off_axis = |v: f64| v.is_finite() && y_axis.map_value(v).is_none();

    for (cat_idx, row_vals) in values.iter().enumerate() {
        let Some((_, center_x)) = x_axis.map_value((cat_idx as f64) + 0.5) else {
            continue;
        };
        let slot_left = x_axis.map_value(cat_idx as f64).map_or(r.x, |(_, pt)| pt);
        let slot_right = x_axis.map_value((cat_idx + 1) as f64).map_or(r.right(), |(_, pt)| pt);
        let slot_w = (slot_right - slot_left).abs().max(8.0);
        if is_stacked {
            let bar_w = contingency_bar_width_override(&graph.spec, 0).unwrap_or_else(|| (slot_w * 0.62).min(48.0));
            let mut acc = 0.0;
            for (s_idx, val_opt) in row_vals.iter().enumerate() {
                let Some(&val) = val_opt.as_ref() else {
                    continue;
                };
                if !val.is_finite() || val <= 0.0 {
                    if val.is_finite() {
                        acc += val;
                    }
                    continue;
                }
                let top_val = acc + val;
                cut_bars += usize::from(off_axis(top_val) || (acc > 0.0 && off_axis(acc)));
                let spans = y_axis.bar_spans(acc, top_val);
                if spans.is_empty() {
                    acc = top_val;
                    continue;
                }
                if acc <= 0.0 && y_axis.map_value(acc).is_none() && !warned_log_clip {
                    scene.warnings.push(ChartWarning::new(
                        "log_axis_floor_clip",
                        "clipped stacked contingency base count 0.0 to lower axis floor on positive-domain Y axis",
                    ));
                    warned_log_clip = true;
                }
                let color = mat.series_colors.get(s_idx).copied().unwrap_or_else(|| graph.spec.palette.color_at(s_idx));
                let pattern = mat.series_patterns.get(s_idx).copied().unwrap_or(FillPattern::Solid);
                for span in spans {
                    let seg_clip = y_axis.segment_clip_rect(r, span.segment_index);
                    let rect =
                        RectPt::new(center_x - bar_w * 0.5, span.start_pt.min(span.end_pt), bar_w, (span.end_pt - span.start_pt).abs().max(0.5));
                    crate::hatching::emit_patterned_rect(
                        &mut scene.primitives,
                        rect,
                        color,
                        pattern,
                        Some(bar_border),
                        Some(seg_clip),
                        crate::hatching::HatchMetrics::PLOT,
                    );
                }
                acc = top_val;
            }
        } else if is_superimposed {
            let default_base_w = (slot_w * 0.62).min(44.0);
            let mut order: Vec<(usize, f64)> = row_vals.iter().enumerate().filter_map(|(i, v)| v.map(|val| (i, val))).collect();
            order.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()).then_with(|| a.0.cmp(&b.0)));
            for (rank, &(s_idx, val)) in order.iter().enumerate() {
                if !val.is_finite() {
                    continue;
                }
                let narrow = (1.0 - 0.12 * (rank as f64).min(4.0)).max(0.35);
                let bar_w = match contingency_bar_width_override(&graph.spec, s_idx) {
                    Some(ov) => ov * narrow,
                    None => (default_base_w * narrow).max(4.0),
                };
                let color = mat.series_colors.get(s_idx).copied().unwrap_or_else(|| graph.spec.palette.color_at(s_idx));
                let pattern = mat.series_patterns.get(s_idx).copied().unwrap_or(FillPattern::Solid);
                cut_bars += usize::from(off_axis(val));
                for span in y_axis.bar_spans(0.0, val) {
                    let seg_clip = y_axis.segment_clip_rect(r, span.segment_index);
                    let rect =
                        RectPt::new(center_x - bar_w * 0.5, span.start_pt.min(span.end_pt), bar_w, (span.end_pt - span.start_pt).abs().max(0.5));
                    crate::hatching::emit_patterned_rect(
                        &mut scene.primitives,
                        rect,
                        color,
                        pattern,
                        Some(bar_border),
                        Some(seg_clip),
                        crate::hatching::HatchMetrics::PLOT,
                    );
                }
            }
        } else {
            let n_s = mat.series_labels.len().max(1);
            let group_ratio = if matches!(graph.spec.grouped_arrangement, GroupedArrangement::Separated) { 0.58 } else { 0.74 };
            let overrides: Vec<Option<f64>> = (0..n_s).map(|s_idx| contingency_bar_width_override(&graph.spec, s_idx)).collect();
            let placements = crate::scales::position::dodge_contingency_bars(center_x, slot_w, n_s, group_ratio, &overrides);
            for (s_idx, val_opt) in row_vals.iter().enumerate() {
                let Some(&(x_left, drawn_w)) = placements.get(s_idx) else { continue };
                let Some(&val) = val_opt.as_ref() else {
                    continue;
                };
                if !val.is_finite() {
                    continue;
                }
                let color = mat.series_colors.get(s_idx).copied().unwrap_or_else(|| graph.spec.palette.color_at(s_idx));
                let pattern = mat.series_patterns.get(s_idx).copied().unwrap_or(FillPattern::Solid);
                cut_bars += usize::from(off_axis(val));
                for span in y_axis.bar_spans(0.0, val) {
                    let seg_clip = y_axis.segment_clip_rect(r, span.segment_index);
                    let rect = RectPt::new(x_left, span.start_pt.min(span.end_pt), drawn_w, (span.end_pt - span.start_pt).abs().max(0.5));
                    crate::hatching::emit_patterned_rect(
                        &mut scene.primitives,
                        rect,
                        color,
                        pattern,
                        Some(bar_border),
                        Some(seg_clip),
                        crate::hatching::HatchMetrics::PLOT,
                    );
                }
            }
        }
    }

    if cut_bars > 0 {
        let message = format!("{cut_bars} bar(s) end outside the axis range or in an axis break, so they are cut off or not drawn");
        scene.warnings.push(ChartWarning::new("axis_segment_out_of_range", message));
    }

    let legend_entries: Vec<LegendEntry> = mat
        .series_labels
        .iter()
        .zip(mat.series_colors.iter().zip(mat.series_patterns.iter()))
        .map(|(lbl, (&col, &pat))| LegendEntry::patterned_box_swatch(lbl.clone(), col, Some(Rgba8::BLACK), pat))
        .collect();
    let style = crate::resolve_figure_style(doc, &graph.spec);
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

fn detect_proportion_scale(spec: &GraphSpec) -> Option<f64> {
    // Only normalize contingency counts to row proportions when the Y axis title explicitly asks
    // for proportions/percentages (never infer normalization from a manual Y-axis max of 1 or 100,
    // which would silently rewrite raw counts on a "Count" chart).
    proportion_scale_for_title(&spec.y_axis.title)
}

fn proportion_scale_for_title(title: &str) -> Option<f64> {
    // Keywords are matched as whole words so "encounters", "accounts", "country", or "discount"
    // never read as "count", and "fractional" or "percentile" never read as a normalization request.
    let title = title.to_ascii_lowercase();
    let has_word = |words: &[&str]| title.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| words.contains(&w));
    if has_word(&["count", "counts"]) {
        return None;
    }
    if has_word(&["proportion", "proportions", "fraction", "fractions"]) {
        Some(1.0)
    } else if title.contains('%') || has_word(&["percent", "percentage", "percentages"]) {
        Some(100.0)
    } else {
        None
    }
}

fn extract_contingency_matrix(graph: &GraphSheet, doc: &ProjectDocument, warnings: &mut Vec<ChartWarning>) -> Option<ContingencyMatrix> {
    let ds = resolve_fresh_data_sheet_or_upstream(doc, &graph.spec.primary_source_sheet_id, warnings)?;
    let by_columns = matches!(graph.spec.x_axis.tick_format, TickLabelFormat::Categorical(CategoricalTickSource::ColumnTitles));
    match &ds.archetype {
        TableArchetype::Contingency(cont) => {
            let nrows = cont.row_count();
            let ncols = cont.data_sets.len();
            if nrows == 0 || ncols == 0 {
                return None;
            }
            let read_count = |r: usize, c: usize, warnings: &mut Vec<ChartWarning>| -> Option<f64> {
                match cont.count_at(r, c) {
                    Ok(Some(n)) => Some(n as f64),
                    Ok(None) => Some(0.0),
                    Err(err) => {
                        let row_name = cont.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1));
                        let col_name = cont
                            .data_sets
                            .get(c)
                            .map(|d| d.title.as_str())
                            .filter(|s| !s.is_empty())
                            .map_or_else(|| format!("Col {}", c + 1), str::to_owned);
                        warnings.push(ChartWarning::new(
                            "invalid_contingency_count",
                            format!("contingency cell ('{row_name}', '{col_name}') has invalid count and was omitted: {err}"),
                        ));
                        None
                    }
                }
            };
            if by_columns {
                let category_labels = cont.data_sets.iter().map(|c| c.title.clone()).collect();
                let series_labels: Vec<String> = (0..nrows)
                    .map(|r| cont.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1)))
                    .collect();
                let series_colors = (0..nrows).map(|r| series_color_or_palette(graph, r, true)).collect();
                let series_patterns = (0..nrows).map(|r| series_pattern_or_palette(graph, r, nrows, true)).collect();
                let mut counts = vec![vec![None; nrows]; ncols];
                for (c, col_counts) in counts.iter_mut().enumerate() {
                    for (r, slot) in col_counts.iter_mut().enumerate() {
                        *slot = read_count(r, c, warnings);
                    }
                }
                Some(ContingencyMatrix { category_labels, series_labels, series_colors, series_patterns, counts })
            } else {
                let category_labels: Vec<String> = (0..nrows)
                    .map(|r| cont.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1)))
                    .collect();
                let series_labels: Vec<String> = (0..ncols)
                    .map(|c| {
                        graph
                            .spec
                            .series
                            .iter()
                            .find(|s| s.data_set_index == c)
                            .and_then(|s| s.legend_label.clone())
                            .unwrap_or_else(|| cont.data_sets.get(c).map_or_else(|| format!("Series {c}"), |d| d.title.clone()))
                    })
                    .collect();
                let series_colors = (0..ncols).map(|c| series_color_or_palette(graph, c, false)).collect();
                let series_patterns = (0..ncols).map(|c| series_pattern_or_palette(graph, c, ncols, false)).collect();
                let mut counts = vec![vec![None; ncols]; nrows];
                for (r, row_counts) in counts.iter_mut().enumerate() {
                    for (c, slot) in row_counts.iter_mut().enumerate() {
                        *slot = read_count(r, c, warnings);
                    }
                }
                Some(ContingencyMatrix { category_labels, series_labels, series_colors, series_patterns, counts })
            }
        }
        TableArchetype::Column(col) => {
            let nrows = col.row_count();
            let ncols = col.data_sets.len();
            if nrows == 0 || ncols == 0 {
                return None;
            }
            let category_labels =
                (0..nrows).map(|r| col.row_titles.get(r).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1))).collect();
            let series_labels = col.data_sets.iter().map(|d| d.title.clone()).collect();
            let series_colors = (0..ncols).map(|c| series_color_or_palette(graph, c, false)).collect();
            let series_patterns = (0..ncols).map(|c| series_pattern_or_palette(graph, c, ncols, false)).collect();
            let mut counts = vec![vec![None; ncols]; nrows];
            for (r, row_counts) in counts.iter_mut().enumerate() {
                for (cell_out, ds_col) in row_counts.iter_mut().zip(&col.data_sets) {
                    *cell_out = Some(ds_col.cells.get(r).and_then(|s| s.first()).and_then(|cell| cell.active_number()).unwrap_or(0.0).max(0.0));
                }
            }
            Some(ContingencyMatrix { category_labels, series_labels, series_colors, series_patterns, counts })
        }
        _ => None,
    }
}

fn lookup_contingency_series(graph: &GraphSheet, idx: usize, allow_positional_fallback: bool) -> Option<&curvebook_doc::SeriesSpec> {
    graph.spec.series.iter().find(|s| s.data_set_index == idx).or_else(|| allow_positional_fallback.then(|| graph.spec.series.get(idx)).flatten())
}

fn series_pattern_or_palette(graph: &GraphSheet, idx: usize, total: usize, allow_positional_fallback: bool) -> FillPattern {
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let series = lookup_contingency_series(graph, idx, allow_positional_fallback);
    let explicit = series.map_or(FillPattern::Solid, |s| s.fill_pattern);
    let slot = series.and_then(|s| s.palette_slot).unwrap_or(idx);
    crate::hatching::resolve_fill_pattern(explicit, graph.spec.palette, slot, total, legacy_v1)
}

fn series_color_or_palette(graph: &GraphSheet, idx: usize, allow_positional_fallback: bool) -> Rgba8 {
    let series = lookup_contingency_series(graph, idx, allow_positional_fallback);
    if let Some(s) = series {
        match s.gdo {
            GraphicalDataObject::BarWithReplicates { fill_color, .. } | GraphicalDataObject::FloatingBar { fill_color, .. } => return fill_color,
            GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } => return m.fill_color,
            _ => {}
        }
    }
    let slot = series.and_then(|s| s.palette_slot).unwrap_or(idx);
    graph.spec.palette.color_at(slot)
}

#[cfg(test)]
mod tests {
    use super::proportion_scale_for_title;

    #[test]
    fn proportion_scale_matches_whole_words_only() {
        let scale_for = proportion_scale_for_title;
        // Substrings of "count" inside other words must not veto an explicit percent request.
        assert_eq!(scale_for("Percent of encounters (%)"), Some(100.0));
        assert_eq!(scale_for("Percentage of accounts"), Some(100.0));
        assert_eq!(scale_for("Proportion by country"), Some(1.0));
        assert_eq!(scale_for("Fraction with discount"), Some(1.0));
        // Whole-word count titles always keep raw counts, even beside "%".
        assert_eq!(scale_for("Count"), None);
        assert_eq!(scale_for("Counts (% of max)"), None);
        assert_eq!(scale_for("Cell count"), None);
        // Words that merely contain a keyword do not request normalization.
        assert_eq!(scale_for("Percentile rank"), None);
        assert_eq!(scale_for("Fractional yield"), None);
        assert_eq!(scale_for("Subjects"), None);
    }

    #[test]
    fn cb_1748_invalid_contingency_count_omits_bar_and_warns_naming_cell() {
        use curvebook_doc::{Cell, ContingencyTable, DataSheet, GraphKind, GraphSheet, ProjectDocument, SheetId, TableArchetype};

        let mut cont = ContingencyTable::new(2, 2).expect("cont");
        cont.row_titles = vec![String::from("Treated"), String::from("Control")];
        cont.data_sets[0].title = String::from("Alive");
        cont.data_sets[1].title = String::from("Dead");
        cont.data_sets[0].cells[0][0] = Cell::number(12.5); // non-integer invalid count
        cont.data_sets[1].cells[0][0] = Cell::number(8.0);
        cont.data_sets[0].cells[1][0] = Cell::number(10.0);
        cont.data_sets[1].cells[1][0] = Cell::number(5.0);
        let ds = DataSheet::new(SheetId::new("cont-1748"), "Cont1748", TableArchetype::Contingency(cont)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1748"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Contingency;
        let scene = crate::compile_graph(&gs, &doc).expect("compile");
        let warn = scene.warnings.iter().find(|w| w.code == "invalid_contingency_count").expect("must warn on non-integer contingency cell 12.5");
        assert!(warn.message.contains("Treated") && warn.message.contains("Alive"), "warning must name cell: {}", warn.message);
        let bar_rects = scene
            .primitives
            .iter()
            .filter(|p| matches!(p, crate::ScenePrimitive::Path { fill: Some(_), stroke: Some(_), clip: Some(_), .. }))
            .count();
        assert_eq!(bar_rects, 3, "invalid cell must be omitted rather than drawn as a zero bar (expected 3 valid bars, got {bar_rects})");
    }

    #[test]
    fn f57_contingency_series_color_and_pattern_respect_palette_slot() {
        use curvebook_doc::{
            Cell, ContingencyTable, DataSheet, FigureStyleProfile, FillPattern, GraphKind, GraphSheet, GraphicalDataObject, ReplicateLineMode,
            SheetId, TableArchetype,
        };
        use curvebook_palette::PaletteId;

        use super::{series_color_or_palette, series_pattern_or_palette};

        let mut cont = ContingencyTable::new(2, 2).expect("cont");
        cont.data_sets[0].cells[0][0] = Cell::number(5.0);
        cont.data_sets[1].cells[0][0] = Cell::number(7.0);
        let ds = DataSheet::new(SheetId::new("cont-f57"), "ContF57", TableArchetype::Contingency(cont)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-f57"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Contingency;
        gs.spec.figure_style.profile = FigureStyleProfile::UnifiedV1;
        gs.spec.set_palette(PaletteId::OkabeIto);
        gs.spec.series.try_remove(0); // Only data_set_index = 1 remains at position 0.
        gs.spec.series[0].palette_slot = Some(4);
        gs.spec.series[0].fill_pattern = FillPattern::Solid;
        gs.spec.series[0].gdo =
            GraphicalDataObject::ScatterAndLine { marker: None, line: None, replicate_lines: ReplicateLineMode::default(), area_fill: None };

        assert_eq!(
            series_color_or_palette(&gs, 1, false),
            gs.spec.palette.color_at(4),
            "contingency series with data_set_index=1 must use palette_slot 4, not 1"
        );
        assert_eq!(
            series_color_or_palette(&gs, 0, false),
            gs.spec.palette.color_at(0),
            "unmatched column 0 must not steal data_set_index=1's palette_slot 4"
        );

        gs.spec.set_palette(PaletteId::MonochromePrint);
        let want_pat = crate::hatching::resolve_fill_pattern(FillPattern::Solid, gs.spec.palette, 4, 2, false);
        let wrong_pat = crate::hatching::resolve_fill_pattern(FillPattern::Solid, gs.spec.palette, 1, 2, false);
        assert_ne!(want_pat, wrong_pat, "MonochromePrint slot 4 and slot 1 should resolve distinct hatch patterns");
        assert_eq!(series_pattern_or_palette(&gs, 1, 2, false), want_pat, "contingency hatching must use palette_slot 4, not 1");
    }
}
