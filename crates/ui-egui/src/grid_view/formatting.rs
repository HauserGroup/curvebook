//! Virtualized grid frame materialization, cell formatting, locale-aware parsing,
//! provenance borders, and typed cell validation.

use std::borrow::Borrow;

#[cfg(any(test, feature = "test-support"))]
use curvebook_doc::SubcolumnMode;
use curvebook_doc::{
    Cell, CellCoord, CellValue, DataSheet, LinkBorderColor, LinkedDataRegion, ProjectDocument, SheetId, TableArchetype, TableKind, VariableRole,
    VariableSource, XColumnMode, default_column_label,
};
use curvebook_palette::Rgba8;
use curvebook_tools::{GridCellCoord, GridVisibleWindow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::i18n::LocalePreset;

use super::GridViewState;
use super::navigation::{find_linked_region_at, resolve_flat_coord, selection_flat_bounds, total_flat_data_subcolumns};
use super::variables_dialog::{VariableRoleHeader, build_variable_role_header, role_short_label};

/// Visual styling metadata computed for one visible cell (`blue italic strikethrough` exclusions,
/// provenance borders, and selection highlight).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellVisualStyle {
    pub text_color: Rgba8,
    pub italic: bool,
    pub strikethrough: bool,
    pub excluded_badge: Option<String>,
    pub provenance_border: Option<LinkBorderColor>,
    pub provenance_border_rgba: Option<Rgba8>,
    pub link_id: Option<String>,
    pub validation_error: Option<String>,
    pub is_selected: bool,
    pub is_active: bool,
    pub is_calculated: bool,
}

impl Default for CellVisualStyle {
    fn default() -> Self {
        Self {
            text_color: Rgba8::rgb(24, 28, 36),
            italic: false,
            strikethrough: false,
            excluded_badge: None,
            provenance_border: None,
            provenance_border_rgba: None,
            link_id: None,
            validation_error: None,
            is_selected: false,
            is_active: false,
            is_calculated: false,
        }
    }
}

/// Formatted cell payload materialized strictly for cells inside the active viewport window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormattedGridCell {
    pub coord: GridCellCoord,
    pub flat_col: usize,
    pub display_text: String,
    pub excluded: bool,
    pub visual: CellVisualStyle,
}

/// Tier-1 group header span covering one or more replicate subcolumns (`Group A`, `Group B`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tier1GroupHeader {
    pub col_index: usize,
    pub letter: String,
    pub title: String,
    pub start_flat_col: usize,
    pub span: usize,
    pub variable_role: Option<VariableRoleHeader>,
}

/// Tier-2 subcolumn header (`Y`, `Y1..Yn`, `Mean`, `SD`, `N`, `A:1`, or variable role tag).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tier2SubcolumnHeader {
    pub flat_col: usize,
    pub col: usize,
    pub subcol: usize,
    pub label: String,
    pub is_calculated: bool,
}

/// Pinned leading column cell for Row Titles or independent `X` / `Elapsed Time` / `Slice`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadingRowData {
    pub row: usize,
    pub row_title: String,
    pub x_or_time_display: Option<String>,
    pub x_excluded: bool,
}

/// One materialized visible row slice inside [`GridVisibleFrame`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleGridRow {
    pub row: usize,
    pub leading: LeadingRowData,
    pub cells: Vec<FormattedGridCell>,
}

/// Complete O(visible_rows * visible_subcols) virtualized frame slice for rendering the grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridVisibleFrame {
    pub sheet_id: SheetId,
    pub kind: TableKind,
    pub frozen: bool,
    pub row_titles_expanded: bool,
    pub x_column_title: Option<String>,
    pub total_rows: usize,
    pub total_flat_cols: usize,
    pub window: GridVisibleWindow,
    pub tier1_groups: Vec<Tier1GroupHeader>,
    pub tier2_subcolumns: Vec<Tier2SubcolumnHeader>,
    pub rows: Vec<VisibleGridRow>,
}

impl GridViewState {
    /// Format the exclusion tooltip string for `coord` on `sheet`, including auditable reason tag
    /// and note when present (`QOL-3`).
    #[must_use]
    pub fn cell_exclusion_tooltip(sheet: &DataSheet, coord: GridCellCoord) -> Option<String> {
        let cell_coord = CellCoord::from(coord);
        let is_excluded = sheet.archetype.data_cell(cell_coord).is_some_and(|cell| cell.excluded);
        let note = sheet.exclusion_note(cell_coord);
        match (is_excluded, note) {
            (_, Some(entry)) => {
                if entry.note.trim().is_empty() {
                    Some(format!("Excluded [{}] ({})", entry.reason_tag, entry.timestamp_utc))
                } else {
                    Some(format!("Excluded [{}]: {} ({})", entry.reason_tag, entry.note, entry.timestamp_utc))
                }
            }
            (true, None) => Some(String::from("Excluded from analyses")),
            (false, None) => None,
        }
    }

    /// Format the combined hover tooltip for `coord` on `sheet`, including microplate source well
    /// provenance (`Source well: <well>`) alongside any exclusion note (`QOL-3` / `R17.7`).
    #[must_use]
    pub fn cell_hover_tooltip(sheet: &DataSheet, coord: GridCellCoord) -> Option<String> {
        let origin = sheet.plate_well_origin(CellCoord::from(coord));
        let excl = Self::cell_exclusion_tooltip(sheet, coord);
        match (origin, excl) {
            (Some(well), Some(note)) => Some(format!("Source well: {well}\n{note}")),
            (Some(well), None) => Some(format!("Source well: {well}")),
            (None, Some(note)) => Some(note),
            (None, None) => None,
        }
    }

    /// Visible row/column window for the currently selected [`DataSheet`].
    #[must_use]
    pub fn visible_window(&self, doc: &ProjectDocument) -> Option<GridVisibleWindow> {
        let active_id = doc.active_sheet_id.as_ref()?;
        let sheet = doc.data_sheet(active_id)?;
        let total_rows = sheet.archetype.row_count();
        let total_flat_cols = total_flat_data_subcolumns(&sheet.archetype);
        Some(self.tool.visible_window(total_rows, total_flat_cols))
    }

    /// Materialize the two-tier `(Group x Subcolumn)` visible frame strictly for `[start_row..end_row)`
    /// and `[start_col..end_col)` in `O(visible_rows * visible_subcols)` time.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn visible_frame(&self, doc: &ProjectDocument) -> Option<GridVisibleFrame> {
        let active_id = doc.active_sheet_id.as_ref()?;
        let sheet = doc.data_sheet(active_id)?;
        Some(self.visible_frame_for_sheet(sheet))
    }

    /// Materialize the two-tier `(Group x Subcolumn)` visible frame for an explicit [`DataSheet`].
    #[must_use]
    pub fn visible_frame_for_sheet(&self, sheet: &DataSheet) -> GridVisibleFrame {
        let total_rows = sheet.archetype.row_count();
        let total_flat_cols = total_flat_data_subcolumns(&sheet.archetype);
        let window = self.tool.visible_window(total_rows, total_flat_cols);

        let decimal_sep = if self.decimal_separator == ',' { ',' } else { '.' };
        let (tier1_groups, tier2_subcolumns) = build_visible_headers(&sheet.archetype, window.start_col, window.end_col);

        let matches_sheet = self.selection_belongs_to(&sheet.id);
        let sel_bounds = matches_sheet.then(|| selection_flat_bounds(&sheet.archetype, self.tool.anchor, self.tool.active)).flatten();
        let selected_set: std::collections::HashSet<GridCellCoord> = if matches_sheet && !self.selected_coords.is_empty() {
            self.selected_coords.iter().copied().collect()
        } else {
            std::collections::HashSet::new()
        };
        let active_coord = matches_sheet.then_some(self.tool.active).flatten();
        let fmt_ctx = CellFormatContext { decimal_sep, sel_bounds, selected_set: &selected_set, active_coord };
        let mut rows = Vec::with_capacity(window.end_row.saturating_sub(window.start_row));
        for r in window.start_row..window.end_row {
            let leading = build_leading_row(sheet, r, decimal_sep);
            let mut cells = Vec::with_capacity(tier2_subcolumns.len());
            for hdr in &tier2_subcolumns {
                let coord = GridCellCoord::new(r, hdr.col, hdr.subcol);
                let cell = sheet.cell(CellCoord::from(coord)).cloned().unwrap_or_default();
                let formatted = format_grid_cell(sheet, coord, hdr, &cell, &fmt_ctx);
                cells.push(formatted);
            }
            rows.push(VisibleGridRow { row: r, leading, cells });
        }

        GridVisibleFrame {
            sheet_id: sheet.id.clone(),
            kind: sheet.kind(),
            frozen: sheet.frozen,
            row_titles_expanded: effective_row_titles_expanded(sheet, self.row_titles_collapsed_override),
            x_column_title: x_or_time_header_title(&sheet.archetype),
            total_rows,
            total_flat_cols,
            window,
            tier1_groups,
            tier2_subcolumns,
            rows,
        }
    }

    /// Synchronize active decimal separators across the grid view, underlying tool, and import wizards.
    pub fn apply_locale_preset(&mut self, preset: &crate::i18n::LocalePreset) {
        self.decimal_separator = preset.decimal_separator;
        self.tool.decimal_separator = preset.decimal_separator;
        self.import.decimal_separator = preset.decimal_separator;
        self.import_reshape.decimal_separator = preset.decimal_separator;
    }
}

/// Map a [`LinkBorderColor`] to its canonical UI border RGB color (`docs/implementation/data-tables-and-transforms.md` §6.2).
#[must_use]
pub const fn provenance_border_rgba(color: LinkBorderColor) -> Rgba8 {
    match color {
        LinkBorderColor::Blue => Rgba8::rgb(59, 130, 246),
        LinkBorderColor::Green => Rgba8::rgb(22, 163, 74),
        LinkBorderColor::Red => Rgba8::rgb(220, 38, 38),
        LinkBorderColor::Charcoal => Rgba8::rgb(55, 65, 81),
    }
}

fn build_visible_headers(arch: &TableArchetype, start_flat: usize, end_flat: usize) -> (Vec<Tier1GroupHeader>, Vec<Tier2SubcolumnHeader>) {
    if start_flat >= end_flat {
        return (Vec::new(), Vec::new());
    }
    let mut tier1: Vec<Tier1GroupHeader> = Vec::new();
    let mut tier2 = Vec::with_capacity(end_flat - start_flat);

    let sub_labels_cache: Option<Vec<String>> = match arch {
        TableArchetype::Xy(t) => Some(t.y_subcolumn_mode.subcolumn_labels()),
        TableArchetype::Column(t) => Some(t.subcolumn_mode.subcolumn_labels()),
        TableArchetype::Grouped(t) => Some(t.subcolumn_mode.subcolumn_labels()),
        _ => None,
    };

    for flat in start_flat..end_flat {
        let Some((col, subcol)) = resolve_flat_coord(arch, flat) else {
            break;
        };
        let is_calc = matches!(arch, TableArchetype::MultipleVariables(mv) if mv.variables.get(col).is_some_and(|v| matches!(v.source, VariableSource::Calculated { .. })));
        let sub_label = subcolumn_header_label(arch, col, subcol, sub_labels_cache.as_deref());
        tier2.push(Tier2SubcolumnHeader { flat_col: flat, col, subcol, label: sub_label, is_calculated: is_calc });

        if let Some(last) = tier1.last_mut()
            && last.col_index == col
        {
            last.span += 1;
        } else {
            let (title, var_role) = group_header_meta(arch, col);
            tier1.push(Tier1GroupHeader {
                col_index: col,
                letter: default_column_label(col),
                title,
                start_flat_col: flat,
                span: 1,
                variable_role: var_role,
            });
        }
    }

    (tier1, tier2)
}

fn group_header_meta(arch: &TableArchetype, col: usize) -> (String, Option<VariableRoleHeader>) {
    if let TableArchetype::MultipleVariables(mv) = arch {
        match mv.variables.get(col) {
            Some(var) => (var.title.clone(), Some(build_variable_role_header(col, var))),
            None => (default_column_label(col), None),
        }
    } else {
        archetype_column_title(arch, col)
    }
}

fn archetype_column_title(arch: &TableArchetype, col: usize) -> (String, Option<VariableRoleHeader>) {
    let title = match arch {
        TableArchetype::Xy(t) => t.data_sets.get(col).map(|d| d.title.clone()),
        TableArchetype::Column(t) => t.data_sets.get(col).map(|d| d.title.clone()),
        TableArchetype::Grouped(t) => t.data_sets.get(col).map(|d| d.title.clone()),
        TableArchetype::Contingency(t) => t.data_sets.get(col).map(|d| d.title.clone()),
        TableArchetype::Survival(t) => t.cohorts.get(col).map(|d| d.title.clone()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col).map(|d| d.title.clone()),
        TableArchetype::MultipleVariables(t) => t.variables.get(col).map(|v| v.title.clone()),
        TableArchetype::Nested(t) => t.groups.get(col).map(|g| g.title.clone()),
    };
    (title.unwrap_or_else(|| default_column_label(col)), None)
}

/// Return Tier-2 subcolumn header labels for group/data-set column `col` (`A:1..A:k` for `Nested`,
/// `Y1..Yn` / `Mean, SD, N` for `Xy`/`Column`/`Grouped`, or single role/kind headers).
#[must_use]
pub fn subcolumn_header_labels(arch: &TableArchetype, col: usize) -> Vec<String> {
    match arch {
        TableArchetype::Xy(t) if col < t.data_sets.len() => t.y_subcolumn_mode.subcolumn_labels(),
        TableArchetype::Column(t) if col < t.data_sets.len() => t.subcolumn_mode.subcolumn_labels(),
        TableArchetype::Grouped(t) if col < t.data_sets.len() => t.subcolumn_mode.subcolumn_labels(),
        TableArchetype::Nested(t) => t
            .groups
            .get(col)
            .map(|g| {
                let units = g.biological_unit_count().max(1);
                (0..units)
                    .map(|subcol| g.subcolumn_titles.get(subcol).cloned().unwrap_or_else(|| format!("{}:{}", default_column_label(col), subcol + 1)))
                    .collect()
            })
            .unwrap_or_default(),
        TableArchetype::MultipleVariables(mv) => mv.variables.get(col).map(|v| vec![role_short_label(v.role, v.role_inferred)]).unwrap_or_default(),
        TableArchetype::Contingency(t) if col < t.data_sets.len() => vec![String::from("Count")],
        TableArchetype::Survival(t) if col < t.cohorts.len() => vec![String::from("Status")],
        TableArchetype::PartsOfWhole(t) if col < t.data_sets.len() => vec![String::from("Value")],
        _ => Vec::new(),
    }
}

/// Return a compact group-level badge summarizing biological units (`Nested`) or replicate
/// subcolumn modes (`Xy`, `Column`, `Grouped`) for column `col`, or `None` for single columns.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn biological_unit_label(arch: &TableArchetype, col: usize) -> Option<String> {
    match arch {
        TableArchetype::Nested(t) => t.groups.get(col).map(|grp| {
            let count = grp.biological_unit_count();
            format!("{count} bio unit{}", if count == 1 { "" } else { "s" })
        }),
        TableArchetype::Xy(t) => t.data_sets.get(col).and_then(|_| replicate_mode_badge(t.y_subcolumn_mode)),
        TableArchetype::Column(t) => t.data_sets.get(col).and_then(|_| replicate_mode_badge(t.subcolumn_mode)),
        TableArchetype::Grouped(t) => t.data_sets.get(col).and_then(|_| replicate_mode_badge(t.subcolumn_mode)),
        TableArchetype::Contingency(_) | TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) | TableArchetype::MultipleVariables(_) => None,
    }
}

#[cfg(any(test, feature = "test-support"))]
fn replicate_mode_badge(mode: SubcolumnMode) -> Option<String> {
    match mode {
        SubcolumnMode::Single => None,
        SubcolumnMode::RawReplicates(n) => Some(format!("{n} replicate{}", if n == 1 { "" } else { "s" })),
        SubcolumnMode::MeanSd => Some(String::from("Mean / SD")),
        SubcolumnMode::MeanSem => Some(String::from("Mean / SEM")),
        SubcolumnMode::MeanSdN => Some(String::from("Mean / SD / N")),
        SubcolumnMode::MeanSemN => Some(String::from("Mean / SEM / N")),
        SubcolumnMode::MeanCvN => Some(String::from("Mean / %CV / N")),
        SubcolumnMode::MeanLowHigh => Some(String::from("Mean / -Err / +Err")),
        SubcolumnMode::UpperLowerLimits => Some(String::from("Mean / Lower / Upper")),
        SubcolumnMode::MedianIqr => Some(String::from("Median / Q1 / Q3")),
    }
}

fn subcolumn_header_label(arch: &TableArchetype, col: usize, subcol: usize, cached: Option<&[String]>) -> String {
    if let Some(labels) = cached {
        return labels.get(subcol).cloned().unwrap_or_else(|| format!("Y{}", subcol + 1));
    }
    subcolumn_header_labels(arch, col).get(subcol).cloned().unwrap_or_else(|| String::from("Y"))
}

// ============================================================================
// Cell Formatting, Exclusions, Provenance Borders & Typed Validation
// ============================================================================

fn effective_row_titles_expanded(sheet: &DataSheet, override_flag: Option<bool>) -> bool {
    if let Some(val) = override_flag {
        return val;
    }
    match &sheet.archetype {
        TableArchetype::Xy(t) => t.row_titles_expanded,
        TableArchetype::Column(t) => t.row_titles_expanded,
        TableArchetype::Survival(t) => t.row_titles_expanded,
        TableArchetype::MultipleVariables(t) => t.row_titles_expanded,
        TableArchetype::Nested(t) => t.row_titles_expanded,
        TableArchetype::Grouped(_) | TableArchetype::Contingency(_) | TableArchetype::PartsOfWhole(_) => true,
    }
}

fn x_or_time_header_title(arch: &TableArchetype) -> Option<String> {
    match arch {
        TableArchetype::Xy(t) => Some(t.x_title.clone()),
        TableArchetype::Survival(t) => Some(t.time_title.clone()),
        TableArchetype::PartsOfWhole(_) => Some(String::from("Slice")),
        _ => None,
    }
}

fn build_leading_row(sheet: &DataSheet, row: usize, decimal_sep: char) -> LeadingRowData {
    let row_title = match &sheet.archetype {
        TableArchetype::Xy(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        TableArchetype::Column(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        TableArchetype::Grouped(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        TableArchetype::Contingency(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        TableArchetype::Survival(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row).cloned().unwrap_or_default(),
        TableArchetype::MultipleVariables(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        TableArchetype::Nested(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
    };

    let (x_or_time_display, x_excluded) = match &sheet.archetype {
        TableArchetype::Xy(t) => match &t.x_mode {
            XColumnMode::GeneratedSequence { .. } => (t.x_value_at(row).map(|v| format_compact_f64(v, decimal_sep)), false),
            _ => match t.x_cells.get(row).and_then(|subs| subs.first()) {
                Some(cell) => (Some(format_cell_value(&cell.value, decimal_sep)), cell.excluded),
                None => (None, false),
            },
        },
        TableArchetype::Survival(t) => match t.times.get(row) {
            Some(cell) => (Some(format_cell_value(&cell.value, decimal_sep)), cell.excluded),
            None => (None, false),
        },
        TableArchetype::PartsOfWhole(t) => (t.slice_labels.get(row).cloned(), false),
        _ => (None, false),
    };

    LeadingRowData { row, row_title, x_or_time_display, x_excluded }
}

struct CellFormatContext<'a> {
    decimal_sep: char,
    sel_bounds: Option<(usize, usize, usize, usize)>,
    selected_set: &'a std::collections::HashSet<GridCellCoord>,
    active_coord: Option<GridCellCoord>,
}

fn format_grid_cell(
    sheet: &DataSheet,
    coord: GridCellCoord,
    hdr: &Tier2SubcolumnHeader,
    cell: &Cell,
    ctx: &CellFormatContext<'_>,
) -> FormattedGridCell {
    let display_text = format_cell_value(&cell.value, ctx.decimal_sep);
    let region = find_linked_region_at(sheet, coord);
    let provenance_border = region.and_then(LinkedDataRegion::border_color);
    let provenance_border_rgba = provenance_border.map(provenance_border_rgba);
    let link_id = region.map(|r| r.id.clone());

    let is_selected = if !ctx.selected_set.is_empty() {
        ctx.selected_set.contains(&coord)
    } else {
        ctx.sel_bounds.is_some_and(|(r0, r1, f0, f1)| coord.row >= r0 && coord.row <= r1 && hdr.flat_col >= f0 && hdr.flat_col <= f1)
    };
    let is_active = ctx.active_coord == Some(coord);
    let validation_error = validate_cell_for_archetype(sheet, coord, cell);

    let text_color = if cell.excluded { Rgba8::rgb(37, 99, 235) } else { Rgba8::rgb(24, 28, 36) };
    let visual = CellVisualStyle {
        text_color,
        italic: cell.excluded,
        strikethrough: cell.excluded,
        excluded_badge: cell.excluded.then(|| String::from("*")),
        provenance_border,
        provenance_border_rgba,
        link_id,
        validation_error,
        is_selected,
        is_active,
        is_calculated: hdr.is_calculated,
    };

    FormattedGridCell { coord, flat_col: hdr.flat_col, display_text, excluded: cell.excluded, visual }
}

fn format_cell_value(val: &CellValue, decimal_sep: char) -> String {
    match val {
        CellValue::Empty => String::new(),
        CellValue::Number(v) if v.is_finite() => format_compact_f64(*v, decimal_sep),
        CellValue::Number(_) => String::new(),
        CellValue::Text(s) => s.clone(),
    }
}

pub(super) fn format_compact_f64(value: f64, decimal_sep: char) -> String {
    let normalized = if value == 0.0 { 0.0 } else { value };
    let formatted = format!("{normalized}");
    if decimal_sep == ',' { formatted.replace('.', ",") } else { formatted }
}

/// Format a grid [`Cell`] for display under `preset`, applying regional decimal separators,
/// typography minus signs, and trailing `*` exclusion markers while keeping formulas/text intact.
#[must_use]
pub fn format_cell_display(cell: &Cell, preset: impl Borrow<LocalePreset>) -> String {
    let preset = preset.borrow();
    let base = match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Number(v) if v.is_finite() => format_localized_f64(*v, preset),
        CellValue::Number(_) => String::new(),
        CellValue::Text(s) => s.clone(),
    };
    if cell.excluded && !base.is_empty() { format!("{base}*") } else { base }
}

/// Parse a user-entered localized numeric string into a finite `f64`.
///
/// Formulas starting with `=` return `None` so callers preserve formula expressions verbatim
/// without corrupting commas or numbers inside formulas.
#[must_use]
pub fn parse_localized_number_input(raw: &str, preset: impl Borrow<LocalePreset>) -> Option<f64> {
    let preset = preset.borrow();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('=') {
        return None;
    }

    let (neg, body) = split_leading_sign(trimmed, &preset.minus_sign);
    if body.is_empty() {
        return None;
    }

    let (mantissa, exp_suffix) = match body.find(['e', 'E']) {
        Some(idx) => {
            let m = body.get(..idx)?;
            let exp_body = body.get(idx + 1..)?;
            let normalized_exp = normalize_exponent_suffix(exp_body, &preset.minus_sign)?;
            (m, Some(normalized_exp))
        }
        None => (body, None),
    };

    let ascii_mantissa = normalize_mantissa(mantissa, preset)?;
    let mut normalized = String::new();
    if neg {
        normalized.push('-');
    }
    normalized.push_str(&ascii_mantissa);
    if let Some(exp) = exp_suffix {
        normalized.push('e');
        normalized.push_str(&exp);
    }

    normalized.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn format_localized_f64(value: f64, preset: &LocalePreset) -> String {
    let normalized = if value == 0.0 { 0.0 } else { value };
    let mut text = format!("{normalized}");
    if let Some(rest) = text.strip_prefix('-') {
        text = format!("{}{rest}", preset.minus_sign);
    }
    if preset.decimal_separator != '.' {
        text = text.replace('.', &preset.decimal_separator.to_string());
    }
    text
}

fn split_leading_sign<'a>(s: &'a str, preset_minus: &str) -> (bool, &'a str) {
    if !preset_minus.is_empty()
        && let Some(rest) = s.strip_prefix(preset_minus)
    {
        return (true, rest);
    }
    if let Some(rest) = s.strip_prefix('\u{2212}') {
        return (true, rest);
    }
    if let Some(rest) = s.strip_prefix('-') {
        return (true, rest);
    }
    if let Some(rest) = s.strip_prefix('+') {
        return (false, rest);
    }
    (false, s)
}

fn normalize_exponent_suffix(exp_body: &str, preset_minus: &str) -> Option<String> {
    if exp_body.is_empty() {
        return None;
    }
    let (exp_neg, digits) = split_leading_sign(exp_body, preset_minus);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(if exp_neg { format!("-{digits}") } else { digits.to_owned() })
}

fn normalize_mantissa(mantissa: &str, preset: &LocalePreset) -> Option<String> {
    let dec = preset.decimal_separator;
    let dec_count = mantissa.chars().filter(|&c| c == dec).count();
    if dec_count > 1 {
        return None;
    }

    if dec_count == 1 {
        let (int_raw, frac_raw) = mantissa.split_once(dec)?;
        if (int_raw.is_empty() && frac_raw.is_empty()) || !frac_raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let clean_int = if int_raw.is_empty() {
            String::new()
        } else {
            let mut seps = Vec::with_capacity(5);
            if let Some(t) = preset.thousands_separator
                && t != dec
            {
                seps.push(t);
            }
            for fallback in [' ', '\u{00a0}', '\u{202f}', if dec == ',' { '.' } else { ',' }] {
                if fallback != dec && !seps.contains(&fallback) {
                    seps.push(fallback);
                }
            }
            strip_thousands_grouping(int_raw, &seps)?
        };
        return Some(format!("{clean_int}.{frac_raw}"));
    }

    if mantissa.bytes().all(|b| b.is_ascii_digit()) {
        return (!mantissa.is_empty()).then(|| mantissa.to_owned());
    }

    let mut plain_seps = Vec::with_capacity(4);
    if let Some(t) = preset.thousands_separator
        && t != dec
    {
        plain_seps.push(t);
    }
    for space in [' ', '\u{00a0}', '\u{202f}'] {
        if !plain_seps.contains(&space) {
            plain_seps.push(space);
        }
    }
    if let Some(clean_int) = strip_thousands_grouping(mantissa, &plain_seps) {
        return Some(clean_int);
    }

    if dec == ',' && preset.thousands_separator != Some('.') && mantissa.chars().filter(|&c| c == '.').count() == 1 {
        let (int_raw, frac_raw) = mantissa.split_once('.')?;
        let valid_parts = !(int_raw.is_empty() && frac_raw.is_empty())
            && int_raw.bytes().all(|b| b.is_ascii_digit())
            && frac_raw.bytes().all(|b| b.is_ascii_digit());
        if valid_parts {
            return Some(mantissa.to_owned());
        }
    }

    None
}

fn strip_thousands_grouping(int_part: &str, allowed_seps: &[char]) -> Option<String> {
    if int_part.is_empty() {
        return None;
    }
    if int_part.bytes().all(|b| b.is_ascii_digit()) {
        return Some(int_part.to_owned());
    }
    for &sep in allowed_seps {
        if !int_part.contains(sep) {
            continue;
        }
        let mut parts = int_part.split(sep);
        let first = parts.next()?;
        if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut out = String::from(first);
        let mut group_count = 0usize;
        for part in parts {
            if part.len() != 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            out.push_str(part);
            group_count += 1;
        }
        if group_count > 0 {
            return Some(out);
        }
    }
    None
}

fn validate_cell_for_archetype(sheet: &DataSheet, coord: GridCellCoord, cell: &Cell) -> Option<String> {
    if cell.excluded || cell.is_empty() {
        return None;
    }
    match &sheet.archetype {
        TableArchetype::Contingency(cont) => {
            if let Err(err) = cont.count_at(coord.row, coord.col) {
                return Some(err.to_string());
            }
        }
        TableArchetype::Survival(surv) => {
            let Some(v) = cell.value.finite_f64() else {
                return Some(String::from("survival status must be numeric (event/censored code)"));
            };
            if v.fract() != 0.0 || (v as i64 != surv.event_code && v as i64 != surv.censored_code) {
                return Some(format!("status code must be {} or {}", surv.event_code, surv.censored_code));
            }
        }
        TableArchetype::PartsOfWhole(_) => {
            let Some(v) = cell.value.finite_f64() else {
                return Some(String::from("slice value must be numeric"));
            };
            if v < 0.0 {
                return Some(String::from("slice value must be >= 0"));
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            if let Some(var) = mv.variables.get(coord.col)
                && matches!(var.role, VariableRole::Continuous | VariableRole::Calculated)
                && matches!(cell.value, CellValue::Text(_))
            {
                return Some(String::from("continuous variable expects numeric value"));
            }
        }
        TableArchetype::Xy(_) | TableArchetype::Column(_) | TableArchetype::Grouped(_) | TableArchetype::Nested(_) => {
            if matches!(cell.value, CellValue::Text(_)) {
                return Some(String::from("numeric observation expected"));
            }
        }
    }
    None
}

pub(crate) fn cell_existing_text(cell: Option<&Cell>) -> String {
    cell.map(|c| match &c.value {
        CellValue::Empty => String::new(),
        CellValue::Number(v) => v.to_string(),
        CellValue::Text(s) => s.clone(),
    })
    .unwrap_or_default()
}

pub(crate) fn parse_grid_scalar_value(final_text: &str, preset: &LocalePreset) -> Value {
    if final_text.starts_with('*') {
        Value::String(final_text.to_owned())
    } else if let Some(num) = parse_localized_number_input(final_text, preset)
        && num.is_finite()
    {
        json!(num)
    } else {
        Value::String(final_text.to_owned())
    }
}

pub(crate) fn parse_grid_cell_widget_id(wid: &str) -> Option<GridCellCoord> {
    let tail = wid.strip_prefix("grid.cell.")?;
    let mut parts = tail.split('.');
    let row = parts.next()?.parse::<usize>().ok()?;
    let col = parts.next()?.parse::<usize>().ok()?;
    let subcol = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
    Some(GridCellCoord::new(row, col, subcol))
}

pub(crate) fn parse_x_cell_widget_id(wid: &str) -> Option<(usize, usize)> {
    if let Some(tail) = wid.strip_prefix("grid.xcell.").or_else(|| wid.strip_prefix("grid.x.")) {
        let mut parts = tail.split('.');
        let row = parts.next()?.parse::<usize>().ok()?;
        let subcol = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        return Some((row, subcol));
    }
    if let Some(tail) = wid.strip_prefix("grid.cell.") {
        let mut parts = tail.split('.');
        let row = parts.next()?.parse::<usize>().ok()?;
        let tag = parts.next()?;
        if tag.eq_ignore_ascii_case("x") {
            let subcol = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            return Some((row, subcol));
        }
    }
    None
}

/// Resolve a grid localization key with English fallback and caller-supplied default string.
#[must_use]
pub fn grid_tr(locale: &str, key: &str, fallback: &'static str) -> &'static str {
    let canonical = crate::i18n::normalize_locale(locale);
    crate::i18n::try_tr(canonical, key).or_else(|| crate::i18n::try_tr("en", key)).unwrap_or(fallback)
}
