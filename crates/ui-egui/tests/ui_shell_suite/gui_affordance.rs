//! Decides whether a resting control paints something a user can see, for the GUI sanity sweeps.
#![forbid(unsafe_code)]

use crate::prelude::*;

/// A segmented control paints one track behind all its options. Any other rectangle wider than the
/// radio (a table row, a card) says nothing about whether the radio itself is visible.
fn is_shared_radio_track(track: Rect, radios: &[Rect]) -> bool {
    let (count, covered_w) = radios.iter().filter(|radio| track.contains(radio.center())).fold((0, 0.0), |(n, w), radio| (n + 1, w + radio.width()));
    count >= 2 && covered_w >= track.width() * 0.8
}

/// Rectangles of every radio option on this frame, for [`is_shared_radio_track`].
pub(crate) fn radio_rects(meta: &FrameInspectMeta) -> Vec<Rect> {
    meta.entries.iter().filter(|e| e.role.eq_ignore_ascii_case("radio") && e.clipped_rect.is_positive()).map(|e| e.clipped_rect).collect()
}

#[test]
fn a_wide_painted_row_does_not_make_an_invisible_radio_pass_the_affordance_check() {
    let filled = |r: Rect| egui::Shape::rect_filled(r, 0.0, egui::Color32::GRAY);
    let row = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(400.0, 28.0));
    let radio = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, 2.0), egui::vec2(w, 24.0));
    let visible = |radios: &[Rect]| shape_has_visible_affordance(&filled(row), radios[0], None, "radio", radios);
    assert!(!visible(&[radio(150.0, 80.0)]), "one radio on a painted row");
    assert!(!visible(&[radio(10.0, 80.0), radio(100.0, 80.0)]), "two radios that leave most of the row uncovered");
    assert!(visible(&[radio(2.0, 198.0), radio(200.0, 198.0)]), "segments filling their shared track");
}

pub(crate) fn shape_has_visible_affordance(
    shape: &egui::Shape,
    target: Rect,
    modal_bg: Option<egui::Color32>,
    role_lc: &str,
    radios: &[Rect],
) -> bool {
    match shape {
        egui::Shape::Rect(rs) => {
            let r = rs.rect;
            let has_stroke = rs.stroke.width > 0.0 && rs.stroke.color.a() > 0;
            let has_fill = rs.fill.a() > 0 && modal_bg.is_none_or(|bg| rs.fill != bg);
            if !(has_stroke || has_fill) {
                return false;
            }
            if role_lc == "spinbutton" {
                // `unit_spinners` records the full label + stepper row rect; accept a bordered/filled
                // value box painted inside that row.
                return r.intersects(target)
                    && r.width() >= 20.0
                    && r.height() >= 14.0
                    && r.width() <= target.width() + 12.0
                    && r.height() <= target.height() + 12.0;
            }
            if role_lc == "radio"
                && r.contains(target.center())
                && r.height() >= (target.height() * 0.5).max(8.0)
                && r.height() <= target.height() + 16.0
                && r.width() >= target.width()
                && is_shared_radio_track(r, radios)
            {
                return true;
            }
            if role_lc == "tab" && r.intersects(target.expand(4.0)) && r.height() <= 4.0 && r.width() >= (target.width() * 0.4).max(12.0) {
                return true;
            }
            r.intersects(target)
                && r.width() <= target.width() + 24.0
                && r.height() <= target.height() + 20.0
                && r.width() >= (target.width() * 0.5).max(8.0)
                && r.height() >= (target.height() * 0.5).max(8.0)
        }
        egui::Shape::LineSegment { points, stroke } if role_lc == "disclosure" => {
            stroke.width > 0.0 && stroke.color.a() > 0 && target.contains(points[0]) && target.contains(points[1])
        }
        egui::Shape::LineSegment { points, stroke } if role_lc == "tab" => {
            if stroke.width <= 0.0 || stroke.color.a() == 0 {
                return false;
            }
            let (min_x, max_x) = (points[0].x.min(points[1].x), points[0].x.max(points[1].x));
            let (min_y, max_y) = (points[0].y.min(points[1].y), points[0].y.max(points[1].y));
            Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y)).intersects(target.expand(6.0))
                && (max_x - min_x) >= (target.width() * 0.4).max(12.0)
        }
        egui::Shape::Circle(cs) => {
            target.contains(cs.center)
                && ((cs.stroke.width > 0.0 && cs.stroke.color.a() > 0) || (cs.fill.a() > 0 && modal_bg.is_none_or(|bg| cs.fill != bg)))
        }
        egui::Shape::Vec(v) => v.iter().any(|s| shape_has_visible_affordance(s, target, modal_bg, role_lc, radios)),
        _ => false,
    }
}

fn collect_matching_rect_strokes(shape: &egui::Shape, target: Rect, out: &mut Vec<egui::Stroke>) {
    match shape {
        egui::Shape::Rect(rs) => {
            if rs.stroke.width > 0.0
                && rs.stroke.color.a() > 0
                && rs.rect.intersects(target)
                && (rs.rect.width() - target.width()).abs() <= 4.0
                && (rs.rect.height() - target.height()).abs() <= 4.0
            {
                out.push(rs.stroke);
            }
        }
        egui::Shape::Vec(v) => {
            for s in v {
                collect_matching_rect_strokes(s, target, out);
            }
        }
        _ => {}
    }
}

#[test]
fn modal_buttons_obey_design_token_chrome_in_light_and_dark() -> TestRes {
    use curvebook_ui_egui::egui_shell::Tokens;
    use curvebook_ui_egui::theme::UiThemeMode;

    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let ds_id = SheetId::try_new("ds-xy").map_err(|e| e.to_string())?;
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;
    let rs_id = SheetId::try_new("rs-anova").map_err(|e| e.to_string())?;
    let ls_id = SheetId::try_new("ls-fig").map_err(|e| e.to_string())?;

    let mut violations = Vec::new();
    for mode in [UiThemeMode::Light, UiThemeMode::Dark] {
        let mut modals: Vec<(&'static str, UiApp, Vec<&'static str>)> = Vec::new();
        let mut add = |name: &'static str, mut app: UiApp, clicks: Vec<&'static str>, f: &dyn Fn(&mut UiApp)| {
            app.theme.mode = mode;
            f(&mut app);
            modals.push((name, app, clicks));
        };

        add("export_figure_collapsed", base.clone(), vec![], &|a| a.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id));
        add("export_figure_expanded", base.clone(), vec!["export.fmt.png", "export.more_options_toggle"], &|a| {
            a.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id);
        });
        add("page_layout_composer", base.clone(), vec![], &|a| {
            let _ = a.canvas_dialogs.open_page_layout_composer(&doc, &ls_id);
        });
        add("print", base.clone(), vec![], &|a| a.open_print_dialog_for(Some(&gs_id)));
        add("about", base.clone(), vec![], &|a| a.canvas_dialogs.active_dialog = ActiveDialog::About);
        add("cite", base.clone(), vec![], &|a| a.canvas_dialogs.active_dialog = ActiveDialog::Cite);
        add("preferences_general", base.clone(), vec![], &|a| {
            let shortcuts = a.shortcuts.clone();
            a.egui_views.app_modals.open_preferences(&shortcuts, None);
        });
        add("preferences_shortcuts", base.clone(), vec![], &|a| {
            let shortcuts = a.shortcuts.clone();
            a.egui_views
                .app_modals
                .open_preferences(&shortcuts, Some(curvebook_ui_egui::egui_shell::app_modals::PreferencesCategory::KeyboardShortcuts));
        });
        add("analyze_dialog", base.clone(), vec![], &|a| {
            let _ = a.canvas_dialogs.open_analyze_dialog(&doc, &ds_id);
        });
        add("edit_parameters", base.clone(), vec![], &|a| {
            let _ = a.canvas_dialogs.open_edit_parameters(&doc, &rs_id);
        });
        add("power_wizard", base.clone(), vec![], &|a| a.canvas_dialogs.open_power_wizard());
        add("convert_archetype", base.clone(), vec![], &|a| {
            let _ = a.canvas_dialogs.open_convert_archetype(&doc, &ds_id);
        });
        add("pairwise_comparisons", base.clone(), vec![], &|a| {
            let _ = a.canvas_dialogs.open_pairwise_comparisons(&doc, &gs_id);
        });
        add("apply_style_from", base.clone(), vec![], &|a| {
            let _ = a.canvas_dialogs.open_apply_style_from(&doc, &gs_id);
        });
        add("simulate_distributions", base.clone(), vec![], &|a| a.canvas_dialogs.open_simulate_distributions());
        add("format_selected_points", base.clone(), vec![], &|a| {
            let _ = a.canvas_dialogs.open_format_selected_points(&doc, &gs_id, vec![(0, 0)]);
        });
        add("exclude_with_reason", base.clone(), vec![], &|a| {
            a.canvas_dialogs.open_exclude_with_reason(ds_id.clone(), vec![curvebook_tools::GridCellCoord::new(0, 0, 0)]);
        });

        for (name, app, clicks) in modals {
            let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
            let mut drv = crate::common::make_shell_driver_with_state(
                ShellTestState::new(app).with_commit_all().with_merge_passes(),
                ViewportMetrics::new(1280.0, 800.0, 1.0),
                tokens,
            );
            for wid in clicks {
                drv.click_widget_id(wid).map_err(|e| format!("[{mode:?}/{name}] click `{wid}`: {e}"))?;
            }
            // Park pointer away from modal controls so buttons are evaluated at rest (not hovered).
            let _ = drv.hover_at(Pos2::new(1.0, 1.0));
            drv.run_settled();

            let shapes = drv.clipped_shapes();
            let modal_entries: Vec<_> = drv
                .frame_meta()
                .entries
                .iter()
                .filter(|e| e.z_layer == curvebook_ui_egui::inspect::ZLayer::ModalDialog && e.clipped_rect.is_positive())
                .cloned()
                .collect();

            // 1 & 2: Resting stroke width <= stroke_thin_pt and no input-contrast borders on buttons/radios.
            for entry in &modal_entries {
                if !entry.enabled {
                    continue;
                }
                let role_lc = entry.role.to_ascii_lowercase();
                if matches!(role_lc.as_str(), "button" | "radio") {
                    let mut strokes = Vec::new();
                    for clipped in shapes {
                        collect_matching_rect_strokes(&clipped.shape, entry.clipped_rect, &mut strokes);
                    }
                    for st in strokes {
                        // Exclude genuine 2.0 pt focus rings (`tokens.focus_ring`).
                        if st.color == tokens.focus_ring && (st.width - tokens.metrics.stroke_focus_pt).abs() <= 0.1 {
                            continue;
                        }
                        if st.width > tokens.metrics.stroke_thin_pt + 0.05 {
                            violations.push(format!(
                                "[{mode:?}/{name}] V6.4/V6.7 over-thick stroke ({:.2} pt > {:.2} pt) on {} `{}` (`{}`)",
                                st.width, tokens.metrics.stroke_thin_pt, entry.role, entry.widget_id, entry.label
                            ));
                        }
                        if st.color == tokens.border || st.color == tokens.input_border {
                            violations.push(format!(
                                "[{mode:?}/{name}] V6.3 input-contrast border ({:?}) on resting {} `{}` (`{}`)",
                                st.color, entry.role, entry.widget_id, entry.label
                            ));
                        }
                    }
                }

                // 3: No Unicode bullet disclosures (V8.3).
                let is_disclosure = role_lc == "disclosure" || entry.value.as_ref().and_then(|v| v.get("expanded")).is_some();
                if is_disclosure {
                    let trimmed = entry.label.trim_start();
                    if trimmed.starts_with('▸') || trimmed.starts_with('▾') || trimmed.starts_with('►') || trimmed.starts_with('▼') {
                        violations
                            .push(format!("[{mode:?}/{name}] V8.3 Unicode bullet disclosure label on `{}`: `{}`", entry.widget_id, entry.label));
                    }
                }
            }

            // 4: No > 4-option text button clouds (V7.4): guard against >= 5 sibling horizontal toggle buttons
            // sharing a row or widget_id prefix inside the same modal body (excluding square visual swatch pickers).
            let body_toggle_buttons: Vec<_> = modal_entries
                .iter()
                .filter(|e| {
                    e.role.eq_ignore_ascii_case("button")
                        && !e.widget_id.starts_with("modal.")
                        && !e.widget_id.ends_with(".close")
                        && e.clipped_rect.width() > e.clipped_rect.height() + 4.0
                        && e.value.as_ref().is_some_and(|v| v.is_boolean() || v.get("selected").is_some())
                })
                .collect();
            let mut by_prefix: std::collections::BTreeMap<&str, Vec<_>> = std::collections::BTreeMap::new();
            for b in &body_toggle_buttons {
                if let Some((prefix, _)) = b.widget_id.rsplit_once('.') {
                    by_prefix.entry(prefix).or_default().push(b);
                }
            }
            for (prefix, group) in by_prefix {
                if group.len() >= 5 {
                    let mut rows: Vec<f32> = Vec::new();
                    for b in &group {
                        let cy = b.clipped_rect.center().y;
                        if !rows.iter().any(|&ry| (ry - cy).abs() <= 6.0) {
                            rows.push(cy);
                        }
                    }
                    let max_in_row =
                        rows.iter().map(|&ry| group.iter().filter(|b| (b.clipped_rect.center().y - ry).abs() <= 6.0).count()).max().unwrap_or(0);
                    if max_in_row >= 5 || rows.len() >= 2 && group.len() >= 5 && group.iter().any(|b| b.clipped_rect.width() < 160.0) {
                        violations.push(format!(
                            "[{mode:?}/{name}] V7.4 >4-option button cloud `{prefix}.*` ({} buttons, max {} in a row)",
                            group.len(),
                            max_in_row
                        ));
                    }
                }
            }
        }
    }

    if !violations.is_empty() {
        return Err(format!("modal button-chrome violations ({}):\n{}", violations.len(), violations.join("\n")));
    }
    Ok(())
}

fn audit_modal_accesskit_and_inspect(app: &UiApp, drv: &EguiHumanPathDriver<'_, ShellTestState>, label: &str) -> TestRes {
    let snap = curvebook_ui_egui::egui_shell::inspect_bridge::inspect_live_egui_snapshot(
        app,
        ViewportMetrics::new(1280.0, 800.0, 1.0),
        Some("dialog"),
        false,
    );
    let dlg = snap.dialog.as_ref().ok_or_else(|| format!("{label}: missing dialog in ui.inspect"))?;
    if dlg.controls.is_empty() && dlg.buttons.is_empty() {
        return Err(format!("{label}: ui.inspect dialog exposed zero controls/buttons"));
    }
    for node in dlg.tabs.iter().chain(dlg.controls.iter()).chain(dlg.buttons.iter()) {
        if node.role.trim().is_empty() || node.label.trim().is_empty() {
            return Err(format!("{label}: `{}` missing role or label ({:?}/{:?})", node.widget_id, node.role, node.label));
        }
        let is_interactive = !matches!(node.role.as_str(), "status" | "label" | "alert" | "heading" | "text" | "group" | "separator");
        if is_interactive && !node.enabled {
            let reason = node.disabled_reason.as_deref().map(str::trim).unwrap_or("");
            if reason.is_empty() || reason == "unavailable" {
                return Err(format!("{label}: disabled `{}` ({}) lacks disabled_reason", node.widget_id, node.role));
            }
        }
    }
    let tree = drv.accesskit_tree().ok_or_else(|| format!("{label}: missing AccessKit tree"))?;
    for entry in drv.frame_meta().entries.iter().filter(|e| e.z_layer == ZLayer::ModalDialog && e.clipped_rect.is_positive()) {
        let Some((_, ak_node)) = tree.nodes.iter().find(|(id, _)| *id == entry.accesskit_id) else {
            continue;
        };
        if !entry.enabled && matches!(entry.role.as_str(), "button" | "radio" | "checkbox" | "combobox" | "spinbutton") {
            let desc = ak_node.description().unwrap_or("").trim();
            if desc.is_empty() {
                return Err(format!("{label}: disabled `{}` missing AccessKit description", entry.widget_id));
            }
        }
    }
    Ok(())
}

fn maybe_write_modal_shot(app: &mut UiApp, mode: UiThemeMode, locale: &str, name: &str) -> TestRes {
    let Ok(dir) = std::env::var("CB_CHROME_SHOT_DIR") else {
        return Ok(());
    };
    let out_dir = PathBuf::from(dir);
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    app.theme = UiThemeSpec::for_mode(mode);
    app.locale = locale.to_owned();
    let target = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };
    let (png, w, h) = app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow).map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || png.is_empty() {
        return Err(format!("empty screenshot for {name}"));
    }
    let path = out_dir.join(format!("{name}.png"));
    std::fs::write(&path, &png).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(())
}

#[test]
fn export_figure_journal_width_dropdown_segmented_controls_and_accesskit() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let gs_id = SheetId::try_new("gs-xy").map_err(|e| e.to_string())?;

    for (tag, mode, locale) in [
        ("light_en", UiThemeMode::Light, "en"),
        ("dark_en", UiThemeMode::Dark, "en"),
        ("hc_en", UiThemeMode::HighContrast, "en"),
        ("light_de", UiThemeMode::Light, "de"),
    ] {
        let mut app = base.clone();
        app.theme = UiThemeSpec::for_mode(mode);
        app.locale = locale.to_owned();
        app.nav.gallery.open = true;
        app.nav.gallery.selected_ids = BTreeSet::from([gs_id.clone(), SheetId::new("ls-fig")]);
        app.canvas_dialogs.open_export_figure_for_doc(&doc, &gs_id);
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = crate::common::make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1280.0, 800.0, 1.0),
            tokens,
        );
        drv.click_widget_id("export.fmt.png")?;

        // Collapsed state AccessKit + optional screenshot.
        audit_modal_accesskit_and_inspect(&drv.state().app, &drv, &format!("export_collapsed_{tag}"))?;
        maybe_write_modal_shot(&mut drv.state_mut().app, mode, locale, &format!("export_figure_collapsed_{tag}"))?;

        // Verify 2-column rail alignment: Unit segmented track and Journal Width dropdown share
        // the exact same leading and trailing rail as Width / Height spinners (V4.11).
        let jw = drv.frame_meta().find_by_widget_id("export.journal_width").ok_or("missing export.journal_width")?.clone();
        let unit_px = drv.frame_meta().find_by_widget_id("export.unit.px").ok_or("missing export.unit.px")?.clone();
        let unit_in = drv.frame_meta().find_by_widget_id("export.unit.in").ok_or("missing export.unit.in")?.clone();
        let w_row = drv.frame_meta().find_by_widget_id("export.width").ok_or("missing export.width")?.clone();
        let seg_inset = Tokens::for_mode(mode).metrics.space_xxs;
        assert!(
            ((unit_px.unclipped_rect.left() - seg_inset) - jw.unclipped_rect.left()).abs() <= 1.5,
            "{tag}: Unit segmented left deviates from Journal Width dropdown rail"
        );
        assert!(
            ((unit_in.unclipped_rect.right() + seg_inset) - jw.unclipped_rect.right()).abs() <= 1.5,
            "{tag}: Unit segmented right deviates from Journal Width dropdown rail"
        );
        assert!(
            (w_row.unclipped_rect.right() - jw.unclipped_rect.right()).abs() <= 1.5,
            "{tag}: Width spinner right deviates from Journal Width dropdown rail"
        );
        assert!(!jw.ellipsized, "{tag}: Journal Width dropdown label must not ellipsize: `{}`", jw.label);

        // Scope segmented control toggles cleanly.
        drv.click_widget_id("export.scope.selected")?;
        drv.click_widget_id("export.scope.active")?;

        // Journal Width dropdown selects 85 / 114 / 174 mm and auto-displays matching preset label.
        for (item_wid, expected_mm, key) in [
            ("export.journal_width.85mm", 85.0_f64, "export.journal_width.single_85mm"),
            ("export.journal_width.114mm", 114.0_f64, "export.journal_width.one_half_114mm"),
            ("export.journal_width.174mm", 174.0_f64, "export.journal_width.double_174mm"),
        ] {
            drv.click_widget_id("export.journal_width")?;
            drv.click_widget_id(item_wid)?;
            let ef = &drv.state().app.canvas_dialogs.export_figure;
            let got_mm = (f64::from(ef.width_px) / f64::from(ef.dpi)) * 25.4;
            assert!((got_mm - expected_mm).abs() <= 0.5, "{tag}: {item_wid} expected ~{expected_mm} mm, got {got_mm:.2}");
            let cur_jw = drv.frame_meta().find_by_widget_id("export.journal_width").ok_or("missing export.journal_width")?;
            assert_eq!(cur_jw.value.as_ref().and_then(Value::as_str), Some(tr(locale, key)), "{tag}: dropdown must display `{key}`");
            assert!(!cur_jw.ellipsized, "{tag}: `{key}` must not ellipsize in dropdown trigger");
        }

        // Unit segmented control switches cleanly (`px`, `mm`, `in`).
        drv.click_widget_id("export.unit.mm")?;
        assert_eq!(drv.state().app.canvas_dialogs.export_figure.unit, "mm");
        drv.click_widget_id("export.unit.in")?;
        assert_eq!(drv.state().app.canvas_dialogs.export_figure.unit, "in");
        drv.click_widget_id("export.unit.px")?;
        assert_eq!(drv.state().app.canvas_dialogs.export_figure.unit, "px");

        // TIFF compression segmented row renders and updates compression.
        drv.click_widget_id("export.fmt.tiff")?;
        drv.click_widget_id("export.fmt.tiff_lzw")?;
        assert_eq!(
            drv.state().app.canvas_dialogs.export_figure.format,
            curvebook_ui_egui::dialogs_canvas::ExportFigureFormat::Tiff(curvebook_render::TiffCompression::Lzw)
        );

        // Expand More options: verify Role::DisclosureTriangle, is_expanded, EMF radio, and Color Space segments.
        drv.click_widget_id("export.more_options_toggle")?;
        let more_entry = drv.frame_meta().find_by_widget_id("export.more_options_toggle").ok_or("missing disclosure")?;
        assert!(!more_entry.label.starts_with('▸') && !more_entry.label.starts_with('▾'), "{tag}: disclosure must not use Unicode bullet");
        let tree = drv.accesskit_tree().ok_or("missing AccessKit tree")?;
        let (_, more_ak) = tree.nodes.iter().find(|(id, _)| *id == more_entry.accesskit_id).ok_or("missing disclosure AK node")?;
        assert_eq!(more_ak.role(), egui::Role::DisclosureTriangle);
        assert_eq!(more_ak.is_expanded(), Some(true));

        let emf_entry = drv.frame_meta().find_by_widget_id("export.fmt.emf").ok_or("missing export.fmt.emf")?;
        assert_eq!(emf_entry.role, "radio", "{tag}: EMF must be a canonical radio");
        let (_, emf_ak) = tree.nodes.iter().find(|(id, _)| *id == emf_entry.accesskit_id).ok_or("missing EMF AK node")?;
        assert_eq!(emf_ak.role(), egui::Role::RadioButton);

        assert!(drv.frame_meta().find_by_widget_id("export.cs.srgb").is_some_and(|e| e.role == "radio"));
        assert!(drv.frame_meta().find_by_widget_id("export.cs.p3").is_some_and(|e| !e.enabled && e.disabled_reason.is_some()));

        audit_modal_accesskit_and_inspect(&drv.state().app, &drv, &format!("export_expanded_{tag}"))?;
        maybe_write_modal_shot(&mut drv.state_mut().app, mode, locale, &format!("export_figure_expanded_{tag}"))?;

        // PDF keeps Journal Width + Unit enabled for publication sizing (R38.42); EMF disables both.
        drv.click_widget_id("export.fmt.pdf")?;
        let jw_pdf = drv.frame_meta().find_by_widget_id("export.journal_width").ok_or("missing export.journal_width on PDF")?;
        assert!(jw_pdf.enabled, "{tag}: Journal Width must stay enabled on PDF for publication sizing (R38.42)");
        drv.click_widget_id("export.fmt.emf")?;
        let jw_vec = drv.frame_meta().find_by_widget_id("export.journal_width").ok_or("missing export.journal_width on EMF")?;
        assert!(!jw_vec.enabled && jw_vec.disabled_reason.is_some(), "{tag}: Journal Width must disable on EMF with reason");
        let unit_vec = drv.frame_meta().find_by_widget_id("export.unit.px").ok_or("missing export.unit.px on EMF")?;
        assert!(!unit_vec.enabled && unit_vec.disabled_reason.is_some(), "{tag}: Unit must disable on EMF with reason");
    }
    Ok(())
}

#[test]
fn page_layout_composer_dropdown_segmented_stepper_and_accesskit() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let doc = base.document().clone();
    let ls_id = SheetId::try_new("ls-fig").map_err(|e| e.to_string())?;

    for (tag, mode, locale) in [
        ("light_en", UiThemeMode::Light, "en"),
        ("dark_en", UiThemeMode::Dark, "en"),
        ("hc_en", UiThemeMode::HighContrast, "en"),
        ("light_de", UiThemeMode::Light, "de"),
    ] {
        let mut app = base.clone();
        app.theme = UiThemeSpec::for_mode(mode);
        app.locale = locale.to_owned();
        assert!(app.canvas_dialogs.open_page_layout_composer(&doc, &ls_id));
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = crate::common::make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1280.0, 800.0, 1.0),
            tokens,
        );

        audit_modal_accesskit_and_inspect(&drv.state().app, &drv, &format!("page_layout_{tag}"))?;
        maybe_write_modal_shot(&mut drv.state_mut().app, mode, locale, &format!("page_layout_composer_{tag}"))?;

        // 1. Journal Width Preset dropdown replaces the 5-pill cloud and updates preset cleanly.
        let preset_dd = drv.frame_meta().find_by_widget_id("layout.journal_width_preset").ok_or("missing layout.journal_width_preset")?;
        assert_eq!(preset_dd.role, "combobox");
        assert!(!preset_dd.ellipsized, "{tag}: layout preset dropdown must not ellipsize");
        for (item_wid, expected_preset) in [
            ("layout.journal_width_preset.SingleColumn85Mm", JournalWidthPreset::SingleColumn85Mm),
            ("layout.journal_width_preset.OneAndHalfColumn120Mm", JournalWidthPreset::OneAndHalfColumn120Mm),
            ("layout.journal_width_preset.A4Landscape", JournalWidthPreset::A4Landscape),
            ("layout.journal_width_preset.DoubleColumn174Mm", JournalWidthPreset::DoubleColumn174Mm),
        ] {
            drv.click_widget_id("layout.journal_width_preset")?;
            drv.click_widget_id(item_wid)?;
            assert_eq!(drv.state().app.canvas_dialogs.page_layout.preset, expected_preset, "{tag}: preset `{item_wid}`");
        }

        // 2. Unified steppers (`layout.rows.{dec,val,inc}`, `layout.cols.{dec,val,inc}`) step cleanly.
        let r0 = drv.state().app.canvas_dialogs.page_layout.rows;
        drv.click_widget_id("layout.rows.inc")?;
        assert_eq!(drv.state().app.canvas_dialogs.page_layout.rows, (r0 + 1).min(6));
        drv.click_widget_id("layout.rows.dec")?;
        assert_eq!(drv.state().app.canvas_dialogs.page_layout.rows, r0);

        let c0 = drv.state().app.canvas_dialogs.page_layout.cols;
        drv.click_widget_id("layout.cols.inc")?;
        assert_eq!(drv.state().app.canvas_dialogs.page_layout.cols, (c0 + 1).min(6));
        drv.click_widget_id("layout.cols.dec")?;
        assert_eq!(drv.state().app.canvas_dialogs.page_layout.cols, c0);

        // 3. Panel Badges segmented control updates `panel_badges`.
        drv.click_widget_id("layout.badge.LowerCaseLetters")?;
        assert_eq!(drv.state().app.canvas_dialogs.page_layout.panel_badges, curvebook_doc::PanelBadgeStyle::LowerCaseLetters);
        drv.click_widget_id("layout.badge.None")?;
        assert_eq!(drv.state().app.canvas_dialogs.page_layout.panel_badges, curvebook_doc::PanelBadgeStyle::None);
        drv.click_widget_id("layout.badge.UpperCaseLetters")?;
        assert_eq!(drv.state().app.canvas_dialogs.page_layout.panel_badges, curvebook_doc::PanelBadgeStyle::UpperCaseLetters);

        // 4. Add Callout button is disabled with reason until text is entered.
        let add_btn = drv.frame_meta().find_by_widget_id("layout.add_callout").ok_or("missing layout.add_callout")?;
        assert!(!add_btn.enabled && add_btn.disabled_reason.is_some());
    }
    Ok(())
}

#[test]
fn page_layout_dialog_names_the_page_size_it_will_keep() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let ls_id = SheetId::try_new("ls-fig").map_err(|e| e.to_string())?;
    for (width, height, unit, expected) in [
        (183.0, 125.0, "mm", "Double column (183 mm)"),
        (89.0, 89.0, "mm", "Single column (89 mm)"),
        (8.5, 11.0, "in", "US Letter Portrait"),
        (29.7, 21.0, "cm", "A4 Landscape"),
        (123.0, 97.5, "mm", "Custom (123 × 97.5 mm)"),
    ] {
        let mut app = base.clone();
        app.execute_command("layout.setSpec", serde_json::json!({ "sheet_id": "ls-fig", "width": width, "height": height, "unit": unit }))
            .map_err(|e| e.to_string())?;
        let before = app.document().clone();
        assert!(app.canvas_dialogs.open_page_layout_composer(&before, &ls_id));
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = crate::common::make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1280.0, 800.0, 1.0),
            tokens,
        );
        let entry = drv.frame_meta().find_by_widget_id("layout.journal_width_preset").ok_or("missing layout.journal_width_preset")?;
        assert_eq!(entry.value, Some(serde_json::json!(expected)));
        assert!(!entry.ellipsized, "{expected}");
        drv.click_widget_id("modal.ok")?;
        let app = &drv.state().app;
        assert_eq!(app.document().layout_sheet(&ls_id).map(|l| &l.spec), before.layout_sheet(&ls_id).map(|l| &l.spec), "{expected}");
    }
    Ok(())
}

#[test]
fn export_figure_pdf_dims_disabled_journal_width_dropdown() -> TestRes {
    fn collect_text_colors_in_rect(shape: &Shape, rect: Rect, out: &mut Vec<egui::Color32>) {
        match shape {
            Shape::Text(t) => {
                if rect.expand(1.0).contains(t.visual_bounding_rect().center()) {
                    for sec in &t.galley.job.sections {
                        let col = if sec.format.color == egui::Color32::PLACEHOLDER { t.fallback_color } else { sec.format.color };
                        out.push(col);
                    }
                }
            }
            Shape::Vec(children) => {
                for child in children {
                    collect_text_colors_in_rect(child, rect, out);
                }
            }
            _ => {}
        }
    }

    let base = ShellFixture::rich_workspace_app();
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let mut app = base.clone();
        app.theme = UiThemeSpec::for_mode(mode);
        app.execute_command("sheet.select", json!({ "sheet_id": "gs-xy" })).map_err(|e| e.to_string())?;
        curvebook_ui_egui::dispatch_ui_command(&mut app, "ui.export.figure.open", &json!({ "sheet_id": "gs-xy" }))?;
        let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
        let mut drv = crate::common::make_shell_driver_with_state(
            ShellTestState::new(app).with_commit_all().with_merge_passes(),
            ViewportMetrics::new(1440.0, 900.0, 1.0),
            tokens,
        );

        drv.click_widget_id("export.more_options_toggle")?;
        drv.click_widget_id("export.fmt.emf")?;
        let jw = drv.frame_meta().find_by_widget_id("export.journal_width").ok_or("missing export.journal_width")?;
        assert!(!jw.enabled, "{mode:?}: export.journal_width must be disabled for EMF");
        assert!(jw.disabled_reason.is_some(), "{mode:?}: disabled export.journal_width must expose disabled_reason");

        let mut colors = Vec::new();
        for cs in drv.clipped_shapes() {
            collect_text_colors_in_rect(&cs.shape, jw.clipped_rect, &mut colors);
        }
        assert!(!colors.is_empty(), "{mode:?}: expected painted text inside export.journal_width");
        assert!(
            colors.iter().all(|&c| c == tokens.text_disabled),
            "{mode:?}: disabled export.journal_width must paint in text_disabled ({:?}), got {:?}",
            tokens.text_disabled,
            colors
        );
    }
    Ok(())
}
