//! Domain integration tests for graph/axes/export/layout/app modals, host path containment,
//! and VirtualWorkspaceFolder archive security invariants.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::common::{
    PNG_SIGNATURE, ShellFixture, ShellTestState, TestRes, assert_clean_parity, assert_control_error_code, assert_modal_parity, call_control,
    cell_number, commit_shell_intents, encode_base64, ensure, key_down, make_shell_driver_with_state, open_create_analysis, open_export_figure,
    open_import_wizard as open_import_wizard_modal, result_scalar, seed_column_doc, seed_xy_doc, select_sheet_and_settle, set_textbox,
    set_textbox_and_commit, sync_app_to_driver, temp_dir, widget_center, widget_rect, widget_selected,
};
use crate::helpers::{
    add_init_graph, assert_widgets, build_mv_sheet, call_egui_control, click_all, dbl_click_widget, ensure_inspector_advanced, exec, gui, has_widget,
    inspector_click, make_result_tab, make_sync_driver, new_human_app, new_shell_app, open_bubble_plot, open_edit_params_driver,
    open_graph_inspector, open_graph_inspector_driver, open_menu_dialog, render_grid_overlay_shown, run_cmd, run_panel_driver, run_sheet_cmd,
    scroll_inspector_to, verify_r13_matrix_and_accesskit, widget_enabled, widget_label, widget_value,
};
use curvebook_chart::compile_graph;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, CURRENT_SCHEMA_VERSION, CategoricalTickSource, Cell, CellCoord, CellValue,
    ChecklistItem, ChecklistStatus, ColorChannelMapping, ColumnDesignHint, ColumnTable, ConstantValue, ContingencySpec, ContingencyTable, DataSheet,
    DiagnosticPlotKind, EquationDisplayMode, ErrorBarMetric, ErrorCode, FramePreset, GraphAnnotation, GraphAxisScale, GraphKind, GraphSheet,
    GraphicalDataObject, HeatmapColumnLabelAngle, HeatmapColumnLabelMode, HeatmapLabelSpec, HeatmapRowLabelMode, InfoSheet, LayoutItem, LayoutSheet,
    LayoutSpec, LevelOrderKind, LevelOrderSpec, MAX_SHEETS_PER_PROJECT, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode,
    MultivariateSpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, PValueStackSpec, PairwiseBracketSpec, PairwiseComparisonRecord,
    PowerAnalysisSpec, ProjectDocument, RectPt, RegressionOverlaySpec, ReplicateLineMode, ResultCell, ResultSheet, ResultStatus, ResultTabKind,
    SheetId, SimulationNoise, SizeChannelMapping, SubcolumnMode, SurvivalDisplayMetric, SurvivalTable, TableArchetype, TickDirection,
    TickLabelFormat, TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec, VariableRole, XyTable,
};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::{ZipArchive, ingest_image_asset, save_project_bytes};
use curvebook_math::{DenseMatrix, PValueFormat};
use curvebook_palette::{ColorRamp, ColormapId, PaletteId, Rgba8};
use curvebook_platform::WorkdirGuard;
use curvebook_render::png::encode_png;
use curvebook_render::{RasterImage, RenderTargetSpec, render_scene};
use curvebook_stats::multivariate::pca_analysis;
use curvebook_stats::run_analysis;
use curvebook_svg::{SvgExportOptions, render_svg};
use curvebook_tools::GridCellCoord;
use curvebook_tools::canvas::PhysicalUnit;
use curvebook_ui_egui::control_io::host_routing::{
    contextual_command_params, has_non_null_path_param, is_command_read_only, is_read_only_control_method,
};
use curvebook_ui_egui::dialogs_canvas::InsertModelEquationDialogState;
use curvebook_ui_egui::dialogs_canvas::{
    ActiveDialog, AnalyzeDialogState, BubblePlotInspectorState, CommandPaletteState, EditAnalysisParametersState, ExportFigureFormat,
    PairwiseComparisonsState, PrintDialogState,
};
use curvebook_ui_egui::egui_shell::app_modals::{PreferencesCategory, UnsavedCloseAction};
use curvebook_ui_egui::egui_shell::center_stage::{CenterStageContext, render_center_stage};
use curvebook_ui_egui::egui_shell::driver::{BETA_LOCALE_CODES, EguiHumanPathDriver, TextBleedPolicy, build_driver_font_definitions};
use curvebook_ui_egui::egui_shell::import_wizard::{ImportWizardStep, WizardBlockReshape};
use curvebook_ui_egui::egui_shell::inspect_bridge::{HybridCoexistenceArbiter, check_accesskit_scrollbar_non_overlap, render_egui_shell_frame};
use curvebook_ui_egui::egui_shell::power_studio::PowerResultsSubTab;
use curvebook_ui_egui::egui_shell::transform_modals::{MvFilterPredicateRow, TransformModalKind};
use curvebook_ui_egui::egui_shell::{EguiShellViewState, FrameInspectMeta, LayoutMetrics, PendingUiIntents, ShellLayoutInput, Tokens, UiIntent};
use curvebook_ui_egui::grid_view::{GridViewState, ImportOriginKind, ImportReshapeState, ImportWizardStage, MoveDirection};
use curvebook_ui_egui::i18n::{BETA_ACTIVE_LOCALES, LOCALES, LocalePreset, catalog_len, is_rtl_locale, missing_translations, tr};
use curvebook_ui_egui::inspect::ZLayer;
use curvebook_ui_egui::interaction::{InlineEditorTarget, ViewportMetrics};
use curvebook_ui_egui::menus::{UI_COMMANDS, command_tooltip};
use curvebook_ui_egui::modal_predicates::evaluate_dialog_widget;
use curvebook_ui_egui::os_integration::StubPlatformClipboardAdapter;
use curvebook_ui_egui::power_wizard::{PowerEffectInputMode, PowerWizardStage, PowerWizardState};
use curvebook_ui_egui::workspace_nav::{ActiveWorkspacePane, NavigatorNestingMode};
use curvebook_ui_egui::{
    KeyModifiers, UiApp, UiThemeMode, VirtualWorkspaceFolder, dispatch_gui_action, inspect_ui_tree, inspect_ui_tree_for_metrics,
    is_desktop_host_routed_command,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::sync::Arc;

// ===========================================================================
// Graph Formatting, Axes, Export, Print, and Preferences Modals
// ===========================================================================

type BoxRes = Result<(), Box<dyn std::error::Error>>;

struct SeededFixture {
    app: UiApp,
    col_id: SheetId,
    col_gid: SheetId,
    mv_gid: SheetId,
    hm_gid: SheetId,
    layout_id: SheetId,
}

fn seed_paired_column_and_graphs() -> Result<SeededFixture, Box<dyn std::error::Error>> {
    let app = ShellFixture::new("Wave4 Modal Integration")
        .with_column(
            "col-paired",
            "Paired Assay",
            ColumnDesignHint::PairedRepeatedMeasures,
            &[("Baseline", &[10.0, 11.2, 9.6, 10.5]), ("Treated", &[14.0, 15.8, 13.5, 16.1])],
        )
        .with_graph_custom("graph-col", "Assay Plot", "col-paired", |gs| {
            gs.initialized = true;
            gs.spec.x_axis.tick_format = TickLabelFormat::Categorical(CategoricalTickSource::ColumnTitles);
        })
        .with_multiple_variables(
            "mv-data",
            "Multivariate Cohort",
            &[
                ("V1", VariableRole::Continuous),
                ("V2", VariableRole::Continuous),
                ("V3", VariableRole::Categorical),
                ("V4", VariableRole::Continuous),
            ],
            6,
            |mv| {
                for r in 0..6 {
                    let base = (r + 1) as f64;
                    mv.variables[0].cells[r] = Cell::number(base * 2.0);
                    mv.variables[1].cells[r] = Cell::number(base * 3.5);
                    mv.variables[2].cells[r] = Cell::text(if r % 2 == 0 { "Wildtype" } else { "Mutant" });
                    mv.variables[3].cells[r] = Cell::number(5.0 + base);
                }
            },
        )
        .with_graph("graph-mv", "Bubble Multivariate", "mv-data", None, true)
        .with_graph("graph-heatmap", "Correlation Heatmap", "mv-data", Some(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)), true)
        .with_layout("layout-1", "Figure Layout", LayoutSpec::default())
        .with_active_sheet("graph-col")
        .into_app();
    Ok(SeededFixture {
        app,
        col_id: SheetId::new("col-paired"),
        col_gid: SheetId::new("graph-col"),
        mv_gid: SheetId::new("graph-mv"),
        hm_gid: SheetId::new("graph-heatmap"),
        layout_id: SheetId::new("layout-1"),
    })
}

#[test]
fn change_graph_type_live_preview_and_paired_recommendation_commit() -> BoxRes {
    let SeededFixture { mut app, col_gid, .. } = seed_paired_column_and_graphs()?;
    let _ = dispatch_gui_action(
        &mut app,
        "ui.invoke_menu",
        json!({ "command_id": "ui.changeGraphType.open", "params": { "sheet_id": col_gid.as_str() } }),
    )?;

    let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
    assert!(driver.frame_meta().find_by_widget_id("graph_type.preview_pane").is_some());
    assert!(driver.frame_meta().find_by_widget_id("graph_type.compatibility_hint").ok_or("missing hint")?.label.contains("Paired"));

    for wid in ["graph_type.card.col.before_after", "graph_type.sum.median", "modal.ok"] {
        driver.click_widget_id(wid)?;
    }
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.document().graph_sheet(&col_gid).ok_or("missing graph")?.spec.kind, GraphKind::Column);
    Ok(())
}

#[test]
fn format_graph_all_three_schemas_and_unit_spinner_single_commit() -> BoxRes {
    use crate::helpers::{inspector_click, scroll_inspector_to};

    let SeededFixture { app: base_app, col_gid, mv_gid, hm_gid, .. } = seed_paired_column_and_graphs()?;

    // Schema 1: Series-Based Graph Inspector + Unit Spinner drag single-commit
    {
        let mut app = base_app.clone();
        let _ = dispatch_gui_action(
            &mut app,
            "ui.invoke_menu",
            json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": col_gid.as_str(), "tab": "data" } }),
        )?;
        app.sync_views();
        let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
        assert!(driver.frame_meta().find_by_widget_id("inspector.graph.tab.data").is_some());
        assert!(driver.frame_meta().find_by_widget_id("inspector.graph.mv.confidence_ellipses").is_none());

        scroll_inspector_to(&mut driver, "inspector.graph.symbol_size_pt")?;
        let before_undo = driver.state().app.session().undo_depth();
        let spin_rect = driver.frame_meta().find_by_widget_id("inspector.graph.symbol_size_pt").ok_or("missing spinner")?.clipped_rect;
        driver.drag(egui::pos2(spin_rect.left() + 14.0, spin_rect.center().y), egui::pos2(spin_rect.left() + 34.0, spin_rect.center().y))?;
        assert_eq!(driver.state().app.session().undo_depth(), before_undo + 1);
        assert!(driver.state().views.trailing_studio.graph_inspector.symbol_size_spinner.last_committed_value.is_some());

        assert!(
            driver.frame_meta().find_by_widget_id("inspector.graph.arr.Stacked").is_none(),
            "1-way Column chart must hide Grouped Arrangement controls"
        );
        for wid in ["inspector.graph.apply_all", "inspector.graph.orientation.horizontal"] {
            inspector_click(&mut driver, wid)?;
        }
        assert_eq!(
            driver.state().app.document().graph_sheet(&col_gid).ok_or("missing col graph")?.spec.orientation,
            curvebook_doc::CartesianOrientation::Horizontal
        );
    }

    // Schema 2: MV Channel & Layer inside Graph Inspector Advanced
    {
        let mut app = base_app.clone();
        let _ = dispatch_gui_action(
            &mut app,
            "ui.invoke_menu",
            json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": mv_gid.as_str(), "tab": "data" } }),
        )?;
        app.sync_views();
        let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
        inspector_click(&mut driver, "inspector.graph.data.advanced_toggle")?;
        for wid in ["inspector.graph.mv.confidence_ellipses", "inspector.graph.mv.convex_hulls"] {
            inspector_click(&mut driver, wid)?;
        }
        let mv_enc = driver.state().app.document().graph_sheet(&mv_gid).ok_or("mv graph")?.spec.multivariate.as_ref().ok_or("mv enc")?;
        assert!(mv_enc.show_confidence_ellipses && mv_enc.show_convex_hulls);
    }

    // Schema 3: Matrix / Aggregated Heatmap inside Graph Inspector Advanced
    {
        let mut app = base_app;
        let _ = dispatch_gui_action(
            &mut app,
            "ui.invoke_menu",
            json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": hm_gid.as_str(), "tab": "data" } }),
        )?;
        app.sync_views();
        let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
        inspector_click(&mut driver, "inspector.graph.data.advanced_toggle")?;
        inspector_click(&mut driver, "inspector.graph.heatmap.cmap")?;
        driver.click_widget_id("inspector.graph.heatmap.cmap.Cividis")?;
        inspector_click(&mut driver, "inspector.graph.heatmap.angle.45")?;
        let gs = driver.state().app.document().graph_sheet(&hm_gid).ok_or("heatmap")?;
        assert!((gs.spec.x_axis.tick_angle_deg - 45.0).abs() < 1e-6);
        let mv_enc = gs.spec.multivariate.as_ref().ok_or("heatmap color channel")?;
        assert!(matches!(mv_enc.color, ColorChannelMapping::Continuous { ramp: ColorRamp::Named { id: ColormapId::Cividis, .. }, .. }));
    }
    Ok(())
}

#[test]
fn format_axes_categorical_guard_and_additional_ticks_submodal() -> BoxRes {
    use crate::helpers::{inspector_click, inspector_set_textbox, scroll_inspector_to};

    let SeededFixture { mut app, col_gid, .. } = seed_paired_column_and_graphs()?;
    let _ = dispatch_gui_action(
        &mut app,
        "ui.invoke_menu",
        json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": col_gid.as_str(), "tab": "axes", "axis": "x" } }),
    )?;

    let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
    inspector_click(&mut driver, "inspector.graph.scale.Log10")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.guard.warning")?;
    assert!(driver.frame_meta().find_by_widget_id("inspector.graph.axes.guard.warning").is_some());
    scroll_inspector_to(&mut driver, "inspector.graph.axes.guard.confirm_btn")?;
    let btn_blocked = driver.frame_meta().find_by_widget_id("inspector.graph.axes.guard.confirm_btn").ok_or("missing confirm btn")?;
    assert!(!btn_blocked.enabled && btn_blocked.disabled_reason.is_some());
    assert!(matches!(
        driver.state().app.document().graph_sheet(&col_gid).ok_or("missing col graph")?.spec.x_axis.tick_format,
        TickLabelFormat::Categorical(_)
    ));

    inspector_click(&mut driver, "inspector.graph.axes.guard.confirm_checkbox")?;
    inspector_click(&mut driver, "inspector.graph.axes.guard.confirm_btn")?;
    let gs_x = driver.state().app.document().graph_sheet(&col_gid).ok_or("missing col graph")?;
    assert_eq!(gs_x.spec.x_axis.tick_format, TickLabelFormat::Decimal);
    assert_eq!(gs_x.spec.x_axis.segments[0].scale, GraphAxisScale::Log10);

    inspector_click(&mut driver, "inspector.graph.axes.target.Y")?;
    inspector_click(&mut driver, "inspector.graph.axes.advanced_toggle")?;

    for (wid, text) in [("inspector.graph.axes.add_tick.value", "15.5"), ("inspector.graph.axes.add_tick.label", "Cutoff")] {
        inspector_set_textbox(&mut driver, wid, text)?;
    }
    inspector_click(&mut driver, "inspector.graph.axes.add_tick.save")?;

    inspector_click(&mut driver, "inspector.graph.axes.add_tick.shaded_zone")?;
    for (wid, text) in [("inspector.graph.axes.add_tick.value", "12.0"), ("inspector.graph.axes.add_tick.end_value", "14.0")] {
        inspector_set_textbox(&mut driver, wid, text)?;
    }
    inspector_click(&mut driver, "inspector.graph.axes.add_tick.save")?;

    let gs = driver.state().app.document().graph_sheet(&col_gid).ok_or("missing col graph")?;
    assert!(gs.spec.y_axis.additional_ticks.iter().any(|t| (t.value - 15.5).abs() < 1e-6 && t.label.as_deref() == Some("Cutoff")));
    assert!(gs.spec.y_axis.thresholds.iter().any(|th| (th.value - 12.0).abs() < 1e-6 && th.shade_to == Some(14.0)));
    Ok(())
}

#[test]
fn secondary_graph_and_layout_modals_render_with_legacy_ids() -> BoxRes {
    let SeededFixture { app: base_app, col_gid, mv_gid, layout_id, .. } = seed_paired_column_and_graphs()?;

    // Pairwise Comparisons, Bubble Plot Inspector, Apply Style From
    for (label, open_fn, expected_wids, check_parity) in [
        (
            "Pairwise",
            (|a: &mut UiApp, doc: &ProjectDocument, id: &SheetId| a.canvas_dialogs.open_pairwise_comparisons(doc, id))
                as fn(&mut UiApp, &ProjectDocument, &SheetId) -> bool,
            &["pairwise.hide_non_significant", "modal.ok"][..],
            true,
        ),
        (
            "Bubble",
            |a, doc, id| a.canvas_dialogs.open_bubble_plot(doc, id),
            &["bubble.show_convex_hulls", "bubble.show_confidence_ellipses"][..],
            false,
        ),
        ("ApplyStyle", |a, doc, id| a.canvas_dialogs.open_apply_style_from(doc, id), &["apply_style.clone_palette"][..], false),
    ] {
        let mut app = base_app.clone();
        let target = if label == "Bubble" { &mv_gid } else { &col_gid };
        let doc = app.document().clone();
        assert!(open_fn(&mut app, &doc, target));
        app.sync_views();
        let drv = ShellFixture::driver_at(app, 1440.0, 600.0);
        for &wid in expected_wids {
            assert!(drv.frame_meta().find_by_widget_id(wid).is_some(), "{label}: missing `{wid}`");
        }
        if check_parity {
            assert_modal_parity(&drv, label)?;
        }
    }

    // Page Layout Composer
    let mut app = base_app;
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_page_layout_composer(&doc, &layout_id));
    app.sync_views();
    let mut drv = ShellFixture::driver_at(app, 1440.0, 600.0);
    drv.click_widget_id("layout.arrange")?;
    assert!(!drv.state().app.canvas_dialogs.page_layout.items.is_empty());
    drv.click_widget_id("modal.ok")?;
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn layout_composer_backdrop_keeps_its_callout_draft() -> BoxRes {
    let SeededFixture { mut app, layout_id, .. } = seed_paired_column_and_graphs()?;
    let doc = app.document().clone();
    assert!(app.canvas_dialogs.open_page_layout_composer(&doc, &layout_id));
    app.sync_views();
    let mut driver = ShellFixture::driver_at(app, 1440.0, 960.0);
    let backdrop = Pos2::new(20.0, 150.0);
    assert!(!driver.frame_meta().find_by_widget_id("dialog.page_layout_composer").ok_or("missing composer")?.clipped_rect.contains(backdrop));
    driver.click_widget_id("layout.callout_input")?;
    driver.type_text("Replicates from the second run")?;
    driver.click_at(backdrop)?;
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::PageLayoutComposer { .. }));
    driver.click_widget_id("layout.add_callout")?;
    driver.click_widget_id("modal.ok")?;
    let layout = driver.state().app.document().layout_sheet(&layout_id).ok_or("missing edited layout")?;
    assert!(layout.spec.items.iter().any(|item| matches!(
        item, curvebook_doc::LayoutItem::TextCallout { markdown, .. } if markdown == "Replicates from the second run"
    )));
    Ok(())
}

#[test]
fn export_conditional_formats_print_recovery_unsaved_and_find_replace() -> BoxRes {
    let SeededFixture { app: base_app, col_id, col_gid, layout_id, .. } = seed_paired_column_and_graphs()?;

    // 1. Export Figure (Graph): PDF vector gating vs PNG raster vs EMF
    {
        let mut app = base_app.clone();
        app.canvas_dialogs.open_export_figure(&col_gid);
        app.sync_views();
        let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
        for (fmt_wid, expect_enabled) in [("export.fmt.pdf", false), ("export.fmt.png", true)] {
            driver.click_widget_id(fmt_wid)?;
            assert_eq!(driver.frame_meta().find_by_widget_id("export.dpi").ok_or("export.dpi")?.enabled, expect_enabled, "{fmt_wid} dpi");
            assert_eq!(
                driver.frame_meta().find_by_widget_id("export.transparent_bg").ok_or("transparent_bg")?.enabled,
                expect_enabled,
                "{fmt_wid} bg"
            );
        }
        driver.click_widget_id("export.more_options_toggle")?;
        driver.click_widget_id("export.fmt.emf")?;
        driver.click_widget_id("modal.ok")?;
        assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    }

    // 2. Export Layout EMF
    {
        let mut app = base_app.clone();
        app.canvas_dialogs.open_export_figure(&layout_id);
        app.sync_views();
        let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
        driver.click_widget_id("export.more_options_toggle")?;
        assert_eq!(driver.frame_meta().find_by_widget_id("export.fmt.emf").ok_or("layout EMF")?.command_id.as_deref(), Some("layout.exportEmf"));
        driver.click_widget_id("export.fmt.emf")?;
        driver.click_widget_id("modal.ok")?;
        assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    }

    // 3. Print dialog
    {
        let mut app = base_app.clone();
        let doc = app.document().clone();
        app.canvas_dialogs.open_print_dialog(&doc, Some(&col_gid), vec![String::from("Lab-LaserJet")]);
        app.sync_views();
        let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
        assert!(driver.frame_meta().find_by_widget_id("print.submit_to_os").ok_or("print.submit_to_os")?.enabled);
        assert!(!driver.frame_meta().find_by_widget_id("print.bleed_pt").ok_or("print.bleed_pt")?.enabled);
        driver.click_widget_id("print.crop_marks")?;
        assert!(driver.frame_meta().find_by_widget_id("print.bleed_pt").ok_or("print.bleed_pt")?.enabled);
        driver.click_widget_id("modal.ok")?;
        assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    }

    // 4. Unsaved Changes + Find & Replace
    let mut app = base_app;
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": col_id.as_str() }));
    app.egui_views.app_modals.unsaved_changes_open = true;
    let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);
    driver.click_widget_id("dialog.button.dont_save")?;
    assert_eq!(driver.state().app.egui_views.app_modals.pending_unsaved_action, Some(UnsavedCloseAction::DontSave));

    driver.state_mut().views.app_modals.find_replace_open = true;
    driver.run_settled();
    driver.click_widget_id("find_replace.query")?;
    driver.type_text("10")?;
    driver.click_widget_id("find_replace.find")?;
    assert!(driver.state().app.egui_views.app_modals.find_replace.match_count >= 1);
    driver.click_widget_id("modal.cancel")?;
    assert!(!driver.state().app.egui_views.app_modals.find_replace_open);
    Ok(())
}

#[test]
fn preferences_5_categories_beta_locales_and_shortcut_conflict_guard() -> BoxRes {
    let SeededFixture { mut app, .. } = seed_paired_column_and_graphs()?;
    app.egui_views.app_modals.preferences_open = true;
    app.egui_views.app_modals.preferences.active_category = PreferencesCategory::Language;
    let mut driver = ShellFixture::driver_at(app, 1440.0, 600.0);

    assert_eq!(BETA_ACTIVE_LOCALES.len(), 15);
    for &loc in BETA_ACTIVE_LOCALES {
        assert!(!is_rtl_locale(loc) && driver.frame_meta().find_by_widget_id(&format!("prefs.locale.{loc}")).is_some(), "missing {loc}");
    }
    for rtl in ["ar", "he", "fa", "ur"] {
        assert!(driver.frame_meta().find_by_widget_id(&format!("prefs.locale.{rtl}")).is_none());
    }
    driver.click_widget_id("prefs.locale.ja")?;
    assert_eq!(driver.state().app.locale, "ja");

    driver.click_widget_id("edit.tab.prefs.appearance")?;
    driver.click_widget_id("prefs.appearance.theme.dark")?;
    assert_eq!(driver.state().app.theme.mode, UiThemeMode::Dark);
    for (wid, expected) in [
        ("prefs.appearance.cvd.deuteranopia", curvebook_palette::CanvasPreviewFilter::Deuteranopia),
        ("prefs.appearance.cvd.grayscale", curvebook_palette::CanvasPreviewFilter::GrayscalePrint),
        ("prefs.appearance.cvd.normal", curvebook_palette::CanvasPreviewFilter::Normal),
    ] {
        driver.click_widget_id(wid)?;
        assert_eq!(driver.state().app.preview_filter, expected);
    }

    driver.click_widget_id("edit.tab.prefs.keyboard_shortcuts")?;
    driver.click_widget_id("prefs.shortcuts.search")?;
    driver.type_text("Save")?;
    driver.click_widget_id("prefs.shortcuts.row.project.save")?;

    driver.state_mut().views.app_modals.preferences.shortcut_combo_draft = String::from("CmdOrCtrl+Z");
    driver.run_settled();
    driver.click_widget_id("prefs.shortcuts.apply")?;
    assert!(driver.state().views.app_modals.preferences.shortcut_conflict_error.is_some());
    assert!(driver.frame_meta().find_by_widget_id("prefs.shortcuts.conflict").is_some());

    let original_save_combo =
        driver.state().app.shortcuts.bindings().find(|b| b.command_id == "project.save").ok_or("missing project.save")?.active_combo.clone();
    driver.state_mut().views.app_modals.preferences.shortcut_combo_draft = String::from("Ctrl+Alt+Y");
    driver.run_settled();
    driver.click_widget_id("prefs.shortcuts.apply")?;
    assert!(driver.state().views.app_modals.preferences.shortcut_conflict_error.is_none());
    assert_eq!(
        driver
            .state()
            .views
            .app_modals
            .preferences
            .staged_shortcuts
            .as_ref()
            .and_then(|s| s.get("project.save"))
            .ok_or("missing staged")?
            .active_combo,
        "Ctrl+Alt+Y"
    );
    assert_eq!(driver.state().app.shortcuts.active_combo("project.save"), Some(original_save_combo.as_str()));

    driver.click_widget_id("modal.ok")?;
    assert!(!driver.state().app.egui_views.app_modals.preferences_open);
    assert_eq!(driver.state().app.shortcuts.active_combo("project.save"), Some("Ctrl+Alt+Y"));
    Ok(())
}

#[test]
fn all_beta_locales_pass_640x420_and_1440x600_non_overlap_and_backdrop_capture() -> BoxRes {
    let SeededFixture { app: base_app, col_id, col_gid, .. } = seed_paired_column_and_graphs()?;
    assert_eq!(BETA_LOCALE_CODES.len(), 15);

    for locale in BETA_LOCALE_CODES {
        for [w_pt, h_pt] in [[640.0_f64, 420.0], [1440.0, 600.0]] {
            let mut app_cgt = base_app.clone();
            assert_eq!(app_cgt.set_locale(locale), locale);
            let _ = dispatch_gui_action(
                &mut app_cgt,
                "ui.invoke_menu",
                json!({ "command_id": "ui.changeGraphType.open", "params": { "sheet_id": col_gid.as_str() } }),
            )?;
            app_cgt.sync_views();
            let mut drv_cgt = ShellFixture::driver_at(app_cgt, w_pt, h_pt);
            assert_modal_parity(&drv_cgt, &format!("ChangeGraphType `{locale}` @ {w_pt}x{h_pt}"))?;
            let outside = egui::pos2(4.0, (h_pt as f32) * 0.5);
            drv_cgt.wheel_at(outside, egui::vec2(0.0, -80.0))?;
            drv_cgt.click_at(outside)?;
            assert!(drv_cgt.state().outside_click_captured && drv_cgt.state().outside_wheel_captured);

            let mut app_pr = base_app.clone();
            let _ = app_pr.execute_command("sheet.select", json!({ "sheet_id": col_id.as_str() }));
            assert_eq!(app_pr.set_locale(locale), locale);
            app_pr.egui_views.app_modals.preferences_open = true;
            app_pr.sync_views();
            assert_clean_parity(&ShellFixture::driver_at(app_pr, w_pt, h_pt), &format!("Preferences `{locale}` @ {w_pt}x{h_pt}"))?;
        }
    }

    let mut app_ak = base_app;
    let doc_ak = app_ak.document().clone();
    assert!(app_ak.canvas_dialogs.open_pairwise_comparisons(&doc_ak, &col_gid));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (mut views, mut meta, mut intents) = (EguiShellViewState::default(), FrameInspectMeta::default(), PendingUiIntents::new());
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 420.0))), ..Default::default() },
        |ui| {
            let _ = render_egui_shell_frame(ui, &app_ak, &mut views, &mut meta, &mut intents);
        },
    );
    out.textures_delta.clear();
    check_accesskit_scrollbar_non_overlap(out.platform_output.accesskit_update.as_ref().ok_or("expected AccessKit TreeUpdate")?)?;
    Ok(())
}

#[test]
fn aud_07_09_and_10_13_15_17_18_22_31_43_44_and_13_16_17_graph_and_app_modals() -> BoxRes {
    use crate::common::{set_textbox, sync_app_to_driver};
    use crate::helpers::{make_commit_driver, seed_column_app, seed_mv_app};
    use curvebook_doc::{AnalysisKind, OneWayMethod, SubcolumnMode, XyTable};
    use curvebook_tools::GridCellCoord;
    use curvebook_ui_egui::control_io::host_routing::commit_active_modal_dialog;
    use curvebook_ui_egui::egui_shell::UiIntent;
    use curvebook_ui_egui::{StubPlatformClipboardAdapter, handle_control_line, normalize_shortcut_combo};
    use std::sync::Arc;

    // 1. AUD-07-09: FormatSelectedPoints cross-sheet brush isolation & brushed commit fallback.
    let mut bdoc = ProjectDocument::new("Brush")?;
    let mut xy1 = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    let mut xy2 = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    for r in 0..3 {
        (xy1.x_cells[r][0], xy1.data_sets[0].cells[r][0], xy2.x_cells[r][0], xy2.data_sets[0].cells[r][0]) =
            (Cell::number(r as f64), Cell::number((r + 1) as f64), Cell::number(r as f64), Cell::number((r + 10) as f64));
    }
    let ds1 = DataSheet::new("ds-a", "A", TableArchetype::Xy(xy1))?;
    let mut g1 = GraphSheet::new_uninitialized_for_data("g-a", &ds1)?;
    g1.initialized = true;
    bdoc.data_sheets.extend([ds1, DataSheet::new("ds-b", "B", TableArchetype::Xy(xy2))?]);
    bdoc.graph_sheets.push(g1);
    bdoc.active_sheet_id = Some(SheetId::new("g-a"));
    let mut bapp = UiApp::from_session(Session::from_document(bdoc));
    bapp.brush_from_grid_cell(&SheetId::new("ds-b"), GridCellCoord::new(2, 0, 0));
    let r_open: serde_json::Value =
        serde_json::from_str(&handle_control_line(&mut bapp, r#"{"id":1,"method":"ui.formatPoints.open","params":{"sheet_id":"g-a"}}"#))?;
    assert_eq!(r_open["result"]["selected_count"], json!(0));
    bapp.brush_from_grid_cell(&SheetId::new("ds-a"), GridCellCoord::new(1, 0, 0));
    let __doc_snap = bapp.document().clone();
    bapp.canvas_dialogs.open_format_selected_points_with_subcols(&__doc_snap, &SheetId::new("g-a"), Vec::new());
    bapp.canvas_dialogs.format_points.hidden = Some(true);
    assert!(commit_active_modal_dialog(&mut bapp, |_, _| Ok(Default::default()))?.handled);
    assert!(!bapp.document().graph_sheet(&SheetId::new("g-a")).ok_or("g-a")?.spec.point_overrides.is_empty());

    // 2. AUD-10-15/44/17/18/22/43: Preferences shortcut capture, About/Feedback clipboard, REML compare_against_control, Manage Variables 64-undo + staging + frozen, ImportProjectMode & ExportFigure EMF failure/success.
    let mut ap = UiApp::new();
    let __shortcuts_snap = ap.shortcuts.clone();
    ap.egui_views.app_modals.open_preferences(&__shortcuts_snap, Some(PreferencesCategory::KeyboardShortcuts));
    let __first_cmd = ap.shortcuts.bindings().next().unwrap().command_id.clone();
    ap.egui_views.app_modals.preferences.selected_shortcut_command = Some(__first_cmd);
    ap.egui_views.app_modals.preferences.shortcut_capture_armed = true;
    let mut dp = make_commit_driver(ap);
    dp.press_egui_key(egui::Key::K, egui::Modifiers::COMMAND);
    let cap = dp.state().views.app_modals.preferences.shortcut_combo_draft.clone();
    assert!(!cap.contains("CmdOrCtrl") && normalize_shortcut_combo(&cap).is_ok());

    let stub = Arc::new(StubPlatformClipboardAdapter::default());
    let url_stub = Arc::new(curvebook_ui_egui::os_integration::StubPlatformUrlOpener::new());
    let mut aclip = UiApp::new();
    aclip.human_path_only = true;
    aclip.set_clipboard_adapter(stub.clone());
    aclip.set_url_opener(url_stub.clone());
    aclip.canvas_dialogs.active_dialog = ActiveDialog::About;
    let mut dclip = make_commit_driver(aclip);
    dclip.click_widget_id("dialog.about.github_link")?;
    assert_eq!(dclip.state().app.canvas_dialogs.active_dialog, ActiveDialog::About);
    assert_eq!(url_stub.last_url().as_deref(), Some(curvebook_doc::CURVEBOOK_CITATION.repository_url));
    assert!(stub.last_text().is_none(), "About GitHub link must not write unsolicited data to clipboard");
    dclip.click_widget_id("dialog.about.help_email")?;
    assert_eq!(url_stub.last_url().as_deref(), Some(curvebook_ui_egui::os_integration::HELP_MAILTO_URL));

    let (mut aav, sav) = seed_column_app(&[("A", &[1.0, 2.0]), ("B", &[4.0, 5.0]), ("C", &[7.0, 8.0])], ColumnDesignHint::PairedRepeatedMeasures);
    let avid = SheetId::new(
        aav.execute_command("analysis.run", json!({ "source_sheet_id": sav.as_str(), "kind": "one_way_anova" }))?.payload["sheet_id"]
            .as_str()
            .ok_or("id")?,
    );
    let __doc_snap = aav.document().clone();
    assert!(aav.canvas_dialogs.open_edit_parameters(&__doc_snap, &avid));
    if let Some(d) = aav.canvas_dialogs.edit_params.draft.as_mut()
        && let AnalysisKind::OneWayAnova(a) = &mut d.kind
    {
        (a.method, a.mixed_effects_reml) = (OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }, true);
    }
    aav.canvas_dialogs.edit_params.paired_or_matched = true;
    let mut dav = make_commit_driver(aav);
    dav.click_widget_id("edit.tab.multiple_comparisons")?;
    assert!(!dav.frame_meta().find_by_widget_id("edit.compare_against_control").unwrap().enabled);

    let (mut amv, smv) = seed_mv_app(3, 4);
    for i in 0..70usize {
        amv.execute_command("table.setTitles", json!({ "sheet_id": smv.as_str(), "col": 2, "title": format!("S{i}") }))?;
    }
    assert_eq!(amv.session().undo_depth(), 64);
    (amv.grid.variables_dialog.open, amv.grid.variables_dialog.selected_column) = (true, Some(1));
    let mut dmv = make_commit_driver(amv);
    for wid in ["mv_formula.vars.role.categorical", "modal.cancel"] {
        dmv.click_widget_id(wid)?;
    }
    assert!(
        matches!(&dmv.state().app.document().data_sheet(&smv).unwrap().archetype, TableArchetype::MultipleVariables(m) if m.variables[1].role == VariableRole::Continuous)
    );
    (dmv.state_mut().app.grid.variables_dialog.open, dmv.state_mut().app.grid.variables_dialog.selected_column) = (true, Some(0));
    sync_app_to_driver(&mut dmv);
    set_textbox(&mut dmv, "mv_formula.vars.title_input", "ArmR")?;
    dmv.click_widget_id("mv_formula.vars.col.1")?;
    set_textbox(&mut dmv, "mv_formula.vars.title_input", "DoseR")?;
    dmv.click_widget_id("modal.ok")?;
    assert!(
        matches!(&dmv.state().app.document().data_sheet(&smv).unwrap().archetype, TableArchetype::MultipleVariables(m) if m.variables[0].title == "ArmR" && m.variables[1].title == "DoseR")
    );
    dmv.state_mut().app.execute_command("sheet.freeze", json!({ "sheet_id": smv.as_str() }))?;
    dmv.state_mut().app.grid.variables_dialog.open = true;
    sync_app_to_driver(&mut dmv);
    assert!(
        !dmv.frame_meta().find_by_widget_id("mv_formula.vars.title_input").unwrap().enabled
            && !dmv.frame_meta().find_by_widget_id("mv_formula.vars.order.reversed").unwrap().enabled
    );

    let mut aipm = UiApp::new();
    aipm.canvas_dialogs.active_dialog = ActiveDialog::ImportProjectMode {
        command_id: "table.importPrism".into(),
        path: "/nonexistent/rem_missing.prism".into(),
        has_unsaved_changes: false,
    };
    let mut dipm = make_commit_driver(aipm);
    dipm.click_widget_id("import_project_mode.merge")?;
    assert!(matches!(dipm.state().app.canvas_dialogs.active_dialog, ActiveDialog::ImportProjectMode { .. }));

    let mut aexp = UiApp::new();
    let ls_id =
        SheetId::new(aexp.execute_command("layout.create", json!({ "sheet_id": "ls-rem", "title": "L" }))?.payload["sheet_id"].as_str().ok_or("id")?);
    aexp.canvas_dialogs.open_export_figure(&SheetId::new("gs-missing"));
    aexp.canvas_dialogs.export_figure.format = ExportFigureFormat::Emf;
    let mut fi = PendingUiIntents::new();
    fi.push(UiIntent::DialogButtonAction { action: "ok".into() });
    assert!(
        fi.commit_if_settled(&mut aexp, false).is_err()
            && matches!(aexp.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. })
            && aexp.canvas_dialogs.export_figure.format == ExportFigureFormat::Emf
            && aexp.saved_export_figure_default().is_none()
    );
    let mut fi2 = PendingUiIntents::new();
    fi2.push_engine("graph.exportEmf", json!({ "sheet_id": "gs-missing" }));
    fi2.push(UiIntent::SaveExportFigureDefault);
    fi2.push(UiIntent::CloseAllModals);
    assert!(
        fi2.commit_all_if_settled(&mut aexp, false).first_error().is_some()
            && matches!(aexp.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. })
            && aexp.canvas_dialogs.export_figure.format == ExportFigureFormat::Emf
            && aexp.saved_export_figure_default().is_none()
    );
    aexp.canvas_dialogs.open_export_figure(&ls_id);
    let mut oki = PendingUiIntents::new();
    oki.push(UiIntent::DialogButtonAction { action: "ok".into() });
    assert!(
        oki.commit_if_settled(&mut aexp, false).is_ok()
            && aexp.canvas_dialogs.active_dialog == ActiveDialog::None
            && aexp.saved_export_figure_default().is_some_and(|saved| saved.format == ExportFigureFormat::Emf)
    );
    Ok(())
}

#[test]
fn aud_10_13_31_and_13_16_17_format_axes_overlays_and_heatmap_graph_modals() -> BoxRes {
    use crate::helpers::{inspector_click, make_commit_driver, scroll_inspector_to, seed_mv_app, seed_xy_app};
    use curvebook_doc::{AnalysisKind, DemingErrorSpec, FramePreset, LinearRegressionSpec, SimpleLogisticSpec};

    // 3. AUD-10-13/31 & AUD-13-16/17: Inspector Y2+PlainBoxed, SimpleLogistic+Deming overlays, Heatmap Inspector.
    let (mut axy, sxy) = seed_xy_app(&[1.0, 2.0, 3.0, 4.0, 5.0], &[0.0, 0.0, 1.0, 1.0, 1.0]);
    let gid = SheetId::new(
        axy.execute_command("graph.create", json!({ "data_sheet_id": sxy.as_str(), "kind": "xy" }))?.payload["sheet_id"].as_str().ok_or("id")?,
    );
    axy.execute_command("analysis.run", json!({ "sheet_id": "r-sl", "title": "Simple Logistic Fit", "source_sheet_id": sxy.as_str(), "kind": serde_json::to_value(AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default()))? }))?;
    axy.execute_command("analysis.run", json!({ "sheet_id": "r-dem", "title": "Deming Fit", "source_sheet_id": sxy.as_str(), "kind": serde_json::to_value(AnalysisKind::LinearRegression(LinearRegressionSpec { deming_model_ii: true, deming_error: DemingErrorSpec::EqualError, ..Default::default() }))? }))?;
    let _ = dispatch_gui_action(
        &mut axy,
        "ui.invoke_menu",
        json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": gid.as_str(), "tab": "axes", "axis": "y2" } }),
    )?;
    let mut dxy = make_commit_driver(axy);
    inspector_click(&mut dxy, "inspector.graph.axes.enable_y2")?;
    let u0 = dxy.state().app.session().undo_depth();
    inspector_click(&mut dxy, "inspector.graph.frame.PlainBoxed")?;
    assert_eq!(
        (dxy.state().app.session().undo_depth(), dxy.state().app.document().graph_sheet(&gid).unwrap().spec.frame_preset),
        (u0 + 1, FramePreset::PlainBoxed)
    );

    dxy.click_widget_id("inspector.graph.tab.data")?;
    inspector_click(&mut dxy, "inspector.graph.data.advanced_toggle")?;
    scroll_inspector_to(&mut dxy, "inspector.graph.overlay.attach.0")?;
    let lbls: Vec<String> =
        dxy.frame_meta().entries.iter().filter(|n| n.widget_id.starts_with("inspector.graph.overlay.attach.")).map(|n| n.label.clone()).collect();
    assert!(lbls.iter().any(|l| l.contains("Simple Logistic")) && lbls.iter().any(|l| l.contains("Deming")));

    let (mut ahm, shm) = seed_mv_app(4, 6);
    let cid = SheetId::new(
        ahm.execute_command("analysis.run", json!({ "source_sheet_id": shm.as_str(), "kind": "correlation_matrix" }))?.payload["sheet_id"]
            .as_str()
            .ok_or("id")?,
    );
    let hgid = SheetId::new(
        ahm.execute_command(
            "graph.create",
            json!({ "data_sheet_id": cid.as_str(), "kind": GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap), "initialized": true }),
        )?
        .payload["sheet_id"]
            .as_str()
            .ok_or("id")?,
    );
    let _ = dispatch_gui_action(
        &mut ahm,
        "ui.invoke_menu",
        json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": hgid.as_str(), "tab": "data" } }),
    )?;
    let mut dhm = make_commit_driver(ahm);
    inspector_click(&mut dhm, "inspector.graph.data.advanced_toggle")?;
    inspector_click(&mut dhm, "inspector.graph.heatmap.cmap")?;
    dhm.click_widget_id("inspector.graph.heatmap.cmap.Viridis")?;
    assert!(dhm.state().last_intent_error.is_none());
    Ok(())
}

// ===========================================================================
// Pairwise Comparisons, Bubble Plot, PCR, Format Axes, Command Palette, and Power Atomicity
// ===========================================================================

fn pw_rec(a: usize, b: usize, diff: f64, p: f64, sig: bool) -> PairwiseComparisonRecord {
    PairwiseComparisonRecord {
        group_a: a,
        group_b: b,
        label_a: format!("G{a}"),
        label_b: format!("G{b}"),
        estimate_diff: Some(diff),
        raw_p_or_q: p,
        is_fdr_q: false,
        significant: sig,
    }
}

fn cell_f64(cell: &ResultCell) -> f64 {
    cell.as_f64().unwrap_or_else(|| panic!("expected numeric cell, got {cell:?}"))
}

#[test]
fn fa_sec14_01_pairwise_clear_all_multi_bracket_and_style_edits_persist() {
    let (mut doc, _) = seed_column_doc(
        "SEC14-01 Pairwise",
        "ds-pw",
        "Groups",
        ColumnDesignHint::UnpairedReplicates,
        &[("G0", &[10.0, 11.0, 12.0, 13.0]), ("G1", &[20.0, 21.0, 22.0, 23.0]), ("G2", &[35.0, 36.0, 37.0, 38.0])],
    )
    .unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-pw", doc.data_sheet(&"ds-pw".into()).unwrap()).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();

    let mut res_spec = AnalysisSpec::new("res-pw", "ds-pw", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    res_spec.selected_data_sets = vec![0, 1, 2];
    let mut rs = ResultSheet::new(res_spec).unwrap();
    rs.pairwise_comparisons = vec![pw_rec(0, 1, -10.0, 0.01, true), pw_rec(0, 2, -25.0, 0.001, true), pw_rec(1, 2, -15.0, 0.25, false)];
    doc.add_result_sheet(rs).unwrap();

    // 1. Fresh single-bracket auto-add uses `graph.addComparisonBrackets`.
    let mut pw_single = PairwiseComparisonsState::default();
    pw_single.sync_from_graph(&gs, &doc);
    pw_single.selected_result_sheet_id = Some("res-pw".into());
    pw_single.brackets.push(PairwiseBracketSpec {
        result_sheet_id: "res-pw".into(),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: false,
        stroke_width_pt: 0.9,
        font_size_pt: 9.0,
        bracket_step_pt: 12.0,
    });
    pw_single.brackets_dirty = true;
    assert_eq!(pw_single.commit_intents()[0].command_id, "graph.addComparisonBrackets");

    // 2. Multi-bracket + style/label/hide edit emits `graph.setSpec` retaining all brackets.
    let mut sess = Session::from_document(doc);
    for group_b in [1, 2] {
        sess.execute("graph.addComparisonBrackets", json!({ "sheet_id": "g-pw", "result_sheet_id": "res-pw", "group_a": 0, "group_b": group_b }))
            .unwrap();
    }
    gs = sess.document().graph_sheet(&"g-pw".into()).unwrap().clone();
    assert_eq!(gs.spec.comparisons.len(), 2);

    let mut pw = PairwiseComparisonsState::default();
    pw.sync_from_graph(&gs, sess.document());
    assert!(pw.had_brackets_on_graph);
    pw.bracket_style = BracketStyle::CurlyBrace;
    pw.label_mode = BracketLabelMode::NumericPOrQ;
    pw.hide_non_significant = true;
    pw.brackets_dirty = true;
    for intent in pw.commit_intents() {
        sess.execute(&intent.command_id, intent.params).unwrap();
    }
    let updated_gs = sess.document().graph_sheet(&"g-pw".into()).unwrap();
    assert_eq!(updated_gs.spec.comparisons.len(), 2);
    assert!(
        updated_gs
            .spec
            .comparisons
            .iter()
            .all(|b| { b.style == BracketStyle::CurlyBrace && b.label_mode == BracketLabelMode::NumericPOrQ && b.hide_if_non_significant })
    );

    // 3. Clearing ALL brackets emits `graph.setSpec` with empty `comparisons`.
    pw.sync_from_graph(updated_gs, sess.document());
    pw.brackets.clear();
    pw.brackets_dirty = true;
    let clear = pw.commit_intents();
    assert_eq!((clear.len(), clear[0].command_id.as_str()), (1, "graph.setSpec"));
    sess.execute(&clear[0].command_id, clear[0].params.clone()).unwrap();
    assert!(sess.document().graph_sheet(&"g-pw".into()).unwrap().spec.comparisons.is_empty());
}

#[test]
fn fa_sec14_02_bubble_plot_preserves_x_level_order_override() {
    let mut mv = MultipleVariablesTable::new(3, 4).unwrap();
    mv.variables[0].role = VariableRole::Categorical;
    for (r, lvl) in ["High", "Mid", "Low", "High"].into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(lvl);
        mv.variables[1].cells[r] = Cell::number((r + 1) as f64);
        mv.variables[2].cells[r] = Cell::number((r + 2) as f64);
    }
    let ds = DataSheet::new("ds-mv", "MV", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-mv", &ds).unwrap();
    let override_order = LevelOrderSpec { order: LevelOrderKind::Explicit(vec!["High".into(), "Mid".into(), "Low".into()]), reversed: true };
    gs.spec.kind = GraphKind::MultipleVariables;
    gs.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(PaletteId::OkabeIto.color_at(0)),
        size: SizeChannelMapping::Constant { radius_pt: 5.0 },
        label_column: None,
        x_level_order_override: Some(override_order.clone()),
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });

    let mut doc = ProjectDocument::new("SEC14-02 Bubble").unwrap();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs.clone()).unwrap();

    let mut bp = BubblePlotInspectorState::default();
    bp.sync_from_graph(&gs, &doc);
    assert_eq!(bp.x_level_order_override, Some(override_order.clone()));
    bp.show_convex_hulls = true;
    let intent = bp.commit_intent().unwrap();
    let mut sess = Session::from_document(doc);
    sess.execute(&intent.command_id, intent.params).unwrap();
    let saved = sess.document().graph_sheet(&"g-mv".into()).unwrap().spec.multivariate.as_ref().unwrap();
    assert!(saved.show_convex_hulls && saved.x_level_order_override == Some(override_order));
}

#[test]
fn fa_sec14_03_pcr_end_to_end_distinct_from_pca_with_leakage_guard_and_methods_report() {
    let mut mv = MultipleVariablesTable::new(5, 8).unwrap();
    for (c, t) in ["X1", "X2", "X3", "ResponseY", "GroupCat"].into_iter().enumerate() {
        mv.variables[c].title = t.into();
    }
    mv.variables[4].lock_role(VariableRole::Categorical);
    let data = [
        [1.0, 2.1, 0.5, 9.2],
        [2.0, 4.0, 1.1, 15.1],
        [3.0, 6.2, 1.4, 21.8],
        [4.0, 7.9, 2.2, 27.6],
        [5.0, 10.1, 2.5, 34.4],
        [6.0, 12.0, 3.1, 40.3],
        [7.0, 13.8, 3.8, 46.7],
        [8.0, 16.2, 4.0, 53.1],
    ];
    for (r, row) in data.iter().enumerate() {
        for c in 0..4 {
            mv.variables[c].cells[r] = Cell::number(row[c]);
        }
        mv.variables[4].cells[r] = Cell::text(if r % 2 == 0 { "A" } else { "B" });
    }
    let ds = DataSheet::new("mv-pcr", "Cohort", TableArchetype::MultipleVariables(mv)).unwrap();

    // 1. PCA vs PCR titles, R^2, back-transformed coefficients, and direct PCA eigen oracle.
    let run_pca = |id: &str, outcome: Option<usize>| {
        let mut spec = AnalysisSpec::new(
            id,
            "mv-pcr",
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: outcome,
                retention_rule: Default::default(),
                emit_extra_matrices: false,
            }),
        )
        .unwrap();
        spec.selected_data_sets = vec![0, 1, 2];
        let title = spec.effective_title().to_owned();
        (title, run_analysis(&ds, &spec).unwrap())
    };
    let (pca_title, pca_res) = run_pca("res-pca", None);
    assert_eq!(pca_title, "Principal component analysis");
    assert!(result_scalar(&pca_res, "PCR R squared").is_err());

    let (pcr_title, pcr_res) = run_pca("res-pcr", Some(3));
    assert_eq!(pcr_title, "Principal component regression");
    let r2 = result_scalar(&pcr_res, "PCR R squared").unwrap();
    assert!(r2 > 0.99 && r2 <= 1.0 + 1e-12, "unexpected PCR R^2: {r2}");

    let pred_tab = pcr_res.tabs.iter().find(|t| t.id == "pcr-predictors").unwrap();
    let diag_tab = pcr_res.tabs.iter().find(|t| t.id == "pcr-diagnostics").unwrap();
    let coefs: [f64; 4] = std::array::from_fn(|i| cell_f64(&pred_tab.rows[i][0]));
    for (r, row) in data.iter().enumerate() {
        let yhat = coefs[0] + coefs[1] * row[0] + coefs[2] * row[1] + coefs[3] * row[2];
        assert!((yhat - cell_f64(&diag_tab.rows[r][1])).abs() < 1e-9);
    }
    let flat_x: Vec<f64> = data.iter().flat_map(|row| row[..3].iter().copied()).collect();
    let direct_pca = pca_analysis(&DenseMatrix::from_row_major(8, 3, flat_x).unwrap(), &["X1".into(), "X2".into(), "X3".into()], true, None).unwrap();
    assert!((result_scalar(&pcr_res, "PC1 eigenvalue").unwrap() - direct_pca.eigenvalues[0]).abs() < 1e-10);

    // 2. AnalyzeDialogState `toggle_variable`, leakage guard, and non-PCR pass-through.
    let mut az = AnalyzeDialogState::default();
    az.open_for_data_sheet(&ds);
    az.select_catalog_entry("stats.pcr");
    az.toggle_variable(0);
    az.toggle_variable(1);
    assert_eq!((&az.mv_corr.pca_predictors, &az.selected_data_sets), (&vec![0, 1], &vec![0, 1]));
    az.select_pcr_outcome(3).unwrap();
    az.toggle_variable(3);
    assert_eq!((&az.mv_corr.pca_predictors, az.mv_corr.pcr_outcome_column), (&vec![0, 1, 3], None));
    az.toggle_variable(3);

    az.set_pca_predictors(vec![0, 1, 2]);
    assert!(az.select_pcr_outcome(1).is_err(), "PCR outcome must reject predictor column leakage");
    let mut reg_az = AnalyzeDialogState::default();
    reg_az.open_for_data_sheet(&ds);
    reg_az.select_catalog_entry("stats.multiple_regression");
    reg_az.selected_data_sets = vec![0, 1, 2];
    reg_az.explicit_response_column = Some(2);
    assert_eq!(reg_az.mv_corr.pcr_outcome_column, None);

    az.select_pcr_outcome(3).unwrap();
    let built_kind = az.build_analysis_kind().unwrap();
    assert!(matches!(built_kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: Some(3), .. })));

    // 3. Engine run, methods report, EditAnalysisParametersState reopen/clear roundtrip.
    let mut doc = ProjectDocument::new("SEC14-03 Engine").unwrap();
    doc.add_data_sheet(ds).unwrap();
    let mut sess = Session::from_document(doc);
    let run_out = sess.execute("analysis.run", json!({ "source_sheet_id": "mv-pcr", "sheet_id": "res-pcr-1", "kind": built_kind })).unwrap();
    assert_eq!(run_out.payload["sheet_id"], json!("res-pcr-1"));

    let rep = sess.execute("result.generateReport", json!({ "result_sheet_id": "res-pcr-1", "format": "plain" })).unwrap();
    let rep_text = rep.payload["report"].as_str().unwrap();
    assert!(rep_text.contains("Principal component regression") && rep_text.contains("ResponseY"));

    let rs_saved = sess.document().result_sheet(&"res-pcr-1".into()).unwrap().clone();
    let mut ep = EditAnalysisParametersState::default();
    ep.open_for_result(&rs_saved);
    assert_eq!(ep.mv_corr.pcr_outcome_column, Some(3));
    ep.select_pcr_outcome(3).unwrap();
    assert_eq!(ep.mv_corr.pcr_outcome_column, None);
    let upd = ep.commit_intent().unwrap();
    assert_eq!(upd.params["pcr_outcome_column"], Value::Null);
    sess.execute(&upd.command_id, upd.params).unwrap();
    let updated_rs = sess.document().result_sheet(&"res-pcr-1".into()).unwrap();
    assert!(matches!(updated_rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: None, .. })));
    assert!(result_scalar(updated_rs, "PCR R squared").is_err());
}

#[test]
fn fa_sec14_04_edit_params_contingency_reopen_sync_and_paired_graph_differences() {
    let mut ct = ContingencyTable::new(2, 2).unwrap();
    for (r, c, v) in [(0, 0, 20.0), (0, 1, 5.0), (1, 0, 10.0), (1, 1, 25.0)] {
        ct.data_sets[c].cells[r][0] = Cell::number(v);
    }
    let ds_ct = DataSheet::new("ct-1", "2x2", TableArchetype::Contingency(ct)).unwrap();
    let rs_ct = ResultSheet::new(
        AnalysisSpec::new("res-ct", "ct-1", AnalysisKind::Contingency(ContingencySpec { compute_odds_and_risk_ratios: true, ..Default::default() }))
            .unwrap(),
    )
    .unwrap();

    let mut ep = EditAnalysisParametersState::default();
    ep.open_for_result(&rs_ct);
    assert!(ep.contingency_odds_ratio_checked && ep.contingency_relative_risk_checked);
    assert!(matches!(ep.draft.as_ref().unwrap().kind, AnalysisKind::Contingency(ContingencySpec { compute_odds_and_risk_ratios: true, .. })));

    let (mut doc, _) = seed_column_doc(
        "SEC14-04 TwoGroup",
        "ds-tg",
        "Paired",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("A", &[10.0, 11.0, 12.0, 13.0]), ("B", &[14.0, 16.5, 19.0, 21.5])],
    )
    .unwrap();
    doc.add_data_sheet(ds_ct).unwrap();
    let make_tg = |id: &str, method: TwoGroupMethod| {
        ResultSheet::new(AnalysisSpec::new(id, "ds-tg", AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() })).unwrap())
            .unwrap()
    };
    ep.open_for_result(&make_tg("res-mw", TwoGroupMethod::MannWhitneyU));

    let rs_paired = make_tg("res-p", TwoGroupMethod::PairedT);
    doc.add_result_sheet(rs_paired.clone()).unwrap();
    ep.open_for_result(&rs_paired);
    ep.graph_differences = true;
    let intents = ep.commit_intents(Some(&doc));
    assert!(intents.iter().any(|i| i.command_id == "graph.create"));
    let mut sess = Session::from_document(doc);
    for i in intents {
        sess.execute(&i.command_id, i.params).unwrap();
    }
    assert!(
        sess.document().graph_sheets.iter().any(|g| g
            .spec
            .series
            .iter()
            .any(|s| matches!(s.gdo, curvebook_doc::GraphicalDataObject::BeforeAfterLines { .. })))
    );

    ep.set_paired_or_matched(false);
    assert!(!ep.graph_differences);
}

#[test]
fn fa_sec14_05_format_axes_preserves_multi_axis_edits_and_y2_across_tab_switches() {
    use crate::common::make_shell_driver;
    use crate::helpers::{inspector_click, inspector_set_textbox, inspector_set_textbox_commit};
    use curvebook_ui_egui::ViewportMetrics;

    let ds = DataSheet::new("d-ax", "Assay", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).unwrap())).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-ax", &ds).unwrap();
    gs.initialized = true;
    let mut doc = ProjectDocument::new("SEC14-05 Axes").unwrap();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs).unwrap();
    doc.active_sheet_id = Some("g-ax".into());

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 760.0, 1.0));
    driver.click_widget_id("inspector.graph.tab.axes").unwrap();

    // Edit X axis: title, Log10 scale, bounds 1..1000
    inspector_click(&mut driver, "inspector.graph.axes.target.X").unwrap();
    inspector_set_textbox_commit(&mut driver, "inspector.graph.axes.title", "Dose (nM)").unwrap();
    inspector_click(&mut driver, "inspector.graph.scale.Log10").unwrap();
    inspector_set_textbox_commit(&mut driver, "inspector.graph.axes.min", "1").unwrap();
    inspector_set_textbox_commit(&mut driver, "inspector.graph.axes.max", "1000").unwrap();

    // Switch to Y axis: title + major tick interval
    inspector_click(&mut driver, "inspector.graph.axes.target.Y").unwrap();
    inspector_set_textbox_commit(&mut driver, "inspector.graph.axes.title", "Response (%)").unwrap();
    inspector_set_textbox_commit(&mut driver, "inspector.graph.axes.major_tick_interval", "25").unwrap();

    // Enable Y2 axis, set title + add threshold in Advanced
    inspector_click(&mut driver, "inspector.graph.axes.target.Y2").unwrap();
    inspector_click(&mut driver, "inspector.graph.axes.enable_y2").unwrap();
    inspector_set_textbox_commit(&mut driver, "inspector.graph.axes.title", "Normalized Y2").unwrap();
    inspector_click(&mut driver, "inspector.graph.axes.advanced_toggle").unwrap();
    inspector_set_textbox(&mut driver, "inspector.graph.axes.add_tick.value", "42").unwrap();
    inspector_set_textbox(&mut driver, "inspector.graph.axes.add_tick.label", "EC50").unwrap();
    inspector_click(&mut driver, "inspector.graph.axes.add_tick.show_line").unwrap();
    inspector_click(&mut driver, "inspector.graph.axes.add_tick.save").unwrap();

    // Switch back to X and verify all three axes persisted cleanly.
    inspector_click(&mut driver, "inspector.graph.axes.target.X").unwrap();
    let saved = driver.state().app.document().graph_sheet(&"g-ax".into()).unwrap();
    assert_eq!((saved.spec.x_axis.title.as_str(), saved.spec.x_axis.segments[0].scale), ("Dose (nM)", GraphAxisScale::Log10));
    assert_eq!((saved.spec.y_axis.title.as_str(), saved.spec.y_axis.segments[0].major_tick_interval), ("Response (%)", Some(25.0)));
    assert_eq!(saved.spec.frame_preset, FramePreset::DualYSecondaryRight);
    let y2 = saved.spec.y2_axis.as_ref().unwrap();
    assert_eq!((y2.title.as_str(), y2.thresholds.len()), ("Normalized Y2", 1));

    // Disable Y2 in Advanced and verify cleared.
    inspector_click(&mut driver, "inspector.graph.axes.target.Y2").unwrap();
    inspector_click(&mut driver, "inspector.graph.axes.disable_y2").unwrap();
    assert!(driver.state().app.document().graph_sheet(&"g-ax".into()).unwrap().spec.y2_axis.is_none());
}

#[test]
fn fa_sec14_07_grid_cmd_deselect_single_cell_and_row_and_navigate_clears_stale_discontiguous() {
    let (doc, sid) = seed_column_doc(
        "SEC14-07 Grid",
        "ds-sel",
        "Sel",
        ColumnDesignHint::UnpairedReplicates,
        &[("A", &[0.0, 10.0, 20.0, 30.0]), ("B", &[1.0, 11.0, 21.0, 31.0]), ("C", &[2.0, 12.0, 22.0, 32.0])],
    )
    .unwrap();
    let ds = doc.data_sheet(&sid).unwrap();
    let (c00, c10, c21) = (GridCellCoord::new(0, 0, 0), GridCellCoord::new(1, 0, 0), GridCellCoord::new(2, 1, 0));

    let mut grid = GridViewState::default();
    grid.select_single_for_sheet(&sid, c00);
    grid.toggle_cmd_selection(ds, c21);
    assert!(grid.is_cell_selected(ds, c00) && grid.is_cell_selected(ds, c21) && !grid.is_cell_selected(ds, c10));

    grid.toggle_cmd_selection(ds, c21);
    assert!(
        grid.is_cell_selected(ds, c00)
            && !grid.is_cell_selected(ds, c21)
            && !grid.is_cell_selected(ds, c10)
            && grid.selected_coords_for_sheet(&sid).is_empty()
    );

    grid.toggle_cmd_selection(ds, c21);
    grid.refresh_selection_stats(&doc);
    assert_eq!(grid.quick_stats.map(|q| q.selected_cells), Some(2));
    grid.navigate(ds, MoveDirection::Down, false, false);
    assert!(grid.selected_coords_for_sheet(&sid).is_empty() && grid.quick_stats.map(|q| q.selected_cells) == Some(1));

    grid.select_row_click(ds, 0, false, false);
    grid.select_row_click(ds, 2, false, true);
    assert_eq!(grid.selected_rows_for_sheet(&sid), &[0, 2]);
    grid.select_row_click(ds, 2, false, true);
    assert_eq!(grid.selected_rows_for_sheet(&sid), &[0]);
    assert!(grid.is_cell_selected(ds, GridCellCoord::new(0, 1, 0)) && !grid.is_cell_selected(ds, c21));
}

#[test]
fn fa_sec14_08_command_palette_ui_metadata_enablement_schema_and_activation() {
    let empty_sess = Session::new();
    let eng_hits = CommandPaletteState { query: "graph.setAxes".into(), ..Default::default() }.matches_for_session(&empty_sess);
    assert!(eng_hits.iter().find(|e| e.id == "graph.setAxes").unwrap().params_doc.contains("sheet_id"));

    let pal_ui = CommandPaletteState { query: "ui.inspector.open".into(), ..Default::default() };
    let ui_entry = pal_ui.matches_for_session(&empty_sess).into_iter().find(|e| e.id == "ui.inspector.open").unwrap();
    assert_eq!((ui_entry.menu_path, ui_entry.enabled), ("Change/Format Graph", false));
    assert!(pal_ui.activate_selected_for_session(Some(&empty_sess)).is_none());

    let mut doc = ProjectDocument::new("SEC14-08 Palette").unwrap();
    let ds = DataSheet::new("d-pal", "Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).unwrap())).unwrap();
    let gs = GraphSheet::new_uninitialized_for_data("g-pal", &ds).unwrap();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs).unwrap();
    doc.active_sheet_id = Some("g-pal".into());
    let pop_sess = Session::from_document(doc);

    assert!(pal_ui.matches_for_session(&pop_sess).iter().find(|e| e.id == "ui.inspector.open").unwrap().enabled);
    let intent = pal_ui.activate_selected_for_session(Some(&pop_sess)).unwrap();
    assert_eq!((intent.command_id.as_str(), &intent.params["sheet_id"]), ("ui.inspector.open", &json!("g-pal")));
}

#[test]
fn fa_sec14_09_import_reshape_decimal_sep_parses_comma_values() {
    let preset = LocalePreset::default();
    let mut reshape = ImportReshapeState::default();
    reshape.decimal_separator = ',';
    reshape.plate_values = reshape.parse_plate_values_text("1,5\t2,25\n3,75\t4,5", &preset).unwrap();
    assert_eq!((reshape.decimal_separator, &reshape.plate_values), (',', &vec![Some(1.5), Some(2.25), Some(3.75), Some(4.5)]));
}

#[test]
fn fa_sec14_10_grid_large_sheet_empty_selection_trailing_empty_rows_and_sparse_tail() {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6_000).unwrap();
    col.data_sets[0].cells[5_500][0] = Cell::number(99.5);
    col.data_sets[1].cells[5_500][0] = Cell::number(42.5);
    let ds = DataSheet::new("ds-6k", "Large", TableArchetype::Column(col)).unwrap();

    let mut grid = GridViewState::default();
    grid.select_single_for_sheet(&ds.id, GridCellCoord::new(5_000, 0, 0));
    grid.extend_shift_range(&ds, GridCellCoord::new(5_003, 1, 0));
    assert_eq!(grid.all_selected_coords(&ds).len(), 8);

    grid.select_single_for_sheet(&ds.id, GridCellCoord::new(0, 0, 0));
    grid.extend_shift_range(&ds, GridCellCoord::new(5_999, 1, 0));
    let sparse = grid.all_selected_coords(&ds);
    assert!(sparse.contains(&GridCellCoord::new(5_500, 0, 0)) && sparse.contains(&GridCellCoord::new(5_500, 1, 0)));

    let mut col_sm = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).unwrap();
    col_sm.data_sets[0].cells[0][0] = Cell::number(1.0);
    col_sm.data_sets[0].cells[1][0] = Cell::number(2.0);
    let ds_sm = DataSheet::new("ds-sm", "Small", TableArchetype::Column(col_sm)).unwrap();
    let mut g_sm = GridViewState::default();
    g_sm.select_row_click(&ds_sm, 0, false, false);
    g_sm.select_row_click(&ds_sm, 3, true, false);
    assert_eq!(g_sm.selected_rows_for_sheet(&ds_sm.id), &[0, 1, 2, 3]);
}

#[test]
fn fa_sec14_11_power_wizard_create_is_atomic_on_error_and_exceeding_sheet_limit() {
    let mut doc = ProjectDocument::new("SEC14-11 Direct").unwrap();
    for idx in 0..(MAX_SHEETS_PER_PROJECT - 3) {
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
        doc.add_data_sheet(DataSheet::new(format!("s-{idx}"), format!("S{idx}"), TableArchetype::Column(col)).unwrap()).unwrap();
    }
    let mut sess = Session::from_document(doc.clone());
    let mut wiz = PowerWizardState::default();
    wiz.recalculate().unwrap();
    assert!(wiz.execute_create(&mut sess).is_err());
    assert!(wiz.created_sheets.is_none() && sess.document().total_sheet_count() == MAX_SHEETS_PER_PROJECT - 3 && sess.undo_depth() == 0);

    let mut app = UiApp::from_session(Session::from_document(doc));
    dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.powerWizard.open" })).unwrap();
    app.canvas_dialogs.power_wizard.recalculate().unwrap();
    assert!(dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "dialog.button.create" })).is_err());
    assert_eq!(app.document().total_sheet_count(), MAX_SHEETS_PER_PROJECT - 3);
    assert!(app.canvas_dialogs.power_wizard.created_sheets.is_none());
}

#[test]
fn fa_sec14_12_menus_tooltips_complete_coverage_data_bucket_and_gating() {
    let mut app = UiApp::new();
    for spec in UI_COMMANDS {
        let tip = command_tooltip(&app, spec.id).unwrap_or_else(|| panic!("missing tooltip for {}", spec.id));
        assert_ne!(tip.menu_path, "UI", "`{}` fell back to `UI`", spec.id);
    }
    for (cmd, prefix) in [
        ("ui.clonePipeline.open", "Insert/"),
        ("ui.table.openFormulaBar", "Insert/"),
        ("ui.table.convertArchetype.open", "Change/"),
        ("ui.table.randomizeGroups", "Change/"),
        ("ui.table.randomSampleRows", "Change/"),
        ("ui.family.goToSource", "Family/"),
        ("ui.workspace.preset", "Window/"),
        ("ui.layout.equalizeScaling.open", "Arrange/"),
    ] {
        assert!(command_tooltip(&app, cmd).unwrap().menu_path.starts_with(prefix), "`{cmd}` -> expected prefix `{prefix}`");
    }
    let gated = ["ui.brush.point", "ui.zoom.fitSheet", "ui.view.rowTitles.toggle"];
    for cmd in gated {
        assert!(!command_tooltip(&app, cmd).unwrap().enabled, "`{cmd}` disabled on empty project");
    }
    app.execute_command("sheet.createData", json!({ "sheet_id": "d-1", "kind": "column" })).unwrap();
    for cmd in gated {
        assert!(command_tooltip(&app, cmd).unwrap().enabled, "`{cmd}` enabled with data sheet");
    }
}

#[test]
fn fa_sec14_13_insert_model_equation_updates_only_matching_annotation() {
    let mut doc = ProjectDocument::new("SEC14-13 Eq").unwrap();
    let ds = DataSheet::new("d-eq", "Dose", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 4).unwrap())).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-eq", &ds).unwrap();
    doc.add_data_sheet(ds).unwrap();
    for (idx, rid) in ["res-1", "res-2"].into_iter().enumerate() {
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(rid, "d-eq", AnalysisKind::LinearRegression(Default::default())).unwrap()).unwrap())
            .unwrap();
        gs.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: rid.into(),
            data_set_index: idx,
            mode: EquationDisplayMode::Symbolic,
            bounds_pt: RectPt::new(10.0, 10.0 + idx as f64 * 30.0, 120.0, 24.0),
            font_size_pt: 9.0,
            bordered: false,
        });
    }
    doc.add_graph_sheet(gs.clone()).unwrap();

    let mut dlg = InsertModelEquationDialogState::default();
    dlg.open_for_graph(&gs, &doc);
    dlg.result_sheet_id = Some("res-2".into());
    dlg.data_set_index = 1;
    dlg.mode = EquationDisplayMode::Substituted;
    dlg.bordered = true;
    dlg.update_existing = true;

    let intent = dlg.commit_intent(Some(&doc)).unwrap();
    assert_eq!(intent.command_id, "graph.setSpec");
    let mut sess = Session::from_document(doc);
    sess.execute(&intent.command_id, intent.params).unwrap();

    let anns = &sess.document().graph_sheet(&"g-eq".into()).unwrap().spec.annotations;
    assert_eq!(anns.len(), 2);
    assert!(
        matches!(&anns[0], GraphAnnotation::ModelEquation { result_sheet_id, mode: EquationDisplayMode::Symbolic, bordered: false, .. } if result_sheet_id.as_str() == "res-1")
    );
    assert!(
        matches!(&anns[1], GraphAnnotation::ModelEquation { result_sheet_id, data_set_index: 1, mode: EquationDisplayMode::Substituted, bordered: true, .. } if result_sheet_id.as_str() == "res-2")
    );
}

// ===========================================================================
// Modal Cancel/Escape Unwind, Preferences, Checkpoints, Manage Vars, and Fit Output Controls
// ===========================================================================

fn build_rich_project_doc() -> Result<(ProjectDocument, SheetId, SheetId, SheetId, SheetId, SheetId), String> {
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0];
    let drug_a: Vec<f64> = xs.iter().map(|&x| 10.0 * x / (x + 1.5)).collect();
    let drug_b: Vec<f64> = xs.iter().map(|&x| 14.0 * x / (x + 2.0)).collect();
    let doc = ShellFixture::new("SEC18 Regression Project")
        .with_info("info-1", "Study Info", &[], "")
        .with_column(
            "ds-col",
            "Column Data",
            ColumnDesignHint::UnpairedReplicates,
            &[("Ctrl", &[10.0, 10.5, 9.8, 10.2]), ("Low", &[12.5, 13.0, 12.2, 12.8]), ("High", &[16.0, 16.5, 15.8, 16.3])],
        )
        .with_doc_mut(|doc| {
            if let Some(ds) = doc.data_sheet_mut(&SheetId::new("ds-col")) {
                ds.info_sheet_id = Some(SheetId::new("info-1"));
            }
        })
        .with_xy("ds-xy", "XY Dose Curve", "Dose", &xs, &[("DrugA", &drug_a), ("DrugB", &drug_b)])
        .with_graph_custom("g-xy", "XY Graph", "ds-xy", |gs| {
            gs.initialized = true;
            gs.spec.kind = GraphKind::Xy;
            for (i, bw) in [(0, 1.5), (1, 3.5)] {
                if let Some(s) = gs.spec.series.get_mut(i) {
                    s.gdo = GraphicalDataObject::BarWithReplicates {
                        summary: curvebook_doc::SummaryMeasure::Mean,
                        fill_color: curvebook_palette::Rgba8::BLACK,
                        border_color: curvebook_palette::Rgba8::BLACK,
                        border_width_pt: bw,
                        replicate_overlay: None,
                    };
                }
            }
        })
        .with_multiple_variables(
            "ds-mv",
            "MV Study",
            &[
                ("Score [pts]", VariableRole::Continuous),
                ("Group", VariableRole::Categorical),
                ("Weight", VariableRole::Continuous),
                ("Tag", VariableRole::Label),
            ],
            6,
            |mv| {
                for r in 0..6 {
                    mv.variables[0].cells[r] = Cell::number(10.0 + r as f64 * 2.5);
                    mv.variables[1].cells[r] = Cell::text(if r < 3 { "Alpha" } else { "Beta" });
                    mv.variables[2].cells[r] = Cell::number(1.0 + r as f64 * 0.3);
                    mv.variables[3].cells[r] = Cell::text(format!("S{r}"));
                }
            },
        )
        .with_graph_custom("g-mv", "MV Bubble", "ds-mv", |gs| {
            gs.initialized = true;
            gs.spec.multivariate = Some(MultivariateGraphEncoding {
                plot_mode: MultivariatePlotMode::BubbleScatter,
                x_column: 0,
                y_column: 2,
                color: ColorChannelMapping::Continuous {
                    column: 2,
                    ramp: ColorRamp::Named { id: ColormapId::Viridis, reversed: false },
                    domain_clamp: None,
                },
                size: SizeChannelMapping::Constant { radius_pt: 6.0 },
                label_column: None,
                x_level_order_override: None,
                show_convex_hulls: false,
                show_confidence_ellipses: false,
            });
        })
        .with_active_sheet("ds-col")
        .into_doc();
    Ok((doc, SheetId::new("ds-col"), SheetId::new("ds-xy"), SheetId::new("ds-mv"), SheetId::new("g-xy"), SheetId::new("g-mv")))
}

fn add_fit_result(doc: &mut ProjectDocument, id: &str, xy_id: SheetId, eq: &str) -> Result<SheetId, String> {
    let sid = SheetId::new(id);
    let mut sp =
        AnalysisSpec::new("Fit", xy_id, AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new(eq)))).map_err(|e| e.to_string())?;
    sp.id = sid.clone();
    doc.add_result_sheet(ResultSheet::new(sp).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(sid)
}

#[test]
fn fa_sec18_05_preferences_cancel_and_escape_restore_all_5_categories() -> TestRes {
    let (doc, _, _, _, _, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    let orig_save = driver.state().app.shortcuts.active_combo("project.save").ok_or("missing project.save")?.to_owned();

    let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::OpenPreferences { category: Some(PreferencesCategory::General) });
    assert!(driver.state().views.app_modals.preferences.initial_snapshot.is_some());
    for wid in ["prefs.general.nav_nested", "edit.tab.prefs.appearance", "prefs.appearance.theme.dark", "prefs.appearance.cvd.deuteranopia"] {
        driver.click_widget_id(wid)?;
    }
    let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::SetUiScale(1.5));
    for wid in ["edit.tab.prefs.language", "prefs.locale.de", "edit.tab.prefs.keyboard_shortcuts", "prefs.shortcuts.search"] {
        driver.click_widget_id(wid)?;
    }
    driver.type_text("Save")?;
    driver.click_widget_id("prefs.shortcuts.row.project.save")?;
    driver.state_mut().views.app_modals.preferences.shortcut_combo_draft = String::from("Ctrl+Alt+Q");
    driver.run_settled();
    driver.click_widget_id("prefs.shortcuts.apply")?;

    assert_eq!(
        (driver.state().app.nav.nesting_mode, driver.state().app.theme.mode, driver.state().app.preview_filter, driver.state().app.locale.as_str()),
        (NavigatorNestingMode::NestedResultsUnderData, UiThemeMode::Dark, curvebook_palette::CanvasPreviewFilter::Deuteranopia, "de")
    );
    assert!((driver.state().app.theme.ui_scale - 1.5).abs() < 0.01);

    driver.click_widget_id("modal.cancel")?;
    assert!(!driver.state().app.egui_views.app_modals.preferences_open);
    assert_eq!(
        (driver.state().app.nav.nesting_mode, driver.state().app.theme.mode, driver.state().app.preview_filter, driver.state().app.locale.as_str()),
        (NavigatorNestingMode::SeparateFolders, UiThemeMode::Light, curvebook_palette::CanvasPreviewFilter::Normal, "en")
    );
    assert!((driver.state().app.theme.ui_scale - 1.0).abs() < 0.01);
    assert_eq!(driver.state().app.shortcuts.active_combo("project.save"), Some(orig_save.as_str()));

    let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::OpenPreferences { category: Some(PreferencesCategory::Appearance) });
    driver.click_widget_id("prefs.appearance.theme.dark")?;
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!driver.state().app.egui_views.app_modals.preferences_open && driver.state().app.theme.mode == UiThemeMode::Light);

    let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::OpenPreferences { category: Some(PreferencesCategory::Appearance) });
    driver.click_widget_id("prefs.appearance.theme.dark")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().app.theme.mode, UiThemeMode::Dark);
    Ok(())
}

#[test]
fn fa_sec18_06_save_as_default_applies_clears_and_diagnostics_note() -> TestRes {
    let (mut doc, col_id, xy_id, _, _, _) = build_rich_project_doc()?;
    let fit_id = add_fit_result(&mut doc, "res-fit-06", xy_id, "michaelis_menten")?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();

    let mut anova = AnalysisSpec::new("ANOVA", col_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).map_err(|e| e.to_string())?;
    anova.id = SheetId::new("unsaved-anova-06");
    open_create_analysis(&mut driver, anova);
    driver.click_widget_id("edit.tab.multiple_comparisons")?;
    assert!(!has_widget(&driver, "dialog.button.save_default"));
    driver.click_widget_id("edit.tab.experimental_design")?;
    driver.click_widget_id("edit.assume_gaussian")?;
    driver.click_widget_id("edit.tab.diagnostics")?;
    assert!(has_widget(&driver, "edit.diag.qq_plot"));
    driver.click_widget_id("modal.cancel")?;

    open_edit_params_driver(&mut driver, &fit_id)?;
    assert!(!has_widget(&driver, "dialog.button.save_default"));
    driver.click_widget_id("fit.tab.weight")?;
    driver.click_widget_id("fit.wt.rel_sq")?;
    driver.click_widget_id("modal.cancel")?;

    let mut tg = AnalysisSpec::new("TTest", col_id.clone(), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).map_err(|e| e.to_string())?;
    tg.id = SheetId::new("unsaved-tg-1");
    open_create_analysis(&mut driver, tg);
    assert!(!has_widget(&driver, "dialog.button.save_default"));
    driver.click_widget_id("edit.tg.welch_t")?;
    driver.click_widget_id("modal.cancel")?;
    Ok(())
}

#[test]
fn fa_sec18_07_fit_modal_constant_dsl_r2_validation_and_untruncated_scroll() -> TestRes {
    let (mut doc, _, xy_id, _, _, _) = build_rich_project_doc()?;
    let fit_id = add_fit_result(&mut doc, "res-fit-07", xy_id, "michaelis_menten")?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    open_edit_params_driver(&mut driver, &fit_id)?;

    driver.click_widget_id("fit.tab.compare")?;
    driver.click_widget_id("fit.cmp.extra_f")?;
    let mut seen_cmp: std::collections::BTreeSet<String> =
        driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("fit.cmp.alt.")).map(|e| e.widget_id.clone()).collect();
    if let Ok(pos) = widget_center(&driver, "fit.cmp.extra_f") {
        for _ in 0..8 {
            driver.wheel_at(pos, egui::Vec2::new(0.0, -240.0))?;
            seen_cmp.extend(driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("fit.cmp.alt.")).map(|e| e.widget_id.clone()));
        }
    }
    assert!(seen_cmp.len() > 18, "Compare list truncated at {}", seen_cmp.len());
    if let Some(up_pos) = driver.frame_meta().entries.iter().find(|e| e.widget_id.starts_with("fit.cmp.alt.")).map(|e| e.clipped_rect.center()) {
        driver.wheel_at(up_pos, egui::Vec2::new(0.0, 2400.0))?;
    }
    driver.click_widget_id("fit.cmp.none")?;

    driver.click_widget_id("fit.tab.constraints")?;
    driver.click_widget_id("fit.con.rule.Vmax.fixed")?;
    set_textbox(&mut driver, "fit.con.const.Vmax", "bad_const")?;
    assert!(has_widget(&driver, "fit.alert.0") && !widget_enabled(&driver, "modal.ok")?);
    set_textbox(&mut driver, "fit.con.const.Vmax", "42.5")?;
    assert!(widget_enabled(&driver, "modal.ok")?);

    driver.click_widget_id("fit.tab.model")?;
    set_textbox(&mut driver, "fit.eq.search", "straight")?;
    assert!(has_widget(&driver, "fit.eq.item.straight_line"));
    driver.click_widget_id("fit.eq.item.straight_line")?;
    assert!(driver.state().views.fit_modal.constant_drafts.is_empty());

    driver.click_widget_id("fit.eq.custom_toggle")?;
    set_textbox(&mut driver, "fit.eq.custom_dsl", "Y = +++")?;
    assert!(has_widget(&driver, "fit.alert.0") && !widget_enabled(&driver, "modal.ok")?);

    driver.click_widget_id("fit.eq.mode.builtin")?;
    driver.click_widget_id("fit.tab.output")?;
    driver.click_widget_id("fit.output.advanced_toggle")?;
    set_textbox(&mut driver, "fit.diagnostics.r2.input", "1.75")?;
    assert!(has_widget(&driver, "fit.alert.0"));
    // CB-1045: an out-of-range R² threshold blocks OK instead of committing and failing in the engine.
    assert!(!widget_enabled(&driver, "modal.ok")?);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));

    driver.state_mut().last_intent_error = None;
    set_textbox(&mut driver, "fit.diagnostics.r2.input", "0.85")?;
    assert!(widget_enabled(&driver, "modal.ok")?);
    driver.click_widget_id("modal.ok")?;
    assert_eq!((&driver.state().last_intent_error, &driver.state().app.canvas_dialogs.active_dialog), (&None, &ActiveDialog::None));
    Ok(())
}

#[test]
fn fa_sec18_08_manage_vars_ok_commits_unapplied_drafts_and_cancel_escape_revert() -> TestRes {
    let (doc, _, _, mv_id, _, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();

    let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: mv_id.clone(), column: Some(1) });
    set_textbox(&mut driver, "mv_formula.vars.title_input", "TreatmentArm")?;
    set_textbox(&mut driver, "mv_formula.vars.unit_input", "mg")?;
    driver.click_widget_id("mv_formula.vars.level.0")?;
    set_textbox(&mut driver, "mv_formula.vars.level_rename.0", "ControlArm")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    let TableArchetype::MultipleVariables(mv) = &driver.state().app.document().data_sheet(&mv_id).ok_or("ds-mv")?.archetype else {
        return Err("expected MV".into());
    };
    assert_eq!((mv.variables[1].title.as_str(), &mv.variables[1].cells[0]), ("TreatmentArm (mg)", &Cell::text("ControlArm")));

    for use_escape in [true, false] {
        let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::OpenManageVariables { sheet_id: mv_id.clone(), column: Some(1) });
        let depth = driver.state().app.session().undo_depth();
        driver.click_widget_id("mv_formula.vars.level_dn.0")?;
        assert!(driver.state().app.session().undo_depth() > depth);
        if use_escape {
            driver.press_egui_key(Key::Escape, Modifiers::NONE);
        } else {
            driver.click_widget_id("modal.cancel")?;
        }
        assert!(!driver.state().app.grid.variables_dialog.open && driver.state().app.session().undo_depth() == depth);
    }
    Ok(())
}

#[test]
fn fa_sec18_09_power_studio_stage2_pilot_modes_and_results_subtab_reset() -> TestRes {
    let (doc, _, _, _, _, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    driver.state_mut().app.canvas_dialogs.open_power_wizard();
    sync_app_to_driver(&mut driver);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::PowerAndSampleSize);

    driver.click_widget_id("power.family.paired_t")?;
    driver.click_widget_id("power.stage.2")?;
    driver.click_widget_id("power.effect_mode.pilot")?;
    assert!(has_widget(&driver, "power.pilot.corr.inc"));
    driver.click_widget_id("power.effect_mode.paired_diff")?;
    assert_eq!(driver.state().app.canvas_dialogs.power_wizard.effect_mode, PowerEffectInputMode::PairedDiffDirect);
    let d_before = driver.state().app.canvas_dialogs.power_wizard.standardized_effect;
    driver.click_widget_id("power.pilot.paired_sd.inc")?;
    assert_ne!(driver.state().app.canvas_dialogs.power_wizard.standardized_effect, d_before);

    for (fam_wid, mode_wid, expect_wids) in [
        ("power.family.one_way_anova", "power.effect_mode.pilot", &["power.pilot.group_0.inc", "power.pilot.group_1.inc"][..]),
        ("power.family.simple_linear", "power.effect_mode.pilot", &["power.pilot.beta1.inc"]),
    ] {
        for wid in ["power.stage.1", fam_wid, "power.stage.2", mode_wid] {
            driver.click_widget_id(wid)?;
        }
        for w in expect_wids {
            assert!(has_widget(&driver, w), "missing {w}");
        }
    }
    driver.click_widget_id("power.effect_mode.r_squared")?;
    assert!(has_widget(&driver, "power.pilot.r2.inc"));

    driver.state_mut().app.canvas_dialogs.power_wizard.stage = PowerWizardStage::Results;
    let _ = driver.state_mut().app.canvas_dialogs.power_wizard.recalculate();
    sync_app_to_driver(&mut driver);
    driver.click_widget_id("power.tab.sensitivity")?;
    assert_eq!(driver.state().views.power_studio.results_tab, PowerResultsSubTab::SensitivityMatrix);
    driver.click_widget_id("modal.cancel")?;

    driver.state_mut().app.canvas_dialogs.open_power_wizard();
    sync_app_to_driver(&mut driver);
    assert_eq!(driver.state().views.power_studio.results_tab, PowerResultsSubTab::NarrativeReport);
    assert_eq!(driver.state().app.canvas_dialogs.power_wizard.family.label(), "Simple linear regression");
    Ok(())
}

#[test]
fn fa_sec18_10_format_axes_minor_ticks_validation_and_per_axis_cache() -> TestRes {
    use crate::helpers::{inspector_click, inspector_set_textbox, scroll_inspector_to};

    let (doc, _, _, _, g_xy, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    open_graph_inspector_driver(&mut driver, &g_xy, "axes")?;
    inspector_click(&mut driver, "inspector.graph.axes.target.X")?;
    inspector_click(&mut driver, "inspector.graph.axes.advanced_toggle")?;

    inspector_set_textbox(&mut driver, "inspector.graph.axes.minor_ticks_per_interval", "99")?;
    assert_eq!(widget_value(&driver, "inspector.graph.axes.minor_ticks_per_interval")?, Some(json!("99")));
    scroll_inspector_to(&mut driver, "inspector.graph.axes.minor_ticks_error")?;
    assert!(has_widget(&driver, "inspector.graph.axes.minor_ticks_error"));
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert_eq!(driver.state().app.document().graph_sheet(&g_xy).ok_or("g_xy")?.spec.x_axis.segments[0].minor_ticks_per_interval, 0);

    inspector_set_textbox(&mut driver, "inspector.graph.axes.minor_ticks_per_interval", "3")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(!has_widget(&driver, "inspector.graph.axes.minor_ticks_error"));
    assert_eq!(driver.state().app.document().graph_sheet(&g_xy).ok_or("g_xy")?.spec.x_axis.segments[0].minor_ticks_per_interval, 3);

    inspector_click(&mut driver, "inspector.graph.axes.target.Y")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.minor_ticks_per_interval")?;
    assert_ne!(widget_value(&driver, "inspector.graph.axes.minor_ticks_per_interval")?, Some(json!("3")));
    inspector_set_textbox(&mut driver, "inspector.graph.axes.minor_ticks_per_interval", "bad")?;
    scroll_inspector_to(&mut driver, "inspector.graph.axes.minor_ticks_error")?;
    assert!(has_widget(&driver, "inspector.graph.axes.minor_ticks_error"));
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert_eq!(driver.state().app.document().graph_sheet(&g_xy).ok_or("g_xy")?.spec.y_axis.segments[0].minor_ticks_per_interval, 0);

    inspector_set_textbox(&mut driver, "inspector.graph.axes.minor_ticks_per_interval", "1")?;
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(!has_widget(&driver, "inspector.graph.axes.minor_ticks_error"));
    assert_eq!(driver.state().app.document().graph_sheet(&g_xy).ok_or("g_xy")?.spec.y_axis.segments[0].minor_ticks_per_interval, 1);
    Ok(())
}

#[test]
fn fa_sec18_11_checkpoints_draft_reset_on_create_and_two_step_restore() -> TestRes {
    let (doc, col_id, _, _, _, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();

    let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::OpenCheckpointsDialog);
    set_textbox(&mut driver, "checkpoints.name", "Before Mutation")?;
    set_textbox(&mut driver, "checkpoints.note", "Safe point")?;
    driver.click_widget_id("checkpoints.create")?;
    assert_eq!(driver.state().app.document().checkpoints.len(), 1);
    assert_eq!(driver.state().app.canvas_dialogs.checkpoints.name_draft, "Checkpoint 2");
    assert!(driver.state().app.canvas_dialogs.checkpoints.note_draft.is_empty());

    exec(&mut driver.state_mut().app, "table.setCell", json!({ "sheet_id": col_id.as_str(), "row": 0, "col": 0, "value": 999.0 }))?;
    sync_app_to_driver(&mut driver);

    driver.click_widget_id("checkpoints.restore.0")?;
    assert!(has_widget(&driver, "checkpoints.restore.confirm.0") && has_widget(&driver, "checkpoints.restore.cancel.0"));
    assert_eq!(
        driver.state().app.document().data_sheet(&col_id).ok_or("col")?.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
        Some(&CellValue::Number(999.0))
    );

    driver.click_widget_id("checkpoints.restore.cancel.0")?;
    assert!(driver.state().views.app_modals.checkpoint_pending_restore_id.is_none());

    driver.click_widget_id("checkpoints.restore.0")?;
    driver.click_widget_id("checkpoints.restore.confirm.0")?;
    assert_eq!(
        driver.state().app.document().data_sheet(&col_id).ok_or("col")?.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
        Some(&CellValue::Number(10.0))
    );
    Ok(())
}

#[test]
fn fa_sec18_12_transform_modals_formula_validation_untruncated_and_hook_gate() -> TestRes {
    let (doc, _, _, mv_id, _, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();

    let _ = crate::common::push_and_commit_intent(
        &mut driver,
        UiIntent::OpenTransformModal { sheet_id: mv_id.clone(), kind: TransformModalKind::MvFilterAndTransform },
    );
    set_textbox(&mut driver, "edit.transform.derived_title", "BadCol")?;
    set_textbox(&mut driver, "edit.transform.formula", "BAD(((")?;
    driver.click_widget_id("edit.transform.add_derived")?;
    assert!(driver.state().views.transform_modals.validation_error.is_some());
    assert_eq!(
        (
            driver.state().views.transform_modals.mv_filter.derived_title_draft.as_str(),
            driver.state().views.transform_modals.mv_filter.formula_draft.as_str()
        ),
        ("BadCol", "BAD(((")
    );

    let tm = &mut driver.state_mut().views.transform_modals;
    tm.validation_error = None;
    tm.mv_filter.derived_cols = (0..18).map(|i| (format!("D{i}"), String::from("=[Score]"))).collect();
    tm.mv_filter.filter_rows =
        (0..22).map(|_| MvFilterPredicateRow { left_col: 0, op: ">".into(), right_value_or_col: "0".into(), compare_variable: false }).collect();
    driver.run_settled();
    assert_eq!(
        (driver.state().views.transform_modals.mv_filter.derived_cols.len(), driver.state().views.transform_modals.mv_filter.filter_rows.len()),
        (18, 22)
    );

    driver.click_widget_id("edit.tab.select_rows")?;
    assert!(!has_widget(&driver, "edit.transform.hook_open"));

    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    let _ = crate::common::push_and_commit_intent(
        &mut driver,
        UiIntent::OpenTransformModal { sheet_id: mv_id, kind: TransformModalKind::RemoveBaseline },
    );
    assert!(
        driver.state().views.transform_modals.mv_filter.derived_title_draft.is_empty()
            && !driver.state().views.transform_modals.values.hook_picker_open
    );
    Ok(())
}

#[test]
fn fa_sec18_13_import_wizard_internal_result_sheet_tabular_preview_and_import() -> TestRes {
    let (mut doc, col_id, _, _, _, _) = build_rich_project_doc()?;
    let mut rspec = AnalysisSpec::new("ANOVA", col_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).map_err(|e| e.to_string())?;
    rspec.id = SheetId::new("res-term-13");
    rspec.custom_title = Some("Terminal ANOVA Summary".into());
    let mut rs = ResultSheet::new(rspec).map_err(|e| e.to_string())?;
    rs.id = SheetId::new("res-term-13");
    rs.analyzable_data = None;
    rs.tabs = vec![make_result_tab(
        "tab-sum",
        "Summary",
        ResultTabKind::AnovaTable,
        &["Source", "F Ratio"],
        &["Between", "Within"],
        vec![
            vec![ResultCell::Text("Treatment".into()), ResultCell::Number { value: 14.25, prefix: None, units: None }],
            vec![ResultCell::Text("Residual".into()), ResultCell::Number { value: 1.0, prefix: None, units: None }],
        ],
    )]
    .into();
    doc.add_result_sheet(rs).map_err(|e| e.to_string())?;

    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    let _ = crate::common::push_and_commit_intent(
        &mut driver,
        UiIntent::OpenImportWizard { origin: ImportOriginKind::Clipboard, is_live_link: false, target_sheet_id: Some(col_id.clone()) },
    );
    driver.click_widget_id("import_paste.source.internal_result")?;
    assert_eq!(driver.state().app.grid.import.origin_kind, ImportOriginKind::InternalResultSheet);
    assert_eq!(driver.state().app.grid.import.source_sheet_id.as_ref().map(SheetId::as_str), Some("res-term-13"));
    assert!(has_widget(&driver, "import_paste.source_sheet.res-term-13") && !has_widget(&driver, "import_paste.source_sheet.ds-col"));

    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    let ds = driver.state().app.document().data_sheet(&col_id).ok_or("missing target sheet")?;
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Text("Source".into())));
    assert_eq!(ds.cell(CellCoord::new(1, 0, 0)).map(|c| &c.value), Some(&CellValue::Text("Treatment".into())));
    assert_eq!(ds.cell(CellCoord::new(1, 1, 0)).map(|c| &c.value), Some(&CellValue::Number(14.25)));
    Ok(())
}

#[test]
fn fa_sec18_14_escape_closes_and_unwinds_all_modal_families() -> TestRes {
    let (mut doc, col_id, _, mv_id, g_xy, _) = build_rich_project_doc()?;
    let mut rspec = AnalysisSpec::new("ANOVA", col_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).map_err(|e| e.to_string())?;
    rspec.id = SheetId::new("res-esc");
    let mut rs = ResultSheet::new(rspec).map_err(|e| e.to_string())?;
    rs.id = SheetId::new("res-esc");
    doc.add_result_sheet(rs).map_err(|e| e.to_string())?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();

    for dlg in [
        ActiveDialog::ExportFigure { sheet_id: g_xy.clone() },
        ActiveDialog::Print { sheet_id: Some(g_xy.clone()) },
        ActiveDialog::ResultViewer { result_sheet_id: SheetId::new("res-esc") },
    ] {
        driver.state_mut().app.canvas_dialogs.active_dialog = dlg;
        driver.state_mut().app.canvas_dialogs.print = PrintDialogState::default();
        sync_app_to_driver(&mut driver);
        driver.press_egui_key(Key::Escape, Modifiers::NONE);
        assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    }

    driver.state_mut().views.app_modals.find_replace_open = true;
    driver.run_settled();
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!driver.state().app.egui_views.app_modals.find_replace_open);

    driver.state_mut().views.app_modals.unsaved_changes_open = true;
    driver.run_settled();
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!driver.state().app.egui_views.app_modals.unsaved_changes_open);

    let _ = crate::common::push_and_commit_intent(
        &mut driver,
        UiIntent::OpenImportWizard { origin: ImportOriginKind::Clipboard, is_live_link: false, target_sheet_id: Some(col_id) },
    );
    assert!(driver.state().app.grid.import.open);
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!driver.state().app.grid.import.open);

    // Nested sub-modal Escape unwinds inner popup first, then outer dialog.
    let _ = crate::common::push_and_commit_intent(
        &mut driver,
        UiIntent::OpenTransformModal { sheet_id: mv_id, kind: TransformModalKind::MvFilterAndTransform },
    );
    driver.state_mut().views.transform_modals.values.hook_picker_open = true;
    driver.run_settled();
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!driver.state().views.transform_modals.values.hook_picker_open && driver.state().views.transform_modals.open_kind.is_some());
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(driver.state().views.transform_modals.open_kind.is_none());

    driver.state_mut().intents.push_ui("ui.changeGraphType.open", json!({ "sheet_id": g_xy.as_str() }));
    let _ = commit_shell_intents(&mut driver);
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ChangeGraphType { .. }));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    Ok(())
}

#[test]
fn print_modal_system_print_dialog_button_stages_pdf_and_reports_status() -> TestRes {
    let (doc, _, _, _, g_xy, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    driver.state_mut().app.open_print_dialog_for(Some(&g_xy));
    sync_app_to_driver(&mut driver);

    assert!(driver.frame_meta().find_by_widget_id("print.system_dialog").is_some(), "System Print Dialog button must render in Print modal");
    driver.click_widget_id("print.system_dialog")?;
    commit_shell_intents(&mut driver)?;

    if std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
        assert!(
            matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::Print { .. }),
            "Print modal stays open with status when OS GUI launch is guarded"
        );
        let status = driver.state().app.canvas_dialogs.print.last_status.as_deref().unwrap_or("");
        assert!(status.contains("staged") && status.contains(".pdf"), "expected staged PDF status message, got `{status}`");
        assert!(driver.state().app.canvas_dialogs.print.last_spool_bytes > 0);
    }
    Ok(())
}

#[test]
fn fa_sec18_15_anova_assume_sphericity_blocked_unless_geisser_greenhouse() -> TestRes {
    let (doc, col_id, _, _, _, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    let mut spec = AnalysisSpec::new("ANOVA", col_id, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).map_err(|e| e.to_string())?;
    spec.id = SheetId::new("res-rm-15");
    open_create_analysis(&mut driver, spec);
    driver.click_widget_id("edit.paired_or_matched")?;
    driver.click_widget_id("edit.tab.repeated_measures")?;

    for (wid, expect_gg) in [("edit.rm.assume_sphericity", false), ("edit.sphericity.geisser_greenhouse", true), ("edit.rm.assume_sphericity", false)]
    {
        driver.click_widget_id(wid)?;
        let Some(AnalysisKind::OneWayAnova(a)) = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind) else {
            return Err("expected OneWayAnova".into());
        };
        assert_eq!(a.method, OneWayMethod::RepeatedMeasures { geisser_greenhouse: expect_gg });
    }
    Ok(())
}

#[test]
fn fa_sec18_16_mv_format_graph_out_of_range_init_and_unclamped_autoscale() -> TestRes {
    use crate::helpers::{inspector_click, inspector_set_textbox};

    let (doc, _, _, _, _, g_mv) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    open_graph_inspector_driver(&mut driver, &g_mv, "data")?;
    inspector_click(&mut driver, "inspector.graph.data.advanced_toggle")?;

    inspector_set_textbox(&mut driver, "inspector.graph.mv.color_clamp_min", "1.0")?;
    inspector_set_textbox(&mut driver, "inspector.graph.mv.color_clamp_max", "5.0")?;
    inspector_click(&mut driver, "inspector.graph.mv.oor_clamp")?;
    {
        let gs = driver.state().app.document().graph_sheet(&g_mv).ok_or("missing g-mv")?;
        let ColorChannelMapping::Continuous { domain_clamp, .. } = &gs.spec.multivariate.as_ref().ok_or("mv")?.color else {
            return Err("expected continuous".into());
        };
        assert_eq!(*domain_clamp, Some((1.0, 5.0)));
    }
    inspector_click(&mut driver, "inspector.graph.mv.oor_omit")?;

    let gs = driver.state().app.document().graph_sheet(&g_mv).ok_or("missing g-mv")?;
    let ColorChannelMapping::Continuous { domain_clamp, .. } = &gs.spec.multivariate.as_ref().ok_or("mv")?.color else {
        return Err("expected continuous".into());
    };
    assert_eq!(*domain_clamp, None);
    Ok(())
}

#[test]
fn fa_sec18_17_close_all_clears_stale_state_and_spinner_ids_are_series_keyed() -> TestRes {
    use crate::helpers::{inspector_click, scroll_inspector_to};

    let (doc, _, _, _, g_xy, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    {
        let am = &mut driver.state_mut().views.app_modals;
        am.find_replace_open = true;
        am.find_replace.match_count = 7;
        am.find_replace.status_message = Some("stale".into());
        am.checkpoint_pending_restore_id = Some("cp-0".into());
        am.preferences.ui_scale_spinner.editing = true;
        am.close_all();
        assert!(
            !am.any_open()
                && am.find_replace.match_count == 0
                && am.find_replace.status_message.is_none()
                && am.checkpoint_pending_restore_id.is_none()
                && !am.preferences.ui_scale_spinner.editing
                && am.preferences.initial_snapshot.is_none()
        );
    }

    open_graph_inspector_driver(&mut driver, &g_xy, "data")?;
    inspector_click(&mut driver, "inspector.graph.data.advanced_toggle")?;
    scroll_inspector_to(&mut driver, "inspector.graph.bar_border_width_pt")?;
    let val0 = widget_value(&driver, "inspector.graph.bar_border_width_pt")?;
    inspector_click(&mut driver, "inspector.graph.series.1")?;
    scroll_inspector_to(&mut driver, "inspector.graph.bar_border_width_pt")?;
    assert_ne!(val0, widget_value(&driver, "inspector.graph.bar_border_width_pt")?);
    Ok(())
}

#[test]
fn fa_sec18_18_all_locales_modal_translations_and_partial_helpers_removed() -> TestRes {
    assert!(!LOCALES.is_empty() && catalog_len() > 0 && missing_translations().is_empty());
    for key in [
        "prefs.title",
        "prefs.cat.shortcuts",
        "find.btn.replace_all",
        "checkpoints.confirm_restore",
        "fg.mv.auto_scale_no_clamp",
        "axes.guard.confirm_btn",
        "dialog.analysis.run_analysis",
        "pw.sec.effect_pilot",
        "mv.vars.apply_rename_merge",
        "import.btn.next",
        "transform.title.values",
        "two_group.hypothetical",
    ] {
        let en = tr("en", key);
        assert!(!en.is_empty(), "missing en:{key}");
        for &loc in &LOCALES[1..] {
            let v = tr(loc, key);
            assert!(!v.is_empty() && v != en, "bad translation {loc}:{key} = `{v}`");
        }
    }
    for loc in ["de", "ja", "ar"] {
        let (doc, _, _, _, _, _) = build_rich_project_doc()?;
        let mut driver = ShellFixture::from_doc(doc).into_human_driver();
        assert_eq!(driver.state_mut().app.set_locale(loc), loc);
        let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::OpenPreferences { category: Some(PreferencesCategory::General) });
        assert_eq!(widget_label(&driver, "edit.tab.prefs.keyboard_shortcuts")?, tr(loc, "prefs.cat.shortcuts"));
    }
    Ok(())
}

#[test]
fn fa_sec18_19_two_group_welch_enabled_and_one_sample_controls_round_trip() -> TestRes {
    let (doc, col_id, _, _, _, _) = build_rich_project_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    let mut spec = AnalysisSpec::new("TwoGroup", col_id, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).map_err(|e| e.to_string())?;
    spec.id = SheetId::new("unsaved-tg-19");
    open_create_analysis(&mut driver, spec);

    driver.click_widget_id("edit.assume_gaussian")?;
    assert!(widget_enabled(&driver, "edit.tg.welch_t")?);
    driver.click_widget_id("edit.tg.welch_t")?;
    driver.click_widget_id("edit.tg.one_sample_t")?;
    assert!(has_widget(&driver, "edit.two_group.hypothetical"));

    let one_sample_hyp = |d: &EguiHumanPathDriver<'_, ShellTestState>| -> Result<f64, String> {
        match d.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|x| &x.kind) {
            Some(AnalysisKind::TwoGroupComparison(t)) => match t.method {
                TwoGroupMethod::OneSampleT { hypothetical } => Ok(hypothetical),
                _ => Err("expected OneSampleT".into()),
            },
            _ => Err("expected TwoGroupComparison".into()),
        }
    };
    set_textbox(&mut driver, "edit.two_group.hypothetical", "12.5")?;
    assert!((one_sample_hyp(&driver)? - 12.5).abs() < 1e-6);
    driver.click_widget_id("edit.two_group.hypothetical.step.inc")?;
    assert!((one_sample_hyp(&driver)? - 13.5).abs() < 1e-6);

    driver.click_widget_id("edit.tg.one_sample_wilcoxon")?;
    assert!(
        matches!(driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::TwoGroupComparison(t)) if matches!(t.method, TwoGroupMethod::OneSampleWilcoxon { .. }))
    );
    Ok(())
}

#[test]
fn fa_sec18_20_fit_output_pvalue_controls_and_dead_state_removed() -> TestRes {
    let (mut doc, _, xy_id, _, _, _) = build_rich_project_doc()?;
    let fit_id = add_fit_result(&mut doc, "res-fit-20", xy_id, "straight_line")?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    open_edit_params_driver(&mut driver, &fit_id)?;

    driver.click_widget_id("fit.tab.output")?;
    driver.click_widget_id("fit.output.advanced_toggle")?;
    let scroll_pt = widget_center(&driver, "fit.out.conf_bands")?;
    for _ in 0..8 {
        if has_widget(&driver, "fit.out.pvalue.digits.inc") {
            break;
        }
        driver.wheel_at(scroll_pt, egui::vec2(0.0, -160.0))?;
    }
    assert!(has_widget(&driver, "fit.out.pval.apa"));
    driver.click_widget_id("fit.out.pval.apa")?;
    assert_eq!(driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| d.p_value_format), Some(PValueFormat::Apa));

    driver.click_widget_id("fit.out.pval.custom")?;
    driver.click_widget_id("fit.out.pvalue.digits.inc")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    let committed = driver.state().app.document().result_sheet(&fit_id).ok_or("missing committed fit")?;
    assert!(matches!(committed.analysis.p_value_format, PValueFormat::Custom { .. }));
    Ok(())
}

// ===========================================================================
// Virtual Workspace Folder Security Caps, Manifest CRC, and 5-Section Hydration
// ===========================================================================

fn folder_from_archive(doc: &curvebook_doc::ProjectDocument, name: &str) -> Result<VirtualWorkspaceFolder, Box<dyn std::error::Error>> {
    let bytes = save_project_bytes(doc)?;
    let archive = ZipArchive::from_bytes(&bytes)?;
    let mut folder = VirtualWorkspaceFolder::new(name);
    for (entry, content) in archive.iter() {
        folder.write_file(entry, content.to_vec())?;
    }
    Ok(folder)
}

fn assert_manifest_mutation_rejected(folder: &VirtualWorkspaceFolder, mutate: impl FnOnce(&mut Value)) -> Result<(), Box<dyn std::error::Error>> {
    let mut cloned = folder.clone();
    let mut val: Value = serde_json::from_slice(cloned.read_file("manifest.json").ok_or("missing manifest")?)?;
    mutate(&mut val);
    cloned.write_file("manifest.json", serde_json::to_vec(&val)?)?;
    assert!(cloned.open_unpacked_snapshot().is_err(), "tampered manifest must be rejected");
    Ok(())
}

#[test]
fn vws_enforces_entry_byte_and_count_caps() {
    let limits = curvebook_format::native_archive_zip_limits();
    let max_entry = usize::try_from(limits.max_entry_uncompressed_bytes).unwrap_or(usize::MAX);
    let mut folder = VirtualWorkspaceFolder::new("caps.curvebook.d");

    let err = folder.write_file("big.bin", vec![b'a'; max_entry + 1]).expect_err("entry > native entry limit must fail");
    assert!(err.to_string().contains("per-entry byte limit"), "unexpected error: {err}");

    let chunk = vec![b'x'; 64 * 1024 * 1024];
    for idx in 0..4 {
        folder.write_file(&format!("part_{idx}.bin"), chunk.clone()).expect("4 x 64 MiB fits within 256 MiB");
    }
    let total_err = folder.write_file("part_4.bin", vec![b'z']).expect_err("> 256 MiB total must fail");
    assert!(total_err.to_string().contains("total byte budget"), "unexpected error: {total_err}");

    folder.write_file("part_3.bin", vec![b'y'; 16]).expect("shrinking overwrite succeeds");
    folder.write_file("extra.txt", b"ok".to_vec()).expect("small write after shrink succeeds");

    let mut too_many = VirtualWorkspaceFolder::new("many.curvebook.d");
    for idx in 0..=limits.max_entries {
        too_many.files.insert(format!("items/f_{idx}.txt"), b"x".to_vec());
    }
    assert!(too_many.open_unpacked_snapshot().expect_err("> 4096 entries must fail").to_string().contains("maximum entry count"));
}

#[test]
fn vws_validates_manifest_crc_schema_and_declared_sheets() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "kind": "xy", "title": "XY Data" }))?;
    let mut doc = app.document().clone();
    doc.title = String::from("VWS Valid");
    let mut folder = VirtualWorkspaceFolder::new("valid.curvebook.d");
    folder.save_unpacked_snapshot(&doc)?;
    assert_eq!(folder.open_unpacked_snapshot()?.title, "VWS Valid");

    // 1. Missing or malformed manifest rejected
    let mut missing = folder.clone();
    missing.files.remove("manifest.json");
    assert!(missing.open_unpacked_snapshot().expect_err("missing manifest").to_string().contains("manifest.json"));
    for bad in [&b"not-json"[..], &b"[]"[..]] {
        let mut f = folder.clone();
        f.write_file("manifest.json", bad.to_vec())?;
        assert!(f.open_unpacked_snapshot().is_err());
    }

    // 2. Archive manifest loads cleanly and rejects tampered document.json or sheet CSV CRC
    let crc_folder = folder_from_archive(&doc, "crc.curvebook.d")?;
    assert_eq!(crc_folder.open_unpacked_snapshot()?.title, "VWS Valid");

    let mut tampered_doc = crc_folder.clone();
    let doc_text = String::from_utf8(tampered_doc.read_file("document.json").ok_or("missing doc")?.to_vec())?;
    tampered_doc.write_file("document.json", format!("{doc_text} ").into_bytes())?;
    assert!(tampered_doc.open_unpacked_snapshot().expect_err("tampered doc").to_string().contains("CRC-32 mismatch"));

    let sheet_key = crc_folder.list_files().into_iter().find(|p| p.starts_with("sheets/")).ok_or("missing sheet csv")?;
    let mut tampered_csv = crc_folder.clone();
    tampered_csv.write_file(&sheet_key, b"X,Y\n999,888\n".to_vec())?;
    assert!(tampered_csv.open_unpacked_snapshot().expect_err("tampered csv").to_string().contains("CRC-32 mismatch"));

    // 3. Schema version, legacy magic, forged sheets/title, and missing declared sheet CSV rejected
    assert_manifest_mutation_rejected(&folder, |m| m["schema_version"] = json!(CURRENT_SCHEMA_VERSION + 1))?;
    assert_manifest_mutation_rejected(&crc_folder, |m| m["format"] = json!("legacy-v0-magic"))?;
    assert_manifest_mutation_rejected(&folder, |m| m["sheets"] = json!([]))?;
    assert_manifest_mutation_rejected(&folder, |m| m["title"] = json!("Forged Title"))?;

    let mut missing_csv = folder;
    missing_csv.files.remove(&sheet_key);
    assert!(missing_csv.open_unpacked_snapshot().is_err());
    Ok(())
}

#[test]
fn vws_opens_archive_manifest_with_all_five_sections_and_hydrates_image_assets() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "kind": "xy", "title": "Assay XY" }))?;
    let ds_id = app.document().data_sheets.first().map(|s| s.id.clone()).ok_or("missing data sheet")?;
    for (row, x, y) in [(0usize, 1.0, 2.0), (1, 2.0, 4.0), (2, 3.0, 6.0)] {
        app.execute_command("table.setCell", json!({ "sheet_id": ds_id.as_str(), "row": row, "col": 0, "subcol": 0, "value": x }))?;
        app.execute_command("table.setCell", json!({ "sheet_id": ds_id.as_str(), "row": row, "col": 1, "subcol": 0, "value": y }))?;
    }
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &ds_id));
    app.canvas_dialogs.analyze.selected_entry_id = Some(String::from("stats.descriptive"));
    let intent = app.canvas_dialogs.analyze.build_create_new_intent().ok_or("missing analysis intent")?;
    app.execute_command(&intent.command_id, intent.params)?;
    app.execute_command("graph.create", json!({ "data_sheet_id": ds_id.as_str(), "title": "Assay Graph" }))?;
    app.execute_command("layout.create", json!({ "title": "Publication Layout" }))?;

    let mut doc = app.document().clone();
    doc.title = String::from("Full 5-Section Project");
    if doc.info_sheets.is_empty() {
        let mut info = InfoSheet::new_preseeded(SheetId::new("info-1"), "Study Protocol")?;
        info.linked_data_sheets.push(ds_id);
        doc.info_sheets.push(info);
    }

    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255])?;
    }
    doc.upsert_image_asset(ingest_image_asset(&png_bytes)?)?;
    assert!(
        !doc.data_sheets.is_empty()
            && !doc.info_sheets.is_empty()
            && !doc.result_sheets.is_empty()
            && !doc.graph_sheets.is_empty()
            && !doc.layout_sheets.is_empty()
    );

    let folder = folder_from_archive(&doc, "full.curvebook.d")?;
    let reopened = folder.open_unpacked_snapshot()?;
    assert_eq!(reopened.title, "Full 5-Section Project");
    assert_eq!(
        (
            reopened.data_sheets.len(),
            reopened.info_sheets.len(),
            reopened.result_sheets.len(),
            reopened.graph_sheets.len(),
            reopened.layout_sheets.len()
        ),
        (doc.data_sheets.len(), doc.info_sheets.len(), doc.result_sheets.len(), doc.graph_sheets.len(), doc.layout_sheets.len()),
    );
    assert_eq!((reopened.image_assets.len(), reopened.image_assets[0].bytes.as_slice()), (1, png_bytes.as_slice()));

    let mut missing_asset = folder.clone();
    let asset_path = folder.list_files().into_iter().find(|p| p.starts_with("assets/")).ok_or("missing assets/ entry")?;
    missing_asset.files.remove(&asset_path);
    assert!(missing_asset.open_unpacked_snapshot().is_err());

    assert_manifest_mutation_rejected(&folder, |m| m["assets"][0]["byte_len"] = json!(999_999))?;
    assert_manifest_mutation_rejected(&folder, |m| m["kind"] = json!("Template"))?;
    assert_manifest_mutation_rejected(&folder, |m| {
        if let Some(arr) = m.get_mut("sheets").and_then(Value::as_array_mut) {
            arr.retain(|s| s.get("section").and_then(Value::as_str) != Some("Layouts"));
        }
    })?;
    assert_manifest_mutation_rejected(&folder, |m| {
        if let Some(arr) = m.get_mut("sheets").and_then(Value::as_array_mut) {
            for item in arr {
                if item.get("section").and_then(Value::as_str) == Some("Data")
                    && let Some(obj) = item.as_object_mut()
                {
                    obj.insert(String::from("csv_path"), Value::Null);
                }
            }
        }
    })?;
    Ok(())
}

// ===========================================================================
// Host Path Containment for PDF Export and Screenshot Writes
// ===========================================================================

fn build_sample_app(policy: ExternalPathPolicy) -> Result<UiApp, String> {
    let mut app = UiApp::new();
    app.session_mut().set_path_policy(policy);
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "d1", "title": "Dose", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": true, "graph_sheet_id": "g1" }),
    )?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": "d1", "start_row": 0, "values": [1.0, 2.0, 3.0] }))?;
    exec(&mut app, "table.paste", json!({ "sheet_id": "d1", "start_row": 0, "start_col": 0, "text": "10\n20\n30" }))?;
    app.sync_views();
    Ok(app)
}

fn assert_all_three_paths_blocked(app: &mut UiApp, target: &str, ctx: &str) -> TestRes {
    let pdf = call_control(app, &json!({ "id": "pe", "method": "render.pdf", "params": { "sheet_id": "g1", "path": target } }))?;
    assert_control_error_code(&pdf, "path_escape", &format!("render.pdf {ctx}"))?;

    let sem = dispatch_gui_action(app, "ui.screenshot", json!({ "target": "workspace", "width_px": 200, "height_px": 140, "path": target }))
        .err()
        .ok_or_else(|| format!("semantic ui.screenshot {ctx} must fail"))?;
    ensure(sem.code == ErrorCode::PathEscape, format!("semantic ui.screenshot {ctx}: expected PathEscape, got {:?}", sem.code))?;

    let egui = call_egui_control(
        app,
        &json!({ "id": "se", "method": "ui.screenshot", "params": { "target": "workspace", "width_px": 200, "height_px": 140, "path": target } }),
    )?;
    assert_control_error_code(&egui, "path_escape", &format!("egui ui.screenshot {ctx}"))
}

#[test]
fn fa_sec13_01_reject_external_blocks_pdf_and_both_screenshot_paths() -> TestRes {
    let root = temp_dir("reject-external")?;
    let mut app = build_sample_app(ExternalPathPolicy::RejectExternal)?;
    let outside = root.path().join("outside.out");
    assert_all_three_paths_blocked(&mut app, &outside.to_string_lossy(), "under RejectExternal")?;
    ensure(!outside.exists(), "must not create file under RejectExternal")?;

    // Omitting `path` still succeeds with inline payloads under RejectExternal.
    let pdf_mem = call_control(&mut app, &json!({ "id": "p2", "method": "render.pdf", "params": { "sheet_id": "g1" } }))?;
    ensure(
        pdf_mem["ok"] == json!(true) && pdf_mem["result"]["data_base64"].as_str().is_some_and(|s| !s.is_empty()),
        format!("in-memory pdf: {pdf_mem}"),
    )?;
    let shot_mem = gui(&mut app, "ui.screenshot", json!({ "target": "workspace", "width_px": 240, "height_px": 160 }))?;
    ensure(shot_mem["data_base64"].as_str().is_some_and(|b| b.starts_with("iVBORw0K")), format!("in-memory shot: {shot_mem}"))
}

#[test]
fn fa_sec13_01_workdir_blocks_escapes_and_allows_atomic_writes_inside_workdir() -> TestRes {
    let root = temp_dir("workdir")?;
    let (workdir, sibling, outside) = (root.path().join("wd"), root.path().join("wd-sibling"), root.path().join("outside"));
    for dir in [&workdir, &sibling, &outside] {
        fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, workdir.join("escape_link")).map_err(|e| format!("symlink: {e}"))?;

    let guard = WorkdirGuard::new(&workdir).map_err(|e| e.to_string())?;
    let canon = guard.canonical_root().to_path_buf();
    let mut app = build_sample_app(ExternalPathPolicy::from_guard(guard))?;

    let mut escape_targets = vec![
        String::from("../outside/rel.out"),
        String::from("../wd-sibling/prefix_trap.out"),
        outside.join("abs.out").to_string_lossy().into_owned(),
    ];
    #[cfg(unix)]
    escape_targets.push(String::from("escape_link/via_symlink.out"));
    for target in &escape_targets {
        assert_all_three_paths_blocked(&mut app, target, target)?;
    }

    let nul_err = dispatch_gui_action(&mut app, "ui.screenshot", json!({ "path": "bad\0shot.png" })).err().ok_or("NUL path must fail")?;
    ensure(nul_err.code == ErrorCode::BadInput, format!("expected BadInput on NUL path, got {:?}", nul_err.code))?;

    // Valid relative paths inside workdir succeed atomically across all three write paths.
    let pdf_ok =
        call_control(&mut app, &json!({ "id": "pok", "method": "render.pdf", "params": { "sheet_id": "g1", "path": "exports/chart.pdf" } }))?;
    ensure(pdf_ok["ok"] == json!(true), format!("pdf inside workdir: {pdf_ok}"))?;
    ensure(fs::read(canon.join("exports/chart.pdf")).map_err(|e| e.to_string())?.starts_with(b"%PDF-"), "missing %PDF- header")?;

    let sem_ok = gui(&mut app, "ui.screenshot", json!({ "target": "workspace", "width_px": 200, "height_px": 140, "path": "shots/sem.png" }))?;
    ensure(Path::new(sem_ok["path"].as_str().ok_or("missing path")?).starts_with(&canon), "sem.png escaped workdir")?;
    ensure(fs::read(canon.join("shots/sem.png")).map_err(|e| e.to_string())?.starts_with(PNG_SIGNATURE), "sem.png missing PNG signature")?;

    let egui_ok = call_egui_control(
        &mut app,
        &json!({ "id": "sok", "method": "ui.screenshot", "params": { "target": "workspace", "width_px": 200, "height_px": 140, "path": "shots/egui.png" } }),
    )?;
    let egui_ret = egui_ok.pointer("/result/path").and_then(Value::as_str).ok_or("missing result.path")?;
    ensure(egui_ok["ok"] == json!(true) && Path::new(egui_ret).starts_with(&canon), format!("egui.png: {egui_ok}"))?;
    ensure(fs::read(canon.join("shots/egui.png")).map_err(|e| e.to_string())?.starts_with(PNG_SIGNATURE), "egui.png missing PNG signature")?;

    for dir in [&outside, &sibling] {
        ensure(dir.read_dir().map_err(|e| e.to_string())?.next().is_none(), "escaping write left files in outside/sibling dir")?;
    }
    Ok(())
}

// ===========================================================================
// Export Figure Modal Host Routing and Vector/Color-Space Gates
// ===========================================================================

fn make_export_driver(sheet_id: &str) -> Result<EguiHumanPathDriver<'static, ShellTestState>, String> {
    let mut app = ShellFixture::new("Export Figure Project")
        .with_xy("ds-exp", "Dose Response", "X", &[1.0, 2.0, 4.0], &[("Y1", &[10.0, 25.0, 60.0])])
        .with_graph("gs-exp", "Export Graph", "ds-exp", None, true)
        .with_layout("ls-exp", "Export Layout", curvebook_doc::LayoutSpec::default())
        .with_active_sheet("gs-exp")
        .into_app();
    let doc_seed = app.document().clone();
    app.egui_views.sync_history_with_document(&doc_seed);
    let mut driver =
        make_shell_driver_with_state(ShellTestState::new(app).with_merge_passes().with_commit_all(), ViewportMetrics::default(), Tokens::default());
    open_export_figure(&mut driver, sheet_id);
    Ok(driver)
}

fn capture_export_ok(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> Result<(String, Value, bool), String> {
    let app = driver.state().app.clone();
    let mut views = driver.state().views.clone();
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let mut meta = FrameInspectMeta::default();
    let rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));

    for pass in 0..4 {
        let mut intents = PendingUiIntents::default();
        let raw = if pass == 3 {
            let center = meta.find_by_widget_id("modal.ok").ok_or("missing modal.ok")?.clipped_rect.center();
            RawInput {
                screen_rect: rect,
                events: vec![
                    Event::PointerMoved(center),
                    Event::PointerButton { pos: center, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
                    Event::PointerButton { pos: center, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
                ],
                ..RawInput::default()
            }
        } else {
            RawInput { screen_rect: rect, ..RawInput::default() }
        };
        ctx.run_ui(raw, |ui| {
            let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
            tokens.apply_to_ctx(ui.ctx());
            tokens.apply_to_ui(ui);
            meta = FrameInspectMeta::default();
            let _ = render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
        })
        .textures_delta
        .clear();
        if pass == 3 {
            let close_seen = intents.intents().iter().any(|i| matches!(i, UiIntent::CloseAllModals));
            let (cmd, params) = intents
                .intents()
                .iter()
                .rev()
                .find_map(|i| match i {
                    UiIntent::EngineCommand { command_id, params } => Some((command_id.clone(), params.clone())),
                    _ => None,
                })
                .ok_or("clicking modal.ok must queue EngineCommand")?;
            return Ok((cmd, params, close_seen));
        }
    }
    Err(String::from("failed to capture modal.ok intent"))
}

#[test]
fn export_figure_modal_queues_host_routed_commands_for_all_formats_and_sheets() -> TestRes {
    // 1. GraphSheet exports: PDF (sRGB & CMYK), SVG, PNG, TIFF (Deflate/LZW/None), EMF, transparent_bg.
    let mut driver = make_export_driver("gs-exp")?;
    driver.click_widget_id("export.more_options_toggle")?;
    for (clicks, expected_cmd, expected_params, check_close) in [
        (&["export.fmt.pdf"][..], "graph.exportPdf", json!({ "sheet_id": "gs-exp", "color_space": "srgb" }), true),
        (&["export.cs.cmyk"], "graph.exportPdf", json!({ "sheet_id": "gs-exp", "color_space": "cmyk" }), false),
        (&["export.fmt.svg"], "graph.exportSvg", json!({ "sheet_id": "gs-exp" }), false),
    ] {
        for wid in clicks {
            driver.click_widget_id(wid)?;
        }
        let (cmd, params, close_seen) = capture_export_ok(&driver)?;
        assert_eq!((cmd.as_str(), is_desktop_host_routed_command(&cmd), params), (expected_cmd, true, expected_params));
        if check_close {
            assert!(close_seen);
        }
    }

    driver.click_widget_id("export.fmt.png")?;
    driver.click_widget_id("export.preset.174mm")?;
    let ef = &driver.state().app.canvas_dialogs.export_figure;
    let (w, h, dpi) = (ef.width_px, ef.height_px, ef.dpi);
    let (cmd, params, _) = capture_export_ok(&driver)?;
    assert_eq!(
        (cmd.as_str(), is_desktop_host_routed_command(&cmd), params),
        ("graph.exportPng", true, json!({ "sheet_id": "gs-exp", "width_px": w, "height_px": h, "dpi": dpi }))
    );

    driver.click_widget_id("export.fmt.tiff")?;
    for (wid, comp) in [("export.fmt.tiff_deflate", "deflate"), ("export.fmt.tiff_lzw", "lzw"), ("export.fmt.tiff_none", "none")] {
        driver.click_widget_id(wid)?;
        let (cmd, params, _) = capture_export_ok(&driver)?;
        assert_eq!(
            (cmd.as_str(), is_desktop_host_routed_command(&cmd), params),
            ("export.tiff", true, json!({ "sheet_id": "gs-exp", "width_px": w, "height_px": h, "dpi": dpi, "compression": comp }))
        );
    }

    driver.click_widget_id("export.fmt.emf")?;
    let (cmd, params, _) = capture_export_ok(&driver)?;
    assert_eq!((cmd.as_str(), is_desktop_host_routed_command(&cmd), params), ("graph.exportEmf", true, json!({ "sheet_id": "gs-exp" })));

    driver.click_widget_id("export.fmt.png")?;
    driver.click_widget_id("export.transparent_bg")?;
    for (wid, expected_cmd, expect_bg) in [
        ("export.fmt.png", "graph.exportPng", true),
        ("export.fmt.svg", "graph.exportSvg", true),
        ("export.fmt.tiff", "export.tiff", true),
        ("export.fmt.emf", "graph.exportEmf", false),
        ("export.fmt.pdf", "graph.exportPdf", false),
    ] {
        driver.click_widget_id(wid)?;
        let (cmd, params, _) = capture_export_ok(&driver)?;
        assert_eq!((cmd.as_str(), params.get("transparent_bg") == Some(&json!(true))), (expected_cmd, expect_bg));
    }

    // 2. LayoutSheet exports route via `export.{pdf,svg,png,tiff}` and `layout.exportEmf`.
    let mut ldrv = make_export_driver("ls-exp")?;
    ldrv.click_widget_id("export.more_options_toggle")?;
    for (clicks, expected_cmd) in [
        (&["export.fmt.pdf"][..], "export.pdf"),
        (&["export.fmt.svg"], "export.svg"),
        (&["export.fmt.png"], "export.png"),
        (&["export.fmt.tiff", "export.fmt.tiff_lzw"], "export.tiff"),
        (&["export.fmt.emf"], "layout.exportEmf"),
    ] {
        for wid in clicks {
            ldrv.click_widget_id(wid)?;
        }
        let (cmd, params, _) = capture_export_ok(&ldrv)?;
        assert_eq!(
            (cmd.as_str(), is_desktop_host_routed_command(&cmd), params.get("sheet_id").and_then(Value::as_str)),
            (expected_cmd, true, Some("ls-exp"))
        );
    }
    Ok(())
}

#[test]
fn export_figure_modal_gates_unsupported_vector_dimensions_and_color_spaces() -> TestRes {
    let mut driver = make_export_driver("gs-exp")?;
    driver.click_widget_id("export.more_options_toggle")?;
    let gating: [(&str, &[&str], &[&str]); 4] = [
        (
            "export.fmt.pdf",
            &["export.cs.srgb", "export.cs.cmyk", "export.cs.gray"],
            &["export.dpi", "export.width", "export.height", "export.unit.px", "export.preset.85mm", "export.cs.p3"],
        ),
        ("export.fmt.svg", &[], &["export.cs.cmyk", "export.cs.gray", "export.width"]),
        (
            "export.fmt.png",
            &["export.dpi", "export.width", "export.height", "export.unit.px", "export.preset.85mm", "export.cs.srgb", "export.cs.gray"],
            &["export.cs.cmyk", "export.cs.p3"],
        ),
        (
            "export.fmt.jpg",
            &["export.dpi", "export.width", "export.height", "export.unit.px", "export.preset.85mm", "export.cs.srgb", "export.cs.gray"],
            &["export.cs.cmyk", "export.cs.p3"],
        ),
    ];
    for (fmt_wid, enabled_wids, disabled_wids) in gating {
        driver.click_widget_id(fmt_wid)?;
        for wid in enabled_wids {
            assert!(widget_enabled(&driver, wid)?, "`{wid}` enabled for {fmt_wid}");
        }
        for wid in disabled_wids {
            assert!(!widget_enabled(&driver, wid)?, "`{wid}` disabled for {fmt_wid}");
        }
    }

    // A stored color space the current format cannot use is shown as sRGB, so it is not counted as modified.
    let mut cs_drv = make_export_driver("gs-exp")?;
    cs_drv.click_widget_id("export.more_options_toggle")?;
    cs_drv.click_widget_id("export.fmt.pdf")?;
    cs_drv.click_widget_id("export.cs.cmyk")?;
    cs_drv.click_widget_id("export.more_options_toggle")?;
    let more_modified = |drv: &EguiHumanPathDriver<'static, ShellTestState>| -> Result<Value, String> {
        let node = drv.frame_meta().find_by_widget_id("export.more_options_toggle").ok_or("missing export.more_options_toggle")?;
        Ok(node.value.as_ref().and_then(|v| v.get("modified")).cloned().unwrap_or(Value::Null))
    };
    assert_eq!(more_modified(&cs_drv)?, json!(1), "CMYK on PDF counts as modified");
    cs_drv.click_widget_id("export.fmt.png")?;
    assert_eq!(more_modified(&cs_drv)?, json!(0), "CMYK is not applied to PNG, so nothing hidden is modified");
    driver.click_widget_id("modal.ok")?;
    assert_eq!((&driver.state().last_intent_error, &driver.state().app.canvas_dialogs.active_dialog), (&None, &ActiveDialog::None));
    Ok(())
}

#[test]
fn desktop_host_routed_commands_include_all_file_backed_exports_imports_and_templates() {
    for cmd in [
        "export.svg",
        "file.export_svg",
        "graph.exportSvg",
        "export.pdf",
        "file.export_pdf",
        "graph.exportPdf",
        "export.png",
        "file.export_png",
        "graph.exportPng",
        "export.tiff",
        "graph.exportEmf",
        "layout.exportEmf",
        "project.saveTemplate",
        "project.instantiateTemplate",
        "table.importCsv",
        "table.importPrism",
        "table.importPzfx",
        "table.importXlsx",
        "table.exportCsv",
        "analysis.exportJson",
        "analysis.exportCsv",
        "result.generateReport",
        "graph.insertImage",
        "layout.insertImage",
    ] {
        assert!(is_desktop_host_routed_command(cmd), "`{cmd}` must be host-routed");
    }
}

// ===========================================================================
// Import Wizard Staging, Heatmap Modal, Simulate XY, and Random Sample Modals
// ===========================================================================

fn open_default_import_wizard(driver: &mut EguiHumanPathDriver<'_, ShellTestState>) {
    let _ = open_import_wizard_modal(driver, ImportOriginKind::Clipboard, false, Some("ds-col"));
}

fn build_import_doc() -> Result<ProjectDocument, String> {
    let mut ds = DataSheet::new(
        "ds-col",
        "Target Sheet",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    ds.info_sheet_id = Some(SheetId::new("info-1"));
    Ok(ShellFixture::new("SEC18 Import Test").with_info("info-1", "Project Info", &[], "").with_data_sheet(ds).with_active_sheet("ds-col").into_doc())
}

fn build_heatmap_doc() -> Result<(ProjectDocument, SheetId), String> {
    let doc = ShellFixture::new("SEC18 Heatmap Test")
        .with_grouped("ds-grp", "Matrix", SubcolumnMode::RawReplicates(1), &["R1", "R2", "R3"], &["Ctrl", "DrugA", "DrugB"], |grp| {
            for r in 0..3 {
                for c in 0..3 {
                    grp.data_sets[c].cells[r][0] = Cell::number((r * 3 + c + 1) as f64 * 4.0);
                }
            }
        })
        .with_graph_custom("g-heat", "Heatmap", "ds-grp", |gs| {
            gs.initialized = true;
            gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
            gs.spec.x_axis.tick_angle_deg = 45.0;
            gs.spec.heatmap_labels.column_angle = HeatmapColumnLabelAngle::Angled45;
            gs.spec.heatmap_labels.annotate_cells = true;
            gs.spec.multivariate = Some(MultivariateGraphEncoding {
                plot_mode: MultivariatePlotMode::BubbleScatter,
                x_column: 0,
                y_column: 1,
                color: ColorChannelMapping::Continuous {
                    column: 1,
                    ramp: ColorRamp::Named { id: ColormapId::Plasma, reversed: true },
                    domain_clamp: Some((2.0, 42.0)),
                },
                size: SizeChannelMapping::Constant { radius_pt: 5.0 },
                label_column: None,
                x_level_order_override: None,
                show_convex_hulls: false,
                show_confidence_ellipses: false,
            });
        })
        .into_doc();
    Ok((doc, SheetId::new("g-heat")))
}

fn build_transform_doc() -> Result<(ProjectDocument, SheetId, SheetId), String> {
    let doc = ShellFixture::new("SEC18 Transform Test")
        .with_xy("ds-xy", "XY Sheet", "Conc", &[1.0, 2.0, 3.0], &[("Ctrl", &[10.0, 11.0, 12.0]), ("Treated", &[25.0, 26.0, 27.0])])
        .with_multiple_variables(
            "ds-mv",
            "MV Cohort",
            &[
                ("ID", VariableRole::Continuous),
                ("Dose", VariableRole::Continuous),
                ("Response", VariableRole::Continuous),
                ("Cohort", VariableRole::Categorical),
            ],
            10,
            |mv| {
                for r in 0..10 {
                    mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
                    mv.variables[1].cells[r] = Cell::number((r as f64 + 1.0) * 0.5);
                    mv.variables[2].cells[r] = Cell::number(100.0 - r as f64 * 3.0);
                    mv.variables[3].cells[r] = Cell::text(if r % 2 == 0 { "A" } else { "B" });
                }
            },
        )
        .into_doc();
    Ok((doc, SheetId::new("ds-xy"), SheetId::new("ds-mv")))
}

#[test]
fn fa_sec18_02_import_wizard_next_back_stage_sync_and_all_stage_drafts_commit() -> TestRes {
    let mut driver = ShellFixture::from_doc(build_import_doc()?).into_human_driver();
    open_default_import_wizard(&mut driver);
    assert_eq!(
        (driver.state().views.import_wizard.wizard.active_step, driver.state().app.grid.import.stage),
        (ImportWizardStep::Source, ImportWizardStage::Source)
    );

    for (btn, step, stage) in [
        ("modal.next", ImportWizardStep::Preview, ImportWizardStage::Source),
        ("modal.next", ImportWizardStep::FilterAndUnstack, ImportWizardStage::Filter),
        ("modal.next", ImportWizardStep::PlacementAndReshape, ImportWizardStage::Placement),
        ("modal.next", ImportWizardStep::Metadata, ImportWizardStage::Provenance),
        ("modal.back", ImportWizardStep::PlacementAndReshape, ImportWizardStage::Placement),
        ("modal.back", ImportWizardStep::FilterAndUnstack, ImportWizardStage::Filter),
    ] {
        driver.click_widget_id(btn)?;
        assert_eq!((driver.state().views.import_wizard.wizard.active_step, driver.state().app.grid.import.stage), (step, stage));
    }

    for wid in ["import_paste.tab.source", "import_paste.delim.comma", "import_paste.encoding.utf16"] {
        driver.click_widget_id(wid)?;
    }
    set_textbox(&mut driver, "import_paste.input.missing_tokens", "MISS")?;
    driver.click_widget_id("import_paste.input.csv")?;
    driver.state_mut().views.import_wizard.wizard.raw_source_draft =
        String::from("\0# Assay: Kinase\n# Temp = 37.5\nKEEP_10,MISS,2.5*\nDROP_99,11,12\nKEEP_20,13,MISS\nKEEP_30,14,15");
    driver.run_settled();

    driver.click_widget_id("import_paste.tab.filter")?;
    set_textbox(&mut driver, "import_paste.input.filter_pattern", "KEEP_")?;
    driver.click_widget_id("import_paste.tab.placement")?;
    driver.click_widget_id("import_paste.reshape.row_wrap")?;
    set_textbox(&mut driver, "import_paste.input.plate_values_per_row", "3")?;
    set_textbox(&mut driver, "import_paste.input.plate_rows_per_dataset", "2")?;
    driver.click_widget_id("import_paste.tab.notes")?;
    set_textbox(&mut driver, "import_paste.input.notes", "Batch QC verified")?;
    driver.click_widget_id("import_paste.opt.extract_info_metadata")?;
    driver.click_widget_id("import_paste.opt.add_floating_note")?;
    assert_clean_parity(&driver, "ImportWizard Stage 5")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    assert!(!driver.state().app.grid.import.open);

    let doc = driver.state().app.document();
    let ds = doc.data_sheet(&SheetId::new("ds-col")).ok_or("ds-col")?;
    let TableArchetype::Column(col_tbl) = &ds.archetype else {
        return Err("expected Column".into());
    };
    assert_eq!(col_tbl.data_sets.len(), 6);
    assert_eq!(ds.archetype.data_cell(CellCoord::new(0, 0, 0)), Some(&Cell::text("KEEP_10")));
    assert_eq!(ds.archetype.data_cell(CellCoord::new(0, 1, 0)), Some(&Cell::empty()));
    assert!(ds.archetype.data_cell(CellCoord::new(0, 2, 0)).is_some_and(|c| c.excluded));
    assert_eq!(ds.archetype.data_cell(CellCoord::new(0, 3, 0)), Some(&Cell::text("KEEP_30")));
    assert_eq!(ds.archetype.data_cell(CellCoord::new(1, 0, 0)), Some(&Cell::text("KEEP_20")));

    let info = doc.info_sheet(&SheetId::new("info-1")).ok_or("info-1")?;
    assert_eq!(info.constants.iter().find(|c| c.name == "Assay").map(|c| &c.value), Some(&ConstantValue::Text("Kinase".into())));
    assert_eq!(info.constants.iter().find(|c| c.name == "Temp").map(|c| &c.value), Some(&ConstantValue::Number(37.5)));
    assert!(info.notes_markdown.contains("Batch QC verified") && info.notes_markdown.contains("[Import Summary]"));
    Ok(())
}

#[test]
fn fa_sec18_02_save_preset_persists_across_reopen_and_reset_defaults_clears() -> TestRes {
    let mut driver = ShellFixture::from_doc(build_import_doc()?).into_human_driver();
    open_default_import_wizard(&mut driver);
    driver.click_widget_id("import_paste.delim.comma")?;
    driver.click_widget_id("import_paste.encoding.latin1")?;
    set_textbox(&mut driver, "import_paste.input.missing_tokens", "NULL, -")?;
    driver.click_widget_id("import_paste.tab.filter")?;
    set_textbox(&mut driver, "import_paste.input.filter_pattern", "PASS")?;
    driver.click_widget_id("import_paste.tab.placement")?;
    driver.click_widget_id("import_paste.reshape.plate96")?;
    driver.click_widget_id("import_paste.tab.notes")?;
    driver.click_widget_id("import_paste.opt.extract_info_metadata")?;
    driver.click_widget_id("import_paste.btn.save_default")?;
    assert!(driver.state().views.import_wizard.wizard.saved_preset.is_some() && driver.state().views.import_wizard.wizard.preset_saved_feedback);

    driver.click_widget_id("modal.cancel")?;
    assert!(!driver.state().app.grid.import.open);
    open_default_import_wizard(&mut driver);
    let iw = &driver.state().views.import_wizard.wizard;
    assert_eq!(
        (
            driver.state().app.grid.import.delimiter,
            iw.encoding_name.as_str(),
            iw.missing_tokens_draft.as_str(),
            iw.filter_predicate_draft.as_str(),
            iw.block_reshape,
            iw.extract_info_metadata
        ),
        (',', "Latin-1", "NULL, -", "PASS", WizardBlockReshape::Plate96, true)
    );

    driver.click_widget_id("import_paste.tab.notes")?;
    driver.click_widget_id("import_paste.btn.reset_defaults")?;
    let iw = &driver.state().views.import_wizard.wizard;
    assert!(iw.saved_preset.is_none());
    assert_eq!(
        (
            driver.state().app.grid.import.delimiter,
            iw.encoding_name.as_str(),
            iw.missing_tokens_draft.as_str(),
            iw.filter_predicate_draft.as_str(),
            iw.block_reshape,
            iw.extract_info_metadata
        ),
        ('\t', "UTF-8", "NA, NaN, .", "", WizardBlockReshape::None, false)
    );
    Ok(())
}

#[test]
fn fa_sec18_03_heatmap_modal_loads_existing_preserves_unmodified_and_cancels_cleanly() -> TestRes {
    use crate::helpers::{inspector_click, scroll_inspector_to, widget_value};

    let (doc, gid) = build_heatmap_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();

    open_graph_inspector_driver(&mut driver, &gid, "data")?;
    inspector_click(&mut driver, "inspector.graph.data.advanced_toggle")?;
    let gi = &driver.state().views.trailing_studio.graph_inspector;
    assert_eq!((gi.heatmap_auto_range, gi.heatmap_min_draft.as_str(), gi.heatmap_max_draft.as_str()), (false, "2", "42"));
    scroll_inspector_to(&mut driver, "inspector.graph.heatmap.cmap")?;
    let cmap_trigger = driver.frame_meta().find_by_widget_id("inspector.graph.heatmap.cmap").ok_or("missing heatmap cmap dropdown")?;
    assert!(
        cmap_trigger.value.as_ref().and_then(|v| v.as_str()).is_some_and(|s| s.contains("Plasma")) || cmap_trigger.label.contains("Plasma"),
        "expected Plasma in heatmap colormap dropdown, got label={:?} value={:?}",
        cmap_trigger.label,
        cmap_trigger.value
    );
    scroll_inspector_to(&mut driver, "inspector.graph.heatmap.reversed")?;
    assert_eq!(widget_value(&driver, "inspector.graph.heatmap.reversed")?, Some(json!(true)));
    scroll_inspector_to(&mut driver, "inspector.graph.heatmap.angle.45")?;
    assert_eq!(widget_selected(&driver, "inspector.graph.heatmap.angle.45"), Some(true));

    inspector_click(&mut driver, "inspector.graph.heatmap.annotate_cells")?;
    assert_eq!(driver.state().last_intent_error, None);
    let gs = driver.state().app.document().graph_sheet(&gid).ok_or("g-heat")?;
    assert!(!gs.spec.heatmap_labels.annotate_cells && (gs.spec.x_axis.tick_angle_deg - 45.0).abs() < 1e-6);
    assert!(
        matches!(gs.spec.multivariate.as_ref().ok_or("mv")?.color, ColorChannelMapping::Continuous { ramp: ColorRamp::Named { id: ColormapId::Plasma, reversed: true }, domain_clamp: Some((lo, hi)), .. } if (lo - 2.0).abs() < 1e-9 && (hi - 42.0).abs() < 1e-9)
    );

    let mut custom_mv = driver.state().app.document().graph_sheet(&gid).and_then(|g| g.spec.multivariate.clone()).ok_or("mv")?;
    custom_mv.color = ColorChannelMapping::Categorical { column: 0, palette: PaletteId::default(), level_order_override: None };
    exec(&mut driver.state_mut().app, "graph.setSpec", json!({ "sheet_id": gid.as_str(), "multivariate": custom_mv }))?;
    exec(&mut driver.state_mut().app, "graph.setAxes", json!({ "sheet_id": gid.as_str(), "axis": "x", "tick_angle_deg": 30.0 }))?;
    open_graph_inspector_driver(&mut driver, &gid, "data")?;
    inspector_click(&mut driver, "inspector.graph.heatmap.annotate_cells")?;
    let gs2 = driver.state().app.document().graph_sheet(&gid).ok_or("g-heat")?;
    assert!(
        (gs2.spec.x_axis.tick_angle_deg - 30.0).abs() < 1e-6
            && matches!(gs2.spec.multivariate.as_ref().map(|m| &m.color), Some(ColorChannelMapping::Categorical { .. }))
    );

    inspector_click(&mut driver, "inspector.graph.heatmap.cmap")?;
    driver.click_widget_id("inspector.graph.heatmap.cmap.DivergingBlueRed")?;
    inspector_click(&mut driver, "inspector.graph.heatmap.angle.90")?;
    inspector_click(&mut driver, "inspector.graph.heatmap.cmap")?;
    driver.click_widget_id("inspector.graph.heatmap.cmap.Grayscale")?;
    exec(&mut driver.state_mut().app, "edit.undo", json!({}))?;
    let gs3 = driver.state().app.document().graph_sheet(&gid).ok_or("g-heat")?;
    assert!(
        (gs3.spec.x_axis.tick_angle_deg - 90.0).abs() < 1e-6
            && matches!(
                gs3.spec.multivariate.as_ref().map(|m| &m.color),
                Some(ColorChannelMapping::Continuous { ramp: ColorRamp::Named { id: ColormapId::DivergingBlueRed, .. }, .. })
            )
    );
    Ok(())
}

#[test]
fn fa_sec18_04_simulate_xy_standalone_validation_and_edit_params() -> TestRes {
    let (doc, xy_id, _) = build_transform_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    let _ = crate::common::push_and_commit_intent(&mut driver, UiIntent::OpenTransformModal { sheet_id: xy_id, kind: TransformModalKind::Simulate });
    assert_clean_parity(&driver, "Simulate XY modal")?;
    assert!(has_widget(&driver, "edit.transform.simulate.equation.linear") && !has_widget(&driver, "edit.transform.extract.role.x"));

    driver.click_widget_id("edit.transform.simulate.equation.linear")?;
    set_textbox(&mut driver, "edit.transform.simulate.x_min", "50")?;
    set_textbox(&mut driver, "edit.transform.simulate.x_max", "10")?;
    assert!(driver.state().views.transform_modals.validation_error.is_some() && !widget_enabled(&driver, "modal.ok")?);

    for (wid, val) in [
        ("edit.transform.simulate.x_min", "0"),
        ("edit.transform.simulate.x_max", "20"),
        ("edit.transform.simulate.row_count", "21"),
        ("edit.transform.simulate.replicates", "4"),
        ("edit.transform.simulate.seed", "777"),
        ("edit.transform.simulate.params", "slope=2.5, intercept=10"),
    ] {
        set_textbox(&mut driver, wid, val)?;
    }
    driver.click_widget_id("edit.transform.simulate.noise.gaussian")?;
    set_textbox(&mut driver, "edit.transform.simulate.noise_param", "0.25")?;
    assert_eq!(driver.state().views.transform_modals.validation_error, None);
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);

    let sim_rs_id = {
        let rs = driver.state().app.document().result_sheets.last().ok_or("missing Simulate rs")?;
        assert_eq!(rs.status, ResultStatus::UpToDate);
        assert_eq!(
            rs.analysis.kind,
            AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
                seed: 777,
                row_count: 21,
                replicates: 4,
                x_min: 0.0,
                x_max: 20.0,
                equation_id: "linear".into(),
                parameters: vec![("slope".into(), 2.5), ("intercept".into(), 10.0)],
                noise: SimulationNoise::Gaussian { sd: 0.25 },
                simulation_mode: None,
            })
        );
        let data = rs.analyzable_data.as_ref().ok_or("missing analyzable_data")?;
        let TableArchetype::Xy(xy_out) = &data.archetype else {
            return Err("expected XY".into());
        };
        assert_eq!((data.archetype.row_count(), xy_out.data_sets[0].subcolumn_count()), (21, 4));
        rs.id.clone()
    };

    open_edit_params_driver(&mut driver, &sim_rs_id)?;
    let tm = &driver.state().views.transform_modals;
    assert_eq!((tm.simulate.seed_draft.as_str(), tm.simulate.row_count_draft.as_str(), tm.simulate.noise_kind), ("777", "21", 1));
    set_textbox(&mut driver, "edit.transform.simulate.seed", "888")?;
    set_textbox(&mut driver, "edit.transform.simulate.row_count", "11")?;
    driver.click_widget_id("edit.transform.simulate.noise.poisson")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    let rs_after = driver.state().app.document().result_sheet(&sim_rs_id).ok_or("missing updated rs")?;
    assert!(matches!(
        rs_after.analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate { seed: 888, row_count: 11, noise: SimulationNoise::Poisson, .. })
    ));
    assert_eq!(rs_after.analyzable_data.as_ref().map(|d| d.archetype.row_count()), Some(11));
    Ok(())
}

#[test]
fn fa_sec18_04_random_sample_and_extract_bindings_round_trip() -> TestRes {
    let (doc, _, mv_id) = build_transform_doc()?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();

    let _ = crate::common::push_and_commit_intent(
        &mut driver,
        UiIntent::OpenTransformModal { sheet_id: mv_id.clone(), kind: TransformModalKind::RandomSample },
    );
    assert_clean_parity(&driver, "RandomSample modal")?;
    assert!(has_widget(&driver, "edit.transform.random_sample.sample_size") && !has_widget(&driver, "edit.transform.extract.role.x"));
    set_textbox(&mut driver, "edit.transform.random_sample.sample_size", "6")?;
    set_textbox(&mut driver, "edit.transform.random_sample.seed", "99")?;
    driver.click_widget_id("edit.transform.random_sample.stratify.3")?;
    driver.click_widget_id("edit.transform.random_sample.proportional")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);

    let rand_rs_id = {
        let rs = driver.state().app.document().result_sheets.last().ok_or("missing RandomSample rs")?;
        assert_eq!(
            (rs.status.clone(), &rs.analysis.kind, rs.analyzable_data.as_ref().map(|d| d.archetype.row_count())),
            (
                ResultStatus::UpToDate,
                &AnalysisKind::Transform(TransformAnalysisSpec::RandomSample {
                    seed: 99,
                    sample_size: 6,
                    stratify_column: Some(3),
                    proportional_allocation: false
                }),
                Some(6)
            )
        );
        rs.id.clone()
    };

    open_edit_params_driver(&mut driver, &rand_rs_id)?;
    let tm = &driver.state().views.transform_modals;
    assert_eq!(
        (
            tm.random_sample.sample_size_draft.as_str(),
            tm.random_sample.seed_draft.as_str(),
            tm.random_sample.stratify_col,
            tm.random_sample.proportional_allocation
        ),
        ("6", "99", Some(3), false)
    );
    set_textbox(&mut driver, "edit.transform.random_sample.sample_size", "4")?;
    set_textbox(&mut driver, "edit.transform.random_sample.seed", "123")?;
    driver.click_widget_id("edit.transform.random_sample.proportional")?;
    driver.click_widget_id("modal.ok")?;
    let rs_after = driver.state().app.document().result_sheet(&rand_rs_id).ok_or("updated rand rs")?;
    assert_eq!(
        (&rs_after.analysis.kind, rs_after.analyzable_data.as_ref().map(|d| d.archetype.row_count())),
        (
            &AnalysisKind::Transform(TransformAnalysisSpec::RandomSample {
                seed: 123,
                sample_size: 4,
                stratify_column: Some(3),
                proportional_allocation: true
            }),
            Some(4)
        )
    );

    let _ = crate::common::push_and_commit_intent(
        &mut driver,
        UiIntent::OpenTransformModal { sheet_id: mv_id, kind: TransformModalKind::ExtractAndRearrange },
    );
    driver.click_widget_id("edit.transform.target_archetype.xy")?;
    driver.click_widget_id("edit.tab.data_arrangement")?;
    assert!(driver.state().views.transform_modals.validation_error.is_some() && !widget_enabled(&driver, "modal.ok")?);

    driver.click_widget_id("edit.transform.extract.role.x")?;
    driver.click_widget_id("edit.transform.extract.role.x.opt.1")?;
    driver.click_widget_id("edit.transform.extract.role.response")?;
    driver.click_widget_id("edit.transform.extract.role.response.opt.1")?;
    assert!(driver.state().views.transform_modals.validation_error.is_some() && !widget_enabled(&driver, "modal.ok")?);

    driver.click_widget_id("edit.transform.extract.role.response")?;
    driver.click_widget_id("edit.transform.extract.role.response.opt.2")?;
    assert_eq!(driver.state().views.transform_modals.validation_error, None);
    assert!(widget_enabled(&driver, "modal.ok")?);
    let preview_lbl = driver.frame_meta().find_by_widget_id("edit.transform.extract.preview").ok_or("missing preview")?.label.clone();
    assert!(preview_lbl.contains("XY") && preview_lbl.contains("10 rows"), "unexpected preview: {preview_lbl}");
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);

    let ext_rs = driver.state().app.document().result_sheets.last().ok_or("missing Extract rs")?.clone();
    assert_eq!(ext_rs.analysis.selected_data_sets, vec![1, 2]);
    let TableArchetype::Xy(xy_out) = &ext_rs.analyzable_data.as_ref().ok_or("extracted table")?.archetype else {
        return Err("expected XY".into());
    };
    assert_eq!((xy_out.x_title.as_str(), xy_out.data_sets.len(), xy_out.data_sets[0].title.as_str()), ("Dose", 1, "Response"));

    // Reopen existing Extract & Rearrange result via Edit Parameters and verify roles restore.
    select_sheet_and_settle(&mut driver, ext_rs.id.as_str())?;
    driver.state_mut().intents.push_ui("ui.editParams.open", json!({ "sheet_id": ext_rs.id.as_str() }));
    let _ = crate::common::commit_shell_intents(&mut driver);
    assert_eq!(driver.state().views.transform_modals.extract.roles.x, Some(curvebook_doc::ExtractColumnRef::Name(String::from("Dose"))));
    assert_eq!(driver.state().views.transform_modals.extract.roles.response, Some(curvebook_doc::ExtractColumnRef::Name(String::from("Response"))));
    driver.click_widget_id("edit.tab.data_arrangement")?;
    assert!(has_widget(&driver, "edit.transform.extract.role.x") && has_widget(&driver, "edit.transform.extract.preview"));
    driver.click_widget_id("modal.cancel")?;
    Ok(())
}

// ===========================================================================
// Read-Only Control Gates, CSV/TSV Export Fallback, Checkpoints, and Atomic Undo Batch
// ===========================================================================

fn control_json(app: &mut UiApp, id: u64, method: &str, params: Value) -> Result<Value, String> {
    call_control(app, &json!({ "id": id, "method": method, "params": params }))
}

#[test]
fn da_06_03_read_only_control_gates_disk_writing_exports_and_output_path() {
    for (method, expected) in
        [("doc.export", false), ("render.pdf", false), ("ping", true), ("doc.inspect", true), ("render.svg", true), ("render.preview", true)]
    {
        assert_eq!(is_read_only_control_method(method), expected, "method={method}");
    }

    for (params, expected) in [
        (json!({ "format": "csv" }), false),
        (json!({ "path": Value::Null, "output_path": Value::Null }), false),
        (json!({ "path": "out.csv" }), true),
        (json!({ "file_path": "out.csv" }), true),
        (json!({ "filePath": "out.csv" }), true),
        (json!({ "output_path": "out.csv" }), true),
        (json!({ "outputPath": "out.csv" }), true),
        (json!({ "path": Value::Null, "output_path": "out.csv" }), true),
    ] {
        assert_eq!(has_non_null_path_param(&params), expected, "params={params}");
    }

    for (cmd, params, expected) in [
        ("doc.export", json!({ "format": "csv" }), true),
        ("doc.export", json!({ "format": "csv", "path": "a.csv" }), false),
        ("doc.export", json!({ "format": "csv", "output_path": "a.csv" }), false),
        ("doc.export", json!({ "format": "csv", "outputPath": "a.csv" }), false),
        ("doc.export", json!({ "format": "csv", "path": Value::Null, "output_path": "a.csv" }), false),
        ("render.pdf", json!({ "all": false }), true),
        ("render.pdf", json!({ "path": "out.pdf" }), false),
        ("render.pdf", json!({ "output_path": "out.pdf" }), false),
        ("command.run", json!({ "command": "doc.export", "params": { "format": "tsv" } }), true),
        ("command.run", json!({ "command": "doc.export", "params": { "format": "tsv", "output_path": "out.tsv" } }), false),
        ("command.batch", json!({ "commands": [{ "command": "render.pdf", "params": { "path": "out.pdf" } }] }), false),
    ] {
        assert_eq!(is_command_read_only(cmd, Some(&params)), expected, "cmd={cmd} params={params}");
    }
}

#[test]
fn da_06_05_doc_export_csv_tsv_on_non_tabular_active_sheet_prefers_first_result_sheet() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "column", "cols": 2, "rows": 4, "auto_graph": true }))?;
    exec(&mut app, "table.paste", json!({ "sheet_id": "ds-1", "start_row": 0, "start_col": 0, "text": "10\t20\n12\t22\n14\t25" }))?;
    let out = exec(&mut app, "analysis.run", json!({ "source_sheet_id": "ds-1", "kind": "descriptive_stats" }))?;
    let rs_id = out
        .payload
        .get("sheet_id")
        .or_else(|| out.payload.get("result_sheet_id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("missing result sheet id: {}", out.payload))?;
    let graph_id = app.document().graph_sheets.first().map(|g| g.id.as_str().to_owned()).ok_or("expected auto graph")?;

    // Active GraphSheet with ResultSheet present prefers first ResultSheet; active DataSheet exports itself.
    exec(&mut app, "sheet.select", json!({ "sheet_id": graph_id }))?;
    assert_eq!(app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some(graph_id.as_str()));
    for (id, fmt, target) in [(10, "csv", rs_id.as_str()), (11, "tsv", rs_id.as_str())] {
        let resp = control_json(&mut app, id, "doc.export", json!({ "format": fmt }))?;
        assert_eq!(resp["ok"], json!(true), "doc.export({fmt}): {resp}");
        assert_eq!(resp.pointer("/result/sheet_id").and_then(Value::as_str), Some(target));
    }

    exec(&mut app, "sheet.select", json!({ "sheet_id": "ds-1" }))?;
    let ds_resp = control_json(&mut app, 12, "doc.export", json!({ "format": "csv" }))?;
    assert_eq!(ds_resp["ok"], json!(true));
    assert_eq!(ds_resp.pointer("/result/sheet_id").and_then(Value::as_str), Some("ds-1"));

    // Active GraphSheet with no ResultSheets falls back to DataSheet cleanly.
    let mut app_no_res = UiApp::new();
    exec(&mut app_no_res, "sheet.createData", json!({ "sheet_id": "ds-only", "kind": "column", "cols": 1, "rows": 2, "auto_graph": true }))?;
    let g_only = app_no_res.document().graph_sheets.first().map(|g| g.id.as_str().to_owned()).ok_or("expected auto graph")?;
    exec(&mut app_no_res, "sheet.select", json!({ "sheet_id": g_only }))?;
    let fb = control_json(&mut app_no_res, 13, "doc.export", json!({ "format": "csv" }))?;
    assert_eq!(fb["ok"], json!(true));
    assert_eq!(fb.pointer("/result/sheet_id").and_then(Value::as_str), Some("ds-only"));
    Ok(())
}

#[test]
fn da_06_06_contextual_params_for_create_checkpoint_uses_name_and_succeeds() -> TestRes {
    let mut app = UiApp::new();
    let params = contextual_command_params(&app, "project.createCheckpoint");
    assert_eq!(params.get("name").and_then(Value::as_str), Some("Checkpoint"));
    assert!(params.get("label").is_none(), "retired `label` key must not be emitted: {params}");
    let out = exec(&mut app, "project.createCheckpoint", params)?;
    assert!(out.mutated);
    assert_eq!(app.document().checkpoints.len(), 1);
    assert_eq!(app.document().checkpoints[0].name, "Checkpoint");
    Ok(())
}

#[test]
fn da_06_07_manual_fallback_atomic_batch_collapses_into_single_undo_entry() -> TestRes {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-base", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false }))?;
    let (initial_undo, initial_sheets) = (app.session().undo_depth(), app.document().data_sheets.len());
    assert_eq!(initial_sheets, 1);

    let resp = control_json(
        &mut app,
        20,
        "command.batch",
        json!({
            "atomic": true,
            "commands": [
                { "command": "ui.rulers.toggle", "params": {} },
                { "command": "sheet.createData", "params": { "sheet_id": "ds-m1", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false } },
                { "command": "sheet.createData", "params": { "sheet_id": "ds-m2", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false } },
                { "command": "sheet.rename", "params": { "sheet_id": "ds-m2", "title": "Renamed M2" } }
            ]
        }),
    )?;
    assert_eq!(resp["ok"], json!(true), "mixed atomic batch failed: {resp}");
    assert_eq!(app.document().data_sheets.len(), 3);
    assert_eq!(app.session().undo_depth(), initial_undo + 1);

    let undo_resp = control_json(&mut app, 21, "edit.undo", json!({}))?;
    assert_eq!(undo_resp["ok"], json!(true));
    assert_eq!(app.document().data_sheets.len(), initial_sheets);
    assert!(app.document().data_sheet(&SheetId::new("ds-m1")).is_none());
    assert!(app.document().data_sheet(&SheetId::new("ds-m2")).is_none());
    assert_eq!(app.session().undo_depth(), initial_undo);
    Ok(())
}

// ===========================================================================
// Modal Fail-Closed Contract, Split-Pane Geometry, and GUI Action Regressions
// ===========================================================================

fn ok_doc_and_app() -> Result<(UiApp, SheetId, SheetId, SheetId, SheetId), String> {
    let mut app = UiApp::new();
    let d1 = exec(&mut app, "sheet.createData", json!({ "title": "Dose Response", "kind": "xy", "cols": 2, "rows": 4, "auto_graph": true }))?;
    let ds_id = SheetId::try_new(d1.payload["sheet_id"].as_str().ok_or("missing ds_id")?).map_err(|e| e.to_string())?;
    let gs_id = SheetId::try_new(
        d1.payload["auto_graph_sheet_id"].as_str().or_else(|| app.document().graph_sheets.first().map(|g| g.id.as_str())).ok_or("missing graph")?,
    )
    .map_err(|e| e.to_string())?;
    exec(&mut app, "table.paste", json!({ "sheet_id": ds_id.as_str(), "start_row": 0, "start_col": 0, "text": "2\t4\n3\t6\n5\t9\n7\t11" }))?;
    exec(&mut app, "table.setXCells", json!({ "sheet_id": ds_id.as_str(), "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0] }))?;

    let d2 = exec(&mut app, "sheet.createData", json!({ "title": "Groups", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false }))?;
    let ds2_id = SheetId::try_new(d2.payload["sheet_id"].as_str().ok_or("missing ds2_id")?).map_err(|e| e.to_string())?;
    exec(&mut app, "table.paste", json!({ "sheet_id": ds2_id.as_str(), "start_row": 0, "start_col": 0, "text": "1\t3\n2\t4\n5\t6\n4\t7" }))?;

    let lay = exec(&mut app, "layout.create", json!({ "title": "Figure 1" }))?;
    let ls_id = SheetId::try_new(lay.payload["sheet_id"].as_str().ok_or("missing ls_id")?).map_err(|e| e.to_string())?;

    let mut doc = app.document().clone();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Study Info").map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    exec(&mut app, "info.setConstant", json!({ "sheet_id": "info-1", "name": "EC50", "value": 12.5 }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": ds_id.as_str() }))?;
    app.sync_views();
    Ok((app, ds_id, ds2_id, gs_id, ls_id))
}

#[test]
fn r2_s10_01_human_path_only_rejects_non_empty_invoke_menu_params() -> TestRes {
    let (app, _, _, _, _) = ok_doc_and_app()?;
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, ViewportMetrics::default());
    h.app_mut().set_human_path_only(true);
    let err = dispatch_gui_action(h.app_mut(), "ui.invoke_menu", json!({ "command_id": "ui.analyze.open", "params": { "search": "anova" } }))
        .err()
        .ok_or("expected human_path_only to reject non-empty params")?;
    ensure(
        err.code == ErrorCode::Conflict && err.details.as_ref().and_then(|d| d.get("code")) == Some(&json!("human_path_only_policy")),
        format!("bad err: {err:?}"),
    )
}

fn assert_modal_contract(app: &mut UiApp, slug: &str, expected_wid: Option<&str>) -> TestRes {
    let dlg = inspect_ui_tree(app, Some("dialog"), false).dialog.ok_or_else(|| format!("expected `{slug}` open"))?;
    ensure(dlg.dialog_kind == slug, format!("expected `{slug}`, got `{}`", dlg.dialog_kind))?;
    let retired = dispatch_gui_action(app, "ui.answer_dialog", json!({ "action": "ok" }))
        .err()
        .ok_or_else(|| format!("expected retired ui.answer_dialog error on `{slug}`"))?;
    ensure(retired.code == ErrorCode::BadInput, format!("expected BadInput for retired ui.answer_dialog, got {:?}", retired.code))?;
    if let Some(wid) = expected_wid {
        ensure(dlg.controls.iter().any(|c| c.widget_id == wid), format!("missing `{wid}` on `{slug}`"))?;
    }
    app.canvas_dialogs.close_dialog();
    Ok(())
}

#[test]
fn r2_s10_02_19_exhaustive_modal_contract_and_fail_closed() -> TestRes {
    let (mut app, ds_id, ds2_id, gs_id, ls_id) = ok_doc_and_app()?;
    let mut doc = app.document().clone();
    for (id, kind) in [
        (
            "rs-1",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, compute_effect_sizes: true, ..Default::default() }),
        ),
        ("rs-pwr-1", AnalysisKind::PowerAnalysis(PowerAnalysisSpec::default())),
        ("rs-ps-1", AnalysisKind::PValueStack(PValueStackSpec::default())),
    ] {
        let sp = AnalysisSpec::new(id, ds2_id.clone(), kind).map_err(|e| e.to_string())?;
        doc.add_result_sheet(ResultSheet::new(sp).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    exec(&mut app, "sheet.select", json!({ "sheet_id": ds_id.as_str() }))?;
    let (rs_id, pwr_id, ps_id) = (SheetId::new("rs-1"), SheetId::new("rs-pwr-1"), SheetId::new("rs-ps-1"));
    let doc = app.document().clone();

    let cases: Vec<(&str, Option<&str>)> = vec![
        ("analyze_sheet", Some("analyze.search")),
        ("duplicate_analysis_prompt", Some("duplicate.choice")),
        ("edit_anova", Some("edit.pvalue.digits.val")),
        ("edit_power", Some("power.sidebar.alpha")),
        ("edit_pstack", Some("edit.pvalue_stack.threshold.val")),
        ("power_and_sample_size", Some("power.sidebar.alpha")),
        ("format_selected_points", Some("fmt_pts.hidden")),
        ("pairwise_comparisons", Some("pairwise.hide_non_significant")),
        ("bubble_plot_inspector", Some("bubble.show_convex_hulls")),
        ("apply_style_from", Some("apply_style.clone_palette")),
        ("page_layout_composer", Some("layout.align_plot_origins")),
        ("export_figure", Some("export.dpi")),
        ("convert_archetype", Some("convert.allow_lossy")),
        ("import_reshape", Some("import_paste.input.title")),
        ("exclude_with_reason", Some("exclude.note")),
        ("randomize_groups", Some("rand_groups.seed.val")),
        ("random_sample_rows", Some("rand_sample.n.val")),
        ("simulate_distributions", Some("simulate.use_multiple_variables")),
        ("insert_model_equation", Some("eq.bordered")),
        ("print", Some("print.copies")),
        ("change_data_analyzed", Some("change_data.col.0")),
        ("change_graph_type", Some("graph_type.summary_measure")),
        ("constant_hook_picker", Some("hook.search_input")),
        ("command_palette", Some("palette.query")),
        ("about", None),
        ("result_viewer", None),
    ];

    for (tag, expected_wid) in cases {
        let slug = match tag {
            "analyze_sheet" => {
                app.canvas_dialogs.open_analyze_dialog(&doc, &ds2_id);
                tag
            }
            "duplicate_analysis_prompt" => {
                app.canvas_dialogs.active_dialog = ActiveDialog::DuplicateAnalysisPrompt {
                    source_sheet_id: ds2_id.clone(),
                    pending_entry_id: "stats.one_way_anova".into(),
                    existing_result_ids: vec![rs_id.clone()],
                };
                tag
            }
            "edit_anova" => {
                app.canvas_dialogs.open_edit_parameters(&doc, &rs_id);
                if let Some(d) = &mut app.canvas_dialogs.edit_params.draft {
                    d.p_value_format = curvebook_doc::PValueFormat::new_custom(4, Some(1e-4));
                }
                app.canvas_dialogs.edit_params.set_p_value_decimals(3)?;
                gui(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "edit.tab.options" }))?;
                "edit_analysis_parameters"
            }
            "edit_power" => {
                app.canvas_dialogs.open_edit_parameters(&doc, &pwr_id);
                "edit_analysis_parameters"
            }
            "edit_pstack" => {
                app.canvas_dialogs.open_edit_parameters(&doc, &ps_id);
                "edit_analysis_parameters"
            }
            "power_and_sample_size" => {
                app.canvas_dialogs.open_power_wizard();
                tag
            }
            "format_selected_points" => {
                app.canvas_dialogs.open_format_selected_points(&doc, &gs_id, vec![(0, 0)]);
                tag
            }
            "pairwise_comparisons" => {
                app.canvas_dialogs.open_pairwise_comparisons(&doc, &gs_id);
                tag
            }
            "bubble_plot_inspector" => {
                app.canvas_dialogs.open_bubble_plot(&doc, &gs_id);
                tag
            }
            "apply_style_from" => {
                app.canvas_dialogs.open_apply_style_from(&doc, &gs_id);
                tag
            }
            "page_layout_composer" => {
                app.canvas_dialogs.open_page_layout_composer(&doc, &ls_id);
                tag
            }
            "export_figure" => {
                app.canvas_dialogs.open_export_figure(&gs_id);
                tag
            }
            "convert_archetype" => {
                app.canvas_dialogs.open_convert_archetype(&doc, &ds2_id);
                tag
            }
            "import_reshape" => {
                app.canvas_dialogs.open_import_reshape();
                tag
            }
            "exclude_with_reason" => {
                app.canvas_dialogs.open_exclude_with_reason(ds_id.clone(), vec![GridCellCoord::new(0, 0, 0)]);
                tag
            }
            "randomize_groups" => {
                app.canvas_dialogs.open_randomize_groups(&doc);
                tag
            }
            "random_sample_rows" => {
                app.canvas_dialogs.open_random_sample_rows(&doc, Some(&ds_id));
                tag
            }
            "simulate_distributions" => {
                app.canvas_dialogs.open_simulate_distributions();
                tag
            }
            "insert_model_equation" => {
                app.canvas_dialogs.open_insert_model_equation(&doc, &gs_id);
                tag
            }
            "print" => {
                app.open_print_dialog_for(Some(&gs_id));
                tag
            }
            "change_data_analyzed" => {
                app.canvas_dialogs.open_change_data_analyzed(&doc, &rs_id);
                tag
            }
            "change_graph_type" => {
                exec(&mut app, "sheet.select", json!({ "sheet_id": gs_id.as_str() }))?;
                gui(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.changeGraphType.open" }))?;
                tag
            }
            "constant_hook_picker" => {
                app.canvas_dialogs.open_hook_picker(&doc, &rs_id, Some("Bottom".into()));
                tag
            }
            "command_palette" => {
                app.canvas_dialogs.open_command_palette();
                tag
            }
            "about" => {
                app.canvas_dialogs.active_dialog = ActiveDialog::About;
                tag
            }
            "result_viewer" => {
                app.canvas_dialogs.active_dialog = ActiveDialog::ResultViewer { result_sheet_id: rs_id.clone() };
                tag
            }
            _ => return Err(format!("unknown modal tag `{tag}`")),
        };
        assert_modal_contract(&mut app, slug, expected_wid)?;
    }
    Ok(())
}

#[test]
fn r2_s10_05_06_07_08_inspect_predicates_and_format_graph() -> TestRes {
    let mut big_app = UiApp::new();
    let out = exec(&mut big_app, "sheet.createData", json!({ "title": "Big", "kind": "xy", "cols": 1, "rows": 2000, "auto_graph": false }))?;
    let big_id = SheetId::try_new(out.payload["sheet_id"].as_str().ok_or("big id")?).map_err(|e| e.to_string())?;
    let doc = big_app.document().clone();
    big_app.grid.select_single_for_sheet(&big_id, GridCellCoord::new(0, 0, 0));
    big_app.grid.extend_shift_range(doc.data_sheet(&big_id).ok_or("big ds")?, GridCellCoord::new(1999, 0, 0));
    big_app.grid.refresh_selection_stats(&doc);

    let full = inspect_ui_tree(&big_app, None, false);
    ensure(
        full.grid_selection.selected_cells_count == 2000
            && full.grid_selection.selected_coords.len() <= 500
            && full.grid_selection.selected_rows.len() <= 500,
        "grid snapshot cap failed",
    )?;
    let tb = inspect_ui_tree(&big_app, Some("toolbar"), false);
    ensure(tb.grid_selection.selected_coords.is_empty() && tb.grid_cells.is_none(), "toolbar scope leaked grid")?;

    let (mut app, _, ds2_id, gs_id, _) = ok_doc_and_app()?;
    let rs = ResultSheet::new(
        AnalysisSpec::new("rs-1", ds2_id, AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..Default::default() }))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let rs_id = rs.id.clone();
    let mut d = app.document().clone();
    d.add_result_sheet(rs).map_err(|e| e.to_string())?;
    app = UiApp::from_session(curvebook_engine::Session::from_document(d));
    let __doc_snap = app.document().clone();
    app.canvas_dialogs.open_edit_parameters(&__doc_snap, &rs_id);
    app.canvas_dialogs.edit_params.assume_gaussian = false;
    ensure(
        !evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "edit.post_hoc.dunnett").enabled
            && evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "edit.post_hoc.dunn").enabled
            && evaluate_dialog_widget(&app.canvas_dialogs, app.document(), "edit.multiplicity_method").enabled,
        "R2-S10-06 predicate routing failed",
    )?;
    app.canvas_dialogs.close_dialog();

    exec(
        &mut app,
        "graph.setSeries",
        json!({
            "sheet_id": gs_id.as_str(),
            "series_index": 0,
            "gdo": GraphicalDataObject::Violin {
                fill_color: curvebook_palette::Rgba8::rgb(64, 128, 220),
                stroke_color: curvebook_palette::Rgba8::BLACK,
                clip_to_observed_range: true,
                show_median_and_quartiles: true,
                half_violin_with_points: false,
            }
        }),
    )?;
    gui(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.inspector.open", "params": { "sheet_id": gs_id.as_str(), "tab": "data" } }))?;
    let mut insp_drv = crate::helpers::make_commit_driver(app);
    // Enable Raincloud Half-Violin then toggle it back off via Graph Inspector.
    crate::helpers::inspector_click(&mut insp_drv, "inspector.graph.data.advanced_toggle")?;
    crate::helpers::inspector_click(&mut insp_drv, "inspector.graph.half_violin_with_points")?;
    let enabled_half = insp_drv.state().app.document().graph_sheet(&gs_id).and_then(|g| g.spec.series.first()).and_then(|s| match s.gdo {
        GraphicalDataObject::Violin { half_violin_with_points, .. } => Some(half_violin_with_points),
        _ => None,
    });
    ensure(enabled_half == Some(true), format!("expected half_violin_with_points=true, got {enabled_half:?}"))?;
    crate::helpers::inspector_click(&mut insp_drv, "inspector.graph.half_violin_with_points")?;
    app = insp_drv.state().app.clone();
    let still_half = app.document().graph_sheet(&gs_id).and_then(|g| g.spec.series.first()).and_then(|s| match s.gdo {
        GraphicalDataObject::Violin { half_violin_with_points, .. } => Some(half_violin_with_points),
        _ => None,
    });
    ensure(still_half == Some(false), format!("half_violin_with_points mismatch: {still_half:?}"))?;

    let sb = inspect_ui_tree_for_metrics(&app, ViewportMetrics::new(1024.0, 640.0, 1.0), Some("toolbar"), true)
        .toolbar
        .and_then(|t| t.last()?.bounds)
        .ok_or("small bounds")?;
    let lb = inspect_ui_tree_for_metrics(&app, ViewportMetrics::new(1920.0, 1200.0, 2.0), Some("toolbar"), true)
        .toolbar
        .and_then(|t| t.last()?.bounds)
        .ok_or("large bounds")?;
    ensure(sb != lb, "viewport metrics did not change inspect bounds")
}

#[test]
fn r2_s10_10_13_14_15_17_18_line_arrow_formula_discontig_print_wizard_row_labels() -> TestRes {
    let (mut app, _, _, gs_id, _) = ok_doc_and_app()?;

    // R2-S10-10: LineOrArrow preserves reverse direction across hit-test & translation.
    exec(
        &mut app,
        "graph.addAnnotation",
        json!({ "sheet_id": gs_id.as_str(), "kind": "arrow", "start_pt": [140.0, 60.0], "end_pt": [80.0, 120.0], "arrowhead": true }),
    )?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": gs_id.as_str() }))?;
    app.sync_views();
    let gs = app.document().graph_sheet(&gs_id).ok_or("missing gs")?.clone();
    let scene = curvebook_chart::compile_graph(&gs, app.document()).map_err(|e| e.to_string())?;
    let hit = curvebook_tools::canvas::hit_test_graph(&scene, &gs.spec, curvebook_chart::PointPt::new(110.0, 90.0), 8.0);
    ensure(matches!(hit, Some(curvebook_tools::canvas::CanvasHitTarget::Annotation { index: 0 })), format!("arrow hit: {hit:?}"))?;
    if let Some(GraphAnnotation::LineOrArrow { start_pt, end_pt, arrowhead, dash, color, width_pt }) = gs.spec.annotations.first() {
        let mut next = gs.spec.annotations.clone();
        next[0] = GraphAnnotation::LineOrArrow {
            start_pt: (start_pt.0 + 20.0, start_pt.1 + 10.0),
            end_pt: (end_pt.0 + 20.0, end_pt.1 + 10.0),
            arrowhead: *arrowhead,
            dash: *dash,
            color: *color,
            width_pt: *width_pt,
        };
        exec(&mut app, "graph.setSpec", json!({ "sheet_id": gs_id.as_str(), "spec": { "annotations": next } }))?;
    }
    if let Some(GraphAnnotation::LineOrArrow { start_pt, end_pt, .. }) = app.document().graph_sheet(&gs_id).and_then(|g| g.spec.annotations.first()) {
        ensure(start_pt.0 > end_pt.0 && start_pt.1 < end_pt.1, "arrow orientation collapsed")?;
    }

    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "mv-fb", "title": "MV Formula", "kind": "multiple_variables", "rows": 4, "cols": 2, "variables": [{ "title": "A", "role": "continuous" }, { "title": "B", "role": "continuous" }], "auto_graph": false }),
    )?;
    exec(&mut app, "table.paste", json!({ "sheet_id": "mv-fb", "start_row": 0, "start_col": 0, "text": "1\t2\n3\t4\n5\t6\n7\t8" }))?;
    let mv_fb_id = SheetId::new("mv-fb");
    exec(&mut app, "sheet.select", json!({ "sheet_id": "mv-fb" }))?;

    // R2-S10-13: select_row_click preserves active formula bar; commit + toolbar enabled.
    let doc_mv = app.document().clone();
    let ds = doc_mv.data_sheet(&mv_fb_id).ok_or("mv-fb")?;
    app.grid.formula_bar.open_for_new_column(ds, "Ratio", Some(&doc_mv));
    app.grid.formula_bar.set_input("=A + 1", None, &doc_mv);
    app.grid.select_row_click(ds, 0, false, false);
    ensure(app.grid.formula_bar.active && app.grid.formula_bar.input == "=A + 1", "formula bar reset")?;
    let commit = inspect_ui_tree(&app, Some("grid"), false)
        .grid_cells
        .and_then(|v| v.into_iter().find(|n| n.widget_id == "formula_bar.commit"))
        .ok_or("missing formula_bar.commit")?;
    ensure(commit.enabled, "formula_bar.commit disabled")?;
    let mut fb_app = app.clone();
    fb_app.nav.welcome.open = false;
    let fb_h = crate::human_wf_common::EguiWfHarness::from_app(fb_app, ViewportMetrics::default());
    ensure(
        fb_h.driver.frame_meta().find_by_widget_id("toolbar.formula_bar").ok_or("missing toolbar.formula_bar")?.enabled,
        "toolbar.formula_bar disabled",
    )?;
    app.grid.formula_bar.active = false;

    // R2-S10-14: Discontiguous Cmd+Click preserves exact 2 selected cells.
    app.grid.select_single_for_sheet(&ds.id, GridCellCoord::new(0, 0, 0));
    app.grid.toggle_cmd_selection(ds, GridCellCoord::new(2, 1, 0));
    app.grid.refresh_selection_stats(&doc_mv);
    let sel: Vec<GridCellCoord> = app
        .grid
        .visible_frame(app.document())
        .ok_or("visible_frame")?
        .rows
        .iter()
        .flat_map(|r| r.cells.iter())
        .filter(|c| c.visual.is_selected)
        .map(|c| c.coord)
        .collect();
    ensure(sel == vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(2, 1, 0)], format!("discontig sel: {sel:?}"))?;
    ensure(
        app.grid.quick_stats.map(|q| q.selected_cells) == Some(2) && app.grid.emit_toggle_exclude_intents(ds, true) == 2,
        "discontig stats/exclude mismatch",
    )?;

    // R2-S10-18: FormatSelectedPoints row labels placed at distinct coordinates.
    app.canvas_dialogs.open_format_selected_points(&doc_mv, &gs_id, vec![(0, 0), (0, 2)]);
    app.canvas_dialogs.format_points.show_row_labels = true;
    gui(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "dialog.button.ok" }))?;
    let pos: Vec<(f64, f64)> = app
        .document()
        .graph_sheet(&gs_id)
        .map(|g| {
            g.spec
                .annotations
                .iter()
                .filter_map(|a| match a {
                    GraphAnnotation::TextBox { bounds_pt, .. } => Some((bounds_pt.x, bounds_pt.y)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    ensure(pos.len() >= 2 && pos[0] != pos[1], format!("row label coords collapsed: {pos:?}"))?;

    // R2-S10-15: Print reports spooled/submitted honestly.
    app.open_print_dialog_for(Some(&gs_id));
    let pr = gui(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "dialog.button.ok" }))?;
    ensure(pr["spooled"] == json!(true) && pr["submitted_to_os"] == json!(false) && pr["printed"] == json!(false), format!("print: {pr}"))?;

    // R2-S10-17: PowerWizard switch_tab validates intermediate stage.
    app.canvas_dialogs.open_power_wizard();
    app.canvas_dialogs.power_wizard.alpha = 2.0;
    ensure(dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "tab": "results" })).is_err(), "invalid alpha must fail switch_tab")?;
    app.canvas_dialogs.power_wizard.alpha = 0.05;
    gui(&mut app, "ui.switch_tab", json!({ "tab": "results" }))?;
    ensure(
        app.canvas_dialogs.power_wizard.stage == PowerWizardStage::Results && app.canvas_dialogs.power_wizard.result.is_some(),
        "PowerWizard results missing",
    )
}

#[test]
fn r2_s10_19_virtual_workspace_validates_and_inline_backspace_syncs() -> TestRes {
    let mut vws = VirtualWorkspaceFolder::new("invalid-vws");
    vws.write_file("document.json", b"{ \"invalid\": true ".to_vec()).map_err(|e| e.to_string())?;
    ensure(vws.open_unpacked_snapshot().is_err(), "corrupt document.json must fail")?;

    let (mut app, ds_id, _, _, _) = ok_doc_and_app()?;
    app.inline_editor.begin(InlineEditorTarget::GridCell { sheet_id: ds_id, coord: GridCellCoord::new(0, 0, 0) }, "123".into());
    app.grid.tool.editing_buffer = Some("123".into());
    key_down(&mut app, "Backspace", KeyModifiers::default())?;
    ensure(app.grid.tool.editing_buffer.as_deref() == Some("12"), format!("editing_buffer={:?}", app.grid.tool.editing_buffer))
}

#[test]
fn interaction_gui_actions_items_1_3_4_5_new1() -> TestRes {
    let (mut app, ds_id, _, gs_id, _) = ok_doc_and_app()?;
    let rs =
        ResultSheet::new(AnalysisSpec::new("rs-1", ds_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let rs_id = rs.id.clone();
    let mut d = app.document().clone();
    d.add_result_sheet(rs).map_err(|e| e.to_string())?;
    app = UiApp::from_session(curvebook_engine::Session::from_document(d));
    exec(&mut app, "sheet.select", json!({ "sheet_id": rs_id.as_str() }))?;

    // Item 1: Cmd+Shift+P must not escape open modal.
    app.canvas_dialogs.open_command_palette();
    app.focus_widget_id = Some("formula_bar.input".into());
    gui(&mut app, "ui.press_key", json!({ "key": "p", "modifiers": ["meta", "shift"] }))?;
    ensure(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette), "Cmd+Shift+P escaped modal")?;
    app.canvas_dialogs.close_dialog();

    // Item 3: Escape closes focused formula bar.
    exec(&mut app, "sheet.select", json!({ "sheet_id": ds_id.as_str() }))?;
    let doc_ds = app.document().clone();
    app.grid.formula_bar.open_for_new_column(doc_ds.data_sheet(&ds_id).ok_or("ds")?, "NewCol", Some(&doc_ds));
    app.focus_widget_id = Some("formula_bar.input".into());
    gui(&mut app, "ui.press_key", json!({ "key": "Escape" }))?;
    ensure(!app.grid.formula_bar.active, "formula_bar Escape failed")?;

    // Item 4: empty right-click clears context_menu_target.
    app.interaction.context_menu_target = Some("grid".into());
    gui(&mut app, "ui.pointer_gesture", json!({ "action": "right_click", "x": 5.0, "y": 5.0 }))?;
    ensure(app.interaction.context_menu_target.is_none(), "context_menu_target not cleared")?;

    // Item 5: de-DE decimal separator in ui.type_text.
    let loc = call_control(&mut app, &json!({ "id": 1, "method": "ui.locale.set", "params": { "locale": "de-DE" } }))?;
    ensure(loc["ok"] == json!(true) && app.locale == "de", "de-DE locale set failed")?;
    for (wid, txt) in [("grid.cell.0.0.0", "3,75"), ("grid.xcell.0.0", "1,25"), ("grid.cell.1.0.0", "4,5\n5,5")] {
        gui(&mut app, "ui.type_text", json!({ "widget_id": wid, "text": txt }))?;
    }
    let ds_after = app.document().data_sheet(&ds_id).ok_or("missing ds")?;
    ensure(
        cell_number(ds_after, 0, 0) == Some(3.75)
            && ds_after.x_or_time_cell(0, 0).and_then(|c| c.value.finite_f64()) == Some(1.25)
            && cell_number(ds_after, 1, 0) == Some(4.5)
            && cell_number(ds_after, 2, 0) == Some(5.5),
        "de-DE ui.type_text mismatch",
    )?;

    // NEW-1: active inline_editor auto-commits on sheet switch.
    app.inline_editor.begin(InlineEditorTarget::GridCell { sheet_id: ds_id.clone(), coord: GridCellCoord::new(0, 1, 0) }, "42,5".into());
    gui(&mut app, "ui.switch_tab", json!({ "sheet_id": gs_id.as_str() }))?;
    ensure(cell_number(app.document().data_sheet(&ds_id).ok_or("ds")?, 0, 1) == Some(42.5) && !app.inline_editor.active, "NEW-1 auto-commit failed")
}

fn assert_rect_inside(outer: egui::Rect, inner: egui::Rect, label: &str) -> TestRes {
    ensure(
        inner.left() >= outer.left() - 1.0
            && inner.top() >= outer.top() - 1.0
            && inner.right() <= outer.right() + 1.0
            && inner.bottom() <= outer.bottom() + 1.0,
        format!("{label} rect {inner:?} escaped {outer:?}"),
    )
}

#[test]
fn r2_s10_09_split_pane_preserves_primary_singleton_geometry() -> TestRes {
    let (mut app, ds_id, ds2_id, gs_id, _) = ok_doc_and_app()?;
    let warn = ChecklistItem {
        assumption: "Normality".into(),
        status: ChecklistStatus::Warn,
        diagnostic_metric: None,
        explanation: "Minor skew".into(),
        remediation: None,
    };
    let mut doc = app.document().clone();
    let gs2 = GraphSheet::new_uninitialized_for_data("g-split-2", doc.data_sheet(&ds2_id).ok_or("ds2")?).map_err(|e| e.to_string())?;
    let gs2_id = gs2.id.clone();
    doc.add_graph_sheet(gs2).map_err(|e| e.to_string())?;
    for (rid, src) in [("rs-split-1", &ds_id), ("rs-split-2", &ds2_id)] {
        let mut rs =
            ResultSheet::new(AnalysisSpec::new(rid, src.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        rs.checklist.push(warn.clone());
        doc.add_result_sheet(rs).map_err(|e| e.to_string())?;
    }
    let info2 = InfoSheet::new_preseeded("info-2", "Secondary Info").map_err(|e| e.to_string())?;
    let info2_id = info2.id.clone();
    doc.add_info_sheet(info2).map_err(|e| e.to_string())?;
    app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.nav.welcome.open = false;
    app.split.enabled = true;

    type SplitRenderResult = Result<(egui::Rect, egui::Rect, Vec<(String, egui::Rect)>), String>;
    let render_split = |p: SheetId, s: SheetId| -> SplitRenderResult {
        let mut ap = app.clone();
        ap.split.primary_sheet_id = Some(p);
        ap.split.secondary_sheet_id = Some(s);
        let views = ap.egui_views.clone();
        let drv = run_panel_driver((ap, views, PendingUiIntents::new(), None, None), 1280.0, 800.0, |ui, meta, (a, vw, ints, pr, sr)| {
            let tokens = Tokens::for_mode(a.theme.mode);
            let decision = HybridCoexistenceArbiter::evaluate(a, false);
            let layout = LayoutMetrics::CANONICAL.solve_shell_layout(ShellLayoutInput {
                viewport_w_pt: ui.max_rect().width(),
                viewport_h_pt: ui.max_rect().height(),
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
            let rep = render_center_stage(
                ui,
                a,
                vw,
                CenterStageContext {
                    tokens: &tokens,
                    decision: &decision,
                    layout,
                    focused_pane: ActiveWorkspacePane::MainCanvasOrGrid,
                    enabled: true,
                },
                meta,
                ints,
            );
            *pr = rep.primary_rect_pt;
            *sr = rep.secondary_rect_pt;
        });
        let entries = drv.frame_meta().entries.iter().map(|e| (e.widget_id.clone(), e.clipped_rect)).collect();
        Ok((drv.state().3.ok_or("missing primary_rect")?, drv.state().4.ok_or("missing secondary_rect")?, entries))
    };

    let (gp, gs_rect, g_entries) = render_split(ds_id.clone(), ds2_id)?;
    assert_rect_inside(gp, g_entries.iter().find(|(id, _)| id == "grid.cell.0.0.0").ok_or("grid.cell")?.1, "primary grid.cell.0.0.0")?;
    ensure(gs_rect.is_positive(), "missing secondary DataSheet pane")?;

    let (grp, grs, _) = render_split(gs_id.clone(), gs2_id)?;
    ensure(grp.is_positive() && grs.is_positive() && !grp.intersects(grs), "invalid split GraphSheet rects")?;

    let (rp, rs_rect, r_entries) = render_split(SheetId::new("rs-split-1"), SheetId::new("rs-split-2"))?;
    let banner = r_entries.iter().find(|(id, _)| id == "result.diagnostic_banner").ok_or("missing diagnostic_banner")?.1;
    ensure(
        banner.top() >= rp.bottom() - 1.0 && banner.bottom() <= 800.0 && !rp.intersects(banner) && !rs_rect.intersects(banner),
        "diagnostic_banner collided",
    )?;
    let (_, _, d_entries) = render_split(ds_id.clone(), SheetId::new("rs-split-2"))?;
    ensure(!d_entries.iter().any(|(id, _)| id == "result.diagnostic_banner"), "secondary ResultSheet emitted primary banner")?;

    let (ip, _, i_entries) = render_split(SheetId::new("info-1"), info2_id)?;
    assert_rect_inside(ip, i_entries.iter().find(|(id, _)| id == "info.notes_editor").ok_or("info.notes_editor")?.1, "primary info.notes_editor")?;

    let (mp, ms, m_entries) = render_split(ds_id, gs_id)?;
    assert_rect_inside(mp, m_entries.iter().find(|(id, _)| id == "grid.cell.0.0.0").ok_or("mixed cell")?.1, "mixed grid.cell")?;
    assert_rect_inside(ms, m_entries.iter().find(|(id, _)| id.starts_with("canvas.")).ok_or("mixed canvas")?.1, "mixed canvas")
}

// ===========================================================================
// MV Plot Modes, Bubble Controls, and Canvas Rulers
// ===========================================================================

fn seed_mv_doc(cols: usize, rows: usize) -> Result<(UiApp, SheetId, SheetId), String> {
    let mut spec = vec![
        ("XVar", VariableRole::Continuous),
        ("YVar", VariableRole::Continuous),
        ("SizeVar", VariableRole::Continuous),
        ("ColorVar", VariableRole::Continuous),
    ];
    if cols > 4 {
        spec.push(("Group", VariableRole::Categorical));
    }
    let ds = build_mv_sheet("ds-mv", "MV Cohort", &spec[..cols], rows, |mv| {
        for r in 0..rows {
            let base = (r + 1) as f64;
            mv.variables[0].cells[r] = Cell::number(base);
            mv.variables[1].cells[r] = Cell::number(base * 2.5);
            mv.variables[2].cells[r] = Cell::number(if r + 1 == rows { 1000.0 } else { base * 4.0 });
            mv.variables[3].cells[r] = Cell::number(if r + 1 == rows { 500.0 } else { base * 5.0 });
            if cols > 4 {
                mv.variables[4].cells[r] = Cell::text(if r % 2 == 0 { "Ctrl" } else { "Treated" });
            }
        }
    })?;
    let ds_id = ds.id.clone();
    let mut doc = ProjectDocument::new("R10.28 MV").map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    let gid = add_init_graph(&mut doc, &ds_id, "g-mv", GraphKind::MultipleVariables)?;
    doc.select_in_navigator(&gid).map_err(|e| e.to_string())?;
    Ok((new_human_app(doc), ds_id, gid))
}

fn assert_compiled_non_empty(app: &UiApp, gid: &SheetId) -> TestRes {
    let gs = app.document().graph_sheet(gid).ok_or_else(|| format!("missing `{gid}`"))?;
    let scene = compile_graph(gs, app.document()).map_err(|e| e.to_string())?;
    ensure(!scene.primitives.is_empty(), format!("empty scene for `{gid}`"))
}

#[test]
fn wf32_34_mv_plot_mode_categorical_summary_vs_bubble_scatter() -> TestRes {
    let (app, _ds_id, gid) = seed_mv_doc(5, 6)?;
    let mut driver = make_sync_driver(app, 1280.0, 800.0);

    open_bubble_plot(&mut driver, &gid)?;
    assert_modal_parity(&driver, "BubblePlot plot_mode")?;
    assert_widgets(&driver, &["bubble.plot_mode.bubble_scatter", "bubble.plot_mode.categorical_summary"])?;
    for _ in 0..4 {
        driver.click_widget_id("bubble.x_next")?;
    }
    click_all(&mut driver, &["bubble.plot_mode.categorical_summary", "modal.ok"])?;
    assert_eq!(driver.state().last_intent_error, None);
    assert!(matches!(
        driver.state().app.document().graph_sheet(&gid).and_then(|g| g.spec.multivariate.as_ref()).map(|m| &m.plot_mode),
        Some(MultivariatePlotMode::CategoricalSummary { gdo: GraphicalDataObject::BoxAndWhisker { .. }, y_error_bars: None })
    ));
    assert_compiled_non_empty(&driver.state().app, &gid)?;

    open_graph_inspector(&mut driver, &gid, "data")?;
    ensure_inspector_advanced(&mut driver, "data")?;
    for (btn, expect_bubble) in [("inspector.graph.mv.plot_mode.bubble_scatter", true), ("inspector.graph.mv.plot_mode.categorical_summary", false)] {
        assert_widgets(&driver, &["inspector.graph.mv.plot_mode.bubble_scatter", "inspector.graph.mv.plot_mode.categorical_summary"])?;
        driver.click_widget_id(btn)?;
        let mode = driver.state().app.document().graph_sheet(&gid).and_then(|g| g.spec.multivariate.as_ref()).map(|m| &m.plot_mode);
        if expect_bubble {
            assert_eq!(mode, Some(&MultivariatePlotMode::BubbleScatter));
        } else {
            assert!(matches!(
                mode,
                Some(MultivariatePlotMode::CategoricalSummary { gdo: GraphicalDataObject::BoxAndWhisker { .. }, y_error_bars: None })
            ));
        }
    }
    Ok(())
}

fn apply_mv_clamp(
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    gid: &SheetId,
    min_s: &str,
    max_s: &str,
    click_oor: Option<&str>,
    expected: Option<(f64, f64)>,
) -> TestRes {
    scroll_inspector_to(driver, "inspector.graph.mv.color_clamp_min")?;
    set_textbox_and_commit(driver, "inspector.graph.mv.color_clamp_min", min_s)?;
    scroll_inspector_to(driver, "inspector.graph.mv.color_clamp_max")?;
    set_textbox_and_commit(driver, "inspector.graph.mv.color_clamp_max", max_s)?;
    if let Some(wid) = click_oor {
        inspector_click(driver, wid)?;
    }
    ensure(driver.state().last_intent_error.is_none(), format!("clamp commit err: {:?}", driver.state().last_intent_error))?;
    let color = driver.state().app.document().graph_sheet(gid).and_then(|g| g.spec.multivariate.as_ref()).map(|e| &e.color);
    let ok = match (color, expected) {
        (Some(ColorChannelMapping::Continuous { domain_clamp: Some((lo, hi)), .. }), Some((elo, ehi))) => {
            (*lo - elo).abs() < 1e-6 && (*hi - ehi).abs() < 1e-6
        }
        (Some(ColorChannelMapping::Continuous { domain_clamp: None, .. }), None) => true,
        _ => false,
    };
    ensure(ok, format!("expected domain_clamp={expected:?}, got {color:?}"))
}

#[test]
fn wf48_mv_color_size_cycling_domain_clamp_and_bubble_controls() -> TestRes {
    let (app, _ds_id, gid) = seed_mv_doc(4, 6)?;
    let mut driver = make_sync_driver(app, 1280.0, 800.0);

    // 1. BubblePlot color/size cycling & constant/variable toggle.
    open_bubble_plot(&mut driver, &gid)?;
    assert_modal_parity(&driver, "BubblePlot WF48")?;
    assert_widgets(&driver, &["bubble.color_col_next", "bubble.size_variable"])?;
    assert!(driver.frame_meta().find_by_widget_id("bubble.size_col_next").is_none());
    click_all(&mut driver, &["bubble.color_col_next", "bubble.color_col_next", "bubble.size_variable"])?;
    assert!(matches!(driver.state().app.canvas_dialogs.bubble_plot.color_channel, ColorChannelMapping::Continuous { column: 1, .. }));
    assert!(matches!(driver.state().app.canvas_dialogs.bubble_plot.size_channel, SizeChannelMapping::Variable { column: 0, .. }));
    click_all(&mut driver, &["bubble.size_col_next", "bubble.size_col_next"])?;
    assert!(matches!(driver.state().app.canvas_dialogs.bubble_plot.size_channel, SizeChannelMapping::Variable { column: 2, .. }));
    driver.click_widget_id("bubble.size_variable")?;
    assert!(matches!(driver.state().app.canvas_dialogs.bubble_plot.size_channel, SizeChannelMapping::Constant { .. }));
    click_all(&mut driver, &["bubble.size_variable", "bubble.size_col_next", "bubble.size_col_next", "modal.ok"])?;
    assert_eq!(driver.state().last_intent_error, None);

    // 2. Graph Inspector MV continuous color/size col cycling + domain clamp (0, 30).
    open_graph_inspector(&mut driver, &gid, "data")?;
    ensure_inspector_advanced(&mut driver, "data")?;
    assert_modal_parity(&driver, "GraphInspector MV Advanced")?;
    click_all(
        &mut driver,
        &[
            "inspector.graph.mv.color_continuous",
            "inspector.graph.mv.color_col_next",
            "inspector.graph.mv.color_col_next",
            "inspector.graph.mv.size_col_next",
        ],
    )?;
    apply_mv_clamp(&mut driver, &gid, "0", "30", None, Some((0.0, 30.0)))?;
    let enc = driver.state().app.document().graph_sheet(&gid).and_then(|g| g.spec.multivariate.as_ref()).ok_or("missing enc")?;
    assert!(
        matches!(enc.color, ColorChannelMapping::Continuous { column: 3, .. }) && matches!(enc.size, SizeChannelMapping::Variable { column: 3, .. })
    );
    assert_compiled_non_empty(&driver.state().app, &gid)?;

    // 3. oor_omit clears drafts -> oor_clamp sets (2, 20) -> `de` comma bounds (0.5, 12.5) -> clear.
    assert_eq!(
        (
            driver.state().views.trailing_studio.graph_inspector.mv_clamp_min_draft.as_str(),
            driver.state().views.trailing_studio.graph_inspector.mv_clamp_max_draft.as_str(),
        ),
        ("0", "30")
    );
    inspector_click(&mut driver, "inspector.graph.mv.oor_omit")?;
    assert_eq!(
        (
            driver.state().views.trailing_studio.graph_inspector.mv_clamp_min_draft.as_str(),
            driver.state().views.trailing_studio.graph_inspector.mv_clamp_max_draft.as_str(),
        ),
        ("", "")
    );
    apply_mv_clamp(&mut driver, &gid, "2", "20", Some("inspector.graph.mv.oor_clamp"), Some((2.0, 20.0)))?;

    assert_eq!(driver.state_mut().app.set_locale("de"), "de");
    sync_app_to_driver(&mut driver);
    assert_eq!(
        (
            driver.state().views.trailing_studio.graph_inspector.mv_clamp_min_draft.as_str(),
            driver.state().views.trailing_studio.graph_inspector.mv_clamp_max_draft.as_str(),
        ),
        ("2", "20")
    );
    apply_mv_clamp(&mut driver, &gid, "0,5", "12,5", None, Some((0.5, 12.5)))?;

    apply_mv_clamp(&mut driver, &gid, "", "", None, None)
}

#[test]
fn wf57_canvas_rulers_1440x600_no_text_bleed() -> TestRes {
    let mut doc = ProjectDocument::new("R10.28 WF57 Rulers").map_err(|e| e.to_string())?;
    let lid = SheetId::try_new("lay-57").map_err(|e| e.to_string())?;
    doc.add_layout_sheet(LayoutSheet::new(lid, "Schematic Layout", LayoutSpec::default()).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut app = new_human_app(doc);
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": "lay-57" })).map_err(|e| e.to_string())?;
    let mut driver = make_sync_driver(app, 1440.0, 600.0);

    driver.click_widget_id("status.rulers")?;
    ensure(driver.state().app.canvas_dialogs.rulers_visible, "expected rulers_visible == true")?;
    for unit in [PhysicalUnit::Points, PhysicalUnit::Inches, PhysicalUnit::Millimeters] {
        driver.state_mut().app.canvas_dialogs.ruler_unit = unit;
        driver.run_settled();
        driver.set_bleed_policy(TextBleedPolicy::AllowVerticalScrollClip);
        assert_modal_parity(&driver, &format!("WF-57 rulers {unit:?} 1440x600"))?;

        driver.set_bleed_policy(TextBleedPolicy::StrictAllEdges);
        let ruler_bleeds: Vec<_> = driver
            .verify_pixel_to_hit_box_parity()
            .violations
            .into_iter()
            .filter(|v| {
                v.check == "text_unclipped_bleed"
                    && v.detail.split('`').nth(1).is_some_and(|txt| txt.parse::<i32>().is_ok() || matches!(txt, "pt" | "in" | "mm"))
            })
            .collect();
        ensure(ruler_bleeds.is_empty(), format!("WF-57 strict ruler text bleed for {unit:?}: {ruler_bleeds:?}"))?;
    }
    driver.click_widget_id("status.rulers")?;
    ensure(!driver.state().app.canvas_dialogs.rulers_visible, "expected rulers_visible == false after second click")
}

// ===========================================================================
// Desktop Graph Formatting, Portfolio Gallery Multi-Select, and Axes/Studio Controls
// ===========================================================================

fn build_r13_p1_seeded_project() -> Result<UiApp, String> {
    let mut doc = ProjectDocument::new("R13.8 Part 1 Suite").map_err(|e| e.to_string())?;
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4).map_err(|e| e.to_string())?;
    xy.row_titles = vec!["Baseline".into(), "Mid".into(), "Peak".into(), "Late".into()];
    xy.row_titles_expanded = true;
    xy.data_sets[0].title = "Vehicle".into();
    xy.data_sets[1].title = "Treated".into();
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(10.0 + (r as f64) * 5.0);
        xy.data_sets[0].cells[r][1] = Cell::number(11.0 + (r as f64) * 4.5);
        xy.data_sets[1].cells[r][0] = Cell::number(14.0 + (r as f64) * 6.0);
        xy.data_sets[1].cells[r][1] = Cell::number(15.5 + (r as f64) * 5.5);
    }
    doc.add_data_sheet(DataSheet::new("xy-1", "Assay Kinetics", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let mut surv = SurvivalTable::new(2, 4).map_err(|e| e.to_string())?;
    surv.cohorts[0].title = "Control".into();
    surv.cohorts[1].title = "Drug".into();
    for (r, (t, e0, e1)) in [(5.0, 1.0, 0.0), (10.0, 1.0, 1.0), (15.0, 0.0, 0.0), (20.0, 1.0, 1.0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(e0);
        surv.cohorts[1].cells[r][0] = Cell::number(e1);
    }
    doc.add_data_sheet(DataSheet::new("surv-1", "Cohort Survival", TableArchetype::Survival(surv)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    let mut app = new_shell_app(doc);
    for (sid, ds, kind, title) in [
        ("g-xy", "xy-1", "xy", "Primary XY"),
        ("g-xy-2", "xy-1", "xy", "Secondary XY"),
        ("g-surv", "surv-1", "survival", "Survival KM"),
        ("g-heat", "xy-1", "heatmap", "Assay Heatmap"),
    ] {
        run_cmd(&mut app, "graph.create", json!({ "sheet_id": sid, "data_sheet_id": ds, "kind": kind, "title": title }))?;
    }
    let res_id = run_sheet_cmd(&mut app, "analysis.run", json!({ "source_sheet_id": "xy-1", "kind": "linear_regression", "sheet_id": "res-lin" }))?;
    run_cmd(
        &mut app,
        "graph.setSeries",
        json!({
            "sheet_id": "g-xy",
            "series_index": 0,
            "regression_overlay": RegressionOverlaySpec {
                result_sheet_id: res_id,
                sample_segments: 256,
                show_confidence_band: false,
                show_prediction_band: false,
                shaded_ribbon: true,
            },
        }),
    )?;
    run_cmd(&mut app, "layout.create", json!({ "sheet_id": "lay-1", "title": "Figure 1" }))?;
    run_cmd(&mut app, "layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-xy", "panel_id": "p-a" }))?;
    run_cmd(
        &mut app,
        "layout.addPanel",
        json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-xy-2", "panel_id": "p-b", "scale_percent": 70.0 }),
    )?;
    app.sync_views();
    Ok(app)
}

fn series_alpha(gdo: &GraphicalDataObject) -> u8 {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => marker.map(|m| m.fill_color.a).or_else(|| line.map(|l| l.color.a)).unwrap_or(255),
        GraphicalDataObject::BarWithReplicates { fill_color, .. }
        | GraphicalDataObject::BoxAndWhisker { fill_color, .. }
        | GraphicalDataObject::Violin { fill_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, .. } => fill_color.a,
        GraphicalDataObject::AlignedDotPlot { marker, .. } => marker.fill_color.a,
        GraphicalDataObject::BeforeAfterLines { line_color, .. } | GraphicalDataObject::KaplanMeierStep { line_color, .. } => line_color.a,
        GraphicalDataObject::PartsOfWhole { .. } => 255,
    }
}

#[test]
fn r13_2_format_graph_opacity_overlays_single_undo_survival_row_titles_and_spaghetti() -> TestRes {
    let mut drv = make_sync_driver(build_r13_p1_seeded_project()?, 1280.0, 800.0);

    // 1. Graph Inspector: Apply Globally + Opacity 50%, hide raw data & fitted curve, verify undo reverts.
    open_menu_dialog(&mut drv, "ui.inspector.open", json!({ "sheet_id": "g-xy", "tab": "data" }))?;
    click_all(
        &mut drv,
        &[
            "inspector.graph.apply_all",
            "inspector.graph.data.advanced_toggle",
            "inspector.graph.alpha.50",
            "inspector.graph.show_raw_data",
            "inspector.graph.hide_fitted_curve",
        ],
    )?;
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    {
        let gs = drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy")?;
        assert!(!gs.spec.series[0].show_raw_data && !gs.spec.series[1].show_raw_data);
        assert!(gs.spec.series[0].regression_overlay.is_none());
        assert!((120..=135).contains(&series_alpha(&gs.spec.series[0].gdo)));
        assert!((120..=135).contains(&series_alpha(&gs.spec.series[1].gdo)));
    }

    for _ in 0..3 {
        run_cmd(&mut drv.state_mut().app, "edit.undo", json!({}))?;
    }
    sync_app_to_driver(&mut drv);
    {
        let gs = drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy after undo")?;
        assert!(gs.spec.series[0].show_raw_data && gs.spec.series[1].show_raw_data && gs.spec.series[0].regression_overlay.is_some());
        assert_eq!((series_alpha(&gs.spec.series[0].gdo), series_alpha(&gs.spec.series[1].gdo)), (255, 255));
    }

    // 2. TrailingStudio live GraphInspector Data & Canvas controls.
    crate::helpers::inspector_click(&mut drv, "inspector.graph.apply_all")?;
    click_all(
        &mut drv,
        &["inspector.graph.alpha.25", "inspector.graph.show_raw_data", "inspector.graph.tab.canvas", "inspector.graph.paper_fill.cream"],
    )?;
    {
        let gs = drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy after studio")?;
        assert!(!gs.spec.series[0].show_raw_data && (58..=70).contains(&series_alpha(&gs.spec.series[0].gdo)));
        assert_eq!(gs.spec.paper_fill, Some(Rgba8::rgb(255, 251, 235)));
    }

    // 3. Change Graph Type survival metric / point-to-point / error display.
    open_menu_dialog(&mut drv, "ui.changeGraphType.open", json!({ "sheet_id": "g-surv" }))?;
    click_all(&mut drv, &["graph_type.survival.metric.pct_event", "graph_type.survival.point_to_point", "graph_type.survival.err.sem", "modal.ok"])?;
    match drv.state().app.document().graph_sheet(&SheetId::new("g-surv")).ok_or("missing g-surv")?.spec.series[0].gdo {
        GraphicalDataObject::KaplanMeierStep { display_metric, staircase, error_display, show_greenwood_ci, .. } => {
            assert_eq!(display_metric, SurvivalDisplayMetric::PercentCumulativeEvent);
            // SEM error bars replace the Greenwood band; only the 95% CI display shows it.
            assert!(!staircase && error_display == Some(ErrorBarMetric::Sem) && !show_greenwood_ci);
        }
        ref other => return Err(format!("expected KaplanMeierStep, got {other:?}")),
    }

    // 4. View > Row Titles toggle (`ui.view.rowTitles.toggle`) synced immediately to `data_grid`.
    select_sheet_and_settle(&mut drv, "xy-1")?;
    open_menu_dialog(&mut drv, "ui.view.rowTitles.toggle", json!({}))?;
    assert_eq!(drv.state().app.grid.row_titles_collapsed_override, Some(true));
    assert!(drv.state().views.column_grid.row_titles_collapsed);
    assert!(drv.frame_meta().find_by_widget_id("grid.row_titles.toggle").is_none());
    let col_hdr_pos = widget_rect(&drv, "grid.col_title.0")?.center();
    drv.dispatch_events(vec![
        egui::Event::PointerMoved(col_hdr_pos),
        egui::Event::PointerButton { pos: col_hdr_pos, button: egui::PointerButton::Secondary, pressed: true, modifiers: egui::Modifiers::NONE },
        egui::Event::PointerButton { pos: col_hdr_pos, button: egui::PointerButton::Secondary, pressed: false, modifiers: egui::Modifiers::NONE },
    ]);
    assert!(drv.frame_meta().find_by_widget_id("grid.col_hdr.toggle_row_titles").is_some());
    drv.click_widget_id("grid.col_hdr.toggle_row_titles")?;
    assert_eq!(drv.state().app.grid.row_titles_collapsed_override, Some(false));
    assert!(!drv.state().views.column_grid.row_titles_collapsed);

    // 5. Spaghetti trajectory hover HUD (`Rep N`).
    run_cmd(
        &mut drv.state_mut().app,
        "graph.setSeries",
        json!({ "sheet_id": "g-xy", "series_index": 0, "show_raw_data": true, "replicate_lines": ReplicateLineMode::IndividualReplicateTrajectories }),
    )?;
    select_sheet_and_settle(&mut drv, "g-xy")?;
    let scene = drv.state().app.session().render_sheet_scene(&SheetId::new("g-xy")).map_err(|e| e.to_string())?;
    let first_pt = scene.plotted_points.first().ok_or("missing plotted point for spaghetti hover")?;
    let canvas_rect = widget_rect(&drv, "canvas.viewport")?;
    let sx = ((canvas_rect.width() - 32.0).max(80.0) / (scene.width_pt.max(1.0) as f32))
        .min((canvas_rect.height() - 32.0).max(80.0) / (scene.height_pt.max(1.0) as f32));
    let paper_min =
        egui::pos2(canvas_rect.center().x - (scene.width_pt as f32) * sx * 0.5, canvas_rect.center().y - (scene.height_pt as f32) * sx * 0.5);
    drv.hover_at(egui::pos2(paper_min.x + (first_pt.center_pt.x as f32) * sx, paper_min.y + (first_pt.center_pt.y as f32) * sx))?;
    let readout = drv.state().views.canvas_view.hover_readout.as_ref().ok_or("expected spaghetti hover readout")?;
    assert!(readout.label.contains("Rep ") && readout.value_summary.contains("Rep "), "got {:?}", readout);
    Ok(())
}

#[test]
fn r13_3_create_graph_gallery_multiselect_apply_style_normalize_and_heatmap_labels() -> TestRes {
    let mut drv = make_sync_driver(build_r13_p1_seeded_project()?, 1280.0, 800.0);
    let initial_graphs = drv.state().app.document().graph_sheets.len();

    // 1. Create New Graph dialog (`one_per_data_set` + `y_axis_title`).
    open_menu_dialog(&mut drv, "ui.graph.create.open", json!({ "data_sheet_id": "xy-1" }))?;
    click_all(&mut drv, &["create_graph.kind.xy", "create_graph.one_per_data_set", "create_graph.y_axis_title"])?;
    drv.type_text("Signal (RFU)")?;
    drv.click_widget_id("modal.ok")?;
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(drv.state().app.document().graph_sheets.len(), initial_graphs + 2);
    let created_last_id = drv.state().app.document().graph_sheets.last().ok_or("missing created graph")?.id.clone();
    assert_eq!(drv.state().app.document().graph_sheets.last().ok_or("missing created graph")?.spec.y_axis.title, "Signal (RFU)");

    // 2. Portfolio Gallery `Cmd/Ctrl+Click` + `Shift+Click` -> batch `ApplyStyleFrom`.
    run_cmd(&mut drv.state_mut().app, "graph.setSpec", json!({ "sheet_id": "g-xy", "frame_preset": "PlainBoxed" }))?;
    open_menu_dialog(&mut drv, "ui.gallery.toggle", json!({ "open": true, "folder": "graphs" }))?;
    let p_xy2 = widget_center(&drv, "gallery.card.g-xy-2")?;
    drv.click_at_button(p_xy2, curvebook_ui_egui::interaction::PointerButton::Primary, KeyModifiers { ctrl: true, ..Default::default() })?;
    let p_last = widget_center(&drv, &format!("gallery.card.{}", created_last_id.as_str()))?;
    drv.click_at_button(p_last, curvebook_ui_egui::interaction::PointerButton::Primary, KeyModifiers { shift: true, ..Default::default() })?;
    assert!(drv.state().app.nav.selected_gallery_ids().len() >= 2, "expected multi-selection via Shift+Click");
    drv.click_widget_id("gallery.apply_style_from")?;
    assert!(matches!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::ApplyStyleFrom { .. }));
    click_all(&mut drv, &["apply_style.donor.0", "apply_style.target.select_all", "modal.ok"])?;
    assert_eq!(drv.state().app.document().graph_sheet(&SheetId::new("g-xy-2")).ok_or("g-xy-2")?.spec.frame_preset, FramePreset::PlainBoxed);

    // 3. Standalone Normalize Transform modal `create_new_graph` checkbox.
    let (graphs_before, results_before) = (drv.state().app.document().graph_sheets.len(), drv.state().app.document().result_sheets.len());
    select_sheet_and_settle(&mut drv, "xy-1")?;
    drv.state_mut().intents.push(UiIntent::OpenTransformModal { sheet_id: SheetId::new("xy-1"), kind: TransformModalKind::Normalize });
    drv.run_settled();
    drv.run_settled();
    click_all(&mut drv, &["edit.transform.normalize.create_graph", "modal.ok"])?;
    assert_eq!(drv.state().app.document().result_sheets.len(), results_before + 1);
    assert_eq!(drv.state().app.document().graph_sheets.len(), graphs_before + 1);

    // 4. HeatmapLabelSpec controls in Graph Inspector (`Data -> Advanced`).
    open_menu_dialog(&mut drv, "ui.inspector.open", json!({ "sheet_id": "g-heat", "tab": "data" }))?;
    click_all(
        &mut drv,
        &[
            "inspector.graph.data.advanced_toggle",
            "inspector.graph.heatmap.row_labels.numbers",
            "inspector.graph.heatmap.col_labels.letters",
            "inspector.graph.heatmap.angle.90",
        ],
    )?;
    assert_eq!(
        drv.state().app.document().graph_sheet(&SheetId::new("g-heat")).ok_or("missing g-heat")?.spec.heatmap_labels,
        HeatmapLabelSpec {
            row_labels: HeatmapRowLabelMode::RowNumbers,
            column_labels: HeatmapColumnLabelMode::ColumnLetters,
            column_angle: HeatmapColumnLabelAngle::Vertical90,
            ..HeatmapLabelSpec::default()
        }
    );
    Ok(())
}

#[test]
fn r13_5_axes_ticks_paper_fill_equalize_scaling_studio_zorder_and_context_menu() -> TestRes {
    let mut drv = make_sync_driver(build_r13_p1_seeded_project()?, 1280.0, 800.0);

    // 1. Graph Inspector `Axes -> Advanced`: TickDirection::Inside, show_tick_labels: false, AbsoluteDecimal.
    open_menu_dialog(&mut drv, "ui.inspector.open", json!({ "sheet_id": "g-xy", "tab": "axes", "target_axis": "y" }))?;
    click_all(
        &mut drv,
        &[
            "inspector.graph.axes.advanced_toggle",
            "inspector.graph.axes.tick_format",
            "inspector.graph.axes.tick_format.abs_decimal",
            "inspector.graph.axes.tick_dir.inside",
            "inspector.graph.axes.show_tick_labels",
        ],
    )?;
    {
        let y = &drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy")?.spec.y_axis;
        assert_eq!((y.tick_format, y.tick_direction, y.show_tick_labels), (TickLabelFormat::AbsoluteDecimal, TickDirection::Inside, false));
    }

    // 2. Graph Inspector `Canvas`: Page Background Fill (`Transparent` -> None).
    open_menu_dialog(&mut drv, "ui.inspector.open", json!({ "sheet_id": "g-xy", "tab": "canvas" }))?;
    drv.click_widget_id("inspector.graph.paper_fill.transparent")?;
    assert_eq!(drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("g-xy")?.spec.paper_fill, None);

    // 3. LayoutSheet: Trailing Studio `Equalize Scaling...`, Z-order chips, and right-click ZLayer::ContextMenu.
    drv.state_mut().app.nav.inspector_open = true;
    drv.state_mut().app.egui_views.trailing_collapsed_rail = false;
    select_sheet_and_settle(&mut drv, "lay-1")?;
    scroll_inspector_to(&mut drv, "inspector.layout.equalize_scaling")?;
    drv.click_widget_id("inspector.layout.equalize_scaling")?;
    assert!(matches!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::EqualizeScaling { .. }));
    click_all(&mut drv, &["equalize_scaling.mode.explicit", "equalize_scaling.percent.75", "modal.ok"])?;
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    {
        let sub0 = drv.state().app.session().render_sheet_scene(&SheetId::new("g-xy")).map_err(|e| e.to_string())?;
        let sub1 = drv.state().app.session().render_sheet_scene(&SheetId::new("g-xy-2")).map_err(|e| e.to_string())?;
        let ls = drv.state().app.document().layout_sheet(&SheetId::new("lay-1")).ok_or("missing lay-1")?;
        let [LayoutItem::LiveGraph { bounds_pt: b0, scale_percent: s0, .. }, LayoutItem::LiveGraph { bounds_pt: b1, scale_percent: s1, .. }] =
            ls.spec.items.as_slice()
        else {
            return Err("expected 2 LiveGraph items on lay-1".into());
        };
        let eff0 = (b0.width / sub0.width_pt.max(1.0)).min(b0.height / sub0.height_pt.max(1.0)) * (*s0 / 100.0);
        let eff1 = (b1.width / sub1.width_pt.max(1.0)).min(b1.height / sub1.height_pt.max(1.0)) * (*s1 / 100.0);
        assert!((eff0 - 0.75).abs() < 1e-4 && (eff1 - 0.75).abs() < 1e-4, "expected 0.75 effective scale, got ({eff0}, {eff1})");
    }

    // Studio Z-order chip -> Bring panel 0 (`p-a`) to front, then ContextMenu -> Bring `p-b` back to front.
    drv.state_mut().app.egui_views.canvas_view.selected_panel_index = Some(0);
    sync_app_to_driver(&mut drv);
    scroll_inspector_to(&mut drv, "inspector.layout.zorder.front")?;
    drv.click_widget_id("inspector.layout.zorder.front")?;
    let order =
        |d: &curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'_, crate::common::ShellTestState>| -> Result<(String, String), String> {
            let ls = d.state().app.document().layout_sheet(&SheetId::new("lay-1")).ok_or("missing lay-1")?;
            Ok((ls.spec.items[0].id().to_owned(), ls.spec.items[1].id().to_owned()))
        };
    assert_eq!(order(&drv)?, ("p-b".into(), "p-a".into()));

    let p0_center = widget_center(&drv, "canvas.layout_panel.0")?;
    drv.click_at_button(p0_center, curvebook_ui_egui::interaction::PointerButton::Secondary, KeyModifiers::default())?;
    assert_eq!(drv.frame_meta().find_by_widget_id("canvas.layout_ctx.front").ok_or("missing layout_ctx.front")?.z_layer, ZLayer::ContextMenu);
    drv.click_widget_id("canvas.layout_ctx.front")?;
    assert_eq!(order(&drv)?, ("p-a".into(), "p-b".into()));
    Ok(())
}

#[test]
fn r13_8_p1_beta_locales_3_themes_2_sizes_2_dpis_and_modal_capture() -> TestRes {
    let base_app = build_r13_p1_seeded_project()?;
    let create_case = ("ui.graph.create.open", json!({ "data_sheet_id": "xy-1" }));
    let eq_case = ("ui.layout.equalizeScaling.open", json!({ "sheet_id": "lay-1" }));
    verify_r13_matrix_and_accesskit(base_app, &[create_case.clone(), eq_case], &[create_case], |app| {
        let doc = app.document().clone();
        app.canvas_dialogs.open_equalize_scaling(&doc, &SheetId::new("lay-1"))
    })
}

// ===========================================================================
// Embedded Result Tables, Clipboard Image Handles, and Desktop View Parity Matrix
// ===========================================================================

fn encode_synthetic_png_bytes(width_px: u32, height_px: u32) -> Result<Vec<u8>, String> {
    let mut rgba = Vec::with_capacity((width_px * height_px * 4) as usize);
    for y in 0..height_px {
        for x in 0..width_px {
            let r = u8::try_from((x * 255) / width_px.max(1)).unwrap_or(255);
            let g = u8::try_from((y * 255) / height_px.max(1)).unwrap_or(255);
            rgba.extend_from_slice(&[r, g, 180, 255]);
        }
    }
    encode_png(&RasterImage { width_px, height_px, dpi: 96, rgba }).map_err(|e| e.to_string())
}

fn build_r13_p2_seeded_project() -> Result<(UiApp, Arc<StubPlatformClipboardAdapter>), String> {
    let (doc, _) = seed_xy_doc(
        "R13.8 Part 2 Suite",
        "xy-1",
        "Dose Response",
        "X",
        &[1.0, 2.0, 3.0, 4.0, 5.0],
        &[("Control", &[3.0, 5.0, 7.0, 9.0, 11.0]), ("Treated", &[5.5, 9.0, 12.5, 16.0, 19.5])],
    )?;
    let mut app = new_shell_app(doc);
    let clip = Arc::new(StubPlatformClipboardAdapter::new());
    app.set_clipboard_adapter(clip.clone());
    run_cmd(&mut app, "graph.create", json!({ "sheet_id": "g-xy", "data_sheet_id": "xy-1", "kind": "xy", "title": "Primary XY" }))?;
    run_cmd(&mut app, "analysis.run", json!({ "source_sheet_id": "xy-1", "kind": "linear_regression", "sheet_id": "res-lin" }))?;
    run_cmd(&mut app, "layout.create", json!({ "sheet_id": "lay-1", "title": "Figure 1" }))?;
    run_cmd(&mut app, "layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "g-xy", "panel_id": "p-a" }))?;
    app.sync_views();
    Ok((app, clip))
}

fn parse_result_cell_coords(widget_id: &str) -> Option<(usize, usize)> {
    let (r_str, c_str) = widget_id.strip_prefix("result.cell.")?.split_once('.')?;
    Some((r_str.parse().ok()?, c_str.parse().ok()?))
}

#[test]
fn r13_4_result_range_copy_graph_paste_table_and_format_embedded_table() -> TestRes {
    let (mut app, clip) = build_r13_p2_seeded_project()?;
    run_cmd(&mut app, "sheet.select", json!({ "sheet_id": "res-lin" }))?;
    let mut drv = make_sync_driver(app, 1280.0, 800.0);

    // 1. Select rectangular cell range in ResultSheet via click + Shift+Click, then copy via ContextMenu.
    let mut cells: Vec<(usize, usize, String, egui::Pos2)> = drv
        .frame_meta()
        .entries
        .iter()
        .filter_map(|e| parse_result_cell_coords(&e.widget_id).map(|(r, c)| (r, c, e.widget_id.clone(), e.clipped_rect.center())))
        .collect();
    cells.sort_by_key(|(r, c, _, _)| (*r, *c));
    assert!(cells.len() >= 2, "expected at least 2 rendered result cells, got {cells:?}");
    let (r0, c0, cell0_id, _) = cells[0].clone();
    let (r1, c1, _, cell1_pos) = cells
        .iter()
        .find(|(r, c, _, _)| *r > r0 && *c >= c0)
        .or_else(|| cells.iter().find(|(r, c, _, _)| *r != r0 || *c != c0))
        .cloned()
        .ok_or("missing second result cell")?;

    drv.click_widget_id(&cell0_id)?;
    drv.click_at_button(cell1_pos, curvebook_ui_egui::interaction::PointerButton::Primary, KeyModifiers { shift: true, ..Default::default() })?;
    drv.click_at_button(cell1_pos, curvebook_ui_egui::interaction::PointerButton::Secondary, KeyModifiers::default())?;
    assert_eq!(drv.frame_meta().find_by_widget_id("result.ctx.copy_selection").ok_or("missing copy_selection")?.z_layer, ZLayer::ContextMenu);
    drv.click_widget_id("result.ctx.copy_selection")?;
    assert_eq!(drv.state().last_intent_error, None);

    let copied = drv.state().app.interaction.last_copied_result_table.clone().ok_or("expected last_copied_result_table")?;
    let expected_rows: Vec<usize> = (r0.min(r1)..=r0.max(r1)).collect();
    let expected_cols: Vec<usize> = (c0.min(c1)..=c0.max(c1)).collect();
    assert_eq!(
        (&copied.source_sheet_id, &copied.selected_rows, &copied.selected_cols),
        (&SheetId::new("res-lin"), &Some(expected_rows.clone()), &Some(expected_cols.clone()))
    );
    assert!(!clip.last_text().unwrap_or_default().trim().is_empty());

    // 2. Switch to GraphSheet, right-click empty canvas -> `Paste Table` (`ZLayer::ContextMenu`).
    select_sheet_and_settle(&mut drv, "g-xy")?;
    let paper = drv.state().canvas_rect_pt.ok_or("missing canvas rect")?;
    drv.click_at_button(
        egui::pos2(paper.right() - 40.0, paper.bottom() - 40.0),
        curvebook_ui_egui::interaction::PointerButton::Secondary,
        KeyModifiers::default(),
    )?;
    let paste_tbl = drv.frame_meta().find_by_widget_id("canvas.graph_ctx.paste_table").ok_or("missing paste_table")?;
    assert!(paste_tbl.z_layer == ZLayer::ContextMenu && paste_tbl.enabled);
    drv.click_widget_id("canvas.graph_ctx.paste_table")?;
    assert_eq!(drv.state().last_intent_error, None);
    {
        let gs = drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy")?;
        let Some(GraphAnnotation::EmbeddedResultTable { result_sheet_id, selected_rows, selected_cols, .. }) = gs.spec.annotations.first() else {
            return Err(format!("expected EmbeddedResultTable, got {:?}", gs.spec.annotations));
        };
        assert_eq!((result_sheet_id, selected_rows, selected_cols), (&SheetId::new("res-lin"), &Some(expected_rows), &Some(expected_cols)));
    }

    // 3. Double-click embedded result table -> Format Embedded Table -> Apply & Cancel -> single Undo.
    dbl_click_widget(&mut drv, "canvas.graph_ann.0")?;
    assert!(matches!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::FormatEmbeddedTable { .. }));
    click_all(
        &mut drv,
        &[
            "embedded_table.transpose",
            "embedded_table.bold_headers",
            "embedded_table.font_size.9",
            "embedded_table.outer_border.15",
            "embedded_table.gridline.0",
            "embedded_table.fill.cream",
            "embedded_table.border_color.navy",
            "modal.apply",
        ],
    )?;
    assert_eq!(drv.state().last_intent_error, None);
    assert!(matches!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::FormatEmbeddedTable { .. }));
    drv.click_widget_id("modal.cancel")?;
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    {
        let gs = drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy post-format")?;
        let Some(GraphAnnotation::EmbeddedResultTable { style, .. }) = gs.spec.annotations.first() else {
            return Err("expected formatted EmbeddedResultTable".into());
        };
        assert!(style.transpose && !style.bold_headers);
        assert!(
            (style.font_size_pt - 9.0).abs() < 1e-6 && (style.outer_border_width_pt - 1.5).abs() < 1e-6 && (style.gridline_width_pt).abs() < 1e-6
        );
        assert_eq!((style.fill_color, style.border_color), (Some(Rgba8::rgb(250, 248, 242)), Rgba8::rgb(30, 58, 138)));
    }

    run_cmd(&mut drv.state_mut().app, "edit.undo", json!({}))?;
    match drv.state().app.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy post-undo")?.spec.annotations.first() {
        Some(GraphAnnotation::EmbeddedResultTable { style, .. }) => assert!(!style.transpose, "single undo must revert transpose"),
        _ => return Err("expected EmbeddedResultTable after undo".into()),
    }
    Ok(())
}

#[test]
fn r13_7_clipboard_paste_handles_shift_aspect_rotation_format_image_and_non_exported_grid() -> TestRes {
    let (mut app, clip) = build_r13_p2_seeded_project()?;
    let synth_png = encode_synthetic_png_bytes(32, 16)?;
    clip.seed_image_bytes(synth_png.clone());
    run_cmd(&mut app, "sheet.select", json!({ "sheet_id": "g-xy" }))?;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    let mut drv = make_sync_driver(app, 1280.0, 800.0);

    // 1. Cmd+V pastes clipboard PNG onto active GraphSheet (`2:1` aspect preserved).
    drv.press_key("V", KeyModifiers { meta: true, ..Default::default() })?;
    assert_eq!(drv.state().last_intent_error, None);
    let get_img =
        |d: &curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'_, crate::common::ShellTestState>| -> Result<GraphAnnotation, String> {
            d.state()
                .app
                .document()
                .graph_sheet(&SheetId::new("g-xy"))
                .and_then(|g| g.spec.annotations.first().cloned())
                .ok_or_else(|| "missing annotation".into())
        };
    let (init_w, init_h) = match get_img(&drv)? {
        GraphAnnotation::EmbeddedImage { asset_id, bounds_pt, lock_aspect_ratio, .. } => {
            assert!(lock_aspect_ratio && (bounds_pt.width / bounds_pt.height - 2.0).abs() < 0.05);
            assert!(drv.state().app.document().image_asset(&asset_id).is_some());
            (bounds_pt.width, bounds_pt.height)
        }
        other => return Err(format!("expected EmbeddedImage, got {other:?}")),
    };

    // 2. Click embedded image -> corner & rotation handles at `ZLayer::FloatingOverlay`.
    drv.click_widget_id("canvas.graph_ann.0")?;
    for wid in ["canvas.image.handle.nw", "canvas.image.handle.ne", "canvas.image.handle.sw", "canvas.image.handle.se", "canvas.image.handle.rotate"]
    {
        assert_eq!(drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?.z_layer, ZLayer::FloatingOverlay);
    }

    // 3-5. Locked SE drag -> Shift-unlocked SE drag -> rotate handle drag.
    let se1 = widget_center(&drv, "canvas.image.handle.se")?;
    drv.drag(se1, se1 + egui::vec2(60.0, 10.0))?;
    if let GraphAnnotation::EmbeddedImage { bounds_pt, .. } = get_img(&drv)? {
        assert!(bounds_pt.width > init_w + 10.0 && bounds_pt.height > init_h + 5.0 && (bounds_pt.width / bounds_pt.height - 2.0).abs() < 0.05);
    }
    let se2 = widget_center(&drv, "canvas.image.handle.se")?;
    drv.drag_with_modifiers(se2, se2 + egui::vec2(100.0, -25.0), KeyModifiers { shift: true, ..Default::default() })?;
    if let GraphAnnotation::EmbeddedImage { bounds_pt, .. } = get_img(&drv)? {
        assert!((bounds_pt.width / bounds_pt.height - 2.0).abs() > 0.25, "Shift drag must unlock aspect ratio");
    }
    let rot = widget_center(&drv, "canvas.image.handle.rotate")?;
    drv.drag(rot, rot + egui::vec2(45.0, 20.0))?;
    if let GraphAnnotation::EmbeddedImage { rotation_deg, .. } = get_img(&drv)? {
        assert!(rotation_deg.abs() > 1.0, "expected non-zero rotation_deg, got {rotation_deg}");
    }

    // 6. Double-click embedded image -> Format Image -> 4-edge crop + border + rotation.
    dbl_click_widget(&mut drv, "canvas.graph_ann.0")?;
    assert!(matches!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::FormatImage { .. }));
    click_all(
        &mut drv,
        &[
            "format_image.crop.left_plus4",
            "format_image.crop.right_plus4",
            "format_image.crop.top_plus4",
            "format_image.crop.bottom_plus4",
            "format_image.border.enabled",
            "format_image.border.width.1",
            "format_image.rotation.90",
            "modal.ok",
        ],
    )?;
    assert_eq!(drv.state().last_intent_error, None);
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    if let GraphAnnotation::EmbeddedImage { crop, border, rotation_deg, .. } = get_img(&drv)? {
        assert!([crop.left_pt, crop.right_pt, crop.top_pt, crop.bottom_pt].iter().all(|v| (*v - 4.0).abs() < 1e-6));
        assert!(border.is_some() && (rotation_deg - 90.0).abs() < 1e-6);
    }

    // 7. Toggle Canvas Grid via Trailing Studio -> non-exported SVG & PNG parity.
    assert!(!drv.state().app.canvas_dialogs.grid_overlay_visible && !render_grid_overlay_shown(&drv.state().app));
    let export_pair = |app: &UiApp| -> Result<(String, Vec<u8>), String> {
        let sc = app.session().render_sheet_scene(&SheetId::new("g-xy")).map_err(|e| e.to_string())?;
        let svg = render_svg(&sc, &SvgExportOptions::default()).map_err(|e| e.to_string())?;
        let png = encode_png(&render_scene(&sc, RenderTargetSpec { width_px: 360, height_px: 260, dpi: 96 }).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        Ok((svg, png))
    };
    let (svg_off, png_off) = export_pair(&drv.state().app)?;
    click_all(&mut drv, &["inspector.graph.tab.canvas", "inspector.canvas.grid_overlay"])?;
    assert!(drv.state().app.canvas_dialogs.grid_overlay_visible && render_grid_overlay_shown(&drv.state().app));
    assert_eq!(export_pair(&drv.state().app)?, (svg_off, png_off), "Canvas Grid must NOT appear in exported SVG/PNG");

    // 8. LayoutItem::EmbeddedImage shows corner & rotate handles when selected.
    run_cmd(&mut drv.state_mut().app, "edit.pasteImage", json!({ "target_sheet_id": "lay-1", "bytes_base64": encode_base64(&synth_png) }))?;
    select_sheet_and_settle(&mut drv, "lay-1")?;
    let ls_img_idx = drv
        .state()
        .app
        .document()
        .layout_sheet(&SheetId::new("lay-1"))
        .and_then(|ls| ls.spec.items.iter().position(|it| matches!(it, LayoutItem::EmbeddedImage { .. })))
        .ok_or("missing layout EmbeddedImage")?;
    drv.click_widget_id(&format!("canvas.layout_panel.{ls_img_idx}"))?;
    assert!(drv.frame_meta().find_by_widget_id("canvas.image.handle.nw").is_some());
    assert!(drv.frame_meta().find_by_widget_id("canvas.image.handle.rotate").is_some());
    Ok(())
}

#[test]
fn r13_8_p2_beta_locales_3_themes_2_sizes_2_dpis_and_modal_capture() -> TestRes {
    let (mut base_app, clip) = build_r13_p2_seeded_project()?;
    clip.seed_image_bytes(encode_synthetic_png_bytes(32, 16)?);
    run_cmd(&mut base_app, "edit.pasteResultTable", json!({ "source_sheet_id": "res-lin", "target_sheet_id": "g-xy" }))?;
    run_cmd(&mut base_app, "sheet.select", json!({ "sheet_id": "g-xy" }))?;
    base_app.sync_views();
    let mut b_drv = make_sync_driver(base_app, 1280.0, 800.0);
    b_drv.press_key("V", KeyModifiers { meta: true, ..Default::default() })?;
    let cases = [
        ("ui.embeddedTable.format.open", json!({ "sheet_id": "g-xy", "annotation_index": 0 })),
        ("ui.image.format.open", json!({ "sheet_id": "g-xy", "annotation_index": 1 })),
    ];
    verify_r13_matrix_and_accesskit(b_drv.state().app.clone(), &cases, &cases, |app| {
        let doc = app.document().clone();
        app.canvas_dialogs.open_format_image(&doc, &SheetId::new("g-xy"), 1)
    })
}

#[test]
fn cb121_export_figure_seeds_aspect_ratio_and_locks_width_height_and_presets() -> TestRes {
    use curvebook_doc::SizePt;

    // 1. Square (400 x 400 pt) GraphSheet seeds 1:1 dimensions at 300 DPI and keeps 1:1 across 85 mm preset & width/height edits.
    let mut doc = ProjectDocument::new("Square Export").map_err(|e| e.to_string())?;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?;
    for r in 0..3 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        col.data_sets[1].cells[r][0] = Cell::number((r + 3) as f64);
    }
    let ds = DataSheet::new("ds-sq", "Sq", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
    let mut gs = GraphSheet::new_uninitialized_for_data("gs-sq", &ds).map_err(|e| e.to_string())?;
    gs.spec.canvas_size_pt = SizePt::new(400.0, 400.0);
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    doc.add_graph_sheet(gs).map_err(|e| e.to_string())?;

    let mut app = new_shell_app(doc);
    app.sync_views();
    let doc_snap = app.document().clone();
    app.canvas_dialogs.open_export_figure_for_doc(&doc_snap, &SheetId::new("gs-sq"));
    let expected_seed = ((400.0_f64 / 72.0) * 300.0).round() as u32;
    assert_eq!(
        (app.canvas_dialogs.export_figure.width_px, app.canvas_dialogs.export_figure.height_px, app.canvas_dialogs.export_figure.lock_aspect_ratio),
        (expected_seed, expected_seed, true)
    );

    let mut driver = make_sync_driver(app, 1280.0, 800.0);
    driver.run_settled();
    driver.click_widget_id("export.preset.85mm")?;
    let ef = &driver.state().app.canvas_dialogs.export_figure;
    let expected_85 = ((85.0_f64 / 25.4) * 300.0).round() as u32;
    assert_eq!((ef.width_px, ef.height_px), (expected_85, expected_85), "85mm preset on 1:1 graph must keep height_px == width_px");

    let (_, params, _) = capture_export_ok(&driver)?;
    assert_eq!(params, json!({ "sheet_id": "gs-sq", "width_px": expected_85, "height_px": expected_85, "dpi": 300 }));

    // 2. Rectangular (3:2) GraphSheet scales height proportionally when width changes, and honors unlocking aspect ratio.
    driver.state_mut().app.canvas_dialogs.export_figure.set_width_preserving_aspect(1200, 1.5);
    assert_eq!((driver.state().app.canvas_dialogs.export_figure.width_px, driver.state().app.canvas_dialogs.export_figure.height_px), (1200, 800));
    driver.state_mut().app.canvas_dialogs.export_figure.set_height_preserving_aspect(600, 1.5);
    assert_eq!((driver.state().app.canvas_dialogs.export_figure.width_px, driver.state().app.canvas_dialogs.export_figure.height_px), (900, 600));
    driver.click_widget_id("export.lock_aspect_ratio")?;
    assert!(!driver.state().app.canvas_dialogs.export_figure.lock_aspect_ratio);
    driver.state_mut().app.canvas_dialogs.export_figure.set_width_preserving_aspect(1500, 1.5);
    assert_eq!((driver.state().app.canvas_dialogs.export_figure.width_px, driver.state().app.canvas_dialogs.export_figure.height_px), (1500, 600));
    Ok(())
}

#[test]
fn extract_from_column_table_can_choose_later_column_as_x() -> TestRes {
    let (doc, id) = seed_column_doc(
        "Extract X",
        "measurements",
        "Measurements",
        ColumnDesignHint::UnpairedReplicates,
        &[("Response", &[10.0, 20.0]), ("Dose", &[1.0, 2.0])],
    )?;
    let mut driver = ShellFixture::from_doc(doc).into_human_driver();
    let _ = crate::common::push_and_commit_intent(
        &mut driver,
        UiIntent::OpenTransformModal { sheet_id: id, kind: TransformModalKind::ExtractAndRearrange },
    );
    driver.click_widget_id("edit.tab.data_arrangement")?;
    driver.click_widget_id("edit.transform.extract.role.x")?;
    driver.click_widget_id("edit.transform.extract.role.x.opt.1")?;
    driver.click_widget_id("modal.ok")?;
    assert_eq!(driver.state().last_intent_error, None);
    let result = driver.state().app.document().result_sheets.last().ok_or("missing extraction result")?;
    let TableArchetype::Xy(xy) = &result.analyzable_data.as_ref().ok_or("missing analyzed data")?.archetype else {
        return Err("expected XY data".into());
    };
    assert_eq!(xy.x_title, "Dose");
    assert_eq!(xy.x_value_at(1), Some(2.0));
    assert_eq!(xy.data_sets[0].title, "Response");
    assert_eq!(xy.data_sets[0].cells[1][0].active_number(), Some(20.0));
    Ok(())
}

#[test]
fn n8_property_consistency_and_linked_format_points_round_trip() -> TestRes {
    use crate::helpers::{inspector_click, inspector_set_textbox_commit, open_graph_inspector_driver, scroll_inspector_to, seed_xy_app};

    let marker_color_size = |gs: &GraphSheet| -> Result<(Rgba8, f64), String> {
        match &gs.spec.series[0].gdo {
            GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } => Ok((m.fill_color, m.size_pt)),
            other => Err(format!("expected ScatterAndLine with marker, got {other:?}")),
        }
    };

    // Seed an XY table with an auto-linked graph + an unlinked Column table to verify Data->Graph linking and Overt Mistake #5 guard.
    let (mut app, xy_id) = seed_xy_app(&[1.0, 2.0, 3.0, 4.0], &[10.0, 20.0, 30.0, 40.0]);
    let gid = SheetId::new("g-xy");
    app.execute_command("graph.create", json!({ "sheet_id": gid.as_str(), "data_sheet_id": xy_id.as_str(), "kind": "xy", "title": "XY Plot" }))
        .map_err(|e| e.to_string())?;

    let (unlinked_doc, unlinked_col_id) =
        seed_column_doc("Unlinked", "col-unlinked", "Unlinked Col", ColumnDesignHint::UnpairedReplicates, &[("A", &[1.0, 2.0, 3.0])])?;
    if let Some(ds_unlinked) = unlinked_doc.data_sheet(&unlinked_col_id) {
        let mut next_doc = app.document().clone();
        next_doc.add_data_sheet(ds_unlinked.clone()).map_err(|e| e.to_string())?;
        app = UiApp::from_session(Session::from_document(next_doc));
    }

    // Invoking ui.formatPoints.open on an unlinked data table gives the localized linked-graph prerequisite error.
    app.execute_command("sheet.select", json!({ "sheet_id": unlinked_col_id.as_str() })).map_err(|e| e.to_string())?;
    app.sync_views();
    let err = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.formatPoints.open", &json!({})).unwrap_err();
    assert!(err.contains("Create or link a graph"), "unexpected error: {err}");
    let menu_tree = inspect_ui_tree(&app, Some("menu"), false);
    let fp_menu = menu_tree.find_widget("menu.ui.formatPoints.open");
    if let Some(node) = fp_menu {
        assert!(!node.enabled);
        assert!(node.disabled_reason.as_deref().is_some_and(|r| r.contains("graph")));
    }

    // Invoking ui.formatPoints.open while viewing the linked Data table with a selected cell resolves to `g-xy` and its points!
    app.execute_command("sheet.select", json!({ "sheet_id": xy_id.as_str() })).map_err(|e| e.to_string())?;
    app.sync_views();
    app.grid.select_single_for_sheet(&xy_id, GridCellCoord::new(1, 0, 0));
    let fp_res = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.formatPoints.open", &json!({}))?.ok_or("missing response")?;
    assert_eq!(fp_res.get("dialog").and_then(Value::as_str), Some("FormatSelectedPoints"));
    assert_eq!(fp_res.get("graph_sheet_id").and_then(Value::as_str), Some("g-xy"));
    assert_eq!(fp_res.get("selected_count").and_then(Value::as_u64), Some(1));

    let mut fp_drv = ShellFixture::driver_at(app, 1280.0, 800.0);
    fp_drv.click_widget_id("fmt_pts.col.Red")?;
    fp_drv.click_widget_id("fmt_pts.sym.Diamond")?;
    fp_drv.click_widget_id("modal.ok")?;
    let gs_after_pts = fp_drv.state().app.document().graph_sheet(&gid).ok_or("missing g-xy")?;
    assert!(!gs_after_pts.spec.point_overrides.is_empty(), "FormatSelectedPoints commit must store point overrides");
    fp_drv.state_mut().app.execute_command("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert!(fp_drv.state().app.document().graph_sheet(&gid).ok_or("missing g-xy")?.spec.point_overrides.is_empty());

    // Graph Inspector round-trip: series color, symbol size spinner drag, and Y-axis range with Undo parity.
    let mut app_insp = fp_drv.state().app.clone();
    app_insp.execute_command("sheet.select", json!({ "sheet_id": gid.as_str() })).map_err(|e| e.to_string())?;
    app_insp.sync_views();
    let mut drv = ShellFixture::driver_at(app_insp, 1440.0, 720.0);
    open_graph_inspector_driver(&mut drv, &gid, "data")?;

    let (orig_color, orig_size) = marker_color_size(drv.state().app.document().graph_sheet(&gid).ok_or("missing g-xy")?)?;
    inspector_click(&mut drv, "inspector.graph.series_color")?;
    drv.click_widget_id("inspector.graph.color.2")?;
    let (new_color, _) = marker_color_size(drv.state().app.document().graph_sheet(&gid).ok_or("missing g-xy")?)?;
    assert_ne!(new_color, orig_color, "Inspector color swatch click must update target series color");

    scroll_inspector_to(&mut drv, "inspector.graph.symbol_size_pt")?;
    let spin_rect = drv.frame_meta().find_by_widget_id("inspector.graph.symbol_size_pt").ok_or("missing size spinner")?.clipped_rect;
    drv.drag(egui::pos2(spin_rect.left() + 12.0, spin_rect.center().y), egui::pos2(spin_rect.left() + 36.0, spin_rect.center().y))?;
    let (_, new_size) = marker_color_size(drv.state().app.document().graph_sheet(&gid).ok_or("missing g-xy")?)?;
    assert!((new_size - orig_size).abs() > 0.1, "symbol size drag must update series size_pt ({orig_size} -> {new_size})");

    drv.click_widget_id("inspector.graph.tab.axes")?;
    inspector_click(&mut drv, "inspector.graph.axes.target.Y")?;
    inspector_click(&mut drv, "inspector.graph.axes.auto")?;
    inspector_set_textbox_commit(&mut drv, "inspector.graph.axes.min", "5")?;
    inspector_set_textbox_commit(&mut drv, "inspector.graph.axes.max", "55")?;
    let y_seg = &drv.state().app.document().graph_sheet(&gid).ok_or("missing g-xy")?.spec.y_axis.segments[0];
    assert_eq!((y_seg.min, y_seg.max), (Some(5.0), Some(55.0)));

    drv.state_mut().app.execute_command("edit.undo", json!({})).map_err(|e| e.to_string())?;
    let y_after_undo = &drv.state().app.document().graph_sheet(&gid).ok_or("missing g-xy")?.spec.y_axis.segments[0];
    assert_ne!(y_after_undo.max, Some(55.0), "edit.undo must revert the Y max edit");
    Ok(())
}

#[test]
fn backed_shell_commands_and_text_formatting_round_trip() -> TestRes {
    use crate::helpers::seed_mv_app;
    use curvebook_text::{SpanSlope, SpanWeight, TextBoxAlign, parse_markup, parse_text_box_directives};

    let (mut app, mv_id) = seed_mv_app(2, 4);
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "xy-cmd", "title": "Dose XY", "kind": "xy", "cols": 2, "rows": 4, "auto_graph": true, "auto_info": true }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("table.setXCells", json!({ "sheet_id": "xy-cmd", "values": [1.0, 2.0, 3.0, 4.0] })).map_err(|e| e.to_string())?;
    app.execute_command(
        "table.setCells",
        json!({ "sheet_id": "xy-cmd", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 30.0 }, { "row": 3, "col": 0, "value": 40.0 }] }),
    )
    .map_err(|e| e.to_string())?;
    let info_id = app.document().info_sheets.first().ok_or("missing auto info")?.id.as_str().to_owned();
    let g1_id = app.document().graph_sheets.first().ok_or("missing auto graph")?.id.as_str().to_owned();
    app.execute_command("info.setConstant", json!({ "sheet_id": info_id, "name": "Baseline", "value": "12 nM" })).map_err(|e| e.to_string())?;

    // Layout with 2 panels + TextCallout, plus TextBox annotation on `g1_id`.
    app.execute_command("graph.create", json!({ "sheet_id": "g-cmd-2", "data_sheet_id": "xy-cmd", "kind": "xy", "title": "Secondary Plot" }))
        .map_err(|e| e.to_string())?;
    app.execute_command("layout.create", json!({ "sheet_id": "lay-cmd", "title": "Main Layout" })).map_err(|e| e.to_string())?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "lay-cmd", "graph_sheet_id": g1_id })).map_err(|e| e.to_string())?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": "lay-cmd", "graph_sheet_id": "g-cmd-2", "bounds_pt": [260.0, 20.0, 200.0, 140.0] }))
        .map_err(|e| e.to_string())?;
    let mut doc_mut = app.document().clone();
    if let Some(gs) = doc_mut.graph_sheet_mut(&SheetId::new(&g1_id)) {
        gs.spec.annotations.push(GraphAnnotation::TextBox {
            bounds_pt: RectPt::new(40.0, 40.0, 120.0, 32.0),
            markdown: String::from("Label"),
            bordered: true,
        });
    }
    if let Some(ls) = doc_mut.layout_sheet_mut(&SheetId::new("lay-cmd")) {
        ls.spec.items.push(LayoutItem::TextCallout {
            id: String::from("callout-cmd"),
            markdown: String::from("Callout"),
            bounds_pt: RectPt::new(20.0, 200.0, 140.0, 32.0),
            font_size_pt: 11.0,
        });
    }
    app = UiApp::from_session(Session::from_document(doc_mut));

    // 1. Edit > Clear via selection on `xy-cmd`.
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-cmd" })).map_err(|e| e.to_string())?;
    app.sync_views();
    app.grid.select_single_for_sheet(&SheetId::new("xy-cmd"), GridCellCoord::new(1, 0, 0));
    let clr = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.clear", &json!({}))?.ok_or("clear payload")?;
    assert_ne!(clr.get("applied"), Some(&json!(false)));
    assert!(app.document().data_sheet(&SheetId::new("xy-cmd")).ok_or("missing xy-cmd")?.cell(CellCoord::new(1, 0, 0)).is_some_and(Cell::is_empty));
    app.execute_command("edit.undo", json!({})).map_err(|e| e.to_string())?;

    // 2. Edit > Rename Sheet… & Reorder Sheets… & Decimal Format… & Insert Column/Rows… & Recode Levels… & Help > Manual
    {
        let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.sheet.rename.open", &json!({ "sheet_id": "xy-cmd" }))?;
        let mut drv = ShellFixture::driver_at(app, 1280.0, 800.0);
        set_textbox(&mut drv, "dialog.sheet.rename.input", "Dose Renamed")?;
        drv.click_widget_id("modal.ok")?;
        assert_eq!(drv.state().app.document().data_sheet(&SheetId::new("xy-cmd")).ok_or("missing")?.title, "Dose Renamed");

        let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut drv.state_mut().app, "ui.sheet.reorder.open", &json!({}))?;
        sync_app_to_driver(&mut drv);
        drv.click_widget_id("dialog.sheet.reorder.up")?;
        drv.click_widget_id("modal.ok")?;
        assert_eq!(drv.state().app.document().data_sheets.first().map(|s| s.id.as_str()), Some("xy-cmd"));

        let _ = curvebook_ui_egui::control_io::dispatch_ui_command(
            &mut drv.state_mut().app,
            "ui.table.decimalFormat.open",
            &json!({ "sheet_id": "xy-cmd" }),
        )?;
        sync_app_to_driver(&mut drv);
        drv.click_widget_id("modal.ok")?;

        let _ = curvebook_ui_egui::control_io::dispatch_ui_command(
            &mut drv.state_mut().app,
            "ui.table.insertColumnOrRows.open",
            &json!({ "sheet_id": "xy-cmd" }),
        )?;
        sync_app_to_driver(&mut drv);
        drv.click_widget_id("modal.ok")?;
        assert!(drv.state().app.document().data_sheet(&SheetId::new("xy-cmd")).ok_or("missing")?.archetype.row_count() >= 5);

        let _ = curvebook_ui_egui::control_io::dispatch_ui_command(
            &mut drv.state_mut().app,
            "ui.table.recodeLevels.open",
            &json!({ "sheet_id": mv_id.as_str() }),
        )?;
        sync_app_to_driver(&mut drv);
        set_textbox(&mut drv, "dialog.table.recode_levels.to.0", "Control Renamed")?;
        drv.click_widget_id("modal.ok")?;
        assert!(matches!(
            drv.state().app.document().data_sheet(&mv_id).and_then(|d| match &d.archetype {
                TableArchetype::MultipleVariables(mv) => match &mv.variables[0].cells[0].value {
                    CellValue::Text(s) => Some(s.as_str()),
                    _ => None,
                },
                _ => None,
            }),
            Some("Control Renamed")
        ));

        // Offline Help > User Manual switches section without network.
        let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut drv.state_mut().app, "app.manual", &json!({}))?;
        sync_app_to_driver(&mut drv);
        drv.click_widget_id("dialog.help.manual.sec.1")?;
        drv.click_widget_id("modal.ok")?;

        app = drv.state().app.clone();
    }

    // 3. Change > Remove Constant on Info sheet, Link Constant…, Go to Source Data, CLD, Arrange Order, Quick Analysis.
    app.execute_command("sheet.select", json!({ "sheet_id": info_id.as_str() })).map_err(|e| e.to_string())?;
    app.sync_views();
    let rm_res = curvebook_ui_egui::control_io::dispatch_ui_command(
        &mut app,
        "ui.info.removeConstant",
        &json!({ "sheet_id": info_id.as_str(), "name": "Baseline" }),
    )?
    .ok_or("rm")?;
    assert_ne!(rm_res.get("applied"), Some(&json!(false)));
    assert!(!app.document().info_sheet(&SheetId::new(&info_id)).ok_or("missing info")?.constants.iter().any(|c| c.name == "Baseline"));

    let lc_res = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.graph.linkConstant.open", &json!({ "sheet_id": g1_id.as_str() }))?
        .ok_or("lc")?;
    assert_eq!(lc_res.get("dialog").and_then(Value::as_str), Some("ConstantHookPicker"));
    app.canvas_dialogs.active_dialog = ActiveDialog::None;

    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.graph.goToSourceData", &json!({ "sheet_id": g1_id.as_str() }))?;
    assert_eq!(app.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("xy-cmd"));

    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "col-cld", "title": "CLD Cols", "kind": "column", "cols": 3, "rows": 3, "auto_graph": false, "auto_info": false }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command(
        "table.setCells",
        json!({ "sheet_id": "col-cld", "edits": [
        { "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 },
        { "row": 0, "col": 1, "value": 5.0 }, { "row": 1, "col": 1, "value": 6.0 }, { "row": 2, "col": 1, "value": 7.0 },
        { "row": 0, "col": 2, "value": 10.0 }, { "row": 1, "col": 2, "value": 11.0 }, { "row": 2, "col": 2, "value": 12.0 }
    ] }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("graph.create", json!({ "sheet_id": "g-cld", "data_sheet_id": "col-cld", "kind": "column", "title": "CLD Graph" }))
        .map_err(|e| e.to_string())?;
    app.execute_command("analysis.run", json!({ "source_sheet_id": "col-cld", "sheet_id": "res-cld", "kind": "one_way_anova" }))
        .map_err(|e| e.to_string())?;
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(
        &mut app,
        "ui.graph.compactLetterDisplay",
        &json!({ "sheet_id": "g-cld", "enabled": true }),
    )?;
    let _ =
        curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.layout.bringToFront", &json!({ "sheet_id": "lay-cmd", "panel_index": 0 }))?;
    let lay = app.document().layout_sheet(&SheetId::new("lay-cmd")).ok_or("missing lay-cmd")?;
    assert!(
        matches!(lay.spec.items.iter().rfind(|i| matches!(i, LayoutItem::LiveGraph { .. })), Some(LayoutItem::LiveGraph { graph_sheet_id, .. }) if graph_sheet_id.as_str() == g1_id)
    );

    // 4. Text formatting commands on Graph TextBox and Layout TextCallout.
    for (cmd, params) in [
        ("ui.text.toggleBold", json!({ "sheet_id": g1_id.as_str(), "annotation_index": 0 })),
        ("ui.text.toggleItalic", json!({ "sheet_id": g1_id.as_str(), "annotation_index": 0 })),
        ("ui.text.toggleUnderline", json!({ "sheet_id": g1_id.as_str(), "annotation_index": 0 })),
        ("ui.text.setFont", json!({ "sheet_id": g1_id.as_str(), "annotation_index": 0, "font": "serif" })),
        ("ui.text.setColor", json!({ "sheet_id": g1_id.as_str(), "annotation_index": 0, "color": "#DC2626" })),
        ("ui.text.setAlign", json!({ "sheet_id": g1_id.as_str(), "annotation_index": 0, "align": "center" })),
        ("ui.text.larger", json!({ "sheet_id": g1_id.as_str(), "annotation_index": 0 })),
    ] {
        let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, cmd, &params)?;
    }
    let gs = app.document().graph_sheet(&SheetId::new(&g1_id)).ok_or("missing g1")?;
    let GraphAnnotation::TextBox { markdown, .. } = &gs.spec.annotations[0] else {
        return Err("expected TextBox".into());
    };
    let (align, _font_pt, body_md) = parse_text_box_directives(markdown);
    assert_eq!(align, TextBoxAlign::Center);
    let rich = parse_markup(body_md);
    assert!(rich.spans.iter().any(|s| s.weight == SpanWeight::Bold && s.slope == SpanSlope::Italic && s.underline));

    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(
        &mut app,
        "ui.text.setSize",
        &json!({ "sheet_id": "lay-cmd", "item_index": 1, "size_pt": 14.0 }),
    )?;
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.text.smaller", &json!({ "sheet_id": "lay-cmd", "item_index": 1 }))?;
    let lay_after = app.document().layout_sheet(&SheetId::new("lay-cmd")).ok_or("missing lay-cmd")?;
    let LayoutItem::TextCallout { font_size_pt, .. } = &lay_after.spec.items[1] else {
        return Err("expected TextCallout".into());
    };
    assert!((*font_size_pt - 12.0).abs() < 1e-6, "expected 14 - 2 = 12 pt, got {font_size_pt}");

    // 5. Quick-Analysis shortcuts per table archetype.
    let before_res = app.document().result_sheets.len();
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.analyze.quick", &json!({ "sheet_id": "xy-cmd" }))?;
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.analyze.quick", &json!({ "sheet_id": mv_id.as_str() }))?;
    assert_eq!(app.document().result_sheets.len(), before_res + 2);
    Ok(())
}

#[test]
fn ui_table_clear_respects_sheet_ownership_and_clears_dragged_range() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = UiApp::new();
    for (id, title, base) in [("ds-a", "Sheet A", 10.0), ("ds-b", "Sheet B", 100.0)] {
        app.execute_command(
            "sheet.createData",
            json!({ "sheet_id": id, "title": title, "kind": "column", "cols": 2, "rows": 3, "auto_graph": false, "auto_info": false }),
        )
        .map_err(|e| e.to_string())?;
        app.execute_command(
            "table.setCells",
            json!({ "sheet_id": id, "edits": [
                { "row": 0, "col": 0, "value": base + 1.0 }, { "row": 0, "col": 1, "value": base + 2.0 },
                { "row": 1, "col": 0, "value": base + 3.0 }, { "row": 1, "col": 1, "value": base + 4.0 },
                { "row": 2, "col": 0, "value": base + 5.0 }, { "row": 2, "col": 1, "value": base + 6.0 }
            ] }),
        )
        .map_err(|e| e.to_string())?;
    }

    // Select a 2x2 dragged range (0,0)..=(1,1) on Sheet A.
    let sheet_a = SheetId::new("ds-a");
    let sheet_b = SheetId::new("ds-b");
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-a" })).map_err(|e| e.to_string())?;
    app.sync_views();
    app.grid.select_single_for_sheet(&sheet_a, GridCellCoord::new(0, 0, 0));
    app.grid.tool.extend_selection(GridCellCoord::new(1, 1, 0));

    // Switch active sheet to Sheet B without changing grid selection: Clear must be a safe no-op.
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-b" })).map_err(|e| e.to_string())?;
    app.sync_views();
    let cross = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.clear", &json!({}))?.ok_or("cross-sheet payload")?;
    assert_eq!(cross.get("applied"), Some(&json!(false)), "cross-sheet clear must be a no-op");
    let ds_b = app.document().data_sheet(&sheet_b).ok_or("missing ds-b")?;
    for row in 0..3 {
        for col in 0..2 {
            assert!(
                !ds_b.cell(CellCoord::new(row, col, 0)).is_none_or(Cell::is_empty),
                "Sheet B cell ({row},{col}) must not be erased by Sheet A selection"
            );
        }
    }

    // Switch back to Sheet A: Clear must erase the entire 2x2 dragged range atomically.
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-a" })).map_err(|e| e.to_string())?;
    app.sync_views();
    let same = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.clear", &json!({}))?.ok_or("same-sheet payload")?;
    assert_ne!(same.get("applied"), Some(&json!(false)));
    let ds_a = app.document().data_sheet(&sheet_a).ok_or("missing ds-a")?;
    for row in 0..2 {
        for col in 0..2 {
            assert!(ds_a.cell(CellCoord::new(row, col, 0)).is_some_and(Cell::is_empty), "Sheet A dragged cell ({row},{col}) must be cleared");
        }
    }
    for col in 0..2 {
        assert!(!ds_a.cell(CellCoord::new(2, col, 0)).is_none_or(Cell::is_empty), "Sheet A unselected cell (2,{col}) must remain intact");
    }

    // Single Undo restores the whole cleared range.
    app.execute_command("edit.undo", json!({})).map_err(|e| e.to_string())?;
    let ds_a_restored = app.document().data_sheet(&sheet_a).ok_or("missing ds-a after undo")?;
    for row in 0..2 {
        for col in 0..2 {
            assert!(
                !ds_a_restored.cell(CellCoord::new(row, col, 0)).is_none_or(Cell::is_empty),
                "Sheet A cell ({row},{col}) must be restored by single undo"
            );
        }
    }
    Ok(())
}

#[test]
fn decimal_format_modal_preserves_existing_custom_pvalue_format() -> TestRes {
    let mut app = UiApp::new();
    app.execute_command("project.new", json!({ "title": "Custom P-Value Format" })).map_err(|e| e.to_string())?;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-1", "title": "Data", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false, "auto_info": false }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command(
        "table.setCells",
        json!({
            "sheet_id": "ds-1",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 10.0 },
                { "row": 1, "col": 0, "value": 2.0 }, { "row": 1, "col": 1, "value": 11.0 },
                { "row": 2, "col": 0, "value": 3.0 }, { "row": 2, "col": 1, "value": 12.0 }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command(
        "stats.run",
        json!({
            "sheet_id": "rs-1",
            "source_sheet_id": "ds-1",
            "kind": "descriptive_stats",
            "p_value_format": { "Custom": { "decimals": 6, "scientific_below": null } }
        }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": "rs-1" })).map_err(|e| e.to_string())?;
    app.sync_views();

    let rs_id = SheetId::new("rs-1");
    let expected = curvebook_doc::PValueFormat::Custom { decimals: 6, scientific_below: None };
    assert_eq!(app.document().result_sheet(&rs_id).ok_or("missing rs-1")?.analysis.p_value_format, expected);

    let mut driver = make_sync_driver(app, 1280.0, 800.0);
    let modal = curvebook_ui_egui::egui_shell::app_modals::build_decimal_format_modal(driver.state().app.document(), &rs_id, None)
        .ok_or("expected DecimalFormat modal for rs-1")?;
    driver.state_mut().views.app_modals.shell_action = Some(modal);
    driver.step_single_frame();
    driver.step_single_frame();
    assert!(
        driver.frame_meta().find_by_widget_id("dialog.table.decimal_format.p_custom").is_some(),
        "DecimalFormat modal must expose Custom P-value format option"
    );

    // Clicking Apply without changing format must preserve the existing 6-decimal custom P-value format.
    driver.click_widget_id("modal.ok")?;
    assert!(driver.state().views.app_modals.shell_action.is_none(), "DecimalFormat modal should close on Apply");
    assert_eq!(
        driver.state().app.document().result_sheet(&rs_id).ok_or("missing rs-1 after apply")?.analysis.p_value_format,
        expected,
        "Apply without changing P-value format must preserve 6-decimal Custom format"
    );
    Ok(())
}

#[test]
fn rename_sheet_modal_confirms_on_return_key() -> TestRes {
    let mut app = UiApp::new();
    app.execute_command("project.new", json!({ "title": "Rename Return Test" })).map_err(|e| e.to_string())?;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-ren", "title": "Original", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-ren" })).map_err(|e| e.to_string())?;
    app.sync_views();

    let ds_id = SheetId::new("ds-ren");
    let mut driver = make_sync_driver(app, 1280.0, 800.0);
    let modal = curvebook_ui_egui::egui_shell::app_modals::build_rename_sheet_modal(driver.state().app.document(), &ds_id)
        .ok_or("expected RenameSheet modal")?;
    driver.state_mut().views.app_modals.shell_action = Some(modal);
    driver.step_single_frame();
    driver.step_single_frame();

    // Blank draft must not confirm on Return.
    if let Some(curvebook_ui_egui::egui_shell::app_modals::ShellActionModal::RenameSheet { title, .. }) =
        &mut driver.state_mut().views.app_modals.shell_action
    {
        title.clear();
    }
    driver.step_single_frame();
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(driver.state().views.app_modals.shell_action.is_some(), "empty rename draft must stay open on Return");
    assert_eq!(driver.state().app.document().data_sheet(&ds_id).ok_or("missing ds-ren")?.title, "Original");

    // Focus input, type a valid new name, and confirm with Return (`I5.2`).
    driver.click_widget_id("dialog.sheet.rename.input")?;
    driver.type_text("Renamed Sheet")?;
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(driver.state().views.app_modals.shell_action.is_none(), "RenameSheet modal must close on Return");
    assert_eq!(
        driver.state().app.document().data_sheet(&ds_id).ok_or("missing ds-ren after rename")?.title,
        "Renamed Sheet",
        "Return must confirm RenameSheet when draft is valid"
    );
    Ok(())
}

#[test]
fn ui_table_clear_clears_selected_xy_x_and_survival_time_and_guards_generated_x() -> TestRes {
    let mut app = UiApp::new();
    app.execute_command("project.new", json!({ "title": "Clear X and Time Test" })).map_err(|e| e.to_string())?;
    // 1. XY sheet with explicit X values
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "xy-x", "title": "XY Explicit", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("table.setXCells", json!({ "sheet_id": "xy-x", "values": [10.0, 20.0, 30.0] })).map_err(|e| e.to_string())?;

    let xy_id = SheetId::new("xy-x");
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-x" })).map_err(|e| e.to_string())?;
    app.sync_views();
    app.grid.select_x_cell_for_sheet(&xy_id, 1, 0);
    let res = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.clear", &json!({}))?.ok_or("missing clear response")?;
    assert_ne!(res.get("applied"), Some(&json!(false)), "Edit > Clear must clear selected XY X cell");
    let ds_xy = app.document().data_sheet(&xy_id).ok_or("missing xy-x")?;
    assert!(ds_xy.archetype.x_or_time_cell(1, 0).is_some_and(Cell::is_empty), "XY X row 1 must be cleared");
    assert!(
        ds_xy.archetype.x_or_time_cell(0, 0).is_some_and(|c| matches!(c.value, curvebook_doc::CellValue::Number(v) if (v - 10.0).abs() < 1e-9)),
        "other X rows must stay intact"
    );

    // 2. XY sheet with generated X sequence (read-only guard)
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "xy-gen", "title": "XY Generated", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )
    .map_err(|e| e.to_string())?;
    let gen_id = SheetId::new("xy-gen");
    let mut doc = app.document().clone();
    if let Some(ds) = doc.data_sheet_mut(&gen_id)
        && let curvebook_doc::TableArchetype::Xy(xy) = &mut ds.archetype
    {
        xy.x_mode =
            curvebook_doc::XColumnMode::GeneratedSequence { start: 0.0, step: 5.0, progression: curvebook_doc::SequenceProgression::Arithmetic };
    }
    app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-gen" })).map_err(|e| e.to_string())?;
    app.sync_views();
    app.grid.select_x_cell_for_sheet(&gen_id, 1, 0);
    let gen_res = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.clear", &json!({}))?.ok_or("missing gen clear response")?;
    assert_eq!(gen_res.get("applied"), Some(&json!(false)), "generated X column must be read-only for Edit > Clear");

    // 3. Survival sheet with populated Time cell selected
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "surv-t", "title": "Survival", "kind": "survival", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("table.setXCells", json!({ "sheet_id": "surv-t", "values": [1.0, 7.0, 14.0] })).map_err(|e| e.to_string())?;
    let surv_id = SheetId::new("surv-t");
    app.execute_command("sheet.select", json!({ "sheet_id": "surv-t" })).map_err(|e| e.to_string())?;
    app.sync_views();
    app.grid.select_x_cell_for_sheet(&surv_id, 1, 0);
    let surv_res =
        curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.clear", &json!({}))?.ok_or("missing surv clear response")?;
    assert_ne!(surv_res.get("applied"), Some(&json!(false)), "Edit > Clear must clear selected Survival Time cell");
    let ds_surv = app.document().data_sheet(&surv_id).ok_or("missing surv-t")?;
    assert!(ds_surv.archetype.x_or_time_cell(1, 0).is_some_and(Cell::is_empty), "Survival Time row 1 must be cleared");
    assert!(
        ds_surv.archetype.x_or_time_cell(0, 0).is_some_and(|c| matches!(c.value, curvebook_doc::CellValue::Number(v) if (v - 1.0).abs() < 1e-9)),
        "other Time rows must stay intact"
    );
    Ok(())
}

#[test]
fn decimal_format_preserves_automatic_y_and_refreshes_on_target_change() -> TestRes {
    use curvebook_ui_egui::egui_shell::app_modals::{DecimalFormatModalState, ShellActionModal, build_decimal_format_modal};

    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "xy-dec", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }))?;
    exec(&mut app, "table.setDisplayDecimals", json!({ "sheet_id": "xy-dec", "x_column": true, "decimals": 2 }))?;

    // Open Decimal Format targeting Y column (col 0), which is Automatic (`None`), while X is fixed 2.
    let modal = build_decimal_format_modal(app.document(), &SheetId::new("xy-dec"), Some(0)).ok_or("expected DecimalFormat modal")?;
    match modal {
        ShellActionModal::DecimalFormat(DecimalFormatModalState::DataTable { is_xy, selected_target, automatic, target_decimals, .. }) => {
            assert!(is_xy);
            assert_eq!(selected_target, 2, "Y col 0 is target index 2 after All Columns (0) and X Column (1)");
            assert!(automatic, "Automatic Y column must not inherit X column's fixed 2 decimals");
            assert_eq!(target_decimals.get(1).copied().flatten(), Some(2), "X target must retain 2 decimals");
            assert_eq!(target_decimals.get(2).copied().flatten(), None, "Y target must remain Automatic");
        }
        other => return Err(format!("unexpected modal: {other:?}")),
    }

    // Confirming an untouched modal opened via ui.table.decimalFormat.open must keep Y Automatic.
    app.grid.select_single_for_sheet(&SheetId::new("xy-dec"), GridCellCoord::new(0, 0, 0));
    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.decimalFormat.open", &json!({}))?;
    let mut drv = crate::helpers::make_commit_driver(app);
    drv.run_settled();
    drv.click_widget_id("modal.ok")?;
    drv.run_settled();
    let ds = drv.state().app.document().data_sheet(&SheetId::new("xy-dec")).ok_or("missing xy-dec")?;
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return Err(String::from("expected XY table"));
    };
    assert_eq!(xy.x_display_decimals, Some(2), "X column decimals must stay 2");
    assert_eq!(xy.data_sets[0].display_decimals, None, "untouched Y column must remain Automatic");
    Ok(())
}

#[test]
fn insert_rows_modal_ignores_selection_from_another_sheet() -> TestRes {
    use curvebook_ui_egui::egui_shell::app_modals::ShellActionModal;

    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "s-a", "title": "A", "kind": "column", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )?;
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "s-b", "title": "B", "kind": "column", "cols": 1, "rows": 3, "auto_graph": false, "auto_info": false }),
    )?;
    exec(
        &mut app,
        "table.setCells",
        json!({ "sheet_id": "s-b", "edits": [{ "row": 0, "col": 0, "value": 101.0 }, { "row": 1, "col": 0, "value": 202.0 }, { "row": 2, "col": 0, "value": 303.0 }] }),
    )?;

    // Select row 2 on sheet A, then switch to sheet B without selecting any cell on B.
    exec(&mut app, "sheet.select", json!({ "sheet_id": "s-a" }))?;
    app.grid.select_single_for_sheet(&SheetId::new("s-a"), GridCellCoord::new(2, 0, 0));
    exec(&mut app, "sheet.select", json!({ "sheet_id": "s-b" }))?;
    app.sync_views();

    let _ = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.table.insertColumnOrRows.open", &json!({}))?;
    match app.egui_views.app_modals.shell_action.as_ref() {
        Some(ShellActionModal::InsertColumnOrRows { sheet_id, at_row, at_col, insert_rows_at_selection, .. }) => {
            assert_eq!(sheet_id.as_str(), "s-b");
            assert_eq!(*at_row, None, "must not inherit row selection from sheet A");
            assert_eq!(*at_col, None, "must not inherit col selection from sheet A");
            assert!(!*insert_rows_at_selection, "must default to appending rows when target sheet has no selection");
        }
        other => return Err(format!("expected InsertColumnOrRows modal, got {other:?}")),
    }

    // Accepting the default must append a row at the end rather than inserting above row 2.
    let mut drv = crate::helpers::make_commit_driver(app);
    drv.run_settled();
    drv.click_widget_id("modal.ok")?;
    drv.run_settled();
    let ds_b = drv.state().app.document().data_sheet(&SheetId::new("s-b")).ok_or("missing s-b")?;
    assert_eq!(ds_b.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(101.0));
    assert_eq!(ds_b.cell(CellCoord::new(1, 0, 0)).and_then(|c| c.active_number()), Some(202.0));
    assert_eq!(ds_b.cell(CellCoord::new(2, 0, 0)).and_then(|c| c.active_number()), Some(303.0));
    Ok(())
}

#[test]
fn arrange_order_disabled_and_noop_when_data_sheet_active_or_no_layout_selection() -> TestRes {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "d-arr", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
    )?;
    exec(&mut app, "layout.create", json!({ "sheet_id": "lay-arr", "title": "Layout" }))?;
    exec(&mut app, "layout.addPanel", json!({ "sheet_id": "lay-arr", "kind": "text", "markdown": "P1", "bounds_pt": [10.0, 10.0, 80.0, 30.0] }))?;
    exec(&mut app, "layout.addPanel", json!({ "sheet_id": "lay-arr", "kind": "text", "markdown": "P2", "bounds_pt": [20.0, 20.0, 80.0, 30.0] }))?;

    let item_texts = |app: &UiApp| -> Vec<String> {
        app.document()
            .layout_sheet(&SheetId::new("lay-arr"))
            .map(|ls| {
                ls.spec
                    .items
                    .iter()
                    .map(|it| match it {
                        curvebook_doc::LayoutItem::TextCallout { markdown, .. } => markdown.clone(),
                        _ => String::new(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    assert_eq!(item_texts(&app), vec!["P1", "P2"]);

    // 1. Focus data sheet: Arrange -> Bring to Front must be disabled and no-op.
    exec(&mut app, "sheet.select", json!({ "sheet_id": "d-arr" }))?;
    app.sync_views();
    let arrange_sec =
        curvebook_ui_egui::menus::curated_menu_bar(&app).into_iter().find(|s| s.menu_key == "menu.arrange").ok_or("missing menu.arrange")?;
    let btf = arrange_sec.flat_actions().into_iter().find(|i| i.command_id == "ui.layout.bringToFront").ok_or("missing bringToFront")?;
    assert!(!btf.enabled, "Bring to Front must be disabled while data sheet is active");
    let res = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.layout.bringToFront", &json!({}))?.ok_or("missing res")?;
    assert_eq!(res.get("applied"), Some(&json!(false)));
    assert_eq!(item_texts(&app), vec!["P1", "P2"], "hidden layout order must remain unchanged");

    // 2. Focus layout with NO item selected: still disabled and no-op.
    exec(&mut app, "sheet.select", json!({ "sheet_id": "lay-arr" }))?;
    app.sync_views();
    let arrange_sec2 =
        curvebook_ui_egui::menus::curated_menu_bar(&app).into_iter().find(|s| s.menu_key == "menu.arrange").ok_or("missing menu.arrange")?;
    let btf2 = arrange_sec2.flat_actions().into_iter().find(|i| i.command_id == "ui.layout.bringToFront").ok_or("missing bringToFront")?;
    assert!(!btf2.enabled, "Bring to Front must be disabled when no layout item is selected");
    let res2 = curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.layout.bringToFront", &json!({}))?.ok_or("missing res2")?;
    assert_eq!(res2.get("applied"), Some(&json!(false)));
    assert_eq!(item_texts(&app), vec!["P1", "P2"]);

    // 3. Explicit sheet_id + panel_index must still be honored.
    let _ =
        curvebook_ui_egui::control_io::dispatch_ui_command(&mut app, "ui.layout.bringToFront", &json!({ "sheet_id": "lay-arr", "panel_index": 0 }))?;
    assert_eq!(item_texts(&app), vec!["P2", "P1"]);
    Ok(())
}

#[test]
fn modal_visibility_invariant_every_open_modal_renders_via_arbiter() -> TestRes {
    use curvebook_ui_egui::ActiveModalKind;
    use curvebook_ui_egui::egui_shell::app_modals::{WriteConflictKind, WriteConflictPrompt};
    use curvebook_ui_egui::egui_shell::inspect_bridge::{HybridCoexistenceArbiter, HybridModalSurface};

    type ModalCase = (&'static str, ActiveModalKind, fn(&mut UiApp), &'static str);
    let cases: &[ModalCase] = &[
        (
            "write_conflict_external",
            ActiveModalKind::WriteConflict,
            |app| {
                app.egui_views.app_modals.open_write_conflict(WriteConflictPrompt {
                    kind: WriteConflictKind::ExternalModification,
                    path: String::from("/tmp/example.curvebook"),
                    message: String::from("modified externally"),
                });
            },
            "dialog.button.overwrite",
        ),
        (
            "write_conflict_readonly",
            ActiveModalKind::WriteConflict,
            |app| {
                app.egui_views.app_modals.open_write_conflict(WriteConflictPrompt {
                    kind: WriteConflictKind::ReadOnlyTarget,
                    path: String::from("/tmp/readonly.curvebook"),
                    message: String::from("read-only target"),
                });
            },
            "dialog.button.save_as",
        ),
        (
            "unsaved_changes",
            ActiveModalKind::UnsavedChanges,
            |app| {
                app.egui_views.app_modals.unsaved_changes_open = true;
            },
            "dialog.button.cancel",
        ),
        (
            "preferences",
            ActiveModalKind::Preferences,
            |app| {
                app.egui_views.app_modals.preferences_open = true;
            },
            "dialog.preferences",
        ),
        (
            "find_replace",
            ActiveModalKind::FindReplace,
            |app| {
                app.egui_views.app_modals.find_replace_open = true;
            },
            "dialog.find_replace",
        ),
        (
            "about",
            ActiveModalKind::CanvasDialog,
            |app| {
                app.canvas_dialogs.active_dialog = ActiveDialog::About;
            },
            "dialog.about",
        ),
        (
            "command_palette",
            ActiveModalKind::CanvasDialog,
            |app| {
                app.canvas_dialogs.open_command_palette();
            },
            "palette.query",
        ),
    ];

    for &(name, expected_kind, setup, expected_widget_id) in cases {
        let mut app = UiApp::new();
        exec(
            &mut app,
            "sheet.createData",
            json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false, "auto_info": false }),
        )?;
        app.nav.welcome.open = false;
        setup(&mut app);

        assert!(app.has_open_modal(), "{name}: has_open_modal() must be true");
        assert_eq!(app.active_modal_kind(), Some(expected_kind), "{name}: active_modal_kind mismatch");
        let decision = HybridCoexistenceArbiter::evaluate(&app, false);
        assert_ne!(decision.modal_surface, HybridModalSurface::None, "{name}: arbiter must not classify open modal as None");
        assert!(decision.modal_backdrop_active, "{name}: modal backdrop must be active");

        let mut drv = crate::helpers::make_commit_driver(app);
        drv.run_settled();
        assert!(drv.frame_meta().find_by_widget_id(expected_widget_id).is_some(), "{name}: expected rendered modal control `{expected_widget_id}`");
    }
    Ok(())
}

/// Two GUI close/confirm actions landing in one frame (double-click on Cancel, `Escape` plus a click)
/// must not surface the internal "no modal dialog is currently open" conflict as an error toast:
/// the first closes the modal and the second is a silent no-op.
#[test]
fn stale_gui_dialog_actions_after_close_are_silent_noops() -> TestRes {
    let mut app = UiApp::new();
    let doc = app.document().clone();
    app.canvas_dialogs.open_checkpoints(&doc);
    ensure(app.canvas_dialogs.active_dialog == ActiveDialog::Checkpoints, "checkpoints modal should be open")?;

    let mut batch = PendingUiIntents::new();
    batch.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    batch.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    batch.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    let result = batch.commit_all_if_settled(&mut app, false);
    ensure(result.first_error().is_none(), format!("stale dialog actions must not error: {:?}", result.first_error()))?;
    ensure(app.canvas_dialogs.active_dialog == ActiveDialog::None, "first cancel should close the modal")?;
    ensure(app.canvas_dialogs.active_notice().is_none(), "no notice should be raised for stale dialog actions")?;
    Ok(())
}

#[test]
fn apply_pipeline_modal_inspect_a11y_and_gallery_batch() -> TestRes {
    let mut app = UiApp::new();
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "d-donor", "title": "Plate 1 (Donor)", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true }),
    )?;
    for (c, vals) in [[10.0, 12.0, 14.0], [20.0, 22.0, 24.0]].iter().enumerate() {
        for (r, &v) in vals.iter().enumerate() {
            exec(&mut app, "table.setCell", json!({ "sheet_id": "d-donor", "row": r, "col": c, "value": v }))?;
        }
    }
    exec(&mut app, "stats.run", json!({ "sheet_id": "r-donor", "source_sheet_id": "d-donor", "kind": "descriptive_stats" }))?;
    let donor_graph = app.document().graph_sheets[0].id.clone();
    exec(&mut app, "graph.initialize", json!({ "sheet_id": donor_graph.as_str(), "kind": "column" }))?;

    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "d-t1", "title": "Plate 2", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true }),
    )?;
    exec(
        &mut app,
        "sheet.createData",
        json!({ "sheet_id": "d-t2", "title": "Plate 3", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true }),
    )?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "d-t1" }))?;
    app.nav.welcome.open = false;

    // 1. Verify wizard-hat button renders under Analysis header group with accessible label.
    let mut drv = crate::helpers::make_commit_driver(app.clone());
    drv.run_settled();
    let wiz_btn = drv
        .frame_meta()
        .find_by_widget_id("toolbar.apply_pipeline")
        .ok_or("toolbar.apply_pipeline wizard-hat button must render under Analysis header")?;
    ensure(wiz_btn.enabled, "toolbar.apply_pipeline must be enabled when data sheets exist")?;
    ensure(!wiz_btn.label.trim().is_empty(), "toolbar.apply_pipeline must have a non-empty accessible label")?;

    // 2. Open ApplyPipeline modal for batch targets (simulating Gallery multi-select) and inspect UI + a11y.
    let open_resp: serde_json::Value = serde_json::from_str(
        &app.dispatch_control_line(r#"{"id":"o1","method":"ui.applyPipeline.open","params":{"target_sheet_ids":["d-t1","d-t2"]}}"#),
    )
    .map_err(|e| e.to_string())?;
    ensure(open_resp["ok"] == json!(true), format!("ui.applyPipeline.open failed: {open_resp}"))?;
    assert_eq!(app.active_modal_kind(), Some(curvebook_ui_egui::ActiveModalKind::CanvasDialog));

    let inspect_resp: serde_json::Value =
        serde_json::from_str(&app.dispatch_control_line(r#"{"id":"i1","method":"ui.inspect","params":{"width_px":1280,"height_px":760,"dpi":96}}"#))
            .map_err(|e| e.to_string())?;
    ensure(inspect_resp["ok"] == json!(true), format!("ui.inspect failed: {inspect_resp}"))?;
    ensure(
        inspect_resp["result"]["active_dialog"] == json!("apply_pipeline"),
        format!("expected active_dialog=apply_pipeline, got {}", inspect_resp["result"]["active_dialog"]),
    )?;

    let mut modal_drv = crate::helpers::make_commit_driver(app.clone());
    modal_drv.run_settled();
    for wid in [
        "apply_pipeline.donor.0",
        "apply_pipeline.target.select_all",
        "apply_pipeline.target.0",
        "apply_pipeline.target.1",
        "apply_pipeline.prefix",
        "apply_pipeline.apply_analyses",
        "apply_pipeline.apply_graphs",
        "apply_pipeline.apply_layouts",
        "apply_pipeline.replace_uninit",
        "apply_pipeline.reset_axes",
        "modal.ok",
        "modal.cancel",
    ] {
        let entry = modal_drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("ApplyPipeline modal missing expected control `{wid}`"))?;
        ensure(!entry.label.trim().is_empty(), format!("control `{wid}` must have a non-empty accessible label"))?;
        ensure(!entry.ellipsized, format!("control `{wid}` label must not ellipsize"))?;
    }

    // Optional visual-inspection screenshot dump when explicitly requested by env var.
    if let Ok(out_dir) = std::env::var("CURVEBOOK_CAPTURE_APPLY_PIPELINE_DIR") {
        let dir = std::path::PathBuf::from(out_dir);
        let modal_shot: serde_json::Value = serde_json::from_str(
            &app.dispatch_control_line(r#"{"id":"s-modal","method":"ui.screenshot","params":{"width_px":1280,"height_px":760,"dpi":96}}"#),
        )
        .map_err(|e| e.to_string())?;
        if let Some(b64) = modal_shot["result"]["data_base64"].as_str() {
            let bytes = crate::common::decode_base64(b64).map_err(|e| format!("decode modal png: {e}"))?;
            std::fs::write(dir.join("apply_pipeline_modal.png"), bytes).map_err(|e| format!("write modal png: {e}"))?;
        }
        app.canvas_dialogs.active_dialog = ActiveDialog::None;
        let ws_shot: serde_json::Value = serde_json::from_str(
            &app.dispatch_control_line(r#"{"id":"s-ws","method":"ui.screenshot","params":{"width_px":1280,"height_px":760,"dpi":96}}"#),
        )
        .map_err(|e| e.to_string())?;
        if let Some(b64) = ws_shot["result"]["data_base64"].as_str() {
            let bytes = crate::common::decode_base64(b64).map_err(|e| format!("decode ws png: {e}"))?;
            std::fs::write(dir.join("apply_pipeline_toolbar.png"), bytes).map_err(|e| format!("write ws png: {e}"))?;
        }
    }
    Ok(())
}
