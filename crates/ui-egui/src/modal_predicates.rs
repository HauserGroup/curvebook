//! Declarative modal conditional enablement & graying predicates (`R1`–`R10`, `docs/gui-workflows.md` §3.2).
//!
//! Pure predicates live in [`curvebook_ui_state::modal_predicates`] and are re-exported here
//! alongside the four [`crate::UiApp`] adapter functions.

use curvebook_doc::SheetId;

use crate::dialogs_canvas::ActiveDialog;

pub use curvebook_ui_state::modal_predicates::*;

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
        .filter(|pt| pt.sheet_id == *source_id)
        .map(|pt| {
            let subcols = doc.data_sheet(&pt.sheet_id).map_or(1, |d| crate::grid_view::data_set_subcolumn_count(&d.archetype, pt.col));
            (pt.col, pt.row, (subcols > 1).then_some(pt.subcol))
        })
        .collect();
    if !brushed.is_empty() {
        brushed.sort_unstable();
        brushed.dedup();
        return brushed;
    }
    doc.data_sheet(source_id).map_or_else(Vec::new, |ds| app.grid.selected_graph_point_targets(ds, graph.spec.series.len().max(1)))
}

#[must_use]
pub(crate) fn resolve_format_points_fallback_targets(app: &crate::UiApp) -> Vec<(usize, usize, Option<usize>)> {
    let ActiveDialog::FormatSelectedPoints { graph_sheet_id } = &app.canvas_dialogs.active_dialog else {
        return Vec::new();
    };
    resolve_format_points_targets_for_graph(app, graph_sheet_id)
}

pub(crate) fn sync_format_points_fallback_targets(app: &mut crate::UiApp) {
    if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::FormatSelectedPoints { .. })
        && app.canvas_dialogs.format_points.selected_points.is_empty()
    {
        let targets = resolve_format_points_fallback_targets(app);
        if !targets.is_empty() {
            app.canvas_dialogs.format_points.set_selected_targets(targets);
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
        let has_fallback = !resolve_format_points_fallback_targets(app).is_empty();
        return Some(evaluate_format_points_button_with_fallback(&app.canvas_dialogs, app.document(), graph_sheet_id, &norm, has_fallback));
    }
    evaluate_dialog_button(&app.canvas_dialogs, app.document(), action)
}
