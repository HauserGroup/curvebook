//! Horizontal-orientation column/grouped graph compiler.

use curvebook_doc::{AxisSpec, GraphSheet, GraphicalDataObject, GroupedArrangement, PairwiseDisplayMode, ProjectDocument};
use curvebook_text::{ExportTypography, RichText, measure_text_pt_with_typography};

use super::brackets_cld::{
    CldSlotMeta, count_active_brackets, item_summary_value, render_cld_labels_oriented, render_pairwise_brackets_oriented, resolve_cld_overlay,
};
use super::items::{ItemRenderFlags, render_before_after_connectors_oriented, render_single_item_oriented};
use super::{ConnectorAxes, RenderedSlotBound, StackAccum, build_legend_items, collect_domain_values, extract_items, prepare_superimposed_items};
use crate::scene::{ChartError, ChartScene, ChartWarning};
use crate::xy::{
    ChromeAxes, SegmentedAxis, YTickMarginLayout, configure_plot_rect_for_y_ticks, primary_info_sheet_id, render_cartesian_chrome_full,
    render_legend_and_annotations_with_offset,
};

pub(super) fn compile_horizontal_column_or_grouped(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    primary_opt: Option<&curvebook_doc::DataSheet>,
    typography: &ExportTypography,
) -> Result<(), ChartError> {
    let has_y2 = graph.spec.y2_axis.is_some()
        || graph.spec.series.iter().any(|s| s.bind_to_right_y2)
        || matches!(graph.spec.frame_preset, curvebook_doc::FramePreset::DualYSecondaryRight);
    let mut tick_positions: Vec<(f64, String)> = Vec::new();
    let mut items = primary_opt.map(|primary| extract_items(graph, primary, &mut tick_positions, &mut scene.warnings)).unwrap_or_default();

    let draw_brackets =
        matches!(graph.spec.pairwise_display_mode, PairwiseDisplayMode::BracketsOnly | PairwiseDisplayMode::BracketsAndCompactLetterDisplay);
    let active_bracket_est = if draw_brackets { count_active_brackets(graph, doc, &items) } else { 0 };
    let slot_metas: Vec<CldSlotMeta<'_>> = items
        .iter()
        .map(|it| CldSlotMeta {
            group_key: it.group_key,
            match_label: it.match_label.as_str(),
            alt_label: it.alt_label.as_str(),
            row_label: it.row_label.as_deref(),
            col_label: it.col_label.as_str(),
            summary_value: item_summary_value(it),
            x_pos: it.x_pos,
        })
        .collect();
    let resolved_cld = resolve_cld_overlay(graph, doc, &slot_metas, &mut scene.warnings);

    let legend_items = primary_opt.map(|primary| build_legend_items(graph, primary)).unwrap_or_default();
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let legend_reserve = crate::scales::auto_legend_reserve(
        &graph.spec.legend,
        legend_items.iter().map(|it| it.label.as_str()),
        doc,
        info_id,
        crate::scales::LegendReserveCanvas { canvas_w_pt: scene.width_pt, canvas_h_pt: scene.height_pt, has_y2 },
        typography,
    );
    configure_plot_rect_for_y_ticks(
        graph,
        Some(doc),
        scene,
        &YTickMarginLayout { has_y2, legend_reserve, y_ticks: &tick_positions, ..Default::default() },
        typography,
    );
    let has_y_title = !graph.spec.y_axis.title.trim().is_empty();
    let max_cat_w_pt = tick_positions
        .iter()
        .map(|(_, lbl)| measure_text_pt_with_typography(&RichText::plain(lbl), 8.0, typography, None).width_pt)
        .fold(0.0_f64, f64::max);
    if max_cat_w_pt > 0.0 {
        let min_left = if has_y_title { 28.0 + max_cat_w_pt + 10.0 } else { 14.0 + max_cat_w_pt + 8.0 };
        let right = scene.plot_rect_pt.right();
        let max_left = (scene.width_pt * 0.42).min((right - 40.0).max(scene.plot_rect_pt.x));
        let new_left = scene.plot_rect_pt.x.max(min_left).min(max_left);
        scene.plot_rect_pt.x = new_left;
        scene.plot_rect_pt.width = (right - new_left).max(40.0);
    }
    let extra_right = (if active_bracket_est > 0 { ((active_bracket_est.min(4) as f64) * 18.0).min(72.0) } else { 0.0 })
        + if resolved_cld.is_some() { 24.0 } else { 0.0 };
    let applied_extra_right = if extra_right > 0.0 {
        let shrink = extra_right.min((scene.plot_rect_pt.width - 40.0).max(0.0));
        scene.plot_rect_pt.width -= shrink;
        shrink
    } else {
        0.0
    };

    let Some(primary) = primary_opt else {
        let r = scene.plot_rect_pt;
        let x_axis = SegmentedAxis::build(&graph.spec.x_axis, r.x, r.right(), &[0.0, 1.0], false, 0.0);
        let y_axis = SegmentedAxis::build(&graph.spec.y_axis, r.bottom(), r.y, &[0.0, 1.0], false, 0.0);
        let y2_axis = has_y2.then(|| {
            let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Y2"));
            SegmentedAxis::build(&y2_spec, r.bottom(), r.y, &[0.0, 1.0], false, 0.0)
        });
        render_cartesian_chrome_full(
            scene,
            graph,
            doc,
            &ChromeAxes { x: &x_axis, y: &y_axis, y2: y2_axis.as_ref(), cat_x: None, cat_y: None },
            typography,
        );
        return Ok(());
    };

    if items.iter().any(|it| it.bind_to_right_y2) {
        scene.warnings.push(ChartWarning::new(
            "horizontal_y2_unsupported",
            "right Y2 series binding is not supported in horizontal orientation; plotted against horizontal value axis",
        ));
    }

    let (cat_vals, mut val_vals, y2_vals) = collect_domain_values(graph, &mut items, &tick_positions, &mut scene.warnings);
    val_vals.extend(y2_vals);
    if matches!(graph.spec.grouped_arrangement, GroupedArrangement::Superimposed) {
        prepare_superimposed_items(&mut items);
    }

    let include_zero_x = items.iter().any(|it| matches!(it.gdo, GraphicalDataObject::BarWithReplicates { .. }));
    let headroom = if active_bracket_est > 0 || resolved_cld.is_some() { 0.14 } else { 0.05 };
    let r = scene.plot_rect_pt;
    let x_axis = SegmentedAxis::build(&graph.spec.x_axis, r.x, r.right(), &val_vals, include_zero_x, headroom);
    let y_axis = SegmentedAxis::build(&graph.spec.y_axis, r.bottom(), r.y, &cat_vals, false, 0.0);
    let y2_axis = has_y2.then(|| {
        let y2_spec = graph.spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Y2"));
        SegmentedAxis::build(&y2_spec, r.bottom(), r.y, &cat_vals, false, 0.0)
    });

    let cat_ticks_opt = if tick_positions.is_empty() { None } else { Some(tick_positions.as_slice()) };
    render_cartesian_chrome_full(
        scene,
        graph,
        doc,
        &ChromeAxes { x: &x_axis, y: &y_axis, y2: y2_axis.as_ref(), cat_x: None, cat_y: cat_ticks_opt },
        typography,
    );

    let mut horiz_bounds: Vec<RenderedSlotBound> = Vec::with_capacity(items.len());
    let connector_axes = ConnectorAxes { x: &y_axis, y: &x_axis, y2: None };
    let override_idx = crate::PointOverrideIndex::new(&graph.spec);
    render_before_after_connectors_oriented(scene, &override_idx, primary, &items, connector_axes, &mut horiz_bounds, true);

    let mut stacks = StackAccum::default();
    for item in &mut items {
        if matches!(item.gdo, GraphicalDataObject::BeforeAfterLines { .. }) {
            continue;
        }
        let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
        let right_x = render_single_item_oriented(
            scene,
            &override_idx,
            item,
            &y_axis,
            &x_axis,
            &mut stacks,
            ItemRenderFlags { is_horizontal: true, legacy_v1 },
        );
        if let Some((_, y_pt)) = y_axis.map_value(item.x_pos) {
            horiz_bounds.push(RenderedSlotBound {
                group_key: item.group_key,
                label: item.match_label.clone(),
                alt_label: item.alt_label.clone(),
                row_label: item.row_label.clone(),
                col_label: item.col_label.clone(),
                x_pt: y_pt,
                top_y_pt: right_x.unwrap_or(r.x),
            });
        }
    }

    if crate::should_draw_excluded_points(&graph.spec) {
        let style = crate::resolve_figure_style(doc, &graph.spec);
        let excl_marker = crate::excluded_point_marker_style(style.marker_diameter_pt);
        for item in &items {
            if item.excluded_values.is_empty() {
                continue;
            }
            let Some((_, y_pt)) = y_axis.map_value(item.x_pos) else {
                continue;
            };
            for &val in &item.excluded_values {
                if let Some((_, x_pt)) = x_axis.map_value(val) {
                    crate::markers::emit_marker(&mut scene.primitives, crate::scene::PointPt::new(x_pt, y_pt), &excl_marker, Some(r));
                }
            }
        }
    }

    if let Some(cld) = &resolved_cld {
        render_cld_labels_oriented(scene, graph, cld, &mut horiz_bounds, true, typography);
    }
    if draw_brackets {
        render_pairwise_brackets_oriented(scene, graph, doc, &horiz_bounds, true, typography);
    }

    let _ = render_legend_and_annotations_with_offset(scene, graph, doc, &legend_items, applied_extra_right, typography)?;
    Ok(())
}
