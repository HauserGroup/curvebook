//! Unit tests for V5.8 cap-height vertical alignment and pixel-snapped single-line control geometry.

use std::sync::Arc;

use egui::{FontId, Pos2, Rect, Vec2};

use super::surfaces::{centered_singleline_text_y, elided_galley, snap_rect_px};
use crate::egui_shell::ui_kit::{ButtonSpec, SegmentedOption, UnderlineTabSpec, secondary_button, segmented_control, underline_tab_bar};
use crate::egui_shell::{FrameInspectMeta, Tokens};
use crate::inspect::ZLayer;
use crate::theme::UiThemeMode;

fn collect_text_shapes(shape: &egui::Shape, out: &mut Vec<(String, Pos2, Arc<egui::Galley>)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), t.pos, t.galley.clone())),
        egui::Shape::Vec(v) => {
            for child in v {
                collect_text_shapes(child, out);
            }
        }
        _ => {}
    }
}

#[test]
fn v5_8_cap_height_text_y_is_invariant_across_strings_and_centered_at_1x_and_2x() {
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let labels = ["Both", "Upper", "Lower", "Apply Style From", "SD", "Okabe-Ito", "px", "mm", "in", "Folders", "⌘K"];

    for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
        let ctx = egui::Context::default();
        crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        ctx.set_pixels_per_point(ppp);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 240.0))), ..Default::default() };
        let rect = Rect::from_min_size(Pos2::new(12.0, 24.0), Vec2::new(160.0, 24.0));
        ctx.run_ui(raw, |ui| {
            let snapped_rect = snap_rect_px(rect, ppp);
            let snap_tol = 0.5 / ppp + 1e-4;
            for font_pt in [tokens.metrics.font_ui_body_pt, tokens.metrics.font_ui_small_pt] {
                let font = FontId::proportional(font_pt);
                let (h_galley, _) = elided_galley(ui.painter(), "H", font.clone(), tokens.text_primary, 150.0, false);
                let h_y = centered_singleline_text_y(ui.painter(), rect, &h_galley);

                let px_y = h_y * ppp;
                assert!((px_y - px_y.round()).abs() <= 1e-4, "ppp={ppp} font={font_pt}: text_y {h_y} must snap to physical pixel grid (V6.7)");
                assert!(h_galley.mesh_bounds.is_finite() && h_galley.mesh_bounds.height() > 0.0);
                let cap_mid = h_y + h_galley.mesh_bounds.center().y;
                assert!(
                    (cap_mid - snapped_rect.center().y).abs() <= snap_tol,
                    "ppp={ppp} font={font_pt}: `H` cap midpoint {cap_mid} drifted from rect center {} (tol {snap_tol})",
                    snapped_rect.center().y
                );

                for label in labels {
                    let (galley, _) = elided_galley(ui.painter(), label, font.clone(), tokens.text_primary, 150.0, false);
                    let y = centered_singleline_text_y(ui.painter(), rect, &galley);
                    assert!((y - h_y).abs() < 0.01, "ppp={ppp} font={font_pt}: `{label}` text_y {y} diverged from `H` text_y {h_y}");
                }
            }
        })
        .drop_without_applying_deltas();
    }
}

#[test]
fn v5_8_segmented_control_aligns_both_upper_lower_baseline_and_equal_widths() {
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let opts = [
        SegmentedOption { widget_id: "eb.both", label: "Both", tooltip: None, value: None, disabled_reason: None },
        SegmentedOption { widget_id: "eb.upper", label: "Upper", tooltip: None, value: None, disabled_reason: None },
        SegmentedOption { widget_id: "eb.lower", label: "Lower", tooltip: None, value: None, disabled_reason: None },
    ];

    for (avail_w, ppp) in [(156.0_f32, 1.0_f32), (128.0_f32, 1.0_f32), (156.0_f32, 2.0_f32), (128.0_f32, 2.0_f32)] {
        let ctx = egui::Context::default();
        crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
        ctx.set_pixels_per_point(ppp);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 120.0))), ..Default::default() };
        let mut meta = FrameInspectMeta::new();
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                ui.set_max_width(avail_w);
                let _ = segmented_control(ui, &tokens, &mut meta, &opts, 0, true, ZLayer::Workspace);
            });
        });
        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_text_shapes(&cs.shape, &mut texts);
        }
        out.textures_delta.clear();

        let both = texts.iter().find(|(t, _, _)| t == "Both").expect("Both text shape");
        let upper = texts.iter().find(|(t, _, _)| t == "Upper").expect("Upper text shape");
        let lower = texts.iter().find(|(t, _, _)| t == "Lower").expect("Lower text shape");

        assert!(
            (both.1.y - upper.1.y).abs() < 0.01 && (both.1.y - lower.1.y).abs() < 0.01,
            "w={avail_w} ppp={ppp}: Both/Upper/Lower text y diverged: Both={}, Upper={}, Lower={}",
            both.1.y,
            upper.1.y,
            lower.1.y
        );

        let r_both = meta.find_by_widget_id("eb.both").expect("eb.both meta");
        let r_upper = meta.find_by_widget_id("eb.upper").expect("eb.upper meta");
        let r_lower = meta.find_by_widget_id("eb.lower").expect("eb.lower meta");
        assert!(!r_both.ellipsized && !r_upper.ellipsized && !r_lower.ellipsized, "w={avail_w}: Direction labels must not elide");
        assert!(
            (r_both.clipped_rect.width() - r_upper.clipped_rect.width()).abs() <= 1.0
                && (r_upper.clipped_rect.width() - r_lower.clipped_rect.width()).abs() <= 1.0,
            "w={avail_w} ppp={ppp}: segments must have equal widths: Both={}, Upper={}, Lower={}",
            r_both.clipped_rect.width(),
            r_upper.clipped_rect.width(),
            r_lower.clipped_rect.width()
        );
        for (name, (_, pos, galley), rect) in
            [("Both", both, r_both.clipped_rect), ("Upper", upper, r_upper.clipped_rect), ("Lower", lower, r_lower.clipped_rect)]
        {
            let text_cx = pos.x + galley.size().x * 0.5;
            assert!(
                (text_cx - rect.center().x).abs() <= 1.0,
                "w={avail_w} ppp={ppp}: `{name}` horizontal center {text_cx} drifted from segment center {}",
                rect.center().x
            );
        }
    }
}

#[test]
fn v5_8_buttons_dropdowns_and_underline_tabs_share_cap_height_baseline() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 260.0))), ..Default::default() };
    let mut meta = FrameInspectMeta::new();
    let mut out = ctx.run_ui(raw, |ui| {
        tokens.apply_theme_to_ctx(ui.ctx());
        meta.begin_pass(ui.ctx());
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                let _ = secondary_button(ui, &tokens, Some(&mut meta), ButtonSpec::new("Apply Style From").with_widget_id("btn.apply"));
                let _ = secondary_button(ui, &tokens, Some(&mut meta), ButtonSpec::new("Cancel").with_widget_id("btn.cancel"));
            });
            ui.horizontal(|ui| {
                let _ = crate::egui_shell::widgets::dropdown("dd.sd", "SD").width(120.0).show_ui(ui, |_| {});
                let _ = crate::egui_shell::widgets::dropdown("dd.okabe", "Okabe-Ito").width(120.0).show_ui(ui, |_| {});
                let _ = crate::egui_shell::widgets::dropdown("dd.upper", "Upper").width(120.0).show_ui(ui, |_| {});
            });
            let _ = underline_tab_bar(
                ui,
                &tokens,
                &mut meta,
                &[
                    UnderlineTabSpec { widget_id: "tab.data", label: "Data", tooltip: None },
                    UnderlineTabSpec { widget_id: "tab.display", label: "Display", tooltip: None },
                    UnderlineTabSpec { widget_id: "tab.legends", label: "Legends", tooltip: None },
                ],
                0,
                ZLayer::Workspace,
            );
        });
    });
    let mut texts = Vec::new();
    for cs in &out.shapes {
        collect_text_shapes(&cs.shape, &mut texts);
    }
    out.textures_delta.clear();

    let find_y = |needle: &str| texts.iter().find(|(t, _, _)| t == needle).unwrap_or_else(|| panic!("missing `{needle}`")).1.y;
    assert!((find_y("Apply Style From") - find_y("Cancel")).abs() < 0.01, "sibling buttons must share cap-height baseline");
    assert!((find_y("SD") - find_y("Okabe-Ito")).abs() < 0.01, "SD and Okabe-Ito dropdown triggers must share baseline");
    assert!((find_y("SD") - find_y("Upper")).abs() < 0.01, "SD and Upper dropdown triggers must share baseline");
    assert!((find_y("Data") - find_y("Display")).abs() < 0.01, "Data and Display underline tabs must share baseline");
    assert!((find_y("Data") - find_y("Legends")).abs() < 0.01, "Data and Legends underline tabs must share baseline");
}

#[test]
fn v5_8_cap_height_handles_empty_job_and_scale_change_across_passes() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let rect = Rect::from_min_size(Pos2::new(0.0, 10.0), Vec2::new(100.0, 24.0));

    let mut y_at_1x = 0.0_f32;
    ctx.set_pixels_per_point(1.0);
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let empty = ui.painter().layout_job(egui::text::LayoutJob::default());
        let empty_y = centered_singleline_text_y(ui.painter(), rect, &empty);
        assert!(empty_y.is_finite(), "empty LayoutJob must fall back cleanly without NaN");

        let (g, _) = elided_galley(ui.painter(), "Upper", FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_primary, 96.0, false);
        y_at_1x = centered_singleline_text_y(ui.painter(), rect, &g);
    })
    .drop_without_applying_deltas();

    // Switching pixels_per_point on a subsequent pass must re-measure cleanly without stale cache data.
    ctx.set_pixels_per_point(2.0);
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let font = FontId::proportional(tokens.metrics.font_ui_body_pt);
        let (h_g, _) = elided_galley(ui.painter(), "H", font.clone(), tokens.text_primary, 96.0, false);
        let (u_g, _) = elided_galley(ui.painter(), "Upper", font, tokens.text_primary, 96.0, false);
        let y_h = centered_singleline_text_y(ui.painter(), rect, &h_g);
        let y_u = centered_singleline_text_y(ui.painter(), rect, &u_g);
        assert!((y_h - y_u).abs() < 0.01);
        assert!((y_h + h_g.mesh_bounds.center().y - rect.center().y).abs() <= 0.25 + 1e-4);
        assert!(y_at_1x.is_finite());
    })
    .drop_without_applying_deltas();
}

#[test]
fn v5_8_graph_inspector_error_bars_palette_and_apply_style_share_cap_height_and_pass_parity() {
    use curvebook_doc::{Cell, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
    use serde_json::json;

    use crate::egui_shell::PendingUiIntents;
    use crate::egui_shell::driver::{TextBleedPolicy, build_driver_font_definitions, verify_egui_frame_parity};
    use crate::egui_shell::layout::{LayoutMetrics, ShellLayoutInput};
    use crate::egui_shell::trailing_studio::{TrailingStudioContext, TrailingStudioEguiState, render_trailing_studio};

    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 4).expect("xy");
    xy.x_title = String::from("Log [Conc]");
    xy.data_sets[0].title = String::from("Wild-Type");
    xy.data_sets[1].title = String::from("Variant R1");
    for r in 0..4 {
        let x = (r + 1) as f64;
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r] = vec![Cell::number(10.0 + x), Cell::number(11.0 + x), Cell::number(12.0 + x)];
        xy.data_sets[1].cells[r] = vec![Cell::number(20.0 + x), Cell::number(21.0 + x), Cell::number(22.0 + x)];
    }
    let mut doc = ProjectDocument::new("Cap Align Inspector Parity").expect("doc");
    doc.add_data_sheet(DataSheet::new(SheetId::new("xy-cap"), "Dose Response", TableArchetype::Xy(xy)).expect("ds")).expect("add");
    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.execute_command("graph.create", json!({ "sheet_id": "g-cap", "data_sheet_id": "xy-cap", "kind": "xy", "title": "Dose Response" }))
        .expect("graph.create");
    app.execute_command(
        "graph.setSeries",
        json!({ "sheet_id": "g-cap", "all_series": true, "y_error_bars": { "metric": "sd", "direction": "both" } }),
    )
    .expect("setSeries");
    app.execute_command("sheet.select", json!({ "sheet_id": "g-cap" })).expect("select");
    let snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&snap, &SheetId::new("g-cap"));
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();

    let layout = LayoutMetrics::CANONICAL.solve_shell_layout(ShellLayoutInput {
        viewport_w_pt: 1440.0,
        viewport_h_pt: 900.0,
        empty_workspace: false,
        navigator_open: true,
        inspector_open: true,
        family_open: false,
        leading_user_collapsed: false,
        trailing_user_collapsed: false,
        leading_width_override_pt: None,
        trailing_width_override_pt: None,
        host_draws_menu_bar: false,
        is_rtl: false,
    });

    for (mode, ppp) in [(UiThemeMode::Light, 1.0_f32), (UiThemeMode::Light, 2.0), (UiThemeMode::Dark, 2.0), (UiThemeMode::HighContrast, 2.0)] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_pixels_per_point(ppp);
        ctx.set_fonts(build_driver_font_definitions());
        let tokens = Tokens::for_mode(mode);
        tokens.apply_to_ctx(&ctx);

        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(layout.trailing_dock_w_pt, 760.0));
        let mut studio_state = TrailingStudioEguiState::default();
        let mut meta = FrameInspectMeta::default();
        let mut last_out: Option<egui::FullOutput> = None;
        for _ in 0..2 {
            if let Some(mut prev) = last_out.take() {
                prev.textures_delta.clear();
            }
            meta = FrameInspectMeta { viewport_rect: viewport, ..Default::default() };
            let mut intents = PendingUiIntents::new();
            let raw = egui::RawInput { screen_rect: Some(viewport), ..Default::default() };
            let out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::NONE.fill(tokens.panel_bg)).show(ui, |ui| {
                    let _ = render_trailing_studio(
                        ui,
                        &app,
                        &mut studio_state,
                        TrailingStudioContext {
                            tokens: &tokens,
                            layout,
                            enabled: true,
                            focused: false,
                            selected_panel_index: None,
                            selected_graph_annotation: None,
                        },
                        &mut meta,
                        &mut intents,
                    );
                });
            });
            last_out = Some(out);
        }
        let mut out = last_out.expect("settled output");
        let parity = verify_egui_frame_parity(
            out.platform_output.accesskit_update.as_ref(),
            &meta,
            &out.shapes,
            viewport,
            TextBleedPolicy::AllowVerticalScrollClip,
        );
        assert!(parity.violations.is_empty(), "{mode:?}@{ppp}x parity violations: {:#?}", parity.violations);

        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_text_shapes(&cs.shape, &mut texts);
        }
        out.textures_delta.clear();

        let find_text = |needle: &str| {
            texts.iter().find(|(t, _, _)| t == needle).unwrap_or_else(|| panic!("{mode:?}@{ppp}x missing `{needle}` in rendered Inspector"))
        };
        let find_y = |needle: &str| find_text(needle).1.y;
        let (_, pos_dir, g_dir) = find_text("Direction");
        let (_, pos_both, g_both) = find_text("Both");
        let (_, pos_upper, _) = find_text("Upper");
        let (_, pos_lower, _) = find_text("Lower");
        let y_dir = pos_dir.y;
        let y_both = pos_both.y;
        let y_upper = pos_upper.y;
        let y_lower = pos_lower.y;
        assert!(
            (y_both - y_upper).abs() < 0.01 && (y_both - y_lower).abs() < 0.01,
            "{mode:?}@{ppp}x Direction segmented options baseline drift: Both={y_both}, Upper={y_upper}, Lower={y_lower}"
        );
        let mut cap_centers = [0.0_f32; 2];
        let _ = ctx.run_ui(egui::RawInput { screen_rect: Some(viewport), ..Default::default() }, |ui| {
            for (slot, galley) in cap_centers.iter_mut().zip([g_dir, g_both]) {
                let sec = &galley.job.sections[0];
                let mut fmt = egui::TextFormat {
                    font_id: sec.format.font_id.clone(),
                    line_height: sec.format.line_height,
                    valign: sec.format.valign,
                    ..Default::default()
                };
                if let Some(lh) = fmt.line_height.filter(|h| !h.is_finite() || *h <= 0.0) {
                    let _ = lh;
                    fmt.line_height = None;
                }
                let mut job = egui::text::LayoutJob::single_section(String::from("H"), fmt);
                job.first_row_min_height = galley.job.first_row_min_height;
                job.round_output_to_gui = galley.job.round_output_to_gui;
                let ref_h = ui.painter().layout_job(job);
                *slot = ref_h.mesh_bounds.center().y;
            }
        });
        let mid_dir = y_dir + cap_centers[0];
        let mid_both = y_both + cap_centers[1];
        assert!(
            (mid_dir - mid_both).abs() <= 0.5 / ppp + 1e-4,
            "{mode:?}@{ppp}x Direction row visual cap-height midpoint drift: Direction={mid_dir} (y={y_dir}+cap={}), Both={mid_both} (y={y_both}+cap={})",
            cap_centers[0],
            cap_centers[1],
        );
        assert!(
            (find_y("Metric") - find_y("SD")).abs() < 0.01,
            "{mode:?}@{ppp}x Metric/SD baseline drift: Metric={}, SD={}",
            find_y("Metric"),
            find_y("SD")
        );
        assert!(
            (find_y("Palette") - find_y("Okabe-Ito")).abs() < 0.01,
            "{mode:?}@{ppp}x Palette/Okabe-Ito baseline drift: Palette={}, Okabe-Ito={}",
            find_y("Palette"),
            find_y("Okabe-Ito")
        );

        for (wid, expected_role) in [
            ("inspector.graph.eb_metric", "combobox"),
            ("inspector.graph.eb_dir.both", "radio"),
            ("inspector.graph.eb_dir.upper", "radio"),
            ("inspector.graph.eb_dir.lower", "radio"),
            ("inspector.graph.palette", "combobox"),
            ("inspector.graph.apply_style", "button"),
        ] {
            let entry = meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("{mode:?}@{ppp}x missing `{wid}` in FrameInspectMeta"));
            assert_eq!(entry.role, expected_role, "{wid} role");
            assert!(!entry.label.trim().is_empty(), "{wid} empty label");
            assert!(!entry.ellipsized, "{wid} unexpectedly ellipsized");
        }
        let w_both = meta.find_by_widget_id("inspector.graph.eb_dir.both").expect("both").clipped_rect.width();
        let w_upper = meta.find_by_widget_id("inspector.graph.eb_dir.upper").expect("upper").clipped_rect.width();
        let w_lower = meta.find_by_widget_id("inspector.graph.eb_dir.lower").expect("lower").clipped_rect.width();
        assert!(
            (w_both - w_upper).abs() <= 1.0 && (w_upper - w_lower).abs() <= 1.0,
            "{mode:?}@{ppp}x Direction segments unequal: Both={w_both}, Upper={w_upper}, Lower={w_lower}"
        );
    }
}
