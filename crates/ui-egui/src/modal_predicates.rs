//! Declarative modal conditional enablement & graying predicates (`R1`–`R10`, `docs/gui-workflows.md` §3.2).
//!
//! Pure predicates live in [`curvebook_ui_state::modal_predicates`] and are re-exported here
//! alongside the four [`crate::UiApp`] adapter functions.

use curvebook_doc::SheetId;

use crate::dialogs_canvas::ActiveDialog;

pub use curvebook_ui_state::modal_predicates::*;

/// Resolve `(source_sheet_id, data_set_index)` to the actual plotted series index on `graph`,
/// returning `None` when the column is not plotted on `graph` (`CB-1567`).
#[must_use]
pub(crate) fn resolve_graph_series_index_for_column(
    graph: &curvebook_doc::GraphSheet,
    source_sheet_id: &SheetId,
    data_set_index: usize,
) -> Option<usize> {
    graph.spec.series.iter().position(|s| s.source_sheet_id == *source_sheet_id && s.data_set_index == data_set_index).or_else(|| {
        (*source_sheet_id == graph.spec.primary_source_sheet_id && !graph.spec.series.iter().any(|s| s.source_sheet_id == *source_sheet_id))
            .then(|| graph.spec.series.iter().position(|s| s.data_set_index == data_set_index))
            .flatten()
    })
}

#[must_use]
pub(crate) fn resolve_format_points_targets_for_graph(app: &crate::UiApp, graph_sheet_id: &SheetId) -> Vec<(usize, usize, Option<usize>)> {
    let doc = app.document();
    let Some(graph) = doc.graph_sheet(graph_sheet_id) else {
        return Vec::new();
    };
    let source_id = &graph.spec.primary_source_sheet_id;
    let mut brushed: Vec<(usize, usize, Option<usize>)> = app
        .brushed_points
        .iter()
        .filter_map(|pt| {
            let series_idx = resolve_graph_series_index_for_column(graph, &pt.sheet_id, pt.col)?;
            let subcols = doc.data_sheet(&pt.sheet_id).map_or(1, |d| crate::grid_view::data_set_subcolumn_count(&d.archetype, pt.col));
            Some((series_idx, pt.row, (subcols > 1).then_some(pt.subcol)))
        })
        .collect();
    if !brushed.is_empty() {
        brushed.sort_unstable();
        brushed.dedup();
        return brushed;
    }
    let Some(ds) = doc.data_sheet(source_id) else {
        return Vec::new();
    };
    if !app.grid.selection_belongs_to(&ds.id) {
        return Vec::new();
    }
    let coords = app.grid.all_selected_coords(ds);
    if !coords.is_empty() {
        let mut out = Vec::new();
        for c in coords {
            let Some(series_idx) = resolve_graph_series_index_for_column(graph, &ds.id, c.col) else {
                continue;
            };
            let subcols = crate::grid_view::data_set_subcolumn_count(&ds.archetype, c.col);
            let target = (series_idx, c.row, (subcols > 1).then_some(c.subcol));
            if !out.contains(&target) {
                out.push(target);
            }
        }
        return out;
    }
    if !app.grid.selected_rows.is_empty() {
        let Some(first_series_idx) =
            graph.spec.series.iter().position(|s| s.source_sheet_id == ds.id).or_else(|| (!graph.spec.series.is_empty()).then_some(0))
        else {
            return Vec::new();
        };
        let row_count = ds.archetype.row_count();
        let mut out = Vec::new();
        for &row in &app.grid.selected_rows {
            if row < row_count {
                let target = (first_series_idx, row, None);
                if !out.contains(&target) {
                    out.push(target);
                }
            }
        }
        return out;
    }
    Vec::new()
}

#[must_use]
pub(crate) fn resolve_format_points_fallback_targets(app: &crate::UiApp) -> Vec<(usize, usize, Option<usize>)> {
    let ActiveDialog::FormatSelectedPoints { graph_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return Vec::new();
    };
    resolve_format_points_targets_for_graph(app, graph_sheet_id)
}

pub(crate) fn sync_format_points_fallback_targets(app: &mut crate::UiApp) {
    if let ActiveDialog::FormatSelectedPoints { graph_sheet_id } = &app.canvas_dialogs.active_dialog
        && app.canvas_dialogs.format_points.selected_points.is_empty()
    {
        let targets = resolve_format_points_fallback_targets(app);
        if !targets.is_empty() {
            let gid = graph_sheet_id.clone();
            let gs_opt = app.document().graph_sheet(&gid).cloned();
            app.canvas_dialogs.format_points.set_selected_targets(targets);
            if let Some(gs) = gs_opt.as_ref() {
                app.canvas_dialogs.format_points.seed_from_graph_preserving_edits(gs);
            }
        }
    }
}

/// Evaluate dialog footer buttons (`ok`, `apply`, `cancel`, `back`, `next`, `create`, `preview`)
/// with live [`crate::UiApp`] context (including brushed/grid fallback targets for
/// `FormatSelectedPoints`).
#[must_use]
pub fn evaluate_dialog_button_for_app(app: &crate::UiApp, action: &str) -> Option<ControlEnablement> {
    let norm = action.trim().to_ascii_lowercase();
    if let ActiveDialog::FormatSelectedPoints { graph_sheet_id } = &app.canvas_dialogs.active_dialog
        && matches!(norm.as_str(), "ok" | "cancel")
    {
        let fallback = resolve_format_points_fallback_targets(app);
        let has_fallback = !fallback.is_empty();
        if norm == "ok"
            && app.canvas_dialogs.format_points.selected_points.is_empty()
            && has_fallback
            && let Some(gs) = app.document().graph_sheet(graph_sheet_id)
        {
            let mut preview = app.canvas_dialogs.format_points.clone();
            preview.set_selected_targets(fallback);
            preview.seed_from_graph_preserving_edits(gs);
            if preview.had_existing_overrides {
                return Some(ControlEnablement::enabled());
            }
        }
        return Some(evaluate_format_points_button_with_fallback(&app.canvas_dialogs, app.document(), graph_sheet_id, &norm, has_fallback));
    }
    evaluate_dialog_button(&app.canvas_dialogs, app.document(), action)
}

#[cfg(test)]
mod tests {
    use super::{resolve_format_points_targets_for_graph, resolve_graph_series_index_for_column};
    use crate::UiApp;
    use curvebook_doc::{CellCoord, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, ProjectDocument, SheetId, TableArchetype};
    use curvebook_engine::Session;

    #[test]
    fn cb_1567_unplotted_column_is_not_clamped_to_another_series() {
        let mut doc = ProjectDocument::new("Point Style").unwrap();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
        let ds = DataSheet::new("data-1", "Data 1", TableArchetype::Column(col)).unwrap();
        let mut gs = GraphSheet::new_uninitialized_for_data("graph-1", &ds).unwrap();
        gs.initialized = true;
        // Plot only columns 0 and 2 (skipping column 1).
        gs.spec.series.retain(|s| s.data_set_index != 1);
        assert_eq!(gs.spec.series.len(), 2);
        doc.add_data_sheet(ds).unwrap();
        doc.add_graph_sheet(gs).unwrap();
        doc.active_sheet_id = Some(SheetId::new("data-1"));

        let mut app = UiApp::from_session(Session::from_document(doc));
        let graph_id = SheetId::new("graph-1");
        let data_id = SheetId::new("data-1");

        // Column 0 -> series 0, Column 1 -> None (unplotted), Column 2 -> series 1.
        let gs_ref = app.document().graph_sheet(&graph_id).unwrap();
        assert_eq!(resolve_graph_series_index_for_column(gs_ref, &data_id, 0), Some(0));
        assert_eq!(resolve_graph_series_index_for_column(gs_ref, &data_id, 1), None);
        assert_eq!(resolve_graph_series_index_for_column(gs_ref, &data_id, 2), Some(1));

        // Selecting a cell in unplotted column 1 produces no format-point targets (never clamps to series 1).
        app.grid.select_single_for_sheet(&data_id, CellCoord::new(0, 1, 0).into());
        assert!(resolve_format_points_targets_for_graph(&app, &graph_id).is_empty());

        // Selecting a cell in plotted column 2 resolves to series index 1.
        app.grid.select_single_for_sheet(&data_id, CellCoord::new(2, 2, 0).into());
        assert_eq!(resolve_format_points_targets_for_graph(&app, &graph_id), vec![(1, 2, None)]);

        // Brushed points on an unplotted column of `data-1` OR on an unrelated data sheet must
        // never resolve onto `graph-1`'s plotted series (`CB-1567`).
        let other_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
        let other_ds = DataSheet::new("data-other", "Other Data", TableArchetype::Column(other_col)).unwrap();
        let other_id = other_ds.id.clone();
        let mut doc_with_other = app.document().clone();
        doc_with_other.add_data_sheet(other_ds).unwrap();
        let mut app = UiApp::from_session(Session::from_document(doc_with_other));
        let gs_ref = app.document().graph_sheet(&graph_id).unwrap();
        assert_eq!(resolve_graph_series_index_for_column(gs_ref, &other_id, 0), None);
        app.brushed_points = vec![
            crate::SourceCellId { sheet_id: data_id.clone(), row: 0, col: 1, subcol: 0 },
            crate::SourceCellId { sheet_id: other_id, row: 0, col: 0, subcol: 0 },
        ];
        assert!(resolve_format_points_targets_for_graph(&app, &graph_id).is_empty());

        app.brushed_points.push(crate::SourceCellId { sheet_id: data_id, row: 2, col: 2, subcol: 0 });
        assert_eq!(resolve_format_points_targets_for_graph(&app, &graph_id), vec![(1, 2, None)]);
    }
}
