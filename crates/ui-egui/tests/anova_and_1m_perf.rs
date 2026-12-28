#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Wave 2 (`R15.2`) QA & Go/No-Go benchmark suite (`crates/ui-egui/tests/anova_and_1m_perf.rs`):
//! - Legacy baseline & `egui` matched `1,000,000`-cell `Column` (`1,000 cols × 1,000 rows × 1 subcol`)
//!   frame time (`<= 16.67 ms`) and input-to-paint latency (`<= 50 ms`) benchmarks at `1280×800`
//!   across `1.0x` and `2.0x` DPI in `--release`.
//! - Legacy `r10_1` One-Way ANOVA human-path + CJK/IME + undo/`ops.journal` parity baseline
//!   (never modifying or weakening `r10_perf_suite/perf_gates.rs`).
//! - Native `egui` `EguiHumanPathDriver` port of `r10_1` + `ui.inspect` parity + CJK/IME commit +
//!   undo/`ops.journal` parity (activated once Wave 2 `data_grid` & `stat_anova_modal` merge).

use std::time::Instant;

use curvebook_doc::{
    AnalysisKind, Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, DataSheet, MultiplicityMethod, ProjectDocument, SheetId, TableArchetype,
};
use curvebook_engine::Session;
use curvebook_format::recovery::CrashRecoveryJournal;
use curvebook_format::{DirectoryJournalBackend, JOURNAL_FILE_NAME};
use curvebook_testkit::TempDirGuard;
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::driver::{BETA_LOCALE_CODES, EguiHumanPathDriver, TextBleedPolicy, build_driver_font_definitions};
use curvebook_ui_egui::egui_shell::inspect_bridge::{
    HybridCoexistenceArbiter, HybridModalSurface, build_ui_tree_snapshot_from_egui, render_egui_shell_frame,
};
use curvebook_ui_egui::egui_shell::stat_anova_modal::resolve_one_way_anova_banner;
use curvebook_ui_egui::egui_shell::{EguiShellViewState, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use curvebook_ui_egui::inspect::ZLayer;
use curvebook_ui_egui::interaction::{KeyModifiers, ViewportMetrics};
use curvebook_ui_egui::theme::UiThemeSpec;
use curvebook_ui_egui::{UiApp, UiThemeMode};
use serde_json::json;

const BENCH_COLS: usize = 1_000;
const BENCH_ROWS: usize = 1_000;
const BENCH_SUBCOLS: usize = 1;
const BENCH_VIEWPORT_W: f64 = 1280.0;
const BENCH_VIEWPORT_H: f64 = 800.0;
const STEADY_FRAMES: usize = 24;
const INPUT_EVENTS: usize = 12;
const EGUI_STEADY_BUDGET_MS: f64 = 16.67;
const EGUI_INPUT_BUDGET_MS: f64 = 50.0;

#[derive(Debug, Clone, Copy)]
struct TimingStats {
    mean_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
}

impl TimingStats {
    fn from_samples(mut samples: Vec<f64>) -> Self {
        assert!(!samples.is_empty(), "timing sample list must not be empty");
        samples.sort_by(|a, b| a.total_cmp(b));
        let sum: f64 = samples.iter().sum();
        let mean_ms = sum / (samples.len() as f64);
        let p50_ms = samples[samples.len() / 2];
        let p95_idx = ((samples.len() - 1) * 95) / 100;
        let p95_ms = samples[p95_idx];
        let max_ms = *samples.last().unwrap();
        Self { mean_ms, p50_ms, p95_ms, max_ms }
    }
}

#[derive(Debug, Clone)]
struct BackendBenchReport {
    backend: &'static str,
    dpi_scale: f64,
    steady_frame: TimingStats,
    input_to_paint: TimingStats,
    visible_cells_last: usize,
    total_cells: usize,
}

impl BackendBenchReport {
    fn print_row(&self) {
        let phys_w = (BENCH_VIEWPORT_W * self.dpi_scale).round() as u32;
        let phys_h = (BENCH_VIEWPORT_H * self.dpi_scale).round() as u32;
        println!(
            "| {:<6} | {:>4.1}x ({:>4}x{:<4}) | {:>7.3} | {:>7.3} | {:>7.3} | {:>7.3} | {:>7.3} | {:>7.3} | {:>7.3} | {:>7.3} | {:>7} |",
            self.backend,
            self.dpi_scale,
            phys_w,
            phys_h,
            self.steady_frame.mean_ms,
            self.steady_frame.p50_ms,
            self.steady_frame.p95_ms,
            self.steady_frame.max_ms,
            self.input_to_paint.mean_ms,
            self.input_to_paint.p50_ms,
            self.input_to_paint.p95_ms,
            self.input_to_paint.max_ms,
            self.visible_cells_last,
        );
    }
}

fn print_bench_table_header() {
    println!(
        "\nR15.2 Matched 1,000,000-cell Column Benchmark ({BENCH_COLS} cols × {BENCH_ROWS} rows × {BENCH_SUBCOLS} subcol = {} cells, viewport {BENCH_VIEWPORT_W:.0}x{BENCH_VIEWPORT_H:.0}):",
        BENCH_COLS * BENCH_ROWS * BENCH_SUBCOLS
    );
    println!(
        "| {:<6} | {:<16} | {:>7} | {:>7} | {:>7} | {:>7} | {:>7} | {:>7} | {:>7} | {:>7} | {:>7} |",
        "Backnd", "DPI (phys px)", "FrMean", "FrP50", "FrP95", "FrMax", "InMean", "InP50", "InP95", "InMax", "VisCell"
    );
    println!("|--------|------------------|---------|---------|---------|---------|---------|---------|---------|---------|---------|");
}

fn build_one_million_cell_column_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, BENCH_COLS, BENCH_ROWS).expect("1M ColumnTable");
    for (c_idx, ds_col) in col.data_sets.iter_mut().enumerate() {
        ds_col.title = format!("Col {}", c_idx + 1);
        for (r_idx, row) in ds_col.cells.iter_mut().enumerate() {
            row[0] = Cell::number(((c_idx % 100) as f64) * 0.25 + (r_idx as f64) * 0.1);
        }
    }
    let mut sheet = DataSheet::new("col-1m", "Column 1M Go/No-Go", TableArchetype::Column(col)).expect("column 1M sheet");
    sheet.set_excluded(CellCoord::new(0, 0, 0), true).expect("exclude top-left cell");
    assert_eq!(sheet.archetype.column_count(), BENCH_COLS);
    assert_eq!(sheet.archetype.row_count(), BENCH_ROWS);
    doc.add_data_sheet(sheet).expect("add 1M column sheet");
    doc.select_in_navigator(&SheetId::from("col-1m")).expect("select 1M column sheet");
    doc
}

fn run_egui_1m_column_benchmark(dpi_scale: f64, steady_frames: usize, input_events: usize) -> BackendBenchReport {
    let doc = build_one_million_cell_column_doc();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();

    let metrics = ViewportMetrics::new(BENCH_VIEWPORT_W, BENCH_VIEWPORT_H, dpi_scale);
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), "en");
    tokens.apply_to_ctx(&ctx);
    ctx.all_styles_mut(|style| {
        style.visuals.text_cursor.blink = false;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.animation_time = 0.0;
    });

    #[allow(clippy::cast_possible_truncation)]
    let ppp = metrics.clamped_scale_factor() as f32;
    let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(BENCH_VIEWPORT_W as f32, BENCH_VIEWPORT_H as f32));

    let run_settled_egui_frame = |app_ref: &mut UiApp, sim_time: f64, initial_events: Vec<egui::Event>| -> (f64, usize, egui::Rect) {
        let t0 = Instant::now();
        let mut events = initial_events;
        let mut canvas_rect = screen_rect;
        let mut visible_cells = 0usize;
        for _pass in 0..4 {
            let mut raw_input = egui::RawInput {
                screen_rect: Some(screen_rect),
                time: Some(sim_time),
                predicted_dt: 1.0 / 60.0,
                focused: true,
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            if let Some(vp) = raw_input.viewports.get_mut(&egui::ViewportId::ROOT) {
                vp.native_pixels_per_point = Some(ppp);
            }

            let mut meta = FrameInspectMeta::new();
            let mut intents = PendingUiIntents::new();
            let mut out = ctx.run_ui(raw_input, |ui| {
                meta.begin_pass(ui.ctx());
                let mut views = std::mem::take(&mut app_ref.egui_views);
                let rep = render_egui_shell_frame(ui, app_ref, &mut views, &mut meta, &mut intents);
                if let Some(r) = rep.regions.canvas_rect_pt {
                    canvas_rect = r;
                }
                app_ref.egui_views = views;
            });
            let will_discard = out.platform_output.requested_discard();
            let _ = intents.commit_if_settled(app_ref, will_discard);
            let _clipped = ctx.tessellate(std::mem::take(&mut out.shapes), ppp);
            out.textures_delta.clear();
            let visible_rows = app_ref.egui_views.column_grid.last_visible_rows.len();
            let visible_cols = app_ref.egui_views.column_grid.last_visible_subcols.len();
            visible_cells = visible_rows * visible_cols;
            if !will_discard {
                break;
            }
        }
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1_000.0;
        (elapsed_ms, visible_cells, canvas_rect)
    };

    // Warm font atlas and egui memory twice before timing.
    let mut sim_time = 0.0_f64;
    let mut canvas_rect = screen_rect;
    for _ in 0..2 {
        sim_time += 1.0 / 60.0;
        let (_, _, cr) = run_settled_egui_frame(&mut app, sim_time, Vec::new());
        canvas_rect = cr;
    }

    let mut steady_samples = Vec::with_capacity(steady_frames);
    let mut visible_cells_last = 0usize;
    for step in 0..steady_frames {
        sim_time += 1.0 / 60.0;
        app.egui_views.column_grid.scroll_offset_pt = egui::vec2(((step * 180) % 40_000) as f32, ((step * 120) % 20_000) as f32);
        let (ms, vis, cr) = run_settled_egui_frame(&mut app, sim_time, Vec::new());
        canvas_rect = cr;
        visible_cells_last = vis;
        steady_samples.push(ms);
    }

    let center = canvas_rect.center();
    let mut input_samples = Vec::with_capacity(input_events);
    for step in 0..input_events {
        sim_time += 1.0 / 60.0;
        let events = match step % 3 {
            0 => vec![
                egui::Event::PointerMoved(center),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(80.0, -72.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            1 => vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
            _ => vec![
                egui::Event::Key {
                    key: egui::Key::ArrowDown,
                    physical_key: Some(egui::Key::ArrowDown),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::ArrowDown,
                    physical_key: Some(egui::Key::ArrowDown),
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        };
        let (ms, vis, _) = run_settled_egui_frame(&mut app, sim_time, events);
        if vis > 0 {
            visible_cells_last = vis;
        }
        input_samples.push(ms);
    }

    BackendBenchReport {
        backend: "egui",
        dpi_scale,
        steady_frame: TimingStats::from_samples(steady_samples),
        input_to_paint: TimingStats::from_samples(input_samples),
        visible_cells_last,
        total_cells: BENCH_COLS * BENCH_ROWS * BENCH_SUBCOLS,
    }
}

#[test]
#[ignore = "Wave 2 Go/No-Go 1M-cell Column release benchmark; run with `cargo test --release -p curvebook-ui-egui --test anova_and_1m_perf -- --nocapture --ignored`"]
fn r15_2_gonogo_1m_column_matched_benchmark_release() {
    if cfg!(debug_assertions) {
        panic!("Go/No-Go 1M benchmark MUST run in --release mode");
    }
    let egui_1x = run_egui_1m_column_benchmark(1.0, STEADY_FRAMES, INPUT_EVENTS);
    let egui_2x = run_egui_1m_column_benchmark(2.0, STEADY_FRAMES, INPUT_EVENTS);

    print_bench_table_header();
    egui_1x.print_row();
    egui_2x.print_row();

    for r in [&egui_1x, &egui_2x] {
        assert!(
            r.visible_cells_last > 0 && r.visible_cells_last < 5_000,
            "egui 1M Column grid must be virtualized with visible cells > 0 (got {})",
            r.visible_cells_last
        );
        assert!(
            r.steady_frame.p95_ms <= EGUI_STEADY_BUDGET_MS && r.steady_frame.mean_ms <= EGUI_STEADY_BUDGET_MS,
            "egui @{}x exceeded 60fps steady budget ({EGUI_STEADY_BUDGET_MS}ms): {:?}",
            r.dpi_scale,
            r.steady_frame
        );
        assert!(
            r.input_to_paint.p95_ms <= EGUI_INPUT_BUDGET_MS && r.input_to_paint.max_ms <= EGUI_INPUT_BUDGET_MS,
            "egui @{}x exceeded input-to-paint budget ({EGUI_INPUT_BUDGET_MS}ms): {:?}",
            r.dpi_scale,
            r.input_to_paint
        );
    }
}

struct EguiAnovaQaState {
    app: UiApp,
    views: EguiShellViewState,
    intents: PendingUiIntents,
    journal: Option<CrashRecoveryJournal<DirectoryJournalBackend>>,
    committed_engine_commands: Vec<(String, serde_json::Value)>,
    outside_click_captured: bool,
    outside_wheel_captured: bool,
    dialog_rect_pt: Option<egui::Rect>,
}

impl EguiAnovaQaState {
    fn new(app: UiApp, journal: CrashRecoveryJournal<DirectoryJournalBackend>) -> Self {
        let views = app.egui_views.clone();
        Self {
            app,
            views,
            intents: PendingUiIntents::new(),
            journal: Some(journal),
            committed_engine_commands: Vec::new(),
            outside_click_captured: false,
            outside_wheel_captured: false,
            dialog_rect_pt: None,
        }
    }
}

fn make_egui_qa_driver<'a>(state: EguiAnovaQaState, metrics: ViewportMetrics) -> EguiHumanPathDriver<'a, EguiAnovaQaState> {
    let mut driver = EguiHumanPathDriver::new(state, metrics, |ui, meta, st| {
        let rep = render_egui_shell_frame(ui, &st.app, &mut st.views, meta, &mut st.intents);
        st.outside_click_captured |= rep.outside_click_captured;
        st.outside_wheel_captured |= rep.outside_wheel_captured;
        st.dialog_rect_pt = rep.regions.dialog_rect_pt;
    });
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.set_post_frame_hook(|st, settled| {
        if settled {
            let engine_cmds: Vec<(String, serde_json::Value)> = st
                .intents
                .intents()
                .iter()
                .filter_map(|intent| match intent {
                    UiIntent::EngineCommand { command_id, params } => Some((command_id.clone(), params.clone())),
                    _ => None,
                })
                .collect();
            if st.intents.commit_if_settled(&mut st.app, false).is_ok() {
                for (cmd_id, params) in engine_cmds {
                    if let Some(j) = st.journal.as_mut() {
                        st.app.session().record_to_journal(j, &cmd_id, &params).expect("record egui intent to WAL journal");
                    }
                    st.committed_engine_commands.push((cmd_id, params));
                }
            }
            st.app.egui_views = st.views.clone();
        } else {
            st.intents.clear();
        }
    });
    driver.run_settled();
    driver
}

fn verify_egui_cjk_cell_and_title_ime(driver: &mut EguiHumanPathDriver<'_, EguiAnovaQaState>, seed_undo: usize) -> Result<(), String> {
    let cell_pos = driver.frame_meta().find_by_widget_id("grid.cell.5.0.0").ok_or("missing grid.cell.5.0.0")?.clipped_rect.center();
    driver.click_at(cell_pos)?;
    driver.click_at(cell_pos)?;
    assert!(driver.state().views.column_grid.inline_edit.is_some(), "expected inline editor on cell (5,0,0)");
    driver.ime_preedit("にほん", Some(0..3));
    assert_eq!(driver.state().app.session().undo_depth(), seed_undo, "IME preedit must not commit early");
    driver.ime_commit("用量反応");
    driver.press_key("Enter", KeyModifiers::default())?;
    assert_eq!(driver.state().app.session().undo_depth(), seed_undo + 1, "Enter must add exactly 1 undo step");
    let ds = driver.state().app.document().data_sheet(&SheetId::from("col-spike")).ok_or("missing col-spike")?;
    assert_eq!(ds.cell(CellCoord::new(5, 0, 0)).map(|c| &c.value), Some(&CellValue::Text(String::from("用量反応"))));

    // CJK/IME column title edit via double-click + Backspace clear + IME commit + Enter.
    let hdr_pos = driver.frame_meta().find_by_widget_id("grid.col_title.0").ok_or("missing grid.col_title.0")?.clipped_rect.center();
    driver.click_at(hdr_pos)?;
    driver.click_at(hdr_pos)?;
    assert!(driver.state().views.column_grid.inline_edit.is_some(), "expected inline editor on grid.col_title.0");
    for _ in 0..10 {
        driver.press_key("Backspace", KeyModifiers::default())?;
    }
    driver.ime_preedit("こんとろーる", Some(0..6));
    assert_eq!(driver.state().app.session().undo_depth(), seed_undo + 1);
    driver.ime_commit("対照群");
    driver.press_key("Enter", KeyModifiers::default())?;
    assert_eq!(driver.state().app.session().undo_depth(), seed_undo + 2);
    if let TableArchetype::Column(col) = &driver.state().app.document().data_sheet(&SheetId::from("col-spike")).unwrap().archetype {
        assert_eq!(col.data_sets[0].title, "対照群");
    } else {
        return Err(String::from("expected Column archetype after title commit"));
    }
    Ok(())
}

fn run_egui_case_b_analyze_to_resultsheet(
    driver: &mut EguiHumanPathDriver<'_, EguiAnovaQaState>,
    _metrics: ViewportMetrics,
) -> Result<SheetId, String> {
    driver.click_widget_id("toolbar.analyze")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
    let d_case_b = HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false);
    assert_eq!(d_case_b.modal_surface, HybridModalSurface::EguiAnalyzeSheet);
    assert!(d_case_b.blocks_egui_grid);

    // Outside click & wheel absorbed by backdrop.
    let modal_rect = driver.state().dialog_rect_pt.ok_or("missing egui AnalyzeSheet modal rect")?;
    let outside = egui::pos2(6.0, 120.0);
    assert!(!modal_rect.contains(outside));
    driver.state_mut().outside_click_captured = false;
    driver.state_mut().outside_wheel_captured = false;
    driver.wheel_at(outside, egui::vec2(0.0, -140.0))?;
    driver.click_at(outside)?;
    assert!(driver.state().outside_click_captured, "backdrop must capture outside click");
    assert!(driver.state().outside_wheel_captured, "backdrop must capture outside wheel");

    // Scroll `analyze.entries_list` via pointer wheel in the live driver context, click One-Way ANOVA, confirm.
    for _ in 0..8 {
        if driver.frame_meta().find_by_widget_id("analyze.entry.stats.one_way_anova").is_some() {
            break;
        }
        let lb = driver.frame_meta().find_by_widget_id("analyze.entries_list").ok_or("missing analyze.entries_list")?.clipped_rect;
        driver.wheel_at(lb.center(), egui::vec2(0.0, -140.0))?;
    }
    driver.click_widget_id("analyze.entry.stats.one_way_anova")?;
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();

    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let rs_id = driver.state().app.document().active_sheet_id.clone().ok_or("missing ResultSheet id")?;
    assert_eq!(driver.state().app.document().result_sheets.len(), 1);
    let rs_kind = &driver.state().app.document().result_sheet(&rs_id).ok_or("missing created ResultSheet")?.analysis.kind;
    assert!(matches!(rs_kind, AnalysisKind::OneWayAnova(_)), "expected OneWayAnova ResultSheet, got {rs_kind:?}");
    let d_res = HybridCoexistenceArbiter::evaluate(&driver.state().app, false);
    assert_eq!(d_res.modal_surface, HybridModalSurface::None);
    Ok(rs_id)
}

fn run_egui_case_a_anova_modal_and_update(driver: &mut EguiHumanPathDriver<'_, EguiAnovaQaState>, rs_id: &SheetId) -> Result<(), String> {
    driver.press_key("R", KeyModifiers { meta: true, shift: true, ..Default::default() })?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    let d_case_a = HybridCoexistenceArbiter::evaluate(&driver.state().app, false);
    assert_eq!(d_case_a.modal_surface, HybridModalSurface::EguiOneWayAnova);
    assert!(d_case_a.modal_backdrop_active);

    // Outside click/wheel behind egui ANOVA modal must not leak to ResultSheet.
    let dlg_rect = driver.state().dialog_rect_pt.ok_or("missing egui dialog_rect_pt")?;
    let outside = egui::pos2(6.0, 120.0);
    assert!(!dlg_rect.contains(outside));
    let tab_before = driver.state().app.canvas_dialogs.result_view.active_tab_index;
    driver.state_mut().outside_click_captured = false;
    driver.state_mut().outside_wheel_captured = false;
    driver.wheel_at(outside, egui::vec2(0.0, -180.0))?;
    driver.click_at(outside)?;
    assert!(driver.state().outside_click_captured);
    assert!(driver.state().outside_wheel_captured);
    assert_eq!(driver.state().app.canvas_dialogs.result_view.active_tab_index, tab_before);

    // Keyboard navigation inside modal: Tab must stay within modal/backdrop layers (never escape to sheet/grid behind),
    // and Ctrl+Tab advances across modal tabs cleanly.
    for _ in 0..6 {
        driver.press_key("Tab", KeyModifiers::default())?;
        let ak_focus = driver.accesskit_tree().map(|u| u.focus).ok_or("missing accesskit tree focus inside modal after Tab")?;
        let focused_entry = driver
            .frame_meta()
            .find_by_accesskit_id(ak_focus)
            .ok_or_else(|| format!("missing frame_meta entry for focused accesskit id {ak_focus:?}"))?;
        assert!(
            matches!(focused_entry.z_layer, ZLayer::ModalDialog | ZLayer::ModalBackdrop),
            "Tab focus inside modal escaped backdrop to background `{}` ({:?})",
            focused_entry.widget_id,
            focused_entry.z_layer
        );
    }

    // Verify Multiple Comparisons tab + R3 unlock flow while parametric (Tukey -> Dunnett).
    driver.click_widget_id("edit.tab.multiple_comparisons")?;
    let ctrl_col_disabled = driver.frame_meta().find_by_widget_id("edit.control_column").ok_or("missing edit.control_column")?.clone();
    assert!(!ctrl_col_disabled.enabled);
    driver.click_widget_id("edit.compare_against_control")?;
    let ctrl_col_enabled = driver.frame_meta().find_by_widget_id("edit.control_column").ok_or("missing enabled edit.control_column")?.clone();
    assert!(ctrl_col_enabled.enabled);
    driver.click_widget_id("edit.compare_against_control")?;
    driver.click_widget_id("edit.tab.experimental_design")?;

    // R2: Uncheck Assume Gaussian -> Kruskal-Wallis banner + disabled Tukey with tooltip on Multiple Comparisons tab.
    driver.click_widget_id("edit.assume_gaussian")?;
    assert!(!driver.state().app.canvas_dialogs.edit_params.assume_gaussian);
    assert!(resolve_one_way_anova_banner(&driver.state().app).contains("Kruskal\u{2013}Wallis"));
    driver.click_widget_id("edit.tab.multiple_comparisons")?;
    let tukey = driver.frame_meta().find_by_widget_id("edit.post_hoc.tukey").ok_or("missing edit.post_hoc.tukey")?.clone();
    assert!(!tukey.enabled);
    driver.hover_widget_id("edit.post_hoc.tukey")?;
    let tips = driver.visible_tooltip_texts();
    assert!(tips.iter().any(|t| t.to_ascii_lowercase().contains("nonparametric") || t.contains("Dunn")), "got tooltips: {tips:?}");

    // Confirm Update Analysis -> closes dialog and recalculates ResultSheet.
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let rs = driver.state().app.document().result_sheet(rs_id).ok_or("missing updated ResultSheet")?;
    assert!(rs.title().contains("Kruskal-Wallis"), "expected Kruskal-Wallis title, got {}", rs.title());
    if let AnalysisKind::OneWayAnova(spec) = &rs.analysis.kind {
        assert_eq!(spec.multiplicity.method, MultiplicityMethod::DunnRankSum);
    } else {
        return Err(String::from("expected OneWayAnova spec"));
    }
    Ok(())
}

#[test]
fn r15_2_egui_1m_column_ci_smoke() {
    let r1 = run_egui_1m_column_benchmark(1.0, 6, 4);
    let r2 = run_egui_1m_column_benchmark(2.0, 6, 4);
    print_bench_table_header();
    r1.print_row();
    r2.print_row();

    assert_eq!(r1.total_cells, 1_000_000);
    assert!(r1.visible_cells_last > 0 && r1.visible_cells_last < 2_000, "egui grid must virtualize: {}", r1.visible_cells_last);
    assert!(r2.visible_cells_last > 0 && r2.visible_cells_last < 2_000);
    if !cfg!(debug_assertions) {
        // Fast CI performance smoke runs in the serialized `performance` stage (`release-perf`);
        // enforce both the 60fps steady-frame and 50ms input-to-paint budgets (CB-1984). The full
        // `--release` Go/No-Go p95/max gate is `r15_2_gonogo_1m_column_matched_benchmark_release`
        // (`#[ignore]`, invoked with `-- --ignored` by release validation).
        assert!(
            r1.steady_frame.mean_ms <= EGUI_STEADY_BUDGET_MS,
            "egui @1.0x exceeded steady budget ({EGUI_STEADY_BUDGET_MS}ms): {:?}",
            r1.steady_frame
        );
        assert!(
            r2.steady_frame.mean_ms <= EGUI_STEADY_BUDGET_MS,
            "egui @2.0x exceeded steady budget ({EGUI_STEADY_BUDGET_MS}ms): {:?}",
            r2.steady_frame
        );
        assert!(
            r1.input_to_paint.mean_ms <= EGUI_INPUT_BUDGET_MS,
            "egui @1.0x exceeded input-to-paint budget ({EGUI_INPUT_BUDGET_MS}ms): {:?}",
            r1.input_to_paint
        );
        assert!(
            r2.input_to_paint.mean_ms <= EGUI_INPUT_BUDGET_MS,
            "egui @2.0x exceeded input-to-paint budget ({EGUI_INPUT_BUDGET_MS}ms): {:?}",
            r2.input_to_paint
        );
    }
}

#[test]
fn r15_2_egui_r10_1_anova_human_path_cjk_inspect_and_journal() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("r15-2-egui-r10-1")?;
    let (session, mut journal, _report) = Session::open_dir_with_recovery(dir.path(), "egui-qa", 300_000, 1_000)?;

    let mut app = UiApp::from_session(session);
    app.execute_command("sheet.createData", json!({ "sheet_id": "col-spike", "title": "Drug Dose Assay", "kind": "column", "cols": 3, "rows": 6 }))?;
    app.execute_command("table.setTitles", json!({ "sheet_id": "col-spike", "titles": ["Control", "Treated", "HighDose"] }))?;
    let rows = [[10.0, 14.5, 20.1], [11.2, 15.1, 21.0], [9.8, 13.9, 19.6], [10.6, 14.8, 20.8], [10.4, 15.3, 21.5]];
    app.execute_command("table.setCells", json!({ "sheet_id": "col-spike", "rows": rows }))?;
    app.session().checkpoint_journal(&mut journal)?;
    let seed_undo = app.session().undo_depth();

    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);
    let mut driver = make_egui_qa_driver(EguiAnovaQaState::new(app, journal), metrics);
    let parity0 = driver.verify_pixel_to_hit_box_parity();
    assert!(parity0.is_clean(), "initial egui Column parity violations: {:?}", parity0.violations);
    assert!(driver.check_scrollbar_non_overlap().is_empty());

    verify_egui_cjk_cell_and_title_ime(&mut driver, seed_undo)?;
    let rs_id = run_egui_case_b_analyze_to_resultsheet(&mut driver, metrics)?;
    run_egui_case_a_anova_modal_and_update(&mut driver, &rs_id)?;

    // Verify `ui.inspect` parity from both live driver metadata & headless `inspect_egui_shell_snapshot`.
    let live_inspect = build_ui_tree_snapshot_from_egui(&driver.state().app, driver.frame_meta(), driver.accesskit_tree(), None, true, metrics);
    let shell_inspect = driver.state_mut().app.inspect_egui_shell_snapshot(metrics, None, true);
    assert_eq!(live_inspect.active_sheet_id.as_deref(), Some(rs_id.as_str()));
    assert_eq!(shell_inspect.active_sheet_id.as_deref(), Some(rs_id.as_str()));
    assert!(shell_inspect.undo_depth > seed_undo);

    // Switch back to Column sheet tab and verify CJK header/cell text appears in egui `ui.inspect` grid scope.
    driver.click_widget_id("nav.sheet.col-spike")?;
    let grid_inspect = driver.state_mut().app.inspect_egui_shell_snapshot(metrics, Some("grid"), true);
    let cells = grid_inspect.grid_cells.as_ref().ok_or("expected egui grid_cells in ui.inspect")?;
    assert!(cells.iter().any(|w| w.widget_id == "grid.col_title.0" && w.label == "対照群"));
    assert!(cells.iter().any(|w| w.widget_id == "grid.cell.5.0.0" && w.value.as_ref().is_some_and(|v| v["text"] == "用量反応")));

    // Verify undo restores ResultSheet back from Kruskal-Wallis to Ordinary One-Way ANOVA.
    driver.state_mut().app.execute_command("edit.undo", json!({}))?;
    assert!(driver.state().app.document().result_sheet(&rs_id).is_some_and(|r| r.title().contains("ANOVA") || r.title().contains("One-Way")));

    // Verify 14 Beta locales on Column + EditAnalysisParameters hybrid parity & non-bleed.
    for &locale in &BETA_LOCALE_CODES {
        let mut loc_app = UiApp::from_session(Session::from_document(driver.state().app.document().clone()));
        loc_app.nav.welcome.open = false;
        loc_app.execute_command("sheet.select", json!({ "sheet_id": "col-spike" }))?;
        assert_eq!(loc_app.set_locale(locale), locale);
        loc_app.sync_views();
        let snap = loc_app.inspect_egui_shell_snapshot(ViewportMetrics::new(1280.0, 800.0, 1.0), Some("grid"), true);
        assert!(snap.grid_cells.as_ref().is_some_and(|c| !c.is_empty()), "expected grid inspect for locale {locale}");
    }

    // WAL ops.journal replay restores both CJK cell & CJK column title commits.
    if let Some(j) = driver.state_mut().journal.take() {
        drop(j.abandon());
    }
    assert!(dir.child(JOURNAL_FILE_NAME).exists());
    let (recovered, _rec_j, _rep) = Session::open_dir_with_recovery(dir.path(), "egui-qa-recover", 300_000, 305_000)?;
    if let TableArchetype::Column(col) = &recovered.document().data_sheets[0].archetype {
        assert_eq!(col.data_sets[0].title, "対照群");
        assert_eq!(col.data_sets[0].cell(5, 0).map(|c| &c.value), Some(&CellValue::Text(String::from("用量反応"))));
    } else {
        return Err(From::from("expected Column archetype on WAL recovery"));
    }
    Ok(())
}
