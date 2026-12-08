#![forbid(unsafe_code)]

//! Domain integration tests for Center Stage modes, Split Comparison, Portfolio Gallery,
//! `FloatingNote` cards, `QOL-7` bottom banners, `ProgressModalState`, `InfoSheet`, `ResultSheet`,
//! async `ChartScene` / `LayoutScene` viewport, `grid_core` 1M-cell zero-clone navigation, and
//! multi-locale parity.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, CellValue, ChecklistItem, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, ConstantValue,
    CurveSamplePoint, DataSheet, DescriptiveSpec, DiagnosticPlotKind, EquationDisplayMode, FittedCurveOverlay, FloatingNote, GlmFamily, GlmSpec,
    GraphAnnotation, GraphKind, GraphSheet, HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InternalLinkKind, JournalWidthPreset,
    LayoutItem, LayoutSpec, LinearRegressionSpec, LinkSource, LinkedDataRegion, NonlinearFitSpec, NormalizeAnchor, PairwiseBracketSpec,
    PairwiseComparisonRecord, PhysicalUnit, RectPt, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    SheetCellRange, SheetFolderKind, SheetId, SimpleLogisticSpec, SplineLowessSpec, SubcolumnMode, SurvivalTable, TableArchetype,
    TransformAnalysisSpec, XColumnMode, XyTable,
};
use curvebook_engine::Session;
use curvebook_render::{RasterImage, encode_png};
use curvebook_tools::GridCellCoord;
use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, copy_result_table_to_clipboard};
use curvebook_ui_egui::dialogs_r9::InsertModelEquationDialogState;
use curvebook_ui_egui::egui_shell::canvas_view::{
    CanvasPerSheetViewportState, CanvasViewContext, CanvasViewEguiState, compute_ruler_ticks, render_canvas_view, resolve_live_equation_tex,
};
use curvebook_ui_egui::egui_shell::center_stage::{
    CenterStageContext, CenterStageFrameReport, CenterStageMode, ProgressModalState, SplitPaneSlot, render_center_stage, resolve_center_stage_mode,
};
use curvebook_ui_egui::egui_shell::driver::{
    BETA_LOCALE_CODES, EguiHumanPathDriver, TextBleedPolicy, accesskit_accessible_name, build_driver_font_definitions, extract_rendered_text_runs,
    panel_header_baseline_parity, split_targeting_parity, split_unified_datagrid_parity,
};
use curvebook_ui_egui::egui_shell::info_view::{InfoViewEguiState, render_info_view};
use curvebook_ui_egui::egui_shell::inspect_bridge::HybridCoexistenceArbiter;
use curvebook_ui_egui::egui_shell::results_view::{
    ResultTabCategory, ResultVisibleRows, ResultsViewEguiState, format_result_cell_display_text, render_results_view, render_results_view_for_sheet,
    resolve_linked_graphs, resolve_linked_source_sheets,
};
use curvebook_ui_egui::egui_shell::sheet_find_bar::{
    DataSheetFindMatch, ResultFindMatchKind, ResultSheetFindMatch, SheetFindBarState, X_OR_TIME_COL_SENTINEL, find_matches_in_data_sheet_cached,
    find_matches_in_data_sheet_with_locale, find_matches_in_result_sheet, find_matches_in_result_sheet_cached, render_sheet_find_bar,
};
use curvebook_ui_egui::egui_shell::{EguiShellViewState, FrameInspectMeta, LayoutMetrics, PendingUiIntents, ShellLayoutInput, Tokens, UiIntent};
use curvebook_ui_egui::i18n::LocalePreset;
use curvebook_ui_egui::inspect::ZLayer;
use curvebook_ui_egui::interaction::{KeyModifiers, ViewportMetrics};
use curvebook_ui_egui::workspace_nav::ActiveWorkspacePane;
use curvebook_ui_egui::{PointerButton, StubPlatformClipboardAdapter, UiApp, UiThemeMode, handle_control_line};
use egui::{Key, Modifiers, Pos2, Rect, Shape, pos2};
use serde_json::json;

use crate::common::{
    ShellFixture, ShellTestState, assert_clean_parity, click_widget_in_pane as click_cell_in_pane, collect_shell_shapes, encode_base64,
    find_widget_in_pane, make_shell_driver, make_shell_driver_with_state, run_shell_raw_frame, select_nav_kind_filter, select_sheet_and_settle,
    set_textbox_and_commit, settle_shell_raw_frames, widget_center, widget_selected,
};

type BoxRes = Result<(), Box<dyn std::error::Error>>;

struct StageHarness {
    app: UiApp,
    views: EguiShellViewState,
    intents: PendingUiIntents,
    report: CenterStageFrameReport,
}

impl StageHarness {
    fn new(app: UiApp) -> Self {
        let views = app.egui_views.clone();
        Self { app, views, intents: PendingUiIntents::new(), report: CenterStageFrameReport::default() }
    }
}

fn num_cell(v: f64) -> ResultCell {
    ResultCell::Number { value: v, prefix: None, units: None }
}

fn make_tab(
    id: &str,
    title: &str,
    kind: ResultTabKind,
    headers: &[&str],
    labels: &[&str],
    rows: Vec<Vec<ResultCell>>,
    footnotes: &[&str],
) -> ResultTab {
    ResultTab {
        id: id.to_owned(),
        title: title.to_owned(),
        kind,
        column_headers: headers.iter().map(|s| (*s).to_owned()).collect(),
        row_labels: labels.iter().map(|s| (*s).to_owned()).collect(),
        rows,
        footnotes: footnotes.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn make_full_project_app() -> Result<UiApp, Box<dyn std::error::Error>> {
    let mut layout_spec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    layout_spec.items = [("panel-a", 10.0), ("panel-b", 130.0)]
        .into_iter()
        .map(|(id, x)| LayoutItem::LiveGraph {
            id: id.to_owned(),
            graph_sheet_id: SheetId::new("g-1"),
            bounds_pt: RectPt::new(x, 10.0, 110.0, 90.0),
            scale_percent: 100.0,
            badge_override: None,
        })
        .collect();

    Ok(ShellFixture::default_project()
        .with_column_grid("col-1", "Dose Cohort", 3, 6)
        .with_info(
            "info-1",
            "Experiment Info",
            &[
                ("conc", ConstantValue::Number(12.5), Some("uM")),
                ("run_date", ConstantValue::Date(String::from("2026-04-10")), None),
                ("operator", ConstantValue::Text(String::from("Dr. Lin")), None),
            ],
            "# Assay Setup\nBaseline concentration: {{info:conc}}.",
        )
        .with_doc_mut(|doc| {
            doc.info_sheets[0].constants.retain(|c| matches!(c.name.as_str(), "conc" | "run_date" | "operator"));
        })
        .with_result("res-1", "res-1", "col-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |rs| {
            rs.status = ResultStatus::UpToDate;
            rs.scalars =
                vec![ResultScalarEntry { key: String::from("Mean_0"), data_set_index: Some(0), value: 3.5, units: Some(String::from("uM")) }];
            rs.checklist = vec![ChecklistItem {
                assumption: String::from("Shapiro-Wilk normality check"),
                status: ChecklistStatus::Warn,
                diagnostic_metric: Some(String::from("W = 0.86, p = 0.031")),
                explanation: String::from("Moderate positive skew detected; interpret parametric CIs alongside median quartiles."),
                remediation: None,
            }];
            rs.pairwise_comparisons = (0..7)
                .map(|i| PairwiseComparisonRecord {
                    group_a: 0,
                    group_b: (i % 2) + 1,
                    label_a: String::from("Control"),
                    label_b: format!("Dose {}", i + 1),
                    estimate_diff: Some(2.5 + i as f64),
                    raw_p_or_q: 0.004,
                    is_fdr_q: false,
                    significant: true,
                })
                .collect();
            rs.tabs = vec![
                make_tab(
                    "summary",
                    "Summary",
                    ResultTabKind::MainSummary,
                    &["Estimate", "Median Survival"],
                    &["Cohort Metrics", "Control", "Treated"],
                    vec![vec![ResultCell::Empty; 2], vec![num_cell(14.2), ResultCell::Empty], vec![num_cell(19.8), ResultCell::Empty]],
                    &["Blank median survival cells indicate cohort median not yet reached."],
                ),
                make_tab(
                    "params",
                    "Fit Params",
                    ResultTabKind::ParametersAndConfidenceIntervals,
                    &["Best-fit", "95% CI"],
                    &["IC50"],
                    vec![vec![
                        ResultCell::Number { value: 8.42, prefix: Some(String::from("~")), units: Some(String::from("uM")) },
                        ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.1), upper: CiBound::Open },
                    ]],
                    &["Ambiguous parameter highlighted for user inspection."],
                ),
                make_tab(
                    "curve_xy",
                    "Curve XY",
                    ResultTabKind::CurveCoordinates,
                    &["X", "Predicted Y"],
                    &["Pt 1", "Pt 2"],
                    vec![vec![num_cell(0.0), num_cell(10.0)], vec![num_cell(1.0), num_cell(25.0)]],
                    &[],
                ),
            ];
        })
        .with_graph_custom("g-1", "Dose Response Plot", "col-1", |gs| {
            gs.initialized = true;
            gs.floating_notes.push(FloatingNote::new("n1", RectPt::new(16.0, 20.0, 190.0, 96.0), "Active conc={{info:conc}} and slope hook."));
            gs.spec.annotations.push(GraphAnnotation::TextBox {
                bounds_pt: RectPt::new(20.0, 20.0, 110.0, 32.0),
                markdown: String::from("Reference {{info:conc}}"),
                bordered: true,
            });
            gs.spec.series[0].legend_label = Some(String::from("Dose @ {{info:conc}}"));
        })
        .with_layout("lay-1", "Figure 1 Layout", layout_spec)
        .with_active_sheet("col-1")
        .into_app())
}

fn make_stage_driver<'a>(state: StageHarness, metrics: ViewportMetrics, tokens: Tokens) -> EguiHumanPathDriver<'a, StageHarness> {
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(state, metrics, tokens, build_driver_font_definitions(), |ui, meta, st| {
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
        let ctx_in = CenterStageContext {
            tokens: &tokens,
            decision: &decision,
            layout,
            focused_pane: st.app.nav.active_pane,
            enabled: matches!(st.app.canvas_dialogs.active_dialog, ActiveDialog::None) && st.views.progress_modal.is_none(),
        };
        st.report = render_center_stage(ui, &st.app, &mut st.views, ctx_in, meta, &mut st.intents);
    });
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
    driver
}

fn select_and_stage_driver(
    mut app: UiApp,
    sheet_id: &str,
    w: f64,
    h: f64,
) -> Result<EguiHumanPathDriver<'static, StageHarness>, Box<dyn std::error::Error>> {
    app.execute_command("sheet.select", json!({ "sheet_id": sheet_id }))?;
    app.sync_views();
    Ok(make_stage_driver(StageHarness::new(app), ViewportMetrics::new(w, h, 1.0), Tokens::default()))
}

fn configure_split(app: &mut UiApp, primary: &str, secondary: &str) {
    app.nav.welcome.open = false;
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::new(primary));
    app.split.secondary_sheet_id = Some(SheetId::new(secondary));
    app.nav.active_pane = ActiveWorkspacePane::MainCanvasOrGrid;
    app.sync_views();
}

fn first_note<'a>(driver: &'a EguiHumanPathDriver<'_, ShellTestState>, sid: &str) -> Result<&'a FloatingNote, &'static str> {
    driver.state().app.document().data_sheet(&SheetId::new(sid)).ok_or("missing sheet")?.floating_notes.first().ok_or("missing note")
}

fn active_sid(app: &UiApp) -> Option<&str> {
    app.document().active_sheet_id.as_ref().map(SheetId::as_str)
}

#[test]
fn center_stage_five_modes_and_split_15_to_85_clamping_with_brushing() -> BoxRes {
    let mut app = make_full_project_app()?;
    let mut empty_doc = app.document().clone();
    empty_doc.active_sheet_id = None;
    assert_eq!(resolve_center_stage_mode(&UiApp::from_session(Session::from_document(empty_doc)), &app.egui_views), CenterStageMode::Welcome);
    for (sid, mode) in [
        ("col-1", CenterStageMode::ColumnGrid),
        ("info-1", CenterStageMode::InfoSheet),
        ("res-1", CenterStageMode::ResultSheet),
        ("g-1", CenterStageMode::CanvasViewport),
        ("lay-1", CenterStageMode::CanvasViewport),
    ] {
        app.execute_command("sheet.select", json!({ "sheet_id": sid }))?;
        assert_eq!(resolve_center_stage_mode(&app, &app.egui_views), mode, "{sid}");
    }

    app.execute_command("sheet.select", json!({ "sheet_id": "col-1" }))?;
    configure_split(&mut app, "col-1", "g-1");

    let mut driver = make_stage_driver(StageHarness::new(app), ViewportMetrics::new(1280.0, 720.0, 1.0), Tokens::default());
    assert!(driver.state().report.handled_natively);
    assert!(driver.state().report.primary_rect_pt.expect("prim").right() < driver.state().report.secondary_rect_pt.expect("sec").left());
    assert!(
        driver.frame_meta().find_by_widget_id("split.primary_selector").is_some()
            && driver.frame_meta().find_by_widget_id("split.secondary_selector").is_some()
    );

    for (target_x, expected_ratio, tol) in [(10.0, 0.15_f32, 0.02), (1270.0, 0.85, 0.02)] {
        let div = widget_center(&driver, "split.divider")?;
        driver.drag(div, pos2(target_x, div.y))?;
        assert!((driver.state().views.center_stage.split_ratio_override.expect("ratio") - expected_ratio).abs() < tol);
    }
    let div = widget_center(&driver, "split.divider")?;
    driver.click_at(div)?;
    driver.click_at(div)?;
    assert!((driver.state().views.center_stage.split_ratio_override.expect("reset ratio") - 0.40).abs() < 0.05);

    driver.set_viewport(ViewportMetrics::new(640.0, 620.0, 1.0));
    driver.run_settled();
    assert!(driver.state().report.primary_rect_pt.expect("v_prim").bottom() < driver.state().report.secondary_rect_pt.expect("v_sec").top());
    driver.set_viewport(ViewportMetrics::new(1280.0, 720.0, 1.0));
    driver.run_settled();

    driver.click_widget_id("grid.cell.2.1.0")?;
    let b1 = driver.state().app.brushed_cell.clone().expect("brushed1");
    assert_eq!((b1.row, b1.col), (2, 1));

    driver.click_widget_id("split.swap")?;
    assert_eq!(driver.state().app.split.primary_sheet_id.as_ref().map(SheetId::as_str), Some("g-1"));
    assert_eq!(driver.state().app.split.secondary_sheet_id.as_ref().map(SheetId::as_str), Some("col-1"));

    driver.click_widget_id("grid.cell.3.0.0")?;
    let b2 = driver.state().app.brushed_cell.clone().expect("brushed2");
    assert_eq!((b2.row, b2.col), (3, 0));

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "g-1" }))?;
    driver.run_settled();
    driver.click_widget_id("grid.cell.4.0.0")?;
    let b3 = driver.state().app.brushed_cell.clone().expect("brushed3");
    assert_eq!((b3.row, b3.col), (4, 0));

    driver.click_widget_id("split.close")?;
    assert!(!driver.state().app.split.enabled && !driver.state().app.split.inspector_pinned);
    Ok(())
}

#[test]
fn r20_3_three_way_split_targeting_shared_headers_and_compact_flip() -> BoxRes {
    let mut app = make_full_project_app()?;
    let (col_id, g_id) = (SheetId::new("col-1"), SheetId::new("g-1"));
    app.execute_command("sheet.select", json!({ "sheet_id": "col-1" }))?;
    let initial_family_anchor = app.document().family_anchor_sheet_id.clone();

    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(app).with_commit_all(), ViewportMetrics::new(1440.0, 800.0, 1.0), Tokens::default());
    driver.click_widget_id("toolbar.split")?;
    driver.click_widget_id("toolbar.split.preset.data_graph")?;
    assert!(driver.state().app.split.enabled && driver.state().app.split.inspector_pinned);
    assert_eq!(driver.state().app.split.inspector_target_sheet_id, Some(g_id.clone()));
    assert!((driver.state().app.split.ratio - 0.40).abs() < 1e-6);
    assert!(panel_header_baseline_parity(driver.frame_meta()).is_empty());
    assert!(split_targeting_parity(&driver.state().app).is_empty());
    assert!(split_unified_datagrid_parity(driver.frame_meta()).is_empty());

    driver.click_widget_id("split.swap")?;
    assert_eq!(
        (&driver.state().app.split.primary_sheet_id, &driver.state().app.split.secondary_sheet_id),
        (&Some(g_id.clone()), &Some(col_id.clone()))
    );
    assert_eq!(driver.state().app.document().active_sheet_id, Some(col_id));
    assert!(driver.state().app.split.inspector_pinned && driver.state().app.split.inspector_target_sheet_id == Some(g_id.clone()));
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, initial_family_anchor);

    driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.0));
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("split.compact.primary").is_some()
            && driver.frame_meta().find_by_widget_id("split.compact.secondary").is_some()
    );
    driver.click_widget_id("split.compact.primary")?;
    assert_eq!(driver.state().app.document().active_sheet_id, Some(g_id));
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, initial_family_anchor);
    assert!(driver.state().app.split.inspector_pinned);

    driver.click_widget_id("split.close")?;
    assert!(!driver.state().app.split.enabled && !driver.state().app.split.inspector_pinned);
    assert!(split_targeting_parity(&driver.state().app).is_empty());
    Ok(())
}

#[test]
fn center_stage_portfolio_gallery_search_filter_and_open() -> BoxRes {
    let mut app = make_full_project_app()?;
    app.nav.gallery.open = true;
    let doc_clone = app.document().clone();
    app.nav.sync_gallery(&doc_clone);
    app.sync_views();

    let mut driver = make_stage_driver(StageHarness::new(app), ViewportMetrics::new(1120.0, 700.0, 1.0), Tokens::default());
    assert_eq!(driver.state().views.center_stage.last_active_mode, CenterStageMode::Gallery);
    assert!(
        driver.frame_meta().find_by_widget_id("gallery.card.g-1").is_some() && driver.frame_meta().find_by_widget_id("gallery.card.lay-1").is_some()
    );

    driver.click_widget_id("gallery.filter.graphs")?;
    assert_eq!(driver.state().app.nav.gallery.filter_folder, Some(SheetFolderKind::Graphs));
    assert!(
        driver.frame_meta().find_by_widget_id("gallery.card.g-1").is_some() && driver.frame_meta().find_by_widget_id("gallery.card.lay-1").is_none()
    );

    driver.click_widget_id("gallery.filter.all")?;
    driver.click_widget_id("gallery.search_input")?;
    driver.type_text("Figure")?;
    assert!(
        driver.frame_meta().find_by_widget_id("gallery.card.lay-1").is_some() && driver.frame_meta().find_by_widget_id("gallery.card.g-1").is_none()
    );

    driver.click_widget_id("gallery.card.lay-1")?;
    assert!(!driver.state().app.nav.gallery.open);
    assert_eq!(active_sid(&driver.state().app), Some("lay-1"));
    Ok(())
}

#[test]
fn center_stage_f6_cycles_split_panes_and_floating_notes() -> BoxRes {
    let mut app = make_full_project_app()?;
    app.execute_command("sheet.select", json!({ "sheet_id": "g-1" }))?;
    configure_split(&mut app, "col-1", "g-1");

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1360.0, 820.0, 1.0));
    let focus = |d: &EguiHumanPathDriver<'_, ShellTestState>| (d.state().app.nav.active_pane, d.state().views.center_stage.focused_split_pane);
    assert_eq!(focus(&driver), (ActiveWorkspacePane::MainCanvasOrGrid, SplitPaneSlot::Primary));

    driver.press_egui_key(Key::F6, Modifiers::NONE);
    assert_eq!(focus(&driver), (ActiveWorkspacePane::MainCanvasOrGrid, SplitPaneSlot::Secondary));

    driver.press_egui_key(Key::F6, Modifiers::NONE);
    assert_ne!(driver.state().app.nav.active_pane, ActiveWorkspacePane::MainCanvasOrGrid);

    let mut seen_notes = driver.state().app.nav.active_pane == ActiveWorkspacePane::FloatingNotes;
    for _ in 0..4 {
        driver.press_egui_key(Key::F6, Modifiers::NONE);
        if driver.state().app.nav.active_pane == ActiveWorkspacePane::FloatingNotes {
            seen_notes = true;
            break;
        }
    }
    assert!(seen_notes);

    for _ in 0..4 {
        if driver.state().app.nav.active_pane == ActiveWorkspacePane::MainCanvasOrGrid {
            break;
        }
        driver.press_egui_key(Key::F6, Modifiers::SHIFT);
    }
    assert_eq!(focus(&driver), (ActiveWorkspacePane::MainCanvasOrGrid, SplitPaneSlot::Secondary));
    driver.press_egui_key(Key::F6, Modifiers::SHIFT);
    assert_eq!(focus(&driver), (ActiveWorkspacePane::MainCanvasOrGrid, SplitPaneSlot::Primary));
    Ok(())
}

#[test]
fn center_stage_floating_note_clamped_reposition_resize_pin_collapse() -> BoxRes {
    let mut driver = select_and_stage_driver(make_full_project_app()?, "g-1", 960.0, 620.0)?;
    let stage = driver.state().report.primary_rect_pt.expect("stage rect");

    let drag_pt = widget_center(&driver, "floating_note.g-1.n1.drag_handle")?;
    driver.drag(drag_pt, pos2(stage.right() + 400.0, stage.bottom() + 400.0))?;
    let card = driver.frame_meta().find_by_widget_id("floating_note.g-1.n1.card").expect("card").clipped_rect;
    assert!(
        card.right() <= stage.right() + 1.0
            && card.bottom() <= stage.bottom() + 1.0
            && card.left() >= stage.left() - 1.0
            && card.top() >= stage.top() - 1.0
    );

    let resize_pt = widget_center(&driver, "floating_note.g-1.n1.resize_handle")?;
    driver.drag(resize_pt, pos2(stage.right() + 200.0, stage.bottom() + 200.0))?;
    let resized = driver.frame_meta().find_by_widget_id("floating_note.g-1.n1.card").expect("resized").clipped_rect;
    assert!(resized.right() <= stage.right() + 1.0 && resized.bottom() <= stage.bottom() + 1.0);

    driver.click_widget_id("floating_note.g-1.n1.pin")?;
    assert_eq!(driver.state().views.center_stage.note_pinned.get(&(SheetId::new("g-1"), String::from("n1"))).copied(), Some(true));
    driver.click_widget_id("floating_note.g-1.n1.collapse")?;
    assert!(driver.frame_meta().find_by_widget_id("floating_note.g-1.n1.card").expect("collapsed").clipped_rect.height() <= 28.0);
    Ok(())
}

#[test]
fn floating_note_human_path_create_edit_color_drag_collapse_undo_and_delete() -> BoxRes {
    let mut app = make_full_project_app()?;
    app.execute_command("sheet.select", json!({ "sheet_id": "col-1" }))?;
    app.sync_views();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    let col_id = SheetId::new("col-1");
    assert!(driver.state().app.document().data_sheet(&col_id).ok_or("missing col-1")?.floating_notes.is_empty());

    // 1. Create via Insert > Insert Object > Floating Note menu.
    driver.click_widget_id("menu.insert")?;
    driver.hover_widget_id("menu.insert.object")?;
    driver.click_widget_id("menu.sheet.addFloatingNote")?;
    let nid = first_note(&driver, "col-1")?.id.as_str().to_owned();
    let wid = |s: &str| format!("floating_note.col-1.{nid}.{s}");
    assert!(driver.frame_meta().find_by_widget_id(&wid("card")).is_some(), "floating note card not rendered");
    assert_clean_parity(&driver, "floating note created via Insert menu")?;

    // 2. Edit inline + Save.
    driver.click_widget_id(&wid("edit"))?;
    assert!(driver.frame_meta().find_by_widget_id(&wid("editor")).is_some(), "inline editor did not open");
    driver.click_widget_id(&wid("editor"))?;
    driver.press_egui_key(Key::A, Modifiers::COMMAND);
    driver.type_text("Verified dose-response baseline")?;
    driver.click_widget_id(&wid("save"))?;
    assert!(driver.state().views.center_stage.editing_floating_note.is_none());
    assert_eq!(first_note(&driver, "col-1")?.body_markdown, "Verified dose-response baseline");
    assert_eq!(first_note(&driver, "col-1")?.fill_color, FloatingNote::DEFAULT_FILL);

    // 3. Cycle note fill color (yellow -> blue -> green).
    for expected in [FloatingNote::BLUE_FILL, FloatingNote::GREEN_FILL] {
        driver.click_widget_id(&wid("color"))?;
        assert_eq!(first_note(&driver, "col-1")?.fill_color, expected);
    }

    // 4. Drag header & persist bounds_pt.
    let before = first_note(&driver, "col-1")?.bounds_pt;
    let drag_pt = widget_center(&driver, &wid("drag_handle"))?;
    driver.drag(drag_pt, pos2(drag_pt.x + 96.0, drag_pt.y + 64.0))?;
    let after = first_note(&driver, "col-1")?.bounds_pt;
    assert!((after.x - before.x).abs() > 20.0 && (after.y - before.y).abs() > 20.0);

    // 5. Collapse & persist minimized.
    driver.click_widget_id(&wid("collapse"))?;
    assert!(first_note(&driver, "col-1")?.minimized);
    assert!(driver.frame_meta().find_by_widget_id(&wid("card")).ok_or("collapsed card")?.clipped_rect.height() <= 28.0);

    // 6. Undo / Redo round-trip for collapse and drag.
    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert!(!first_note(&driver, "col-1")?.minimized);
    assert!(driver.frame_meta().find_by_widget_id(&wid("card")).ok_or("expanded card")?.clipped_rect.height() >= 70.0);

    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    let undo_b = first_note(&driver, "col-1")?.bounds_pt;
    assert!((undo_b.x - before.x).abs() <= 1.0 && (undo_b.y - before.y).abs() <= 1.0);

    driver.press_egui_key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    let redo_b = first_note(&driver, "col-1")?.bounds_pt;
    assert!((redo_b.x - after.x).abs() <= 1.0 && (redo_b.y - after.y).abs() <= 1.0);

    driver.press_egui_key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(first_note(&driver, "col-1")?.minimized);

    // 7. Delete + Undo/Redo.
    driver.click_widget_id(&wid("delete"))?;
    assert!(driver.state().app.document().data_sheet(&col_id).ok_or("missing col-1")?.floating_notes.is_empty());
    assert!(driver.frame_meta().find_by_widget_id(&wid("card")).is_none());

    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert_eq!(driver.state().app.document().data_sheet(&col_id).ok_or("missing col-1")?.floating_notes.len(), 1);
    driver.press_egui_key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(driver.state().app.document().data_sheet(&col_id).ok_or("missing col-1")?.floating_notes.is_empty());
    Ok(())
}

#[test]
fn center_stage_qol7_bottom_banners_diagnostic_clipping_and_linked() -> BoxRes {
    let mut driver = select_and_stage_driver(make_full_project_app()?, "res-1", 1120.0, 680.0)?;
    // R27.2: Switch Interpret to Methods so the bottom banner surfaces with its single inspect action + Dismiss.
    driver.state_mut().views.trailing_studio.results_tab = curvebook_ui_egui::egui_shell::trailing_studio::ResultsStudioTab::Methods;
    driver.run_settled();
    assert!((28.0..=36.0).contains(&driver.state().report.diagnostic_banner_rect_pt.expect("banner rect").height()));
    assert!(driver.frame_meta().find_by_widget_id("result.diagnostic_banner").is_some());
    assert!(driver.frame_meta().find_by_widget_id("result.diagnostic_banner.inspect").is_some());
    driver.click_widget_id("result.diagnostic_banner.dismiss")?;
    assert!(driver.state().report.diagnostic_banner_rect_pt.is_none());

    let app2 = ShellFixture::from_doc(make_full_project_app()?.document().clone())
        .with_doc_mut(|doc| {
            doc.graph_sheets[0].spec.x_axis.segments[0].min = Some(50.0);
            doc.graph_sheets[0].spec.x_axis.segments[0].max = Some(10.0);
        })
        .with_active_sheet("g-1")
        .into_app();
    let mut d2 = make_stage_driver(StageHarness::new(app2), ViewportMetrics::new(1120.0, 680.0, 1.0), Tokens::default());
    assert!(d2.frame_meta().find_by_widget_id("canvas.clipping_banner").is_some());
    d2.click_widget_id("canvas.clipping_banner.fit_range")?;
    let seg = &d2.state().app.document().graph_sheet(&SheetId::new("g-1")).unwrap().spec.x_axis.segments[0];
    assert_eq!((seg.min, seg.max), (None, None));

    let range = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 1, 0));
    let app3 = ShellFixture::from_doc(make_full_project_app()?.document().clone())
        .with_column_grid("col-src", "Source Cohort", 2, 4)
        .with_doc_mut(|doc| {
            doc.data_sheets[0].linked_regions.push(LinkedDataRegion {
                id: String::from("link-1"),
                spec: ImportLinkSpec {
                    source: LinkSource::InternalSheet { sheet_id: SheetId::new("col-src"), kind: InternalLinkKind::DataSheet, tab_id: None, range },
                    filter: ImportFilterSpec::default(),
                    placement: ImportPlacementSpec::default(),
                },
                target_range: range,
                owned_cells: None,
                provenance_summary: String::from("From Source Cohort"),
            });
        })
        .with_active_sheet("col-1")
        .into_app();
    let mut d3 = make_stage_driver(StageHarness::new(app3), ViewportMetrics::new(1120.0, 680.0, 1.0), Tokens::default());
    assert!(d3.frame_meta().find_by_widget_id("canvas.linked_banner").is_some());
    d3.click_widget_id("canvas.linked_banner.unlink")?;
    assert!(d3.state().app.document().data_sheet(&SheetId::new("col-1")).unwrap().linked_regions.is_empty());
    Ok(())
}

#[test]
fn center_stage_progress_modal_chrono_free_indeterminate_determinate_cancel() -> BoxRes {
    let mut app = make_full_project_app()?;
    app.egui_views.progress_modal = Some(ProgressModalState {
        operation_label: String::from("Opening CurveBook Archive"),
        detail: String::from("Parsing 48 sheets…"),
        progress_0_to_1: None,
        cancellable: true,
        cancel_requested: false,
    });
    let mut driver = make_stage_driver(StageHarness::new(app), ViewportMetrics::new(960.0, 600.0, 1.0), Tokens::default());
    assert!(
        driver.frame_meta().find_by_widget_id("modal.progress.backdrop").is_some()
            && driver.frame_meta().find_by_widget_id("modal.progress.card").is_some()
    );
    driver.state_mut().views.progress_modal.as_mut().unwrap().progress_0_to_1 = Some(0.42);
    driver.run_settled();
    driver.click_widget_id("modal.progress.cancel")?;
    assert!(driver.state().views.progress_modal.as_ref().unwrap().cancel_requested);
    Ok(())
}

#[test]
fn info_sheet_38_62_split_hook_badges_inline_edit_and_formatted_notes() -> BoxRes {
    struct InfoHarness {
        app: UiApp,
        info_view: InfoViewEguiState,
        intents: PendingUiIntents,
        table_w: f32,
        notes_w: f32,
        hooks: usize,
    }
    let mut app = make_full_project_app()?;
    app.execute_command("sheet.select", json!({ "sheet_id": "info-1" }))?;
    app.sync_views();
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        InfoHarness { app, info_view: InfoViewEguiState::default(), intents: PendingUiIntents::new(), table_w: 0.0, notes_w: 0.0, hooks: 0 },
        ViewportMetrics::new(1000.0, 640.0, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, st| {
            let tokens = Tokens::for_mode(st.app.theme.mode);
            let rep = render_info_view(ui, &st.app, &mut st.info_view, &tokens, true, meta, &mut st.intents);
            st.table_w = rep.table_rect_pt.map_or(0.0, |r| r.width());
            st.notes_w = rep.notes_rect_pt.map_or(0.0, |r| r.width());
            st.hooks = rep.hook_badge_count;
        },
    );
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.set_post_frame_hook(|st, settled| {
        if settled {
            assert!(st.intents.commit_if_settled(&mut st.app, false).is_ok());
        } else {
            st.intents.clear();
        }
    });
    driver.run_settled();

    let frac = driver.state().table_w / (driver.state().table_w + driver.state().notes_w).max(1.0);
    assert!((frac - 0.38).abs() < 0.03 && driver.state().hooks > 0);

    let div_pt = widget_center(&driver, "info.split_divider")?;
    driver.drag(div_pt, pos2(div_pt.x + 120.0, div_pt.y))?;
    assert!(driver.state().info_view.split_ratio > 0.45);
    let div_pt2 = widget_center(&driver, "info.split_divider")?;
    driver.click_at(div_pt2)?;
    driver.click_at(div_pt2)?;
    assert!((driver.state().info_view.split_ratio - 0.38).abs() < 0.02);

    driver.click_widget_id("info.const.0")?;
    driver.click_widget_id("info.const.0")?;
    assert_eq!(driver.state().info_view.editing_key.as_deref(), Some("conc"));
    driver.state_mut().info_view.editing_value = String::from("42.5");
    driver.run_settled();
    driver.click_widget_id("info.const.editor_save")?;
    assert_eq!(
        driver.state().app.document().info_sheet(&SheetId::new("info-1")).unwrap().get_constant("conc").unwrap().value,
        ConstantValue::Number(42.5)
    );

    driver.click_widget_id("info.format.bold")?;
    driver.click_widget_id("info.notes.preview_toggle")?;
    assert!(driver.state().info_view.notes_preview_mode);
    driver.click_widget_id("info.notes.preview_toggle")?;
    driver.click_widget_id("info.notes.save")?;
    assert!(driver.state().app.document().info_sheet(&SheetId::new("info-1")).unwrap().notes_markdown.contains("**bold**"));

    let hook_node = driver.frame_meta().find_by_widget_id("info.hook_badge.0").ok_or("missing info.hook_badge.0")?;
    assert_eq!(hook_node.role, "link");
    assert!(hook_node.unclipped_rect.height() >= 24.0);
    driver.click_widget_id("info.hook_badge.0")?;
    assert_ne!(active_sid(&driver.state().app), Some("info-1"));
    Ok(())
}

#[test]
fn result_sheet_multi_tab_cmd_t_navigation_ambiguity_blank_median_and_extract() -> BoxRes {
    struct ResHarness {
        app: UiApp,
        views: ResultsViewEguiState,
        intents: PendingUiIntents,
        header_h: f32,
        category: Option<ResultTabCategory>,
        has_ambiguity: bool,
        saw_nan: bool,
    }
    let mut app = make_full_project_app()?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res-1" }))?;
    app.sync_views();
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        ResHarness {
            app,
            views: ResultsViewEguiState::default(),
            intents: PendingUiIntents::new(),
            header_h: 0.0,
            category: None,
            has_ambiguity: false,
            saw_nan: false,
        },
        ViewportMetrics::new(1040.0, 640.0, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, st| {
            let tokens = Tokens::for_mode(st.app.theme.mode);
            let rep = render_results_view(ui, &st.app, &mut st.views, &tokens, true, meta, &mut st.intents);
            st.header_h = rep.header_rect_pt.map_or(0.0, |r| r.height());
            st.category = rep.active_tab_category;
            st.has_ambiguity = rep.has_ambiguity_callout;
            st.saw_nan |= meta.entries.iter().any(|e| e.label.contains("NaN"));
        },
    );
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.set_post_frame_hook(|st, settled| {
        if settled {
            assert!(st.intents.commit_if_settled(&mut st.app, false).is_ok());
        } else {
            st.intents.clear();
        }
    });
    driver.run_settled();

    assert!(
        (driver.state().header_h - 32.0).abs() < 1.0
            && driver.state().category == Some(ResultTabCategory::InferentialReport)
            && !driver.state().saw_nan
    );

    driver.click_widget_id("result.section.0")?;
    assert!(!driver.state().views.collapsed_sections.is_empty());
    driver.click_widget_id("result.section.0")?;
    assert!(driver.state().views.collapsed_sections.is_empty());

    let tab1_id = driver.state().app.document().result_sheet(&SheetId::new("res-1")).unwrap().tabs[1].id.clone();
    driver.click_widget_id(&format!("result.tab.{tab1_id}"))?;
    assert_eq!(driver.state().app.canvas_dialogs.result_view.active_tab_index, 1);
    assert!(driver.state().has_ambiguity && driver.frame_meta().find_by_widget_id("result.ambiguity_callout").is_some());

    driver.press_egui_key(Key::PageDown, Modifiers::CTRL);
    assert_eq!(driver.state().app.canvas_dialogs.result_view.active_tab_index, 2);
    assert_eq!(driver.state().category, Some(ResultTabCategory::PlotReadyMatrix));
    assert!(driver.frame_meta().find_by_widget_id("result.new_graph_from_tab").is_some());

    driver.press_egui_key(Key::PageUp, Modifiers::CTRL);
    assert_eq!(driver.state().app.canvas_dialogs.result_view.active_tab_index, 1);
    assert!(driver.frame_meta().find_by_widget_id("result.edit_params").is_none(), "R27.2: active result omits header result.edit_params");
    Ok(())
}

fn add_model_eq_annotation(gs: &mut GraphSheet, result_id: &str) {
    gs.initialized = true;
    gs.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new(result_id),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(24.0, 24.0, 120.0, 36.0),
        font_size_pt: 11.0,
        bordered: true,
    });
}

#[test]
fn r10_41_result_sheet_source_and_graph_navigation_single_multi_and_hidden() -> BoxRes {
    let base_doc = make_full_project_app()?.document().clone();
    let base_tabs = base_doc.result_sheets[0].tabs.clone();
    let multi_kind = AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
        zero_anchor: NormalizeAnchor::FixedValue(0.0),
        hundred_anchor: NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("col-2"), data_set_index: 0 }),
        output_percent: true,
        per_data_set: false,
    });

    let doc = ShellFixture::from_doc(base_doc)
        .with_column_grid("col-2", "Control Baseline", 2, 4)
        .with_doc_mut(|doc| {
            let orphan_spec = AnalysisSpec::new_imported_snapshot("res-orphan", None, "Imported Summary").unwrap();
            let mut res_orphan = ResultSheet::new_imported(orphan_spec, "pzfx", "Imported Summary", "Read-only snapshot").unwrap();
            res_orphan.tabs = base_tabs[..1].to_vec();
            doc.result_sheets.push(res_orphan);
        })
        .with_result("res-linked-one", "res-linked-one", "col-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |rs| {
            rs.status = ResultStatus::UpToDate;
            rs.tabs = base_tabs.clone();
        })
        .with_graph_custom("g-overlay-1", "Cohort Summary Plot", "col-1", |gs| add_model_eq_annotation(gs, "res-linked-one"))
        .with_result("res-multi", "res-multi", "col-1", multi_kind, |rs| {
            rs.status = ResultStatus::UpToDate;
            rs.tabs = base_tabs;
        })
        .with_graph_custom("g-multi-overlay", "Normalized Overlay", "col-1", |gs| add_model_eq_annotation(gs, "res-multi"))
        .with_graph_custom("g-multi-direct", "Direct Result Plot", "col-1", |gs| {
            gs.initialized = true;
            gs.spec.primary_source_sheet_id = SheetId::new("res-multi");
            gs.spec.series[0].source_sheet_id = SheetId::new("res-multi");
        })
        .with_active_sheet("res-orphan")
        .into_doc();

    // Resolver matrix before driving rendered controls.
    for (rid, exp_srcs, exp_graphs) in [
        ("res-orphan", &[][..], &[][..]),
        ("res-1", &["col-1"][..], &[][..]),
        ("res-linked-one", &["col-1"][..], &["g-overlay-1"][..]),
        ("res-multi", &["col-1", "col-2"][..], &["g-multi-overlay", "g-multi-direct"][..]),
    ] {
        let rs = doc.result_sheet(&SheetId::new(rid)).ok_or(rid)?;
        let srcs: Vec<_> = exp_srcs.iter().map(|s| SheetId::new(*s)).collect();
        let graphs: Vec<_> = exp_graphs.iter().map(|s| SheetId::new(*s)).collect();
        assert_eq!(resolve_linked_source_sheets(&doc, rs), srcs, "{rid} sources");
        assert_eq!(resolve_linked_graphs(&doc, rs), graphs, "{rid} graphs");
    }

    let app = ShellFixture::from_doc(doc).into_app();
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(app).with_commit_all(), ViewportMetrics::new(1280.0, 760.0, 1.0), Tokens::default());

    // A. Orphan -> both actions hidden.
    assert!(driver.frame_meta().find_by_widget_id("result.view_source_data").is_none());
    assert!(driver.frame_meta().find_by_widget_id("result.view_graph").is_none());

    // B. Single source, no linked graph -> direct source nav, graph hidden.
    select_sheet_and_settle(&mut driver, "res-1")?;
    assert!(driver.frame_meta().find_by_widget_id("result.view_source_data").is_some());
    assert!(driver.frame_meta().find_by_widget_id("result.view_graph").is_none());
    driver.click_widget_id("result.view_source_data")?;
    assert_eq!(active_sid(&driver.state().app), Some("col-1"));

    // C. Single source + single overlay graph -> both navigate directly.
    select_sheet_and_settle(&mut driver, "res-linked-one")?;
    assert!(driver.frame_meta().find_by_widget_id("result.view_source_data").is_some());
    assert!(driver.frame_meta().find_by_widget_id("result.view_graph").is_some());
    driver.click_widget_id("result.view_graph")?;
    assert_eq!(active_sid(&driver.state().app), Some("g-overlay-1"));

    // D. Multi-source & multi-graph -> dropdown chooser popups.
    for (btn, popup, opts, pick, target, label) in [
        (
            "result.view_source_data",
            "popup.result.view_source_data",
            ["result.view_source_data.opt.col-1", "result.view_source_data.opt.col-2"],
            "result.view_source_data.opt.col-2",
            "col-2",
            "result multi-source chooser popup",
        ),
        (
            "result.view_graph",
            "popup.result.view_graph",
            ["result.view_graph.opt.g-multi-overlay", "result.view_graph.opt.g-multi-direct"],
            "result.view_graph.opt.g-multi-direct",
            "g-multi-direct",
            "result multi-graph chooser popup",
        ),
    ] {
        select_sheet_and_settle(&mut driver, "res-multi")?;
        driver.click_widget_id(btn)?;
        assert_eq!(driver.frame_meta().find_by_widget_id(popup).ok_or(popup)?.z_layer, ZLayer::DropdownMenu);
        for opt in opts {
            assert!(driver.frame_meta().find_by_widget_id(opt).is_some(), "missing {opt}");
        }
        assert_clean_parity(&driver, label)?;
        driver.click_widget_id(pick)?;
        assert_eq!(active_sid(&driver.state().app), Some(target));
    }

    // E. Narrow 640x420 German PlotReadyMatrix tab stays overlap/bleed-free.
    select_sheet_and_settle(&mut driver, "res-multi")?;
    assert_eq!(driver.state_mut().app.set_locale("de"), "de");
    driver.state_mut().app.canvas_dialogs.result_view.active_tab_index = 2;
    driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.0));
    driver.run_settled();
    for wid in ["result.view_source_data", "result.view_graph", "result.new_graph_from_tab"] {
        assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "missing {wid}");
    }
    assert_clean_parity(&driver, "result links + new_graph_from_tab 640x420 de")?;
    Ok(())
}

struct CanvasHarness {
    app: UiApp,
    view: CanvasViewEguiState,
    intents: PendingUiIntents,
    paper_rect: Option<Rect>,
    km_rect: Option<Rect>,
    eq_count: usize,
    breadcrumb: bool,
    colorbar_hovered: bool,
}

fn make_canvas_driver(app: UiApp, w: f64, h: f64) -> EguiHumanPathDriver<'static, CanvasHarness> {
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        CanvasHarness {
            app,
            view: CanvasViewEguiState::default(),
            intents: PendingUiIntents::new(),
            paper_rect: None,
            km_rect: None,
            eq_count: 0,
            breadcrumb: false,
            colorbar_hovered: false,
        },
        ViewportMetrics::new(w, h, 1.0),
        Tokens::default(),
        build_driver_font_definitions(),
        |ui, meta, st| {
            let tokens = Tokens::for_mode(st.app.theme.mode);
            let rep = render_canvas_view(
                ui,
                &st.app,
                &mut st.view,
                CanvasViewContext { tokens: &tokens, enabled: true, is_secondary_split: false },
                meta,
                &mut st.intents,
            );
            st.paper_rect = rep.paper_rect_pt;
            st.km_rect = rep.km_track_rect_pt;
            st.eq_count = rep.tex_equation_rects_pt.len();
            st.breadcrumb = rep.layout_breadcrumb_shown;
            st.colorbar_hovered = rep.colorbar_hovered;
        },
    );
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.set_post_frame_hook(|st, settled| {
        if settled {
            assert!(st.intents.commit_if_settled(&mut st.app, false).is_ok());
        } else {
            st.intents.clear();
        }
    });
    driver.run_settled();
    driver
}

#[test]
fn canvas_view_async_raster_hover_pairwise_cld_km_tex_layout_drilldown() -> BoxRes {
    let app = ShellFixture::from_doc(make_full_project_app()?.document().clone())
        .with_survival("surv-1", "Survival Study", "Time", &[2.0, 4.0, 7.0, 10.0], &[&[1.0, 1.0, 1.0, 1.0], &[1.0, 0.0, 1.0, 0.0]])
        .with_graph_custom("g-surv", "KM Plot", "surv-1", |gs| {
            gs.initialized = true;
            gs.spec.survival_number_at_risk = true;
        })
        .with_result(
            "res-nl",
            "res-nl",
            "col-1",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_inhibitor_vs_response_3pl"))),
            |rs| {
                rs.status = ResultStatus::UpToDate;
                rs.scalars = [("Bottom", 5.0), ("Top", 95.0), ("LogIC50", -6.2)]
                    .into_iter()
                    .map(|(k, v)| ResultScalarEntry { key: k.to_owned(), data_set_index: Some(0), value: v, units: None })
                    .collect();
                rs.fitted_curves = vec![FittedCurveOverlay {
                    equation_id: String::from("log_inhibitor_vs_response_3pl"),
                    converged: true,
                    ambiguous: false,
                    data_set_index: 0,
                    points: vec![CurveSamplePoint { x: 0.0, y: 95.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }],
                }];
            },
        )
        .with_doc_mut(|doc| {
            if let Some(ds) = doc.data_sheet_mut(&SheetId::new("surv-1"))
                && let TableArchetype::Survival(ref mut surv) = ds.archetype
            {
                surv.cohorts[0].title = String::from("Placebo");
                surv.cohorts[1].title = String::from("Drug");
            }
            doc.graph_sheets[0].spec.annotations.push(GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("res-nl"),
                data_set_index: 0,
                mode: EquationDisplayMode::Substituted,
                bounds_pt: RectPt::new(140.0, 28.0, 140.0, 48.0),
                font_size_pt: 11.0,
                bordered: true,
            });
            doc.graph_sheets[0].spec.comparisons = (0..7)
                .map(|i| PairwiseBracketSpec {
                    result_sheet_id: SheetId::new("res-1"),
                    group_a: 0,
                    group_b: (i % 2) + 1,
                    style: Default::default(),
                    label_mode: Default::default(),
                    hide_if_non_significant: false,
                    stroke_width_pt: 1.0,
                    font_size_pt: 9.0,
                    bracket_step_pt: 10.0,
                })
                .collect();
        })
        .with_active_sheet("g-1")
        .into_app();

    let mut driver = make_canvas_driver(app, 1120.0, 740.0);
    for _ in 0..40 {
        if driver.state().view.slot.cached_texture.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        driver.run_settled();
    }
    assert!(driver.state().view.slot.cached_texture.is_some() && driver.state().eq_count >= 1);
    assert!(driver.frame_meta().find_by_widget_id("canvas.tex_equation.0").is_some());
    assert_clean_parity(&driver, "canvas.tex_equation")?;

    let paper = driver.state().paper_rect.expect("paper rect");
    let scene = driver.state().app.session().render_sheet_scene(&SheetId::new("g-1"))?;
    let first_pt = scene.plotted_points.first().expect("plotted point");
    let screen_pt = pos2(
        paper.left() + (first_pt.center_pt.x as f32 / scene.width_pt as f32) * paper.width(),
        paper.top() + (first_pt.center_pt.y as f32 / scene.height_pt as f32) * paper.height(),
    );
    driver.hover_at(screen_pt)?;
    assert_eq!(driver.state().view.hover_readout.clone().expect("hover").point_index, Some(0));
    driver.click_at(screen_pt)?;
    assert_eq!(driver.state().app.brushed_cell.as_ref().map(|c| c.row), Some(first_pt.source_cell.row));

    let cld_node = driver.frame_meta().find_by_widget_id("canvas.pairwise_cld_recommend").ok_or("missing canvas.pairwise_cld_recommend")?;
    assert_eq!(cld_node.role, "link");
    assert!(cld_node.unclipped_rect.height() >= 24.0);
    driver.click_widget_id("canvas.pairwise_cld_recommend")?;
    assert!(driver.state().app.document().graph_sheet(&SheetId::new("g-1")).unwrap().spec.compact_letter_display.is_some());

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "g-surv" }))?;
    driver.run_settled();
    assert!(
        driver.state().km_rect.is_some()
            && driver.frame_meta().find_by_widget_id("canvas.km_number_at_risk").is_some()
            && driver.state().view.km_at_risk_rows >= 2
    );
    assert_clean_parity(&driver, "canvas.km_number_at_risk")?;

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "lay-1" }))?;
    driver.run_settled();
    for _ in 0..24 {
        if !driver.state().view.slot.rendering_in_flight {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        driver.run_settled();
    }
    let p0_center = widget_center(&driver, "canvas.layout_panel.0")?;
    driver.drag(p0_center, pos2(p0_center.x + 8.0, p0_center.y + 1.0))?;
    assert!(driver.state().view.last_snap_readout.as_deref().is_some_and(|s| s.contains("0.1 pt")));

    let p0_center2 = widget_center(&driver, "canvas.layout_panel.0")?;
    driver.click_at(p0_center2)?;
    driver.click_at(p0_center2)?;
    assert_eq!(active_sid(&driver.state().app), Some("g-1"));
    assert!(driver.state().breadcrumb);

    driver.click_widget_id("canvas.return_to_layout")?;
    assert_eq!(active_sid(&driver.state().app), Some("lay-1"));
    Ok(())
}

#[test]
fn canvas_view_heatmap_colorbar_hover_readout() -> BoxRes {
    let app = ShellFixture::from_doc(make_full_project_app()?.document().clone())
        .with_graph("g-heat", "Corr Heatmap", "col-1", Some(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)), true)
        .with_active_sheet("g-heat")
        .into_app();
    let mut driver = make_canvas_driver(app, 980.0, 680.0);

    let paper = driver.state().paper_rect.expect("heatmap paper rect");
    let scene = driver.state().app.session().render_sheet_scene(&SheetId::new("g-heat"))?;
    let cb_rect = scene.primitives.iter().find_map(|p| {
        let curvebook_chart::ScenePrimitive::Path { path, fill: Some(_), .. } = p else { return None };
        let pts: Vec<(f64, f64)> = path
            .commands
            .iter()
            .filter_map(|c| match c {
                curvebook_chart::PathCmd::MoveTo(pt) | curvebook_chart::PathCmd::LineTo(pt) => Some((pt.x, pt.y)),
                _ => None,
            })
            .collect();
        if pts.len() < 4 {
            return None;
        }
        let (x0, x1) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &(x, _)| (lo.min(x), hi.max(x)));
        let (y0, y1) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &(_, y)| (lo.min(y), hi.max(y)));
        (x1 - x0 <= 24.0 && y1 - y0 >= 40.0 && x0 >= scene.plot_rect_pt.x + scene.plot_rect_pt.width * 0.5).then_some((x0, x1, y0, y1))
    });

    if let Some((x0, x1, y0, y1)) = cb_rect {
        let cx = ((x0 + x1) * 0.5) as f32 / scene.width_pt as f32 * paper.width() + paper.left();
        let cy = ((y0 + y1) * 0.5) as f32 / scene.height_pt as f32 * paper.height() + paper.top();
        driver.hover_at(pos2(cx, cy))?;
        assert!(driver.state().colorbar_hovered);
        assert!(driver.state().view.hover_readout.as_ref().is_some_and(|h| h.value_summary.contains('#')));
    }
    Ok(())
}

#[test]
fn grid_core_arrow_down_nav_zero_1m_clone_fast() -> BoxRes {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1_000, 1_000)?;
    for c in 0..4 {
        for r in 0..20 {
            table.data_sets[c].cells[r][0] = Cell::number((r + 1) as f64);
        }
    }
    let mut app = ShellFixture::default_project()
        .with_data_sheet(DataSheet::new("col-1m", "One Million Cell Sheet", TableArchetype::Column(table))?)
        .with_active_sheet("col-1m")
        .into_app();

    let start = Instant::now();
    for _ in 0..10 {
        let outcome = curvebook_ui_egui::grid_view::handle_grid_key_down(&mut app, "ArrowDown", KeyModifiers::default())?;
        assert!(outcome.handled);
    }
    assert_eq!(app.grid.tool.active.map(|c| c.row), Some(10));
    assert!(start.elapsed().as_secs_f64() < 2.0);
    Ok(())
}

#[test]
fn all_beta_locales_and_viewports_pass_parity_and_scrollbar_non_overlap() -> BoxRes {
    for locale in BETA_LOCALE_CODES {
        for target in ["info-1", "res-1", "g-1", "gallery"] {
            for vp in [ViewportMetrics::new(640.0, 420.0, 1.0), ViewportMetrics::new(1440.0, 600.0, 1.0)] {
                let mut app = make_full_project_app()?;
                assert_eq!(app.set_locale(locale), locale);
                if target == "gallery" {
                    app.nav.gallery.open = true;
                    let doc_clone = app.document().clone();
                    app.nav.sync_gallery(&doc_clone);
                } else {
                    app.execute_command("sheet.select", json!({ "sheet_id": target }))?;
                }
                app.sync_views();
                let driver = make_stage_driver(StageHarness::new(app), vp, Tokens::for_mode(UiThemeMode::Light));
                assert_clean_parity(&driver, &format!("locale={locale} mode={target} vp={vp:?}"))?;
            }
        }
    }
    Ok(())
}

#[test]
fn result_sheet_wide_tabs_many_sections_and_clipped_columns_pass_parity() -> BoxRes {
    let titles = [
        "ANOVA summary",
        "Multiple Comparisons — BH FDR-adjusted q values",
        "Comparison of survival curves & hazard ratios",
        "Homoscedasticity & Residual Diagnostics",
        "Bootstrap Parameter Confidence Intervals",
        "Covariance & Leverage Diagnostics",
    ];
    let wide_tabs: Vec<ResultTab> = titles
        .into_iter()
        .enumerate()
        .map(|(i, title)| {
            let (mut row_labels, mut rows) = (Vec::new(), Vec::new());
            for r in 0..28 {
                if r % 5 == 0 {
                    row_labels.push(format!("Section {r} — Omnibus Diagnostic Metrics & Subgroup Totals"));
                    rows.push(vec![ResultCell::Empty; 14]);
                } else {
                    row_labels.push(format!("Long Diagnostic Metric Row Label Number {r}"));
                    rows.push((0..14).map(|c| num_cell(100.1234 + (r * 10 + c) as f64)).collect());
                }
            }
            ResultTab {
                id: format!("wide-tab-{i}"),
                title: title.to_owned(),
                kind: if i % 2 == 0 { ResultTabKind::MainSummary } else { ResultTabKind::MultipleComparisons },
                column_headers: (0..14).map(|c| format!("Parameter Column {c}")).collect(),
                row_labels,
                rows,
                footnotes: vec![String::from("Footnote: Extended multi-line explanatory note verifying horizontal wrapping inside ResultSheet body without horizontal clip bleed.")],
            }
        })
        .collect();
    let app = ShellFixture::from_doc(make_full_project_app()?.document().clone())
        .with_doc_mut(|doc| {
            if let Some(rs) = doc.result_sheet_mut(&SheetId::new("res-1")) {
                rs.tabs = wide_tabs;
            }
        })
        .with_active_sheet("res-1")
        .into_app();

    for vp in [ViewportMetrics::new(640.0, 420.0, 1.0), ViewportMetrics::new(1440.0, 600.0, 1.0)] {
        let mut stage_app = app.clone();
        stage_app.sync_views();
        let mut driver = make_stage_driver(StageHarness::new(stage_app), vp, Tokens::for_mode(UiThemeMode::Light));
        assert_clean_parity(&driver, &format!("result sheet {vp:?}"))?;
        for entry in &driver.frame_meta().entries {
            if entry.widget_id.starts_with("result.tab.") && !entry.widget_id.starts_with("result.tab.overflow.") {
                let is_active = entry.value.as_ref().and_then(|v| v.get("selected")).and_then(serde_json::Value::as_bool) == Some(true);
                let max_expected = if is_active { ((vp.logical_width as f32) * 0.55).max(200.0) } else { 205.0_f32 };
                assert!(
                    entry.clipped_rect.width() <= max_expected,
                    "tab {} width {} exceeded content cap {max_expected}",
                    entry.widget_id,
                    entry.clipped_rect.width()
                );
            }
        }
        if driver.frame_meta().find_by_widget_id("result.tabs.overflow").is_some_and(|e| e.enabled) {
            driver.click_widget_id("result.tabs.overflow")?;
            assert_clean_parity(&driver, &format!("overflow open {vp:?}"))?;
            let first_ov = driver
                .frame_meta()
                .entries
                .iter()
                .find(|e| e.widget_id.starts_with("result.tab.overflow."))
                .map(|e| e.widget_id.clone())
                .expect("overflow item");
            driver.click_widget_id(&first_ov)?;
            assert_clean_parity(&driver, &format!("post-overflow {vp:?}"))?;
        }
    }
    Ok(())
}

#[test]
fn da_05_06_result_tabs_overflow_escape_disabled_reset_and_scroll() -> BoxRes {
    let many_tabs: Vec<ResultTab> = (0..18)
        .map(|i| {
            make_tab(
                &format!("ov-tab-{i}"),
                &format!("Result Analysis Summary Tab Number {i}"),
                ResultTabKind::MainSummary,
                &["Metric", "Value"],
                &["Row 1"],
                vec![vec![ResultCell::Text(format!("m{i}")), num_cell(i as f64)]],
                &[],
            )
        })
        .collect();
    let app = ShellFixture::from_doc(make_full_project_app()?.document().clone())
        .with_doc_mut(|doc| {
            if let Some(rs) = doc.result_sheet_mut(&SheetId::new("res-1")) {
                rs.tabs = many_tabs;
            }
        })
        .with_active_sheet("res-1")
        .into_app();

    let mut driver = make_stage_driver(StageHarness::new(app), ViewportMetrics::new(640.0, 420.0, 1.0), Tokens::default());
    driver.click_widget_id("result.tabs.overflow")?;
    assert!(driver.frame_meta().find_by_widget_id("popup.result.tabs.overflow").expect("popup").unclipped_rect.height() <= 270.0);

    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(driver.frame_meta().find_by_widget_id("popup.result.tabs.overflow").is_none() && !driver.state().views.results_view.tab_overflow_open);

    driver.click_widget_id("result.tabs.overflow")?;
    assert!(driver.state().views.results_view.tab_overflow_open);
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::About;
    driver.run_settled();
    assert!(!driver.state().views.results_view.tab_overflow_open);
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::None;
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("popup.result.tabs.overflow").is_none());
    Ok(())
}

#[test]
fn r20_4_fit_zoom_contract_and_wcag_258_spacing_equivalent_verification() -> BoxRes {
    let mut app = make_full_project_app()?;
    app.execute_command("sheet.select", json!({ "sheet_id": "g-1" }))?;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    assert!(driver.state().app.egui_views.canvas_view.fit_zoom_active);
    let paper_wide = driver.state().app.egui_views.canvas_view.last_paper_rect_pt.expect("wide paper");
    driver.set_viewport(ViewportMetrics::new(1040.0, 680.0, 1.0));
    driver.run_settled();
    let paper_narrow = driver.state().app.egui_views.canvas_view.last_paper_rect_pt.expect("narrow paper");
    assert!(
        driver.state().app.egui_views.canvas_view.fit_zoom_active
            && (paper_narrow.width() < paper_wide.width() - 5.0 || paper_narrow.height() < paper_wide.height() - 5.0)
    );

    driver.click_widget_id("status.zoom.in")?;
    assert!(!driver.state().app.egui_views.canvas_view.fit_zoom_active);
    let manual_zoom = driver.state().app.canvas_dialogs.canvas.zoom;
    driver.set_viewport(ViewportMetrics::new(1280.0, 820.0, 1.0));
    driver.run_settled();
    assert!(!driver.state().app.egui_views.canvas_view.fit_zoom_active && (driver.state().app.canvas_dialogs.canvas.zoom - manual_zoom).abs() < 1e-4);
    driver.click_widget_id("status.zoom.fit")?;
    assert!(driver.state().app.egui_views.canvas_view.fit_zoom_active);

    select_nav_kind_filter(&mut driver, "nav.chip.layouts")?;
    driver.click_widget_id("nav.sheet.lay-1")?;
    assert!(driver.state().app.egui_views.canvas_view.fit_zoom_active);
    for wid in ["inspector.layout.panel.width_pt", "inspector.layout.panel.height_pt"] {
        let r = driver.frame_meta().find_by_widget_id(wid).unwrap_or_else(|| panic!("missing {wid}")).clipped_rect;
        assert!(r.width() >= 24.0 && r.height() >= 24.0, "{wid}: {r:?}");
    }

    select_nav_kind_filter(&mut driver, "nav.chip.all")?;
    for wid in ["nav.sheet.col-1", "toolbar.split", "toolbar.split.preset.data_graph"] {
        driver.click_widget_id(wid)?;
    }
    let meta = driver.frame_meta();
    let splitters: Vec<_> = meta.entries.iter().filter(|e| e.enabled && e.role.eq_ignore_ascii_case("splitter")).collect();
    assert!(!splitters.is_empty());
    for sp in &splitters {
        for other in &meta.entries {
            if !other.enabled
                || other.widget_id == sp.widget_id
                || other.z_layer != sp.z_layer
                || matches!(other.role.to_ascii_lowercase().as_str(), "region" | "label" | "heading" | "group" | "gridcell")
            {
                continue;
            }
            let overlap = sp.clipped_rect.intersect(other.clipped_rect);
            assert!(overlap.width() <= 1.0 || overlap.height() <= 1.0, "splitter `{}` overlaps `{}`", sp.widget_id, other.widget_id);
        }
    }

    driver.state_mut().app.canvas_dialogs.active_dialog =
        ActiveDialog::FormatImage { sheet_id: SheetId::new("g-1"), target_index: 0, is_layout: false };
    driver.run_settled();
    for wid in ["format_image.width_pt", "format_image.height_pt", "format_image.rotation_deg"] {
        let r = driver.frame_meta().find_by_widget_id(wid).unwrap_or_else(|| panic!("missing {wid}")).clipped_rect;
        assert!(r.width() >= 24.0 && r.height() >= 24.0, "{wid}: {r:?}");
    }
    Ok(())
}

#[test]
fn aud_08_09_13_canvas_rulers_equation_tex_find_bar_and_split_results() -> BoxRes {
    use crate::helpers::{click_input, run_egui_pass_with_ctx};

    // 1. ui.zoom.fitSheet resets per-sheet pan_pt; compute_ruler_ticks 1-2-5 increments & wide pan.
    let (mut gapp, gds) = crate::helpers::seed_xy_app(&[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0]);
    gapp.execute_command("graph.create", json!({ "sheet_id": "g-fit", "data_sheet_id": gds.as_str(), "kind": "xy", "initialized": true }))?;
    gapp.execute_command("sheet.select", json!({ "sheet_id": "g-fit" }))?;
    gapp.egui_views.canvas_view.pan_pt = [40.0, -25.0];
    gapp.egui_views
        .canvas_view
        .sheet_viewports
        .insert(SheetId::new("g-fit"), CanvasPerSheetViewportState { pan_pt: [40.0, -25.0], ..Default::default() });
    assert!(handle_control_line(&mut gapp, r#"{"id":"f","method":"ui.zoom.fitSheet"}"#).contains("\"ok\":true"));
    assert_eq!(
        (gapp.egui_views.canvas_view.pan_pt, gapp.egui_views.canvas_view.sheet_viewports.get(&SheetId::new("g-fit")).map(|v| v.pan_pt)),
        ([0.0, 0.0], Some([0.0, 0.0]))
    );
    let low = compute_ruler_ticks(0.0, 0.0, 400.0, 0.25, curvebook_tools::canvas::PhysicalUnit::Inches);
    assert!(low.len() >= 2 && low[0].1 == 0 && low[1].1 == 2 && (low[1].0 - 36.0).abs() < 1e-3);
    assert!(compute_ruler_ticks(-3000.0, 0.0, 600.0, 1.0, curvebook_tools::canvas::PhysicalUnit::Inches).first().is_some_and(|t| t.1 > 32));

    // 2. Live TeX parity for SimpleLogistic, Linear fixed_point, Custom DSL <B>, and Spline/GLM ROC suppression.
    let roc = FittedCurveOverlay {
        equation_id: "ROC".into(),
        data_set_index: 0,
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 0.0, y: 0.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 1.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    };
    let mut nls = NonlinearFitSpec::new("custom_dsl");
    nls.custom_dsl = Some("<A>Y = a*X\n<B>Y = b*X + c".into());
    let mut eq_fx = ShellFixture::new("Eq")
        .with_data_sheet(DataSheet::new("d-xy", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 4)?))?)
        .with_graph("g-xy", "g-xy", "d-xy", None, true);
    for (id, kind, scalars, curve) in [
        (
            "r-log",
            AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default()),
            &[("beta0", -2.5, 0), ("beta1", 0.0001234, 0), ("AIC", 42.0, 0)][..],
            Some(roc.clone()),
        ),
        (
            "r-lin",
            AnalysisKind::LinearRegression(LinearRegressionSpec { force_through_origin: true, fixed_point: Some((1.0, 5.0)), ..Default::default() }),
            &[("Slope", 2.0, 0), ("YIntercept", 3.0, 0)][..],
            None,
        ),
        ("r-nl", AnalysisKind::NonlinearRegression(Box::new(nls)), &[("b", 4.0, 1), ("c", 7.0, 1)][..], None),
        (
            "r-sp",
            AnalysisKind::FitSplineLowess(SplineLowessSpec::default()),
            &[][..],
            Some(FittedCurveOverlay { equation_id: "lowess".into(), ..roc.clone() }),
        ),
        (
            "r-glm",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 0,
                predictor_columns: vec![1],
                reference_levels: vec![],
                compute_vif: false,
                ..GlmSpec::default()
            }),
            &[("beta0", -1.0, 0), ("beta1", 0.5, 0)][..],
            Some(roc),
        ),
    ] {
        eq_fx = eq_fx.with_result(id, id, "d-xy", kind, |r| {
            r.status = ResultStatus::UpToDate;
            r.scalars =
                scalars.iter().map(|&(k, v, dsi)| ResultScalarEntry { key: k.into(), value: v, units: None, data_set_index: Some(dsi) }).collect();
            if let Some(c) = curve {
                r.fitted_curves.push(c);
            }
        });
    }
    let eq_doc = eq_fx.into_doc();
    let lt = resolve_live_equation_tex(&eq_doc, &SheetId::new("r-log"), 0, EquationDisplayMode::Substituted).ok_or("log tex")?;
    assert!(lt.contains("P(Y=1)") && lt.contains("0.0001234") && !lt.contains("AIC"));
    assert!(resolve_live_equation_tex(&eq_doc, &SheetId::new("r-lin"), 0, EquationDisplayMode::Substituted).unwrap().contains("+ 3"));
    let nlt = resolve_live_equation_tex(&eq_doc, &SheetId::new("r-nl"), 1, EquationDisplayMode::Substituted).unwrap();
    assert!(nlt.contains('4') && nlt.contains('7'));
    assert!(resolve_live_equation_tex(&eq_doc, &SheetId::new("r-sp"), 0, EquationDisplayMode::Substituted).is_none());
    assert!(resolve_live_equation_tex(&eq_doc, &SheetId::new("r-glm"), 0, EquationDisplayMode::Substituted).is_none());
    let mut eq_dlg = InsertModelEquationDialogState::default();
    eq_dlg.open_for_graph(&eq_doc.graph_sheets[0], &eq_doc);
    assert!(
        eq_dlg.available_result_ids.contains(&SheetId::new("r-log"))
            && !eq_dlg.available_result_ids.contains(&SheetId::new("r-sp"))
            && !eq_dlg.available_result_ids.contains(&SheetId::new("r-glm"))
    );

    // 3. Locale find (XY/Survival/Frame-1), ResultSheet find/formatter/collapsed rows, split tab sync & copy, find bar open bool.
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, 1, 2)?;
    (xy.x_title, xy.x_cells[0][0], xy.data_sets[0].cells[1][0]) = ("Conc_uM".into(), Cell::number(12.5), Cell::number(42.5));
    let ds_xy = DataSheet::new("ds-xy-f", "XY", TableArchetype::Xy(xy))?;
    let de = LocalePreset::for_locale("de");
    assert_eq!(
        find_matches_in_data_sheet_with_locale(&ds_xy, "conc_um", false, true, &de),
        vec![DataSheetFindMatch::ColumnTitle { col: X_OR_TIME_COL_SENTINEL }]
    );
    assert_eq!(
        find_matches_in_data_sheet_with_locale(&ds_xy, "12,5", false, true, &de),
        vec![DataSheetFindMatch::Cell(GridCellCoord::new(0, X_OR_TIME_COL_SENTINEL, 0))]
    );
    assert_eq!(find_matches_in_data_sheet_cached(7, &ds_xy, "42,5", false, true, &de), vec![DataSheetFindMatch::Cell(GridCellCoord::new(1, 0, 0))]);
    let mut surv = SurvivalTable::new(1, 2)?;
    (surv.time_title, surv.times[1]) = ("FollowUpDays".into(), Cell::number(90.0));
    let ds_s = DataSheet::new("ds-s-f", "Surv", TableArchetype::Survival(surv))?;
    assert_eq!(
        find_matches_in_data_sheet_with_locale(&ds_s, "followupdays", false, true, &LocalePreset::default()),
        vec![DataSheetFindMatch::ColumnTitle { col: X_OR_TIME_COL_SENTINEL }]
    );
    assert_eq!(
        find_matches_in_data_sheet_with_locale(&ds_s, "90", false, true, &LocalePreset::default()),
        vec![DataSheetFindMatch::Cell(GridCellCoord::new(1, X_OR_TIME_COL_SENTINEL, 0))]
    );

    let mut nl3 = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl3.output_significant_digits = Some(3);
    let mut rs = ResultSheet::new(AnalysisSpec::new("rs-f", "ds-xy-f", AnalysisKind::NonlinearRegression(Box::new(nl3)))?)?;
    rs.status = ResultStatus::UpToDate;
    rs.tabs = vec![
        make_tab("e", "E", ResultTabKind::Diagnostics, &["Est"], &[], vec![], &[]),
        make_tab(
            "m",
            "M",
            ResultTabKind::MainSummary,
            &["Mean", "95% CI"],
            &["Mean", "Unreached"],
            vec![
                vec![ResultCell::Text("Mean".into()), ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Open }],
                vec![num_cell(f64::NAN), num_cell(12.3456)],
            ],
            &[],
        ),
    ];
    assert!(
        find_matches_in_result_sheet(&rs, 0, false, "Est", false, false).is_empty()
            && find_matches_in_result_sheet(&rs, 1, false, "NaN", false, false).is_empty()
    );
    assert_eq!(
        find_matches_in_result_sheet(&rs, 1, false, "Not bounded", false, true),
        vec![ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 1 }]
    );
    assert_eq!(
        find_matches_in_result_sheet(&rs, 1, false, "Mean", true, true),
        vec![
            ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::Header, row_idx: 0, col_idx: 0 },
            ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::RowLabel, row_idx: 0, col_idx: 0 },
            ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::DataCell, row_idx: 0, col_idx: 0 },
        ]
    );
    assert_eq!(
        find_matches_in_result_sheet_cached(1, &rs, 1, false, "12.3", false, true),
        vec![ResultSheetFindMatch { tab_idx: 1, kind: ResultFindMatchKind::DataCell, row_idx: 1, col_idx: 1 }]
    );
    assert_eq!(format_result_cell_display_text(&rs.tabs[1].rows[0][1], &rs, &rs.tabs[1]), "Not bounded");

    let sec = make_tab(
        "sec",
        "S",
        ResultTabKind::MainSummary,
        &["V"],
        &["SA", "A1", "A2", "SB", "B1"],
        vec![vec![ResultCell::Empty], vec![num_cell(1.0)], vec![num_cell(2.0)], vec![ResultCell::Empty], vec![num_cell(3.0)]],
        &[],
    );
    assert_eq!(ResultVisibleRows::build(&SheetId::new("rs-f"), &sec, &BTreeSet::from(["rs-f:sec:0".into()])).visible_index_of_raw(4), Some(2));

    // Split ResultSheet scroll_to_match + live tab switch copy.
    let mut sw_app = ShellFixture::new("TabSw")
        .with_column_grid("ds-sw", "DS", 2, 2)
        .with_result("res-sw", "res-sw", "ds-sw", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |r| {
            r.status = ResultStatus::UpToDate;
            r.tabs = vec![
                make_tab("t0", "T0", ResultTabKind::MainSummary, &["V"], &["R0"], vec![vec![ResultCell::Text("STALE_0".into())]], &[]),
                make_tab("t1", "T1", ResultTabKind::Diagnostics, &["V"], &["R0"], vec![vec![ResultCell::Text("FRESH_1".into())]], &[]),
            ];
        })
        .with_active_sheet("ds-sw")
        .into_app();
    sw_app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    let tok = Tokens::from_theme_spec(&sw_app.theme, &sw_app.locale);
    let mut rv = ResultsViewEguiState::default();
    rv.scroll_to_match(SheetId::new("res-sw"), 0, ResultFindMatchKind::DataCell, 0, 0);
    let mut i_sc = PendingUiIntents::new();
    run_egui_pass_with_ctx(&egui::Context::default(), egui::vec2(800.0, 500.0), Default::default(), true, |_, ui| {
        let _ = render_results_view_for_sheet(
            ui,
            &sw_app,
            Some(&SheetId::new("res-sw")),
            &mut rv,
            &tok,
            true,
            &mut FrameInspectMeta::default(),
            &mut i_sc,
        );
    })?;
    assert!(
        i_sc.intents().iter().any(|i| matches!(i, UiIntent::SyncResultSelection { sheet_id, tab_index: 0, .. } if sheet_id.as_str() == "res-sw"))
    );

    sw_app.sync_views();
    sw_app.canvas_dialogs.result_view.bound_sheet_id = Some("res-sw".into());
    sw_app.canvas_dialogs.result_view.bound_tab_idx = Some(0);
    sw_app.canvas_dialogs.result_view.selected_anchor = Some((0, 0));
    sw_app.canvas_dialogs.result_view.selected_focus = Some((0, 0));
    let mut rv2 = ResultsViewEguiState {
        selected_cell: Some((SheetId::new("res-sw"), 0, 0, 0)),
        selection_anchor: Some((SheetId::new("res-sw"), 0, 0, 0)),
        ..ResultsViewEguiState::default()
    };
    let (ctx_sw, mut m_sw) = (egui::Context::default(), FrameInspectMeta::default());
    run_egui_pass_with_ctx(&ctx_sw, egui::vec2(800.0, 500.0), Default::default(), true, |c, ui| {
        m_sw.begin_pass(c);
        render_results_view_for_sheet(ui, &sw_app, Some(&SheetId::new("res-sw")), &mut rv2, &tok, true, &mut m_sw, &mut PendingUiIntents::new());
    })?;
    let t1_r = m_sw.find_by_widget_id("result.tab.t1").ok_or("t1")?.clipped_rect;
    let mut i_t1 = PendingUiIntents::new();
    run_egui_pass_with_ctx(&ctx_sw, egui::vec2(800.0, 500.0), click_input(t1_r.center()), true, |c, ui| {
        let mut m2 = FrameInspectMeta::default();
        m2.begin_pass(c);
        render_results_view_for_sheet(ui, &sw_app, Some(&SheetId::new("res-sw")), &mut rv2, &tok, true, &mut m2, &mut i_t1);
    })?;
    assert!(rv2.selected_cell.is_none() && rv2.selection_anchor.is_none());
    let _ = i_t1.commit_all_if_settled(&mut sw_app, false);
    sw_app.egui_views.results_view = rv2;
    let ctxt = copy_result_table_to_clipboard(&mut sw_app, "res-sw", false).command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
    assert!(ctxt.contains("FRESH_1") && !ctxt.contains("STALE_0"));

    // Sheet find bar open/closed return bool + Frame-1 German find.
    let mut fs_bar = SheetFindBarState::default();
    fs_bar.open_for_sheet(Some(SheetId::new("ds-sw")));
    let run_find_bar = |bar: &mut SheetFindBarState| -> Result<bool, Box<dyn std::error::Error>> {
        let out = run_egui_pass_with_ctx(&egui::Context::default(), egui::vec2(900.0, 500.0), Default::default(), true, |c, _| {
            render_sheet_find_bar(
                c,
                Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 400.0)),
                true,
                false,
                2,
                bar,
                &tok,
                &mut FrameInspectMeta::default(),
                &mut PendingUiIntents::new(),
            )
        })?;
        Ok(out)
    };
    let open_ret = run_find_bar(&mut fs_bar)?;
    fs_bar.close();
    assert!(open_ret && !run_find_bar(&mut fs_bar)?);

    let (mut de_app, de_sid) = crate::helpers::seed_column_app(&[("Dose", &[12.5, 99.0])], ColumnDesignHint::UnpairedReplicates);
    de_app.set_locale("de");
    let mut views = EguiShellViewState::default();
    views.sheet_find.open_for_sheet(Some(de_sid));
    views.sheet_find.query = "12,5".into();
    let lay = LayoutMetrics::CANONICAL.solve_shell_layout(ShellLayoutInput {
        viewport_w_pt: 1100.0,
        viewport_h_pt: 720.0,
        empty_workspace: false,
        navigator_open: false,
        inspector_open: false,
        family_open: false,
        leading_user_collapsed: false,
        trailing_user_collapsed: false,
        leading_width_override_pt: None,
        trailing_width_override_pt: None,
        host_draws_menu_bar: false,
        is_rtl: false,
    });
    let dec = HybridCoexistenceArbiter::evaluate_with_views(&de_app, &views, false);
    run_egui_pass_with_ctx(&egui::Context::default(), egui::vec2(1100.0, 720.0), Default::default(), true, |_, ui| {
        let _ = render_center_stage(
            ui,
            &de_app,
            &mut views,
            CenterStageContext {
                tokens: &Tokens::default(),
                decision: &dec,
                layout: lay,
                focused_pane: ActiveWorkspacePane::MainCanvasOrGrid,
                enabled: true,
            },
            &mut FrameInspectMeta::default(),
            &mut PendingUiIntents::new(),
        );
    })?;
    assert!(views.sheet_find.last_match_count == 1 && views.column_grid.active_find_matches.is_some());
    Ok(())
}

struct SplitShortcutTarget<'a> {
    pane_wid: &'a str,
    focused_slot: SplitPaneSlot,
    focused_sid: &'a str,
    other_sid: &'a str,
    focused: [f64; 3], // [r0c0, r1c0, r0c1]
    other: [f64; 3],
}

fn read_split_cell(drv: &EguiHumanPathDriver<'_, ShellTestState>, sid: &str, row: usize, col: usize) -> Cell {
    drv.state().app.document().data_sheet(&SheetId::new(sid)).and_then(|ds| ds.cell(CellCoord::new(row, col, 0))).cloned().unwrap_or_default()
}

fn verify_split_pane_shortcuts(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, t: &SplitShortcutTarget<'_>) -> BoxRes {
    let pw = t.pane_wid;
    // 1–3. Delete, Backspace, Cut each clear focused (0,0) only and restore on single Undo.
    click_cell_in_pane(driver, pw, "grid.cell.0.0.0")?;
    assert_eq!(driver.state().views.center_stage.focused_split_pane, t.focused_slot);
    for (label, key, mods) in
        [("Delete", Key::Delete, Modifiers::NONE), ("Backspace", Key::Backspace, Modifiers::NONE), ("Cut", Key::X, Modifiers::COMMAND)]
    {
        driver.press_egui_key(key, mods);
        assert_eq!(read_split_cell(driver, t.focused_sid, 0, 0).value, CellValue::Empty, "{pw} {label} must clear focused cell");
        assert_eq!(read_split_cell(driver, t.other_sid, 0, 0).value, CellValue::Number(t.other[0]), "{pw} {label} must not clear unfocused table");
        driver.press_egui_key(Key::Z, Modifiers::COMMAND);
        assert_eq!(read_split_cell(driver, t.focused_sid, 0, 0).value, CellValue::Number(t.focused[0]), "{pw} single Undo must restore {label}");
        assert_eq!(read_split_cell(driver, t.other_sid, 0, 0).value, CellValue::Number(t.other[0]));
    }

    // 3b. Paste (Cmd+V) + single Undo.
    click_cell_in_pane(driver, pw, "grid.cell.1.0.0")?;
    driver.press_egui_key(Key::V, Modifiers::COMMAND);
    assert_eq!(read_split_cell(driver, t.focused_sid, 1, 0).value, CellValue::Number(t.focused[0]));
    assert_eq!(read_split_cell(driver, t.other_sid, 1, 0).value, CellValue::Number(t.other[1]));
    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert_eq!(read_split_cell(driver, t.focused_sid, 1, 0).value, CellValue::Number(t.focused[1]));
    assert_eq!(read_split_cell(driver, t.other_sid, 1, 0).value, CellValue::Number(t.other[1]));

    // 4. Exclude (Cmd+E) + single Undo on (0,1,0).
    click_cell_in_pane(driver, pw, "grid.cell.0.1.0")?;
    driver.press_egui_key(Key::E, Modifiers::COMMAND);
    assert!(read_split_cell(driver, t.focused_sid, 0, 1).excluded && !read_split_cell(driver, t.other_sid, 0, 1).excluded);
    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert!(!read_split_cell(driver, t.focused_sid, 0, 1).excluded && !read_split_cell(driver, t.other_sid, 0, 1).excluded);

    // 5. F2 inline edit + typing + Enter + single Undo.
    driver.press_egui_key(Key::F2, Modifiers::NONE);
    let primary_open = driver.state().views.column_grid.inline_edit.is_some();
    let secondary_open = driver.state().views.center_stage.secondary_column_grid.inline_edit.is_some();
    assert_eq!((primary_open, secondary_open), (t.focused_slot == SplitPaneSlot::Primary, t.focused_slot == SplitPaneSlot::Secondary));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.type_text("777")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert_eq!(read_split_cell(driver, t.focused_sid, 0, 1).value, CellValue::Number(777.0));
    assert_eq!(read_split_cell(driver, t.other_sid, 0, 1).value, CellValue::Number(t.other[2]));
    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert_eq!(read_split_cell(driver, t.focused_sid, 0, 1).value, CellValue::Number(t.focused[2]));

    // 6. ArrowDown + Delete + single Undo.
    click_cell_in_pane(driver, pw, "grid.cell.0.0.0")?;
    driver.press_egui_key(Key::ArrowDown, Modifiers::NONE);
    driver.press_egui_key(Key::Delete, Modifiers::NONE);
    assert_eq!(read_split_cell(driver, t.focused_sid, 0, 0).value, CellValue::Number(t.focused[0]));
    assert_eq!(read_split_cell(driver, t.focused_sid, 1, 0).value, CellValue::Empty);
    assert_eq!(read_split_cell(driver, t.other_sid, 1, 0).value, CellValue::Number(t.other[1]));
    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert_eq!(read_split_cell(driver, t.focused_sid, 1, 0).value, CellValue::Number(t.focused[1]));
    Ok(())
}

#[test]
fn r20_19_split_two_table_keyboard_shortcuts_single_recipient_and_single_undo() -> BoxRes {
    let mut app = ShellFixture::new("R20.19 Split Two-Table Shortcuts")
        .with_column("tbl-left", "Left Table", ColumnDesignHint::UnpairedReplicates, &[("Left A", &[1.0, 11.0]), ("Left B", &[2.0])])
        .with_column("tbl-right", "Right Table", ColumnDesignHint::UnpairedReplicates, &[("Right A", &[42.0, 84.0]), ("Right B", &[99.0])])
        .select_in_navigator("tbl-left")
        .into_app();
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::default()));
    configure_split(&mut app, "tbl-left", "tbl-right");

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 820.0, 1.0));
    for target in [
        SplitShortcutTarget {
            pane_wid: "center.pane.secondary",
            focused_slot: SplitPaneSlot::Secondary,
            focused_sid: "tbl-right",
            other_sid: "tbl-left",
            focused: [42.0, 84.0, 99.0],
            other: [1.0, 11.0, 2.0],
        },
        SplitShortcutTarget {
            pane_wid: "center.pane.primary",
            focused_slot: SplitPaneSlot::Primary,
            focused_sid: "tbl-left",
            other_sid: "tbl-right",
            focused: [1.0, 11.0, 2.0],
            other: [42.0, 84.0, 99.0],
        },
    ] {
        verify_split_pane_shortcuts(&mut driver, &target)?;
    }
    Ok(())
}

#[test]
fn r20_19_wf59_layout_panel_size_below_fold_scroll_into_view_and_edit() -> BoxRes {
    let mut app = make_full_project_app()?;
    app.execute_command("sheet.select", json!({ "sheet_id": "lay-1" }))?;
    app.sync_views();

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 520.0, 1.0));
    driver.click_widget_id("canvas.layout_panel.0")?;
    for entry in &driver.frame_meta().entries {
        assert!(entry.clipped_rect.is_positive(), "widget `{}` empty/inverted: {:?}", entry.widget_id, entry.clipped_rect);
    }
    for wid in ["inspector.layout.panel.width_pt", "inspector.layout.panel.height_pt"] {
        assert!(driver.frame_meta().find_by_widget_id(wid).is_none(), "below-fold `{wid}` must not be recorded before scroll");
    }

    let dock_rect = driver.state().trailing_rect_pt.ok_or("missing trailing studio rect")?;
    let scroll_pos = pos2(dock_rect.center().x, dock_rect.top() + 140.0);
    let mut found_both = false;
    for _ in 0..8 {
        if driver.frame_meta().find_by_widget_id("inspector.layout.panel.width_pt").is_some_and(|e| e.clipped_rect.height() >= 20.0)
            && driver.frame_meta().find_by_widget_id("inspector.layout.panel.height_pt").is_some_and(|e| e.clipped_rect.height() >= 20.0)
        {
            found_both = true;
            break;
        }
        driver.wheel_at(scroll_pos, egui::vec2(0.0, -180.0))?;
    }
    assert!(found_both, "scrolling Trailing Studio must expose both layout panel size spinbuttons");

    let panel0_bounds = |drv: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<RectPt, String> {
        match &drv.state().app.document().layout_sheet(&SheetId::new("lay-1")).ok_or("missing lay-1")?.spec.items[0] {
            LayoutItem::LiveGraph { bounds_pt, .. } => Ok(*bounds_pt),
            other => Err(format!("expected LiveGraph at panel 0, got {other:?}")),
        }
    };
    let initial_bounds = panel0_bounds(&driver)?;
    for (wid, val) in [("inspector.layout.panel.width_pt", "265"), ("inspector.layout.panel.height_pt", "195")] {
        let r = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` after scroll"))?.clipped_rect;
        assert!(r.is_positive() && r.width() >= 24.0 && r.height() >= 20.0, "scrolled `{wid}` bounds: {r:?}");
        set_textbox_and_commit(&mut driver, wid, val)?;
    }

    let edited_bounds = panel0_bounds(&driver)?;
    assert!((edited_bounds.width - initial_bounds.width).abs() > 1.0 && (edited_bounds.width - 265.0).abs() < 0.5);
    assert!((edited_bounds.height - initial_bounds.height).abs() > 1.0 && (edited_bounds.height - 195.0).abs() < 0.5);
    Ok(())
}

#[test]
fn r20_6_and_r20_20_nl_single_banner_compare_horizontal_per_sheet_tabs_and_right_click_copy() -> BoxRes {
    let mut app = ShellFixture::default_project()
        .with_xy(
            "xy-nl",
            "Sparse DR",
            "X",
            &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0],
            &[("VEHICLE", &[10.0, 10.2, 9.8, 10.1, 9.9, 10.0]), ("DRUG_A", &[10.0, 12.0, 25.0, 65.0, 92.0, 95.0])],
        )
        .into_app();
    app.execute_command(
        "analysis.run",
        json!({ "source_sheet_id": "xy-nl", "sheet_id": "res-nl", "kind": "nonlinear_regression", "equation_id": "log_agonist_vs_response_4pl" }),
    )
    .map_err(|e| format!("analysis.run: {e}"))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res-nl" })).map_err(|e| format!("sheet.select: {e}"))?;
    app.nav.welcome.open = false;
    app.sync_views();

    let mut driver = make_stage_driver(StageHarness::new(app), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());
    assert_clean_parity(&driver, "r20_6 nl fit initial")?;

    assert!(driver.frame_meta().find_by_widget_id("result.ambiguity_callout").is_none());
    let banner = driver.frame_meta().find_by_widget_id("result.diagnostic_banner").ok_or("missing unified result.diagnostic_banner")?;
    assert!(banner.label.contains("VEHICLE") || banner.label.contains("Ambiguous"), "unexpected NL banner: {}", banner.label);
    assert!(!banner.label.contains("???"), "banner must not contain ???: {}", banner.label);
    assert_eq!(driver.frame_meta().find_by_widget_id("result.diagnostic_banner.constraints").ok_or("Constraints")?.label, "Constraints");
    assert_eq!(
        driver.frame_meta().find_by_widget_id("result.diagnostic_banner.compare_horizontal").ok_or("Compare")?.label,
        "Compare vs. Horizontal Line"
    );

    driver.click_widget_id("result.diagnostic_banner.compare_horizontal")?;
    assert_clean_parity(&driver, "r20_6 compare horizontal readout")?;
    assert!(driver.frame_meta().find_by_widget_id("result.diagnostic_banner.compare_horizontal.summary").is_some());
    driver.click_widget_id("result.diagnostic_banner.compare_horizontal.close")?;

    let rs_nl = driver.state().app.document().result_sheet(&SheetId::new("res-nl")).ok_or("missing res-nl")?;
    let expected_2_0 = format_result_cell_display_text(&rs_nl.tabs[0].rows[2][0], rs_nl, &rs_nl.tabs[0]);
    driver.click_widget_id("result.cell.0.0")?;
    let p_2_0 = widget_center(&driver, "result.cell.2.0")?;
    driver.click_at_button(p_2_0, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("result.ctx.copy_selection")?;
    assert_eq!(driver.state().app.canvas_dialogs.result_view.last_copied_tsv.as_deref(), Some(expected_2_0.as_str()));

    let mut intents = PendingUiIntents::new();
    let other_id = SheetId::new("res-nl");
    intents.push(UiIntent::SelectResultTab { index: 1, sheet_id: Some(other_id.clone()) });
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "xy-nl" }))?;
    let batch = intents.commit_all_if_settled(&mut driver.state_mut().app, false);
    assert!(batch.results.iter().all(Result::is_ok));
    assert_eq!(driver.state().app.egui_views.results_view.per_sheet_active_tab.get(&other_id), Some(&1));

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "res-nl" }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    driver.click_widget_id("result.diagnostic_banner.constraints")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    Ok(())
}

fn raw_click_and_settle(ctx: &egui::Context, app: &mut UiApp, vp: egui::Vec2, pos: Pos2, t: f64) -> (Vec<Shape>, FrameInspectMeta) {
    let _ = run_shell_raw_frame(
        ctx,
        app,
        vp,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ],
        t,
    );
    settle_shell_raw_frames(ctx, app, vp, t + 0.02)
}

fn raw_key_and_settle(
    ctx: &egui::Context,
    app: &mut UiApp,
    vp: egui::Vec2,
    key: Key,
    modifiers: Modifiers,
    t: f64,
) -> (Vec<Shape>, FrameInspectMeta) {
    let _ = run_shell_raw_frame(ctx, app, vp, vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }], t);
    settle_shell_raw_frames(ctx, app, vp, t + 0.02)
}

fn has_rect_fill(shapes: &[Shape], color: egui::Color32, area: Rect) -> bool {
    shapes.iter().any(|s| matches!(s, Shape::Rect(r) if r.fill == color && area.contains(r.rect.center())))
}

fn has_focus_ring(shapes: &[Shape], color: egui::Color32, area: Rect) -> bool {
    shapes
        .iter()
        .any(|s| matches!(s, Shape::Rect(r) if r.stroke.color == color && (r.stroke.width - 2.0).abs() < 0.05 && area.contains(r.rect.center())))
}

fn count_hc_dashed(shapes: &[Shape], color: egui::Color32, cell: Rect) -> usize {
    shapes
        .iter()
        .filter(|s| matches!(s, Shape::LineSegment { points, stroke } if stroke.color == color && (stroke.width - 1.0).abs() < 0.05 && cell.expand(2.0).contains(points[0])))
        .count()
}

#[test]
fn r20_11_split_data_and_results_focus_and_unemphasized_colors_on_click_f6_and_high_contrast() -> BoxRes {
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let mut app = make_full_project_app()?;
        app.set_theme_mode(mode);
        app.execute_command("sheet.select", json!({ "sheet_id": "col-1" }))?;
        configure_split(&mut app, "col-1", "res-1");

        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let ctx = egui::Context::default();
        ctx.set_fonts(build_driver_font_definitions());
        let vp = egui::vec2(1360.0, 800.0);

        let (_, meta0) = settle_shell_raw_frames(&ctx, &mut app, vp, 0.05);
        let data_cell = find_widget_in_pane(&meta0, "center.pane.primary", "grid.cell.1.0.0").ok_or("missing primary grid.cell.1.0.0")?;

        // 1. Click Data cell in Primary -> Primary emphasized.
        let (shapes1, meta1) = raw_click_and_settle(&ctx, &mut app, vp, data_cell.center(), 0.12);
        assert_eq!((app.egui_views.center_stage.focused_split_pane, active_sid(&app)), (SplitPaneSlot::Primary, Some("col-1")));
        let prim1 = meta1.find_by_widget_id("center.pane.primary").unwrap().clipped_rect;
        assert!(has_rect_fill(&shapes1, tokens.active_bg, prim1) && has_focus_ring(&shapes1, tokens.focus_ring, prim1));

        // 2. Click Results cell in Secondary -> Secondary emphasized, Primary unemphasized without focus_ring.
        let res_cell2 = find_widget_in_pane(&meta1, "center.pane.secondary", "result.cell.1.0").ok_or("missing secondary result.cell.1.0")?;
        let (shapes2, meta2) = raw_click_and_settle(&ctx, &mut app, vp, res_cell2.center(), 0.18);
        assert_eq!((app.egui_views.center_stage.focused_split_pane, active_sid(&app)), (SplitPaneSlot::Secondary, Some("res-1")));
        let prim2 = meta2.find_by_widget_id("center.pane.primary").unwrap().clipped_rect;
        let sec2 = meta2.find_by_widget_id("center.pane.secondary").unwrap().clipped_rect;
        let data_cell2 = find_widget_in_pane(&meta2, "center.pane.primary", "grid.cell.1.0.0").unwrap();
        assert!(has_rect_fill(&shapes2, tokens.selection_unemphasized_bg, data_cell2), "{mode:?}: unfocused Data cell");
        assert!(!has_focus_ring(&shapes2, tokens.focus_ring, prim2), "{mode:?}: unfocused Data must not paint focus_ring");
        assert!(has_rect_fill(&shapes2, tokens.active_bg, sec2), "{mode:?}: focused Results cell");

        // 3. Shift+F6 -> Primary focused, Secondary Results unemphasized (+ HighContrast dashed).
        let (shapes3, meta3) = raw_key_and_settle(&ctx, &mut app, vp, Key::F6, Modifiers::SHIFT, 0.24);
        assert_eq!((app.egui_views.center_stage.focused_split_pane, active_sid(&app)), (SplitPaneSlot::Primary, Some("col-1")));
        assert_eq!(app.split.effective_inspector_target(app.document()).map(SheetId::as_str), Some("col-1"));
        let res_cell3 = find_widget_in_pane(&meta3, "center.pane.secondary", "result.cell.1.0").unwrap();
        assert!(has_rect_fill(&shapes3, tokens.selection_unemphasized_bg, res_cell3), "{mode:?}: unfocused Results cell");
        if mode == UiThemeMode::HighContrast {
            assert!(count_hc_dashed(&shapes3, tokens.border, res_cell3) >= 4);
        }

        // 4. F6 -> Secondary focused, Primary Data unemphasized (+ HighContrast dashed).
        let (shapes4, meta4) = raw_key_and_settle(&ctx, &mut app, vp, Key::F6, Modifiers::NONE, 0.30);
        assert_eq!((app.egui_views.center_stage.focused_split_pane, active_sid(&app)), (SplitPaneSlot::Secondary, Some("res-1")));
        assert_eq!(app.split.effective_inspector_target(app.document()).map(SheetId::as_str), Some("res-1"));
        let data_cell4 = find_widget_in_pane(&meta4, "center.pane.primary", "grid.cell.1.0.0").unwrap();
        assert!(has_rect_fill(&shapes4, tokens.selection_unemphasized_bg, data_cell4));
        if mode == UiThemeMode::HighContrast {
            assert!(count_hc_dashed(&shapes4, tokens.border, data_cell4) >= 4);
        }
    }
    Ok(())
}

#[test]
fn r20_11_header_coordinate_ownership_results_omission_and_graph_brush_pill() -> BoxRes {
    let mut app = ShellFixture::from_doc(make_full_project_app()?.document().clone())
        .with_column_grid("col-other", "Unlinked Table", 2, 4)
        .select_in_navigator("col-1")
        .into_app();
    configure_split(&mut app, "col-1", "res-1");

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1360.0, 800.0, 1.0));
    // 1. Data || Results: DataSheet owns R{r}C{c}; ResultSheet header never displays DataSheet/brushed coords.
    click_cell_in_pane(&mut driver, "center.pane.primary", "grid.cell.2.1.0")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("split.header.coord.primary").ok_or("primary coord")?.label, "R3C2");
    for absent in ["split.header.coord.secondary", "split.header.brush.secondary", "split.clear_brush"] {
        assert!(driver.frame_meta().find_by_widget_id(absent).is_none(), "unexpected {absent}");
    }

    driver.press_egui_key(Key::F6, Modifiers::NONE);
    assert_eq!(driver.state().views.center_stage.focused_split_pane, SplitPaneSlot::Secondary);
    assert_eq!(driver.frame_meta().find_by_widget_id("split.header.coord.primary").ok_or("primary coord")?.label, "R3C2");
    assert!(driver.frame_meta().find_by_widget_id("split.header.coord.secondary").is_none());
    assert!(driver.frame_meta().find_by_widget_id("split.header.brush.secondary").is_none());

    // 2. Linked Data || Graph (`col-1` -> `g-1`): Graph header displays `Brushed: R2C2` + `split.clear_brush`.
    driver.state_mut().app.split.secondary_sheet_id = Some(SheetId::new("g-1"));
    select_sheet_and_settle(&mut driver, "col-1")?;
    click_cell_in_pane(&mut driver, "center.pane.primary", "grid.cell.1.1.0")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("split.header.coord.primary").ok_or("primary coord")?.label, "R2C2");
    assert_eq!(driver.frame_meta().find_by_widget_id("split.header.brush.secondary").ok_or("brushed pill")?.label, "Brushed: R2C2");
    assert!(driver.frame_meta().find_by_widget_id("split.clear_brush").is_some());

    driver.click_widget_id("split.clear_brush")?;
    assert!(driver.state().app.brushed_cell.is_none());
    assert!(driver.frame_meta().find_by_widget_id("split.header.brush.secondary").is_none());
    assert!(driver.frame_meta().find_by_widget_id("split.clear_brush").is_none());

    // 3. Unlinked Data || Graph (`col-other` -> `g-1`): no `Brushed:` pill.
    driver.state_mut().app.split.primary_sheet_id = Some(SheetId::new("col-other"));
    select_sheet_and_settle(&mut driver, "col-other")?;
    click_cell_in_pane(&mut driver, "center.pane.primary", "grid.cell.0.0.0")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("split.header.coord.primary").ok_or("col-other coord")?.label, "R1C1");
    assert!(driver.frame_meta().find_by_widget_id("split.header.brush.secondary").is_none());
    assert!(driver.frame_meta().find_by_widget_id("split.clear_brush").is_none());
    Ok(())
}

fn verify_compact_f6_cycle(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, mods: Modifiers, expected_active: &str, label: &str) {
    let expected = driver.state().app.visible_workspace_panes();
    assert!(expected.len() >= 3);
    let mut visited = Vec::new();
    for _ in 0..expected.len() {
        let prev = driver.state().app.nav.active_pane;
        driver.press_egui_key(Key::F6, mods);
        let next = driver.state().app.nav.active_pane;
        assert_ne!(next, prev, "{label} stalled on {prev:?}");
        visited.push(next);
        assert_eq!(driver.state().app.split.primary_sheet_id.as_ref().map(SheetId::as_str), Some("col-1"));
        assert_eq!(driver.state().app.split.secondary_sheet_id.as_ref().map(SheetId::as_str), Some("g-1"));
        assert_eq!(active_sid(&driver.state().app), Some(expected_active));
    }
    for pane in &expected {
        assert!(visited.contains(pane), "{label} missed landmark {pane:?}");
    }
    assert_eq!(driver.state().app.nav.active_pane, ActiveWorkspacePane::MainCanvasOrGrid);
}

#[test]
fn r20_20_compact_split_f6_and_shift_f6_landmark_traversal() -> BoxRes {
    let mut app = make_full_project_app()?;
    app.execute_command("sheet.select", json!({ "sheet_id": "col-1" }))?;
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    configure_split(&mut app, "col-1", "g-1");

    let mut driver = make_shell_driver(app, ViewportMetrics::new(640.0, 420.0, 1.0));
    assert!(
        driver.frame_meta().find_by_widget_id("split.compact.primary").is_some()
            && driver.frame_meta().find_by_widget_id("split.compact.secondary").is_some()
    );
    verify_compact_f6_cycle(&mut driver, Modifiers::NONE, "col-1", "compact F6");

    driver.click_widget_id("split.compact.secondary")?;
    assert_eq!(active_sid(&driver.state().app), Some("g-1"));
    verify_compact_f6_cycle(&mut driver, Modifiers::SHIFT, "g-1", "compact Shift+F6");
    Ok(())
}

#[test]
fn r20_13_data_results_content_aware_initial_split_ratio_and_manual_drag_preservation() -> BoxRes {
    let mut app = ShellFixture::default_project()
        .with_column_grid("col-wide", "Multi-Group Assay", 6, 8)
        .with_result("res-narrow", "res-narrow", "col-wide", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |rs| {
            rs.status = ResultStatus::UpToDate;
            rs.tabs = vec![
                make_tab(
                    "summary",
                    "Summary",
                    ResultTabKind::MainSummary,
                    &["Val"],
                    &["Mean", "SD"],
                    vec![vec![num_cell(4.2)], vec![num_cell(1.1)]],
                    &[],
                ),
                make_tab(
                    "details",
                    "Details",
                    ResultTabKind::MainSummary,
                    &["A", "B", "C", "D", "E"],
                    &["Metric 1"],
                    vec![vec![num_cell(1.0); 5]],
                    &[],
                ),
            ];
        })
        .with_result("res-wide", "res-wide", "col-wide", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |rs| {
            rs.analysis.set_custom_title(Some(String::from("Wide Summary Results"))).unwrap();
            rs.status = ResultStatus::UpToDate;
            rs.tabs = vec![make_tab(
                "wide_ci",
                "Wide Summary",
                ResultTabKind::ParametersAndConfidenceIntervals,
                &["95% CI Group A", "95% CI Group B", "95% CI Group C", "95% CI Group D", "95% CI Group E"],
                &["Parameter Estimate"],
                vec![vec![ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.23), upper: CiBound::Finite(4.56) }; 5]],
                &[],
            )];
        })
        .select_in_navigator("col-wide")
        .into_app();
    app.nav.welcome.open = false;
    app.sync_views();

    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(app).with_commit_all(), ViewportMetrics::new(1360.0, 800.0, 1.0), Tokens::default());
    driver.click_widget_id("toolbar.split")?;
    driver.click_widget_id("toolbar.split.preset.data_results")?;

    let initial_ratio = driver.state().app.split.ratio;
    assert!(initial_ratio > 0.52 && initial_ratio <= 0.72, "got {initial_ratio}");
    let prim_rect = driver.frame_meta().find_by_widget_id("center.pane.primary").unwrap().clipped_rect;
    let sec_rect = driver.frame_meta().find_by_widget_id("center.pane.secondary").unwrap().clipped_rect;
    assert!(prim_rect.width() > sec_rect.width());

    let div_pt = widget_center(&driver, "split.divider")?;
    let target_x = prim_rect.left() + (sec_rect.right() - prim_rect.left()) * 0.44;
    driver.drag(div_pt, pos2(target_x, div_pt.y))?;
    let manual_ratio = driver.state().app.split.ratio;
    assert!((manual_ratio - 0.44).abs() < 0.04, "got {manual_ratio}");

    driver.click_widget_id("result.tab.details")?;
    driver.press_egui_key(Key::F6, Modifiers::NONE);
    driver.run_settled();
    assert!((driver.state().app.split.ratio - manual_ratio).abs() < 1e-4);

    driver.click_widget_id("split.secondary_selector")?;
    let wide_entry = extract_rendered_text_runs(driver.clipped_shapes())
        .into_iter()
        .find(|r| r.full_text.contains("Wide Summary Results"))
        .map(|r| r.text_rect.center())
        .ok_or("missing Wide Summary Results item")?;
    driver.click_at(wide_entry)?;
    assert_eq!(driver.state().app.split.secondary_sheet_id.as_ref(), Some(&SheetId::new("res-wide")));
    assert!((0.35..0.50).contains(&driver.state().app.split.ratio));
    Ok(())
}

fn assert_format_image_modal_parity(driver: &EguiHumanPathDriver<'_, ShellTestState>, label: &str) -> Result<(), String> {
    let parity = driver.verify_pixel_to_hit_box_parity();
    let filtered: Vec<_> = parity
        .violations
        .iter()
        .filter(|v| {
            !matches!(v.widget_id.as_str(), "canvas.viewport" | "canvas.split.viewport")
                && !v.widget_id.starts_with("canvas.layout_panel.")
                && !v.widget_id.starts_with("canvas.graph_ann.")
                && !v.widget_id.starts_with("canvas.image.handle.")
                && !v.widget_id.starts_with("canvas.line.handle.")
        })
        .collect();
    if !filtered.is_empty() {
        return Err(format!("{label}: parity violations: {filtered:?}"));
    }
    let sb = driver.check_scrollbar_non_overlap();
    if !sb.is_empty() {
        return Err(format!("{label}: scrollbar overlap: {sb:?}"));
    }
    Ok(())
}

fn assert_rect_close(actual: RectPt, expected: [f64; 4], tol: f64, label: &str) {
    assert!(
        (actual.x - expected[0]).abs() < tol
            && (actual.y - expected[1]).abs() < tol
            && (actual.width - expected[2]).abs() < tol
            && (actual.height - expected[3]).abs() < tol,
        "{label}: expected {expected:?}, got {actual:?}"
    );
}

#[test]
fn r10_31_format_image_position_xy_and_unit_selector_graph_and_layout() -> BoxRes {
    let mut app = make_full_project_app()?;
    let png = encode_png(&RasterImage { width_px: 32, height_px: 16, dpi: 96, rgba: vec![180_u8; 32 * 16 * 4] })?;
    let b64 = encode_base64(&png);
    app.execute_command("graph.insertImage", json!({ "sheet_id": "g-1", "bytes_base64": b64, "bounds_pt": [36.0, 72.0, 144.0, 72.0] }))?;
    app.execute_command("layout.insertImage", json!({ "sheet_id": "lay-1", "bytes_base64": b64, "bounds_pt": [24.0, 36.0, 120.0, 60.0] }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "g-1" }))?;
    app.sync_views();

    let graph_img_idx = app
        .document()
        .graph_sheet(&SheetId::new("g-1"))
        .and_then(|g| g.spec.annotations.iter().position(|a| matches!(a, GraphAnnotation::EmbeddedImage { .. })))
        .ok_or("missing graph EmbeddedImage")?;
    let layout_img_idx = app
        .document()
        .layout_sheet(&SheetId::new("lay-1"))
        .and_then(|l| l.spec.items.iter().position(|it| matches!(it, LayoutItem::EmbeddedImage { .. })))
        .ok_or("missing layout EmbeddedImage")?;

    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(app).with_sync_raster(), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());

    // Graph path: open via right-click, verify controls & unit conversion, edit in mm/in, commit.
    let g_ann_pos = widget_center(&driver, &format!("canvas.graph_ann.{graph_img_idx}"))?;
    driver.click_at_button(g_ann_pos, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("canvas.graph_ctx.format_image")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::FormatImage { is_layout: false, .. }));
    assert_eq!(driver.state().app.canvas_dialogs.format_image.display_unit, PhysicalUnit::Points);
    assert_eq!(widget_selected(&driver, "format_image.unit.pt"), Some(true));
    assert_format_image_modal_parity(&driver, "format_image.graph.pt")?;

    for wid in [
        "format_image.unit.pt",
        "format_image.unit.mm",
        "format_image.unit.cm",
        "format_image.unit.in",
        "format_image.x_pt",
        "format_image.y_pt",
        "format_image.width_pt",
        "format_image.height_pt",
        "format_image.rotation_deg",
        "format_image.crop.left",
        "format_image.crop.right",
        "format_image.crop.top",
        "format_image.crop.bottom",
    ] {
        let rect = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?.clipped_rect;
        assert!(rect.width() >= 20.0 && rect.height() >= 22.0, "undersized `{wid}`: {rect:?}");
    }

    let orig_bounds = driver.state().app.canvas_dialogs.format_image.bounds_pt;
    for (btn, unit, sfx) in [
        ("format_image.unit.mm", PhysicalUnit::Millimeters, " mm"),
        ("format_image.unit.cm", PhysicalUnit::Centimeters, " cm"),
        ("format_image.unit.in", PhysicalUnit::Inches, " in"),
        ("format_image.unit.pt", PhysicalUnit::Points, " pt"),
        ("format_image.unit.mm", PhysicalUnit::Millimeters, " mm"),
    ] {
        driver.click_widget_id(btn)?;
        assert_eq!(driver.state().app.canvas_dialogs.format_image.display_unit, unit);
        assert_eq!(widget_selected(&driver, btn), Some(true));
        assert_eq!(driver.state().app.canvas_dialogs.format_image.bounds_pt, orig_bounds);
        let x_str = driver.frame_meta().find_by_widget_id("format_image.x_pt").and_then(|e| e.value.as_ref()).and_then(|v| v.as_str()).unwrap_or("");
        assert!(x_str.ends_with(sfx), "expected `{sfx}` in `{x_str}`");
    }

    set_textbox_and_commit(&mut driver, "format_image.x_pt", "-25.4")?;
    set_textbox_and_commit(&mut driver, "format_image.y_pt", "-12.7")?;
    assert_rect_close(driver.state().app.canvas_dialogs.format_image.bounds_pt, [-72.0, -36.0, 144.0, 72.0], 1e-4, "graph draft mm");

    driver.click_widget_id("format_image.unit.in")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("format_image.x_pt").and_then(|e| e.value.as_ref()).and_then(|v| v.as_str()), Some("-1 in"));
    assert_eq!(driver.frame_meta().find_by_widget_id("format_image.y_pt").and_then(|e| e.value.as_ref()).and_then(|v| v.as_str()), Some("-0.5 in"));
    set_textbox_and_commit(&mut driver, "format_image.width_pt", "2")?;
    set_textbox_and_commit(&mut driver, "format_image.crop.left", "0.25")?;
    assert_format_image_modal_parity(&driver, "format_image.graph.in_negative")?;

    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    match &driver.state().app.document().graph_sheet(&SheetId::new("g-1")).ok_or("missing g-1")?.spec.annotations[graph_img_idx] {
        GraphAnnotation::EmbeddedImage { bounds_pt, crop, .. } => {
            assert_rect_close(*bounds_pt, [-72.0, -36.0, 144.0, 72.0], 1e-4, "persisted graph bounds");
            assert!((crop.left_pt - 18.0).abs() < 1e-4, "persisted graph crop left: {}", crop.left_pt);
        }
        other => return Err(format!("expected graph EmbeddedImage, got {other:?}").into()),
    }

    // Layout path: cm + aspect lock toggle + commit.
    select_sheet_and_settle(&mut driver, "lay-1")?;
    let l_panel_pos = widget_center(&driver, &format!("canvas.layout_panel.{layout_img_idx}"))?;
    driver.click_at_button(l_panel_pos, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("canvas.layout_ctx.format_image")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::FormatImage { is_layout: true, .. }));

    driver.click_widget_id("format_image.unit.cm")?;
    set_textbox_and_commit(&mut driver, "format_image.x_pt", "-5.08")?;
    set_textbox_and_commit(&mut driver, "format_image.y_pt", "2.54")?;
    driver.click_widget_id("format_image.lock_aspect_ratio")?;
    assert!(!driver.state().app.canvas_dialogs.format_image.lock_aspect_ratio);
    set_textbox_and_commit(&mut driver, "format_image.width_pt", "5.08")?;
    set_textbox_and_commit(&mut driver, "format_image.height_pt", "3.81")?;
    assert_rect_close(driver.state().app.canvas_dialogs.format_image.bounds_pt, [-144.0, 72.0, 144.0, 108.0], 1e-3, "unlocked layout bounds");

    driver.click_widget_id("format_image.lock_aspect_ratio")?;
    assert!(driver.state().app.canvas_dialogs.format_image.lock_aspect_ratio);
    set_textbox_and_commit(&mut driver, "format_image.height_pt", "2.54")?;
    driver.click_widget_id("format_image.unit.pt")?;
    assert_rect_close(driver.state().app.canvas_dialogs.format_image.bounds_pt, [-144.0, 72.0, 144.0, 72.0], 1e-3, "relocked layout bounds");
    assert_format_image_modal_parity(&driver, "format_image.layout.pt")?;

    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    match &driver.state().app.document().layout_sheet(&SheetId::new("lay-1")).ok_or("missing lay-1")?.spec.items[layout_img_idx] {
        LayoutItem::EmbeddedImage { bounds_pt, .. } => assert_rect_close(*bounds_pt, [-144.0, 72.0, 144.0, 72.0], 1e-3, "persisted layout bounds"),
        other => return Err(format!("expected layout EmbeddedImage, got {other:?}").into()),
    }

    // German locale comma decimal path.
    driver.state_mut().app.set_locale("de");
    select_sheet_and_settle(&mut driver, "g-1")?;
    let doc_snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_format_image(&doc_snap, &SheetId::new("g-1"), graph_img_idx));
    driver.run_settled();
    driver.click_widget_id("format_image.unit.mm")?;
    set_textbox_and_commit(&mut driver, "format_image.x_pt", "-12,7")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    match &driver.state().app.document().graph_sheet(&SheetId::new("g-1")).ok_or("missing g-1 de")?.spec.annotations[graph_img_idx] {
        GraphAnnotation::EmbeddedImage { bounds_pt, .. } => assert!((bounds_pt.x - -36.0).abs() < 1e-4, "persisted de graph x: {}", bounds_pt.x),
        other => return Err(format!("expected graph EmbeddedImage in de, got {other:?}").into()),
    }
    Ok(())
}

mod portfolio_gallery {
    use super::*;
    use curvebook_doc::InfoSheet;
    use curvebook_palette::Rgba8;
    use curvebook_ui_egui::dialogs_canvas::CsvExportTargetKind;
    use curvebook_ui_egui::theme::UiThemeSpec;
    use curvebook_ui_egui::workspace_nav::GallerySortOrder;
    use egui::Color32;

    use crate::common::{ensure, make_default_driver};

    type GalRes = Result<(), String>;

    fn open_gallery_driver(sync_raster: bool, mode: UiThemeMode) -> Result<EguiHumanPathDriver<'static, ShellTestState>, String> {
        let mut lay_spec = LayoutSpec::default();
        lay_spec.items.push(LayoutItem::LiveGraph {
            id: String::from("panel-1"),
            graph_sheet_id: SheetId::new("gs-init"),
            bounds_pt: RectPt::new(16.0, 16.0, 180.0, 120.0),
            scale_percent: 100.0,
            badge_override: Some(String::from("A")),
        });

        let mut info = InfoSheet::new_preseeded(SheetId::new("info-exp"), "Echo Assay Info").map_err(|e| e.to_string())?;
        info.linked_data_sheets.push(SheetId::new("ds-live"));
        info.constants[0].name = String::from("Concentration");
        info.constants[0].value = ConstantValue::Number(50.0);
        info.notes_markdown = String::from("Assay temperature 37C");
        info.color_tag = Some(Rgba8::rgb(234, 88, 12));

        let doc = ShellFixture::new("Portfolio Gallery Workspace")
            .with_column("ds-frozen", "Bravo Frozen Table", ColumnDesignHint::default(), &[("Dose", &[10.0, 20.0]), ("Response", &[95.5, 82.0])])
            .with_xy("ds-live", "Alpha Live XY", "Time", &[1.0, 2.0, 3.0], &[("Signal", &[4.0, 9.0, 15.0])])
            .with_info_sheet(info)
            .with_graph_custom("gs-init", "Delta Dose Curve", "ds-live", |gs| {
                gs.initialized = true;
                gs.spec.kind = GraphKind::Xy;
                gs.color_tag = Some(Rgba8::rgb(147, 51, 234));
            })
            .with_graph("gs-uninit", "Foxtrot Pending Graph", "ds-frozen", None, false)
            .with_layout("lay-main", "Gamma Summary Layout", lay_spec)
            .with_doc_mut(|doc| {
                if let Some(ds) = doc.data_sheet_mut(&SheetId::new("ds-frozen")) {
                    ds.frozen = true;
                    ds.color_tag = Some(Rgba8::rgb(220, 38, 38));
                }
                if let Some(ds) = doc.data_sheet_mut(&SheetId::new("ds-live")) {
                    ds.color_tag = Some(Rgba8::rgb(22, 163, 74));
                }
                if let Some(lay) = doc.layout_sheet_mut(&SheetId::new("lay-main")) {
                    lay.color_tag = Some(Rgba8::rgb(13, 148, 136));
                }
                doc.active_sheet_id = Some(SheetId::new("ds-live"));
                doc.family_anchor_sheet_id = Some(SheetId::new("ds-live"));
            })
            .into_doc();

        let mut session = Session::from_document(doc);
        let kind_val = serde_json::to_value(AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).map_err(|e| e.to_string())?;
        session
            .execute("analysis.run", json!({ "sheet_id": "res-ok", "source_sheet_id": "ds-frozen", "kind": kind_val }))
            .map_err(|e| e.to_string())?;
        let mut res_doc = session.document().clone();
        if let Some(rs) = res_doc.result_sheet_mut(&SheetId::new("res-ok")) {
            rs.color_tag = Some(Rgba8::rgb(217, 119, 6));
        }
        res_doc.select_in_navigator(&SheetId::new("ds-live")).map_err(|e| e.to_string())?;
        let mut app = ShellFixture::from_doc(res_doc).into_app();
        app.nav.gallery.open = true;
        app.sync_views();
        if sync_raster {
            let mut st = ShellTestState::new(app);
            st.synchronous_raster = true;
            Ok(make_shell_driver_with_state(st, Default::default(), Tokens::from_theme_spec(&UiThemeSpec::for_mode(mode), "en")))
        } else {
            Ok(make_default_driver(app))
        }
    }

    fn flat_shapes(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> Vec<Shape> {
        let mut out = Vec::new();
        collect_shell_shapes(driver.clipped_shapes(), &mut out);
        out
    }

    #[test]
    fn r10_35_live_thumbnails_color_tags_and_status_badges_all_five_kinds() -> GalRes {
        let mut driver = open_gallery_driver(true, UiThemeMode::Light)?;
        ensure(driver.verify_pixel_to_hit_box_parity().is_clean(), "gallery initial parity failed")?;

        driver.click_widget_id("nav.collapse_rail")?;
        driver.click_widget_id("gallery.sort")?;
        driver.click_widget_id("gallery.sort.name_az")?;
        ensure(driver.verify_pixel_to_hit_box_parity().is_clean(), "gallery flat parity failed")?;

        let joined: String = extract_rendered_text_runs(driver.clipped_shapes()).iter().map(|r| r.full_text.as_str()).collect::<Vec<_>>().join(" | ");
        for expected in ["Dose", "95.5", "2 × 2", "Concentration: 50", "Assay temperature", "Warn", "Frozen", "Uninitialized", "Active"] {
            ensure(joined.contains(expected), format!("missing `{expected}` in rendered gallery"))?;
        }

        let shapes = flat_shapes(&driver);
        ensure(shapes.iter().filter(|s| matches!(s, Shape::Mesh(_))).count() >= 2, "expected textured raster meshes")?;
        let circles: Vec<Color32> = shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Circle(c) if c.fill.a() > 0 => Some(c.fill),
                _ => None,
            })
            .collect();
        for (label, col) in [
            ("Data", Color32::from_rgb(220, 38, 38)),
            ("Info", Color32::from_rgb(234, 88, 12)),
            ("Result", Color32::from_rgb(217, 119, 6)),
            ("Graph", Color32::from_rgb(147, 51, 234)),
            ("Layout", Color32::from_rgb(13, 148, 136)),
        ] {
            ensure(circles.contains(&col), format!("missing color_tag circle for {label}"))?;
        }

        let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), "en");
        for shape in &shapes {
            if let Shape::Text(t) = shape {
                let colors: Vec<Color32> = match t.override_text_color.filter(|c| *c != Color32::PLACEHOLDER) {
                    Some(c) => vec![c],
                    None => t.galley.job.sections.iter().map(|sec| sec.format.color).collect(),
                };
                for col in colors {
                    ensure(col != tokens.accent && col != tokens.link_blue, format!("R20.14 violation: blue text `{}`", t.galley.job.text))?;
                }
            }
        }
        for entry in driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("gallery.") && e.role == "button") {
            ensure(!entry.label.ends_with('…') && !entry.label.ends_with("..."), format!("R20.15 ellipsis on `{}`", entry.widget_id))?;
        }
        Ok(())
    }

    #[test]
    fn r10_35_corner_checkbox_shift_click_and_active_vs_selected_across_all_themes() -> GalRes {
        for mode in UiThemeMode::ALL {
            let mut driver = open_gallery_driver(true, mode)?;
            driver.click_widget_id("nav.collapse_rail")?;
            driver.click_widget_id("gallery.sort")?;
            driver.click_widget_id("gallery.sort.name_az")?;

            driver.click_widget_id("gallery.card.select.gs-init")?;
            ensure(driver.state().app.nav.gallery.open, "corner checkbox must keep Gallery open")?;
            ensure(driver.state().app.nav.selected_gallery_ids() == vec![SheetId::new("gs-init")], format!("gs-init selected in {mode:?}"))?;

            driver.click_widget_id("gallery.card.select.lay-main")?;
            ensure(
                driver.state().app.nav.selected_gallery_ids() == vec![SheetId::new("gs-init"), SheetId::new("lay-main")],
                format!("two selected in {mode:?}"),
            )?;

            let p_target = widget_center(&driver, "gallery.card.ds-frozen")?;
            driver.click_at_button(p_target, PointerButton::Primary, KeyModifiers { shift: true, ..Default::default() })?;
            ensure(driver.state().app.nav.selected_gallery_ids().len() >= 4, format!("Shift+Click range in {mode:?}"))?;

            driver.click_widget_id("gallery.clear_selection")?;
            driver.click_widget_id("gallery.card.select.gs-init")?;
            let active_rect = driver.frame_meta().find_by_widget_id("gallery.card.ds-live").ok_or("active card")?.clipped_rect;
            let selected_rect = driver.frame_meta().find_by_widget_id("gallery.card.gs-init").ok_or("selected card")?.clipped_rect;
            let shapes = flat_shapes(&driver);
            let find_frame = |rect: Rect, min_w: f32| {
                shapes.iter().find_map(|s| match s {
                    Shape::Rect(r) if r.rect == rect && r.stroke.width >= min_w => Some((r.fill, r.stroke.color)),
                    _ => None,
                })
            };
            let active_style = find_frame(active_rect, 1.4).ok_or_else(|| format!("missing active card frame in {mode:?}"))?;
            let selected_style = find_frame(selected_rect, 1.9).ok_or_else(|| format!("missing selected card frame in {mode:?}"))?;
            ensure(active_style != selected_style, format!("active and selected cards must be distinct in {mode:?}"))?;
            ensure(driver.verify_pixel_to_hit_box_parity().is_clean(), format!("theme {mode:?} parity failed"))?;
        }
        Ok(())
    }

    #[test]
    fn r10_35_sort_collapsible_sections_folder_counts_and_current_family_filter() -> GalRes {
        let mut driver = open_gallery_driver(false, UiThemeMode::Light)?;

        ensure(driver.frame_meta().find_by_widget_id("gallery.filter.all").ok_or("all")?.label.contains("(7)"), "All (7)")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.filter.graphs").ok_or("graphs")?.label.contains("(2)"), "Graphs (2)")?;

        for sec in ["gallery.section.data", "gallery.section.info"] {
            ensure(driver.frame_meta().find_by_widget_id(sec).is_some(), format!("missing `{sec}`"))?;
            driver.click_widget_id(sec)?;
        }
        ensure(driver.frame_meta().find_by_widget_id("gallery.section.results").is_some(), "missing results section")?;
        driver.click_widget_id("gallery.section.results")?;
        for sec in ["gallery.section.graphs", "gallery.section.layouts"] {
            ensure(driver.frame_meta().find_by_widget_id(sec).is_some(), format!("missing `{sec}`"))?;
        }
        driver.click_widget_id("gallery.section.graphs")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.card.gs-init").is_none(), "collapsed Graphs hides cards")?;
        driver.click_widget_id("gallery.section.graphs")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.card.gs-init").is_some(), "re-expanding Graphs restores cards")?;
        for sec in ["gallery.section.results", "gallery.section.info", "gallery.section.data"] {
            driver.click_widget_id(sec)?;
        }

        driver.click_widget_id("gallery.sort")?;
        driver.click_widget_id("gallery.sort.type")?;
        ensure(driver.state().app.nav.gallery.sort_order == GallerySortOrder::Type, "Sort = Type")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.section.graphs").is_some(), "Type sort keeps headers")?;

        driver.click_widget_id("gallery.sort")?;
        driver.click_widget_id("gallery.sort.name_az")?;
        ensure(driver.state().app.nav.gallery.sort_order == GallerySortOrder::NameAsc, "Sort = NameAsc")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.section.graphs").is_none(), "NameAsc flattens headers")?;

        driver.click_widget_id("gallery.select_all")?;
        ensure(driver.state().app.nav.selected_gallery_ids().first() == Some(&SheetId::new("ds-live")), "Alpha Live XY first")?;

        driver.click_widget_id("gallery.filter.current_family")?;
        ensure(driver.state().app.nav.gallery.current_family_only, "Current Family active")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.card.gs-init").is_some(), "family member gs-init visible")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.card.ds-frozen").is_none(), "unrelated ds-frozen filtered")?;
        Ok(())
    }

    #[test]
    fn r10_35_batch_split_layout_export_print_csv_dup_freeze_and_cascade_delete() -> GalRes {
        // 1. Compare in Split View.
        let mut driver = open_gallery_driver(false, UiThemeMode::Light)?;
        driver.click_widget_id("gallery.sort")?;
        driver.click_widget_id("gallery.sort.name_az")?;
        driver.click_widget_id("gallery.card.select.ds-frozen")?;
        driver.click_widget_id("gallery.card.select.gs-init")?;
        driver.click_widget_id("gallery.batch.compare_split")?;
        ensure(driver.state().app.split.enabled && !driver.state().app.nav.gallery.open, "split enabled & gallery closed")?;
        ensure(
            driver.state().app.split.primary_sheet_id == Some(SheetId::new("ds-frozen"))
                && driver.state().app.split.secondary_sheet_id == Some(SheetId::new("gs-init")),
            "split pair mismatch",
        )?;

        // 2. Print Selected, Export Selected (Target Scope), Place on New Layout.
        let mut driver = open_gallery_driver(false, UiThemeMode::Light)?;
        driver.click_widget_id("gallery.filter.graphs")?;
        driver.click_widget_id("gallery.card.select.gs-init")?;
        driver.click_widget_id("gallery.card.select.gs-uninit")?;

        driver.click_widget_id("gallery.batch.print")?;
        ensure(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::Print { .. }), "Print modal")?;
        ensure(driver.state().app.canvas_dialogs.print.job.sheet_ids.len() == 2, "Print 2 sheets")?;
        driver.click_widget_id("modal.cancel")?;

        driver.click_widget_id("gallery.batch.export")?;
        ensure(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. }), "ExportFigure modal")?;
        ensure(driver.state().app.egui_views.app_modals.export_selected_gallery_scope, "default Selected scope")?;
        driver.click_widget_id("export.scope.active")?;
        ensure(!driver.state().app.egui_views.app_modals.export_selected_gallery_scope, "Active scope")?;
        driver.click_widget_id("export.scope.selected")?;
        ensure(driver.state().app.egui_views.app_modals.export_selected_gallery_scope, "Selected scope")?;
        driver.click_widget_id("export.fmt.pdf")?;
        driver.click_widget_id("modal.ok")?;
        ensure(!matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. }), "ExportFigure closed")?;

        let before_layouts = driver.state().app.document().layout_sheets.len();
        driver.click_widget_id("gallery.batch.place_layout")?;
        ensure(!driver.state().app.nav.gallery.open, "gallery closed after Place on New Layout")?;
        ensure(driver.state().app.document().layout_sheets.len() == before_layouts + 1, "new LayoutSheet created")?;
        ensure(driver.state().app.document().layout_sheets.last().ok_or("layout")?.spec.items.len() == 2, "2 graph panels")?;

        // 3. Batch CSV Export, Freeze/Unfreeze, Duplicate, Cascade Delete Confirmation.
        let mut driver = open_gallery_driver(false, UiThemeMode::Light)?;
        driver.click_widget_id("gallery.card.select.ds-frozen")?;
        driver.click_widget_id("gallery.card.select.ds-live")?;

        driver.click_widget_id("gallery.batch.export_csv")?;
        ensure(
            matches!(&driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::CsvExportOptions(CsvExportTargetKind::DataTables { sheet_ids }) if sheet_ids.len() == 2),
            "CsvExportOptions for 2 data tables",
        )?;
        driver.click_widget_id("modal.ok")?;
        ensure(driver.state().app.canvas_dialogs.active_dialog == ActiveDialog::None, "CSV modal closed")?;

        for expected_frozen in [true, false] {
            driver.click_widget_id("gallery.batch.freeze")?;
            ensure(
                driver.state().app.document().data_sheet(&SheetId::new("ds-live")).is_some_and(|d| d.frozen == expected_frozen),
                format!("batch freeze -> {expected_frozen}"),
            )?;
        }

        let prev_data_count = driver.state().app.document().data_sheets.len();
        driver.click_widget_id("gallery.batch.duplicate")?;
        ensure(driver.state().app.document().data_sheets.len() == prev_data_count + 2, "batch Duplicate")?;

        driver.click_widget_id("gallery.batch.delete")?;
        ensure(driver.state().views.leading_dock.delete_confirm.is_some(), "cascade confirmation modal")?;
        driver.click_widget_id("nav.delete_confirm.confirm")?;
        ensure(driver.state().app.document().data_sheet(&SheetId::new("ds-live")).is_none(), "ds-live deleted")?;
        ensure(driver.state().app.document().graph_sheet(&SheetId::new("gs-init")).is_none(), "gs-init cascade deleted")?;
        Ok(())
    }

    #[test]
    fn r10_35_context_menu_keyboard_nav_footer_fit_and_navigator_folder_gallery() -> GalRes {
        let mut driver = open_gallery_driver(false, UiThemeMode::Light)?;

        driver.click_widget_id("gallery.card.select.ds-live")?;
        let summary = &driver.frame_meta().find_by_widget_id("status.summary").ok_or("status.summary")?.label;
        ensure(summary.contains("shown") && summary.contains("selected"), format!("footer summary: `{summary}`"))?;
        ensure(driver.frame_meta().find_by_widget_id("status.zoom.fit").is_some(), "footer Fit zoom")?;
        driver.click_widget_id("status.zoom.fit")?;

        let card_pt = widget_center(&driver, "gallery.card.ds-live")?;
        driver.click_at_button(card_pt, PointerButton::Secondary, KeyModifiers::default())?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.card.context_menu").is_some(), "card context menu")?;
        for entry in driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("gallery.ctx.") && e.role == "menuitem") {
            ensure(!entry.label.ends_with('…') && !entry.label.ends_with("..."), format!("R20.15 ellipsis on `{}`", entry.widget_id))?;
        }
        ensure(driver.verify_pixel_to_hit_box_parity().is_clean(), "card context menu parity failed")?;

        driver.click_widget_id("gallery.ctx.rename")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.card.rename_input").is_some(), "inline rename textbox")?;
        driver.type_text("Renamed XY Sheet")?;
        driver.press_egui_key(Key::Enter, Modifiers::NONE);
        ensure(
            driver.state().app.document().data_sheet(&SheetId::new("ds-live")).is_some_and(|s| s.title == "Renamed XY Sheet"),
            "rename committed",
        )?;

        driver.press_egui_key(Key::A, Modifiers::COMMAND);
        ensure(driver.state().app.nav.selected_gallery_ids().len() == 7, "Cmd+A selects all 7")?;
        driver.click_widget_id("gallery.clear_selection")?;
        driver.press_egui_key(Key::ArrowRight, Modifiers::NONE);
        driver.press_egui_key(Key::Space, Modifiers::NONE);
        ensure(!driver.state().app.nav.selected_gallery_ids().is_empty(), "Space toggles selection")?;
        driver.press_egui_key(Key::Enter, Modifiers::NONE);
        ensure(!driver.state().app.nav.gallery.open, "Enter opens sheet and closes Gallery")?;

        driver.click_widget_id("nav.section.data")?;
        driver.click_widget_id("nav.section.info")?;
        for removed in [
            "nav.folder.gallery.data",
            "nav.folder.gallery.info",
            "nav.folder.gallery.results",
            "nav.folder.gallery.graphs",
            "nav.folder.gallery.layouts",
        ] {
            ensure(driver.frame_meta().find_by_widget_id(removed).is_none(), format!("Navigator must not expose `{removed}`"))?;
        }
        driver.click_widget_id("menu.view")?;
        driver.click_widget_id("menu.ui.gallery.toggle")?;
        driver.click_widget_id("gallery.filter.graphs")?;
        ensure(
            driver.state().app.nav.gallery.open && driver.state().app.nav.gallery.filter_folder == Some(SheetFolderKind::Graphs),
            "Graphs filter",
        )?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.card.gs-init").is_some(), "Graphs card visible")?;
        ensure(driver.frame_meta().find_by_widget_id("gallery.card.ds-live").is_none(), "non-Graph filtered")?;
        Ok(())
    }
}

#[test]
fn r29_1_split_panes_ignore_stale_fit_false_and_footer_follows_focused_pane() -> BoxRes {
    let mut app = make_full_project_app()?;
    // Seed a stale `fit_zoom_active: false` viewport entry WITHOUT `user_zoomed_in_session`
    // (and without `canvas_dialogs.user_zoomed_sheets`), as well as pre-existing `fit_zoom_active = false`
    // on an uninitialized secondary viewport.
    app.egui_views.canvas_view.sheet_viewports.insert(
        SheetId::new("g-1"),
        CanvasPerSheetViewportState { fit_zoom_active: false, last_fit_scale: 1.0, manual_zoom: 1.75, ..Default::default() },
    );
    app.egui_views.center_stage.secondary_canvas_view.fit_zoom_active = false;
    let split_resp = handle_control_line(
        &mut app,
        r#"{"id":"s","method":"ui.split.toggle","params":{"enabled":true,"primary_sheet_id":"g-1","secondary_sheet_id":"lay-1","ratio":0.4}}"#,
    );
    assert!(split_resp.contains("\"ok\":true"), "split toggle failed: {split_resp}");
    app.execute_command("sheet.select", json!({ "sheet_id": "g-1" }))?;
    app.sync_views();

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 760.0, 1.0));

    // Both panes must start in Fit, ignoring the stale `fit = false` entry and stale secondary flag.
    assert!(driver.state().app.egui_views.canvas_view.fit_zoom_active, "primary pane must ignore stale fit=false");
    assert!(driver.state().app.egui_views.center_stage.secondary_canvas_view.fit_zoom_active, "secondary pane must open at Fit");

    let primary_fit_pct = format!("{:.0}%", driver.state().app.egui_views.canvas_view.last_effective_scale * 100.0);
    let secondary_fit_pct = format!("{:.0}%", driver.state().app.egui_views.center_stage.secondary_canvas_view.last_effective_scale * 100.0);
    assert_eq!(driver.frame_meta().find_by_widget_id("status.zoom.reset").expect("primary reset").label, primary_fit_pct);
    assert_eq!(driver.frame_meta().find_by_widget_id("status.zoom.fit").expect("primary fit").value, Some(json!(true)));

    // Zoom primary pane: only primary exits Fit; secondary stays in Fit.
    driver.click_widget_id("status.zoom.in")?;
    assert!(!driver.state().app.egui_views.canvas_view.fit_zoom_active);
    assert!(driver.state().app.egui_views.center_stage.secondary_canvas_view.fit_zoom_active);
    let primary_zoomed_pct = format!("{:.0}%", driver.state().app.egui_views.canvas_view.last_effective_scale * 100.0);
    assert_ne!(primary_zoomed_pct, primary_fit_pct);
    assert_eq!(driver.frame_meta().find_by_widget_id("status.zoom.fit").expect("primary fit off").value, Some(json!(false)));
    assert_eq!(driver.frame_meta().find_by_widget_id("status.zoom.reset").expect("primary zoomed reset").label, primary_zoomed_pct);

    // Focus secondary pane (`lay-1`): footer Fit chip & percentage readout must follow secondary pane.
    driver.click_widget_id("canvas.split.viewport")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("status.zoom.fit").expect("secondary fit on").value, Some(json!(true)));
    assert_eq!(driver.frame_meta().find_by_widget_id("status.zoom.reset").expect("secondary reset").label, secondary_fit_pct);

    // Switching primary away and back to `g-1` within this session restores `g-1`'s user-zoomed state.
    driver.click_widget_id("canvas.viewport")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("status.zoom.fit").expect("primary still un-fitted").value, Some(json!(false)));
    assert_eq!(driver.frame_meta().find_by_widget_id("status.zoom.reset").expect("primary still zoomed").label, primary_zoomed_pct);
    Ok(())
}

#[test]
fn split_wheel_and_pinch_zoom_stay_in_the_hovered_pane() -> BoxRes {
    let mut app = make_full_project_app()?;
    configure_split(&mut app, "g-1", "lay-1");
    app.execute_command("sheet.select", json!({ "sheet_id": "g-1" }))?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 760.0, 1.0));
    let primary_before = driver.state().app.egui_views.canvas_view.last_paper_rect_pt.ok_or("missing primary paper")?;
    let secondary_before = driver.state().app.egui_views.center_stage.secondary_canvas_view.last_paper_rect_pt.ok_or("missing secondary paper")?;
    let position = secondary_before.center() + egui::vec2(36.0, 20.0);
    driver.dispatch_events(vec![egui::Event::PointerMoved(position), egui::Event::Zoom(1.25)]);
    let views = &driver.state().app.egui_views;
    assert_eq!(views.canvas_view.last_paper_rect_pt, Some(primary_before));
    assert!(views.canvas_view.fit_zoom_active);
    let secondary = &views.center_stage.secondary_canvas_view;
    let zoomed = secondary.last_paper_rect_pt.ok_or("missing zoomed paper")?;
    assert!(zoomed.width() > secondary_before.width());
    let before_anchor = (position - secondary_before.min) / secondary_before.width();
    let after_anchor = (position - zoomed.min) / zoomed.width();
    assert!((before_anchor - after_anchor).length() < 0.001, "pinch moved its pointer anchor");

    driver.dispatch_events(vec![egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 60.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::COMMAND,
    }]);
    let views = &driver.state().app.egui_views;
    assert_eq!(views.canvas_view.last_paper_rect_pt, Some(primary_before));
    assert_ne!(views.center_stage.secondary_canvas_view.last_paper_rect_pt, Some(zoomed));
    Ok(())
}

#[test]
fn r29_8_unified_split_pane_headers_and_baseline_parity() -> BoxRes {
    let mut app = ShellFixture::from_doc(make_full_project_app()?.document().clone())
        .with_xy("xy-2", "Dose XY", "X", &[1.0, 2.0], &[("Y", &[3.0, 4.0])])
        .select_in_navigator("col-1")
        .into_app();
    configure_split(&mut app, "col-1", "xy-2");

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1360.0, 800.0, 1.0));
    let meta = driver.frame_meta();
    let hdr_p = meta.find_by_widget_id("split.header.primary").ok_or("missing split.header.primary")?.clipped_rect;
    let hdr_s = meta.find_by_widget_id("split.header.secondary").ok_or("missing split.header.secondary")?.clipped_rect;
    assert!((hdr_p.height() - 32.0).abs() <= 0.1 && (hdr_s.height() - 32.0).abs() <= 0.1, "32 pt datum: {hdr_p:?} vs {hdr_s:?}");
    assert!((hdr_p.top() - hdr_s.top()).abs() <= 0.1 && (hdr_p.bottom() - hdr_s.bottom()).abs() <= 0.1, "baseline parity");

    for wid in [
        "split.primary_selector",
        "split.secondary_selector",
        "split.header.swap.primary",
        "split.swap",
        "split.header.close.primary",
        "split.close",
        "split.header.archetype.primary",
        "split.header.archetype.secondary",
    ] {
        assert!(meta.find_by_widget_id(wid).is_some(), "Data || Data header missing `{wid}`");
    }

    // Swapping via Primary's unified header swaps sheets; switching Secondary to Graph hides only Secondary's archetype badge.
    driver.click_widget_id("split.header.swap.primary")?;
    assert_eq!(
        (
            driver.state().app.split.primary_sheet_id.as_ref().map(SheetId::as_str),
            driver.state().app.split.secondary_sheet_id.as_ref().map(SheetId::as_str),
        ),
        (Some("xy-2"), Some("col-1"))
    );

    driver.state_mut().app.split.secondary_sheet_id = Some(SheetId::new("g-1"));
    driver.run_settled();
    let meta2 = driver.frame_meta();
    assert!(meta2.find_by_widget_id("split.header.archetype.primary").is_some());
    assert!(meta2.find_by_widget_id("split.header.archetype.secondary").is_none(), "Graph pane must omit archetype badge");

    driver.click_widget_id("split.header.close.primary")?;
    assert!(!driver.state().app.split.enabled);
    Ok(())
}

#[test]
fn results_table_keyboard_nav_scroll_range_copy_matches_headless() -> BoxRes {
    // 1. Run a real headless DescriptiveStats analysis so we have a multi-row result table
    //    whose rows exceed a compact viewport and an independent headless oracle.
    let mut headless = Session::new();
    let ds_val = headless.execute("sheet.createData", json!({ "kind": "column", "title": "Assay", "cols": 2, "rows": 8 }))?;
    let ds_id = ds_val.payload["sheet_id"].as_str().ok_or("missing ds sheet_id")?.to_owned();
    let ctrl_vals = [10.2, 11.4, 9.8, 10.9, 12.1, 10.5, 11.0, 9.9];
    let trt_vals = [14.5, 15.8, 13.9, 16.2, 15.1, 14.8, 15.4, 16.0];
    for (r, (&c, &t)) in ctrl_vals.iter().zip(trt_vals.iter()).enumerate() {
        headless.execute("table.setCell", json!({ "sheet_id": ds_id, "row": r, "col": 0, "subcol": 0, "value": c }))?;
        headless.execute("table.setCell", json!({ "sheet_id": ds_id, "row": r, "col": 1, "subcol": 0, "value": t }))?;
    }
    let res_val = headless.execute(
        "analysis.add",
        json!({
            "source_sheet_id": ds_id,
            "kind": AnalysisKind::DescriptiveStats(DescriptiveSpec::default()),
            "title": "Descriptive Summary",
        }),
    )?;
    let res_id = res_val.payload["sheet_id"].as_str().ok_or("missing result sheet_id")?.to_owned();
    headless.execute("sheet.select", json!({ "sheet_id": res_id }))?;
    let oracle_doc = headless.document().clone();
    let oracle_rs = oracle_doc.result_sheet(&SheetId::new(res_id.as_str())).ok_or("missing oracle ResultSheet")?;
    let oracle_tab = oracle_rs.tabs.first().ok_or("missing oracle ResultTab")?;
    assert!(oracle_tab.rows.len() >= 12, "expected >= 12 descriptive rows, got {}", oracle_tab.rows.len());

    let mut app = UiApp::from_session(Session::from_document(oracle_doc.clone()));
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    app.sync_views();

    // Compact height (340 pt) ensures lower rows are strictly below the initial scroll boundary.
    let mut driver = make_shell_driver(app, ViewportMetrics::new(960.0, 340.0, 1.0));
    let last_data_row = oracle_tab.rows.len() - 1;
    let last_wid = format!("result.cell.{last_data_row}.0");
    assert!(
        driver.frame_meta().find_by_widget_id(&last_wid).is_none(),
        "last row {last_wid} should start below the compact viewport scroll boundary"
    );

    let initial_max_visible_row = driver
        .frame_meta()
        .entries
        .iter()
        .filter_map(|e| e.widget_id.strip_prefix("result.cell.")?.split_once('.')?.0.parse::<usize>().ok())
        .max()
        .ok_or("no visible result.cell.* entries")?;
    assert!(initial_max_visible_row < last_data_row, "table must be scrollable in compact viewport");

    // Focus cell (0, 0), extend selection across the scroll boundary with Shift+PageDown + Shift+ArrowRight.
    driver.click_widget_id("result.cell.0.0")?;
    driver.press_egui_key(Key::PageDown, Modifiers::SHIFT);
    driver.press_egui_key(Key::PageDown, Modifiers::SHIFT);
    driver.press_egui_key(Key::PageDown, Modifiers::SHIFT);
    driver.press_egui_key(Key::ArrowRight, Modifiers::SHIFT);

    let sel_range = driver.state().app.egui_views.results_view.selected_range(&SheetId::new(res_id.as_str()), 0).ok_or("missing selected_range")?;
    assert_eq!(sel_range.0, 0, "anchor row must stay at 0");
    assert!(
        sel_range.1 > initial_max_visible_row,
        "Shift+PageDown must extend selection past initial scroll boundary {initial_max_visible_row}, got row {}",
        sel_range.1
    );
    assert_eq!((sel_range.2, sel_range.3), (0, 1), "Shift+ArrowRight must include both columns");
    assert!(
        driver.state().app.egui_views.results_view.scroll_offset_y > 0.0,
        "keyboard navigation past viewport bottom must scroll table vertically"
    );
    let target_wid = format!("result.cell.{}.1", sel_range.1);
    assert!(driver.frame_meta().find_by_widget_id(&target_wid).is_some(), "focused cell {target_wid} must be scrolled into view");

    // Copy via the visible Copy button and verify against the headless ResultTab oracle.
    driver.click_widget_id("result.copy_selection")?;
    let copied = driver.state().app.canvas_dialogs.result_view.last_copied_tsv.clone().ok_or("missing copied TSV")?;
    let expected_lines: Vec<String> = (sel_range.0..=sel_range.1)
        .map(|r| {
            let mut parts = vec![oracle_tab.row_labels.get(r).cloned().unwrap_or_else(|| format!("Row {}", r + 1))];
            for c in sel_range.2..=sel_range.3 {
                parts.push(format_result_cell_display_text(&oracle_tab.rows[r][c], oracle_rs, oracle_tab));
            }
            parts.join("\t")
        })
        .collect();
    let expected_tsv = if sel_range.0 == 0 && sel_range.1 == last_data_row {
        let hdr = format!("Row\t{}\t{}", oracle_tab.column_headers[0], oracle_tab.column_headers[1]);
        format!("{hdr}\n{}", expected_lines.join("\n"))
    } else {
        expected_lines.join("\n")
    };
    assert_eq!(copied, expected_tsv, "copied keyboard range must match headless ResultTab values");

    // Verify Home / End / PageUp movement.
    driver.press_egui_key(Key::Home, Modifiers::NONE);
    assert_eq!(driver.state().app.egui_views.results_view.selected_range(&SheetId::new(res_id.as_str()), 0), Some((sel_range.1, sel_range.1, 0, 0)));
    driver.press_egui_key(Key::End, Modifiers::NONE);
    assert_eq!(driver.state().app.egui_views.results_view.selected_range(&SheetId::new(res_id.as_str()), 0), Some((sel_range.1, sel_range.1, 1, 1)));
    driver.press_egui_key(Key::PageUp, Modifiers::NONE);
    let after_pgup = driver.state().app.egui_views.results_view.selected_range(&SheetId::new(res_id.as_str()), 0).ok_or("after pgup")?;
    assert!(after_pgup.0 < sel_range.1, "PageUp must move selection upward");

    // 2. Verify collapsed-section navigation skips hidden rows and range copy omits them.
    let sec_app = ShellFixture::new("CollapsedCopy")
        .with_column_grid("ds-c", "DS", 2, 2)
        .with_result("res-c", "Sectioned", "ds-c", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |r| {
            r.status = ResultStatus::UpToDate;
            r.tabs = vec![make_tab(
                "t0",
                "Summary",
                ResultTabKind::MainSummary,
                &["Value"],
                &["Sec A", "A1", "A2", "Sec B", "B1_HIDDEN", "B2_HIDDEN", "Sec C", "C1"],
                vec![
                    vec![ResultCell::Empty],
                    vec![num_cell(10.0)],
                    vec![num_cell(20.0)],
                    vec![ResultCell::Empty],
                    vec![num_cell(991.0)],
                    vec![num_cell(992.0)],
                    vec![ResultCell::Empty],
                    vec![num_cell(30.0)],
                ],
                &[],
            )];
        })
        .with_active_sheet("res-c")
        .into_app();
    let mut sec_app = sec_app;
    sec_app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    let mut sec_drv = make_shell_driver(sec_app, ViewportMetrics::new(800.0, 500.0, 1.0));
    sec_drv.click_widget_id("result.section.3")?;
    sec_drv.click_widget_id("result.cell.1.0")?;
    sec_drv.press_egui_key(Key::ArrowDown, Modifiers::SHIFT);
    sec_drv.press_egui_key(Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(
        sec_drv.state().app.egui_views.results_view.selected_range(&SheetId::new("res-c"), 0),
        Some((1, 7, 0, 0)),
        "Shift+Down across collapsed Sec B must land on visible row C1 (raw row 7)"
    );
    sec_drv.click_widget_id("result.copy_selection")?;
    let sec_copied = sec_drv.state().app.canvas_dialogs.result_view.last_copied_tsv.clone().ok_or("missing sec copied TSV")?;
    assert_eq!(sec_copied, "Value\nA1\t10\nA2\t20\nC1\t30", "hidden rows inside collapsed Sec B must not be copied");
    Ok(())
}

#[test]
fn n6_split_pane_result_tab_overflow_and_ctrl_pagedown_switching() -> BoxRes {
    let mut app = ShellFixture::default_project().with_xy("xy-s1", "XY 1", "X", &[1.0, 2.0, 3.0], &[("Y", &[2.0, 4.0, 6.0])]).into_app();
    let mut doc = app.document().clone();
    for rs_id in ["res-split-a", "res-split-b"] {
        let mut rs = ResultSheet::new(
            AnalysisSpec::new(rs_id, "xy-s1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        rs.id = SheetId::new(rs_id);
        rs.status = ResultStatus::UpToDate;
        rs.tabs = (0..7)
            .map(|i| {
                make_tab(
                    &format!("tab-{i}"),
                    &format!("Very Long Summary Tab Header {i}"),
                    if i == 0 { ResultTabKind::MainSummary } else { ResultTabKind::Diagnostics },
                    &["Metric"],
                    &["R2"],
                    vec![vec![num_cell(0.9)]],
                    &[],
                )
            })
            .collect();
        doc.result_sheets.push(rs);
    }
    app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("sheet.select", json!({ "sheet_id": "res-split-a" }))?;
    configure_split(&mut app, "res-split-a", "res-split-b");
    app.sync_views();

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    // Verify overflow chip opens & switches Result tabs cleanly without Area ID collision.
    let secondary_before =
        driver.state().views.center_stage.secondary_results_view.per_sheet_active_tab.get(&SheetId::new("res-split-b")).copied().unwrap_or(0);
    assert!(driver.frame_meta().find_by_widget_id("result.tabs.overflow").is_some(), "expected overflowing result tabs in split view");
    driver.click_widget_id("result.tabs.overflow")?;
    assert!(driver.frame_meta().find_by_widget_id("popup.result.tabs.overflow").is_some(), "overflow popup must open cleanly");

    // Close overflow popup, focus secondary Result pane, and advance its tab via Ctrl+PageDown without altering primary's tab index.
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    let sec_hdr = driver.frame_meta().find_by_widget_id("split.header.secondary").ok_or("missing split.header.secondary")?.clipped_rect;
    driver.click_at(pos2(sec_hdr.center().x, sec_hdr.bottom() + 80.0))?;
    assert_eq!(driver.state().views.center_stage.focused_split_pane, SplitPaneSlot::Secondary);
    driver.press_egui_key(Key::PageDown, Modifiers::CTRL);
    let secondary_after =
        driver.state().views.center_stage.secondary_results_view.per_sheet_active_tab.get(&SheetId::new("res-split-b")).copied().unwrap_or(0);
    assert_eq!(secondary_after, secondary_before + 1, "Ctrl+PageDown in focused secondary pane must advance its active tab");
    Ok(())
}

#[test]
fn results_table_accesskit_headers_cells_indices_and_selection() -> BoxRes {
    let app = ShellFixture::new("AkResults")
        .with_column_grid("ds-ak", "DS", 2, 2)
        .with_result("res-ak", "Ak Summary", "ds-ak", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |r| {
            r.status = ResultStatus::UpToDate;
            r.tabs = vec![make_tab(
                "summary",
                "Summary",
                ResultTabKind::MainSummary,
                &["Mean", "SD"],
                &["Group Stats", "Control", "Treated"],
                vec![vec![ResultCell::Empty, ResultCell::Empty], vec![num_cell(12.5), num_cell(1.25)], vec![num_cell(18.0), ResultCell::Empty]],
                &[],
            )];
        })
        .with_active_sheet("res-ak")
        .into_app();

    let mut driver = make_shell_driver(app, ViewportMetrics::new(900.0, 500.0, 1.0));
    driver.click_widget_id("result.cell.1.0")?;

    let ak = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
    let col_headers: Vec<_> = ak
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::accesskit::Role::ColumnHeader)
        .map(|(_, n)| (accesskit_accessible_name(n).unwrap_or("").to_owned(), n.row_index(), n.column_index()))
        .collect();
    assert!(
        col_headers.iter().any(|(name, r, c)| name == "Row / Metric" && *r == Some(0) && *c == Some(0)),
        "missing corner ColumnHeader in {col_headers:?}"
    );
    assert!(col_headers.iter().any(|(name, r, c)| name == "Mean" && *r == Some(0) && *c == Some(1)), "missing Mean ColumnHeader in {col_headers:?}");
    assert!(col_headers.iter().any(|(name, r, c)| name == "SD" && *r == Some(0) && *c == Some(2)), "missing SD ColumnHeader in {col_headers:?}");

    let row_headers: Vec<_> = ak
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::accesskit::Role::RowHeader)
        .map(|(_, n)| (accesskit_accessible_name(n).unwrap_or("").to_owned(), n.row_index(), n.column_index()))
        .collect();
    assert!(
        row_headers.iter().any(|(name, r, c)| name == "Control" && *r == Some(2) && *c == Some(0)),
        "missing Control RowHeader at row 2 col 0 in {row_headers:?}"
    );
    assert!(
        row_headers.iter().any(|(name, r, c)| name == "Treated" && *r == Some(3) && *c == Some(0)),
        "missing Treated RowHeader at row 3 col 0 in {row_headers:?}"
    );

    let find_cell_ak = |wid: &str| -> Result<&egui::accesskit::Node, String> {
        let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing frame_meta for {wid}"))?;
        ak.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).map(|(_, n)| n).ok_or_else(|| format!("missing AK node for {wid}"))
    };

    let c10 = find_cell_ak("result.cell.1.0")?;
    assert_eq!(c10.role(), egui::accesskit::Role::Cell);
    assert_eq!(accesskit_accessible_name(c10), Some("Mean, Control: 12.5"));
    assert_eq!(c10.row_index(), Some(2));
    assert_eq!(c10.column_index(), Some(1));
    assert_eq!(c10.is_selected(), Some(true));

    let c11 = find_cell_ak("result.cell.1.1")?;
    assert_eq!(c11.role(), egui::accesskit::Role::Cell);
    assert_eq!(accesskit_accessible_name(c11), Some("SD, Control: 1.25"));
    assert_eq!(c11.row_index(), Some(2));
    assert_eq!(c11.column_index(), Some(2));
    assert_eq!(c11.is_selected(), Some(false));

    let c21 = find_cell_ak("result.cell.2.1")?;
    assert_eq!(c21.role(), egui::accesskit::Role::Cell);
    assert_eq!(accesskit_accessible_name(c21), Some("SD, Treated"));
    assert_eq!(c21.row_index(), Some(3));
    assert_eq!(c21.column_index(), Some(2));
    assert_eq!(c21.is_selected(), Some(false));

    // Collapsing the section updates its AccessKit expanded state to false.
    driver.click_widget_id("result.section.0")?;
    let ak2 = driver.accesskit_tree().ok_or("missing AccessKit tree after collapse")?;
    let sec_entry = driver.frame_meta().find_by_widget_id("result.section.0").ok_or("missing result.section.0")?;
    let sec_node = ak2.nodes.iter().find(|(id, _)| *id == sec_entry.accesskit_id).map(|(_, n)| n).ok_or("missing section AK node")?;
    assert_eq!(sec_node.is_expanded(), Some(false));
    Ok(())
}

#[test]
fn n7_derived_result_extract_chain_updates_on_source_edit_and_rejects_terminal_report() -> BoxRes {
    let mut app = ShellFixture::default_project()
        .with_xy("xy-n7", "Dose XY", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[10.0, 20.0, 30.0, 40.0])])
        .with_column("col-n7", "Column N7", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])
        .into_app();
    app.execute_command("analysis.run", json!({ "source_sheet_id": "xy-n7", "sheet_id": "res-norm", "kind": "normalize" }))?;
    app.execute_command("analysis.run", json!({ "source_sheet_id": "res-norm", "sheet_id": "res-fit-chain", "kind": "linear_regression" }))?;
    app.execute_command("analysis.run", json!({ "source_sheet_id": "col-n7", "sheet_id": "res-terminal", "kind": "unpaired_t" }))?;

    // Chaining a downstream analysis from a non-analyzable inferential report fails with a typed explanation.
    let terminal_err = app.execute_command("analysis.run", json!({ "source_sheet_id": "res-terminal", "kind": "descriptive_stats" })).unwrap_err();
    assert!(!terminal_err.message().is_empty());

    // Render derived `res-norm` -> exposes right-aligned `result.analyze_derived` (`Analyze…`); terminal `res-terminal` does not.
    app.execute_command("sheet.select", json!({ "sheet_id": "res-norm" }))?;
    app.sync_views();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 760.0, 1.0));
    assert!(driver.frame_meta().find_by_widget_id("result.analyze_derived").is_some(), "derived result sheet must expose Analyze… button");
    driver.click_widget_id("result.analyze_derived")?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::None;

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "res-terminal" }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("result.analyze_derived").is_none(), "terminal inferential report must not expose Analyze…");

    // Edit upstream source cell on `xy-n7` -> both `res-norm` and downstream `res-fit-chain` recompute!
    let slope_before = driver
        .state()
        .app
        .document()
        .result_sheet(&SheetId::new("res-fit-chain"))
        .and_then(|rs| rs.scalars.iter().find(|s| s.key == "Slope").map(|s| s.value))
        .ok_or("missing chained slope")?;
    driver.state_mut().app.execute_command("table.setCell", json!({ "sheet_id": "xy-n7", "row": 3, "col": 0, "subcol": 0, "value": 100.0 }))?;
    let slope_after = driver
        .state()
        .app
        .document()
        .result_sheet(&SheetId::new("res-fit-chain"))
        .and_then(|rs| rs.scalars.iter().find(|s| s.key == "Slope").map(|s| s.value))
        .ok_or("missing chained slope after edit")?;
    assert!((slope_after - slope_before).abs() > 1e-6, "upstream edit must propagate through derived ResultSheet to downstream fit");
    Ok(())
}

#[test]
fn n11_diagnostic_banner_excludes_summary_headers_and_deleted_upstream_links() -> BoxRes {
    use curvebook_ui_egui::dialogs_canvas::AssumptionDiagnosticBanner;

    // 1. NL ResultSheet with non-dataset summary headers (`Term`, `Estimate`, `Summary`, `Group`) must NOT miscount dataset columns.
    let mut rs = ResultSheet::new(
        AnalysisSpec::new("res-nl-n11", "xy-1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    rs.status = ResultStatus::UpToDate;
    rs.tabs = vec![make_tab(
        "nl-fit",
        "Nonlinear fit",
        ResultTabKind::MainSummary,
        &["Term", "Estimate", "Summary", "Vehicle", "Drug A"],
        &["Status"],
        vec![vec![
            ResultCell::Text(String::from("IC50")),
            num_cell(1.0),
            ResultCell::Text(String::from("OK")),
            ResultCell::Text(String::from("Ambiguous")),
            num_cell(4.2),
        ]],
        &[],
    )];
    let banner = AssumptionDiagnosticBanner::from_result_localized(&rs, "en").ok_or("expected ambiguity banner")?;
    assert!(
        banner.summary.contains("1 of 2 datasets") && banner.summary.contains("Vehicle"),
        "banner must exclude Term/Estimate/Summary and report `1 of 2 datasets`, got: {}",
        banner.summary
    );

    // 2. LinkedDataRegion pointing to a deleted upstream ResultSheet must NOT surface a stale linked banner.
    let mut app = ShellFixture::default_project().with_xy("xy-d", "Linked XY", "X", &[1.0, 2.0], &[("Y", &[3.0, 4.0])]).into_app();
    let mut doc = app.document().clone();
    if let Some(ds) = doc.data_sheet_mut(&SheetId::new("xy-d")) {
        ds.linked_regions.push(LinkedDataRegion {
            id: String::from("lnk-deleted"),
            spec: ImportLinkSpec {
                source: LinkSource::InternalSheet {
                    sheet_id: SheetId::new("deleted-res-999"),
                    kind: InternalLinkKind::AnalyzableResultSheet,
                    tab_id: None,
                    range: SheetCellRange { start: CellCoord::new(0, 0, 0), end: CellCoord::new(1, 0, 0) },
                },
                placement: ImportPlacementSpec::default(),
                filter: ImportFilterSpec::default(),
            },
            target_range: SheetCellRange { start: CellCoord::new(0, 0, 0), end: CellCoord::new(1, 0, 0) },
            provenance_summary: String::from("Deleted Result"),
            owned_cells: None,
        });
    }
    app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-d" }))?;
    app.sync_views();
    let driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 720.0, 1.0));
    assert!(driver.frame_meta().find_by_widget_id("canvas.linked_banner").is_none(), "deleted upstream link must not render a stale banner");
    Ok(())
}
