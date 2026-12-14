//! Consolidated Trailing Studio, Status Footer, InfoSheet, Graph Inspector, and Layout tests.
//! Re-homed from `r15_3_studio_footer`, `audit_p7_sec17`, `r15_6_wave_b_info_graph`,
//! `gap_desktop_ui_fixes`, `r10_27_layout_theme_paths`, and `r13_10_format_graph_controls`.
#![forbid(unsafe_code)]

use std::sync::Arc;

use curvebook_chart::{ChartScene, PathCmd, ScenePrimitive};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisSpec, CartesianOrientation, Cell, CellCoord, CellValue, ChecklistItem, ChecklistStatus, ColorChannelMapping,
    ColumnDesignHint, ColumnTable, ConstantValue, CropInsetsPt, CurveSamplePoint, DataSheet, DescriptiveSpec, DiagnosticPlotKind, EmbeddedTableStyle,
    ErrorBarDirection, ErrorBarMetric, ErrorCode, FittedCurveOverlay, FramePreset, GraphAnnotation, GraphKind, GraphSheet, GraphicalDataObject,
    HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoConstant, InfoSheet, InternalLinkKind, LayoutItem, LayoutSpec, LinkSource,
    LinkedDataRegion, MultipleVariablesTable, NonlinearFitSpec, ParameterRule, ParameterScope, PhysicalUnit, ProjectDocument, RectPt,
    RegressionOverlaySpec, ReplicateLineMode, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetCellRange,
    SheetId, SourceCellId, SubcolumnMode, SummaryMeasure, TableArchetype, VariableRole, VariableSource, XColumnMode, XyTable,
};
use curvebook_engine::Session;
use curvebook_math::AxisScale;
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8};
use curvebook_tools::GridCellCoord;
use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, copy_result_table_to_clipboard};
use curvebook_ui_egui::egui_shell::canvas_view::{CanvasHoverReadout, CanvasViewContext, CanvasViewEguiState, render_canvas_view_for_sheet};
use curvebook_ui_egui::egui_shell::center_stage::SplitPaneSlot;
use curvebook_ui_egui::egui_shell::data_grid::{ColumnGridEguiState, ColumnGridRenderContext, render_data_grid, resolve_grid_selection};
use curvebook_ui_egui::egui_shell::driver::{
    BETA_LOCALE_CODES, EguiHumanPathDriver, RegionBudgets, TextBleedPolicy, accesskit_accessible_name, build_driver_font_definitions,
    check_region_control_budgets, collect_tooltip_texts_from_accesskit,
};
use curvebook_ui_egui::egui_shell::info_view::{InfoViewEguiState, render_info_view_for_sheet};
use curvebook_ui_egui::egui_shell::inspect_bridge::{check_accesskit_scrollbar_non_overlap, render_egui_shell_frame};
use curvebook_ui_egui::egui_shell::results_view::{ResultsViewEguiState, render_results_view_for_sheet};
use curvebook_ui_egui::egui_shell::status_footer::{QUICK_STATS_CELL_CAP, QuickStatsCache, compute_cached_quick_stats};
use curvebook_ui_egui::egui_shell::trailing_studio::{
    GraphStudioTab, ResultsStudioTab, StudioContextSurface, TrailingStudioContext, TrailingStudioEguiState, arrange_layout_grid_items,
    build_set_display_decimals_payloads, collect_info_downstream_references, render_trailing_studio, resolve_formula_operand_highlights,
    resolve_studio_surface, studio_formula_signature,
};
use curvebook_ui_egui::egui_shell::welcome_hub::{WelcomeHubEguiState, WelcomeLeftMode, render_welcome_hub};
use curvebook_ui_egui::egui_shell::{
    EguiShellViewState, FrameInspectMeta, LayoutMetrics, PendingUiIntents, ResponsiveShellLayout, ShellLayoutInput, Tokens, UiIntent,
    has_label_text_selection,
};
use curvebook_ui_egui::inspect::ZLayer;
use curvebook_ui_egui::interaction::{KeyModifiers, PointerButton, UiInputEvent, ViewportMetrics, dispatch_ui_event};
use curvebook_ui_egui::os_integration::StubPlatformClipboardAdapter;
use curvebook_ui_egui::theme::{UiThemeMode, UiThemeSpec};
use curvebook_ui_egui::{
    AssumptionDiagnosticBanner, RenderTargetSpec, ScreenshotRegionTarget, UiApp, dispatch_ui_command, is_desktop_host_routed_command,
};
use egui::{Event, Key, Modifiers, Pos2, pos2, vec2};
use serde_json::{Value, json};

use crate::common::{
    ShellFixture, ShellTestState, TestRes, assert_clean_parity, ensure, make_shell_driver, make_shell_driver_with_state, select_nav_kind_filter,
    set_textbox, sync_app_to_driver, widget_center, widget_rect,
};
use crate::helpers::{
    assert_widgets, click_input, dbl_click_widget, exec, gui, has_widget, inline_edit_widget, inspector_click, inspector_set_textbox,
    make_result_sheet, make_result_tab, make_sync_commit_driver, make_sync_driver, run_egui_pass_with_ctx, run_panel_driver, scroll_inspector_to,
    seed_column_app, select_sheet_driver as select_sheet, ui_cmd, widget_enabled, widget_label, widget_value,
};

// ---------------------------------------------------------------------------
// Shared suite helpers
// ---------------------------------------------------------------------------

fn exec_batch(app: &mut UiApp, cmds: &[(&str, Value)]) -> TestRes {
    for (cmd, params) in cmds {
        exec(app, cmd, params.clone())?;
    }
    Ok(())
}

fn edit_doc(app: &mut UiApp, f: impl FnOnce(&mut ProjectDocument) -> TestRes) -> TestRes {
    let mut doc = app.document().clone();
    f(&mut doc)?;
    *app.session_mut() = Session::from_document(doc);
    Ok(())
}

fn click_seq<S>(driver: &mut EguiHumanPathDriver<'_, S>, wids: &[&str]) -> TestRes {
    for &wid in wids {
        driver.click_widget_id(wid)?;
    }
    Ok(())
}

fn undo_settled(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) -> TestRes {
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    driver.run_settled();
    Ok(())
}

fn open_app(f: ShellFixture, inspector: bool) -> UiApp {
    let mut app = f.into_app();
    (app.nav.welcome.open, app.egui_views.launcher_open, app.nav.inspector_open) = (false, false, inspector);
    app
}

fn graph_sheet<'a>(app: &'a UiApp, id: &str) -> Result<&'a GraphSheet, String> {
    app.document().graph_sheet(&SheetId::new(id)).ok_or_else(|| format!("missing graph `{id}`"))
}

fn data_sheet<'a>(app: &'a UiApp, id: &str) -> Result<&'a DataSheet, String> {
    app.document().data_sheet(&SheetId::new(id)).ok_or_else(|| format!("missing data `{id}`"))
}

fn layout_spec<'a>(app: &'a UiApp, id: &str) -> Result<&'a LayoutSpec, String> {
    app.document().layout_sheet(&SheetId::new(id)).map(|l| &l.spec).ok_or_else(|| format!("missing layout `{id}`"))
}

fn info_const<'a>(app: &'a UiApp, sid: &str, name: &str) -> Option<&'a ConstantValue> {
    app.document().info_sheet(&SheetId::new(sid)).and_then(|s| s.get_constant(name)).map(|c| &c.value)
}

fn ts<'a>(d: &'a EguiHumanPathDriver<'_, ShellTestState>) -> &'a TrailingStudioEguiState {
    &d.state().views.trailing_studio
}

fn gs<'a>(d: &'a EguiHumanPathDriver<'_, ShellTestState>, id: &str) -> Result<&'a GraphSheet, String> {
    graph_sheet(&d.state().app, id)
}

fn ds<'a>(d: &'a EguiHumanPathDriver<'_, ShellTestState>, id: &str) -> Result<&'a DataSheet, String> {
    data_sheet(&d.state().app, id)
}

fn active_sheet_str(app: &UiApp) -> Option<&str> {
    app.document().active_sheet_id.as_ref().map(SheetId::as_str)
}

fn assert_clean_frame(driver: &EguiHumanPathDriver<'_, ShellTestState>, label: &str) -> TestRes {
    ensure(driver.state().last_intent_error.is_none(), format!("{label}: intent error: {:?}", driver.state().last_intent_error))?;
    assert_clean_parity(driver, label)
}

fn full_widget_label<S>(d: &EguiHumanPathDriver<'_, S>, wid: &str) -> Result<String, String> {
    let e = d.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
    Ok(e.full_label.clone().unwrap_or_else(|| e.label.clone()))
}

fn has_engine_cmd(intents: &PendingUiIntents, cmd: &str, pred: impl Fn(&Value) -> bool) -> bool {
    intents.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { command_id, params } if command_id == cmd && pred(params)))
}

fn has_ui_cmd(intents: &PendingUiIntents, cmd: &str, pred: impl Fn(&Value) -> bool) -> bool {
    intents.intents().iter().any(|i| matches!(i, UiIntent::UiCommand { command_id, params } if command_id == cmd && pred(params)))
}

fn bar_gdo() -> GraphicalDataObject {
    GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgb(40, 120, 220),
        border_color: Rgba8::BLACK,
        border_width_pt: 1.0,
        replicate_overlay: None,
    }
}

fn set_scrub_field(drv: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, right_offset_pt: f32, text: &str) -> TestRes {
    let r = widget_rect(drv, wid)?;
    drv.click_at(pos2((r.right() - right_offset_pt).max(r.left() + 6.0), r.center().y))?;
    for _ in 0..12 {
        drv.press_egui_key(Key::Backspace, Modifiers::NONE);
    }
    drv.type_text(text)?;
    drv.press_egui_key(Key::Enter, Modifiers::NONE);
    drv.run_settled();
    Ok(())
}

fn studio_layout(w: f32, h: f32, navigator_open: bool) -> ResponsiveShellLayout {
    LayoutMetrics::CANONICAL.solve_shell_layout(ShellLayoutInput {
        viewport_w_pt: w,
        viewport_h_pt: h,
        empty_workspace: false,
        navigator_open,
        inspector_open: true,
        family_open: navigator_open,
        leading_user_collapsed: false,
        trailing_user_collapsed: false,
        leading_width_override_pt: None,
        trailing_width_override_pt: None,
        host_draws_menu_bar: false,
        is_rtl: false,
    })
}

struct StudioPass {
    ctx: egui::Context,
    ts: TrailingStudioEguiState,
    tok: Tokens,
    layout: ResponsiveShellLayout,
}

impl StudioPass {
    fn new(app: &UiApp, ts: TrailingStudioEguiState, layout: ResponsiveShellLayout) -> Self {
        Self { ctx: egui::Context::default(), ts, tok: Tokens::from_theme_spec(&app.theme, &app.locale), layout }
    }

    fn run_inner(
        ctx: &egui::Context,
        app: &UiApp,
        ts: &mut TrailingStudioEguiState,
        tok: &Tokens,
        layout: ResponsiveShellLayout,
        raw: egui::RawInput,
    ) -> Result<(FrameInspectMeta, PendingUiIntents), String> {
        let (mut meta, mut intents) = (FrameInspectMeta::default(), PendingUiIntents::new());
        run_egui_pass_with_ctx(ctx, vec2(1200.0, 800.0), raw, false, |c, ui| {
            meta.begin_pass(c);
            let ctx_in = TrailingStudioContext {
                tokens: tok,
                layout,
                enabled: true,
                focused: true,
                selected_panel_index: None,
                selected_graph_annotation: None,
            };
            render_trailing_studio(ui, app, ts, ctx_in, &mut meta, &mut intents);
        })?;
        Ok((meta, intents))
    }

    fn run_with(&mut self, app: &UiApp, tok: &Tokens, raw: egui::RawInput) -> Result<(FrameInspectMeta, PendingUiIntents), String> {
        Self::run_inner(&self.ctx, app, &mut self.ts, tok, self.layout, raw)
    }

    fn run(&mut self, app: &UiApp, raw: egui::RawInput) -> Result<(FrameInspectMeta, PendingUiIntents), String> {
        Self::run_inner(&self.ctx, app, &mut self.ts, &self.tok, self.layout, raw)
    }

    fn click(&mut self, app: &UiApp, meta: &FrameInspectMeta, wid: &str) -> Result<PendingUiIntents, String> {
        let entry = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing widget `{wid}`"))?;
        Ok(self.run(app, click_input(entry.clipped_rect.center()))?.1)
    }
}

fn click_trailing_studio_panel(app: &UiApp, graph_tab: GraphStudioTab, selected_ann: Option<usize>, wid: &str) -> Result<Vec<UiIntent>, String> {
    let mut studio = TrailingStudioEguiState { graph_tab, ..Default::default() };
    let mut drv = run_panel_driver((app.clone(), Vec::<UiIntent>::new()), 1280.0, 1200.0, move |ui, meta, (ap, out)| {
        let mut intents = PendingUiIntents::new();
        let t = Tokens::get(ui.ctx());
        let ctx = TrailingStudioContext {
            tokens: &t,
            layout: studio_layout(1280.0, 1200.0, false),
            enabled: true,
            focused: false,
            selected_panel_index: None,
            selected_graph_annotation: selected_ann,
        };
        let _ = render_trailing_studio(ui, ap, &mut studio, ctx, meta, &mut intents);
        out.extend(intents.intents().iter().cloned());
    });
    if wid == "inspector.layout.insert_image" && !has_widget(&drv, wid) {
        drv.click_widget_id("inspector.layout.section.insert")?;
    }
    drv.click_widget_id(wid)?;
    Ok(drv.state().1.clone())
}

fn checklist_item(assumption: &str, status: ChecklistStatus, metric: &str, explanation: &str) -> ChecklistItem {
    ChecklistItem {
        assumption: assumption.to_owned(),
        status,
        diagnostic_metric: Some(metric.to_owned()),
        explanation: explanation.to_owned(),
        remediation: None,
    }
}

fn live_graph_panel(id: &str, graph_id: &str, x: f64, y: f64, w: f64, h: f64) -> LayoutItem {
    LayoutItem::LiveGraph {
        id: id.to_owned(),
        graph_sheet_id: SheetId::new(graph_id),
        bounds_pt: RectPt::new(x, y, w, h),
        scale_percent: 100.0,
        badge_override: None,
    }
}

fn panel_bounds(app: &UiApp, layout_id: &str, idx: usize) -> Result<RectPt, String> {
    match app.document().layout_sheet(&SheetId::new(layout_id)).ok_or(layout_id)?.spec.items.get(idx) {
        Some(LayoutItem::LiveGraph { bounds_pt, .. }) => Ok(*bounds_pt),
        other => Err(format!("expected LiveGraph at {layout_id}[{idx}], got {other:?}")),
    }
}

fn layout_panel_bounds_by_graph(app: &UiApp, layout_id: &str, graph_id: &str) -> Result<(usize, RectPt), String> {
    let ls = app.document().layout_sheet(&SheetId::from(layout_id)).ok_or("missing layout sheet")?;
    for (idx, item) in ls.spec.items.iter().enumerate() {
        if let LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, .. } = item
            && graph_sheet_id.as_str() == graph_id
        {
            return Ok((idx, *bounds_pt));
        }
    }
    Err(format!("missing LiveGraph panel for `{graph_id}` on `{layout_id}`"))
}

pub(super) fn scroll_inspector_for_studio_test(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) -> TestRes {
    let is_clickable = |d: &EguiHumanPathDriver<'_, ShellTestState>| {
        d.frame_meta()
            .find_by_widget_id(wid)
            .is_some_and(|e| e.clipped_rect.is_positive() && e.clipped_rect.width() >= 10.0 && e.clipped_rect.height() >= 10.0)
    };
    if is_clickable(driver) {
        return Ok(());
    }
    let anchor = ["inspector.graph.tab.data", "inspector.graph.tab.axes", "inspector.graph.tab.legends", "inspector.graph.tab.canvas"]
        .into_iter()
        .find_map(|id| driver.frame_meta().find_by_widget_id(id).map(|e| e.clipped_rect))
        .ok_or_else(|| format!("Graph Inspector closed while scrolling to `{wid}`"))?;
    let scroll_pos = pos2(anchor.center().x, anchor.max.y + 120.0);
    for (iters, dy) in [(14, -240.0_f32), (20, 240.0)] {
        for _ in 0..iters {
            driver.wheel_at(scroll_pos, vec2(0.0, dy))?;
            if is_clickable(driver) {
                return Ok(());
            }
        }
    }
    Err(format!("widget `{wid}` not visible in Graph Inspector after scrolling"))
}

pub(super) fn click_studio_inspector(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) -> TestRes {
    scroll_inspector_for_studio_test(driver, wid)?;
    driver.click_widget_id(wid)
}

fn set_studio_textbox_commit(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, text: &str) -> TestRes {
    scroll_inspector_for_studio_test(driver, wid)?;
    driver.click_widget_id(wid)?;
    driver.press_egui_key(Key::A, Modifiers::COMMAND);
    if text.is_empty() {
        driver.press_egui_key(Key::Backspace, Modifiers::NONE);
    } else {
        driver.type_text(text)?;
    }
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    Ok(())
}

fn ensure_inspector_advanced(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, tab: &str) -> TestRes {
    let gi = &driver.state().views.trailing_studio.graph_inspector;
    let (open, wid) = match tab {
        "axes" => (gi.axes_advanced_open, "inspector.graph.axes.advanced_toggle"),
        "annotations" => (gi.annotations_advanced_open, "inspector.graph.annotations.advanced_toggle"),
        _ => (gi.data_advanced_open, "inspector.graph.data.advanced_toggle"),
    };
    if !open {
        click_studio_inspector(driver, wid)?;
    }
    Ok(())
}

fn open_graph_inspector_human(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, gid: &SheetId, tab: &str) -> TestRes {
    if driver.state().app.document().active_sheet_id.as_ref() != Some(gid) {
        exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": gid.as_str() }))?;
        sync_app_to_driver(driver);
    }
    let tab_wid = format!("inspector.graph.tab.{tab}");
    if !has_widget(driver, &tab_wid) {
        driver.click_widget_id("toolbar.format")?;
    }
    driver.click_widget_id(&tab_wid)
}

fn click_all_inspector(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wids: &[&str]) -> TestRes {
    for &wid in wids {
        if wid.starts_with("inspector.graph.") && !wid.starts_with("inspector.graph.tab.") {
            scroll_inspector_for_studio_test(driver, wid)?;
        }
        driver.click_widget_id(wid)?;
    }
    Ok(())
}

fn bar_rect_widths(scene: &ChartScene) -> Vec<f64> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(_), .. } => match path.commands.as_slice() {
                [PathCmd::MoveTo(p0), PathCmd::LineTo(p1), PathCmd::LineTo(_), PathCmd::LineTo(p3), PathCmd::Close] if (p3.y - p0.y).abs() > 2.0 => {
                    let w = (p1.x - p0.x).abs();
                    (w > 1.0 && w < scene.width_pt * 0.5).then_some(w)
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

pub(super) fn seed_r10_40_inspector_app() -> Result<UiApp, String> {
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4).map_err(|e| e.to_string())?;
    (xy.data_sets[0].title, xy.data_sets[1].title) = ("Vehicle".into(), "Drug A".into());
    for r in 0..4 {
        let x = (r + 1) as f64 * 10.0;
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r] = vec![Cell::number(12.0 + x * 0.8), Cell::number(14.0 + x * 0.85)];
        xy.data_sets[1].cells[r] = vec![Cell::number(25.0 + x * 1.9), Cell::number(29.0 + x * 2.1)];
    }
    let mut app = open_app(
        ShellFixture::new("R10.40 Graph Inspector Verification")
            .with_data_sheet(DataSheet::new("xy-40", "Kinetics XY", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?)
            .with_column(
                "col-40",
                "Bars Column",
                ColumnDesignHint::UnpairedReplicates,
                &[("Ctrl", &[10.0, 12.0, 11.0, 13.0]), ("Treated", &[22.0, 24.0, 23.0, 25.0])],
            ),
        true,
    );
    app.host_draws_menu_bar = false;
    exec_batch(
        &mut app,
        &[
            ("graph.create", json!({ "sheet_id": "g-xy-40", "data_sheet_id": "xy-40", "kind": "xy", "title": "XY Curve" })),
            ("graph.create", json!({ "sheet_id": "g-col-40", "data_sheet_id": "col-40", "kind": "column", "title": "Column Bars" })),
            ("graph.setSeries", json!({ "sheet_id": "g-col-40", "all_series": true, "gdo": bar_gdo() })),
            ("sheet.select", json!({ "sheet_id": "g-xy-40" })),
        ],
    )?;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    Ok(app)
}

// ---------------------------------------------------------------------------
// 1. Trailing 7-Context Studio & Status Footer (from r15_3_studio_footer)
// ---------------------------------------------------------------------------

fn seed_full_workspace_app() -> Result<UiApp, String> {
    let mut app = ShellFixture::new("R15.3 Studio & Footer Test")
        .with_multiple_variables(
            "mv-1",
            "PK Multiple Variables",
            &[("Dose", VariableRole::Continuous), ("Response", VariableRole::Continuous), ("LogDose", VariableRole::Continuous)],
            4,
            |mv| {
                for r in 0..4 {
                    let d = ((r + 1) * 10) as f64;
                    (mv.variables[0].cells[r], mv.variables[1].cells[r]) = (Cell::number(d), Cell::number(d * 0.25 + 1.0));
                }
                mv.variables[2].set_calculated_formula("ln([Dose])");
            },
        )
        .with_column(
            "col-1",
            "Column Assay",
            ColumnDesignHint::UnpairedReplicates,
            &[
                ("Control", &[10.0, 11.0, 12.0, 13.0, 14.0]),
                ("Treated Low", &[15.0, 16.0, 17.0, 18.0, 19.0]),
                ("Treated High", &[22.0, 23.0, 24.0, 25.0, 26.0]),
            ],
        )
        .with_info(
            "info-1",
            "Assay Metadata",
            &[("VehicleMass", ConstantValue::Number(12.5), Some("mg")), ("DrugName", ConstantValue::Text("Compound-X".into()), None)],
            "",
        )
        .with_doc_mut(|doc| {
            if let Some(ds) = doc.data_sheet_mut(&SheetId::new("col-1")) {
                ds.linked_regions.push(LinkedDataRegion {
                    id: "lnk-1".into(),
                    spec: ImportLinkSpec {
                        source: LinkSource::InternalSheet {
                            sheet_id: SheetId::new("mv-1"),
                            kind: InternalLinkKind::DataSheet,
                            tab_id: None,
                            range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(3, 0, 0)),
                        },
                        filter: ImportFilterSpec::default(),
                        placement: ImportPlacementSpec::default(),
                    },
                    target_range: SheetCellRange::new(CellCoord::new(0, 2, 0), CellCoord::new(3, 2, 0)),
                    owned_cells: None,
                    provenance_summary: "Linked from PK Multiple Variables".into(),
                });
            }
            if let Some(info) = doc.info_sheet_mut(&SheetId::new("info-1")) {
                info.linked_data_sheets.push(SheetId::new("col-1"));
            }
        })
        .into_app();
    exec(&mut app, "analysis.run", json!({ "sheet_id": "res-anova", "source_sheet_id": "col-1", "kind": "one_way_anova", "multiplicity": "tukey" }))?;
    edit_doc(&mut app, |doc| {
        if let Some(rs) = doc.result_sheet_mut(&SheetId::new("res-anova")) {
            rs.checklist = vec![
                checklist_item(
                    "Normality of residuals",
                    ChecklistStatus::Pass,
                    "Shapiro-Wilk W = 0.96, p = 0.62",
                    "Residuals are consistent with Gaussian noise.",
                ),
                checklist_item(
                    "Homogeneity of variances",
                    ChecklistStatus::Warn,
                    "Brown-Forsythe F = 3.12, p = 0.048",
                    "Mild variance inequality across treatment arms.",
                ),
                checklist_item(
                    "Extreme leverage outlier",
                    ChecklistStatus::Violated,
                    "ROUT Q = 1% flagged row 4",
                    "High residual leverage observed.",
                ),
            ];
            rs.scalars.push(ResultScalarEntry { key: "R2".into(), value: 0.912, units: None, data_set_index: None });
        }
        let mut nlr_fit = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nlr_fit.parameter_rules = vec![ParameterRule {
            name: "Bottom".into(),
            scope: ParameterScope::HookedConstant(HookSource::InfoConstant {
                info_sheet_id: Some(SheetId::new("info-1")),
                constant_name: "VehicleMass".into(),
            }),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }];
        doc.add_result_sheet(make_result_sheet("res-nlr", "col-1", None, AnalysisKind::NonlinearRegression(Box::new(nlr_fit)))?)
            .map_err(|e| e.to_string())
    })?;
    exec_batch(
        &mut app,
        &[
            ("graph.create", json!({ "data_sheet_id": "col-1", "sheet_id": "graph-1", "kind": "column", "title": "Response Graph" })),
            ("graph.setSpec", json!({ "sheet_id": "graph-1", "spec": { "title": "Response ({{info:VehicleMass}})" } })),
            ("layout.create", json!({ "sheet_id": "layout-1", "title": "Main Figure", "preset": "double_column" })),
            ("layout.addPanel", json!({ "sheet_id": "layout-1", "kind": "graph", "graph_sheet_id": "graph-1", "row": 0, "col": 0 })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "layout-1", "kind": "text", "markdown": "Compound: {{info:DrugName}}", "bounds_pt": [20.0, 20.0, 120.0, 24.0] }),
            ),
            ("sheet.select", json!({ "sheet_id": "mv-1" })),
        ],
    )?;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    Ok(app)
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn studio_resolves_all_seven_context_surfaces_and_commits_each_domain() -> TestRes {
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(seed_full_workspace_app()?), ViewportMetrics::new(1440.0, 800.0, 1.0), Tokens::default());

    // 1. MultipleVariablesFormula
    assert_eq!(resolve_studio_surface(&driver.state().app), StudioContextSurface::MultipleVariablesFormula);
    if let TableArchetype::MultipleVariables(mv) = &ds(&driver, "mv-1")?.archetype {
        assert_eq!(resolve_formula_operand_highlights(&mv.variables, "ln([Dose]) + [Response]").len(), 2);
    }
    driver.click_widget_id("inspector.mv.col.2")?;
    assert_eq!((ts(&driver).mv.operand_highlights.len(), ts(&driver).mv.operand_highlights[0].variable_title.as_str()), (1, "Dose"));
    driver.state_mut().views.trailing_studio.mv.formula_draft = String::from("=[Dose] * 2 + [Response]");
    driver.run_settled();
    let hls = &ts(&driver).mv.operand_highlights;
    assert!(hls.len() == 2 && hls[0].color_hex != hls[1].color_hex);
    driver.click_widget_id("inspector.mv.apply_formula")?;
    if let TableArchetype::MultipleVariables(mv) = &ds(&driver, "mv-1")?.archetype {
        assert_eq!(mv.variables[2].source, VariableSource::Calculated { formula: String::from("[Dose] * 2 + [Response]") });
    }

    // 2. TableSelection
    select_sheet(&mut driver, "col-1")?;
    let col1_sheet = driver.state().app.document().data_sheet(&SheetId::new("col-1")).cloned().ok_or("col-1")?;
    driver.state_mut().app.grid.select_single_for_sheet(&col1_sheet.id, GridCellCoord::new(0, 0, 0));
    driver.state_mut().app.grid.extend_shift_range(&col1_sheet, GridCellCoord::new(1, 0, 0));
    driver.run_settled();
    assert_eq!(resolve_studio_surface(&driver.state().app), StudioContextSurface::TableSelection);
    // #36: Display Decimals uses Auto toggle + `- N +` stepper (Auto -> inc -> 2 -> inc -> 3).
    driver.click_widget_id("inspector.table.decimals.inc")?;
    driver.click_widget_id("inspector.table.decimals.inc")?;
    assert_eq!(ts(&driver).table_decimals, Some(3));
    driver.click_widget_id("inspector.table.exclude_subset")?;
    let ds_col = ds(&driver, "col-1")?;
    assert!(ds_col.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| c.excluded) && ds_col.cell(CellCoord::new(1, 0, 0)).is_some_and(|c| c.excluded));
    driver.click_widget_id("inspector.table.include_subset")?;
    assert!(!ds(&driver, "col-1")?.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| c.excluded));

    // 3. MetadataHooks
    select_sheet(&mut driver, "info-1")?;
    assert_eq!(resolve_studio_surface(&driver.state().app), StudioContextSurface::MetadataHooks);
    let info_sheet = driver.state().app.document().info_sheet(&SheetId::new("info-1")).cloned().ok_or("info-1")?;
    let refs = collect_info_downstream_references(driver.state().app.document(), &info_sheet);
    for expected in ["res-nlr", "graph-1", "layout-1"] {
        assert!(refs.iter().any(|r| r.target_sheet_id.as_str() == expected), "missing downstream ref `{expected}`");
    }
    let vm_idx = info_sheet.constants.iter().position(|c| c.name == "VehicleMass").ok_or("VehicleMass missing")?;
    driver.click_widget_id(&format!("inspector.info.const.{vm_idx}"))?;
    driver.state_mut().views.trailing_studio.info.value_draft = String::from("25.0");
    driver.click_widget_id("inspector.info.save_const")?;
    assert_eq!(info_const(&driver.state().app, "info-1", "VehicleMass").and_then(ConstantValue::as_finite_f64), Some(25.0));
    driver.click_widget_id("inspector.info.ref.0")?;
    assert_ne!(active_sheet_str(&driver.state().app), Some("info-1"));

    // 4. ResultsInterpret
    select_sheet(&mut driver, "res-anova")?;
    assert_eq!(resolve_studio_surface(&driver.state().app), StudioContextSurface::ResultsInterpret);
    driver.click_widget_id("inspector.results.filter_flagged")?;
    assert!(ts(&driver).results.severity_flagged_only);
    driver.click_widget_id("inspector.results.tab.methods")?;
    assert!(ts(&driver).results_tab == ResultsStudioTab::Methods && !has_widget(&driver, "inspector.results.tab.guidance"));
    click_seq(&mut driver, &["inspector.methods.fmt.plain", "inspector.copy_methods"])?;
    assert!(
        ts(&driver).results.last_copied_methods
            && !ts(&driver).results.last_copied_methods_text.trim().is_empty()
            && driver.state().app.canvas_dialogs.result_view.last_methods_report.is_some()
    );
    // R27.2: Interpret omits duplicate Parameters button when the toolbar targets the same active ResultSheet.
    assert!(!has_widget(&driver, "inspector.results.edit_params"));

    // 5. GraphInspector
    select_sheet(&mut driver, "graph-1")?;
    assert_eq!(resolve_studio_surface(&driver.state().app), StudioContextSurface::GraphInspector);
    for (wid, expected) in [
        ("inspector.graph.tab.data", GraphStudioTab::Data),
        ("inspector.graph.tab.axes", GraphStudioTab::Axes),
        ("inspector.graph.tab.legends", GraphStudioTab::Legends),
        ("inspector.graph.tab.annotations", GraphStudioTab::Annotations),
        ("inspector.graph.tab.canvas", GraphStudioTab::Canvas),
    ] {
        driver.click_widget_id(wid)?;
        assert_eq!(ts(&driver).graph_tab, expected);
    }
    click_seq(&mut driver, &["inspector.graph.tab.data", "inspector.graph.palette", "inspector.graph.palette.PaulTolBright"])?;
    assert_eq!(gs(&driver, "graph-1")?.spec.palette, PaletteId::PaulTolBright);
    click_seq(&mut driver, &["inspector.graph.tab.axes", "inspector.graph.scale.Log10"])?;
    assert!(gs(&driver, "graph-1")?.spec.y_axis.segments[0].scale == AxisScale::Log10 && !has_widget(&driver, "inspector.graph.more_axes"));
    driver.click_widget_id("inspector.graph.axes.advanced_toggle")?;
    assert!(has_widget(&driver, "inspector.graph.axes.segment.add"));
    driver.click_widget_id("inspector.graph.axes.advanced_toggle")?;

    // 6. DataPointDrillBack
    driver.state_mut().app.brush_from_grid_cell(&SheetId::new("col-1"), GridCellCoord::new(1, 0, 0));
    driver.run_settled();
    assert_eq!(resolve_studio_surface(&driver.state().app), StudioContextSurface::DataPointDrillBack);
    driver.click_widget_id("inspector.drill_back.toggle_exclude")?;
    assert!(ds(&driver, "col-1")?.cell(CellCoord::new(1, 0, 0)).ok_or("cell")?.excluded);
    driver.click_widget_id("inspector.drill_back.back")?;
    assert!(driver.state().app.brushed_cell.is_none() && resolve_studio_surface(&driver.state().app) == StudioContextSurface::GraphInspector);
    driver.state_mut().app.brush_from_grid_cell(&SheetId::new("col-1"), GridCellCoord::new(2, 1, 0));
    driver.run_settled();
    driver.click_widget_id("inspector.drill_back.jump")?;
    assert_eq!((active_sheet_str(&driver.state().app), driver.state().app.grid.tool.active), (Some("col-1"), Some(GridCellCoord::new(2, 1, 0))));

    // 7. PageLayoutComposer
    driver.state_mut().app.clear_brush();
    select_sheet(&mut driver, "layout-1")?;
    assert_eq!(resolve_studio_surface(&driver.state().app), StudioContextSurface::PageLayoutComposer);
    for (wid, expected_w) in
        [("inspector.layout.preset.85mm", 85.0_f64), ("inspector.layout.preset.114mm", 114.0), ("inspector.layout.preset.174mm", 174.0)]
    {
        inspector_click(&mut driver, wid)?;
        let spec = layout_spec(&driver.state().app, "layout-1")?;
        assert!((spec.width - expected_w).abs() < 0.05 && spec.unit == PhysicalUnit::Millimeters, "{wid}: got {} {:?}", spec.width, spec.unit);
    }
    inspector_click(&mut driver, "inspector.layout.dpi.600")?;
    assert_eq!(ts(&driver).layout.dpi, 600);
    // R27.3: Duplicate Composer/Export buttons are omitted on active layout; collapsible sections exist.
    assert!(!has_widget(&driver, "inspector.layout.export_fig") && !has_widget(&driver, "inspector.layout.more_composer"));
    for section_wid in ["inspector.layout.section.page", "inspector.layout.section.arrange", "inspector.layout.section.insert"] {
        scroll_inspector_to(&mut driver, section_wid)?;
        assert!(has_widget(&driver, section_wid), "expected Layout Studio section `{section_wid}` after scrolling");
    }
    // Verify 600 DPI selection propagates into Export Figure opened from toolbar.export_figure.
    driver.click_widget_id("toolbar.export_figure")?;
    assert_eq!(driver.state().app.canvas_dialogs.export_figure.dpi, 600);
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::None;
    driver.run_settled();
    let snap_before = ts(&driver).layout.snap_enabled;
    inspector_click(&mut driver, "inspector.layout.snap")?;
    assert_ne!(ts(&driver).layout.snap_enabled, snap_before);
    inspector_click(&mut driver, "inspector.layout.grid.2x2")?;
    assert_eq!(layout_spec(&driver.state().app, "layout-1")?.grid_template, Some((2, 2)));
    let align_before = layout_spec(&driver.state().app, "layout-1")?.align_plot_origins;
    inspector_click(&mut driver, "inspector.layout.align_origins")?;
    assert_ne!(layout_spec(&driver.state().app, "layout-1")?.align_plot_origins, align_before);
    Ok(())
}

#[test]
fn shortcut_cmd_shift_i_and_responsive_auto_collapse_breakpoints() -> TestRes {
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(seed_full_workspace_app()?), ViewportMetrics::new(1440.0, 600.0, 1.0), Tokens::default());
    let widths = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<(f32, f32), String> {
        Ok((d.state().leading_rect_pt.ok_or("leading")?.width(), d.state().trailing_rect_pt.ok_or("trailing")?.width()))
    };
    let (l_1440, t_1440) = widths(&driver)?;
    assert!((200.0..270.0).contains(&l_1440) && (260.0..300.0).contains(&t_1440), "1440 widths: l={l_1440}, t={t_1440}");
    driver.press_egui_key(Key::I, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(driver.state().views.trailing_collapsed_rail && (widths(&driver)?.1 - 36.0).abs() < 1.0);
    driver.press_egui_key(Key::I, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(!driver.state().views.trailing_collapsed_rail && (widths(&driver)?.1 - 280.0).abs() < 1.0);
    driver.set_viewport(ViewportMetrics::new(900.0, 600.0, 1.0));
    let (l900, t900) = widths(&driver)?;
    assert!(l900 > 200.0 && (t900 - 36.0).abs() < 1.0);
    driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.0));
    let (l640, t640) = widths(&driver)?;
    assert!((l640 - 36.0).abs() < 1.0 && (t640 - 36.0).abs() < 1.0);
    assert_clean_parity(&driver, "640x420 collapsed")
}

#[test]
fn status_footer_history_sections_switcher_links_cursor_cvd_rulers_and_zoom_gates() -> TestRes {
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(seed_full_workspace_app()?), ViewportMetrics::new(1440.0, 600.0, 1.0), Tokens::default());
    assert!((driver.state().footer_rect_pt.ok_or("footer rect")?.height() - 26.0).abs() < 1.0);
    edit_doc(&mut driver.state_mut().app, |doc| {
        doc.active_sheet_id = None;
        Ok(())
    })?;
    driver.run_settled();
    assert!(!has_widget(&driver, "status.rulers") && !has_widget(&driver, "status.zoom.fit"));
    select_sheet(&mut driver, "col-1")?;
    assert!(
        has_widget(&driver, "status.link_indicator")
            && !has_widget(&driver, "status.rulers")
            && !has_widget(&driver, "status.zoom.fit")
            && !has_widget(&driver, "status.kind.info")
            && has_widget(&driver, "status.sheet_switcher")
    );
    for (chip, sheet, has_rulers, has_zoom) in [
        ("nav.chip.info", "nav.sheet.info-1", false, false),
        ("nav.chip.results", "nav.sheet.res-anova", false, false),
        ("nav.chip.graphs", "nav.sheet.graph-1", true, true),
    ] {
        select_nav_kind_filter(&mut driver, chip)?;
        driver.click_widget_id(sheet)?;
        assert_eq!((has_widget(&driver, "status.rulers"), has_widget(&driver, "status.zoom.in")), (has_rulers, has_zoom), "{sheet}");
    }
    // Raw cursor coordinates stay hidden until Rulers are toggled on; hover readout always shows.
    driver.dispatch_events(vec![Event::PointerMoved(pos2(520.0, 260.0))]);
    let idle_lbl = widget_label(&driver, "status.summary")?;
    assert!(!idle_lbl.contains(" pt"), "raw paper cursor coords must stay hidden while Rulers are off, got `{idle_lbl}`");
    driver.state_mut().hover_readout_override = Some(CanvasHoverReadout {
        source_sheet_id: Some(SheetId::new("col-1")),
        point_index: Some(0),
        row: Some(0),
        col: Some(0),
        label: String::from("Control (X=1, Y=10.0)"),
        value_summary: String::from("10.00"),
    });
    driver.run_settled();
    assert!(widget_label(&driver, "status.summary")?.contains("10.00"));
    driver.state_mut().hover_readout_override = None;
    driver.click_widget_id("status.rulers")?;
    assert!(driver.state().app.canvas_dialogs.rulers_visible);
    driver.dispatch_events(vec![Event::PointerMoved(pos2(520.0, 260.0))]);
    let ptr_lbl = widget_label(&driver, "status.summary")?;
    assert!(ptr_lbl.contains("X:") && ptr_lbl.contains("Y:"));
    driver.click_widget_id("status.zoom.in")?;
    assert!(driver.state().app.canvas_dialogs.canvas.zoom > 1.0);
    click_seq(&mut driver, &["status.zoom.reset", "status.zoom.menu.100"])?;
    assert!((driver.state().app.canvas_dialogs.canvas.zoom - 1.0).abs() < 1e-6);
    select_nav_kind_filter(&mut driver, "nav.chip.layouts")?;
    driver.click_widget_id("nav.sheet.layout-1")?;
    select_nav_kind_filter(&mut driver, "nav.chip.all")?;
    assert_eq!(active_sheet_str(&driver.state().app), Some("layout-1"));
    assert!(has_widget(&driver, "status.rulers") && has_widget(&driver, "status.zoom.in") && !has_widget(&driver, "status.section.gallery"));
    assert!(has_widget(&driver, "status.gallery"));
    click_seq(&mut driver, &["status.gallery"])?;
    assert!(driver.state().app.nav.gallery.open && !has_widget(&driver, "status.rulers") && has_widget(&driver, "status.zoom.in"));
    click_seq(&mut driver, &["status.gallery"])?;
    assert!(!driver.state().app.nav.gallery.open);
    driver.click_widget_id("status.history.back")?;
    assert_eq!(active_sheet_str(&driver.state().app), Some("graph-1"));
    driver.click_widget_id("status.history.forward")?;
    assert_eq!(active_sheet_str(&driver.state().app), Some("layout-1"));
    assert!(has_widget(&driver, "status.sheet_switcher"));
    click_seq(&mut driver, &["nav.collapse_rail", "status.sheet_switcher", "status.sheet_switcher.item.col-1"])?;
    assert_eq!(active_sheet_str(&driver.state().app), Some("col-1"));
    click_seq(&mut driver, &["status.link_indicator", "status.link_indicator.item.0"])?;
    // #49: status.preview_filter is hidden at rest (Normal) and shown as an active indicator when non-Normal.
    assert!(active_sheet_str(&driver.state().app) == Some("mv-1") && !has_widget(&driver, "status.preview_filter"));
    driver.state_mut().app.preview_filter = curvebook_palette::CanvasPreviewFilter::Deuteranopia;
    driver.run_settled();
    assert!(has_widget(&driver, "status.preview_filter"));
    click_seq(&mut driver, &["status.preview_filter", "status.preview_filter.item.normal"])?;
    assert_eq!(driver.state().app.preview_filter, curvebook_palette::CanvasPreviewFilter::Normal);
    assert!(!has_widget(&driver, "status.preview_filter"));
    Ok(())
}

#[test]
fn quick_stats_50k_cells_under_half_ms_and_cached_steady_frames() -> TestRes {
    let mut table =
        ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, 1, 60_000).map_err(|e| e.to_string())?;
    for r in 0..60_000 {
        table.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
    }
    let mut app = ShellFixture::new("50k Perf")
        .with_data_sheet(DataSheet::new("col-50k", "Big Sheet", TableArchetype::Column(table)).map_err(|e| e.to_string())?)
        .select_in_navigator("col-50k")
        .into_app();
    app.grid.select_single_for_sheet(&SheetId::new("col-50k"), GridCellCoord::new(0, 0, 0));
    if let Some(ds50) = app.document().data_sheet(&SheetId::new("col-50k")).cloned() {
        app.grid.extend_shift_range(&ds50, GridCellCoord::new(49_999, 0, 0));
    }

    let mut cache = QuickStatsCache::default();
    let stats = compute_cached_quick_stats(&app, &mut cache).clone();

    assert_eq!((stats.n, stats.truncated_at_cap, cache.recompute_count), (QUICK_STATS_CELL_CAP, false, 1));
    let (mean, median, range, sd, sem) =
        (stats.mean.ok_or("mean")?, stats.median.ok_or("median")?, stats.range.ok_or("range")?, stats.sd.ok_or("sd")?, stats.sem.ok_or("sem")?);
    assert!((mean - 25_000.5).abs() < 1e-6 && (median - 25_000.5).abs() < 1e-6 && (range - 49_999.0).abs() < 1e-6);
    assert!(sd > 14_433.0 && sd < 14_435.0 && (sem - sd / (50_000.0_f64).sqrt()).abs() < 1e-6);

    for shift in 1..=5_usize {
        app.grid.tool.select_single(GridCellCoord::new(shift, 0, 0));
        app.grid.tool.extend_selection(GridCellCoord::new(shift + 49_999, 0, 0));
        let next = compute_cached_quick_stats(&app, &mut cache);
        assert_eq!(next.n, QUICK_STATS_CELL_CAP);
    }

    // Functional cache-hit check: steady-state frames must not recompute (strict timing budgets live in r10_perf_suite).
    let count_before = cache.recompute_count;
    for _ in 0..1_000 {
        assert_eq!(compute_cached_quick_stats(&app, &mut cache).n, QUICK_STATS_CELL_CAP);
    }
    assert_eq!(cache.recompute_count, count_before);

    app.grid.tool.select_single(GridCellCoord::new(0, 0, 0));
    app.grid.tool.extend_selection(GridCellCoord::new(59_999, 0, 0));
    let capped = compute_cached_quick_stats(&app, &mut cache).clone();
    assert_eq!((capped.n, capped.truncated_at_cap, cache.recompute_count), (QUICK_STATS_CELL_CAP, true, count_before + 1));
    Ok(())
}

#[test]
fn responsive_640x420_1440x600_scrollbar_non_overlap_themes_and_all_beta_locales() -> TestRes {
    let base_app = seed_full_workspace_app()?;
    let long_title = "UltraLongAssayCalibrationConstantThatTriggersStudioEllipsisCorrectlyAcrossLocales";
    for (idx, locale) in BETA_LOCALE_CODES.iter().enumerate() {
        let mode = [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast][idx % 3];
        let mut app = base_app.clone();
        assert_eq!(app.set_locale(locale), *locale);
        app.set_theme_mode(mode);
        edit_doc(&mut app, |doc| {
            if let Some(ds) = doc.data_sheet_mut(&SheetId::new("col-1")) {
                ds.title = long_title.to_owned();
            }
            Ok(())
        })?;
        exec(&mut app, "sheet.select", json!({ "sheet_id": "col-1" }))?;
        app.sync_views();
        let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(mode), locale);
        let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1440.0, 600.0, 1.0), tokens);
        assert_clean_parity(&driver, &format!("{locale}/{mode:?} 1440x600"))?;
        if let Some(sw) = driver.frame_meta().find_by_widget_id("status.sheet_switcher").cloned()
            && sw.ellipsized
        {
            let expected_full = sw.full_label.clone().unwrap_or_default();
            driver.verify_ellipsis_tooltip_and_accesskit("status.sheet_switcher", &expected_full)?;
            let ak = driver.accesskit_tree().ok_or("missing accesskit")?;
            let ak_node = ak.nodes.iter().find(|(id, _)| *id == sw.accesskit_id).map(|(_, n)| n).ok_or("missing sw ak")?;
            assert_eq!(accesskit_accessible_name(ak_node), Some(expected_full.as_str()));
            assert!(collect_tooltip_texts_from_accesskit(&ak.nodes).iter().any(|t| t.contains(&expected_full)));
        }
        driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.0));
        assert_clean_parity(&driver, &format!("{locale}/{mode:?} 640x420"))?;
    }
    for (w, h) in [(1440.0_f32, 600.0), (640.0, 420.0)] {
        let mut ak_app = base_app.clone();
        exec(&mut ak_app, "sheet.select", json!({ "sheet_id": "mv-1" }))?;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(build_driver_font_definitions());
        let (mut views, mut meta, mut intents) = (EguiShellViewState::default(), FrameInspectMeta::default(), PendingUiIntents::new());
        let mut out =
            ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(w, h))), ..Default::default() }, |ui| {
                meta.begin_pass(ui.ctx());
                let _ = render_egui_shell_frame(ui, &ak_app, &mut views, &mut meta, &mut intents);
            });
        out.textures_delta.clear();
        check_accesskit_scrollbar_non_overlap(out.platform_output.accesskit_update.as_ref().ok_or("expected AccessKit TreeUpdate")?)?;
    }
    Ok(())
}

#[test]
fn studio_assumptions_wrap_and_offscreen_scroll_buttons_culled_at_1440x600() -> TestRes {
    let mut app = seed_full_workspace_app()?;
    edit_doc(&mut app, |doc| {
        if let Some(rs) = doc.result_sheet_mut(&SheetId::new("res-anova")) {
            rs.checklist.insert(
                0,
                checklist_item(
                    "Repeated-measures condition normality (Shapiro-Wilk)",
                    ChecklistStatus::Warn,
                    "VeryLongDiagnosticMetricHeader W = 0.8421, p = 0.0142 across treatment conditions",
                    "Long assumption diagnostic explanation verifying word wrap inside 280pt Studio card without horizontal overflow.",
                ),
            );
        }
        Ok(())
    })?;
    for sheet_id in ["res-anova", "graph-1", "layout-1"] {
        exec(&mut app, "sheet.select", json!({ "sheet_id": sheet_id }))?;
        app.sync_views();
        let tokens = Tokens::from_theme_spec(&UiThemeSpec::for_mode(UiThemeMode::Light), "en");
        let driver = make_shell_driver_with_state(ShellTestState::new(app.clone()), ViewportMetrics::new(1440.0, 600.0, 1.0), tokens);
        assert_clean_parity(&driver, &format!("{sheet_id} studio 1440x600"))?;
    }
    Ok(())
}

#[test]
fn aud_09_08_18_19_20_41_43_46_info_layout_grid_and_trailing_studio() -> TestRes {
    // 1. AUD-09-08 & AUD-09-43: InfoView comma decimal, disabled Escape guard, and sheet-switch notes flush.
    let mut iapp = ShellFixture::new("Info View").with_info("info-1", "Info 1", &[], "").with_info("info-2", "Info 2", &[], "").into_app();
    iapp.set_locale("de");
    exec(&mut iapp, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Dose", "value": 12.5 }))?;
    let itok = Tokens::from_theme_spec(&iapp.theme, &iapp.locale);
    let info_pass =
        |sid: &str, st: &mut InfoViewEguiState, raw: egui::RawInput, enabled: bool| -> Result<(FrameInspectMeta, PendingUiIntents), String> {
            let (mut m, mut i) = (FrameInspectMeta::default(), PendingUiIntents::new());
            run_egui_pass_with_ctx(&egui::Context::default(), vec2(900.0, 500.0), raw, true, |_, ui| {
                render_info_view_for_sheet(ui, &iapp, Some(&SheetId::new(sid)), st, &itok, enabled, &mut m, &mut i);
            })?;
            Ok((m, i))
        };
    let (m_ro, _) = info_pass("info-1", &mut InfoViewEguiState::default(), Default::default(), true)?;
    assert!(
        m_ro.entries.iter().find(|e| e.label == "Dose").and_then(|e| e.value.as_ref()?.get("value")?.as_str()).is_some_and(|s| s.contains("12,5"))
    );
    let mut ist = InfoViewEguiState {
        notes_draft: Some((SheetId::new("info-1"), "Updated note".into())),
        notes_dirty: true,
        editing_sheet_id: Some(SheetId::new("info-1")),
        editing_key: Some("Dose".into()),
        ..Default::default()
    };
    let esc = egui::RawInput {
        events: vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
        ..Default::default()
    };
    let _ = info_pass("info-1", &mut ist, esc, false)?;
    assert_eq!(ist.editing_key.as_deref(), Some("Dose"));
    let (_, i_sw) = info_pass("info-2", &mut ist, Default::default(), true)?;
    assert!(has_engine_cmd(&i_sw, "info.setNote", |p| p["sheet_id"] == json!("info-1") && p["text"] == json!("Updated note")));
    assert!(ist.editing_key.is_none() && ist.editing_sheet_id.is_none());

    // 2. AUD-09-19: arrange_layout_grid_items expands rows to keep excess panels within page bounds.
    let lspec = LayoutSpec {
        items: (0..5).map(|i| live_graph_panel(&format!("p-{i}"), &format!("g-{i}"), 0.0, 0.0, 100.0, 100.0)).collect(),
        ..Default::default()
    };
    let arranged = arrange_layout_grid_items(&lspec, 2, 2, 10);
    let page = lspec.page_size_pt();
    assert_eq!(arranged.len(), 5);
    assert!(arranged.iter().all(|it| !matches!(it, LayoutItem::LiveGraph { bounds_pt: b, .. } if b.x < 0.0 || b.y < 0.0 || b.x + b.width > page.width + 1e-6 || b.y + b.height > page.height + 1e-6)));
    let layout = studio_layout(1440.0, 900.0, true);

    // 3. AUD-09-18: MV Trailing Studio `+ New` and `add_new_formula` omit `col`.
    let mut mv_app = UiApp::new();
    mv_app.egui_views.trailing_collapsed_rail = false;
    exec(
        &mut mv_app,
        "sheet.createData",
        json!({ "sheet_id": "mv-18", "kind": "multiple_variables", "cols": 2, "rows": 2, "variables": [{ "title": "A", "role": "continuous" }, { "title": "B", "role": "continuous" }], "auto_graph": false }),
    )?;
    exec(&mut mv_app, "sheet.select", json!({ "sheet_id": "mv-18" }))?;
    mv_app.sync_views();
    let mut sp_mv = StudioPass::new(&mv_app, TrailingStudioEguiState::default(), layout);
    let (m0, _) = sp_mv.run(&mv_app, Default::default())?;
    let _ = sp_mv.click(&mv_app, &m0, "inspector.mv.new_calc_col")?;
    assert_eq!(sp_mv.ts.mv.selected_col, 2);
    sp_mv.ts.mv.formula_draft = "[A] + [B]".into();
    let (m2, _) = sp_mv.run(&mv_app, Default::default())?;
    let i3 = sp_mv.click(&mv_app, &m2, "inspector.mv.apply_formula")?;
    assert!(has_engine_cmd(&i3, "table.setCalculatedVariable", |p| p["formula"] == json!("[A] + [B]") && p.get("col").is_none()));
    (sp_mv.ts.mv.selected_col, sp_mv.ts.mv.synced_col, sp_mv.ts.mv.formula_draft) = (0, Some(0), "[A] * 2".into());
    let (m4, _) = sp_mv.run(&mv_app, Default::default())?;
    let i5 = sp_mv.click(&mv_app, &m4, "inspector.mv.add_new_formula")?;
    assert!(has_engine_cmd(&i5, "table.setCalculatedVariable", |p| p["formula"] == json!("[A] * 2") && p.get("col").is_none()));

    // 4. AUD-09-20: Info downstream refs bound by info_sheet_id; blank Date emits null w/o kind; Remove Constant hides on rename.
    let info_doc = ShellFixture::new("Info Hooks")
        .with_info("info-a", "A", &[("RunDate", ConstantValue::Date("2026-05-01".into()), None), ("Factor", ConstantValue::Number(2.0), None)], "")
        .with_info("info-b", "B", &[("Factor", ConstantValue::Number(5.0), None)], "")
        .with_multiple_variables("ds-bound", "Bound", &[("A", VariableRole::Continuous), ("Scaled", VariableRole::Calculated)], 2, |mv| {
            mv.variables[1].source = VariableSource::Calculated { formula: "[A] * Info(\"Factor\")".into() };
        })
        .with_doc_mut(|d| {
            if let Some(ds) = d.data_sheet_mut(&SheetId::new("ds-bound")) {
                ds.info_sheet_id = Some(SheetId::new("info-a"));
            }
        })
        .with_active_sheet("info-a")
        .into_doc();
    let (info_a, info_b) =
        (info_doc.info_sheet(&SheetId::new("info-a")).ok_or("info-a")?, info_doc.info_sheet(&SheetId::new("info-b")).ok_or("info-b")?);
    assert_eq!((collect_info_downstream_references(&info_doc, info_a).len(), collect_info_downstream_references(&info_doc, info_b).len()), (1, 0));
    let info_app = UiApp::from_session(Session::from_document(info_doc));
    let mut sp_info = StudioPass::new(
        &info_app,
        TrailingStudioEguiState {
            info: curvebook_ui_egui::egui_shell::trailing_studio::InfoHooksStudioState {
                selected_constant: Some("RunDate".into()),
                synced_key: Some((SheetId::new("info-a"), "RunDate".into())),
                name_draft: "RunDate".into(),
                value_draft: String::new(),
                kind_draft: 2,
                ..Default::default()
            },
            ..Default::default()
        },
        layout,
    );
    let (mi0, _) = sp_info.run(&info_app, Default::default())?;
    let ii1 = sp_info.click(&info_app, &mi0, "inspector.info.save_const")?;
    assert!(has_engine_cmd(&ii1, "info.setConstant", |p| p.get("value") == Some(&Value::Null) && p.get("kind").is_none()));
    sp_info.ts.info.name_draft = "Different".into();
    let (mi2, _) = sp_info.run(&info_app, Default::default())?;
    assert!(mi0.find_by_widget_id("inspector.info.remove_const").is_some() && mi2.find_by_widget_id("inspector.info.remove_const").is_none());

    // 5. AUD-09-41 & AUD-09-46: brushed deleted sheet fallback, no positional series[0] fallback, fresh Right Y2 title, sticky Methods copy reset.
    let mut g_app = UiApp::new();
    exec(
        &mut g_app,
        "sheet.createData",
        json!({ "sheet_id": "ds-g41", "kind": "column", "cols": 2, "rows": 2, "auto_graph": true, "graph_sheet_id": "g-41" }),
    )?;
    edit_doc(&mut g_app, |gdoc| {
        if let Some(gs) = gdoc.graph_sheet_mut(&SheetId::new("g-41"))
            && gs.spec.series.len() >= 2
        {
            gs.spec.series.remove(0);
        }
        gdoc.active_sheet_id = Some(SheetId::new("g-41"));
        Ok(())
    })?;
    g_app.brushed_cell = Some(SourceCellId { sheet_id: SheetId::new("deleted"), row: 0, col: 0, subcol: 0 });
    assert_eq!(resolve_studio_surface(&g_app), StudioContextSurface::GraphInspector);
    g_app.brushed_cell = Some(SourceCellId { sheet_id: SheetId::new("ds-g41"), row: 0, col: 0, subcol: 0 });
    let (mg, _) = StudioPass::new(&g_app, TrailingStudioEguiState::default(), layout).run(&g_app, Default::default())?;
    assert!(!mg.find_by_widget_id("inspector.drill_back.format_point").ok_or("format_point")?.enabled);
    g_app.brushed_cell = None;
    let mut sp_y2 =
        StudioPass::new(&g_app, TrailingStudioEguiState { graph_tab: GraphStudioTab::Axes, graph_axis_target: 2, ..Default::default() }, layout);
    let (my0, _) = sp_y2.run(&g_app, Default::default())?;
    let iy1 = sp_y2.click(&g_app, &my0, "inspector.graph.axes.enable_y2")?;
    assert!(has_engine_cmd(&iy1, "graph.setAxes", |p| p["y2_axis"]["title"] == json!("Right Y")));
    let (mut r_app, r_ds) = seed_column_app(&[("A", &[1.0, 3.0, 5.0]), ("B", &[2.0, 4.0, 6.0])], ColumnDesignHint::UnpairedReplicates);
    exec(
        &mut r_app,
        "analysis.run",
        json!({ "source_sheet_id": r_ds.as_str(), "kind": AnalysisKind::DescriptiveStats(DescriptiveSpec::default()) }),
    )?;
    let r_id = r_app.document().result_sheets.first().ok_or("missing result")?.id.clone();
    exec(&mut r_app, "sheet.select", json!({ "sheet_id": r_id.as_str() }))?;
    r_app.sync_views();
    let mut sp_r = StudioPass::new(
        &r_app,
        TrailingStudioEguiState {
            results_tab: ResultsStudioTab::Methods,
            results: curvebook_ui_egui::egui_shell::trailing_studio::ResultsInterpretStudioState {
                methods_format: "markdown".into(),
                last_copied_methods: true,
                last_copied_methods_text: "stale".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        layout,
    );
    let _ = sp_r.run(&r_app, Default::default())?;
    assert!(!sp_r.ts.results.last_copied_methods);
    Ok(())
}

#[test]
fn r20_7_methods_tab_scope_selectable_preview_save_sync_and_copied_reset() -> TestRes {
    let mut app = UiApp::new();
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    app.set_human_path_only(true);
    exec_batch(
        &mut app,
        &[
            ("sheet.createData", json!({ "sheet_id": "ds-xy", "title": "Dose Response", "kind": "xy", "cols": 2, "rows": 6, "auto_graph": false })),
            ("table.setTitles", json!({ "sheet_id": "ds-xy", "titles": ["Vehicle", "Agonist"] })),
            ("table.setXCells", json!({ "sheet_id": "ds-xy", "values": [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0] })),
            (
                "table.setCells",
                json!({ "sheet_id": "ds-xy", "rows": [[5.0, 6.0], [12.0, 18.0], [48.0, 62.0], [86.0, 91.0], [96.0, 98.0], [99.0, 100.0]] }),
            ),
            (
                "fit.run",
                json!({ "source_sheet_id": "ds-xy", "sheet_id": "res-4pl", "kind": "log_agonist_vs_response_4pl", "create_summary_graph": false }),
            ),
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-col", "title": "Column Study", "kind": "column", "cols": 3, "rows": 4, "auto_graph": false }),
            ),
            (
                "table.setCells",
                json!({ "sheet_id": "ds-col", "rows": [[10.0, 14.0, 21.0], [11.0, 15.0, 22.0], [9.5, 14.5, 20.5], [10.5, 15.5, 21.5]] }),
            ),
            ("stats.run", json!({ "source_sheet_id": "ds-col", "sheet_id": "res-anova", "kind": "one_way_anova" })),
            ("sheet.select", json!({ "sheet_id": "res-4pl" })),
        ],
    )?;
    app.sync_views();
    fn preview_text(m: &FrameInspectMeta) -> Result<&str, String> {
        m.find_by_widget_id("inspector.methods.preview").and_then(|e| e.value.as_ref()?.as_str()).ok_or_else(|| "missing methods preview text".into())
    }
    let mut sp = StudioPass::new(
        &app,
        TrailingStudioEguiState { results_tab: ResultsStudioTab::Methods, ..Default::default() },
        studio_layout(1200.0, 800.0, false),
    );
    let (meta, _) = sp.run(&app, Default::default())?;
    assert_eq!((sp.ts.results.methods_scope.as_str(), sp.ts.results.methods_format.as_str()), ("methods", "markdown"));
    for (wid, expected) in [
        ("inspector.methods.scope.methods", "Methods"),
        ("inspector.methods.scope.full", "Full Report"),
        ("inspector.copy_methods", "Copy"),
        ("inspector.save_methods", "Save"),
        ("inspector.cite_curvebook", "Cite"),
    ] {
        let entry = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing widget `{wid}`"))?;
        assert_eq!(entry.label, expected, "unexpected label on `{wid}`");
        assert!(!entry.ellipsized && !entry.label.ends_with('…') && !entry.label.ends_with("..."), "R20.15 violation on `{wid}`: {}", entry.label);
    }
    let preview = meta.find_by_widget_id("inspector.methods.preview").ok_or("missing methods preview")?;
    assert!(preview.role == "textbox" && preview.enabled && preview.clipped_rect.height() > 220.0);
    let text0 = preview_text(&meta)?;
    assert!(text0.contains(env!("CARGO_PKG_VERSION")) && text0.contains("Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope))"));
    assert!(!text0.contains("\\*") && !text0.contains("\\_") && !text0.contains("\\<") && !text0.contains("\\>"));
    assert!(
        !text0.contains("res-4pl") && !text0.contains("ds-xy") && !text0.contains("Study Context and Data Provenance") && !text0.contains("| --- |")
    );
    let mut edit_raw = click_input(pos2(preview.clipped_rect.center().x, preview.clipped_rect.top() + 24.0));
    edit_raw.events.push(Event::Text(String::from("MUTATED_TOKEN")));
    assert!(!preview_text(&sp.run(&app, edit_raw)?.0)?.contains("MUTATED_TOKEN"));
    let mut copy_intents = sp.click(&app, &meta, "inspector.copy_methods")?;
    assert!(
        sp.ts.results.last_copied_methods
            && has_ui_cmd(&copy_intents, "ui.result.copyMethodsReport", |p| p["result_sheet_id"] == "res-4pl"
                && p["format"] == "markdown"
                && p["scope"] == "methods")
    );
    let _ = copy_intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    let mut full_intents = sp.click(&app, &meta, "inspector.methods.scope.full")?;
    assert!(sp.ts.results.methods_scope == "full" && !sp.ts.results.last_copied_methods);
    let _ = full_intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.result_view.report_scope, "full");
    let (meta_full, _) = sp.run(&app, Default::default())?;
    let full_text = preview_text(&meta_full)?;
    assert!(full_text.contains("Study Context and Data Provenance") && full_text.contains("Stored Results Summary") && full_text.contains("| --- |"));
    let mut tex_intents = sp.click(&app, &meta_full, "inspector.methods.fmt.latex")?;
    assert_eq!(sp.ts.results.methods_format, "latex");
    let _ = tex_intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.result_view.report_format, "latex");
    let (meta_tex, _) = sp.run(&app, Default::default())?;
    let save_intents = sp.click(&app, &meta_tex, "inspector.save_methods")?;
    assert!(has_engine_cmd(&save_intents, "result.generateReport", |p| p["result_sheet_id"] == "res-4pl"
        && p["format"] == "latex"
        && p["scope"] == "full"));
    assert!(is_desktop_host_routed_command("result.generateReport"));
    assert!(has_ui_cmd(&sp.click(&app, &meta_tex, "inspector.cite_curvebook")?, "app.cite", |_| true));
    for &loc in curvebook_ui_egui::i18n::BETA_ACTIVE_LOCALES {
        let loc_tok = Tokens::from_theme_spec(&app.theme, loc);
        let (loc_meta, _) = sp.run_with(&app, &loc_tok, Default::default())?;
        for wid in ["inspector.copy_methods", "inspector.save_methods", "inspector.cite_curvebook"] {
            let entry = loc_meta.find_by_widget_id(wid).ok_or_else(|| format!("{loc}: missing `{wid}`"))?;
            assert!(!entry.ellipsized, "{loc}: Methods button `{wid}` ellipsized: `{}`", entry.label);
        }
    }
    (sp.ts.results.last_copied_methods, sp.ts.results.last_copied_methods_text) = (true, "copied before external change".into());
    let _ = dispatch_ui_command(
        &mut app,
        "ui.result.copyMethodsReport",
        &json!({ "result_sheet_id": "res-4pl", "format": "plain", "scope": "methods", "skip_os_clipboard": true }),
    )?;
    let (meta_synced, _) = sp.run(&app, Default::default())?;
    assert!(
        (sp.ts.results.methods_format.as_str(), sp.ts.results.methods_scope.as_str()) == ("plain", "methods") && !sp.ts.results.last_copied_methods
    );
    (sp.ts.results.last_copied_methods, sp.ts.results.last_copied_methods_text) = (true, preview_text(&meta_synced)?.to_owned());
    exec(&mut app, "analysis.updateParams", json!({ "sheet_id": "res-4pl", "confidence_percent": 99.0 }))?;
    app.sync_views();
    let (meta_99, _) = sp.run(&app, Default::default())?;
    let text_99 = preview_text(&meta_99)?.to_owned();
    assert!(!sp.ts.results.last_copied_methods && text_99.contains("99%"));
    (sp.ts.results.last_copied_methods, sp.ts.results.last_copied_methods_text) = (true, text_99);
    exec(&mut app, "sheet.select", json!({ "sheet_id": "res-anova" }))?;
    app.sync_views();
    let _ = sp.run(&app, Default::default())?;
    assert!(!sp.ts.results.last_copied_methods);
    app.canvas_dialogs.result_view.last_methods_report = Some(String::from("STALE_OTHER_SHEET_REPORT"));
    assert!(!preview_text(&sp.run(&app, Default::default())?.0)?.contains("STALE_OTHER_SHEET_REPORT"));
    app.canvas_dialogs.result_view.last_methods_report = None;
    Ok(())
}

#[test]
fn mv_formula_studio_function_reference_unlink_and_undo_human_path() -> TestRes {
    const SIGS: &str = concat!(
        "ln:ln(x);countif:countif(cond);sumif:sumif(var, cond);meanif:meanif(var, cond);count:count(var);counta:counta(var);sum:sum(var);",
        "min:min(var);max:max(var);var:var(var);geo_mean:geo_mean(var);percentile:percentile(var, p);countaif:countaif(var, cond);",
        "minif:minif(var, cond);maxif:maxif(var, cond);sdif:sdif(var, cond);semif:semif(var, cond);log:log(x[, base]);log2:log2(x);",
        "exp10:exp10(x);pow:pow(x, y);mod:mod(x, y);fact:fact(n);perc:perc(x);pi:pi([n]);null:null;rad:rad(deg);deg:deg(rad);",
        "asinh:asinh(x);acosh:acosh(x);atanh:atanh(x);floor:floor(x);ceil:ceil(x);round:round(x[, digits]);trunc:trunc(x);",
        "clamp:clamp(x, lo, hi);sign:sign(x);gauss:gauss(mean, sd[, seed]);rnd:rnd(lo, hi[, seed]);concatenate:concatenate(a, b);",
        "gamma:gamma(x);gammaln:gammaln(x);igamma:igamma(a, x);igammac:igammac(a, x);psi:psi(x);beta:beta(a, b);ibeta:ibeta(a, b, x);",
        "besselj:besselj(n, x);bessely:bessely(n, x);besseli:besseli(n, x);besselk:besselk(n, x);",
        "hypgeometricm:hypgeometricm(a, b, z);hypgeometricu:hypgeometricu(a, b, z);hypgeometricf:hypgeometricf(a, b, c, x)"
    );
    for pair in SIGS.split(';') {
        let (name, sig) = pair.split_once(':').ok_or("sig pair")?;
        assert_eq!(studio_formula_signature(name), Some(sig), "signature mismatch for `{name}`");
    }
    let mut app = open_app(
        ShellFixture::new("Formula Studio R23.1 Human Path")
            .with_multiple_variables("mv-r23", "Formula Studio", &[("Dose", VariableRole::Continuous), ("Tag", VariableRole::Categorical)], 3, |mv| {
                mv.variables[0].cells = vec![Cell::number(3.0), Cell::number(4.0), Cell::number(5.0)].into();
                mv.variables[1].cells = vec![Cell::text("Alpha"), Cell::empty(), Cell::text("Beta")].into();
            })
            .with_active_sheet("mv-r23"),
        true,
    );
    app.host_draws_menu_bar = false;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
    let read_mv = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<MultipleVariablesTable, String> {
        match &ds(d, "mv-r23")?.archetype {
            TableArchetype::MultipleVariables(t) => Ok(t.clone()),
            _ => Err(String::from("expected MultipleVariables")),
        }
    };
    assert_clean_parity(&driver, "mv_formula_unfiltered")?;
    assert!(
        check_region_control_budgets(driver.frame_meta(), &RegionBudgets::CANONICAL).is_empty()
            && !has_widget(&driver, "inspector.mv.unlink_formula")
    );
    for (fn_name, clear_first, var_wid, expected_col, expected_formula, expected_nums) in [
        ("fact", false, "inspector.mv.insert_var.0", 2usize, "fact([Dose])", vec![Some(6.0), Some(24.0), Some(120.0)]),
        ("counta", true, "inspector.mv.insert_var.1", 3usize, "counta([Tag])", vec![Some(2.0), Some(2.0), Some(2.0)]),
    ] {
        driver.click_widget_id("inspector.mv.new_calc_col")?;
        if !clear_first {
            assert!(!has_widget(&driver, "inspector.mv.unlink_formula"));
        }
        driver.click_widget_id("inspector.mv.fn_filter")?;
        if clear_first {
            driver.press_key("a", KeyModifiers { ctrl: true, ..Default::default() })?;
        }
        driver.type_text(fn_name)?;
        let chip_wid = driver
            .frame_meta()
            .entries
            .iter()
            .find(|e| e.widget_id.starts_with("inspector.mv.fn.") && e.label == fn_name)
            .map(|e| e.widget_id.clone())
            .ok_or_else(|| format!("missing `{fn_name}` chip"))?;
        driver.click_widget_id(&chip_wid)?;
        if !clear_first {
            assert_eq!((ts(&driver).mv.selected_fn.as_str(), ts(&driver).mv.formula_draft.as_str()), ("fact", "fact("));
        }
        click_seq(&mut driver, &[var_wid, "inspector.mv.formula_input"])?;
        driver.press_key("End", KeyModifiers::default())?;
        driver.type_text(")")?;
        driver.click_widget_id("inspector.mv.apply_formula")?;
        let mv = read_mv(&driver)?;
        assert_eq!(
            (mv.variables.len(), &mv.variables[expected_col].source),
            (expected_col + 1, &VariableSource::Calculated { formula: expected_formula.into() })
        );
        assert_eq!(mv.variables[expected_col].cells.iter().map(Cell::active_number).collect::<Vec<_>>(), expected_nums);
    }
    assert_clean_parity(&driver, "mv_formula_calculated_with_unlink")?;
    let unlink = driver.frame_meta().find_by_widget_id("inspector.mv.unlink_formula").ok_or("missing unlink_formula")?;
    assert!(unlink.enabled && !unlink.ellipsized && unlink.command_id.as_deref() == Some("table.unlinkCalculatedVariable"));
    driver.click_widget_id("inspector.mv.unlink_formula")?;
    let mv_u = read_mv(&driver)?;
    assert_eq!(mv_u.variables[3].source, VariableSource::Entered);
    assert_eq!(mv_u.variables[3].cells.iter().map(Cell::active_number).collect::<Vec<_>>(), vec![Some(2.0), Some(2.0), Some(2.0)]);
    assert!(ts(&driver).mv.formula_draft.is_empty() && !has_widget(&driver, "inspector.mv.unlink_formula"));
    click_seq(&mut driver, &["menu.edit", "menu.edit.undo"])?;
    assert_eq!(read_mv(&driver)?.variables[3].source, VariableSource::Calculated { formula: String::from("counta([Tag])") });
    assert!(ts(&driver).mv.formula_draft == "counta([Tag])" && widget_enabled(&driver, "inspector.mv.unlink_formula")?);
    for (target_wid, menu_wid) in [("mv_formula.role_badge.2", "mv_formula.role_unlink.2"), ("grid.cell.0.2.0", "grid.ctx.unlink_calculated")] {
        let pos = widget_center(&driver, target_wid)?;
        driver.click_at_button(pos, PointerButton::Secondary, KeyModifiers::default())?;
        let item = driver.frame_meta().find_by_widget_id(menu_wid).ok_or_else(|| format!("missing {menu_wid}"))?;
        assert!(item.enabled && !item.label.ends_with('…') && !item.label.ends_with("..."));
        driver.click_widget_id(menu_wid)?;
        assert_eq!(read_mv(&driver)?.variables[2].source, VariableSource::Entered);
        click_seq(&mut driver, &["menu.edit", "menu.edit.undo"])?;
        assert_eq!(read_mv(&driver)?.variables[2].source, VariableSource::Calculated { formula: String::from("fact([Dose])") });
    }
    exec(&mut driver.state_mut().app, "sheet.freeze", json!({ "sheet_id": "mv-r23" }))?;
    sync_app_to_driver(&mut driver);
    let frozen = driver.frame_meta().find_by_widget_id("inspector.mv.unlink_formula").ok_or("missing frozen unlink")?;
    assert!(!frozen.enabled && frozen.disabled_reason.as_deref().is_some_and(|r| r.to_ascii_lowercase().contains("frozen")));
    exec(&mut driver.state_mut().app, "sheet.unfreeze", json!({ "sheet_id": "mv-r23" }))?;
    driver.state_mut().app.sync_views();
    for loc in BETA_LOCALE_CODES {
        assert_eq!(driver.state_mut().app.set_locale(loc), loc);
        driver.state_mut().app.sync_views();
        let tok = Tokens::from_theme_spec(&driver.state().app.theme, loc);
        driver.set_tokens(tok);
        driver.run_settled();
        let entry = driver.frame_meta().find_by_widget_id("inspector.mv.unlink_formula").ok_or_else(|| format!("{loc}: missing unlink"))?;
        assert!(!entry.ellipsized && !entry.label.ends_with('…') && !entry.label.ends_with("..."), "{loc}: `{}`", entry.label);
    }
    Ok(())
}

#[test]
fn r10_40_graph_inspector_common_advanced_bar_width_undo_live_canvas_and_export() -> TestRes {
    let mut driver = make_sync_commit_driver(seed_r10_40_inspector_app()?, 1440.0, 900.0);
    let target_spec = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };
    let (canvas_before, _, _) =
        driver.state_mut().app.render_egui_shell_screenshot_png(target_spec, ScreenshotRegionTarget::Canvas).map_err(|e| e.to_string())?;
    let svg_before = exec(&mut driver.state_mut().app, "graph.exportSvg", json!({ "sheet_id": "g-xy-40" }))?.payload["svg"]
        .as_str()
        .ok_or("svg_before")?
        .to_owned();
    // 1. Common Data tab edits
    click_all_inspector(
        &mut driver,
        &[
            "inspector.graph.series_color",
            "inspector.graph.color.2",
            "inspector.graph.shape.Diamond",
            "inspector.graph.symbol_fill",
            "inspector.graph.fill.open",
            "inspector.graph.line_dash",
            "inspector.graph.line_dash.dashed",
            "inspector.graph.eb_metric",
            "inspector.graph.eb.sem",
            "inspector.graph.eb_dir.upper",
        ],
    )?;
    {
        let s0 = &gs(&driver, "g-xy-40")?.spec.series[0];
        match &s0.gdo {
            GraphicalDataObject::ScatterAndLine { marker: Some(m), line: Some(l), .. } => {
                assert_eq!((m.shape, m.fill_mode, l.dash_style), (MarkerShape::Diamond, MarkerFillMode::Open, LineDashStyle::Dashed))
            }
            other => return Err(format!("expected ScatterAndLine, got {other:?}")),
        }
        let eb = s0.y_error_bars.ok_or("expected SEM error bars")?;
        assert_eq!((eb.metric, eb.direction), (ErrorBarMetric::Sem, ErrorBarDirection::UpperOnly));
    }
    let (canvas_after, _, _) =
        driver.state_mut().app.render_egui_shell_screenshot_png(target_spec, ScreenshotRegionTarget::Canvas).map_err(|e| e.to_string())?;
    let svg_after = exec(&mut driver.state_mut().app, "graph.exportSvg", json!({ "sheet_id": "g-xy-40" }))?.payload["svg"]
        .as_str()
        .ok_or("svg_after")?
        .to_owned();
    assert!(canvas_before != canvas_after && svg_before != svg_after);
    undo_settled(&mut driver)?;
    assert_eq!(gs(&driver, "g-xy-40")?.spec.series[0].y_error_bars.ok_or("eb")?.direction, ErrorBarDirection::Both);
    // 2. Common + Advanced Axes tab edits
    click_all_inspector(&mut driver, &["inspector.graph.tab.axes", "inspector.graph.axes.target.Y"])?;
    set_studio_textbox_commit(&mut driver, "inspector.graph.axes.title", "Absorbance (AU)")?;
    click_studio_inspector(&mut driver, "inspector.graph.scale.Log10")?;
    for (wid, val) in [("inspector.graph.axes.min", "1"), ("inspector.graph.axes.max", "200"), ("inspector.graph.axes.major_tick_interval", "1")] {
        set_studio_textbox_commit(&mut driver, wid, val)?;
    }
    click_all_inspector(&mut driver, &["inspector.graph.axes.advanced_toggle", "inspector.graph.axes.segment.add"])?;
    set_studio_textbox_commit(&mut driver, "inspector.graph.axes.length_share", "2")?;
    click_studio_inspector(&mut driver, "inspector.graph.axes.minor_ticks.plus")?;
    scroll_inspector_for_studio_test(&mut driver, "inspector.graph.axes.add_tick.value")?;
    driver.click_widget_id("inspector.graph.axes.add_tick.value")?;
    driver.type_text("50")?;
    driver.click_widget_id("inspector.graph.axes.add_tick.label")?;
    driver.type_text("Cutoff")?;
    click_all_inspector(&mut driver, &["inspector.graph.axes.add_tick.save", "inspector.graph.axes.tick_angle.45"])?;
    {
        let y = &gs(&driver, "g-xy-40")?.spec.y_axis;
        assert_eq!((y.title.as_str(), y.segments.len(), y.segments[0].scale), ("Absorbance (AU)", 2, curvebook_doc::GraphAxisScale::Log10));
        assert_eq!((y.segments[0].min, y.segments[0].max, y.segments[0].major_tick_interval), (Some(1.0), Some(200.0), Some(1.0)));
        assert!((y.segments[0].length_share - 2.0).abs() < 1e-6 && (y.tick_angle_deg - 45.0).abs() < 1e-6);
        assert!(y.additional_ticks.iter().any(|t| (t.value - 50.0).abs() < 1e-6 && t.label.as_deref() == Some("Cutoff")));
    }
    undo_settled(&mut driver)?;
    assert!((gs(&driver, "g-xy-40")?.spec.y_axis.tick_angle_deg).abs() < 1e-6);
    // 3. Legend tab edits
    click_all_inspector(
        &mut driver,
        &["inspector.graph.tab.legends", "inspector.graph.legend_border", "inspector.graph.legend_pos", "inspector.graph.legend_pos.bottom_right"],
    )?;
    set_studio_textbox_commit(&mut driver, "inspector.graph.legend_label", "Compound X")?;
    let g0 = gs(&driver, "g-xy-40")?;
    assert!(g0.spec.legend.bordered && g0.spec.legend.position_pt.is_some() && g0.spec.series[0].legend_label.as_deref() == Some("Compound X"));
    // 4. R10.31 Bar width (pt) control + compiled chart width change + Auto reset + Undo
    select_sheet(&mut driver, "g-col-40")?;
    driver.click_widget_id("inspector.graph.tab.data")?;
    let base_scene = curvebook_chart::compile_graph(gs(&driver, "g-col-40")?, driver.state().app.document()).map_err(|e| e.to_string())?;
    assert!(bar_rect_widths(&base_scene).into_iter().fold(0.0_f64, f64::max) > 5.0);
    scroll_inspector_for_studio_test(&mut driver, "inspector.graph.bar_width_pt")?;
    assert!(
        !driver.frame_meta().find_by_widget_id("inspector.graph.bar_width_pt").ok_or("missing bar_width_pt")?.enabled,
        "bar_width_pt should be disabled while Auto is ON"
    );
    click_studio_inspector(&mut driver, "inspector.graph.bar_width_auto")?;
    set_scrub_field(&mut driver, "inspector.graph.bar_width_pt", 48.0, "14")?;
    assert_eq!(gs(&driver, "g-col-40")?.spec.series[0].bar_width_override_pt, Some(14.0));
    let narrow_scene = curvebook_chart::compile_graph(gs(&driver, "g-col-40")?, driver.state().app.document()).map_err(|e| e.to_string())?;
    assert!(bar_rect_widths(&narrow_scene).iter().any(|&w| (w - 14.0).abs() < 0.75));
    click_studio_inspector(&mut driver, "inspector.graph.bar_width_auto")?;
    assert_eq!(gs(&driver, "g-col-40")?.spec.series[0].bar_width_override_pt, None);
    undo_settled(&mut driver)?;
    assert_eq!(gs(&driver, "g-col-40")?.spec.series[0].bar_width_override_pt, Some(14.0));
    Ok(())
}

#[test]
fn r10_40_closed_inspector_opens_via_toolbar_format_and_canvas_double_click() -> TestRes {
    let mut app = seed_r10_40_inspector_app()?;
    exec(
        &mut app,
        "graph.setAxes",
        json!({ "sheet_id": "g-xy-40", "y2_axis": AxisSpec::linear("Right Y"), "frame_preset": FramePreset::DualYSecondaryRight }),
    )?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "g-xy-40" }))?;
    (app.nav.inspector_open, app.egui_views.trailing_collapsed_rail) = (false, true);
    app.sync_views();
    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    assert!(
        has_widget(&driver, "toolbar.format")
            && !has_widget(&driver, "toolbar.format_graph")
            && !has_widget(&driver, "toolbar.axes")
            && !has_widget(&driver, "inspector.graph.tab.data")
    );
    driver.click_widget_id("toolbar.format")?;
    assert!(
        driver.state().app.nav.inspector_open && !driver.state().views.trailing_collapsed_rail && has_widget(&driver, "inspector.graph.tab.data")
    );
    let close_inspector = |drv: &mut EguiHumanPathDriver<'_, ShellTestState>| {
        let a = &mut drv.state_mut().app;
        (a.nav.inspector_open, a.egui_views.trailing_collapsed_rail) = (false, true);
        (a.egui_views.trailing_studio.graph_tab, a.egui_views.trailing_studio.graph_series_index) = (GraphStudioTab::Canvas, 0);
        drv.state_mut().views = drv.state().app.egui_views.clone();
        drv.run_settled();
        assert!(!has_widget(drv, "inspector.graph.tab.data"));
    };
    let scene_to_screen = |drv: &EguiHumanPathDriver<'_, ShellTestState>, x_pt: f64, y_pt: f64| -> Result<Pos2, String> {
        let paper = drv.state().views.canvas_view.last_paper_rect_pt.ok_or("missing last_paper_rect_pt")?;
        let sz = drv.state().views.canvas_view.last_scene_size_pt.ok_or("missing last_scene_size_pt")?;
        Ok(pos2(
            paper.min.x + (x_pt as f32) * (paper.width() / (sz[0].max(1.0) as f32)),
            paper.min.y + (y_pt as f32) * (paper.height() / (sz[1].max(1.0) as f32)),
        ))
    };
    for (axis_name, expected_target) in [("X", 0u8), ("Y", 1u8), ("Y2", 2u8)] {
        close_inspector(&mut driver);
        let scene = curvebook_chart::compile_graph(gs(&driver, "g-xy-40")?, driver.state().app.document()).map_err(|e| e.to_string())?;
        let pr = scene.plot_rect_pt;
        let (sx, sy) = match axis_name {
            "X" => (pr.x + pr.width * 0.5, (pr.y + pr.height + 16.0).min(scene.height_pt - 4.0)),
            "Y" => ((pr.x - 16.0).max(4.0), pr.y + pr.height * 0.5),
            _ => ((pr.x + pr.width + 16.0).min(scene.width_pt - 4.0), pr.y + pr.height * 0.5),
        };
        let pos = scene_to_screen(&driver, sx, sy)?;
        driver.click_at(pos)?;
        driver.click_at(pos)?;
        assert!(driver.state().app.nav.inspector_open && !driver.state().views.trailing_collapsed_rail, "axis {axis_name}");
        assert_eq!((ts(&driver).graph_tab, ts(&driver).graph_axis_target), (GraphStudioTab::Axes, expected_target));
    }
    close_inspector(&mut driver);
    let scene = curvebook_chart::compile_graph(gs(&driver, "g-xy-40")?, driver.state().app.document()).map_err(|e| e.to_string())?;
    let s1_pt = scene.plotted_points.iter().find(|p| p.source_cell.col == 1).ok_or("missing series 1 point")?;
    let pt_pos = scene_to_screen(&driver, s1_pt.center_pt.x, s1_pt.center_pt.y)?;
    driver.click_at(pt_pos)?;
    driver.click_at(pt_pos)?;
    assert!(driver.state().app.nav.inspector_open && !driver.state().views.trailing_collapsed_rail && driver.state().app.brushed_cell.is_none());
    assert_eq!((ts(&driver).graph_tab, ts(&driver).graph_series_index), (GraphStudioTab::Data, 1));
    Ok(())
}

#[test]
fn graph_inspector_all_series_selector_preserves_colors_and_resets_across_sheets() -> TestRes {
    let mut app = seed_r10_40_inspector_app()?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "g-xy-40" }))?;
    (app.nav.inspector_open, app.egui_views.trailing_collapsed_rail) = (true, false);
    app.sync_views();
    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    let primary_color = |s: &curvebook_doc::SeriesSpec| -> Rgba8 {
        match &s.gdo {
            GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } => m.fill_color,
            GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => l.color,
            GraphicalDataObject::BarWithReplicates { fill_color, .. } => *fill_color,
            _ => Rgba8::BLACK,
        }
    };
    let series_colors = |drv: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<Vec<Rgba8>, String> {
        Ok(gs(drv, "g-xy-40")?.spec.series.iter().map(primary_color).collect())
    };
    let orig = series_colors(&driver)?;
    assert!(orig.len() == 2 && orig[0] != orig[1]);
    click_studio_inspector(&mut driver, "inspector.graph.apply_all")?;
    assert!(ts(&driver).graph_inspector.apply_all_series && widget_value(&driver, "inspector.graph.series_color")? == Some(json!("Mixed")));
    click_all_inspector(&mut driver, &["inspector.graph.line_dash", "inspector.graph.line_dash.dashed"])?;
    for (idx, s) in gs(&driver, "g-xy-40")?.spec.series.iter().enumerate() {
        match s.gdo {
            GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => assert_eq!((l.dash_style, l.color), (LineDashStyle::Dashed, orig[idx])),
            ref other => return Err(format!("unexpected gdo on series {idx}: {other:?}")),
        }
    }
    click_all_inspector(&mut driver, &["inspector.graph.data.advanced_toggle", "inspector.graph.show_symbols", "inspector.graph.show_symbols"])?;
    assert_eq!(series_colors(&driver)?, orig);
    for gdo_wid in ["inspector.graph.series_gdo.bar_replicates", "inspector.graph.series_gdo.scatter_line"] {
        click_studio_inspector(&mut driver, gdo_wid)?;
        for (idx, c) in series_colors(&driver)?.iter().enumerate() {
            assert_eq!((c.r, c.g, c.b), (orig[idx].r, orig[idx].g, orig[idx].b), "{gdo_wid} series {idx}");
        }
    }
    click_studio_inspector(&mut driver, "inspector.graph.series.1")?;
    assert!(!ts(&driver).graph_inspector.apply_all_series && ts(&driver).graph_series_index == 1);
    click_all_inspector(
        &mut driver,
        &[
            "inspector.graph.eb_metric",
            "inspector.graph.eb.off",
            "inspector.graph.series.0",
            "inspector.graph.eb_metric",
            "inspector.graph.eb.sem",
            "inspector.graph.apply_all",
        ],
    )?;
    assert_eq!(widget_value(&driver, "inspector.graph.eb_metric")?, Some(json!("Mixed")));
    click_studio_inspector(&mut driver, "inspector.graph.eb_dir.upper")?;
    {
        let g = gs(&driver, "g-xy-40")?;
        let eb0 = g.spec.series[0].y_error_bars.ok_or("series 0 eb")?;
        assert!((eb0.metric, eb0.direction) == (ErrorBarMetric::Sem, ErrorBarDirection::UpperOnly) && g.spec.series[1].y_error_bars.is_none());
    }
    select_sheet(&mut driver, "g-col-40")?;
    assert!(!ts(&driver).graph_inspector.apply_all_series);
    Ok(())
}

// ---------------------------------------------------------------------------
// 2. Phase 7 SEC-17 Trailing Studio & View Regressions (from audit_p7_sec17)
// ---------------------------------------------------------------------------

fn make_xy_two_graph_layout_app() -> Result<UiApp, String> {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-xy", "kind": "xy", "title": "Assay XY", "cols": 2, "rows": 3, "auto_graph": true, "graph_sheet_id": "g-1", "auto_info": true, "info_sheet_id": "info-1" }),
            ),
            ("table.setXCells", json!({ "sheet_id": "ds-xy", "values": [1.0, 2.0, 3.0] })),
            ("table.setCells", json!({ "sheet_id": "ds-xy", "rows": [[9.8765, 11.0], [-0.0002, 22.0], [33.0, 44.0]] })),
            ("graph.create", json!({ "sheet_id": "g-2", "data_sheet_id": "ds-xy", "title": "Graph Two" })),
            ("layout.create", json!({ "sheet_id": "lay-1", "title": "Figure One" })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-1", "bounds_pt": { "x": 20.0, "y": 20.0, "width": 160.0, "height": 120.0 } }),
            ),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-2", "bounds_pt": { "x": 200.0, "y": 20.0, "width": 160.0, "height": 120.0 } }),
            ),
        ],
    )?;
    (app.nav.welcome.open, app.nav.navigator_open, app.nav.inspector_open) = (false, true, true);
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    Ok(app)
}

fn layout_graph_ids(app: &UiApp) -> Result<Vec<String>, String> {
    Ok(layout_spec(app, "lay-1")?
        .items
        .iter()
        .map(|it| match it {
            LayoutItem::LiveGraph { graph_sheet_id, .. } => graph_sheet_id.as_str().to_owned(),
            _ => String::from("other"),
        })
        .collect())
}

#[test]
fn layout_grid_round_trip_restores_reflow_bounds_and_keeps_intervening_edits() -> TestRes {
    let mut app = make_xy_two_graph_layout_app()?;
    exec_batch(
        &mut app,
        &[
            ("layout.setSpec", json!({ "sheet_id": "lay-1", "grid_template": [1, 2] })),
            (
                "layout.addPanel",
                json!({
                    "sheet_id": "lay-1", "kind": "text", "markdown": "Original note", "bounds_pt": [40, 294, 160, 32]
                }),
            ),
            ("sheet.select", json!({ "sheet_id": "lay-1" })),
        ],
    )?;
    let original_bounds = panel_bounds(&app, "lay-1", 0)?;
    let mut driver = ShellFixture::merge_driver_at(app, 1440.0, 1000.0);
    driver.click_widget_id("inspector.layout.grid.2x2")?;
    assert_ne!(panel_bounds(&driver.state().app, "lay-1", 0)?, original_bounds);
    inline_edit_widget(&mut driver, "canvas.layout_panel.2", "Updated note", "Enter")?;

    let mut items = layout_spec(&driver.state().app, "lay-1")?.items.clone();
    let Some(LayoutItem::LiveGraph { bounds_pt, badge_override, .. }) = items.get_mut(1) else {
        return Err("missing second graph panel".into());
    };
    bounds_pt.width -= 10.0;
    *badge_override = Some("B2".into());
    let edited_panel = items.get(1).cloned().ok_or("missing edited panel")?;
    exec(&mut driver.state_mut().app, "layout.setSpec", json!({ "sheet_id": "lay-1", "spec": { "items": items } }))?;
    driver.run_settled();
    driver.click_widget_id("inspector.layout.grid.1x2")?;

    let spec = layout_spec(&driver.state().app, "lay-1")?;
    assert_eq!(spec.grid_template, Some((1, 2)));
    assert_eq!(panel_bounds(&driver.state().app, "lay-1", 0)?, original_bounds);
    assert_eq!(spec.items.get(1), Some(&edited_panel));
    assert!(matches!(spec.items.get(2), Some(LayoutItem::TextCallout { markdown, .. }) if markdown == "Updated note"));
    Ok(())
}

#[test]
fn frame_preset_switch_clears_an_unused_default_y2_and_preserves_a_bound_axis() -> TestRes {
    let app = make_xy_two_graph_layout_app()?;
    let gid = SheetId::new("g-1");
    let mut driver = ShellFixture::merge_driver_at(app, 1440.0, 1100.0);
    open_graph_inspector_human(&mut driver, &gid, "axes")?;
    let dual_y = "inspector.graph.frame.DualYSecondaryRight";
    let open_l = "inspector.graph.frame.OpenL";
    click_all_inspector(&mut driver, &[dual_y])?;
    assert_eq!(gs(&driver, "g-1")?.spec.y2_axis, Some(AxisSpec::linear("Right Y")));
    click_all_inspector(&mut driver, &[open_l])?;
    assert!(gs(&driver, "g-1")?.spec.y2_axis.is_none());

    click_all_inspector(&mut driver, &[dual_y])?;
    let mut y2 = AxisSpec::linear("Concentration");
    let segment = y2.segments.first_mut().ok_or("missing Y2 segment")?;
    segment.scale = curvebook_doc::GraphAxisScale::Log10;
    segment.min = Some(1.0);
    segment.max = Some(1000.0);
    exec_batch(
        &mut driver.state_mut().app,
        &[
            ("graph.setAxes", json!({ "sheet_id": "g-1", "y2_axis": y2 })),
            ("graph.setSeries", json!({ "sheet_id": "g-1", "series_index": 0, "bind_to_right_y2": true })),
        ],
    )?;
    driver.run_settled();
    click_all_inspector(&mut driver, &[open_l])?;
    let graph = gs(&driver, "g-1")?;
    assert_eq!(graph.spec.frame_preset, FramePreset::OpenL);
    assert_eq!(graph.spec.y2_axis.as_ref(), Some(&y2));
    assert!(graph.spec.series.first().is_some_and(|series| series.bind_to_right_y2));
    Ok(())
}

#[test]
fn fa_sec17_01_live_selection_context_reaches_trailing_studio() -> TestRes {
    let mut app = make_xy_two_graph_layout_app()?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "lay-1" }))?;
    app.sync_views();
    struct SplitState {
        app: UiApp,
        views: EguiShellViewState,
        intents: PendingUiIntents,
        last_err: Option<String>,
    }
    let views = app.egui_views.clone();
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = EguiHumanPathDriver::with_tokens_and_fonts(
        SplitState { app, views, intents: PendingUiIntents::new(), last_err: None },
        ViewportMetrics::new(1440.0, 1280.0, 1.0),
        tokens,
        build_driver_font_definitions(),
        |ui, meta, st| {
            let mut pass = PendingUiIntents::new();
            let _ = render_egui_shell_frame(ui, &st.app, &mut st.views, meta, &mut pass);
            st.intents.merge_pass(pass);
        },
    );
    driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
    driver.set_post_frame_hook(|st, settled| {
        if settled
            && !st.intents.is_empty()
            && let Err(e) = st.intents.commit_if_settled(&mut st.app, false)
        {
            st.last_err = Some(e.to_string());
        }
    });
    driver.run_settled();
    driver.state_mut().app.egui_views.canvas_view.selected_panel_index = None;
    driver.state_mut().views.canvas_view.selected_panel_index = Some(1);
    driver.run_settled();
    assert_eq!(layout_graph_ids(&driver.state().app)?, vec!["g-1", "g-2"]);
    driver.click_widget_id("inspector.layout.zorder.back")?;
    assert!(driver.state().last_err.is_none() && layout_graph_ids(&driver.state().app)? == vec!["g-2", "g-1"]);

    let mut ann_app = driver.state().app.clone();
    exec(&mut ann_app, "sheet.select", json!({ "sheet_id": "g-1" }))?;
    edit_doc(&mut ann_app, |doc| {
        doc.add_result_sheet(make_result_sheet("res-a", "ds-xy", Some("Res A"), AnalysisKind::OneWayAnova(Default::default()))?)
            .map_err(|e| e.to_string())?;
        for x in [10.0, 100.0] {
            doc.graph_sheet_mut(&SheetId::new("g-1")).ok_or("missing g-1")?.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
                result_sheet_id: SheetId::new("res-a"),
                tab_id: None,
                bounds_pt: RectPt::new(x, 10.0, 80.0, 50.0),
                selected_rows: None,
                selected_cols: None,
                style: EmbeddedTableStyle::default(),
            });
        }
        Ok(())
    })?;
    ann_app.sync_views();
    let intents = click_trailing_studio_panel(&ann_app, GraphStudioTab::Canvas, Some(1), "inspector.canvas.format_embedded_table")?;
    assert!(intents.iter().any(|it| matches!(it, UiIntent::UiCommand { command_id, params } if command_id == "ui.embeddedTable.format.open" && params["annotation_index"] == 1)));
    Ok(())
}

#[test]
fn fa_sec17_02_info_notes_dirty_flushed_on_switch_and_hook_jump() -> TestRes {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-1", "kind": "column", "title": "Data 1", "auto_info": true, "info_sheet_id": "info-1", "auto_graph": true, "graph_sheet_id": "g-hook" }),
            ),
            ("info.setConstant", json!({ "sheet_id": "info-1", "name": "Conc", "value": 10.0, "kind": "number" })),
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-2", "kind": "column", "title": "Data 2", "auto_info": true, "info_sheet_id": "info-2", "auto_graph": false }),
            ),
            ("info.setConstant", json!({ "sheet_id": "info-2", "name": "Batch", "value": "B2", "kind": "text" })),
            ("graph.setSpec", json!({ "sheet_id": "g-hook", "spec": { "title": "Assay {{info:info-1:Conc}}" } })),
            ("sheet.select", json!({ "sheet_id": "info-1" })),
        ],
    )?;
    app.sync_views();
    let conc_idx =
        app.document().info_sheet(&SheetId::new("info-1")).ok_or("info-1")?.constants.iter().position(|c| c.name == "Conc").ok_or("Conc")?;
    let run_info = |ap: UiApp, st: InfoViewEguiState, sid: &'static str| {
        run_panel_driver((ap, st), 960.0, 640.0, move |ui, meta, (a, s)| {
            let (mut intents, t) = (PendingUiIntents::new(), Tokens::get(ui.ctx()));
            let _ = render_info_view_for_sheet(ui, a, Some(&SheetId::new(sid)), s, &t, true, meta, &mut intents);
            let _ = intents.commit_if_settled(a, ui.ctx().will_discard());
        })
    };
    let mut info_state = InfoViewEguiState {
        notes_draft: Some((SheetId::new("info-1"), "Protocol draft before jump".into())),
        notes_dirty: true,
        ..Default::default()
    };
    let mut hook_drv = run_info(app.clone(), info_state.clone(), "info-1");
    hook_drv.click_widget_id(&format!("info.hook_badge.{conc_idx}"))?;
    assert_eq!(hook_drv.state().0.document().info_sheet(&SheetId::new("info-1")).ok_or("info-1")?.notes_markdown, "Protocol draft before jump");
    assert_eq!(active_sheet_str(&hook_drv.state().0), Some("g-hook"));
    (info_state.notes_draft, info_state.notes_dirty) = (Some((SheetId::new("info-1"), "Protocol draft before tab switch".into())), true);
    exec(&mut app, "sheet.select", json!({ "sheet_id": "info-2" }))?;
    let sw_drv = run_info(app, info_state, "info-2");
    assert_eq!(sw_drv.state().0.document().info_sheet(&SheetId::new("info-1")).ok_or("info-1")?.notes_markdown, "Protocol draft before tab switch");
    assert!(sw_drv.state().1.notes_draft.as_ref().map(|(id, _)| id.as_str()) == Some("info-2") && !sw_drv.state().1.notes_dirty);
    Ok(())
}

#[test]
fn fa_sec17_03_page_margins_snap_toggle_and_table_decimals() -> TestRes {
    let mut app = make_xy_two_graph_layout_app()?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "lay-1" }))?;
    app.sync_views();
    let mut driver = ShellFixture::merge_driver_at(app, 1440.0, 1100.0);
    let b_before = panel_bounds(&driver.state().app, "lay-1", 0)?;
    driver.click_widget_id("inspector.layout.margin.inc")?;
    driver.advance_time(0.6);
    assert_ne!(panel_bounds(&driver.state().app, "lay-1", 0)?, b_before);
    driver.click_widget_id("inspector.layout.grid.1x2")?;
    assert!(
        layout_spec(&driver.state().app, "lay-1")?.grid_template == Some((1, 2))
            && panel_bounds(&driver.state().app, "lay-1", 1)?.x > panel_bounds(&driver.state().app, "lay-1", 0)?.x
    );
    driver.click_widget_id("inspector.layout.snap")?;
    assert!(!ts(&driver).layout.snap_enabled);
    let mut app_snap = driver.state().app.clone();
    exec(&mut app_snap, "sheet.select", json!({ "sheet_id": "lay-1" }))?;
    let mut snap_drv =
        run_panel_driver((app_snap, CanvasViewEguiState { synchronous_raster: true, ..Default::default() }), 900.0, 680.0, |ui, meta, (ap, vw)| {
            let (t, mut intents) = (Tokens::get(ui.ctx()), PendingUiIntents::new());
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("curvebook.trailing_studio.layout.snap_enabled"), false));
            let _ = render_canvas_view_for_sheet(
                ui,
                ap,
                Some(&SheetId::new("lay-1")),
                vw,
                CanvasViewContext { tokens: &t, enabled: true, pane_focused: true, is_secondary_split: false, preserve_inline_text_session: false },
                meta,
                &mut intents,
            );
            let _ = intents.commit_if_settled(ap, ui.ctx().will_discard());
        });
    let p0 = widget_rect(&snap_drv, "canvas.layout_panel.0")?.center();
    snap_drv.drag(p0, p0 + vec2(2.0, 0.0))?;
    assert!(snap_drv.state().1.active_snap_guides.is_empty() && snap_drv.state().1.last_snap_readout.is_none());
    let mut col_app = UiApp::new();
    exec_batch(
        &mut col_app,
        &[
            ("sheet.createData", json!({ "sheet_id": "col-dec", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false })),
            ("table.setCell", json!({ "sheet_id": "col-dec", "row": 0, "col": 0, "value": 1.23456 })),
            ("table.setCell", json!({ "sheet_id": "col-dec", "row": 1, "col": 0, "value": -0.0001 })),
        ],
    )?;
    (col_app.nav.welcome.open, col_app.nav.inspector_open) = (false, true);
    col_app.egui_views.trailing_collapsed_rail = false;
    col_app.sync_views();
    let mut col_drv = ShellFixture::merge_driver_at(col_app, 1280.0, 760.0);
    col_drv.click_widget_id("inspector.table.decimals.inc")?;
    assert_eq!(widget_value(&col_drv, "grid.cell.0.0.0")?.as_ref().and_then(|v| v["text"].as_str()), Some("1.23"));
    assert_eq!(widget_value(&col_drv, "grid.cell.1.0.0")?.as_ref().and_then(|v| v["text"].as_str()), Some("0.00"));
    select_sheet(&mut driver, "ds-xy")?;
    driver.click_widget_id("inspector.table.decimals.inc")?;
    assert_eq!(widget_value(&driver, "grid.cell.0.0.0")?.as_ref().and_then(|v| v["text"].as_str()), Some("9.88"));
    assert_eq!(widget_value(&driver, "grid.cell.1.0.0")?.as_ref().and_then(|v| v["text"].as_str()), Some("0.00"));
    Ok(())
}

#[test]
fn fa_sec17_04_frozen_headers_shortcuts_links_and_mv_studio_guards() -> TestRes {
    let mut app = make_xy_two_graph_layout_app()?;
    let _ = app.execute_command(
        "table.setXColumnMode",
        json!({ "sheet_id": "ds-xy", "x_mode": { "kind": "generated_sequence", "start": 0.0, "step": 1.0, "progression": "arithmetic" } }),
    );
    edit_doc(&mut app, |doc| {
        doc.data_sheet_mut(&SheetId::new("ds-xy")).ok_or("ds-xy")?.frozen = true;
        Ok(())
    })?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "ds-xy" }))?;
    app.grid.tool.active = Some(GridCellCoord::new(0, 0, 0));
    app.sync_views();
    let mut drv = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    for wid in ["grid.x_title.0", "grid.col_title.0", "grid.row_title.0"] {
        assert!(!widget_enabled(&drv, wid)?, "`{wid}` must be disabled when frozen");
    }
    let undo_before = drv.state().app.session().undo_depth();
    let _ = drv.click_widget_id("grid.col_title.0");
    assert!(drv.state().views.column_grid.inline_edit.is_none());
    drv.press_key("e", KeyModifiers { ctrl: true, ..Default::default() })?;
    assert_eq!(drv.state().app.session().undo_depth(), undo_before);
    drv.press_key("F2", KeyModifiers::default())?;
    assert!(drv.state().views.column_grid.inline_edit.is_none());

    let mut mv_app = UiApp::new();
    mv_app.egui_views.trailing_collapsed_rail = false;
    exec_batch(
        &mut mv_app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-mv", "kind": "multiple_variables", "cols": 2, "rows": 3, "variables": [{ "title": "Dose", "role": "continuous" }, { "title": "Scaled", "role": "continuous" }], "auto_graph": false }),
            ),
            ("table.setCalculatedVariable", json!({ "sheet_id": "ds-mv", "col": 1, "formula": "= [Dose] * 2" })),
        ],
    )?;
    edit_doc(&mut mv_app, |mv_doc| {
        let mv_ds = mv_doc.data_sheet_mut(&SheetId::new("ds-mv")).ok_or("ds-mv")?;
        mv_ds
            .add_linked_region(LinkedDataRegion {
                id: String::from("link-mv"),
                spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: Default::default(), placement: Default::default() },
                target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
                owned_cells: None,
                provenance_summary: String::from("Imported Paste"),
            })
            .map_err(|e| e.to_string())?;
        mv_ds.frozen = true;
        Ok(())
    })?;
    (mv_app.nav.welcome.open, mv_app.nav.inspector_open) = (false, true);
    mv_app.grid.select_single_for_sheet(&SheetId::new("ds-mv"), GridCellCoord::new(0, 0, 0));
    mv_app.sync_views();
    let mut frozen_mv = ShellFixture::merge_driver_at(mv_app.clone(), 1280.0, 960.0);
    for wid in ["inspector.mv.apply_formula", "inspector.mv.insert_var.0", "inspector.mv.fn.0"] {
        assert!(!widget_enabled(&frozen_mv, wid)?, "`{wid}` disabled when frozen");
    }
    frozen_mv.state_mut().views.trailing_studio.mv.sub_tab = 1;
    frozen_mv.run_settled();
    assert!(!widget_enabled(&frozen_mv, "inspector.mv.role.continuous")?);
    edit_doc(&mut mv_app, |d| {
        d.data_sheet_mut(&SheetId::new("ds-mv")).ok_or("ds-mv")?.frozen = false;
        Ok(())
    })?;
    mv_app.sync_views();
    let mut linked = ShellFixture::merge_driver_at(mv_app, 1280.0, 800.0);
    linked.press_key("F2", KeyModifiers::default())?;
    assert!(linked.state().views.column_grid.inline_edit.is_none() && linked.state().views.column_grid.active_link_popover.is_some());
    linked.press_key("Escape", KeyModifiers::default())?;
    assert!(linked.state().views.column_grid.active_link_popover.is_none());
    linked.state_mut().app.grid.select_single_for_sheet(&SheetId::new("ds-mv"), GridCellCoord::new(0, 1, 0));
    linked.run_settled();
    linked.press_key("F2", KeyModifiers::default())?;
    assert!(linked.state().views.column_grid.inline_edit.is_none());
    Ok(())
}

#[test]
fn fa_sec17_05_canvas_media_insert_passes_sheet_id() -> TestRes {
    let mut app = make_xy_two_graph_layout_app()?;
    for (sid, wid, expected_cmd) in
        [("g-1", "inspector.canvas.insert_image", "graph.insertImage"), ("lay-1", "inspector.layout.insert_image", "layout.insertImage")]
    {
        exec(&mut app, "sheet.select", json!({ "sheet_id": sid }))?;
        app.sync_views();
        let intents = click_trailing_studio_panel(&app, GraphStudioTab::Canvas, None, wid)?;
        assert!(
            intents
                .iter()
                .any(|it| matches!(it, UiIntent::EngineCommand { command_id, params } if command_id == expected_cmd && params["sheet_id"] == sid))
        );
    }
    Ok(())
}

#[test]
fn fa_sec17_06_survival_codes_validated_and_parts_dead_checkbox_removed() -> TestRes {
    let mut app = UiApp::new();
    for (sid, ev, cen) in [("surv-1", 2, 3), ("surv-custom", 7, 9)] {
        exec(
            &mut app,
            "sheet.createData",
            json!({ "sheet_id": sid, "kind": "survival", "cols": 2, "rows": 3, "event_code": ev, "censored_code": cen, "auto_graph": false }),
        )?;
        let TableArchetype::Survival(s) = &data_sheet(&app, sid)?.archetype else { return Err("expected Survival".into()) };
        assert_eq!((s.event_code, s.censored_code), (ev, cen));
    }
    for bad in [
        json!({ "sheet_id": "surv-camel", "kind": "survival", "cols": 2, "rows": 3, "eventCode": 7, "censoredCode": 9, "auto_graph": false }),
        json!({ "sheet_id": "surv-bad-1", "kind": "survival", "event_code": 0 }),
        json!({ "sheet_id": "surv-bad-2", "kind": "survival", "event_code": 5, "censored_code": 5 }),
    ] {
        assert!(app.execute_command("sheet.createData", bad).is_err());
    }
    let mut drv = ShellFixture::merge_driver_at(UiApp::new(), 1200.0, 800.0);
    click_seq(&mut drv, &["welcome.arch.additional_toggle", "welcome.arch.parts_of_whole"])?;
    assert!(!has_widget(&drv, "welcome.pow.check_total"));
    click_seq(&mut drv, &["welcome.arch.survival", "welcome.survival.event_code.inc", "welcome.survival.censored_code.dec", "welcome.btn.create"])?;
    let TableArchetype::Survival(s) = &drv.state().app.document().data_sheets.last().ok_or("missing sheet")?.archetype else {
        return Err("expected Survival".into());
    };
    assert_eq!((s.event_code, s.censored_code), (2, -1));
    Ok(())
}

#[test]
fn fa_sec17_07_results_copy_targets_rendered_sheet_and_virtualizes_5000_rows() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-r", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }))?;
    edit_doc(&mut app, |doc| {
        for (id, title, hdr, rlbl, cell) in
            [("res-1", "Res One", "ColA", "First", "TARGET_RES_1"), ("res-2", "Res Two", "ColB", "Active", "WRONG_RES_2")]
        {
            let mut rs = make_result_sheet(id, "ds-r", Some(title), AnalysisKind::OneWayAnova(Default::default()))?;
            rs.tabs.push(make_result_tab("main", "Main", ResultTabKind::MainSummary, &[hdr], &[rlbl], vec![vec![ResultCell::Text(cell.into())]]));
            doc.add_result_sheet(rs).map_err(|e| e.to_string())?;
        }
        doc.active_sheet_id = Some(SheetId::new("res-2"));
        Ok(())
    })?;
    app.sync_views();
    let res_state = ResultsViewEguiState {
        selected_cell: Some((SheetId::new("res-1"), 0, 0, 0)),
        selection_anchor: Some((SheetId::new("res-1"), 0, 0, 0)),
        ..Default::default()
    };
    let mut copy_drv = run_panel_driver((app.clone(), res_state, PendingUiIntents::new()), 900.0, 560.0, |ui, meta, (ap, st, cap)| {
        let (mut intents, t) = (PendingUiIntents::new(), Tokens::get(ui.ctx()));
        let _ = render_results_view_for_sheet(ui, ap, Some(&SheetId::new("res-1")), st, &t, true, meta, &mut intents);
        cap.merge_pass(intents);
    });
    // #35: inline result.copy_selection was removed; right-click context menu Copy Selection targets the rendered sheet.
    assert!(!has_widget(&copy_drv, "result.copy_selection"));
    let cell_pt = widget_rect(&copy_drv, "result.cell.0.0")?.center();
    copy_drv.click_at_button(
        cell_pt,
        curvebook_ui_egui::interaction::PointerButton::Secondary,
        curvebook_ui_egui::interaction::KeyModifiers::default(),
    )?;
    copy_drv.click_widget_id("result.ctx.copy_selection")?;
    assert!(
        copy_drv
            .state()
            .2
            .intents()
            .iter()
            .any(|it| matches!(it, UiIntent::CopyResultTable { sheet_id, force_full: false } if sheet_id.as_str() == "res-1"))
    );
    let copied = copy_result_table_to_clipboard(&mut app, "res-1", false).command_result.and_then(|v| v["copied_text"].as_str().map(str::to_owned));
    assert!(copied.as_deref().is_some_and(|s| s.contains("TARGET_RES_1")));

    let mut big_rs = make_result_sheet("res-big", "ds-r", Some("Huge Result"), AnalysisKind::OneWayAnova(Default::default()))?;
    let (row_labels, rows): (Vec<String>, Vec<Vec<ResultCell>>) = (0..5_000usize)
        .map(|r| {
            let num = |value| ResultCell::Number { value, prefix: None, units: None };
            (format!("R{r}"), vec![num(r as f64), num((r as f64) * 2.0), num(0.5), ResultCell::Boolean(r % 2 == 0)])
        })
        .unzip();
    big_rs.tabs.push(ResultTab {
        id: "big".into(),
        title: "Big Matrix".into(),
        kind: ResultTabKind::CurveCoordinates,
        column_headers: vec!["A".into(), "B".into(), "C".into(), "Flag".into()],
        row_labels,
        rows,
        footnotes: Vec::new(),
    });
    edit_doc(&mut app, |doc| {
        doc.add_result_sheet(big_rs).map_err(|e| e.to_string())?;
        doc.active_sheet_id = Some(SheetId::new("res-big"));
        Ok(())
    })?;
    app.sync_views();
    let big_drv = run_panel_driver((app, ResultsViewEguiState::default()), 900.0, 560.0, |ui, meta, (ap, st)| {
        let (mut intents, t) = (PendingUiIntents::new(), Tokens::get(ui.ctx()));
        let _ = render_results_view_for_sheet(ui, ap, Some(&SheetId::new("res-big")), st, &t, true, meta, &mut intents);
    });
    assert!(big_drv.frame_meta().entries.len() < 300, "5000-row table rendered {} entries", big_drv.frame_meta().entries.len());
    Ok(())
}

#[test]
fn fa_sec17_08_drill_back_checks_source_sheet_and_emits_structured_points() -> TestRes {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-1", "kind": "xy", "cols": 2, "rows": 2, "subcolumn_mode": SubcolumnMode::RawReplicates(3), "auto_graph": true, "graph_sheet_id": "g-1" }),
            ),
            ("table.setXCells", json!({ "sheet_id": "ds-1", "start_row": 0, "values": [1.0, 2.0] })),
            ("table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 1, "subcol": 2, "value": 15.0 })),
            ("sheet.createData", json!({ "sheet_id": "ds-other", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": false })),
        ],
    )?;
    edit_doc(&mut app, |doc| {
        let gs = doc.graph_sheet_mut(&SheetId::new("g-1")).ok_or("g-1")?;
        if gs.spec.series.len() >= 2 {
            gs.spec.series.remove(0);
        }
        Ok(())
    })?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "g-1" }))?;
    app.brushed_cell = Some(SourceCellId { sheet_id: SheetId::new("ds-other"), row: 0, col: 1, subcol: 2 });
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    assert!(!widget_enabled(&ShellFixture::merge_driver_at(app.clone(), 1200.0, 800.0), "inspector.drill_back.format_point")?);
    app.brushed_cell = Some(SourceCellId { sheet_id: SheetId::new("ds-1"), row: 0, col: 1, subcol: 2 });
    app.sync_views();
    let intents = click_trailing_studio_panel(&app, GraphStudioTab::Data, None, "inspector.drill_back.format_point")?;
    let payload = intents
        .into_iter()
        .find_map(|it| match it {
            UiIntent::UiCommand { command_id, params } if command_id == "ui.formatPoints.open" => Some(params),
            _ => None,
        })
        .ok_or("missing ui.formatPoints.open")?;
    assert_eq!(payload["points"], json!([{ "series_index": 0, "point_index": 0, "subcol": 2 }]));
    ui_cmd(&mut app, "ui.formatPoints.open", payload)?;
    Ok(())
}

#[test]
fn fa_sec17_09_popovers_discard_retry_and_meta_toggle() -> TestRes {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "ds-mv", "kind": "multiple_variables", "cols": 2, "rows": 3, "variables": [{ "title": "Group", "role": "categorical" }, { "title": "Val", "role": "continuous" }], "auto_graph": false }),
    )?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "ds-mv" }))?;
    app.sync_views();
    let mut drv = ShellFixture::merge_driver_at(app.clone(), 1200.0, 760.0);
    drv.click_widget_id("mv_formula.role_badge.0")?;
    assert!(has_widget(&drv, "mv_formula.role_opt.0.continuous"));
    drv.click_at_button(pos2(1180.0, 740.0), PointerButton::Primary, KeyModifiers::default())?;
    assert!(!has_widget(&drv, "mv_formula.role_opt.0.continuous"));
    drv.click_widget_id("mv_formula.role_badge.0")?;
    assert!(has_widget(&drv, "mv_formula.role_opt.0.continuous"));
    drv.press_key("Escape", KeyModifiers::default())?;
    assert!(!has_widget(&drv, "mv_formula.role_opt.0.continuous"));
    let mut grid_no_meta = ColumnGridEguiState::default();
    grid_no_meta.record_inspect_meta = false;
    let no_meta = run_panel_driver((app, grid_no_meta), 960.0, 560.0, |ui, meta, (ap, st)| {
        let (mut intents, t) = (PendingUiIntents::new(), Tokens::get(ui.ctx()));
        let _ = render_data_grid(ui, ap, st, ColumnGridRenderContext::new(&t, false), meta, &mut intents);
        let _ = intents.commit_if_settled(ap, ui.ctx().will_discard());
    });
    assert!(no_meta.frame_meta().entries.is_empty());
    let mut xy_app = make_xy_two_graph_layout_app()?;
    exec(&mut xy_app, "sheet.select", json!({ "sheet_id": "ds-xy" }))?;
    xy_app.grid.select_single_for_sheet(&SheetId::new("ds-xy"), GridCellCoord::new(0, 0, 0));
    xy_app.sync_views();
    let mut disc = run_panel_driver((xy_app, ColumnGridEguiState::default(), true), 960.0, 560.0, |ui, meta, (ap, st, trig)| {
        let (mut intents, t) = (PendingUiIntents::new(), Tokens::get(ui.ctx()));
        let _ = render_data_grid(ui, ap, st, ColumnGridRenderContext::new(&t, false), meta, &mut intents);
        if *trig && ui.input(|i| i.key_pressed(Key::Enter)) {
            ui.ctx().request_discard("audit simulated discard on commit pass");
            *trig = false;
        }
        let _ = intents.commit_if_settled(ap, ui.ctx().will_discard());
    });
    disc.press_key("F2", KeyModifiers::default())?;
    disc.state_mut().1.inline_edit.as_mut().ok_or("missing inline edit")?.draft = String::from("123.5");
    disc.run_settled();
    disc.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(disc.state().1.inline_edit.is_none());
    assert_eq!(data_sheet(&disc.state().0, "ds-xy")?.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(123.5)));
    disc.click_widget_id("grid.xcell.0.0")?;
    disc.press_key("Backspace", KeyModifiers::default())?;
    disc.type_text("77.5")?;
    disc.state_mut().2 = true;
    disc.press_egui_key(Key::Enter, Modifiers::NONE);
    assert_eq!(data_sheet(&disc.state().0, "ds-xy")?.archetype.x_or_time_cell(0, 0).map(|c| &c.value), Some(&CellValue::Number(77.5)));
    Ok(())
}

#[test]
fn fa_sec17_10_trailing_studio_shortcut_follows_app_shortcuts() -> TestRes {
    let mut app = make_xy_two_graph_layout_app()?;
    ui_cmd(&mut app, "ui.shortcut.set", json!({ "command_id": "ui.inspector.toggle", "combo": "Ctrl+Shift+U" }))?;
    app.sync_views();
    let mut drv = ShellFixture::merge_driver_at(app, 1280.0, 800.0);
    assert!(has_widget(&drv, "inspector.collapse_rail"));
    drv.press_egui_key(Key::I, Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE });
    assert!(has_widget(&drv, "inspector.collapse_rail"));
    let ctrl_shift = Modifiers { ctrl: true, shift: true, ..Modifiers::NONE };
    drv.press_egui_key(Key::U, ctrl_shift);
    assert!(has_widget(&drv, "inspector.expand_rail"));
    drv.press_egui_key(Key::U, ctrl_shift);
    drv.hover_widget_id("inspector.collapse_rail")?;
    assert!(drv.visible_tooltip_texts().iter().any(|t| !t.contains("Shift+I") && t.contains('U')));
    Ok(())
}

#[test]
fn fa_sec17_11_polish_headers_date_validation_mv_roles_and_template_error() -> TestRes {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-hdr", "kind": "xy", "cols": 27, "rows": 2, "x_mode": XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN }, "subcolumn_mode": SubcolumnMode::MedianIqr, "auto_graph": false }),
            ),
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-lh", "kind": "grouped", "cols": 1, "rows": 2, "subcolumn_mode": SubcolumnMode::MeanLowHigh, "auto_graph": false }),
            ),
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-ul", "kind": "grouped", "cols": 1, "rows": 2, "subcolumn_mode": SubcolumnMode::UpperLowerLimits, "auto_graph": false }),
            ),
            ("sheet.select", json!({ "sheet_id": "ds-hdr" })),
        ],
    )?;
    app.sync_views();
    let mut hdr = run_panel_driver((app, ColumnGridEguiState::default()), 1024.0, 520.0, |ui, meta, (ap, st)| {
        let (mut intents, t) = (PendingUiIntents::new(), Tokens::get(ui.ctx()));
        let _ = render_data_grid(ui, ap, st, ColumnGridRenderContext::new(&t, false), meta, &mut intents);
    });
    for (wid, expected) in [
        ("grid.subcol_hdr.x.1", "SD"),
        ("grid.subcol_hdr.x.2", "N"),
        ("grid.subcol_hdr.0.0", "Median"),
        ("grid.subcol_hdr.0.1", "Q1"),
        ("grid.subcol_hdr.0.2", "Q3"),
    ] {
        assert_eq!(widget_label(&hdr, wid)?, expected);
    }
    hdr.state_mut().1.scroll_offset_pt.x = 20_000.0;
    hdr.run_settled();
    assert_eq!(widget_label(&hdr, "grid.col_title.26")?, "AA");
    hdr.state_mut().1.scroll_offset_pt.x = 0.0;
    for (sid, s1, s2) in [("ds-lh", "-Err", "+Err"), ("ds-ul", "Min", "Max")] {
        exec(&mut hdr.state_mut().0, "sheet.select", json!({ "sheet_id": sid }))?;
        hdr.run_settled();
        assert_eq!((widget_label(&hdr, "grid.subcol_hdr.0.1")?, widget_label(&hdr, "grid.subcol_hdr.0.2")?), (s1.into(), s2.into()));
    }
    let mut info_app = UiApp::new();
    exec_batch(
        &mut info_app,
        &[
            ("sheet.createData", json!({ "sheet_id": "ds-ih", "kind": "column", "auto_info": true, "info_sheet_id": "info-h", "auto_graph": false })),
            ("info.setConstant", json!({ "sheet_id": "info-h", "name": "StartDate", "value": "2026-11-22", "kind": "date" })),
            ("sheet.select", json!({ "sheet_id": "info-h" })),
        ],
    )?;
    (info_app.nav.welcome.open, info_app.nav.inspector_open) = (false, true);
    info_app.egui_views.trailing_collapsed_rail = false;
    info_app.sync_views();
    let mut info_drv = ShellFixture::merge_driver_at(info_app, 1200.0, 800.0);
    info_drv.state_mut().views.trailing_studio.info.selected_constant = Some(String::from("startdate"));
    info_drv.run_settled();
    assert!(has_widget(&info_drv, "inspector.info.const.0"));
    assert_eq!((ts(&info_drv).info.value_draft.as_str(), ts(&info_drv).info.kind_draft), ("2026-11-22", 2));
    info_drv.state_mut().views.trailing_studio.info.value_draft = String::from("bad-date");
    info_drv.run_settled();
    assert!(has_widget(&info_drv, "inspector.info.value_error") && !widget_enabled(&info_drv, "inspector.info.save_const")?);
    let mut w_state = WelcomeHubEguiState { left_mode: WelcomeLeftMode::StarterTemplates, ..Default::default() };
    w_state.schema.selected_template_index = 999;
    let mut w_drv = run_panel_driver((UiApp::new(), w_state), 1120.0, 760.0, |ui, meta, (ap, st)| {
        let (mut intents, t) = (PendingUiIntents::new(), Tokens::get(ui.ctx()));
        let _ = render_welcome_hub(ui, ap, st, &t, true, meta, &mut intents);
        let _ = intents.commit_if_settled(ap, ui.ctx().will_discard());
    });
    w_drv.click_widget_id("welcome.btn.create")?;
    assert!(has_widget(&w_drv, "welcome.template.error"));
    w_drv.click_widget_id("welcome.mode.new_table")?;
    let mv_scroll_pt = widget_center(&w_drv, "welcome.arch.multiple_variables")?;
    w_drv.click_widget_id("welcome.arch.multiple_variables")?;
    w_drv.state_mut().1.schema.cols = 8;
    w_drv.run_settled();
    for _ in 0..8 {
        if has_widget(&w_drv, "welcome.mv.role.7.Label") {
            break;
        }
        w_drv.wheel_at(mv_scroll_pt, vec2(0.0, -180.0))?;
    }
    w_drv.click_widget_id("welcome.mv.role.7.Label")?;
    assert_eq!(w_drv.state().1.schema.mv_role_kinds.get(7).copied(), Some(2));
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. Wave B InfoSheet & Graph Inspector Dialogs (from r15_6_wave_b_info_graph)
// ---------------------------------------------------------------------------

fn seed_wave_b_workspace() -> Result<(UiApp, SheetId, SheetId, SheetId), String> {
    let mut info = InfoSheet::new_preseeded("info-1", "Assay Metadata").map_err(|e| e.to_string())?;
    info.constants = vec![
        InfoConstant::new("AssayDate", ConstantValue::Date("2026-01-15".into()), None).map_err(|e| e.to_string())?,
        InfoConstant::new("DoseConc", ConstantValue::Number(10.0), Some("uM".into())).map_err(|e| e.to_string())?,
        InfoConstant::new("StudioDose", ConstantValue::Number(4.0), Some("mM".into())).map_err(|e| e.to_string())?,
    ];
    let info_id = info.id.clone();
    let app = ShellFixture::new("Wave B Info & Graph Fixture")
        .with_info_sheet(info)
        .with_column(
            "col-1",
            "Assay Data",
            ColumnDesignHint::UnpairedReplicates,
            &[("Control", &[10.0, 12.0, 14.0, 16.0]), ("Treated", &[200.0, 250.0, 300.0, 350.0])],
        )
        .with_multiple_variables(
            "mv-1",
            "Matrix Data",
            &[("A", VariableRole::Continuous), ("B", VariableRole::Continuous), ("C", VariableRole::Continuous)],
            4,
            |mv| {
                for r in 0..4 {
                    for (c, factor) in [(0, 1.0), (1, 2.0), (2, 0.5)] {
                        mv.variables[c].cells[r] = Cell::number(((r + 1) as f64) * factor);
                    }
                }
            },
        )
        .with_graph_custom("graph-1", "Assay Graph", "col-1", |g| {
            (g.initialized, g.spec.frame_preset, g.spec.y_axis.segments[0].min, g.spec.y_axis.segments[0].max) =
                (true, FramePreset::OpenL, None, None);
        })
        .with_graph("graph-hm", "Heatmap Graph", "mv-1", Some(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)), true)
        .with_active_sheet("info-1")
        .into_app();
    Ok((app, info_id, SheetId::new("graph-1"), SheetId::new("graph-hm")))
}

fn open_axes_inspector(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, graph_id: &SheetId) -> TestRes {
    let _ = gui(
        &mut driver.state_mut().app,
        "ui.invoke_menu",
        json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": graph_id.as_str(), "tab": "axes", "axis": "y" } }),
    )?;
    sync_app_to_driver(driver);
    Ok(())
}

#[test]
fn r15_gui_01_date_constant_shape_validation_and_no_day_steppers() -> TestRes {
    let (app, info_id, _, _) = seed_wave_b_workspace()?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    click_seq(&mut driver, &["info.const.0", "info.const.0", "info.const.kind.date"])?;
    assert!(driver.frame_meta().entries.iter().all(|e| e.label != "-1d" && e.label != "+1d"));
    assert!(!driver.accesskit_tree().is_some_and(|t| t.nodes.iter().any(|(_, n)| matches!(accesskit_accessible_name(n), Some("-1d" | "+1d")))));
    for invalid in ["+123-01-01", "0000-12-31", "10000-01-01"] {
        set_textbox(&mut driver, "info.const.editor_value", invalid)?;
        assert!(!widget_enabled(&driver, "info.const.editor_save")? && has_widget(&driver, "info.const.editor_error"));
    }
    set_textbox(&mut driver, "info.const.editor_value", "2026-11-20")?;
    assert!(widget_enabled(&driver, "info.const.editor_save")? && !has_widget(&driver, "info.const.editor_error"));
    driver.click_widget_id("info.const.editor_save")?;
    assert_eq!(info_const(&driver.state().app, info_id.as_str(), "AssayDate"), Some(&ConstantValue::Date("2026-11-20".into())));
    Ok(())
}

#[test]
fn r15_gui_27_add_constant_picks_first_unused_name_without_overwriting() -> TestRes {
    let (mut app, info_id, _, _) = seed_wave_b_workspace()?;
    let seed_consts = |ap: &mut UiApp, names: &[(&str, f64)]| -> TestRes {
        edit_doc(ap, |doc| {
            doc.info_sheet_mut(&info_id).ok_or("info")?.constants = names
                .iter()
                .map(|&(n, v)| InfoConstant::new(n, ConstantValue::Number(v), None).map_err(|e| e.to_string()))
                .collect::<Result<_, _>>()?;
            Ok(())
        })?;
        ap.sync_views();
        Ok(())
    };
    seed_consts(&mut app, &[("Constant 1", 11.0), ("Constant 2", 22.0), ("Constant 3", 33.0)])?;
    exec(&mut app, "info.removeConstant", json!({ "sheet_id": info_id.as_str(), "name": "Constant 1" }))?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    driver.click_widget_id("info.add_constant")?;
    let info = driver.state().app.document().info_sheet(&info_id).ok_or("info")?;
    assert!(
        info.constants.len() == 3
            && info.get_constant("Constant 3").map(|c| &c.value) == Some(&ConstantValue::Number(33.0))
            && info.get_constant("Constant 2").map(|c| &c.value) == Some(&ConstantValue::Number(22.0))
            && info.get_constant("Constant 1").is_some()
    );
    seed_consts(&mut driver.state_mut().app, &[("constant 1", 11.0), ("Constant 2", 22.0), ("Constant 3", 33.0)])?;
    driver.state_mut().views.info_view.editing_key = None;
    driver.run_settled();
    driver.click_widget_id("info.add_constant")?;
    let info2 = driver.state().app.document().info_sheet(&info_id).ok_or("info")?;
    assert!(
        info2.constants.len() == 4
            && info2.get_constant("constant 1").map(|c| &c.value) == Some(&ConstantValue::Number(11.0))
            && info2.get_constant("Constant 4").is_some()
    );
    Ok(())
}

#[test]
fn r15_gui_22_comma_decimal_locale_in_info_studio_ticks_and_heatmap() -> TestRes {
    let (mut app, info_id, graph_id, heatmap_id) = seed_wave_b_workspace()?;
    assert_eq!(app.set_locale("de"), "de");
    app.sync_views();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    click_seq(&mut driver, &["info.const.1", "info.const.1", "info.const.kind.number"])?;
    set_textbox(&mut driver, "info.const.editor_value", "1,5")?;
    assert!(widget_enabled(&driver, "info.const.editor_save")?);
    driver.click_widget_id("info.const.editor_save")?;
    assert_eq!(info_const(&driver.state().app, info_id.as_str(), "DoseConc"), Some(&ConstantValue::Number(1.5)));
    click_seq(&mut driver, &["inspector.info.const.2", "inspector.info.kind.0"])?;
    set_textbox(&mut driver, "inspector.info.value_input", "1,5")?;
    driver.click_widget_id("inspector.info.save_const")?;
    assert_eq!(info_const(&driver.state().app, info_id.as_str(), "StudioDose"), Some(&ConstantValue::Number(1.5)));
    open_axes_inspector(&mut driver, &graph_id)?;
    inspector_click(&mut driver, "inspector.graph.axes.advanced_toggle")?;
    inspector_set_textbox(&mut driver, "inspector.graph.axes.add_tick.value", "1,5")?;
    inspector_set_textbox(&mut driver, "inspector.graph.axes.add_tick.label", "DE Cutoff")?;
    inspector_click(&mut driver, "inspector.graph.axes.add_tick.save")?;
    assert!(
        gs(&driver, graph_id.as_str())?
            .spec
            .y_axis
            .additional_ticks
            .iter()
            .any(|t| (t.value - 1.5).abs() < 1e-6 && t.label.as_deref() == Some("DE Cutoff"))
    );
    let _ = gui(
        &mut driver.state_mut().app,
        "ui.invoke_menu",
        json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": heatmap_id.as_str(), "tab": "data" } }),
    )?;
    sync_app_to_driver(&mut driver);
    inspector_click(&mut driver, "inspector.graph.data.advanced_toggle")?;
    inspector_click(&mut driver, "inspector.graph.heatmap.auto_range")?;
    inspector_set_textbox(&mut driver, "inspector.graph.heatmap.min", "not-a-number")?;
    scroll_inspector_to(&mut driver, "inspector.graph.heatmap.range_error")?;
    assert!(has_widget(&driver, "inspector.graph.heatmap.range_error"));
    inspector_set_textbox(&mut driver, "inspector.graph.heatmap.min", "2,5")?;
    inspector_set_textbox(&mut driver, "inspector.graph.heatmap.max", "1,5")?;
    scroll_inspector_to(&mut driver, "inspector.graph.heatmap.range_error")?;
    assert!(has_widget(&driver, "inspector.graph.heatmap.range_error"));
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(has_widget(&driver, "inspector.graph.heatmap.range_error"));
    inspector_set_textbox(&mut driver, "inspector.graph.heatmap.min", "0,5")?;
    inspector_set_textbox(&mut driver, "inspector.graph.heatmap.max", "1,5")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(!has_widget(&driver, "inspector.graph.heatmap.range_error"));
    let enc = gs(&driver, heatmap_id.as_str())?.spec.multivariate.as_ref().ok_or("enc")?;
    assert!(
        matches!(enc.color, ColorChannelMapping::Continuous { domain_clamp: Some((lo, hi)), .. } if (lo - 0.5).abs() < 1e-6 && (hi - 1.5).abs() < 1e-6)
    );
    Ok(())
}

#[test]
fn r15_gui_24_format_axes_resyncs_on_reopen_and_preserves_newer_frame_preset() -> TestRes {
    let (app, _, graph_id, _) = seed_wave_b_workspace()?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    open_axes_inspector(&mut driver, &graph_id)?;
    inspector_click(&mut driver, "inspector.graph.frame.PlainBoxed")?;
    assert_eq!(gs(&driver, graph_id.as_str())?.spec.frame_preset, FramePreset::PlainBoxed);
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    sync_app_to_driver(&mut driver);
    assert_eq!(gs(&driver, graph_id.as_str())?.spec.frame_preset, FramePreset::OpenL);
    exec(&mut driver.state_mut().app, "graph.setAxes", json!({ "sheet_id": graph_id.as_str(), "frame_preset": "OffsetRangeTufte" }))?;
    open_axes_inspector(&mut driver, &graph_id)?;
    assert_eq!(gs(&driver, graph_id.as_str())?.spec.frame_preset, FramePreset::OffsetRangeTufte);
    inspector_click(&mut driver, "inspector.graph.frame.OriginCrossing")?;
    assert_eq!(gs(&driver, graph_id.as_str())?.spec.frame_preset, FramePreset::OriginCrossing);
    Ok(())
}

#[test]
fn r15_gui_15_format_axes_auto_bounds_and_validation_feedback() -> TestRes {
    let (app, _, graph_id, _) = seed_wave_b_workspace()?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    open_axes_inspector(&mut driver, &graph_id)?;
    assert!(ts(&driver).graph_inspector.axis_min_draft.is_empty() && ts(&driver).graph_inspector.axis_max_draft.is_empty());
    let y_bounds = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<(Option<f64>, Option<f64>), String> {
        let s = &gs(d, graph_id.as_str())?.spec.y_axis.segments[0];
        Ok((s.min, s.max))
    };
    inspector_set_textbox(&mut driver, "inspector.graph.axes.min", "150")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(!has_widget(&driver, "inspector.graph.axes.bounds_error") && y_bounds(&driver)? == (Some(150.0), None));
    inspector_set_textbox(&mut driver, "inspector.graph.axes.max", "100")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.bounds_error")?;
    assert!(has_widget(&driver, "inspector.graph.axes.bounds_error"));
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert_eq!(y_bounds(&driver)?, (Some(150.0), None));
    inspector_set_textbox(&mut driver, "inspector.graph.axes.max", "1e12")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(!has_widget(&driver, "inspector.graph.axes.bounds_error") && y_bounds(&driver)? == (Some(150.0), Some(1.0e12)));
    Ok(())
}

#[test]
fn r15_gui_28_additional_ticks_staged_until_ok_and_discarded_on_cancel() -> TestRes {
    let (app, _, graph_id, _) = seed_wave_b_workspace()?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    open_axes_inspector(&mut driver, &graph_id)?;
    inspector_click(&mut driver, "inspector.graph.axes.advanced_toggle")?;
    inspector_set_textbox(&mut driver, "inspector.graph.axes.add_tick.value", "42.5")?;
    inspector_set_textbox(&mut driver, "inspector.graph.axes.add_tick.label", "PendingTick")?;
    assert!(gs(&driver, graph_id.as_str())?.spec.y_axis.additional_ticks.is_empty());
    inspector_click(&mut driver, "inspector.graph.axes.add_tick.save")?;
    let ticks = &gs(&driver, graph_id.as_str())?.spec.y_axis.additional_ticks;
    assert!(ticks.len() == 1 && (ticks[0].value - 42.5).abs() < 1e-6 && ticks[0].label.as_deref() == Some("PendingTick"));
    inspector_click(&mut driver, "inspector.graph.axes.add_tick.delete.0")?;
    assert!(gs(&driver, graph_id.as_str())?.spec.y_axis.additional_ticks.is_empty());
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    sync_app_to_driver(&mut driver);
    assert_eq!(gs(&driver, graph_id.as_str())?.spec.y_axis.additional_ticks.len(), 1);
    Ok(())
}

// ---------------------------------------------------------------------------
// 4. Desktop UI Gap Fixes & Non-Blocking Fit Banners (from gap_desktop_ui_fixes)
// ---------------------------------------------------------------------------

#[test]
fn gap_06_02_ui_app_figure_export_surfaces_and_clears_warning_banner() -> TestRes {
    let pt = |x: f64, y: f64| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    let mut app = open_app(
        ShellFixture::new("Export Warning UI")
            .with_xy("xy-1", "Dose", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[2.0, 4.1, 5.9, 8.2])])
            .with_result("rs-fit", "rs-fit", "xy-1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear"))), |res| {
                res.status = ResultStatus::Dirty;
                res.fitted_curves.push(FittedCurveOverlay {
                    data_set_index: 0,
                    equation_id: "linear".into(),
                    converged: true,
                    ambiguous: false,
                    points: vec![pt(1.0, 2.0), pt(4.0, 8.2)],
                });
            })
            .with_graph_custom("g-1", "Graph", "xy-1", |g| {
                g.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
                    result_sheet_id: SheetId::new("rs-fit"),
                    sample_segments: 32,
                    show_confidence_band: false,
                    show_prediction_band: false,
                    shaded_ribbon: false,
                });
            }),
        false,
    );
    let out = exec(&mut app, "export.svg", json!({ "sheet_id": "g-1" }))?;
    assert!(out.warnings.iter().any(|w| w.contains("pending_regression_result")));
    let notice = app.canvas_dialogs.figure_export_warning.clone();
    assert!(notice.as_deref().is_some_and(|b| b.contains("pending_regression_result")) && app.canvas_dialogs.status_banner.is_none());
    let clean_doc_src = app.document().clone();
    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    assert!(
        full_widget_label(&driver, "status.figure_export_warning")?.contains("pending_regression_result")
            && widget_enabled(&driver, "status.figure_export_warning")?
    );
    driver.click_widget_id("status.figure_export_warning")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.figure_export_warning.is_none() && !has_widget(&driver, "status.figure_export_warning"));
    let mut clean_doc = clean_doc_src;
    clean_doc.result_sheet_mut(&SheetId::new("rs-fit")).ok_or("rs-fit")?.status = ResultStatus::UpToDate;
    let mut clean_app = UiApp::from_session(Session::from_document(clean_doc));
    clean_app.canvas_dialogs.figure_export_warning = notice;
    let clean = exec(&mut clean_app, "export.svg", json!({ "sheet_id": "g-1" }))?;
    assert!(clean.warnings.is_empty() && clean_app.canvas_dialogs.figure_export_warning.is_none());
    Ok(())
}

#[test]
fn gap_07_01_split_secondary_canvas_selection_targets_layout_and_graph_inspector() -> TestRes {
    let img_ann = |id: &str, x: f64, w: f64, h: f64| GraphAnnotation::EmbeddedImage {
        asset_id: id.into(),
        bounds_pt: RectPt::new(x, 10.0, w, h),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        border: None,
    };
    let lay1 = LayoutSpec {
        items: vec![live_graph_panel("p1", "g-1", 10.0, 10.0, 100.0, 80.0), live_graph_panel("p2", "g-2", 120.0, 10.0, 110.0, 90.0)],
        ..Default::default()
    };
    let lay2 = LayoutSpec {
        items: vec![
            live_graph_panel("s1", "g-1", 10.0, 10.0, 120.0, 80.0),
            live_graph_panel("s2", "g-2", 140.0, 10.0, 150.0, 90.0),
            live_graph_panel("s3", "g-1", 10.0, 120.0, 240.0, 130.0),
        ],
        ..Default::default()
    };
    let mut app = open_app(
        ShellFixture::new("Split Layout Inspector")
            .with_column("ds-1", "Data", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0]), ("B", &[3.0, 4.0])])
            .with_graph("g-1", "G1", "ds-1", None, false)
            .with_graph_custom("g-2", "G2", "ds-1", |g| {
                g.spec.annotations.extend([img_ann("img-0", 10.0, 60.0, 40.0), img_ann("img-1", 90.0, 80.0, 50.0)]);
            })
            .with_layout("lay-1", "Layout Primary", lay1)
            .with_layout("lay-2", "Layout Secondary", lay2)
            .with_active_sheet("lay-2"),
        true,
    );
    (app.split.enabled, app.split.primary_sheet_id, app.split.secondary_sheet_id) = (true, Some(SheetId::new("lay-1")), Some(SheetId::new("lay-2")));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    (st.views.canvas_view.active_viewport_sheet, st.views.canvas_view.selected_panel_index) = (Some(SheetId::new("lay-1")), Some(0));
    st.views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
    (st.views.center_stage.secondary_canvas_view.active_viewport_sheet, st.views.center_stage.secondary_canvas_view.selected_panel_index) =
        (Some(SheetId::new("lay-2")), Some(2));
    st.views.trailing_collapsed_rail = false;
    st.app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    let w_val = widget_value(&driver, "inspector.layout.panel.width_pt")?.ok_or("panel width value")?;
    assert_eq!((w_val.get("panel_index").and_then(Value::as_u64), w_val.get("width_pt").and_then(Value::as_f64)), (Some(2), Some(240.0)));
    driver.click_widget_id("inspector.layout.zorder.back")?;
    assert!(
        (panel_bounds(&driver.state().app, "lay-2", 0)?.width - 240.0).abs() < 1e-6
            && (panel_bounds(&driver.state().app, "lay-1", 0)?.width - 100.0).abs() < 1e-6
    );
    {
        let st = driver.state_mut();
        (st.app.split.primary_sheet_id, st.app.split.secondary_sheet_id) = (Some(SheetId::new("g-1")), Some(SheetId::new("g-2")));
        exec(&mut st.app, "sheet.select", json!({ "sheet_id": "g-2" }))?;
        (st.views.canvas_view.active_viewport_sheet, st.views.canvas_view.selected_graph_annotation) = (Some(SheetId::new("g-1")), Some(0));
        st.views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
        (st.views.center_stage.secondary_canvas_view.active_viewport_sheet, st.views.center_stage.secondary_canvas_view.selected_graph_annotation) =
            (Some(SheetId::new("g-2")), Some(1));
        st.views.trailing_studio.graph_tab = GraphStudioTab::Canvas;
    }
    driver.run_settled();
    driver.click_widget_id("inspector.canvas.format_image")?;
    assert!(
        matches!(&driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::FormatImage { sheet_id, target_index: 1, is_layout: false } if sheet_id.as_str() == "g-2")
    );
    Ok(())
}

#[test]
fn split_layout_delete_only_removes_the_selected_panel_in_the_focused_pane() -> TestRes {
    let mut app = open_app(
        ShellFixture::new("Split Layout Delete")
            .with_column_grid("data", "Data", 2, 2)
            .with_graph("graph", "Graph", "data", None, false)
            .with_layout(
                "primary",
                "Primary",
                LayoutSpec { items: vec![live_graph_panel("p", "graph", 20.0, 20.0, 220.0, 160.0)], ..Default::default() },
            )
            .with_layout(
                "secondary",
                "Secondary",
                LayoutSpec {
                    items: vec![
                        live_graph_panel("s1", "graph", 20.0, 20.0, 220.0, 160.0),
                        live_graph_panel("s2", "graph", 20.0, 210.0, 220.0, 120.0),
                    ],
                    ..Default::default()
                },
            )
            .with_active_sheet("primary"),
        false,
    );
    app.split.enabled = true;
    app.split.primary_sheet_id = Some(SheetId::new("primary"));
    app.split.secondary_sheet_id = Some(SheetId::new("secondary"));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_sync_raster(), ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.click_widget_id("canvas.layout_panel.0")?;
    driver.click_widget_id("canvas.layout_panel.1")?;
    let views = &driver.state().views;
    assert_eq!(views.canvas_view.selected_panel_index, Some(0));
    assert_eq!(views.center_stage.secondary_canvas_view.selected_panel_index, Some(1));
    assert_eq!(views.center_stage.focused_split_pane, SplitPaneSlot::Secondary);

    driver.press_egui_key(Key::Delete, Modifiers::NONE);
    let app = &driver.state().app;
    let ids = |layout_id| -> Result<Vec<String>, String> { Ok(layout_spec(app, layout_id)?.items.iter().map(|item| item.id().to_owned()).collect()) };
    assert_eq!(ids("primary")?, ["p"]);
    assert_eq!(ids("secondary")?, ["s1"]);
    Ok(())
}

#[test]
fn gap_07_02_split_view_grid_selection_is_sheet_bound_and_never_excludes_wrong_sheet() -> TestRes {
    let mut app = open_app(
        ShellFixture::new("Split Sheet Selection")
            .with_column("ds-a", "Sheet A", ColumnDesignHint::UnpairedReplicates, &[("A", &[10.0, 20.0, 30.0]), ("B", &[40.0, 50.0, 60.0])])
            .with_column("ds-b", "Sheet B", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])
            .with_active_sheet("ds-b"),
        true,
    );
    (app.split.enabled, app.split.primary_sheet_id, app.split.secondary_sheet_id) = (true, Some(SheetId::new("ds-a")), Some(SheetId::new("ds-b")));
    (app.split.inspector_pinned, app.split.inspector_target_sheet_id) = (true, Some(SheetId::new("ds-b")));
    app.egui_views.trailing_collapsed_rail = false;
    app.grid.select_single_for_sheet(&SheetId::new("ds-a"), GridCellCoord::new(0, 0, 0));
    let (ds_a_ref, ds_b_ref) = (data_sheet(&app, "ds-a")?.clone(), data_sheet(&app, "ds-b")?.clone());
    app.grid.extend_shift_range(&ds_a_ref, GridCellCoord::new(1, 0, 0));
    assert!(
        resolve_grid_selection(&app, &ds_b_ref).is_none()
            && app.grid.all_selected_coords(&ds_b_ref).is_empty()
            && app.grid.selected_graph_point_targets(&ds_b_ref, 2).is_empty()
            && resolve_grid_selection(&app, &ds_a_ref).is_some()
    );
    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    assert!(
        !widget_enabled(&driver, "inspector.table.exclude_subset")? && ts(&driver).selected_subset_rows_summary == "No cells selected in this table"
    );
    driver.state_mut().app.grid.select_single_for_sheet(&SheetId::new("ds-b"), GridCellCoord::new(2, 0, 0));
    driver.run_settled();
    assert!(widget_enabled(&driver, "inspector.table.exclude_subset")?);
    driver.click_widget_id("inspector.table.exclude_subset")?;
    let (b_after, a_after) = (ds(&driver, "ds-b")?, ds(&driver, "ds-a")?);
    assert!(
        b_after.cell(CellCoord::new(2, 0, 0)).is_some_and(|c| c.excluded)
            && b_after.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| !c.excluded)
            && a_after.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| !c.excluded)
    );
    Ok(())
}

#[test]
fn gap_07_04_open_import_project_mode_dialog_refuses_to_clobber_active_modal() -> TestRes {
    let mut app = ShellFixture::new("Modal Guard")
        .with_column("ds-1", "Data", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])
        .into_app();
    let rs = exec(&mut app, "analysis.run", json!({ "source_sheet_id": "ds-1", "kind": "one_way_anova", "sheet_id": "rs-1", "alpha": 0.05 }))?;
    let rs_id = SheetId::new(rs.payload["sheet_id"].as_str().ok_or("rs_id")?);
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &rs_id) && app.has_open_modal());
    assert!(!app.open_import_project_mode_dialog("table.importPrism", "incoming.prism", false));
    assert!(
        matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { ref result_sheet_id } if *result_sheet_id == rs_id)
            && app.canvas_dialogs.edit_params.draft.is_some()
    );
    Ok(())
}

#[test]
fn gap_07_06_layout_panel_size_drag_value_multi_frame_drag_produces_one_undo_entry() -> TestRes {
    let lay_spec = LayoutSpec { items: vec![live_graph_panel("p0", "g-1", 20.0, 20.0, 200.0, 150.0)], ..Default::default() };
    let app = open_app(
        ShellFixture::new("Drag Undo Coalesce")
            .with_column("ds-1", "Data", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0]), ("B", &[3.0, 4.0])])
            .with_graph("g-1", "G1", "ds-1", None, false)
            .with_layout("lay-1", "Layout 1", lay_spec)
            .with_active_sheet("lay-1"),
        true,
    );
    let mut app = app;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    let start = widget_center(&driver, "inspector.layout.panel.width_pt")?;
    let undo_before = driver.state().app.session().undo_depth();
    driver.dispatch_events(vec![
        Event::PointerMoved(start),
        Event::PointerButton { pos: start, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
    ]);
    for step in 1..=6 {
        driver.dispatch_events(vec![Event::PointerMoved(pos2(start.x + (step as f32) * 8.0, start.y))]);
        assert_eq!(driver.state().app.session().undo_depth(), undo_before, "frame {step} must not push undo");
    }
    let preview_w = ts(&driver).layout.panel_size_draft.as_ref().ok_or("active drag preview draft")?.width_pt;
    assert!(preview_w > 200.0);
    driver.dispatch_events(vec![Event::PointerButton {
        pos: pos2(start.x + 48.0, start.y),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    driver.run_settled();
    assert_eq!(driver.state().app.session().undo_depth(), undo_before + 1);
    let final_w = panel_bounds(&driver.state().app, "lay-1", 0)?.width;
    assert!((final_w - preview_w).abs() < 1e-6 && final_w > 200.0 && ts(&driver).layout.panel_size_draft.is_none());
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    assert!((panel_bounds(&driver.state().app, "lay-1", 0)?.width - 200.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn gap_07_02_cross_sheet_cmd_e_and_row_gutter_exclude_respect_sheet_ownership() -> TestRes {
    let mut app_xy = open_app(
        ShellFixture::new("Cross Sheet Shortcut Exclude")
            .with_xy("xy-a", "XY A", "X", &[1.0, 2.0, 3.0], &[("Y", &[10.0, 20.0, 30.0])])
            .with_xy("xy-b", "XY B", "X", &[5.0, 6.0, 7.0], &[("Y", &[50.0, 60.0, 70.0])])
            .with_active_sheet("xy-b"),
        false,
    );
    let ctrl_e = || UiInputEvent::KeyDown { key: "e".into(), modifiers: KeyModifiers { ctrl: true, ..Default::default() } };
    app_xy.grid.select_single_for_sheet(&SheetId::new("xy-a"), GridCellCoord::new(1, 0, 0));
    assert!(
        !dispatch_ui_event(&mut app_xy, ctrl_e(), ViewportMetrics::default())?.handled
            && data_sheet(&app_xy, "xy-b")?.cell(CellCoord::new(1, 0, 0)).is_some_and(|c| !c.excluded)
    );
    app_xy.grid.select_x_cell_for_sheet(&SheetId::new("xy-a"), 1, 0);
    assert!(
        !dispatch_ui_event(&mut app_xy, ctrl_e(), ViewportMetrics::default())?.handled
            && data_sheet(&app_xy, "xy-b")?.x_or_time_cell(1, 0).is_some_and(|c| !c.excluded)
    );
    app_xy.grid.select_x_cell_for_sheet(&SheetId::new("xy-b"), 1, 0);
    assert!(dispatch_ui_event(&mut app_xy, ctrl_e(), ViewportMetrics::default())?.handled);
    assert!(
        data_sheet(&app_xy, "xy-b")?.x_or_time_cell(1, 0).is_some_and(|c| c.excluded)
            && data_sheet(&app_xy, "xy-a")?.x_or_time_cell(1, 0).is_some_and(|c| !c.excluded)
    );

    let mut app = open_app(
        ShellFixture::new("Row Gutter Split Exclude")
            .with_column("ds-a", "Sheet A", ColumnDesignHint::UnpairedReplicates, &[("A", &[10.0, 20.0, 30.0]), ("B", &[40.0, 50.0, 60.0])])
            .with_column("ds-b", "Sheet B", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0, 3.0, 4.0]), ("B", &[5.0, 6.0, 7.0, 8.0])])
            .with_active_sheet("ds-b"),
        false,
    );
    (app.split.enabled, app.split.primary_sheet_id, app.split.secondary_sheet_id) = (true, Some(SheetId::new("ds-a")), Some(SheetId::new("ds-b")));
    app.grid.select_single_for_sheet(&SheetId::new("ds-a"), GridCellCoord::new(0, 1, 0));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut st = ShellTestState::new(app).with_commit_all().with_sync_raster();
    st.views.center_stage.focused_split_pane = SplitPaneSlot::Secondary;
    let mut driver = make_shell_driver_with_state(st, ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    let row3_pos = widget_center(&driver, "grid.row_num.3")?;
    driver.click_at_button(row3_pos, PointerButton::Secondary, KeyModifiers::default())?;
    driver.click_widget_id("grid.ctx.exclude")?;
    let (b_after, a_after) = (ds(&driver, "ds-b")?, ds(&driver, "ds-a")?);
    assert!(
        b_after.cell(CellCoord::new(3, 0, 0)).is_some_and(|c| c.excluded)
            && b_after.cell(CellCoord::new(0, 1, 0)).is_some_and(|c| !c.excluded)
            && a_after.cell(CellCoord::new(0, 1, 0)).is_some_and(|c| !c.excluded)
    );
    Ok(())
}

#[test]
fn r0_36_rebound_exclude_shortcut_respects_text_focus_and_falls_through_on_non_data_sheet() -> TestRes {
    let mut app = open_app(
        ShellFixture::new("Exclude Shortcut Focus")
            .with_xy("xy-1", "Dose", "X", &[1.0, 2.0, 3.0], &[("Y", &[2.0, 4.0, 6.0])])
            .with_graph("g-1", "G1", "xy-1", None, false)
            .with_active_sheet("xy-1"),
        false,
    );
    app.shortcuts.set_shortcut("table.excludeCells", "Cmd+Alt+Shift+E")?;
    let cmd_shift_e =
        || UiInputEvent::KeyDown { key: "e".into(), modifiers: KeyModifiers { meta: true, alt: true, shift: true, ..Default::default() } };
    let y_excl = |a: &UiApp| a.document().data_sheet(&SheetId::new("xy-1")).and_then(|s| s.cell(CellCoord::new(1, 0, 0))).map(|c| c.excluded);
    app.grid.select_single_for_sheet(&SheetId::new("xy-1"), GridCellCoord::new(1, 0, 0));
    app.focus_widget_id = Some(String::from("info.notes"));
    let _ = dispatch_ui_event(&mut app, cmd_shift_e(), ViewportMetrics::default())?;
    assert_eq!(y_excl(&app), Some(false));
    app.focus_widget_id = None;
    assert!(dispatch_ui_event(&mut app, cmd_shift_e(), ViewportMetrics::default())?.handled && y_excl(&app) == Some(true));
    app.shortcuts.set_shortcut("table.excludeCells", "Ctrl+J")?;
    app.shortcuts.set_shortcut("ui.rulers.toggle", "Cmd+J")?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "g-1" }))?;
    let out = dispatch_ui_event(
        &mut app,
        UiInputEvent::KeyDown { key: "j".into(), modifiers: KeyModifiers { ctrl: true, ..Default::default() } },
        ViewportMetrics::default(),
    )?;
    assert!(out.handled && out.command_id.as_deref() == Some("ui.rulers.toggle"));
    Ok(())
}

#[test]
fn r0_36_export_all_batch_error_and_log10_minor_ticks_off() -> TestRes {
    let mut app = open_app(
        ShellFixture::new("R0.36 Followups")
            .with_xy("xy-1", "Dose", "X", &[1.0, 10.0, 100.0], &[("Y", &[1.0, 10.0, 100.0])])
            .with_graph("g-1", "G1", "xy-1", None, false)
            .with_active_sheet("xy-1"),
        false,
    );
    exec(&mut app, "graph.setAxes", json!({ "sheet_id": "g-1", "y_axis": { "scale": "log10" } }))?;
    let seg_default = &graph_sheet(&app, "g-1")?.spec.y_axis.segments[0];
    assert!(seg_default.minor_ticks_per_interval == 0 && seg_default.auto_log_minor_ticks);
    exec(&mut app, "graph.setAxes", json!({ "sheet_id": "g-1", "y_axis": { "scale": "log10", "minor_ticks_per_interval": 0 } }))?;
    let seg_off = &graph_sheet(&app, "g-1")?.spec.y_axis.segments[0];
    assert!(seg_off.minor_ticks_per_interval == 0 && !seg_off.auto_log_minor_ticks);
    let mut intents = PendingUiIntents::new();
    intents.push_ui("ui.export.allTablesCsv", json!({ "delimiter": ",", "decimal_separator": "." }));
    let batch = intents.commit_all_if_settled(&mut app, false);
    assert!(batch.first_error().is_some() && app.canvas_dialogs.status_banner.as_deref().is_some_and(|s| s.contains("ui.export.allTablesCsv")));
    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    assert!(full_widget_label(&driver, "status.banner_notice")?.contains("ui.export.allTablesCsv"));
    driver.click_widget_id("status.banner_notice")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.status_banner.is_none() && !has_widget(&driver, "status.banner_notice"));
    Ok(())
}

#[test]
fn failed_nonlinear_fit_closes_parameters_modal_and_supports_highlight_and_copy() -> TestRes {
    let mut app = open_app(
        ShellFixture::new("NonBlocking Failed Fit UI")
            .with_xy("xy-osc", "Oscillating", "X", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[("Y", &[100.0, 1.0, 99.0, 2.0, 98.0, 3.0])])
            .with_active_sheet("xy-osc"),
        false,
    );
    exec_batch(
        &mut app,
        &[
            ("analysis.run", json!({ "sheet_id": "res_1", "source_sheet_id": "xy-osc", "kind": "straight_line" })),
            ("sheet.select", json!({ "sheet_id": "res_1" })),
        ],
    )?;
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &SheetId::new("res_1")));
    if let Some(draft) = app.canvas_dialogs.edit_params.draft.as_mut()
        && let AnalysisKind::NonlinearRegression(nl) = &mut draft.kind
    {
        (nl.equation_id, nl.max_iters) = ("log_agonist_vs_response_4pl".into(), 1);
    }
    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    let res_sheet = driver.state().app.document().result_sheet(&SheetId::new("res_1")).ok_or("res_1")?;
    assert!(matches!(res_sheet.status, ResultStatus::Failed { code: ErrorCode::SolverFailed, .. }));
    assert!(driver.state().app.canvas_dialogs.status_banner.as_deref().is_some_and(|s| s.contains("analysis `res_1` failed (solver_failed):")));
    assert!(has_widget(&driver, "result.failed.copy"));
    let notice = driver
        .frame_meta()
        .find_by_widget_id("result.failed_banner")
        .or_else(|| driver.frame_meta().find_by_widget_id("result.failed.message"))
        .ok_or("expected failed notice")?
        .clone();
    let start = pos2(notice.clipped_rect.left() + 1.0, notice.clipped_rect.center().y);
    let end = pos2((notice.clipped_rect.left() + 140.0).min(notice.clipped_rect.right() - 2.0), notice.clipped_rect.center().y);
    driver.clear_last_copied_text();
    driver.drag(start, end)?;
    assert!(has_label_text_selection(driver.ctx()));
    driver.dispatch_events(vec![Event::Copy]);
    let copied_sel = driver.last_copied_text().map(str::to_owned);
    assert!(copied_sel.as_deref().is_some_and(|t| !t.is_empty() && t.contains("Analysis")), "unexpected copied selection: {copied_sel:?}");
    driver.clear_last_copied_text();
    driver.click_widget_id("result.failed.copy")?;
    assert!(driver.last_copied_text().is_some_and(|t| t.contains("Analysis failed (solver_failed):")));
    Ok(())
}

#[test]
fn partial_failed_multi_curve_fit_shows_diagnostic_banner_and_graph_notice() -> TestRes {
    let xs = [0.0_f64, 1.0, 2.0, 4.0, 8.0, 12.0];
    let mut xy = XyTable::new(SubcolumnMode::Single, 3, xs.len()).map_err(|e| e.to_string())?;
    for (i, t) in ["GoodA", "TooFew", "GoodB"].iter().enumerate() {
        xy.data_sets[i].title = (*t).to_owned();
    }
    for (r, &x) in xs.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).map_err(|e| e.to_string())?;
        xy.data_sets[0].cells[r][0] = Cell::number(10.0 + 90.0 * (-0.35 * x).exp());
        if r < 2 {
            xy.data_sets[1].cells[r][0] = Cell::number(40.0 - 5.0 * x);
        }
        xy.data_sets[2].cells[r][0] = Cell::number(15.0 + 80.0 * (-0.25 * x).exp());
    }
    let mut app = open_app(
        ShellFixture::new("Partial Convergence UI")
            .with_data_sheet(DataSheet::new(SheetId::new("xy-3"), "ThreeCurves", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?)
            .with_active_sheet("xy-3"),
        false,
    );
    exec_batch(
        &mut app,
        &[
            ("analysis.run", json!({ "sheet_id": "res_3", "source_sheet_id": "xy-3", "kind": "one_phase_decay", "profile_likelihood_ci": false })),
            ("graph.create", json!({ "sheet_id": "g_3", "data_sheet_id": "xy-3" })),
            ("graph.setSpec", json!({ "sheet_id": "g_3", "spec": { "canvas_size_pt": { "width": 360.0, "height": 260.0 } } })),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "g_3", "result_sheet_id": "res_3", "all_series": true })),
            ("sheet.select", json!({ "sheet_id": "res_3" })),
        ],
    )?;
    let res_sheet = app.document().result_sheet(&SheetId::new("res_3")).ok_or("res_3")?;
    assert_eq!(res_sheet.status, ResultStatus::UpToDate);
    let banner = AssumptionDiagnosticBanner::from_result_localized(res_sheet, "en").ok_or("missing AssumptionDiagnosticBanner")?;
    assert!(banner.summary.contains("Did not converge in 1 of 3 datasets (TooFew)"));
    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    assert!(!has_widget(&driver, "result.failed_banner"));
    assert!(full_widget_label(&driver, "result.diagnostic_banner")?.contains("Did not converge in 1 of 3 datasets (TooFew)"));
    select_sheet(&mut driver, "g_3")?;
    assert!(full_widget_label(&driver, "canvas.clipping_banner")?.contains("1 fitted curve did not converge"));
    Ok(())
}

// ---------------------------------------------------------------------------
// 5. Layout Panel Picker, Theme Submenus & Factor Titles (from r10_27_layout_theme_paths)
// ---------------------------------------------------------------------------

#[test]
fn gwf15_layout_add_graph_panel_studio_ctx_corner_resize_and_zorder() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "col-1", "title": "Cohort Data", "kind": "column", "cols": 2, "rows": 4 }))?;
    for (r, v) in [12.0, 15.0, 18.0, 21.0].into_iter().enumerate() {
        exec(&mut app, "table.setCell", json!({ "sheet_id": "col-1", "row": r, "col": 0, "value": v }))?;
        exec(&mut app, "table.setCell", json!({ "sheet_id": "col-1", "row": r, "col": 1, "value": v + 4.0 }))?;
    }
    exec_batch(
        &mut app,
        &[
            ("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "col-1", "title": "Dose Graph", "kind": "column" })),
            ("graph.create", json!({ "sheet_id": "g-2", "data_sheet_id": "col-1", "title": "Summary Graph", "kind": "column" })),
            ("layout.create", json!({ "sheet_id": "lay-1", "title": "Figure Layout" })),
            ("sheet.select", json!({ "sheet_id": "lay-1" })),
        ],
    )?;
    app.egui_views.trailing_collapsed_rail = false;
    let mut driver = make_sync_driver(app, 1440.0, 820.0);
    assert_eq!(active_sheet_str(&driver.state().app), Some("lay-1"));
    crate::helpers::scroll_inspector_to(&mut driver, "studio.layout.add_panel.0")?;
    assert_eq!(
        driver.frame_meta().find_by_widget_id("studio.layout.add_panel.0").ok_or("missing studio.layout.add_panel.0")?.command_id.as_deref(),
        Some("layout.addPanel")
    );
    assert_widgets(&driver, &["studio.layout.add_panel.1"])?;
    driver.click_widget_id("studio.layout.add_panel.0")?;
    let (idx0, b0) = layout_panel_bounds_by_graph(&driver.state().app, "lay-1", "g-1")?;
    assert_eq!(idx0, 0);
    let (vp_rect, p0_rect) = (widget_rect(&driver, "canvas.viewport")?, widget_rect(&driver, "canvas.layout_panel.0")?);
    let cand = pos2(vp_rect.right() - 60.0, vp_rect.top() + 60.0);
    let empty_pos = if !p0_rect.contains(cand) { cand } else { pos2(vp_rect.right() - 60.0, vp_rect.bottom() - 60.0) };
    driver.click_at_button(empty_pos, PointerButton::Secondary, KeyModifiers::default())?;
    assert_eq!(driver.frame_meta().find_by_widget_id("canvas.layout_ctx.add_panel.1").ok_or("missing ctx add_panel.1")?.z_layer, ZLayer::ContextMenu);
    driver.click_widget_id("canvas.layout_ctx.add_panel.1")?;
    assert_eq!(layout_panel_bounds_by_graph(&driver.state().app, "lay-1", "g-2")?.0, 1);
    driver.click_widget_id("canvas.layout_panel.0")?;
    assert_eq!(driver.state().views.canvas_view.selected_panel_index, Some(0));
    let se_entry = driver.frame_meta().find_by_widget_id("canvas.layout_panel.0.resize_se").ok_or("missing resize_se")?.clone();
    assert_eq!(se_entry.z_layer, ZLayer::FloatingOverlay);
    let se_pos = se_entry.clipped_rect.center();
    driver.drag(se_pos, se_pos + vec2(42.0, 28.0))?;
    let (_, b1) = layout_panel_bounds_by_graph(&driver.state().app, "lay-1", "g-1")?;
    assert!((b1.x - b0.x).abs() < 1e-6 && (b1.y - b0.y).abs() < 1e-6 && b1.width > b0.width + 5.0 && b1.height > b0.height + 5.0);
    assert!(((b1.width * 10.0).round() - b1.width * 10.0).abs() < 1e-6 && ((b1.height * 10.0).round() - b1.height * 10.0).abs() < 1e-6);
    let se_pos_2 = widget_center(&driver, "canvas.layout_panel.0.resize_se")?;
    driver.drag(se_pos_2, se_pos_2 - vec2(1200.0, 1200.0))?;
    let (_, b_min) = layout_panel_bounds_by_graph(&driver.state().app, "lay-1", "g-1")?;
    assert!(b_min.width >= 16.0 && b_min.height >= 16.0, "got ({}, {})", b_min.width, b_min.height);
    driver.click_widget_id("canvas.layout_panel.0")?;
    crate::helpers::scroll_inspector_to(&mut driver, "inspector.layout.zorder.front")?;
    driver.click_widget_id("inspector.layout.zorder.front")?;
    assert_eq!(layout_panel_bounds_by_graph(&driver.state().app, "lay-1", "g-1")?.0, 1);
    let p1_center = widget_center(&driver, "canvas.layout_panel.1")?;
    driver.click_at_button(p1_center, PointerButton::Secondary, KeyModifiers::default())?;
    assert_widgets(&driver, &["canvas.layout_ctx.back"])?;
    driver.click_widget_id("canvas.layout_ctx.back")?;
    assert_eq!(layout_panel_bounds_by_graph(&driver.state().app, "lay-1", "g-1")?.0, 0);
    assert_clean_frame(&driver, "gwf15_layout_panels")
}

#[test]
fn gwf16_theme_submenu_popup_ids_and_edit_preferences_menu() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "col-1", "title": "Theme Data", "kind": "column", "cols": 2, "rows": 3 }))?;
    let mut driver = make_sync_driver(app, 1440.0, 820.0);
    assert_eq!(driver.state().app.theme.mode, UiThemeMode::Light);
    driver.click_widget_id("menu.view")?;
    driver.hover_at(widget_center(&driver, "menu.ui.theme.set")?)?;
    for (wid, active) in [
        ("popup.menu.ui.theme.set.opt.light", true),
        ("popup.menu.ui.theme.set.opt.dark", false),
        ("popup.menu.ui.theme.set.opt.high_contrast", false),
    ] {
        assert_eq!(widget_value(&driver, wid)?, Some(json!(active)));
    }
    driver.hover_at(widget_center(&driver, "menu.ui.previewFilter.set")?)?;
    assert_widgets(&driver, &["popup.menu.ui.previewFilter.set.opt.normal", "popup.menu.ui.previewFilter.set.opt.deuteranopia"])?;
    for (opt, mode, reopen_view) in [
        ("popup.menu.ui.theme.set.opt.dark", UiThemeMode::Dark, false),
        ("popup.menu.ui.theme.set.opt.high_contrast", UiThemeMode::HighContrast, true),
    ] {
        if reopen_view {
            driver.click_widget_id("menu.view")?;
        }
        driver.hover_at(widget_center(&driver, "menu.ui.theme.set")?)?;
        driver.click_widget_id(opt)?;
        assert_eq!(driver.state().app.theme.mode, mode);
        let tokens = Tokens::from_theme_spec(&driver.state().app.theme, &driver.state().app.locale);
        driver.set_tokens(tokens);
    }
    driver.click_widget_id("menu.edit")?;
    let prefs = driver.frame_meta().find_by_widget_id("menu.app.preferences").ok_or("missing menu.app.preferences")?;
    assert!(prefs.enabled && prefs.command_id.as_deref() == Some("app.preferences"));
    driver.click_widget_id("menu.app.preferences")?;
    assert!(driver.state().app.egui_views.app_modals.preferences_open);
    assert_clean_frame(&driver, "gwf16_theme_and_preferences_open")?;
    driver.click_widget_id("modal.cancel")?;
    assert!(!driver.state().app.egui_views.app_modals.preferences_open);
    assert_clean_frame(&driver, "gwf16_after_close")
}

#[test]
fn factor_titles_inline_edit_grouped_and_contingency() -> TestRes {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "grp-1", "title": "Grouped Factors", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 }),
            ),
            ("table.setTitles", json!({ "sheet_id": "grp-1", "row_factor_title": "Dose", "column_factor_title": "Treatment" })),
            ("sheet.createData", json!({ "sheet_id": "ctg-1", "title": "Contingency Factors", "kind": "contingency", "cols": 2, "rows": 2 })),
            ("table.setTitles", json!({ "sheet_id": "ctg-1", "row_factor_title": "Exposure", "column_factor_title": "" })),
            ("sheet.select", json!({ "sheet_id": "grp-1" })),
        ],
    )?;
    let mut driver = make_sync_driver(app, 1440.0, 820.0);
    assert_eq!(widget_label(&driver, "grid.row_titles.band")?, "Dose");
    dbl_click_widget(&mut driver, "grid.row_titles.band")?;
    assert_eq!(driver.frame_meta().find_by_widget_id("grid.row_titles.band").ok_or("editor meta")?.role, "textbox");
    driver.type_text(" Ignored")?;
    driver.press_key("Escape", KeyModifiers::default())?;
    if let TableArchetype::Grouped(g) = &ds(&driver, "grp-1")?.archetype {
        assert_eq!(g.row_factor_title, "Dose");
    }
    inline_edit_widget(&mut driver, "grid.row_titles.band", "Timepoint", "Enter")?;
    assert!(!has_widget(&driver, "grid.col_super.0"));
    inline_edit_widget(&mut driver, "grid.col_title.0", "Genotype A", "Enter")?;
    if let TableArchetype::Grouped(g) = &ds(&driver, "grp-1")?.archetype {
        assert_eq!((g.row_factor_title.as_str(), g.data_sets[0].title.as_str()), ("Timepoint", "Genotype A"));
    }
    assert_eq!(
        (widget_label(&driver, "grid.row_titles.band")?, widget_label(&driver, "grid.col_title.0")?),
        ("Timepoint".into(), "Genotype A".into())
    );
    driver.click_widget_id("nav.sheet.ctg-1")?;
    inline_edit_widget(&mut driver, "grid.col_title.0", "Outcome A", "Enter")?;
    inline_edit_widget(&mut driver, "grid.row_titles.band", "Cohort", "Enter")?;
    if let TableArchetype::Contingency(c) = &ds(&driver, "ctg-1")?.archetype {
        assert_eq!((c.data_sets[0].title.as_str(), c.row_factor_title.as_str()), ("Outcome A", "Cohort"));
    }
    assert_eq!((widget_label(&driver, "grid.col_title.0")?, widget_label(&driver, "grid.row_titles.band")?), ("Outcome A".into(), "Cohort".into()));
    assert_clean_frame(&driver, "factor_titles_inline_edit")
}

// ---------------------------------------------------------------------------
// 6. Format Graph & Graph Inspector Controls (from r13_10_format_graph_controls)
// ---------------------------------------------------------------------------

fn seed_r13_10_document() -> Result<UiApp, String> {
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4).map_err(|e| e.to_string())?;
    (xy.data_sets[0].title, xy.data_sets[1].title) = ("Arm A".into(), "Arm B".into());
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r] = vec![Cell::number(5.0 + r as f64 * 2.0), Cell::number(5.4 + r as f64 * 2.2)];
        xy.data_sets[1].cells[r] = vec![Cell::number(100.0 + r as f64 * 40.0), Cell::number(108.0 + r as f64 * 42.0)];
    }
    let mut app = open_app(
        ShellFixture::new("R13.10 Format Graph Controls")
            .with_grouped("grp-1", "Grouped Assay", SubcolumnMode::RawReplicates(2), &["Vehicle", "Treated"], &["Low Dose", "High Dose"], |grp| {
                for g in 0..2 {
                    for r in 0..2 {
                        for sub in 0..2 {
                            grp.data_sets[g].cells[r][sub] = Cell::number(10.0 + (g * 5 + r * 3 + sub) as f64);
                        }
                    }
                }
            })
            .with_column(
                "col-1",
                "Column Bars",
                ColumnDesignHint::UnpairedReplicates,
                &[("Control", &[12.0, 13.0, 11.5]), ("Treatment", &[18.0, 19.5, 17.0])],
            )
            .with_data_sheet(DataSheet::new("xy-1", "Dual Axis Kinetics", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?)
            .with_multiple_variables("mv-1", "Cohort MV", &[("V1", VariableRole::Continuous), ("V2", VariableRole::Categorical)], 3, |mv| {
                for v in &mut mv.variables {
                    v.role_inferred = false;
                }
            }),
        false,
    );
    let scatter_gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle::default()),
        line: None,
        area_fill: None,
        replicate_lines: ReplicateLineMode::SummaryCenter,
    };
    exec_batch(
        &mut app,
        &[
            ("graph.create", json!({ "sheet_id": "g-grp", "data_sheet_id": "grp-1", "kind": "grouped", "title": "Grouped Graph" })),
            ("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "col-1", "kind": "column", "title": "Column Bars" })),
            ("graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-1", "kind": "xy", "title": "Dual Axis XY" })),
            ("graph.create", json!({ "sheet_id": "g-forest", "data_sheet_id": "mv-1", "kind": "forest", "title": "Forest Plot" })),
            ("graph.setSeries", json!({ "sheet_id": "g-col", "all_series": true, "gdo": bar_gdo() })),
            ("graph.setSeries", json!({ "sheet_id": "g-xy", "all_series": true, "gdo": scatter_gdo })),
        ],
    )?;
    app.sync_views();
    Ok(app)
}

#[test]
fn gwf01_orientation_in_format_graph_and_graph_inspector() -> TestRes {
    let mut drv = make_sync_driver(seed_r13_10_document()?, 1280.0, 800.0);
    let gid = SheetId::new("g-grp");
    open_graph_inspector_human(&mut drv, &gid, "data")?;
    scroll_inspector_for_studio_test(&mut drv, "inspector.graph.orientation.horizontal")?;
    drv.click_widget_id("inspector.graph.orientation.horizontal")?;
    assert!(drv.state().last_intent_error.is_none() && gs(&drv, "g-grp")?.spec.orientation == CartesianOrientation::Horizontal);
    assert_widgets(&drv, &["inspector.graph.orientation.horizontal", "inspector.graph.orientation.vertical"])?;
    drv.click_widget_id("inspector.graph.orientation.vertical")?;
    assert_eq!(gs(&drv, "g-grp")?.spec.orientation, CartesianOrientation::Vertical);
    Ok(())
}

#[test]
fn gwf02_show_symbols_replicate_lines_and_retopologize_preserve() -> TestRes {
    let mut drv = make_sync_driver(seed_r13_10_document()?, 1280.0, 800.0);
    open_graph_inspector_human(&mut drv, &SheetId::new("g-xy"), "data")?;
    ensure_inspector_advanced(&mut drv, "data")?;
    scroll_inspector_for_studio_test(&mut drv, "inspector.graph.replicate_lines.individual_trajectories")?;
    assert_widgets(
        &drv,
        &[
            "inspector.graph.show_symbols",
            "inspector.graph.replicate_lines.summary_center",
            "inspector.graph.replicate_lines.individual_trajectories",
        ],
    )?;
    click_all_inspector(&mut drv, &["inspector.graph.show_symbols", "inspector.graph.replicate_lines.individual_trajectories"])?;
    let assert_scatter = |app: &UiApp, expect_marker: bool| -> TestRes {
        match &graph_sheet(app, "g-xy")?.spec.series[0].gdo {
            GraphicalDataObject::ScatterAndLine { marker, replicate_lines, .. } => {
                assert_eq!((marker.is_some(), *replicate_lines), (expect_marker, ReplicateLineMode::IndividualReplicateTrajectories));
                Ok(())
            }
            other => Err(format!("expected ScatterAndLine, got {other:?}")),
        }
    };
    assert_scatter(&drv.state().app, false)?;
    click_studio_inspector(&mut drv, "inspector.graph.show_symbols")?;
    assert_scatter(&drv.state().app, true)?;
    click_studio_inspector(&mut drv, "inspector.graph.shape.Square")?;
    assert_scatter(&drv.state().app, true)
}

#[test]
fn gwf17_series_select_right_y2_and_horizontal_nudge() -> TestRes {
    let mut drv = make_sync_driver(seed_r13_10_document()?, 1280.0, 800.0);
    open_graph_inspector_human(&mut drv, &SheetId::new("g-xy"), "data")?;
    ensure_inspector_advanced(&mut drv, "data")?;
    scroll_inspector_for_studio_test(&mut drv, "inspector.graph.series_offset_x")?;
    assert_widgets(&drv, &["inspector.graph.series_axis.left_y", "inspector.graph.series_axis.right_y2", "inspector.graph.series_offset_x"])?;
    click_all_inspector(&mut drv, &["inspector.graph.series.1", "inspector.graph.series_axis.right_y2"])?;
    assert_eq!(ts(&drv).graph_series_index, 1);
    scroll_inspector_for_studio_test(&mut drv, "inspector.graph.series_offset_x")?;
    set_scrub_field(&mut drv, "inspector.graph.series_offset_x", 24.0, "0.25")?;
    let g = gs(&drv, "g-xy")?;
    assert!(!g.spec.series[0].bind_to_right_y2 && g.spec.series[1].bind_to_right_y2 && (g.spec.series[1].offset.x_data - 0.25).abs() < 1e-6);
    Ok(())
}

#[test]
fn wf64_bar_border_apply_globally_and_wf63_forest_pooled_diamond() -> TestRes {
    let mut drv = make_sync_driver(seed_r13_10_document()?, 1280.0, 800.0);
    open_graph_inspector_human(&mut drv, &SheetId::new("g-col"), "data")?;
    ensure_inspector_advanced(&mut drv, "data")?;
    scroll_inspector_for_studio_test(&mut drv, "inspector.graph.bar_border_width_pt")?;
    assert_widgets(&drv, &["inspector.graph.bar_border_width_pt"])?;
    click_studio_inspector(&mut drv, "inspector.graph.apply_all")?;
    scroll_inspector_for_studio_test(&mut drv, "inspector.graph.bar_border_width_pt")?;
    set_scrub_field(&mut drv, "inspector.graph.bar_border_width_pt", 56.0, "0.5")?;
    for (idx, s) in gs(&drv, "g-col")?.spec.series.iter().enumerate() {
        match s.gdo {
            GraphicalDataObject::BarWithReplicates { border_width_pt, .. } => assert!((border_width_pt - 0.5).abs() < 1e-6, "series {idx}"),
            ref other => return Err(format!("expected BarWithReplicates on series {idx}, got {other:?}")),
        }
    }
    let gs_f = gs(&drv, "g-forest")?;
    assert_eq!(gs_f.spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot));
    let initial_pooled = gs_f.spec.forest_show_pooled_diamond;
    open_graph_inspector_human(&mut drv, &SheetId::new("g-forest"), "data")?;
    ensure_inspector_advanced(&mut drv, "data")?;
    click_studio_inspector(&mut drv, "inspector.graph.forest_show_pooled_diamond")?;
    assert_eq!(gs(&drv, "g-forest")?.spec.forest_show_pooled_diamond, !initial_pooled);
    Ok(())
}

#[test]
fn studio_regression_overlay_filters_by_source_and_dataset_compatibility() -> TestRes {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-a", "title": "Table A", "kind": "xy", "cols": 2, "rows": 4, "auto_graph": false })),
            ("table.setXCells", json!({ "sheet_id": "xy-a", "values": [1.0, 2.0, 3.0, 4.0] })),
            ("table.setCells", json!({ "sheet_id": "xy-a", "rows": [[2.0, 10.0], [4.0, 20.0], [6.0, 30.0], [8.0, 40.0]] })),
            ("sheet.createData", json!({ "sheet_id": "xy-b", "title": "Table B", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false })),
            ("table.setXCells", json!({ "sheet_id": "xy-b", "values": [1.0, 2.0, 3.0, 4.0] })),
            ("table.setCells", json!({ "sheet_id": "xy-b", "rows": [[5.0], [10.0], [15.0], [20.0]] })),
            ("graph.create", json!({ "sheet_id": "g-a", "data_sheet_id": "xy-a", "title": "Graph A" })),
            (
                "analysis.run",
                json!({ "sheet_id": "rs-a-ds1", "title": "Fit A DS1", "source_sheet_id": "xy-a", "kind": "linear_regression", "selected_data_sets": [1] }),
            ),
            (
                "analysis.run",
                json!({ "sheet_id": "rs-b-ds0", "title": "Fit B DS0", "source_sheet_id": "xy-b", "kind": "linear_regression", "selected_data_sets": [0] }),
            ),
        ],
    )?;
    // Also add a series from xy-b onto g-a to test multi-source selection behavior.
    edit_doc(&mut app, |doc| {
        let gs = doc.graph_sheet_mut(&SheetId::new("g-a")).ok_or("missing g-a")?;
        let mut s_b = gs.spec.series[0].clone();
        s_b.source_sheet_id = SheetId::new("xy-b");
        s_b.data_set_index = 0;
        gs.spec.series.push(s_b);
        Ok(())
    })?;
    let mut drv = make_sync_commit_driver(app, 1280.0, 800.0);
    open_graph_inspector_human(&mut drv, &SheetId::new("g-a"), "data")?;
    ensure_inspector_advanced(&mut drv, "data")?;

    // Series 0 (xy-a, dataset 0): neither rs-a-ds1 (dataset 1) nor rs-b-ds0 (xy-b) is compatible.
    assert!(drv.frame_meta().find_by_widget_id("inspector.graph.overlay.attach.0").is_none(), "Series 0 (xy-a ds 0) must not show incompatible fits");

    // Series 1 (xy-a, dataset 1): ONLY rs-a-ds1 is shown, and clicking attaches it.
    click_studio_inspector(&mut drv, "inspector.graph.series.1")?;
    let chip_ds1 =
        drv.frame_meta().find_by_widget_id("inspector.graph.overlay.attach.0").ok_or("expected compatible Fit A DS1 chip on series 1")?.clone();
    assert_eq!(chip_ds1.label, "Fit A DS1");
    assert!(drv.frame_meta().find_by_widget_id("inspector.graph.overlay.attach.1").is_none());
    click_studio_inspector(&mut drv, "inspector.graph.overlay.attach.0")?;
    assert_eq!(gs(&drv, "g-a")?.spec.series[1].regression_overlay.as_ref().map(|o| o.result_sheet_id.as_str()), Some("rs-a-ds1"));

    // Series 2 (xy-b, dataset 0): ONLY rs-b-ds0 is shown (not rs-a-ds1), and not marked selected.
    click_studio_inspector(&mut drv, "inspector.graph.series.2")?;
    let chip_b =
        drv.frame_meta().find_by_widget_id("inspector.graph.overlay.attach.0").ok_or("expected compatible Fit B DS0 chip on series 2")?.clone();
    assert_eq!(chip_b.label, "Fit B DS0");
    assert_eq!(chip_b.value, Some(json!({ "selected": false })));
    assert!(drv.frame_meta().find_by_widget_id("inspector.graph.overlay.attach.1").is_none());
    Ok(())
}

#[test]
fn r27_8_pick_one_reclick_noop_and_no_undo_step() -> TestRes {
    // 1. XY Graph: re-clicking selected Series Display, Palette card, and Axis Scale sends no engine command.
    let mut app = seed_r10_40_inspector_app()?;
    exec(
        &mut app,
        "graph.setSeries",
        json!({
            "sheet_id": "g-xy-40",
            "series_index": 0,
            "marker": {
                "shape": "Square",
                "size_pt": 11.0,
                "fill_mode": "Open",
                "stroke_color": [20, 40, 200, 255],
                "fill_color": [255, 255, 255, 255],
                "stroke_width_pt": 1.5
            }
        }),
    )?;
    let mut drv = make_sync_commit_driver(app, 1440.0, 960.0);
    open_graph_inspector_human(&mut drv, &SheetId::new("g-xy-40"), "data")?;
    ensure_inspector_advanced(&mut drv, "data")?;

    let seq_before = drv.state().app.mutation_seq();
    let gdo_before = gs(&drv, "g-xy-40")?.spec.series[0].gdo.clone();
    click_studio_inspector(&mut drv, "inspector.graph.series_gdo.scatter_line")?;
    assert_eq!(drv.state().app.mutation_seq(), seq_before, "re-clicking selected Scatter / Line must be a no-op");
    assert_eq!(gs(&drv, "g-xy-40")?.spec.series[0].gdo, gdo_before);

    click_all_inspector(&mut drv, &["inspector.graph.palette", "inspector.graph.palette.OkabeIto"])?;
    assert_eq!(drv.state().app.mutation_seq(), seq_before, "re-clicking active palette card must not overwrite custom series colors");
    assert_eq!(gs(&drv, "g-xy-40")?.spec.series[0].gdo, gdo_before);

    drv.click_widget_id("inspector.graph.tab.axes")?;
    click_studio_inspector(&mut drv, "inspector.graph.scale.Linear")?;
    assert_eq!(drv.state().app.mutation_seq(), seq_before, "re-clicking active axis scale must be a no-op");

    // 2. Layout Composer: re-clicking active 2x2 grid card does not move manually positioned panel; Reflow does.
    let mut lay_app = UiApp::new();
    exec_batch(
        &mut lay_app,
        &[
            ("sheet.createData", json!({ "sheet_id": "d-lay", "title": "Data", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })),
            ("table.setCells", json!({ "sheet_id": "d-lay", "rows": [[1.0, 2.0], [3.0, 4.0], [5.0, 6.0]] })),
            ("graph.create", json!({ "sheet_id": "g-lay", "data_sheet_id": "d-lay", "title": "Graph" })),
            ("layout.create", json!({ "sheet_id": "lay-1", "title": "Layout" })),
            ("layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-lay" })),
            ("layout.setSpec", json!({ "sheet_id": "lay-1", "grid_template": [2, 2] })),
            ("sheet.select", json!({ "sheet_id": "lay-1" })),
        ],
    )?;
    edit_doc(&mut lay_app, |doc| {
        let ls = doc.layout_sheet_mut(&SheetId::new("lay-1")).ok_or("missing lay-1")?;
        if let Some(curvebook_doc::LayoutItem::LiveGraph { bounds_pt, .. }) = ls.spec.items.first_mut() {
            bounds_pt.x = 123.0;
            bounds_pt.y = 77.0;
        }
        Ok(())
    })?;
    lay_app.egui_views.trailing_collapsed_rail = false;
    let mut lay_drv = make_sync_commit_driver(lay_app, 1440.0, 960.0);
    let lay_seq = lay_drv.state().app.mutation_seq();
    click_studio_inspector(&mut lay_drv, "inspector.layout.grid.2x2")?;
    assert_eq!(lay_drv.state().app.mutation_seq(), lay_seq, "re-clicking active 2x2 grid card must be a no-op");
    let bounds_after_reclick = match lay_drv.state().app.document().layout_sheet(&SheetId::new("lay-1")).ok_or("missing lay-1")?.spec.items.first() {
        Some(curvebook_doc::LayoutItem::LiveGraph { bounds_pt, .. }) => *bounds_pt,
        other => return Err(format!("unexpected layout item: {other:?}")),
    };
    assert!((bounds_after_reclick.x - 123.0).abs() < 1e-6 && (bounds_after_reclick.y - 77.0).abs() < 1e-6);

    click_studio_inspector(&mut lay_drv, "inspector.layout.grid.reflow")?;
    assert!(lay_drv.state().app.mutation_seq() > lay_seq, "explicit Reflow button must arrange panels into the active grid");

    // 3. Multiple Variables Formula Studio: re-clicking active variable chip preserves unsaved formula draft.
    let mut mv_app = UiApp::new();
    mv_app.egui_views.trailing_collapsed_rail = false;
    exec_batch(
        &mut mv_app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "mv-1", "title": "MV", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false }),
            ),
            ("sheet.select", json!({ "sheet_id": "mv-1" })),
        ],
    )?;
    let mut mv_drv = make_sync_commit_driver(mv_app, 1440.0, 960.0);
    set_studio_textbox_commit(&mut mv_drv, "inspector.mv.formula_input", "= [Var 1] * 3")?;
    let mv_seq = mv_drv.state().app.mutation_seq();
    click_studio_inspector(&mut mv_drv, "inspector.mv.col.0")?;
    assert_eq!(mv_drv.state().app.mutation_seq(), mv_seq);
    assert_eq!(mv_drv.state().app.egui_views.trailing_studio.mv.formula_draft, "= [Var 1] * 3");
    Ok(())
}

#[test]
fn r27_8_on_off_controls_toggle_off_and_round_trip() -> TestRes {
    // 1. Auto bar width and Auto axis range turn off cleanly and round-trip back to Auto on two clicks.
    let app = seed_r10_40_inspector_app()?;
    let mut drv = make_sync_commit_driver(app, 1440.0, 960.0);
    open_graph_inspector_human(&mut drv, &SheetId::new("g-col-40"), "data")?;
    assert_eq!(gs(&drv, "g-col-40")?.spec.series[0].bar_width_override_pt, None);

    click_studio_inspector(&mut drv, "inspector.graph.bar_width_auto")?;
    assert!(gs(&drv, "g-col-40")?.spec.series[0].bar_width_override_pt.is_some(), "turning Auto bar width off must keep a manual width");
    click_studio_inspector(&mut drv, "inspector.graph.bar_width_auto")?;
    assert_eq!(gs(&drv, "g-col-40")?.spec.series[0].bar_width_override_pt, None, "second click must return bar width to Auto");

    drv.click_widget_id("inspector.graph.tab.axes")?;
    assert_eq!(gs(&drv, "g-col-40")?.spec.y_axis.segments[0].min, None);
    assert_eq!(gs(&drv, "g-col-40")?.spec.y_axis.segments[0].max, None);
    click_studio_inspector(&mut drv, "inspector.graph.axes.auto")?;
    let y_seg_manual = &gs(&drv, "g-col-40")?.spec.y_axis.segments[0];
    assert!(y_seg_manual.min.is_some() && y_seg_manual.max.is_some(), "turning Auto axis range off must freeze computed bounds");
    click_studio_inspector(&mut drv, "inspector.graph.axes.auto")?;
    let y_seg_auto = &gs(&drv, "g-col-40")?.spec.y_axis.segments[0];
    assert_eq!((y_seg_auto.min, y_seg_auto.max), (None, None), "second click must return axis range to Auto");

    // 2. Footer Fit button toggles off and restores pre-fit manual zoom.
    drv.click_widget_id("status.zoom.in")?;
    assert!(!drv.state().app.egui_views.canvas_view.fit_zoom_active);
    let pre_fit_zoom = drv.state().app.canvas_dialogs.canvas.zoom;
    assert!(pre_fit_zoom > 1.1);
    drv.click_widget_id("status.zoom.fit")?;
    assert!(drv.state().app.egui_views.canvas_view.fit_zoom_active);
    drv.click_widget_id("status.zoom.fit")?;
    assert!(!drv.state().app.egui_views.canvas_view.fit_zoom_active, "clicking active Fit must turn Fit off");
    assert!(
        (drv.state().app.canvas_dialogs.canvas.zoom - pre_fit_zoom).abs() < 1e-4,
        "turning Fit off must restore prior manual zoom {pre_fit_zoom}, got {}",
        drv.state().app.canvas_dialogs.canvas.zoom
    );

    // 3. Attached fit-overlay chip toggles off when clicked while attached.
    let mut fit_app = UiApp::new();
    exec_batch(
        &mut fit_app,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-ov", "title": "XY", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false })),
            ("table.setXCells", json!({ "sheet_id": "xy-ov", "values": [1.0, 2.0, 3.0, 4.0] })),
            ("table.setCells", json!({ "sheet_id": "xy-ov", "rows": [[2.0], [4.0], [6.0], [8.0]] })),
            ("graph.create", json!({ "sheet_id": "g-ov", "data_sheet_id": "xy-ov", "title": "Graph" })),
            (
                "analysis.run",
                json!({ "sheet_id": "rs-ov", "title": "Linear Fit", "source_sheet_id": "xy-ov", "kind": "linear_regression", "selected_data_sets": [0] }),
            ),
        ],
    )?;
    let mut fit_drv = make_sync_commit_driver(fit_app, 1440.0, 960.0);
    open_graph_inspector_human(&mut fit_drv, &SheetId::new("g-ov"), "data")?;
    assert!(gs(&fit_drv, "g-ov")?.spec.series[0].regression_overlay.is_none());
    click_studio_inspector(&mut fit_drv, "inspector.graph.overlay.attach.0")?;
    assert!(gs(&fit_drv, "g-ov")?.spec.series[0].regression_overlay.is_some(), "first click attaches overlay");
    click_studio_inspector(&mut fit_drv, "inspector.graph.overlay.attach.0")?;
    assert!(gs(&fit_drv, "g-ov")?.spec.series[0].regression_overlay.is_none(), "second click detaches overlay");

    // 4. MV New calculated column toggles off and preserves typed draft when reopened.
    let mut mv_app = UiApp::new();
    mv_app.egui_views.trailing_collapsed_rail = false;
    exec_batch(
        &mut mv_app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "mv-new", "title": "MV", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false }),
            ),
            ("sheet.select", json!({ "sheet_id": "mv-new" })),
        ],
    )?;
    mv_app.egui_views.trailing_collapsed_rail = false;
    let mut mv_drv = make_sync_commit_driver(mv_app, 1440.0, 960.0);
    click_studio_inspector(&mut mv_drv, "inspector.mv.new_calc_col")?;
    assert_eq!(mv_drv.state().app.egui_views.trailing_studio.mv.selected_col, 2);
    set_studio_textbox_commit(&mut mv_drv, "inspector.mv.formula_input", "= [Var 1] + 5")?;
    click_studio_inspector(&mut mv_drv, "inspector.mv.new_calc_col")?;
    assert_eq!(mv_drv.state().app.egui_views.trailing_studio.mv.selected_col, 0, "second click closes new calculated column slot");
    click_studio_inspector(&mut mv_drv, "inspector.mv.new_calc_col")?;
    assert_eq!(mv_drv.state().app.egui_views.trailing_studio.mv.selected_col, 2);
    assert_eq!(
        mv_drv.state().app.egui_views.trailing_studio.mv.formula_draft,
        "= [Var 1] + 5",
        "reopening new calculated column must restore saved draft"
    );
    Ok(())
}

#[test]
fn r27_8_switch_away_and_back_restores_prior_styles() -> TestRes {
    // 1. Series Display (Scatter -> Bar -> Scatter) and Show symbols (ON -> OFF -> ON) restore exact settings.
    let mut app = seed_r10_40_inspector_app()?;
    let custom_gdo = curvebook_doc::GraphicalDataObject::ScatterAndLine {
        marker: Some(curvebook_palette::MarkerStyle {
            shape: curvebook_palette::MarkerShape::Diamond,
            size_pt: 9.5,
            fill_mode: curvebook_palette::MarkerFillMode::Open,
            fill_color: curvebook_palette::Rgba8::rgb(20, 90, 180),
            stroke_color: curvebook_palette::Rgba8::rgb(20, 90, 180),
            stroke_width_pt: 1.4,
        }),
        line: Some(curvebook_doc::ConnectingLineStyle {
            kind: curvebook_doc::LineConnectionKind::PointToPoint,
            dash_style: curvebook_palette::LineDashStyle::Dashed,
            stroke_width_pt: 2.25,
            color: curvebook_palette::Rgba8::rgb(20, 90, 180),
        }),
        area_fill: None,
        replicate_lines: curvebook_doc::ReplicateLineMode::IndividualReplicateTrajectories,
    };
    exec(&mut app, "graph.setSeries", json!({ "sheet_id": "g-xy-40", "series_index": 0, "gdo": custom_gdo }))?;
    let mut drv = make_sync_commit_driver(app, 1440.0, 960.0);
    open_graph_inspector_human(&mut drv, &SheetId::new("g-xy-40"), "data")?;
    ensure_inspector_advanced(&mut drv, "data")?;

    let orig_gdo = gs(&drv, "g-xy-40")?.spec.series[0].gdo.clone();
    click_studio_inspector(&mut drv, "inspector.graph.series_gdo.bar_replicates")?;
    assert!(matches!(gs(&drv, "g-xy-40")?.spec.series[0].gdo, curvebook_doc::GraphicalDataObject::BarWithReplicates { .. }));
    click_studio_inspector(&mut drv, "inspector.graph.series_gdo.scatter_line")?;
    assert_eq!(gs(&drv, "g-xy-40")?.spec.series[0].gdo, orig_gdo, "Scatter -> Bar -> Scatter must restore exact series GDO");

    click_studio_inspector(&mut drv, "inspector.graph.show_symbols")?;
    assert!(matches!(gs(&drv, "g-xy-40")?.spec.series[0].gdo, curvebook_doc::GraphicalDataObject::ScatterAndLine { marker: None, .. }));
    click_studio_inspector(&mut drv, "inspector.graph.show_symbols")?;
    assert_eq!(gs(&drv, "g-xy-40")?.spec.series[0].gdo, orig_gdo, "Show symbols ON -> OFF -> ON must restore exact marker style");

    // 2. Multivariate plot mode, color channel, and symbol size restore on A -> B -> A.
    let mut mv_app = UiApp::new();
    mv_app.egui_views.trailing_collapsed_rail = false;
    exec_batch(
        &mut mv_app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "mv-st", "title": "MV", "kind": "multiple_variables", "cols": 3, "rows": 4, "auto_graph": false }),
            ),
            ("table.setCells", json!({ "sheet_id": "mv-st", "rows": [[1.0, 2.0, 5.0], [2.0, 4.0, 10.0], [3.0, 6.0, 15.0], [4.0, 8.0, 20.0]] })),
            ("graph.create", json!({ "sheet_id": "g-mv-st", "data_sheet_id": "mv-st", "title": "MV Graph" })),
        ],
    )?;
    let custom_enc = curvebook_doc::MultivariateGraphEncoding {
        plot_mode: curvebook_doc::MultivariatePlotMode::CategoricalSummary {
            gdo: curvebook_doc::GraphicalDataObject::BoxAndWhisker {
                whiskers: curvebook_doc::WhiskerMethod::MinToMax,
                fill_color: curvebook_palette::Rgba8::rgba(10, 120, 80, 200),
                stroke_color: curvebook_palette::Rgba8::rgb(10, 120, 80),
                show_outliers: false,
                show_all_points: true,
            },
            y_error_bars: Some(curvebook_doc::ErrorBarSpec::default()),
        },
        x_column: 0,
        y_column: 1,
        color: curvebook_doc::ColorChannelMapping::Continuous {
            column: 2,
            ramp: curvebook_palette::ColorRamp::Named { id: curvebook_palette::ColormapId::Plasma, reversed: true },
            domain_clamp: Some((2.0, 18.0)),
        },
        size: curvebook_doc::SizeChannelMapping::Variable { column: 2, min_radius_pt: 3.5, max_radius_pt: 19.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    };
    exec(&mut mv_app, "graph.setSpec", json!({ "sheet_id": "g-mv-st", "multivariate": custom_enc }))?;

    let mut mv_drv = make_sync_commit_driver(mv_app, 1440.0, 960.0);
    open_graph_inspector_human(&mut mv_drv, &SheetId::new("g-mv-st"), "data")?;
    ensure_inspector_advanced(&mut mv_drv, "data")?;

    let orig_enc = gs(&mv_drv, "g-mv-st")?.spec.multivariate.clone().ok_or("missing multivariate encoding")?;

    // Plot mode: CategoricalSummary -> BubbleScatter -> CategoricalSummary
    click_studio_inspector(&mut mv_drv, "inspector.graph.mv.plot_mode.bubble_scatter")?;
    assert!(matches!(
        gs(&mv_drv, "g-mv-st")?.spec.multivariate.as_ref().map(|e| &e.plot_mode),
        Some(curvebook_doc::MultivariatePlotMode::BubbleScatter)
    ));
    click_studio_inspector(&mut mv_drv, "inspector.graph.mv.plot_mode.categorical_summary")?;
    assert_eq!(
        gs(&mv_drv, "g-mv-st")?.spec.multivariate.as_ref().map(|e| &e.plot_mode),
        Some(&orig_enc.plot_mode),
        "plot mode A -> B -> A must restore CategoricalSummary settings"
    );

    // Color channel: Continuous -> Categorical -> Constant -> Continuous
    click_studio_inspector(&mut mv_drv, "inspector.graph.mv.color_categorical")?;
    click_studio_inspector(&mut mv_drv, "inspector.graph.mv.color_constant")?;
    click_studio_inspector(&mut mv_drv, "inspector.graph.mv.color_continuous")?;
    assert_eq!(
        gs(&mv_drv, "g-mv-st")?.spec.multivariate.as_ref().map(|e| &e.color),
        Some(&orig_enc.color),
        "color channel A -> B -> C -> A must restore Continuous ramp, column, and clamp"
    );

    // Symbol size: Variable -> Uniform -> Variable
    click_studio_inspector(&mut mv_drv, "inspector.graph.mv.size_uniform")?;
    click_studio_inspector(&mut mv_drv, "inspector.graph.mv.size_variable")?;
    assert_eq!(
        gs(&mv_drv, "g-mv-st")?.spec.multivariate.as_ref().map(|e| &e.size),
        Some(&orig_enc.size),
        "symbol size A -> B -> A must restore Variable column and radius range"
    );
    Ok(())
}

#[test]
fn cb120_cb068_grid_per_column_decimals_and_unbiased_randomization_option() -> TestRes {
    // CB-120: DataGrid honors XyTable::x_display_decimals & DataSetColumn::display_decimals and falls back to auto when None.
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 2).map_err(|e| e.to_string())?;
    xy.x_display_decimals = Some(1);
    xy.data_sets[0].display_decimals = Some(3);
    xy.data_sets[1].display_decimals = None;
    xy.x_cells[0][0] = Cell::number(2.5);
    xy.data_sets[0].cells[0][0] = Cell::number(1.2);
    xy.data_sets[1].cells[0][0] = Cell::number(1.23456);
    let mut doc = ProjectDocument::new("CB-120 Grid Decimals").map_err(|e| e.to_string())?;
    doc.add_data_sheet(DataSheet::new("xy-dec", "XY Decimals", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;
    app.nav.inspector_open = true;
    app.sync_views();
    let ds_ref = app.document().data_sheet(&SheetId::new("xy-dec")).ok_or("xy-dec")?.clone();

    // Verify table.setDisplayDecimals intent payload builder for X, selected col, and whole sheet.
    assert_eq!(build_set_display_decimals_payloads(&app, &ds_ref, Some(3)), vec![json!({ "sheet_id": "xy-dec", "decimals": 3 })]);
    app.grid.select_single_for_sheet(&SheetId::new("xy-dec"), GridCellCoord::new(0, 0, 0));
    assert_eq!(build_set_display_decimals_payloads(&app, &ds_ref, Some(4)), vec![json!({ "sheet_id": "xy-dec", "col": 0, "decimals": 4 })]);
    app.grid.select_x_cell_for_sheet(&SheetId::new("xy-dec"), 0, 0);
    assert_eq!(build_set_display_decimals_payloads(&app, &ds_ref, Some(1)), vec![json!({ "sheet_id": "xy-dec", "x_column": true, "decimals": 1 })]);
    app.grid.clear_selection();

    let driver = ShellFixture::merge_driver_at(app, 1280.0, 760.0);
    assert_eq!(widget_value(&driver, "grid.xcell.0.0")?.as_ref().and_then(|v| v["text"].as_str()), Some("2.5"));
    assert_eq!(widget_value(&driver, "grid.cell.0.0.0")?.as_ref().and_then(|v| v["text"].as_str()), Some("1.200"));
    assert_eq!(widget_value(&driver, "grid.cell.0.1.0")?.as_ref().and_then(|v| v["text"].as_str()), Some("1.23456"));

    // CB-068: RandomizeGroupsDialogState emits `complete_balanced_unbiased`.
    let rg = curvebook_ui_egui::dialogs_canvas::RandomizeGroupsDialogState {
        scheme: curvebook_ui_egui::dialogs_canvas::RandomizationSchemeKind::CompleteBalancedUnbiased,
        ..Default::default()
    };
    let intent = rg.commit_intent().ok_or("missing randomize intent")?;
    assert_eq!(intent.command_id, "table.randomizeGroups");
    assert_eq!(intent.params["scheme"], json!("complete_balanced_unbiased"));
    Ok(())
}

#[test]
fn r29_3_footer_fixed_slots_no_layout_jumps_and_mcp_sheet_select_assigns_focused_pane() -> TestRes {
    use curvebook_ui_egui::handle_control_line;

    // Part A: V4.12 fixed slots — changing cursor coordinates, hover readouts, and zoom percentages
    // never shift neighboring footer controls.
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(seed_full_workspace_app()?), ViewportMetrics::new(1440.0, 600.0, 1.0), Tokens::default());
    select_nav_kind_filter(&mut driver, "nav.chip.graphs")?;
    driver.click_widget_id("nav.sheet.graph-1")?;
    select_nav_kind_filter(&mut driver, "nav.chip.all")?;
    driver.click_widget_id("nav.collapse_rail")?;
    driver.click_widget_id("inspector.collapse_rail")?;

    let paper = driver.state().views.canvas_view.last_paper_rect_pt.ok_or_else(|| String::from("missing graph paper rect"))?;
    driver.dispatch_events(vec![Event::PointerMoved(pos2(paper.left() + 40.0, paper.center().y))]);
    ensure(widget_label(&driver, "status.summary")?.is_empty(), "cursor coordinates must stay hidden while Rulers are off")?;
    driver.click_widget_id("status.rulers")?;
    driver.dispatch_events(vec![Event::PointerMoved(pos2(paper.left() + 40.0, paper.center().y))]);
    let summary_pos1 = widget_label(&driver, "status.summary")?;
    ensure(summary_pos1.contains("X:") && summary_pos1.contains("Y:"), format!("expected cursor readout with Rulers on, got `{summary_pos1}`"))?;

    let footer_wids = [
        "status.history.back",
        "status.history.forward",
        "status.sheet_switcher",
        "status.summary",
        "status.zoom.out",
        "status.zoom.reset",
        "status.zoom.in",
        "status.zoom.fit",
        "status.rulers",
    ];
    let capture_rects = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<Vec<(&'static str, egui::Rect)>, String> {
        let mut out = Vec::with_capacity(footer_wids.len());
        for wid in footer_wids {
            let rect = widget_rect(d, wid)?;
            out.push((wid, rect));
        }
        Ok(out)
    };
    let assert_rects_unchanged = |baseline: &[(&'static str, egui::Rect)], current: &[(&'static str, egui::Rect)], phase: &str| -> TestRes {
        for ((wid, base), (_, cur)) in baseline.iter().zip(current.iter()) {
            let delta = (base.min.x - cur.min.x)
                .abs()
                .max((base.min.y - cur.min.y).abs())
                .max((base.max.x - cur.max.x).abs())
                .max((base.max.y - cur.max.y).abs());
            ensure(delta <= 0.1, format!("{phase}: widget `{wid}` shifted from {base:?} to {cur:?} (delta {delta:.3})"))?;
        }
        Ok(())
    };

    let baseline_rects = capture_rects(&driver)?;

    // Move pointer to a distant spot inside paper so numeric width / digits change.
    driver.dispatch_events(vec![Event::PointerMoved(pos2(paper.right() - 25.0, paper.center().y - 35.0))]);
    let summary_pos2 = widget_label(&driver, "status.summary")?;
    ensure(
        summary_pos2 != summary_pos1 && summary_pos2.contains("X:"),
        format!("expected distinct cursor readout: `{summary_pos1}` vs `{summary_pos2}`"),
    )?;
    assert_rects_unchanged(&baseline_rects, &capture_rects(&driver)?, "cursor move")?;

    // Override with a point hover readout, then clear it.
    driver.state_mut().hover_readout_override = Some(CanvasHoverReadout {
        source_sheet_id: Some(SheetId::new("col-1")),
        point_index: Some(0),
        row: Some(0),
        col: Some(0),
        label: String::from("Control Sample Group A (X=1234.56, Y=7890.12)"),
        value_summary: String::from("7890.12"),
    });
    driver.run_settled();
    let summary_hover = widget_label(&driver, "status.summary")?;
    ensure(summary_hover.contains("7890.12"), format!("expected hover readout, got `{summary_hover}`"))?;
    assert_rects_unchanged(&baseline_rects, &capture_rects(&driver)?, "hover readout override")?;
    driver.state_mut().hover_readout_override = None;
    driver.run_settled();

    // Zoom in so percentage label changes (fixed slot keeps reset + zoom neighbors stationary).
    let zoom_before = widget_label(&driver, "status.zoom.reset")?;
    driver.click_widget_id("status.zoom.in")?;
    let zoom_after = widget_label(&driver, "status.zoom.reset")?;
    ensure(zoom_before != zoom_after, format!("expected zoom percentage change, stayed `{zoom_before}`"))?;
    assert_rects_unchanged(&baseline_rects, &capture_rects(&driver)?, "zoom in")?;

    // Part B: I3.6 — MCP/control `sheet.select` assigns a sheet in neither split pane to the
    // focused pane and updates footer controls to follow that focused pane.
    let mut split_drv =
        make_shell_driver_with_state(ShellTestState::new(seed_full_workspace_app()?), ViewportMetrics::new(1440.0, 600.0, 1.0), Tokens::default());
    select_sheet(&mut split_drv, "col-1")?;
    click_seq(&mut split_drv, &["toolbar.split", "toolbar.split.preset.data_graph", "nav.collapse_rail", "inspector.collapse_rail"])?;
    split_drv.click_widget_id("canvas.split.viewport")?;
    ensure(split_drv.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary, "expected secondary pane focused")?;
    let init_primary = split_drv.state().app.split.primary_sheet_id.clone().ok_or_else(|| String::from("missing initial primary"))?;
    let init_secondary = split_drv.state().app.split.secondary_sheet_id.clone().ok_or_else(|| String::from("missing initial secondary"))?;
    ensure(
        init_primary != SheetId::new("res-anova") && init_secondary == SheetId::new("graph-1"),
        format!("unexpected initial split assignment: {init_primary:?} / {init_secondary:?}"),
    )?;

    let resp: Value = serde_json::from_str(&handle_control_line(
        &mut split_drv.state_mut().app,
        r#"{"id":"r29-3-mcp","method":"sheet.select","params":{"sheet_id":"res-anova"}}"#,
    ))
    .map_err(|e| e.to_string())?;
    ensure(resp["ok"] == json!(true), format!("MCP sheet.select failed: {resp}"))?;
    sync_app_to_driver(&mut split_drv);

    ensure(split_drv.state().views.center_stage.focused_split_pane == SplitPaneSlot::Secondary, "I3.6 must keep secondary pane focused")?;
    ensure(
        split_drv.state().app.split.primary_sheet_id.as_ref() == Some(&init_primary)
            && split_drv.state().app.split.secondary_sheet_id == Some(SheetId::new("res-anova")),
        format!(
            "MCP sheet.select must replace focused secondary pane only (got {:?} / {:?})",
            split_drv.state().app.split.primary_sheet_id,
            split_drv.state().app.split.secondary_sheet_id
        ),
    )?;
    let res_title = split_drv
        .state()
        .app
        .document()
        .result_sheet(&SheetId::new("res-anova"))
        .ok_or_else(|| String::from("missing res-anova"))?
        .title()
        .to_owned();
    let sw_res = widget_label(&split_drv, "status.sheet_switcher")?;
    ensure(sw_res.contains(&res_title), format!("footer switcher must show `{res_title}`, got `{sw_res}`"))?;
    ensure(!has_widget(&split_drv, "status.zoom.fit"), "footer must hide graph zoom controls when focused pane holds a result sheet")?;

    // Selecting a sheet that is already in the primary pane switches focus to primary without overwriting secondary.
    let select_primary_req = json!({ "id": "r29-3-mcp-2", "method": "sheet.select", "params": { "sheet_id": init_primary.as_str() } });
    let resp_primary: Value =
        serde_json::from_str(&handle_control_line(&mut split_drv.state_mut().app, &select_primary_req.to_string())).map_err(|e| e.to_string())?;
    ensure(resp_primary["ok"] == json!(true), format!("MCP sheet.select primary failed: {resp_primary}"))?;
    sync_app_to_driver(&mut split_drv);
    ensure(split_drv.state().views.center_stage.focused_split_pane == SplitPaneSlot::Primary, "selecting primary sheet must focus primary pane")?;
    ensure(
        split_drv.state().app.split.secondary_sheet_id == Some(SheetId::new("res-anova")),
        "selecting primary sheet must preserve secondary pane",
    )?;
    let prim_title = data_sheet(&split_drv.state().app, init_primary.as_str())?.title.clone();
    let sw_prim = widget_label(&split_drv, "status.sheet_switcher")?;
    ensure(sw_prim.contains(&prim_title), format!("footer switcher must follow primary `{prim_title}`, got `{sw_prim}`"))?;

    Ok(())
}

#[test]
fn r29_8_advanced_toggle_never_shifts_panel_or_window_width() -> TestRes {
    let mut driver = make_sync_commit_driver(seed_r10_40_inspector_app()?, 1440.0, 860.0);
    assert!(!driver.state().views.trailing_collapsed_rail);
    let snap_bounds = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<(egui::Rect, egui::Rect, egui::Rect), String> {
        let trail = d.state().trailing_rect_pt.ok_or_else(|| String::from("missing trailing_rect_pt"))?;
        let canvas = d.state().canvas_rect_pt.ok_or_else(|| String::from("missing canvas_rect_pt"))?;
        let adv = widget_rect(d, "inspector.graph.data.advanced_toggle")?;
        Ok((trail, canvas, adv))
    };
    let (trail_0, canvas_0, adv_0) = snap_bounds(&driver)?;
    assert!(!driver.state().views.trailing_studio.graph_inspector.data_advanced_open);

    driver.click_widget_id("inspector.graph.data.advanced_toggle")?;
    assert!(driver.state().views.trailing_studio.graph_inspector.data_advanced_open);
    let (trail_1, canvas_1, adv_1) = snap_bounds(&driver)?;
    ensure(
        (trail_1.width() - trail_0.width()).abs() <= 0.1
            && (trail_1.left() - trail_0.left()).abs() <= 0.1
            && (canvas_1.width() - canvas_0.width()).abs() <= 0.1
            && (adv_1.left() - adv_0.left()).abs() <= 0.1
            && (adv_1.width() - adv_0.width()).abs() <= 0.1,
        format!(
            "V4.12 width/x-jump on expanding Advanced: trail {trail_0:?}->{trail_1:?}, canvas {canvas_0:?}->{canvas_1:?}, adv {adv_0:?}->{adv_1:?}"
        ),
    )?;

    driver.click_widget_id("inspector.graph.data.advanced_toggle")?;
    assert!(!driver.state().views.trailing_studio.graph_inspector.data_advanced_open);
    let (trail_2, canvas_2, adv_2) = snap_bounds(&driver)?;
    ensure(
        (trail_2.width() - trail_0.width()).abs() <= 0.1
            && (canvas_2.width() - canvas_0.width()).abs() <= 0.1
            && (adv_2.left() - adv_0.left()).abs() <= 0.1
            && (adv_2.width() - adv_0.width()).abs() <= 0.1,
        format!("V4.12 width/x-jump on collapsing Advanced: {trail_0:?} vs {trail_2:?}"),
    )?;
    assert_clean_frame(&driver, "r29_8_advanced_width_stability")
}

#[test]
fn r29_8_first_launch_collapsed_inspector_opens_on_selection_and_persists() -> TestRes {
    // 1. Fresh UiApp opens with Navigator expanded and Inspector collapsed to its 36 pt rail (I4.6).
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "ds-i46", "kind": "xy", "cols": 1, "rows": 3, "auto_info": true, "info_sheet_id": "info-i46", "auto_graph": true, "graph_sheet_id": "g-i46" }),
            ),
            ("info.setConstant", json!({ "sheet_id": "info-i46", "name": "Temp", "value": 37.0, "kind": "number" })),
            ("layout.create", json!({ "sheet_id": "lay-i46", "title": "Layout I4.6" })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-i46", "kind": "graph", "graph_sheet_id": "g-i46", "bounds_pt": { "x": 20.0, "y": 20.0, "width": 200.0, "height": 140.0 } }),
            ),
            ("sheet.select", json!({ "sheet_id": "lay-i46" })),
        ],
    )?;
    app.nav.welcome.open = false;
    app.sync_views();

    let mut driver = make_sync_commit_driver(app, 1440.0, 900.0);
    assert!(driver.state().views.trailing_collapsed_rail, "Inspector must start collapsed at first launch");
    assert!(!driver.state().views.leading_collapsed_rail, "Navigator must start expanded at first launch");
    assert!((driver.state().trailing_rect_pt.ok_or("trailing rail")?.width() - 36.0).abs() <= 1.0, "collapsed Inspector rail must measure 36 pt");
    assert!(check_region_control_budgets(driver.frame_meta(), &RegionBudgets::CANONICAL).is_empty());

    // Breakpoints (§9.4) remain healthy across 900x600 and 640x420.
    for (w, h, expect_lead_rail) in [(900.0, 600.0, false), (640.0, 420.0, true)] {
        driver.set_viewport(ViewportMetrics::new(w, h, 1.0));
        let lead_w = driver.state().leading_rect_pt.ok_or("leading_rect_pt")?.width();
        let trail_w = driver.state().trailing_rect_pt.ok_or("trailing_rect_pt")?.width();
        assert_eq!(lead_w <= 38.0, expect_lead_rail, "leading rail width {lead_w} at {w}x{h}");
        assert!(trail_w <= 38.0, "trailing rail width {trail_w} at {w}x{h}");
    }
    driver.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.0));

    // 2. Selecting something with settings (layout panel or Info constant) opens Inspector automatically.
    driver.click_widget_id("canvas.layout_panel.0")?;
    assert!(!driver.state().views.trailing_collapsed_rail, "selecting layout panel must expand Inspector");
    assert!(has_widget(&driver, "inspector.layout.panel.width_pt"));

    // 3. Layout preferences persist expanded/collapsed state across sessions.
    let prefs_open = driver.state().app.workspace_layout_preferences();
    assert!(!prefs_open.trailing_collapsed_rail);
    driver.click_widget_id("inspector.collapse_rail")?;
    assert!(driver.state().views.trailing_collapsed_rail);
    let prefs_closed = driver.state().app.workspace_layout_preferences();
    assert!(prefs_closed.trailing_collapsed_rail);

    let mut restored = UiApp::new();
    restored.apply_workspace_layout_preferences(prefs_open);
    assert!(!restored.egui_views.trailing_collapsed_rail);
    restored.apply_workspace_layout_preferences(prefs_closed);
    assert!(restored.egui_views.trailing_collapsed_rail);

    // Selecting an Info constant while Inspector is collapsed also expands Inspector.
    exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": "info-i46" }))?;
    sync_app_to_driver(&mut driver);
    assert!(driver.state().views.trailing_collapsed_rail);
    driver.click_widget_id("info.const.0")?;
    assert!(!driver.state().views.trailing_collapsed_rail && has_widget(&driver, "inspector.info.const.0"));
    Ok(())
}

#[test]
fn r31_4_footer_eleven_slot_order_toggles_and_permanent_sheet_selector() -> TestRes {
    let mut app = seed_full_workspace_app()?;
    app.sync_views();

    let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());
    select_sheet(&mut driver, "col-1")?;
    select_sheet(&mut driver, "layout-1")?;
    select_sheet(&mut driver, "graph-1")?;
    // Step back once so both Back and Forward are enabled on Graph-1 (worst-case 18-control budget check).
    driver.click_widget_id("status.history.back")?;
    driver.click_widget_id("status.history.forward")?;
    assert_clean_frame(&driver, "r31_4_1280_graph")?;
    assert!(check_region_control_budgets(driver.frame_meta(), &RegionBudgets::CANONICAL).is_empty());

    // Verify footer slots appear in strict left-to-right order at 1280 pt (#6 removed redundant
    // status.kind.* buttons; #49 hides resting status.preview_filter when Normal).
    assert!(!driver.state().views.leading_collapsed_rail);
    for removed in
        ["status.kind.data", "status.kind.info", "status.kind.results", "status.kind.graphs", "status.kind.layouts", "status.preview_filter"]
    {
        assert!(!has_widget(&driver, removed), "footer must not show `{removed}` at rest");
    }
    let ordered_wids = [
        "status.history.back",
        "status.history.forward",
        "status.gallery",
        "status.sheet_switcher",
        "status.link_indicator",
        "status.summary",
        "status.rulers",
        "status.zoom.out",
        "status.zoom.reset",
        "status.zoom.in",
        "status.zoom.fit",
    ];
    let mut prev_x = f32::NEG_INFINITY;
    for wid in ordered_wids {
        let r = widget_rect(&driver, wid)?;
        ensure(r.min.x > prev_x, format!("footer widget `{wid}` ({:.1}) must follow previous ({prev_x:.1})", r.min.x))?;
        prev_x = r.min.x;
    }

    // Pane collapse/expand toggles live in the sidebar rails and top toolbar Pane group (not duplicated in the footer).
    assert!(!has_widget(&driver, "status.nav_toggle"));
    assert!(!has_widget(&driver, "status.inspector_toggle"));
    driver.click_widget_id("nav.collapse_rail")?;
    assert!(driver.state().views.leading_collapsed_rail, "nav.collapse_rail must collapse Navigator");
    driver.click_widget_id("nav.rail.expand")?;
    assert!(!driver.state().views.leading_collapsed_rail, "nav.rail.expand must expand Navigator");

    assert!(!driver.state().views.trailing_collapsed_rail);
    driver.click_widget_id("inspector.collapse_rail")?;
    assert!(driver.state().views.trailing_collapsed_rail, "inspector.collapse_rail must collapse Inspector");
    driver.click_widget_id("inspector.expand_rail")?;
    assert!(!driver.state().views.trailing_collapsed_rail, "inspector.expand_rail must expand Inspector");

    // Slot 5: Permanent sheet selector lists all sheets grouped in Navigator order and switches sheet.
    driver.click_widget_id("status.sheet_switcher")?;
    assert!(has_widget(&driver, "popup.status.sheet_switcher"));
    let mut prev_y = f32::NEG_INFINITY;
    for item_wid in [
        "status.sheet_switcher.item.mv-1",
        "status.sheet_switcher.item.col-1",
        "status.sheet_switcher.item.info-1",
        "status.sheet_switcher.item.res-anova",
        "status.sheet_switcher.item.graph-1",
        "status.sheet_switcher.item.layout-1",
    ] {
        let r = widget_rect(&driver, item_wid)?;
        ensure(r.min.y > prev_y, format!("sheet switcher item `{item_wid}` out of Navigator order"))?;
        prev_y = r.min.y;
    }
    driver.click_widget_id("status.sheet_switcher.item.info-1")?;
    assert_eq!(active_sheet_str(&driver.state().app), Some("info-1"));
    Ok(())
}

#[test]
fn r31_4_kind_button_mru_recall_and_split_non_duplication() -> TestRes {
    let mut app = seed_full_workspace_app()?;
    exec(&mut app, "graph.create", json!({ "sheet_id": "graph-2", "data_sheet_id": "mv-1", "title": "PK Graph" }))?;
    app.sync_views();

    let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());

    // #6 Option A removed the 5 redundant `status.kind.*` buttons from the footer, keeping the
    // single all-sheets `status.sheet_switcher` dropdown alongside `< > ⊞`.
    for removed in ["status.kind.data", "status.kind.info", "status.kind.results", "status.kind.graphs", "status.kind.layouts"] {
        assert!(!has_widget(&driver, removed), "footer must omit `{removed}` (#6)");
    }

    // Switching sheets via `status.sheet_switcher` works across all kinds.
    click_seq(&mut driver, &["status.sheet_switcher", "status.sheet_switcher.item.res-anova"])?;
    assert_eq!(active_sheet_str(&driver.state().app), Some("res-anova"));
    click_seq(&mut driver, &["status.sheet_switcher", "status.sheet_switcher.item.col-1"])?;
    assert_eq!(active_sheet_str(&driver.state().app), Some("col-1"));
    click_seq(&mut driver, &["status.sheet_switcher", "status.sheet_switcher.item.graph-2"])?;
    assert_eq!(active_sheet_str(&driver.state().app), Some("graph-2"));

    // Open Split Comparison (`Primary = mv-1` focused, `Secondary = graph-2`).
    select_sheet(&mut driver, "mv-1")?;
    click_seq(&mut driver, &["toolbar.split", "toolbar.split.preset.data_graph"])?;
    {
        let st = driver.state_mut();
        st.app.split.primary_sheet_id = Some(SheetId::new("mv-1"));
        st.app.split.secondary_sheet_id = Some(SheetId::new("graph-2"));
        st.views.center_stage.focused_split_pane = SplitPaneSlot::Primary;
        exec(&mut st.app, "sheet.select", json!({ "sheet_id": "mv-1" }))?;
    }
    driver.run_settled();

    // Selecting `graph-2` (already open in Secondary) via `status.sheet_switcher` focuses Secondary without duplicating it.
    click_seq(&mut driver, &["status.sheet_switcher", "status.sheet_switcher.item.graph-2"])?;
    assert_eq!(driver.state().views.center_stage.focused_split_pane, SplitPaneSlot::Secondary);
    assert_eq!(driver.state().app.split.primary_sheet_id.as_ref().map(SheetId::as_str), Some("mv-1"));
    assert_eq!(driver.state().app.split.secondary_sheet_id.as_ref().map(SheetId::as_str), Some("graph-2"));

    // Selecting `res-anova` (not in either pane) while Secondary is focused replaces Secondary only.
    click_seq(&mut driver, &["status.sheet_switcher", "status.sheet_switcher.item.res-anova"])?;
    assert_eq!(driver.state().views.center_stage.focused_split_pane, SplitPaneSlot::Secondary);
    assert_eq!(driver.state().app.split.primary_sheet_id.as_ref().map(SheetId::as_str), Some("mv-1"));
    assert_eq!(driver.state().app.split.secondary_sheet_id.as_ref().map(SheetId::as_str), Some("res-anova"));

    // Selecting `mv-1` (already open in Primary) switches focus back to Primary without duplicating it.
    click_seq(&mut driver, &["status.sheet_switcher", "status.sheet_switcher.item.mv-1"])?;
    assert_eq!(driver.state().views.center_stage.focused_split_pane, SplitPaneSlot::Primary);
    assert_eq!(driver.state().app.split.primary_sheet_id.as_ref().map(SheetId::as_str), Some("mv-1"));
    assert_eq!(driver.state().app.split.secondary_sheet_id.as_ref().map(SheetId::as_str), Some("res-anova"));
    Ok(())
}

#[test]
fn r31_4_responsive_footer_collapse_order_at_1280_960_and_640() -> TestRes {
    // Part A: Graph sheet with link provenance across 1280 -> 960 -> 640 pt.
    let mut app = seed_full_workspace_app()?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "graph-1" }))?;
    app.sync_views();
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());

    // 1280 pt: all active footer controls visible (#6 removed status.kind.*; #49 hides resting status.preview_filter).
    assert_widgets(
        &driver,
        &[
            "status.history.back",
            "status.history.forward",
            "status.gallery",
            "status.sheet_switcher",
            "status.link_indicator",
            "status.summary",
            "status.rulers",
            "status.zoom.out",
            "status.zoom.reset",
            "status.zoom.in",
            "status.zoom.fit",
        ],
    )?;
    assert!(!has_widget(&driver, "status.preview_filter"));
    assert!(!has_widget(&driver, "status.kind.data"));
    assert_clean_frame(&driver, "r31_4_graph_1280")?;

    // 960 pt: Rulers, Gallery, full Zoom, and Sheet selector remain clean; Preview stays hidden at rest.
    driver.set_viewport(ViewportMetrics::new(960.0, 720.0, 1.0));
    assert!(!has_widget(&driver, "status.preview_filter"));
    assert!(!has_widget(&driver, "status.kind.data") && !has_widget(&driver, "status.kind.menu"));
    assert_widgets(
        &driver,
        &[
            "status.history.back",
            "status.history.forward",
            "status.gallery",
            "status.sheet_switcher",
            "status.link_indicator",
            "status.summary",
            "status.zoom.out",
            "status.zoom.reset",
            "status.zoom.in",
            "status.zoom.fit",
        ],
    )?;
    assert_clean_frame(&driver, "r31_4_graph_960")?;

    // 640 pt: Back/Forward, Sheet selector, Link status, Summary, and Zoom readout stay visible and clean.
    driver.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.0));
    assert!(!has_widget(&driver, "status.preview_filter"));
    assert!(!has_widget(&driver, "status.kind.menu"));
    assert_widgets(
        &driver,
        &[
            "status.history.back",
            "status.history.forward",
            "status.sheet_switcher",
            "status.link_indicator",
            "status.summary",
            "status.zoom.reset",
            "status.zoom.fit",
        ],
    )?;
    assert_clean_frame(&driver, "r31_4_graph_640")?;

    // Part B: Quick-Stats collapse progression on Data sheet with link (`col-1`): Full (1280) -> Medium (960) -> Minimal (640).
    let mut data_app = seed_full_workspace_app()?;
    exec(&mut data_app, "sheet.select", json!({ "sheet_id": "col-1" }))?;
    data_app.grid.select_single_for_sheet(&SheetId::new("col-1"), GridCellCoord::new(0, 0, 0));
    if let Some(ds_col) = data_app.document().data_sheet(&SheetId::new("col-1")).cloned() {
        data_app.grid.extend_shift_range(&ds_col, GridCellCoord::new(4, 0, 0));
    }
    data_app.sync_views();
    let mut data_drv = make_shell_driver_with_state(ShellTestState::new(data_app), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());
    let s1280 = widget_label(&data_drv, "status.summary")?;
    assert!(s1280.contains("N=5") && s1280.contains("Mean=") && s1280.contains("SD=") && s1280.contains("SEM=") && s1280.contains("Median="));

    data_drv.set_viewport(ViewportMetrics::new(960.0, 720.0, 1.0));
    let s960 = widget_label(&data_drv, "status.summary")?;
    assert!(s960.contains("N=5") && s960.contains("Mean=") && s960.contains("SD="), "got `{s960}`");
    assert_clean_frame(&data_drv, "r31_4_data_960")?;

    data_drv.set_viewport(ViewportMetrics::new(640.0, 420.0, 1.0));
    let s640 = widget_label(&data_drv, "status.summary")?;
    assert!(s640.starts_with("N=5") && !s640.contains("SEM="), "got `{s640}`");
    assert_clean_frame(&data_drv, "r31_4_data_640")?;
    Ok(())
}

#[test]
fn footer_quick_stats_clears_when_switching_to_unselected_sheet() -> TestRes {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "qs-a", "title": "A", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
    )?;
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "qs-b", "title": "B", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
    )?;
    exec(&mut app, "table.setCells", json!({ "sheet_id": "qs-a", "edits": [{ "row": 0, "col": 0, "value": 1.0 }] }))?;
    exec(&mut app, "table.setCells", json!({ "sheet_id": "qs-b", "edits": [{ "row": 0, "col": 0, "value": 999.0 }] }))?;

    exec(&mut app, "sheet.select", json!({ "sheet_id": "qs-a" }))?;
    app.grid.select_single_for_sheet(&SheetId::new("qs-a"), GridCellCoord::new(0, 0, 0));

    let mut cache = QuickStatsCache::default();
    let stats_a =
        curvebook_ui_egui::egui_shell::status_footer::compute_cached_quick_stats_for_sheet(&app, Some(&SheetId::new("qs-a")), &mut cache).clone();
    assert_eq!(stats_a.n, 1);
    assert!((stats_a.mean.unwrap_or(0.0) - 1.0).abs() < 1e-9);

    // Switch to sheet B without selecting a cell there: footer Quick Stats must NOT read B[0,0]=999.
    exec(&mut app, "sheet.select", json!({ "sheet_id": "qs-b" }))?;
    let stats_b =
        curvebook_ui_egui::egui_shell::status_footer::compute_cached_quick_stats_for_sheet(&app, Some(&SheetId::new("qs-b")), &mut cache).clone();
    assert_eq!(stats_b.n, 0, "switching to unselected sheet must clear footer quick stats");
    assert_eq!(stats_b.selected_cells, 0);
    assert!(stats_b.mean.is_none());
    Ok(())
}

#[test]
fn footer_zoom_presets_match_readout_on_graph_and_gallery() -> TestRes {
    let mut app = seed_full_workspace_app()?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "graph-1" }))?;
    app.sync_views();
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1440.0, 600.0, 1.0), Tokens::default());

    // Choose 100% and 200% presets on a graph whose initial Fit scale != 1.0; readout must match exact preset.
    click_seq(&mut driver, &["status.zoom.reset", "status.zoom.menu.100"])?;
    assert_eq!(widget_label(&driver, "status.zoom.reset")?, "100%");
    click_seq(&mut driver, &["status.zoom.reset", "status.zoom.menu.200"])?;
    assert_eq!(widget_label(&driver, "status.zoom.reset")?, "200%");

    // Open Gallery and open zoom menu: unreachable 50% and 200% presets must not be offered,
    // while reachable 75% and 150% presets apply and display their exact percentages.
    click_seq(&mut driver, &["status.gallery", "status.zoom.reset"])?;
    assert!(!has_widget(&driver, "status.zoom.menu.50"), "Gallery must omit unreachable 50% preset");
    assert!(!has_widget(&driver, "status.zoom.menu.200"), "Gallery must omit unreachable 200% preset");
    assert!(has_widget(&driver, "status.zoom.menu.75"));
    assert!(has_widget(&driver, "status.zoom.menu.150"));
    driver.click_widget_id("status.zoom.menu.75")?;
    assert_eq!(widget_label(&driver, "status.zoom.reset")?, "75%");
    click_seq(&mut driver, &["status.zoom.reset", "status.zoom.menu.150"])?;
    assert_eq!(widget_label(&driver, "status.zoom.reset")?, "150%");
    Ok(())
}

#[test]
fn pca_loadings_tab_exposes_new_graph_from_tab_action() -> TestRes {
    use curvebook_ui_egui::egui_shell::results_view::ResultTabCategory;

    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "mv-pca", "title": "PCA Data", "kind": "multiple_variables", "cols": 3, "rows": 5, "auto_graph": false, "auto_info": false }),
    )?;
    exec(
        &mut app,
        "table.setCells",
        json!({
            "sheet_id": "mv-pca",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 2.0 }, { "row": 0, "col": 2, "value": 5.0 },
                { "row": 1, "col": 0, "value": 2.0 }, { "row": 1, "col": 1, "value": 4.1 }, { "row": 1, "col": 2, "value": 4.0 },
                { "row": 2, "col": 0, "value": 3.0 }, { "row": 2, "col": 1, "value": 5.9 }, { "row": 2, "col": 2, "value": 3.0 },
                { "row": 3, "col": 0, "value": 4.0 }, { "row": 3, "col": 1, "value": 8.0 }, { "row": 3, "col": 2, "value": 2.0 },
                { "row": 4, "col": 0, "value": 5.0 }, { "row": 4, "col": 1, "value": 10.1 }, { "row": 4, "col": 2, "value": 1.0 },
            ]
        }),
    )?;
    exec(&mut app, "analysis.run", json!({ "source_sheet_id": "mv-pca", "sheet_id": "res-pca", "kind": "pca" }))?;
    let rs = app.document().result_sheet(&SheetId::new("res-pca")).ok_or("missing res-pca")?;
    let loadings_idx = rs.tabs.iter().position(|t| t.id == "pca-loadings").ok_or("missing pca-loadings tab")?;
    let scores_idx = rs.tabs.iter().position(|t| t.id == "pca-scores").ok_or("missing pca-scores tab")?;
    assert_eq!(ResultTabCategory::for_tab(&rs.tabs[scores_idx]), ResultTabCategory::PlotReadyMatrix);
    assert_eq!(ResultTabCategory::for_tab(&rs.tabs[loadings_idx]), ResultTabCategory::PlotReadyMatrix);

    app.nav.welcome.open = false;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "res-pca" }))?;
    app.sync_views();
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1280.0, 800.0, 1.0), Tokens::default());
    driver.click_widget_id("result.tab.pca-loadings")?;
    assert!(has_widget(&driver, "result.new_graph_from_tab"), "PCA loadings tab must expose New Graph from Tab action");
    let graphs_before = driver.state().app.document().graph_sheets.len();
    driver.click_widget_id("result.new_graph_from_tab")?;
    assert_eq!(
        driver.state().app.document().graph_sheets.len(),
        graphs_before + 1,
        "clicking New Graph from Tab on PCA loadings must create a linked graph"
    );
    Ok(())
}

#[test]
fn copy_results_table_and_layout_paste_both_omit_collapsed_rows() -> TestRes {
    let mut doc = ProjectDocument::default();
    let ds = DataSheet::new(
        "d-col",
        "Data",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    let mut spec =
        AnalysisSpec::new("Summary", SheetId::new("d-col"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).map_err(|e| e.to_string())?;
    spec.id = SheetId::new("res-collapse");
    let mut rs = ResultSheet::new(spec).map_err(|e| e.to_string())?;
    let tab = curvebook_doc::ResultTab {
        id: String::from("main"),
        title: String::from("Summary"),
        kind: curvebook_doc::ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("Section A"), String::from("A1_VISIBLE"), String::from("Section B"), String::from("B1_HIDDEN")],
        rows: vec![
            vec![curvebook_doc::ResultCell::Empty],
            vec![curvebook_doc::ResultCell::Number { value: 111.0, prefix: None, units: None }],
            vec![curvebook_doc::ResultCell::Empty],
            vec![curvebook_doc::ResultCell::Number { value: 991.0, prefix: None, units: None }],
        ],
        footnotes: Vec::new(),
    };
    let collapse_key = curvebook_ui_egui::egui_shell::results_view::ResultVisibleRows::section_key(&SheetId::new("res-collapse"), &tab, 2);
    rs.tabs.push(tab);
    doc.add_result_sheet(rs).map_err(|e| e.to_string())?;

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.egui_views.results_view.collapsed_sections.insert(collapse_key);
    let outcome = curvebook_ui_egui::dialogs_canvas::copy_result_table_to_clipboard(&mut app, "res-collapse", true);
    assert!(outcome.handled);
    let tsv = app.interaction.last_clipboard_text.as_deref().unwrap_or("");
    assert!(tsv.contains("A1_VISIBLE") && !tsv.contains("B1_HIDDEN"), "TSV must omit collapsed row: {tsv}");
    let copied = app.interaction.last_copied_result_table.as_ref().ok_or("missing copied result table")?;
    let selected_rows = copied.selected_rows.as_ref().ok_or("full-table copy with collapsed sections must populate selected_rows")?;
    assert!(!selected_rows.contains(&3), "selected_rows must omit collapsed row index 3: {selected_rows:?}");
    assert!(selected_rows.contains(&1), "selected_rows must include visible row index 1: {selected_rows:?}");
    Ok(())
}

#[test]
fn sparse_results_copy_keeps_tsv_holes_and_blocks_live_paste() -> TestRes {
    let mut app = open_app(
        ShellFixture::new("Sparse Results Clipboard")
            .with_column_grid("data", "Data", 2, 2)
            .with_result("result", "Summary", "data", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |result| {
                result.status = ResultStatus::UpToDate;
                let cell = |text: &str| ResultCell::Text(text.to_owned());
                result.tabs = vec![make_result_tab(
                    "main",
                    "Summary",
                    ResultTabKind::MainSummary,
                    &["A", "B"],
                    &["First", "Second"],
                    vec![vec![cell("A1"), cell("B1")], vec![cell("A2"), cell("B2")]],
                )]
                .into();
            })
            .with_graph("graph", "Graph", "data", None, false)
            .with_layout("layout", "Layout", LayoutSpec::default())
            .with_active_sheet("result"),
        false,
    );
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(app).with_commit_all().with_sync_raster(), ViewportMetrics::new(1440.0, 900.0, 1.0), tokens);
    driver.click_widget_id("result.cell.0.0")?;
    driver.click_at_button(widget_center(&driver, "result.cell.1.1")?, PointerButton::Primary, KeyModifiers { ctrl: true, ..Default::default() })?;
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    assert_eq!(driver.state().app.interaction.last_clipboard_text.as_deref(), Some("A1\t\n\tB2"));

    let is_embedded_table = |annotation: &GraphAnnotation| matches!(annotation, GraphAnnotation::EmbeddedResultTable { .. });
    for sheet_id in ["graph", "layout"] {
        select_sheet(&mut driver, sheet_id)?;
        driver.state_mut().last_intent_error = None;
        driver.press_egui_key(Key::V, Modifiers::COMMAND);
        assert!(driver.state().last_intent_error.as_deref().is_some_and(|err| err.contains("Copy a contiguous selection")));
    }
    assert!(!gs(&driver, "graph")?.spec.annotations.iter().any(is_embedded_table));
    assert!(layout_spec(&driver.state().app, "layout")?.items.is_empty());

    select_sheet(&mut driver, "result")?;
    driver.click_widget_id("result.cell.0.0")?;
    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    select_sheet(&mut driver, "graph")?;
    driver.press_egui_key(Key::V, Modifiers::COMMAND);
    assert!(gs(&driver, "graph")?.spec.annotations.iter().any(is_embedded_table), "a new rectangular copy allows live paste");
    Ok(())
}
