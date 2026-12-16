use super::*;
use crate::theme::UiThemeMode;
use egui::{Id, Key, Modifiers};

fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
    fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::Shape::Vec(v) => {
                for s in v {
                    walk(s, out);
                }
            }
            _ => {}
        }
    }
    for cs in shapes {
        walk(&cs.shape, out);
    }
}

#[test]
fn da_05_01_disabled_styled_button_and_choice_row_show_standard_tooltip_with_hover_sense() {
    let ctx = egui::Context::default();
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let mut btn_rect = Rect::NOTHING;
    let mut row_rect = Rect::NOTHING;
    let mut btn_sense = Sense::click();
    let mut btn_clicked = false;
    let mut row_clicked = false;

    let run_frame = |pointer: Option<Pos2>,
                     time: f64,
                     btn_rect: &mut Rect,
                     row_rect: &mut Rect,
                     btn_sense: &mut Sense,
                     btn_clicked: &mut bool,
                     row_clicked: &mut bool| {
        let mut raw =
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))), time: Some(time), ..Default::default() };
        if let Some(p) = pointer {
            raw.events.push(egui::Event::PointerMoved(p));
        }
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut meta = FrameInspectMeta::new();
                let (resp, clicked) = secondary_button(
                    ui,
                    &tokens,
                    Some(&mut meta),
                    ButtonSpec {
                        widget_id: "test.disabled_btn",
                        width: ButtonWidth::Fixed(120.0),
                        height: 24.0,
                        font_size: 12.0,
                        radius: Some(4),
                        enabled: false,
                        disabled_reason: Some("Frozen datasheet cannot be modified"),
                        z_layer: ZLayer::ModalDialog,
                        ..ButtonSpec::new("Run Analysis")
                    },
                );
                let resp = resp.expect("styled_button response");
                *btn_rect = resp.rect;
                *btn_sense = resp.sense;
                *btn_clicked = clicked;

                *row_clicked = choice_row(
                    ui,
                    &tokens,
                    &mut meta,
                    ChoiceRowSpec {
                        widget_id: "test.disabled_choice",
                        label: "One-sided test",
                        checked: false,
                        is_radio: true,
                        enabled: false,
                        disabled_reason: Some("Requires two-group comparison"),
                        font_size: 12.0,
                        row_height: 22.0,
                        z_layer: ZLayer::ModalDialog,
                        value: json!(false),
                        tooltip_mode: TooltipMode::Standard,
                    },
                );
                if let Some(entry) = meta.find_by_widget_id("test.disabled_choice") {
                    *row_rect = entry.clipped_rect;
                }
            });
        });
        out.textures_delta.clear();
        out
    };

    // Frame 0: lay out widgets.
    let _ = run_frame(None, 0.0, &mut btn_rect, &mut row_rect, &mut btn_sense, &mut btn_clicked, &mut row_clicked);
    assert_eq!(btn_sense, Sense::hover(), "disabled styled_button must use Sense::hover()");
    assert!(!btn_clicked && !row_clicked);

    // Hover disabled styled_button: move pointer, then dwell without moving past tooltip_delay.
    let _ = run_frame(Some(btn_rect.center()), 0.1, &mut btn_rect, &mut row_rect, &mut btn_sense, &mut btn_clicked, &mut row_clicked);
    let _ = run_frame(None, 1.5, &mut btn_rect, &mut row_rect, &mut btn_sense, &mut btn_clicked, &mut row_clicked);
    let out_btn = run_frame(None, 1.55, &mut btn_rect, &mut row_rect, &mut btn_sense, &mut btn_clicked, &mut row_clicked);
    let mut texts_btn = Vec::new();
    collect_shape_texts(&out_btn.shapes, &mut texts_btn);
    assert!(
        texts_btn.iter().any(|t| t.contains("Frozen datasheet cannot be modified")),
        "disabled styled_button must render TooltipMode::Standard tooltip, got {texts_btn:?}"
    );

    // Hover disabled choice_row: move pointer, then dwell without moving past tooltip_delay.
    let _ = run_frame(Some(row_rect.center()), 2.0, &mut btn_rect, &mut row_rect, &mut btn_sense, &mut btn_clicked, &mut row_clicked);
    let _ = run_frame(None, 3.5, &mut btn_rect, &mut row_rect, &mut btn_sense, &mut btn_clicked, &mut row_clicked);
    let out_row = run_frame(None, 3.55, &mut btn_rect, &mut row_rect, &mut btn_sense, &mut btn_clicked, &mut row_clicked);
    let mut texts_row = Vec::new();
    collect_shape_texts(&out_row.shapes, &mut texts_row);
    assert!(
        texts_row.iter().any(|t| t.contains("Requires two-group comparison")),
        "disabled choice_row must render TooltipMode::Standard tooltip, got {texts_row:?}"
    );
}

#[test]
fn da_05_07_fit_text_respects_narrow_max_w_below_min_w() {
    let ctx = egui::Context::default();
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let mut narrow_w = 0.0_f32;
    let mut tiny_w = 0.0_f32;

    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let mut meta = FrameInspectMeta::new();
            let (r1, _) = secondary_button(
                ui,
                &tokens,
                Some(&mut meta),
                ButtonSpec {
                    widget_id: "test.fit_narrow",
                    width: ButtonWidth::FitText { min_w: 96.0, max_w: 44.0, pad_x: 16.0 },
                    height: 24.0,
                    font_size: 12.0,
                    radius: Some(4),
                    z_layer: ZLayer::ModalDialog,
                    ..ButtonSpec::new("Very Long Action Button Label")
                },
            );
            narrow_w = r1.expect("r1").rect.width();

            let (r2, _) = secondary_button(
                ui,
                &tokens,
                Some(&mut meta),
                ButtonSpec {
                    widget_id: "test.fit_tiny",
                    width: ButtonWidth::FitText { min_w: 66.0, max_w: 4.0, pad_x: 16.0 },
                    height: 24.0,
                    font_size: 12.0,
                    radius: Some(4),
                    z_layer: ZLayer::ModalDialog,
                    ..ButtonSpec::new("OK")
                },
            );
            tiny_w = r2.expect("r2").rect.width();
        });
    });
    out.textures_delta.clear();

    assert!(narrow_w <= 44.0 + 1e-3, "FitText must clamp to max_w (44.0) even when min_w (96.0) is larger; got {narrow_w}");
    assert!((tiny_w - 12.0).abs() <= 1e-3, "FitText with max_w < 12.0 must guard to 12.0 without panicking; got {tiny_w}");
}

#[test]
fn r20_16_action_menu_popup_measures_right_aligns_flips_scrolls_and_is_two_frame_stable() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let vp = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 420.0));

    // 1. Right-half trigger right-aligns, measures icon + shortcut columns, and is 2-frame stable.
    let right_trigger = Rect::from_min_size(Pos2::new(560.0, 12.0), Vec2::new(64.0, 24.0));
    let mut rects = Vec::new();
    let mut has_menu_role = false;
    let mut item_widths = Vec::new();
    for frame in 0..2 {
        let raw = egui::RawInput { screen_rect: Some(vp), time: Some(f64::from(frame) * 0.016), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let mut meta = FrameInspectMeta::new();
            meta.begin_pass(ui.ctx());
            let entries = [
                ActionMenuEntry::Item(
                    ActionMenuItem::button_item("test.split.a", "Single Pane (Off)")
                        .icon(Some(ActionMenuIcon::Check(true)))
                        .shortcut(Some("Cmd+\\"))
                        .selected(true),
                ),
                ActionMenuEntry::Separator,
                ActionMenuEntry::Item(ActionMenuItem::button_item("test.split.b", "Data + Graph").icon(Some(ActionMenuIcon::Check(false)))),
            ];
            let res = action_menu_popup(
                ui.ctx(),
                &tokens,
                Some(&mut meta),
                ActionMenuSpec::dropdown(
                    egui::Id::unique("test_right_menu"),
                    "popup.test.right",
                    "Test Right Menu",
                    ActionMenuAnchor::Trigger(right_trigger),
                ),
                &entries,
            );
            rects.push(res.popup_rect);
            has_menu_role = meta.find_by_widget_id("popup.test.right").is_some_and(|e| e.role == "menu" && e.z_layer == ZLayer::DropdownMenu);
            item_widths = meta.entries.iter().filter(|e| e.role == "button").map(|e| e.unclipped_rect.width()).collect();
        });
        out.textures_delta.clear();
    }
    assert!(has_menu_role, "action_menu_popup must always register a role=\"menu\" container node");
    assert_eq!(rects.len(), 2);
    let (r1, r2) = (rects[0], rects[1]);
    assert!((r1.min.x - r2.min.x).abs() <= 0.5 && (r1.max.x - r2.max.x).abs() <= 0.5, "width drifted: {r1:?} vs {r2:?}");
    assert!((r1.min.y - r2.min.y).abs() <= 0.5 && (r1.max.y - r2.max.y).abs() <= 0.5, "height drifted: {r1:?} vs {r2:?}");
    assert!(r1.right() <= right_trigger.right() + 2.0 && r1.left() < right_trigger.left(), "right-half trigger must right-align: {r1:?}");
    assert!((r1.top() - right_trigger.bottom() - 4.0).abs() <= 1.5, "must open 4pt below trigger: {r1:?}");
    assert_eq!(item_widths.len(), 2);
    assert!((item_widths[0] - item_widths[1]).abs() <= 0.5, "rows must share equal width: {item_widths:?}");

    // 2. Bottom-edge trigger flips above anchor.top() - 4.0.
    let bottom_trigger = Rect::from_min_size(Pos2::new(20.0, 390.0), Vec2::new(90.0, 24.0));
    let mut flipped_rect = Rect::NOTHING;
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(vp), ..Default::default() }, |ui| {
        let mut meta = FrameInspectMeta::new();
        meta.begin_pass(ui.ctx());
        let entries = [
            ActionMenuEntry::Item(ActionMenuItem::menu_item("test.b.0", "50%")),
            ActionMenuEntry::Item(ActionMenuItem::menu_item("test.b.1", "100%")),
            ActionMenuEntry::Item(ActionMenuItem::menu_item("test.b.2", "Fit")),
        ];
        let res = action_menu_popup(
            ui.ctx(),
            &tokens,
            Some(&mut meta),
            ActionMenuSpec::dropdown(egui::Id::unique("test_flip_menu"), "popup.test.flip", "Zoom", ActionMenuAnchor::Trigger(bottom_trigger)),
            &entries,
        );
        flipped_rect = res.popup_rect;
    });
    out.textures_delta.clear();
    assert!(flipped_rect.bottom() <= bottom_trigger.top() - 3.0, "near bottom edge must flip above trigger: {flipped_rect:?}");
    assert!(flipped_rect.width() <= 180.0, "short menu must remain compact: {flipped_rect:?}");

    // 3. Tall context menu enables scroll and stays clamped within viewport_rect.shrink(4.0).
    let labels: Vec<String> = (0..30).map(|i| format!("Long Context Menu Entry {i}")).collect();
    let wids: Vec<String> = (0..30).map(|i| format!("test.tall.{i}")).collect();
    let mut tall_rect = Rect::NOTHING;
    let mut out_tall = ctx.run_ui(egui::RawInput { screen_rect: Some(vp), ..Default::default() }, |ui| {
        let mut meta = FrameInspectMeta::new();
        meta.begin_pass(ui.ctx());
        let entries: Vec<ActionMenuEntry<'_>> =
            labels.iter().zip(wids.iter()).map(|(l, w)| ActionMenuEntry::Item(ActionMenuItem::menu_item(w, l))).collect();
        let res = action_menu_popup(
            ui.ctx(),
            &tokens,
            Some(&mut meta),
            ActionMenuSpec::context(egui::Id::unique("test_tall_ctx"), "popup.test.tall", "Tall Menu", Pos2::new(620.0, 400.0)),
            &entries,
        );
        tall_rect = res.popup_rect;
    });
    out_tall.textures_delta.clear();
    assert!(vp.shrink(3.0).contains_rect(tall_rect), "tall context menu must stay inside viewport.shrink(4): {tall_rect:?}");
}

#[test]
fn r20_21_show_tooltip_bands_450ms_delay_immediate_dismiss_and_no_echo_invariant() {
    assert!(is_echo_tooltip("Cancel", false, &TooltipSpec::new("Cancel")));
    assert!(is_echo_tooltip("OK", false, &TooltipSpec::new("OK").with_summary("OK")));
    assert!(!is_echo_tooltip("Very Long Sheet Name", true, &TooltipSpec::new("Very Long Sheet Name")));
    assert!(!is_echo_tooltip("Undo", false, &TooltipSpec::new("Undo").with_shortcut("⌘Z").with_summary("Revert last edit")));

    let ctx = Context::default();
    let tokens = Tokens::for_mode(UiThemeMode::Dark);
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    assert!((ctx.global_style().interaction.tooltip_delay - 0.28).abs() <= f32::EPSILON);

    let run_pass = |events: Vec<egui::Event>, time: f64| -> (Vec<String>, Rect, Rect) {
        let mut b_rect = Rect::NOTHING;
        let mut e_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 320.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut meta = FrameInspectMeta::new();
                    meta.begin_pass(ui.ctx());
                    let (r_cmd, _) = secondary_button(
                        ui,
                        &tokens,
                        Some(&mut meta),
                        ButtonSpec {
                            widget_id: "test.cmd",
                            command_id: Some("ui.analyze.open"),
                            width: ButtonWidth::Fixed(100.0),
                            height: 26.0,
                            font_size: 12.0,
                            radius: Some(4),
                            enabled: false,
                            disabled_reason: Some("Create a Data table first"),
                            z_layer: ZLayer::Workspace,
                            tooltip_override: Some(
                                TooltipSpec::new("Analyze")
                                    .with_shortcut("⌘⇧A")
                                    .with_summary("Run statistical fit or test")
                                    .with_disabled_reason("Create a Data table first"),
                            ),
                            ..ButtonSpec::new("Analyze")
                        },
                    );
                    b_rect = r_cmd.expect("cmd btn").rect;

                    let cancel_resp = ui.button("Cancel");
                    let cancel_resp = show_tooltip_for_control(&cancel_resp, &tokens, "Cancel", false, TooltipSpec::new("Cancel"));
                    e_rect = cancel_resp.rect;
                });
            },
        );
        out.textures_delta.clear();
        let mut texts = Vec::new();
        collect_shape_texts(&out.shapes, &mut texts);
        (texts, b_rect, e_rect)
    };

    let (_, btn_rect, echo_rect) = run_pass(Vec::new(), 0.0);
    // Move over Analyze and wait 0.20s (< 450 ms delay): must NOT open yet.
    let _ = run_pass(vec![egui::Event::PointerMoved(btn_rect.center())], 1.0);
    let (early, _, _) = run_pass(Vec::new(), 1.20);
    assert!(!early.iter().any(|t| t.contains("Run statistical fit")), "tooltip opened before 450ms: {early:?}");

    // Dwell >= 0.45s + settle pass: disabled reason replaces summary on disabled controls (`R29.8`).
    let _ = run_pass(Vec::new(), 1.50);
    let (open, _, _) = run_pass(Vec::new(), 1.55);
    assert!(open.iter().any(|t| t.contains("⌘⇧A")), "missing shortcut pill: {open:?}");
    assert!(!open.iter().any(|t| t.contains("Run statistical fit")), "disabled reason must replace summary: {open:?}");
    assert!(open.iter().any(|t| t.contains("Create a Data table first")), "missing disabled footer: {open:?}");

    // Immediate dismissal on scroll wheel, pointer press, or drag.
    let (on_scroll, _, _) = run_pass(
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -24.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }],
        1.57,
    );
    assert!(!on_scroll.iter().any(|t| t.contains("Create a Data table first")), "tooltip must dismiss on scroll: {on_scroll:?}");

    // Let smooth_scroll_delta decay naturally across a few short frames, then re-hover cleanly.
    for step in 1..=6 {
        let _ = run_pass(Vec::new(), 1.57 + (step as f64) * 0.05);
    }
    let _ = run_pass(vec![egui::Event::PointerMoved(echo_rect.center())], 1.9);
    let _ = run_pass(vec![egui::Event::PointerMoved(btn_rect.center())], 2.0);
    let _ = run_pass(Vec::new(), 2.50);
    let (reopened, _, _) = run_pass(Vec::new(), 2.55);
    assert!(reopened.iter().any(|t| t.contains("Create a Data table first")));
    let (on_press, _, _) = run_pass(
        vec![egui::Event::PointerButton {
            pos: btn_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
        2.57,
    );
    assert!(!on_press.iter().any(|t| t.contains("Create a Data table first")), "tooltip must dismiss immediately on press: {on_press:?}");
    let _ = run_pass(
        vec![egui::Event::PointerButton {
            pos: btn_rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
        2.60,
    );

    // Hover unclipped self-explanatory "Cancel" Past 450ms -> must NOT emit redundant echo popup.
    let _ = run_pass(vec![egui::Event::PointerMoved(echo_rect.center())], 3.0);
    let _ = run_pass(Vec::new(), 3.55);
    let (cancel_hover, _, _) = run_pass(Vec::new(), 3.60);
    let cancel_count = cancel_hover.iter().filter(|t| t.trim() == "Cancel").count();
    assert_eq!(cancel_count, 1, "expected only button text 'Cancel' with zero echo tooltip: {cancel_hover:?}");
}

#[test]
fn r20_14_link_button_uses_text_link_pointing_hand_hover_underline_min_24pt_and_link_role() {
    fn has_underline_stroke(shapes: &[egui::epaint::ClippedShape], link_color: Color32) -> bool {
        fn walk(shape: &egui::Shape, link_color: Color32) -> bool {
            match shape {
                egui::Shape::LineSegment { stroke, .. } => stroke.color == link_color && (stroke.width - 1.0).abs() <= 0.1,
                egui::Shape::Path(p) => p.stroke.color == egui::epaint::ColorMode::Solid(link_color),
                egui::Shape::Vec(v) => v.iter().any(|s| walk(s, link_color)),
                _ => false,
            }
        }
        shapes.iter().any(|cs| walk(&cs.shape, link_color))
    }

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let run_pass = |events: Vec<egui::Event>, time: f64, enabled: bool| -> (egui::FullOutput, FrameInspectMeta, Rect) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 240.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::new();
        let mut link_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let resp = link_button(
                    ui,
                    &tokens,
                    &mut meta,
                    LinkButtonSpec {
                        enabled,
                        disabled_reason: (!enabled).then_some("Read-only"),
                        ..LinkButtonSpec::new("test.link", "Open Documentation", ZLayer::Workspace)
                    },
                );
                link_rect = resp.rect;
            });
        });
        out.textures_delta.clear();
        (out, meta, link_rect)
    };

    let (rest_out, rest_meta, rect) = run_pass(Vec::new(), 0.0, true);
    assert!(rect.height() >= 24.0, "link_button height must be >= 24 pt (WCAG 2.5.8), got {}", rect.height());
    let meta_entry = rest_meta.find_by_widget_id("test.link").expect("meta entry");
    assert_eq!(meta_entry.role, "link");
    assert!(!has_underline_stroke(&rest_out.shapes, tokens.text_link), "link should not underline at rest");
    let ak_has_link = rest_out.platform_output.accesskit_update.as_ref().is_some_and(|upd| upd.nodes.iter().any(|(_, n)| n.role() == Role::Link));
    assert!(ak_has_link, "AccessKit tree must expose Role::Link for link_button");

    let (hover_out, _, _) = run_pass(vec![egui::Event::PointerMoved(rect.center())], 0.1, true);
    assert_eq!(hover_out.platform_output.cursor_icon, egui::CursorIcon::PointingHand);
    assert!(has_underline_stroke(&hover_out.shapes, tokens.text_link), "hovered link must draw 1 pt underline in tokens.text_link");

    let (dis_out, _, _) = run_pass(vec![egui::Event::PointerMoved(rect.center())], 0.2, false);
    assert_ne!(dis_out.platform_output.cursor_icon, egui::CursorIcon::PointingHand);
    assert!(!has_underline_stroke(&dis_out.shapes, tokens.text_link));
}

#[test]
fn centered_singleline_text_y_aligns_fixed_cap_height_across_sibling_labels() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(120.0, 24.0));
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let font = FontId::proportional(tokens.metrics.font_ui_body_pt);
        let (h_galley, _) = elided_galley(ui.painter(), "H", font.clone(), tokens.text_primary, 120.0, false);
        let h_y = centered_singleline_text_y(ui.painter(), rect, &h_galley);
        let tol = 0.5 / ui.painter().pixels_per_point() + 1e-4;
        assert!((h_y + h_galley.mesh_bounds.center().y - rect.center().y).abs() <= tol);
        for label in ["Both", "Upper", "Lower", "Apply Style From", "SD", "Okabe-Ito", "px", "mm", "in"] {
            let (galley, _) = elided_galley(ui.painter(), label, font.clone(), tokens.text_primary, 120.0, false);
            let y = centered_singleline_text_y(ui.painter(), rect, &galley);
            assert!((y - h_y).abs() < 0.01, "label `{label}` text_y {y} drifted from `H` {h_y}");
        }
    })
    .drop_without_applying_deltas();
}

#[test]
fn r10_60_pr4a_segmented_control_pick_one_is_noop_when_already_selected() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let opts = [
        SegmentedOption { widget_id: "seg.a", label: "Linear", tooltip: None, value: None, disabled_reason: None },
        SegmentedOption { widget_id: "seg.b", label: "Log10", tooltip: None, value: None, disabled_reason: None },
    ];

    let run_frame = |events: Vec<egui::Event>, time: f64| -> (Option<usize>, FrameInspectMeta) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
            events,
            time: Some(time),
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::new();
        let mut chosen = None;
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                chosen = segmented_control(ui, &tokens, &mut meta, &opts, 0, true, ZLayer::Workspace);
            });
        });
        out.textures_delta.clear();
        (chosen, meta)
    };

    let (_, meta) = run_frame(Vec::new(), 0.0);
    let seg_a = meta.find_by_widget_id("seg.a").expect("seg.a recorded").clipped_rect;
    let seg_b = meta.find_by_widget_id("seg.b").expect("seg.b recorded").clipped_rect;
    let p_a = seg_a.center();
    let p_b = seg_b.center();

    // Clicking already-selected option 0 must be a no-op (C5).
    let _ = run_frame(
        vec![
            egui::Event::PointerMoved(p_a),
            egui::Event::PointerButton { pos: p_a, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        ],
        0.1,
    );
    let (chosen_same, _) = run_frame(
        vec![
            egui::Event::PointerMoved(p_a),
            egui::Event::PointerButton { pos: p_a, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
        0.2,
    );
    assert_eq!(chosen_same, None, "clicking already-selected segment must report no click (C5)");

    // Clicking unselected option 1 must return Some(1).
    let _ = run_frame(
        vec![
            egui::Event::PointerMoved(p_b),
            egui::Event::PointerButton { pos: p_b, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        ],
        0.3,
    );
    let (chosen_other, _) = run_frame(
        vec![
            egui::Event::PointerMoved(p_b),
            egui::Event::PointerButton { pos: p_b, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
        0.4,
    );
    assert_eq!(chosen_other, Some(1), "clicking unselected segment must return Some(1)");
}

#[test]
fn r10_60_pr4a_switch_row_and_tick_slider_and_settings_row_meet_target_sizes_and_interact() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let stops = [
        TickSliderStop { value: 80.0, label: "80%", widget_id: Some("test.pwr.80") },
        TickSliderStop { value: 90.0, label: "90%", widget_id: Some("test.pwr.90") },
    ];

    let run_frame = |events: Vec<egui::Event>, time: f64, checked: bool, slider_val: f64| -> (bool, Option<f64>, FrameInspectMeta) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 260.0))),
            events,
            time: Some(time),
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::new();
        let mut toggled = false;
        let mut next_slider = None;
        let val_txt = format!("{slider_val:.0}%");
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                settings_card(ui, &tokens, Some("Display"), |ui| {
                    toggled = switch_row(
                        ui,
                        &tokens,
                        &mut meta,
                        SwitchRowSpec {
                            widget_id: "test.switch",
                            label: "Show legend",
                            checked,
                            enabled: true,
                            disabled_reason: None,
                            tooltip: Some("Toggle legend visibility"),
                            font_size: tokens.metrics.font_ui_body_pt,
                            row_height: tokens.metrics.min_hit_target_pt,
                            z_layer: ZLayer::Workspace,
                            value: Value::Bool(checked),
                            tooltip_mode: TooltipMode::Standard,
                        },
                    );
                    settings_row_divider(ui, &tokens);
                    next_slider = tick_slider(
                        ui,
                        &tokens,
                        &mut meta,
                        &TickSliderSpec {
                            widget_id: "test.slider",
                            label: "Target Power",
                            value: slider_val,
                            min: 50.0,
                            max: 99.0,
                            step: 1.0,
                            value_text: &val_txt,
                            ticks: &stops,
                            width: None,
                            compact: false,
                            enabled: true,
                            disabled_reason: None,
                            tooltip: None,
                            z_layer: ZLayer::Workspace,
                        },
                    );
                });
            });
        });
        out.textures_delta.clear();
        (toggled, next_slider, meta)
    };

    let (_, _, meta) = run_frame(Vec::new(), 0.0, false, 80.0);
    let sw = meta.find_by_widget_id("test.switch").expect("switch recorded");
    let sl = meta.find_by_widget_id("test.slider").expect("slider recorded");
    let tick90 = meta.find_by_widget_id("test.pwr.90").expect("tick 90 recorded");
    assert!(sw.clipped_rect.height() >= 24.0, "switch row height must be >= 24 pt");
    assert!(sl.clipped_rect.height() >= 24.0, "slider height must be >= 24 pt");
    assert!(tick90.clipped_rect.height() >= 24.0, "tick stop height must be >= 24 pt");

    // Click switch -> toggles.
    let p_sw = sw.clipped_rect.center();
    let _ = run_frame(
        vec![
            egui::Event::PointerMoved(p_sw),
            egui::Event::PointerButton { pos: p_sw, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        ],
        0.1,
        false,
        80.0,
    );
    let (toggled, _, _) = run_frame(
        vec![
            egui::Event::PointerMoved(p_sw),
            egui::Event::PointerButton { pos: p_sw, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
        0.2,
        false,
        80.0,
    );
    assert!(toggled, "clicking switch_row must report toggle");

    // Click 90% tick -> jumps slider to 90.0.
    let p_90 = tick90.clipped_rect.center();
    let _ = run_frame(
        vec![
            egui::Event::PointerMoved(p_90),
            egui::Event::PointerButton { pos: p_90, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        ],
        0.3,
        true,
        80.0,
    );
    let (_, jumped, _) = run_frame(
        vec![
            egui::Event::PointerMoved(p_90),
            egui::Event::PointerButton { pos: p_90, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
        ],
        0.4,
        true,
        80.0,
    );
    assert_eq!(jumped, Some(90.0), "clicking 90% tick stop must jump slider to 90.0");
}

#[test]
fn status_badge_renders_all_tones_and_cues_across_themes() {
    let tones = [
        ("Neutral", StatusBadgeTone::Neutral, StatusBadgeCue::None),
        ("Error", StatusBadgeTone::Error, StatusBadgeCue::Icon(crate::egui_shell::icons::IconId::LinkBreak)),
        ("Warning", StatusBadgeTone::Warning, StatusBadgeCue::Icon(crate::egui_shell::icons::IconId::WarningTriangle)),
        ("Stale", StatusBadgeTone::Stale, StatusBadgeCue::Dot),
        ("Linked", StatusBadgeTone::Provenance, StatusBadgeCue::Dot),
        ("CAT", StatusBadgeTone::RoleCat, StatusBadgeCue::None),
    ];

    for mode in UiThemeMode::ALL {
        let tokens = Tokens::for_mode(mode);
        if matches!(mode, UiThemeMode::HighContrast) {
            assert_eq!(tokens.error_bg, tokens.surface_bg);
            assert_eq!(tokens.warning_bg, tokens.surface_bg);
            assert_eq!(tokens.stale_bg, tokens.surface_bg);
            assert_eq!(tokens.provenance_bg, tokens.surface_bg);
            assert_eq!(tokens.role_cat_bg, tokens.surface_bg);
        } else {
            assert_ne!(tokens.error_bg, tokens.surface_bg);
            assert_ne!(tokens.warning_bg, tokens.surface_bg);
            assert_ne!(tokens.stale_bg, tokens.surface_bg);
            assert_ne!(tokens.provenance_bg, tokens.surface_bg);
            assert_ne!(tokens.role_cat_bg, tokens.surface_bg);
        }

        let ctx = egui::Context::default();
        let raw =
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(640.0, 120.0))), ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (label, tone, cue) in tones {
                        let resp = status_badge(
                            ui,
                            &tokens,
                            StatusBadgeSpec::new(label, tone).with_cue(cue).with_dashed_border(tone == StatusBadgeTone::Error),
                        );
                        assert!(resp.rect.width() > 0.0 && resp.rect.height() >= 18.0);
                    }
                });
            });
        });
        let mut texts = Vec::new();
        collect_shape_texts(&output.shapes, &mut texts);
        output.textures_delta.clear();
        for (label, _, _) in tones {
            assert!(texts.iter().any(|t| t == label), "{mode:?}: missing status_badge text `{label}` in {texts:?}");
        }
    }
}

#[test]
fn button_family_roles_render_and_honor_control_stroke_invariants() {
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let tokens = Tokens::for_mode(mode);
        let is_hc = matches!(mode, UiThemeMode::HighContrast);
        // Resting strokes are hidden outside HighContrast; selected Toggle and Picker roles keep the
        // 1 pt accent outline across all themes (V2.3, V7.4).
        assert_eq!(
            control_stroke(&tokens, true, false, false),
            if is_hc { Stroke::new(tokens.metrics.stroke_thin_pt, tokens.button_border) } else { Stroke::NONE }
        );
        assert_eq!(
            control_stroke(&tokens, true, true, false),
            if is_hc { Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent) } else { Stroke::NONE }
        );
        assert_eq!(
            role_colors(&tokens, ButtonRole::Toggle, true, true, false, false, None).1,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent)
        );
        assert_eq!(
            role_colors(&tokens, ButtonRole::Picker, true, true, false, false, None).1,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent)
        );

        let ctx = egui::Context::default();
        tokens.apply_to_ctx(&ctx);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))), ..Default::default() };
        let mut output = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let mut meta = FrameInspectMeta::new();
                for (role_fn, wid, lbl, sel) in [
                    (
                        primary_button as fn(&mut Ui, &Tokens, Option<&mut FrameInspectMeta>, ButtonSpec<'_>) -> (Option<Response>, bool),
                        "r.primary",
                        "Run",
                        false,
                    ),
                    (ghost_button, "r.ghost", "Filter", false),
                    (secondary_button, "r.secondary", "Cancel", false),
                    (toggle_button, "r.toggle", "Residuals", true),
                    (picker_button, "r.picker", "Card", true),
                ] {
                    let (resp, _) = role_fn(ui, &tokens, Some(&mut meta), ButtonSpec::new(lbl).with_widget_id(wid).with_selected(sel));
                    assert!(resp.is_some(), "{mode:?} {wid} should render");
                    if let Some(r) = resp {
                        assert!(r.rect.width() > 0.0 && r.rect.height() >= 24.0, "{mode:?} {wid} rect={:?}", r.rect);
                    }
                }
                let eb = ui.add(egui_button(ui, "Quick", ButtonRole::Secondary, false));
                assert!(eb.rect.width() > 0.0);
                let ib = icon_button(ui, crate::egui_shell::icons::IconId::MagnifyingGlass, "Search", false, 28.0);
                assert!(ib.rect.width() >= 28.0);
                let _ = orientation_button(ui, true, true, "Landscape");
                let _ = layout_button(ui, &[(0, 0), (1, 0)], true, "2x1");
                let _ = segmented_control(
                    ui,
                    &tokens,
                    &mut meta,
                    &[SegmentedOption { widget_id: "s.a", label: "A", tooltip: None, value: None, disabled_reason: None }],
                    0,
                    true,
                    ZLayer::Workspace,
                );
                let _ = underline_tab_bar(
                    ui,
                    &tokens,
                    &mut meta,
                    &[UnderlineTabSpec { widget_id: "t.a", label: "Data", tooltip: None }],
                    0,
                    ZLayer::Workspace,
                );
                let _ = link_button(ui, &tokens, &mut meta, LinkButtonSpec::new("l.a", "Options", ZLayer::Workspace));
                let _ = switch_row(
                    ui,
                    &tokens,
                    &mut meta,
                    controls::SwitchRowSpec {
                        widget_id: "s.row",
                        label: "Auto-update",
                        checked: true,
                        enabled: true,
                        disabled_reason: None,
                        tooltip: None,
                        font_size: tokens.metrics.font_ui_body_pt,
                        row_height: tokens.metrics.min_hit_target_pt,
                        z_layer: ZLayer::Workspace,
                        value: json!(true),
                        tooltip_mode: TooltipMode::Standard,
                    },
                );
            });
        });
        output.textures_delta.clear();
    }
}

#[test]
fn v6_7_shared_painters_snap_lines_card_edges_and_focus_rings_to_physical_pixels() {
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let is_pixel_aligned = |coord: f32, ppp: f32| -> bool {
        let px = coord * ppp;
        (px - px.round()).abs() <= 1e-4
    };

    for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(ppp);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 200.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let p = ui.painter();
                assert!((p.pixels_per_point() - ppp).abs() <= 1e-5);
                let frac_rect = Rect::from_min_max(Pos2::new(10.37, 20.63), Pos2::new(140.41, 88.29));
                paint_card_surface(p, frac_rect, CornerRadius::same(tokens.metrics.radius_lg), &tokens, tokens.elevation_card);
                paint_hline_snapped(p, 12.13, 180.77, 100.22, Stroke::new(1.0, tokens.divider));
                paint_vline_snapped(p, 72.19, 102.31, 160.87, Stroke::new(1.0, tokens.divider));
                paint_focus_ring_snapped(p, frac_rect.shrink(4.11), CornerRadius::same(tokens.metrics.radius_md), &tokens);
            });
        });
        out.textures_delta.clear();

        let mut rect_count = 0usize;
        let mut line_count = 0usize;
        fn walk_shapes(shape: &egui::Shape, ppp: f32, rect_count: &mut usize, line_count: &mut usize, is_aligned: &dyn Fn(f32, f32) -> bool) {
            match shape {
                egui::Shape::Rect(r) => {
                    // Check crisp card edges & focus rings (skip gaussian blur shadow quads and full-screen CentralPanel).
                    if r.blur_width == 0.0 && r.rect.width() < 200.0 {
                        *rect_count += 1;
                        assert!(
                            is_aligned(r.rect.min.x, ppp)
                                && is_aligned(r.rect.min.y, ppp)
                                && is_aligned(r.rect.max.x, ppp)
                                && is_aligned(r.rect.max.y, ppp),
                            "ppp={ppp}: rect {:?} is not aligned to physical pixels",
                            r.rect
                        );
                        if r.stroke.width > 0.0 {
                            assert!(is_aligned(r.stroke.width, ppp), "ppp={ppp}: rect stroke {} is not whole pixels", r.stroke.width);
                        }
                    }
                }
                egui::Shape::LineSegment { points, stroke } => {
                    *line_count += 1;
                    assert!(is_aligned(stroke.width, ppp), "ppp={ppp}: line stroke {} is not whole pixels", stroke.width);
                    let half = stroke.width * 0.5;
                    if (points[0].y - points[1].y).abs() < 1e-5 {
                        // Horizontal line: top & bottom pixel edges must land on pixel boundaries.
                        assert!(
                            is_aligned(points[0].x, ppp)
                                && is_aligned(points[1].x, ppp)
                                && is_aligned(points[0].y - half, ppp)
                                && is_aligned(points[0].y + half, ppp),
                            "ppp={ppp}: hline {:?} (w={}) not aligned",
                            points,
                            stroke.width
                        );
                    } else if (points[0].x - points[1].x).abs() < 1e-5 {
                        assert!(
                            is_aligned(points[0].y, ppp)
                                && is_aligned(points[1].y, ppp)
                                && is_aligned(points[0].x - half, ppp)
                                && is_aligned(points[0].x + half, ppp),
                            "ppp={ppp}: vline {:?} (w={}) not aligned",
                            points,
                            stroke.width
                        );
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk_shapes(s, ppp, rect_count, line_count, is_aligned);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            walk_shapes(&cs.shape, ppp, &mut rect_count, &mut line_count, &is_pixel_aligned);
        }
        assert!(rect_count >= 2, "ppp={ppp}: expected painted card + focus rects");
        assert!(line_count >= 2, "ppp={ppp}: expected painted hline + vline");
    }
}

#[test]
fn v5_8_singleline_text_edit_centres_text_on_cap_height_inside_control() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    let control_h = tokens.metrics.min_hit_target_pt;
    assert_eq!(tokens.metrics.line_height_ui_body_pt, 18.0);
    assert_eq!(tokens.metrics.line_height_ui_small_pt, 16.0);

    let mut value = String::from("0.05");
    let mut box_rect = egui::Rect::NOTHING;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            let resp =
                super::input_border_scope(ui, &tokens, |ui| ui.add_sized(egui::vec2(140.0, control_h), super::singleline_text_edit(&mut value)));
            box_rect = resp.rect;
        });
    });
    out.textures_delta.clear();

    fn find_text_galley(shape: &egui::Shape, needle: &str) -> Option<(egui::Pos2, std::sync::Arc<egui::Galley>)> {
        match shape {
            egui::Shape::Text(t) if t.galley.text().contains(needle) => Some((t.pos, t.galley.clone())),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find_text_galley(s, needle)),
            _ => None,
        }
    }

    let (pos, galley) =
        out.shapes.iter().find_map(|cs| find_text_galley(&cs.shape, "0.05")).expect("singleline_text_edit must emit a Text shape for its content");
    let galley_center_y = pos.y + galley.size().y * 0.5;
    let delta_y = (galley_center_y - box_rect.center().y).abs();
    assert!(
        delta_y <= 1.5,
        "singleline_text_edit must vertically centre on the control midpoint: box_rect={box_rect:?}, pos={pos:?}, galley_h={}, delta_y={delta_y}",
        galley.size().y
    );

    // Asymmetric metrics (large ascent, small descent) require negative y_offset_factor
    // to shift the cap height up toward the line-box midpoint.
    let asymmetric = curvebook_text::SfntVerticalMetricsEm { ascent_em: 0.96, descent_em: -0.04, leading_em: 0.0, cap_height_em: Some(0.70) };
    let shift = crate::egui_shell::fonts::cap_height_y_offset_factor_from_metrics(asymmetric);
    assert!(shift < -0.05, "expected negative (upward) y_offset_factor for top-heavy metrics, got {shift}");
}

#[test]
fn r29_9_toolbar_action_width_never_splits_words_mid_word() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let pad_x = tokens.metrics.space_md + tokens.metrics.space_xs;

    ctx.run_ui(egui::RawInput::default(), |ui| {
        for single_word in ["Parameters…", "Analysieren…", "Exportieren…"] {
            let tile_w = measure_toolbar_action_width(ui.painter(), &tokens, single_word);
            let max_w = (tile_w - pad_x).max(tokens.metrics.min_toolbar_target_pt);
            let galley = layout_toolbar_action_galley(ui.painter(), &tokens, single_word, max_w, tokens.text_primary);
            assert_eq!(galley.rows.len(), 1, "`{single_word}` must stay on 1 line at tile_w={tile_w} (max_w={max_w})");
            assert!(!galley.elided, "`{single_word}` must never truncate");
        }
        for multi_word in ["Export Figure…", "Page Layout Composer", "Convert Table Format…"] {
            let tile_w = measure_toolbar_action_width(ui.painter(), &tokens, multi_word);
            let max_w = (tile_w - pad_x).max(tokens.metrics.min_toolbar_target_pt);
            let galley = layout_toolbar_action_galley(ui.painter(), &tokens, multi_word, max_w, tokens.text_primary);
            assert!(galley.rows.len() <= 2, "`{multi_word}` exceeded 2 rows: {}", galley.rows.len());
            assert!(!galley.elided, "`{multi_word}` must never truncate");
            let row_texts: Vec<String> = galley.rows.iter().map(|r| r.text().trim().to_owned()).collect();
            assert_eq!(row_texts.join(" "), multi_word, "`{multi_word}` broke mid-word across rows: {row_texts:?}");
        }
    })
    .drop_without_applying_deltas();
}

#[test]
fn r29_13_gallery_well_selection_keyboard_nav_and_accessible_names() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    ctx.all_styles_mut(|s| tokens.configure_style(s));
    ctx.enable_accesskit();

    let mut selected_idx = 1usize;
    let labels = ["XY Scatter", "XY Line", "Histogram", "Cumulative"];
    let wids = ["gal.0", "gal.1", "gal.2", "gal.3"];

    let run_gallery = |events: Vec<egui::Event>, time: f64, sel_idx: usize| {
        let mut meta = FrameInspectMeta::new();
        let mut out_gal = GalleryOutput::default();
        let mut card_ids = Vec::new();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 240.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let items: Vec<GalleryItemSpec<'_>> = labels
                    .iter()
                    .zip(wids.iter())
                    .enumerate()
                    .map(|(i, (lbl, wid))| GalleryItemSpec {
                        widget_id: wid,
                        accessible_name: lbl,
                        caption: None,
                        tooltip: Some("Preview choice"),
                        selected: i == sel_idx,
                        enabled: true,
                        disabled_reason: None,
                        command_id: None,
                        value: None,
                    })
                    .collect();
                out_gal = render_gallery_well(
                    ui,
                    &tokens,
                    Some(&mut meta),
                    &GalleryWellSpec {
                        gallery_id: "test.gallery",
                        card_size: Vec2::new(44.0, 48.0),
                        max_columns: None,
                        z_layer: ZLayer::Workspace,
                        action_rank: Some(ActionRank::Secondary),
                        well_height: Some(54.0),
                        well_padding: Vec2::new(4.0, 2.0),
                        card_gap: 2.0,
                        outer_radius_pt: tokens.metrics.radius_lg,
                        more: Some(GalleryMoreSpec {
                            widget_id: "gal.more",
                            label: "More…",
                            accessible_name: "Change Graph Type…",
                            tooltip: Some("More options"),
                            command_id: Some("ui.changeGraphType.open"),
                            enabled: true,
                            disabled_reason: None,
                        }),
                        more_width: None,
                    },
                    &items,
                    |painter, rect, _idx, _sel| {
                        painter.circle_filled(rect.center(), 4.0, tokens.accent);
                    },
                );
                for wid in wids {
                    if let Some(entry) = meta.find_by_widget_id(wid) {
                        card_ids.push(entry.egui_id);
                    }
                }
            });
        });
        (out, meta, out_gal, card_ids)
    };

    // Frame 1: Verify recessed well (`surface_recessed`), selected card (`active_bg` + 1 pt accent stroke),
    // accessible names, and AccessKit selected state.
    let (mut out1, meta1, _, card_ids) = run_gallery(Vec::new(), 0.0, selected_idx);
    out1.textures_delta.clear();
    assert_eq!(card_ids.len(), 4);
    for (idx, wid) in wids.iter().enumerate() {
        let node = meta1.find_by_widget_id(wid).expect("gallery card recorded");
        assert_eq!(node.label, labels[idx]);
        assert_eq!(node.value, Some(serde_json::json!(idx == selected_idx)));
    }
    let more_node = meta1.find_by_widget_id("gal.more").expect("More… button recorded");
    assert_eq!(more_node.label, "More…");

    let sel_rect = meta1.find_by_widget_id("gal.1").expect("gal.1").clipped_rect;
    fn find_rect_with_fill_and_stroke(shape: &egui::Shape, fill: Color32, stroke_col: Color32, target: Rect) -> bool {
        match shape {
            egui::Shape::Rect(r)
                if r.fill == fill && r.stroke.color == stroke_col && (r.stroke.width - 1.0).abs() <= 0.5 && r.rect.intersects(target) =>
            {
                true
            }
            egui::Shape::Vec(v) => v.iter().any(|s| find_rect_with_fill_and_stroke(s, fill, stroke_col, target)),
            _ => false,
        }
    }
    fn find_rect_with_fill(shape: &egui::Shape, fill: Color32) -> bool {
        match shape {
            egui::Shape::Rect(r) if r.fill == fill => true,
            egui::Shape::Vec(v) => v.iter().any(|s| find_rect_with_fill(s, fill)),
            _ => false,
        }
    }
    assert!(out1.shapes.iter().any(|cs| find_rect_with_fill(&cs.shape, tokens.surface_recessed)), "gallery well must use surface_recessed");
    assert!(
        out1.shapes.iter().any(|cs| find_rect_with_fill_and_stroke(&cs.shape, tokens.active_bg, tokens.accent, sel_rect)),
        "selected gallery card must paint active_bg plus 1 pt accent outline"
    );

    if let Some(upd) = out1.platform_output.accesskit_update.as_ref() {
        for (idx, lbl) in labels.iter().enumerate() {
            let want_sel = idx == selected_idx;
            let found = upd.nodes.iter().any(|(_, n)| {
                n.label() == Some(*lbl)
                    && (n.is_selected() == Some(want_sel)
                        || n.toggled() == Some(if want_sel { egui::accesskit::Toggled::True } else { egui::accesskit::Toggled::False }))
            });
            assert!(found, "AccessKit must expose accessible name `{lbl}` and selected={want_sel} state");
        }
    }

    // Frame 2-6: Focus first card, settle so focus lock applies, then ArrowRight -> ArrowRight -> Space activates card 2.
    ctx.memory_mut(|m| m.request_focus(card_ids[0]));
    let (mut out1s, _, _, _) = run_gallery(Vec::new(), 0.05, selected_idx);
    out1s.textures_delta.clear();
    let (mut out2, _, _, _) = run_gallery(
        vec![egui::Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
        0.1,
        selected_idx,
    );
    out2.textures_delta.clear();
    let (mut out2s, _, _, _) = run_gallery(Vec::new(), 0.15, selected_idx);
    out2s.textures_delta.clear();
    assert!(ctx.memory(|m| m.has_focus(card_ids[1])), "ArrowRight must advance focus to card 1");

    let (mut out3, _, _, _) = run_gallery(
        vec![egui::Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
        0.2,
        selected_idx,
    );
    out3.textures_delta.clear();
    let (mut out3s, _, _, _) = run_gallery(Vec::new(), 0.25, selected_idx);
    out3s.textures_delta.clear();
    assert!(ctx.memory(|m| m.has_focus(card_ids[2])), "ArrowRight must advance focus to card 2");

    let (mut out4, _, gal4, _) = run_gallery(
        vec![egui::Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
        0.3,
        selected_idx,
    );
    out4.textures_delta.clear();
    if let Some(hit) = gal4.clicked_index {
        selected_idx = hit;
    }
    assert_eq!(selected_idx, 2, "Space on focused gallery card must activate it");
}

#[test]
fn r29_13_popover_gallery_renders_float_frame_and_dismisses_on_escape() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    ctx.all_styles_mut(|s| tokens.configure_style(s));

    let run_pop = |events: Vec<egui::Event>, time: f64| {
        let mut meta = FrameInspectMeta::new();
        let mut out_pop = GalleryOutput::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 420.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |_| {});
            let items = [
                GalleryItemSpec {
                    widget_id: "pop.0",
                    accessible_name: "Scheme A",
                    caption: Some("Scheme A"),
                    tooltip: Some("Scheme A"),
                    selected: true,
                    enabled: true,
                    disabled_reason: None,
                    command_id: None,
                    value: None,
                },
                GalleryItemSpec {
                    widget_id: "pop.1",
                    accessible_name: "Scheme B",
                    caption: Some("Scheme B"),
                    tooltip: Some("Scheme B"),
                    selected: false,
                    enabled: true,
                    disabled_reason: None,
                    command_id: None,
                    value: None,
                },
            ];
            out_pop = popover_gallery(
                &ctx,
                &tokens,
                Some(&mut meta),
                &PopoverGallerySpec {
                    area_id: Id::unique("test.popover_gallery"),
                    container_widget_id: "test.popover_container",
                    container_label: "Schemes",
                    anchor: Rect::from_min_size(Pos2::new(120.0, 40.0), Vec2::new(60.0, 54.0)),
                    well: GalleryWellSpec {
                        gallery_id: "test.popover.well",
                        card_size: Vec2::new(92.0, 56.0),
                        max_columns: Some(2),
                        z_layer: ZLayer::DropdownMenu,
                        action_rank: None,
                        well_height: None,
                        well_padding: Vec2::new(4.0, 4.0),
                        card_gap: 4.0,
                        outer_radius_pt: tokens.metrics.radius_lg,
                        more: None,
                        more_width: None,
                    },
                },
                &items,
                |painter, rect, _idx, _sel| {
                    painter.rect_filled(rect, CornerRadius::same(2), tokens.accent);
                },
            );
        });
        out.textures_delta.clear();
        (out, meta, out_pop)
    };

    let _ = run_pop(Vec::new(), 0.0);
    let (out1, meta1, pop1) = run_pop(Vec::new(), 0.016);
    assert!(!pop1.dismissed);
    let container = meta1.find_by_widget_id("test.popover_container").expect("container recorded");
    assert_eq!(container.z_layer, ZLayer::DropdownMenu);
    assert!(out1.shapes.iter().any(|cs| {
        fn has_card_bg(s: &egui::Shape, col: Color32) -> bool {
            match s {
                egui::Shape::Rect(r) if r.fill == col => true,
                egui::Shape::Vec(v) => v.iter().any(|c| has_card_bg(c, col)),
                _ => false,
            }
        }
        has_card_bg(&cs.shape, tokens.surface_card)
    }));

    let (_, _, pop2) =
        run_pop(vec![egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }], 0.1);
    assert!(pop2.dismissed, "Escape must dismiss popover gallery");
}

#[test]
fn choice_row_enforces_24pt_hit_target_supports_indeterminate_and_paints_focus_ring() {
    fn has_focus_stroke(shapes: &[egui::epaint::ClippedShape], focus_color: Color32) -> bool {
        fn walk(s: &egui::Shape, focus_color: Color32) -> bool {
            match s {
                egui::Shape::Rect(r) => r.stroke.color == focus_color && r.stroke.width >= 1.5,
                egui::Shape::Circle(c) => c.stroke.color == focus_color && c.stroke.width >= 1.5,
                egui::Shape::Vec(v) => v.iter().any(|child| walk(child, focus_color)),
                _ => false,
            }
        }
        shapes.iter().any(|cs| walk(&cs.shape, focus_color))
    }

    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);

    let run_pass = |events: Vec<egui::Event>, time: f64| -> (egui::FullOutput, FrameInspectMeta) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
            events,
            time: Some(time),
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::new();
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = choice_row(
                    ui,
                    &tokens,
                    &mut meta,
                    ChoiceRowSpec {
                        widget_id: "test.choice.chk",
                        label: "Check option",
                        checked: true,
                        is_radio: false,
                        enabled: true,
                        disabled_reason: None,
                        font_size: tokens.metrics.font_ui_body_pt,
                        row_height: 18.0,
                        z_layer: ZLayer::Workspace,
                        value: json!(true),
                        tooltip_mode: TooltipMode::Standard,
                    },
                );
                let _ = ChoiceRowSpec {
                    widget_id: "test.choice.mixed",
                    label: "Mixed option",
                    checked: false,
                    is_radio: false,
                    enabled: true,
                    disabled_reason: None,
                    font_size: tokens.metrics.font_ui_body_pt,
                    row_height: 24.0,
                    z_layer: ZLayer::Workspace,
                    value: Value::Null,
                    tooltip_mode: TooltipMode::Standard,
                }
                .show_indeterminate(ui, &tokens, &mut meta);
                let _ = choice_row(
                    ui,
                    &tokens,
                    &mut meta,
                    ChoiceRowSpec {
                        widget_id: "test.choice.rad",
                        label: "Radio option",
                        checked: true,
                        is_radio: true,
                        enabled: true,
                        disabled_reason: None,
                        font_size: tokens.metrics.font_ui_body_pt,
                        row_height: 24.0,
                        z_layer: ZLayer::Workspace,
                        value: json!(true),
                        tooltip_mode: TooltipMode::Standard,
                    },
                );
            });
        });
        out.textures_delta.clear();
        (out, meta)
    };

    let (rest_out, rest_meta) = run_pass(Vec::new(), 0.0);
    let chk = rest_meta.find_by_widget_id("test.choice.chk").expect("chk recorded");
    assert!(chk.clipped_rect.height() >= 24.0, "choice_row must enforce >= 24 pt height, got {}", chk.clipped_rect.height());
    assert!(rest_meta.find_by_widget_id("test.choice.mixed").is_some(), "indeterminate choice_row must record meta");
    assert!(!has_focus_stroke(&rest_out.shapes, tokens.focus_ring), "unfocused choice_row must not paint focus ring");

    // Tab into the first checkbox and verify focus ring paints.
    let _ = run_pass(vec![egui::Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }], 0.1);
    let (focused_out, _) = run_pass(Vec::new(), 0.2);
    assert!(has_focus_stroke(&focused_out.shapes, tokens.focus_ring), "focused choice_row must paint focus ring (V7.3)");
}

#[test]
fn modal_underline_tabs_draw_focus_on_an_inactive_tab() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let render = || {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))), ..Default::default() };
        let mut meta = FrameInspectMeta::new();
        let mut out = ctx.run_ui(raw, |ui| {
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let tabs = [ModalUnderlineTabSpec::new("tab.data", "Data"), ModalUnderlineTabSpec::new("tab.output", "Output")];
                modal_underline_tab_bar(ui, &tokens, &mut meta, &tabs, 0, ZLayer::ModalDialog);
            });
        });
        out.textures_delta.clear();
        (out, meta)
    };
    let (_, meta) = render();
    let output_tab = meta.find_by_widget_id("tab.output").expect("output tab");
    ctx.memory_mut(|mem| mem.request_focus(output_tab.egui_id));

    let (focused, _) = render();
    assert!(focused.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Rect(rect)
            if rect.stroke.color == tokens.focus_ring && rect.stroke.width >= 1.5 && rect.rect.contains(output_tab.clipped_rect.center()))
    }));
}

#[test]
fn disabled_modal_and_menu_tooltips_fire_on_dwell_without_shortcut_echo() {
    fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }

    let ctx = egui::Context::default();
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let run_pass = |events: Vec<egui::Event>, time: f64| -> (Vec<String>, Rect, Rect) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 240.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut disabled_rect = Rect::NOTHING;
        let mut echo_menu_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let dis_resp = ui.add_enabled(false, egui::Button::new("Run Regression"));
                disabled_rect = dis_resp.rect;
                let _ = show_tooltip_with_mode(
                    &dis_resp,
                    &tokens,
                    TooltipSpec {
                        title: "Run Regression",
                        shortcut: None,
                        summary: Some("Should be replaced by disabled reason"),
                        disabled_reason: Some("Select a Data table first."),
                    },
                    TooltipMode::ModalAlwaysOpen,
                );

                ui.add_space(16.0);
                let menu_resp = ui.add(egui::Button::new("Save"));
                echo_menu_rect = menu_resp.rect;
                let _ = show_menu_item_tooltip(
                    &menu_resp,
                    &tokens,
                    "Save",
                    false,
                    TooltipSpec { title: "Save", shortcut: Some("Cmd+S"), summary: None, disabled_reason: None },
                );
            });
        });
        out.textures_delta.clear();
        (collect_texts(&out.shapes), disabled_rect, echo_menu_rect)
    };

    let (_, disabled_rect, echo_menu_rect) = run_pass(Vec::new(), 0.0);
    let _ = run_pass(vec![egui::Event::PointerMoved(disabled_rect.center())], 0.10);
    let _ = run_pass(Vec::new(), 0.60);
    let (after_dwell, _, _) = run_pass(Vec::new(), 0.65);
    assert!(
        after_dwell.iter().any(|t| t.contains("Select a Data table first.")),
        "disabled ModalAlwaysOpen control must show disabled_reason tooltip on dwell: {after_dwell:?}"
    );
    assert!(!after_dwell.iter().any(|t| t.contains("Should be replaced")), "disabled_reason must replace summary: {after_dwell:?}");

    let _ = run_pass(vec![egui::Event::PointerMoved(echo_menu_rect.center())], 1.10);
    let _ = run_pass(Vec::new(), 1.60);
    let (menu_dwell, _, _) = run_pass(Vec::new(), 1.65);
    assert!(
        !menu_dwell.iter().any(|t| t.contains("Cmd+S")),
        "enabled menu row with shortcut only must not emit redundant echo tooltip: {menu_dwell:?}"
    );
}

#[test]
fn modal_section_title_and_analysis_catalog_tooltips_render_on_dwell() {
    fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }

    for item in crate::dialogs_canvas::ANALYSIS_CATALOG {
        assert!(!item.summary.trim().is_empty(), "analysis catalog item `{}` must have a non-empty summary", item.id);
        assert!(
            !item.summary.trim().eq_ignore_ascii_case(item.label.trim()),
            "analysis catalog item `{}` summary must not merely echo its label",
            item.id
        );
    }

    let ctx = egui::Context::default();
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let run_pass = |events: Vec<egui::Event>, time: f64| -> (Vec<String>, Rect) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 240.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::new();
        let mut title_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let before = ui.cursor().min;
                let mut form = crate::egui_shell::form_ctx::FormCtx::modal(ui, &tokens, &mut meta);
                form.section_title_with_tooltip("Columns to analyze", "Choose which data columns (groups) to include in this analysis.");
                title_rect = Rect::from_min_size(before, Vec2::new(140.0, 18.0));
            });
        });
        out.textures_delta.clear();
        (collect_texts(&out.shapes), title_rect)
    };

    let (_, title_rect) = run_pass(Vec::new(), 0.0);
    let _ = run_pass(vec![egui::Event::PointerMoved(title_rect.center())], 0.10);
    let _ = run_pass(Vec::new(), 0.60);
    let (after_dwell, _) = run_pass(Vec::new(), 0.65);
    assert!(
        after_dwell.iter().any(|t| t.contains("Choose which data columns")),
        "modal section_title_with_tooltip must show domain tooltip on dwell: {after_dwell:?}"
    );
}

#[test]
fn issue_390_tick_slider_stop_labels_align_with_tick_marks() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let stops = [
        TickSliderStop { value: 25.0, label: "25%", widget_id: Some("test.alpha.25") },
        TickSliderStop { value: 50.0, label: "50%", widget_id: Some("test.alpha.50") },
        TickSliderStop { value: 75.0, label: "75%", widget_id: Some("test.alpha.75") },
        TickSliderStop { value: 100.0, label: "100%", widget_id: Some("test.alpha.100") },
    ];

    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 140.0))), ..Default::default() };
    let mut meta = FrameInspectMeta::new();
    let mut out = ctx.run_ui(raw, |ui| {
        meta.begin_pass(ui.ctx());
        egui::CentralPanel::default().show(ui, |ui| {
            let _ = tick_slider(
                ui,
                &tokens,
                &mut meta,
                &TickSliderSpec {
                    widget_id: "test.alpha.slider",
                    label: "Opacity",
                    value: 82.0,
                    min: 0.0,
                    max: 100.0,
                    step: 5.0,
                    value_text: "82%",
                    ticks: &stops,
                    width: Some(240.0),
                    compact: false,
                    enabled: true,
                    disabled_reason: None,
                    tooltip: None,
                    z_layer: ZLayer::Workspace,
                },
            );
        });
    });
    out.textures_delta.clear();

    let slider = meta.find_by_widget_id("test.alpha.slider").expect("slider recorded");
    let thumb_r = 6.0_f32;
    let rail_left = slider.clipped_rect.left() + thumb_r;
    let rail_right = slider.clipped_rect.right() - thumb_r;
    let rail_w = rail_right - rail_left;

    // 25%, 50%, 75% are interior stops — their rendered text center must sit directly under their tick mark.
    for (wid, frac) in [("test.alpha.25", 0.25_f32), ("test.alpha.50", 0.50_f32), ("test.alpha.75", 0.75_f32)] {
        let stop = meta.find_by_widget_id(wid).expect("stop recorded");
        let expected_x = rail_left + frac * rail_w;
        let dx = (stop.clipped_rect.center().x - expected_x).abs();
        assert!(
            dx <= 3.0,
            "tick stop `{wid}` center x={:.1} misaligned from tick mark x={expected_x:.1} (delta={dx:.1}pt)",
            stop.clipped_rect.center().x
        );
    }
    // 100% is at the trailing end of the rail; its right edge must align near rail_right (not stranded under 82%).
    let stop100 = meta.find_by_widget_id("test.alpha.100").expect("100% stop recorded");
    assert!(
        stop100.clipped_rect.right() >= rail_right - 4.0,
        "100% stop right edge {:.1} must reach rail_right {rail_right:.1}",
        stop100.clipped_rect.right()
    );
}
