//! Navigator tree, family dependency, subtitle, disambiguation, and portfolio card builders.

use super::{
    BTreeMap, BTreeSet, ChecklistStatus, DataSheet, DiagnosticPlotKind, GallerySortOrder, GraphKind, GraphSheet, GraphSpec, GraphicalDataObject,
    LayoutItem, LinkBorderColor, LinkSource, NavigatorBadge, NavigatorBadgeColor, NavigatorBadgeKind, NavigatorEntry, NavigatorFolder,
    NavigatorNestingMode, PortfolioCard, ProjectDocument, ResultSheet, ResultStatus, Rgba8, SheetDisambiguation, SheetFolderKind, SheetId,
    SheetOrigin, SheetSection, VecDeque,
};

pub(super) fn default_empty_folders() -> Vec<NavigatorFolder> {
    [
        (SheetSection::Data, "Data Tables"),
        (SheetSection::Info, "Info"),
        (SheetSection::Analyses, "Results"),
        (SheetSection::Graphs, "Graphs"),
        (SheetSection::Layouts, "Layouts"),
    ]
    .into_iter()
    .map(|(section, label)| NavigatorFolder { section, label: String::from(label), collapsed: false, entries: Vec::new() })
    .collect()
}

pub(super) fn section_label(section: SheetSection) -> &'static str {
    match section {
        SheetSection::Data => "Data Tables",
        SheetSection::Info => "Info",
        SheetSection::Analyses => "Results",
        SheetSection::Graphs => "Graphs",
        SheetSection::Layouts => "Layouts",
    }
}

pub(super) fn result_is_warning_or_stale(rs: &ResultSheet) -> bool {
    matches!(rs.status, ResultStatus::Dirty | ResultStatus::Failed { .. } | ResultStatus::ImportedStale | ResultStatus::FrozenStale)
        || rs.checklist.iter().any(|c| matches!(c.status, ChecklistStatus::Warn | ChecklistStatus::Violated))
}

#[cfg(test)]
pub(super) fn graph_is_warning_or_stale(doc: &ProjectDocument, gs: &GraphSheet) -> bool {
    graph_is_warning_or_stale_indexed(&doc.sheet_index(), gs)
}

pub(super) fn graph_is_warning_or_stale_indexed(index: &curvebook_doc::SheetIndex<'_>, gs: &GraphSheet) -> bool {
    if !gs.initialized {
        return false;
    }
    let missing_source =
        index.data_sheet(&gs.spec.primary_source_sheet_id).is_none() && index.result_sheet(&gs.spec.primary_source_sheet_id).is_none();
    let is_stale_result = |r: &ResultSheet| {
        matches!(r.status, ResultStatus::Dirty | ResultStatus::Failed { .. } | ResultStatus::ImportedStale | ResultStatus::FrozenStale)
    };
    let stale_overlay = gs.spec.series.iter().any(|s| {
        s.regression_overlay.as_ref().is_some_and(|ro| index.result_sheet(&ro.result_sheet_id).is_none_or(is_stale_result))
            || index.result_sheet(&s.source_sheet_id).is_some_and(is_stale_result)
    });
    missing_source
        || stale_overlay
        || (gs.spec.series.is_empty()
            && gs.spec.annotations.is_empty()
            && !matches!(gs.spec.kind, GraphKind::Diagnostic(_) | GraphKind::MultipleVariables | GraphKind::Histogram))
}

pub(super) fn layout_is_warning_or_stale_indexed(index: &curvebook_doc::SheetIndex<'_>, ls: &curvebook_doc::LayoutSheet) -> bool {
    ls.spec.items.iter().any(|item| match item {
        LayoutItem::LiveGraph { graph_sheet_id, .. } => {
            index.graph_sheet(graph_sheet_id).is_none_or(|gs| !gs.initialized || graph_is_warning_or_stale_indexed(index, gs))
        }
        LayoutItem::LiveTable { source_sheet_id, .. } => {
            index.data_sheet(source_sheet_id).is_none()
                && index.info_sheet(source_sheet_id).is_none()
                && index.result_sheet(source_sheet_id).is_none_or(result_is_warning_or_stale)
        }
        LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => false,
    })
}

pub(super) fn collect_current_family_ids_with_index(doc: &ProjectDocument, index: &curvebook_doc::SheetIndex<'_>) -> BTreeSet<SheetId> {
    let mut ids = BTreeSet::new();
    let Some(anchor) = doc.family_anchor_sheet_id.as_ref().or(doc.active_sheet_id.as_ref()) else {
        return ids;
    };
    ids.insert(anchor.clone());
    let upstream = index.all_upstream_dependencies();
    let downstream = build_downstream_map(&upstream);
    ids.extend(collect_transitive(anchor, &upstream));
    ids.extend(collect_transitive(anchor, &downstream));
    if let Some(active) = doc.active_sheet_id.as_ref()
        && active != anchor
    {
        ids.insert(active.clone());
    }
    ids
}

const fn type_folder_rank(folder: SheetFolderKind) -> usize {
    match folder {
        SheetFolderKind::Graphs => 0,
        SheetFolderKind::Layouts => 1,
        SheetFolderKind::Data => 2,
        SheetFolderKind::Results => 3,
        SheetFolderKind::Info => 4,
    }
}

pub(super) fn sort_portfolio_cards(cards: &mut [PortfolioCard], sort_order: GallerySortOrder) {
    match sort_order {
        GallerySortOrder::NavigatorOrder => cards.sort_by_key(|c| c.navigator_index),
        GallerySortOrder::NameAsc => {
            cards.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.navigator_index.cmp(&b.navigator_index)))
        }
        GallerySortOrder::Type => cards.sort_by(|a, b| {
            type_folder_rank(a.folder)
                .cmp(&type_folder_rank(b.folder))
                .then_with(|| a.badge_label.to_lowercase().cmp(&b.badge_label.to_lowercase()))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then(a.navigator_index.cmp(&b.navigator_index))
        }),
        GallerySortOrder::SeriesOrRows => {
            cards.sort_by(|a, b| {
                b.metric_count
                    .cmp(&a.metric_count)
                    .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                    .then(a.navigator_index.cmp(&b.navigator_index))
            });
        }
    }
}

pub(super) fn build_upstream_map(doc: &ProjectDocument) -> BTreeMap<SheetId, Vec<SheetId>> {
    doc.sheet_index().all_upstream_dependencies()
}

pub(super) fn build_downstream_map(upstream_map: &BTreeMap<SheetId, Vec<SheetId>>) -> BTreeMap<SheetId, Vec<SheetId>> {
    let mut downstream: BTreeMap<SheetId, Vec<SheetId>> = BTreeMap::new();
    for (sheet_id, deps) in upstream_map {
        for dep in deps {
            downstream.entry(dep.clone()).or_default().push(sheet_id.clone());
        }
    }
    for list in downstream.values_mut() {
        list.sort();
        list.dedup();
    }
    downstream
}

pub(super) fn collect_transitive(start: &SheetId, adj: &BTreeMap<SheetId, Vec<SheetId>>) -> BTreeSet<SheetId> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(start.clone());
    while let Some(curr) = queue.pop_front() {
        if let Some(neighbors) = adj.get(&curr) {
            for next in neighbors {
                if next != start && visited.insert(next.clone()) {
                    queue.push_back(next.clone());
                }
            }
        }
    }
    visited
}

/// Collect all downstream dependent sheet IDs transitively relying on `root_id`.
#[must_use]
pub fn collect_downstream_dependents(doc: &ProjectDocument, root_id: &SheetId) -> Vec<SheetId> {
    let upstream = build_upstream_map(doc);
    let downstream = build_downstream_map(&upstream);
    collect_transitive(root_id, &downstream).into_iter().collect()
}

pub(super) fn bfs_distances(start: &SheetId, adj: &BTreeMap<SheetId, Vec<SheetId>>) -> BTreeMap<SheetId, usize> {
    let mut dist = BTreeMap::new();
    let mut queue = VecDeque::new();
    queue.push_back((start.clone(), 0usize));
    while let Some((curr, d)) = queue.pop_front() {
        if let Some(neighbors) = adj.get(&curr) {
            for next in neighbors {
                if next != start && !dist.contains_key(next) {
                    dist.insert(next.clone(), d + 1);
                    queue.push_back((next.clone(), d + 1));
                }
            }
        }
    }
    dist
}

pub fn graph_kind_label(spec: &GraphSpec) -> &'static str {
    match spec.kind {
        GraphKind::Xy => "XY",
        GraphKind::Column => match spec.series.first().map(|s| &s.gdo) {
            Some(GraphicalDataObject::Violin { .. }) => "Violin",
            Some(GraphicalDataObject::Raincloud { .. }) => "Raincloud",
            Some(GraphicalDataObject::BoxAndWhisker { .. }) => "Box Plot",
            Some(GraphicalDataObject::AlignedDotPlot { .. }) => "Dot Plot",
            Some(GraphicalDataObject::FloatingBar { .. }) => "Floating Bar",
            Some(GraphicalDataObject::BeforeAfterLines { .. }) => "Before\u{2013}After",
            Some(GraphicalDataObject::BarWithReplicates { .. }) => "Bar",
            _ => "Column",
        },
        GraphKind::Grouped => "Grouped",
        GraphKind::Contingency => "Contingency",
        GraphKind::PartsOfWhole => "Parts of Whole",
        GraphKind::Survival => "Survival",
        GraphKind::MultipleVariables => "Multivariate",
        GraphKind::Histogram => "Histogram",
        GraphKind::Diagnostic(diag) => match diag {
            DiagnosticPlotKind::Heatmap => "Heatmap",
            DiagnosticPlotKind::Volcano => "Volcano",
            DiagnosticPlotKind::BlandAltman => "Bland\u{2013}Altman",
            DiagnosticPlotKind::RocCurve => "ROC Curve",
            DiagnosticPlotKind::ForestPlot => "Forest Plot",
            DiagnosticPlotKind::ResidualPlot => "Residual Plot",
            DiagnosticPlotKind::NormalQqPlot => "Normal Q\u{2013}Q",
            DiagnosticPlotKind::HomoscedasticityPlot => "Homoscedasticity",
            DiagnosticPlotKind::ActualVsPredictedPlot => "Actual vs. Predicted",
            DiagnosticPlotKind::ResidualVsRowPlot => "Residual vs. Row",
            DiagnosticPlotKind::GapStatisticPlot => "Gap Statistic",
            DiagnosticPlotKind::ParameterCorrelationHeatmap => "Parameter Correlation",
            DiagnosticPlotKind::LognormalQqPlot => "Lognormal Q\u{2013}Q",
            DiagnosticPlotKind::Dendrogram => "Dendrogram",
            DiagnosticPlotKind::PcaBiplot => "PCA Biplot",
            DiagnosticPlotKind::EstimationPlot => "Estimation Plot",
        },
    }
}

fn derive_data_subtitle(titles: &std::collections::HashMap<&SheetId, &str>, s: &DataSheet) -> Option<String> {
    for region in &s.linked_regions {
        match &region.spec.source {
            LinkSource::InternalSheet { sheet_id, .. } => {
                let src_title = titles.get(sheet_id).copied().unwrap_or(sheet_id.as_str());
                return Some(format!("Linked \u{2190} {src_title}"));
            }
            LinkSource::ExternalDelimitedFile { path, .. } => {
                let file_name = path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(path.as_str());
                return Some(format!("Linked \u{2190} {file_name}"));
            }
            LinkSource::ExternalXlsx { path, target, .. } => {
                let file_name = path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(path.as_str());
                return Some(format!("Linked \u{2190} {file_name} \u{00B7} {}", target.display_label()));
            }
            LinkSource::Clipboard => {}
        }
    }
    Some(format!("{} \u{00B7} {}\u{00D7}{}", s.kind().label(), s.archetype.row_count(), s.archetype.column_count()))
}

fn derive_info_subtitle(titles: &std::collections::HashMap<&SheetId, &str>, s: &curvebook_doc::InfoSheet) -> Option<String> {
    let n_const = s.constants.len();
    let const_lbl = if n_const == 1 { String::from("1 constant") } else { format!("{n_const} constants") };
    let paired: Vec<&str> = s.linked_data_sheets.iter().filter_map(|id| titles.get(id).copied()).collect();
    if paired.is_empty() { Some(const_lbl) } else { Some(format!("Paired: {} \u{00B7} {const_lbl}", paired.join(", "))) }
}

fn derive_result_subtitle(titles: &std::collections::HashMap<&SheetId, &str>, s: &ResultSheet) -> Option<String> {
    let short_kind = s.analysis.kind.descriptor().short_label;
    let Some(src_id) = s.analysis.source_sheet_id.as_ref() else {
        return if s.is_imported() { Some(format!("Imported \u{00B7} {short_kind}")) } else { Some(String::from(short_kind)) };
    };
    let src_title = titles.get(src_id).copied().unwrap_or(src_id.as_str());
    if s.analysis.custom_title.is_some() { Some(format!("From {src_title} \u{00B7} {short_kind}")) } else { Some(format!("From {src_title}")) }
}

fn derive_graph_subtitle(
    titles: &std::collections::HashMap<&SheetId, &str>,
    results: &std::collections::HashMap<&SheetId, &ResultSheet>,
    gs: &GraphSheet,
) -> Option<String> {
    let base_kind = graph_kind_label(&gs.spec);
    let linked_result_id = gs
        .spec
        .series
        .iter()
        .find_map(|ser| ser.regression_overlay.as_ref().map(|ov| &ov.result_sheet_id))
        .or_else(|| gs.spec.comparisons.first().map(|c| &c.result_sheet_id))
        .or_else(|| gs.spec.compact_letter_display.as_ref().map(|c| &c.result_sheet_id));
    let kind_part = match linked_result_id.and_then(|rid| results.get(rid).copied()) {
        Some(rs) => format!("{base_kind} + {}", rs.analysis.kind.descriptor().short_label),
        None => String::from(base_kind),
    };
    let src_title = titles.get(&gs.spec.primary_source_sheet_id).copied().map(str::trim).filter(|t| !t.is_empty());
    let norm_title = gs.title.trim().to_lowercase();
    let norm_src = src_title.map(str::to_lowercase);
    let norm_kind = kind_part.to_lowercase();

    match (src_title, norm_src.as_deref() == Some(norm_title.as_str()), norm_kind == norm_title) {
        (Some(src), false, false) => Some(format!("{src} \u{00B7} {kind_part}")),
        (Some(src), false, true) => Some(format!("From {src}")),
        (_, true, false) | (None, _, false) => Some(kind_part),
        (Some(src), true, true) => Some(format!("From {src}")),
        (None, _, true) => None,
    }
}

fn derive_layout_subtitle(ls: &curvebook_doc::LayoutSheet) -> Option<String> {
    let n = ls.spec.items.len();
    Some(if n == 1 { String::from("1 panel") } else { format!("{n} panels") })
}

fn collision_hint_suffix(doc: &ProjectDocument, section: SheetSection, id: &SheetId) -> Option<String> {
    match section {
        SheetSection::Analyses => doc.result_sheet(id).and_then(|rs| {
            (!rs.analysis.selected_data_sets.is_empty()).then(|| {
                let cols: Vec<String> = rs.analysis.selected_data_sets.iter().map(|i| format!("{}", i + 1)).collect();
                format!("cols {}", cols.join(", "))
            })
        }),
        SheetSection::Graphs => doc.graph_sheet(id).map(|gs| {
            let n = gs.spec.series.len();
            if n == 1 { String::from("1 series") } else { format!("{n} series") }
        }),
        SheetSection::Layouts => doc.layout_sheet(id).map(|ls| format!("{}x{}", ls.spec.width, ls.spec.height)),
        SheetSection::Data | SheetSection::Info => None,
    }
}

const fn section_ord(section: SheetSection) -> u8 {
    match section {
        SheetSection::Data => 0,
        SheetSection::Info => 1,
        SheetSection::Analyses => 2,
        SheetSection::Graphs => 3,
        SheetSection::Layouts => 4,
    }
}

/// Compute per-sheet disambiguation metadata (`subtitle` and `has_duplicate_title`) across all sections (`R20.12`).
#[must_use]
pub fn compute_sheet_disambiguation(doc: &ProjectDocument) -> BTreeMap<SheetId, SheetDisambiguation> {
    let total = doc.total_sheet_count();
    let mut titles: std::collections::HashMap<&SheetId, &str> = std::collections::HashMap::with_capacity(total);
    let mut results: std::collections::HashMap<&SheetId, &ResultSheet> = std::collections::HashMap::with_capacity(doc.result_sheets.len());
    for s in &doc.data_sheets {
        titles.insert(&s.id, &s.title);
    }
    for s in &doc.info_sheets {
        titles.insert(&s.id, &s.title);
    }
    for s in &doc.result_sheets {
        titles.insert(&s.id, s.title());
        results.insert(&s.id, s);
    }
    for s in &doc.graph_sheets {
        titles.insert(&s.id, &s.title);
    }
    for s in &doc.layout_sheets {
        titles.insert(&s.id, &s.title);
    }

    let mut title_counts: BTreeMap<(u8, String), usize> = BTreeMap::new();
    let mut rows: Vec<(SheetId, SheetSection, String, Option<String>)> = Vec::with_capacity(total);

    let mut push_row = |id: &SheetId, section: SheetSection, title: &str, subtitle: Option<String>| {
        let norm_title = title.trim().to_lowercase();
        *title_counts.entry((section_ord(section), norm_title.clone())).or_insert(0) += 1;
        rows.push((id.clone(), section, norm_title, subtitle));
    };

    for s in &doc.data_sheets {
        push_row(&s.id, SheetSection::Data, &s.title, derive_data_subtitle(&titles, s));
    }
    for s in &doc.info_sheets {
        push_row(&s.id, SheetSection::Info, &s.title, derive_info_subtitle(&titles, s));
    }
    for s in &doc.result_sheets {
        push_row(&s.id, SheetSection::Analyses, s.title(), derive_result_subtitle(&titles, s));
    }
    for s in &doc.graph_sheets {
        push_row(&s.id, SheetSection::Graphs, &s.title, derive_graph_subtitle(&titles, &results, s));
    }
    for s in &doc.layout_sheets {
        push_row(&s.id, SheetSection::Layouts, &s.title, derive_layout_subtitle(s));
    }

    let mut out: BTreeMap<SheetId, SheetDisambiguation> = BTreeMap::new();
    let mut collision_groups: BTreeMap<(u8, String, String), (SheetSection, Vec<SheetId>)> = BTreeMap::new();
    for (id, section, norm_title, subtitle) in rows {
        let sec_k = section_ord(section);
        let has_dup = title_counts.get(&(sec_k, norm_title.clone())).copied().unwrap_or(0) >= 2;
        if has_dup {
            let sub_key = subtitle.as_deref().unwrap_or("").to_lowercase();
            collision_groups.entry((sec_k, norm_title, sub_key)).or_insert_with(|| (section, Vec::new())).1.push(id.clone());
        }
        out.insert(id, SheetDisambiguation { subtitle, has_duplicate_title: has_dup });
    }

    // Break residual (section, title, subtitle) collisions deterministically without showing raw SheetIds.
    for (_, (section, group)) in collision_groups {
        if group.len() < 2 {
            continue;
        }
        let hints: Vec<Option<String>> = group.iter().map(|id| collision_hint_suffix(doc, section, id)).collect();
        let unique_hints: BTreeSet<&str> = hints.iter().filter_map(|h| h.as_deref()).collect();
        let hints_all_distinct = hints.iter().all(Option::is_some) && unique_hints.len() == group.len();
        for (idx, id) in group.iter().enumerate() {
            if let Some(entry) = out.get_mut(id) {
                let suffix = if hints_all_distinct { hints.get(idx).and_then(Clone::clone).unwrap_or_default() } else { format!("#{}", idx + 1) };
                entry.subtitle = Some(match &entry.subtitle {
                    Some(base) if !base.is_empty() => format!("{base} \u{00B7} {suffix}"),
                    _ => suffix,
                });
            }
        }
    }
    out
}

pub(super) fn build_raw_entries(doc: &ProjectDocument, up_set: &BTreeSet<SheetId>, down_set: &BTreeSet<SheetId>) -> Vec<NavigatorEntry> {
    let mut entries = Vec::with_capacity(doc.total_sheet_count());
    let active = doc.active_sheet_id.as_ref();
    let ctx = FamilyHighlightCtx { active, up_set, down_set };
    let disambig = compute_sheet_disambiguation(doc);

    for s in &doc.data_sheets {
        entries.push(build_data_entry(s, active, up_set, down_set, disambig.get(&s.id)));
    }
    for s in &doc.info_sheets {
        entries.push(build_simple_entry(
            SimpleSheetSummary {
                id: &s.id,
                section: SheetSection::Info,
                title: &s.title,
                disambig: disambig.get(&s.id),
                color_tag: s.color_tag,
                floating_note_count: s.floating_notes.len(),
                origin: s.origin.as_ref(),
            },
            &ctx,
        ));
    }
    for s in &doc.result_sheets {
        entries.push(build_result_entry(s, active, up_set, down_set, disambig.get(&s.id)));
    }
    for s in &doc.graph_sheets {
        entries.push(build_simple_entry(
            SimpleSheetSummary {
                id: &s.id,
                section: SheetSection::Graphs,
                title: &s.title,
                disambig: disambig.get(&s.id),
                color_tag: s.color_tag,
                floating_note_count: s.floating_notes.len(),
                origin: s.origin.as_ref(),
            },
            &ctx,
        ));
    }
    for s in &doc.layout_sheets {
        entries.push(build_simple_entry(
            SimpleSheetSummary {
                id: &s.id,
                section: SheetSection::Layouts,
                title: &s.title,
                disambig: disambig.get(&s.id),
                color_tag: s.color_tag,
                floating_note_count: s.floating_notes.len(),
                origin: s.origin.as_ref(),
            },
            &ctx,
        ));
    }
    entries
}

struct FamilyHighlightCtx<'a> {
    active: Option<&'a SheetId>,
    up_set: &'a BTreeSet<SheetId>,
    down_set: &'a BTreeSet<SheetId>,
}

struct SimpleSheetSummary<'a> {
    id: &'a SheetId,
    section: SheetSection,
    title: &'a str,
    disambig: Option<&'a SheetDisambiguation>,
    color_tag: Option<Rgba8>,
    floating_note_count: usize,
    origin: Option<&'a SheetOrigin>,
}

fn build_data_entry(
    s: &DataSheet,
    active: Option<&SheetId>,
    up_set: &BTreeSet<SheetId>,
    down_set: &BTreeSet<SheetId>,
    disambig: Option<&SheetDisambiguation>,
) -> NavigatorEntry {
    let is_up = up_set.contains(&s.id);
    let is_down = down_set.contains(&s.id);
    let mut link_colors = Vec::new();
    let mut badges = Vec::new();

    if s.frozen {
        badges.push(NavigatorBadge::new(NavigatorBadgeKind::Frozen, NavigatorBadgeColor::Charcoal, "Frozen"));
    }

    for region in &s.linked_regions {
        if let Some(color) = region.border_color() {
            if !link_colors.contains(&color) {
                link_colors.push(color);
            }
            let badge = match color {
                LinkBorderColor::Blue => NavigatorBadge::new(NavigatorBadgeKind::InternalTableLink, NavigatorBadgeColor::Blue, "Live Table Link"),
                LinkBorderColor::Green => {
                    NavigatorBadge::new(NavigatorBadgeKind::AnalyzableResultLink, NavigatorBadgeColor::Green, "Live Result Link")
                }
                LinkBorderColor::Red => NavigatorBadge::new(NavigatorBadgeKind::TerminalResultLink, NavigatorBadgeColor::Red, "Terminal Result Link"),
                LinkBorderColor::Charcoal => NavigatorBadge::new(NavigatorBadgeKind::LiveFileLink, NavigatorBadgeColor::Charcoal, "Live File Link"),
            };
            if !badges.iter().any(|b| b.kind == badge.kind) {
                badges.push(badge);
            }
        }
    }

    NavigatorEntry {
        sheet_id: s.id.clone(),
        section: SheetSection::Data,
        title: s.title.clone(),
        subtitle: disambig.and_then(|d| d.subtitle.clone()),
        has_duplicate_title: disambig.is_some_and(|d| d.has_duplicate_title),
        is_active: active == Some(&s.id),
        is_bold: active == Some(&s.id) || is_up || is_down,
        is_upstream_dependency: is_up,
        is_downstream_dependent: is_down,
        is_frozen: s.frozen,
        is_dirty: false,
        archetype_label: Some(String::from(s.kind().label())),
        parent_sheet_id: None,
        nesting_depth: 0,
        color_tag: s.color_tag,
        link_colors,
        badges,
        floating_note_count: s.floating_notes.len(),
        origin: s.origin.clone(),
    }
}

fn build_result_entry(
    s: &ResultSheet,
    active: Option<&SheetId>,
    up_set: &BTreeSet<SheetId>,
    down_set: &BTreeSet<SheetId>,
    disambig: Option<&SheetDisambiguation>,
) -> NavigatorEntry {
    let is_up = up_set.contains(&s.id);
    let is_down = down_set.contains(&s.id);
    let is_frozen = s.frozen || s.analyzable_data.as_ref().is_some_and(|ds| ds.frozen);
    let is_dirty = matches!(s.status, ResultStatus::Dirty | ResultStatus::ImportedStale | ResultStatus::FrozenStale | ResultStatus::Failed { .. });
    let mut badges = Vec::new();
    if is_frozen && !matches!(s.status, ResultStatus::FrozenStale) {
        badges.push(NavigatorBadge::new(NavigatorBadgeKind::Frozen, NavigatorBadgeColor::Charcoal, "Frozen"));
    }
    match &s.status {
        ResultStatus::Dirty => {
            badges.push(NavigatorBadge::new(NavigatorBadgeKind::Dirty, NavigatorBadgeColor::Red, "Dirty"));
        }
        ResultStatus::Failed { .. } => {
            badges.push(NavigatorBadge::new(NavigatorBadgeKind::Failed, NavigatorBadgeColor::Red, "Failed"));
        }
        ResultStatus::Imported => {
            badges.push(NavigatorBadge::new(NavigatorBadgeKind::Imported, NavigatorBadgeColor::Blue, "Imported"));
        }
        ResultStatus::ImportedStale => {
            badges.push(NavigatorBadge::new(NavigatorBadgeKind::Dirty, NavigatorBadgeColor::Red, "Imported (stale)"));
        }
        ResultStatus::FrozenStale => {
            badges.push(NavigatorBadge::new(NavigatorBadgeKind::Dirty, NavigatorBadgeColor::Red, "Frozen (stale)"));
        }
        ResultStatus::UpToDate => {}
    }

    NavigatorEntry {
        sheet_id: s.id.clone(),
        section: SheetSection::Analyses,
        title: s.title().to_owned(),
        subtitle: disambig.and_then(|d| d.subtitle.clone()),
        has_duplicate_title: disambig.is_some_and(|d| d.has_duplicate_title),
        is_active: active == Some(&s.id),
        is_bold: active == Some(&s.id) || is_up || is_down,
        is_upstream_dependency: is_up,
        is_downstream_dependent: is_down,
        is_frozen,
        is_dirty,
        archetype_label: None,
        parent_sheet_id: None,
        nesting_depth: 0,
        color_tag: s.color_tag,
        link_colors: Vec::new(),
        badges,
        floating_note_count: s.floating_notes.len(),
        origin: s.origin.clone(),
    }
}

fn build_simple_entry(summary: SimpleSheetSummary<'_>, ctx: &FamilyHighlightCtx<'_>) -> NavigatorEntry {
    let is_up = ctx.up_set.contains(summary.id);
    let is_down = ctx.down_set.contains(summary.id);
    let is_active = ctx.active == Some(summary.id);
    NavigatorEntry {
        sheet_id: summary.id.clone(),
        section: summary.section,
        title: summary.title.to_owned(),
        subtitle: summary.disambig.and_then(|d| d.subtitle.clone()),
        has_duplicate_title: summary.disambig.is_some_and(|d| d.has_duplicate_title),
        is_active,
        is_bold: is_active || is_up || is_down,
        is_upstream_dependency: is_up,
        is_downstream_dependent: is_down,
        is_frozen: false,
        is_dirty: false,
        archetype_label: None,
        parent_sheet_id: None,
        nesting_depth: 0,
        color_tag: summary.color_tag,
        link_colors: Vec::new(),
        badges: Vec::new(),
        floating_note_count: summary.floating_note_count,
        origin: summary.origin.cloned(),
    }
}

pub(super) fn order_entries_by_nesting(doc: &ProjectDocument, raw: Vec<NavigatorEntry>, mode: NavigatorNestingMode) -> Vec<NavigatorEntry> {
    if mode == NavigatorNestingMode::SeparateFolders {
        return raw;
    }

    let mut result_entries: BTreeMap<SheetId, NavigatorEntry> = BTreeMap::new();
    let mut non_results = Vec::with_capacity(raw.len());
    for entry in raw {
        if entry.section == SheetSection::Analyses {
            result_entries.insert(entry.sheet_id.clone(), entry);
        } else {
            non_results.push(entry);
        }
    }

    let mut children_by_parent: BTreeMap<SheetId, Vec<SheetId>> = BTreeMap::new();
    for rs in &doc.result_sheets {
        if let Some(src_id) = &rs.analysis.source_sheet_id {
            children_by_parent.entry(src_id.clone()).or_default().push(rs.id.clone());
        }
    }

    let mut placed = BTreeSet::new();
    let mut ordered = Vec::with_capacity(non_results.len() + result_entries.len());

    for entry in non_results {
        let is_data = entry.section == SheetSection::Data;
        let root_id = entry.sheet_id.clone();
        ordered.push(entry);
        if is_data {
            append_nested_results(&root_id, 1, &children_by_parent, &result_entries, &mut placed, &mut ordered);
        }
    }

    for rs in &doc.result_sheets {
        if !placed.contains(&rs.id)
            && let Some(entry) = result_entries.get(&rs.id)
        {
            ordered.push(entry.clone());
        }
    }

    ordered
}

fn append_nested_results(
    parent_id: &SheetId,
    depth: usize,
    children_by_parent: &BTreeMap<SheetId, Vec<SheetId>>,
    result_entries: &BTreeMap<SheetId, NavigatorEntry>,
    placed: &mut BTreeSet<SheetId>,
    ordered: &mut Vec<NavigatorEntry>,
) {
    if depth > result_entries.len() + 1 {
        return;
    }
    let Some(children) = children_by_parent.get(parent_id) else {
        return;
    };
    for child_id in children {
        if placed.contains(child_id) {
            continue;
        }
        if let Some(entry) = result_entries.get(child_id) {
            placed.insert(child_id.clone());
            let mut nested = entry.clone();
            nested.parent_sheet_id = Some(parent_id.clone());
            nested.nesting_depth = depth;
            ordered.push(nested);
            append_nested_results(child_id, depth + 1, children_by_parent, result_entries, placed, ordered);
        }
    }
}

pub(super) fn matches_search(entry: &NavigatorEntry, query: &str) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    crate::search_match::matches_filter(
        query,
        &[entry.title.as_str(), entry.sheet_id.as_str(), entry.archetype_label.as_deref().unwrap_or(""), entry.subtitle.as_deref().unwrap_or("")],
    )
}

pub(super) fn build_folders(entries: &[NavigatorEntry], mode: NavigatorNestingMode, collapsed: &[SheetSection]) -> Vec<NavigatorFolder> {
    let sections = [SheetSection::Data, SheetSection::Info, SheetSection::Analyses, SheetSection::Graphs, SheetSection::Layouts];
    let mut folders: Vec<NavigatorFolder> = sections
        .into_iter()
        .map(|section| NavigatorFolder {
            section,
            label: String::from(section_label(section)),
            collapsed: collapsed.contains(&section),
            entries: Vec::new(),
        })
        .collect();

    for entry in entries {
        let target_section =
            if mode == NavigatorNestingMode::NestedResultsUnderData && entry.section == SheetSection::Analyses && entry.parent_sheet_id.is_some() {
                SheetSection::Data
            } else {
                entry.section
            };
        if let Some(folder) = folders.iter_mut().find(|f| f.section == target_section) {
            folder.entries.push(entry.clone());
        }
    }
    folders
}

/// Resolve the final 0-based section index for dropping `drag_id` before `target_id` in `doc`.
///
/// Always indexes against the full, unfiltered section sheet list in `doc` (never a search-filtered
/// Navigator slice) and adjusts downward moves (`drag_idx < target_idx => target_idx - 1`) because
/// `sheet.reorder` interprets `index` as the final 0-based position after removing `drag_id`
/// (`CB-1890`). Returns `None` if either sheet is missing, equal, or in different sections.
#[must_use]
pub fn full_section_reorder_index(doc: &ProjectDocument, drag_id: &SheetId, target_id: &SheetId) -> Option<usize> {
    if drag_id == target_id {
        return None;
    }
    let section = doc.sheet_section(drag_id)?;
    if doc.sheet_section(target_id)? != section {
        return None;
    }
    let (drag_idx, target_idx) = match section {
        SheetSection::Data => (doc.data_sheets.iter().position(|s| &s.id == drag_id)?, doc.data_sheets.iter().position(|s| &s.id == target_id)?),
        SheetSection::Info => (doc.info_sheets.iter().position(|s| &s.id == drag_id)?, doc.info_sheets.iter().position(|s| &s.id == target_id)?),
        SheetSection::Analyses => {
            (doc.result_sheets.iter().position(|s| &s.id == drag_id)?, doc.result_sheets.iter().position(|s| &s.id == target_id)?)
        }
        SheetSection::Graphs => (doc.graph_sheets.iter().position(|s| &s.id == drag_id)?, doc.graph_sheets.iter().position(|s| &s.id == target_id)?),
        SheetSection::Layouts => {
            (doc.layout_sheets.iter().position(|s| &s.id == drag_id)?, doc.layout_sheets.iter().position(|s| &s.id == target_id)?)
        }
    };
    Some(if drag_idx < target_idx { target_idx.saturating_sub(1) } else { target_idx })
}
