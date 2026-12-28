use super::*;
use crate::theme::UiThemeMode;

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
fn status_badge_renders_all_tones_and_cues_across_themes() {
    let tones = [
        ("Neutral", StatusBadgeTone::Neutral, StatusBadgeCue::None),
        ("Error", StatusBadgeTone::Error, StatusBadgeCue::Icon(crate::icons::IconId::LinkBreak)),
        ("Warning", StatusBadgeTone::Warning, StatusBadgeCue::Icon(crate::icons::IconId::WarningTriangle)),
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
        assert_eq!(control_stroke(&tokens, true, true, false), Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent));
        assert_eq!(
            role_colors(&tokens, ButtonRole::Toggle, true, true, false, false, ButtonBorder::None).1,
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent)
        );
        assert_eq!(
            role_colors(&tokens, ButtonRole::Picker, true, true, false, false, ButtonBorder::None).1,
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
                let ib = icon_button(ui, crate::icons::IconId::MagnifyingGlass, "Search", false, 28.0);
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

fn shape_has_focus_ring(shapes: &[egui::epaint::ClippedShape], focus_color: Color32) -> bool {
    fn walk(shape: &egui::Shape, focus_color: Color32) -> bool {
        match shape {
            egui::Shape::Rect(r) => r.stroke.color == focus_color && r.stroke.width >= 1.5,
            egui::Shape::Circle(c) => c.stroke.color == focus_color && c.stroke.width >= 1.5,
            egui::Shape::Vec(v) => v.iter().any(|child| walk(child, focus_color)),
            _ => false,
        }
    }
    shapes.iter().any(|cs| walk(&cs.shape, focus_color))
}

#[test]
fn p2_action_menu_typography_accesskit_selected_focus_ring_and_apg_keyboard_nav() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    let area_id = egui::Id::unique("test_p2_action_menu");
    let opener_id = egui::Id::unique("test_p2_opener");
    ctx.memory_mut(|m| m.request_focus(opener_id));

    let swatches = [
        ActionMenuSwatch {
            widget_id: "sw.red",
            label: "Red Tag",
            command_id: None,
            value: None,
            color: Some(tokens.error),
            selected: true,
            enabled: true,
        },
        ActionMenuSwatch { widget_id: "sw.clear", label: "Clear Tag", command_id: None, value: None, color: None, selected: false, enabled: true },
    ];

    let run_menu = |events: Vec<egui::Event>, time: f64| -> (egui::FullOutput, FrameInspectMeta, ActionMenuOutput) {
        let mut meta = FrameInspectMeta::new();
        let mut res = ActionMenuOutput { clicked_entry: None, clicked_swatch: None, dismissed: false, popup_rect: Rect::NOTHING };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 420.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            let entries = [
                ActionMenuEntry::Header("Display"),
                ActionMenuEntry::Item(ActionMenuItem::menu_item("menu.checked", "Show Grid").icon(Some(ActionMenuIcon::Check(true))).selected(true)),
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item("menu.disabled", "Locked Action").enabled(false).disabled_reason(Some("Sheet is frozen")),
                ),
                ActionMenuEntry::Item(ActionMenuItem::menu_item("menu.second", "Export CSV")),
                ActionMenuEntry::SwatchRow(&swatches),
            ];
            res = action_menu_popup(
                ui.ctx(),
                &tokens,
                Some(&mut meta),
                ActionMenuSpec::dropdown(
                    area_id,
                    "popup.p2",
                    "Display Menu",
                    ActionMenuAnchor::Trigger(Rect::from_min_size(Pos2::new(40.0, 20.0), Vec2::new(80.0, 24.0))),
                ),
                &entries,
            );
        });
        out.textures_delta.clear();
        (out, meta, res)
    };

    // Pass 1-2: settle Area layout, then verify typography sizes (11.5 pt header, 13.0 pt item) and AccessKit selected/checked state.
    let _ = run_menu(Vec::new(), 0.0);
    let (out1, meta1, _) = run_menu(Vec::new(), 0.016);
    let mut header_pt = None;
    let mut item_pt = None;
    fn scan_fonts(shape: &egui::Shape, header_pt: &mut Option<f32>, item_pt: &mut Option<f32>) {
        match shape {
            egui::Shape::Text(t) => {
                let txt = t.galley.text();
                let sz = t.galley.job.sections.first().map(|s| s.format.font_id.size);
                if txt == "Display" {
                    *header_pt = sz;
                } else if txt == "Show Grid" {
                    *item_pt = sz;
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| scan_fonts(s, header_pt, item_pt)),
            _ => {}
        }
    }
    for cs in &out1.shapes {
        scan_fonts(&cs.shape, &mut header_pt, &mut item_pt);
    }
    assert_eq!(header_pt, Some(tokens.metrics.font_ui_small_pt), "V5.2: header must be 11.5 pt");
    assert_eq!(item_pt, Some(tokens.metrics.font_ui_body_pt), "V5.1: menu item must be 13.0 pt");

    let ak_upd = out1.platform_output.accesskit_update.as_ref().expect("accesskit update");
    let checked_node_ok = ak_upd
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some("Show Grid") && (n.is_selected() == Some(true) || n.toggled() == Some(egui::accesskit::Toggled::True)));
    assert!(checked_node_ok, "I9.3: checked/selected menu item must expose AccessKit selected/toggled state");
    let swatch_node_ok = ak_upd
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some("Red Tag") && (n.is_selected() == Some(true) || n.toggled() == Some(egui::accesskit::Toggled::True)));
    assert!(swatch_node_ok, "I9.3: selected swatch must expose AccessKit selected/toggled state");

    let first_id = meta1.find_by_widget_id("menu.checked").expect("menu.checked").egui_id;
    let second_id = meta1.find_by_widget_id("menu.second").expect("menu.second").egui_id;

    // Pass 2: ArrowDown focuses first enabled item and paints focus ring on subsequent pass.
    let _ = run_menu(
        vec![egui::Event::Key { key: egui::Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        0.1,
    );
    let (out_f1, _, _) = run_menu(Vec::new(), 0.12);
    assert!(ctx.memory(|m| m.has_focus(first_id)), "ArrowDown must focus first enabled menu item");
    assert!(shape_has_focus_ring(&out_f1.shapes, tokens.focus_ring), "V7.3: focused menu item must paint 2 pt focus ring");

    // Pass 3: ArrowDown skips disabled item and focuses `menu.second`; Enter activates it.
    let _ = run_menu(
        vec![egui::Event::Key { key: egui::Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        0.2,
    );
    let _ = run_menu(Vec::new(), 0.22);
    assert_eq!(
        ctx.memory(|m| m.focused()),
        Some(second_id),
        "ArrowDown must skip disabled item and focus menu.second (first={first_id:?}, second={second_id:?})"
    );

    let (_, _, enter_res) = run_menu(
        vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        0.3,
    );
    assert_eq!(enter_res.clicked_entry, Some(3), "Enter on focused menu item must activate it");

    // Reopen with opener focus and press Escape -> dismisses and restores focus to opener.
    ctx.memory_mut(|m| m.request_focus(opener_id));
    let _ = run_menu(Vec::new(), 0.4);
    ctx.memory_mut(|m| m.request_focus(first_id));
    let (_, _, esc_res) = run_menu(
        vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        0.5,
    );
    assert!(esc_res.dismissed, "Escape must dismiss action_menu_popup");
    assert!(ctx.memory(|m| m.has_focus(opener_id)), "Escape must restore focus to opener");
}

#[test]
fn p4_p11_p12_focus_rings_rail_toggle_radio_overshoot_and_apg_horizontal_nav() {
    let ctx = Context::default();
    let tokens = Tokens::for_mode(UiThemeMode::Light);

    struct ControlsPass {
        out: egui::FullOutput,
        next_tab: Option<usize>,
        next_seg: Option<usize>,
        rail_id: egui::Id,
        icon_id: egui::Id,
        utab_btn_id: egui::Id,
        tab_ids: Vec<egui::Id>,
        seg_ids: Vec<egui::Id>,
    }

    let run_controls = |events: Vec<egui::Event>, time: f64, cur_tab: usize, cur_seg: usize| -> ControlsPass {
        let mut meta = FrameInspectMeta::new();
        let mut next_tab = None;
        let mut next_seg = None;
        let mut rail_id = egui::Id::NULL;
        let mut icon_id = egui::Id::NULL;
        let mut utab_btn_id = egui::Id::NULL;
        let mut tab_ids = Vec::new();
        let mut seg_ids = Vec::new();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 420.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = choice_row(
                    ui,
                    &tokens,
                    &mut meta,
                    ChoiceRowSpec {
                        widget_id: "p12.radio",
                        label: "Welch",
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
                let (_, r_alloc) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                rail_id = r_alloc.id;
                let _ = paint_rail_toggle_button(ui, r_alloc, crate::icons::IconId::SidebarSimple, "Toggle Rail", "", true);

                let ib = icon_button(ui, crate::icons::IconId::X, "Close", false, 24.0);
                icon_id = ib.id;

                let (utab_r, _) = underline_tab_button(
                    ui,
                    &tokens,
                    &mut meta,
                    TabButtonSpec {
                        widget_id: "p4.utab",
                        label: "Summary",
                        full_label: "Summary",
                        width_pt: 80.0,
                        height_pt: 28.0,
                        selected: true,
                        enabled: true,
                        value: None,
                    },
                );
                utab_btn_id = utab_r.id;

                next_tab = underline_tab_bar(
                    ui,
                    &tokens,
                    &mut meta,
                    &[
                        UnderlineTabSpec { widget_id: "tb.0", label: "Data", tooltip: None },
                        UnderlineTabSpec { widget_id: "tb.1", label: "Axes", tooltip: None },
                        UnderlineTabSpec { widget_id: "tb.2", label: "Style", tooltip: None },
                    ],
                    cur_tab,
                    ZLayer::Workspace,
                );
                next_seg = segmented_control(
                    ui,
                    &tokens,
                    &mut meta,
                    &[
                        SegmentedOption { widget_id: "sg.0", label: "Linear", tooltip: None, value: None, disabled_reason: None },
                        SegmentedOption { widget_id: "sg.1", label: "Locked", tooltip: None, value: None, disabled_reason: Some("Needs positive") },
                        SegmentedOption { widget_id: "sg.2", label: "Log10", tooltip: None, value: None, disabled_reason: None },
                    ],
                    cur_seg,
                    true,
                    ZLayer::Workspace,
                );
                tab_ids = ["tb.0", "tb.1", "tb.2"].iter().filter_map(|w| meta.find_by_widget_id(w).map(|e| e.egui_id)).collect();
                seg_ids = ["sg.0", "sg.1", "sg.2"].iter().filter_map(|w| meta.find_by_widget_id(w).map(|e| e.egui_id)).collect();
            });
        });
        out.textures_delta.clear();
        ControlsPass { out, next_tab, next_seg, rail_id, icon_id, utab_btn_id, tab_ids, seg_ids }
    };

    let rest = run_controls(Vec::new(), 0.0, 0, 0);
    // Verify V6.8 8.0 pt radio radius circle was painted.
    let has_16pt_radio = rest.out.shapes.iter().any(|cs| {
        fn walk(s: &egui::Shape) -> bool {
            match s {
                egui::Shape::Circle(c) => (c.radius - 8.0).abs() <= 0.1,
                egui::Shape::Vec(v) => v.iter().any(walk),
                _ => false,
            }
        }
        walk(&cs.shape)
    });
    assert!(has_16pt_radio, "V6.8: radio circle must have 8.0 pt radius (16 pt diameter vs 15 pt checkbox)");

    // Verify V3.6/V6.3: resting rail toggle button has NO resting border/fill in Light mode.
    let rail_has_resting_box = rest.out.shapes.iter().any(|cs| {
        fn walk(s: &egui::Shape, border: Color32) -> bool {
            match s {
                egui::Shape::Rect(r) => r.stroke.color == border && r.rect.width() <= 30.0 && r.rect.height() <= 30.0,
                egui::Shape::Vec(v) => v.iter().any(|c| walk(c, border)),
                _ => false,
            }
        }
        walk(&cs.shape, tokens.button_border)
    });
    assert!(!rail_has_resting_box, "V3.6/V6.3: rail toggle must not paint resting button_border in Light mode");

    // Verify focus rings on rail_toggle, icon_button, underline_tab_button, and underline_tab_bar!
    for (idx, fid) in [rest.rail_id, rest.icon_id, rest.utab_btn_id, rest.tab_ids[0]].into_iter().enumerate() {
        ctx.memory_mut(|m| m.request_focus(fid));
        let pass_f = run_controls(Vec::new(), 0.1 + (idx as f64) * 0.05, 0, 0);
        assert!(shape_has_focus_ring(&pass_f.out.shapes, tokens.focus_ring), "V7.3: control #{idx} must paint focus ring when focused");
    }

    // Verify APG Left/Right arrow navigation on underline_tab_bar and segmented_control (skipping disabled segment 1).
    ctx.memory_mut(|m| m.request_focus(rest.tab_ids[0]));
    let _ = run_controls(Vec::new(), 0.5, 0, 0);
    let tab_pass = run_controls(
        vec![egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        0.55,
        0,
        0,
    );
    assert_eq!(tab_pass.next_tab, Some(1), "APG ArrowRight on underline_tab_bar must activate tab 1");

    ctx.memory_mut(|m| m.request_focus(rest.seg_ids[0]));
    let _ = run_controls(Vec::new(), 0.6, 1, 0);
    let seg_pass = run_controls(
        vec![egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        0.65,
        1,
        0,
    );
    assert_eq!(seg_pass.next_seg, Some(2), "APG ArrowRight on segmented_control must skip disabled segment 1 and select 2");
}

#[test]
fn p7_modal_tooltip_honors_grace_time_and_anchors_below_parent_rect() {
    let ctx = Context::default();
    let tokens = Tokens::for_mode(UiThemeMode::Light);
    ctx.all_styles_mut(|s| tokens.configure_style(s));

    let run_pass = |events: Vec<egui::Event>, time: f64| -> (Vec<String>, Rect, Rect, Option<Rect>) {
        let mut rect_a = Rect::NOTHING;
        let mut rect_b = Rect::NOTHING;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 320.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let ra = ui.button("Alpha");
                    rect_a = ra.rect;
                    let _ = show_tooltip_with_mode(
                        &ra,
                        &tokens,
                        TooltipSpec::new("Alpha Tip").with_summary("First modal help"),
                        TooltipMode::ModalAlwaysOpen,
                    );
                    let rb = ui.button("Beta");
                    rect_b = rb.rect;
                    let _ = show_tooltip_with_mode(
                        &rb,
                        &tokens,
                        TooltipSpec::new("Beta Tip").with_summary("Second modal help"),
                        TooltipMode::ModalAlwaysOpen,
                    );
                });
            });
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        collect_shape_texts(&out.shapes, &mut texts);
        // Find bounding rect of "First modal help" text shape to verify placement below rect_a.
        let mut tip_rect = None;
        fn find_tip(s: &egui::Shape, needle: &str, out_rect: &mut Option<Rect>) {
            match s {
                egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                    *out_rect = Some(Rect::from_min_size(t.pos, t.galley.size()));
                }
                egui::Shape::Vec(v) => v.iter().for_each(|c| find_tip(c, needle, out_rect)),
                _ => {}
            }
        }
        for cs in &out.shapes {
            find_tip(&cs.shape, "First modal help", &mut tip_rect);
        }
        (texts, rect_a, rect_b, tip_rect)
    };

    let (_, rect_a, rect_b, _) = run_pass(Vec::new(), 0.0);
    // Hover button A and dwell past 0.28 s -> tooltip opens anchored below ParentRect(rect_a).
    let _ = run_pass(vec![egui::Event::PointerMoved(rect_a.center())], 1.0);
    let _ = run_pass(Vec::new(), 1.35);
    let (texts_a, _, _, tip_rect_a) = run_pass(Vec::new(), 1.38);
    assert!(texts_a.iter().any(|t| t.contains("First modal help")), "A tooltip should open after delay: {texts_a:?}");
    let tip_a = tip_rect_a.expect("tooltip rect for A");
    assert!(tip_a.top() >= rect_a.bottom() - 1.0, "ModalAlwaysOpen tooltip must anchor below ParentRect(rect_a), got {tip_a:?} vs {rect_a:?}");

    // Sweep to neighbor button B within tooltip_grace_time (0.10 s < 0.30 s): must open at once!
    let _ = run_pass(vec![egui::Event::PointerMoved(rect_b.center())], 1.45);
    let (texts_b, _, _, _) = run_pass(Vec::new(), 1.48);
    assert!(
        texts_b.iter().any(|t| t.contains("Second modal help")),
        "I8.5: moving to neighbor within tooltip_grace_time must show tooltip without another 280ms wait, got {texts_b:?}"
    );
}

#[test]
fn p8_p12_modal_shell_dual_shadow_dark_surface_why_popup_and_term_def_has_popup() {
    // 1. Dark modal shell paints surface_card fill (V3.2) and dual ambient + key shadow layers (V3.3).
    let ctx = Context::default();
    ctx.enable_accesskit();
    let dark = Tokens::for_mode(UiThemeMode::Dark);
    let run_modal = |time: f64| {
        let mut meta = FrameInspectMeta::new();
        let mut shared = ();
        let raw =
            egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))), time: Some(time), ..Default::default() };
        let mut modal_out = ctx.run_ui(raw, |ui| {
            dark.apply_theme_to_ctx(ui.ctx());
            meta.begin_pass(ui.ctx());
            let mut spec = ModalShellSpec::new(egui::Id::unique("p8_dark_modal"), "dialog.p8", "Dark Modal");
            spec.use_window_frame = true;
            spec.min_size = Vec2::new(260.0, 120.0);
            let _ = show_modal_shell(
                ModalFrameCtx { ctx: ui.ctx(), tokens: &dark, meta: &mut meta },
                spec,
                &mut shared,
                |_, _, _| {},
                |ui, _, _, _, _| {
                    ui.label("Body");
                },
                |_, _, _| {},
            );
        });
        modal_out.textures_delta.clear();
        modal_out
    };
    let _ = run_modal(0.0);
    let modal_out = run_modal(0.016);
    let mut blur_count = 0usize;
    let mut has_dark_surface_card = false;
    fn scan_modal(s: &egui::Shape, surface_card: Color32, blur_count: &mut usize, has_card: &mut bool) {
        match s {
            egui::Shape::Rect(r) => {
                if r.blur_width > 0.0 {
                    *blur_count += 1;
                }
                if r.fill == surface_card && r.rect.width() >= 200.0 {
                    *has_card = true;
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|c| scan_modal(c, surface_card, blur_count, has_card)),
            _ => {}
        }
    }
    for cs in &modal_out.shapes {
        scan_modal(&cs.shape, dark.surface_card, &mut blur_count, &mut has_dark_surface_card);
    }
    assert!(has_dark_surface_card, "V3.2: Dark modal shell must fill with elevated surface_card");
    assert!(blur_count >= 2, "V3.3: modal shell must emit both ambient and key shadow layers, got {blur_count}");

    // 2. show_why_explanation_popup: Escape dismisses and restores opener focus; outside click dismisses.
    let light = Tokens::for_mode(UiThemeMode::Light);
    let why_ctx = Context::default();
    let opener = egui::Id::unique("why_opener");
    let why_area = egui::Id::unique("why_area");
    why_ctx.memory_mut(|m| m.request_focus(opener));
    let run_why = |events: Vec<egui::Event>, time: f64| -> bool {
        let mut dismissed = false;
        let mut m = FrameInspectMeta::new();
        let mut out = why_ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                m.begin_pass(ui.ctx());
                dismissed = show_why_explanation_popup(
                    ui.ctx(),
                    &light,
                    &mut m,
                    WhyPopupSpec {
                        area_id: why_area,
                        close_widget_id: "why.close",
                        pos: Pos2::new(40.0, 40.0),
                        width: 240.0,
                        summary: "Variance warning",
                        detail: "Sample sizes are unequal.",
                        border_color: light.warning,
                        copy_label: "Copy",
                        close_tooltip: "Close",
                        order: egui::Order::Foreground,
                    },
                );
            },
        );
        out.textures_delta.clear();
        dismissed
    };
    assert!(!run_why(Vec::new(), 0.0));
    assert!(
        run_why(
            vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            0.1
        ),
        "I3.3: Escape must dismiss show_why_explanation_popup"
    );
    assert!(why_ctx.memory(|m| m.has_focus(opener)), "I3.2: Escape must restore focus to opener");

    // 3. term_definition_trigger exposes AccessKit Role::Button + HasPopup::Dialog (I9.2).
    let td_ctx = Context::default();
    td_ctx.enable_accesskit();
    let mut td_meta = FrameInspectMeta::new();
    let mut td_out =
        td_ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 480.0))), ..Default::default() }, |ui| {
            light.apply_theme_to_ctx(ui.ctx());
            td_meta.begin_pass(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = term_definition_trigger(
                    ui,
                    &light,
                    &mut td_meta,
                    TermTriggerSpec {
                        widget_id: "test.holm.info",
                        control_rect: Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(140.0, 24.0)),
                        def: TermDefinitionSpec::new("Holm–Šídák", "Step-down family-wise error rate correction."),
                        parent_enabled: true,
                        z_layer: ZLayer::ModalDialog,
                    },
                );
            });
        });
    td_out.textures_delta.clear();
    let td_entry = td_meta.find_by_widget_id("test.holm.info").expect("trigger recorded");
    let td_ak = td_out.platform_output.accesskit_update.as_ref().expect("accesskit update");
    let (_, td_node) = td_ak.nodes.iter().find(|(id, _)| *id == td_entry.accesskit_id).expect("trigger AccessKit node");
    assert_eq!(td_node.role(), Role::Button, "term_definition_trigger must expose Role::Button");
    assert_eq!(td_node.has_popup(), Some(egui::accesskit::HasPopup::Dialog), "term_definition_trigger must expose HasPopup::Dialog");
}

#[test]
fn button_role_colors_never_exceed_thin_stroke_outside_focus() {
    let roles =
        [ButtonRole::Primary, ButtonRole::Ghost, ButtonRole::Secondary, ButtonRole::DestructiveSecondary, ButtonRole::Toggle, ButtonRole::Picker];
    let borders = [ButtonBorder::None, ButtonBorder::QuietHairline, ButtonBorder::HighContrastOnly, ButtonBorder::DestructiveAccent];
    for mode in UiThemeMode::ALL {
        let tokens = Tokens::for_mode(mode);
        let thin = tokens.metrics.stroke_thin_pt;
        for role in roles {
            for border in borders {
                for selected in [false, true] {
                    for enabled in [false, true] {
                        for hovered in [false, true] {
                            for pressed in [false, true] {
                                let (_, stroke) = role_colors(&tokens, role, selected, enabled, hovered, pressed, border);
                                assert!(
                                    stroke.width <= thin + 1e-4,
                                    "mode={mode:?} role={role:?} border={border:?} sel={selected} en={enabled} hov={hovered} prs={pressed}: stroke width {} exceeds stroke_thin_pt ({thin})",
                                    stroke.width
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn v6_3_default_buttons_have_no_resting_border_in_light_and_dark() {
    for mode in [UiThemeMode::Light, UiThemeMode::Dark] {
        let tokens = Tokens::for_mode(mode);
        for role in
            [ButtonRole::Primary, ButtonRole::Secondary, ButtonRole::DestructiveSecondary, ButtonRole::Ghost, ButtonRole::Toggle, ButtonRole::Picker]
        {
            let (_, stroke) = role_colors(&tokens, role, false, true, false, false, ButtonBorder::None);
            assert_eq!(stroke, Stroke::NONE, "mode={mode:?} role={role:?} must have Stroke::NONE at rest");
        }
        assert_eq!(
            role_colors(&tokens, ButtonRole::Ghost, false, true, false, false, ButtonBorder::HighContrastOnly).1,
            Stroke::NONE,
            "mode={mode:?} HighContrastOnly must produce Stroke::NONE in Light/Dark"
        );
    }
    let hc = Tokens::for_mode(UiThemeMode::HighContrast);
    for role in [ButtonRole::Secondary, ButtonRole::DestructiveSecondary, ButtonRole::Toggle, ButtonRole::Picker] {
        let (_, stroke) = role_colors(&hc, role, false, true, false, false, ButtonBorder::None);
        assert_eq!(stroke.width, hc.metrics.stroke_thin_pt, "HighContrast role={role:?} must draw stroke_thin_pt resting border");
    }
    assert_eq!(
        role_colors(&hc, ButtonRole::Ghost, false, true, false, false, ButtonBorder::HighContrastOnly).1,
        Stroke::new(hc.metrics.stroke_thin_pt, hc.button_border)
    );
}

#[test]
fn inline_banner_action_secondary_quiet_hairline_has_resting_fill_border_and_selected_cue() {
    for mode in UiThemeMode::ALL {
        let t = Tokens::for_mode(mode);
        let (rest_bg, rest_stroke) = role_colors(&t, ButtonRole::Secondary, false, true, false, false, ButtonBorder::QuietHairline);
        assert_eq!(rest_bg, t.button_bg, "{mode:?} resting inline/banner fill");
        let expected_rest_stroke = if matches!(mode, UiThemeMode::HighContrast) { t.button_border } else { t.divider };
        assert_eq!(rest_stroke, Stroke::new(t.metrics.stroke_thin_pt, expected_rest_stroke), "{mode:?} resting inline/banner border");

        let (sel_bg, sel_stroke) = role_colors(&t, ButtonRole::Secondary, true, true, false, false, ButtonBorder::QuietHairline);
        assert_eq!(sel_bg, t.active_bg, "{mode:?} selected inline/banner fill");
        assert_eq!(sel_stroke, Stroke::new(t.metrics.stroke_thin_pt, t.accent), "{mode:?} selected inline/banner border");

        let (dis_bg, dis_stroke) = role_colors(&t, ButtonRole::Secondary, false, false, false, false, ButtonBorder::QuietHairline);
        assert_eq!(dis_bg, t.panel_bg, "{mode:?} disabled inline/banner fill");
        assert_eq!(dis_stroke, Stroke::new(t.metrics.stroke_thin_pt, t.divider), "{mode:?} disabled inline/banner border");
    }
}
