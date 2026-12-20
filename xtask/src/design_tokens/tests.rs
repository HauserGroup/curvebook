use super::{
    DesignTokenScanReport, MAX_RAW_HOVER_TOOLTIPS, TOKENS_MOD_REL, TOOLTIPS_MOD_REL, check_stale_whole_file_exemptions, enforce_ceilings,
    scan_sources,
};

#[test]
fn counts_raw_colors_sizes_exemptions_tokens_mod_and_rust_lex_forms() {
    let widget = concat!(
        "#[cfg(test)]\nmod tests;\npub fn w() {\n  /* Color32::from_rgb(1, 2, 3); vec2(9.0, 9.0); */\n  let _q = '\"';\n",
        "  let _c1 = Color32 :: from_rgb (10, 20, 30);\n  let _c2 = Color32::from_black_alpha(32);\n  let _c3 = Color32::from_hex(\"#123456\");\n",
        "  let _c4 = Color32::WHITE;\n  let _c5 = Rgba8 { r: 10, g: 20, b: 30, a: 255 };\n  let _ok_t = Color32::TRANSPARENT;\n",
        "  let _ok_ex = Color32::from_rgb(1, 2, 3); // design-token-",
        "exempt: crosshair\n",
        "  let _s1 = egui::vec2(14.0, 28.0);\n  let _s2 = vec2((14.0), (28.0));\n  let _s3 = vec2(14 as f32, 28 as f32);\n",
        "  let _s4 = Vec2::splat(16.0);\n  let _s5 = Vec2 { x: 12.0, y: 24.0 };\n  let _s6 = Vec2::new(\n    1_000.0,\n    2_500.0,\n  );\n",
        "  let _ok_tok = egui::vec2(tokens.a, tokens.b);\n  let _ok_zero = Vec2::new(0.0, 0.0);\n  let _ok_zstruct = Vec2 { x: 0.0, y: 0.0 };\n  let _ok_zsplat = Vec2::splat(0.0);\n}\n",
        "#[cfg(test)]\nmod inline_t { fn t() { let _ = Color32::from_rgb(1,2,3); let _ = vec2(9.0,9.0); } }\n",
    );
    let tokens_src = concat!(
        "pub const fn bridge(r: u8, g: u8, b: u8) { let _ = Color32::from_rgb(r, g, b); } // design-token-",
        "exempt: bridge\n",
        "pub fn bad1() { let _ = Color32::from_rgb(12, 34, 56); } // design-token-",
        "exempt: fake\n",
        "pub fn bad2() { let _ = Color32::from_hex(\"#ffffff\"); }\n",
        "pub fn bad3() { let _ = Rgba8 { r: 1, g: 2, b: 3, a: 255 }; }\n",
        "pub fn bad4() { let _ = Color32::WHITE; }\n",
        "pub fn bad_sz() { let _ = vec2(14.0, 28.0); } // design-token-",
        "exempt:\n",
    );
    let report = scan_sources(&[
        (String::from("crates/ui-egui/src/egui_shell/sample.rs"), widget.to_owned()),
        (String::from("crates/ui-egui/src/theme.rs"), String::from("fn s() { let _ = Rgba8::rgb(1,2,3); }")),
        (String::from("crates/ui-egui/src/dialogs/tests.rs"), String::from("#[cfg(test)] fn f() { let _ = Rgba8::rgb(9,9,9); }")),
        (String::from(TOKENS_MOD_REL), tokens_src.to_owned()),
    ]);
    assert_eq!((report.raw_colors, report.raw_size_pairs, report.tokens_mod_raw_colors, report.invalid_exemptions.len()), (5, 7, 4, 1));
    assert!(report.stale_exemptions.is_empty(), "{:?}", report.stale_exemptions);
    let err = enforce_ceilings(&report, 4, 6).unwrap_err();
    for needle in
        [TOKENS_MOD_REL, "requires a non-empty reason", "raw UI colour count 5 exceeds ceiling 4", "raw UI size-pair count 7 exceeds ceiling 6"]
    {
        assert!(err.contains(needle), "missing `{needle}` in: {err}");
    }
}

#[test]
fn r20_16_flags_unconstrained_area_set_min_width_and_adhoc_menu_areas() {
    let bad_min_width =
        "pub fn f(ctx: &egui::Context) { let _ = egui::Area::new(egui::Id::unique(\"a\")).show(ctx, |ui| { ui.set_min_width(184.0); }); }\n";
    let bad_split = "pub fn f(ctx: &egui::Context) { let a = Area::new(Id::unique(\"b\")); a.show(ctx, |ui| { ui.set_min_width(210.0); }); }\n";
    let bad_multi = "pub fn f(ctx: &egui::Context) { let a = egui::Area::new(Id::unique(\"b2\")); let x = 1; let y = 2; a.show(ctx, |ui| { ui.set_min_width(210.0); }); }\n";
    let bad_z = "pub fn f(ctx: &egui::Context) { let _ = egui::Area::new(Id::unique(\"c\")).show(ctx, |ui| { ui.set_width(200.0); let _z = ZLayer::ContextMenu; }); }\n";
    let ok_b = "pub fn f(ctx: &egui::Context) { let _ = egui::Area::new(Id::unique(\"d\")).show(ctx, |ui| { ui.set_min_width(180.0); ui.set_max_width(240.0); }); let _ = egui::Area::new(Id::unique(\"e\")).show(ctx, |ui| { ui.set_width(200.0); }); }\n";
    let ok_ex = format!(
        "// {} verified\npub fn f(ctx: &egui::Context) {{ let _ = egui::Area::new(Id::unique(\"f\")).show(ctx, |ui| {{ ui.set_min_width(180.0); }}); }}\n",
        concat!("popup-size-", "exempt:")
    );
    let bad_ex = format!(
        "// {}\npub fn f(ctx: &egui::Context) {{ let _ = egui::Area::new(Id::unique(\"g\")).show(ctx, |ui| {{ ui.set_width(180.0); }}); }}\n",
        concat!("popup-size-", "exempt")
    );

    let bad_nested = "pub fn f(ctx: &egui::Context, open: bool) { let a = egui::Area::new(Id::unique(\"n1\")); if open { a.show(ctx, |ui| { ui.set_min_width(210.0); }); } }\n";
    let ok_shadowed = "pub fn f(ctx: &egui::Context, open: bool) { let a = egui::Area::new(Id::unique(\"n2\")); if open { let a = MyWidget::new(); a.show(ctx, |ui| { ui.set_min_width(210.0); }); } }\n";

    let report = scan_sources(&[
        (String::from("crates/ui-egui/src/egui_shell/bad_one.rs"), bad_min_width.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/bad_two.rs"), bad_split.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/bad_multi.rs"), bad_multi.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/bad_nested.rs"), bad_nested.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/bad_three.rs"), bad_z.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/ok_bounded.rs"), ok_b.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/ok_shadowed.rs"), ok_shadowed.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/ok_exempt.rs"), ok_ex),
        (String::from("crates/ui-egui/src/egui_shell/bad_exempt.rs"), bad_ex),
        (String::from("crates/ui-kit/src/widgets/action_menu.rs"), bad_min_width.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/widgets.rs"), bad_min_width.to_owned()),
    ]);
    // 6 hits: the 5 bad_* files plus removed `egui_shell/widgets.rs` (only `action_menu.rs` remains exempt).
    assert_eq!((report.unconstrained_area_popups.len(), report.invalid_popup_exemptions.len()), (6, 1));
    assert!(report.stale_popup_exemptions.is_empty(), "{:?}", report.stale_popup_exemptions);
    assert!(report.unconstrained_area_popups.iter().any(|h| h.contains("bad_nested.rs")), "{report:?}");
    assert!(!report.unconstrained_area_popups.iter().any(|h| h.contains("ok_shadowed.rs")), "{report:?}");
    let err = enforce_ceilings(&report, 100, 100).unwrap_err();
    assert!(err.contains("unconstrained `egui::Area::new` popup anti-pattern"), "{err}");
    assert!(err.contains("malformed popup-size exemption"), "{err}");
}

#[test]
fn r20_14_flags_unauthorized_blue_foreground_text_outside_link_button() {
    let bad = concat!(
        "pub fn b(ui: &mut egui::Ui, tokens: &Tokens) {\n",
        "  let _ = ui.label(egui::RichText::new(\"x\").color(tokens.accent));\n",
        "  ui.colored_label(tokens.link_blue, \"y\");\n",
        "  let _ = egui::TextFormat::simple(egui::FontId::proportional(12.0), tokens.accent);\n",
        "  let _ = CellTextStyle::plain(egui::FontId::proportional(12.0), tokens.accent, egui::Align::LEFT);\n",
        "  ui.painter().text(pos, egui::Align2::LEFT_TOP, \"z\", font, tokens.accent);\n",
        "  let _ = ClippedTextSpec { color: tokens.accent };\n",
        "  let _ = tokens.text_link;\n",
        "  let (_, sc) = match 1 { 0 => (\"a\", tokens.link_blue), _ => (\"b\", tokens.warning) };\n",
        "  let _ = ui.label(egui::RichText::new(\"ind\").color(sc));\n",
        "}\n",
    );
    let bad_indirect = concat!(
        "pub fn b(ui: &mut egui::Ui, tokens: &Tokens) {\n",
        "  let (_, sc) = (\"a\", tokens.link_blue);\n",
        "  let _ = ui.label(egui::RichText::new(\"ind\").color(sc));\n",
        "}\n",
    );
    let ok = concat!(
        "pub fn good(ui: &mut egui::Ui, tokens: &Tokens) {\n",
        "  ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, tokens.accent), StrokeKind::Inside);\n",
        "  let _ = egui::RichText::new(\"cta\").color(tokens.on_accent);\n",
        "  let _ = egui::RichText::new(\"sel\").color(tokens.selected_accent_text());\n",
        "  let (_bg, _border, txt) = (tokens.active_bg, tokens.accent, tokens.text_primary);\n",
        "  let _ = ui.label(egui::RichText::new(\"ok\").color(txt));\n",
        "  let c = non_blue_text_color(tokens.link_blue, tokens);\n",
        "  let _ = ui.label(egui::RichText::new(\"ok2\").color(c));\n",
        "}\n",
    );
    let ok_link_kit = "pub(crate) fn link_button(tokens: &Tokens) { let _ = RichText::new(\"l\").color(tokens.text_link); }\n";
    let ok_ex = format!(
        "pub fn ex(ui: &mut egui::Ui, tokens: &Tokens) {{\n  let _ = ui.label(egui::RichText::new(\"e\").color(tokens.accent)); // {} verified\n}}\n",
        concat!("blue-text-", "exempt:")
    );
    let bad_ex = format!("// {}\npub fn bx() {{}}\n", concat!("blue-text-", "exempt"));

    let report = scan_sources(&[
        (String::from("crates/ui-egui/src/egui_shell/bad_blue.rs"), bad.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/trailing_studio/results_interpret.rs"), bad_indirect.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/import_wizard.rs"), bad_indirect.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/ok_blue.rs"), ok.to_owned()),
        (String::from("crates/ui-kit/src/widgets/mod.rs"), ok_link_kit.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/ok_ex.rs"), ok_ex),
        (String::from("crates/ui-egui/src/egui_shell/bad_ex.rs"), bad_ex),
    ]);
    assert_eq!((report.unauthorized_blue_text.len(), report.invalid_blue_exemptions.len()), (10, 1), "{report:?}");
    assert!(report.stale_blue_exemptions.is_empty(), "{:?}", report.stale_blue_exemptions);
    let err = enforce_ceilings(&report, 100, 100).unwrap_err();
    assert!(err.contains("unauthorized blue foreground text outside `ui_kit::link_button`"), "{err}");
    assert!(err.contains("malformed blue-text exemption"), "{err}");
}

#[test]
fn flags_raw_font_size_literals_and_honors_exemptions() {
    let bad = concat!(
        "pub fn f(tokens: &Tokens, fam: egui::FontFamily) {\n",
        "  let _a = egui::FontId::proportional(12.0);\n",
        "  let _b = FontId::monospace(9.0);\n",
        "  let _c = FontId::new(10.5, fam);\n",
        "  let _d = egui::RichText::new(\"hi\").size(11.0);\n",
        "  let _e = RichText::new(\"hi\").strong().size(12.0);\n",
        "}\n",
    );
    let ok = format!(
        concat!(
            "pub fn ok(tokens: &Tokens, r: egui::Rect) {{\n",
            "  let _a = egui::FontId::proportional(tokens.metrics.font_ui_body_pt);\n",
            "  let _b = egui::RichText::new(\"hi\").size(tokens.metrics.font_ui_small_pt);\n",
            "  let _c = r.size();\n",
            "  let _d = egui::FontId::monospace(9.0); // {} ruler tick\n",
            "}}\n",
        ),
        concat!("design-token-", "exempt:")
    );
    let report = scan_sources(&[
        (String::from("crates/ui-egui/src/egui_shell/bad_font.rs"), bad.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/ok_font.rs"), ok),
    ]);
    assert_eq!(report.raw_font_sizes.len(), 5, "{report:?}");
    assert!(report.stale_exemptions.is_empty(), "{:?}", report.stale_exemptions);
    let err = enforce_ceilings(&report, 100, 100).unwrap_err();
    assert!(err.contains("raw UI font-size literal(s) detected"), "{err}");
}

#[test]
fn r29_7_forbids_raw_singleline_text_edit_outside_ui_kit() {
    let bad = "pub fn f(ui: &mut egui::Ui, s: &mut String) { ui.add(egui::TextEdit::singleline(s)); }\n";
    let bad_short = "pub fn g(ui: &mut egui::Ui, s: &mut String) { ui.add(TextEdit::singleline(s)); }\n";
    let ok_kit = "pub fn singleline_text_edit(s: &mut String) -> egui::TextEdit { egui::TextEdit::singleline(s) }\n";
    let report = scan_sources(&[
        (String::from("crates/ui-egui/src/egui_shell/bad_te.rs"), bad.to_owned()),
        (String::from("crates/ui-egui/src/egui_shell/bad_te_short.rs"), bad_short.to_owned()),
        (String::from("crates/ui-kit/src/widgets/mod.rs"), ok_kit.to_owned()),
    ]);
    assert_eq!(report.raw_singleline_text_edits.len(), 2, "{report:?}");
    let err = enforce_ceilings(&report, 100, 100).unwrap_err();
    assert!(err.contains("raw `egui::TextEdit::singleline` outside `ui_kit::singleline_text_edit`"), "{err}");
}

#[test]
fn if_let_does_not_leak_blue_taint_across_blocks() {
    // CB-507: `if let` / `while let` must not scan past the block body into subsequent statements.
    let src = concat!(
        "pub fn f(ui: &mut egui::Ui, opt: Option<Color32>, tokens: &Tokens) {\n",
        "  if let Some(c) = opt { let _ = tokens.accent; }\n",
        "  let c = tokens.text_primary;\n",
        "  ui.colored_label(c, \"safe\");\n",
        "}\n",
    );
    let report = scan_sources(&[(String::from("crates/ui-egui/src/egui_shell/if_let.rs"), src.to_owned())]);
    assert!(report.unauthorized_blue_text.is_empty(), "{:?}", report.unauthorized_blue_text);
}

#[test]
fn counts_raw_hover_tooltips_and_excludes_tooltips_mod_tests_and_exemptions() {
    let sample = format!(
        concat!(
            "pub fn f(r: egui::Response) {{\n",
            "  let _ = r.on_hover_text(\"tip 1\");\n",
            "  let _ = r.on_disabled_hover_text(\"tip 2\");\n",
            "  let _ = r.on_hover_text(\"exempt\"); // {} custom\n",
            "  // r.on_hover_text(\"commented\");\n",
            "}}\n",
            "#[cfg(test)]\nmod t {{ fn x(r: egui::Response) {{ let _ = r.on_hover_text(\"test\"); }} }}\n",
        ),
        concat!("design-token-", "exempt:")
    );
    let tooltips_mod = "pub fn helper(r: egui::Response) { let _ = r.on_hover_text(\"ok\"); let _ = r.on_disabled_hover_text(\"ok\"); }\n";
    let report = scan_sources(&[
        (String::from("crates/ui-egui/src/egui_shell/sample_tips.rs"), sample),
        (String::from(TOOLTIPS_MOD_REL), tooltips_mod.to_owned()),
    ]);
    assert_eq!(report.raw_hover_tooltips, 2, "{report:?}");
    assert_eq!(report.per_file_hover_tooltips.get("crates/ui-egui/src/egui_shell/sample_tips.rs"), Some(&2));
    assert!(report.stale_exemptions.is_empty(), "{:?}", report.stale_exemptions);
    let over = DesignTokenScanReport { raw_hover_tooltips: MAX_RAW_HOVER_TOOLTIPS + 1, ..Default::default() };
    let err = enforce_ceilings(&over, 100, 100).unwrap_err();
    assert!(err.contains("raw hover tooltip count"), "{err}");
}

#[test]
fn stale_exemption_comments_are_flagged_while_active_exemptions_pass() {
    let dt = concat!("design-token-", "exempt:");
    let pop = concat!("popup-size-", "exempt:");
    let blue = concat!("blue-text-", "exempt:");

    let ui_src = format!(
        concat!(
            "pub fn f(ui: &mut egui::Ui, ctx: &egui::Context, tokens: &Tokens, r: egui::Response) {{\n",
            "  let _ok_color = Color32::from_rgb(1, 2, 3); // {dt} active color\n",
            "  let _ok_size = vec2(12.0, 24.0); // {dt} active size\n",
            "  let _ok_font = FontId::monospace(9.0); // {dt} active font\n",
            "  let _ok_tip = r.on_hover_text(\"tip\"); // {dt} active tooltip\n",
            "  let _stale_plain = 42; // {dt} no construct here\n",
            "  let _stale_migrated_size = vec2(tokens.a, tokens.b); // {dt} migrated to tokens\n",
            "  let _stale_migrated_font = FontId::proportional(tokens.metrics.font_ui_body_pt); // {dt} migrated to tokens\n",
            "  let _stale_transparent = Color32::TRANSPARENT; // {dt} transparent is never counted\n",
            "  // {pop} active popup exemption\n",
            "  let _ = egui::Area::new(Id::unique(\"a\")).show(ctx, |ui| {{ ui.set_min_width(180.0); }});\n",
            "  // {pop} stale bounded popup\n",
            "  let _ = egui::Area::new(Id::unique(\"b\")).show(ctx, |ui| {{ ui.set_width(180.0); }});\n",
            "  let _ = ui.label(egui::RichText::new(\"x\").color(tokens.accent)); // {blue} active blue\n",
            "  let _ = ui.label(egui::RichText::new(\"y\").color(tokens.text_primary)); // {blue} stale blue\n",
            "}}\n",
        ),
        dt = dt,
        pop = pop,
        blue = blue,
    );
    let chart_src = format!(
        concat!(
            "pub fn c() {{\n",
            "  let _ok = Style {{ stroke_width_pt: 0.5 }}; // {dt} active chart literal\n",
            "  let _stale = Style {{ stroke_width_pt: style.stroke_width_pt }}; // {dt} migrated chart literal\n",
            "}}\n",
        ),
        dt = dt,
    );

    let report = scan_sources(&[
        (String::from("crates/ui-egui/src/egui_shell/ex_check.rs"), ui_src),
        (String::from("crates/chart-core/src/ex_chart.rs"), chart_src),
    ]);
    assert_eq!(report.stale_exemptions.len(), 5, "expected 4 UI + 1 chart stale exemptions: {:?}", report.stale_exemptions);
    assert_eq!(report.stale_popup_exemptions.len(), 1, "expected 1 stale popup exemption: {:?}", report.stale_popup_exemptions);
    assert_eq!(report.stale_blue_exemptions.len(), 1, "expected 1 stale blue exemption: {:?}", report.stale_blue_exemptions);
    assert!(report.stale_exemptions.iter().any(|s| s.contains("ex_check.rs:6:")), "{:?}", report.stale_exemptions);
    assert!(report.stale_exemptions.iter().any(|s| s.contains("ex_check.rs:7:")), "{:?}", report.stale_exemptions);
    assert!(report.stale_exemptions.iter().any(|s| s.contains("ex_check.rs:8:")), "{:?}", report.stale_exemptions);
    assert!(report.stale_exemptions.iter().any(|s| s.contains("ex_check.rs:9:")), "{:?}", report.stale_exemptions);
    assert!(report.stale_exemptions.iter().any(|s| s.contains("ex_chart.rs:3:")), "{:?}", report.stale_exemptions);
    assert!(report.stale_popup_exemptions[0].contains("ex_check.rs:12:"), "{:?}", report.stale_popup_exemptions);
    assert!(report.stale_blue_exemptions[0].contains("ex_check.rs:15:"), "{:?}", report.stale_blue_exemptions);

    let err = enforce_ceilings(&report, 100, 100).unwrap_err();
    for needle in ["stale design-token exemption comment(s)", "stale popup-size exemption comment(s)", "stale blue-text exemption comment(s)"] {
        assert!(err.contains(needle), "missing `{needle}` in: {err}");
    }
}

#[test]
fn stale_whole_file_exemptions_flag_missing_and_clean_entries() {
    let mut stale = Vec::new();
    check_stale_whole_file_exemptions(&[(String::from("crates/ui-kit/src/theme.rs"), String::from("pub fn clean() {}\n"))], &mut stale);
    assert!(
        stale.iter().any(|s| s.contains("crates/ui-kit/src/theme.rs") && s.contains("stale `EXEMPT_FILES`")),
        "expected stale EXEMPT_FILES entry: {stale:?}"
    );
    assert!(
        stale.iter().any(|s| s.contains("crates/ui-kit/src/widgets/action_menu.rs") && s.contains("missing file")),
        "expected missing POPUP_PRIMITIVE_FILES entry: {stale:?}"
    );
    let report = DesignTokenScanReport { stale_whole_file_exemptions: stale, ..Default::default() };
    let err = enforce_ceilings(&report, 100, 100).unwrap_err();
    assert!(err.contains("stale whole-file exemption entry/entries"), "missing error heading: {err}");
}
