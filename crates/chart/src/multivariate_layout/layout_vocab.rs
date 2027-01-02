//! Reading-order panel indexing (`F6.5`), layout-level visual vocabulary (`F6.4`),
//! and linked-grid axis label suppression (`F6.6`) for `LayoutSheet` compilation.

use std::collections::HashMap;

use curvebook_doc::{AxisSlot, GraphSheet, LayoutSheet, ProjectDocument, SeriesSpec, SheetId, TableArchetype, default_marker_shape};
use curvebook_palette::{MarkerShape, PaletteId, Rgba8};

use crate::scene::{AxisLabelSuppression, RectPt};

/// Vertical tolerance in typographic points for grouping side-by-side panels into one reading-order row band (`F6.5`).
const ROW_BAND_TOL_PT: f64 = 4.0;
/// Horizontal tolerance in typographic points for grouping stacked panels into one grid column band (`F6.3`, `F6.6`).
const COL_BAND_TOL_PT: f64 = 16.0;

pub(super) struct LiveGraphMeta<'a> {
    /// Position in `LayoutSpec::items`, which also holds text, tables, and images.
    pub item_index: usize,
    pub item_id: &'a str,
    pub graph_sheet_id: &'a SheetId,
    pub bounds: RectPt,
}

pub(super) fn suppression_key(s: AxisLabelSuppression) -> u8 {
    u8::from(s.suppress_x_title)
        | (u8::from(s.suppress_x_tick_labels) << 1)
        | (u8::from(s.suppress_y_title) << 2)
        | (u8::from(s.suppress_y_tick_labels) << 3)
}

/// Compute reading order (row-banded top-to-bottom, left-to-right; exact ties by stored index)
/// and per-panel row-band indices (`F6.5`). Legacy layouts preserve stored order (`F2.11`).
pub(super) fn compute_reading_order_and_rows(bounds: &[RectPt], is_legacy: bool) -> (Vec<usize>, Vec<usize>) {
    let n = bounds.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut by_top: Vec<usize> = (0..n).collect();
    by_top.sort_by(|&a, &b| {
        let ra = bounds.get(a).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        let rb = bounds.get(b).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        ra.y.total_cmp(&rb.y).then_with(|| ra.x.total_cmp(&rb.x)).then_with(|| a.cmp(&b))
    });

    let mut bands: Vec<Vec<usize>> = Vec::new();
    let mut band_top = 0.0_f64;
    let mut band_bottom = 0.0_f64;
    for idx in by_top {
        let r = bounds.get(idx).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        if bands.is_empty() {
            band_top = r.y;
            band_bottom = r.bottom();
            bands.push(vec![idx]);
        } else if (r.y - band_top).abs() <= ROW_BAND_TOL_PT || r.y < band_bottom - 1e-6 {
            if let Some(last) = bands.last_mut() {
                last.push(idx);
            }
            band_bottom = band_bottom.max(r.bottom());
        } else {
            band_top = r.y;
            band_bottom = r.bottom();
            bands.push(vec![idx]);
        }
    }

    let mut row_indices = vec![0usize; n];
    let mut reading_order = Vec::with_capacity(n);
    for (row_idx, mut band) in bands.into_iter().enumerate() {
        band.sort_by(|&a, &b| {
            let ra = bounds.get(a).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
            let rb = bounds.get(b).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
            ra.x.total_cmp(&rb.x).then_with(|| ra.y.total_cmp(&rb.y)).then_with(|| a.cmp(&b))
        });
        for idx in band {
            if let Some(slot) = row_indices.get_mut(idx) {
                *slot = row_idx;
            }
            reading_order.push(idx);
        }
    }

    if is_legacy {
        return ((0..n).collect(), row_indices);
    }
    (reading_order, row_indices)
}

/// Group panels into left-to-right column bands by `bounds.x` within [`COL_BAND_TOL_PT`].
pub(super) fn compute_column_bands(bounds: &[RectPt]) -> Vec<usize> {
    let n = bounds.len();
    if n == 0 {
        return Vec::new();
    }
    let mut by_left: Vec<usize> = (0..n).collect();
    by_left.sort_by(|&a, &b| {
        let ra = bounds.get(a).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        let rb = bounds.get(b).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        ra.x.total_cmp(&rb.x).then_with(|| a.cmp(&b))
    });

    let mut col_indices = vec![0usize; n];
    let mut col_idx = 0usize;
    let mut anchor_x: Option<f64> = None;
    for idx in by_left {
        let x = bounds.get(idx).map_or(0.0, |r| r.x);
        match anchor_x {
            None => {
                anchor_x = Some(x);
            }
            Some(ax) if (x - ax).abs() <= COL_BAND_TOL_PT => {}
            Some(_) => {
                col_idx += 1;
                anchor_x = Some(x);
            }
        }
        if let Some(slot) = col_indices.get_mut(idx) {
            *slot = col_idx;
        }
    }
    col_indices
}

/// Series label with its template hooks expanded against the graph's own info sheet (`F6.4`, `CB-2019`).
fn resolve_series_vocab_label(doc: &ProjectDocument, gs: &GraphSheet, series: &SeriesSpec) -> Option<String> {
    let label = resolve_series_trimmed_label(doc, series)?;
    let expanded = crate::scales::resolve_template_hooks(&label, doc, Some(&gs.spec.primary_source_sheet_id));
    let trimmed = expanded.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Resolve a series's trimmed, case-sensitive label (`legend_label` if set, else dataset column title; `F6.4`).
fn resolve_series_trimmed_label(doc: &ProjectDocument, series: &SeriesSpec) -> Option<String> {
    if let Some(custom) = series.legend_label.as_deref() {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    let ds = crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id)?;
    let raw_title = match &ds.archetype {
        TableArchetype::Xy(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::Column(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::Grouped(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::Contingency(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::Survival(t) => t.cohorts.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::MultipleVariables(t) => t.variables.get(series.data_set_index).map(|v| v.title.as_str()),
        TableArchetype::Nested(t) => t.groups.get(series.data_set_index).map(|g| g.title.as_str()),
    }?;
    let trimmed = raw_title.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Look of each series across a page, keyed by label and by how many earlier series of the same
/// graph carry that label: two series called "Control" in one graph stay two different looks.
pub(super) type VisualVocabulary = HashMap<(String, usize), (Rgba8, MarkerShape)>;

/// [`VisualVocabulary`] key of each series in `gs`; `None` for a series without a label.
fn series_vocab_keys(doc: &ProjectDocument, gs: &GraphSheet) -> Vec<Option<(String, usize)>> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    gs.spec
        .series
        .iter()
        .map(|series| {
            let label = resolve_series_vocab_label(doc, gs, series)?;
            let count = seen.entry(label.clone()).or_insert(0);
            let key = (label, *count);
            *count += 1;
            Some(key)
        })
        .collect()
}

/// Build the layout-level `label -> (colour, marker)` visual vocabulary in panel reading order (`F6.4`).
pub(super) fn build_layout_visual_vocabulary(doc: &ProjectDocument, metas: &[LiveGraphMeta<'_>], reading_order: &[usize]) -> VisualVocabulary {
    let mut vocab = VisualVocabulary::new();
    let palette = reading_order
        .iter()
        .filter_map(|&idx| metas.get(idx).and_then(|m| doc.graph_sheet(m.graph_sheet_id)).map(|g| g.spec.palette))
        .next()
        .unwrap_or_else(PaletteId::default);
    let mut next_slot = 0usize;
    for &idx in reading_order {
        let Some(meta) = metas.get(idx) else { continue };
        let Some(gs) = doc.graph_sheet(meta.graph_sheet_id) else { continue };
        for key in series_vocab_keys(doc, gs).into_iter().flatten() {
            if let std::collections::hash_map::Entry::Vacant(e) = vocab.entry(key) {
                e.insert((palette.color_at(next_slot), default_marker_shape(next_slot)));
                next_slot = next_slot.saturating_add(1);
            }
        }
    }
    vocab
}

/// Apply layout-level `label -> (colour, marker)` bindings onto a cloned `GraphSheet` without
/// mutating `doc`, preserving any explicit per-series colour or marker overrides (`F6.4`, `F2.7`).
pub(super) fn apply_layout_visual_vocabulary(gs: &GraphSheet, doc: &ProjectDocument, vocab: &VisualVocabulary) -> GraphSheet {
    let mut effective = gs.clone();
    let graph_palette = effective.spec.palette;
    for ((s_idx, series), key) in effective.spec.series.iter_mut().enumerate().zip(series_vocab_keys(doc, gs)) {
        let Some(&(vocab_color, vocab_shape)) = key.and_then(|k| vocab.get(&k)) else { continue };
        let is_default_color = series
            .palette_slot
            .is_some_and(|slot| (slot == s_idx || slot == series.data_set_index) && series.gdo.matches_palette_swatch(graph_palette.color_at(slot)))
            || (series.palette_slot.is_none()
                && (series.gdo.matches_palette_swatch(graph_palette.color_at(s_idx))
                    || series.gdo.matches_palette_swatch(graph_palette.color_at(series.data_set_index))));
        if is_default_color {
            series.gdo.recolor(vocab_color);
        }
        let is_default_marker = !series.style_overrides.marker_shape
            && series
                .gdo
                .marker_style()
                .is_none_or(|m| m.shape == default_marker_shape(s_idx) || m.shape == default_marker_shape(series.data_set_index));
        if is_default_marker {
            series.gdo.set_marker_shape(vocab_shape);
        }
    }
    effective
}

/// Compute per-panel axis label suppression flags for linked layout grids (`F6.6`).
pub(super) fn compute_grid_label_suppressions(
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    metas: &[LiveGraphMeta<'_>],
    row_indices: &[usize],
    col_indices: &[usize],
    is_legacy: bool,
) -> Vec<AxisLabelSuppression> {
    let n = metas.len();
    let mut out = vec![AxisLabelSuppression::default(); n];
    if is_legacy || !layout.spec.share_linked_grid_labels || n < 2 {
        return out;
    }
    for i in 0..n {
        let Some(meta_i) = metas.get(i) else { continue };
        if layout.spec.panel_keeps_own_axis_labels(meta_i.item_id) {
            continue;
        }
        let row_i = row_indices.get(i).copied().unwrap_or(0);
        let col_i = col_indices.get(i).copied().unwrap_or(0);
        let mut sup = AxisLabelSuppression::default();
        for j in 0..n {
            if i == j {
                continue;
            }
            let Some(meta_j) = metas.get(j) else { continue };
            let row_j = row_indices.get(j).copied().unwrap_or(0);
            let col_j = col_indices.get(j).copied().unwrap_or(0);
            // Linked Y axis with a panel to the left in the same row -> drop inner Y title & tick labels.
            if row_j == row_i && col_j < col_i && doc.graphs_share_axis_link(meta_j.graph_sheet_id, meta_i.graph_sheet_id, AxisSlot::Y) {
                sup.suppress_y_title = true;
                sup.suppress_y_tick_labels = true;
            }
            // Linked X axis with a panel below in the same column -> drop inner X title & tick labels.
            if col_j == col_i && row_j > row_i && doc.graphs_share_axis_link(meta_j.graph_sheet_id, meta_i.graph_sheet_id, AxisSlot::X) {
                sup.suppress_x_title = true;
                sup.suppress_x_tick_labels = true;
            }
        }
        if let Some(slot) = out.get_mut(i) {
            *slot = sup;
        }
    }
    out
}
