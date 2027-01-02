//! Topological sorting and acyclicity validation for the project sheet DAG.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use curvebook_doc::project::{collect_graph_spec_deps, collect_layout_spec_deps};
use curvebook_doc::{HookSource, ProjectDocument, SheetId, SheetIndex};
use curvebook_transform::detect_link_cycles;

use crate::EngineError;

fn walk_origin_info_sheet_id_indexed<'a>(
    index: &SheetIndex<'a>,
    start_id: &'a SheetId,
    cache: &mut HashMap<&'a SheetId, Option<&'a SheetId>>,
) -> Option<&'a SheetId> {
    if let Some(&cached) = cache.get(start_id) {
        return cached;
    }
    let mut cursor = start_id;
    let mut trail: Vec<&'a SheetId> = Vec::new();
    let mut seen: HashSet<&'a SheetId> = HashSet::new();
    let mut resolved = None;
    while seen.insert(cursor) {
        if let Some(&cached) = cache.get(cursor) {
            resolved = cached;
            break;
        }
        if let Some(ds) = index.data_sheet(cursor) {
            trail.push(cursor);
            if let Some(ref id) = ds.info_sheet_id
                && index.info_sheet(id).is_some()
            {
                resolved = Some(id);
            }
            break;
        }
        if let Some(res) = index.result_sheet(cursor) {
            trail.push(cursor);
            let Some(next) = res.analysis.source_sheet_id.as_ref() else {
                break;
            };
            cursor = next;
        } else {
            break;
        }
    }
    for id in trail {
        cache.insert(id, resolved);
    }
    resolved
}

pub(super) type DependentsMap = BTreeMap<SheetId, Vec<SheetId>>;

/// Compute a deterministic topological evaluation order for all sheets in `doc`.
///
/// # Errors
/// Returns [`EngineError`] if any link cycle, self-reference, or cross-sheet dependency cycle exists.
pub fn topological_order(doc: &ProjectDocument) -> Result<Vec<SheetId>, EngineError> {
    topological_order_with_dependents(doc).map(|(order, _)| order)
}

pub(super) fn topological_order_with_dependents(doc: &ProjectDocument) -> Result<(Vec<SheetId>, DependentsMap), EngineError> {
    detect_link_cycles(&doc.data_sheets)
        .map_err(|err| EngineError::with_code(crate::ErrorCode::CycleDetected, format!("link cycle detected: {err}")))?;

    let index = doc.sheet_index();
    let upstream = index.all_upstream_dependencies();
    let node_count = upstream.len();

    // Assign dense integer indices `0..node_count` in deterministic sorted `SheetId` order so
    // Kahn's algorithm operates over flat vectors while preserving exact deterministic tie-breaking.
    let ordered_ids: Vec<&SheetId> = upstream.keys().collect();
    let mut id_to_idx: HashMap<&SheetId, usize> = HashMap::with_capacity(node_count);
    for (idx, &id) in ordered_ids.iter().enumerate() {
        id_to_idx.insert(id, idx);
    }

    let mut in_degree: Vec<usize> = vec![0; node_count];
    let mut adj_children: Vec<Vec<usize>> = vec![Vec::new(); node_count];
    let mut dependents: BTreeMap<SheetId, Vec<SheetId>> = BTreeMap::new();
    for &id in &ordered_ids {
        dependents.insert(id.clone(), Vec::new());
    }

    for (child_idx, (id, deps)) in upstream.iter().enumerate() {
        let mut existing_deg = 0usize;
        for dep in deps {
            if dep == id {
                return Err(EngineError::with_code(crate::ErrorCode::CycleDetected, format!("self-referential dependency detected on sheet `{id}`")));
            }
            if let Some(&dep_idx) = id_to_idx.get(dep) {
                existing_deg = existing_deg.saturating_add(1);
                if let Some(children) = adj_children.get_mut(dep_idx) {
                    children.push(child_idx);
                }
            }
            dependents.entry(dep.clone()).or_default().push(id.clone());
        }
        if let Some(deg) = in_degree.get_mut(child_idx) {
            *deg = existing_deg;
        }
    }

    let mut queue: VecDeque<usize> = in_degree.iter().enumerate().filter_map(|(idx, &deg)| (deg == 0).then_some(idx)).collect();
    let mut order = Vec::with_capacity(node_count);

    while let Some(curr_idx) = queue.pop_front() {
        if let Some(&curr_id) = ordered_ids.get(curr_idx) {
            order.push(curr_id.clone());
        }
        if let Some(children) = adj_children.get(curr_idx) {
            for &child_idx in children {
                if let Some(deg) = in_degree.get_mut(child_idx) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        queue.push_back(child_idx);
                    }
                }
            }
        }
    }

    if order.len() != node_count {
        return Err(EngineError::with_code(crate::ErrorCode::CycleDetected, "cyclic dependency detected across project sheets"));
    }

    // Chained ResultSheets with unpinned InfoConstant hooks (or formula-based transforms that read
    // `primary_info_sheet()`) resolve their InfoSheet by walking back to the origin DataSheet; keep
    // that edge explicit even if intermediate sheets are frozen.
    let mut origin_info_cache: HashMap<&SheetId, Option<&SheetId>> = HashMap::new();
    for rs in &doc.result_sheets {
        let reads_origin_info = rs.analysis.kind.hooked_sources().iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: None, .. }))
            || matches!(
                &rs.analysis.kind,
                curvebook_doc::AnalysisKind::Transform(
                    curvebook_doc::TransformAnalysisSpec::Math { .. }
                        | curvebook_doc::TransformAnalysisSpec::SelectAndTransform { filter_formula: Some(_), .. }
                )
            )
            || matches!(
                &rs.analysis.kind,
                curvebook_doc::AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::SelectAndTransform { derived_columns, .. })
                    if !derived_columns.is_empty()
            );
        if reads_origin_info
            && let Some(src_id) = rs.analysis.source_sheet_id.as_ref()
            && let Some(origin_info) = walk_origin_info_sheet_id_indexed(&index, src_id, &mut origin_info_cache)
        {
            dependents.entry(origin_info.clone()).or_default().push(rs.id.clone());
        }
    }

    Ok((order, dependents))
}

fn validate_spec_deps_acyclic(index: &SheetIndex<'_>, sheet_id: &SheetId, spec_deps: Vec<SheetId>, kind: &str) -> Result<(), EngineError> {
    if spec_deps.iter().any(|dep| dep == sheet_id) {
        return Err(EngineError::with_code(
            crate::ErrorCode::CycleDetected,
            format!("self-referential dependency detected on {kind} sheet `{sheet_id}`"),
        ));
    }
    let mut visited: HashSet<SheetId> = HashSet::new();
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
        for up in index.upstream_dependencies(&curr) {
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
            curvebook_doc::HookSource::FileConstant(_) => {}
        }
    }
    Ok(())
}

/// Validate that candidate `spec` on `graph_id` introduces no self-reference or dependency cycle.
pub(crate) fn validate_graph_spec_acyclic(doc: &ProjectDocument, graph_id: &SheetId, spec: &curvebook_doc::GraphSpec) -> Result<(), EngineError> {
    let index = doc.sheet_index();
    let default_info = index.default_info_sheet_id();
    let paired_info = index.paired_info_sheet_id(&spec.primary_source_sheet_id).or(default_info);
    let deps = collect_graph_spec_deps(spec, paired_info);
    validate_spec_deps_acyclic(&index, graph_id, deps, "graph")
}

/// Validate that candidate `spec` on `layout_id` introduces no self-reference or dependency cycle.
pub(crate) fn validate_layout_spec_acyclic(doc: &ProjectDocument, layout_id: &SheetId, spec: &curvebook_doc::LayoutSpec) -> Result<(), EngineError> {
    let index = doc.sheet_index();
    let default_info = index.default_info_sheet_id();
    let deps = collect_layout_spec_deps(spec, default_info);
    validate_spec_deps_acyclic(&index, layout_id, deps, "layout")
}
