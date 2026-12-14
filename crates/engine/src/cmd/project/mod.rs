//! Project lifecycle, file I/O, template, inspection, recalculation, and checkpoint commands.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use curvebook_doc::{ProjectDocument, SheetId};
use serde_json::Value;

use crate::cmd::CommandSpec;
use crate::{EngineError, ExternalPathPolicy, dag};

mod checkpoint;
mod export;
mod io;
#[cfg(test)]
mod tests;

pub use checkpoint::{CheckpointRefParams, CreateCheckpointParams, ListCheckpointsParams};
pub(crate) use checkpoint::{
    exec_project_create_checkpoint, exec_project_delete_checkpoint, exec_project_list_checkpoints, exec_project_restore_checkpoint,
};
pub use export::{ExportPrismParams, ExportPzfxParams};
pub(crate) use export::{exec_project_export_prism, exec_project_export_pzfx};
pub use io::{
    InspectProjectParams, InstantiateTemplateParams, MergeProjectParams, NewProjectParams, OpenProjectParams, RecalculateParams, SaveProjectParams,
    SaveTemplateParams,
};
pub(super) use io::{
    collect_all_sheet_ids, extract_source_label, merge_imported_document, merge_imported_document_with_remap, next_collision_free_sheet_id,
    resolve_optional_merged_at, stamp_document_origin,
};
pub(crate) use io::{
    exec_file_new, exec_project_inspect, exec_project_instantiate_template, exec_project_merge, exec_project_new, exec_project_open,
    exec_project_recalculate, exec_project_save, exec_project_save_template,
};

/// Summary returned by project link/recalculation helpers.
#[must_use = "recalculation summaries carry failed-sheet and link-warning payloads that must be returned in the command outcome"]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RecalcSummary {
    pub recalculated_sheets: usize,
    pub refreshed_links: usize,
    pub failed_result_sheets: Vec<dag::FailedResultSheet>,
}

impl RecalcSummary {
    pub fn failed_json(&self) -> Vec<Value> {
        self.failed_result_sheets.iter().map(dag::FailedResultSheet::to_json).collect()
    }

    pub fn failure_note(&self) -> Option<String> {
        if self.failed_result_sheets.is_empty() {
            return None;
        }
        let ids: Vec<&str> = self.failed_result_sheets.iter().map(|f| f.sheet_id.as_str()).collect();
        Some(format!(" with {} failed result sheet(s): {}", self.failed_result_sheets.len(), ids.join(", ")))
    }
}

/// Refresh internal/external linked regions and run full DAG recalculation under an explicit policy
/// and per-session authorized external-link path set, returning both the [`RecalcSummary`] and any
/// structured link refresh warnings.
pub(super) fn recalculate_with_links_under_policy_and_warnings(
    doc: &mut ProjectDocument,
    include_external_links: bool,
    policy: &ExternalPathPolicy,
    authorized_paths: &BTreeSet<PathBuf>,
    cancelled: Option<&AtomicBool>,
) -> Result<(RecalcSummary, Vec<String>), EngineError> {
    let external_links = include_external_links.then_some(dag::ExternalLinkRefreshContext { policy, authorized_paths });
    let (report, refreshed_links) = dag::recalculate_project_with_links_report(doc, external_links, cancelled, true)?;
    let link_warnings = report.warning_messages();
    let failed_result_sheets = dag::collect_failed_result_sheets_for_ids(doc, &report.failed_result_sheets);
    Ok((RecalcSummary { recalculated_sheets: report.total_updated(), refreshed_links, failed_result_sheets }, link_warnings))
}

/// Incrementally recalculate the dirty transitive closure of `dirty_seeds` (plus any pending
/// `ResultStatus::Dirty` sheets) and refresh internal links without recomputing unrelated branches,
/// returning both the [`RecalcSummary`] and any structured link refresh warnings.
///
/// External links are refreshed only when an explicit [`dag::ExternalLinkRefreshContext`] is provided (`AUD-02-18`).
pub(super) fn recalculate_dirty_with_links_and_warnings(
    doc: &mut ProjectDocument,
    dirty_seeds: &[SheetId],
    external_links: Option<dag::ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
) -> Result<(RecalcSummary, Vec<String>), EngineError> {
    let (report, refreshed_links) = dag::recalculate_dirty_with_links_report(doc, dirty_seeds, external_links, cancelled, true)?;
    let link_warnings = report.warning_messages();
    let failed_result_sheets = dag::collect_failed_result_sheets_for_ids(doc, &report.failed_result_sheets);
    Ok((RecalcSummary { recalculated_sheets: report.total_updated(), refreshed_links, failed_result_sheets }, link_warnings))
}

/// Incrementally recalculate the dirty transitive closure of `dirty_seeds` (plus any pending
/// `ResultStatus::Dirty` sheets) and refresh internal links without recomputing unrelated branches.
///
/// External links are refreshed only when an explicit [`dag::ExternalLinkRefreshContext`] is provided (`AUD-02-18`).
pub(super) fn recalculate_dirty_with_links(
    doc: &mut ProjectDocument,
    dirty_seeds: &[SheetId],
    external_links: Option<dag::ExternalLinkRefreshContext<'_>>,
    cancelled: Option<&AtomicBool>,
) -> Result<RecalcSummary, EngineError> {
    let (summary, _) = recalculate_dirty_with_links_and_warnings(doc, dirty_seeds, external_links, cancelled)?;
    Ok(summary)
}

/// Registered command specifications for the `project` group.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::PROJECT_SPECS
}
