//! Nested table two-tier hierarchy header helpers and revision-cached live biological-unit vs.
//! technical-measurement count summary (`pitfalls.md` #20, `V1.2`, `V5.7`, `I9.2`, `I9.4`).

use curvebook_doc::{DataSheet, NestedTable, SheetId, TableArchetype};
use curvebook_math::SafeClamp;
use egui::{Align, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::theme::UiThemeMode;

use super::super::ui_kit::{
    StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, TooltipSpec, centered_singleline_text_y, paint_status_badge_in_rect, show_tooltip,
};
use super::super::{FrameInspectEntryInput, FrameInspectMeta, Tokens, color32_to_rgba8, rgba8_to_color32};
use super::shared::{
    CELL_PAD_X_PT, CellTextStyle, MultiGridCtx, MultiGridFrameState, record_meta_if_enabled, render_ellipsized_text, render_ellipsized_text_in_layout,
};

/// Live counts of active biological units and technical measurements in a [`NestedTable`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NestedHierarchyCounts {
    /// Biological unit subcolumns (across all groups) with at least one active finite measurement.
    pub active_biological_units: usize,
    /// Total configured biological unit subcolumns across all groups.
    pub total_biological_units: usize,
    /// Active (non-excluded, finite numeric) technical replicate observations across all groups.
    pub active_technical_measurements: usize,
    /// Excluded cells across all groups (omitted from active biological-unit and measurement counts).
    pub excluded_cells: usize,
    /// Treatment groups containing at least one active biological unit.
    pub active_groups: usize,
    /// Total configured treatment groups.
    pub total_groups: usize,
}

/// Compute active biological-unit and technical-measurement counts for a [`NestedTable`].
///
/// Counts only non-excluded finite numeric cells (`Cell::active_number`) and counts a biological
/// unit subcolumn as active iff it contains at least one active finite observation.
#[must_use]
pub fn compute_nested_hierarchy_counts(table: &NestedTable) -> NestedHierarchyCounts {
    let mut counts = NestedHierarchyCounts { total_groups: table.groups.len(), ..NestedHierarchyCounts::default() };
    for group in &table.groups {
        let unit_count = group.biological_unit_count();
        counts.total_biological_units = counts.total_biological_units.saturating_add(unit_count);
        let mut unit_has_active = vec![false; unit_count];
        for row in group.cells.iter() {
            for (subcol, cell) in row.iter().enumerate().take(unit_count) {
                if cell.excluded {
                    counts.excluded_cells = counts.excluded_cells.saturating_add(1);
                } else if cell.active_number().is_some() {
                    counts.active_technical_measurements = counts.active_technical_measurements.saturating_add(1);
                    if let Some(flag) = unit_has_active.get_mut(subcol) {
                        *flag = true;
                    }
                }
            }
        }
        let group_active_units = unit_has_active.iter().filter(|&&active| active).count();
        counts.active_biological_units = counts.active_biological_units.saturating_add(group_active_units);
        if group_active_units > 0 {
            counts.active_groups = counts.active_groups.saturating_add(1);
        }
    }
    counts
}

/// Sheet-revision cache for [`NestedHierarchyCounts`] keyed by `(sheet_id, mutation_seq)`
/// (`docs/pitfalls.md` #20).
///
/// Steady frames reuse the cached counts in `O(1)` without scanning cells; edits, exclusions,
/// structure changes, Undo/Redo, and sheet switches invalidate automatically.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NestedHierarchyCountsCache {
    pub sheet_id: Option<SheetId>,
    pub mutation_seq: u64,
    pub counts: NestedHierarchyCounts,
    /// Deterministic counter incremented only on cache misses (for cache-hit verification tests).
    pub recompute_count: u64,
}

impl NestedHierarchyCountsCache {
    /// Return cached counts for `ds` at `mutation_seq`, recomputing only on sheet or revision change.
    #[must_use]
    pub fn counts_for_sheet(&mut self, ds: &DataSheet, mutation_seq: u64) -> Option<NestedHierarchyCounts> {
        let TableArchetype::Nested(table) = &ds.archetype else {
            return None;
        };
        if self.sheet_id.as_ref() == Some(&ds.id) && self.mutation_seq == mutation_seq {
            return Some(self.counts);
        }
        let counts = compute_nested_hierarchy_counts(table);
        self.sheet_id = Some(ds.id.clone());
        self.mutation_seq = mutation_seq;
        self.counts = counts;
        self.recompute_count = self.recompute_count.saturating_add(1);
        Some(counts)
    }
}

/// Subtle, WCAG-safe Tier-2 surface fill distinguishing Biological Unit headers from Tier-1 Group
/// headers (`V1.2`, `V2.8`).
#[must_use]
pub(super) fn nested_tier2_bg(tokens: &Tokens) -> Color32 {
    if matches!(tokens.mode, UiThemeMode::HighContrast) {
        return tokens.surface_bg;
    }
    let mixed = curvebook_palette::lerp_oklab(color32_to_rgba8(tokens.header_bg), color32_to_rgba8(tokens.surface_card), 0.55);
    rgba8_to_color32(mixed)
}

/// Format the localized live biological-unit and technical-measurement count pill label,
/// including the active group count so totals are never misread as per-group (`DP5`, `SP3.6`).
#[must_use]
pub fn format_nested_count_pill(counts: NestedHierarchyCounts, locale: &str, compact: bool) -> String {
    let unit_label = match (compact, counts.active_biological_units == 1) {
        (false, true) => tr(locale, "grid.nested.unit_singular"),
        (false, false) => tr(locale, "grid.nested.unit_plural"),
        (true, true) => tr(locale, "grid.nested.unit_short_singular"),
        (true, false) => tr(locale, "grid.nested.unit_short_plural"),
    };
    let group_label = match (compact, counts.active_groups == 1) {
        (false, true) => tr(locale, "grid.nested.group_singular"),
        (false, false) => tr(locale, "grid.nested.group_plural"),
        (true, true) => tr(locale, "grid.nested.group_short_singular"),
        (true, false) => tr(locale, "grid.nested.group_short_plural"),
    };
    let meas_label = match (compact, counts.active_technical_measurements == 1) {
        (false, true) => tr(locale, "grid.nested.meas_singular"),
        (false, false) => tr(locale, "grid.nested.meas_plural"),
        (true, true) => tr(locale, "grid.nested.meas_short_singular"),
        (true, false) => tr(locale, "grid.nested.meas_short_plural"),
    };
    let template = if compact { tr(locale, "grid.nested.count_pill_compact") } else { tr(locale, "grid.nested.count_pill") };
    template
        .replace("{units}", &counts.active_biological_units.to_string())
        .replace("{unit_label}", unit_label)
        .replace("{groups}", &counts.active_groups.to_string())
        .replace("{group_label}", group_label)
        .replace("{measurements}", &counts.active_technical_measurements.to_string())
        .replace("{meas_label}", meas_label)
}

/// Format the localized hover tooltip explaining the live biological-unit, group, and measurement counts.
#[must_use]
pub fn format_nested_count_tooltip(counts: NestedHierarchyCounts, locale: &str) -> String {
    let mut tip = tr(locale, "grid.nested.count_pill_tooltip")
        .replace("{units}", &counts.active_biological_units.to_string())
        .replace("{total_units}", &counts.total_biological_units.to_string())
        .replace("{groups}", &counts.active_groups.to_string())
        .replace("{total_groups}", &counts.total_groups.to_string())
        .replace("{measurements}", &counts.active_technical_measurements.to_string());
    if counts.excluded_cells > 0 {
        let suffix = tr(locale, "grid.nested.count_excluded_suffix").replace("{excluded}", &counts.excluded_cells.to_string());
        tip.push(' ');
        tip.push_str(&suffix);
    }
    tip
}

/// Format the localized hover tooltip for a Nested Tier-1 Group column header.
#[must_use]
pub(super) fn nested_group_tooltip(group_title: &str, unit_count: usize, locale: &str) -> String {
    if unit_count == 1 {
        tr(locale, "grid.nested.tooltip_group_one").replace("{group}", group_title)
    } else {
        tr(locale, "grid.nested.tooltip_group").replace("{group}", group_title).replace("{units}", &unit_count.to_string())
    }
}

/// Format the localized hover tooltip for a Nested Tier-2 Biological Unit subcolumn header.
#[must_use]
pub(super) fn nested_bio_unit_tooltip(unit_title: &str, group_title: &str, locale: &str) -> String {
    tr(locale, "grid.nested.tooltip_bio_unit").replace("{unit}", unit_title).replace("{group}", group_title)
}

/// Render specification for [`render_nested_summary_strip`].
pub(super) struct NestedSummaryStripSpec<'a> {
    pub(super) ds: &'a DataSheet,
    pub(super) strip_rect: Rect,
    pub(super) tokens: &'a Tokens,
    pub(super) locale: &'a str,
    pub(super) counts: NestedHierarchyCounts,
    pub(super) record_meta: bool,
}

/// Render the quiet calibrated Nested summary strip at the top of the data-grid card containing
/// the live biological-unit / technical-measurement count pill and optional hierarchy cue.
pub(super) fn render_nested_summary_strip(ui: &mut Ui, spec: NestedSummaryStripSpec<'_>, meta: &mut FrameInspectMeta) {
    let NestedSummaryStripSpec { ds, strip_rect, tokens, locale, counts, record_meta } = spec;
    if !strip_rect.is_positive() {
        return;
    }
    let m = tokens.metrics;
    let pad_x = m.space_md;
    let small_font = FontId::proportional(m.font_ui_small_pt);

    ui.scope_builder(UiBuilder::new().id_salt(("grid_nested_summary", ds.id.as_str())).max_rect(strip_rect), |s_ui| {
        s_ui.set_clip_rect(strip_rect);
        s_ui.painter().line_segment(
            [pos2(strip_rect.min.x, strip_rect.max.y), pos2(strip_rect.max.x, strip_rect.max.y)],
            Stroke::new(m.stroke_thin_pt, tokens.divider),
        );

        let full_text = format_nested_count_pill(counts, locale, false);
        let compact_text = format_nested_count_pill(counts, locale, true);
        let full_text_w = s_ui.fonts_mut(|f| f.layout_no_wrap(full_text.clone(), small_font.clone(), tokens.text_muted).size().x);
        let compact_text_w = s_ui.fonts_mut(|f| f.layout_no_wrap(compact_text.clone(), small_font.clone(), tokens.text_muted).size().x);

        let pill_pad_x = m.space_md;
        let avail_w = (strip_rect.width() - pad_x * 2.0).max(24.0);
        let full_pill_w = (full_text_w + pill_pad_x * 2.0 + m.space_xs).ceil();
        let compact_pill_w = (compact_text_w + pill_pad_x * 2.0 + m.space_xs).ceil();

        let (display_text, desired_pill_w) =
            if full_pill_w <= avail_w { (full_text.as_str(), full_pill_w) } else { (compact_text.as_str(), compact_pill_w) };
        let pill_w = desired_pill_w.min(avail_w);
        let pill_elided = pill_w + 1.0 < desired_pill_w;
        let pill_h = (strip_rect.height() - m.space_xs * 2.0).clamp_or_lo(18.0, 22.0);
        let pill_y = strip_rect.center().y - pill_h * 0.5;
        let pill_rect = Rect::from_min_size(pos2(strip_rect.min.x + pad_x, pill_y), vec2(pill_w, pill_h));

        let resp = s_ui.interact(pill_rect, s_ui.make_persistent_id(("grid.nested.unit_count_pill", ds.id.as_str())), Sense::hover());
        paint_status_badge_in_rect(
            s_ui.painter(),
            pill_rect,
            tokens,
            StatusBadgeSpec::new(display_text, StatusBadgeTone::Neutral).with_cue(StatusBadgeCue::None),
        );
        let tooltip = format_nested_count_tooltip(counts, locale);
        if resp.hovered() {
            let _ = show_tooltip(&resp, tokens, TooltipSpec::new(&full_text).with_summary(&tooltip));
        }

        let acc_label = full_text.clone();
        resp.widget_info(move || WidgetInfo::labeled(egui::Role::Label, true, acc_label.clone()));
        s_ui.ctx().accesskit_node_builder(resp.id, |node| {
            node.set_role(egui::accesskit::Role::Status);
            node.set_live(egui::accesskit::Live::Polite);
            node.set_label(full_text.clone());
            node.set_description(tooltip.clone());
        });
        record_meta_if_enabled(
            s_ui,
            meta,
            record_meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: "grid.nested.unit_count_pill",
                role: "status",
                label: &full_text,
                command_id: None,
                value: Some(json!({
                    "biological_units": counts.active_biological_units,
                    "total_biological_units": counts.total_biological_units,
                    "technical_measurements": counts.active_technical_measurements,
                    "excluded_cells": counts.excluded_cells,
                    "active_groups": counts.active_groups,
                    "total_groups": counts.total_groups,
                })),
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized: pill_elided,
                full_label: pill_elided.then_some(full_text.as_str()),
            },
        );

        let hierarchy_cue = tr(locale, "grid.nested.hierarchy_cue");
        let cue_w = s_ui.fonts_mut(|f| f.layout_no_wrap(hierarchy_cue.to_owned(), small_font.clone(), tokens.text_muted).size().x).ceil();
        let remaining_w = strip_rect.right() - pad_x - (pill_rect.right() + m.space_lg);
        if remaining_w >= cue_w + CELL_PAD_X_PT * 2.0 {
            let cue_rect = Rect::from_min_max(
                pos2(strip_rect.right() - pad_x - cue_w - CELL_PAD_X_PT * 2.0, strip_rect.min.y),
                pos2(strip_rect.right() - pad_x, strip_rect.max.y),
            );
            let cue_resp = s_ui.interact(cue_rect, s_ui.make_persistent_id(("grid.nested.hierarchy_cue", ds.id.as_str())), Sense::hover());
            let _ = render_ellipsized_text(s_ui, cue_rect, hierarchy_cue, CellTextStyle::plain(small_font, tokens.text_muted, Align::RIGHT));
            cue_resp.widget_info(move || WidgetInfo::labeled(egui::Role::Label, true, hierarchy_cue.to_owned()));
            record_meta_if_enabled(
                s_ui,
                meta,
                record_meta,
                &cue_resp,
                FrameInspectEntryInput {
                    widget_id: "grid.nested.hierarchy_cue",
                    role: "label",
                    label: hierarchy_cue,
                    command_id: None,
                    value: None,
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
        }
    });
}

/// Paint a Nested Tier-1 Group column header with a subtle leading localized `Group` pill when
/// horizontal room permits without compressing or truncating `col_title`; otherwise paint
/// `col_title` alone across the full header width.
///
/// Returns `true` iff `col_title` was ellipsized.
pub(super) fn paint_nested_group_header_title(
    hdr_ui: &mut Ui,
    layout_rect: Rect,
    clip_rect: Rect,
    col_title: &str,
    tokens: &Tokens,
    locale: &str,
) -> bool {
    let m = tokens.metrics;
    let body_font = FontId::proportional(m.font_ui_body_pt);
    let small_font = FontId::proportional(m.font_ui_small_pt);
    let group_tag = tr(locale, "grid.nested.group");

    let tag_galley = hdr_ui.fonts_mut(|f| f.layout_no_wrap(group_tag.to_owned(), small_font.clone(), tokens.text_muted));
    let title_galley = hdr_ui.fonts_mut(|f| f.layout_no_wrap(col_title.to_owned(), body_font.clone(), tokens.text_strong));

    let tag_pad_x = m.space_xs;
    let tag_w = (tag_galley.size().x + tag_pad_x * 2.0 + m.space_xxs).ceil();
    let gap = m.space_xs;
    let combined_w = tag_w + gap + title_galley.size().x;
    let avail_inner_w = clip_rect.width() - CELL_PAD_X_PT * 2.0;

    if !col_title.is_empty() && avail_inner_w >= combined_w + m.space_xs {
        let start_x = clip_rect.center().x - combined_w * 0.5;
        let tag_h = (clip_rect.height() - m.space_xs).clamp_or_lo(14.0, 18.0);
        let tag_rect = Rect::from_min_size(pos2(start_x, clip_rect.center().y - tag_h * 0.5), vec2(tag_w, tag_h));
        let high_contrast = matches!(tokens.mode, UiThemeMode::HighContrast);
        let pill_fill = if high_contrast { tokens.surface_bg } else { tokens.surface_recessed };
        let painter = hdr_ui.painter().with_clip_rect(clip_rect);
        painter.rect_filled(tag_rect, CornerRadius::same(m.radius_sm), pill_fill);
        if high_contrast {
            painter.rect_stroke(tag_rect, CornerRadius::same(m.radius_sm), Stroke::new(m.stroke_thin_pt, tokens.border), StrokeKind::Inside);
        }
        let tag_pos = pos2(tag_rect.center().x - tag_galley.size().x * 0.5, centered_singleline_text_y(&painter, tag_rect, &tag_galley));
        painter.galley(tag_pos, tag_galley, tokens.text_muted);

        let title_pos = pos2(tag_rect.right() + gap, centered_singleline_text_y(&painter, clip_rect, &title_galley));
        painter.galley(title_pos, title_galley, tokens.text_strong);
        return false;
    }

    let (elided, _) = render_ellipsized_text_in_layout(
        hdr_ui,
        layout_rect,
        clip_rect,
        col_title,
        CellTextStyle::plain(body_font, tokens.text_strong, Align::Center),
    );
    elided
}

/// Choose the full or compact localized row-axis label (`Technical Replicates` / `Tech. Replicates`)
/// that fits cleanly inside `text_rect` without awkward truncation.
pub(super) fn choose_nested_row_axis_display_label(ui: &mut Ui, text_rect: Rect, tokens: &Tokens, locale: &str) -> (&'static str, &'static str) {
    let full = tr(locale, "grid.nested.tech_replicates");
    let short = tr(locale, "grid.nested.tech_replicates_short");
    let font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let max_w = (text_rect.width() - CELL_PAD_X_PT * 2.0).max(0.0);
    let full_w = ui.fonts_mut(|f| f.layout_no_wrap(full.to_owned(), font.clone(), tokens.text_strong).size().x);
    if full_w <= max_w {
        return (full, full);
    }
    let short_w = ui.fonts_mut(|f| f.layout_no_wrap(short.to_owned(), font, tokens.text_strong).size().x);
    if short_w <= max_w { (short, full) } else { (full, full) }
}

/// Render the Tier-2 corner span (`Biological Unit` / compact `Bio. Unit`) for `TableArchetype::Nested`,
/// aligned directly with the Biological Unit subcolumn header band.
pub(super) fn render_nested_corner_tier2_label(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, tier2_r: Rect) {
    if !tier2_r.is_positive() {
        return;
    }
    let tokens = mctx.tokens;
    let locale = mctx.locale;
    let full_label = tr(locale, "grid.nested.bio_unit");
    let short_label = tr(locale, "grid.nested.bio_unit_short");
    let font = FontId::proportional(tokens.metrics.font_ui_small_pt);

    ui.painter().rect_filled(tier2_r, CornerRadius::ZERO, nested_tier2_bg(tokens));

    let tier2_parent = mctx.a11y.header_row1_id.unwrap_or(mctx.a11y.header_row0_id);
    let resp = ui
        .scope_builder(UiBuilder::new().id_salt("grid_nested_corner_tier2").max_rect(tier2_r).accessibility_parent(tier2_parent), |sub_ui| {
            sub_ui.interact(tier2_r, sub_ui.make_persistent_id("grid.nested.tier2_label"), Sense::hover())
        })
        .inner;

    let text_rect = Rect::from_min_max(
        pos2(tier2_r.min.x + tokens.metrics.space_xs, tier2_r.min.y + 1.0),
        pos2((tier2_r.max.x - tokens.metrics.space_md).max(tier2_r.min.x + tokens.metrics.space_xs), tier2_r.max.y - 1.0),
    );
    let max_w = (text_rect.width() - CELL_PAD_X_PT * 2.0).max(0.0);
    let full_w = ui.fonts_mut(|f| f.layout_no_wrap(full_label.to_owned(), font.clone(), tokens.text_muted).size().x);
    let short_w = ui.fonts_mut(|f| f.layout_no_wrap(short_label.to_owned(), font.clone(), tokens.text_muted).size().x);
    let display = if full_w <= max_w {
        full_label
    } else if short_w <= max_w {
        short_label
    } else {
        full_label
    };
    let (elided, _) = render_ellipsized_text(ui, text_rect, display, CellTextStyle::plain(font, tokens.text_muted, Align::RIGHT));
    if elided {
        fstate.state.ellipsized_headers += 1;
    }
    let summary = tr(locale, "grid.nested.tooltip_tier2_corner");
    if resp.hovered() {
        let _ = show_tooltip(&resp, tokens, TooltipSpec::new(full_label).with_summary(summary));
    }

    let acc = full_label.to_owned();
    resp.widget_info(move || WidgetInfo::labeled(egui::Role::ColumnHeader, true, acc.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_row_index(1);
        node.set_column_index(0);
        node.set_description(summary.to_owned());
        if mctx.a11y.data_col_offset > 1 {
            node.set_column_span(mctx.a11y.data_col_offset);
        }
    });
    record_meta_if_enabled(
        ui,
        fstate.meta,
        fstate.state.record_inspect_meta,
        &resp,
        FrameInspectEntryInput {
            widget_id: "grid.nested.tier2_label",
            role: "columnheader",
            label: full_label,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: elided,
            full_label: elided.then_some(full_label),
        },
    );
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, CellValue, DataSheet, NestedTable, TableArchetype};

    use super::*;

    fn sample_nested_table() -> NestedTable {
        let mut nt = NestedTable::new(2, 3, 4).expect("nested table");
        nt.groups[0].title = String::from("Control");
        nt.groups[1].title = String::from("Treated");
        // Group 0: Unit 0 has 3 active values, Unit 1 has 2 active + 1 excluded, Unit 2 is completely empty.
        nt.groups[0].cells[0][0] = Cell::number(10.0);
        nt.groups[0].cells[1][0] = Cell::number(11.0);
        nt.groups[0].cells[2][0] = Cell::number(12.0);
        nt.groups[0].cells[0][1] = Cell::number(14.0);
        nt.groups[0].cells[1][1] = Cell::number(15.0);
        nt.groups[0].cells[2][1] = Cell { value: CellValue::Number(99.0), excluded: true };
        // Group 1: Unit 0 has 4 active values, Unit 1 has ONLY excluded values (must NOT count as active unit!),
        // Unit 2 has 3 active values + 1 text cell (text must NOT count as numeric measurement).
        nt.groups[1].cells[0][0] = Cell::number(20.0);
        nt.groups[1].cells[1][0] = Cell::number(21.0);
        nt.groups[1].cells[2][0] = Cell::number(22.0);
        nt.groups[1].cells[3][0] = Cell::number(23.0);
        nt.groups[1].cells[0][1] = Cell { value: CellValue::Number(88.0), excluded: true };
        nt.groups[1].cells[1][1] = Cell { value: CellValue::Number(87.0), excluded: true };
        nt.groups[1].cells[0][2] = Cell::number(30.0);
        nt.groups[1].cells[1][2] = Cell::number(31.0);
        nt.groups[1].cells[2][2] = Cell::number(32.0);
        nt.groups[1].cells[3][2] = Cell::text("note");
        nt
    }

    #[test]
    fn counts_only_active_finite_measurements_and_non_empty_units_respecting_exclusions() {
        let nt = sample_nested_table();
        let counts = compute_nested_hierarchy_counts(&nt);
        assert_eq!(counts.active_biological_units, 4, "4 units with >=1 active observation");
        assert_eq!(counts.total_biological_units, 6, "6 configured biological unit subcolumns");
        assert_eq!(counts.active_technical_measurements, 12, "3 + 2 + 4 + 3 = 12 active measurements");
        assert_eq!(counts.excluded_cells, 3, "3 excluded cells omitted");
        assert_eq!(counts.active_groups, 2);
        assert_eq!(counts.total_groups, 2);
    }

    #[test]
    fn empty_nested_table_and_non_finite_values_report_zero_units_and_measurements() {
        let mut nt = NestedTable::new(2, 2, 3).expect("nested table");
        nt.groups[0].cells[0][0] = Cell { value: CellValue::Number(f64::NAN), excluded: false };
        nt.groups[0].cells[1][0] = Cell { value: CellValue::Number(f64::INFINITY), excluded: false };
        nt.groups[1].cells[0][1] = Cell { value: CellValue::Number(f64::NEG_INFINITY), excluded: false };
        let counts = compute_nested_hierarchy_counts(&nt);
        assert_eq!(counts.active_biological_units, 0);
        assert_eq!(counts.active_technical_measurements, 0);
        assert_eq!(counts.total_biological_units, 4);
        assert_eq!(counts.active_groups, 0);
    }

    #[test]
    fn revision_cache_hits_on_steady_frames_and_invalidates_on_mutation_or_sheet_switch() {
        let ds1 = DataSheet::new("nest-a", "Nested A", TableArchetype::Nested(sample_nested_table())).expect("ds1");
        let ds2 = DataSheet::new("nest-b", "Nested B", TableArchetype::Nested(NestedTable::new(1, 2, 2).expect("nt2"))).expect("ds2");
        let mut cache = NestedHierarchyCountsCache::default();

        // First call computes once (even at mutation_seq == 0).
        let c0 = cache.counts_for_sheet(&ds1, 0).expect("counts");
        assert_eq!(c0.active_biological_units, 4);
        assert_eq!(c0.active_technical_measurements, 12);
        assert_eq!(cache.recompute_count, 1);

        // Repeated steady frames reuse cached result with zero recomputation.
        for _ in 0..10 {
            let c = cache.counts_for_sheet(&ds1, 0).expect("cached counts");
            assert_eq!(c, c0);
        }
        assert_eq!(cache.recompute_count, 1);

        // Mutation bumps revision -> recomputes once.
        let _ = cache.counts_for_sheet(&ds1, 1).expect("recomputed counts");
        assert_eq!(cache.recompute_count, 2);

        // Switching to another sheet -> recomputes once.
        let c2 = cache.counts_for_sheet(&ds2, 1).expect("ds2 counts");
        assert_eq!(c2.active_biological_units, 0);
        assert_eq!(cache.recompute_count, 3);
    }

    #[test]
    fn pill_formatting_handles_singular_plural_compact_and_german() {
        let c4 = NestedHierarchyCounts {
            active_biological_units: 4,
            total_biological_units: 6,
            active_technical_measurements: 12,
            excluded_cells: 1,
            active_groups: 2,
            total_groups: 2,
        };
        assert_eq!(format_nested_count_pill(c4, "en", false), "n = 4 biological units across 2 groups \u{00b7} 12 technical measurements");
        assert_eq!(format_nested_count_pill(c4, "de", false), "n = 4 biologische Einheiten in 2 Gruppen \u{00b7} 12 technische Messungen");
        assert_eq!(format_nested_count_pill(c4, "en", true), "n = 4 units (2 grp) \u{00b7} 12 meas.");
        assert_eq!(format_nested_count_pill(c4, "de", true), "n = 4 Einh. (2 Grp.) \u{00b7} 12 Mess.");
        assert!(format_nested_count_tooltip(c4, "en").contains("across 2 of 2 groups"));
        assert!(format_nested_count_tooltip(c4, "de").contains("in 2 von 2 Gruppen"));

        let c1 = NestedHierarchyCounts {
            active_biological_units: 1,
            total_biological_units: 2,
            active_technical_measurements: 1,
            excluded_cells: 0,
            active_groups: 1,
            total_groups: 1,
        };
        assert_eq!(format_nested_count_pill(c1, "en", false), "n = 1 biological unit across 1 group \u{00b7} 1 technical measurement");
        assert_eq!(format_nested_count_pill(c1, "de", false), "n = 1 biologische Einheit in 1 Gruppe \u{00b7} 1 technische Messung");
    }

    #[test]
    fn nested_tier2_surface_preserves_wcag_text_contrast_across_all_themes() {
        for mode in UiThemeMode::ALL {
            let tokens = Tokens::for_mode(mode);
            let bg = nested_tier2_bg(&tokens);
            let fg = tokens.text_primary;
            let cr = color32_to_rgba8(fg).contrast_ratio(color32_to_rgba8(bg));
            let min_ratio = if matches!(mode, UiThemeMode::HighContrast) { 7.0 } else { 4.5 };
            assert!(cr >= min_ratio, "{mode:?}: nested Tier-2 text_primary contrast {cr:.2} < {min_ratio}");
        }
    }
}
