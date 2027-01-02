//! Host preference fingerprinting, command variant parsing, and read-only classification.

use curvebook_engine::cmd;
use curvebook_palette::CanvasPreviewFilter;
use serde_json::{Map, Value};

use crate::UiApp;
use crate::i18n::{BETA_ACTIVE_LOCALES, LOCALES, normalize_locale};
use crate::theme::UiThemeMode;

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
            | "help.copy_troubleshooting_info"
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
            | "ui.select.all"
            | "ui.select.row"
            | "ui.select.column"
            | "ui.select.xColumn"
            | "ui.select.excludedCells"
            | "ui.clipboard.copy"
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
            | "view.zoomActualSize"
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
            | "edit.copyGraphStyle"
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
            | "ui.result.copyAiBundle"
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
            | "ui.table.fillSeries.open"
            | "ui.graph.linkConstant.open"
            | "ui.graph.goToSourceData"
            | "ui.links.authorizeExternal"
            | "ui.links.relinkExternal"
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

fn value_has_non_null_path_param(val: &Value, depth: usize) -> bool {
    if depth > MAX_READ_ONLY_NESTING_DEPTH {
        return true;
    }
    match val {
        Value::Object(map) => map.iter().any(|(key, v)| {
            let is_path_key = curvebook_platform::PATH_PARAM_KEYS.contains(&key.as_str());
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
