//! Shared host command routing, read-only command allowlists, contextual parameter synthesis,
//! active sheet resolution, preference fingerprinting, and modal commit dispatch used by the
//! desktop (`apps/curvebook`) host.

use std::path::Path;

use curvebook_doc::{CellCoord, CellValue, ProjectDocument, SheetId, SheetSection, TableArchetype, VariableSource};
use curvebook_engine::cmd;
use curvebook_palette::CanvasPreviewFilter;
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::dialogs_canvas::ExportFigureFormat;
use crate::i18n::{BETA_ACTIVE_LOCALES, LOCALES, normalize_locale};
use crate::import_state::{ImportCommitMode, ImportOriginKind, SpreadsheetImportDestination, commit_import};
use crate::interaction::{InlineEditorTarget, KeyModifiers, UiEventOutcome, build_shortcut_candidates, clear_modal_text_buffers};
use crate::menus::{TOOLBAR_BUTTONS, is_desktop_host_routed_command};
use crate::power_wizard::PowerWizardStage;
use crate::theme::UiThemeMode;
use crate::workspace_nav::WelcomeMode;

/// Maximum recursive nesting depth for `command.run` / `engine.execute` / `command.batch` read-only inspection.
pub const MAX_READ_ONLY_NESTING_DEPTH: usize = 8;

/// Snapshot of user-persisted UI preferences used to detect mutations across control/UI commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPrefFingerprint {
    pub locale: String,
    pub theme_mode: UiThemeMode,
    pub ui_scale_bits: u32,
    pub shortcuts_json: Option<String>,
    pub workspace_layout: crate::WorkspaceLayoutFingerprint,
    pub recent_items: crate::RecentItemsPreferences,
}

/// Capture the current preference fingerprint for `app`.
#[must_use]
pub fn capture_pref_fingerprint(app: &UiApp) -> HostPrefFingerprint {
    HostPrefFingerprint {
        locale: normalize_locale(&app.locale).to_owned(),
        theme_mode: app.theme.mode,
        ui_scale_bits: app.ui_scale().to_bits(),
        shortcuts_json: app.shortcuts.export_overrides_json().ok(),
        workspace_layout: app.workspace_layout_preferences().fingerprint(),
        recent_items: app.recent_items().clone(),
    }
}

/// Cycle to the next theme mode token (`light` -> `dark` -> `high_contrast` -> `light`).
#[must_use]
pub const fn next_theme_mode_name(current: UiThemeMode) -> &'static str {
    match current {
        UiThemeMode::Light => "dark",
        UiThemeMode::Dark => "high_contrast",
        UiThemeMode::HighContrast => "light",
    }
}

/// Cycle to the next CVD/grayscale canvas preview filter token.
#[must_use]
pub const fn next_preview_filter_name(current: CanvasPreviewFilter) -> &'static str {
    match current {
        CanvasPreviewFilter::Normal => "deuteranopia",
        CanvasPreviewFilter::Deuteranopia => "protanopia",
        CanvasPreviewFilter::Protanopia => "tritanopia",
        CanvasPreviewFilter::Tritanopia => "grayscale",
        CanvasPreviewFilter::GrayscalePrint => "normal",
    }
}

/// Cycle to the next Beta active GUI locale code.
#[must_use]
pub fn next_locale_code(current: &str) -> &'static str {
    if BETA_ACTIVE_LOCALES.is_empty() {
        return "en";
    }
    let idx = BETA_ACTIVE_LOCALES.iter().position(|&loc| loc.eq_ignore_ascii_case(current)).unwrap_or(0);
    BETA_ACTIVE_LOCALES.get((idx + 1) % BETA_ACTIVE_LOCALES.len()).copied().unwrap_or("en")
}

/// Cycle to the next supported locale across all registered [`LOCALES`] (including RTL locales).
#[must_use]
pub fn next_supported_locale_code(current: &str) -> &'static str {
    if LOCALES.is_empty() {
        return "en";
    }
    let canonical = normalize_locale(current);
    let idx = LOCALES.iter().position(|&loc| loc.eq_ignore_ascii_case(canonical)).unwrap_or(0);
    LOCALES.get((idx + 1) % LOCALES.len()).copied().unwrap_or("en")
}

/// Split an optional `:variant` suffix on known parameterized chrome commands.
#[must_use]
pub fn split_variant_command(command_id: &str) -> (&str, Option<&str>) {
    let Some((prefix, suffix)) = command_id.split_once(':') else {
        return (command_id, None);
    };
    if matches!(
        prefix,
        "ui.theme.set"
            | "ui.locale.set"
            | "ui.previewFilter.set"
            | "ui.workspace.preset"
            | "ui.split.toggle"
            | "ui.canvas.applyPreset"
            | "graph.applyCanvasPreset"
            | "layout.applyCanvasPreset"
    ) && !suffix.trim().is_empty()
    {
        (prefix, Some(suffix.trim()))
    } else {
        (command_id, None)
    }
}

/// Explicit allowlist of front-end UI commands that do not mutate the project document (`FA-SEC20-02`).
#[must_use]
pub fn is_read_only_ui_command(command_id: &str) -> bool {
    let base = command_id.split(':').next().unwrap_or(command_id);
    matches!(
        base,
        "app.about"
            | "app.cite"
            | "app.feedback"
            | "app.preferences"
            | "ui.previewFilter.set"
            | "ui.workspace.preset"
            | "ui.workspace.reset"
            | "ui.rulers.toggle"
            | "ui.theme.set"
            | "ui.locale.set"
            | "ui.palette.open"
            | "ui.sheet.find"
            | "ui.about.open"
            | "ui.sheet.select"
            | "ui.split.set"
            | "ui.grid.selectRange"
            | "ui.clipboard.copy"
            | "ui.export.figure"
            | "ui.navigator.toggle"
            | "ui.inspector.toggle"
            | "ui.inspector.open"
            | "ui.inspector.openAxes"
            | "ui.family.toggle"
            | "ui.family.selectInNavigator"
            | "ui.family.goToSource"
            | "ui.family.goToDownstream"
            | "ui.zoom.in"
            | "ui.zoom.out"
            | "ui.zoom.fitSheet"
            | "ui.split.toggle"
            | "ui.gallery.toggle"
            | "ui.pane.cycle"
            | "ui.shortcut.set"
            | "ui.shortcut.reset"
            | "ui.closeWorkspace.prompt"
            | "ui.analyze.open"
            | "ui.editParams.open"
            | "ui.powerWizard.open"
            | "ui.formatPoints.open"
            | "ui.changeGraphType.open"
            | "ui.clonePipeline.open"
            | "ui.graph.pairwise.open"
            | "ui.graph.insertModelEquation"
            | "ui.graph.bubblePlot.open"
            | "ui.applyStyleFrom.open"
            | "ui.layout.composer.open"
            | "ui.layout.equalizeScaling.open"
            | "ui.graph.create.open"
            | "ui.view.rowTitles.toggle"
            | "ui.gridOverlay.toggle"
            | "ui.embeddedTable.format.open"
            | "ui.image.format.open"
            | "ui.export.figure.open"
            | "ui.export.pptx.open"
            | "ui.export.docx.open"
            | "ui.export.tableCsv.open"
            | "ui.export.resultsCsv.open"
            | "ui.export.allTablesCsv.open"
            | "ui.export.pzfx.open"
            | "ui.export.archive.open"
            | "ui.import.data.open"
            | "ui.import.warnings.open"
            | "ui.import.reshape.open"
            | "ui.result.copyMethodsReport"
            | "ui.result.applyRemediation"
            | "ui.result.inspectDiagnostics"
            | "ui.canvas.preflight"
            | "ui.brush.point"
            | "ui.table.convertArchetype.open"
            | "ui.table.randomizeGroups"
            | "ui.table.randomSampleRows"
            | "ui.table.simulateDistributions"
            | "ui.table.openFormulaBar"
            | "ui.sheet.reorder.open"
            | "ui.sheet.rename.open"
            | "ui.table.decimalFormat.open"
            | "ui.table.recodeLevels.open"
            | "ui.table.insertColumnOrRows.open"
            | "ui.graph.linkConstant.open"
            | "ui.graph.goToSourceData"
            | "app.manual"
    )
}

/// Explicit allowlist of unconditionally read-only control-protocol inspection and vector/preview methods.
///
/// Path-capable control methods (`doc.export`, `render.pdf`) are gated on `!has_non_null_path_param`
/// inside [`is_command_read_only`].
#[must_use]
pub fn is_read_only_control_method(command_id: &str) -> bool {
    matches!(command_id, "ping" | "command.list" | "doc.inspect" | "render.svg" | "render.preview" | "ui.state" | "state.snapshot")
}

const EXTRA_PATH_PARAM_KEYS: &[&str] = &[
    "dir",
    "directory",
    "destination_path",
    "destinationPath",
    "unpacked_dir",
    "unpackedDir",
    "output_path",
    "outputPath",
    "target_path",
    "targetPath",
];

fn value_has_non_null_path_param(val: &Value, depth: usize) -> bool {
    if depth > MAX_READ_ONLY_NESTING_DEPTH {
        return true;
    }
    match val {
        Value::Object(map) => map.iter().any(|(key, v)| {
            let is_path_key = curvebook_platform::PATH_PARAM_KEYS.contains(&key.as_str()) || EXTRA_PATH_PARAM_KEYS.contains(&key.as_str());
            if is_path_key && !v.is_null() { true } else { value_has_non_null_path_param(v, depth + 1) }
        }),
        Value::Array(arr) => arr.iter().any(|v| value_has_non_null_path_param(v, depth + 1)),
        _ => false,
    }
}

/// Whether `params` carries a non-null filesystem path key (aligned with `curvebook_platform::PATH_PARAM_KEYS`
/// plus directory/destination/output variants).
#[must_use]
pub fn has_non_null_path_param(params: &Value) -> bool {
    value_has_non_null_path_param(params, 0)
}

/// Return the first non-null, non-empty trimmed string value across candidate keys in `obj`.
#[must_use]
pub fn first_present_trimmed_str<'a>(obj: &'a Map<String, Value>, fields: &[&str]) -> Option<&'a str> {
    for &field in fields {
        if let Some(val) = obj.get(field)
            && !val.is_null()
        {
            return val.as_str().map(str::trim).filter(|s| !s.is_empty());
        }
    }
    None
}

/// Extract nested `params` matching `control_io`'s flat/nested request conventions.
#[must_use]
pub fn extract_nested_params_like_control_io(obj: &Map<String, Value>) -> Value {
    if let Some(explicit) = obj.get("params") {
        return explicit.clone();
    }
    let mut stripped = obj.clone();
    stripped.remove("command");
    stripped.remove("command_id");
    if stripped.is_empty() { Value::Null } else { Value::Object(stripped) }
}

/// Normalize flat/top-level control-line request parameters into the nested object expected by command inspection.
#[must_use]
pub fn normalize_control_request_params(method: &str, obj: &Map<String, Value>) -> Value {
    if method == "command.run" && (obj.contains_key("command") || obj.contains_key("command_id")) {
        let mut out = Map::new();
        if let Some(cmd) = obj.get("command") {
            out.insert(String::from("command"), cmd.clone());
        }
        if let Some(cmd_id) = obj.get("command_id") {
            out.insert(String::from("command_id"), cmd_id.clone());
        }
        if let Some(inner) = obj.get("params") {
            out.insert(String::from("params"), inner.clone());
        } else {
            let mut inner = Map::new();
            for (key, value) in obj {
                if !matches!(key.as_str(), "id" | "method" | "op" | "command" | "command_id" | "params" | "token" | "auth_token") {
                    inner.insert(key.clone(), value.clone());
                }
            }
            if !inner.is_empty() {
                out.insert(String::from("params"), Value::Object(inner));
            }
        }
        return Value::Object(out);
    }

    let mut base = match obj.get("params") {
        Some(Value::Object(map)) => map.clone(),
        Some(other) if !other.is_null() => return other.clone(),
        _ => Map::new(),
    };
    for (key, value) in obj {
        if matches!(key.as_str(), "id" | "method" | "op" | "params" | "token" | "auth_token") {
            continue;
        }
        base.entry(key.clone()).or_insert_with(|| value.clone());
    }
    Value::Object(base)
}

/// Extract the inner `(command_id, params)` from a `command.run` or `engine.execute` envelope.
#[must_use]
pub fn extract_control_subcommand(command_id: &str, params: Option<&Value>) -> Option<(String, Value)> {
    let obj = params?.as_object()?;
    match command_id {
        "command.run" => {
            let inner = first_present_trimmed_str(obj, &["command", "command_id"])?.to_owned();
            Some((inner, extract_nested_params_like_control_io(obj)))
        }
        "engine.execute" => {
            let inner = first_present_trimmed_str(obj, &["command_id", "command"])?.to_owned();
            let nested = obj.get("params").cloned().unwrap_or(Value::Null);
            Some((inner, nested))
        }
        _ => None,
    }
}

/// Extract `(command_id, params)` from one item of a `command.batch` array.
#[must_use]
pub fn extract_batch_item_command(entry: &Value) -> Option<(String, Value)> {
    let obj = entry.as_object()?;
    let inner = first_present_trimmed_str(obj, &["command", "command_id"])?.to_owned();
    Some((inner, extract_nested_params_like_control_io(obj)))
}

/// Return `true` if `command_id` (directly or wrapped in `command.run` / `engine.execute` / `command.batch`)
/// replaces the active workspace project (`project.new`, `file.new`, `project.open`, `project.instantiateTemplate`).
#[must_use]
pub fn command_replaces_project(command_id: &str, params: &Value) -> bool {
    command_replaces_project_depth(command_id, params, 0)
}

fn command_replaces_project_depth(command_id: &str, params: &Value, depth: usize) -> bool {
    if depth > MAX_READ_ONLY_NESTING_DEPTH {
        return true;
    }
    let trimmed = command_id.trim();
    match trimmed {
        "project.new" | "file.new" | "project.open" | "project.instantiateTemplate" | "ui.project.openExample" => true,
        "table.importPrism" | "table.importPzfx" | "table.importXlsx" => params.get("merge").and_then(Value::as_bool) != Some(true),
        "command.run" | "engine.execute" => extract_control_subcommand(trimmed, Some(params))
            .is_some_and(|(inner, inner_params)| command_replaces_project_depth(&inner, &inner_params, depth + 1)),
        "command.batch" => params.get("commands").and_then(Value::as_array).is_some_and(|cmds| {
            cmds.iter().any(|entry| {
                extract_batch_item_command(entry)
                    .is_some_and(|(inner, inner_params)| command_replaces_project_depth(&inner, &inner_params, depth + 1))
            })
        }),
        _ => false,
    }
}

/// Strict read-only classification covering engine commands, UI commands, control methods,
/// path-bearing exports, and recursively unwrapped `command.run` / `engine.execute` / `command.batch` (`FA-SEC20-02`).
#[must_use]
pub fn is_command_read_only(command_id: &str, params: Option<&Value>) -> bool {
    is_command_read_only_depth(command_id, params, 0)
}

fn is_command_read_only_depth(command_id: &str, params: Option<&Value>, depth: usize) -> bool {
    if depth > MAX_READ_ONLY_NESTING_DEPTH {
        return false;
    }
    let command_id = command_id.trim();
    let has_path = params.is_some_and(has_non_null_path_param);
    if matches!(
        command_id,
        "analysis.exportJson"
            | "analysis.exportCsv"
            | "result.generateReport"
            | "table.exportCsv"
            | "export.svg"
            | "graph.exportSvg"
            | "export.pdf"
            | "graph.exportPdf"
            | "export.png"
            | "graph.exportPng"
            | "export.tiff"
            | "export.jpg"
            | "export.pptx"
            | "export.docx"
            | "project.exportPzfx"
            | "project.exportPrism"
            | "doc.export"
            | "render.pdf"
    ) {
        return !has_path;
    }
    if let Some(spec) = cmd::registry().get(command_id) {
        return spec.effects.read_only_hint();
    }
    if matches!(command_id, "command.run" | "engine.execute") {
        return extract_control_subcommand(command_id, params)
            .is_some_and(|(inner, inner_params)| is_command_read_only_depth(&inner, Some(&inner_params), depth + 1));
    }
    if command_id == "command.batch" {
        return params.and_then(|p| p.get("commands")).and_then(Value::as_array).is_some_and(|cmds| {
            cmds.iter().all(|entry| extract_batch_item_command(entry).is_some_and(|(id, p)| is_command_read_only_depth(&id, Some(&p), depth + 1)))
        });
    }
    let base = command_id.split(':').next().unwrap_or(command_id);
    if matches!(base, "ui.print.open" | "file.print") {
        return params.and_then(|p| p.get("submit_to_os")).and_then(Value::as_bool) != Some(true);
    }
    if matches!(
        base,
        "ui.export.csv"
            | "table.exportCsv"
            | "export.svg"
            | "graph.exportSvg"
            | "export.pdf"
            | "graph.exportPdf"
            | "export.png"
            | "graph.exportPng"
            | "export.tiff"
            | "export.jpg"
            | "export.pptx"
            | "export.docx"
    ) {
        return !has_path;
    }
    is_read_only_ui_command(base) || is_read_only_control_method(command_id)
}

/// Resolve any active or first sheet ID in `doc`.
#[must_use]
pub fn resolve_any_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id
        .clone()
        .or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
        .or_else(|| doc.graph_sheets.first().map(|s| s.id.clone()))
        .or_else(|| doc.result_sheets.first().map(|s| s.id.clone()))
        .or_else(|| doc.layout_sheets.first().map(|s| s.id.clone()))
        .or_else(|| doc.info_sheets.first().map(|s| s.id.clone()))
}

/// Resolve the active sheet ID only when it is a `DataSheet`.
#[must_use]
pub fn active_data_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()).cloned()
}

/// Resolve the active `DataSheet` ID or fall back to the first `DataSheet` in `doc`.
#[must_use]
pub fn first_data_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    active_data_sheet_id(doc).or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
}

/// Resolve the most relevant `DataSheet` ID, following the active graph/result's source table before falling back to the first `DataSheet`.
#[must_use]
pub fn resolve_data_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = active_data_sheet_id(doc) {
        return Some(active);
    }
    if let Some(active) = doc.active_sheet_id.as_ref() {
        if let Some(graph) = doc.graph_sheet(active) {
            let src = &graph.spec.primary_source_sheet_id;
            if doc.data_sheet(src).is_some() {
                return Some(src.clone());
            }
        }
        if let Some(res) = doc.result_sheet(active)
            && let Some(src) = res.analysis.source_sheet_id.as_ref()
            && doc.data_sheet(src).is_some()
        {
            return Some(src.clone());
        }
    }
    doc.data_sheets.first().map(|s| s.id.clone())
}

/// Resolve an XY/Survival `DataSheet` ID, falling back to any `DataSheet`.
#[must_use]
pub fn resolve_xy_or_data_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = doc.active_sheet_id.as_ref()
        && let Some(ds) = doc.data_sheet(active)
        && matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_))
    {
        return Some(ds.id.clone());
    }
    doc.data_sheets
        .iter()
        .find(|ds| matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)))
        .map(|ds| ds.id.clone())
        .or_else(|| resolve_data_sheet_id(doc))
}

/// Resolve the active or first `MultipleVariables` `DataSheet` ID.
#[must_use]
pub fn resolve_mv_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = doc.active_sheet_id.as_ref()
        && let Some(ds) = doc.data_sheet(active)
        && matches!(ds.archetype, TableArchetype::MultipleVariables(_))
    {
        return Some(ds.id.clone());
    }
    doc.data_sheets.iter().find(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_))).map(|ds| ds.id.clone())
}

/// Resolve the active or first `ResultSheet` ID.
#[must_use]
pub fn resolve_result_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.result_sheet(id).is_some()).cloned().or_else(|| doc.result_sheets.first().map(|r| r.id.clone()))
}

/// Resolve the active or first `GraphSheet` ID.
#[must_use]
pub fn resolve_graph_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.graph_sheet(id).is_some()).cloned().or_else(|| doc.graph_sheets.first().map(|g| g.id.clone()))
}

/// Resolve the active `GraphSheet`, first uninitialized `GraphSheet`, or first `GraphSheet`.
#[must_use]
pub fn resolve_uninit_or_graph_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id
        .as_ref()
        .filter(|id| doc.graph_sheet(id).is_some())
        .cloned()
        .or_else(|| doc.graph_sheets.iter().find(|g| !g.initialized).map(|g| g.id.clone()))
        .or_else(|| doc.graph_sheets.first().map(|g| g.id.clone()))
}

/// Resolve the active or first `LayoutSheet` ID.
#[must_use]
pub fn resolve_layout_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.layout_sheet(id).is_some()).cloned().or_else(|| doc.layout_sheets.first().map(|l| l.id.clone()))
}

/// Whether `id` names a renderable sheet (`GraphSheet` or `LayoutSheet`) in `doc`.
#[must_use]
pub fn is_renderable_sheet(doc: &ProjectDocument, id: &SheetId) -> bool {
    matches!(doc.sheet_section(id), Some(SheetSection::Graphs | SheetSection::Layouts))
}

/// Resolve the active `GraphSheet`/`LayoutSheet`, or fall back to the first graph or layout sheet.
#[must_use]
pub fn resolve_renderable_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = doc.active_sheet_id.as_ref()
        && is_renderable_sheet(doc, active)
    {
        return Some(active.clone());
    }
    doc.graph_sheets.first().map(|g| g.id.clone()).or_else(|| doc.layout_sheets.first().map(|l| l.id.clone()))
}

/// Resolve the active `InfoSheet`, the active `DataSheet`'s paired `InfoSheet`, or the first `InfoSheet`.
#[must_use]
pub fn resolve_info_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = doc.active_sheet_id.as_ref() {
        if doc.info_sheet(active).is_some() {
            return Some(active.clone());
        }
        if let Some(ds) = doc.data_sheet(active)
            && let Some(linked) = &ds.info_sheet_id
            && doc.info_sheet(linked).is_some()
        {
            return Some(linked.clone());
        }
    }
    doc.info_sheets.first().map(|i| i.id.clone())
}

/// Wrap an optional [`SheetId`] into `{ "sheet_id": "..." }` or `{}`.
#[must_use]
pub fn sheet_id_obj_or_empty(sheet_id: Option<SheetId>) -> Value {
    match sheet_id {
        Some(id) => json!({ "sheet_id": id.as_str() }),
        None => json!({}),
    }
}

/// Map interactive chrome/menu engine command IDs to their corresponding UI modal opener command.
#[must_use]
pub fn dialog_ui_command_for_engine_cmd(cmd_id: &str) -> Option<&'static str> {
    match cmd_id {
        "toolbar.format" | "graph.setAxes" | "graph.setSpec" | "graph.setSeries" | "graph.setAdditionalTicks" | "graph.setRegressionOverlay" => {
            Some("ui.inspector.open")
        }
        "graph.setKind" => Some("ui.changeGraphType.open"),
        "graph.applyStyleFrom" => Some("ui.applyStyleFrom.open"),
        "graph.formatSelectedPoints" => Some("ui.formatPoints.open"),
        "graph.addComparisonBrackets" | "graph.setCompactLetterDisplay" => Some("ui.graph.pairwise.open"),
        "graph.applyCanvasPreset" | "layout.applyCanvasPreset" => Some("ui.canvas.applyPreset"),
        "analysis.run" | "stats.run" | "fit.run" | "transform.run" | "analysis.add" | "stats.pvalueStack" | "analysis.retargetData" => {
            Some("ui.analyze.open")
        }
        "table.convertArchetype" | "table.setSubcolumnMode" => Some("ui.table.convertArchetype.open"),
        "table.excludeCellsWithReason" => Some("ui.grid.excludeWithReason"),
        "table.insertRows" | "table.insertColumn" => Some("ui.table.insertColumnOrRows.open"),
        "table.randomizeGroups" => Some("ui.table.randomizeGroups"),
        "table.randomSampleRows" => Some("ui.table.randomSampleRows"),
        "table.simulateDistributions" => Some("ui.table.simulateDistributions"),
        "table.setCalculatedVariable" => Some("ui.table.openFormulaBar"),
        "table.pasteLink" => Some("ui.import.reshape.open"),
        "sheet.clonePipeline" => Some("ui.clonePipeline.open"),
        "layout.setSpec" | "layout.addPanel" => Some("ui.layout.composer.open"),
        _ => None,
    }
}

/// Return whether `overrides` specifies an explicit target sheet or row-range scope for row sorting
/// (so callers targeting a non-active sheet or a row slice outside a linked region are validated by
/// `table.sortRows` itself rather than rejected by the active-sheet full-table guard).
#[must_use]
pub(crate) fn sort_rows_has_explicit_scope(overrides: Option<&Value>) -> bool {
    overrides.and_then(Value::as_object).is_some_and(|o| {
        o.get("sheet_id").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()) || o.get("row_start").is_some() || o.get("row_end").is_some()
    })
}

/// Build `table.sortRows` JSON parameters for `ui.table.sortRowsAsc`, `ui.table.sortRowsDesc`,
/// `ui.table.sortByRowTitles`, or `table.sortRows`, emitting strictly the schema keys accepted by
/// `table.sortRows` (`sheet_id`, `by`, `col`, `subcol`, `direction`, `empty_placement`,
/// `row_start`, `row_end`).
#[must_use]
pub fn build_sort_rows_params(app: &UiApp, command_id: &str, overrides: Option<&Value>) -> Value {
    let doc = app.document();
    let ov_obj = overrides.and_then(Value::as_object);
    let mut out = Map::new();

    let resolved_sheet_id = ov_obj
        .and_then(|o| o.get("sheet_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| active_data_sheet_id(doc).or_else(|| resolve_data_sheet_id(doc)).map(|id| id.as_str().to_owned()));

    let target_ds = resolved_sheet_id.as_deref().and_then(|s| SheetId::try_new(s).ok()).and_then(|sid| doc.data_sheet(&sid));
    if let Some(ref sid_str) = resolved_sheet_id {
        out.insert(String::from("sheet_id"), Value::String(sid_str.clone()));
    }

    let explicit_by = ov_obj.and_then(|o| o.get("by")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let has_x_col = target_ds.is_some_and(|ds| matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)));
    let active_on_x = target_ds.is_some_and(|ds| has_x_col && app.grid.active_x_cell_for_sheet(&ds.id).is_some());

    let by = if let Some(b) = explicit_by {
        b
    } else if command_id == "ui.table.sortByRowTitles" {
        "row_title"
    } else if active_on_x {
        "x"
    } else {
        "column"
    };
    out.insert(String::from("by"), Value::String(by.to_owned()));

    if by == "column" {
        let explicit_col = ov_obj.and_then(|o| o.get("col")).and_then(Value::as_u64);
        let col_u64 = explicit_col.unwrap_or_else(|| {
            let active_col = target_ds.and_then(|ds| app.grid.active_cell_for_sheet(&ds.id)).map_or(0, |c| c.col);
            let max_col = target_ds.map_or(0, |ds| ds.archetype.column_count().saturating_sub(1));
            active_col.min(max_col) as u64
        });
        out.insert(String::from("col"), json!(col_u64));
    }
    if matches!(by, "column" | "x")
        && let Some(subcol) = ov_obj.and_then(|o| o.get("subcol")).and_then(Value::as_u64)
    {
        out.insert(String::from("subcol"), json!(subcol));
    }

    let default_dir = if command_id == "ui.table.sortRowsDesc" { "desc" } else { "asc" };
    let direction = ov_obj.and_then(|o| o.get("direction")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(default_dir);
    out.insert(String::from("direction"), Value::String(direction.to_owned()));

    if let Some(ep) = ov_obj.and_then(|o| o.get("empty_placement")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        out.insert(String::from("empty_placement"), Value::String(ep.to_owned()));
    }
    if let Some(rs) = ov_obj.and_then(|o| o.get("row_start")).and_then(Value::as_u64) {
        out.insert(String::from("row_start"), json!(rs));
    }
    if let Some(re) = ov_obj.and_then(|o| o.get("row_end")).and_then(Value::as_u64) {
        out.insert(String::from("row_end"), json!(re));
    }

    Value::Object(out)
}

/// Build contextual default parameters for menu/toolbar/palette commands (always returns a JSON object, never `Value::Null`).
#[must_use]
pub fn contextual_command_params(app: &UiApp, command_id: &str) -> Value {
    let doc = app.document();
    let active_sheet = doc.active_sheet_id.as_ref().map(SheetId::as_str);
    let active_data = first_data_sheet_id(doc);
    let active_graph = resolve_graph_sheet_id(doc);
    let active_layout = resolve_layout_sheet_id(doc);
    let active_render = resolve_renderable_sheet_id(doc);
    let active_result = resolve_result_sheet_id(doc);

    let data_str = active_data.as_ref().map(SheetId::as_str);
    let graph_str = active_graph.as_ref().map(SheetId::as_str);
    let layout_str = active_layout.as_ref().map(SheetId::as_str);
    let render_str = active_render.as_ref().map(SheetId::as_str);
    let result_str = active_result.as_ref().map(SheetId::as_str);

    match command_id {
        "sheet.createData" => json!({ "kind": "xy", "title": "Data Table", "auto_family": true }),
        "sheet.rename" => json!({ "sheet_id": active_sheet, "title": "Renamed Sheet" }),
        "sheet.duplicate"
        | "sheet.duplicateFamily"
        | "sheet.clonePipeline"
        | "sheet.delete"
        | "sheet.freeze"
        | "sheet.unfreeze"
        | "sheet.select"
        | "sheet.addFloatingNote" => {
            json!({ "sheet_id": active_sheet })
        }
        "sheet.extractResultTab" => json!({ "result_sheet_id": result_str }),
        "graph.create" => json!({ "data_sheet_id": data_str, "title": "Graph" }),
        "graph.initialize" | "graph.preflightCheck" | "graph.setAxes" | "graph.setKind" | "graph.setSpec" | "graph.setSeries" => {
            json!({ "sheet_id": graph_str })
        }
        "graph.addAnnotation" => json!({ "sheet_id": graph_str, "text": "Annotation", "x_pt": 72.0, "y_pt": 72.0 }),
        "graph.applyStyleFrom" => json!({
            "target_sheet_id": graph_str,
            "source_sheet_id": doc.graph_sheets.first().map(|s| s.id.as_str()),
        }),
        "graph.applyCanvasPreset" | "ui.canvas.applyPreset" => json!({ "sheet_id": render_str, "preset": "single_column_88mm" }),
        "layout.create" => json!({ "title": "Layout" }),
        "layout.alignOrigins" => json!({ "sheet_id": layout_str, "align": true, "normalize_bounds": true }),
        "layout.applyCanvasPreset" => json!({ "sheet_id": layout_str, "preset": "double_column_180mm" }),
        "layout.addPanel" | "layout.setSpec" => json!({ "sheet_id": layout_str }),
        "table.clearCells" | "table.excludeCells" => {
            let sheet_sid = data_str.map(SheetId::new);
            let coords = sheet_sid
                .as_ref()
                .map(|sid| app.grid.selected_coords_for_sheet(sid))
                .unwrap_or(&[])
                .iter()
                .map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol }))
                .collect::<Vec<_>>();
            if coords.is_empty() {
                if let Some(c) = sheet_sid.as_ref().and_then(|sid| app.grid.active_cell_for_sheet(sid)) {
                    json!({ "sheet_id": data_str, "cells": [{ "row": c.row, "col": c.col, "subcol": c.subcol }] })
                } else {
                    json!({ "sheet_id": data_str })
                }
            } else {
                json!({ "sheet_id": data_str, "cells": coords })
            }
        }
        "ui.grid.excludeWithReason" => json!({ "sheet_id": active_sheet.or(data_str) }),
        "table.pasteTranspose" => json!({ "sheet_id": active_data_sheet_id(doc).as_ref().map(SheetId::as_str).or(data_str) }),
        "table.sortRows" | "ui.table.sortRowsAsc" | "ui.table.sortRowsDesc" | "ui.table.sortByRowTitles" => {
            build_sort_rows_params(app, command_id, None)
        }
        "table.exclusionAuditReport" | "table.exportCsv" => json!({ "sheet_id": data_str }),
        "export.svg" | "graph.exportSvg" | "export.pdf" | "graph.exportPdf" | "export.png" | "graph.exportPng" | "export.tiff" | "export.jpg"
        | "graph.exportEmf" | "layout.exportEmf" | "ui.print.open" | "file.print" => json!({ "sheet_id": render_str }),
        "analysis.run" | "stats.run" | "fit.run" | "transform.run" | "analysis.add" => {
            json!({ "source_sheet_id": data_str, "kind": "descriptive_stats" })
        }
        "analysis.exportJson"
        | "analysis.exportCsv"
        | "ui.result.copyMethodsReport"
        | "ui.result.inspectDiagnostics"
        | "ui.result.appendClusterColumn" => json!({ "sheet_id": result_str }),
        "result.generateReport" => json!({ "result_sheet_id": result_str }),
        "project.createCheckpoint" => json!({ "name": "Checkpoint" }),
        "ui.theme.set" => json!({ "mode": next_theme_mode_name(app.theme.mode) }),
        "ui.locale.set" => json!({ "locale": next_supported_locale_code(&app.locale) }),
        "ui.previewFilter.set" => json!({ "filter": next_preview_filter_name(app.preview_filter) }),
        "ui.workspace.preset" => json!({ "preset": app.next_workspace_preset().as_str() }),
        "ui.brush.point" => {
            if let (Some(d), Some(c)) = (data_str, app.grid.tool.active) {
                json!({ "sheet_id": d, "row": c.row, "col": c.col, "subcol": c.subcol })
            } else {
                json!({ "clear": true })
            }
        }
        _ => json!({}),
    }
}

fn finish_modal_commit(app: &mut UiApp, action: &str, command_id: Option<String>, command_result: Option<Value>) -> UiEventOutcome {
    app.canvas_dialogs.close_dialog();
    clear_modal_text_buffers(app);
    app.focus_widget_id = None;
    UiEventOutcome { handled: true, action: action.to_owned(), command_id, command_result }
}

fn commit_modal_intent(app: &mut UiApp, command_id: &str, params: Value, action: &str) -> Result<UiEventOutcome, String> {
    let out = app.execute_command(command_id, params).map_err(|e| e.to_string())?;
    Ok(finish_modal_commit(app, action, Some(command_id.to_owned()), Some(out.payload)))
}

fn commit_modal_intent_batch<I>(app: &mut UiApp, intents: I, action: &str) -> Result<UiEventOutcome, String>
where
    I: IntoIterator<Item = (String, Value)>,
{
    let (last_cmd, last_payload) = app.execute_atomic_group(|a| {
        let mut last_cmd = None;
        let mut last_payload = None;
        for (command_id, params) in intents {
            let out = a.execute_command(&command_id, params).map_err(|e| e.to_string())?;
            last_cmd = Some(command_id);
            last_payload = Some(out.payload);
        }
        Ok::<_, String>((last_cmd, last_payload))
    })?;
    Ok(finish_modal_commit(app, action, last_cmd, last_payload))
}

/// Commit the active modal dialog cleanly via `UiApp` state machines (never via `ui.answer_dialog`).
///
/// The `on_palette_command` callback handles executing the selected `CommandPalette` item ID using
/// the host's command router.
///
/// # Errors
/// Returns a descriptive error message when validation or engine execution fails.
pub fn commit_active_modal_dialog<F>(app: &mut UiApp, on_palette_command: F) -> Result<UiEventOutcome, String>
where
    F: FnOnce(&mut UiApp, &str) -> Result<UiEventOutcome, String>,
{
    let dialog = app.canvas_dialogs.active_dialog.clone();
    if dialog != ActiveDialog::None
        && let Some(eval) = crate::modal_predicates::evaluate_dialog_button_for_app(app, "ok")
        && !eval.enabled
    {
        return Err(eval.disabled_reason.unwrap_or_else(|| String::from("dialog button `ok` is currently disabled")));
    }
    match dialog {
        ActiveDialog::None => Ok(UiEventOutcome { handled: false, action: String::from("dialog.none"), ..Default::default() }),
        ActiveDialog::AnalyzeSheet { .. } => {
            let payload = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "ok", &Value::Null).map_err(|e| e.to_string())?;
            let action = if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }) {
                "dialog.duplicate_prompt"
            } else if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }) {
                "dialog.analyze_staged_settings"
            } else {
                "dialog.analyze_committed"
            };
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from(action),
                command_id: payload.get("command_id").and_then(Value::as_str).map(str::to_owned),
                command_result: Some(payload),
            })
        }
        ActiveDialog::DuplicateAnalysisPrompt { .. } => {
            let is_modify = app.canvas_dialogs.analyze.duplicate_choice == crate::dialogs_canvas::DuplicateChoice::ModifyExisting;
            let payload = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "ok", &Value::Null).map_err(|e| e.to_string())?;
            let action = if is_modify { "dialog.duplicate_modified_existing" } else { "dialog.duplicate_created_new" };
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from(action),
                command_id: payload.get("command_id").and_then(Value::as_str).map(str::to_owned),
                command_result: Some(payload),
            })
        }
        ActiveDialog::EditAnalysisParameters { .. } => {
            let payload = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "ok", &Value::Null).map_err(|e| e.to_string())?;
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("dialog.edit_params_committed"),
                command_id: payload.get("command_id").and_then(Value::as_str).map(str::to_owned),
                command_result: Some(payload),
            })
        }
        ActiveDialog::CommandPalette => {
            let hits = app.canvas_dialogs.command_palette.matches_for_session(app.session());
            let selected = hits.get(app.canvas_dialogs.command_palette.selected_index).or_else(|| hits.first()).cloned();
            let Some(hit) = selected else {
                app.canvas_dialogs.close_dialog();
                app.focus_widget_id = None;
                app.interaction.text_field_buffers.remove("palette.query");
                clear_modal_text_buffers(app);
                return Ok(UiEventOutcome { handled: true, action: String::from("palette.no_match"), ..Default::default() });
            };
            if !hit.enabled {
                return Err(format!("command `{}` is currently disabled", hit.id));
            }
            let _ = on_palette_command;
            app.focus_widget_id = None;
            app.interaction.text_field_buffers.remove("palette.query");
            clear_modal_text_buffers(app);
            let payload = crate::egui_shell::dialog_actions::commit_command_palette_action(app).map_err(|e| e.to_string())?;
            Ok(UiEventOutcome {
                handled: true,
                action: format!("palette:{}", hit.id),
                command_id: Some(hit.id.to_owned()),
                command_result: Some(payload),
            })
        }
        ActiveDialog::ExcludeWithReason { .. } => {
            let intent = app.canvas_dialogs.exclude_with_reason.commit_intent()?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.exclude_committed")
        }
        ActiveDialog::ExportFigure { sheet_id } => commit_export_figure_dialog(app, &sheet_id),
        ActiveDialog::ExportPptx => {
            let params = app.canvas_dialogs.export_pptx.commit_params(app.document());
            commit_modal_intent(app, "export.pptx", params, "dialog.export_pptx_committed")
        }
        ActiveDialog::ExportDocx => {
            let params = app.canvas_dialogs.export_docx.commit_params(app.document());
            commit_modal_intent(app, "export.docx", params, "dialog.export_docx_committed")
        }
        ActiveDialog::ImportReshape => {
            let payload = commit_import(app, ImportCommitMode::Reshape).map_err(|e| e.to_string())?;
            Ok(finish_modal_commit(app, "dialog.import_reshape_committed", Some(String::from("ui.importReshape.commit")), Some(payload)))
        }
        ActiveDialog::ImportDataPreview => {
            if app.grid.import.destination == SpreadsheetImportDestination::OpenAsNewProject && app.session.is_dirty() {
                app.egui_views.app_modals.unsaved_changes_context =
                    crate::egui_shell::app_modals::UnsavedChangesPromptContext::ImportDataOpenAsNewProject;
                app.egui_views.app_modals.unsaved_changes_open = true;
                return Ok(UiEventOutcome { handled: true, action: String::from("dialog.import_data_preview_unsaved_guard"), ..Default::default() });
            }
            let out = crate::import_state::commit_spreadsheet_import_preview(app).map_err(|e| e.to_string())?;
            let (cmd_id, payload) = match out {
                crate::egui_shell::UiIntentOutcome::Engine { command_id, outcome } => (Some(command_id), Some(outcome.payload)),
                _ => (Some(String::from("ui.import.data.open")), None),
            };
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("dialog.import_data_preview_committed"),
                command_id: cmd_id,
                command_result: payload,
            })
        }
        ActiveDialog::Print { .. } => {
            let submit = app.canvas_dialogs.print.submit_to_os;
            let out = app.execute_print_dialog_spool(submit)?;
            Ok(finish_modal_commit(
                app,
                "dialog.print_committed",
                Some(String::from("ui.print.open")),
                Some(json!({ "page_count": out.page_count, "submitted_to_os": submit })),
            ))
        }
        ActiveDialog::RandomizeGroups => {
            let intent =
                app.canvas_dialogs.randomize_groups.commit_intent().ok_or_else(|| String::from("no active sheet bound for Randomize Groups"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.randomize_groups_committed")
        }
        ActiveDialog::RandomSampleRows { .. } => {
            let intent = app
                .canvas_dialogs
                .random_sample_rows
                .commit_intent()
                .ok_or_else(|| String::from("no source sheet selected for Random Sample Rows"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.random_sample_rows_committed")
        }
        ActiveDialog::SimulateDistributions => {
            let intent = app
                .canvas_dialogs
                .simulate_distributions
                .commit_intent()
                .ok_or_else(|| String::from("invalid Simulate Distributions configuration"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.simulate_distributions_committed")
        }
        ActiveDialog::ConstantHookPicker { .. } => {
            let intent = app.canvas_dialogs.hook_picker.commit_intent().ok_or_else(|| String::from("no constant hook option selected"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.constant_hook_committed")
        }
        ActiveDialog::Checkpoints => commit_checkpoints_dialog(app),
        ActiveDialog::PowerAndSampleSize => commit_power_wizard_dialog(app),
        ActiveDialog::ConvertArchetype { .. } => {
            let payload = crate::egui_shell::dialog_actions::commit_active_dialog_action(app, "ok", &Value::Null).map_err(|e| e.to_string())?;
            app.focus_widget_id = None;
            Ok(UiEventOutcome {
                handled: true,
                action: String::from("dialog.convert_archetype"),
                command_id: Some(String::from("table.convertArchetype")),
                command_result: Some(payload),
            })
        }
        ActiveDialog::ChangeGraphType { .. } => {
            let intent = app
                .canvas_dialogs
                .change_graph_type
                .commit_intent_for_doc(Some(app.document()))
                .ok_or_else(|| String::from("no graph preset selected for Change Graph Type"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.change_graph_type_committed")
        }
        ActiveDialog::PairwiseComparisons { .. } => {
            let intents = app.canvas_dialogs.pairwise.commit_intents();
            commit_modal_intent_batch(app, intents.into_iter().map(|i| (i.command_id, i.params)), "dialog.pairwise_committed")
        }
        ActiveDialog::BubblePlotInspector { .. } => {
            let intent = app.canvas_dialogs.bubble_plot.commit_intent().ok_or_else(|| String::from("no bubble plot graph target selected"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.bubble_plot_committed")
        }
        ActiveDialog::InsertModelEquation { .. } => {
            let doc = app.document().clone();
            let intent = app
                .canvas_dialogs
                .insert_model_equation
                .commit_intent(Some(&doc))
                .ok_or_else(|| String::from("no model equation result sheet selected"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.insert_model_equation_committed")
        }
        ActiveDialog::ApplyStyleFrom { .. } => {
            let intent =
                app.canvas_dialogs.apply_style.commit_intent().ok_or_else(|| String::from("no donor graph selected for Apply Style From"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.apply_style_committed")
        }
        ActiveDialog::ChangeDataAnalyzed { .. } => {
            let mut intent =
                app.canvas_dialogs.change_data.commit_intent().ok_or_else(|| String::from("no compatible replacement data sheet selected"))?;
            if let Some(obj) = intent.params.as_object_mut() {
                obj.insert(String::from("allow_failed"), Value::Bool(true));
            }
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.change_data_committed")
        }
        ActiveDialog::FormatSelectedPoints { .. } => commit_format_points_dialog(app),
        ActiveDialog::PageLayoutComposer { .. } => {
            let intents = app.canvas_dialogs.page_layout.commit_intents();
            commit_modal_intent_batch(app, intents.into_iter().map(|i| (i.command_id, i.params)), "dialog.page_layout_committed")
        }
        ActiveDialog::CreateGraph { .. } => {
            let intent = app.canvas_dialogs.create_graph.commit_intent().ok_or_else(|| String::from("no source data sheet selected"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.create_graph_committed")
        }
        ActiveDialog::EqualizeScaling { .. } => {
            let intent =
                app.canvas_dialogs.equalize_scaling.commit_intent().ok_or_else(|| String::from("no live graph panels available to equalize"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.equalize_scaling_committed")
        }
        ActiveDialog::FormatEmbeddedTable { .. } => {
            let doc = app.document().clone();
            let intent = app.canvas_dialogs.format_embedded_table.commit_intent(&doc).ok_or_else(|| String::from("no embedded table selected"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.format_embedded_table_committed")
        }
        ActiveDialog::FormatImage { .. } => {
            let intent = app.canvas_dialogs.format_image.commit_intent().ok_or_else(|| String::from("no embedded image selected"))?;
            commit_modal_intent(app, &intent.command_id, intent.params, "dialog.format_image_committed")
        }
        _ => Ok(finish_modal_commit(app, "dialog.closed", None, None)),
    }
}

fn commit_export_figure_dialog(app: &mut UiApp, sheet_id: &SheetId) -> Result<UiEventOutcome, String> {
    let selected_renderables = crate::egui_shell::app_modals::gallery_selected_renderable_ids(app);
    let batch_scope = app.egui_views.app_modals.export_selected_gallery_scope && !selected_renderables.is_empty();
    let export_emf = app.egui_views.app_modals.export_emf_selected;
    let (format, opts_snapshot) = {
        let export_opts = &app.canvas_dialogs.export_figure;
        (
            export_opts.format,
            json!({
                "transparent_bg": export_opts.transparent_bg,
                "color_space": export_opts.color_space,
                "unit": export_opts.unit,
                "emf": export_emf,
            }),
        )
    };
    let (cmd_used, mut payload) = if batch_scope && !export_emf && matches!(format, ExportFigureFormat::Pdf) && selected_renderables.len() >= 2 {
        let (_, mut params) = crate::egui_shell::app_modals::export_figure_command_and_params(app, false, &selected_renderables[0], false);
        if let Some(obj) = params.as_object_mut() {
            obj.remove("sheet_id");
            let ids: Vec<&str> = selected_renderables.iter().map(SheetId::as_str).collect();
            obj.insert(String::from("sheet_ids"), json!(ids));
        }
        let out = app.execute_command("export.pdf", params).map_err(|e| e.to_string())?;
        (String::from("export.pdf"), out.payload)
    } else if batch_scope {
        let mut last_cmd = String::new();
        let mut payloads = Vec::with_capacity(selected_renderables.len());
        for sid in &selected_renderables {
            let is_layout = app.document().layout_sheet(sid).is_some();
            let (cmd, params) = crate::egui_shell::app_modals::export_figure_command_and_params(app, is_layout, sid, export_emf);
            last_cmd = String::from(cmd);
            let out = app.execute_command(cmd, params).map_err(|e| e.to_string())?;
            payloads.push(out.payload);
        }
        (last_cmd, json!({ "exports": payloads }))
    } else {
        let is_layout = app.document().layout_sheet(sheet_id).is_some();
        let (cmd, params) = crate::egui_shell::app_modals::export_figure_command_and_params(app, is_layout, sheet_id, export_emf);
        let out = app.execute_command(cmd, params).map_err(|e| e.to_string())?;
        (String::from(cmd), out.payload)
    };
    app.egui_views.app_modals.export_emf_selected = false;
    app.egui_views.app_modals.export_selected_gallery_scope = false;
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("export_options"), opts_snapshot);
    }
    Ok(finish_modal_commit(app, "dialog.export_committed", Some(cmd_used), Some(payload)))
}

fn commit_checkpoints_dialog(app: &mut UiApp) -> Result<UiEventOutcome, String> {
    let name = app.canvas_dialogs.checkpoints.name_draft.trim().to_owned();
    if name.is_empty() {
        return Err(String::from("Enter a checkpoint name before saving."));
    }
    let mut params = Map::new();
    params.insert(String::from("name"), Value::String(name));
    let note = app.canvas_dialogs.checkpoints.note_draft.trim().to_owned();
    if !note.is_empty() {
        params.insert(String::from("note"), Value::String(note));
    }
    let out = app.execute_command("project.createCheckpoint", Value::Object(params)).map_err(|e| e.to_string())?;
    let doc = app.document().clone();
    app.canvas_dialogs.checkpoints.name_draft = format!("Checkpoint {}", doc.checkpoints.len() + 1);
    app.canvas_dialogs.checkpoints.note_draft.clear();
    app.interaction.text_field_buffers.remove("checkpoints.name");
    app.interaction.text_field_buffers.remove("checkpoints.note");
    Ok(UiEventOutcome {
        handled: true,
        action: String::from("dialog.checkpoint_created"),
        command_id: Some(String::from("project.createCheckpoint")),
        command_result: Some(out.payload),
    })
}

pub(crate) fn commit_power_wizard_create(app: &mut UiApp, action: &str) -> Result<Value, curvebook_engine::EngineError> {
    let created = app.execute_power_wizard_create()?;
    let state_copy = app.canvas_dialogs.power_wizard.clone();
    app.power_wizards_by_sheet.insert(created.result_sheet_id.clone(), state_copy);
    app.canvas_dialogs.close_dialog();
    app.sync_views();
    Ok(json!({
        "action": action,
        "created": true,
        "result_sheet_id": created.result_sheet_id.as_str(),
        "graph_sheet_id": created.graph_sheet_id.as_ref().map(SheetId::as_str),
        "data_sheet_id": created.data_sheet_id.as_str(),
        "info_sheet_id": created.info_sheet_id.as_ref().map(SheetId::as_str),
    }))
}

fn commit_power_wizard_dialog(app: &mut UiApp) -> Result<UiEventOutcome, String> {
    if app.canvas_dialogs.power_wizard.stage != PowerWizardStage::Results {
        let next = app.canvas_dialogs.power_wizard.advance()?;
        return Ok(UiEventOutcome { handled: true, action: format!("dialog.power_advance:{}", next.label()), ..Default::default() });
    }
    let payload = commit_power_wizard_create(app, "create").map_err(|e| e.to_string())?;
    app.focus_widget_id = None;
    Ok(UiEventOutcome {
        handled: true,
        action: String::from("dialog.power_created"),
        command_id: Some(String::from("ui.powerWizard.create")),
        command_result: Some(payload),
    })
}

fn commit_format_points_dialog(app: &mut UiApp) -> Result<UiEventOutcome, String> {
    if app.canvas_dialogs.format_points.selected_points.is_empty()
        && let Some(gid) = app.canvas_dialogs.format_points.graph_sheet_id.clone()
    {
        let targets = crate::modal_predicates::resolve_format_points_targets_for_graph(app, &gid);
        if !targets.is_empty() {
            app.canvas_dialogs.format_points.set_selected_targets(targets);
        }
    }
    let mut pairs: Vec<(String, Value)> = Vec::new();
    if let Some(intent) = app.canvas_dialogs.format_points.build_commit_intent() {
        pairs.push((intent.command_id, intent.params));
    }
    let scene = app.canvas_dialogs.format_points.graph_sheet_id.as_ref().and_then(|gid| app.session().render_sheet_scene(gid).ok());
    let doc = app.document().clone();
    for intent in app.canvas_dialogs.format_points.build_row_label_intents_for_scene(&doc, scene.as_ref()) {
        pairs.push((intent.command_id, intent.params));
    }
    commit_modal_intent_batch(app, pairs, "dialog.format_points_committed")
}

/// Cross-host clipboard export payload assembled from any sheet kind in [`UiApp`].
pub enum SheetClipboardPayload {
    /// Multi-flavor vector/raster figure bundle with optional companion TSV data.
    Bundle { bundle: Box<crate::os_integration::ClipboardBundle>, tsv: Option<String> },
    /// Plain TSV text payload for Data, Result, or Info sheets.
    TextOnly { tsv: String },
}

/// Resolve `sheet_id` (falling back to the active sheet, then the first graph/layout/data/result/info
/// sheet) and assemble a [`SheetClipboardPayload`] at `dpi`.
///
/// # Errors
/// Returns an error string when the target sheet is missing, no copyable sheet exists, or bundle
/// generation fails.
pub fn build_sheet_clipboard_payload(app: &mut UiApp, sheet_id: Option<&str>, dpi: u16) -> Result<SheetClipboardPayload, String> {
    use crate::os_integration::ClipboardBundle;

    let doc = app.document();
    let target_id = if let Some(raw) = sheet_id {
        let sid = SheetId::from(raw);
        if doc.sheet_section(&sid).is_none() {
            return Err(format!("sheet `{raw}` not found for clipboard export"));
        }
        sid
    } else if let Some(active) = doc.active_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()) {
        active.clone()
    } else if let Some(sid) = doc
        .graph_sheets
        .first()
        .map(|s| &s.id)
        .or_else(|| doc.layout_sheets.first().map(|s| &s.id))
        .or_else(|| doc.data_sheets.first().map(|s| &s.id))
        .or_else(|| doc.result_sheets.first().map(|s| &s.id))
        .or_else(|| doc.info_sheets.first().map(|s| &s.id))
    {
        sid.clone()
    } else {
        return Err(String::from("no printable graph/layout or data sheet available for clipboard export"));
    };

    let dec = app.locale_preset.decimal_separator;
    match doc.sheet_section(&target_id) {
        Some(curvebook_doc::SheetSection::Data) => {
            let ds = doc.data_sheet(&target_id).ok_or_else(|| format!("data sheet `{target_id}` not found for clipboard export"))?;
            let is_active = doc.active_sheet_id.as_ref() == Some(&target_id);
            let selected = is_active
                .then(|| app.grid.tool.selection_bounds())
                .flatten()
                .and_then(|(lo, hi)| {
                    serde_json::from_value(json!({
                        "start": { "row": lo.row, "col": lo.col, "subcol": lo.subcol },
                        "end": { "row": hi.row, "col": hi.col, "subcol": hi.subcol },
                    }))
                    .ok()
                })
                .map(|range| ClipboardBundle::tsv_from_datasheet_range(ds, range, dec))
                .filter(|b| !b.is_empty());
            let tsv = match selected {
                Some(block) => block,
                None => ClipboardBundle::tsv_from_datasheet(ds, dec)?,
            };
            Ok(SheetClipboardPayload::TextOnly { tsv })
        }
        Some(curvebook_doc::SheetSection::Graphs) => {
            let gs = doc.graph_sheet(&target_id).ok_or_else(|| format!("graph sheet `{target_id}` not found for clipboard export"))?;
            let tsv = doc.data_sheet(&gs.spec.primary_source_sheet_id).map(|ds| ClipboardBundle::tsv_from_datasheet(ds, dec)).transpose()?;
            let bundle = ClipboardBundle::from_sheet(app.session(), &target_id, dpi)?;
            Ok(SheetClipboardPayload::Bundle { bundle: Box::new(bundle), tsv })
        }
        Some(curvebook_doc::SheetSection::Layouts) => {
            let bundle = ClipboardBundle::from_sheet(app.session(), &target_id, dpi)?;
            Ok(SheetClipboardPayload::Bundle { bundle: Box::new(bundle), tsv: None })
        }
        Some(curvebook_doc::SheetSection::Analyses) => {
            let rs = doc.result_sheet(&target_id).ok_or_else(|| format!("result sheet `{target_id}` not found for clipboard export"))?;
            let mut lines = Vec::new();
            if let Some(tab) = rs.tabs.first() {
                if !tab.column_headers.is_empty() {
                    lines.push(tab.column_headers.join("\t"));
                }
                for row in &tab.rows {
                    let cols: Vec<String> = row
                        .iter()
                        .map(|cell| crate::dialogs_canvas::ResultSheetViewState::format_result_cell(cell, rs.analysis.p_value_format))
                        .collect();
                    lines.push(cols.join("\t"));
                }
            } else {
                lines.push(rs.title().to_owned());
            }
            Ok(SheetClipboardPayload::TextOnly { tsv: lines.join("\n") })
        }
        Some(curvebook_doc::SheetSection::Info) => {
            let info = doc.info_sheet(&target_id).ok_or_else(|| format!("info sheet `{target_id}` not found for clipboard export"))?;
            let mut lines = vec![info.title.clone()];
            if !info.notes_markdown.is_empty() {
                lines.push(info.notes_markdown.clone());
            }
            for c in &info.constants {
                lines.push(format!("{}\t{:?}", c.name, c.value));
            }
            Ok(SheetClipboardPayload::TextOnly { tsv: lines.join("\n") })
        }
        None => Err(format!("sheet `{target_id}` not found for clipboard export")),
    }
}

/// Interactive dialog, wizard, or inline editor opened directly on [`UiApp`] when a menu/shortcut
/// command needs user-supplied parameters rather than executing a headless engine command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostDialogOpener {
    WelcomeEmptyTable,
    WelcomeOpenProject,
    WelcomeFromTemplate,
    ImportWizardPaste,
    ImportWizardPasteLink,
    ImportDataPreview,
    VariablesDialog,
    EditAnalysisParameters,
    ChangeDataAnalyzed,
    ApplyStyleFrom,
    InfoNotesEditor,
    InfoConstantHookPicker,
    Checkpoints,
    CommandPalette,
    Preferences,
    DeleteSheetConfirm,
}

/// Resolved desktop command dispatch plan produced by [`resolve_host_command_route`].
#[derive(Debug, Clone, PartialEq)]
pub enum HostCommandRoute {
    /// Window lifecycle or host clipboard command handled directly by the host runtime.
    HostAction { action: &'static str },
    /// UI command executed through [`crate::dispatch_ui_command`].
    UiCommand { ui_command_id: String, params: Value },
    /// Interactive UI dialog, wizard, or inline editor opened directly on [`UiApp`].
    UiDialogOpener { kind: HostDialogOpener, target_sheet_id: Option<String>, query: Option<String> },
    /// Engine command executed with non-null context parameters synthesized from active [`UiApp`] state.
    EngineCommand { engine_command_id: String, params: Value },
}

impl HostCommandRoute {
    const fn host(action: &'static str) -> Self {
        Self::HostAction { action }
    }

    fn ui(id: &str, params: Value) -> Self {
        Self::UiCommand { ui_command_id: id.to_owned(), params }
    }

    fn ui_sheet(id: &str, target: Option<SheetId>) -> Self {
        Self::ui(id, sheet_id_obj_or_empty(target))
    }

    fn engine(id: &str, params: Value) -> Self {
        Self::EngineCommand { engine_command_id: id.to_owned(), params }
    }

    fn dialog(kind: HostDialogOpener, target: Option<SheetId>, query: Option<&str>) -> Self {
        Self::UiDialogOpener { kind, target_sheet_id: target.map(|id| id.as_str().to_owned()), query: query.map(str::to_owned) }
    }
}

fn canvas_preset_route(target: Option<SheetId>, variant: Option<&str>) -> HostCommandRoute {
    let mut params = sheet_id_obj_or_empty(target);
    if let Some(obj) = params.as_object_mut() {
        obj.insert(String::from("preset"), Value::String(variant.unwrap_or("SingleColumn88mm").to_owned()));
        obj.insert(String::from("resize_mode"), Value::String(String::from("KeepTypographyPt")));
    }
    HostCommandRoute::ui("ui.canvas.applyPreset", params)
}

fn inspector_tab_route(doc: &ProjectDocument, tab: &str) -> HostCommandRoute {
    let mut params = sheet_id_obj_or_empty(resolve_graph_sheet_id(doc));
    if let Some(obj) = params.as_object_mut() {
        obj.insert(String::from("tab"), Value::String(tab.to_owned()));
    }
    HostCommandRoute::ui("ui.inspector.open", params)
}

fn required_sheet_engine_route(target: Option<SheetId>, missing_msg: impl FnOnce() -> String, cmd: &str) -> Result<Option<HostCommandRoute>, String> {
    let id = target.ok_or_else(missing_msg)?;
    Ok(Some(HostCommandRoute::engine(cmd, json!({ "sheet_id": id.as_str() }))))
}

/// Resolve how a menu bar, toolbar, context menu, or shortcut command ID should be dispatched in
/// the desktop shell without passing `Value::Null` to schema-validated commands.
///
/// Supports optional `:variant` suffixes for submenu choices such as `ui.theme.set:dark`,
/// `ui.locale.set:de`, `ui.previewFilter.set:deuteranopia`, and `ui.canvas.applyPreset:Slide16x9`.
///
/// # Errors
/// Returns a descriptive error string when `command_id` is empty or lacks a required active target
/// sheet/cell in the current document.
pub fn resolve_host_command_route(app: &UiApp, session_file_path: Option<&Path>, command_id: &str) -> Result<HostCommandRoute, String> {
    let trimmed = command_id.trim();
    if trimmed.is_empty() {
        return Err(String::from("command_id must not be empty"));
    }
    let (base_cmd, variant) = split_variant_command(trimmed);
    if let Some(btn) = TOOLBAR_BUTTONS.iter().find(|b| b.id == base_cmd) {
        return resolve_host_command_route(app, session_file_path, btn.command_id);
    }
    let doc = app.document();

    if let Some(route) = resolve_host_or_ui_route(app, doc, base_cmd, variant)? {
        return Ok(route);
    }
    if let Some(route) = resolve_project_or_sheet_route(doc, session_file_path, base_cmd)? {
        return Ok(route);
    }
    if let Some(route) = resolve_table_route(app, doc, base_cmd)? {
        return Ok(route);
    }
    if let Some(route) = resolve_analysis_export_graph_layout_info_route(doc, base_cmd, variant)? {
        return Ok(route);
    }

    Ok(HostCommandRoute::engine(base_cmd, json!({})))
}

fn resolve_host_or_ui_route(app: &UiApp, doc: &ProjectDocument, base_cmd: &str, variant: Option<&str>) -> Result<Option<HostCommandRoute>, String> {
    let route = match base_cmd {
        "window.new" | "file.newWindow" => HostCommandRoute::host("window.new"),
        "window.close" | "file.close" => HostCommandRoute::host("window.close"),
        "file.quit" | "app.quit" => HostCommandRoute::host("app.quit"),
        "edit.cut" => HostCommandRoute::host("edit.cut"),
        "edit.copy" => HostCommandRoute::host("edit.copy"),
        "ui.clipboard.copyForSlides" => HostCommandRoute::host("ui.clipboard.copyForSlides"),
        "edit.paste" => HostCommandRoute::host("edit.paste"),
        "table.pasteTranspose" => HostCommandRoute::host("table.pasteTranspose"),
        "toolbar.format" => HostCommandRoute::ui_sheet("ui.inspector.open", resolve_graph_sheet_id(doc)),
        "file.print" => HostCommandRoute::ui_sheet("ui.print.open", resolve_any_sheet_id(doc)),
        "ui.import.data.open" => HostCommandRoute::dialog(HostDialogOpener::ImportDataPreview, None, None),
        "ui.export.allTablesCsv" => HostCommandRoute::ui("ui.export.allTablesCsv.open", json!({})),
        "ui.theme.set" => HostCommandRoute::ui("ui.theme.set", json!({ "mode": variant.unwrap_or_else(|| next_theme_mode_name(app.theme.mode)) })),
        "ui.previewFilter.set" => {
            HostCommandRoute::ui("ui.previewFilter.set", json!({ "filter": variant.unwrap_or_else(|| next_preview_filter_name(app.preview_filter)) }))
        }
        "ui.workspace.preset" => {
            HostCommandRoute::ui("ui.workspace.preset", json!({ "preset": variant.unwrap_or_else(|| app.next_workspace_preset().as_str()) }))
        }
        "ui.workspace.reset" => HostCommandRoute::ui("ui.workspace.reset", json!({})),
        "ui.split.toggle" => match variant {
            Some(v) if !v.eq_ignore_ascii_case("toggle") => HostCommandRoute::ui("ui.split.toggle", json!({ "preset": v })),
            _ => HostCommandRoute::ui("ui.split.toggle", json!({})),
        },
        "ui.inspector.openAxes" => HostCommandRoute::ui_sheet("ui.inspector.openAxes", resolve_graph_sheet_id(doc)),
        "ui.locale.set" => HostCommandRoute::ui("ui.locale.set", json!({ "locale": variant.unwrap_or_else(|| next_locale_code(&app.locale)) })),
        "ui.canvas.applyPreset" => canvas_preset_route(resolve_renderable_sheet_id(doc), variant),
        "ui.shortcut.set" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, None, Some("shortcut")),
        "ui.brush.point" => {
            let params = match (resolve_data_sheet_id(doc), app.grid.tool.active, app.brushed_cell.as_ref()) {
                (Some(id), Some(c), _) => json!({ "sheet_id": id.as_str(), "row": c.row, "col": c.col, "subcol": c.subcol }),
                (_, None, Some(b)) => json!({ "sheet_id": b.sheet_id.as_str(), "row": b.row, "col": b.col, "subcol": b.subcol }),
                (Some(id), None, None) => json!({ "sheet_id": id.as_str(), "row": 0, "col": 0, "subcol": 0 }),
                (None, _, _) => json!({}),
            };
            HostCommandRoute::ui("ui.brush.point", params)
        }
        "ui.result.applyRemediation" => HostCommandRoute::ui_sheet("ui.result.inspectDiagnostics", resolve_result_sheet_id(doc)),
        "ui.table.openFormulaBar" => HostCommandRoute::ui_sheet("ui.table.openFormulaBar", resolve_mv_sheet_id(doc)),
        "ui.event.dispatch" => HostCommandRoute::ui(
            "ui.event.dispatch",
            json!({
                "event": { "PointerMove": { "x": 0.0, "y": 0.0, "modifiers": { "shift": false, "ctrl": false, "alt": false, "meta": false } } },
                "metrics": { "logical_width": 1024.0, "logical_height": 640.0, "scale_factor": 1.0 }
            }),
        ),
        "app.preferences" => HostCommandRoute::dialog(HostDialogOpener::Preferences, None, None),
        cmd if cmd.starts_with("ui.") || matches!(cmd, "app.about" | "app.cite" | "app.feedback" | "app.manual") => {
            HostCommandRoute::ui(cmd, json!({}))
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

fn resolve_project_or_sheet_route(
    doc: &ProjectDocument,
    session_file_path: Option<&Path>,
    base_cmd: &str,
) -> Result<Option<HostCommandRoute>, String> {
    let route = match base_cmd {
        "edit.undo" | "edit.redo" | "file.new" | "project.new" | "project.inspect" | "project.recalculate" | "layout.create" => {
            HostCommandRoute::engine(base_cmd, json!({}))
        }
        "project.open" | "project.merge" | "file.open" | "file.open_unpacked_dir" => {
            HostCommandRoute::dialog(HostDialogOpener::WelcomeOpenProject, None, None)
        }
        "project.instantiateTemplate" => HostCommandRoute::dialog(HostDialogOpener::WelcomeFromTemplate, None, None),
        "project.save" | "file.save" | "project.saveAs" | "file.save_as" => {
            let params = match session_file_path {
                Some(path) => json!({ "path": path.to_string_lossy(), "unpacked": curvebook_format::is_unpacked_project_dir(path) }),
                None => json!({ "return_bytes": true }),
            };
            HostCommandRoute::engine("project.save", params)
        }
        "project.saveTemplate" | "project.exportPzfx" | "project.exportPrism" => HostCommandRoute::engine(base_cmd, json!({ "return_bytes": true })),
        "project.createCheckpoint" | "project.listCheckpoints" | "project.restoreCheckpoint" | "project.deleteCheckpoint" => {
            HostCommandRoute::dialog(HostDialogOpener::Checkpoints, None, None)
        }
        "sheet.rename" | "sheet.updateFloatingNote" | "sheet.deleteFloatingNote" => {
            HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_any_sheet_id(doc), Some(base_cmd))
        }
        "sheet.createData" => HostCommandRoute::dialog(HostDialogOpener::WelcomeEmptyTable, None, None),
        "sheet.clonePipeline" => HostCommandRoute::ui_sheet("ui.clonePipeline.open", resolve_any_sheet_id(doc)),
        "sheet.extractResultTab" => {
            HostCommandRoute::ui_sheet("ui.analyze.open", resolve_result_sheet_id(doc).or_else(|| resolve_data_sheet_id(doc)))
        }
        "sheet.reorder" => HostCommandRoute::engine("sheet.reorder", build_sheet_reorder_params(doc)?),
        "sheet.delete" => {
            let Some(active_id) = doc.active_sheet_id.clone() else {
                return Err(String::from("no active sheet available for `sheet.delete`"));
            };
            HostCommandRoute::dialog(HostDialogOpener::DeleteSheetConfirm, Some(active_id), None)
        }
        "sheet.duplicate"
        | "sheet.duplicateFamily"
        | "sheet.freeze"
        | "sheet.unfreeze"
        | "sheet.select"
        | "sheet.clearOrigin"
        | "sheet.addFloatingNote" => {
            return required_sheet_engine_route(resolve_any_sheet_id(doc), || format!("no active sheet available for `{base_cmd}`"), base_cmd);
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

fn build_sheet_reorder_params(doc: &ProjectDocument) -> Result<Value, String> {
    let sheet_id = resolve_any_sheet_id(doc).ok_or_else(|| String::from("no active sheet available for `sheet.reorder`"))?;
    let (current_idx, len) = match doc.sheet_section(&sheet_id) {
        Some(SheetSection::Data) => (doc.data_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.data_sheets.len()),
        Some(SheetSection::Info) => (doc.info_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.info_sheets.len()),
        Some(SheetSection::Analyses) => (doc.result_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.result_sheets.len()),
        Some(SheetSection::Graphs) => (doc.graph_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.graph_sheets.len()),
        Some(SheetSection::Layouts) => (doc.layout_sheets.iter().position(|s| s.id == sheet_id).unwrap_or(0), doc.layout_sheets.len()),
        None => (0, 1),
    };
    let next_idx = if len > 1 { (current_idx + 1) % len } else { current_idx };
    Ok(json!({ "sheet_id": sheet_id.as_str(), "index": next_idx }))
}

fn resolve_table_route(app: &UiApp, doc: &ProjectDocument, base_cmd: &str) -> Result<Option<HostCommandRoute>, String> {
    let route = match base_cmd {
        "table.exclusionAuditReport" | "table.simulateXy" => HostCommandRoute::engine(base_cmd, json!({})),
        "table.setCell" | "table.setCells" | "table.setXCells" | "table.clearCells" | "table.excludeCells" => {
            HostCommandRoute::engine(base_cmd, build_table_context_params(app, doc, base_cmd)?)
        }
        "table.excludeCellsWithReason" => HostCommandRoute::ui_sheet("ui.grid.excludeWithReason", resolve_data_sheet_id(doc)),
        "table.insertRows" | "table.insertColumn" => HostCommandRoute::ui_sheet("ui.table.insertColumnOrRows.open", resolve_data_sheet_id(doc)),
        "table.randomizeGroups" => HostCommandRoute::ui("ui.table.randomizeGroups", json!({})),
        "table.randomSampleRows" => {
            let params = resolve_data_sheet_id(doc).map_or_else(|| json!({}), |id| json!({ "source_sheet_id": id.as_str() }));
            HostCommandRoute::ui("ui.table.randomSampleRows", params)
        }
        "table.simulateDistributions" => HostCommandRoute::ui("ui.table.simulateDistributions", json!({})),
        "table.convertArchetype" | "table.setSubcolumnMode" => {
            HostCommandRoute::ui_sheet("ui.table.convertArchetype.open", resolve_data_sheet_id(doc))
        }
        "table.importPlateMap" => HostCommandRoute::ui("ui.import.reshape.open", json!({ "mode": "Plate96" })),
        "table.importTidyLong" => HostCommandRoute::ui("ui.import.reshape.open", json!({ "mode": "TidyLongPivot" })),
        "table.setCalculatedVariable" => {
            HostCommandRoute::ui_sheet("ui.table.openFormulaBar", resolve_mv_sheet_id(doc).or_else(|| resolve_data_sheet_id(doc)))
        }
        "table.unlinkCalculatedVariable" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_mv_sheet_id(doc), Some(base_cmd)),
        "table.setVariableRole" | "table.recodeLevels" | "table.setCategoricalOrder" => {
            HostCommandRoute::dialog(HostDialogOpener::VariablesDialog, resolve_mv_sheet_id(doc), None)
        }
        "table.paste" => HostCommandRoute::dialog(HostDialogOpener::ImportWizardPaste, active_data_sheet_id(doc), None),
        "table.sortRows" => {
            let Some(ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) else {
                return Err(String::from("Select a Data table first"));
            };
            if ds.frozen {
                return Err(String::from("Data sheet is frozen (read-only)."));
            }
            if ds.archetype.row_count() < 2 {
                return Err(String::from("At least 2 rows are required to sort."));
            }
            HostCommandRoute::engine("table.sortRows", build_sort_rows_params(app, "table.sortRows", None))
        }
        "table.pasteLink" => HostCommandRoute::dialog(HostDialogOpener::ImportWizardPasteLink, active_data_sheet_id(doc), None),
        "table.importXlsx" | "table.importCsv" => HostCommandRoute::dialog(HostDialogOpener::ImportDataPreview, active_data_sheet_id(doc), None),
        "table.importPrism" | "table.importPzfx" => {
            HostCommandRoute::dialog(HostDialogOpener::CommandPalette, active_data_sheet_id(doc), Some(base_cmd))
        }
        "table.setRowTitles" | "table.setGroupTitles" | "table.setTitles" | "table.setSubcolumnTitles" => {
            HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_data_sheet_id(doc), Some(base_cmd))
        }
        "table.setDisplayDecimals" => {
            return required_sheet_engine_route(
                resolve_data_sheet_id(doc),
                || String::from("no data sheet available for `table.setDisplayDecimals`"),
                "table.setDisplayDecimals",
            );
        }
        "table.exportCsv" => {
            let target = doc
                .active_sheet_id
                .as_ref()
                .filter(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some())
                .cloned()
                .or_else(|| resolve_data_sheet_id(doc))
                .or_else(|| resolve_result_sheet_id(doc));
            return required_sheet_engine_route(
                target,
                || String::from("no data or result sheet available for `table.exportCsv`"),
                "table.exportCsv",
            );
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

fn cell_value_to_json(val: &CellValue) -> Value {
    match val {
        CellValue::Empty => Value::Null,
        CellValue::Number(n) => json!(n),
        CellValue::Text(s) => json!(s),
    }
}

fn first_editable_col_idx(ds: &curvebook_doc::DataSheet) -> usize {
    if let TableArchetype::MultipleVariables(mv) = &ds.archetype
        && let Some(idx) = mv.variables.iter().position(|v| !matches!(v.source, VariableSource::Calculated { .. }))
    {
        return idx;
    }
    0
}

fn build_table_context_params(app: &UiApp, doc: &ProjectDocument, cmd: &str) -> Result<Value, String> {
    if cmd == "table.setXCells" {
        let id = resolve_xy_or_data_sheet_id(doc).ok_or_else(|| format!("no data sheet available for `{cmd}`"))?;
        let ds = doc.data_sheet(&id).ok_or_else(|| format!("data sheet `{id}` not found"))?;
        let row_limit = ds.archetype.row_count().max(1);
        let (raw_row, subcol) = app.grid.active_x_cell_for_sheet(&id).unwrap_or((0, 0));
        let row = raw_row.min(row_limit - 1);
        let existing = ds.x_or_time_cell(row, subcol).map_or(Value::Null, |c| cell_value_to_json(&c.value));
        return Ok(json!({ "sheet_id": id.as_str(), "row": row, "subcol": subcol, "value": existing }));
    }

    let id = resolve_data_sheet_id(doc).ok_or_else(|| format!("no data sheet available for `{cmd}`"))?;
    let ds = doc.data_sheet(&id).ok_or_else(|| format!("data sheet `{id}` not found"))?;
    let total_rows = ds.archetype.row_count();
    let total_cols = ds.archetype.column_count();
    if total_rows == 0 || total_cols == 0 {
        return Err(format!("data sheet `{id}` has no data cells for `{cmd}`"));
    }

    if cmd == "table.excludeCells"
        && let Some((x_row, x_subcol)) = app.grid.active_x_cell_for_sheet(&id)
        && matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_))
    {
        let row = x_row.min(total_rows - 1);
        let cur_excl = ds.x_or_time_cell(row, x_subcol).is_some_and(|c| c.excluded);
        return Ok(json!({ "sheet_id": id.as_str(), "target": "x", "row": row, "subcol": x_subcol, "excluded": !cur_excl }));
    }

    let bounds = app.grid.selection_bounds_for_sheet(&id);
    let fallback_col = first_editable_col_idx(ds).min(total_cols - 1);
    let active = app.grid.tool.active.unwrap_or_default();
    let row = active.row.min(total_rows - 1);
    let col = if active.col < total_cols { active.col } else { fallback_col };
    let subcol = active.subcol;

    match cmd {
        "table.setCell" => {
            let existing = ds.cell(CellCoord::new(row, col, subcol)).map_or(Value::Null, |c| cell_value_to_json(&c.value));
            Ok(json!({ "sheet_id": id.as_str(), "row": row, "col": col, "subcol": subcol, "value": existing }))
        }
        "table.setCells" => {
            let existing = ds.cell(CellCoord::new(row, col, subcol)).map_or(Value::Null, |c| cell_value_to_json(&c.value));
            Ok(json!({ "sheet_id": id.as_str(), "edits": [{ "row": row, "col": col, "subcol": subcol, "value": existing }] }))
        }
        "table.clearCells" => {
            if let Some(first_req) = app.grid.clipboard_target(ds).clear_cells_requests(ds).into_iter().next() {
                Ok(first_req)
            } else {
                Ok(json!({ "sheet_id": id.as_str(), "row": row, "col": col, "subcol": subcol }))
            }
        }
        "table.excludeCells" => {
            let probe = bounds.map_or_else(
                || CellCoord::new(row, col, subcol),
                |(a, _)| CellCoord::new(a.row.min(total_rows - 1), a.col.min(total_cols - 1), a.subcol),
            );
            let next_excl = !ds.cell(probe).is_some_and(|c| c.excluded);
            if let Some((a, b)) = bounds {
                let start_row = a.row.min(total_rows - 1);
                let end_row = b.row.min(total_rows - 1);
                let start_col = a.col.min(total_cols - 1);
                let end_col = b.col.min(total_cols - 1);
                Ok(json!({
                    "sheet_id": id.as_str(),
                    "excluded": next_excl,
                    "range": {
                        "start": { "row": start_row, "col": start_col, "subcol": a.subcol },
                        "end": { "row": end_row, "col": end_col, "subcol": b.subcol }
                    }
                }))
            } else {
                Ok(json!({ "sheet_id": id.as_str(), "row": row, "col": col, "subcol": subcol, "excluded": next_excl }))
            }
        }
        _ => Ok(json!({ "sheet_id": id.as_str() })),
    }
}

fn resolve_analysis_export_graph_layout_info_route(
    doc: &ProjectDocument,
    base_cmd: &str,
    variant: Option<&str>,
) -> Result<Option<HostCommandRoute>, String> {
    let route = match base_cmd {
        "analyze.run" => HostCommandRoute::engine("analyze.run", json!({})),
        "analysis.add" | "analysis.run" | "stats.run" | "transform.run" | "fit.run" | "stats.pvalueStack" => {
            HostCommandRoute::ui_sheet("ui.analyze.open", resolve_data_sheet_id(doc))
        }
        "fit.listUserEquations" | "fit.getUserEquation" | "fit.saveUserEquation" | "fit.deleteUserEquation" | "fit.cloneBuiltinEquation" => {
            HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_data_sheet_id(doc), Some(base_cmd))
        }
        "analysis.updateParams" => HostCommandRoute::dialog(HostDialogOpener::EditAnalysisParameters, resolve_result_sheet_id(doc), None),
        "analysis.retargetData" => HostCommandRoute::dialog(HostDialogOpener::ChangeDataAnalyzed, resolve_result_sheet_id(doc), None),
        "analysis.exportJson" | "analysis.exportCsv" => {
            return required_sheet_engine_route(resolve_result_sheet_id(doc), || format!("no result sheet available for `{base_cmd}`"), base_cmd);
        }
        "result.generateReport" => {
            let id = resolve_result_sheet_id(doc).ok_or_else(|| String::from("no result sheet available for `result.generateReport`"))?;
            HostCommandRoute::engine("result.generateReport", json!({ "result_sheet_id": id.as_str() }))
        }
        "export.svg" | "file.export_svg" | "export.pdf" | "file.export_pdf" | "export.png" | "file.export_png" | "export.tiff" | "export.jpg" => {
            let engine_id = match base_cmd {
                "file.export_svg" => "export.svg",
                "file.export_pdf" => "export.pdf",
                "file.export_png" => "export.png",
                other => other,
            };
            return required_sheet_engine_route(
                resolve_renderable_sheet_id(doc),
                || format!("no graph or layout sheet available for `{engine_id}`"),
                engine_id,
            );
        }
        "export.pptx" => {
            let id = resolve_renderable_sheet_id(doc).ok_or_else(|| String::from("no graph or layout sheet available for `export.pptx`"))?;
            HostCommandRoute::engine("export.pptx", json!({ "sheet_ids": [id.as_str()] }))
        }
        "export.docx" => {
            if let Some(id) = resolve_renderable_sheet_id(doc) {
                HostCommandRoute::engine("export.docx", json!({ "figure_sheet_ids": [id.as_str()] }))
            } else if let Some(id) = resolve_result_sheet_id(doc) {
                HostCommandRoute::engine("export.docx", json!({ "result_sheet_ids": [id.as_str()] }))
            } else {
                return Err(String::from("no graph, layout, or result sheet available for `export.docx`"));
            }
        }
        "graph.exportSvg" | "graph.exportPdf" | "graph.exportPng" | "graph.exportEmf" => {
            return required_sheet_engine_route(resolve_graph_sheet_id(doc), || format!("no graph sheet available for `{base_cmd}`"), base_cmd);
        }
        "layout.exportEmf" => {
            return required_sheet_engine_route(
                resolve_layout_sheet_id(doc),
                || String::from("no layout sheet available for `layout.exportEmf`"),
                "layout.exportEmf",
            );
        }
        _ => return resolve_graph_layout_info_only_route(doc, base_cmd, variant),
    };
    Ok(Some(route))
}

fn resolve_graph_layout_info_only_route(doc: &ProjectDocument, base_cmd: &str, variant: Option<&str>) -> Result<Option<HostCommandRoute>, String> {
    let route = match base_cmd {
        "graph.create" => {
            let ds_id = resolve_data_sheet_id(doc).ok_or_else(|| String::from("no data sheet available for `graph.create`"))?;
            HostCommandRoute::engine("graph.create", json!({ "data_sheet_id": ds_id.as_str() }))
        }
        "graph.initialize" => {
            return required_sheet_engine_route(
                resolve_uninit_or_graph_sheet_id(doc),
                || String::from("no graph sheet available for `graph.initialize`"),
                "graph.initialize",
            );
        }
        "graph.setKind" => HostCommandRoute::ui_sheet("ui.changeGraphType.open", resolve_graph_sheet_id(doc)),
        "graph.setSpec" | "graph.setSeries" => inspector_tab_route(doc, "data"),
        "graph.setAxes" | "graph.setAdditionalTicks" => inspector_tab_route(doc, "axes"),
        "graph.addComparisonBrackets" | "graph.setCompactLetterDisplay" => {
            HostCommandRoute::ui_sheet("ui.graph.pairwise.open", resolve_graph_sheet_id(doc))
        }
        "graph.setRegressionOverlay" | "graph.addAnnotation" => {
            HostCommandRoute::ui_sheet("ui.graph.insertModelEquation", resolve_graph_sheet_id(doc))
        }
        "graph.formatSelectedPoints" => HostCommandRoute::ui_sheet("ui.formatPoints.open", resolve_graph_sheet_id(doc)),
        "graph.applyStyleFrom" => HostCommandRoute::dialog(HostDialogOpener::ApplyStyleFrom, resolve_graph_sheet_id(doc), None),
        "graph.applyCanvasPreset" => canvas_preset_route(resolve_graph_sheet_id(doc), variant),
        "graph.preflightCheck" => HostCommandRoute::ui_sheet("ui.canvas.preflight", resolve_renderable_sheet_id(doc)),
        "layout.setSpec" | "layout.addPanel" => HostCommandRoute::ui_sheet("ui.layout.composer.open", resolve_layout_sheet_id(doc)),
        "layout.alignOrigins" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.alignOrigins`"))?;
            HostCommandRoute::engine("layout.alignOrigins", json!({ "sheet_id": id.as_str(), "align": true, "normalize_bounds": true }))
        }
        "layout.applyCanvasPreset" => canvas_preset_route(resolve_layout_sheet_id(doc), variant),
        "edit.pasteResultTable" => {
            let src = resolve_result_sheet_id(doc).ok_or_else(|| String::from("no result sheet available for `edit.pasteResultTable`"))?;
            let target =
                resolve_renderable_sheet_id(doc).ok_or_else(|| String::from("no graph or layout sheet available for `edit.pasteResultTable`"))?;
            HostCommandRoute::engine("edit.pasteResultTable", json!({ "source_sheet_id": src.as_str(), "target_sheet_id": target.as_str() }))
        }
        "edit.pasteImage" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_renderable_sheet_id(doc), Some(base_cmd)),
        "graph.insertImage" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_graph_sheet_id(doc), Some(base_cmd)),
        "graph.updateImage" => HostCommandRoute::ui_sheet("ui.image.format.open", resolve_graph_sheet_id(doc)),
        "layout.insertImage" => HostCommandRoute::dialog(HostDialogOpener::CommandPalette, resolve_layout_sheet_id(doc), Some(base_cmd)),
        "layout.updateImage" => HostCommandRoute::ui_sheet("ui.image.format.open", resolve_layout_sheet_id(doc)),
        "layout.equalizeScaling" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.equalizeScaling`"))?;
            HostCommandRoute::engine("layout.equalizeScaling", json!({ "sheet_id": id.as_str(), "mode": "match_smallest" }))
        }
        "layout.reorderPanel" => {
            let id = resolve_layout_sheet_id(doc).ok_or_else(|| String::from("no layout sheet available for `layout.reorderPanel`"))?;
            HostCommandRoute::engine("layout.reorderPanel", json!({ "sheet_id": id.as_str(), "panel_index": 0, "action": "bring_to_front" }))
        }
        "info.setNote" => HostCommandRoute::dialog(HostDialogOpener::InfoNotesEditor, resolve_info_sheet_id(doc), None),
        "info.setConstant" | "info.removeConstant" => {
            HostCommandRoute::dialog(HostDialogOpener::InfoConstantHookPicker, resolve_info_sheet_id(doc), None)
        }
        _ => return Ok(None),
    };
    Ok(Some(route))
}

pub fn open_host_dialog(app: &mut UiApp, opener: HostDialogOpener, target_sheet_id: Option<&str>, query: Option<&str>) -> Result<Value, String> {
    let doc = app.document().clone();
    let parsed_target = target_sheet_id.and_then(|raw| SheetId::try_new(raw).ok());
    let open_welcome = |app: &mut UiApp, mode: WelcomeMode, label: &str| {
        app.nav.welcome.open = true;
        app.nav.welcome.mode = mode;
        Ok(json!({ "dialog": "WelcomeWizard", "mode": label }))
    };
    match opener {
        HostDialogOpener::WelcomeEmptyTable => open_welcome(app, WelcomeMode::EmptyTypedTable, "EmptyTypedTable"),
        HostDialogOpener::WelcomeOpenProject => open_welcome(app, WelcomeMode::TutorialSample, "TutorialSample"),
        HostDialogOpener::WelcomeFromTemplate => open_welcome(app, WelcomeMode::FromTemplate, "FromTemplate"),
        HostDialogOpener::ImportWizardPaste => {
            app.grid.import.open = true;
            app.grid.import.is_live_link = false;
            app.grid.import.origin_kind = ImportOriginKind::Clipboard;
            app.grid.import.target_sheet_id = parsed_target.or_else(|| active_data_sheet_id(&doc));
            Ok(json!({ "dialog": "ImportPasteWizard", "is_live_link": false }))
        }
        HostDialogOpener::ImportWizardPasteLink => {
            app.grid.import.open = true;
            app.grid.import.is_live_link = true;
            app.grid.import.target_sheet_id = parsed_target.or_else(|| active_data_sheet_id(&doc));
            Ok(json!({ "dialog": "ImportPasteWizard", "is_live_link": true }))
        }
        HostDialogOpener::ImportDataPreview => {
            app.open_spreadsheet_import_request(&crate::SpreadsheetImportRequest::choose_file(crate::SpreadsheetImportTrigger::MenuOrCommand))?;
            Ok(json!({ "dialog": "ImportDataPreview" }))
        }
        HostDialogOpener::VariablesDialog => {
            let sid = parsed_target
                .or_else(|| resolve_mv_sheet_id(&doc))
                .ok_or_else(|| String::from("Variables dialog requires a MultipleVariables table"))?;
            let ds = doc.data_sheet(&sid).ok_or_else(|| format!("data sheet `{sid}` not found"))?;
            let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
                return Err(format!("sheet `{sid}` is not a MultipleVariables table"));
            };
            let col = app.grid.tool.active.map_or(0, |c| c.col).min(mv.variables.len().saturating_sub(1));
            app.grid.variables_dialog.open_for_column(ds, col);
            Ok(json!({ "dialog": "VariablesDialog", "sheet_id": sid.as_str(), "column": col }))
        }
        HostDialogOpener::EditAnalysisParameters => {
            let sid = parsed_target
                .or_else(|| resolve_result_sheet_id(&doc))
                .ok_or_else(|| String::from("no result sheet available to edit analysis parameters"))?;
            if !app.canvas_dialogs.open_edit_parameters(&doc, &sid) {
                return Err(format!("result sheet `{sid}` not found"));
            }
            Ok(json!({ "dialog": "EditAnalysisParameters", "result_sheet_id": sid.as_str() }))
        }
        HostDialogOpener::ChangeDataAnalyzed => {
            let sid = parsed_target
                .or_else(|| resolve_result_sheet_id(&doc))
                .ok_or_else(|| String::from("no result sheet available to retarget analyzed data"))?;
            if !app.canvas_dialogs.open_change_data_analyzed(&doc, &sid) {
                return Err(format!("result sheet `{sid}` not found"));
            }
            Ok(json!({ "dialog": "ChangeDataAnalyzed", "result_sheet_id": sid.as_str() }))
        }
        HostDialogOpener::ApplyStyleFrom => {
            let gid =
                parsed_target.or_else(|| resolve_graph_sheet_id(&doc)).ok_or_else(|| String::from("no graph sheet available to copy style onto"))?;
            if !app.canvas_dialogs.open_apply_style_from(&doc, &gid) {
                return Err(format!("graph sheet `{gid}` not found"));
            }
            Ok(json!({ "dialog": "ApplyStyleFrom", "target_graph_id": gid.as_str() }))
        }
        HostDialogOpener::InfoNotesEditor => {
            let iid = parsed_target.or_else(|| resolve_info_sheet_id(&doc)).ok_or_else(|| String::from("no info sheet available to edit notes"))?;
            let notes = doc.info_sheet(&iid).map_or_else(String::new, |i| i.notes_markdown.clone());
            app.inline_editor.begin(InlineEditorTarget::InfoNotes { sheet_id: iid.clone() }, notes);
            Ok(json!({ "editor": "InfoNotes", "sheet_id": iid.as_str() }))
        }
        HostDialogOpener::InfoConstantHookPicker => {
            let iid = parsed_target
                .or_else(|| resolve_info_sheet_id(&doc))
                .or_else(|| resolve_any_sheet_id(&doc))
                .ok_or_else(|| String::from("no info or target sheet available for constant picker"))?;
            app.canvas_dialogs.open_hook_picker(&doc, &iid, None);
            Ok(json!({ "dialog": "ConstantHookPicker", "target_sheet_id": iid.as_str() }))
        }
        HostDialogOpener::Checkpoints => {
            app.canvas_dialogs.open_checkpoints(&doc);
            Ok(json!({ "dialog": "Checkpoints", "count": doc.checkpoints.len() }))
        }
        HostDialogOpener::CommandPalette => {
            app.canvas_dialogs.open_command_palette();
            if let Some(q) = query {
                app.canvas_dialogs.command_palette.query = q.to_owned();
            }
            Ok(json!({ "dialog": "CommandPalette", "query": app.canvas_dialogs.command_palette.query }))
        }
        HostDialogOpener::Preferences => {
            let shortcuts = app.shortcuts.clone();
            app.egui_views.app_modals.open_preferences(&shortcuts, None);
            Ok(json!({ "dialog": "Preferences" }))
        }
        HostDialogOpener::DeleteSheetConfirm => {
            let sid =
                parsed_target.or_else(|| doc.active_sheet_id.clone()).ok_or_else(|| String::from("no active sheet available for `sheet.delete`"))?;
            let mut intents = crate::egui_shell::PendingUiIntents::default();
            intents.push(crate::egui_shell::UiIntent::RequestDeleteSheet { sheet_id: sid.clone() });
            intents.commit_if_settled(app, false).map_err(|err| err.to_string())?;
            let confirmation_required = app.egui_views.leading_dock.delete_confirm.is_some();
            Ok(json!({
                "dialog": if confirmation_required { "NavigatorDeleteConfirm" } else { "DeletedSheet" },
                "sheet_id": sid.as_str(),
                "confirmation_required": confirmation_required,
            }))
        }
    }
}

fn shortcut_uses_desktop_routing(command_id: &str) -> bool {
    if is_desktop_host_routed_command(command_id)
        || matches!(
            command_id,
            "sheet.createData"
                | "ui.analyze.open"
                | "ui.editParams.open"
                | "ui.print.open"
                | "ui.changeGraphType.open"
                | "ui.zoom.in"
                | "ui.zoom.out"
                | "ui.zoom.fitSheet"
                | "app.preferences"
                | "app.quit"
                | "file.quit"
                | "ui.theme.set"
                | "ui.locale.set"
                | "ui.previewFilter.set"
                | "ui.workspace.preset"
                | "ui.workspace.reset"
                | "ui.canvas.applyPreset"
                | "ui.shortcut.set"
                | "ui.result.applyRemediation"
                | "ui.event.dispatch"
        )
    {
        return true;
    }
    cmd::registry()
        .get(command_id)
        .is_some_and(|spec| (spec.input_schema)().get("required").and_then(Value::as_array).is_some_and(|arr| !arr.is_empty()))
}

fn zoom_step_shortcut_targets_canvas(app: &UiApp, command_id: &str) -> bool {
    let doc = app.document();
    let active_is_canvas = !app.nav.welcome.open
        && !app.nav.gallery.open
        && doc.active_sheet_id.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some());
    let default_combo = if command_id == "ui.zoom.in" { "Cmd+=" } else { "Cmd+-" };
    let custom = app.shortcuts.active_combo(command_id).is_some_and(|c| c != default_combo);
    active_is_canvas || custom
}

/// Match a customized key combination in `app.shortcuts` to a desktop-routed command ID.
#[must_use]
pub fn match_routed_host_shortcut(app: &UiApp, key: &str, modifiers: KeyModifiers) -> Option<String> {
    if (modifiers.meta || modifiers.ctrl) && !modifiers.alt && !modifiers.shift && key.eq_ignore_ascii_case("v") {
        // Let clipboard paste shortcut use host pasteboard instead of opening Paste Special wizard.
        return None;
    }
    let on_result_sheet = app.is_result_sheet_shortcut_context();
    for candidate in build_shortcut_candidates(key, modifiers) {
        if let Some(matched) = app.shortcuts.handle_key_combo_for_context(&candidate, on_result_sheet)
            && shortcut_uses_desktop_routing(&matched.command_id)
        {
            if matches!(matched.command_id.as_str(), "ui.zoom.in" | "ui.zoom.out") && !zoom_step_shortcut_targets_canvas(app, &matched.command_id) {
                return None;
            }
            return Some(matched.command_id);
        }
    }
    None
}
