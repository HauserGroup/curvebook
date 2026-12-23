#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

//! Five-stage human-path workflow tests covering high-value Graph Inspector controls
//! (`FigureStyle` override & reset, `graph.linkAxes`/`graph.unlinkAxes`, `LegendSpec::mode`,
//! `GraphSpec::hide_excluded_points`, `BracketLabelMode::Custom`, series reorder,
//! `graph.restoreAdvisories`), Page Layout shared linked-grid labels (`F6.6`), and
//! Export Figure dialog defaults/open-folder toggle.

use curvebook_doc::{AxisSlot, BracketLabelMode, GraphKind, GraphSheet, LegendMode, ProjectDocument, ResultSheet, SheetId};
use curvebook_ui_egui::dialogs_canvas::ExportFigureState;
use curvebook_ui_egui::inspect::ScreenshotRegionTarget;
use egui::{Key, Modifiers, Pos2, Vec2};
use serde_json::{Value, json};

use crate::human_wf_common::{
    TestRes, ensure,
    workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun},
};

fn find_graph_for_source(doc: &ProjectDocument, source_id: &SheetId, predicate: impl Fn(&GraphSheet) -> bool) -> Result<SheetId, String> {
    doc.graph_sheets
        .iter()
        .find(|g| g.spec.primary_source_sheet_id == *source_id && predicate(g))
        .map(|g| g.id.clone())
        .ok_or_else(|| format!("missing graph sheet for source `{source_id}`"))
}

fn find_row_col_in_tab(rs: &ResultSheet, tab_id: &str, row_label: &str, col_name: &str) -> Result<(usize, usize, usize), String> {
    let tab_idx = rs.tabs.iter().position(|t| t.id == tab_id).ok_or_else(|| format!("missing tab `{tab_id}`"))?;
    let tab = &rs.tabs[tab_idx];
    let row_idx = tab.row_labels.iter().position(|r| r.contains(row_label)).ok_or_else(|| format!("missing row `{row_label}` in `{tab_id}`"))?;
    let col_idx = tab.column_headers.iter().position(|c| c.contains(col_name)).ok_or_else(|| format!("missing col `{col_name}` in `{tab_id}`"))?;
    Ok((tab_idx, row_idx, col_idx))
}

fn scroll_layout_inspector_to(run: &mut WorkflowRun, wid: &str) -> TestRes {
    let is_clickable = |r: &WorkflowRun| {
        r.frame_meta()
            .find_by_widget_id(wid)
            .is_some_and(|e| e.clipped_rect.is_positive() && e.clipped_rect.width() >= 16.0 && e.clipped_rect.height() >= 16.0)
    };
    if is_clickable(run) {
        return Ok(());
    }
    let anchor = [
        "inspector.layout.share_linked_grid_labels",
        "inspector.layout.section.arrange",
        "inspector.layout.section.page",
        "inspector.layout.section.insert",
        "inspector.layout.grid.1x2",
    ]
    .into_iter()
    .find_map(|id| run.frame_meta().find_by_widget_id(id).map(|e| e.clipped_rect))
    .ok_or_else(|| format!("Page Layout Inspector not open while scrolling to `{wid}`"))?;
    let scroll_pos = Pos2::new(anchor.center().x, 420.0);
    for _ in 0..14 {
        run.wheel(scroll_pos, Vec2::new(0.0, -240.0))?;
        if is_clickable(run) {
            return Ok(());
        }
    }
    for _ in 0..20 {
        run.wheel(scroll_pos, Vec2::new(0.0, 240.0))?;
        if is_clickable(run) {
            return Ok(());
        }
    }
    Err(format!("widget `{wid}` not visible in Page Layout Inspector after scrolling"))
}

fn maybe_capture_shot(run: &mut WorkflowRun, slug: &str) -> TestRes {
    let Ok(dir) = std::env::var("CB_GRAPH_UI_SCREENSHOT_DIR") else {
        return Ok(());
    };
    if dir.trim().is_empty() {
        return Ok(());
    }
    let out_dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let png = run.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
    std::fs::write(out_dir.join(format!("{slug}.png")), png).map_err(|e| e.to_string())?;
    let entries: Vec<Value> = run
        .frame_meta()
        .entries
        .iter()
        .map(|n| {
            json!({
                "widget_id": n.widget_id,
                "role": n.role,
                "label": n.label,
                "enabled": n.enabled,
                "disabled_reason": n.disabled_reason,
                "ellipsized": n.ellipsized,
                "full_label": n.full_label,
                "value": n.value,
                "z_layer": format!("{:?}", n.z_layer),
            })
        })
        .collect();
    let inspect_json = serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join(format!("{slug}_inspect.json")), inspect_json).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn wf_human_graph_inspector_series_axes_legend_brackets_and_figure_style() -> TestRes {
    let mut run = WorkflowRun::start("WF-GRAPH-INSPECTOR-CONTROLS");

    // Stage 1 & 2 (Create + Enter): Two Column tables with 3 groups for ANOVA + pairwise brackets & axis linking.
    let ds1 = run.create_table_via_welcome("welcome.arch.column", "Assay A", &[])?;
    run.click("grid.cell.0.0.0")?;
    run.paste_clipboard("10\t22\t34\n11\t24\t36\n12\t23\t35\n9\t21\t33")?;
    let g1 = find_graph_for_source(run.document(), &ds1, |_| true)?;

    let anova_id = run.run_analyze_entry("One-Way ANOVA", "analyze.entry.stats.one_way_anova")?;

    let ds2 = run.create_table_via_welcome("welcome.arch.column", "Assay B", &[])?;
    run.click("grid.cell.0.0.0")?;
    run.paste_clipboard("8\t19\t30\n9\t20\t31\n10\t18\t29\n7\t21\t32")?;
    let g2 = find_graph_for_source(run.document(), &ds2, |_| true)?;

    // Stage 3 (Configure): Exercise all Graph Inspector controls on `g1`.
    run.select_sheet(&g1)?;
    run.open_menu_and_click("menu.change", &[], "menu.ui.inspector.open")?;

    // 3a. Data tab (Advanced): series reorder (Move Down -> undo -> Move Down -> Move Up) + hide_excluded_points.
    run.ensure_graph_inspector_advanced("data")?;
    {
        let gs = run.document().graph_sheet(&g1).ok_or("missing g1")?;
        ensure(gs.spec.series.len() >= 2, format!("expected >=2 series on g1, got {}", gs.spec.series.len()))?;
        ensure(gs.spec.series[0].data_set_index == 0 && gs.spec.series[1].data_set_index == 1, "expected initial [0, 1] series order")?;
    }
    run.inspector_click("inspector.graph.series_reorder.down")?;
    {
        let gs = run.document().graph_sheet(&g1).ok_or("missing g1")?;
        ensure(
            gs.spec.series[0].data_set_index == 1 && gs.spec.series[1].data_set_index == 0,
            format!("expected [1, 0] after Move Down, got [{}, {}]", gs.spec.series[0].data_set_index, gs.spec.series[1].data_set_index),
        )?;
    }
    run.press_egui_key(Key::Z, Modifiers::COMMAND)?;
    {
        let gs = run.document().graph_sheet(&g1).ok_or("missing g1")?;
        ensure(gs.spec.series[0].data_set_index == 0, "Cmd+Z must undo series reorder")?;
    }
    run.inspector_click("inspector.graph.series_reorder.down")?;
    run.inspector_click("inspector.graph.series_reorder.up")?;
    {
        let gs = run.document().graph_sheet(&g1).ok_or("missing g1")?;
        ensure(gs.spec.series[0].data_set_index == 0, "Move Up must restore series 0 to first slot")?;
    }

    // Show excluded points toggle (`GraphSpec::hide_excluded_points`, affirmative label).
    run.inspector_click("inspector.graph.show_excluded_points")?;
    ensure(
        run.document().graph_sheet(&g1).is_some_and(|g| g.spec.hide_excluded_points),
        "turning off Show excluded points must set hide_excluded_points = true",
    )?;
    let x = run
        .frame_meta()
        .find_by_widget_id("inspector.graph.show_excluded_points")
        .ok_or("missing inspector.graph.show_excluded_points")?
        .clipped_rect
        .center()
        .x;
    run.wheel(Pos2::new(x, 420.0), Vec2::new(0.0, -160.0))?;
    maybe_capture_shot(&mut run, "graph_inspector_data_light")?;
    run.inspector_click("inspector.graph.show_excluded_points")?;
    ensure(
        run.document().graph_sheet(&g1).is_some_and(|g| !g.spec.hide_excluded_points),
        "turning on Show excluded points must set hide_excluded_points = false",
    )?;

    // 3b. Axes tab (Advanced): link & unlink Y axis with `g2`.
    run.click("inspector.graph.tab.axes")?;
    run.ensure_graph_inspector_advanced("axes")?;
    run.inspector_click("inspector.graph.axes.link_with")?;
    run.click("inspector.graph.axes.link_peer.0")?;
    ensure(
        run.document().axis_link_group_for_graph(&g1, AxisSlot::Y).is_some_and(|grp| grp.members.contains(&g2)),
        "linking Y axis must join g1 and g2 in one AxisLinkGroup",
    )?;
    run.scroll_inspector_to("inspector.graph.axes.unlink")?;
    let x = run.frame_meta().find_by_widget_id("inspector.graph.axes.unlink").ok_or("missing inspector.graph.axes.unlink")?.clipped_rect.center().x;
    run.wheel(Pos2::new(x, 420.0), Vec2::new(0.0, -160.0))?;
    maybe_capture_shot(&mut run, "graph_inspector_axes_linked_light")?;
    run.inspector_click("inspector.graph.axes.unlink")?;
    ensure(run.document().axis_link_group_for_graph(&g1, AxisSlot::Y).is_none(), "Unlink Axis must remove g1 from its Y-axis link group")?;

    // 3c. Legend tab: LegendSpec::mode (`DirectIfFits` / `LegendOnly`).
    run.click("inspector.graph.tab.legends")?;
    run.inspector_click("inspector.graph.legend_mode.box_only")?;
    ensure(
        run.document().graph_sheet(&g1).is_some_and(|g| g.spec.legend.mode == LegendMode::LegendOnly),
        "clicking Legend box must set LegendMode::LegendOnly",
    )?;
    maybe_capture_shot(&mut run, "graph_inspector_legend_light")?;
    run.inspector_click("inspector.graph.legend_mode.direct")?;
    ensure(
        run.document().graph_sheet(&g1).is_some_and(|g| g.spec.legend.mode == LegendMode::DirectIfFits),
        "clicking Direct if fits must set LegendMode::DirectIfFits",
    )?;

    // 3d. Annotations tab: Auto-add ANOVA brackets + `BracketLabelMode::Custom` text entry.
    run.click("inspector.graph.tab.annotations")?;
    run.inspector_click("inspector.graph.auto_add_brackets")?;
    ensure(
        run.document().graph_sheet(&g1).is_some_and(|g| !g.spec.comparisons.is_empty()),
        "Auto-Add Brackets must attach pairwise comparison brackets",
    )?;
    run.inspector_click("inspector.graph.bracket_label.custom")?;
    run.inspector_replace_textbox_commit("inspector.graph.bracket_label.custom_text", "p < 0.001 (adj)")?;
    ensure(
        run.document()
            .graph_sheet(&g1)
            .is_some_and(|g| g.spec.comparisons.iter().all(|b| b.label_mode == BracketLabelMode::Custom(String::from("p < 0.001 (adj)")))),
        "custom bracket label text must persist as BracketLabelMode::Custom",
    )?;
    maybe_capture_shot(&mut run, "graph_inspector_annotations_custom_bracket_light")?;

    // 3e. Canvas tab: FigureStyle override & reset + Restore Advisories disabled state.
    run.click("inspector.graph.tab.canvas")?;
    run.inspector_click("inspector.graph.figure_style.toggle")?;
    run.inspector_replace_textbox_commit("inspector.graph.figure_style.title_pt", "16")?;
    ensure(
        run.document().graph_sheet(&g1).is_some_and(|g| g.spec.figure_style.type_roles.title_pt == Some(16.0)),
        "editing Title Size must record FigureStyle type_roles.title_pt = Some(16.0)",
    )?;
    maybe_capture_shot(&mut run, "graph_inspector_canvas_figure_style_light")?;
    run.inspector_click("inspector.graph.figure_style.reset")?;
    ensure(
        run.document().graph_sheet(&g1).is_some_and(|g| !g.spec.figure_style.has_overrides()),
        "Reset Style Overrides must clear all graph-level FigureStyle overrides",
    )?;
    run.scroll_inspector_to("inspector.graph.restore_advisories")?;
    {
        let adv_node =
            run.frame_meta().find_by_widget_id("inspector.graph.restore_advisories").ok_or("missing inspector.graph.restore_advisories button")?;
        ensure(!adv_node.enabled && adv_node.disabled_reason.is_some(), "Restore Advisories must be disabled with reason when none are dismissed")?;
    }

    // Stage 4 (Verify): Cross-check ANOVA result + graph against fresh headless Session oracle.
    let ref_ds1 = run.document().data_sheet(&ds1).ok_or("missing ds1")?.clone();
    let ref_ds1_id = ref_ds1.id.clone();
    run.verify_reference(
        ReferenceSpec::for_result(anova_id.clone(), move |sess| {
            sess.execute("analysis.run", json!({ "source_sheet_id": ref_ds1_id.as_str(), "kind": "one_way_anova" })).map_err(|e| e.to_string())?;
            let g_val = serde_json::to_value(GraphKind::Column).map_err(|e| e.to_string())?;
            sess.execute("graph.create", json!({ "data_sheet_id": ref_ds1_id.as_str(), "kind": g_val })).map_err(|e| e.to_string())?;
            Ok(())
        })
        .with_reference_sheet(ref_ds1)?
        .with_graph(g1.clone())
        .scalar("Welch W", None, 1e-4, 1e-4),
    )?;

    // Stage 5 (LiveEdit): Perturb an upstream cell in Assay A and verify ANOVA Welch W & graph SVG update live.
    run.live_edit_all(
        LiveEditTarget::sheet_grid_cell(ds1, 0, 2, 0, "65"),
        vec![LiveEditExpectation::scalar_changed(anova_id, "Welch W", None, 1e-3), LiveEditExpectation::graph_svg_changed(g1)],
    )?;

    run.finish()
}

#[test]
fn wf_human_layout_shared_grid_labels_and_export_figure_defaults() -> TestRes {
    let mut run = WorkflowRun::start("WF-LAYOUT-GRID-LABELS-AND-EXPORT");

    // Stage 1 & 2 (Create + Enter): Two XY tables + Descriptive Stats oracle.
    let ds1 = run.create_table_via_welcome("welcome.arch.xy", "Dose Curve A", &[])?;
    run.click("grid.xcell.0.0")?;
    run.paste_clipboard("1\t10\n2\t20\n4\t38\n8\t72")?;
    let g1 = find_graph_for_source(run.document(), &ds1, |_| true)?;
    let desc_id = run.run_analyze_entry("descriptive", "analyze.entry.stats.descriptive")?;

    let ds2 = run.create_table_via_welcome("welcome.arch.xy", "Dose Curve B", &[])?;
    run.click("grid.xcell.0.0")?;
    run.paste_clipboard("1\t12\n2\t25\n4\t45\n8\t80")?;
    let g2 = find_graph_for_source(run.document(), &ds2, |_| true)?;

    // Stage 3 (Configure): Link Y axes, build 1×2 layout, configure F6.6 shared grid labels, and test Export Figure defaults.
    run.select_sheet(&g1)?;
    run.open_menu_and_click("menu.change", &[], "menu.ui.inspector.open")?;
    run.click("inspector.graph.tab.axes")?;
    run.ensure_graph_inspector_advanced("axes")?;
    run.inspector_click("inspector.graph.axes.link_with")?;
    run.click("inspector.graph.axes.link_peer.0")?;

    run.open_menu_and_click("menu.insert", &[], "menu.layout.create")?;
    let ls_id = run.document().layout_sheets.last().map(|l| l.id.clone()).ok_or("missing created LayoutSheet")?;
    run.select_sheet(&ls_id)?;
    scroll_layout_inspector_to(&mut run, "inspector.layout.section.page")?;
    run.click("inspector.layout.section.page")?;
    scroll_layout_inspector_to(&mut run, "studio.layout.add_panel.0")?;
    run.click("studio.layout.add_panel.0")?;
    scroll_layout_inspector_to(&mut run, "studio.layout.add_panel.1")?;
    run.click("studio.layout.add_panel.1")?;
    scroll_layout_inspector_to(&mut run, "inspector.layout.grid.1x2")?;
    run.click("inspector.layout.grid.1x2")?;

    // Toggle F6.6 shared linked-grid axis labels off -> on, then configure row/col labels + panel opt-out.
    scroll_layout_inspector_to(&mut run, "inspector.layout.share_linked_grid_labels")?;
    run.click("inspector.layout.share_linked_grid_labels")?;
    ensure(
        run.document().layout_sheet(&ls_id).is_some_and(|l| !l.spec.share_linked_grid_labels),
        "clicking inspector.layout.share_linked_grid_labels must turn share_linked_grid_labels off",
    )?;
    run.click("inspector.layout.share_linked_grid_labels")?;
    ensure(
        run.document().layout_sheet(&ls_id).is_some_and(|l| l.spec.share_linked_grid_labels),
        "clicking inspector.layout.share_linked_grid_labels again must turn share_linked_grid_labels back on",
    )?;
    scroll_layout_inspector_to(&mut run, "inspector.layout.row_labels")?;
    run.replace_textbox("inspector.layout.row_labels", "Cohort 1")?;
    run.press_egui_key(Key::Enter, Modifiers::NONE)?;
    scroll_layout_inspector_to(&mut run, "inspector.layout.col_labels")?;
    run.replace_textbox("inspector.layout.col_labels", "Curve A, Curve B")?;
    run.press_egui_key(Key::Enter, Modifiers::NONE)?;
    scroll_layout_inspector_to(&mut run, "inspector.layout.keep_own_axis_labels.1")?;
    run.click("inspector.layout.keep_own_axis_labels.1")?;
    {
        let ls = run.document().layout_sheet(&ls_id).ok_or("missing layout sheet")?;
        ensure(ls.spec.share_linked_grid_labels, "share_linked_grid_labels must be enabled")?;
        ensure(ls.spec.row_labels == vec![String::from("Cohort 1")], format!("unexpected row_labels: {:?}", ls.spec.row_labels))?;
        ensure(
            ls.spec.col_labels == vec![String::from("Curve A"), String::from("Curve B")],
            format!("unexpected col_labels: {:?}", ls.spec.col_labels),
        )?;
        let panel1_id = ls.spec.items.get(1).ok_or("missing panel 1")?.id();
        ensure(ls.spec.panel_keeps_own_axis_labels(panel1_id), format!("panel `{panel1_id}` should opt out via keep_own_axis_label_panel_ids"))?;
    }
    scroll_layout_inspector_to(&mut run, "inspector.layout.keep_own_axis_labels.1")?;
    let x = run
        .frame_meta()
        .find_by_widget_id("inspector.layout.keep_own_axis_labels.1")
        .ok_or("missing inspector.layout.keep_own_axis_labels.1")?
        .clipped_rect
        .center()
        .x;
    let p = Pos2::new(x, 420.0);
    run.wheel(p, Vec2::new(0.0, -240.0))?;
    run.wheel(p, Vec2::new(0.0, -240.0))?;
    maybe_capture_shot(&mut run, "page_layout_shared_grid_labels_light")?;

    // Export Figure dialog: verify open-folder toggle (inside More options) + Restore Original Defaults.
    run.open_menu_and_click("menu.file", &["menu.file.export"], "menu.ui.export.figure.open")?;
    run.click("export.fmt.png")?;
    run.click("export.transparent_bg")?;
    run.click("export.more_options_toggle")?;
    run.click("export.open_folder_after_export")?;
    {
        let ef = &run.app().canvas_dialogs.export_figure;
        ensure(ef.transparent_bg && ef.open_folder_after_export, "expected transparent_bg & open_folder_after_export to be enabled")?;
        let restore_btn = run.frame_meta().find_by_widget_id("export.restore_defaults").ok_or("missing export.restore_defaults")?;
        ensure(restore_btn.enabled, "Restore Original Defaults must be enabled after modifying export settings")?;
    }
    maybe_capture_shot(&mut run, "export_figure_dialog_light")?;

    run.click("export.restore_defaults")?;
    {
        let ef = &run.app().canvas_dialogs.export_figure;
        let mut expected_default = ExportFigureState::default();
        expected_default.seed_from_sheet(run.document(), &ls_id);
        ensure(*ef == expected_default, format!("expected sheet-seeded default {expected_default:?} after restore, got {ef:?}"))?;
        let restore_btn = run.frame_meta().find_by_widget_id("export.restore_defaults").ok_or("missing export.restore_defaults after reset")?;
        ensure(!restore_btn.enabled && restore_btn.disabled_reason.is_some(), "Restore Original Defaults must disable with reason once restored")?;
    }
    run.click("modal.cancel")?;

    // Stage 4 (Verify): Compare Descriptive Stats + graph against fresh headless Session oracle.
    let ref_ds1 = run.document().data_sheet(&ds1).ok_or("missing ds1")?.clone();
    let ref_ds1_id = ref_ds1.id.clone();
    let (tab_idx, mean_row, col0) = {
        let rs = run.document().result_sheet(&desc_id).ok_or("missing desc_id")?;
        find_row_col_in_tab(rs, "desc-summary", "Mean", "A")?
    };
    run.verify_reference(
        ReferenceSpec::for_result(desc_id.clone(), move |sess| {
            sess.execute("analysis.run", json!({ "source_sheet_id": ref_ds1_id.as_str(), "kind": "descriptive_stats" }))
                .map_err(|e| e.to_string())?;
            let g_val = serde_json::to_value(GraphKind::Xy).map_err(|e| e.to_string())?;
            sess.execute("graph.create", json!({ "data_sheet_id": ref_ds1_id.as_str(), "kind": g_val })).map_err(|e| e.to_string())?;
            Ok(())
        })
        .with_reference_sheet(ref_ds1)?
        .with_graph(g1.clone())
        .tab_cell(tab_idx, mean_row, col0, 1e-6, 1e-6),
    )?;

    // Stage 5 (LiveEdit): Perturb an upstream cell in Dose Curve A and confirm reactive recompute.
    let _ = g2;
    run.live_edit_all(
        LiveEditTarget::sheet_grid_cell(ds1, 3, 0, 0, "140"),
        vec![LiveEditExpectation::tab_cell_changed(desc_id, tab_idx, mean_row, col0), LiveEditExpectation::graph_svg_changed(g1)],
    )?;

    run.finish()
}
