//! Shared executors for workspace view, theme/locale/filter, split-pane, brush, and family
//! navigation commands invoked by both `egui_shell::intents` and `control_io`.

use curvebook_doc::{ProjectDocument, SheetId, SheetSection};
use curvebook_palette::CanvasPreviewFilter;
use curvebook_tools::GridCellCoord;
use serde_json::json;

use crate::theme::UiThemeMode;
use crate::workspace_nav::ActiveWorkspacePane;
use crate::{UiApp, WorkspaceLayoutPreferences, WorkspacePreset};

/// Typed parameters for [`execute_split_toggle`].
pub(crate) struct SplitToggleRequest {
    pub(crate) preset: Option<String>,
    pub(crate) enabled: Option<bool>,
    pub(crate) ratio: Option<f64>,
    pub(crate) auto_pin_graph: Option<bool>,
    pub(crate) primary_sheet_id: Option<SheetId>,
    pub(crate) secondary_sheet_id: Option<SheetId>,
}

/// Resulting split-pane state returned by [`execute_split_toggle`].
pub(crate) struct SplitToggleOutcome {
    pub(crate) enabled: bool,
    pub(crate) ratio: f64,
    pub(crate) primary_sheet_id: Option<SheetId>,
    pub(crate) secondary_sheet_id: Option<SheetId>,
    pub(crate) inspector_target_sheet_id: Option<SheetId>,
    pub(crate) inspector_pinned: bool,
}

/// Resulting state returned by [`execute_family_select_in_navigator`].
pub(crate) enum FamilySelectOutcome {
    Empty { navigator_open: bool },
    Selected { target_id: SheetId, selected_sheet_ids: Vec<SheetId> },
}

/// Resulting state returned by [`execute_family_go_to_source`].
pub(crate) enum FamilyGoToSourceOutcome {
    NoActiveSheet,
    NoSource { sheet_id: SheetId },
    Navigated { from_sheet_id: SheetId, source_sheet_id: SheetId },
}

/// Resulting state returned by [`execute_family_go_to_downstream`].
pub(crate) enum FamilyGoToDownstreamOutcome {
    NoActiveSheet,
    NoDownstream { sheet_id: SheetId },
    Navigated { from_sheet_id: SheetId, downstream_sheet_id: SheetId, downstream_count: usize },
}

pub(crate) fn apply_theme_mode(app: &mut UiApp, mode: UiThemeMode) {
    let prev_scale = app.theme.ui_scale;
    app.set_theme_mode(mode);
    app.theme.ui_scale = prev_scale;
}

pub(crate) fn apply_locale(app: &mut UiApp, locale: &str) {
    let _ = app.set_locale(locale);
}

pub(crate) fn apply_number_format(app: &mut UiApp, pref: crate::NumberFormatPreference) {
    let _ = app.set_number_format(pref);
}

pub(crate) fn apply_preview_filter(app: &mut UiApp, filter: CanvasPreviewFilter) {
    app.preview_filter = filter;
}

pub(crate) fn apply_workspace_preset(app: &mut UiApp, preset: WorkspacePreset) -> WorkspaceLayoutPreferences {
    app.apply_workspace_preset(preset);
    app.workspace_layout_preferences()
}

pub(crate) fn reset_workspace_layout(app: &mut UiApp) -> WorkspaceLayoutPreferences {
    app.reset_workspace_layout();
    app.workspace_layout_preferences()
}

pub(crate) fn apply_brush_point(app: &mut UiApp, sheet_id: &SheetId, coord: GridCellCoord) {
    app.brush_from_grid_cell(sheet_id, coord);
}

pub(crate) fn apply_clear_brush(app: &mut UiApp) {
    app.clear_brush();
}

fn resolve_split_preset_targets(
    doc: &ProjectDocument,
    current_primary: Option<&SheetId>,
    preset_raw: &str,
) -> Result<Option<(f64, bool, SheetId, SheetId)>, String> {
    match preset_raw.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
        "toggle" => Ok(None),
        "data_graph" | "datagraph" => {
            let ds = doc
                .active_sheet_id
                .as_ref()
                .filter(|id| doc.data_sheet(id).is_some())
                .cloned()
                .or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
                .ok_or_else(|| String::from("Data + Graph split requires a DataSheet"))?;
            let gs = doc
                .active_sheet_id
                .as_ref()
                .filter(|id| doc.graph_sheet(id).is_some())
                .cloned()
                .or_else(|| doc.graph_sheets.iter().find(|g| g.spec.primary_source_sheet_id == ds).map(|g| g.id.clone()))
                .or_else(|| doc.graph_sheets.first().map(|s| s.id.clone()))
                .ok_or_else(|| String::from("Data + Graph split requires a GraphSheet"))?;
            Ok(Some((crate::dialogs_canvas::SplitWorkspaceState::DATA_GRAPH_DEFAULT_RATIO, true, ds, gs)))
        }
        "data_results" | "dataresults" => {
            let ds = doc
                .active_sheet_id
                .as_ref()
                .filter(|id| doc.data_sheet(id).is_some())
                .cloned()
                .or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
                .ok_or_else(|| String::from("Data + Results split requires a DataSheet"))?;
            let rs = doc
                .active_sheet_id
                .as_ref()
                .filter(|id| doc.result_sheet(id).is_some())
                .cloned()
                .or_else(|| doc.result_sheets.iter().find(|r| r.analysis.source_sheet_id.as_ref() == Some(&ds)).map(|r| r.id.clone()))
                .or_else(|| doc.result_sheets.first().map(|s| s.id.clone()))
                .ok_or_else(|| String::from("Data + Results split requires a ResultSheet"))?;
            Ok(Some((0.5, false, ds, rs)))
        }
        "two_up" | "2_up" | "twoup" | "2up" => {
            let ids: Vec<SheetId> = doc
                .data_sheets
                .iter()
                .map(|s| s.id.clone())
                .chain(doc.result_sheets.iter().map(|s| s.id.clone()))
                .chain(doc.graph_sheets.iter().map(|s| s.id.clone()))
                .chain(doc.layout_sheets.iter().map(|s| s.id.clone()))
                .collect();
            if ids.len() < 2 {
                return Err(String::from("2-Up split requires at least two sheets"));
            }
            let p = doc
                .active_sheet_id
                .as_ref()
                .filter(|id| ids.contains(id))
                .or(current_primary.filter(|id| ids.contains(id)))
                .cloned()
                .unwrap_or_else(|| ids[0].clone());
            let s = ids.iter().find(|id| *id != &p).cloned().unwrap_or_else(|| ids[1].clone());
            Ok(Some((0.5, false, p, s)))
        }
        other => Err(format!("unknown split preset `{other}`; expected toggle, data_graph, data_results, or two_up")),
    }
}

pub(crate) fn execute_split_toggle(app: &mut UiApp, req: SplitToggleRequest) -> Result<SplitToggleOutcome, String> {
    let mut enabled_opt = req.enabled;
    let mut ratio_opt = req.ratio;
    let mut auto_pin_graph_opt = req.auto_pin_graph;
    let mut primary_opt = req.primary_sheet_id;
    let mut secondary_opt = req.secondary_sheet_id;

    if let Some(preset_raw) = req.preset
        && let Some((preset_ratio, preset_pin, preset_primary, preset_secondary)) =
            resolve_split_preset_targets(app.session.document(), app.split.primary_sheet_id.as_ref(), &preset_raw)?
    {
        enabled_opt.get_or_insert(true);
        ratio_opt.get_or_insert(preset_ratio);
        auto_pin_graph_opt.get_or_insert(preset_pin);
        primary_opt.get_or_insert(preset_primary);
        secondary_opt.get_or_insert(preset_secondary);
    }

    let was_enabled = app.split.enabled;
    let prev_primary = app.split.primary_sheet_id.clone();
    let prev_secondary = app.split.secondary_sheet_id.clone();
    let is_swap = was_enabled
        && enabled_opt != Some(false)
        && primary_opt.is_some()
        && secondary_opt.is_some()
        && primary_opt == prev_secondary
        && secondary_opt == prev_primary;

    app.split.enabled = enabled_opt.unwrap_or(!app.split.enabled);
    if let Some(ratio) = ratio_opt {
        app.split.set_ratio(ratio);
    }
    if let Some(p_id) = primary_opt {
        app.split.primary_sheet_id = Some(p_id);
    }
    if let Some(s_id) = secondary_opt {
        app.split.secondary_sheet_id = Some(s_id);
    }
    use crate::egui_shell::center_stage::SplitPaneSlot;
    let mut select_primary: Option<SheetId> = None;
    let (primary, secondary) = if app.split.enabled {
        let doc = app.session.document();
        let (p, s) = app.shell.split.materialize_sheets(doc);
        if is_swap {
            app.shell.egui_views.center_stage.focused_split_pane = match app.shell.egui_views.center_stage.focused_split_pane {
                SplitPaneSlot::Primary => SplitPaneSlot::Secondary,
                SplitPaneSlot::Secondary => SplitPaneSlot::Primary,
            };
        } else {
            let active = doc.active_sheet_id.as_ref();
            if active.is_some() && active == s.as_ref() && p != s {
                app.shell.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
            } else if active.is_some() && active == p.as_ref() {
                if !was_enabled || p != s {
                    app.shell.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Primary;
                }
            } else {
                app.shell.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Primary;
                select_primary = p.clone();
            }
        }
        let is_data_graph_pair =
            p.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()) && s.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some());
        if !is_swap && (auto_pin_graph_opt == Some(true) || (!was_enabled && is_data_graph_pair && auto_pin_graph_opt != Some(false))) {
            if ratio_opt.is_none() {
                app.shell.split.set_ratio(crate::dialogs_canvas::SplitWorkspaceState::DATA_GRAPH_DEFAULT_RATIO);
            }
            if let Some(graph_id) = s.as_ref().filter(|id| doc.graph_sheet(id).is_some()) {
                app.shell.split.inspector_target_sheet_id = Some(graph_id.clone());
                app.shell.split.inspector_pinned = true;
                app.shell.nav.inspector_open = true;
                app.shell.egui_views.trailing_collapsed_rail = false;
            }
        } else if !is_swap && auto_pin_graph_opt == Some(false) {
            app.shell.split.inspector_pinned = false;
            app.shell.split.inspector_target_sheet_id = doc.active_sheet_id.clone();
        }
        if !is_swap {
            app.shell.split.sync_pin_invariants(doc);
        }
        (p, s)
    } else {
        app.shell.egui_views.center_stage.focused_split_pane = SplitPaneSlot::Primary;
        let doc = app.session.document();
        app.shell.split.sync_pin_invariants(doc);
        app.split.resolve_sheets(doc)
    };
    if let Some(primary_id) = select_primary {
        let _ = app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": primary_id.as_str() }));
        let doc = app.session.document();
        if !is_swap && auto_pin_graph_opt == Some(false) {
            app.shell.split.inspector_target_sheet_id = doc.active_sheet_id.clone();
        }
        app.shell.split.sync_pin_invariants(doc);
    }

    let doc = app.session.document();
    Ok(SplitToggleOutcome {
        enabled: app.split.enabled,
        ratio: app.split.ratio,
        primary_sheet_id: primary,
        secondary_sheet_id: secondary,
        inspector_target_sheet_id: app.split.effective_inspector_target(doc).cloned(),
        inspector_pinned: app.split.inspector_pinned,
    })
}

pub(crate) fn resolve_source_sheet_for(doc: &ProjectDocument, sheet_id: &SheetId) -> Option<SheetId> {
    let non_info_dep =
        || doc.upstream_dependencies(sheet_id).into_iter().find(|id| doc.sheet_section(id).is_some_and(|sec| sec != SheetSection::Info));
    if let Some(rs) = doc.result_sheet(sheet_id) {
        return rs.analysis.source_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()).cloned().or_else(non_info_dep);
    }
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        if doc.sheet_section(&gs.spec.primary_source_sheet_id).is_some() {
            return Some(gs.spec.primary_source_sheet_id.clone());
        }
        return non_info_dep();
    }
    if let Some(ls) = doc.layout_sheet(sheet_id) {
        for item in &ls.spec.items {
            match item {
                curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } if doc.sheet_section(graph_sheet_id).is_some() => {
                    return Some(graph_sheet_id.clone());
                }
                curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } if doc.sheet_section(source_sheet_id).is_some() => {
                    return Some(source_sheet_id.clone());
                }
                _ => {}
            }
        }
        return non_info_dep();
    }
    if let Some(ds) = doc.data_sheet(sheet_id) {
        return ds.linked_regions.iter().filter_map(|r| r.spec.source.upstream_sheet_id()).find(|id| doc.sheet_section(id).is_some()).cloned();
    }
    None
}

pub(crate) fn collect_downstream_sheets_in_nav_order(doc: &ProjectDocument, source_id: &SheetId) -> Vec<SheetId> {
    let mut out = Vec::new();
    let ordered = doc
        .data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id));
    for cand_id in ordered {
        if cand_id != source_id && doc.upstream_dependencies(cand_id).contains(source_id) {
            out.push(cand_id.clone());
        }
    }
    out
}

fn resolve_family_command_sheet(doc: &ProjectDocument, explicit_sheet: Option<SheetId>) -> Result<(Option<SheetId>, bool), String> {
    if let Some(explicit) = explicit_sheet {
        if doc.sheet_section(&explicit).is_none() {
            return Err(format!("sheet `{}` not found", explicit.as_str()));
        }
        return Ok((Some(explicit), true));
    }
    Ok((doc.active_sheet_id.clone(), false))
}

pub(crate) fn execute_family_toggle(app: &mut UiApp) -> bool {
    app.toggle_family_pane()
}

pub(crate) fn execute_family_select_in_navigator(app: &mut UiApp, explicit_sheet: Option<SheetId>) -> Result<FamilySelectOutcome, String> {
    let target_id = {
        let doc = app.session.document();
        let (target_opt, _) = resolve_family_command_sheet(doc, explicit_sheet)?;
        let Some(target_id) = target_opt.or_else(|| doc.data_sheets.first().map(|s| s.id.clone())) else {
            return Ok(FamilySelectOutcome::Empty { navigator_open: app.nav.navigator_open });
        };
        target_id
    };

    app.nav.navigator_open = true;
    app.egui_views.leading_collapsed_rail = false;
    app.nav.search_query.clear();
    app.egui_views.leading_dock.search_draft.clear();
    app.egui_views.leading_dock.last_synced_query.clear();
    app.egui_views.leading_dock.kind_chip = crate::egui_shell::leading_dock::NavigatorKindChip::All;
    app.sync_views();

    let (family_ids, sections_to_expand, active_sheet_id) = {
        let doc = app.session.document();
        let mut family_ids: Vec<SheetId> = Vec::new();
        let mut push_unique = |id: SheetId| {
            if !family_ids.contains(&id) && doc.sheet_section(&id).is_some() {
                family_ids.push(id);
            }
        };
        push_unique(target_id.clone());
        let anchor = doc.family_anchor_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()).unwrap_or(&target_id);
        if anchor == &target_id || app.nav.family_nodes.iter().any(|node| node.sheet_id == target_id) {
            push_unique(anchor.clone());
            for node in &app.nav.family_nodes {
                push_unique(node.sheet_id.clone());
            }
        } else {
            for dep in doc.upstream_dependencies(&target_id) {
                push_unique(dep);
            }
            for down in crate::workspace_nav::collect_downstream_dependents(doc, &target_id) {
                push_unique(down);
            }
        }
        let sections_to_expand: Vec<_> = family_ids.iter().filter_map(|id| doc.sheet_section(id)).collect();
        (family_ids, sections_to_expand, doc.active_sheet_id.clone())
    };

    for sec in sections_to_expand {
        app.nav.collapsed_sections.retain(|s| *s != sec);
    }
    app.egui_views.leading_dock.selected_sheet_ids = family_ids.iter().cloned().collect();
    app.egui_views.leading_dock.selection_anchor_sheet_id = Some(target_id.clone());
    app.egui_views.leading_dock.last_synced_active_sheet_id = active_sheet_id;
    app.egui_views.leading_dock.request_scroll_to_sheet(target_id.clone());
    app.nav.active_pane = ActiveWorkspacePane::Navigator;
    app.sync_views();

    Ok(FamilySelectOutcome::Selected { target_id, selected_sheet_ids: family_ids })
}

pub(crate) fn execute_family_go_to_source(app: &mut UiApp, explicit_sheet: Option<SheetId>) -> Result<FamilyGoToSourceOutcome, String> {
    let doc = app.session.document();
    let (sheet_opt, explicit) = resolve_family_command_sheet(doc, explicit_sheet)?;
    let Some(sheet_id) = sheet_opt else {
        return Ok(FamilyGoToSourceOutcome::NoActiveSheet);
    };
    let Some(source_id) = resolve_source_sheet_for(doc, &sheet_id) else {
        if explicit {
            return Err(format!("sheet `{}` has no upstream source sheet", sheet_id.as_str()));
        }
        return Ok(FamilyGoToSourceOutcome::NoSource { sheet_id });
    };
    let prev_active = doc.active_sheet_id.clone();
    app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": source_id.as_str(), "mode": "family" })).map_err(|err| err.to_string())?;
    app.sync_split_after_sheet_select(prev_active.as_ref());
    app.sync_views();
    Ok(FamilyGoToSourceOutcome::Navigated { from_sheet_id: sheet_id, source_sheet_id: source_id })
}

pub(crate) fn execute_family_go_to_downstream(
    app: &mut UiApp,
    explicit_sheet: Option<SheetId>,
    target_override: Option<SheetId>,
) -> Result<FamilyGoToDownstreamOutcome, String> {
    let doc = app.session.document();
    let (sheet_opt, explicit) = resolve_family_command_sheet(doc, explicit_sheet)?;
    let Some(sheet_id) = sheet_opt else {
        return Ok(FamilyGoToDownstreamOutcome::NoActiveSheet);
    };
    let downstream = collect_downstream_sheets_in_nav_order(doc, &sheet_id);
    let downstream_count = downstream.len();
    let target = match target_override {
        Some(t) => {
            if doc.sheet_section(&t).is_none() {
                return Err(format!("downstream sheet `{}` not found", t.as_str()));
            }
            if !downstream.contains(&t) {
                return Err(format!("sheet `{}` is not directly downstream of `{}`", t.as_str(), sheet_id.as_str()));
            }
            t
        }
        None => match downstream.first() {
            Some(first) => first.clone(),
            None => {
                if explicit {
                    return Err(format!("sheet `{}` has no downstream sheets", sheet_id.as_str()));
                }
                return Ok(FamilyGoToDownstreamOutcome::NoDownstream { sheet_id });
            }
        },
    };
    let prev_active = doc.active_sheet_id.clone();
    app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": target.as_str(), "mode": "family" })).map_err(|err| err.to_string())?;
    app.sync_split_after_sheet_select(prev_active.as_ref());
    app.sync_views();
    Ok(FamilyGoToDownstreamOutcome::Navigated { from_sheet_id: sheet_id, downstream_sheet_id: target, downstream_count })
}
