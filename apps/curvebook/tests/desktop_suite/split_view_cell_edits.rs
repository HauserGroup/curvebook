//! An open cell or title edit belongs to the table it was opened in, whatever becomes active before it is committed.

use curvebook::desktop_host::{DesktopHostConfig, DesktopWindowId, StubNativeFileDialogAdapter};
use curvebook_doc::{CellCoord, CellValue, DataSheet, SheetId};
use curvebook_engine::Session;
use curvebook_ui_egui::interaction::ViewportMetrics;
use eframe::egui::{Event, Key, Modifiers, ViewportCommand};
use serde_json::json;

use crate::common::{NativeHarness, cmd_modifiers};

type TestRes = Result<(), Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Leave {
    SaveFromMenu,
    QuitShortcut,
    SaveShortcut,
    CloseButton,
}

const LEAVES: [Leave; 4] = [Leave::SaveFromMenu, Leave::QuitShortcut, Leave::SaveShortcut, Leave::CloseButton];

fn run(session: &mut Session, cmd: &str, params: serde_json::Value) -> Result<(), String> {
    session.execute(cmd, params).map(|_| ()).map_err(|e| format!("{cmd}: {e}"))
}

/// Tables `A` (left) and `B` (right, or a graph of `A` when `graph_on_right`) of one `kind`, both with first cell 42.
fn split_harness(kind: &str, graph_on_right: bool) -> Result<(NativeHarness, DesktopWindowId), String> {
    let mut s = Session::new();
    for id in ["A", "B"] {
        run(&mut s, "sheet.createData", json!({ "sheet_id": id, "title": id, "kind": kind, "cols": 2, "rows": 4, "auto_graph": false }))?;
        run(&mut s, "table.setCell", json!({ "sheet_id": id, "row": 0, "col": 0, "subcol": 0, "value": 42.0 }))?;
    }
    if graph_on_right {
        run(&mut s, "graph.create", json!({ "sheet_id": "G", "data_sheet_id": "A" }))?;
    }
    run(&mut s, "sheet.select", json!({ "sheet_id": "A" }))?;
    let cfg = DesktopHostConfig { in_window_menus: true, initial_viewport: ViewportMetrics::new(1500.0, 900.0, 1.0), ..DesktopHostConfig::default() };
    let (mut h, w) = NativeHarness::from_config(cfg, Some(s))?;
    h.app.runtime_mut().set_file_dialog_adapter(std::sync::Arc::new(StubNativeFileDialogAdapter::new()));
    let app = h.ui_app_mut(w)?;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::new("A"));
    app.split.secondary_sheet_id = Some(SheetId::new(if graph_on_right { "G" } else { "B" }));
    h.settle(4);
    Ok((h, w))
}

fn table(h: &NativeHarness, w: DesktopWindowId, id: &str) -> Result<DataSheet, String> {
    h.ui_app(w)?.document().data_sheet(&SheetId::new(id)).cloned().ok_or_else(|| format!("missing table {id}"))
}

fn first_cell(h: &NativeHarness, w: DesktopWindowId, id: &str) -> Result<Option<CellValue>, String> {
    Ok(table(h, w, id)?.cell(CellCoord::new(0, 0, 0)).map(|c| c.value.clone()))
}

fn open_editor_and_type(h: &mut NativeHarness, w: DesktopWindowId, widget: &str, text: &str) -> Result<(), String> {
    let rect = h.app.inspect_meta().find_by_widget_id(widget).map(|n| n.clipped_rect).ok_or_else(|| format!("missing `{widget}`"))?;
    h.double_click_pos(rect.center());
    h.settle(2);
    if h.ui_app(w)?.egui_views.column_grid.inline_edit.is_none() {
        return Err(format!("`{widget}` did not open an editor"));
    }
    h.step_events(vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: cmd_modifiers() }]);
    h.step_events(vec![Event::Text(text.to_owned())]);
    h.settle(1);
    Ok(())
}

fn leave(h: &mut NativeHarness, how: Leave) {
    match how {
        Leave::SaveFromMenu => {
            let ctx = h.ctx.clone();
            h.app.trigger_menu_action(&ctx, "project.save");
            h.settle(2);
        }
        Leave::QuitShortcut => {
            h.key_down(Key::Q, cmd_modifiers());
        }
        Leave::SaveShortcut => {
            h.key_down(Key::S, cmd_modifiers());
        }
        Leave::CloseButton => {
            let mut raw = eframe::egui::RawInput::default();
            raw.viewports.entry(eframe::egui::ViewportId::ROOT).or_default().events.push(eframe::egui::ViewportEvent::Close);
            h.step_raw(raw);
            h.settle(1);
        }
    }
}

#[test]
fn open_cell_edit_is_written_to_its_own_table_after_f6_save_quit_or_close() -> TestRes {
    let mut wrong = Vec::new();
    for graph_on_right in [false, true] {
        for f6 in [false, true] {
            for how in LEAVES {
                for widget in ["grid.cell.0.0.0", "grid.xcell.0.0"] {
                    let (mut h, w) = split_harness("xy", graph_on_right)?;
                    let other_before = table(&h, w, "B")?;
                    open_editor_and_type(&mut h, w, widget, "777")?;
                    if f6 {
                        h.key_down(Key::F6, Modifiers::NONE);
                        let active = h.ui_app(w)?.document().active_sheet_id.clone();
                        assert_eq!(active, Some(SheetId::new(if graph_on_right { "G" } else { "B" })), "F6 must still move to the other pane");
                    }
                    leave(&mut h, how);
                    let edited = table(&h, w, "A")?;
                    let value = if widget == "grid.cell.0.0.0" { edited.cell(CellCoord::new(0, 0, 0)) } else { edited.x_or_time_cell(0, 0) };
                    let case = format!("{widget} graph_on_right={graph_on_right} f6={f6} {how:?}");
                    if value.map(|c| &c.value) != Some(&CellValue::Number(777.0)) {
                        wrong.push(format!("{case}: edited table holds {:?}", value.map(|c| &c.value)));
                    }
                    if table(&h, w, "B")?.archetype != other_before.archetype {
                        wrong.push(format!("{case}: the other table changed"));
                    }
                    if h.ui_app(w)?.egui_views.column_grid.inline_edit.is_some() {
                        wrong.push(format!("{case}: editor left open"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

#[test]
fn every_table_format_and_title_editor_keeps_its_table_after_f6() -> TestRes {
    let cases: [(&str, &[&str]); 8] = [
        ("column", &["grid.cell.0.0.0", "grid.col_title.0"]),
        ("xy", &["grid.cell.0.0.0", "grid.xcell.0.0", "grid.x_title.0", "grid.col_title.0", "grid.row_title.0"]),
        ("grouped", &["grid.cell.0.0.0", "grid.col_title.0", "grid.row_title.0", "grid.row_titles.band"]),
        ("contingency", &["grid.cell.0.0.0", "grid.col_title.0", "grid.row_title.0"]),
        ("survival", &["grid.cell.0.0.0", "grid.xcell.0.0", "grid.x_title.0", "grid.col_title.0"]),
        ("parts_of_whole", &["grid.cell.0.0.0", "grid.col_title.0", "grid.row_title.0"]),
        ("multiple_variables", &["grid.cell.0.0.0", "grid.col_title.0"]),
        ("nested", &["grid.cell.0.0.0", "grid.subcol_title.0.0", "grid.col_title.0"]),
    ];
    let mut wrong = Vec::new();
    for (kind, widgets) in cases {
        for widget in widgets {
            // Survival outcome cells hold 0/1 codes; every other cell and all titles accept any number.
            let typed = if kind == "survival" && *widget == "grid.cell.0.0.0" { "1" } else { "777" };
            let (mut h, w) = split_harness(if kind == "survival" { "xy" } else { kind }, false)?;
            if kind == "survival" {
                let app = h.ui_app_mut(w)?;
                for id in ["SA", "SB"] {
                    app.execute_command("sheet.createData", json!({ "sheet_id": id, "kind": kind, "cols": 2, "rows": 4, "auto_graph": false }))?;
                }
                app.execute_command("sheet.select", json!({ "sheet_id": "SA" }))?;
                app.split.primary_sheet_id = Some(SheetId::new("SA"));
                app.split.secondary_sheet_id = Some(SheetId::new("SB"));
                h.settle(3);
            }
            let (own, other) = if kind == "survival" { ("SA", "SB") } else { ("A", "B") };
            let (own_before, other_before) = (table(&h, w, own)?, table(&h, w, other)?);
            open_editor_and_type(&mut h, w, widget, typed).map_err(|e| format!("{kind}: {e}"))?;
            h.key_down(Key::F6, Modifiers::NONE);
            leave(&mut h, Leave::SaveFromMenu);
            let own_after = table(&h, w, own)?;
            let has_typed = serde_json::to_string(&own_after.archetype)?.contains(typed);
            if own_after.archetype == own_before.archetype || !has_typed {
                wrong.push(format!("{kind} {widget}: value lost"));
            }
            if table(&h, w, other)?.archetype != other_before.archetype {
                wrong.push(format!("{kind} {widget}: other table changed"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

#[test]
fn sheet_changed_by_a_command_writes_the_open_edit_to_the_table_that_left_the_screen() -> TestRes {
    for (split, next) in [(false, "B"), (false, "G"), (true, "G")] {
        let (mut h, w) = split_harness("xy", true)?;
        h.ui_app_mut(w)?.split.enabled = split;
        h.settle(2);
        open_editor_and_type(&mut h, w, "grid.cell.0.0.0", "777")?;
        let app = h.ui_app_mut(w)?;
        app.execute_command("sheet.select", json!({ "sheet_id": next }))?;
        if split {
            app.split.primary_sheet_id = Some(SheetId::new("B"));
        }
        h.settle(2);
        let case = format!("split={split} next={next}");
        assert_eq!(first_cell(&h, w, "A")?, Some(CellValue::Number(777.0)), "{case}");
        assert_eq!(first_cell(&h, w, "B")?, Some(CellValue::Number(42.0)), "{case}");
        assert!(h.ui_app(w)?.egui_views.column_grid.inline_edit.is_none(), "{case}: no hidden editor may stay open");
    }
    Ok(())
}

#[test]
fn save_shortcut_works_while_typing_and_leaves_plain_typing_alone() -> TestRes {
    let (mut h, w) = split_harness("column", false)?;
    open_editor_and_type(&mut h, w, "grid.cell.0.0.0", "7")?;
    let cmds = h.key_down(Key::S, Modifiers::NONE);
    assert_eq!(first_cell(&h, w, "A")?, Some(CellValue::Number(42.0)), "a plain S must not save");
    assert!(!cmds.contains(&ViewportCommand::Close));
    let shift_save = Modifiers { shift: true, ..cmd_modifiers() };
    h.key_down(Key::S, shift_save);
    assert_eq!(first_cell(&h, w, "A")?, Some(CellValue::Number(7.0)), "Save As must commit the open edit first");
    Ok(())
}
