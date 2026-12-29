//! Unit tests for scrubbable unit spinners, preset-stop stepping, and relative `%` input.

use super::*;

#[test]
fn unit_conversion_roundtrips_pt_mm_and_inches() {
    let one_inch_pt = ScrubUnitKind::Inches.convert(1.0, ScrubUnitKind::Points);
    assert!((one_inch_pt - 72.0).abs() < 1e-9);

    let one_inch_mm = ScrubUnitKind::Inches.convert(1.0, ScrubUnitKind::Millimeters);
    assert!((one_inch_mm - 25.4).abs() < 1e-9);

    let roundtrip_pt = ScrubUnitKind::Millimeters.convert(one_inch_mm, ScrubUnitKind::Points);
    assert!((roundtrip_pt - 72.0).abs() < 1e-9);

    // Percent and Generic pass values unchanged across conversions.
    assert!((ScrubUnitKind::Percent.convert(42.5, ScrubUnitKind::Points) - 42.5).abs() < 1e-12);
}

#[test]
fn parse_scrub_text_supports_localized_numbers_and_unit_suffixes() {
    let de = LocalePreset::for_locale("de-DE");
    let (v, u) = parse_scrub_text_input("25,4 mm", ScrubUnitKind::Points, &de).expect("de-DE mm input");
    assert!((v - 25.4).abs() < 1e-9);
    assert_eq!(u, Some(ScrubUnitKind::Millimeters));

    let en = LocalePreset::for_locale("en-US");
    let (v2, u2) = parse_scrub_text_input("1.5in", ScrubUnitKind::Millimeters, &en).expect("en-US inch input");
    assert!((v2 - 1.5).abs() < 1e-9);
    assert_eq!(u2, Some(ScrubUnitKind::Inches));
    let in_mm = ScrubUnitKind::Inches.convert(v2, ScrubUnitKind::Millimeters);
    assert!((in_mm - 38.1).abs() < 1e-9);
}

#[test]
fn unit_badge_click_converts_committed_value_into_next_unit() {
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
    state.last_committed_value = Some(72.0);
    let cfg = ScrubUnitFieldConfig {
        widget_id: "test.width",
        label: "Width",
        command_id: None,
        min: 0.0,
        max: 720.0,
        step_per_pt: 1.0,
        decimals: 2,
        enabled: true,
        disabled_reason: None,
        allow_unit_switch: true,
        buffer_keyboard_steps: false,
        preset_stops: &[],
        z_layer: ZLayer::Workspace,
    };

    // Pass 1: locate unit badge rect on the trailing edge of the spinbutton widget.
    let mut meta = FrameInspectMeta::default();
    let mut badge_center = Pos2::ZERO;
    ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))), ..Default::default() }, |ui| {
        let _ = render_scrub_length_pt_field(ui, 72.0, &mut state, cfg, &tokens, &mut meta);
        if let Some(node) = meta.find_by_widget_id("test.width") {
            badge_center = Pos2::new(node.clipped_rect.right() - 15.0, node.clipped_rect.center().y);
        }
    })
    .drop_without_applying_deltas();
    assert!(badge_center.x > 0.0, "expected spinbutton widget in meta");

    // Pass 2: enter editing mode with 72.0 pt, then click the unit badge so text commit + unit switch happen in one frame.
    state.editing = true;
    state.draft_text = String::from("72");
    let mut committed_pt = None;
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))),
            events: vec![
                egui::Event::PointerMoved(badge_center),
                egui::Event::PointerButton {
                    pos: badge_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: badge_center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ui| {
            let out = render_scrub_length_pt_field(ui, 72.0, &mut state, cfg, &tokens, &mut meta);
            committed_pt = out.committed_value;
        },
    )
    .drop_without_applying_deltas();
    assert_eq!(state.unit, ScrubUnitKind::Millimeters, "unit badge click must cycle Points -> Millimeters");
    let last_mm = state.last_committed_value.expect("last_committed_value converted to mm");
    assert!((last_mm - 25.4).abs() < 1e-6, "72 pt must convert to 25.4 mm, got {last_mm}");
    if let Some(pt_val) = committed_pt {
        assert!((pt_val - 72.0).abs() < 1e-6, "committed pt must preserve 72.0 pt, got {pt_val}");
    }
}

#[test]
fn buffered_keyboard_steps_count_multi_press_shift_enter_space_escape_and_focus_loss() {
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
    let cfg = ScrubUnitFieldConfig {
        command_id: Some("graph.setSeries"),
        step_per_pt: 0.5,
        decimals: 1,
        allow_unit_switch: false,
        buffer_keyboard_steps: true,
        z_layer: ZLayer::Workspace,
        ..ScrubUnitFieldConfig::new("test.buffered_size", "Size", 1.0, 24.0)
    };

    let run_frame = |ctx: &egui::Context, val: f64, st: &mut ScrubUnitFieldState, c: ScrubUnitFieldConfig<'_>, events: Vec<egui::Event>| {
        let mut meta = FrameInspectMeta::default();
        let mut out_opt = None;
        let mut leftover_keys = Vec::new();
        ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))), events, ..Default::default() },
            |ui| {
                // Add a dummy focusable button at the end so Tab can move focus away.
                out_opt = Some(render_scrub_unit_field(ui, val, st, c, &tokens, &mut meta));
                let _ = ui.button("After");
                leftover_keys = ui.input(|i| {
                    i.events
                        .iter()
                        .filter_map(|e| match e {
                            egui::Event::Key { key, pressed: true, .. } => Some(*key),
                            _ => None,
                        })
                        .collect()
                });
            },
        )
        .drop_without_applying_deltas();
        (out_opt.expect("output"), leftover_keys)
    };

    let key_press = |key: Key, modifiers: egui::Modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };

    // Focus the value chip via Tab (label_btn then val_btn).
    let _ = run_frame(&ctx, 6.0, &mut state, cfg, Vec::new());
    let _ = run_frame(&ctx, 6.0, &mut state, cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);
    let _ = run_frame(&ctx, 6.0, &mut state, cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);

    // Multi-event in one frame: 2x ArrowUp (2.0 each) + 1x Shift+ArrowUp (0.2) = 4.2 * 0.5 = +2.1 -> 8.1.
    let (out1, leftover1) = run_frame(
        &ctx,
        6.0,
        &mut state,
        cfg,
        vec![
            key_press(Key::ArrowUp, egui::Modifiers::NONE),
            key_press(Key::ArrowUp, egui::Modifiers::NONE),
            key_press(Key::ArrowUp, egui::Modifiers::SHIFT),
        ],
    );
    assert!(state.stepping, "buffered arrow burst must set stepping=true");
    assert!(out1.committed_value.is_none(), "buffered arrow burst must not commit yet");
    assert!((out1.pending_step_value.expect("pending step") - 8.1).abs() < 1e-6);
    assert!((out1.display_value - 8.1).abs() < 1e-6);
    assert!(leftover1.is_empty(), "arrow keys must be consumed");

    // Enter mid-burst consumes Key::Enter, commits once, and does not open text edit.
    let (out2, leftover2) = run_frame(&ctx, 6.0, &mut state, cfg, vec![key_press(Key::Enter, egui::Modifiers::NONE)]);
    assert!(!state.stepping && !state.editing);
    assert!((out2.committed_value.expect("commit on Enter") - 8.1).abs() < 1e-6);
    assert!(leftover2.is_empty(), "Enter must be consumed mid-burst");

    // Space mid-burst also consumes Key::Space and commits once without entering text edit.
    let (out3, _) = run_frame(&ctx, 8.1, &mut state, cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
    assert!(state.stepping && out3.committed_value.is_none());
    let (out4, leftover4) = run_frame(&ctx, 8.1, &mut state, cfg, vec![key_press(Key::Space, egui::Modifiers::NONE)]);
    assert!(!state.stepping && !state.editing);
    assert!((out4.committed_value.expect("commit on Space") - 9.1).abs() < 1e-6);
    assert!(leftover4.is_empty(), "Space must be consumed mid-burst");

    // Escape mid-burst consumes Key::Escape, reverts display to anchor, sets step_cancelled=true, 0 commits.
    let _ = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
    assert!(state.stepping);
    let (out5, leftover5) = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::Escape, egui::Modifiers::NONE)]);
    assert!(!state.stepping);
    assert!(out5.step_cancelled);
    assert!(out5.committed_value.is_none());
    assert!((out5.display_value - 9.1).abs() < 1e-6);
    assert!(leftover5.is_empty(), "Escape must be consumed mid-burst");

    // Stepping back to anchor + Enter commits nothing (no-op).
    // Focus stays on value chip after Escape because focus lock captured Escape mid-burst.
    let _ = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
    let _ = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::ArrowDown, egui::Modifiers::NONE)]);
    let (out6, _) = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::Enter, egui::Modifiers::NONE)]);
    assert!(!state.stepping && out6.committed_value.is_none());

    // Focus loss (Tab away) mid-burst commits once.
    let _ = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
    assert!(state.stepping);
    let (out7, _) = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);
    assert!(!state.stepping);
    assert!((out7.committed_value.expect("commit on focus loss") - 10.1).abs() < 1e-6);

    // Unbuffered default (`buffer_keyboard_steps: false`) commits immediately on arrow press.
    let mut unbuf_state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
    let unbuf_cfg = ScrubUnitFieldConfig { buffer_keyboard_steps: false, ..cfg };
    let ctx2 = egui::Context::default();
    let _ = run_frame(&ctx2, 5.0, &mut unbuf_state, unbuf_cfg, Vec::new());
    let _ = run_frame(&ctx2, 5.0, &mut unbuf_state, unbuf_cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);
    let _ = run_frame(&ctx2, 5.0, &mut unbuf_state, unbuf_cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);
    let (out_unbuf, _) = run_frame(&ctx2, 5.0, &mut unbuf_state, unbuf_cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
    assert!(!unbuf_state.stepping);
    assert!((out_unbuf.committed_value.expect("immediate commit when unbuffered") - 6.0).abs() < 1e-6);
}

#[test]
fn step_to_multiple_snaps_cleanly_and_guards_degenerate_inputs() {
    assert!((step_to_multiple(1.0, 0.5, 1.0) - 1.5).abs() < 1e-12);
    assert!((step_to_multiple(1.2, 0.5, 1.0) - 1.5).abs() < 1e-12);
    assert!((step_to_multiple(1.2, 0.5, -1.0) - 1.0).abs() < 1e-12);
    assert!((step_to_multiple(1.0, 0.5, -1.0) - 0.5).abs() < 1e-12);
    // Near-multiple float noise must advance rather than stall.
    assert!((step_to_multiple(1.5 - 1e-12, 0.5, 1.0) - 2.0).abs() < 1e-12);
    assert!((step_to_multiple(0.5 + 1e-12, 0.5, -1.0) - 0.0).abs() < 1e-12);

    // Degenerate inputs (Pitfall #22): NaN, Inf, zero, negative, subnormal step.
    assert!(step_to_multiple(f64::NAN, 0.5, 1.0).is_nan());
    assert_eq!(step_to_multiple(2.0, 0.0, 1.0), 2.0);
    assert_eq!(step_to_multiple(2.0, -0.5, 1.0), 2.0);
    assert_eq!(step_to_multiple(2.0, f64::NAN, 1.0), 2.0);
    assert_eq!(step_to_multiple(2.0, 5e-324, 1.0), 2.0);
    assert_eq!(step_to_multiple(2.0, 0.5, 0.0), 2.0);
}

#[test]
fn step_through_stops_hits_presets_skips_duplicate_displays_and_bounds_steps() {
    let never_same = |a: f64, b: f64| (a - b).abs() < 1e-12;
    // Stroke width stops: 0.25 -> 0.5 -> 0.75 -> 1.0 -> 1.5 -> 2.0
    assert!((step_through_stops(0.5, 0.5, 1, STROKE_WIDTH_STOPS, never_same) - 0.75).abs() < 1e-12);
    assert!((step_through_stops(0.5, 0.5, 2, STROKE_WIDTH_STOPS, never_same) - 1.0).abs() < 1e-12);
    assert!((step_through_stops(1.0, 0.5, 1, STROKE_WIDTH_STOPS, never_same) - 1.5).abs() < 1e-12);
    assert!((step_through_stops(1.0, 0.5, -1, STROKE_WIDTH_STOPS, never_same) - 0.75).abs() < 1e-12);

    // Duplicate display strings are skipped (e.g. 1-decimal display formats both 0.21 and 0.24 as "0.2").
    let same_1dec = |a: f64, b: f64| format!("{a:.1}") == format!("{b:.1}");
    let stops_with_dup = &[0.21, 0.24, 0.5];
    assert!((step_through_stops(0.21, 0.5, 1, stops_with_dup, same_1dec) - 0.5).abs() < 1e-12);

    // Step count is strictly bounded to MAX_STEP_COUNT (1,000), including i32::MAX / i32::MIN.
    let bounded_up = step_through_stops(0.0, 1.0, i32::MAX, &[], never_same);
    assert!((bounded_up - f64::from(MAX_STEP_COUNT)).abs() < 1e-9);
    let bounded_down = step_through_stops(0.0, 1.0, i32::MIN, &[], never_same);
    assert!((bounded_down + f64::from(MAX_STEP_COUNT)).abs() < 1e-9);

    // Degenerate guards.
    assert_eq!(step_through_stops(2.0, 0.0, 3, STROKE_WIDTH_STOPS, never_same), 2.0);
    assert_eq!(step_through_stops(2.0, 5e-324, 3, STROKE_WIDTH_STOPS, never_same), 2.0);
    assert_eq!(step_through_stops(2.0, f64::NAN, 3, STROKE_WIDTH_STOPS, never_same), 2.0);
    assert_eq!(step_through_stops(2.0, 0.5, 0, STROKE_WIDTH_STOPS, never_same), 2.0);
}

#[test]
fn parse_relative_percent_draft_supports_dot_and_comma_locales_and_clamps() {
    let en = LocalePreset::for_locale("en-US");
    let de = LocalePreset::for_locale("de-DE");

    // dot_comma locale
    assert!((parse_relative_percent_draft("50%", 8.0, &en, 0.5, 24.0).expect("en 50%") - 4.0).abs() < 1e-12);
    assert!((parse_relative_percent_draft("125.5%", 8.0, &en, 0.5, 24.0).expect("en 125.5%") - 10.04).abs() < 1e-12);

    // comma_semicolon locale (Pitfall #17)
    assert!((parse_relative_percent_draft("50%", 8.0, &de, 0.5, 24.0).expect("de 50%") - 4.0).abs() < 1e-12);
    assert!((parse_relative_percent_draft("125,5%", 8.0, &de, 0.5, 24.0).expect("de 125,5%") - 10.04).abs() < 1e-12);
    assert!((parse_relative_percent_draft(" 75,25 % ", 4.0, &de, 0.5, 24.0).expect("de 75,25%") - 3.01).abs() < 1e-12);

    // Clamping to [min, max]
    assert!((parse_relative_percent_draft("500%", 10.0, &en, 1.0, 24.0).expect("clamped hi") - 24.0).abs() < 1e-12);
    assert!((parse_relative_percent_draft("1%", 10.0, &en, 1.0, 24.0).expect("clamped lo") - 1.0).abs() < 1e-12);

    // Non-percent or malformed inputs return None
    assert!(parse_relative_percent_draft("50", 8.0, &en, 0.5, 24.0).is_none());
    assert!(parse_relative_percent_draft("%", 8.0, &en, 0.5, 24.0).is_none());
    assert!(parse_relative_percent_draft("50%", f64::NAN, &en, 0.5, 24.0).is_none());
}

#[test]
fn scrub_unit_field_commits_relative_percent_draft_and_steps_through_preset_stops() {
    let ctx = egui::Context::default();
    let tokens = Tokens { locale: "de", ..Tokens::default() };

    // 1. Typing "125,5%" in a Points field starting at 8.0 commits 10.04 pt.
    let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
    state.drag_anchor_value = 8.0;
    state.editing = true;
    state.draft_text = String::from("125,5%");
    let cfg = ScrubUnitFieldConfig {
        step_per_pt: 0.25,
        decimals: 2,
        preset_stops: STROKE_WIDTH_STOPS,
        z_layer: ZLayer::Workspace,
        ..ScrubUnitFieldConfig::new("test.rel_pct", "Width", 0.25, 24.0)
    };
    let key_press = |key: Key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    let mut committed = None;
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))),
            events: vec![key_press(Key::Enter)],
            ..Default::default()
        },
        |ui| {
            let mut meta = FrameInspectMeta::default();
            let out = render_scrub_unit_field(ui, 8.0, &mut state, cfg, &tokens, &mut meta);
            committed = out.committed_value;
        },
    )
    .drop_without_applying_deltas();
    assert!((committed.expect("relative percent commit") - 10.04).abs() < 1e-6);

    // 2. Typing "50%" in a Percent field starting at 80.0 commits literal 50.0 (not 40.0).
    let mut pct_state = ScrubUnitFieldState::new(ScrubUnitKind::Percent);
    pct_state.drag_anchor_value = 80.0;
    pct_state.editing = true;
    pct_state.draft_text = String::from("50%");
    let pct_cfg = ScrubUnitFieldConfig {
        allow_unit_switch: false,
        z_layer: ZLayer::Workspace,
        ..ScrubUnitFieldConfig::new("test.literal_pct", "Opacity", 0.0, 100.0)
    };
    let mut pct_committed = None;
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))),
            events: vec![key_press(Key::Enter)],
            ..Default::default()
        },
        |ui| {
            let mut meta = FrameInspectMeta::default();
            let out = render_scrub_unit_field(ui, 80.0, &mut pct_state, pct_cfg, &tokens, &mut meta);
            pct_committed = out.committed_value;
        },
    )
    .drop_without_applying_deltas();
    assert!((pct_committed.expect("literal percent commit") - 50.0).abs() < 1e-6);

    // 3. ArrowUp with STROKE_WIDTH_STOPS from 0.5 lands on 0.75.
    let ctx2 = egui::Context::default();
    let mut stop_state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
    let stop_cfg = ScrubUnitFieldConfig {
        step_per_pt: 0.25,
        decimals: 2,
        allow_unit_switch: false,
        preset_stops: STROKE_WIDTH_STOPS,
        z_layer: ZLayer::Workspace,
        ..ScrubUnitFieldConfig::new("test.stroke_stops", "Stroke", 0.25, 8.0)
    };
    let run_stop = |events: Vec<egui::Event>, val: f64, st: &mut ScrubUnitFieldState| {
        let mut out_val = None;
        ctx2.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))), events, ..Default::default() },
            |ui| {
                let mut meta = FrameInspectMeta::default();
                out_val = render_scrub_unit_field(ui, val, st, stop_cfg, &tokens, &mut meta).committed_value;
            },
        )
        .drop_without_applying_deltas();
        out_val
    };
    let _ = run_stop(Vec::new(), 0.5, &mut stop_state);
    let _ = run_stop(vec![key_press(Key::Tab)], 0.5, &mut stop_state);
    let _ = run_stop(vec![key_press(Key::Tab)], 0.5, &mut stop_state);
    let stepped = run_stop(vec![key_press(Key::ArrowUp)], 0.5, &mut stop_state).expect("stepped to preset stop");
    assert!((stepped - 0.75).abs() < 1e-6, "expected 0.5 -> 0.75 via STROKE_WIDTH_STOPS, got {stepped}");
}

#[test]
fn p5_unit_spinner_wires_unit_meta_child_a11y_no_drag_focus_ring_and_invalid_alert() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let tokens = Tokens::default();
    let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
    let cfg = ScrubUnitFieldConfig {
        widget_id: "p5.width",
        label: "Width",
        command_id: None,
        min: 1.0,
        max: 500.0,
        step_per_pt: 1.0,
        decimals: 1,
        enabled: true,
        disabled_reason: None,
        allow_unit_switch: true,
        buffer_keyboard_steps: false,
        preset_stops: &[],
        z_layer: ZLayer::ModalDialog,
    };

    // Frame 1: dragging without focus must NOT paint a 2 pt focus_ring stroke, and unit button must record meta + a11y label.
    state.dragging = true;
    let mut meta = FrameInspectMeta::default();
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 100.0))), ..Default::default() },
        |ui| {
            let _ = render_scrub_unit_field(ui, 12.0, &mut state, cfg, &tokens, &mut meta);
        },
    );
    let unit_entry = meta.find_by_widget_id("p5.width.unit").expect("unit_btn must record FrameInspectMeta");
    assert_eq!(unit_entry.role, "button");
    let ak_nodes = &out.platform_output.accesskit_update.as_ref().expect("accesskit").nodes;
    let unit_ak = ak_nodes.iter().find(|(id, _)| *id == unit_entry.accesskit_id).map(|(_, n)| n).expect("unit_btn AccessKit node");
    assert!(unit_ak.label().is_some_and(|l| l.contains("Width")), "unit_btn AccessKit label must reference field: {:?}", unit_ak.label());

    fn has_focus_ring_stroke(s: &egui::Shape, col: egui::Color32, width: f32) -> bool {
        match s {
            egui::Shape::Rect(r) => r.stroke.color == col && (r.stroke.width - width).abs() < 0.25,
            egui::Shape::Vec(v) => v.iter().any(|c| has_focus_ring_stroke(c, col, width)),
            _ => false,
        }
    }
    assert!(
        !out.shapes.iter().any(|cs| has_focus_ring_stroke(&cs.shape, tokens.focus_ring, tokens.metrics.stroke_focus_pt)),
        "dragging unfocused spinner must not reuse 2 pt focus_ring stroke (V6.4)"
    );
    out.textures_delta.clear();
    state.dragging = false;

    // Frame 2: submitting invalid typed text must surface an inline alert (`p5.width.error`) with Role::Alert + Live::Polite.
    state.editing = true;
    state.draft_text = String::from("not-a-number");
    let mut meta2 = FrameInspectMeta::default();
    let mut out2 = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
            events: vec![egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            ..Default::default()
        },
        |ui| {
            let _ = render_scrub_unit_field(ui, 12.0, &mut state, cfg, &tokens, &mut meta2);
        },
    );
    out2.textures_delta.clear();

    // Subsequent frame displays the persisted invalid-input alert.
    let mut meta3 = FrameInspectMeta::default();
    let mut out3 = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))), ..Default::default() },
        |ui| {
            let _ = render_scrub_unit_field(ui, 12.0, &mut state, cfg, &tokens, &mut meta3);
        },
    );
    let err_entry = meta3.find_by_widget_id("p5.width.error").expect("invalid typed input must surface inline error alert");
    assert_eq!(err_entry.role, "alert");
    let ak_err = out3
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("accesskit")
        .nodes
        .iter()
        .find(|(id, _)| *id == err_entry.accesskit_id)
        .map(|(_, n)| n)
        .expect("alert AccessKit node");
    assert_eq!(ak_err.role(), egui::accesskit::Role::Alert);
    assert_eq!(ak_err.live(), Some(egui::accesskit::Live::Polite));
    out3.textures_delta.clear();
}

#[test]
fn invalid_value_message_is_localized_and_stays_with_its_sheet_and_value() {
    let ctx = egui::Context::default();
    let tokens = Tokens { locale: "de", ..Tokens::default() };
    let cfg = ScrubUnitFieldConfig::new("test.shared_width", "Breite", 0.0, 100.0);
    let error_shown = |owner: &str, value: f64, state: &mut ScrubUnitFieldState, events: Vec<egui::Event>| -> Option<String> {
        let mut label = None;
        ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 120.0))), events, ..Default::default() },
            |ui| {
                set_scrub_owner_scope(ui.ctx(), owner);
                let mut meta = FrameInspectMeta::default();
                let _ = render_scrub_unit_field(ui, value, state, cfg, &tokens, &mut meta);
                label = meta.find_by_widget_id("test.shared_width.error").map(|e| e.label.clone());
            },
        )
        .drop_without_applying_deltas();
        label
    };
    let enter = || vec![egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
    let expected = Some(String::from("Breite: ungültiger Wert `zwölf`."));
    let type_invalid = || {
        let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
        state.editing = true;
        state.draft_text = String::from("zwölf");
        state
    };

    let mut state = type_invalid();
    assert_eq!(error_shown("graph-1", 8.0, &mut state, enter()), expected);
    assert_eq!(error_shown("graph-1", 8.0, &mut state, Vec::new()), expected, "the message stays until something changes");
    assert_eq!(error_shown("graph-2", 8.0, &mut state, Vec::new()), None, "another sheet must not inherit the message");
    assert_eq!(error_shown("graph-1", 8.0, &mut state, Vec::new()), None, "the dropped message must not come back");

    let mut state = type_invalid();
    assert_eq!(error_shown("graph-1", 8.0, &mut state, enter()), expected);
    assert_eq!(error_shown("graph-1", 9.0, &mut state, Vec::new()), None, "a changed value must clear the message");
}

#[test]
fn cb_1525_unedited_focus_and_blur_on_1_25pt_spinner_does_not_commit() {
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let cfg = ScrubUnitFieldConfig { decimals: 1, step_per_pt: 0.25, ..ScrubUnitFieldConfig::new("cb1525.stroke", "Stroke", 0.25, 6.0) };
    let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);

    // Enter editing on 1.25 pt (displays rounded "1.2" at 1 decimal).
    let mut meta1 = FrameInspectMeta::default();
    let mut out1 = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))), ..Default::default() },
        |ui| {
            let res = render_scrub_unit_field(ui, 1.25, &mut state, cfg, &tokens, &mut meta1);
            assert!(res.committed_value.is_none());
        },
    );
    out1.textures_delta.clear();
    let rect = meta1.find_by_widget_id("cb1525.stroke").expect("spinner chip").clipped_rect;
    let center = rect.center();

    // Click to enter text editing (populates draft_text & opened_draft_text).
    let mut out2 = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
            events: vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
            ..Default::default()
        },
        |ui| {
            let mut meta = FrameInspectMeta::default();
            let res = render_scrub_unit_field(ui, 1.25, &mut state, cfg, &tokens, &mut meta);
            assert!(res.committed_value.is_none());
        },
    );
    out2.textures_delta.clear();
    assert!(state.editing, "click must enter text-editing mode");

    // Render focused editor frame, then blur by pressing Escape or clicking outside without typing.
    let mut out3 = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))), ..Default::default() },
        |ui| {
            let mut meta = FrameInspectMeta::default();
            let res = render_scrub_unit_field(ui, 1.25, &mut state, cfg, &tokens, &mut meta);
            assert!(res.committed_value.is_none());
        },
    );
    out3.textures_delta.clear();

    let outside = egui::pos2(340.0, 100.0);
    let mut committed = None;
    let mut out4 = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
            events: vec![
                egui::Event::PointerMoved(outside),
                egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
            ..Default::default()
        },
        |ui| {
            let mut meta = FrameInspectMeta::default();
            let res = render_scrub_unit_field(ui, 1.25, &mut state, cfg, &tokens, &mut meta);
            committed = res.committed_value;
        },
    );
    out4.textures_delta.clear();
    assert!(!state.editing, "outside click must blur text editor");
    assert_eq!(committed, None, "CB-1525: blurring an unedited 1.25 pt spinner must not commit rounded value");
}

#[test]
fn wrapped_label_row_keeps_its_height_when_scrolled_off_screen() {
    let tokens = Tokens::default();
    let cfg = ScrubUnitFieldConfig {
        widget_id: "test.wrapped",
        label: "Outline thickness",
        command_id: None,
        min: 0.0,
        max: 10.0,
        step_per_pt: 0.1,
        decimals: 2,
        enabled: true,
        disabled_reason: None,
        allow_unit_switch: false,
        buffer_keyboard_steps: false,
        preset_stops: &[],
        z_layer: ZLayer::Workspace,
    };
    let height_at = |top: f32| {
        let ctx = egui::Context::default();
        let mut meta = FrameInspectMeta::default();
        let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
        let mut height = 0.0;
        let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(220.0, 120.0));
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            let row = egui::Rect::from_min_size(Pos2::new(0.0, top), Vec2::new(220.0, 200.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
                height = render_scrub_unit_field(ui, 1.0, &mut state, cfg, &tokens, &mut meta).response.rect.height();
            });
        })
        .drop_without_applying_deltas();
        height
    };
    let on_screen = height_at(10.0);
    assert!(on_screen > tokens.metrics.min_hit_target_pt, "label must wrap for this test, got {on_screen}");
    assert!((height_at(400.0) - on_screen).abs() < 0.01);
}

#[test]
fn unit_badge_click_while_editing_syncs_opened_draft_text_even_when_dirty() {
    let ctx = egui::Context::default();
    let tokens = Tokens::default();
    let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
    let cfg = ScrubUnitFieldConfig {
        widget_id: "test.badge_dirty",
        label: "Bleed",
        command_id: None,
        min: 0.0,
        max: 100.0,
        step_per_pt: 0.5,
        decimals: 2,
        enabled: true,
        disabled_reason: None,
        allow_unit_switch: true,
        buffer_keyboard_steps: false,
        preset_stops: &[],
        z_layer: ZLayer::ModalDialog,
    };

    // Frame 1: measure unit badge rect.
    let mut meta = FrameInspectMeta::default();
    let mut badge_center = Pos2::ZERO;
    ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))), ..Default::default() }, |ui| {
        let _ = render_scrub_unit_field(ui, 3.125, &mut state, cfg, &tokens, &mut meta);
        if let Some(node) = meta.find_by_widget_id("test.badge_dirty.unit") {
            badge_center = node.clipped_rect.center();
        }
    })
    .drop_without_applying_deltas();
    assert!(badge_center.x > 0.0, "expected unit badge widget in meta");

    // Frame 2: simulate dirty editing state (without text editor having had focus to fire lost_focus)
    // and click the unit badge: both `draft_text` and `opened_draft_text` must sync to the new unit.
    state.editing = true;
    state.opened_draft_text = String::from("3.12");
    state.draft_text = String::from("3.99");
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))),
            events: vec![
                egui::Event::PointerMoved(badge_center),
                egui::Event::PointerButton {
                    pos: badge_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: badge_center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ui| {
            let _ = render_scrub_unit_field(ui, 3.125, &mut state, cfg, &tokens, &mut meta);
        },
    )
    .drop_without_applying_deltas();
    assert_eq!(state.unit, ScrubUnitKind::Millimeters);
    assert!(state.editing, "expected spinner to remain editing when text box had no prior focus");
    assert_eq!(
        state.opened_draft_text, state.draft_text,
        "unit badge click overwriting draft_text must also sync opened_draft_text to prevent phantom blur commits"
    );
}
