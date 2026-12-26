//! Plain-text and Markdown renderers for [`ProjectAuditReport`].

use std::fmt::Write as _;

use super::ProjectAuditReport;

/// Render a [`ProjectAuditReport`] as plain human-readable text.
#[must_use]
pub fn render_audit_report_text(report: &ProjectAuditReport, file_label: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(file) = file_label {
        let _ = writeln!(out, "File: {file}");
    }
    let _ = writeln!(out, "Project: {} (schema v{})", report.project_title, report.schema_version);
    let _ = writeln!(
        out,
        "Coverage: {} up-to-date computed result sheet(s) audited, {} partial-coverage sheet(s)",
        report.audited_result_sheets,
        report.partial_sheets.len()
    );
    let _ = writeln!(out, "Findings: {} warning(s), {} info", report.warning_count, report.info_count);
    let _ = writeln!(out, "Rules checked ({}): {}", report.rules_checked.len(), report.rules_checked.join(", "));
    let _ = writeln!(out, "Summary: {}", report.summary);

    if !report.partial_sheets.is_empty() {
        let _ = writeln!(out, "\nPartial-coverage sheets:");
        for sheet in &report.partial_sheets {
            let fmt_tag = sheet.source_format.as_deref().map_or_else(String::new, |f| format!(" [{f}]"));
            let _ = writeln!(out, "  - [{}] {} (`{}`){}: {}", sheet.status, sheet.sheet_title, sheet.sheet_id, fmt_tag, sheet.reason);
        }
    }

    if !report.findings.is_empty() {
        let _ = writeln!(out, "\nFindings:");
        for finding in &report.findings {
            let _ = writeln!(
                out,
                "  - [{}] {} ({} `{}`): {} [evidence: {}]",
                finding.severity.as_str(),
                finding.rule_id,
                finding.sheet_title,
                finding.sheet_id,
                finding.summary,
                finding.evidence
            );
        }
    }
    out
}

/// Render a [`ProjectAuditReport`] as structured GitHub-flavored Markdown.
#[must_use]
pub fn render_audit_report_markdown(report: &ProjectAuditReport, file_label: Option<&str>) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# CurveBook Pre-Flight Audit Report\n");
    if let Some(file) = file_label {
        let _ = writeln!(out, "- **File:** `{}`", escape_md_inline(file));
    }
    let _ = writeln!(out, "- **Project:** {} (schema v{})", escape_md_inline(&report.project_title), report.schema_version);
    let _ = writeln!(
        out,
        "- **Coverage:** {} up-to-date computed result sheet(s) audited, {} partial-coverage sheet(s)",
        report.audited_result_sheets,
        report.partial_sheets.len()
    );
    let _ = writeln!(out, "- **Findings:** {} warning(s), {} info", report.warning_count, report.info_count);
    let _ = writeln!(out, "- **Rules checked ({}):** `{}`\n", report.rules_checked.len(), report.rules_checked.join("`, `"));
    let _ = writeln!(out, "{}\n", report.summary);

    if !report.partial_sheets.is_empty() {
        let _ = writeln!(out, "## Partial Coverage (Uncomputed, Stale, Failed, or Imported Sheets)\n");
        let _ = writeln!(out, "| Sheet | Status | Format | Reason |");
        let _ = writeln!(out, "| :--- | :--- | :--- | :--- |");
        for sheet in &report.partial_sheets {
            let fmt = sheet.source_format.as_deref().unwrap_or("—");
            let _ = writeln!(
                out,
                "| {} (`{}`) | `{}` | `{}` | {} |",
                escape_md_cell(&sheet.sheet_title),
                escape_md_cell(&sheet.sheet_id),
                escape_md_cell(&sheet.status),
                escape_md_cell(fmt),
                escape_md_cell(&sheet.reason)
            );
        }
        let _ = writeln!(out);
    }

    if !report.findings.is_empty() {
        let _ = writeln!(out, "## Findings\n");
        let _ = writeln!(out, "| Rule | Severity | Sheet | Summary | Evidence |");
        let _ = writeln!(out, "| :--- | :--- | :--- | :--- | :--- |");
        for finding in &report.findings {
            let _ = writeln!(
                out,
                "| `{}` | `{}` | {} (`{}`) | {} | {} |",
                escape_md_cell(&finding.rule_id),
                finding.severity.as_str(),
                escape_md_cell(&finding.sheet_title),
                escape_md_cell(&finding.sheet_id),
                escape_md_cell(&finding.summary),
                escape_md_cell(&finding.evidence)
            );
        }
    }
    out
}

fn escape_md_inline(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

fn escape_md_cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}
