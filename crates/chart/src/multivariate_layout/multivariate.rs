//! Multivariate 5-channel bubble scatter and categorical summary figure builders.

use std::borrow::Cow;
use std::collections::HashMap;

use curvebook_doc::{
    ColorChannelMapping, ColorScale, GraphSheet, LevelOrderSpec, MultivariateGraphEncoding, MultivariatePlotMode, ProjectDocument,
    SizeChannelMapping, TableArchetype, VariableColumn, VariableRole,
};
use curvebook_math::SafeClamp;
use curvebook_math::dist::chi2_isf;
use curvebook_math::sum::covariance;
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8};

use crate::markers::{MarkerSizingMode, emit_marker, emit_marker_with_mode, rotated_ellipse_path};
use crate::scales::label_layout::{LabelRepelConfig, RepelLabelInput, place_repelled_labels};
use crate::scales::{
    BubbleMarkKind, BubbleSizeScale, ContinuousColorSpec, LegendEntry, LegendPlacement, NO_SIZE_STROKE_COLOR, apply_diverging_center_domain,
    bubble_size_guide_width_pt_with_categories, categorical_bubble_radius, draw_bubble_size_guide_with_categories, draw_colorbar,
    emit_non_positive_log_color_warning, evaluate_continuous_color, render_legend_with_placement, sanitize_color_domain,
};
use crate::scene::{ChartError, ChartScene, ChartWarning, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, SourceCellId, TextAnchor};
use crate::survival_cat::{
    PlotMarginConfig, SegmentedFrameSpec, alpha_fill, draw_empty_open_frame, layout_and_render_segmented_chrome, polygon_path, solid_stroke,
};
use crate::xy::SegmentedAxis;

use super::categorical_summary::{CatSummaryInput, compile_categorical_summary};

const GROUP_SHAPES: [MarkerShape; 8] = [
    MarkerShape::Circle,
    MarkerShape::Square,
    MarkerShape::TriangleUp,
    MarkerShape::TriangleDown,
    MarkerShape::Diamond,
    MarkerShape::Hexagon,
    MarkerShape::Plus,
    MarkerShape::Cross,
];

const UNASSIGNED_COLOR: Rgba8 = Rgba8::rgb(148, 154, 164);
const UNASSIGNED_STROKE: Rgba8 = Rgba8::rgb(96, 102, 112);

// ============================================================================
// 1. MultipleVariables (5-Channel BubbleScatter & CategoricalSummary)
// ============================================================================

struct BubblePoint {
    row: usize,
    x: f64,
    y: f64,
    color_cat_idx: Option<usize>,
    color_scalar: Option<f64>,
    size_scalar: Option<f64>,
    size_cat_radius: Option<f64>,
    label: Option<String>,
}

pub(super) fn compile_multiple_variables(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let Some(ds) = super::diagnostics::resolve_source_data_sheet_checked(graph, doc, &mut scene.warnings) else {
        draw_empty_open_frame(scene);
        return Ok(());
    };
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        scene.warnings.push(ChartWarning::new("incompatible_table", "MultipleVariables graph expects a MultipleVariables table"));
        draw_empty_open_frame(scene);
        return Ok(());
    };
    let encoding = default_mv_encoding(graph, mv);
    match &encoding.plot_mode {
        MultivariatePlotMode::BubbleScatter => compile_bubble_scatter(graph, mv, &encoding, doc, scene, typography),
        MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } => {
            compile_categorical_summary(graph, &CatSummaryInput { mv, enc: &encoding, gdo, y_error_bars: *y_error_bars }, doc, scene, typography)
        }
    }
}

fn default_mv_encoding(graph: &GraphSheet, mv: &curvebook_doc::MultipleVariablesTable) -> MultivariateGraphEncoding {
    if let Some(enc) = &graph.spec.multivariate {
        return enc.clone();
    }
    MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: usize::from(mv.variables.len() > 1),
        color: ColorChannelMapping::Constant(graph.spec.palette.color_at(0)),
        size: SizeChannelMapping::Constant { radius_pt: 4.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    }
}

pub(super) fn column_categorical_levels(col: &VariableColumn, override_order: Option<&LevelOrderSpec>) -> Vec<String> {
    let spec = override_order.unwrap_or(&col.level_order);
    col.ordered_levels_with(spec).into_iter().map(|s| s.level).collect()
}

pub(super) fn cell_token_str<'a>(col: &'a VariableColumn, row: usize, scratch: &'a mut String) -> Option<&'a str> {
    let cell = col.cells.get(row)?;
    if cell.excluded {
        return None;
    }
    match &cell.value {
        curvebook_doc::CellValue::Empty => None,
        curvebook_doc::CellValue::Text(s) => {
            let tr = s.trim();
            (!tr.is_empty()).then_some(tr)
        }
        curvebook_doc::CellValue::Number(v) if v.is_finite() => {
            use std::fmt::Write as _;
            scratch.clear();
            let _ = write!(scratch, "{v}");
            Some(scratch.as_str())
        }
        curvebook_doc::CellValue::Number(_) => None,
    }
}

pub(super) fn cell_token_cow<'a>(col: &'a VariableColumn, row: usize) -> Option<Cow<'a, str>> {
    let cell = col.cells.get(row)?;
    if cell.excluded {
        return None;
    }
    match &cell.value {
        curvebook_doc::CellValue::Empty => None,
        curvebook_doc::CellValue::Text(s) => {
            let tr = s.trim();
            (!tr.is_empty()).then_some(Cow::Borrowed(tr))
        }
        curvebook_doc::CellValue::Number(v) if v.is_finite() => Some(Cow::Owned(format!("{v}"))),
        curvebook_doc::CellValue::Number(_) => None,
    }
}

pub(super) fn cell_token(col: &VariableColumn, row: usize) -> Option<String> {
    cell_token_cow(col, row).map(Cow::into_owned)
}

struct ExtractedBubbleData {
    points: Vec<BubblePoint>,
    excluded_xy: Vec<(f64, f64)>,
    unassigned_color_count: usize,
    bubble_scale: Option<(BubbleSizeScale, String)>,
    size_categories: Option<Vec<(String, f64)>>,
}

fn extract_bubble_data(
    mv: &curvebook_doc::MultipleVariablesTable,
    enc: &MultivariateGraphEncoding,
    cols: (&VariableColumn, &VariableColumn),
    levels: (&[String], &[String]),
    flags: (bool, bool, bool),
    warnings: &mut Vec<ChartWarning>,
) -> ExtractedBubbleData {
    let (x_col, y_col) = cols;
    let (x_levels, cat_levels) = levels;
    let (x_is_cat, legacy_v1, draw_excluded) = flags;
    let is_cat_color = matches!(enc.color, ColorChannelMapping::Categorical { .. });
    let x_level_index: HashMap<&str, usize> =
        if x_is_cat { x_levels.iter().enumerate().map(|(i, l)| (l.as_str(), i)).collect() } else { HashMap::new() };
    let cat_level_index: HashMap<&str, usize> =
        if is_cat_color { cat_levels.iter().enumerate().map(|(i, l)| (l.as_str(), i)).collect() } else { HashMap::new() };
    let size_cat_spec: Option<(usize, f64, f64, Vec<String>)> = match enc.size {
        SizeChannelMapping::Variable { column, min_radius_pt, max_radius_pt } => mv
            .variables
            .get(column)
            .and_then(|c| (c.role == VariableRole::Categorical).then(|| (column, min_radius_pt, max_radius_pt, column_categorical_levels(c, None)))),
        SizeChannelMapping::Constant { .. } => None,
    };
    let size_cat_index: HashMap<&str, usize> =
        size_cat_spec.as_ref().map(|(_, _, _, lvls)| lvls.iter().enumerate().map(|(i, l)| (l.as_str(), i)).collect()).unwrap_or_default();
    let mut tok_scratch = String::new();
    let mut unassigned_color_count = 0_usize;
    let mut points = Vec::new();
    let mut excluded_xy: Vec<(f64, f64)> = Vec::new();
    for row in 0..mv.row_count() {
        let y_cell = y_col.cells.get(row);
        let y_active = y_cell.and_then(|c| c.active_number());
        let y_excl = y_cell.and_then(|c| c.excluded_number_value());
        let (x_active, x_excl) = if x_is_cat {
            let active = cell_token_str(x_col, row, &mut tok_scratch).and_then(|tok| x_level_index.get(tok).map(|&i| i as f64));
            (active, None)
        } else {
            let x_cell = x_col.cells.get(row);
            (x_cell.and_then(|c| c.active_number()), x_cell.and_then(|c| c.excluded_number_value()))
        };

        let (Some(xv), Some(yv)) = (x_active, y_active) else {
            if draw_excluded && let (Some(ex), Some(ey)) = (x_active.or(x_excl), y_active.or(y_excl)) {
                excluded_xy.push((ex, ey));
            }
            continue;
        };

        let (cat_idx, col_scalar) = extract_row_color(mv, &enc.color, &cat_level_index, row, &mut tok_scratch);
        if is_cat_color && cat_idx.is_none() {
            unassigned_color_count += 1;
        }
        let (size_scalar, size_cat_radius) = if let Some((col_idx, min_r, max_r, ref lvls)) = size_cat_spec {
            let radius = mv
                .variables
                .get(col_idx)
                .and_then(|c| cell_token_str(c, row, &mut tok_scratch))
                .and_then(|tok| size_cat_index.get(tok).copied())
                .map(|lvl_idx| categorical_bubble_radius(lvl_idx, lvls.len(), min_r, max_r));
            (radius, radius)
        } else {
            (extract_row_size(mv, enc.size, row), None)
        };
        let label = enc.label_column.and_then(|lc| mv.variables.get(lc)).and_then(|c| cell_token(c, row));
        points.push(BubblePoint { row, x: xv, y: yv, color_cat_idx: cat_idx, color_scalar: col_scalar, size_scalar, size_cat_radius, label });
    }

    let size_categories = size_cat_spec.map(|(_, min_r, max_r, lvls)| {
        let count = lvls.len();
        lvls.into_iter().enumerate().map(|(i, lbl)| (lbl, categorical_bubble_radius(i, count, min_r, max_r))).collect::<Vec<_>>()
    });

    let bubble_scale: Option<(BubbleSizeScale, String)> =
        if !legacy_v1 && let SizeChannelMapping::Variable { column, min_radius_pt, max_radius_pt } = enc.size {
            let scale = BubbleSizeScale::from_values(points.iter().map(|p| p.size_scalar), min_radius_pt, max_radius_pt);
            if scale.missing_count > 0 {
                warnings.push(ChartWarning::new(
                    "missing_bubble_size",
                    format!(
                        "{} observation(s) have missing or excluded bubble size values; rendered with a distinct no-size marker",
                        scale.missing_count
                    ),
                ));
            }
            let title = mv.variables.get(column).map_or_else(|| String::from("Size"), |v| v.title.clone());
            Some((scale, title))
        } else {
            None
        };

    if unassigned_color_count > 0 {
        warnings.push(ChartWarning::new(
            "unassigned_categorical_color",
            format!(
                "{unassigned_color_count} observation(s) have blank, excluded, or unmatched categorical color values; rendered in neutral unassigned style and excluded from group hulls/ellipses"
            ),
        ));
    }

    ExtractedBubbleData { points, excluded_xy, unassigned_color_count, bubble_scale, size_categories }
}

struct BubbleEmitCtx<'a> {
    graph: &'a GraphSheet,
    enc: &'a MultivariateGraphEncoding,
    y_col_title: &'a str,
    cat_levels: &'a [String],
    cat_palette: PaletteId,
    color_spec: Option<&'a ContinuousColorSpec>,
    bubble_scale: Option<&'a BubbleSizeScale>,
    max_abs_s: f64,
    style: &'a crate::ResolvedFigureStyle,
    typography: &'a curvebook_text::ExportTypography,
}

fn emit_bubble_markers_and_labels(scene: &mut ChartScene, mapped_points: &[(f64, f64, &BubblePoint)], ctx: &BubbleEmitCtx<'_>) {
    let r = scene.plot_rect_pt;
    let is_cat_color = matches!(ctx.enc.color, ColorChannelMapping::Categorical { .. });
    let override_idx = crate::PointOverrideIndex::new(&ctx.graph.spec);
    let mut rendered_centers: Vec<PointPt> = Vec::new();
    let mut pending_labels: Vec<(PointPt, &str, f64)> = Vec::new();
    let collect_centers = ctx.enc.label_column.is_some() && ctx.style.profile != curvebook_doc::FigureStyleProfile::LegacyV1;
    let mut non_positive_log_count = 0_usize;
    let scatter_start = scene.primitives.len();
    let mut emitted_count = 0_usize;
    for &(px, py, pt) in mapped_points {
        let (fill, is_missing_color, is_unassigned) = if let Some(color_spec) = ctx.color_spec {
            match pt.color_scalar {
                Some(v) => {
                    let eval = evaluate_continuous_color(v, color_spec);
                    if eval.non_positive_log {
                        non_positive_log_count += 1;
                    }
                    match eval.color {
                        Some(c) => (c, eval.non_positive_log, false),
                        None => (UNASSIGNED_COLOR, true, true),
                    }
                }
                None => match color_spec.nan_color {
                    Some(nc) => (nc, true, false),
                    None => (UNASSIGNED_COLOR, true, true),
                },
            }
        } else if is_cat_color {
            match pt.color_cat_idx {
                Some(idx) => (ctx.cat_palette.color_at(idx), false, false),
                None => (UNASSIGNED_COLOR, true, true),
            }
        } else {
            match ctx.enc.color {
                ColorChannelMapping::Constant(c) => (c, false, false),
                _ => (ctx.cat_palette.color_at(pt.color_cat_idx.unwrap_or(0)), false, false),
            }
        };
        let (radius, shape, fill_mode, fill_color, stroke_color, stroke_width_pt) = bubble_mark_style(
            &BubbleStyleCtx { scale: ctx.bubble_scale, enc: ctx.enc, cat_levels: ctx.cat_levels, max_abs_s: ctx.max_abs_s },
            pt,
            is_unassigned,
            fill,
        );
        let base_marker = MarkerStyle { shape, fill_mode, size_pt: radius * 2.0, fill_color, stroke_color, stroke_width_pt };
        let Some(marker) =
            override_idx.resolve_marker_for_col(&ctx.graph.spec.primary_source_sheet_id, ctx.enc.y_column, pt.row, Some(0), base_marker)
        else {
            continue;
        };
        let center_pt = PointPt::new(px, py);
        if collect_centers && rendered_centers.len() < crate::scales::label_layout::MAX_REPELLED_OBSTACLES {
            rendered_centers.push(center_pt);
        }
        emit_marker_with_mode(&mut scene.primitives, center_pt, &marker, Some(r), MarkerSizingMode::from_profile(ctx.style.profile));
        emitted_count += 1;
        scene.push_plotted_point(center_pt, (marker.size_pt * 0.5).max(3.0), || {
            let series_label = if is_missing_color {
                String::from("Unassigned")
            } else {
                pt.color_cat_idx.and_then(|idx| ctx.cat_levels.get(idx)).cloned().unwrap_or_else(|| ctx.y_col_title.to_owned())
            };
            (
                SourceCellId { sheet_id: ctx.graph.spec.primary_source_sheet_id.clone(), row: pt.row, col: ctx.enc.y_column, subcol: 0 },
                series_label,
                crate::xy::format_xy_value_summary(pt.x, pt.y),
            )
        });
        if let Some(lbl) = &pt.label {
            if ctx.style.profile == curvebook_doc::FigureStyleProfile::LegacyV1 {
                let lbl_w =
                    curvebook_text::measure_text_pt_with_typography(&curvebook_text::RichText::plain(lbl), ctx.style.dense_pt, ctx.typography, None)
                        .width_pt;
                let (min_x, max_x) = (2.0_f64, (scene.width_pt - 2.0).max(2.0));
                let (ax, anchor) = if px + radius + 2.5 + lbl_w <= max_x {
                    ((px + radius + 2.5).max(min_x), TextAnchor::Start)
                } else if px - radius - 2.5 - lbl_w >= min_x {
                    ((px - radius - 2.5).min(max_x), TextAnchor::End)
                } else {
                    (crate::clamp_f64_safe(px + radius + 2.5, min_x, (max_x - lbl_w).max(min_x)), TextAnchor::Start)
                };
                scene.primitives.push(ScenePrimitive::Text(PositionedText {
                    rich: curvebook_text::RichText::plain(lbl),
                    anchor_pt: PointPt::new(ax, py - radius * 0.2),
                    anchor,
                    font_size_pt: ctx.style.dense_pt,
                    rotation_deg: 0.0,
                    color: Rgba8::rgb(30, 30, 30),
                }));
            } else {
                pending_labels.push((center_pt, lbl.as_str(), radius));
            }
        }
    }
    if ctx.style.profile != curvebook_doc::FigureStyleProfile::LegacyV1 {
        scene.record_scatter_layer_if_dense(&ctx.graph.spec, "mv-scatter", scatter_start, emitted_count, r, Some(r));
    }
    if !pending_labels.is_empty() {
        render_repelled_bubble_labels(scene, r, &pending_labels, &rendered_centers, ctx.style, ctx.typography);
    }
    emit_non_positive_log_color_warning(non_positive_log_count, &mut scene.warnings);
}

struct BubbleGuidesCtx<'a> {
    graph: &'a GraphSheet,
    mv: &'a curvebook_doc::MultipleVariablesTable,
    enc: &'a MultivariateGraphEncoding,
    doc: &'a ProjectDocument,
    info_id: Option<&'a curvebook_doc::SheetId>,
    cat_levels: &'a [String],
    cat_palette: PaletteId,
    color_spec: Option<&'a ContinuousColorSpec>,
    has_cat_legend: bool,
    unassigned_color_count: usize,
    bubble_scale: Option<&'a (BubbleSizeScale, String)>,
    size_categories: Option<&'a [(String, f64)]>,
    style: &'a crate::ResolvedFigureStyle,
    typography: &'a curvebook_text::ExportTypography,
}

fn emit_bubble_guides(scene: &mut ChartScene, ctx: &BubbleGuidesCtx<'_>) {
    let r = scene.plot_rect_pt;
    let is_cat_color = matches!(ctx.enc.color, ColorChannelMapping::Categorical { .. });
    let has_colorbar = ctx.color_spec.is_some();
    let mut guide_x = r.right() + 10.0;
    if let Some(color_spec) = ctx.color_spec {
        let title = match &ctx.enc.color {
            ColorChannelMapping::Continuous { column, .. } => ctx.mv.variables.get(*column).map_or("", |v| v.title.as_str()),
            _ => "",
        };
        draw_colorbar(scene, color_spec, title, RectPt::new(r.right() + 10.0, r.y + 4.0, 11.0, (r.height - 8.0).max(24.0)), ctx.style);
        guide_x = r.right() + 48.0;
    } else if ctx.has_cat_legend {
        let entries = categorical_legend_entries(ctx.cat_levels, ctx.cat_palette, is_cat_color && ctx.unassigned_color_count > 0);
        let _ = render_legend_with_placement(
            &ctx.graph.spec.legend,
            &entries,
            ctx.doc,
            ctx.info_id,
            LegendPlacement {
                outside_right: true,
                marker_sizing: MarkerSizingMode::from_profile(ctx.style.profile),
                style: Some(*ctx.style),
                ..Default::default()
            },
            scene,
            ctx.typography,
        );
        guide_x = r.right() + 10.0;
    }

    if let Some((scale, title)) = ctx.bubble_scale {
        let guide_y = if ctx.has_cat_legend && !has_colorbar {
            (r.y + 18.0 + (ctx.cat_levels.len() as f64 + f64::from(u8::from(ctx.unassigned_color_count > 0))) * 13.0).min(r.bottom() - 28.0)
        } else {
            r.y + 4.0
        };
        let guide_y = guide_y.min((scene.height_pt - 26.0).max(2.0));
        let avail_w = (scene.width_pt - guide_x - 4.0).max(0.0);
        let (gx, gw) = if avail_w >= 24.0 {
            (guide_x, avail_w)
        } else {
            let w = 40.0_f64.min((scene.width_pt - 8.0).max(8.0));
            ((scene.width_pt - 4.0 - w).max(2.0), w)
        };
        let guide_h = (r.bottom().min(scene.height_pt - 2.0) - guide_y).max(16.0).min((scene.height_pt - 2.0 - guide_y).max(4.0));
        draw_bubble_size_guide_with_categories(scene, scale, title, ctx.size_categories, RectPt::new(gx, guide_y, gw, guide_h), ctx.style);
    }
}

fn compile_bubble_scatter(
    graph: &GraphSheet,
    mv: &curvebook_doc::MultipleVariablesTable,
    enc: &MultivariateGraphEncoding,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &curvebook_text::ExportTypography,
) -> Result<(), ChartError> {
    let (Some(x_col), Some(y_col)) = (mv.variables.get(enc.x_column), mv.variables.get(enc.y_column)) else {
        scene.warnings.push(ChartWarning::new("missing_mv_column", "bubble scatter X or Y column index out of bounds"));
        draw_empty_open_frame(scene);
        return Ok(());
    };

    let x_is_cat = x_col.role == VariableRole::Categorical;
    let x_levels = if x_is_cat { column_categorical_levels(x_col, enc.x_level_order_override.as_ref()) } else { Vec::new() };
    let (cat_levels, cat_palette, color_spec_opt, domain_clamp) = resolve_color_channel(mv, enc, graph.spec.palette);
    let is_cat_color = matches!(enc.color, ColorChannelMapping::Categorical { .. });
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let draw_excluded = crate::should_draw_excluded_points(&graph.spec);

    let ExtractedBubbleData { points: raw_points, excluded_xy, unassigned_color_count, bubble_scale, size_categories } =
        extract_bubble_data(mv, enc, (x_col, y_col), (&x_levels, &cat_levels), (x_is_cat, legacy_v1, draw_excluded), &mut scene.warnings);

    if raw_points.is_empty() {
        scene.warnings.push(ChartWarning::new("empty_scatter_data", "no valid complete observations for bubble scatter"));
        draw_empty_open_frame(scene);
        return Ok(());
    }

    let x_is_log = !x_is_cat && graph.spec.x_axis.segments.iter().any(|s| crate::xy::is_log_like(s.scale));
    let y_is_log = graph.spec.y_axis.segments.iter().any(|s| crate::xy::is_log_like(s.scale));
    let mut non_pos_log_pts = 0_usize;
    let points: Vec<BubblePoint> = raw_points
        .into_iter()
        .filter(|p| {
            let bad = (x_is_log && p.x <= 0.0) || (y_is_log && p.y <= 0.0);
            if bad {
                non_pos_log_pts += 1;
            }
            !bad
        })
        .collect();
    if non_pos_log_pts > 0 {
        scene.warnings.push(ChartWarning::new(
            "non_positive_on_log_axis",
            format!("{non_pos_log_pts} bubble observation(s) with non-positive coordinates were omitted on log axis"),
        ));
    }
    if points.is_empty() {
        draw_empty_open_frame(scene);
        return Ok(());
    }

    let (x_min, x_max) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
    let (y_min, y_max) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
    let x_bounds = if x_is_log {
        (x_min * 0.85, x_max * 1.15)
    } else {
        let x_pad = if x_is_cat { 0.5 } else { super::diagnostics::scatter_common::proportional_axis_pad(&graph.spec, x_min, x_max, 0.08) };
        (x_min - x_pad, x_max + x_pad)
    };
    let y_bounds = if y_is_log {
        (y_min * 0.85, y_max * 1.15)
    } else {
        let y_pad = super::diagnostics::scatter_common::proportional_axis_pad(&graph.spec, y_min, y_max, 0.08);
        (y_min - y_pad, y_max + y_pad)
    };
    let has_colorbar = color_spec_opt.is_some();
    let x_cats_opt = x_is_cat.then(|| x_levels.iter().enumerate().map(|(i, lbl)| (i as f64, lbl.clone())).collect::<Vec<_>>());
    let info_id = doc.paired_info_sheet_id(&graph.spec.primary_source_sheet_id);
    let mut legend_labels: Vec<&str> = cat_levels.iter().map(String::as_str).collect();
    if is_cat_color && unassigned_color_count > 0 {
        legend_labels.push("Unassigned");
    }
    let has_cat_legend = !legend_labels.is_empty();
    let legend_box_width_pt = crate::scales::auto_legend_box_width_pt(&graph.spec.legend, legend_labels, doc, info_id, typography);
    let size_guide_extra_right = match &bubble_scale {
        Some((scale, title)) if !has_cat_legend || has_colorbar => {
            bubble_size_guide_width_pt_with_categories(scale, title, size_categories.as_deref())
        }
        Some((scale, title)) => bubble_size_guide_width_pt_with_categories(scale, title, size_categories.as_deref()).max(0.0) * 0.4,
        None => 0.0,
    };
    let (x_axis, y_axis, _) = layout_and_render_segmented_chrome(
        scene,
        graph,
        doc,
        &SegmentedFrameSpec {
            x_bounds,
            y_bounds,
            y2_bounds: None,
            cat_x: x_cats_opt.as_deref(),
            cat_y: None,
            margins: PlotMarginConfig {
                has_legend: has_cat_legend,
                legend_box_width_pt,
                has_colorbar,
                extra_right_pt: size_guide_extra_right,
                ..PlotMarginConfig::default()
            },
        },
        typography,
    );

    let r = scene.plot_rect_pt;
    let color_spec = color_spec_opt.map(|spec| {
        let (lo, hi) = resolve_continuous_color_domain(&points, domain_clamp, &spec.ramp, spec.scale, spec.center, &mut scene.warnings);
        spec.with_domain(lo, hi)
    });
    let max_abs_s = points.iter().filter_map(|p| p.size_scalar.map(f64::abs)).fold(0.0_f64, f64::max);

    let mut grouped_screen: Vec<Vec<(f64, f64)>> = vec![Vec::new(); cat_levels.len().max(1)];
    let mut mapped_points = Vec::with_capacity(points.len());
    let mut out_of_axis_count = 0_usize;
    for pt in &points {
        let (Some((_, px)), Some((_, py))) = (x_axis.map_value(pt.x), y_axis.map_value(pt.y)) else {
            out_of_axis_count += 1;
            continue;
        };
        if let Some(cat_idx) = pt.color_cat_idx
            && let Some(slot) = grouped_screen.get_mut(cat_idx)
        {
            slot.push((px, py));
        }
        mapped_points.push((px, py, pt));
    }
    if out_of_axis_count > 0 {
        scene.warnings.push(ChartWarning::new(
            "points_outside_axis",
            format!("{out_of_axis_count} bubble observation(s) lie outside the visible axis range and were omitted"),
        ));
    }

    draw_hulls_and_ellipses(scene, &grouped_screen, enc, cat_palette, r);

    let style = crate::resolve_figure_style(doc, &graph.spec);
    emit_bubble_markers_and_labels(
        scene,
        &mapped_points,
        &BubbleEmitCtx {
            graph,
            enc,
            y_col_title: &y_col.title,
            cat_levels: &cat_levels,
            cat_palette,
            color_spec: color_spec.as_ref(),
            bubble_scale: bubble_scale.as_ref().map(|(s, _)| s),
            max_abs_s,
            style: &style,
            typography,
        },
    );

    if draw_excluded {
        draw_excluded_xy_marks(scene, &excluded_xy, (&x_axis, &y_axis), style.marker_diameter_pt);
    }

    emit_bubble_guides(
        scene,
        &BubbleGuidesCtx {
            graph,
            mv,
            enc,
            doc,
            info_id,
            cat_levels: &cat_levels,
            cat_palette,
            color_spec: color_spec.as_ref(),
            has_cat_legend,
            unassigned_color_count,
            bubble_scale: bubble_scale.as_ref(),
            size_categories: size_categories.as_deref(),
            style: &style,
            typography,
        },
    );

    Ok(())
}

type ColorChannelResolved = (Vec<String>, PaletteId, Option<ContinuousColorSpec>, Option<(f64, f64)>);

fn resolve_color_channel(
    mv: &curvebook_doc::MultipleVariablesTable,
    enc: &MultivariateGraphEncoding,
    default_pal: PaletteId,
) -> ColorChannelResolved {
    match &enc.color {
        ColorChannelMapping::Constant(_) => (Vec::new(), default_pal, None, None),
        ColorChannelMapping::Categorical { column, palette, level_order_override } => {
            let levels = mv.variables.get(*column).map_or_else(Vec::new, |c| column_categorical_levels(c, level_order_override.as_ref()));
            (levels, *palette, None, None)
        }
        ColorChannelMapping::Continuous { domain_clamp, .. } => {
            (Vec::new(), default_pal, ContinuousColorSpec::from_channel(&enc.color), *domain_clamp)
        }
    }
}

fn extract_row_color(
    mv: &curvebook_doc::MultipleVariablesTable,
    color: &ColorChannelMapping,
    cat_level_index: &HashMap<&str, usize>,
    row: usize,
    tok_scratch: &mut String,
) -> (Option<usize>, Option<f64>) {
    match color {
        ColorChannelMapping::Constant(_) => (Some(0), None),
        ColorChannelMapping::Categorical { column, .. } => {
            let idx = mv.variables.get(*column).and_then(|c| cell_token_str(c, row, tok_scratch)).and_then(|tok| cat_level_index.get(tok).copied());
            (idx, None)
        }
        ColorChannelMapping::Continuous { column, .. } => {
            let val = mv.variables.get(*column).and_then(|c| c.cells.get(row)).and_then(|cell| cell.active_number());
            (Some(0), val)
        }
    }
}

fn extract_row_size(mv: &curvebook_doc::MultipleVariablesTable, size: SizeChannelMapping, row: usize) -> Option<f64> {
    match size {
        SizeChannelMapping::Constant { .. } => Some(1.0),
        SizeChannelMapping::Variable { column, .. } => mv.variables.get(column).and_then(|c| c.cells.get(row)).and_then(|cell| cell.active_number()),
    }
}

fn resolve_continuous_color_domain(
    points: &[BubblePoint],
    clamp: Option<(f64, f64)>,
    ramp: &curvebook_palette::ColorRamp,
    scale: ColorScale,
    center: Option<f64>,
    warnings: &mut Vec<ChartWarning>,
) -> (f64, f64) {
    if let Some((lo, hi)) = clamp {
        let (ca, cb) = apply_diverging_center_domain(ramp, scale, center, lo, hi);
        return sanitize_color_domain(scale, ca, cb, (0.0, 1.0), warnings);
    }
    if matches!(scale, ColorScale::Log10) {
        let (lo, hi) = points
            .iter()
            .filter_map(|p| p.color_scalar)
            .filter(|v| v.is_finite() && *v > 0.0)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
        let (ca, cb) = apply_diverging_center_domain(ramp, scale, center, lo, hi);
        return sanitize_color_domain(scale, ca, cb, (1.0, 100.0), warnings);
    }
    let (lo, hi) = points.iter().filter_map(|p| p.color_scalar).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
    let (ca, cb) = apply_diverging_center_domain(ramp, scale, center, lo, hi);
    sanitize_color_domain(scale, ca, cb, (0.0, 1.0), warnings)
}

fn bubble_radius_pt(size: SizeChannelMapping, scalar: f64, max_abs_s: f64) -> f64 {
    match size {
        SizeChannelMapping::Constant { radius_pt } => radius_pt.max(1.5),
        SizeChannelMapping::Variable { min_radius_pt, max_radius_pt, .. } => {
            let lo = min_radius_pt.min(max_radius_pt).max(1.2);
            let hi = max_radius_pt.max(min_radius_pt).max(lo);
            if !max_abs_s.is_finite() || max_abs_s <= 0.0 {
                0.5 * (lo + hi)
            } else {
                crate::clamp_f64_safe(hi * (scalar.abs() / max_abs_s).sqrt(), lo, hi)
            }
        }
    }
}

fn draw_hulls_and_ellipses(scene: &mut ChartScene, grouped: &[Vec<(f64, f64)>], enc: &MultivariateGraphEncoding, palette: PaletteId, clip: RectPt) {
    if !enc.show_convex_hulls && !enc.show_confidence_ellipses {
        return;
    }
    for (idx, pts) in grouped.iter().enumerate() {
        let color = match enc.color {
            ColorChannelMapping::Constant(c) => c,
            _ => palette.color_at(idx),
        };
        if enc.show_convex_hulls && pts.len() >= 3 {
            let hull = convex_hull(pts);
            if hull.len() >= 3 {
                scene.primitives.push(ScenePrimitive::Path {
                    path: polygon_path(&hull),
                    fill: Some(alpha_fill(color, 34)),
                    stroke: Some(solid_stroke(color, 1.0, LineDashStyle::Solid)),
                    clip: Some(clip),
                });
            }
        }
        if enc.show_confidence_ellipses && pts.len() >= 3 {
            emit_confidence_ellipse(scene, pts, color, clip);
        }
    }
}

fn convex_hull(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut sorted: Vec<(f64, f64)> = points.iter().copied().filter(|(x, y)| x.is_finite() && y.is_finite()).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    sorted.dedup_by(|a, b| (a.0 - b.0).abs() <= 1e-9 && (a.1 - b.1).abs() <= 1e-9);
    if sorted.len() < 3 {
        return sorted;
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &p in &sorted {
        while let [.., a, b] = lower.as_slice() {
            if cross(*a, *b, p) <= 0.0 {
                let _ = lower.pop();
            } else {
                break;
            }
        }
        lower.push(p);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &p in sorted.iter().rev() {
        while let [.., a, b] = upper.as_slice() {
            if cross(*a, *b, p) <= 0.0 {
                let _ = upper.pop();
            } else {
                break;
            }
        }
        upper.push(p);
    }
    let _ = lower.pop();
    let _ = upper.pop();
    lower.extend(upper);
    lower
}

fn emit_confidence_ellipse(scene: &mut ChartScene, pts: &[(f64, f64)], color: Rgba8, clip: RectPt) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
    let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
    let nf = n as f64;
    let mx = xs.iter().sum::<f64>() / nf;
    let my = ys.iter().sum::<f64>() / nf;
    let cxx = xs.iter().map(|x| (x - mx) * (x - mx)).sum::<f64>() / (nf - 1.0);
    let cyy = ys.iter().map(|y| (y - my) * (y - my)).sum::<f64>() / (nf - 1.0);
    let cxy = covariance(&xs, &ys).unwrap_or(0.0);

    let trace = cxx + cyy;
    let diff = cxx - cyy;
    let disc = (diff * diff + 4.0 * cxy * cxy).sqrt();
    let lam1 = (0.5 * (trace + disc)).max(1.0);
    let lam2 = (0.5 * (trace - disc)).max(1.0);
    let angle = 0.5 * (2.0 * cxy).atan2(diff);
    let chi2_crit = chi2_isf(0.05, 2.0).unwrap_or(5.991_464_547);
    let k = chi2_crit.sqrt();

    let rx = k * lam1.sqrt();
    let ry = k * lam2.sqrt();
    let path = rotated_ellipse_path(mx, my, rx, ry, angle);
    scene.primitives.push(ScenePrimitive::Path {
        path,
        fill: Some(alpha_fill(color, 26)),
        stroke: Some(solid_stroke(color, 1.1, LineDashStyle::Dashed)),
        clip: Some(clip),
    });
}

struct BubbleStyleCtx<'a> {
    scale: Option<&'a BubbleSizeScale>,
    enc: &'a MultivariateGraphEncoding,
    cat_levels: &'a [String],
    max_abs_s: f64,
}

fn group_shape_for(pt: &BubblePoint, cat_levels: &[String]) -> MarkerShape {
    match pt.color_cat_idx {
        Some(idx) if !cat_levels.is_empty() => GROUP_SHAPES.get(idx % GROUP_SHAPES.len()).copied().unwrap_or(MarkerShape::Circle),
        _ => MarkerShape::Circle,
    }
}

/// Resolve `(radius, shape, fill mode, fill, stroke, stroke width)` for one bubble (`F5.1`; `LegacyV1` when `scale` is `None`).
fn bubble_mark_style(
    ctx: &BubbleStyleCtx<'_>,
    pt: &BubblePoint,
    is_unassigned: bool,
    fill: Rgba8,
) -> (f64, MarkerShape, MarkerFillMode, Rgba8, Rgba8, f64) {
    let shape = if is_unassigned { MarkerShape::Circle } else { group_shape_for(pt, ctx.cat_levels) };
    let filled = || {
        if is_unassigned {
            (MarkerFillMode::Open, Rgba8::rgba(fill.r, fill.g, fill.b, 180), UNASSIGNED_STROKE, 1.0)
        } else {
            (MarkerFillMode::Filled, Rgba8::rgba(fill.r, fill.g, fill.b, 210), Rgba8::rgba(25, 25, 25, 210), 0.75)
        }
    };
    if let Some(cat_radius) = pt.size_cat_radius {
        let (mode, f, s, w) = filled();
        return (cat_radius, shape, mode, f, s, w);
    }
    let Some(scale) = ctx.scale else {
        let radius = bubble_radius_pt(ctx.enc.size, pt.size_scalar.unwrap_or(1.0), ctx.max_abs_s);
        let (mode, f, s, w) = filled();
        return (radius, shape, mode, f, s, w);
    };
    match scale.map(pt.size_scalar) {
        BubbleMarkKind::Positive { radius_pt, .. } => {
            let (mode, f, s, w) = filled();
            (radius_pt, shape, mode, f, s, w)
        }
        BubbleMarkKind::Negative { radius_pt, .. } => {
            let stroke_c = if is_unassigned { UNASSIGNED_STROKE } else { Rgba8::rgba(fill.r, fill.g, fill.b, 235) };
            (radius_pt, shape, MarkerFillMode::Open, Rgba8::TRANSPARENT, stroke_c, 1.2)
        }
        BubbleMarkKind::Zero { radius_pt } => {
            let stroke_c = if is_unassigned { UNASSIGNED_STROKE } else { Rgba8::rgba(25, 25, 25, 210) };
            (radius_pt, MarkerShape::Circle, MarkerFillMode::Filled, Rgba8::rgba(fill.r, fill.g, fill.b, 230), stroke_c, 0.5)
        }
        BubbleMarkKind::Missing { radius_pt } => (radius_pt, MarkerShape::Cross, MarkerFillMode::Open, Rgba8::TRANSPARENT, NO_SIZE_STROKE_COLOR, 1.0),
    }
}

fn render_repelled_bubble_labels(
    scene: &mut ChartScene,
    plot_rect: RectPt,
    pending_labels: &[(PointPt, &str, f64)],
    point_obstacles: &[PointPt],
    style: &crate::ResolvedFigureStyle,
    typography: &curvebook_text::ExportTypography,
) {
    use crate::scales::label_layout::{MAX_REPELLED_LABELS, MAX_REPELLED_OBSTACLES};
    let leader_stroke = solid_stroke(Rgba8::rgba(80, 86, 96, 185), style.leader_pt, LineDashStyle::Solid);
    let cfg = LabelRepelConfig { padding_pt: style.spacing_xs_pt, leader_min_dist_pt: style.spacing_md_pt, ..LabelRepelConfig::default() };

    // Fast path when all labels fit within the repulsion cap: preserve exact ordering and layout.
    if pending_labels.len() <= MAX_REPELLED_LABELS {
        let mut obstacles: Vec<PointPt> = Vec::with_capacity(MAX_REPELLED_OBSTACLES);
        for &(anchor_pt, _, _) in pending_labels {
            if obstacles.len() >= MAX_REPELLED_OBSTACLES {
                break;
            }
            obstacles.push(anchor_pt);
        }
        for &pt in point_obstacles {
            if obstacles.len() >= MAX_REPELLED_OBSTACLES {
                break;
            }
            obstacles.push(pt);
        }
        let repel_inputs: Vec<RepelLabelInput> = pending_labels
            .iter()
            .enumerate()
            .map(|(idx, &(anchor_pt, lbl, radius))| {
                let metrics =
                    curvebook_text::measure_text_pt_with_typography(&curvebook_text::RichText::plain(lbl), style.dense_pt, typography, None);
                RepelLabelInput {
                    anchor_pt,
                    width_pt: metrics.width_pt.max(6.0),
                    height_pt: (metrics.ascent_pt + metrics.descent_pt).max(style.dense_pt),
                    priority: radius * 10.0 - (idx as f64) * 1e-3,
                }
            })
            .collect();
        let placements = place_repelled_labels(plot_rect, &repel_inputs, &obstacles, cfg);
        for (&(anchor_pt, lbl, _), placed) in pending_labels.iter().zip(placements.iter()) {
            if let Some(end_pt) = placed.leader_end_pt {
                scene.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(anchor_pt, end_pt),
                    fill: None,
                    stroke: Some(leader_stroke),
                    clip: Some(plot_rect),
                });
            }
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: curvebook_text::RichText::plain(lbl),
                anchor_pt: placed.text_anchor_pt,
                anchor: TextAnchor::Start,
                font_size_pt: style.dense_pt,
                rotation_deg: 0.0,
                color: Rgba8::rgb(30, 30, 30),
            }));
        }
        return;
    }

    // Large label set (> MAX_REPELLED_LABELS): select top MAX_REPELLED_LABELS in O(N) and
    // measure text only for those active labels (`CB-1156`).
    let mut order: Vec<usize> = (0..pending_labels.len()).collect();
    let cmp_idx = |&a: &usize, &b: &usize| -> std::cmp::Ordering {
        match (pending_labels.get(a), pending_labels.get(b)) {
            (Some(&(aa, _, ra)), Some(&(ab, _, rb))) => {
                let pa = ra * 10.0 - (a as f64) * 1e-3;
                let pb = rb * 10.0 - (b as f64) * 1e-3;
                pb.total_cmp(&pa).then_with(|| aa.y.total_cmp(&ab.y)).then_with(|| aa.x.total_cmp(&ab.x)).then_with(|| a.cmp(&b))
            }
            _ => a.cmp(&b),
        }
    };
    let (active_slice, pivot, overflow_slice) = order.select_nth_unstable_by(MAX_REPELLED_LABELS, cmp_idx);
    active_slice.sort_by(cmp_idx);

    let mut obstacles: Vec<PointPt> = Vec::with_capacity(MAX_REPELLED_OBSTACLES);
    let mut active_inputs: Vec<RepelLabelInput> = Vec::with_capacity(active_slice.len());
    for &idx in active_slice.iter() {
        let Some(&(anchor_pt, lbl, radius)) = pending_labels.get(idx) else { continue };
        if obstacles.len() < MAX_REPELLED_OBSTACLES {
            obstacles.push(anchor_pt);
        }
        let metrics = curvebook_text::measure_text_pt_with_typography(&curvebook_text::RichText::plain(lbl), style.dense_pt, typography, None);
        active_inputs.push(RepelLabelInput {
            anchor_pt,
            width_pt: metrics.width_pt.max(6.0),
            height_pt: (metrics.ascent_pt + metrics.descent_pt).max(style.dense_pt),
            priority: radius * 10.0 - (idx as f64) * 1e-3,
        });
    }
    let placements = place_repelled_labels(plot_rect, &active_inputs, &obstacles, cfg);
    for (&idx, placed) in active_slice.iter().zip(placements.iter()) {
        let Some(&(anchor_pt, lbl, _)) = pending_labels.get(idx) else { continue };
        if let Some(end_pt) = placed.leader_end_pt {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(anchor_pt, end_pt),
                fill: None,
                stroke: Some(leader_stroke),
                clip: Some(plot_rect),
            });
        }
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: curvebook_text::RichText::plain(lbl),
            anchor_pt: placed.text_anchor_pt,
            anchor: TextAnchor::Start,
            font_size_pt: style.dense_pt,
            rotation_deg: 0.0,
            color: Rgba8::rgb(30, 30, 30),
        }));
    }

    // Place overflow labels in O(1) at their clamped NE anchor box without invoking the text shaper.
    let off = cfg.anchor_offset_pt.max(2.0);
    let margin = 2.0_f64;
    let max_w = (plot_rect.width - 4.0).max(6.0);
    let max_h = (plot_rect.height - 4.0).max(6.0);
    let h = (style.dense_pt * 1.15).clamp_or_lo(6.0, max_h);
    let min_x = plot_rect.x + margin;
    let min_y = plot_rect.y + margin;
    let max_y = (plot_rect.bottom() - margin - h).max(min_y);
    for &idx in std::iter::once(&*pivot).chain(overflow_slice.iter()) {
        let Some(&(anchor_pt, lbl, _)) = pending_labels.get(idx) else { continue };
        let w = (lbl.chars().count() as f64 * style.dense_pt * 0.55).clamp_or_lo(6.0, max_w);
        let max_x = (plot_rect.right() - margin - w).max(min_x);
        let rx = (anchor_pt.x + off).clamp_or_lo(min_x, max_x);
        let ry = (anchor_pt.y - off - h).clamp_or_lo(min_y, max_y);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: curvebook_text::RichText::plain(lbl),
            anchor_pt: PointPt::new(rx + 1.0, ry + h - 1.5),
            anchor: TextAnchor::Start,
            font_size_pt: style.dense_pt,
            rotation_deg: 0.0,
            color: Rgba8::rgb(30, 30, 30),
        }));
    }
}

pub(super) fn draw_excluded_xy_marks(scene: &mut ChartScene, points: &[(f64, f64)], axes: (&SegmentedAxis, &SegmentedAxis), marker_diameter_pt: f64) {
    let (x_axis, y_axis) = axes;
    let clip = scene.plot_rect_pt;
    let marker = crate::excluded_point_marker_style(marker_diameter_pt);
    let mut hidden_excluded = 0_usize;
    for &(ex, ey) in points {
        if let (Some((_, px)), Some((_, py))) = (x_axis.map_value(ex), y_axis.map_value(ey)) {
            emit_marker(&mut scene.primitives, PointPt::new(px, py), &marker, Some(clip));
        } else {
            hidden_excluded += 1;
        }
    }
    if hidden_excluded > 0 {
        scene.warnings.push(ChartWarning::new(
            "excluded_points_outside_axis",
            format!("{hidden_excluded} excluded point(s) lie outside the visible axis range"),
        ));
    }
}

fn categorical_legend_entries(cat_levels: &[String], cat_palette: PaletteId, with_unassigned: bool) -> Vec<LegendEntry> {
    let mut entries: Vec<LegendEntry> = cat_levels
        .iter()
        .enumerate()
        .map(|(idx, lbl)| {
            let col = cat_palette.color_at(idx);
            let shape = GROUP_SHAPES.get(idx % GROUP_SHAPES.len()).copied().unwrap_or(MarkerShape::Circle);
            LegendEntry::marker(
                lbl.clone(),
                MarkerStyle {
                    shape,
                    fill_color: col,
                    stroke_color: Rgba8::BLACK,
                    stroke_width_pt: 0.6,
                    size_pt: 5.5,
                    fill_mode: MarkerFillMode::Filled,
                },
            )
        })
        .collect();
    if with_unassigned {
        entries.push(LegendEntry::marker(
            String::from("Unassigned"),
            MarkerStyle {
                shape: MarkerShape::Circle,
                fill_color: UNASSIGNED_COLOR,
                stroke_color: UNASSIGNED_STROKE,
                stroke_width_pt: 1.0,
                size_pt: 5.5,
                fill_mode: MarkerFillMode::Open,
            },
        ));
    }
    entries
}
