//! Navigator right-click context menu and sheet-deletion confirmation modal.

use curvebook_doc::{ProjectDocument, SheetId, SheetSection};
use curvebook_math::SafeClamp;
use egui::{Id, Key, Modifiers};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::inspect_bridge::ModalCaptureReport;
use crate::egui_shell::ui_kit::{ActionMenuEntry, ActionMenuItem, ActionMenuSpec, action_menu_popup};
use crate::egui_shell::ui_kit::{ModalShellSpec, show_modal_shell};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, doc_sheet_title};
use crate::inspect::ZLayer;
use crate::tr;

use super::LeadingDockEguiState;
use super::state::{NavigatorContextMenuState, NavigatorDeleteConfirmState, begin_inline_rename, is_sheet_frozen};

#[derive(Clone, Copy)]
enum NavCtxAction {
    CompareSplit,
    Rename,
    Duplicate,
    DuplicateFamily,
    ToggleFreeze,
    ClearOrigin,
    ClearOriginSource,
    Analyze,
    NewGraph,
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
                ActionMenuItem::menu_item("nav.ctx.edit_params", tr(locale, "menu.analyze.change_params")).command_id(Some("ui.editParams.open")),
                NavCtxAction::EditParams,
            );
            push(ActionMenuItem::menu_item("nav.ctx.rerun", tr(locale, "cmd.analysis.run")).command_id(Some("analysis.run")), NavCtxAction::Rerun);
            push(
                ActionMenuItem::menu_item("nav.ctx.retarget", tr(locale, "menu.analyze.change_data")).command_id(Some("analysis.retargetData")),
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
        SheetSection::Info => {}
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
                let title = doc_sheet_title(doc, id).unwrap_or(id.as_str()).to_owned();
                (id.clone(), title)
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
        let count = targets.len();
        let dup_lbl = format!("{} ({count})", tr(locale, "cmd.sheet.duplicate"));
        let data_targets: Vec<SheetId> = targets.iter().filter(|id| doc.data_sheet(id).is_some()).cloned().collect();
        let all_data_frozen = !data_targets.is_empty() && data_targets.iter().all(|id| is_sheet_frozen(doc, id));
        let freeze_cmd = if all_data_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
        let freeze_lbl = tr(locale, if all_data_frozen { "cmd.sheet.unfreeze" } else { "cmd.sheet.freeze" });
        let need_data_reason = data_targets.is_empty().then(|| tr(locale, "nav.disabled_need_data"));
        let renderable_ids: Vec<SheetId> =
            targets.iter().filter(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()).cloned().collect();
        let need_export_reason = renderable_ids.is_empty().then(|| tr(locale, "nav.disabled_need_graph_or_layout"));
        let any_frozen = targets.iter().any(|id| is_sheet_frozen(doc, id));
        let frozen_reason = any_frozen.then(|| tr(locale, "nav.frozen_badge"));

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
                .enabled(!data_targets.is_empty())
                .disabled_reason(need_data_reason),
        ));
        actions.push(Some(NavCtxAction::ToggleFreeze));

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
            ActionMenuSpec::context(Id::unique(("nav_sheet_ctx_menu", targets[0].as_str())), "popup.nav.ctx", "Sheet Actions", menu.anchor),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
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
                        data_targets.iter().map(|id| (String::from(freeze_cmd), json!({ "sheet_id": id.as_str() }))).collect();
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
                    if let Some((_, confirm)) = build_delete_confirm_state(doc, &targets, app.mutation_seq(), locale) {
                        state.delete_confirm = Some(confirm);
                        ui.ctx().request_repaint();
                    }
                }
                _ => {}
            }
            state.context_menu = None;
        } else if out.dismissed {
            state.context_menu = None;
        }
        return;
    }

    if doc_sheet_title(doc, &menu.sheet_id).is_none() {
        state.context_menu = None;
        return;
    };

    let frozen_reason = menu.is_frozen.then(|| tr(locale, "nav.frozen_badge"));
    let sid = menu.sheet_id.as_str();
    let freeze_lbl = tr(locale, if menu.is_frozen { "cmd.sheet.unfreeze" } else { "cmd.sheet.freeze" });
    let freeze_cmd = if menu.is_frozen { "sheet.unfreeze" } else { "sheet.freeze" };

    let mut entries = vec![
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
        ActionMenuEntry::Item(ActionMenuItem::menu_item("nav.ctx.freeze", freeze_lbl).command_id(Some(freeze_cmd))),
    ];
    let mut actions =
        vec![Some(NavCtxAction::Rename), Some(NavCtxAction::Duplicate), Some(NavCtxAction::DuplicateFamily), Some(NavCtxAction::ToggleFreeze)];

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

    if !matches!(menu.section, SheetSection::Info) {
        entries.push(ActionMenuEntry::Separator);
        actions.push(None);
        push_nav_section_ctx_entries(locale, &menu, frozen_reason, &mut entries, &mut actions);
    }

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
        ActionMenuSpec::context(Id::unique(("nav_sheet_ctx_menu", sid)), "popup.nav.ctx", "Sheet Actions", menu.anchor),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(Some(action)) = actions.get(hit)
    {
        match action {
            NavCtxAction::Rename => begin_inline_rename(app, state, menu.sheet_id.clone()),
            NavCtxAction::Duplicate => intents.push_engine("sheet.duplicate", json!({ "sheet_id": sid })),
            NavCtxAction::DuplicateFamily => intents.push_engine("sheet.duplicateFamily", json!({ "sheet_id": sid })),
            NavCtxAction::ToggleFreeze => intents.push_engine(freeze_cmd, json!({ "sheet_id": sid })),
            NavCtxAction::ClearOrigin => intents.push_engine("sheet.clearOrigin", json!({ "sheet_id": sid })),
            NavCtxAction::ClearOriginSource => {
                intents.push_engine("sheet.clearOrigin", json!({ "sheet_id": sid, "all_from_same_source": true }));
            }
            NavCtxAction::Analyze => intents.push_ui("ui.analyze.open", json!({ "sheet_id": sid })),
            NavCtxAction::NewGraph => intents.push_engine("graph.create", json!({ "data_sheet_id": sid })),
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
                    state.delete_confirm = Some(confirm);
                    ui.ctx().request_repaint();
                }
            }
            NavCtxAction::CompareSplit | NavCtxAction::ExportBatchPdf | NavCtxAction::ExportPptx => {}
        }
        state.context_menu = None;
    } else if out.dismissed {
        if state.selected_sheet_ids.len() == 1 && app.document().active_sheet_id.as_ref() != Some(&menu.sheet_id) {
            state.selected_sheet_ids.clear();
        }
        state.context_menu = None;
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
        return ModalCaptureReport::default();
    }

    let mut close_confirm = false;
    let mut execute_delete = false;
    let delete_lbl = tr(locale, "cmd.sheet.delete");
    let cancel_lbl = tr(locale, "btn.cancel");
    let is_multi = confirm.titles.len() > 1;
    let heading = if is_multi { format!("{delete_lbl}: {}", confirm.title) } else { format!("{delete_lbl}: \"{}\"", confirm.title) };
    let modal_w = (ctx.content_rect().width() - 48.0).clamp_or_lo(240.0, 400.0);

    let mut spec = ModalShellSpec::new(Id::unique("nav_delete_confirm_modal"), "dialog.nav_delete_confirm", &heading);
    spec.min_size = egui::Vec2::new(modal_w, 0.0);
    spec.max_size = egui::Vec2::new(modal_w, 0.0);
    spec.header_bottom_space = tokens.metrics.space_sm;

    let mut shared = (&mut close_confirm, &mut execute_delete);
    let out = show_modal_shell(
        ctx,
        tokens,
        meta,
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, _w, _h, meta, (close_ref, exec_ref)| {
            if is_multi {
                ui.add(egui::Label::new(format!("Are you sure you want to delete these {} sheets?", confirm.titles.len())).wrap());
                for item_title in confirm.titles.iter().take(6) {
                    ui.add(egui::Label::new(format!("• {item_title}")).wrap());
                }
            } else {
                ui.add(egui::Label::new(format!("Are you sure you want to delete \"{}\"?", confirm.title)).wrap());
            }
            if !confirm.dependents.is_empty() {
                ui.add_space(tokens.metrics.space_sm);
                ui.add(egui::Label::new("The following downstream dependent sheet(s) will also be deleted:").wrap());
                ui.add_space(tokens.metrics.space_xs);
                for (_, dep_title) in &confirm.dependents {
                    ui.add(egui::Label::new(format!("• {dep_title}")).wrap());
                }
            }
            if !confirm.affected_surviving.is_empty() {
                ui.add_space(tokens.metrics.space_sm);
                ui.add(egui::Label::new("The following surviving sheet(s) will have associations, panels, or references detached:").wrap());
                ui.add_space(tokens.metrics.space_xs);
                for (_, aff_title) in &confirm.affected_surviving {
                    ui.add(egui::Label::new(format!("• {aff_title}")).wrap());
                }
            }
            if confirm.dependents.is_empty() && confirm.affected_surviving.is_empty() {
                ui.add_space(tokens.metrics.space_xs);
                ui.add(
                    egui::Label::new(egui::RichText::new("No downstream dependent sheets rely on this selection.").color(tokens.text_muted)).wrap(),
                );
            }
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(tokens.metrics.space_sm);
            ui.horizontal(|ui| {
                let cancel_btn = ui.button(cancel_lbl);
                let cancel_vis = cancel_btn.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
                if cancel_vis.is_positive() {
                    meta.record_response(
                        ui,
                        &cancel_btn,
                        FrameInspectEntryInput {
                            widget_id: "nav.delete_confirm.cancel",
                            role: "button",
                            label: cancel_lbl,
                            command_id: None,
                            value: None,
                            enabled: true,
                            disabled_reason: None,
                            z_layer: ZLayer::ModalDialog,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                }
                if cancel_btn.clicked() {
                    **close_ref = true;
                }

                let del_btn = ui.button(egui::RichText::new(delete_lbl).color(tokens.link_red).strong());
                let del_vis = del_btn.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect);
                if del_vis.is_positive() {
                    meta.record_response(
                        ui,
                        &del_btn,
                        FrameInspectEntryInput {
                            widget_id: "nav.delete_confirm.confirm",
                            role: "button",
                            label: delete_lbl,
                            command_id: Some("sheet.delete"),
                            value: Some(json!({ "sheet_id": confirm.sheet_id.as_str(), "count": confirm.sheet_ids.len(), "cascade": true })),
                            enabled: true,
                            disabled_reason: None,
                            z_layer: ZLayer::ModalDialog,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                }
                if del_btn.clicked() {
                    **exec_ref = true;
                    **close_ref = true;
                }
            });
        },
        |_, _, _| {},
    );
    let capture = out.capture;

    if !ctx.egui_wants_keyboard_input() && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter) {
        execute_delete = true;
        close_confirm = true;
    }

    if execute_delete && !dependents_changed {
        let cmds: Vec<(String, serde_json::Value)> =
            confirm.sheet_ids.iter().map(|id| (String::from("sheet.delete"), json!({ "sheet_id": id.as_str(), "cascade": true }))).collect();
        if !cmds.is_empty() {
            intents.push(UiIntent::EngineCommandGroup { commands: cmds });
        }
    }
    if close_confirm && (!execute_delete || !dependents_changed) {
        state.delete_confirm = None;
    }
    capture
}
