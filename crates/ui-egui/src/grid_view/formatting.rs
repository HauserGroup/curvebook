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
    (arch.column_title(col).map_or_else(|| default_column_label(col), str::to_owned), None)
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
    if let Some(collapsed) = override_flag {
        return !collapsed;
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
    let row_title = sheet.archetype.row_title(row).unwrap_or_default().to_owned();

    let (x_or_time_display, x_excluded) = match &sheet.archetype {
        TableArchetype::Xy(t) => match &t.x_mode {
            XColumnMode::GeneratedSequence { .. } => {
                if row < t.row_count() {
                    let cell = t.materialized_x_cell_at(row);
                    (Some(format_cell_value(&cell.value, decimal_sep)), cell.excluded)
                } else {
                    (None, false)
                }
            }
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

/// Canonical independent `X` / elapsed-time cell shown, copied and searched in the grid.
///
/// `GeneratedSequence` X columns always take their value from the generator via
/// [`curvebook_doc::XyTable::materialized_x_cell_at`] (exclusion from the stored slot), so a slot
/// frozen by an earlier exclusion can never show a stale number (`CB-1152`). Every other mode
/// borrows the stored cell.
#[must_use]
pub fn effective_x_or_time_cell(arch: &TableArchetype, row: usize, subcol: usize) -> Option<std::borrow::Cow<'_, Cell>> {
    if let TableArchetype::Xy(xy) = arch
        && matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })
    {
        return (subcol == 0 && row < xy.row_count()).then(|| std::borrow::Cow::Owned(xy.materialized_x_cell_at(row)));
    }
    arch.x_or_time_cell(row, subcol).map(std::borrow::Cow::Borrowed)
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

use curvebook_ui_state::normalize_custom_minus;
pub use curvebook_ui_state::parse_localized_number_input;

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

pub(crate) fn cell_existing_text(cell: Option<&Cell>, preset: &LocalePreset) -> String {
    cell.map(|c| match &c.value {
        CellValue::Empty => String::new(),
        CellValue::Number(v) => crate::i18n::format_localized_draft_f64(*v, preset),
        CellValue::Text(s) => s.clone(),
    })
    .unwrap_or_default()
}

/// Parse one typed or pasted grid token under `preset` into a wire value: `null`, a number, text, or
/// `{ "value", "excluded" }` when the token carries a trailing `*`.
#[must_use]
pub fn parse_grid_scalar_value(final_text: &str, preset: &LocalePreset) -> Value {
    parse_grid_scalar_value_with_mode(final_text, preset, curvebook_doc::CellParseMode::Numeric)
}

pub(crate) fn parse_grid_scalar_value_with_mode(final_text: &str, preset: &LocalePreset, mode: curvebook_doc::CellParseMode) -> Value {
    let trimmed = final_text.trim();
    if trimmed.is_empty() {
        return Value::Null;
    }
    if mode == curvebook_doc::CellParseMode::LiteralText {
        return Value::String(final_text.to_owned());
    }
    if mode == curvebook_doc::CellParseMode::Numeric && trimmed.starts_with('=') {
        return Value::String(trimmed.to_owned());
    }
    let normalized = normalize_custom_minus(trimmed, &preset.minus_sign);
    let cell = Cell::parse_import_token_with_thousands(&normalized, preset.decimal_separator, preset.thousands_separator, true);
    if mode == curvebook_doc::CellParseMode::InferredText
        && (cell.excluded || !matches!(cell.value, CellValue::Number(_)) || curvebook_doc::is_leading_zero_integer_token(&normalized, false))
    {
        return Value::String(final_text.to_owned());
    }
    match cell.value {
        CellValue::Empty => Value::Null,
        CellValue::Number(num) if cell.excluded => json!({ "value": num, "excluded": true }),
        CellValue::Number(num) => json!(num),
        CellValue::Text(text) if cell.excluded => json!({ "value": text, "excluded": true }),
        CellValue::Text(_) => Value::String(final_text.to_owned()),
    }
}

fn is_missing_sentinel_token(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let check = |s: &str| {
        s.eq_ignore_ascii_case("na")
            || s.eq_ignore_ascii_case("n/a")
            || s.eq_ignore_ascii_case("nan")
            || s.eq_ignore_ascii_case("null")
            || matches!(s, "-" | "." | "\u{2014}" | "\u{2013}")
    };
    if check(trimmed) {
        return true;
    }
    let (core, starred) = curvebook_doc::strip_asterisk_exclusion(trimmed);
    starred && (core.is_empty() || check(core))
}

fn token_is_numeric_or_excluded_number(raw: &str, decimal_separator: char) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let normalized = trimmed.replace('\u{2212}', "-");
    let dec = if decimal_separator == ',' { ',' } else { '.' };
    let thousands = if dec == ',' { Some('.') } else { Some(',') };
    let parsed_plain = Cell::parse_import_token(&normalized, dec, true);
    if matches!(parsed_plain.value, CellValue::Number(_)) {
        return true;
    }
    let parsed_grouped = Cell::parse_import_token_with_thousands(&normalized, dec, thousands, true);
    matches!(parsed_grouped.value, CellValue::Number(_))
}

/// Decide whether `Edit › Paste Transpose` should activate `promote_post_transpose_header` so
/// column 0 of a row-oriented clipboard block (e.g. `"Control\t1.2\t1.4\nDrug\t3.1\t3.5"`)
/// populates destination column titles cleanly.
///
/// Returns `true` ONLY when:
/// 1. `anchor.row == 0`,
/// 2. every non-empty token in column 0 is non-numeric and NOT an excluded number (`45.6*`) or
///    missing-value sentinel (`NA`, `N/A`, `NaN`, `NULL`, `-`, `.`) — with at least one non-empty
///    text header token present in column 0, AND
/// 3. at least one remaining column (`col >= 1`) contains numeric data.
#[must_use]
pub fn should_propagate_transposed_headers(raw_text: &str, anchor: GridCellCoord, delimiter: char, decimal_separator: char) -> bool {
    if anchor.row != 0 {
        return false;
    }
    let clean = raw_text.strip_prefix('\u{FEFF}').unwrap_or(raw_text).replace('\0', "");
    if clean.trim().is_empty() {
        return false;
    }
    let opts = curvebook_doc::DelimitedScanOptions { delimiter, quote_char: Some('"') };
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let scan_res = curvebook_doc::scan_delimited(&clean, opts, |field| {
        cur_row.push(field.text);
        if field.end_of_record {
            if cur_row.iter().any(|tok| !tok.trim().is_empty()) {
                rows.push(std::mem::take(&mut cur_row));
            } else {
                cur_row.clear();
            }
        }
        Ok::<(), std::convert::Infallible>(())
    });
    if scan_res.is_err() {
        return false;
    }
    if cur_row.iter().any(|tok| !tok.trim().is_empty()) {
        rows.push(cur_row);
    }
    if rows.is_empty() {
        return false;
    }

    let mut saw_header_token = false;
    let mut saw_numeric_in_remaining = false;
    for row in &rows {
        if let Some(col0) = row.first() {
            let trimmed = col0.trim();
            if !trimmed.is_empty() {
                if is_missing_sentinel_token(trimmed) || token_is_numeric_or_excluded_number(trimmed, decimal_separator) {
                    return false;
                }
                saw_header_token = true;
            }
        }
        if !saw_numeric_in_remaining {
            for tok in row.iter().skip(1) {
                if token_is_numeric_or_excluded_number(tok, decimal_separator) {
                    saw_numeric_in_remaining = true;
                    break;
                }
            }
        }
    }
    saw_header_token && saw_numeric_in_remaining
}

/// Build `table.paste` / `table.pasteTranspose` parameters honoring the active locale's decimal
/// separator and defaulting tab-free clipboard pastes (such as period-decimal thousands-grouped
/// single columns `1,234\n2,345`) to single-column `\t` rather than comma splitting (`CB-125`, `CB-126`).
pub(crate) fn build_grid_paste_params(sheet_id: &SheetId, raw_text: &str, anchor: GridCellCoord, preset: &LocalePreset) -> Value {
    build_grid_paste_params_with_transpose(sheet_id, raw_text, anchor, preset, false)
}

/// Build `table.paste` / `table.pasteTranspose` parameters, enabling `propagate_title_header`
/// automatically when `transpose == true` and [`should_propagate_transposed_headers`] detects a
/// row-oriented labeled table pasted at row 0.
pub(crate) fn build_grid_paste_params_with_transpose(
    sheet_id: &SheetId,
    raw_text: &str,
    anchor: GridCellCoord,
    preset: &LocalePreset,
    transpose: bool,
) -> Value {
    let clean_clip = raw_text.strip_prefix('\u{FEFF}').unwrap_or(raw_text).replace('\0', "");
    let dec = if preset.decimal_separator == ',' { ',' } else { '.' };
    let delim_char = if dec == ',' && !clean_clip.contains('\t') && clean_clip.contains(';') { ';' } else { '\t' };
    let propagate_title_header = transpose && should_propagate_transposed_headers(&clean_clip, anchor, delim_char, dec);
    json!({
        "sheet_id": sheet_id.as_str(),
        "text": clean_clip,
        "start_row": anchor.row,
        "start_col": anchor.col,
        "start_subcol": anchor.subcol,
        "delimiter": delim_char.to_string(),
        "decimal_separator": dec.to_string(),
        "propagate_title_header": propagate_title_header,
    })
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

#[cfg(test)]
mod tests {
    use curvebook_doc::{DataSheet, SequenceProgression, SubcolumnMode, TableArchetype, XColumnMode, XyTable};

    use crate::grid_view::GridViewState;

    #[test]
    fn visible_frame_materializes_generated_sequence_x_values() {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
        xy.x_mode = XColumnMode::GeneratedSequence { start: 10.0, step: 2.5, progression: SequenceProgression::Arithmetic };
        let ds = DataSheet::new("ds-seq", "Seq", TableArchetype::Xy(xy)).unwrap();
        let grid = GridViewState::default();
        let frame = grid.visible_frame_for_sheet(&ds);
        assert_eq!(frame.rows.len(), 4);
        assert_eq!(frame.rows[0].leading.x_or_time_display.as_deref(), Some("10"));
        assert_eq!(frame.rows[1].leading.x_or_time_display.as_deref(), Some("12.5"));
        assert_eq!(frame.rows[2].leading.x_or_time_display.as_deref(), Some("15"));
    }

    #[test]
    fn should_propagate_transposed_headers_handles_lab_tables_and_edge_cases() {
        use super::should_propagate_transposed_headers;
        use curvebook_tools::GridCellCoord;

        let r0 = GridCellCoord::new(0, 0, 0);
        let r0_col2 = GridCellCoord::new(0, 2, 0);
        let r1 = GridCellCoord::new(1, 0, 0);

        // Positive cases: row-oriented lab tables at row 0.
        assert!(should_propagate_transposed_headers("Control\t1.2\t1.4\nDrug\t3.1\t3.5", r0, '\t', '.'));
        assert!(should_propagate_transposed_headers("Control\t1.2\t1.4\nDrug\t3.1\t3.5", r0_col2, '\t', '.'));
        // Comma decimals & semicolon delimiter.
        assert!(should_propagate_transposed_headers("Kontrolle;1,2;1,4\nWirkstoff;3,1;3,5", r0, ';', ','));
        assert!(should_propagate_transposed_headers("Kontrolle\t1,25\t2,5\nWirkstoff\t3,75\t4,0", r0, '\t', ','));
        // Scientific notation and excluded numeric data in remaining columns.
        assert!(should_propagate_transposed_headers("Vehicle\t1.2e-3\t4.5E+2\nInhibitor\t3.1*\tNA", r0, '\t', '.'));
        // Partially empty column 0 (one blank row label, one text label) still valid when non-empty col0 tokens are text.
        assert!(should_propagate_transposed_headers("Control\t1.2\t1.4\n\t3.1\t3.5", r0, '\t', '.'));

        // Negative cases: anchor.row > 0.
        assert!(!should_propagate_transposed_headers("Control\t1.2\t1.4\nDrug\t3.1\t3.5", r1, '\t', '.'));
        // All-numeric matrix.
        assert!(!should_propagate_transposed_headers("1.0\t2.0\t3.0\n4.0\t5.0\t6.0", r0, '\t', '.'));
        // Comma-decimal numeric column 0.
        assert!(!should_propagate_transposed_headers("1,25\t2,5\n3,75\t4,0", r0, '\t', ','));
        // Scientific notation in column 0.
        assert!(!should_propagate_transposed_headers("1e-5\t2.0\n1e-4\t3.0", r0, '\t', '.'));
        // Excluded numbers in column 0 MUST NOT be treated as text headers.
        assert!(!should_propagate_transposed_headers("45.6*\t1.2\nDrug\t3.5", r0, '\t', '.'));
        assert!(!should_propagate_transposed_headers("*45.6\t1.2\n*12.3\t3.5", r0, '\t', '.'));
        assert!(!should_propagate_transposed_headers("12,5*\t1,2\nDrug\t3,5", r0, '\t', ','));
        // Missing sentinels in column 0 MUST NOT be treated as text headers.
        for sentinel in ["NA", "na", "N/A", "n/a", "NaN", "NULL", "-", ".", "\u{2014}", "NA*"] {
            let text = format!("{sentinel}\t1.2\t1.4\nDrug\t3.1\t3.5");
            assert!(!should_propagate_transposed_headers(&text, r0, '\t', '.'), "sentinel `{sentinel}` must not count as text header");
        }
        // Pure text with no numeric data in remaining columns.
        assert!(!should_propagate_transposed_headers("Control\tMale\nDrug\tFemale", r0, '\t', '.'));
        // Single-column paste (no remaining columns).
        assert!(!should_propagate_transposed_headers("Control\nDrug", r0, '\t', '.'));
        // Empty column 0 everywhere.
        assert!(!should_propagate_transposed_headers("\t1.2\t1.4\n\t3.1\t3.5", r0, '\t', '.'));
        // Empty text.
        assert!(!should_propagate_transposed_headers("   \n  ", r0, '\t', '.'));
    }
}
