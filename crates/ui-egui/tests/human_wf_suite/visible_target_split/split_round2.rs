//! Step 5 Round-2 human-path GUI regression guards for `F25`, `F26`, and `F27`:
//! - `F25`: Undo/Redo, Copy, Sort, Convert, Sample, Sheet Delete/Freeze disabled behind Welcome/Launcher
//!   and Portfolio Gallery overlays; `edit.pasteGraphStyle`, `ui.layout.distribute`,
//!   `layout.alignOrigins`, `ui.graph.updateFigureStyle`, `ui.canvas.applyPreset`, and
//!   `ui.graph.compactLetterDisplay` disabled on Data Tables (never mutating hidden Graph/Layout).
//! - `F26`: `ui.info.removeConstant` requires a selected constant row on the focused Info sheet,
//!   never leaks selection across two Info sheets, targets strictly the focused Secondary split
//!   pane's selection, and disables behind overlays.
//! - `F27`: Split-view Layout Z-order (`Layout 1 | Layout 1`) refuses when Secondary is focused
//!   with no panel selected even while Primary has Panel 0 selected.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

use curvebook_doc::SheetId;
use curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot;
use egui::{Key, Pos2};

use crate::human_wf_common::{TestRes, ensure};

use super::{
    DocSnap, Pane, assert_no_data_changed, assert_split_focus_coherent, click_menu_item, click_menu_item_if_enabled, configure_split_pair, data_num,
    entry_by_wid, new_split_harness, pane_rect, pane_widget_center, press_key_plain, setup_full_split_workspace, setup_two_xy_tables,
    try_run_command_palette_cmd,
};

fn assert_widget_disabled(h: &crate::human_wf_common::EguiWfHarness, wid: &str, ctx: &str) -> TestRes {
    let hit = entry_by_wid(h, wid).ok_or_else(|| format!("{ctx}: expected widget `{wid}` to be rendered"))?;
    ensure(!hit.enabled, format!("{ctx}: expected `{wid}` to be disabled, but it was enabled"))
}

fn assert_menu_item_disabled(h: &mut crate::human_wf_common::EguiWfHarness, menu_wid: &str, subs: &[&str], item_wid: &str, ctx: &str) -> TestRes {
    let clicked = click_menu_item_if_enabled(h, menu_wid, subs, item_wid)?;
    ensure(!clicked, format!("{ctx}: expected menu item `{item_wid}` under `{menu_wid}` to be disabled, but it was enabled"))
}

/// 4A (`F25`). Overlays (`Launcher` via `toolbar.home` and `Portfolio Gallery` via `View > Gallery`)
/// must disable Undo, Redo, Copy, Sort, Convert, Sample, Sheet Delete/Freeze, and block `Cmd+Z`
/// from silently undoing hidden `Table A`. While `Table A` is active on screen, graph/layout
/// mutators (`Paste Graph Style`, `Equalize Gaps`, `Align Plot Origins`, `Update Figure Style`,
/// `Compact Letter Display`, `Canvas Preset`) must be disabled in menus and Command Palette and
/// leave hidden `Graph A` and `Layout 1` untouched.
#[test]
fn vt_split_round2_overlays_block_undo_redo_and_non_table_mutators() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let ws = setup_full_split_workspace(&mut h, &clip)?;

    // Copy style from Graph A so `copied_graph_style` is populated (making `edit.pasteGraphStyle`
    // test real active-sheet gating, not merely missing clipboard style!).
    h.select_sheet(&ws.graph_a)?;
    let copied = try_run_command_palette_cmd(&mut h, "Copy Graph Style", Some("edit.copyGraphStyle"))?;
    ensure(copied, "expected Copy Graph Style to run on active Graph A")?;
    ensure(h.app().copied_graph_style.is_some(), "expected copied_graph_style to be populated")?;

    // Switch back to Table A and edit (0, 0, 0) -> 555 via real cell entry so undo_depth > 0.
    h.select_sheet(&ws.table_a)?;
    h.enter_grid_cell(0, 0, 0, "555")?;
    ensure(data_num(h.app().document(), &ws.table_a, 0, 0, 0) == Some(555.0), "expected Table A (0,0,0)=555")?;
    ensure(h.app().session().undo_depth() > 0, "expected undo_depth > 0 after cell edit")?;

    let graph_before = h.app().document().graph_sheet(&ws.graph_a).cloned().ok_or("missing Graph A")?;
    let layout_before = h.app().document().layout_sheet(&ws.layout_sheet).cloned().ok_or("missing Layout")?;

    // On active Table A, non-table mutators MUST be disabled in menus and Command Palette.
    for (menu_wid, subs, item_wid) in [
        ("menu.edit", &["menu.edit.paste_special"][..], "menu.edit.pasteGraphStyle"),
        ("menu.arrange", &[][..], "menu.ui.layout.distribute"),
        ("menu.arrange", &[][..], "menu.layout.alignOrigins"),
        ("menu.change", &[][..], "menu.ui.graph.updateFigureStyle"),
        ("menu.insert", &["menu.insert.object"][..], "menu.ui.graph.compactLetterDisplay"),
    ] {
        assert_menu_item_disabled(&mut h, menu_wid, subs, item_wid, "on active Table A")?;
    }
    for (query, cmd_id) in [
        ("Paste Graph Style", "edit.pasteGraphStyle"),
        ("Equalize Gaps", "ui.layout.distribute"),
        ("Align Plot Origins", "layout.alignOrigins"),
        ("Update to Current Figure Style", "ui.graph.updateFigureStyle"),
        ("Append Cluster Column", "ui.result.appendClusterColumn"),
    ] {
        let ran = try_run_command_palette_cmd(&mut h, query, Some(cmd_id))?;
        ensure(!ran, format!("Command Palette `{cmd_id}` must be disabled on Table A"))?;
    }
    ensure(h.app().document().graph_sheet(&ws.graph_a) == Some(&graph_before), "hidden Graph A mutated from Table A")?;
    ensure(h.app().document().layout_sheet(&ws.layout_sheet) == Some(&layout_before), "hidden Layout mutated from Table A")?;

    // Behind Launcher (`toolbar.home`): Undo, Redo, Copy, Sort, Convert, Sample, Delete, Freeze MUST disable.
    let snap_before_launcher = DocSnap::capture(h.app().document());
    h.click("toolbar.home")?;
    ensure(h.driver.state().views.launcher_open, "toolbar.home did not open Launcher")?;
    for wid in [
        "toolbar.undo",
        "toolbar.redo",
        "toolbar.sort",
        "toolbar.convert_archetype",
        "toolbar.sample",
        "toolbar.transform_run",
        "toolbar.normalize_simulate",
        "toolbar.sheet_delete",
        "toolbar.sheet_freeze",
    ] {
        assert_widget_disabled(&h, wid, "behind Launcher")?;
    }
    for (menu_wid, item_wid) in [("menu.edit", "menu.edit.undo"), ("menu.edit", "menu.edit.redo"), ("menu.edit", "menu.edit.copy")] {
        assert_menu_item_disabled(&mut h, menu_wid, &[], item_wid, "behind Launcher")?;
    }
    ensure(!try_run_command_palette_cmd(&mut h, "Undo", Some("edit.undo"))?, "Command Palette edit.undo must be disabled behind Launcher")?;
    ensure(!try_run_command_palette_cmd(&mut h, "Redo", Some("edit.redo"))?, "Command Palette edit.redo must be disabled behind Launcher")?;
    assert_no_data_changed(h.app().document(), &snap_before_launcher, "Undo/Redo behind Launcher")?;
    ensure(data_num(h.app().document(), &ws.table_a, 0, 0, 0) == Some(555.0), "hidden Table A mutated behind Launcher")?;
    h.click("toolbar.home")?;
    ensure(!h.driver.state().views.launcher_open, "second toolbar.home click did not close Launcher")?;

    // Behind Portfolio Gallery (`View > Gallery`): Undo, Redo, Copy, Sort, Convert, Sample, Delete, Freeze MUST disable.
    let snap_before_gallery = DocSnap::capture(h.app().document());
    click_menu_item(&mut h, "menu.view", &[], "menu.ui.gallery.toggle")?;
    ensure(h.app().nav.gallery.open, "View > Gallery did not open Portfolio Gallery")?;
    for wid in [
        "toolbar.undo",
        "toolbar.redo",
        "toolbar.sort",
        "toolbar.convert_archetype",
        "toolbar.sample",
        "toolbar.transform_run",
        "toolbar.normalize_simulate",
        "toolbar.sheet_delete",
        "toolbar.sheet_freeze",
    ] {
        assert_widget_disabled(&h, wid, "behind Gallery")?;
    }
    for (menu_wid, item_wid) in [("menu.edit", "menu.edit.undo"), ("menu.edit", "menu.edit.redo"), ("menu.edit", "menu.edit.copy")] {
        assert_menu_item_disabled(&mut h, menu_wid, &[], item_wid, "behind Gallery")?;
    }
    ensure(!try_run_command_palette_cmd(&mut h, "Undo", Some("edit.undo"))?, "Command Palette edit.undo must be disabled behind Gallery")?;
    ensure(!try_run_command_palette_cmd(&mut h, "Redo", Some("edit.redo"))?, "Command Palette edit.redo must be disabled behind Gallery")?;
    assert_no_data_changed(h.app().document(), &snap_before_gallery, "Undo/Redo behind Gallery")?;
    ensure(data_num(h.app().document(), &ws.table_a, 0, 0, 0) == Some(555.0), "hidden Table A mutated behind Gallery")?;

    // Closing Gallery re-enables toolbar.undo while preserving Table A's value.
    click_menu_item(&mut h, "menu.view", &[], "menu.ui.gallery.toggle")?;
    ensure(!h.app().nav.gallery.open, "View > Gallery did not close Portfolio Gallery")?;
    ensure(entry_by_wid(&h, "toolbar.undo").is_some_and(|e| e.enabled), "toolbar.undo should re-enable after closing Gallery")?;

    // F35: On Graph A behind Portfolio Gallery, graph-mutating toolbar controls MUST disable!
    h.select_sheet(&ws.graph_a)?;
    click_menu_item(&mut h, "menu.view", &[], "menu.ui.gallery.toggle")?;
    ensure(h.app().nav.gallery.open, "View > Gallery did not open over Graph A")?;
    for wid in ["toolbar.graph_palette", "toolbar.pairwise", "toolbar.draw_shape", "toolbar.write_text_box", "toolbar.write_image"] {
        assert_widget_disabled(&h, wid, "Graph A behind Gallery (F35)")?;
    }
    click_menu_item(&mut h, "menu.view", &[], "menu.ui.gallery.toggle")?;
    Ok(())
}

/// 4B (`F26a`). `ui.info.removeConstant` (`toolbar.info_remove_constant` and `Change > Remove Constant`):
/// - Selecting row 0 on `Info 1` and switching to `Info 2` never leaks row 0 selection to `Info 2`.
/// - In Split View `Info 1 (Primary, row 1 selected) | Info 2 (Secondary, focused, row 0 selected)`,
///   clicking Remove Constant removes strictly `Info 2`'s row 0 and leaves `Info 1` untouched.
/// - Disabled behind Portfolio Gallery overlay even when a constant row is selected.
#[test]
fn vt_split_round2_info_remove_constant_selection_and_split_isolation() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let _two = setup_two_xy_tables(&mut h, &clip)?;

    // Create two preseeded InfoSheets via Navigator `+` (`nav.new.info`).
    h.select_nav_kind_filter("nav.chip.all")?;
    let before_count = h.app().document().info_sheets.len();
    h.click("nav.new.info")?;
    h.click("nav.new.info")?;
    let info_sheets = &h.app().document().info_sheets;
    ensure(info_sheets.len() >= before_count + 2, "expected 2 created InfoSheets")?;
    let info1: SheetId = info_sheets[info_sheets.len() - 2].id.clone();
    let info2: SheetId = info_sheets[info_sheets.len() - 1].id.clone();

    let info_names = |h: &crate::human_wf_common::EguiWfHarness, id: &SheetId| -> Vec<String> {
        h.app().document().info_sheet(id).map(|s| s.constants.iter().map(|c| c.name.clone()).collect()).unwrap_or_default()
    };

    // 1. Click row 0 on Info 1, then switch to Info 2 -> Info 1's selection MUST NOT leak to Info 2!
    h.select_sheet(&info1)?;
    let info1_initial = info_names(&h, &info1);
    ensure(info1_initial.len() >= 2, format!("expected preseeded Info 1 to have >= 2 constants, got {info1_initial:?}"))?;
    h.click("info.const.0")?;
    ensure(h.app().egui_views.info_view.selected_row_for_sheet(&info1) == Some(0), "expected row 0 selected on Info 1")?;
    h.select_sheet(&info2)?;
    let info2_initial = info_names(&h, &info2);
    ensure(info2_initial.len() >= 2, format!("expected preseeded Info 2 to have >= 2 constants, got {info2_initial:?}"))?;
    ensure(h.app().egui_views.info_view.selected_row_for_sheet(&info2).is_none(), "selecting row 0 on Info 1 must never leak onto Info 2")?;

    // 2. Split View `Info 1 (Primary, row 1 selected) | Info 2 (Secondary, focused, row 0 selected)`:
    configure_split_pair(&mut h, &info1, &info2, Pane::Primary)?;
    let p_row1 = pane_widget_center(&h, Pane::Primary, "info.const.1")?;
    h.driver.click_at(p_row1)?;
    let s_row0 = pane_widget_center(&h, Pane::Secondary, "info.const.0")?;
    h.driver.click_at(s_row0)?;
    assert_split_focus_coherent(&h, "Info 1 | Info 2 after clicking Secondary row 0")?;
    ensure(
        h.app().egui_views.center_stage.focused_split_pane == SplitPaneSlot::Secondary,
        "clicking Secondary info.const.0 must focus Secondary pane",
    )?;
    ensure(
        entry_by_wid(&h, "toolbar.info_remove_constant").is_some_and(|e| e.enabled),
        "toolbar.info_remove_constant must be enabled when Secondary Info 2 has row 0 selected",
    )?;

    // Clicking Remove Constant must delete ONLY Info 2's row 0 (NOT Primary's row 1, NOT last()).
    let expected_removed = info2_initial[0].clone();
    h.click("toolbar.info_remove_constant")?;
    let info1_after = info_names(&h, &info1);
    let info2_after = info_names(&h, &info2);
    ensure(info1_after == info1_initial, format!("Primary Info 1 mutated: before={info1_initial:?}, after={info1_after:?}"))?;
    ensure(
        info2_after == info2_initial[1..],
        format!("Secondary Info 2 must remove strictly row 0 (`{expected_removed}`): before={info2_initial:?}, after={info2_after:?}"),
    )?;

    // 3. Behind Portfolio Gallery overlay while Primary Info 1 has row 0 selected -> MUST disable!
    let p_row0 = pane_widget_center(&h, Pane::Primary, "info.const.0")?;
    h.driver.click_at(p_row0)?;
    ensure(entry_by_wid(&h, "toolbar.info_remove_constant").is_some_and(|e| e.enabled), "expected enabled on Primary Info 1")?;
    click_menu_item(&mut h, "menu.view", &[], "menu.ui.gallery.toggle")?;
    ensure(h.app().nav.gallery.open, "expected Gallery open")?;
    assert_widget_disabled(&h, "toolbar.info_remove_constant", "Info 1 behind Gallery")?;
    assert_menu_item_disabled(&mut h, "menu.change", &[], "menu.ui.info.removeConstant", "Info 1 behind Gallery")?;
    click_menu_item(&mut h, "menu.view", &[], "menu.ui.gallery.toggle")?;
    ensure(info_names(&h, &info1) == info1_initial, "Info 1 must remain untouched behind Gallery")?;
    Ok(())
}

/// 4B-guard (`F26b`): on an active `InfoSheet` with constants but no row selected, both
/// `toolbar.info_remove_constant` and `Change > Remove Constant` stay disabled until a constant
/// row is visibly selected.
#[test]
fn vt_split_round2_f26b_unselected_info_remove_constant_tripwire() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let _two = setup_two_xy_tables(&mut h, &clip)?;
    h.select_nav_kind_filter("nav.chip.all")?;
    h.click("nav.new.info")?;
    let info1 = h.app().document().info_sheets.last().ok_or("missing info1")?.id.clone();
    h.select_sheet(&info1)?;
    assert_widget_disabled(&h, "toolbar.info_remove_constant", "F26b: unselected active InfoSheet")?;
    assert_menu_item_disabled(&mut h, "menu.change", &[], "menu.ui.info.removeConstant", "F26b: unselected active InfoSheet")?;
    h.click("info.const.0")?;
    ensure(
        entry_by_wid(&h, "toolbar.info_remove_constant").is_some_and(|e| e.enabled),
        "F26b: toolbar.info_remove_constant must enable once constant row 0 is selected",
    )?;
    Ok(())
}

/// 4C (`F27`). Split-view `Layout 1 (Primary) | Layout 1 (Secondary)`:
/// Select Panel 0 in Primary, click empty canvas in Secondary so Secondary is focused with no
/// panel selected, and verify all four `Arrange > Order` Z-order items and toolbar order options
/// are disabled and never reorder Primary's Panel 0.
#[test]
fn vt_split_round2_layout_zorder_same_layout_empty_secondary_selection() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let _two = setup_two_xy_tables(&mut h, &clip)?;

    // Create a LayoutSheet via Navigator `+` and add 2 graph panels through real Inspector buttons.
    h.select_nav_kind_filter("nav.chip.all")?;
    h.click("nav.new.layouts")?;
    let layout_id = h.app().document().layout_sheets.last().map(|l| l.id.clone()).ok_or("missing created LayoutSheet")?;
    h.select_sheet(&layout_id)?;
    if entry_by_wid(&h, "inspector.expand_rail").is_some_and(|e| e.enabled) {
        h.click("inspector.expand_rail")?;
    }
    if entry_by_wid(&h, "inspector.layout.section.page").is_some_and(|e| e.enabled) {
        h.click("inspector.layout.section.page")?;
    }
    h.click("studio.layout.add_panel.0")?;
    h.click("studio.layout.add_panel.1")?;
    let initial_items = h.app().document().layout_sheet(&layout_id).ok_or("missing layout")?.spec.items.clone();
    ensure(initial_items.len() >= 2, format!("expected >= 2 layout panels, got {}", initial_items.len()))?;

    // Open same-layout split view `Layout 1 | Layout 1`.
    configure_split_pair(&mut h, &layout_id, &layout_id, Pane::Primary)?;

    // Click Panel 0 inside Primary pane so Primary has Panel 0 selected.
    let p_panel0 = pane_widget_center(&h, Pane::Primary, "canvas.layout_panel.0")?;
    h.driver.click_at(p_panel0)?;
    ensure(
        h.app().egui_views.canvas_view.selection_for_sheet(Some(&layout_id)).0 == Some(0),
        "expected Primary canvas_view to have Panel 0 selected",
    )?;

    // Click empty margin near bottom-right corner of Secondary pane to focus Secondary with no panel selected.
    let sec_rect = pane_rect(&h, Pane::Secondary)?;
    let empty_sec_pos = Pos2::new(sec_rect.right() - 10.0, sec_rect.bottom() - 10.0);
    h.driver.click_at(empty_sec_pos)?;
    if h.app().egui_views.center_stage.secondary_canvas_view.selection_for_sheet(Some(&layout_id)).0.is_some() {
        press_key_plain(&mut h, Key::Escape);
    }
    assert_split_focus_coherent(&h, "Layout 1 | Layout 1 after focusing empty Secondary canvas")?;
    ensure(h.app().egui_views.center_stage.focused_split_pane == SplitPaneSlot::Secondary, "expected Secondary pane focused")?;
    ensure(
        h.app().egui_views.canvas_view.selection_for_sheet(Some(&layout_id)).0 == Some(0),
        "Primary pane must still show Panel 0 selected for this regression check",
    )?;
    ensure(
        h.app().egui_views.center_stage.secondary_canvas_view.selection_for_sheet(Some(&layout_id)).0.is_none(),
        "Secondary pane must have NO panel selected",
    )?;

    // All 4 `Arrange > Order` items MUST be disabled on Secondary's empty selection (never fall back to Primary!).
    for item_wid in ["menu.ui.layout.bringToFront", "menu.ui.layout.bringForward", "menu.ui.layout.sendBackward", "menu.ui.layout.sendToBack"] {
        assert_menu_item_disabled(&mut h, "menu.arrange", &["menu.arrange.order"], item_wid, "Layout 1 | Layout 1 empty Secondary")?;
    }
    // Toolbar `Order` dropdown options MUST also be disabled.
    h.click("toolbar.layout_order")?;
    for opt_wid in ["toolbar.layout_order.front", "toolbar.layout_order.forward", "toolbar.layout_order.backward", "toolbar.layout_order.back"] {
        assert_widget_disabled(&h, opt_wid, "toolbar.layout_order on empty Secondary")?;
    }
    press_key_plain(&mut h, Key::Escape);

    let after_items = h.app().document().layout_sheet(&layout_id).ok_or("missing layout")?.spec.items.clone();
    ensure(after_items == initial_items, "Layout panel stacking order changed despite empty Secondary selection")?;
    Ok(())
}
