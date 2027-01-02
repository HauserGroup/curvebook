//! `curvebook-cli report <file> [flags]` — single-call analysis report wrapper over `result.generateReport`.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use curvebook_doc::ProjectDocument;
use curvebook_engine::Session;
use curvebook_engine::cmd::Caller;
use curvebook_engine::services::with_file_hook_path;
use serde_json::{Map, Value, json};

use crate::FlagCursor;
use crate::cmd_convert::load_project_from_path_with_policy;
use crate::error::{CliError, print_json_pretty};
use crate::sandbox::{PathResolver, WorkdirGuard};

const REPORT_USAGE: &str = "usage: curvebook-cli report <file> [--sheet <id>] [--format markdown|plain|latex] [--scope full|methods] [--figure <id>] [--include-audit] [--out <file>] [--workdir <dir>] [--json]";

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReportArgs {
    file: String,
    sheet: Option<String>,
    format: Option<String>,
    scope: Option<String>,
    figure: Option<String>,
    include_audit: Option<bool>,
    out: Option<String>,
    workdir: Option<PathBuf>,
    json: bool,
}

/// Execute `curvebook-cli report <file> ...` via the canonical `result.generateReport` engine command.
pub fn run_report(args: &[String]) -> Result<(), CliError> {
    let parsed = parse_report_args(args)?;
    let resolver = match parsed.workdir.as_deref() {
        Some(dir) => PathResolver::Sandboxed(WorkdirGuard::new(dir)?),
        None => PathResolver::Unconstrained { base_dir: PathBuf::from(".") },
    };
    let policy = resolver.to_engine_policy();
    let resolved_in = resolver.resolve(&parsed.file)?;

    let raw_in = resolved_in.to_string_lossy();
    let (loaded, _bytes) = load_project_from_path_with_policy(&policy, &raw_in, false, None)?;
    let result_sheet_id = resolve_result_sheet_id(&loaded.doc, parsed.sheet.as_deref())?;

    let mut params_map = Map::new();
    params_map.insert(String::from("result_sheet_id"), json!(result_sheet_id));
    if let Some(ref fmt) = parsed.format {
        params_map.insert(String::from("format"), json!(fmt));
    }
    if let Some(ref scope) = parsed.scope {
        params_map.insert(String::from("scope"), json!(scope));
    }
    if let Some(ref fig) = parsed.figure {
        params_map.insert(String::from("figure_sheet_id"), json!(fig));
    }
    if let Some(inc) = parsed.include_audit {
        params_map.insert(String::from("include_audit"), json!(inc));
    }
    if let Some(ref out_path) = parsed.out {
        params_map.insert(String::from("path"), json!(out_path));
    }
    let mut params = Value::Object(params_map);
    resolver.sanitize_params(&mut params)?;

    let mut session = Session::from_document(loaded.doc);
    session.set_record_undo(false);
    session.set_path_policy(policy);

    let cancelled = AtomicBool::new(false);
    let outcome = with_file_hook_path(Some(&resolved_in), || session.execute_with_caller("result.generateReport", params, Caller::Cli, &cancelled))?;

    let warnings: Vec<String> = loaded.warnings.into_iter().map(|w| format!("input: {w}")).chain(outcome.warnings).collect();
    for w in &warnings {
        eprintln!("warning: {w}");
    }

    if parsed.json {
        let mut payload = json!({
            "ok": true,
            "file": parsed.file,
            "command_id": "result.generateReport",
            "message": outcome.message,
            "result": outcome.payload,
        });
        if !warnings.is_empty()
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert(String::from("warnings"), json!(warnings));
        }
        print_json_pretty(&payload)?;
    } else if parsed.out.is_some() {
        println!("{}", outcome.message);
    } else if let Some(text) = outcome.payload.get("report").and_then(Value::as_str) {
        if text.ends_with('\n') {
            print!("{text}");
        } else {
            println!("{text}");
        }
    } else {
        println!("{}", outcome.message);
    }
    Ok(())
}

fn resolve_result_sheet_id(doc: &ProjectDocument, requested: Option<&str>) -> Result<String, CliError> {
    if let Some(raw) = requested {
        if let Some(found) = doc.result_sheets.iter().find(|r| r.id.as_str() == raw) {
            return Ok(found.id.as_str().to_owned());
        }
        let title_matches: Vec<&str> = doc.result_sheets.iter().filter(|r| r.title().eq_ignore_ascii_case(raw)).map(|r| r.id.as_str()).collect();
        if title_matches.len() == 1
            && let Some(&matched) = title_matches.first()
        {
            return Ok(matched.to_owned());
        }
        return Ok(raw.to_owned());
    }
    doc.result_sheets
        .first()
        .map(|r| r.id.as_str().to_owned())
        .ok_or_else(|| CliError::Runtime(String::from("project contains no result sheets to report")))
}

fn set_opt_unique(slot: &mut Option<String>, val: &str, flag_name: &str) -> Result<(), CliError> {
    if val.trim().is_empty() {
        return Err(CliError::Usage(format!("{flag_name} requires a non-empty value")));
    }
    if slot.is_some() {
        return Err(CliError::Usage(format!("duplicate `{flag_name}` flag supplied")));
    }
    *slot = Some(val.to_owned());
    Ok(())
}

fn set_include_audit(slot: &mut Option<bool>, value: bool) -> Result<(), CliError> {
    if let Some(prev) = *slot
        && prev != value
    {
        return Err(CliError::Usage(String::from("cannot combine `--include-audit` and `--no-include-audit`")));
    }
    *slot = Some(value);
    Ok(())
}

fn parse_report_args(args: &[String]) -> Result<ReportArgs, CliError> {
    let mut file: Option<String> = None;
    let mut sheet: Option<String> = None;
    let mut format: Option<String> = None;
    let mut scope: Option<String> = None;
    let mut figure: Option<String> = None;
    let mut include_audit: Option<bool> = None;
    let mut out: Option<String> = None;
    let mut workdir: Option<PathBuf> = None;
    let mut json = false;
    let mut cursor = FlagCursor::new(args);
    let mut positional_only = false;

    while let Some(arg) = cursor.peek() {
        if !positional_only && arg == "--" {
            let _ = cursor.next_arg();
            positional_only = true;
            continue;
        }
        if !positional_only {
            if let Some(val) = cursor.take_value("--sheet", "--sheet requires a result sheet ID or title")? {
                set_opt_unique(&mut sheet, val, "--sheet")?;
                continue;
            }
            if let Some(val) = cursor.take_value("--format", "--format requires `markdown`, `plain`, or `latex`")? {
                set_opt_unique(&mut format, val, "--format")?;
                continue;
            }
            if let Some(val) = cursor.take_value("--scope", "--scope requires `full` or `methods`")? {
                set_opt_unique(&mut scope, val, "--scope")?;
                continue;
            }
            if let Some(val) = cursor.take_value("--figure", "--figure requires a graph sheet ID")? {
                set_opt_unique(&mut figure, val, "--figure")?;
                continue;
            }
            if cursor.take_bool("--include-audit") {
                set_include_audit(&mut include_audit, true)?;
                continue;
            }
            if cursor.take_bool("--no-include-audit") {
                set_include_audit(&mut include_audit, false)?;
                continue;
            }
            if let Some(val) = cursor.take_value("--out", "--out requires an output file path")? {
                set_opt_unique(&mut out, val, "--out")?;
                continue;
            }
            if let Some(val) = cursor.take_value("-o", "-o requires an output file path")? {
                set_opt_unique(&mut out, val, "--out")?;
                continue;
            }
            if let Some(raw_wd) = cursor.take_value("--workdir", "--workdir requires a directory path")? {
                if raw_wd.trim().is_empty() {
                    return Err(CliError::Usage(String::from("--workdir requires a directory path")));
                }
                workdir = Some(PathBuf::from(raw_wd));
                continue;
            }
            if cursor.take_bool("--json") {
                json = true;
                continue;
            }
            if arg.starts_with('-') {
                return Err(CliError::Usage(format!("unknown flag `{arg}` for `report`\n{REPORT_USAGE}")));
            }
        }
        let Some(pos) = cursor.next_arg() else {
            break;
        };
        if file.is_some() {
            return Err(CliError::Usage(format!("unexpected extra positional argument `{pos}`\n{REPORT_USAGE}")));
        }
        file = Some(pos.to_owned());
    }

    let file = file.ok_or_else(|| CliError::Usage(String::from(REPORT_USAGE)))?;
    Ok(ReportArgs { file, sheet, format, scope, figure, include_audit, out, workdir, json })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{ReportArgs, parse_report_args};

    fn vec_args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parse_report_args_defaults_and_flags() {
        let def = parse_report_args(&vec_args(&["study.curvebook"])).expect("default args");
        assert_eq!(
            def,
            ReportArgs {
                file: String::from("study.curvebook"),
                sheet: None,
                format: None,
                scope: None,
                figure: None,
                include_audit: None,
                out: None,
                workdir: None,
                json: false,
            }
        );

        let full = parse_report_args(&vec_args(&[
            "study.curvebook",
            "--sheet",
            "t-01",
            "--format=markdown",
            "--scope",
            "full",
            "--figure",
            "g-01",
            "--include-audit",
            "-o",
            "report.md",
            "--workdir",
            "/data",
            "--json",
        ]))
        .expect("full args");
        assert_eq!(
            full,
            ReportArgs {
                file: String::from("study.curvebook"),
                sheet: Some(String::from("t-01")),
                format: Some(String::from("markdown")),
                scope: Some(String::from("full")),
                figure: Some(String::from("g-01")),
                include_audit: Some(true),
                out: Some(String::from("report.md")),
                workdir: Some(PathBuf::from("/data")),
                json: true,
            }
        );
    }

    #[test]
    fn parse_report_args_rejects_conflicts_and_unknown_flags() {
        assert!(parse_report_args(&vec_args(&[])).is_err());
        assert!(parse_report_args(&vec_args(&["study.curvebook", "--bogus"])).is_err());
        assert!(parse_report_args(&vec_args(&["study.curvebook", "--include-audit", "--no-include-audit"])).is_err());
        assert!(parse_report_args(&vec_args(&["study.curvebook", "--sheet", "a", "--sheet", "b"])).is_err());
    }
}
