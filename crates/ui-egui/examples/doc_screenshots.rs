#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! Clean-room deterministic workspace screenshot generator (`R0.14`, `R27.7`).
//!
//! Renders 12 deterministic PNGs into `<out_dir>` from realistic defaults
//! (`family_open = false`, no hand-written `status_banner` overrides):
//! - `workspace-split-fit.png`: Light theme Split Workspace (`Data + Graph` split
//!   demonstration, Navigator + Inspector open, Family closed) with XY dose-response
//!   data, 4PL nonlinear fit, 95% confidence band ribbon, live TeX model equation,
//!   and 2-column parameter slice.
//! - `workspace-layout-dark.png`: Dark theme single-pane multi-panel `LayoutSheet`
//!   (Navigator + Page Layout Composer open, Family closed) with linked panels `A`
//!   and `B`, physical millimeter rulers, visual scale bar, and embedded summary table.
//! - `workspace-anova-results.png`: Light theme Split Workspace (`Results + Graph`
//!   split demonstration, Navigator + Results Interpret Inspector open, Family closed)
//!   with multi-tab One-Way ANOVA `ResultSheet` (Tukey multiple comparisons,
//!   assumption checks in Interpret) and linked Column graph with Compact Letter
//!   Display and significance brackets.
//! - `specimen-{light,dark,high-contrast}.png`: Design-system widget specimens.
//! - `tutorial-step{1,3,4,5,6}-*.png`: Full-window (1440×900) Light-theme desktop app
//!   screenshots for the Getting Started tutorial.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use curvebook_chart::{compile_graph, preflight_check_scene};
use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
use curvebook_math::SafeClamp;
use curvebook_render::RenderTargetSpec;
use curvebook_ui_egui::dialogs_canvas::{DoseResponseXScale, ExportFigureFormat};
use curvebook_ui_egui::egui_shell::specimen::render_design_specimen_png;
use curvebook_ui_egui::egui_shell::welcome_hub::{WelcomeArchetypeChoice, WelcomeLeftMode};
use curvebook_ui_egui::{RenderError, ScreenshotRegionTarget, UiApp, UiThemeMode, dispatch_ui_command};
use serde_json::json;

const WIDTH_PT: u32 = 1440;
const HEIGHT_PT: u32 = 900;
const BASE_DPI: u16 = 96;
const MIN_UI_SCALE: f32 = 0.5;
const MAX_UI_SCALE: f32 = 4.0;

struct CliArgs {
    out_dir: PathBuf,
    ui_scale: f32,
    native_chrome: bool,
    workflows_only: bool,
    write_examples: Option<PathBuf>,
}

fn parse_ui_scale(raw: &str) -> Result<f32, Box<dyn Error>> {
    let scale: f32 = raw.parse().map_err(|err| format!("invalid --ui-scale `{raw}`: {err}"))?;
    if !scale.is_finite() || !(MIN_UI_SCALE..=MAX_UI_SCALE).contains(&scale) {
        return Err(format!("--ui-scale must be finite and in {MIN_UI_SCALE}..={MAX_UI_SCALE} (got `{raw}`)").into());
    }
    Ok(scale)
}

fn parse_cli_args() -> Result<CliArgs, Box<dyn Error>> {
    let mut out_dir: Option<PathBuf> = None;
    let mut ui_scale: Option<f32> = None;
    let mut native_chrome = false;
    let mut workflows_only = false;
    let mut write_examples: Option<PathBuf> = None;
    let mut args = std::env::args_os().skip(1);

    while let Some(arg) = args.next() {
        let lossy = arg.to_string_lossy();
        if lossy == "--ui-scale" {
            if ui_scale.is_some() {
                return Err("duplicate --ui-scale option".into());
            }
            let val = args.next().ok_or("missing value after --ui-scale")?;
            let val_str = val.to_str().ok_or("--ui-scale value must be valid UTF-8")?;
            ui_scale = Some(parse_ui_scale(val_str)?);
        } else if let Some(val_str) = lossy.strip_prefix("--ui-scale=") {
            if ui_scale.is_some() {
                return Err("duplicate --ui-scale option".into());
            }
            if arg.to_str().is_none() {
                return Err("--ui-scale value must be valid UTF-8".into());
            }
            ui_scale = Some(parse_ui_scale(val_str)?);
        } else if lossy == "--native-chrome" {
            native_chrome = true;
        } else if lossy == "--workflows-only" {
            workflows_only = true;
        } else if lossy == "--write-examples" {
            let val = args.next().ok_or("missing directory after --write-examples")?;
            write_examples = Some(PathBuf::from(val));
        } else if let Some(val_str) = lossy.strip_prefix("--write-examples=") {
            write_examples = Some(PathBuf::from(val_str));
        } else if lossy.starts_with('-') {
            return Err(
                format!("unknown flag `{lossy}` (usage: doc_screenshots [<out_dir>] [--ui-scale <f>] [--native-chrome] [--workflows-only])").into()
            );
        } else if out_dir.is_none() {
            out_dir = Some(PathBuf::from(arg));
        } else {
            return Err(format!("unexpected extra argument `{lossy}` (usage: doc_screenshots [<out_dir>] [--ui-scale <f>] [--native-chrome])").into());
        }
    }

    Ok(CliArgs {
        out_dir: out_dir.unwrap_or_else(|| PathBuf::from("docs/images")),
        ui_scale: ui_scale.unwrap_or(1.0),
        native_chrome,
        workflows_only,
        write_examples,
    })
}

fn target_for_scale(logical_w_pt: u32, logical_h_pt: u32, ui_scale: f32) -> RenderTargetSpec {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let width_px = ((logical_w_pt as f32) * ui_scale).round().max(1.0) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let height_px = ((logical_h_pt as f32) * ui_scale).round().max(1.0) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let dpi = (f32::from(BASE_DPI) * ui_scale).round().clamp_or_lo(48.0, f32::from(u16::MAX)) as u16;
    RenderTargetSpec { width_px, height_px, dpi }
}

fn main() -> Result<(), Box<dyn Error>> {
    let cli = parse_cli_args()?;

    if let Some(examples_dir) = &cli.write_examples {
        fs::create_dir_all(examples_dir)?;
        let split_app = build_split_fit_app()?;
        curvebook_format::save_project_file(&examples_dir.join("dose-response-ic50.curvebook"), split_app.document())?;
        let anova_app = build_anova_results_app()?;
        curvebook_format::save_project_file(&examples_dir.join("one-way-anova.curvebook"), anova_app.document())?;
        let layout_app = build_layout_dark_app()?;
        curvebook_format::save_project_file(&examples_dir.join("multi-panel-layout.curvebook"), layout_app.document())?;
        return Ok(());
    }

    fs::create_dir_all(&cli.out_dir)?;

    if cli.workflows_only {
        for (file_name, bytes) in build_workflow_tutorial_pngs(cli.ui_scale)? {
            write_png(&cli.out_dir.join(file_name), &bytes)?;
        }
        return Ok(());
    }

    let split_png = build_split_fit_png(&cli)?;
    write_png(&cli.out_dir.join("workspace-split-fit.png"), &split_png)?;

    let layout_png = build_layout_dark_png(&cli)?;
    write_png(&cli.out_dir.join("workspace-layout-dark.png"), &layout_png)?;

    let anova_png = build_anova_results_png(&cli)?;
    write_png(&cli.out_dir.join("workspace-anova-results.png"), &anova_png)?;

    let target = target_for_scale(WIDTH_PT, HEIGHT_PT, cli.ui_scale);
    for (mode, file_name) in [
        (UiThemeMode::Light, "specimen-light.png"),
        (UiThemeMode::Dark, "specimen-dark.png"),
        (UiThemeMode::HighContrast, "specimen-high-contrast.png"),
    ] {
        let specimen_png = render_design_specimen_png(mode, "en", target)?;
        write_png(&cli.out_dir.join(file_name), &specimen_png)?;
    }

    for (file_name, bytes) in build_tutorial_step_pngs(cli.ui_scale)? {
        write_png(&cli.out_dir.join(file_name), &bytes)?;
    }

    Ok(())
}

fn write_png(path: &Path, bytes: &[u8]) -> Result<(), Box<dyn Error>> {
    fs::write(path, bytes)?;
    Ok(())
}

fn render_png_bytes(app: &mut UiApp, cli: &CliArgs) -> Result<Vec<u8>, RenderError> {
    app.host_draws_menu_bar = cli.native_chrome && cfg!(target_os = "macos");
    let (png, _, _) =
        app.render_egui_shell_screenshot_png(target_for_scale(WIDTH_PT, HEIGHT_PT, cli.ui_scale), ScreenshotRegionTarget::FullWindow)?;
    Ok(png)
}

fn build_synthetic_dose_response_sheet(id: &str) -> Result<DataSheet, Box<dyn Error>> {
    // Log10 molar concentrations spanning -9.0 to -4.5 (clean-room synthetic 4PL agonist curve).
    let log_concs = [-9.0_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let mut table = XyTable::new(SubcolumnMode::RawReplicates(3), 2, log_concs.len())?;
    table.x_title = String::from("Log [Conc]");
    let [ds0, ds1, ..] = table.data_sets.as_mut_slice() else {
        return Err("expected 2 XY datasets".into());
    };
    ds0.title = String::from("Wild-Type");
    ds1.title = String::from("Variant R1");

    let offsets_wt = [-2.4_f64, 0.3, 2.1];
    let offsets_vr = [-1.9_f64, 0.2, 1.7];

    for (row, &x) in log_concs.iter().enumerate() {
        let x_cell = table.x_cells.get_mut(row).and_then(|r| r.first_mut()).ok_or("missing X cell")?;
        *x_cell = Cell::number(x);

        let y_wt = 8.0 + 88.0 / (1.0 + 10.0_f64.powf((-6.85 - x) * 1.15));
        let y_vr = 10.0 + 72.0 / (1.0 + 10.0_f64.powf((-5.95 - x) * 0.95));

        for (rep, (&ow, &ov)) in offsets_wt.iter().zip(offsets_vr.iter()).enumerate() {
            let phase = if row % 2 == 0 { 1.0 } else { -1.0 };
            let c0 = ds0.cells.get_mut(row).and_then(|r| r.get_mut(rep)).ok_or("missing WT Y cell")?;
            *c0 = Cell::number(((y_wt + ow * phase) * 100.0).round() / 100.0);
            let c1 = ds1.cells.get_mut(row).and_then(|r| r.get_mut(rep)).ok_or("missing VR Y cell")?;
            *c1 = Cell::number(((y_vr + ov * phase) * 100.0).round() / 100.0);
        }
    }

    Ok(DataSheet::new(SheetId::new(id), "Dose-Response Assay", TableArchetype::Xy(table))?)
}

fn build_synthetic_efficacy_sheet(id: &str) -> Result<DataSheet, Box<dyn Error>> {
    let groups = [
        ("Vehicle", [11.2_f64, 12.6, 10.4, 11.9, 12.1]),
        ("10 nM", [28.4, 31.1, 27.6, 29.8, 30.2]),
        ("100 nM", [64.5, 68.2, 62.9, 66.1, 65.8]),
        ("1 uM", [88.9, 92.4, 86.7, 90.5, 91.2]),
    ];
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, groups.len(), 5)?;
    for (col, (label, vals)) in groups.iter().enumerate() {
        let ds = table.data_sets.get_mut(col).ok_or("missing efficacy dataset")?;
        ds.title = String::from(*label);
        for (row, &val) in vals.iter().enumerate() {
            let cell = ds.cells.get_mut(row).and_then(|r| r.first_mut()).ok_or("missing efficacy cell")?;
            *cell = Cell::number(val);
        }
    }
    Ok(DataSheet::new(SheetId::new(id), "Potency Summary", TableArchetype::Column(table))?)
}

fn verify_dose_graph_preflight(app: &UiApp, graph_id: &str) -> Result<(), Box<dyn Error>> {
    let doc = app.document();
    let gs = doc.graph_sheet(&SheetId::new(graph_id)).ok_or_else(|| format!("missing graph sheet `{graph_id}`"))?;
    let scene = compile_graph(gs, doc)?;
    if scene.resolved_y_domain != Some((0.0, 120.0)) {
        return Err(format!("dose-response graph `{graph_id}` resolved_y_domain = {:?}, expected Some((0.0, 120.0))", scene.resolved_y_domain).into());
    }
    let issues = preflight_check_scene(&scene);
    let inlay_issues: Vec<String> = issues
        .iter()
        .filter(|i| i.code == "inlay_overlap" || i.code == "inlay_overlaps_data")
        .map(|i| format!("{}: {}", i.code, i.message))
        .collect();
    if !inlay_issues.is_empty() {
        return Err(format!(
            "dose-response graph `{graph_id}` preflight inlay issues: {:?} (plot_rect={:?}, inlays={:?})",
            inlay_issues, scene.plot_rect_pt, scene.inlay_bounds
        )
        .into());
    }
    Ok(())
}

fn style_dose_graph(app: &mut UiApp, graph_id: &str, result_id: &str, compact_for_layout: bool) -> Result<(), Box<dyn Error>> {
    app.execute_command(
        "graph.setAxes",
        json!({
            "sheet_id": graph_id,
            "frame_preset": "open_l",
            "x_axis": { "title": "Log10 [Compound X] (M)" },
            "y_axis": { "title": "Normalized Signal (%)" }
        }),
    )?;

    let (canvas, legend_pos) = if compact_for_layout {
        (json!({ "width": 270.0, "height": 230.0 }), json!([62.0, 24.0]))
    } else {
        (json!({ "width": 400.0, "height": 450.0 }), json!([62.0, 44.0]))
    };
    app.execute_command(
        "graph.setSpec",
        json!({
            "sheet_id": graph_id,
            "spec": {
                "canvas_size_pt": canvas,
                "legend": { "visible": true, "bordered": true, "position_pt": legend_pos }
            }
        }),
    )?;

    app.execute_command(
        "graph.setRegressionOverlay",
        json!({
            "sheet_id": graph_id,
            "result_sheet_id": result_id,
            "all_series": true,
            "sample_segments": 512,
            "show_confidence_band": true,
            "shaded_ribbon": true
        }),
    )?;

    if compact_for_layout {
        app.execute_command(
            "graph.addAnnotation",
            json!({
                "sheet_id": graph_id,
                "kind": "text",
                "text": "**4PL Fit Summary**\nWT EC50: -6.85\nR1 EC50: -5.95\n95% CI Ribbon",
                "bounds_pt": [62.0, 72.0, 88.0, 50.0],
                "bordered": true
            }),
        )?;
    } else {
        app.execute_command(
            "graph.addAnnotation",
            json!({
                "sheet_id": graph_id,
                "kind": "model_equation",
                "result_sheet_id": result_id,
                "data_set_index": 0,
                "mode": "symbolic",
                "bounds_pt": [62.0, 92.0, 0.0, 0.0],
                "font_size_pt": 7.8,
                "bordered": true
            }),
        )?;
        app.execute_command(
            "edit.pasteResultTable",
            json!({
                "source_sheet_id": result_id,
                "target_sheet_id": graph_id,
                "tab_id": "nonlinear_parameters",
                "selected_rows": [4, 5, 6, 7],
                "selected_cols": [0],
                "bounds_pt": [62.0, 134.0, 152.0, 58.0],
                "style": {
                    "font_size_pt": 6.8,
                    "bold_headers": true,
                    "outer_border_width_pt": 0.75,
                    "gridline_width_pt": 0.45
                }
            }),
        )?;
    }

    verify_dose_graph_preflight(app, graph_id)?;
    app.sync_views();
    Ok(())
}

fn build_split_fit_app() -> Result<UiApp, Box<dyn Error>> {
    let mut doc = ProjectDocument::new("Dose-Response Assay Workspace")?;
    doc.add_data_sheet(build_synthetic_dose_response_sheet("xy-dose")?)?;

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.set_theme_mode(UiThemeMode::Light);

    app.execute_command(
        "fit.run",
        json!({
            "sheet_id": "fit-4pl",
            "source_sheet_id": "xy-dose",
            "kind": "four_parameter_logistic",
            "title": "4PL Dose-Response Fit"
        }),
    )?;

    app.execute_command(
        "graph.create",
        json!({
            "sheet_id": "g-dose",
            "data_sheet_id": "xy-dose",
            "kind": "xy",
            "title": "4PL Curve Fit"
        }),
    )?;
    style_dose_graph(&mut app, "g-dose", "fit-4pl", false)?;

    app.execute_command("sheet.select", json!({ "sheet_id": "g-dose" }))?;
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new("g-dose"));
    dispatch_ui_command(&mut app, "ui.view.rowTitles.toggle", &json!({ "collapsed": true })).map_err(std::io::Error::other)?;
    app.nav.navigator_open = true;
    app.egui_views.leading_width_pt = Some(212.0);
    app.nav.inspector_open = true;
    app.family_open = false;
    app.split.enabled = true;
    app.split.set_ratio(0.650);
    app.split.primary_sheet_id = Some(SheetId::new("xy-dose"));
    app.split.secondary_sheet_id = Some(SheetId::new("g-dose"));
    app.sync_views();

    Ok(app)
}

fn build_split_fit_png(cli: &CliArgs) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut app = build_split_fit_app()?;
    Ok(render_png_bytes(&mut app, cli)?)
}

fn build_synthetic_anova_sheet(id: &str) -> Result<DataSheet, Box<dyn Error>> {
    // Clean-room synthetic treatment-response cohorts with heteroscedastic high-dose spread
    // so Brown-Forsythe emits a real QOL-7 assumption warning alongside Tukey post-hoc groups.
    let groups = [
        ("Vehicle", [11.8_f64, 12.6, 11.2, 12.4, 13.0, 11.5]),
        ("10 nM", [28.4, 30.8, 27.1, 29.5, 31.2, 28.0]),
        ("100 nM", [61.2, 65.8, 59.4, 64.1, 66.5, 60.8]),
        ("1 uM", [58.0, 86.4, 54.2, 88.9, 62.5, 81.0]),
    ];
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, groups.len(), 6)?;
    for (col, (label, vals)) in groups.iter().enumerate() {
        let ds = table.data_sets.get_mut(col).ok_or("missing ANOVA dataset")?;
        ds.title = String::from(*label);
        for (row, &val) in vals.iter().enumerate() {
            let cell = ds.cells.get_mut(row).and_then(|r| r.first_mut()).ok_or("missing ANOVA cell")?;
            *cell = Cell::number(val);
        }
    }
    Ok(DataSheet::new(SheetId::new(id), "Treatment Cohorts", TableArchetype::Column(table))?)
}

fn build_anova_results_app() -> Result<UiApp, Box<dyn Error>> {
    let mut doc = ProjectDocument::new("One-Way ANOVA & Post-Hoc Workspace")?;
    doc.add_data_sheet(build_synthetic_anova_sheet("col-anova")?)?;

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.set_theme_mode(UiThemeMode::Light);

    app.execute_command(
        "stats.run",
        json!({
            "sheet_id": "anova-oneway",
            "source_sheet_id": "col-anova",
            "kind": "one_way_anova",
            "title": "One-Way ANOVA (Tukey)",
            "multiplicity": "tukey",
            "compute_effect_sizes": true
        }),
    )?;

    app.execute_command(
        "graph.create",
        json!({
            "sheet_id": "g-anova",
            "data_sheet_id": "col-anova",
            "kind": "column",
            "title": "Treatment Response"
        }),
    )?;
    app.execute_command(
        "graph.setAxes",
        json!({
            "sheet_id": "g-anova",
            "frame_preset": "open_l",
            "x_axis": { "title": "Treatment Group" },
            "y_axis": { "title": "Activation (%)", "min": 0.0, "max": 125.0, "major_tick_interval": 25.0 }
        }),
    )?;
    app.execute_command(
        "graph.setSpec",
        json!({
            "sheet_id": "g-anova",
            "spec": {
                "title": "Activation",
                "canvas_size_pt": { "width": 336.0, "height": 296.0 },
                "legend": { "visible": false }
            }
        }),
    )?;
    app.execute_command(
        "graph.addComparisonBrackets",
        json!({
            "sheet_id": "g-anova",
            "result_sheet_id": "anova-oneway",
            "significant_only": true,
            "style": "square",
            "label_mode": "stars",
            "font_size_pt": 8.0,
            "bracket_step_pt": 15.0
        }),
    )?;
    app.execute_command(
        "graph.setCompactLetterDisplay",
        json!({
            "sheet_id": "g-anova",
            "result_sheet_id": "anova-oneway",
            "enabled": true,
            "pairwise_display_mode": "brackets_and_compact_letter_display",
            "font_size_pt": 9.0,
            "offset_pt": 5.0
        }),
    )?;

    let anova_id = SheetId::new("anova-oneway");
    app.execute_command("sheet.select", json!({ "sheet_id": "anova-oneway" }))?;
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &anova_id);
    let posthoc_idx = doc_snap.result_sheet(&anova_id).and_then(|rs| rs.tabs.iter().position(|t| t.id == "multiple-comparisons")).unwrap_or(0);
    app.canvas_dialogs.result_view.active_tab_index = posthoc_idx;

    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.family_open = false;
    app.split.enabled = true;
    app.split.set_ratio(0.62);
    app.split.primary_sheet_id = Some(anova_id);
    app.split.secondary_sheet_id = Some(SheetId::new("g-anova"));
    app.sync_views();

    Ok(app)
}

fn build_anova_results_png(cli: &CliArgs) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut app = build_anova_results_app()?;
    Ok(render_png_bytes(&mut app, cli)?)
}

fn build_layout_dark_app() -> Result<UiApp, Box<dyn Error>> {
    let mut doc = ProjectDocument::new("Publication Layout Studio")?;
    doc.add_data_sheet(build_synthetic_dose_response_sheet("xy-dose")?)?;
    doc.add_data_sheet(build_synthetic_efficacy_sheet("col-eff")?)?;

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.set_theme_mode(UiThemeMode::Dark);

    app.execute_command(
        "fit.run",
        json!({
            "sheet_id": "fit-4pl",
            "source_sheet_id": "xy-dose",
            "kind": "four_parameter_logistic",
            "title": "4PL Fit Analysis"
        }),
    )?;
    app.execute_command(
        "stats.run",
        json!({
            "sheet_id": "anova-eff",
            "source_sheet_id": "col-eff",
            "kind": "one_way_anova",
            "title": "One-Way ANOVA"
        }),
    )?;

    app.execute_command(
        "graph.create",
        json!({
            "sheet_id": "g-dose",
            "data_sheet_id": "xy-dose",
            "kind": "xy",
            "title": "Concentration-Response"
        }),
    )?;
    style_dose_graph(&mut app, "g-dose", "fit-4pl", true)?;

    app.execute_command(
        "graph.create",
        json!({
            "sheet_id": "g-eff",
            "data_sheet_id": "col-eff",
            "kind": "column",
            "title": "Efficacy Comparison"
        }),
    )?;
    app.execute_command(
        "graph.setAxes",
        json!({
            "sheet_id": "g-eff",
            "frame_preset": "open_l",
            "x_axis": { "title": "Treatment Group" },
            "y_axis": { "title": "Activation (%)", "min": 0.0, "max": 124.0, "major_tick_interval": 25.0 }
        }),
    )?;
    app.execute_command(
        "graph.setSpec",
        json!({
            "sheet_id": "g-eff",
            "spec": {
                "canvas_size_pt": { "width": 308.0, "height": 304.0 },
                "legend": { "visible": false }
            }
        }),
    )?;
    app.execute_command(
        "graph.addComparisonBrackets",
        json!({
            "sheet_id": "g-eff",
            "result_sheet_id": "anova-eff",
            "significant_only": true,
            "style": "square",
            "label_mode": "stars",
            "font_size_pt": 8.0,
            "bracket_step_pt": 17.0
        }),
    )?;

    // Physical scale bar drawn onto Panel B canvas corner (bottom-right of 308x304 pt graph).
    app.execute_command(
        "graph.addAnnotation",
        json!({
            "sheet_id": "g-eff",
            "kind": "line",
            "start_pt": [241.3, 292.0],
            "end_pt": [298.0, 292.0],
            "arrowhead": false,
            "color": "#111827"
        }),
    )?;
    app.execute_command(
        "graph.addAnnotation",
        json!({
            "sheet_id": "g-eff",
            "kind": "line",
            "start_pt": [241.3, 288.0],
            "end_pt": [241.3, 296.0],
            "arrowhead": false,
            "color": "#111827"
        }),
    )?;
    app.execute_command(
        "graph.addAnnotation",
        json!({
            "sheet_id": "g-eff",
            "kind": "line",
            "start_pt": [298.0, 288.0],
            "end_pt": [298.0, 296.0],
            "arrowhead": false,
            "color": "#111827"
        }),
    )?;
    app.execute_command(
        "graph.addAnnotation",
        json!({
            "sheet_id": "g-eff",
            "kind": "text",
            "text": "20 mm",
            "bounds_pt": [251.3, 276.0, 44.0, 14.0],
            "bordered": false
        }),
    )?;

    // Double-column 174 mm x 120 mm figure page (~493.2 x 340.2 pt).
    app.execute_command(
        "layout.create",
        json!({
            "sheet_id": "fig-pub",
            "title": "Figure 1 - Assay Summary",
            "preset": "double_column",
            "grid_template": [1, 2],
            "align_plot_origins": true,
            "panel_badges": "uppercase"
        }),
    )?;
    app.execute_command(
        "layout.addPanel",
        json!({
            "sheet_id": "fig-pub",
            "kind": "graph",
            "graph_sheet_id": "g-dose",
            "bounds_pt": [18.0, 22.0, 224.0, 220.0],
            "badge_override": "A"
        }),
    )?;
    app.execute_command(
        "layout.addPanel",
        json!({
            "sheet_id": "fig-pub",
            "kind": "graph",
            "graph_sheet_id": "g-eff",
            "bounds_pt": [254.0, 22.0, 224.0, 220.0],
            "badge_override": "B"
        }),
    )?;
    app.execute_command(
        "layout.addPanel",
        json!({
            "sheet_id": "fig-pub",
            "kind": "table",
            "source_sheet_id": "col-eff",
            "bounds_pt": [18.0, 254.0, 460.0, 70.0]
        }),
    )?;

    app.execute_command("sheet.select", json!({ "sheet_id": "fig-pub" }))?;
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new("fig-pub"));
    dispatch_ui_command(&mut app, "ui.rulers.toggle", &json!({ "visible": true, "unit": "mm" })).map_err(std::io::Error::other)?;
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.family_open = false;
    app.split.enabled = false;
    app.sync_views();

    Ok(app)
}

fn build_layout_dark_png(cli: &CliArgs) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut app = build_layout_dark_app()?;
    Ok(render_png_bytes(&mut app, cli)?)
}

fn render_region_png_bytes(
    app: &mut UiApp,
    logical_w_pt: u32,
    logical_h_pt: u32,
    ui_scale: f32,
    region: ScreenshotRegionTarget,
) -> Result<Vec<u8>, RenderError> {
    let (png, _, _) = app.render_egui_shell_screenshot_png(target_for_scale(logical_w_pt, logical_h_pt, ui_scale), region)?;
    Ok(png)
}

fn build_tutorial_agonist_sheet(id: &str) -> Result<DataSheet, Box<dyn Error>> {
    const TUTORIAL_ROWS: &[(f64, [f64; 3])] = &[
        (-10.0, [4.8, 5.3, 5.0]),
        (-9.0, [6.1, 6.9, 6.4]),
        (-8.0, [15.2, 16.4, 15.8]),
        (-7.0, [52.1, 98.5, 50.7]),
        (-6.0, [86.4, 88.1, 87.0]),
        (-5.0, [95.0, 96.2, 95.6]),
        (-4.0, [97.8, 98.4, 98.0]),
    ];
    let mut table = XyTable::new(SubcolumnMode::RawReplicates(3), 1, TUTORIAL_ROWS.len())?;
    for (row, &(x, ys)) in TUTORIAL_ROWS.iter().enumerate() {
        let x_cell = table.x_cells.get_mut(row).and_then(|r| r.first_mut()).ok_or("missing tutorial X cell")?;
        *x_cell = Cell::number(x);
        let ds0 = table.data_sets.first_mut().ok_or("missing tutorial dataset")?;
        for (rep, &y) in ys.iter().enumerate() {
            let y_cell = ds0.cells.get_mut(row).and_then(|r| r.get_mut(rep)).ok_or("missing tutorial Y cell")?;
            *y_cell = Cell::number(y);
        }
    }
    Ok(DataSheet::new(SheetId::new(id), "Agonist assay", TableArchetype::Xy(table))?)
}

type NamedPng = (&'static str, Vec<u8>);

fn build_tutorial_step_pngs(ui_scale: f32) -> Result<Vec<NamedPng>, Box<dyn Error>> {
    let mut out = Vec::new();

    // Step 1: Welcome screen -> New Data Table -> XY, 1 Data Set, Replicates (k=3), "Agonist assay".
    {
        let mut welcome_app = UiApp::new();
        welcome_app.set_theme_mode(UiThemeMode::Light);
        welcome_app.nav.navigator_open = false;
        welcome_app.nav.inspector_open = false;
        welcome_app.family_open = false;
        welcome_app.split.enabled = false;
        welcome_app.egui_views.welcome_hub.left_mode = WelcomeLeftMode::NewTableArchetype(WelcomeArchetypeChoice::Xy);
        welcome_app.egui_views.welcome_hub.schema.archetype = WelcomeArchetypeChoice::Xy;
        welcome_app.egui_views.welcome_hub.schema.cols = 1;
        welcome_app.egui_views.welcome_hub.schema.y_subcolumn_kind = 1;
        welcome_app.egui_views.welcome_hub.schema.subcols = 3;
        welcome_app.egui_views.welcome_hub.schema.title = String::from("Agonist assay");
        welcome_app.sync_views();
        out.push((
            "tutorial-step1-new-table.png",
            render_region_png_bytes(&mut welcome_app, WIDTH_PT, HEIGHT_PT, ui_scale, ScreenshotRegionTarget::FullWindow)?,
        ));
    }

    // Build the exact tutorial project (Agonist assay XY table + linked graph).
    let mut doc = ProjectDocument::new("Agonist assay")?;
    doc.add_data_sheet(build_tutorial_agonist_sheet("xy-tutorial")?)?;
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.set_theme_mode(UiThemeMode::Light);
    app.nav.navigator_open = true;
    app.nav.inspector_open = false;
    app.family_open = false;
    app.split.enabled = false;
    app.execute_command(
        "graph.create",
        json!({ "sheet_id": "g-tutorial", "data_sheet_id": "xy-tutorial", "kind": "xy", "option_id": "xy.scatter", "title": "Agonist assay" }),
    )?;
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-tutorial" }))?;
    app.sync_views();

    // Step 3: Full app window with Analyze Data dialog open over the Agonist assay table.
    {
        let doc_snap = app.document().clone();
        let _ = app.canvas_dialogs.open_analyze_dialog(&doc_snap, &SheetId::new("xy-tutorial"));
        app.canvas_dialogs.analyze.selected_entry_id = Some(String::from("fit.nonlinear"));
        app.canvas_dialogs.analyze.dose_response_x_scale = DoseResponseXScale::LogTransformed;
        app.canvas_dialogs.analyze.dose_response_x_scale_explicit = true;
        app.canvas_dialogs.analyze.equation_id = String::from("log_agonist_vs_response_4pl");
        app.sync_views();
        out.push((
            "tutorial-step3-analyze.png",
            render_region_png_bytes(&mut app, WIDTH_PT, HEIGHT_PT, ui_scale, ScreenshotRegionTarget::FullWindow)?,
        ));
        app.canvas_dialogs.close_dialog();
    }

    // Run the 4PL fit and auto-attach its curve + 95% confidence band to the linked graph,
    // then exclude the 98.5 outlier at row 3, data set 0, replicate 1.
    let nl_kind = serde_json::to_value(curvebook_doc::AnalysisKind::NonlinearRegression(Box::new(curvebook_doc::NonlinearFitSpec::new(
        "log_agonist_vs_response_4pl",
    ))))?;
    app.execute_command(
        "analysis.run",
        json!({
            "source_sheet_id": "xy-tutorial",
            "sheet_id": "fit-tutorial",
            "title": "Nonlinear Regression: Agonist assay",
            "kind": nl_kind
        }),
    )?;
    app.execute_command(
        "graph.setRegressionOverlay",
        json!({
            "sheet_id": "g-tutorial",
            "result_sheet_id": "fit-tutorial",
            "all_series": true,
            "sample_segments": 512,
            "show_confidence_band": true,
            "shaded_ribbon": true
        }),
    )?;
    app.execute_command(
        "table.excludeCells",
        json!({
            "sheet_id": "xy-tutorial",
            "cells": [{ "row": 3, "col": 0, "subcol": 1 }],
            "excluded": true
        }),
    )?;

    // Step 4: Full app window showing the 7-row agonist table with 98.5 struck through.
    app.nav.inspector_open = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-tutorial" }))?;
    app.sync_views();
    out.push((
        "tutorial-step4-exclude-outlier.png",
        render_region_png_bytes(&mut app, WIDTH_PT, HEIGHT_PT, ui_scale, ScreenshotRegionTarget::FullWindow)?,
    ));

    // Step 5: Full app window showing the linked graph with fitted 4PL curve and 95% confidence band.
    app.nav.inspector_open = true;
    app.execute_command("sheet.select", json!({ "sheet_id": "g-tutorial" }))?;
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new("g-tutorial"));
    app.sync_views();
    out.push((
        "tutorial-step5-fitted-graph.png",
        render_region_png_bytes(&mut app, WIDTH_PT, HEIGHT_PT, ui_scale, ScreenshotRegionTarget::FullWindow)?,
    ));

    // Step 6: Full app window with Export Figure dialog open (PDF Vector selected).
    app.nav.inspector_open = false;
    app.canvas_dialogs.open_export_figure(&SheetId::new("g-tutorial"));
    app.canvas_dialogs.export_figure.format = ExportFigureFormat::Pdf;
    app.sync_views();
    out.push((
        "tutorial-step6-export-pdf.png",
        render_region_png_bytes(&mut app, WIDTH_PT, HEIGHT_PT, ui_scale, ScreenshotRegionTarget::FullWindow)?,
    ));

    Ok(out)
}

type OwnedNamedPng = (String, Vec<u8>);

fn build_workflow_tutorial_pngs(ui_scale: f32) -> Result<Vec<OwnedNamedPng>, Box<dyn Error>> {
    let mut out = Vec::with_capacity(curvebook_engine::EXAMPLE_PROJECTS.len() * 2);
    for spec in curvebook_engine::EXAMPLE_PROJECTS {
        let session = curvebook_engine::build_example_session(spec.id)?;
        let final_sheet_id = session.document().active_sheet_id.as_ref().map(|id| id.as_str().to_owned()).unwrap_or_else(|| String::from("graph-1"));
        let mut app = UiApp::from_session(session);
        app.set_theme_mode(UiThemeMode::Light);
        app.nav.navigator_open = true;
        app.nav.inspector_open = false;
        app.family_open = false;
        app.split.enabled = false;
        app.egui_views.launcher_open = false;

        // 1. Source data table in the full desktop app window (W12: Light theme, English, 1440×900).
        app.execute_command("sheet.select", json!({ "sheet_id": "data-1" }))?;
        app.sync_views();
        let table_png = render_region_png_bytes(&mut app, WIDTH_PT, HEIGHT_PT, ui_scale, ScreenshotRegionTarget::FullWindow)?;
        out.push((format!("wf-{}-table.png", spec.slug), table_png));

        // 2. Finished graph or multi-panel layout in the full desktop app window.
        app.nav.inspector_open = true;
        app.execute_command("sheet.select", json!({ "sheet_id": final_sheet_id }))?;
        let doc_snap = app.document().clone();
        app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new(&final_sheet_id));
        app.sync_views();
        let figure_png = render_region_png_bytes(&mut app, WIDTH_PT, HEIGHT_PT, ui_scale, ScreenshotRegionTarget::FullWindow)?;
        out.push((format!("wf-{}-figure.png", spec.slug), figure_png));
    }
    Ok(out)
}
