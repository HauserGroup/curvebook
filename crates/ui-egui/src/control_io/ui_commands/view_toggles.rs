//! Workspace view toggles, setters, inspector openers, split-pane presets, brushing, and
//! family navigation commands.

use curvebook_doc::{ErrorCode, ProjectDocument, SheetFolderKind, SheetId};
use curvebook_engine::EngineError;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_tools::{GridCellCoord, PhysicalUnit};
use serde_json::{Value, json};

use crate::UiApp;
use crate::control_io::params::{
    opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_str_param, opt_usize_param, resolve_sheet_id_param,
    resolve_target_sheet_matching,
};
use crate::dialogs_canvas::ActiveInspector;
use crate::i18n::{locale_display_name, normalize_locale};
use crate::interaction::{UiInputEvent, ViewportMetrics, dispatch_ui_event};
use crate::theme::UiThemeMode;
use crate::workspace_nav::ActiveWorkspacePane;

pub(super) fn dispatch_ui_event_cmd(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let ev_val = params.get("event").unwrap_or(params);
    let event: UiInputEvent = serde_json::from_value(ev_val.clone()).map_err(|err| format!("invalid ui.event.dispatch payload: {err}"))?;
    let metrics: ViewportMetrics = if let Some(m) = params.get("metrics") {
        serde_json::from_value(m.clone()).map_err(|err| format!("invalid viewport metrics: {err}"))?
    } else {
        ViewportMetrics::default()
    };
    let outcome = dispatch_ui_event(app, event, metrics)?;
    serde_json::to_value(outcome).map_err(|err| format!("failed to serialize ui event outcome: {err}"))
}

pub(super) fn dispatch_ui_split_toggle(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let preset_opt = opt_non_empty_str_param(params, &["preset"])?;
    let mut enabled_opt = opt_bool_param(params, &["enabled"])?;
    let mut ratio_opt = opt_finite_f64_param(params, &["ratio"])?;
    let mut auto_pin_graph_opt = opt_bool_param(params, &["auto_pin_graph"])?;
    let mut primary_opt = opt_non_empty_str_param(params, &["primary_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?;
    let mut secondary_opt = opt_non_empty_str_param(params, &["secondary_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?;

    if let Some(preset_raw) = preset_opt {
        let doc = app.session.document();
        match preset_raw.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "toggle" => {}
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
                enabled_opt.get_or_insert(true);
                ratio_opt.get_or_insert(crate::dialogs_canvas::SplitWorkspaceState::DATA_GRAPH_DEFAULT_RATIO);
                auto_pin_graph_opt.get_or_insert(true);
                primary_opt.get_or_insert(ds);
                secondary_opt.get_or_insert(gs);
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
                enabled_opt.get_or_insert(true);
                ratio_opt.get_or_insert(0.5);
                auto_pin_graph_opt.get_or_insert(false);
                primary_opt.get_or_insert(ds);
                secondary_opt.get_or_insert(rs);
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
                    .or(app.split.primary_sheet_id.as_ref().filter(|id| ids.contains(id)))
                    .cloned()
                    .unwrap_or_else(|| ids[0].clone());
                let s = ids.iter().find(|id| *id != &p).cloned().unwrap_or_else(|| ids[1].clone());
                enabled_opt.get_or_insert(true);
                ratio_opt.get_or_insert(0.5);
                auto_pin_graph_opt.get_or_insert(false);
                primary_opt.get_or_insert(p);
                secondary_opt.get_or_insert(s);
            }
            other => return Err(format!("unknown split preset `{other}`; expected toggle, data_graph, data_results, or two_up")),
        }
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

    let doc = app.session.document().clone();
    let (primary, secondary) = if app.split.enabled {
        let (p, s) = app.split.materialize_sheets(&doc);
        let is_data_graph_pair =
            p.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()) && s.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some());
        if !is_swap && (auto_pin_graph_opt == Some(true) || (!was_enabled && is_data_graph_pair && auto_pin_graph_opt != Some(false))) {
            if ratio_opt.is_none() {
                app.split.set_ratio(crate::dialogs_canvas::SplitWorkspaceState::DATA_GRAPH_DEFAULT_RATIO);
            }
            if let Some(graph_id) = s.as_ref().filter(|id| doc.graph_sheet(id).is_some()) {
                app.split.inspector_target_sheet_id = Some(graph_id.clone());
                app.split.inspector_pinned = true;
                app.nav.inspector_open = true;
                app.egui_views.trailing_collapsed_rail = false;
            }
        } else if !is_swap && auto_pin_graph_opt == Some(false) {
            app.split.inspector_pinned = false;
            app.split.inspector_target_sheet_id = doc.active_sheet_id.clone();
        }
        if !is_swap {
            app.split.sync_pin_invariants(&doc);
        }
        (p, s)
    } else {
        app.split.sync_pin_invariants(&doc);
        app.split.resolve_sheets(&doc)
    };

    Ok(json!({
        "enabled": app.split.enabled,
        "ratio": app.split.ratio,
        "primary_sheet_id": primary.as_ref().map(SheetId::as_str),
        "secondary_sheet_id": secondary.as_ref().map(SheetId::as_str),
        "inspector_target_sheet_id": app.split.effective_inspector_target(&doc).map(SheetId::as_str),
        "inspector_pinned": app.split.inspector_pinned,
    }))
}

pub(super) fn dispatch_ui_brush_point(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    if opt_bool_param(params, &["clear"])? == Some(true) {
        app.clear_brush();
        return Ok(json!({ "brushed_cell": Value::Null }));
    }
    let sheet_id = resolve_target_sheet_matching(
        app.document(),
        params,
        &[],
        "data sheet",
        true,
        |d, id| d.data_sheet(id).is_some(),
        |d| d.data_sheets.first().map(|s| s.id.clone()),
    )?;
    let row = opt_usize_param(params, &["row"])?.unwrap_or(0);
    let col = opt_usize_param(params, &["col"])?.unwrap_or(0);
    let subcol = opt_usize_param(params, &["subcol"])?.unwrap_or(0);
    app.brush_from_grid_cell(&sheet_id, GridCellCoord::new(row, col, subcol));
    Ok(json!({ "brushed_cell": app.brushed_cell }))
}

pub(super) fn dispatch_ui_workspace_preset(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let raw = opt_non_empty_str_param(params, &["preset", "mode", "value"])?
        .ok_or_else(|| String::from("ui.workspace.preset requires `preset` (default | data_prep | modeling | publication | compact)"))?;
    let preset = crate::WorkspacePreset::from_name(raw)
        .ok_or_else(|| format!("unknown workspace preset `{raw}`; expected default, data_prep, modeling, publication, or compact"))?;
    app.apply_workspace_preset(preset);
    let prefs = app.workspace_layout_preferences();
    Ok(json!({
        "preset": preset.as_str(),
        "navigator_open": prefs.navigator_open,
        "family_open": prefs.family_open,
        "inspector_open": prefs.inspector_open,
        "leading_collapsed_rail": prefs.leading_collapsed_rail,
        "trailing_collapsed_rail": prefs.trailing_collapsed_rail,
        "leading_width_pt": prefs.leading_width_pt,
        "trailing_width_pt": prefs.trailing_width_pt,
    }))
}

pub(super) fn dispatch_ui_workspace_reset(app: &mut UiApp) -> Value {
    app.reset_workspace_layout();
    let prefs = app.workspace_layout_preferences();
    json!({
        "reset": true,
        "preset": crate::WorkspacePreset::Default.as_str(),
        "navigator_open": prefs.navigator_open,
        "family_open": prefs.family_open,
        "inspector_open": prefs.inspector_open,
        "leading_collapsed_rail": prefs.leading_collapsed_rail,
        "trailing_collapsed_rail": prefs.trailing_collapsed_rail,
        "leading_width_pt": prefs.leading_width_pt,
        "trailing_width_pt": prefs.trailing_width_pt,
    })
}

pub(crate) fn resolve_source_sheet_for(doc: &ProjectDocument, sheet_id: &SheetId) -> Option<SheetId> {
    let non_info_dep = || {
        doc.upstream_dependencies(sheet_id).into_iter().find(|id| doc.sheet_section(id).is_some_and(|sec| sec != curvebook_doc::SheetSection::Info))
    };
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

fn resolve_family_command_sheet(doc: &ProjectDocument, params: &Value) -> Result<(Option<SheetId>, bool), String> {
    if let Some(explicit) = resolve_sheet_id_param(params)? {
        if doc.sheet_section(&explicit).is_none() {
            return Err(format!("sheet `{}` not found", explicit.as_str()));
        }
        return Ok((Some(explicit), true));
    }
    Ok((doc.active_sheet_id.clone(), false))
}

pub(super) fn dispatch_ui_family_select_in_navigator(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let (target_opt, _) = resolve_family_command_sheet(&doc, params)?;
    let Some(target_id) = target_opt.or_else(|| doc.data_sheets.first().map(|s| s.id.clone())) else {
        return Ok(json!({ "navigator_open": app.nav.navigator_open, "selected_sheet_ids": [] }));
    };

    app.nav.navigator_open = true;
    app.egui_views.leading_collapsed_rail = false;
    app.nav.search_query.clear();
    app.egui_views.leading_dock.search_draft.clear();
    app.egui_views.leading_dock.last_synced_query.clear();
    app.egui_views.leading_dock.kind_chip = crate::egui_shell::leading_dock::NavigatorKindChip::All;
    app.sync_views();

    let mut family_ids: Vec<SheetId> = Vec::new();
    let mut push_unique = |id: SheetId| {
        if !family_ids.contains(&id) && doc.sheet_section(&id).is_some() {
            family_ids.push(id);
        }
    };
    push_unique(target_id.clone());
    let anchor = doc.family_anchor_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()).unwrap_or(&target_id);
    if anchor == &target_id || app.nav.family_nodes.iter().any(|node| node.sheet_id == target_id) {
        for node in &app.nav.family_nodes {
            push_unique(node.sheet_id.clone());
        }
    } else {
        for dep in doc.upstream_dependencies(&target_id) {
            push_unique(dep);
        }
        for down in crate::workspace_nav::collect_downstream_dependents(&doc, &target_id) {
            push_unique(down);
        }
    }

    for id in &family_ids {
        if let Some(sec) = doc.sheet_section(id) {
            app.nav.collapsed_sections.retain(|s| *s != sec);
        }
    }
    app.egui_views.leading_dock.selected_sheet_ids = family_ids.iter().cloned().collect();
    app.egui_views.leading_dock.selection_anchor_sheet_id = Some(target_id.clone());
    app.egui_views.leading_dock.last_synced_active_sheet_id = doc.active_sheet_id.clone();
    app.egui_views.leading_dock.scroll_to_sheet = Some(target_id.clone());
    app.nav.active_pane = ActiveWorkspacePane::Navigator;
    app.sync_views();

    let selected: Vec<&str> = family_ids.iter().map(SheetId::as_str).collect();
    Ok(json!({
        "navigator_open": true,
        "sheet_id": target_id.as_str(),
        "selected_sheet_ids": selected,
    }))
}

pub(super) fn dispatch_ui_family_go_to_source(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let (sheet_opt, explicit) = resolve_family_command_sheet(&doc, params)?;
    let Some(sheet_id) = sheet_opt else {
        return Ok(json!({ "navigated": false, "source_sheet_id": Value::Null }));
    };
    let Some(source_id) = resolve_source_sheet_for(&doc, &sheet_id) else {
        if explicit {
            return Err(format!("sheet `{}` has no upstream source sheet", sheet_id.as_str()));
        }
        return Ok(json!({ "navigated": false, "sheet_id": sheet_id.as_str(), "source_sheet_id": Value::Null }));
    };
    let mode = if doc.data_sheet(&source_id).is_some() { "navigator" } else { "family" };
    let prev_active = doc.active_sheet_id.clone();
    app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": source_id.as_str(), "mode": mode })).map_err(|err| err.to_string())?;
    app.sync_split_after_sheet_select(prev_active.as_ref());
    app.sync_views();
    Ok(json!({
        "navigated": true,
        "from_sheet_id": sheet_id.as_str(),
        "source_sheet_id": source_id.as_str(),
    }))
}

pub(super) fn dispatch_ui_family_go_to_downstream(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let doc = app.document().clone();
    let (sheet_opt, explicit) = resolve_family_command_sheet(&doc, params)?;
    let target_override =
        opt_non_empty_str_param(params, &["target_sheet_id", "downstream_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?;
    let Some(sheet_id) = sheet_opt else {
        return Ok(json!({ "navigated": false, "downstream_sheet_id": Value::Null }));
    };
    let downstream = collect_downstream_sheets_in_nav_order(&doc, &sheet_id);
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
                return Ok(json!({ "navigated": false, "sheet_id": sheet_id.as_str(), "downstream_sheet_id": Value::Null }));
            }
        },
    };
    let prev_active = doc.active_sheet_id.clone();
    app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": target.as_str(), "mode": "family" })).map_err(|err| err.to_string())?;
    app.sync_split_after_sheet_select(prev_active.as_ref());
    app.sync_views();
    Ok(json!({
        "navigated": true,
        "from_sheet_id": sheet_id.as_str(),
        "downstream_sheet_id": target.as_str(),
        "downstream_count": downstream.len(),
    }))
}

const PHYSICAL_UNITS: &[(PhysicalUnit, &str, &[&str])] = &[
    (PhysicalUnit::Millimeters, "mm", &["mm", "millimeters", "millimeter"]),
    (PhysicalUnit::Inches, "in", &["in", "inch", "inches"]),
    (PhysicalUnit::Points, "pt", &["pt", "points", "point"]),
];

const ACTIVE_PANES: &[(ActiveWorkspacePane, &str)] = &[
    (ActiveWorkspacePane::Navigator, "Navigator"),
    (ActiveWorkspacePane::FamilyStrip, "FamilyStrip"),
    (ActiveWorkspacePane::MainCanvasOrGrid, "MainCanvasOrGrid"),
    (ActiveWorkspacePane::Inspector, "Inspector"),
    (ActiveWorkspacePane::FloatingNotes, "FloatingNotes"),
];

const SHEET_FOLDER_KINDS: &[(SheetFolderKind, &str, &[&str])] = &[
    (SheetFolderKind::Data, "data", &["data"]),
    (SheetFolderKind::Info, "info", &["info"]),
    (SheetFolderKind::Results, "results", &["results", "analyses", "analysis"]),
    (SheetFolderKind::Graphs, "graphs", &["graphs", "graph"]),
    (SheetFolderKind::Layouts, "layouts", &["layouts", "layout"]),
];

const THEME_MODES: &[(UiThemeMode, &str, &[&str])] = &[
    (UiThemeMode::Light, "light", &["light"]),
    (UiThemeMode::Dark, "dark", &["dark"]),
    (UiThemeMode::HighContrast, "high_contrast", &["high_contrast", "highcontrast"]),
];

const SUPPORTED_LOCALE_PRIMARIES: &[&str] = &["en", "de", "es", "fr", "ja", "ko", "pt", "zh", "it", "nl", "pl", "ru", "tr", "da", "ar", "he", "iw"];

fn enum_canonical_name<T: Copy + PartialEq>(table: &[(T, &'static str, &[&str])], val: T) -> &'static str {
    table.iter().find_map(|(v, name, _)| (*v == val).then_some(*name)).unwrap_or("")
}

fn parse_enum_alias<T: Copy>(table: &[(T, &str, &[&str])], raw: &str) -> Option<T> {
    table.iter().find_map(|(v, _, aliases)| aliases.contains(&raw).then_some(*v))
}

pub(in crate::control_io) fn physical_unit_name(unit: PhysicalUnit) -> &'static str {
    enum_canonical_name(PHYSICAL_UNITS, unit)
}

pub(in crate::control_io) fn active_pane_name(pane: ActiveWorkspacePane) -> &'static str {
    ACTIVE_PANES.iter().find_map(|(p, name)| (*p == pane).then_some(*name)).unwrap_or("MainCanvasOrGrid")
}

fn sheet_folder_kind_name(folder: SheetFolderKind) -> &'static str {
    enum_canonical_name(SHEET_FOLDER_KINDS, folder)
}

pub(in crate::control_io) fn theme_mode_name(mode: UiThemeMode) -> &'static str {
    enum_canonical_name(THEME_MODES, mode)
}

pub(super) type UiToggleFn = fn(&mut UiApp, &Value) -> Result<Value, String>;

const fn graph_studio_tab_slug(tab: crate::egui_shell::trailing_studio::GraphStudioTab) -> &'static str {
    use crate::egui_shell::trailing_studio::GraphStudioTab;
    match tab {
        GraphStudioTab::Data => "data",
        GraphStudioTab::Axes => "axes",
        GraphStudioTab::Legends => "legends",
        GraphStudioTab::Annotations => "annotations",
        GraphStudioTab::Canvas => "canvas",
    }
}

const fn graph_axis_label(axis: u8) -> &'static str {
    match axis {
        0 => "X",
        2 => "Y2",
        _ => "Y",
    }
}

/// Open and focus the Graph Format Inspector drawer directly on `app`, expanding it if collapsed
/// and optionally targeting a specific graph sheet, tab, axis (`0=X, 1=Y, 2=Y2`), or series index.
pub(crate) fn open_graph_inspector_direct(
    app: &mut UiApp,
    sheet_id: Option<&SheetId>,
    tab: Option<crate::egui_shell::trailing_studio::GraphStudioTab>,
    axis: Option<u8>,
    series_index: Option<usize>,
) -> Result<Value, EngineError> {
    let tab_str = tab.map(graph_studio_tab_slug);
    let axis_str = axis.map(|a| match a {
        0 => "x",
        2 => "y2",
        _ => "y",
    });
    open_graph_inspector_impl(app, sheet_id, tab_str, axis_str, series_index).map_err(|msg| EngineError::with_code(ErrorCode::BadInput, msg))
}

fn open_graph_inspector_impl(
    app: &mut UiApp,
    sheet_id: Option<&SheetId>,
    tab_raw: Option<&str>,
    axis_raw: Option<&str>,
    series_index: Option<usize>,
) -> Result<Value, String> {
    let target_gid = {
        let doc = app.document();
        if let Some(sid) = sheet_id {
            if doc.graph_sheet(sid).is_none() {
                return Err(format!("graph sheet `{sid}` not found"));
            }
            sid.clone()
        } else if let Some(active) = doc.active_sheet_id.as_ref().filter(|id| doc.graph_sheet(id).is_some()) {
            active.clone()
        } else if let Some(insp) = app.split.effective_inspector_target(doc).filter(|id| doc.graph_sheet(id).is_some()) {
            insp.clone()
        } else if let Some(first) = doc.graph_sheets.first() {
            first.id.clone()
        } else {
            return Err(String::from("no graph sheet available to inspect"));
        }
    };

    let parsed_axis: Option<u8> = match axis_raw {
        None => None,
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "x" => Some(0),
            "y" => Some(1),
            "y2" => Some(2),
            other => return Err(format!("unsupported axis `{other}`; expected x, y, or y2")),
        },
    };

    let parsed_tab: Option<&'static str> = match tab_raw {
        None => {
            if parsed_axis.is_some() {
                Some("axes")
            } else if series_index.is_some() {
                Some("data")
            } else {
                None
            }
        }
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "data" => Some("data"),
            "axes" => Some("axes"),
            "legends" | "legend" => Some("legends"),
            "annotations" | "annotation" => Some("annotations"),
            "canvas" => Some("canvas"),
            other => return Err(format!("unsupported tab `{other}`; expected data, axes, legends, annotations, or canvas")),
        },
    };

    let series_len = app.document().graph_sheet(&target_gid).map_or(0, |gs| gs.spec.series.len());
    let clamped_series = series_index.map(|idx| if series_len == 0 { 0 } else { idx.min(series_len.saturating_sub(1)) });

    if app.document().active_sheet_id.as_ref() != Some(&target_gid) {
        if app.split.enabled && app.split.inspector_pinned {
            app.split.inspector_target_sheet_id = Some(target_gid.clone());
        } else {
            app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": target_gid.as_str() })).map_err(|err| err.to_string())?;
            if app.split.enabled {
                app.split.inspector_target_sheet_id = Some(target_gid.clone());
            }
        }
    }

    // Clear point drill-back brush so the Graph Inspector surface is shown immediately.
    app.brushed_cell = None;
    app.brushed_points.clear();
    app.nav.inspector_open = true;
    app.nav.active_pane = ActiveWorkspacePane::Inspector;
    app.canvas_dialogs.active_inspector = ActiveInspector::GraphInspector;

    let (active_tab_slug, active_axis_label, active_series_idx) = {
        use crate::egui_shell::trailing_studio::GraphStudioTab;
        app.egui_views.trailing_collapsed_rail = false;
        app.egui_views.trailing_studio.graph_inspector.active_popup = None;
        if let Some(tab_slug) = parsed_tab {
            app.egui_views.trailing_studio.graph_tab = match tab_slug {
                "axes" => GraphStudioTab::Axes,
                "legends" => GraphStudioTab::Legends,
                "annotations" => GraphStudioTab::Annotations,
                "canvas" => GraphStudioTab::Canvas,
                _ => GraphStudioTab::Data,
            };
        }
        if let Some(ax) = parsed_axis {
            app.egui_views.trailing_studio.graph_axis_target = ax;
        }
        if let Some(s_idx) = clamped_series {
            app.egui_views.trailing_studio.graph_series_index = s_idx;
            app.egui_views.trailing_studio.graph_inspector.apply_all_series = false;
        } else if series_len > 0 && app.egui_views.trailing_studio.graph_series_index >= series_len {
            app.egui_views.trailing_studio.graph_series_index = 0;
        }
        (
            graph_studio_tab_slug(app.egui_views.trailing_studio.graph_tab),
            graph_axis_label(app.egui_views.trailing_studio.graph_axis_target),
            app.egui_views.trailing_studio.graph_series_index,
        )
    };

    Ok(json!({
        "inspector_open": true,
        "sheet_id": target_gid.as_str(),
        "tab": active_tab_slug,
        "axis": active_axis_label,
        "series_index": active_series_idx,
    }))
}

fn handle_ui_inspector_open(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let sheet_id = opt_non_empty_str_param(params, &["sheet_id"])?.map(SheetId::new);
    let tab_raw = opt_non_empty_str_param(params, &["tab"])?;
    let axis_raw = opt_non_empty_str_param(params, &["axis", "target_axis"])?;
    let series_index = opt_usize_param(params, &["series_index"])?;
    open_graph_inspector_impl(app, sheet_id.as_ref(), tab_raw, axis_raw, series_index)
}

fn handle_ui_inspector_open_axes(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let sheet_id = opt_non_empty_str_param(params, &["sheet_id"])?.map(SheetId::new);
    let axis_raw = opt_non_empty_str_param(params, &["axis", "target_axis"])?;
    open_graph_inspector_impl(app, sheet_id.as_ref(), Some("axes"), axis_raw, None)
}

fn step_canvas_zoom(app: &mut UiApp, factor: f64) -> Result<Value, String> {
    let next = crate::egui_shell::canvas_view::step_focused_manual_zoom(app, factor);
    Ok(json!({ "zoom": next, "fit": false }))
}

const UI_TOGGLE_AND_SETTER_SPECS: &[(&str, UiToggleFn)] = &[
    ("ui.navigator.toggle", |a, _| Ok(json!({ "navigator_open": a.toggle_navigator_pane() }))),
    ("ui.inspector.toggle", |a, _| Ok(json!({ "inspector_open": a.toggle_inspector_pane() }))),
    ("ui.inspector.open", handle_ui_inspector_open),
    ("ui.inspector.openAxes", handle_ui_inspector_open_axes),
    ("ui.family.toggle", |a, _| Ok(json!({ "family_open": a.toggle_family_pane() }))),
    ("ui.zoom.in", |a, _| step_canvas_zoom(a, 1.25)),
    ("ui.zoom.out", |a, _| step_canvas_zoom(a, 1.0 / 1.25)),
    ("ui.zoom.fitSheet", |a, _| {
        crate::egui_shell::canvas_view::reset_focused_zoom_to_fit(a);
        Ok(json!({ "zoom": a.canvas_dialogs.canvas.zoom, "fit": true }))
    }),
    ("ui.gridOverlay.toggle", |a, p| {
        if let Some(spacing) = opt_finite_f64_param(p, &["spacing_pt"])? {
            if spacing <= 1.0 || spacing > 200.0 {
                return Err(String::from("`spacing_pt` must be in (1.0, 200.0]"));
            }
            a.canvas_dialogs.grid_overlay_spacing_pt = spacing;
        }
        a.canvas_dialogs.grid_overlay_visible = opt_bool_param(p, &["visible"])?.unwrap_or(!a.canvas_dialogs.grid_overlay_visible);
        Ok(json!({ "grid_overlay_visible": a.canvas_dialogs.grid_overlay_visible, "spacing_pt": a.canvas_dialogs.grid_overlay_spacing_pt }))
    }),
    ("ui.view.rowTitles.toggle", |a, p| {
        let explicit = opt_bool_param(p, &["collapsed"])?;
        let fallback = a.egui_views.column_grid.row_titles_collapsed;
        let next = explicit.unwrap_or(!a.grid.row_titles_collapsed_override.unwrap_or(fallback));
        a.grid.row_titles_collapsed_override = Some(next);
        a.egui_views.column_grid.row_titles_collapsed = next;
        Ok(json!({ "row_titles_collapsed": next, "row_titles_expanded": !next }))
    }),
    ("ui.rulers.toggle", |a, p| {
        let unit_override = opt_non_empty_str_param(p, &["unit"])?
            .map(|raw| {
                let norm = raw.to_ascii_lowercase();
                parse_enum_alias(PHYSICAL_UNITS, &norm).ok_or_else(|| format!("unsupported ruler unit `{norm}`; expected pt, in, or mm"))
            })
            .transpose()?;
        let visible_override = opt_bool_param(p, &["visible"])?;
        if let Some(unit) = unit_override {
            a.canvas_dialogs.ruler_unit = unit;
        }
        a.canvas_dialogs.rulers_visible = visible_override.unwrap_or(!a.canvas_dialogs.rulers_visible);
        Ok(json!({ "rulers_visible": a.canvas_dialogs.rulers_visible, "unit": physical_unit_name(a.canvas_dialogs.ruler_unit) }))
    }),
    ("ui.gallery.toggle", |a, p| {
        if let Some(folder_val) = p.get("folder") {
            let folder =
                match folder_val {
                    Value::Null => None,
                    Value::String(raw) => {
                        let norm = raw.trim().to_ascii_lowercase();
                        if norm.is_empty() || norm == "all" {
                            None
                        } else {
                            Some(parse_enum_alias(SHEET_FOLDER_KINDS, &norm).ok_or_else(|| {
                                format!("unsupported gallery folder `{norm}`; expected data, info, results, graphs, layouts, or all")
                            })?)
                        }
                    }
                    other => return Err(format!("ui.gallery.toggle 'folder' must be a string, got {other}")),
                };
            a.nav.set_gallery_filter(folder, a.session.document());
        } else {
            a.nav.sync_gallery(a.session.document());
        }
        match opt_bool_param(p, &["open"])? {
            None => {
                let _ = a.nav.toggle_gallery();
            }
            Some(explicit) => a.nav.gallery.open = explicit,
        }
        Ok(json!({
            "gallery_open": a.nav.gallery.open,
            "filter_folder": a.nav.gallery.filter_folder.map(sheet_folder_kind_name),
            "card_count": a.nav.gallery.cards.len(),
        }))
    }),
    ("ui.pane.cycle", |a, p| {
        let reverse = opt_bool_param(p, &["reverse"])?.unwrap_or(false);
        Ok(json!({ "active_pane": active_pane_name(a.cycle_focus_pane(reverse)), "reverse": reverse }))
    }),
    ("ui.previewFilter.set", |a, p| {
        let raw = opt_non_empty_str_param(p, &["filter"])?.ok_or_else(|| String::from("missing non-empty `filter` string"))?;
        a.preview_filter = CanvasPreviewFilter::from_name(raw).ok_or_else(|| format!("unknown preview filter `{raw}`"))?;
        Ok(json!({ "preview_filter": a.preview_filter.as_str() }))
    }),
    ("ui.locale.set", |a, p| {
        let raw = opt_non_empty_str_param(p, &["locale"])?.ok_or_else(|| String::from("ui.locale.set requires non-empty string 'locale'"))?;
        let lower = raw.replace('_', "-").to_ascii_lowercase();
        if !SUPPORTED_LOCALE_PRIMARIES.contains(&lower.split('-').next().unwrap_or("")) {
            return Err(format!(
                "unsupported locale `{raw}`; expected one of en, de, es, fr, ja, ko, pt-BR, zh-CN, zh-TW, it, nl, pl, ru, tr, da, ar, he"
            ));
        }
        a.set_locale(normalize_locale(raw));
        Ok(json!({
            "locale": a.locale,
            "display_name": locale_display_name(&a.locale),
            "decimal_separator": a.locale_preset.decimal_separator.to_string(),
            "csv_delimiter": a.locale_preset.csv_delimiter.to_string(),
        }))
    }),
    ("ui.theme.set", |a, p| {
        let raw = opt_non_empty_str_param(p, &["mode", "theme"])?
            .ok_or_else(|| String::from("ui.theme.set requires non-empty 'mode' (light | dark | high_contrast)"))?;
        let norm = raw.replace(['-', ' '], "_").to_ascii_lowercase();
        let mode =
            parse_enum_alias(THEME_MODES, &norm).ok_or_else(|| format!("unsupported theme mode `{norm}`; expected light, dark, or high_contrast"))?;
        a.set_theme_mode(mode);
        Ok(json!({ "mode": theme_mode_name(a.theme.mode), "wcag_aa": a.theme.meets_wcag_aa() }))
    }),
    ("ui.shortcut.set", |a, p| {
        let cmd_id = opt_non_empty_str_param(p, &["command_id", "id"])?
            .ok_or_else(|| String::from("ui.shortcut.set requires non-empty string 'command_id'"))?;
        let shortcut = opt_str_param(p, &["shortcut", "combo"])?.ok_or_else(|| String::from("ui.shortcut.set requires string 'shortcut'"))?;
        a.shortcuts.set_shortcut(cmd_id, shortcut)?;
        a.canvas_dialogs.command_palette.sync_shortcuts(&a.shortcuts);
        Ok(json!({ "command_id": cmd_id, "shortcut": a.shortcuts.active_combo(cmd_id).unwrap_or("") }))
    }),
    ("ui.shortcut.reset", |a, p| {
        if let Some(cmd_id) = opt_non_empty_str_param(p, &["command_id", "id"])? {
            a.shortcuts.reset_shortcut(cmd_id)?;
            a.canvas_dialogs.command_palette.sync_shortcuts(&a.shortcuts);
            Ok(json!({ "command_id": cmd_id, "shortcut": a.shortcuts.active_combo(cmd_id).unwrap_or(""), "reset_all": false }))
        } else {
            a.shortcuts.reset_all();
            a.canvas_dialogs.command_palette.sync_shortcuts(&a.shortcuts);
            Ok(json!({ "reset_all": true }))
        }
    }),
];

pub(super) fn lookup_ui_toggle_or_setter(command_id: &str) -> Option<UiToggleFn> {
    UI_TOGGLE_AND_SETTER_SPECS.iter().find_map(|(id, run)| (*id == command_id).then_some(*run))
}
