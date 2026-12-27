//! Sheet hover summaries, Info-sheet snippet extraction, and direct upstream source resolution
//! shared by the Project Navigator and Linked sheets pane (`§4.3`, `§4.4`).

use std::collections::BTreeSet;

use curvebook_doc::{ConstantValue, InfoSheet, LayoutItem, ProjectDocument, ResultStatus, SheetId, SheetSection};

use crate::egui_shell::doc_sheet_title;
use crate::tr;

/// Maximum number of constants / note lines included in an Info row hover tooltip.
const MAX_INFO_TOOLTIP_CONSTANTS: usize = 12;
const MAX_INFO_TOOLTIP_NOTE_LINES: usize = 12;
const MAX_INFO_TOOLTIP_CHARS: usize = 600;

/// Concise snippet + full tooltip text derived from an [`InfoSheet`] for its single Linked sheets row (`§4.3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InfoRowSummary {
    pub(super) snippet: String,
    pub(super) full_text: String,
}

fn format_constant_value(value: &ConstantValue) -> Option<String> {
    let text = value.display_text();
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn first_meaningful_note_line(notes: &str) -> Option<String> {
    for raw_line in notes.lines() {
        let stripped = raw_line.trim().trim_start_matches(['#', '-', '*', '>', ' ']).trim();
        if !stripped.is_empty() {
            return Some(stripped.to_owned());
        }
    }
    None
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            out.push('\u{2026}');
            break;
        }
        out.push(ch);
    }
    out
}

pub(super) fn summarize_info_sheet(info: &InfoSheet) -> Option<InfoRowSummary> {
    let mut populated_constants = Vec::new();
    for c in &info.constants {
        if let Some(val_str) = format_constant_value(&c.value) {
            let entry = match c.units.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                Some(units) => format!("{}: {val_str} {units}", c.name.trim()),
                None => format!("{}: {val_str}", c.name.trim()),
            };
            populated_constants.push(entry);
        }
    }
    let note_line = first_meaningful_note_line(&info.notes_markdown);
    if populated_constants.is_empty() && note_line.is_none() {
        return None;
    }

    let snippet =
        if let Some(ref line) = note_line { line.clone() } else { populated_constants.iter().take(2).cloned().collect::<Vec<_>>().join(" · ") };

    let mut lines = Vec::new();
    for entry in populated_constants.iter().take(MAX_INFO_TOOLTIP_CONSTANTS) {
        lines.push(entry.clone());
    }
    let note_lines: Vec<String> = info
        .notes_markdown
        .lines()
        .map(|l| l.trim().trim_start_matches(['#', '-', '*', '>', ' ']).trim())
        .filter(|l| !l.is_empty())
        .take(MAX_INFO_TOOLTIP_NOTE_LINES)
        .map(str::to_owned)
        .collect();
    if !note_lines.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(note_lines);
    }
    let full_text = truncate_chars(&lines.join("\n"), MAX_INFO_TOOLTIP_CHARS);
    Some(InfoRowSummary { snippet, full_text })
}

pub(super) const fn section_rank(s: SheetSection) -> u8 {
    match s {
        SheetSection::Data => 0,
        SheetSection::Info => 1,
        SheetSection::Analyses => 2,
        SheetSection::Graphs => 3,
        SheetSection::Layouts => 4,
    }
}

pub(super) fn compute_active_chain(doc: &ProjectDocument) -> BTreeSet<SheetId> {
    let mut chain = BTreeSet::new();
    let Some(active) = doc.active_sheet_id.clone() else {
        return chain;
    };
    chain.insert(active.clone());
    if let Some(res) = doc.result_sheet(&active)
        && let Some(src) = &res.analysis.source_sheet_id
    {
        chain.insert(src.clone());
    }
    if let Some(graph) = doc.graph_sheet(&active) {
        for s in &graph.spec.series {
            chain.insert(s.source_sheet_id.clone());
        }
    }
    if let Some(layout) = doc.layout_sheet(&active) {
        for item in &layout.spec.items {
            match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => {
                    chain.insert(graph_sheet_id.clone());
                }
                LayoutItem::LiveTable { source_sheet_id, .. } => {
                    chain.insert(source_sheet_id.clone());
                }
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {}
            }
        }
    }
    chain
}

fn push_unique_source_title(doc: &ProjectDocument, sheet_id: &SheetId, seen: &mut BTreeSet<SheetId>, out: &mut Vec<String>) {
    if seen.insert(sheet_id.clone()) {
        out.push(doc_sheet_title(doc, sheet_id).unwrap_or(sheet_id.as_str()).to_owned());
    }
}

fn result_status_label(res: &curvebook_doc::ResultSheet, locale: &str) -> &'static str {
    match &res.status {
        ResultStatus::UpToDate if res.frozen => tr(locale, "nav.status.frozen_snapshot"),
        ResultStatus::UpToDate => tr(locale, "nav.status.up_to_date"),
        ResultStatus::Dirty => tr(locale, "nav.status.dirty_pending"),
        ResultStatus::Imported => tr(locale, "status.link.imported"),
        ResultStatus::ImportedStale => tr(locale, "status.link.imported_stale"),
        ResultStatus::FrozenStale => tr(locale, "nav.status.frozen_stale"),
        ResultStatus::Failed { .. } => tr(locale, "status.link.error"),
    }
}

pub(super) fn build_sheet_hover_summary(doc: &ProjectDocument, sheet_id: &SheetId, fallback_sub: Option<&str>, locale: &str) -> String {
    build_sheet_hover_summary_with_sources(doc, sheet_id, fallback_sub, locale, None)
}

pub(super) fn build_sheet_hover_summary_with_sources(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    fallback_sub: Option<&str>,
    locale: &str,
    upstream_sources: Option<&[SheetId]>,
) -> String {
    if let Some(ds) = doc.data_sheet(sheet_id) {
        let mut base = crate::egui_shell::trailing_studio::format_data_sheet_structure_summary(ds, locale);
        if ds.frozen {
            base = format!("{base} \u{00b7} {}", tr(locale, "nav.frozen_badge"));
        }
        let mut seen = BTreeSet::new();
        let mut linked_srcs = Vec::new();
        for reg in &ds.linked_regions {
            if let Some(up_id) = reg.spec.source.upstream_sheet_id() {
                push_unique_source_title(doc, up_id, &mut seen, &mut linked_srcs);
            }
        }
        return if linked_srcs.is_empty() { base } else { format!("{base} \u{00b7} Sources ({}): {}", linked_srcs.len(), linked_srcs.join(", ")) };
    }
    if let Some(info) = doc.info_sheet(sheet_id) {
        if let Some(summary) = summarize_info_sheet(info) {
            return format!("Info • {}", summary.snippet);
        }
        return format!("Info • {} constants", info.constants.len());
    }
    if let Some(rs) = doc.result_sheet(sheet_id) {
        let status = result_status_label(rs, locale);
        if let Some(src_id) = rs.analysis.source_sheet_id.as_ref() {
            let src_title = doc_sheet_title(doc, src_id).unwrap_or(src_id.as_str());
            return format!("{} • {status} • Source: {src_title}", tr(locale, "nav.result"));
        }
        return format!("{} • {status}", tr(locale, "nav.result"));
    }
    let resolve_source_titles = || -> Vec<String> {
        let owned;
        let ids = match upstream_sources {
            Some(ids) => ids,
            None => {
                owned = direct_upstream_sources(doc, sheet_id);
                &owned
            }
        };
        ids.iter().map(|id| doc_sheet_title(doc, id).unwrap_or(id.as_str()).to_owned()).collect()
    };
    if let Some(gs) = doc.graph_sheet(sheet_id) {
        let kind_lbl = crate::workspace_nav::graph_kind_label(&gs.spec);
        let srcs = resolve_source_titles();
        return if srcs.is_empty() {
            format!("Graph ({kind_lbl}) • {} series", gs.spec.series.len())
        } else {
            format!("Graph ({kind_lbl}) • Sources ({}): {}", srcs.len(), srcs.join(", "))
        };
    }
    if let Some(ls) = doc.layout_sheet(sheet_id) {
        let srcs = resolve_source_titles();
        return if srcs.is_empty() {
            format!("Page Layout • {} panels", ls.spec.items.len())
        } else {
            format!("Page Layout ({} panels) • Sources ({}): {}", ls.spec.items.len(), srcs.len(), srcs.join(", "))
        };
    }
    fallback_sub.map(str::trim).unwrap_or("").to_owned()
}

/// Unique direct upstream source sheets feeding `sheet_id` (ordered by pipeline stage and title),
/// used identically by Linked sheets multi-source badges and hover summaries so source counts stay honest (`#2.3`).
pub(super) fn direct_upstream_sources(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<SheetId> {
    let mut raw: Vec<SheetId> = if let Some(ds) = doc.data_sheet(sheet_id) {
        let mut seen = BTreeSet::new();
        let mut linked = Vec::new();
        for reg in &ds.linked_regions {
            if let Some(up_id) = reg.spec.source.upstream_sheet_id()
                && up_id != sheet_id
                && doc.sheet_section(up_id).is_some()
                && seen.insert(up_id.clone())
            {
                linked.push(up_id.clone());
            }
        }
        linked
    } else if doc.info_sheet(sheet_id).is_some() {
        Vec::new()
    } else {
        doc.upstream_dependencies(sheet_id).into_iter().filter(|id| id != sheet_id && doc.sheet_section(id).is_some()).collect()
    };
    raw.sort_by(|a, b| {
        let ra = doc.sheet_section(a).map_or(u8::MAX, section_rank);
        let rb = doc.sheet_section(b).map_or(u8::MAX, section_rank);
        let ta = doc_sheet_title(doc, a).unwrap_or(a.as_str());
        let tb = doc_sheet_title(doc, b).unwrap_or(b.as_str());
        ra.cmp(&rb).then(ta.cmp(tb)).then(a.cmp(b))
    });
    raw
}
