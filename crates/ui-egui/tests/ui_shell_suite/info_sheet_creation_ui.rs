//! UI shell tests for Info sheet creation (`Insert › New Info Sheet`, Navigator `+`,
//! Navigator context menu) and the Info view **Paired Data Table** dropdown (`info.linkToDataSheet`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use crate::prelude::*;
use curvebook_doc::{STANDARD_INFO_KEYS, SheetId};
use curvebook_ui_egui::inspect::ScreenshotRegionTarget;
use curvebook_ui_egui::interaction::{KeyModifiers, PointerButton};
use curvebook_ui_egui::{CuratedMenuNode, RenderTargetSpec, curated_menu_bar, inspect_ui_tree};

type BoxRes = Result<(), Box<dyn std::error::Error>>;

#[test]
fn navigator_info_plus_enabled_with_zero_info_sheets_and_paired_table_dropdown_relinks() -> BoxRes {
    let mut app = UiApp::new();
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-1", "title": "Dose Assay", "kind": "xy", "cols": 1, "rows": 4, "auto_info": false, "auto_graph": false }),
    )?;
    assert!(app.document().info_sheets.is_empty(), "precondition: start with 0 info sheets");
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.sync_views();

    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);
    let plus = driver.frame_meta().find_by_widget_id("nav.new.info").ok_or("missing nav.new.info")?;
    assert!(plus.enabled, "nav.new.info must be enabled even when project has 0 info sheets");
    assert_eq!(plus.command_id.as_deref(), Some("info.create"));

    // Click Navigator `+` while unpaired DataSheet `ds-1` is active: creates & pairs Info sheet!
    driver.click_widget_id("nav.new.info")?;
    assert_eq!(driver.state().app.document().info_sheets.len(), 1);
    let info1_id = driver.state().app.document().info_sheets[0].id.clone();
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref(), Some(&info1_id));
    assert_eq!(driver.state().app.document().data_sheet(&SheetId::new("ds-1")).and_then(|d| d.info_sheet_id.as_ref()), Some(&info1_id));
    assert_eq!(driver.state().app.document().info_sheet(&info1_id).map(|i| i.constants.len()), Some(STANDARD_INFO_KEYS.len()));

    // Paired Data Table dropdown shows `Dose Assay`
    let dd1 = driver.frame_meta().find_by_widget_id("info.paired_data_table").ok_or("missing info.paired_data_table")?;
    assert!(dd1.enabled);
    assert_eq!(dd1.role, "combobox");
    assert!(!dd1.label.trim().is_empty());
    assert_eq!(dd1.command_id.as_deref(), Some("info.linkToDataSheet"));
    assert_eq!(dd1.value, Some(json!("Dose Assay")));

    // Audit ui_inspect + rendered AccessKit metadata on the newly created paired Info sheet
    let tree = inspect_ui_tree(&driver.state().app, None, true);
    assert_eq!(tree.active_sheet_id.as_deref(), Some(info1_id.as_str()));
    assert_eq!(tree.active_sheet_kind.as_deref(), Some("info"));
    assert!(
        tree.navigator_sheets.as_deref().unwrap_or(&[]).iter().any(|s| s.sheet_id == info1_id.as_str()),
        "ui_inspect navigator_sheets must include newly created InfoSheet"
    );
    assert!(
        tree.menus
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|m| m.menu_key == "menu.insert" && m.items.iter().any(|it| it.command_id.as_deref() == Some("ui.info.create") && it.enabled)),
        "ui_inspect Insert menu must expose enabled ui.info.create"
    );
    if let Ok(path) = std::env::var("CURVEBOOK_CAPTURE_INFO_SHOT") {
        let out_path = PathBuf::from(path);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let spec = RenderTargetSpec { width_px: 1440, height_px: 900, dpi: 96 };
        let (png, _, _) = driver.state_mut().app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(&out_path, png)?;
    }

    // Click Navigator `+` again while Info sheet is active: creates a second standalone Info sheet!
    driver.click_widget_id("nav.new.info")?;
    assert_eq!(driver.state().app.document().info_sheets.len(), 2);
    let info2_id = driver.state().app.document().info_sheets[1].id.clone();
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref(), Some(&info2_id));
    let dd2 = driver.frame_meta().find_by_widget_id("info.paired_data_table").ok_or("missing info.paired_data_table on info2")?;
    assert_eq!(dd2.value, Some(json!("None (Standalone)")));

    // Re-pair `ds-1` to `info2_id` using the Paired Data Table dropdown!
    driver.click_widget_id("info.paired_data_table")?;
    driver.click_widget_id("info.paired_table.opt.0")?;
    assert_eq!(driver.state().app.document().data_sheet(&SheetId::new("ds-1")).and_then(|d| d.info_sheet_id.as_ref()), Some(&info2_id));
    assert!(driver.state().app.document().info_sheet(&info1_id).is_some_and(|i| i.linked_data_sheets.is_empty()));
    assert!(driver.state().app.document().info_sheet(&info2_id).is_some_and(|i| i.linked_data_sheets == vec![SheetId::new("ds-1")]));

    // Unpair via "None (Standalone)" option!
    driver.click_widget_id("info.paired_data_table")?;
    driver.click_widget_id("info.paired_table.opt.none")?;
    assert_eq!(driver.state().app.document().data_sheet(&SheetId::new("ds-1")).and_then(|d| d.info_sheet_id.as_ref()), None);
    assert!(driver.state().app.document().info_sheet(&info2_id).is_some_and(|i| i.linked_data_sheets.is_empty()));

    Ok(())
}

#[test]
fn insert_menu_and_navigator_info_context_menu_create_info_sheets() -> BoxRes {
    // 1. Insert menu exposes `ui.info.create` ("New Info Sheet") enabled even on an empty project.
    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;
    let insert_sec = curated_menu_bar(&app).into_iter().find(|s| s.menu_key == "menu.insert").ok_or("missing menu.insert")?;
    let info_item = insert_sec
        .nodes
        .iter()
        .find_map(|n| match n {
            CuratedMenuNode::Action(tip) if tip.command_id == "ui.info.create" => Some(tip),
            _ => None,
        })
        .ok_or("Insert menu must contain ui.info.create")?;
    assert!(info_item.enabled, "Insert › New Info Sheet must be enabled on empty project");
    assert_eq!(info_item.localized_label, "New Info Sheet");

    // 2. Seed one InfoSheet and open Navigator context menu on it: must show `nav.ctx.new_info`!
    app.execute_command("info.create", json!({ "sheet_id": "info-1", "title": "Protocol A" }))?;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.sync_views();

    let mut driver = ShellFixture::driver_at(app, 1280.0, 800.0);
    let row = driver.frame_meta().find_by_widget_id("nav.sheet.info-1").ok_or("missing nav.sheet.info-1")?;
    driver.click_at_button(row.clipped_rect.center(), PointerButton::Secondary, KeyModifiers::default())?;
    let ctx_new = driver.frame_meta().find_by_widget_id("nav.ctx.new_info").ok_or("missing nav.ctx.new_info in Info sheet context menu")?;
    assert!(ctx_new.enabled);
    assert_eq!(ctx_new.command_id.as_deref(), Some("info.create"));

    driver.click_widget_id("nav.ctx.new_info")?;
    assert_eq!(driver.state().app.document().info_sheets.len(), 2, "clicking nav.ctx.new_info must create a second InfoSheet");
    Ok(())
}
