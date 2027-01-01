//! Session-isolation, toggle-memory, legacy-analysis no-op, and option-gating guards for
//! Graph, Layout, and App/Workspace dialogs (`pitfalls.md` #36).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, CldOrdering, ColorChannelMapping, CompactLetterDisplaySpec, GraphKind, GraphSheet,
    GraphicalDataObject, LayoutItem, LayoutSheet, LayoutSpec, MultivariateGraphEncoding, MultivariatePlotMode, OneWayAnovaSpec, PairwiseBracketSpec,
    PairwiseComparisonRecord, PairwiseDisplayMode, PartsOfWholeLayout, RectPt, ResultSheet, ResultStatus, SheetId, SizeChannelMapping,
    SurvivalAnalysisSpec, WhiskerMethod,
};
use curvebook_engine::Session;
use curvebook_palette::{ColorRamp, ColormapId, PaletteId, Rgba8};
use curvebook_ui_egui::dialogs_canvas::active_graph_type_option_id;
use curvebook_ui_egui::egui_shell::app_modals::PreferencesCategory;
use curvebook_ui_egui::egui_shell::unit_spinners::ScrubUnitKind;

use crate::prelude::*;

use super::graph_modals::seed_all_table_archetypes_doc;
use super::{check_json_identical, click_modal_action, make_guard_driver, try_click_modal_widget};

fn must_click(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, label: &str) {
    assert!(
        try_click_modal_widget(driver, wid).unwrap_or_else(|e| panic!("{label}: click `{wid}` errored: {e}")),
        "{label}: expected visible enabled modal widget `{wid}`"
    );
}

fn type_invalid_scrub_input(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, label: &str) {
    must_click(driver, wid, label);
    driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
    let _ = driver.type_text("abc");
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    driver.run_settled();
    let err_wid = format!("{wid}.error");
    assert!(
        driver.frame_meta().find_by_widget_id(&err_wid).is_some(),
        "{label}: precondition failed — expected inline error widget `{err_wid}` after typing invalid input"
    );
}

#[test]
fn print_saved_bleed_and_unit_reset_across_cancel_and_reopen() {
    let mut doc = seed_all_table_archetypes_doc();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-print", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    gs.initialized = true;
    doc.add_graph_sheet(gs).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // Open Print -> enable Crop Marks -> set bleed 12 pt -> switch unit to mm -> uncheck Crop Marks -> Cancel.
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.print.open", json!({ "sheet_id": "g-print" })).unwrap();
    driver.run_settled();
    must_click(&mut driver, "print.crop_marks", "Print enable crop marks");
    must_click(&mut driver, "print.bleed_pt", "Print focus bleed");
    driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
    let _ = driver.type_text("12");
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    driver.run_settled();
    assert!((driver.state().app.canvas_dialogs.print.job.bleed_pt - 12.0).abs() < 1e-6, "precondition: bleed_pt should be 12.0");
    must_click(&mut driver, "print.bleed_pt.unit", "Print switch bleed unit pt->mm");
    assert_eq!(driver.state().views.app_modals.print_bleed_spinner.unit, ScrubUnitKind::Millimeters);
    // Uncheck Crop Marks (stashes print_saved_bleed_pt = Some(12.0)) and Cancel.
    must_click(&mut driver, "print.crop_marks", "Print disable crop marks");
    click_modal_action(&mut driver, "modal.cancel", "Print Cancel").unwrap();

    // Reopen Print and re-enable Crop Marks: saved bleed (12 pt) and mm unit must NOT leak from the cancelled session.
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.print.open", json!({ "sheet_id": "g-print" })).unwrap();
    driver.run_settled();
    assert_eq!(driver.state().views.app_modals.print_bleed_spinner.unit, ScrubUnitKind::Points, "Print reopen leaked previous bleed spinner unit");
    must_click(&mut driver, "print.crop_marks", "Print re-enable crop marks");
    assert!(
        driver.state().app.canvas_dialogs.print.job.bleed_pt.abs() < 1e-9,
        "Print reopen leaked print_saved_bleed_pt from previous cancelled session: got {}",
        driver.state().app.canvas_dialogs.print.job.bleed_pt
    );

    // Also test programmatic cancel + zero-idle-frame reopen.
    must_click(&mut driver, "print.bleed_pt", "Print focus bleed #2");
    driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
    let _ = driver.type_text("9");
    driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
    driver.run_settled();
    must_click(&mut driver, "print.bleed_pt.unit", "Print switch bleed unit #2");
    must_click(&mut driver, "print.crop_marks", "Print disable crop marks #2");
    let mut cancel_intents = PendingUiIntents::new();
    cancel_intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    cancel_intents.commit_if_settled(&mut driver.state_mut().app, false).unwrap();
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.print.open", json!({ "sheet_id": "g-print" })).unwrap();
    driver.run_settled();
    assert_eq!(
        driver.state().views.app_modals.print_bleed_spinner.unit,
        ScrubUnitKind::Points,
        "Print zero-idle-frame reopen leaked bleed spinner unit"
    );
    must_click(&mut driver, "print.crop_marks", "Print re-enable crop marks #2");
    assert!(
        driver.state().app.canvas_dialogs.print.job.bleed_pt.abs() < 1e-9,
        "Print zero-idle-frame reopen leaked print_saved_bleed_pt: got {}",
        driver.state().app.canvas_dialogs.print.job.bleed_pt
    );
}

#[test]
fn zero_idle_frame_reopen_clears_scrub_errors_across_app_and_power_modals() {
    let mut doc = seed_all_table_archetypes_doc();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-scrub", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    gs.initialized = true;
    doc.add_graph_sheet(gs).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // 1. PowerAndSampleSize (`power.sidebar.alpha`)
    driver.state_mut().app.canvas_dialogs.open_power_wizard();
    driver.run_settled();
    type_invalid_scrub_input(&mut driver, "power.sidebar.alpha", "PowerAndSampleSize invalid alpha");
    driver.state_mut().app.canvas_dialogs.close_dialog();
    driver.state_mut().app.canvas_dialogs.open_power_wizard();
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("power.sidebar.alpha.error").is_none(),
        "PowerAndSampleSize zero-idle-frame reopen leaked stale scrub error"
    );
    driver.state_mut().app.canvas_dialogs.close_dialog();
    driver.run_settled();

    // 2. Print (`print.scale_percent`)
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.print.open", json!({ "sheet_id": "g-scrub" })).unwrap();
    driver.run_settled();
    type_invalid_scrub_input(&mut driver, "print.scale_percent", "Print invalid scale_percent");
    driver.state_mut().app.canvas_dialogs.close_dialog();
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.print.open", json!({ "sheet_id": "g-scrub" })).unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("print.scale_percent.error").is_none(), "Print zero-idle-frame reopen leaked stale scrub error");
    driver.state_mut().app.canvas_dialogs.close_dialog();
    driver.run_settled();

    // 3. ExportFigure (`export.dpi`)
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.export.figure.open", json!({ "sheet_id": "g-scrub" })).unwrap();
    driver.run_settled();
    type_invalid_scrub_input(&mut driver, "export.dpi", "ExportFigure invalid dpi");
    driver.state_mut().app.canvas_dialogs.close_dialog();
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.export.figure.open", json!({ "sheet_id": "g-scrub" })).unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("export.dpi.error").is_none(), "ExportFigure zero-idle-frame reopen leaked stale scrub error");
    driver.state_mut().app.canvas_dialogs.close_dialog();
    driver.run_settled();

    // 4. Preferences (`prefs.appearance.ui_scale`)
    let sc = driver.state().app.shortcuts.clone();
    driver.state_mut().views.app_modals.open_preferences(&sc, Some(PreferencesCategory::Appearance));
    driver.run_settled();
    type_invalid_scrub_input(&mut driver, "prefs.appearance.ui_scale", "Preferences invalid ui_scale");
    driver.state_mut().views.app_modals.close_all();
    driver.state_mut().views.app_modals.open_preferences(&sc, Some(PreferencesCategory::Appearance));
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("prefs.appearance.ui_scale.error").is_none(),
        "Preferences zero-idle-frame reopen leaked stale scrub error"
    );
}

#[test]
fn import_reshape_programmatic_cancel_and_reopen_resets_drafts() {
    let doc = seed_all_table_archetypes_doc();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    driver.state_mut().app.canvas_dialogs.open_import_reshape();
    driver.run_settled();
    assert!(driver.state().views.import_wizard.reshape_initialized_for_open);

    // Mutate transient reshape drafts mid-session.
    driver.state_mut().views.import_wizard.plate.group_draft = String::from("LeakedGroup");
    driver.state_mut().views.import_wizard.tidy.title_draft = String::from("LeakedTitle");

    // Programmatically cancel via dialog_actions and immediately reopen with ZERO idle frames.
    let mut cancel_intents = PendingUiIntents::new();
    cancel_intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
    cancel_intents.commit_if_settled(&mut driver.state_mut().app, false).unwrap();
    driver.state_mut().app.canvas_dialogs.open_import_reshape();
    driver.run_settled();

    assert_ne!(
        driver.state().views.import_wizard.plate.group_draft,
        "LeakedGroup",
        "ImportReshape programmatic cancel + zero-idle-frame reopen leaked plate.group_draft"
    );
    assert_ne!(
        driver.state().views.import_wizard.tidy.title_draft,
        "LeakedTitle",
        "ImportReshape programmatic cancel + zero-idle-frame reopen leaked tidy.title_draft"
    );
}

#[test]
fn equalize_scaling_percent_stepper_clears_unblurred_invalid_draft_on_reopen() {
    let mut doc = seed_all_table_archetypes_doc();
    let mut g1 = GraphSheet::new_uninitialized_for_data("g-eq-1", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g1.initialized = true;
    let mut g2 = GraphSheet::new_uninitialized_for_data("g-eq-2", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    g2.initialized = true;
    doc.add_graph_sheet(g1).unwrap();
    doc.add_graph_sheet(g2).unwrap();

    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-1"),
        graph_sheet_id: SheetId::new("g-eq-1"),
        bounds_pt: RectPt::new(20.0, 20.0, 220.0, 160.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-2"),
        graph_sheet_id: SheetId::new("g-eq-2"),
        bounds_pt: RectPt::new(260.0, 20.0, 220.0, 160.0),
        scale_percent: 85.0,
        badge_override: None,
    });
    doc.add_layout_sheet(LayoutSheet::new("lay-eq", "Equalize Layout", lspec).unwrap()).unwrap();

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // Open EqualizeScaling, pick Explicit Percent, focus `equalize_scaling.percent` and type "abc"
    // WITHOUT blurring, then programmatically close & reopen with zero idle frames: `push_id`
    // keyed on `(layout_sheet_id, open_session_seq)` must discard the focused DragValue edit buffer.
    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_equalize_scaling(&snap, &SheetId::new("lay-eq")));
    driver.run_settled();
    must_click(&mut driver, "equalize_scaling.mode.explicit", "Equalize explicit mode");
    must_click(&mut driver, "equalize_scaling.percent", "Equalize focus percent");
    driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
    let _ = driver.type_text("abc");
    driver.run_settled();
    assert!(driver.ctx().egui_wants_keyboard_input(), "precondition: DragValue must be actively focused with unblurred edit text");
    // Close & immediately reopen in explicit_percent mode without blurring the DragValue.
    driver.state_mut().app.canvas_dialogs.close_dialog();
    let snap2 = driver.state().app.document().clone();
    let seq_before = driver.state().app.canvas_dialogs.equalize_scaling.open_session_seq;
    assert!(driver.state_mut().app.canvas_dialogs.open_equalize_scaling(&snap2, &SheetId::new("lay-eq")));
    assert_ne!(driver.state().app.canvas_dialogs.equalize_scaling.open_session_seq, seq_before);
    driver.state_mut().app.canvas_dialogs.equalize_scaling.mode = String::from("explicit_percent");
    driver.run_settled();
    assert!(!driver.ctx().egui_wants_keyboard_input(), "EqualizeScaling reopen leaked active focused DragValue edit buffer from prior session");
    assert!(
        (driver.state().app.canvas_dialogs.equalize_scaling.explicit_percent - 100.0).abs() < 1e-6,
        "EqualizeScaling reopen corrupted explicit_percent: {}",
        driver.state().app.canvas_dialogs.equalize_scaling.explicit_percent
    );
}

#[test]
fn bubble_plot_mid_session_toggle_memory_nonsticky_edited_and_oor_radius() {
    let mut doc = seed_all_table_archetypes_doc();
    let mv_ds = doc.data_sheet(&SheetId::new("ds-mv")).unwrap().clone();

    // Graph A: configured MV graph for mid-session toggle-back memory.
    let mut g_cfg = GraphSheet::new_uninitialized_for_data("g-mv-cfg", &mv_ds).unwrap();
    g_cfg.initialized = true;
    g_cfg.spec.kind = GraphKind::MultipleVariables;
    g_cfg.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary {
            gdo: GraphicalDataObject::BoxAndWhisker {
                whiskers: WhiskerMethod::MinToMax,
                fill_color: Rgba8::rgb(80, 140, 200),
                stroke_color: Rgba8::BLACK,
                show_outliers: false,
                show_all_points: true,
            },
            y_error_bars: None,
        },
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(2, ColorRamp::Named { id: ColormapId::Plasma, reversed: false }, None),
        size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 3.5, max_radius_pt: 18.0 },
        label_column: Some(4),
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    doc.add_graph_sheet(g_cfg).unwrap();

    // Graph B: unconfigured MV graph (`multivariate: None`) for non-sticky `edited` check.
    let mut g_none = GraphSheet::new_uninitialized_for_data("g-mv-none", &mv_ds).unwrap();
    g_none.initialized = true;
    g_none.spec.kind = GraphKind::MultipleVariables;
    g_none.spec.multivariate = None;
    doc.add_graph_sheet(g_none).unwrap();

    // Graph C & D: saved out-of-range Constant radii (0.5 pt and 36.0 pt).
    for (gid, radius_pt) in [("g-mv-small-r", 0.5_f64), ("g-mv-large-r", 36.0_f64)] {
        let mut g = GraphSheet::new_uninitialized_for_data(gid, &mv_ds).unwrap();
        g.initialized = true;
        g.spec.kind = GraphKind::MultipleVariables;
        g.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 1,
            y_column: 2,
            color: ColorChannelMapping::Constant(PaletteId::OkabeIto.color_at(0)),
            size: SizeChannelMapping::Constant { radius_pt },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        doc.add_graph_sheet(g).unwrap();
    }

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // Subcase A: Mid-session edit + toggle away & back preserves mid-session edits (not just open-time snapshot).
    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_bubble_plot(&snap, &SheetId::new("g-mv-cfg")));
    driver.run_settled();
    // Advance Continuous color column from 2 -> 3, switch to Uniform, switch back to Continuous: must still be column 3!
    must_click(&mut driver, "bubble.color_col_next", "Bubble advance color col");
    assert!(matches!(driver.state().app.canvas_dialogs.bubble_plot.color_channel, ColorChannelMapping::Continuous { column: 3, .. }));
    must_click(&mut driver, "bubble.color_mode.uniform", "Bubble color -> Uniform");
    must_click(&mut driver, "bubble.color_mode.continuous", "Bubble color -> Continuous");
    assert!(
        matches!(driver.state().app.canvas_dialogs.bubble_plot.color_channel, ColorChannelMapping::Continuous { column: 3, .. }),
        "Bubble mid-session Continuous column edit was lost on Uniform -> Continuous toggle-back: got {:?}",
        driver.state().app.canvas_dialogs.bubble_plot.color_channel
    );
    // Advance Variable size column from 3 -> 4, toggle Variable OFF -> ON: must still be column 4!
    must_click(&mut driver, "bubble.size_col_next", "Bubble advance size col");
    assert!(matches!(driver.state().app.canvas_dialogs.bubble_plot.size_channel, SizeChannelMapping::Variable { column: 4, .. }));
    must_click(&mut driver, "bubble.size_variable", "Bubble size -> Constant");
    must_click(&mut driver, "bubble.size_variable", "Bubble size -> Variable");
    assert!(
        matches!(driver.state().app.canvas_dialogs.bubble_plot.size_channel, SizeChannelMapping::Variable { column: 4, .. }),
        "Bubble mid-session Variable size edit was lost on Constant -> Variable toggle-back: got {:?}",
        driver.state().app.canvas_dialogs.bubble_plot.size_channel
    );
    // Toggle Plot Mode CategoricalSummary -> BubbleScatter -> CategoricalSummary: must keep saved MinToMax BoxAndWhisker!
    must_click(&mut driver, "bubble.plot_mode.bubble_scatter", "Bubble plot mode -> Scatter");
    must_click(&mut driver, "bubble.plot_mode.categorical_summary", "Bubble plot mode -> CatSummary");
    assert!(
        matches!(
            driver.state().app.canvas_dialogs.bubble_plot.plot_mode,
            MultivariatePlotMode::CategoricalSummary { gdo: GraphicalDataObject::BoxAndWhisker { whiskers: WhiskerMethod::MinToMax, .. }, .. }
        ),
        "Bubble CategoricalSummary toggle-back lost whiskers: got {:?}",
        driver.state().app.canvas_dialogs.bubble_plot.plot_mode
    );
    click_modal_action(&mut driver, "modal.cancel", "Bubble Cancel A").unwrap();

    // Subcase B: On `multivariate: None`, toggling show_convex_hulls ON then OFF must leave `multivariate: None` & 0 undo.
    let undo_before = driver.state().app.session().undo_depth();
    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_bubble_plot(&snap, &SheetId::new("g-mv-none")));
    driver.run_settled();
    must_click(&mut driver, "bubble.show_convex_hulls", "Bubble toggle hulls ON");
    must_click(&mut driver, "bubble.show_convex_hulls", "Bubble toggle hulls OFF");
    click_modal_action(&mut driver, "modal.ok", "Bubble revert hulls OK").unwrap();
    assert_eq!(
        driver.state().app.document().graph_sheet(&SheetId::new("g-mv-none")).unwrap().spec.multivariate,
        None,
        "Bubble toggling checkbox ON then OFF on multivariate:None mutated it to Some(..)"
    );
    assert_eq!(driver.state().app.session().undo_depth(), undo_before, "Bubble toggle-and-revert on multivariate:None pushed an undo entry");

    // Subcase C: Saved Constant radii outside 1..=24 (0.5 and 36.0) display truthfully without clamping and stay exact on untouched OK.
    for (gid, expected_r) in [("g-mv-small-r", 0.5_f64), ("g-mv-large-r", 36.0_f64)] {
        let sid = SheetId::new(gid);
        let before = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
        let undo0 = driver.state().app.session().undo_depth();
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_bubble_plot(&snap, &sid));
        driver.run_settled();
        let shown = driver.frame_meta().find_by_widget_id("bubble.size_pt").and_then(|e| e.value.as_ref()).and_then(|v| v["value"].as_f64());
        assert!(
            shown.is_some_and(|v| (v - expected_r).abs() < 1e-6),
            "Bubble `{gid}` clamped displayed constant radius: expected {expected_r}, got {shown:?}"
        );
        click_modal_action(&mut driver, "modal.ok", "Bubble OOR radius untouched OK").unwrap();
        let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
        check_json_identical(gid, &before, &after).unwrap();
        assert_eq!(driver.state().app.session().undo_depth(), undo0, "Bubble `{gid}` untouched OK pushed undo entry");
    }
}

#[test]
fn saved_kaplan_meier_rmst_without_horizon_untouched_ok_succeeds_noop() {
    let mut doc = seed_all_table_archetypes_doc();
    let km = SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: curvebook_doc::MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::default(),
        status_codes: None,
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: true,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    };
    let km_spec = AnalysisSpec::new("res-km-rmst", "ds-surv", AnalysisKind::Survival(km)).unwrap();
    let mut rs = ResultSheet::new(km_spec).unwrap();
    rs.status = ResultStatus::UpToDate;
    doc.add_result_sheet(rs).unwrap();

    let before = serde_json::to_value(&doc.result_sheet(&SheetId::new("res-km-rmst")).unwrap().analysis).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    let undo_before = driver.state().app.session().undo_depth();
    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&snap, &SheetId::new("res-km-rmst")));
    driver.run_settled();
    click_modal_action(&mut driver, "modal.ok", "Saved KM compute_rmst:true without horizon untouched OK").unwrap();

    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.session().undo_depth(), undo_before, "Untouched KM OK pushed an undo entry");
    let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-km-rmst")).unwrap().analysis).unwrap();
    check_json_identical("Saved KM RMST untouched OK", &before, &after).unwrap();
}

#[test]
fn change_graph_type_preserves_parts_stacked_fraction_bar_layout() {
    let mut doc = seed_all_table_archetypes_doc();
    let pow_ds = doc.data_sheet(&SheetId::new("ds-pow")).unwrap().clone();

    // Graph A: initialized StackedFractionBar
    let mut g_init = GraphSheet::new_uninitialized_for_data("g-pow-init", &pow_ds).unwrap();
    g_init.initialized = true;
    g_init.spec.kind = GraphKind::PartsOfWhole;
    g_init.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, show_center_total: false };
    doc.add_graph_sheet(g_init).unwrap();

    // Graph B: uninitialized StackedFractionBar (first-visit confirmation)
    let mut g_uninit = GraphSheet::new_uninitialized_for_data("g-pow-uninit", &pow_ds).unwrap();
    g_uninit.initialized = false;
    g_uninit.spec.kind = GraphKind::PartsOfWhole;
    g_uninit.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, show_center_total: false };
    doc.add_graph_sheet(g_uninit).unwrap();

    // Graph C: Donut -> switch to Stacked Bar via sub-bar button
    let mut g_donut = GraphSheet::new_uninitialized_for_data("g-pow-donut", &pow_ds).unwrap();
    g_donut.initialized = true;
    g_donut.spec.kind = GraphKind::PartsOfWhole;
    g_donut.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true };
    doc.add_graph_sheet(g_donut).unwrap();

    assert_eq!(active_graph_type_option_id(doc.graph_sheet(&SheetId::new("g-pow-init")).unwrap()), "parts.stacked_bar");

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // Case A: Initialized StackedFractionBar untouched OK preserves layout & 0 undo, shows parts.stacked_bar selected.
    let before_a = serde_json::to_value(&driver.state().app.document().graph_sheet(&SheetId::new("g-pow-init")).unwrap().spec).unwrap();
    let undo_a = driver.state().app.session().undo_depth();
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-pow-init" })).unwrap();
    driver.run_settled();
    let btn = driver
        .frame_meta()
        .find_by_widget_id("graph_type.style.parts.stacked_bar")
        .expect("missing `graph_type.style.parts.stacked_bar` button in Parts Style sub-bar");
    assert_eq!(btn.value.as_ref().and_then(|v| v["selected"].as_bool()), Some(true), "Stacked Bar style button must be selected");
    click_modal_action(&mut driver, "modal.ok", "CGT StackedFractionBar init untouched OK").unwrap();
    let after_a = serde_json::to_value(&driver.state().app.document().graph_sheet(&SheetId::new("g-pow-init")).unwrap().spec).unwrap();
    check_json_identical("CGT StackedFractionBar init", &before_a, &after_a).unwrap();
    assert_eq!(driver.state().app.session().undo_depth(), undo_a);

    // Case B: Uninitialized StackedFractionBar first-visit OK must preserve StackedFractionBar (NOT overwrite with Donut!).
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-pow-uninit" })).unwrap();
    driver.run_settled();
    click_modal_action(&mut driver, "modal.ok", "CGT StackedFractionBar uninit OK").unwrap();
    let g_uninit_after = driver.state().app.document().graph_sheet(&SheetId::new("g-pow-uninit")).unwrap();
    assert!(g_uninit_after.initialized);
    assert!(
        matches!(
            g_uninit_after.spec.series.first().map(|s| &s.gdo),
            Some(GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, .. })
        ),
        "CGT uninitialized confirm overwrote StackedFractionBar: got {:?}",
        g_uninit_after.spec.series.first().map(|s| &s.gdo)
    );

    // Case C: Switching Donut -> Stacked Bar commits StackedFractionBar.
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-pow-donut" })).unwrap();
    driver.run_settled();
    must_click(&mut driver, "graph_type.style.parts.stacked_bar", "CGT switch Donut -> Stacked Bar");
    click_modal_action(&mut driver, "modal.ok", "CGT Donut -> Stacked Bar OK").unwrap();
    assert!(matches!(
        driver.state().app.document().graph_sheet(&SheetId::new("g-pow-donut")).unwrap().spec.series.first().map(|s| &s.gdo),
        Some(GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, .. })
    ));
}

#[test]
fn pairwise_brackets_only_cld_gating_and_change_graph_type_option_gating() {
    let mut doc = seed_all_table_archetypes_doc();
    let mut rs_anova = make_result_sheet("res-anova-gate", "ds-col", Some("ANOVA"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    rs_anova.pairwise_comparisons = vec![PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("Control"),
        label_b: String::from("Low"),
        estimate_diff: Some(-4.3),
        raw_p_or_q: 0.011,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    }];
    doc.add_result_sheet(rs_anova).unwrap();

    // Column graph with BracketsOnly display mode AND stored non-default compact_letter_display.
    let col_ds = doc.data_sheet(&SheetId::new("ds-col")).unwrap().clone();
    let mut g_pw = GraphSheet::new_uninitialized_for_data("g-pw-gate", &col_ds).unwrap();
    g_pw.initialized = true;
    g_pw.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsOnly;
    g_pw.spec.comparisons = vec![PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-anova-gate"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::CurlyBrace,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: true,
        stroke_width_pt: 1.25,
        font_size_pt: 9.5,
        bracket_step_pt: None,
        cells: None,
    }];
    g_pw.spec.compact_letter_display = Some(CompactLetterDisplaySpec {
        result_sheet_id: SheetId::new("res-anova-gate"),
        alpha_override: Some(0.01),
        ordering: CldOrdering::AscendingMean,
        uppercase: true,
        font_size_pt: 12.5,
        offset_pt: Some(9.0),
        color: Rgba8::rgb(20, 40, 120),
    });
    doc.add_graph_sheet(g_pw).unwrap();

    // Survival and Grouped graphs for ChangeGraphType gating checks.
    let mut g_surv = GraphSheet::new_uninitialized_for_data("g-surv-gate", doc.data_sheet(&SheetId::new("ds-surv")).unwrap()).unwrap();
    g_surv.initialized = true;
    doc.add_graph_sheet(g_surv).unwrap();

    let mut g_grp = GraphSheet::new_uninitialized_for_data("g-grp-gate", doc.data_sheet(&SheetId::new("ds-grp")).unwrap()).unwrap();
    g_grp.initialized = true;
    doc.add_graph_sheet(g_grp).unwrap();

    let before_pw = serde_json::to_value(&doc.graph_sheet(&SheetId::new("g-pw-gate")).unwrap().spec).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // Subcase A: PairwiseComparisons BracketsOnly + stored CLD -> CLD controls disabled; untouched OK preserves stored CLD & 0 undo.
    let undo_pw = driver.state().app.session().undo_depth();
    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap, &SheetId::new("g-pw-gate")));
    driver.run_settled();
    assert!(
        !driver.state().app.canvas_dialogs.pairwise.cld_enabled,
        "PairwiseComparisons must disable CLD controls when display_mode is BracketsOnly"
    );
    assert_eq!(
        driver.frame_meta().find_by_widget_id("pairwise.cld_font_size").map(|e| e.enabled),
        Some(false),
        "pairwise.cld_font_size must be disabled in BracketsOnly mode"
    );
    click_modal_action(&mut driver, "modal.ok", "Pairwise BracketsOnly untouched OK").unwrap();
    let after_pw = serde_json::to_value(&driver.state().app.document().graph_sheet(&SheetId::new("g-pw-gate")).unwrap().spec).unwrap();
    check_json_identical("Pairwise BracketsOnly with stored CLD", &before_pw, &after_pw).unwrap();
    assert_eq!(driver.state().app.session().undo_depth(), undo_pw, "Pairwise BracketsOnly untouched OK pushed undo entry");

    // Subcase B: PairwiseComparisons CLD-only mode disables bracket controls.
    let snap = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap, &SheetId::new("g-pw-gate")));
    driver.run_settled();
    must_click(&mut driver, "pairwise.mode.CompactLetterDisplayOnly", "Pairwise switch to CLD Only");
    for wid in ["pairwise.auto_add", "pairwise.hide_non_significant", "pairwise.bracket.Square", "pairwise.label.SummaryStars"] {
        assert_eq!(
            driver.frame_meta().find_by_widget_id(wid).map(|e| e.enabled),
            Some(false),
            "Pairwise `{wid}` must be disabled when display_mode == CompactLetterDisplayOnly"
        );
    }
    click_modal_action(&mut driver, "modal.cancel", "Pairwise Cancel").unwrap();

    // Subcase C1: ChangeGraphType on Survival table switching to non-survival preset hides Survival controls.
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-surv-gate" })).unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("graph_type.survival.metric.pct_survival").is_some());
    must_click(&mut driver, "graph_type.show_all", "CGT Survival show all");
    must_click(&mut driver, "graph_type.card.col.box_whisker", "CGT Survival select box_whisker");
    assert!(
        driver.frame_meta().find_by_widget_id("graph_type.survival.metric.pct_survival").is_none(),
        "ChangeGraphType must hide Survival options when a non-survival preset is selected"
    );
    click_modal_action(&mut driver, "modal.cancel", "CGT Survival Cancel").unwrap();

    // Subcase C2: ChangeGraphType hides unsupported Summary / Error Bars controls on Box-Whisker and Stacked Grouped.
    let _ = ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-pw-gate" })).unwrap();
    driver.run_settled();
    must_click(&mut driver, "graph_type.card.col.box_whisker", "CGT Column select box_whisker");
    assert!(driver.frame_meta().find_by_widget_id("graph_type.sum.mean").is_none(), "ChangeGraphType must hide Summary controls on col.box_whisker");
    assert!(driver.frame_meta().find_by_widget_id("graph_type.eb.sd").is_none(), "ChangeGraphType must hide Error Bars controls on col.box_whisker");
    click_modal_action(&mut driver, "modal.cancel", "CGT Column Cancel").unwrap();

    let _ = ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-grp-gate" })).unwrap();
    driver.run_settled();
    must_click(&mut driver, "graph_type.card.grouped.stacked", "CGT Grouped select stacked");
    assert!(
        driver.frame_meta().find_by_widget_id("graph_type.sum.mean").is_some(),
        "ChangeGraphType should still show Summary controls on grouped.stacked"
    );
    assert!(driver.frame_meta().find_by_widget_id("graph_type.eb.sd").is_none(), "ChangeGraphType must hide Error Bars controls on grouped.stacked");
    click_modal_action(&mut driver, "modal.cancel", "CGT Grouped Cancel").unwrap();
}

#[test]
fn export_figure_multi_window_open_does_not_reset_other_window_state() {
    let mut doc = seed_all_table_archetypes_doc();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-exp-mw", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    gs.initialized = true;
    doc.add_graph_sheet(gs).unwrap();

    // Two independent UiApp windows running on the same UI thread.
    let mut app1 = UiApp::from_session(Session::from_document(doc.clone()));
    app1.sync_views();
    let mut driver1 = make_guard_driver(app1);
    driver1.run_settled();

    let mut app2 = UiApp::from_session(Session::from_document(doc));
    app2.sync_views();
    let mut driver2 = make_guard_driver(app2);
    driver2.run_settled();

    // Window 1 opens ExportFigure, expands More options (`export.fmt.emf` visible), and triggers an inline DPI error.
    let _ = ui_cmd(&mut driver1.state_mut().app, "ui.export.figure.open", json!({ "sheet_id": "g-exp-mw" })).unwrap();
    driver1.run_settled();
    must_click(&mut driver1, "export.more_options_toggle", "Window 1 expand More options");
    scroll_modal_until_visible(&mut driver1, "export.fmt.emf");
    assert!(driver1.frame_meta().find_by_widget_id("export.fmt.emf").is_some(), "precondition: More options must be expanded in Window 1");
    type_invalid_scrub_input(&mut driver1, "export.dpi", "Window 1 invalid dpi");

    // Window 2 opens ExportFigure on the same UI thread.
    let _ = ui_cmd(&mut driver2.state_mut().app, "ui.export.figure.open", json!({ "sheet_id": "g-exp-mw" })).unwrap();
    driver2.run_settled();

    // Window 1 settles another frame: neither More options nor its active DPI error/spinner state may be reset!
    driver1.run_settled();
    scroll_modal_until_visible(&mut driver1, "export.fmt.emf");
    assert!(
        driver1.frame_meta().find_by_widget_id("export.fmt.emf").is_some(),
        "Window 2 opening ExportFigure collapsed Window 1's More options disclosure"
    );
    scroll_modal_until_visible(&mut driver1, "export.dpi.error");
    assert!(
        driver1.frame_meta().find_by_widget_id("export.dpi.error").is_some(),
        "Window 2 opening ExportFigure wiped Window 1's active scrub error"
    );
}
