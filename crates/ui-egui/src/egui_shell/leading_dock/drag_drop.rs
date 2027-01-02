//! Navigator drag-and-drop reordering, drop target painting, and multi-select row interaction.

use std::collections::BTreeSet;

use curvebook_doc::{ProjectDocument, SheetId, SheetSection};
use egui::{CornerRadius, Id, Rect, Response, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{PendingUiIntents, Tokens, UiIntent, doc_sheet_title};
use crate::tr;
use crate::workspace_nav::{ActiveWorkspacePane, NavigatorEntry};

use super::LeadingDockEguiState;
use super::state::{
    DragDropOutcome, DropCommitAction, DropEdge, NavFrameSignals, NavigatorContextMenuState, NavigatorTreeNode, begin_inline_rename,
    focus_nav_tree_item,
};

pub(super) fn ordered_selected_subset(visible_ids: &[SheetId], selected_set: &BTreeSet<SheetId>) -> Vec<SheetId> {
    let mut out: Vec<SheetId> = visible_ids.iter().filter(|id| selected_set.contains(*id)).cloned().collect();
    for id in selected_set {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

pub(super) fn read_click_modifiers(ui: &egui::Ui) -> (bool, bool) {
    ui.ctx().input(|i| {
        let mut m = i.modifiers;
        for ev in &i.events {
            if let egui::Event::PointerButton { modifiers, .. } = ev {
                m.shift |= modifiers.shift;
                m.command |= modifiers.command;
                m.ctrl |= modifiers.ctrl;
                m.mac_cmd |= modifiers.mac_cmd;
            }
        }
        (m.shift, m.command || m.ctrl || m.mac_cmd)
    })
}

pub(super) struct NavRowDragPaintCtx<'a> {
    pub(super) doc: &'a ProjectDocument,
    pub(super) entry: &'a NavigatorEntry,
    pub(super) section_index: usize,
    pub(super) tokens: &'a Tokens,
}

pub(super) fn paint_navigator_row_drag_drop(
    ui: &egui::Ui,
    rect: Rect,
    ctx: NavRowDragPaintCtx<'_>,
    state: &LeadingDockEguiState,
    signals: &mut NavFrameSignals,
) {
    let NavRowDragPaintCtx { doc, entry, section_index, tokens } = ctx;
    let pointer_pos = ui.ctx().input(|i| i.pointer.latest_pos().or_else(|| i.pointer.hover_pos()));
    let Some(pos) = pointer_pos else {
        return;
    };
    if !rect.contains(pos) || state.dragging_sheet_id.is_none() {
        return;
    }
    if ui.ctx().layer_id_at(pos).is_some_and(|top| top != ui.layer_id() && top.order > ui.layer_id().order) {
        return;
    }
    let pointed_edge = if pos.y < rect.center().y { DropEdge::Above } else { DropEdge::Below };
    match evaluate_drag_drop_outcome(doc, state.dragging_sheet_id.as_ref(), entry, section_index, pointed_edge) {
        DragDropOutcome::ReorderCandidate { target_index, edge, .. } => {
            let line_y = match edge {
                DropEdge::Above => rect.top() + 1.0,
                DropEdge::Below => rect.bottom() - 1.0,
            };
            ui.painter().hline(rect.x_range(), line_y, Stroke::new(2.0, tokens.accent));
            if ui.ctx().input(|i| i.pointer.any_released())
                && let Some(drag_id) = state.dragging_sheet_id.clone()
            {
                signals.drop_commit = Some(DropCommitAction::Reorder { sheet_id: drag_id, target_index });
            }
        }
        DragDropOutcome::RetargetCompatible => {
            ui.painter().rect_stroke(rect, CornerRadius::same(tokens.metrics.radius_md), Stroke::new(1.5, tokens.link_green), StrokeKind::Inside);
            if ui.ctx().input(|i| i.pointer.any_released())
                && let Some(drag_id) = state.dragging_sheet_id.clone()
            {
                signals.drop_commit = Some(DropCommitAction::Retarget { result_id: drag_id, target_data_id: entry.sheet_id.clone() });
            }
        }
        DragDropOutcome::RetargetIncompatible => {
            ui.painter().rect_stroke(rect, CornerRadius::same(tokens.metrics.radius_md), Stroke::new(1.5, tokens.link_red), StrokeKind::Inside);
        }
        DragDropOutcome::None => {}
    }
}

pub(super) struct NavRowInteractionCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) entry: &'a NavigatorEntry,
    pub(super) parent_node: Option<&'a NavigatorTreeNode>,
    pub(super) visible_ids: &'a [SheetId],
    pub(super) enabled: bool,
}

pub(super) fn handle_navigator_row_interaction(
    ui: &egui::Ui,
    resp: &Response,
    rect: Rect,
    ctx: NavRowInteractionCtx<'_>,
    state: &mut LeadingDockEguiState,
    intents: &mut PendingUiIntents,
) {
    let NavRowInteractionCtx { app, entry, parent_node, visible_ids, enabled } = ctx;
    if !enabled {
        return;
    }
    if resp.drag_started() {
        state.dragging_sheet_id = Some(entry.sheet_id.clone());
    }
    if resp.secondary_clicked() {
        let anchor = ui.ctx().input(|i| i.pointer.interact_pos()).unwrap_or(rect.center());
        let selected_ids = if state.selected_sheet_ids.contains(&entry.sheet_id) && state.selected_sheet_ids.len() > 1 {
            ordered_selected_subset(visible_ids, &state.selected_sheet_ids)
        } else {
            state.selected_sheet_ids.clear();
            state.selected_sheet_ids.insert(entry.sheet_id.clone());
            state.selection_anchor_sheet_id = Some(entry.sheet_id.clone());
            vec![entry.sheet_id.clone()]
        };
        state.context_menu = Some(NavigatorContextMenuState {
            sheet_id: entry.sheet_id.clone(),
            selected_ids,
            section: entry.section,
            is_frozen: entry.is_frozen,
            origin_source_label: entry.origin.as_ref().map(|o| o.source_label.clone()),
            anchor,
            from_linked_sheets: false,
        });
    }
    if resp.double_clicked() && !entry.is_frozen {
        begin_inline_rename(app.document(), state, entry.sheet_id.clone());
        return;
    }
    if !resp.clicked() || state.dragging_sheet_id.is_some() {
        return;
    }
    let (shift_held, cmd_held) = read_click_modifiers(ui);
    if shift_held {
        let anchor = state.selection_anchor_sheet_id.clone().or_else(|| app.document().active_sheet_id.clone());
        if let Some(anchor_id) = anchor
            && let (Some(a), Some(b)) = (visible_ids.iter().position(|id| id == &anchor_id), visible_ids.iter().position(|id| id == &entry.sheet_id))
        {
            state.selected_sheet_ids.clear();
            for id in &visible_ids[a.min(b)..=a.max(b)] {
                state.selected_sheet_ids.insert(id.clone());
            }
            state.selection_anchor_sheet_id = Some(anchor_id);
        } else {
            state.selected_sheet_ids.insert(entry.sheet_id.clone());
            state.selection_anchor_sheet_id = Some(entry.sheet_id.clone());
        }
    } else if cmd_held {
        if state.selected_sheet_ids.is_empty()
            && let Some(active) = app.document().active_sheet_id.as_ref()
        {
            state.selected_sheet_ids.insert(active.clone());
        }
        if !state.selected_sheet_ids.remove(&entry.sheet_id) {
            state.selected_sheet_ids.insert(entry.sheet_id.clone());
        }
        state.selection_anchor_sheet_id = Some(entry.sheet_id.clone());
    } else {
        state.selected_sheet_ids.clear();
        state.selected_sheet_ids.insert(entry.sheet_id.clone());
        state.selection_anchor_sheet_id = Some(entry.sheet_id.clone());
        state.last_synced_active_sheet_id = Some(entry.sheet_id.clone());
        state.focus_cursor = Some(NavigatorTreeNode::Sheet(entry.sheet_id.clone()));
        state.focus_cursor_parent = parent_node.cloned();
        state.keyboard_focus_sync_pending = false;
        focus_nav_tree_item(ui, resp, state);
        intents.push_engine("sheet.select", json!({ "sheet_id": entry.sheet_id.as_str(), "mode": "navigator" }));
        intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::Navigator });
    }
}

fn full_section_position(doc: &ProjectDocument, section: SheetSection, sheet_id: &SheetId) -> Option<usize> {
    match section {
        SheetSection::Data => doc.data_sheets.iter().position(|s| &s.id == sheet_id),
        SheetSection::Info => doc.info_sheets.iter().position(|s| &s.id == sheet_id),
        SheetSection::Analyses => doc.result_sheets.iter().position(|s| &s.id == sheet_id),
        SheetSection::Graphs => doc.graph_sheets.iter().position(|s| &s.id == sheet_id),
        SheetSection::Layouts => doc.layout_sheets.iter().position(|s| &s.id == sheet_id),
    }
}

pub(super) fn evaluate_drag_drop_outcome(
    doc: &ProjectDocument,
    drag_id: Option<&SheetId>,
    target_entry: &NavigatorEntry,
    _display_index: usize,
    pointed_edge: DropEdge,
) -> DragDropOutcome {
    let Some(drag_id) = drag_id else {
        return DragDropOutcome::None;
    };
    if drag_id == &target_entry.sheet_id {
        return DragDropOutcome::None;
    }
    let Some(drag_section) = doc.sheet_section(drag_id) else {
        return DragDropOutcome::None;
    };
    if drag_section == SheetSection::Analyses && target_entry.section == SheetSection::Data {
        if let (Some(res), Some(ds)) = (doc.result_sheet(drag_id), doc.data_sheet(&target_entry.sheet_id)) {
            if res.analysis.kind.is_compatible_with(ds.archetype.kind()) {
                return DragDropOutcome::RetargetCompatible;
            }
            return DragDropOutcome::RetargetIncompatible;
        }
        return DragDropOutcome::RetargetIncompatible;
    }
    if drag_section == target_entry.section {
        let Some(drag_full_idx) = full_section_position(doc, drag_section, drag_id) else {
            return DragDropOutcome::None;
        };
        // Delegate final-index calculation to `curvebook_ui_nav::full_section_reorder_index` (`CB-1890`)
        // so downward drags and filtered navigator views stay on one canonical contract.
        let Some(above_index) = curvebook_ui_nav::full_section_reorder_index(doc, drag_id, &target_entry.sheet_id) else {
            return DragDropOutcome::None;
        };
        // On a directly adjacent row one edge is where the sheet already sits, so the whole row
        // offers the other edge. `above_index` and `below_index` differ, so one always moves it.
        let below_index = above_index.saturating_add(1);
        let edge = if above_index == drag_full_idx {
            DropEdge::Below
        } else if below_index == drag_full_idx {
            DropEdge::Above
        } else {
            pointed_edge
        };
        let target_index = match edge {
            DropEdge::Above => above_index,
            DropEdge::Below => below_index,
        };
        return DragDropOutcome::ReorderCandidate { section: target_entry.section, target_index, edge };
    }
    DragDropOutcome::None
}

pub(super) fn finalize_drag_state(
    ui: &egui::Ui,
    app: &UiApp,
    enabled: bool,
    state: &mut LeadingDockEguiState,
    signals: &NavFrameSignals,
    intents: &mut PendingUiIntents,
) {
    if !enabled || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
        state.dragging_sheet_id = None;
        return;
    }
    if let Some(ref drag_id) = state.dragging_sheet_id
        && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
    {
        let title = doc_sheet_title(app.document(), drag_id).unwrap_or(drag_id.as_str());
        let drag_label = format!("{} {title}", tr(&app.locale, "nav.moving_prefix"));
        let badge_pos = pos + Vec2::new(12.0, 10.0);
        egui::Area::new(Id::unique("nav_drag_ghost")).order(egui::Order::Tooltip).fixed_pos(badge_pos).interactable(false).show(ui.ctx(), |ui| {
            ui.label(egui::RichText::new(drag_label).size(crate::egui_shell::LayoutMetrics::CANONICAL.font_ui_small_pt));
        });
    }

    if let Some(ref commit) = signals.drop_commit {
        match commit {
            DropCommitAction::Reorder { sheet_id, target_index } => {
                intents.push_engine("sheet.reorder", json!({ "sheet_id": sheet_id.as_str(), "index": target_index }));
            }
            DropCommitAction::Retarget { result_id, target_data_id } => {
                intents.push(UiIntent::OpenRetargetDialog { result_sheet_id: result_id.clone(), target_data_sheet_id: Some(target_data_id.clone()) });
            }
        }
    }

    if ui.ctx().input(|i| i.pointer.any_released()) {
        state.dragging_sheet_id = None;
    }
}
