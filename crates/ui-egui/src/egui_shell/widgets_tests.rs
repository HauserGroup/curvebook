//! Unit tests for pure-`egui` widget primitives (`widgets.rs`).

use super::{PANEL_FOOTER, Tokens, WheelStream, WheelStreamOwner, bottom_bar, panel_footer};

fn test_font_definitions() -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::empty();
    let minimal = curvebook_text::build_minimal_truetype_font();
    let key = String::from("minimal-fallback");
    defs.font_data.insert(key.clone(), std::sync::Arc::new(egui::FontData::from_owned(minimal)));
    defs.families.insert(egui::FontFamily::Proportional, vec![key.clone()]);
    defs.families.insert(egui::FontFamily::Monospace, vec![key]);
    defs
}

#[test]
fn blank_footer_space_does_not_click_a_row_scrolled_behind_it() {
    use egui::{Event, PointerButton, Rect, Sense, UiBuilder, UiStackInfo, pos2};
    for custom in [false, true] {
        let ctx = egui::Context::default();
        ctx.set_fonts(test_font_definitions());
        Tokens::default().apply_to_ctx(&ctx);
        let mut clicked = false;
        let at = pos2(150.0, 190.0);
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        for events in [vec![], vec![], vec![Event::PointerMoved(at), button(true)], vec![button(false)]] {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 200.0))), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let info = UiStackInfo::default().with_tag_value(PANEL_FOOTER, Some(200.0_f32));
                ui.scope_builder(UiBuilder::new().ui_stack_info(info), |ui| {
                    clicked |= ui.allocate_rect(Rect::from_min_max(pos2(0.0, 100.0), pos2(200.0, 200.0)), Sense::click()).clicked();
                    let contents = |ui: &mut egui::Ui| {
                        let _button = ui.button("Footer button");
                    };
                    if custom {
                        panel_footer(ui, 31.0, contents);
                    } else {
                        bottom_bar(ui, contents);
                    }
                });
            });
            output.textures_delta.clear();
        }
        assert!(!clicked, "custom={custom}: a hidden row received the footer click");
    }
}

#[test]
fn wheel_stream_resets_owner_after_gap() {
    let mut stream = WheelStream::default();
    let field = egui::Id::unique("field");
    stream.note_input(1.0);
    stream.owner = Some(WheelStreamOwner::Field(field));
    stream.note_input(1.2);
    assert_eq!(stream.owner, Some(WheelStreamOwner::Field(field)));
    stream.release(field);
    assert_eq!(stream.owner, Some(WheelStreamOwner::Elsewhere));
    stream.owner = Some(WheelStreamOwner::Field(field));
    stream.release_any();
    assert_eq!(stream.owner, Some(WheelStreamOwner::Elsewhere));
    stream.note_taken_elsewhere(1.3);
    assert_eq!(stream.owner, Some(WheelStreamOwner::Elsewhere));
    stream.note_input(2.5);
    assert_eq!(stream.owner, None);
}

#[test]
fn pure_egui_widget_primitives_render_without_panics() {
    let ctx = egui::Context::default();
    ctx.set_fonts(test_font_definitions());
    Tokens::default().apply_to_ctx(&ctx);
    let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 420.0))), ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| {
        let _ = super::check(ui, "menu.file.save", true, true);
        let _ = super::check3_tip(ui, "Mixed", None, true, "Tooltip");
        let _ = super::radio(ui, "Option A", true, true);
        let _ = super::section_toggle(ui, "Details", true);
        super::divider(ui);
        let _ = super::dim_label(ui, "Label");
        let _ = super::take_previous_label(ui);
        super::label_row(ui, "Alpha", 64.0, |ui| {
            let _ = ui.button("0.05");
        });
        let _ = super::chevron_cell(ui, 24.0);
        let _ = super::dropdown("unit_dropdown", "Tukey HSD").width(140.0).show_ui(ui, |ui| {
            let _ = ui.add(crate::egui_shell::ui_kit::egui_button(ui, "Tukey HSD", crate::egui_shell::ui_kit::ButtonRole::Toggle, true));
        });
    });
    output.textures_delta.clear();
}

#[test]
fn dropdown_opens_below_when_it_fits_even_if_more_space_above() {
    // Trigger in lower half of an 800pt window: 440pt above vs 300pt below, 260pt popup fits below.
    assert!(!super::dropdown_opens_above(440.0, 300.0, 260.0));
    // Near bottom edge: 80pt below cannot fit 260pt and 660pt above > 80pt below -> opens above.
    assert!(super::dropdown_opens_above(660.0, 80.0, 260.0));
    // Near top edge: doesn't fit below (only 80pt) AND even less space above (40pt) -> stays below.
    assert!(!super::dropdown_opens_above(40.0, 80.0, 260.0));

    // End-to-end egui popup placement check in lower half of an 800pt screen.
    let ctx = egui::Context::default();
    ctx.set_fonts(test_font_definitions());
    Tokens::default().apply_to_ctx(&ctx);
    let mut trigger_rect = egui::Rect::NOTHING;
    let mut popup_rect = egui::Rect::NOTHING;
    for frame in 0..3 {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 800.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            ui.add_space(450.0);
            let out_dd = super::dropdown("lower_half_dropdown", "Item A").width(160.0).max_popup_height(180.0).show_ui(ui, |ui| {
                let _ = ui.add(crate::egui_shell::ui_kit::egui_button(ui, "Item A", crate::egui_shell::ui_kit::ButtonRole::Toggle, true));
                let _ = ui.add(crate::egui_shell::ui_kit::egui_button(ui, "Item B", crate::egui_shell::ui_kit::ButtonRole::Toggle, false));
            });
            trigger_rect = out_dd.response.rect;
            if frame == 0 {
                egui::Popup::open_id(&ctx, egui::Popup::default_response_id(&out_dd.response));
            }
            if frame == 2
                && let Some(p_resp) = out_dd.popup_response
            {
                popup_rect = p_resp.rect;
            }
        });
        out.textures_delta.clear();
    }
    assert!(popup_rect.is_positive(), "expected open dropdown popup rect");
    assert!(
        popup_rect.top() >= trigger_rect.bottom() - 1.0,
        "dropdown that fits below must open downward (trigger={trigger_rect:?}, popup={popup_rect:?})"
    );
}

#[test]
fn dropdown_rest_uses_input_bg_quiet_divider_hairline_and_chevron_meets_24pt() {
    fn has_rect_with(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32, stroke_col: egui::Color32) -> bool {
        fn walk(s: &egui::Shape, fill: egui::Color32, stroke_col: egui::Color32) -> bool {
            match s {
                egui::Shape::Rect(r) => r.fill == fill && r.stroke.color == stroke_col && r.stroke.width > 0.0,
                egui::Shape::Vec(v) => v.iter().any(|c| walk(c, fill, stroke_col)),
                _ => false,
            }
        }
        shapes.iter().any(|cs| walk(&cs.shape, fill, stroke_col))
    }

    for mode in crate::theme::UiThemeMode::ALL {
        let ctx = egui::Context::default();
        ctx.set_fonts(test_font_definitions());
        let tokens = Tokens::for_mode(mode);
        tokens.apply_to_ctx(&ctx);
        let mut chev_w = 0.0_f32;
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 200.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let _ = super::dropdown("quiet_dd", "Quiet").width(140.0).show_ui(ui, |_| {});
            let _ = super::dropdown("emph_dd", "Emphasized").width(140.0).emphasized_border(true).show_ui(ui, |_| {});
            chev_w = super::chevron_cell(ui, 24.0).rect.width();
        });
        let expected_rest_border = if matches!(mode, crate::theme::UiThemeMode::HighContrast) { tokens.input_border } else { tokens.divider };
        assert!(
            has_rect_with(&out.shapes, tokens.input_bg, expected_rest_border),
            "{mode:?}: default dropdown at rest must paint input_bg + quiet hairline"
        );
        assert!(
            has_rect_with(&out.shapes, tokens.input_bg, tokens.input_border),
            "{mode:?}: emphasized dropdown at rest must paint input_bg + input_border"
        );
        assert!(chev_w >= 24.0, "{mode:?}: chevron_cell width must be >= 24 pt (V4.6), got {chev_w}");
        out.textures_delta.clear();
    }
}

#[test]
fn p12_dropdown_clamps_24pt_forwards_disabled_reason_opens_on_alt_down_and_label_row_clips() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_fonts(test_font_definitions());
    let tokens = Tokens::default();
    tokens.apply_to_ctx(&ctx);

    let mut dd_h = 0.0_f32;
    let mut dis_ak_id = egui::accesskit::NodeId(0);
    let mut ctrl_left = 0.0_f32;
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 240.0))), ..Default::default() },
        |ui| {
            let out_dd = super::dropdown("p12_clamped", "Item").height(16.0).width(140.0).show_ui(ui, |_| {});
            dd_h = out_dd.response.rect.height();

            let dis_dd = super::dropdown("p12_disabled", "Locked")
                .width(140.0)
                .enabled(false)
                .disabled_reason(Some(String::from("Requires active graph")))
                .show_ui(ui, |_| {});
            dis_ak_id = dis_dd.response.id.accesskit_id();

            super::label_row(ui, "A moderately long label text", 64.0, |ui| {
                let r = ui.button("Ctrl");
                ctrl_left = r.rect.left();
            });
        },
    );
    assert!(dd_h >= tokens.metrics.min_hit_target_pt - 0.1, "dropdown height must clamp to >= 24 pt, got {dd_h}");
    let dis_node = out
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("accesskit")
        .nodes
        .iter()
        .find(|(id, _)| *id == dis_ak_id)
        .map(|(_, n)| n)
        .expect("disabled dropdown AccessKit node");
    assert_eq!(dis_node.description(), Some("Requires active graph"));

    // Verify no label text run extends over the right-hand control in `label_row`.
    for cs in &out.shapes {
        if let egui::Shape::Text(ts) = &cs.shape
            && ts.galley.job.text.starts_with("A moderately")
        {
            let clipped_right = (ts.pos.x + ts.galley.rect.width()).min(cs.clip_rect.right());
            assert!(clipped_right <= ctrl_left + 1.0, "label_row text clipped_right {clipped_right} overlapped control at {ctrl_left}");
        }
    }
    out.textures_delta.clear();

    // Alt+Down on focused dropdown opens popup and Escape closes it.
    let ctx2 = egui::Context::default();
    ctx2.set_fonts(test_font_definitions());
    tokens.apply_to_ctx(&ctx2);
    let mut trigger_id = egui::Id::NULL;
    let mut popup_open_after_alt_down = false;
    let mut popup_open_after_esc = true;
    let mut popup_child_inactive_bg = egui::Color32::RED;
    for (step, events) in [
        (0, vec![]),
        (1, vec![egui::Event::Key { key: egui::Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::ALT }]),
        (2, vec![]),
        (3, vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]),
        (4, vec![]),
    ] {
        let mut o = ctx2.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 300.0))), events, ..Default::default() },
            |ui| {
                let dd = super::dropdown("p12_kbd", "Option 1").width(140.0).show_ui(ui, |ui| {
                    popup_child_inactive_bg = ui.visuals().widgets.inactive.bg_fill;
                    let _ = ui.button("Option 1");
                });
                trigger_id = dd.response.id;
                if step == 0 {
                    ui.memory_mut(|m| m.request_focus(trigger_id));
                }
                if step == 2 {
                    popup_open_after_alt_down = dd.popup_response.is_some();
                }
                if step == 4 {
                    popup_open_after_esc = dd.popup_response.is_some();
                }
            },
        );
        o.textures_delta.clear();
    }
    assert!(popup_open_after_alt_down, "Alt+Down must open focused dropdown");
    assert_eq!(
        popup_child_inactive_bg,
        egui::Color32::TRANSPARENT,
        "dropdown popup body must restore inactive.bg_fill instead of leaking muted scroll visuals"
    );
    assert!(!popup_open_after_esc, "Escape must dismiss open dropdown");
}
