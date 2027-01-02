//! Action button descriptors and dispatch for `CenterStage` bottom banners.

use super::{
    BottomBannerKind, EguiShellViewState, PendingUiIntents, UiApp, UiIntent, fit_range_axes_params, json, tr, tr_or_fallback,
    trigger_horizontal_line_comparison,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BannerActionTag {
    NlConstraints,
    NlCompareHorizontal,
    ResultInspect,
    GraphFitRange,
    LinkedGotoSource,
    LinkedAuthorize,
    LinkedRefresh,
    LinkedRelink,
    LinkedUnlink,
    ExternalRefresh,
    ReopenJump,
    ReopenRecalculate,
    ReopenAuthorize,
    DefaultHandlerRemindLater,
    DefaultHandlerDontAsk,
}

pub(super) struct BannerActionItem<'a> {
    pub(super) tag: BannerActionTag,
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) min_w: f32,
    pub(super) rank: Option<crate::menus::ActionRank>,
}

pub(super) fn collect_banner_action_items<'a>(
    app: &UiApp,
    kind: &BottomBannerKind,
    locale: &'a str,
    is_nl_result: bool,
) -> Vec<BannerActionItem<'a>> {
    let mut items = Vec::new();
    match kind {
        BottomBannerKind::ResultDiagnostic { .. } => {
            if is_nl_result {
                items.push(BannerActionItem {
                    tag: BannerActionTag::NlConstraints,
                    widget_id: "result.diagnostic_banner.constraints",
                    label: tr_or_fallback(locale, "results.banner.constraints", "Constraints"),
                    command_id: Some("ui.editParams.open"),
                    min_w: 68.0,
                    rank: Some(crate::menus::ActionRank::Secondary),
                });
                items.push(BannerActionItem {
                    tag: BannerActionTag::NlCompareHorizontal,
                    widget_id: "result.diagnostic_banner.compare_horizontal",
                    label: tr_or_fallback(locale, "results.banner.compare_horizontal", "Compare vs. Horizontal Line"),
                    command_id: None,
                    min_w: 136.0,
                    rank: None,
                });
            } else {
                items.push(BannerActionItem {
                    tag: BannerActionTag::ResultInspect,
                    widget_id: "result.diagnostic_banner.inspect",
                    label: tr_or_fallback(locale, "w5.banner.inspect", "Inspect Details"),
                    command_id: Some("ui.result.inspectDiagnostics"),
                    min_w: 80.0,
                    rank: None,
                });
            }
        }
        BottomBannerKind::GraphClipping { show_fit_range, .. } => {
            if *show_fit_range {
                items.push(BannerActionItem {
                    tag: BannerActionTag::GraphFitRange,
                    widget_id: "canvas.clipping_banner.fit_range",
                    label: tr(locale, "banner.fit_range"),
                    command_id: Some("graph.setAxes"),
                    min_w: 62.0,
                    rank: None,
                });
            }
        }
        BottomBannerKind::GraphAdvisory { .. } => {}
        BottomBannerKind::DataLinkedRegion { upstream_id, has_external, has_unauthorized_external, .. } => {
            if upstream_id.is_some() {
                items.push(BannerActionItem {
                    tag: BannerActionTag::LinkedGotoSource,
                    widget_id: "canvas.linked_banner.goto_source",
                    label: tr(locale, "banner.go_to_source"),
                    command_id: Some("sheet.select"),
                    min_w: 76.0,
                    rank: None,
                });
            }
            if *has_external {
                if *has_unauthorized_external {
                    items.push(BannerActionItem {
                        tag: BannerActionTag::LinkedAuthorize,
                        widget_id: "canvas.linked_banner.authorize",
                        label: tr(locale, "dialog.external_links.btn_authorize_refresh"),
                        command_id: Some("ui.links.authorizeExternal"),
                        min_w: 112.0,
                        rank: Some(crate::menus::ActionRank::Primary),
                    });
                } else {
                    items.push(BannerActionItem {
                        tag: BannerActionTag::LinkedRefresh,
                        widget_id: "canvas.linked_banner.refresh",
                        label: tr(locale, "banner.linked.refresh"),
                        command_id: Some("ui.links.refreshExternal"),
                        min_w: 68.0,
                        rank: Some(crate::menus::ActionRank::Primary),
                    });
                }
                items.push(BannerActionItem {
                    tag: BannerActionTag::LinkedRelink,
                    widget_id: "canvas.linked_banner.relink",
                    label: tr(locale, "banner.linked.relink"),
                    command_id: Some("ui.links.relinkExternal"),
                    min_w: 68.0,
                    rank: None,
                });
            }
            items.push(BannerActionItem {
                tag: BannerActionTag::LinkedUnlink,
                widget_id: "canvas.linked_banner.unlink",
                label: tr(locale, "banner.unlink_to_edit"),
                command_id: Some("table.clearCells"),
                min_w: 80.0,
                rank: None,
            });
        }
        BottomBannerKind::ExternalFileChanged { .. } => {
            items.push(BannerActionItem {
                tag: BannerActionTag::ExternalRefresh,
                widget_id: "canvas.external_changed_banner.refresh",
                label: tr(locale, "banner.external_changed.refresh_now"),
                command_id: Some("ui.links.refreshExternal"),
                min_w: 92.0,
                rank: Some(crate::menus::ActionRank::Primary),
            });
        }
        BottomBannerKind::ProjectReopenRollup { rollup, .. } => {
            if rollup.primary_jump_target().is_some() {
                let jump_lbl = if !rollup.stale_results.is_empty() {
                    tr(locale, "banner.reopen.jump_to_stale")
                } else {
                    tr(locale, "banner.reopen.jump_to_link")
                };
                items.push(BannerActionItem {
                    tag: BannerActionTag::ReopenJump,
                    widget_id: "project.reopen_banner.jump",
                    label: jump_lbl,
                    command_id: Some("sheet.select"),
                    min_w: 88.0,
                    rank: None,
                });
            }
            if !rollup.stale_results.is_empty() {
                items.push(BannerActionItem {
                    tag: BannerActionTag::ReopenRecalculate,
                    widget_id: "project.reopen_banner.recalculate",
                    label: tr(locale, "banner.reopen.recalculate_all"),
                    command_id: Some("project.recalculate"),
                    min_w: 112.0,
                    rank: Some(crate::menus::ActionRank::Primary),
                });
            }
            if !crate::egui_shell::app_modals::external_links::collect_unauthorized_external_links(app).is_empty() {
                items.push(BannerActionItem {
                    tag: BannerActionTag::ReopenAuthorize,
                    widget_id: "project.reopen_banner.authorize_external",
                    label: tr(locale, "dialog.external_links.btn_authorize_refresh"),
                    command_id: Some("ui.links.authorizeExternal"),
                    min_w: 112.0,
                    rank: Some(crate::menus::ActionRank::Primary),
                });
            }
        }
        BottomBannerKind::ExternalDefaultHandlerTip { .. } => {
            items.push(BannerActionItem {
                tag: BannerActionTag::DefaultHandlerRemindLater,
                widget_id: "project.default_handler_tip_banner.remind_later",
                label: tr(locale, "banner.default_handler_external.remind_later"),
                command_id: None,
                min_w: 96.0,
                rank: None,
            });
            items.push(BannerActionItem {
                tag: BannerActionTag::DefaultHandlerDontAsk,
                widget_id: "project.default_handler_tip_banner.dont_ask",
                label: tr(locale, "banner.default_handler_external.dont_ask"),
                command_id: None,
                min_w: 92.0,
                rank: None,
            });
        }
    }
    items
}

pub(super) fn dispatch_banner_action(
    tag: BannerActionTag,
    app: &UiApp,
    views: &mut EguiShellViewState,
    kind: &BottomBannerKind,
    has_interpret_entry: bool,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    match (tag, kind) {
        (BannerActionTag::NlConstraints, BottomBannerKind::ResultDiagnostic { sheet_id, .. }) => {
            intents.push_ui("ui.editParams.open", json!({ "sheet_id": sheet_id.as_str(), "tab": "constraints" }));
        }
        (BannerActionTag::NlCompareHorizontal, BottomBannerKind::ResultDiagnostic { sheet_id, .. }) => {
            if views.center_stage.banner_details_open.as_ref() == Some(sheet_id) {
                views.center_stage.banner_details_open = None;
            }
            trigger_horizontal_line_comparison(app.document(), app.mutation_seq(), sheet_id, &mut views.results_view, locale);
        }
        (BannerActionTag::ResultInspect, BottomBannerKind::ResultDiagnostic { sheet_id, banner }) => {
            if has_interpret_entry {
                views.trailing_studio.results_tab = crate::egui_shell::trailing_studio::ResultsStudioTab::Assumptions;
                if !matches!(banner.severity, curvebook_doc::ChecklistStatus::Warn | curvebook_doc::ChecklistStatus::Violated) {
                    views.trailing_studio.results.severity_flagged_only = false;
                }
                if app.split.effective_inspector_target(app.document()) != Some(sheet_id) {
                    intents.push(UiIntent::SwitchInspectorTarget { sheet_id: sheet_id.clone() });
                }
                if !app.nav.inspector_open || views.trailing_collapsed_rail {
                    intents.push(UiIntent::ToggleTrailingCollapsedRail);
                }
            }
            let mut params = json!({ "result_sheet_id": sheet_id.as_str() });
            if let Some(tab_id) = banner.detail_tab_ids.first() {
                params["tab_id"] = json!(tab_id);
            }
            intents.push_ui("ui.result.inspectDiagnostics", params);
        }
        (BannerActionTag::GraphFitRange, BottomBannerKind::GraphClipping { sheet_id, .. }) => {
            intents.push_engine("graph.setAxes", fit_range_axes_params(app.document(), sheet_id));
        }
        (BannerActionTag::LinkedGotoSource, BottomBannerKind::DataLinkedRegion { upstream_id: Some(up_id), .. }) => {
            intents.push_engine("sheet.select", json!({ "sheet_id": up_id.as_str() }));
        }
        (BannerActionTag::LinkedAuthorize | BannerActionTag::ReopenAuthorize, _) => {
            intents.push_ui("ui.links.authorizeExternal", json!({}));
        }
        (BannerActionTag::LinkedRefresh | BannerActionTag::ExternalRefresh, _) => {
            intents.push_ui("ui.links.refreshExternal", json!({}));
        }
        (BannerActionTag::LinkedRelink, BottomBannerKind::DataLinkedRegion { sheet_id, .. }) => {
            intents.push_ui("ui.links.relinkExternal", json!({ "sheet_id": sheet_id.as_str() }));
        }
        (BannerActionTag::LinkedUnlink, BottomBannerKind::DataLinkedRegion { sheet_id, .. }) => {
            intents.push_engine("table.clearCells", json!({ "sheet_id": sheet_id.as_str(), "cells": [], "unlink": true }));
        }
        (BannerActionTag::ReopenJump, BottomBannerKind::ProjectReopenRollup { rollup, .. }) => {
            if let Some(target_id) = rollup.primary_jump_target() {
                intents.push_engine("sheet.select", json!({ "sheet_id": target_id.as_str() }));
            }
        }
        (BannerActionTag::ReopenRecalculate, _) => {
            intents.push_engine("project.recalculate", json!({}));
        }
        (BannerActionTag::DefaultHandlerRemindLater, BottomBannerKind::ExternalDefaultHandlerTip { .. }) => {
            views.center_stage.external_default_handler_tip_armed = false;
            intents.push(UiIntent::SnoozeExternalDefaultHandlerTip);
        }
        (BannerActionTag::DefaultHandlerDontAsk, BottomBannerKind::ExternalDefaultHandlerTip { .. }) => {
            views.center_stage.external_default_handler_tip_armed = false;
            intents.push(UiIntent::DismissExternalDefaultHandlerTip);
        }
        _ => {}
    }
}
