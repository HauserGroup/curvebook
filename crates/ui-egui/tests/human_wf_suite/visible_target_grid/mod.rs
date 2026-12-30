//! Core single-view & multi-sheet `visible-target` human-path guard suite.
//!
//! Enforces the invariant across all data-grid entry points (keyboard shortcuts, pointer drags,
//! toolbar buttons & split dropdowns, top menu bar, Command Palette, and context menus):
//! a command acts ONLY on the table and cells the user can visibly see are selected.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use curvebook_doc::{Cell, CellCoord, CellValue, DataSheet, ProjectDocument, SheetId};
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::interaction::{KeyModifiers, PointerButton};
use curvebook_ui_egui::os_integration::StubPlatformClipboardAdapter;
use egui::{Key, Modifiers, Pos2};

use crate::human_wf_common::{EguiWfHarness, TestRes, default_viewport, ensure};

pub mod core_targeting;
pub mod recent_commands;
pub mod round2_guards;

/// Compact deterministic snapshot of a single spreadsheet cell (value + exclusion flag).
#[derive(Debug, Clone, PartialEq)]
pub struct CellSnap {
    pub value: CellValue,
    pub excluded: bool,
}

impl CellSnap {
    #[must_use]
    pub fn from_cell(cell: &Cell) -> Self {
        Self { value: cell.value.clone(), excluded: cell.excluded }
    }

    #[must_use]
    pub const fn empty() -> Self {
        Self { value: CellValue::Empty, excluded: false }
    }

    #[must_use]
    pub fn num(v: f64) -> Self {
        Self { value: CellValue::from_finite_or_empty(v), excluded: false }
    }

    #[must_use]
    pub fn ex_num(v: f64) -> Self {
        Self { value: CellValue::from_finite_or_empty(v), excluded: true }
    }

    #[must_use]
    pub fn with_excluded(mut self, excluded: bool) -> Self {
        self.excluded = excluded;
        self
    }

    #[must_use]
    pub fn approx_eq(&self, other: &Self) -> bool {
        if self.excluded != other.excluded {
            return false;
        }
        match (&self.value, &other.value) {
            (CellValue::Empty, CellValue::Empty) => true,
            (CellValue::Number(a), CellValue::Number(b)) => (a - b).abs() <= 1e-9,
            (CellValue::Text(a), CellValue::Text(b)) => a == b,
            _ => false,
        }
    }
}

impl fmt::Display for CellSnap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.value {
            CellValue::Empty => write!(f, "empty")?,
            CellValue::Number(v) => write!(f, "{v}")?,
            CellValue::Text(s) => write!(f, "{s:?}")?,
        }
        if self.excluded {
            write!(f, "*")?;
        }
        Ok(())
    }
}

/// Complete immutable snapshot of a single [`DataSheet`] for cell-by-cell diff assertions.
#[derive(Debug, Clone)]
pub struct TableSnapshot {
    pub id: SheetId,
    pub title: String,
    pub rows: usize,
    pub cols: usize,
    pub subcols: Vec<usize>,
    pub col_titles: Vec<String>,
    pub row_titles: Vec<String>,
    pub x_subcols: usize,
    /// `x_cells[row][subcol]`
    pub x_cells: Vec<Vec<CellSnap>>,
    /// `data_cells[row][col][subcol]`
    pub data_cells: Vec<Vec<Vec<CellSnap>>>,
}

impl TableSnapshot {
    #[must_use]
    pub fn capture(ds: &DataSheet) -> Self {
        let rows = ds.archetype.row_count();
        let cols = ds.archetype.column_count();
        let mut subcols = Vec::with_capacity(cols);
        for c in 0..cols {
            let mut sc = 0usize;
            while sc < 16 && rows > 0 && ds.archetype.data_cell(CellCoord::new(0, c, sc)).is_some() {
                sc += 1;
            }
            subcols.push(sc.max(usize::from(rows == 0)));
        }
        let col_titles: Vec<String> = (0..cols).map(|c| ds.archetype.column_title(c).unwrap_or("").to_owned()).collect();
        let row_titles: Vec<String> = (0..rows).map(|r| ds.archetype.row_title(r).unwrap_or("").to_owned()).collect();

        let mut x_subcols = 0usize;
        while x_subcols < 4 && rows > 0 && ds.archetype.x_or_time_cell(0, x_subcols).is_some() {
            x_subcols += 1;
        }
        let mut x_cells = Vec::with_capacity(rows);
        for r in 0..rows {
            let mut row_vec = Vec::with_capacity(x_subcols);
            for sc in 0..x_subcols {
                let snap = ds.archetype.x_or_time_cell(r, sc).map_or_else(CellSnap::empty, CellSnap::from_cell);
                row_vec.push(snap);
            }
            x_cells.push(row_vec);
        }

        let mut data_cells = Vec::with_capacity(rows);
        for r in 0..rows {
            let mut row_cols = Vec::with_capacity(cols);
            for (c, &sc_count) in subcols.iter().enumerate() {
                let mut sc_vec = Vec::with_capacity(sc_count);
                for sc in 0..sc_count {
                    let snap = ds.archetype.data_cell(CellCoord::new(r, c, sc)).map_or_else(CellSnap::empty, CellSnap::from_cell);
                    sc_vec.push(snap);
                }
                row_cols.push(sc_vec);
            }
            data_cells.push(row_cols);
        }

        Self { id: ds.id.clone(), title: ds.title.clone(), rows, cols, subcols, col_titles, row_titles, x_subcols, x_cells, data_cells }
    }

    pub fn data_at(&self, row: usize, col: usize, subcol: usize) -> Result<&CellSnap, String> {
        self.data_cells
            .get(row)
            .and_then(|r| r.get(col))
            .and_then(|c| c.get(subcol))
            .ok_or_else(|| format!("sheet `{}` missing data cell ({row},{col},{subcol})", self.id.as_str()))
    }

    pub fn x_at(&self, row: usize, subcol: usize) -> Result<&CellSnap, String> {
        self.x_cells.get(row).and_then(|r| r.get(subcol)).ok_or_else(|| format!("sheet `{}` missing X cell ({row},{subcol})", self.id.as_str()))
    }
}

/// Snapshot of every data table in the project plus session undo depth.
#[derive(Debug, Clone)]
pub struct ProjectTablesSnapshot {
    pub undo_depth: usize,
    pub tables: Vec<TableSnapshot>,
}

impl ProjectTablesSnapshot {
    #[must_use]
    pub fn capture(h: &EguiWfHarness) -> Self {
        let doc = h.app().document();
        let tables = doc.data_sheets.iter().map(TableSnapshot::capture).collect();
        Self { undo_depth: h.app().session().undo_depth(), tables }
    }

    pub fn table(&self, id: &SheetId) -> Result<&TableSnapshot, String> {
        self.tables.iter().find(|t| &t.id == id).ok_or_else(|| format!("snapshot missing data sheet `{}`", id.as_str()))
    }
}

/// Assert `before` and `after` for a single data sheet are byte-for-byte identical.
pub fn assert_table_unchanged(before: &TableSnapshot, after: &TableSnapshot, ctx: &str) -> TestRes {
    ensure(before.title == after.title, format!("{ctx}: sheet `{}` title changed from {:?} to {:?}", before.id.as_str(), before.title, after.title))?;
    for r in 0..before.rows.min(after.rows) {
        for sc in 0..before.x_subcols.min(after.x_subcols) {
            let b = before.x_at(r, sc)?;
            let a = after.x_at(r, sc)?;
            ensure(
                b.approx_eq(a),
                format!("{ctx}: sheet `{}` ({}) X cell ({r},{sc}) mutated unexpectedly: before={b}, after={a}", before.id.as_str(), before.title),
            )?;
        }
        for c in 0..before.cols.min(after.cols) {
            let sc_limit = before.subcols[c].min(after.subcols[c]);
            for sc in 0..sc_limit {
                let b = before.data_at(r, c, sc)?;
                let a = after.data_at(r, c, sc)?;
                ensure(
                    b.approx_eq(a),
                    format!(
                        "{ctx}: sheet `{}` ({}) cell ({r},{c},{sc}) mutated unexpectedly: before={b}, after={a}",
                        before.id.as_str(),
                        before.title
                    ),
                )?;
            }
        }
    }
    ensure(
        before.rows == after.rows && before.cols == after.cols && before.subcols == after.subcols && before.x_subcols == after.x_subcols,
        format!(
            "{ctx}: sheet `{}` dimensions changed from {}x{} (subcols {:?}, x={}) to {}x{} (subcols {:?}, x={})",
            before.id.as_str(),
            before.rows,
            before.cols,
            before.subcols,
            before.x_subcols,
            after.rows,
            after.cols,
            after.subcols,
            after.x_subcols
        ),
    )?;
    ensure(
        before.col_titles == after.col_titles,
        format!("{ctx}: sheet `{}` col_titles changed from {:?} to {:?}", before.id.as_str(), before.col_titles, after.col_titles),
    )?;
    ensure(
        before.row_titles == after.row_titles,
        format!("{ctx}: sheet `{}` row_titles changed from {:?} to {:?}", before.id.as_str(), before.row_titles, after.row_titles),
    )?;
    Ok(())
}

/// Assert EVERY data sheet in the project is unchanged (and optionally that `undo_depth` did not grow).
pub fn assert_all_tables_unchanged(before: &ProjectTablesSnapshot, after: &ProjectTablesSnapshot, check_undo: bool, ctx: &str) -> TestRes {
    ensure(
        before.tables.len() == after.tables.len(),
        format!("{ctx}: data sheet count changed from {} to {}", before.tables.len(), after.tables.len()),
    )?;
    for (b, a) in before.tables.iter().zip(after.tables.iter()) {
        assert_table_unchanged(b, a, ctx)?;
    }
    if check_undo {
        ensure(
            before.undo_depth == after.undo_depth,
            format!("{ctx}: spurious undo entry added while no table should mutate (undo_depth {} -> {})", before.undo_depth, after.undo_depth),
        )?;
    }
    Ok(())
}

/// Assert every data sheet EXCEPT `allowed_id` is 100% identical to `before`.
pub fn assert_other_tables_unchanged(before: &ProjectTablesSnapshot, after: &ProjectTablesSnapshot, allowed_id: &SheetId, ctx: &str) -> TestRes {
    ensure(
        before.tables.len() == after.tables.len(),
        format!("{ctx}: data sheet count changed from {} to {}", before.tables.len(), after.tables.len()),
    )?;
    for b in &before.tables {
        if &b.id == allowed_id {
            continue;
        }
        let a = after.table(&b.id)?;
        assert_table_unchanged(b, a, ctx)?;
    }
    Ok(())
}

/// Assert ONLY the exact `(row, col, subcol) -> expected` data cells changed on `after`,
/// while every other data cell, every X cell, titles, and dimensions stay identical to `before`.
pub fn assert_exact_data_changes(
    before: &TableSnapshot,
    after: &TableSnapshot,
    expected_changes: &[((usize, usize, usize), CellSnap)],
    ctx: &str,
) -> TestRes {
    ensure(
        before.rows == after.rows && before.cols == after.cols && before.subcols == after.subcols && before.x_subcols == after.x_subcols,
        format!("{ctx}: sheet `{}` dimensions changed from {}x{} to {}x{}", before.id.as_str(), before.rows, before.cols, after.rows, after.cols),
    )?;
    ensure(
        before.col_titles == after.col_titles && before.row_titles == after.row_titles,
        format!("{ctx}: sheet `{}` titles changed unexpectedly", before.id.as_str()),
    )?;
    let mut actual_diffs: Vec<String> = Vec::new();
    for r in 0..before.rows {
        for (c, &sc_count) in before.subcols.iter().enumerate() {
            for sc in 0..sc_count {
                let prev = before.data_at(r, c, sc)?;
                let act = after.data_at(r, c, sc)?;
                if !prev.approx_eq(act) {
                    actual_diffs.push(format!("({r},{c},{sc}):{prev}->{act}"));
                }
            }
        }
    }
    let expected_map: BTreeMap<(usize, usize, usize), &CellSnap> = expected_changes.iter().map(|(k, v)| (*k, v)).collect();
    for r in 0..before.rows {
        for sc in 0..before.x_subcols {
            let b = before.x_at(r, sc)?;
            let a = after.x_at(r, sc)?;
            ensure(
                b.approx_eq(a),
                format!("{ctx}: sheet `{}` X cell ({r},{sc}) changed unexpectedly during data op: before={b}, after={a}", before.id.as_str()),
            )?;
        }
        for (c, &sc_count) in before.subcols.iter().enumerate() {
            for sc in 0..sc_count {
                let actual = after.data_at(r, c, sc)?;
                if let Some(want) = expected_map.get(&(r, c, sc)) {
                    ensure(
                        actual.approx_eq(want),
                        format!(
                            "{ctx}: sheet `{}` selected cell ({r},{c},{sc}) mismatch: expected={want}, actual={actual} (before={}; all_diffs=[{}])",
                            before.id.as_str(),
                            before.data_at(r, c, sc)?,
                            actual_diffs.join(", ")
                        ),
                    )?;
                } else {
                    let prev = before.data_at(r, c, sc)?;
                    ensure(
                        actual.approx_eq(prev),
                        format!(
                            "{ctx}: sheet `{}` UNSELECTED cell ({r},{c},{sc}) mutated unexpectedly: before={prev}, after={actual} (all_diffs=[{}])",
                            before.id.as_str(),
                            actual_diffs.join(", ")
                        ),
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// Assert ONLY the exact `(row, subcol) -> expected` X cells changed on `after`,
/// while every other X cell, every data cell, titles, and dimensions stay identical to `before`.
pub fn assert_exact_x_changes(before: &TableSnapshot, after: &TableSnapshot, expected_changes: &[((usize, usize), CellSnap)], ctx: &str) -> TestRes {
    ensure(
        before.rows == after.rows && before.cols == after.cols && before.subcols == after.subcols && before.x_subcols == after.x_subcols,
        format!("{ctx}: sheet `{}` dimensions changed unexpectedly", before.id.as_str()),
    )?;
    let expected_map: BTreeMap<(usize, usize), &CellSnap> = expected_changes.iter().map(|(k, v)| (*k, v)).collect();
    for r in 0..before.rows {
        for sc in 0..before.x_subcols {
            let actual = after.x_at(r, sc)?;
            if let Some(want) = expected_map.get(&(r, sc)) {
                ensure(
                    actual.approx_eq(want),
                    format!(
                        "{ctx}: sheet `{}` selected X cell ({r},{sc}) mismatch: expected={want}, actual={actual} (before={})",
                        before.id.as_str(),
                        before.x_at(r, sc)?
                    ),
                )?;
            } else {
                let prev = before.x_at(r, sc)?;
                ensure(
                    actual.approx_eq(prev),
                    format!("{ctx}: sheet `{}` UNSELECTED X cell ({r},{sc}) mutated unexpectedly: before={prev}, after={actual}", before.id.as_str()),
                )?;
            }
        }
        for (c, &sc_count) in before.subcols.iter().enumerate() {
            for sc in 0..sc_count {
                let prev = before.data_at(r, c, sc)?;
                let actual = after.data_at(r, c, sc)?;
                ensure(
                    actual.approx_eq(prev),
                    format!(
                        "{ctx}: sheet `{}` data cell ({r},{c},{sc}) mutated during X-column op: before={prev}, after={actual}",
                        before.id.as_str()
                    ),
                )?;
            }
        }
    }
    Ok(())
}

/// Assert ONLY data cells within `allowed` (and zero X cells, zero other tables) changed between `before` and `after`.
pub fn assert_only_subset_data_cells_changed(before: &TableSnapshot, after: &TableSnapshot, allowed: &[(usize, usize, usize)], ctx: &str) -> TestRes {
    ensure(
        before.rows == after.rows && before.cols == after.cols && before.subcols == after.subcols && before.x_subcols == after.x_subcols,
        format!("{ctx}: sheet `{}` dimensions changed unexpectedly", before.id.as_str()),
    )?;
    for r in 0..before.rows {
        for sc in 0..before.x_subcols {
            let prev = before.x_at(r, sc)?;
            let actual = after.x_at(r, sc)?;
            ensure(
                actual.approx_eq(prev),
                format!("{ctx}: sheet `{}` X cell ({r},{sc}) mutated unexpectedly: before={prev}, after={actual}", before.id.as_str()),
            )?;
        }
        for (c, &sc_count) in before.subcols.iter().enumerate() {
            for sc in 0..sc_count {
                if allowed.contains(&(r, c, sc)) {
                    continue;
                }
                let prev = before.data_at(r, c, sc)?;
                let actual = after.data_at(r, c, sc)?;
                ensure(
                    actual.approx_eq(prev),
                    format!(
                        "{ctx}: sheet `{}` UNSELECTED cell ({r},{c},{sc}) mutated unexpectedly: before={prev}, after={actual}",
                        before.id.as_str()
                    ),
                )?;
            }
        }
    }
    Ok(())
}

/// Build a fresh strict `EguiWfHarness` wired to a caller-held [`StubPlatformClipboardAdapter`].
#[must_use]
pub fn new_harness_with_clipboard() -> (EguiWfHarness, Arc<StubPlatformClipboardAdapter>) {
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    let h = EguiWfHarness::new_with_clipboard(default_viewport(), Arc::clone(&clip));
    (h, clip)
}

/// Return rendered `(enabled, center)` for `wid` in the latest settled frame, or `None` if absent.
#[must_use]
pub fn widget_info(h: &EguiWfHarness, wid: &str) -> Option<(bool, Pos2)> {
    h.driver.frame_meta().entries.iter().find(|e| e.widget_id == wid && e.clipped_rect.is_positive()).map(|e| (e.enabled, e.clipped_rect.center()))
}

/// Return `enabled` for `wid`, failing if `wid` is missing from the settled frame.
pub fn widget_enabled(h: &EguiWfHarness, wid: &str) -> Result<bool, String> {
    widget_info(h, wid).map(|(enabled, _)| enabled).ok_or_else(|| format!("expected widget `{wid}` in settled frame"))
}

/// Return the rendered center of `wid`, failing if `wid` is absent or clipped empty.
pub fn widget_pos(h: &EguiWfHarness, wid: &str) -> Result<Pos2, String> {
    widget_info(h, wid).map(|(_, pos)| pos).ok_or_else(|| format!("missing rendered widget `{wid}`"))
}

/// Click a widget if it is present and enabled; return `Ok(true)` if clicked, `Ok(false)` if disabled.
pub fn click_if_enabled(h: &mut EguiWfHarness, wid: &str) -> Result<bool, String> {
    let (enabled, pos) = widget_info(h, wid).ok_or_else(|| format!("missing widget `{wid}`"))?;
    if !enabled {
        return Ok(false);
    }
    h.driver.click_at(pos)?;
    Ok(true)
}

/// Click grid cell `(row, col, subcol)` with a simulated pause so consecutive clicks on the same
/// cell are never coalesced by `egui` into an accidental double-click inline edit.
pub fn click_cell(h: &mut EguiWfHarness, row: usize, col: usize, subcol: usize) -> TestRes {
    h.driver.advance_time(0.6);
    h.click(&format!("grid.cell.{row}.{col}.{subcol}"))
}

/// Click grid cell `(row, col, subcol)` with `mods` (e.g. `Shift` or `Ctrl`).
pub fn click_cell_mods(h: &mut EguiWfHarness, row: usize, col: usize, subcol: usize, mods: KeyModifiers) -> TestRes {
    h.driver.advance_time(0.6);
    let pos = widget_pos(h, &format!("grid.cell.{row}.{col}.{subcol}"))?;
    h.driver.click_at_button(pos, PointerButton::Primary, mods)
}

/// Click X cell `(row, subcol)` with a simulated pause to avoid double-click coalescing.
pub fn click_x_cell(h: &mut EguiWfHarness, row: usize, subcol: usize) -> TestRes {
    h.driver.advance_time(0.6);
    h.click(&format!("grid.xcell.{row}.{subcol}"))
}

/// Drag pointer from rendered center of `from_wid` to rendered center of `to_wid`.
pub fn drag_between(h: &mut EguiWfHarness, from_wid: &str, to_wid: &str) -> TestRes {
    h.driver.advance_time(0.6);
    let from = widget_pos(h, from_wid)?;
    let to = widget_pos(h, to_wid)?;
    h.driver.drag(from, to)
}

/// Right-click the rendered center of `wid`.
pub fn right_click(h: &mut EguiWfHarness, wid: &str) -> TestRes {
    let pos = widget_pos(h, wid)?;
    h.driver.click_at_button(pos, PointerButton::Secondary, KeyModifiers::default())
}

/// Press a keyboard shortcut (`cmd` maps to `meta: true`, matching `EguiHumanPathDriver`).
pub fn press_key_mods(h: &mut EguiWfHarness, key: &str, cmd: bool, shift: bool) -> TestRes {
    h.driver.press_key(key, KeyModifiers { meta: cmd, shift, ..Default::default() })
}

/// Press `Escape` once to dismiss any open popup, menu, or inline edit.
pub fn press_escape(h: &mut EguiWfHarness) -> TestRes {
    h.driver.press_egui_key(Key::Escape, Modifiers::NONE);
    Ok(())
}

/// Dismiss any open modal dialog via `modal.cancel`, `modal.close`, or `Escape`.
pub fn dismiss_any_modal(h: &mut EguiWfHarness) -> TestRes {
    for _ in 0..3 {
        if matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None) {
            return Ok(());
        }
        if let Some((true, pos)) = widget_info(h, "modal.cancel") {
            h.driver.click_at(pos)?;
        } else if let Some((true, pos)) = widget_info(h, "modal.close") {
            h.driver.click_at(pos)?;
        } else {
            press_escape(h)?;
        }
    }
    Ok(())
}

/// Open top menu `menu_wid`, hover any `submenus` in order, and click `item_wid`.
pub fn open_menu_click(h: &mut EguiWfHarness, menu_wid: &str, submenus: &[&str], item_wid: &str) -> TestRes {
    h.click(menu_wid)?;
    for sub in submenus {
        h.driver.hover_widget_id(sub)?;
    }
    let (enabled, pos) = widget_info(h, item_wid).ok_or_else(|| format!("menu item `{item_wid}` missing under `{menu_wid}` -> {submenus:?}"))?;
    ensure(enabled, format!("menu item `{item_wid}` under `{menu_wid}` -> {submenus:?} was disabled"))?;
    h.driver.click_at(pos)
}

/// Open top menu `menu_wid`, hover `submenus`, record whether `item_wid` is enabled, and close the menu.
/// If any enclosing submenu itself is rendered disabled, every child item is unreachable (`Ok(false)`).
pub fn menu_item_enabled(h: &mut EguiWfHarness, menu_wid: &str, submenus: &[&str], item_wid: &str) -> Result<bool, String> {
    h.click(menu_wid)?;
    for sub in submenus {
        let Some((sub_en, _)) = widget_info(h, sub) else {
            press_escape(h)?;
            return Err(format!("submenu `{sub}` missing under `{menu_wid}`"));
        };
        if !sub_en {
            press_escape(h)?;
            return Ok(false);
        }
        h.driver.hover_widget_id(sub)?;
    }
    let enabled =
        widget_info(h, item_wid).map(|(en, _)| en).ok_or_else(|| format!("menu item `{item_wid}` missing under `{menu_wid}` -> {submenus:?}"))?;
    press_escape(h)?;
    Ok(enabled)
}

/// Open top menu `menu_wid`, hover `submenus`, click `item_wid` if enabled (closing menu if disabled).
/// Returns `Ok(true)` if the item was enabled and clicked, `Ok(false)` if disabled (including a disabled submenu).
pub fn try_menu_click(h: &mut EguiWfHarness, menu_wid: &str, submenus: &[&str], item_wid: &str) -> Result<bool, String> {
    h.click(menu_wid)?;
    for sub in submenus {
        let Some((sub_en, _)) = widget_info(h, sub) else {
            press_escape(h)?;
            return Err(format!("submenu `{sub}` missing under `{menu_wid}`"));
        };
        if !sub_en {
            press_escape(h)?;
            return Ok(false);
        }
        h.driver.hover_widget_id(sub)?;
    }
    let Some((enabled, pos)) = widget_info(h, item_wid) else {
        press_escape(h)?;
        return Err(format!("menu item `{item_wid}` missing under `{menu_wid}` -> {submenus:?}"));
    };
    if !enabled {
        press_escape(h)?;
        return Ok(false);
    }
    h.driver.click_at(pos)?;
    Ok(true)
}

/// Open toolbar dropdown `trigger_wid` and click `item_wid` (fails if either is disabled/missing).
pub fn click_toolbar_dropdown(h: &mut EguiWfHarness, trigger_wid: &str, item_wid: &str) -> TestRes {
    let (trig_en, trig_pos) = widget_info(h, trigger_wid).ok_or_else(|| format!("missing toolbar dropdown trigger `{trigger_wid}`"))?;
    ensure(trig_en, format!("toolbar dropdown trigger `{trigger_wid}` was disabled"))?;
    h.driver.click_at(trig_pos)?;
    let (item_en, item_pos) = widget_info(h, item_wid).ok_or_else(|| format!("missing dropdown item `{item_wid}` under `{trigger_wid}`"))?;
    ensure(item_en, format!("dropdown item `{item_wid}` under `{trigger_wid}` was disabled"))?;
    h.driver.click_at(item_pos)
}

/// Open toolbar dropdown `trigger_wid` (if enabled), check whether `item_wid` is enabled, and close popup.
/// Returns `Ok(None)` when `trigger_wid` itself is disabled, or `Ok(Some(item_enabled))` when openable.
pub fn toolbar_dropdown_item_enabled(h: &mut EguiWfHarness, trigger_wid: &str, item_wid: &str) -> Result<Option<bool>, String> {
    let (trig_en, trig_pos) = widget_info(h, trigger_wid).ok_or_else(|| format!("missing toolbar dropdown trigger `{trigger_wid}`"))?;
    if !trig_en {
        return Ok(None);
    }
    h.driver.click_at(trig_pos)?;
    let item_en = widget_info(h, item_wid).map(|(en, _)| en).ok_or_else(|| format!("missing dropdown item `{item_wid}` under `{trigger_wid}`"))?;
    press_escape(h)?;
    Ok(Some(item_en))
}

/// Open Command Palette via `View > Command Palette`, filter to Commands scope, type `query`,
/// locate the rendered row matching `command_id` (if any), and click it if enabled.
/// Returns `Ok(Some(true))` if found & enabled (and clicked), `Ok(Some(false))` if found & disabled,
/// or `Ok(None)` if not listed in the results. Always closes the palette if not invoked.
pub fn try_palette_command(h: &mut EguiWfHarness, query: &str, command_id: &str) -> Result<Option<bool>, String> {
    open_menu_click(h, "menu.view", &[], "menu.ui.palette.open")?;
    ensure(widget_info(h, "palette.query").is_some(), "Command Palette did not open `palette.query`")?;
    if let Some((true, scope_pos)) = widget_info(h, "palette.scope.commands") {
        h.driver.click_at(scope_pos)?;
    }
    h.replace_textbox("palette.query", query)?;
    let matched = h
        .driver
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("palette.item.") && e.command_id.as_deref() == Some(command_id))
        .map(|e| (e.enabled, e.clipped_rect.center()));
    match matched {
        Some((true, pos)) => {
            h.driver.click_at(pos)?;
            Ok(Some(true))
        }
        Some((false, _)) => {
            press_escape(h)?;
            Ok(Some(false))
        }
        None => {
            press_escape(h)?;
            Ok(None)
        }
    }
}

/// Seed a 4x3 Column table with unique deterministic values `101..403` via Welcome Hub + paste.
pub fn seed_column_table(h: &mut EguiWfHarness, clip: &StubPlatformClipboardAdapter, title: &str, base: i32) -> Result<SheetId, String> {
    let sid = h.create_table_via_welcome("welcome.arch.column", title, &[])?;
    let mut lines = Vec::new();
    for r in 0..4 {
        let b = base + (r + 1) * 100;
        lines.push(format!("{}\t{}\t{}", b + 1, b + 2, b + 3));
    }
    clip.seed_text(lines.join("\n"));
    click_cell(h, 0, 0, 0)?;
    press_key_mods(h, "V", true, false)?;
    Ok(sid)
}

/// Seed an XY table with 4 rows of X `[1, 2, 3, 4]` and 2 Y columns (`201..502`) via Welcome Hub.
pub fn seed_xy_table(h: &mut EguiWfHarness, clip: &StubPlatformClipboardAdapter, title: &str, base: i32) -> Result<SheetId, String> {
    let sid = h.create_table_via_welcome("welcome.arch.xy", title, &["welcome.stepper.cols.inc"])?;
    for r in 0..4 {
        h.enter_x_cell(r, 0, &format!("{}", (r + 1) * 10))?;
    }
    let mut lines = Vec::new();
    for r in 0..4 {
        let b = base + (r + 1) * 100;
        lines.push(format!("{}\t{}", b + 1, b + 2));
    }
    clip.seed_text(lines.join("\n"));
    click_cell(h, 0, 0, 0)?;
    press_key_mods(h, "V", true, false)?;
    Ok(sid)
}

/// Seed a Grouped table with 2 columns × 2 raw replicate subcolumns (4 flat cols) and 4 rows.
pub fn seed_grouped_table(h: &mut EguiWfHarness, clip: &StubPlatformClipboardAdapter, title: &str, base: i32) -> Result<SheetId, String> {
    let sid = h.create_table_via_welcome("welcome.arch.grouped", title, &[])?;
    let ds = h.app().document().data_sheet(&sid).ok_or_else(|| format!("missing Grouped sheet `{}`", sid.as_str()))?;
    let cols = ds.archetype.column_count();
    let mut sc0 = 0usize;
    while sc0 < 8 && ds.archetype.data_cell(CellCoord::new(0, 0, sc0)).is_some() {
        sc0 += 1;
    }
    ensure(cols >= 2 && sc0 >= 2, format!("expected Grouped table with >=2 cols and >=2 subcols, got {cols} cols x {sc0} subcols"))?;
    let mut lines = Vec::new();
    for r in 0..4 {
        let mut row_vals = Vec::new();
        for c in 0..2 {
            for sc in 0..sc0 {
                row_vals.push(format!("{}", base + (r + 1) * 100 + c * 10 + (sc as i32) + 1));
            }
        }
        lines.push(row_vals.join("\t"));
    }
    clip.seed_text(lines.join("\n"));
    click_cell(h, 0, 0, 0)?;
    press_key_mods(h, "V", true, false)?;
    Ok(sid)
}

/// Seed a Multiple Variables table with 3 columns (categorical col 0 + 2 continuous cols) and 4 rows.
pub fn seed_mv_table(h: &mut EguiWfHarness, clip: &StubPlatformClipboardAdapter, title: &str, base: i32) -> Result<SheetId, String> {
    let sid = h.create_table_via_welcome("welcome.arch.multiple_variables", title, &[])?;
    h.set_mv_role(0, "categorical")?;
    h.set_mv_role(1, "continuous")?;
    h.set_mv_role(2, "continuous")?;
    let labels = ["Alpha", "Beta", "Gamma", "Delta"];
    let mut lines = Vec::new();
    for (r, lbl) in labels.iter().enumerate() {
        let b = base + (r as i32 + 1) * 100;
        lines.push(format!("{lbl}\t{}\t{}", b + 1, b + 2));
    }
    clip.seed_text(lines.join("\n"));
    click_cell(h, 0, 0, 0)?;
    press_key_mods(h, "V", true, false)?;
    Ok(sid)
}

/// Create an Info sheet via `Insert > New Info Sheet` and return its [`SheetId`].
pub fn create_info_sheet(h: &mut EguiWfHarness) -> Result<SheetId, String> {
    let before = h.app().document().info_sheets.len();
    open_menu_click(h, "menu.insert", &[], "menu.ui.info.create")?;
    ensure(h.app().document().info_sheets.len() > before, "Insert > New Info Sheet did not create an InfoSheet")?;
    h.app().document().info_sheets.last().map(|s| s.id.clone()).ok_or_else(|| String::from("missing created InfoSheet"))
}

/// Create a Page Layout sheet via `Insert > New Layout` and return its [`SheetId`].
pub fn create_layout_sheet(h: &mut EguiWfHarness) -> Result<SheetId, String> {
    let before = h.app().document().layout_sheets.len();
    open_menu_click(h, "menu.insert", &[], "menu.layout.create")?;
    ensure(h.app().document().layout_sheets.len() > before, "Insert > New Layout did not create a LayoutSheet")?;
    h.app().document().layout_sheets.last().map(|s| s.id.clone()).ok_or_else(|| String::from("missing created LayoutSheet"))
}

/// Return the first auto-created [`GraphSheet`] id in `doc`.
pub fn first_graph_sheet(doc: &ProjectDocument) -> Result<SheetId, String> {
    doc.graph_sheets.first().map(|g| g.id.clone()).ok_or_else(|| String::from("expected at least one GraphSheet in document"))
}

/// Helper to read a `DataSheet` snapshot from `h` by `id`.
pub fn snap_table(h: &EguiWfHarness, id: &SheetId) -> Result<TableSnapshot, String> {
    let ds = h.app().document().data_sheet(id).ok_or_else(|| format!("missing DataSheet `{}`", id.as_str()))?;
    Ok(TableSnapshot::capture(ds))
}

/// Format a concise `Vec<((r, c, sc), CellSnap)>` for a 2x2 numeric block starting at `(r0, c0)` on single-subcol tables.
#[must_use]
pub fn block_2x2(r0: usize, c0: usize, vals: [[f64; 2]; 2]) -> Vec<((usize, usize, usize), CellSnap)> {
    vec![
        ((r0, c0, 0), CellSnap::num(vals[0][0])),
        ((r0, c0 + 1, 0), CellSnap::num(vals[0][1])),
        ((r0 + 1, c0, 0), CellSnap::num(vals[1][0])),
        ((r0 + 1, c0 + 1, 0), CellSnap::num(vals[1][1])),
    ]
}
