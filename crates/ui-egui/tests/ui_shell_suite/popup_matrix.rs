//! Cross-viewport (`640×420`, `1280×800`) and `de`-locale popup geometry & two-frame stability
//! matrix across all 10 migrated dropdown, overflow, and context menus (`R20.16`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook_doc::{ResultCell, ResultTab, ResultTabKind, SheetId};
use curvebook_engine::Session;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::egui_shell::driver::{EguiHumanPathDriver, check_popup_two_frame_stability};
use curvebook_ui_egui::inspect::ZLayer;
use curvebook_ui_egui::interaction::{KeyModifiers, PointerButton};
use egui::{Key, Modifiers, pos2};
use serde_json::json;

use crate::common::{ShellFixture, ShellTestState, select_sheet_and_settle, widget_center};

fn build_popup_matrix_app() -> UiApp {
    let mut app = ShellFixture::rich_workspace_app();
    // Replace `ds-mv` with explicit variable roles required by the MV popup cases.
    let _ = app.execute_command("sheet.delete", json!({ "sheet_id": "ds-mv" }));
    app.execute_command(
        "sheet.createData",
        json!({
            "sheet_id": "ds-mv",
            "title": "Cohort MV",
            "kind": "multiple_variables",
            "cols": 3,
            "rows": 4,
            "variables": [
                { "title": "Group", "role": "categorical" },
                { "title": "Dose", "role": "continuous" },
                { "title": "SampleID", "role": "label" }
            ],
            "auto_graph": false
        }),
    )
    .unwrap();

    // Add enough tabs to `rs-anova` so `result.tabs.overflow` appears at both 640×420 and 1280×800.
    let mut doc = app.document().clone();
    if let Some(rs) = doc.result_sheet_mut(&SheetId::new("rs-anova")) {
        for i in 0..14 {
            rs.tabs.push(ResultTab {
                id: format!("extra-tab-{i}"),
                title: format!("Extended Statistical Diagnostics Tab {i}"),
                kind: ResultTabKind::Diagnostics,
                column_headers: vec![String::from("Metric"), String::from("Value")],
                row_labels: vec![String::from("Row 1")],
                rows: vec![vec![ResultCell::Text(format!("m{i}")), ResultCell::Text(format!("{i}.0"))]],
                footnotes: Vec::new(),
            });
        }
    }
    *app.session_mut() = Session::from_document(doc);
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-xy" })).unwrap();
    app
}

fn verify_open_surface_and_dismiss(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    surface_widget_id: &str,
    expected_role: &str,
    expected_z: ZLayer,
    tag: &str,
    failures: &mut Vec<String>,
) {
    let Some(menu_entry) = driver.frame_meta().find_by_widget_id(surface_widget_id).cloned() else {
        failures.push(format!("[{tag}] missing surface container `{surface_widget_id}`"));
        return;
    };
    if menu_entry.role != expected_role || menu_entry.z_layer != expected_z {
        failures.push(format!(
            "[{tag}] `{surface_widget_id}` expected role={expected_role:?} z={expected_z:?}, got role={:?} z={:?}",
            menu_entry.role, menu_entry.z_layer
        ));
    }

    // Frame 1 (first painted frame during opening click/dispatch) vs settled frame.
    let observed = driver.observed_menu_rects(surface_widget_id);
    if let Some(&frame1_rect) = observed.first()
        && let Some(v) = check_popup_two_frame_stability(surface_widget_id, frame1_rect, menu_entry.unclipped_rect)
    {
        failures.push(format!("[{tag}] {} (open->settle): {}", v.check, v.detail));
    }

    // Full parity gate (all 4 single-frame popup geometry invariants + AccessKit + scrollbar + overlap + WCAG).
    let parity = driver.verify_pixel_to_hit_box_parity();
    for v in parity.violations {
        failures.push(format!("[{tag}] {}: {} — {}", v.check, v.widget_id, v.detail));
    }

    // Advance one explicit subsequent frame and verify Frame N -> Frame N+1 stability (<= 0.5 pt).
    let before_rect = menu_entry.unclipped_rect;
    driver.step_single_frame();
    match driver.frame_meta().find_by_widget_id(surface_widget_id) {
        Some(after) => {
            if let Some(v) = check_popup_two_frame_stability(surface_widget_id, before_rect, after.unclipped_rect) {
                failures.push(format!("[{tag}] {} (frame1->frame2): {}", v.check, v.detail));
            }
        }
        None => failures.push(format!("[{tag}] `{surface_widget_id}` vanished unexpectedly on Frame 2")),
    }

    // Escape must cleanly dismiss the surface.
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    if driver.frame_meta().find_by_widget_id(surface_widget_id).is_some() {
        failures.push(format!("[{tag}] `{surface_widget_id}` did not dismiss on Escape"));
    }
}

fn verify_open_popup_and_dismiss(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    menu_widget_id: &str,
    expected_z: ZLayer,
    tag: &str,
    failures: &mut Vec<String>,
) {
    verify_open_surface_and_dismiss(driver, menu_widget_id, "menu", expected_z, tag, failures);
}

#[test]
fn popup_matrix_all_twelve_menus_across_viewports_and_de_locale_pass_parity_and_two_frame_stability() {
    let base = build_popup_matrix_app();
    let configs = [
        ("640x420_en", "en", 640.0, 420.0),
        ("1280x800_en", "en", 1280.0, 800.0),
        ("640x420_de", "de", 640.0, 420.0),
        ("1280x800_de", "de", 1280.0, 800.0),
    ];

    let mut checked_cases = 0usize;
    let mut verified_menus = std::collections::BTreeSet::new();
    let mut failures = Vec::new();

    for &(cfg_name, locale, w, h) in &configs {
        let mut drv = ShellFixture::driver_for_locale(base.clone(), locale, 1.0, w, h);

        // 0. Native title strip host (`host_draws_menu_bar = true`) opens the replacement Help links modal cleanly.
        if w >= 1000.0 {
            let mut native = base.clone();
            native.host_draws_menu_bar = true;
            let mut help_drv = ShellFixture::driver_for_locale(native, locale, 1.0, w, h);
            select_sheet_and_settle(&mut help_drv, "ds-xy").unwrap();
            help_drv.click_widget_id("toolbar.help").unwrap();
            verify_open_surface_and_dismiss(
                &mut help_drv,
                "dialog.help",
                "dialog",
                ZLayer::ModalDialog,
                &format!("help_modal/{cfg_name}"),
                &mut failures,
            );
            verified_menus.insert("dialog.help");
            checked_cases += 1;
        }

        // 1. Split presets dropdown (`popup.toolbar.split`), plus right-edge right-alignment check.
        select_sheet_and_settle(&mut drv, "ds-xy").unwrap();
        if drv.frame_meta().find_by_widget_id("toolbar.split").is_none() {
            drv.click_widget_id("toolbar.group.pane").unwrap();
        }
        let anchor =
            drv.frame_meta().find_by_widget_id("toolbar.split").unwrap_or_else(|| panic!("[{cfg_name}] missing `toolbar.split`")).clipped_rect;
        drv.click_widget_id("toolbar.split").unwrap();
        if w >= 1000.0
            && let Some(menu) = drv.frame_meta().find_by_widget_id("popup.toolbar.split")
            && f64::from(menu.unclipped_rect.right()) > w + 4.0
        {
            failures.push(format!("[split/{cfg_name}] popup {:?} overflowed viewport width {w} (trigger {:?})", menu.unclipped_rect, anchor));
        }
        verify_open_popup_and_dismiss(&mut drv, "popup.toolbar.split", ZLayer::DropdownMenu, &format!("split/{cfg_name}"), &mut failures);
        verified_menus.insert("popup.toolbar.split");
        checked_cases += 1;

        // 2. Toolbar `⋯` overflow dropdown (`popup.toolbar.overflow`) — collapse labels first on narrow viewports,
        // so use 420×420 to force icon-only spill into `⋯`, then restore `(w, h)`.
        select_sheet_and_settle(&mut drv, "gs-xy").unwrap();
        if w < 1000.0 {
            drv.set_viewport(curvebook_ui_egui::interaction::ViewportMetrics::new(420.0, h, 1.0));
            assert!(
                drv.frame_meta().find_by_widget_id("toolbar.overflow").is_some_and(|e| e.enabled),
                "[{cfg_name}] expected `toolbar.overflow` visible and enabled on 420pt viewport"
            );
            drv.click_widget_id("toolbar.overflow").unwrap();
            verify_open_popup_and_dismiss(
                &mut drv,
                "popup.toolbar.overflow",
                ZLayer::DropdownMenu,
                &format!("toolbar_overflow/{cfg_name}"),
                &mut failures,
            );
            verified_menus.insert("popup.toolbar.overflow");
            checked_cases += 1;
            drv.set_viewport(curvebook_ui_egui::interaction::ViewportMetrics::new(w, h, 1.0));
        }

        // 3. MV variable-role dropdown (`popup.mv.role`).
        select_sheet_and_settle(&mut drv, "ds-mv").unwrap();
        assert!(
            drv.frame_meta().find_by_widget_id("mv_formula.role_badge.0").is_some_and(|e| e.enabled),
            "[{cfg_name}] expected `mv_formula.role_badge.0` visible and enabled"
        );
        drv.click_widget_id("mv_formula.role_badge.0").unwrap();
        verify_open_popup_and_dismiss(&mut drv, "popup.mv.role", ZLayer::DropdownMenu, &format!("mv_role/{cfg_name}"), &mut failures);
        verified_menus.insert("popup.mv.role");
        checked_cases += 1;

        // 4. Data grid context menu (`popup.grid.ctx`).
        select_sheet_and_settle(&mut drv, "ds-xy").unwrap();
        let row_pos = widget_center(&drv, "grid.row_num.0").unwrap_or_else(|e| panic!("[{cfg_name}] missing `grid.row_num.0`: {e}"));
        drv.click_at_button(row_pos, PointerButton::Secondary, KeyModifiers::default()).unwrap();
        verify_open_popup_and_dismiss(&mut drv, "popup.grid.ctx", ZLayer::ContextMenu, &format!("grid_ctx/{cfg_name}"), &mut failures);
        verified_menus.insert("popup.grid.ctx");
        checked_cases += 1;

        // 5. Results tabs `⋯` overflow (`popup.result.tabs.overflow`) & 6. Results table context menu (`popup.result.ctx`).
        select_sheet_and_settle(&mut drv, "rs-anova").unwrap();
        assert!(
            drv.frame_meta().find_by_widget_id("result.tabs.overflow").is_some_and(|e| e.enabled),
            "[{cfg_name}] expected `result.tabs.overflow` visible and enabled on rs-anova"
        );
        drv.click_widget_id("result.tabs.overflow").unwrap();
        verify_open_popup_and_dismiss(
            &mut drv,
            "popup.result.tabs.overflow",
            ZLayer::DropdownMenu,
            &format!("result_tabs_overflow/{cfg_name}"),
            &mut failures,
        );
        verified_menus.insert("popup.result.tabs.overflow");
        checked_cases += 1;
        let cell_pos = drv
            .frame_meta()
            .entries
            .iter()
            .find(|e| e.widget_id.starts_with("result.cell.") && e.clipped_rect.is_positive())
            .map(|e| e.clipped_rect.center())
            .unwrap_or_else(|| panic!("[{cfg_name}] missing rendered `result.cell.*` on rs-anova"));
        drv.click_at_button(cell_pos, PointerButton::Secondary, KeyModifiers::default()).unwrap();
        verify_open_popup_and_dismiss(&mut drv, "popup.result.ctx", ZLayer::ContextMenu, &format!("result_ctx/{cfg_name}"), &mut failures);
        verified_menus.insert("popup.result.ctx");
        checked_cases += 1;

        // 7. Footer upstream links popup (`popup.status.link_indicator`) on linked result sheet.
        assert!(
            drv.frame_meta().find_by_widget_id("status.link_indicator").is_some_and(|e| e.enabled),
            "[{cfg_name}] expected `status.link_indicator` visible and enabled on rs-anova"
        );
        drv.click_widget_id("status.link_indicator").unwrap();
        verify_open_popup_and_dismiss(
            &mut drv,
            "popup.status.link_indicator",
            ZLayer::DropdownMenu,
            &format!("footer_link/{cfg_name}"),
            &mut failures,
        );
        verified_menus.insert("popup.status.link_indicator");
        checked_cases += 1;

        // 8. Footer sheet switcher popup (`popup.status.sheet_switcher`) with navigator collapsed.
        if drv.frame_meta().find_by_widget_id("status.sheet_switcher").is_none() {
            drv.click_widget_id("nav.collapse_rail").unwrap_or_else(|e| panic!("[{cfg_name}] collapse navigator: {e}"));
        }
        assert!(
            drv.frame_meta().find_by_widget_id("status.sheet_switcher").is_some_and(|e| e.enabled),
            "[{cfg_name}] expected `status.sheet_switcher` visible and enabled when navigator is collapsed"
        );
        drv.click_widget_id("status.sheet_switcher").unwrap();
        verify_open_popup_and_dismiss(
            &mut drv,
            "popup.status.sheet_switcher",
            ZLayer::DropdownMenu,
            &format!("footer_sheet_switcher/{cfg_name}"),
            &mut failures,
        );
        verified_menus.insert("popup.status.sheet_switcher");
        checked_cases += 1;

        // 9. Navigator sheet context menu (`popup.nav.ctx`) on wide viewports (below navigator breakpoint, leading dock auto-collapses).
        if w >= 1000.0 {
            if drv.frame_meta().find_by_widget_id("nav.rail.expand").is_some() {
                drv.click_widget_id("nav.rail.expand").unwrap_or_else(|e| panic!("[{cfg_name}] expand navigator: {e}"));
            }
            if drv.frame_meta().find_by_widget_id("nav.sheet.ds-xy").is_none() {
                select_sheet_and_settle(&mut drv, "ds-xy").unwrap();
            }
            let nav_pos = widget_center(&drv, "nav.sheet.ds-xy").unwrap_or_else(|e| panic!("[{cfg_name}] missing `nav.sheet.ds-xy`: {e}"));
            drv.click_at_button(nav_pos, PointerButton::Secondary, KeyModifiers::default()).unwrap();
            verify_open_popup_and_dismiss(&mut drv, "popup.nav.ctx", ZLayer::ContextMenu, &format!("nav_ctx/{cfg_name}"), &mut failures);
            verified_menus.insert("popup.nav.ctx");
            checked_cases += 1;
        } else {
            assert!(
                drv.frame_meta().find_by_widget_id("nav.sheet.ds-xy").is_none(),
                "[{cfg_name}] expected navigator auto-collapsed on narrow 640x420 viewport"
            );
        }

        // 10. Graph canvas context menu (`popup.canvas.graph_ctx`).
        select_sheet_and_settle(&mut drv, "gs-xy").unwrap();
        let canvas_r = drv.state().canvas_rect_pt.unwrap_or_else(|| panic!("[{cfg_name}] missing canvas_rect_pt on gs-xy"));
        drv.click_at_button(pos2(canvas_r.center().x, canvas_r.center().y), PointerButton::Secondary, KeyModifiers::default()).unwrap();
        verify_open_popup_and_dismiss(&mut drv, "popup.canvas.graph_ctx", ZLayer::ContextMenu, &format!("graph_ctx/{cfg_name}"), &mut failures);
        verified_menus.insert("popup.canvas.graph_ctx");
        checked_cases += 1;

        // 11. Layout panel context menu (`popup.canvas.layout_ctx`).
        select_sheet_and_settle(&mut drv, "ls-fig").unwrap();
        let layout_r = drv.state().canvas_rect_pt.unwrap_or_else(|| panic!("[{cfg_name}] missing canvas_rect_pt on ls-fig"));
        drv.click_at_button(pos2(layout_r.center().x, layout_r.center().y), PointerButton::Secondary, KeyModifiers::default()).unwrap();
        verify_open_popup_and_dismiss(&mut drv, "popup.canvas.layout_ctx", ZLayer::ContextMenu, &format!("layout_ctx/{cfg_name}"), &mut failures);
        verified_menus.insert("popup.canvas.layout_ctx");
        checked_cases += 1;
    }

    for expected in [
        "dialog.help",
        "popup.toolbar.split",
        "popup.toolbar.overflow",
        "popup.mv.role",
        "popup.grid.ctx",
        "popup.result.tabs.overflow",
        "popup.result.ctx",
        "popup.status.link_indicator",
        "popup.status.sheet_switcher",
        "popup.nav.ctx",
        "popup.canvas.graph_ctx",
        "popup.canvas.layout_ctx",
    ] {
        assert!(verified_menus.contains(expected), "popup_matrix missed menu `{expected}`; verified={verified_menus:?}");
    }
    assert_eq!(checked_cases, 42, "expected exact deterministic 42 menu-viewport checks across 12 menus, ran {checked_cases}");
    assert!(failures.is_empty(), "popup_matrix failures ({}):\n{}", failures.len(), failures.join("\n"));
}
