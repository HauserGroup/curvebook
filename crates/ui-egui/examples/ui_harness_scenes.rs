#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

//! Deterministic dense stress-scene screenshot renderer for UI review and the
//! reference workspace renders listed in `ASSETS.md`.
//!
//! Renders realistic multi-sheet workspace states (24 XY tables, 4 nonlinear fits
//! including partial/ambiguous curves that trigger warnings and `Interpret`
//! diagnostics, plus linked graphs and split view) across cross-platform chrome
//! modes (`desktop` = Windows/Linux in-window menu bar; `macos` = merged title
//! bar) and themes (`Light`, `Dark`, and `HighContrast` for the graph scene).

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use curvebook_doc::{Cell, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
use curvebook_math::SafeClamp;
use curvebook_render::RenderTargetSpec;
use curvebook_ui_egui::{RenderError, ScreenshotRegionTarget, UiApp, UiThemeMode};
use serde_json::json;

const WIDTH_PT: u32 = 1440;
const HEIGHT_PT: u32 = 900;
const BASE_DPI: u16 = 96;
const MIN_UI_SCALE: f32 = 0.5;
const MAX_UI_SCALE: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChromeMode {
    Desktop,
    MacOs,
    Both,
}

struct CliArgs {
    out_dir: PathBuf,
    ui_scale: f32,
    chrome: ChromeMode,
}

fn usage() -> &'static str {
    "usage: ui_harness_scenes [--out <dir>] [--ui-scale <f>] [--chrome <desktop|macos|both>]"
}

fn parse_ui_scale(raw: &str) -> Result<f32, Box<dyn Error>> {
    let scale: f32 = raw.parse().map_err(|err| format!("invalid --ui-scale `{raw}`: {err}"))?;
    if !scale.is_finite() || !(MIN_UI_SCALE..=MAX_UI_SCALE).contains(&scale) {
        return Err(format!("--ui-scale must be finite and in {MIN_UI_SCALE}..={MAX_UI_SCALE} (got `{raw}`)").into());
    }
    Ok(scale)
}

fn parse_chrome(raw: &str) -> Result<ChromeMode, Box<dyn Error>> {
    match raw {
        "desktop" => Ok(ChromeMode::Desktop),
        "macos" => Ok(ChromeMode::MacOs),
        "both" => Ok(ChromeMode::Both),
        _ => Err(format!("invalid --chrome `{raw}` (expected desktop, macos, or both)").into()),
    }
}

fn parse_cli_args() -> Result<CliArgs, Box<dyn Error>> {
    let mut out_dir = PathBuf::from(".cb-harness/renders");
    let mut ui_scale = 1.0_f32;
    let mut chrome = ChromeMode::Both;
    let mut args = std::env::args_os().skip(1);

    while let Some(arg) = args.next() {
        let lossy = arg.to_string_lossy();
        if lossy == "--out" {
            let val = args.next().ok_or("missing value after --out")?;
            out_dir = PathBuf::from(val);
        } else if let Some(val) = lossy.strip_prefix("--out=") {
            out_dir = PathBuf::from(val);
        } else if lossy == "--ui-scale" {
            let val = args.next().ok_or("missing value after --ui-scale")?;
            let val_str = val.to_str().ok_or("--ui-scale value must be valid UTF-8")?;
            ui_scale = parse_ui_scale(val_str)?;
        } else if let Some(val_str) = lossy.strip_prefix("--ui-scale=") {
            ui_scale = parse_ui_scale(val_str)?;
        } else if lossy == "--chrome" {
            let val = args.next().ok_or("missing value after --chrome")?;
            let val_str = val.to_str().ok_or("--chrome value must be valid UTF-8")?;
            chrome = parse_chrome(val_str)?;
        } else if let Some(val_str) = lossy.strip_prefix("--chrome=") {
            chrome = parse_chrome(val_str)?;
        } else {
            return Err(format!("unknown argument `{lossy}` ({})", usage()).into());
        }
    }

    Ok(CliArgs { out_dir, ui_scale, chrome })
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

fn build_four_series_assay_sheet(id: &str, title: &str, seed_shift: f64) -> Result<DataSheet, Box<dyn Error>> {
    // Clean-room synthetic normalized dose-response assay with 4 series:
    // - Vehicle and Reference Agonist span well-defined sigmoids.
    // - Partial Compound A and Partial Compound B rise only at the top end of
    //   the concentration range, producing realistic high Hougaard skewness and
    //   ambiguous / unbounded profile-likelihood CIs for evaluation.
    let log_concs = [-11.0_f64, -10.0, -9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let mut table = XyTable::new(SubcolumnMode::RawReplicates(4), 4, log_concs.len())?;
    table.x_title = String::from("Log10 [Ligand] (M)");

    let series_titles = ["Vehicle", "Reference Agonist", "Partial Compound A", "Partial Compound B"];
    for (idx, name) in series_titles.iter().enumerate() {
        let ds = table.data_sets.get_mut(idx).ok_or("missing XY dataset")?;
        ds.title = String::from(*name);
    }

    let rep_offsets = [-1.15_f64, -0.35, 0.45, 1.05];
    for (row, &x) in log_concs.iter().enumerate() {
        let x_cell = table.x_cells.get_mut(row).and_then(|r| r.first_mut()).ok_or("missing X cell")?;
        *x_cell = Cell::number(x);

        let y_vals = [
            100.0 / (1.0 + 10.0_f64.powf((-5.2 + seed_shift - x) * 0.9)),
            100.0 / (1.0 + 10.0_f64.powf((-8.6 + seed_shift - x) * 1.05)),
            // Incomplete / shallow right-edge rise -> triggers unbounded CI & skewness warnings.
            8.0 + 18.0 / (1.0 + 10.0_f64.powf((-2.4 + seed_shift - x) * 0.65)),
            5.0 + 14.0 / (1.0 + 10.0_f64.powf((-2.1 + seed_shift - x) * 0.60)),
        ];

        for (ds_idx, &base_y) in y_vals.iter().enumerate() {
            let ds = table.data_sets.get_mut(ds_idx).ok_or("missing dataset")?;
            let phase = if (row + ds_idx).is_multiple_of(2) { 1.0 } else { -1.0 };
            let spread = 0.8 + 0.025 * base_y.abs();
            for (rep, &jit) in rep_offsets.iter().enumerate() {
                let cell = ds.cells.get_mut(row).and_then(|r| r.get_mut(rep)).ok_or("missing Y cell")?;
                let val = ((base_y + jit * phase * spread) * 100.0).round() / 100.0;
                *cell = Cell::number(val);
            }
        }
    }

    Ok(DataSheet::new(SheetId::new(id), title, TableArchetype::Xy(table))?)
}

fn build_dense_workspace_app() -> Result<UiApp, Box<dyn Error>> {
    let mut doc = ProjectDocument::new("CurveBook Project")?;

    let families = ["Alpha1", "Alpha2", "Beta1", "Beta2", "Gamma1", "Delta1"];
    let modes = ["agonist mode", "agonist mode-modulator", "antagonist mode", "antagonist mode-modulator"];

    let mut idx = 0_usize;
    for family in families {
        for mode in modes {
            idx += 1;
            let id = format!("xy-{idx:02}");
            let title = format!("{family}-{mode}");
            #[allow(clippy::cast_precision_loss)]
            let shift = ((idx % 5) as f64) * 0.08;
            doc.add_data_sheet(build_four_series_assay_sheet(&id, &title, shift)?)?;
        }
    }

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.set_theme_mode(UiThemeMode::Light);

    // Run 4 nonlinear fits so the Results section has realistic density.
    for (fit_idx, src_id) in ["xy-01", "xy-03", "xy-07", "xy-11"].iter().enumerate() {
        let fit_id = format!("fit-{:02}", fit_idx + 1);
        app.execute_command(
            "fit.run",
            json!({
                "sheet_id": fit_id,
                "source_sheet_id": src_id,
                "kind": "log_agonist_vs_response_normalized",
                "title": format!("Nonlinear regression {}", fit_idx + 1)
            }),
        )?;
    }

    app.execute_command(
        "graph.create",
        json!({
            "sheet_id": "g-main",
            "data_sheet_id": "xy-11",
            "kind": "xy",
            "option_id": "xy.scatter",
            "title": "Beta1 Antagonist Curves"
        }),
    )?;
    app.execute_command(
        "graph.setAxes",
        json!({
            "sheet_id": "g-main",
            "frame_preset": "open_l",
            "x_axis": { "title": "Log10 [Ligand] (M)" },
            "y_axis": { "title": "Response (%)" }
        }),
    )?;
    app.execute_command(
        "graph.setSpec",
        json!({
            "sheet_id": "g-main",
            "spec": {
                "title": "Beta1 Antagonist Curves (n = 4/dose; 95% CI)",
                "canvas_size_pt": { "width": 440.0, "height": 320.0 },
                "legend": { "visible": true, "bordered": true, "position_pt": [64.0, 44.0] }
            }
        }),
    )?;
    for series_idx in [0_usize, 1] {
        app.execute_command(
            "graph.setRegressionOverlay",
            json!({
                "sheet_id": "g-main",
                "result_sheet_id": "fit-04",
                "series_index": series_idx,
                "sample_segments": 512,
                "show_confidence_band": true,
                "shaded_ribbon": true
            }),
        )?;
    }

    app.sync_views();
    Ok(app)
}

fn capture_png(app: &mut UiApp, host_draws_menu_bar: bool, ui_scale: f32) -> Result<Vec<u8>, RenderError> {
    app.host_draws_menu_bar = host_draws_menu_bar;
    let (png, _, _) = app.render_egui_shell_screenshot_png(target_for_scale(WIDTH_PT, HEIGHT_PT, ui_scale), ScreenshotRegionTarget::FullWindow)?;
    Ok(png)
}

fn write_png(path: &Path, bytes: &[u8]) -> Result<(), Box<dyn Error>> {
    fs::write(path, bytes)?;
    Ok(())
}

fn render_suite_for_chrome(out_dir: &Path, host_draws_menu_bar: bool, ui_scale: f32) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(out_dir)?;

    let mut app = build_dense_workspace_app()?;

    // 1. Dense Results + Interpret + Warnings (Light)
    app.set_theme_mode(UiThemeMode::Light);
    app.split.enabled = false;
    app.execute_command("sheet.select", json!({ "sheet_id": "fit-04" }))?;
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new("fit-04"));
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.family_open = false;
    app.sync_views();
    let png = capture_png(&mut app, host_draws_menu_bar, ui_scale)?;
    write_png(&out_dir.join("dense-results-light.png"), &png)?;

    // 2. Dense Results + Interpret + Warnings (Dark)
    app.set_theme_mode(UiThemeMode::Dark);
    let png = capture_png(&mut app, host_draws_menu_bar, ui_scale)?;
    write_png(&out_dir.join("dense-results-dark.png"), &png)?;

    // 3. Dense DataSheet (Light)
    app.set_theme_mode(UiThemeMode::Light);
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-11" }))?;
    app.sync_views();
    let png = capture_png(&mut app, host_draws_menu_bar, ui_scale)?;
    write_png(&out_dir.join("dense-datasheet-light.png"), &png)?;

    // 4. Dense GraphSheet + Inspector (Light)
    app.execute_command("sheet.select", json!({ "sheet_id": "g-main" }))?;
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new("g-main"));
    app.sync_views();
    let png = capture_png(&mut app, host_draws_menu_bar, ui_scale)?;
    write_png(&out_dir.join("dense-graph-light.png"), &png)?;

    // 4b. Dense GraphSheet + Inspector (Dark)
    app.set_theme_mode(UiThemeMode::Dark);
    let png = capture_png(&mut app, host_draws_menu_bar, ui_scale)?;
    write_png(&out_dir.join("dense-graph-dark.png"), &png)?;

    // 4c. Dense GraphSheet + Inspector (High Contrast)
    app.set_theme_mode(UiThemeMode::HighContrast);
    let png = capture_png(&mut app, host_draws_menu_bar, ui_scale)?;
    write_png(&out_dir.join("dense-graph-high-contrast.png"), &png)?;
    app.set_theme_mode(UiThemeMode::Light);

    // 5. Dense Split Comparison (Data + Graph) (Light)
    app.split.enabled = true;
    app.split.set_ratio(0.42);
    app.split.primary_sheet_id = Some(SheetId::new("xy-11"));
    app.split.secondary_sheet_id = Some(SheetId::new("g-main"));
    app.sync_views();
    let png = capture_png(&mut app, host_draws_menu_bar, ui_scale)?;
    write_png(&out_dir.join("dense-split-light.png"), &png)?;

    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let cli = parse_cli_args()?;

    match cli.chrome {
        ChromeMode::Desktop => render_suite_for_chrome(&cli.out_dir, false, cli.ui_scale)?,
        ChromeMode::MacOs => render_suite_for_chrome(&cli.out_dir, true, cli.ui_scale)?,
        ChromeMode::Both => {
            render_suite_for_chrome(&cli.out_dir.join("desktop"), false, cli.ui_scale)?;
            render_suite_for_chrome(&cli.out_dir.join("macos"), true, cli.ui_scale)?;
        }
    }

    Ok(())
}
