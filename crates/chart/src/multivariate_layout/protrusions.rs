//! Protrusions-based multi-panel grid layout solver (`F6.3`, `F6.6`):
//! aligns panels on their core `plot_rect`s while keeping axis ticks, titles, colorbars,
//! and panel badges in gutters without distorting `plot_rect` sizes, honoring `tell_width`,
//! `tell_height`, separate row/column gutters, and `tight_fit` canvas sizing.

use std::collections::{BTreeMap, HashMap};

use curvebook_doc::{LayoutItem, LayoutSheet, ProjectDocument, Protrusions, SharedLegendPosition, SheetId, SizePt};
use curvebook_palette::{MarkerShape, Rgba8};
use curvebook_text::ExportTypography;

use super::layout_sheet::{
    CompiledGraphEntry, EmitLayoutContentCtx, LayoutGraphFetchCtx, LayoutPaintOrder, PlacedPanel, check_out_of_bounds, compile_or_fetch_layout_graph,
    emit_layout_contents,
};
use super::layout_vocab::{LiveGraphMeta, compute_grid_label_suppressions, suppression_key};
use super::shared_legend::{LegendSizeLimit, prepare_layout_shared_legend};
use crate::scene::{ChartError, ChartScene, ChartWarning, LayoutCompileOverrides, PointPt, RectPt, with_layout_overrides};

const MIN_CORE_TRACK_PT: f64 = 24.0;

#[derive(Debug, Clone)]
pub(crate) struct ProtrusionGridItemInput {
    pub row: usize,
    pub col: usize,
    pub row_span: usize,
    pub col_span: usize,
    pub tell_width: bool,
    pub tell_height: bool,
    pub intrinsic_core_w: f64,
    pub intrinsic_core_h: f64,
    pub protrusions: Protrusions,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SolvedGridItem {
    pub core_rect_pt: RectPt,
    pub outer_rect_pt: RectPt,
    pub cell_outer_top_left_pt: PointPt,
}

#[derive(Debug, Clone)]
pub(crate) struct ProtrusionGridOutput {
    pub page_width_pt: f64,
    pub page_height_pt: f64,
    pub items: Vec<SolvedGridItem>,
}

struct TrackItem1D {
    start: usize,
    span: usize,
    tell: bool,
    intrinsic_size: f64,
    start_prot: f64,
    end_prot: f64,
}

struct SolvedTracks1D {
    page_span: f64,
    outer_starts: Vec<f64>,
    core_starts: Vec<f64>,
    sizes: Vec<f64>,
}

fn collect_track_requirements(
    n_tracks: usize,
    items: &[TrackItem1D],
    gap_pt: f64,
    start_prots: &[f64],
    end_prots: &[f64],
) -> (Vec<Option<f64>>, Vec<f64>) {
    let mut fixed_req: Vec<Option<f64>> = vec![None; n_tracks];
    let mut flex_hint: Vec<f64> = vec![MIN_CORE_TRACK_PT; n_tracks];
    for it in items {
        if it.span == 1 {
            let t = it.start.min(n_tracks - 1);
            let sz = if it.intrinsic_size.is_finite() { it.intrinsic_size.max(MIN_CORE_TRACK_PT) } else { MIN_CORE_TRACK_PT };
            if let Some(fh) = flex_hint.get_mut(t) {
                *fh = fh.max(sz);
            }
            if it.tell
                && let Some(slot) = fixed_req.get_mut(t)
            {
                *slot = Some(slot.map_or(sz, |prev| prev.max(sz)));
            }
        }
    }
    for it in items {
        if it.span <= 1 {
            continue;
        }
        let s = it.start.min(n_tracks - 1);
        let e_excl = s.saturating_add(it.span).min(n_tracks);
        if e_excl <= s + 1 {
            continue;
        }
        let internal_chrome: f64 =
            (s..(e_excl - 1)).map(|k| end_prots.get(k).copied().unwrap_or(0.0) + gap_pt + start_prots.get(k + 1).copied().unwrap_or(0.0)).sum();
        let raw_sz = if it.intrinsic_size.is_finite() { it.intrinsic_size } else { MIN_CORE_TRACK_PT };
        let needed_core = (raw_sz - internal_chrome).max(MIN_CORE_TRACK_PT * ((e_excl - s) as f64));
        if it.tell {
            let cur_sum: f64 = (s..e_excl).map(|t| fixed_req.get(t).copied().flatten().unwrap_or(0.0)).sum();
            let tell_indices: Vec<usize> = (s..e_excl).filter(|&t| fixed_req.get(t).copied().flatten().is_some()).collect();
            if cur_sum + 1e-6 < needed_core {
                let targets: Vec<usize> = if tell_indices.is_empty() { (s..e_excl).collect() } else { tell_indices };
                let extra = (needed_core - cur_sum) / (targets.len().max(1) as f64);
                for t in targets {
                    if let Some(slot) = fixed_req.get_mut(t) {
                        *slot = Some(slot.unwrap_or(0.0) + extra);
                    }
                }
            }
        } else {
            let cur_sum: f64 = (s..e_excl).map(|t| flex_hint.get(t).copied().unwrap_or(MIN_CORE_TRACK_PT)).sum();
            if cur_sum + 1e-6 < needed_core {
                let extra = (needed_core - cur_sum) / ((e_excl - s) as f64);
                for t in s..e_excl {
                    if let Some(fh) = flex_hint.get_mut(t) {
                        *fh += extra;
                    }
                }
            }
        }
    }
    (fixed_req, flex_hint)
}

fn distribute_track_sizes(
    n_tracks: usize,
    fixed_req: &[Option<f64>],
    flex_hint: &[f64],
    avail_page_span: f64,
    total_chrome: f64,
    tight_fit: bool,
) -> Vec<f64> {
    if tight_fit {
        return (0..n_tracks)
            .map(|t| {
                fixed_req.get(t).copied().flatten().unwrap_or_else(|| flex_hint.get(t).copied().unwrap_or(MIN_CORE_TRACK_PT)).max(MIN_CORE_TRACK_PT)
            })
            .collect();
    }
    let avail_core = (avail_page_span - total_chrome).max(MIN_CORE_TRACK_PT * (n_tracks as f64));
    let fixed_sum: f64 = fixed_req.iter().filter_map(|&x| x).sum();
    let flex_count = fixed_req.iter().filter(|x| x.is_none()).count();
    if flex_count == 0 {
        let scale = if fixed_sum > avail_core && fixed_sum > 0.0 { avail_core / fixed_sum } else { 1.0 };
        return fixed_req.iter().map(|req| (req.unwrap_or(MIN_CORE_TRACK_PT) * scale).max(MIN_CORE_TRACK_PT)).collect();
    }
    let min_flex_total = (flex_count as f64) * MIN_CORE_TRACK_PT;
    let max_fixed_budget = (avail_core - min_flex_total).max(0.0);
    let fixed_scale = if fixed_sum > max_fixed_budget && fixed_sum > 0.0 { max_fixed_budget / fixed_sum } else { 1.0 };
    let flex_size = ((avail_core - fixed_sum * fixed_scale) / (flex_count as f64)).max(MIN_CORE_TRACK_PT);
    fixed_req
        .iter()
        .map(|req| match req {
            Some(w) => (*w * fixed_scale).max(MIN_CORE_TRACK_PT),
            None => flex_size,
        })
        .collect()
}

fn solve_1d_tracks(
    n_tracks: usize,
    items: &[TrackItem1D],
    avail_page_span: f64,
    gap_pt: f64,
    margin_start: f64,
    margin_end: f64,
    tight_fit: bool,
) -> SolvedTracks1D {
    if n_tracks == 0 {
        let total = margin_start + margin_end;
        return SolvedTracks1D {
            page_span: if tight_fit { total.max(1.0) } else { avail_page_span.max(1.0) },
            outer_starts: Vec::new(),
            core_starts: Vec::new(),
            sizes: Vec::new(),
        };
    }

    let mut start_prots = vec![0.0_f64; n_tracks];
    let mut end_prots = vec![0.0_f64; n_tracks];
    for it in items {
        let s = it.start.min(n_tracks - 1);
        let e = it.start.saturating_add(it.span.max(1)).saturating_sub(1).min(n_tracks - 1);
        if let Some(slot) = start_prots.get_mut(s) {
            *slot = slot.max(it.start_prot.max(0.0));
        }
        if let Some(slot) = end_prots.get_mut(e) {
            *slot = slot.max(it.end_prot.max(0.0));
        }
    }

    let (fixed_req, flex_hint) = collect_track_requirements(n_tracks, items, gap_pt, &start_prots, &end_prots);
    let total_chrome =
        margin_start + margin_end + start_prots.iter().sum::<f64>() + end_prots.iter().sum::<f64>() + ((n_tracks.saturating_sub(1)) as f64) * gap_pt;
    let sizes = distribute_track_sizes(n_tracks, &fixed_req, &flex_hint, avail_page_span, total_chrome, tight_fit);

    let mut outer_starts = Vec::with_capacity(n_tracks);
    let mut core_starts = Vec::with_capacity(n_tracks);
    let mut cursor = margin_start;
    for t in 0..n_tracks {
        outer_starts.push(cursor);
        let sp = start_prots.get(t).copied().unwrap_or(0.0);
        let sz = sizes.get(t).copied().unwrap_or(MIN_CORE_TRACK_PT);
        let ep = end_prots.get(t).copied().unwrap_or(0.0);
        let core = cursor + sp;
        core_starts.push(core);
        cursor = core + sz + ep + if t + 1 < n_tracks { gap_pt } else { 0.0 };
    }
    let natural_span = cursor + margin_end;
    let page_span = if tight_fit { natural_span.max(1.0) } else { avail_page_span.max(natural_span).max(1.0) };

    SolvedTracks1D { page_span, outer_starts, core_starts, sizes }
}

/// Measure directional [`Protrusions`] of a compiled [`ChartScene`] around its `plot_rect_pt`.
#[must_use]
pub(crate) fn scene_protrusions(scene: &ChartScene, has_badge: bool) -> Protrusions {
    let left = scene.plot_rect_pt.x.max(0.0);
    let right = (scene.width_pt - scene.plot_rect_pt.right()).max(0.0);
    let top = scene.plot_rect_pt.y.max(0.0);
    let bottom = (scene.height_pt - scene.plot_rect_pt.bottom()).max(0.0);
    let mut prot = Protrusions::new(left, right, top, bottom);
    if has_badge {
        prot.top = prot.top.max(18.0);
        prot.left = prot.left.max(16.0);
    }
    prot
}

/// Solve core `plot_rect` alignment, track widths/heights (`tell_width`/`tell_height`),
/// gutter protrusions, and optional `tight_fit` canvas dimensions across a 2D panel grid (`F6.3`).
#[must_use]
pub(crate) fn solve_protrusion_grid(
    items: &[ProtrusionGridItemInput],
    page_w_pt: f64,
    page_h_pt: f64,
    col_gap_pt: f64,
    row_gap_pt: f64,
    page_margins: Protrusions,
    tight_fit: bool,
) -> ProtrusionGridOutput {
    let safe_col_gap = if col_gap_pt.is_finite() { col_gap_pt.max(0.0) } else { 12.0 };
    let safe_row_gap = if row_gap_pt.is_finite() { row_gap_pt.max(0.0) } else { 12.0 };
    let margins = Protrusions::new(page_margins.left, page_margins.right, page_margins.top, page_margins.bottom);

    const MAX_GRID_TRACKS: usize = curvebook_doc::MAX_LAYOUT_ITEMS.saturating_mul(2).saturating_add(2);
    let n_cols = items.iter().map(|it| it.col.saturating_add(it.col_span.max(1))).max().unwrap_or(0).min(MAX_GRID_TRACKS);
    let n_rows = items.iter().map(|it| it.row.saturating_add(it.row_span.max(1))).max().unwrap_or(0).min(MAX_GRID_TRACKS);

    let x_items: Vec<TrackItem1D> = items
        .iter()
        .map(|it| TrackItem1D {
            start: it.col,
            span: it.col_span.max(1),
            tell: it.tell_width,
            intrinsic_size: it.intrinsic_core_w,
            start_prot: it.protrusions.left,
            end_prot: it.protrusions.right,
        })
        .collect();
    let y_items: Vec<TrackItem1D> = items
        .iter()
        .map(|it| TrackItem1D {
            start: it.row,
            span: it.row_span.max(1),
            tell: it.tell_height,
            intrinsic_size: it.intrinsic_core_h,
            start_prot: it.protrusions.top,
            end_prot: it.protrusions.bottom,
        })
        .collect();

    let solved_x = solve_1d_tracks(n_cols, &x_items, page_w_pt, safe_col_gap, margins.left, margins.right, tight_fit);
    let solved_y = solve_1d_tracks(n_rows, &y_items, page_h_pt, safe_row_gap, margins.top, margins.bottom, tight_fit);

    let solved_items = items
        .iter()
        .map(|it| {
            let c0 = it.col.min(n_cols.saturating_sub(1));
            let c1 = (it.col + it.col_span.max(1) - 1).min(n_cols.saturating_sub(1));
            let r0 = it.row.min(n_rows.saturating_sub(1));
            let r1 = (it.row + it.row_span.max(1) - 1).min(n_rows.saturating_sub(1));

            let cx0 = solved_x.core_starts.get(c0).copied().unwrap_or(margins.left);
            let cx1 = solved_x.core_starts.get(c1).copied().unwrap_or(cx0) + solved_x.sizes.get(c1).copied().unwrap_or(MIN_CORE_TRACK_PT);
            let cy0 = solved_y.core_starts.get(r0).copied().unwrap_or(margins.top);
            let cy1 = solved_y.core_starts.get(r1).copied().unwrap_or(cy0) + solved_y.sizes.get(r1).copied().unwrap_or(MIN_CORE_TRACK_PT);

            let core_rect_pt = RectPt::new(cx0, cy0, (cx1 - cx0).max(1.0), (cy1 - cy0).max(1.0));
            let outer_rect_pt = RectPt::new(
                core_rect_pt.x - it.protrusions.left.max(0.0),
                core_rect_pt.y - it.protrusions.top.max(0.0),
                core_rect_pt.width + it.protrusions.horizontal().max(0.0),
                core_rect_pt.height + it.protrusions.vertical().max(0.0),
            );
            let cell_outer_top_left_pt =
                PointPt::new(solved_x.outer_starts.get(c0).copied().unwrap_or(0.0), solved_y.outer_starts.get(r0).copied().unwrap_or(0.0));
            SolvedGridItem { core_rect_pt, outer_rect_pt, cell_outer_top_left_pt }
        })
        .collect();

    ProtrusionGridOutput {
        page_width_pt: if tight_fit { solved_x.page_span } else { page_w_pt.max(1.0) },
        page_height_pt: if tight_fit { solved_y.page_span } else { page_h_pt.max(1.0) },
        items: solved_items,
    }
}

struct GridAssignment {
    row: usize,
    col: usize,
    row_span: usize,
    col_span: usize,
    tell_width: bool,
    tell_height: bool,
}

#[derive(Clone, Copy)]
struct GridCellBlock {
    row: usize,
    col: usize,
    row_span: usize,
    col_span: usize,
}

impl GridCellBlock {
    fn contains(self, row: usize, col: usize) -> bool {
        row >= self.row && row - self.row < self.row_span && col >= self.col && col - self.col < self.col_span
    }
}

/// First unoccupied cell at or after `(row, col)` in row-major reading order over `grid_cols` columns.
///
/// Rows below every occupied block are always free, so the scan ends within `max_row + item_count + 1` rows.
fn first_free_cell(occupied: &[GridCellBlock], row: usize, col: usize, grid_cols: usize, item_count: usize) -> (usize, usize) {
    if grid_cols == 0 {
        return (row, 0);
    }
    let is_free = |r: usize, c: usize| !occupied.iter().any(|b| b.contains(r, c));
    if is_free(row, col) {
        return (row, col);
    }
    let max_row = occupied.iter().map(|b| b.row.saturating_add(b.row_span)).max().unwrap_or(0);
    let row_limit = max_row.max(row).saturating_add(item_count).saturating_add(1);
    let start = row.saturating_mul(grid_cols).saturating_add(col.min(grid_cols.saturating_sub(1)));
    let end = row_limit.saturating_mul(grid_cols);
    (start..end).map(|i| (i / grid_cols, i % grid_cols)).find(|&(r, c)| is_free(r, c)).unwrap_or((row_limit, 0))
}

/// Grid cell of every layout item plus the row and column of every live graph panel.
pub(super) struct ResolvedGridAssignments {
    items: Vec<Option<GridAssignment>>,
    pub panel_rows: Vec<usize>,
    pub panel_cols: Vec<usize>,
}

pub(super) fn resolve_grid_assignments(
    layout: &LayoutSheet,
    live_graph_metas: &[LiveGraphMeta<'_>],
    band_rows: &[usize],
    band_cols: &[usize],
    reading_rank_of: &[usize],
) -> ResolvedGridAssignments {
    let pg = &layout.spec.protrusion_grid;
    let distinct_rows = band_rows.iter().copied().max().unwrap_or(0) + 1;
    let distinct_cols = band_cols.iter().copied().max().unwrap_or(0) + 1;
    let bands_collapsed = live_graph_metas.len() >= 2 && distinct_rows <= 1 && distinct_cols <= 1;
    let tmpl_cols = layout.spec.grid_template.map_or(1, |(_, c)| usize::from(c).max(1));

    let mut panel_rows = Vec::with_capacity(live_graph_metas.len());
    let mut panel_cols = Vec::with_capacity(live_graph_metas.len());
    let mut all_assignments = Vec::with_capacity(layout.spec.items.len());
    let mut panel_cursor = 0usize;

    // Cells claimed by explicit placements of items that exist, so auto-placed panels never land on them.
    let mut occupied: Vec<GridCellBlock> = pg
        .placements
        .iter()
        .filter(|p| layout.spec.items.iter().any(|item| item.id() == p.item_id))
        .map(|p| GridCellBlock { row: p.row, col: p.col, row_span: p.row_span.max(1), col_span: p.col_span.max(1) })
        .collect();
    let grid_cols = occupied.iter().map(|b| b.col.saturating_add(b.col_span)).chain([tmpl_cols, distinct_cols]).max().unwrap_or(1).max(1);

    for item in &layout.spec.items {
        let explicit = pg.placements.iter().find(|p| p.item_id == item.id());
        if let Some(p) = explicit {
            let assign = GridAssignment {
                row: p.row,
                col: p.col,
                row_span: p.row_span.max(1),
                col_span: p.col_span.max(1),
                tell_width: p.tell_width,
                tell_height: p.tell_height,
            };
            if matches!(item, LayoutItem::LiveGraph { .. }) {
                panel_rows.push(assign.row);
                panel_cols.push(assign.col);
                panel_cursor += 1;
            }
            all_assignments.push(Some(assign));
        } else if matches!(item, LayoutItem::LiveGraph { .. }) {
            let (r, c) = if bands_collapsed && layout.spec.grid_template.is_some() {
                let rank = reading_rank_of.get(panel_cursor).copied().unwrap_or(panel_cursor);
                (rank / tmpl_cols, rank % tmpl_cols)
            } else {
                (band_rows.get(panel_cursor).copied().unwrap_or(0), band_cols.get(panel_cursor).copied().unwrap_or(0))
            };
            let (r, c) = first_free_cell(&occupied, r, c, grid_cols, layout.spec.items.len());
            occupied.push(GridCellBlock { row: r, col: c, row_span: 1, col_span: 1 });
            panel_rows.push(r);
            panel_cols.push(c);
            panel_cursor += 1;
            all_assignments.push(Some(GridAssignment {
                row: r,
                col: c,
                row_span: 1,
                col_span: 1,
                tell_width: pg.default_tell_width,
                tell_height: pg.default_tell_height,
            }));
        } else {
            all_assignments.push(None);
        }
    }
    ResolvedGridAssignments { items: all_assignments, panel_rows, panel_cols }
}

pub(super) struct ProtrusionCompileCtx<'a> {
    pub live_graph_metas: &'a [LiveGraphMeta<'a>],
    pub reading_order: &'a [usize],
    pub reading_rank_of: &'a [usize],
    pub grid: &'a ResolvedGridAssignments,
    pub visual_vocab: &'a HashMap<String, (Rgba8, MarkerShape)>,
    pub typography: &'a ExportTypography,
}

/// Exact resolved per-panel drawn geometry from the layout compiler (`CB-1721`).
///
/// Reflects the exact placement produced by [`crate::compile_layout`] for both freeform
/// (`align_plot_origins`) and `protrusion_grid` + `shared_legend` modes.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedLayoutPanelMetrics {
    /// Position of the panel in `LayoutSpec::items`, counting every kind of item.
    pub panel_index: usize,
    pub panel_id: String,
    pub graph_sheet_id: SheetId,
    pub sub_width_pt: f64,
    pub sub_height_pt: f64,
    pub sub_plot_rect_pt: RectPt,
    pub effective_scale: f64,
    pub drawn_plot_rect_pt: RectPt,
}

pub(super) fn collect_resolved_panel_metrics(
    live_graph_metas: &[LiveGraphMeta<'_>],
    panels: &[PlacedPanel],
    compiled_graphs: &[CompiledGraphEntry],
) -> Vec<ResolvedLayoutPanelMetrics> {
    let mut out = Vec::with_capacity(panels.len());
    for panel in panels {
        let Some(meta) = live_graph_metas.get(panel.panel_idx) else {
            continue;
        };
        let Some(sub) = panel.cache_idx.and_then(|idx| compiled_graphs.get(idx)).and_then(|e| e.scene.as_ref()) else {
            continue;
        };
        let pr = sub.plot_rect_pt;
        let s = panel.scale;
        let drawn_plot_rect_pt = RectPt::new(panel.tx + s * pr.x, panel.ty + s * pr.y, pr.width * s, pr.height * s);
        out.push(ResolvedLayoutPanelMetrics {
            panel_index: meta.item_index,
            panel_id: meta.item_id.to_owned(),
            graph_sheet_id: meta.graph_sheet_id.clone(),
            sub_width_pt: sub.width_pt,
            sub_height_pt: sub.height_pt,
            sub_plot_rect_pt: pr,
            effective_scale: s,
            drawn_plot_rect_pt,
        });
    }
    out
}

/// Compile a [`LayoutSheet`] using the two-pass Protrusions Grid Layout Solver (`F6.3`, `F6.6`)
/// and optional page-level shared & merged legend (`F6.4`).
pub(super) fn compile_protrusion_grid_layout(
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    ctx: &ProtrusionCompileCtx<'_>,
    panel_metrics_out: Option<&mut Vec<ResolvedLayoutPanelMetrics>>,
) -> Result<ChartScene, ChartError> {
    let page_pt = layout.spec.page_size_pt();
    let pg = &layout.spec.protrusion_grid;
    let shared_spec = &layout.spec.shared_legend;
    let suppressions = compute_grid_label_suppressions(layout, doc, ctx.live_graph_metas, &ctx.grid.panel_rows, &ctx.grid.panel_cols, false);

    // Pass 1: compile each unique (graph_sheet_id, suppression) to measure natural core sizes,
    // outer chrome protrusions, and discrete legend entries.
    let mut pass1_graphs: Vec<CompiledGraphEntry> = Vec::new();
    let mut pass1_cache: std::collections::BTreeMap<(&SheetId, u8), usize> = std::collections::BTreeMap::new();
    let mut pass1_panels: Vec<PlacedPanel> = Vec::new();
    let mut pass1_panel_prots: Vec<Protrusions> = Vec::new();
    let mut pass1_panel_scales: Vec<f64> = Vec::new();
    let mut pass1_warnings: Vec<ChartWarning> = Vec::new();

    let pass1_ov = LayoutCompileOverrides { suppress_panel_legend: shared_spec.enabled, use_suppressed_protrusions: true, plot_rect_override: None };

    let mut grid_inputs: Vec<ProtrusionGridItemInput> = Vec::new();
    let mut item_to_grid_idx: Vec<Option<usize>> = vec![None; layout.spec.items.len()];
    let mut panel_counter = 0usize;

    let fetch_ctx = LayoutGraphFetchCtx { doc, visual_vocab: ctx.visual_vocab, typography: ctx.typography };

    with_layout_overrides(pass1_ov, || {
        for (item_idx, item) in layout.spec.items.iter().enumerate() {
            let assign_opt = ctx.grid.items.get(item_idx).and_then(Option::as_ref);
            match item {
                LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, scale_percent, badge_override, .. } => {
                    let badge_index = ctx.reading_rank_of.get(panel_counter).copied().unwrap_or(panel_counter);
                    let badge = badge_override.clone().or_else(|| layout.spec.panel_badges.badge_for(badge_index));
                    let has_badge = badge.is_some();
                    let suppression = suppressions.get(panel_counter).copied().unwrap_or_default();
                    let cache_idx = compile_or_fetch_layout_graph(graph_sheet_id, suppression, None, &fetch_ctx, &mut pass1_graphs, &mut pass1_cache);
                    if let Some(entry) = pass1_graphs.get(cache_idx)
                        && let Some((code, msg)) = &entry.warning
                    {
                        pass1_warnings.push(ChartWarning::new(*code, msg.clone()));
                    }
                    let pct = if scale_percent.is_finite() && *scale_percent > 0.0 { (*scale_percent / 100.0).max(0.05) } else { 1.0 };
                    let raw_prot =
                        pass1_graphs.get(cache_idx).and_then(|e| e.scene.as_ref()).map_or(Protrusions::ZERO, |sub| scene_protrusions(sub, has_badge));
                    let unsuppressed_idx = if suppression == crate::scene::AxisLabelSuppression::default() {
                        cache_idx
                    } else {
                        compile_or_fetch_layout_graph(
                            graph_sheet_id,
                            crate::scene::AxisLabelSuppression::default(),
                            None,
                            &fetch_ctx,
                            &mut pass1_graphs,
                            &mut pass1_cache,
                        )
                    };
                    let (core_w, core_h) = pass1_graphs
                        .get(unsuppressed_idx)
                        .and_then(|e| e.scene.as_ref())
                        .map_or_else(|| (bounds_pt.width, bounds_pt.height), |sub| (sub.plot_rect_pt.width * pct, sub.plot_rect_pt.height * pct));
                    let scaled_prot = Protrusions::new(raw_prot.left * pct, raw_prot.right * pct, raw_prot.top * pct, raw_prot.bottom * pct);
                    let fallback_assign = GridAssignment {
                        row: 0,
                        col: 0,
                        row_span: 1,
                        col_span: 1,
                        tell_width: pg.default_tell_width,
                        tell_height: pg.default_tell_height,
                    };
                    let assign = assign_opt.unwrap_or(&fallback_assign);
                    let g_idx = grid_inputs.len();
                    grid_inputs.push(ProtrusionGridItemInput {
                        row: assign.row,
                        col: assign.col,
                        row_span: assign.row_span,
                        col_span: assign.col_span,
                        tell_width: assign.tell_width,
                        tell_height: assign.tell_height,
                        intrinsic_core_w: core_w,
                        intrinsic_core_h: core_h,
                        protrusions: scaled_prot,
                    });
                    if let Some(slot) = item_to_grid_idx.get_mut(item_idx) {
                        *slot = Some(g_idx);
                    }
                    pass1_panel_prots.push(raw_prot);
                    pass1_panel_scales.push(pct);
                    pass1_panels.push(PlacedPanel {
                        panel_idx: panel_counter,
                        row_idx: assign.row,
                        col_idx: assign.col,
                        bounds: RectPt::from(*bounds_pt),
                        badge,
                        badge_anchor_pt: None,
                        cache_idx: Some(cache_idx),
                        scale: pct,
                        tx: 0.0,
                        ty: 0.0,
                    });
                    panel_counter += 1;
                }
                LayoutItem::LiveTable { bounds_pt, .. } | LayoutItem::TextCallout { bounds_pt, .. } | LayoutItem::EmbeddedImage { bounds_pt, .. } => {
                    if let Some(assign) = assign_opt {
                        let g_idx = grid_inputs.len();
                        grid_inputs.push(ProtrusionGridItemInput {
                            row: assign.row,
                            col: assign.col,
                            row_span: assign.row_span,
                            col_span: assign.col_span,
                            tell_width: assign.tell_width,
                            tell_height: assign.tell_height,
                            intrinsic_core_w: bounds_pt.width,
                            intrinsic_core_h: bounds_pt.height,
                            protrusions: Protrusions::ZERO,
                        });
                        if let Some(slot) = item_to_grid_idx.get_mut(item_idx) {
                            *slot = Some(g_idx);
                        }
                    }
                }
            }
        }
    });

    // Prepare page-level shared legend (building on Pass-1 legend_entries in reading order).
    let mut margins = pg.page_margins_pt;
    let layout_style = crate::resolve_layout_figure_style(doc);
    if !layout.spec.col_labels.is_empty() {
        margins.top = margins.top.max(layout_style.axis_title_pt + 8.0);
    }
    if !layout.spec.row_labels.is_empty() {
        margins.right = margins.right.max(layout_style.axis_title_pt + 14.0);
    }

    let mut prepared_legend = prepare_layout_shared_legend(
        layout,
        doc,
        &pass1_panels,
        &pass1_graphs,
        ctx.reading_order,
        &LegendSizeLimit {
            width_pt: (page_pt.width - margins.horizontal()).max(80.0),
            height_pt: (shared_spec.position == SharedLegendPosition::Explicit).then(|| (page_pt.height - 8.0).max(16.0)),
        },
        ctx.typography,
    );

    let grid_rows = grid_inputs.iter().map(|g| g.row + g.row_span).max().unwrap_or(1).max(1);
    let grid_cols = grid_inputs.iter().map(|g| g.col + g.col_span).max().unwrap_or(1).max(1);

    let legend_grid_idx = if let Some((ref prep, _)) = prepared_legend
        && shared_spec.position != SharedLegendPosition::Explicit
    {
        let (l_row, l_col, l_rspan, l_cspan, l_tw, l_th) = match shared_spec.position {
            SharedLegendPosition::Right => (0, grid_cols, grid_rows, 1, shared_spec.tell_size, false),
            SharedLegendPosition::Left => {
                for g in &mut grid_inputs {
                    g.col += 1;
                }
                (0, 0, grid_rows, 1, shared_spec.tell_size, false)
            }
            SharedLegendPosition::Bottom => (grid_rows, 0, 1, grid_cols, false, shared_spec.tell_size),
            SharedLegendPosition::Top => {
                for g in &mut grid_inputs {
                    g.row += 1;
                }
                (0, 0, 1, grid_cols, false, shared_spec.tell_size)
            }
            SharedLegendPosition::Explicit => (0, 0, 1, 1, false, false),
        };
        let idx = grid_inputs.len();
        grid_inputs.push(ProtrusionGridItemInput {
            row: l_row,
            col: l_col,
            row_span: l_rspan,
            col_span: l_cspan,
            tell_width: l_tw,
            tell_height: l_th,
            intrinsic_core_w: prep.box_w_pt,
            intrinsic_core_h: prep.box_h_pt,
            protrusions: Protrusions::ZERO,
        });
        Some(idx)
    } else {
        None
    };

    let col_gap_pt = pg.col_gap_pt.unwrap_or(layout.spec.col_gutter_pt);
    let row_gap_pt = pg.row_gap_pt.unwrap_or(layout.spec.row_gutter_pt);
    let solve = |inputs: &[ProtrusionGridItemInput]| {
        solve_protrusion_grid(inputs, page_pt.width, page_pt.height, col_gap_pt, row_gap_pt, margins, pg.tight_fit)
    };
    let mut solved = solve(&grid_inputs);

    // A side legend spans the panel rows without setting their height, so a long one continues in
    // extra columns (up to half the page) instead of losing entries (`CB-2009`).
    if matches!(shared_spec.position, SharedLegendPosition::Left | SharedLegendPosition::Right)
        && let Some(gi) = legend_grid_idx
        && let Some(core_h) = solved.items.get(gi).map(|s| s.core_rect_pt.height)
        && prepared_legend.as_ref().is_some_and(|(prep, _)| prep.box_h_pt > core_h + 0.5)
        && let Some(wider) = prepare_layout_shared_legend(
            layout,
            doc,
            &pass1_panels,
            &pass1_graphs,
            ctx.reading_order,
            &LegendSizeLimit { width_pt: (page_pt.width - margins.horizontal()).max(80.0) * 0.5, height_pt: Some(core_h) },
            ctx.typography,
        )
    {
        if let Some(input) = grid_inputs.get_mut(gi) {
            input.intrinsic_core_w = wider.0.box_w_pt;
            input.intrinsic_core_h = wider.0.box_h_pt;
        }
        prepared_legend = Some(wider);
        solved = solve(&grid_inputs);
    }
    let mut scene =
        ChartScene::new(layout.id.as_str(), layout.title.clone(), solved.page_width_pt, solved.page_height_pt, layout.spec.background_fill);
    scene.warnings.extend(pass1_warnings);

    // Pass 2: re-compile each LiveGraph panel at its exact solved core plot_rect and placement!
    let mut pass2_graphs: Vec<CompiledGraphEntry> = Vec::with_capacity(pass1_panels.len());
    let mut pass2_cache: BTreeMap<(&SheetId, u8, [u64; 6]), usize> = BTreeMap::new();
    let mut panels: Vec<PlacedPanel> = Vec::with_capacity(pass1_panels.len());
    let mut paint_order: Vec<LayoutPaintOrder<'_>> = Vec::with_capacity(layout.spec.items.len());
    let mut cur_panel = 0usize;

    for (item_idx, item) in layout.spec.items.iter().enumerate() {
        let solved_item = item_to_grid_idx.get(item_idx).and_then(|opt| opt.and_then(|gi| solved.items.get(gi).copied()));
        match item {
            LayoutItem::LiveGraph { graph_sheet_id, .. } => {
                let p1 = pass1_panels.get(cur_panel);
                let raw_prot = pass1_panel_prots.get(cur_panel).copied().unwrap_or(Protrusions::ZERO);
                let pct = pass1_panel_scales.get(cur_panel).copied().unwrap_or(1.0);
                let suppression = suppressions.get(cur_panel).copied().unwrap_or_default();
                let solved_rect = solved_item.map_or_else(|| p1.map_or(RectPt::default(), |p| p.bounds), |s| s.core_rect_pt);
                let badge_anchor = solved_item.map(|s| PointPt::new(s.cell_outer_top_left_pt.x + 4.0, s.cell_outer_top_left_pt.y + 12.0));

                let unscaled_core_w = (solved_rect.width / pct).max(8.0);
                let unscaled_core_h = (solved_rect.height / pct).max(8.0);
                let target_canvas = SizePt::new(unscaled_core_w + raw_prot.horizontal(), unscaled_core_h + raw_prot.vertical());
                let target_plot_rect = RectPt::new(raw_prot.left, raw_prot.top, unscaled_core_w, unscaled_core_h);

                let pass2_key = (
                    graph_sheet_id,
                    suppression_key(suppression),
                    [
                        target_canvas.width.to_bits(),
                        target_canvas.height.to_bits(),
                        target_plot_rect.x.to_bits(),
                        target_plot_rect.y.to_bits(),
                        target_plot_rect.width.to_bits(),
                        target_plot_rect.height.to_bits(),
                    ],
                );
                let cache_idx = if let Some(&existing) = pass2_cache.get(&pass2_key) {
                    existing
                } else {
                    let pass2_ov = LayoutCompileOverrides {
                        suppress_panel_legend: shared_spec.enabled,
                        use_suppressed_protrusions: true,
                        plot_rect_override: Some(target_plot_rect),
                    };
                    let mut local_cache = BTreeMap::new();
                    let idx = with_layout_overrides(pass2_ov, || {
                        compile_or_fetch_layout_graph(
                            graph_sheet_id,
                            suppression,
                            Some(target_canvas),
                            &fetch_ctx,
                            &mut pass2_graphs,
                            &mut local_cache,
                        )
                    });
                    pass2_cache.insert(pass2_key, idx);
                    idx
                };
                let tx = solved_rect.x - raw_prot.left * pct;
                let ty = solved_rect.y - raw_prot.top * pct;
                let outer_bounds = pass2_graphs.get(cache_idx).and_then(|e| e.scene.as_ref()).map_or_else(
                    || RectPt::new(tx, ty, target_canvas.width * pct, target_canvas.height * pct),
                    |sub| RectPt::new(tx, ty, sub.width_pt * pct, sub.height_pt * pct),
                );
                check_out_of_bounds(&mut scene, item.id(), outer_bounds, solved.page_width_pt, solved.page_height_pt);
                let p_vec_idx = panels.len();
                panels.push(PlacedPanel {
                    panel_idx: cur_panel,
                    row_idx: p1.map_or(0, |p| p.row_idx),
                    col_idx: p1.map_or(0, |p| p.col_idx),
                    bounds: outer_bounds,
                    badge: p1.and_then(|p| p.badge.clone()),
                    badge_anchor_pt: badge_anchor,
                    cache_idx: Some(cache_idx),
                    scale: pct,
                    tx,
                    ty,
                });
                paint_order.push(LayoutPaintOrder::Panel(p_vec_idx));
                cur_panel += 1;
            }
            LayoutItem::LiveTable { bounds_pt, .. } | LayoutItem::TextCallout { bounds_pt, .. } => {
                let eff_bounds = solved_item.map_or_else(|| RectPt::from(*bounds_pt), |s| s.core_rect_pt);
                check_out_of_bounds(&mut scene, item.id(), eff_bounds, solved.page_width_pt, solved.page_height_pt);
                paint_order.push(LayoutPaintOrder::Other(item, eff_bounds));
            }
            LayoutItem::EmbeddedImage { bounds_pt, lock_aspect_ratio, .. } => {
                let eff_bounds = solved_item.map_or_else(
                    || RectPt::from(*bounds_pt),
                    |s| {
                        if *lock_aspect_ratio {
                            fit_rect_preserving_aspect(s.core_rect_pt, bounds_pt.width, bounds_pt.height)
                        } else {
                            s.core_rect_pt
                        }
                    },
                );
                check_out_of_bounds(&mut scene, item.id(), eff_bounds, solved.page_width_pt, solved.page_height_pt);
                paint_order.push(LayoutPaintOrder::Other(item, eff_bounds));
            }
        }
    }

    if let Some(metrics_out) = panel_metrics_out {
        *metrics_out = collect_resolved_panel_metrics(ctx.live_graph_metas, &panels, &pass2_graphs);
        return Ok(scene);
    }

    let shared_legend_draw = prepared_legend.map(|(prep, lstyle)| {
        let rect = if let Some(gi) = legend_grid_idx
            && let Some(sl) = solved.items.get(gi)
        {
            let cr = sl.core_rect_pt;
            let w = prep.box_w_pt.min(cr.width);
            let h = prep.box_h_pt.min(cr.height);
            let x = match shared_spec.position {
                SharedLegendPosition::Top | SharedLegendPosition::Bottom => cr.x + (cr.width - w).max(0.0) * 0.5,
                _ => cr.x,
            };
            RectPt::new(x, cr.y, w, h)
        } else {
            let rect =
                super::shared_legend::compute_freeform_shared_legend_rect(shared_spec, &prep, &panels, solved.page_width_pt, solved.page_height_pt);
            super::shared_legend::warn_if_shared_legend_overlaps_panels(&mut scene, rect, &panels);
            rect
        };
        (prep, lstyle, rect)
    });

    emit_layout_contents(
        &mut scene,
        layout,
        doc,
        &mut EmitLayoutContentCtx {
            panels: &mut panels,
            compiled_graphs: &mut pass2_graphs,
            paint_order,
            shared_legend_draw,
            typography: ctx.typography,
        },
    )?;
    Ok(scene)
}

fn fit_rect_preserving_aspect(cell: RectPt, intrinsic_w: f64, intrinsic_h: f64) -> RectPt {
    if !intrinsic_w.is_finite()
        || !intrinsic_h.is_finite()
        || intrinsic_w <= 0.0
        || intrinsic_h <= 0.0
        || !cell.width.is_finite()
        || !cell.height.is_finite()
        || cell.width <= 0.0
        || cell.height <= 0.0
    {
        return cell;
    }
    let scale = (cell.width / intrinsic_w).min(cell.height / intrinsic_h);
    let w = (intrinsic_w * scale).max(1.0_f64.min(cell.width));
    let h = (intrinsic_h * scale).max(1.0_f64.min(cell.height));
    RectPt::new(cell.x + (cell.width - w) * 0.5, cell.y + (cell.height - h) * 0.5, w, h)
}
