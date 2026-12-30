//! Workspace view toggles, setters, inspector openers, split-pane presets, brushing, and
//! family navigation commands (thin JSON adapters over `egui_shell::intents` executors).

use curvebook_doc::{ErrorCode, SheetFolderKind, SheetId};
use curvebook_engine::EngineError;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_tools::{GridCellCoord, PhysicalUnit};
use serde_json::{Value, json};

use crate::UiApp;
use crate::control_io::ControlCallError;
use crate::control_io::params::{
    bad_input_pointer_err, first_non_null_key, has_non_null_key, opt_bool_param, opt_finite_f64_param, opt_non_empty_str_param, opt_str_param,
    opt_usize_param, reject_unknown_keys, reject_unknown_keys_in_object, resolve_sheet_id_param, resolve_target_sheet_matching,
};
use crate::dialogs_canvas::ActiveInspector;
use crate::egui_shell::intents::{
    FamilyGoToDownstreamOutcome, FamilyGoToSourceOutcome, FamilySelectOutcome, SplitToggleRequest, apply_brush_point, apply_clear_brush,
    apply_locale, apply_preview_filter, apply_theme_mode, apply_workspace_preset, execute_family_go_to_downstream, execute_family_go_to_source,
    execute_family_select_in_navigator, execute_family_toggle, execute_split_toggle, reset_workspace_layout,
};
pub(crate) use crate::egui_shell::intents::{collect_downstream_sheets_in_nav_order, resolve_source_sheet_for};
use crate::i18n::{locale_display_name, normalize_locale};
use crate::interaction::{UiInputEvent, ViewportMetrics, dispatch_ui_event};
use crate::theme::UiThemeMode;
use crate::workspace_nav::ActiveWorkspacePane;

const BARE_UI_EVENT_ALLOWED_KEYS: &[&str] =
    &["PointerDown", "PointerMove", "PointerUp", "DoubleClick", "WheelZoom", "PinchZoom", "InertialPan", "KeyDown", "TextInput", "metrics"];

pub(super) fn dispatch_ui_event_cmd(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    if params.get("event").is_some() {
        reject_unknown_keys(params, "ui.event.dispatch", &["event", "metrics"])?;
    } else {
        reject_unknown_keys(params, "ui.event.dispatch", BARE_UI_EVENT_ALLOWED_KEYS)?;
    }
    if let Some(m) = params.get("metrics").filter(|v| !v.is_null()) {
        let Some(obj) = m.as_object() else {
            return Err(bad_input_pointer_err("/metrics", "ui.event.dispatch `metrics` must be a JSON object").into());
        };
        reject_unknown_keys_in_object(obj, "ui.event.dispatch", "/metrics", &["logical_width", "logical_height", "scale_factor"])?;
    }
    let ev_val = params.get("event").unwrap_or(params);
    let event: UiInputEvent = serde_json::from_value(ev_val.clone()).map_err(|err| format!("invalid ui.event.dispatch payload: {err}"))?;
    let metrics: ViewportMetrics = if let Some(m) = params.get("metrics").filter(|v| !v.is_null()) {
        serde_json::from_value(m.clone()).map_err(|err| format!("invalid viewport metrics: {err}"))?
    } else {
        ViewportMetrics::default()
    };
    let outcome = dispatch_ui_event(app, event, metrics)?;
    serde_json::to_value(outcome).map_err(|err| ControlCallError::from(format!("failed to serialize ui event outcome: {err}")))
}

pub(super) fn dispatch_ui_split_toggle(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let req = SplitToggleRequest {
        preset: opt_non_empty_str_param(params, &["preset"])?.map(str::to_owned),
        enabled: opt_bool_param(params, &["enabled"])?,
        ratio: opt_finite_f64_param(params, &["ratio"])?,
        auto_pin_graph: opt_bool_param(params, &["auto_pin_graph"])?,
        primary_sheet_id: opt_non_empty_str_param(params, &["primary_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?,
        secondary_sheet_id: opt_non_empty_str_param(params, &["secondary_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?,
    };
    let out = execute_split_toggle(app, req)?;
    Ok(json!({
        "enabled": out.enabled,
        "ratio": out.ratio,
        "primary_sheet_id": out.primary_sheet_id.as_ref().map(SheetId::as_str),
        "secondary_sheet_id": out.secondary_sheet_id.as_ref().map(SheetId::as_str),
        "inspector_target_sheet_id": out.inspector_target_sheet_id.as_ref().map(SheetId::as_str),
        "inspector_pinned": out.inspector_pinned,
    }))
}

pub(super) fn dispatch_ui_brush_point(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    if opt_bool_param(params, &["clear"])? == Some(true) {
        if let Some(conflict) = first_non_null_key(params, &["sheet_id", "sheetId", "row", "col", "subcol"]) {
            return Err(
                bad_input_pointer_err(format!("/{conflict}"), format!("ui.brush.point cannot combine `clear: true` with `{conflict}`")).into()
            );
        }
        apply_clear_brush(app);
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
    apply_brush_point(app, &sheet_id, GridCellCoord::new(row, col, subcol));
    Ok(json!({ "brushed_cell": app.brushed_cell }))
}

fn workspace_layout_json(preset_name: &str, prefs: crate::WorkspaceLayoutPreferences, include_reset: bool) -> Value {
    let mut map = serde_json::Map::new();
    if include_reset {
        map.insert(String::from("reset"), json!(true));
    }
    map.insert(String::from("preset"), json!(preset_name));
    map.insert(String::from("navigator_open"), json!(prefs.navigator_open));
    map.insert(String::from("family_open"), json!(prefs.family_open));
    map.insert(String::from("inspector_open"), json!(prefs.inspector_open));
    map.insert(String::from("leading_collapsed_rail"), json!(prefs.leading_collapsed_rail));
    map.insert(String::from("trailing_collapsed_rail"), json!(prefs.trailing_collapsed_rail));
    map.insert(String::from("leading_width_pt"), json!(prefs.leading_width_pt));
    map.insert(String::from("trailing_width_pt"), json!(prefs.trailing_width_pt));
    map.insert(String::from("nav_split_fraction"), json!(prefs.nav_split_fraction));
    Value::Object(map)
}

pub(super) fn dispatch_ui_workspace_preset(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let keys = ["preset", "mode", "value"];
    let present: Vec<&str> = keys.iter().copied().filter(|k| has_non_null_key(params, k)).collect();
    if present.len() > 1 {
        return Err(bad_input_pointer_err(
            format!("/{}", present[1]),
            format!("ui.workspace.preset cannot combine `{}` with `{}`", present[0], present[1]),
        )
        .into());
    }
    let raw = opt_non_empty_str_param(params, &keys)?
        .ok_or_else(|| String::from("ui.workspace.preset requires `preset` (default | data_prep | modeling | publication | compact)"))?;
    let preset = crate::WorkspacePreset::from_name(raw)
        .ok_or_else(|| format!("unknown workspace preset `{raw}`; expected default, data_prep, modeling, publication, or compact"))?;
    let prefs = apply_workspace_preset(app, preset);
    Ok(workspace_layout_json(preset.as_str(), prefs, false))
}

pub(super) fn dispatch_ui_workspace_reset(app: &mut UiApp) -> Value {
    let prefs = reset_workspace_layout(app);
    workspace_layout_json(crate::WorkspacePreset::Default.as_str(), prefs, true)
}

pub(super) fn dispatch_ui_family_select_in_navigator(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let explicit = resolve_sheet_id_param(params)?;
    match execute_family_select_in_navigator(app, explicit)? {
        FamilySelectOutcome::Empty { navigator_open } => Ok(json!({ "navigator_open": navigator_open, "selected_sheet_ids": [] })),
        FamilySelectOutcome::Selected { target_id, selected_sheet_ids } => {
            let selected: Vec<&str> = selected_sheet_ids.iter().map(SheetId::as_str).collect();
            Ok(json!({
                "navigator_open": true,
                "sheet_id": target_id.as_str(),
                "selected_sheet_ids": selected,
            }))
        }
    }
}

pub(super) fn dispatch_ui_family_go_to_source(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let explicit = resolve_sheet_id_param(params)?;
    match execute_family_go_to_source(app, explicit)? {
        FamilyGoToSourceOutcome::NoActiveSheet => Ok(json!({ "navigated": false, "source_sheet_id": Value::Null })),
        FamilyGoToSourceOutcome::NoSource { sheet_id } => {
            Ok(json!({ "navigated": false, "sheet_id": sheet_id.as_str(), "source_sheet_id": Value::Null }))
        }
        FamilyGoToSourceOutcome::Navigated { from_sheet_id, source_sheet_id } => Ok(json!({
            "navigated": true,
            "from_sheet_id": from_sheet_id.as_str(),
            "source_sheet_id": source_sheet_id.as_str(),
        })),
    }
}

pub(super) fn dispatch_ui_family_go_to_downstream(app: &mut UiApp, params: &Value) -> Result<Value, String> {
    let explicit = resolve_sheet_id_param(params)?;
    let target_override =
        opt_non_empty_str_param(params, &["target_sheet_id", "downstream_sheet_id"])?.map(SheetId::try_new).transpose().map_err(|e| e.to_string())?;
    match execute_family_go_to_downstream(app, explicit, target_override)? {
        FamilyGoToDownstreamOutcome::NoActiveSheet => Ok(json!({ "navigated": false, "downstream_sheet_id": Value::Null })),
        FamilyGoToDownstreamOutcome::NoDownstream { sheet_id } => {
            Ok(json!({ "navigated": false, "sheet_id": sheet_id.as_str(), "downstream_sheet_id": Value::Null }))
        }
        FamilyGoToDownstreamOutcome::Navigated { from_sheet_id, downstream_sheet_id, downstream_count } => Ok(json!({
            "navigated": true,
            "from_sheet_id": from_sheet_id.as_str(),
            "downstream_sheet_id": downstream_sheet_id.as_str(),
            "downstream_count": downstream_count,
        })),
    }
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

pub(super) type UiToggleFn = fn(&mut UiApp, &Value) -> Result<Value, ControlCallError>;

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
    let validated_series = match series_index {
        None => None,
        Some(idx) if idx < series_len => Some(idx),
        Some(idx) => {
            return Err(format!("`series_index` {idx} out of range (graph has {series_len} series)"));
        }
    };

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
        if let Some(s_idx) = validated_series {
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

fn handle_ui_inspector_open(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    if has_non_null_key(params, "axis") && has_non_null_key(params, "target_axis") {
        return Err(bad_input_pointer_err("/target_axis", "ui.inspector.open cannot specify both `axis` and `target_axis`").into());
    }
    let sheet_id = resolve_sheet_id_param(params)?;
    let tab_raw = opt_non_empty_str_param(params, &["tab"])?;
    let axis_raw = opt_non_empty_str_param(params, &["axis", "target_axis"])?;
    let series_index = opt_usize_param(params, &["series_index"])?;
    open_graph_inspector_impl(app, sheet_id.as_ref(), tab_raw, axis_raw, series_index).map_err(|msg| {
        if msg.starts_with("`series_index`") { bad_input_pointer_err("/series_index", msg).into() } else { ControlCallError::from(msg) }
    })
}

fn handle_ui_inspector_open_axes(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    if has_non_null_key(params, "axis") && has_non_null_key(params, "target_axis") {
        return Err(bad_input_pointer_err("/target_axis", "ui.inspector.openAxes cannot specify both `axis` and `target_axis`").into());
    }
    let sheet_id = resolve_sheet_id_param(params)?;
    let axis_raw = opt_non_empty_str_param(params, &["axis", "target_axis"])?;
    open_graph_inspector_impl(app, sheet_id.as_ref(), Some("axes"), axis_raw, None).map_err(ControlCallError::from)
}

fn handle_ui_layout_composer_open(app: &mut UiApp, params: &Value) -> Result<Value, ControlCallError> {
    let explicit_id = opt_non_empty_str_param(params, &["sheet_id", "sheetId", "layout_sheet_id"])?.map(SheetId::new);
    let target_lid = {
        let doc = app.document();
        if let Some(sid) = explicit_id {
            if doc.layout_sheet(&sid).is_none() {
                return Err(format!("layout sheet `{sid}` not found").into());
            }
            sid
        } else if let Some(active) = doc.active_sheet_id.as_ref().filter(|id| doc.layout_sheet(id).is_some()) {
            active.clone()
        } else if let Some(insp) = app.split.effective_inspector_target(doc).filter(|id| doc.layout_sheet(id).is_some()) {
            insp.clone()
        } else if let Some(first) = doc.layout_sheets.first() {
            first.id.clone()
        } else {
            return Err(ControlCallError::from("no layout sheet available to inspect"));
        }
    };

    if app.document().active_sheet_id.as_ref() != Some(&target_lid) {
        if app.shell.split.enabled && (app.shell.split.inspector_pinned || app.shell.split.contains_sheet(&target_lid)) {
            app.shell.split.inspector_pinned = true;
            app.shell.split.inspector_target_sheet_id = Some(target_lid.clone());
            app.shell.split.sync_pin_invariants(app.session.document());
        } else {
            let prev_active = app.document().active_sheet_id.clone();
            app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": target_lid.as_str() }))?;
            app.sync_split_after_sheet_select(prev_active.as_ref());
        }
    }

    if let Some(ls) = app.document().layout_sheet(&target_lid).cloned() {
        app.canvas_dialogs.page_layout.sync_from_layout(&ls);
    }
    app.brushed_cell = None;
    app.brushed_points.clear();
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.egui_views.trailing_studio.layout.section_page_open = true;
    app.nav.active_pane = ActiveWorkspacePane::Inspector;
    app.canvas_dialogs.active_inspector = ActiveInspector::PageLayout;

    Ok(json!({
        "inspector_open": true,
        "surface": "PageLayoutComposer",
        "sheet_id": target_lid.as_str(),
    }))
}

fn step_canvas_zoom(app: &mut UiApp, factor: f64) -> Result<Value, ControlCallError> {
    let next = crate::egui_shell::canvas_view::step_focused_manual_zoom(app, factor);
    Ok(json!({ "zoom": next, "fit": false }))
}

/// Toggle or set the Row Titles collapsed state on the active data sheet.
///
/// On unfrozen data tables with persisted `row_titles_expanded` (`XY`, `Column`, `Survival`,
/// `MultipleVariables`, `Nested`), executes `table.setRowTitlesExpanded` and clears any transient
/// `row_titles_collapsed_override`. On frozen or structural-row-title tables (`Grouped`,
/// `Contingency`, `PartsOfWhole`) or when no data sheet is active, updates the transient view
/// override only.
pub(crate) fn apply_row_titles_collapsed(app: &mut UiApp, explicit_collapsed: Option<bool>) -> Result<bool, EngineError> {
    let fallback = app.egui_views.column_grid.row_titles_collapsed;
    let next_collapsed = explicit_collapsed.unwrap_or(!app.grid.row_titles_collapsed_override.unwrap_or(fallback));

    let persist_sheet_id = {
        let doc = app.session.document();
        doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).and_then(|ds| {
            let supports_persisted = matches!(
                ds.archetype,
                curvebook_doc::TableArchetype::Xy(_)
                    | curvebook_doc::TableArchetype::Column(_)
                    | curvebook_doc::TableArchetype::Survival(_)
                    | curvebook_doc::TableArchetype::MultipleVariables(_)
                    | curvebook_doc::TableArchetype::Nested(_)
            );
            (!ds.frozen && supports_persisted).then(|| ds.id.clone())
        })
    };

    if let Some(sheet_id) = persist_sheet_id {
        let _ = app.execute_session_ui_cmd("table.setRowTitlesExpanded", json!({ "sheet_id": sheet_id.as_str(), "expanded": !next_collapsed }))?;
        app.grid.row_titles_collapsed_override = None;
        app.egui_views.column_grid.row_titles_collapsed = next_collapsed;
    } else {
        app.grid.row_titles_collapsed_override = Some(next_collapsed);
        app.egui_views.column_grid.row_titles_collapsed = next_collapsed;
    }
    Ok(next_collapsed)
}

const UI_TOGGLE_AND_SETTER_SPECS: &[(&str, &[&str], UiToggleFn)] = &[
    ("ui.navigator.toggle", &[], |a, _| Ok(json!({ "navigator_open": a.toggle_navigator_pane() }))),
    ("ui.inspector.toggle", &[], |a, _| Ok(json!({ "inspector_open": a.toggle_inspector_pane() }))),
    ("ui.inspector.open", &["sheet_id", "sheetId", "tab", "axis", "target_axis", "series_index"], handle_ui_inspector_open),
    ("ui.inspector.openAxes", &["sheet_id", "sheetId", "axis", "target_axis"], handle_ui_inspector_open_axes),
    ("ui.layout.composer.open", &["sheet_id", "sheetId", "layout_sheet_id"], handle_ui_layout_composer_open),
    ("ui.family.toggle", &[], |a, _| Ok(json!({ "family_open": execute_family_toggle(a) }))),
    ("ui.zoom.in", &[], |a, _| step_canvas_zoom(a, 1.25)),
    ("ui.zoom.out", &[], |a, _| step_canvas_zoom(a, 1.0 / 1.25)),
    ("ui.zoom.fitSheet", &[], |a, _| {
        crate::egui_shell::canvas_view::reset_focused_zoom_to_fit(a);
        Ok(json!({ "zoom": a.canvas_dialogs.canvas.zoom, "fit": true }))
    }),
    ("view.zoomActualSize", &[], |a, _| {
        let (zoom, screen_ppi) = crate::egui_shell::canvas_view::apply_focused_actual_print_size_zoom(a);
        Ok(json!({ "zoom": zoom, "fit": false, "screen_ppi": screen_ppi }))
    }),
    ("ui.gridOverlay.toggle", &["visible", "spacing_pt"], |a, p| {
        if let Some(spacing) = opt_finite_f64_param(p, &["spacing_pt"])? {
            if spacing <= 1.0 || spacing > 200.0 {
                return Err(bad_input_pointer_err("/spacing_pt", "`spacing_pt` must be in (1.0, 200.0]").into());
            }
            a.canvas_dialogs.grid_overlay_spacing_pt = spacing;
        }
        a.canvas_dialogs.grid_overlay_visible = opt_bool_param(p, &["visible"])?.unwrap_or(!a.canvas_dialogs.grid_overlay_visible);
        Ok(json!({ "grid_overlay_visible": a.canvas_dialogs.grid_overlay_visible, "spacing_pt": a.canvas_dialogs.grid_overlay_spacing_pt }))
    }),
    ("ui.view.rowTitles.toggle", &["collapsed"], |a, p| {
        let explicit = opt_bool_param(p, &["collapsed"])?;
        let next = apply_row_titles_collapsed(a, explicit).map_err(|err| err.to_string())?;
        Ok(json!({ "row_titles_collapsed": next, "row_titles_expanded": !next }))
    }),
    ("ui.rulers.toggle", &["unit", "visible"], |a, p| {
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
    ("ui.gallery.toggle", &["folder", "open"], |a, p| {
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
                    other => return Err(format!("ui.gallery.toggle 'folder' must be a string, got {other}").into()),
                };
            a.shell.nav.set_gallery_filter(folder, a.session.document());
        } else {
            a.shell.nav.sync_gallery(a.session.document());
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
    ("ui.pane.cycle", &["reverse"], |a, p| {
        let reverse = opt_bool_param(p, &["reverse"])?.unwrap_or(false);
        Ok(json!({ "active_pane": active_pane_name(a.cycle_focus_pane(reverse)), "reverse": reverse }))
    }),
    ("ui.previewFilter.set", &["filter"], |a, p| {
        let raw = opt_non_empty_str_param(p, &["filter"])?.ok_or_else(|| String::from("missing non-empty `filter` string"))?;
        let filter = CanvasPreviewFilter::from_name(raw).ok_or_else(|| format!("unknown preview filter `{raw}`"))?;
        apply_preview_filter(a, filter);
        Ok(json!({ "preview_filter": a.preview_filter.as_str() }))
    }),
    ("ui.locale.set", &["locale"], |a, p| {
        let raw = opt_non_empty_str_param(p, &["locale"])?.ok_or_else(|| String::from("ui.locale.set requires non-empty string 'locale'"))?;
        let lower = raw.replace('_', "-").to_ascii_lowercase();
        if !SUPPORTED_LOCALE_PRIMARIES.contains(&lower.split('-').next().unwrap_or("")) {
            return Err(format!(
                "unsupported locale `{raw}`; expected one of en, de, es, fr, ja, ko, pt-BR, zh-CN, zh-TW, it, nl, pl, ru, tr, da, ar, he"
            )
            .into());
        }
        apply_locale(a, normalize_locale(raw));
        Ok(json!({
            "locale": a.locale,
            "display_name": locale_display_name(&a.locale),
            "decimal_separator": a.locale_preset.decimal_separator.to_string(),
            "csv_delimiter": a.locale_preset.csv_delimiter.to_string(),
        }))
    }),
    ("ui.theme.set", &["mode", "theme"], |a, p| {
        if has_non_null_key(p, "mode") && has_non_null_key(p, "theme") {
            return Err(bad_input_pointer_err("/theme", "ui.theme.set cannot specify both `mode` and `theme`").into());
        }
        let raw = opt_non_empty_str_param(p, &["mode", "theme"])?
            .ok_or_else(|| String::from("ui.theme.set requires non-empty 'mode' (light | dark | high_contrast)"))?;
        let norm = raw.replace(['-', ' '], "_").to_ascii_lowercase();
        let mode =
            parse_enum_alias(THEME_MODES, &norm).ok_or_else(|| format!("unsupported theme mode `{norm}`; expected light, dark, or high_contrast"))?;
        apply_theme_mode(a, mode);
        Ok(json!({ "mode": theme_mode_name(a.theme.mode), "wcag_aa": a.theme.meets_wcag_aa() }))
    }),
    ("ui.shortcut.set", &["command_id", "id", "shortcut", "combo"], |a, p| {
        if has_non_null_key(p, "command_id") && has_non_null_key(p, "id") {
            return Err(bad_input_pointer_err("/id", "ui.shortcut.set cannot specify both `command_id` and `id`").into());
        }
        if has_non_null_key(p, "shortcut") && has_non_null_key(p, "combo") {
            return Err(bad_input_pointer_err("/combo", "ui.shortcut.set cannot specify both `shortcut` and `combo`").into());
        }
        let cmd_id = opt_non_empty_str_param(p, &["command_id", "id"])?
            .ok_or_else(|| String::from("ui.shortcut.set requires non-empty string 'command_id'"))?;
        let shortcut = opt_str_param(p, &["shortcut", "combo"])?.ok_or_else(|| String::from("ui.shortcut.set requires string 'shortcut'"))?;
        a.shortcuts.set_shortcut(cmd_id, shortcut)?;
        a.shell.canvas_dialogs.command_palette.sync_shortcuts(&a.shell.shortcuts);
        Ok(json!({ "command_id": cmd_id, "shortcut": a.shortcuts.active_combo(cmd_id).unwrap_or("") }))
    }),
    ("ui.shortcut.reset", &["command_id", "id"], |a, p| {
        if has_non_null_key(p, "command_id") && has_non_null_key(p, "id") {
            return Err(bad_input_pointer_err("/id", "ui.shortcut.reset cannot specify both `command_id` and `id`").into());
        }
        if let Some(cmd_id) = opt_non_empty_str_param(p, &["command_id", "id"])? {
            a.shortcuts.reset_shortcut(cmd_id)?;
            a.shell.canvas_dialogs.command_palette.sync_shortcuts(&a.shell.shortcuts);
            Ok(json!({ "command_id": cmd_id, "shortcut": a.shortcuts.active_combo(cmd_id).unwrap_or(""), "reset_all": false }))
        } else {
            a.shortcuts.reset_all();
            a.shell.canvas_dialogs.command_palette.sync_shortcuts(&a.shell.shortcuts);
            Ok(json!({ "reset_all": true }))
        }
    }),
];

pub(super) fn lookup_ui_toggle_or_setter(command_id: &str) -> Option<(&'static [&'static str], UiToggleFn)> {
    UI_TOGGLE_AND_SETTER_SPECS.iter().find_map(|(id, allowed, run)| (*id == command_id).then_some((*allowed, *run)))
}
