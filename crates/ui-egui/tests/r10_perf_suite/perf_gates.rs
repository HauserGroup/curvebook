//! Native egui latency, startup, and 1M-cell virtualization performance budget gates.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::common::{TestRes, build_mv_sheet, ensure, new_shell_app, run_cmd};
use crate::human_wf_common::{EguiWfHarness, default_viewport};
use curvebook_chart::compile_graph;
use curvebook_doc::{
    Cell, ColorChannelMapping, DataSheet, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, GraphSheet, GraphSpec, GraphicalDataObject, GroupedTable,
    MultivariateGraphEncoding, MultivariatePlotMode, ProjectDocument, ReplicateOverlayStyle, SheetId, SizeChannelMapping, SubcolumnMode,
    SummaryMeasure, TableArchetype, VariableRole, WhiskerMethod,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId};
use curvebook_render::RenderTargetSpec;
use curvebook_ui_egui::text_bridge::DesktopTextMeasurer;
use curvebook_ui_egui::{ScreenshotRegionTarget, UiApp, ViewportMetrics};
use egui::Vec2;
use serde_json::json;
use std::time::Instant;

// ===========================================================================
// Cold Startup (< 3s) and 10k-Row MV Categorical Summary Latency Budgets
// ===========================================================================

fn desktop_metrics(scale_factor: f64) -> ViewportMetrics {
    ViewportMetrics { logical_width: 1280.0, logical_height: 800.0, scale_factor }
}

fn target_spec_for_metrics(metrics: ViewportMetrics) -> RenderTargetSpec {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let dpi = (metrics.clamped_scale_factor() * 96.0).round().clamp_or_lo(72.0, 384.0) as u16;
    RenderTargetSpec { width_px: metrics.physical_width_px(), height_px: metrics.physical_height_px(), dpi }
}

fn select_sheet(app: &mut UiApp, id: &str) -> TestRes {
    run_cmd(app, "sheet.select", json!({ "sheet_id": id }))?;
    app.nav.welcome.open = false;
    let doc = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc, &SheetId::from(id));
    app.canvas_dialogs.close_dialog();
    app.sync_views();
    Ok(())
}

// ---------------------------------------------------------------------------
// 4. R10.22 bullet 1 Cold-to-First-Frame Startup (< 3 s)
// ---------------------------------------------------------------------------

#[test]
fn r10_22_b1_cold_startup_under_3s_budget() -> TestRes {
    let target = target_spec_for_metrics(desktop_metrics(1.0));
    let t_cold = Instant::now();
    let _measurer = DesktopTextMeasurer::new();
    let mut app = UiApp::new();
    let frame = app.render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("cold render: {e}"))?;
    let cold_ms = t_cold.elapsed().as_secs_f64() * 1000.0;
    ensure(frame.width_px == 1280 && frame.height_px == 800 && !frame.rgba.is_empty(), "cold frame wrong size or empty")?;

    let t_warm = Instant::now();
    let _ = UiApp::new().render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("warm render: {e}"))?;
    let warm_ms = t_warm.elapsed().as_secs_f64() * 1000.0;
    eprintln!("[R10.22 b1 egui] cold_startup={cold_ms:.2} ms, app_first_frame={warm_ms:.2} ms (release budget < 3000.0 ms)");
    if !cfg!(debug_assertions) {
        ensure(cold_ms < 3000.0, format!("cold startup {cold_ms:.2} ms exceeded 3000 ms release budget"))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 5. R10.22 bullet 2 High-Point / Many-Level MV Categorical Summary Latency
// ---------------------------------------------------------------------------

fn categorical_summary_gdo(mode: &str, summary: SummaryMeasure) -> GraphicalDataObject {
    let swatch = PaletteId::OkabeIto.color_at(0);
    let marker = MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: MarkerFillMode::Filled,
        size_pt: 3.5,
        fill_color: swatch,
        stroke_color: swatch,
        stroke_width_pt: 0.8,
    };
    match mode {
        "Strip" => GraphicalDataObject::AlignedDotPlot { summary, marker, show_crossbar: true },
        "Bar" => GraphicalDataObject::BarWithReplicates {
            summary,
            fill_color: swatch.with_alpha(200),
            border_color: swatch,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        },
        "Box" => GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: swatch.with_alpha(180),
            stroke_color: swatch,
            show_outliers: true,
            show_all_points: false,
        },
        "Violin" => GraphicalDataObject::Violin {
            fill_color: swatch.with_alpha(180),
            stroke_color: swatch,
            clip_to_observed_range: true,
            show_median_and_quartiles: true,
            half_violin_with_points: false,
        },
        _ => GraphicalDataObject::BeforeAfterLines { marker: Some(marker), line_color: swatch, stroke_width_pt: 1.1 },
    }
}

fn build_large_mv_categorical_app(rows: usize, levels: usize) -> Result<UiApp, String> {
    let level_labels: Vec<String> = (0..levels).map(|i| format!("G{}-S{}", (i / 4) + 1, (i % 4) + 1)).collect();
    let cohorts = ["ArmA", "ArmB", "ArmC", "ArmD", "ArmE"];
    let data_mv = build_mv_sheet(
        "data-mv-big",
        "10k MV Assay",
        &[
            ("GroupSub", VariableRole::Categorical),
            ("Response", VariableRole::Continuous),
            ("Cohort", VariableRole::Categorical),
            ("SubjectId", VariableRole::Categorical),
        ],
        rows,
        |mv| {
            for r in 0..rows {
                let (lvl, subj) = (r % levels, r / levels);
                let phase = f64::from(u32::try_from(lvl).unwrap_or(0)) * 3.1 + f64::from(u32::try_from(r % 17).unwrap_or(0)) * 0.45;
                mv.variables[0].cells[r] = Cell::text(&level_labels[lvl]);
                mv.variables[1].cells[r] = Cell::number(25.0 + phase);
                mv.variables[2].cells[r] = Cell::text(cohorts[lvl % cohorts.len()]);
                mv.variables[3].cells[r] = Cell::text(format!("Subj-{subj:04}"));
            }
        },
    )?;
    let mut graph_mv = GraphSheet::new_uninitialized_for_data("graph-mv-big", &data_mv).map_err(|e| e.to_string())?;
    graph_mv.initialized = true;
    graph_mv.spec = GraphSpec::default_for_data_sheet(&data_mv);
    graph_mv.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary {
            gdo: categorical_summary_gdo("Strip", SummaryMeasure::Mean),
            y_error_bars: Some(ErrorBarSpec {
                metric: ErrorBarMetric::Sd,
                direction: ErrorBarDirection::Both,
                dash_style: Some(LineDashStyle::Solid),
                stroke_width_pt: Some(1.0),
                cap_width_pt: Some(4.0),
                color: None,
                small_n: Default::default(),
            }),
        },
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 2, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: Some(3),
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mut doc = ProjectDocument::new("MV Categorical Benchmark").map_err(|e| e.to_string())?;
    doc.add_data_sheet(data_mv).map_err(|e| e.to_string())?;
    doc.add_graph_sheet(graph_mv).map_err(|e| e.to_string())?;
    let mut app = new_shell_app(doc);
    select_sheet(&mut app, "graph-mv-big")?;
    Ok(app)
}

#[test]
fn r10_22_b2_mv_categorical_summary_10k_rows_20plus_levels_latency() -> TestRes {
    let (rows, levels) = (10_080usize, 24usize);
    ensure(rows >= 10_000 && levels >= 20, "benchmark dimensions below R10.22 requirement")?;
    let mut app = build_large_mv_categorical_app(rows, levels)?;
    let base_target = target_spec_for_metrics(desktop_metrics(1.0));
    let resize_target = target_spec_for_metrics(ViewportMetrics { logical_width: 1440.0, logical_height: 900.0, scale_factor: 1.0 });
    let _ = app.render_egui_shell_rgba(base_target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("warmup: {e}"))?;

    let frame_budget_ms = 50.0;
    let mut over_budget = Vec::new();
    let compile_and_render = |app: &mut UiApp, target: RenderTargetSpec, tag: &str| -> Result<(f64, f64), String> {
        let t_c = Instant::now();
        let gs = app.document().graph_sheet(&SheetId::from("graph-mv-big")).ok_or("missing gs")?;
        let sc = compile_graph(gs, app.document()).map_err(|e| format!("{tag} compile: {e}"))?;
        let c_ms = t_c.elapsed().as_secs_f64() * 1000.0;
        let t_r = Instant::now();
        let img = app.render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).map_err(|e| format!("{tag} render: {e}"))?;
        let r_ms = t_r.elapsed().as_secs_f64() * 1000.0;
        ensure(!sc.primitives.is_empty() && !img.rgba.is_empty(), format!("{tag}: empty output"))?;
        Ok((c_ms, r_ms))
    };

    for (idx, mode) in ["Strip", "Bar", "Box", "Violin", "BeforeAfter"].iter().enumerate() {
        let mut enc =
            app.document().graph_sheet(&SheetId::from("graph-mv-big")).and_then(|g| g.spec.multivariate.clone()).ok_or("missing mv encoding")?;

        // 1. CREATE
        enc.plot_mode = MultivariatePlotMode::CategoricalSummary {
            gdo: categorical_summary_gdo(mode, SummaryMeasure::Mean),
            y_error_bars: Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() }),
        };
        let t_create = Instant::now();
        run_cmd(&mut app, "graph.setSpec", json!({ "sheet_id": "graph-mv-big", "multivariate": enc }))?;
        let (compile_ms, render_ms) = compile_and_render(&mut app, base_target, &format!("{mode} create"))?;
        let create_ms = t_create.elapsed().as_secs_f64() * 1000.0;

        // 2. UPDATE
        enc.plot_mode = MultivariatePlotMode::CategoricalSummary {
            gdo: categorical_summary_gdo(mode, SummaryMeasure::Median),
            y_error_bars: Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() }),
        };
        let t_update = Instant::now();
        run_cmd(&mut app, "table.setCell", json!({ "sheet_id": "data-mv-big", "row": idx, "col": 1, "subcol": 0, "value": 42.5 + (idx as f64) }))?;
        run_cmd(&mut app, "graph.setSpec", json!({ "sheet_id": "graph-mv-big", "multivariate": enc }))?;
        let _ = compile_and_render(&mut app, base_target, &format!("{mode} update"))?;
        let update_ms = t_update.elapsed().as_secs_f64() * 1000.0;

        // 3. RESIZE
        let t_resize = Instant::now();
        run_cmd(&mut app, "graph.setSpec", json!({ "sheet_id": "graph-mv-big", "spec": { "canvas_size_pt": { "width": 520.0, "height": 340.0 } } }))?;
        let _ = compile_and_render(&mut app, resize_target, &format!("{mode} resize"))?;
        let resize_ms = t_resize.elapsed().as_secs_f64() * 1000.0;

        eprintln!(
            "[R10.22 b2 MV Categorical 10080r x 24lv egui] mode={mode:<11} create={create_ms:6.2} ms (c={compile_ms:5.2}/r={render_ms:5.2})  update={update_ms:6.2} ms  resize={resize_ms:6.2} ms  (budget <= {frame_budget_ms:.0} ms)"
        );
        if !cfg!(debug_assertions) {
            for (phase, ms) in [("create", create_ms), ("update", update_ms), ("resize", resize_ms)] {
                if ms > frame_budget_ms {
                    over_budget.push(format!("{mode} {phase} {ms:.2} ms > {frame_budget_ms} ms"));
                }
            }
        }
    }
    ensure(over_budget.is_empty(), over_budget.join("; "))
}

// ===========================================================================
// 1M-Cell Virtualized Grouped Grid Frame Budget
// ===========================================================================

#[test]
fn r10_22_one_million_cell_virtualized_grid_frame_budget() {
    let mut doc = ProjectDocument::default();
    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(4), 250, 1_000).expect("1M grouped table");
    for (g_idx, group) in grouped.data_sets.iter_mut().enumerate() {
        group.title = format!("Cohort {}", g_idx + 1);
        for (r_idx, row) in group.cells.iter_mut().enumerate() {
            for (s_idx, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(((g_idx * 4 + s_idx) as f64) * 0.1 + (r_idx as f64));
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("tbl-1m", "Mega Assay 1M", TableArchetype::Grouped(grouped)).expect("sheet")).expect("add 1M sheet");
    doc.select_in_navigator(&SheetId::from("tbl-1m")).expect("select 1M sheet");

    let mut app = new_shell_app(doc);
    let img = app
        .render_egui_shell_rgba(RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
        .expect("render 1M");
    assert_eq!(img.width_px, 1280);
    assert_eq!(img.height_px, 800);

    let mut h = EguiWfHarness::from_app(app, default_viewport());
    let first_cell_rect = h.driver.frame_meta().find_by_widget_id("grid.cell.0.0.0").expect("visible grid.cell.0.0.0").clipped_rect;
    let grid_pos = first_cell_rect.center();
    let (mut max_ms, mut total_ms, frame_count) = (0.0_f64, 0.0_f64, 24usize);
    for step in 0..frame_count {
        let t0 = Instant::now();
        if step > 0 {
            h.driver.wheel_at(grid_pos, Vec2::new(0.0, -48.0)).expect("wheel 1M grid");
        } else {
            h.driver.run_settled();
        }
        let dt_ms = t0.elapsed().as_secs_f64() * 1_000.0;
        total_ms += dt_ms;
        max_ms = max_ms.max(dt_ms);
    }
    let scrolled_away =
        h.driver.frame_meta().find_by_widget_id("grid.cell.0.0.0").is_none_or(|e| (e.clipped_rect.top() - first_cell_rect.top()).abs() > 1.0);
    assert!(scrolled_away, "1M-cell virtualized grid failed to scroll across 24 wheel steps");
    let mean_ms = total_ms / (frame_count as f64);
    if !cfg!(debug_assertions) {
        assert!(max_ms <= 16.67 && mean_ms <= 16.67, "1M grid frame budget exceeded in release: max={max_ms:.2}ms mean={mean_ms:.2}ms");
    }
}

#[test]
fn quick_stats_50k_cells_perf_budget() -> TestRes {
    use curvebook_doc::{ColumnDesignHint, ColumnTable};
    use curvebook_tools::GridCellCoord;
    use curvebook_ui_egui::egui_shell::status_footer::{QUICK_STATS_CELL_CAP, QuickStatsCache, compute_cached_quick_stats};

    let mut table =
        ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, 1, 60_000).map_err(|e| e.to_string())?;
    for r in 0..60_000 {
        table.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
    }
    let mut doc = ProjectDocument::new("50k Perf").map_err(|e| e.to_string())?;
    doc.add_data_sheet(DataSheet::new("col-50k", "Big Sheet", TableArchetype::Column(table)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    doc.select_in_navigator(&SheetId::new("col-50k")).map_err(|e| e.to_string())?;
    let mut app = new_shell_app(doc);
    app.grid.select_single_for_sheet(&SheetId::new("col-50k"), GridCellCoord::new(0, 0, 0));
    if let Some(ds50) = app.document().data_sheet(&SheetId::new("col-50k")).cloned() {
        app.grid.extend_shift_range(&ds50, GridCellCoord::new(49_999, 0, 0));
    }

    let mut cache = QuickStatsCache::default();
    let t0 = Instant::now();
    let stats = compute_cached_quick_stats(&app, &mut cache).clone();
    let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(stats.n, QUICK_STATS_CELL_CAP);

    let mut miss_ms = Vec::with_capacity(5);
    for shift in 1..=5_usize {
        app.grid.tool.select_single(GridCellCoord::new(shift, 0, 0));
        app.grid.tool.extend_selection(GridCellCoord::new(shift + 49_999, 0, 0));
        let ts = Instant::now();
        let next = compute_cached_quick_stats(&app, &mut cache);
        miss_ms.push(ts.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(next.n, QUICK_STATS_CELL_CAP);
    }
    miss_ms.sort_by(f64::total_cmp);

    let count_before = cache.recompute_count;
    let t1 = Instant::now();
    for _ in 0..1_000 {
        assert_eq!(compute_cached_quick_stats(&app, &mut cache).n, QUICK_STATS_CELL_CAP);
    }
    let cached_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(cache.recompute_count, count_before);

    if !cfg!(debug_assertions) {
        assert!(
            first_ms < 25.0 && miss_ms[2] < 0.5 && cached_ms < 0.5,
            "Quick-Stats release timing budget exceeded: first={first_ms:.3} ms, median_miss={:.3} ms, 1k_cached={cached_ms:.3} ms",
            miss_ms[2]
        );
    }
    Ok(())
}
