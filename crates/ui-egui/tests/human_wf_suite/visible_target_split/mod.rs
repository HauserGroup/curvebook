//! Shared human-path helpers and document-diff oracle for split-view, focus-transition,
//! and pending-inline-edit `visible-target` guards (`human_wf_suite`).
//!
//! Strictly drives `UiApp` via real pointer, drag, keyboard, clipboard, toolbar, menu bar,
//! command palette, and context-menu events through [`EguiWfHarness`] with zero bypasses.
//! Kept API- and widget-ID-compatible with `2b4a344b1`, `8d4a55a43`, and `HEAD`.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use curvebook_doc::{Cell, CellCoord, CellValue, DataSheet, ProjectDocument, SheetId};
use curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot;
use curvebook_ui_egui::interaction::{KeyModifiers, PointerButton, ViewportMetrics};
use curvebook_ui_egui::os_integration::{PlatformClipboardAdapter, StubPlatformClipboardAdapter};
use egui::{Key, Modifiers, Pos2, Rect};

use crate::human_wf_common::{EguiWfHarness, TestRes, ensure};

mod split_core;
mod split_extended;
mod split_round2;

/// Split-view pane selector used by pane-scoped pointer and focus helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pane {
    Primary,
    Secondary,
}

impl Pane {
    pub(super) const fn slot(self) -> SplitPaneSlot {
        match self {
            Self::Primary => SplitPaneSlot::Primary,
            Self::Secondary => SplitPaneSlot::Secondary,
        }
    }

    pub(super) const fn container_wid(self) -> &'static str {
        match self {
            Self::Primary => "center.pane.primary",
            Self::Secondary => "center.pane.secondary",
        }
    }

    pub(super) const fn selector_wid(self) -> &'static str {
        match self {
            Self::Primary => "split.primary_selector",
            Self::Secondary => "split.secondary_selector",
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Primary => "Primary",
            Self::Secondary => "Secondary",
        }
    }
}

/// Complete cell/title/shape snapshot of a single [`DataSheet`] for exact byte-level diffing.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TableSnap {
    pub(super) title: String,
    pub(super) rows: usize,
    pub(super) cols: usize,
    pub(super) col_titles: Vec<Option<String>>,
    pub(super) row_titles: Vec<String>,
    pub(super) data_cells: BTreeMap<(usize, usize, usize), (CellValue, bool)>,
    pub(super) x_cells: BTreeMap<(usize, usize), (CellValue, bool)>,
}

fn cell_pair(cell: Option<&Cell>) -> (CellValue, bool) {
    match cell {
        Some(c) => (c.value.clone(), c.excluded),
        None => (CellValue::Empty, false),
    }
}

fn row_title_string(ds: &DataSheet, row: usize) -> String {
    match &ds.archetype {
        curvebook_doc::TableArchetype::Column(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        curvebook_doc::TableArchetype::Xy(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        curvebook_doc::TableArchetype::Grouped(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        curvebook_doc::TableArchetype::Contingency(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        curvebook_doc::TableArchetype::Survival(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        curvebook_doc::TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row).cloned().unwrap_or_default(),
        curvebook_doc::TableArchetype::MultipleVariables(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
        curvebook_doc::TableArchetype::Nested(t) => t.row_titles.get(row).cloned().unwrap_or_default(),
    }
}

fn subcol_count_for_col(arch: &curvebook_doc::TableArchetype, col: usize) -> usize {
    match arch {
        curvebook_doc::TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_roles().len().max(1),
        curvebook_doc::TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_roles().len().max(1),
        curvebook_doc::TableArchetype::Nested(t) => t.groups.get(col).map_or(1, curvebook_doc::NestedGroupColumn::biological_unit_count).max(1),
        curvebook_doc::TableArchetype::Column(_)
        | curvebook_doc::TableArchetype::Contingency(_)
        | curvebook_doc::TableArchetype::Survival(_)
        | curvebook_doc::TableArchetype::PartsOfWhole(_)
        | curvebook_doc::TableArchetype::MultipleVariables(_) => 1,
    }
}

impl TableSnap {
    pub(super) fn capture(ds: &DataSheet) -> Self {
        let rows = ds.archetype.row_count();
        let cols = ds.archetype.column_count();
        let col_titles = (0..cols).map(|c| ds.archetype.column_title(c).map(str::to_owned)).collect();
        let row_titles = (0..rows).map(|r| row_title_string(ds, r)).collect();
        let mut data_cells = BTreeMap::new();
        for r in 0..rows {
            for c in 0..cols {
                let subcols = subcol_count_for_col(&ds.archetype, c);
                for s in 0..subcols {
                    let pair = cell_pair(ds.cell(CellCoord::new(r, c, s)));
                    if pair != (CellValue::Empty, false) {
                        data_cells.insert((r, c, s), pair);
                    }
                }
            }
        }
        let mut x_cells = BTreeMap::new();
        let x_subs = match &ds.archetype {
            curvebook_doc::TableArchetype::Xy(xy) => xy.x_cells.first().map_or(1, Vec::len).max(1),
            curvebook_doc::TableArchetype::Survival(_) => 1,
            _ => 0,
        };
        for r in 0..rows {
            for s in 0..x_subs {
                let pair = cell_pair(ds.x_or_time_cell(r, s));
                if pair != (CellValue::Empty, false) {
                    x_cells.insert((r, s), pair);
                }
            }
        }
        Self { title: ds.title.clone(), rows, cols, col_titles, row_titles, data_cells, x_cells }
    }
}

/// Snapshot of every [`DataSheet`] in the document.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DocSnap {
    pub(super) tables: BTreeMap<SheetId, TableSnap>,
}

impl DocSnap {
    pub(super) fn capture(doc: &ProjectDocument) -> Self {
        let tables = doc.data_sheets.iter().map(|ds| (ds.id.clone(), TableSnap::capture(ds))).collect();
        Self { tables }
    }

    pub(super) fn table(&self, id: &SheetId) -> Result<&TableSnap, String> {
        self.tables.get(id).ok_or_else(|| format!("missing table `{}` in snapshot", id.as_str()))
    }
}

/// Describe every cell, title, or dimension difference between `before` and `after` for one sheet.
pub(super) fn diff_table(id: &SheetId, before: &TableSnap, after: &TableSnap) -> Vec<String> {
    let mut diffs = Vec::new();
    let tag = format!("{}({})", before.title, id.as_str());
    if before.rows != after.rows || before.cols != after.cols {
        diffs.push(format!("{tag} shape {}x{} -> {}x{}", before.rows, before.cols, after.rows, after.cols));
    }
    if before.col_titles != after.col_titles {
        diffs.push(format!("{tag} col_titles {:?} -> {:?}", before.col_titles, after.col_titles));
    }
    if before.row_titles != after.row_titles {
        diffs.push(format!("{tag} row_titles {:?} -> {:?}", before.row_titles, after.row_titles));
    }
    let all_data: BTreeSet<_> = before.data_cells.keys().chain(after.data_cells.keys()).copied().collect();
    for coord in all_data {
        let b = before.data_cells.get(&coord);
        let a = after.data_cells.get(&coord);
        if b != a {
            diffs.push(format!("{tag} cell({},{},{}) {b:?} -> {a:?}", coord.0, coord.1, coord.2));
        }
    }
    let all_x: BTreeSet<_> = before.x_cells.keys().chain(after.x_cells.keys()).copied().collect();
    for coord in all_x {
        let b = before.x_cells.get(&coord);
        let a = after.x_cells.get(&coord);
        if b != a {
            diffs.push(format!("{tag} xcell({},{}) {b:?} -> {a:?}", coord.0, coord.1));
        }
    }
    diffs
}

/// Assert zero data sheets changed compared to `before`.
pub(super) fn assert_no_data_changed(doc: &ProjectDocument, before: &DocSnap, ctx: &str) -> TestRes {
    let after = DocSnap::capture(doc);
    let mut diffs = Vec::new();
    let all_ids: BTreeSet<_> = before.tables.keys().chain(after.tables.keys()).cloned().collect();
    for id in all_ids {
        match (before.tables.get(&id), after.tables.get(&id)) {
            (Some(b), Some(a)) => diffs.extend(diff_table(&id, b, a)),
            (Some(b), None) => diffs.push(format!("table {}({}) deleted", b.title, id.as_str())),
            (None, Some(a)) => diffs.push(format!("table {}({}) added", a.title, id.as_str())),
            (None, None) => {}
        }
    }
    if diffs.is_empty() { Ok(()) } else { Err(format!("{ctx}: unexpected data mutation(s):\n  {}", diffs.join("\n  "))) }
}

/// Assert every table EXCEPT `allowed_sheet` is 100% identical to `before`.
pub(super) fn assert_other_tables_unchanged(doc: &ProjectDocument, before: &DocSnap, allowed_sheet: &SheetId, ctx: &str) -> TestRes {
    let after = DocSnap::capture(doc);
    let mut diffs = Vec::new();
    for (id, b) in &before.tables {
        if id == allowed_sheet {
            continue;
        }
        match after.tables.get(id) {
            Some(a) => diffs.extend(diff_table(id, b, a)),
            None => diffs.push(format!("non-target table {}({}) deleted", b.title, id.as_str())),
        }
    }
    if diffs.is_empty() { Ok(()) } else { Err(format!("{ctx}: non-target table(s) mutated:\n  {}", diffs.join("\n  "))) }
}

/// Assert ONLY `allowed_coords` within `target_sheet` changed (and all other tables are untouched).
pub(super) fn assert_only_cells_changed(
    doc: &ProjectDocument,
    before: &DocSnap,
    target_sheet: &SheetId,
    allowed_coords: &[(usize, usize, usize)],
    ctx: &str,
) -> TestRes {
    assert_other_tables_unchanged(doc, before, target_sheet, ctx)?;
    let after = DocSnap::capture(doc);
    let b = before.table(target_sheet)?;
    let a = after.table(target_sheet)?;
    let allowed: BTreeSet<_> = allowed_coords.iter().copied().collect();
    let mut diffs = Vec::new();
    let tag = format!("{}({})", b.title, target_sheet.as_str());
    if b.col_titles != a.col_titles {
        diffs.push(format!("{tag} col_titles {:?} -> {:?}", b.col_titles, a.col_titles));
    }
    if b.row_titles != a.row_titles {
        diffs.push(format!("{tag} row_titles {:?} -> {:?}", b.row_titles, a.row_titles));
    }
    let all_data: BTreeSet<_> = b.data_cells.keys().chain(a.data_cells.keys()).copied().collect();
    for coord in all_data {
        if allowed.contains(&coord) {
            continue;
        }
        if b.data_cells.get(&coord) != a.data_cells.get(&coord) {
            diffs.push(format!(
                "{tag} unselected cell({},{},{}) {:?} -> {:?}",
                coord.0,
                coord.1,
                coord.2,
                b.data_cells.get(&coord),
                a.data_cells.get(&coord)
            ));
        }
    }
    let all_x: BTreeSet<_> = b.x_cells.keys().chain(a.x_cells.keys()).copied().collect();
    for coord in all_x {
        if b.x_cells.get(&coord) != a.x_cells.get(&coord) {
            diffs.push(format!("{tag} xcell({},{}) {:?} -> {:?}", coord.0, coord.1, b.x_cells.get(&coord), a.x_cells.get(&coord)));
        }
    }
    if diffs.is_empty() { Ok(()) } else { Err(format!("{ctx}: mutated cell(s) outside allowed set {allowed_coords:?}:\n  {}", diffs.join("\n  "))) }
}

/// Wide desktop viewport giving both split panes and all top-bar buttons/menus full room.
pub(super) fn split_viewport() -> ViewportMetrics {
    ViewportMetrics::new(1520.0, 900.0, 1.0)
}

/// Create a fresh strict harness wired to a caller-held clipboard stub.
pub(super) fn new_split_harness() -> (EguiWfHarness, Arc<StubPlatformClipboardAdapter>) {
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    let h = EguiWfHarness::new_with_clipboard(split_viewport(), clip.clone());
    (h, clip)
}

/// Compact metadata for a rendered widget entry (avoids coupling to internal struct re-export paths).
#[derive(Debug, Clone, Copy)]
pub(super) struct WidgetHit {
    pub(super) clipped_rect: Rect,
    pub(super) enabled: bool,
}

/// Locate the first rendered entry matching `wid` without using `find_by_widget_id(`.
pub(super) fn entry_by_wid(h: &EguiWfHarness, wid: &str) -> Option<WidgetHit> {
    h.driver.frame_meta().entries.iter().find(|e| e.widget_id == wid).map(|e| WidgetHit { clipped_rect: e.clipped_rect, enabled: e.enabled })
}

/// Return all rendered entries matching `wid` with positive clipped rectangles.
pub(super) fn entries_by_wid(h: &EguiWfHarness, wid: &str) -> Vec<WidgetHit> {
    h.driver
        .frame_meta()
        .entries
        .iter()
        .filter(|e| e.widget_id == wid && e.clipped_rect.is_positive())
        .map(|e| WidgetHit { clipped_rect: e.clipped_rect, enabled: e.enabled })
        .collect()
}

/// Read the current plain text stored in the stub clipboard adapter.
pub(super) fn read_clip_text(clip: &StubPlatformClipboardAdapter) -> String {
    clip.read_text().ok().and_then(|s| s.text).unwrap_or_default()
}

/// Return the rendered bounding rect of `pane` in split view.
pub(super) fn pane_rect(h: &EguiWfHarness, pane: Pane) -> Result<Rect, String> {
    entry_by_wid(h, pane.container_wid())
        .filter(|e| e.clipped_rect.is_positive())
        .map(|e| e.clipped_rect)
        .ok_or_else(|| format!("missing split pane container `{}`", pane.container_wid()))
}

/// Locate the center of widget `wid` specifically inside `pane` (disambiguating duplicate
/// `grid.cell.*` widget IDs when two data tables are shown side-by-side in split view).
pub(super) fn pane_widget_center(h: &EguiWfHarness, pane: Pane, wid: &str) -> Result<Pos2, String> {
    let p_rect = pane_rect(h, pane)?;
    let hits = entries_by_wid(h, wid);
    hits.iter()
        .find(|e| p_rect.contains(e.clipped_rect.center()))
        .map(|e| e.clipped_rect.center())
        .ok_or_else(|| format!("widget `{wid}` not found inside {} pane rect {p_rect:?} (candidates={})", pane.label(), hits.len()))
}

/// Click data cell `(row, col, subcol)` inside `pane` with real pointer events.
pub(super) fn click_pane_cell(h: &mut EguiWfHarness, pane: Pane, row: usize, col: usize, subcol: usize) -> TestRes {
    let wid = format!("grid.cell.{row}.{col}.{subcol}");
    let pos = pane_widget_center(h, pane, &wid)?;
    h.driver.click_at(pos)
}

/// Click data cell `(row, col, subcol)` inside `pane` with explicit modifier keys.
pub(super) fn click_pane_cell_mods(h: &mut EguiWfHarness, pane: Pane, row: usize, col: usize, subcol: usize, mods: KeyModifiers) -> TestRes {
    let wid = format!("grid.cell.{row}.{col}.{subcol}");
    let pos = pane_widget_center(h, pane, &wid)?;
    h.driver.click_at_button(pos, PointerButton::Primary, mods)
}

/// Double-click widget `wid` inside `pane` (e.g. `grid.cell.0.0.0`, `grid.xcell.0.0`, `grid.col_title.0`).
pub(super) fn dbl_click_pane_widget(h: &mut EguiWfHarness, pane: Pane, wid: &str) -> TestRes {
    let pos = pane_widget_center(h, pane, wid)?;
    h.driver.click_at(pos)?;
    h.driver.click_at(pos)
}

/// Right-click widget `wid` inside `pane` to open its context menu.
pub(super) fn right_click_pane_widget(h: &mut EguiWfHarness, pane: Pane, wid: &str) -> TestRes {
    let pos = pane_widget_center(h, pane, wid)?;
    h.driver.click_at_button(pos, PointerButton::Secondary, KeyModifiers::default())
}

/// Drag from cell `from` to cell `to` inside `pane` (supports reverse drags!).
pub(super) fn drag_pane_cells(h: &mut EguiWfHarness, pane: Pane, from: (usize, usize, usize), to: (usize, usize, usize)) -> TestRes {
    let p0 = pane_widget_center(h, pane, &format!("grid.cell.{}.{}.{}", from.0, from.1, from.2))?;
    let p1 = pane_widget_center(h, pane, &format!("grid.cell.{}.{}.{}", to.0, to.1, to.2))?;
    h.driver.drag(p0, p1)
}

/// Click inside the body of a non-grid split pane (Results, Graph, Info, or Page Layout) to focus it.
pub(super) fn click_pane_body_center(h: &mut EguiWfHarness, pane: Pane) -> TestRes {
    let r = pane_rect(h, pane)?;
    // Offset well below the ~32 pt split pane header so `sync_split_pane_click_focus` hits the pane body.
    let pos = Pos2::new(r.center().x, (r.top() + 80.0).min(r.center().y.max(r.top() + 48.0)));
    h.driver.click_at(pos)
}

/// Open an inline editor on `wid` inside `pane`, select all, and type `draft` WITHOUT pressing Enter.
pub(super) fn start_pending_edit_in_pane(h: &mut EguiWfHarness, pane: Pane, wid: &str, draft: &str) -> TestRes {
    if wid.starts_with("grid.col_title.") || wid.starts_with("grid.row_title.") || wid.starts_with("grid.x_title.") {
        // Multi-archetype headers open on single click; column grid headers open on single or double click.
        let pos = pane_widget_center(h, pane, wid)?;
        h.driver.click_at(pos)?;
        let is_open = match pane {
            Pane::Primary => h.app().egui_views.column_grid.inline_edit.is_some(),
            Pane::Secondary => h.app().egui_views.center_stage.secondary_column_grid.inline_edit.is_some(),
        };
        if !is_open {
            h.driver.click_at(pos)?;
        }
    } else {
        dbl_click_pane_widget(h, pane, wid)?;
    }
    let is_open = match pane {
        Pane::Primary => h.app().egui_views.column_grid.inline_edit.is_some(),
        Pane::Secondary => h.app().egui_views.center_stage.secondary_column_grid.inline_edit.is_some(),
    };
    ensure(is_open, format!("opening inline editor for `{wid}` in {} pane left inline_edit == None", pane.label()))?;
    h.driver.press_egui_key(Key::A, Modifiers::COMMAND);
    h.driver.type_text(draft)?;
    Ok(())
}

/// Press `F6` (or `Shift+F6` when `shift == true`) via real key event.
pub(super) fn press_f6(h: &mut EguiWfHarness, shift: bool) {
    let mods = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
    h.driver.press_egui_key(Key::F6, mods);
}

/// Press a command-modified shortcut key (`Cmd`/`Ctrl` + `key`).
pub(super) fn press_cmd_key(h: &mut EguiWfHarness, key: Key) {
    h.driver.press_egui_key(key, Modifiers::COMMAND);
}

/// Press `Delete` or `Backspace`.
pub(super) fn press_key_plain(h: &mut EguiWfHarness, key: Key) {
    h.driver.press_egui_key(key, Modifiers::NONE);
}

/// Open top menu `menu_wid`, hover each submenu in `submenus`, and click `item_wid` if enabled.
/// Returns `Ok(true)` when clicked, `Ok(false)` when the item was disabled (dismisses popup via Escape).
pub(super) fn click_menu_item_if_enabled(h: &mut EguiWfHarness, menu_wid: &str, submenus: &[&str], item_wid: &str) -> Result<bool, String> {
    h.click(menu_wid)?;
    for sub in submenus {
        let sub_entry = entry_by_wid(h, sub).ok_or_else(|| format!("missing submenu `{sub}` under `{menu_wid}`"))?;
        if !sub_entry.enabled {
            press_key_plain(h, Key::Escape);
            return Ok(false);
        }
        h.driver.hover_widget_id(sub)?;
    }
    let entry = entry_by_wid(h, item_wid).ok_or_else(|| format!("missing menu item `{item_wid}` under `{menu_wid}`"))?;
    if !entry.enabled {
        press_key_plain(h, Key::Escape);
        return Ok(false);
    }
    h.click(item_wid)?;
    Ok(true)
}

/// Open top menu `menu_wid`, hover `submenus`, and require `item_wid` to be enabled and click it.
pub(super) fn click_menu_item(h: &mut EguiWfHarness, menu_wid: &str, submenus: &[&str], item_wid: &str) -> TestRes {
    let clicked = click_menu_item_if_enabled(h, menu_wid, submenus, item_wid)?;
    ensure(clicked, format!("expected menu item `{item_wid}` under `{menu_wid}` to be enabled"))
}

/// Open Command Palette via `toolbar.command_palette`, switch to Commands scope, type `query`,
/// and click the item whose `command_id` equals `expected_cmd_id` (or `palette.item.0` if
/// `expected_cmd_id` is `None`) when enabled. Closes the palette if disabled or absent.
pub(super) fn try_run_command_palette_cmd(h: &mut EguiWfHarness, query: &str, expected_cmd_id: Option<&str>) -> Result<bool, String> {
    h.click("toolbar.command_palette")?;
    if entry_by_wid(h, "palette.scope.commands").is_some_and(|e| e.enabled) {
        h.click("palette.scope.commands")?;
    }
    h.replace_textbox("palette.query", query)?;
    let target_wid: Option<(String, bool)> = match expected_cmd_id {
        Some(cid) => h
            .driver
            .frame_meta()
            .entries
            .iter()
            .find(|e| e.widget_id.starts_with("palette.item.") && e.command_id.as_deref() == Some(cid))
            .map(|e| (e.widget_id.clone(), e.enabled)),
        None => entry_by_wid(h, "palette.item.0").map(|e| (String::from("palette.item.0"), e.enabled)),
    };
    let clicked = match target_wid {
        Some((wid, true)) => {
            h.click(&wid)?;
            true
        }
        _ => {
            press_key_plain(h, Key::Escape);
            false
        }
    };
    Ok(clicked)
}

/// Open Command Palette via `toolbar.command_palette`, type `query`, and click `palette.item.0` if enabled.
pub(super) fn try_run_command_palette(h: &mut EguiWfHarness, query: &str) -> Result<bool, String> {
    try_run_command_palette_cmd(h, query, None)
}

/// Enable Split Comparison (2-Up) via `toolbar.split` -> `toolbar.split.preset.two_up`.
pub(super) fn enable_split_two_up(h: &mut EguiWfHarness) -> TestRes {
    if !h.app().split.enabled {
        h.click("toolbar.split")?;
        h.click("toolbar.split.preset.two_up")?;
    }
    ensure(h.app().split.enabled, "toolbar.split -> two_up did not enable split view")
}

/// Choose `target_id` inside `pane`'s header dropdown (`split.primary_selector` / `split.secondary_selector`)
/// using AccessKit button bounds so ANY combination works (including same-table `Table A | Table A`).
pub(super) fn assign_split_pane_sheet(h: &mut EguiWfHarness, pane: Pane, target_id: &SheetId) -> TestRes {
    let (badge, title) = {
        let doc = h.app().document();
        if let Some(ds) = doc.data_sheet(target_id) {
            ("Data", ds.title.clone())
        } else if let Some(rs) = doc.result_sheet(target_id) {
            ("Result", rs.title().to_owned())
        } else if let Some(gs) = doc.graph_sheet(target_id) {
            ("Graph", gs.title.clone())
        } else if let Some(is) = doc.info_sheet(target_id) {
            ("Info", is.title.clone())
        } else if let Some(ls) = doc.layout_sheet(target_id) {
            ("Layout", ls.title.clone())
        } else {
            return Err(format!("sheet `{}` not found in document", target_id.as_str()));
        }
    };
    let expected_prefix = format!("[{badge}] {title}");
    h.click(pane.selector_wid())?;
    let tree = h.driver.accesskit_tree().ok_or_else(|| String::from("missing AccessKit tree after opening split selector dropdown"))?;
    let target_pos = tree
        .nodes
        .iter()
        .find_map(|(_, node)| {
            let label = node.label()?;
            if label == expected_prefix || label.starts_with(&format!("{expected_prefix} ")) || label.contains(&format!("✓ {expected_prefix}")) {
                let b = node.bounds()?;
                Some(Pos2::new(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32))
            } else {
                None
            }
        })
        .ok_or_else(|| {
            let labels: Vec<&str> = tree.nodes.iter().filter_map(|(_, n)| n.label()).filter(|l| l.starts_with('[')).collect();
            format!("split dropdown option `{expected_prefix}` not found in AccessKit (saw {labels:?})")
        })?;
    h.driver.click_at(target_pos)?;
    let (prim, sec) = h.app().split.resolve_pane_sheets(h.app().document());
    let actual = match pane {
        Pane::Primary => prim.as_ref(),
        Pane::Secondary => sec.as_ref(),
    };
    ensure(
        actual == Some(target_id),
        format!("assigning `{}` to {} pane failed (resolved primary={prim:?}, secondary={sec:?})", target_id.as_str(), pane.label()),
    )
}

/// Configure split view to display `(primary_id | secondary_id)` and focus `focus_pane`.
pub(super) fn configure_split_pair(h: &mut EguiWfHarness, primary_id: &SheetId, secondary_id: &SheetId, focus_pane: Pane) -> TestRes {
    enable_split_two_up(h)?;
    let (cur_p, _cur_s) = h.app().split.resolve_pane_sheets(h.app().document());
    if cur_p.as_ref() != Some(primary_id) {
        assign_split_pane_sheet(h, Pane::Primary, primary_id)?;
    }
    let (_, cur_s2) = h.app().split.resolve_pane_sheets(h.app().document());
    if cur_s2.as_ref() != Some(secondary_id) {
        assign_split_pane_sheet(h, Pane::Secondary, secondary_id)?;
    }
    // Focus requested pane via real pointer click or F6.
    if h.app().egui_views.center_stage.focused_split_pane != focus_pane.slot()
        || h.app().document().active_sheet_id.as_ref()
            != Some(match focus_pane {
                Pane::Primary => primary_id,
                Pane::Secondary => secondary_id,
            })
    {
        let target_id = match focus_pane {
            Pane::Primary => primary_id,
            Pane::Secondary => secondary_id,
        };
        if h.app().document().data_sheet(target_id).is_some() {
            click_pane_cell(h, focus_pane, 0, 0, 0)?;
        } else {
            click_pane_body_center(h, focus_pane)?;
        }
    }
    Ok(())
}

/// Two seeded XY tables (`Table A` and `Table B`) with distinct sentinel cell values.
pub(super) struct TwoTables {
    pub(super) table_a: SheetId,
    pub(super) table_b: SheetId,
    pub(super) graph_a: SheetId,
}

/// Build two populated 4x3 XY tables via real Welcome Hub + TSV clipboard paste (fast: ~0.2s).
pub(super) fn setup_two_xy_tables(h: &mut EguiWfHarness, clip: &StubPlatformClipboardAdapter) -> Result<TwoTables, String> {
    let table_a = h.create_table_via_welcome("welcome.arch.xy", "Table A", &["welcome.stepper.cols.inc"])?;
    let graph_a = h
        .app()
        .document()
        .graph_sheets
        .iter()
        .find(|g| g.spec.primary_source_sheet_id == table_a)
        .map(|g| g.id.clone())
        .ok_or_else(|| String::from("missing auto-created GraphSheet for Table A"))?;
    // Seed X and Y cells in Table A with unmistakable 1xx sentinels via real clipboard paste.
    clip.seed_text("1\t100\t101\t102\n2\t110\t111\t112\n3\t120\t121\t122\n4\t130\t131\t132");
    h.click("grid.xcell.0.0")?;
    press_cmd_key(h, Key::V);
    ensure(
        h.app().document().data_sheet(&table_a).and_then(|d| d.cell(CellCoord::new(0, 0, 0))).and_then(Cell::active_number) == Some(100.0),
        "failed to seed Table A cell(0,0,0)=100 via real paste",
    )?;

    let table_b = h.create_table_via_welcome("welcome.arch.xy", "Table B", &["welcome.stepper.cols.inc"])?;
    clip.seed_text("10\t200\t201\t202\n20\t210\t211\t212\n30\t220\t221\t222\n40\t230\t231\t232");
    h.click("grid.xcell.0.0")?;
    press_cmd_key(h, Key::V);
    ensure(
        h.app().document().data_sheet(&table_b).and_then(|d| d.cell(CellCoord::new(0, 0, 0))).and_then(Cell::active_number) == Some(200.0),
        "failed to seed Table B cell(0,0,0)=200 via real paste",
    )?;

    h.select_sheet(&table_a)?;
    Ok(TwoTables { table_a, table_b, graph_a })
}

/// Full multi-section workspace (`Table A`, `Table B`, `Result`, `Graph`, `Info`, `Layout`).
pub(super) struct FullSplitWorkspace {
    pub(super) table_a: SheetId,
    pub(super) table_b: SheetId,
    pub(super) result_a: SheetId,
    pub(super) graph_a: SheetId,
    pub(super) info_sheet: SheetId,
    pub(super) layout_sheet: SheetId,
}

/// Build all 6 sheet kinds via real GUI interactions (Welcome Hub, Analyze, Navigator `+`).
pub(super) fn setup_full_split_workspace(h: &mut EguiWfHarness, clip: &StubPlatformClipboardAdapter) -> Result<FullSplitWorkspace, String> {
    let two = setup_two_xy_tables(h, clip)?;
    h.select_sheet(&two.table_a)?;
    let result_a = h.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;

    // Create InfoSheet via Navigator `+` (`nav.new.info`).
    h.select_nav_kind_filter("nav.chip.all")?;
    let info_before = h.app().document().info_sheets.len();
    h.click("nav.new.info")?;
    ensure(h.app().document().info_sheets.len() > info_before, "nav.new.info did not create an InfoSheet")?;
    let info_sheet = h.app().document().info_sheets.last().map(|s| s.id.clone()).ok_or("missing created InfoSheet")?;

    // Create LayoutSheet via Navigator `+` (`nav.new.layouts`).
    let layout_before = h.app().document().layout_sheets.len();
    h.click("nav.new.layouts")?;
    ensure(h.app().document().layout_sheets.len() > layout_before, "nav.new.layouts did not create a LayoutSheet")?;
    let layout_sheet = h.app().document().layout_sheets.last().map(|s| s.id.clone()).ok_or("missing created LayoutSheet")?;

    h.select_sheet(&two.table_a)?;
    Ok(FullSplitWorkspace { table_a: two.table_a, table_b: two.table_b, result_a, graph_a: two.graph_a, info_sheet, layout_sheet })
}

/// Read the active numeric value of data cell `(row, col, subcol)` in `sheet_id`.
pub(super) fn data_num(doc: &ProjectDocument, sheet_id: &SheetId, row: usize, col: usize, subcol: usize) -> Option<f64> {
    doc.data_sheet(sheet_id)?.cell(CellCoord::new(row, col, subcol))?.active_number()
}

/// Read whether data cell `(row, col, subcol)` in `sheet_id` is excluded.
pub(super) fn data_excluded(doc: &ProjectDocument, sheet_id: &SheetId, row: usize, col: usize, subcol: usize) -> bool {
    doc.data_sheet(sheet_id).and_then(|d| d.cell(CellCoord::new(row, col, subcol))).is_some_and(|c| c.excluded)
}

/// Read the active numeric value of X cell `(row, subcol)` in `sheet_id`.
pub(super) fn x_num(doc: &ProjectDocument, sheet_id: &SheetId, row: usize, subcol: usize) -> Option<f64> {
    doc.data_sheet(sheet_id)?.x_or_time_cell(row, subcol)?.active_number()
}

/// Assert that focused split pane slot and `doc.active_sheet_id` agree on which sheet is focused.
pub(super) fn assert_split_focus_coherent(h: &EguiWfHarness, ctx: &str) -> TestRes {
    if !h.app().split.enabled {
        return Ok(());
    }
    let doc = h.app().document();
    let (prim, sec) = h.app().split.resolve_pane_sheets(doc);
    let slot = h.app().egui_views.center_stage.focused_split_pane;
    let pane_sheet = match slot {
        SplitPaneSlot::Primary => prim.as_ref(),
        SplitPaneSlot::Secondary => sec.as_ref(),
    };
    ensure(
        doc.active_sheet_id.as_ref() == pane_sheet,
        format!(
            "{ctx}: split focus desync! focused_split_pane={slot:?} shows {:?}, but doc.active_sheet_id={:?} (primary={prim:?}, secondary={sec:?})",
            pane_sheet.map(SheetId::as_str),
            doc.active_sheet_id.as_ref().map(SheetId::as_str),
        ),
    )
}
