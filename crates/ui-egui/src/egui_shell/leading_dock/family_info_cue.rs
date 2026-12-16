//! Concise situated `Info`-sheet cue rendered inside the Family lineage pane (`R36.10`, `DP6`).

use curvebook_doc::{ConstantValue, InfoSheet, LayoutItem, ProjectDocument, SheetId};
use egui::{CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette};
use crate::egui_shell::ui_kit::{TooltipSpec, show_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents};
use crate::inspect::ZLayer;
use crate::tr;

use super::LeadingDockContext;
use super::tree_rows::allocate_visible_slot;

/// Concise situated `Info`-sheet summary displayed inside the Family pane (`R36.10`, `DP6`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SituatedInfoSummary {
    pub sheet_id: SheetId,
    pub title: String,
    pub snippet: String,
    pub non_empty_constants: usize,
    pub tooltip: String,
}

/// Resolve the paired [`InfoSheet`] for the currently active sheet (Data, Result, Graph, or Layout).
/// Returns `None` when the active sheet is already an `InfoSheet` or has no paired `InfoSheet`.
#[must_use]
pub(crate) fn resolve_paired_info_sheet<'a>(doc: &'a ProjectDocument, active_sheet_id: Option<&SheetId>) -> Option<&'a InfoSheet> {
    let active_id = active_sheet_id?;
    if doc.info_sheet(active_id).is_some() {
        return None;
    }
    if let Some(info_id) = doc.paired_info_sheet_id(active_id) {
        return doc.info_sheet(info_id);
    }
    if let Some(ds) = doc.data_sheet(active_id) {
        return doc.info_sheets.iter().find(|info| info.linked_data_sheets.contains(&ds.id));
    }
    if let Some(gs) = doc.graph_sheet(active_id) {
        if let Some(info_id) = doc.paired_info_sheet_id(&gs.spec.primary_source_sheet_id) {
            return doc.info_sheet(info_id);
        }
        return doc.info_sheets.iter().find(|info| info.linked_data_sheets.contains(&gs.spec.primary_source_sheet_id));
    }
    if let Some(ls) = doc.layout_sheet(active_id) {
        let mut unique_sources = std::collections::BTreeSet::new();
        for item in &ls.spec.items {
            let source_id = match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => doc.graph_sheet(graph_sheet_id).map(|g| &g.spec.primary_source_sheet_id),
                LayoutItem::LiveTable { source_sheet_id, .. } => Some(source_sheet_id),
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => None,
            };
            if let Some(src_id) = source_id {
                unique_sources.insert(src_id);
            }
        }
        if unique_sources.len() == 1
            && let Some(&src_id) = unique_sources.iter().next()
        {
            if let Some(info_id) = doc.paired_info_sheet_id(src_id)
                && let Some(info) = doc.info_sheet(info_id)
            {
                return Some(info);
            }
            if let Some(info) = doc.info_sheets.iter().find(|info| info.linked_data_sheets.contains(src_id)) {
                return Some(info);
            }
        }
    }
    None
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

/// Build a concise situated summary for `info`, returning `None` when the sheet has neither
/// non-empty constants nor non-empty protocol notes.
#[must_use]
pub(crate) fn summarize_info_sheet(info: &InfoSheet, locale: &str) -> Option<SituatedInfoSummary> {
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

    let mut tooltip_lines = Vec::new();
    for entry in populated_constants.iter().take(6) {
        tooltip_lines.push(entry.clone());
    }
    let note_preview_lines: Vec<String> = info
        .notes_markdown
        .lines()
        .map(|l| l.trim().trim_start_matches(['#', '-', '*', '>', ' ']).trim())
        .filter(|l| !l.is_empty())
        .take(4)
        .map(str::to_owned)
        .collect();
    if !note_preview_lines.is_empty() {
        if !tooltip_lines.is_empty() {
            tooltip_lines.push(String::new());
        }
        tooltip_lines.extend(note_preview_lines);
    }
    tooltip_lines.push(String::new());
    tooltip_lines.push(tr(locale, "nav.family.info_open_hint").to_owned());

    Some(SituatedInfoSummary {
        sheet_id: info.id.clone(),
        title: info.title.clone(),
        snippet,
        non_empty_constants: populated_constants.len(),
        tooltip: tooltip_lines.join("\n"),
    })
}

pub(super) fn render_situated_info_cue(
    ui: &mut egui::Ui,
    row_w: f32,
    summary: &SituatedInfoSummary,
    locale: &str,
    ctx_in: &LeadingDockContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let card_h = 38.0_f32;
    let Some((rect, mut resp)) = allocate_visible_slot(ui, Vec2::new(row_w, card_h), if enabled { Sense::click() } else { Sense::hover() }) else {
        return;
    };

    let radius = CornerRadius::same(tokens.metrics.radius_md);
    let fill = if enabled && resp.hovered() { tokens.hover_bg } else { tokens.surface_recessed };
    crate::egui_shell::ui_kit::paint_rect_snapped(
        ui.painter(),
        rect,
        radius,
        fill,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
        StrokeKind::Inside,
    );

    let line1_y = rect.top() + 12.0;
    let line2_y = rect.top() + 27.0;
    let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + 8.0, line1_y - ICON_TEXT_PT * 0.5), Vec2::splat(ICON_TEXT_PT));
    let info_palette = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Blue, enabled, false);
    paint_icon_with_palette(ui.painter(), icon_rect, IconId::InfoCircle, IconWeight::Toolbar, info_palette);

    let text_left = icon_rect.right() + 5.0;
    let mut title_right = rect.right() - 6.0;
    if summary.non_empty_constants > 0 {
        let count_lbl = if summary.non_empty_constants == 1 {
            tr(locale, "nav.family.info_constants_one").to_owned()
        } else {
            tr(locale, "nav.family.info_constants_count").replace("{n}", &summary.non_empty_constants.to_string())
        };
        let count_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
        let count_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
        let count_galley = ui.painter().layout_no_wrap(count_lbl, count_font, count_fg);
        let count_w = count_galley.size().x.min((rect.right() - text_left) * 0.45);
        let count_x = rect.right() - 6.0 - count_w;
        ui.painter()
            .with_clip_rect(Rect::from_min_max(Pos2::new(count_x, rect.top() + 2.0), Pos2::new(rect.right() - 4.0, rect.top() + 20.0)))
            .galley(Pos2::new(count_x, line1_y - count_galley.size().y * 0.5), count_galley, count_fg);
        title_right = count_x - 4.0;
    }

    let title_max_w = (title_right - text_left).max(16.0);
    let title_fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
    let (title_galley, title_elided) = crate::egui_shell::ui_kit::elided_galley(
        ui.painter(),
        &summary.title,
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        title_fg,
        title_max_w,
        false,
    );
    ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(text_left, rect.top() + 2.0), Pos2::new(title_right, rect.top() + 20.0))).galley(
        Pos2::new(text_left, line1_y - title_galley.size().y * 0.5),
        title_galley,
        title_fg,
    );

    let snippet_max_w = (rect.right() - 6.0 - text_left).max(16.0);
    let snippet_fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
    let (snippet_galley, snippet_elided) = crate::egui_shell::ui_kit::elided_galley(
        ui.painter(),
        &summary.snippet,
        FontId::proportional(tokens.metrics.font_ui_small_pt),
        snippet_fg,
        snippet_max_w,
        false,
    );
    ui.painter()
        .with_clip_rect(Rect::from_min_max(Pos2::new(text_left, rect.top() + 19.0), Pos2::new(rect.right() - 4.0, rect.bottom() - 2.0)))
        .galley(Pos2::new(text_left, line2_y - snippet_galley.size().y * 0.5), snippet_galley, snippet_fg);

    let tip_title = format!("{}: {}", tr(locale, "nav.family.info_cue_label"), summary.title);
    resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec {
            title: &tip_title,
            shortcut: None,
            summary: Some(summary.tooltip.as_str()),
            disabled_reason: (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")),
        },
    );

    if resp.clicked() && enabled {
        intents.push_engine("sheet.select", json!({ "sheet_id": summary.sheet_id.as_str(), "mode": "family" }));
    }

    let a11y_label = format!("{tip_title} — {}", summary.snippet);
    let a11y_clone = a11y_label.clone();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, a11y_clone.clone()));
    let any_elided = title_elided || snippet_elided;
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: "family.info_cue",
            role: "button",
            label: &a11y_label,
            command_id: Some("sheet.select"),
            value: Some(json!({
                "sheet_id": summary.sheet_id.as_str(),
                "title": summary.title,
                "snippet": summary.snippet,
                "non_empty_constants": summary.non_empty_constants,
            })),
            enabled,
            disabled_reason: (!enabled).then(|| tr(locale, "tooltip.disabled.close_dialog")),
            z_layer: ZLayer::Workspace,
            ellipsized: any_elided,
            full_label: any_elided.then_some(a11y_label.as_str()),
        },
    );
}
