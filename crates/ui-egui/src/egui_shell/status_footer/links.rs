//! Active sheet provenance and [`LinkedDataRegion`] health summaries for footer telemetry.

use curvebook_doc::{DataSheet, LinkBorderColor, LinkedDataRegion, ProjectDocument, ResultStatus, SheetId};
use egui::Color32;

use crate::UiApp;
use crate::egui_shell::{Tokens, doc_sheet_title};

/// Inspect active sheet provenance / [`LinkedDataRegion`] health for footer telemetry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinkHealthSummary {
    pub(super) badge_text: String,
    pub(super) tooltip: String,
    pub(super) accent: Color32,
    pub(super) broken: bool,
    pub(super) upstream_links: Vec<(String, String, Option<SheetId>, Color32)>,
}

pub(super) fn non_blue_text_color(color: Color32, tokens: &Tokens) -> Option<Color32> {
    (color != tokens.link_blue && color != tokens.accent).then_some(color)
}

pub(super) fn summarize_sheet_links(app: &UiApp, focused_sheet_id: Option<&SheetId>, tokens: &Tokens) -> Option<LinkHealthSummary> {
    let doc = app.document();
    let active_id = focused_sheet_id?;
    if let Some(ds) = doc.data_sheet(active_id)
        && !ds.linked_regions.is_empty()
    {
        return Some(build_data_links_summary(doc, ds, tokens));
    }
    if let Some(rs) = doc.result_sheet(active_id) {
        let (accent, status_tag) = match rs.status {
            ResultStatus::UpToDate => (tokens.link_green, "Synced"),
            ResultStatus::Dirty => (tokens.stale, "Dirty"),
            ResultStatus::Imported => (tokens.link_blue, "Imported"),
            ResultStatus::ImportedStale => (tokens.stale, "Imported (stale)"),
            ResultStatus::Failed { .. } => (tokens.link_red, "Error"),
        };
        if let Some(src_id) = rs.analysis.source_sheet_id.as_ref() {
            let src_title = doc_sheet_title(doc, src_id).unwrap_or_else(|| src_id.as_str()).to_owned();
            let badge_text = if src_title == rs.title() { String::from("Source data") } else { src_title.clone() };
            return Some(LinkHealthSummary {
                badge_text,
                tooltip: format!("Upstream source: {src_title} ({status_tag})"),
                accent,
                broken: matches!(rs.status, ResultStatus::Failed { .. }),
                upstream_links: vec![(src_title, String::from(status_tag), Some(src_id.clone()), accent)],
            });
        }
        return Some(LinkHealthSummary {
            badge_text: String::from(status_tag),
            tooltip: format!("Result sheet ({status_tag}; unlinked)"),
            accent,
            broken: matches!(rs.status, ResultStatus::Failed { .. }),
            upstream_links: Vec::new(),
        });
    }
    if let Some(gs) = doc.graph_sheet(active_id) {
        let src_id = &gs.spec.primary_source_sheet_id;
        let src_title = doc_sheet_title(doc, src_id).unwrap_or_else(|| src_id.as_str()).to_owned();
        let missing = doc.sheet_section(src_id).is_none();
        let accent = if missing { tokens.link_red } else { tokens.link_blue };
        let badge_text = if missing {
            format!("Broken: {src_title}")
        } else if src_title == gs.title {
            String::from("Source data")
        } else {
            src_title.clone()
        };
        return Some(LinkHealthSummary {
            badge_text,
            tooltip: format!("Primary source: {src_title}{}", if missing { " (missing)" } else { "" }),
            accent,
            broken: missing,
            upstream_links: vec![(src_title, String::from(if missing { "Missing" } else { "Linked" }), (!missing).then_some(src_id.clone()), accent)],
        });
    }
    None
}

fn link_border_color(region: &LinkedDataRegion, doc: &ProjectDocument, tokens: &Tokens) -> (Color32, &'static str) {
    if region.provenance_summary.starts_with("[Conflict] ") {
        return (tokens.link_red, "Refresh conflict");
    }
    if region.provenance_summary.starts_with("[Unavailable] ") {
        return (tokens.link_red, "Upstream unavailable");
    }
    if let Some(up_id) = region.spec.source.upstream_sheet_id() {
        if let Some(rs) = doc.result_sheet(up_id)
            && matches!(rs.status, ResultStatus::Failed { .. })
        {
            return (tokens.link_red, "Upstream failed");
        }
        if doc.sheet_section(up_id).is_none() {
            return (tokens.link_red, "Upstream missing");
        }
    }
    match region.border_color() {
        Some(LinkBorderColor::Green) => (tokens.link_green, "Transform result"),
        Some(LinkBorderColor::Red) => (tokens.link_red, "Terminal result"),
        Some(LinkBorderColor::Blue) => (tokens.link_blue, "Linked sheet"),
        Some(LinkBorderColor::Charcoal) | None => (tokens.text_muted, "External link"),
    }
}

fn build_data_links_summary(doc: &ProjectDocument, ds: &DataSheet, tokens: &Tokens) -> LinkHealthSummary {
    let mut has_conflict = false;
    let mut has_broken = false;
    let mut has_green = false;
    let mut has_blue = false;
    let mut has_red = false;
    let mut conflict_count = 0usize;
    let mut broken_count = 0usize;
    let mut upstream_links = Vec::with_capacity(ds.linked_regions.len());

    for reg in &ds.linked_regions {
        let (clr, status_lbl) = link_border_color(reg, doc, tokens);
        let issue = crate::egui_shell::data_grid::linked_region_issue(doc, reg);
        match issue {
            Some(crate::egui_shell::data_grid::LinkedRegionIssue::Conflict) => {
                has_conflict = true;
                has_broken = true;
                conflict_count += 1;
                broken_count += 1;
            }
            Some(crate::egui_shell::data_grid::LinkedRegionIssue::Broken) => {
                has_broken = true;
                broken_count += 1;
            }
            None if clr == tokens.link_green => has_green = true,
            None if clr == tokens.link_blue => has_blue = true,
            None if clr == tokens.link_red => has_red = true,
            None => {}
        }
        let up_id = reg.spec.source.upstream_sheet_id().cloned();
        let up_label = up_id.as_ref().and_then(|sid| doc_sheet_title(doc, sid)).map_or_else(|| reg.provenance_summary.clone(), str::to_owned);
        upstream_links.push((up_label, String::from(status_lbl), up_id, clr));
    }

    let accent = if has_broken || has_red {
        tokens.link_red
    } else if has_green {
        tokens.link_green
    } else if has_blue {
        tokens.link_blue
    } else {
        tokens.text_muted
    };
    let n = ds.linked_regions.len();
    let badge_text = if n == 1 {
        let first = upstream_links.first().map_or("Link", |(t, _, _, _)| t.as_str());
        if has_conflict {
            format!("Conflict: {first}")
        } else if has_broken {
            format!("Broken: {first}")
        } else if first == ds.title {
            String::from("Linked source")
        } else {
            first.to_owned()
        }
    } else if has_conflict {
        format!("Conflict: {conflict_count}/{n} links")
    } else if has_broken {
        format!("Broken: {broken_count}/{n} links")
    } else {
        format!("{n} links")
    };
    let tooltip = upstream_links.iter().map(|(name, st, _, _)| format!("{name} ({st})")).collect::<Vec<_>>().join(" • ");
    LinkHealthSummary { badge_text, tooltip, accent, broken: has_broken || has_red, upstream_links }
}
