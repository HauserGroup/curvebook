//! Linked-axis scaling controls (`graph.linkAxes` / `graph.unlinkAxes`, `F5.3`)
//! rendered inside the Graph Inspector `Axes` tab.

use curvebook_doc::{AxisSlot, GraphSheet, SheetId};
use egui::Id;
use serde_json::json;

use crate::egui_shell::widgets;
use crate::i18n::tr;

use super::super::super::helpers::{
    StudioButtonSpec, StudioCtx, StudioDropdownOption, StudioMenuPatchSpec, studio_full_button, studio_menu_patch_row, studio_subheader_with_tooltip,
};
use super::super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::super::GraphInspectorPopup;
use super::AxisTarget;

#[derive(Clone)]
struct LinkPeerOption {
    sheet_id: SheetId,
    title: String,
    existing_group_id: Option<String>,
}

struct LinkPeerMenuSpec<'a> {
    gs: &'a GraphSheet,
    slot: AxisSlot,
    active_group_id: Option<&'a str>,
    peers: &'a [LinkPeerOption],
    label: &'a str,
    disabled_reason: Option<&'a str>,
}

pub(super) fn render_linked_axes_controls(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    axis_target: AxisTarget<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
) {
    let AxisTarget { gs, target, .. } = axis_target;
    let slot = match target {
        0 => AxisSlot::X,
        1 => AxisSlot::Y,
        _ => return,
    };
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let doc = rcx.app.document();

    ui.add_space(gap);
    studio_subheader_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.axes.linked_heading"),
        tr(locale, "inspector.graph.axes.linked_heading.tooltip"),
    );

    let is_linkable = gs.spec.axis_is_linkable(slot);
    let cur_group = doc.axis_link_group_for_graph(&gs.id, slot);
    let my_axis = gs.spec.axis_for_slot(slot);

    let peers: Vec<LinkPeerOption> = if is_linkable {
        doc.graph_sheets
            .iter()
            .filter(|other| other.id != gs.id && other.spec.axis_is_linkable(slot))
            .filter(|other| my_axis.has_compatible_link_structure(other.spec.axis_for_slot(slot)))
            .filter_map(|other| {
                let peer_group = doc.axis_link_group_for_graph(&other.id, slot);
                match (cur_group, peer_group) {
                    (Some(mine), Some(theirs)) if mine.id == theirs.id => None,
                    (Some(_), Some(_)) => None,
                    (Some(_), None) => Some(LinkPeerOption { sheet_id: other.id.clone(), title: other.title.clone(), existing_group_id: None }),
                    (None, Some(theirs)) => {
                        Some(LinkPeerOption { sheet_id: other.id.clone(), title: other.title.clone(), existing_group_id: Some(theirs.id.clone()) })
                    }
                    (None, None) => Some(LinkPeerOption { sheet_id: other.id.clone(), title: other.title.clone(), existing_group_id: None }),
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    if let Some(group) = cur_group {
        let peer_titles: Vec<&str> =
            group.members.iter().filter(|id| *id != &gs.id).map(|id| doc.graph_sheet(id).map_or(id.as_str(), |g| g.title.as_str())).collect();
        let summary = if peer_titles.is_empty() {
            group.name.clone()
        } else {
            format!("{}: {}", tr(locale, "inspector.graph.axes.linked_with_label"), peer_titles.join(", "))
        };
        widgets::dim_name(ui, &summary);
        ui.add_space(gap);

        if studio_full_button(
            ui,
            tokens,
            &mut *rcx.meta,
            &StudioButtonSpec::new(
                "inspector.graph.axes.unlink",
                tr(locale, "inspector.graph.axes.unlink"),
                tr(locale, "inspector.graph.axes.unlink.tooltip"),
                ctx_in.enabled,
            )
            .with_command_id(Some("graph.unlinkAxes")),
        ) {
            rcx.intents.push_engine("graph.unlinkAxes", json!({ "sheet_id": gs.id.as_str(), "axis": slot.as_str() }));
        }
        if !peers.is_empty() {
            ui.add_space(gap);
            render_link_peer_dropdown(
                ui,
                rcx,
                &LinkPeerMenuSpec {
                    gs,
                    slot,
                    active_group_id: Some(group.id.as_str()),
                    peers: &peers,
                    label: tr(locale, "inspector.graph.axes.link_add_peer"),
                    disabled_reason: None,
                },
                state,
                ctx_in,
            );
        }
    } else {
        let disabled_reason = if !is_linkable {
            Some(tr(locale, "inspector.graph.axes.link_with.categorical_disabled"))
        } else if peers.is_empty() {
            Some(tr(locale, "inspector.graph.axes.link_with.no_peers_disabled"))
        } else {
            None
        };
        render_link_peer_dropdown(
            ui,
            rcx,
            &LinkPeerMenuSpec {
                gs,
                slot,
                active_group_id: None,
                peers: &peers,
                label: tr(locale, "inspector.graph.axes.link_with"),
                disabled_reason,
            },
            state,
            ctx_in,
        );
    }
}

fn render_link_peer_dropdown(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    menu: &LinkPeerMenuSpec<'_>,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let can_pick = ctx_in.enabled && menu.disabled_reason.is_none() && !menu.peers.is_empty();
    let wids: Vec<String> = menu.peers.iter().enumerate().map(|(idx, _)| format!("inspector.graph.axes.link_peer.{idx}")).collect();
    let opts: Vec<StudioDropdownOption<'_, usize>> = menu
        .peers
        .iter()
        .zip(wids.iter())
        .enumerate()
        .map(|(idx, (peer, wid))| StudioDropdownOption::new(wid.as_str(), peer.title.as_str(), false, idx))
        .collect();
    let mut picked_idx: Option<usize> = None;
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, &mut *rcx.meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::LinkAxisPeer,
            widget_id: "inspector.graph.axes.link_with",
            label: menu.label,
            value_text: tr(locale, "inspector.graph.axes.link_with.none"),
            is_mixed: false,
            tooltip: tr(locale, "inspector.graph.axes.link_with.tooltip"),
            swatch: None,
            enabled: can_pick,
            command_id: Some("graph.linkAxes"),
            popup_id: Id::unique(("inspector_graph_link_axes_popup", menu.gs.id.as_str(), menu.slot.as_str())),
            popup_widget_id: "popup.inspector.graph.axes.link_with",
            popup_title: menu.label,
        },
        &opts,
        ctx_in.enabled.then_some(menu.disabled_reason).flatten(),
        |idx| picked_idx = Some(idx),
    );
    if let Some(idx) = picked_idx
        && let Some(peer) = menu.peers.get(idx)
    {
        if let Some(gid) = menu.active_group_id {
            rcx.intents.push_engine(
                "graph.linkAxes",
                json!({
                    "group_id": gid,
                    "axis": menu.slot.as_str(),
                    "sheet_ids": [peer.sheet_id.as_str()],
                }),
            );
        } else if let Some(ref peer_gid) = peer.existing_group_id {
            rcx.intents.push_engine(
                "graph.linkAxes",
                json!({
                    "group_id": peer_gid,
                    "axis": menu.slot.as_str(),
                    "sheet_ids": [menu.gs.id.as_str()],
                }),
            );
        } else {
            rcx.intents.push_engine(
                "graph.linkAxes",
                json!({
                    "axis": menu.slot.as_str(),
                    "sheet_ids": [menu.gs.id.as_str(), peer.sheet_id.as_str()],
                }),
            );
        }
    }
}
