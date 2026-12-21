//! Right-click context menus for graph sheets and layout sheets.

use curvebook_doc::{GraphAnnotation, GraphSheet, LayoutItem, LayoutSheet};
use egui::Id;
use serde_json::json;

use crate::egui_shell::ui_kit::{ActionMenuEntry, ActionMenuItem, ActionMenuSpec, action_menu_popup};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, UiIntent};
use crate::i18n::tr;

use super::CanvasViewEguiState;
use super::embedded_objects::commit_graph_remove_annotation;
use super::state::CanvasOverlayCtx;

#[derive(Clone, Copy)]
enum GraphCtxAction {
    CopyImage,
    CopyGraphStyle,
    PasteGraphStyle,
    PasteTable,
    PasteImage,
    InsertImage,
    FormatTable(usize),
    FormatImage(usize),
    RemoveAnnotation(usize),
    ToggleGrid,
}

pub(super) fn render_graph_context_menu(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    gs: &GraphSheet,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !ov.enabled {
        state.graph_context_menu = None;
        return;
    }
    let Some((ref menu_sheet, opt_ann_idx, anchor, scene_anchor)) = state.graph_context_menu.clone() else {
        return;
    };
    if menu_sheet != &gs.id {
        state.graph_context_menu = None;
        return;
    }
    let target_is_table =
        opt_ann_idx.and_then(|i| gs.spec.annotations.get(i)).is_some_and(|a| matches!(a, GraphAnnotation::EmbeddedResultTable { .. }));
    let target_is_image = opt_ann_idx.and_then(|i| gs.spec.annotations.get(i)).is_some_and(|a| matches!(a, GraphAnnotation::EmbeddedImage { .. }));
    let locale = ov.tokens.locale;
    let paste_disabled = match ov.app.interaction.last_copied_result_table.as_ref() {
        Some(copied) if copied.has_unselected_cells => Some(tr(locale, "r13.canvas.paste_table_contiguous")),
        Some(_) => None,
        None => Some("Copy a result table selection first"),
    };

    let has_copied_style = ov.app.copied_graph_style.is_some();
    let mut entries = vec![
        ActionMenuEntry::Item(ActionMenuItem::menu_item("canvas.graph_ctx.copy_image", tr(locale, "menu.edit.copy")).command_id(Some("edit.copy"))),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.copy_style", tr(locale, "cmd.edit.copyGraphStyle")).command_id(Some("edit.copyGraphStyle")),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.paste_style", tr(locale, "cmd.edit.pasteGraphStyle"))
                .command_id(Some("edit.pasteGraphStyle"))
                .enabled(has_copied_style)
                .disabled_reason((!has_copied_style).then_some("Copy a graph style first")),
        ),
        ActionMenuEntry::Separator,
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.paste_table", tr(locale, "r13.canvas.paste_table"))
                .command_id(Some("edit.pasteResultTable"))
                .enabled(paste_disabled.is_none())
                .disabled_reason(paste_disabled),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.paste_image", tr(locale, "r13.canvas.paste_image")).command_id(Some("edit.pasteImage")),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.insert_image", tr(locale, "r13.canvas.insert_image")).command_id(Some("graph.insertImage")),
        ),
    ];
    let mut actions = vec![
        Some(GraphCtxAction::CopyImage),
        Some(GraphCtxAction::CopyGraphStyle),
        Some(GraphCtxAction::PasteGraphStyle),
        None,
        Some(GraphCtxAction::PasteTable),
        Some(GraphCtxAction::PasteImage),
        Some(GraphCtxAction::InsertImage),
    ];

    if let Some(ann_idx) = opt_ann_idx
        && ann_idx < gs.spec.annotations.len()
    {
        if target_is_table {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item("canvas.graph_ctx.format_embedded_table", tr(locale, "r13.canvas.format_embedded_table"))
                    .command_id(Some("ui.embeddedTable.format.open")),
            ));
            actions.push(Some(GraphCtxAction::FormatTable(ann_idx)));
        }
        if target_is_image {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item("canvas.graph_ctx.format_image", tr(locale, "r13.canvas.format_image"))
                    .command_id(Some("ui.image.format.open")),
            ));
            actions.push(Some(GraphCtxAction::FormatImage(ann_idx)));
        }
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.graph_ctx.remove_annotation", tr(locale, "studio.tip.remove_annotation"))
                .command_id(Some("graph.setSpec")),
        ));
        actions.push(Some(GraphCtxAction::RemoveAnnotation(ann_idx)));
    }

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.graph_ctx.toggle_grid", tr(locale, "r13.canvas.grid_overlay"))
            .command_id(Some("ui.gridOverlay.toggle"))
            .icon(Some(crate::egui_shell::ui_kit::ActionMenuIcon::Check(ov.app.canvas_dialogs.grid_overlay_visible))),
    ));
    actions.push(Some(GraphCtxAction::ToggleGrid));

    let out = action_menu_popup(
        ui.ctx(),
        ov.tokens,
        Some(meta),
        ActionMenuSpec::context(
            Id::unique(("graph_ctx_menu", ov.is_secondary_split, gs.id.as_str())),
            "popup.canvas.graph_ctx",
            "Graph Actions",
            anchor,
        ),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(Some(action)) = actions.get(hit)
    {
        match *action {
            GraphCtxAction::CopyImage => intents.push(UiIntent::WorkspaceCopy { dpi: crate::FIGURE_CLIPBOARD_DPI }),
            GraphCtxAction::CopyGraphStyle => intents.push_ui("edit.copyGraphStyle", json!({ "sheet_id": gs.id.as_str() })),
            GraphCtxAction::PasteGraphStyle => intents.push_ui("edit.pasteGraphStyle", json!({ "sheet_id": gs.id.as_str() })),
            GraphCtxAction::PasteTable => ov.push_scene_paste_table(&gs.id, scene_anchor, intents),
            GraphCtxAction::PasteImage => {
                intents.push(UiIntent::PasteImageFromClipboard { target_sheet_id: gs.id.clone(), anchor_pt: Some(scene_anchor) });
            }
            GraphCtxAction::InsertImage => intents.push_engine("graph.insertImage", json!({ "sheet_id": gs.id.as_str() })),
            GraphCtxAction::FormatTable(ann_idx) => {
                intents.push_ui("ui.embeddedTable.format.open", json!({ "sheet_id": gs.id.as_str(), "annotation_index": ann_idx }));
            }
            GraphCtxAction::FormatImage(ann_idx) => {
                intents.push_ui("ui.image.format.open", json!({ "sheet_id": gs.id.as_str(), "annotation_index": ann_idx }));
            }
            GraphCtxAction::RemoveAnnotation(ann_idx) => {
                commit_graph_remove_annotation(gs, ann_idx, &ov.app.locale, state, intents);
            }
            GraphCtxAction::ToggleGrid => intents.push_ui("ui.gridOverlay.toggle", json!({})),
        }
        state.graph_context_menu = None;
    } else if out.dismissed {
        state.graph_context_menu = None;
    }
}

#[derive(Clone, Copy)]
enum LayoutCtxAction<'a> {
    Reorder(usize, &'a str),
    Distribute(&'a str),
    RemovePanel(usize),
    CopyImage,
    FormatTable(usize),
    FormatImage(usize),
    PasteImage,
    InsertImage,
    ToggleGrid,
    AddGraphPanel(usize),
}

pub(super) fn render_layout_context_menu_popup(
    ui: &mut egui::Ui,
    ov: &CanvasOverlayCtx<'_>,
    ls: &LayoutSheet,
    state: &mut CanvasViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !ov.enabled {
        state.layout_context_menu = None;
        return;
    }
    let Some((ref menu_sheet, opt_panel_idx, anchor)) = state.layout_context_menu.clone() else {
        return;
    };
    if menu_sheet != &ls.id || opt_panel_idx.is_some_and(|idx| idx >= ls.spec.items.len()) {
        state.layout_context_menu = None;
        return;
    }
    let locale = ov.tokens.locale;
    let sc_pt = ov.screen_to_scene(anchor);
    let item_opt = opt_panel_idx.and_then(|idx| ls.spec.items.get(idx));
    let graphs = &ov.app.document().graph_sheets;
    let add_panel_strings: Vec<(String, String)> =
        graphs.iter().enumerate().map(|(idx, gs)| (format!("canvas.layout_ctx.add_panel.{idx}"), format!("+ {}", gs.title))).collect();

    let mut entries = Vec::new();
    let mut actions: Vec<Option<LayoutCtxAction<'_>>> = Vec::new();

    if let Some(panel_idx) = opt_panel_idx {
        let item_count = ls.spec.items.len();
        let can_forward = item_count > 1 && panel_idx + 1 < item_count;
        let can_backward = item_count > 1 && panel_idx > 0;
        for (wid, lbl_key, action_str, can_move) in [
            ("canvas.layout_ctx.front", "cmd.ui.layout.bringToFront", "bring_to_front", can_forward),
            ("canvas.layout_ctx.forward", "cmd.ui.layout.bringForward", "bring_forward", can_forward),
            ("canvas.layout_ctx.backward", "cmd.ui.layout.sendBackward", "send_backward", can_backward),
            ("canvas.layout_ctx.back", "cmd.ui.layout.sendToBack", "send_to_back", can_backward),
        ] {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item(wid, tr(locale, lbl_key))
                    .command_id(Some("layout.reorderPanel"))
                    .value(Some(json!(action_str)))
                    .enabled(can_move)
                    .disabled_reason((!can_move).then_some(if item_count <= 1 {
                        "only one panel in layout"
                    } else if action_str.starts_with("bring") {
                        "panel is already at front"
                    } else {
                        "panel is already at back"
                    })),
            ));
            actions.push(can_move.then_some(LayoutCtxAction::Reorder(panel_idx, action_str)));
        }
        entries.push(ActionMenuEntry::Separator);
        actions.push(None);
    }

    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.copy_image", tr(locale, "menu.edit.copy")).command_id(Some("edit.copy")),
    ));
    actions.push(Some(LayoutCtxAction::CopyImage));
    let can_distribute = ls.spec.items.len() >= 3;
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.distribute_horizontal", tr(locale, "canvas.layout_ctx.distribute_horizontal"))
            .command_id(Some("layout.distribute"))
            .enabled(can_distribute)
            .disabled_reason((!can_distribute).then_some("Requires at least 3 panels")),
    ));
    actions.push(can_distribute.then_some(LayoutCtxAction::Distribute("horizontal")));
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.distribute_vertical", tr(locale, "canvas.layout_ctx.distribute_vertical"))
            .command_id(Some("layout.distribute"))
            .enabled(can_distribute)
            .disabled_reason((!can_distribute).then_some("Requires at least 3 panels")),
    ));
    actions.push(can_distribute.then_some(LayoutCtxAction::Distribute("vertical")));
    entries.push(ActionMenuEntry::Separator);
    actions.push(None);

    if let Some(panel_idx) = opt_panel_idx {
        if matches!(item_opt, Some(LayoutItem::LiveTable { .. })) {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item("canvas.layout_ctx.format_embedded_table", tr(locale, "r13.canvas.format_embedded_table"))
                    .command_id(Some("ui.embeddedTable.format.open")),
            ));
            actions.push(Some(LayoutCtxAction::FormatTable(panel_idx)));
        }
        if matches!(item_opt, Some(LayoutItem::EmbeddedImage { .. })) {
            entries.push(ActionMenuEntry::Item(
                ActionMenuItem::menu_item("canvas.layout_ctx.format_image", tr(locale, "r13.canvas.format_image"))
                    .command_id(Some("ui.image.format.open")),
            ));
            actions.push(Some(LayoutCtxAction::FormatImage(panel_idx)));
        }
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.layout_ctx.remove_panel", tr(locale, "inspector.info.remove_constant"))
                .command_id(Some("layout.removePanel")),
        ));
        actions.push(Some(LayoutCtxAction::RemovePanel(panel_idx)));
        entries.push(ActionMenuEntry::Separator);
        actions.push(None);
    }

    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.paste_image", tr(locale, "r13.canvas.paste_image")).command_id(Some("edit.pasteImage")),
    ));
    actions.push(Some(LayoutCtxAction::PasteImage));
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.insert_image", tr(locale, "r13.canvas.insert_image")).command_id(Some("layout.insertImage")),
    ));
    actions.push(Some(LayoutCtxAction::InsertImage));
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("canvas.layout_ctx.toggle_grid", tr(locale, "r13.canvas.grid_overlay"))
            .command_id(Some("ui.gridOverlay.toggle"))
            .icon(Some(crate::egui_shell::ui_kit::ActionMenuIcon::Check(ov.app.canvas_dialogs.grid_overlay_visible))),
    ));
    actions.push(Some(LayoutCtxAction::ToggleGrid));

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    entries.push(ActionMenuEntry::Header(tr(locale, "inspector.layout.add_graph_panel")));
    actions.push(None);

    if add_panel_strings.is_empty() {
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("canvas.layout_ctx.add_panel.empty", tr(locale, "inspector.layout.no_graph_sheets"))
                .command_id(Some("layout.addPanel"))
                .enabled(false)
                .disabled_reason(Some("Create a graph sheet first")),
        ));
        actions.push(None);
    } else {
        for (idx, (wid, lbl)) in add_panel_strings.iter().enumerate() {
            entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item(wid, lbl).command_id(Some("layout.addPanel"))));
            actions.push(Some(LayoutCtxAction::AddGraphPanel(idx)));
        }
    }

    let out = action_menu_popup(
        ui.ctx(),
        ov.tokens,
        Some(meta),
        ActionMenuSpec::context(
            Id::unique(("layout_panel_ctx_menu", ov.is_secondary_split, ls.id.as_str())),
            "popup.canvas.layout_ctx",
            "Layout Actions",
            anchor,
        ),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(Some(action)) = actions.get(hit)
    {
        match *action {
            LayoutCtxAction::Reorder(panel_idx, action_str) => {
                let item_count = ls.spec.items.len();
                let valid = if action_str.starts_with("bring") {
                    item_count > 1 && panel_idx + 1 < item_count
                } else {
                    item_count > 1 && panel_idx > 0 && panel_idx < item_count
                };
                if valid {
                    intents.push_engine("layout.reorderPanel", json!({ "sheet_id": ls.id.as_str(), "panel_index": panel_idx, "action": action_str }));
                    super::a11y_spatial::announce_layout_panel(
                        &mut state.live_announcements,
                        ov.app.document(),
                        &ov.app.locale,
                        ls,
                        panel_idx,
                        super::a11y_spatial::format_canvas_reordered,
                    );
                }
            }
            LayoutCtxAction::RemovePanel(panel_idx) => {
                if state.selected_panel_index == Some(panel_idx) {
                    state.selected_panel_index = None;
                } else if let Some(sel) = state.selected_panel_index
                    && sel > panel_idx
                {
                    state.selected_panel_index = Some(sel - 1);
                }
                if state.editing_textbox.as_ref().is_some_and(|e| e.sheet_id == ls.id && e.annotation_index == panel_idx) {
                    state.editing_textbox = None;
                }
                intents.push_engine("layout.removePanel", json!({ "sheet_id": ls.id.as_str(), "panel_index": panel_idx }));
                super::a11y_spatial::announce_layout_panel(
                    &mut state.live_announcements,
                    ov.app.document(),
                    &ov.app.locale,
                    ls,
                    panel_idx,
                    super::a11y_spatial::format_canvas_removed,
                );
            }
            LayoutCtxAction::CopyImage => intents.push(UiIntent::WorkspaceCopy { dpi: crate::FIGURE_CLIPBOARD_DPI }),
            LayoutCtxAction::Distribute(axis) => {
                intents.push_engine("layout.distribute", json!({ "sheet_id": ls.id.as_str(), "axis": axis, "mode": "even_span" }));
            }
            LayoutCtxAction::FormatTable(panel_idx) => {
                intents.push_ui("ui.embeddedTable.format.open", json!({ "sheet_id": ls.id.as_str(), "panel_index": panel_idx }));
            }
            LayoutCtxAction::FormatImage(panel_idx) => {
                intents.push_ui("ui.image.format.open", json!({ "sheet_id": ls.id.as_str(), "panel_index": panel_idx }));
            }
            LayoutCtxAction::PasteImage => {
                intents.push(UiIntent::PasteImageFromClipboard { target_sheet_id: ls.id.clone(), anchor_pt: Some([sc_pt.x, sc_pt.y]) });
            }
            LayoutCtxAction::InsertImage => intents.push_engine("layout.insertImage", json!({ "sheet_id": ls.id.as_str() })),
            LayoutCtxAction::ToggleGrid => intents.push_ui("ui.gridOverlay.toggle", json!({})),
            LayoutCtxAction::AddGraphPanel(idx) => {
                if let Some(gs) = graphs.get(idx) {
                    intents.push_engine("layout.addPanel", json!({ "sheet_id": ls.id.as_str(), "kind": "graph", "graph_sheet_id": gs.id.as_str() }));
                    state.live_announcements.push_polite("canvas", super::a11y_spatial::format_canvas_added(&ov.app.locale, &gs.title), None);
                }
            }
        }
        state.layout_context_menu = None;
    } else if out.dismissed {
        state.layout_context_menu = None;
    }
}
