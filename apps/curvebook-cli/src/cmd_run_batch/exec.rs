//! Batch session opening, CSV/TSV input loading, budgeted command execution, and exports.

use curvebook_doc::{ErrorCode, ProjectDocument, ResultStatus};
use curvebook_engine::cmd::Caller;
use curvebook_engine::{EngineError, ExternalPathPolicy, Session};
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, instantiate_template_bytes_with_warnings};
use serde_json::{Map, Value, json};

use super::{
    BatchExportSpec, BatchInputSpec, BoundedWarnings, ExecutedCommands, ExecutedExports, ParsedCommand, ParsedManifest, RunBudget,
    account_retained_json_bytes,
};
use crate::cmd_convert::{ExportRequest, load_project_from_path_with_policy};
use crate::error::CliError;
use crate::sandbox::PathResolver;

pub(super) fn ensure_no_failed_result_sheets(doc: &ProjectDocument) -> Result<(), CliError> {
    let mut failed_entries = Vec::new();
    let mut descriptions = Vec::new();
    let mut first_code: Option<ErrorCode> = None;

    for rs in &doc.result_sheets {
        if let ResultStatus::Failed { code, message } = &rs.status {
            if first_code.is_none() {
                first_code = Some(*code);
            }
            let title = rs.title();
            let label = if title.is_empty() { rs.id.to_string() } else { format!("{title} ({})", rs.id) };
            descriptions.push(format!("{label}: [{}] {message}", code.as_str()));
            failed_entries.push(json!({
                "sheet_id": rs.id.to_string(),
                "title": title,
                "code": code.as_str(),
                "message": message,
            }));
        }
    }

    if descriptions.is_empty() {
        return Ok(());
    }

    // Batch failures must always map to exit code 1 (`EXIT_RUNTIME`); Cancelled/PathEscape would otherwise map to 130/2.
    let outer_code = match first_code {
        Some(ErrorCode::Cancelled | ErrorCode::PathEscape) | None => ErrorCode::SolverFailed,
        Some(code) => code,
    };
    let err =
        EngineError::with_code(outer_code, format!("batch failed with {} failed result sheet(s): {}", descriptions.len(), descriptions.join("; ")))
            .with_remediation("Fix the input data, column types, or analysis settings for the failed result sheet(s) before exporting.")
            .with_details(json!({
                "failed_count": failed_entries.len(),
                "failed_result_sheets": failed_entries,
            }));
    Err(CliError::Engine(err))
}

pub(super) fn open_manifest_base_session(manifest: &ParsedManifest, resolver: &PathResolver) -> Result<(Session, Vec<String>), CliError> {
    if let Some(tpl_path) = &manifest.template_path {
        let bytes = resolver.read_regular_file_bytes(tpl_path, MAX_ARCHIVE_FILE_BYTES, "template")?;
        // Same path as `project.instantiateTemplate` and the desktop template open: keep the archive's load
        // warnings and normalize legacy specs, so one template behaves the same on every surface (`CB-1118`).
        let (mut doc, mut warnings) = instantiate_template_bytes_with_warnings(&bytes, None)?;
        warnings.extend(curvebook_engine::normalize_loaded_document(&mut doc));
        let mut session = Session::from_document(doc);
        session.set_record_undo(false);
        return Ok((session, warnings));
    }
    if let Some(proj_path) = &manifest.project_path {
        let policy = resolver.to_engine_policy();
        let raw = proj_path.to_string_lossy();
        let (loaded, _bytes) = load_project_from_path_with_policy(&policy, &raw, false, None)?;
        let mut session = Session::from_document(loaded.doc);
        session.set_record_undo(false);
        return Ok((session, loaded.warnings));
    }
    Ok((Session::new_without_undo(), Vec::new()))
}

pub(super) fn load_manifest_inputs(
    session: &mut Session,
    inputs: &[BatchInputSpec],
    resolver: &PathResolver,
    budget: &RunBudget,
) -> Result<Vec<String>, CliError> {
    let mut warnings = BoundedWarnings::default();
    for (idx, input) in inputs.iter().enumerate() {
        budget.check()?;
        let raw_bytes = resolver.read_regular_file_bytes(&input.csv_path, MAX_CSV_FILE_BYTES, "input")?;
        let csv_text = curvebook_format::decode_delimited_text_bytes(&raw_bytes, &input.csv_path.display().to_string())?;

        let matched_sheet_id = resolve_existing_data_sheet_id(session.document(), input.sheet.as_deref());
        let target_sheet_id = matched_sheet_id.clone().or_else(|| input.sheet.clone()).unwrap_or_else(|| format!("data_{}", idx + 1));

        let mut params = Map::new();
        params.insert(String::from("csv"), Value::String(csv_text));
        params.insert(String::from("sheet_id"), Value::String(target_sheet_id));
        params.insert(String::from("replace"), Value::Bool(matched_sheet_id.is_some()));
        if let Some(kind) = &input.kind {
            params.insert(String::from("archetype"), Value::String(kind.clone()));
        } else if matched_sheet_id.is_none() {
            params.insert(String::from("archetype"), Value::String(String::from("xy")));
        }
        if let Some(mode) = &input.subcolumn_mode {
            params.insert(String::from("subcolumn_mode"), Value::String(mode.clone()));
        }
        if let Some(replicates) = input.replicates {
            params.insert(String::from("replicates"), Value::from(replicates));
        }
        if let Some(delim) = &input.delimiter {
            params.insert(String::from("delimiter"), Value::String(delim.clone()));
        }
        if let Some(dec) = &input.decimal_separator {
            params.insert(String::from("decimal_separator"), Value::String(dec.clone()));
        }

        let outcome = session.execute_with_caller("table.importCsv", Value::Object(params), Caller::Cli, &budget.cancelled)?;
        for w in outcome.warnings {
            warnings.push_unique(w);
        }
    }
    Ok(warnings.into_vec())
}

fn resolve_existing_data_sheet_id(doc: &ProjectDocument, sheet: Option<&str>) -> Option<String> {
    let needle = sheet?;
    doc.data_sheets
        .iter()
        .find(|d| d.id.as_str() == needle)
        .or_else(|| doc.data_sheets.iter().find(|d| d.title == needle))
        .or_else(|| doc.data_sheets.iter().find(|d| d.title.eq_ignore_ascii_case(needle)))
        .map(|d| d.id.as_str().to_owned())
}

pub(super) fn execute_commands_with_budget(
    session: &mut Session,
    commands: Vec<ParsedCommand>,
    retain_results: bool,
    budget: &RunBudget,
) -> Result<ExecutedCommands, CliError> {
    let mut results = if retain_results { Vec::with_capacity(commands.len()) } else { Vec::new() };
    let mut warnings = BoundedWarnings::default();
    let mut commands_executed = 0usize;
    let mut retained_bytes = 0usize;
    for mut entry in commands {
        budget.check()?;
        apply_command_convenience_defaults(session.document(), &entry.cmd, &mut entry.params);
        let outcome = session.execute_with_caller(&entry.cmd, entry.params, Caller::Cli, &budget.cancelled)?;
        commands_executed = commands_executed.saturating_add(1);
        for w in &outcome.warnings {
            eprintln!("warning: {w}");
            warnings.push_unique(w.clone());
        }
        if retain_results {
            let mut entry_json = json!({
                "index": entry.index,
                "id": entry.id,
                "cmd": entry.cmd,
                "mutated": outcome.mutated,
                "message": outcome.message,
                "result": outcome.payload,
            });
            if !outcome.warnings.is_empty()
                && let Some(obj) = entry_json.as_object_mut()
            {
                obj.insert(String::from("warnings"), json!(outcome.warnings));
            }
            account_retained_json_bytes(
                &mut retained_bytes,
                &entry_json,
                budget.max_result_bytes,
                &format!("command #{} (`{}`)", entry.index + 1, entry.cmd),
            )?;
            results.push(entry_json);
        }
    }
    Ok(ExecutedCommands { commands_executed, results, warnings: warnings.into_vec(), retained_bytes })
}

pub(super) fn execute_batch_exports(
    doc: &ProjectDocument,
    policy: &ExternalPathPolicy,
    exports: &[BatchExportSpec],
    retain_results: bool,
    budget: &RunBudget,
    mut retained_bytes: usize,
    all_warnings: &mut BoundedWarnings,
) -> Result<ExecutedExports, CliError> {
    let mut summaries = if retain_results { Vec::with_capacity(exports.len()) } else { Vec::new() };
    let mut exports_written = 0usize;
    for (idx, exp) in exports.iter().enumerate() {
        budget.check()?;
        let ttf_font_bytes = exp
            .ttf_font_path
            .as_deref()
            .map(|font_path| {
                let raw = font_path.to_string_lossy();
                curvebook_engine::services::load_validated_ttf_font(policy, &raw).map_err(CliError::from)
            })
            .transpose()?;
        let summary = crate::cmd_convert::export_from_document_with_policy(
            &ExportRequest {
                doc,
                out_path: &exp.out_path,
                format: exp.format,
                sheet: exp.sheet.as_deref(),
                dpi: exp.dpi,
                pretty: exp.pretty,
                tab_index: exp.tab_index,
                pdf_version: exp.pdf_version,
                embedded_truetype_font: ttf_font_bytes.as_deref(),
                experimental: exp.experimental,
                advanced: exp.advanced.clone(),
                cancelled: Some(&budget.cancelled),
            },
            policy,
        )?;
        exports_written = exports_written.saturating_add(1);
        if !retain_results {
            for w in &summary.warnings {
                eprintln!("warning: {w}");
            }
            for w in &summary.export_warnings {
                eprintln!("warning: {w}");
            }
        }
        for w in &summary.export_warnings {
            all_warnings.push_unique(w.clone());
        }
        if retain_results {
            let mut export_json = json!({
                "out": summary.out_path,
                "format": summary.format,
                "sheet_id": summary.sheet_id,
                "bytes_written": summary.bytes_written,
                "figure_warnings": summary.warnings,
            });
            if !summary.export_warnings.is_empty()
                && let Some(obj) = export_json.as_object_mut()
            {
                obj.insert(String::from("warnings"), json!(summary.export_warnings));
            }
            account_retained_json_bytes(&mut retained_bytes, &export_json, budget.max_result_bytes, &format!("export #{}", idx + 1))?;
            summaries.push(export_json);
        }
    }
    Ok(ExecutedExports { exports_written, summaries })
}

fn apply_command_convenience_defaults(doc: &ProjectDocument, cmd: &str, params: &mut Value) {
    if (cmd == "info.setConstant" || cmd == "info.setNote" || cmd == "info.removeConstant")
        && let Some(obj) = params.as_object_mut()
    {
        let has_sheet = obj.contains_key("sheet_id") || obj.contains_key("sheetId") || obj.contains_key("info_sheet_id") || obj.contains_key("id");
        if !has_sheet && let [only_info] = doc.info_sheets.as_slice() {
            obj.insert(String::from("sheet_id"), Value::String(only_info.id.as_str().to_owned()));
        }
    }
}
