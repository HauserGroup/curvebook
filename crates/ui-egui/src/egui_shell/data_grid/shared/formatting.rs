//! Cell text formatting, ellipsized text rendering, inline edit parsing, linked borders, and tooltips.

use std::fmt::Write as _;

use curvebook_doc::{Cell, CellCoord, CellParseMode, CellValue, DataSheet, LinkedDataRegion, ProjectDocument, ResultStatus, TableArchetype};
use curvebook_tools::GridCellCoord;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Color32, CornerRadius, FontId, Pos2, Rect, Response, Stroke, Ui, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::i18n::LocalePreset;

use super::super::super::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use super::CELL_PAD_X_PT;

pub(in crate::egui_shell::data_grid) struct CellTextStyle {
    pub(in crate::egui_shell::data_grid) font_id: FontId,
    pub(in crate::egui_shell::data_grid) color: Color32,
    pub(in crate::egui_shell::data_grid) align: Align,
    pub(in crate::egui_shell::data_grid) italic: bool,
    pub(in crate::egui_shell::data_grid) strike: bool,
}

impl CellTextStyle {
    pub(in crate::egui_shell::data_grid) fn plain(font_id: FontId, color: Color32, align: Align) -> Self {
        Self { font_id, color, align, italic: false, strike: false }
    }
}

pub(in crate::egui_shell::data_grid) fn multi_text_style(
    pt: f32,
    mono: bool,
    color: Color32,
    align: Align,
    italic: bool,
    strike: bool,
) -> CellTextStyle {
    let font_id = if mono {
        egui::FontId::new(pt, egui::FontFamily::Name(std::sync::Arc::from(super::super::super::fonts::ALIGNED_NUMERAL_FONT_FAMILY)))
    } else {
        egui::FontId::proportional(pt)
    };
    CellTextStyle { font_id, color, align, italic, strike }
}

pub(in crate::egui_shell::data_grid) fn render_ellipsized_text(ui: &Ui, clip_rect: Rect, text: &str, style: CellTextStyle) -> (bool, Rect) {
    render_ellipsized_text_in_layout(ui, clip_rect, clip_rect, text, style)
}

/// Paint ellipsized cell/header text inside `clip_rect`, suppressing noisy `"…"` stubs when a
/// horizontally scrolled column is clipped to a narrow sliver (`< 24 pt`) at the viewport edge.
pub(in crate::egui_shell::data_grid) fn render_ellipsized_text_in_layout(
    ui: &Ui,
    layout_rect: Rect,
    clip_rect: Rect,
    text: &str,
    style: CellTextStyle,
) -> (bool, Rect) {
    let is_narrow_scrolled_sliver = clip_rect.width() + 1.0 < layout_rect.width() && clip_rect.width() < 24.0;
    let max_w = clip_rect.width() - CELL_PAD_X_PT * 2.0;
    if text.is_empty() || is_narrow_scrolled_sliver || max_w <= 1.0 || clip_rect.height() <= 2.0 {
        return (false, Rect::NOTHING);
    }
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: style.font_id,
            color: style.color,
            italics: style.italic,
            strikethrough: if style.strike { Stroke::new(1.0, style.color) } else { Stroke::NONE },
            ..Default::default()
        },
    );
    job.wrap = TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let elided = galley.elided;
    let size = galley.size();
    let x = match style.align {
        Align::RIGHT => (clip_rect.right() - CELL_PAD_X_PT - size.x).max(clip_rect.left() + CELL_PAD_X_PT),
        Align::Center => clip_rect.center().x - size.x * 0.5,
        Align::LEFT => clip_rect.left() + CELL_PAD_X_PT,
    };
    let y = clip_rect.center().y - size.y * 0.5;
    let text_pos = pos2(x, y);
    let text_rect = Rect::from_min_size(text_pos, size);
    if !elided && (text_rect.left() < clip_rect.left() - 0.5 || text_rect.right() > clip_rect.right() + 0.5) {
        return (false, Rect::NOTHING);
    }
    ui.painter().with_clip_rect(clip_rect).galley(text_pos, galley, style.color);
    (elided, text_rect)
}

pub(in crate::egui_shell::data_grid) fn table_display_decimals(ctx: &egui::Context) -> Option<u8> {
    // Session-wide table decimals must not bleed across columns or tables (`CB-1811`).
    // Keep referencing the crate-internal reader so `trailing_studio/mod.rs` remains warning-free.
    let _ = crate::egui_shell::trailing_studio::studio_table_decimals(ctx);
    None
}

/// Resolve effective fixed decimal places for a grid cell strictly from per-column / X
/// `display_decimals` stored on the document without leaking a session-wide fallback (`CB-1811`).
pub(in crate::egui_shell) fn effective_column_display_decimals(ds: &DataSheet, is_x: bool, col: usize, _fallback: Option<u8>) -> Option<u8> {
    if is_x {
        return match &ds.archetype {
            TableArchetype::Xy(xy) => xy.x_display_decimals,
            _ => None,
        };
    }
    match &ds.archetype {
        TableArchetype::Column(t) => t.data_sets.get(col).and_then(|c| c.display_decimals),
        TableArchetype::Xy(t) => t.data_sets.get(col).and_then(|c| c.display_decimals),
        TableArchetype::Grouped(t) => t.data_sets.get(col).and_then(|c| c.display_decimals),
        TableArchetype::Contingency(t) => t.data_sets.get(col).and_then(|c| c.display_decimals),
        TableArchetype::Survival(t) => t.cohorts.get(col).and_then(|c| c.display_decimals),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col).and_then(|c| c.display_decimals),
        TableArchetype::MultipleVariables(t) => t.variables.get(col).and_then(|v| v.display_decimals),
        TableArchetype::Nested(_) => None,
    }
}

pub(in crate::egui_shell) fn format_cell_into_with_decimals(cell: &Cell, preset: &LocalePreset, decimals: Option<u8>, out: &mut String) {
    out.clear();
    match &cell.value {
        CellValue::Empty => {}
        CellValue::Number(v) if v.is_finite() => {
            let normalized = if *v == 0.0 { 0.0 } else { *v };
            if let Some(dec) = decimals {
                let d = usize::from(dec.min(12));
                let _ = write!(out, "{normalized:.d$}");
                if let Some(rest) = out.strip_prefix('-')
                    && rest.bytes().all(|b| b == b'0' || b == b'.')
                {
                    out.remove(0);
                }
            } else {
                let _ = write!(out, "{normalized}");
            }
            if out.starts_with('-') && preset.minus_sign != "-" {
                out.replace_range(..1, &preset.minus_sign);
            }
            if preset.decimal_separator != '.'
                && let Some(dot) = out.find('.')
            {
                let mut sep_buf = [0u8; 4];
                let sep_str = preset.decimal_separator.encode_utf8(&mut sep_buf);
                out.replace_range(dot..=dot, sep_str);
            }
        }
        CellValue::Number(_) => {}
        CellValue::Text(s) => out.push_str(s),
    }
}

pub(in crate::egui_shell::data_grid) fn format_cell_into(cell: &Cell, preset: &LocalePreset, out: &mut String) {
    format_cell_into_with_decimals(cell, preset, None, out);
}

/// Format a formula-derived (calculated) cell in Auto decimal mode (`decimals == None`) with
/// compact 4-significant-digit rounding so IEEE-754 noise (e.g. `6.100000000000001`) displays
/// cleanly inside standard-width columns without sacrificing exact integers or scientific range.
pub(in crate::egui_shell::data_grid) fn format_calc_cell_auto_into(cell: &Cell, preset: &LocalePreset, out: &mut String) {
    out.clear();
    match &cell.value {
        CellValue::Empty => {}
        CellValue::Number(v) if v.is_finite() => {
            let normalized = if *v == 0.0 { 0.0 } else { *v };
            let abs = normalized.abs();
            if abs == 0.0 {
                out.push('0');
                return;
            }
            if !(1e-3..1e6).contains(&abs) {
                let mut sci = String::new();
                let _ = write!(sci, "{normalized:.3e}");
                if let Some((mantissa, exp)) = sci.split_once('e') {
                    let trimmed = mantissa.trim_end_matches('0').trim_end_matches('.');
                    let _ = write!(out, "{trimmed}e{exp}");
                } else {
                    out.push_str(&sci);
                }
            } else {
                let frac_digits = if abs >= 1000.0 {
                    0
                } else if abs >= 100.0 {
                    1
                } else if abs >= 10.0 {
                    2
                } else if abs >= 1.0 {
                    3
                } else if abs >= 0.1 {
                    4
                } else if abs >= 0.01 {
                    5
                } else {
                    6
                };
                let _ = write!(out, "{normalized:.frac_digits$}");
                if frac_digits > 0 && out.contains('.') {
                    while out.ends_with('0') {
                        out.pop();
                    }
                    if out.ends_with('.') {
                        out.pop();
                    }
                }
            }
            if let Some(rest) = out.strip_prefix('-')
                && rest.bytes().all(|b| b == b'0' || b == b'.')
            {
                out.remove(0);
            }
            if out.starts_with('-') && preset.minus_sign != "-" {
                out.replace_range(..1, &preset.minus_sign);
            }
            if preset.decimal_separator != '.'
                && let Some(dot) = out.find('.')
            {
                let mut sep_buf = [0u8; 4];
                let sep_str = preset.decimal_separator.encode_utf8(&mut sep_buf);
                out.replace_range(dot..=dot, sep_str);
            }
        }
        CellValue::Number(_) => {}
        CellValue::Text(s) => out.push_str(s),
    }
}

pub(in crate::egui_shell::data_grid) fn initial_edit_text_for_cell(cell: Option<&Cell>, preset: &LocalePreset) -> String {
    let Some(c) = cell else {
        return String::new();
    };
    match &c.value {
        CellValue::Text(s) => s.clone(),
        CellValue::Empty => String::new(),
        CellValue::Number(_) => {
            let mut out = String::new();
            format_cell_into(c, preset, &mut out);
            if c.excluded {
                out.push('*');
            }
            out
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::egui_shell::data_grid) struct ParsedInlineCell {
    pub(in crate::egui_shell::data_grid) value: serde_json::Value,
    pub(in crate::egui_shell::data_grid) excluded: bool,
}

pub(in crate::egui_shell::data_grid) fn parse_inline_cell_with_exclusion(app: &UiApp, draft: &str, mode: CellParseMode) -> ParsedInlineCell {
    let trimmed = draft.trim();
    if trimmed.is_empty() {
        return ParsedInlineCell { value: serde_json::Value::Null, excluded: false };
    }
    if mode == CellParseMode::LiteralText {
        return ParsedInlineCell { value: serde_json::Value::String(draft.to_owned()), excluded: false };
    }
    if mode == CellParseMode::Numeric && trimmed.starts_with('=') {
        return ParsedInlineCell { value: serde_json::Value::String(trimmed.to_owned()), excluded: false };
    }
    let preset = &app.locale_preset;
    let normalized = if preset.minus_sign.is_empty() || preset.minus_sign == "-" || preset.minus_sign == "\u{2212}" {
        trimmed.to_owned()
    } else {
        trimmed.replace(&preset.minus_sign, "-")
    };
    let cell = curvebook_doc::Cell::parse_import_token_with_thousands(&normalized, preset.decimal_separator, preset.thousands_separator, true);
    if mode == CellParseMode::InferredText
        && (cell.excluded
            || !matches!(cell.value, curvebook_doc::CellValue::Number(_))
            || curvebook_doc::is_leading_zero_integer_token(&normalized, false))
    {
        return ParsedInlineCell { value: serde_json::Value::String(draft.to_owned()), excluded: false };
    }
    match cell.value {
        curvebook_doc::CellValue::Empty => ParsedInlineCell { value: serde_json::Value::Null, excluded: cell.excluded },
        curvebook_doc::CellValue::Number(num) => ParsedInlineCell { value: json!(num), excluded: cell.excluded },
        curvebook_doc::CellValue::Text(text) => {
            let out = if cell.excluded { text } else { draft.to_owned() };
            ParsedInlineCell { value: serde_json::Value::String(out), excluded: cell.excluded }
        }
    }
}

pub(in crate::egui_shell::data_grid) fn record_meta_if_enabled(
    ui: &Ui,
    meta: &mut FrameInspectMeta,
    enabled: bool,
    resp: &Response,
    input: FrameInspectEntryInput<'_>,
) {
    record_meta_with_unclipped_if_enabled(ui, meta, enabled, resp, resp.rect, input);
}

pub(in crate::egui_shell::data_grid) fn record_meta_with_unclipped_if_enabled(
    ui: &Ui,
    meta: &mut FrameInspectMeta,
    enabled: bool,
    resp: &Response,
    unclipped_rect: Rect,
    input: FrameInspectEntryInput<'_>,
) {
    if !enabled {
        return;
    }
    let clipped = resp.interact_rect.intersect(ui.clip_rect());
    if clipped.width() <= 0.5 || clipped.height() <= 0.5 {
        return;
    }
    meta.record_response_with_unclipped(ui, resp, unclipped_rect, input);
}

pub(in crate::egui_shell::data_grid) struct LinkedEdgePaint<'a> {
    pub(in crate::egui_shell::data_grid) reg: &'a LinkedDataRegion,
    pub(in crate::egui_shell::data_grid) coord: GridCellCoord,
    pub(in crate::egui_shell::data_grid) subs_per_col: usize,
    pub(in crate::egui_shell::data_grid) color: Color32,
    pub(in crate::egui_shell::data_grid) broken: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::egui_shell) enum LinkedRegionIssue {
    Conflict,
    Broken,
}

#[must_use]
pub(in crate::egui_shell) fn linked_region_issue(doc: &ProjectDocument, reg: &LinkedDataRegion) -> Option<LinkedRegionIssue> {
    if reg.provenance_summary.starts_with("[Conflict] ") {
        return Some(LinkedRegionIssue::Conflict);
    }
    if reg.provenance_summary.starts_with("[Unavailable] ") {
        return Some(LinkedRegionIssue::Broken);
    }
    let broken_upstream = reg.spec.source.upstream_sheet_id().is_some_and(|up_id| {
        doc.sheet_section(up_id).is_none() || doc.result_sheet(up_id).is_some_and(|rs| matches!(rs.status, ResultStatus::Failed { .. }))
    });
    broken_upstream.then_some(LinkedRegionIssue::Broken)
}

#[must_use]
pub(in crate::egui_shell) fn is_linked_region_broken(doc: &ProjectDocument, reg: &LinkedDataRegion) -> bool {
    linked_region_issue(doc, reg).is_some()
}

pub(in crate::egui_shell::data_grid) fn paint_broken_link_glyph(painter: &egui::Painter, rect: Rect, color: Color32) {
    let inner = rect.shrink(1.0);
    if !inner.is_positive() {
        return;
    }
    let c = inner.center();
    let s = (inner.width().min(inner.height()) * 0.28).max(2.2);
    let stroke = Stroke::new(1.4, color);
    painter.add(egui::Shape::line(
        vec![
            pos2(c.x - s * 1.15, c.y + s * 0.3),
            pos2(c.x - s * 1.55, c.y - s * 0.1),
            pos2(c.x - s * 0.85, c.y - s * 0.8),
            pos2(c.x - s * 0.3, c.y - s * 0.4),
        ],
        stroke,
    ));
    painter.add(egui::Shape::line(
        vec![
            pos2(c.x + s * 0.3, c.y + s * 0.4),
            pos2(c.x + s * 0.85, c.y + s * 0.8),
            pos2(c.x + s * 1.55, c.y + s * 0.1),
            pos2(c.x + s * 1.15, c.y - s * 0.3),
        ],
        stroke,
    ));
    painter.line_segment([pos2(c.x - s * 0.25, c.y - s * 0.85), pos2(c.x + s * 0.25, c.y + s * 0.85)], Stroke::new(1.2, color));
}

pub(in crate::egui_shell::data_grid) fn paint_dashed_segment(painter: &egui::Painter, start: Pos2, end: Pos2, stroke: Stroke) {
    let delta = end - start;
    let total = delta.length();
    if total <= 0.5 {
        return;
    }
    let dir = delta / total;
    let dash = 4.0_f32;
    let gap = 3.0_f32;
    let mut offset = 0.0_f32;
    while offset < total {
        let seg_end = (offset + dash).min(total);
        painter.line_segment([start + dir * offset, start + dir * seg_end], stroke);
        offset += dash + gap;
    }
}

pub(in crate::egui_shell::data_grid) fn paint_linked_perimeter_edges(ui: &Ui, cell_rect: Rect, clipped: Rect, spec: &LinkedEdgePaint<'_>) {
    let LinkedEdgePaint { reg, coord, subs_per_col, color, broken } = *spec;
    let r = &reg.target_range;
    let painter = ui.painter().with_clip_rect(clipped);
    let last_sub = if coord.col == r.end.col { r.end.subcol.min(subs_per_col.saturating_sub(1)) } else { subs_per_col.saturating_sub(1) };

    let (on_top, on_bottom, on_left, on_right, is_anchor) = if reg.owned_cells.is_some() {
        let c = curvebook_doc::CellCoord::from(coord);
        let top = c.row == 0 || !reg.owns_coord(curvebook_doc::CellCoord::new(c.row - 1, c.col, c.subcol));
        let bottom = !reg.owns_coord(curvebook_doc::CellCoord::new(c.row + 1, c.col, c.subcol));
        let left = if c.subcol > 0 { !reg.owns_coord(curvebook_doc::CellCoord::new(c.row, c.col, c.subcol - 1)) } else { c.col == r.start.col };
        let right = if c.subcol + 1 < subs_per_col {
            !reg.owns_coord(curvebook_doc::CellCoord::new(c.row, c.col, c.subcol + 1))
        } else {
            c.col == r.end.col || c.subcol == last_sub
        };
        (top, bottom, left, right, top && left)
    } else {
        (
            coord.row == r.start.row,
            coord.row == r.end.row,
            coord.col == r.start.col && coord.subcol == r.start.subcol,
            coord.col == r.end.col && coord.subcol == last_sub,
            coord.row == r.start.row && coord.col == r.start.col && coord.subcol == r.start.subcol,
        )
    };

    if broken {
        let stroke = Stroke::new(2.0, color);
        if on_top {
            paint_dashed_segment(&painter, pos2(cell_rect.left(), cell_rect.top() + 1.0), pos2(cell_rect.right(), cell_rect.top() + 1.0), stroke);
        }
        if on_bottom {
            paint_dashed_segment(
                &painter,
                pos2(cell_rect.left(), cell_rect.bottom() - 1.0),
                pos2(cell_rect.right(), cell_rect.bottom() - 1.0),
                stroke,
            );
        }
        if on_left {
            paint_dashed_segment(&painter, pos2(cell_rect.left() + 1.0, cell_rect.top()), pos2(cell_rect.left() + 1.0, cell_rect.bottom()), stroke);
        }
        if on_right {
            paint_dashed_segment(&painter, pos2(cell_rect.right() - 1.0, cell_rect.top()), pos2(cell_rect.right() - 1.0, cell_rect.bottom()), stroke);
        }
        if is_anchor && clipped.width() >= 14.0 && clipped.height() >= 14.0 {
            paint_broken_link_glyph(&painter, Rect::from_min_size(cell_rect.min + vec2(2.0, 2.0), vec2(10.0, 10.0)), color);
        }
        return;
    }

    if on_top {
        painter.rect_filled(Rect::from_min_size(cell_rect.min, vec2(cell_rect.width(), 2.0)), CornerRadius::ZERO, color);
    }
    if on_bottom {
        painter.rect_filled(
            Rect::from_min_size(pos2(cell_rect.left(), cell_rect.bottom() - 2.0), vec2(cell_rect.width(), 2.0)),
            CornerRadius::ZERO,
            color,
        );
    }
    if on_left {
        painter.rect_filled(Rect::from_min_size(cell_rect.min, vec2(2.0, cell_rect.height())), CornerRadius::ZERO, color);
    }
    if on_right {
        painter.rect_filled(
            Rect::from_min_size(pos2(cell_rect.right() - 2.0, cell_rect.top()), vec2(2.0, cell_rect.height())),
            CornerRadius::ZERO,
            color,
        );
    }
}

pub(in crate::egui_shell::data_grid) fn paint_exclusion_corner_marker(
    ui: &Ui,
    cell_rect: Rect,
    clipped: Rect,
    ds: &DataSheet,
    coord: GridCellCoord,
    tokens: &Tokens,
) {
    if clipped.width() < 8.0 || clipped.height() < 8.0 {
        return;
    }
    let has_note = !ds.exclusion_notes.is_empty() && ds.exclusion_note(CellCoord::from(coord)).is_some();
    let tag_color = if has_note { tokens.warning } else { tokens.excluded_cell_text };
    // Inset slightly from the top-right cell border so an excluded cell's dog-ear triangle never
    // fuses visually with the bottom-right corner of an active blue selection above it.
    let rt = cell_rect.right_top() + vec2(-1.5, 2.0);
    let tri = vec![rt, rt - vec2(5.5, 0.0), rt + vec2(0.0, 5.5)];
    ui.painter().with_clip_rect(clipped).add(egui::Shape::convex_polygon(tri, tag_color, Stroke::NONE));
}

/// Structured tooltip content (`Band 1` title + optional `Band 2` summary) for a data cell (`R20.21`).
pub(in crate::egui_shell::data_grid) struct StructuredCellTooltip {
    pub(in crate::egui_shell::data_grid) title: String,
    pub(in crate::egui_shell::data_grid) summary: Option<String>,
}

/// Build structured tooltip data for a grid cell combining elided text, microplate source well
/// provenance (`Source well: <well>`), `cell_exclusion_tooltip`, and contingency validation hints (`R17.7` / `R20.21`).
#[must_use]
pub(in crate::egui_shell::data_grid) fn build_data_cell_tooltip(
    ds: &DataSheet,
    coord: GridCellCoord,
    excluded: bool,
    contingency_invalid: bool,
    elided_text: Option<&str>,
    locale: &str,
) -> Option<StructuredCellTooltip> {
    let full_elided = elided_text.map(str::trim).filter(|s| !s.is_empty());
    let well_line = ds.plate_well_origin(CellCoord::from(coord)).map(|well| {
        let prefix = crate::i18n::tr_or_fallback(locale, "grid.tooltip.source_well", "Source well");
        format!("{prefix}: {well}")
    });
    let excl_line = excluded.then(|| {
        crate::grid_view::GridViewState::cell_exclusion_tooltip(ds, coord)
            .unwrap_or_else(|| crate::i18n::tr_or_fallback(locale, "w5.grid_core.excluded_cell", "Excluded from analyses").to_owned())
    });
    let invalid_line = (!excluded && contingency_invalid).then(|| String::from("Contingency counts should be non-negative integers"));

    if let Some(full) = full_elided {
        let mut details = Vec::new();
        if let Some(w) = well_line {
            details.push(w);
        }
        if let Some(ex) = excl_line {
            details.push(ex);
        } else if let Some(inv) = invalid_line {
            details.push(inv);
        }
        return Some(StructuredCellTooltip { title: full.to_owned(), summary: (!details.is_empty()).then(|| details.join("\n")) });
    }
    if let Some(excl) = excl_line {
        return Some(StructuredCellTooltip { title: excl, summary: well_line });
    }
    if let Some(inv) = invalid_line {
        return Some(StructuredCellTooltip {
            title: String::from("Invalid Contingency Count"),
            summary: Some(well_line.map_or(inv.clone(), |w| format!("{w}\n{inv}"))),
        });
    }
    well_line.map(|well| StructuredCellTooltip { title: well, summary: None })
}

#[cfg(test)]
mod tests {
    use super::paint_exclusion_corner_marker;
    use crate::egui_shell::Tokens;
    use crate::theme::UiThemeMode;
    use curvebook_doc::{CellCoord, DataSheet, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_tools::GridCellCoord;
    use egui::{Color32, Pos2, Rect, Shape, vec2};

    fn has_path_fill(shapes: &[Shape], target: Color32) -> bool {
        shapes.iter().any(|s| match s {
            Shape::Path(p) => p.fill == target,
            Shape::Vec(v) => has_path_fill(v, target),
            _ => false,
        })
    }

    #[test]
    fn exclusion_note_corner_marker_uses_warning_token_not_role_cat() -> Result<(), Box<dyn std::error::Error>> {
        let mut ds = DataSheet::new("ds-excl", "Excl", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2)?))?;
        let coord = GridCellCoord { row: 0, col: 0, subcol: 0 };
        ds.set_excluded_with_reason(CellCoord::from(coord), "Outlier", "Hemolyzed sample", "2026-12-15T00:00:00Z")?;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(80.0, 24.0));

        for mode in UiThemeMode::ALL {
            let tokens = Tokens::for_mode(mode);
            let ctx = egui::Context::default();
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(120.0, 60.0))), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                paint_exclusion_corner_marker(ui, rect, rect, &ds, coord, &tokens);
            });
            out.textures_delta.clear();
            let shapes: Vec<Shape> = out.shapes.into_iter().map(|c| c.shape).collect();
            assert!(has_path_fill(&shapes, tokens.warning), "{mode:?} noted exclusion corner marker must paint tokens.warning");
            assert!(!has_path_fill(&shapes, tokens.role_cat), "{mode:?} noted exclusion corner marker must not reuse tokens.role_cat");
        }
        Ok(())
    }

    #[test]
    fn inline_edit_inferred_text_preserves_leading_zero_ids_and_numeric_parses_numbers() {
        use super::{ParsedInlineCell, parse_inline_cell_with_exclusion};
        use crate::UiApp;
        use crate::grid_view::parse_grid_scalar_value_with_mode;
        use curvebook_doc::CellParseMode;
        use serde_json::json;

        let app = UiApp::new();
        for tok in ["007", "-0042", "0042*"] {
            assert_eq!(
                parse_inline_cell_with_exclusion(&app, tok, CellParseMode::InferredText),
                ParsedInlineCell { value: json!(tok), excluded: false },
                "inline InferredText must preserve `{tok}` as text"
            );
            assert_eq!(
                parse_grid_scalar_value_with_mode(tok, &app.locale_preset, CellParseMode::InferredText),
                json!(tok),
                "grid scalar InferredText must preserve `{tok}` as text"
            );
        }
        for (tok, expected) in [("7", 7.0), ("0", 0.0), ("0.5", 0.5)] {
            assert_eq!(
                parse_inline_cell_with_exclusion(&app, tok, CellParseMode::InferredText),
                ParsedInlineCell { value: json!(expected), excluded: false }
            );
            assert_eq!(parse_grid_scalar_value_with_mode(tok, &app.locale_preset, CellParseMode::InferredText), json!(expected));
        }
        assert_eq!(parse_inline_cell_with_exclusion(&app, "007", CellParseMode::Numeric), ParsedInlineCell { value: json!(7.0), excluded: false });
        assert_eq!(parse_grid_scalar_value_with_mode("007", &app.locale_preset, CellParseMode::Numeric), json!(7.0));
    }
}
