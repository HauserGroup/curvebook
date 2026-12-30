//! Desktop-host, native-menu, intent-dispatch, and host-routing `visible-target` guard suite.
//!
//! Enforces the core invariant across OS menu actions, host clipboard routing, keyboard
//! shortcuts, Command Palette, split view, modal dialogs, full-stage overlays, and background
//! compute workers:
//!
//! "A command acts only on the table and cells the user can see are selected. With split view,
//! a second table or a results sheet open, paste, exclude, clear and a pending cell edit change
//! only the table and cells shown as selected."
#![forbid(unsafe_code)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use curvebook::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime, DesktopWindowId, StubNativeFileDialogAdapter};
use curvebook::gui_window::CurveBookNativeApp;
use curvebook_doc::{CellCoord, CellValue, DataSheet, SheetId};
use curvebook_engine::Session;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{PlatformClipboardAdapter, StubPlatformClipboardAdapter};
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2};
use serde_json::json;

use crate::common::{NativeHarness, TempDirGuard, click_events, cmd_modifiers};

type TestRes = Result<(), Box<dyn std::error::Error>>;

fn run(session: &mut Session, cmd: &str, params: serde_json::Value) -> Result<(), String> {
    session.execute(cmd, params).map(|_| ()).map_err(|e| format!("{cmd}: {e}"))
}

/// Build a multi-sheet session with two distinct tables `A` and `B`, plus Graph `G`,
/// ResultSheet `R`, InfoSheet `I`, and LayoutSheet `L`.
fn multi_sheet_session(kind: &str) -> Result<Session, String> {
    let mut s = Session::new();
    for (id, base) in [("A", 100.0_f64), ("B", 200.0_f64)] {
        run(&mut s, "sheet.createData", json!({ "sheet_id": id, "title": id, "kind": kind, "cols": 3, "rows": 5, "auto_graph": false }))?;
        for r in 0..5 {
            if kind == "xy" {
                let x_val = if id == "A" { (r + 1) as f64 } else { (r + 11) as f64 };
                run(&mut s, "table.setXCells", json!({ "sheet_id": id, "row": r, "subcol": 0, "value": x_val }))?;
            }
            for c in 0..3 {
                // Intentionally unsorted col 0 values on A (`130, 110, 140, 100, 120`) so sort/reverse visibly mutates A.
                let val = if c == 0 {
                    let offsets = [30.0, 10.0, 40.0, 0.0, 20.0];
                    base + offsets.get(r).copied().unwrap_or(0.0)
                } else {
                    base + (r as f64) * 10.0 + (c as f64)
                };
                run(&mut s, "table.setCell", json!({ "sheet_id": id, "row": r, "col": c, "subcol": 0, "value": val }))?;
            }
        }
        // Unsorted row titles so `ui.table.sortByRowTitles` produces a visible mutation if unguarded.
        run(&mut s, "table.setRowTitles", json!({ "sheet_id": id, "titles": ["Zeta", "Alpha", "Beta", "Delta", "Gamma"] }))?;
    }
    run(&mut s, "graph.create", json!({ "sheet_id": "G", "data_sheet_id": "A", "title": "Graph A" }))?;
    run(&mut s, "analysis.run", json!({ "sheet_id": "R", "source_sheet_id": "A", "kind": "descriptive_stats" }))?;
    run(&mut s, "info.create", json!({ "sheet_id": "I", "title": "Notes", "linked_data_sheet_id": "A" }))?;
    run(&mut s, "layout.create", json!({ "sheet_id": "L", "title": "Layout 1" }))?;
    run(&mut s, "sheet.select", json!({ "sheet_id": "A" }))?;
    Ok(s)
}

const TABLE_MUTATING_MENU_CMDS: &[&str] = &[
    "edit.paste",
    "table.pasteTranspose",
    "edit.cut",
    "table.excludeCells",
    "table.clearCells",
    "ui.table.clear",
    "ui.table.deleteRows",
    "ui.table.reverseRows",
    "ui.table.sortRowsAsc",
    "table.sortRows",
];

fn harness_with_a00_selected(kind: &str) -> Result<(NativeHarness, DesktopWindowId, Arc<StubPlatformClipboardAdapter>, String), String> {
    let (mut h, w, clip) = host_harness(multi_sheet_session(kind)?, false)?;
    click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
    let a_before = snapshot_table(&h, w, "A")?;
    Ok((h, w, clip, a_before))
}

fn host_harness(session: Session, async_bg: bool) -> Result<(NativeHarness, DesktopWindowId, Arc<StubPlatformClipboardAdapter>), String> {
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    let clip_dyn: Arc<dyn PlatformClipboardAdapter> = clip.clone();
    let vp = ViewportMetrics::new(1500.0, 900.0, 1.0);
    let cfg = DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        clipboard_adapter: Some(Arc::clone(&clip_dyn)),
        initial_viewport: vp,
        ..DesktopHostConfig::default()
    };
    let mut rt = DesktopHostRuntime::new(cfg);
    rt.set_file_dialog_adapter(Arc::new(StubNativeFileDialogAdapter::new()));
    let w = rt.open_window_with_session(session, vp, false).map_err(|e| e.to_string())?;
    {
        let win = rt.window_mut(w).map_err(|e| e.to_string())?;
        win.app_mut().set_clipboard_adapter(Arc::clone(&clip_dyn));
        win.app_mut().nav.welcome.open = false;
        win.app_mut().egui_views.launcher_open = false;
    }
    let mut native = CurveBookNativeApp::new(rt, w, None);
    if async_bg {
        native = native.with_async_background_tasks(true).with_busy_card_delay_ms(0);
    }
    let mut h = NativeHarness::with_screen(native, egui::vec2(1500.0, 900.0));
    h.settle(4);
    Ok((h, w, clip))
}

fn sheet(h: &NativeHarness, w: DesktopWindowId, id: &str) -> Result<DataSheet, String> {
    h.ui_app(w)?.document().data_sheet(&SheetId::new(id)).cloned().ok_or_else(|| format!("missing data sheet `{id}`"))
}

fn cell_num(ds: &DataSheet, r: usize, c: usize) -> Option<f64> {
    ds.cell(CellCoord::new(r, c, 0)).and_then(|cell| match cell.value {
        CellValue::Number(v) => Some(v),
        _ => None,
    })
}

fn cell_excluded(ds: &DataSheet, r: usize, c: usize) -> bool {
    ds.cell(CellCoord::new(r, c, 0)).is_some_and(|cell| cell.excluded)
}

fn x_num(ds: &DataSheet, r: usize) -> Option<f64> {
    ds.x_or_time_cell(r, 0).and_then(|cell| match cell.value {
        CellValue::Number(v) => Some(v),
        _ => None,
    })
}

fn x_excluded(ds: &DataSheet, r: usize) -> bool {
    ds.x_or_time_cell(r, 0).is_some_and(|cell| cell.excluded)
}

fn snapshot_table(h: &NativeHarness, w: DesktopWindowId, id: &str) -> Result<String, String> {
    let ds = sheet(h, w, id)?;
    serde_json::to_string(&ds).map_err(|e| e.to_string())
}

/// Locate a widget rect in Primary (leftmost) or Secondary (rightmost) split pane.
/// Primary and secondary split panes share grid widget IDs (`grid.cell.*`, `grid.xcell.*`), so
/// sorting matching entries by `center().x` picks the exact pane reliably across commits.
fn widget_rect_in_pane(h: &NativeHarness, widget_id: &str, secondary: bool) -> Result<egui::Rect, String> {
    let mut rects: Vec<egui::Rect> = h.app.inspect_meta().entries.iter().filter(|e| e.widget_id == widget_id).map(|e| e.clipped_rect).collect();
    if rects.is_empty() {
        return Err(format!("missing widget `{widget_id}`"));
    }
    rects.sort_by(|a, b| a.center().x.total_cmp(&b.center().x));
    let chosen = if secondary { rects.last().copied() } else { rects.first().copied() };
    chosen.ok_or_else(|| format!("missing widget `{widget_id}`"))
}

fn click_pos_with_mods(h: &mut NativeHarness, pos: Pos2, modifiers: Modifiers) {
    let mut events = Vec::with_capacity(4);
    if !modifiers.is_none() {
        events.push(Event::ModifiersChanged(modifiers));
    }
    events.push(Event::PointerMoved(pos));
    events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers });
    events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers });
    let _ = h.step_events(events);
    if !modifiers.is_none() {
        let _ = h.step_events(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }
    h.settle(3);
}

fn describe_open_modal_targeting_hidden_table(app: &curvebook_ui_egui::UiApp, active_sheet: &str) -> Option<String> {
    let active_tag = format!("SheetId(\"{active_sheet}\")");
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::None) {
        let desc = format!("canvas_dialog={:?}", app.canvas_dialogs.active_dialog);
        if !desc.contains(&active_tag) {
            return Some(desc);
        }
    }
    if let Some(ref sa) = app.egui_views.app_modals.shell_action {
        let desc = format!("shell_action={sa:?}");
        // Only flag modals bound to a sheet other than the active visible sheet (e.g., hidden Table A).
        if !desc.contains(&active_tag) {
            return Some(desc);
        }
    }
    if app.grid.import.open
        && let Some(ref target) = app.grid.import.target_sheet_id
        && target.as_str() != active_sheet
    {
        return Some(format!("import_wizard(target={target:?})"));
    }
    None
}

fn close_any_modal(app: &mut curvebook_ui_egui::UiApp) {
    app.canvas_dialogs.close_dialog();
    app.egui_views.app_modals.shell_action = None;
    app.egui_views.app_modals.preferences_open = false;
    app.grid.import.open = false;
}

fn click_widget_in_pane(h: &mut NativeHarness, widget_id: &str, modifiers: Modifiers, secondary: bool) -> Result<(), String> {
    let rect = widget_rect_in_pane(h, widget_id, secondary)?;
    click_pos_with_mods(h, rect.center(), modifiers);
    Ok(())
}

fn right_click_widget_and_pick(h: &mut NativeHarness, cell_widget: &str, menu_widget: &str, secondary: bool) -> Result<(), String> {
    let pos = widget_rect_in_pane(h, cell_widget, secondary)?.center();
    let _ = h.step_events(vec![
        Event::PointerMoved(pos),
        Event::PointerButton { pos, button: PointerButton::Secondary, pressed: true, modifiers: Modifiers::NONE },
        Event::PointerButton { pos, button: PointerButton::Secondary, pressed: false, modifiers: Modifiers::NONE },
    ]);
    h.settle(3);
    let _ = h.click_widget(menu_widget)?;
    h.settle(2);
    Ok(())
}

fn open_inline_edit_and_type(h: &mut NativeHarness, w: DesktopWindowId, widget_id: &str, secondary: bool, text: &str) -> Result<(), String> {
    let rect = widget_rect_in_pane(h, widget_id, secondary)?;
    h.double_click_pos(rect.center());
    h.settle(2);
    let open = if secondary {
        h.ui_app(w)?.egui_views.center_stage.secondary_column_grid.inline_edit.is_some()
    } else {
        h.ui_app(w)?.egui_views.column_grid.inline_edit.is_some()
    };
    if !open {
        return Err(format!("`{widget_id}` (secondary={secondary}) did not open an inline editor"));
    }
    let _ = h.step_events(vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: cmd_modifiers() }]);
    let _ = h.step_events(vec![Event::Text(text.to_owned())]);
    h.settle(1);
    Ok(())
}

fn trigger_menu(h: &mut NativeHarness, command_id: &str) {
    let ctx = h.ctx.clone();
    h.app.trigger_menu_action(&ctx, command_id);
    h.settle(2);
}

fn select_sheet(h: &mut NativeHarness, w: DesktopWindowId, id: &str) -> Result<(), String> {
    h.ui_app_mut(w)?.execute_command("sheet.select", json!({ "sheet_id": id })).map_err(|e| e.to_string())?;
    h.settle(3);
    Ok(())
}

fn enable_split(h: &mut NativeHarness, w: DesktopWindowId, primary: &str, secondary: &str, active: &str) -> Result<(), String> {
    {
        let app = h.ui_app_mut(w)?;
        app.split.enabled = true;
        app.split.primary_sheet_id = Some(SheetId::new(primary));
        app.split.secondary_sheet_id = Some(SheetId::new(secondary));
        app.execute_command("sheet.select", json!({ "sheet_id": active })).map_err(|e| e.to_string())?;
    }
    h.settle(4);
    Ok(())
}

// ===========================================================================
// 1. Reverse & non-contiguous selections (CB-1819, CB-1877, X-column paths)
// ===========================================================================

#[test]
fn reverse_and_forward_range_paste_anchors_at_top_left_across_host_paths() -> TestRes {
    #[derive(Clone, Copy, Debug)]
    enum PastePath {
        ShortcutCmdV,
        NativeMenuPaste,
        NativeMenuPasteTranspose,
        DesktopHostClipboardPaste,
        DesktopHostMenuActionPaste,
    }

    let paths = [
        PastePath::ShortcutCmdV,
        PastePath::NativeMenuPaste,
        PastePath::NativeMenuPasteTranspose,
        PastePath::DesktopHostClipboardPaste,
        PastePath::DesktopHostMenuActionPaste,
    ];
    let mut failures = Vec::new();

    for reverse in [false, true] {
        for path in paths {
            let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
            let before = sheet(&h, w, "A")?;
            let clip_text = "777\t888\n999\t111";
            clip.seed_text(clip_text);

            // Forward: anchor (0,0) -> Shift+click (2,1). Reverse: anchor (2,1) -> Shift+click (0,0).
            let (first, second) = if reverse { ("grid.cell.2.1.0", "grid.cell.0.0.0") } else { ("grid.cell.0.0.0", "grid.cell.2.1.0") };
            click_widget_in_pane(&mut h, first, Modifiers::NONE, false)?;
            click_widget_in_pane(&mut h, second, Modifiers::SHIFT, false)?;

            match path {
                PastePath::ShortcutCmdV => {
                    let _ = h.key_down(Key::V, cmd_modifiers());
                }
                PastePath::NativeMenuPaste => trigger_menu(&mut h, "edit.paste"),
                PastePath::NativeMenuPasteTranspose => trigger_menu(&mut h, "table.pasteTranspose"),
                PastePath::DesktopHostClipboardPaste => {
                    let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None })?;
                    h.settle(2);
                }
                PastePath::DesktopHostMenuActionPaste => {
                    let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: w, command_id: String::from("edit.paste") })?;
                    h.settle(2);
                }
            }

            let after = sheet(&h, w, "A")?;
            let (want_01, want_10) = match path {
                PastePath::NativeMenuPasteTranspose => (999.0, 888.0),
                _ => (888.0, 999.0),
            };
            let got = (cell_num(&after, 0, 0), cell_num(&after, 0, 1), cell_num(&after, 1, 0), cell_num(&after, 1, 1));
            let want = (Some(777.0), Some(want_01), Some(want_10), Some(111.0));
            if got != want {
                failures.push(format!("reverse={reverse} {path:?}: top-left 2x2 got {got:?}, want {want:?}"));
            }
            // Cells outside the top-left 2x2 paste footprint (including far end (2,1) and col 2) must stay untouched.
            for (r, c) in [(2, 0), (2, 1), (2, 2), (0, 2), (1, 2)] {
                if cell_num(&after, r, c) != cell_num(&before, r, c) {
                    failures.push(format!(
                        "reverse={reverse} {path:?}: outside cell ({r},{c}) mutated from {:?} to {:?}",
                        cell_num(&before, r, c),
                        cell_num(&after, r, c)
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "range paste anchor violations:\n{}", failures.join("\n"));
    Ok(())
}

#[test]
fn desktop_paste_context_menu_and_table_switch_never_use_stale_selection() -> TestRes {
    // Trigger (a) of CB-1877: select (3,1) on Table A, switch to Table B (no selection on B),
    // paste via native menu / host event -> must NOT write to Table B's (3,1) or mutate Table A.
    for via_event in [false, true] {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        click_widget_in_pane(&mut h, "grid.cell.3.1.0", Modifiers::NONE, false)?;
        let a_before = snapshot_table(&h, w, "A")?;
        let b_before = sheet(&h, w, "B")?;
        select_sheet(&mut h, w, "B")?;
        clip.seed_text("555");
        if via_event {
            let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None })?;
            h.settle(2);
        } else {
            trigger_menu(&mut h, "edit.paste");
        }
        let b_after = sheet(&h, w, "B")?;
        assert_eq!(snapshot_table(&h, w, "A")?, a_before, "Table A must stay untouched (via_event={via_event})");
        assert_eq!(
            cell_num(&b_after, 0, 0),
            cell_num(&b_before, 0, 0),
            "F14a: switching to unselected Table B must not paste into (0,0) (via_event={via_event})"
        );
        assert_eq!(
            cell_num(&b_after, 3, 1),
            cell_num(&b_before, 3, 1),
            "CB-1877: switching to Table B must not paste at Table A's stale (3,1) coordinate (via_event={via_event})"
        );
        assert_eq!(h.app.status_banner(), Some("Select a cell before pasting."), "F14a: expected status banner (via_event={via_event})");
    }

    // Trigger (b) of CB-1877: right-click context menu Paste on (2,1) while (0,0) is selected.
    {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        let before = sheet(&h, w, "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        clip.seed_text("612");
        right_click_widget_and_pick(&mut h, "grid.cell.2.1.0", "grid.ctx.paste", false)?;
        let after = sheet(&h, w, "A")?;
        assert_eq!(cell_num(&after, 2, 1), Some(612.0), "CB-1877: context menu paste must write to right-clicked cell (2,1)");
        assert_eq!(cell_num(&after, 0, 0), cell_num(&before, 0, 0), "CB-1877: context menu paste must not overwrite old active cell (0,0)");
    }

    // Trigger (c) of CB-1877: XY table with X cell (1,0) active -> desktop paste writes X(1,0), not Y(0,0).
    for via_event in [false, true] {
        let (mut h, w, clip) = host_harness(multi_sheet_session("xy")?, false)?;
        let before = sheet(&h, w, "A")?;
        click_widget_in_pane(&mut h, "grid.xcell.1.0", Modifiers::NONE, false)?;
        clip.seed_text("99.5");
        if via_event {
            let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None })?;
            h.settle(2);
        } else {
            trigger_menu(&mut h, "edit.paste");
        }
        let after = sheet(&h, w, "A")?;
        assert_eq!(x_num(&after, 1), Some(99.5), "CB-1877: active X cell (1,0) must receive desktop paste (via_event={via_event})");
        assert_eq!(
            cell_num(&after, 0, 0),
            cell_num(&before, 0, 0),
            "CB-1877: Y cell (0,0) must stay untouched when X cell (1,0) is active (via_event={via_event})"
        );
    }
    Ok(())
}

#[test]
fn non_contiguous_multi_selection_only_mutates_selected_cells_via_native_menu() -> TestRes {
    let selected = [(0, 0), (2, 1)];
    let interior_unselected = [(0, 1), (1, 0), (1, 1), (2, 0)];

    // 1. Exclude selection via native menu must exclude ONLY the 2 Cmd-clicked cells.
    {
        let (mut h, w, _) = host_harness(multi_sheet_session("column")?, false)?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.cell.2.1.0", cmd_modifiers(), false)?;
        trigger_menu(&mut h, "table.excludeCells");
        let after = sheet(&h, w, "A")?;
        for (r, c) in selected {
            assert!(cell_excluded(&after, r, c), "selected cell ({r},{c}) must be excluded");
        }
        for (r, c) in interior_unselected {
            assert!(!cell_excluded(&after, r, c), "unselected interior cell ({r},{c}) must NOT be excluded");
        }
    }

    // 2. Clear (`table.clearCells`, `ui.table.clear`) and Cut (`edit.cut`) via native menu.
    for cmd in ["table.clearCells", "ui.table.clear", "edit.cut"] {
        let (mut h, w, _) = host_harness(multi_sheet_session("column")?, false)?;
        let before = sheet(&h, w, "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.cell.2.1.0", cmd_modifiers(), false)?;
        trigger_menu(&mut h, cmd);
        let after = sheet(&h, w, "A")?;
        for (r, c) in selected {
            assert!(cell_num(&after, r, c).is_none(), "`{cmd}` must clear selected cell ({r},{c})");
        }
        for (r, c) in interior_unselected {
            assert_eq!(cell_num(&after, r, c), cell_num(&before, r, c), "`{cmd}` must NOT clear unselected cell ({r},{c})");
        }
    }

    // 3. F12: Paste into a discontiguous multi-range selection via native menu or desktop host MUST be
    //    refused so unselected gap cells (e.g. (1,0)) are never silently overwritten.
    for paste_text in ["888\n999", "777"] {
        for cmd in ["edit.paste", "table.pasteTranspose"] {
            let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
            let before = snapshot_table(&h, w, "A")?;
            click_widget_in_pane(&mut h, "grid.cell.2.1.0", Modifiers::NONE, false)?;
            click_widget_in_pane(&mut h, "grid.cell.0.0.0", cmd_modifiers(), false)?;
            clip.seed_text(paste_text);
            trigger_menu(&mut h, cmd);
            assert_eq!(
                snapshot_table(&h, w, "A")?,
                before,
                "F12: `{cmd}` with `{paste_text:?}` into discontiguous selection must be refused without mutating any cell"
            );
        }
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        let before = snapshot_table(&h, w, "A")?;
        click_widget_in_pane(&mut h, "grid.cell.2.1.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", cmd_modifiers(), false)?;
        clip.seed_text(paste_text);
        let res = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None });
        assert!(res.is_err(), "F12: ClipboardPaste into discontiguous selection must return an error");
        assert_eq!(snapshot_table(&h, w, "A")?, before, "F12: ClipboardPaste into discontiguous selection must leave Table A untouched");
    }
    Ok(())
}

#[test]
fn x_column_multi_row_selection_native_menu_paste_cut_exclude_clear_delete() -> TestRes {
    let mut failures = Vec::new();

    // 0. Sanity baseline: Shift+click X rows 0..=2 genuinely selects all 3 X rows on screen (Delete clears all 3).
    {
        let (mut h, w, _) = host_harness(multi_sheet_session("xy")?, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.0.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.2.0", Modifiers::SHIFT, false)?;
        let _ = h.key_down(Key::Delete, Modifiers::NONE);
        let after = sheet(&h, w, "A")?;
        let xs = [x_num(&after, 0), x_num(&after, 1), x_num(&after, 2), x_num(&after, 3)];
        assert_eq!(xs, [None, None, None, Some(4.0)], "Shift+click X 0..=2 must visibly select all 3 X rows");
    }

    // 1. Forward X selection rows 0..=2 (anchor=0, active=2) + paste 2 rows -> must anchor at top row 0, NOT active row 2!
    {
        let (mut h, w, clip) = host_harness(multi_sheet_session("xy")?, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.0.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.2.0", Modifiers::SHIFT, false)?;
        clip.seed_text("91\n92");
        trigger_menu(&mut h, "edit.paste");
        let after = sheet(&h, w, "A")?;
        let xs = [x_num(&after, 0), x_num(&after, 1), x_num(&after, 2), x_num(&after, 3)];
        if xs != [Some(91.0), Some(92.0), Some(3.0), Some(4.0)] {
            failures.push(format!("X forward range 0..=2 native menu edit.paste wrote X={xs:?}, want [91, 92, 3, 4]"));
        }
    }

    // 2. X selection rows 0..=2 + native menu Exclude -> must exclude ALL 3 selected X rows 0, 1, 2.
    for reverse in [false, true] {
        let (mut h, w, _) = host_harness(multi_sheet_session("xy")?, false)?;
        let (a, b) = if reverse { ("grid.xcell.2.0", "grid.xcell.0.0") } else { ("grid.xcell.0.0", "grid.xcell.2.0") };
        click_widget_in_pane(&mut h, a, Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, b, Modifiers::SHIFT, false)?;
        trigger_menu(&mut h, "table.excludeCells");
        let after = sheet(&h, w, "A")?;
        let flags = [x_excluded(&after, 0), x_excluded(&after, 1), x_excluded(&after, 2), x_excluded(&after, 3)];
        if flags != [true, true, true, false] {
            failures.push(format!("X range (reverse={reverse}) native menu table.excludeCells flags={flags:?}, want [true, true, true, false]"));
        }
    }

    // 3. X selection rows 0..=2 + native menu Cut -> must copy & clear ALL 3 selected X rows 0, 1, 2.
    {
        let (mut h, w, _) = host_harness(multi_sheet_session("xy")?, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.0.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.2.0", Modifiers::SHIFT, false)?;
        trigger_menu(&mut h, "edit.cut");
        let after = sheet(&h, w, "A")?;
        let xs = [x_num(&after, 0), x_num(&after, 1), x_num(&after, 2), x_num(&after, 3)];
        if xs != [None, None, None, Some(4.0)] {
            failures.push(format!("X range 0..=2 native menu edit.cut left X={xs:?}, want [None, None, None, Some(4.0)]"));
        }
    }

    // 4. X selection rows 0..=2 + native menu Clear (`table.clearCells` and `ui.table.clear`) -> must clear all 3 selected X rows.
    for cmd in ["table.clearCells", "ui.table.clear"] {
        let (mut h, w, _) = host_harness(multi_sheet_session("xy")?, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.0.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.2.0", Modifiers::SHIFT, false)?;
        trigger_menu(&mut h, cmd);
        let after = sheet(&h, w, "A")?;
        let xs = [x_num(&after, 0), x_num(&after, 1), x_num(&after, 2), x_num(&after, 3)];
        if xs != [None, None, None, Some(4.0)] {
            failures.push(format!("X range 0..=2 native menu `{cmd}` left X={xs:?}, want [None, None, None, Some(4.0)]"));
        }
    }

    // 5. X selection rows 0..=2 + native menu Delete Rows -> must delete all 3 selected rows (leaving 2 rows).
    {
        let (mut h, w, _) = host_harness(multi_sheet_session("xy")?, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.0.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.xcell.2.0", Modifiers::SHIFT, false)?;
        trigger_menu(&mut h, "ui.table.deleteRows");
        let after = sheet(&h, w, "A")?;
        let rows = after.archetype.row_count();
        if rows != 2 || x_num(&after, 0) != Some(4.0) {
            failures.push(format!(
                "X range 0..=2 native menu ui.table.deleteRows left {rows} rows (first X={:?}), want 2 rows starting at X=4.0",
                x_num(&after, 0)
            ));
        }
    }

    assert!(failures.is_empty(), "X-column multi-row native-menu violations:\n{}", failures.join("\n"));
    Ok(())
}

// ===========================================================================
// 2. Hidden table, non-table active sheets, & full-stage overlays (CB-1963 / CB-2117)
// ===========================================================================

#[test]
fn paste_exclude_clear_on_non_table_sheets_never_mutate_hidden_table() -> TestRes {
    let mut failures = Vec::new();
    let cmds =
        ["edit.paste", "table.pasteTranspose", "edit.cut", "table.excludeCells", "table.clearCells", "ui.table.clear", "ui.grid.excludeWithReason"];

    for active_sheet in ["R", "G", "I", "L"] {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        // Create a stale selection on Table A, then switch to a non-table sheet.
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        let a_before = snapshot_table(&h, w, "A")?;
        let b_before = snapshot_table(&h, w, "B")?;
        select_sheet(&mut h, w, active_sheet)?;
        clip.seed_text("999\t888");

        // Direct host ClipboardPaste event (catches CB-1963 on 2b4a).
        let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None });
        h.settle(2);
        if snapshot_table(&h, w, "A")? != a_before || snapshot_table(&h, w, "B")? != b_before {
            failures.push(format!("active={active_sheet}: DesktopHostEvent::ClipboardPaste mutated a hidden table"));
        }

        // Native menu dispatch (`trigger_menu_action`) + raw `DesktopHostEvent::MenuAction` (catches CB-2117 on 8d4a).
        for cmd in cmds {
            clip.seed_text("999\t888");
            trigger_menu(&mut h, cmd);
            let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::MenuAction { window_id: w, command_id: cmd.to_owned() });
            h.settle(1);
            if snapshot_table(&h, w, "A")? != a_before || snapshot_table(&h, w, "B")? != b_before {
                failures.push(format!("active={active_sheet}: `{cmd}` mutated a hidden table"));
            }
            if matches!(h.ui_app(w)?.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }) {
                failures.push(format!("active={active_sheet}: `{cmd}` opened ExcludeWithReason targeting a hidden table"));
                h.ui_app_mut(w)?.canvas_dialogs.close_dialog();
            }
        }
    }
    assert!(failures.is_empty(), "hidden-table paste/exclude/clear violations:\n{}", failures.join("\n"));
    Ok(())
}

#[test]
fn host_routed_table_commands_on_non_table_sheets_never_target_hidden_table() -> TestRes {
    let mut failures = Vec::new();
    let table_cmds = [
        "table.sortRows",
        "ui.table.sortRowsAsc",
        "ui.table.sortRowsDesc",
        "ui.table.sortByRowTitles",
        "table.reverseRows",
        "ui.table.reverseRows",
        "table.deleteRows",
        "ui.table.deleteRows",
        "table.deleteColumns",
        "ui.table.deleteColumns",
        "table.duplicateColumn",
        "table.setDisplayDecimals",
        "table.insertRows",
        "table.insertColumn",
        "table.fillSeries",
        "ui.table.insertColumnOrRows.open",
        "ui.table.fillSeries.open",
        "ui.table.decimalFormat.open",
        "table.paste",
        "table.pasteLink",
    ];

    for active_sheet in ["R", "G", "I", "L"] {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        let a_before = snapshot_table(&h, w, "A")?;
        let b_before = snapshot_table(&h, w, "B")?;
        select_sheet(&mut h, w, active_sheet)?;
        clip.seed_text("555");

        for cmd in table_cmds {
            trigger_menu(&mut h, cmd);
            if snapshot_table(&h, w, "A")? != a_before || snapshot_table(&h, w, "B")? != b_before {
                failures.push(format!("active={active_sheet}: native menu `{cmd}` mutated hidden data table"));
                // Reset session state for clean reporting of subsequent commands.
                let (nh, nw, nclip) = host_harness(multi_sheet_session("column")?, false)?;
                h = nh;
                let _ = nw;
                let _ = nclip;
                click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
                select_sheet(&mut h, w, active_sheet)?;
            }
            if let Some(modal_desc) = describe_open_modal_targeting_hidden_table(h.ui_app(w)?, active_sheet) {
                failures.push(format!("active={active_sheet}: native menu `{cmd}` opened modal {modal_desc} targeting a hidden data table"));
                close_any_modal(h.ui_app_mut(w)?);
                h.settle(1);
            }
        }

        // Also check shell shortcut routing (`handle_shell_global_shortcuts` -> `resolve_shell_command_route`
        // -> `build_sort_rows_params`) for sort commands on a non-table sheet: `build_sort_rows_params`
        // injects hidden Table A's `sheet_id`, bypassing `sort_rows_disabled_reason`!
        for sort_cmd in ["ui.table.sortRowsAsc", "ui.table.sortRowsDesc", "ui.table.sortByRowTitles"] {
            let (mut ph, pw, _) = host_harness(multi_sheet_session("column")?, false)?;
            click_widget_in_pane(&mut ph, "grid.cell.0.0.0", Modifiers::NONE, false)?;
            let pa_before = snapshot_table(&ph, pw, "A")?;
            ph.ui_app_mut(pw)?.shortcuts.set_shortcut(sort_cmd, "Cmd+Alt+F9")?;
            select_sheet(&mut ph, pw, active_sheet)?;
            let mods = Modifiers { alt: true, ..cmd_modifiers() };
            let _ = ph.key_down(Key::F9, mods);
            if snapshot_table(&ph, pw, "A")? != pa_before {
                failures.push(format!("active={active_sheet}: shell-routed shortcut `{sort_cmd}` silently sorted hidden Table A"));
            }
        }
    }
    assert!(failures.is_empty(), "host-routed hidden-table command violations:\n{}", failures.join("\n"));
    Ok(())
}

#[test]
fn table_b_without_selection_never_uses_stale_table_a_selection_or_silent_default() -> TestRes {
    let mut failures = Vec::new();
    let cmds = [
        "table.excludeCells",
        "table.clearCells",
        "ui.table.clear",
        "edit.cut",
        "ui.table.deleteRows",
        "ui.table.deleteColumns",
        "table.duplicateColumn",
        "ui.grid.excludeWithReason",
    ];

    for cmd in cmds {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        // Select a cell on Table A, then switch to Table B with NO selection on Table B.
        click_widget_in_pane(&mut h, "grid.cell.2.1.0", Modifiers::NONE, false)?;
        let a_before = snapshot_table(&h, w, "A")?;
        let b_before = snapshot_table(&h, w, "B")?;
        select_sheet(&mut h, w, "B")?;
        if cmd == "edit.cut" {
            clip.seed_text("UNSELECTED_CUT_SENTINEL");
        }

        trigger_menu(&mut h, cmd);
        if cmd == "edit.cut" {
            let after_clip = clip.read_text().ok().and_then(|s| s.text);
            if after_clip.as_deref() != Some("UNSELECTED_CUT_SENTINEL") {
                failures.push(format!("F14b: `edit.cut` on unselected Table B clobbered clipboard with {after_clip:?}"));
            }
        }
        if snapshot_table(&h, w, "A")? != a_before {
            failures.push(format!("`{cmd}` with no selection on Table B mutated hidden Table A"));
        }
        if snapshot_table(&h, w, "B")? != b_before {
            failures.push(format!("`{cmd}` with no selection on Table B silently mutated Table B (defaulted to col 0 or stale coords)"));
        }
        if matches!(h.ui_app(w)?.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }) {
            failures.push(format!("`{cmd}` with no selection on Table B opened ExcludeWithReason modal with 0 selected cells"));
        }
    }
    assert!(failures.is_empty(), "unselected-table command violations:\n{}", failures.join("\n"));
    Ok(())
}

#[test]
fn welcome_hub_launcher_and_gallery_block_native_menu_and_shortcuts() -> TestRes {
    #[derive(Clone, Copy, Debug)]
    enum Overlay {
        WelcomeHub,
        Launcher,
        PortfolioGallery,
    }

    let mut failures = Vec::new();
    for overlay in [Overlay::WelcomeHub, Overlay::Launcher, Overlay::PortfolioGallery] {
        let open_overlay = |h: &mut NativeHarness, w: DesktopWindowId| -> Result<(), String> {
            let app = h.ui_app_mut(w)?;
            match overlay {
                Overlay::WelcomeHub => app.nav.welcome.open = true,
                Overlay::Launcher => app.egui_views.launcher_open = true,
                Overlay::PortfolioGallery => app.nav.gallery.open = true,
            }
            h.settle(3);
            Ok(())
        };

        for &cmd in TABLE_MUTATING_MENU_CMDS {
            let (mut h, w, clip, a_before) = harness_with_a00_selected("column")?;
            open_overlay(&mut h, w)?;
            clip.seed_text("999\t888");
            trigger_menu(&mut h, cmd);
            if snapshot_table(&h, w, "A")? != a_before {
                failures.push(format!("{overlay:?}: native menu `{cmd}` mutated hidden Table A"));
            }
        }
        // F25: Edit > Copy, Undo, and Redo via native menu must also be blocked behind overlays.
        {
            let (mut h, w, clip, _) = harness_with_a00_selected("column")?;
            let _ = h.ui_app_mut(w)?.execute_command("table.setCell", json!({ "sheet_id": "A", "row": 0, "col": 0, "value": 555.0 }));
            h.settle(2);
            let a_after_edit = snapshot_table(&h, w, "A")?;
            open_overlay(&mut h, w)?;
            clip.seed_text("OVERLAY_COPY_SENTINEL");
            trigger_menu(&mut h, "edit.copy");
            if clip.read_text().ok().and_then(|s| s.text).as_deref() != Some("OVERLAY_COPY_SENTINEL") {
                failures.push(format!("{overlay:?}: native menu `edit.copy` copied hidden Table A behind overlay"));
            }
            trigger_menu(&mut h, "edit.undo");
            if snapshot_table(&h, w, "A")? != a_after_edit {
                failures.push(format!("{overlay:?}: native menu `edit.undo` undid hidden Table A behind overlay"));
            }
        }
        {
            let (mut h, w, clip, a_before) = harness_with_a00_selected("column")?;
            open_overlay(&mut h, w)?;
            clip.seed_text("999\t888");
            let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None });
            h.settle(2);
            if snapshot_table(&h, w, "A")? != a_before {
                failures.push(format!("{overlay:?}: DesktopHostEvent::ClipboardPaste mutated hidden Table A"));
            }
        }
        let shortcuts = [
            ("Cmd+X", Key::X, cmd_modifiers()),
            ("Cmd+V", Key::V, cmd_modifiers()),
            ("Cmd+Shift+T", Key::T, Modifiers { shift: true, ..cmd_modifiers() }),
            ("Cmd+E", Key::E, cmd_modifiers()),
            ("Delete", Key::Delete, Modifiers::NONE),
        ];
        for (label, key, mods) in shortcuts {
            let (mut h, w, clip, a_before) = harness_with_a00_selected("column")?;
            open_overlay(&mut h, w)?;
            clip.seed_text("999\t888");
            let _ = h.key_down(key, mods);
            if snapshot_table(&h, w, "A")? != a_before {
                failures.push(format!("{overlay:?}: shortcut `{label}` mutated hidden Table A"));
            }
        }
    }
    assert!(failures.is_empty(), "full-stage overlay target violations:\n{}", failures.join("\n"));
    Ok(())
}

// ===========================================================================
// 3. Modal gating for native menu commands, clipboard paste, and file drops
// ===========================================================================

#[test]
fn open_modals_block_native_menu_paste_cut_exclude_clear_sort_and_file_drop() -> TestRes {
    #[derive(Clone, Copy, Debug)]
    enum ModalKind {
        AnalyzeSheet,
        Preferences,
        ImportDataPreview,
    }

    let tmp = TempDirGuard::new("cb-vt-modal-drop")?;
    let csv_path = tmp.child("dropped.csv");
    std::fs::write(&csv_path, "Col1,Col2\n1,2\n3,4\n")?;
    let mut failures = Vec::new();

    for modal in [ModalKind::AnalyzeSheet, ModalKind::Preferences, ModalKind::ImportDataPreview] {
        let open_modal = |h: &mut NativeHarness, w: DesktopWindowId| -> Result<(), String> {
            match modal {
                ModalKind::AnalyzeSheet => trigger_menu(h, "ui.analyze.open"),
                ModalKind::Preferences => trigger_menu(h, "app.preferences"),
                ModalKind::ImportDataPreview => h.drop_files(&[&csv_path]),
            }
            if !h.ui_app(w)?.has_open_modal() {
                return Err(format!("failed to open modal {modal:?}"));
            }
            Ok(())
        };

        for &cmd in TABLE_MUTATING_MENU_CMDS {
            let (mut h, w, clip, a_before) = harness_with_a00_selected("column")?;
            open_modal(&mut h, w)?;
            clip.seed_text("888\t999");
            trigger_menu(&mut h, cmd);
            if snapshot_table(&h, w, "A")? != a_before {
                failures.push(format!("{modal:?}: native menu `{cmd}` mutated Table A behind open modal"));
            }
        }
        {
            let (mut h, w, clip, a_before) = harness_with_a00_selected("column")?;
            open_modal(&mut h, w)?;
            clip.seed_text("888\t999");
            let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None });
            h.settle(2);
            if snapshot_table(&h, w, "A")? != a_before {
                failures.push(format!("{modal:?}: DesktopHostEvent::ClipboardPaste mutated Table A behind open modal"));
            }
        }
        {
            let (mut h, w, _, _) = harness_with_a00_selected("column")?;
            open_modal(&mut h, w)?;
            let sheets_before = h.ui_app(w)?.document().data_sheets.len();
            if h.app.runtime_mut().dispatch(DesktopHostEvent::FileDropped { window_id: w, path: csv_path.clone() }).is_ok() {
                failures.push(format!("{modal:?}: DesktopHostEvent::FileDropped succeeded behind open modal"));
            }
            h.drop_files(&[&csv_path]);
            if h.ui_app(w)?.document().data_sheets.len() != sheets_before {
                failures.push(format!("{modal:?}: egui file drop imported a sheet behind open modal"));
            }
            if !h.ui_app(w)?.has_open_modal() {
                failures.push(format!("{modal:?}: file drop closed/disturbed the open modal"));
            }
        }
    }
    assert!(failures.is_empty(), "modal gating violations:\n{}", failures.join("\n"));
    Ok(())
}

// ===========================================================================
// 4. Split-view pane focus, F6, and pending inline cell edits (CB-2088+)
// ===========================================================================

#[test]
fn split_view_focused_pane_controls_native_menu_paste_cut_clear_exclude() -> TestRes {
    let mut failures = Vec::new();

    // Case 1: Table A (Left) | Table B (Right) — click Right, mutate via native menu -> Left A untouched;
    // then switch to Left via Shift+F6 and mutate -> Right B untouched.
    {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", "B", "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        let a_before = snapshot_table(&h, w, "A")?;

        // Focus Right pane (Table B) at (1,1) and paste, exclude, clear, cut.
        click_widget_in_pane(&mut h, "grid.cell.1.1.0", Modifiers::NONE, true)?;
        assert_eq!(h.ui_app(w)?.document().active_sheet_id, Some(SheetId::new("B")));
        clip.seed_text("777");
        trigger_menu(&mut h, "edit.paste");
        if cell_num(&sheet(&h, w, "B")?, 1, 1) != Some(777.0) {
            failures.push(String::from("A|B Right focused: edit.paste did not write 777 to B(1,1)"));
        }
        if snapshot_table(&h, w, "A")? != a_before {
            failures.push(String::from("A|B Right focused: edit.paste mutated unfocused Left Table A"));
        }

        trigger_menu(&mut h, "table.excludeCells");
        if !cell_excluded(&sheet(&h, w, "B")?, 1, 1) || snapshot_table(&h, w, "A")? != a_before {
            failures.push(String::from("A|B Right focused: table.excludeCells missed B(1,1) or touched Left A"));
        }
        trigger_menu(&mut h, "table.clearCells");
        if cell_num(&sheet(&h, w, "B")?, 1, 1).is_some() || snapshot_table(&h, w, "A")? != a_before {
            failures.push(String::from("A|B Right focused: table.clearCells missed B(1,1) or touched Left A"));
        }

        // Shift+F6 moves focus back to Left (A); click (0,0) and paste -> Right B untouched.
        let b_after_right = snapshot_table(&h, w, "B")?;
        let _ = h.key_down(Key::F6, Modifiers::SHIFT);
        assert_eq!(h.ui_app(w)?.document().active_sheet_id, Some(SheetId::new("A")));
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        clip.seed_text("666");
        trigger_menu(&mut h, "edit.paste");
        if cell_num(&sheet(&h, w, "A")?, 0, 0) != Some(666.0) {
            failures.push(String::from("A|B Left focused after Shift+F6: edit.paste did not write 666 to A(0,0)"));
        }
        if snapshot_table(&h, w, "B")? != b_after_right {
            failures.push(String::from("A|B Left focused after Shift+F6: edit.paste mutated unfocused Right Table B"));
        }
    }

    // Case 2: Table A (Left) | Results (Right) and Table A (Left) | Graph (Right).
    // After F6 moves focus to Results/Graph, NO native menu table command may mutate Left Table A.
    for right_sheet in ["R", "G"] {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", right_sheet, "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        let a_before = snapshot_table(&h, w, "A")?;
        let _ = h.key_down(Key::F6, Modifiers::NONE);
        assert_eq!(h.ui_app(w)?.document().active_sheet_id, Some(SheetId::new(right_sheet)), "F6 must focus right pane `{right_sheet}`");
        clip.seed_text("999");
        for cmd in [
            "edit.paste",
            "table.pasteTranspose",
            "edit.cut",
            "table.excludeCells",
            "table.clearCells",
            "ui.table.clear",
            "ui.table.deleteRows",
            "ui.table.sortRowsAsc",
            "table.setDisplayDecimals",
            "table.insertRows",
        ] {
            trigger_menu(&mut h, cmd);
            if snapshot_table(&h, w, "A")? != a_before {
                failures.push(format!("A|{right_sheet} Right focused: native menu `{cmd}` mutated unfocused Left Table A"));
                break;
            }
            if let Some(modal_desc) = describe_open_modal_targeting_hidden_table(h.ui_app(w)?, right_sheet) {
                failures
                    .push(format!("A|{right_sheet} Right focused: native menu `{cmd}` opened modal {modal_desc} targeting unfocused Left Table A"));
                close_any_modal(h.ui_app_mut(w)?);
                h.settle(1);
            }
        }
    }

    // Case 3: Table A (Left) | Table A (Right) — click (0,0) in Left, then click (2,1) in Right ->
    // native menu paste writes to (2,1) (shown selected in focused pane), leaving (0,0) intact.
    {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", "A", "A")?;
        let a_before = sheet(&h, w, "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        click_widget_in_pane(&mut h, "grid.cell.2.1.0", Modifiers::NONE, true)?;
        clip.seed_text("555");
        trigger_menu(&mut h, "edit.paste");
        let a_after = sheet(&h, w, "A")?;
        if cell_num(&a_after, 2, 1) != Some(555.0) || cell_num(&a_after, 0, 0) != cell_num(&a_before, 0, 0) {
            failures.push(format!(
                "A|A Right focused at (2,1): expected (2,1)=555 and (0,0)={:?}, got (2,1)={:?} (0,0)={:?}",
                cell_num(&a_before, 0, 0),
                cell_num(&a_after, 2, 1),
                cell_num(&a_after, 0, 0),
            ));
        }
    }

    assert!(failures.is_empty(), "split-view focus violations:\n{}", failures.join("\n"));
    Ok(())
}

#[test]
fn split_view_pending_inline_edit_survives_f6_menu_commands_and_modal_open() -> TestRes {
    let mut failures = Vec::new();

    // 1. Primary pane (A) inline edit interrupted by F6 + native menu (proves CB-2088 on 8d4a + guards HEAD).
    for interrupt in ["f6_only", "f6_then_save", "pane_cycle_menu", "analyze_modal", "preferences_modal", "exclude_menu"] {
        let (mut h, w, _) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", "B", "A")?;
        let b_before = snapshot_table(&h, w, "B")?;
        open_inline_edit_and_type(&mut h, w, "grid.cell.0.0.0", false, "777")?;
        match interrupt {
            "f6_only" => {
                let _ = h.key_down(Key::F6, Modifiers::NONE);
            }
            "f6_then_save" => {
                let _ = h.key_down(Key::F6, Modifiers::NONE);
                trigger_menu(&mut h, "project.save");
            }
            "pane_cycle_menu" => trigger_menu(&mut h, "ui.pane.cycle"),
            "analyze_modal" => trigger_menu(&mut h, "ui.analyze.open"),
            "preferences_modal" => trigger_menu(&mut h, "app.preferences"),
            "exclude_menu" => trigger_menu(&mut h, "table.excludeCells"),
            _ => {}
        }
        let a_val = cell_num(&sheet(&h, w, "A")?, 0, 0);
        if a_val != Some(777.0) {
            failures.push(format!("primary inline edit `{interrupt}`: A(0,0)={a_val:?}, want Some(777.0)"));
        }
        if snapshot_table(&h, w, "B")? != b_before {
            failures.push(format!("primary inline edit `{interrupt}`: Table B was mutated by Table A's edit"));
        }
        if h.ui_app(w)?.egui_views.column_grid.inline_edit.is_some() {
            failures.push(format!("primary inline edit `{interrupt}`: primary inline_edit remained open"));
        }
    }

    // 2. Secondary pane (B) inline edit interrupted by Shift+F6, save, modal open, and shortcuts.
    for interrupt in ["shift_f6", "shift_f6_then_save", "analyze_modal", "cmd_x_while_typing"] {
        let (mut h, w, _) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", "B", "A")?;
        let a_before = snapshot_table(&h, w, "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, true)?;
        open_inline_edit_and_type(&mut h, w, "grid.cell.0.0.0", true, "888")?;
        match interrupt {
            "shift_f6" => {
                let _ = h.key_down(Key::F6, Modifiers::SHIFT);
            }
            "shift_f6_then_save" => {
                let _ = h.key_down(Key::F6, Modifiers::SHIFT);
                trigger_menu(&mut h, "project.save");
            }
            "analyze_modal" => trigger_menu(&mut h, "ui.analyze.open"),
            "cmd_x_while_typing" => {
                // Pressing Cmd+X while editing a cell in the secondary pane must NOT fire GridCutSelection on Table B or A!
                let _ = h.key_down(Key::X, cmd_modifiers());
                let _ = h.key_down(Key::Enter, Modifiers::NONE);
            }
            _ => {}
        }
        let b_val = cell_num(&sheet(&h, w, "B")?, 0, 0);
        if interrupt != "cmd_x_while_typing" && b_val != Some(888.0) {
            failures.push(format!("secondary inline edit `{interrupt}`: B(0,0)={b_val:?}, want Some(888.0)"));
        }
        if snapshot_table(&h, w, "A")? != a_before {
            failures.push(format!("secondary inline edit `{interrupt}`: Table A was mutated by Table B's edit"));
        }
        if interrupt != "cmd_x_while_typing" && h.ui_app(w)?.egui_views.center_stage.secondary_column_grid.inline_edit.is_some() {
            failures.push(format!("secondary inline edit `{interrupt}`: secondary inline_edit remained open"));
        }
    }

    // 3. Secondary pane inline edit immediately after first frame (before focused_once) must block
    // global shell shortcuts (shell_frame.rs checks primary column_grid.inline_edit, must also check secondary!).
    {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", "B", "A")?;
        let a_before = snapshot_table(&h, w, "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, true)?;
        let rect = widget_rect_in_pane(&h, "grid.cell.0.0.0", true)?;
        // Double-click to open secondary inline edit, then on the VERY NEXT frame (before settling) send Cmd+Shift+T.
        h.double_click_pos(rect.center());
        assert!(
            h.ui_app(w)?.egui_views.center_stage.secondary_column_grid.inline_edit.is_some(),
            "double-clicking Secondary cell (0,0) must open secondary_column_grid.inline_edit"
        );
        clip.seed_text("111\t222\n333\t444");
        let b_before_r0c1 = cell_num(&sheet(&h, w, "B")?, 0, 1);
        let _ = h.step_events(vec![Event::Key {
            key: Key::T,
            physical_key: Some(Key::T),
            pressed: true,
            repeat: false,
            modifiers: Modifiers { shift: true, ..cmd_modifiers() },
        }]);
        h.settle(2);
        if cell_num(&sheet(&h, w, "B")?, 0, 1) != b_before_r0c1 {
            failures.push(String::from("secondary inline edit on open frame did not suppress global Cmd+Shift+T (pasteTranspose)"));
        }
        if snapshot_table(&h, w, "A")? != a_before {
            failures.push(String::from("secondary inline edit + Cmd+Shift+T mutated Left Table A"));
        }
    }

    assert!(failures.is_empty(), "split-view pending inline edit violations:\n{}", failures.join("\n"));
    Ok(())
}

#[test]
fn split_view_secondary_context_menu_and_results_copy_target_focused_pane_only() -> TestRes {
    // 1. Primary=A (focused, (0,0) selected) | Secondary=B (unfocused): right-clicking Secondary B(1,1)
    //    for Paste Here / Cut / Copy through full CurveBookNativeApp commit_pending_intents must target B only.
    {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", "B", "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        let a_before = snapshot_table(&h, w, "A")?;
        clip.seed_text("777");
        right_click_widget_and_pick(&mut h, "grid.cell.1.1.0", "grid.ctx.paste", true)?;
        assert_eq!(cell_num(&sheet(&h, w, "B")?, 1, 1), Some(777.0), "Secondary right-click Paste Here must write B(1,1)");
        assert_eq!(snapshot_table(&h, w, "A")?, a_before, "Secondary right-click Paste Here must never touch Primary Table A");

        right_click_widget_and_pick(&mut h, "grid.cell.1.1.0", "grid.ctx.copy", true)?;
        assert_eq!(clip.read_text().ok().and_then(|s| s.text).as_deref(), Some("777"), "Secondary right-click Copy must copy B(1,1)");
        assert_eq!(snapshot_table(&h, w, "A")?, a_before);

        right_click_widget_and_pick(&mut h, "grid.cell.1.1.0", "grid.ctx.cut", true)?;
        assert_eq!(cell_num(&sheet(&h, w, "B")?, 1, 1), None, "Secondary right-click Cut must clear B(1,1)");
        assert_eq!(snapshot_table(&h, w, "A")?, a_before, "Secondary right-click Cut must never touch Primary Table A");
    }

    // 2. Split view Primary=Table A (with active_sheet_id still pointing to A) | Secondary=Table B focused:
    //    desktop-host clipboard copy/cut/paste must target focused Secondary B even when doc.active_sheet_id == A.
    {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", "B", "A")?;
        let a_before = snapshot_table(&h, w, "A")?;
        {
            let app = h.ui_app_mut(w)?;
            app.egui_views.center_stage.focused_split_pane = curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot::Secondary;
            app.grid.select_single_for_sheet(&SheetId::new("B"), CellCoord::new(0, 0, 0).into());
        }
        clip.seed_text("612");
        let _ = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None })?;
        assert_eq!(cell_num(&sheet(&h, w, "B")?, 0, 0), Some(612.0), "ClipboardPaste must target focused Secondary B");
        assert_eq!(snapshot_table(&h, w, "A")?, a_before, "ClipboardPaste with Secondary B focused must not touch Primary A");

        let _ = h.app.runtime_mut().cut_selection(w)?;
        assert_eq!(clip.read_text().ok().and_then(|s| s.text).as_deref(), Some("612"));
        assert_eq!(cell_num(&sheet(&h, w, "B")?, 0, 0), None, "cut_selection must clear focused Secondary B");
        assert_eq!(snapshot_table(&h, w, "A")?, a_before, "cut_selection with Secondary B focused must not touch Primary A");
    }

    // 3. Split view Primary=Table A | Secondary=Results R focused (with doc.active_sheet_id == A):
    //    paste/cut must not mutate Primary Table A, and WorkspaceCopy must copy Results R (not Table A).
    {
        let (mut h, w, clip) = host_harness(multi_sheet_session("column")?, false)?;
        enable_split(&mut h, w, "A", "R", "A")?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        let a_before = snapshot_table(&h, w, "A")?;
        h.ui_app_mut(w)?.egui_views.center_stage.focused_split_pane = curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot::Secondary;
        clip.seed_text("999");
        let paste_out = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardPaste { window_id: w, text_override: None })?;
        assert!(!paste_out.handled, "ClipboardPaste with Secondary Results R focused must not paste into Primary Table A");
        let cut_out = h.app.runtime_mut().cut_selection(w)?;
        assert!(!cut_out.handled, "cut_selection with Secondary Results R focused must not cut Primary Table A");
        // Exercise DesktopHostEvent::ClipboardCopy directly AND Cmd+C -> UiIntent::WorkspaceCopy -> commit_pending_intents.
        clip.seed_text("BEFORE_RESULTS_COPY");
        let copy_out = h.app.runtime_mut().dispatch(DesktopHostEvent::ClipboardCopy { window_id: w })?;
        let copied = clip.read_text().ok().and_then(|s| s.text).unwrap_or_default();
        assert!(copy_out.handled && copied != "10" && copied != "BEFORE_RESULTS_COPY", "ClipboardCopy on focused Results R copied {copied:?}");

        clip.seed_text("BEFORE_WORKSPACE_COPY");
        let _ = h.key_down(Key::C, cmd_modifiers());
        let ws_copied = clip.read_text().ok().and_then(|s| s.text).unwrap_or_default();
        assert!(
            ws_copied != "10" && ws_copied != "BEFORE_WORKSPACE_COPY",
            "Cmd+C / WorkspaceCopy on focused Secondary Results R copied {ws_copied:?}"
        );
        assert_eq!(
            h.app.runtime().clipboard_text(),
            Some(ws_copied.as_str()),
            "WorkspaceCopy on focused Secondary Results R must keep runtime.clipboard_text synced"
        );
        assert_eq!(snapshot_table(&h, w, "A")?, a_before);
    }
    Ok(())
}

// ===========================================================================
// 5. Background worker active + pending inline edit & native menu commands
// ===========================================================================

/// Build a session whose `project.recalculate` runs real numerical analyses long enough (~100-400ms
/// in debug builds) to remain active across interactive frames when offloaded to the background worker.
fn heavy_recalc_session() -> Result<Session, String> {
    let mut s = Session::new();
    run(&mut s, "sheet.createData", json!({ "sheet_id": "A", "title": "A", "kind": "column", "cols": 6, "rows": 1200, "auto_graph": false }))?;
    let mut rows = Vec::with_capacity(1200);
    for r in 0..1200 {
        // Descending col 0 so `ui.table.sortRowsAsc` produces an observable mutation if unguarded.
        let base = ((1200 - r) as f64) * 0.5;
        rows.push(json!([base + 10.0, base + 12.5, base + 15.0, base + 17.5, base + 20.0, base + 22.5]));
    }
    run(&mut s, "table.setCells", json!({ "sheet_id": "A", "rows": rows }))?;
    // Multiple ANOVA + Kruskal-Wallis analyses ensure `project.recalculate` runs long enough (~100-300ms
    // under optimized test profile) to stay active across interactive frames while finishing well under 2s.
    for idx in 0..24 {
        let kind = if idx % 2 == 0 { "one_way_anova" } else { "kruskal_wallis" };
        run(&mut s, "analysis.run", json!({ "sheet_id": format!("R{idx}"), "source_sheet_id": "A", "kind": kind }))?;
    }
    run(&mut s, "sheet.select", json!({ "sheet_id": "A" }))?;
    Ok(s)
}

fn trigger_background_recalc(h: &mut NativeHarness) -> Result<(), String> {
    let _ = h.click_widget("menu.analyze")?;
    let item_rect = h
        .app
        .inspect_meta()
        .find_by_widget_id("menu.project.recalculate")
        .map(|n| n.clipped_rect)
        .ok_or("missing `menu.project.recalculate` under `menu.analyze`")?;
    // Single click frame spawns the background worker, plus one frame to dismiss the Analyze menu popup.
    let _ = h.step_events(click_events(item_rect.center()));
    let _ = h.step_events(Vec::new());
    Ok(())
}

fn wait_for_background_task(h: &mut NativeHarness, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while h.app.has_active_background_task() && Instant::now() < deadline {
        let _ = h.step_events(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn background_worker_blocks_all_mutating_menu_commands_and_preserves_pending_inline_edit() -> TestRes {
    let mut failures = Vec::new();

    // 1. Mutating `ui.table.*` and `table.pasteTranspose` native menu commands MUST be blocked while
    //    a background worker is running (otherwise they mutate `mutation_seq` and invalidate the worker!).
    for cmd in ["ui.table.clear", "ui.table.deleteRows", "ui.table.reverseRows", "ui.table.sortRowsAsc", "table.pasteTranspose"] {
        let (mut h, w, clip) = host_harness(heavy_recalc_session()?, true)?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        let seq_before = h.ui_app(w)?.mutation_seq();
        let a_before = snapshot_table(&h, w, "A")?;
        clip.seed_text("999\t888");

        trigger_background_recalc(&mut h)?;
        if !h.app.has_active_background_task() {
            // If CPU completed faster than one frame, skip this iteration cleanly only after verifying.
            failures.push(format!("`{cmd}`: failed to observe active background task after clicking menu.project.recalculate"));
            continue;
        }
        let ctx = h.ctx.clone();
        h.app.trigger_menu_action(&ctx, cmd);
        let seq_during = h.ui_app(w)?.mutation_seq();
        let mutated_during = snapshot_table(&h, w, "A")? != a_before;
        if seq_during != seq_before || mutated_during {
            failures.push(format!(
                "native menu `{cmd}` bypassed background-task guard and mutated Table A while worker was running (seq {seq_before} -> {seq_during})"
            ));
        }
        wait_for_background_task(&mut h, Duration::from_secs(5));
        assert!(!h.app.has_active_background_task(), "background task must finish within 5s");
    }

    // 2. Non-mutating native menu command (`ui.navigator.toggle`) while a background task is active
    //    AND an inline cell edit is open must NOT flush the open edit onto the live document
    //    (which would diverge `mutation_seq` and discard the running background task!).
    {
        let (mut h, w, _) = host_harness(heavy_recalc_session()?, true)?;
        click_widget_in_pane(&mut h, "grid.cell.0.0.0", Modifiers::NONE, false)?;
        let orig_val = cell_num(&sheet(&h, w, "A")?, 0, 0);
        trigger_background_recalc(&mut h)?;
        if !h.app.has_active_background_task() {
            failures.push(String::from("non-mutating menu + inline edit: background task finished before edit opened"));
        } else {
            let seq_before = h.ui_app(w)?.mutation_seq();
            // Open an inline edit on (0,0) while the background worker is running and confirm draft == "777".
            open_inline_edit_and_type(&mut h, w, "grid.cell.0.0.0", false, "777")?;
            assert_eq!(
                h.ui_app(w)?.egui_views.column_grid.inline_edit.as_ref().map(|e| e.draft.as_str()),
                Some("777"),
                "inline editor draft must hold `777` before triggering ui.navigator.toggle"
            );
            if !h.app.has_active_background_task() {
                failures.push(String::from("non-mutating menu + inline edit: background task completed before ui.navigator.toggle"));
            } else {
                let ctx = h.ctx.clone();
                h.app.trigger_menu_action(&ctx, "ui.navigator.toggle");
                if h.ui_app(w)?.mutation_seq() != seq_before || cell_num(&sheet(&h, w, "A")?, 0, 0) != orig_val {
                    failures.push(String::from(
                        "non-mutating native menu `ui.navigator.toggle` flushed open inline cell edit during active background task, mutating live document under worker",
                    ));
                }
            }
            wait_for_background_task(&mut h, Duration::from_secs(5));
            let _ = h.key_down(Key::Enter, Modifiers::NONE);
            let final_val = cell_num(&sheet(&h, w, "A")?, 0, 0);
            if final_val != Some(777.0) {
                failures.push(format!(
                    "pending inline edit opened during background worker was lost after completion: A(0,0)={final_val:?}, want Some(777.0)"
                ));
            }
        }
    }

    assert!(failures.is_empty(), "background-task visible-target violations:\n{}", failures.join("\n"));
    Ok(())
}

#[test]
fn navigator_focus_blocks_host_routed_cut_paste_and_exclude_shortcuts() -> TestRes {
    use curvebook_ui_egui::workspace_nav::ActiveWorkspacePane;

    let cmd_shift = Modifiers { shift: true, ..cmd_modifiers() };
    for pane in [ActiveWorkspacePane::Navigator, ActiveWorkspacePane::FamilyStrip] {
        let (mut h, w, clip, a_before) = harness_with_a00_selected("column")?;
        h.ui_app_mut(w)?.nav.active_pane = pane;
        clip.seed_text("NAV_GUARD_SENTINEL");

        let _ = h.key_down(Key::X, cmd_modifiers());
        let _ = h.key_down(Key::V, cmd_shift);
        let _ = h.key_down(Key::E, cmd_modifiers());

        assert_eq!(snapshot_table(&h, w, "A")?, a_before, "{pane:?} focus must block Cmd+X / Cmd+Shift+V / Cmd+E on unfocused Table A");
        assert!(!h.ui_app(w)?.grid.import.open, "{pane:?} focus must block Cmd+Shift+V from opening ImportWizard");
        assert_eq!(
            clip.read_text().ok().and_then(|s| s.text).as_deref(),
            Some("NAV_GUARD_SENTINEL"),
            "{pane:?} focus must prevent Cmd+X from overwriting the clipboard"
        );
    }
    Ok(())
}

#[test]
fn native_insert_image_requires_active_unfrozen_matching_figure_sheet_f35b() -> TestRes {
    let tmp = TempDirGuard::new("cb-vt-f35b")?;
    let png_path = tmp.child("probe.png");
    let png_bytes = curvebook_render::png::encode_png(&curvebook_render::RasterImage {
        width_px: 4,
        height_px: 4,
        dpi: 96,
        rgba: [64, 128, 220, 255].repeat(16),
    })?;
    std::fs::write(&png_path, png_bytes)?;

    let (mut h, w, _) = host_harness(multi_sheet_session("column")?, false)?;
    let adapter = Arc::new(StubNativeFileDialogAdapter::new());
    adapter.push_response("graph.insertImage", Some(png_path.clone()));
    adapter.push_response("layout.insertImage", Some(png_path));
    h.app.runtime_mut().set_file_dialog_adapter(Arc::clone(&adapter) as Arc<dyn curvebook::desktop_host::NativeFileDialogAdapter>);

    // Active DataSheet A: both commands refuse without opening the file dialog.
    for cmd in ["graph.insertImage", "layout.insertImage"] {
        assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, cmd, &json!({})).is_err(), "DataSheet must refuse `{cmd}`");
        assert!(
            h.app.runtime_mut().dispatch_native_file_command_with_params(w, cmd, &json!({ "sheet_id": "" })).is_err(),
            "empty sheet_id must refuse `{cmd}`"
        );
        assert!(
            h.app.runtime_mut().dispatch_native_file_command_with_params(w, cmd, &json!({ "sheet_id": "   " })).is_err(),
            "whitespace sheet_id must refuse `{cmd}`"
        );
    }
    assert!(adapter.requests().is_empty(), "refused DataSheet insertImage must not invoke picker");

    // Active Graph G: layout.insertImage, empty/whitespace sheet_id, Gallery overlay, and blocking modal all refuse;
    // clean active Graph G succeeds.
    select_sheet(&mut h, w, "G")?;
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "layout.insertImage", &json!({})).is_err());
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "graph.insertImage", &json!({ "sheet_id": "" })).is_err());
    h.ui_app_mut(w)?.nav.gallery.open = true;
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "graph.insertImage", &json!({})).is_err());
    h.ui_app_mut(w)?.nav.gallery.open = false;
    h.ui_app_mut(w)?.egui_views.app_modals.preferences_open = true;
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "graph.insertImage", &json!({})).is_err());
    h.ui_app_mut(w)?.egui_views.app_modals.preferences_open = false;
    assert!(adapter.requests().is_empty(), "refused Graph checks must not invoke picker");
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "graph.insertImage", &json!({}))?.is_some_and(|o| o.handled));

    // Active Layout L: graph.insertImage, empty sheet_id, and Launcher overlay all refuse; clean active Layout L succeeds.
    select_sheet(&mut h, w, "L")?;
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "graph.insertImage", &json!({})).is_err());
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "layout.insertImage", &json!({ "sheet_id": "  " })).is_err());
    h.ui_app_mut(w)?.egui_views.launcher_open = true;
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "layout.insertImage", &json!({})).is_err());
    h.ui_app_mut(w)?.egui_views.launcher_open = false;
    assert_eq!(adapter.requests().len(), 1);
    assert!(h.app.runtime_mut().dispatch_native_file_command_with_params(w, "layout.insertImage", &json!({}))?.is_some_and(|o| o.handled));
    assert_eq!(adapter.requests().len(), 2);
    Ok(())
}
