//! Column and grouped per-slot graphical item builders: bars, replicate beeswarm/jitter dots,
//! box-and-whisker, violin KDE profiles, floating bars, and paired before/after connectors.
//!
//! References:
//! - Tukey, J. W. (1977). *Exploratory Data Analysis*. Addison-Wesley. (1.5 × IQR box-and-whisker fences.)
//! - Silverman, B. W. (1986). *Density Estimation for Statistics and Data Analysis*. Chapman & Hall.
//!   (Gaussian kernel density estimation with rule-of-thumb bandwidth `0.9 * min(s, IQR / 1.34) * n^(-1/5)`, eq. 3.31.)
//! - Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages. *The American
//!   Statistician*, 50(4), 361–365. `doi:10.1080/00031305.1996.10473566`. (Type-6 percentile whiskers.)

use std::collections::BTreeMap;

use curvebook_doc::{ErrorBarDirection, GraphicalDataObject, ReplicateOverlayStyle, SubcolumnMode, SummaryMeasure, TableArchetype, WhiskerMethod};
use curvebook_math::quantile_type6_sorted;
use curvebook_palette::{FillPattern, LineDashStyle, MarkerShape, MarkerStyle, Rgba8};
use curvebook_stats::common::quartiles_hinge;

use super::summary_bars::{
    MAX_REPLICATE_MARKERS, SegmentedBoxWhiskerCfg, SegmentedViolinContourCfg, emit_center_crossbar, emit_patterned_violin_contour,
    emit_segmented_box_and_whiskers, emit_segmented_violin_contours, emit_solid_violin_contour, maybe_warn_violin_tails_clamped, omission_hides_bar,
    render_floating_bar_item_oriented, resolve_summary_and_eb, subsample_sorted_indices, warn_hidden_center, warn_hidden_points, warn_hidden_summary,
};
use super::{CategorySlotItem, ConnectorAxes, ExtractedKind, RawObs, RenderedSlotBound, SlotGeom, StackAccum, raw_values, sorted_finite_obs};
use crate::hatching::{HatchMetrics, emit_patterned_rect};
use crate::markers::emit_marker;
use crate::scene::{ChartScene, ChartWarning, FillPaint, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, SourceCellId, StrokePaint};
use crate::xy::{AxisErrorTarget, SegmentedAxis, emit_directional_error_bar, format_point_value, is_log_like, stroke_with_dash};

#[doc(hidden)]
pub const KDE_SAMPLES: usize = 65;

struct BaObsPoint<'a> {
    slot_idx: usize,
    col_index: usize,
    row: usize,
    subcol: usize,
    item: &'a CategorySlotItem,
    val: f64,
}

struct BaTrajectoryCtx<'a> {
    override_idx: &'a crate::PointOverrideIndex<'a>,
    sheet_id: &'a curvebook_doc::SheetId,
    axes: ConnectorAxes<'a>,
    clip: RectPt,
    stroke: StrokePaint,
    default_marker: Option<MarkerStyle>,
    is_horizontal: bool,
    /// Values without a place on the value axis, per slot.
    hidden: std::cell::RefCell<BTreeMap<usize, Vec<f64>>>,
}

fn emit_before_after_trajectory(scene: &mut ChartScene, ctx: &BaTrajectoryCtx<'_>, traj: &[BaObsPoint<'_>], ext_per_slot: &mut [f64]) {
    let mut pts: Vec<(usize, usize, usize, &CategorySlotItem, PointPt, f64)> = Vec::with_capacity(traj.len());
    // Emit per-segment trajectories so pairing lines never bridge across broken-axis gaps or unmapped points.
    let mut run_cmds: Vec<PathCmd> = Vec::new();
    let mut run_key: Option<(bool, usize)> = None;
    let flush_run = |scene: &mut ChartScene, cmds: &mut Vec<PathCmd>, key: Option<(bool, usize)>| {
        if cmds.len() >= 2 {
            let seg_clip = key.map_or(ctx.clip, |(is_y2, val_seg)| {
                let axis = if !ctx.is_horizontal && is_y2 { ctx.axes.y2.unwrap_or(ctx.axes.y) } else { ctx.axes.y };
                axis.segment_clip_rect(ctx.clip, val_seg)
            });
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D { commands: std::mem::take(cmds) },
                fill: None,
                stroke: Some(ctx.stroke),
                clip: Some(seg_clip),
            });
        } else {
            cmds.clear();
        }
    };

    for obs in traj {
        let item = obs.item;
        let is_y2 = !ctx.is_horizontal && item.bind_to_right_y2;
        let target_val = if is_y2 { ctx.axes.y2.unwrap_or(ctx.axes.y) } else { ctx.axes.y };
        let mapped = if ctx.is_horizontal {
            match (target_val.map_value(obs.val), ctx.axes.x.map_value(item.x_pos)) {
                (Some((val_seg, px)), Some((_, py))) => Some((val_seg, PointPt::new(px, py))),
                _ => None,
            }
        } else {
            match (ctx.axes.x.map_value(item.x_pos), target_val.map_value(obs.val)) {
                (Some((_, px)), Some((val_seg, py))) => Some((val_seg, PointPt::new(px, py))),
                _ => None,
            }
        };
        if let Some((val_seg, pt)) = mapped {
            if let Some(ext) = ext_per_slot.get_mut(obs.slot_idx) {
                *ext = if ctx.is_horizontal { ext.max(pt.x) } else { ext.min(pt.y) };
            }
            let key = (is_y2, val_seg);
            if run_key != Some(key) {
                flush_run(scene, &mut run_cmds, run_key);
                run_key = Some(key);
                run_cmds.push(PathCmd::MoveTo(pt));
            } else {
                run_cmds.push(PathCmd::LineTo(pt));
            }
            pts.push((obs.col_index, obs.row, obs.subcol, item, pt, obs.val));
        } else {
            flush_run(scene, &mut run_cmds, run_key);
            run_key = None;
            ctx.hidden.borrow_mut().entry(obs.slot_idx).or_default().push(obs.val);
        }
    }
    flush_run(scene, &mut run_cmds, run_key);
    for &(data_col, row, subcol, item, p, val) in &pts {
        let item_marker = match &item.gdo {
            GraphicalDataObject::BeforeAfterLines { marker, .. } => *marker,
            _ => ctx.default_marker,
        };
        let Some(m) = item_marker else {
            continue;
        };
        let resolved = if let Some(series_index) = item.override_series_index {
            let Some(m) = ctx.override_idx.resolve_marker_for_cell(series_index, row, Some(subcol), m) else {
                continue;
            };
            m
        } else {
            m
        };
        emit_marker(&mut scene.primitives, p, &resolved, Some(ctx.clip));
        scene.push_plotted_point(p, (resolved.size_pt * 0.5).max(3.0), || {
            (SourceCellId { sheet_id: ctx.sheet_id.clone(), row, col: data_col, subcol }, item.match_label.clone(), format_point_value(val))
        });
    }
}

fn emit_grouped_before_after_trajectories(
    scene: &mut ChartScene,
    grp_table: &curvebook_doc::GroupedTable,
    ba_cols: &mut [(usize, &CategorySlotItem)],
    ctx: &BaTrajectoryCtx<'_>,
    ext_per_slot: &mut [f64],
) -> bool {
    if grp_table.data_sets.len() >= 2 {
        let mut by_row: BTreeMap<usize, Vec<(usize, &CategorySlotItem)>> = BTreeMap::new();
        for &(slot_idx, item) in ba_cols.iter() {
            if let Some(r) = item.row_index {
                by_row.entry(r).or_default().push((slot_idx, item));
            }
        }
        let mut connected_any = false;
        for (row, mut row_slots) in by_row {
            row_slots.sort_by(|(_, a), (_, b)| a.x_pos.total_cmp(&b.x_pos).then_with(|| a.col_index.cmp(&b.col_index)));
            let distinct_x = row_slots.windows(2).any(|w| matches!(w, [a, b] if (a.1.x_pos - b.1.x_pos).abs() > 1e-6));
            if row_slots.len() < 2 || !distinct_x {
                continue;
            }
            connected_any = true;
            if grp_table.subcolumn_mode.is_pre_summarized() {
                let traj: Vec<BaObsPoint<'_>> = row_slots
                    .iter()
                    .filter_map(|&(slot_idx, item)| match &item.payload {
                        ExtractedKind::PreSummarized { center, .. } if center.is_finite() => {
                            Some(BaObsPoint { slot_idx, col_index: item.col_index, row, subcol: 0, item, val: *center })
                        }
                        _ => None,
                    })
                    .collect();
                emit_before_after_trajectory(scene, ctx, &traj, ext_per_slot);
            } else {
                let max_sub = row_slots
                    .iter()
                    .map(|(_, it)| grp_table.data_sets.get(it.col_index).and_then(|d| d.cells.get(row)).map_or(0, Vec::len))
                    .max()
                    .unwrap_or(0);
                for subcol in 0..max_sub {
                    let mut traj = Vec::new();
                    for &(slot_idx, item) in &row_slots {
                        if let Some(val) =
                            grp_table.data_sets.get(item.col_index).and_then(|d| d.cell(row, subcol)).and_then(curvebook_doc::Cell::active_number)
                        {
                            traj.push(BaObsPoint { slot_idx, col_index: item.col_index, row, subcol, item, val });
                        }
                    }
                    emit_before_after_trajectory(scene, ctx, &traj, ext_per_slot);
                }
            }
        }
        if !connected_any {
            scene.warnings.push(ChartWarning::new(
                "unsupported_before_after_pairing",
                "Grouped Before/After lines require distinct category positions across paired columns (e.g. Interleaved or Separated)",
            ));
            return false;
        }
        return true;
    }

    ba_cols.sort_by(|(_, a), (_, b)| a.x_pos.total_cmp(&b.x_pos).then_with(|| a.row_index.cmp(&b.row_index)));
    let distinct_x = ba_cols.windows(2).any(|w| matches!(w, [a, b] if (a.1.x_pos - b.1.x_pos).abs() > 1e-6));
    if !distinct_x {
        scene.warnings.push(ChartWarning::new("unsupported_before_after_pairing", "Before/After pairing requires distinct category positions"));
        return false;
    }
    let max_sub = if grp_table.subcolumn_mode.is_pre_summarized() {
        1
    } else {
        ba_cols
            .iter()
            .filter_map(|(_, it)| it.row_index.and_then(|r| grp_table.data_sets.get(it.col_index)?.cells.get(r).map(Vec::len)))
            .max()
            .unwrap_or(0)
    };
    for subcol in 0..max_sub {
        let mut traj = Vec::new();
        for &(slot_idx, item) in ba_cols.iter() {
            let Some(row) = item.row_index else { continue };
            let val_opt = if grp_table.subcolumn_mode.is_pre_summarized() {
                match &item.payload {
                    ExtractedKind::PreSummarized { center, .. } if center.is_finite() => Some(*center),
                    _ => None,
                }
            } else {
                grp_table.data_sets.get(item.col_index).and_then(|d| d.cell(row, subcol)).and_then(curvebook_doc::Cell::active_number)
            };
            if let Some(val) = val_opt {
                traj.push(BaObsPoint { slot_idx, col_index: item.col_index, row, subcol, item, val });
            }
        }
        emit_before_after_trajectory(scene, ctx, &traj, ext_per_slot);
    }
    true
}

pub(super) fn render_before_after_connectors_oriented(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    sheet: &curvebook_doc::DataSheet,
    items: &[CategorySlotItem],
    axes: ConnectorAxes<'_>,
    out_bounds: &mut Vec<RenderedSlotBound>,
    is_horizontal: bool,
) {
    let mut ba_cols: Vec<(usize, &CategorySlotItem)> =
        items.iter().enumerate().filter(|(_, it)| matches!(it.gdo, GraphicalDataObject::BeforeAfterLines { .. })).collect();
    if ba_cols.is_empty() {
        return;
    }
    if ba_cols.len() < 2 {
        scene.warnings.push(ChartWarning::new("unsupported_before_after_pairing", "Before/After lines require at least two slots to connect"));
        return;
    }

    let Some((_, first_item)) = ba_cols.first() else {
        return;
    };
    let (line_color, width_pt, default_marker) = match &first_item.gdo {
        GraphicalDataObject::BeforeAfterLines { line_color, stroke_width_pt, marker } => (*line_color, *stroke_width_pt, *marker),
        _ => return,
    };
    let clip = scene.plot_rect_pt;
    let stroke = StrokePaint::solid(line_color, width_pt.max(0.75));
    let mut ext_per_slot: Vec<f64> = vec![if is_horizontal { clip.x } else { clip.bottom() }; items.len()];
    let hidden = std::cell::RefCell::default();
    let traj_ctx = BaTrajectoryCtx { override_idx, sheet_id: &sheet.id, axes, clip, stroke, default_marker, is_horizontal, hidden };

    match &sheet.archetype {
        TableArchetype::Column(col_table) => {
            ba_cols.sort_by(|(_, a), (_, b)| a.x_pos.total_cmp(&b.x_pos).then_with(|| a.col_index.cmp(&b.col_index)));
            for row in 0..col_table.row_count() {
                let mut traj = Vec::new();
                for &(slot_idx, item) in &ba_cols {
                    if let Some(val) =
                        col_table.data_sets.get(item.col_index).and_then(|d| d.cell(row, 0)).and_then(curvebook_doc::Cell::active_number)
                    {
                        traj.push(BaObsPoint { slot_idx, col_index: item.col_index, row, subcol: 0, item, val });
                    }
                }
                emit_before_after_trajectory(scene, &traj_ctx, &traj, &mut ext_per_slot);
            }
        }
        TableArchetype::Grouped(grp_table) => {
            if !emit_grouped_before_after_trajectories(scene, grp_table, &mut ba_cols, &traj_ctx, &mut ext_per_slot) {
                return;
            }
        }
        _ => {
            scene.warnings.push(ChartWarning::new("unsupported_before_after_pairing", "Before/After lines require a Column or Grouped table"));
            return;
        }
    }

    let hidden = traj_ctx.hidden.take();
    for &(slot_idx, item) in &ba_cols {
        if let Some(vals) = hidden.get(&slot_idx) {
            let axis = if !is_horizontal && item.bind_to_right_y2 { traj_ctx.axes.y2.unwrap_or(traj_ctx.axes.y) } else { traj_ctx.axes.y };
            warn_hidden_points(&mut scene.warnings, axis, &item.match_label, vals);
        }
        if let Some((_, cat_pt)) = traj_ctx.axes.x.map_value(item.x_pos) {
            let ext = ext_per_slot.get(slot_idx).copied().unwrap_or(if is_horizontal { clip.x } else { clip.bottom() });
            out_bounds.push(RenderedSlotBound {
                cell: item.row_index.map(|row| curvebook_doc::ComparedCell { row, column: item.col_index }),
                group_key: item.group_key,
                label: item.match_label.clone(),
                alt_label: item.alt_label.clone(),
                row_label: item.row_label.clone(),
                col_label: item.col_label.clone(),
                cat_pt,
                val_ext_pt: ext,
            });
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ItemRenderFlags {
    pub(super) is_horizontal: bool,
    pub(super) legacy_v1: bool,
    pub(super) declared_ratio: bool,
    pub(super) style: crate::ResolvedFigureStyle,
}

pub(super) fn render_single_item_oriented(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    item: &CategorySlotItem,
    cat_axis: &SegmentedAxis,
    val_axis: &SegmentedAxis,
    stacks: &mut StackAccum,
    flags: ItemRenderFlags,
) -> Option<f64> {
    let (_, cx) = cat_axis.map_value(item.x_pos)?;
    let (_, cat_lo, _) = cat_axis.map_clamped_to_nearest(item.x_pos - 0.5 * item.slot_width_data);
    let (_, cat_hi, _) = cat_axis.map_clamped_to_nearest(item.x_pos + 0.5 * item.slot_width_data);
    let slot = SlotGeom { cx, width_pt: (cat_hi - cat_lo).abs().max(4.0) };

    match &item.gdo {
        GraphicalDataObject::BeforeAfterLines { .. } => None,
        GraphicalDataObject::BarWithReplicates { .. } => render_bar_item_oriented(scene, override_idx, item, slot, val_axis, stacks, flags),
        GraphicalDataObject::AlignedDotPlot { .. } | GraphicalDataObject::ScatterAndLine { .. } => {
            render_aligned_dot_item_oriented(scene, override_idx, item, slot, val_axis, flags)
        }
        GraphicalDataObject::BoxAndWhisker { .. } => render_box_whisker_item_oriented(scene, override_idx, item, slot, val_axis, flags.is_horizontal),
        GraphicalDataObject::Violin { .. } => render_violin_item_oriented(scene, override_idx, item, slot, val_axis, flags),
        GraphicalDataObject::Raincloud { .. } => super::raincloud::render_raincloud_item_oriented(scene, override_idx, item, slot, val_axis, flags),
        GraphicalDataObject::FloatingBar { .. } => render_floating_bar_item_oriented(scene, item, slot, val_axis, flags.is_horizontal),
        GraphicalDataObject::KaplanMeierStep { .. } | GraphicalDataObject::PartsOfWhole { .. } => None,
    }
}

fn render_bar_item_oriented(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    item: &CategorySlotItem,
    slot: SlotGeom,
    val_axis: &SegmentedAxis,
    stacks: &mut StackAccum,
    flags: ItemRenderFlags,
) -> Option<f64> {
    let ItemRenderFlags { is_horizontal, legacy_v1, declared_ratio, style } = flags;
    let GraphicalDataObject::BarWithReplicates { summary, fill_color, border_color, border_width_pt, replicate_overlay } = item.gdo else {
        return None;
    };
    let cx = slot.cx;
    let bar_w_pt = item.bar_width_override_pt.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(slot.width_pt);
    let clip = scene.plot_rect_pt;
    let (center, err_lo, err_hi, raw_obs, active_eb) = resolve_summary_and_eb(item, summary, legacy_v1, &mut scene.warnings)?;

    let (base_data, tip_data) = if let Some(sg) = item.stack_group {
        if stacks.pos.len() <= sg {
            stacks.pos.resize(sg + 1, 0.0);
            stacks.neg.resize(sg + 1, 0.0);
        }
        let stack = if center >= 0.0 { &mut stacks.pos } else { &mut stacks.neg };
        if let Some(slot) = stack.get_mut(sg) {
            let b = *slot;
            *slot = b + center;
            (b, b + center)
        } else {
            (0.0, center)
        }
    } else {
        let is_log = val_axis.segments.iter().any(|s| is_log_like(s.scale));
        if is_log && center <= 0.0 {
            scene.warnings.push(ChartWarning::new("non_positive_on_log_axis", format!("bar value {center} omitted on log axis")));
            return None;
        }
        (crate::xy::resolve_quantity_baseline(val_axis, declared_ratio), center)
    };

    let (_, tip_pv, tip_clipped) = val_axis.map_clamped_to_nearest(tip_data);
    if tip_clipped && val_axis.segments.iter().any(|s| is_log_like(s.scale)) && tip_data <= 0.0 {
        scene.warnings.push(ChartWarning::new("non_positive_on_log_axis", format!("bar value {tip_data} omitted on log axis")));
        return None;
    }
    if val_axis.map_value(tip_data).is_none()
        && val_axis
            .segments
            .windows(2)
            .any(|w| matches!(w, [a, b] if tip_data > a.domain_min.max(a.domain_max) && tip_data < b.domain_min.min(b.domain_max)))
    {
        scene.warnings.push(ChartWarning::new(
            "axis_break_gap_skipped",
            if item.stack_group.is_some() {
                format!("the end of the part of '{}' ({}) in its stack falls inside broken-axis gap", item.match_label, format_point_value(center))
            } else {
                format!("bar value {} of '{}' falls inside broken-axis gap", format_point_value(tip_data), item.match_label)
            },
        ));
    } else if item.stack_group.is_some() {
        if val_axis.map_value(tip_data).is_none() {
            let lost = if val_axis.bar_spans(base_data, tip_data).is_empty() { "not drawn" } else { "cut off" };
            let (name, value) = (&item.match_label, format_point_value(center));
            let message = format!("the part of '{name}' ({value}) in its stack ends outside the axis range, so it is {lost}");
            scene.warnings.push(ChartWarning::new("axis_segment_out_of_range", message));
        }
    } else {
        let lost = if active_eb.is_some() { "the end of its bar and that part of its error bar are" } else { "the end of its bar is" };
        warn_hidden_summary(&mut scene.warnings, val_axis, &item.match_label, tip_data, lost);
    }

    let mut extent_pt = tip_pv;
    let border = (border_width_pt > 0.0).then(|| StrokePaint::solid(border_color, border_width_pt));
    let mut any_span = false;
    let hide_bar = omission_hides_bar(item, active_eb);
    if hide_bar && let Some((seg_idx, pv)) = val_axis.map_value(tip_data) {
        emit_center_crossbar(scene, cx, pv, bar_w_pt, is_horizontal, val_axis.segment_clip_rect(clip, seg_idx));
    }
    for span in val_axis.bar_spans(base_data, tip_data).into_iter().filter(|_| !hide_bar) {
        let seg_clip = val_axis.segment_clip_rect(clip, span.segment_index);
        let v0 = span.start_pt.min(span.end_pt);
        let v1 = span.start_pt.max(span.end_pt);
        let bar_rect = if is_horizontal {
            RectPt::new(v0, cx - 0.5 * bar_w_pt, (v1 - v0).max(0.5), bar_w_pt)
        } else {
            RectPt::new(cx - 0.5 * bar_w_pt, v0, bar_w_pt, (v1 - v0).max(0.5))
        };
        emit_patterned_rect(&mut scene.primitives, bar_rect, fill_color, item.fill_pattern, border, Some(seg_clip), HatchMetrics::PLOT);
        let ext = if is_horizontal { v1 } else { v0 };
        extent_pt = if any_span {
            if is_horizontal { extent_pt.max(ext) } else { extent_pt.min(ext) }
        } else {
            any_span = true;
            ext
        };
    }
    if let Some(eb) = active_eb {
        let mut eb_use = *eb;
        let shifted_lo = tip_data - (center - err_lo);
        let shifted_hi = tip_data + (err_hi - center);
        if item.stack_group.is_some() {
            eb_use.direction = if center >= 0.0 { ErrorBarDirection::UpperOnly } else { ErrorBarDirection::LowerOnly };
        }
        scene.with_group("error-bars", |scene| {
            emit_directional_error_bar(
                scene,
                cx,
                tip_data,
                shifted_lo,
                shifted_hi,
                AxisErrorTarget { axis: val_axis, is_vertical: !is_horizontal, spec: &eb_use, default_color: Rgba8::BLACK, clip, style: &style },
            );
        });
        if is_horizontal || !matches!(eb_use.direction, ErrorBarDirection::LowerOnly) {
            let (_, ehi_pv, _) = val_axis.map_clamped_to_nearest(shifted_hi);
            extent_pt = if is_horizontal { extent_pt.max(ehi_pv) } else { extent_pt.min(ehi_pv) };
        }
    }

    if let Some(overlay) = replicate_overlay
        && !raw_obs.is_empty()
        && item.stack_group.is_none()
    {
        let (stroke_color, base_stroke_w) = if legacy_v1 { (Rgba8::WHITE, 0.4) } else { (Rgba8::BLACK, 0.5) };
        let dot_size_pt = 3.4 * (style.marker_diameter_pt / 5.0);
        let stroke_width_pt = base_stroke_w * style.marker_outline_pt;
        let dot_style = MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: curvebook_palette::MarkerFillMode::Filled,
            size_pt: dot_size_pt,
            fill_color: border_color,
            stroke_color,
            stroke_width_pt,
        };
        let ctx = ReplicateDotCtx {
            override_idx,
            override_series_index: item.override_series_index,
            cx,
            max_half_w: (bar_w_pt * 0.40).max(0.0),
            val_axis,
            style: overlay,
            marker: &dot_style,
            series_label: &item.match_label,
            is_horizontal,
        };
        if let Some(dot_ext) = emit_replicate_dots_oriented(scene, &raw_obs, &ctx) {
            extent_pt = if is_horizontal { extent_pt.max(dot_ext) } else { extent_pt.min(dot_ext) };
        }
    }

    Some(extent_pt)
}

fn render_aligned_dot_item_oriented(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    item: &CategorySlotItem,
    slot: SlotGeom,
    val_axis: &SegmentedAxis,
    flags: ItemRenderFlags,
) -> Option<f64> {
    let ItemRenderFlags { is_horizontal, legacy_v1, style, .. } = flags;
    let (summary, raw_marker, show_crossbar) = match &item.gdo {
        GraphicalDataObject::AlignedDotPlot { summary, marker, show_crossbar } => (*summary, *marker, *show_crossbar),
        GraphicalDataObject::ScatterAndLine { marker, .. } => {
            let m = marker.unwrap_or(MarkerStyle { fill_color: item.default_color, stroke_color: item.default_color, ..MarkerStyle::default() });
            (SummaryMeasure::Mean, m, false)
        }
        _ => return None,
    };
    let marker = style.resolve_marker_style(raw_marker, item.override_series_index, item.style_overrides);
    let cx = slot.cx;
    let slot_w_pt = slot.width_pt;
    let clip = scene.plot_rect_pt;
    let raw_obs = match &item.payload {
        ExtractedKind::Raw(obs) => obs.clone(),
        ExtractedKind::PreSummarized { center, source, .. } => vec![RawObs { value: *center, source: source.clone() }],
    };
    let dot_ctx = ReplicateDotCtx {
        override_idx,
        override_series_index: item.override_series_index,
        cx,
        max_half_w: slot_w_pt * 0.42,
        val_axis,
        style: ReplicateOverlayStyle::DeterministicBeeswarm,
        marker: &marker,
        series_label: &item.match_label,
        is_horizontal,
    };
    let fallback_ext = if is_horizontal { clip.x } else { clip.bottom() };
    let mut extent_pt = emit_replicate_dots_oriented(scene, &raw_obs, &dot_ctx).unwrap_or(fallback_ext);

    let (center, lo, hi, _, active_eb) = resolve_summary_and_eb(item, summary, legacy_v1, &mut scene.warnings)?;
    let show_mark = show_crossbar || (active_eb.is_none() && item.y_error_bars.is_some());
    if let Some((_, c_pv)) = val_axis.map_value(center) {
        extent_pt = if is_horizontal { extent_pt.max(c_pv) } else { extent_pt.min(c_pv) };
        if show_mark {
            emit_center_crossbar(scene, cx, c_pv, slot_w_pt, is_horizontal, clip);
        }
    } else if show_mark || active_eb.is_some() {
        let lost = if active_eb.is_some() { "its summary line and that part of its error bar are" } else { "its summary line is" };
        warn_hidden_summary(&mut scene.warnings, val_axis, &item.match_label, center, lost);
    }
    if let Some(eb) = active_eb {
        scene.with_group("error-bars", |scene| {
            emit_directional_error_bar(
                scene,
                cx,
                center,
                lo,
                hi,
                AxisErrorTarget { axis: val_axis, is_vertical: !is_horizontal, spec: eb, default_color: Rgba8::BLACK, clip, style: &style },
            );
        });
        let (_, ehi_pv, _) = val_axis.map_clamped_to_nearest(hi);
        extent_pt = if is_horizontal { extent_pt.max(ehi_pv) } else { extent_pt.min(ehi_pv) };
    }
    Some(extent_pt)
}

pub(super) struct PresumIntervalCfg<'a> {
    pub(super) override_idx: &'a crate::PointOverrideIndex<'a>,
    pub(super) override_series_index: Option<usize>,
    pub(super) slot: SlotGeom,
    pub(super) val_axis: &'a SegmentedAxis,
    pub(super) series_label: &'a str,
    pub(super) is_horizontal: bool,
    pub(super) fill_color: Rgba8,
    pub(super) stroke_color: Rgba8,
    pub(super) fill_pattern: FillPattern,
}

/// Render an honest summary marker + error interval for pre-summarized data whenever a raw
/// distribution plot (KDE violin or non-IQR box-and-whisker) cannot be legitimately synthesized
/// from summary columns (`GAP-02-09`).
pub(super) fn render_presummarized_summary_interval(
    scene: &mut ChartScene,
    center: f64,
    lower: f64,
    upper: f64,
    source: &SourceCellId,
    cfg: &PresumIntervalCfg<'_>,
) -> Option<f64> {
    if !center.is_finite() {
        return None;
    }
    let clip = scene.plot_rect_pt;
    let cx = cfg.slot.cx;
    let is_horizontal = cfg.is_horizontal;
    let lo = if lower.is_finite() && upper.is_finite() { lower.min(upper) } else { center };
    let hi = if lower.is_finite() && upper.is_finite() { lower.max(upper) } else { center };

    let (_, _, c_lo) = cfg.val_axis.map_clamped_to_nearest(lo);
    let (_, py_center, c_center) = cfg.val_axis.map_clamped_to_nearest(center);
    let (_, py_hi, c_hi) = cfg.val_axis.map_clamped_to_nearest(hi);
    if c_lo || c_center || c_hi {
        emit_clipped_domain_warning(&mut scene.warnings, cfg.val_axis, &[lo, center, hi]);
        warn_hidden_center(&mut scene.warnings, cfg.val_axis, cfg.series_label, center);
    }

    let stroke = StrokePaint::solid(cfg.stroke_color, 1.2);
    let cap_half = (cfg.slot.width_pt * 0.22).max(2.5);
    let mut extent_pt = if is_horizontal { py_hi.max(py_center) } else { py_hi.min(py_center) };
    for span in cfg.val_axis.map_interval(lo, hi) {
        if (span.end_pt - span.start_pt).abs() > 0.25 {
            let seg_clip = cfg.val_axis.segment_clip_rect(clip, span.segment_index);
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(oriented_pt(cx, is_horizontal, 0.0, span.start_pt), oriented_pt(cx, is_horizontal, 0.0, span.end_pt)),
                fill: None,
                stroke: Some(stroke),
                clip: Some(seg_clip),
            });
            extent_pt = if is_horizontal { extent_pt.max(span.start_pt).max(span.end_pt) } else { extent_pt.min(span.start_pt).min(span.end_pt) };
        }
    }
    if hi > lo {
        for end_val in [lo, hi] {
            if let Some((seg_idx, end_pv)) = cfg.val_axis.map_value(end_val) {
                let seg_clip = cfg.val_axis.segment_clip_rect(clip, seg_idx);
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(oriented_pt(cx, is_horizontal, -cap_half, end_pv), oriented_pt(cx, is_horizontal, cap_half, end_pv)),
                    fill: None,
                    stroke: Some(stroke),
                    clip: Some(seg_clip),
                });
            }
        }
    }

    let base_marker = MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: curvebook_palette::MarkerFillMode::Filled,
        size_pt: 5.5,
        fill_color: cfg.fill_color,
        stroke_color: cfg.stroke_color,
        stroke_width_pt: 0.85,
    };
    let resolved = if let Some(series_index) = cfg.override_series_index {
        cfg.override_idx.resolve_marker_for_cell(series_index, source.row, Some(source.subcol), base_marker)
    } else {
        Some(base_marker)
    };
    if let Some(marker) = resolved
        && let Some((seg_idx, pv_c)) = cfg.val_axis.map_value(center)
    {
        let seg_clip = cfg.val_axis.segment_clip_rect(clip, seg_idx);
        let pt = oriented_pt(cx, is_horizontal, 0.0, pv_c);
        emit_marker(&mut scene.primitives, pt, &marker, Some(seg_clip));
        let obs = RawObs { value: center, source: source.clone() };
        push_col_point_meta(scene, pt, marker.size_pt, &obs, cfg.series_label);
    }

    Some(extent_pt)
}

/// Render an honest `[lower, upper]` filled range bar with a center rule for non-parametric
/// pre-summarized range columns (`MedianIqr` quartiles or explicit `UpperLowerLimits`).
pub(super) fn render_presummarized_range_box(
    scene: &mut ChartScene,
    lower: f64,
    center: f64,
    upper: f64,
    cfg: &PresumIntervalCfg<'_>,
) -> Option<f64> {
    if !lower.is_finite() || !center.is_finite() || !upper.is_finite() {
        return None;
    }
    let clip = scene.plot_rect_pt;
    let cx = cfg.slot.cx;
    let box_w = cfg.slot.width_pt * 0.72;
    let is_horizontal = cfg.is_horizontal;
    let (lo, hi) = (lower.min(upper), lower.max(upper));
    let (_, _, c_lo) = cfg.val_axis.map_clamped_to_nearest(lo);
    let (_, _, c_center) = cfg.val_axis.map_clamped_to_nearest(center);
    let (_, _, c_hi) = cfg.val_axis.map_clamped_to_nearest(hi);
    if c_lo || c_center || c_hi {
        emit_clipped_domain_warning(&mut scene.warnings, cfg.val_axis, &[lo, center, hi]);
        warn_hidden_center(&mut scene.warnings, cfg.val_axis, cfg.series_label, center);
    }
    let stroke = StrokePaint::solid(cfg.stroke_color, 1.1);
    let mut extent_pt: Option<f64> = None;
    for span in cfg.val_axis.map_interval(lo, hi) {
        let seg_clip = cfg.val_axis.segment_clip_rect(clip, span.segment_index);
        let box_rect = oriented_span_rect(cx, is_horizontal, 0.5 * box_w, span.start_pt, span.end_pt);
        emit_patterned_rect(&mut scene.primitives, box_rect, cfg.fill_color, cfg.fill_pattern, Some(stroke), Some(seg_clip), HatchMetrics::PLOT);
        let ext = if is_horizontal { box_rect.right() } else { box_rect.y };
        extent_pt = Some(match extent_pt {
            Some(prev) => {
                if is_horizontal {
                    prev.max(ext)
                } else {
                    prev.min(ext)
                }
            }
            None => ext,
        });
    }
    if let Some((seg_idx, pv_center)) = cfg.val_axis.map_value(center) {
        let seg_clip = cfg.val_axis.segment_clip_rect(clip, seg_idx);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(oriented_pt(cx, is_horizontal, -0.5 * box_w, pv_center), oriented_pt(cx, is_horizontal, 0.5 * box_w, pv_center)),
            fill: None,
            stroke: Some(StrokePaint::solid(cfg.stroke_color, 1.75)),
            clip: Some(seg_clip),
        });
    }
    extent_pt
}

pub(super) fn emit_clipped_domain_warning(warnings: &mut Vec<ChartWarning>, axis: &SegmentedAxis, vals: &[f64]) {
    let has_log = axis.segments.iter().any(|s| is_log_like(s.scale));
    if has_log && vals.iter().any(|&v| v <= 0.0) {
        warnings.push(ChartWarning::new("log_axis_floor_clip", "clipped non-positive quantile/bound to lower floor on logarithmic axis"));
    } else if vals.iter().any(|&v| axis.map_value(v).is_none()) {
        warnings.push(ChartWarning::new("axis_domain_clip", "clipped quantile/bound to nearest axis segment boundary"));
    }
}

pub(super) fn oriented_pt(cx: f64, is_horizontal: bool, cat_off: f64, val_pt: f64) -> PointPt {
    if is_horizontal { PointPt::new(val_pt, cx + cat_off) } else { PointPt::new(cx + cat_off, val_pt) }
}

pub(super) fn oriented_span_rect(cx: f64, is_horizontal: bool, half_cat_w: f64, v0_pt: f64, v1_pt: f64) -> RectPt {
    let lo = v0_pt.min(v1_pt);
    let len = (v1_pt - v0_pt).abs();
    if is_horizontal {
        RectPt::new(lo, cx - half_cat_w, len.max(0.8), 2.0 * half_cat_w)
    } else {
        RectPt::new(cx - half_cat_w, lo, 2.0 * half_cat_w, len.max(0.8))
    }
}

/// Orientation-parameterized box-and-whisker configuration shared across column, grouped, and
/// multivariate categorical summary renderers.
#[doc(hidden)]
pub struct BoxWhiskerRenderCfg<'a> {
    pub override_idx: &'a crate::PointOverrideIndex<'a>,
    pub override_series_index: Option<usize>,
    pub cx: f64,
    pub box_w: f64,
    pub whiskers: WhiskerMethod,
    pub fill_color: Rgba8,
    pub stroke_color: Rgba8,
    pub fill_pattern: FillPattern,
    pub show_outliers: bool,
    pub show_all_points: bool,
    pub val_axis: &'a SegmentedAxis,
    pub series_label: &'a str,
    pub is_horizontal: bool,
}

fn render_box_whisker_item_oriented(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    item: &CategorySlotItem,
    slot: SlotGeom,
    val_axis: &SegmentedAxis,
    is_horizontal: bool,
) -> Option<f64> {
    let GraphicalDataObject::BoxAndWhisker { whiskers, fill_color, stroke_color, show_outliers, show_all_points } = item.gdo else {
        return None;
    };
    match &item.payload {
        ExtractedKind::Raw(obs) => {
            let sorted_obs = sorted_finite_obs(obs);
            render_box_whisker_obs(
                scene,
                &sorted_obs,
                &BoxWhiskerRenderCfg {
                    override_idx,
                    override_series_index: item.override_series_index,
                    cx: slot.cx,
                    box_w: slot.width_pt * 0.72,
                    whiskers,
                    fill_color,
                    stroke_color,
                    fill_pattern: item.fill_pattern,
                    show_outliers,
                    show_all_points,
                    val_axis,
                    series_label: &item.match_label,
                    is_horizontal,
                },
            )
        }
        ExtractedKind::PreSummarized { mode, center, lower, upper, source } => {
            let cfg = PresumIntervalCfg {
                override_idx,
                override_series_index: item.override_series_index,
                slot,
                val_axis,
                series_label: &item.match_label,
                is_horizontal,
                fill_color,
                stroke_color,
                fill_pattern: item.fill_pattern,
            };
            if *mode == SubcolumnMode::MedianIqr {
                render_presummarized_range_box(scene, *lower, *center, *upper, &cfg)
            } else if *mode == SubcolumnMode::UpperLowerLimits {
                if !scene.warnings.iter().any(|w| w.code == "boxplot_unsupported_pre_summarized") {
                    scene.warnings.push(ChartWarning::new(
                        "boxplot_unsupported_pre_summarized",
                        "box-and-whisker quartiles require raw replicates or Median/IQR columns; rendered explicit lower/upper range bar instead for UpperLowerLimits data",
                    ));
                }
                render_presummarized_range_box(scene, *lower, *center, *upper, &cfg)
                    .or_else(|| render_presummarized_summary_interval(scene, *center, *lower, *upper, source, &cfg))
            } else {
                if !scene.warnings.iter().any(|w| w.code == "boxplot_unsupported_pre_summarized") {
                    scene.warnings.push(ChartWarning::new(
                        "boxplot_unsupported_pre_summarized",
                        format!(
                            "box-and-whisker quartiles require raw replicates or Median/IQR columns; rendered summary point and interval instead for pre-summarized ({mode:?}) data"
                        ),
                    ));
                }
                render_presummarized_summary_interval(scene, *center, *lower, *upper, source, &cfg)
            }
        }
    }
}

#[doc(hidden)]
pub fn render_box_whisker_obs(scene: &mut ChartScene, sorted_obs: &[RawObs], cfg: &BoxWhiskerRenderCfg<'_>) -> Option<f64> {
    if sorted_obs.is_empty() {
        return None;
    }
    let cx = cfg.cx;
    let box_w = cfg.box_w;
    let val_axis = cfg.val_axis;
    let is_horizontal = cfg.is_horizontal;
    let stroke_color = cfg.stroke_color;
    let clip = scene.plot_rect_pt;
    let sorted = raw_values(sorted_obs);
    let (q1, median, q3) = quartiles_hinge(&sorted)?;
    let (w_lo, w_hi, outlier_indices) = compute_box_whiskers(&sorted, q1, q3, cfg.whiskers);

    let (_, _, c_q1) = val_axis.map_clamped_to_nearest(q1);
    let (_, _, c_med) = val_axis.map_clamped_to_nearest(median);
    let (_, _, c_q3) = val_axis.map_clamped_to_nearest(q3);
    let (_, _, c_wlo) = val_axis.map_clamped_to_nearest(w_lo);
    let (_, _, c_whi) = val_axis.map_clamped_to_nearest(w_hi);
    if c_q1 || c_med || c_q3 || c_wlo || c_whi {
        emit_clipped_domain_warning(&mut scene.warnings, val_axis, &[q1, median, q3, w_lo, w_hi]);
        warn_hidden_center(&mut scene.warnings, val_axis, cfg.series_label, median);
    }

    let stroke = StrokePaint::solid(stroke_color, 1.1);
    let mut extent_pt = emit_segmented_box_and_whiskers(
        scene,
        w_lo,
        q1,
        median,
        q3,
        w_hi,
        &SegmentedBoxWhiskerCfg {
            cx,
            box_w,
            cap_half: box_w * 0.28,
            val_axis,
            is_horizontal,
            fill_color: cfg.fill_color,
            fill_pattern: cfg.fill_pattern,
            whisker_stroke: stroke,
            box_stroke: stroke,
            median_stroke: StrokePaint::solid(stroke_color, 1.75),
        },
    );
    let dot_style = MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: curvebook_palette::MarkerFillMode::Filled,
        size_pt: 3.4,
        fill_color: stroke_color,
        stroke_color,
        stroke_width_pt: 0.5,
    };
    if cfg.show_all_points {
        let dot_ctx = ReplicateDotCtx {
            override_idx: cfg.override_idx,
            override_series_index: cfg.override_series_index,
            cx,
            max_half_w: box_w * 0.42,
            val_axis,
            style: ReplicateOverlayStyle::DeterministicBeeswarm,
            marker: &dot_style,
            series_label: cfg.series_label,
            is_horizontal,
        };
        if let Some(dot_ext) = emit_replicate_dots_oriented(scene, sorted_obs, &dot_ctx) {
            extent_pt = if is_horizontal { extent_pt.max(dot_ext) } else { extent_pt.min(dot_ext) };
        }
    } else if cfg.show_outliers {
        for idx in outlier_indices {
            let Some(obs) = sorted_obs.get(idx) else { continue };
            let resolved = if let Some(series_index) = cfg.override_series_index {
                let Some(m) = cfg.override_idx.resolve_marker_for_cell(series_index, obs.source.row, Some(obs.source.subcol), dot_style) else {
                    continue;
                };
                m
            } else {
                dot_style
            };
            if let Some((_, p_val)) = val_axis.map_value(obs.value) {
                let dot_pt = oriented_pt(cx, is_horizontal, 0.0, p_val);
                emit_marker(&mut scene.primitives, dot_pt, &resolved, Some(clip));
                push_col_point_meta(scene, dot_pt, resolved.size_pt, obs, cfg.series_label);
                extent_pt = if is_horizontal { extent_pt.max(p_val + resolved.size_pt * 0.5) } else { extent_pt.min(p_val) };
            }
        }
    }
    Some(extent_pt)
}

pub(super) fn compute_box_whiskers(sorted: &[f64], q1: f64, q3: f64, method: WhiskerMethod) -> (f64, f64, Vec<usize>) {
    let min_v = sorted.first().copied().unwrap_or(q1);
    let max_v = sorted.last().copied().unwrap_or(q3);
    match method {
        WhiskerMethod::MinToMax => (min_v, max_v, Vec::new()),
        WhiskerMethod::Tukey1_5Iqr => {
            let iqr = (q3 - q1).max(0.0);
            let lo_fence = q1 - 1.5 * iqr;
            let hi_fence = q3 + 1.5 * iqr;
            let w_lo = sorted.iter().copied().find(|&v| v >= lo_fence).unwrap_or(q1).min(q1);
            let w_hi = sorted.iter().rev().copied().find(|&v| v <= hi_fence).unwrap_or(q3).max(q3);
            let outliers = sorted.iter().enumerate().filter_map(|(idx, &v)| (v < lo_fence || v > hi_fence).then_some(idx)).collect();
            (w_lo, w_hi, outliers)
        }
        WhiskerMethod::Percentile10To90 => percentile_whiskers(sorted, 0.10, 0.90),
        WhiskerMethod::Percentile5To95 => percentile_whiskers(sorted, 0.05, 0.95),
        WhiskerMethod::Percentile2_5To97_5 => percentile_whiskers(sorted, 0.025, 0.975),
        WhiskerMethod::Percentile1To99 => percentile_whiskers(sorted, 0.01, 0.99),
    }
}

fn percentile_whiskers(sorted: &[f64], p_lo: f64, p_hi: f64) -> (f64, f64, Vec<usize>) {
    let w_lo = quantile_type6_sorted(sorted, p_lo).unwrap_or(0.0);
    let w_hi = quantile_type6_sorted(sorted, p_hi).unwrap_or(w_lo);
    let scale = (w_hi - w_lo).abs().max(w_lo.abs()).max(w_hi.abs());
    let tol = scale * 1e-12;
    let outliers = sorted.iter().enumerate().filter_map(|(idx, &v)| (v < w_lo - tol || v > w_hi + tol).then_some(idx)).collect();
    (w_lo, w_hi, outliers)
}

/// Orientation-parameterized KDE violin configuration shared across column, grouped, and
/// multivariate categorical summary renderers.
#[doc(hidden)]
pub struct ViolinRenderCfg<'a> {
    pub override_idx: &'a crate::PointOverrideIndex<'a>,
    pub override_series_index: Option<usize>,
    pub cx: f64,
    pub half_max_w: f64,
    pub fill_color: Rgba8,
    pub stroke_color: Rgba8,
    pub fill_pattern: FillPattern,
    pub clip_to_observed_range: bool,
    pub show_median_and_quartiles: bool,
    pub half_violin_with_points: bool,
    pub show_all_points: bool,
    pub val_axis: &'a SegmentedAxis,
    pub series_label: &'a str,
    pub is_horizontal: bool,
    pub legacy_v1: bool,
    pub cached_unclipped_kde: Option<&'a [(f64, f64)]>,
}

fn render_violin_item_oriented(
    scene: &mut ChartScene,
    override_idx: &crate::PointOverrideIndex<'_>,
    item: &CategorySlotItem,
    slot: SlotGeom,
    val_axis: &SegmentedAxis,
    flags: ItemRenderFlags,
) -> Option<f64> {
    let ItemRenderFlags { is_horizontal, legacy_v1, .. } = flags;
    let GraphicalDataObject::Violin { fill_color, stroke_color, clip_to_observed_range, show_median_and_quartiles, half_violin_with_points } =
        item.gdo
    else {
        return None;
    };
    match &item.payload {
        ExtractedKind::Raw(obs) => {
            let sorted_obs = sorted_finite_obs(obs);
            render_violin_obs(
                scene,
                &sorted_obs,
                &ViolinRenderCfg {
                    override_idx,
                    override_series_index: item.override_series_index,
                    cx: slot.cx,
                    half_max_w: slot.width_pt * 0.45,
                    fill_color,
                    stroke_color,
                    fill_pattern: item.fill_pattern,
                    clip_to_observed_range,
                    show_median_and_quartiles,
                    half_violin_with_points,
                    show_all_points: item.violin_show_all_points,
                    val_axis,
                    series_label: &item.match_label,
                    is_horizontal,
                    legacy_v1,
                    cached_unclipped_kde: item.cached_unclipped_kde.as_deref(),
                },
            )
        }
        ExtractedKind::PreSummarized { mode, center, lower, upper, source } => {
            if !scene.warnings.iter().any(|w| w.code == "violin_unsupported_pre_summarized") {
                scene.warnings.push(ChartWarning::new(
                    "violin_unsupported_pre_summarized",
                    format!(
                        "KDE violin density requires raw replicate observations; rendered summary point and interval instead for pre-summarized ({mode:?}) data"
                    ),
                ));
            }
            let cfg = PresumIntervalCfg {
                override_idx,
                override_series_index: item.override_series_index,
                slot,
                val_axis,
                series_label: &item.match_label,
                is_horizontal,
                fill_color,
                stroke_color,
                fill_pattern: item.fill_pattern,
            };
            if matches!(*mode, SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr) {
                render_presummarized_range_box(scene, *lower, *center, *upper, &cfg)
                    .or_else(|| render_presummarized_summary_interval(scene, *center, *lower, *upper, source, &cfg))
            } else {
                render_presummarized_summary_interval(scene, *center, *lower, *upper, source, &cfg)
            }
        }
    }
}

#[doc(hidden)]
pub fn render_violin_obs(scene: &mut ChartScene, sorted_obs: &[RawObs], cfg: &ViolinRenderCfg<'_>) -> Option<f64> {
    if sorted_obs.is_empty() {
        return None;
    }
    let cx = cfg.cx;
    let half_max_w = cfg.half_max_w;
    let val_axis = cfg.val_axis;
    let is_horizontal = cfg.is_horizontal;
    let stroke_color = cfg.stroke_color;
    let clip = scene.plot_rect_pt;
    let sorted = raw_values(sorted_obs);

    let (q1, median, q3) = quartiles_hinge(&sorted)?;

    let (profile, unclipped_bounds) = build_kde_profile(&sorted, cfg.clip_to_observed_range, val_axis, cfg.cached_unclipped_kde);
    if !cfg.clip_to_observed_range {
        maybe_warn_violin_tails_clamped(&mut scene.warnings, val_axis, unclipped_bounds, "violin");
    }
    if sorted.len() >= 2
        && curvebook_math::sum::varies_only_by_rounding(&sorted)
        && !scene.warnings.iter().any(|w| w.code == "degenerate_constant_kde")
    {
        scene.warnings.push(ChartWarning::new(
            "degenerate_constant_kde",
            "KDE density is undefined for constant observations (zero variance); rendered flat reference line instead",
        ));
    }
    if profile.len() < 2 {
        let (_, py, clipped) = val_axis.map_clamped_to_nearest(median);
        if clipped {
            warn_hidden_summary(&mut scene.warnings, val_axis, cfg.series_label, median, "its line is");
            return None;
        }
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(oriented_pt(cx, is_horizontal, -0.5 * half_max_w, py), oriented_pt(cx, is_horizontal, 0.5 * half_max_w, py)),
            fill: None,
            stroke: Some(StrokePaint::solid(stroke_color, 1.5)),
            clip: Some(clip),
        });
        return Some(py);
    }

    let contour_cfg = SegmentedViolinContourCfg {
        profile: profile.as_ref(),
        base_coord_pt: cx,
        left_scale: if cfg.half_violin_with_points { 0.0 } else { -half_max_w },
        right_scale: half_max_w,
        val_axis,
        is_horizontal,
        legacy_v1: cfg.legacy_v1,
        clip,
    };
    let mut extent_pt = emit_segmented_violin_contours(scene, &contour_cfg, |scene, path, seg_clip| {
        emit_patterned_violin_contour(scene, path, cfg.fill_color, cfg.fill_pattern, stroke_color, seg_clip);
    })
    .unwrap_or_else(|| if is_horizontal { clip.x } else { clip.bottom() });

    if cfg.show_median_and_quartiles {
        for (val, width, dash) in [(median, 1.75, LineDashStyle::Solid), (q1, 0.9, LineDashStyle::Dashed), (q3, 0.9, LineDashStyle::Dashed)] {
            if let Some((_, pv)) = val_axis.map_value(val) {
                let d_at_val = interpolate_profile_width(&profile, val) * half_max_w;
                let off0 = if cfg.half_violin_with_points { 0.0 } else { -d_at_val.max(2.0) };
                let off1 = d_at_val.max(2.0);
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(oriented_pt(cx, is_horizontal, off0, pv), oriented_pt(cx, is_horizontal, off1, pv)),
                    fill: None,
                    stroke: Some(stroke_with_dash(stroke_color, width, dash)),
                    clip: Some(clip),
                });
            }
        }
    }

    if cfg.half_violin_with_points {
        let (dot_stroke_color, dot_stroke_width) = if cfg.legacy_v1 { (Rgba8::WHITE, 0.4) } else { (stroke_color, 0.0) };
        let dot_style = MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: curvebook_palette::MarkerFillMode::Filled,
            size_pt: 3.4,
            fill_color: stroke_color,
            stroke_color: dot_stroke_color,
            stroke_width_pt: dot_stroke_width,
        };
        let half_center = cx - 0.52 * half_max_w;
        let dot_ctx = ReplicateDotCtx {
            override_idx: cfg.override_idx,
            override_series_index: cfg.override_series_index,
            cx: half_center,
            max_half_w: 0.40 * half_max_w,
            val_axis,
            style: ReplicateOverlayStyle::DeterministicBeeswarm,
            marker: &dot_style,
            series_label: cfg.series_label,
            is_horizontal,
        };
        if let Some(dot_ext) = emit_replicate_dots_oriented(scene, sorted_obs, &dot_ctx) {
            extent_pt = if is_horizontal { extent_pt.max(dot_ext) } else { extent_pt.min(dot_ext) };
        }
    } else if cfg.show_all_points {
        // Superimpose all observations across the full symmetric violin (`FIG-A2`), leaving
        // median/quartile rules legible behind the deterministic beeswarm dots (`F4.2`, `F5.6`).
        let (dot_stroke_color, dot_stroke_width) = if cfg.legacy_v1 { (Rgba8::WHITE, 0.4) } else { (Rgba8::WHITE, 0.45) };
        let dot_style = MarkerStyle {
            shape: MarkerShape::Circle,
            fill_mode: curvebook_palette::MarkerFillMode::Filled,
            size_pt: 3.4,
            fill_color: stroke_color,
            stroke_color: dot_stroke_color,
            stroke_width_pt: dot_stroke_width,
        };
        let dot_ctx = ReplicateDotCtx {
            override_idx: cfg.override_idx,
            override_series_index: cfg.override_series_index,
            cx,
            max_half_w: 0.42 * half_max_w,
            val_axis,
            style: ReplicateOverlayStyle::DeterministicBeeswarm,
            marker: &dot_style,
            series_label: cfg.series_label,
            is_horizontal,
        };
        if let Some(dot_ext) = emit_replicate_dots_oriented(scene, sorted_obs, &dot_ctx) {
            extent_pt = if is_horizontal { extent_pt.max(dot_ext) } else { extent_pt.min(dot_ext) };
        }
    } else {
        // Without drawn points the cut in the outline is the only trace of values off the axis.
        let hidden: Vec<f64> = sorted.iter().copied().filter(|v| val_axis.map_value(*v).is_none()).collect();
        warn_hidden_points(&mut scene.warnings, val_axis, cfg.series_label, &hidden);
    }

    Some(extent_pt)
}

#[doc(hidden)]
pub struct HalfViolinSpec<'a> {
    pub profile: &'a [(f64, f64)],
    pub base_coord_pt: f64,
    pub signed_max_width_pt: f64,
    pub val_axis: &'a SegmentedAxis,
    pub is_horizontal: bool,
    pub fill: FillPaint,
    pub stroke: Option<StrokePaint>,
    pub clip: RectPt,
    pub legacy_v1: bool,
}

#[doc(hidden)]
pub fn emit_half_violin_polygon(scene: &mut ChartScene, spec: &HalfViolinSpec<'_>) {
    let contour_cfg = SegmentedViolinContourCfg {
        profile: spec.profile,
        base_coord_pt: spec.base_coord_pt,
        left_scale: 0.0,
        right_scale: spec.signed_max_width_pt,
        val_axis: spec.val_axis,
        is_horizontal: spec.is_horizontal,
        legacy_v1: spec.legacy_v1,
        clip: spec.clip,
    };
    let _ = emit_segmented_violin_contours(scene, &contour_cfg, |scene, path, seg_clip| {
        emit_solid_violin_contour(scene, path, spec.fill, spec.stroke, seg_clip);
    });
}

type KdeProfileWithBounds<'a> = (std::borrow::Cow<'a, [(f64, f64)]>, Option<(f64, f64)>);

pub(super) fn build_kde_profile<'a>(
    sorted: &[f64],
    clip_to_observed: bool,
    y_axis: &SegmentedAxis,
    cached_unclipped: Option<&'a [(f64, f64)]>,
) -> KdeProfileWithBounds<'a> {
    let n = sorted.len();
    if n < 2 || curvebook_math::sum::varies_only_by_rounding(sorted) {
        return (std::borrow::Cow::Owned(Vec::new()), None);
    }
    let (Some(&min_v), Some(&max_v)) = (sorted.first(), sorted.last()) else {
        return (std::borrow::Cow::Owned(Vec::new()), None);
    };
    let domain_clamp = if !y_axis.segments.is_empty() {
        let axis_min = y_axis.segments.iter().map(|s| s.domain_min.min(s.domain_max)).fold(f64::INFINITY, f64::min);
        let axis_max = y_axis.segments.iter().map(|s| s.domain_min.max(s.domain_max)).fold(f64::NEG_INFINITY, f64::max);
        let lo = if y_axis.segments.iter().any(|s| is_log_like(s.scale)) && min_v > 0.0 { axis_min.max(min_v * 0.85) } else { axis_min };
        Some((lo, axis_max))
    } else {
        None
    };

    let unclipped_bounds = if !clip_to_observed {
        if let Some(cached) = cached_unclipped
            && let (Some(&(kde_lo, _)), Some(&(kde_hi, _))) = (cached.first(), cached.last())
        {
            let within_clamp = domain_clamp.is_none_or(|(c_lo, c_hi)| (!c_lo.is_finite() || kde_lo >= c_lo) && (!c_hi.is_finite() || kde_hi <= c_hi));
            if within_clamp {
                return (std::borrow::Cow::Borrowed(cached), Some((kde_lo, kde_hi)));
            }
            Some((kde_lo, kde_hi))
        } else if !y_axis.segments.is_empty() {
            if let Some(curve) = curvebook_stats::bootstrap::gaussian_kde_profile_sorted(sorted, KDE_SAMPLES, false, None)
                && let (Some(&(kde_lo, _)), Some(&(kde_hi, _))) = (curve.points.first(), curve.points.last())
            {
                let within_clamp =
                    domain_clamp.is_none_or(|(c_lo, c_hi)| (!c_lo.is_finite() || kde_lo >= c_lo) && (!c_hi.is_finite() || kde_hi <= c_hi));
                if within_clamp {
                    return (std::borrow::Cow::Owned(curve.points), Some((kde_lo, kde_hi)));
                }
                Some((kde_lo, kde_hi))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    if let Some(mut curve) = curvebook_stats::bootstrap::gaussian_kde_profile_sorted(sorted, KDE_SAMPLES, clip_to_observed, domain_clamp) {
        if let Some(clamp) = domain_clamp {
            keep_width_of_whole_profile(&mut curve.points, sorted, clip_to_observed, clamp);
        }
        return (std::borrow::Cow::Owned(curve.points), unclipped_bounds);
    }
    // Fallback band when observations are constant within the clamped domain.
    let pad = if min_v != 0.0 { min_v.abs() * 0.05 } else { 0.1 };
    let mut lo = if clip_to_observed { min_v } else { min_v - 2.0 * pad };
    let mut hi = if clip_to_observed { max_v } else { max_v + 2.0 * pad };
    if let Some((c_lo, c_hi)) = domain_clamp {
        lo = lo.max(c_lo);
        hi = hi.min(c_hi);
    }
    if hi <= lo {
        return (std::borrow::Cow::Owned(Vec::new()), unclipped_bounds);
    }
    let fallback = (0..KDE_SAMPLES).map(|i| (lo + (hi - lo) * ((i as f64) / ((KDE_SAMPLES - 1) as f64)), 0.2)).collect();
    (std::borrow::Cow::Owned(fallback), unclipped_bounds)
}

/// The profile of the visible part has width 1 at its own widest place. When the widest place of the
/// whole distribution is off the axis, scale it back so that a cropped violin is not drawn wider.
fn keep_width_of_whole_profile(visible: &mut [(f64, f64)], sorted: &[f64], clip_to_observed: bool, (lo, hi): (f64, f64)) {
    let Some(whole) = curvebook_stats::bootstrap::gaussian_kde_profile_sorted(sorted, KDE_SAMPLES, clip_to_observed, None) else { return };
    let widest = |points: &[(f64, f64)]| points.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|p| p.0);
    let (Some(peak), Some(visible_peak)) = (widest(&whole.points), widest(visible)) else { return };
    if peak < lo || peak > hi {
        let scale = interpolate_profile_width(&whole.points, visible_peak);
        for point in visible {
            point.1 *= scale;
        }
    }
}

fn interpolate_profile_width(profile: &[(f64, f64)], target_y: f64) -> f64 {
    let idx = profile.partition_point(|&(y, _)| y <= target_y);
    if idx == 0 {
        return profile.first().map_or(0.5, |p| p.1);
    }
    if idx >= profile.len() {
        return profile.last().map_or(0.5, |p| p.1);
    }
    let (Some(&(y0, d0)), Some(&(y1, d1))) = (profile.get(idx - 1), profile.get(idx)) else {
        return profile.last().map_or(0.5, |p| p.1);
    };
    let span = y1 - y0;
    let scale = y0.abs().max(y1.abs());
    let tol = scale * 1e-12;
    let w = if span.abs() > tol && span != 0.0 { crate::clamp_f64_safe((target_y - y0) / span, 0.0, 1.0) } else { 0.0 };
    d0 + w * (d1 - d0)
}

#[doc(hidden)]
pub struct ReplicateDotCtx<'a> {
    pub override_idx: &'a crate::PointOverrideIndex<'a>,
    pub override_series_index: Option<usize>,
    pub cx: f64,
    pub max_half_w: f64,
    pub val_axis: &'a SegmentedAxis,
    pub style: ReplicateOverlayStyle,
    pub marker: &'a MarkerStyle,
    pub series_label: &'a str,
    pub is_horizontal: bool,
}

fn push_col_point_meta(scene: &mut ChartScene, center_pt: PointPt, marker_size_pt: f64, obs: &RawObs, series_label: &str) {
    scene.push_plotted_point(center_pt, (marker_size_pt * 0.5).max(3.0), || {
        (obs.source.clone(), series_label.to_owned(), format_point_value(obs.value))
    });
}

#[doc(hidden)]
pub fn emit_replicate_dots_oriented(scene: &mut ChartScene, obs: &[RawObs], ctx: &ReplicateDotCtx<'_>) -> Option<f64> {
    let clip = scene.plot_rect_pt;
    let mut mapped: Vec<(f64, &RawObs, MarkerStyle)> = Vec::with_capacity(obs.len());
    let mut pts_v: Vec<f64> = Vec::with_capacity(obs.len());
    let mut hidden: Vec<f64> = Vec::new();
    let mut max_dot_r = (ctx.marker.size_pt * 0.5).max(1.2);
    for o in obs {
        let resolved = if let Some(series_index) = ctx.override_series_index {
            let Some(m) = ctx.override_idx.resolve_marker_for_cell(series_index, o.source.row, Some(o.source.subcol), *ctx.marker) else {
                continue;
            };
            m
        } else {
            *ctx.marker
        };
        if let Some((_, pv)) = ctx.val_axis.map_value(o.value) {
            max_dot_r = max_dot_r.max(resolved.size_pt * 0.5);
            mapped.push((pv, o, resolved));
            pts_v.push(pv);
        } else {
            hidden.push(o.value);
        }
    }
    warn_hidden_points(&mut scene.warnings, ctx.val_axis, ctx.series_label, &hidden);
    if mapped.is_empty() {
        return None;
    }

    if mapped.len() > MAX_REPLICATE_MARKERS {
        let total = mapped.len();
        let keep = subsample_sorted_indices(&pts_v, MAX_REPLICATE_MARKERS);
        mapped = keep.iter().filter_map(|&idx| mapped.get(idx).copied()).collect();
        pts_v = keep.iter().filter_map(|&idx| pts_v.get(idx).copied()).collect();
        if !scene.warnings.iter().any(|w| w.code == "replicate_markers_capped") {
            scene.warnings.push(ChartWarning::new(
                "replicate_markers_capped",
                format!("replicate overlay capped to {MAX_REPLICATE_MARKERS} representative markers (from {total} points)"),
            ));
        }
    }

    let offsets = match ctx.style {
        ReplicateOverlayStyle::AlignedColumn => vec![0.0; mapped.len()],
        ReplicateOverlayStyle::DeterministicBeeswarm => crate::scales::position::deterministic_beeswarm_offsets(&pts_v, ctx.max_half_w, max_dot_r),
    };
    let mut extent_pt = if ctx.is_horizontal { clip.x } else { clip.bottom() };
    scene.primitives.reserve(mapped.len());
    let hover_mode = crate::scene::active_hover_meta_mode();
    if hover_mode != crate::scene::HoverMetaMode::Disabled {
        scene.plotted_points.reserve(mapped.len());
    }
    let mut last_val_fmt: Option<(u64, String)> = None;
    for (&(pv, raw, resolved), off) in mapped.iter().zip(offsets.iter()) {
        let dot_pt = oriented_pt(ctx.cx, ctx.is_horizontal, *off, pv);
        emit_marker(&mut scene.primitives, dot_pt, &resolved, Some(clip));
        scene.push_plotted_point(dot_pt, (resolved.size_pt * 0.5).max(3.0), || {
            let bits = raw.value.to_bits();
            let value_summary = match &last_val_fmt {
                Some((prev_bits, prev_str)) if *prev_bits == bits => prev_str.clone(),
                _ => {
                    let formatted = format_point_value(raw.value);
                    last_val_fmt = Some((bits, formatted.clone()));
                    formatted
                }
            };
            (raw.source.clone(), ctx.series_label.to_owned(), value_summary)
        });
        extent_pt = if ctx.is_horizontal { extent_pt.max(pv + resolved.size_pt * 0.5) } else { extent_pt.min(pv - max_dot_r) };
    }
    Some(extent_pt)
}
