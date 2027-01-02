//! Downstream analysis-chain discovery, topological ordering, scratch-document assembly, and scalar extraction.
//!
//! # References
//! - Metropolis, N., & Ulam, S. (1949). The Monte Carlo method. *Journal of the American
//!   Statistical Association*, 44(247), 335–341. <https://doi.org/10.1080/01621459.1949.10483310>
//! - Motulsky, H. J., & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear
//!   and Nonlinear Regression: A Practical Guide to Curve Fitting*. Oxford University Press.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use curvebook_doc::{
    AnalysisKind, AncovaSpec, Cell, ChecklistStatus, CompetingRisksSpec, DataSetColumn, DataSheet, FactorialAnovaSpec, LevelNumbering,
    MonteCarloHitOp, MonteCarloHitRule, MonteCarloSpec, MultipleVariablesTable, NonlinearFitSpec, ProjectDocument, ResultCell, ResultSheet,
    ResultStatus, SheetId, SurvivalAnalysisSpec, TableArchetype, VariableColumn, VariableRole, has_spec_level_references,
    nl_selected_data_sets_are_curves,
};

use super::report::{DistSummary, summarize_distribution};
use super::{BuiltinSimSummary, MAX_MC_CHAIN_SHEETS, MonteCarloExecError, ResolvedTrackedScalar};

pub(super) fn build_downstream_chain(
    doc: &ProjectDocument,
    existing: &ResultSheet,
    mc: &MonteCarloSpec,
) -> Result<(Vec<SheetId>, ProjectDocument), MonteCarloExecError> {
    let mut targets: Vec<SheetId> = Vec::new();
    if let Some(ref ds_id) = mc.downstream_result_sheet_id {
        targets.push(ds_id.clone());
    }
    for ts in &mc.tracked_scalars {
        if let Some(ref tid) = ts.result_sheet_id
            && !targets.contains(tid)
        {
            targets.push(tid.clone());
        }
    }

    if targets.is_empty() {
        let scratch = ProjectDocument::new("mc-scratch").map_err(|e| MonteCarloExecError::Domain(e.to_string()))?;
        return Ok((Vec::new(), scratch));
    }

    let Some(source_id) = existing.analysis.source_sheet_id.as_ref() else {
        return Err(MonteCarloExecError::Domain(String::from("Monte Carlo analysis is missing required source_sheet_id")));
    };
    let chain_set = collect_source_dependent_chain(doc, source_id, &targets)?;
    let ordered = topo_sort_chain(doc, &chain_set)?;
    let scratch = assemble_scratch_doc(doc, source_id, &chain_set, &ordered)?;
    Ok((ordered, scratch))
}

fn collect_source_dependent_chain(doc: &ProjectDocument, source_id: &SheetId, targets: &[SheetId]) -> Result<HashSet<SheetId>, MonteCarloExecError> {
    let mut ancestors: HashSet<SheetId> = HashSet::new();
    let mut queue: VecDeque<SheetId> = targets.iter().cloned().collect();
    while let Some(cur) = queue.pop_front() {
        if cur == *source_id || !ancestors.insert(cur.clone()) {
            continue;
        }
        if let Some(rs) = doc.result_sheet(&cur) {
            if let Some(src) = rs.analysis.source_sheet_id.as_ref()
                && src != source_id
                && doc.result_sheet(src).is_some()
            {
                queue.push_back(src.clone());
            }
            for up in rs.analysis.kind.upstream_sheet_ids() {
                if up != *source_id && doc.result_sheet(&up).is_some() && !ancestors.contains(&up) {
                    queue.push_back(up);
                }
            }
        }
    }

    let mut depends_on_source: HashSet<SheetId> = HashSet::new();
    depends_on_source.insert(source_id.clone());
    let mut changed = true;
    while changed {
        changed = false;
        for cand in &ancestors {
            if depends_on_source.contains(cand) {
                continue;
            }
            if let Some(rs) = doc.result_sheet(cand)
                && (rs.analysis.source_sheet_id.as_ref().is_some_and(|src| depends_on_source.contains(src))
                    || rs.analysis.kind.upstream_sheet_ids().iter().any(|u| depends_on_source.contains(u)))
            {
                depends_on_source.insert(cand.clone());
                changed = true;
            }
        }
    }

    let chain_set: HashSet<SheetId> = ancestors.iter().filter(|id| depends_on_source.contains(*id)).cloned().collect();
    for target in targets {
        if !chain_set.contains(target) {
            return Err(MonteCarloExecError::Domain(format!(
                "downstream result sheet `{target}` does not depend on Monte Carlo source sheet `{source_id}`"
            )));
        }
    }
    if chain_set.is_empty() {
        return Err(MonteCarloExecError::Domain(format!("downstream result sheet(s) do not depend on Monte Carlo source sheet `{source_id}`")));
    }
    if chain_set.len() > MAX_MC_CHAIN_SHEETS {
        return Err(MonteCarloExecError::Domain(format!(
            "downstream Monte Carlo chain contains {} sheets, exceeding limit ({MAX_MC_CHAIN_SHEETS})",
            chain_set.len()
        )));
    }
    for cid in &chain_set {
        if let Some(rs) = doc.result_sheet(cid)
            && matches!(rs.analysis.kind, AnalysisKind::MonteCarloSimulation(_))
        {
            return Err(MonteCarloExecError::Domain(format!(
                "nested Monte Carlo simulation `{cid}` inside another Monte Carlo chain is not allowed"
            )));
        }
    }
    Ok(chain_set)
}

fn topo_sort_chain(doc: &ProjectDocument, chain_set: &HashSet<SheetId>) -> Result<Vec<SheetId>, MonteCarloExecError> {
    let mut in_deg: HashMap<SheetId, usize> = HashMap::with_capacity(chain_set.len());
    let mut adj: HashMap<SheetId, Vec<SheetId>> = HashMap::with_capacity(chain_set.len());
    for cid in chain_set {
        in_deg.insert(cid.clone(), 0);
    }
    for cid in chain_set {
        if let Some(rs) = doc.result_sheet(cid) {
            let mut deps: HashSet<SheetId> = HashSet::new();
            if let Some(src) = rs.analysis.source_sheet_id.as_ref()
                && chain_set.contains(src)
            {
                deps.insert(src.clone());
            }
            for up in rs.analysis.kind.upstream_sheet_ids() {
                if chain_set.contains(&up) {
                    deps.insert(up);
                }
            }
            for dep in deps {
                adj.entry(dep).or_default().push(cid.clone());
                if let Some(deg) = in_deg.get_mut(cid) {
                    *deg = deg.saturating_add(1);
                }
            }
        }
    }

    let mut ready: Vec<SheetId> = in_deg.iter().filter(|&(_, &d)| d == 0).map(|(id, _)| id.clone()).collect();
    ready.sort();
    let mut ordered = Vec::with_capacity(chain_set.len());
    while let Some(next) = ready.try_remove(0) {
        ordered.push(next.clone());
        if let Some(children) = adj.get(&next) {
            for ch in children {
                if let Some(deg) = in_deg.get_mut(ch) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.push(ch.clone());
                        ready.sort();
                    }
                }
            }
        }
    }
    if ordered.len() != chain_set.len() {
        return Err(MonteCarloExecError::Domain(String::from("cycle detected in Monte Carlo downstream analysis chain")));
    }
    Ok(ordered)
}

pub(super) fn assemble_scratch_doc(
    doc: &ProjectDocument,
    source_id: &SheetId,
    chain_set: &HashSet<SheetId>,
    ordered: &[SheetId],
) -> Result<ProjectDocument, MonteCarloExecError> {
    let mut scratch = ProjectDocument::new("mc-scratch").map_err(|e| MonteCarloExecError::Domain(e.to_string()))?;
    scratch.info_sheets.clone_from(&doc.info_sheets);

    let mut needed_data: HashSet<SheetId> = HashSet::new();
    let mut needed_static_results: HashSet<SheetId> = HashSet::new();
    if doc.data_sheet(source_id).is_some() {
        needed_data.insert(source_id.clone());
    } else if doc.result_sheet(source_id).is_some() {
        needed_static_results.insert(source_id.clone());
    }
    for cid in ordered {
        if let Some(rs) = doc.result_sheet(cid) {
            for up in rs.analysis.source_sheet_id.iter().cloned().chain(rs.analysis.kind.upstream_sheet_ids()) {
                if !chain_set.contains(&up) {
                    if doc.data_sheet(&up).is_some() {
                        needed_data.insert(up);
                    } else if doc.result_sheet(&up).is_some() {
                        needed_static_results.insert(up);
                    }
                }
            }
        }
    }
    let mut static_queue: Vec<SheetId> = needed_static_results.iter().cloned().collect();
    while let Some(rs_id) = static_queue.pop() {
        if let Some(rs) = doc.result_sheet(&rs_id) {
            for up in rs.analysis.source_sheet_id.iter().cloned().chain(rs.analysis.kind.upstream_sheet_ids()) {
                if !chain_set.contains(&up) {
                    if doc.data_sheet(&up).is_some() {
                        needed_data.insert(up);
                    } else if doc.result_sheet(&up).is_some() && needed_static_results.insert(up.clone()) {
                        static_queue.push(up);
                    }
                }
            }
        }
    }

    for ds_id in needed_data {
        if let Some(ds) = doc.data_sheet(&ds_id) {
            scratch.data_sheets.push(ds.clone());
        }
    }
    for rs_id in needed_static_results {
        if let Some(rs) = doc.result_sheet(&rs_id) {
            scratch.result_sheets.push(rs.clone());
        }
    }
    for cid in ordered {
        if let Some(rs) = doc.result_sheet(cid) {
            let mut copy = rs.clone();
            // Never let a frozen snapshot bypass Monte Carlo recalculation in the scratch doc.
            copy.frozen = false;
            if copy.status == ResultStatus::FrozenStale {
                copy.status = ResultStatus::Dirty;
            }
            if copy.analysis.level_numbering.is_empty()
                && has_spec_level_references(&copy.analysis)
                && let Some(numberings) = active_mv_level_numberings(doc, rs)
            {
                copy.analysis.level_numbering = numberings;
            }
            scratch.result_sheets.push(copy);
        }
    }
    Ok(scratch)
}

pub(super) fn inject_simulated_source(scratch: &mut ProjectDocument, source_id: &SheetId, sim_ds: DataSheet) {
    if let Some(ds) = scratch.data_sheet_mut(source_id) {
        *ds = sim_ds;
        return;
    }
    if let Some(rs) = scratch.result_sheet_mut(source_id) {
        rs.analyzable_data = Some(sim_ds);
        rs.status = ResultStatus::UpToDate;
    }
}

pub(super) fn resolve_tracked_scalars(
    doc: &ProjectDocument,
    mc: &MonteCarloSpec,
    chain_ids: &[SheetId],
    source_ds: &DataSheet,
) -> Result<Vec<ResolvedTrackedScalar>, MonteCarloExecError> {
    if !mc.tracked_scalars.is_empty() {
        let mut out = Vec::with_capacity(mc.tracked_scalars.len());
        for ts in &mc.tracked_scalars {
            let target = ts.result_sheet_id.clone().or_else(|| mc.downstream_result_sheet_id.clone());
            let tracked_group_key = resolve_baseline_group_key(doc, target.as_ref(), &ts.parameter_key, ts.data_set_index);
            out.push(ResolvedTrackedScalar {
                label: ts.label.clone(),
                target_sheet_id: target,
                parameter_key: ts.parameter_key.clone(),
                data_set_index: ts.data_set_index,
                tracked_group_key,
                builtin_fallback: None,
            });
        }
        return Ok(out);
    }

    // Downstream sheet supplied without explicit `tracked_scalars`: inspect the downstream sheet's
    // existing finite scalars (up to 8 deduplicated entries) before falling back to simulated-table summaries.
    if !chain_ids.is_empty()
        && let Some(ref ds_id) = mc.downstream_result_sheet_id
        && let Some(ds_rs) = doc.result_sheet(ds_id)
    {
        let mut seen: HashSet<(String, Option<usize>)> = HashSet::new();
        let mut key_counts: HashMap<String, usize> = HashMap::new();
        let mut picked: Vec<(String, Option<usize>)> = Vec::new();
        for entry in &ds_rs.scalars {
            if !entry.value.is_finite() {
                continue;
            }
            let norm_key = entry.key.to_ascii_lowercase();
            if seen.insert((norm_key.clone(), entry.data_set_index)) {
                *key_counts.entry(norm_key).or_insert(0) += 1;
                picked.push((entry.key.clone(), entry.data_set_index));
                if picked.len() >= 8 {
                    break;
                }
            }
        }
        if !picked.is_empty() {
            let out = picked
                .into_iter()
                .map(|(key, data_set_index)| {
                    let dup_key = key_counts.get(&key.to_ascii_lowercase()).copied().unwrap_or(0) > 1;
                    let label = match data_set_index {
                        Some(idx) if dup_key => format!("{key} [{idx}]"),
                        _ => key.clone(),
                    };
                    let tracked_group_key = resolve_baseline_group_key(doc, Some(ds_id), &key, data_set_index);
                    ResolvedTrackedScalar {
                        label,
                        target_sheet_id: Some(ds_id.clone()),
                        parameter_key: key,
                        data_set_index,
                        tracked_group_key,
                        builtin_fallback: None,
                    }
                })
                .collect();
            return Ok(out);
        }
    }

    let mut defaults = vec![ResolvedTrackedScalar {
        label: String::from("Simulated Mean"),
        target_sheet_id: None,
        parameter_key: String::from("Simulated Mean"),
        data_set_index: None,
        tracked_group_key: None,
        builtin_fallback: Some(BuiltinSimSummary::Mean),
    }];
    if collect_active_finite_numbers(source_ds).len() >= 2 {
        defaults.push(ResolvedTrackedScalar {
            label: String::from("Simulated SD"),
            target_sheet_id: None,
            parameter_key: String::from("Simulated SD"),
            data_set_index: None,
            tracked_group_key: None,
            builtin_fallback: Some(BuiltinSimSummary::Sd),
        });
    }
    defaults.push(ResolvedTrackedScalar {
        label: String::from("Simulated Median"),
        target_sheet_id: None,
        parameter_key: String::from("Simulated Median"),
        data_set_index: None,
        tracked_group_key: None,
        builtin_fallback: Some(BuiltinSimSummary::Median),
    });
    Ok(defaults)
}

pub(super) fn is_fit_flagged_or_unconverged(rs: &ResultSheet) -> bool {
    if !matches!(rs.analysis.kind, AnalysisKind::NonlinearRegression(_)) {
        return false;
    }
    if rs.fitted_curves.iter().any(|fc| !fc.converged || fc.ambiguous) {
        return true;
    }
    // Check authoritative `"Fit quality flag"` row emitted by `curvebook_fit::result::append_nonlinear_gof_tab`.
    for tab in &rs.tabs {
        if tab.id == "nonlinear_gof" {
            for (r_idx, label) in tab.row_labels.iter().enumerate() {
                if label == "Fit quality flag"
                    && let Some(row) = tab.rows.get(r_idx)
                    && row.iter().any(|cell| matches!(cell, ResultCell::Text(s) if s.eq_ignore_ascii_case("flagged")))
                {
                    return true;
                }
            }
        }
    }
    for item in &rs.checklist {
        let lc = item.assumption.to_ascii_lowercase();
        if item.status == ChecklistStatus::Violated && (lc.contains("ambiguous") || lc.contains("fit quality") || lc.contains("convergence")) {
            return true;
        }
        if item.status == ChecklistStatus::Warn && lc.contains("fit quality") {
            return true;
        }
    }
    false
}

pub(super) fn extract_tracked_values(scratch: &ProjectDocument, sim_ds: Option<&DataSheet>, tracked: &[ResolvedTrackedScalar]) -> Vec<Option<f64>> {
    let mut sim_summary_cache: Option<Option<DistSummary>> = None;
    let mut mv_groups_cache: HashMap<SheetId, Option<Vec<Vec<String>>>> = HashMap::new();
    let mut out = Vec::with_capacity(tracked.len());
    for ts in tracked {
        if let Some(kind) = ts.builtin_fallback {
            let summary = sim_summary_cache.get_or_insert_with(|| {
                let ds = sim_ds?;
                let vals = collect_active_finite_numbers(ds);
                summarize_distribution(&vals)
            });
            out.push(summary.as_ref().and_then(|stats| extract_builtin_summary(stats, kind)));
            continue;
        }
        let val = ts.target_sheet_id.as_ref().and_then(|sid| scratch.result_sheet(sid).map(|rs| (sid, rs))).and_then(|(sid, rs)| {
            let ds_suffix = split_ds_suffix(&ts.parameter_key);
            // If an unindexed plain key resolves to a genuinely sheet-global scalar on this result
            // (data_set_index == None), prefer it directly even when a fallback baseline group key was captured.
            if ts.data_set_index.is_none()
                && ds_suffix.is_none()
                && let Some(global_val) = lookup_sheet_global_scalar(rs, &ts.parameter_key)
            {
                return Some(global_val);
            }
            if let Some(ref group_key) = ts.tracked_group_key {
                let active_keys =
                    mv_groups_cache.entry(sid.clone()).or_insert_with(|| active_mv_group_numbering(scratch, rs).map(|ln| ln.levels)).as_deref()?;
                let mapped = active_keys.iter().position(|candidate| candidate == group_key)?;
                if let Some((base_key, _)) = ds_suffix {
                    let suffixed_key = format!("{base_key} [DS{}]", mapped.saturating_add(1));
                    return lookup_scalar_case_insensitive(rs, &suffixed_key, None)
                        .or_else(|| lookup_scalar_case_insensitive(rs, base_key, Some(mapped)));
                }
                return lookup_scalar_case_insensitive(rs, &ts.parameter_key, Some(mapped));
            }
            lookup_scalar_case_insensitive(rs, &ts.parameter_key, ts.data_set_index)
        });
        out.push(val.filter(|v| v.is_finite()));
    }
    out
}

fn split_ds_suffix(key: &str) -> Option<(&str, usize)> {
    let (base, number) = key.trim().strip_suffix(']')?.rsplit_once(" [DS")?;
    Some((base, number.parse::<usize>().ok()?.checked_sub(1)?))
}

fn lookup_sheet_global_scalar(rs: &ResultSheet, key: &str) -> Option<f64> {
    let needle = key.trim();
    rs.scalars
        .iter()
        .find(|s| s.data_set_index.is_none() && s.key.trim() == needle)
        .or_else(|| rs.scalars.iter().find(|s| s.data_set_index.is_none() && s.key.trim().eq_ignore_ascii_case(needle)))
        .map(|s| s.value)
}

fn lookup_scalar_case_insensitive(rs: &ResultSheet, key: &str, data_set_index: Option<usize>) -> Option<f64> {
    rs.lookup_scalar(key, data_set_index).or_else(|| {
        let needle = key.trim();
        if data_set_index.is_none() {
            rs.scalars
                .iter()
                .find(|s| s.key.trim() == needle)
                .or_else(|| rs.scalars.iter().find(|s| s.key.trim().eq_ignore_ascii_case(needle)))
                .map(|s| s.value)
        } else {
            rs.scalars.iter().find(|s| s.data_set_index == data_set_index && s.key.trim().eq_ignore_ascii_case(needle)).map(|s| s.value)
        }
    })
}

fn resolve_baseline_group_key(
    doc: &ProjectDocument,
    target_id: Option<&SheetId>,
    parameter_key: &str,
    data_set_index: Option<usize>,
) -> Option<Vec<String>> {
    let rs = doc.result_sheet(target_id?)?;
    let levels =
        active_mv_group_numbering(doc, rs).map(|ln| ln.levels).or_else(|| rs.analysis.level_numbering.first().map(|ln| ln.levels.clone()))?;
    if let Some(idx) = data_set_index {
        return levels.get(idx).cloned();
    }
    if let Some((_, idx)) = split_ds_suffix(parameter_key) {
        return levels.get(idx).cloned();
    }
    let needle = parameter_key.trim();
    if lookup_sheet_global_scalar(rs, needle).is_some() {
        return None;
    }
    if let Some(matched_idx) = rs.scalars.iter().find(|s| s.key.trim().eq_ignore_ascii_case(needle)).and_then(|s| s.data_set_index) {
        return levels.get(matched_idx).cloned();
    }
    // Baseline result has not been computed yet (or key wasn't emitted at baseline): capture
    // baseline group 0 so an unindexed per-group scalar cannot silently read group 1 if group 0 drops out.
    levels.first().cloned()
}

fn resolve_result_source_ds<'a>(doc: &'a ProjectDocument, rs: &ResultSheet) -> Option<&'a DataSheet> {
    let src_id = rs.analysis.source_sheet_id.as_ref()?;
    doc.data_sheet(src_id).or_else(|| doc.result_sheet(src_id).and_then(|r| r.analyzable_data.as_ref()))
}

fn mv_active_token(cell: &Cell) -> Option<String> {
    (!cell.excluded).then(|| cell.value.categorical_token().map(std::borrow::Cow::into_owned)).flatten()
}

fn is_mv_numeric(var: &VariableColumn) -> bool {
    matches!(var.role, VariableRole::Continuous | VariableRole::Calculated)
}

fn mv_title_has_any(title: &str, needles: &[&str]) -> bool {
    let lc = title.to_ascii_lowercase();
    needles.iter().any(|needle| lc.contains(needle))
}

fn mv_selected_pool(selected: &[usize], n_vars: usize) -> Vec<usize> {
    if selected.is_empty() { (0..n_vars).collect() } else { selected.iter().copied().filter(|&i| i < n_vars).collect() }
}

fn sort_mv_group_keys(mv: &MultipleVariablesTable, group_cols: &[usize], keys: &mut [Vec<String>]) {
    let ranks: Vec<HashMap<String, usize>> = group_cols
        .iter()
        .filter_map(|&gc| mv.variables.get(gc))
        .map(|var| var.ordered_levels().into_iter().enumerate().map(|(i, lvl)| (lvl.level, i)).collect())
        .collect();
    keys.sort_by(|ka, kb| {
        for (pos, (ta, tb)) in ka.iter().zip(kb.iter()).enumerate() {
            let ra = ranks.get(pos).and_then(|m| m.get(ta)).copied().unwrap_or(usize::MAX);
            let rb = ranks.get(pos).and_then(|m| m.get(tb)).copied().unwrap_or(usize::MAX);
            let cmp = ra.cmp(&rb).then_with(|| ta.cmp(tb));
            if cmp != std::cmp::Ordering::Equal {
                return cmp;
            }
        }
        ka.cmp(kb)
    });
}

fn active_mv_group_numbering(doc: &ProjectDocument, rs: &ResultSheet) -> Option<LevelNumbering> {
    let numberings = active_mv_level_numberings(doc, rs)?;
    (numberings.len() == 1).then(|| numberings.into_iter().next()).flatten()
}

fn active_mv_level_numberings(doc: &ProjectDocument, rs: &ResultSheet) -> Option<Vec<LevelNumbering>> {
    let source = resolve_result_source_ds(doc, rs)?;
    let TableArchetype::MultipleVariables(mv) = &source.archetype else {
        return None;
    };
    let selected = &rs.analysis.selected_data_sets;
    match &rs.analysis.kind {
        AnalysisKind::NonlinearRegression(nl) => active_mv_nl_numbering(mv, selected, nl).map(|ln| vec![ln]),
        AnalysisKind::TwoGroupComparison(tg) => {
            let gcol = tg.mv_group_column?;
            let gvar = mv.variables.get(gcol)?;
            let vcol =
                tg.mv_response_column.or_else(|| mv.variables.iter().enumerate().find(|&(i, v)| i != gcol && is_mv_numeric(v)).map(|(i, _)| i));
            let mut present: HashSet<String> = HashSet::new();
            for row in 0..mv.row_count() {
                let Some(tok) = gvar.cells.get(row).and_then(mv_active_token) else {
                    continue;
                };
                let val_ok = vcol.is_none_or(|vc| mv.variables.get(vc).and_then(|v| v.cells.get(row)).and_then(Cell::active_number).is_some());
                if val_ok {
                    present.insert(tok);
                }
            }
            let levels: Vec<String> = gvar.ordered_levels().into_iter().filter(|l| present.contains(&l.level)).map(|l| l.level).collect();
            Some(vec![LevelNumbering::single(gcol, levels)])
        }
        AnalysisKind::Survival(surv @ SurvivalAnalysisSpec::KaplanMeier { .. }) => active_mv_km_numbering(mv, selected, surv).map(|ln| vec![ln]),
        AnalysisKind::CompetingRisks(cr) => active_mv_cr_numbering(mv, selected, cr).map(|ln| vec![ln]),
        AnalysisKind::Ancova(anc) => active_mv_ancova_numbering(mv, anc).map(|ln| vec![ln]),
        AnalysisKind::FactorialAnova(fac) => active_mv_factorial_numberings(mv, fac),
        _ => None,
    }
}

fn active_mv_ancova_numbering(mv: &MultipleVariablesTable, anc: &AncovaSpec) -> Option<LevelNumbering> {
    let gvar = mv.variables.get(anc.group_column)?;
    let rvar = mv.variables.get(anc.response_column)?;
    if anc.response_column == anc.group_column || anc.covariate_columns.is_empty() {
        return None;
    }
    let mut present: HashSet<String> = HashSet::new();
    for row in 0..mv.row_count() {
        if rvar.cells.get(row).and_then(Cell::active_number).is_none() {
            continue;
        }
        if !anc.covariate_columns.iter().all(|&cc| mv.variables.get(cc).and_then(|v| v.cells.get(row)).and_then(Cell::active_number).is_some()) {
            continue;
        }
        if let Some(tok) = gvar.cells.get(row).and_then(mv_active_token) {
            present.insert(tok);
        }
    }
    let levels: Vec<String> = gvar.ordered_levels().into_iter().filter(|l| present.contains(&l.level)).map(|l| l.level).collect();
    Some(LevelNumbering::single(anc.group_column, levels))
}

fn active_mv_factorial_numberings(mv: &MultipleVariablesTable, fac: &FactorialAnovaSpec) -> Option<Vec<LevelNumbering>> {
    if fac.multifactor_columns.is_empty() {
        return None;
    }
    let numberings: Vec<LevelNumbering> = fac
        .multifactor_columns
        .iter()
        .filter_map(|&c| mv.variables.get(c).map(|v| (c, v)))
        .map(|(c, v)| {
            let levels = v.ordered_levels_with(&v.level_order).into_iter().map(|s| s.level).collect();
            LevelNumbering::single(c, levels)
        })
        .collect();
    (!numberings.is_empty()).then_some(numberings)
}

fn active_mv_nl_numbering(mv: &MultipleVariablesTable, selected: &[usize], nl: &NonlinearFitSpec) -> Option<LevelNumbering> {
    let n_vars = mv.variables.len();
    let explicit_y: Vec<usize> = if !nl.mv_y_columns.is_empty() { nl.mv_y_columns.clone() } else { nl.mv_y_column.into_iter().collect() };
    let group_set: HashSet<usize> = nl.mv_group_columns.iter().copied().collect();
    let x_set: HashSet<usize> = nl.mv_x_columns.iter().copied().collect();
    // When `selected_data_sets` selects fitted curves (not MV table columns), never misread it as
    // candidate X/Y/categorical column indices.
    let col_selected: &[usize] = if nl_selected_data_sets_are_curves(nl) { &[] } else { selected };
    let selected_numeric: Vec<usize> =
        col_selected.iter().copied().filter(|&idx| !group_set.contains(&idx) && mv.variables.get(idx).is_some_and(is_mv_numeric)).collect();
    let y_cols: Vec<usize> = if !explicit_y.is_empty() {
        explicit_y
    } else if let Some(&sel) = selected_numeric.iter().rev().find(|idx| !x_set.contains(idx)) {
        vec![sel]
    } else {
        let def =
            (0..n_vars).rev().find(|&idx| !x_set.contains(&idx) && !group_set.contains(&idx) && mv.variables.get(idx).is_some_and(is_mv_numeric))?;
        vec![def]
    };
    let y_used: HashSet<usize> = y_cols.iter().copied().collect();
    let x_cols: Vec<usize> = if !nl.mv_x_columns.is_empty() {
        nl.mv_x_columns.clone()
    } else {
        let sel_x: Vec<usize> = selected_numeric.iter().copied().filter(|idx| !y_used.contains(idx)).collect();
        if !sel_x.is_empty() {
            sel_x
        } else {
            let def =
                (0..n_vars).find(|&idx| !y_used.contains(&idx) && !group_set.contains(&idx) && mv.variables.get(idx).is_some_and(is_mv_numeric))?;
            vec![def]
        }
    };
    let x_used: HashSet<usize> = x_cols.iter().copied().collect();
    let group_cols: Vec<usize> = if !nl.mv_group_columns.is_empty() {
        nl.mv_group_columns.clone()
    } else {
        let sel_cat: Vec<usize> = col_selected
            .iter()
            .copied()
            .filter(|&idx| {
                !y_used.contains(&idx) && !x_used.contains(&idx) && mv.variables.get(idx).is_some_and(|v| v.role == VariableRole::Categorical)
            })
            .collect();
        if !sel_cat.is_empty() {
            sel_cat
        } else if col_selected.len() < 2 {
            mv.variables
                .iter()
                .enumerate()
                .find(|&(idx, v)| !y_used.contains(&idx) && !x_used.contains(&idx) && v.role == VariableRole::Categorical)
                .map(|(idx, _)| vec![idx])
                .unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    let multi_y = y_cols.len() > 1;
    if group_cols.is_empty() && !multi_y {
        return None;
    }
    let mut levels: Vec<Vec<String>> = Vec::new();
    for (y_slot, &y_col) in y_cols.iter().enumerate() {
        let Some(y_var) = mv.variables.get(y_col) else {
            continue;
        };
        let mut seen: BTreeSet<Vec<String>> = BTreeSet::new();
        for row in 0..mv.row_count() {
            if y_var.cells.get(row).and_then(Cell::active_number).is_none() {
                continue;
            }
            if !x_cols.iter().all(|&xc| mv.variables.get(xc).and_then(|v| v.cells.get(row)).and_then(Cell::active_number).is_some()) {
                continue;
            }
            let Some(tokens) = group_cols
                .iter()
                .map(|&gc| mv.variables.get(gc).and_then(|v| v.cells.get(row)).and_then(mv_active_token))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            seen.insert(tokens);
        }
        let mut y_keys: Vec<Vec<String>> = seen.into_iter().collect();
        if !group_cols.is_empty() {
            sort_mv_group_keys(mv, &group_cols, &mut y_keys);
        }
        for mut key in y_keys {
            if multi_y {
                key.push(format!("__cb_y_{y_slot}"));
            }
            levels.push(key);
        }
    }
    Some(LevelNumbering { columns: group_cols, levels })
}

fn active_mv_km_numbering(mv: &MultipleVariablesTable, selected: &[usize], surv: &SurvivalAnalysisSpec) -> Option<LevelNumbering> {
    let SurvivalAnalysisSpec::KaplanMeier {
        mv_time_column,
        mv_status_column,
        mv_group_column,
        mv_status_columns,
        mv_group_columns,
        status_codes,
        ..
    } = surv
    else {
        return None;
    };
    let (mv_time_column, mv_status_column, mv_group_column) = (*mv_time_column, *mv_status_column, *mv_group_column);
    let pool = mv_selected_pool(selected, mv.variables.len());
    let explicit_groups: Vec<usize> = if !mv_group_columns.is_empty() { mv_group_columns.clone() } else { mv_group_column.into_iter().collect() };
    let ev_code = curvebook_doc::SurvivalStatusCodes::effective_event(status_codes.as_ref());
    let cen_code = curvebook_doc::SurvivalStatusCodes::effective_censored(status_codes.as_ref());
    let is_binary_status = |col: usize| -> bool {
        let Some(var) = mv.variables.get(col) else {
            return false;
        };
        if var.role == VariableRole::Categorical {
            return false;
        }
        let mut saw = false;
        for c in &var.cells {
            if c.active_number().is_some() || c.active_text().is_some() {
                saw = true;
                if !ev_code.matches_cell(c) && !cen_code.matches_cell(c) {
                    return false;
                }
            }
        }
        saw
    };
    let status_cols: Vec<usize> = if !mv_status_columns.is_empty() {
        let mut uniq = Vec::with_capacity(mv_status_columns.len());
        for &s in mv_status_columns {
            if !uniq.contains(&s) {
                uniq.push(s);
            }
        }
        uniq
    } else if let Some(s) = mv_status_column {
        vec![s]
    } else {
        let cands: Vec<usize> =
            pool.iter().copied().filter(|&i| Some(i) != mv_time_column && !explicit_groups.contains(&i) && is_binary_status(i)).collect();
        let pref =
            cands.iter().copied().find(|&i| mv.variables.get(i).is_some_and(|v| mv_title_has_any(&v.title, &["status", "event", "censor", "death"])));
        vec![pref.or_else(|| cands.first().copied())?]
    };
    let time_col = match mv_time_column {
        Some(t) => t,
        None => {
            let cands: Vec<usize> =
                pool.iter()
                    .copied()
                    .filter(|&i| {
                        !status_cols.contains(&i)
                            && !explicit_groups.contains(&i)
                            && mv.variables.get(i).is_some_and(|v| {
                                v.role != VariableRole::Categorical && v.cells.iter().filter_map(Cell::active_number).any(|x| x >= 0.0)
                            })
                    })
                    .collect();
            let pref = cands.iter().copied().find(|&i| {
                mv.variables.get(i).is_some_and(|v| mv_title_has_any(&v.title, &["time", "surv", "follow", "dur", "day", "month", "year"]))
            });
            pref.or_else(|| cands.first().copied())?
        }
    };
    let group_cols: Vec<usize> = if !explicit_groups.is_empty() {
        let mut uniq = Vec::with_capacity(explicit_groups.len());
        for &g in &explicit_groups {
            if g != time_col && !status_cols.contains(&g) && !uniq.contains(&g) {
                uniq.push(g);
            }
        }
        uniq
    } else if mv_time_column.is_none() || (mv_status_column.is_none() && mv_status_columns.is_empty()) || !selected.is_empty() {
        pool.iter()
            .copied()
            .find(|&i| i != time_col && !status_cols.contains(&i) && mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    if group_cols.is_empty() {
        return None;
    }
    let multi_status = status_cols.len() > 1;
    let mut levels: Vec<Vec<String>> = Vec::new();
    for (s_slot, &s_col) in status_cols.iter().enumerate() {
        let mut seen: BTreeSet<Vec<String>> = BTreeSet::new();
        for row in 0..mv.row_count() {
            let t_ok = mv.variables.get(time_col).and_then(|v| v.cells.get(row)).and_then(Cell::active_number).is_some_and(|t| t >= 0.0);
            let s_ok = mv.variables.get(s_col).and_then(|v| v.cells.get(row)).and_then(Cell::active_number).is_some();
            if !t_ok || !s_ok {
                continue;
            }
            let Some(tokens) = group_cols
                .iter()
                .map(|&gc| mv.variables.get(gc).and_then(|v| v.cells.get(row)).and_then(mv_active_token))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            seen.insert(tokens);
        }
        let mut s_keys: Vec<Vec<String>> = seen.into_iter().collect();
        sort_mv_group_keys(mv, &group_cols, &mut s_keys);
        for mut key in s_keys {
            if multi_status {
                key.push(format!("__cb_s_{s_slot}"));
            }
            levels.push(key);
        }
    }
    Some(LevelNumbering { columns: group_cols, levels })
}

fn active_mv_cr_numbering(mv: &MultipleVariablesTable, selected: &[usize], cr: &CompetingRisksSpec) -> Option<LevelNumbering> {
    let n_vars = mv.variables.len();
    let pool = mv_selected_pool(selected, n_vars);
    let numeric_cols: Vec<usize> = pool.iter().copied().filter(|&i| mv.variables.get(i).is_some_and(is_mv_numeric)).collect();
    let time_col = cr.time_column.or_else(|| {
        numeric_cols
            .iter()
            .copied()
            .find(|&i| mv.variables.get(i).is_some_and(|v| mv_title_has_any(&v.title, &["time", "surv", "follow", "dur"])))
            .or_else(|| numeric_cols.first().copied())
    })?;
    let status_col = cr.status_column.or_else(|| {
        numeric_cols
            .iter()
            .copied()
            .find(|&i| i != time_col && mv.variables.get(i).is_some_and(|v| mv_title_has_any(&v.title, &["status", "event", "cause", "censor"])))
            .or_else(|| numeric_cols.iter().copied().find(|&i| i != time_col))
    })?;
    let gc = cr.group_column.or_else(|| {
        pool.iter().copied().find(|&i| i != time_col && i != status_col && mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical))
    })?;
    let gvar = mv.variables.get(gc)?;
    let valid_code = |code: f64| -> bool {
        (code - cr.censored_code).abs() <= 1e-9
            || (code - cr.primary_event_code).abs() <= 1e-9
            || cr.competing_event_code.is_none_or(|c| (code - c).abs() <= 1e-9)
    };
    let mut present: HashSet<String> = HashSet::new();
    let mut entry_order: Vec<String> = Vec::new();
    for row in 0..mv.row_count() {
        let t_ok = mv.variables.get(time_col).and_then(|v| v.cells.get(row)).and_then(Cell::active_number).is_some_and(|t| t >= 0.0);
        let s_ok = mv.variables.get(status_col).and_then(|v| v.cells.get(row)).and_then(Cell::active_number).is_some_and(valid_code);
        if !t_ok || !s_ok {
            continue;
        }
        if let Some(tok) = gvar.cells.get(row).and_then(mv_active_token)
            && present.insert(tok.clone())
        {
            entry_order.push(tok);
        }
    }
    let mut ordered = Vec::with_capacity(present.len());
    let mut seen: HashSet<String> = HashSet::with_capacity(present.len());
    for lvl in gvar.ordered_levels() {
        if present.contains(&lvl.level) && seen.insert(lvl.level.clone()) {
            ordered.push(lvl.level);
        }
    }
    for tok in entry_order {
        if seen.insert(tok.clone()) {
            ordered.push(tok);
        }
    }
    Some(LevelNumbering::single(gc, ordered))
}

fn collect_active_finite_numbers(ds: &DataSheet) -> Vec<f64> {
    let mut out = Vec::new();
    match &ds.archetype {
        TableArchetype::Xy(t) => collect_columns_numbers(&t.data_sets, &mut out),
        TableArchetype::Column(t) => collect_columns_numbers(&t.data_sets, &mut out),
        TableArchetype::Grouped(t) => collect_columns_numbers(&t.data_sets, &mut out),
        TableArchetype::Contingency(t) => collect_columns_numbers(&t.data_sets, &mut out),
        TableArchetype::PartsOfWhole(t) => collect_columns_numbers(&t.data_sets, &mut out),
        TableArchetype::Survival(t) => {
            for c in &t.times {
                if let Some(v) = c.active_number() {
                    out.push(v);
                }
            }
        }
        TableArchetype::MultipleVariables(t) => {
            for v in &t.variables {
                for c in &v.cells {
                    if let Some(num) = c.active_number() {
                        out.push(num);
                    }
                }
            }
        }
        TableArchetype::Nested(t) => {
            for g in &t.groups {
                for row in &g.cells {
                    for c in row {
                        if let Some(num) = c.active_number() {
                            out.push(num);
                        }
                    }
                }
            }
        }
    }
    out
}

fn collect_columns_numbers(cols: &[DataSetColumn], out: &mut Vec<f64>) {
    for col in cols {
        for row in &col.cells {
            for c in row {
                if let Some(v) = c.active_number() {
                    out.push(v);
                }
            }
        }
    }
}

fn extract_builtin_summary(stats: &DistSummary, kind: BuiltinSimSummary) -> Option<f64> {
    match kind {
        BuiltinSimSummary::Mean => Some(stats.mean),
        BuiltinSimSummary::Sd => stats.sd,
        BuiltinSimSummary::Median => Some(stats.median),
    }
}

pub(super) fn evaluate_hit_rules(rules: &[MonteCarloHitRule], values: &[f64]) -> bool {
    for rule in rules {
        let Some(&val) = values.get(rule.scalar_index) else {
            return false;
        };
        if !val.is_finite() {
            return false;
        }
        let passed = match rule.op {
            MonteCarloHitOp::LessThan => val < rule.threshold,
            MonteCarloHitOp::LessOrEqual => val <= rule.threshold,
            MonteCarloHitOp::GreaterThan => val > rule.threshold,
            MonteCarloHitOp::GreaterOrEqual => val >= rule.threshold,
            MonteCarloHitOp::Between => rule.upper_threshold.is_some_and(|hi| val >= rule.threshold && val <= hi),
        };
        if !passed {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, ColumnTable, DataSheet, ResultSheet, TableArchetype, TwoGroupSpec};

    #[test]
    fn assemble_scratch_doc_unfreezes_chain_result_sheets() {
        let mut col = ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 3).expect("col");
        for r in 0..3 {
            col.data_sets[0].cells[r][0] = Cell::number(r as f64);
            col.data_sets[1].cells[r][0] = Cell::number((r + 1) as f64);
        }
        let ds = DataSheet::new("ds-mc", "MC Data", TableArchetype::Column(col)).expect("ds");
        let spec = AnalysisSpec::new("res-mc", "ds-mc", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("spec");
        let mut rs = ResultSheet::new(spec).expect("rs");
        rs.frozen = true;
        rs.status = ResultStatus::FrozenStale;

        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_result_sheet(rs).expect("add rs");

        let ordered = [SheetId::new("res-mc")];
        let chain_set: HashSet<SheetId> = ordered.iter().cloned().collect();
        let scratch = assemble_scratch_doc(&doc, &SheetId::new("ds-mc"), &chain_set, &ordered).expect("scratch");
        let chain_rs = scratch.result_sheet(&SheetId::new("res-mc")).expect("chain rs");
        assert!(!chain_rs.frozen, "Monte Carlo scratch doc must clear frozen on chain result sheets");
        assert_eq!(chain_rs.status, ResultStatus::Dirty, "FrozenStale chain member must normalize to Dirty in scratch doc");
    }
}
