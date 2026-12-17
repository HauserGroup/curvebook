//! Human-path UI tests verifying desktop inspector and preset wiring for Makie-inspired
//! plotting upgrades: `col.raincloud`, `Axes -> Advanced` (`Symlog10`, `Asinh`, `1:1 Data Aspect`),
//! `Heatmap` continuous colour-map controls (`ColorScale`, `color_bins`, `clip_caps`, `nan_color`),
//! and `Layout -> Arrange` (`Protrusion Grid` + `tight_fit` + `Shared Page Legend`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook_doc::{
    AspectMode, ColorChannelMapping, ColorScale, ColumnDesignHint, GraphAxisScale, GraphicalDataObject, SharedLegendPosition, SheetId,
};
use curvebook_palette::Rgba8;
use curvebook_ui_egui::UiApp;
use serde_json::json;

use crate::common::{ShellTestState, TestRes, assert_clean_parity, ensure};
use crate::helpers::{exec, make_sync_driver, scroll_inspector_to, seed_column_app, seed_xy_app, select_sheet_app_synced};
use curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver;

fn assert_clean_frame(driver: &EguiHumanPathDriver<'_, ShellTestState>, label: &str) -> TestRes {
    ensure(driver.state().last_intent_error.is_none(), format!("{label}: intent error: {:?}", driver.state().last_intent_error))?;
    assert_clean_parity(driver, label)
}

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
