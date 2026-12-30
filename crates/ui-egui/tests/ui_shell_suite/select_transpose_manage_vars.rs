#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! End-to-end UI shell tests for `Edit › Select ▸`, `Edit › Paste Transpose` header-title
//! propagation, and `Manage Variables` `(blank)` row + unique-level count footer.

use curvebook_ui_egui::egui_shell::command_palette::filter_palette_commands;
use curvebook_ui_egui::egui_shell::inspect_bridge::build_ui_tree_snapshot_from_egui;
use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
use curvebook_ui_egui::menus::command_tooltip;
use egui::{PointerButton, RawInput, ViewportId, ViewportInfo};

use crate::prelude::*;

fn capture_dir() -> Option<PathBuf> {
    std::env::var_os("CB_CAPTURE_R348_GRID_DIR").map(PathBuf::from)
}

fn capture_open_edit_select_menu_png(app: UiApp, path: &Path) -> TestRes {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_fonts(build_driver_font_definitions());
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    tokens.apply_theme_to_ctx(&ctx);
    ctx.all_styles_mut(|style| {
        style.visuals.text_cursor.blink = false;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.animation_time = 0.0;
    });
    let mut rasterizer = EguiSoftwareRasterizer::new();
    let mut app = app;
    let mut views = EguiShellViewState::default();
    let mut meta = FrameInspectMeta::new();
    let mut time_sec = 0.0_f64;
    let mut last_out: Option<egui::FullOutput> = None;
    let mut step = |events: Vec<Event>, meta: &mut FrameInspectMeta| {
        if let Some(mut prev) = last_out.take() {
            rasterizer.consume_textures_set(&mut prev.textures_delta);
            rasterizer.consume_textures_free(&mut prev.textures_delta);
        }
        time_sec += 1.0 / 60.0;
        let raw_input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            time: Some(time_sec),
            events,
            viewports: [(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })].into_iter().collect(),
            ..Default::default()
        };
        let mut intents = PendingUiIntents::default();
        let out = ctx.run_ui(raw_input, |ui| {
            let _ = render_egui_shell_frame(ui, &app, &mut views, meta, &mut intents);
        });
        if !intents.is_empty() {
            let _ = intents.commit_all_if_settled(&mut app, false);
        }
        last_out = Some(out);
    };
    step(Vec::new(), &mut meta);
    step(Vec::new(), &mut meta);
    let edit_pos = meta.find_by_widget_id("menu.edit").ok_or("capture missing menu.edit")?.clipped_rect.center();
    step(
        vec![
            Event::PointerMoved(edit_pos),
            Event::PointerButton { pos: edit_pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            Event::PointerButton { pos: edit_pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ],
        &mut meta,
    );
    step(Vec::new(), &mut meta);
    let sel_pos = meta.find_by_widget_id("menu.edit.select").ok_or("capture missing menu.edit.select")?.clipped_rect.center();
    step(vec![Event::PointerMoved(sel_pos)], &mut meta);
    step(Vec::new(), &mut meta);
    step(Vec::new(), &mut meta);
    let mut out = last_out.take().ok_or("no frame output")?;
    let (png, _, _) = rasterizer
        .render_egui_screenshot_png(
            &ctx,
            &mut out,
            RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 },
            ScreenshotRegionTarget::FullWindow,
            EguiScreenshotRegions::default(),
            tokens.surface_bg,
        )
        .map_err(err_str)?;
    std::fs::write(path, png).map_err(err_str)
}

#[test]
fn edit_select_submenu_all_five_actions_disabled_reasons_and_accesskit() -> TestRes {
    let mut doc = ProjectDocument::new("Select Submenu").map_err(err_str)?;

    // 1. Column table with 0 excluded cells.
    let mut col_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).map_err(err_str)?;
    for (c, ds) in col_tbl.data_sets.iter_mut().enumerate() {
        for r in 0..4 {
            ds.cells[r][0] = Cell::number(((c + 1) * 10 + r) as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-col", "Column Data", TableArchetype::Column(col_tbl)).map_err(err_str)?).map_err(err_str)?;

    // 2. XY table with 2 excluded data cells at (0, 0, 0) and (2, 1, 0).
    let mut xy_tbl = XyTable::new(SubcolumnMode::Single, 2, 4).map_err(err_str)?;
    xy_tbl.x_title = String::from("Dose");
    xy_tbl.data_sets[0].title = String::from("Control");
    xy_tbl.data_sets[1].title = String::from("Treated");
    for r in 0..4 {
        xy_tbl.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_tbl.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        xy_tbl.data_sets[1].cells[r][0] = Cell::number(20.0 + r as f64);
    }
    xy_tbl.data_sets[0].cells[0][0].excluded = true;
    xy_tbl.data_sets[1].cells[2][0].excluded = true;
    doc.add_data_sheet(DataSheet::new("ds-xy", "XY Data", TableArchetype::Xy(xy_tbl)).map_err(err_str)?).map_err(err_str)?;

    doc.select_in_navigator(&SheetId::new("ds-col")).map_err(err_str)?;
    let mut app = new_shell_app(doc);
    app.host_draws_menu_bar = false;

    // Verify shortcut alignment on Select Row / Select Column tooltips.
    let row_tip = command_tooltip(&app, "ui.select.row").ok_or("missing ui.select.row tooltip")?;
    let col_tip = command_tooltip(&app, "ui.select.column").ok_or("missing ui.select.column tooltip")?;
    assert_eq!(row_tip.shortcut, "Shift+Space");
    assert_eq!(col_tip.shortcut, if cfg!(target_os = "macos") { "Ctrl+Alt+Space" } else { "Ctrl+Space" });

    // Verify Command Palette surfaces all 5 commands.
    let palette_hits: Vec<&str> = filter_palette_commands(&app, "select", 64).into_iter().map(|r| r.id).collect();
    for id in ["ui.select.all", "ui.select.row", "ui.select.column", "ui.select.xColumn", "ui.select.excludedCells"] {
        assert!(palette_hits.contains(&id), "command palette missing `{id}`; hits={palette_hits:?}");
    }

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    let col_sid = SheetId::new("ds-col");

    // Open Edit > Select submenu on Column sheet (no X column, 0 excluded cells).
    driver.click_widget_id("menu.edit")?;
    driver.hover_widget_id("menu.edit.select")?;
    let x_entry = driver.frame_meta().find_by_widget_id("menu.ui.select.xColumn").ok_or("missing menu.ui.select.xColumn")?.clone();
    assert!(!x_entry.enabled, "Select X Column must be disabled on Column table");
    assert!(
        x_entry.disabled_reason.as_deref().is_some_and(|r| r.contains("XY") && r.contains("Survival")),
        "expected XY/Survival disabled_reason, got {:?}",
        x_entry.disabled_reason
    );
    let excl_entry = driver.frame_meta().find_by_widget_id("menu.ui.select.excludedCells").ok_or("missing menu.ui.select.excludedCells")?.clone();
    assert!(!excl_entry.enabled, "Select Excluded Cells must be disabled when 0 cells are excluded");
    assert!(
        excl_entry.disabled_reason.as_deref().is_some_and(|r| r.to_lowercase().contains("excluded")),
        "expected excluded disabled_reason, got {:?}",
        excl_entry.disabled_reason
    );

    // Inspect AccessKit + ui.inspect for disabled_reason parity (I5.9 / §9.1).
    let snap_col = build_ui_tree_snapshot_from_egui(
        &driver.state().app,
        driver.frame_meta(),
        driver.accesskit_tree(),
        None,
        true,
        ViewportMetrics::new(1280.0, 800.0, 1.0),
    );
    let x_snap = snap_col.find_widget("menu.ui.select.xColumn").ok_or("missing xColumn in ui.inspect")?;
    assert!(!x_snap.enabled && x_snap.disabled_reason.is_some());
    let excl_snap = snap_col.find_widget("menu.ui.select.excludedCells").ok_or("missing excludedCells in ui.inspect")?;
    assert!(!excl_snap.enabled && excl_snap.disabled_reason.is_some());

    // Select All via menu.
    driver.click_widget_id("menu.ui.select.all")?;
    let bounds_all = driver.state().app.grid.selection_bounds_for_sheet(&col_sid).ok_or("expected selection after Select All")?;
    assert_eq!(bounds_all, (GridCellCoord::new(0, 0, 0), GridCellCoord::new(3, 2, 0)));

    // Select Row on active cell (1, 1, 0).
    driver.click_widget_id("grid.cell.1.1.0")?;
    driver.click_widget_id("menu.edit")?;
    driver.hover_widget_id("menu.edit.select")?;
    driver.click_widget_id("menu.ui.select.row")?;
    let bounds_row = driver.state().app.grid.selection_bounds_for_sheet(&col_sid).ok_or("expected selection after Select Row")?;
    assert_eq!(bounds_row, (GridCellCoord::new(1, 0, 0), GridCellCoord::new(1, 2, 0)));

    // Select Column on active cell (2, 1, 0).
    driver.click_widget_id("grid.cell.2.1.0")?;
    driver.click_widget_id("menu.edit")?;
    driver.hover_widget_id("menu.edit.select")?;
    driver.click_widget_id("menu.ui.select.column")?;
    let bounds_col = driver.state().app.grid.selection_bounds_for_sheet(&col_sid).ok_or("expected selection after Select Column")?;
    assert_eq!(bounds_col, (GridCellCoord::new(0, 1, 0), GridCellCoord::new(3, 1, 0)));

    // Switch to XY sheet (has X column and 2 excluded cells).
    driver.click_widget_id("nav.sheet.ds-xy")?;
    let xy_sid = SheetId::new("ds-xy");
    driver.click_widget_id("menu.edit")?;
    driver.hover_widget_id("menu.edit.select")?;
    assert!(widget_enabled(&driver, "menu.ui.select.xColumn")?);
    assert!(widget_enabled(&driver, "menu.ui.select.excludedCells")?);

    // Optional screenshot capture of open Edit > Select submenu on XY sheet.
    if let Some(dir) = capture_dir() {
        std::fs::create_dir_all(&dir).map_err(err_str)?;
        capture_open_edit_select_menu_png(driver.state().app.clone(), &dir.join("edit-select-submenu.png"))?;
    }

    // Click Select X Column -> full X column selected.
    driver.click_widget_id("menu.ui.select.xColumn")?;
    assert_eq!(driver.state().app.grid.active_x_range_for_sheet(&xy_sid), Some(((0, 0), (3, 0))));

    // Click Select Excluded Cells -> discontiguous selection of exactly (0,0,0) and (2,1,0).
    driver.click_widget_id("menu.edit")?;
    driver.hover_widget_id("menu.edit.select")?;
    driver.click_widget_id("menu.ui.select.excludedCells")?;
    let selected_excl = driver.state().app.grid.selected_coords_for_sheet(&xy_sid);
    assert_eq!(selected_excl, &[GridCellCoord::new(0, 0, 0), GridCellCoord::new(2, 1, 0)]);

    // Direct `--control` routing via `dispatch_ui_command` works for all 5 actions.
    let mut ctrl_app = driver.state().app.clone();
    let res_all = dispatch_ui_command(&mut ctrl_app, "ui.select.all", &json!({})).map_err(err_str)?.ok_or("ui.select.all")?;
    assert_eq!(res_all["selected_count"], json!(8));
    let res_row = dispatch_ui_command(&mut ctrl_app, "ui.select.row", &json!({ "row": 2 })).map_err(err_str)?.ok_or("ui.select.row")?;
    assert_eq!(res_row["row"], json!(2));
    let res_col = dispatch_ui_command(&mut ctrl_app, "ui.select.column", &json!({ "col": 1 })).map_err(err_str)?.ok_or("ui.select.column")?;
    assert_eq!(res_col["col"], json!(1));
    let res_x = dispatch_ui_command(&mut ctrl_app, "ui.select.xColumn", &json!({})).map_err(err_str)?.ok_or("ui.select.xColumn")?;
    assert_eq!(res_x["x_column"], json!(true));
    let res_ex = dispatch_ui_command(&mut ctrl_app, "ui.select.excludedCells", &json!({})).map_err(err_str)?.ok_or("ui.select.excludedCells")?;
    assert_eq!(res_ex["selected_count"], json!(2));
    Ok(())
}

#[test]
fn paste_transpose_propagates_lab_headers_at_row_zero_and_leaves_numeric_or_offset_untouched() -> TestRes {
    let mut doc = ProjectDocument::new("Paste Transpose Headers").map_err(err_str)?;
    let pt_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 5).map_err(err_str)?;
    doc.add_data_sheet(DataSheet::new("ds-pt", "Lab Table", TableArchetype::Column(pt_col)).map_err(err_str)?).map_err(err_str)?;
    doc.select_in_navigator(&SheetId::new("ds-pt")).map_err(err_str)?;
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    let mut app = new_shell_app(doc);
    app.host_draws_menu_bar = false;
    app.set_clipboard_adapter(clip.clone());
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));

    // 1. Row-oriented lab table pasted at (0, 0, 0) propagates headers and transposes values.
    clip.seed_text("Control\t1.2\t1.4\nDrug\t3.1\t3.5");
    click_seq(&mut driver, &["grid.cell.0.0.0", "menu.edit", "menu.edit.paste_special"])?;
    driver.click_widget_id("menu.table.pasteTranspose")?;
    {
        let sheet = data_sheet(&driver.state().app, "ds-pt")?;
        assert_eq!(sheet.archetype.column_title(0), Some("Control"));
        assert_eq!(sheet.archetype.column_title(1), Some("Drug"));
        assert_eq!(cell_number(sheet, 0, 0), Some(1.2));
        assert_eq!(cell_number(sheet, 1, 0), Some(1.4));
        assert_eq!(cell_number(sheet, 0, 1), Some(3.1));
        assert_eq!(cell_number(sheet, 1, 1), Some(3.5));
    }

    // Undo restores both column titles and cell values cleanly.
    driver.press_egui_key(Key::Z, cmd_modifiers());
    {
        let sheet = data_sheet(&driver.state().app, "ds-pt")?;
        assert_eq!(sheet.archetype.column_title(0), Some("A"));
        assert_eq!(sheet.archetype.column_title(1), Some("B"));
        assert!(cell_is_empty(sheet, 0, 0) && cell_is_empty(sheet, 0, 1));
    }

    // 2. Pasting the exact same lab table at anchor.row == 1 does NOT overwrite column titles.
    click_seq(&mut driver, &["grid.cell.1.0.0", "menu.edit", "menu.edit.paste_special"])?;
    driver.click_widget_id("menu.table.pasteTranspose")?;
    {
        let sheet = data_sheet(&driver.state().app, "ds-pt")?;
        assert_eq!(sheet.archetype.column_title(0), Some("A"));
        assert_eq!(sheet.archetype.column_title(1), Some("B"));
        assert_eq!(sheet.cell(CellCoord::new(1, 0, 0)), Some(&Cell::text("Control")));
        assert_eq!(sheet.cell(CellCoord::new(1, 1, 0)), Some(&Cell::text("Drug")));
        assert_eq!(cell_number(sheet, 2, 0), Some(1.2));
        assert_eq!(cell_number(sheet, 2, 1), Some(3.1));
    }
    driver.press_egui_key(Key::Z, cmd_modifiers());

    // 3. All-numeric transpose at (0, 0, 0) leaves column titles untouched.
    clip.seed_text("10\t20\n30\t40");
    click_seq(&mut driver, &["grid.cell.0.0.0", "menu.edit", "menu.edit.paste_special"])?;
    driver.click_widget_id("menu.table.pasteTranspose")?;
    {
        let sheet = data_sheet(&driver.state().app, "ds-pt")?;
        assert_eq!(sheet.archetype.column_title(0), Some("A"));
        assert_eq!(sheet.archetype.column_title(1), Some("B"));
        assert_eq!(cell_number(sheet, 0, 0), Some(10.0));
        assert_eq!(cell_number(sheet, 0, 1), Some(30.0));
        assert_eq!(cell_number(sheet, 1, 0), Some(20.0));
        assert_eq!(cell_number(sheet, 1, 1), Some(40.0));
    }
    driver.press_egui_key(Key::Z, cmd_modifiers());

    // 4. Excluded number `45.6*` in column 0 is NOT promoted to a header.
    clip.seed_text("45.6*\t1.2\n3.1\t3.5");
    click_seq(&mut driver, &["grid.cell.0.0.0", "menu.edit", "menu.edit.paste_special"])?;
    driver.click_widget_id("menu.table.pasteTranspose")?;
    {
        let sheet = data_sheet(&driver.state().app, "ds-pt")?;
        assert_eq!(sheet.archetype.column_title(0), Some("A"));
        let c00 = sheet.cell(CellCoord::new(0, 0, 0)).ok_or("missing (0,0)")?;
        assert!(c00.excluded && c00.value.finite_f64() == Some(45.6), "expected excluded 45.6, got {c00:?}");
    }
    driver.press_egui_key(Key::Z, cmd_modifiers());

    // 5. German comma-decimal locale with semicolon delimiter promotes headers and parses comma decimals.
    let _ = driver.state_mut().app.set_locale("de");
    driver.run_settled();
    clip.seed_text("Kontrolle;1,2;1,4\nWirkstoff;3,1;3,5");
    click_seq(&mut driver, &["grid.cell.0.0.0", "menu.edit", "menu.edit.paste_special"])?;
    driver.click_widget_id("menu.table.pasteTranspose")?;
    {
        let sheet = data_sheet(&driver.state().app, "ds-pt")?;
        assert_eq!(sheet.archetype.column_title(0), Some("Kontrolle"));
        assert_eq!(sheet.archetype.column_title(1), Some("Wirkstoff"));
        assert_eq!(cell_number(sheet, 0, 0), Some(1.2));
        assert_eq!(cell_number(sheet, 1, 0), Some(1.4));
        assert_eq!(cell_number(sheet, 0, 1), Some(3.1));
        assert_eq!(cell_number(sheet, 1, 1), Some(3.5));
    }
    Ok(())
}

#[test]
fn manage_variables_blank_row_and_unique_level_footer_with_accesskit() -> TestRes {
    let mut mv = MultipleVariablesTable::new(3, 6).map_err(err_str)?;
    mv.variables[0].title = String::from("Treatment");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[0].cells =
        vec![Cell::text("Vehicle"), Cell::text("LowDose"), Cell::empty(), Cell::text("HighDose"), Cell::text("Vehicle"), Cell::empty()].into();
    mv.variables[1].title = String::from("Cohort");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[1].cells =
        vec![Cell::text("Alpha"), Cell::text("Beta"), Cell::text("Alpha"), Cell::text("Beta"), Cell::text("Alpha"), Cell::text("Beta")].into();
    mv.variables[2].title = String::from("Response");
    mv.variables[2].lock_role(VariableRole::Continuous);
    mv.variables[2].cells =
        vec![Cell::number(12.0), Cell::number(18.5), Cell::number(14.0), Cell::number(29.0), Cell::number(11.5), Cell::number(24.0)].into();

    let mut doc = ProjectDocument::new("Manage Variables Blanks").map_err(err_str)?;
    let sid = SheetId::new("mv-blanks");
    doc.add_data_sheet(DataSheet::new(sid.clone(), "MV Blanks", TableArchetype::MultipleVariables(mv)).map_err(err_str)?).map_err(err_str)?;
    doc.select_in_navigator(&sid).map_err(err_str)?;

    let mut app = new_shell_app(doc);
    app.host_draws_menu_bar = false;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));

    // Open Manage Variables modal on column 0 (Treatment: 3 unique levels, 2 blank).
    driver.click_widget_id("mv_formula.role_badge.0")?;
    driver.click_widget_id("mv_formula.role_manage.0")?;

    let blank_row = driver.frame_meta().find_by_widget_id("mv_formula.vars.level_blank").ok_or("missing mv_formula.vars.level_blank")?.clone();
    assert_eq!(blank_row.role, "label", "(blank) row must be a quiet non-interactive label");
    assert!(blank_row.label.contains("(blank)") && blank_row.label.contains("2 blank"), "unexpected blank row label: {}", blank_row.label);
    // Non-reorderable: only indices 0, 1, 2 have Up/Dn/Pin Ref; index 3 must NOT exist.
    assert!(has_widget(&driver, "mv_formula.vars.level_ref.2"));
    assert!(!has_widget(&driver, "mv_formula.vars.level_ref.3"));
    assert!(!has_widget(&driver, "mv_formula.vars.level_up.3"));
    assert!(!has_widget(&driver, "mv_formula.vars.level_dn.3"));

    let footer = driver.frame_meta().find_by_widget_id("mv_formula.vars.levels_footer").ok_or("missing mv_formula.vars.levels_footer")?.clone();
    assert_eq!(footer.role, "label");
    assert_eq!(footer.label, "3 unique levels · 2 blank");

    // Verify ui.inspect + AccessKit tree expose both widgets cleanly (§9.1).
    let ak_tree = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
    let ak_labels: Vec<&str> = ak_tree.nodes.iter().filter_map(|(_, n)| accesskit_accessible_name(n)).collect();
    assert!(ak_labels.iter().any(|l| l.contains("(blank)") && l.contains("2 blank")), "AccessKit missing blank row label: {ak_labels:?}");
    assert!(ak_labels.contains(&"3 unique levels · 2 blank"), "AccessKit missing footer label: {ak_labels:?}");

    let snap = build_ui_tree_snapshot_from_egui(
        &driver.state().app,
        driver.frame_meta(),
        driver.accesskit_tree(),
        None,
        true,
        ViewportMetrics::new(1280.0, 800.0, 1.0),
    );
    assert!(snap.find_widget("mv_formula.vars.level_blank").is_some(), "ui.inspect missing level_blank");
    assert!(snap.find_widget("mv_formula.vars.levels_footer").is_some(), "ui.inspect missing levels_footer");

    if let Some(dir) = capture_dir() {
        std::fs::create_dir_all(&dir).map_err(err_str)?;
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
            .map_err(err_str)?;
        std::fs::write(dir.join("manage-vars-blank-footer.png"), png).map_err(err_str)?;
    }

    // Switch to Cohort (2 unique levels, 0 blank): (blank) row disappears and footer omits blank count.
    driver.click_widget_id("mv_formula.vars.col.1")?;
    assert!(!has_widget(&driver, "mv_formula.vars.level_blank"), "(blank) row must be hidden when blank_count == 0");
    let footer_no_blank = driver.frame_meta().find_by_widget_id("mv_formula.vars.levels_footer").ok_or("missing levels_footer on Cohort")?.clone();
    assert_eq!(footer_no_blank.label, "2 unique levels");

    // Switch back to Treatment in German locale: localized `(leer)` and `3 eindeutige Stufen · 2 leer`.
    let _ = driver.state_mut().app.set_locale("de");
    driver.run_settled();
    driver.click_widget_id("mv_formula.vars.col.0")?;
    let de_blank = driver.frame_meta().find_by_widget_id("mv_formula.vars.level_blank").ok_or("missing German level_blank")?.clone();
    assert!(de_blank.label.contains("(leer)") && de_blank.label.contains("2 leer"), "unexpected German blank label: {}", de_blank.label);
    let de_footer = driver.frame_meta().find_by_widget_id("mv_formula.vars.levels_footer").ok_or("missing German levels_footer")?.clone();
    assert_eq!(de_footer.label, "3 eindeutige Stufen · 2 leer");
    Ok(())
}
