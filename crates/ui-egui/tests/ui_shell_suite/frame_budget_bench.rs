//! Deterministic UI frame-work budget benchmark (`egui::Context::run_ui` + `tessellate`).
//!
//! Runs 5 warmup frames followed by 10 measured frames over three canonical CurveBook scenes
//! (datasheet, fitted XY graph, multi-panel layout) with zero wall-clock assertions. Verifies
//! exact determinism across repeated runs and guards against accidental per-frame geometry or
//! widget-tree explosions via generous-yet-meaningful upper-bound budgets.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, CurveSamplePoint, DataSheet, FittedCurveOverlay, GraphKind, GraphSheet,
    JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, NonlinearFitSpec, ProjectDocument, RectPt, ResultSheet, ResultStatus, SheetId,
    SubcolumnMode, TableArchetype, XColumnMode, XyTable,
};
use curvebook_engine::Session;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::egui_shell::driver::build_driver_font_definitions;
use curvebook_ui_egui::egui_shell::inspect_bridge::render_egui_shell_frame;
use curvebook_ui_egui::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
use curvebook_ui_egui::theme::{UiThemeMode, UiThemeSpec};
use egui::{Pos2, Rect, Vec2};

use crate::common::{TestRes, ensure};

const WARMUP_FRAMES: usize = 5;
const MEASURED_FRAMES: usize = 10;
const VIEWPORT_W: f32 = 1280.0;
const VIEWPORT_H: f32 = 800.0;
const PPP: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameWorkCounts {
    clipped_shapes: usize,
    tessellated_vertices: usize,
    tessellated_indices: usize,
    inspect_meta_entries: usize,
}

#[derive(Debug, Clone, Copy)]
struct FrameWorkBudget {
    max_clipped_shapes: usize,
    max_tessellated_vertices: usize,
    max_tessellated_indices: usize,
    max_inspect_meta_entries: usize,
}

fn measure_scene_frames(app: &mut UiApp) -> Result<Vec<FrameWorkCounts>, String> {
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.egui_views.canvas_view.synchronous_raster = true;
    app.sync_views();

    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), &app.locale);
    tokens.apply_to_ctx(&ctx);
    ctx.all_styles_mut(|style| {
        style.visuals.text_cursor.blink = false;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.animation_time = 0.0;
    });

    let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(VIEWPORT_W, VIEWPORT_H));
    let total_frames = WARMUP_FRAMES + MEASURED_FRAMES;
    let mut measured = Vec::with_capacity(MEASURED_FRAMES);

    for step in 0..total_frames {
        let sim_time = (step as f64 + 1.0) * (1.0 / 60.0);
        let mut raw_input = egui::RawInput {
            screen_rect: Some(screen_rect),
            time: Some(sim_time),
            predicted_dt: 1.0 / 60.0,
            focused: true,
            events: Vec::new(),
            ..Default::default()
        };
        if let Some(vp) = raw_input.viewports.get_mut(&egui::ViewportId::ROOT) {
            vp.native_pixels_per_point = Some(PPP);
        }

        let mut meta = FrameInspectMeta::new();
        let mut intents = PendingUiIntents::new();
        let mut out = ctx.run_ui(raw_input, |ui| {
            meta.begin_pass(ui.ctx());
            let mut views = std::mem::take(&mut app.egui_views);
            views.canvas_view.synchronous_raster = true;
            let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
            app.egui_views = views;
        });

        let will_discard = out.platform_output.requested_discard();
        let _ = intents.commit_if_settled(app, will_discard);

        let clipped_shapes = out.shapes.len();
        let clipped_primitives = ctx.tessellate(std::mem::take(&mut out.shapes), PPP);
        let mut tessellated_vertices = 0_usize;
        let mut tessellated_indices = 0_usize;
        for cp in &clipped_primitives {
            if let egui::epaint::Primitive::Mesh(mesh) = &cp.primitive {
                tessellated_vertices = tessellated_vertices.saturating_add(mesh.vertices.len());
                tessellated_indices = tessellated_indices.saturating_add(mesh.indices.len());
            }
        }
        let inspect_meta_entries = meta.entries.len();
        out.textures_delta.clear();

        if step >= WARMUP_FRAMES {
            measured.push(FrameWorkCounts { clipped_shapes, tessellated_vertices, tessellated_indices, inspect_meta_entries });
        }
    }

    ensure(measured.len() == MEASURED_FRAMES, format!("expected {MEASURED_FRAMES} measured frames, got {}", measured.len()))?;
    Ok(measured)
}

fn verify_scene_budget(scene_name: &str, build_app: impl Fn() -> Result<UiApp, String>, budget: FrameWorkBudget) -> TestRes {
    let mut app_a = build_app()?;
    let mut app_b = build_app()?;
    let run_a = measure_scene_frames(&mut app_a)?;
    let run_b = measure_scene_frames(&mut app_b)?;

    ensure(run_a == run_b, format!("{scene_name}: non-deterministic frame counts across repeated runs:\nrun_a={run_a:?}\nrun_b={run_b:?}"))?;

    for (frame_idx, counts) in run_a.iter().enumerate() {
        ensure(
            counts.clipped_shapes > 0 && counts.tessellated_vertices > 0 && counts.tessellated_indices > 0 && counts.inspect_meta_entries > 0,
            format!("{scene_name} frame {frame_idx}: expected non-zero rendered frame work, got {counts:?}"),
        )?;
        ensure(
            counts.clipped_shapes <= budget.max_clipped_shapes,
            format!("{scene_name} frame {frame_idx}: clipped_shapes {} exceeds budget {}", counts.clipped_shapes, budget.max_clipped_shapes),
        )?;
        ensure(
            counts.tessellated_vertices <= budget.max_tessellated_vertices,
            format!(
                "{scene_name} frame {frame_idx}: tessellated_vertices {} exceeds budget {}",
                counts.tessellated_vertices, budget.max_tessellated_vertices
            ),
        )?;
        ensure(
            counts.tessellated_indices <= budget.max_tessellated_indices,
            format!(
                "{scene_name} frame {frame_idx}: tessellated_indices {} exceeds budget {}",
                counts.tessellated_indices, budget.max_tessellated_indices
            ),
        )?;
        ensure(
            counts.inspect_meta_entries <= budget.max_inspect_meta_entries,
            format!(
                "{scene_name} frame {frame_idx}: inspect_meta_entries {} exceeds budget {}",
                counts.inspect_meta_entries, budget.max_inspect_meta_entries
            ),
        )?;
    }

    if let Some(&first) = run_a.first() {
        for (frame_idx, &counts) in run_a.iter().enumerate().skip(1) {
            ensure(counts == first, format!("{scene_name} frame {frame_idx}: steady-state drift from frame 0 ({first:?}) to ({counts:?})"))?;
        }
    }
    Ok(())
}

fn build_datasheet_scene() -> Result<UiApp, String> {
    let cols = 6_usize;
    let rows = 40_usize;
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols, rows).map_err(|e| e.to_string())?;
    for (c, ds_col) in table.data_sets.iter_mut().enumerate() {
        ds_col.title = format!("Cohort {}", c + 1);
        for (r, row) in ds_col.cells.iter_mut().enumerate() {
            if let Some(cell) = row.first_mut() {
                *cell = Cell::number(10.0 + (c as f64) * 3.5 + (r as f64) * 0.45);
            }
        }
    }
    let sid = SheetId::new("bench-ds");
    let sheet = DataSheet::new(sid.clone(), "Assay Datasheet", TableArchetype::Column(table)).map_err(|e| e.to_string())?;
    let mut doc = ProjectDocument::new("Frame Budget Datasheet").map_err(|e| e.to_string())?;
    doc.add_data_sheet(sheet).map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(sid);
    Ok(UiApp::from_session(Session::from_document(doc)))
}

fn build_fitted_xy_doc() -> Result<(ProjectDocument, SheetId), String> {
    let xs = [-9.0_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, 2, xs.len())
        .map_err(|e| e.to_string())?;
    xy.x_title = String::from("Log[Agonist] (M)");
    if let Some(col0) = xy.data_sets.get_mut(0) {
        col0.title = String::from("Wildtype");
    }
    if let Some(col1) = xy.data_sets.get_mut(1) {
        col1.title = String::from("Mutant");
    }
    for (r, &x) in xs.iter().enumerate() {
        if let Some(x_row) = xy.x_cells.get_mut(r)
            && let Some(cell) = x_row.first_mut()
        {
            *cell = Cell::number(x);
        }
        let y_wt = 10.0 + 90.0 / (1.0 + 10.0_f64.powf(-7.0 - x));
        let y_mut = 12.0 + 82.0 / (1.0 + 10.0_f64.powf(-6.2 - x));
        if let Some(col0) = xy.data_sets.get_mut(0)
            && let Some(row) = col0.cells.get_mut(r)
            && let Some(cell) = row.first_mut()
        {
            *cell = Cell::number(y_wt);
        }
        if let Some(col1) = xy.data_sets.get_mut(1)
            && let Some(row) = col1.cells.get_mut(r)
            && let Some(cell) = row.first_mut()
        {
            *cell = Cell::number(y_mut);
        }
    }

    let ds_id = SheetId::new("bench-xy");
    let ds = DataSheet::new(ds_id.clone(), "Dose Response", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?;
    let mut doc = ProjectDocument::new("Frame Budget Fitted XY").map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds.clone()).map_err(|e| e.to_string())?;

    let gid = SheetId::new("bench-graph-xy");
    let mut gs = GraphSheet::new_uninitialized_for_data(gid.clone(), &ds).map_err(|e| e.to_string())?;
    gs.initialized = true;
    gs.spec.kind = GraphKind::Xy;

    let curve_points: Vec<CurveSamplePoint> = (0..64)
        .map(|i| {
            let x = -9.0 + (i as f64) * (4.5 / 63.0);
            let y = 10.0 + 90.0 / (1.0 + 10.0_f64.powf(-7.0 - x));
            CurveSamplePoint { x, y, ci_lower: Some(y - 2.5), ci_upper: Some(y + 2.5), pred_lower: None, pred_upper: None }
        })
        .collect();
    let res_id = SheetId::new("bench-fit-res");
    let spec = AnalysisSpec::new(res_id, ds_id, AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
        .map_err(|e| e.to_string())?;
    let mut rs = ResultSheet::new(spec).map_err(|e| e.to_string())?;
    rs.status = ResultStatus::UpToDate;
    rs.fitted_curves = vec![FittedCurveOverlay {
        equation_id: String::from("log_agonist_vs_response_4pl"),
        converged: true,
        ambiguous: false,
        data_set_index: 0,
        points: curve_points,
    }]
    .into();
    doc.add_result_sheet(rs).map_err(|e| e.to_string())?;

    doc.add_graph_sheet(gs).map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(gid.clone());
    Ok((doc, gid))
}

fn build_fitted_xy_graph_scene() -> Result<UiApp, String> {
    let (doc, _) = build_fitted_xy_doc()?;
    Ok(UiApp::from_session(Session::from_document(doc)))
}

fn build_multi_panel_layout_scene() -> Result<UiApp, String> {
    let (mut doc, gid) = build_fitted_xy_doc()?;
    let mut layout_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    let panels = [("panel-a", 12.0, 12.0), ("panel-b", 252.0, 12.0), ("panel-c", 12.0, 172.0), ("panel-d", 252.0, 172.0)];
    layout_spec.items = panels
        .into_iter()
        .map(|(id, x, y)| LayoutItem::LiveGraph {
            id: id.to_owned(),
            graph_sheet_id: gid.clone(),
            bounds_pt: RectPt::new(x, y, 224.0, 148.0),
            scale_percent: 100.0,
            badge_override: None,
        })
        .collect();

    let lid = SheetId::new("bench-layout");
    let layout_sheet = LayoutSheet::new(lid.clone(), "Figure 1 (4-Panel)", layout_spec).map_err(|e| e.to_string())?;
    doc.add_layout_sheet(layout_sheet).map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(lid);
    Ok(UiApp::from_session(Session::from_document(doc)))
}

#[test]
fn datasheet_scene_within_frame_work_budget_and_deterministic() -> TestRes {
    verify_scene_budget(
        "datasheet",
        build_datasheet_scene,
        FrameWorkBudget {
            max_clipped_shapes: 2_500,
            max_tessellated_vertices: 40_000,
            max_tessellated_indices: 120_000,
            max_inspect_meta_entries: 1_200,
        },
    )
}

#[test]
fn fitted_xy_graph_scene_within_frame_work_budget_and_deterministic() -> TestRes {
    verify_scene_budget(
        "fitted_xy_graph",
        build_fitted_xy_graph_scene,
        FrameWorkBudget {
            max_clipped_shapes: 1_200,
            max_tessellated_vertices: 20_000,
            max_tessellated_indices: 65_000,
            max_inspect_meta_entries: 500,
        },
    )
}

#[test]
fn multi_panel_layout_scene_within_frame_work_budget_and_deterministic() -> TestRes {
    verify_scene_budget(
        "multi_panel_layout",
        build_multi_panel_layout_scene,
        FrameWorkBudget {
            max_clipped_shapes: 1_200,
            max_tessellated_vertices: 20_000,
            max_tessellated_indices: 65_000,
            max_inspect_meta_entries: 500,
        },
    )
}
