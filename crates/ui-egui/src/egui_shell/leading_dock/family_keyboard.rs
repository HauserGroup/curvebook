//! Keyboard navigation, reveal-in-Navigator, inline rename return, and `Shift+F10` helpers for
//! the Linked sheets pane (`§7`).

use std::collections::BTreeSet;

use curvebook_doc::{ProjectDocument, SheetId};
use egui::{Key, Modifiers, Pos2, Response};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{PendingUiIntents, UiIntent};
use crate::workspace_nav::{ActiveWorkspacePane, FamilyPaneNode};

use super::family_pane::{FamilyGroupKind, emit_family_row_click};
use super::state::{
    FamilyFocusTarget, NavigatorContextMenuState, NavigatorKindChip, NavigatorTreeNode, begin_inline_rename, entry_matches_query, is_sheet_frozen,
};
use super::{LeadingDockContext, LeadingDockEguiState};

/// Build the ordered list of keyboard-focusable semantic targets inside the Linked sheets pane.
///
/// Scope controls appear ahead of rows only when interactive (`active_sheet_id != scoped_sheet_id`).
#[must_use]
pub(super) fn build_family_focus_targets(
    has_interactive_scope_controls: bool,
    groups: &[(FamilyGroupKind, Vec<&FamilyPaneNode>)],
) -> Vec<FamilyFocusTarget> {
    let row_count: usize = groups.iter().map(|(_, nodes)| nodes.len()).sum();
    let mut targets = Vec::with_capacity(row_count + if has_interactive_scope_controls { 2 } else { 0 });
    if has_interactive_scope_controls {
        targets.push(FamilyFocusTarget::ScopeTarget);
        targets.push(FamilyFocusTarget::UseCurrent);
    }
    for (_, nodes) in groups {
        for node in nodes {
            targets.push(FamilyFocusTarget::Row(node.sheet_id.clone()));
        }
    }
    targets
}

pub(super) fn lock_family_item_arrows(ui: &egui::Ui, id: egui::Id) {
    ui.ctx().memory_mut(|m| {
        m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() });
    });
}

pub(super) fn focus_family_item(ui: &egui::Ui, resp: &Response, state: &mut LeadingDockEguiState) {
    resp.request_focus();
    lock_family_item_arrows(ui, resp.id);
    state.last_focused_family_item_id = Some(resp.id);
    ui.ctx().request_repaint();
}

pub(super) fn sync_family_item_keyboard_focus(
    ui: &egui::Ui,
    resp: &Response,
    target: &FamilyFocusTarget,
    enabled: bool,
    state: &mut LeadingDockEguiState,
) {
    if enabled && state.family_keyboard_focus_sync_pending && state.family_focus_cursor.as_ref() == Some(target) {
        state.family_keyboard_focus_sync_pending = false;
        focus_family_item(ui, resp, state);
    } else if resp.has_focus() {
        if resp.gained_focus() && ui.ctx().input(|i| i.key_pressed(Key::Tab)) {
            state.family_focus_ring_visible = true;
        }
        lock_family_item_arrows(ui, resp.id);
        state.last_focused_family_item_id = Some(resp.id);
    }
}

/// Consume `Shift+F10` (without Ctrl/Alt/Cmd) when `enabled` is true.
#[must_use]
pub(super) fn consume_shift_f10(ui: &egui::Ui, enabled: bool) -> bool {
    if !enabled || !ui.is_enabled() {
        return false;
    }
    let has_shift_f10 = ui.ctx().input(|i| {
        i.events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::Key { key: Key::F10, pressed: true, modifiers, .. }
                    if modifiers.shift && !modifiers.ctrl && !modifiers.alt && !modifiers.command && !modifiers.mac_cmd
            )
        })
    });
    has_shift_f10 && crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::SHIFT, Key::F10)
}

fn consume_bare_key(ui: &egui::Ui, key: Key) -> bool {
    let exact_bare = ui.ctx().input(|i| {
        !i.modifiers.shift
            && i.events.iter().any(|ev| {
                matches!(
                    ev,
                    egui::Event::Key { key: ev_key, pressed: true, modifiers, .. }
                        if *ev_key == key && modifiers.matches_exact(Modifiers::NONE)
                )
            })
    });
    exact_bare && crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, key)
}

/// Open the Navigator context menu for a single Linked sheets row (with Linked sheets actions at top).
pub(super) fn open_family_context_menu(state: &mut LeadingDockEguiState, node: &FamilyPaneNode, anchor: Pos2) {
    state.context_menu = Some(NavigatorContextMenuState {
        sheet_id: node.sheet_id.clone(),
        selected_ids: vec![node.sheet_id.clone()],
        section: node.section,
        is_frozen: node.is_frozen,
        origin_source_label: node.origin.as_ref().map(|o| o.source_label.clone()),
        anchor,
        from_linked_sheets: true,
    });
}

/// Expand collapsed folder/nested ancestors, scroll Navigator to `sheet_id`, and focus Navigator
/// without altering `active_sheet_id` or `family_anchor_sheet_id` (`§7`).
pub(super) fn reveal_sheet_in_navigator(
    ui: &egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    sheet_id: SheetId,
    intents: &mut PendingUiIntents,
) {
    let doc = app.document();
    if let Some(section) = doc.sheet_section(&sheet_id) {
        if app.nav.is_section_collapsed(section) {
            intents.push(UiIntent::SetNavigatorSectionCollapsed { section, collapsed: false });
        }
        if !state.kind_chip.matches_section(section) {
            state.kind_chip = NavigatorKindChip::All;
        }
    }

    let mut parents_to_expand = BTreeSet::new();
    let mut cursor = sheet_id.clone();
    let max_hops = app.nav.all_entries.len();
    for _ in 0..max_hops {
        let Some(parent) = app.nav.all_entries.iter().find(|e| e.sheet_id == cursor).and_then(|e| e.parent_sheet_id.clone()) else {
            break;
        };
        if app.nav.is_nested_parent_collapsed(&parent) {
            parents_to_expand.insert(parent.clone());
        }
        if parent == cursor {
            break;
        }
        cursor = parent;
    }
    for up_id in doc.upstream_dependencies(&sheet_id) {
        if app.nav.is_nested_parent_collapsed(&up_id) {
            parents_to_expand.insert(up_id);
        }
    }
    if let Some(info) = doc.info_sheet(&sheet_id) {
        for data_id in &info.linked_data_sheets {
            if app.nav.is_nested_parent_collapsed(data_id) {
                parents_to_expand.insert(data_id.clone());
            }
        }
    }
    for parent_id in parents_to_expand {
        intents.push(UiIntent::SetNavigatorNestedParentCollapsed { sheet_id: parent_id, collapsed: false });
    }

    let query_lower = state.search_draft.trim().to_lowercase();
    if !query_lower.is_empty() && app.nav.all_entries.iter().find(|e| e.sheet_id == sheet_id).is_some_and(|e| !entry_matches_query(e, &query_lower)) {
        state.search_draft.clear();
        state.last_synced_query.clear();
        intents.push(UiIntent::SetNavigatorSearch { query: String::new() });
    }

    state.request_scroll_to_sheet(sheet_id.clone());
    state.focus_cursor = Some(NavigatorTreeNode::Sheet(sheet_id));
    state.focus_cursor_parent = None;
    state.keyboard_focus_sync_pending = true;
    intents.push(UiIntent::SetFocusPane { pane: ActiveWorkspacePane::Navigator });
    ui.ctx().request_repaint();
}

/// Reveal `sheet_id` in Navigator and start inline rename there (unless frozen), remembering to
/// return focus to `ActiveWorkspacePane::FamilyStrip` on commit or cancel (`I3.2`, `§7`).
pub(super) fn begin_family_inline_rename(
    ui: &egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    sheet_id: SheetId,
    intents: &mut PendingUiIntents,
) {
    if is_sheet_frozen(app.document(), &sheet_id) {
        return;
    }
    reveal_sheet_in_navigator(ui, app, state, sheet_id.clone(), intents);
    begin_inline_rename(app.document(), state, sheet_id.clone());
    state.rename_reveal_pending = true;
    state.rename_return_pane = Some(ActiveWorkspacePane::FamilyStrip);
    state.rename_return_family_target = Some(FamilyFocusTarget::Row(sheet_id));
}

fn default_family_focus_target(doc: &ProjectDocument, targets: &[FamilyFocusTarget]) -> Option<FamilyFocusTarget> {
    if let Some(active_id) = doc.active_sheet_id.as_ref() {
        let active_target = FamilyFocusTarget::Row(active_id.clone());
        if targets.contains(&active_target) {
            return Some(active_target);
        }
    }
    targets.iter().find(|t| matches!(t, FamilyFocusTarget::Row(_))).cloned().or_else(|| targets.first().cloned())
}

pub(super) struct FamilyKeyboardCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) dock: &'a LeadingDockContext<'a>,
    pub(super) scoped_id: Option<&'a SheetId>,
    pub(super) active_other: Option<&'a SheetId>,
    pub(super) targets: &'a [FamilyFocusTarget],
}

/// Handle `↑`/`↓` semantic cursor movement and bare `Enter`/`Space` activation when the Linked
/// sheets pane has focus (`ActiveWorkspacePane::FamilyStrip`).
pub(super) fn handle_family_keyboard(ui: &egui::Ui, ctx: FamilyKeyboardCtx<'_>, state: &mut LeadingDockEguiState, intents: &mut PendingUiIntents) {
    let FamilyKeyboardCtx { app, dock: ctx_in, scoped_id, active_other, targets } = ctx;
    let doc = app.document();

    // Keep the semantic cursor pointing at a valid target in `targets`.
    if state.family_focus_cursor.as_ref().is_none_or(|cur| !targets.contains(cur)) {
        state.family_focus_cursor = default_family_focus_target(doc, targets);
    }

    let family_item_has_egui_focus = state.last_focused_family_item_id.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
    let blocked_by_text_input = ui.ctx().egui_wants_keyboard_input() && !family_item_has_egui_focus;
    let can_handle = ctx_in.enabled
        && !blocked_by_text_input
        && state.context_menu.is_none()
        && state.renaming_sheet_id.is_none()
        && (ctx_in.family_focused || family_item_has_egui_focus);

    if can_handle && ctx_in.family_focused && !family_item_has_egui_focus && state.family_focus_cursor.is_some() {
        state.family_keyboard_focus_sync_pending = true;
    }

    if !can_handle || targets.is_empty() {
        return;
    }

    let down = consume_bare_key(ui, Key::ArrowDown);
    let up = consume_bare_key(ui, Key::ArrowUp);
    let home = consume_bare_key(ui, Key::Home);
    let end = consume_bare_key(ui, Key::End);
    if down || up || home || end {
        let cur_idx = state.family_focus_cursor.as_ref().and_then(|c| targets.iter().position(|t| t == c));
        let next_idx = if home {
            0
        } else if end {
            targets.len() - 1
        } else {
            match (cur_idx, down) {
                (Some(i), true) => (i + 1) % targets.len(),
                (Some(i), false) => {
                    if i == 0 {
                        targets.len() - 1
                    } else {
                        i - 1
                    }
                }
                (None, true) => 0,
                (None, false) => targets.len() - 1,
            }
        };
        if let Some(target) = targets.get(next_idx).cloned() {
            state.family_focus_cursor = Some(target.clone());
            state.family_keyboard_focus_sync_pending = true;
            state.family_focus_ring_visible = true;
            ui.ctx().request_repaint();
            if let FamilyFocusTarget::Row(id) = target {
                state.family_scroll_to_sheet = Some(id.clone());
                emit_family_row_click(doc, &id, intents);
            }
        }
        return;
    }

    // Bare `Enter` / `Space` only — `Shift+Enter` is intentionally unbound (§7).
    let activate = consume_bare_key(ui, Key::Enter) || consume_bare_key(ui, Key::Space);
    if activate && let Some(target) = state.family_focus_cursor.clone() {
        match target {
            FamilyFocusTarget::ScopeTarget => {
                if let Some(sid) = scoped_id
                    && active_other.is_some()
                {
                    intents.push_engine("sheet.select", json!({ "sheet_id": sid.as_str(), "mode": "family" }));
                }
            }
            FamilyFocusTarget::UseCurrent => {
                if let Some(aid) = active_other {
                    intents.push_engine("sheet.select", json!({ "sheet_id": aid.as_str(), "mode": "navigator" }));
                }
            }
            FamilyFocusTarget::Row(id) => {
                emit_family_row_click(doc, &id, intents);
            }
        }
    }
}
