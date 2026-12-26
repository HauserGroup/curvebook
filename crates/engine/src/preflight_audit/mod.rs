//! Pure-Rust pre-flight project audit engine (`project.audit`).
//!
//! Inspects a [`ProjectDocument`] without host I/O or statistical recomputation, reusing
//! stored [`curvebook_doc::ResultSheet`] diagnostic checklists, provenance metadata,
//! analysis specifications, DAG transform ancestry, and [`curvebook_doc::DataSheet`]
//! exclusion records to surface structured pre-flight findings (`AUDIT-01`..`AUDIT-15`).
//!
//! All finding summaries state plain factual consequences (`docs/statistical-philosophy.md`
//! `SP3.3`, `SP10.3`) without prescribing replacement tests or claiming that zero findings
//! establishes statistical validity.

mod format;
mod rules;

pub use format::{render_audit_report_markdown, render_audit_report_text};

use curvebook_doc::{ProjectDocument, ResultProvenance, ResultSheet};
use serde::{Deserialize, Serialize};

/// Stable ordered list of pre-flight audit rule identifiers evaluated by [`audit_project`].
pub const ALL_AUDIT_RULES: &[&str] = &[
    "AUDIT-01", "AUDIT-02", "AUDIT-03", "AUDIT-04", "AUDIT-05", "AUDIT-06", "AUDIT-07", "AUDIT-09", "AUDIT-10", "AUDIT-11", "AUDIT-12", "AUDIT-13",
    "AUDIT-14", "AUDIT-15",
];

/// Severity level of a pre-flight [`AuditFinding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditSeverity {
    /// Material methodological or data-hygiene risk warranting review before reporting.
    Warn,
    /// Informational disclosure of a consequential modeling or reporting choice.
    Info,
}

impl AuditSeverity {
    /// Canonical lowercase wire label (`"warn"` or `"info"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::Info => "info",
        }
    }
}

/// One structured pre-flight finding emitted by [`audit_project`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditFinding {
    /// Stable rule identifier (`AUDIT-01`..`AUDIT-15`).
    pub rule_id: String,
    /// Severity level (`warn` or `info`).
    pub severity: AuditSeverity,
    /// Identifier of the sheet where this finding applies.
    pub sheet_id: String,
    /// User-facing title of the sheet where this finding applies.
    pub sheet_title: String,
    /// Plain factual consequence statement (`SP3.3`; never lecturing or prescriptive).
    pub summary: String,
    /// Quantitative metric or concrete structural evidence supporting the finding.
    pub evidence: String,
}

/// Imported result snapshot that was not live-recomputed in CurveBook and therefore cannot be
/// audited as clean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialAuditSheet {
    /// Sheet identifier of the imported result snapshot.
    pub sheet_id: String,
    /// Display title of the imported result snapshot.
    pub sheet_title: String,
    /// Always `"partial"` to signal incomplete audit coverage for uncomputed imported snapshots.
    pub status: String,
    /// Lowercase source format label when recorded on [`ResultProvenance::Imported`] (e.g. `"pzfx"` or `"external_archive"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_format: Option<String>,
    /// Plain-language explanation of why audit coverage is partial for this sheet.
    pub reason: String,
}

/// Complete structured output produced by [`audit_project`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAuditReport {
    /// Project document title.
    pub project_title: String,
    /// Document schema version.
    pub schema_version: u32,
    /// Number of natively computed (non-imported) result sheets inspected.
    pub audited_result_sheets: usize,
    /// Imported result snapshots (`.pzfx`/`.prism`) not live-recomputed in CurveBook, recorded
    /// with `"status": "partial"` and never counted as clean.
    pub partial_sheets: Vec<PartialAuditSheet>,
    /// Ordered pre-flight findings detected across data tables, result sheets, and the document DAG.
    pub findings: Vec<AuditFinding>,
    /// Count of findings with [`AuditSeverity::Warn`].
    pub warning_count: usize,
    /// Count of findings with [`AuditSeverity::Info`].
    pub info_count: usize,
    /// Stable list of rule identifiers evaluated during this audit pass.
    pub rules_checked: Vec<String>,
    /// Plain-language summary of coverage and findings (never claiming an analysis is valid or error-free).
    pub summary: String,
}

/// Audit a [`ProjectDocument`] read-only and return a structured [`ProjectAuditReport`].
///
/// Reuses diagnostic checklists stored on each [`ResultSheet`], upstream DAG transform ancestry,
/// analysis specs, and [`curvebook_doc::DataSheet`] exclusion records without duplicating
/// statistical calculations or performing host I/O.
#[must_use]
pub fn audit_project(doc: &ProjectDocument) -> ProjectAuditReport {
    let mut findings = Vec::new();
    let mut partial_sheets = Vec::new();
    let mut audited_result_sheets = 0_usize;

    // 1. Data-sheet exclusion documentation checks (`AUDIT-11`).
    for ds in &doc.data_sheets {
        rules::check_undocumented_exclusions(ds, &mut findings);
    }

    // 2. Per-result-sheet checks and imported-snapshot accounting.
    for res in &doc.result_sheets {
        if res.is_imported() {
            partial_sheets.push(build_partial_sheet(res));
            continue;
        }
        audited_result_sheets = audited_result_sheets.saturating_add(1);
        rules::audit_computed_result_sheet(doc, res, &mut findings);
    }

    // 3. Document-level cross-sheet check (`AUDIT-04`): separate two-group t-tests or 2-group KM
    //    survival analyses across distinct pairs on the same >= 3-group / >= 3-cohort sheet.
    rules::check_document_repeated_pairwise_tests(doc, &mut findings);

    // Deterministic ordering: by rule_id, sheet_id, summary.
    findings.sort_by(|a, b| a.rule_id.cmp(&b.rule_id).then_with(|| a.sheet_id.cmp(&b.sheet_id)).then_with(|| a.summary.cmp(&b.summary)));

    let warning_count = findings.iter().filter(|f| f.severity == AuditSeverity::Warn).count();
    let info_count = findings.iter().filter(|f| f.severity == AuditSeverity::Info).count();
    let rules_checked: Vec<String> = ALL_AUDIT_RULES.iter().map(|&id| String::from(id)).collect();
    let summary = build_report_summary(audited_result_sheets, partial_sheets.len(), warning_count, info_count, rules_checked.len());

    ProjectAuditReport {
        project_title: doc.title.clone(),
        schema_version: doc.schema_version,
        audited_result_sheets,
        partial_sheets,
        findings,
        warning_count,
        info_count,
        rules_checked,
        summary,
    }
}

fn build_partial_sheet(res: &ResultSheet) -> PartialAuditSheet {
    let (source_format, detail) = match &res.provenance {
        ResultProvenance::Imported { source_format, original_kind_label, reason } => {
            let trimmed_reason = reason.trim();
            let detail = if trimmed_reason.is_empty() {
                format!(
                    "Imported `{source_format}` snapshot ({original_kind_label}) was not live-recomputed in CurveBook; stored outputs were not audited against live diagnostic checks."
                )
            } else {
                format!(
                    "Imported `{source_format}` snapshot ({original_kind_label}) was not live-recomputed in CurveBook ({trimmed_reason}); stored outputs were not audited against live diagnostic checks."
                )
            };
            (Some(source_format.clone()), detail)
        }
        ResultProvenance::Computed => (
            None,
            String::from(
                "Result sheet is marked as an imported snapshot and was not live-recomputed in CurveBook; stored outputs were not audited against live diagnostic checks.",
            ),
        ),
    };
    PartialAuditSheet {
        sheet_id: res.id.as_str().to_owned(),
        sheet_title: res.title().to_owned(),
        status: String::from("partial"),
        source_format,
        reason: detail,
    }
}

fn build_report_summary(audited_result_sheets: usize, partial_count: usize, warning_count: usize, info_count: usize, rule_count: usize) -> String {
    let total_findings = warning_count.saturating_add(info_count);
    let partial_clause = if partial_count == 0 {
        String::new()
    } else {
        format!(" {partial_count} imported snapshot sheet(s) had partial coverage only and were not verified.")
    };
    if total_findings == 0 {
        format!(
            "Checked {rule_count} pre-flight audit rules across {audited_result_sheets} computed result sheet(s) with 0 findings.{partial_clause} Zero findings means none of the checked automated patterns fired; it does not establish that an analysis or study design is free of methodological error."
        )
    } else {
        format!(
            "Checked {rule_count} pre-flight audit rules across {audited_result_sheets} computed result sheet(s): {warning_count} warning(s) and {info_count} informational note(s).{partial_clause}"
        )
    }
}
