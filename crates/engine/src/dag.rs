//! Reactive `Data -> Analysis -> Graph -> Layout` topological DAG and deterministic recalculation.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::analysis::{AnalysisRecomputeStrategy, descriptor_for_kind};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, CellValue, CiBound, DataSetColumn, DataSheet, ErrorCode, HookSource, ImportLinkSpec,
    InternalLinkKind, LayoutItem, LinkSource, LinkedDataRegion, PlacementMode, ProjectDocument, ResultCell, ResultSheet, ResultStatus,
    SheetCellRange, SheetId, TableArchetype, VariableSource, XColumnMode, default_column_label,
};
use curvebook_fit::HookContext;
use curvebook_format::MAX_CSV_FILE_BYTES;
use curvebook_transform::{
    ImportPipelineOptions, ImportSourcePayload, TransformContext, TransformError, apply_import_link_pipeline, detect_link_cycles,
    evaluate_data_sheet_calculated_variables, execute_analysis_transform_cancellable,
};

use crate::{EngineError, ExternalPathPolicy};

/// Kind of non-fatal link refresh diagnostic recorded during a DAG recalculation pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRefreshWarningKind {
    /// Expanding a linked region would overwrite populated non-owned cells or another linked region.
    ExpansionConflict,
    /// Upstream [`ResultSheet`] is currently unavailable (`Failed` or `Dirty`), so linked cells were cleared.
    UpstreamResultUnavailable,
    /// External delimited source file is missing; prior cached cells were preserved so independent branches can continue.
    ExternalSourceUnavailable,
    /// Upstream linked sheet retained stale/conflicted/unavailable cached cells, so this dependent link retained prior values.
    UpstreamLinkStale,
    /// Migrated pre-v10 linked region had no recorded footprint; non-empty cells outside the refreshed link were preserved.
    LegacyFootprintPreserved,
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

/// Summary of a [`ResultSheet`] whose evaluation ended in [`ResultStatus::Failed`].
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

/// Collect structured diagnostics for every [`ResultSheet`] currently in [`ResultStatus::Failed`].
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
    let mut working = doc.clone();
    let diagnostics = curvebook_format::sanitize_circular_hooks(&mut working);
    let report = recalculate_project_with_report(&mut working)?;
    *doc = working;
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

fn link_source_sheet_id(source: &LinkSource) -> Option<&SheetId> {
    match source {
        LinkSource::InternalSheet { sheet_id, .. } => Some(sheet_id),
        _ => None,
    }
}

fn hook_source_sheet_id(hook: &HookSource) -> Option<&SheetId> {
    match hook {
        HookSource::InfoConstant { info_sheet_id, .. } => info_sheet_id.as_ref(),
        HookSource::ResultScalar { result_sheet_id, .. } => Some(result_sheet_id),
        HookSource::ColumnTitleValue { data_sheet_id, .. } => Some(data_sheet_id),
    }
}

fn collect_sheet_ids(doc: &ProjectDocument) -> BTreeSet<SheetId> {
    let mut nodes = BTreeSet::new();
    for s in &doc.data_sheets {
        nodes.insert(s.id.clone());
    }
    for s in &doc.info_sheets {
        nodes.insert(s.id.clone());
    }
    for s in &doc.result_sheets {
        nodes.insert(s.id.clone());
    }
    for s in &doc.graph_sheets {
        nodes.insert(s.id.clone());
    }
    for s in &doc.layout_sheets {
        nodes.insert(s.id.clone());
    }
    nodes
}

fn check_explicit_self_cycles(doc: &ProjectDocument) -> Result<(), EngineError> {
    for ds in &doc.data_sheets {
        if ds.info_sheet_id.as_ref() == Some(&ds.id) {
            return Err(EngineError::with_code(
                crate::ErrorCode::CycleDetected,
                format!("self-referential info sheet binding detected on `{}`", ds.id),
            ));
        }
        for region in &ds.linked_regions {
            if link_source_sheet_id(&region.spec.source) == Some(&ds.id) {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("self-referential link dependency detected on sheet `{}`", ds.id),
                ));
            }
        }
    }

    for res in &doc.result_sheets {
        if res.analysis.source_sheet_id.as_ref() == Some(&res.id) {
            return Err(EngineError::with_code(
                crate::ErrorCode::CycleDetected,
                format!("self-referential analysis source detected on result sheet `{}`", res.id),
            ));
        }
        for hook in res.analysis.kind.hooked_sources() {
            if hook_source_sheet_id(&hook) == Some(&res.id) {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("self-referential hook binding detected on result sheet `{}`", res.id),
                ));
            }
        }
    }

    for graph in &doc.graph_sheets {
        if graph.spec.primary_source_sheet_id == graph.id {
            return Err(EngineError::with_code(
                crate::ErrorCode::CycleDetected,
                format!("self-referential primary source detected on graph sheet `{}`", graph.id),
            ));
        }
        for series in &graph.spec.series {
            if series.source_sheet_id == graph.id {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("self-referential series source detected on graph sheet `{}`", graph.id),
                ));
            }
            if let Some(ov) = &series.regression_overlay
                && ov.result_sheet_id == graph.id
            {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("self-referential regression overlay detected on graph sheet `{}`", graph.id),
                ));
            }
        }
        for cmp in &graph.spec.comparisons {
            if cmp.result_sheet_id == graph.id {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("self-referential comparison bracket detected on graph sheet `{}`", graph.id),
                ));
            }
        }
        if let Some(cld) = &graph.spec.compact_letter_display
            && cld.result_sheet_id == graph.id
        {
            return Err(EngineError::with_code(
                crate::ErrorCode::CycleDetected,
                format!("self-referential compact letter display detected on graph sheet `{}`", graph.id),
            ));
        }
        for ann in &graph.spec.annotations {
            if let curvebook_doc::GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. }
            | curvebook_doc::GraphAnnotation::ModelEquation { result_sheet_id, .. } = ann
                && result_sheet_id == &graph.id
            {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("self-referential annotation detected on graph sheet `{}`", graph.id),
                ));
            }
        }
        for hook in graph.spec.inline_hooks() {
            if hook.upstream_sheet_id() == Some(&graph.id) {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("self-referential inline hook detected on graph sheet `{}`", graph.id),
                ));
            }
        }
    }

    for layout in &doc.layout_sheets {
        for item in &layout.spec.items {
            let self_ref = match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => graph_sheet_id == &layout.id,
                LayoutItem::LiveTable { source_sheet_id, .. } => source_sheet_id == &layout.id,
                _ => false,
            };
            if self_ref {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("self-referential item detected on layout sheet `{}`", layout.id),
                ));
            }
        }
    }

    Ok(())
}

type DependentsMap = BTreeMap<SheetId, Vec<SheetId>>;

/// Compute a deterministic topological evaluation order for all sheets in `doc`.
///
/// # Errors
/// Returns [`EngineError`] if any link cycle, self-reference, or cross-sheet dependency cycle exists.
pub fn topological_order(doc: &ProjectDocument) -> Result<Vec<SheetId>, EngineError> {
    topological_order_with_dependents(doc).map(|(order, _)| order)
}

fn topological_order_with_dependents(doc: &ProjectDocument) -> Result<(Vec<SheetId>, DependentsMap), EngineError> {
    detect_link_cycles(&doc.data_sheets)
        .map_err(|err| EngineError::with_code(crate::ErrorCode::CycleDetected, format!("link cycle detected: {err}")))?;
    check_explicit_self_cycles(doc)?;

    let nodes = collect_sheet_ids(doc);
    let mut in_degree: BTreeMap<SheetId, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<SheetId, Vec<SheetId>> = BTreeMap::new();
    for id in &nodes {
        in_degree.insert(id.clone(), 0);
        dependents.insert(id.clone(), Vec::new());
    }

    for id in &nodes {
        let deps = doc.upstream_dependencies(id);
        let mut existing_deg = 0usize;
        for dep in deps {
            if &dep == id {
                return Err(EngineError::with_code(crate::ErrorCode::CycleDetected, format!("self-referential dependency detected on sheet `{id}`")));
            }
            if nodes.contains(&dep) {
                existing_deg = existing_deg.saturating_add(1);
            }
            dependents.entry(dep).or_default().push(id.clone());
        }
        if let Some(deg) = in_degree.get_mut(id) {
            *deg = existing_deg;
        }
    }

    let mut queue: VecDeque<SheetId> = in_degree.iter().filter(|&(_, &deg)| deg == 0).map(|(id, _)| id.clone()).collect();
    let mut order = Vec::with_capacity(nodes.len());

    while let Some(curr) = queue.pop_front() {
        order.push(curr.clone());
        if let Some(children) = dependents.get(&curr) {
            for child in children {
                if let Some(deg) = in_degree.get_mut(child) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        queue.push_back(child.clone());
                    }
                }
            }
        }
    }

    if order.len() != nodes.len() {
        return Err(EngineError::with_code(crate::ErrorCode::CycleDetected, "cyclic dependency detected across project sheets"));
    }

    // Chained ResultSheets with unpinned InfoConstant hooks resolve their InfoSheet by walking
    // back to the origin DataSheet; keep that edge explicit even if intermediate sheets are frozen.
    for rs in &doc.result_sheets {
        if rs.analysis.kind.hooked_sources().iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: None, .. }))
            && let Some(src_id) = rs.analysis.source_sheet_id.as_ref()
            && let Some(origin_info) = walk_origin_info_sheet_id(doc, src_id)
        {
            dependents.entry(origin_info.clone()).or_default().push(rs.id.clone());
        }
    }

    Ok((order, dependents))
}

fn push_spec_hook_dep(deps: &mut Vec<SheetId>, hook: &curvebook_doc::HookSource, fallback_info: Option<&SheetId>) {
    match hook {
        curvebook_doc::HookSource::InfoConstant { info_sheet_id: Some(id), .. } => deps.push(id.clone()),
        curvebook_doc::HookSource::InfoConstant { info_sheet_id: None, .. } => {
            if let Some(id) = fallback_info {
                deps.push(id.clone());
            }
        }
        curvebook_doc::HookSource::ResultScalar { result_sheet_id, .. } => deps.push(result_sheet_id.clone()),
        curvebook_doc::HookSource::ColumnTitleValue { data_sheet_id, .. } => deps.push(data_sheet_id.clone()),
    }
}

fn validate_spec_deps_acyclic(doc: &ProjectDocument, sheet_id: &SheetId, spec_deps: Vec<SheetId>, kind: &str) -> Result<(), EngineError> {
    if spec_deps.iter().any(|dep| dep == sheet_id) {
        return Err(EngineError::with_code(
            crate::ErrorCode::CycleDetected,
            format!("self-referential dependency detected on {kind} sheet `{sheet_id}`"),
        ));
    }
    let mut visited = BTreeSet::new();
    let mut queue: VecDeque<SheetId> = spec_deps.into_iter().collect();
    while let Some(curr) = queue.pop_front() {
        if &curr == sheet_id {
            return Err(EngineError::with_code(
                crate::ErrorCode::CycleDetected,
                format!("cyclic dependency detected involving {kind} sheet `{sheet_id}`"),
            ));
        }
        if !visited.insert(curr.clone()) {
            continue;
        }
        for up in doc.upstream_dependencies(&curr) {
            if &up == sheet_id {
                return Err(EngineError::with_code(
                    crate::ErrorCode::CycleDetected,
                    format!("cyclic dependency detected involving {kind} sheet `{sheet_id}`"),
                ));
            }
            if !visited.contains(&up) {
                queue.push_back(up);
            }
        }
    }
    Ok(())
}

/// Validate that inline template hooks do not self-reference `sheet_id` or point at wrong/missing sheets.
pub(crate) fn validate_inline_hook_refs(doc: &ProjectDocument, sheet_id: &SheetId, hooks: &[curvebook_doc::HookSource]) -> Result<(), EngineError> {
    for hook in hooks {
        if hook.upstream_sheet_id() == Some(sheet_id) {
            return Err(EngineError::with_code(
                crate::ErrorCode::CycleDetected,
                format!("self-referential inline hook target `{sheet_id}` is not allowed on `{sheet_id}`"),
            ));
        }
        match hook {
            curvebook_doc::HookSource::InfoConstant { info_sheet_id: Some(info_id), .. } => {
                let _ = crate::cmd::helpers::require_info_sheet(doc, info_id)?;
            }
            curvebook_doc::HookSource::InfoConstant { info_sheet_id: None, .. } => {}
            curvebook_doc::HookSource::ResultScalar { result_sheet_id, .. } => {
                let _ = crate::cmd::helpers::require_result_sheet(doc, result_sheet_id)?;
            }
            curvebook_doc::HookSource::ColumnTitleValue { data_sheet_id, .. } => {
                let _ = crate::cmd::helpers::require_data_sheet(doc, data_sheet_id)?;
            }
        }
    }
    Ok(())
}

/// Validate that candidate `spec` on `graph_id` introduces no self-reference or dependency cycle.
pub(crate) fn validate_graph_spec_acyclic(doc: &ProjectDocument, graph_id: &SheetId, spec: &curvebook_doc::GraphSpec) -> Result<(), EngineError> {
    let default_info = doc.info_sheets.first().map(|s| &s.id);
    let paired_info = doc.paired_info_sheet_id(&spec.primary_source_sheet_id).or(default_info);
    let mut deps = Vec::new();
    deps.push(spec.primary_source_sheet_id.clone());
    for series in &spec.series {
        deps.push(series.source_sheet_id.clone());
        if let Some(ov) = &series.regression_overlay {
            deps.push(ov.result_sheet_id.clone());
        }
    }
    for cmp in &spec.comparisons {
        deps.push(cmp.result_sheet_id.clone());
    }
    if let Some(cld) = &spec.compact_letter_display {
        deps.push(cld.result_sheet_id.clone());
    }
    for ann in &spec.annotations {
        if let curvebook_doc::GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. }
        | curvebook_doc::GraphAnnotation::ModelEquation { result_sheet_id, .. } = ann
        {
            deps.push(result_sheet_id.clone());
        }
    }
    for hook in spec.inline_hooks() {
        push_spec_hook_dep(&mut deps, &hook, paired_info);
    }
    validate_spec_deps_acyclic(doc, graph_id, deps, "graph")
}

/// Validate that candidate `spec` on `layout_id` introduces no self-reference or dependency cycle.
pub(crate) fn validate_layout_spec_acyclic(doc: &ProjectDocument, layout_id: &SheetId, spec: &curvebook_doc::LayoutSpec) -> Result<(), EngineError> {
    let default_info = doc.info_sheets.first().map(|s| s.id.clone());
    let mut deps = Vec::new();
    for item in &spec.items {
        match item {
            curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } => deps.push(graph_sheet_id.clone()),
            curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } => deps.push(source_sheet_id.clone()),
            curvebook_doc::LayoutItem::TextCallout { .. } | curvebook_doc::LayoutItem::EmbeddedImage { .. } => {}
        }
    }
    for hook in spec.inline_hooks() {
        push_spec_hook_dep(&mut deps, &hook, default_info.as_ref());
    }
    validate_spec_deps_acyclic(doc, layout_id, deps, "layout")
}

/// Recalculate linked data regions, calculated variables, and analytical result sheets in topological order.
///
/// Direct Rust callers modifying `ProjectDocument` structs outside `Session` commands use this
/// full pass; incremental dirty-node recalculation is exposed via [`recalculate_dirty_with_report`].
/// Freezing, cycle detection, and atomic rollback guarantee `doc` is not corrupted if an error occurs.
///
/// # Errors
/// Returns [`EngineError`] if any cyclic dependency or fatal formula cycle is detected.
/// Individual analysis errors are recorded on the corresponding [`ResultSheet`] with [`ResultStatus::Failed`].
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
    let (report, _) = recalculate_project_with_links_report(doc, None, None)?;
    Ok(report)
}

/// Recalculate the full project DAG with cooperative cancellation polling (`AUD-13-22`).
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::Cancelled`] when `cancelled` is set, or on cyclic
/// sheet/link/formula dependencies; `doc` remains unmodified on error.
pub fn recalculate_project_with_report_cancellable(doc: &mut ProjectDocument, cancelled: Option<&AtomicBool>) -> Result<RecalcReport, EngineError> {
    let (report, _) = recalculate_project_with_links_report(doc, None, cancelled)?;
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
    let (report, _) = recalculate_dirty_with_links_report(doc, dirty_seeds, None, None)?;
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
    let (report, _) = recalculate_dirty_with_links_report(doc, dirty_seeds, None, cancelled)?;
    Ok(report)
}

/// Recalculate the full project DAG, optionally refreshing external delimited file links under `external_policy`,
/// and return the [`RecalcReport`] alongside the number of linked regions refreshed.
///
/// # Errors
/// Returns [`EngineError`] on cyclic dependencies, cancellation, unreadable/blocked external links,
/// or failing linked refreshes / calculated variables; `doc` remains unmodified on error.
pub(crate) fn recalculate_project_with_links_report(
    doc: &mut ProjectDocument,
    external_policy: Option<&ExternalPathPolicy>,
    cancelled: Option<&AtomicBool>,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped(doc, external_policy, None, cancelled)
}

/// Incrementally recalculate the dirty transitive closure of `dirty_seeds` (plus any [`ResultStatus::Dirty`]
/// sheets and external-link sheets when `external_policy` is `Some`), optionally refreshing external
/// delimited file links under `external_policy`.
///
/// # Errors
/// Returns [`EngineError`] on cyclic dependencies, cancellation, unreadable/blocked external links,
/// or failing linked refreshes / calculated variables; `doc` remains unmodified on error.
pub(crate) fn recalculate_dirty_with_links_report(
    doc: &mut ProjectDocument,
    dirty_seeds: &[SheetId],
    external_policy: Option<&ExternalPathPolicy>,
    cancelled: Option<&AtomicBool>,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped(doc, external_policy, Some(dirty_seeds), cancelled)
}

pub(crate) fn data_sheet_has_calculated_variables(ds: &DataSheet) -> bool {
    matches!(
        &ds.archetype,
        TableArchetype::MultipleVariables(mv) if mv.variables.iter().any(|v| matches!(v.source, curvebook_doc::VariableSource::Calculated { .. }))
    )
}

fn recalculate_project_scoped(
    doc: &mut ProjectDocument,
    external_policy: Option<&ExternalPathPolicy>,
    dirty_seeds: Option<&[SheetId]>,
    cancelled: Option<&AtomicBool>,
) -> Result<(RecalcReport, usize), EngineError> {
    check_recalc_cancelled(cancelled)?;
    let (order, dependents) = topological_order_with_dependents(doc)?;
    let has_imported_results = doc
        .result_sheets
        .iter()
        .any(|rs| rs.is_imported() || descriptor_for_kind(&rs.analysis.kind).recompute_strategy == AnalysisRecomputeStrategy::PreserveSnapshot);
    let dirty_closure = dirty_seeds.map(|seeds| compute_dirty_closure(doc, &order, &dependents, seeds, external_policy));
    let upstream_edit_closure = has_imported_results.then(|| dirty_seeds.map(|seeds| compute_seed_closure(doc, &dependents, seeds))).flatten();
    let in_scope = |sheet_id: &SheetId| dirty_closure.as_ref().is_none_or(|dirty| dirty.contains(sheet_id));

    // Only dirty unfrozen data sheets with links or calculated variables can mutate data or fail.
    // Also stage a lightweight working clone when cancellation could abort mid-pass across multiple
    // in-scope result sheets so direct DAG callers observe atomic rollback on cancellation.
    let has_fallible_dirty_ds =
        doc.data_sheets.iter().any(|ds| in_scope(&ds.id) && !ds.frozen && (!ds.linked_regions.is_empty() || data_sheet_has_calculated_variables(ds)));
    let multi_result_cancellable = cancelled.is_some() && doc.result_sheets.iter().filter(|rs| in_scope(&rs.id)).take(2).count() > 1;

    if !has_fallible_dirty_ds && !multi_result_cancellable {
        let mut report = RecalcReport { evaluated_order: order.clone(), ..RecalcReport::default() };
        let mut mutated_upstream: HashSet<SheetId> = HashSet::new();
        let mut stale_upstream: HashSet<SheetId> =
            doc.data_sheets.iter().filter(|ds| data_sheet_has_stale_cached_links(ds)).map(|ds| ds.id.clone()).collect();
        for sheet_id in order {
            check_recalc_cancelled(cancelled)?;
            if !in_scope(&sheet_id) {
                continue;
            }
            if let Some(ds) = doc.data_sheet(&sheet_id) {
                if ds.frozen {
                    report.skipped_frozen_sheets.push(sheet_id);
                }
            } else if let Some(res_idx) = doc.result_sheets.iter().position(|s| s.id == sheet_id) {
                let before_rs = has_imported_results.then(|| doc.result_sheets.get(res_idx).cloned()).flatten();
                match recompute_result_sheet(doc, res_idx, upstream_edit_closure.as_ref(), &mutated_upstream, &stale_upstream, cancelled)? {
                    RecomputeOutcome::Updated => {
                        let changed = before_rs.as_ref().is_some_and(|prev| doc.result_sheets.get(res_idx) != Some(prev));
                        if changed {
                            mutated_upstream.insert(sheet_id.clone());
                        }
                        report.updated_result_sheets.push(sheet_id);
                    }
                    RecomputeOutcome::Unchanged => {}
                    RecomputeOutcome::Stale => {
                        stale_upstream.insert(sheet_id);
                    }
                    RecomputeOutcome::Failed => {
                        let changed = before_rs.as_ref().is_some_and(|prev| doc.result_sheets.get(res_idx) != Some(prev));
                        if changed {
                            mutated_upstream.insert(sheet_id.clone());
                        }
                        report.failed_result_sheets.push(sheet_id);
                    }
                }
            } else if doc.graph_sheets.iter().any(|g| g.id == sheet_id) {
                report.preserved_graph_sheets.push(sheet_id);
            }
        }
        crate::cmd::helpers::prune_out_of_bounds_point_overrides(doc);
        return Ok((report, 0));
    }

    let saved_checkpoints = std::mem::take(&mut doc.checkpoints);
    let saved_assets = std::mem::take(&mut doc.image_assets);
    let mut working = doc.clone();
    let mut report = RecalcReport { evaluated_order: order.clone(), ..RecalcReport::default() };
    let mut refreshed_links = 0usize;
    let mut mutated_upstream: HashSet<SheetId> = HashSet::new();
    let mut stale_upstream: HashSet<SheetId> = HashSet::new();

    for sheet_id in order {
        if let Err(err) = check_recalc_cancelled(cancelled) {
            doc.checkpoints = saved_checkpoints;
            doc.image_assets = saved_assets;
            return Err(err);
        }
        if !in_scope(&sheet_id) {
            if working.data_sheet(&sheet_id).is_some_and(data_sheet_has_stale_cached_links) {
                stale_upstream.insert(sheet_id);
            }
            continue;
        }
        if let Some(ds_idx) = working.data_sheets.iter().position(|s| s.id == sheet_id) {
            let before_archetype = has_imported_results.then(|| working.data_sheets.get(ds_idx).map(|ds| ds.archetype.clone())).flatten();
            let evaluated = evaluate_data_sheet_node(&mut working, ds_idx, &mut report, &mut stale_upstream, external_policy, cancelled);
            match evaluated {
                Ok(refreshed) => {
                    refreshed_links = refreshed_links.saturating_add(refreshed);
                    let changed = working.data_sheets.get(ds_idx).zip(before_archetype.as_ref()).is_some_and(|(ds, prev)| ds.archetype != *prev);
                    if changed {
                        mutated_upstream.insert(sheet_id);
                    }
                }
                Err(err) => {
                    doc.checkpoints = saved_checkpoints;
                    doc.image_assets = saved_assets;
                    return Err(err);
                }
            }
        } else if let Some(res_idx) = working.result_sheets.iter().position(|s| s.id == sheet_id) {
            let before_rs = has_imported_results.then(|| working.result_sheets.get(res_idx).cloned()).flatten();
            match recompute_result_sheet(&mut working, res_idx, upstream_edit_closure.as_ref(), &mutated_upstream, &stale_upstream, cancelled) {
                Ok(RecomputeOutcome::Updated) => {
                    let changed = before_rs.as_ref().is_some_and(|prev| working.result_sheets.get(res_idx) != Some(prev));
                    if changed {
                        mutated_upstream.insert(sheet_id.clone());
                    }
                    report.updated_result_sheets.push(sheet_id);
                }
                Ok(RecomputeOutcome::Unchanged) => {}
                Ok(RecomputeOutcome::Stale) => {
                    stale_upstream.insert(sheet_id);
                }
                Ok(RecomputeOutcome::Failed) => {
                    let changed = before_rs.as_ref().is_some_and(|prev| working.result_sheets.get(res_idx) != Some(prev));
                    if changed {
                        mutated_upstream.insert(sheet_id.clone());
                    }
                    report.failed_result_sheets.push(sheet_id);
                }
                Err(err) => {
                    doc.checkpoints = saved_checkpoints;
                    doc.image_assets = saved_assets;
                    return Err(err);
                }
            }
        } else if working.graph_sheets.iter().any(|g| g.id == sheet_id) {
            report.preserved_graph_sheets.push(sheet_id);
        }
    }

    working.checkpoints = saved_checkpoints;
    working.image_assets = saved_assets;
    *doc = working;
    crate::cmd::helpers::prune_out_of_bounds_point_overrides(doc);
    Ok((report, refreshed_links))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecomputeOutcome {
    Updated,
    Unchanged,
    Stale,
    Failed,
}

/// Transitive closure strictly of explicitly edited/deleted `seeds` (excluding unrelated
/// `ResultStatus::Dirty` sheets) so imported snapshots only flip to `ImportedStale` when an
/// upstream dependency was actually edited or removed.
fn compute_seed_closure(doc: &ProjectDocument, dependents: &DependentsMap, seeds: &[SheetId]) -> HashSet<SheetId> {
    let mut touched: HashSet<SheetId> = HashSet::new();
    let mut queue: VecDeque<SheetId> = VecDeque::new();
    for seed in seeds {
        if touched.insert(seed.clone()) {
            queue.push_back(seed.clone());
        }
    }
    while let Some(curr) = queue.pop_front() {
        if doc.data_sheet(&curr).is_some_and(|ds| ds.frozen) {
            continue;
        }
        if let Some(children) = dependents.get(&curr) {
            for child in children {
                if touched.insert(child.clone()) {
                    queue.push_back(child.clone());
                }
            }
        }
    }
    touched
}

fn compute_dirty_closure(
    doc: &ProjectDocument,
    order: &[SheetId],
    dependents: &DependentsMap,
    seeds: &[SheetId],
    external_policy: Option<&ExternalPathPolicy>,
) -> HashSet<SheetId> {
    let known: HashSet<&SheetId> = order.iter().collect();

    let mut dirty: HashSet<SheetId> = HashSet::new();
    let mut queue: VecDeque<SheetId> = VecDeque::new();
    let mut enqueue = |id: &SheetId| {
        if known.contains(id) && dirty.insert(id.clone()) {
            queue.push_back(id.clone());
        }
    };

    for seed in seeds {
        if known.contains(seed) {
            enqueue(seed);
        } else if let Some(children) = dependents.get(seed) {
            for child in children {
                enqueue(child);
            }
        }
    }
    for rs in &doc.result_sheets {
        if matches!(rs.status, ResultStatus::Dirty)
            || (matches!(rs.status, ResultStatus::Imported) && rs.analysis.source_sheet_id.as_ref().is_some_and(|src| !known.contains(src)))
        {
            enqueue(&rs.id);
        }
    }
    if external_policy.is_some() {
        for ds in &doc.data_sheets {
            if !ds.frozen && ds.linked_regions.iter().any(|r| matches!(r.spec.source, LinkSource::ExternalDelimitedFile { .. })) {
                enqueue(&ds.id);
            }
        }
    }

    while let Some(curr) = queue.pop_front() {
        // Frozen DataSheets are skipped by evaluation so their stored values remain unchanged;
        // do not propagate stale invalidation past a frozen table (direct upstream edges still reach dependents).
        if doc.data_sheet(&curr).is_some_and(|ds| ds.frozen) {
            continue;
        }
        if let Some(children) = dependents.get(&curr) {
            for child in children {
                if dirty.insert(child.clone()) {
                    queue.push_back(child.clone());
                }
            }
        }
    }

    dirty
}

fn evaluate_data_sheet_node(
    working: &mut ProjectDocument,
    ds_idx: usize,
    report: &mut RecalcReport,
    stale_upstream: &mut HashSet<SheetId>,
    external_policy: Option<&ExternalPathPolicy>,
    cancelled: Option<&AtomicBool>,
) -> Result<usize, EngineError> {
    check_recalc_cancelled(cancelled)?;
    let Some(ds) = working.data_sheets.get(ds_idx) else {
        return Ok(0);
    };
    let sheet_id = ds.id.clone();
    if ds.frozen {
        if data_sheet_has_stale_cached_links(ds) {
            stale_upstream.insert(sheet_id.clone());
        }
        report.skipped_frozen_sheets.push(sheet_id);
        return Ok(0);
    }
    if ds.linked_regions.is_empty() && !data_sheet_has_calculated_variables(ds) {
        return Ok(0);
    }

    let before_active = crate::cmd::helpers::snapshot_active_series_lengths(working, &sheet_id);
    let info_sheet_id = ds.info_sheet_id.clone();
    let (refreshed, retained_stale) = refresh_data_sheet_links(working, ds_idx, report, stale_upstream, external_policy, cancelled)?;
    if retained_stale {
        stale_upstream.insert(sheet_id.clone());
    }
    check_recalc_cancelled(cancelled)?;

    // Resolve Info constants strictly from this sheet's bound `info_sheet_id` (never fall back to `info_sheets.first()`).
    let info_opt = info_sheet_id.as_ref().and_then(|id| working.info_sheet(id)).cloned();

    let Some(ds_mut) = working.data_sheets.get_mut(ds_idx) else {
        return Ok(refreshed);
    };
    let eval_cols = evaluate_data_sheet_calculated_variables(ds_mut, info_opt.as_ref()).map_err(|err| {
        let mut engine_err = EngineError::from(err);
        engine_err.message = format!("calculated variables on sheet `{sheet_id}` failed: {}", engine_err.message);
        engine_err
    })?;

    if refreshed > 0 || !eval_cols.is_empty() {
        crate::cmd::helpers::prune_shortened_series_overrides(working, &sheet_id, &before_active);
        report.updated_data_sheets.push(sheet_id);
    }
    Ok(refreshed)
}

fn clear_cell_range(target: &mut DataSheet, range: SheetCellRange) {
    let row_count = target.archetype.row_count();
    let col_count = target.archetype.column_count();
    if row_count == 0 || col_count == 0 {
        return;
    }
    let min_row = range.start.row.min(range.end.row);
    if min_row >= row_count {
        return;
    }
    let max_row = range.start.row.max(range.end.row).min(row_count - 1);
    let ((min_col, start_sub), (raw_max_col, raw_end_sub)) = if range.start.col <= range.end.col {
        ((range.start.col, range.start.subcol), (range.end.col, range.end.subcol))
    } else {
        ((range.end.col, range.end.subcol), (range.start.col, range.start.subcol))
    };
    if min_col >= col_count {
        return;
    }
    let max_col = raw_max_col.min(col_count - 1);
    let end_sub_at_max = if raw_max_col > max_col { None } else { Some(raw_end_sub) };

    for r in min_row..=max_row {
        for c in min_col..=max_col {
            let s_start = if c == min_col { if min_col == raw_max_col { start_sub.min(raw_end_sub) } else { start_sub } } else { 0 };
            let s_end = if c == max_col { if min_col == raw_max_col { Some(start_sub.max(raw_end_sub)) } else { end_sub_at_max } } else { None };
            let mut s = s_start;
            while s_end.is_none_or(|end_s| s <= end_s) {
                if target.archetype.data_cell(CellCoord::new(r, c, s)).is_none() {
                    break;
                }
                if target.set_cell(CellCoord::new(r, c, s), Cell::empty()).is_err() {
                    break;
                }
                let Some(next_s) = s.checked_add(1) else {
                    break;
                };
                s = next_s;
            }
        }
    }
}

fn make_refresh_spec(spec: &ImportLinkSpec, existing_range_start: CellCoord) -> ImportLinkSpec {
    let mut refresh = spec.clone();
    refresh.placement.mode = PlacementMode::Overwrite;
    refresh.placement.anchor = existing_range_start;
    refresh
}

pub(crate) enum ResolvedInternalLinkSource<'a> {
    Data { sheet: &'a DataSheet, propagate_titles: bool },
    Result(&'a ResultSheet),
}

pub(crate) fn resolve_internal_link_source<'a>(
    doc: &'a ProjectDocument,
    sheet_id: &SheetId,
    kind: InternalLinkKind,
    tab_id: Option<&str>,
) -> Option<ResolvedInternalLinkSource<'a>> {
    match kind {
        InternalLinkKind::DataSheet => doc.data_sheet(sheet_id).map(|sheet| ResolvedInternalLinkSource::Data { sheet, propagate_titles: true }),
        InternalLinkKind::AnalyzableResultSheet => {
            if let Some(sheet) = doc.data_sheet(sheet_id) {
                return Some(ResolvedInternalLinkSource::Data { sheet, propagate_titles: true });
            }
            let src_rs = doc.result_sheet(sheet_id)?;
            if tab_id.is_none()
                && let Some(analyzable) = src_rs.analyzable_data.as_ref()
            {
                return Some(ResolvedInternalLinkSource::Data { sheet: analyzable, propagate_titles: false });
            }
            Some(ResolvedInternalLinkSource::Result(src_rs))
        }
        InternalLinkKind::TerminalResultSheet => {
            if let Some(sheet) = doc.data_sheet(sheet_id) {
                return Some(ResolvedInternalLinkSource::Data { sheet, propagate_titles: true });
            }
            doc.result_sheet(sheet_id).map(ResolvedInternalLinkSource::Result)
        }
    }
}

const UNAVAILABLE_PROVENANCE_PREFIX: &str = "[Unavailable] ";
const CONFLICT_PROVENANCE_PREFIX: &str = "[Conflict] ";
const STALE_PROVENANCE_PREFIX: &str = "[Stale] ";

fn strip_link_status_prefix(summary: &str) -> &str {
    let stripped = summary.strip_prefix(UNAVAILABLE_PROVENANCE_PREFIX).unwrap_or(summary);
    let stripped = stripped.strip_prefix(CONFLICT_PROVENANCE_PREFIX).unwrap_or(stripped);
    stripped.strip_prefix(STALE_PROVENANCE_PREFIX).unwrap_or(stripped)
}

fn with_link_status_prefix(summary: &str, prefix: &str) -> String {
    let base = strip_link_status_prefix(summary);
    format!("{prefix}{base}")
}

fn data_sheet_has_stale_cached_links(ds: &DataSheet) -> bool {
    ds.linked_regions.iter().any(|r| {
        let p = r.provenance_summary.as_str();
        p.starts_with(CONFLICT_PROVENANCE_PREFIX)
            || p.starts_with(STALE_PROVENANCE_PREFIX)
            || (p.starts_with(UNAVAILABLE_PROVENANCE_PREFIX) && matches!(r.spec.source, LinkSource::ExternalDelimitedFile { .. }))
    })
}

fn normalized_range_bounds(range: SheetCellRange) -> (usize, usize, (usize, usize), (usize, usize)) {
    let min_row = range.start.row.min(range.end.row);
    let max_row = range.start.row.max(range.end.row);
    let a = (range.start.col, range.start.subcol);
    let b = (range.end.col, range.end.subcol);
    (min_row, max_row, a.min(b), a.max(b))
}

fn subcolumn_count_for_col(arch: &TableArchetype, col: usize) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Nested(t) => t.groups.get(col).map_or(1, |g| g.biological_unit_count().max(1)),
        _ => 1,
    }
}

fn clear_linked_region_cells(target: &mut DataSheet, region: &LinkedDataRegion) {
    if let Some(coords) = &region.owned_cells {
        for &coord in coords {
            if target.archetype.data_cell(coord).is_some() {
                let _ = target.set_cell(coord, Cell::empty());
            }
        }
    } else {
        clear_cell_range(target, region.target_range);
    }
}

fn owns_coord_indexed(region: &LinkedDataRegion, owned_set: Option<&HashSet<CellCoord>>, coord: CellCoord) -> bool {
    owned_set.map_or_else(|| region.owns_coord(coord), |set| set.contains(&coord))
}

fn check_expansion_coord(
    before: &DataSheet,
    old_region: &LinkedDataRegion,
    old_owned: Option<&HashSet<CellCoord>>,
    other_regions: &[(&LinkedDataRegion, Option<HashSet<CellCoord>>)],
    coord: CellCoord,
) -> Option<String> {
    if owns_coord_indexed(old_region, old_owned, coord) {
        return None;
    }
    for (other, other_owned) in other_regions {
        if owns_coord_indexed(other, other_owned.as_ref(), coord) {
            return Some(format!(
                "linked region `{}` expansion on `{}` blocked: overlaps linked region `{}` at row {}, col {}",
                old_region.id,
                before.id,
                other.id,
                coord.row + 1,
                coord.col + 1
            ));
        }
    }
    if let TableArchetype::MultipleVariables(before_mv) = &before.archetype
        && before_mv.variables.get(coord.col).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. }))
    {
        return Some(format!(
            "linked region `{}` expansion on `{}` blocked: column {} is a calculated variable",
            old_region.id,
            before.id,
            coord.col + 1
        ));
    }
    if let Some(existing) = before.archetype.data_cell(coord)
        && (!existing.is_empty() || existing.excluded)
    {
        return Some(format!(
            "linked region `{}` expansion on `{}` blocked: cell at row {}, col {} is already populated",
            old_region.id,
            before.id,
            coord.row + 1,
            coord.col + 1
        ));
    }
    None
}

fn find_link_expansion_conflict(
    before: &DataSheet,
    reg_idx: usize,
    old_region: &LinkedDataRegion,
    new_range: SheetCellRange,
    new_owned_cells: Option<&[CellCoord]>,
    staged_arch: &TableArchetype,
) -> Option<String> {
    let old_owned: Option<HashSet<CellCoord>> = old_region.owned_cells.as_ref().map(|v| v.iter().copied().collect());
    let other_regions: Vec<(&LinkedDataRegion, Option<HashSet<CellCoord>>)> = before
        .linked_regions
        .iter()
        .enumerate()
        .filter(|(idx, _)| *idx != reg_idx)
        .map(|(_, region)| (region, region.owned_cells.as_ref().map(|v| v.iter().copied().collect())))
        .collect();
    if let Some(coords) = new_owned_cells {
        for &coord in coords {
            if let Some(msg) = check_expansion_coord(before, old_region, old_owned.as_ref(), &other_regions, coord) {
                return Some(msg);
            }
        }
        return None;
    }
    let (min_row, max_row, (min_col, min_sub), (max_col, max_sub)) = normalized_range_bounds(new_range);
    for r in min_row..=max_row {
        for c in min_col..=max_col {
            let col_subs = subcolumn_count_for_col(staged_arch, c);
            let s_start = if c == min_col { min_sub } else { 0 };
            let s_end = if c == max_col { max_sub.min(col_subs.saturating_sub(1)) } else { col_subs.saturating_sub(1) };
            for s in s_start..=s_end {
                if let Some(msg) = check_expansion_coord(before, old_region, old_owned.as_ref(), &other_regions, CellCoord::new(r, c, s)) {
                    return Some(msg);
                }
            }
        }
    }
    None
}

fn resolve_mv_title_or_alias(titles: &[String], name: &str) -> Option<usize> {
    let needle = name.trim();
    if let Some(pos) = titles.iter().position(|t| t.trim() == needle) {
        return Some(pos);
    }
    if let Some(pos) = titles.iter().position(|t| t.trim().eq_ignore_ascii_case(needle)) {
        return Some(pos);
    }
    (0..titles.len()).find(|&i| default_column_label(i).eq_ignore_ascii_case(needle))
}

pub(crate) fn find_linked_mv_header_conflict(doc: &ProjectDocument, before: &DataSheet, after: &DataSheet) -> Option<String> {
    let (TableArchetype::MultipleVariables(before_mv), TableArchetype::MultipleVariables(after_mv)) = (&before.archetype, &after.archetype) else {
        return None;
    };
    let old_titles: Vec<String> = before_mv.variables.iter().map(|v| v.title.clone()).collect();
    let proposed_titles: Vec<String> = after_mv.variables.iter().map(|v| v.title.clone()).collect();
    if old_titles == proposed_titles {
        return None;
    }
    let downstream_formulas = crate::cmd::table::collect_downstream_mv_formulas(doc, &before.id);
    let downstream_role_names = crate::cmd::table::collect_downstream_mv_role_names(doc, &before.id);
    if let Err(err) = crate::cmd::table::validate_mv_title_edits_no_formula_collision(
        before_mv,
        &downstream_formulas,
        &downstream_role_names,
        &old_titles,
        &proposed_titles,
    ) {
        return Some(err.to_string());
    }
    let mut formulas: Vec<&str> = before_mv
        .variables
        .iter()
        .filter_map(|v| match &v.source {
            VariableSource::Calculated { formula } => Some(formula.as_str()),
            VariableSource::Entered => None,
        })
        .collect();
    formulas.extend(downstream_formulas.iter().map(String::as_str));
    for formula in formulas {
        if let Ok(expr) = curvebook_transform::formula::parse_formula(formula) {
            for dep in curvebook_transform::formula::extract_dependencies(&expr) {
                if let curvebook_transform::formula::DependencyTarget::ColumnName(raw_name) = dep
                    && let Some(orig_col) = resolve_mv_title_or_alias(&old_titles, &raw_name)
                {
                    let rebounds_to = resolve_mv_title_or_alias(&proposed_titles, &raw_name);
                    if rebounds_to != Some(orig_col) {
                        return Some(match rebounds_to {
                            Some(other_col) => format!(
                                "variable reference `{}` in a calculated formula would silently rebind from column {orig_col} to column {other_col}",
                                raw_name.trim()
                            ),
                            None => format!(
                                "variable reference `{}` in a calculated formula would no longer resolve to column {orig_col}",
                                raw_name.trim()
                            ),
                        });
                    }
                }
            }
        }
    }
    for role_name in &downstream_role_names {
        if let Some(orig_col) = crate::cmd::table::resolve_mv_role_title_index(&old_titles, role_name) {
            let rebounds_to = crate::cmd::table::resolve_mv_role_title_index(&proposed_titles, role_name);
            if rebounds_to != Some(orig_col) {
                return Some(match rebounds_to {
                    Some(other_col) => format!(
                        "variable reference `{}` in an Extract & Rearrange role binding would silently rebind from column {orig_col} to column {other_col}",
                        role_name.trim()
                    ),
                    None => format!(
                        "variable reference `{}` in an Extract & Rearrange role binding would no longer resolve to column {orig_col}",
                        role_name.trim()
                    ),
                });
            }
        }
    }
    None
}

enum ResolvedRefreshSource<'a> {
    InternalData { sheet: &'a DataSheet, propagate_titles: bool },
    InternalResult(&'a ResultSheet),
    Delimited { text: String, delimiter: char, decimal_separator: char },
}

enum RefreshSourceResolution<'a> {
    MissingOrStatic,
    UnavailableResult { detail: String },
    UnavailableExternal { path: String },
    UpstreamStale { upstream_id: SheetId },
    Ready(ResolvedRefreshSource<'a>),
}

fn resolve_refresh_source<'a>(
    working: &'a ProjectDocument,
    source: &LinkSource,
    stale_upstream: &HashSet<SheetId>,
    external_policy: Option<&ExternalPathPolicy>,
) -> Result<RefreshSourceResolution<'a>, EngineError> {
    match source {
        LinkSource::Clipboard => Ok(RefreshSourceResolution::MissingOrStatic),
        LinkSource::InternalSheet { sheet_id, kind, tab_id, .. } => {
            if stale_upstream.contains(sheet_id) {
                return Ok(RefreshSourceResolution::UpstreamStale { upstream_id: sheet_id.clone() });
            }
            if working.data_sheet(sheet_id).is_none()
                && let Some(src_rs) = working.result_sheet(sheet_id)
                && let Err((code, detail)) = check_upstream_result_status(src_rs, sheet_id)
            {
                if src_rs.is_imported() || matches!(src_rs.status, ResultStatus::Imported | ResultStatus::ImportedStale) {
                    return Err(EngineError::with_code(code, detail));
                }
                return Ok(RefreshSourceResolution::UnavailableResult { detail });
            }
            Ok(match resolve_internal_link_source(working, sheet_id, *kind, tab_id.as_deref()) {
                Some(ResolvedInternalLinkSource::Data { sheet, propagate_titles }) => {
                    RefreshSourceResolution::Ready(ResolvedRefreshSource::InternalData { sheet, propagate_titles })
                }
                Some(ResolvedInternalLinkSource::Result(src_rs)) => RefreshSourceResolution::Ready(ResolvedRefreshSource::InternalResult(src_rs)),
                None => RefreshSourceResolution::MissingOrStatic,
            })
        }
        LinkSource::ExternalDelimitedFile { path, delimiter, decimal_separator } => {
            let Some(policy) = external_policy else {
                return Ok(RefreshSourceResolution::MissingOrStatic);
            };
            if matches!(policy, ExternalPathPolicy::Unconstrained) && !std::path::Path::new(path).is_absolute() {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!(
                        "external link `{path}` is a relative path with an unknown base directory; resolve or relink it to an explicit path before refreshing"
                    ),
                )
                .with_remediation("Re-link the external file with an explicit path or open inside a `--workdir` session before refreshing."));
            }
            match policy.read_delimited_text_file_if_exists(path, "linked file", MAX_CSV_FILE_BYTES)? {
                Some(text) => Ok(RefreshSourceResolution::Ready(ResolvedRefreshSource::Delimited {
                    text,
                    delimiter: *delimiter,
                    decimal_separator: *decimal_separator,
                })),
                None => Ok(RefreshSourceResolution::UnavailableExternal { path: path.clone() }),
            }
        }
    }
}

fn preserve_unwritten_legacy_cells(
    target: &DataSheet,
    region: &LinkedDataRegion,
    pipe_report: &curvebook_transform::ImportPipelineReport,
    staged: &mut DataSheet,
    report: &mut RecalcReport,
) {
    let written_set: Option<HashSet<CellCoord>> = pipe_report.owned_cells.as_ref().map(|coords| coords.iter().copied().collect());
    let (new_min_r, new_max_r, new_min_cs, new_max_cs) = normalized_range_bounds(pipe_report.target_range);
    let (min_row, max_row, (min_col, min_sub), (max_col, max_sub)) = normalized_range_bounds(region.target_range);
    let mut preserved = Vec::new();
    for r in min_row..=max_row {
        for c in min_col..=max_col {
            let col_subs = subcolumn_count_for_col(&target.archetype, c);
            let s_start = if c == min_col { min_sub } else { 0 };
            let s_end = if c == max_col { max_sub.min(col_subs.saturating_sub(1)) } else { col_subs.saturating_sub(1) };
            for s in s_start..=s_end {
                let coord = CellCoord::new(r, c, s);
                let is_written = if let Some(ref set) = written_set {
                    set.contains(&coord)
                } else if pipe_report.rows_placed > 0 && pipe_report.cols_placed > 0 {
                    let cs = (coord.col, coord.subcol);
                    coord.row >= new_min_r && coord.row <= new_max_r && cs >= new_min_cs && cs <= new_max_cs
                } else {
                    false
                };
                if !is_written
                    && let Some(orig_cell) = target.archetype.data_cell(coord)
                    && (!orig_cell.is_empty() || orig_cell.excluded)
                    && let Some(slot) = staged.archetype.data_cell_mut(coord)
                {
                    *slot = orig_cell.clone();
                    preserved.push(coord);
                }
            }
        }
    }
    if let Some(first) = preserved.first() {
        report.link_warnings.push(LinkRefreshWarning {
            target_sheet_id: target.id.clone(),
            region_id: region.id.clone(),
            kind: LinkRefreshWarningKind::LegacyFootprintPreserved,
            message: format!(
                "migrated linked region `{}` on `{}` had no recorded footprint; preserved {} cell(s) outside the refreshed link (first at row {}, col {})",
                region.id,
                target.id,
                preserved.len(),
                first.row + 1,
                first.col + 1
            ),
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefreshRegionOutcome {
    Refreshed,
    StaticUnchanged,
    UnavailableCleared,
    BlockedRetained,
}

fn refresh_single_region(
    working: &ProjectDocument,
    target: &mut DataSheet,
    reg_idx: usize,
    is_legacy_unverified: bool,
    stale_upstream: &HashSet<SheetId>,
    report: &mut RecalcReport,
    external_policy: Option<&ExternalPathPolicy>,
) -> Result<RefreshRegionOutcome, EngineError> {
    let Some(region) = target.linked_regions.get(reg_idx).cloned() else {
        return Ok(RefreshRegionOutcome::StaticUnchanged);
    };
    let resolved = match resolve_refresh_source(working, &region.spec.source, stale_upstream, external_policy)? {
        RefreshSourceResolution::MissingOrStatic => return Ok(RefreshRegionOutcome::StaticUnchanged),
        RefreshSourceResolution::UnavailableResult { detail } => {
            clear_linked_region_cells(target, &region);
            target.prune_stale_exclusion_notes();
            target.prune_stale_plate_well_origins();
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, UNAVAILABLE_PROVENANCE_PREFIX);
            }
            report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::UpstreamResultUnavailable,
                message: format!("linked region `{}` on sheet `{}` is unavailable: {detail}", region.id, target.id),
            });
            return Ok(RefreshRegionOutcome::UnavailableCleared);
        }
        RefreshSourceResolution::UnavailableExternal { path } => {
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, UNAVAILABLE_PROVENANCE_PREFIX);
            }
            report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::ExternalSourceUnavailable,
                message: format!(
                    "failed reading linked file `{path}` for linked region `{}` on `{}` (missing source; cached cells retained)",
                    region.id, target.id
                ),
            });
            return Ok(RefreshRegionOutcome::BlockedRetained);
        }
        RefreshSourceResolution::UpstreamStale { upstream_id } => {
            if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
                slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, STALE_PROVENANCE_PREFIX);
            }
            report.link_warnings.push(LinkRefreshWarning {
                target_sheet_id: target.id.clone(),
                region_id: region.id.clone(),
                kind: LinkRefreshWarningKind::UpstreamLinkStale,
                message: format!(
                    "linked region `{}` on `{}` retained earlier cached values because upstream sheet `{}` refresh was blocked or unavailable",
                    region.id, target.id, upstream_id
                ),
            });
            return Ok(RefreshRegionOutcome::BlockedRetained);
        }
        RefreshSourceResolution::Ready(resolved) => resolved,
    };

    let clean_provenance = strip_link_status_prefix(&region.provenance_summary).to_owned();
    let refresh_spec = make_refresh_spec(&region.spec, region.target_range.start);
    if let ResolvedRefreshSource::InternalResult(src_rs) = &resolved
        && let LinkSource::InternalSheet { tab_id: Some(tid), .. } = &refresh_spec.source
        && !src_rs.tabs.iter().any(|t| t.id == *tid)
    {
        let available: Vec<&str> = src_rs.tabs.iter().map(|t| t.id.as_str()).collect();
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("linked region `{}` on table `{}` requires missing result tab `{tid}` from `{}`", region.id, target.id, src_rs.id),
        )
        .with_remediation("Keep the option producing this result tab enabled, or remove/unlink the dependent linked region or table first.")
        .with_details(serde_json::json!({
            "missing_tab_id": tid,
            "source_sheet_id": src_rs.id.as_str(),
            "dependent_sheet_id": target.id.as_str(),
            "region_id": region.id,
            "available_tabs": available,
        })));
    }
    let opts = ImportPipelineOptions {
        baseline: region.spec.filter.baseline,
        exclude_coords: Vec::new(),
        exclude_row_predicate: region.spec.filter.exclude_row_predicate.clone(),
        link_id: Some(region.id.clone()),
        provenance_summary: Some(clean_provenance),
    };

    // Clone paired InfoSheet for read-only formula evaluation without mutating project notes on refresh.
    let mut info_snapshot = target.info_sheet_id.as_ref().and_then(|iid| working.info_sheet(iid)).cloned();

    // Preview the new footprint on a staged copy so conflicts or errors never corrupt `target`.
    let mut staged = target.clone();
    clear_linked_region_cells(&mut staged, &region);

    let saved_regions = std::mem::take(&mut staged.linked_regions);
    let pipe_res = match &resolved {
        ResolvedRefreshSource::InternalData { sheet, propagate_titles } => {
            let payload =
                if *propagate_titles { ImportSourcePayload::InternalData(sheet) } else { ImportSourcePayload::InternalDataWithoutTitles(sheet) };
            apply_import_link_pipeline(&mut staged, &refresh_spec, payload, &opts, info_snapshot.as_mut())
        }
        ResolvedRefreshSource::InternalResult(src_rs) => {
            apply_import_link_pipeline(&mut staged, &refresh_spec, ImportSourcePayload::InternalResult(src_rs), &opts, info_snapshot.as_mut())
        }
        ResolvedRefreshSource::Delimited { text, delimiter, decimal_separator } => {
            let payload = ImportSourcePayload::DelimitedText { text, delimiter: *delimiter, decimal_separator: *decimal_separator };
            apply_import_link_pipeline(&mut staged, &refresh_spec, payload, &opts, info_snapshot.as_mut())
        }
    };
    staged.linked_regions = saved_regions;

    let pipe_report = pipe_res.map_err(|err| {
        let mut engine_err = EngineError::from(err);
        engine_err.message = format!("linked region `{}` refresh on sheet `{}` failed: {}", region.id, target.id, engine_err.message);
        engine_err
    })?;
    if pipe_report.rows_placed > 0
        && pipe_report.cols_placed > 0
        && let Some(conflict_msg) =
            find_link_expansion_conflict(target, reg_idx, &region, pipe_report.target_range, pipe_report.owned_cells.as_deref(), &staged.archetype)
    {
        if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
            slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, CONFLICT_PROVENANCE_PREFIX);
        }
        report.link_warnings.push(LinkRefreshWarning {
            target_sheet_id: target.id.clone(),
            region_id: region.id.clone(),
            kind: LinkRefreshWarningKind::ExpansionConflict,
            message: conflict_msg,
        });
        return Ok(RefreshRegionOutcome::BlockedRetained);
    }

    if let ResolvedRefreshSource::InternalResult(src_rs) = resolved
        && region.id.starts_with("result-tab-")
        && let LinkSource::InternalSheet { tab_id, .. } = &refresh_spec.source
        && let Some(tab) = tab_id.as_ref().and_then(|tid| src_rs.tabs.iter().find(|t| &t.id == tid)).or_else(|| src_rs.tabs.first())
    {
        crate::cmd::helpers::apply_result_tab_metadata_to_region(
            &mut staged,
            tab,
            Some(region.target_range),
            pipe_report.target_range,
            pipe_report.rows_placed,
            pipe_report.cols_placed,
        );
    }

    if let Some(conflict_detail) = find_linked_mv_header_conflict(working, target, &staged) {
        if let Some(slot) = target.linked_regions.get_mut(reg_idx) {
            slot.provenance_summary = with_link_status_prefix(&region.provenance_summary, CONFLICT_PROVENANCE_PREFIX);
        }
        report.link_warnings.push(LinkRefreshWarning {
            target_sheet_id: target.id.clone(),
            region_id: region.id.clone(),
            kind: LinkRefreshWarningKind::ExpansionConflict,
            message: format!("linked region `{}` header update on `{}` blocked: {conflict_detail}", region.id, target.id),
        });
        return Ok(RefreshRegionOutcome::BlockedRetained);
    }

    if is_legacy_unverified && region.owned_cells.is_none() {
        preserve_unwritten_legacy_cells(target, &region, &pipe_report, &mut staged, report);
    }
    staged.prune_stale_exclusion_notes();
    staged.prune_stale_plate_well_origins();
    if let Some(slot) = staged.linked_regions.get_mut(reg_idx) {
        slot.target_range = pipe_report.target_range;
        slot.provenance_summary = pipe_report.provenance_summary;
        slot.owned_cells = pipe_report.owned_cells;
    }
    *target = staged;
    Ok(RefreshRegionOutcome::Refreshed)
}

fn refresh_data_sheet_links(
    working: &mut ProjectDocument,
    ds_idx: usize,
    report: &mut RecalcReport,
    stale_upstream: &HashSet<SheetId>,
    external_policy: Option<&ExternalPathPolicy>,
    cancelled: Option<&AtomicBool>,
) -> Result<(usize, bool), EngineError> {
    let Some(ds) = working.data_sheets.get(ds_idx) else {
        return Ok((0, false));
    };
    let region_count = ds.linked_regions.len();
    if region_count == 0 {
        return Ok((0, false));
    }

    // Clone target temporarily so `working` can be read immutably to resolve upstream payloads.
    let mut target = ds.clone();
    let legacy_ids: HashSet<String> =
        working.legacy_unverified_links.iter().filter(|l| l.sheet_id == target.id).map(|l| l.region_id.clone()).collect();
    let mut refreshed = 0usize;
    let mut blocked_retained = false;
    let mut resolved_legacy_ids = HashSet::new();
    for reg_idx in 0..region_count {
        check_recalc_cancelled(cancelled)?;
        let region_id = target.linked_regions.get(reg_idx).map(|r| r.id.clone());
        let is_legacy = region_id.as_ref().is_some_and(|id| legacy_ids.contains(id));
        match refresh_single_region(working, &mut target, reg_idx, is_legacy, stale_upstream, report, external_policy)? {
            RefreshRegionOutcome::Refreshed => {
                refreshed = refreshed.saturating_add(1);
                if is_legacy && let Some(rid) = region_id {
                    resolved_legacy_ids.insert(rid);
                }
            }
            RefreshRegionOutcome::BlockedRetained => {
                blocked_retained = true;
            }
            RefreshRegionOutcome::StaticUnchanged | RefreshRegionOutcome::UnavailableCleared => {}
        }
    }
    let retained_stale = blocked_retained || data_sheet_has_stale_cached_links(&target);
    if !resolved_legacy_ids.is_empty() {
        let target_id = target.id.clone();
        working.legacy_unverified_links.retain(|l| !(l.sheet_id == target_id && resolved_legacy_ids.contains(&l.region_id)));
    }
    if let Some(slot) = working.data_sheets.get_mut(ds_idx) {
        *slot = target;
    }
    Ok((refreshed, retained_stale))
}

pub(crate) fn clear_failed_result_sheet(target: &mut ResultSheet, code: ErrorCode, message: String) {
    target.analyzable_data = None;
    target.tabs.clear();
    target.scalars.clear();
    target.pairwise_comparisons.clear();
    target.fitted_curves.clear();
    target.bootstrap_distributions.clear();
    target.eliminated_outliers.clear();
    target.checklist.clear();
    target.cell_details.clear();
    target.observation_accounting = None;
    target.p_value_method = None;
    // Preserve user-authored annotations (`floating_notes`, `color_tag`) across transient recomputation failures.
    target.status = ResultStatus::Failed { code, message };
}

pub(crate) fn check_upstream_result_status(res: &ResultSheet, context_id: &SheetId) -> Result<(), (ErrorCode, String)> {
    if res.is_imported() {
        return Err((
            ErrorCode::BadInput,
            format!("upstream result sheet `{context_id}` is an imported snapshot and cannot supply computed inputs or hooks"),
        ));
    }
    match &res.status {
        ResultStatus::UpToDate => Ok(()),
        ResultStatus::Failed { message, .. } => Err((ErrorCode::BadInput, format!("upstream result sheet `{context_id}` failed: {message}"))),
        ResultStatus::Dirty => Err((ErrorCode::BadInput, format!("upstream result sheet `{context_id}` is not up to date"))),
        ResultStatus::Imported | ResultStatus::ImportedStale => Err((
            ErrorCode::BadInput,
            format!("upstream result sheet `{context_id}` is an imported snapshot and cannot supply computed inputs or hooks"),
        )),
    }
}

pub(crate) fn resolve_source_table<'a>(doc: &'a ProjectDocument, source_id: &SheetId) -> Result<&'a DataSheet, (ErrorCode, String)> {
    if let Some(ds) = doc.data_sheet(source_id) {
        return Ok(ds);
    }
    let Some(res) = doc.result_sheet(source_id) else {
        return Err((ErrorCode::NotFound, format!("source sheet `{source_id}` not found")));
    };
    check_upstream_result_status(res, source_id)?;
    res.analyzable_data.as_ref().ok_or_else(|| (ErrorCode::NotFound, format!("upstream result sheet `{source_id}` has no analyzable table")))
}

fn walk_origin_info_sheet_id<'a>(doc: &'a ProjectDocument, start_id: &SheetId) -> Option<&'a SheetId> {
    let mut cursor = start_id;
    let mut seen: HashSet<&SheetId> = HashSet::new();
    while seen.insert(cursor) {
        if let Some(ds) = doc.data_sheet(cursor) {
            if let Some(ref id) = ds.info_sheet_id
                && doc.info_sheet(id).is_some()
            {
                return Some(id);
            }
            break;
        }
        if let Some(res) = doc.result_sheet(cursor) {
            let Some(next) = res.analysis.source_sheet_id.as_ref() else {
                break;
            };
            cursor = next;
        } else {
            break;
        }
    }
    None
}

/// Find the Info sheet inherited by an analysis, including sources produced by another result.
pub fn resolve_origin_info_sheet_id<'a>(doc: &'a ProjectDocument, source_ds: &'a DataSheet, analysis: &AnalysisSpec) -> Option<&'a SheetId> {
    if let Some(ref id) = source_ds.info_sheet_id
        && doc.info_sheet(id).is_some()
    {
        return Some(id);
    }

    // Walk back through chained ResultSheets if `source_ds` came from `analyzable_data`.
    analysis.source_sheet_id.as_ref().and_then(|src| walk_origin_info_sheet_id(doc, src))
}

pub(crate) fn validate_info_constant_hooks(
    doc: &ProjectDocument,
    analysis: &AnalysisSpec,
    primary_info_id: Option<&SheetId>,
) -> Result<(), (ErrorCode, String)> {
    for hook in analysis.kind.hooked_sources() {
        if let HookSource::InfoConstant { info_sheet_id, constant_name } = hook {
            let target_id = info_sheet_id.as_ref().or(primary_info_id);
            match target_id {
                None => {
                    return Err((
                        ErrorCode::BadInput,
                        format!(
                            "info constant hook `{constant_name}` requires a bound Info sheet on source sheet `{}`",
                            analysis.source_sheet_id.as_ref().map_or("<none>", SheetId::as_str)
                        ),
                    ));
                }
                Some(iid) if doc.info_sheet(iid).is_none() => {
                    return Err((ErrorCode::NotFound, format!("referenced Info sheet `{iid}` for constant `{constant_name}` was not found")));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Recompute a single result sheet by [`SheetId`] in place (used by the L5 Monte Carlo engine).
pub(crate) fn recompute_result_sheet_by_id(doc: &mut ProjectDocument, id: &SheetId, cancelled: Option<&AtomicBool>) -> Result<bool, EngineError> {
    let Some(res_idx) = doc.result_sheets.iter().position(|rs| rs.id == *id) else {
        return Ok(false);
    };
    let empty = HashSet::new();
    recompute_result_sheet(doc, res_idx, None, &empty, &empty, cancelled).map(|outcome| matches!(outcome, RecomputeOutcome::Updated))
}

fn analysis_uses_stale_upstream(analysis: &AnalysisSpec, stale_upstream: &HashSet<SheetId>) -> bool {
    if stale_upstream.is_empty() {
        return false;
    }
    if analysis.source_sheet_id.as_ref().is_some_and(|id| stale_upstream.contains(id)) {
        return true;
    }
    analysis.kind.hooked_sources().into_iter().any(|hook| match hook {
        HookSource::ResultScalar { result_sheet_id, .. } => stale_upstream.contains(&result_sheet_id),
        HookSource::InfoConstant { info_sheet_id: Some(iid), .. } => stale_upstream.contains(&iid),
        HookSource::InfoConstant { info_sheet_id: None, .. } | HookSource::ColumnTitleValue { .. } => false,
    })
}

fn recompute_result_sheet(
    doc: &mut ProjectDocument,
    res_idx: usize,
    upstream_edit_closure: Option<&HashSet<SheetId>>,
    mutated_upstream: &HashSet<SheetId>,
    stale_upstream: &HashSet<SheetId>,
    cancelled: Option<&AtomicBool>,
) -> Result<RecomputeOutcome, EngineError> {
    check_recalc_cancelled(cancelled)?;
    let Some(existing) = doc.result_sheets.get(res_idx) else {
        return Ok(RecomputeOutcome::Failed);
    };

    // Handle preserved imported snapshots BEFORE resolving any upstream source table so deleted or
    // edited sources transition cleanly to `ImportedStale` without wiping tabs or becoming `Failed`.
    let desc = descriptor_for_kind(&existing.analysis.kind);
    if desc.recompute_strategy == AnalysisRecomputeStrategy::PreserveSnapshot || existing.is_imported() {
        let should_mark_stale = match existing.analysis.source_sheet_id.as_ref() {
            None => false,
            Some(src_id) => {
                let source_exists = doc.data_sheet(src_id).is_some() || doc.result_sheet(src_id).is_some();
                if !source_exists || stale_upstream.contains(src_id) {
                    true
                } else {
                    let edited_by_seed = upstream_edit_closure.is_some_and(|closure| closure.contains(src_id));
                    let mutated_in_pass = mutated_upstream.contains(src_id);
                    edited_by_seed || mutated_in_pass
                }
            }
        };
        let needs_status_update = should_mark_stale && existing.status != ResultStatus::ImportedStale;
        if needs_status_update {
            if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                target.status = ResultStatus::ImportedStale;
            }
            return Ok(RecomputeOutcome::Updated);
        }
        return Ok(RecomputeOutcome::Unchanged);
    }

    if analysis_uses_stale_upstream(&existing.analysis, stale_upstream) {
        if let Some(target) = doc.result_sheets.get_mut(res_idx) {
            target.status = ResultStatus::Dirty;
        }
        return Ok(RecomputeOutcome::Stale);
    }

    let Some(source_id) = existing.analysis.source_sheet_id.as_ref() else {
        if let Some(target) = doc.result_sheets.get_mut(res_idx) {
            clear_failed_result_sheet(target, ErrorCode::BadInput, String::from("analysis is missing required source_sheet_id"));
        }
        return Ok(RecomputeOutcome::Failed);
    };
    let source_ds = match resolve_source_table(doc, source_id) {
        Ok(ds) => ds,
        Err((code, message)) => {
            if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                clear_failed_result_sheet(target, code, message);
            }
            return Ok(RecomputeOutcome::Failed);
        }
    };
    for hook in existing.analysis.kind.hooked_sources() {
        if let HookSource::ResultScalar { result_sheet_id, .. } = hook
            && let Some(res) = doc.result_sheet(&result_sheet_id)
            && let Err((code, message)) = check_upstream_result_status(res, &result_sheet_id)
        {
            if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                clear_failed_result_sheet(target, code, message);
            }
            return Ok(RecomputeOutcome::Failed);
        }
    }

    check_recalc_cancelled(cancelled)?;
    let output: Result<ResultSheet, (ErrorCode, String)> = match desc.recompute_strategy {
        AnalysisRecomputeStrategy::PreserveSnapshot => {
            return Ok(RecomputeOutcome::Unchanged);
        }
        AnalysisRecomputeStrategy::Transform => {
            let primary_info_id = resolve_origin_info_sheet_id(doc, source_ds, &existing.analysis);
            if let Err(err) = validate_info_constant_hooks(doc, &existing.analysis, primary_info_id) {
                Err(err)
            } else {
                let info_opt = primary_info_id.and_then(|id| doc.info_sheet(id));
                let has_explicit_info_hook =
                    existing.analysis.kind.hooked_sources().iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: Some(_), .. }));
                let ctx = TransformContext {
                    info_sheet: info_opt,
                    info_sheets: if primary_info_id.is_some() || has_explicit_info_hook { &doc.info_sheets } else { &[] },
                    result_sheets: &doc.result_sheets,
                    data_sheets: &doc.data_sheets,
                    selected_data_sets: existing.analysis.selected_data_sets.clone(),
                    output_id: Some(existing.id.as_str().to_owned()),
                    output_title: Some(existing.title().to_owned()),
                };
                match execute_analysis_transform_cancellable(source_ds, &existing.analysis, &ctx, cancelled) {
                    Ok(rs) => Ok(rs),
                    Err(TransformError::Cancelled) => return Err(EngineError::from(TransformError::Cancelled)),
                    Err(err) => {
                        let mapped = EngineError::from(err);
                        Err((mapped.code, mapped.message))
                    }
                }
            }
        }
        AnalysisRecomputeStrategy::Fit => {
            let primary_info_id = resolve_origin_info_sheet_id(doc, source_ds, &existing.analysis);
            if let Err(err) = validate_info_constant_hooks(doc, &existing.analysis, primary_info_id) {
                Err(err)
            } else {
                let has_explicit_info_hook =
                    existing.analysis.kind.hooked_sources().iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: Some(_), .. }));
                let hooks = HookContext {
                    info_sheets: if primary_info_id.is_some() || has_explicit_info_hook { &doc.info_sheets } else { &[] },
                    result_sheets: &doc.result_sheets,
                    data_sheets: &doc.data_sheets,
                    primary_info_sheet_id: primary_info_id,
                    visited_sheets: HashSet::new(),
                };
                curvebook_fit::execute_analysis(&existing.analysis, source_ds, &hooks).map_err(|err| {
                    let mapped = EngineError::from(err);
                    (mapped.code, mapped.message)
                })
            }
        }
        AnalysisRecomputeStrategy::PowerWithInfoHooks => {
            if let AnalysisKind::PowerAnalysis(p_spec) = &existing.analysis.kind {
                resolve_power_analysis_with_info_hooks(doc, source_ds, existing, p_spec)
            } else {
                Err((ErrorCode::InternalError, format!("descriptor strategy mismatch: `{}` expected PowerAnalysis", desc.slug)))
            }
        }
        AnalysisRecomputeStrategy::Stats => {
            if !existing.analysis.kind.is_compatible_with(source_ds.kind()) {
                Err((
                    ErrorCode::BadInput,
                    format!(
                        "analysis `{}` is incompatible with {} table `{}`",
                        existing.analysis.effective_title(),
                        source_ds.kind().label(),
                        source_ds.id
                    ),
                ))
            } else {
                match curvebook_stats::run_analysis_cancellable(source_ds, &existing.analysis, cancelled) {
                    Ok(rs) => Ok(rs),
                    Err(curvebook_stats::CancellableStatsError::Cancelled) => {
                        return Err(EngineError::with_code(ErrorCode::Cancelled, "statistical analysis cancelled by caller").with_retryable(true));
                    }
                    Err(curvebook_stats::CancellableStatsError::Stats(err)) => {
                        let mapped = EngineError::from(err);
                        Err((mapped.code, mapped.message))
                    }
                }
            }
        }
        AnalysisRecomputeStrategy::MonteCarloEngine => match crate::monte_carlo::execute_monte_carlo_analysis(doc, existing, source_ds, cancelled) {
            Ok(rs) => Ok(rs),
            Err(crate::monte_carlo::MonteCarloExecError::Cancelled(err)) => return Err(err),
            Err(crate::monte_carlo::MonteCarloExecError::Domain(msg)) => Err((ErrorCode::SolverFailed, msg)),
        },
    };

    check_recalc_cancelled(cancelled)?;
    match output {
        Ok(mut computed) => {
            // Preserve `ResultStatus::Failed` emitted by solvers (e.g. unconverged/diverged
            // nonlinear fits) rather than overwriting to `UpToDate` (`AUD-13-04`).
            if let ResultStatus::Failed { code, message } = computed.status {
                let message = augment_xy_non_numeric_x_error(source_ds, code, message);
                computed.scalars.clear();
                computed.pairwise_comparisons.clear();
                computed.fitted_curves.clear();
                computed.bootstrap_distributions.clear();
                computed.analyzable_data = None;
                computed.eliminated_outliers.clear();
                computed.observation_accounting = None;
                computed.p_value_method = None;
                computed.status = ResultStatus::Failed { code, message: message.clone() };
                let Some(target) = doc.result_sheets.get_mut(res_idx) else {
                    return Ok(RecomputeOutcome::Failed);
                };
                if validate_result_sheet_finite(&computed, &target.id).is_ok() {
                    std::mem::swap(&mut computed.id, &mut target.id);
                    std::mem::swap(&mut computed.analysis, &mut target.analysis);
                    std::mem::swap(&mut computed.provenance, &mut target.provenance);
                    std::mem::swap(&mut computed.origin, &mut target.origin);
                    std::mem::swap(&mut computed.floating_notes, &mut target.floating_notes);
                    std::mem::swap(&mut computed.color_tag, &mut target.color_tag);
                    if !computed.analysis.show_significance_stars
                        && !matches!(computed.analysis.kind, AnalysisKind::ImportedSnapshot(_))
                        && !computed.is_imported()
                    {
                        clear_pvalue_stars(&mut computed);
                    }
                    *target = computed;
                } else {
                    clear_failed_result_sheet(target, code, message);
                }
                return Ok(RecomputeOutcome::Failed);
            }
            if let Err(reason) = validate_result_sheet_finite(&computed, &existing.id) {
                if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                    clear_failed_result_sheet(target, ErrorCode::SolverFailed, reason);
                }
                return Ok(RecomputeOutcome::Failed);
            }
            let is_pivot_select_and_transform = matches!(
                &existing.analysis.kind,
                AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::SelectAndTransform { roles: Some(roles), .. })
                    if !roles.is_empty()
            );
            if is_pivot_select_and_transform && computed.analyzable_data.is_some() {
                let before_and_id =
                    doc.result_sheets.get_mut(res_idx).and_then(|target| target.analyzable_data.take().map(|before| (target.id.clone(), before)));
                if let (Some((existing_id, before)), Some(after)) = (before_and_id, &computed.analyzable_data) {
                    crate::cmd::table::convert::remap_pivot_dataset_order(doc, &existing_id, &before, after);
                }
            }
            let Some(target) = doc.result_sheets.get_mut(res_idx) else {
                return Ok(RecomputeOutcome::Failed);
            };
            std::mem::swap(&mut computed.id, &mut target.id);
            std::mem::swap(&mut computed.analysis, &mut target.analysis);
            std::mem::swap(&mut computed.provenance, &mut target.provenance);
            std::mem::swap(&mut computed.origin, &mut target.origin);
            std::mem::swap(&mut computed.floating_notes, &mut target.floating_notes);
            std::mem::swap(&mut computed.color_tag, &mut target.color_tag);
            if !computed.analysis.show_significance_stars
                && !matches!(computed.analysis.kind, AnalysisKind::ImportedSnapshot(_))
                && !computed.is_imported()
            {
                clear_pvalue_stars(&mut computed);
            }
            if let AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::CoxProportionalHazards { tie_method, .. }) = &computed.analysis.kind {
                let (tie_label, tie_desc) = match tie_method {
                    curvebook_doc::CoxTieMethod::Efron => ("Efron", "Efron approximation"),
                    curvebook_doc::CoxTieMethod::Breslow => ("Breslow", "Breslow approximation"),
                    curvebook_doc::CoxTieMethod::Exact => ("Exact", "Exact discrete conditional partial likelihood"),
                };
                if let Some(tab) = computed.tabs.iter_mut().find(|t| t.id == "cox-ph") {
                    tab.footnotes.push(format!("Tie handling method: {tie_label}."));
                }
                computed.checklist.push(curvebook_doc::ChecklistItem {
                    assumption: String::from("Cox tie handling"),
                    status: curvebook_doc::ChecklistStatus::Info,
                    diagnostic_metric: Some(format!("tie_method = {tie_label}")),
                    explanation: format!("Partial likelihood ties handled via {tie_desc}."),
                    remediation: None,
                });
            }
            computed.status = ResultStatus::UpToDate;
            *target = computed;
            Ok(RecomputeOutcome::Updated)
        }
        Err((code, message)) => {
            let message = augment_xy_non_numeric_x_error(source_ds, code, message);
            if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                clear_failed_result_sheet(target, code, message);
            }
            Ok(RecomputeOutcome::Failed)
        }
    }
}

fn clear_pvalue_stars(result: &mut ResultSheet) {
    for tab in &mut result.tabs {
        for row in &mut tab.rows {
            for cell in row {
                if let ResultCell::PValue { stars, .. } = cell {
                    stars.clear();
                }
            }
        }
    }
}

fn count_non_numeric_xy_x_cells(ds: &DataSheet) -> usize {
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return 0;
    };
    xy.x_cells
        .iter()
        .filter(|row| {
            row.iter().any(|cell| {
                !cell.excluded
                    && match &cell.value {
                        curvebook_doc::CellValue::Text(s) => !s.trim().is_empty(),
                        _ => false,
                    }
            })
        })
        .count()
}

fn augment_xy_non_numeric_x_error(ds: &DataSheet, code: ErrorCode, message: String) -> String {
    if !matches!(ds.archetype, TableArchetype::Xy(_)) || message.contains("X must be numeric") {
        return message;
    }
    let non_numeric_x = count_non_numeric_xy_x_cells(ds);
    if non_numeric_x == 0 {
        return message;
    }
    if code == ErrorCode::InsufficientData
        || message.contains("requires at least")
        || message.contains("zero active")
        || message.contains("fewer than")
    {
        format!("{message} ({non_numeric_x} non-numeric X cell(s) ignored; X must be numeric)")
    } else {
        message
    }
}

fn lookup_power_info_constant_f64<'a>(info: &curvebook_doc::InfoSheet, names: &[&'a str]) -> Result<Option<(&'a str, f64)>, String> {
    for &name in names {
        let Some(entry) = info.get_constant(name) else {
            continue;
        };
        match &entry.value {
            curvebook_doc::ConstantValue::Empty => return Ok(None),
            curvebook_doc::ConstantValue::Number(v) => {
                if v.is_finite() {
                    return Ok(Some((name, *v)));
                }
                return Err(format!("hooked Info constant `{name}` must be a finite number (got {v})"));
            }
            curvebook_doc::ConstantValue::Text(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    return Ok(None);
                }
                let parsed = trimmed
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("hooked Info constant `{name}` (`{s}`) is not a finite number"))?;
                return Ok(Some((name, parsed)));
            }
            curvebook_doc::ConstantValue::Date(s) => {
                return Err(format!("hooked Info constant `{name}` has date value `{s}`, expected a finite number"));
            }
        }
    }
    Ok(None)
}

fn resolve_power_analysis_with_info_hooks(
    doc: &ProjectDocument,
    source_ds: &DataSheet,
    existing: &ResultSheet,
    base: &curvebook_doc::PowerAnalysisSpec,
) -> Result<ResultSheet, (ErrorCode, String)> {
    let mut patched = base.clone();
    let info_opt = match base.info_sheet_id.as_ref() {
        Some(id) => Some(doc.info_sheet(id).ok_or_else(|| (ErrorCode::NotFound, format!("referenced Info sheet `{id}` not found")))?),
        None => None,
    };
    if let Some(info) = info_opt {
        if let Some((name, alpha)) = lookup_power_info_constant_f64(info, &["Alpha", "alpha"]).map_err(|msg| (ErrorCode::BadInput, msg))? {
            if !(alpha > 0.0 && alpha < 1.0) {
                return Err((ErrorCode::BadInput, format!("hooked Info constant `{name}` ({alpha}) must lie strictly in (0, 1)")));
            }
            patched.alpha = alpha;
        }
        if patched.solve_target != curvebook_doc::PowerSolveTarget::Power
            && let Some((name, target_power)) =
                lookup_power_info_constant_f64(info, &["Target Power", "target_power", "Target power"]).map_err(|msg| (ErrorCode::BadInput, msg))?
        {
            if !(target_power > 0.0 && target_power < 1.0) {
                return Err((ErrorCode::BadInput, format!("hooked Info constant `{name}` ({target_power}) must lie strictly in (0, 1)")));
            }
            patched.target_power = Some(target_power);
        }
        if patched.solve_target != curvebook_doc::PowerSolveTarget::DetectableEffect
            && let Some((_, eff)) =
                lookup_power_info_constant_f64(info, &["Effect Size", "effect_size", "Effect size"]).map_err(|msg| (ErrorCode::BadInput, msg))?
        {
            let matches_rich_baseline = match &base.effect {
                curvebook_doc::PowerEffectSpec::Standardized(_) | curvebook_doc::PowerEffectSpec::Unspecified => false,
                _ => curvebook_stats::power::solve_power(&curvebook_stats::power::power_request_from_doc_spec(base))
                    .ok()
                    .is_some_and(|r| (eff - r.effect_size).abs() <= 1e-12 * r.effect_size.abs().max(1.0)),
            };
            if !matches_rich_baseline {
                patched.effect = curvebook_doc::PowerEffectSpec::Standardized(eff);
            }
        }
        if patched.solve_target != curvebook_doc::PowerSolveTarget::SampleSize {
            if let Some((name, n1)) =
                lookup_power_info_constant_f64(info, &["N per group", "sample_size", "n1"]).map_err(|msg| (ErrorCode::BadInput, msg))?
            {
                if n1 <= 0.0 {
                    return Err((ErrorCode::BadInput, format!("hooked Info constant `{name}` ({n1}) must be strictly positive")));
                }
                if base.sample_size.is_none_or(|prev| (n1 - prev).abs() > 1e-12 * prev.abs().max(1.0)) {
                    patched.sample_size = Some(n1);
                }
            }
            if let Some((name, n2)) =
                lookup_power_info_constant_f64(info, &["N group 2", "sample_size_group2", "n2"]).map_err(|msg| (ErrorCode::BadInput, msg))?
            {
                if n2 <= 0.0 {
                    return Err((ErrorCode::BadInput, format!("hooked Info constant `{name}` ({n2}) must be strictly positive")));
                }
                if base.sample_size_group2.is_none_or(|prev| (n2 - prev).abs() > 1e-12 * prev.abs().max(1.0)) {
                    patched.sample_size_group2 = Some(n2);
                }
            }
            if let Some((name, events)) =
                lookup_power_info_constant_f64(info, &["Target Events", "target_events", "Events"]).map_err(|msg| (ErrorCode::BadInput, msg))?
            {
                if events <= 0.0 {
                    return Err((ErrorCode::BadInput, format!("hooked Info constant `{name}` ({events}) must be strictly positive")));
                }
                patched.target_events = Some(events);
            }
        }
        if let Some((name, p1)) =
            lookup_power_info_constant_f64(info, &["Event Prob Group 1", "event_prob_group1"]).map_err(|msg| (ErrorCode::BadInput, msg))?
        {
            if !(p1 > 0.0 && p1 <= 1.0) {
                return Err((ErrorCode::BadInput, format!("hooked Info constant `{name}` ({p1}) must lie in (0, 1]")));
            }
            patched.event_prob_group1 = Some(p1);
        }
        if let Some((name, p2)) =
            lookup_power_info_constant_f64(info, &["Event Prob Group 2", "event_prob_group2"]).map_err(|msg| (ErrorCode::BadInput, msg))?
        {
            if !(p2 > 0.0 && p2 <= 1.0) {
                return Err((ErrorCode::BadInput, format!("hooked Info constant `{name}` ({p2}) must lie in (0, 1]")));
            }
            patched.event_prob_group2 = Some(p2);
        }
    }
    let mut patched_spec = existing.analysis.clone();
    patched_spec.kind = AnalysisKind::PowerAnalysis(patched);
    curvebook_stats::run_analysis(source_ds, &patched_spec).map_err(|err| {
        let mapped = EngineError::from(err);
        (mapped.code, mapped.message)
    })
}

fn validate_result_sheet_finite(res: &ResultSheet, sheet_id: &SheetId) -> Result<(), String> {
    for (idx, scalar) in res.scalars.iter().enumerate() {
        if !scalar.value.is_finite() {
            return Err(format!("result sheet `{sheet_id}` produced non-finite value in scalar `{}` (index {idx}): {}", scalar.key, scalar.value));
        }
    }
    for (tab_idx, tab) in res.tabs.iter().enumerate() {
        for (r, row) in tab.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if !result_cell_is_finite(cell) {
                    return Err(format!("result sheet `{sheet_id}` produced non-finite value at tab[{tab_idx}].rows[{r}][{c}]"));
                }
            }
        }
    }
    for (idx, cmp) in res.pairwise_comparisons.iter().enumerate() {
        if cmp.estimate_diff.is_some_and(|v| !v.is_finite()) || !cmp.raw_p_or_q.is_finite() {
            return Err(format!("result sheet `{sheet_id}` produced non-finite value at pairwise_comparisons[{idx}]"));
        }
    }
    for (c_idx, curve) in res.fitted_curves.iter().enumerate() {
        for (p_idx, pt) in curve.points.iter().enumerate() {
            if [Some(pt.x), Some(pt.y), pt.ci_lower, pt.ci_upper, pt.pred_lower, pt.pred_upper].into_iter().flatten().any(|v| !v.is_finite()) {
                return Err(format!("result sheet `{sheet_id}` produced non-finite value at fitted_curves[{c_idx}].points[{p_idx}]"));
            }
        }
    }
    for (idx, detail) in res.cell_details.iter().enumerate() {
        if detail.raw_value.is_some_and(|v| !v.is_finite()) {
            return Err(format!("result sheet `{sheet_id}` produced non-finite value at cell_details[{idx}]"));
        }
    }
    if let Some(ref data) = res.analyzable_data
        && let Some(loc) = first_non_finite_data_location(data)
    {
        return Err(format!("result sheet `{sheet_id}` produced non-finite value in analyzable_data.{loc}"));
    }
    Ok(())
}

fn result_cell_is_finite(cell: &ResultCell) -> bool {
    match cell {
        ResultCell::Number { value, .. } => value.is_finite(),
        ResultCell::PValue { raw, .. } => raw.is_finite(),
        ResultCell::ConfidenceInterval { lower, upper } => ci_bound_is_finite(*lower) && ci_bound_is_finite(*upper),
        ResultCell::Empty | ResultCell::Integer(_) | ResultCell::Text(_) | ResultCell::Boolean(_) => true,
    }
}

const fn ci_bound_is_finite(bound: CiBound) -> bool {
    match bound {
        CiBound::Finite(v) => v.is_finite(),
        CiBound::Open | CiBound::Unavailable => true,
    }
}

fn first_non_finite_data_location(data: &DataSheet) -> Option<String> {
    match &data.archetype {
        TableArchetype::Xy(t) => {
            if let XColumnMode::GeneratedSequence { start, step, .. } = t.x_mode
                && (!start.is_finite() || !step.is_finite())
            {
                return Some(String::from("x_mode"));
            }
            first_non_finite_rows(&t.x_cells, "x_cells").or_else(|| first_non_finite_columns(&t.data_sets, "data_sets"))
        }
        TableArchetype::Column(t) => first_non_finite_columns(&t.data_sets, "data_sets"),
        TableArchetype::Grouped(t) => first_non_finite_columns(&t.data_sets, "data_sets"),
        TableArchetype::Contingency(t) => first_non_finite_columns(&t.data_sets, "data_sets"),
        TableArchetype::PartsOfWhole(t) => first_non_finite_columns(&t.data_sets, "data_sets"),
        TableArchetype::Survival(t) => first_non_finite_1d(&t.times, "times").or_else(|| first_non_finite_columns(&t.cohorts, "cohorts")),
        TableArchetype::MultipleVariables(t) => {
            for (v_idx, var) in t.variables.iter().enumerate() {
                if let Some(loc) = first_non_finite_1d(&var.cells, &format!("variables[{v_idx}]")) {
                    return Some(loc);
                }
            }
            None
        }
        TableArchetype::Nested(t) => {
            for (g_idx, grp) in t.groups.iter().enumerate() {
                if let Some(loc) = first_non_finite_rows(&grp.cells, &format!("groups[{g_idx}]")) {
                    return Some(loc);
                }
            }
            None
        }
    }
}

fn first_non_finite_columns(cols: &[DataSetColumn], prefix: &str) -> Option<String> {
    for (c_idx, col) in cols.iter().enumerate() {
        if let Some(loc) = first_non_finite_rows(&col.cells, &format!("{prefix}[{c_idx}]")) {
            return Some(loc);
        }
    }
    None
}

fn first_non_finite_rows(rows: &[Vec<Cell>], prefix: &str) -> Option<String> {
    for (r_idx, row) in rows.iter().enumerate() {
        for (s_idx, cell) in row.iter().enumerate() {
            if matches!(cell.value, CellValue::Number(v) if !v.is_finite()) {
                return Some(format!("{prefix}[{r_idx}][{s_idx}]"));
            }
        }
    }
    None
}

fn first_non_finite_1d(cells: &[Cell], prefix: &str) -> Option<String> {
    for (r_idx, cell) in cells.iter().enumerate() {
        if matches!(cell.value, CellValue::Number(v) if !v.is_finite()) {
            return Some(format!("{prefix}[{r_idx}]"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, ResultSheet, TableArchetype,
        TransformAnalysisSpec,
    };

    use super::*;

    #[test]
    fn self_cycle_on_result_sheet_is_rejected_without_corrupting_doc() {
        let mut doc = ProjectDocument::new("self-cycle-test").expect("doc");
        let tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col table");
        let ds = DataSheet::new("data-1", "Data", TableArchetype::Column(tbl)).expect("data sheet");
        doc.data_sheets.push(ds);

        let analysis =
            AnalysisSpec::new("res-1", "res-1", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }))
                .expect("analysis spec");
        let mut res = ResultSheet::new(analysis).expect("result sheet");
        let out_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("out table");
        res.analyzable_data = Some(DataSheet::new("res-1-out", "Out", TableArchetype::Column(out_tbl)).expect("out"));
        doc.result_sheets.push(res);

        let before = doc.clone();
        let err = recalculate_project(&mut doc).expect_err("self-cycle must fail");
        assert!(err.to_string().contains("self-referential"));
        assert_eq!(doc.result_sheets.len(), before.result_sheets.len());
        assert_eq!(doc.result_sheets[0].status, before.result_sheets[0].status);
    }

    #[test]
    fn empty_unlinked_data_sheet_counts_zero_and_recalc_report_tracks_order() {
        let mut doc = ProjectDocument::new("report-test").expect("doc");
        let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col table");
        tbl.data_sets[0].cells[0][0] = Cell::number(4.0);
        let ds = DataSheet::new("data-1", "Data", TableArchetype::Column(tbl)).expect("ds");
        doc.data_sheets.push(ds);

        let report = recalculate_project_with_report(&mut doc).expect("recalc succeeds");
        assert_eq!(report.evaluated_order, vec![SheetId::new("data-1")]);
        assert!(report.updated_data_sheets.is_empty());
        assert_eq!(report.total_updated(), 0);
    }

    #[test]
    fn validate_result_sheet_finite_rejects_non_finite_outputs() {
        use curvebook_doc::{
            CiBound, CurveSamplePoint, FittedCurveOverlay, LinearRegressionSpec, PairwiseComparisonRecord, ResultCell, ResultScalarEntry, ResultTab,
            ResultTabKind, SequenceProgression, XColumnMode, XyTable,
        };

        let make_base = || -> ResultSheet {
            let spec = AnalysisSpec::new("res-nf", "data-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("spec");
            ResultSheet::new(spec).expect("res")
        };
        let id = SheetId::new("res-nf");

        assert!(validate_result_sheet_finite(&make_base(), &id).is_ok());

        let mut r_scalar = make_base();
        r_scalar.scalars.push(ResultScalarEntry { key: String::from("Slope"), data_set_index: None, value: f64::NAN, units: None });
        assert!(validate_result_sheet_finite(&r_scalar, &id).is_err());

        let mut r_tab = make_base();
        r_tab.tabs.push(ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("CI")],
            row_labels: vec![String::from("Top")],
            rows: vec![vec![ResultCell::ConfidenceInterval { lower: CiBound::Finite(f64::NEG_INFINITY), upper: CiBound::Open }]],
            footnotes: Vec::new(),
        });
        assert!(validate_result_sheet_finite(&r_tab, &id).is_err());

        let mut r_cmp = make_base();
        r_cmp.pairwise_comparisons.push(PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("A"),
            label_b: String::from("B"),
            estimate_diff: Some(f64::INFINITY),
            raw_p_or_q: 0.05,
            is_fdr_q: false,
            significant: true,
        });
        assert!(validate_result_sheet_finite(&r_cmp, &id).is_err());

        let mut r_curve = make_base();
        r_curve.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("ba"),
            converged: true,
            ambiguous: false,
            points: vec![CurveSamplePoint { x: 1.0, y: f64::INFINITY, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }],
        });
        assert!(validate_result_sheet_finite(&r_curve, &id).is_err());

        let mut r_data = make_base();
        let mut xy = XyTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 1).expect("xy");
        xy.x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: f64::NAN, progression: SequenceProgression::Arithmetic };
        r_data.analyzable_data = Some(DataSheet::new("res-nf-out", "Out", TableArchetype::Xy(xy)).expect("ds"));
        assert!(validate_result_sheet_finite(&r_data, &id).is_err());

        let note =
            curvebook_doc::FloatingNote::new("note-keep", curvebook_doc::RectPt::new(10.0, 10.0, 120.0, 40.0), "Keep across transient failure");
        r_curve.floating_notes.push(note.clone());
        clear_failed_result_sheet(&mut r_curve, ErrorCode::SolverFailed, String::from("non-finite"));
        assert!(matches!(r_curve.status, ResultStatus::Failed { code: ErrorCode::SolverFailed, .. }));
        assert!(r_curve.fitted_curves.is_empty());
        assert!(r_curve.scalars.is_empty());
        assert!(r_curve.tabs.is_empty());
        assert!(r_curve.analyzable_data.is_none());
        assert_eq!(r_curve.floating_notes, vec![note]);
    }

    #[test]
    fn recompute_result_sheet_routes_all_descriptor_strategies() {
        use curvebook_doc::{
            DescriptiveSpec, LinearRegressionSpec, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget, PowerTestFamily, SubcolumnMode, XyTable,
        };

        let mut doc = ProjectDocument::new("descriptor-routing-test").expect("doc");

        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).expect("xy");
        for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0), (4.0, 8.0)].into_iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(x);
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("xy ds")).expect("add xy");

        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4).expect("col");
        for (r, y) in [10.0, 12.0, 14.0, 16.0].into_iter().enumerate() {
            col.data_sets[0].cells[r][0] = Cell::number(y);
        }
        doc.add_data_sheet(DataSheet::new("col-1", "Column", TableArchetype::Column(col)).expect("col ds")).expect("add col");

        // Transform strategy
        let tr_spec =
            AnalysisSpec::new("res-tr", "col-1", AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: true }))
                .expect("tr spec");
        doc.add_result_sheet(ResultSheet::new(tr_spec).expect("tr res")).expect("add tr");

        // Fit strategy
        let fit_spec = AnalysisSpec::new("res-fit", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("fit spec");
        doc.add_result_sheet(ResultSheet::new(fit_spec).expect("fit res")).expect("add fit");

        // Stats strategy
        let stats_spec = AnalysisSpec::new("res-stats", "col-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("stats spec");
        doc.add_result_sheet(ResultSheet::new(stats_spec).expect("stats res")).expect("add stats");

        // PowerWithInfoHooks strategy
        let pwr = PowerAnalysisSpec {
            family: PowerTestFamily::OneSampleT,
            solve_target: PowerSolveTarget::SampleSize,
            effect: PowerEffectSpec::Standardized(0.8),
            ..PowerAnalysisSpec::default()
        };
        let pwr_spec = AnalysisSpec::new("res-pwr", "col-1", AnalysisKind::PowerAnalysis(pwr)).expect("pwr spec");
        doc.add_result_sheet(ResultSheet::new(pwr_spec).expect("pwr res")).expect("add pwr");

        let report = recalculate_project_with_report(&mut doc).expect("recalc succeeds");
        assert!(report.failed_result_sheets.is_empty());
        assert_eq!(report.updated_result_sheets.len(), 4);
        for id in ["res-tr", "res-fit", "res-stats", "res-pwr"] {
            let rs = doc.result_sheet(&SheetId::new(id)).expect("result sheet present");
            assert_eq!(rs.status, ResultStatus::UpToDate, "{id} should be UpToDate");
        }
    }

    #[test]
    fn topological_order_with_dependents_tracks_deleted_upstream_seeds_and_detects_cycles() {
        use curvebook_doc::DescriptiveSpec;

        let mut doc = ProjectDocument::default();
        // Result sheet referencing a deleted/missing upstream sheet ID `deleted-ds`.
        let orphan_spec = AnalysisSpec::new("res-orphan", "deleted-ds", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
        doc.add_result_sheet(ResultSheet::new(orphan_spec).expect("res")).expect("add res");

        let (order, dependents) = topological_order_with_dependents(&doc).expect("acyclic");
        assert_eq!(order, vec![SheetId::new("res-orphan")]);
        assert!(
            dependents.get(&SheetId::new("deleted-ds")).is_some_and(|children| children.contains(&SheetId::new("res-orphan"))),
            "dependents map must retain edges from deleted upstream IDs for dirty-closure propagation"
        );
        let dirty = compute_dirty_closure(&doc, &order, &dependents, &[SheetId::new("deleted-ds")], None);
        assert!(dirty.contains(&SheetId::new("res-orphan")));

        // Mutual cycle between two result sheets must still be rejected by Kahn's check alone.
        let mut cyc_doc = ProjectDocument::default();
        let mut spec_a = AnalysisSpec::new("res-a", "res-b", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec a");
        spec_a.source_sheet_id = Some(SheetId::new("res-b"));
        let mut spec_b = AnalysisSpec::new("res-b", "res-a", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec b");
        spec_b.source_sheet_id = Some(SheetId::new("res-a"));
        cyc_doc.add_result_sheet(ResultSheet::new(spec_a).expect("ra")).expect("add ra");
        cyc_doc.add_result_sheet(ResultSheet::new(spec_b).expect("rb")).expect("add rb");
        let err = topological_order(&cyc_doc).expect_err("mutual cycle must fail");
        assert_eq!(err.code, ErrorCode::CycleDetected);
    }
}
