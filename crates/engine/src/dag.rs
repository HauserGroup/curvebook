//! Reactive `Data -> Analysis -> Graph -> Layout` topological DAG and deterministic recalculation.

mod error_context;
mod fingerprint;
mod links;
mod normalisation;
mod recalc;
#[cfg(test)]
mod tests;
mod topo;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{DataSheet, ErrorCode, ProjectDocument, ResultStatus, SheetId, TableArchetype};

pub(crate) use fingerprint::RecalcFingerprintCache;

pub(crate) use links::{
    ResolvedInternalLinkSource, clear_linked_region_cells_for_relink, find_link_expansion_conflict_for_relink, find_linked_mv_header_conflict,
    preserve_unwritten_legacy_cells_for_relink, resolve_internal_link_source,
};
pub(crate) use normalisation::{find_upstream_any_normalisation, find_upstream_control_normalisation};
pub use recalc::resolve_origin_info_sheet_id;
use recalc::{RecalcSeedHints, recalculate_project_scoped, recalculate_project_scoped_with_hints};
pub(crate) use recalc::{
    affected_result_sheet_indices, check_upstream_result_status, clear_failed_result_sheet, recompute_result_sheet_by_id, resolve_source_table,
    validate_info_constant_hooks,
};
pub use topo::topological_order;
pub(crate) use topo::{validate_graph_spec_acyclic, validate_inline_hook_refs, validate_layout_spec_acyclic};

use crate::{EngineError, ExternalPathPolicy};

/// Kind of non-fatal link refresh diagnostic recorded during a DAG recalculation pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRefreshWarningKind {
    /// Expanding a linked region would overwrite populated non-owned cells or another linked region.
    ExpansionConflict,
    /// Upstream [`curvebook_doc::ResultSheet`] is currently unavailable (`Failed` or `Dirty`), so linked cells were cleared.
    UpstreamResultUnavailable,
    /// External source file is missing; prior cached cells were preserved so independent branches can continue.
    ExternalSourceUnavailable,
    /// External source file has not been explicitly authorized in the current session;
    /// prior cached cells were preserved so persisted links stay inert until approved.
    ExternalSourceUnauthorized,
    /// External `.xlsx` target contains formula cells without cached values; prior cached cells were retained.
    UncachedExcelFormulas,
    /// External `.xlsx` target (worksheet, table, or defined name) could not be found in the workbook;
    /// prior cached cells were retained.
    TargetNotFound,
    /// External source file exists but could not be read or parsed; prior cached cells were retained.
    ExternalSourceUnreadable,
    /// The refreshed source has content worth checking (Excel error cells, dates, or no rows left).
    SourceContent,
    /// Upstream linked sheet retained stale/conflicted/unavailable cached cells, so this dependent link retained prior values.
    UpstreamLinkStale,
    /// Migrated pre-v10 linked region had no recorded footprint; non-empty cells outside the refreshed link were preserved.
    LegacyFootprintPreserved,
}

/// Per-region dimension delta recorded when a linked region refreshes cleanly.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LinkRefreshDelta {
    /// Data sheet owning the linked region.
    pub target_sheet_id: SheetId,
    /// Identifier of the refreshed linked region.
    pub region_id: String,
    /// Row span occupied before refresh (`0` if previously empty).
    pub rows_before: usize,
    /// Row span occupied after refresh.
    pub rows_after: usize,
    /// Column span occupied before refresh (`0` if previously empty).
    pub cols_before: usize,
    /// Column span occupied after refresh.
    pub cols_after: usize,
    /// Optional resolved worksheet/A1 range (populated for external `.xlsx` links).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_range: Option<String>,
}

/// Non-fatal diagnostic recorded when a [`curvebook_doc::LinkedDataRegion`] could not refresh cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRefreshWarning {
    /// Data sheet owning the linked region.
    pub target_sheet_id: SheetId,
    /// Identifier of the affected linked region.
    pub region_id: String,
    /// Classification of the link refresh issue.
    pub kind: LinkRefreshWarningKind,
    /// Human-readable diagnostic message suitable for `CommandOutcome.warnings`.
    pub message: String,
}

/// Summary of a deterministic topological recalculation pass across a [`ProjectDocument`].
#[must_use = "recalculation reports carry failed-sheet and link-refresh diagnostics that must be surfaced or explicitly inspected"]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecalcReport {
    /// Complete topological sheet evaluation order computed before mutating the document.
    pub evaluated_order: Vec<SheetId>,
    /// Data sheets that were unfrozen and had linked regions or calculated variables evaluated.
    pub updated_data_sheets: Vec<SheetId>,
    /// Result sheets successfully recomputed.
    pub updated_result_sheets: Vec<SheetId>,
    /// Frozen data sheets whose own links and calculated formulas were left unmutated.
    pub skipped_frozen_sheets: Vec<SheetId>,
    /// Result sheets whose recalculation produced [`ResultStatus::Failed`].
    pub failed_result_sheets: Vec<SheetId>,
    /// Downstream graph sheets whose styling, GDOs, axis breaks, brackets, and annotations were preserved.
    pub preserved_graph_sheets: Vec<SheetId>,
    /// Non-fatal warnings for linked regions blocked by expansion conflicts or unavailable upstream results.
    pub link_warnings: Vec<LinkRefreshWarning>,
    /// Per-region refresh dimension deltas for refreshed linked regions.
    pub link_deltas: Vec<LinkRefreshDelta>,
}

impl RecalcReport {
    /// Total count of data and result sheets successfully recomputed during the pass.
    #[must_use]
    pub fn total_updated(&self) -> usize {
        self.updated_data_sheets.len() + self.updated_result_sheets.len()
    }

    /// Human-readable warning messages for link refresh conflicts and unavailable upstream links.
    #[must_use]
    pub fn warning_messages(&self) -> Vec<String> {
        self.link_warnings.iter().map(|w| w.message.clone()).collect()
    }
}

/// Summary of a [`curvebook_doc::ResultSheet`] whose evaluation ended in [`ResultStatus::Failed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedResultSheet {
    /// Failed result sheet identifier.
    pub sheet_id: SheetId,
    /// User-visible title of the failed result sheet.
    pub title: String,
    /// Structured engine error code recorded on the sheet.
    pub code: ErrorCode,
    /// Diagnostic failure reason recorded on the sheet.
    pub message: String,
}

impl FailedResultSheet {
    /// Format a compact JSON object describing this failed result sheet (`sheet_id`, `title`, `code`, `message`).
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "sheet_id": self.sheet_id.as_str(),
            "title": self.title,
            "code": self.code.as_str(),
            "message": self.message,
        })
    }
}

/// Collect structured diagnostics for every [`curvebook_doc::ResultSheet`] currently in [`ResultStatus::Failed`].
#[must_use]
pub fn collect_failed_result_sheets(doc: &ProjectDocument) -> Vec<FailedResultSheet> {
    doc.result_sheets
        .iter()
        .filter_map(|rs| match &rs.status {
            ResultStatus::Failed { code, message } => {
                Some(FailedResultSheet { sheet_id: rs.id.clone(), title: rs.title().to_owned(), code: *code, message: message.clone() })
            }
            _ => None,
        })
        .collect()
}

pub(crate) fn collect_failed_result_sheets_for_ids(doc: &ProjectDocument, ids: &[SheetId]) -> Vec<FailedResultSheet> {
    ids.iter()
        .filter_map(|id| {
            let rs = doc.result_sheet(id)?;
            match &rs.status {
                ResultStatus::Failed { code, message } => {
                    Some(FailedResultSheet { sheet_id: rs.id.clone(), title: rs.title().to_owned(), code: *code, message: message.clone() })
                }
                _ => None,
            }
        })
        .collect()
}

/// Break any circular `HookSource` loops in `doc` while preserving valid acyclic hooks.
pub fn sanitize_circular_hooks(doc: &mut ProjectDocument) -> Vec<String> {
    curvebook_format::sanitize_circular_hooks(doc)
}

/// Sanitize circular `HookSource` loops on a staged copy of `doc` and recalculate the reactive DAG atomically,
/// returning the full [`RecalcReport`] (including any failed result sheet IDs).
///
/// # Errors
/// Returns [`EngineError`] if a structural data-link, self-reference, or formula cycle remains after sanitization.
pub fn recalculate_project_sanitized_with_report(doc: &mut ProjectDocument) -> Result<(RecalcReport, Vec<String>), EngineError> {
    recalculate_project_sanitized_with_report_cancellable(doc, None)
}

/// [`recalculate_project_sanitized_with_report`] with cooperative cancellation polling: when `cancelled` is
/// set the pass stops with [`ErrorCode::Cancelled`] and `doc` is left untouched (`CB-1117`).
///
/// # Errors
/// Returns [`EngineError`] on cancellation or if a structural cycle remains after hook sanitization.
pub fn recalculate_project_sanitized_with_report_cancellable(
    doc: &mut ProjectDocument,
    cancelled: Option<&AtomicBool>,
) -> Result<(RecalcReport, Vec<String>), EngineError> {
    let saved_checkpoints = std::mem::take(&mut doc.checkpoints);
    let saved_assets = std::mem::take(&mut doc.image_assets);
    let mut working = doc.clone();
    doc.checkpoints = saved_checkpoints;
    doc.image_assets = saved_assets;
    let diagnostics = curvebook_format::sanitize_circular_hooks(&mut working);
    let (report, _) = recalculate_project_scoped(&mut working, None, None, cancelled, true)?;
    working.checkpoints = std::mem::take(&mut doc.checkpoints);
    working.image_assets = std::mem::take(&mut doc.image_assets);
    *doc = working;
    Ok((report, diagnostics))
}

pub(crate) fn recalculate_project_sanitized_with_report_cached(
    doc: &mut ProjectDocument,
    cancelled: Option<&AtomicBool>,
    fingerprint_cache: &mut RecalcFingerprintCache,
) -> Result<(RecalcReport, Vec<String>), EngineError> {
    let saved_checkpoints = std::mem::take(&mut doc.checkpoints);
    let saved_assets = std::mem::take(&mut doc.image_assets);
    let mut working = doc.clone();
    doc.checkpoints = saved_checkpoints;
    doc.image_assets = saved_assets;
    let diagnostics = curvebook_format::sanitize_circular_hooks(&mut working);
    let mut staged_cache = fingerprint_cache.clone();
    let (report, _) = recalculate_project_scoped_with_hints(
        &mut working,
        None,
        None,
        cancelled,
        true,
        RecalcSeedHints { fingerprint_cache: Some(&mut staged_cache), ..RecalcSeedHints::default() },
    )?;
    working.checkpoints = std::mem::take(&mut doc.checkpoints);
    working.image_assets = std::mem::take(&mut doc.image_assets);
    *doc = working;
    *fingerprint_cache = staged_cache;
    Ok((report, diagnostics))
}

/// Sanitize circular `HookSource` loops on a staged copy of `doc` and recalculate the reactive DAG atomically.
///
/// If a structural data-link, self-reference, or formula cycle remains after hook sanitization,
/// `doc` is rolled back untouched and an [`EngineError`] is returned.
pub fn recalculate_project_sanitized(doc: &mut ProjectDocument) -> Result<(usize, Vec<String>), EngineError> {
    let (report, diagnostics) = recalculate_project_sanitized_with_report(doc)?;
    Ok((report.total_updated(), diagnostics))
}

/// Recalculate linked data regions, calculated variables, and analytical result sheets in topological order.
///
/// Direct Rust callers modifying `ProjectDocument` structs outside `Session` commands use this
/// full pass; incremental dirty-node recalculation is exposed via [`recalculate_dirty_with_report`].
/// Freezing, cycle detection, and atomic rollback guarantee `doc` is not corrupted if an error occurs.
///
/// # Errors
/// Returns [`EngineError`] if any cyclic dependency or fatal formula cycle is detected.
/// Individual analysis errors are recorded on the corresponding [`curvebook_doc::ResultSheet`] with [`ResultStatus::Failed`].
pub fn recalculate_project(doc: &mut ProjectDocument) -> Result<usize, EngineError> {
    let report = recalculate_project_with_report(doc)?;
    Ok(report.total_updated())
}

fn check_recalc_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), EngineError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(EngineError::with_code(ErrorCode::Cancelled, "project recalculation cancelled").with_retryable(true));
    }
    Ok(())
}

/// Recalculate the full project DAG and return a detailed [`RecalcReport`].
///
/// # Errors
/// Returns [`EngineError`] on cyclic sheet/link/formula dependencies; `doc` remains unmodified on error.
pub fn recalculate_project_with_report(doc: &mut ProjectDocument) -> Result<RecalcReport, EngineError> {
    let (report, _) = recalculate_project_with_links_report(doc, None, None, false)?;
    Ok(report)
}

/// Recalculate the full project DAG with cooperative cancellation polling (`AUD-13-22`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::Cancelled`] when `cancelled` is set, or on cyclic
/// sheet/link/formula dependencies; `doc` remains unmodified on error.
pub fn recalculate_project_with_report_cancellable(doc: &mut ProjectDocument, cancelled: Option<&AtomicBool>) -> Result<RecalcReport, EngineError> {
    let (report, _) = recalculate_project_with_links_report(doc, None, cancelled, false)?;
    Ok(report)
}

/// Incrementally recalculate the dirty transitive closure seeded by `dirty_seeds` (plus any
/// [`ResultStatus::Dirty`] sheets) in deterministic topological order.
///
/// Unrelated branches of the DAG are skipped so edits do not recompute unaffected analyses.
///
/// # Errors
/// Returns [`EngineError`] on cyclic dependencies or failing linked/calculated updates; `doc` remains
/// unmodified on error.
pub fn recalculate_dirty_with_report(doc: &mut ProjectDocument, dirty_seeds: &[SheetId]) -> Result<RecalcReport, EngineError> {
    let (report, _) = recalculate_dirty_with_links_report(doc, dirty_seeds, None, None, false)?;
    Ok(report)
}

/// Incrementally recalculate the dirty transitive closure of `dirty_seeds` with cooperative
/// cancellation polling (`AUD-13-22`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::Cancelled`] when `cancelled` is set, or on cyclic
/// dependencies / failing linked or calculated updates; `doc` remains unmodified on error.
pub fn recalculate_dirty_with_report_cancellable(
    doc: &mut ProjectDocument,
    dirty_seeds: &[SheetId],
    cancelled: Option<&AtomicBool>,
) -> Result<RecalcReport, EngineError> {
    let (report, _) = recalculate_dirty_with_links_report(doc, dirty_seeds, None, cancelled, false)?;
    Ok(report)
}

/// Active [`ExternalPathPolicy`], per-session canonical path grants, and optional project directory
/// governing external delimited-file and `.xlsx` link refreshes during DAG recalculation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExternalLinkRefreshContext<'a> {
    pub policy: &'a ExternalPathPolicy,
    pub authorized_paths: &'a BTreeSet<PathBuf>,
    pub project_dir: Option<&'a Path>,
}

/// Recalculate the full project DAG, optionally refreshing authorized external delimited file links
/// under `external_links`, and return the [`RecalcReport`] alongside the number of linked regions refreshed.
///
/// # Errors
/// Returns [`EngineError`] on cyclic dependencies, cancellation, policy-blocked external links,
/// or failing linked refreshes / calculated variables; `doc` remains unmodified on error.
pub(crate) fn recalculate_project_with_links_report(
    doc: &mut ProjectDocument,
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
    caller_handles_rollback: bool,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped(doc, external_links, None, cancelled, caller_handles_rollback)
}

pub(crate) fn recalculate_project_with_links_report_cached(
    doc: &mut ProjectDocument,
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
    caller_handles_rollback: bool,
    fingerprint_cache: &mut RecalcFingerprintCache,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped_with_hints(
        doc,
        external_links,
        None,
        cancelled,
        caller_handles_rollback,
        RecalcSeedHints { fingerprint_cache: Some(fingerprint_cache), ..RecalcSeedHints::default() },
    )
}

/// Incrementally recalculate the dirty transitive closure of `dirty_seeds` (plus any [`ResultStatus::Dirty`]
/// sheets and external-link sheets when `external_links` is `Some`), optionally refreshing authorized
/// external delimited file links under `external_links`.
///
/// # Errors
/// Returns [`EngineError`] on cyclic dependencies, cancellation, policy-blocked external links,
/// or failing linked refreshes / calculated variables; `doc` remains unmodified on error.
pub(crate) fn recalculate_dirty_with_links_report(
    doc: &mut ProjectDocument,
    dirty_seeds: &[SheetId],
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
    caller_handles_rollback: bool,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped(doc, external_links, Some(dirty_seeds), cancelled, caller_handles_rollback)
}

pub(crate) fn recalculate_dirty_with_links_report_cached(
    doc: &mut ProjectDocument,
    dirty_seeds: &[SheetId],
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
    caller_handles_rollback: bool,
    fingerprint_cache: &mut RecalcFingerprintCache,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped_with_hints(
        doc,
        external_links,
        Some(dirty_seeds),
        cancelled,
        caller_handles_rollback,
        RecalcSeedHints { fingerprint_cache: Some(fingerprint_cache), ..RecalcSeedHints::default() },
    )
}

pub(crate) fn recalculate_dirty_with_links_report_evaluated_seed_cached(
    doc: &mut ProjectDocument,
    dirty_seeds: &[SheetId],
    already_evaluated_formula_seed: &SheetId,
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
    caller_handles_rollback: bool,
    fingerprint_cache: &mut RecalcFingerprintCache,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped_with_hints(
        doc,
        external_links,
        Some(dirty_seeds),
        cancelled,
        caller_handles_rollback,
        RecalcSeedHints {
            already_evaluated_formula_seed: Some(already_evaluated_formula_seed),
            force_refresh_links_seed: None,
            fingerprint_cache: Some(fingerprint_cache),
        },
    )
}

pub(crate) fn recalculate_dirty_with_links_report_force_seed_links(
    doc: &mut ProjectDocument,
    dirty_seeds: &[SheetId],
    force_refresh_links_seed: &SheetId,
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
    caller_handles_rollback: bool,
    fingerprint_cache: &mut RecalcFingerprintCache,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped_with_hints(
        doc,
        external_links,
        Some(dirty_seeds),
        cancelled,
        caller_handles_rollback,
        RecalcSeedHints {
            already_evaluated_formula_seed: None,
            force_refresh_links_seed: Some(force_refresh_links_seed),
            fingerprint_cache: Some(fingerprint_cache),
        },
    )
}

pub(crate) fn data_sheet_has_calculated_variables(ds: &DataSheet) -> bool {
    matches!(
        &ds.archetype,
        TableArchetype::MultipleVariables(mv) if mv.variables.iter().any(|v| matches!(v.source, curvebook_doc::VariableSource::Calculated { .. }))
    )
}
