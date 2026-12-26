//! `curvebook-cli audit <file> [--format text|json|markdown] [--workdir <dir>]` pre-flight audit.

use std::path::PathBuf;

use curvebook_engine::ExternalPathPolicy;
use curvebook_engine::preflight_audit::{ProjectAuditReport, audit_project, render_audit_report_markdown, render_audit_report_text};
use serde_json::{Value, json};

use crate::FlagCursor;
use crate::cmd_convert::{LoadedProject, load_project_from_path_with_policy};
use crate::error::{CliError, print_json_pretty};
use crate::sandbox::WorkdirGuard;

const AUDIT_USAGE: &str = "usage: curvebook-cli audit <file> [--format text|json|markdown] [--workdir <dir>] [--json]";

/// Output format for `curvebook-cli audit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuditOutputFormat {
    #[default]
    Text,
    Json,
    Markdown,
}

impl AuditOutputFormat {
    /// Parse a `--format` value (`text`, `json`, or `markdown` / `md`).
    pub fn parse(raw: &str) -> Result<Self, CliError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "text" | "txt" | "plain" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            "markdown" | "md" => Ok(Self::Markdown),
            other => Err(CliError::Usage(format!("unsupported audit --format `{other}` (expected `text`, `json`, or `markdown`)"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AuditArgs {
    file: String,
    format: AuditOutputFormat,
    workdir: Option<PathBuf>,
}

/// Execute `curvebook-cli audit <file> [--format text|json|markdown] [--workdir <dir>] [--json]`.
pub fn run_audit(args: &[String]) -> Result<(), CliError> {
    let parsed = parse_audit_args(args)?;
    let policy = match &parsed.workdir {
        Some(dir) => ExternalPathPolicy::from_guard(WorkdirGuard::new(dir)?.inner().clone()),
        None => ExternalPathPolicy::Unconstrained,
    };

    let (loaded, _bytes) = load_project_from_path_with_policy(&policy, &parsed.file, false, None)?;
    let report = audit_project(&loaded.doc);
    let rendered = format_audit_output(&parsed.file, &loaded, &report, parsed.format)?;
    match parsed.format {
        AuditOutputFormat::Json => {
            let payload = build_audit_json(&parsed.file, &loaded, &report)?;
            print_json_pretty(&payload)?;
        }
        AuditOutputFormat::Text | AuditOutputFormat::Markdown => {
            print!("{rendered}");
        }
    }
    Ok(())
}

/// Build the structured JSON envelope emitted by `curvebook-cli audit --format json`.
pub fn build_audit_json(file_label: &str, loaded: &LoadedProject, report: &ProjectAuditReport) -> Result<Value, CliError> {
    let mut payload = serde_json::to_value(report).map_err(|err| CliError::Runtime(format!("failed to serialize audit report: {err}")))?;
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(String::from("file"), json!(file_label));
        obj.insert(String::from("format"), json!(loaded.format_tag));
        obj.insert(String::from("load_warnings"), json!(loaded.warnings));
    }
    Ok(payload)
}

/// Format an audit report in the requested output format (`text`, `json`, or `markdown`).
pub fn format_audit_output(
    file_label: &str,
    loaded: &LoadedProject,
    report: &ProjectAuditReport,
    format: AuditOutputFormat,
) -> Result<String, CliError> {
    match format {
        AuditOutputFormat::Text => Ok(render_audit_report_text(report, Some(&sanitize_terminal_text(file_label)))),
        AuditOutputFormat::Markdown => Ok(render_audit_report_markdown(report, Some(&sanitize_terminal_text(file_label)))),
        AuditOutputFormat::Json => {
            let payload = build_audit_json(file_label, loaded, report)?;
            serde_json::to_string_pretty(&payload).map_err(|err| CliError::Runtime(format!("failed to encode audit JSON: {err}")))
        }
    }
}

fn sanitize_terminal_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() {
            for esc in ch.escape_default() {
                out.push(esc);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_audit_args(args: &[String]) -> Result<AuditArgs, CliError> {
    let mut file: Option<String> = None;
    let mut format: Option<AuditOutputFormat> = None;
    let mut saw_json_flag = false;
    let mut workdir: Option<PathBuf> = None;
    let mut cursor = FlagCursor::new(args);
    let mut positional_only = false;

    while let Some(arg) = cursor.peek() {
        if !positional_only && arg == "--" {
            let _ = cursor.next_arg();
            positional_only = true;
            continue;
        }
        if !positional_only {
            if let Some(raw_fmt) = cursor.take_value("--format", "--format requires `text`, `json`, or `markdown`")? {
                let parsed_fmt = AuditOutputFormat::parse(raw_fmt)?;
                if let Some(prev) = format
                    && prev != parsed_fmt
                {
                    return Err(CliError::Usage(String::from("conflicting `--format` flags supplied")));
                }
                format = Some(parsed_fmt);
                continue;
            }
            if cursor.take_bool("--json") {
                saw_json_flag = true;
                continue;
            }
            if let Some(raw_wd) = cursor.take_value("--workdir", "--workdir requires a directory path")? {
                if raw_wd.trim().is_empty() {
                    return Err(CliError::Usage(String::from("--workdir requires a directory path")));
                }
                workdir = Some(PathBuf::from(raw_wd));
                continue;
            }
            if arg.starts_with('-') {
                return Err(CliError::Usage(format!("unknown flag `{arg}` for `audit`\n{AUDIT_USAGE}")));
            }
        }
        let Some(pos) = cursor.next_arg() else {
            break;
        };
        if file.is_some() {
            return Err(CliError::Usage(format!("unexpected extra positional argument `{pos}`\n{AUDIT_USAGE}")));
        }
        file = Some(pos.to_owned());
    }

    if saw_json_flag {
        if let Some(explicit) = format
            && explicit != AuditOutputFormat::Json
        {
            return Err(CliError::Usage(String::from("cannot combine `--json` with a non-json `--format`")));
        }
        format = Some(AuditOutputFormat::Json);
    }

    let file = file.ok_or_else(|| CliError::Usage(String::from(AUDIT_USAGE)))?;
    Ok(AuditArgs { file, format: format.unwrap_or_default(), workdir })
}

#[cfg(test)]
mod tests {
    use super::{AuditArgs, AuditOutputFormat, parse_audit_args};

    fn vec_args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parse_audit_args_defaults_and_formats() {
        let def = parse_audit_args(&vec_args(&["study.curvebook"])).expect("default args");
        assert_eq!(def, AuditArgs { file: String::from("study.curvebook"), format: AuditOutputFormat::Text, workdir: None });

        let json_fmt = parse_audit_args(&vec_args(&["study.pzfx", "--format", "json"])).expect("json format");
        assert_eq!(json_fmt.format, AuditOutputFormat::Json);

        let md_fmt = parse_audit_args(&vec_args(&["--format=markdown", "study.prism"])).expect("md format");
        assert_eq!(md_fmt.format, AuditOutputFormat::Markdown);

        let json_alias = parse_audit_args(&vec_args(&["study.curvebook", "--json"])).expect("--json alias");
        assert_eq!(json_alias.format, AuditOutputFormat::Json);
    }

    #[test]
    fn parse_audit_args_rejects_bad_format_and_conflicts() {
        assert!(parse_audit_args(&vec_args(&["study.curvebook", "--format", "xml"])).is_err());
        assert!(parse_audit_args(&vec_args(&["study.curvebook", "--format", "markdown", "--json"])).is_err());
        assert!(parse_audit_args(&vec_args(&[])).is_err());
    }
}
