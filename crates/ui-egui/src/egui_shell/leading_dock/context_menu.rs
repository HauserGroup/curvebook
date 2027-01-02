//! Navigator right-click context menu and sheet-deletion confirmation modal.

use curvebook_doc::{ProjectDocument, SHEET_COLOR_TAG_PRESETS, SheetId, SheetSection};
use curvebook_math::SafeClamp;
use egui::{Color32, Id, Key, Modifiers};
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::ui_kit::{ActionMenuEntry, ActionMenuItem, ActionMenuSpec, ActionMenuSwatch, action_menu_popup};
use crate::egui_shell::ui_kit::{ButtonRole, ButtonSpec, ModalFrameCtx, ModalShellSpec, button, secondary_button, show_modal_shell};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, doc_sheet_title};
use crate::inspect::ZLayer;
use crate::tr;

use super::LeadingDockEguiState;
use super::family_keyboard::{begin_family_inline_rename, reveal_sheet_in_navigator};
use super::state::{NavigatorContextMenuState, NavigatorDeleteConfirmState, begin_inline_rename, is_sheet_frozen, section_sheet_move_target};

#[derive(Clone, Copy)]
enum NavCtxAction {
    ShowLinksHere,
    RevealInNav,
    CompareSplit,
    Rename,
    MoveUp,
    MoveDown,
    Duplicate,
    DuplicateFamily,
    ToggleFreeze,
    ClearOrigin,
    ClearOriginSource,
    Analyze,
    NewGraph,
    NewInfo,
    ConvertArchetype,
    EditParams,
    Rerun,
    Retarget,
    ChangeGraphType,
    ExportFigure,
    ExportBatchPdf,
    ExportPptx,
    Print,
    Delete,
}

fn push_nav_section_ctx_entries<'a>(
    locale: &'a str,
    menu: &NavigatorContextMenuState,
    frozen_reason: Option<&'a str>,
    entries: &mut Vec<ActionMenuEntry<'a>>,
    actions: &mut Vec<Option<NavCtxAction>>,
) {
    let mut push = |item: ActionMenuItem<'a>, act: NavCtxAction| {
        entries.push(ActionMenuEntry::Item(item));
        actions.push(Some(act));
    };
    match menu.section {
        SheetSection::Data => {
            push(
                ActionMenuItem::menu_item("nav.ctx.analyze", tr(locale, "menu.analyze.analyze")).command_id(Some("ui.analyze.open")),
                NavCtxAction::Analyze,
            );
            push(
                ActionMenuItem::menu_item("nav.ctx.new_graph", tr(locale, "menu.insert.new_graph")).command_id(Some("graph.create")),
                NavCtxAction::NewGraph,
            );
            push(
                ActionMenuItem::menu_item("nav.ctx.convert_archetype", tr(locale, "cmd.ui.table.convertArchetype.open"))
                    .command_id(Some("ui.table.convertArchetype.open"))
                    .enabled(!menu.is_frozen)
                    .disabled_reason(frozen_reason),
                NavCtxAction::ConvertArchetype,
            );
        }
        SheetSection::Analyses => {
            push(
                ActionMenuItem::menu_item("nav.ctx.edit_params", tr(locale, "menu.analyze.change_params"))
                    .command_id(Some("ui.editParams.open"))
                    .enabled(!menu.is_frozen)
                    .disabled_reason(frozen_reason),
                NavCtxAction::EditParams,
            );
            push(
                ActionMenuItem::menu_item("nav.ctx.rerun", tr(locale, "cmd.analysis.run"))
                    .command_id(Some("analysis.run"))
                    .enabled(!menu.is_frozen)
                    .disabled_reason(frozen_reason),
                NavCtxAction::Rerun,
            );
            push(
                ActionMenuItem::menu_item("nav.ctx.retarget", tr(locale, "menu.analyze.change_data"))
                    .command_id(Some("analysis.retargetData"))
                    .enabled(!menu.is_frozen)
                    .disabled_reason(frozen_reason),
                NavCtxAction::Retarget,
            );
        }
        SheetSection::Graphs => {
            push(
                ActionMenuItem::menu_item("nav.ctx.change_graph_type", tr(locale, "menu.graph.change_type"))
                    .command_id(Some("ui.changeGraphType.open")),
                NavCtxAction::ChangeGraphType,
            );
            push(
                ActionMenuItem::menu_item("nav.ctx.export_figure", tr(locale, "cmd.ui.export.figure.open")).command_id(Some("ui.export.figure.open")),
                NavCtxAction::ExportFigure,
            );
            push(ActionMenuItem::menu_item("nav.ctx.print", tr(locale, "cmd.ui.print.open")).command_id(Some("ui.print.open")), NavCtxAction::Print);
        }
        SheetSection::Layouts => {
            push(
                ActionMenuItem::menu_item("nav.ctx.export_figure", tr(locale, "cmd.ui.export.figure.open")).command_id(Some("ui.export.figure.open")),
                NavCtxAction::ExportFigure,
            );
            push(ActionMenuItem::menu_item("nav.ctx.print", tr(locale, "cmd.ui.print.open")).command_id(Some("ui.print.open")), NavCtxAction::Print);
        }
        SheetSection::Info => {
            push(
                ActionMenuItem::menu_item("nav.ctx.new_info", tr(locale, "menu.insert.new_info_sheet")).command_id(Some("info.create")),
                NavCtxAction::NewInfo,
            );
        }
    }
}

fn sheet_kind_suffix(section: SheetSection, locale: &str) -> &'static str {
    match section {
        SheetSection::Data => tr(locale, "menu.section.data_table"),
        SheetSection::Info => tr(locale, "nav.info"),
        SheetSection::Analyses => tr(locale, "nav.result"),
        SheetSection::Graphs => tr(locale, "menu.section.graph"),
        SheetSection::Layouts => tr(locale, "menu.graph.layout"),
    }
}

pub(in crate::egui_shell) fn build_delete_confirm_state(
    doc: &ProjectDocument,
    targets: &[SheetId],
    mutation_seq: u64,
    locale: &str,
) -> Option<(curvebook_engine::cmd::sheet::SheetDeletePlan, NavigatorDeleteConfirmState)> {
    let plan = curvebook_engine::cmd::sheet::preview_sheet_delete_plan(doc, targets);
    let first_root = plan.roots.first()?.clone();
    let label_pairs = |ids: &[SheetId]| -> Vec<(SheetId, String)> {
        ids.iter()
            .map(|id| {
                let title = doc_sheet_title(doc, id).unwrap_or(id.as_str());
                let label = match doc.sheet_section(id) {
                    Some(section) => format!("{title} ({})", sheet_kind_suffix(section, locale)),
                    None => title.to_owned(),
                };
                (id.clone(), label)
            })
            .collect()
    };
    let dependents = label_pairs(&plan.deleted_dependents);
    let affected_surviving = label_pairs(&plan.affected_surviving);
    let titles: Vec<String> =
        targets.iter().filter(|id| doc_sheet_title(doc, id).is_some()).map(|id| doc_sheet_title(doc, id).unwrap_or(id.as_str()).to_owned()).collect();
    let title = if targets.len() <= 1 {
        doc_sheet_title(doc, &first_root).unwrap_or(first_root.as_str()).to_owned()
    } else {
        format!("{} {}", targets.len(), tr(locale, "nav.selected_suffix"))
    };
    let confirm = NavigatorDeleteConfirmState {
        sheet_id: first_root,
        sheet_ids: plan.roots.clone(),
        selected_targets: targets.to_vec(),
        title,
        titles,
        dependents,
        affected_surviving,
        mutation_seq,
    };
    Some((plan, confirm))
}

fn render_multi_sheet_context_menu(
    ui: &egui::Ui,
    app: &UiApp,
    target_ctx: (egui::Pos2, &[SheetId]),
    state: &mut LeadingDockEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let (anchor, targets) = target_ctx;
    let doc = app.document();
    let locale = app.locale.as_str();
    let count = targets.len();
    let dup_lbl = format!("{} ({count})", tr(locale, "cmd.sheet.duplicate"));
    let freezable_targets: Vec<SheetId> =
        targets.iter().filter(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some()).cloned().collect();
    let all_freezable_frozen = !freezable_targets.is_empty() && freezable_targets.iter().all(|id| is_sheet_frozen(doc, id));
    let freeze_cmd = if all_freezable_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
    let freeze_lbl = tr(locale, if all_freezable_frozen { "cmd.sheet.unfreeze" } else { "cmd.sheet.freeze" });
    let need_data_reason = freezable_targets.is_empty().then(|| tr(locale, "nav.disabled_need_data"));
    let renderable_ids: Vec<SheetId> = targets.iter().filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()).cloned().collect();
    let need_export_reason = renderable_ids.is_empty().then(|| tr(locale, "nav.disabled_need_graph_or_layout"));
    let any_frozen = targets.iter().any(|id| is_sheet_frozen(doc, id));
    let frozen_reason = any_frozen.then(|| tr(locale, "nav.frozen_badge"));
    let common_tag = {
        let first = doc.sheet_color_tag(&targets[0]).flatten();
        targets.iter().all(|id| doc.sheet_color_tag(id).flatten() == first).then_some(first)
    };
    let multi_swatches = build_highlight_swatches(common_tag);

    let mut entries: Vec<ActionMenuEntry<'_>> = Vec::new();
    let mut actions: Vec<Option<NavCtxAction>> = Vec::new();

    if targets.len() == 2 {
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.compare_split", tr(locale, "nav.ctx.compare_split")).command_id(Some("ui.split.toggle")),
        ));
        actions.push(Some(NavCtxAction::CompareSplit));
        entries.push(ActionMenuEntry::Separator);
        actions.push(None);
    }

    entries.push(ActionMenuEntry::Item(ActionMenuItem::menu_item("nav.ctx.duplicate", &dup_lbl).command_id(Some("sheet.duplicate"))));
    actions.push(Some(NavCtxAction::Duplicate));

    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("nav.ctx.freeze", freeze_lbl)
            .command_id(Some(freeze_cmd))
            .enabled(!freezable_targets.is_empty())
            .disabled_reason(need_data_reason),
    ));
    actions.push(Some(NavCtxAction::ToggleFreeze));

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    entries.push(ActionMenuEntry::Header(tr(locale, "cmd.sheet.setColorTag")));
    actions.push(None);
    entries.push(ActionMenuEntry::SwatchRow(&multi_swatches));
    actions.push(None);
    entries.push(ActionMenuEntry::Separator);
    actions.push(None);

    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("nav.ctx.export_batch", tr(locale, "btn.export"))
            .command_id(Some("ui.export.figure.open"))
            .enabled(!renderable_ids.is_empty())
            .disabled_reason(need_export_reason),
    ));
    actions.push(Some(if renderable_ids.len() >= 2 { NavCtxAction::ExportBatchPdf } else { NavCtxAction::ExportFigure }));

    if !renderable_ids.is_empty() {
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.export_pptx", tr(locale, "cmd.ui.export.pptx.open")).command_id(Some("ui.export.pptx.open")),
        ));
        actions.push(Some(NavCtxAction::ExportPptx));
    }

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("nav.ctx.delete", tr(locale, "cmd.sheet.delete"))
            .command_id(Some("sheet.delete"))
            .enabled(!any_frozen)
            .disabled_reason(frozen_reason),
    ));
    actions.push(Some(NavCtxAction::Delete));

    let out = action_menu_popup(
        ui.ctx(),
        tokens,
        Some(meta),
        ActionMenuSpec::context(Id::unique(("nav_sheet_ctx_menu", targets[0].as_str())), "popup.nav.ctx", "Sheet Actions", anchor),
        &entries,
    );
    if let Some((_, swatch_idx)) = out.clicked_swatch {
        let color_val = highlight_swatch_color_json(swatch_idx);
        let cmds: Vec<(String, Value)> =
            targets.iter().map(|id| (String::from("sheet.setColorTag"), json!({ "sheet_id": id.as_str(), "color": color_val }))).collect();
        if !cmds.is_empty() {
            intents.push(UiIntent::EngineCommandGroup { commands: cmds });
        }
        state.context_menu = None;
    } else if let Some(hit) = out.clicked_entry
        && let Some(Some(action)) = actions.get(hit)
    {
        match action {
            NavCtxAction::CompareSplit => {
                intents.push_ui(
                    "ui.split.toggle",
                    json!({ "enabled": true, "primary_sheet_id": targets[0].as_str(), "secondary_sheet_id": targets[1].as_str() }),
                );
            }
            NavCtxAction::Duplicate => {
                let cmds: Vec<(String, serde_json::Value)> =
                    targets.iter().map(|id| (String::from("sheet.duplicate"), json!({ "sheet_id": id.as_str() }))).collect();
                intents.push(UiIntent::EngineCommandGroup { commands: cmds });
            }
            NavCtxAction::ToggleFreeze => {
                let cmds: Vec<(String, serde_json::Value)> =
                    freezable_targets.iter().map(|id| (String::from(freeze_cmd), json!({ "sheet_id": id.as_str() }))).collect();
                if !cmds.is_empty() {
                    intents.push(UiIntent::EngineCommandGroup { commands: cmds });
                }
            }
            NavCtxAction::ExportFigure => {
                if let Some(first_id) = renderable_ids.first() {
                    intents.push_ui("ui.export.figure.open", json!({ "sheet_id": first_id.as_str() }));
                }
            }
            NavCtxAction::ExportBatchPdf => {
                if let Some(first_id) = renderable_ids.first() {
                    intents.push(UiIntent::SetGallerySelection { sheet_ids: renderable_ids.clone() });
                    intents.push(UiIntent::OpenExportFigure { sheet_id: first_id.clone(), target_selected: true });
                }
            }
            NavCtxAction::ExportPptx => {
                let ids: Vec<&str> = renderable_ids.iter().map(SheetId::as_str).collect();
                intents.push_ui("ui.export.pptx.open", json!({ "sheet_ids": ids }));
            }
            NavCtxAction::Delete => {
                if let Some((_, confirm)) = build_delete_confirm_state(doc, targets, app.mutation_seq(), locale) {
                    if !confirm.dependents.is_empty() || !confirm.affected_surviving.is_empty() {
                        state.delete_confirm = Some(confirm);
                        ui.ctx().request_repaint();
                    } else if confirm.selected_targets.len() == 1 {
                        intents.push(UiIntent::RequestDeleteSheet { sheet_id: confirm.sheet_id });
                    } else {
                        intents.push(UiIntent::RequestDeleteSheets { sheet_ids: confirm.selected_targets });
                    }
                }
            }
            _ => {}
        }
        state.context_menu = None;
    } else if out.dismissed {
        state.context_menu = None;
    }
}

pub(super) fn render_navigator_context_menu(
    ui: &egui::Ui,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some(menu) = state.context_menu.clone() else {
        return;
    };
    let doc = app.document();
    let locale = app.locale.as_str();
    let targets: Vec<SheetId> = if menu.selected_ids.len() > 1 {
        menu.selected_ids.iter().filter(|id| doc_sheet_title(doc, id).is_some()).cloned().collect()
    } else if doc_sheet_title(doc, &menu.sheet_id).is_some() {
        vec![menu.sheet_id.clone()]
    } else {
        Vec::new()
    };
    if targets.is_empty() {
        state.context_menu = None;
        return;
    }

    if targets.len() > 1 {
        render_multi_sheet_context_menu(ui, app, (menu.anchor, &targets), state, tokens, meta, intents);
        return;
    }

    if doc_sheet_title(doc, &menu.sheet_id).is_none() {
        state.context_menu = None;
        return;
    };

    let frozen_reason = menu.is_frozen.then(|| tr(locale, "nav.frozen_badge"));
    let sid = menu.sheet_id.as_str();
    let can_freeze = matches!(menu.section, SheetSection::Data | SheetSection::Analyses);
    let freeze_lbl = tr(locale, if menu.is_frozen { "cmd.sheet.unfreeze" } else { "cmd.sheet.freeze" });
    let freeze_cmd = if menu.is_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
    let active_tag = doc.sheet_color_tag(&menu.sheet_id).flatten();
    let single_swatches = build_highlight_swatches(Some(active_tag));
    let move_up_target = section_sheet_move_target(doc, &menu.sheet_id, false);
    let move_down_target = section_sheet_move_target(doc, &menu.sheet_id, true);

    let mut entries = Vec::new();
    let mut actions = Vec::new();

    if menu.from_linked_sheets {
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.show_links_here", tr(locale, "nav.family.show_links_here")).command_id(Some("sheet.select")),
        ));
        actions.push(Some(NavCtxAction::ShowLinksHere));
        entries
            .push(ActionMenuEntry::Item(ActionMenuItem::menu_item("nav.ctx.reveal_in_nav", tr(locale, "nav.family.reveal_in_nav")).command_id(None)));
        actions.push(Some(NavCtxAction::RevealInNav));
        entries.push(ActionMenuEntry::Separator);
        actions.push(None);

        let active_id = doc.active_sheet_id.as_ref().filter(|id| doc_sheet_title(doc, id).is_some());
        let is_open_sheet = active_id == Some(&menu.sheet_id);
        let can_compare = active_id.is_some() && !is_open_sheet;
        let compare_disabled_reason = if is_open_sheet {
            Some("This sheet is already open. Choose another sheet to compare.")
        } else if active_id.is_none() {
            Some("Open another sheet to compare in Split View.")
        } else {
            None
        };
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.compare_split", tr(locale, "nav.ctx.compare_split"))
                .command_id(Some("ui.split.toggle"))
                .enabled(can_compare)
                .disabled_reason(compare_disabled_reason),
        ));
        actions.push(Some(NavCtxAction::CompareSplit));
        entries.push(ActionMenuEntry::Separator);
        actions.push(None);
    }

    entries.extend([
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.rename", tr(locale, "cmd.sheet.rename"))
                .command_id(Some("sheet.rename"))
                .enabled(!menu.is_frozen)
                .disabled_reason(frozen_reason),
        ),
        ActionMenuEntry::Item(ActionMenuItem::menu_item("nav.ctx.duplicate", tr(locale, "cmd.sheet.duplicate")).command_id(Some("sheet.duplicate"))),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.duplicate_family", tr(locale, "cmd.sheet.duplicateFamily")).command_id(Some("sheet.duplicateFamily")),
        ),
        ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.freeze", freeze_lbl)
                .command_id(Some(freeze_cmd))
                .enabled(can_freeze)
                .disabled_reason((!can_freeze).then_some("Freezing is supported for data and result sheets.")),
        ),
    ]);
    actions.extend([
        Some(NavCtxAction::Rename),
        Some(NavCtxAction::Duplicate),
        Some(NavCtxAction::DuplicateFamily),
        Some(NavCtxAction::ToggleFreeze),
    ]);

    if !menu.from_linked_sheets {
        entries.extend([
            ActionMenuEntry::Separator,
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item("nav.ctx.move_up", tr(locale, "inspector.graph.series.move_up"))
                    .command_id(Some("sheet.reorder"))
                    .enabled(move_up_target.is_some())
                    .disabled_reason(move_up_target.is_none().then_some("Sheet is already first in this section")),
            ),
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item("nav.ctx.move_down", tr(locale, "inspector.graph.series.move_down"))
                    .command_id(Some("sheet.reorder"))
                    .enabled(move_down_target.is_some())
                    .disabled_reason(move_down_target.is_none().then_some("Sheet is already last in this section")),
            ),
        ]);
        actions.extend([None, Some(NavCtxAction::MoveUp), Some(NavCtxAction::MoveDown)]);
    }

    entries.extend([
        ActionMenuEntry::Separator,
        ActionMenuEntry::Header(tr(locale, "cmd.sheet.setColorTag")),
        ActionMenuEntry::SwatchRow(&single_swatches),
    ]);
    actions.extend([None, None, None]);

    if menu.origin_source_label.is_some() {
        entries.push(ActionMenuEntry::Separator);
        actions.push(None);
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.clear_origin", tr(locale, "cmd.sheet.clearOrigin")).command_id(Some("sheet.clearOrigin")),
        ));
        actions.push(Some(NavCtxAction::ClearOrigin));
        entries.push(ActionMenuEntry::Item(
            ActionMenuItem::menu_item("nav.ctx.clear_origin_source", tr(locale, "nav.clear_origin_source")).command_id(Some("sheet.clearOrigin")),
        ));
        actions.push(Some(NavCtxAction::ClearOriginSource));
    }

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    push_nav_section_ctx_entries(locale, &menu, frozen_reason, &mut entries, &mut actions);

    entries.push(ActionMenuEntry::Separator);
    actions.push(None);
    entries.push(ActionMenuEntry::Item(
        ActionMenuItem::menu_item("nav.ctx.delete", tr(locale, "cmd.sheet.delete"))
            .command_id(Some("sheet.delete"))
            .enabled(!menu.is_frozen)
            .disabled_reason(frozen_reason)
            .text_color((!menu.is_frozen).then_some(tokens.error)),
    ));
    actions.push(Some(NavCtxAction::Delete));

    let out = action_menu_popup(
        ui.ctx(),
        tokens,
        Some(meta),
        ActionMenuSpec::context(Id::unique(("nav_sheet_ctx_menu", sid)), "popup.nav.ctx", tr(locale, "nav.ctx.sheet_actions"), menu.anchor),
        &entries,
    );

    if let Some((_, swatch_idx)) = out.clicked_swatch {
        let color_val = highlight_swatch_color_json(swatch_idx);
        intents.push_engine("sheet.setColorTag", json!({ "sheet_id": sid, "color": color_val }));
        state.context_menu = None;
    } else if let Some(hit) = out.clicked_entry
        && let Some(Some(action)) = actions.get(hit)
    {
        match action {
            NavCtxAction::ShowLinksHere => intents.push_engine("sheet.select", json!({ "sheet_id": sid, "mode": "navigator" })),
            NavCtxAction::RevealInNav => reveal_sheet_in_navigator(ui, app, state, menu.sheet_id.clone(), intents),
            NavCtxAction::CompareSplit => {
                if let Some(open_id) = doc.active_sheet_id.as_ref().filter(|id| *id != &menu.sheet_id && doc_sheet_title(doc, id).is_some()) {
                    intents.push_ui("ui.split.toggle", json!({ "enabled": true, "primary_sheet_id": open_id.as_str(), "secondary_sheet_id": sid }));
                }
            }
            NavCtxAction::Rename => {
                if menu.from_linked_sheets {
                    begin_family_inline_rename(ui, app, state, menu.sheet_id.clone(), intents);
                } else {
                    begin_inline_rename(doc, state, menu.sheet_id.clone());
                }
            }
            NavCtxAction::MoveUp => {
                if let Some(index) = move_up_target {
                    intents.push_engine("sheet.reorder", json!({ "sheet_id": sid, "index": index }));
                }
            }
            NavCtxAction::MoveDown => {
                if let Some(index) = move_down_target {
                    intents.push_engine("sheet.reorder", json!({ "sheet_id": sid, "index": index }));
                }
            }
            NavCtxAction::Duplicate => intents.push_engine("sheet.duplicate", json!({ "sheet_id": sid })),
            NavCtxAction::DuplicateFamily => intents.push_engine("sheet.duplicateFamily", json!({ "sheet_id": sid })),
            NavCtxAction::ToggleFreeze => intents.push_engine(freeze_cmd, json!({ "sheet_id": sid })),
            NavCtxAction::ClearOrigin => intents.push_engine("sheet.clearOrigin", json!({ "sheet_id": sid })),
            NavCtxAction::ClearOriginSource => {
                intents.push_engine("sheet.clearOrigin", json!({ "sheet_id": sid, "all_from_same_source": true }));
            }
            NavCtxAction::Analyze => intents.push_ui("ui.analyze.open", json!({ "sheet_id": sid })),
            NavCtxAction::NewGraph => intents.push_engine("graph.create", json!({ "data_sheet_id": sid })),
            NavCtxAction::NewInfo => {
                intents.push_engine("info.create", crate::control_io::host_routing::default_info_create_params(doc));
            }
            NavCtxAction::ConvertArchetype => intents.push_ui("ui.table.convertArchetype.open", json!({ "sheet_id": sid })),
            NavCtxAction::EditParams => intents.push_ui("ui.editParams.open", json!({ "sheet_id": sid })),
            NavCtxAction::Rerun => intents.push_engine("analysis.run", json!({ "sheet_id": sid, "allow_failed": true })),
            NavCtxAction::Retarget => {
                intents.push(UiIntent::OpenRetargetDialog { result_sheet_id: menu.sheet_id.clone(), target_data_sheet_id: None });
            }
            NavCtxAction::ChangeGraphType => intents.push_ui("ui.changeGraphType.open", json!({ "sheet_id": sid })),
            NavCtxAction::ExportFigure => intents.push_ui("ui.export.figure.open", json!({ "sheet_id": sid })),
            NavCtxAction::Print => intents.push_ui("ui.print.open", json!({ "sheet_id": sid })),
            NavCtxAction::Delete => {
                if let Some((_, confirm)) = build_delete_confirm_state(doc, std::slice::from_ref(&menu.sheet_id), app.mutation_seq(), locale) {
                    if !confirm.dependents.is_empty() || !confirm.affected_surviving.is_empty() {
                        state.delete_confirm = Some(confirm);
                        ui.ctx().request_repaint();
                    } else {
                        intents.push(UiIntent::RequestDeleteSheet { sheet_id: confirm.sheet_id });
                    }
                }
            }
            NavCtxAction::ExportBatchPdf | NavCtxAction::ExportPptx => {}
        }
        state.context_menu = None;
    } else if out.dismissed {
        if !menu.from_linked_sheets && state.selected_sheet_ids.len() == 1 && app.document().active_sheet_id.as_ref() != Some(&menu.sheet_id) {
            state.selected_sheet_ids.clear();
        }
        state.context_menu = None;
    }
}

const HIGHLIGHT_SWATCH_META: [(&str, &str); 7] = [
    ("nav.ctx.color_tag.yellow", "Highlight Yellow"),
    ("nav.ctx.color_tag.red", "Highlight Red"),
    ("nav.ctx.color_tag.green", "Highlight Green"),
    ("nav.ctx.color_tag.blue", "Highlight Blue"),
    ("nav.ctx.color_tag.purple", "Highlight Purple"),
    ("nav.ctx.color_tag.orange", "Highlight Orange"),
    ("nav.ctx.color_tag.gray", "Highlight Gray"),
];

fn build_highlight_swatches(active_tag: Option<Option<curvebook_palette::Rgba8>>) -> Vec<ActionMenuSwatch<'static>> {
    let mut out = Vec::with_capacity(SHEET_COLOR_TAG_PRESETS.len() + 1);
    for (idx, (_, rgba)) in SHEET_COLOR_TAG_PRESETS.iter().enumerate() {
        let (wid, lbl) = HIGHLIGHT_SWATCH_META.get(idx).copied().unwrap_or(("nav.ctx.color_tag.preset", "Highlight Sheet"));
        let hex = format!("#{:02X}{:02X}{:02X}", rgba.r, rgba.g, rgba.b);
        out.push(ActionMenuSwatch {
            widget_id: wid,
            label: lbl,
            command_id: Some("sheet.setColorTag"),
            value: Some(json!(hex)),
            color: Some(Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a)),
            selected: active_tag == Some(Some(*rgba)),
            enabled: true,
        });
    }
    out.push(ActionMenuSwatch {
        widget_id: "nav.ctx.color_tag.clear",
        label: "Clear Tag",
        command_id: Some("sheet.setColorTag"),
        value: Some(Value::Null),
        color: None,
        selected: active_tag == Some(None),
        enabled: true,
    });
    out
}

fn highlight_swatch_color_json(swatch_idx: usize) -> Value {
    match SHEET_COLOR_TAG_PRESETS.get(swatch_idx) {
        Some((_, rgba)) => json!(format!("#{:02X}{:02X}{:02X}", rgba.r, rgba.g, rgba.b)),
        None => Value::Null,
    }
}

pub(crate) fn render_navigator_delete_confirm_modal(
    ctx: &egui::Context,
    app: &UiApp,
    state: &mut LeadingDockEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let Some(mut confirm) = state.delete_confirm.clone() else {
        return ModalCaptureReport::default();
    };
    let locale = app.locale.as_str();
    let doc = app.document();
    let current_seq = app.mutation_seq();
    let mut dependents_changed = false;
    if confirm.mutation_seq != current_seq {
        let remaining: Vec<SheetId> =
            confirm.selected_targets.iter().filter(|id| doc_sheet_title(doc, id).is_some() && !is_sheet_frozen(doc, id)).cloned().collect();
        let Some((_, next_confirm)) = build_delete_confirm_state(doc, &remaining, current_seq, locale) else {
            state.delete_confirm = None;
            return ModalCaptureReport::default();
        };
        dependents_changed = next_confirm.dependents != confirm.dependents || next_confirm.affected_surviving != confirm.affected_surviving;
        confirm = next_confirm;
        state.delete_confirm = Some(confirm.clone());
        if dependents_changed {
            ctx.request_repaint();
        }
    }

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        state.delete_confirm = None;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
        return ModalCaptureReport::default();
    }

    let mut close_confirm = false;
    let mut execute_delete = false;
    let delete_lbl = tr(locale, "cmd.sheet.delete");
    let cancel_lbl = tr(locale, "btn.cancel");
    let is_multi = confirm.titles.len() > 1;
    let confirm_btn_lbl =
        if is_multi { tr(locale, "nav.ctx.delete_multi_btn").replace("{count}", &confirm.titles.len().to_string()) } else { delete_lbl.to_owned() };
    let heading = if is_multi { format!("{delete_lbl}: {}", confirm.title) } else { format!("{delete_lbl}: \"{}\"", confirm.title) };
    let modal_w = (ctx.content_rect().width() - 48.0).clamp_or_lo(260.0, 440.0);

    let mut spec = ModalShellSpec::new(Id::unique("nav_delete_confirm_modal"), "dialog.nav_delete_confirm", &heading);
    spec.min_size = egui::Vec2::new(modal_w, 0.0);
    spec.max_size = egui::Vec2::new(modal_w, 0.0);
    spec.use_window_frame = true;
    spec.header_bottom_space = tokens.metrics.space_md;
    spec.footer_separator = true;

    let mut shared = (&mut close_confirm, &mut execute_delete);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, _w, _h, _meta, _shared| {
            if is_multi {
                let intro = tr(locale, "nav.ctx.delete_multi_intro").replace("{count}", &confirm.titles.len().to_string());
                ui.add(egui::Label::new(intro).wrap());
                ui.add_space(tokens.metrics.space_xs);
                for item_title in confirm.titles.iter().take(6) {
                    ui.add(egui::Label::new(format!("– {item_title}")).wrap());
                }
            } else {
                let intro = tr(locale, "nav.ctx.delete_single_intro").replace("{title}", &confirm.title);
                ui.add(egui::Label::new(intro).wrap());
            }
            if !confirm.dependents.is_empty() {
                ui.add_space(tokens.metrics.space_md);
                ui.add(egui::Label::new(tr(locale, "nav.ctx.delete_dependents_heading")).wrap());
                ui.add_space(tokens.metrics.space_xs);
                for (_, dep_title) in &confirm.dependents {
                    ui.add(egui::Label::new(format!("– {dep_title}")).wrap());
                }
            }
            if !confirm.affected_surviving.is_empty() {
                ui.add_space(tokens.metrics.space_md);
                ui.add(egui::Label::new(tr(locale, "nav.ctx.delete_affected_heading")).wrap());
                ui.add_space(tokens.metrics.space_xs);
                for (_, aff_title) in &confirm.affected_surviving {
                    ui.add(egui::Label::new(format!("– {aff_title}")).wrap());
                }
            }
            ui.add_space(tokens.metrics.space_md);
            ui.add(egui::Label::new(egui::RichText::new(tr(locale, "nav.ctx.delete_undo_hint")).small().color(tokens.text_muted)).wrap());
        },
        |ui, meta, (close_ref, exec_ref)| {
            let wrap_footer = ui.ctx().content_rect().width() < 640.0;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(wrap_footer), |ui| {
                ui.spacing_mut().item_spacing.x = tokens.metrics.space_md;
                let (_, delete_clicked) = button(
                    ui,
                    tokens,
                    Some(&mut *meta),
                    ButtonRole::DestructiveSecondary,
                    ButtonSpec {
                        widget_id: "nav.delete_confirm.confirm",
                        command_id: Some("sheet.delete"),
                        value: Some(json!({ "sheet_id": confirm.sheet_id.as_str(), "count": confirm.sheet_ids.len(), "cascade": true })),
                        strong_text: true,
                        z_layer: ZLayer::ModalDialog,
                        ..ButtonSpec::new(&confirm_btn_lbl)
                    },
                );
                if delete_clicked {
                    **exec_ref = true;
                    **close_ref = true;
                }
                let (_, cancel_clicked) = secondary_button(
                    ui,
                    tokens,
                    Some(&mut *meta),
                    ButtonSpec { widget_id: "nav.delete_confirm.cancel", z_layer: ZLayer::ModalDialog, ..ButtonSpec::new(cancel_lbl) },
                );
                if cancel_clicked {
                    **close_ref = true;
                }
            });
        },
    );
    let capture = out.capture;

    // `I4.5` / `I5.2`: Never bind bare `Enter` to confirm a destructive cascade; the scientist
    // must explicitly activate the named destructive button.
    if execute_delete && !dependents_changed {
        let cmds: Vec<(String, serde_json::Value)> =
            confirm.sheet_ids.iter().map(|id| (String::from("sheet.delete"), json!({ "sheet_id": id.as_str(), "cascade": true }))).collect();
        if !cmds.is_empty() {
            intents.push(UiIntent::EngineCommandGroup { commands: cmds });
        }
    }
    if close_confirm && (!execute_delete || !dependents_changed) {
        state.delete_confirm = None;
        let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ctx);
    }
    capture
}
