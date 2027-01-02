//! Scoped topological recalculation of data sheets and analytical result sheets.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::AtomicBool;

use curvebook_doc::analysis::{AnalysisRecomputeStrategy, descriptor_for_kind};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellValue, CiBound, DataSetColumn, DataSheet, ErrorCode, HookSource, MAX_PROJECT_CELL_TEXT_BYTES,
    ProjectDocument, ResultCell, ResultSheet, ResultStatus, SheetId, TableArchetype, XColumnMode,
};
use curvebook_fit::HookContext;
use curvebook_transform::{
    FormulaEvalBudget, MAX_FORMULA_ROW_OPS, TransformContext, TransformError, evaluate_data_sheet_calculated_variables_with_budget,
    execute_analysis_transform_cancellable,
};

use super::error_context::{enrich_fit_error, enrich_solver_failed_message, enrich_stats_error, enrich_transform_error};
use super::fingerprint::{RecalcFingerprintCache, compute_result_input_fingerprint};
use super::links::{data_sheet_has_stale_cached_links, refresh_data_sheet_links};
use super::topo::{DependentsMap, topological_order_with_dependents};
use super::{ExternalLinkRefreshContext, RecalcReport, check_recalc_cancelled, data_sheet_has_calculated_variables};
use crate::EngineError;

/// Return indices into `doc.result_sheets` that fall inside the dirty closure of `seeds`.
pub(crate) fn affected_result_sheet_indices(doc: &ProjectDocument, seeds: &[SheetId]) -> Result<Vec<usize>, EngineError> {
    let (order, dependents) = topological_order_with_dependents(doc)?;
    let dirty = compute_dirty_closure(doc, &order, &dependents, seeds, None);
    Ok(doc.result_sheets.iter().enumerate().filter(|(_, rs)| dirty.contains(&rs.id)).map(|(idx, _)| idx).collect())
}

#[derive(Default)]
pub(super) struct RecalcSeedHints<'a> {
    pub(super) already_evaluated_formula_seed: Option<&'a SheetId>,
    pub(super) force_refresh_links_seed: Option<&'a SheetId>,
    pub(super) fingerprint_cache: Option<&'a mut RecalcFingerprintCache>,
}

pub(super) fn recalculate_project_scoped(
    doc: &mut ProjectDocument,
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    dirty_seeds: Option<&[SheetId]>,
    cancelled: Option<&AtomicBool>,
    caller_handles_rollback: bool,
) -> Result<(RecalcReport, usize), EngineError> {
    recalculate_project_scoped_with_hints(doc, external_links, dirty_seeds, cancelled, caller_handles_rollback, RecalcSeedHints::default())
}

pub(super) fn recalculate_project_scoped_with_hints(
    doc: &mut ProjectDocument,
    external_links: Option<ExternalLinkRefreshContext<'_>>,
    dirty_seeds: Option<&[SheetId]>,
    cancelled: Option<&AtomicBool>,
    caller_handles_rollback: bool,
    hints: RecalcSeedHints<'_>,
) -> Result<(RecalcReport, usize), EngineError> {
    check_recalc_cancelled(cancelled)?;
    let (order, dependents) = topological_order_with_dependents(doc)?;
    let dirty_closure = dirty_seeds.map(|seeds| compute_dirty_closure(doc, &order, &dependents, seeds, external_links));
    let in_scope = |sheet_id: &SheetId| dirty_closure.as_ref().is_none_or(|dirty| dirty.contains(sheet_id));
    let snapshot_result_ids: HashSet<SheetId> = doc
        .result_sheets
        .iter()
        .filter(|rs| {
            in_scope(&rs.id)
                && (rs.frozen
                    || (rs.status != ResultStatus::ImportedStale
                        && (rs.is_imported()
                            || descriptor_for_kind(&rs.analysis.kind).recompute_strategy == AnalysisRecomputeStrategy::PreserveSnapshot)))
        })
        .map(|rs| rs.id.clone())
        .collect();
    let imported_direct_sources: HashSet<SheetId> = snapshot_result_ids.iter().flat_map(|id| doc.upstream_dependencies(id)).collect();
    let upstream_edit_closure =
        (!snapshot_result_ids.is_empty()).then(|| dirty_seeds.map(|seeds| compute_seed_closure(doc, &dependents, seeds))).flatten();

    // Only dirty unfrozen data sheets with links or calculated variables can mutate data or fail.
    // Also stage a lightweight working clone when cancellation could abort mid-pass across multiple
    // in-scope result sheets so direct DAG callers observe atomic rollback on cancellation.
    let has_fallible_dirty_ds =
        doc.data_sheets.iter().any(|ds| in_scope(&ds.id) && !ds.frozen && (!ds.linked_regions.is_empty() || data_sheet_has_calculated_variables(ds)));
    let multi_result_cancellable = cancelled.is_some() && doc.result_sheets.iter().filter(|rs| in_scope(&rs.id)).take(2).count() > 1;

    let already_evaluated_formula_seed = hints.already_evaluated_formula_seed;
    let force_refresh_links_seed = hints.force_refresh_links_seed;
    let fingerprint_cache = hints.fingerprint_cache;

    let run_pass = |working: &mut ProjectDocument,
                    allow_fallible_ds: bool,
                    mut pass_cache: Option<&mut RecalcFingerprintCache>|
     -> Result<(RecalcReport, usize), EngineError> {
        let mut report = RecalcReport { evaluated_order: order.clone(), ..RecalcReport::default() };
        let mut refreshed_links = 0usize;
        let mut mutated_upstream: HashSet<SheetId> = HashSet::new();
        let mut stale_upstream: HashSet<SheetId> = if allow_fallible_ds {
            HashSet::new()
        } else {
            working.data_sheets.iter().filter(|ds| data_sheet_has_stale_cached_links(ds)).map(|ds| ds.id.clone()).collect()
        };
        let mut formula_budget = FormulaEvalBudget::new(MAX_FORMULA_ROW_OPS.saturating_mul(2), MAX_PROJECT_CELL_TEXT_BYTES / 2);

        for sheet_id in &order {
            check_recalc_cancelled(cancelled)?;
            if !in_scope(sheet_id) {
                if allow_fallible_ds && working.data_sheet(sheet_id).is_some_and(data_sheet_has_stale_cached_links) {
                    stale_upstream.insert(sheet_id.clone());
                }
                continue;
            }
            if let Some(ds_idx) = working.data_sheets.iter().position(|s| s.id == *sheet_id) {
                if allow_fallible_ds {
                    let before_archetype =
                        imported_direct_sources.contains(sheet_id).then(|| working.data_sheets.get(ds_idx).map(|ds| ds.archetype.clone())).flatten();
                    let skip_formulas = already_evaluated_formula_seed.is_some_and(|s| s == sheet_id);
                    let node_dirty_closure = if force_refresh_links_seed.is_some_and(|s| s == sheet_id) { None } else { dirty_closure.as_ref() };
                    let mut eval_ctx = EvalDataSheetCtx {
                        report: &mut report,
                        dirty_closure: node_dirty_closure,
                        stale_upstream: &mut stale_upstream,
                        external_links,
                        cancelled,
                        formula_budget: &mut formula_budget,
                        skip_formulas_if_unlinked: skip_formulas,
                    };
                    let refreshed = evaluate_data_sheet_node(working, ds_idx, &mut eval_ctx)?;
                    refreshed_links = refreshed_links.saturating_add(refreshed);
                    let changed = working.data_sheets.get(ds_idx).zip(before_archetype.as_ref()).is_some_and(|(ds, prev)| ds.archetype != *prev);
                    if changed {
                        mutated_upstream.insert(sheet_id.clone());
                    }
                } else if working.data_sheets.get(ds_idx).is_some_and(|ds| ds.frozen) {
                    report.skipped_frozen_sheets.push(sheet_id.clone());
                }
            } else if let Some(res_idx) = working.result_sheets.iter().position(|s| s.id == *sheet_id) {
                let before_rs = imported_direct_sources.contains(sheet_id).then(|| working.result_sheets.get(res_idx).cloned()).flatten();
                let mut recompute_ctx = RecomputeCtx {
                    upstream_edit_closure: upstream_edit_closure.as_ref(),
                    mutated_upstream: &mutated_upstream,
                    stale_upstream: &stale_upstream,
                    cancelled,
                    fingerprint_cache: pass_cache.as_deref_mut(),
                };
                match recompute_result_sheet(working, res_idx, &mut recompute_ctx)? {
                    RecomputeOutcome::Updated => {
                        let changed = before_rs.as_ref().is_some_and(|prev| working.result_sheets.get(res_idx) != Some(prev));
                        if changed {
                            mutated_upstream.insert(sheet_id.clone());
                        }
                        report.updated_result_sheets.push(sheet_id.clone());
                    }
                    RecomputeOutcome::Unchanged => {}
                    RecomputeOutcome::SkippedFrozen => {
                        report.skipped_frozen_sheets.push(sheet_id.clone());
                    }
                    RecomputeOutcome::Stale => {
                        stale_upstream.insert(sheet_id.clone());
                    }
                    RecomputeOutcome::Failed => {
                        let changed = before_rs.as_ref().is_some_and(|prev| working.result_sheets.get(res_idx) != Some(prev));
                        if changed {
                            mutated_upstream.insert(sheet_id.clone());
                        }
                        report.failed_result_sheets.push(sheet_id.clone());
                    }
                }
            } else if working.graph_sheets.iter().any(|g| g.id == *sheet_id) {
                report.preserved_graph_sheets.push(sheet_id.clone());
            }
        }

        if allow_fallible_ds {
            working.total_cell_text_bytes()?;
        }
        crate::cmd::helpers::prune_out_of_bounds_point_overrides(working);
        Ok((report, refreshed_links))
    };

    if !has_fallible_dirty_ds && (caller_handles_rollback || !multi_result_cancellable) {
        return run_pass(doc, false, fingerprint_cache);
    }

    if caller_handles_rollback {
        return run_pass(doc, true, fingerprint_cache);
    }

    let saved_checkpoints = std::mem::take(&mut doc.checkpoints);
    let saved_assets = std::mem::take(&mut doc.image_assets);
    let mut working = doc.clone();
    doc.checkpoints = saved_checkpoints;
    doc.image_assets = saved_assets;
    let mut staged_cache = fingerprint_cache.as_deref().cloned();
    let (report, refreshed_links) = run_pass(&mut working, true, staged_cache.as_mut())?;
    working.checkpoints = std::mem::take(&mut doc.checkpoints);
    working.image_assets = std::mem::take(&mut doc.image_assets);
    *doc = working;
    if let (Some(dest), Some(committed)) = (fingerprint_cache, staged_cache) {
        *dest = committed;
    }
    Ok((report, refreshed_links))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecomputeOutcome {
    Updated,
    Unchanged,
    SkippedFrozen,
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
        if doc.data_sheet(&curr).is_some_and(|ds| ds.frozen) || doc.result_sheet(&curr).is_some_and(|rs| rs.frozen) {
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

pub(super) fn compute_dirty_closure(
    doc: &ProjectDocument,
    order: &[SheetId],
    dependents: &DependentsMap,
    seeds: &[SheetId],
    external_links: Option<ExternalLinkRefreshContext<'_>>,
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
        if (matches!(rs.status, ResultStatus::Dirty) && !rs.frozen)
            || (matches!(rs.status, ResultStatus::Imported) && doc.upstream_dependencies(&rs.id).iter().any(|src| !known.contains(src)))
            || (rs.frozen
                && !rs.is_imported()
                && rs.status != ResultStatus::FrozenStale
                && doc.upstream_dependencies(&rs.id).iter().any(|src| !known.contains(src)))
        {
            enqueue(&rs.id);
        }
    }
    if external_links.is_some() {
        for ds in &doc.data_sheets {
            if !ds.frozen && ds.linked_regions.iter().any(|r| r.spec.source.is_external()) {
                enqueue(&ds.id);
            }
        }
    }

    while let Some(curr) = queue.pop_front() {
        // Frozen DataSheets and ResultSheets are skipped by evaluation so their stored values remain
        // unchanged; do not propagate stale invalidation past a frozen sheet (direct upstream edges
        // still reach dependents).
        if doc.data_sheet(&curr).is_some_and(|ds| ds.frozen) || doc.result_sheet(&curr).is_some_and(|rs| rs.frozen) {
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

struct EvalDataSheetCtx<'a> {
    report: &'a mut RecalcReport,
    dirty_closure: Option<&'a HashSet<SheetId>>,
    stale_upstream: &'a mut HashSet<SheetId>,
    external_links: Option<ExternalLinkRefreshContext<'a>>,
    cancelled: Option<&'a AtomicBool>,
    formula_budget: &'a mut FormulaEvalBudget,
    skip_formulas_if_unlinked: bool,
}

fn evaluate_data_sheet_node(working: &mut ProjectDocument, ds_idx: usize, ctx: &mut EvalDataSheetCtx<'_>) -> Result<usize, EngineError> {
    check_recalc_cancelled(ctx.cancelled)?;
    let Some(ds) = working.data_sheets.get(ds_idx) else {
        return Ok(0);
    };
    let sheet_id = ds.id.clone();
    if ds.frozen {
        if data_sheet_has_stale_cached_links(ds) {
            ctx.stale_upstream.insert(sheet_id.clone());
        }
        ctx.report.skipped_frozen_sheets.push(sheet_id);
        return Ok(0);
    }
    if ds.linked_regions.is_empty() && !data_sheet_has_calculated_variables(ds) {
        return Ok(0);
    }

    let before_active = crate::cmd::helpers::snapshot_active_series_lengths(working, &sheet_id);
    let info_sheet_id = ds.info_sheet_id.clone();
    let old_table_kind = ds.kind();
    let old_col_count = ds.archetype.column_count();
    let old_source_meta = crate::cmd::table::convert::SourceRemapMeta::from_data_sheet(ds);
    let preselected = crate::cmd::table::convert::PreselectedCells::capture(working, &sheet_id);
    let (refreshed, retained_stale) =
        refresh_data_sheet_links(working, ds_idx, ctx.report, ctx.dirty_closure, ctx.stale_upstream, ctx.external_links, ctx.cancelled)?;
    if refreshed > 0
        && let Some(after_ds) = working.data_sheets.get(ds_idx)
        && after_ds.archetype.column_count() > old_col_count
    {
        let new_col_count = after_ds.archetype.column_count();
        let _ = crate::cmd::table::convert::remap_dependents_on_append_columns(
            working,
            &sheet_id,
            old_table_kind,
            old_col_count,
            new_col_count,
            &old_source_meta,
        );
    }
    crate::cmd::table::convert::PreselectedCells::follow_size_change(preselected, working, &sheet_id);
    if retained_stale {
        ctx.stale_upstream.insert(sheet_id.clone());
    }
    check_recalc_cancelled(ctx.cancelled)?;

    if ctx.skip_formulas_if_unlinked && refreshed == 0 {
        return Ok(0);
    }

    // Resolve Info constants strictly from this sheet's bound `info_sheet_id` (never fall back to `info_sheets.first()`).
    let info_opt = info_sheet_id.as_ref().and_then(|id| working.info_sheet(id)).cloned();

    let Some(ds_mut) = working.data_sheets.get_mut(ds_idx) else {
        return Ok(refreshed);
    };
    let eval_cols =
        evaluate_data_sheet_calculated_variables_with_budget(ds_mut, info_opt.as_ref(), ctx.cancelled, ctx.formula_budget).map_err(|err| {
            let mut engine_err = EngineError::from(err);
            if engine_err.code != ErrorCode::Cancelled {
                engine_err.message = format!("calculated variables on sheet `{sheet_id}` failed: {}", engine_err.message);
            }
            engine_err
        })?;

    if refreshed > 0 || !eval_cols.is_empty() {
        crate::cmd::helpers::prune_shortened_series_overrides(working, &sheet_id, &before_active);
        ctx.report.updated_data_sheets.push(sheet_id);
    }
    Ok(refreshed)
}

pub(crate) fn clear_failed_result_sheet(target: &mut ResultSheet, code: ErrorCode, message: String) {
    target.clear_computed_outputs();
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
        ResultStatus::UpToDate | ResultStatus::FrozenStale => Ok(()),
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

pub(super) fn walk_origin_info_sheet_id<'a>(doc: &'a ProjectDocument, start_id: &SheetId) -> Option<&'a SheetId> {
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
    let mut ctx = RecomputeCtx { upstream_edit_closure: None, mutated_upstream: &empty, stale_upstream: &empty, cancelled, fingerprint_cache: None };
    recompute_result_sheet(doc, res_idx, &mut ctx).map(|outcome| matches!(outcome, RecomputeOutcome::Updated))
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
        HookSource::InfoConstant { info_sheet_id: None, .. } | HookSource::ColumnTitleValue { .. } | HookSource::FileConstant(_) => false,
    })
}

struct RecomputeCtx<'a> {
    upstream_edit_closure: Option<&'a HashSet<SheetId>>,
    mutated_upstream: &'a HashSet<SheetId>,
    stale_upstream: &'a HashSet<SheetId>,
    cancelled: Option<&'a AtomicBool>,
    fingerprint_cache: Option<&'a mut RecalcFingerprintCache>,
}

impl RecomputeCtx<'_> {
    fn invalidate_fingerprint(&mut self, id: &SheetId) {
        if let Some(cache) = self.fingerprint_cache.as_deref_mut() {
            cache.remove(id);
        }
    }
}

fn recompute_result_sheet(doc: &mut ProjectDocument, res_idx: usize, ctx: &mut RecomputeCtx<'_>) -> Result<RecomputeOutcome, EngineError> {
    let cancelled = ctx.cancelled;
    check_recalc_cancelled(cancelled)?;
    let Some(existing) = doc.result_sheets.get(res_idx) else {
        return Ok(RecomputeOutcome::Failed);
    };
    let existing_id = existing.id.clone();

    // Handle preserved imported snapshots BEFORE resolving any upstream source table so deleted or
    // edited sources transition cleanly to `ImportedStale` without wiping tabs or becoming `Failed`.
    let desc = descriptor_for_kind(&existing.analysis.kind);
    if desc.recompute_strategy == AnalysisRecomputeStrategy::PreserveSnapshot || existing.is_imported() {
        let upstream_deps = doc.upstream_dependencies(&existing_id);
        let should_mark_stale = upstream_deps.iter().any(|up_id| {
            let exists = doc.sheet_section(up_id).is_some();
            !exists
                || ctx.stale_upstream.contains(up_id)
                || ctx.upstream_edit_closure.is_some_and(|closure| closure.contains(up_id))
                || ctx.mutated_upstream.contains(up_id)
        });
        let needs_status_update = should_mark_stale && existing.status != ResultStatus::ImportedStale;
        if needs_status_update {
            if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                target.status = ResultStatus::ImportedStale;
            }
            return Ok(RecomputeOutcome::Updated);
        }
        return Ok(if existing.frozen { RecomputeOutcome::SkippedFrozen } else { RecomputeOutcome::Unchanged });
    }

    // Frozen computed ResultSheets preserve their cached snapshot outputs untouched and transition
    // to `ResultStatus::FrozenStale` whenever an upstream dependency was edited, mutated, deleted,
    // or marked stale (`R34.14`).
    if existing.frozen {
        let upstream_deps = doc.upstream_dependencies(&existing_id);
        let should_mark_stale = upstream_deps.iter().any(|up_id| {
            let exists = doc.sheet_section(up_id).is_some();
            !exists
                || ctx.stale_upstream.contains(up_id)
                || ctx.mutated_upstream.contains(up_id)
                || ctx.upstream_edit_closure.is_some_and(|closure| closure.contains(up_id))
        });
        if should_mark_stale && existing.status == ResultStatus::UpToDate {
            ctx.invalidate_fingerprint(&existing_id);
            if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                target.status = ResultStatus::FrozenStale;
            }
        }
        return Ok(RecomputeOutcome::SkippedFrozen);
    }

    if analysis_uses_stale_upstream(&existing.analysis, ctx.stale_upstream) {
        ctx.invalidate_fingerprint(&existing_id);
        if let Some(target) = doc.result_sheets.get_mut(res_idx) {
            target.status = ResultStatus::Dirty;
        }
        return Ok(RecomputeOutcome::Stale);
    }

    // Move stored group numbers to the groups they were chosen for before anything reads them.
    crate::group_refs::settle_result(doc, res_idx);
    let Some(existing) = doc.result_sheets.get(res_idx) else {
        return Ok(RecomputeOutcome::Failed);
    };

    let Some(source_id) = existing.analysis.source_sheet_id.as_ref() else {
        ctx.invalidate_fingerprint(&existing_id);
        if let Some(target) = doc.result_sheets.get_mut(res_idx) {
            clear_failed_result_sheet(target, ErrorCode::BadInput, String::from("analysis is missing required source_sheet_id"));
        }
        return Ok(RecomputeOutcome::Failed);
    };
    let source_ds = match resolve_source_table(doc, source_id) {
        Ok(ds) => ds,
        Err((code, message)) => {
            ctx.invalidate_fingerprint(&existing_id);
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
            ctx.invalidate_fingerprint(&existing_id);
            if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                clear_failed_result_sheet(target, code, message);
            }
            return Ok(RecomputeOutcome::Failed);
        }
    }

    let input_fp =
        ctx.fingerprint_cache.as_ref().and_then(|_| compute_result_input_fingerprint(doc, source_id, source_ds, existing, desc.recompute_strategy));
    if existing.status == ResultStatus::UpToDate
        && let (Some(cache), Some(fp)) = (ctx.fingerprint_cache.as_deref(), input_fp)
        && cache.get(&existing_id) == Some(fp)
    {
        return Ok(RecomputeOutcome::Unchanged);
    }

    check_recalc_cancelled(cancelled)?;
    let output: Result<ResultSheet, (ErrorCode, String)> = if !matches!(desc.recompute_strategy, AnalysisRecomputeStrategy::PreserveSnapshot)
        && existing.analysis.selected_data_sets.iter().any(|&c| c > curvebook_doc::MAX_DATA_SETS)
    {
        Err((
            ErrorCode::BadInput,
            format!(
                "analysis `{}` references column(s) invalidated by an earlier table conversion or edit; update its column settings to recalculate",
                existing.analysis.effective_title()
            ),
        ))
    } else {
        match desc.recompute_strategy {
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
                            let mapped = EngineError::from(err.clone()).into_inner();
                            let message = enrich_transform_error(source_ds, &existing.analysis, &err, mapped.message);
                            Err((mapped.code, message))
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
                    match curvebook_fit::execute_analysis_cancellable(&existing.analysis, source_ds, &hooks, cancelled) {
                        Ok(rs) => Ok(rs),
                        Err(curvebook_fit::FitError::Cancelled) => return Err(EngineError::from(curvebook_fit::FitError::Cancelled)),
                        Err(err) => {
                            let mapped = EngineError::from(err.clone()).into_inner();
                            let message = enrich_fit_error(source_ds, &existing.analysis, &err, mapped.message);
                            Err((mapped.code, message))
                        }
                    }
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
                        Ok(mut rs) => {
                            super::fingerprint::maybe_append_control_normalisation_notes(doc, source_id, &existing.analysis, &mut rs);
                            Ok(rs)
                        }
                        Err(curvebook_stats::CancellableStatsError::Cancelled) => {
                            return Err(EngineError::with_code(ErrorCode::Cancelled, "statistical analysis cancelled by caller").with_retryable(true));
                        }
                        Err(curvebook_stats::CancellableStatsError::Stats(err)) => {
                            let mapped = EngineError::from(err.clone()).into_inner();
                            let message = enrich_stats_error(source_ds, &existing.analysis, &err, mapped.message);
                            Err((mapped.code, message))
                        }
                    }
                }
            }
            AnalysisRecomputeStrategy::MonteCarloEngine => {
                match crate::monte_carlo::execute_monte_carlo_analysis(doc, existing, source_ds, cancelled) {
                    Ok(rs) => Ok(rs),
                    Err(err @ crate::monte_carlo::MonteCarloExecError::Cancelled(_)) => return Err(EngineError::from(err)),
                    Err(err @ crate::monte_carlo::MonteCarloExecError::Domain(_)) => {
                        let mapped = EngineError::from(err).into_inner();
                        Err((mapped.code, mapped.message))
                    }
                }
            }
        }
    };

    check_recalc_cancelled(cancelled)?;
    match output {
        Ok(mut computed) => {
            // Preserve `ResultStatus::Failed` emitted by solvers (e.g. unconverged/diverged
            // nonlinear fits) rather than overwriting to `UpToDate` (`AUD-13-04`).
            if let ResultStatus::Failed { code, message } = computed.status {
                let message = enrich_solver_failed_message(source_ds, &existing.analysis, code, message);
                let message = augment_xy_non_numeric_x_error(source_ds, code, message);
                computed.scalars.clear();
                computed.pairwise_comparisons.clear();
                computed.comparison_cells.clear();
                computed.fitted_curves.clear();
                computed.bootstrap_distributions.clear();
                computed.analyzable_data = None;
                computed.eliminated_outliers.clear();
                computed.observation_accounting = None;
                computed.p_value_method = None;
                computed.producer_revision = None;
                computed.legacy_advisory_origin = None;
                computed.status = ResultStatus::Failed { code, message: message.clone() };
                let Some(target) = doc.result_sheets.get_mut(res_idx) else {
                    return Ok(RecomputeOutcome::Failed);
                };
                if validate_result_sheet_finite(&computed, &target.id).is_ok() {
                    preserve_result_sheet_metadata(&mut computed, target);
                    *target = computed;
                } else {
                    clear_failed_result_sheet(target, code, message);
                }
                ctx.invalidate_fingerprint(&existing_id);
                return Ok(RecomputeOutcome::Failed);
            }
            if let Err(reason) = validate_result_sheet_finite(&computed, &existing.id) {
                ctx.invalidate_fingerprint(&existing_id);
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
            if let Some(old_tabs) = doc.result_sheets.get(res_idx).map(|r| r.tabs.clone()) {
                crate::cmd::table::convert::remap_embedded_result_table_rows(doc, &existing_id, &old_tabs, &computed.tabs);
            }
            let Some(target) = doc.result_sheets.get_mut(res_idx) else {
                return Ok(RecomputeOutcome::Failed);
            };
            preserve_result_sheet_metadata(&mut computed, target);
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
            computed.sort_cell_details();
            computed.status = ResultStatus::UpToDate;
            stamp_recalculated_provenance(&mut computed, target);
            *target = computed;
            if let Some(cache) = ctx.fingerprint_cache.as_deref_mut() {
                if let Some(fp) = input_fp {
                    cache.insert(existing_id, fp);
                } else {
                    cache.remove(&existing_id);
                }
            }
            Ok(RecomputeOutcome::Updated)
        }
        Err((code, message)) => {
            ctx.invalidate_fingerprint(&existing_id);
            let message = augment_xy_non_numeric_x_error(source_ds, code, message);
            if let Some(target) = doc.result_sheets.get_mut(res_idx) {
                clear_failed_result_sheet(target, code, message);
            }
            Ok(RecomputeOutcome::Failed)
        }
    }
}

fn stamp_recalculated_provenance(computed: &mut ResultSheet, target: &ResultSheet) {
    if computed.is_imported() {
        computed.producer_revision = None;
        computed.legacy_advisory_origin = None;
        return;
    }
    // A result that is new, or was emptied by a failed run, holds nothing an older build computed.
    let had_prior_output = !(target.producer_revision.is_none()
        && target.legacy_advisory_origin.is_none()
        && target.tabs.is_empty()
        && target.scalars.is_empty()
        && matches!(target.status, ResultStatus::Dirty | ResultStatus::Failed { .. }));
    computed.producer_revision = Some(crate::preflight_audit::current_producer_revision());
    computed.legacy_advisory_origin = if let Some(existing_origin) = target.legacy_advisory_origin.clone() {
        Some(existing_origin)
    } else if had_prior_output && !crate::preflight_audit::assess_result_producer_provenance(target).advisories.is_empty() {
        Some(match target.producer_revision.clone() {
            Some(revision) => curvebook_doc::LegacyAdvisoryOrigin::Confirmed { revision },
            None => curvebook_doc::LegacyAdvisoryOrigin::UnknownOrigin,
        })
    } else {
        None
    };
}

fn preserve_result_sheet_metadata(computed: &mut ResultSheet, target: &mut ResultSheet) {
    std::mem::swap(&mut computed.id, &mut target.id);
    std::mem::swap(&mut computed.analysis, &mut target.analysis);
    std::mem::swap(&mut computed.provenance, &mut target.provenance);
    std::mem::swap(&mut computed.origin, &mut target.origin);
    std::mem::swap(&mut computed.floating_notes, &mut target.floating_notes);
    std::mem::swap(&mut computed.color_tag, &mut target.color_tag);
    if let (Some(comp_az), Some(tgt_az)) = (&mut computed.analyzable_data, &mut target.analyzable_data) {
        std::mem::swap(&mut comp_az.floating_notes, &mut tgt_az.floating_notes);
        if comp_az.info_sheet_id.is_none() {
            comp_az.info_sheet_id = tgt_az.info_sheet_id.take();
        }
    }
    if !computed.analysis.show_significance_stars && !matches!(computed.analysis.kind, AnalysisKind::ImportedSnapshot(_)) && !computed.is_imported() {
        clear_pvalue_stars(computed);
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
        let mapped = EngineError::from(err.clone()).into_inner();
        let message = enrich_stats_error(source_ds, &patched_spec, &err, mapped.message);
        (mapped.code, message)
    })
}

pub(super) fn validate_result_sheet_finite(res: &ResultSheet, sheet_id: &SheetId) -> Result<(), String> {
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
    for (idx, dist) in res.bootstrap_distributions.iter().enumerate() {
        if [dist.estimate, dist.lower, dist.upper, dist.bootstrap_se, dist.confidence_percent, dist.support_min, dist.support_max]
            .into_iter()
            .any(|v| !v.is_finite())
        {
            return Err(format!("result sheet `{sheet_id}` produced non-finite value at bootstrap_distributions[{idx}]"));
        }
        for (p_idx, &(x, d)) in dist.density_points.iter().enumerate() {
            if !x.is_finite() || !d.is_finite() {
                return Err(format!("result sheet `{sheet_id}` produced non-finite value at bootstrap_distributions[{idx}].density_points[{p_idx}]"));
            }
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
