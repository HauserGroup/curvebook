//! Adversarial Step-4 invariance guards:
//! 1. Focus+blur without typing on `>2`-decimal floats (`137.125`, `1.0 / 3.0`, `0.00125`, `9.125`)
//!    across all numeric modals & trailing-studio inspectors in both `en` and `de` locales.
//! 2. Cross-open state leaks: open modal on sheet/target A -> mutate/focus -> Cancel ->
//!    open modal on sheet/target B -> confirm OK untouched -> assert BOTH A and B are identical.
//! 3. Partial-edit non-clobber checks (e.g. toggling `cld_uppercase` keeps `offset_pt: None`;
//!    changing `symbol` in `FormatSelectedPoints` preserves `fill_mode`/`size_pt`/`color`).

use curvebook_doc::{
    AnalysisKind, AxisSegment, BracketLabelMode, BracketStyle, BreakOrnament, CldOrdering, ColorChannelMapping, ColumnDesignHint, ColumnTable,
    CompactLetterDisplaySpec, CropInsetsPt, DataSheet, DescriptiveSpec, DiagnosticPlotKind, EmbeddedTableStyle, EquationDisplayMode, GraphAnnotation,
    GraphAxisScale, GraphKind, GraphSheet, GroupedArrangement, ImageBorderSpec, LayoutItem, LayoutSheet, LayoutSpec, LinearRegressionSpec,
    MultivariateGraphEncoding, MultivariatePlotMode, OneWayAnovaSpec, PageOrientation, PairwiseBracketSpec, PairwiseDisplayMode, PanelBadgeStyle,
    PhysicalUnit, PointStyleOverride, RectPt, SheetId, SizeChannelMapping, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_engine::Session;
use curvebook_palette::{CanvasPreviewFilter, ColorRamp, ColormapId, LineDashStyle, MarkerFillMode, MarkerShape, Rgba8};
use curvebook_pdf::PdfColorSpace;
use curvebook_ui_egui::dialogs_canvas::{ExportFigureFormat, ExportFigureState};
use curvebook_ui_egui::egui_shell::app_modals::PreferencesCategory;
use curvebook_ui_egui::theme::UiThemeMode;
use curvebook_ui_egui::workspace_nav::NavigatorNestingMode;

use crate::prelude::*;

use super::graph_modals::seed_all_table_archetypes_doc;
use super::{
    NUMERIC_TEST_LOCALES, assert_zero_failures, check_json_identical, check_no_intent_error, click_modal_action, make_guard_driver,
    seed_test_image_asset, set_app_locale, try_click_modal_widget,
};

fn collect_err(failures: &mut Vec<String>, res: Result<(), String>) {
    if let Err(e) = res {
        failures.push(e);
    }
}

fn check_hp_graph_modal_focus_blur(
    doc: &curvebook_doc::ProjectDocument,
    sid_str: &str,
    locale: &str,
    lbl_prefix: &str,
    widget_ids: &[&str],
    open_fn: impl FnOnce(&mut UiApp, &SheetId),
    failures: &mut Vec<String>,
) {
    let sid = SheetId::new(sid_str);
    let before = serde_json::to_value(&doc.graph_sheet(&sid).unwrap().spec).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc.clone()));
    set_app_locale(&mut app, locale);
    open_fn(&mut app, &sid);
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();
    let lbl = format!("HP {lbl_prefix} focus+blur OK [{locale}]");
    let res =
        focus_and_blur_modal_widgets(&mut driver, widget_ids, &lbl).and_then(|()| click_modal_action(&mut driver, "modal.ok", &lbl)).and_then(|()| {
            let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
            check_json_identical(&lbl, &before, &after)
        });
    collect_err(failures, res);
}

/// Click a modal widget, returning an explicit error if the widget is missing or disabled.
fn must_click_modal_widget(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str, label: &str) -> Result<(), String> {
    if try_click_modal_widget(driver, wid)? { Ok(()) } else { Err(format!("{label}: expected clickable modal widget `{wid}` (missing or disabled)")) }
}

/// Click each listed modal widget to focus it, asserting every widget exists & is enabled,
/// then blur cleanly via Tab without typing.
fn focus_and_blur_modal_widgets(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, widget_ids: &[&str], label: &str) -> Result<(), String> {
    for &wid in widget_ids {
        must_click_modal_widget(driver, wid, label)?;
    }
    // Press Tab once to guarantee the last focused numeric input loses focus cleanly before OK/Apply.
    driver.press_egui_key(egui::Key::Tab, egui::Modifiers::NONE);
    driver.run_settled();
    Ok(())
}

/// Click each listed inspector widget to focus it, asserting every widget exists & is enabled,
/// then blur cleanly via Tab without typing.
fn focus_and_blur_inspector_widgets(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, widget_ids: &[&str], label: &str) -> Result<(), String> {
    for &wid in widget_ids {
        scroll_inspector_to(driver, wid).map_err(|e| format!("{label}: scroll to inspector widget `{wid}` failed: {e}"))?;
        driver.click_widget_id(wid).map_err(|e| format!("{label}: click inspector widget `{wid}` failed: {e}"))?;
        driver.run_settled();
    }
    driver.press_egui_key(egui::Key::Tab, egui::Modifiers::NONE);
    driver.run_settled();
    Ok(())
}

#[test]
fn focus_blur_high_precision_floats_across_modals_and_inspectors() {
    let mut doc = seed_all_table_archetypes_doc();
    let asset_id = seed_test_image_asset(&mut doc);

    // Seed an ANOVA result with pairwise comparisons for PairwiseComparisons tests.
    let rs_anova = make_result_sheet("res-anova", "ds-col", Some("ANOVA"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    doc.add_result_sheet(rs_anova).unwrap();
    let rs_lin = make_result_sheet("res-lin", "ds-xy", Some("LinFit"), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    doc.add_result_sheet(rs_lin).unwrap();
    let rs_desc = make_result_sheet("res-desc", "ds-col", Some("Desc"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    doc.add_result_sheet(rs_desc).unwrap();
    let mut seeded = Session::from_document(doc);
    let _ = seeded.execute("project.recalculate", json!({})).expect("recalculate");
    let mut doc = seeded.document().clone();

    let one_third = 1.0_f64 / 3.0_f64;

    // 1. FormatImage with >2-decimal floats (137.125, 1/3, 0.00125)
    let mut g_img = GraphSheet::new_uninitialized_for_data("g-hp-img", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g_img.initialized = true;
    g_img.spec.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id: asset_id.clone(),
        bounds_pt: RectPt::new(12.0 + one_third, 24.00125, 137.125, 91.0 + one_third),
        rotation_deg: 17.0 + one_third,
        lock_aspect_ratio: false,
        crop: CropInsetsPt { left_pt: 0.00125, right_pt: 2.0 + one_third, top_pt: 1.125, bottom_pt: 3.00125 },
        border: Some(ImageBorderSpec { width_pt: 1.125, color: Rgba8::rgb(12, 34, 56), dash: LineDashStyle::Dashed }),
    });
    doc.add_graph_sheet(g_img).unwrap();

    // 2. FormatEmbeddedTable with 1/3 font size
    let mut g_etbl = GraphSheet::new_uninitialized_for_data("g-hp-etbl", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    g_etbl.initialized = true;
    g_etbl.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-desc"),
        tab_id: None,
        bounds_pt: RectPt::new(25.125, 30.0 + one_third, 180.0, 90.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle { font_size_pt: 8.0 + one_third, ..EmbeddedTableStyle::default() },
    });
    doc.add_graph_sheet(g_etbl).unwrap();

    // 3. PairwiseComparisons with >2-decimal CLD font_size_pt & offset_pt
    let mut g_pw = GraphSheet::new_uninitialized_for_data("g-hp-pw", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    g_pw.initialized = true;
    g_pw.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsAndCompactLetterDisplay;
    g_pw.spec.compact_letter_display = Some(CompactLetterDisplaySpec {
        result_sheet_id: SheetId::new("res-anova"),
        alpha_override: Some(0.0125),
        ordering: CldOrdering::AscendingMean,
        uppercase: false,
        font_size_pt: 9.0 + one_third,
        offset_pt: Some(6.125),
        color: Rgba8::rgb(30, 60, 90),
    });
    g_pw.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-anova"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::CurlyBrace,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: true,
        stroke_width_pt: 1.125,
        font_size_pt: 9.125,
        bracket_step_pt: Some(11.125),
        cells: None,
    });
    doc.add_graph_sheet(g_pw).unwrap();

    // 4. BubblePlotInspector with >2-decimal min/max radii
    let mut g_mv = GraphSheet::new_uninitialized_for_data("g-hp-mv", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
    g_mv.initialized = true;
    g_mv.spec.kind = GraphKind::MultipleVariables;
    g_mv.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 1,
        y_column: 2,
        color: ColorChannelMapping::continuous(3, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, Some((0.00125, 137.125))),
        size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 2.125, max_radius_pt: 13.0 + one_third },
        label_column: Some(4),
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: true,
    });
    doc.add_graph_sheet(g_mv).unwrap();

    // 5. InsertModelEquation with >2-decimal font_size_pt
    let mut g_eq = GraphSheet::new_uninitialized_for_data("g-hp-eq", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g_eq.initialized = true;
    g_eq.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: RectPt::new(20.125, 30.125, 210.0, 42.0),
        font_size_pt: 11.0 + one_third,
        bordered: true,
    });
    doc.add_graph_sheet(g_eq).unwrap();

    // 6. FormatSelectedPoints with >2-decimal size_pt and border_width_pt
    let mut g_pts = GraphSheet::new_uninitialized_for_data("g-hp-pts", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g_pts.initialized = true;
    g_pts.spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 0,
        subcol: Some(0),
        color: Some(Rgba8::rgb(22, 163, 74)),
        symbol: Some(MarkerShape::Diamond),
        size_pt: Some(9.125),
        border_width_pt: Some(2.0 + one_third),
        fill_color: Some(Rgba8::rgb(22, 163, 74)),
        fill_mode: Some(MarkerFillMode::Filled),
        hidden: false,
    });
    doc.add_graph_sheet(g_pts).unwrap();

    // 7. GraphInspector broken axis with >2-decimal min/max/interval/length_share
    let mut g_ax = GraphSheet::new_uninitialized_for_data("g-hp-ax", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g_ax.initialized = true;
    g_ax.spec.x_axis.segments = vec![
        AxisSegment {
            scale: GraphAxisScale::Linear,
            min: Some(0.00125),
            max: Some(137.125),
            length_share: one_third,
            major_tick_interval: Some(10.0 + one_third),
            minor_ticks_per_interval: 2,
            ..AxisSegment::default()
        },
        AxisSegment {
            scale: GraphAxisScale::Linear,
            min: Some(200.125),
            max: Some(400.0 + one_third),
            length_share: 1.0 - one_third,
            major_tick_interval: Some(50.125),
            minor_ticks_per_interval: 1,
            ..AxisSegment::default()
        },
    ];
    g_ax.spec.x_axis.break_ornament = BreakOrnament::Zigzag;
    doc.add_graph_sheet(g_ax).unwrap();

    // 8. PageLayout Trailing Studio inspector with >2-decimal panel bounds & gutters
    let mut lspec = LayoutSpec { row_gutter_pt: 9.125, col_gutter_pt: 12.0 + one_third, ..LayoutSpec::default() };
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-hp-1"),
        graph_sheet_id: SheetId::new("g-hp-ax"),
        bounds_pt: RectPt::new(14.125, 18.0 + one_third, 137.125, 91.0 + one_third),
        scale_percent: 100.0,
        badge_override: Some(String::from("A")),
    });
    doc.add_layout_sheet(LayoutSheet::new("l-hp", "HP Layout", lspec).unwrap()).unwrap();

    let mut failures = Vec::new();

    for &locale in &NUMERIC_TEST_LOCALES {
        // A–F. Graph modals: focus+blur EVERY numeric field without typing, then OK.
        check_hp_graph_modal_focus_blur(
            &doc,
            "g-hp-img",
            locale,
            "FormatImage",
            &[
                "format_image.x_pt",
                "format_image.y_pt",
                "format_image.width_pt",
                "format_image.height_pt",
                "format_image.rotation_deg",
                "format_image.crop.left",
                "format_image.crop.right",
                "format_image.crop.top",
                "format_image.crop.bottom",
                "format_image.unit.mm",
                "format_image.width_pt",
                "format_image.height_pt",
                "format_image.unit.in",
                "format_image.width_pt",
                "format_image.unit.pt",
            ],
            |app, sid| {
                let snap = app.document().clone();
                assert!(app.canvas_dialogs.open_format_image(&snap, sid, 0));
            },
            &mut failures,
        );
        check_hp_graph_modal_focus_blur(
            &doc,
            "g-hp-etbl",
            locale,
            "FormatEmbeddedTable",
            &["embedded_table.font_size"],
            |app, sid| {
                let snap = app.document().clone();
                assert!(app.canvas_dialogs.open_format_embedded_table(&snap, sid, 0));
            },
            &mut failures,
        );
        check_hp_graph_modal_focus_blur(
            &doc,
            "g-hp-pw",
            locale,
            "PairwiseComparisons",
            &["pairwise.cld_font_size", "pairwise.cld_offset"],
            |app, sid| {
                let snap = app.document().clone();
                assert!(app.canvas_dialogs.open_pairwise_comparisons(&snap, sid));
            },
            &mut failures,
        );
        check_hp_graph_modal_focus_blur(
            &doc,
            "g-hp-mv",
            locale,
            "BubblePlotInspector",
            &["bubble.min_radius", "bubble.max_radius"],
            |app, sid| {
                let snap = app.document().clone();
                assert!(app.canvas_dialogs.open_bubble_plot(&snap, sid));
            },
            &mut failures,
        );
        check_hp_graph_modal_focus_blur(
            &doc,
            "g-hp-eq",
            locale,
            "InsertModelEquation",
            &["eq.font_size"],
            |app, _| {
                let _ = ui_cmd(app, "ui.graph.insertModelEquation", json!({ "sheet_id": "g-hp-eq" }));
            },
            &mut failures,
        );
        check_hp_graph_modal_focus_blur(
            &doc,
            "g-hp-pts",
            locale,
            "FormatSelectedPoints",
            &["fmt_pts.size", "fmt_pts.border"],
            |app, sid| {
                let snap = app.document().clone();
                assert!(app.canvas_dialogs.open_format_selected_points_with_subcols(&snap, sid, vec![(0, 0, Some(0))]));
            },
            &mut failures,
        );

        // G. ExportFigure (mm repeating decimal): focus+blur dpi, width, height
        {
            let mut ef = ExportFigureState {
                format: ExportFigureFormat::Png,
                width_px: 2008,
                height_px: 1339,
                dpi: 600,
                transparent_bg: false,
                color_space: String::from("sRGB"),
                unit: String::from("mm"),
                lock_aspect_ratio: true,
                open_folder_after_export: false,
                dimension_clamp_note: None,
                size_chosen: true,
                requested_size_uin: None,
                ..ExportFigureState::default()
            };
            ef.seed_from_sheet(&doc, &SheetId::new("g-hp-ax"));
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            app.canvas_dialogs.export_figure = ef.clone();
            app.set_saved_export_figure_default(Some(ef));
            let saved_before = serde_json::to_value(app.saved_export_figure_default().unwrap()).unwrap();
            let _ = ui_cmd(&mut app, "ui.export.figure.open", json!({ "sheet_id": "g-hp-ax" }));
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            let lbl = format!("HP ExportFigure focus+blur OK [{locale}]");
            if let Err(e) = focus_and_blur_modal_widgets(&mut driver, &["export.dpi", "export.width", "export.height"], &lbl) {
                failures.push(e);
            } else if let Err(e) = click_modal_action(&mut driver, "modal.ok", &lbl) {
                failures.push(e);
            } else if let Some(after_ef) = driver.state().app.saved_export_figure_default() {
                let saved_after = serde_json::to_value(after_ef).unwrap();
                if let Err(e) = check_json_identical(&lbl, &saved_before, &saved_after) {
                    failures.push(e);
                }
            } else {
                failures.push(format!("{lbl}: saved_export_figure_default cleared"));
            }
        }

        // H. Print: >2-decimal bleed_pt & scale_percent, focus+blur + bleed unit toggle + Cancel
        {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            let _ = ui_cmd(&mut app, "ui.print.open", json!({ "sheet_id": "g-hp-ax" }));
            app.canvas_dialogs.print.job.crop_marks = true;
            app.canvas_dialogs.print.job.bleed_pt = 3.125;
            app.canvas_dialogs.print.job.scale_percent = 95.125;
            app.canvas_dialogs.print.job.color_space = PdfColorSpace::Cmyk;
            app.sync_views();
            let print_before = serde_json::to_value(&app.canvas_dialogs.print.job).unwrap();
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            let lbl = format!("HP Print focus+blur [{locale}]");
            if let Err(e) = focus_and_blur_modal_widgets(
                &mut driver,
                &["print.copies", "print.scale_percent", "print.bleed_pt", "print.bleed_pt.unit", "print.bleed_pt"],
                &lbl,
            ) {
                failures.push(e);
            } else {
                let print_after = serde_json::to_value(&driver.state().app.canvas_dialogs.print.job).unwrap();
                if let Err(e) = check_json_identical(&lbl, &print_before, &print_after) {
                    failures.push(e);
                }
            }
        }

        // I. Preferences: ui_scale = 1.125, focus+blur prefs.ui_scale, OK
        {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            app.theme.mode = UiThemeMode::Dark;
            app.theme.ui_scale = 1.125;
            app.nav.nesting_mode = NavigatorNestingMode::NestedResultsUnderData;
            app.preview_filter = CanvasPreviewFilter::GrayscalePrint;
            app.sync_views();
            let before = json!({
                "locale": app.locale,
                "mode": format!("{:?}", app.theme.mode),
                "ui_scale": app.theme.ui_scale,
            });
            let sc = app.shortcuts.clone();
            let mut driver = make_guard_driver(app);
            driver.state_mut().views.app_modals.open_preferences(&sc, Some(PreferencesCategory::Appearance));
            driver.run_settled();
            let lbl = format!("HP Preferences focus+blur OK [{locale}]");
            if let Err(e) = focus_and_blur_modal_widgets(&mut driver, &["prefs.appearance.ui_scale"], &lbl) {
                failures.push(e);
            } else if let Err(e) = click_modal_action(&mut driver, "modal.ok", &lbl) {
                failures.push(e);
            } else {
                let after = json!({
                    "locale": driver.state().app.locale,
                    "mode": format!("{:?}", driver.state().app.theme.mode),
                    "ui_scale": driver.state().app.theme.ui_scale,
                });
                if let Err(e) = check_json_identical(&lbl, &before, &after) {
                    failures.push(e);
                }
            }
        }

        // J. GraphInspector Axes tab: focus+blur min, max, major_tick_interval, length_share
        {
            let sid = SheetId::new("g-hp-ax");
            let before = serde_json::to_value(&doc.graph_sheet(&sid).unwrap().spec).unwrap();
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            let _ = select_sheet_app_synced(&mut app, sid.as_str());
            app.nav.inspector_open = true;
            app.egui_views.trailing_collapsed_rail = false;
            app.egui_views.trailing_studio.graph_axis_target = 0;
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            let lbl = format!("HP GraphInspector Axes focus+blur [{locale}]");
            if let Err(e) = driver.click_widget_id("inspector.graph.tab.axes") {
                failures.push(format!("{lbl}: click axes tab failed: {e}"));
                continue;
            }
            driver.run_settled();
            if let Err(e) = scroll_inspector_to(&mut driver, "inspector.graph.axes.advanced_toggle")
                .and_then(|()| driver.click_widget_id("inspector.graph.axes.advanced_toggle"))
            {
                failures.push(format!("{lbl}: open advanced section failed: {e}"));
                continue;
            }
            driver.run_settled();
            if let Err(e) = focus_and_blur_inspector_widgets(
                &mut driver,
                &[
                    "inspector.graph.axes.min",
                    "inspector.graph.axes.max",
                    "inspector.graph.axes.major_tick_interval",
                    "inspector.graph.axes.length_share",
                ],
                &lbl,
            ) {
                failures.push(e);
            }
            if let Err(e) = check_no_intent_error(&driver, &lbl) {
                failures.push(e);
            }
            let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
            if let Err(e) = check_json_identical(&lbl, &before, &after) {
                failures.push(e);
            }
        }

        // K. PageLayout Trailing Studio inspector: focus+blur free-placed panel dims & gutter spinners
        {
            let lid = SheetId::new("l-hp");
            let before = serde_json::to_value(&doc.layout_sheet(&lid).unwrap().spec).unwrap();
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            let _ = select_sheet_app_synced(&mut app, lid.as_str());
            app.nav.inspector_open = true;
            app.egui_views.trailing_collapsed_rail = false;
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.state_mut().views.canvas_view.selected_panel_index = Some(0);
            driver.run_settled();
            let lbl = format!("HP PageLayout Inspector focus+blur [{locale}]");
            if let Err(e) = focus_and_blur_inspector_widgets(
                &mut driver,
                &[
                    "inspector.layout.panel.width_pt",
                    "inspector.layout.panel.height_pt",
                    "inspector.layout.col_gutter",
                    "inspector.layout.row_gutter",
                ],
                &lbl,
            ) {
                failures.push(e);
            }
            if let Err(e) = check_no_intent_error(&driver, &lbl) {
                failures.push(e);
            }
            let after = serde_json::to_value(&driver.state().app.document().layout_sheet(&lid).unwrap().spec).unwrap();
            if let Err(e) = check_json_identical(&lbl, &before, &after) {
                failures.push(e);
            }
        }
    }

    assert_zero_failures("focus_blur_high_precision_floats", &failures);
}

#[test]
fn cross_open_state_leak_sheet_a_cancel_then_sheet_b_untouched_ok() {
    let mut doc = seed_all_table_archetypes_doc();
    let asset_id = seed_test_image_asset(&mut doc);

    // Seed results
    doc.add_result_sheet(make_result_sheet("res-anova", "ds-col", Some("ANOVA"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap())
        .unwrap();
    doc.add_result_sheet(
        make_result_sheet("res-lin", "ds-xy", Some("Lin"), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(make_result_sheet("res-desc", "ds-col", Some("Desc"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap())
        .unwrap();
    let mut seeded = Session::from_document(doc);
    let _ = seeded.execute("project.recalculate", json!({})).expect("recalculate");
    let mut doc = seeded.document().clone();

    // Two distinct layouts
    let la = LayoutSpec {
        width: 85.0,
        height: 110.0,
        unit: PhysicalUnit::Millimeters,
        orientation: PageOrientation::Landscape,
        panel_badges: PanelBadgeStyle::LowerCaseLetters,
        ..LayoutSpec::default()
    };
    doc.add_layout_sheet(LayoutSheet::new("l-a", "Layout A", la).unwrap()).unwrap();

    let mut lb = LayoutSpec {
        width: 174.0,
        height: 220.0,
        unit: PhysicalUnit::Millimeters,
        orientation: PageOrientation::Portrait,
        panel_badges: PanelBadgeStyle::UpperCaseLetters,
        ..LayoutSpec::default()
    };
    lb.protrusion_grid.enabled = true;
    lb.shared_legend.enabled = true;
    lb.items.push(LayoutItem::LiveTable {
        id: String::from("ltbl-b"),
        source_sheet_id: SheetId::new("res-desc"),
        tab_id: None,
        bounds_pt: RectPt::new(20.0, 20.0, 160.0, 75.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle { font_size_pt: 8.333, transpose: true, ..EmbeddedTableStyle::default() },
    });
    lb.items.push(LayoutItem::EmbeddedImage {
        id: String::from("limg-b"),
        asset_id: asset_id.clone(),
        bounds_pt: RectPt::new(20.0, 110.0, 137.125, 91.375),
        rotation_deg: -15.25,
        lock_aspect_ratio: false,
        crop: CropInsetsPt { left_pt: 1.5, right_pt: 2.5, top_pt: 0.5, bottom_pt: 1.0 },
        border: None,
        badge_override: Some(String::from("B")),
    });
    doc.add_layout_sheet(LayoutSheet::new("l-b", "Layout B", lb).unwrap()).unwrap();

    // Two distinct graphs for ChangeGraphType, Pairwise, BubblePlot, FormatPoints, InsertEquation, EmbeddedTable, FormatImage
    let mut g_a = GraphSheet::new_uninitialized_for_data("g-a", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    g_a.initialized = true;
    g_a.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsOnly;
    g_a.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-desc"),
        tab_id: None,
        bounds_pt: RectPt::new(10.0, 10.0, 140.0, 60.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    g_a.spec.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id: asset_id.clone(),
        bounds_pt: RectPt::new(15.0, 80.0, 100.0, 80.0),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        crop: CropInsetsPt::default(),
        border: None,
    });
    g_a.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: RectPt::new(10.0, 10.0, 180.0, 36.0),
        font_size_pt: 10.0,
        bordered: false,
    });
    g_a.spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 0,
        subcol: Some(0),
        color: Some(Rgba8::rgb(17, 24, 39)),
        symbol: Some(MarkerShape::Circle),
        size_pt: Some(6.0),
        border_width_pt: Some(1.0),
        fill_color: Some(Rgba8::rgb(17, 24, 39)),
        fill_mode: Some(MarkerFillMode::Filled),
        hidden: false,
    });
    doc.add_graph_sheet(g_a).unwrap();

    let mut g_b = GraphSheet::new_uninitialized_for_data("g-b", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    g_b.initialized = true;
    g_b.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    g_b.spec.compact_letter_display = Some(CompactLetterDisplaySpec {
        result_sheet_id: SheetId::new("res-anova"),
        alpha_override: Some(0.01),
        ordering: CldOrdering::AscendingMean,
        uppercase: true,
        font_size_pt: 11.25,
        offset_pt: None,
        color: Rgba8::rgb(20, 90, 140),
    });
    g_b.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: RectPt::new(40.0, 50.0, 220.0, 44.0),
        font_size_pt: 13.25,
        bordered: true,
    });
    g_b.spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 1,
        subcol: Some(0),
        color: Some(Rgba8::rgb(220, 38, 38)),
        symbol: Some(MarkerShape::Diamond),
        size_pt: Some(9.125),
        border_width_pt: Some(2.25),
        fill_color: Some(Rgba8::rgb(254, 202, 202)),
        fill_mode: Some(MarkerFillMode::SemiFilledTop),
        hidden: false,
    });
    doc.add_graph_sheet(g_b).unwrap();

    let mut g_diag = GraphSheet::new_uninitialized_for_data("g-diag", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    g_diag.initialized = true;
    g_diag.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::HomoscedasticityPlot);
    doc.add_graph_sheet(g_diag).unwrap();

    let mut g_cont = GraphSheet::new_uninitialized_for_data("g-cont", doc.data_sheet(&SheetId::new("ds-cont")).unwrap()).unwrap();
    g_cont.initialized = true;
    g_cont.spec.kind = GraphKind::Contingency;
    g_cont.spec.grouped_arrangement = GroupedArrangement::Interleaved;
    doc.add_graph_sheet(g_cont).unwrap();

    let mut g_mv_a = GraphSheet::new_uninitialized_for_data("g-mv-a", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
    g_mv_a.initialized = true;
    g_mv_a.spec.kind = GraphKind::MultipleVariables;
    g_mv_a.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 1,
        y_column: 2,
        color: ColorChannelMapping::Constant(Rgba8::rgb(10, 20, 30)),
        size: SizeChannelMapping::Constant { radius_pt: 6.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    doc.add_graph_sheet(g_mv_a).unwrap();

    let mut g_mv_b = GraphSheet::new_uninitialized_for_data("g-mv-b", doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
    g_mv_b.initialized = true;
    g_mv_b.spec.kind = GraphKind::MultipleVariables;
    g_mv_b.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 2,
        y_column: 3,
        color: ColorChannelMapping::continuous(1, ColorRamp::Named { id: ColormapId::Plasma, reversed: true }, Some((1.25, 9.75))),
        size: SizeChannelMapping::Variable { column: 1, min_radius_pt: 2.25, max_radius_pt: 15.75 },
        label_column: Some(4),
        x_level_order_override: None,
        show_convex_hulls: true,
        show_confidence_ellipses: false,
    });
    doc.add_graph_sheet(g_mv_b).unwrap();

    // Two distinct tables for DecimalFormat (A uniform, B mixed)
    let mut xy_a = XyTable::new(SubcolumnMode::Single, 2, 2).unwrap();
    xy_a.x_display_decimals = Some(2);
    xy_a.data_sets[0].display_decimals = Some(2);
    xy_a.data_sets[1].display_decimals = Some(2);
    doc.add_data_sheet(DataSheet::new("ds-dec-a", "Dec A", TableArchetype::Xy(xy_a)).unwrap()).unwrap();

    let mut col_b = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap();
    col_b.data_sets[0].display_decimals = Some(1);
    col_b.data_sets[1].display_decimals = Some(5);
    doc.add_data_sheet(DataSheet::new("ds-dec-b", "Dec B", TableArchetype::Column(col_b)).unwrap()).unwrap();

    let mut failures = Vec::new();
    let app = UiApp::from_session(Session::from_document(doc.clone()));
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    run_cross_open_graph_layout_checks(&doc, &mut driver, &mut failures);
    run_cross_open_workspace_and_partial_checks(&doc, &mut driver, &mut failures);

    assert_zero_failures("cross_open_state_leak", &failures);
}

fn check_graph_unchanged(
    doc: &curvebook_doc::ProjectDocument,
    driver: &EguiHumanPathDriver<'_, ShellTestState>,
    id: &str,
    lbl: &str,
    failures: &mut Vec<String>,
) {
    let sid = SheetId::new(id);
    let before = serde_json::to_value(&doc.graph_sheet(&sid).unwrap().spec).unwrap();
    let after = serde_json::to_value(&driver.state().app.document().graph_sheet(&sid).unwrap().spec).unwrap();
    if let Err(e) = check_json_identical(lbl, &before, &after) {
        failures.push(e);
    }
}

fn check_layout_unchanged(
    doc: &curvebook_doc::ProjectDocument,
    driver: &EguiHumanPathDriver<'_, ShellTestState>,
    id: &str,
    lbl: &str,
    failures: &mut Vec<String>,
) {
    let sid = SheetId::new(id);
    let before = serde_json::to_value(&doc.layout_sheet(&sid).unwrap().spec).unwrap();
    let after = serde_json::to_value(&driver.state().app.document().layout_sheet(&sid).unwrap().spec).unwrap();
    if let Err(e) = check_json_identical(lbl, &before, &after) {
        failures.push(e);
    }
}

fn run_cross_open_graph_layout_checks(
    doc: &curvebook_doc::ProjectDocument,
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    failures: &mut Vec<String>,
) {
    // 1. PageLayoutComposer: A (toggle orientation + type callout) -> Cancel -> B -> OK untouched
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_page_layout_composer(&snap, &SheetId::new("l-a")));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "layout.orientation", "CrossOpen PageLayout A"));
        collect_err(failures, must_click_modal_widget(driver, "layout.callout_input", "CrossOpen PageLayout A"));
        let _ = driver.type_text("DraftLeak");
        driver.run_settled();
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen PageLayout A Cancel"));
        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_page_layout_composer(&snap2, &SheetId::new("l-b")));
        driver.run_settled();
        collect_err(failures, click_modal_action(driver, "modal.ok", "CrossOpen PageLayout B OK"));
        check_layout_unchanged(doc, driver, "l-a", "CrossOpen PageLayout l-a", failures);
        check_layout_unchanged(doc, driver, "l-b", "CrossOpen PageLayout l-b", failures);
    }

    // 2. ChangeGraphType: g-a (pick violin) -> Cancel -> g-diag (HomoscedasticityPlot) -> OK -> g-cont (Contingency Interleaved) -> OK
    {
        ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-a" })).unwrap();
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "graph_type.card.col.violin", "CrossOpen ChangeGraphType A"));
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen ChangeGraphType A Cancel"));

        for target in ["g-diag", "g-cont"] {
            ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": target })).unwrap();
            driver.run_settled();
            collect_err(failures, click_modal_action(driver, "modal.ok", &format!("CrossOpen ChangeGraphType {target} OK")));
            check_graph_unchanged(doc, driver, target, &format!("CrossOpen ChangeGraphType {target}"), failures);
        }
        check_graph_unchanged(doc, driver, "g-a", "CrossOpen ChangeGraphType g-a", failures);
    }

    // 3. PairwiseComparisons: g-a (click CLD Only) -> Cancel -> g-b (CLD offset_pt=None) -> OK untouched
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap, &SheetId::new("g-a")));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "pairwise.mode.CompactLetterDisplayOnly", "CrossOpen Pairwise A"));
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen Pairwise A Cancel"));

        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap2, &SheetId::new("g-b")));
        driver.run_settled();
        collect_err(failures, click_modal_action(driver, "modal.ok", "CrossOpen Pairwise B OK"));
        check_graph_unchanged(doc, driver, "g-a", "CrossOpen Pairwise g-a", failures);
        check_graph_unchanged(doc, driver, "g-b", "CrossOpen Pairwise g-b", failures);
    }

    // 4. BubblePlotInspector: g-mv-a (toggle hulls) -> Cancel -> g-mv-b -> OK untouched
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_bubble_plot(&snap, &SheetId::new("g-mv-a")));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "bubble.show_convex_hulls", "CrossOpen BubblePlot A"));
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen BubblePlot A Cancel"));

        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_bubble_plot(&snap2, &SheetId::new("g-mv-b")));
        driver.run_settled();
        collect_err(failures, click_modal_action(driver, "modal.ok", "CrossOpen BubblePlot B OK"));
        check_graph_unchanged(doc, driver, "g-mv-a", "CrossOpen BubblePlot g-mv-a", failures);
        check_graph_unchanged(doc, driver, "g-mv-b", "CrossOpen BubblePlot g-mv-b", failures);
    }

    // 5. FormatSelectedPoints: g-a (click Red + Clear) -> Cancel -> g-b -> OK untouched
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_selected_points_with_subcols(&snap, &SheetId::new("g-a"), vec![(0, 0, Some(0))]));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "fmt_pts.col.Red", "CrossOpen FormatPoints A"));
        collect_err(failures, must_click_modal_widget(driver, "fmt_pts.clear", "CrossOpen FormatPoints A"));
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen FormatPoints A Cancel"));

        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_selected_points_with_subcols(&snap2, &SheetId::new("g-b"), vec![(0, 1, Some(0))]));
        driver.run_settled();
        collect_err(failures, click_modal_action(driver, "modal.ok", "CrossOpen FormatPoints B OK"));
        check_graph_unchanged(doc, driver, "g-a", "CrossOpen FormatPoints g-a", failures);
        check_graph_unchanged(doc, driver, "g-b", "CrossOpen FormatPoints g-b", failures);
    }

    // 6. InsertModelEquation: g-a (click Substituted + bordered) -> Cancel -> g-b -> OK untouched
    {
        ui_cmd(&mut driver.state_mut().app, "ui.graph.insertModelEquation", json!({ "sheet_id": "g-a" })).unwrap();
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "eq.mode.substituted", "CrossOpen InsertEq A"));
        collect_err(failures, must_click_modal_widget(driver, "eq.bordered", "CrossOpen InsertEq A"));
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen InsertEq A Cancel"));

        ui_cmd(&mut driver.state_mut().app, "ui.graph.insertModelEquation", json!({ "sheet_id": "g-b" })).unwrap();
        driver.run_settled();
        collect_err(failures, click_modal_action(driver, "modal.ok", "CrossOpen InsertEq B OK"));
        check_graph_unchanged(doc, driver, "g-a", "CrossOpen InsertEq g-a", failures);
        check_graph_unchanged(doc, driver, "g-b", "CrossOpen InsertEq g-b", failures);
    }
}

fn run_cross_open_workspace_and_partial_checks(
    doc: &curvebook_doc::ProjectDocument,
    driver: &mut EguiHumanPathDriver<'_, ShellTestState>,
    failures: &mut Vec<String>,
) {
    // 7. FormatEmbeddedTable: g-a (toggle transpose) -> Cancel -> l-b (item 0) -> OK untouched
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_embedded_table(&snap, &SheetId::new("g-a"), 0));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "embedded_table.transpose", "CrossOpen EmbeddedTable A"));
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen EmbeddedTable A Cancel"));

        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_embedded_table(&snap2, &SheetId::new("l-b"), 0));
        driver.run_settled();
        collect_err(failures, click_modal_action(driver, "modal.ok", "CrossOpen EmbeddedTable B OK"));
        check_graph_unchanged(doc, driver, "g-a", "CrossOpen EmbeddedTable g-a", failures);
        check_layout_unchanged(doc, driver, "l-b", "CrossOpen EmbeddedTable l-b", failures);
    }

    // 8. FormatImage: g-a (type into width_pt + switch unit to mm) -> Cancel -> l-b (item 1) -> OK untouched
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_image(&snap, &SheetId::new("g-a"), 1));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "format_image.width_pt", "CrossOpen FormatImage A width"));
        driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
        let _ = driver.type_text("250");
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "format_image.unit.mm", "CrossOpen FormatImage A unit"));
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen FormatImage A Cancel"));

        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_image(&snap2, &SheetId::new("l-b"), 1));
        driver.run_settled();
        collect_err(failures, click_modal_action(driver, "modal.ok", "CrossOpen FormatImage B OK"));
        check_graph_unchanged(doc, driver, "g-a", "CrossOpen FormatImage g-a", failures);
        check_layout_unchanged(doc, driver, "l-b", "CrossOpen FormatImage l-b", failures);
    }

    // 9. DecimalFormat live popover: open on ds-dec-a -> Escape -> open on ds-dec-b (mixed) -> Escape untouched
    {
        let before_a = serde_json::to_value(doc.data_sheet(&SheetId::new("ds-dec-a")).unwrap()).unwrap();
        let before_b = serde_json::to_value(doc.data_sheet(&SheetId::new("ds-dec-b")).unwrap()).unwrap();
        ui_cmd(&mut driver.state_mut().app, "ui.table.decimalFormat.open", json!({ "sheet_id": "ds-dec-a" })).unwrap();
        let pop_a = driver.state().app.egui_views.app_modals.decimal_format_popover.clone();
        driver.state_mut().views.app_modals.decimal_format_popover = pop_a;
        driver.run_settled();
        driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        driver.run_settled();

        ui_cmd(&mut driver.state_mut().app, "ui.table.decimalFormat.open", json!({ "sheet_id": "ds-dec-b" })).unwrap();
        let pop_b = driver.state().app.egui_views.app_modals.decimal_format_popover.clone();
        driver.state_mut().views.app_modals.decimal_format_popover = pop_b;
        driver.run_settled();
        driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        driver.run_settled();
        let after_a = serde_json::to_value(driver.state().app.document().data_sheet(&SheetId::new("ds-dec-a")).unwrap()).unwrap();
        let after_b = serde_json::to_value(driver.state().app.document().data_sheet(&SheetId::new("ds-dec-b")).unwrap()).unwrap();
        collect_err(failures, check_json_identical("CrossOpen DecimalFormat ds-dec-a", &before_a, &after_a));
        collect_err(failures, check_json_identical("CrossOpen DecimalFormat ds-dec-b", &before_b, &after_b));
    }

    // 10. Preferences: mutate theme/appearance -> Cancel -> reopen, visit all 4 tabs -> OK untouched
    {
        let prefs_snap = |app: &UiApp| {
            json!({
                "locale": app.locale,
                "mode": format!("{:?}", app.theme.mode),
                "ui_scale": app.theme.ui_scale,
                "compact_toolbar": app.compact_toolbar,
            })
        };
        let before = prefs_snap(&driver.state().app);
        let sc = driver.state().app.shortcuts.clone();
        driver.state_mut().views.app_modals.open_preferences(&sc, Some(PreferencesCategory::Appearance));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "prefs.appearance.theme.dark", "CrossOpen Preferences theme"));
        collect_err(failures, click_modal_action(driver, "modal.cancel", "CrossOpen Preferences Cancel"));

        let sc2 = driver.state().app.shortcuts.clone();
        driver.state_mut().views.app_modals.open_preferences(&sc2, Some(PreferencesCategory::General));
        driver.run_settled();
        for tab in ["edit.tab.prefs.appearance", "edit.tab.prefs.language", "edit.tab.prefs.keyboard_shortcuts", "edit.tab.prefs.general"] {
            collect_err(failures, must_click_modal_widget(driver, tab, "CrossOpen Preferences tab"));
        }
        collect_err(failures, click_modal_action(driver, "modal.ok", "CrossOpen Preferences OK"));
        let after = prefs_snap(&driver.state().app);
        collect_err(failures, check_json_identical("CrossOpen Preferences", &before, &after));
    }

    // 11. Partial-edit non-clobber: toggling Pairwise `cld_uppercase` preserves `offset_pt: None`,
    // and changing ONLY `symbol` in FormatSelectedPoints preserves color/fill_color/fill_mode/size_pt/border_width_pt.
    {
        let sid = SheetId::new("g-b");
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap, &sid));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "pairwise.cld_uppercase", "PartialEdit Pairwise uppercase"));
        if let Err(e) = click_modal_action(driver, "modal.ok", "PartialEdit Pairwise uppercase OK") {
            failures.push(e);
        } else {
            let cld = driver.state().app.document().graph_sheet(&sid).unwrap().spec.compact_letter_display.as_ref().unwrap();
            if cld.uppercase || cld.offset_pt.is_some() {
                failures.push(format!("PartialEdit Pairwise: expected uppercase=false & offset_pt=None, got {cld:?}"));
            }
        }

        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_selected_points_with_subcols(&snap2, &sid, vec![(0, 1, Some(0))]));
        driver.run_settled();
        collect_err(failures, must_click_modal_widget(driver, "fmt_pts.sym.Square", "PartialEdit FormatPoints symbol"));
        if let Err(e) = click_modal_action(driver, "modal.ok", "PartialEdit FormatPoints symbol OK") {
            failures.push(e);
        } else {
            let ov = &driver.state().app.document().graph_sheet(&sid).unwrap().spec.point_overrides[0];
            if ov.symbol != Some(MarkerShape::Square)
                || ov.color != Some(Rgba8::rgb(220, 38, 38))
                || ov.fill_color != Some(Rgba8::rgb(254, 202, 202))
                || ov.fill_mode != Some(MarkerFillMode::SemiFilledTop)
                || ov.size_pt != Some(9.125)
                || ov.border_width_pt != Some(2.25)
            {
                failures.push(format!("PartialEdit FormatPoints clobbered unrelated fields: {ov:?}"));
            }
        }
    }
}

/// Step 6 items 1, 2, 5, 9, 10: Apply->revert->OK, cross-modal stale stats errors & cancel resets,
/// same-target stepper reopen, unit-badge click while editing, stale scrub invalid error isolation,
/// and zero undo-depth growth on untouched graph modals.
#[test]
fn step6_apply_revert_cross_modal_leaks_and_zero_undo_guards() {
    let mut doc = seed_all_table_archetypes_doc();
    let asset_id = seed_test_image_asset(&mut doc);
    doc.add_result_sheet(make_result_sheet("res-anova", "ds-col", Some("ANOVA"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap())
        .unwrap();
    doc.add_result_sheet(
        make_result_sheet("res-lin", "ds-xy", Some("Lin"), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(make_result_sheet("res-desc", "ds-col", Some("Desc"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap())
        .unwrap();
    let mut seeded = Session::from_document(doc);
    let _ = seeded.execute("project.recalculate", json!({})).expect("recalculate");
    let mut doc = seeded.document().clone();

    let mut g = GraphSheet::new_uninitialized_for_data("g-s6", doc.data_sheet(&SheetId::new("ds-col")).unwrap()).unwrap();
    g.initialized = true;
    g.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    g.spec.compact_letter_display = Some(CompactLetterDisplaySpec {
        result_sheet_id: SheetId::new("res-anova"),
        alpha_override: None,
        ordering: CldOrdering::DescendingMean,
        uppercase: false,
        font_size_pt: 10.0,
        offset_pt: Some(6.0),
        color: Rgba8::BLACK,
    });
    g.spec.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id,
        bounds_pt: RectPt::new(10.0, 20.0, 137.125, 91.25),
        rotation_deg: 0.0,
        lock_aspect_ratio: false,
        crop: CropInsetsPt::default(),
        border: None,
    });
    g.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-desc"),
        tab_id: None,
        bounds_pt: RectPt::new(15.0, 25.0, 160.0, 75.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    g.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: RectPt::new(20.0, 30.0, 210.0, 42.0),
        font_size_pt: 48.0,
        bordered: true,
    });
    doc.add_graph_sheet(g).unwrap();

    let mut failures = Vec::new();
    let app = UiApp::from_session(Session::from_document(doc));
    let mut driver = make_guard_driver(app);
    driver.run_settled();
    let gid = SheetId::new("g-s6");

    // 1a. Apply -> revert -> OK in PairwiseComparisons (#33 #2).
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap, &gid));
        driver.run_settled();
        must_click_modal_widget(&mut driver, "pairwise.cld_uppercase", "S6 Pairwise toggle on").unwrap();
        click_modal_action(&mut driver, "modal.apply", "S6 Pairwise Apply").unwrap();
        let after_apply = driver.state().app.document().graph_sheet(&gid).unwrap().spec.compact_letter_display.as_ref().unwrap().uppercase;
        if !after_apply {
            failures.push(String::from("S6 Pairwise Apply did not set uppercase=true"));
        }
        must_click_modal_widget(&mut driver, "pairwise.cld_uppercase", "S6 Pairwise toggle back off").unwrap();
        click_modal_action(&mut driver, "modal.ok", "S6 Pairwise revert OK").unwrap();
        let after_ok = driver.state().app.document().graph_sheet(&gid).unwrap().spec.compact_letter_display.as_ref().unwrap().uppercase;
        if after_ok {
            failures.push(String::from("S6 Pairwise Apply->revert->OK left uppercase=true instead of reverting to false"));
        }
    }

    // 1b. Apply -> revert -> OK in ChangeGraphType (#33 #2).
    {
        ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-s6" })).unwrap();
        driver.run_settled();
        must_click_modal_widget(&mut driver, "graph_type.sum.median", "S6 CGT Median").unwrap();
        click_modal_action(&mut driver, "modal.apply", "S6 CGT Apply Median").unwrap();
        must_click_modal_widget(&mut driver, "graph_type.sum.mean", "S6 CGT revert Mean").unwrap();
        click_modal_action(&mut driver, "modal.ok", "S6 CGT revert OK").unwrap();
        let summary = match &driver.state().app.document().graph_sheet(&gid).unwrap().spec.series[0].gdo {
            curvebook_doc::GraphicalDataObject::BarWithReplicates { summary, .. }
            | curvebook_doc::GraphicalDataObject::AlignedDotPlot { summary, .. } => Some(*summary),
            _ => None,
        };
        if summary != Some(curvebook_doc::SummaryMeasure::Mean) {
            failures.push(format!("S6 CGT Apply->revert->OK left summary={summary:?}, expected Mean"));
        }
    }

    // 2. Stale stats_modals.numeric_field_errors must NOT block OneWayAnova/other EditAnalysisParameters,
    // and Print / PowerAndSampleSize cancel must reset transient spinner/results state (#33 #3, #6c, #6d).
    {
        driver.state_mut().app.egui_views.stats_modals.numeric_field_errors.insert(String::from("stale_key"), String::from("Stale numeric error"));
        driver.state_mut().views.stats_modals.numeric_field_errors.insert(String::from("stale_key"), String::from("Stale numeric error"));
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&snap, &SheetId::new("res-anova")));
        driver.run_settled();
        if !driver.state().views.stats_modals.numeric_field_errors.is_empty() {
            failures.push(String::from("S6 shell_frame did not clear views.stats_modals.numeric_field_errors when EguiOneWayAnova opened"));
        }
        if let Err(e) = click_modal_action(&mut driver, "modal.ok", "S6 OneWayAnova OK with stale stats_modals error") {
            failures.push(format!("S6 OneWayAnova blocked by stale stats_modals.numeric_field_errors: {e}"));
            driver.state_mut().last_intent_error = None;
            driver.state_mut().app.egui_views.stats_modals.numeric_field_errors.clear();
            driver.state_mut().app.canvas_dialogs.close_dialog();
            driver.run_settled();
        }

        // Standalone PowerAndSampleSize cancel reset (#33 #6d)
        driver.state_mut().app.canvas_dialogs.open_power_wizard();
        driver.run_settled();
        driver.state_mut().app.egui_views.power_studio.narrative_copied = true;
        driver.state_mut().views.power_studio.narrative_copied = true;
        click_modal_action(&mut driver, "modal.cancel", "S6 PowerAndSampleSize Cancel").unwrap();
        if driver.state().app.egui_views.power_studio.narrative_copied || driver.state().views.power_studio.narrative_copied {
            failures.push(String::from("S6 PowerAndSampleSize Cancel leaked power_studio transient results state"));
        }

        // Print spinner cancel reset (#33 #6c)
        let _ = ui_cmd(&mut driver.state_mut().app, "ui.print.open", json!({ "sheet_id": "g-s6" }));
        driver.run_settled();
        driver.state_mut().app.egui_views.app_modals.print_scale_spinner.editing = true;
        driver.state_mut().app.egui_views.app_modals.print_scale_spinner.draft_text = String::from("999");
        driver.state_mut().views.app_modals.print_scale_spinner.editing = true;
        driver.state_mut().views.app_modals.print_scale_spinner.draft_text = String::from("999");
        click_modal_action(&mut driver, "modal.cancel", "S6 Print Cancel").unwrap();
        if driver.state().app.egui_views.app_modals.print_scale_spinner.editing
            || !driver.state().app.egui_views.app_modals.print_scale_spinner.draft_text.is_empty()
            || driver.state().views.app_modals.print_scale_spinner.editing
            || !driver.state().views.app_modals.print_scale_spinner.draft_text.is_empty()
        {
            failures.push(String::from("S6 Print Cancel leaked dirty print_scale_spinner state"));
        }
    }

    // 5a. Same-target FormatImage reopen with zero idle frames after typing without blur (#33 #6a).
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_image(&snap, &gid, 0));
        driver.run_settled();
        must_click_modal_widget(&mut driver, "format_image.width_pt", "S6 FormatImage focus width").unwrap();
        driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
        let _ = driver.type_text("250");
        driver.run_settled();
        // Close and immediately reopen the EXACT same target with zero idle frames!
        driver.state_mut().app.canvas_dialogs.close_dialog();
        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_image(&snap2, &gid, 0));
        driver.run_settled();
        click_modal_action(&mut driver, "modal.ok", "S6 FormatImage same-target reopen OK").unwrap();
        if let GraphAnnotation::EmbeddedImage { bounds_pt, .. } = &driver.state().app.document().graph_sheet(&gid).unwrap().spec.annotations[0]
            && (bounds_pt.width - 137.125).abs() > 1e-9
        {
            failures.push(format!("S6 FormatImage same-target reopen leaked uncommitted draft width: got {}", bounds_pt.width));
        }
    }

    // 5b. unit_spinners unit-badge click while editing:
    // (i) clean focus + unit-badge click + blur must preserve exact 3.125 pt;
    // (ii) typing "5" + clicking unit badge (pt->mm) must commit in the pre-toggle unit (5 pt), not convert twice.
    {
        let _ = ui_cmd(&mut driver.state_mut().app, "ui.print.open", json!({ "sheet_id": "g-s6" }));
        driver.state_mut().app.canvas_dialogs.print.job.crop_marks = true;
        driver.state_mut().app.canvas_dialogs.print.job.bleed_pt = 3.125;
        driver.run_settled();
        must_click_modal_widget(&mut driver, "print.bleed_pt", "S6 Print bleed edit clean").unwrap();
        must_click_modal_widget(&mut driver, "print.bleed_pt.unit", "S6 Print bleed unit switch clean").unwrap();
        driver.press_egui_key(egui::Key::Tab, egui::Modifiers::NONE);
        driver.run_settled();
        let bleed_clean = driver.state().app.canvas_dialogs.print.job.bleed_pt;
        if (bleed_clean - 3.125).abs() > 1e-9 {
            failures.push(format!("S6 unit_spinners clean unit-badge click mutated bleed_pt: 3.125 -> {bleed_clean}"));
        }
        // Switch back to pt, type 7.2, click unit badge (pt -> mm): must commit 7.2 pt (not 7.2 * 25.4/72 = 2.54 pt!).
        must_click_modal_widget(&mut driver, "print.bleed_pt.unit", "S6 Print bleed mm->in").unwrap();
        must_click_modal_widget(&mut driver, "print.bleed_pt.unit", "S6 Print bleed in->pt").unwrap();
        must_click_modal_widget(&mut driver, "print.bleed_pt", "S6 Print bleed edit dirty").unwrap();
        driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
        let _ = driver.type_text("7.2");
        driver.run_settled();
        must_click_modal_widget(&mut driver, "print.bleed_pt.unit", "S6 Print bleed unit switch dirty").unwrap();
        let bleed_dirty = driver.state().app.canvas_dialogs.print.job.bleed_pt;
        click_modal_action(&mut driver, "modal.cancel", "S6 Print bleed unit Cancel").unwrap();
        if (bleed_dirty - 7.2).abs() > 1e-6 {
            failures.push(format!("S6 unit_spinners same-frame edit+unit-badge click corrupted bleed_pt: expected 7.2, got {bleed_dirty}"));
        }
    }

    // 9. Stale scrub_unit_invalid_err must not leak across Cancel -> reopen same target (#32 #7).
    {
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap, &gid));
        driver.run_settled();
        must_click_modal_widget(&mut driver, "pairwise.cld_font_size", "S6 ScrubErr focus").unwrap();
        driver.press_egui_key(egui::Key::A, egui::Modifiers::COMMAND);
        let _ = driver.type_text("abc");
        driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
        driver.run_settled();
        if driver.frame_meta().find_by_widget_id("pairwise.cld_font_size.error").is_none() {
            failures.push(String::from("S6 ScrubErr precondition failed: expected inline invalid-value alert"));
        }
        click_modal_action(&mut driver, "modal.cancel", "S6 ScrubErr Cancel").unwrap();
        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_pairwise_comparisons(&snap2, &gid));
        driver.run_settled();
        if driver.frame_meta().find_by_widget_id("pairwise.cld_font_size.error").is_some() {
            failures.push(String::from("S6 ScrubErr leaked pairwise.cld_font_size.error alert across Cancel + same-target reopen"));
        }
        click_modal_action(&mut driver, "modal.cancel", "S6 ScrubErr Cleanup Cancel").unwrap();
    }

    // 10. Zero undo-depth growth on untouched OK for FormatImage (+ display_unit reset),
    // FormatEmbeddedTable, InsertModelEquation (+ out-of-range 48pt preserved), ChangeGraphType (#32 #8).
    {
        let undo0 = driver.state().app.session().undo_depth();
        // FormatImage: switch unit -> Cancel -> reopen (must reset to Points) -> OK untouched -> 0 undo!
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_image(&snap, &gid, 0));
        driver.run_settled();
        must_click_modal_widget(&mut driver, "format_image.unit.mm", "S6 FormatImage switch mm").unwrap();
        click_modal_action(&mut driver, "modal.cancel", "S6 FormatImage mm Cancel").unwrap();
        let snap2 = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_image(&snap2, &gid, 0));
        if driver.state().app.canvas_dialogs.format_image.display_unit != PhysicalUnit::Points {
            failures
                .push(format!("S6 FormatImage leaked display_unit={:?} across reopen", driver.state().app.canvas_dialogs.format_image.display_unit));
        }
        driver.run_settled();
        click_modal_action(&mut driver, "modal.ok", "S6 FormatImage untouched OK").unwrap();
        if driver.state().app.session().undo_depth() != undo0 {
            failures.push(format!("S6 FormatImage untouched OK pushed undo entry: {undo0} -> {}", driver.state().app.session().undo_depth()));
        }

        // FormatEmbeddedTable untouched OK -> 0 undo!
        let undo1 = driver.state().app.session().undo_depth();
        let snap = driver.state().app.document().clone();
        assert!(driver.state_mut().app.canvas_dialogs.open_format_embedded_table(&snap, &gid, 1));
        driver.run_settled();
        click_modal_action(&mut driver, "modal.ok", "S6 FormatEmbeddedTable untouched OK").unwrap();
        if driver.state().app.session().undo_depth() != undo1 {
            failures.push(format!("S6 FormatEmbeddedTable untouched OK pushed undo entry: {undo1} -> {}", driver.state().app.session().undo_depth()));
        }

        // InsertModelEquation untouched OK (48pt > 36pt UI cap) -> 0 undo & 48pt preserved!
        let undo2 = driver.state().app.session().undo_depth();
        ui_cmd(&mut driver.state_mut().app, "ui.graph.insertModelEquation", json!({ "sheet_id": "g-s6" })).unwrap();
        driver.run_settled();
        let shown_eq = driver.frame_meta().find_by_widget_id("eq.font_size").and_then(|e| e.value.as_ref()).and_then(|v| v["value"].as_f64());
        if shown_eq.is_none_or(|v| (v - 48.0).abs() > 1e-6) {
            failures.push(format!("S6 InsertModelEquation clamped displayed font_size_pt: expected 48.0, got {shown_eq:?}"));
        }
        click_modal_action(&mut driver, "modal.ok", "S6 InsertModelEquation untouched OK").unwrap();
        if driver.state().app.session().undo_depth() != undo2 {
            failures.push(format!("S6 InsertModelEquation untouched OK pushed undo entry: {undo2} -> {}", driver.state().app.session().undo_depth()));
        }
        if let GraphAnnotation::ModelEquation { font_size_pt, .. } = &driver.state().app.document().graph_sheet(&gid).unwrap().spec.annotations[2]
            && (*font_size_pt - 48.0).abs() > 1e-9
        {
            failures.push(format!("S6 InsertModelEquation mutated font_size_pt 48.0 -> {font_size_pt}"));
        }

        // ChangeGraphType untouched OK (already initialized) -> 0 undo!
        let undo3 = driver.state().app.session().undo_depth();
        ui_cmd(&mut driver.state_mut().app, "ui.changeGraphType.open", json!({ "sheet_id": "g-s6" })).unwrap();
        driver.run_settled();
        click_modal_action(&mut driver, "modal.ok", "S6 ChangeGraphType untouched OK").unwrap();
        if driver.state().app.session().undo_depth() != undo3 {
            failures.push(format!("S6 ChangeGraphType untouched OK pushed undo entry: {undo3} -> {}", driver.state().app.session().undo_depth()));
        }
    }

    assert_zero_failures("step6_apply_revert_cross_modal_leaks_and_zero_undo_guards", &failures);
}

#[test]
fn insert_col_rows_popover_toolbar_anchor_toggle_sheet_switch_and_mv_column() {
    let mut app = UiApp::new();
    exec_batch(
        &mut app,
        &[
            ("sheet.createData", json!({ "sheet_id": "mv-pop", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false })),
            ("sheet.createData", json!({ "sheet_id": "col-pop", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false })),
            ("sheet.select", json!({ "sheet_id": "mv-pop" })),
        ],
    )
    .unwrap();
    app.sync_views();
    let mut driver = super::make_guard_driver_at(app, 1280.0, 800.0);
    driver.run_settled();

    // 1. Clicking toolbar Insert button opens popover with captured anchor_rect and NO blocking modal.
    driver.click_widget_id("toolbar.insert_col_or_rows").unwrap();
    driver.run_settled();
    assert_eq!(driver.state().app.active_modal_kind(), None);
    assert!(driver.state().views.app_modals.insert_col_rows_popover.as_ref().is_some_and(|p| p.anchor_rect.is_some()));

    // Clicking toolbar Insert button again toggles it closed with zero engine commands.
    let undo_before = driver.state().app.session().undo_depth();
    driver.click_widget_id("toolbar.insert_col_or_rows").unwrap();
    driver.run_settled();
    assert!(driver.state().views.app_modals.insert_col_rows_popover.is_none());
    assert_eq!(driver.state().app.session().undo_depth(), undo_before);

    // 2. Active sheet change dismisses the popover automatically.
    driver.click_widget_id("toolbar.insert_col_or_rows").unwrap();
    driver.run_settled();
    assert!(driver.state().views.app_modals.insert_col_rows_popover.is_some());
    exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": "col-pop" })).unwrap();
    driver.run_settled();
    assert!(driver.state().views.app_modals.insert_col_rows_popover.is_none());

    // 3. Switch back to MV table, open popover, switch to Column mode + Categorical role, submit.
    exec(&mut driver.state_mut().app, "sheet.select", json!({ "sheet_id": "mv-pop" })).unwrap();
    driver.run_settled();
    driver.click_widget_id("toolbar.insert_col_or_rows").unwrap();
    driver.run_settled();
    driver.click_widget_id("dialog.table.insert.mode.column").unwrap();
    driver.run_settled();
    driver.click_widget_id("dialog.table.insert.role.cat").unwrap();
    driver.run_settled();
    driver.click_widget_id("dialog.table.insert.submit").unwrap();
    driver.run_settled();
    assert!(driver.state().views.app_modals.insert_col_rows_popover.is_none());
    let mv = mv_table(&driver.state().app, "mv-pop").unwrap();
    assert_eq!(mv.variables.len(), 3);
    assert_eq!(mv.variables[2].role, curvebook_doc::VariableRole::Categorical);
}
