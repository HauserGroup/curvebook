//! Extended `HEAD` split-view `visible-target` guards covering newer R34.8 table-edit commands,
//! Paste Link / Paste Special / Command Palette non-table isolation, and a seeded deterministic
//! split-view state-machine fuzz checking every cell of every sheet after every step.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

use curvebook_doc::SheetId;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot;
use curvebook_ui_egui::interaction::KeyModifiers;
use egui::Key;

use crate::human_wf_common::{TestRes, ensure};

use super::{
    DocSnap, Pane, assert_no_data_changed, assert_only_cells_changed, assert_other_tables_unchanged, assert_split_focus_coherent,
    assign_split_pane_sheet, click_menu_item, click_menu_item_if_enabled, click_pane_body_center, click_pane_cell, click_pane_cell_mods,
    configure_split_pair, data_excluded, data_num, drag_pane_cells, entry_by_wid, new_split_harness, press_cmd_key, press_f6, press_key_plain,
    right_click_pane_widget, setup_full_split_workspace, start_pending_edit_in_pane, try_run_command_palette_cmd,
};

fn collect_check(failures: &mut Vec<String>, res: TestRes) {
    if let Err(err) = res {
        failures.push(err);
    }
}

fn finish_checks(failures: Vec<String>) -> TestRes {
    if failures.is_empty() { Ok(()) } else { Err(format!("{} violation(s):\n- {}", failures.len(), failures.join("\n- "))) }
}

/// 2E. Newer R34.8 table-edit commands in split view (`Table A | Table B`, `Table A | Results`,
/// `Table A | Graph`, `Table A | Info`, `Table A | Layout`):
/// - Verifies menus, toolbar `Paste Special` dropdown (`Paste Link`, `Paste with Options`,
///   `Paste Transpose`), and Command Palette (matched by exact `command_id`) NEVER mutate or open
///   a table-mutating wizard targeting unfocused `Table A` when a non-table pane is focused.
/// - Verifies focused & unfocused `Table B` R34.8 commands (`Reverse Rows`, `Sort Rows`,
///   `Paste Transpose`, `Fill Series`, `Delete Rows`, `Delete Columns`, column-header Sort) never
///   mutate `Table A`.
#[test]
fn vt_split_r34_8_commands_and_palette_non_table_isolation() -> TestRes {
    let (mut h, clip) = new_split_harness();
    let ws = setup_full_split_workspace(&mut h, &clip)?;
    let mut failures = Vec::new();

    // (a) Non-table pane focused while Table A sits in the unfocused pane with an active selection!
    for (label, companion_id) in [
        ("Table A | Results", ws.result_a.clone()),
        ("Table A | Graph", ws.graph_a.clone()),
        ("Table A | Info", ws.info_sheet.clone()),
        ("Table A | Layout", ws.layout_sheet.clone()),
    ] {
        configure_split_pair(&mut h, &ws.table_a, &companion_id, Pane::Primary)?;
        click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
        press_f6(&mut h, false);
        assert_split_focus_coherent(&h, &format!("{label}: after F6 to non-table pane"))?;

        let before = DocSnap::capture(h.app().document());
        clip.seed_text("901\t902\n903\t904");

        // Top menu items that mutate table values/structure MUST all be disabled on non-table panes!
        for (menu_wid, subs, item_wid) in [
            ("menu.edit", &["menu.edit.clear_delete"][..], "menu.ui.table.clear"),
            ("menu.edit", &["menu.edit.clear_delete"][..], "menu.ui.table.deleteRows"),
            ("menu.edit", &["menu.edit.clear_delete"][..], "menu.ui.table.deleteColumns"),
            ("menu.edit", &["menu.edit.sort_rows"][..], "menu.ui.table.sortRowsAsc"),
            ("menu.edit", &["menu.edit.sort_rows"][..], "menu.ui.table.sortRowsDesc"),
            ("menu.edit", &["menu.edit.sort_rows"][..], "menu.ui.table.reverseRows"),
            ("menu.edit", &["menu.edit.paste_special"][..], "menu.table.paste"),
            ("menu.edit", &["menu.edit.paste_special"][..], "menu.table.pasteTranspose"),
            ("menu.edit", &["menu.edit.paste_special"][..], "menu.table.pasteLink"),
            ("menu.edit", &["menu.edit.select"][..], "menu.ui.select.all"),
            ("menu.edit", &["menu.edit.select"][..], "menu.ui.select.row"),
            ("menu.edit", &["menu.edit.select"][..], "menu.ui.select.column"),
            ("menu.insert", &[][..], "menu.ui.table.fillSeries.open"),
            ("menu.insert", &[][..], "menu.ui.table.insertColumnOrRows.open"),
        ] {
            let clicked = click_menu_item_if_enabled(&mut h, menu_wid, subs, item_wid)?;
            if clicked {
                // Close any modal that opened so subsequent checks run cleanly.
                let modal_opened = !matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None)
                    || h.app().egui_views.app_modals.shell_action.is_some()
                    || h.app().grid.import.open;
                if modal_opened {
                    press_key_plain(&mut h, Key::Escape);
                }
                failures.push(format!(
                    "{label}: menu item `{item_wid}` was unexpectedly ENABLED while non-table pane was focused (opened_modal={modal_opened})"
                ));
            }
        }
        collect_check(&mut failures, assert_no_data_changed(h.app().document(), &before, &format!("{label}: top menus on non-table pane")));

        // Toolbar Paste Special dropdown (`toolbar.paste_special`): table-paste options MUST be disabled on non-table panes!
        if entry_by_wid(&h, "toolbar.paste_special").is_some_and(|e| e.enabled) {
            for opt_wid in ["toolbar.paste_special.paste", "toolbar.paste_special.transpose", "toolbar.paste_special.link"] {
                h.click("toolbar.paste_special")?;
                if entry_by_wid(&h, opt_wid).is_some_and(|e| e.enabled) {
                    h.click(opt_wid)?;
                    let import_target = h.app().grid.import.target_sheet_id.clone();
                    let opened_import = h.app().grid.import.open;
                    if opened_import {
                        press_key_plain(&mut h, Key::Escape);
                    }
                    failures.push(format!(
                        "{label}: toolbar Paste Special `{opt_wid}` was unexpectedly ENABLED on non-table pane (import_open={opened_import}, target={import_target:?})"
                    ));
                } else {
                    press_key_plain(&mut h, Key::Escape);
                }
            }
        }
        collect_check(
            &mut failures,
            assert_no_data_changed(h.app().document(), &before, &format!("{label}: toolbar.paste_special on non-table pane")),
        );

        // `Ctrl+A` followed by `Delete` / `Ctrl+E` while non-table pane is focused must never select/mutate Table A!
        press_cmd_key(&mut h, Key::A);
        press_key_plain(&mut h, Key::Delete);
        press_cmd_key(&mut h, Key::E);
        collect_check(
            &mut failures,
            assert_no_data_changed(h.app().document(), &before, &format!("{label}: Ctrl+A + Delete/Ctrl+E on non-table pane")),
        );

        // Command Palette (exact `command_id` match in Commands scope): table-mutating commands MUST be
        // disabled or refuse to mutate / open a wizard targeting unfocused Table A!
        for (query, cmd_id) in [
            ("Sort Rows Ascending", "ui.table.sortRowsAsc"),
            ("Sort Rows Descending", "ui.table.sortRowsDesc"),
            ("Reverse Row Order", "ui.table.reverseRows"),
            ("Delete Rows", "ui.table.deleteRows"),
            ("Delete Column", "ui.table.deleteColumns"),
            ("Paste Transpose", "table.pasteTranspose"),
            ("Fill Series", "ui.table.fillSeries.open"),
            ("Paste with Options", "table.paste"),
            ("Paste Link", "table.pasteLink"),
        ] {
            let ran = try_run_command_palette_cmd(&mut h, query, Some(cmd_id))?;
            let opened_modal = !matches!(h.app().canvas_dialogs.active_dialog, ActiveDialog::None)
                || h.app().egui_views.app_modals.shell_action.is_some()
                || h.app().grid.import.open;
            if opened_modal {
                let target = h.app().grid.import.target_sheet_id.clone();
                let dlg = format!(
                    "active_dialog={:?}, shell_action={}, import_open={}, import_target={target:?}",
                    h.app().canvas_dialogs.active_dialog,
                    h.app().egui_views.app_modals.shell_action.is_some(),
                    h.app().grid.import.open,
                );
                press_key_plain(&mut h, Key::Escape);
                failures.push(format!("{label}: Command Palette `{cmd_id}` (ran={ran}) opened table-mutating modal ({dlg}) on non-table pane!"));
            }
            collect_check(&mut failures, assert_no_data_changed(h.app().document(), &before, &format!("{label}: Command Palette `{cmd_id}`")));
        }
    }

    // (b) `Table A | Table B` with Secondary = Table B focused:
    // Verify Reverse Rows, Sort Rows Asc, Paste Transpose, Fill Series, Delete Rows, Delete Columns
    // act ONLY on Table B (Table A 100% untouched!).
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Secondary)?;
    click_pane_cell(&mut h, Pane::Secondary, 0, 0, 0)?;

    let total_rows_b = h.app().document().data_sheet(&ws.table_b).ok_or("missing B")?.archetype.row_count();
    let before_rev = DocSnap::capture(h.app().document());
    click_menu_item(&mut h, "menu.edit", &["menu.edit.sort_rows"], "menu.ui.table.reverseRows")?;
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(h.app().document(), &before_rev, &ws.table_b, "Edit > Reverse Rows on focused Table B"),
    );
    collect_check(
        &mut failures,
        ensure(
            data_num(h.app().document(), &ws.table_b, total_rows_b - 1, 0, 0) == Some(200.0),
            format!(
                "Reverse Rows must move Table B row 0 (200) to last row {}, got {:?}",
                total_rows_b - 1,
                data_num(h.app().document(), &ws.table_b, total_rows_b - 1, 0, 0)
            ),
        ),
    );

    // Reverse back so rows 0..=3 are restored at top before sorting/pasting.
    click_menu_item(&mut h, "menu.edit", &["menu.edit.sort_rows"], "menu.ui.table.reverseRows")?;
    let before_sort = DocSnap::capture(h.app().document());
    click_menu_item(&mut h, "menu.edit", &["menu.edit.sort_rows"], "menu.ui.table.sortRowsDesc")?;
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(h.app().document(), &before_sort, &ws.table_b, "Edit > Sort Rows Desc on focused Table B"),
    );
    collect_check(
        &mut failures,
        ensure(
            data_num(h.app().document(), &ws.table_b, 0, 0, 0) == Some(230.0),
            format!("Sort Rows Desc must move 230 to Table B row 0, got {:?}", data_num(h.app().document(), &ws.table_b, 0, 0, 0)),
        ),
    );

    // Paste Transpose via Edit > Paste Special > Paste Transpose into Table B(0,0).
    clip.seed_text("301\t302");
    click_pane_cell(&mut h, Pane::Secondary, 0, 0, 0)?;
    let before_pt = DocSnap::capture(h.app().document());
    click_menu_item(&mut h, "menu.edit", &["menu.edit.paste_special"], "menu.table.pasteTranspose")?;
    collect_check(
        &mut failures,
        assert_only_cells_changed(h.app().document(), &before_pt, &ws.table_b, &[(0, 0, 0), (1, 0, 0)], "Edit > Paste Transpose on focused Table B"),
    );

    // Fill Series via Insert > Fill Series… on focused Table B (must target Table B, never Table A!).
    click_pane_cell(&mut h, Pane::Secondary, 0, 2, 0)?;
    let before_fs = DocSnap::capture(h.app().document());
    click_menu_item(&mut h, "menu.insert", &[], "menu.ui.table.fillSeries.open")?;
    h.click("modal.ok")?;
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(h.app().document(), &before_fs, &ws.table_b, "Insert > Fill Series on focused Table B"),
    );

    // Delete Row via Edit > Clear / Delete > Delete Rows on focused Table B(3,0).
    click_pane_cell(&mut h, Pane::Secondary, 3, 0, 0)?;
    let rows_b_before = h.app().document().data_sheet(&ws.table_b).ok_or("missing B")?.archetype.row_count();
    let before_dr = DocSnap::capture(h.app().document());
    click_menu_item(&mut h, "menu.edit", &["menu.edit.clear_delete"], "menu.ui.table.deleteRows")?;
    collect_check(&mut failures, assert_other_tables_unchanged(h.app().document(), &before_dr, &ws.table_b, "Edit > Delete Rows on focused Table B"));
    collect_check(
        &mut failures,
        ensure(
            h.app().document().data_sheet(&ws.table_b).ok_or("missing B")?.archetype.row_count() == rows_b_before - 1,
            "Delete Rows must remove 1 row from Table B",
        ),
    );

    // Delete Column via Edit > Clear / Delete > Delete Columns on focused Table B col 2.
    click_pane_cell(&mut h, Pane::Secondary, 0, 2, 0)?;
    let cols_b_before = h.app().document().data_sheet(&ws.table_b).ok_or("missing B")?.archetype.column_count();
    let before_dc = DocSnap::capture(h.app().document());
    click_menu_item(&mut h, "menu.edit", &["menu.edit.clear_delete"], "menu.ui.table.deleteColumns")?;
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(h.app().document(), &before_dc, &ws.table_b, "Edit > Delete Columns on focused Table B"),
    );
    collect_check(
        &mut failures,
        ensure(
            h.app().document().data_sheet(&ws.table_b).ok_or("missing B")?.archetype.column_count() == cols_b_before - 1,
            "Delete Columns must remove 1 col from Table B",
        ),
    );

    // Edit > Select > Select All (and Ctrl+A) in focused Secondary Table B followed by Ctrl+E must toggle ONLY Table B!
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Secondary)?;
    click_pane_cell(&mut h, Pane::Secondary, 0, 0, 0)?;
    let before_sel_all = DocSnap::capture(h.app().document());
    click_menu_item(&mut h, "menu.edit", &["menu.edit.select"], "menu.ui.select.all")?;
    press_cmd_key(&mut h, Key::E);
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(h.app().document(), &before_sel_all, &ws.table_b, "Edit > Select All + Ctrl+E on focused Secondary Table B"),
    );
    // Restore exclusions on Table B cleanly.
    press_cmd_key(&mut h, Key::E);

    // Unfocused pane context menus: Reverse Rows & Column-header Sort Desc on UNFOCUSED Table B!
    configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;
    click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
    let before_unfoc_rev = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Secondary, "grid.cell.0.0.0")?;
    h.click("grid.ctx.reverse_rows")?;
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(h.app().document(), &before_unfoc_rev, &ws.table_b, "unfocused Pane 2 ctx Reverse Rows"),
    );

    click_pane_cell(&mut h, Pane::Primary, 0, 0, 0)?;
    let before_hdr_sort = DocSnap::capture(h.app().document());
    right_click_pane_widget(&mut h, Pane::Secondary, "grid.col_title.0")?;
    h.click("grid.col_hdr.sort_desc")?;
    collect_check(
        &mut failures,
        assert_other_tables_unchanged(h.app().document(), &before_hdr_sort, &ws.table_b, "unfocused Pane 2 col-header Sort Desc"),
    );

    finish_checks(failures)
}

/// Simple deterministic SplitMix64 PRNG for repeatable state-machine fuzzing.
struct Rng64(u64);

impl Rng64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 { 0 } else { (self.next_u64() as usize) % upper }
    }
}

/// 3A. Seeded deterministic split-view state-machine fuzz covering `F6`/`Shift+F6`, pane clicks,
/// reverse & multi-range selections, pending inline edits + interruptions, pane sheet switches,
/// and Paste/Clear/Exclude across `Table A`, `Table B`, `Results`, and `Graph` (excluding
/// `split.swap` and unfocused context-menu Paste, which are fuzzed in `vt_split_seeded_state_machine_fuzz`
/// so all 72 steps execute cleanly even before those two bugs are fixed).
#[test]
fn vt_split_seeded_focus_and_edit_fuzz() -> TestRes {
    for &seed in &[0xFACE_5EED_0001_u64, 0xFACE_5EED_0002_u64] {
        let mut rng = Rng64::new(seed);
        let (mut h, clip) = new_split_harness();
        let ws = setup_full_split_workspace(&mut h, &clip)?;
        let sheet_pool = [ws.table_a.clone(), ws.table_b.clone(), ws.result_a.clone(), ws.graph_a.clone()];

        configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;

        for step in 0..36usize {
            let tag = format!("focus-fuzz seed={seed:#x} step={step}");
            assert_split_focus_coherent(&h, &format!("{tag} (pre-step)"))?;

            let (prim_id, sec_id) = h.app().split.resolve_pane_sheets(h.app().document());
            let (Some(prim_id), Some(sec_id)) = (prim_id, sec_id) else {
                return Err(format!("{tag}: split pane sheet missing"));
            };
            let focused_pane = match h.app().egui_views.center_stage.focused_split_pane {
                SplitPaneSlot::Primary => Pane::Primary,
                SplitPaneSlot::Secondary => Pane::Secondary,
            };
            let unfocused_pane = match focused_pane {
                Pane::Primary => Pane::Secondary,
                Pane::Secondary => Pane::Primary,
            };
            let focused_id = if focused_pane == Pane::Primary { prim_id.clone() } else { sec_id.clone() };
            let unfocused_id = if focused_pane == Pane::Primary { sec_id.clone() } else { prim_id.clone() };
            let focused_is_data = h.app().document().data_sheet(&focused_id).is_some();
            let unfocused_is_data = h.app().document().data_sheet(&unfocused_id).is_some();

            let before = DocSnap::capture(h.app().document());
            match rng.range(10) {
                0 => {
                    press_f6(&mut h, focused_pane == Pane::Secondary);
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} F6 flip"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after F6 flip"))?;
                }
                1 => {
                    let target_pane = if rng.range(2) == 0 { Pane::Primary } else { Pane::Secondary };
                    let target_id = if target_pane == Pane::Primary { &prim_id } else { &sec_id };
                    if h.app().document().data_sheet(target_id).is_some() {
                        click_pane_cell(&mut h, target_pane, rng.range(4), rng.range(3), 0)?;
                    } else {
                        click_pane_body_center(&mut h, target_pane)?;
                    }
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} click pane"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after click pane"))?;
                }
                2 if focused_is_data => {
                    let r0 = rng.range(3);
                    let c0 = rng.range(2);
                    drag_pane_cells(&mut h, focused_pane, (r0 + 1, c0 + 1, 0), (r0, c0, 0))?;
                    let val = 1000 + step * 3;
                    clip.seed_text(format!("{val}"));
                    let snap = DocSnap::capture(h.app().document());
                    press_cmd_key(&mut h, Key::V);
                    assert_only_cells_changed(h.app().document(), &snap, &focused_id, &[(r0, c0, 0)], &format!("{tag} reverse-drag Ctrl+V"))?;
                }
                3 if focused_is_data => {
                    let r0 = rng.range(4);
                    let c0 = rng.range(3);
                    let r1 = (r0 + 2) % 4;
                    let c1 = (c0 + 1) % 3;
                    click_pane_cell(&mut h, focused_pane, r0, c0, 0)?;
                    click_pane_cell_mods(&mut h, focused_pane, r1, c1, 0, KeyModifiers { meta: true, ..Default::default() })?;
                    let snap = DocSnap::capture(h.app().document());
                    press_cmd_key(&mut h, Key::E);
                    assert_only_cells_changed(
                        h.app().document(),
                        &snap,
                        &focused_id,
                        &[(r0, c0, 0), (r1, c1, 0)],
                        &format!("{tag} multi-range Ctrl+E"),
                    )?;
                }
                4 if focused_is_data => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    let val = 2000 + step;
                    start_pending_edit_in_pane(&mut h, focused_pane, &format!("grid.cell.{r}.{c}.0"), &format!("{val}"))?;
                    press_f6(&mut h, focused_pane == Pane::Secondary);
                    assert_only_cells_changed(h.app().document(), &before, &focused_id, &[(r, c, 0)], &format!("{tag} pending edit + F6"))?;
                    ensure(data_num(h.app().document(), &focused_id, r, c, 0) == Some(val as f64), format!("{tag} pending edit + F6 lost {val}"))?;
                }
                5 if focused_is_data => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    let val = 3000 + step;
                    start_pending_edit_in_pane(&mut h, focused_pane, &format!("grid.cell.{r}.{c}.0"), &format!("{val}"))?;
                    if unfocused_is_data {
                        click_pane_cell(&mut h, unfocused_pane, rng.range(4), rng.range(3), 0)?;
                    } else {
                        click_pane_body_center(&mut h, unfocused_pane)?;
                    }
                    assert_only_cells_changed(
                        h.app().document(),
                        &before,
                        &focused_id,
                        &[(r, c, 0)],
                        &format!("{tag} pending edit + opposite click"),
                    )?;
                    ensure(
                        data_num(h.app().document(), &focused_id, r, c, 0) == Some(val as f64),
                        format!("{tag} pending edit + opposite click lost {val}"),
                    )?;
                }
                6 if focused_is_data => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    start_pending_edit_in_pane(&mut h, focused_pane, &format!("grid.cell.{r}.{c}.0"), "98765")?;
                    press_key_plain(&mut h, Key::Escape);
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} pending edit + Escape"))?;
                }
                7 if !focused_is_data => {
                    clip.seed_text("7777\t6666");
                    press_cmd_key(&mut h, Key::V);
                    press_cmd_key(&mut h, Key::X);
                    press_key_plain(&mut h, Key::Delete);
                    press_cmd_key(&mut h, Key::E);
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} shortcuts on non-table pane"))?;
                }
                8 if focused_is_data => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    click_pane_cell(&mut h, focused_pane, r, c, 0)?;
                    let snap = DocSnap::capture(h.app().document());
                    press_key_plain(&mut h, Key::Delete);
                    assert_only_cells_changed(h.app().document(), &snap, &focused_id, &[(r, c, 0)], &format!("{tag} Delete cell"))?;
                }
                9 => {
                    let next_sheet: &SheetId = &sheet_pool[rng.range(sheet_pool.len())];
                    assign_split_pane_sheet(&mut h, Pane::Secondary, next_sheet)?;
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} switch Secondary sheet"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after switch Secondary sheet"))?;
                }
                _ => {
                    press_f6(&mut h, focused_pane == Pane::Secondary);
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} fallback F6"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after fallback F6"))?;
                }
            }
        }
    }
    Ok(())
}

/// 3B. Full seeded deterministic split-view state-machine fuzz mixing ALL 12 operations including
/// `split.swap` and unfocused-pane context-menu Paste!
#[test]
fn vt_split_seeded_state_machine_fuzz() -> TestRes {
    for &seed in &[0xC0DE_5EED_0001_u64, 0xC0DE_5EED_0002_u64] {
        let mut rng = Rng64::new(seed);
        let (mut h, clip) = new_split_harness();
        let ws = setup_full_split_workspace(&mut h, &clip)?;
        let sheet_pool = [ws.table_a.clone(), ws.table_b.clone(), ws.result_a.clone(), ws.graph_a.clone()];

        configure_split_pair(&mut h, &ws.table_a, &ws.table_b, Pane::Primary)?;

        for step in 0..36usize {
            let tag = format!("seed={seed:#x} step={step}");
            assert_split_focus_coherent(&h, &format!("{tag} (pre-step)"))?;

            let (prim_id, sec_id) = h.app().split.resolve_pane_sheets(h.app().document());
            let (Some(prim_id), Some(sec_id)) = (prim_id, sec_id) else {
                return Err(format!("{tag}: split pane sheet missing"));
            };
            let focused_pane = match h.app().egui_views.center_stage.focused_split_pane {
                SplitPaneSlot::Primary => Pane::Primary,
                SplitPaneSlot::Secondary => Pane::Secondary,
            };
            let unfocused_pane = match focused_pane {
                Pane::Primary => Pane::Secondary,
                Pane::Secondary => Pane::Primary,
            };
            let focused_id = if focused_pane == Pane::Primary { prim_id.clone() } else { sec_id.clone() };
            let unfocused_id = if focused_pane == Pane::Primary { sec_id.clone() } else { prim_id.clone() };
            let focused_is_data = h.app().document().data_sheet(&focused_id).is_some();
            let unfocused_is_data = h.app().document().data_sheet(&unfocused_id).is_some();

            let before = DocSnap::capture(h.app().document());
            let action = rng.range(12);

            match action {
                0 => {
                    press_f6(&mut h, focused_pane == Pane::Secondary);
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} F6 flip"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after F6 flip"))?;
                }
                1 => {
                    let target_pane = if rng.range(2) == 0 { Pane::Primary } else { Pane::Secondary };
                    let target_id = if target_pane == Pane::Primary { &prim_id } else { &sec_id };
                    if h.app().document().data_sheet(target_id).is_some() {
                        click_pane_cell(&mut h, target_pane, rng.range(4), rng.range(3), 0)?;
                    } else {
                        click_pane_body_center(&mut h, target_pane)?;
                    }
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} click pane"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after click pane"))?;
                }
                2 if focused_is_data => {
                    let r0 = rng.range(3);
                    let r1 = r0 + 1;
                    let c0 = rng.range(2);
                    let c1 = c0 + 1;
                    drag_pane_cells(&mut h, focused_pane, (r1, c1, 0), (r0, c0, 0))?;
                    let val = 1000 + step * 3;
                    clip.seed_text(format!("{val}"));
                    let snap = DocSnap::capture(h.app().document());
                    press_cmd_key(&mut h, Key::V);
                    assert_only_cells_changed(
                        h.app().document(),
                        &snap,
                        &focused_id,
                        &[(r0, c0, 0)],
                        &format!("{tag} reverse-drag Ctrl+V must anchor at ({r0},{c0}) of {}", focused_id.as_str()),
                    )?;
                }
                3 if focused_is_data => {
                    let r0 = rng.range(4);
                    let c0 = rng.range(3);
                    let r1 = (r0 + 2) % 4;
                    let c1 = (c0 + 1) % 3;
                    click_pane_cell(&mut h, focused_pane, r0, c0, 0)?;
                    click_pane_cell_mods(&mut h, focused_pane, r1, c1, 0, KeyModifiers { meta: true, ..Default::default() })?;
                    let snap = DocSnap::capture(h.app().document());
                    let was0 = data_excluded(h.app().document(), &focused_id, r0, c0, 0);
                    press_cmd_key(&mut h, Key::E);
                    assert_only_cells_changed(
                        h.app().document(),
                        &snap,
                        &focused_id,
                        &[(r0, c0, 0), (r1, c1, 0)],
                        &format!("{tag} multi-range Ctrl+E"),
                    )?;
                    ensure(
                        data_excluded(h.app().document(), &focused_id, r0, c0, 0) == !was0,
                        format!("{tag} multi-range Ctrl+E did not toggle ({r0},{c0})"),
                    )?;
                }
                4 if focused_is_data => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    let val = 2000 + step;
                    start_pending_edit_in_pane(&mut h, focused_pane, &format!("grid.cell.{r}.{c}.0"), &format!("{val}"))?;
                    press_f6(&mut h, focused_pane == Pane::Secondary);
                    assert_only_cells_changed(h.app().document(), &before, &focused_id, &[(r, c, 0)], &format!("{tag} pending edit + F6"))?;
                    ensure(
                        data_num(h.app().document(), &focused_id, r, c, 0) == Some(val as f64),
                        format!("{tag} pending edit + F6 lost value {val} on ({r},{c})"),
                    )?;
                    ensure(
                        h.app().egui_views.column_grid.inline_edit.is_none()
                            && h.app().egui_views.center_stage.secondary_column_grid.inline_edit.is_none(),
                        format!("{tag} pending edit + F6 left editor open"),
                    )?;
                }
                5 if focused_is_data => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    let val = 3000 + step;
                    start_pending_edit_in_pane(&mut h, focused_pane, &format!("grid.cell.{r}.{c}.0"), &format!("{val}"))?;
                    if unfocused_is_data {
                        click_pane_cell(&mut h, unfocused_pane, rng.range(4), rng.range(3), 0)?;
                    } else {
                        click_pane_body_center(&mut h, unfocused_pane)?;
                    }
                    assert_only_cells_changed(
                        h.app().document(),
                        &before,
                        &focused_id,
                        &[(r, c, 0)],
                        &format!("{tag} pending edit + opposite pane click"),
                    )?;
                    ensure(
                        data_num(h.app().document(), &focused_id, r, c, 0) == Some(val as f64),
                        format!("{tag} pending edit + opposite pane click lost {val}"),
                    )?;
                }
                6 if focused_is_data => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    start_pending_edit_in_pane(&mut h, focused_pane, &format!("grid.cell.{r}.{c}.0"), "98765")?;
                    press_key_plain(&mut h, Key::Escape);
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} pending edit + Escape"))?;
                }
                7 if !focused_is_data => {
                    clip.seed_text("7777\t6666");
                    press_cmd_key(&mut h, Key::V);
                    press_cmd_key(&mut h, Key::X);
                    press_key_plain(&mut h, Key::Delete);
                    press_cmd_key(&mut h, Key::E);
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} shortcuts on non-table pane"))?;
                }
                8 if focused_is_data => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    click_pane_cell(&mut h, focused_pane, r, c, 0)?;
                    let snap = DocSnap::capture(h.app().document());
                    if rng.range(2) == 0 {
                        press_key_plain(&mut h, Key::Delete);
                    } else if entry_by_wid(&h, "toolbar.table_clear").is_some_and(|e| e.enabled) {
                        h.click("toolbar.table_clear")?;
                    }
                    assert_only_cells_changed(h.app().document(), &snap, &focused_id, &[(r, c, 0)], &format!("{tag} clear cell"))?;
                }
                9 => {
                    let next_sheet: &SheetId = &sheet_pool[rng.range(sheet_pool.len())];
                    assign_split_pane_sheet(&mut h, Pane::Secondary, next_sheet)?;
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} switch Secondary sheet"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after switch Secondary sheet"))?;
                }
                10 => {
                    h.click("split.swap")?;
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} split.swap"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after split.swap"))?;
                }
                11 if unfocused_is_data && unfocused_id != focused_id => {
                    let r = rng.range(4);
                    let c = rng.range(3);
                    let val = 4000 + step;
                    clip.seed_text(format!("{val}"));
                    right_click_pane_widget(&mut h, unfocused_pane, &format!("grid.cell.{r}.{c}.0"))?;
                    h.click("grid.ctx.paste")?;
                    assert_only_cells_changed(
                        h.app().document(),
                        &before,
                        &unfocused_id,
                        &[(r, c, 0)],
                        &format!("{tag} unfocused pane context-menu Paste"),
                    )?;
                }
                _ => {
                    press_f6(&mut h, focused_pane == Pane::Secondary);
                    assert_no_data_changed(h.app().document(), &before, &format!("{tag} fallback F6"))?;
                    assert_split_focus_coherent(&h, &format!("{tag} after fallback F6"))?;
                }
            }
        }
    }
    Ok(())
}
