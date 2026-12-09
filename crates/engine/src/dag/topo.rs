//! Topological sorting and acyclicity validation for the project sheet DAG.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use curvebook_doc::{HookSource, LayoutItem, LinkSource, ProjectDocument, SheetId, SheetIndex};
use curvebook_transform::detect_link_cycles;

use crate::EngineError;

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
    check_explicit_self_cycles(doc)?;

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

    // Chained ResultSheets with unpinned InfoConstant hooks resolve their InfoSheet by walking
    // back to the origin DataSheet; keep that edge explicit even if intermediate sheets are frozen.
    let mut origin_info_cache: HashMap<&SheetId, Option<&SheetId>> = HashMap::new();
    for rs in &doc.result_sheets {
        if rs.analysis.kind.hooked_sources().iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: None, .. }))
            && let Some(src_id) = rs.analysis.source_sheet_id.as_ref()
            && let Some(origin_info) = walk_origin_info_sheet_id_indexed(&index, src_id, &mut origin_info_cache)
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
        }
    }
    Ok(())
}

/// Validate that candidate `spec` on `graph_id` introduces no self-reference or dependency cycle.
pub(crate) fn validate_graph_spec_acyclic(doc: &ProjectDocument, graph_id: &SheetId, spec: &curvebook_doc::GraphSpec) -> Result<(), EngineError> {
    let index = doc.sheet_index();
    let default_info = index.default_info_sheet_id();
    let paired_info = index.paired_info_sheet_id(&spec.primary_source_sheet_id).or(default_info);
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
    validate_spec_deps_acyclic(&index, graph_id, deps, "graph")
}

/// Validate that candidate `spec` on `layout_id` introduces no self-reference or dependency cycle.
pub(crate) fn validate_layout_spec_acyclic(doc: &ProjectDocument, layout_id: &SheetId, spec: &curvebook_doc::LayoutSpec) -> Result<(), EngineError> {
    let index = doc.sheet_index();
    let default_info = index.default_info_sheet_id();
    let mut deps = Vec::new();
    for item in &spec.items {
        match item {
            curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } => deps.push(graph_sheet_id.clone()),
            curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } => deps.push(source_sheet_id.clone()),
            curvebook_doc::LayoutItem::TextCallout { .. } | curvebook_doc::LayoutItem::EmbeddedImage { .. } => {}
        }
    }
    for hook in spec.inline_hooks() {
        push_spec_hook_dep(&mut deps, &hook, default_info);
    }
    validate_spec_deps_acyclic(&index, layout_id, deps, "layout")
}
