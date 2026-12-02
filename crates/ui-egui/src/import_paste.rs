//! Cross-platform Import / Paste Special state and commit pipeline (`ImportReshape` / `Paste Special`).

use curvebook_doc::{
    Cell, CellCoord, CiBound, DataSheet, ImportFilterSpec, ImportPlacementSpec, PlacementMode, ResultCell, SheetId, TableArchetype, TableKind,
    infer_number_separators,
};
use curvebook_format::{CsvOptions, collapse_merged_header_rows, parse_delimited_records, write_delimited_records};
use curvebook_transform::{
    PlateGeometry, PlateMapTemplate, PlateWellRole, TargetArchetypeKind, map_plate_to_datasheet, pivot_tidy_long_to_datasheet,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::UiApp;
use crate::grid_view::{ImportOriginKind, ImportReshapeMode, format_cell_display, parse_localized_number_input};
use crate::i18n::LocalePreset;

const WID_TITLE: &str = "import_paste.input.title";
const WID_X_TITLE: &str = "import_paste.input.x_title";
const WID_CSV: &str = "import_paste.input.csv";
const WID_PATH: &str = "import_paste.input.path";
const WID_PLATE_VALUES: &str = "import_paste.input.plate_values";
const WID_GROUP_COL: &str = "import_paste.input.group_col";
const WID_VALUE_COL: &str = "import_paste.input.value_col";
const WID_X_COL: &str = "import_paste.input.x_col";
const WID_REPLICATE_COL: &str = "import_paste.input.replicate_col";
const WID_EXCLUDED_COL: &str = "import_paste.input.excluded_col";
const WID_ROW_START: &str = "import_paste.input.row_start";
const WID_ROW_END: &str = "import_paste.input.row_end";
const WID_COL_START: &str = "import_paste.input.col_start";
const WID_COL_END: &str = "import_paste.input.col_end";
const WID_FILTER_PATTERN: &str = "import_paste.input.filter_pattern";
const WID_EXCLUDE_PRED: &str = "import_paste.input.exclude_predicate";
const WID_LINK_ID: &str = "import_paste.input.link_id";
const WID_NOTES: &str = "import_paste.input.notes";

fn default_import_paste_header_rows() -> usize {
    1
}

fn default_import_paste_true() -> bool {
    true
}

/// Cross-platform state for the `Import / Reshape` and `Paste Special` commit pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportPasteState {
    pub active_tab: String,
    pub filter_pattern: String,
    pub source_origin: String,
    pub encoding: String,
    pub auto_detect_header: bool,
    pub has_header_row: bool,
    #[serde(default = "default_import_paste_header_rows")]
    pub header_rows: usize,
    pub has_row_titles: bool,
    #[serde(default)]
    pub xlsx_bytes_base64: Option<String>,
    #[serde(default)]
    pub xlsx_sheets: Vec<String>,
    #[serde(default = "default_import_paste_true")]
    pub xlsx_merge: bool,
    pub raw_source_text: String,
    pub external_path: String,
    pub internal_source_sheet_id: Option<String>,
    pub row_start: String,
    pub row_end: String,
    pub col_start: String,
    pub col_end: String,
    pub decimate_every_k: usize,
    pub unstack_enabled: bool,
    pub unstack_group_col: usize,
    pub parse_asterisk_exclusions: bool,
    pub exclude_predicate: String,
    pub plate_preset: String,
    pub transpose: bool,
    pub row_wrap_width: usize,
    pub propagate_title_header: bool,
    pub skip_contiguous_blanks: bool,
    pub target_mode: String,
    pub target_sheet_id: Option<String>,
    pub placement_mode: String,
    pub anchor_row: usize,
    pub anchor_col: usize,
    pub anchor_subcol: usize,
    pub paste_as_live_link: bool,
    pub link_id: String,
    pub provenance_notes: String,
    pub record_in_info_sheet: bool,
    pub last_status: String,
    pub convert_selected_col: usize,
    #[serde(default)]
    pub layout_revision: u64,
}

impl Default for ImportPasteState {
    fn default() -> Self {
        Self {
            active_tab: String::from("source"),
            filter_pattern: String::new(),
            source_origin: String::from("reshape"),
            encoding: String::from("utf-8"),
            auto_detect_header: true,
            has_header_row: true,
            header_rows: 1,
            has_row_titles: false,
            xlsx_bytes_base64: None,
            xlsx_sheets: Vec::new(),
            xlsx_merge: true,
            raw_source_text: String::new(),
            external_path: String::new(),
            internal_source_sheet_id: None,
            row_start: String::new(),
            row_end: String::new(),
            col_start: String::new(),
            col_end: String::new(),
            decimate_every_k: 1,
            unstack_enabled: false,
            unstack_group_col: 0,
            parse_asterisk_exclusions: true,
            exclude_predicate: String::new(),
            plate_preset: String::new(),
            transpose: false,
            row_wrap_width: 0,
            propagate_title_header: false,
            skip_contiguous_blanks: false,
            target_mode: String::from("new_sheet"),
            target_sheet_id: None,
            placement_mode: String::from("overwrite"),
            anchor_row: 0,
            anchor_col: 0,
            anchor_subcol: 0,
            paste_as_live_link: false,
            link_id: String::from("link-1"),
            provenance_notes: String::new(),
            record_in_info_sheet: true,
            last_status: String::new(),
            convert_selected_col: 0,
            layout_revision: 0,
        }
    }
}

fn effective_text(app: &UiApp, wid: &str, fallback: &str) -> String {
    app.interaction.text_field_buffers.get(wid).map_or_else(|| fallback.to_owned(), |b| b.text.clone())
}

/// Synchronize live `text_field_buffers` edits for `import_paste.input.*` when typed.
pub fn on_text_field_changed(app: &mut UiApp, field_id: &str, text: &str) {
    if !field_id.starts_with("import_paste.input.") {
        return;
    }
    let mut state = std::mem::take(&mut app.grid.import_paste);
    apply_single_text_field(app, &mut state, field_id, text);
    state.layout_revision = state.layout_revision.wrapping_add(1);
    app.grid.import_paste = state;
}

/// Synchronize all modified `import_paste.input.*` text buffers into `state` and `app.grid`.
pub fn sync_text_buffers_into_state(app: &mut UiApp, state: &mut ImportPasteState) {
    let entries: Vec<(String, String)> = app
        .interaction
        .text_field_buffers
        .iter()
        .filter(|(k, _)| k.starts_with("import_paste.input."))
        .map(|(k, v)| (k.clone(), v.text.clone()))
        .collect();
    for (wid, text) in entries {
        apply_single_text_field(app, state, &wid, &text);
    }
    sync_import_wizard_from_state(app, state);
}

fn apply_single_text_field(app: &mut UiApp, state: &mut ImportPasteState, wid: &str, text: &str) {
    match wid {
        WID_TITLE => app.grid.import_reshape.title = text.to_owned(),
        WID_X_TITLE => app.grid.import_reshape.x_title = text.to_owned(),
        WID_CSV => {
            state.raw_source_text = text.to_owned();
            app.grid.import_reshape.tidy_csv = text.to_owned();
            app.grid.import_wizard.raw_clipboard_text = text.to_owned();
        }
        WID_PATH => {
            state.external_path = text.to_owned();
            app.grid.import_wizard.external_file_path = text.to_owned();
        }
        WID_PLATE_VALUES => {
            if text.trim().is_empty() {
                app.grid.import_reshape.plate_values.clear();
            } else if let Ok(vals) = parse_plate_text_with_decimal(text, app.grid.import_reshape.decimal_separator) {
                app.grid.import_reshape.plate_values = vals;
            }
        }
        WID_GROUP_COL => app.grid.import_reshape.group_col = text.to_owned(),
        WID_VALUE_COL => app.grid.import_reshape.value_col = text.to_owned(),
        WID_X_COL => app.grid.import_reshape.x_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        WID_REPLICATE_COL => app.grid.import_reshape.replicate_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        WID_EXCLUDED_COL => app.grid.import_reshape.excluded_col = (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        WID_ROW_START => state.row_start = text.trim().to_owned(),
        WID_ROW_END => state.row_end = text.trim().to_owned(),
        WID_COL_START => state.col_start = text.trim().to_owned(),
        WID_COL_END => state.col_end = text.trim().to_owned(),
        WID_FILTER_PATTERN => state.filter_pattern = text.to_owned(),
        WID_EXCLUDE_PRED => state.exclude_predicate = text.to_owned(),
        WID_LINK_ID => {
            state.link_id = text.to_owned();
            app.grid.import_wizard.link_id = text.to_owned();
        }
        WID_NOTES => {
            state.provenance_notes = text.to_owned();
            app.grid.import_wizard.provenance_note = text.to_owned();
        }
        _ => {}
    }
}

fn sync_import_wizard_from_state(app: &mut UiApp, state: &ImportPasteState) {
    let sid_opt = state.internal_source_sheet_id.as_deref().map(SheetId::new);
    let is_result_sheet = sid_opt.as_ref().is_some_and(|id| app.document().result_sheet(id).is_some());
    let w = &mut app.grid.import_wizard;
    w.origin_kind = match state.source_origin.as_str() {
        "external_csv" => ImportOriginKind::ExternalDelimitedFile,
        "xlsx" => ImportOriginKind::XlsxWorkbook,
        "internal_sheet" => {
            if is_result_sheet {
                ImportOriginKind::InternalResultSheet
            } else {
                ImportOriginKind::InternalDataSheet
            }
        }
        _ => ImportOriginKind::Clipboard,
    };
    w.header_rows = if state.has_header_row { state.header_rows.max(1) } else { 0 };
    w.delimiter = app.grid.import_reshape.tidy_delimiter;
    w.decimal_separator = app.grid.import_reshape.decimal_separator;
    w.source_sheet_id = state.internal_source_sheet_id.as_deref().and_then(|s| SheetId::try_new(s).ok());
    w.is_live_link = state.paste_as_live_link;
    w.filter = build_filter_spec(state);
    w.placement = build_placement_spec(state);
    w.link_id = state.link_id.clone();
    w.provenance_note = state.provenance_notes.clone();
    w.record_in_info_sheet = state.record_in_info_sheet;
}

fn parse_plate_text_with_decimal(raw: &str, decimal_sep: char) -> Result<Vec<Option<f64>>, String> {
    let mut preset = LocalePreset::period_comma("en-US");
    preset.decimal_separator = decimal_sep;
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = if trimmed.contains('\t') || trimmed.contains(';') || (decimal_sep != ',' && trimmed.contains(',')) {
            if decimal_sep == ',' { trimmed.split(['\t', ';']).collect() } else { trimmed.split([',', '\t', ';']).collect() }
        } else {
            trimmed.split_whitespace().collect()
        };
        for tok in tokens {
            let t = tok.trim();
            if t.is_empty() || t.eq_ignore_ascii_case("na") || t.eq_ignore_ascii_case("null") || t == "-" {
                out.push(None);
            } else {
                let val =
                    parse_localized_number_input(t, &preset).filter(|v| v.is_finite()).ok_or_else(|| format!("invalid plate numeric token `{t}`"))?;
                out.push(Some(val));
            }
        }
    }
    Ok(out)
}

fn normalize_text_for_encoding(raw: &str, encoding: &str) -> String {
    let stripped = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    match encoding {
        "utf-16le" | "utf-16be" => stripped.chars().filter(|&c| c != '\0').collect(),
        _ => stripped.to_owned(),
    }
}

fn effective_source_text(app: &UiApp, state: &ImportPasteState) -> String {
    let fallback = if !app.grid.import_reshape.tidy_csv.is_empty() {
        app.grid.import_reshape.tidy_csv.as_str()
    } else if !state.raw_source_text.is_empty() {
        state.raw_source_text.as_str()
    } else {
        app.grid.import_wizard.raw_clipboard_text.as_str()
    };
    effective_text(app, WID_CSV, fallback)
}

fn effective_plate_values(app: &UiApp) -> Vec<Option<f64>> {
    if let Some(buf) = app.interaction.text_field_buffers.get(WID_PLATE_VALUES)
        && !buf.text.trim().is_empty()
        && let Ok(parsed) = parse_plate_text_with_decimal(&buf.text, app.grid.import_reshape.decimal_separator)
    {
        return parsed;
    }
    app.grid.import_reshape.plate_values.clone()
}

fn build_filter_spec(state: &ImportPasteState) -> ImportFilterSpec {
    let r0 = state.row_start.trim().parse::<usize>().ok();
    let r1 = state.row_end.trim().parse::<usize>().ok();
    let row_window = match (r0, r1) {
        (Some(a), Some(b)) => Some((a, b.max(a))),
        (Some(a), None) => Some((a, usize::MAX / 2)),
        (None, Some(b)) => Some((0, b)),
        (None, None) => None,
    };
    let c0 = state.col_start.trim().parse::<usize>().ok();
    let c1 = state.col_end.trim().parse::<usize>().ok();
    let col_window = match (c0, c1) {
        (Some(a), Some(b)) => Some((a, b.max(a))),
        (Some(a), None) => Some((a, usize::MAX / 2)),
        (None, Some(b)) => Some((0, b)),
        (None, None) => None,
    };
    ImportFilterSpec {
        row_window,
        col_window,
        decimate_every_k: (state.decimate_every_k > 1).then_some(state.decimate_every_k),
        unstack_group_column: state.unstack_enabled.then_some(state.unstack_group_col),
        parse_asterisk_exclusions: state.parse_asterisk_exclusions,
        baseline: None,
        exclude_row_predicate: None,
        row_match: None,
    }
}

fn parse_placement_mode_str(raw: &str) -> PlacementMode {
    match raw {
        "insert_rows" => PlacementMode::InsertRows,
        "append_rows" => PlacementMode::AppendRows,
        "append_columns" => PlacementMode::AppendColumns,
        _ => PlacementMode::Overwrite,
    }
}

fn build_placement_spec(state: &ImportPasteState) -> ImportPlacementSpec {
    ImportPlacementSpec {
        mode: parse_placement_mode_str(&state.placement_mode),
        anchor: CellCoord::new(state.anchor_row, state.anchor_col, state.anchor_subcol),
        propagate_title_header: state.propagate_title_header,
        skip_contiguous_blanks: state.skip_contiguous_blanks,
        transpose: state.transpose,
    }
}

/// Execute the currently configured `ImportReshape` / `Paste Special` operation.
///
/// # Errors
/// Returns a descriptive error string when inputs are incomplete or the engine rejects the command.
pub fn commit_import_paste_dialog(app: &mut UiApp) -> Result<Value, String> {
    let mut state = std::mem::take(&mut app.grid.import_paste);
    sync_text_buffers_into_state(app, &mut state);
    let res = execute_import_paste_commit(app, &mut state);
    app.grid.import_paste = state;
    res
}

fn is_fast_path_tidy_pivot(app: &UiApp, state: &ImportPasteState) -> bool {
    let st = &app.grid.import_reshape;
    state.row_wrap_width == 0
        && state.row_start.is_empty()
        && state.row_end.is_empty()
        && state.col_start.is_empty()
        && state.col_end.is_empty()
        && state.decimate_every_k <= 1
        && state.filter_pattern.trim().is_empty()
        && state.exclude_predicate.trim().is_empty()
        && !state.transpose
        && !state.unstack_enabled
        && !state.has_row_titles
        && !state.skip_contiguous_blanks
        && state.has_header_row
        && state.parse_asterisk_exclusions
        && state.encoding.eq_ignore_ascii_case("utf-8")
        && state.target_mode == "new_sheet"
        && effective_source_text(app, state) == st.tidy_csv
        && effective_text(app, WID_GROUP_COL, &st.group_col) == st.group_col
        && effective_text(app, WID_VALUE_COL, &st.value_col) == st.value_col
}

fn commit_external_csv_path(app: &mut UiApp, state: &ImportPasteState, path: &str) -> Result<Value, String> {
    let target_id = resolve_existing_target_sheet(app, state)?;
    let filter = build_filter_spec(state);
    let placement = build_placement_spec(state);
    let mut params = serde_json::Map::new();
    params.insert(String::from("target_sheet_id"), json!(target_id.as_str()));
    params.insert(String::from("filter"), json!(filter));
    params.insert(String::from("anchor"), json!(placement.anchor));
    params.insert(String::from("mode"), json!(state.placement_mode));
    params.insert(String::from("transpose"), json!(placement.transpose));
    params.insert(String::from("propagate_title_header"), json!(placement.propagate_title_header));
    params.insert(String::from("skip_contiguous_blanks"), json!(placement.skip_contiguous_blanks));
    if !state.link_id.trim().is_empty() {
        params.insert(String::from("link_id"), json!(state.link_id.trim()));
    }
    if !state.provenance_notes.trim().is_empty() {
        params.insert(String::from("provenance"), json!(state.provenance_notes.trim()));
    }
    if !state.exclude_predicate.trim().is_empty() {
        params.insert(String::from("exclude_row_predicate"), json!(state.exclude_predicate.trim()));
    }
    params.insert(String::from("source_path"), json!(path.trim()));
    params.insert(String::from("delimiter"), json!(app.grid.import_reshape.tidy_delimiter.to_string()));
    params.insert(String::from("decimal_separator"), json!(app.grid.import_reshape.decimal_separator.to_string()));
    app.execute_atomic_group(|a| {
        let out = a.execute_command("table.pasteLink", Value::Object(params)).map_err(|e| e.to_string())?;
        maybe_append_provenance_to_info(a, state, Some(target_id.as_str()))?;
        Ok(out.payload)
    })
}

fn commit_external_csv_non_live(app: &mut UiApp, state: &ImportPasteState, path: &str) -> Result<Value, String> {
    let mut params = serde_json::Map::new();
    params.insert(String::from("path"), json!(path.trim()));
    params.insert(String::from("link"), json!(false));
    params.insert(String::from("delimiter"), json!(app.grid.import_reshape.tidy_delimiter.to_string()));
    params.insert(String::from("decimal_separator"), json!(app.grid.import_reshape.decimal_separator.to_string()));
    params.insert(String::from("has_header"), json!(state.has_header_row));
    params.insert(String::from("header_rows"), json!(if state.has_header_row { state.header_rows.max(1) } else { 0 }));
    params.insert(String::from("has_row_titles"), json!(state.has_row_titles));
    let target_id_opt = if state.target_mode == "existing_sheet" {
        let target_id = resolve_existing_target_sheet(app, state)?;
        let filter = build_filter_spec(state);
        let placement = build_placement_spec(state);
        params.insert(String::from("sheet_id"), json!(target_id.as_str()));
        params.insert(String::from("filter"), json!(filter));
        params.insert(String::from("anchor"), json!(placement.anchor));
        params.insert(String::from("mode"), json!(state.placement_mode));
        params.insert(String::from("propagate_title_header"), json!(placement.propagate_title_header));
        params.insert(String::from("skip_contiguous_blanks"), json!(placement.skip_contiguous_blanks));
        params.insert(String::from("transpose"), json!(placement.transpose));
        Some(target_id)
    } else {
        let raw_title = app.grid.import_reshape.title.trim();
        let title = if raw_title.is_empty() { "Imported Table" } else { raw_title };
        let target_kind = app.grid.import_reshape.target_kind;
        let subcol_wire = if matches!(target_kind, TableKind::Grouped | TableKind::Nested) { "raw_replicates" } else { "single" };
        params.insert(String::from("title"), json!(title));
        params.insert(String::from("archetype"), json!(table_kind_wire_name(target_kind)));
        params.insert(String::from("subcolumn_mode"), json!(subcol_wire));
        params.insert(String::from("replicates"), json!(1));
        None
    };
    app.execute_atomic_group(|a| {
        let out = a.execute_command("table.importCsv", Value::Object(params)).map_err(|e| e.to_string())?;
        let resolved_sid = target_id_opt.as_ref().map_or_else(|| out.payload.get("sheet_id").and_then(Value::as_str), |id| Some(id.as_str()));
        maybe_append_provenance_to_info(a, state, resolved_sid)?;
        Ok(out.payload)
    })
}

fn commit_xlsx_workbook(app: &mut UiApp, state: &ImportPasteState) -> Result<Value, String> {
    let mut params = serde_json::Map::new();
    let path = effective_text(app, WID_PATH, &state.external_path);
    if !path.trim().is_empty() && (state.xlsx_bytes_base64.as_ref().is_none_or(String::is_empty) || app.grid.import_wizard.xlsx_loaded_from_path) {
        params.insert(String::from("path"), json!(path.trim()));
    } else if let Some(b64) = state.xlsx_bytes_base64.as_ref().filter(|s| !s.is_empty()) {
        params.insert(String::from("bytes_base64"), json!(b64));
    } else {
        return Err(String::from("XLSX import requires a workbook path or bytes payload"));
    }
    if !state.xlsx_sheets.is_empty() {
        params.insert(String::from("sheets"), json!(state.xlsx_sheets));
    }
    let header_rows = if state.has_header_row { state.header_rows.max(1) } else { 0 };
    params.insert(String::from("has_header"), json!(state.has_header_row));
    params.insert(String::from("header_rows"), json!(header_rows));
    params.insert(String::from("has_row_titles"), json!(state.has_row_titles));
    params.insert(String::from("include_hidden"), json!(true));
    params.insert(String::from("merge"), json!(state.xlsx_merge));
    let target_kind = app.grid.import_reshape.target_kind;
    let subcol_wire = if matches!(target_kind, TableKind::Grouped | TableKind::Nested) { "raw_replicates" } else { "single" };
    params.insert(String::from("archetype"), json!(table_kind_wire_name(target_kind)));
    params.insert(String::from("subcolumn_mode"), json!(subcol_wire));
    app.execute_atomic_group(|a| {
        let out = a.execute_command("table.importXlsx", Value::Object(params)).map_err(|e| e.to_string())?;
        let first_sid = out.payload.get("imported_sheet_ids").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str);
        maybe_append_provenance_to_info(a, state, first_sid)?;
        Ok(out.payload)
    })
}

fn execute_import_paste_commit(app: &mut UiApp, state: &mut ImportPasteState) -> Result<Value, String> {
    if state.source_origin == "xlsx" {
        return commit_xlsx_workbook(app, state);
    }
    if state.source_origin == "reshape" {
        if matches!(app.grid.import_reshape.mode, ImportReshapeMode::Plate96 | ImportReshapeMode::Plate384) {
            let intent = app.grid.import_reshape.build_import_intent()?;
            return app.execute_atomic_group(|a| {
                let out = a.execute_command(&intent.command_id, intent.params).map_err(|e| e.to_string())?;
                maybe_append_provenance_to_info(a, state, out.payload.get("sheet_id").and_then(Value::as_str))?;
                Ok(out.payload)
            });
        }
        if is_fast_path_tidy_pivot(app, state) {
            let intent = app.grid.import_reshape.build_import_intent()?;
            return app.execute_atomic_group(|a| {
                let out = a.execute_command(&intent.command_id, intent.params).map_err(|e| e.to_string())?;
                maybe_append_provenance_to_info(a, state, out.payload.get("sheet_id").and_then(Value::as_str))?;
                Ok(out.payload)
            });
        }
    }

    if state.source_origin == "external_csv" && effective_source_text(app, state).trim().is_empty() {
        let path = effective_text(app, WID_PATH, &state.external_path);
        if path.trim().is_empty() {
            return Err(String::from(if state.paste_as_live_link {
                "live external CSV link requires a file path"
            } else {
                "external CSV import requires a file path or CSV text"
            }));
        }
        if state.paste_as_live_link {
            return commit_external_csv_path(app, state, &path);
        }
        return commit_external_csv_non_live(app, state, &path);
    }

    let preview = compute_import_preview(app, state);
    if let Some(err) = preview.validation_error {
        return Err(err);
    }

    if state.paste_as_live_link && matches!(state.source_origin.as_str(), "internal_sheet" | "external_csv") {
        let target_id = resolve_existing_target_sheet(app, state)?;
        let filter = build_filter_spec(state);
        let placement = build_placement_spec(state);
        let mut params = serde_json::Map::new();
        params.insert(String::from("target_sheet_id"), json!(target_id.as_str()));
        params.insert(String::from("filter"), json!(filter));
        params.insert(String::from("anchor"), json!(placement.anchor));
        params.insert(String::from("mode"), json!(state.placement_mode));
        params.insert(String::from("transpose"), json!(placement.transpose));
        params.insert(String::from("propagate_title_header"), json!(placement.propagate_title_header));
        params.insert(String::from("skip_contiguous_blanks"), json!(placement.skip_contiguous_blanks));
        if !state.link_id.trim().is_empty() {
            params.insert(String::from("link_id"), json!(state.link_id.trim()));
        }
        if !state.provenance_notes.trim().is_empty() {
            params.insert(String::from("provenance"), json!(state.provenance_notes.trim()));
        }
        if !state.exclude_predicate.trim().is_empty() {
            params.insert(String::from("exclude_row_predicate"), json!(state.exclude_predicate.trim()));
        }
        if state.source_origin == "internal_sheet" {
            let src = state.internal_source_sheet_id.as_deref().ok_or_else(|| String::from("select an internal source sheet first"))?;
            params.insert(String::from("source_sheet_id"), json!(src));
        } else {
            let path = effective_text(app, WID_PATH, &state.external_path);
            if path.trim().is_empty() {
                return Err(String::from("live external CSV link requires a file path"));
            }
            params.insert(String::from("source_path"), json!(path.trim()));
            params.insert(String::from("delimiter"), json!(app.grid.import_reshape.tidy_delimiter.to_string()));
            params.insert(String::from("decimal_separator"), json!(app.grid.import_reshape.decimal_separator.to_string()));
        }
        return app.execute_atomic_group(|a| {
            let out = a.execute_command("table.pasteLink", Value::Object(params)).map_err(|e| e.to_string())?;
            maybe_append_provenance_to_info(a, state, Some(target_id.as_str()))?;
            Ok(out.payload)
        });
    }

    if state.target_mode == "existing_sheet" {
        let target_id = resolve_existing_target_sheet(app, state)?;
        let tsv = serialize_preview_as_tsv(&preview, state.propagate_title_header);
        if tsv.trim().is_empty() {
            return Err(String::from("no data rows available to paste after filtering"));
        }
        return app.execute_atomic_group(|a| {
            let out = a
                .execute_command(
                    "table.paste",
                    json!({
                        "sheet_id": target_id.as_str(),
                        "text": tsv,
                        "delimiter": "\t",
                        "decimal_separator": ".",
                        "start_row": state.anchor_row,
                        "start_col": state.anchor_col,
                        "start_subcol": state.anchor_subcol,
                        "mode": state.placement_mode,
                        "propagate_title_header": state.propagate_title_header,
                        "skip_contiguous_blanks": false,
                        "transpose": false,
                    }),
                )
                .map_err(|e| e.to_string())?;
            let placed_start_row = out
                .payload
                .pointer("/target_range/start/row")
                .and_then(Value::as_u64)
                .and_then(|r| usize::try_from(r).ok())
                .unwrap_or(state.anchor_row);
            if !state.parse_asterisk_exclusions {
                let placed_start_col = out
                    .payload
                    .pointer("/target_range/start/col")
                    .and_then(Value::as_u64)
                    .and_then(|c| usize::try_from(c).ok())
                    .unwrap_or(state.anchor_col);
                let placed_start_sub = out
                    .payload
                    .pointer("/target_range/start/subcol")
                    .and_then(Value::as_u64)
                    .and_then(|s| usize::try_from(s).ok())
                    .unwrap_or(state.anchor_subcol);
                restore_unexcluded_asterisk_cells(a, target_id.as_str(), &preview.rows, placed_start_row, placed_start_col, placed_start_sub, false)?;
            }
            if (state.has_row_titles || state.transpose || state.source_origin == "internal_sheet")
                && !preview.row_labels.is_empty()
                && !preview.rows.is_empty()
            {
                let titles: Vec<Option<String>> = preview
                    .row_labels
                    .iter()
                    .take(preview.rows.len())
                    .map(|lbl| {
                        let trimmed = lbl.trim();
                        (!trimmed.is_empty()).then(|| trimmed.to_owned())
                    })
                    .collect();
                if titles.iter().any(Option::is_some) {
                    a.execute_command(
                        "table.setRowTitles",
                        json!({
                            "sheet_id": target_id.as_str(),
                            "start_row": placed_start_row,
                            "titles": titles,
                        }),
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            maybe_append_provenance_to_info(a, state, Some(target_id.as_str()))?;
            Ok(out.payload)
        });
    }

    let csv_text = serialize_preview_as_csv_with_headers(&preview);
    if csv_text.trim().is_empty() {
        return Err(String::from("no rows available to import"));
    }
    let title = {
        let raw = app.grid.import_reshape.title.trim();
        if raw.is_empty() { String::from("Imported Table") } else { raw.to_owned() }
    };
    let target_kind = app.grid.import_reshape.target_kind;
    let subcol_wire = if matches!(target_kind, TableKind::Grouped | TableKind::Nested) { "raw_replicates" } else { "single" };
    app.execute_atomic_group(|a| {
        let out = a
            .execute_command(
                "table.importCsv",
                json!({
                    "title": title,
                    "archetype": table_kind_wire_name(target_kind),
                    "subcolumn_mode": subcol_wire,
                    "replicates": 1,
                    "csv": csv_text,
                    "delimiter": "\t",
                    "decimal_separator": ".",
                    "has_header": true,
                    "header_rows": 1,
                    "has_row_titles": !preview.row_labels.is_empty(),
                }),
            )
            .map_err(|e| e.to_string())?;
        let new_sid = out.payload.get("sheet_id").and_then(Value::as_str);
        if !state.parse_asterisk_exclusions
            && let Some(sid) = new_sid
        {
            restore_unexcluded_asterisk_cells(a, sid, &preview.rows, 0, 0, 0, target_kind == TableKind::Xy)?;
        }
        maybe_append_provenance_to_info(a, state, new_sid)?;
        Ok(out.payload)
    })
}

fn restore_unexcluded_asterisk_cells(
    app: &mut UiApp,
    sheet_id: &str,
    rows: &[Vec<Cell>],
    start_row: usize,
    start_col: usize,
    start_subcol: usize,
    first_col_is_x: bool,
) -> Result<(), String> {
    let ds_opt = app.document().data_sheet(&SheetId::new(sheet_id)).cloned();
    let x_subs = if first_col_is_x {
        match ds_opt.as_ref().map(|d| &d.archetype) {
            Some(TableArchetype::Xy(xy)) => xy.x_mode.subcolumn_count().max(1),
            _ => 1,
        }
    } else {
        0
    };
    let base_flat = ds_opt.as_ref().map_or(start_col, |ds| crate::grid_view::flat_index_for_coord(&ds.archetype, start_col, start_subcol));
    let mut cell_edits = Vec::new();
    let mut x_edits = Vec::new();
    for (r_off, row) in rows.iter().enumerate() {
        for (c_off, cell) in row.iter().enumerate() {
            if !cell.excluded
                && let curvebook_doc::CellValue::Text(s) = &cell.value
                && (s.starts_with('*') || s.ends_with('*'))
            {
                let target_row = start_row + r_off;
                if first_col_is_x && c_off < x_subs {
                    x_edits.push(json!({
                        "row": target_row,
                        "subcol": c_off,
                        "value": s,
                        "excluded": false,
                        "parse_asterisk_exclusion": false,
                    }));
                } else {
                    let data_c_off = c_off.saturating_sub(x_subs);
                    let (target_col, target_subcol) = ds_opt
                        .as_ref()
                        .and_then(|ds| crate::grid_view::resolve_flat_coord(&ds.archetype, base_flat + data_c_off))
                        .unwrap_or((start_col + data_c_off, start_subcol));
                    cell_edits.push(json!({
                        "row": target_row,
                        "col": target_col,
                        "subcol": target_subcol,
                        "value": s,
                        "excluded": false,
                        "parse_asterisk_exclusion": false,
                    }));
                }
            }
        }
    }
    if !x_edits.is_empty() {
        app.execute_command("table.setXCells", json!({ "sheet_id": sheet_id, "edits": x_edits })).map_err(|e| e.to_string())?;
    }
    if !cell_edits.is_empty() {
        app.execute_command("table.setCells", json!({ "sheet_id": sheet_id, "edits": cell_edits })).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn resolve_existing_target_sheet(app: &UiApp, state: &ImportPasteState) -> Result<SheetId, String> {
    if let Some(raw) = &state.target_sheet_id {
        let id = SheetId::try_new(raw).map_err(|e| e.to_string())?;
        if app.document().data_sheet(&id).is_some() {
            return Ok(id);
        }
    }
    if let Some(active) = app.document().active_sheet_id.as_ref().filter(|id| app.document().data_sheet(id).is_some()) {
        return Ok(active.clone());
    }
    app.document().data_sheets.first().map(|d| d.id.clone()).ok_or_else(|| String::from("no target data sheet exists"))
}

fn maybe_append_provenance_to_info(app: &mut UiApp, state: &ImportPasteState, target_sheet_id: Option<&str>) -> Result<(), String> {
    if !state.record_in_info_sheet || state.provenance_notes.trim().is_empty() {
        return Ok(());
    }
    let info_id = target_sheet_id
        .and_then(|sid| app.document().data_sheet(&SheetId::new(sid)).and_then(|d| d.info_sheet_id.clone()))
        .or_else(|| app.document().info_sheets.first().map(|i| i.id.clone()));
    let Some(iid) = info_id else {
        return Ok(());
    };
    let line = format!("- [Import {}] {}", state.link_id.trim(), state.provenance_notes.trim());
    let _ = app.execute_typed(curvebook_engine::EngineCommand::InfoSetNote(curvebook_engine::cmd::info::SetNoteParams {
        sheet_id: iid.as_str().to_owned(),
        text: line,
        append: Some(true),
    }));
    Ok(())
}

fn table_kind_wire_name(kind: TableKind) -> &'static str {
    match kind {
        TableKind::Column => "Column",
        TableKind::Grouped => "Grouped",
        TableKind::Xy => "XY",
        TableKind::MultipleVariables => "MultipleVariables",
        TableKind::Contingency => "Contingency",
        TableKind::Survival => "Survival",
        TableKind::PartsOfWhole => "PartsOfWhole",
        TableKind::Nested => "Nested",
    }
}

fn format_preview_cell_preserving_newlines(cell: &Cell) -> String {
    let base = match &cell.value {
        curvebook_doc::CellValue::Empty => String::new(),
        curvebook_doc::CellValue::Number(v) => v.to_string(),
        curvebook_doc::CellValue::Text(s) => s.clone(),
    };
    if cell.excluded && !base.is_empty() && !base.ends_with('*') { format!("{base}*") } else { base }
}

fn serialize_preview_as_tsv(preview: &ImportPreviewGrid, include_headers: bool) -> String {
    let mut records: Vec<Vec<String>> = Vec::new();
    if include_headers && !preview.headers.is_empty() {
        records.push(preview.headers.clone());
    }
    for row in &preview.rows {
        records.push(row.iter().map(format_preview_cell_preserving_newlines).collect());
    }
    let opts = CsvOptions::tsv();
    let mut out = String::new();
    for (r_idx, row) in records.iter().enumerate() {
        if r_idx > 0 {
            out.push('\n');
        }
        if row.is_empty() || (row.len() == 1 && row[0].is_empty()) {
            // Preserve intentional single-column blank separator rows through `table.paste`'s
            // delimited scanner, which skips bare unquoted empty lines.
            out.push_str("\"\"");
        } else {
            out.push_str(&write_delimited_records(std::slice::from_ref(row), &opts));
        }
    }
    out
}

fn serialize_preview_as_csv_with_headers(preview: &ImportPreviewGrid) -> String {
    let mut records: Vec<Vec<String>> = Vec::new();
    let has_rows_col = !preview.row_labels.is_empty();
    if !preview.headers.is_empty() {
        let mut hdr_toks = Vec::with_capacity(preview.headers.len() + usize::from(has_rows_col));
        if has_rows_col {
            hdr_toks.push(String::from("Row"));
        }
        hdr_toks.extend(preview.headers.iter().cloned());
        records.push(hdr_toks);
    } else if let Some(first) = preview.rows.first() {
        let mut hdr_toks = Vec::with_capacity(first.len() + usize::from(has_rows_col));
        if has_rows_col {
            hdr_toks.push(String::from("Row"));
        }
        hdr_toks.extend((0..first.len()).map(curvebook_doc::default_column_label));
        records.push(hdr_toks);
    }
    for (r_idx, row) in preview.rows.iter().enumerate() {
        let mut toks = Vec::new();
        if has_rows_col {
            toks.push(preview.row_labels.get(r_idx).cloned().unwrap_or_default());
        }
        toks.extend(row.iter().map(format_preview_cell_preserving_newlines));
        records.push(toks);
    }
    write_delimited_records(&records, &CsvOptions::tsv())
}

struct ImportPreviewGrid {
    headers: Vec<String>,
    row_labels: Vec<String>,
    rows: Vec<Vec<Cell>>,
    validation_error: Option<String>,
}

fn compute_import_preview(app: &UiApp, state: &ImportPasteState) -> ImportPreviewGrid {
    let st = &app.grid.import_reshape;
    let delim = st.tidy_delimiter;
    let dec = st.decimal_separator;

    if state.source_origin == "reshape" && matches!(st.mode, ImportReshapeMode::Plate96 | ImportReshapeMode::Plate384) {
        return compute_plate_preview(app, state);
    }

    if state.source_origin == "internal_sheet" {
        return compute_internal_sheet_preview(app, state);
    }

    let raw = effective_source_text(app, state);
    let clean = normalize_text_for_encoding(&raw, &state.encoding);
    if clean.trim().is_empty() {
        return ImportPreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Enter or paste CSV/TSV data in Source tab.")),
        };
    }

    let header_rows = if state.has_header_row { state.header_rows.max(1) } else { 0 };
    let opts = CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator: dec,
        thousands_separator: None,
        header_rows,
        has_row_titles: state.has_row_titles,
        parse_asterisk_exclusions: state.parse_asterisk_exclusions,
        missing_sentinels: Vec::new(),
    };
    let mut records = match parse_delimited_records(&clean, &opts) {
        Ok(r) => r,
        Err(err) => {
            return ImportPreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err.to_string()) };
        }
    };
    if records.is_empty() {
        return ImportPreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Parsed 0 non-empty rows.")),
        };
    }

    if state.source_origin == "reshape" && st.mode == ImportReshapeMode::TidyLongPivot {
        return compute_tidy_pivot_preview(app, state, records);
    }

    let mut headers = if state.has_header_row && !records.is_empty() {
        let n = header_rows.min(records.len());
        let raw_hdr: Vec<Vec<String>> = records.drain(..n).collect();
        if raw_hdr.len() > 1 { collapse_merged_header_rows(&raw_hdr) } else { raw_hdr.into_iter().next().unwrap_or_default() }
    } else {
        Vec::new()
    };
    let (_, detected_thousands) = infer_number_separators(records.iter().flatten().map(String::as_str), delim);
    let thousands_sep = detected_thousands.filter(|&t| t != dec);
    let mut row_labels = Vec::new();
    let mut grid: Vec<Vec<Cell>> = Vec::with_capacity(records.len());
    for row in records {
        let mut iter = row.into_iter();
        if state.has_row_titles {
            row_labels.push(iter.next().unwrap_or_default());
        }
        let cells: Vec<Cell> =
            iter.map(|tok| Cell::parse_import_token_with_thousands(&tok, dec, thousands_sep, state.parse_asterisk_exclusions)).collect();
        grid.push(cells);
    }
    if state.has_row_titles && !headers.is_empty() {
        let _ = headers.remove(0);
    }

    match apply_filter_and_placement_to_grid(headers, row_labels, grid, state, &app.locale_preset) {
        Ok((headers, row_labels, rows, _excluded_count)) => ImportPreviewGrid { headers, row_labels, rows, validation_error: None },
        Err(err) => ImportPreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
    }
}

fn compute_plate_preview(app: &UiApp, state: &ImportPasteState) -> ImportPreviewGrid {
    let st = &app.grid.import_reshape;
    let geom = if st.mode == ImportReshapeMode::Plate384 { PlateGeometry::Wells384 } else { PlateGeometry::Wells96 };
    let expected = geom.well_count();
    let values = effective_plate_values(app);
    let roles_ok = st.plate_roles.len() == expected;
    let vals_ok = values.len() == expected;

    if vals_ok && roles_ok {
        let parsed_roles: Result<Vec<PlateWellRole>, _> = st.plate_roles.iter().map(parse_ui_plate_role).collect();
        if let Ok(roles) = parsed_roles
            && let Ok(tpl) = PlateMapTemplate::from_wells(&st.title, geom, &st.x_title, roles)
        {
            let target = match st.target_kind {
                TableKind::Column => TargetArchetypeKind::Column,
                TableKind::Xy => TargetArchetypeKind::Xy,
                TableKind::MultipleVariables => TargetArchetypeKind::MultipleVariables,
                _ => TargetArchetypeKind::Grouped,
            };
            if let Ok(ds) = map_plate_to_datasheet(
                if st.title.trim().is_empty() { "Plate Data" } else { st.title.trim() },
                geom,
                &values,
                &tpl,
                target,
                st.subtract_blank_mean,
            ) {
                match extract_datasheet_preview_grid(&ds, &app.locale_preset)
                    .and_then(|(h, rl, g, _)| apply_filter_and_placement_to_grid(h, rl, g, state, &app.locale_preset))
                {
                    Ok((headers, row_labels, rows, _excluded_count)) => {
                        return ImportPreviewGrid { headers, row_labels, rows, validation_error: None };
                    }
                    Err(err) => {
                        return ImportPreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) };
                    }
                }
            }
        }
    }

    let cols = geom.cols();
    let rows_n = geom.rows();
    let headers: Vec<String> = (1..=cols).map(|c| format!("{c:02}")).collect();
    let mut row_labels = Vec::with_capacity(rows_n);
    let mut grid = Vec::with_capacity(rows_n);
    for r in 0..rows_n {
        let r_ch = char::from(b'A'.saturating_add(u8::try_from(r).unwrap_or(0)));
        row_labels.push(r_ch.to_string());
        let mut row_cells = Vec::with_capacity(cols);
        for c in 0..cols {
            let idx = r * cols + c;
            let is_excl = st.plate_roles.get(idx).and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case("Excluded"));
            let cell = match values.get(idx).copied().flatten() {
                Some(v) => {
                    if is_excl {
                        Cell::excluded_number(v)
                    } else {
                        Cell::number(v)
                    }
                }
                None => Cell::empty(),
            };
            row_cells.push(cell);
        }
        grid.push(row_cells);
    }
    ImportPreviewGrid {
        headers,
        row_labels,
        rows: grid,
        validation_error: Some(format!("Need {expected} well values ({}) & roles ({})", values.len(), st.plate_roles.len())),
    }
}

fn parse_ui_plate_role(val: &Value) -> Result<PlateWellRole, String> {
    if let Some(tag) = val.as_str() {
        return match tag.trim().to_ascii_lowercase().as_str() {
            "blank" => Ok(PlateWellRole::Blank),
            "positivecontrol" | "positive_control" => Ok(PlateWellRole::PositiveControl),
            "excluded" | "unused" => Ok(PlateWellRole::Excluded),
            _ => Err(format!("unknown plate role `{tag}`")),
        };
    }
    if let Ok(role) = serde_json::from_value::<PlateWellRole>(val.clone()) {
        return Ok(role);
    }
    let group_name = val.get("group_name").and_then(Value::as_str).ok_or_else(|| String::from("missing group_name"))?;
    let dilution_x = val.get("dilution_x").and_then(Value::as_f64).ok_or_else(|| String::from("missing dilution_x"))?;
    let replicate = val.get("replicate").and_then(Value::as_u64).and_then(|u| usize::try_from(u).ok()).unwrap_or(1);
    Ok(PlateWellRole::Treatment { group_name: group_name.to_owned(), dilution_x, replicate })
}

const TIDY_LITERAL_STAR_PREFIX: &str = "\u{E000}cb_star_";
const TIDY_LITERAL_STAR_SUFFIX: &str = "\u{E000}";

fn sanitize_tidy_asterisk_tokens(rows: &mut [Vec<String>], value_col: usize, x_col: Option<usize>) -> Vec<String> {
    let mut originals = Vec::new();
    for row in rows {
        for col_idx in std::iter::once(value_col).chain(x_col) {
            if let Some(tok) = row.get_mut(col_idx) {
                let trimmed = tok.trim();
                if (trimmed.starts_with('*') || trimmed.ends_with('*')) && trimmed.len() > 1 {
                    let marker = format!("{TIDY_LITERAL_STAR_PREFIX}{}{TIDY_LITERAL_STAR_SUFFIX}", originals.len());
                    originals.push(trimmed.to_owned());
                    *tok = marker;
                }
            }
        }
    }
    originals
}

fn restore_tidy_asterisk_cells(grid: &mut [Vec<Cell>], originals: &[String]) {
    if originals.is_empty() {
        return;
    }
    for row in grid {
        for cell in row {
            if let curvebook_doc::CellValue::Text(s) = &cell.value
                && let Some(inner) = s.strip_prefix(TIDY_LITERAL_STAR_PREFIX).and_then(|rest| rest.strip_suffix(TIDY_LITERAL_STAR_SUFFIX))
                && let Ok(idx) = inner.parse::<usize>()
                && let Some(orig) = originals.get(idx)
            {
                cell.value = curvebook_doc::CellValue::Text(orig.clone());
            }
        }
    }
}

fn compute_tidy_pivot_preview(app: &UiApp, state: &ImportPasteState, mut records: Vec<Vec<String>>) -> ImportPreviewGrid {
    let st = &app.grid.import_reshape;
    let headers = if state.has_header_row {
        if records.len() < 2 {
            return ImportPreviewGrid {
                headers: records.first().cloned().unwrap_or_default(),
                row_labels: Vec::new(),
                rows: Vec::new(),
                validation_error: Some(String::from("Tidy CSV needs a header row and at least 1 data row.")),
            };
        }
        records.remove(0)
    } else {
        let col_count = records.iter().map(Vec::len).max().unwrap_or(0);
        if records.is_empty() || col_count == 0 {
            return ImportPreviewGrid {
                headers: Vec::new(),
                row_labels: Vec::new(),
                rows: Vec::new(),
                validation_error: Some(String::from("Tidy CSV needs at least 1 data row.")),
            };
        }
        (0..col_count).map(curvebook_doc::default_column_label).collect()
    };
    let find_col = |name: &str| -> Option<usize> {
        let needle = name.trim().to_ascii_lowercase();
        headers.iter().position(|h| h.trim().to_ascii_lowercase() == needle)
    };
    let group_name = effective_text(app, WID_GROUP_COL, &st.group_col);
    let value_name = effective_text(app, WID_VALUE_COL, &st.value_col);
    let x_name = effective_text(app, WID_X_COL, st.x_col.as_deref().unwrap_or(""));
    let rep_name = effective_text(app, WID_REPLICATE_COL, st.replicate_col.as_deref().unwrap_or(""));
    let excl_name = effective_text(app, WID_EXCLUDED_COL, st.excluded_col.as_deref().unwrap_or(""));

    let (Some(group_col), Some(value_col)) = (find_col(&group_name), find_col(&value_name)) else {
        return ImportPreviewGrid {
            headers,
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(format!("Column `{group_name}` or `{value_name}` not found in headers.")),
        };
    };

    let mapping = curvebook_transform::TidyColumnMapping {
        x_col: (!x_name.trim().is_empty()).then(|| find_col(&x_name)).flatten(),
        group_col,
        replicate_col: (!rep_name.trim().is_empty()).then(|| find_col(&rep_name)).flatten(),
        value_col,
        excluded_col: (!excl_name.trim().is_empty()).then(|| find_col(&excl_name)).flatten(),
    };
    let target = match st.target_kind {
        TableKind::Column => TargetArchetypeKind::Column,
        TableKind::Xy => TargetArchetypeKind::Xy,
        TableKind::MultipleVariables => TargetArchetypeKind::MultipleVariables,
        _ => TargetArchetypeKind::Grouped,
    };
    let mut sliced_rows = slice_raw_records(records, state);
    let asterisk_originals =
        if state.parse_asterisk_exclusions { Vec::new() } else { sanitize_tidy_asterisk_tokens(&mut sliced_rows, mapping.value_col, mapping.x_col) };
    match pivot_tidy_long_to_datasheet(
        if st.title.trim().is_empty() { "Tidy Import" } else { st.title.trim() },
        &headers,
        &sliced_rows,
        &mapping,
        target,
        st.decimal_separator,
    ) {
        Ok(ds) => match extract_datasheet_preview_grid(&ds, &app.locale_preset) {
            Ok((hdrs, r_labels, mut grid, _)) => {
                restore_tidy_asterisk_cells(&mut grid, &asterisk_originals);
                let mut post_state = state.clone();
                post_state.row_start.clear();
                post_state.row_end.clear();
                post_state.col_start.clear();
                post_state.col_end.clear();
                post_state.decimate_every_k = 1;
                post_state.unstack_enabled = false;
                match apply_filter_and_placement_to_grid(hdrs, r_labels, grid, &post_state, &app.locale_preset) {
                    Ok((hdrs, r_labels, rows, _excl)) => ImportPreviewGrid { headers: hdrs, row_labels: r_labels, rows, validation_error: None },
                    Err(err) => ImportPreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
                }
            }
            Err(err) => ImportPreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        },
        Err(err) => ImportPreviewGrid { headers, row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err.to_string()) },
    }
}

fn slice_raw_records(records: Vec<Vec<String>>, state: &ImportPasteState) -> Vec<Vec<String>> {
    let filter = build_filter_spec(state);
    let mut out = records;
    if let Some((r0, r1)) = filter.row_window {
        out = out.get(r0..=r1.min(out.len().saturating_sub(1))).map_or_else(Vec::new, <[Vec<String>]>::to_vec);
    }
    if let Some(k) = filter.decimate_every_k
        && k > 1
    {
        out = out.into_iter().step_by(k).collect();
    }
    out
}

fn compute_internal_sheet_preview(app: &UiApp, state: &ImportPasteState) -> ImportPreviewGrid {
    let Some(sid_str) = state.internal_source_sheet_id.as_deref() else {
        return ImportPreviewGrid {
            headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            validation_error: Some(String::from("Select an internal DataSheet or ResultSheet in Source tab.")),
        };
    };
    let sid = SheetId::new(sid_str);
    let doc = app.document();
    if let Some(ds) = doc.data_sheet(&sid) {
        return match extract_datasheet_preview_grid(ds, &app.locale_preset)
            .and_then(|(h, rl, g, _)| apply_filter_and_placement_to_grid(h, rl, g, state, &app.locale_preset))
        {
            Ok((headers, row_labels, rows, _excluded_count)) => ImportPreviewGrid { headers, row_labels, rows, validation_error: None },
            Err(err) => ImportPreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        };
    }
    if let Some(rs) = doc.result_sheet(&sid) {
        let active_tab_idx =
            (app.canvas_dialogs.result_view.result_sheet_id.as_ref() == Some(&sid)).then_some(app.canvas_dialogs.result_view.active_tab_index);
        return match extract_resultsheet_preview_grid(rs, active_tab_idx)
            .and_then(|(h, rl, g)| apply_filter_and_placement_to_grid(h, rl, g, state, &app.locale_preset))
        {
            Ok((headers, row_labels, rows, _excluded_count)) => ImportPreviewGrid { headers, row_labels, rows, validation_error: None },
            Err(err) => ImportPreviewGrid { headers: Vec::new(), row_labels: Vec::new(), rows: Vec::new(), validation_error: Some(err) },
        };
    }
    ImportPreviewGrid {
        headers: Vec::new(),
        row_labels: Vec::new(),
        rows: Vec::new(),
        validation_error: Some(format!("Sheet `{sid_str}` not found.")),
    }
}

fn apply_filter_and_placement_to_grid(
    mut headers: Vec<String>,
    mut row_labels: Vec<String>,
    mut grid: Vec<Vec<Cell>>,
    state: &ImportPasteState,
    preset: &LocalePreset,
) -> Result<ExtractedSheetGrid, String> {
    let filter = build_filter_spec(state);
    if let Some((r0, r1)) = filter.row_window {
        if r0 < grid.len() {
            let end = r1.min(grid.len() - 1);
            grid = grid.get(r0..=end).map_or_else(Vec::new, <[Vec<Cell>]>::to_vec);
            if r0 < row_labels.len() {
                let lbl_end = end.min(row_labels.len() - 1);
                row_labels = row_labels.get(r0..=lbl_end).map_or_else(Vec::new, <[String]>::to_vec);
            } else {
                row_labels.clear();
            }
        } else {
            grid.clear();
            row_labels.clear();
        }
    }
    if let Some((c0, c1)) = filter.col_window {
        for row in &mut grid {
            if c0 < row.len() {
                let end = c1.min(row.len() - 1);
                *row = row.get(c0..=end).map_or_else(Vec::new, <[Cell]>::to_vec);
            } else {
                row.clear();
            }
        }
        if c0 < headers.len() {
            let end = c1.min(headers.len() - 1);
            headers = headers.get(c0..=end).map_or_else(Vec::new, <[String]>::to_vec);
        } else {
            headers.clear();
        }
    }
    if let Some(k) = filter.decimate_every_k
        && k > 1
    {
        grid = grid.into_iter().step_by(k).collect();
        if !row_labels.is_empty() {
            row_labels = row_labels.into_iter().step_by(k).collect();
        }
    }
    if let Some(gcol) = filter.unstack_group_column
        && !grid.is_empty()
    {
        let (unstacked, new_headers) = unstack_preview_grid(&grid, gcol, preset)?;
        grid = unstacked;
        headers = new_headers;
        row_labels.clear();
    }
    if state.skip_contiguous_blanks {
        let mut prev_blank = false;
        let mut kept = Vec::with_capacity(grid.len());
        let mut kept_labels = Vec::with_capacity(row_labels.len());
        for (idx, row) in grid.into_iter().enumerate() {
            let blank = row.iter().all(Cell::is_empty);
            if blank && prev_blank {
                continue;
            }
            prev_blank = blank;
            kept.push(row);
            if let Some(lbl) = row_labels.get(idx) {
                kept_labels.push(lbl.clone());
            }
        }
        grid = kept;
        row_labels = kept_labels;
    }

    let pat = state.filter_pattern.trim().to_ascii_lowercase();
    let effective_col_count = grid.iter().map(Vec::len).max().unwrap_or(0).max(headers.len());
    let pred = parse_simple_row_predicate(&state.exclude_predicate, &headers, effective_col_count)?;
    for row in &mut grid {
        let row_matches_pred = pred.as_ref().is_some_and(|p| p.matches_row(row));
        for cell in row.iter_mut() {
            if row_matches_pred && !cell.is_empty() {
                cell.excluded = true;
            }
            if !pat.is_empty() {
                let disp = format_cell_display(cell, preset).to_ascii_lowercase();
                if disp.contains(&pat) {
                    cell.excluded = true;
                }
            }
        }
    }

    if state.transpose {
        grid = curvebook_doc::transpose_cell_grid(&grid);
        let old_headers = std::mem::take(&mut headers);
        let old_labels = std::mem::take(&mut row_labels);
        row_labels = old_headers;
        headers = old_labels;
    }

    if state.row_wrap_width > 0 {
        if state.row_wrap_width > curvebook_doc::MAX_DATA_SETS {
            return Err(format!("row wrap width {} exceeds maximum of {} columns", state.row_wrap_width, curvebook_doc::MAX_DATA_SETS));
        }
        let flat_len: usize = grid.iter().map(Vec::len).sum();
        if flat_len > curvebook_doc::MAX_SHEET_CELLS {
            return Err(format!("wrapped grid ({flat_len} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
        }
        let flat: Vec<Cell> = grid.into_iter().flatten().collect();
        grid = flat.chunks(state.row_wrap_width).map(<[Cell]>::to_vec).collect();
        headers = (0..state.row_wrap_width).map(curvebook_doc::default_column_label).collect();
        row_labels.clear();
    }

    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0).max(headers.len());
    if headers.is_empty() && max_cols > 0 {
        headers = (0..max_cols).map(curvebook_doc::default_column_label).collect();
    }
    let excluded_count = grid.iter().flatten().filter(|c| c.excluded).count();
    Ok((headers, row_labels, grid, excluded_count))
}

fn unstack_preview_grid(grid: &[Vec<Cell>], group_col: usize, preset: &LocalePreset) -> Result<(Vec<Vec<Cell>>, Vec<String>), String> {
    let mut order: Vec<String> = Vec::new();
    let mut buckets: std::collections::BTreeMap<String, Vec<Cell>> = std::collections::BTreeMap::new();
    for row in grid {
        let Some(g_cell) = row.get(group_col) else {
            continue;
        };
        let key = format_cell_display(g_cell, preset).trim().to_owned();
        if key.is_empty() {
            continue;
        }
        let val_cell = row.iter().enumerate().find(|&(i, _)| i != group_col).map_or_else(Cell::empty, |(_, c)| c.clone());
        if !buckets.contains_key(&key) {
            if order.len() >= curvebook_doc::MAX_DATA_SETS {
                return Err(format!("unstack produced more than {} distinct groups", curvebook_doc::MAX_DATA_SETS));
            }
            order.push(key.clone());
        }
        buckets.entry(key).or_default().push(val_cell);
    }
    let max_rows = buckets.values().map(Vec::len).max().unwrap_or(0);
    let cols = order.len();
    let total_cells = max_rows.checked_mul(cols).ok_or_else(|| String::from("unstack output dimensions overflow cell limit"))?;
    if total_cells > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!("unstack output ({max_rows}x{cols} = {total_cells} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
    }
    let mut out = vec![vec![Cell::empty(); cols]; max_rows];
    for (c, k) in order.iter().enumerate() {
        if let Some(vals) = buckets.get(k) {
            for (r, cell) in vals.iter().enumerate() {
                if let Some(slot) = out.get_mut(r).and_then(|row| row.get_mut(c)) {
                    *slot = cell.clone();
                }
            }
        }
    }
    Ok((out, order))
}

struct SimpleRowPred {
    col_idx: Option<usize>,
    op: &'static str,
    threshold: f64,
}

impl SimpleRowPred {
    fn matches_row(&self, row: &[Cell]) -> bool {
        let vals: Vec<f64> = match self.col_idx {
            Some(c) => row.get(c).and_then(Cell::active_number).into_iter().collect(),
            None => row.iter().filter_map(Cell::active_number).collect(),
        };
        vals.into_iter().any(|v| match self.op {
            "<" => v < self.threshold,
            "<=" => v <= self.threshold,
            ">" => v > self.threshold,
            ">=" => v >= self.threshold,
            "==" => (v - self.threshold).abs() < 1e-12,
            "!=" => (v - self.threshold).abs() >= 1e-12,
            _ => false,
        })
    }
}

fn parse_excel_column_label(label: &str) -> Option<usize> {
    if label.is_empty() || !label.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut acc: usize = 0;
    for ch in label.bytes() {
        let digit = usize::from(ch.to_ascii_uppercase().checked_sub(b'A')?) + 1;
        acc = acc.checked_mul(26)?.checked_add(digit)?;
    }
    acc.checked_sub(1)
}

fn parse_simple_row_predicate(raw: &str, headers: &[String], col_count: usize) -> Result<Option<SimpleRowPred>, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let Some((op, lhs, rhs)) = ["<=", ">=", "==", "!=", "<", ">"].into_iter().find_map(|op| s.split_once(op).map(|(l, r)| (op, l, r))) else {
        return Err(format!("invalid exclude predicate `{s}`: expected `<column> <op> <number>` with op in <, <=, >, >=, ==, !="));
    };
    let threshold = rhs
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("invalid numeric threshold `{}` in exclude predicate `{s}`", rhs.trim()))?;
    let l = lhs.trim();
    if l.is_empty() || l == "*" || l.eq_ignore_ascii_case("any") {
        return Ok(Some(SimpleRowPred { col_idx: None, op, threshold }));
    }
    let unquoted =
        l.strip_prefix('[').and_then(|t| t.strip_suffix(']')).or_else(|| l.strip_prefix('"').and_then(|t| t.strip_suffix('"'))).map_or(l, str::trim);
    if let Some(pos) = headers.iter().position(|h| !h.trim().is_empty() && h.trim().eq_ignore_ascii_case(unquoted)) {
        return Ok(Some(SimpleRowPred { col_idx: Some(pos), op, threshold }));
    }
    if let Ok(idx) = unquoted.parse::<usize>() {
        if idx < col_count {
            return Ok(Some(SimpleRowPred { col_idx: Some(idx), op, threshold }));
        }
        return Err(format!("exclude predicate column index `{idx}` out of bounds (table has {col_count} columns)"));
    }
    if let Some(idx) = parse_excel_column_label(unquoted) {
        if idx < col_count {
            return Ok(Some(SimpleRowPred { col_idx: Some(idx), op, threshold }));
        }
        return Err(format!("exclude predicate column `{unquoted}` not found in headers or column range (0..{col_count})"));
    }
    Err(format!("unknown exclude predicate column `{l}`"))
}

fn check_extract_cell_budget(rows: usize, cols: usize, label: &str) -> Result<(), String> {
    let total = rows.checked_mul(cols).ok_or_else(|| format!("{label} dimensions ({rows}x{cols}) overflow cell limit"))?;
    if total > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!("{label} ({rows}x{cols} = {total} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
    }
    Ok(())
}

type ExtractedSheetGrid = (Vec<String>, Vec<String>, Vec<Vec<Cell>>, usize);
type ExtractedResultGrid = (Vec<String>, Vec<String>, Vec<Vec<Cell>>);

fn append_subcolumn_datasets(data_sets: &[curvebook_doc::DataSetColumn], subs: usize, headers: &mut Vec<String>, grid: &mut [Vec<Cell>]) {
    let subs = subs.max(1);
    for dcol in data_sets {
        for s in 0..subs {
            headers.push(if subs == 1 { dcol.title.clone() } else { format!("{}:{}", dcol.title, s + 1) });
        }
    }
    for (r, row_slot) in grid.iter_mut().enumerate() {
        for dcol in data_sets {
            for s in 0..subs {
                row_slot.push(dcol.cells.get(r).and_then(|rc| rc.get(s)).cloned().unwrap_or_default());
            }
        }
    }
}

fn extract_xy_preview(xy: &curvebook_doc::XyTable, row_count: usize, headers: &mut Vec<String>, grid: &mut [Vec<Cell>]) -> Vec<String> {
    let x_base = if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() };
    let x_subs = xy.x_mode.subcolumn_count();
    if x_subs <= 1 {
        headers.push(x_base);
    } else {
        for s in 0..x_subs {
            headers.push(if s == 0 { x_base.clone() } else { format!("{x_base}:{}", s + 1) });
        }
    }
    for (r, row_slot) in grid.iter_mut().enumerate() {
        if x_subs == 0 {
            row_slot.push(xy.materialized_x_cell_at(r));
        } else {
            for s in 0..x_subs {
                row_slot.push(xy.x_cells.get(r).and_then(|x| x.get(s)).cloned().unwrap_or_default());
            }
        }
    }
    append_subcolumn_datasets(&xy.data_sets, xy.y_subcolumn_mode.subcolumn_count(), headers, grid);
    xy.row_titles.iter().take(row_count).cloned().collect()
}

fn extract_nested_preview(nst: &curvebook_doc::NestedTable, row_count: usize, headers: &mut Vec<String>, grid: &mut [Vec<Cell>]) -> Vec<String> {
    for grp in &nst.groups {
        let units = grp.biological_unit_count().max(1);
        for u in 0..units {
            let sub_title = grp.subcolumn_titles.get(u).map(String::as_str).unwrap_or("").trim();
            if sub_title.is_empty() {
                headers.push(format!("{}:{}", grp.title, u + 1));
            } else {
                headers.push(sub_title.to_owned());
            }
        }
    }
    for (r, row_slot) in grid.iter_mut().enumerate() {
        for grp in &nst.groups {
            let units = grp.biological_unit_count().max(1);
            for u in 0..units {
                row_slot.push(grp.cells.get(r).and_then(|rc| rc.get(u)).cloned().unwrap_or_default());
            }
        }
    }
    nst.row_titles.iter().take(row_count).cloned().collect()
}

fn extract_datasheet_preview_grid(ds: &DataSheet, preset: &LocalePreset) -> Result<ExtractedSheetGrid, String> {
    let row_count = ds.archetype.row_count();
    let flat_cols = match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let x_subs = xy.x_mode.subcolumn_count().max(1);
            x_subs.saturating_add(xy.data_sets.len().saturating_mul(xy.y_subcolumn_mode.subcolumn_count().max(1)))
        }
        TableArchetype::Column(col) => col.data_sets.len().saturating_mul(col.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Grouped(grp) => grp.data_sets.len().saturating_mul(grp.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::MultipleVariables(mv) => mv.variables.len(),
        TableArchetype::Contingency(ct) => ct.data_sets.len(),
        TableArchetype::Survival(surv) => 1usize.saturating_add(surv.cohorts.len()),
        TableArchetype::PartsOfWhole(pow) => pow.data_sets.len(),
        TableArchetype::Nested(nst) => nst.groups.iter().map(|g| g.biological_unit_count().max(1)).sum(),
    };
    check_extract_cell_budget(row_count, flat_cols, "internal data sheet extraction")?;

    let mut headers = Vec::with_capacity(flat_cols);
    let mut grid = vec![Vec::with_capacity(flat_cols); row_count];
    let row_labels = match &ds.archetype {
        TableArchetype::Xy(xy) => extract_xy_preview(xy, row_count, &mut headers, &mut grid),
        TableArchetype::Column(col) => {
            append_subcolumn_datasets(&col.data_sets, col.subcolumn_mode.subcolumn_count(), &mut headers, &mut grid);
            col.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Grouped(grp) => {
            append_subcolumn_datasets(&grp.data_sets, grp.subcolumn_mode.subcolumn_count(), &mut headers, &mut grid);
            grp.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::MultipleVariables(mv) => {
            headers.extend(mv.variables.iter().map(|v| v.title.clone()));
            for (r, row_slot) in grid.iter_mut().enumerate() {
                row_slot.extend(mv.variables.iter().map(|v| v.cells.get(r).cloned().unwrap_or_default()));
            }
            mv.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Contingency(ct) => {
            append_subcolumn_datasets(&ct.data_sets, 1, &mut headers, &mut grid);
            ct.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Survival(surv) => {
            headers.push(if surv.time_title.trim().is_empty() { String::from("Elapsed Time") } else { surv.time_title.clone() });
            for (r, row_slot) in grid.iter_mut().enumerate() {
                row_slot.push(surv.times.get(r).cloned().unwrap_or_default());
            }
            append_subcolumn_datasets(&surv.cohorts, 1, &mut headers, &mut grid);
            surv.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::PartsOfWhole(pow) => {
            append_subcolumn_datasets(&pow.data_sets, 1, &mut headers, &mut grid);
            pow.slice_labels.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Nested(nst) => extract_nested_preview(nst, row_count, &mut headers, &mut grid),
    };
    let _ = preset;
    let excl = grid.iter().flatten().filter(|c| c.excluded).count();
    Ok((headers, row_labels, grid, excl))
}

fn extract_resultsheet_preview_grid(rs: &curvebook_doc::ResultSheet, active_tab_index: Option<usize>) -> Result<ExtractedResultGrid, String> {
    let Some(tab) = active_tab_index.and_then(|idx| rs.tabs.get(idx)).or_else(|| rs.tabs.first()) else {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    };
    let col_count = tab.column_headers.len().max(tab.rows.iter().map(Vec::len).max().unwrap_or(0));
    check_extract_cell_budget(tab.rows.len(), col_count, "internal result sheet extraction")?;
    let headers = tab.column_headers.clone();
    let row_labels = tab.row_labels.clone();
    let rows = tab
        .rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|rc| match rc {
                    ResultCell::Empty => Cell::empty(),
                    ResultCell::Number { value, .. } => Cell::number(*value),
                    ResultCell::Integer(n) => Cell::number(*n as f64),
                    ResultCell::PValue { raw, .. } => Cell::number(*raw),
                    ResultCell::Text(s) => Cell::text(s.clone()),
                    ResultCell::Boolean(b) => Cell::number(if *b { 1.0 } else { 0.0 }),
                    ResultCell::ConfidenceInterval { lower, upper } => {
                        if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                            Cell::text("Unavailable")
                        } else {
                            let lo = match lower {
                                CiBound::Finite(v) => v.to_string(),
                                CiBound::Open => String::from("-inf"),
                                CiBound::Unavailable => String::from("Unavailable"),
                            };
                            let hi = match upper {
                                CiBound::Finite(v) => v.to_string(),
                                CiBound::Open => String::from("+inf"),
                                CiBound::Unavailable => String::from("Unavailable"),
                            };
                            Cell::text(format!("[{lo}, {hi}]"))
                        }
                    }
                })
                .collect()
        })
        .collect();
    Ok((headers, row_labels, rows))
}
