use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use curvebook_platform::sync::RwLock;
use egui::{Pos2, Rect, Sense, pos2, vec2};

use super::{
    AsyncRasterWorkerOwner, CanvasViewContext, CanvasViewEguiState, CanvasViewFrameReport, GraphHudInput, RasterWorkerResults,
    render_graph_hud_overlays,
};
use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents};

/// Dropping the last owner reference on the worker thread itself must detach rather than
/// self-join (which panics with `EDEADLK`), so the thread runs to completion.
#[test]
fn owner_dropped_on_its_own_worker_thread_does_not_self_join() {
    let (owner_tx, owner_rx) = mpsc::channel::<Arc<AsyncRasterWorkerOwner>>();
    let finished = Arc::new(AtomicBool::new(false));
    let finished_bg = Arc::clone(&finished);
    let spawned = std::thread::Builder::new().spawn(move || {
        if let Ok(owner) = owner_rx.recv() {
            drop(owner);
            finished_bg.store(true, Ordering::SeqCst);
        }
    });
    let Ok(join_handle) = spawned else {
        return;
    };
    let owner = Arc::new(AsyncRasterWorkerOwner {
        tx: RwLock::new(None),
        results: Arc::new(RwLock::new(RasterWorkerResults::default())),
        pending_jobs: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        join: RwLock::new(Some(join_handle)),
    });
    assert!(owner_tx.send(owner).is_ok(), "owner hand-off to worker thread failed");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !finished.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(finished.load(Ordering::SeqCst), "worker thread panicked or hung while dropping its own owner");
}

#[test]
fn async_failed_raster_clears_stale_texture_and_stops_polling() {
    use std::sync::atomic::AtomicUsize;

    use curvebook_chart::ChartScene;
    use curvebook_doc::SheetId;
    use curvebook_palette::Rgba8;

    use super::{CanvasViewEguiState, CompositeSceneSpec, composite_async_scene_texture};
    use crate::UiApp;

    let ctx = egui::Context::default();
    let repaints = Arc::new(AtomicUsize::new(0));
    let repaints_cb = Arc::clone(&repaints);
    ctx.set_request_repaint_callback(move |_| {
        repaints_cb.fetch_add(1, Ordering::Relaxed);
    });

    let app = UiApp::new();
    let mut state = CanvasViewEguiState::default();
    // Seed a stale texture from an earlier valid sheet to verify failed raster clears it.
    state.slot.cached_texture = Some(egui::TextureId::Managed(42));
    state.slot.last_sheet_id = Some(SheetId::from("old-sheet"));

    // Scene with invalid width_pt = 0.0 causes render_scene() to return Err -> worker yields None.
    let mut raw_bad = ChartScene::new("bad-gs", "Bad", 100.0, 100.0, Some(Rgba8::WHITE));
    raw_bad.width_pt = 0.0;
    let bad_scene = Arc::new(raw_bad);
    let bad_id = SheetId::from("bad-gs");
    let paper = egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(300.0, 220.0));

    // Warm up initial egui frame before measuring repaints from the async raster submission.
    let mut sim = 0.5_f64;
    let mut warm = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
            time: Some(sim),
            focused: true,
            ..Default::default()
        },
        |_| {},
    );
    warm.textures_delta.clear();
    repaints.store(0, Ordering::SeqCst);

    // Frame 0: submits async raster job without scheduling a 16 ms polling timer.
    sim = 1.0_f64;
    let mut out0 = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
            time: Some(sim),
            focused: true,
            ..Default::default()
        },
        |ui| {
            composite_async_scene_texture(
                ui,
                &app,
                CompositeSceneSpec {
                    scene: &bad_scene,
                    sheet_id: &bad_id,
                    paper_rect: paper,
                    viewport_rect: paper,
                    slot_tag: "main",
                    painter: ui.painter(),
                },
                &mut state,
            );
        },
    );
    out0.textures_delta.clear();
    let d0 = out0.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
    assert_ne!(d0, Some(Duration::from_millis(16)), "must not poll at 16 ms while async worker runs");

    // Wait up to 2s for BOTH worker completion (`rendered_count >= 1`) AND wakeup callback.
    let worker = super::AsyncRasterWorkerHandle::try_get(&ctx).expect("worker handle must be installed");
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let worker_done = worker.owner.results.read_or_recover().is_ok_and(|g| g.rendered_count >= 1);
        if worker_done && repaints.load(Ordering::SeqCst) >= 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(worker.owner.results.read_or_recover().is_ok_and(|g| g.rendered_count >= 1), "async worker must finish failed raster within 2s");
    assert!(repaints.load(Ordering::SeqCst) >= 1, "worker must wake ctx when job finishes");

    for pass in 0..10 {
        sim += 0.05;
        let before = repaints.load(Ordering::Relaxed);
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))),
                time: Some(sim),
                focused: true,
                ..Default::default()
            },
            |ui| {
                composite_async_scene_texture(
                    ui,
                    &app,
                    CompositeSceneSpec {
                        scene: &bad_scene,
                        sheet_id: &bad_id,
                        paper_rect: paper,
                        viewport_rect: paper,
                        slot_tag: "main",
                        painter: ui.painter(),
                    },
                    &mut state,
                );
            },
        );
        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
        out.textures_delta.clear();
        let after = repaints.load(Ordering::Relaxed);
        assert!(!state.slot.rendering_in_flight, "failed raster must not leave rendering_in_flight=true on pass {pass}");
        assert!(state.slot.last_raster_failed, "failed raster flag must be recorded");
        assert!(state.slot.cached_texture.is_none(), "stale texture from previous sheet must be cleared");
        if pass >= 2 {
            assert_eq!(after - before, 0, "idle frame {pass} after failed raster must emit zero repaints");
            assert_eq!(delay, Some(Duration::MAX));
        }
    }
}

#[test]
fn revisiting_sheet_after_switch_does_not_wedge_in_flight() {
    use curvebook_chart::ChartScene;
    use curvebook_doc::SheetId;
    use curvebook_palette::Rgba8;

    use super::{CanvasViewEguiState, CompositeSceneSpec, composite_async_scene_texture};
    use crate::UiApp;

    let ctx = egui::Context::default();
    let app = UiApp::new();
    let mut state = CanvasViewEguiState::default();
    let scene_a = Arc::new(ChartScene::new("sheet-a", "A", 120.0, 90.0, Some(Rgba8::WHITE)));
    let scene_b = Arc::new(ChartScene::new("sheet-b", "B", 120.0, 90.0, Some(Rgba8::WHITE)));
    let id_a = SheetId::from("sheet-a");
    let id_b = SheetId::from("sheet-b");
    let paper = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(120.0, 90.0));

    let pump_until_ready = |scene: &Arc<ChartScene>, sid: &SheetId, st: &mut CanvasViewEguiState| -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 200.0))), ..Default::default() },
                |ui| {
                    composite_async_scene_texture(
                        ui,
                        &app,
                        CompositeSceneSpec { scene, sheet_id: sid, paper_rect: paper, viewport_rect: paper, slot_tag: "main", painter: ui.painter() },
                        st,
                    );
                },
            )
            .drop_without_applying_deltas();
            if st.slot.last_sheet_id.as_ref() == Some(sid) && st.slot.cached_texture.is_some() && !st.slot.rendering_in_flight {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };

    assert!(pump_until_ready(&scene_a, &id_a, &mut state), "initial Sheet A raster must complete");
    assert!(pump_until_ready(&scene_b, &id_b, &mut state), "switch to Sheet B raster must complete");
    assert!(pump_until_ready(&scene_a, &id_a, &mut state), "revisiting Sheet A after B must not wedge in InFlight");
}

#[test]
fn r20_21_canvas_point_hover_readout_450ms_delay_dismiss_and_zero_idle_repaint() {
    use curvebook_chart::{ChartScene, PlottedPointMeta, PointPt, SourceCellId};
    use curvebook_doc::{DataSheet, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_palette::Rgba8;

    let mut doc = ProjectDocument::new("CanvasHover").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds-xy"), "Binding Curve", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy")))
        .expect("ds");
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy"), &ds).expect("gs");
    doc.data_sheets.push(ds);
    doc.graph_sheets.push(gs.clone());
    doc.active_sheet_id = Some(gs.id.clone());
    let app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let tokens = super::Tokens::default();

    let mut scene = ChartScene::new("g-xy", "Binding", 300.0, 200.0, Some(Rgba8::WHITE));
    scene.plotted_points.push(PlottedPointMeta {
        center_pt: PointPt::new(150.0, 100.0),
        radius_pt: 5.0,
        source_cell: SourceCellId { sheet_id: SheetId::new("ds-xy"), row: 0, col: 0, subcol: 0 },
        series_label: String::from("Drug A"),
        value_summary: String::from("X=10, Y=42.5"),
    });

    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let repaints = Arc::new(AtomicUsize::new(0));
    let rc = Arc::clone(&repaints);
    ctx.set_request_repaint_callback(move |_| {
        rc.fetch_add(1, Ordering::Relaxed);
    });

    let mut state = CanvasViewEguiState::default();
    let paper = Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, 200.0));
    let pt_screen = pos2(170.0, 120.0);

    fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
        for cs in shapes {
            collect_rec(&cs.shape, out);
        }
    }
    fn collect_rec(s: &egui::epaint::Shape, out: &mut Vec<String>) {
        match s {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::epaint::Shape::Vec(v) => {
                for c in v {
                    collect_rec(c, out);
                }
            }
            _ => {}
        }
    }

    let run_pass = |st: &mut CanvasViewEguiState, events: Vec<egui::Event>, time: f64| -> (Vec<String>, Option<Duration>, usize, bool) {
        let before = repaints.load(Ordering::Relaxed);
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), time: Some(time), events, ..Default::default() },
            |ui| {
                let mut meta = FrameInspectMeta::new();
                let mut intents = PendingUiIntents::new();
                let mut report = CanvasViewFrameReport::default();
                let painter = ui.painter().clone();
                let canvas_resp = ui.allocate_rect(paper, Sense::click_and_drag());
                let ctx_in = CanvasViewContext {
                    tokens: &tokens,
                    enabled: true,
                    pane_focused: true,
                    is_secondary_split: false,
                    preserve_inline_text_session: false,
                };
                render_graph_hud_overlays(
                    ui,
                    GraphHudInput {
                        painter: &painter,
                        app: &app,
                        gs: &gs,
                        scene: &scene,
                        point_index: None,
                        mat_rect: paper,
                        paper_rect: paper,
                        canvas_resp: &canvas_resp,
                        ctx_in: &ctx_in,
                    },
                    st,
                    &mut meta,
                    &mut intents,
                    &mut report,
                );
            },
        );
        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
        out.textures_delta.clear();
        let mut texts = Vec::new();
        collect_shape_texts(&out.shapes, &mut texts);
        (texts, delay, repaints.load(Ordering::Relaxed) - before, st.hover_dwell_card_open)
    };

    // Move onto plotted point, then check before 450 ms dwell -> card must remain closed.
    let (t0, _, _, open0) = run_pass(&mut state, vec![egui::Event::PointerMoved(pt_screen)], 0.0);
    assert!(!open0 && !t0.iter().any(|t| t.contains("X=10, Y=42.5")));
    let (t_early, _, _, open_early) = run_pass(&mut state, Vec::new(), 0.25);
    assert!(!open_early && !t_early.iter().any(|t| t.contains("X=10, Y=42.5")));

    // After >= 0.45s dwell (+ settle pass for Tooltip::always_open popup layout) -> card opens showing (X, Y, series, row).
    let (_, _, _, open_dwell0) = run_pass(&mut state, Vec::new(), 0.50);
    assert!(open_dwell0);
    let (t_open, _, _, open_dwell) = run_pass(&mut state, Vec::new(), 0.53);
    assert!(open_dwell);
    assert!(t_open.iter().any(|t| t.contains("Drug A")), "missing series label: {t_open:?}");
    assert!(t_open.iter().any(|t| t.contains("X=10, Y=42.5") && t.contains("Row 1")), "missing X/Y/Row 1 readout: {t_open:?}");

    // After popup fade-in settles (>= 0.15s), idle frames must emit ZERO idle repaints (`R17.3`).
    let (_, _, _, _) = run_pass(&mut state, Vec::new(), 0.75);
    let (_, delay_idle, rep_idle, _) = run_pass(&mut state, Vec::new(), 0.80);
    assert_eq!(rep_idle, 0, "canvas hover card must not request idle repaints once open");
    assert_eq!(delay_idle, Some(Duration::MAX));

    // Scrolling dismisses immediately on the same frame.
    let (t_scroll, _, _, open_scroll) = run_pass(
        &mut state,
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -30.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }],
        0.82,
    );
    assert!(!open_scroll);
    assert!(!t_scroll.iter().any(|t| t.contains("X=10, Y=42.5")), "canvas tooltip must dismiss on scroll: {t_scroll:?}");

    // Drain residual smooth_scroll_delta across short frames, then re-dwell & press pointer -> immediate dismissal.
    for step in 1..=6 {
        let _ = run_pass(&mut state, Vec::new(), 0.82 + (step as f64) * 0.05);
    }
    let _ = run_pass(&mut state, Vec::new(), 1.15);
    let _ = run_pass(&mut state, Vec::new(), 1.65);
    let (_, _, _, open_again) = run_pass(&mut state, Vec::new(), 1.68);
    assert!(open_again);
    let (t_press, _, _, open_press) = run_pass(
        &mut state,
        vec![egui::Event::PointerButton { pos: pt_screen, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }],
        1.70,
    );
    assert!(!open_press);
    assert!(!t_press.iter().any(|t| t.contains("X=10, Y=42.5")), "canvas tooltip must dismiss on press: {t_press:?}");
}

#[test]
fn spatial_index_hit_test_matches_linear_scan_including_ties() {
    use super::{PlottedPointSpatialIndex, hit_test_point_indexed};
    use curvebook_chart::{ChartScene, PlottedPointMeta, PointPt};
    use curvebook_doc::{SheetId, SourceCellId};
    use curvebook_palette::Rgba8;

    let mut scene = ChartScene::new("g-spatial", "Spatial", 500.0, 400.0, Some(Rgba8::WHITE));
    // Build 320 points (> PLOTTED_POINT_SPATIAL_INDEX_THRESHOLD) with varying radii and exact ties.
    for i in 0..320usize {
        let x = ((i * 37) % 480) as f64 + 10.0;
        let y = ((i * 53) % 360) as f64 + 20.0;
        let radius = 2.0 + (i % 7) as f64;
        scene.plotted_points.push(PlottedPointMeta {
            source_cell: SourceCellId { sheet_id: SheetId::new("d1"), row: i, col: 0, subcol: 0 },
            center_pt: PointPt::new(x, y),
            radius_pt: radius,
            series_label: String::from("S"),
            value_summary: String::new(),
        });
    }
    // Add two equidistant points at opposite X offsets to verify earliest-index tie-breaking.
    scene.plotted_points.push(PlottedPointMeta {
        source_cell: SourceCellId { sheet_id: SheetId::new("d1"), row: 900, col: 0, subcol: 0 },
        center_pt: PointPt::new(252.0, 200.0),
        radius_pt: 5.0,
        series_label: String::from("TieFirst"),
        value_summary: String::new(),
    });
    scene.plotted_points.push(PlottedPointMeta {
        source_cell: SourceCellId { sheet_id: SheetId::new("d1"), row: 901, col: 0, subcol: 0 },
        center_pt: PointPt::new(248.0, 200.0),
        radius_pt: 5.0,
        series_label: String::from("TieSecond"),
        value_summary: String::new(),
    });

    let index = PlottedPointSpatialIndex::build(&scene.plotted_points);
    assert!(index.is_some());
    let index_ref = index.as_deref();

    let probes = [
        PointPt::new(250.0, 200.0),
        PointPt::new(10.0, 20.0),
        PointPt::new(490.0, 380.0),
        PointPt::new(123.5, 234.5),
        PointPt::new(-50.0, -50.0),
        PointPt::new(250.0, 199.0),
    ];
    for pt in probes {
        for tol in [1.0, 6.0, 15.0] {
            let linear = hit_test_point_indexed(&scene, None, pt, tol).map(|(i, _)| i);
            let indexed = hit_test_point_indexed(&scene, index_ref, pt, tol).map(|(i, _)| i);
            assert_eq!(indexed, linear, "mismatch at pt={pt:?} tol={tol}");
        }
    }
}

#[test]
fn task_bar_placement_clamps_to_viewport_and_avoids_overlapping_anchor() {
    use super::task_bar::{KeyedPlace, TaskBarPlace, compute_task_bar_rect};
    use curvebook_doc::SheetId;

    let viewport = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
    let bar_size = vec2(220.0, 30.0);

    // 1. Anchor in middle: bar sits below anchor with no overlap and inside viewport.
    let mid_anchor = Rect::from_min_size(pos2(200.0, 150.0), vec2(120.0, 80.0));
    let mid_bar = compute_task_bar_rect(mid_anchor, bar_size, viewport, egui::Vec2::ZERO);
    assert!(viewport.contains_rect(mid_bar), "mid bar must stay inside viewport: {mid_bar:?}");
    assert!(!mid_bar.intersects(mid_anchor), "mid bar must not overlap anchor: {mid_bar:?}");
    assert!(mid_bar.top() >= mid_anchor.bottom());

    // 2. Anchor near bottom edge: bar flips above anchor instead of overlapping.
    let bottom_anchor = Rect::from_min_size(pos2(200.0, 320.0), vec2(120.0, 70.0));
    let bottom_bar = compute_task_bar_rect(bottom_anchor, bar_size, viewport, egui::Vec2::ZERO);
    assert!(viewport.contains_rect(bottom_bar), "bottom bar must stay inside viewport: {bottom_bar:?}");
    assert!(!bottom_bar.intersects(bottom_anchor), "bottom bar must flip above anchor: {bottom_bar:?}");
    assert!(bottom_bar.bottom() <= bottom_anchor.top());

    // 3. Large user drag offset still clamps inside viewport.
    let offset_bar = compute_task_bar_rect(mid_anchor, bar_size, viewport, vec2(999.0, -999.0));
    assert!(viewport.contains_rect(offset_bar), "offset bar must clamp to viewport: {offset_bar:?}");

    // 4. KeyedPlace scopes unpinned offset per sheet and preserves pinned offset globally.
    let s1 = SheetId::from("sheet-1");
    let s2 = SheetId::from("sheet-2");
    let mut place = KeyedPlace::default();
    place.set(s1.clone(), true, TaskBarPlace { offset_px: [24.0, -12.0], pinned: false });
    assert_eq!(place.for_key(&s1, true).offset_px, [24.0, -12.0]);
    assert_eq!(place.for_key(&s2, true).offset_px, [0.0, 0.0]);
    place.set(s1.clone(), true, TaskBarPlace { offset_px: [24.0, -12.0], pinned: true });
    assert_eq!(place.for_key(&s2, false).offset_px, [24.0, -12.0]);
}

#[test]
fn unit_spinners_evaluate_locale_safe_dimension_expressions() {
    use crate::egui_shell::unit_spinners::{ScrubUnitKind, parse_scrub_text_input};
    use crate::i18n::LocalePreset;

    let en = LocalePreset::period_comma("en");
    let de = LocalePreset::comma_semicolon("de");

    let (v_en, _) = parse_scrub_text_input("180 / 2", ScrubUnitKind::Points, &en).expect("180 / 2");
    assert!((v_en - 90.0).abs() < 1e-6);

    let (v_de, u_de) = parse_scrub_text_input("3,5 in", ScrubUnitKind::Points, &de).expect("3,5 in");
    assert!((u_de.unwrap_or(ScrubUnitKind::Points).convert(v_de, ScrubUnitKind::Points) - 252.0).abs() < 1e-6);

    let (v_expr_de, u_expr_de) = parse_scrub_text_input("3,5 in + 0,5 in", ScrubUnitKind::Points, &de).expect("3,5 in + 0,5 in");
    assert!((u_expr_de.unwrap_or(ScrubUnitKind::Points).convert(v_expr_de, ScrubUnitKind::Points) - 288.0).abs() < 1e-6);

    let (v_mm, u_mm) = parse_scrub_text_input("25,4 mm * 2", ScrubUnitKind::Inches, &de).expect("25,4 mm * 2");
    assert!((u_mm.unwrap_or(ScrubUnitKind::Inches).convert(v_mm, ScrubUnitKind::Inches) - 2.0).abs() < 1e-6);
}

#[test]
fn typing_scope_suppresses_app_shortcuts_while_inline_canvas_text_active() {
    use crate::interaction::{KeyModifiers, ViewportMetrics, handle_key_down};
    use curvebook_doc::SheetId;
    use curvebook_tools::{InlineTextSession, InlineTextTarget};

    let mut app = UiApp::new();
    let metrics = ViewportMetrics::default();
    let nav_before = app.nav.navigator_open;

    // Activate an inline canvas text session on the primary canvas view.
    app.egui_views.canvas_view.inline_text_session =
        Some(InlineTextSession::start(InlineTextTarget::GraphTitle { sheet_id: SheetId::new("g-1") }, "Dose Response"));
    assert!(crate::egui_shell::inspect_bridge::is_inline_canvas_text_editing(&app.egui_views));

    // Cmd+B (normally ui.navigator.toggle) and Cmd+= (zoom) must be suppressed in typing scope.
    let cmd = KeyModifiers { meta: true, ctrl: false, shift: false, alt: false };
    let out_b = handle_key_down(&mut app, metrics, "b", cmd).ok();
    assert_eq!(out_b.as_ref().map(|o| o.action.as_str()), Some("inline_canvas_text.typing_scope"));
    assert_eq!(app.nav.navigator_open, nav_before);

    let out_eq = handle_key_down(&mut app, metrics, "=", cmd).ok();
    assert_eq!(out_eq.as_ref().map(|o| o.action.as_str()), Some("inline_canvas_text.typing_scope"));

    // Clearing the session exits typing scope.
    app.egui_views.canvas_view.inline_text_session = None;
    assert!(!crate::egui_shell::inspect_bridge::is_inline_canvas_text_editing(&app.egui_views));
}

#[test]
fn inline_text_formatting_strip_and_symbol_popover_have_accesskit_metadata() {
    use curvebook_chart::{ChartScene, RectPt, TextHitKind, TextHitTarget};
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, SheetId, TableArchetype};
    use curvebook_tools::{InlineTextSession, InlineTextTarget};

    use super::inline_text::{SCIENTIFIC_QUICK_SYMBOLS, render_inline_canvas_text_editor};
    use super::state::CanvasOverlayCtx;
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
    use crate::inspect::ZLayer;

    let Ok(col) = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4) else {
        return;
    };
    let Ok(ds) = DataSheet::new("d-1", "Assay", TableArchetype::Column(col)) else {
        return;
    };
    let Ok(mut gs) = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &ds) else {
        return;
    };
    gs.spec.title = String::from("IC50 Curve");

    let mut scene = ChartScene::new("g-1", "Graph 1", 400.0, 300.0, None);
    scene.text_hit_targets.push(TextHitTarget {
        kind: TextHitKind::GraphTitle,
        bounds_pt: RectPt::new(140.0, 120.0, 120.0, 18.0),
        font_size_pt: 12.0,
        rotation_deg: 0.0,
    });

    let app = UiApp::new();
    let tokens = Tokens::for_mode(crate::theme::UiThemeMode::Light);
    let mut state = CanvasViewEguiState {
        inline_text_session: Some(InlineTextSession::start(InlineTextTarget::GraphTitle { sheet_id: gs.id.clone() }, &gs.spec.title)),
        inline_symbol_popover_open: true,
        ..Default::default()
    };

    let ctx = egui::Context::default();
    let viewport = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
    let mut meta = FrameInspectMeta::new();
    meta.viewport_rect = viewport;
    let mut intents = PendingUiIntents::default();

    let raw = egui::RawInput { screen_rect: Some(viewport), ..Default::default() };
    let mut full_output = ctx.run_ui(raw, |ui| {
        let painter = ui.painter().clone();
        let ov = CanvasOverlayCtx {
            app: &app,
            painter: &painter,
            mat_rect: viewport,
            paper_rect: egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(400.0, 300.0)),
            sx: 1.0,
            sy: 1.0,
            tokens: &tokens,
            enabled: true,
            is_secondary_split: false,
            preserve_inline_text_session: false,
        };
        render_inline_canvas_text_editor(ui, &ov, &gs, &scene, &mut state, &mut meta, &mut intents);
    });
    full_output.textures_delta.clear();

    let required_ids = [
        "canvas.inline_text.editor",
        "canvas.inline_text.bold",
        "canvas.inline_text.italic",
        "canvas.inline_text.superscript",
        "canvas.inline_text.subscript",
        "canvas.inline_text.symbols",
    ];
    let expected_side = tokens.metrics.min_toolbar_target_pt;
    let mut strip_rects = Vec::new();
    let mut editor_rect = egui::Rect::NOTHING;
    for wid in required_ids {
        let node = meta.entries.iter().find(|n| n.widget_id == wid);
        assert!(node.is_some(), "missing inspect/AccessKit entry for `{wid}`");
        if let Some(n) = node {
            assert!(!n.label.trim().is_empty(), "empty label for `{wid}`");
            assert_eq!(n.z_layer, ZLayer::FloatingOverlay);
            let r = n.clipped_rect;
            assert!(viewport.contains_rect(r), "`{wid}` clipped outside viewport: {r:?}");
            if wid == "canvas.inline_text.editor" {
                editor_rect = r;
            } else {
                assert!(
                    (r.width() - expected_side).abs() < 0.5 && (r.height() - expected_side).abs() < 0.5,
                    "`{wid}` must be a uniform {expected_side}x{expected_side} pt target, got {r:?}"
                );
                strip_rects.push((wid, r));
            }
        }
    }
    let mut symbol_rects = Vec::new();
    for &(_glyph, slug, expected_label) in SCIENTIFIC_QUICK_SYMBOLS {
        let wid = format!("canvas.inline_text.symbol.{slug}");
        let node = meta.entries.iter().find(|n| n.widget_id == wid);
        assert!(node.is_some(), "missing symbol popover entry for `{wid}`");
        if let Some(n) = node {
            assert_eq!(n.label, expected_label);
            assert_eq!(n.z_layer, ZLayer::FloatingOverlay);
            let r = n.clipped_rect;
            assert!(viewport.contains_rect(r), "`{wid}` clipped outside viewport: {r:?}");
            assert!(
                (r.width() - expected_side).abs() < 0.5 && (r.height() - expected_side).abs() < 0.5,
                "`{wid}` must be a uniform {expected_side}x{expected_side} pt cell, got {r:?}"
            );
            symbol_rects.push((wid, r));
        }
    }
    // Single aligned horizontal row for the formatting strip, zero overlap between any floating buttons or editor.
    let strip_top = strip_rects[0].1.top();
    for (i, (id_a, ra)) in strip_rects.iter().enumerate() {
        assert!((ra.top() - strip_top).abs() < 0.5, "strip button `{id_a}` misaligned vertically: {ra:?}");
        assert!(!ra.intersects(editor_rect), "strip button `{id_a}` overlaps inline editor");
        for (id_b, rb) in strip_rects.iter().skip(i + 1) {
            assert!(!ra.intersects(*rb), "strip buttons `{id_a}` and `{id_b}` overlap: {ra:?} vs {rb:?}");
        }
        for (sym_id, rs) in &symbol_rects {
            assert!(!ra.intersects(*rs), "strip button `{id_a}` overlaps symbol `{sym_id}`: {ra:?} vs {rs:?}");
        }
    }
    for (i, (id_a, ra)) in symbol_rects.iter().enumerate() {
        assert!(!ra.intersects(editor_rect), "symbol `{id_a}` overlaps inline editor");
        for (id_b, rb) in symbol_rects.iter().skip(i + 1) {
            assert!(!ra.intersects(*rb), "symbols `{id_a}` and `{id_b}` overlap: {ra:?} vs {rb:?}");
        }
    }
}

#[test]
fn frame_reprojection_tracks_pan_and_zoom_without_blank_frames() {
    use super::async_raster::reproject_frame_rect;

    // Previous frame covered doc rect [20..80, 10..50] of a 100x60 scene.
    let prev_doc = [20.0, 10.0, 80.0, 50.0];
    // At 2x zoom with paper starting at (100, 50), paper_rect is 200x120.
    let paper = Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 120.0));
    let reproj = reproject_frame_rect(prev_doc, paper, 100.0, 60.0).expect("reprojected rect");
    assert!((reproj.left() - 140.0).abs() < 1e-3);
    assert!((reproj.top() - 70.0).abs() < 1e-3);
    assert!((reproj.right() - 260.0).abs() < 1e-3);
    assert!((reproj.bottom() - 150.0).abs() < 1e-3);

    // Panning paper by (+30, -15) shifts the reprojected rect by exactly (+30, -15).
    let panned = paper.translate(vec2(30.0, -15.0));
    let reproj_panned = reproject_frame_rect(prev_doc, panned, 100.0, 60.0).expect("panned reprojected rect");
    assert!((reproj_panned.left() - (reproj.left() + 30.0)).abs() < 1e-3);
    assert!((reproj_panned.top() - (reproj.top() - 15.0)).abs() < 1e-3);
    assert!((reproj_panned.width() - reproj.width()).abs() < 1e-3);
    assert!((reproj_panned.height() - reproj.height()).abs() < 1e-3);

    // Invalid scene dimensions return None safely.
    assert!(reproject_frame_rect(prev_doc, paper, 0.0, 60.0).is_none());
    assert!(reproject_frame_rect([f64::NAN, 0.0, 10.0, 10.0], paper, 100.0, 60.0).is_none());
}

#[test]
fn pure_pan_pixel_reuse_copies_overlap_and_matches_full_viewport_render() {
    use curvebook_chart::{ChartScene, FillPaint, Path2D, RectPt, ScenePrimitive, StrokePaint};
    use curvebook_doc::SheetId;
    use curvebook_palette::{CanvasPreviewFilter, Rgba8};
    use curvebook_render::render_viewport_words;

    use super::async_raster::{KeptViewportFrame, ViewportPanRenderReq, exposed_pan_strips, render_viewport_with_pan_reuse, whole_pixel_pan_delta};

    // Scale mismatch or sub-pixel translation must reject pure-pan reuse.
    assert_eq!(whole_pixel_pan_delta([2.0, 0.0, 0.0, 2.0, -10.0, -20.0], [2.0, 0.0, 0.0, 2.0, -22.0, -14.0]), Some((-12, 6)));
    assert_eq!(whole_pixel_pan_delta([2.0, 0.0, 0.0, 2.0, -10.0, -20.0], [3.0, 0.0, 0.0, 3.0, -22.0, -14.0]), None);
    assert_eq!(whole_pixel_pan_delta([2.0, 0.0, 0.0, 2.0, -10.0, -20.0], [2.0, 0.0, 0.0, 2.0, -10.5, -20.0]), None);

    // Exposed strips exceeding 50% of the viewport fall back to full render.
    assert!(exposed_pan_strips(100, 100, (12, -8)).is_some());
    assert!(exposed_pan_strips(100, 100, (60, 0)).is_none());

    let mut scene = ChartScene::new("pan-reuse", "PanReuse", 120.0, 90.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(15.0, 10.0, 80.0, 60.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(25, 115, 195))),
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)),
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(40.0, 25.0, 35.0, 25.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(210, 60, 40))),
        stroke: None,
        clip: None,
    });

    let sid = SheetId::new("pan-reuse");
    let mut renderer = curvebook_render::SceneRenderer::new();
    let mut kept: Option<KeptViewportFrame> = None;

    // Initial render at 2x zoom, offset (-20, -10) -> populates kept frame (`reused == false`).
    let aff0 = [2.0, 0.0, 0.0, 2.0, -20.0, -10.0];
    let (_, reused0) = render_viewport_with_pan_reuse(
        &mut renderer,
        &mut kept,
        &ViewportPanRenderReq {
            sheet_id: &sid,
            mutation_seq: 1,
            scene: &scene,
            width_px: 160,
            height_px: 120,
            view_affine: aff0,
            filter: CanvasPreviewFilter::Normal,
            may_copy: true,
        },
    )
    .expect("initial viewport render");
    assert!(!reused0);
    assert!(kept.is_some());

    // Pure pan by (-16, +10) px -> must reuse overlapping pixels (`reused == true`) and match
    // a fresh full-viewport render pixel-for-pixel.
    let aff1 = [2.0, 0.0, 0.0, 2.0, -36.0, 0.0];
    let (panned_img, reused1) = render_viewport_with_pan_reuse(
        &mut renderer,
        &mut kept,
        &ViewportPanRenderReq {
            sheet_id: &sid,
            mutation_seq: 1,
            scene: &scene,
            width_px: 160,
            height_px: 120,
            view_affine: aff1,
            filter: CanvasPreviewFilter::Normal,
            may_copy: true,
        },
    )
    .expect("panned viewport render");
    assert!(reused1, "whole-pixel pan with matching scene/scale must reuse pixels");

    let reference = render_viewport_words(&scene, 160, 120, aff1, CanvasPreviewFilter::Normal).expect("reference render");
    assert_eq!(panned_img.as_rgba_bytes(), reference.as_rgba_bytes(), "pure-pan reused frame must match direct viewport render");

    // Changing mutation_seq must invalidate kept pixels and render whole (`reused == false`).
    let (_, reused2) = render_viewport_with_pan_reuse(
        &mut renderer,
        &mut kept,
        &ViewportPanRenderReq {
            sheet_id: &sid,
            mutation_seq: 2,
            scene: &scene,
            width_px: 160,
            height_px: 120,
            view_affine: [2.0, 0.0, 0.0, 2.0, -40.0, 0.0],
            filter: CanvasPreviewFilter::Normal,
            may_copy: true,
        },
    )
    .expect("edited render");
    assert!(!reused2, "scene revision change must not copy stale pixels");
}

#[test]
fn sync_fast_path_respects_primitive_and_pixel_budgets() {
    use curvebook_chart::{ChartScene, Path2D, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    use super::async_raster::{SYNC_FAST_PATH_MAX_PRIMITIVES, is_light_scene};

    let mut light = ChartScene::new("light", "Light", 200.0, 150.0, Some(Rgba8::WHITE));
    assert!(is_light_scene(&light, 800, 600));
    assert!(!is_light_scene(&light, 2000, 2000), "pixel count exceeding budget must use async worker");

    for i in 0..=SYNC_FAST_PATH_MAX_PRIMITIVES {
        let y = f64::from(i as u32) * 0.5;
        light.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(0.0, y), PointPt::new(100.0, y)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
    }
    assert!(!is_light_scene(&light, 400, 300), "heavy primitive count must use async worker");
}

#[test]
fn dragged_textbox_text_moves_with_its_outline_in_the_same_frame() {
    use curvebook_chart::ChartScene;
    use curvebook_chart::scales::render_annotations;
    use curvebook_doc::{GraphAnnotation, ProjectDocument, RectPt as DocRectPt, SheetId};
    use curvebook_palette::Rgba8;

    use super::async_raster::drag_preview::paint_pending_drag_overlay;
    use super::{CanvasViewEguiState, CompositeSceneSpec, ImageGestureKind, ImageTransformGestureState, composite_async_scene_texture};

    let initial = DocRectPt::new(40.0, 30.0, 120.0, 30.0);
    let mut raw = ChartScene::new("g-drag", "Drag", 300.0, 220.0, Some(Rgba8::WHITE));
    render_annotations(
        &[GraphAnnotation::TextBox { bounds_pt: initial, markdown: String::from("Drag me"), bordered: true }],
        &ProjectDocument::default(),
        None,
        &mut raw,
    );
    let scene = Arc::new(raw);
    let sheet = SheetId::from("g-drag");
    // Paper at 1 screen point per scene point, so a doc-space move maps 1:1 to screen offsets.
    let paper = Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, 220.0));
    let ctx = egui::Context::default();
    let app = UiApp::new();
    let mut state = CanvasViewEguiState { synchronous_raster: true, ..CanvasViewEguiState::default() };
    let gesture = |dx: f64, dy: f64| ImageTransformGestureState {
        sheet_id: sheet.clone(),
        is_layout: false,
        target_index: 0,
        kind: ImageGestureKind::Move,
        start_scene_pt: [60.0, 40.0],
        start_screen_pt: [80.0, 60.0],
        initial_bounds_pt: initial,
        current_bounds_pt: DocRectPt::new(initial.x + dx, initial.y + dy, initial.width, initial.height),
        initial_rotation_deg: 0.0,
        current_rotation_deg: 0.0,
        initial_lock_aspect: true,
        shift_unlocked: false,
        cmd_held_at_start: false,
        duplicate_on_commit: false,
        initial_line_pts: None,
        current_line_pts: None,
    };

    // One frame: composite with the previous frame's offset, then the gesture consumes new pointer
    // motion (as the canvas overlays do), then the pending overlay is repositioned.
    let frame = |state: &mut CanvasViewEguiState, before: Option<(f64, f64)>, after: Option<(f64, f64)>| {
        state.image_gesture = before.map(|(dx, dy)| gesture(dx, dy));
        let mut out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() }, |ui| {
                let spec = CompositeSceneSpec {
                    scene: &scene,
                    sheet_id: &sheet,
                    paper_rect: paper,
                    viewport_rect: paper,
                    slot_tag: "main",
                    painter: ui.painter(),
                };
                composite_async_scene_texture(ui, &app, spec, state);
                state.image_gesture = after.map(|(dx, dy)| gesture(dx, dy));
                paint_pending_drag_overlay(ui.painter(), state);
            });
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => Some(mesh.calc_bounds()),
                _ => None,
            })
            .collect::<Vec<Rect>>()
    };

    let images = frame(&mut state, Some((0.0, 0.0)), Some((30.0, 10.0)));
    assert_eq!(images.len(), 2, "drag paints the figure without the annotation plus the annotation layer: {images:?}");
    let base = images[0];
    let overlay = images[1];
    assert_eq!(base, paper, "base layer covers the page");
    assert_eq!(overlay.min, paper.min + vec2(30.0, 10.0), "annotation layer must follow this frame's gesture, not lag a frame behind");

    let images = frame(&mut state, Some((30.0, 10.0)), Some((-12.0, 45.0)));
    assert_eq!(images.get(1).map(|r| r.min), Some(paper.min + vec2(-12.0, 45.0)));

    // Released without a commit (no document change): the preview is held briefly, then dropped
    // so the canvas returns to the committed figure.
    let _ = frame(&mut state, None, None);
    assert!(state.annotation_drag_preview.is_some(), "preview survives the release frame while the move commits");
    for _ in 0..3 {
        let _ = frame(&mut state, None, None);
    }
    assert!(state.annotation_drag_preview.is_none(), "an uncommitted move must not leave a stale preview on the canvas");
}

#[test]
fn text_toolbar_enables_for_selected_textbox_and_inline_title_when_views_taken() {
    use curvebook_doc::{GraphAnnotation, RectPt as DocRectPt};
    use curvebook_tools::{AxisKind, InlineTextSession, InlineTextTarget};
    use serde_json::json;

    use crate::egui_shell::control_bridge::commit_settled_pending_intents;
    use crate::egui_shell::inspect_bridge::render_egui_shell_frame;
    use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, PendingUiIntents};

    let mut app = UiApp::new();
    let _ = app.execute_command("project.openExample", json!({ "id": "dose_response_4pl" }));
    let Some(gs_id) = app.document().graph_sheets.first().map(|g| g.id.clone()) else {
        return;
    };
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": gs_id.as_str() }));
    let _ = app.execute_command(
        "graph.setSpec",
        json!({
            "sheet_id": gs_id.as_str(),
            "spec": {
                "title": "Dose-Response 4PL Foo",
                "annotations": [GraphAnnotation::TextBox {
                    bounds_pt: DocRectPt::new(40.0, 40.0, 120.0, 28.0),
                    markdown: String::from("Annotation"),
                    bordered: true,
                }],
            },
        }),
    );

    let ctx = egui::Context::default();
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
    let mut views = EguiShellViewState::default();
    views.canvas_view.synchronous_raster = true;
    views.canvas_view.active_viewport_sheet = Some(gs_id.clone());

    let run_shell_pass = |ctx: &egui::Context, app: &mut UiApp, views: &mut EguiShellViewState, events: Vec<egui::Event>, time: f64| {
        // Mirror `apps/curvebook/src/gui_window.rs`: `app.egui_views` is empty/default during
        // `render_egui_shell_frame` while live state lives solely in `views`.
        app.egui_views = EguiShellViewState::default();
        let mut meta = FrameInspectMeta::new();
        meta.viewport_rect = viewport;
        let mut intents = PendingUiIntents::default();
        let raw = egui::RawInput { screen_rect: Some(viewport), time: Some(time), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_egui_shell_frame(ui, app, views, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
        let _ = commit_settled_pending_intents(app, views, &mut intents, false);
        meta
    };

    let text_wids =
        ["toolbar.text_bold", "toolbar.text_italic", "toolbar.text_underline", "toolbar.text_color", "toolbar.text_align", "toolbar.text_options"];

    // 1. Nothing selected: all Text toolbar icons are disabled.
    let meta_none = run_shell_pass(&ctx, &mut app, &mut views, Vec::new(), 1.0);
    for wid in text_wids {
        let node = meta_none.find_by_widget_id(wid).expect("text toolbar button present");
        assert!(!node.enabled, "`{wid}` should be disabled with no text selection");
    }

    // 2. Selected Graph TextBox in `views` (with `app.egui_views` taken/empty): all 6 icons enabled.
    views.canvas_view.selected_graph_annotation = Some(0);
    let meta_box = run_shell_pass(&ctx, &mut app, &mut views, Vec::new(), 1.1);
    for wid in text_wids {
        let node = meta_box.find_by_widget_id(wid).expect("text toolbar button present");
        assert!(node.enabled, "`{wid}` must be enabled when a TextBox is selected in live views");
    }

    // 3. Active inline X Axis Title editor: style icons enabled, Align disabled.
    views.canvas_view.selected_graph_annotation = None;
    views.canvas_view.inline_text_session =
        Some(InlineTextSession::start(InlineTextTarget::AxisTitle { sheet_id: gs_id.clone(), axis: AxisKind::X }, "Log(Dose)"));
    let meta_axis = run_shell_pass(&ctx, &mut app, &mut views, Vec::new(), 1.2);
    for wid in ["toolbar.text_bold", "toolbar.text_italic", "toolbar.text_underline", "toolbar.text_color", "toolbar.text_options"] {
        let node = meta_axis.find_by_widget_id(wid).expect("text toolbar button present");
        assert!(node.enabled, "`{wid}` must be enabled while editing an axis title inline");
    }
    let align_axis = meta_axis.find_by_widget_id("toolbar.text_align").expect("align button present");
    assert!(!align_axis.enabled, "toolbar.text_align should stay disabled for axis titles");

    // 4. Active inline Graph Title editor: all 6 icons enabled, clicking Bold keeps editor open and
    //    styles the title, and pressing Enter commits the bold markup to the graph spec.
    views.canvas_view.inline_text_session =
        Some(InlineTextSession::start(InlineTextTarget::GraphTitle { sheet_id: gs_id.clone() }, "Dose-Response 4PL Foo"));
    let meta_title = run_shell_pass(&ctx, &mut app, &mut views, Vec::new(), 1.3);
    for wid in text_wids {
        let node = meta_title.find_by_widget_id(wid).expect("text toolbar button present");
        assert!(node.enabled, "`{wid}` must be enabled while editing the graph title inline");
    }
    // Settle focus on the inline editor, then click `toolbar.text_bold`.
    let meta_focused = run_shell_pass(&ctx, &mut app, &mut views, Vec::new(), 1.4);
    let bold_center = meta_focused.find_by_widget_id("toolbar.text_bold").expect("bold button").clipped_rect.center();
    let click_events = vec![
        egui::Event::PointerMoved(bold_center),
        egui::Event::PointerButton { pos: bold_center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        egui::Event::PointerButton { pos: bold_center, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
    ];
    let _ = run_shell_pass(&ctx, &mut app, &mut views, click_events, 1.5);
    assert!(views.canvas_view.inline_text_session.is_some(), "clicking toolbar.text_bold must not close the active inline graph title editor");
    let styled_markup = views.canvas_view.inline_text_session.as_ref().map(|s| s.serialized_markup()).unwrap_or_default();
    assert_eq!(styled_markup, "<b>Dose-Response 4PL Foo</b>");

    // Re-focus pass then open Color dropdown -> pick Blue -> verify session stays open and styles.
    let meta_bold_active = run_shell_pass(&ctx, &mut app, &mut views, Vec::new(), 1.6);
    assert_eq!(
        meta_bold_active.find_by_widget_id("toolbar.text_bold").and_then(|n| n.value.as_ref()),
        Some(&json!(true)),
        "toolbar.text_bold should show active toggled state when title is bold"
    );
    let color_center = meta_bold_active.find_by_widget_id("toolbar.text_color").expect("color button").clipped_rect.center();
    let open_color_events = vec![
        egui::Event::PointerMoved(color_center),
        egui::Event::PointerButton { pos: color_center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        egui::Event::PointerButton { pos: color_center, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
    ];
    let _ = run_shell_pass(&ctx, &mut app, &mut views, open_color_events, 1.65);
    let meta_color_dd = run_shell_pass(&ctx, &mut app, &mut views, Vec::new(), 1.68);
    assert!(
        views.canvas_view.inline_text_session.is_some(),
        "opening toolbar.text_color dropdown must not close the active inline graph title editor"
    );
    let blue_center = meta_color_dd.find_by_widget_id("toolbar.text_color.blue").expect("blue color option").clipped_rect.center();
    let pick_blue_events = vec![
        egui::Event::PointerMoved(blue_center),
        egui::Event::PointerButton { pos: blue_center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        egui::Event::PointerButton { pos: blue_center, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
    ];
    let _ = run_shell_pass(&ctx, &mut app, &mut views, pick_blue_events, 1.72);
    assert!(views.canvas_view.inline_text_session.is_some(), "picking a color from toolbar.text_color must keep the inline editor open");
    // Re-focus pass then press Enter to commit to GraphSheet.
    let _ = run_shell_pass(&ctx, &mut app, &mut views, Vec::new(), 1.76);
    let enter_events =
        vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
    let _ = run_shell_pass(&ctx, &mut app, &mut views, enter_events, 1.8);
    assert!(views.canvas_view.inline_text_session.is_none(), "Enter must commit and close the inline editor");
    let committed_title = app.document().graph_sheet(&gs_id).map(|g| g.spec.title.as_str()).unwrap_or("");
    assert_eq!(committed_title, "<color=\"#0072B2\"><b>Dose-Response 4PL Foo</b></color>");
}

#[test]
fn hybrid_clamping_keeps_dragged_items_selectable_and_hard_clamps_inserts() {
    use super::state;
    use curvebook_doc::RectPt as DocRectPt;

    // Soft-clamp keeps at least 16 pt on-paper for items larger than 16 pt.
    let far_left = state::soft_clamp_rect_to_scene(DocRectPt::new(-500.0, -500.0, 100.0, 60.0), 480.0, 340.0);
    assert!((far_left.x + far_left.width - state::MIN_ON_PAPER_PT).abs() < 1e-6);
    assert!((far_left.y + far_left.height - state::MIN_ON_PAPER_PT).abs() < 1e-6);

    let far_right = state::soft_clamp_rect_to_scene(DocRectPt::new(900.0, 900.0, 100.0, 60.0), 480.0, 340.0);
    assert!((far_right.x - (480.0 - state::MIN_ON_PAPER_PT)).abs() < 1e-6);
    assert!((far_right.y - (340.0 - state::MIN_ON_PAPER_PT)).abs() < 1e-6);

    // Small item (< 16 pt) keeps its full span on-paper.
    let small = state::soft_clamp_rect_to_scene(DocRectPt::new(-50.0, 500.0, 10.0, 8.0), 480.0, 340.0);
    assert!((small.x - 0.0).abs() < 1e-6);
    assert!((small.y - (340.0 - 8.0)).abs() < 1e-6);

    // Line move soft-clamp preserves vector length/direction while keeping bbox on-paper.
    let (ls, le) = state::soft_clamp_line_to_scene((-200.0, 10.0), (-150.0, 40.0), 480.0, 340.0);
    assert!(((le.0 - ls.0) - 50.0).abs() < 1e-6);
    assert!(((le.1 - ls.1) - 30.0).abs() < 1e-6);
    assert!((le.0 - state::MIN_ON_PAPER_PT).abs() < 1e-6);

    // Hard-clamp keeps the entire item inside [0, scene_w] x [0, scene_h].
    let hard = state::hard_clamp_rect_to_scene(DocRectPt::new(450.0, 320.0, 180.0, 120.0), 480.0, 340.0);
    assert!((hard.x - 300.0).abs() < 1e-6);
    assert!((hard.y - 220.0).abs() < 1e-6);
    assert!(hard.x + hard.width <= 480.0 + 1e-6 && hard.y + hard.height <= 340.0 + 1e-6);
}

#[test]
fn drag_preview_overlay_geometry_is_pan_independent_and_untruncated() {
    use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    let mut overlay = ChartScene::new("g-ov", "", 480.0, 340.0, None);
    let path = Path2D { commands: vec![PathCmd::MoveTo(PointPt::new(380.0, 20.0)), PathCmd::LineTo(PointPt::new(460.0, 90.0))] };
    overlay.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)), clip: None });

    let (w1, h1, aff1, doc1) = super::async_raster::drag_preview::compute_overlay_render_geometry(&overlay, [2.0, 2.0]);
    let (w2, h2, aff2, doc2) = super::async_raster::drag_preview::compute_overlay_render_geometry(&overlay, [2.0, 2.0]);
    assert_eq!((w1, h1, aff1, doc1), (w2, h2, aff2, doc2));
    // Full annotation span [380..460] x [20..90] is covered with padding, independent of viewport pan.
    assert!(doc1[0] <= 380.0 && doc1[2] >= 460.0);
    assert!(doc1[1] <= 20.0 && doc1[3] >= 90.0);
}

#[test]
fn split_mode_pinch_zoom_bounds_pan_and_wide_scene_fits_below_0_2() {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", serde_json::json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "rows": 3, "cols": 1 }))
        .expect("create data");
    app.execute_command("graph.create", serde_json::json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1", "title": "G1" })).expect("create graph");
    let gs_id = app.document().graph_sheets.first().expect("created graph").id.clone();
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(gs_id.clone());
    app.egui_views.canvas_view.active_viewport_sheet = Some(gs_id.clone());
    app.egui_views.canvas_view.fit_zoom_active = false;
    app.egui_views.canvas_view.manual_zoom = 1.0;
    app.egui_views.canvas_view.last_scene_size_pt = Some([480.0, 340.0]);
    app.egui_views.canvas_view.pan_pt = [0.0, 0.0];

    // Repeated huge off-center anchor pinch must keep split pan_pt finite and bounded.
    for _ in 0..10 {
        super::state::apply_pane_pinch_zoom(&mut app, false, 2.0, [1_000_000.0, -1_000_000.0]);
    }
    let pan = app.egui_views.canvas_view.pan_pt;
    assert!(pan[0].is_finite() && pan[1].is_finite());
    assert!(pan[0].abs() <= 5_000.0 && pan[1].abs() <= 5_000.0, "split pan_pt should stay bounded, got {pan:?}");
}

#[test]
fn page_layout_preset_and_orientation_rescale_all_item_kinds_inside_page() {
    use super::state;
    use crate::dialogs_canvas::PageLayoutComposerState;
    use curvebook_doc::{EmbeddedTableStyle, JournalWidthPreset, LayoutItem, PageOrientation, RectPt, SheetId};

    let mut composer = PageLayoutComposerState::default();
    composer.apply_preset(JournalWidthPreset::A4Landscape);
    let large_page = composer.to_layout_spec().page_size_pt();
    composer.items = vec![
        LayoutItem::LiveGraph {
            id: String::from("p1"),
            graph_sheet_id: SheetId::from("g-1"),
            bounds_pt: RectPt::new(large_page.width - 200.0, large_page.height - 150.0, 180.0, 130.0),
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveTable {
            id: String::from("t1"),
            source_sheet_id: SheetId::from("r-1"),
            tab_id: None,
            bounds_pt: RectPt::new(500.0, 400.0, 220.0, 120.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        },
        LayoutItem::TextCallout {
            id: String::from("c1"),
            markdown: String::from("Note"),
            bounds_pt: RectPt::new(650.0, 500.0, 160.0, 60.0),
            font_size_pt: 10.0,
        },
        LayoutItem::EmbeddedImage {
            id: String::from("i1"),
            asset_id: String::from("img-1"),
            bounds_pt: RectPt::new(600.0, 420.0, 200.0, 140.0),
            crop: curvebook_doc::CropInsetsPt::default(),
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            badge_override: None,
            border: None,
        },
    ];

    // Shrinking to SingleColumn85Mm must rescale/clamp every item inside the smaller page.
    composer.apply_preset(JournalWidthPreset::SingleColumn85Mm);
    let small_page = composer.to_layout_spec().page_size_pt();
    assert_eq!(composer.items.len(), 4);
    for item in &composer.items {
        let b = state::layout_item_bounds_doc(item);
        assert!(b.x >= 0.0 && b.y >= 0.0, "negative origin after preset shrink: {b:?}");
        assert!(b.x + b.width <= small_page.width + 0.1, "item exceeds width after preset shrink: {b:?} vs {small_page:?}");
        assert!(b.y + b.height <= small_page.height + 0.1, "item exceeds height after preset shrink: {b:?} vs {small_page:?}");
    }

    // Toggling orientation must also keep all 4 items strictly inside the rotated page.
    let next_orient = match composer.orientation {
        PageOrientation::Portrait => PageOrientation::Landscape,
        PageOrientation::Landscape => PageOrientation::Portrait,
    };
    composer.set_orientation(next_orient);
    let rotated_page = composer.to_layout_spec().page_size_pt();
    for item in &composer.items {
        let b = state::layout_item_bounds_doc(item);
        assert!(b.x >= 0.0 && b.y >= 0.0);
        assert!(b.x + b.width <= rotated_page.width + 0.1);
        assert!(b.y + b.height <= rotated_page.height + 0.1);
    }
}

#[test]
fn ruler_ticks_points_use_clean_decimal_steps_and_pixels_scale_by_dpi() {
    use super::layout_hud::{RulerDisplayUnit, compute_ruler_ticks, compute_ruler_ticks_for_display_unit};
    use curvebook_tools::canvas::PhysicalUnit;

    let pt_ticks = compute_ruler_ticks(0.0, 0.0, 300.0, 1.0, PhysicalUnit::Points);
    assert!(pt_ticks.len() >= 4, "expected at least 4 pt ticks, got {pt_ticks:?}");
    let step_pt = pt_ticks[1].1 - pt_ticks[0].1;
    assert!(matches!(step_pt, 10 | 20 | 50 | 100), "expected clean decimal pt step, got {step_pt}");

    let px_300 = compute_ruler_ticks_for_display_unit(0.0, 0.0, 300.0, 1.0, RulerDisplayUnit::Pixels, 300.0);
    let px_96 = compute_ruler_ticks_for_display_unit(0.0, 0.0, 300.0, 1.0, RulerDisplayUnit::Pixels, 96.0);
    assert!(px_300.len() >= 2 && px_96.len() >= 2);
    let step_300 = px_300[1].1 - px_300[0].1;
    let step_96 = px_96[1].1 - px_96[0].1;
    assert!(step_300 > step_96, "300 DPI pixel step ({step_300}) should exceed 96 DPI pixel step ({step_96})");

    assert_eq!(RulerDisplayUnit::Millimeters.next(), RulerDisplayUnit::Inches);
    assert_eq!(RulerDisplayUnit::Inches.next(), RulerDisplayUnit::Points);
    assert_eq!(RulerDisplayUnit::Points.next(), RulerDisplayUnit::Pixels);
    assert_eq!(RulerDisplayUnit::Pixels.next(), RulerDisplayUnit::Millimeters);
}

#[test]
fn actual_print_size_zoom_uses_screen_ppi_over_72_and_dispatches_via_command() {
    use super::state::{DEFAULT_SCREEN_PPI, actual_print_size_scale};

    assert!((actual_print_size_scale(DEFAULT_SCREEN_PPI) - (96.0 / 72.0)).abs() < 1e-6);
    assert!((actual_print_size_scale(144.0) - 2.0).abs() < 1e-6);
    assert!((actual_print_size_scale(f32::NAN) - (96.0 / 72.0)).abs() < 1e-6);
    assert!((actual_print_size_scale(10.0) - (96.0 / 72.0)).abs() < 1e-6);

    let mut app = UiApp::new();
    app.egui_views.canvas_view.screen_ppi = 144.0;
    let out = crate::control_io::dispatch_ui_command(&mut app, "view.zoomActualSize", &serde_json::json!({}))
        .expect("view.zoomActualSize command")
        .expect("view.zoomActualSize result");
    assert_eq!(out.get("fit").and_then(serde_json::Value::as_bool), Some(false));
    let zoom = out.get("zoom").and_then(serde_json::Value::as_f64).expect("numeric zoom");
    assert!((zoom - 2.0).abs() < 1e-6, "expected 144 / 72 = 2.0 zoom, got {zoom}");
    assert!(!app.egui_views.canvas_view.fit_zoom_active);
    assert!((app.egui_views.canvas_view.manual_zoom - 2.0).abs() < 1e-6);
}

#[test]
fn cb_1512_keyboard_undo_flushes_pending_canvas_nudge_and_blocks_redo() {
    use curvebook_doc::{
        ColumnDesignHint, ColumnTable, DataSheet, GraphAnnotation, GraphSheet, ProjectDocument, RectPt as DocRectPt, TableArchetype,
    };
    use serde_json::json;

    use super::nudge::{CanvasNudgeState, CanvasNudgeTarget};
    use crate::egui_shell::inspect_bridge::render_egui_shell_frame;
    use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, PendingUiIntents, UiIntent};

    let mut doc = ProjectDocument::new("NudgeUndo").unwrap();
    let ds = DataSheet::new("ds-1", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap())).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-1", &ds).unwrap();
    gs.initialized = true;
    gs.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: DocRectPt::new(40.0, 40.0, 100.0, 28.0),
        markdown: String::from("Note"),
        bordered: true,
    });
    let gs_id = gs.id.clone();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs).unwrap();
    doc.active_sheet_id = Some(gs_id.clone());

    // Fresh session so undo_depth == 0, then one undone rename so redo_depth == 1 while undo_depth == 0.
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.nav.welcome.open = false;
    let _ = app.execute_command("sheet.rename", json!({ "sheet_id": gs_id.as_str(), "title": "Renamed" }));
    let _ = app.execute_command("edit.undo", json!({}));
    assert_eq!(app.session().undo_depth(), 0);
    assert_eq!(app.session().redo_depth(), 1);

    let mut views = EguiShellViewState::default();
    views.canvas_view.active_viewport_sheet = Some(gs_id.clone());
    views.canvas_view.selected_graph_annotation = Some(0);
    views.canvas_view.active_nudge = Some(CanvasNudgeState {
        target: CanvasNudgeTarget::GraphAnnotation { sheet_id: gs_id, ann_index: 0 },
        initial_bounds_pt: DocRectPt::new(40.0, 40.0, 100.0, 28.0),
        initial_line_pts: None,
        accum_dx_pt: 5.0,
        accum_dy_pt: 0.0,
        last_key_time_sec: 0.0,
    });
    assert!(views.has_pending_edit(app.document()));

    let ctx = egui::Context::default();
    let run_shortcut = |views: &mut EguiShellViewState, modifiers: egui::Modifiers, key: egui::Key| -> Vec<String> {
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let mut out = ctx.run_ui(
            egui::RawInput {
                time: Some(0.05),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                events: vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }],
                ..Default::default()
            },
            |ui| {
                render_egui_shell_frame(ui, &app, views, &mut meta, &mut intents);
            },
        );
        out.textures_delta.clear();
        intents
            .intents()
            .iter()
            .filter_map(|i| match i {
                UiIntent::EngineCommand { command_id, .. } => Some(command_id.clone()),
                _ => None,
            })
            .collect()
    };

    // Redo must be blocked while a canvas nudge is pending (both Cmd+Shift+Z and Ctrl+Y).
    let cmd_mod = egui::Modifiers { command: true, ctrl: true, ..Default::default() };
    let redo_cmds = run_shortcut(&mut views, egui::Modifiers { shift: true, ..cmd_mod }, egui::Key::Z);
    assert!(!redo_cmds.iter().any(|c| c == "edit.redo"), "CB-1512: Redo must be blocked during pending canvas nudge: {redo_cmds:?}");
    assert!(views.has_pending_edit(app.document()), "pending nudge must still be active after blocked Redo");

    // Undo must be allowed even when undo_depth == 0 because a canvas nudge is pending.
    let undo_cmds = run_shortcut(&mut views, cmd_mod, egui::Key::Z);
    assert!(undo_cmds.iter().any(|c| c == "edit.undo"), "CB-1512: Undo must fire with pending canvas nudge even when undo_depth==0: {undo_cmds:?}");
}

#[test]
fn cb_1565_layout_reorder_panel_tracks_selected_panel_and_remaps_siblings() {
    use curvebook_doc::{
        ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec, ProjectDocument, RectPt as DocRectPt,
        TableArchetype,
    };
    use serde_json::json;

    use crate::egui_shell::PendingUiIntents;
    use crate::egui_shell::control_bridge::commit_settled_pending_intents;

    let mut doc = ProjectDocument::new("Reorder").unwrap();
    let ds = DataSheet::new("ds-1", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap())).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-1", &ds).unwrap();
    gs.initialized = true;
    let gs_id = gs.id.clone();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs).unwrap();
    let mut spec = LayoutSpec::default();
    for idx in 0..3 {
        spec.items.push(LayoutItem::LiveGraph {
            id: format!("panel-{idx}"),
            graph_sheet_id: gs_id.clone(),
            bounds_pt: DocRectPt::new(20.0 + f64::from(idx) * 160.0, 20.0, 140.0, 140.0),
            scale_percent: 100.0,
            badge_override: None,
        });
    }
    let ls = LayoutSheet::new("layout-1", "Figure 1", spec).unwrap();
    let ls_id = ls.id.clone();
    doc.add_layout_sheet(ls).unwrap();
    doc.active_sheet_id = Some(ls_id.clone());
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.egui_views.canvas_view.active_viewport_sheet = Some(ls_id.clone());
    app.egui_views.canvas_view.selected_panel_index = Some(0);

    let mut views = std::mem::take(&mut app.egui_views);
    let mut intents = PendingUiIntents::default();
    intents.push_engine("layout.reorderPanel", json!({ "sheet_id": ls_id.as_str(), "panel_index": 0, "action": "bring_to_front" }));
    let res = commit_settled_pending_intents(&mut app, &mut views, &mut intents, false);
    assert!(res.is_ok(), "reorder failed: {res:?}");
    assert_eq!(views.canvas_view.selected_panel_index, Some(2), "selected panel 0 moved to front (index 2)");

    // Sibling index remapping in both directions.
    views.canvas_view.selected_panel_index = Some(1);
    views.canvas_view.on_layout_panel_reordered(&ls_id, 2, 0);
    assert_eq!(views.canvas_view.selected_panel_index, Some(2));
    views.canvas_view.selected_panel_index = Some(1);
    views.canvas_view.on_layout_panel_reordered(&ls_id, 0, 2);
    assert_eq!(views.canvas_view.selected_panel_index, Some(0));

    // Undoing via `reset_ephemeral_project_state` clears index-based selection so another object is not selected (`CB-1846`).
    app.egui_views = views;
    app.egui_views.canvas_view.selected_panel_index = Some(1);
    app.egui_views.canvas_view.selected_graph_annotation = Some(0);
    app.reset_ephemeral_project_state();
    assert_eq!(app.egui_views.canvas_view.selected_panel_index, None);
    assert_eq!(app.egui_views.canvas_view.selected_graph_annotation, None);
}

#[test]
fn single_pane_pan_stays_isolated_per_sheet_and_analysis_change_invalidates_rev_cb1840_cb1844() {
    use curvebook_doc::SheetId;
    use serde_json::json;

    let mut app = UiApp::new();
    app.split.enabled = false;
    app.execute_command("sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })).expect("d1");
    app.execute_command("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 })).expect("c0");
    app.execute_command("table.setCell", json!({ "sheet_id": "d1", "row": 1, "col": 0, "value": 12.0 })).expect("c1");
    app.execute_command("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "G1" })).expect("g1");
    app.execute_command("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d1", "title": "G2" })).expect("g2");

    // CB-1840: adding or deleting a ResultSheet on the graph's data table must invalidate content rev.
    let ctx = egui::Context::default();
    let g1_id = SheetId::new("g1");
    let rev_before = super::async_raster::resolve_sheet_content_rev(&ctx, &app, &g1_id);
    let rs_out = app
        .execute_command(
            "analysis.run",
            json!({
                "source_sheet_id": "d1",
                "kind": { "DescriptiveStats": { "aggregation": "PerSubcolumn", "custom_upper_percentile": null, "run_normality_battery": false, "hypothetical_value": null } }
            }),
        )
        .expect("analysis.run");
    let rev_after_add = super::async_raster::resolve_sheet_content_rev(&ctx, &app, &g1_id);
    assert_ne!(rev_before, rev_after_add, "adding ResultSheet on graph's data table must change content rev");
    let rs_id = rs_out.payload["sheet_id"].as_str().expect("rs id").to_owned();
    app.execute_command("sheet.delete", json!({ "sheet_id": rs_id })).expect("delete rs");
    let rev_after_del = super::async_raster::resolve_sheet_content_rev(&ctx, &app, &g1_id);
    assert_ne!(rev_after_add, rev_after_del, "deleting ResultSheet on graph's data table must change content rev");

    // CB-1844: panning g1 in single-pane mode must not move g2 when switching sheets.
    let g2_id = SheetId::new("g2");
    app.egui_views.canvas_view.active_viewport_sheet = Some(g1_id.clone());
    let mut batch = crate::egui_shell::PendingUiIntents::new();
    batch.push(crate::egui_shell::UiIntent::CanvasPanDelta { secondary: false, delta_x: 75.0, delta_y: -30.0 });
    let _ = batch.commit_all_if_settled(&mut app, false);
    assert_eq!(app.egui_views.canvas_view.pan_pt, [75.0, -30.0]);
    let mut st = std::mem::take(&mut app.egui_views.canvas_view);
    super::sync_canvas_sheet_viewport_state(&mut st, app.document(), &app.canvas_dialogs, &g2_id);
    assert_eq!(st.pan_pt, [0.0, 0.0], "switching to g2 must start unpanned, not inherit g1 pan");
    let eff_g2 = super::resolve_canvas_pan(
        &app,
        &mut st,
        false,
        egui::vec2(400.0, 300.0),
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0)),
    );
    assert_eq!(eff_g2, egui::vec2(0.0, 0.0), "g2 effective pan must remain zero even while canvas_dialogs mirrored g1");
    super::sync_canvas_sheet_viewport_state(&mut st, app.document(), &app.canvas_dialogs, &g1_id);
    assert_eq!(st.pan_pt, [75.0, -30.0], "returning to g1 must restore g1's pan");
}

#[test]
fn textbox_resize_stores_dimensions_and_panel_duplicate_creates_unique_ids_cb1841_cb1847() {
    use curvebook_doc::{GraphAnnotation, LayoutItem, RectPt as DocRectPt, SheetId};
    use serde_json::json;

    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "d-tb", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false })).expect("d");
    app.execute_command("graph.create", json!({ "sheet_id": "g-tb", "data_sheet_id": "d-tb", "title": "G" })).expect("g");
    app.execute_command(
        "graph.setSpec",
        json!({ "sheet_id": "g-tb", "spec": { "annotations": [
            GraphAnnotation::TextBox { bounds_pt: DocRectPt::new(20.0, 20.0, 100.0, 30.0), markdown: "Hello".into(), bordered: true }
        ] } }),
    )
    .expect("setSpec");
    let gs = app.document().graph_sheet(&SheetId::new("g-tb")).expect("gs").clone();
    let mut intents = crate::egui_shell::PendingUiIntents::new();
    super::nudge::commit_graph_embedded_bounds(
        &gs,
        0,
        super::embedded_objects::EmbeddedAnnKind::TextBox,
        DocRectPt::new(20.0, 20.0, 210.0, 75.0),
        true,
        &mut intents,
    );
    let _ = intents.commit_all_if_settled(&mut app, false);
    match &app.document().graph_sheet(&SheetId::new("g-tb")).expect("gs").spec.annotations[0] {
        GraphAnnotation::TextBox { bounds_pt, .. } => {
            assert_eq!((bounds_pt.width, bounds_pt.height), (210.0, 75.0), "resizing TextBox must persist width & height");
        }
        other => panic!("expected TextBox, got {other:?}"),
    }

    // CB-1847: Duplicating the same layout panel twice produces unique `-copy` and `-copy-2` IDs.
    let item = LayoutItem::TextCallout {
        id: String::from("p1"),
        markdown: String::from("A"),
        bounds_pt: DocRectPt::new(10.0, 10.0, 80.0, 40.0),
        font_size_pt: 11.0,
    };
    let mut items = vec![item.clone()];
    let c1 = super::nudge::clone_layout_item_at(&item, DocRectPt::new(22.0, 22.0, 80.0, 40.0), &items);
    items.push(c1);
    let c2 = super::nudge::clone_layout_item_at(&item, DocRectPt::new(34.0, 34.0, 80.0, 40.0), &items);
    items.push(c2);
    assert_eq!(items[1].id(), "p1-copy");
    assert_eq!(items[2].id(), "p1-copy-2");
}
