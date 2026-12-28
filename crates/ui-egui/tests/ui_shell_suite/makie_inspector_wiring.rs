//! Human-path UI tests verifying desktop inspector and preset wiring for Makie-inspired
//! plotting upgrades: `col.raincloud`, `Axes -> Advanced` (`Symlog10`, `Asinh`, `1:1 Data Aspect`),
//! `Heatmap` continuous colour-map controls (`ColorScale`, `color_bins`, `clip_caps`, `nan_color`),
//! and `Layout -> Arrange` (`Protrusion Grid` + `tight_fit` + `Shared Page Legend`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::prelude::*;
use curvebook_doc::{AspectMode, ColorScale, GraphAxisScale, SharedLegendPosition};
use curvebook_ui_egui::PointerButton;

#[test]
fn raincloud_preset_gallery_card_creates_raincloud_gdo() -> TestRes {
    let (mut app, col_id) =
        seed_column_app(&[("Ctrl", &[10.0, 12.0, 14.0, 16.0]), ("Drug", &[15.0, 18.0, 21.0, 24.0])], ColumnDesignHint::UnpairedReplicates);
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": col_id.as_str(), "title": "Groups", "kind": "column" }))?;
    select_sheet_app_synced(&mut app, "g-1")?;
    let mut driver = make_sync_driver(app, 1440.0, 820.0);

    driver.click_widget_id("toolbar.graph_type")?;
    driver.click_widget_id("toolbar.graph_type.card.col.raincloud")?;
    let gs = driver.state().app.document().graph_sheet(&SheetId::new("g-1")).ok_or("missing g-1")?;
    assert!(
        matches!(gs.spec.series.first().map(|s| &s.gdo), Some(GraphicalDataObject::Raincloud { .. })),
        "expected col.raincloud gallery card to emit GraphicalDataObject::Raincloud, got {:?}",
        gs.spec.series.first().map(|s| &s.gdo)
    );
    assert_clean_frame(&driver, "makie_raincloud_preset")
}

#[test]
fn axes_advanced_wires_symlog_asinh_and_data_aspect_lock() -> TestRes {
    let (mut app, xy_id) = seed_xy_app(&[-10.0, -1.0, 0.0, 1.0, 10.0], &[-5.0, -0.5, 0.0, 0.5, 5.0]);
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": xy_id.as_str(), "title": "Symlog XY", "kind": "xy" }))?;
    select_sheet_app_synced(&mut app, "g-1")?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_driver(app, 1440.0, 860.0);

    driver.click_widget_id("inspector.graph.tab.axes")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.advanced_toggle")?;
    driver.click_widget_id("inspector.graph.axes.advanced_toggle")?;

    scroll_inspector_to(&mut driver, "inspector.graph.axes.specialized_scale")?;
    driver.click_widget_id("inspector.graph.axes.specialized_scale")?;
    driver.click_widget_id("inspector.graph.scale.Symlog10")?;
    let gs_symlog = driver.state().app.document().graph_sheet(&SheetId::new("g-1")).ok_or("missing g-1")?;
    assert!(matches!(gs_symlog.spec.y_axis.segments[0].scale, GraphAxisScale::Symlog10 { .. }));
    assert!(driver.frame_meta().find_by_widget_id("inspector.graph.scale.symlog_linthresh").is_some());

    scroll_inspector_to(&mut driver, "inspector.graph.axes.specialized_scale")?;
    driver.click_widget_id("inspector.graph.axes.specialized_scale")?;
    driver.click_widget_id("inspector.graph.scale.Asinh")?;
    let gs_asinh = driver.state().app.document().graph_sheet(&SheetId::new("g-1")).ok_or("missing g-1")?;
    assert!(matches!(gs_asinh.spec.y_axis.segments[0].scale, GraphAxisScale::Asinh { .. }));
    assert!(driver.frame_meta().find_by_widget_id("inspector.graph.scale.asinh_scale").is_some());

    scroll_inspector_to(&mut driver, "inspector.graph.aspect_lock")?;
    driver.click_widget_id("inspector.graph.aspect_lock")?;
    let gs_aspect = driver.state().app.document().graph_sheet(&SheetId::new("g-1")).ok_or("missing g-1")?;
    assert_eq!(gs_aspect.spec.aspect_mode, AspectMode::DataAspect);
    assert_clean_frame(&driver, "makie_axes_advanced")
}

#[test]
fn cb_1320_reselecting_active_symlog_or_asinh_preserves_parameter() -> TestRes {
    let (mut app, xy_id) = seed_xy_app(&[-10.0, -1.0, 0.0, 1.0, 10.0], &[-5.0, -0.5, 0.0, 0.5, 5.0]);
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": xy_id.as_str(), "title": "Symlog XY", "kind": "xy" }))?;
    // Re-selecting already-active Symlog10 must preserve linthresh = 2.5.
    exec(
        &mut app,
        "graph.setAxes",
        json!({ "sheet_id": "g-1", "y_axis": { "segments": [{ "scale": serde_json::to_value(GraphAxisScale::Symlog10 { linthresh: 2.5 }).map_err(|e| e.to_string())? }] } }),
    )?;
    select_sheet_app_synced(&mut app, "g-1")?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_driver(app, 1440.0, 860.0);

    driver.click_widget_id("inspector.graph.tab.axes")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.advanced_toggle")?;
    driver.click_widget_id("inspector.graph.axes.advanced_toggle")?;

    scroll_inspector_to(&mut driver, "inspector.graph.axes.specialized_scale")?;
    driver.click_widget_id("inspector.graph.axes.specialized_scale")?;
    driver.click_widget_id("inspector.graph.scale.Symlog10")?;
    let gs_symlog = driver.state().app.document().graph_sheet(&SheetId::new("g-1")).ok_or("missing g-1")?;
    assert_eq!(gs_symlog.spec.y_axis.segments[0].scale, GraphAxisScale::Symlog10 { linthresh: 2.5 });

    // Switch to Asinh with custom scale 3.5, then re-select Asinh -> scale 3.5 preserved.
    exec(
        &mut driver.state_mut().app,
        "graph.setAxes",
        json!({ "sheet_id": "g-1", "y_axis": { "segments": [{ "scale": serde_json::to_value(GraphAxisScale::Asinh { scale: 3.5 }).map_err(|e| e.to_string())? }] } }),
    )?;
    driver.run_settled();
    scroll_inspector_to(&mut driver, "inspector.graph.axes.specialized_scale")?;
    driver.click_widget_id("inspector.graph.axes.specialized_scale")?;
    driver.click_widget_id("inspector.graph.scale.Asinh")?;
    let gs_asinh = driver.state().app.document().graph_sheet(&SheetId::new("g-1")).ok_or("missing g-1")?;
    assert_eq!(gs_asinh.spec.y_axis.segments[0].scale, GraphAxisScale::Asinh { scale: 3.5 });
    Ok(())
}

#[test]
fn heatmap_advanced_wires_colorscale_bins_clip_caps_and_nan_color() -> TestRes {
    let (mut app, col_id) = seed_column_app(&[("A", &[1.0, 10.0, 100.0]), ("B", &[2.0, 20.0, 200.0])], ColumnDesignHint::UnpairedReplicates);
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-hm", "data_sheet_id": col_id.as_str(), "title": "Heat", "kind": "heatmap" }))?;
    select_sheet_app_synced(&mut app, "g-hm")?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_driver(app, 1440.0, 860.0);

    driver.click_widget_id("inspector.graph.tab.data")?;
    scroll_inspector_to(&mut driver, "inspector.graph.data.advanced_toggle")?;
    driver.click_widget_id("inspector.graph.data.advanced_toggle")?;

    scroll_inspector_to(&mut driver, "inspector.graph.colormap.scale.log10")?;
    driver.click_widget_id("inspector.graph.colormap.scale.log10")?;

    scroll_inspector_to(&mut driver, "inspector.graph.colormap.scale.symlog10")?;
    driver.click_widget_id("inspector.graph.colormap.scale.symlog10")?;
    assert!(driver.frame_meta().find_by_widget_id("inspector.graph.colormap.symlog_linthresh").is_some());

    scroll_inspector_to(&mut driver, "inspector.graph.colormap.bins")?;
    driver.click_widget_id("inspector.graph.colormap.bins")?;
    driver.click_widget_id("inspector.graph.colormap.bins.5")?;

    scroll_inspector_to(&mut driver, "inspector.graph.colormap.clip_caps")?;
    driver.click_widget_id("inspector.graph.colormap.clip_caps")?;

    scroll_inspector_to(&mut driver, "inspector.graph.colormap.nan_color")?;
    driver.click_widget_id("inspector.graph.colormap.nan_color")?;

    let gs = driver.state().app.document().graph_sheet(&SheetId::new("g-hm")).ok_or("missing g-hm")?;
    let mv = gs.spec.multivariate.as_ref().ok_or("missing heatmap multivariate")?;
    match &mv.color {
        ColorChannelMapping::Continuous { scale, color_bins, lowclip, highclip, nan_color, .. } => {
            assert!(matches!(scale, ColorScale::Symlog10 { .. }), "expected Symlog10 color scale, got {scale:?}");
            assert_eq!(*color_bins, Some(5));
            assert!(lowclip.is_some() && highclip.is_some(), "expected clip caps enabled");
            assert_eq!(*nan_color, Some(Rgba8::rgb(200, 200, 200)));
        }
        other => return Err(format!("expected continuous color mapping, got {other:?}")),
    }
    assert_clean_frame(&driver, "makie_heatmap_colormap")
}

#[test]
fn layout_arrange_wires_protrusion_grid_and_shared_legend() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "xy-1", "title": "Assay", "kind": "xy", "cols": 2, "rows": 3 }))?;
    for r in 0..3 {
        let x = (r + 1) as f64;
        exec(&mut app, "table.setCell", json!({ "sheet_id": "xy-1", "row": r, "col": 0, "value": x }))?;
        exec(&mut app, "table.setCell", json!({ "sheet_id": "xy-1", "row": r, "col": 1, "value": x * 2.0 }))?;
    }
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "xy-1", "title": "Panel A", "kind": "xy" }))?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-2", "data_sheet_id": "xy-1", "title": "Panel B", "kind": "xy" }))?;
    exec(&mut app, "layout.create", json!({ "sheet_id": "lay-1", "title": "Multi Figure" }))?;
    exec(
        &mut app,
        "layout.addPanel",
        json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-1", "bounds_pt": { "x": 20.0, "y": 20.0, "width": 160.0, "height": 120.0 } }),
    )?;
    exec(
        &mut app,
        "layout.addPanel",
        json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-2", "bounds_pt": { "x": 200.0, "y": 20.0, "width": 160.0, "height": 120.0 } }),
    )?;
    select_sheet_app_synced(&mut app, "lay-1")?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_driver(app, 1440.0, 860.0);

    scroll_inspector_to(&mut driver, "inspector.layout.col_gutter")?;
    assert!(driver.frame_meta().find_by_widget_id("inspector.layout.col_gutter").is_some());
    scroll_inspector_to(&mut driver, "inspector.layout.row_gutter")?;
    assert!(driver.frame_meta().find_by_widget_id("inspector.layout.row_gutter").is_some());

    scroll_inspector_to(&mut driver, "inspector.layout.protrusion_grid.enabled")?;
    driver.click_widget_id("inspector.layout.protrusion_grid.enabled")?;
    scroll_inspector_to(&mut driver, "inspector.layout.protrusion_grid.tight_fit")?;
    driver.click_widget_id("inspector.layout.protrusion_grid.tight_fit")?;

    scroll_inspector_to(&mut driver, "inspector.layout.shared_legend.enabled")?;
    driver.click_widget_id("inspector.layout.shared_legend.enabled")?;
    scroll_inspector_to(&mut driver, "inspector.layout.shared_legend.pos.bottom")?;
    driver.click_widget_id("inspector.layout.shared_legend.pos.bottom")?;

    let ls = driver.state().app.document().layout_sheet(&SheetId::new("lay-1")).ok_or("missing lay-1")?;
    assert!(ls.spec.protrusion_grid.enabled);
    assert!(ls.spec.protrusion_grid.tight_fit);
    assert!(ls.spec.shared_legend.enabled);
    assert!(ls.spec.shared_legend.merge && ls.spec.shared_legend.unique);
    assert_eq!(ls.spec.shared_legend.position, SharedLegendPosition::Bottom);
    assert_clean_frame(&driver, "makie_layout_protrusion_shared_legend")
}

#[test]
fn graph_inspector_wires_diverging_center_and_reverse_legend_order() -> TestRes {
    let (mut app, xy_id) = seed_xy_app(&[-2.0, 0.0, 10.0], &[1.0, 2.0, 3.0]);
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-div", "data_sheet_id": xy_id.as_str(), "title": "Heatmap", "kind": "heatmap" }))?;
    exec(
        &mut app,
        "graph.setSpec",
        json!({
            "sheet_id": "g-div",
            "spec": {
                "multivariate": {
                    "plot_mode": "BubbleScatter",
                    "x_column": 0,
                    "y_column": 0,
                    "color": {
                        "Continuous": {
                            "column": 0,
                            "ramp": { "Named": { "id": "DivergingBlueRed", "reversed": false } },
                            "domain_clamp": null,
                            "center": 0.0
                        }
                    },
                    "size": { "Constant": { "radius_pt": 5.0 } },
                    "label_column": null,
                    "x_level_order_override": null,
                    "show_convex_hulls": false,
                    "show_confidence_ellipses": false
                }
            }
        }),
    )?;
    select_sheet_app_synced(&mut app, "g-div")?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_driver(app, 1440.0, 860.0);

    // Diverging colormap exposes center toggle and numeric center input.
    driver.click_widget_id("inspector.graph.tab.data")?;
    scroll_inspector_to(&mut driver, "inspector.graph.data.advanced_toggle")?;
    driver.click_widget_id("inspector.graph.data.advanced_toggle")?;
    scroll_inspector_to(&mut driver, "inspector.graph.colormap.center_enabled")?;
    assert!(driver.frame_meta().find_by_widget_id("inspector.graph.colormap.center").is_some());
    driver.click_widget_id("inspector.graph.colormap.center_enabled")?;
    let gs_off = driver.state().app.document().graph_sheet(&SheetId::new("g-div")).ok_or("missing g-div")?;
    assert!(matches!(gs_off.spec.multivariate.as_ref().map(|m| &m.color), Some(ColorChannelMapping::Continuous { center: None, .. })));
    driver.click_widget_id("inspector.graph.colormap.center_enabled")?;
    let gs_on = driver.state().app.document().graph_sheet(&SheetId::new("g-div")).ok_or("missing g-div")?;
    assert!(matches!(
        gs_on.spec.multivariate.as_ref().map(|m| &m.color),
        Some(ColorChannelMapping::Continuous { center: Some(c), .. }) if (*c - 0.0).abs() < 1e-12
    ));

    // Legend tab exposes Reverse Order toggle and commits graph.setSpec.
    driver.click_widget_id("inspector.graph.tab.legends")?;
    scroll_inspector_to(&mut driver, "inspector.graph.legend_reverse_order")?;
    driver.click_widget_id("inspector.graph.legend_reverse_order")?;
    let gs_rev = driver.state().app.document().graph_sheet(&SheetId::new("g-div")).ok_or("missing g-div")?;
    assert!(gs_rev.spec.legend.reverse_order);
    assert_clean_frame(&driver, "graph_diverging_center_and_reverse_legend")
}

#[test]
fn result_sheet_freeze_banner_and_sheet_color_tag_ui_actions() -> TestRes {
    let (mut app, col_id) = seed_column_app(&[("Ctrl", &[10.0, 20.0, 30.0]), ("Drug", &[15.0, 25.0, 35.0])], ColumnDesignHint::UnpairedReplicates);
    exec(&mut app, "stats.run", json!({ "sheet_id": "res-1", "source_sheet_id": col_id.as_str(), "kind": "descriptive" }))?;
    select_sheet_app_synced(&mut app, "res-1")?;
    let mut driver = make_sync_driver(app, 1440.0, 860.0);

    // Freeze ResultSheet via toolbar ribbon button, then verify quiet frozen banner appears.
    driver.click_widget_id("toolbar.sheet_freeze")?;
    let rs_frozen = driver.state().app.document().result_sheet(&SheetId::new("res-1")).ok_or("missing res-1")?;
    assert!(rs_frozen.frozen);
    assert!(driver.frame_meta().find_by_widget_id("result.frozen_banner").is_some());
    assert!(driver.frame_meta().find_by_widget_id("result.frozen.unfreeze").is_some());

    // Edit upstream DataSheet -> ResultSheet transitions to FrozenStale and banner reflects stale state.
    exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": col_id.as_str(), "row": 0, "col": 0, "value": 99.0 }))?;
    driver.run_settled();
    let rs_stale = driver.state().app.document().result_sheet(&SheetId::new("res-1")).ok_or("missing res-1")?;
    assert_eq!(rs_stale.status, curvebook_doc::ResultStatus::FrozenStale);
    let banner = driver.frame_meta().find_by_widget_id("result.frozen_banner").ok_or("missing frozen banner")?;
    assert_eq!(banner.value.as_ref().and_then(|v| v["stale"].as_bool()), Some(true));

    // Clicking Unfreeze inside the banner restores live recalculation.
    driver.click_widget_id("result.frozen.unfreeze")?;
    let rs_live = driver.state().app.document().result_sheet(&SheetId::new("res-1")).ok_or("missing res-1")?;
    assert!(!rs_live.frozen);
    assert_eq!(rs_live.status, curvebook_doc::ResultStatus::UpToDate);
    assert!(driver.frame_meta().find_by_widget_id("result.frozen_banner").is_none());

    // Navigator right-click context menu exposes Highlight Sheet swatches and applies/clears color_tag.
    let nav_center = driver.frame_meta().find_by_widget_id("nav.sheet.res-1").ok_or("missing nav.sheet.res-1")?.clipped_rect.center();
    driver.click_at_button(nav_center, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("nav.ctx.color_tag.yellow")?;
    assert_eq!(driver.state().app.document().sheet_color_tag(&SheetId::new("res-1")), Some(Some(Rgba8::rgb(0xFF, 0xE6, 0x80))));
    driver.click_at_button(nav_center, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("nav.ctx.color_tag.clear")?;
    assert_eq!(driver.state().app.document().sheet_color_tag(&SheetId::new("res-1")), Some(None));
    assert_clean_frame(&driver, "result_freeze_banner_and_color_tag")
}

fn verify_graph_inspector_tabs_audit_hygiene(drv: &mut EguiHumanPathDriver<'static, ShellTestState>, rs_title: &str, png_asset_id: &str) -> TestRes {
    // Data tab: SeriesColor popover opens and dismisses cleanly on Escape (`V7.3`/`I3.3`).
    drv.click_widget_id("inspector.graph.tab.data")?;
    scroll_inspector_to(drv, "inspector.graph.series_color")?;
    drv.click_widget_id("inspector.graph.series_color")?;
    assert!(drv.frame_meta().find_by_widget_id("popup.inspector.graph.series_color").is_some());
    drv.press_egui_key(egui::Key::ArrowDown, egui::Modifiers::NONE);
    drv.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(drv.frame_meta().find_by_widget_id("popup.inspector.graph.series_color").is_none());

    // Legend tab: hidden legend disables Reverse legend order & border box with explicit legend reason (not modal active).
    drv.click_widget_id("inspector.graph.tab.legends")?;
    scroll_inspector_to(drv, "inspector.graph.legend_reverse_order")?;
    let rev = drv.frame_meta().find_by_widget_id("inspector.graph.legend_reverse_order").ok_or("missing legend_reverse_order")?;
    assert_eq!(rev.label, "Reverse legend order");
    assert!(!rev.enabled);
    let rev_reason = rev.disabled_reason.as_deref().unwrap_or("");
    assert!(!rev_reason.is_empty() && !rev_reason.to_ascii_lowercase().contains("modal"), "bad disabled_reason: {rev_reason:?}");
    let brd = drv.frame_meta().find_by_widget_id("inspector.graph.legend_border").ok_or("missing legend_border")?;
    assert!(!brd.enabled);

    // Annotations tab: human-readable shape/sheet/image labels (no Debug variant or raw IDs), ellipsis on dialog triggers.
    drv.click_widget_id("inspector.graph.tab.annotations")?;
    scroll_inspector_to(drv, "inspector.graph.annot.remove.0")?;
    let a0 = drv.frame_meta().find_by_widget_id("inspector.graph.annot.remove.0").ok_or("missing annot 0")?.label.clone();
    let a1 = drv.frame_meta().find_by_widget_id("inspector.graph.annot.remove.1").ok_or("missing annot 1")?.label.clone();
    let a2 = drv.frame_meta().find_by_widget_id("inspector.graph.annot.remove.2").ok_or("missing annot 2")?.label.clone();
    let a3 = drv.frame_meta().find_by_widget_id("inspector.graph.annot.remove.3").ok_or("missing annot 3")?.label.clone();
    assert!(a0.contains("Rounded Rectangle") && !a0.contains("RoundedRectangle"), "raw Debug shape: {a0}");
    assert!(a1.contains(rs_title) && !a1.contains("res-desc"), "raw result_sheet_id in table annot: {a1}");
    assert!(a2.contains(rs_title) && !a2.contains("res-desc"), "raw result_sheet_id in equation annot: {a2}");
    assert!(a3.contains("PNG") && !a3.contains(png_asset_id), "raw asset_id in image annot: {a3}");
    let add_eq = drv.frame_meta().find_by_widget_id("inspector.graph.add_equation").ok_or("missing add_equation")?;
    assert!(add_eq.label.ends_with('…'), "expected ellipsis on add_equation: {}", add_eq.label);

    // Canvas tab: neutral affirmative grayscale print preview switch label (no `: Off` / `: On`).
    drv.click_widget_id("inspector.graph.tab.canvas")?;
    scroll_inspector_to(drv, "inspector.graph.grayscale_toggle")?;
    let gray = drv.frame_meta().find_by_widget_id("inspector.graph.grayscale_toggle").ok_or("missing grayscale_toggle")?;
    assert_eq!(gray.label, "Grayscale print preview");
    drv.click_widget_id("inspector.graph.grayscale_toggle")?;
    let gray_on = drv.frame_meta().find_by_widget_id("inspector.graph.grayscale_toggle").ok_or("missing grayscale_toggle after toggle")?;
    assert_eq!(gray_on.label, "Grayscale print preview");
    Ok(())
}

fn verify_graph_modals_audit_hygiene(drv: &mut EguiHumanPathDriver<'static, ShellTestState>) -> TestRes {
    let doc_snap = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&doc_snap, &SheetId::new("g-hyg")));
    drv.state_mut().app.sync_views();
    drv.run_settled();
    let pw_chk = drv.frame_meta().find_by_widget_id("pairwise.hide_non_significant").ok_or("missing pairwise chk")?;
    assert_eq!(pw_chk.label, "Show significant pairs only");
    drv.state_mut().app.canvas_dialogs.active_dialog = curvebook_ui_egui::ActiveDialog::None;
    drv.run_settled();

    assert!(drv.state_mut().app.canvas_dialogs.open_format_selected_points(&doc_snap, &SheetId::new("g-hyg"), vec![(0, 0)]));
    drv.state_mut().app.sync_views();
    drv.run_settled();
    let fp_chk = drv.frame_meta().find_by_widget_id("fmt_pts.hidden").ok_or("missing fmt_pts.hidden")?;
    assert_eq!(fp_chk.label, "Show selected points");
    let fp_clr = drv.frame_meta().find_by_widget_id("fmt_pts.clear").ok_or("missing fmt_pts.clear")?;
    assert_eq!(fp_clr.label, "Clear point overrides");
    drv.state_mut().app.canvas_dialogs.active_dialog = curvebook_ui_egui::ActiveDialog::None;
    drv.run_settled();
    Ok(())
}

fn verify_layout_and_results_studio_audit_hygiene(drv: &mut EguiHumanPathDriver<'static, ShellTestState>, col_id: &SheetId) -> TestRes {
    // Page Layout studio: neutral Snap to grid label, disclosure `expanded` state, clear Z-order a11y labels.
    exec(&mut drv.state_mut().app, "layout.create", json!({ "sheet_id": "lay-hyg", "title": "Hygiene Layout" }))?;
    select_sheet_app_synced(&mut drv.state_mut().app, "lay-hyg")?;
    drv.run_settled();
    scroll_inspector_to(drv, "inspector.layout.section.page")?;
    let page_sec = drv.frame_meta().find_by_widget_id("inspector.layout.section.page").ok_or("missing layout.section.page")?;
    assert!(page_sec.value.as_ref().and_then(|v| v["expanded"].as_bool()).is_some(), "missing expanded state on disclosure");
    assert!(!page_sec.label.contains('▾') && !page_sec.label.contains('▸'), "Unicode disclosure glyph leaked: {}", page_sec.label);
    scroll_inspector_to(drv, "inspector.layout.snap")?;
    let snap = drv.frame_meta().find_by_widget_id("inspector.layout.snap").ok_or("missing layout.snap")?;
    assert_eq!(snap.label, "Snap to grid");
    scroll_inspector_to(drv, "inspector.layout.zorder.front")?;
    for (wid, expected) in [
        ("inspector.layout.zorder.front", "Bring to Front"),
        ("inspector.layout.zorder.forward", "Bring Forward"),
        ("inspector.layout.zorder.backward", "Send Backward"),
        ("inspector.layout.zorder.back", "Send to Back"),
    ] {
        let btn = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing {wid}"))?;
        assert_eq!(btn.label, expected);
        assert!(btn.unclipped_rect.height() >= 24.0 && btn.unclipped_rect.width() >= 24.0, "{wid} below 24pt WCAG floor");
    }

    // Results studio: >= 24pt targets and accessible disclosure toggle for Why this default?
    exec(&mut drv.state_mut().app, "stats.run", json!({ "sheet_id": "res-w", "source_sheet_id": col_id.as_str(), "kind": "welch_t" }))?;
    select_sheet_app_synced(&mut drv.state_mut().app, "res-w")?;
    drv.run_settled();
    let why = drv.frame_meta().find_by_widget_id("inspector.results.why_default_toggle").ok_or("missing why_default_toggle")?;
    assert!(why.value.as_ref().and_then(|v| v["expanded"].as_bool()) == Some(false));
    assert!(!why.label.contains('▾') && !why.label.contains('▸'));
    if let Some(insp) = drv.frame_meta().find_by_widget_id("inspector.results.inspect_diagnostics") {
        assert!(insp.unclipped_rect.height() >= 24.0, "inspect_diagnostics height {} < 24pt", insp.unclipped_rect.height());
    }
    for entry in &drv.frame_meta().entries {
        if entry.widget_id.starts_with("inspector.results.assumption_copy.") {
            assert!(
                entry.unclipped_rect.width() >= 24.0 && entry.unclipped_rect.height() >= 24.0,
                "{} below 24x24pt floor: {:?}",
                entry.widget_id,
                entry.unclipped_rect.size()
            );
        }
    }
    Ok(())
}

#[test]
fn graph_inspector_and_modals_audit_hygiene_regressions() -> TestRes {
    use curvebook_doc::{AnnotationShapeKind, GraphAnnotation, ImageMimeKind, ProjectImageAsset, RectPt};

    // 1. i18n catalog hygiene: missing table_selection keys present; no internal type/spec IDs in user-facing copy.
    for key in ["inspector.table.subcolumns", "inspector.table.subcol.mode_label", "inspector.table.subcol.count_label"] {
        assert!(curvebook_ui_egui::i18n::try_tr("en", key).is_some(), "missing i18n key `{key}`");
    }
    for (key, banned) in [
        ("inspector.info.no_references", "InfoSheet"),
        ("studio.disabled.need_one_live_graph", "LiveGraph"),
        ("studio.tip.save_constant", "InfoSheet"),
        ("studio.tip.colormap_center", "F4.13"),
        ("modal.insert_equation.no_regression", "ResultSheet"),
    ] {
        assert!(!curvebook_ui_egui::i18n::tr("en", key).contains(banned), "{key} leaked `{banned}`");
    }

    // 2. Seed graph with shape, embedded result table, model equation, and valid embedded PNG asset.
    let (mut app, col_id) = seed_column_app(&[("Ctrl", &[10.0, 12.0, 14.0]), ("Drug", &[20.0, 22.0, 24.0])], ColumnDesignHint::UnpairedReplicates);
    exec(&mut app, "stats.run", json!({ "sheet_id": "res-desc", "source_sheet_id": col_id.as_str(), "kind": "descriptive" }))?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-hyg", "data_sheet_id": col_id.as_str(), "title": "Hygiene Graph" }))?;

    let png_bytes =
        curvebook_render::encode_png(&curvebook_render::RasterImage { width_px: 8, height_px: 8, dpi: 96, rgba: vec![180_u8; 8 * 8 * 4] })
            .map_err(|e| e.to_string())?;
    let png_asset_id = curvebook_doc::content_addressed_asset_id(&png_bytes);
    let png_asset = ProjectImageAsset { asset_id: png_asset_id.clone(), media_type: ImageMimeKind::Png, pixel_size: (8, 8), bytes: png_bytes };
    let mut doc = app.document().clone();
    doc.image_assets.push(png_asset);
    let rs_title = doc.result_sheet(&SheetId::new("res-desc")).ok_or("missing res-desc")?.title().to_owned();
    let gs = doc.graph_sheet_mut(&SheetId::new("g-hyg")).ok_or("missing g-hyg")?;
    gs.spec.legend.visible = false;
    gs.spec.annotations = vec![
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::RoundedRectangle,
            bounds_pt: RectPt::new(10.0, 10.0, 40.0, 20.0),
            fill_color: None,
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 1.0,
            dash: curvebook_palette::LineDashStyle::Solid,
        },
        GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("res-desc"),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 40.0, 80.0, 40.0),
            selected_rows: None,
            selected_cols: None,
            style: Default::default(),
        },
        GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-desc"),
            data_set_index: 0,
            bounds_pt: RectPt::new(10.0, 90.0, 80.0, 24.0),
            mode: curvebook_doc::EquationDisplayMode::Substituted,
            font_size_pt: 9.0,
            bordered: true,
        },
        GraphAnnotation::EmbeddedImage {
            asset_id: png_asset_id.clone(),
            bounds_pt: RectPt::new(10.0, 110.0, 60.0, 40.0),
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: Default::default(),
            border: None,
        },
    ];
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    select_sheet_app_synced(&mut app, "g-hyg")?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut drv = make_sync_driver(app, 1440.0, 860.0);

    verify_graph_inspector_tabs_audit_hygiene(&mut drv, &rs_title, &png_asset_id)?;
    verify_graph_modals_audit_hygiene(&mut drv)?;
    verify_layout_and_results_studio_audit_hygiene(&mut drv, &col_id)?;
    assert_clean_frame(&drv, "graph_inspector_and_modals_audit_hygiene")
}

#[test]
fn canvas_inspector_restores_dismissed_advisories_and_upgrades_legacy_figure_style() -> TestRes {
    let (mut app, xy_id) = seed_xy_app(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0]);
    exec(&mut app, "graph.create", json!({ "sheet_id": "g-adv", "data_sheet_id": xy_id.as_str(), "title": "Legacy Advisory Graph", "kind": "xy" }))?;
    exec(&mut app, "graph.dismissAdvisory", json!({ "sheet_id": "g-adv", "code": "advisory_overplotting" }))?;
    exec(&mut app, "graph.setSpec", json!({ "sheet_id": "g-adv", "spec": { "figure_style": { "profile": "LegacyV1" } } }))?;
    select_sheet_app_synced(&mut app, "g-adv")?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_driver(app, 1440.0, 860.0);

    driver.click_widget_id("inspector.graph.tab.canvas")?;

    // 1. Restore dismissed advisories via Canvas tab button.
    scroll_inspector_to(&mut driver, "inspector.graph.restore_advisories")?;
    {
        let btn = driver.frame_meta().find_by_widget_id("inspector.graph.restore_advisories").ok_or("missing restore_advisories")?;
        assert!(btn.enabled, "restore_advisories should be enabled when 1 advisory is dismissed");
        assert!(btn.label.contains("(1)"), "expected dismissed count in label, got {:?}", btn.label);
    }
    driver.click_widget_id("inspector.graph.restore_advisories")?;
    assert!(
        driver.state().app.document().graph_sheet(&SheetId::new("g-adv")).is_some_and(|g| g.spec.dismissed_advisories.is_empty()),
        "clicking Restore Advisories must clear dismissed_advisories"
    );
    {
        let btn = driver.frame_meta().find_by_widget_id("inspector.graph.restore_advisories").ok_or("missing restore_advisories after click")?;
        assert!(!btn.enabled && btn.disabled_reason.is_some(), "restore_advisories should disable with reason once empty");
    }

    // 2. Upgrade LegacyV1 graph to UnifiedV1 via Figure Style disclosure.
    scroll_inspector_to(&mut driver, "inspector.graph.figure_style.toggle")?;
    driver.click_widget_id("inspector.graph.figure_style.toggle")?;
    scroll_inspector_to(&mut driver, "inspector.graph.figure_style.upgrade_unified")?;
    driver.click_widget_id("inspector.graph.figure_style.upgrade_unified")?;
    assert_eq!(
        driver.state().app.document().graph_sheet(&SheetId::new("g-adv")).map(|g| g.spec.figure_style.profile),
        Some(curvebook_doc::FigureStyleProfile::UnifiedV1),
        "Update to Unified Style must upgrade LegacyV1 to UnifiedV1"
    );
    assert_clean_frame(&driver, "canvas_restore_advisories_and_legacy_upgrade")
}

#[test]
fn axes_advanced_zero_dose_anchor_toggle_and_accesskit_parity() -> TestRes {
    use curvebook_doc::BreakOrnament;

    let doses = [0.0_f64, 1e-9, 1e-8, 1e-7, 3e-7, 1e-6, 3e-6, 1e-5, 1e-4];
    let bottom = 5.0_f64;
    let top = 98.0_f64;
    let ec50 = 1e-6_f64;
    let hill = 1.15_f64;
    let responses: Vec<f64> = doses
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let jitter = if i % 2 == 0 { 0.8 } else { -0.8 };
            let y = if x == 0.0 { bottom } else { bottom + (top - bottom) / (1.0 + (ec50 / x).powf(hill)) };
            y + jitter
        })
        .collect();

    let (mut app, xy_id) = seed_xy_app(&doses, &responses);
    exec(
        &mut app,
        "analysis.run",
        json!({
            "sheet_id": "res-4pl",
            "source_sheet_id": xy_id.as_str(),
            "kind": "nonlinear_regression",
            "equation_id": "agonist_vs_response_4pl"
        }),
    )?;
    exec(
        &mut app,
        "graph.create",
        json!({
            "sheet_id": "g-zero",
            "data_sheet_id": xy_id.as_str(),
            "title": "Agonist 4PL Dose-Response (Exact Dose 0)",
            "kind": "xy"
        }),
    )?;
    exec(
        &mut app,
        "graph.setAxes",
        json!({
            "sheet_id": "g-zero",
            "x_axis": { "title": "Agonist Concentration (M)" },
            "y_axis": { "title": "Response (%)" }
        }),
    )?;
    exec(
        &mut app,
        "graph.setRegressionOverlay",
        json!({
            "sheet_id": "g-zero",
            "result_sheet_id": "res-4pl",
            "all_series": true,
            "show_confidence_band": true,
            "shaded_ribbon": true
        }),
    )?;
    select_sheet_app_synced(&mut app, "g-zero")?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_driver(app, 1440.0, 860.0);

    // 1. Open Axes tab, target X axis, expand Advanced: toggle is hidden on Linear X axis.
    driver.click_widget_id("inspector.graph.tab.axes")?;
    driver.click_widget_id("inspector.graph.axes.target.X")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.advanced_toggle")?;
    driver.click_widget_id("inspector.graph.axes.advanced_toggle")?;
    assert!(
        driver.frame_meta().find_by_widget_id("inspector.graph.axes.zero_dose_anchor").is_none(),
        "Show 0 on broken axis toggle must stay hidden on linear X axis"
    );

    // 2. Switch X axis to Log10: toggle becomes visible and unchecked.
    scroll_inspector_to(&mut driver, "inspector.graph.scale.Log10")?;
    driver.click_widget_id("inspector.graph.scale.Log10")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.zero_dose_anchor")?;
    {
        let toggle = driver
            .frame_meta()
            .find_by_widget_id("inspector.graph.axes.zero_dose_anchor")
            .ok_or("missing zero_dose_anchor toggle on Log10 X axis")?;
        assert!(toggle.enabled, "zero_dose_anchor toggle must be enabled");
        assert_eq!(toggle.label, "Show 0 on broken axis");
        assert_eq!(toggle.value, Some(json!(false)));
    }

    // 3. Click toggle ON -> creates dynamic zero-dose anchor broken Log10 axis.
    driver.click_widget_id("inspector.graph.axes.zero_dose_anchor")?;
    {
        let gs = driver.state().app.document().graph_sheet(&SheetId::new("g-zero")).ok_or("missing g-zero")?;
        assert_eq!(gs.spec.x_axis.segments.len(), 2);
        assert!(gs.spec.x_axis.segments[0].zero_dose_anchor);
        assert_eq!(gs.spec.x_axis.segments[0].scale, GraphAxisScale::Linear);
        assert_eq!(gs.spec.x_axis.segments[1].scale, GraphAxisScale::Log10);
        assert_eq!(gs.spec.x_axis.break_ornament, BreakOrnament::DoubleSlash);
    }
    scroll_inspector_to(&mut driver, "inspector.graph.axes.zero_dose_anchor")?;
    {
        let toggle =
            driver.frame_meta().find_by_widget_id("inspector.graph.axes.zero_dose_anchor").ok_or("missing zero_dose_anchor toggle after enable")?;
        assert_eq!(toggle.value, Some(json!(true)), "toggle value must reflect checked=true");
        let ak_update = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
        let ak_node = ak_update
            .nodes
            .iter()
            .find(|(id, _)| *id == toggle.accesskit_id)
            .map(|(_, node)| node)
            .ok_or("zero_dose_anchor toggle missing from AccessKit tree")?;
        assert_eq!(ak_node.label(), Some("Show 0 on broken axis"));
        assert_eq!(ak_node.toggled(), Some(egui::accesskit::Toggled::True));
    }

    // Paired `ui.inspect` snapshot verification (docs/interface-design.md §9.1).
    let mut snap_app = driver.state().app.clone();
    snap_app.egui_views = driver.state().views.clone();
    let inspect_snap = curvebook_ui_egui::egui_shell::inspect_bridge::inspect_live_egui_snapshot(
        &snap_app,
        ViewportMetrics { logical_width: 1440.0, logical_height: 860.0, scale_factor: 1.0 },
        None,
        true,
    );
    assert_eq!(inspect_snap.active_sheet_kind.as_deref(), Some("graph"));
    assert_eq!(inspect_snap.active_sheet_id.as_deref(), Some("g-zero"));
    let inspect_val = serde_json::to_value(&inspect_snap).map_err(|e| e.to_string())?;
    assert!(find_widget(&inspect_val, "inspector.graph.tab.axes").is_some(), "ui.inspect snapshot must expose inspector.graph.tab.axes");
    let canvas_nodes = inspect_snap.canvas_elements.as_ref().ok_or("ui.inspect missing canvas_elements")?;
    assert!(!canvas_nodes.is_empty(), "ui.inspect canvas_elements must be non-empty for rendered broken zero-dose 4PL graph");

    // 4. Selecting segment 1 (zero-dose anchor) disables Scale and Auto/Range with explicit AccessKit disabled_reason.
    scroll_inspector_to(&mut driver, "inspector.graph.axes.segment.select.0")?;
    driver.click_widget_id("inspector.graph.axes.segment.select.0")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.auto")?;
    {
        let auto_btn = driver.frame_meta().find_by_widget_id("inspector.graph.axes.auto").ok_or("missing auto chip")?;
        assert!(!auto_btn.enabled, "Auto chip must disable on zero_dose_anchor segment");
        assert!(
            auto_btn.disabled_reason.as_deref().is_some_and(|r| !r.trim().is_empty()),
            "Auto chip must expose non-empty disabled_reason on zero_dose_anchor segment"
        );
    }

    // 5. Toggle OFF collapses cleanly back to single Log10 segment.
    scroll_inspector_to(&mut driver, "inspector.graph.axes.zero_dose_anchor")?;
    driver.click_widget_id("inspector.graph.axes.zero_dose_anchor")?;
    {
        let gs = driver.state().app.document().graph_sheet(&SheetId::new("g-zero")).ok_or("missing g-zero after toggle off")?;
        assert_eq!(gs.spec.x_axis.segments.len(), 1);
        assert!(!gs.spec.x_axis.segments[0].zero_dose_anchor);
        assert_eq!(gs.spec.x_axis.segments[0].scale, GraphAxisScale::Log10);
    }

    // 6. Re-enable anchor (Segment 2 selected by default) and switch Segment 2 to Linear:
    //    must cleanly drop the anchor and collapse to a 1-segment Linear axis rather than silently rejecting the click.
    scroll_inspector_to(&mut driver, "inspector.graph.axes.zero_dose_anchor")?;
    driver.click_widget_id("inspector.graph.axes.zero_dose_anchor")?;
    scroll_inspector_to(&mut driver, "inspector.graph.scale.Linear")?;
    driver.click_widget_id("inspector.graph.scale.Linear")?;
    {
        let gs = driver.state().app.document().graph_sheet(&SheetId::new("g-zero")).ok_or("missing g-zero after seg2 linear")?;
        assert_eq!(gs.spec.x_axis.segments.len(), 1, "switching Segment 2 to Linear must collapse 2-segment zero-dose axis");
        assert!(!gs.spec.x_axis.segments[0].zero_dose_anchor);
        assert_eq!(gs.spec.x_axis.segments[0].scale, GraphAxisScale::Linear);
        assert!((gs.spec.x_axis.segments[0].length_share - 1.0).abs() < 1e-12);
    }

    assert_clean_frame(&driver, "axes_advanced_zero_dose_anchor_toggle_and_accesskit_parity")
}
