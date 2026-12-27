//! Downstream analysis-chain discovery, topological ordering, scratch-document assembly, and scalar extraction.
//!
//! # References
//! - Metropolis, N., & Ulam, S. (1949). The Monte Carlo method. *Journal of the American
//!   Statistical Association*, 44(247), 335–341. <https://doi.org/10.1080/01621459.1949.10483310>
//! - Motulsky, H. J., & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear
//!   and Nonlinear Regression: A Practical Guide to Curve Fitting*. Oxford University Press.

use std::collections::{HashMap, HashSet, VecDeque};

use curvebook_doc::{
    AnalysisKind, ChecklistStatus, DataSetColumn, DataSheet, MonteCarloHitOp, MonteCarloHitRule, MonteCarloSpec, ProjectDocument, ResultCell,
    ResultSheet, ResultStatus, SheetId, TableArchetype,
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
    while let Some(next) = ready.first().cloned() {
        ready.remove(0);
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
            out.push(ResolvedTrackedScalar {
                label: ts.label.clone(),
                target_sheet_id: target,
                parameter_key: ts.parameter_key.clone(),
                data_set_index: ts.data_set_index,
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
                    ResolvedTrackedScalar { label, target_sheet_id: Some(ds_id.clone()), parameter_key: key, data_set_index, builtin_fallback: None }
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
        builtin_fallback: Some(BuiltinSimSummary::Mean),
    }];
    if collect_active_finite_numbers(source_ds).len() >= 2 {
        defaults.push(ResolvedTrackedScalar {
            label: String::from("Simulated SD"),
            target_sheet_id: None,
            parameter_key: String::from("Simulated SD"),
            data_set_index: None,
            builtin_fallback: Some(BuiltinSimSummary::Sd),
        });
    }
    defaults.push(ResolvedTrackedScalar {
        label: String::from("Simulated Median"),
        target_sheet_id: None,
        parameter_key: String::from("Simulated Median"),
        data_set_index: None,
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
        let val = ts.target_sheet_id.as_ref().and_then(|sid| scratch.result_sheet(sid)).and_then(|rs| {
            rs.lookup_scalar(&ts.parameter_key, ts.data_set_index).or_else(|| {
                if ts.data_set_index.is_none() {
                    rs.scalars
                        .iter()
                        .find(|s| s.key == ts.parameter_key)
                        .or_else(|| rs.scalars.iter().find(|s| s.key.eq_ignore_ascii_case(&ts.parameter_key)))
                        .map(|s| s.value)
                } else {
                    rs.scalars
                        .iter()
                        .find(|s| s.data_set_index == ts.data_set_index && s.key.eq_ignore_ascii_case(&ts.parameter_key))
                        .map(|s| s.value)
                }
            })
        });
        out.push(val.filter(|v| v.is_finite()));
    }
    out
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
