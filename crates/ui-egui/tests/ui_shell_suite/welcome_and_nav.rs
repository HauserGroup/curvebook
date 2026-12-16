#![forbid(unsafe_code)]

//! Domain integration tests for the 3-Pane Welcome & Workspace Hub, Leading Dock (`Navigator` &
//! Scoped `Family` Lineage Tree), Navigator drag-reorder & bracket pointer drag, single-step
//! atomic undo grouping, and Wave B shell/clipboard/preferences regressions.

use std::sync::Arc;

use curvebook_chart::{PointPt, compile_graph};
use curvebook_doc::{
    AnalysisKind, Cell, CellCoord, ColumnDesignHint, ColumnTable, ContingencySpec, ContingencyTable, DataSheet, DescriptiveSpec, GraphKind,
    GroupedTable, NestedTable, ProjectDocument, ResultStatus, SheetFolderKind, SheetId, SubcolumnMode, TableArchetype, TableKind, VariableRole,
    VariableSource, XColumnMode, XyTable,
};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_render::RenderTargetSpec;
use curvebook_tools::canvas::resolve_category_slots;
use curvebook_tools::grid::parse_tsv_clipboard;
use curvebook_tools::{CanvasToolMode, GridCellCoord};
use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::egui_shell::app_modals::PreferencesCategory;
use curvebook_ui_egui::egui_shell::canvas_view::{CanvasViewContext, CanvasViewEguiState, render_canvas_view};
use curvebook_ui_egui::egui_shell::driver::{BETA_LOCALE_CODES, EguiHumanPathDriver, accesskit_accessible_name};
use curvebook_ui_egui::egui_shell::leading_dock::{LeadingDockEguiState, NavigatorKindChip, NavigatorTreeNode, collect_visible_sheet_ids};
use curvebook_ui_egui::egui_shell::welcome_hub::{
    WelcomeArchetypeChoice, WelcomeHubEguiState, WelcomeLeftMode, build_sample_creation_intent, render_welcome_hub,
};
use curvebook_ui_egui::egui_shell::{ContingencyCiTarget, FrameInspectMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};
use curvebook_ui_egui::grid_view::{ImportOriginKind, format_cell_display};
use curvebook_ui_egui::inspect::ScreenshotRegionTarget;
use curvebook_ui_egui::interaction::{KeyModifiers, PointerButton as UiPointerButton, ViewportMetrics};
use curvebook_ui_egui::os_integration::StubPlatformClipboardAdapter;
use curvebook_ui_egui::theme::UiThemeMode;
use curvebook_ui_egui::workspace_nav::{
    ActiveWorkspacePane, NavigatorNestingMode, SAMPLE_FIXTURES, WorkspaceNavState, instantiate_sample_fixture, sample_fixture_instructional_note,
};
use curvebook_ui_egui::{UiApp, inspect_ui_tree};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use serde_json::json;

use crate::common::{
    ShellFixture, ShellTestState, TestRes, assert_clean_parity, cell_number, commit_shell_intents, ensure, key_down, make_doc_driver,
    make_shell_driver, seed_column_doc, seed_xy_doc, select_nav_kind_filter, widget_center,
};
use crate::helpers::{call_egui_control, click_input, exec, gui, run_egui_pass_with_ctx, run_panel_driver, seed_xy_app};

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn create_pipeline_fixture_app() -> Result<UiApp, Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    let d1_edits: Vec<_> = [(0, [10.0, 25.0, 48.0, 76.0, 92.0]), (1, [12.0, 22.0, 41.0, 69.0, 88.0])]
        .into_iter()
        .flat_map(|(col, vals)| vals.into_iter().enumerate().map(move |(row, value)| json!({ "row": row, "col": col, "value": value })))
        .collect();
    let d2_edits: Vec<_> =
        [14.0, 28.0, 44.0, 68.0].into_iter().enumerate().map(|(row, value)| json!({ "row": row, "col": 0, "value": value })).collect();
    for (cmd, params) in [
        (
            "sheet.createData",
            json!({ "sheet_id": "data-1", "title": "Kinetic Dose Curve", "kind": "xy", "cols": 2, "rows": 5, "auto_graph": true, "auto_info": true }),
        ),
        ("table.setXCells", json!({ "sheet_id": "data-1", "values": [1.0, 2.0, 3.0, 4.0, 5.0] })),
        ("table.setCells", json!({ "sheet_id": "data-1", "edits": d1_edits })),
        (
            "sheet.createData",
            json!({ "sheet_id": "data-2", "title": "Validation Cohort", "kind": "xy", "cols": 2, "rows": 4, "auto_graph": false, "auto_info": false }),
        ),
        ("table.setXCells", json!({ "sheet_id": "data-2", "values": [1.0, 2.0, 3.0, 4.0] })),
        ("table.setCells", json!({ "sheet_id": "data-2", "edits": d2_edits })),
        ("analysis.run", json!({ "source_sheet_id": "data-1", "sheet_id": "res-1", "kind": "linear_regression" })),
        ("graph.create", json!({ "sheet_id": "graph-2", "data_sheet_id": "data-2", "kind": "xy", "title": "Cohort Plot" })),
        ("layout.create", json!({ "sheet_id": "layout-1", "title": "Figure 1" })),
    ] {
        app.execute_command(cmd, params)?;
    }
    if let Some(first_graph_id) = app.document().graph_sheets.first().map(|g| g.id.as_str().to_owned()) {
        app.execute_command("layout.addPanel", json!({ "sheet_id": "layout-1", "graph_sheet_id": first_graph_id }))?;
        app.execute_command(
            "layout.addPanel",
            json!({ "sheet_id": "layout-1", "graph_sheet_id": "graph-2", "bounds_pt": [260.0, 20.0, 200.0, 140.0] }),
        )?;
    }
    app.execute_command("sheet.select", json!({ "sheet_id": "data-1", "mode": "navigator" }))?;
    app.sync_views();
    Ok(app)
}

fn render_welcome_pass(
    ctx: &egui::Context,
    app: &UiApp,
    state: &mut WelcomeHubEguiState,
    tokens: &Tokens,
    input: egui::RawInput,
) -> Result<(FrameInspectMeta, PendingUiIntents), Box<dyn std::error::Error>> {
    let (mut meta, mut intents) = (FrameInspectMeta::default(), PendingUiIntents::new());
    run_egui_pass_with_ctx(ctx, egui::vec2(1100.0, 720.0), input, true, |_, ui| {
        render_welcome_hub(ui, app, state, tokens, true, &mut meta, &mut intents);
    })?;
    Ok((meta, intents))
}

fn scroll_welcome_clone_pane_to(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str) -> BoxRes {
    let is_vis = |d: &EguiHumanPathDriver<'_, ShellTestState>| {
        d.frame_meta().find_by_widget_id(wid).is_some_and(|e| e.clipped_rect.is_positive() && e.clipped_rect.height() >= 8.0)
    };
    if is_vis(driver) {
        return Ok(());
    }
    let anchor = driver
        .frame_meta()
        .entries
        .iter()
        .find(|e| {
            e.clipped_rect.is_positive()
                && (e.widget_id.starts_with("welcome.clone.") || e.widget_id == "welcome.input.title" || e.widget_id == "welcome.btn.clone_options")
        })
        .map(|e| e.clipped_rect.center())
        .ok_or_else(|| format!("missing scrollable Welcome Hub clone widget while seeking `{wid}`"))?;
    for dy in [-140.0_f32, 140.0_f32] {
        for _ in 0..10 {
            driver.wheel_at(anchor, egui::Vec2::new(0.0, dy))?;
            if is_vis(driver) {
                return Ok(());
            }
        }
    }
    Err(format!("widget `{wid}` not visible in Welcome Hub clone pane after scrolling").into())
}

fn open_clone_options(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, reopen_home: bool, source_wid: &str) -> BoxRes {
    if reopen_home {
        driver.click_widget_id("toolbar.home")?;
        driver.click_widget_id("welcome.mode.reuse")?;
        driver.click_widget_id("welcome.mode.clone")?;
    }
    scroll_welcome_clone_pane_to(driver, source_wid)?;
    driver.click_widget_id(source_wid)?;
    scroll_welcome_clone_pane_to(driver, "welcome.btn.clone_options")?;
    driver.click_widget_id("welcome.btn.clone_options")?;
    Ok(())
}

fn seed_three_col_doc(title: &str) -> ProjectDocument {
    ShellFixture::new(title)
        .with_column_grid("data-a", "data-a", 2, 3)
        .with_column_grid("data-b", "data-b", 2, 3)
        .with_column_grid("data-c", "data-c", 2, 3)
        .into_doc()
}

fn build_3x6_column_doc() -> ProjectDocument {
    ShellFixture::new("Discontiguous Cut Regression")
        .with_column(
            "ds-discontig",
            "Discontiguous Table",
            ColumnDesignHint::UnpairedReplicates,
            &[
                ("Col A", &[11.0, 21.0, 31.0, 41.0, 51.0, 61.0]),
                ("Col B", &[12.0, 22.0, 32.0, 42.0, 52.0, 62.0]),
                ("Col C", &[13.0, 23.0, 33.0, 43.0, 53.0, 63.0]),
            ],
        )
        .with_active_sheet("ds-discontig")
        .into_doc()
}

fn build_two_sheets_and_graph_doc() -> ProjectDocument {
    ShellFixture::new("Import Target Separation Regression")
        .with_column("ds-a", "Sheet A", ColumnDesignHint::UnpairedReplicates, &[("Ctrl", &[10.0, 20.0, 30.0]), ("Drug", &[40.0, 50.0, 60.0])])
        .with_column("ds-b", "Sheet B", ColumnDesignHint::UnpairedReplicates, &[("A", &[]), ("B", &[])])
        .with_graph("graph-1", "Graph 1", "ds-a", None, false)
        .with_active_sheet("ds-a")
        .into_doc()
}

#[test]
fn welcome_hub_empty_project_rules_and_home_reopen_preserve_workspace() -> BoxRes {
    let empty_app = UiApp::new();
    assert_eq!(empty_app.document().total_sheet_count(), 0);

    let mut driver = ShellFixture::driver_at(empty_app, 1440.0, 600.0);
    assert_clean_parity(&driver, "empty welcome 1440x600")?;
    assert!(driver.frame_meta().find_by_widget_id("welcome.btn.create").is_some());
    assert!(driver.frame_meta().find_by_widget_id("welcome.action.cancel").is_none());
    assert!(driver.state().leading_rect_pt.ok_or("leading dock missing")?.width() <= 38.0);

    driver.click_widget_id("welcome.btn.create")?;
    let sheets_before_home = driver.state().app.document().total_sheet_count();
    assert_eq!(sheets_before_home, 3);

    driver.click_widget_id("toolbar.home")?;
    assert!(driver.state().views.launcher_open && driver.frame_meta().find_by_widget_id("welcome.action.cancel").is_some());
    assert_clean_parity(&driver, "reopened welcome overlay")?;

    driver.click_widget_id("welcome.action.cancel")?;
    assert!(!driver.state().views.launcher_open);
    assert_eq!(driver.state().app.document().total_sheet_count(), sheets_before_home);
    assert!(driver.frame_meta().find_by_widget_id("welcome.btn.create").is_none());
    Ok(())
}

#[test]
fn welcome_hub_creates_all_eight_archetypes_with_conditional_schemas_single_commit() -> BoxRes {
    let mut driver = ShellFixture::driver_at(UiApp::new(), 1440.0, 600.0);
    let middle_scroll_pt = |drv: &EguiHumanPathDriver<'static, ShellTestState>| -> Result<egui::Pos2, String> {
        drv.frame_meta()
            .entries
            .iter()
            .find(|e| {
                e.widget_id.starts_with("welcome.section.")
                    || e.widget_id.starts_with("welcome.arch.")
                    || e.widget_id.starts_with("welcome.x_mode.")
                    || e.widget_id.starts_with("welcome.subcol.")
                    || e.widget_id.starts_with("welcome.stepper.")
                    || e.widget_id.starts_with("welcome.design.")
                    || e.widget_id.starts_with("welcome.survival.")
                    || e.widget_id.starts_with("welcome.mv.")
                    || e.widget_id.starts_with("welcome.nested.")
            })
            .map(|e| e.clipped_rect.center())
            .ok_or_else(|| String::from("missing scrollable Welcome Hub middle widget"))
    };
    let scroll_until_visible = |drv: &mut EguiHumanPathDriver<'static, ShellTestState>, wid: &str| -> BoxRes {
        for dy in [0.0, -140.0, 140.0] {
            let steps = if dy == 0.0 { 1 } else { 8 };
            for _ in 0..steps {
                if drv.frame_meta().find_by_widget_id(wid).is_some() {
                    return Ok(());
                }
                if dy != 0.0 {
                    let pt = middle_scroll_pt(drv)?;
                    drv.wheel_at(pt, egui::Vec2::new(0.0, dy))?;
                }
            }
        }
        Ok(())
    };

    driver.click_at(widget_center(&driver, "welcome.input.title")?)?;
    driver.type_text("PreCommitTitle")?;
    assert_eq!((driver.state().app.document().total_sheet_count(), driver.state().app.session().undo_depth()), (0, 0));

    let cases: &[(&str, &[&str], &[&str], TableKind)] = &[
        (
            "welcome.arch.xy",
            &["welcome.section.x_column", "welcome.section.y_format"],
            &["welcome.x_mode.numbers_error", "welcome.subcol.raw", "welcome.stepper.replicates.inc"],
            TableKind::Xy,
        ),
        ("welcome.arch.column", &["welcome.section.col_design"], &["welcome.design.paired"], TableKind::Column),
        ("welcome.arch.grouped", &[], &["welcome.subcol.mean_sem_n"], TableKind::Grouped),
        ("welcome.arch.contingency", &[], &[], TableKind::Contingency),
        (
            "welcome.arch.survival",
            &["welcome.survival.event_code.inc"],
            &["welcome.survival.event_code.inc", "welcome.survival.time_date"],
            TableKind::Survival,
        ),
        ("welcome.arch.parts_of_whole", &[], &[], TableKind::PartsOfWhole),
        ("welcome.arch.multiple_variables", &[], &["welcome.mv.role.0.Categorical", "welcome.mv.role.1.Label"], TableKind::MultipleVariables),
        ("welcome.arch.nested", &[], &["welcome.nested.depth.inc"], TableKind::Nested),
    ];

    for (idx, &(arch_wid, expect_present, clicks, expected_kind)) in cases.iter().enumerate() {
        if idx > 0 {
            driver.click_widget_id("toolbar.home")?;
            let scroll_up_pt = middle_scroll_pt(&driver)?;
            for _ in 0..6 {
                driver.wheel_at(scroll_up_pt, egui::Vec2::new(0.0, 240.0))?;
            }
        }
        if arch_wid == "welcome.arch.parts_of_whole" && driver.frame_meta().find_by_widget_id(arch_wid).is_none() {
            scroll_until_visible(&mut driver, "welcome.arch.additional_toggle")?;
            driver.click_widget_id("welcome.arch.additional_toggle")?;
        }
        scroll_until_visible(&mut driver, arch_wid)?;
        driver.click_widget_id(arch_wid)?;
        for &wid in expect_present {
            scroll_until_visible(&mut driver, wid)?;
            assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "{arch_wid}: missing `{wid}`");
        }
        for &wid in clicks {
            scroll_until_visible(&mut driver, wid)?;
            driver.click_widget_id(wid)?;
        }
        let undo_before = driver.state().app.session().undo_depth();
        driver.click_widget_id("welcome.btn.create")?;
        if idx == 0 {
            assert_eq!(driver.state().app.session().undo_depth(), undo_before + 1);
        }
        let ds = driver.state().app.document().data_sheets.last().ok_or("missing created sheet")?;
        assert_eq!(ds.archetype.kind(), expected_kind);
        match &ds.archetype {
            TableArchetype::Xy(t) => {
                assert_eq!(t.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN });
                assert_eq!(t.y_subcolumn_mode, SubcolumnMode::RawReplicates(4));
            }
            TableArchetype::Column(t) => assert_eq!(t.design_hint, ColumnDesignHint::PairedRepeatedMeasures),
            TableArchetype::MultipleVariables(t) => {
                assert_eq!((t.variables[0].role, t.variables[1].role), (VariableRole::Categorical, VariableRole::Label));
            }
            TableArchetype::Nested(t) => assert_eq!(t.groups[0].subcolumn_titles.len(), 5),
            _ => {}
        }
    }

    driver.click_widget_id("toolbar.home")?;
    driver.state_mut().views.welcome_hub.left_mode = curvebook_ui_egui::egui_shell::welcome_hub::WelcomeLeftMode::SampleData;
    driver.run_settled();
    driver.click_widget_id("welcome.btn.create")?;
    match &driver.state().app.document().data_sheets.last().ok_or("missing sample sheet")?.archetype {
        TableArchetype::Xy(t) => assert!(!t.x_cells.is_empty() && t.x_cells[0][0].active_number().is_some()),
        other => return Err(format!("expected XY sample, got {:?}", other.kind()).into()),
    }
    Ok(())
}

#[test]
fn welcome_hub_starter_templates_clone_options_and_open_file() -> BoxRes {
    let mut driver = ShellFixture::driver_at(UiApp::new(), 1440.0, 600.0);
    for wid in ["welcome.mode.reuse", "welcome.mode.template", "welcome.template.1", "welcome.btn.create"] {
        driver.click_widget_id(wid)?;
    }
    let doc = driver.state().app.document();
    assert_eq!((doc.data_sheets.len(), doc.graph_sheets.len(), doc.info_sheets.len()), (1, 1, 1));

    driver.click_widget_id("toolbar.home")?;
    driver.click_widget_id("welcome.action.open_existing")?;
    let prev_req = driver.state().views.welcome_hub.open_file_request_count;
    driver.click_widget_id("welcome.btn.open_file")?;
    assert_eq!(driver.state().views.welcome_hub.open_file_request_count, prev_req + 1);
    driver.click_widget_id("welcome.action.cancel")?;
    drop(driver);

    let mut driver = ShellFixture::driver_at(create_pipeline_fixture_app()?, 1440.0, 600.0);
    let (data_before, res_before) = (driver.state().app.document().data_sheets.len(), driver.state().app.document().result_sheets.len());
    open_clone_options(&mut driver, true, "welcome.clone.source.data-1")?;
    assert!(driver.frame_meta().find_by_widget_id("welcome.clone_modal.heading").is_some());
    assert_clean_parity(&driver, "clone options submodal")?;

    for wid in ["welcome.clone.clear_data", "welcome.clone.rerun_analyses", "welcome.clone_modal.apply"] {
        driver.click_widget_id(wid)?;
    }
    assert!(!driver.state().views.welcome_hub.clone_options_open);

    driver.click_widget_id("welcome.btn.create")?;
    let doc = driver.state().app.document();
    assert_eq!((doc.data_sheets.len(), doc.result_sheets.len()), (data_before + 1, res_before + 1));
    if let TableArchetype::Xy(t) = &doc.data_sheets.last().ok_or("cloned data missing")?.archetype {
        assert!(t.data_sets[0].cell(0, 0).is_none_or(|c| c.value.is_empty()));
    }
    assert_eq!(doc.result_sheets.last().ok_or("cloned result missing")?.status, ResultStatus::Dirty);
    Ok(())
}

#[test]
fn leading_dock_rail_collapse_filters_nested_toggle_and_inline_new() -> BoxRes {
    let mut driver = ShellFixture::driver_at(create_pipeline_fixture_app()?, 1440.0, 760.0);
    assert_clean_parity(&driver, "expanded leading dock")?;
    assert!((driver.state().leading_rect_pt.ok_or("dock missing")?.width() - 240.0).abs() <= 4.0);

    driver.click_widget_id("nav.collapse_rail")?;
    assert!((driver.state().leading_rect_pt.ok_or("rail missing")?.width() - 36.0).abs() <= 2.0);
    assert_clean_parity(&driver, "collapsed 36pt rail")?;

    driver.press_egui_key(Key::B, Modifiers::COMMAND);
    assert!((driver.state().leading_rect_pt.ok_or("restored missing")?.width() - 240.0).abs() <= 4.0);

    assert!(driver.state().app.family_open);
    driver.press_egui_key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(!driver.state().app.family_open);
    driver.press_egui_key(Key::L, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(driver.state().app.family_open);

    select_nav_kind_filter(&mut driver, "nav.chip.results")?;
    assert_eq!(driver.state().views.leading_dock.kind_chip, NavigatorKindChip::Results);
    assert!(
        driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_some() && driver.frame_meta().find_by_widget_id("nav.sheet.data-1").is_none()
    );
    select_nav_kind_filter(&mut driver, "nav.chip.all")?;
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.data-1").is_some());

    driver.click_at(widget_center(&driver, "nav.search_input")?)?;
    driver.type_text("Validation")?;
    assert!(
        driver.frame_meta().find_by_widget_id("nav.sheet.data-2").is_some() && driver.frame_meta().find_by_widget_id("nav.sheet.data-1").is_none()
    );
    driver.click_widget_id("nav.search_clear")?;
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.data-1").is_some());

    driver.click_widget_id("nav.view_mode.toggle")?;
    assert_eq!(driver.state().app.nav.nesting_mode, NavigatorNestingMode::NestedResultsUnderData);
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_some());
    driver.click_widget_id("nav.view_mode.toggle")?;
    assert_eq!(driver.state().app.nav.nesting_mode, NavigatorNestingMode::SeparateFolders);

    // R27.4: Navigator omits bottom nav.new.data row; Graphs header button creates a graph directly.
    assert!(driver.frame_meta().find_by_widget_id("nav.new.data").is_none());
    let graphs_before = driver.state().app.document().graph_sheets.len();
    driver.click_widget_id("nav.new.graphs")?;
    assert_eq!(driver.state().app.document().graph_sheets.len(), graphs_before + 1);
    Ok(())
}

#[test]
fn leading_dock_f2_inline_rename_drag_reorder_and_result_to_data_retarget() -> BoxRes {
    let mut driver = ShellFixture::driver_at(create_pipeline_fixture_app()?, 1440.0, 760.0);

    driver.click_widget_id("nav.sheet.data-1")?;
    assert_eq!(driver.state().app.nav.active_pane, ActiveWorkspacePane::Navigator);
    driver.press_egui_key(Key::F2, Modifiers::NONE);
    assert_eq!(driver.state().views.leading_dock.renaming_sheet_id, Some(SheetId::from("data-1")));

    for _ in 0..24 {
        driver.press_egui_key(Key::Backspace, Modifiers::NONE);
    }
    driver.type_text("Kinetic Updated")?;
    assert_ne!(driver.state().app.document().data_sheets[0].title, "Kinetic Updated");

    let undo_before = driver.state().app.session().undo_depth();
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert_eq!(driver.state().app.session().undo_depth(), undo_before + 1);
    assert_eq!(driver.state().app.document().data_sheets[0].title, "Kinetic Updated");

    driver.press_egui_key(Key::F2, Modifiers::NONE);
    driver.type_text("DiscardedDraft")?;
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert_eq!(driver.state().app.document().data_sheets[0].title, "Kinetic Updated");

    let (from, to) = (widget_center(&driver, "nav.sheet.data-1")?, widget_center(&driver, "nav.sheet.data-2")?);
    driver.drag(from, to)?;
    assert_eq!(
        (driver.state().app.document().data_sheets[0].id.as_str(), driver.state().app.document().data_sheets[1].id.as_str()),
        ("data-2", "data-1")
    );

    driver.click_widget_id("nav.section.info")?;
    let (res_from, ds2_to) = (widget_center(&driver, "nav.sheet.res-1")?, widget_center(&driver, "nav.sheet.data-2")?);
    driver.drag(res_from, ds2_to)?;
    assert!(
        matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ChangeDataAnalyzed { ref result_sheet_id } if result_sheet_id.as_str() == "res-1")
    );
    assert_eq!(driver.state().app.canvas_dialogs.change_data.selected_target_id.as_ref().map(|id| id.as_str()), Some("data-2"));
    Ok(())
}

#[test]
fn family_lineage_active_chain_navigation_and_hover_preview_450ms() -> BoxRes {
    let mut driver = ShellFixture::driver_at(create_pipeline_fixture_app()?, 1440.0, 600.0);
    assert!(driver.state().app.family_open && driver.frame_meta().find_by_widget_id("family.node.data-1").is_some());
    driver.click_widget_id("family.header.toggle")?;
    assert!(!driver.state().app.family_open && driver.frame_meta().find_by_widget_id("family.node.data-1").is_none());
    driver.click_widget_id("family.header.toggle")?;
    assert!(driver.state().app.family_open);

    for wid in ["nav.splitter", "family.node.data-1", "family.node.res-1"] {
        assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "missing `{wid}`");
    }
    driver.click_widget_id("family.node.res-1")?;
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("res-1")));

    let node_pos = widget_center(&driver, "family.node.res-1")?;
    driver.dispatch_events(vec![Event::PointerMoved(node_pos)]);
    for _ in 0..10 {
        driver.dispatch_events(Vec::new());
    }
    assert!(driver.frame_meta().find_by_widget_id("family.hover_preview").is_none());

    driver.hover_widget_id("family.node.res-1")?;
    assert!(driver.frame_meta().find_by_widget_id("family.hover_preview").is_some());
    Ok(())
}

#[test]
fn responsive_viewports_and_all_beta_locales_zero_bleed_and_rasterizer() -> BoxRes {
    for &locale in &BETA_LOCALE_CODES {
        let mut empty_app = UiApp::new();
        empty_app.locale = locale.to_owned();
        let driver = ShellFixture::driver_at(empty_app, 640.0, 420.0);
        assert_clean_parity(&driver, &format!("welcome 640x420 locale={locale}"))?;
        assert!(driver.state().leading_rect_pt.ok_or("640x420 rail missing")?.width() <= 38.0);

        let mut pop_app = create_pipeline_fixture_app()?;
        pop_app.locale = locale.to_owned();
        assert_clean_parity(&ShellFixture::driver_at(pop_app, 1440.0, 600.0), &format!("workspace 1440x600 locale={locale}"))?;
    }

    let long_title = "Very Long Experimental Condition Title For Ellipsis Verification";
    let mut long_app = create_pipeline_fixture_app()?;
    long_app.execute_command("sheet.rename", json!({ "sheet_id": "data-1", "title": long_title }))?;
    long_app.sync_views();
    ShellFixture::driver_at(long_app, 1440.0, 600.0).verify_ellipsis_tooltip_and_accesskit("nav.sheet.data-1", long_title)?;

    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let mut app = create_pipeline_fixture_app()?;
        app.set_theme_mode(mode);
        let (png, w, h) =
            app.render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1440, height_px: 600, dpi: 96 }, ScreenshotRegionTarget::FullWindow)?;
        assert!((w, h) == (1440, 600) && !png.is_empty());
    }
    Ok(())
}

#[test]
fn welcome_hub_grouped_direct_create_uses_valid_replicates_mode() -> BoxRes {
    let mut driver = ShellFixture::driver_at(UiApp::new(), 1440.0, 600.0);
    driver.click_widget_id("welcome.arch.grouped")?;
    driver.click_widget_id("welcome.btn.create")?;
    let ds = driver.state().app.document().data_sheets.last().ok_or("expected created Grouped DataSheet")?;
    assert!(matches!(ds.archetype, TableArchetype::Grouped(_)));
    assert_clean_parity(&driver, "grouped direct create")?;
    Ok(())
}

#[test]
fn aud_08_13_and_09_01_07_27_45_welcome_policy_samples_clone_and_nested_nav() -> BoxRes {
    // 1. AUD-09-01: RejectExternal disables open_file; Workdir blocks traversal; failed project.open keeps launcher open.
    let mut app_rej = UiApp::new();
    app_rej.session_mut().set_path_policy(ExternalPathPolicy::reject_external());
    let tokens = Tokens::from_theme_spec(&app_rej.theme, &app_rej.locale);
    let mut st = WelcomeHubEguiState { left_mode: WelcomeLeftMode::OpenFile, open_file_path_draft: "a.curvebook".into(), ..Default::default() };
    let (m0, i0) = render_welcome_pass(&egui::Context::default(), &app_rej, &mut st, &tokens, Default::default())?;
    assert!(
        !m0.find_by_widget_id("welcome.btn.open_file").ok_or("btn")?.enabled
            && !m0.find_by_widget_id("welcome.input.open_path").ok_or("inp")?.enabled
            && i0.is_empty()
    );

    let mut app_wd = UiApp::new();
    app_wd.session_mut().set_path_policy(ExternalPathPolicy::workdir(&std::env::current_dir()?)?);
    let mut st_wd =
        WelcomeHubEguiState { left_mode: WelcomeLeftMode::OpenFile, open_file_path_draft: "../../../../etc/passwd".into(), ..Default::default() };
    let ctx_wd = egui::Context::default();
    let (m_wd, _) = render_welcome_pass(&ctx_wd, &app_wd, &mut st_wd, &tokens, Default::default())?;
    let r = m_wd.find_by_widget_id("welcome.btn.open_file").ok_or("btn")?.clipped_rect;
    let (_, i_c) = render_welcome_pass(&ctx_wd, &app_wd, &mut st_wd, &tokens, click_input(r.center()))?;
    assert!(i_c.is_empty() && st_wd.open_file_error.is_some());

    let mut app_unc = UiApp::new();
    let mut st_unc =
        WelcomeHubEguiState { left_mode: WelcomeLeftMode::OpenFile, open_file_path_draft: "missing-rem-test.curvebook".into(), ..Default::default() };
    let ctx_u = egui::Context::default();
    let (mu0, _) = render_welcome_pass(&ctx_u, &app_unc, &mut st_unc, &tokens, Default::default())?;
    let ru = mu0.find_by_widget_id("welcome.btn.open_file").ok_or("btn")?.clipped_rect;
    let (_, mut iu1) = render_welcome_pass(&ctx_u, &app_unc, &mut st_unc, &tokens, click_input(ru.center()))?;
    assert!(iu1.intents().iter().any(|i| matches!(i, UiIntent::EngineCommand { command_id, .. } if command_id == "project.open")));
    assert!(!iu1.intents().iter().any(|i| matches!(i, UiIntent::SetLauncherOpen { open: false })));
    let _ = iu1.commit_all_if_settled(&mut app_unc, false);
    assert!(app_unc.canvas_dialogs.status_banner.is_some());
    let (_, iu2) = render_welcome_pass(&ctx_u, &app_unc, &mut st_unc, &tokens, Default::default())?;
    assert!(st_unc.open_file_error.is_some() && !iu2.intents().iter().any(|i| matches!(i, UiIntent::SetLauncherOpen { open: false })));

    // 2. AUD-09-27: Every sample fixture preserves slice_labels, Nested subcolumn_titles, and MV Calculated formulas.
    for fx in SAMPLE_FIXTURES {
        let mut app = UiApp::new();
        let mut intents = PendingUiIntents::new();
        intents.push(build_sample_creation_intent(&app, fx.id, None, false, false)?);
        intents.commit_if_settled(&mut app, false)?;
        let ds = app.document().data_sheets.last().ok_or("sample ds")?;
        match &ds.archetype {
            TableArchetype::PartsOfWhole(t) => assert!(t.slice_labels.iter().any(|s| !s.is_empty())),
            TableArchetype::Nested(t) => assert!(t.groups.iter().any(|g| g.subcolumn_titles.iter().any(|s| !s.is_empty()))),
            TableArchetype::MultipleVariables(t) => {
                if let TableArchetype::MultipleVariables(raw_mv) = &instantiate_sample_fixture(fx.id, SheetId::new("raw"))?.archetype {
                    for (idx, rv) in raw_mv.variables.iter().enumerate() {
                        if let VariableSource::Calculated { formula } = &rv.source {
                            assert_eq!(t.variables.get(idx).map(|v| &v.source), Some(&VariableSource::Calculated { formula: formula.clone() }));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // 3. AUD-09-07 & AUD-09-45: ClonePipeline keep_x omits clear_data; PrecomputedError normalizes y_subcolumn_kind -> 2.
    let (app_xy, _) = seed_xy_app(&[1.0, 2.0], &[10.0, 20.0]);
    let mut st_cl = WelcomeHubEguiState { left_mode: WelcomeLeftMode::ClonePipeline, ..Default::default() };
    st_cl.schema.clone_source_sheet_id = Some(SheetId::new("xy-1"));
    (st_cl.schema.clone_clear_values, st_cl.schema.clone_keep_x) = (true, true);
    let ctx_cl = egui::Context::default();
    let (mcl0, _) = render_welcome_pass(&ctx_cl, &app_xy, &mut st_cl, &tokens, Default::default())?;
    let rc = mcl0.find_by_widget_id("welcome.btn.create").ok_or("create")?.clipped_rect;
    let (_, icl1) = render_welcome_pass(&ctx_cl, &app_xy, &mut st_cl, &tokens, click_input(rc.center()))?;
    let cp = icl1
        .intents()
        .iter()
        .find_map(|i| match i {
            UiIntent::EngineCommand { command_id, params } if command_id == "sheet.clonePipeline" => Some(params),
            _ => None,
        })
        .ok_or("clonePipeline")?;
    assert!(cp.get("clear_data").is_none() && cp["keep_x_values"] == json!(true) && cp["clear_y_values"] == json!(true));

    let mut st_col = WelcomeHubEguiState { left_mode: WelcomeLeftMode::NewTableArchetype(WelcomeArchetypeChoice::Column), ..Default::default() };
    (st_col.schema.col_design_kind, st_col.schema.y_subcolumn_kind) = (2, 5);
    render_welcome_pass(&egui::Context::default(), &app_xy, &mut st_col, &tokens, Default::default())?;
    assert_eq!(st_col.schema.y_subcolumn_kind, 2);

    // 4. AUD-08-13: collect_visible_sheet_ids follows NestedResultsUnderData & hides collapsed children.
    let mut nav_app = ShellFixture::new("Nav")
        .with_column_grid("d1", "d1", 1, 2)
        .with_column_grid("d2", "d2", 1, 2)
        .with_result("r1", "r1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), |_| {})
        .into_app();
    nav_app.nav.nesting_mode = NavigatorNestingMode::NestedResultsUnderData;
    nav_app.sync_views();
    let ns = LeadingDockEguiState::default();
    assert_eq!(collect_visible_sheet_ids(&nav_app, &ns), vec![SheetId::new("d1"), SheetId::new("r1"), SheetId::new("d2")]);
    nav_app.nav.set_nested_parent_collapsed(SheetId::new("d1"), true);
    assert_eq!(collect_visible_sheet_ids(&nav_app, &ns), vec![SheetId::new("d1"), SheetId::new("d2")]);
    Ok(())
}

#[test]
fn r10_36_collapsed_rail_vector_icons_and_kind_dropdown_themes_hidpi() -> BoxRes {
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        for scale in [1.0_f64, 1.5_f64] {
            let mut app = create_pipeline_fixture_app()?;
            app.set_theme_mode(mode);
            let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, scale));

            for folder_wid in ["nav.section.data", "nav.section.info", "nav.section.results"] {
                assert!(driver.frame_meta().find_by_widget_id(folder_wid).is_some(), "missing {folder_wid}");
            }
            driver.click_widget_id("nav.kind_filter")?;
            for item_wid in ["nav.chip.all", "nav.chip.data", "nav.chip.info", "nav.chip.results", "nav.chip.graphs", "nav.chip.layouts"] {
                let entry = driver.frame_meta().find_by_widget_id(item_wid).ok_or_else(|| format!("missing dropdown item `{item_wid}`"))?;
                assert!(entry.clipped_rect.height() >= 24.0, "{item_wid} height < 24pt");
            }
            assert_clean_parity(&driver, &format!("open nav.kind_filter {mode:?}@{scale}x"))?;
            driver.click_widget_id("nav.chip.graphs")?;
            assert!(driver.frame_meta().find_by_widget_id("nav.section.graphs").is_some(), "missing nav.section.graphs");
            select_nav_kind_filter(&mut driver, "nav.chip.all")?;

            driver.click_widget_id("nav.collapse_rail")?;
            for rail_wid in
                ["nav.rail.expand", "nav.rail.data", "nav.rail.info", "nav.rail.results", "nav.rail.graphs", "nav.rail.layouts", "family.rail.toggle"]
            {
                let entry = driver.frame_meta().find_by_widget_id(rail_wid).ok_or_else(|| format!("missing rail btn `{rail_wid}`"))?;
                assert!(entry.clipped_rect.width() >= 24.0 && entry.clipped_rect.height() >= 24.0, "{rail_wid} below 24pt");
            }
            assert_clean_parity(&driver, &format!("collapsed vector rail {mode:?}@{scale}x"))?;

            driver.click_widget_id("nav.rail.results")?;
            assert_eq!(driver.state().views.leading_dock.kind_chip, NavigatorKindChip::Results);
            assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_some());
        }
    }
    Ok(())
}

#[test]
fn r20_12_disambiguation_two_line_rows_kind_dropdown_and_multi_select() -> BoxRes {
    let mut app = create_pipeline_fixture_app()?;
    for (cmd, params) in [
        (
            "sheet.createData",
            json!({ "sheet_id": "dup-d1", "title": "Cohort", "kind": "xy", "cols": 2, "rows": 3, "auto_graph": true, "graph_sheet_id": "dup-g1", "auto_info": false }),
        ),
        (
            "sheet.createData",
            json!({ "sheet_id": "dup-d2", "title": "Cohort", "kind": "column", "cols": 3, "rows": 4, "auto_graph": true, "graph_sheet_id": "dup-g2", "auto_info": false }),
        ),
        ("sheet.rename", json!({ "sheet_id": "dup-g1", "title": "Summary" })),
        ("sheet.rename", json!({ "sheet_id": "dup-g2", "title": "Summary" })),
        ("layout.create", json!({ "sheet_id": "lay-1", "title": "Appendix Plate" })),
    ] {
        app.execute_command(cmd, params)?;
    }
    app.sync_views();
    let info_wid = format!("nav.sheet.{}", app.document().info_sheets[0].id.as_str());

    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);
    for (chip, wid, expected_h) in [
        (None, "nav.sheet.data-1", 26.0_f32),
        (None, "nav.sheet.dup-d1", 38.0),
        (Some("nav.chip.info"), info_wid.as_str(), 26.0),
        (Some("nav.chip.results"), "nav.sheet.res-1", 26.0),
        (Some("nav.chip.graphs"), "nav.sheet.dup-g1", 38.0),
        (Some("nav.chip.layouts"), "nav.sheet.lay-1", 26.0),
    ] {
        if let Some(c) = chip {
            select_nav_kind_filter(&mut driver, c)?;
        }
        let h = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing {wid}"))?.clipped_rect.height();
        assert!((h - expected_h).abs() <= 1.0, "{wid}: expected ~{expected_h}pt, got {h}");
    }
    select_nav_kind_filter(&mut driver, "nav.chip.all")?;

    driver.click_widget_id("toolbar.split")?;
    driver.click_widget_id("toolbar.split.preset.data_graph")?;
    driver.click_widget_id("split.secondary_selector")?;
    let g1_sub = driver
        .state()
        .app
        .nav
        .all_entries
        .iter()
        .find(|e| e.sheet_id.as_str() == "dup-g1")
        .and_then(|e| e.subtitle.clone())
        .ok_or("missing dup-g1 subtitle")?;
    let expected_split_item = format!("[Graph] Summary \u{2014} {g1_sub}");
    assert!(
        driver
            .accesskit_tree()
            .ok_or("missing AccessKit tree")?
            .nodes
            .iter()
            .any(|(_, n)| accesskit_accessible_name(n) == Some(expected_split_item.as_str())),
        "expected split selector to disambiguate Summary with `{expected_split_item}`"
    );
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    driver.click_widget_id("toolbar.split")?;
    driver.click_widget_id("toolbar.split.preset.single")?;

    driver.click_widget_id("nav.search_input")?;
    driver.type_text("From Kinetic")?;
    assert!(
        driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_some() && driver.frame_meta().find_by_widget_id("nav.sheet.data-1").is_none()
    );
    driver.click_widget_id("nav.search_clear")?;

    driver.click_widget_id("nav.sheet.data-1")?;
    assert_eq!(driver.state().views.leading_dock.selected_sheet_ids.len(), 1);
    let mod_cmd = KeyModifiers { meta: cfg!(target_os = "macos"), ctrl: !cfg!(target_os = "macos"), ..Default::default() };
    let d2_pos = widget_center(&driver, "nav.sheet.data-2")?;
    driver.click_at_button(d2_pos, UiPointerButton::Primary, mod_cmd)?;
    assert_eq!(driver.state().views.leading_dock.selected_sheet_ids.len(), 2);

    let d2_pos = widget_center(&driver, "nav.sheet.data-2")?;
    driver.click_at_button(d2_pos, UiPointerButton::Secondary, Default::default())?;
    assert!(driver.frame_meta().find_by_widget_id("nav.ctx.compare_split").is_some());
    driver.click_widget_id("nav.ctx.compare_split")?;
    assert!(driver.state().app.split.enabled);
    driver.click_widget_id("toolbar.split")?;
    driver.click_widget_id("toolbar.split.preset.single")?;

    driver.click_widget_id("nav.sheet.data-1")?;
    let dup2_pos = widget_center(&driver, "nav.sheet.dup-d2")?;
    driver.click_at_button(dup2_pos, UiPointerButton::Primary, KeyModifiers { shift: true, ..Default::default() })?;
    assert_eq!(driver.state().views.leading_dock.selected_sheet_ids.len(), 4);

    let data_before = driver.state().app.document().data_sheets.len();
    let dup2_pos = widget_center(&driver, "nav.sheet.dup-d2")?;
    driver.click_at_button(dup2_pos, UiPointerButton::Secondary, Default::default())?;
    assert!(driver.frame_meta().find_by_widget_id("nav.ctx.compare_split").is_none());
    driver.click_widget_id("nav.ctx.duplicate")?;
    assert_eq!(driver.state().app.document().data_sheets.len(), data_before + 4);
    assert_clean_parity(&driver, "r20_12 multi-select duplicate")?;
    Ok(())
}

#[test]
fn welcome_hub_sample_notes_and_clone_override_replicates_human_path() -> BoxRes {
    // (a) Tutorial sample optional instructional FloatingNote via welcome.toggle.sample_notes.
    let mut driver = ShellFixture::driver_at(UiApp::new(), 1440.0, 720.0);
    driver.state_mut().views.welcome_hub.left_mode = curvebook_ui_egui::egui_shell::welcome_hub::WelcomeLeftMode::SampleData;
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("welcome.toggle.sample_notes").is_some());
    assert!(!driver.state().views.welcome_hub.schema.include_sample_notes);
    driver.click_widget_id("welcome.btn.create")?;
    assert!(driver.state().app.document().data_sheets.last().ok_or("missing sample")?.floating_notes.is_empty());

    driver.click_widget_id("toolbar.home")?;
    driver.state_mut().views.welcome_hub.left_mode = curvebook_ui_egui::egui_shell::welcome_hub::WelcomeLeftMode::SampleData;
    driver.run_settled();
    driver.click_widget_id("welcome.toggle.sample_notes")?;
    assert!(driver.state().views.welcome_hub.schema.include_sample_notes);
    let sheets_before_noted = driver.state().app.document().data_sheets.len();
    driver.click_widget_id("welcome.btn.create")?;
    let ds_noted = driver.state().app.document().data_sheets.last().ok_or("missing sample with notes")?;
    assert_eq!(ds_noted.floating_notes.len(), 1);
    assert_eq!(ds_noted.floating_notes[0].body_markdown, sample_fixture_instructional_note("dose-response-4pl").ok_or("missing fixture note")?);
    let note_card_wid = format!("floating_note.{}.{}.card", ds_noted.id.as_str(), ds_noted.floating_notes[0].id.as_str());
    assert!(driver.frame_meta().find_by_widget_id(&note_card_wid).is_some());

    driver.press_egui_key(Key::Z, Modifiers::COMMAND);
    assert_eq!(driver.state().app.document().data_sheets.len(), sheets_before_noted);
    drop(driver);

    // (b) Clone Pipeline override_replicates across Xy, Grouped, Nested, Column (disabled), and pre-summarized Grouped.
    let clone_app = ShellFixture::new("Clone Replicates Human Path")
        .with_data_sheet(DataSheet::new("xy-src", "XY Source", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4)?))?)
        .with_data_sheet(DataSheet::new(
            "grp-src",
            "Grouped Source",
            TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3)?),
        )?)
        .with_data_sheet(DataSheet::new("nest-src", "Nested Source", TableArchetype::Nested(NestedTable::new(2, 3, 4)?))?)
        .with_data_sheet(DataSheet::new(
            "col-src",
            "Column Source",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?),
        )?)
        .with_data_sheet(DataSheet::new("grp-sum", "Grouped Summary", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::MeanSdN, 2, 3)?))?)
        .with_active_sheet("xy-src")
        .into_app();
    let mut driver = ShellFixture::driver_at(clone_app, 1440.0, 720.0);

    for (source_wid, init_count, incs, expected_count, check_parity) in [
        ("welcome.clone.source.xy-src", 2_usize, 2_usize, 4_usize, true),
        ("welcome.clone.source.grp-src", 2, 3, 5, false),
        ("welcome.clone.source.nest-src", 3, 1, 4, false),
    ] {
        open_clone_options(&mut driver, true, source_wid)?;
        assert_eq!(driver.state().views.welcome_hub.schema.clone_override_replicates_count, init_count);
        assert!(driver.frame_meta().find_by_widget_id("welcome.clone.override_replicates").ok_or("override cb")?.enabled);
        if !driver.state().views.welcome_hub.schema.clone_override_replicates {
            driver.click_widget_id("welcome.clone.override_replicates")?;
        }
        for _ in 0..incs {
            driver.click_widget_id("welcome.clone.override_replicates_count.inc")?;
        }
        assert_eq!(driver.state().views.welcome_hub.schema.clone_override_replicates_count, expected_count);
        if check_parity {
            assert_clean_parity(&driver, "clone options submodal with override replicates")?;
        }
        driver.click_widget_id("welcome.clone_modal.apply")?;
        driver.click_widget_id("welcome.btn.create")?;
        match &driver.state().app.document().data_sheets.last().ok_or("cloned")?.archetype {
            TableArchetype::Xy(t) => assert_eq!(t.y_subcolumn_mode, SubcolumnMode::RawReplicates(expected_count)),
            TableArchetype::Grouped(t) => assert_eq!(t.subcolumn_mode, SubcolumnMode::RawReplicates(expected_count)),
            TableArchetype::Nested(t) => assert_eq!(t.groups[0].biological_unit_count(), expected_count),
            other => return Err(format!("unexpected cloned kind {:?}", other.kind()).into()),
        }
    }

    open_clone_options(&mut driver, true, "welcome.clone.source.col-src")?;
    let col_ov = driver.frame_meta().find_by_widget_id("welcome.clone.override_replicates").ok_or("col override cb")?;
    assert!(!col_ov.enabled && col_ov.disabled_reason.as_deref().is_some_and(|r| !r.is_empty()));
    assert!(!driver.state().views.welcome_hub.schema.clone_override_replicates);
    driver.click_widget_id("welcome.clone_modal.close")?;

    open_clone_options(&mut driver, false, "welcome.clone.source.grp-sum")?;
    driver.click_widget_id("welcome.clone.copy_data")?;
    let sum_copy_ov = driver.frame_meta().find_by_widget_id("welcome.clone.override_replicates").ok_or("sum copy cb")?;
    assert!(!sum_copy_ov.enabled && sum_copy_ov.disabled_reason.as_deref().is_some_and(|r| !r.is_empty()));
    assert!(!driver.state().views.welcome_hub.schema.clone_override_replicates);

    driver.click_widget_id("welcome.clone.clear_data")?;
    assert!(driver.frame_meta().find_by_widget_id("welcome.clone.override_replicates").ok_or("sum clear cb")?.enabled);
    for wid in ["welcome.clone.override_replicates", "welcome.clone.override_replicates_count.inc", "welcome.clone_modal.apply", "welcome.btn.create"]
    {
        driver.click_widget_id(wid)?;
    }
    match &driver.state().app.document().data_sheets.last().ok_or("cloned pre-summarized")?.archetype {
        TableArchetype::Grouped(t) => assert_eq!(t.subcolumn_mode, SubcolumnMode::RawReplicates(4)),
        other => return Err(format!("expected cloned Grouped, got {:?}", other.kind()).into()),
    }
    Ok(())
}

#[test]
fn r10_41_navigator_and_family_previews_use_shared_table_kind_labels_including_parts_of_whole() -> BoxRes {
    let mut app = UiApp::new();
    for (cmd, params) in [
        (
            "sheet.createData",
            json!({ "sheet_id": "pow-1", "title": "Cell Fractions", "kind": "parts_of_whole", "cols": 1, "rows": 4, "auto_graph": true, "graph_sheet_id": "g-pow", "auto_info": false }),
        ),
        (
            "sheet.createData",
            json!({ "sheet_id": "pow-2", "title": "Cell Fractions", "kind": "parts_of_whole", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
        ),
        ("sheet.select", json!({ "sheet_id": "pow-1", "mode": "navigator" })),
    ] {
        app.execute_command(cmd, params)?;
    }
    app.sync_views();

    let pow_sub = app.nav.all_entries.iter().find(|e| e.sheet_id.as_str() == "pow-1").ok_or("missing pow-1")?.subtitle.as_deref().unwrap_or("");
    assert!(pow_sub.contains("Parts of Whole") && !pow_sub.contains("PartsOfWhole"), "got `{pow_sub}`");

    let mut driver = ShellFixture::driver_at(app, 1440.0, 720.0);
    assert_clean_parity(&driver, "parts_of_whole navigator default")?;
    assert!(driver.state().app.family_open);
    for (wid, expected_prefix) in [("family.node.pow-1", "Data (Parts of Whole)"), ("family.node.g-pow", "Graph (Parts of Whole)")] {
        driver.hover_widget_id(wid)?;
        let preview = driver.frame_meta().find_by_widget_id("family.hover_preview").ok_or_else(|| format!("missing hover preview for {wid}"))?;
        let summary = preview.value.as_ref().and_then(|v| v.get("summary")).and_then(|s| s.as_str()).unwrap_or("");
        assert!(summary.contains(expected_prefix) && !summary.contains("PartsOfWhole"), "{wid}: got `{summary}`");
    }
    assert_clean_parity(&driver, "parts_of_whole family hover preview")?;
    Ok(())
}

#[test]
fn r1_s10_07_locale_set_syncs_all_grid_parsing_and_compositor() -> TestRes {
    let (doc, _) = seed_xy_doc("Locale Sync", "ds-1", "Dose", "X", &[1.25], &[("Response", &[2.5, 3.5])])?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.nav.welcome.open = false;

    let check_seps = |a: &UiApp, sep: char| -> TestRes {
        for (name, got) in [
            ("preset", a.locale_preset.decimal_separator),
            ("grid", a.grid.decimal_separator),
            ("tool", a.grid.tool.decimal_separator),
            ("wizard", a.grid.import.decimal_separator),
            ("reshape", a.grid.import_reshape.decimal_separator),
        ] {
            ensure(got == sep, format!("{name} separator expected `{sep}`, got `{got}`"))?;
        }
        Ok(())
    };

    let resp_de = call_egui_control(&mut app, &json!({ "id": 1, "op": "ui.locale.set", "params": { "locale": "de-DE" } }))?;
    ensure(resp_de["ok"] == json!(true), format!("de-DE failed: {resp_de}"))?;
    check_seps(&app, ',')?;

    let parsed = parse_tsv_clipboard("3,75", app.grid.tool.decimal_separator, false).map_err(|e| e.to_string())?;
    let val = parsed.first().and_then(|r| r.first()).and_then(Cell::active_number).ok_or("expected numeric from '3,75'")?;
    ensure((val - 3.75).abs() < 1e-9, format!("expected 3.75, got {val}"))?;
    ensure(format_cell_display(&Cell::number(1.25), &app.locale_preset) == "1,25", "de-DE display format mismatch")?;

    let img = app
        .render_egui_shell_rgba(RenderTargetSpec { width_px: 1024, height_px: 640, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
        .map_err(|e| e.to_string())?;
    ensure(!img.rgba.is_empty(), "expected non-empty egui rgba")?;

    let resp_en = call_egui_control(&mut app, &json!({ "id": 2, "op": "ui.locale.set", "params": { "locale": "en-US" } }))?;
    ensure(resp_en["ok"] == json!(true), format!("en-US failed: {resp_en}"))?;
    check_seps(&app, '.')
}

#[test]
fn r1_s11_11_navigator_drag_preserves_sheet_id_under_mid_drag_edits() -> TestRes {
    let mut doc = seed_three_col_doc("Nav Reorder");
    let mut nav = WorkspaceNavState::default();
    nav.begin_sheet_drag(SheetFolderKind::Data, "data-a", 0);
    nav.update_sheet_hover_in_folder(SheetFolderKind::Data, 2);
    let extra = DataSheet::new(
        "data-x",
        "Extra",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    doc.data_sheets.insert(0, extra);
    let (cmd, params) = nav.commit_sheet_drop_command_for_doc(&doc).ok_or("expected sheet.reorder")?;
    ensure(cmd == "sheet.reorder" && params["sheet_id"] == "data-a", format!("unexpected reorder: {cmd} {params}"))?;

    nav.begin_sheet_drag(SheetFolderKind::Data, "data-ghost", 0);
    nav.update_sheet_hover_in_folder(SheetFolderKind::Data, 2);
    ensure(nav.commit_sheet_drop_command_for_doc(&doc).is_none(), "deleted sheet drag must cancel")?;

    let mut app = UiApp::from_session(Session::from_document(seed_three_col_doc("Pointer Drag Reorder")));
    app.nav.welcome.open = false;
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::default());
    let (p_start, p_drop) = (widget_center(&h.driver, "nav.sheet.data-a")?, widget_center(&h.driver, "nav.sheet.data-c")?);

    h.driver.dispatch_events(vec![
        Event::PointerMoved(p_start),
        Event::PointerButton { pos: p_start, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
        Event::PointerMoved(Pos2::new(p_start.x, p_start.y + 10.0)),
    ]);
    exec(h.app_mut(), "sheet.reorder", json!({ "sheet_id": "data-b", "index": 0 }))?;
    h.driver.run_settled();
    h.driver.dispatch_events(vec![
        Event::PointerMoved(p_drop),
        Event::PointerButton { pos: p_drop, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
    ]);

    let order: Vec<&str> = h.app().document().data_sheets.iter().map(|s| s.id.as_str()).collect();
    ensure(order == vec!["data-b", "data-c", "data-a"], format!("unexpected order: {order:?}"))
}

#[test]
fn r1_s11_12_bracket_pointer_drag_resolves_real_category_slots() -> TestRes {
    let mut app = ShellFixture::new("Bracket UI Drag")
        .with_column(
            "data-col",
            "Cohort",
            ColumnDesignHint::UnpairedReplicates,
            &[("Ctrl", &[10.0, 11.0, 12.0, 13.0]), ("Low", &[20.0, 21.0, 22.0, 23.0]), ("High", &[30.0, 31.0, 32.0, 33.0])],
        )
        .with_xy("data-xy", "Dose", "X", &[1.0, 2.0, 3.0], &[("Y", &[2.0, 3.0, 4.0])])
        .into_app();
    for (cmd, params) in [
        ("analysis.run", json!({ "sheet_id": "res-anova", "source_sheet_id": "data-col", "kind": "one_way_anova", "multiplicity": "tukey" })),
        ("graph.create", json!({ "sheet_id": "gr-col", "data_sheet_id": "data-col", "kind": "column" })),
        ("graph.create", json!({ "sheet_id": "gr-xy", "data_sheet_id": "data-xy", "kind": "xy" })),
        ("sheet.select", json!({ "sheet_id": "gr-col" })),
    ] {
        exec(&mut app, cmd, params)?;
    }
    app.canvas_dialogs.canvas.set_mode(CanvasToolMode::Bracket);

    let drv = run_panel_driver(
        (app.clone(), CanvasViewEguiState::default(), PendingUiIntents::new(), None),
        1280.0,
        800.0,
        |ui, meta, (ap, vw, ints, rect)| {
            let tokens = Tokens::for_mode(ap.theme.mode);
            let ctx = CanvasViewContext {
                tokens: &tokens,
                enabled: true,
                pane_focused: true,
                is_secondary_split: false,
                preserve_inline_text_session: false,
            };
            *rect = render_canvas_view(ui, ap, vw, ctx, meta, ints).paper_rect_pt;
        },
    );
    let paper = drv.state().3.ok_or("expected canvas_view paper_rect")?;

    let gs = app.document().graph_sheet(&SheetId::new("gr-col")).ok_or("missing gr-col")?.clone();
    ensure(gs.spec.kind == GraphKind::Column, format!("unexpected kind: {:?}", gs.spec.kind))?;
    let scene = compile_graph(&gs, app.document()).map_err(|e| e.to_string())?;
    let slots = resolve_category_slots(&scene, &gs, app.document());
    ensure(slots.len() == 3, format!("expected 3 slots, got {}", slots.len()))?;

    let roundtrip = |pt: PointPt| -> PointPt {
        let scr = Pos2::new(
            paper.left() + (pt.x / scene.width_pt.max(1.0)) as f32 * paper.width(),
            paper.top() + (pt.y / scene.height_pt.max(1.0)) as f32 * paper.height(),
        );
        PointPt::new(
            f64::from((scr.x - paper.left()) / paper.width().max(1.0)) * scene.width_pt,
            f64::from((scr.y - paper.top()) / paper.height().max(1.0)) * scene.height_pt,
        )
    };

    let mid_y = scene.plot_rect_pt.y + scene.plot_rect_pt.height * 0.5;
    let (p_slot0, p_slot2) = (roundtrip(PointPt::new(slots[0].center_pt, mid_y)), roundtrip(PointPt::new(slots[2].center_pt, mid_y)));
    let mut canvas = app.canvas_dialogs.canvas.clone();
    canvas.begin_drag(p_slot0);
    let intent = canvas.end_drag_on_graph(&scene, &gs, app.document(), p_slot2).ok_or("expected bracket intent")?;
    ensure(
        intent.command_id == "graph.addComparisonBrackets"
            && intent.params.get("brackets").is_none()
            && intent.params["sheet_id"] == "gr-col"
            && intent.params["result_sheet_id"] == "res-anova"
            && intent.params["group_a"] == 0
            && intent.params["group_b"] == 2,
        format!("unexpected bracket intent: {intent:?}"),
    )?;
    exec(&mut app, &intent.command_id, intent.params)?;
    let updated = app.document().graph_sheet(&SheetId::new("gr-col")).ok_or("missing updated gr-col")?;
    ensure(
        updated.spec.comparisons.len() == 1
            && (updated.spec.comparisons[0].group_a, updated.spec.comparisons[0].group_b) == (0, 2)
            && updated.spec.comparisons[0].result_sheet_id.as_str() == "res-anova",
        "bracket mismatch",
    )?;

    canvas.begin_drag(PointPt::new(slots[0].center_pt, (scene.plot_rect_pt.y - 25.0).max(2.0)));
    ensure(canvas.end_drag_on_graph(&scene, &gs, app.document(), p_slot2).is_none(), "off-plot drag must not emit bracket")?;

    exec(&mut app, "sheet.select", json!({ "sheet_id": "gr-xy" }))?;
    let gs_xy = app.document().graph_sheet(&SheetId::new("gr-xy")).ok_or("missing gr-xy")?;
    let scene_xy = compile_graph(gs_xy, app.document()).map_err(|e| e.to_string())?;
    canvas.begin_drag(PointPt::new(80.0, 120.0));
    ensure(canvas.end_drag_on_graph(&scene_xy, gs_xy, app.document(), PointPt::new(220.0, 120.0)).is_none(), "XY drag must not emit bracket")
}

// --- Never-retire atomic undo & live shell parity tests (from audit_p6_atomic_undo.rs) ---

#[test]
fn fa_sec13_14_xy_spill_paste_collapses_into_single_undo_entry() -> TestRes {
    let (doc, sid) = seed_xy_doc("Atomic X+Y Paste", "xy-1", "Assay", "X", &[1.0, 0.0, 0.0, 0.0], &[("Y", &[10.0])])?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    let (before_doc, before_undo) = (app.document().clone(), app.session().undo_depth());

    let stub = Arc::new(StubPlatformClipboardAdapter::new());
    stub.seed_text("2.0\t20.0\n3.0\t30.0");
    app.set_clipboard_adapter(stub);
    app.focus_widget_id = Some(String::from("grid.cell"));
    app.grid.select_x_cell_for_sheet(&sid, 1, 0);

    key_down(&mut app, "v", KeyModifiers { meta: true, ..Default::default() }).map_err(|e| format!("paste: {e}"))?;
    assert_eq!(app.session().undo_depth(), before_undo + 1);
    let ds = app.document().data_sheet(&sid).ok_or("missing xy-1")?;
    assert_eq!((ds.x_or_time_cell(2, 0).and_then(|c| c.value.finite_f64()), cell_number(ds, 2, 0)), (Some(3.0), Some(30.0)));

    exec(&mut app, "edit.undo", json!({}))?;
    assert_eq!((app.document(), app.session().undo_depth()), (&before_doc, before_undo));
    Ok(())
}

#[test]
fn fa_sec14_11_power_wizard_create_collapses_into_single_undo_entry() -> TestRes {
    let mut app = UiApp::new();
    let (before_doc, before_undo) = (app.document().clone(), app.session().undo_depth());

    gui(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.powerWizard.open" }))?;
    for _ in 0..3 {
        gui(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "dialog.button.next" }))?;
    }
    app.canvas_dialogs.power_wizard.recalculate().map_err(|e| e.to_string())?;
    gui(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "dialog.button.create" }))?;
    assert_eq!(app.session().undo_depth(), before_undo + 1);
    assert!(!app.document().data_sheets.is_empty() && !app.document().result_sheets.is_empty());

    exec(&mut app, "edit.undo", json!({}))?;
    assert_eq!((app.document(), app.session().undo_depth()), (&before_doc, before_undo));

    let mut session = Session::new();
    let base_depth = session.undo_depth();
    let mut wizard = curvebook_ui_egui::power_wizard::PowerWizardState::default();
    wizard.recalculate().map_err(|e| e.to_string())?;
    wizard.execute_create(&mut session).map_err(|e| e.to_string())?;
    assert_eq!(session.undo_depth(), base_depth + 1);
    session.undo().map_err(|e| e.to_string())?;
    assert_eq!(session.document().total_sheet_count(), 0);
    Ok(())
}

#[test]
fn fa_sec15_11_welcome_sample_create_collapses_into_single_undo_entry() -> TestRes {
    let mut app = UiApp::new();
    let (before_doc, before_undo) = (app.document().clone(), app.session().undo_depth());

    let mut intents = PendingUiIntents::new();
    intents.push(build_sample_creation_intent(&app, "dose-response-4pl", None, false, false)?);
    let batch = intents.commit_all_if_settled(&mut app, false);
    assert_eq!(batch.results.len(), 1);
    assert!(batch.results[0].is_ok(), "sample creation failed: {:?}", batch.results);
    assert_eq!((app.session().undo_depth(), app.document().data_sheets.len()), (before_undo + 1, 1));

    exec(&mut app, "edit.undo", json!({}))?;
    assert_eq!((app.document(), app.session().undo_depth()), (&before_doc, before_undo));
    Ok(())
}

#[test]
fn fa_sec13_11_live_egui_shell_enables_newcombe_wilson_when_odds_ratio_active() -> TestRes {
    let cont = ContingencySpec { compute_odds_and_risk_ratios: true, ..Default::default() };
    let mut app = ShellFixture::new("Live Contingency Parity")
        .with_data_sheet(
            DataSheet::new("cont-1", "2x2", TableArchetype::Contingency(ContingencyTable::new(2, 2).map_err(|e| e.to_string())?))
                .map_err(|e| e.to_string())?,
        )
        .with_result("res-cont", "res-cont", "cont-1", AnalysisKind::Contingency(cont), |_| {})
        .into_app();
    let __doc_snap = app.document().clone();
    app.canvas_dialogs.open_edit_parameters(&__doc_snap, &SheetId::from("res-cont"));

    for (disable_ratios, expect_enabled) in [(false, true), (true, false)] {
        if disable_ratios {
            app.canvas_dialogs.edit_params.contingency_odds_ratio_checked = false;
            app.canvas_dialogs.edit_params.contingency_relative_risk_checked = false;
            if let Some(spec) = &mut app.canvas_dialogs.edit_params.draft
                && let AnalysisKind::Contingency(cg) = &mut spec.kind
            {
                cg.compute_odds_and_risk_ratios = false;
            }
        }
        let tree = inspect_ui_tree(&app, Some("dialog"), false);
        let node = tree.find_widget("edit.contingency.ci.newcombe_wilson").ok_or("missing edit.contingency.ci.newcombe_wilson")?;
        assert_eq!(node.enabled, expect_enabled, "disable_ratios={disable_ratios}: {node:?}");
        let mut intents = PendingUiIntents::new();
        intents.push(UiIntent::StatParams(StatParamsIntent::CycleContingencyCi { which: ContingencyCiTarget::AttributableRisk }));
        let batch = intents.commit_all_if_settled(&mut app, false);
        assert_eq!(batch.results.first().is_some_and(Result::is_ok), expect_enabled);
    }
    Ok(())
}

// --- Wave B shell/clipboard/preferences regressions ---

#[test]
fn b5_r15_gui_19_large_2x5000_selection_copies_and_cuts_all_10000_cells_without_truncation() -> TestRes {
    let rows = 5_000usize;
    let a: Vec<f64> = (1..=rows).map(|r| r as f64).collect();
    let b: Vec<f64> = (1..=rows).map(|r| (10_000 + r) as f64).collect();
    let (doc, _) =
        seed_column_doc("Large Clipboard", "ds-large", "Large Table", ColumnDesignHint::UnpairedReplicates, &[("Group A", &a), ("Group B", &b)])?;
    let mut driver = make_doc_driver(doc, 1280.0, 800.0);

    driver.click_widget_id("grid.cell.0.0.0")?;
    let ds = driver.state().app.document().data_sheet(&SheetId::new("ds-large")).ok_or("missing ds-large")?.clone();
    driver.state_mut().app.grid.extend_shift_range(&ds, GridCellCoord::new(rows - 1, 1, 0));
    driver.run_settled();

    driver.press_egui_key(Key::C, Modifiers::COMMAND);
    let copied = driver.state().app.interaction.last_clipboard_text.clone().ok_or("missing clipboard text")?;
    let lines: Vec<&str> = copied.lines().collect();
    assert_eq!((lines.len(), lines.first().copied(), lines.last().copied()), (rows, Some("1\t10001"), Some("5000\t15000")));

    driver.press_egui_key(Key::X, Modifiers::COMMAND);
    let ds = driver.state().app.document().data_sheet(&SheetId::new("ds-large")).ok_or("missing ds-large")?;
    for (r, c) in [(0, 0), (2_500, 1), (rows - 1, 0), (rows - 1, 1)] {
        assert!(ds.cell(CellCoord::new(r, c, 0)).is_some_and(Cell::is_empty), "({r},{c}) must be cleared");
    }
    Ok(())
}

#[test]
fn b5_r15_gui_19_discontiguous_cut_clears_only_selected_cells_and_leaves_b2_intact() -> TestRes {
    let mut driver = make_doc_driver(build_3x6_column_doc(), 1280.0, 800.0);
    driver.click_widget_id("grid.cell.0.0.0")?;
    let ds = driver.state().app.document().data_sheet(&SheetId::new("ds-discontig")).ok_or("missing ds-discontig")?.clone();
    driver.state_mut().app.grid.toggle_cmd_selection(&ds, GridCellCoord::new(4, 2, 0));
    driver.run_settled();

    driver.press_egui_key(Key::X, Modifiers::COMMAND);
    let copied = driver.state().app.interaction.last_clipboard_text.clone().ok_or("missing clipboard")?;
    assert!(copied.contains("11") && copied.contains("53") && !copied.contains("22"));

    let ds = driver.state().app.document().data_sheet(&SheetId::new("ds-discontig")).ok_or("missing ds-discontig")?;
    assert!(ds.cell(CellCoord::new(0, 0, 0)).is_some_and(Cell::is_empty) && ds.cell(CellCoord::new(4, 2, 0)).is_some_and(Cell::is_empty));
    assert_eq!((cell_number(ds, 1, 1), cell_number(ds, 0, 2), cell_number(ds, 4, 0)), (Some(22.0), Some(13.0), Some(51.0)));
    Ok(())
}

#[test]
fn b6_r15_gui_20_paste_link_explicit_target_and_graph_active_no_self_link() -> TestRes {
    for (active_sheet, target, expect_ok, err_sub) in
        [("ds-a", Some("ds-b"), true, ""), ("graph-1", None, false, ""), ("ds-a", Some("ds-a"), false, "onto itself")]
    {
        let mut doc = build_two_sheets_and_graph_doc();
        doc.active_sheet_id = Some(SheetId::new(active_sheet));
        let mut driver = make_doc_driver(doc, 1280.0, 800.0);
        driver.state_mut().intents.push(UiIntent::OpenImportWizard {
            origin: ImportOriginKind::InternalDataSheet,
            is_live_link: true,
            target_sheet_id: target.map(SheetId::new),
        });
        commit_shell_intents(&mut driver)?;
        assert_eq!(
            (&driver.state().app.grid.import.target_sheet_id, &driver.state().app.grid.import.source_sheet_id),
            (&target.map(SheetId::new), &None)
        );

        driver.click_widget_id("import_paste.source_sheet.ds-a")?;
        driver.click_widget_id("modal.ok")?;
        let ds_a = driver.state().app.document().data_sheet(&SheetId::new("ds-a")).ok_or("missing ds-a")?;
        assert!(ds_a.linked_regions.is_empty());
        if expect_ok {
            assert!(driver.state().last_intent_error.is_none() && !driver.state().app.grid.import.open);
            let ds_b = driver.state().app.document().data_sheet(&SheetId::new("ds-b")).ok_or("missing ds-b")?;
            assert_eq!((ds_b.linked_regions.len(), cell_number(ds_b, 0, 0)), (1, Some(10.0)));
        } else {
            let err = driver.state().last_intent_error.as_deref().unwrap_or("");
            assert!(driver.state().last_intent_error.is_some() && err.contains(err_sub) && driver.state().app.grid.import.open);
            assert_eq!(cell_number(ds_a, 0, 0), Some(10.0));
        }
    }
    Ok(())
}

#[test]
fn b10_r15_gui_14_welcome_hub_open_pane_uses_curvebook_extension_wording() -> TestRes {
    let mut driver = make_doc_driver(ProjectDocument::new("Welcome Hub Extension").map_err(|e| e.to_string())?, 1280.0, 800.0);
    driver.state_mut().app.egui_views.launcher_open = true;
    driver.state_mut().views.launcher_open = true;
    driver.run_settled();
    driver.click_widget_id("welcome.action.open_existing")?;

    for wid in ["welcome.open.subtitle", "welcome.preview.pipeline"] {
        let lbl = &driver.frame_meta().find_by_widget_id(wid).ok_or(wid)?.label;
        assert!(lbl.contains(".curvebook") && !lbl.contains(".cbk"), "{wid}: {lbl:?}");
    }
    for entry in &driver.frame_meta().entries {
        assert!(!entry.label.contains(".cbk") && !entry.value.as_ref().and_then(serde_json::Value::as_str).is_some_and(|v| v.contains(".cbk")));
    }
    for locale in ["de", "ja"] {
        assert_eq!(driver.state_mut().app.set_locale(locale), locale);
        driver.run_settled();
        let sub = &driver.frame_meta().find_by_widget_id("welcome.open.subtitle").ok_or("missing subtitle")?.label;
        assert!(sub.contains(".curvebook") && !sub.contains(".cbk"), "{locale}: {sub:?}");
    }
    Ok(())
}

#[test]
fn b10_r15_gui_25_preferences_shortcut_cancel_restores_and_resets_draft_while_ok_applies() -> TestRes {
    let mut driver = make_doc_driver(build_3x6_column_doc(), 1280.0, 800.0);
    let orig = driver.state().app.shortcuts.active_combo("project.save").ok_or("missing shortcut")?.to_owned();

    driver.state_mut().intents.push(UiIntent::OpenPreferences { category: Some(PreferencesCategory::KeyboardShortcuts) });
    commit_shell_intents(&mut driver)?;
    assert!(driver.frame_meta().find_by_widget_id("edit.tab.prefs.graph_defaults").is_none());

    driver.click_widget_id("prefs.shortcuts.search")?;
    driver.type_text("Save")?;
    driver.click_widget_id("prefs.shortcuts.row.project.save")?;
    driver.state_mut().views.app_modals.preferences.shortcut_combo_draft = String::from("Ctrl+Alt+Y");
    driver.run_settled();
    driver.click_widget_id("prefs.shortcuts.apply")?;
    assert!(driver.state().views.app_modals.preferences.shortcut_conflict_error.is_none());
    assert_eq!(driver.state().app.shortcuts.active_combo("project.save"), Some(orig.as_str()));

    driver.click_widget_id("modal.cancel")?;
    let prefs = &driver.state().app.egui_views.app_modals;
    assert!(!prefs.preferences_open && prefs.preferences.staged_shortcuts.is_none() && prefs.preferences.shortcut_combo_draft.is_empty());
    assert_eq!(driver.state().app.shortcuts.active_combo("project.save"), Some(orig.as_str()));

    driver.state_mut().intents.push(UiIntent::OpenPreferences { category: Some(PreferencesCategory::KeyboardShortcuts) });
    commit_shell_intents(&mut driver)?;
    assert!(driver.state().views.app_modals.preferences.shortcut_combo_draft.is_empty());
    assert_eq!(
        driver.state().views.app_modals.preferences.staged_shortcuts.as_ref().and_then(|s| s.active_combo("project.save")),
        Some(orig.as_str())
    );
    driver.click_widget_id("prefs.shortcuts.row.project.save")?;
    driver.state_mut().views.app_modals.preferences.shortcut_combo_draft = String::from("Ctrl+Alt+Y");
    driver.run_settled();
    driver.click_widget_id("prefs.shortcuts.apply")?;
    driver.click_widget_id("modal.ok")?;
    assert!(!driver.state().app.egui_views.app_modals.preferences_open);
    assert_eq!(driver.state().app.shortcuts.active_combo("project.save"), Some("Ctrl+Alt+Y"));
    Ok(())
}

#[test]
fn open_example_4pl_from_welcome_and_file_menu_live_refits() -> TestRes {
    let mut driver = make_doc_driver(ProjectDocument::new("Empty").map_err(|e| e.to_string())?, 1280.0, 800.0);
    driver.state_mut().app.egui_views.launcher_open = true;
    driver.state_mut().views.launcher_open = true;
    driver.run_settled();

    // 1. Open the 4PL example from the Welcome Hub (lands directly on unified examples list).
    driver.click_widget_id("welcome.mode.sample_data")?;
    assert!(driver.frame_meta().find_by_widget_id("welcome.example.dose-response-4pl").is_some(), "4PL example card should appear in Welcome Hub");
    driver.click_widget_id("welcome.btn.open_example")?;
    assert!(driver.state().last_intent_error.is_none(), "unexpected error: {:?}", driver.state().last_intent_error);
    assert!(!driver.state().app.egui_views.launcher_open, "Welcome Hub must close after opening example");
    assert!(!driver.state().app.session().is_dirty(), "freshly opened example must start clean");
    assert!(driver.state().app.session().file_path().is_none(), "example must be untitled");
    assert_eq!(
        driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str),
        Some("graph-1"),
        "example must open on the finished graph"
    );

    let find_log_ic50 = |doc: &ProjectDocument| -> Result<f64, String> {
        let rs = doc.result_sheets.first().ok_or("missing 4PL result sheet")?;
        if !matches!(rs.status, curvebook_doc::ResultStatus::UpToDate) {
            return Err(format!("expected UpToDate 4PL result, got {:?}", rs.status));
        }
        rs.scalars
            .iter()
            .find(|s| s.data_set_index == Some(0) && s.key.eq_ignore_ascii_case("LogIC50"))
            .map(|s| s.value)
            .ok_or_else(|| String::from("missing Compound A LogIC50 scalar"))
    };
    let ic50_initial = find_log_ic50(driver.state().app.document())?;

    // 2. Navigate to the source data table and edit a mid-curve response cell to trigger live refit.
    driver.click_widget_id("nav.sheet.data-1")?;
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-1"));
    driver.state_mut().intents.push_engine(
        "table.setCell",
        serde_json::json!({
            "sheet_id": "data-1",
            "row": 4,
            "col": 0,
            "subcol": 0,
            "value": 92.0,
        }),
    );
    commit_shell_intents(&mut driver)?;
    assert!(driver.state().app.session().is_dirty(), "editing a cell should mark example dirty");
    let ic50_edited = find_log_ic50(driver.state().app.document())?;
    assert!((ic50_edited - ic50_initial).abs() > 0.05, "live edit should shift Compound A LogIC50 (initial={ic50_initial}, edited={ic50_edited})");

    // 3. Re-open via File > Open Example while dirty -> Unsaved Changes modal guards the edit.
    driver.click_widget_id("menu.file")?;
    driver.click_widget_id("menu.ui.project.openExample")?;
    assert!(
        driver.state().app.egui_views.app_modals.unsaved_changes_open,
        "File > Open Example on a dirty project must open the Unsaved Changes guard"
    );
    driver.click_widget_id("dialog.button.dont_save")?;
    assert!(driver.state().last_intent_error.is_none(), "unexpected error after Don't Save: {:?}", driver.state().last_intent_error);
    assert!(!driver.state().app.session().is_dirty(), "reopened example must be clean");
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("graph-1"), "reopened example must land on graph-1");
    let ic50_restored = find_log_ic50(driver.state().app.document())?;
    assert!(
        (ic50_restored - ic50_initial).abs() < 1e-9,
        "reopened example should restore original LogIC50 (initial={ic50_initial}, restored={ic50_restored})"
    );
    Ok(())
}

#[test]
fn open_example_kaplan_meier_from_welcome_shows_number_at_risk_and_live_recomputes() -> TestRes {
    let mut driver = make_doc_driver(ProjectDocument::new("Empty").map_err(|e| e.to_string())?, 1280.0, 800.0);
    driver.state_mut().app.egui_views.launcher_open = true;
    driver.state_mut().views.launcher_open = true;
    driver.run_settled();

    // 1. Select Kaplan-Meier Survival in the Welcome Hub and open it.
    driver.click_widget_id("welcome.mode.sample_data")?;
    driver.click_widget_id("welcome.example.kaplan-meier-survival")?;
    driver.click_widget_id("welcome.btn.open_example")?;
    assert!(driver.state().last_intent_error.is_none(), "unexpected error: {:?}", driver.state().last_intent_error);
    assert!(!driver.state().app.egui_views.launcher_open, "Welcome Hub must close after opening KM example");
    assert!(!driver.state().app.session().is_dirty(), "freshly opened KM example must start clean");
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("graph-1"));
    let graph = driver.state().app.document().graph_sheet(&SheetId::new("graph-1")).ok_or("missing KM graph-1")?;
    assert!(graph.spec.survival_number_at_risk, "KM example graph must have number-at-risk enabled");
    assert!(driver.frame_meta().find_by_widget_id("canvas.km_number_at_risk").is_some(), "KM example should render the number-at-risk strip");

    let find_log_rank_p = |doc: &ProjectDocument| -> Result<f64, String> {
        let rs = doc.result_sheets.first().ok_or("missing KM result sheet")?;
        if !matches!(rs.status, curvebook_doc::ResultStatus::UpToDate) {
            return Err(format!("expected UpToDate KM result, got {:?}", rs.status));
        }
        rs.scalars.iter().find(|s| s.key == "Log-rank P value").map(|s| s.value).ok_or_else(|| String::from("missing Log-rank P value scalar"))
    };
    let p_initial = find_log_rank_p(driver.state().app.document())?;

    // 2. Navigate to data-1 and censor an early Control event -> verify live recomputation.
    driver.click_widget_id("nav.sheet.data-1")?;
    driver.state_mut().intents.push_engine(
        "table.setCell",
        serde_json::json!({
            "sheet_id": "data-1",
            "row": 0,
            "col": 0,
            "subcol": 0,
            "value": 0,
        }),
    );
    commit_shell_intents(&mut driver)?;
    assert!(driver.state().app.session().is_dirty());
    let p_edited = find_log_rank_p(driver.state().app.document())?;
    assert!((p_edited - p_initial).abs() > 1e-4, "live edit should update log-rank P (initial={p_initial}, edited={p_edited})");
    Ok(())
}

#[test]
fn open_example_starter_mode_from_welcome_opens_data_only_without_results() -> TestRes {
    let mut driver = make_doc_driver(ProjectDocument::new("Empty").map_err(|e| e.to_string())?, 1280.0, 800.0);
    driver.state_mut().app.egui_views.launcher_open = true;
    driver.state_mut().views.launcher_open = true;
    driver.run_settled();

    driver.click_widget_id("welcome.mode.sample_data")?;
    driver.click_widget_id("welcome.example.one-way-anova-tukey")?;
    driver.click_widget_id("welcome.example.mode.starter")?;
    driver.click_widget_id("welcome.btn.open_example")?;

    assert!(driver.state().last_intent_error.is_none(), "unexpected error: {:?}", driver.state().last_intent_error);
    assert!(!driver.state().app.egui_views.launcher_open, "Welcome Hub must close after opening starter data");
    assert!(!driver.state().app.session().is_dirty(), "freshly opened starter data must start clean");
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-1"));
    assert!(driver.state().app.document().result_sheets.is_empty(), "starter data mode must not pre-run analyses");
    Ok(())
}

fn nav_accesskit_node<S>(d: &EguiHumanPathDriver<S>, wid: &str) -> Result<egui::accesskit::Node, String> {
    let entry = d.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
    let ak = d.accesskit_tree().ok_or("missing AccessKit tree")?;
    ak.nodes
        .iter()
        .find(|(id, _)| *id == entry.accesskit_id)
        .map(|(_, node)| node.clone())
        .ok_or_else(|| format!("missing AccessKit node for `{wid}`"))
}

fn verify_folder_nav_tree_keyboard(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, first_info_id: &SheetId) -> BoxRes {
    use curvebook_doc::SheetSection;

    let no_mod = KeyModifiers::default();

    // 1. Section headers report expansion via AccessKit `expanded`, not `selected`.
    let data_hdr = nav_accesskit_node(driver, "nav.section.data")?;
    assert_eq!(data_hdr.role(), egui::accesskit::Role::TreeItem);
    assert_eq!(data_hdr.is_expanded(), Some(true), "open section header must report AccessKit expanded=true");
    assert_eq!(data_hdr.is_selected(), None, "section header must not report expansion as AccessKit selected");

    // 2. Focus Navigator on `data-1`, walk Up onto `Data Tables` header: active sheet must stay `data-1`.
    driver.click_widget_id("nav.sheet.data-1")?;
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-1"));
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Sheet(SheetId::new("data-1"))));

    driver.press_key("ArrowUp", no_mod)?;
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Section(SheetSection::Data)));
    assert_eq!(
        driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str),
        Some("data-1"),
        "moving cursor onto section header must not change active sheet"
    );
    let header_entry = driver.frame_meta().find_by_widget_id("nav.section.data").ok_or("missing nav.section.data")?;
    let header_ak_id = header_entry.accesskit_id;
    let focused_after_up = driver.accesskit_tree().map(|u| u.focus);
    assert_eq!(focused_after_up, Some(header_ak_id), "AccessKit focus must follow ArrowUp onto section header");

    // 3. Left collapses expanded section; AccessKit reflects expanded=false and hides child sheet.
    driver.press_key("ArrowLeft", no_mod)?;
    assert!(driver.state().app.nav.is_section_collapsed(SheetSection::Data));
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.data-1").is_none(), "collapsed section must hide child sheets");
    let data_hdr_collapsed = nav_accesskit_node(driver, "nav.section.data")?;
    assert_eq!(data_hdr_collapsed.is_expanded(), Some(false), "collapsed section header must report AccessKit expanded=false");
    assert_eq!(data_hdr_collapsed.is_selected(), None);
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Section(SheetSection::Data)));
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-1"));

    // 4. Right expands collapsed section; second Right enters its first child sheet.
    driver.press_key("ArrowRight", no_mod)?;
    assert!(!driver.state().app.nav.is_section_collapsed(SheetSection::Data));
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.data-1").is_some(), "expanded section must show child sheets");
    let data_hdr_reopened = nav_accesskit_node(driver, "nav.section.data")?;
    assert_eq!(data_hdr_reopened.is_expanded(), Some(true));
    assert_eq!(data_hdr_reopened.is_selected(), None);

    driver.press_key("ArrowRight", no_mod)?;
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Sheet(SheetId::new("data-1"))));

    // 5. Walk Down onto data-2 (sheet changes), then Down onto Info header (no sheet change),
    //    then Down onto first info sheet (sheet changes), then Left back to Info header.
    driver.press_key("ArrowDown", no_mod)?;
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-2"));

    driver.press_key("ArrowDown", no_mod)?;
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Section(SheetSection::Info)));
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-2"));

    driver.press_key("ArrowDown", no_mod)?;
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Sheet(first_info_id.clone())));
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref(), Some(first_info_id));

    driver.press_key("ArrowLeft", no_mod)?;
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Section(SheetSection::Info)));
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref(), Some(first_info_id));
    Ok(())
}

fn verify_nested_nav_tree_keyboard(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, first_info_id: &SheetId) -> BoxRes {
    let no_mod = KeyModifiers::default();

    driver.click_widget_id("nav.view_mode.toggle")?;
    driver.click_widget_id("nav.sheet.data-1")?;
    assert_eq!(nav_accesskit_node(driver, "nav.sheet.data-1")?.is_expanded(), Some(true));

    driver.press_key("ArrowLeft", no_mod)?;
    assert!(driver.state().app.nav.is_nested_parent_collapsed(&SheetId::new("data-1")));
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_none(), "collapsed nested parent must hide derived results");
    assert_eq!(nav_accesskit_node(driver, "nav.sheet.data-1")?.is_expanded(), Some(false));

    driver.press_key("ArrowRight", no_mod)?;
    assert!(!driver.state().app.nav.is_nested_parent_collapsed(&SheetId::new("data-1")));
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-1").is_some());
    assert_eq!(nav_accesskit_node(driver, "nav.sheet.data-1")?.is_expanded(), Some(true));

    driver.press_key("ArrowRight", no_mod)?;
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Sheet(first_info_id.clone())));
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref(), Some(first_info_id));

    driver.press_key("ArrowLeft", no_mod)?;
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Sheet(SheetId::new("data-1"))));
    assert_eq!(driver.state().app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-1"));
    Ok(())
}

#[test]
fn navigator_tree_keyboard_left_right_focus_cursor_and_accesskit_expanded() -> BoxRes {
    let app = create_pipeline_fixture_app()?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    let first_info_id = driver.state().app.document().info_sheets.first().map(|s| s.id.clone()).ok_or("fixture must contain an info sheet")?;
    verify_folder_nav_tree_keyboard(&mut driver, &first_info_id)?;
    verify_nested_nav_tree_keyboard(&mut driver, &first_info_id)?;
    Ok(())
}

#[test]
fn n1_navigator_reveals_and_scrolls_to_externally_activated_and_nested_sheets() -> TestRes {
    let mut app = UiApp::new();
    for idx in 0..26usize {
        app.execute_command(
            "sheet.createData",
            json!({
                "sheet_id": format!("ds-{idx:02}"),
                "title": format!("Experiment Sheet {idx:02}"),
                "kind": "column",
                "cols": 2,
                "rows": 3,
                "auto_graph": false,
                "auto_info": false,
            }),
        )
        .map_err(|e| e.to_string())?;
    }
    app.execute_command(
        "table.setCells",
        json!({ "sheet_id": "ds-25", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 2.0 }] }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-25", "sheet_id": "res-25-child", "kind": "descriptive_stats" }))
        .map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-00" })).map_err(|e| e.to_string())?;
    app.nav.welcome.open = false;
    app.nav.nesting_mode = NavigatorNestingMode::NestedResultsUnderData;
    app.nav.set_nested_parent_collapsed(SheetId::new("ds-25"), true);
    app.sync_views();

    let mut driver = ShellFixture::driver_at(app, 1280.0, 420.0);
    // Initially ds-25 is collapsed, so child `res-25-child` is hidden from Navigator rows.
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.res-25-child").is_none());

    // Externally switch active sheet to `res-25-child` -> sync_navigator_selection auto-expands parent & queues scroll reveal.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "res-25-child" })).map_err(|e| e.to_string())?;
    driver.state_mut().app.sync_views();
    driver.run_settled();

    assert!(
        !driver.state().app.nav.is_nested_parent_collapsed(&SheetId::new("ds-25")),
        "activating nested child sheet must auto-expand its collapsed parent"
    );
    assert!(
        driver.frame_meta().find_by_widget_id("nav.sheet.res-25-child").is_some(),
        "externally activated nested child sheet must become visible in Navigator"
    );
    Ok(())
}

#[test]
fn nested_navigator_arrow_navigation_handles_shared_layout_across_branches() -> BoxRes {
    let mut app = UiApp::new();
    for (ds_id, gr_id) in [("d1", "g1"), ("d2", "g2")] {
        app.execute_command(
            "sheet.createData",
            json!({ "sheet_id": ds_id, "title": ds_id, "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
        )
        .map_err(|e| e.to_string())?;
        app.execute_command("graph.create", json!({ "sheet_id": gr_id, "title": gr_id, "data_sheet_id": ds_id })).map_err(|e| e.to_string())?;
    }
    app.execute_command("layout.create", json!({ "sheet_id": "shared-lay", "title": "Shared Layout" })).map_err(|e| e.to_string())?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "shared-lay", "graph_sheet_id": "g1", "bounds_pt": [10.0, 10.0, 100.0, 80.0] }))
        .map_err(|e| e.to_string())?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "shared-lay", "graph_sheet_id": "g2", "bounds_pt": [120.0, 10.0, 100.0, 80.0] }))
        .map_err(|e| e.to_string())?;
    app.nav.welcome.open = false;
    app.nav.nesting_mode = NavigatorNestingMode::NestedResultsUnderData;
    app.execute_command("sheet.select", json!({ "sheet_id": "d2" })).map_err(|e| e.to_string())?;
    app.sync_views();

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    let no_mod = KeyModifiers::default();
    driver.click_widget_id("nav.sheet.d2")?;

    // Order in nested tree: d1 -> g1 -> shared-lay -> d2 -> g2 -> shared-lay.
    // Starting on d2, 6 Down presses must visit ALL 6 nodes including d1 and g1 without looping on d2!
    let mut visited = Vec::new();
    for _ in 0..6 {
        driver.press_key("ArrowDown", no_mod)?;
        if let Some(NavigatorTreeNode::Sheet(id)) = &driver.state().views.leading_dock.focus_cursor {
            visited.push(id.as_str().to_owned());
        }
    }
    assert_eq!(visited, vec!["g2", "shared-lay", "d1", "g1", "shared-lay", "d2"]);

    // Move Down twice to the second occurrence of shared-lay (under d2), then Left must go to parent d2 (not d1!).
    driver.press_key("ArrowDown", no_mod)?;
    driver.press_key("ArrowDown", no_mod)?;
    assert_eq!(driver.state().views.leading_dock.focus_cursor, Some(NavigatorTreeNode::Sheet(SheetId::new("shared-lay"))));
    driver.press_key("ArrowLeft", no_mod)?;
    assert_eq!(
        driver.state().views.leading_dock.focus_cursor,
        Some(NavigatorTreeNode::Sheet(SheetId::new("d2"))),
        "Left from shared layout under d2 must focus d2, not d1"
    );
    Ok(())
}
