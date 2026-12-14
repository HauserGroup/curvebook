#![forbid(unsafe_code)]
//! Consolidated shell chrome, curated menus, visual design tokens, GUI addendum,
//! growable dropdown, kittest idle-repaint, Phase 1 intent pipeline, `R10.23` desktop
//! gaps/shortcuts/copy, control-stream (`R1-S10-09`), and `SEC-16` regression tests.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, ConstantValue, CurveSamplePoint, DataSheet,
    DescriptiveSpec, EquationDisplayMode, ErrorCode, FittedCurveOverlay, FloatingNote, GraphAnnotation, GraphKind, GraphSheet, HookSource,
    ImportLinkSpec, InfoSheet, InternalLinkKind, LayoutItem, LayoutSheet, LayoutSpec, LinkSource, LinkedDataRegion, MultipleVariablesTable,
    MultiplicityMethod, NonlinearFitSpec, OneWayAnovaSpec, ParameterRule, ParameterScope, PlateCellOrigin, ProjectDocument, RectPt,
    ResultScalarEntry, ResultSheet, ResultStatus, SheetCellRange, SheetFolderKind, SheetId, TableArchetype, VariableRole,
};
use curvebook_engine::{Session, cmd as engine_cmd};
use curvebook_platform::sync::RwLock;
use curvebook_tools::GridCellCoord;
use curvebook_ui_egui::control_io::{ControlAuth, MAX_CONTROL_LINE_BYTES, serve_control_stream};
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::canvas_view::{
    CanvasViewContext, CanvasViewEguiState, canvas_async_worker_busy, canvas_async_worker_stats, render_canvas_view, render_canvas_view_for_sheet,
};
use curvebook_ui_egui::egui_shell::center_stage::{CenterStageContext, CenterStageFrameReport, render_center_stage};
use curvebook_ui_egui::egui_shell::command_palette::filter_palette_commands;
use curvebook_ui_egui::egui_shell::driver::{
    AccessKitRoleBounds, BETA_LOCALE_CODES, EguiHumanPathDriver, TextBleedPolicy, accesskit_accessible_name, build_driver_font_definitions,
    check_role_bounds_scrollbar_non_overlap,
};
use curvebook_ui_egui::egui_shell::fonts::{self, FontDiscoveryConfig, build_egui_font_definitions, build_egui_font_definitions_with_config};
use curvebook_ui_egui::egui_shell::inspect_bridge::{
    HybridCoexistenceArbiter, HybridModalSurface, ShellAboutFrameReport, inspect_live_egui_snapshot, render_egui_shell_frame,
};
use curvebook_ui_egui::egui_shell::stat_anova_modal::resolve_one_way_anova_banner;
use curvebook_ui_egui::egui_shell::top_bar_fit::{RightWidths, SearchVisibility, fit_right_group};
use curvebook_ui_egui::egui_shell::trailing_studio::GraphStudioTab;
use curvebook_ui_egui::egui_shell::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field};
use curvebook_ui_egui::egui_shell::welcome_hub::WelcomeLeftMode;
use curvebook_ui_egui::egui_shell::widgets::dropdown;
use curvebook_ui_egui::egui_shell::{
    EguiShellViewState, FrameInspectEntryInput, FrameInspectMeta, LayoutMetrics, PendingUiIntents, ShellLayoutInput, Tokens, UiIntent,
    color32_to_rgba8, rgba8_to_color32,
};
use curvebook_ui_egui::i18n::{BETA_ACTIVE_LOCALES, LOCALES, is_draft_translation_locale, locale_display_name, locale_picker_label};
use curvebook_ui_egui::inspect::{ScreenshotRegionTarget, ZLayer, inspect_ui_tree};
use curvebook_ui_egui::interaction::{KeyModifiers, PointerButton, ViewportMetrics};
use curvebook_ui_egui::os_integration::{OsAdapterAvailability, OsAdapterStatus, PlatformClipboardAdapter, StubPlatformClipboardAdapter};
use curvebook_ui_egui::search_engine::{SearchRecents, UnifiedSearchAction, UnifiedSearchItem, UnifiedSearchKind, query_unified};
use curvebook_ui_egui::theme::{UiThemeMode, UiThemeSpec, wcag_contrast_ratio};
use curvebook_ui_egui::workspace_nav::ActiveWorkspacePane;
use curvebook_ui_egui::{
    ClipboardBundle, CuratedMenuNode, CuratedMenuSection, DESKTOP_HOST_ROUTED_COMMANDS, EguiSurfaceScanner, FontBook, RenderTargetSpec, UI_COMMANDS,
    UiApp, WorkspaceLayoutPreferences, curated_menu_bar, dispatch_gui_action, dispatch_ui_command, format_shortcut_for_os,
    is_desktop_host_routed_command, menu_bar_tooltips, tr,
};
use egui::{Key, Modifiers, Pos2, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};

use crate::common::{
    PNG_SIGNATURE, ShellFixture, ShellTestState, TestRes, assert_clean_parity, call_control, cell_number, double_click_and_commit, ensure,
    fill_col_values, make_default_driver, make_shell_driver, make_shell_driver_with_state, replace_focused_text, seed_xy_data_and_graph_app,
    select_nav_kind_filter, set_textbox, settled_widget, widget_center, widget_rect,
};
use crate::helpers::{dclick_at, exec, has_widget, run_panel_driver, select_sheet_app as select_sheet, ui_cmd, widget_label};
use crate::human_wf_common::{EguiWfHarness, assert_input_to_paint_budget, assert_zero_shortcut_compliance, default_viewport};

// === Shared suite helpers ===

fn err_s<T, E: std::fmt::Display>(r: Result<T, E>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}

fn exec_all(app: &mut UiApp, cmds: &[(&str, Value)]) -> TestRes {
    for (c, p) in cmds {
        exec(app, c, p.clone())?;
    }
    Ok(())
}

fn set_doc_and_sync(app: &mut UiApp, doc: ProjectDocument) {
    *app.session_mut() = Session::from_document(doc);
    app.sync_views();
}

fn click_seq<S>(driver: &mut EguiHumanPathDriver<'_, S>, wids: &[&str]) -> TestRes {
    for &w in wids {
        driver.click_widget_id(w)?;
    }
    Ok(())
}

fn rclick<S>(driver: &mut EguiHumanPathDriver<'_, S>, pos: Pos2) -> TestRes {
    driver.click_at_button(pos, PointerButton::Secondary, KeyModifiers::default())
}

fn rclick_wid<S>(driver: &mut EguiHumanPathDriver<'_, S>, wid: &str) -> TestRes {
    rclick(driver, widget_center(driver, wid)?)
}

fn nav_open<S>(driver: &mut EguiHumanPathDriver<'_, S>, chip: &str, sheet: &str) -> TestRes {
    select_nav_kind_filter(driver, chip)?;
    driver.click_widget_id(sheet)
}

fn active_id(app: &UiApp) -> Option<&str> {
    app.document().active_sheet_id.as_ref().map(SheetId::as_str)
}

fn split_ids(app: &UiApp) -> (Option<&str>, Option<&str>) {
    (app.split.primary_sheet_id.as_ref().map(SheetId::as_str), app.split.secondary_sheet_id.as_ref().map(SheetId::as_str))
}

fn wid_enabled<S>(driver: &EguiHumanPathDriver<'_, S>, wid: &str) -> Result<bool, String> {
    Ok(settled_widget(driver, wid)?.enabled)
}

fn wcag(fg: egui::Color32, bg: egui::Color32) -> f64 {
    wcag_contrast_ratio(color32_to_rgba8(fg), color32_to_rgba8(bg))
}

fn ctrl_ok(app: &mut UiApp, id: u64, method: &str, params: Option<&Value>) -> Result<Value, String> {
    let req = if let Some(p) = params { json!({ "id": id, "method": method, "params": p }) } else { json!({ "id": id, "method": method }) };
    let r = call_control(app, &req)?;
    assert_eq!(r["ok"], json!(true));
    Ok(r)
}

fn assert_present<S>(driver: &EguiHumanPathDriver<'_, S>, wids: &[&str], ctx: &str) {
    for &w in wids {
        assert!(has_widget(driver, w), "{ctx}: missing `{w}`");
    }
}

fn assert_absent<S>(driver: &EguiHumanPathDriver<'_, S>, wids: &[&str], ctx: &str) {
    for &w in wids {
        assert!(!has_widget(driver, w), "{ctx}: unexpected `{w}`");
    }
}

fn seed_xy_row_titled_app() -> Result<UiApp, String> {
    let mut app = ShellFixture::new("Dose Response Project")
        .with_xy("ds-xy", "Dose Response", "X", &[1.0, 2.0, 4.0], &[("Y1", &[10.0, 25.0, 50.0]), ("Y2", &[12.0, 28.0, 52.0])])
        .with_graph("gs-1", "Dose Curve", "ds-xy", None, true)
        .with_active_sheet("ds-xy")
        .into_app();
    exec(&mut app, "table.setRowTitles", json!({ "sheet_id": "ds-xy", "titles": ["Control", "Low Dose", "High Dose"] }))?;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    Ok(app)
}

fn composite_layout_spec() -> LayoutSpec {
    LayoutSpec {
        items: vec![
            LayoutItem::LiveGraph {
                id: "panel-a".into(),
                graph_sheet_id: SheetId::from("graph-1"),
                bounds_pt: RectPt::new(24.0, 32.0, 320.0, 220.0),
                scale_percent: 100.0,
                badge_override: Some("A".into()),
            },
            LayoutItem::TextCallout {
                id: "callout-1".into(),
                bounds_pt: RectPt::new(360.0, 48.0, 160.0, 64.0),
                markdown: "Composite publication figure panel".into(),
                font_size_pt: 11.0,
            },
        ],
        ..LayoutSpec::default()
    }
}

fn make_driver_with_fonts(app: UiApp, metrics: ViewportMetrics, fonts: egui::FontDefinitions) -> EguiHumanPathDriver<'static, ShellTestState> {
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(ShellTestState::new(app), metrics, tokens, fonts, |ui, meta, st| {
        let rep = render_egui_shell_frame(ui, &st.app, &mut st.views, meta, &mut st.intents);
        (st.leading_rect_pt, st.trailing_rect_pt, st.footer_rect_pt) = (rep.leading_dock_rect_pt, rep.trailing_dock_rect_pt, rep.footer_rect_pt);
    });
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.set_post_frame_hook(|st, settled| {
        if settled {
            st.app.egui_views = st.views.clone();
            let _ = st.intents.commit_if_settled(&mut st.app, false);
            st.views = st.app.egui_views.clone();
        } else {
            st.intents.clear();
        }
    });
    driver.run_settled();
    driver
}

fn assert_clean_section_9_4(driver: &EguiHumanPathDriver<'_, ShellTestState>, label: &str) -> TestRes {
    assert_clean_parity(driver, label)?;
    let vp = driver.viewport_rect();
    for entry in &driver.frame_meta().entries {
        if (entry.widget_id.starts_with("toolbar.") || entry.widget_id.starts_with("menu.")) && entry.clipped_rect.right() > vp.right() + 0.5 {
            return Err(format!("{label}: `{}` overflowed {:.1}: {:?}", entry.widget_id, vp.right(), entry.clipped_rect));
        }
    }
    Ok(())
}

fn scan_locale_picker_labels<S>(driver: &mut EguiHumanPathDriver<'_, S>) -> Result<BTreeMap<usize, String>, String> {
    let mut seen = BTreeMap::new();
    for step in 0..=4 {
        for idx in 0..LOCALES.len() {
            if let Some(entry) = driver.frame_meta().find_by_widget_id(&format!("popup.menu.ui.locale.set.opt.{idx}")) {
                seen.insert(idx, entry.label.clone());
            }
        }
        if seen.len() == BETA_ACTIVE_LOCALES.len() || step == 4 {
            break;
        }
        driver.wheel_at(widget_center(driver, "popup.menu.ui.locale.set")?, egui::vec2(0.0, -160.0))?;
    }
    Ok(seen)
}

// === 1. Top Chrome, 14-Locale Responsive Layout, Split Presets & Command Palette ===

struct TopChromeHarnessState {
    app: UiApp,
    last_report: Option<ShellAboutFrameReport>,
    discard_next_frame: bool,
    discard_passes: usize,
    settled_passes: usize,
    wheel_capture_count: usize,
}

impl TopChromeHarnessState {
    fn new(locale: &str, host_draws_menu_bar: bool) -> Self {
        let mut app = UiApp::new();
        app.host_draws_menu_bar = host_draws_menu_bar;
        assert_eq!(app.set_locale(locale), locale);
        Self { app, last_report: None, discard_next_frame: false, discard_passes: 0, settled_passes: 0, wheel_capture_count: 0 }
    }
}

fn make_top_driver(state: TopChromeHarnessState, metrics: ViewportMetrics, locale: &str) -> EguiHumanPathDriver<'static, TopChromeHarnessState> {
    let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), locale);
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(state, metrics, tokens, build_driver_font_definitions(), |ui, meta, state| {
        if state.discard_next_frame {
            state.discard_next_frame = false;
            ui.ctx().request_discard("r15_3 multi-pass layout");
        }
        let mut intents = PendingUiIntents::new();
        let mut views = std::mem::take(&mut state.app.egui_views);
        let report = render_egui_shell_frame(ui, &state.app, &mut views, meta, &mut intents);
        state.app.egui_views = views;
        state.wheel_capture_count += usize::from(report.outside_wheel_captured);
        state.last_report = Some(report);
        let will_discard = ui.ctx().will_discard();
        if will_discard {
            state.discard_passes += 1;
        } else {
            state.settled_passes += 1;
        }
        let _ = intents.commit_if_settled(&mut state.app, will_discard);
    });
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver
}

fn seed_xy_graph(state: &mut TopChromeHarnessState, ds: &str, gs: &str, rows: usize) -> TestRes {
    exec_all(
        &mut state.app,
        &[
            ("sheet.createData", json!({ "sheet_id": ds, "title": "Assay Data", "kind": "xy", "cols": 3, "rows": rows })),
            ("graph.create", json!({ "sheet_id": gs, "data_sheet_id": ds, "title": "Dose Curve" })),
        ],
    )?;
    let _ = state.app.execute_command("sheet.select", json!({ "sheet_id": ds }));
    Ok(())
}

fn assert_tier_heights(driver: &EguiHumanPathDriver<'_, TopChromeHarnessState>, host_menu: bool, label: &str) -> TestRes {
    let rep = driver.state().last_report.as_ref().ok_or_else(|| format!("{label}: missing report"))?;
    let t2 = rep.tier2_rect_pt.ok_or_else(|| format!("{label}: missing tier2"))?;
    let is_compact =
        driver.state().app.compact_toolbar || driver.frame_meta().viewport_rect.height() < LayoutMetrics::CANONICAL.compact_toolbar_max_h_pt;
    let expected_t2 = if is_compact { 52.0 } else { 114.0 };
    assert!((t2.height() - expected_t2).abs() <= 1.0, "{label}: t2={} expected {expected_t2}", t2.height());
    let t1 = rep.tier1_rect_pt.ok_or_else(|| format!("{label}: missing tier1"))?;
    let expected_t1 = if host_menu { 38.0 } else { 28.0 };
    assert!((t1.height() - expected_t1).abs() <= 1.0, "{label}: t1={} expected {expected_t1}", t1.height());
    Ok(())
}

#[test]
fn top_chrome_all_beta_locales_zero_bleed_640x420_and_1440x600() -> TestRes {
    for &locale in &BETA_LOCALE_CODES {
        for &host_menu in &[false, true] {
            let mut state = TopChromeHarnessState::new(locale, host_menu);
            seed_xy_graph(&mut state, "ds-1", "gs-1", 8)?;
            let mut driver = make_top_driver(state, ViewportMetrics::new(1440.0, 600.0, 1.0), locale);
            assert_clean_parity(&driver, &format!("{locale} host={host_menu} 1440x600"))?;
            assert_tier_heights(&driver, host_menu, &format!("{locale} host={host_menu} wide"))?;
            assert!(has_widget(&driver, "toolbar.command_palette") && !has_widget(&driver, "toolbar.preset"));
            if host_menu {
                assert_eq!(settled_widget(&driver, "toolbar.project_title")?.role, "titlebar");
                assert!(!driver.frame_meta().entries.iter().any(|e| e.widget_id.starts_with("menu.")));
            }
            driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.5));
            assert_clean_parity(&driver, &format!("{locale} host={host_menu} 640x420@1.5x"))?;
            assert_tier_heights(&driver, host_menu, &format!("{locale} host={host_menu} compact"))?;
            assert_present(&driver, &["toolbar.home", "toolbar.group.analysis", "toolbar.command_palette", "toolbar.group.pane"], locale);
            for e in &driver.frame_meta().entries {
                if e.widget_id.starts_with("toolbar.") || e.widget_id.starts_with("menu.") {
                    assert!(e.clipped_rect.right() <= 640.5, "{locale} `{}` overflowed: {:?}", e.widget_id, e.clipped_rect);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn r20_18_and_r20_9_logo_home_button_and_icon_only_undo_redo_tooltips() -> TestRes {
    let (undo_sc, redo_sc) = if cfg!(target_os = "macos") { ("⌘Z", "⇧⌘Z") } else { ("Ctrl+Z", "Ctrl+Shift+Z") };
    for &host_menu in &[false, true] {
        let mut state = TopChromeHarnessState::new("de", host_menu);
        seed_xy_graph(&mut state, "ds-logo", "gs-logo", 4)?;
        let mut driver = make_top_driver(state, ViewportMetrics::new(1280.0, 720.0, 1.0), "de");
        let home = settled_widget(&driver, "toolbar.home")?.clone();
        assert_eq!(home.label, "Start");
        assert!(home.clipped_rect.width() >= 36.0 && home.clipped_rect.height() >= 24.0);
        let brand = settled_widget(&driver, "toolbar.brand_mark")?.clone();
        let redo = settled_widget(&driver, "toolbar.redo")?.clone();
        // #51: `toolbar.brand_mark` (About) lives in the right-hand Help group Row 2 while `toolbar.home`
        // is a full-height anchor on the far left.
        assert!(brand.clipped_rect.left() > redo.clipped_rect.right(), "brand_mark must sit in the right-hand Help group");
        assert!(home.clipped_rect.height() >= 70.0 && home.clipped_rect.left() < redo.clipped_rect.left());
        driver.hover_widget_id("toolbar.home")?;
        assert!(driver.visible_tooltip_texts().iter().any(|t| t == "Start"));
        for (wid, key, sc) in [("toolbar.undo", "toolbar.undo", undo_sc), ("toolbar.redo", "toolbar.redo", redo_sc)] {
            let e = settled_widget(&driver, wid)?.clone();
            assert!(e.clipped_rect.width() == 36.0 && e.clipped_rect.height() == 36.0 && e.label == tr("de", key));
            driver.hover_widget_id(wid)?;
            assert!(driver.visible_tooltip_texts().iter().any(|t| t.contains(sc)));
        }
        driver.click_widget_id("toolbar.home")?;
        assert!(driver.state().app.egui_views.launcher_open);
        driver.click_widget_id("toolbar.home")?;
        assert!(!driver.state().app.egui_views.launcher_open);
        exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": "ds-logo", "row": 0, "col": 0, "value": 42.0 }))?;
        for (wid, sc) in [("toolbar.undo", undo_sc), ("toolbar.redo", redo_sc)] {
            for _ in 0..8 {
                driver.step_single_frame();
            }
            driver.run_settled();
            assert!(wid_enabled(&driver, wid)?);
            driver.hover_widget_id(wid)?;
            assert!(driver.visible_tooltip_texts().iter().any(|t| t.contains(sc)));
            if wid == "toolbar.undo" {
                driver.click_widget_id(wid)?;
            }
        }
    }
    Ok(())
}

#[test]
fn top_chrome_tier2_adaptive_strips_all_sheet_contexts_and_overflow_menu() -> TestRes {
    let mut driver = make_top_driver(TopChromeHarnessState::new("en", true), ViewportMetrics::new(1280.0, 720.0, 1.0), "en");
    assert_present(&driver, &["toolbar.new", "toolbar.open"], "empty");
    assert_absent(&driver, &["toolbar.analyze"], "empty");
    assert!(!wid_enabled(&driver, "toolbar.split")?);
    let app = &mut driver.state_mut().app;
    exec(app, "sheet.createData", json!({ "sheet_id": "ds-col", "title": "Column Controls", "kind": "column", "cols": 3, "rows": 6 }))?;
    for col in 0..3 {
        for row in 0..4 {
            exec(app, "table.setCell", json!({ "sheet_id": "ds-col", "row": row, "col": col, "value": 10.0 + col as f64 + row as f64 * 0.5 }))?;
        }
    }
    driver.run_settled();
    // R27.4 / R31.3: DataStructured exposes Analyze + Change + Import + Export; Navigator keeps New Graph.
    assert!(wid_enabled(&driver, "toolbar.analyze")? && wid_enabled(&driver, "nav.new.graphs")?);
    assert_absent(&driver, &["toolbar.new_graph"], "data_nav_expanded");
    let app = &mut driver.state_mut().app;
    exec(app, "sheet.createData", json!({ "sheet_id": "ds-mv", "title": "Cohort MV", "kind": "multiple_variables", "cols": 3, "rows": 4 }))?;
    driver.run_settled();
    assert_present(&driver, &["toolbar.analyze", "toolbar.formula_bar"], "mv");
    assert_absent(&driver, &["toolbar.randomize_groups", "toolbar.sample_rows"], "mv");
    let rs_out = exec(&mut driver.state_mut().app, "analysis.run", json!({ "source_sheet_id": "ds-col", "kind": "one_way_anova" }))?;
    let rs_id = rs_out.payload["sheet_id"].as_str().ok_or("missing result sheet_id")?.to_owned();
    select_sheet(&mut driver.state_mut().app, &rs_id)?;
    driver.run_settled();
    for wid in ["toolbar.edit_params", "toolbar.change_data", "toolbar.interpret"] {
        assert!(wid_enabled(&driver, wid)?, "ResultSheet `{wid}` disabled");
    }
    assert_absent(&driver, &["toolbar.methods_report", "toolbar.diagnostics"], "result_r27_2");
    let cmds = [("graph.create", json!({ "sheet_id": "gs-col", "data_sheet_id": "ds-col" })), ("sheet.select", json!({ "sheet_id": "gs-col" }))];
    exec_all(&mut driver.state_mut().app, &cmds)?;
    driver.run_settled();
    assert_present(&driver, &["toolbar.graph_type", "toolbar.format", "toolbar.format_points", "toolbar.export_figure"], "graph");
    assert_absent(&driver, &["toolbar.axes", "toolbar.format_graph", "toolbar.export_svg"], "graph");
    if let Some(info_id) = driver.state().app.document().info_sheets.first().map(|s| s.id.as_str().to_owned()) {
        let _ = driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": info_id }));
        driver.run_settled();
        assert!(wid_enabled(&driver, "toolbar.info_add_constant")?);
        let ng = settled_widget(&driver, "nav.new.graphs")?;
        assert!(ng.command_id.as_deref() == Some("graph.create") && ng.enabled);
        let graphs_before = driver.state().app.document().graph_sheets.len();
        driver.click_widget_id("nav.new.graphs")?;
        assert_eq!(driver.state().app.document().graph_sheets.len(), graphs_before + 1);
        let _ = driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": info_id }));
        driver.run_settled();
        driver.click_widget_id("toolbar.info_add_constant")?;
    }
    let lcmds = [("layout.create", json!({ "sheet_id": "ls-1", "title": "Figure 1" })), ("sheet.select", json!({ "sheet_id": "ls-1" }))];
    exec_all(&mut driver.state_mut().app, &lcmds)?;
    driver.run_settled();
    let cb = settled_widget(&driver, "toolbar.layout_composer")?;
    assert_eq!((cb.command_id.as_deref(), cb.label.as_str()), (Some("ui.layout.composer.open"), tr("en", "cmd.ui.layout.composer.open")));
    assert_present(&driver, &["toolbar.layout_composer", "toolbar.layout_align", "toolbar.export_figure"], "layout");
    assert_absent(&driver, &["toolbar.rulers", "toolbar.canvas_preset"], "layout");
    driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.0));
    let _ = driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "ds-mv" }));
    driver.run_settled();
    if has_widget(&driver, "toolbar.overflow") {
        driver.click_widget_id("toolbar.overflow")?;
        assert!(has_widget(&driver, "popup.toolbar.overflow"));
    }
    assert!(!has_widget(&driver, "sheet.tab.ds-col"));
    Ok(())
}

#[test]
fn top_chrome_split_presets_and_reset_workspace() -> TestRes {
    let mut state = TopChromeHarnessState::new("en", false);
    seed_xy_graph(&mut state, "ds-s1", "gs-s1", 5)?;
    let mut driver = make_top_driver(state, ViewportMetrics::new(1440.0, 600.0, 1.0), "en");
    assert!(!has_widget(&driver, "toolbar.preset"));
    assert_eq!(driver.state().app.workspace_layout_preferences(), WorkspaceLayoutPreferences::default());
    assert!(driver.state().app.nav.navigator_open && !driver.state().app.family_open && driver.state().app.nav.inspector_open);
    driver.click_widget_id("nav.collapse_rail")?;
    driver.press_egui_key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
    driver.press_egui_key(Key::I, Modifiers::COMMAND | Modifiers::SHIFT);
    let mut custom_prefs = driver.state().app.workspace_layout_preferences();
    (custom_prefs.leading_width_pt, custom_prefs.trailing_width_pt) = (Some(312.0), Some(356.0));
    driver.state_mut().app.apply_workspace_layout_preferences(custom_prefs);
    driver.run_settled();
    let app = &driver.state().app;
    assert!(app.family_open && app.egui_views.leading_collapsed_rail && !app.egui_views.trailing_collapsed_rail);
    driver.click_widget_id("menu.window")?;
    assert!(has_widget(&driver, "menu.ui.workspace.preset"));
    let reset_entry = settled_widget(&driver, "menu.ui.workspace.reset")?;
    assert_eq!((reset_entry.label.as_str(), reset_entry.z_layer, reset_entry.enabled), ("Reset Workspace", ZLayer::DropdownMenu, true));
    driver.click_widget_id("menu.ui.workspace.reset")?;
    assert_eq!(driver.state().app.workspace_layout_preferences(), WorkspaceLayoutPreferences::default());
    assert!(driver.state().app.nav.navigator_open && !driver.state().app.family_open && driver.state().app.nav.inspector_open);
    driver.click_widget_id("toolbar.split")?;
    let dg = settled_widget(&driver, "toolbar.split.preset.data_graph")?;
    assert!(dg.enabled && dg.z_layer == ZLayer::DropdownMenu);
    driver.click_widget_id("toolbar.split.preset.data_graph")?;
    assert!(driver.state().app.split.enabled && split_ids(&driver.state().app) == (Some("ds-s1"), Some("gs-s1")));
    click_seq(&mut driver, &["toolbar.split", "toolbar.split.preset.swap"])?;
    assert_eq!(split_ids(&driver.state().app), (Some("gs-s1"), Some("ds-s1")));
    let cmd_mod = Modifiers { command: true, mac_cmd: true, ..Modifiers::NONE };
    driver.press_egui_key(Key::Backslash, cmd_mod);
    assert!(!driver.state().app.split.enabled);
    driver.press_egui_key(Key::Backslash, cmd_mod);
    assert!(driver.state().app.split.enabled);
    Ok(())
}

#[test]
fn command_palette_keyboard_nav_fuzzy_search_backdrop_capture_and_discard_guard() -> TestRes {
    let mut driver = make_top_driver(TopChromeHarnessState::new("en", true), ViewportMetrics::new(640.0, 420.0, 1.0), "en");
    let cmd_mod = Modifiers { command: true, mac_cmd: true, ..Modifiers::NONE };
    driver.press_egui_key(Key::K, cmd_mod);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
    assert_clean_parity(&driver, "Command Palette 640x420")?;
    let bd = settled_widget(&driver, "modal.backdrop")?;
    assert!(bd.z_layer == ZLayer::ModalBackdrop && (bd.clipped_rect.width() - 640.0).abs() <= 1.0 && (bd.clipped_rect.height() - 420.0).abs() <= 1.0);
    let dialog = settled_widget(&driver, "palette.dialog")?;
    assert!(dialog.z_layer == ZLayer::ModalDialog && dialog.clipped_rect.bottom() <= 420.0);
    let wheel_before = driver.state().wheel_capture_count;
    driver.wheel_at(egui::pos2(12.0, 210.0), egui::vec2(0.0, -40.0))?;
    assert!(driver.state().wheel_capture_count > wheel_before);
    driver.type_text("Change Analysis Parameters")?;
    let disabled_item = settled_widget(&driver, "palette.item.0")?;
    assert!(!disabled_item.enabled && disabled_item.disabled_reason.as_deref() == Some("Open a Result sheet first"));
    driver.click_at(egui::pos2(12.0, 210.0))?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    driver.set_viewport(ViewportMetrics::new(1440.0, 600.0, 1.0));
    driver.click_widget_id("toolbar.command_palette")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
    driver.type_text("New")?;
    let before_down = driver.state().app.canvas_dialogs.command_palette.selected_index;
    driver.press_egui_key(Key::ArrowDown, Modifiers::NONE);
    assert_ne!(driver.state().app.canvas_dialogs.command_palette.selected_index, before_down);
    driver.press_egui_key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(driver.state().app.canvas_dialogs.command_palette.selected_index, before_down);
    driver.state_mut().app.canvas_dialogs.command_palette.query = String::from("New Page Layout");
    driver.run_settled();
    let st = driver.state_mut();
    (st.discard_next_frame, st.discard_passes, st.settled_passes) = (true, 0, 0);
    let (layouts_before, undo_before) = (driver.state().app.document().layout_sheets.len(), driver.state().app.session().undo_depth());
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(driver.state().discard_passes >= 1);
    assert_eq!((driver.state().app.document().layout_sheets.len(), driver.state().app.session().undo_depth()), (layouts_before, undo_before));
    driver.run_settled();
    assert_eq!(driver.state().app.document().layout_sheets.len(), layouts_before);
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert_eq!((driver.state().app.document().layout_sheets.len(), driver.state().app.session().undo_depth()), (layouts_before + 1, undo_before + 1));
    Ok(())
}

#[test]
fn command_palette_project_new_guards_dirty_project_across_human_and_shell_routes() -> TestRes {
    use crate::common::commit_shell_intents;

    // 1. Human Command Palette activation (`Enter` on `project.new`) on a dirty project.
    let (mut app, _, _) = seed_xy_data_and_graph_app("ds-1", "gs-1")?;
    exec(&mut app, "table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "subcol": 0, "value": 99.0 }))?;
    assert!(app.session().is_dirty(), "precondition: project must be dirty");
    let sheet_count_before = app.document().data_sheets.len();
    let title_before = app.document().title.clone();

    let mut driver = make_default_driver(app);
    driver.click_widget_id("toolbar.command_palette")?;
    driver.type_text(">project.new")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);

    assert!(driver.state().app.session().is_dirty(), "human palette activation must preserve dirty state");
    assert_eq!(driver.state().app.document().data_sheets.len(), sheet_count_before, "human palette activation must preserve dirty sheets");
    assert_eq!(driver.state().app.document().title, title_before);
    assert!(
        driver.state().app.egui_views.app_modals.unsaved_changes_open,
        "human palette activation on dirty project.new must open unsaved-changes prompt"
    );
    assert!(driver.frame_meta().find_by_widget_id("dialog.unsaved_changes").is_some());

    // Cancel preserves dirty project.
    driver.click_widget_id("dialog.button.cancel")?;
    assert!(!driver.state().app.egui_views.app_modals.unsaved_changes_open);
    assert!(driver.state().app.session().is_dirty());
    assert_eq!(driver.state().app.document().data_sheets.len(), sheet_count_before);

    // 2. Shell Enter route (`DialogButtonAction("ok")` / `commit_command_palette_action`) on a dirty project.
    driver.state_mut().app.canvas_dialogs.open_command_palette();
    driver.state_mut().app.canvas_dialogs.command_palette.query = String::from("project.new");
    driver.state_mut().app.canvas_dialogs.command_palette.selected_index = 0;
    driver.state_mut().intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    let res = commit_shell_intents(&mut driver);
    assert!(res.is_ok(), "shell Enter route must prompt instead of erroring: {res:?}");
    assert!(driver.state().app.session().is_dirty(), "shell Enter route must preserve dirty state");
    assert_eq!(driver.state().app.document().data_sheets.len(), sheet_count_before, "shell Enter route must preserve dirty sheets");
    assert!(driver.state().app.egui_views.app_modals.unsaved_changes_open, "shell Enter route on dirty project.new must open unsaved-changes prompt");

    // Confirming Don't Save proceeds with `project.new`.
    driver.click_widget_id("dialog.button.dont_save")?;
    assert!(!driver.state().app.egui_views.app_modals.unsaved_changes_open);
    assert_eq!(driver.state().app.document().title, "Untitled Project");
    assert!(driver.state().app.document().data_sheets.is_empty());
    Ok(())
}

#[test]
fn da_05_06_top_chrome_popups_dismiss_on_escape() -> TestRes {
    for (host_menu, vp, trigger, popup) in [
        (true, ViewportMetrics::new(1440.0, 600.0, 1.0), "toolbar.split", "toolbar.split.preset.data_graph"),
        (false, ViewportMetrics::new(420.0, 420.0, 1.0), "toolbar.overflow", "popup.toolbar.overflow"),
    ] {
        let mut state = TopChromeHarnessState::new("en", host_menu);
        seed_xy_graph(&mut state, "ds-esc", "gs-esc", 4)?;
        let mut driver = make_top_driver(state, vp, "en");
        driver.click_widget_id(trigger)?;
        assert!(has_widget(&driver, popup));
        driver.press_egui_key(Key::Escape, Modifiers::NONE);
        assert!(!has_widget(&driver, popup));
    }
    Ok(())
}

#[test]
fn aud_07_23_08_14_18_and_09_26_44_history_top_bar_fit_search_recents_and_palette() -> TestRes {
    let mut doc_h = err_s(ProjectDocument::new("Hist"))?;
    let mut views = EguiShellViewState::default();
    for id in ["s1", "s2", "s3", "s4"] {
        let tbl = err_s(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1))?;
        doc_h.data_sheets.push(err_s(DataSheet::new(id, id, TableArchetype::Column(tbl)))?);
        views.record_active_sheet_visit(&SheetId::new(id));
    }
    views.history_cursor = 2;
    doc_h.data_sheets.retain(|ds| ds.id.as_str() != "s1");
    doc_h.active_sheet_id = Some(SheetId::new("s3"));
    views.sync_history_with_document(&doc_h);
    let exp_hist = vec![SheetId::new("s2"), SheetId::new("s3"), SheetId::new("s4")];
    assert_eq!((&views.active_sheet_history, views.history_cursor, views.can_go_forward()), (&exp_hist, 1, true));
    let rw = RightWidths { room: 180.0, has_pinned_badge: false, switcher: 0.0, field: 176.0, icon: 48.0, gap: 6.0, trailing_extra: 56.0 };
    let tight = fit_right_group(&rw);
    assert!(!tight.switcher && tight.switcher_w == 0.0 && tight.search == SearchVisibility::Field);
    let mut recents = SearchRecents::default();
    recents.record(&UnifiedSearchItem {
        kind: UnifiedSearchKind::Command,
        title: "Undo".into(),
        subtitle: "Edit".into(),
        category_badge: "Command".into(),
        shortcut: "Cmd+Z".into(),
        match_spans: Vec::new(),
        enabled: true,
        score: 100,
        action: UnifiedSearchAction::RunCommand { command_id: "edit.undo".into(), is_ui_command: false },
        completion_text: "Undo".into(),
    });
    let hits = query_unified(&UiApp::new(), "", 20, &recents);
    assert!(
        hits.iter().any(|it| matches!(&it.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "edit.undo") && !it.enabled)
    );
    for cmd in ["table.importPrism", "table.importPzfx", "table.importXlsx"] {
        assert!(is_desktop_host_routed_command(cmd));
    }
    let mut doc_cp = err_s(ProjectDocument::new("Palette"))?;
    doc_cp.info_sheets.push(err_s(InfoSheet::new_preseeded("info-1", "Info"))?);
    let mut app = UiApp::from_session(Session::from_document(doc_cp));
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": false }))?;
    select_sheet(&mut app, "info-1")?;
    app.sync_views();
    assert!(filter_palette_commands(&app, "ui.sheet.find", 24).iter().all(|r| r.id != "ui.sheet.find"));
    select_sheet(&mut app, "ds-1")?;
    app.sync_views();
    assert!(filter_palette_commands(&app, "ui.sheet.find", 24).iter().any(|r| r.id == "ui.sheet.find"));
    Ok(())
}

#[test]
fn r20_21_command_tooltips_render_summary_only_and_preserve_beginner_in_metadata() -> TestRes {
    let mut state = TopChromeHarnessState::new("en", false);
    seed_xy_graph(&mut state, "ds-r2021", "gs-r2021", 4)?;
    let mut driver = make_top_driver(state, ViewportMetrics::new(1440.0, 600.0, 1.0), "en");
    let pal_tip = curvebook_ui_egui::menus::command_tooltip(&driver.state().app, "ui.palette.open").ok_or("missing ui.palette.open")?;
    let proj_new_tip = curvebook_ui_egui::menus::command_tooltip(&driver.state().app, "project.new").ok_or("missing project.new")?;
    let new_tip = curvebook_ui_egui::menus::command_tooltip(&driver.state().app, "sheet.createData").ok_or("missing sheet.createData")?;
    let lay_tip = curvebook_ui_egui::menus::command_tooltip(&driver.state().app, "layout.create").ok_or("missing layout.create")?;
    for tip in [&pal_tip, &proj_new_tip, &new_tip, &lay_tip] {
        assert!(!tip.beginner.is_empty() && tip.format_tooltip().contains(tip.beginner));
    }
    let expected_k = if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" };
    driver.hover_widget_id("toolbar.command_palette")?;
    let pt = driver.visible_tooltip_texts();
    assert!(pt.iter().any(|t| t == pal_tip.summary) && pt.iter().any(|t| t.contains(expected_k)) && !pt.iter().any(|t| t.contains(pal_tip.beginner)));
    driver.hover_widget_id("toolbar.new")?;
    let nt = driver.visible_tooltip_texts();
    assert!(nt.iter().any(|t| t == proj_new_tip.summary) && !nt.iter().any(|t| t.contains(proj_new_tip.beginner)));
    driver.click_widget_id("menu.insert")?;
    // Shortcutted menu items show a compact tooltip without beginner copy; full-word items with no shortcut stay clean.
    driver.hover_widget_id("menu.layout.create")?;
    assert!(driver.visible_tooltip_texts().is_empty(), "menu.layout.create should omit redundant prose");
    driver.hover_widget_id("menu.sheet.createData")?;
    let new_tips = driver.visible_tooltip_texts();
    assert!(!new_tips.iter().any(|t| t.contains(new_tip.beginner)), "menu.sheet.createData: {new_tips:?}");
    Ok(())
}

// === 2. Curated Menu Bar Hygiene & OS-Adaptive Placement ===

fn collect_menu_ids(sections: &[CuratedMenuSection]) -> Vec<&'static str> {
    fn visit(nodes: &[CuratedMenuNode], out: &mut Vec<&'static str>) {
        for node in nodes {
            match node {
                CuratedMenuNode::Action(tip) => out.push(tip.command_id),
                CuratedMenuNode::Submenu { children, .. } => visit(children, out),
                CuratedMenuNode::Separator => {}
            }
        }
    }
    let mut ids = Vec::new();
    for sec in sections {
        visit(&sec.nodes, &mut ids);
    }
    ids
}

fn check_menu_container(nodes: &[CuratedMenuNode], locale: &str, path: &str, global_cmds: &mut HashSet<&'static str>) -> TestRes {
    const FORBIDDEN: &[&str] = &["Dialog", "Archetype", "Wizard", "QOL-", "R15"];
    let mut labels = HashSet::new();
    for node in nodes {
        match node {
            CuratedMenuNode::Separator => {}
            CuratedMenuNode::Action(tip) => {
                ensure(global_cmds.insert(tip.command_id), format!("dup command `{}` ({locale}) at `{path}`", tip.command_id))?;
                ensure(labels.insert(tip.localized_label.to_owned()), format!("dup label `{}` in `{path}` ({locale})", tip.localized_label))?;
                if locale == "en"
                    && let Some(bad) = FORBIDDEN.iter().find(|f| tip.label.contains(**f) || tip.localized_label.contains(**f))
                {
                    return Err(format!("jargon `{bad}` in `{}`", tip.localized_label));
                }
                let wants_ell = curvebook_ui_egui::menus::command_needs_more_input(tip.command_id);
                ensure(
                    !tip.localized_label.ends_with("...") && !tip.label.ends_with("..."),
                    format!("I6.3 ASCII ellipsis on `{}` ({locale})", tip.command_id),
                )?;
                ensure(
                    tip.localized_label.ends_with('…') == wants_ell && tip.label.ends_with('…') == wants_ell,
                    format!("I6.3 ellipsis mismatch on `{}` ({locale}): `{}` / `{}`", tip.command_id, tip.localized_label, tip.label),
                )?;
            }
            CuratedMenuNode::Submenu { id, title, children, .. } => {
                ensure(labels.insert(title.clone()), format!("dup submenu `{title}` in `{path}` ({locale})"))?;
                if locale == "en"
                    && let Some(bad) = FORBIDDEN.iter().find(|f| title.contains(**f))
                {
                    return Err(format!("jargon `{bad}` in submenu `{title}` ({id})"));
                }
                check_menu_container(children, locale, &format!("{path}/{id}"), global_cmds)?;
            }
        }
    }
    Ok(())
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn r15_8_curated_menu_bar_hygiene_and_parity() -> TestRes {
    const EXPECTED_KEYS: &[&str] = &[
        "menu.file",
        "menu.edit",
        "menu.view",
        "menu.insert",
        "menu.analyze",
        "menu.change",
        "menu.arrange",
        "menu.family",
        "menu.window",
        "menu.help",
    ];
    for &loc in BETA_ACTIVE_LOCALES {
        let mut app = UiApp::new();
        app.locale = loc.to_owned();
        let sections = curated_menu_bar(&app);
        assert_eq!(sections.iter().map(|s| s.menu_key).collect::<Vec<_>>(), EXPECTED_KEYS);
        let mut seen_cmds = HashSet::new();
        for sec in &sections {
            assert!(sec.nodes.iter().filter(|n| !matches!(n, CuratedMenuNode::Separator)).count() <= 15);
            check_menu_container(&sec.nodes, loc, sec.menu_key, &mut seen_cmds)?;
        }
        let flat = menu_bar_tooltips(&app);
        assert_eq!(flat.iter().map(|s| s.menu_key).collect::<Vec<_>>(), EXPECTED_KEYS);
        assert_eq!(flat.iter().flat_map(|s| s.items.iter().map(|it| it.command_id)).collect::<Vec<_>>(), collect_menu_ids(&sections));
    }
    let mut app = UiApp::new();
    let seed_cmds = [
        ("sheet.createData", json!({ "sheet_id": "ds-menu", "kind": "column", "cols": 2, "rows": 4 })),
        ("table.setCell", json!({ "sheet_id": "ds-menu", "row": 0, "col": 0, "value": 12.0 })),
        ("graph.create", json!({ "sheet_id": "gs-menu", "data_sheet_id": "ds-menu" })),
        ("layout.create", json!({ "sheet_id": "ls-menu", "title": "Menu Layout" })),
    ];
    exec_all(&mut app, &seed_cmds)?;
    app.sync_views();
    for (path, expected_cmd) in [
        ("File/Import/Import Data", "ui.import.data.open"),
        ("File/Import/Plate Map Editor", "ui.import.reshape.open"),
        ("Change/Convert Table Format", "ui.table.convertArchetype.open"),
    ] {
        let res = err_s(dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "path": path })))?;
        assert_eq!(res["command_id"], expected_cmd);
        app.canvas_dialogs.active_dialog = ActiveDialog::None;
    }
    let set_cell_spec = engine_cmd::registry().get("table.setCell").ok_or("missing table.setCell spec")?;
    assert!(!collect_menu_ids(&curated_menu_bar(&app)).contains(&set_cell_spec.id));
    let leg_p = json!({ "path": set_cell_spec.menu_path, "params": { "sheet_id": "ds-menu", "row": 1, "col": 0, "value": 9.0 } });
    assert_eq!(err_s(dispatch_gui_action(&mut app, "ui.invoke_menu", leg_p))?["command_id"], "table.setCell");
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1440.0, 820.0);
    let file_subs = [
        ("menu.file.import", "menu.ui.import.reshape.open"),
        ("menu.file.export", "menu.ui.export.figure.open"),
        ("menu.file.checkpoints", "menu.project.listCheckpoints"),
    ];
    let insert_subs = [("menu.insert.object", "menu.graph.insertImage")];
    for (top, submenus) in [("menu.file", &file_subs[..]), ("menu.insert", &insert_subs[..])] {
        driver.click_widget_id(top)?;
        if top == "menu.file" {
            assert!(has_widget(&driver, "menu.project.saveTemplate"));
        }
        for &(sub, child) in submenus {
            driver.hover_widget_id(sub)?;
            assert!(has_widget(&driver, child), "{sub} must surface {child}");
            if sub == "menu.file.import" {
                let imp_req = [
                    "menu.ui.import.data.open",
                    "menu.table.importPzfx",
                    "menu.table.importPrism",
                    "menu.ui.import.reshape.open",
                    "menu.ui.import.warnings.open",
                ];
                let imp_abs = ["menu.table.importCsv", "menu.table.importXlsx", "menu.table.importPlateMap", "menu.table.importTidyLong"];
                assert_present(&driver, &imp_req, sub);
                assert_absent(&driver, &imp_abs, sub);
            } else if sub == "menu.file.export" {
                assert_present(&driver, &["menu.ui.canvas.preflight"], sub);
                assert_absent(&driver, &["menu.export.pdf", "menu.export.png", "menu.export.svg", "menu.export.tiff"], sub);
            }
        }
        driver.press_egui_key(Key::Escape, Modifiers::NONE);
    }
    driver.click_widget_id("menu.view")?;
    assert_eq!(widget_label(&driver, "menu.ui.gallery.toggle")?, "Gallery");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("menu.window")?;
    let re = settled_widget(&driver, "menu.ui.workspace.reset")?;
    assert_eq!((re.label.as_str(), re.enabled), ("Reset Workspace", true));
    assert!(has_widget(&driver, "menu.ui.workspace.preset"));
    assert!(has_widget(&driver, "menu.ui.split.toggle"));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("menu.arrange")?;
    assert!(has_widget(&driver, "menu.ui.layout.composer.open"));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("menu.change")?;
    let (rand_e, samp_e) = (settled_widget(&driver, "menu.ui.table.randomizeGroups")?, settled_widget(&driver, "menu.ui.table.randomSampleRows")?);
    assert_eq!((rand_e.label.as_str(), samp_e.label.as_str(), rand_e.enabled, samp_e.enabled), ("Randomize Groups…", "Sample Rows…", true, true));
    assert!(has_widget(&driver, "menu.ui.graph.bubblePlot.open"));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert_eq!(driver.state().last_intent_error, None);
    for &loc in LOCALES {
        let mut win_app = UiApp::new();
        (win_app.locale, win_app.host_draws_menu_bar) = (loc.to_owned(), false);
        let win_sections = curated_menu_bar(&win_app);
        let win_ids = collect_menu_ids(&win_sections);
        for req in ["app.quit", "app.preferences", "app.about", "window.close", "ui.zoom.in", "ui.zoom.out", "ui.zoom.fitSheet"] {
            assert!(win_ids.contains(&req), "in-window ({loc}) missing `{req}`");
        }
        let edit_sec = win_sections.iter().find(|s| s.menu_key == "menu.edit").ok_or("missing menu.edit")?;
        let settings = edit_sec.flat_actions().into_iter().find(|i| i.command_id == "app.preferences").ok_or("missing app.preferences")?;
        assert!(!settings.localized_label.contains("...") && settings.localized_label.ends_with('…'));
        if loc == "en" {
            assert_eq!(settings.localized_label, "Settings…");
        }
        let mut mac_app = UiApp::new();
        (mac_app.locale, mac_app.host_draws_menu_bar) = (loc.to_owned(), true);
        let mac_ids = collect_menu_ids(&curated_menu_bar(&mac_app));
        for omitted in ["app.quit", "app.preferences", "app.about"] {
            assert!(!mac_ids.contains(&omitted), "native ({loc}) must omit `{omitted}`");
        }
        assert!(mac_ids.contains(&"window.close"));
    }
    Ok(())
}

// === 3. Visual Design System & Token Tests (R15.9) ===

fn seed_xy_design_app() -> Result<UiApp, String> {
    Ok(seed_xy_data_and_graph_app("ds-xy", "gs-1")?.0)
}

#[test]
fn tokens_meet_wcag_aa_and_r15_gui_37_hover_contrast_across_all_modes() {
    for mode in UiThemeMode::ALL {
        let (spec, t) = (UiThemeSpec::for_mode(mode), Tokens::for_mode(mode));
        assert!(spec.meets_wcag_aa() && spec.meets_wcag_aa_borders() && t.meets_wcag_aa());
        for (lbl, fg, bg, min) in [
            ("hover_bg/panel_bg", t.hover_bg, t.panel_bg, 1.30),
            ("hover_bg/button_bg", t.hover_bg, t.button_bg, 1.25),
            ("hover_border/hover_bg", t.hover_border, t.hover_bg, 3.0),
            ("on_accent/accent_strong", t.on_accent, t.accent_strong, 4.5),
            ("on_accent/accent_hover", t.on_accent, t.accent_hover, 4.5),
            ("text_muted/panel_bg", t.text_muted, t.panel_bg, 4.5),
            ("text_muted/surface_bg", t.text_muted, t.surface_bg, 4.5),
        ] {
            let r = wcag(fg, bg);
            assert!(r >= min, "{mode:?} {lbl} {r:.2} < {min}");
        }
    }
}

#[test]
fn layout_metrics_canonical_scale_motion_cap_and_style_tokens() {
    let m = LayoutMetrics::CANONICAL;
    assert_eq!((m.space_xxs, m.space_xs, m.space_sm, m.space_md, m.space_lg, m.space_xl, m.space_xxl), (2.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0));
    let fs = (m.font_ui_small_pt, m.font_grid_numeral_pt, m.font_ui_body_pt, m.font_ui_section_pt, m.font_ui_title_pt, m.font_ui_display_pt);
    assert_eq!(fs, (11.5, 13.0, 13.0, 13.0, 15.0, 18.0));
    assert_eq!((m.radius_sm, m.radius_md, m.radius_lg), (3, 6, 8));
    assert!((m.max_motion_sec - 0.15).abs() < 1e-6);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let mut style = egui::Style { animation_time: 0.25, ..Default::default() };
    tokens.configure_style(&mut style);
    assert!(style.animation_time <= 0.15 + 1e-6);
    for (ts, sz) in [
        (egui::TextStyle::Small, 11.5),
        (egui::TextStyle::Body, 13.0),
        (egui::TextStyle::Button, 13.0),
        (egui::TextStyle::Monospace, 13.0),
        (egui::TextStyle::Heading, 15.0),
    ] {
        assert_eq!(style.text_styles[&ts].size, sz);
    }
    let vis = (style.visuals.window_corner_radius, style.visuals.widgets.inactive.corner_radius, style.visuals.widgets.hovered.bg_stroke);
    // Light/Dark: inactive/hovered/active buttons stay transparent without borders (V3.6); inputs opt in via input_border_scope; HighContrast keeps the hover boundary (V2.10).
    assert_eq!(vis, (egui::CornerRadius::same(8), egui::CornerRadius::same(6), egui::Stroke::NONE));
    let hc = Tokens::for_mode(UiThemeMode::HighContrast);
    let mut hc_style = egui::Style::default();
    hc.configure_style(&mut hc_style);
    assert_eq!(hc_style.visuals.widgets.hovered.bg_stroke, egui::Stroke::new(1.0, hc.hover_border));
    let mut reduced = egui::Style { animation_time: 0.0, ..Default::default() };
    tokens.configure_style(&mut reduced);
    assert_eq!(reduced.animation_time, 0.0);
    let ctx = egui::Context::default();
    fonts::install_font_definitions(&ctx, fonts::build_egui_font_definitions().definitions);
    assert_eq!(fonts::section_heading_font_id(&ctx, &tokens).size, if fonts::has_bold_font(&ctx) { 13.0 } else { 14.0 });
}

#[test]
fn broken_link_provenance_exposes_non_color_text_and_tooltip() -> TestRes {
    let target_id = SheetId::from("ds-xy");
    let z = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0));
    let mk_region = |id: &str, src_id: &str, kind: InternalLinkKind, summary: &str| LinkedDataRegion {
        id: id.to_owned(),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet { sheet_id: SheetId::from(src_id), kind, tab_id: None, range: z },
            filter: Default::default(),
            placement: Default::default(),
        },
        target_range: z,
        owned_cells: None,
        provenance_summary: summary.to_owned(),
    };
    for (check_tooltip, add_failed_rs, region) in [
        (true, false, mk_region("link-missing-ds", "ds-deleted", InternalLinkKind::DataSheet, "Deleted Table › A1:A2")),
        (false, true, mk_region("link-failed-rs", "res-failed", InternalLinkKind::AnalyzableResultSheet, "Failed Descriptive › A1")),
    ] {
        let mut app = seed_xy_design_app()?;
        let mut doc = app.document().clone();
        if add_failed_rs {
            let mut spec = err_s(AnalysisSpec::new("res-failed", "ds-xy", AnalysisKind::DescriptiveStats(Default::default())))?;
            spec.custom_title = Some("Failed Descriptive".into());
            let mut rs = err_s(ResultSheet::new(spec))?;
            rs.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: "insufficient numeric observations".into() };
            err_s(doc.add_result_sheet(rs))?;
        }
        err_s(doc.data_sheet_mut(&target_id).ok_or("missing ds-xy")?.add_linked_region(region))?;
        set_doc_and_sync(&mut app, doc);
        let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
        let indicator = settled_widget(&driver, "status.link_indicator")?.clone();
        assert!(indicator.label.contains("Broken"));
        if check_tooltip {
            driver.hover_widget_id("status.link_indicator")?;
            let tooltips = driver.visible_tooltip_texts();
            let ak_node = driver.accesskit_tree().and_then(|u| u.nodes.iter().find(|(id, _)| *id == indicator.accesskit_id)).map(|(_, n)| n);
            let has_kw = |s: &str| {
                let l = s.to_ascii_lowercase();
                l.contains("broken") || l.contains("missing")
            };
            let exposed = tooltips.iter().any(|t| has_kw(t))
                || ak_node.and_then(|n| n.description()).is_some_and(has_kw)
                || ak_node.and_then(accesskit_accessible_name).is_some_and(|s| s.contains("Broken"));
            assert!(exposed, "expected non-color broken-link text/tooltip, tooltips={tooltips:?}");
        }
    }
    Ok(())
}

#[test]
fn modal_footers_follow_cancel_secondary_primary_order_and_render_cleanly() -> TestRes {
    let mut app_mv = UiApp::new();
    exec(
        &mut app_mv,
        "sheet.createData",
        json!({ "sheet_id": "ds-mv", "title": "Multi Variables", "kind": "multiple_variables", "cols": 3, "rows": 4, "auto_graph": false }),
    )?;
    select_sheet(&mut app_mv, "ds-mv")?;
    let mv_ds = app_mv.document().data_sheet(&SheetId::from("ds-mv")).ok_or("missing ds-mv")?.clone();
    app_mv.grid.variables_dialog.open_for_column(&mv_ds, 0);
    app_mv.sync_views();
    type ModalFooterCase = (&'static str, Option<fn(&mut UiApp)>, &'static [&'static str]);
    let cases: [ModalFooterCase; 9] = [
        (
            "UnsavedChanges",
            Some(|a| a.egui_views.app_modals.unsaved_changes_open = true),
            &["dialog.button.dont_save", "dialog.button.cancel", "dialog.button.save"],
        ),
        (
            "About",
            Some(|a| {
                a.canvas_dialogs.active_dialog = ActiveDialog::About;
                a.sync_views();
            }),
            &["dialog.about.cite", "dialog.about.github_link", "dialog.about.help_email", "dialog.about.close"],
        ),
        ("Cite", Some(|a| a.canvas_dialogs.active_dialog = ActiveDialog::Cite), &["dialog.cite.copy_reference", "dialog.cite.close"]),
        (
            "CloneOptions",
            Some(|a| {
                a.nav.welcome.open = true;
                a.sync_views();
                (a.egui_views.welcome_hub.left_mode, a.egui_views.welcome_hub.clone_options_open) = (WelcomeLeftMode::ClonePipeline, true);
            }),
            &["welcome.clone_modal.close", "welcome.clone_modal.apply"],
        ),
        ("ManageVariables", None, &["dialog.manage_variables"]),
        (
            "Preferences",
            Some(|a| {
                let shortcuts = a.shortcuts.clone();
                a.egui_views.app_modals.open_preferences(&shortcuts, None);
            }),
            &["modal.cancel", "modal.ok"],
        ),
        (
            "ExportFigure",
            Some(|a| a.canvas_dialogs.active_dialog = ActiveDialog::ExportFigure { sheet_id: SheetId::from("gs-xy") }),
            &["modal.cancel", "modal.ok"],
        ),
        (
            "ImportProjectMode",
            Some(|a| {
                a.canvas_dialogs.active_dialog =
                    ActiveDialog::ImportProjectMode { command_id: "table.importPrism".into(), path: "assay.prism".into(), has_unsaved_changes: false }
            }),
            &["import_project_mode.replace", "modal.cancel", "import_project_mode.merge"],
        ),
        (
            "ExportExistingFiles",
            Some(|a| {
                a.canvas_dialogs.active_dialog =
                    ActiveDialog::ExportAllTablesExistingFiles { dir: "/exports".into(), existing_files: vec!["data.csv".into()] }
            }),
            &["export_existing_files.replace", "modal.cancel", "export_existing_files.keep_both"],
        ),
    ];
    let mut mv_slot = Some(app_mv);
    for (name, setup, ordered) in cases {
        let app = if let Some(f) = setup {
            let mut a = seed_xy_design_app()?;
            f(&mut a);
            a
        } else {
            mv_slot.take().ok_or("mv app")?
        };
        let driver = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
        let rects: Vec<egui::Rect> = ordered.iter().map(|w| widget_rect(&driver, w)).collect::<Result<_, _>>()?;
        if name == "About" {
            // Lightweight I5.5 panel: stacked cards (Cite + Email on left, GitHub + Close X on right), no OK button.
            assert!(rects[0].left() < rects[1].left() && rects[2].left() < rects[3].left(), "{name} layout: {rects:?}");
            assert!(!has_widget(&driver, "dialog.button.ok"));
        } else {
            let lefts: Vec<f32> = rects.iter().map(|r| r.left()).collect();
            for pair in lefts.windows(2) {
                assert!(pair[0] < pair[1], "{name} footer order: {lefts:?}");
            }
            if name == "UnsavedChanges" {
                assert!(rects[1].left() - rects[0].right() > rects[2].left() - rects[1].right() + 12.0);
            }
        }
        assert!(driver.verify_pixel_to_hit_box_parity().is_clean(), "{name} parity failed");
    }
    Ok(())
}

#[test]
fn visual_review_renders_all_viewports_and_themes() -> TestRes {
    let out_dir: Option<PathBuf> = std::env::var_os("CURVEBOOK_VISUAL_REVIEW_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = &out_dir {
        err_s(std::fs::create_dir_all(dir))?;
    }
    let cases = [
        ("light_1280x800.png", UiThemeMode::Light, 1280u32, 800u32, None),
        ("dark_1280x800.png", UiThemeMode::Dark, 1280, 800, None),
        ("hc_1280x800.png", UiThemeMode::HighContrast, 1280, 800, None),
        ("light_1440x600.png", UiThemeMode::Light, 1440, 600, None),
        ("dark_640x420.png", UiThemeMode::Dark, 640, 420, None),
        ("modal_light_1280x800.png", UiThemeMode::Light, 1280, 800, Some(ActiveDialog::AnalyzeSheet { source_sheet_id: SheetId::from("ds-xy") })),
        ("modal_dark_1280x800.png", UiThemeMode::Dark, 1280, 800, Some(ActiveDialog::Checkpoints)),
    ];
    let mut rendered = Vec::new();
    for (filename, mode, width_px, height_px, dialog) in cases {
        let mut app = seed_xy_design_app()?;
        app.theme = UiThemeSpec::for_mode(mode);
        let has_dialog = dialog.is_some();
        if let Some(dlg) = dialog {
            app.canvas_dialogs.active_dialog = dlg;
        }
        app.sync_views();
        let spec = RenderTargetSpec { width_px, height_px, dpi: 96 };
        let (png_bytes, rw, rh) = err_s(app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow))?;
        assert!(png_bytes.starts_with(PNG_SIGNATURE) && (rw, rh) == (width_px, height_px));
        if has_dialog {
            let (dlg_bytes, dw, dh) = err_s(app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::Dialog))?;
            assert!(dlg_bytes.starts_with(PNG_SIGNATURE) && dw > 100 && dh > 100 && dw < width_px && dh < height_px);
        }
        if let Some(dir) = &out_dir {
            err_s(std::fs::write(dir.join(filename), &png_bytes))?;
        }
        rendered.push((filename, png_bytes));
    }
    let find = |n: &str| rendered.iter().find(|(k, _)| *k == n).map(|(_, b)| b.as_slice()).ok_or_else(|| format!("missing {n}"));
    assert_ne!(find("modal_light_1280x800.png")?, find("light_1280x800.png")?);
    assert_ne!(find("modal_dark_1280x800.png")?, find("dark_1280x800.png")?);
    Ok(())
}

#[test]
fn da_05_02_dark_hc_selected_accent_text_and_accent_border_contrast() {
    for mode in UiThemeMode::ALL {
        let t = Tokens::for_mode(mode);
        assert!(t.contrast_violations().is_empty() && wcag(t.selected_accent_text(), t.active_bg) >= 4.5 && wcag(t.accent, t.active_bg) >= 3.0);
        for bg in [t.surface_bg, t.panel_bg, t.button_bg, t.header_bg] {
            assert!(wcag(t.accent, bg) >= 4.5);
        }
    }
}

#[test]
fn r20_14_excluded_cell_role_num_and_text_link_tokens_across_themes() {
    for mode in UiThemeMode::ALL {
        let (spec, t) = (UiThemeSpec::for_mode(mode), Tokens::for_mode(mode));
        assert!(color32_to_rgba8(t.excluded_cell_text).to_oklch().c <= 0.02 && color32_to_rgba8(t.role_num).to_oklch().c <= 0.02);
        assert!(t.text_link == rgba8_to_color32(spec.accent) && t.text_link != t.text_primary);
        for bg in [t.surface_bg, t.panel_bg, t.active_bg] {
            assert!(wcag(t.excluded_cell_text, bg) >= 4.5);
        }
        assert!(wcag(t.role_num, t.surface_recessed) >= 4.5);
    }
    let hc = Tokens::for_mode(UiThemeMode::HighContrast);
    assert!(wcag(hc.excluded_cell_text, hc.surface_bg) >= 7.0 && wcag(hc.excluded_cell_text, hc.panel_bg) >= 7.0);
}

#[test]
fn r20_14_clickable_links_use_link_button_and_open_destinations() -> TestRes {
    let mut app = seed_xy_design_app()?;
    app.host_draws_menu_bar = true;
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
    driver.click_widget_id("toolbar.command_palette")?;
    assert!(has_widget(&driver, "palette.dialog"));
    let mut doc = seed_xy_design_app()?.document().clone();
    let mut info = err_s(InfoSheet::new_preseeded("info-1", "Assay Metadata"))?;
    err_s(info.set_constant("VehicleMass", ConstantValue::Number(12.5), Some("mg".into())))?;
    err_s(doc.add_info_sheet(info))?;
    let fit_id = SheetId::from("res-fit-hook");
    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    let hook = HookSource::InfoConstant { info_sheet_id: Some(SheetId::from("info-1")), constant_name: "VehicleMass".into() };
    nl.parameter_rules = vec![ParameterRule {
        name: "Bottom".into(),
        scope: ParameterScope::HookedConstant(hook),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    }];
    let mut fit_spec = err_s(AnalysisSpec::new("4PL Fit", SheetId::from("ds-xy"), AnalysisKind::NonlinearRegression(Box::new(nl))))?;
    fit_spec.id = fit_id.clone();
    err_s(doc.add_result_sheet(err_s(ResultSheet::new(fit_spec))?))?;
    let mut fit_app = UiApp::from_session(Session::from_document(doc));
    let snap = fit_app.document().clone();
    assert!(fit_app.canvas_dialogs.open_edit_parameters(&snap, &fit_id));
    fit_app.sync_views();
    let mut fit_drv = ShellFixture::merge_driver_at(fit_app, 1280.0, 800.0);
    fit_drv.click_widget_id("fit.tab.constraints")?;
    let linked_hook = settled_widget(&fit_drv, "fit.con.linked_hook.Bottom")?;
    assert!(linked_hook.role == "link" && linked_hook.unclipped_rect.height() >= 24.0);
    fit_drv.click_widget_id("fit.con.linked_hook.Bottom")?;
    assert!(fit_drv.frame_meta().entries.iter().any(|e| e.widget_id.starts_with("fit.con.hook_opt.Bottom.")));
    Ok(())
}

#[test]
fn r20_21_cell_exclusion_tooltip_uses_show_tooltip_card_delay_and_dismissal() -> TestRes {
    let mut doc = seed_xy_design_app()?.document().clone();
    let ds = doc.data_sheet_mut(&SheetId::from("ds-xy")).ok_or("missing ds-xy")?;
    err_s(ds.set_excluded_with_reason(CellCoord::new(1, 0, 0), "rout_outlier", "Contaminated well", "2026-11-27T00:00:00Z"))?;
    ds.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: "B03".into() });
    err_s(doc.select_in_navigator(&SheetId::from("ds-xy")))?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
    let cell_center = widget_center(&driver, "grid.cell.1.0.0")?;
    let has_tip = |d: &EguiHumanPathDriver<'_, ShellTestState>| d.visible_tooltip_texts().iter().any(|t| t.contains("Contaminated well"));
    driver.dispatch_events(vec![egui::Event::PointerMoved(cell_center)]);
    assert!(!has_tip(&driver));
    driver.hover_widget_id("grid.cell.1.0.0")?;
    let tips = driver.visible_tooltip_texts();
    assert!(
        tips.iter().any(|t| t.contains("rout_outlier") && t.contains("Contaminated well")) && tips.iter().any(|t| t.contains("Source well: B03"))
    );
    driver.wheel_at(cell_center, Vec2::new(0.0, -24.0))?;
    assert!(!has_tip(&driver));
    driver.hover_widget_id("grid.cell.1.0.0")?;
    assert!(has_tip(&driver));
    let press = egui::Event::PointerButton { pos: cell_center, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
    driver.dispatch_events(vec![press]);
    assert!(!has_tip(&driver));
    Ok(())
}

// === 4. Post-Cutover GUI Audit Addendum (R15.7) ===

fn verify_shell_push_literals(needle: &str, is_known: impl Fn(&str) -> bool) -> TestRes {
    fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) -> TestRes {
        for entry in err_s(std::fs::read_dir(dir))? {
            let p = err_s(entry)?.path();
            if p.is_dir() {
                collect_rs(&p, out)?;
            } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    collect_rs(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/egui_shell"), &mut files)?;
    files.sort();
    let (mut total, mut unknown) = (0usize, Vec::new());
    for file in files {
        let content = err_s(std::fs::read_to_string(&file))?;
        let clean: String = content
            .lines()
            .map(|l| match l.split_once("//") {
                Some((h, _)) if !h.contains('"') => h,
                _ => l,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut tail = clean.as_str();
        while let Some((_, after)) = tail.split_once(needle) {
            if let Some(rest) = after.trim_start().strip_prefix('"')
                && let Some((lit, _)) = rest.split_once('"')
            {
                total += 1;
                if !is_known(lit) {
                    unknown.push(format!("{}: `{lit}`", file.display()));
                }
            }
            tail = after;
        }
    }
    assert!(total >= 20 && unknown.is_empty(), "total={total}, unknown={unknown:?}");
    Ok(())
}

#[test]
fn static_guard_all_egui_shell_push_engine_literals_exist_in_registry() -> TestRes {
    let reg = engine_cmd::registry();
    verify_shell_push_literals("push_engine(", |cmd| reg.get(cmd).is_some())
}

#[test]
fn static_guard_all_egui_shell_push_ui_literals_exist_in_catalog() -> TestRes {
    verify_shell_push_literals("push_ui(", |cmd| UI_COMMANDS.iter().any(|u| u.id == cmd) || DESKTOP_HOST_ROUTED_COMMANDS.contains(&cmd))
}

#[test]
fn r15_gui_29_grid_row_context_menu_routes_registered_graph_commands() -> TestRes {
    let mut driver = ShellFixture::merge_driver_at(seed_xy_row_titled_app()?, 1280.0, 800.0);
    let row_pos = widget_center(&driver, "grid.row_num.1")?;
    rclick(&mut driver, row_pos)?;
    assert!(has_widget(&driver, "grid.ctx.show_row_titles") && !wid_enabled(&driver, "grid.ctx.reset_style")?);
    driver.click_widget_id("grid.ctx.show_row_titles")?;
    assert_eq!(driver.state().last_intent_error, None);
    let gs = driver.state().app.document().graph_sheet(&"gs-1".into()).ok_or("missing gs-1")?;
    assert!(gs.spec.annotations.iter().any(|a| matches!(a, GraphAnnotation::TextBox { markdown, .. } if markdown == "Low Dose")));
    rclick(&mut driver, row_pos)?;
    driver.click_widget_id("grid.ctx.style_points")?;
    assert!(
        driver.state().last_intent_error.is_none()
            && matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::FormatSelectedPoints { .. })
    );
    driver.click_widget_id("modal.cancel")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let p = json!({ "sheet_id": "gs-1", "points": [{ "series_index": 0, "point_index": 1 }], "size_pt": 11.0 });
    exec(&mut driver.state_mut().app, "graph.formatSelectedPoints", p)?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    rclick_wid(&mut driver, "grid.row_num.1")?;
    driver.click_widget_id("grid.ctx.reset_style")?;
    let gs = driver.state().app.document().graph_sheet(&"gs-1".into()).ok_or("missing gs-1")?;
    assert!(driver.state().last_intent_error.is_none() && gs.spec.point_overrides.is_empty());
    Ok(())
}

#[test]
fn r15_gui_30_inline_menus_synthesize_parameters_and_open_dialogs() -> TestRes {
    let mut driver = ShellFixture::merge_driver_at(seed_xy_row_titled_app()?, 1440.0, 800.0);
    for (menu, item, check) in [
        ("menu.analyze", "menu.ui.analyze.open", (|d: &ActiveDialog| matches!(d, ActiveDialog::AnalyzeSheet { .. })) as fn(&ActiveDialog) -> bool),
        ("menu.change", "menu.ui.changeGraphType.open", |d| matches!(d, ActiveDialog::ChangeGraphType { .. })),
        ("menu.change", "menu.ui.table.convertArchetype.open", |d| matches!(d, ActiveDialog::ConvertArchetype { .. })),
    ] {
        click_seq(&mut driver, &[menu, item])?;
        assert!(driver.state().last_intent_error.is_none() && check(&driver.state().app.canvas_dialogs.active_dialog));
        driver.click_widget_id("modal.cancel")?;
        assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    }
    driver.state_mut().app.nav.inspector_open = false;
    driver.run_settled();
    click_seq(&mut driver, &["menu.change", "menu.ui.inspector.open"])?;
    assert!(
        driver.state().last_intent_error.is_none() && driver.state().app.nav.inspector_open && !driver.state().app.egui_views.trailing_collapsed_rail
    );
    driver.click_widget_id("nav.sheet.ds-xy")?;
    let before = driver.state().app.document().data_sheets.len();
    click_seq(&mut driver, &["menu.insert", "menu.sheet.duplicate"])?;
    assert!(driver.state().last_intent_error.is_none() && driver.state().app.document().data_sheets.len() == before + 1);
    Ok(())
}

#[test]
fn r15_gui_31_checkpoints_modal_creates_restores_and_deletes_checkpoints() -> TestRes {
    let mut driver = ShellFixture::merge_driver_at(seed_xy_row_titled_app()?, 1440.0, 800.0);
    driver.click_widget_id("toolbar.command_palette")?;
    driver.type_text("checkpoint")?;
    driver.click_widget_id("palette.item.0")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::Checkpoints);
    set_textbox(&mut driver, "checkpoints.name", "Baseline XY")?;
    set_textbox(&mut driver, "checkpoints.note", "Before editing cell 0")?;
    driver.click_widget_id("checkpoints.create")?;
    assert_eq!(driver.state().last_intent_error, None);
    let cps = &driver.state().app.document().checkpoints;
    assert_eq!((cps.len(), cps[0].name.as_str(), cps[0].note.as_str()), (1, "Baseline XY", "Before editing cell 0"));
    driver.click_widget_id("modal.cancel")?;
    exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": "ds-xy", "row": 0, "col": 0, "value": 999.0 }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    driver.click_widget_id("menu.file")?;
    driver.hover_widget_id("menu.file.checkpoints")?;
    driver.click_widget_id("menu.project.listCheckpoints")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::Checkpoints);
    click_seq(&mut driver, &["checkpoints.restore.0", "checkpoints.restore.confirm.0"])?;
    assert_eq!(driver.state().last_intent_error, None);
    let cell = driver.state().app.document().data_sheet(&"ds-xy".into()).and_then(|ds| ds.cell(CellCoord::new(0, 0, 0))).map(|c| &c.value);
    assert_eq!(cell, Some(&CellValue::Number(10.0)));
    driver.click_widget_id("checkpoints.delete.0")?;
    assert!(driver.state().last_intent_error.is_none() && driver.state().app.document().checkpoints.is_empty());
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn r15_gui_32_column_cell_right_click_cut_and_canvas_copy_image() -> TestRes {
    let mut app = UiApp::new();
    let cmds = [
        ("sheet.createData", json!({ "sheet_id": "ds-col", "title": "Column Data", "kind": "column", "cols": 2, "rows": 3 })),
        ("table.setCells", json!({ "sheet_id": "ds-col", "rows": [[42.0, 55.0], [10.0, 20.0]] })),
        ("graph.create", json!({ "sheet_id": "gs-col", "data_sheet_id": "ds-col", "title": "Col Graph" })),
        ("layout.create", json!({ "sheet_id": "ls-col", "title": "Layout 1" })),
        ("sheet.select", json!({ "sheet_id": "ds-col" })),
    ];
    exec_all(&mut app, &cmds)?;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
    rclick_wid(&mut driver, "grid.cell.0.0.0")?;
    driver.click_widget_id("grid.ctx.cut")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert!(driver.state().app.document().data_sheet(&"ds-col".into()).and_then(|d| d.cell(CellCoord::new(0, 0, 0))).is_some_and(Cell::is_empty));
    assert_eq!(driver.state().app.interaction.last_clipboard_text.as_deref(), Some("42"));
    for (chip, sheet, ctx_wid) in
        [(None, "nav.sheet.gs-col", "canvas.graph_ctx.copy_image"), (Some("nav.chip.layouts"), "nav.sheet.ls-col", "canvas.layout_ctx.copy_image")]
    {
        if let Some(c) = chip {
            nav_open(&mut driver, c, sheet)?;
        } else {
            driver.click_widget_id(sheet)?;
        }
        rclick_wid(&mut driver, "canvas.viewport")?;
        driver.click_widget_id(ctx_wid)?;
        assert!(driver.state().last_intent_error.is_none() && driver.state().app.interaction.last_clipboard_bundle.is_some());
    }
    Ok(())
}

#[test]
fn r15_gui_33_about_modal_closes_via_button_and_escape_without_internal_clutter() -> TestRes {
    let mut app = seed_xy_row_titled_app()?;
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::default()));
    let mut driver = ShellFixture::merge_driver_at(app, 1440.0, 800.0);
    assert!(!has_widget(&driver, "toolbar.help.about"));
    click_seq(&mut driver, &["menu.help", "menu.app.about"])?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::About);
    let mut scan_app = driver.state().app.clone();
    let scanner = EguiSurfaceScanner::new();
    let _ = scanner.scan(&mut scan_app, ViewportMetrics::new(1440.0, 800.0, 1.0));
    let cap = scanner.scan(&mut scan_app, ViewportMetrics::new(1440.0, 800.0, 1.0));
    let joined: String = cap.text_runs.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" | ");
    assert!(!joined.contains("Active Beta locales") && !joined.contains("Registered keyboard shortcuts") && joined.contains("MIT OR Apache-2.0"));
    assert!(!has_widget(&driver, "dialog.button.ok"));
    assert!(
        has_widget(&driver, "dialog.about.cite") && has_widget(&driver, "dialog.about.github_link") && has_widget(&driver, "dialog.about.help_email")
    );
    driver.click_widget_id("dialog.about.close")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    click_seq(&mut driver, &["menu.help", "menu.app.about"])?;
    let dlg_rect = widget_rect(&driver, "dialog.about")?;
    driver.click_at(egui::pos2((dlg_rect.left() - 12.0).max(4.0), dlg_rect.center().y))?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    click_seq(&mut driver, &["menu.help", "menu.app.about"])?;
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn r15_gui_36_dock_splitters_resize_clamp_double_click_reset_and_hide_when_collapsed() -> TestRes {
    let mut driver = ShellFixture::merge_driver_at(seed_xy_row_titled_app()?, 1440.0, 800.0);
    let m = LayoutMetrics::CANONICAL;
    let c = widget_center(&driver, "nav.dock_splitter")?;
    driver.drag(c, Pos2::new(c.x + 60.0, c.y))?;
    assert!((driver.state().views.leading_width_pt.ok_or("leading_width")? - 300.0).abs() <= 4.0 && !driver.state().views.trailing_collapsed_rail);
    let c = widget_center(&driver, "nav.dock_splitter")?;
    driver.drag(c, Pos2::new(c.x + 500.0, c.y))?;
    assert!((driver.state().views.leading_width_pt.ok_or("clamped")? - m.navigator_max_w).abs() <= 0.5);
    let nav_pos = widget_center(&driver, "nav.dock_splitter")?;
    dclick_at(&mut driver, nav_pos)?;
    assert!((driver.state().views.leading_width_pt.ok_or("reset lead")? - m.navigator_default_w).abs() <= 0.5);
    let c = widget_center(&driver, "inspector.dock_splitter")?;
    driver.drag(c, Pos2::new(c.x - 60.0, c.y))?;
    assert!((driver.state().views.trailing_width_pt.ok_or("trail")? - 340.0).abs() <= 4.0);
    let insp_pos = widget_center(&driver, "inspector.dock_splitter")?;
    dclick_at(&mut driver, insp_pos)?;
    assert!((driver.state().views.trailing_width_pt.ok_or("reset trail")? - m.inspector_default_w).abs() <= 0.5);
    let st = driver.state_mut();
    (st.app.egui_views.leading_collapsed_rail, st.app.egui_views.trailing_collapsed_rail) = (true, true);
    st.views = st.app.egui_views.clone();
    driver.run_settled();
    assert_absent(&driver, &["nav.dock_splitter", "inspector.dock_splitter"], "collapsed");
    Ok(())
}

#[test]
fn r15_gui_38_navigator_right_click_targets_clicked_sheet_and_confirms_cascade_delete() -> TestRes {
    let mut app = seed_xy_row_titled_app()?;
    let desc = json!({ "source_sheet_id": "ds-xy", "sheet_id": "res-desc", "title": "Dose Descriptive", "kind": { "DescriptiveStats": { "aggregation": "PerSubcolumn", "custom_upper_percentile": null, "run_normality_battery": false, "hypothetical_value": null } } });
    exec_all(&mut app, &[("analysis.run", desc), ("sheet.select", json!({ "sheet_id": "gs-1" }))])?;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1440.0, 800.0);
    rclick_wid(&mut driver, "nav.sheet.res-desc")?;
    assert_eq!(active_id(&driver.state().app), Some("gs-1"));
    let res_ctx =
        ["nav.ctx.rename", "nav.ctx.duplicate", "nav.ctx.freeze", "nav.ctx.edit_params", "nav.ctx.rerun", "nav.ctx.retarget", "nav.ctx.delete"];
    assert_present(&driver, &res_ctx, "res ctx");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!has_widget(&driver, "nav.ctx.delete"));
    let ds_pos = widget_center(&driver, "nav.sheet.ds-xy")?;
    rclick(&mut driver, ds_pos)?;
    assert_present(&driver, &["nav.ctx.analyze", "nav.ctx.new_graph", "nav.ctx.convert_archetype", "nav.ctx.duplicate_family"], "ds ctx");
    driver.click_widget_id("nav.ctx.freeze")?;
    assert!(driver.state().app.document().data_sheet(&"ds-xy".into()).is_some_and(|d| d.frozen) && active_id(&driver.state().app) == Some("gs-1"));
    rclick(&mut driver, ds_pos)?;
    assert!(!wid_enabled(&driver, "nav.ctx.rename")? && !wid_enabled(&driver, "nav.ctx.delete")?);
    driver.click_widget_id("nav.ctx.freeze")?;
    assert!(driver.state().app.document().data_sheet(&"ds-xy".into()).is_some_and(|d| !d.frozen));
    rclick(&mut driver, ds_pos)?;
    driver.click_widget_id("nav.ctx.delete")?;
    let confirm = driver.state().views.leading_dock.delete_confirm.clone().ok_or("expected delete_confirm")?;
    let dep_ids: Vec<&str> = confirm.dependents.iter().map(|(id, _)| id.as_str()).collect();
    assert!(dep_ids.contains(&"res-desc") && dep_ids.contains(&"gs-1"));
    driver.click_widget_id("nav.delete_confirm.cancel")?;
    assert!(driver.state().views.leading_dock.delete_confirm.is_none() && driver.state().app.document().data_sheet(&"ds-xy".into()).is_some());
    rclick(&mut driver, ds_pos)?;
    click_seq(&mut driver, &["nav.ctx.delete", "nav.delete_confirm.confirm"])?;
    assert_eq!(driver.state().last_intent_error, None);
    let doc = driver.state().app.document();
    assert!(doc.data_sheet(&"ds-xy".into()).is_none() && doc.result_sheet(&"res-desc".into()).is_none() && doc.graph_sheet(&"gs-1".into()).is_none());
    Ok(())
}

#[test]
fn r15_gui_39_command_search_uses_localized_label_and_platform_shortcut_formatting() -> TestRes {
    assert_eq!(
        (format_shortcut_for_os("Cmd+K", true), format_shortcut_for_os("Cmd+K", false), tr("en", "toolbar.palette")),
        ("⌘K".into(), "Ctrl+K".into(), "Commands")
    );
    for &locale in BETA_ACTIVE_LOCALES {
        let mut app = seed_xy_row_titled_app()?;
        app.locale = locale.into();
        app.sync_views();
        let driver = ShellFixture::merge_driver_at(app, 1440.0, 800.0);
        let pal_label = widget_label(&driver, "toolbar.command_palette")?;
        assert!(!pal_label.contains("Cmd+K") && pal_label == tr(locale, "toolbar.palette"));
    }
    let mut narrow_app = seed_xy_row_titled_app()?;
    let cap = EguiSurfaceScanner::new().scan(&mut narrow_app, ViewportMetrics::new(720.0, 600.0, 1.0));
    assert_eq!(cap.a11y_entries.iter().find(|n| n.widget_id == "toolbar.command_palette").ok_or("missing narrow palette")?.label, "Commands");
    assert!(!cap.text_runs.iter().any(|(_, t)| t.contains("Cmd+K")));
    Ok(())
}

#[test]
fn r15_gui_40_live_tex_equation_does_not_double_paint_egui_overlay_text() -> TestRes {
    let mut app = seed_xy_row_titled_app()?;
    let spec = err_s(AnalysisSpec::new(
        "res-nl",
        "ds-xy",
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_inhibitor_vs_response_3pl"))),
    ))?;
    let mut nl_rs = err_s(ResultSheet::new(spec))?;
    nl_rs.status = ResultStatus::UpToDate;
    nl_rs.scalars = [("Bottom", 5.0), ("Top", 95.0), ("LogIC50", -6.2)]
        .into_iter()
        .map(|(k, value)| ResultScalarEntry { key: k.into(), data_set_index: Some(0), value, units: None })
        .collect();
    let pt = CurveSamplePoint { x: 0.0, y: 95.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    nl_rs.fitted_curves = vec![FittedCurveOverlay {
        equation_id: "log_inhibitor_vs_response_3pl".into(),
        converged: true,
        ambiguous: false,
        data_set_index: 0,
        points: vec![pt],
    }];
    let mut doc = app.document().clone();
    doc.result_sheets.push(nl_rs);
    doc.graph_sheets[0].spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-nl"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(120.0, 28.0, 140.0, 48.0),
        font_size_pt: 11.0,
        bordered: true,
    });
    set_doc_and_sync(&mut app, doc);
    select_sheet(&mut app, "gs-1")?;
    app.egui_views.canvas_view.synchronous_raster = true;
    app.sync_views();
    let mut scan_app = app.clone();
    let driver = ShellFixture::merge_driver_at(app, 1440.0, 800.0);
    let eq_node = settled_widget(&driver, "canvas.tex_equation.0")?;
    assert!(eq_node.clipped_rect.width() >= 16.0 && eq_node.clipped_rect.height() >= 12.0 && !eq_node.label.trim().is_empty());
    let cap = EguiSurfaceScanner::new().scan(&mut scan_app, ViewportMetrics::new(1440.0, 800.0, 1.0));
    assert!(cap.text_runs.iter().all(|(owner, _)| owner != "canvas.tex_equation.0"));
    Ok(())
}

// === 5. Growable Dropdown (R16.19) ===

#[derive(Default)]
struct ComboProbeState {
    item_count: usize,
    selected: usize,
    enabled: bool,
    popup_clip_rect: Option<egui::Rect>,
    popup_min_rect: Option<egui::Rect>,
    item_clipped: Vec<bool>,
}

impl ComboProbeState {
    fn reset_frame(&mut self) {
        (self.popup_clip_rect, self.popup_min_rect) = (None, None);
        self.item_clipped.clear();
    }
    fn render_items(&mut self, ui: &mut egui::Ui, prefix: &str) {
        self.popup_clip_rect = Some(ui.clip_rect());
        for idx in 0..self.item_count {
            let resp = ui.add(egui::Button::new(format!("{prefix} {idx}")).selected(self.selected == idx));
            if resp.clicked() {
                self.selected = idx;
            }
            self.item_clipped.push(!ui.clip_rect().contains_rect(resp.rect));
        }
        self.popup_min_rect = Some(ui.min_rect());
    }
}

fn build_probe_harness(
    size: Vec2,
    init: ComboProbeState,
    ui_fn: impl FnMut(&mut egui::Ui, &mut ComboProbeState) + 'static,
) -> Harness<'static, ComboProbeState> {
    let mut harness = Harness::builder().with_size(size).allow_missing_glyphs().build_ui_state(ui_fn, init);
    harness.ctx.set_fonts(build_driver_font_definitions());
    harness.run();
    harness
}

fn make_column_sheet(id: &str, title: &str, seed_offset: f64) -> Result<DataSheet, String> {
    let mut table = err_s(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4))?;
    fill_col_values(&mut table.data_sets[0], "Control", &[10.1 + seed_offset, 10.4, 9.9, 10.2]);
    fill_col_values(&mut table.data_sets[1], "Low Dose", &[12.8 + seed_offset, 13.1, 12.6, 13.0]);
    fill_col_values(&mut table.data_sets[2], "High Dose", &[16.4 + seed_offset, 16.9, 16.2, 16.7]);
    err_s(DataSheet::new(id, title, TableArchetype::Column(table)))
}

fn find_accesskit_center_by_label<S>(driver: &EguiHumanPathDriver<'_, S>, target: &str) -> Result<Pos2, String> {
    let ak = driver.accesskit_tree().ok_or("missing AccessKit update")?;
    let mut matches = Vec::new();
    for (id, node) in &ak.nodes {
        if !node.is_hidden()
            && accesskit_accessible_name(node) == Some(target)
            && let Some(b) = node.bounds()
        {
            #[allow(clippy::cast_possible_truncation)]
            matches.push((*id, egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)).center()));
        }
    }
    if matches.is_empty() {
        return Err(format!("AccessKit node `{target}` not found"));
    }
    Ok(matches.iter().find(|(id, _)| driver.frame_meta().find_by_accesskit_id(*id).is_none()).unwrap_or(&matches[0]).1)
}

#[test]
#[allow(clippy::disallowed_types)] // Deliberate baseline reproduction of upstream egui::ComboBox #5225 on egui 0.37.0.
fn egui_combobox_5225_reproduces_on_pinned_egui_0_37() -> TestRes {
    let init = ComboProbeState { item_count: 2, enabled: true, ..Default::default() };
    let mut harness = build_probe_harness(egui::vec2(640.0, 480.0), init, |ui, st| {
        Tokens::default().apply_to_ctx(ui.ctx());
        st.reset_frame();
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ComboBox::from_label("Probe Combo")
                .selected_text(format!("Option {}", st.selected))
                .width(180.0)
                .show_ui(ui, |ui| st.render_items(ui, "Option"));
        });
    });
    harness.get_by_role(egui::accesskit::Role::ComboBox).click();
    harness.run();
    let clip_2 = harness.state().popup_clip_rect.ok_or("clip 2")?;
    assert!(harness.state().popup_min_rect.ok_or("min 2")?.height() < 70.0 && harness.query_by_label("Option 1").is_some());
    harness.state_mut().item_count = 8;
    for _ in 0..6 {
        harness.step();
    }
    harness.run();
    let (clip_8, min_8) = (harness.state().popup_clip_rect.ok_or("clip 8")?, harness.state().popup_min_rect.ok_or("min 8")?);
    assert!(
        min_8.height() > 180.0 && (clip_8.height() - clip_2.height()).abs() <= 1.0 && harness.state().item_clipped.get(7).copied().unwrap_or(false)
    );
    assert!(harness.query_all_by_role(egui::accesskit::Role::ScrollBar).count() >= 1);
    if let Some(opt7) = harness.query_by_label("Option 7") {
        opt7.click();
        harness.run();
    }
    assert_eq!(harness.state().selected, 0);
    Ok(())
}

#[test]
fn widgets_dropdown_grows_and_shrinks_dynamically_while_open() -> TestRes {
    let init = ComboProbeState { item_count: 2, enabled: true, ..Default::default() };
    let mut harness = build_probe_harness(egui::vec2(640.0, 480.0), init, |ui, st| {
        Tokens::default().apply_to_ctx(ui.ctx());
        st.reset_frame();
        egui::CentralPanel::default().show(ui, |ui| {
            dropdown("growable_probe", format!("Option {}", st.selected)).width(180.0).show_ui(ui, |ui| st.render_items(ui, "Option"));
        });
    });
    harness.get_by_role(egui::accesskit::Role::ComboBox).click();
    harness.run();
    assert!(harness.state().popup_min_rect.ok_or("min 2")?.height() < 70.0 && harness.state().item_clipped.iter().all(|c| !c));
    harness.state_mut().item_count = 8;
    harness.step();
    let (min_8, clip_8) = (harness.state().popup_min_rect.ok_or("min 8")?, harness.state().popup_clip_rect.ok_or("clip 8")?);
    assert!(min_8.height() > 180.0 && clip_8.height() >= min_8.height() && harness.state().item_clipped.iter().all(|c| !c));
    harness.run();
    harness.state_mut().item_count = 20;
    harness.run();
    assert!(harness.query_all_by_role(egui::accesskit::Role::ScrollBar).count() >= 1);
    let ak_bounds: Vec<AccessKitRoleBounds> = harness
        .root()
        .children_recursive()
        .filter_map(|n| {
            let ak = n.accesskit_node();
            (!ak.is_hidden() && ak.bounding_box().is_some()).then(|| AccessKitRoleBounds {
                id: ak.locate().0,
                role: ak.role(),
                label: ak.label().or_else(|| ak.value()).unwrap_or_else(|| "<unnamed>".into()),
                rect: n.rect(),
            })
        })
        .collect();
    assert!(check_role_bounds_scrollbar_non_overlap(&ak_bounds).is_empty());
    harness.state_mut().item_count = 2;
    harness.run();
    assert!(
        harness.state().popup_min_rect.ok_or("min shrunk")?.height() < 70.0
            && harness.query_all_by_role(egui::accesskit::Role::ScrollBar).count() == 0
    );
    harness.state_mut().item_count = 8;
    harness.run();
    harness.get_by_label("Option 7").click();
    harness.run();
    assert!(harness.state().selected == 7 && harness.state().popup_min_rect.is_none());
    Ok(())
}

#[test]
fn widgets_dropdown_bottom_anchor_growth_and_disabled_state() {
    let init = ComboProbeState { item_count: 2, enabled: false, ..Default::default() };
    let mut harness = build_probe_harness(egui::vec2(480.0, 420.0), init, |ui, st| {
        Tokens::default().apply_to_ctx(ui.ctx());
        st.reset_frame();
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(360.0);
            dropdown("bottom_edge_dropdown", format!("Item {}", st.selected))
                .width(150.0)
                .enabled(st.enabled)
                .show_ui(ui, |ui| st.render_items(ui, "Item"));
        });
    });
    harness.get_by_role(egui::accesskit::Role::ComboBox).click();
    harness.run();
    assert!(harness.state().popup_min_rect.is_none());
    harness.state_mut().enabled = true;
    harness.run();
    harness.get_by_role(egui::accesskit::Role::ComboBox).click();
    harness.run();
    assert!(harness.state().popup_min_rect.is_some());
    harness.state_mut().item_count = 8;
    harness.run();
    assert!(harness.state().item_clipped.iter().all(|c| !c));
    harness.get_by_label("Item 7").click();
    harness.run();
    assert_eq!(harness.state().selected, 7);
}

#[test]
fn human_path_edit_multiplicity_method_dropdown() -> TestRes {
    let mut app = UiApp::new();
    let doc = ProjectDocument {
        data_sheets: vec![make_column_sheet("col-1", "Dose Cohort", 0.0)?],
        active_sheet_id: Some(SheetId::new("col-1")),
        ..Default::default()
    };
    set_doc_and_sync(&mut app, doc);
    exec(&mut app, "analysis.run", json!({ "sheet_id": "res-anova", "source_sheet_id": "col-1", "kind": "one_way_anova", "multiplicity": "tukey" }))?;
    select_sheet(&mut app, "res-anova")?;
    app.sync_views();
    let mut driver = make_default_driver(app);
    driver.press_key("P", KeyModifiers { meta: true, alt: true, ..Default::default() })?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    let entry = settled_widget(&driver, "edit.multiplicity_method")?.clone();
    assert_eq!((entry.role.as_str(), entry.z_layer, entry.label.as_str()), ("combobox", ZLayer::ModalDialog, "Tukey HSD"));
    assert_clean_parity(&driver, "initial multiplicity")?;
    driver.click_widget_id("edit.multiplicity_method")?;
    assert_clean_parity(&driver, "open multiplicity")?;
    driver.click_at(find_accesskit_center_by_label(&driver, "Bonferroni")?)?;
    assert_eq!(widget_label(&driver, "edit.multiplicity_method")?, "Bonferroni");
    assert!(resolve_one_way_anova_banner(&driver.state().app).contains("Bonferroni"));
    click_seq(&mut driver, &["edit.tab.multiple_comparisons", "edit.post_hoc.holm_sidak"])?;
    assert!(resolve_one_way_anova_banner(&driver.state().app).contains("Holm\u{2013}\u{0160}\u{00ed}d\u{00e1}k"));
    click_seq(&mut driver, &["edit.tab.experimental_design", "edit.assume_gaussian", "edit.multiplicity_method"])?;
    driver.click_at(find_accesskit_center_by_label(&driver, "Tukey HSD")?)?;
    assert_ne!(widget_label(&driver, "edit.multiplicity_method")?, "Tukey");
    driver.click_widget_id("edit.multiplicity_method")?;
    driver.click_at(find_accesskit_center_by_label(&driver, "Dunn")?)?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let rs = driver.state().app.document().result_sheet(&SheetId::new("res-anova")).ok_or("missing ResultSheet")?;
    assert!(format!("{:?}", rs.analysis.kind).contains("KruskalWallis"));
    assert!(matches!(rs.analysis.kind, AnalysisKind::OneWayAnova(ref a) if a.multiplicity.method == MultiplicityMethod::DunnRankSum));
    Ok(())
}

#[test]
fn human_path_split_selectors_grow_while_open() -> TestRes {
    struct SplitStageState {
        app: UiApp,
        views: EguiShellViewState,
        intents: PendingUiIntents,
        report: CenterStageFrameReport,
    }
    let col1 = make_column_sheet("col-1", "Cohort 1", 0.0)?;
    let mut gs1 = err_s(GraphSheet::new_uninitialized_for_data("g-1", &col1))?;
    (gs1.title, gs1.initialized) = ("Dose Graph".into(), true);
    let doc =
        ProjectDocument { data_sheets: vec![col1], graph_sheets: vec![gs1], active_sheet_id: Some(SheetId::new("col-1")), ..Default::default() };
    let mut app = UiApp::from_session(Session::from_document(doc));
    (app.split.enabled, app.split.primary_sheet_id, app.split.secondary_sheet_id) = (true, Some(SheetId::new("col-1")), Some(SheetId::new("g-1")));
    app.sync_views();
    let views = app.egui_views.clone();
    let init = SplitStageState { app, views, intents: PendingUiIntents::new(), report: CenterStageFrameReport::default() };
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        init,
        ViewportMetrics::new(1280.0, 720.0, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, st| {
            let decision = HybridCoexistenceArbiter::evaluate(&st.app, false);
            let layout = st.views.last_shell_layout.unwrap_or_else(|| {
                LayoutMetrics::default().solve_shell_layout(ShellLayoutInput {
                    viewport_w_pt: ui.available_width(),
                    viewport_h_pt: ui.available_height(),
                    empty_workspace: false,
                    navigator_open: true,
                    inspector_open: true,
                    family_open: false,
                    leading_user_collapsed: false,
                    trailing_user_collapsed: false,
                    leading_width_override_pt: None,
                    trailing_width_override_pt: None,
                    host_draws_menu_bar: false,
                    is_rtl: curvebook_ui_egui::i18n::is_rtl_locale(&st.app.locale),
                })
            });
            let tokens = Tokens::for_mode(st.app.theme.mode);
            let enabled = matches!(st.app.canvas_dialogs.active_dialog, ActiveDialog::None) && st.views.progress_modal.is_none();
            let ctx_in = CenterStageContext { tokens: &tokens, decision: &decision, layout, focused_pane: st.app.nav.active_pane, enabled };
            st.report = render_center_stage(ui, &st.app, &mut st.views, ctx_in, meta, &mut st.intents);
        },
    );
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.set_post_frame_hook(|st, settled| {
        if settled {
            assert!(st.intents.commit_if_settled(&mut st.app, false).is_ok());
            st.app.egui_views = st.views.clone();
        } else {
            st.intents.clear();
        }
    });
    driver.run_settled();
    for (wid, label) in [("split.primary_selector", "Cohort 1"), ("split.secondary_selector", "Dose Graph")] {
        let e = settled_widget(&driver, wid)?;
        assert_eq!((e.role.as_str(), e.z_layer, e.label.as_str()), ("combobox", ZLayer::Workspace, label));
    }
    assert_clean_parity(&driver, "initial split selectors")?;
    driver.click_widget_id("split.primary_selector")?;
    assert!(find_accesskit_center_by_label(&driver, "[Graph] Dose Graph")?.y > find_accesskit_center_by_label(&driver, "[Data] Cohort 1")?.y);
    let mut next_doc = driver.state().app.document().clone();
    for idx in 2..=7 {
        next_doc.data_sheets.push(make_column_sheet(&format!("col-{idx}"), &format!("Cohort {idx}"), idx as f64)?);
    }
    set_doc_and_sync(&mut driver.state_mut().app, next_doc);
    driver.run_settled();
    assert_clean_parity(&driver, "grown split.primary_selector")?;
    driver.click_at(find_accesskit_center_by_label(&driver, "[Data] Cohort 7")?)?;
    assert!(split_ids(&driver.state().app).0 == Some("col-7") && widget_label(&driver, "split.primary_selector")? == "Cohort 7");
    let long_title = "Very Long Experimental Dose Cohort Title With Extra Replicate Metadata And Assay Notes";
    let mut next_doc = driver.state().app.document().clone();
    next_doc.data_sheets.push(make_column_sheet("col-long", long_title, 9.0)?);
    set_doc_and_sync(&mut driver.state_mut().app, next_doc);
    driver.run_settled();
    driver.click_widget_id("split.secondary_selector")?;
    assert_clean_parity(&driver, "open split.secondary_selector")?;
    driver.click_at(find_accesskit_center_by_label(&driver, &format!("[Data] {long_title}"))?)?;
    assert_eq!(split_ids(&driver.state().app).1, Some("col-long"));
    driver.set_viewport(ViewportMetrics::new(640.0, 640.0, 1.0));
    assert_clean_parity(&driver, "narrow 640x640 split selectors")?;
    driver.verify_ellipsis_tooltip_and_accesskit("split.secondary_selector", long_title)
}

// === 6. Kittest Idle Repaint Determinism (R17.3) ===

struct KitIdleState {
    app: UiApp,
    views: EguiShellViewState,
}

fn assert_kittest_idle_zero_repaints(label: &str, mut app: UiApp, wait_async: bool) {
    app.sync_views();
    let repaints = Arc::new(AtomicUsize::new(0));
    let repaints_cb = Arc::clone(&repaints);
    let mut harness = Harness::builder().with_size(egui::vec2(1280.0, 800.0)).allow_missing_glyphs().build_ui_state(
        |ui, st: &mut KitIdleState| {
            let tokens = Tokens::from_theme_spec(&st.app.theme, &st.app.locale);
            tokens.apply_to_ctx(ui.ctx());
            tokens.apply_to_ui(ui);
            let (mut meta, mut intents) = (FrameInspectMeta::new(), PendingUiIntents::new());
            meta.begin_pass(ui.ctx());
            let _ = render_egui_shell_frame(ui, &st.app, &mut st.views, &mut meta, &mut intents);
            let _ = intents.commit_if_settled(&mut st.app, ui.ctx().will_discard());
        },
        KitIdleState { app, views: EguiShellViewState::default() },
    );
    harness.ctx.set_fonts(build_driver_font_definitions());
    harness.ctx.set_request_repaint_callback(move |_| {
        repaints_cb.fetch_add(1, Ordering::Relaxed);
    });
    let wait_idle = |h: &mut Harness<'_, KitIdleState>| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            h.step();
            if !h.state().views.canvas_view.slot.rendering_in_flight
                && !h.state().views.center_stage.secondary_canvas_view.slot.rendering_in_flight
                && !canvas_async_worker_busy(&h.ctx)
            {
                return;
            }
            assert!(Instant::now() < deadline, "[{label}] async canvas raster worker failed to settle");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    harness.run_ok();
    if wait_async {
        wait_idle(&mut harness);
    }
    for _ in 0..8 {
        harness.input_mut().time = Some(harness.input().time.unwrap_or(1.0) + 0.05);
        harness.step();
    }
    if wait_async {
        wait_idle(&mut harness);
    }
    for pass in 0..8 {
        harness.input_mut().time = Some(harness.input().time.unwrap_or(1.0) + 0.15);
        let before = repaints.load(Ordering::Relaxed);
        harness.step();
        let after = repaints.load(Ordering::Relaxed);
        assert_eq!(after - before, 0, "[{label}] idle pass {pass} emitted {} repaints (causes={:?})", after - before, harness.ctx.repaint_causes());
    }
}

#[test]
fn egui_kittest_surfaces_and_idle_dialog_emit_zero_ongoing_repaints() -> TestRes {
    let mut s = Session::new();
    for (cmd_id, params) in [
        ("sheet.createData", json!({ "sheet_id": "xy-1", "kind": "xy", "cols": 2, "rows": 25, "auto_graph": false })),
        ("table.setXCells", json!({ "sheet_id": "xy-1", "values": [1.0, 2.0, 3.0, 4.0] })),
        ("table.setCells", json!({ "sheet_id": "xy-1", "rows": [[2.0, 3.0], [4.0, 5.0], [6.0, 7.0], [8.0, 9.0]] })),
        ("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "xy-1", "title": "Curve" })),
    ] {
        err_s(s.execute(cmd_id, params))?;
    }
    for (label, sid, wait_async) in [("kittest_data_grid", "xy-1", false), ("kittest_graph_canvas", "g-1", true)] {
        let mut doc = s.document().clone();
        err_s(doc.select_in_navigator(&SheetId::from(sid)))?;
        assert_kittest_idle_zero_repaints(label, UiApp::from_session(Session::from_document(doc)), wait_async);
    }
    let mut doc = s.document().clone();
    let item = LayoutItem::LiveGraph {
        id: "p1".into(),
        graph_sheet_id: SheetId::from("g-1"),
        bounds_pt: RectPt::new(20.0, 20.0, 240.0, 180.0),
        scale_percent: 100.0,
        badge_override: None,
    };
    let layout = err_s(LayoutSheet::new(SheetId::from("lay-1"), "Figure 1", LayoutSpec { items: vec![item], ..LayoutSpec::default() }))?;
    err_s(doc.add_layout_sheet(layout))?;
    err_s(doc.select_in_navigator(&SheetId::from("lay-1")))?;
    assert_kittest_idle_zero_repaints("kittest_layout_canvas", UiApp::from_session(Session::from_document(doc)), true);
    let mut doc = s.document().clone();
    err_s(doc.select_in_navigator(&SheetId::from("xy-1")))?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.canvas_dialogs.active_dialog = ActiveDialog::AnalyzeSheet { source_sheet_id: SheetId::from("xy-1") };
    assert_kittest_idle_zero_repaints("kittest_analyze_dialog", app, false);
    Ok(())
}

// === 7. Phase 1 Shared egui Intent Pipeline (R15.6) ===

fn seed_pipeline_app() -> Result<UiApp, String> {
    let mut app = ShellFixture::new("Phase 1 Pipeline")
        .with_xy("ds-1", "Dose Response", "X", &[1.0, 2.0, 4.0, 8.0], &[("Y1", &[10.0, 25.0, 50.0, 85.0]), ("Y2", &[12.0, 28.0, 52.0, 88.0])])
        .with_graph("gs-1", "Dose Curve", "ds-1", None, true)
        .with_active_sheet("ds-1")
        .into_app();
    // Marks session dirty for a3 dirty-check assertion.
    exec(&mut app, "table.setCells", json!({ "sheet_id": "ds-1", "rows": [[10.0, 12.0], [25.0, 28.0], [50.0, 52.0], [85.0, 88.0]] }))?;
    app.sync_views();
    Ok(app)
}

fn record_btn(ui: &egui::Ui, meta: &mut FrameInspectMeta, resp: &egui::Response, widget_id: &str, label: &str) {
    let entry = FrameInspectEntryInput {
        widget_id,
        role: "button",
        label,
        command_id: None,
        value: None,
        enabled: true,
        disabled_reason: None,
        z_layer: ZLayer::Workspace,
        ellipsized: false,
        full_label: None,
    };
    meta.record_response(ui, resp, entry);
}

#[test]
fn a1_partial_batch_error_still_syncs_views_updates_mutation_seq_and_surfaces_banner() -> TestRes {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "ds-a1", "title": "Batch Table", "kind": "column", "rows": 3, "cols": 2, "auto_graph": false }),
    )?;
    app.sync_views();
    let doc_seed = app.document().clone();
    app.egui_views.sync_history_with_document(&doc_seed);
    let seq_before = app.mutation_seq();
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        (app, PendingUiIntents::new(), Option::<String>::None),
        ViewportMetrics::new(640.0, 360.0, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, (_, carried, _)| {
            let mut pass = PendingUiIntents::new();
            egui::CentralPanel::default().show(ui, |ui| {
                let btn = ui.button("Apply Mixed Batch");
                record_btn(ui, meta, &btn, "test.mixed_batch", "Apply Mixed Batch");
                if btn.clicked() {
                    pass.push_engine("sheet.createData", json!({ "sheet_id": "ds-a1-new", "title": "Synced After Error", "kind": "column", "rows": 2, "cols": 2, "auto_graph": false }));
                    pass.push_engine("table.setCells", json!({ "sheet_id": "ds-a1", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 42.5 }] }));
                    pass.push_engine("sheet.delete", json!({ "sheet_id": "does-not-exist" }));
                    pass.push(UiIntent::SetUiScale(1.25));
                }
            });
            carried.merge_pass(pass);
        },
    );
    driver.set_post_frame_hook(|(app, carried, last_err), settled| {
        if settled
            && !carried.is_empty()
            && let Err(err) = carried.commit_if_settled(app, false)
        {
            *last_err = Some(err.to_string());
        }
    });
    driver.run_settled();
    driver.click_widget_id("test.mixed_batch")?;
    let (app, _, last_error) = driver.state();
    assert!(app.mutation_seq() > seq_before && (app.ui_scale() - 1.25).abs() < 1e-4);
    let cell = app.document().data_sheet(&SheetId::from("ds-a1")).and_then(|ds| ds.cell(CellCoord::new(0, 0, 0))).map(|c| &c.value);
    assert_eq!(cell, Some(&CellValue::Number(42.5)));
    assert!(app.nav.entries.iter().any(|e| e.sheet_id == SheetId::from("ds-a1-new")));
    assert!(
        app.egui_views.can_go_back()
            && last_error.is_some()
            && app.canvas_dialogs.status_banner.is_some()
            && inspect_ui_tree(app, None, false).status_banner.is_some()
    );
    Ok(())
}

#[test]
fn a2_discarded_pass_preserves_grid_tab_click_and_unit_spinner_transitions() -> TestRes {
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        (UiApp::new(), false, 0usize, PendingUiIntents::new()),
        ViewportMetrics::new(640.0, 360.0, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, (_, show_grid, discards, carried)| {
            let mut pass = PendingUiIntents::new();
            egui::CentralPanel::default().show(ui, |ui| {
                let btn = ui.button("Open Grid Tab");
                record_btn(ui, meta, &btn, "test.open_grid_tab", "Open Grid Tab");
                if btn.clicked() {
                    *show_grid = true;
                    pass.push_engine(
                        "sheet.createData",
                        json!({ "sheet_id": "ds-from-discard", "title": "Survived Discard", "kind": "column", "auto_graph": false }),
                    );
                }
                if *show_grid {
                    egui::Grid::new("first_time_discard_grid").show(ui, |ui| {
                        for (a, b) in [("Factor", "df"), ("Treatment", "2")] {
                            ui.label(a);
                            ui.label(b);
                            ui.end_row();
                        }
                    });
                }
            });
            *discards += usize::from(ui.ctx().will_discard());
            carried.merge_pass(pass);
        },
    );
    driver.set_post_frame_hook(|(app, _, _, carried), settled| {
        if settled {
            let _ = carried.commit_if_settled(app, false);
        }
    });
    driver.run_settled();
    driver.click_widget_id("test.open_grid_tab")?;
    assert!(driver.state().1 && driver.state().2 >= 1);
    assert_eq!((driver.state().0.document().data_sheets.len(), driver.state().0.session().undo_depth()), (1, 1));
    struct SpSt {
        sp: ScrubUnitFieldState,
        val: f64,
        force: bool,
        discards: usize,
        committed: Vec<f64>,
        badge: Option<Pos2>,
        chip: Option<Pos2>,
    }
    let init = SpSt {
        sp: ScrubUnitFieldState::new(ScrubUnitKind::Points),
        val: 72.0,
        force: false,
        discards: 0,
        committed: Vec::new(),
        badge: None,
        chip: None,
    };
    let mut sp = EguiHumanPathDriver::with_tokens_and_fonts(
        init,
        ViewportMetrics::new(420.0, 180.0, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, st| {
            if st.force {
                st.force = false;
                ui.ctx().request_discard("simulated pass-0 discard for unit_spinner");
            }
            st.discards += usize::from(ui.ctx().will_discard());
            let tokens = Tokens::get(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                ui.set_max_width(220.0);
                let cfg = ScrubUnitFieldConfig::new("test.spinner.width", "Width", 10.0, 500.0);
                let out = render_scrub_unit_field(ui, st.val, &mut st.sp, cfg, &tokens, meta);
                st.badge = Some(Pos2::new(out.response.rect.right() - 18.0, out.response.rect.center().y));
                st.chip = Some(Pos2::new(out.response.rect.right() - 56.0, out.response.rect.center().y));
                if let Some(v) = out.committed_value {
                    st.val = v;
                    st.committed.push(v);
                }
            });
        },
    );
    sp.run_settled();
    let (badge_pos, chip_pos) = (sp.state().badge.ok_or("missing badge")?, sp.state().chip.ok_or("missing chip")?);
    sp.state_mut().force = true;
    sp.click_at(badge_pos)?;
    assert!(sp.state().discards >= 1 && sp.state().sp.unit == ScrubUnitKind::Millimeters);
    sp.state_mut().sp.unit = ScrubUnitKind::Points;
    sp.state_mut().committed.clear();
    sp.run_settled();
    sp.state_mut().force = true;
    sp.drag(chip_pos, chip_pos + Vec2::new(24.0, 0.0))?;
    assert!(!sp.state().sp.dragging && !sp.state().committed.is_empty());
    sp.click_at(chip_pos)?;
    assert!(sp.state().sp.editing);
    sp.state_mut().force = true;
    sp.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!sp.state().sp.editing);
    Ok(())
}

#[test]
fn a3_host_routed_parity_welcome_open_path_and_export_emf_intent() -> TestRes {
    let reqs = [
        "project.open",
        "project.save",
        "project.saveAs",
        "edit.copy",
        "edit.paste",
        "export.svg",
        "export.pdf",
        "export.png",
        "graph.exportEmf",
        "layout.exportEmf",
        "window.new",
        "window.close",
        "app.quit",
        "file.quit",
    ];
    for req in reqs {
        assert!(is_desktop_host_routed_command(req) && DESKTOP_HOST_ROUTED_COMMANDS.contains(&req), "missing `{req}`");
    }
    let mut app = seed_pipeline_app()?;
    (app.egui_views.launcher_open, app.egui_views.welcome_hub.left_mode, app.egui_views.welcome_hub.open_file_path_draft) =
        (true, WelcomeLeftMode::OpenFile, "/tmp/sample-assay.curvebook".into());
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let state = ShellTestState::new(app).with_merge_passes().without_auto_commit();
    let mut driver = make_shell_driver_with_state(state, ViewportMetrics::new(1280.0, 800.0, 1.0), tokens);
    driver.click_widget_id("welcome.btn.open_file")?;
    let open_intent = driver.state().intents.intents().iter().find_map(|i| match i {
        UiIntent::EngineCommand { command_id, params } if command_id == "project.open" => Some(params.clone()),
        _ => None,
    });
    assert_eq!(open_intent, Some(json!({ "path": "/tmp/sample-assay.curvebook" })));
    let mut dirty_check = PendingUiIntents::new();
    dirty_check.push_engine("project.open", json!({ "path": "/tmp/sample-assay.curvebook" }));
    assert!(driver.state().app.session().is_dirty() && dirty_check.commit_if_settled(&mut driver.state_mut().app, false).is_err());
    let st = driver.state_mut();
    st.intents.clear();
    (st.views.launcher_open, st.app.egui_views.launcher_open) = (false, false);
    st.app.canvas_dialogs.active_dialog = ActiveDialog::ExportFigure { sheet_id: SheetId::from("gs-1") };
    st.app.canvas_dialogs.export_figure.format = curvebook_ui_egui::dialogs_canvas::ExportFigureFormat::Emf;
    driver.run_settled();
    driver.click_widget_id("modal.ok")?;
    let (emf_cmd, emf_params) = driver
        .state()
        .intents
        .intents()
        .iter()
        .find_map(|i| match i {
            UiIntent::EngineCommand { command_id, params } if command_id == "graph.exportEmf" => Some((command_id.clone(), params.clone())),
            _ => None,
        })
        .ok_or("missing graph.exportEmf")?;
    assert!(is_desktop_host_routed_command(&emf_cmd) && emf_params == json!({ "sheet_id": "gs-1" }));
    Ok(())
}

#[test]
fn a4_command_palette_routes_parameterized_commands_and_hides_unrunnable() -> TestRes {
    let app = seed_pipeline_app()?;
    for hidden_id in ["sheet.rename", "sheet.reorder", "table.setCell", "info.setConstant", "ui.event.dispatch"] {
        assert!(filter_palette_commands(&app, hidden_id, 24).iter().all(|r| r.id != hidden_id));
    }
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
    let cmd_mod = Modifiers { command: true, mac_cmd: true, ..Modifiers::NONE };
    driver.press_egui_key(Key::K, cmd_mod);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
    driver.state_mut().app.canvas_dialogs.command_palette.query = "graph.setSpec".into();
    driver.run_settled();
    driver.click_widget_id("palette.item.0")?;
    assert!(
        driver.state().last_intent_error.is_none() && driver.state().app.nav.inspector_open && !driver.state().app.egui_views.trailing_collapsed_rail
    );
    assert_eq!(driver.state().app.egui_views.trailing_studio.graph_tab, GraphStudioTab::Data);
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::None;
    driver.run_settled();
    let (sheets_before, undo_before) = (driver.state().app.document().total_sheet_count(), driver.state().app.session().undo_depth());
    driver.press_egui_key(Key::K, cmd_mod);
    driver.state_mut().app.canvas_dialogs.command_palette.query = "sheet.duplicate".into();
    driver.run_settled();
    driver.click_widget_id("palette.item.0")?;
    assert!(driver.state().last_intent_error.is_none());
    assert_eq!((driver.state().app.document().total_sheet_count(), driver.state().app.session().undo_depth()), (sheets_before + 1, undo_before + 1));
    Ok(())
}

#[test]
fn a5_async_canvas_raster_reuses_single_worker_and_converges_on_resize_drag() -> TestRes {
    let mut app = seed_pipeline_app()?;
    select_sheet(&mut app, "gs-1")?;
    app.sync_views();
    let init = (app, CanvasViewEguiState { synchronous_raster: false, ..CanvasViewEguiState::default() });
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        init,
        ViewportMetrics::new(600.0, 420.0, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, (app, canvas)| {
            let (tokens, mut intents) = (Tokens::get(ui.ctx()), PendingUiIntents::new());
            egui::CentralPanel::default().show(ui, |ui| {
                let ctx = CanvasViewContext {
                    tokens: &tokens,
                    enabled: true,
                    pane_focused: true,
                    is_secondary_split: false,
                    preserve_inline_text_session: false,
                };
                let _ = render_canvas_view(ui, app, canvas, ctx, meta, &mut intents);
            });
        },
    );
    for step in 0..25_u32 {
        driver.set_viewport(ViewportMetrics::new(600.0 + f64::from(step) * 20.0, 420.0 + f64::from(step) * 8.0, 1.0));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        driver.run_settled();
        if !driver.state().1.slot.rendering_in_flight && driver.state().1.slot.cached_texture.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let stats = canvas_async_worker_stats(driver.ctx()).ok_or("missing async worker")?;
    let slot = &driver.state().1.slot;
    assert!(
        stats.worker_spawn_count == 1
            && stats.submitted_count >= 10
            && !slot.rendering_in_flight
            && slot.cached_texture.is_some()
            && slot.last_width_px >= 500
    );
    Ok(())
}

// === 8. R10.23 Beta Desktop Gaps on EguiHumanPathDriver (R15.4) ===

fn col1_cell(driver: &EguiHumanPathDriver<'_, ShellTestState>, row: usize, col: usize) -> Option<f64> {
    driver.state().app.document().data_sheet(&SheetId::from("col-1")).and_then(|s| cell_number(s, row, col))
}

fn build_r10_23_column_and_nav_app() -> UiApp {
    let doc = ShellFixture::new("R10.23 Egui Workspace")
        .with_info("info-1", "Assay Conditions", &[("Temp_C", ConstantValue::Number(25.0), Some("C"))], "")
        .with_column(
            "col-1",
            "Drug Cohort",
            ColumnDesignHint::UnpairedReplicates,
            &[
                ("Control", &[10.0, 20.0, 30.0, 40.0, 50.0]),
                ("Drug A", &[15.0, 30.0, 45.0, 60.0, 75.0]),
                ("Drug B", &[20.0, 40.0, 60.0, 80.0, 100.0]),
            ],
        )
        .with_xy(
            "xy-1",
            "Dose Curve",
            "X",
            &[1.0, 2.0, 3.0, 4.0, 5.0],
            &[("Vehicle", &[14.0, 18.0, 22.0, 26.0, 30.0]), ("Treated", &[20.0, 26.0, 32.0, 38.0, 44.0])],
        )
        .with_graph_custom("graph-1", "Dose Response Curve", "xy-1", |gs| {
            (gs.initialized, gs.spec.kind, gs.spec.title) = (true, GraphKind::Xy, "Dose Response Curve".into());
        })
        .with_layout("layout-1", "Composite Figure 1", composite_layout_spec())
        .with_doc_mut(|d| {
            if let Some(ds) = d.data_sheet_mut(&SheetId::from("col-1")) {
                ds.info_sheet_id = Some(SheetId::from("info-1"));
            }
        })
        .select_in_navigator("col-1")
        .into_doc();
    UiApp::from_session(Session::from_document(doc))
}

#[test]
fn r15_4_r10_23_egui_inline_edit_col_cell_title_nav_rename_and_undo_toolbar() -> TestRes {
    let mut driver = make_shell_driver(build_r10_23_column_and_nav_app(), ViewportMetrics::new(1280.0, 800.0, 1.0));
    assert_clean_section_9_4(&driver, "initial inline edit workspace")?;
    let spec = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };
    let initial_png = err_s(driver.state_mut().app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow))?.0;
    let cell_pos = widget_center(&driver, "grid.cell.0.0.0")?;
    dclick_at(&mut driver, cell_pos)?;
    assert!(driver.state().views.column_grid.inline_edit.is_some());
    driver.type_text("999.9")?;
    driver.press_key("Escape", KeyModifiers::default())?;
    assert!(driver.state().views.column_grid.inline_edit.is_none() && col1_cell(&driver, 0, 0) == Some(10.0));
    double_click_and_commit(&mut driver, "grid.cell.0.0.0", "87.5")?;
    assert_eq!(col1_cell(&driver, 0, 0), Some(87.5));
    assert_ne!(initial_png, err_s(driver.state_mut().app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow))?.0);
    driver.click_widget_id("toolbar.undo")?;
    assert_eq!(col1_cell(&driver, 0, 0), Some(10.0));
    driver.click_widget_id("toolbar.redo")?;
    assert_eq!(col1_cell(&driver, 0, 0), Some(87.5));
    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert_eq!(col1_cell(&driver, 0, 0), Some(10.0));
    driver.press_egui_key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(col1_cell(&driver, 0, 0), Some(87.5));
    let col_pos = widget_center(&driver, "grid.col_title.0")?;
    dclick_at(&mut driver, col_pos)?;
    assert!(driver.state().views.column_grid.inline_edit.is_some());
    driver.press_key("Escape", KeyModifiers::default())?;
    if let TableArchetype::Column(col) = &driver.state().app.document().data_sheet(&SheetId::from("col-1")).ok_or("missing col-1")?.archetype {
        assert_eq!(col.data_sets[0].title, "Control");
    }
    double_click_and_commit(&mut driver, "grid.col_title.0", "VehicleCtrl")?;
    if let TableArchetype::Column(col) = &driver.state().app.document().data_sheet(&SheetId::from("col-1")).ok_or("missing col-1")?.archetype {
        assert_eq!(col.data_sets[0].title, "VehicleCtrl");
    }
    driver.click_widget_id("nav.sheet.col-1")?;
    driver.press_egui_key(Key::F2, Modifiers::NONE);
    assert!(has_widget(&driver, "nav.rename_input"));
    driver.type_text(" Ignored")?;
    driver.press_key("Escape", KeyModifiers::default())?;
    assert_eq!(driver.state().app.document().data_sheet(&SheetId::from("col-1")).map(|s| s.title.as_str()), Some("Drug Cohort"));
    driver.click_widget_id("nav.sheet.col-1")?;
    driver.press_egui_key(Key::F2, Modifiers::NONE);
    replace_focused_text(&mut driver, "Assay B")?;
    driver.press_key("Enter", KeyModifiers::default())?;
    assert_eq!(driver.state().app.document().data_sheet(&SheetId::from("col-1")).map(|s| s.title.as_str()), Some("Assay B"));
    assert_clean_section_9_4(&driver, "post inline edits")?;
    assert!(driver.max_input_to_paint_ms() < 500.0);
    Ok(())
}

#[test]
fn r15_4_r10_23_egui_pane_toggle_shortcuts_and_rtl_hidpi() -> TestRes {
    let mut driver = make_shell_driver(build_r10_23_column_and_nav_app(), ViewportMetrics::new(1440.0, 900.0, 1.0));
    assert_clean_section_9_4(&driver, "pane shortcuts initial")?;
    assert!(has_widget(&driver, "nav.search_input"));
    let (cmd_s, ctrl_s) = (Modifiers::COMMAND | Modifiers::SHIFT, Modifiers::CTRL | Modifiers::SHIFT);
    driver.press_egui_key(Key::B, Modifiers::COMMAND);
    assert!(driver.state().views.leading_collapsed_rail && !has_widget(&driver, "nav.search_input"));
    driver.press_egui_key(Key::B, Modifiers::CTRL);
    assert!(!driver.state().views.leading_collapsed_rail && has_widget(&driver, "nav.search_input"));
    assert!(driver.state().views.trailing_collapsed_rail);
    driver.press_egui_key(Key::I, ctrl_s);
    assert!(!driver.state().views.trailing_collapsed_rail && driver.state().trailing_rect_pt.ok_or("expanded trail")?.width() >= 200.0);
    driver.press_egui_key(Key::I, cmd_s);
    assert!(driver.state().views.trailing_collapsed_rail && driver.state().trailing_rect_pt.ok_or("collapsed trail")?.width() <= 38.0);
    driver.press_egui_key(Key::I, ctrl_s);
    assert!(!driver.state().views.trailing_collapsed_rail && driver.state().trailing_rect_pt.ok_or("restored trail")?.width() >= 200.0);
    assert!(!driver.state().app.family_open);
    driver.press_egui_key(Key::L, cmd_s);
    assert!(driver.state().app.family_open);
    driver.press_egui_key(Key::L, ctrl_s);
    assert!(!driver.state().app.family_open);
    assert_eq!(driver.state_mut().app.set_locale("ar"), "ar");
    driver.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.5));
    assert!(driver.state().leading_rect_pt.is_some() && driver.state().trailing_rect_pt.is_some());
    for (bm, im, lbl) in [(Modifiers::COMMAND, cmd_s, "ar closed panes 1.5x"), (Modifiers::CTRL, ctrl_s, "ar restored panes 1.5x")] {
        driver.press_egui_key(Key::B, bm);
        driver.press_egui_key(Key::I, im);
        assert_clean_section_9_4(&driver, lbl)?;
    }
    Ok(())
}

#[test]
fn r15_4_r10_23_egui_portfolio_gallery_f6_cycling_and_quick_stats_footer() -> TestRes {
    let mut app = build_r10_23_column_and_nav_app();
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 720.0, 1.0));
    assert!(!has_widget(&driver, "status.section.gallery"));
    click_seq(&mut driver, &["menu.view", "menu.ui.gallery.toggle"])?;
    assert!(driver.state().app.nav.gallery.open);
    let g_wids = ["gallery.filter", "gallery.card.graph-1"];
    assert_present(&driver, &g_wids, "gallery");
    click_seq(&mut driver, &["gallery.filter", "gallery.filter.graphs"])?;
    assert!(
        driver.state().app.nav.gallery.filter_folder == Some(SheetFolderKind::Graphs)
            && has_widget(&driver, "gallery.card.graph-1")
            && !has_widget(&driver, "gallery.card.layout-1")
    );
    click_seq(&mut driver, &["gallery.filter", "gallery.filter.all"])?;
    if !has_widget(&driver, "gallery.card.layout-1") {
        let g1 = settled_widget(&driver, "gallery.card.graph-1")?.clipped_rect.center();
        for _ in 0..4 {
            if has_widget(&driver, "gallery.card.layout-1") {
                break;
            }
            driver.wheel_at(g1, egui::vec2(0.0, -180.0))?;
        }
    }
    driver.click_widget_id("gallery.card.layout-1")?;
    assert!(!driver.state().app.nav.gallery.open && active_id(&driver.state().app) == Some("layout-1"));
    driver.click_widget_id("nav.sheet.col-1")?;
    assert_eq!(active_id(&driver.state().app), Some("col-1"));
    driver.state_mut().app.nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;
    driver.run_settled();
    assert!(!driver.state().app.family_open);
    for _ in 0..5 {
        driver.press_egui_key(Key::F6, Modifiers::NONE);
        assert_ne!(driver.state().app.nav.active_pane, ActiveWorkspacePane::FamilyStrip);
    }
    driver.press_egui_key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(driver.state().app.family_open);
    let visited: Vec<_> = (0..5)
        .map(|_| {
            driver.press_egui_key(Key::F6, Modifiers::NONE);
            driver.state().app.nav.active_pane
        })
        .collect();
    for pane in [ActiveWorkspacePane::Inspector, ActiveWorkspacePane::Navigator, ActiveWorkspacePane::FamilyStrip] {
        assert!(visited.contains(&pane), "F6 missed {pane:?}");
    }
    driver.press_egui_key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(!driver.state().app.family_open);
    for _ in 0..5 {
        driver.press_egui_key(Key::F6, Modifiers::NONE);
        assert_ne!(driver.state().app.nav.active_pane, ActiveWorkspacePane::FamilyStrip);
    }
    let (start_pos, end_pos) = (widget_center(&driver, "grid.cell.0.0.0")?, widget_center(&driver, "grid.cell.3.0.0")?);
    driver.click_at(start_pos)?;
    driver.dispatch_events(vec![
        egui::Event::ModifiersChanged(Modifiers::SHIFT),
        egui::Event::PointerMoved(end_pos),
        egui::Event::PointerButton { pos: end_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::SHIFT },
        egui::Event::PointerButton { pos: end_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::SHIFT },
    ]);
    driver.dispatch_events(vec![egui::Event::ModifiersChanged(Modifiers::NONE)]);
    let summary_lbl = widget_label(&driver, "status.summary")?;
    for tok in ["N=4", "Mean=25", "SD=12.91", "SEM=6.455", "Median=25", "Range=30"] {
        assert!(summary_lbl.contains(tok), "missing `{tok}` in `{summary_lbl}`");
    }
    assert_clean_section_9_4(&driver, "gallery/F6/footer parity")
}

#[test]
fn r15_4_r10_23_egui_beta_locales_themes_and_section_9_4_layout_gates() -> TestRes {
    assert_eq!(BETA_LOCALE_CODES.len(), 15);
    for &locale in &BETA_LOCALE_CODES {
        for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
            let mut app = build_r10_23_column_and_nav_app();
            app.set_theme_mode(mode);
            assert_eq!(app.set_locale(locale), locale);
            let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 600.0, 1.0));
            assert_clean_section_9_4(&driver, &format!("1440x600 {locale}/{mode:?}"))?;
            let scale = if matches!(locale, "en" | "de" | "ja" | "ar") { 2.0 } else { 1.5 };
            driver.set_viewport(ViewportMetrics::new(640.0, 420.0, scale));
            assert_clean_section_9_4(&driver, &format!("640x420@{scale}x {locale}/{mode:?}"))?;
        }
    }
    Ok(())
}

#[test]
fn r15_4_r10_23_egui_fontless_embedded_fallback_scenarios() -> TestRes {
    let book = FontBook::with_embedded_fallback();
    assert!(book.face_names().iter().all(|n| !n.starts_with("/System/Library") && !n.starts_with("/usr/share/fonts")));
    let cfg = FontDiscoveryConfig { fonts_dir: None, include_os_fonts: false, include_bundled_fonts: false };
    let cleanroom_fonts = build_egui_font_definitions_with_config(&cfg);
    assert!(cleanroom_fonts.report.cleanroom_sans_loaded && cleanroom_fonts.report.symbol_fallback_loaded);
    for (locale, mode, scale) in [("en", UiThemeMode::Light, 1.0), ("de", UiThemeMode::Dark, 2.0), ("ar", UiThemeMode::HighContrast, 3.0)] {
        let mut app = build_r10_23_column_and_nav_app();
        assert_eq!(app.set_locale(locale), locale);
        app.set_theme_mode(mode);
        let mut driver = make_driver_with_fonts(app, ViewportMetrics::new(1280.0, 800.0, scale), cleanroom_fonts.definitions.clone());
        assert_clean_section_9_4(&driver, &format!("fontless {locale}/{mode:?}@{scale}x"))?;
        let spec = RenderTargetSpec { width_px: 640, height_px: 420, dpi: 96 };
        let png = err_s(driver.state_mut().app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow))?.0;
        assert!(png.starts_with(PNG_SIGNATURE) && png.len() > 256);
    }
    Ok(())
}

#[test]
fn r15_4_r10_23_egui_drag_select_clipboard_bundle_language_draft_and_wave4_grids() -> TestRes {
    let mut app = build_r10_23_column_and_nav_app();
    let clipboard = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(clipboard.clone());
    let mut doc = app.document().clone();
    let mut mv = err_s(MultipleVariablesTable::new(3, 2))?;
    let mv_cols = [("Group", VariableRole::Categorical), ("Response", VariableRole::Continuous), ("Weight", VariableRole::Continuous)];
    for (idx, (title, role)) in mv_cols.into_iter().enumerate() {
        (mv.variables[idx].title, mv.variables[idx].role) = (title.into(), role);
    }
    mv.variables[0].cells = vec![Cell::text("Ctrl"), Cell::text("Drug")];
    mv.variables[1].cells = vec![Cell::number(10.0), Cell::number(25.0)];
    mv.variables[2].cells = vec![Cell::number(1.0), Cell::number(2.0)];
    err_s(doc.add_data_sheet(err_s(DataSheet::new("mv-1", "MV Gap Cohort", TableArchetype::MultipleVariables(mv)))?))?;
    set_doc_and_sync(&mut app, doc);
    let kind_val = err_s(serde_json::to_value(AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())))?;
    assert!(
        exec(&mut app, "analysis.run", json!({ "source_sheet_id": "col-1", "sheet_id": "res-gap", "kind": kind_val }))?
            .payload
            .get("sheet_id")
            .is_some()
    );
    select_sheet(&mut app, "col-1")?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    driver.drag(widget_center(&driver, "grid.cell.0.0.0")?, widget_center(&driver, "grid.cell.2.0.0")?)?;
    let summary_lbl = widget_label(&driver, "status.summary")?;
    for tok in ["N=3", "Mean=20", "Median=20", "Range=20"] {
        assert!(summary_lbl.contains(tok), "drag-select missing `{tok}`");
    }
    driver.click_widget_id("grid.cell.1.0.0")?;
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    driver.click_widget_id("grid.cell.0.1.0")?;
    driver.press_egui_key(Key::V, Modifiers::COMMAND);
    assert_eq!(col1_cell(&driver, 0, 1), Some(20.0));
    nav_open(&mut driver, "nav.chip.graphs", "nav.sheet.graph-1")?;
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    let g_bundle = clipboard.last_bundle().ok_or("missing graph bundle")?;
    assert!(
        clipboard.captured_bundles().len() == 1
            && !g_bundle.svg.is_empty()
            && !g_bundle.png_bytes.is_empty()
            && g_bundle.pdf_bytes.starts_with(b"%PDF")
    );
    nav_open(&mut driver, "nav.chip.layouts", "nav.sheet.layout-1")?;
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    assert_eq!(clipboard.captured_bundles().len(), 2);
    driver.click_widget_id("menu.view")?;
    driver.hover_at(widget_center(&driver, "menu.ui.locale.set")?)?;
    let seen = scan_locale_picker_labels(&mut driver)?;
    assert_eq!(seen.len(), BETA_ACTIVE_LOCALES.len(), "in-window picker must list exactly the Beta-active locales: {seen:?}");
    for (idx, &loc) in BETA_ACTIVE_LOCALES.iter().enumerate() {
        let lbl = seen.get(&idx).ok_or("missing locale entry")?;
        assert!(lbl == &locale_picker_label(loc) && lbl.contains("[Draft]") == is_draft_translation_locale(loc));
    }
    driver.wheel_at(widget_center(&driver, "popup.menu.ui.locale.set")?, egui::vec2(0.0, 400.0))?;
    driver.click_widget_id("popup.menu.ui.locale.set.opt.1")?;
    assert_eq!(driver.state().app.locale, "de");
    assert_eq!(driver.state_mut().app.set_locale("en"), "en");
    driver.run_settled();
    nav_open(&mut driver, "nav.chip.data", "nav.sheet.xy-1")?;
    driver.click_widget_id("grid.cell.1.0.0")?;
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    driver.click_widget_id("grid.cell.0.0.0")?;
    driver.press_egui_key(Key::V, Modifiers::COMMAND);
    assert_eq!(driver.state().app.document().data_sheet(&SheetId::from("xy-1")).and_then(|s| cell_number(s, 0, 0)), Some(18.0));
    double_click_and_commit(&mut driver, "grid.xcell.0.0", "7.5")?;
    if let TableArchetype::Xy(xy) = &driver.state().app.document().data_sheet(&SheetId::from("xy-1")).ok_or("missing xy-1")?.archetype {
        assert_eq!(xy.x_cells[0][0].active_number(), Some(7.5));
    }
    nav_open(&mut driver, "nav.chip.results", "nav.sheet.res-gap")?;
    for &(loc, mode, scale) in &[
        ("en", UiThemeMode::Light, 1.0),
        ("de", UiThemeMode::Dark, 2.0),
        ("ja", UiThemeMode::Light, 1.5),
        ("ar", UiThemeMode::HighContrast, 1.5),
        ("he", UiThemeMode::Dark, 1.5),
    ] {
        assert_eq!(driver.state_mut().app.set_locale(loc), loc);
        driver.state_mut().app.set_theme_mode(mode);
        driver.set_viewport(ViewportMetrics::new(640.0, 420.0, scale));
        assert_clean_section_9_4(&driver, &format!("ResultSheet 640x420@{scale}x {loc}/{mode:?}"))?;
        driver.set_viewport(ViewportMetrics::new(1440.0, 600.0, 1.0));
        assert_clean_section_9_4(&driver, &format!("ResultSheet 1440x600 {loc}/{mode:?}"))?;
    }
    assert_eq!(driver.state_mut().app.set_locale("en"), "en");
    driver.state_mut().app.set_theme_mode(UiThemeMode::Light);
    driver.set_viewport(ViewportMetrics::new(1280.0, 800.0, 1.0));
    nav_open(&mut driver, "nav.chip.data", "nav.sheet.mv-1")?;
    assert!(has_widget(&driver, "mv_formula.role_badge.0"));
    click_seq(&mut driver, &["mv_formula.role_badge.0", "mv_formula.role_manage.0"])?;
    assert!(driver.state().app.grid.variables_dialog.open && has_widget(&driver, "dialog.manage_variables"));
    assert_clean_section_9_4(&driver, "Manage Variables modal 1280x800")?;
    driver.click_widget_id("modal.ok")?;
    assert!(!driver.state().app.grid.variables_dialog.open);
    Ok(())
}

// === 9. Control Stream & Live Shortcut Regression Tests (R1-S10-09) ===

#[test]
fn r1_s10_09_a_non_utf8_line_returns_error_without_disconnecting() -> TestRes {
    let mut app = UiApp::default();
    let auth = err_s(ControlAuth::from_token("audit-r1-s10-09-token"))?;
    let mut input = Vec::new();
    for line in [
        &br#"{"id":0,"method":"auth","params":{"token":"audit-r1-s10-09-token"}}"#[..],
        br#"{"id":1,"method":"ping"}"#,
        b"\xff\xfe",
        br#"{"id":2,"method":"ping"}"#,
        b"\x80\x81bad",
        br#"{"id":3,"method":"ui.state"}"#,
    ] {
        input.extend_from_slice(line);
        input.push(b'\n');
    }
    let mut out = Vec::new();
    err_s(serve_control_stream(&mut app, &mut Cursor::new(input), &mut out, &auth))?;
    let text = err_s(String::from_utf8(out))?;
    let replies: Vec<Value> = err_s(text.lines().map(serde_json::from_str).collect::<Result<_, _>>())?;
    assert_eq!(replies.len(), 6);
    for (idx, expect_ok, expect_id) in
        [(0, true, None), (1, true, Some(1)), (2, false, None), (3, true, Some(2)), (4, false, None), (5, true, Some(3))]
    {
        assert_eq!(replies[idx]["ok"], json!(expect_ok));
        if let Some(id) = expect_id {
            assert_eq!(replies[idx]["id"], json!(id));
        }
        if !expect_ok {
            assert!(replies[idx]["error"].as_str().is_some_and(|e| e.contains("UTF-8")));
        }
    }
    Ok(())
}

#[test]
fn r1_s10_09_a_oversized_frame_emits_error_before_closing() -> TestRes {
    use curvebook_ui_egui::control_io::MAX_PRE_AUTH_CONTROL_LINE_BYTES;

    let mut app = UiApp::default();
    let auth = err_s(ControlAuth::from_token("audit-r1-s10-09-token"))?;

    // Pre-auth frames are capped at MAX_PRE_AUTH_CONTROL_LINE_BYTES.
    let mut pre_auth_oversized = vec![b'a'; MAX_PRE_AUTH_CONTROL_LINE_BYTES + 16];
    pre_auth_oversized.push(b'\n');
    let mut out = Vec::new();
    let err = serve_control_stream(&mut app, &mut Cursor::new(pre_auth_oversized), &mut out, &auth).err().ok_or("expected InvalidData")?;
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    let text = err_s(String::from_utf8(out))?;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1);
    let reply: Value = err_s(serde_json::from_str(lines[0]))?;
    let pre_max_text = MAX_PRE_AUTH_CONTROL_LINE_BYTES.to_string();
    assert!(reply["ok"] == json!(false) && reply["error"].as_str().is_some_and(|m| m.contains("exceeds") && m.contains(&pre_max_text)));

    // Post-auth frames are capped at MAX_CONTROL_LINE_BYTES.
    let mut post_auth_oversized = br#"{"id":0,"method":"auth","params":{"token":"audit-r1-s10-09-token"}}"#.to_vec();
    post_auth_oversized.push(b'\n');
    post_auth_oversized.resize(post_auth_oversized.len() + MAX_CONTROL_LINE_BYTES + 16, b'a');
    post_auth_oversized.push(b'\n');
    let mut out = Vec::new();
    let err = serve_control_stream(&mut app, &mut Cursor::new(post_auth_oversized), &mut out, &auth).err().ok_or("expected InvalidData")?;
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    let text = err_s(String::from_utf8(out))?;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    let reply: Value = err_s(serde_json::from_str(lines[1]))?;
    let max_text = MAX_CONTROL_LINE_BYTES.to_string();
    assert!(reply["ok"] == json!(false) && reply["error"].as_str().is_some_and(|m| m.contains("exceeds") && m.contains(&max_text)));
    Ok(())
}

#[test]
fn r1_s10_09_b_docs_and_params_doc_cover_handler_parameters() -> TestRes {
    for spec in UI_COMMANDS {
        let parsed: Value = serde_json::from_str(spec.params_doc).map_err(|e| format!("`{}` non-JSON params_doc: {e}", spec.id))?;
        assert!(parsed.is_object());
    }
    for (id, required, forbidden) in [
        ("ui.gallery.toggle", &["\"open\"", "all|"][..], &[][..]),
        ("ui.rulers.toggle", &["\"visible\"", "\"unit\""], &[]),
        ("ui.screenshot", &["\"target\"", "64..=4096", "72..=600", "\"path\""], &["--gui-only"]),
    ] {
        let doc = UI_COMMANDS.iter().find(|s| s.id == id).ok_or_else(|| format!("missing `{id}`"))?.params_doc;
        for needle in required {
            assert!(doc.contains(needle), "`{id}` missing `{needle}`");
        }
        for bad in forbidden {
            assert!(!doc.contains(bad), "`{id}` contains `{bad}`");
        }
    }
    let proto_doc = err_s(std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/control-protocol.md")))?;
    assert!(!proto_doc.contains("the `32` synced"));
    let needles = [
        "\"auth\"",
        "\"doc.export\"",
        "\"render.preview\"",
        "`all`: optional `bool`",
        "`path`: optional host filesystem destination",
        "Oversized frames",
        "HTTP request lines",
        "TCP idle timeout",
    ];
    for needle in needles {
        assert!(proto_doc.contains(needle), "control-protocol.md missing `{needle}`");
    }
    Ok(())
}

#[test]
fn r1_s10_09_c_locale_set_omits_tautological_preset_applied() -> TestRes {
    let mut app = UiApp::default();
    for (id, locale, dec, csv) in [(1, "de", ",", ";"), (2, "he", ".", ",")] {
        let reply = ctrl_ok(&mut app, id, "ui.locale.set", Some(&json!({ "locale": locale })))?;
        let res = reply["result"].as_object().ok_or("result must be object")?;
        assert_eq!(
            (res.get("locale"), res.get("decimal_separator"), res.get("csv_delimiter")),
            (Some(&json!(locale)), Some(&json!(dec)), Some(&json!(csv)))
        );
        assert!(res.get("display_name").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) && !res.contains_key("preset_applied"));
    }
    Ok(())
}

#[test]
fn r1_s10_09_d_command_palette_tracks_live_shortcuts() -> TestRes {
    let mut app = UiApp::default();
    let pal_def = app.shortcuts.active_combo("ui.palette.open").ok_or("missing ui.palette.open")?.to_owned();
    assert!(!pal_def.is_empty());
    ctrl_ok(&mut app, 1, "ui.shortcut.set", Some(&json!({ "command_id": "ui.gallery.toggle", "shortcut": "Ctrl+Shift+G" })))?;
    ctrl_ok(&mut app, 2, "ui.palette.open", None)?;
    let list_reply = ctrl_ok(&mut app, 3, "command.list", None)?;
    let cmds = list_reply["result"]["commands"].as_array();
    assert_eq!(cmds.and_then(|a| a.iter().find(|e| e["id"] == "ui.gallery.toggle")).and_then(|e| e["shortcut"].as_str()), Some("Ctrl+Shift+G"));
    app.canvas_dialogs.command_palette.query = "Ctrl+Shift+G".into();
    for hits in [
        app.canvas_dialogs.command_palette.matches(),
        app.canvas_dialogs.command_palette.matches_for_session(app.session()),
        app.canvas_dialogs.command_palette.matches_with_shortcuts(Some(app.session()), &app.shortcuts),
    ] {
        let e = hits.iter().find(|e| e.id == "ui.gallery.toggle").ok_or("gallery missing")?;
        assert!(e.shortcut == "Ctrl+Shift+G" && e.format_compact_row().contains("[Ctrl+Shift+G]"));
    }
    let preview = app.canvas_dialogs.command_palette.preview_rows_for_locale(Some(app.session()), &app.locale, 5);
    assert!(preview.iter().any(|r| r.contains("ui.gallery.toggle") && r.contains("[Ctrl+Shift+G]")));
    let find_pal = |a: &mut UiApp, id: &str| {
        a.canvas_dialogs.command_palette.query = id.into();
        a.canvas_dialogs.command_palette.matches_for_session(a.session()).into_iter().find(|e| e.id == id).ok_or_else(|| format!("missing {id}"))
    };
    ctrl_ok(&mut app, 4, "ui.shortcut.set", Some(&json!({ "command_id": "ui.palette.open", "shortcut": "" })))?;
    app.canvas_dialogs.open_command_palette();
    let pe = find_pal(&mut app, "ui.palette.open")?;
    assert!(pe.shortcut.is_empty() && !pe.format_compact_row().contains(&format!("[{pal_def}]")));
    ctrl_ok(&mut app, 5, "ui.shortcut.reset", Some(&json!({ "command_id": "ui.gallery.toggle" })))?;
    assert_eq!(find_pal(&mut app, "ui.gallery.toggle")?.shortcut, "");
    ctrl_ok(&mut app, 6, "ui.shortcut.reset", Some(&json!({})))?;
    let rest = find_pal(&mut app, "ui.palette.open")?;
    assert!(rest.shortcut == pal_def && rest.format_compact_row().contains(&format!("[{pal_def}]")));
    Ok(())
}

// === 10. Phase 7 Stage 7.1 (SEC-16) Regression Tests ===

fn make_sec16_xy_project() -> Result<UiApp, String> {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "ds-xy", "kind": "xy", "title": "Dose Response", "cols": 1, "rows": 3, "auto_graph": true, "auto_info": true }),
    )?;
    for (r, x, y) in [(0, 100.0, 5.0), (1, 200.0, 100.0), (2, 100.0, 9.0)] {
        exec(&mut app, "table.setXCells", json!({ "sheet_id": "ds-xy", "row": r, "value": x }))?;
        exec(&mut app, "table.setCell", json!({ "sheet_id": "ds-xy", "row": r, "col": 0, "value": y }))?;
    }
    let cmds = [
        ("graph.create", json!({ "sheet_id": "g-2", "data_sheet_id": "ds-xy", "title": "Graph Two" })),
        ("layout.create", json!({ "sheet_id": "lay-1", "title": "Layout One" })),
        (
            "layout.addPanel",
            json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-2", "bounds_pt": { "x": 40.0, "y": 40.0, "width": 160.0, "height": 120.0 } }),
        ),
    ];
    exec_all(&mut app, &cmds)?;
    (app.nav.welcome.open, app.nav.navigator_open, app.nav.inspector_open) = (false, true, true);
    app.sync_views();
    Ok(app)
}

fn collect_cmd_v_intents(app: &UiApp) -> Vec<UiIntent> {
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let (mut views, mut meta, mut intents) = (app.egui_views.clone(), FrameInspectMeta::new(), PendingUiIntents::new());
    let ev = egui::Event::Key { key: Key::V, physical_key: Some(Key::V), pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 760.0))),
        events: vec![ev],
        ..Default::default()
    };
    ctx.run_ui(raw, |ui| {
        let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
    })
    .drop_without_applying_deltas();
    intents.intents().to_vec()
}

fn click_secondary_canvas_ctx(app: &UiApp, sheet_id: SheetId, view: CanvasViewEguiState, wid: &str) -> Result<Vec<UiIntent>, String> {
    let mut drv = run_panel_driver((app.clone(), view, PendingUiIntents::new()), 800.0, 600.0, move |ui, meta, (ap, vw, ints)| {
        let tokens = Tokens::for_mode(ap.theme.mode);
        let ctx =
            CanvasViewContext { tokens: &tokens, enabled: true, pane_focused: true, is_secondary_split: true, preserve_inline_text_session: false };
        let _ = render_canvas_view_for_sheet(ui, ap, Some(&sheet_id), vw, ctx, meta, ints);
    });
    drv.click_widget_id(wid)?;
    Ok(drv.state().2.intents().to_vec())
}

#[test]
fn fa_sec16_02_info_add_constant_creates_unique_empty_constants_without_overwriting() -> TestRes {
    let mut app = make_sec16_xy_project()?;
    let info_id = app.document().info_sheets.first().ok_or("missing info sheet")?.id.as_str().to_owned();
    let cmds = [
        ("info.setConstant", json!({ "sheet_id": info_id, "name": "Constant", "value": 42.0 })),
        ("info.setConstant", json!({ "sheet_id": info_id, "name": "Constant 1", "value": 99.0 })),
        ("sheet.select", json!({ "sheet_id": info_id })),
    ];
    exec_all(&mut app, &cmds)?;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    for _ in 0..2 {
        driver.click_widget_id("toolbar.info_add_constant")?;
        assert_eq!(driver.state().last_intent_error, None);
    }
    let info = driver.state().app.document().info_sheet(&SheetId::new(&info_id)).ok_or("missing info")?;
    for (name, expected) in [
        ("Constant", ConstantValue::Number(42.0)),
        ("Constant 1", ConstantValue::Number(99.0)),
        ("Constant 2", ConstantValue::Empty),
        ("Constant 3", ConstantValue::Empty),
    ] {
        assert_eq!(info.constants.iter().find(|c| c.name == name).ok_or_else(|| format!("missing `{name}`"))?.value, expected);
    }
    Ok(())
}

#[test]
fn fa_sec16_03_shell_and_leading_dock_shortcuts_honor_registry_rebindings_and_unbindings() -> TestRes {
    let mut app = make_sec16_xy_project()?;
    select_sheet(&mut app, "ds-xy")?;
    for (cmd_id, combo) in [("ui.palette.open", "Ctrl+Shift+P"), ("ui.navigator.toggle", "Ctrl+B"), ("sheet.rename", "Ctrl+R")] {
        ui_cmd(&mut app, "ui.shortcut.set", json!({ "command_id": cmd_id, "combo": combo }))?;
    }
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    driver.press_egui_key(Key::K, Modifiers::COMMAND);
    assert!(!matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
    driver.press_egui_key(Key::P, Modifiers::CTRL | Modifiers::SHIFT);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
    assert!(!driver.state().views.leading_collapsed_rail);
    driver.press_egui_key(Key::B, Modifiers::COMMAND);
    assert!(!driver.state().views.leading_collapsed_rail);
    driver.press_egui_key(Key::B, Modifiers::CTRL);
    assert!(driver.state().views.leading_collapsed_rail);
    driver.press_egui_key(Key::B, Modifiers::CTRL);
    assert!(!driver.state().views.leading_collapsed_rail);
    driver.hover_at(widget_center(&driver, "nav.sheet.ds-xy")?)?;
    driver.press_egui_key(Key::F2, Modifiers::NONE);
    assert!(driver.state().views.leading_dock.renaming_sheet_id.is_none());
    driver.press_egui_key(Key::R, Modifiers::CTRL);
    assert_eq!(driver.state().views.leading_dock.renaming_sheet_id.as_ref().map(SheetId::as_str), Some("ds-xy"));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": "ds-xy", "row": 0, "col": 0, "value": 777.0 }))?;
    ui_cmd(&mut driver.state_mut().app, "ui.shortcut.set", json!({ "command_id": "edit.undo", "combo": "" }))?;
    driver.run_settled();
    let undo_before = driver.state().app.session().undo_depth();
    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert_eq!(driver.state().app.session().undo_depth(), undo_before);
    let mut paste_app = make_sec16_xy_project()?;
    select_sheet(&mut paste_app, "g-2")?;
    paste_app.sync_views();
    assert!(
        collect_cmd_v_intents(&paste_app)
            .iter()
            .any(|it| matches!(it, UiIntent::CanvasPaste { target_sheet_id, .. } if target_sheet_id.as_str() == "g-2"))
    );
    ui_cmd(&mut paste_app, "ui.shortcut.set", json!({ "command_id": "edit.paste", "combo": "" }))?;
    let _ = ui_cmd(&mut paste_app, "ui.shortcut.set", json!({ "command_id": "edit.pasteImage", "combo": "" }));
    assert!(!collect_cmd_v_intents(&paste_app).iter().any(|it| matches!(it, UiIntent::CanvasPaste { .. })));
    Ok(())
}

#[test]
fn fa_sec16_04_delete_confirm_coexists_with_arbiter_and_dialog_snapshot_unifies_shell_modals() -> TestRes {
    let mut driver = ShellFixture::merge_driver_at(make_sec16_xy_project()?, 1280.0, 760.0);
    let ds_pos = widget_center(&driver, "nav.sheet.ds-xy")?;
    rclick(&mut driver, ds_pos)?;
    driver.click_widget_id("nav.ctx.delete")?;
    let decision = HybridCoexistenceArbiter::evaluate_with_views(&driver.state().app, &driver.state().views, false);
    assert!(decision.modal_surface == HybridModalSurface::EguiNavDeleteConfirm && decision.modal_backdrop_active);
    assert_present(&driver, &["modal.backdrop", "dialog.nav_delete_confirm"], "delete confirm");
    driver.state_mut().outside_click_captured = false;
    driver.click_at(ds_pos)?;
    assert!(driver.state().outside_click_captured && driver.state().views.leading_dock.delete_confirm.is_some());
    let mut snap_app = driver.state().app.clone();
    snap_app.egui_views = driver.state().views.clone();
    let metrics = ViewportMetrics::new(1280.0, 760.0, 1.0);
    let snap_kind = inspect_live_egui_snapshot(&snap_app, metrics, Some("dialog"), false).dialog.as_ref().map(|d| d.dialog_kind.clone());
    assert_eq!(snap_kind.as_deref(), Some("nav_delete_confirm"));
    driver.click_widget_id("nav.delete_confirm.cancel")?;
    assert!(driver.state().views.leading_dock.delete_confirm.is_none());
    type ModalCase = (&'static str, fn(&mut UiApp), Option<&'static str>);
    let cases: [ModalCase; 5] = [
        ("preferences", |a| a.egui_views.app_modals.preferences_open = true, None),
        ("find_replace", |a| a.egui_views.app_modals.find_replace_open = true, None),
        ("command_palette", |a| a.canvas_dialogs.active_dialog = ActiveDialog::CommandPalette, Some("palette.query")),
        ("convert_archetype", |a| a.canvas_dialogs.active_dialog = ActiveDialog::ConvertArchetype { sheet_id: SheetId::new("ds-xy") }, None),
        ("exclude_with_reason", |a| a.canvas_dialogs.active_dialog = ActiveDialog::ExcludeWithReason { sheet_id: SheetId::new("ds-xy") }, None),
    ];
    for (expected_kind, setup, req_wid) in cases {
        let mut a = make_sec16_xy_project()?;
        setup(&mut a);
        let dlg = inspect_live_egui_snapshot(&a, metrics, Some("dialog"), false).dialog.ok_or_else(|| format!("missing {expected_kind}"))?;
        assert_eq!(dlg.dialog_kind, expected_kind);
        if let Some(wid) = req_wid {
            assert!(dlg.controls.iter().any(|c| c.widget_id == wid), "missing {wid}");
        }
    }
    Ok(())
}

#[test]
fn fa_sec16_05_rtl_mirrors_leading_trailing_docks_and_splitters() -> TestRes {
    let mut app = make_sec16_xy_project()?;
    assert_eq!(app.set_locale("ar"), "ar");
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    let layout = driver.state().views.last_shell_layout.ok_or("missing shell layout")?;
    assert!(layout.rtl_mirrored);
    let (trail_r, lead_r, canvas_r) = (
        driver.state().trailing_rect_pt.ok_or("trail")?,
        driver.state().leading_rect_pt.ok_or("lead")?,
        driver.state().canvas_rect_pt.ok_or("canvas")?,
    );
    assert!(
        trail_r.left() < canvas_r.left()
            && canvas_r.right() <= lead_r.left() + 8.0
            && widget_label(&driver, "nav.collapse_rail")? == tr("ar", "menu.view.navigator")
    );
    let nav_split = widget_center(&driver, "nav.dock_splitter")?;
    driver.drag(nav_split, egui::pos2(nav_split.x - 40.0, nav_split.y))?;
    assert!(driver.state().views.last_shell_layout.ok_or("layout")?.leading_dock_w_pt > layout.leading_dock_w_pt + 10.0);
    let trail_before = driver.state().views.last_shell_layout.ok_or("layout")?.trailing_dock_w_pt;
    let trail_split = widget_center(&driver, "inspector.dock_splitter")?;
    driver.drag(trail_split, egui::pos2(trail_split.x + 40.0, trail_split.y))?;
    assert!(driver.state().views.last_shell_layout.ok_or("layout")?.trailing_dock_w_pt > trail_before + 10.0);
    driver.click_widget_id("nav.collapse_rail")?;
    let expand_btn = settled_widget(&driver, "nav.rail.expand")?;
    let collapsed_canvas = driver.state().canvas_rect_pt.ok_or("missing canvas rect")?;
    assert!(expand_btn.label == tr("ar", "menu.view.navigator") && expand_btn.clipped_rect.left() >= collapsed_canvas.right());
    Ok(())
}

#[test]
fn fa_sec16_06_fonts_register_rtl_families_and_disambiguate_font_keys() {
    let built = build_egui_font_definitions();
    assert!(built.definitions.families.get(&egui::FontFamily::Proportional).is_some_and(|c| !c.is_empty()));
    assert!(built.definitions.families.get(&egui::FontFamily::Monospace).is_some_and(|c| !c.is_empty()));
    if cfg!(target_os = "macos") {
        let ctx = egui::Context::default();
        ctx.set_fonts(built.definitions);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().fonts_mut(|fonts| {
                for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    let id = egui::FontId::new(13.0, fam);
                    assert!(fonts.has_glyph(&id, 'م') && fonts.has_glyph(&id, 'ש'), "missing RTL glyphs in {id:?}");
                }
            });
        })
        .drop_without_applying_deltas();
    }
}

#[test]
fn fa_sec16_07_command_palette_preserves_text_home_caret_and_routes_export_figure() -> TestRes {
    let mut app = make_sec16_xy_project()?;
    let g_id = app.document().graph_sheets[0].id.as_str().to_owned();
    select_sheet(&mut app, &g_id)?;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    driver.press_egui_key(Key::K, Modifiers::COMMAND);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
    driver.type_text("fit")?;
    driver.press_egui_key(Key::Home, Modifiers::NONE);
    driver.type_text("x")?;
    assert_eq!(driver.state().app.canvas_dialogs.command_palette.query, "xfit");
    driver.state_mut().app.canvas_dialogs.command_palette.query = "Export Figure".into();
    driver.run_settled();
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. }));
    Ok(())
}

#[test]
fn fa_sec16_08_find_replace_scans_x_cells_and_advances_with_wrap() -> TestRes {
    let mut app = make_sec16_xy_project()?;
    select_sheet(&mut app, "ds-xy")?;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    let fr = &mut driver.state_mut().views.app_modals;
    fr.find_replace_open = true;
    (fr.find_replace.find_query, fr.find_replace.replace_with) = ("100".into(), "999".into());
    driver.run_settled();
    for (expect_x, expect_y) in [(Some((0, 0)), None), (None, Some(GridCellCoord::new(1, 0, 0))), (Some((2, 0)), None), (Some((0, 0)), None)] {
        driver.click_widget_id("find_replace.find")?;
        assert_eq!(
            (driver.state().views.app_modals.find_replace.match_count, driver.state().app.grid.active_x_cell_for_sheet(&SheetId::new("ds-xy"))),
            (3, expect_x)
        );
        if let Some(coord) = expect_y {
            assert_eq!(driver.state().app.grid.tool.active, Some(coord));
        }
    }
    driver.click_widget_id("find_replace.replace_all")?;
    assert_eq!(driver.state().last_intent_error, None);
    let ds = driver.state().app.document().data_sheet(&SheetId::new("ds-xy")).ok_or("missing ds-xy")?;
    let vals =
        (ds.x_or_time_cell(0, 0).map(|c| &c.value), ds.x_or_time_cell(2, 0).map(|c| &c.value), ds.cell(CellCoord::new(1, 0, 0)).map(|c| &c.value));
    assert_eq!(vals, (Some(&CellValue::Number(999.0)), Some(&CellValue::Number(999.0)), Some(&CellValue::Number(999.0))));
    let scmds = [
        (
            "sheet.createData",
            json!({ "sheet_id": "ds-surv", "kind": "survival", "title": "Survival Time", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
        ),
        ("table.setXCells", json!({ "sheet_id": "ds-surv", "row": 1, "value": 42.0 })),
        ("sheet.select", json!({ "sheet_id": "ds-surv" })),
    ];
    exec_all(&mut driver.state_mut().app, &scmds)?;
    let fr = &mut driver.state_mut().views.app_modals.find_replace;
    (fr.find_query, fr.replace_with) = ("42".into(), "84".into());
    driver.run_settled();
    driver.click_widget_id("find_replace.find")?;
    assert_eq!(driver.state().app.grid.active_x_cell_for_sheet(&SheetId::new("ds-surv")), Some((1, 0)));
    driver.click_widget_id("find_replace.replace_all")?;
    let surv = driver.state().app.document().data_sheet(&SheetId::new("ds-surv")).ok_or("missing ds-surv")?;
    assert_eq!(surv.x_or_time_cell(1, 0).map(|c| &c.value), Some(&CellValue::Number(84.0)));
    Ok(())
}

#[test]
fn fa_sec16_09_footer_cursor_uses_paper_coords_and_popovers_dismiss_on_esc_click_and_modal() -> TestRes {
    let mut app = make_sec16_xy_project()?;
    let g_id = app.document().graph_sheets[0].id.as_str().to_owned();
    select_sheet(&mut app, &g_id)?;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    let paper = driver.state().views.canvas_view.last_paper_rect_pt.ok_or("missing paper")?;
    let scene_sz = driver.state().views.canvas_view.last_scene_size_pt.ok_or("missing scene")?;
    driver.hover_at(paper.center())?;
    assert!(widget_label(&driver, "status.summary")?.is_empty(), "cursor readout stays hidden when Rulers are off");
    driver.click_widget_id("status.rulers")?;
    let paper = driver.state().views.canvas_view.last_paper_rect_pt.ok_or("missing paper")?;
    driver.hover_at(paper.center())?;
    assert!(widget_label(&driver, "status.summary")?.contains(&format!("X: {:.1}, Y: {:.1} pt", scene_sz[0] * 0.5, scene_sz[1] * 0.5)));
    click_seq(&mut driver, &["nav.collapse_rail", "status.sheet_switcher"])?;
    assert!(driver.state().views.status_footer.sheet_switcher_open);
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!driver.state().views.status_footer.sheet_switcher_open);
    driver.click_widget_id("status.sheet_switcher")?;
    assert!(driver.state().views.status_footer.sheet_switcher_open);
    driver.click_at(paper.center())?;
    assert!(!driver.state().views.status_footer.sheet_switcher_open);
    select_sheet(&mut driver.state_mut().app, "ds-xy")?;
    driver.run_settled();
    driver.click_widget_id("status.summary")?;
    assert!(driver.state().views.status_footer.stats_popover_open);
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::About;
    driver.run_settled();
    assert!(!driver.state().views.status_footer.stats_popover_open);
    Ok(())
}

#[test]
fn fa_sec16_10_insert_image_targets_pane_sheet_zero_drag_no_dirty_and_per_sheet_state() -> TestRes {
    let mut app = make_sec16_xy_project()?;
    let (g1, g2, lay1) = (app.document().graph_sheets[0].id.clone(), SheetId::new("g-2"), SheetId::new("lay-1"));
    let _ = app.execute_command("graph.addAnnotation", json!({ "sheet_id": g1.as_str(), "annotation": { "kind": "embedded_result_table", "result_sheet_id": g1.as_str(), "bounds_pt": { "x": 40.0, "y": 40.0, "width": 120.0, "height": 80.0 } } }));
    select_sheet(&mut app, g1.as_str())?;
    app.sync_views();
    let mut g_view = CanvasViewEguiState { synchronous_raster: true, ..Default::default() };
    g_view.graph_context_menu = Some((g2.clone(), None, egui::pos2(120.0, 120.0), [60.0, 60.0]));
    let mut l_view = CanvasViewEguiState { synchronous_raster: true, ..Default::default() };
    l_view.layout_context_menu = Some((lay1.clone(), None, egui::pos2(120.0, 120.0)));
    for (sid, vw, wid, cmd) in [
        (g2, g_view, "canvas.graph_ctx.insert_image", "graph.insertImage"),
        (lay1.clone(), l_view, "canvas.layout_ctx.insert_image", "layout.insertImage"),
    ] {
        let intents = click_secondary_canvas_ctx(&app, sid.clone(), vw, wid)?;
        assert!(
            intents
                .iter()
                .any(|it| matches!(it, UiIntent::EngineCommand { command_id, params } if command_id == cmd && params["sheet_id"] == sid.as_str()))
        );
    }
    select_sheet(&mut app, lay1.as_str())?;
    let undo_before = app.session().undo_depth();
    let mut lay_drv = ShellFixture::merge_driver_at(app.clone(), 1280.0, 760.0);
    let panel_center = widget_center(&lay_drv, "canvas.layout_panel.0")?;
    lay_drv.drag(panel_center, panel_center)?;
    assert_eq!(lay_drv.state().app.session().undo_depth(), undo_before);
    let sheet_state = CanvasViewEguiState { synchronous_raster: true, pan_pt: [40.0, 25.0], selected_panel_index: Some(0), ..Default::default() };
    select_sheet(&mut app, g1.as_str())?;
    let mut pan_drv = run_panel_driver((app, sheet_state, PendingUiIntents::new()), 800.0, 600.0, |ui, meta, (ap, vw, ints)| {
        let tokens = Tokens::for_mode(ap.theme.mode);
        let _ = render_canvas_view(
            ui,
            ap,
            vw,
            CanvasViewContext { tokens: &tokens, enabled: true, pane_focused: true, is_secondary_split: false, preserve_inline_text_session: false },
            meta,
            ints,
        );
    });
    assert_eq!(pan_drv.state().1.pan_pt, [40.0, 25.0]);
    select_sheet(&mut pan_drv.state_mut().0, "g-2")?;
    pan_drv.run_settled();
    assert_eq!((pan_drv.state().1.pan_pt, pan_drv.state().1.selected_panel_index), ([0.0, 0.0], None));
    select_sheet(&mut pan_drv.state_mut().0, g1.as_str())?;
    pan_drv.run_settled();
    assert_eq!((pan_drv.state().1.pan_pt, pan_drv.state().1.selected_panel_index), ([40.0, 25.0], Some(0)));
    Ok(())
}

#[test]
fn fa_sec16_11_split_preview_focus_recorded_and_note_pinned_persists_across_sheets() -> TestRes {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "col-big", "kind": "column", "title": "Big Column", "cols": 3, "rows": 800, "auto_graph": true }),
    )?;
    let g_id = app.document().graph_sheets[0].id.as_str().to_owned();
    let mut doc = app.document().clone();
    let note = FloatingNote::new("pin-1", RectPt::new(16.0, 16.0, 160.0, 90.0), "Pinned observation");
    doc.graph_sheet_mut(&SheetId::new(&g_id)).ok_or("missing g_id")?.floating_notes.push(note);
    doc.active_sheet_id = Some(SheetId::new(&g_id));
    set_doc_and_sync(&mut app, doc);
    (app.split.enabled, app.split.primary_sheet_id, app.split.secondary_sheet_id, app.nav.welcome.open) =
        (true, Some(SheetId::new(&g_id)), Some(SheetId::new("col-big")), false);
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    assert!(has_widget(&driver, "grid.cell.0.0.0"));
    driver.click_widget_id(&format!("floating_note.{g_id}.pin-1.pin"))?;
    driver.click_widget_id("split.close")?;
    select_sheet(&mut driver.state_mut().app, "col-big")?;
    driver.run_settled();
    assert!(has_widget(&driver, &format!("floating_note.{g_id}.pin-1.card")));
    Ok(())
}

#[test]
fn fa_sec16_12_leading_dock_i18n_frozen_convert_and_drag_title() -> TestRes {
    let mut app = make_sec16_xy_project()?;
    exec(&mut app, "sheet.freeze", json!({ "sheet_id": "ds-xy" }))?;
    assert_eq!(app.set_locale("de"), "de");
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    // R27.4: Navigator creation bottom row nav.new.data is removed; check localized Graphs header button instead.
    assert!(driver.frame_meta().find_by_widget_id("nav.new.data").is_none());
    let new_graph = widget_label(&driver, "nav.new.graphs")?;
    assert!(new_graph == tr("de", "menu.insert.new_graph") && !new_graph.contains("New Graph"));
    rclick_wid(&mut driver, "nav.sheet.ds-xy")?;
    for (wid, key) in [("nav.ctx.convert_archetype", "cmd.ui.table.convertArchetype.open"), ("nav.ctx.rename", "cmd.sheet.rename")] {
        let e = settled_widget(&driver, wid)?;
        assert!(!e.enabled && e.label == tr("de", key));
    }
    assert!(!tr("de", "nav.disabled_need_info").contains("Create a Data") && !tr("de", "nav.moving_prefix").contains("Moving"));
    Ok(())
}

// === 11. R10.23 Shortcuts, Vector Clipboard Bundles & R10.42 Ordinary Copy ===

fn build_r10_23_workspace() -> UiApp {
    let mut app = ShellFixture::new("R10.23 Shortcuts & Vector Copy")
        .with_xy(
            "xy-1",
            "Dose Response",
            "X",
            &[1.0, 2.0, 3.0, 4.0, 5.0],
            &[("Control", &[15.0, 20.0, 25.0, 30.0, 35.0]), ("Compound A", &[20.5, 29.0, 37.5, 46.0, 54.5])],
        )
        .with_info(
            "info-1",
            "Assay Conditions",
            &[("Temperature_C", ConstantValue::Number(25.0), Some("C"))],
            "Buffer equilibrated prior to measurement.",
        )
        .with_result("res-1", "res-1", "xy-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |rs| {
            let _ = rs.analysis.set_custom_title(Some("Descriptive Summary".into()));
        })
        .with_graph_custom("graph-1", "Dose Response Curve", "xy-1", |gs| {
            (gs.initialized, gs.spec.kind, gs.spec.title, gs.spec.x_axis.title, gs.spec.y_axis.title) =
                (true, GraphKind::Xy, "Dose Response Curve".into(), "Concentration (uM)".into(), "Response (%)".into());
        })
        .with_layout("layout-1", "Composite Figure 1", composite_layout_spec())
        .with_doc_mut(|d| {
            if let Some(ds) = d.data_sheet_mut(&SheetId::from("xy-1")) {
                ds.info_sheet_id = Some(SheetId::from("info-1"));
            }
        })
        .select_in_navigator("xy-1")
        .into_app();
    (app.nav.welcome.open, app.egui_views.launcher_open) = (false, false);
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    app
}

fn cell_y0_value(app: &UiApp) -> Option<f64> {
    app.document().data_sheet(&SheetId::from("xy-1")).and_then(|ds| cell_number(ds, 0, 0))
}

fn assert_valid_vector_bundle(bundle: &ClipboardBundle, label: &str) -> TestRes {
    ensure(
        bundle.pdf_bytes.starts_with(b"%PDF-1.7") && bundle.pdf_bytes.windows(5).any(|w| w == b"%%EOF") && bundle.pdf_bytes.len() > 256,
        format!("{label}: invalid PDF"),
    )?;
    let has_geom = ["<path", "<rect", "<line", "<text"].iter().any(|t| bundle.svg.contains(t));
    ensure(bundle.svg.contains("<svg") && bundle.svg.contains("</svg>") && has_geom, format!("{label}: invalid SVG"))?;
    ensure(!bundle.html.is_empty(), format!("{label}: empty HTML"))?;
    ensure(bundle.png_bytes.starts_with(PNG_SIGNATURE) && bundle.png_bytes.len() > 256, format!("{label}: invalid PNG"))?;
    ensure(bundle.emf_bytes.as_ref().is_none_or(|emf| emf.len() >= 88), format!("{label}: tiny EMF"))
}

#[derive(Debug, Default)]
struct CustomBundleCaptureAdapter {
    captured: RwLock<Vec<ClipboardBundle>>,
}

impl CustomBundleCaptureAdapter {
    fn ok(detail: &str) -> Result<OsAdapterStatus, String> {
        Ok(OsAdapterStatus {
            available: true,
            availability: OsAdapterAvailability::Submitted,
            backend: "custom-test-stub".into(),
            detail: detail.into(),
            text: None,
            job_id: None,
        })
    }
}

impl PlatformClipboardAdapter for CustomBundleCaptureAdapter {
    fn write_text(&self, _text: &str) -> Result<OsAdapterStatus, curvebook_ui_egui::UiError> {
        Self::ok("text captured").map_err(curvebook_ui_egui::UiError::Clipboard)
    }
    fn write_bundle(&self, bundle: &ClipboardBundle) -> Result<OsAdapterStatus, curvebook_ui_egui::UiError> {
        err_s(self.captured.write_or_recover()).map_err(curvebook_ui_egui::UiError::Clipboard)?.push(bundle.clone());
        Self::ok("bundle captured").map_err(curvebook_ui_egui::UiError::Clipboard)
    }
}

#[test]
fn r10_23_undo_redo_shortcuts_cmd_and_ctrl_human_path() -> TestRes {
    let mut h = EguiWfHarness::from_app(build_r10_23_workspace(), default_viewport());
    assert_zero_shortcut_compliance(&mut h)?;
    assert!((cell_y0_value(h.app()).ok_or("missing (0,0,0)")? - 15.0).abs() < 1e-9 && h.app().document().data_sheets.len() == 1);
    let initial_png = h.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
    h.type_replace_cell("grid.cell.0.0.0", "87.5")?;
    assert_eq!(cell_y0_value(h.app()), Some(87.5));
    let edited_png = h.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
    assert_ne!(edited_png, initial_png);
    h.click("menu.insert")?;
    h.click("menu.sheet.duplicate")?;
    assert_eq!(h.app().document().data_sheets.len(), 2);
    for (base_mod, check_png) in [(Modifiers::COMMAND, true), (Modifiers::CTRL, false)] {
        h.driver.press_egui_key(Key::Z, base_mod);
        assert_eq!((h.app().document().data_sheets.len(), cell_y0_value(h.app())), (1, Some(87.5)));
        h.driver.press_egui_key(Key::Z, base_mod);
        assert_eq!(cell_y0_value(h.app()), Some(15.0));
        if check_png {
            assert_ne!(h.screenshot_png(ScreenshotRegionTarget::FullWindow)?, edited_png);
        }
        h.driver.press_egui_key(Key::Z, base_mod | Modifiers::SHIFT);
        assert_eq!(cell_y0_value(h.app()), Some(87.5));
        h.driver.press_egui_key(Key::Z, base_mod | Modifiers::SHIFT);
        assert_eq!(h.app().document().data_sheets.len(), 2);
    }
    assert_zero_shortcut_compliance(&mut h)?;
    assert_input_to_paint_budget(&h, 50.0)
}

#[test]
fn r10_23_pane_toggle_shortcuts_navigator_inspector_family_human_path() -> TestRes {
    let mut h = EguiWfHarness::from_app(build_r10_23_workspace(), ViewportMetrics::new(1440.0, 900.0, 1.0));
    h.select_nav_kind_filter("nav.chip.graphs")?;
    h.click("nav.sheet.graph-1")?;
    assert!(active_id(h.app()) == Some("graph-1") && has_widget(&h.driver, "nav.search_input"));
    assert!(h.driver.frame_meta().entries.iter().any(|e| e.widget_id.starts_with("inspector.")));
    let (cmd_s, ctrl_s) = (Modifiers::COMMAND | Modifiers::SHIFT, Modifiers::CTRL | Modifiers::SHIFT);
    let open_png = h.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
    h.driver.press_egui_key(Key::B, Modifiers::COMMAND);
    assert!(
        h.driver.state().views.leading_collapsed_rail
            && !has_widget(&h.driver, "nav.search_input")
            && h.screenshot_png(ScreenshotRegionTarget::FullWindow)? != open_png
    );
    h.driver.press_egui_key(Key::B, Modifiers::CTRL);
    assert!(!h.driver.state().views.leading_collapsed_rail && has_widget(&h.driver, "nav.search_input"));
    h.driver.press_egui_key(Key::I, cmd_s);
    assert!(h.driver.state().views.trailing_collapsed_rail && h.screenshot_png(ScreenshotRegionTarget::FullWindow)? != open_png);
    h.driver.press_egui_key(Key::I, ctrl_s);
    assert!(!h.driver.state().views.trailing_collapsed_rail && !h.app().family_open);
    h.driver.press_egui_key(Key::L, cmd_s);
    assert!(h.app().family_open);
    h.driver.press_egui_key(Key::L, ctrl_s);
    assert!(!h.app().family_open);
    assert_eq!(h.app_mut().set_locale("ar"), "ar");
    h.driver.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.5));
    for (nav_mods, insp_mods, lbl) in [(Modifiers::COMMAND, cmd_s, "ar closed panes 1.5x"), (Modifiers::CTRL, ctrl_s, "ar restored panes 1.5x")] {
        h.driver.press_egui_key(Key::B, nav_mods);
        h.driver.press_egui_key(Key::I, insp_mods);
        h.assert_parity_and_layout(lbl)?;
    }
    assert_input_to_paint_budget(&h, 50.0)
}

#[test]
fn r10_23_graph_and_layout_cmd_ctrl_c_vector_clipboard_bundle_human_path() -> TestRes {
    let mut app = build_r10_23_workspace();
    let clip_stub = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(clip_stub.clone());
    let mut h = EguiWfHarness::from_app(app, default_viewport());
    h.select_nav_kind_filter("nav.chip.graphs")?;
    h.click("nav.sheet.graph-1")?;
    assert_eq!(active_id(h.app()), Some("graph-1"));
    let graph_png = h.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
    h.driver.press_egui_key(Key::C, Modifiers::COMMAND);
    h.driver.press_egui_key(Key::C, Modifiers::CTRL);
    let g_bundles = clip_stub.captured_bundles();
    assert_eq!(g_bundles.len(), 2);
    assert_valid_vector_bundle(&g_bundles[0], "GraphSheet Cmd+C")?;
    assert_eq!((&g_bundles[1].pdf_bytes, &g_bundles[1].svg), (&g_bundles[0].pdf_bytes, &g_bundles[0].svg));
    h.select_nav_kind_filter("nav.chip.layouts")?;
    h.click("nav.sheet.layout-1")?;
    assert!(active_id(h.app()) == Some("layout-1") && h.screenshot_png(ScreenshotRegionTarget::FullWindow)? != graph_png);
    h.driver.press_egui_key(Key::C, Modifiers::COMMAND);
    h.driver.press_egui_key(Key::C, Modifiers::CTRL);
    let all = clip_stub.captured_bundles();
    assert_eq!(all.len(), 4);
    assert_valid_vector_bundle(&all[2], "LayoutSheet Cmd+C")?;
    assert!(
        all[2].pdf_bytes != g_bundles[0].pdf_bytes
            && all[2].svg != g_bundles[0].svg
            && all[2].svg.contains("Composite publication figure panel")
            && all[3].pdf_bytes == all[2].pdf_bytes
    );
    let custom = Arc::new(CustomBundleCaptureAdapter::default());
    let mut custom_app = build_r10_23_workspace();
    custom_app.set_clipboard_adapter(Arc::clone(&custom) as Arc<dyn PlatformClipboardAdapter>);
    let mut ch = EguiWfHarness::from_app(custom_app, ViewportMetrics::new(1280.0, 800.0, 2.0));
    ch.select_nav_kind_filter("nav.chip.layouts")?;
    ch.click("nav.sheet.layout-1")?;
    ch.driver.press_egui_key(Key::C, Modifiers::COMMAND);
    let cap = err_s(custom.captured.read_or_recover())?;
    assert_eq!((cap.len(), cap[0].dpi), (1, 300));
    assert_valid_vector_bundle(&cap[0], "HiDPI 2.0x LayoutSheet Cmd+C")?;
    assert_eq!(ch.app().interaction.last_clipboard_text, None);
    drop(cap);
    assert_input_to_paint_budget(&h, 50.0)
}

#[test]
fn r10_23_language_picker_marks_non_english_locales_as_draft_human_path() -> TestRes {
    let mut h = EguiWfHarness::from_app(build_r10_23_workspace(), default_viewport());
    let initial_png = h.screenshot_png(ScreenshotRegionTarget::FullWindow)?;
    let open_lang_menu = |h: &mut EguiWfHarness| -> TestRes {
        h.click("menu.view")?;
        h.driver.hover_at(h.widget_center("menu.ui.locale.set")?)
    };
    open_lang_menu(&mut h)?;
    let seen_labels = scan_locale_picker_labels(&mut h.driver)?;
    assert_eq!(
        (seen_labels.len(), seen_labels.get(&0).map(String::as_str), is_draft_translation_locale("en")),
        (BETA_ACTIVE_LOCALES.len(), Some("English (en)"), false)
    );
    for &deferred in LOCALES.iter().filter(|loc| !BETA_ACTIVE_LOCALES.contains(loc)) {
        assert!(
            !seen_labels.values().any(|lbl| lbl == &locale_picker_label(deferred)),
            "deferred locale `{deferred}` must not appear in the Beta picker"
        );
    }
    for (idx, &loc) in BETA_ACTIVE_LOCALES.iter().enumerate().skip(1) {
        let suffix = if is_draft_translation_locale(loc) { " [Draft]" } else { "" };
        let expected = format!("{} ({loc}){suffix}", locale_display_name(loc));
        assert!(locale_picker_label(loc) == expected && seen_labels.get(&idx) == Some(&expected));
    }
    let (last_idx, &last_loc) = BETA_ACTIVE_LOCALES.iter().enumerate().next_back().ok_or("empty BETA_ACTIVE_LOCALES")?;
    h.click(&format!("popup.menu.ui.locale.set.opt.{last_idx}"))?;
    assert!(h.app().locale == last_loc && h.screenshot_png(ScreenshotRegionTarget::FullWindow)? != initial_png);
    open_lang_menu(&mut h)?;
    for _ in 0..=4 {
        if has_widget(&h.driver, "popup.menu.ui.locale.set.opt.0") {
            break;
        }
        let pos = h.widget_center("popup.menu.ui.locale.set")?;
        h.driver.wheel_at(pos, egui::vec2(0.0, 200.0))?;
    }
    h.click("popup.menu.ui.locale.set.opt.0")?;
    assert_eq!(h.app().locale, "en");
    assert_input_to_paint_budget(&h, 50.0)
}

#[test]
fn r10_42_ordinary_copy_uses_slide_bundle_and_retires_copy_for_slides() -> TestRes {
    let alias_spec = UI_COMMANDS.iter().find(|c| c.id == "ui.clipboard.copyForSlides").ok_or("missing ui.clipboard.copyForSlides alias")?;
    assert!(alias_spec.shortcut.is_empty());
    let mut app = build_r10_23_workspace();
    let desc = json!({ "source_sheet_id": "xy-1", "kind": { "DescriptiveStats": { "aggregation": "PerSubcolumn", "custom_upper_percentile": null, "run_normality_battery": false, "hypothetical_value": null } } });
    let rs_id = exec(&mut app, "analysis.run", desc)?.payload["sheet_id"].as_str().ok_or("missing result sheet_id")?.to_owned();
    let clip_stub = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(clip_stub.clone());
    let mut h = EguiWfHarness::from_app(app, default_viewport());
    h.select_nav_kind_filter("nav.chip.graphs")?;
    h.click("nav.sheet.graph-1")?;
    assert_input_to_paint_budget(&h, 50.0)?;
    h.driver.press_egui_key(Key::C, Modifiers::COMMAND);
    h.driver.press_egui_key(Key::C, Modifiers::CTRL);
    let bundles = clip_stub.captured_bundles();
    assert_eq!((bundles.len(), bundles[0].dpi), (2, 300));
    assert!(bundles[0].tiff_bytes.as_deref().is_some_and(|b| b.starts_with(b"II*\0")));
    assert!(bundles[0].html.contains("<img src=\"data:image/png;base64,") && !bundles[0].html.contains("<svg "));
    assert_valid_vector_bundle(&bundles[0], "GraphSheet ordinary Cmd+C")?;
    assert!(h.app().interaction.last_clipboard_text.is_none() && clip_stub.captured_texts().is_empty());
    for (chip, sheet, copy_wid, retired_wid) in [
        (None, None, "canvas.graph_ctx.copy_image", "canvas.graph_ctx.copy_for_slides"),
        (Some("nav.chip.layouts"), Some("nav.sheet.layout-1"), "canvas.layout_ctx.copy_image", "canvas.layout_ctx.copy_for_slides"),
    ] {
        if let (Some(c), Some(s)) = (chip, sheet) {
            h.select_nav_kind_filter(c)?;
            h.click(s)?;
        }
        rclick_wid(&mut h.driver, "canvas.viewport")?;
        assert!(!has_widget(&h.driver, retired_wid));
        h.click(copy_wid)?;
    }
    let bctx = clip_stub.captured_bundles();
    assert_eq!((bctx.len(), bctx[3].dpi), (4, 300));
    assert!(bctx[3].tiff_bytes.as_deref().is_some_and(|b| b.starts_with(b"II*\0")));
    assert!(
        bctx[3].html.contains("<img src=\"data:image/png;base64,")
            && bctx[3].svg.contains("Composite publication figure panel")
            && h.app().interaction.last_clipboard_text.is_none()
    );
    h.select_nav_kind_filter("nav.chip.data")?;
    h.click("nav.sheet.xy-1")?;
    h.click("grid.cell.0.0.0")?;
    h.driver.press_egui_key(Key::C, Modifiers::COMMAND);
    let data_text = clip_stub.last_text().ok_or("expected DataSheet TSV copy")?;
    assert!(!data_text.trim().is_empty() && !data_text.contains("<svg"));
    h.select_nav_kind_filter("nav.chip.results")?;
    h.click(&format!("nav.sheet.{rs_id}"))?;
    h.driver.press_egui_key(Key::C, Modifiers::COMMAND);
    let result_text = clip_stub.last_text().ok_or("expected ResultSheet TSV copy")?;
    assert!(result_text != data_text && !result_text.contains("<svg"));
    let mut direct_app = build_r10_23_workspace();
    let direct_clip = Arc::new(StubPlatformClipboardAdapter::new());
    direct_app.set_clipboard_adapter(direct_clip.clone());
    let alias_res = err_s(dispatch_ui_command(&mut direct_app, "ui.clipboard.copyForSlides", &json!({ "sheet_id": "graph-1", "dpi": 150 })))?
        .ok_or("missing copyForSlides alias")?;
    let got = (
        alias_res.get("sheet_id").and_then(Value::as_str),
        alias_res.get("dpi").and_then(Value::as_u64),
        alias_res.get("deprecated_alias_for").and_then(Value::as_str),
        direct_clip.captured_bundles().last().map(|b| b.dpi),
    );
    assert_eq!(got, (Some("graph-1"), Some(150), Some("edit.copy"), Some(150)));
    Ok(())
}

#[test]
fn r29_8_compact_tooltips_width_single_line_and_never_cover_header() -> TestRes {
    let mut app = build_r10_23_workspace();
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::from("xy-1"));
    app.split.secondary_sheet_id = Some(SheetId::from("graph-1"));
    app.sync_views();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 800.0, 1.0));

    // Helper: bounding rect of the rendered floating tooltip card containing `needle` text (`y >= min_y`).
    let tooltip_card_rect = |d: &EguiHumanPathDriver<'_, ShellTestState>, needle: &str, min_y: f32| -> Option<egui::Rect> {
        let mut hit_pt = None;
        let mut hit_clip = egui::Rect::NOTHING;
        fn find_text(shape: &egui::Shape, needle: &str, min_y: f32, out: &mut Option<egui::Pos2>) {
            match shape {
                egui::Shape::Text(t) if t.pos.y >= min_y && t.galley.text().contains(needle) => *out = Some(t.pos),
                egui::Shape::Vec(v) => v.iter().for_each(|s| find_text(s, needle, min_y, out)),
                _ => {}
            }
        }
        for cs in d.clipped_shapes().iter().rev() {
            find_text(&cs.shape, needle, min_y, &mut hit_pt);
            if hit_pt.is_some() {
                hit_clip = cs.clip_rect;
                break;
            }
        }
        let pt = hit_pt?;
        let mut best: Option<egui::Rect> = None;
        fn find_rect(shape: &egui::Shape, pt: egui::Pos2, min_y: f32, best: &mut Option<egui::Rect>) {
            match shape {
                egui::Shape::Rect(r)
                    if r.fill != egui::Color32::TRANSPARENT
                        && r.rect.top() >= min_y - 12.0
                        && r.rect.contains(pt)
                        && r.rect.height() < 160.0
                        && r.rect.width() >= 20.0 =>
                {
                    if best.is_none_or(|b| r.rect.area() < b.area()) {
                        *best = Some(r.rect);
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| find_rect(s, pt, min_y, best)),
                _ => {}
            }
        }
        for cs in d.clipped_shapes().iter().filter(|c| c.clip_rect == hit_clip) {
            find_rect(&cs.shape, pt, min_y, &mut best);
        }
        best
    };

    // 1. Icon-only toolbar button shows compact card <= 280 pt wide.
    let cmd_rect = driver.frame_meta().find_by_widget_id("toolbar.command_palette").ok_or("missing toolbar.command_palette")?.clipped_rect;
    driver.hover_widget_id("toolbar.command_palette")?;
    let pal_tips = driver.visible_tooltip_texts();
    assert!(!pal_tips.is_empty());
    let pal_card = tooltip_card_rect(&driver, &pal_tips[0], cmd_rect.bottom() - 2.0).ok_or("missing command_palette tooltip card")?;
    assert!(pal_card.width() <= 280.5, "tooltip width exceeded 280 pt: {pal_card:?}");

    // 2. Hovering a control inside a split-pane header anchors tooltip strictly below its 32 pt header rect.
    let hdr_rect = driver.frame_meta().find_by_widget_id("split.header.primary").ok_or("missing split.header.primary")?.clipped_rect;
    assert!((hdr_rect.height() - 32.0).abs() <= 0.1);
    driver.hover_widget_id("split.header.archetype.primary")?;
    let arch_tips = driver.visible_tooltip_texts();
    assert!(!arch_tips.is_empty(), "expected archetype badge tooltip on pane header");
    let arch_card = tooltip_card_rect(&driver, &arch_tips[0], hdr_rect.bottom() - 2.0).ok_or("missing header archetype tooltip card")?;
    assert!(arch_card.width() <= 280.5, "header tooltip exceeded 280 pt: {arch_card:?}");
    assert!(arch_card.top() >= hdr_rect.bottom() - 0.5, "tooltip {arch_card:?} covered pane header {hdr_rect:?}");
    Ok(())
}

#[test]
fn r29_9_action_strip_fixed_height_all_contexts_windows_linux_and_hidpi() -> TestRes {
    use curvebook_ui_egui::egui_shell::ActionRank;
    use curvebook_ui_egui::menus::default_command_action_rank;

    assert_eq!(default_command_action_rank("ui.export.figure.open"), ActionRank::Primary);
    assert_eq!(default_command_action_rank("ui.changeGraphType.open"), ActionRank::Secondary);
    assert_eq!(default_command_action_rank("ui.layout.composer.open"), ActionRank::Secondary);

    for &host_menu in &[false, true] {
        let state = TopChromeHarnessState::new("en", host_menu);
        let mut driver = make_top_driver(state, ViewportMetrics::new(1440.0, 600.0, 1.0), "en");
        driver.run_settled();

        let mut recorded_t2_heights = Vec::new();
        let mut check_ctx = |drv: &mut EguiHumanPathDriver<'_, TopChromeHarnessState>, label: &str| -> TestRes {
            drv.run_settled();
            assert_tier_heights(drv, host_menu, label)?;
            let rep = drv.state().last_report.as_ref().ok_or("missing report")?;
            let t2 = rep.tier2_rect_pt.ok_or("missing tier2_rect_pt")?;
            let t1 = rep.tier1_rect_pt.ok_or("missing tier1_rect_pt")?;
            recorded_t2_heights.push((label.to_owned(), t2.height()));
            let _ = t1;
            for wid in [
                "toolbar.brand_mark",
                "toolbar.home",
                "toolbar.new",
                "toolbar.undo",
                "toolbar.redo",
                "toolbar.command_palette",
                "toolbar.pane_navigator",
                "toolbar.pane_inspector",
                "toolbar.split",
                "toolbar.pane_family",
            ] {
                let r = settled_widget(drv, wid)?.clipped_rect;
                assert!(r.top() >= t2.top() - 0.5 && r.bottom() <= t2.bottom() + 0.5, "{label}: anchor `{wid}` {r:?} outside tier2 {t2:?}");
            }
            for e in &drv.frame_meta().entries {
                if e.widget_id.starts_with("toolbar.") {
                    assert!(!e.ellipsized, "{label}: `{}` ellipsized: {:?}", e.widget_id, e.full_label);
                }
            }
            Ok(())
        };

        // 1. Empty workspace
        check_ctx(&mut driver, "empty")?;

        // 2. DataSheet (XY)
        seed_xy_graph(driver.state_mut(), "ds-r29", "gs-r29", 6)?;
        for row in 0..4 {
            exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": "ds-r29", "row": row, "col": 0, "value": 10.0 + row as f64 }))?;
            exec(
                &mut driver.state_mut().app,
                "table.setCell",
                json!({ "sheet_id": "ds-r29", "row": row, "col": 1, "value": 20.0 + row as f64 * 2.0 }),
            )?;
        }
        check_ctx(&mut driver, "data")?;

        // 3. ResultSheet
        let rs_out = exec(&mut driver.state_mut().app, "analysis.run", json!({ "source_sheet_id": "ds-r29", "kind": "descriptive" }))?;
        let rs_id = rs_out.payload["sheet_id"].as_str().ok_or("missing result sheet_id")?.to_owned();
        select_sheet(&mut driver.state_mut().app, &rs_id)?;
        check_ctx(&mut driver, "result")?;

        // 4. GraphSheet (primary Export Figure, secondary Graph Type)
        select_sheet(&mut driver.state_mut().app, "gs-r29")?;
        check_ctx(&mut driver, "graph")?;
        let export_rect = settled_widget(&driver, "toolbar.export_figure")?.clipped_rect;
        let gtype_rect = settled_widget(&driver, "toolbar.graph_type")?.clipped_rect;
        assert_eq!(export_rect.size(), Vec2::splat(36.0));
        assert_eq!(gtype_rect.size(), export_rect.size());
        let has_resting_bg_in = |drv: &EguiHumanPathDriver<'_, TopChromeHarnessState>, rect: egui::Rect| -> bool {
            fn walk(s: &egui::Shape, rect: egui::Rect) -> bool {
                match s {
                    egui::Shape::Rect(r)
                        if r.fill != egui::Color32::TRANSPARENT
                            && r.rect.intersects(rect)
                            && (r.rect.center() - rect.center()).length() <= 4.0
                            && (r.rect.width() - rect.width()).abs() <= 4.0 =>
                    {
                        true
                    }
                    egui::Shape::Vec(v) => v.iter().any(|c| walk(c, rect)),
                    _ => false,
                }
            }
            drv.clipped_shapes().iter().any(|cs| walk(&cs.shape, rect))
        };
        assert!(!has_resting_bg_in(&driver, export_rect), "GraphSheet `toolbar.export_figure` must not paint a resting hero background fill");
        assert!(!has_resting_bg_in(&driver, gtype_rect), "GraphSheet `toolbar.graph_type` must remain non-primary until R29.13");

        // 5. InfoSheet
        if let Some(info_id) = driver.state().app.document().info_sheets.first().map(|s| s.id.as_str().to_owned()) {
            select_sheet(&mut driver.state_mut().app, &info_id)?;
            check_ctx(&mut driver, "info")?;
        }

        // 6. LayoutSheet (landmark Export Figure without resting background, non-primary Page Layout Composer)
        exec_all(
            &mut driver.state_mut().app,
            &[("layout.create", json!({ "sheet_id": "ls-r29", "title": "Fig 1" })), ("sheet.select", json!({ "sheet_id": "ls-r29" }))],
        )?;
        check_ctx(&mut driver, "layout")?;
        let lay_export = settled_widget(&driver, "toolbar.export_figure")?.clipped_rect;
        let lay_comp = settled_widget(&driver, "toolbar.layout_composer")?.clipped_rect;
        assert!(!has_resting_bg_in(&driver, lay_export), "LayoutSheet `toolbar.export_figure` must not paint a resting hero background fill");
        assert!(!has_resting_bg_in(&driver, lay_comp), "LayoutSheet `toolbar.layout_composer` must be non-primary");

        // 7. Split view
        driver.state_mut().app.split.enabled = true;
        driver.state_mut().app.split.primary_sheet_id = Some(SheetId::from("ds-r29"));
        driver.state_mut().app.split.secondary_sheet_id = Some(SheetId::from("gs-r29"));
        driver.state_mut().app.sync_views();
        check_ctx(&mut driver, "split")?;

        // V4.8: every context produces the same two-row band height.
        let first_h = recorded_t2_heights[0].1;
        for (lbl, h) in &recorded_t2_heights {
            assert!((h - first_h).abs() <= 0.1, "host_menu={host_menu}: context `{lbl}` height {h} != {first_h}");
        }

        // The two-row grid and its tooltips stay consistent as the window narrows.
        driver.state_mut().app.split.enabled = false;
        select_sheet(&mut driver.state_mut().app, "gs-r29")?;
        driver.set_viewport(ViewportMetrics::new(1024.0, 640.0, 1.0));
        driver.run_settled();
        assert_tier_heights(&driver, host_menu, "narrow_graph")?;
        assert_eq!(settled_widget(&driver, "toolbar.export_figure")?.clipped_rect.size(), Vec2::splat(36.0));
        driver.hover_widget_id("toolbar.export_figure")?;
        assert!(!driver.visible_tooltip_texts().is_empty(), "icon-only toolbar action must expose a tooltip");

        for (vw, vh, scale) in [(1440.0, 800.0, 2.0), (640.0, 420.0, 2.0)] {
            driver.set_viewport(ViewportMetrics::new(vw, vh, scale));
            driver.run_settled();
            for e in &driver.frame_meta().entries {
                if e.widget_id.starts_with("toolbar.") {
                    assert!(!e.ellipsized, "{vw}x{vh}@{scale}: `{}` ellipsized", e.widget_id);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn r29_9_info_format_icon_only_ghost_buttons_and_tooltips() -> TestRes {
    let mut app = build_r10_23_workspace();
    let info_id = app.document().info_sheets.first().map(|s| s.id.as_str().to_owned()).ok_or("missing default InfoSheet")?;
    select_sheet(&mut app, &info_id)?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 800.0, 1.0));
    let fmt_ids = ["info.format.heading", "info.format.bold", "info.format.italic", "info.format.mono", "info.format.bullet", "info.format.numbered"];
    for wid in fmt_ids {
        let entry = settled_widget(&driver, wid)?;
        assert!(entry.enabled, "{wid} should be enabled in Edit mode");
        assert!(entry.clipped_rect.width() <= 32.0, "{wid} should be icon-only compact button, got {:?}", entry.clipped_rect);
        driver.hover_widget_id(wid)?;
        assert!(!driver.visible_tooltip_texts().is_empty(), "{wid} should show tooltip in Edit mode");
    }
    driver.click_widget_id("info.notes.preview_toggle")?;
    for wid in fmt_ids {
        let entry = settled_widget(&driver, wid)?;
        assert!(!entry.enabled, "{wid} should be disabled in Preview mode");
        driver.hover_widget_id(wid)?;
        let tips = driver.visible_tooltip_texts();
        assert!(tips.iter().any(|t| t.contains("Edit mode")), "{wid} disabled tooltip should explain Edit mode: {tips:?}");
    }
    Ok(())
}

#[test]
fn r29_12_macos_top_strip_anchors_centered_title_dirty_slot_fullscreen_and_drag_zoom() -> TestRes {
    use curvebook_platform::MacosTitlebarDoubleClickAction;

    // 1. Cross-size / HiDPI / German §9.4 layout parity with the native menu bar.
    let state = TopChromeHarnessState::new("en", true);
    let mut driver = make_top_driver(state, ViewportMetrics::new(1280.0, 800.0, 1.0), "en");
    driver.run_settled();

    assert_clean_parity(&driver, "macos_top_strip 1280x800")?;
    assert_tier_heights(&driver, true, "macos_top_strip 1280x800")?;
    let rep = driver.state().last_report.as_ref().ok_or("missing report")?;
    let t1 = rep.tier1_rect_pt.ok_or("missing tier1_rect_pt")?;
    let t2 = rep.tier2_rect_pt.ok_or("missing tier2_rect_pt")?;
    assert!((t1.height() - 38.0).abs() <= 0.1 && (t2.height() - 114.0).abs() <= 0.1);
    assert!(!driver.frame_meta().entries.iter().any(|e| e.widget_id.starts_with("menu.")));

    // Home (`toolbar.brand_mark` + `toolbar.home`), New, Undo, Redo, Pane, and Search all live in the Tier-2 captioned band (`V3.7`).
    let brand_btn = settled_widget(&driver, "toolbar.brand_mark")?.clipped_rect;
    let home = settled_widget(&driver, "toolbar.home")?.clipped_rect;
    let new_btn = settled_widget(&driver, "toolbar.new")?.clipped_rect;
    let undo_btn = settled_widget(&driver, "toolbar.undo")?.clipped_rect;
    let redo_btn = settled_widget(&driver, "toolbar.redo")?.clipped_rect;
    let search_btn = settled_widget(&driver, "toolbar.command_palette")?.clipped_rect;
    let split_btn = settled_widget(&driver, "toolbar.split")?.clipped_rect;
    assert!(!has_widget(&driver, "toolbar.search_input"), "inline search bar must be removed from macOS top strip");
    for r in [brand_btn, home, new_btn, undo_btn, redo_btn, split_btn, search_btn] {
        assert!(r.top() >= t2.top() - 0.5 && r.bottom() <= t2.bottom() + 0.5, "band action {r:?} outside band {t2:?}");
    }

    // Centered document title exposes AccessKit Role::TitleBar and reserved `•` dirty slot (V4.12).
    let title_clean = settled_widget(&driver, "toolbar.project_title")?.clone();
    assert_eq!(title_clean.role, "titlebar");
    assert!((title_clean.clipped_rect.center().x - 640.0).abs() <= 8.0, "title not centered: {:?}", title_clean.clipped_rect);
    assert!(!title_clean.label.contains('•'));
    let ak_tree = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
    let ak_title_node = ak_tree.nodes.iter().find(|(id, _)| *id == title_clean.accesskit_id).map(|(_, n)| n).ok_or("missing title AccessKit node")?;
    assert_eq!(ak_title_node.role(), egui::accesskit::Role::TitleBar);

    let clean_anchors: Vec<egui::Rect> =
        ["toolbar.home", "toolbar.command_palette"].iter().map(|id| settled_widget(&driver, id).map(|e| e.clipped_rect)).collect::<Result<_, _>>()?;

    // Mark project dirty -> `•` appears in the reserved slot without shifting title rect or any neighbour (V4.12).
    seed_xy_graph(driver.state_mut(), "ds-mac", "gs-mac", 6)?;
    driver.run_settled();
    let title_dirty = settled_widget(&driver, "toolbar.project_title")?.clone();
    assert!(title_dirty.label.ends_with("•"), "expected dirty bullet in `{}`", title_dirty.label);
    assert!(
        (title_dirty.clipped_rect.min.x - title_clean.clipped_rect.min.x).abs() <= 0.1
            && (title_dirty.clipped_rect.max.x - title_clean.clipped_rect.max.x).abs() <= 0.1,
        "V4.12 jump: clean={:?} dirty={:?}",
        title_clean.clipped_rect,
        title_dirty.clipped_rect
    );
    for (idx, wid) in ["toolbar.home", "toolbar.command_palette"].iter().enumerate() {
        let r = settled_widget(&driver, wid)?.clipped_rect;
        assert!((r.min.x - clean_anchors[idx].min.x).abs() <= 0.1, "V4.12 neighbor `{wid}` shifted: {:?} vs {:?}", clean_anchors[idx], r);
    }

    // Window sizes & scales: 1440x600, 960x640, 640x420 @ 1.0x and 2.0x.
    for (vw, vh, scale) in [(1440.0, 600.0, 1.0), (960.0, 640.0, 1.0), (640.0, 420.0, 1.0), (1440.0, 600.0, 2.0), (640.0, 420.0, 2.0)] {
        driver.set_viewport(ViewportMetrics::new(vw, vh, scale));
        driver.run_settled();
        assert_clean_parity(&driver, &format!("macos_top_strip {vw}x{vh}@{scale}"))?;
        assert_tier_heights(&driver, true, &format!("macos_top_strip {vw}x{vh}@{scale}"))?;
        let expected_pane = if vh < 560.0 || vw < 1280.0 { "toolbar.group.pane" } else { "toolbar.split" };
        assert_present(&driver, &["toolbar.home", "toolbar.command_palette", expected_pane], "macos");
    }

    // 2. Fullscreen drops the traffic-light inset; empty strip area drags & double-clicks cleanly.
    let mut fs_app = UiApp::new();
    fs_app.host_draws_menu_bar = true;
    let fs_ctx = egui::Context::default();
    fs_ctx.set_fonts(build_driver_font_definitions());
    let run_strip_frame =
        |ctx: &egui::Context, app: &mut UiApp, fullscreen: bool, maximized: bool, time_s: f64, events: Vec<egui::Event>| -> egui::FullOutput {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                time: Some(time_s),
                events,
                ..Default::default()
            };
            if let Some(vp) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
                vp.fullscreen = Some(fullscreen);
                vp.maximized = Some(maximized);
            }
            let mut views = std::mem::take(&mut app.egui_views);
            let mut meta = FrameInspectMeta::new();
            let mut intents = PendingUiIntents::new();
            let mut out = ctx.run_ui(raw, |ui| {
                let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
            });
            out.textures_delta.clear();
            app.egui_views = views;
            out
        };

    let mut t = 0.0_f64;
    let mut step_t = |dt: f64| {
        t += dt;
        t
    };

    // A long title clamps to the leading edge of the title zone: windowed clears traffic lights, fullscreen drops the inset.
    let mut fs_title_app = UiApp::new();
    fs_title_app.host_draws_menu_bar = true;
    fs_title_app.session_mut().set_file_path(
        Some(std::path::PathBuf::from(format!(
            "VeryLongExperimentProjectTitleForMacosFullscreenTrafficLightInsetVerification_{}.curvebook",
            "ReplicateCohortAnalysis_".repeat(12)
        ))),
        true,
    );
    let _ = run_strip_frame(&fs_ctx, &mut fs_title_app, false, false, step_t(0.05), Vec::new());
    let out_win = run_strip_frame(&fs_ctx, &mut fs_title_app, false, false, step_t(0.05), Vec::new());
    let ak_win = out_win.platform_output.accesskit_update.as_ref().ok_or("missing windowed AccessKit update")?;
    let title_win_bounds = ak_win
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == egui::accesskit::Role::TitleBar).then(|| n.bounds()).flatten())
        .ok_or("missing TitleBar node in windowed mode")?;
    assert!(
        title_win_bounds.x0 >= f64::from(LayoutMetrics::CANONICAL.macos_traffic_lights_inset_w) - 0.5,
        "windowed title must clear traffic-light inset, got x0={}",
        title_win_bounds.x0
    );
    let _ = run_strip_frame(&fs_ctx, &mut fs_title_app, true, false, step_t(0.05), Vec::new());
    let out_fs = run_strip_frame(&fs_ctx, &mut fs_title_app, true, false, step_t(0.05), Vec::new());
    let ak_fs = out_fs.platform_output.accesskit_update.as_ref().ok_or("missing fullscreen AccessKit update")?;
    let title_fs_bounds = ak_fs
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == egui::accesskit::Role::TitleBar).then(|| n.bounds()).flatten())
        .ok_or("missing TitleBar node in fullscreen")?;
    assert!(title_fs_bounds.x0 < 24.0, "fullscreen must drop traffic-light inset, got x0={}", title_fs_bounds.x0);

    // Drag empty strip area (x=420, y=18) -> ViewportCommand::StartDrag.
    let drag_pt = egui::pos2(420.0, 18.0);
    let _ = run_strip_frame(
        &fs_ctx,
        &mut fs_app,
        false,
        false,
        step_t(1.0),
        vec![
            egui::Event::PointerMoved(drag_pt),
            egui::Event::PointerButton { pos: drag_pt, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
        ],
    );
    let drag_out = run_strip_frame(&fs_ctx, &mut fs_app, false, false, step_t(0.05), vec![egui::Event::PointerMoved(egui::pos2(440.0, 18.0))]);
    let _ = run_strip_frame(
        &fs_ctx,
        &mut fs_app,
        false,
        false,
        step_t(0.05),
        vec![egui::Event::PointerButton {
            pos: egui::pos2(440.0, 18.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    let drag_cmds = &drag_out.viewport_output.get(&egui::ViewportId::ROOT).ok_or("missing root viewport")?.commands;
    assert!(drag_cmds.contains(&egui::ViewportCommand::StartDrag), "expected StartDrag in {drag_cmds:?}");

    // Double-click empty strip area -> Maximized(true), then Maximized(false) when maximized, and Minimized(true) when Minimize preferred.
    let dbl_pt = egui::pos2(420.0, 18.0);
    let click_once = |ctx: &egui::Context, app: &mut UiApp, maximized: bool, t_s: &mut f64| -> egui::FullOutput {
        *t_s += 0.05;
        let _ = run_strip_frame(
            ctx,
            app,
            false,
            maximized,
            *t_s,
            vec![
                egui::Event::PointerMoved(dbl_pt),
                egui::Event::PointerButton { pos: dbl_pt, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            ],
        );
        *t_s += 0.02;
        run_strip_frame(
            ctx,
            app,
            false,
            maximized,
            *t_s,
            vec![egui::Event::PointerButton { pos: dbl_pt, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }],
        )
    };
    t += 1.0;
    let _ = click_once(&fs_ctx, &mut fs_app, false, &mut t);
    let dbl_max_out = click_once(&fs_ctx, &mut fs_app, false, &mut t);
    assert!(
        dbl_max_out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&egui::ViewportCommand::Maximized(true))),
        "expected double-click Zoom -> Maximized(true)"
    );
    t += 1.0;
    let _ = click_once(&fs_ctx, &mut fs_app, true, &mut t);
    let dbl_unmax_out = click_once(&fs_ctx, &mut fs_app, true, &mut t);
    assert!(
        dbl_unmax_out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&egui::ViewportCommand::Maximized(false))),
        "expected double-click Zoom when maximized -> Maximized(false)"
    );

    t += 1.0;
    fs_app.egui_views.top_chrome.titlebar_double_click_override = Some(MacosTitlebarDoubleClickAction::Minimize);
    let _ = click_once(&fs_ctx, &mut fs_app, false, &mut t);
    let dbl_min_out = click_once(&fs_ctx, &mut fs_app, false, &mut t);
    assert!(
        dbl_min_out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.commands.contains(&egui::ViewportCommand::Minimized(true))),
        "expected double-click Minimize preference -> Minimized(true)"
    );
    Ok(())
}

fn seed_r29_13_column_graph_app() -> Result<UiApp, String> {
    let mut app = build_r10_23_workspace();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-col13", "title": "Col 13", "kind": "column", "cols": 3, "rows": 4 }))?;
    for col in 0..3 {
        for row in 0..4 {
            exec(
                &mut app,
                "table.setCell",
                json!({ "sheet_id": "ds-col13", "row": row, "col": col, "value": 10.0 + (col as f64) * 3.0 + (row as f64) }),
            )?;
        }
    }
    exec(&mut app, "graph.create", json!({ "sheet_id": "gs-col13", "data_sheet_id": "ds-col13", "title": "Col 13 Graph" }))?;
    select_sheet(&mut app, "gs-col13")?;
    app.sync_views();
    Ok(app)
}

#[test]
fn r29_13_graph_sheet_gallery_responsive_degradation() -> TestRes {
    let app = seed_r29_13_column_graph_app()?;

    // 1. Wide (1440x900 & 1440x600) in English and German: full captioned band, Graph Type + Palette popovers, zero overflow.
    for (locale, vw, vh) in [("en", 1440.0, 900.0), ("de", 1440.0, 900.0), ("en", 1440.0, 600.0), ("de", 1440.0, 600.0)] {
        let driver = ShellFixture::driver_for_locale(app.clone(), locale, 1.0, vw, vh);
        assert_clean_parity(&driver, &format!("r29.13 wide {locale} {vw}x{vh}"))?;
        assert!(has_widget(&driver, "toolbar.graph_type"), "expected Graph Type popover button at {locale} {vw}x{vh}");
        assert!(has_widget(&driver, "toolbar.graph_palette"), "expected Palette button at {locale} {vw}x{vh}");
        assert!(!has_widget(&driver, "toolbar.overflow"), "expected zero toolbar overflow at {locale} {vw}x{vh}");
    }

    // 2. Across 1280x800, 960x640, and compact 640x420 (`< 560 pt`), uncollapsible `Undo`/`Analysis`/`Change`/
    //    `Search`/`Split` remain directly reachable with zero overlap/clipping and >= 28 pt targets.
    for (vw, vh, expect_compact) in [(1280.0, 800.0, false), (960.0, 640.0, false), (640.0, 420.0, true)] {
        let driver = ShellFixture::driver_for_locale(app.clone(), "en", 1.0, vw, vh);
        assert_clean_parity(&driver, &format!("r31.3 graph {vw}x{vh}"))?;
        if expect_compact {
            assert!(has_widget(&driver, "toolbar.group.change"), "expected Change dropdown in compact mode at {vw}x{vh}");
            assert!(has_widget(&driver, "toolbar.command_palette") && has_widget(&driver, "toolbar.group.pane"));
        } else {
            assert!(has_widget(&driver, "toolbar.graph_type") && has_widget(&driver, "toolbar.analyze") && has_widget(&driver, "toolbar.undo"));
            let pane_ok = if vw >= 1280.0 {
                has_widget(&driver, "toolbar.split")
            } else {
                has_widget(&driver, "toolbar.split") || has_widget(&driver, "toolbar.group.pane")
            };
            assert!(has_widget(&driver, "toolbar.command_palette") && pane_ok, "expected command_palette + split/pane at {vw}x{vh}");
        }
    }

    // 3. 1280x800 logical points at ui_scale 2.0 in German passes overlap/ellipsizing cleanly.
    let driver = ShellFixture::driver_for_locale(app, "de", 2.0, 1280.0, 800.0);
    assert_clean_parity(&driver, "r29.13 logical 1280x800 ui_scale=2.0 de")?;
    Ok(())
}

#[test]
fn graph_palette_overflow_opens_the_palette_gallery() -> TestRes {
    let app = seed_r29_13_column_graph_app()?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(360.0, 420.0, 1.0));
    driver.click_widget_id("toolbar.group.change")?;
    assert!(has_widget(&driver, "popup.toolbar.group.change"));
    driver.click_widget_id("toolbar.graph_palette")?;
    assert!(has_widget(&driver, "popup.toolbar.palette"));
    driver.click_widget_id("toolbar.palette_gallery.card.PaulTolBright")?;
    let graph = driver.state().app.document().graph_sheet(&SheetId::from("gs-col13")).ok_or("missing graph")?;
    assert_eq!(graph.spec.palette, curvebook_palette::PaletteId::PaulTolBright);
    Ok(())
}

#[test]
fn r29_13_graph_sheet_galleries_interaction_and_palette_popover() -> TestRes {
    use curvebook_doc::{GraphKind, GraphicalDataObject};
    use curvebook_palette::PaletteId;

    let app = seed_r29_13_column_graph_app()?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));

    // Graph Type opens a popover thumbnail gallery (`popup.toolbar.graph_type`), switches directly on click,
    // previews on hover, dismisses on Escape, and routes More… to Change Graph Type modal.
    driver.click_widget_id("toolbar.graph_type")?;
    assert_clean_parity(&driver, "r31.3 graph_type popover open")?;
    assert!(has_widget(&driver, "popup.toolbar.graph_type"));
    assert!(has_widget(&driver, "toolbar.graph_type.card.col.box_whisker"));
    driver.hover_widget_id("toolbar.graph_type.card.col.box_whisker")?;
    assert_eq!(driver.state().app.egui_views.top_chrome.graph_type_hover_option_id.as_deref(), Some("col.box_whisker"));
    driver.click_widget_id("toolbar.graph_type.card.col.box_whisker")?;
    assert!(!has_widget(&driver, "popup.toolbar.graph_type"), "selecting card must close Graph Type popover");
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None));
    let gs = driver.state().app.document().graph_sheet(&SheetId::from("gs-col13")).ok_or("missing gs-col13")?;
    assert!(matches!(gs.spec.series.first().map(|s| &s.gdo), Some(GraphicalDataObject::BoxAndWhisker { .. })));

    let undo_before = driver.state().app.session().undo_depth();
    driver.click_widget_id("toolbar.graph_type")?;
    driver.click_widget_id("toolbar.graph_type.card.col.box_whisker")?;
    assert_eq!(driver.state().app.session().undo_depth(), undo_before, "I3.5: re-clicking active gallery card must not push undo step");

    // Re-open Graph Type and dismiss with Escape.
    driver.click_widget_id("toolbar.graph_type")?;
    assert!(has_widget(&driver, "popup.toolbar.graph_type"));
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!has_widget(&driver, "popup.toolbar.graph_type"), "Escape must dismiss Graph Type popover");

    // Clicking More… inside Graph Type popover opens Change Graph Type modal.
    driver.click_widget_id("toolbar.graph_type")?;
    driver.click_widget_id("toolbar.graph_type.more")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ChangeGraphType { .. }));
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);

    // Palette opens Tier-2 popover gallery and switches colour scheme.
    driver.click_widget_id("toolbar.graph_palette")?;
    assert_clean_parity(&driver, "r29.13 palette popover open")?;
    assert!(has_widget(&driver, "popup.toolbar.palette"));
    assert!(has_widget(&driver, "toolbar.palette_gallery.card.PaulTolBright"));
    driver.click_widget_id("toolbar.palette_gallery.card.PaulTolBright")?;
    assert!(!has_widget(&driver, "popup.toolbar.palette"), "selecting scheme must close popover");
    let gs2 = driver.state().app.document().graph_sheet(&SheetId::from("gs-col13")).ok_or("missing gs-col13")?;
    assert_eq!(gs2.spec.palette, PaletteId::PaulTolBright);

    // Re-open Palette and dismiss with Escape.
    driver.click_widget_id("toolbar.graph_palette")?;
    assert!(has_widget(&driver, "popup.toolbar.palette"));
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!has_widget(&driver, "popup.toolbar.palette"), "Escape must dismiss Palette popover");
    assert_eq!(driver.state().app.document().graph_sheet(&SheetId::from("gs-col13")).ok_or("missing gs-col13")?.spec.kind, GraphKind::Column);
    Ok(())
}

#[test]
fn r31_3_compact_toolbar_auto_and_preferences_rollback_and_platform_delta() -> TestRes {
    let app = seed_r29_13_column_graph_app()?;

    // 1. Window height < 560 pt triggers compact one-row band (52 pt) automatically and exposes group dropdowns.
    {
        let mut driver = make_shell_driver(app.clone(), ViewportMetrics::new(1280.0, 520.0, 1.0));
        assert_clean_parity(&driver, "r31.3 auto compact 1280x520")?;
        let t2 = driver.frame_meta().entries.iter().find(|e| e.widget_id == "toolbar.group.analysis").ok_or("missing group.analysis")?;
        assert!((t2.clipped_rect.height() - 36.0).abs() <= 1.0);
        driver.click_widget_id("toolbar.group.analysis")?;
        assert!(has_widget(&driver, "popup.toolbar.group.analysis"));
    }

    // 2. Preferences -> Appearance checkbox toggles `compact_toolbar` cleanly with OK commit and Cancel rollback.
    {
        let mut driver = make_shell_driver(app.clone(), ViewportMetrics::new(1280.0, 800.0, 1.0));
        assert!(!driver.state().app.compact_toolbar);
        let _ = crate::common::push_and_commit_intent(&mut driver, curvebook_ui_egui::egui_shell::UiIntent::OpenPreferences { category: None });
        driver.click_widget_id("edit.tab.prefs.appearance")?;
        driver.click_widget_id("prefs.appearance.compact_toolbar")?;
        driver.click_widget_id("modal.ok")?;
        assert!(driver.state().app.compact_toolbar, "OK must persist compact_toolbar=true");
        driver.run_settled();
        let grp = settled_widget(&driver, "toolbar.group.analysis")?;
        assert!(grp.clipped_rect.height() <= 37.0);

        // Toggle back + Cancel rolls back to compact_toolbar=true.
        let _ = crate::common::push_and_commit_intent(&mut driver, curvebook_ui_egui::egui_shell::UiIntent::OpenPreferences { category: None });
        driver.click_widget_id("edit.tab.prefs.appearance")?;
        driver.click_widget_id("prefs.appearance.compact_toolbar")?;
        driver.click_widget_id("modal.cancel")?;
        assert!(driver.state().app.compact_toolbar, "Cancel must roll back compact_toolbar changes");
    }

    // 3. macOS vs Windows/Linux placement of Home, Search, and Pane/Split (all in Tier-2 band on every platform).
    {
        let mut mac_app = app.clone();
        mac_app.host_draws_menu_bar = true;
        let mac_drv = make_shell_driver(mac_app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        let mac_brand = settled_widget(&mac_drv, "toolbar.brand_mark")?.clipped_rect;
        let mac_home = settled_widget(&mac_drv, "toolbar.home")?.clipped_rect;
        let mac_search = settled_widget(&mac_drv, "toolbar.command_palette")?.clipped_rect;
        let mac_split = settled_widget(&mac_drv, "toolbar.split")?.clipped_rect;
        assert!(mac_brand.top() >= 38.0, "macOS Home brand mark must sit inside Tier-2 toolbar band: {mac_brand:?}");
        assert!(mac_home.top() >= 38.0, "macOS Home button must sit inside Tier-2 toolbar band: {mac_home:?}");
        assert!(mac_search.top() >= 38.0, "macOS Search icon must sit inside Tier-2 toolbar band: {mac_search:?}");
        assert!(mac_split.top() >= 38.0, "macOS Split must sit inside Tier-2 Pane group: {mac_split:?}");

        let mut win_app = app;
        win_app.host_draws_menu_bar = false;
        let win_drv = make_shell_driver(win_app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        let win_search = settled_widget(&win_drv, "toolbar.command_palette")?.clipped_rect;
        let win_split = settled_widget(&win_drv, "toolbar.split")?.clipped_rect;
        assert!(win_search.top() >= 28.0, "Windows/Linux Search must sit inside Tier-2 toolbar band: {win_search:?}");
        assert!(win_split.top() >= 28.0, "Windows/Linux Split must sit inside Tier-2 Pane group: {win_split:?}");
    }
    Ok(())
}

/// 3-tone landmark inks (`Cyan` create, `Purple` analysis, `Blue` export) on ~80% neutral ground
/// (`docs/design-language.md` §2, §8): only `toolbar.text_color` keeps resting `Red`, and every
/// toolbar glyph has a solid toolbar SVG.
fn assert_three_tone_toolbar_landmarks(
    marks: &[curvebook_ui_egui::egui_shell::frame_meta::ToolbarGridMark],
    captions: &[(&str, egui::Rect)],
    ctx: &str,
) {
    use curvebook_ui_egui::egui_shell::frame_meta::ToolbarGridMark;
    use curvebook_ui_egui::egui_shell::icons::ToolbarIconInk as Ink;

    let glyphs: Vec<_> = marks
        .iter()
        .filter_map(|mark| match mark {
            ToolbarGridMark::Cell { widget_id, rect, glyph: Some((icon, ink)), .. } => Some((widget_id.as_str(), *rect, *icon, *ink)),
            _ => None,
        })
        .collect();
    for (id, _, icon, ink) in &glyphs {
        assert!(icon.has_toolbar(), "{id} paints {icon:?} without a solid toolbar glyph ({ctx})");
        let expected = match *id {
            "toolbar.new" | "toolbar.info_add_constant" | "toolbar.group.file" | "toolbar.group.sheet" => Ink::Cyan,
            "toolbar.analyze" | "toolbar.interpret" | "toolbar.group.analysis" | "toolbar.group.interpret" => Ink::Purple,
            "toolbar.export_figure" | "toolbar.export" | "toolbar.group.export" => Ink::Blue,
            "toolbar.text_color" => Ink::Red,
            _ => Ink::Neutral,
        };
        assert_eq!(*ink, expected, "{id} uses unexpected toolbar ink ({ctx})");
    }
    for (group_id, caption) in captions {
        if matches!(*group_id, "toolbar.group.home" | "toolbar.group.workspace") {
            for (id, _, _, ink) in glyphs.iter().filter(|(_, rect, ..)| caption.x_range().contains(rect.center().x)) {
                assert_eq!(*ink, Ink::Neutral, "{id} in {group_id} must stay neutral ({ctx})");
            }
        }
    }
}

fn assert_toolbar_grid_cells_and_splits(
    cells: &[(&str, egui::Rect, egui::Rect)],
    split_cells: &[egui::Rect],
    upper: f32,
    locale: &str,
    width: f64,
) -> TestRes {
    let near = |a: f32, b: f32| (a - b).abs() <= 0.6;
    let lower = upper + 40.0;
    let full_anchors = width >= 1440.0;
    let is_en = locale == "en";
    let anchor_w_ok = |w: f32| if is_en { near(w, 60.0) } else { w >= 59.4 };
    let is_h_split_trigger =
        |id: &str| id == "toolbar.new.options" || (!full_anchors && matches!(id, "toolbar.save.options" | "toolbar.paste_special"));
    let is_v_anchor_main = |id: &str| full_anchors && matches!(id, "toolbar.save" | "toolbar.paste");
    let is_v_anchor_trig = |id: &str| full_anchors && matches!(id, "toolbar.save.options" | "toolbar.paste_special");
    let is_landmark_hero = |id: &str| {
        matches!(
            id,
            "toolbar.new"
                | "toolbar.info_add_constant"
                | "toolbar.group.file"
                | "toolbar.group.sheet"
                | "toolbar.interpret"
                | "toolbar.group.analysis"
                | "toolbar.group.interpret"
                | "toolbar.export_figure"
                | "toolbar.export"
                | "toolbar.group.export"
        )
    };
    for &(id, rect, icon) in cells {
        if id == "toolbar.analyze" {
            assert!(
                anchor_w_ok(rect.width()) && near(rect.height(), 76.0) && near(rect.top(), upper),
                "{id} anchor rect mismatch ({locale} {width}): {rect:?}"
            );
            assert!(
                near(icon.width(), 32.0)
                    && near(icon.height(), 32.0)
                    && near(icon.center().x, rect.center().x)
                    && near(icon.center().y, upper + 24.0),
                "{id} anchor glyph mismatch ({locale} {width}): {icon:?} in {rect:?}"
            );
        } else if id == "toolbar.home" {
            // #51: Home is a single-column full-height anchor (36x76 pt) after moving About to Help Row 2.
            assert!(near(rect.width(), 36.0) && near(rect.height(), 76.0) && near(rect.top(), upper), "{id} tall home anchor mismatch: {rect:?}");
            // A two-row anchor takes the anchor glyph size (`V8.1`), matching Save/Paste/Analyze.
            assert!(
                near(icon.width(), 32.0)
                    && near(icon.height(), 32.0)
                    && near(icon.center().x, rect.center().x)
                    && near(icon.center().y, rect.center().y),
                "{id} home anchor glyph mismatch: {icon:?} in {rect:?}"
            );
        } else if is_v_anchor_main(id) {
            assert!(anchor_w_ok(rect.width()) && near(rect.height(), 48.0) && near(rect.top(), upper), "{id} split anchor top mismatch: {rect:?}");
            assert!(
                near(icon.width(), 32.0)
                    && near(icon.height(), 32.0)
                    && near(icon.center().x, rect.center().x)
                    && near(icon.center().y, upper + 24.0),
                "{id} split anchor glyph mismatch: {icon:?} in {rect:?}"
            );
        } else if is_v_anchor_trig(id) {
            assert!(
                anchor_w_ok(rect.width()) && near(rect.height(), 28.0) && near(rect.top(), upper + 48.0),
                "{id} split anchor bottom mismatch: {rect:?}"
            );
        } else {
            let expected_w = if is_h_split_trigger(id) { 24.0 } else { 36.0 };
            assert!(near(rect.width(), expected_w) && near(rect.height(), 36.0), "{id} has an unexpected grid cell size: {rect:?}");
            assert!(near(rect.top(), upper) || near(rect.top(), lower), "{id} falls between rows: {rect:?}");
            let expected_icon = if is_landmark_hero(id) { 24.0 } else { 22.0 };
            let dx = (icon.center().x - rect.center().x).abs();
            let dy = (icon.center().y - rect.center().y).abs();
            assert!(
                near(icon.width(), expected_icon) && near(icon.height(), expected_icon) && dy <= 0.6 && (dx <= 0.6 || (dx - 3.0).abs() <= 0.6),
                "{id} uses a different glyph size or alignment: {icon:?} in {rect:?}"
            );
        }
    }
    assert_eq!(split_cells.len(), 3);
    let locate = |id| cells.iter().find(|(widget, ..)| *widget == id).map(|(_, rect, _)| *rect);
    let left = locate("toolbar.new").ok_or("toolbar.new")?;
    let right = locate("toolbar.new.options").ok_or("toolbar.new.options")?;
    assert!(near(left.top(), right.top()) && near(right.left() - left.right(), 0.0));
    assert!(split_cells.iter().any(|rect| *rect == left.union(right) && near(rect.width(), 60.0) && near(rect.height(), 36.0)));
    for (main, options) in [("toolbar.save", "toolbar.save.options"), ("toolbar.paste", "toolbar.paste_special")] {
        let first = locate(main).ok_or(main)?;
        let second = locate(options).ok_or(options)?;
        if full_anchors {
            assert!(near(first.left(), second.left()) && near(second.top() - first.bottom(), 0.0));
            assert!(split_cells.iter().any(|rect| *rect == first.union(second) && anchor_w_ok(rect.width()) && near(rect.height(), 76.0)));
        } else {
            assert!(near(first.top(), second.top()) && near(second.left() - first.right(), 0.0));
            assert!(split_cells.iter().any(|rect| *rect == first.union(second) && near(rect.width(), 60.0) && near(rect.height(), 36.0)));
        }
    }
    Ok(())
}

#[test]
fn captioned_toolbar_all_four_views_share_one_rendered_grid() -> TestRes {
    use curvebook_ui_egui::egui_shell::frame_meta::ToolbarGridMark;

    let mut app = seed_r29_13_column_graph_app()?;
    let result = exec(&mut app, "analysis.run", json!({ "sheet_id": "grid-result", "source_sheet_id": "ds-col13", "kind": "descriptive_stats" }))?;
    let result_id = result.payload["sheet_id"].as_str().ok_or("missing result id")?;
    exec(&mut app, "layout.create", json!({ "sheet_id": "grid-layout", "title": "Figure 1" }))?;
    app.host_draws_menu_bar = false;
    let views: [(&str, &[&str]); 4] = [
        ("ds-col13", &["analysis", "change", "export"]),
        (result_id, &["analysis", "interpret", "change", "export"]),
        ("gs-col13", &["analysis", "change", "draw", "write", "text", "export"]),
        ("grid-layout", &["change", "arrange", "write", "text", "export"]),
    ];
    let near = |a: f32, b: f32| (a - b).abs() <= 0.6;
    for (locale, scale, width) in [("en", 1.0, 1440.0), ("de", 1.5, 1440.0), ("en", 1.0, 1024.0)] {
        let mut driver = ShellFixture::driver_for_locale(app.clone(), locale, scale, width, 900.0);
        let mut shared_anchors = None;
        for (sheet_id, contextual) in views {
            select_sheet(&mut driver.state_mut().app, sheet_id)?;
            driver.run_settled();
            assert!(has_widget(&driver, "menu.file"), "{sheet_id} is missing the application menu");
            let marks = &driver.frame_meta().toolbar_grid;
            let captions: Vec<_> = marks
                .iter()
                .filter_map(|mark| match mark {
                    ToolbarGridMark::Caption { group_id, rect } => Some((*group_id, *rect)),
                    _ => None,
                })
                .collect();
            let names: Vec<_> = captions.iter().map(|(id, _)| id.trim_start_matches("toolbar.group.")).collect();
            assert_eq!(
                names,
                ["home", "file", "sheet", "undo", "clipboard"]
                    .into_iter()
                    .chain(contextual.iter().copied())
                    .chain(["pane", "workspace"])
                    .collect::<Vec<_>>(),
                "{sheet_id} {locale} {width}"
            );
            let (_, caption) = captions.first().ok_or("missing toolbar caption")?;
            assert!(captions.iter().all(|(_, rect)| near(rect.top(), caption.top()) && near(rect.height(), 18.0)));
            let upper = caption.bottom() + 4.0;
            let cells: Vec<_> = marks
                .iter()
                .filter_map(|mark| match mark {
                    ToolbarGridMark::Cell { widget_id, rect, icon, .. } => Some((widget_id.as_str(), *rect, *icon)),
                    _ => None,
                })
                .collect();
            let split_cells: Vec<_> = marks
                .iter()
                .filter_map(|mark| match mark {
                    ToolbarGridMark::Split { rect } => Some(*rect),
                    _ => None,
                })
                .collect();
            assert_toolbar_grid_cells_and_splits(&cells, &split_cells, upper, locale, width)?;
            for (group_id, caption) in &captions {
                let group_cells: Vec<_> = cells.iter().filter(|(_, rect, _)| caption.x_range().contains(rect.center().x)).collect();
                let left = group_cells.iter().map(|(_, rect, _)| rect.left()).fold(f32::INFINITY, f32::min);
                assert!(left.is_finite(), "{group_id} has no controls");
                if *group_id == "toolbar.group.file" || *group_id == "toolbar.group.clipboard" {
                    continue;
                }
                let grid_left = if *group_id == "toolbar.group.analysis" {
                    group_cells.iter().filter(|(id, ..)| *id != "toolbar.analyze").map(|(_, rect, _)| rect.left()).fold(f32::INFINITY, f32::min)
                } else {
                    left
                };
                for (id, rect, _) in group_cells {
                    if *id == "toolbar.analyze" {
                        continue;
                    }
                    let col = ((rect.left() - grid_left) / 40.0).round();
                    assert!(near(rect.left(), grid_left + col * 40.0), "{id} falls between columns: {rect:?}");
                }
            }
            assert_three_tone_toolbar_landmarks(marks, &captions, &format!("{sheet_id} {locale} {width}"));
            let dividers: Vec<_> = marks
                .iter()
                .filter_map(|mark| match mark {
                    ToolbarGridMark::Divider { rect } => Some(*rect),
                    _ => None,
                })
                .collect();
            assert_eq!(dividers.len(), captions.len() - 1);
            for (divider, pair) in dividers.iter().zip(captions.windows(2)) {
                let [(_, before), (after_id, after)] = pair else { continue };
                assert!(near(divider.width(), 12.0) && near(divider.top(), caption.top()));
                if *after_id == "toolbar.group.workspace" {
                    assert!(divider.left() >= before.right() - 0.6 && near(divider.right(), after.left()));
                } else {
                    assert!(near(before.right(), divider.left()) && divider.right() <= after.left() + 0.6);
                }
            }
            let shared_count = if width >= 1440.0 { 15 } else { 7 };
            let anchors: Vec<_> = cells.iter().take(shared_count).map(|(id, rect, icon)| ((*id).to_owned(), *rect, *icon)).collect();
            if let Some(previous) = &shared_anchors {
                assert_eq!(&anchors, previous, "common controls moved on {sheet_id} ({locale} {width})");
            } else {
                shared_anchors = Some(anchors);
            }
        }
    }
    Ok(())
}

#[test]
fn r31_5_toolbar_wired_controls_and_contextual_text_selection() -> TestRes {
    use curvebook_ui_egui::egui_shell::driver::check_duplicate_workspace_controls;

    let mut app = ShellFixture::new("R31.5 Toolbar")
        .with_xy("ds-xy", "XY Assay", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[2.5, 5.0, 7.5, 10.0])])
        .with_active_sheet("ds-xy")
        .into_app();
    {
        let mut doc = app.document().clone();
        err_s(doc.add_info_sheet(err_s(InfoSheet::new_preseeded("info-1", "Info"))?))?;
        set_doc_and_sync(&mut app, doc);
    }
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-mv", "title": "MV Cohort", "kind": "multiple_variables", "cols": 3, "rows": 4 }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "ds-xy" }))?;
    app.sync_views();
    let info_id = String::from("info-1");

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1920.0, 1080.0, 1.0));

    // 1. Data (structured): Change controls + linked-graph gating for Format Points + archetype quick analysis.
    assert_present(
        &driver,
        &[
            "toolbar.insert_col_or_rows",
            "toolbar.decimal_format",
            "toolbar.format_points",
            "toolbar.quick_analyze.linear_reg",
            "toolbar.quick_analyze.nonlinear",
        ],
        "r31.5 data_xy",
    );
    assert!(!wid_enabled(&driver, "toolbar.format_points")?, "Format Points must be disabled with no linked graph");
    assert!(check_duplicate_workspace_controls(driver.frame_meta()).is_empty());

    // Clicking Quick Analysis Linear creates a linear regression ResultSheet.
    let res_before = driver.state().app.document().result_sheets.len();
    driver.click_widget_id("toolbar.quick_analyze.linear_reg")?;
    assert_eq!(driver.state().app.document().result_sheets.len(), res_before + 1, "quick_analyze failed: {:?}", driver.state().last_intent_error);
    let rs_id = driver.state().app.document().result_sheets.last().ok_or("missing quick result")?.id.as_str().to_owned();

    // Results: Decimal Format is present and opens DecimalFormat modal.
    select_sheet(&mut driver.state_mut().app, &rs_id)?;
    driver.run_settled();
    assert_present(&driver, &["toolbar.decimal_format"], "r31.5 result");
    assert!(wid_enabled(&driver, "toolbar.decimal_format")?);
    assert!(check_duplicate_workspace_controls(driver.frame_meta()).is_empty());

    // 2. Data (MV): Change group + Recode Levels in Data + Quick Analysis.
    select_sheet(&mut driver.state_mut().app, "ds-mv")?;
    driver.run_settled();
    assert_present(
        &driver,
        &["toolbar.insert_col_or_rows", "toolbar.decimal_format", "toolbar.format_points", "toolbar.recode_levels", "toolbar.quick_analyze.pca"],
        "r31.5 data_mv",
    );
    assert!(check_duplicate_workspace_controls(driver.frame_meta()).is_empty());

    // 3. Info: Remove Constant disabled when empty, enabled + removes when constant exists.
    select_sheet(&mut driver.state_mut().app, &info_id)?;
    driver.run_settled();
    let initial_consts = driver.state().app.document().info_sheet(&SheetId::from(info_id.as_str())).ok_or("missing info")?.constants.len();
    for _ in 0..initial_consts {
        driver.click_widget_id("toolbar.info_remove_constant")?;
    }
    assert!(!wid_enabled(&driver, "toolbar.info_remove_constant")?, "Remove Constant disabled when empty");
    driver.click_widget_id("toolbar.info_add_constant")?;
    assert_eq!(driver.state().app.document().info_sheet(&SheetId::from(info_id.as_str())).ok_or("missing info")?.constants.len(), 1);
    assert!(wid_enabled(&driver, "toolbar.info_remove_constant")?, "Remove Constant enabled when constant exists");
    driver.click_widget_id("toolbar.info_remove_constant")?;
    assert_eq!(driver.state().app.document().info_sheet(&SheetId::from(info_id.as_str())).ok_or("missing info")?.constants.len(), 0);

    // 4. Graph: Format Points enabled on linked Data + Graph Change/Draw/Write/Text + contextual Text selection.
    exec(&mut driver.state_mut().app, "graph.create", json!({ "sheet_id": "gs-xy", "data_sheet_id": "ds-xy", "title": "XY Graph" }))?;
    select_sheet(&mut driver.state_mut().app, "ds-xy")?;
    driver.run_settled();
    assert!(wid_enabled(&driver, "toolbar.format_points")?, "Format Points enabled once linked graph exists");

    select_sheet(&mut driver.state_mut().app, "gs-xy")?;
    driver.run_settled();
    assert_present(
        &driver,
        &[
            "toolbar.format_axes",
            "toolbar.graph_options",
            "toolbar.draw_shape",
            "toolbar.text_options",
            "toolbar.link_constant",
            "toolbar.text_bold",
            "toolbar.text_italic",
            "toolbar.text_underline",
            "toolbar.text_align",
        ],
        "r31.5 graph",
    );
    assert!(!wid_enabled(&driver, "toolbar.text_bold")?, "Text group must be disabled without text selection");
    driver.click_widget_id("toolbar.graph_options")?;
    assert_present(&driver, &["toolbar.go_to_source_data"], "graph options");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("toolbar.draw_shape")?;
    assert_present(&driver, &["toolbar.compact_letter_display"], "draw options");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(check_duplicate_workspace_controls(driver.frame_meta()).is_empty());

    // Add a TextBox via Write -> Text Box, select it, and verify Text -> Bold activates and updates markdown.
    driver.click_widget_id("toolbar.write_text_box")?;
    {
        let st = driver.state_mut();
        st.app.egui_views.canvas_view.selected_graph_annotation = Some(0);
        st.views.canvas_view.selected_graph_annotation = Some(0);
    }
    driver.run_settled();
    assert!(wid_enabled(&driver, "toolbar.text_bold")?, "Text Bold must enable when TextBox is selected");
    driver.click_widget_id("toolbar.text_options")?;
    assert_present(&driver, &["toolbar.text_font.sans", "toolbar.text_size.10", "toolbar.text_larger", "toolbar.text_smaller"], "text options");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("toolbar.text_color")?;
    assert_present(&driver, &["toolbar.text_color.black", "toolbar.text_color.blue", "toolbar.text_color.vermilion"], "text color");
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("toolbar.text_bold")?;
    let gs = driver.state().app.document().graph_sheet(&SheetId::from("gs-xy")).ok_or("missing gs-xy")?;
    let Some(GraphAnnotation::TextBox { markdown, .. }) = gs.spec.annotations.first() else {
        return Err("expected TextBox annotation".into());
    };
    assert!(markdown.contains("<b>"), "expected bold tag after clicking toolbar.text_bold, got `{markdown}`");

    // 5. Layout: Arrange -> Order, Write -> Text Box / Link Constant, Text group, Help -> Manual.
    exec(&mut driver.state_mut().app, "layout.create", json!({ "sheet_id": "ls-1", "title": "Layout 1" }))?;
    select_sheet(&mut driver.state_mut().app, "ls-1")?;
    driver.run_settled();
    assert_present(&driver, &["toolbar.layout_order", "toolbar.write_text_box", "toolbar.link_constant", "toolbar.text_bold"], "r31.5 layout");
    assert!(!wid_enabled(&driver, "toolbar.text_bold")?, "Layout Text Bold disabled without TextCallout selection");
    assert!(check_duplicate_workspace_controls(driver.frame_meta()).is_empty());

    driver.click_widget_id("toolbar.layout_order")?;
    assert_present(
        &driver,
        &["toolbar.layout_order.front", "toolbar.layout_order.forward", "toolbar.layout_order.backward", "toolbar.layout_order.back"],
        "r31.5 layout order popup",
    );
    driver.press_egui_key(Key::Escape, Modifiers::NONE);

    driver.click_widget_id("toolbar.write_text_box")?;
    {
        let st = driver.state_mut();
        st.app.egui_views.canvas_view.selected_panel_index = Some(0);
        st.views.canvas_view.selected_panel_index = Some(0);
    }
    driver.run_settled();
    assert!(wid_enabled(&driver, "toolbar.text_bold")?, "Layout Text Bold enabled when TextCallout selected");

    assert_present(&driver, &["toolbar.cite", "toolbar.help"], "r31.5 trailing 2x2 utility block");
    driver.click_widget_id("toolbar.help")?;
    assert_present(&driver, &["dialog.help.website", "dialog.help.github_issues"], "r31.5 help modal links");
    Ok(())
}

#[test]
fn split_and_menu_buttons_open_on_alt_down_and_meet_wcag_target_size() -> TestRes {
    let mut app = seed_r29_13_column_graph_app()?;
    app.host_draws_menu_bar = false;
    let mut driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
    select_sheet(&mut driver.state_mut().app, "ds-col13")?;
    driver.run_settled();

    // 1. Both halves of every split button meet WCAG 2.5.8 (>= 24x24 pt).
    for id in ["toolbar.new", "toolbar.new.options", "toolbar.save", "toolbar.save.options", "toolbar.paste", "toolbar.paste_special"] {
        let entry = driver.frame_meta().entries.iter().find(|e| e.widget_id == id).ok_or_else(|| format!("missing split half `{id}`"))?;
        assert!(
            entry.unclipped_rect.width() >= 24.0 && entry.unclipped_rect.height() >= 24.0,
            "split half `{id}` below WCAG 2.5.8 24x24 pt minimum: {:?}",
            entry.unclipped_rect
        );
    }

    // 2. Default action appears first in New, Save, and Paste dropdown lists.
    for (trigger_id, default_opt_id) in [
        ("toolbar.new.options", "toolbar.new.project"),
        ("toolbar.save.options", "toolbar.save.default"),
        ("toolbar.paste_special", "toolbar.paste_special.default"),
    ] {
        driver.click_widget_id(trigger_id)?;
        assert!(has_widget(&driver, default_opt_id), "expected default option `{default_opt_id}` in `{trigger_id}` dropdown");
        driver.press_egui_key(Key::Escape, Modifiers::NONE);
    }

    // 3. Alt+Down on both horizontal split (`toolbar.new`) and vertical anchor split (`toolbar.save`) opens their dropdown menu.
    for (focus_id, expected_a, expected_b) in
        [("toolbar.new", "toolbar.new.project", "toolbar.new.template"), ("toolbar.save", "toolbar.save.default", "toolbar.save_as")]
    {
        let egui_id = driver.frame_meta().entries.iter().find(|e| e.widget_id == focus_id).ok_or(focus_id)?.egui_id;
        driver.ctx().memory_mut(|m| m.request_focus(egui_id));
        driver.run_settled();
        driver.press_egui_key(Key::ArrowDown, Modifiers::ALT);
        assert!(has_widget(&driver, expected_a) && has_widget(&driver, expected_b), "Alt+Down on focused {focus_id} should open its split dropdown");
        driver.press_egui_key(Key::Escape, Modifiers::NONE);
    }
    Ok(())
}

#[test]
fn structured_table_extract_rearrange_toolbar_opens_modal() -> TestRes {
    let mut app = seed_r29_13_column_graph_app()?;
    app.host_draws_menu_bar = false;
    let mut driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
    select_sheet(&mut driver.state_mut().app, "ds-col13")?;
    driver.run_settled();

    let before_results = driver.state().app.document().result_sheets.len();
    driver.click_widget_id("toolbar.transform_run")?;
    assert_eq!(driver.state().last_intent_error, None, "toolbar.transform_run must open modal instead of failing transform.run");
    assert!(has_widget(&driver, "modal.ok"), "Extract & Rearrange modal should open with OK button");
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None, "confirming Extract & Rearrange on Column table must succeed");
    assert_eq!(driver.state().app.document().result_sheets.len(), before_results + 1);
    Ok(())
}

#[test]
fn quick_t_test_respects_paired_and_unpaired_column_design_hint() -> TestRes {
    let make_col_app = |design: curvebook_doc::ColumnDesignHint| -> Result<UiApp, String> {
        let mut tbl = curvebook_doc::ColumnTable::new(design, 2, 5).map_err(|e| e.to_string())?;
        tbl.data_sets[0].title = String::from("Before");
        tbl.data_sets[1].title = String::from("After");
        for (r, (&a, &b)) in [10.0, 20.0, 30.0, 40.0, 50.0].iter().zip([11.0, 21.0, 32.0, 41.0, 51.0].iter()).enumerate() {
            tbl.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(a);
            tbl.data_sets[1].cells[r][0] = curvebook_doc::Cell::number(b);
        }
        let ds = curvebook_doc::DataSheet::new("ds-t", "TData", curvebook_doc::TableArchetype::Column(tbl)).map_err(|e| e.to_string())?;
        let mut doc = curvebook_doc::ProjectDocument::new("CB-224").map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        select_sheet(&mut app, "ds-t")?;
        Ok(app)
    };

    let extract_p = |app: &UiApp| -> Option<f64> {
        let rs = app.document().result_sheets.last()?;
        let tab = rs.tabs.first()?;
        let idx = tab.row_labels.iter().position(|lbl| lbl.eq_ignore_ascii_case("P value"))?;
        tab.rows.get(idx)?.iter().find_map(|cell| match cell {
            curvebook_doc::ResultCell::PValue { raw: value, .. } | curvebook_doc::ResultCell::Number { value, .. } => Some(*value),
            _ => None,
        })
    };

    // 1. Paired design -> toolbar label shows "Paired t", produces paired t-test (P ~= 0.00388254).
    let mut paired_driver =
        ShellFixture::driver_for_locale(make_col_app(curvebook_doc::ColumnDesignHint::PairedRepeatedMeasures)?, "en", 1.0, 1440.0, 900.0);
    paired_driver.run_settled();
    let paired_btn = settled_widget(&paired_driver, "toolbar.quick_analyze.t_test")?;
    assert_eq!(paired_btn.label, "Paired t");
    paired_driver.click_widget_id("toolbar.quick_analyze.t_test")?;
    assert_eq!(paired_driver.state().last_intent_error, None);
    let p_paired = extract_p(&paired_driver.state().app).ok_or("missing paired P value")?;
    assert!((p_paired - 0.00388254).abs() < 1e-6, "expected paired P ~= 0.00388254, got {p_paired}");

    // 2. Unpaired design -> toolbar label shows "Unpaired t", produces unpaired t-test (P ~= 0.90746048).
    let mut unpaired_driver =
        ShellFixture::driver_for_locale(make_col_app(curvebook_doc::ColumnDesignHint::UnpairedReplicates)?, "en", 1.0, 1440.0, 900.0);
    unpaired_driver.run_settled();
    let unpaired_btn = settled_widget(&unpaired_driver, "toolbar.quick_analyze.t_test")?;
    assert_eq!(unpaired_btn.label, "Unpaired t");
    unpaired_driver.click_widget_id("toolbar.quick_analyze.t_test")?;
    assert_eq!(unpaired_driver.state().last_intent_error, None);
    let p_unpaired = extract_p(&unpaired_driver.state().app).ok_or("missing unpaired P value")?;
    assert!((p_unpaired - 0.90746048).abs() < 1e-6, "expected unpaired P ~= 0.90746048, got {p_unpaired}");

    // 3. `ui.analyze.quick` without explicit preset also respects paired design.
    let mut quick_app = make_col_app(curvebook_doc::ColumnDesignHint::PairedRepeatedMeasures)?;
    curvebook_ui_egui::dispatch_ui_command(&mut quick_app, "ui.analyze.quick", &json!({ "sheet_id": "ds-t" }))?;
    let p_quick = extract_p(&quick_app).ok_or("missing quick paired P value")?;
    assert!((p_quick - 0.00388254).abs() < 1e-6, "ui.analyze.quick must run paired t-test, got {p_quick}");
    Ok(())
}

#[test]
fn menu_toggles_locale_scroll_and_disabled_submenu_state() -> TestRes {
    let mut app = UiApp::new();
    let _ = app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-menu", "title": "Menu Data", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }),
    );
    let mut driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
    driver.run_settled();

    // 1. View menu toggle items expose accurate selected state (navigator open, collapsed inspector closed, row titles on).
    driver.click_widget_id("menu.view")?;
    let nav_item = settled_widget(&driver, "menu.ui.navigator.toggle")?;
    let insp_item = settled_widget(&driver, "menu.ui.inspector.toggle")?;
    let row_titles_item = settled_widget(&driver, "menu.ui.view.rowTitles.toggle")?;
    let rulers_item = settled_widget(&driver, "menu.ui.rulers.toggle")?;
    assert_eq!(nav_item.value, Some(json!(true)), "navigator toggle should report checked");
    assert_eq!(insp_item.value, Some(json!(false)), "collapsed inspector toggle should report unchecked");
    assert_eq!(row_titles_item.value, Some(json!(true)), "row titles toggle should report checked");
    assert_eq!(rulers_item.value, Some(json!(false)), "rulers toggle should report unchecked");

    // 2. View -> Set UI Locale highlights active locale and has zero vertically sliced rows at rest.
    driver.hover_widget_id("menu.ui.locale.set")?;
    let en_opt = settled_widget(&driver, "popup.menu.ui.locale.set.opt.0")?;
    assert_eq!(en_opt.value, Some(json!(true)), "active English locale should report selected");
    for idx in 0..LOCALES.len() {
        if let Some(opt) = driver.frame_meta().find_by_widget_id(&format!("popup.menu.ui.locale.set.opt.{idx}")) {
            assert!(
                opt.clipped_rect.height() + 0.5 >= opt.unclipped_rect.height(),
                "locale option `{}` was vertically sliced: clipped={} unclipped={}",
                opt.label,
                opt.clipped_rect.height(),
                opt.unclipped_rect.height()
            );
        }
    }

    // 3. Arrange -> Order submenu is disabled on a data sheet where all its child actions are disabled.
    driver.press_key("Escape", KeyModifiers::default())?;
    driver.click_widget_id("menu.arrange")?;
    let order_sub = settled_widget(&driver, "menu.arrange.order")?;
    assert!(!order_sub.enabled, "Arrange -> Order submenu must be disabled when all children are disabled");
    assert!(order_sub.disabled_reason.is_some(), "disabled Arrange -> Order submenu must expose disabled_reason");
    Ok(())
}
