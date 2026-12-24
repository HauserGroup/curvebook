//! Large-project and interactive responsiveness stress benchmarks & regression checks:
//!   (a) 50+ sheet project (sheet switching, Leading Dock/Navigator rendering, project recalc)
//!   (b) 100k-row data grids (initial & steady frame, wheel scroll, hit-testing, column stats)
//!   (c) multi-panel Page Layouts (compile + software raster + interactive drag/HUD frame)
//!   (d) rapid undo/redo bursts (large document + saved checkpoints + atomic groups)
//!   (e) live cell typing / editing on large sheets
//!   (f) 1M-cell (1000x1000) Column repeated interactive cell edits
#![forbid(unsafe_code)]

use std::time::Instant;

use curvebook::desktop_host::{DesktopHostConfig, DesktopHostRuntime, DesktopWindowId};
use curvebook::gui_window::{CurveBookNativeApp, build_egui_font_definitions};
use curvebook_chart::compile_layout;
use curvebook_doc::{
    Cell, ColumnDesignHint, ColumnTable, DataSheet, LayoutItem, LayoutSheet, LayoutSpec, MultipleVariablesTable, ProjectDocument, RectPt, SheetId,
    SubcolumnMode, TableArchetype, VariableSource, XyTable,
};
use curvebook_engine::Session;
use curvebook_render::{RenderTargetSpec, render_scene};
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame;
use curvebook_ui_egui::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::workspace_nav::NavigatorNestingMode;
use eframe::egui;
use serde_json::json;

#[derive(Debug, Clone, Copy)]
struct StatsSummary {
    mean_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
}

impl StatsSummary {
    fn from_ms(mut samples: Vec<f64>) -> Self {
        samples.sort_by(f64::total_cmp);
        let n = samples.len().max(1);
        Self {
            mean_ms: samples.iter().sum::<f64>() / (n as f64),
            p50_ms: samples[n / 2],
            p95_ms: samples[((n - 1) * 95) / 100],
            max_ms: samples.last().copied().unwrap_or(0.0),
        }
    }
}

fn measure_n<E>(n: usize, mut f: impl FnMut(usize) -> Result<(), E>) -> Result<Vec<f64>, E> {
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t0 = Instant::now();
        f(i)?;
        out.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(out)
}

fn build_native_bench_app(doc: ProjectDocument) -> Result<(egui::Context, CurveBookNativeApp, DesktopWindowId), String> {
    let viewport = ViewportMetrics::new(1440.0, 900.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
        in_window_menus: true,
        new_instance: true,
        initial_viewport: viewport,
        ..DesktopHostConfig::default()
    });
    let win_id = rt.open_window_with_session(Session::from_document(doc), viewport, false)?;
    let ctx = egui::Context::default();
    ctx.set_fonts(build_egui_font_definitions(None));
    Ok((ctx, CurveBookNativeApp::new(rt, win_id, None), win_id))
}

fn step_native_frame(ctx: &egui::Context, app: &mut CurveBookNativeApp, sim_time: &mut f64, events: Vec<egui::Event>) -> f64 {
    *sim_time += 1.0 / 60.0;
    let t0 = Instant::now();
    let mut ev_opt = Some(events);
    for _ in 0..4 {
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
            time: Some(*sim_time),
            predicted_dt: 1.0 / 60.0,
            focused: true,
            events: ev_opt.take().unwrap_or_default(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_input, |ui| app.step_ui(ui));
        let discard = out.platform_output.requested_discard();
        let _ = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
        out.textures_delta.clear();
        if !discard {
            break;
        }
        *sim_time += 1.0 / 60.0;
    }
    t0.elapsed().as_secs_f64() * 1000.0
}

fn build_60_sheet_project(rows_per_sheet: usize) -> Result<ProjectDocument, Box<dyn std::error::Error>> {
    let mut s = Session::new();
    for i in 0..20 {
        let (ds_id, kind) = (format!("ds-{i}"), if i % 3 == 0 { "xy" } else { "column" });
        s.execute(
            "sheet.createData",
            json!({ "sheet_id": ds_id, "title": format!("Dataset {i:02}"), "kind": kind, "cols": 3, "rows": rows_per_sheet, "auto_graph": false }),
        )?;
        let cap = rows_per_sheet.min(200);
        if kind == "xy" {
            let xs: Vec<f64> = (0..cap).map(|r| r as f64 * 0.5).collect();
            let ys: Vec<Vec<f64>> = (0..cap).map(|r| vec![(r as f64) * 0.8 + i as f64, (r as f64) * 1.1, (r as f64) * 1.3]).collect();
            s.execute("table.setXCells", json!({ "sheet_id": ds_id, "values": xs }))?;
            s.execute("table.setCells", json!({ "sheet_id": ds_id, "rows": ys }))?;
        } else {
            let ys: Vec<Vec<f64>> = (0..cap).map(|r| vec![10.0 + r as f64, 15.0 + r as f64, 20.0 + r as f64]).collect();
            s.execute("table.setCells", json!({ "sheet_id": ds_id, "rows": ys }))?;
            s.execute("stats.run", json!({ "source_sheet_id": ds_id, "sheet_id": format!("res-{i}"), "kind": "unpaired_t" }))?;
        }
        s.execute("graph.create", json!({ "sheet_id": format!("gs-{i}"), "data_sheet_id": ds_id, "title": format!("Graph {i:02}") }))?;
    }
    for l in 0..4 {
        let lid = format!("lay-{l}");
        s.execute("layout.create", json!({ "sheet_id": lid, "title": format!("Layout {l}") }))?;
        for (idx, x) in [(l * 3, 20.0), (l * 3 + 1, 280.0)] {
            s.execute("layout.addPanel", json!({ "sheet_id": lid, "graph_sheet_id": format!("gs-{idx}"), "bounds_pt": { "x": x, "y": 20.0, "width": 240.0, "height": 180.0 } }))?;
        }
    }
    let doc = s.document().clone();
    assert!(doc.total_sheet_count() >= 55);
    Ok(doc)
}

fn build_100k_grid_doc(rows: usize) -> Result<ProjectDocument, Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::default();
    let mut mv = MultipleVariablesTable::new(6, rows)?;
    for c in 0..5 {
        mv.variables[c].title = format!("Var {}", c + 1);
        for r in 0..rows {
            mv.variables[c].cells[r] = Cell::number(((r % 997) as f64) * 0.25 + (c as f64));
        }
    }
    mv.variables[5].title = String::from("CalcSum");
    mv.variables[5].source = VariableSource::Calculated { formula: String::from("[Var 1] + [Var 2]") };
    for r in 0..rows {
        mv.variables[5].cells[r] = Cell::number(((r % 997) as f64) * 0.5 + 1.0);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::from("mv-100k"), "100k MV Assay", TableArchetype::MultipleVariables(mv))?)?;
    doc.select_in_navigator(&SheetId::from("mv-100k"))?;
    Ok(doc)
}

fn build_multipanel_layout_doc(panel_count: usize, pts: usize) -> Result<ProjectDocument, Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::default();
    let mut xy = XyTable::new(SubcolumnMode::Single, 3, pts)?;
    for r in 0..pts {
        xy.x_cells[r][0] = Cell::number((r as f64) * 0.1);
        for c in 0..3 {
            xy.data_sets[c].cells[r][0] = Cell::number(((r as f64) * 0.05 + c as f64).sin() * 50.0 + 50.0);
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::from("xy-src"), "Curve Data", TableArchetype::Xy(xy))?)?;

    let mut s = Session::from_document(doc);
    let mut items = Vec::with_capacity(panel_count);
    for idx in 0..panel_count {
        let gid = format!("gs-{idx}");
        s.execute("graph.create", json!({ "sheet_id": gid, "data_sheet_id": "xy-src", "title": format!("Response {idx}") }))?;
        items.push(LayoutItem::LiveGraph {
            id: format!("panel-{idx}"),
            graph_sheet_id: SheetId::from(gid),
            bounds_pt: RectPt::new(24.0 + ((idx % 4) as f64) * 145.0, 24.0 + ((idx / 4) as f64) * 120.0, 130.0, 105.0),
            scale_percent: 100.0,
            badge_override: None,
        });
    }
    let mut doc = s.document().clone();
    doc.add_layout_sheet(LayoutSheet::new(
        SheetId::from("lay-multi"),
        "Multi-Panel Figure",
        LayoutSpec { items, align_plot_origins: true, ..LayoutSpec::default() },
    )?)?;
    doc.select_in_navigator(&SheetId::from("lay-multi"))?;
    Ok(doc)
}

#[test]
fn stress_profile_all_five_scenarios() -> Result<(), Box<dyn std::error::Error>> {
    let is_release = !cfg!(debug_assertions);
    let rows_100k = 100_000 / if is_release { 1 } else { 4 };

    // (a) 50+ Sheet Project
    {
        let doc = build_60_sheet_project(if is_release { 500 } else { 50 })?;
        let sheet_ids: Vec<SheetId> = doc
            .data_sheets
            .iter()
            .map(|s| s.id.clone())
            .chain(doc.result_sheets.iter().map(|s| s.id.clone()))
            .chain(doc.graph_sheets.iter().map(|s| s.id.clone()))
            .take(20)
            .collect();
        let (ctx, mut app, win_id) = build_native_bench_app(doc.clone())?;
        app.runtime_mut().window_mut(win_id)?.app_mut().nav.nesting_mode = NavigatorNestingMode::NestedResultsUnderData;
        app.runtime_mut().window_mut(win_id)?.app_mut().sync_views();
        let mut sim = 1.0_f64;
        let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);
        let sw = StatsSummary::from_ms(measure_n(sheet_ids.len(), |i| -> Result<(), Box<dyn std::error::Error>> {
            let _ = app.runtime_mut().window_mut(win_id)?.app_mut().execute_command("sheet.select", json!({ "sheet_id": sheet_ids[i].as_str() }))?;
            let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);
            Ok(())
        })?);
        let t_rec = Instant::now();
        Session::from_document(doc).recalculate_all()?;
        println!(
            "[Scenario A] switch mean={:.3}ms p50={:.3}ms p95={:.3}ms max={:.3}ms | recalc={:.3}ms",
            sw.mean_ms,
            sw.p50_ms,
            sw.p95_ms,
            sw.max_ms,
            t_rec.elapsed().as_secs_f64() * 1000.0
        );
        if is_release {
            assert!(sw.mean_ms < 10.0, "Scenario A regressed: {:.3}ms", sw.mean_ms);
        }
    }

    // (b) 100k-Row Data Grids
    {
        let doc = build_100k_grid_doc(rows_100k)?;
        let (ctx, mut app, _) = build_native_bench_app(doc.clone())?;
        let mut sim = 1.0_f64;
        let init_ms = step_native_frame(&ctx, &mut app, &mut sim, vec![]);
        let cell_pt = app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").map(|e| e.clipped_rect.center()).unwrap_or(egui::pos2(450.0, 260.0));
        let scroll = StatsSummary::from_ms(
            (0..20)
                .map(|_| {
                    step_native_frame(
                        &ctx,
                        &mut app,
                        &mut sim,
                        vec![
                            egui::Event::PointerMoved(cell_pt),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: egui::vec2(0.0, -360.0),
                                phase: egui::TouchPhase::Move,
                                source: egui::MouseWheelSource::Wheel,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    )
                })
                .collect(),
        );
        let ds = doc.data_sheet(&SheetId::from("mv-100k")).ok_or("missing mv-100k")?;
        let mut grid = curvebook_ui_egui::GridViewState::default();
        let row_span = (50_000 / 6).min(rows_100k).saturating_sub(1);
        grid.select_row_click(ds, 0, false, false);
        grid.select_row_click(ds, row_span, true, false);
        assert_eq!(grid.quick_stats.as_ref().map_or(0, |s| s.numeric_count), (row_span + 1) * 6);
        let hit = StatsSummary::from_ms(
            (0..20)
                .map(|k| {
                    step_native_frame(&ctx, &mut app, &mut sim, vec![egui::Event::PointerMoved(egui::pos2(450.0, 180.0 + ((k * 17) % 400) as f32))])
                })
                .collect(),
        );
        println!(
            "[Scenario B | {rows_100k}-row] init={init_ms:.3}ms | scroll mean={:.3}ms p95={:.3}ms | hit mean={:.3}ms",
            scroll.mean_ms, scroll.p95_ms, hit.mean_ms
        );
        if is_release {
            assert!(scroll.mean_ms < 10.0, "Scenario B regressed: {:.3}ms", scroll.mean_ms);
        }
    }

    // (c) Multi-panel Page Layouts
    {
        let doc = build_multipanel_layout_doc(16, if is_release { 400 } else { 80 })?;
        let ls = doc.layout_sheet(&SheetId::from("lay-multi")).ok_or("missing lay-multi")?;
        let mut last_scene = None;
        let comp = StatsSummary::from_ms(measure_n(5, |_| -> Result<(), Box<dyn std::error::Error>> {
            last_scene = Some(compile_layout(ls, &doc)?);
            Ok(())
        })?);
        let img = render_scene(&last_scene.ok_or("missing scene")?, RenderTargetSpec { width_px: 1200, height_px: 900, dpi: 144 })?;
        assert_eq!(img.width_px, 1200);

        let mut ui_app = UiApp::from_session(Session::from_document(doc));
        ui_app.sync_views();
        ui_app.egui_views.canvas_view.synchronous_raster = true;
        let ctx = egui::Context::default();
        ctx.set_fonts(build_egui_font_definitions(None));
        let mut views = std::mem::take(&mut ui_app.egui_views);
        let (mut sim, mut samples) = (1.0_f64, Vec::new());
        for pass in 0..10 {
            sim += 1.0 / 60.0;
            let mut events = Vec::new();
            if pass == 2 {
                // Hold primary pointer down across the synthetic drag so `finalize_clipped_layout_drag_if_released`
                // (`CB-1842`) keeps the drag active instead of committing and re-rasterizing every frame (`CB-1984`).
                events.push(egui::Event::PointerMoved(egui::pos2(300.0, 200.0)));
                events.push(egui::Event::PointerButton {
                    pos: egui::pos2(300.0, 200.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            } else if pass == 9 {
                events.push(egui::Event::PointerButton {
                    pos: egui::pos2(324.0, 216.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            if (2..=8).contains(&pass) {
                views.canvas_view.layout_drag = Some(curvebook_ui_egui::egui_shell::canvas_view::LayoutPanelDragState {
                    sheet_id: SheetId::from("lay-multi"),
                    item_index: 0,
                    start_scene_pt: [50.0, 50.0],
                    initial_bounds_pt: RectPt::new(24.0, 24.0, 130.0, 105.0),
                    current_bounds_pt: RectPt::new(24.0 + (pass as f64) * 3.0, 24.0 + (pass as f64) * 2.0, 130.0, 105.0),
                    resize_handle: None,
                    cmd_held_at_start: false,
                    duplicate_on_commit: false,
                });
            }
            let t0 = Instant::now();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
                time: Some(sim),
                focused: true,
                events,
                ..Default::default()
            };
            let (mut meta, mut intents) = (FrameInspectMeta::new(), PendingUiIntents::new());
            let mut out = ctx.run_ui(raw, |ui| {
                let tokens = Tokens::from_theme_spec(&ui_app.theme, &ui_app.locale);
                tokens.apply_to_ctx(ui.ctx());
                tokens.apply_to_ui(ui);
                meta.begin_pass(ui.ctx());
                let _ = render_egui_shell_frame(ui, &ui_app, &mut views, &mut meta, &mut intents);
            });
            out.textures_delta.clear();
            let _ = intents.commit_if_settled(&mut ui_app, out.platform_output.requested_discard());
            if pass >= 1 {
                samples.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let drag = StatsSummary::from_ms(samples);
        println!("[Scenario C | 16-panel] compile mean={:.3}ms | drag mean={:.3}ms p95={:.3}ms", comp.mean_ms, drag.mean_ms, drag.p95_ms);
        if is_release {
            assert!(drag.mean_ms < 20.0, "Scenario C regressed: {:.3}ms", drag.mean_ms);
        }
    }

    // (d) Rapid Undo/Redo Bursts
    {
        let mut s = Session::from_document(build_100k_grid_doc(rows_100k)?);
        s.execute("project.createCheckpoint", json!({ "name": "CP-0", "note": "stress" }))?;
        let n_ops = if is_release { 25 } else { 10 };
        let ed = StatsSummary::from_ms(measure_n(n_ops, |i| {
            s.execute("table.setCell", json!({ "sheet_id": "mv-100k", "row": i, "col": 0, "value": (i as f64) * 3.25 })).map(|_| ())
        })?);
        let un = StatsSummary::from_ms(measure_n(n_ops, |_| s.execute("edit.undo", json!({})).map(|_| ()))?);
        let re = StatsSummary::from_ms(measure_n(n_ops, |_| s.execute("edit.redo", json!({})).map(|_| ()))?);
        let at = StatsSummary::from_ms(measure_n(5, |k| {
            s.execute_atomic_group(|sess| {
                sess.execute("table.setCell", json!({ "sheet_id": "mv-100k", "row": k, "col": 1, "value": 42.0 + k as f64 }))
            })
            .map(|_| ())
        })?);
        println!("[Scenario D1] setCell={:.3}ms undo={:.3}ms redo={:.3}ms atomic={:.3}ms", ed.mean_ms, un.mean_ms, re.mean_ms, at.mean_ms);

        let mut s60 = Session::from_document(build_60_sheet_project(if is_release { 400 } else { 50 })?);
        for cp in 0..5 {
            s60.execute("project.createCheckpoint", json!({ "name": format!("CP-{cp}"), "note": "stress" }))?;
        }
        let e60 = StatsSummary::from_ms(measure_n(15, |i| {
            s60.execute("table.setCell", json!({ "sheet_id": "ds-0", "row": i, "col": 0, "value": 100.0 + i as f64 })).map(|_| ())
        })?);
        let _ = measure_n(15, |_| s60.execute("edit.undo", json!({})).map(|_| ()))?;
        let _ = measure_n(15, |_| s60.execute("edit.redo", json!({})).map(|_| ()))?;
        if is_release {
            assert!(ed.mean_ms < 20.0 && e60.mean_ms < 3.0);
        }
    }

    // (e) Live Cell Typing / Editing on Large Sheet
    {
        let (ctx, mut app, win_id) = build_native_bench_app(build_100k_grid_doc(rows_100k)?)?;
        {
            let ui_app = app.runtime_mut().window_mut(win_id)?.app_mut();
            ui_app.session_mut().execute("project.createCheckpoint", json!({ "name": "CP-0", "note": "live" }))?;
            ui_app.sync_views();
        }
        let mut sim = 1.0_f64;
        let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);
        let comm = StatsSummary::from_ms(measure_n(if is_release { 15 } else { 5 }, |r| -> Result<(), Box<dyn std::error::Error>> {
            app.runtime_mut()
                .window_mut(win_id)?
                .app_mut()
                .execute_command("table.setCell", json!({ "sheet_id": "mv-100k", "row": r, "col": 0, "value": 99.5 + (r as f64) }))?;
            let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);
            Ok(())
        })?);
        println!("[Scenario E] commit+frame mean={:.3}ms p95={:.3}ms max={:.3}ms", comm.mean_ms, comm.p95_ms, comm.max_ms);
        assert!(comm.mean_ms < if is_release { 25.0 } else { 250.0 }, "Scenario E regressed: {:.3}ms", comm.mean_ms);
    }

    // (f) 1M-cell Column repeated interactive cell edits
    {
        let dim = if is_release { 1_000 } else { 80 };
        let mut doc = ProjectDocument::default();
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, dim, dim)?;
        for (c_idx, ds_col) in col.data_sets.iter_mut().enumerate() {
            ds_col.title = format!("Col {}", c_idx + 1);
            for (r_idx, row) in ds_col.cells.iter_mut().enumerate() {
                row[0] = Cell::number(((c_idx % 100) as f64) * 0.25 + (r_idx as f64) * 0.1);
            }
        }
        doc.add_data_sheet(DataSheet::new(SheetId::from("col-1m"), "Col 1M", TableArchetype::Column(col))?)?;
        doc.select_in_navigator(&SheetId::from("col-1m"))?;
        let mut s = Session::from_document(doc);
        let samples = measure_n(10, |k| {
            s.execute("table.setCell", json!({ "sheet_id": "col-1m", "row": k, "col": k % dim, "value": 123.5 + (k as f64) })).map(|_| ())
        })?;
        let (first_ms, steady) = (samples.first().copied().unwrap_or(0.0), StatsSummary::from_ms(samples.get(1..).unwrap_or(&[]).to_vec()));
        println!("[Scenario F | {dim}x{dim}] first={first_ms:.3}ms steady={:.3}ms", steady.mean_ms);
        if is_release {
            assert!(first_ms < 45.0 && steady.max_ms < 2.0);
        }
    }
    Ok(())
}

#[test]
fn recovery_enabled_large_workbook_cell_edits_use_incremental_wal_and_recover() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::CellCoord;
    use curvebook_format::{
        CrashRecoveryJournal, DirectoryJournalBackend, FormatError, JournalBackend, JournalLockLease, JournalRecoveryWarning, SnapshotPublishOutcome,
    };
    use curvebook_testkit::TempDirGuard;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::{SystemTime, UNIX_EPOCH};

    struct CountingDirBackend {
        inner: DirectoryJournalBackend,
        snapshots: Arc<AtomicUsize>,
        appends: Arc<AtomicUsize>,
        renews: Arc<AtomicUsize>,
    }

    impl JournalBackend for CountingDirBackend {
        fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.acquire_lease(lease, now_epoch_ms)
        }
        fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
            self.renews.fetch_add(1, Ordering::AcqRel);
            self.inner.renew_lease(lease, now_epoch_ms)
        }
        fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
            self.inner.release_lease(owner_id)
        }
        fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
            self.inner.read_lease()
        }
        fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.snapshots.fetch_add(1, Ordering::AcqRel);
            self.inner.write_snapshot_atomic(bytes)
        }
        fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
            self.snapshots.fetch_add(1, Ordering::AcqRel);
            self.inner.write_snapshot_with_seq(bytes, covered_seq)
        }
        fn write_snapshot_with_seq_outcome(&mut self, bytes: &[u8], covered_seq: u64) -> Result<SnapshotPublishOutcome, FormatError> {
            self.snapshots.fetch_add(1, Ordering::AcqRel);
            self.inner.write_snapshot_with_seq_outcome(bytes, covered_seq)
        }
        fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
            self.inner.read_snapshot()
        }
        fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
            self.inner.read_snapshot_covered_seq()
        }
        fn read_snapshot_covered_seq_for(&self, snapshot_bytes: &[u8]) -> Result<Option<u64>, FormatError> {
            self.inner.read_snapshot_covered_seq_for(snapshot_bytes)
        }
        fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
            self.inner.clear_snapshot_covered_seq()
        }
        fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
            self.appends.fetch_add(1, Ordering::AcqRel);
            self.inner.append_journal_line(ndjson_line)
        }
        fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
            self.inner.read_journal_bytes()
        }
        fn open_journal_stream(&self, max_bytes: usize) -> Result<Option<Box<dyn std::io::BufRead + '_>>, FormatError> {
            self.inner.open_journal_stream(max_bytes)
        }
        fn take_recovery_warnings(&mut self) -> Vec<JournalRecoveryWarning> {
            self.inner.take_recovery_warnings()
        }
        fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
            self.inner.replace_journal_bytes_atomic(bytes)
        }
        fn clear_journal(&mut self) -> Result<(), FormatError> {
            self.inner.clear_journal()
        }
    }

    let is_release = !cfg!(debug_assertions);
    let dim = if is_release { 1_000 } else { 80 };
    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, dim, dim)?;
    for (c_idx, ds_col) in col.data_sets.iter_mut().enumerate() {
        ds_col.title = format!("Col {}", c_idx + 1);
        for (r_idx, row) in ds_col.cells.iter_mut().enumerate() {
            row[0] = Cell::number(((c_idx % 100) as f64) * 0.25 + (r_idx as f64) * 0.1);
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::from("col-1m-rec"), "Col 1M Recovery", TableArchetype::Column(col))?)?;
    doc.select_in_navigator(&SheetId::from("col-1m-rec"))?;

    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1_700_000_000_000, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let rec_guard = TempDirGuard::new("r30-15-perf")?;
    let rec_dir = rec_guard.path();

    let snapshots = Arc::new(AtomicUsize::new(0));
    let appends = Arc::new(AtomicUsize::new(0));
    let renews = Arc::new(AtomicUsize::new(0));
    let backend = CountingDirBackend {
        inner: DirectoryJournalBackend::open_dir(rec_dir)?,
        snapshots: Arc::clone(&snapshots),
        appends: Arc::clone(&appends),
        renews: Arc::clone(&renews),
    };
    let (journal, _) = CrashRecoveryJournal::open_or_recover(backend, "r30-15-perf-writer", 300_000, now_ms)?;

    let (ctx, mut app, win_id) = build_native_bench_app(doc)?;
    {
        let win = app.runtime_mut().window_mut(win_id)?;
        win.attach_recovery_journal(journal);
        let _ = win.checkpoint_recovery_journal()?;
    }
    assert_eq!(snapshots.load(Ordering::Acquire), 1);
    renews.store(0, Ordering::Release);

    let mut sim = 1.0_f64;
    let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);
    let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);

    let first_cell_pos = app.inspect_meta().find_by_widget_id("grid.cell.0.0.0").ok_or("missing grid.cell.0.0.0")?.clipped_rect.center();
    let _ = step_native_frame(
        &ctx,
        &mut app,
        &mut sim,
        vec![
            egui::Event::PointerMoved(first_cell_pos),
            egui::Event::PointerButton { pos: first_cell_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            egui::Event::PointerButton {
                pos: first_cell_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);

    let edit_count = 10usize;
    let mut commit_ms_samples = Vec::with_capacity(edit_count);
    for row in 0..edit_count {
        let val_str = format!("{:.2}", 500.25 + (row as f64));
        let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![egui::Event::Text(val_str)]);
        let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);
        let ms = step_native_frame(
            &ctx,
            &mut app,
            &mut sim,
            vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        );
        commit_ms_samples.push(ms);
        let _ = step_native_frame(&ctx, &mut app, &mut sim, vec![]);
    }

    let first_ms = commit_ms_samples.first().copied().unwrap_or(0.0);
    let steady = StatsSummary::from_ms(commit_ms_samples.get(1..).unwrap_or(&[]).to_vec());
    println!(
        "[Scenario G | {dim}x{dim} recovery-enabled] first={first_ms:.3}ms steady mean={:.3}ms p95={:.3}ms max={:.3}ms",
        steady.mean_ms, steady.p95_ms, steady.max_ms
    );

    assert_eq!(snapshots.load(Ordering::Acquire), 1, "interactive edits must append incremental WAL instead of checkpointing (R30.15)");
    assert_eq!(appends.load(Ordering::Acquire), edit_count, "every interactive cell edit must append one WAL entry");
    assert_eq!(renews.load(Ordering::Acquire), 0, "default-TTL recovery lease must not rewrite lockfile per edit (CB-345)");
    assert!(
        steady.mean_ms < if is_release { 25.0 } else { 250.0 },
        "Scenario G recovery-enabled interactive edit regressed: steady mean={:.3}ms",
        steady.mean_ms
    );

    // Simulate crash (drop native app without clean close) and verify full WAL replay recovery.
    drop(app);
    let (mut recovered, rec_journal, report) = Session::open_dir_with_recovery(rec_dir, "r30-15-perf-replay", 5_000, now_ms.saturating_add(400_000))?;
    assert_eq!(report.recovered_commands.len(), edit_count);
    let rec_ds = recovered.document().data_sheet(&SheetId::from("col-1m-rec")).ok_or("missing recovered col-1m-rec")?;
    for row in 0..edit_count {
        assert_eq!(
            rec_ds.cell(CellCoord::new(row, 0, 0)).and_then(|c| c.active_number()),
            Some(500.25 + (row as f64)),
            "recovered cell ({row},0,0) mismatch"
        );
    }
    let _ = recovered.close_journal_cleanly(rec_journal)?;
    Ok(())
}
