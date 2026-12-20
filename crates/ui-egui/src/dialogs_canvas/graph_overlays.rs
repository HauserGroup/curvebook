//! `egui_shell`-coupled pairwise bracket helpers (`resolve_bracket_target_graphs`, `build_auto_add_brackets_intent`).

use std::collections::HashSet;

use curvebook_doc::{GraphSheet, PairwiseDisplayMode, ProjectDocument, ResultSheet, ResultStatus, SheetId};
use curvebook_ui_state::dialogs_canvas::{bracket_style_str, graph_supports_pairwise_result};
use serde_json::json;

use crate::egui_shell::UiIntent;
use crate::egui_shell::results_view::resolve_linked_graphs;

/// Resolve compatible target `GraphSheet`s for adding pairwise brackets from `rs` (`R10.51`).
///
/// Prioritizes graphs returned by [`resolve_linked_graphs`] first among compatible graphs.
#[must_use]
pub fn resolve_bracket_target_graphs(doc: &ProjectDocument, rs: &ResultSheet) -> Vec<SheetId> {
    if rs.pairwise_comparisons.is_empty() || matches!(rs.status, ResultStatus::Failed { .. }) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push_if_compat = |id: &SheetId| {
        if !seen.contains(id)
            && let Some(gs) = doc.graph_sheet(id)
            && graph_supports_pairwise_result(doc, gs, rs)
        {
            seen.insert(id.clone());
            out.push(id.clone());
        }
    };
    for linked_id in resolve_linked_graphs(doc, rs) {
        push_if_compat(&linked_id);
    }
    for gs in &doc.graph_sheets {
        push_if_compat(&gs.id);
    }
    out
}

/// Build the one-click bracket-addition [`UiIntent`] for `(gs, rs)` (`R10.51`).
///
/// Preserves existing bracket styling when `gs` already carries brackets for `rs.id`, and wraps
/// `CompactLetterDisplayOnly` promotion (`graph.setSpec`) + `graph.addComparisonBrackets` into one
/// [`UiIntent::EngineCommandGroup`] so a single Undo reverses both.
#[must_use]
pub fn build_auto_add_brackets_intent(gs: &GraphSheet, rs: &ResultSheet, significant_only: bool) -> UiIntent {
    let mut add_params = json!({
        "sheet_id": gs.id.as_str(),
        "result_sheet_id": rs.id.as_str(),
        "clear_existing": true,
        "significant_only": significant_only,
        "hide_if_non_significant": significant_only,
    });
    if let Some(prev) = gs.spec.comparisons.iter().find(|b| b.result_sheet_id == rs.id)
        && let Some(obj) = add_params.as_object_mut()
    {
        obj.insert(String::from("style"), json!(bracket_style_str(prev.style)));
        obj.insert(String::from("label_mode"), json!(prev.label_mode));
        obj.insert(String::from("stroke_width_pt"), json!(prev.stroke_width_pt));
        obj.insert(String::from("font_size_pt"), json!(prev.font_size_pt));
        obj.insert(String::from("bracket_step_pt"), json!(prev.bracket_step_pt));
    }

    if gs.spec.pairwise_display_mode == PairwiseDisplayMode::CompactLetterDisplayOnly {
        UiIntent::EngineCommandGroup {
            commands: vec![
                (
                    String::from("graph.setSpec"),
                    json!({
                        "sheet_id": gs.id.as_str(),
                        "spec": { "pairwise_display_mode": PairwiseDisplayMode::BracketsAndCompactLetterDisplay },
                    }),
                ),
                (String::from("graph.addComparisonBrackets"), add_params),
            ],
        }
    } else {
        UiIntent::EngineCommand { command_id: String::from("graph.addComparisonBrackets"), params: add_params }
    }
}
