//! Plate-map file save/load, sheet layout import, and pasted plate grid parsing intent executors.

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::EngineError;

use crate::UiApp;
use crate::egui_shell::intents::UiIntentOutcome;
use crate::egui_shell::{import_wizard, plate_editor};

fn validate_cbplate_raw_path(trimmed: &str) -> Result<(), EngineError> {
    if trimmed.contains('\0') {
        return Err(EngineError::with_code(ErrorCode::BadInput, "plate map path must not contain NUL bytes"));
    }
    if trimmed.ends_with('/') || trimmed.ends_with('\\') || trimmed == "." || trimmed.ends_with("/.") || trimmed.ends_with("\\.") {
        return Err(EngineError::with_code(ErrorCode::BadInput, "plate map path must name a file, not a directory"));
    }
    Ok(())
}

fn normalize_cbplate_save_path(trimmed: &str) -> std::path::PathBuf {
    let mut path = std::path::PathBuf::from(trimmed);
    let has_ext = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(curvebook_format::PLATE_MAP_EXTENSION));
    let is_protected_native = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(curvebook_format::EXTENSION) || e.eq_ignore_ascii_case(curvebook_format::TEMPLATE_EXTENSION))
        || path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().ends_with(".curvebook.d"));
    if !has_ext
        && !is_protected_native
        && let Some(file_name) = path.file_name().and_then(|n| n.to_str())
    {
        path.set_file_name(format!("{file_name}.{}", curvebook_format::PLATE_MAP_EXTENSION));
    }
    path
}

pub(super) fn execute_save_plate_map_file(app: &mut UiApp, raw_path: &str) -> Result<UiIntentOutcome, EngineError> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        app.grid.import_reshape.plate_status_message =
            Some((crate::import_state::PlateStatusKind::Error, String::from("Enter a .cbplate file path before saving.")));
        return Err(EngineError::with_code(ErrorCode::BadInput, "enter a .cbplate file path before saving"));
    }
    if let Err(err) = validate_cbplate_raw_path(trimmed) {
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Save failed: {err}")));
        return Err(err);
    }
    let path = normalize_cbplate_save_path(trimmed);
    let path_str = path.to_string_lossy().into_owned();

    let existing_bytes =
        app.session().path_policy().read_binary_file_if_exists(&path_str, "plate map file", curvebook_format::MAX_PLATE_MAP_FILE_BYTES).map_err(
            |err| {
                app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Save failed: {err}")));
                err
            },
        )?;
    if path.file_name().is_none() {
        let err = EngineError::with_code(ErrorCode::BadInput, "plate map path must name a file, not a directory");
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Save failed: {err}")));
        return Err(err);
    }
    if let Some(bytes) = existing_bytes {
        curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(&bytes).map_err(|err| {
            let engine_err = EngineError::from(err);
            app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Save failed: {engine_err}")));
            engine_err
        })?;
    }

    let geom = if app.grid.import_reshape.mode == crate::grid_view::ImportReshapeMode::Plate384 {
        curvebook_doc::PlateGeometry::Wells384
    } else {
        curvebook_doc::PlateGeometry::Wells96
    };
    let roles = plate_editor::materialize_plate_roles(&app.grid.import_reshape.plate_roles, geom);
    let name =
        if app.grid.import_reshape.title.trim().is_empty() { String::from("Plate Layout") } else { app.grid.import_reshape.title.trim().to_owned() };
    let x_title = if app.grid.import_reshape.x_title.trim().is_empty() {
        String::from("Concentration")
    } else {
        app.grid.import_reshape.x_title.trim().to_owned()
    };
    let file = curvebook_format::PlateMapFile::new(name, geom, x_title, roles).map_err(|err| {
        let engine_err = EngineError::from(err);
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Save failed: {engine_err}")));
        engine_err
    })?;
    let json = curvebook_format::serialize_cbplate_json(&file, true).map_err(|err| {
        let engine_err = EngineError::from(err);
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Save failed: {engine_err}")));
        engine_err
    })?;
    let _ = app.session().write_guarded_export(&path_str, json.as_bytes(), curvebook_format::PLATE_MAP_EXTENSION).map_err(|err| {
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Save failed: {err}")));
        err
    })?;

    app.grid.import_reshape.plate_template_path = path_str.clone();
    app.grid.import_reshape.plate_status_message =
        Some((crate::import_state::PlateStatusKind::Info, format!("Saved .cbplate ({} wells): {path_str}", file.wells.len())));
    app.egui_views.import_wizard.plate.cbplate_path_draft = path_str;
    Ok(UiIntentOutcome::ShellUpdated)
}

pub(super) fn execute_load_plate_map_file(app: &mut UiApp, raw_path: &str) -> Result<UiIntentOutcome, EngineError> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        app.grid.import_reshape.plate_status_message =
            Some((crate::import_state::PlateStatusKind::Error, String::from("Enter a .cbplate file path before loading.")));
        return Err(EngineError::with_code(ErrorCode::BadInput, "enter a .cbplate file path before loading"));
    }
    if let Err(err) = validate_cbplate_raw_path(trimmed) {
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Load failed: {err}")));
        return Err(err);
    }
    let bytes =
        app.session().path_policy().read_binary_file(trimmed, "plate map file", curvebook_format::MAX_PLATE_MAP_FILE_BYTES).map_err(|err| {
            app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Load failed: {err}")));
            err
        })?;
    let raw = String::from_utf8(bytes).map_err(|err| {
        let msg = format!("plate map file `{trimmed}` is not valid UTF-8: {err}");
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Load failed: {msg}")));
        EngineError::with_code(ErrorCode::CorruptData, msg)
    })?;
    let file = curvebook_format::parse_cbplate_json(&raw).map_err(|err| {
        let engine_err = EngineError::from(err);
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, format!("Load failed: {engine_err}")));
        engine_err
    })?;
    app.grid.import_reshape.mode = match file.geometry {
        curvebook_doc::PlateGeometry::Wells96 => crate::grid_view::ImportReshapeMode::Plate96,
        curvebook_doc::PlateGeometry::Wells384 => crate::grid_view::ImportReshapeMode::Plate384,
    };
    app.grid.import_reshape.x_title = file.x_title.clone();
    app.grid.import_reshape.plate_roles = file.wells.iter().map(plate_editor::role_to_json).collect();
    app.grid.import_reshape.plate_layout_source = crate::grid_view::PlateLayoutSourceMode::InteractiveGrid;
    app.grid.import_reshape.plate_template_path = trimmed.to_owned();
    app.grid.import_reshape.plate_status_message =
        Some((crate::import_state::PlateStatusKind::Info, format!("Loaded .cbplate `{}` ({} wells)", file.name, file.wells.len())));
    app.egui_views.import_wizard.tidy.x_title_draft = file.x_title;
    app.egui_views.import_wizard.plate.cbplate_path_draft = trimmed.to_owned();
    app.egui_views.import_wizard.plate.subtab = import_wizard::PlateSubTab::Layout;
    Ok(UiIntentOutcome::ShellUpdated)
}

pub(super) fn execute_load_plate_layout_from_sheet(
    app: &mut UiApp,
    layout_sheet_id: &SheetId,
    x_grid_sheet_id: Option<&SheetId>,
    blank_labels: Vec<String>,
    positive_control_labels: Vec<String>,
) -> Result<UiIntentOutcome, EngineError> {
    let doc = app.session.document();
    let Some(layout_sheet) = doc.data_sheet(layout_sheet_id).or_else(|| doc.result_sheet(layout_sheet_id).and_then(|r| r.analyzable_data.as_ref()))
    else {
        let msg = format!("plate layout sheet `{}` not found", layout_sheet_id.as_str());
        app.shell.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, msg.clone()));
        return Err(EngineError::with_code(ErrorCode::BadInput, msg));
    };
    let (_, label_grid) = curvebook_transform::extract_plate_grid_from_datasheet(layout_sheet).map_err(|err| {
        let msg = err.to_string();
        app.shell.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, msg.clone()));
        EngineError::with_code(ErrorCode::BadInput, msg)
    })?;
    let x_grid = if let Some(xid) = x_grid_sheet_id {
        let Some(x_sheet) = doc.data_sheet(xid).or_else(|| doc.result_sheet(xid).and_then(|r| r.analyzable_data.as_ref())) else {
            let msg = format!("plate X-grid sheet `{}` not found", xid.as_str());
            app.shell.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, msg.clone()));
            return Err(EngineError::with_code(ErrorCode::BadInput, msg));
        };
        let (_, xg) = curvebook_transform::extract_plate_x_grid_from_datasheet(x_sheet).map_err(|err| {
            let msg = err.to_string();
            app.shell.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, msg.clone()));
            EngineError::with_code(ErrorCode::BadInput, msg)
        })?;
        Some(xg)
    } else {
        None
    };

    let name =
        if app.grid.import_reshape.title.trim().is_empty() { String::from("Plate Layout") } else { app.grid.import_reshape.title.trim().to_owned() };
    let x_title = if app.grid.import_reshape.x_title.trim().is_empty() {
        String::from("Concentration")
    } else {
        app.grid.import_reshape.x_title.trim().to_owned()
    };
    let opts = curvebook_transform::PlateGridBuildOptions {
        name,
        x_title,
        blank_labels: blank_labels.clone(),
        positive_control_labels: positive_control_labels.clone(),
        target_kind: plate_editor::to_target_archetype_kind(app.grid.import_reshape.target_kind),
    };
    let (template, warnings) = curvebook_transform::build_plate_template_from_grids(&label_grid, x_grid.as_deref(), &opts).map_err(|err| {
        let msg = err.to_string();
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, msg.clone()));
        EngineError::with_code(ErrorCode::BadInput, msg)
    })?;

    app.grid.import_reshape.mode = match template.geometry {
        curvebook_doc::PlateGeometry::Wells96 => crate::grid_view::ImportReshapeMode::Plate96,
        curvebook_doc::PlateGeometry::Wells384 => crate::grid_view::ImportReshapeMode::Plate384,
    };
    app.grid.import_reshape.plate_roles = template.wells.iter().map(plate_editor::role_to_json).collect();
    app.grid.import_reshape.plate_layout_source = crate::grid_view::PlateLayoutSourceMode::InteractiveGrid;
    app.grid.import_reshape.plate_layout_sheet_id = Some(layout_sheet_id.as_str().to_owned());
    app.grid.import_reshape.plate_x_grid_sheet_id = x_grid_sheet_id.map(|id| id.as_str().to_owned());
    app.grid.import_reshape.plate_blank_labels = blank_labels;
    app.grid.import_reshape.plate_positive_control_labels = positive_control_labels;
    let mut status = format!("Loaded {}×{} layout from sheet", template.geometry.rows(), template.geometry.cols());
    if let Some(first_warn) = warnings.first() {
        status.push_str(&format!(" ({first_warn})"));
    }
    app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Info, status));
    app.egui_views.import_wizard.plate.subtab = import_wizard::PlateSubTab::Layout;
    Ok(UiIntentOutcome::ShellUpdated)
}

const MAX_PLATE_MATRIX_ROWS: usize = 64;
const MAX_PLATE_MATRIX_COLS: usize = 64;
const MAX_PLATE_MATRIX_BYTES: usize = 512 * 1024;

fn parse_plate_text_matrix(raw: &str, decimal_separator: char) -> Result<Vec<Vec<String>>, EngineError> {
    if raw.len() > MAX_PLATE_MATRIX_BYTES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("plate text matrix ({} bytes) exceeds {MAX_PLATE_MATRIX_BYTES}-byte limit", raw.len()),
        ));
    }
    let normalized = if raw.contains('\r') { raw.replace("\r\n", "\n").replace('\r', "\n") } else { raw.to_owned() };
    let mut lines: Vec<&str> = normalized.split('\n').collect();
    // Strip only leading/trailing completely empty lines without delimiters so empty corner wells
    // (leading/trailing tabs) and interior empty rows are preserved (`CB-1835`).
    let leading = lines.iter().take_while(|l| l.is_empty()).count();
    lines.drain(..leading);
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    if lines.len() > MAX_PLATE_MATRIX_ROWS {
        return Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("plate text matrix exceeds maximum of {MAX_PLATE_MATRIX_ROWS} rows")));
    }
    let delim = if lines.iter().any(|l| l.contains('\t')) {
        '\t'
    } else if decimal_separator == ',' && lines.iter().any(|l| l.contains(';')) {
        ';'
    } else if lines.iter().any(|l| l.contains(',')) {
        ','
    } else if lines.iter().any(|l| l.contains(';')) {
        ';'
    } else {
        '\t'
    };
    let opts = curvebook_format::CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator,
        thousands_separator: None,
        header_rows: 0,
        has_row_titles: false,
        parse_asterisk_exclusions: false,
        missing_sentinels: Vec::new(),
        excluded_sentinels: Vec::new(),
        ..curvebook_format::CsvOptions::csv()
    };
    let joined = lines.join("\n");
    let records = curvebook_format::parse_delimited_records(&joined, &opts)
        .map_err(|err| EngineError::with_code(ErrorCode::BadInput, format!("failed to parse plate text matrix: {err}")))?;
    if records.len() > MAX_PLATE_MATRIX_ROWS {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("plate text matrix ({} rows) exceeds maximum of {MAX_PLATE_MATRIX_ROWS} rows", records.len()),
        ));
    }
    if let Some((row_idx, row)) = records.iter().enumerate().find(|(_, r)| r.len() > MAX_PLATE_MATRIX_COLS) {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("plate text matrix row {} ({} columns) exceeds maximum of {MAX_PLATE_MATRIX_COLS} columns", row_idx + 1, row.len()),
        ));
    }
    Ok(records)
}

pub(super) fn execute_apply_plate_grids_text(
    app: &mut UiApp,
    label_grid_text: &str,
    x_grid_text: &str,
    blank_labels: Vec<String>,
    positive_control_labels: Vec<String>,
) -> Result<UiIntentOutcome, EngineError> {
    let dec = app.locale_preset.decimal_separator;
    let label_grid = parse_plate_text_matrix(label_grid_text, dec).inspect_err(|err| {
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, err.to_string()));
    })?;
    let x_grid = if x_grid_text.trim().is_empty() {
        None
    } else {
        let raw_x = parse_plate_text_matrix(x_grid_text, dec).inspect_err(|err| {
            app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, err.to_string()));
        })?;
        let parsed: Vec<Vec<Option<f64>>> = raw_x
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|tok| {
                        let t = tok.trim();
                        if t.is_empty() {
                            None
                        } else {
                            crate::grid_view::parse_localized_number_input(t, &app.locale_preset).filter(|v| v.is_finite())
                        }
                    })
                    .collect()
            })
            .collect();
        Some(parsed)
    };

    let name =
        if app.grid.import_reshape.title.trim().is_empty() { String::from("Plate Layout") } else { app.grid.import_reshape.title.trim().to_owned() };
    let x_title = if app.grid.import_reshape.x_title.trim().is_empty() {
        String::from("Concentration")
    } else {
        app.grid.import_reshape.x_title.trim().to_owned()
    };
    let opts = curvebook_transform::PlateGridBuildOptions {
        name,
        x_title,
        blank_labels: blank_labels.clone(),
        positive_control_labels: positive_control_labels.clone(),
        target_kind: plate_editor::to_target_archetype_kind(app.grid.import_reshape.target_kind),
    };
    let (template, warnings) = curvebook_transform::build_plate_template_from_grids(&label_grid, x_grid.as_deref(), &opts).map_err(|err| {
        let msg = err.to_string();
        app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Error, msg.clone()));
        EngineError::with_code(ErrorCode::BadInput, msg)
    })?;

    app.grid.import_reshape.mode = match template.geometry {
        curvebook_doc::PlateGeometry::Wells96 => crate::grid_view::ImportReshapeMode::Plate96,
        curvebook_doc::PlateGeometry::Wells384 => crate::grid_view::ImportReshapeMode::Plate384,
    };
    app.grid.import_reshape.plate_roles = template.wells.iter().map(plate_editor::role_to_json).collect();
    app.grid.import_reshape.plate_layout_source = crate::grid_view::PlateLayoutSourceMode::InteractiveGrid;
    app.grid.import_reshape.plate_blank_labels = blank_labels;
    app.grid.import_reshape.plate_positive_control_labels = positive_control_labels;
    let mut status = format!("Applied {}×{} pasted plate grid", template.geometry.rows(), template.geometry.cols());
    if let Some(first_warn) = warnings.first() {
        status.push_str(&format!(" ({first_warn})"));
    }
    app.grid.import_reshape.plate_status_message = Some((crate::import_state::PlateStatusKind::Info, status));
    app.egui_views.import_wizard.plate.subtab = import_wizard::PlateSubTab::Layout;
    Ok(UiIntentOutcome::ShellUpdated)
}
