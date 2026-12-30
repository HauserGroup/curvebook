//! Regression tests for `FormCtx` (`P1`, `P3`, `P6`, `P9`, `P10`).

use std::borrow::Cow;
use std::collections::BTreeMap;

use egui::accesskit::{Live, Role as AkRole};

use super::{
    DraftF64Spec, FormCtx, ModalTextboxSpec, NumericBounds, NumericFieldSpec, OptionalF64Spec, OptionalU64Spec, SegmentItem, StepperRowSpec,
    U32InputSpec, ValidatedF64Spec,
};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
use crate::i18n::LocalePreset;
use crate::modal_predicates::ControlEnablement;

fn test_ctx_with_a11y(tokens: &Tokens) -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut defs = egui::FontDefinitions::empty();
    let minimal = curvebook_text::build_minimal_truetype_font();
    let key = String::from("minimal-fallback");
    defs.font_data.insert(key.clone(), std::sync::Arc::new(egui::FontData::from_owned(minimal)));
    defs.families.insert(egui::FontFamily::Proportional, vec![key.clone()]);
    defs.families.insert(egui::FontFamily::Monospace, vec![key]);
    ctx.set_fonts(defs);
    tokens.apply_to_ctx(&ctx);
    ctx
}

fn find_ak_node(out: &egui::FullOutput, id: egui::accesskit::NodeId) -> Option<&egui::accesskit::Node> {
    out.platform_output.accesskit_update.as_ref()?.nodes.iter().find(|(nid, _)| *nid == id).map(|(_, n)| n)
}

#[test]
fn numeric_bounds_reject_non_finite_and_out_of_range_values() {
    assert!(NumericBounds::AnyFinite.contains_f64(0.0));
    assert!(NumericBounds::AnyFinite.contains_f64(-42.5));
    assert!(!NumericBounds::AnyFinite.contains_f64(f64::NAN));
    assert!(!NumericBounds::AnyFinite.contains_f64(f64::INFINITY));

    assert!(NumericBounds::StrictlyPositive.contains_f64(1e-12));
    assert!(!NumericBounds::StrictlyPositive.contains_f64(0.0));
    assert!(!NumericBounds::StrictlyPositive.contains_f64(-1.0));
}

#[test]
fn p1_input_builders_meet_24pt_floor_and_expose_accesskit_labels() {
    let tokens = Tokens::default();
    let ctx = test_ctx_with_a11y(&tokens);
    let lp = LocalePreset::for_locale("en-US");
    let mut text = String::from("Sample");
    let mut errors: BTreeMap<String, String> = BTreeMap::new();
    let mut intents = PendingUiIntents::default();
    let mut meta = FrameInspectMeta::default();

    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))), ..Default::default() },
        |ui| {
            let mut form = FormCtx::modal(ui, &tokens, &mut meta);
            form.modal_textbox_row(
                &mut intents,
                ModalTextboxSpec { widget_id: "p1.text", label: "Title:", hint: "Enter title", width: 160.0 },
                &mut text,
            );
            let _ = form.f64_input_with_formatter(
                NumericFieldSpec {
                    widget_id: "p1.f64",
                    error_key: "p1.f64",
                    draft_id: egui::Id::unique("p1.f64"),
                    label: "Alpha:",
                    width_pt: 80.0,
                    bounds: NumericBounds::AnyFinite,
                    invalid_message: Cow::Borrowed("Invalid"),
                },
                0.05,
                &lp,
                &mut errors,
                |v, _| format!("{v:.2}"),
            );
            let _ = form.f64_input_validated(
                ValidatedF64Spec {
                    widget_id: "p1.f64v",
                    draft_id: egui::Id::unique("p1.f64v"),
                    label: "Threshold:",
                    width_pt: 80.0,
                    height_pt: 20.0,
                    current_value: 1.0,
                    bounds: NumericBounds::StrictlyPositive,
                },
                &lp,
                &mut errors,
            );
            let _ = form.f64_draft_textbox(
                DraftF64Spec { widget_id: "p1.draft", draft_id: egui::Id::unique("p1.draft"), label: "Offset:", width_pt: 80.0, current_value: 2.0 },
                &lp,
                false,
            );
            let _ = form.optional_f64_input(
                OptionalF64Spec {
                    widget_id: "p1.optf64",
                    error_key: "p1.optf64",
                    draft_id: egui::Id::unique("p1.optf64"),
                    label: "Lower:",
                    hint: "auto",
                    width_pt: 80.0,
                    current_value: Some(0.5),
                },
                &lp,
                &mut errors,
            );
            let _ = form.optional_u64_input(
                OptionalU64Spec {
                    widget_id: "p1.optu64",
                    error_key: "p1.optu64",
                    draft_id: egui::Id::unique("p1.optu64"),
                    label: "Seed:",
                    width_pt: 80.0,
                    current_value: Some(42),
                    invalid_message: "Invalid seed",
                },
                &mut errors,
            );
            let _ = form.u32_input(
                U32InputSpec {
                    widget_id: "p1.u32",
                    error_key: "p1.u32",
                    draft_id: egui::Id::unique("p1.u32"),
                    label: "Iterations:",
                    width_pt: 80.0,
                    current_value: 100,
                    min: 1,
                    max: 10_000,
                    invalid_message: "Invalid count",
                },
                &mut errors,
            );
        },
    );

    for wid in ["p1.text", "p1.f64", "p1.f64v", "p1.draft", "p1.optf64", "p1.optu64", "p1.u32"] {
        let entry = meta.find_by_widget_id(wid).unwrap_or_else(|| panic!("missing `{wid}` in FrameInspectMeta"));
        assert!(
            entry.unclipped_rect.height() >= tokens.metrics.min_hit_target_pt - 0.1,
            "`{wid}` height {:.1} pt < 24 pt WCAG floor",
            entry.unclipped_rect.height()
        );
        let node = find_ak_node(&out, entry.accesskit_id).unwrap_or_else(|| panic!("missing AccessKit node for `{wid}`"));
        let has_label = node.label().is_some_and(|l| !l.trim().is_empty()) || !node.labelled_by().is_empty();
        assert!(has_label, "AccessKit TextInput `{wid}` must have non-empty label or labelled_by");
    }
    out.textures_delta.clear();
}

#[test]
fn p3_segmented_row_delegates_to_segmented_control_and_stacks_above_four() {
    let tokens = Tokens::default();
    let ctx = test_ctx_with_a11y(&tokens);
    let mut meta = FrameInspectMeta::default();

    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(540.0, 400.0))), ..Default::default() },
        |ui| {
            let mut form = FormCtx::modal(ui, &tokens, &mut meta);
            let _ = form.segmented_row([
                SegmentItem::new("p3.seg.0", "Alpha", 0usize, true),
                SegmentItem::new("p3.seg.1", "Beta", 1usize, false),
                SegmentItem::new("p3.seg.2", "Gamma", 2usize, false),
            ]);
            let _ = form.segmented_row([
                SegmentItem::new("p3.many.0", "One", 0usize, true),
                SegmentItem::new("p3.many.1", "Two", 1usize, false),
                SegmentItem::new("p3.many.2", "Three", 2usize, false),
                SegmentItem::new("p3.many.3", "Four", 3usize, false),
                SegmentItem::new("p3.many.4", "Five", 4usize, false),
            ]);
        },
    );

    let y0 = meta.find_by_widget_id("p3.seg.0").expect("seg.0").clipped_rect.center().y;
    for id in ["p3.seg.0", "p3.seg.1", "p3.seg.2"] {
        let e = meta.find_by_widget_id(id).unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(e.role, "radio", "segmented_control option `{id}` must expose radio role");
        assert!((e.clipped_rect.center().y - y0).abs() <= 2.0, "`{id}` must stay on 1 row");
    }

    let mut ys = Vec::new();
    for id in ["p3.many.0", "p3.many.1", "p3.many.2", "p3.many.3", "p3.many.4"] {
        let e = meta.find_by_widget_id(id).unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(e.role, "radio", "`> 4` fallback `{id}` must render as radio");
        ys.push(e.clipped_rect.top());
    }
    for pair in ys.windows(2) {
        assert!(pair[1] > pair[0] + 12.0, "`> 4` options must stack vertically into distinct rows: {ys:?}");
    }
    out.textures_delta.clear();

    // Disabled segments without an explicit reason must never fabricate "modal dialog is active".
    let mut meta2 = FrameInspectMeta::default();
    let mut out2 = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(540.0, 200.0))), ..Default::default() },
        |ui| {
            let mut form = FormCtx::modal(ui, &tokens, &mut meta2);
            let _ = form.segmented_row([
                SegmentItem::new("p3.dis.0", "Enabled", 0usize, true),
                SegmentItem::new("p3.dis.1", "Disabled", 1usize, false).with_enablement(ControlEnablement { enabled: false, disabled_reason: None }),
            ]);
        },
    );
    let dis = meta2.find_by_widget_id("p3.dis.1").expect("disabled fallback option");
    assert!(!dis.enabled);
    assert!(
        dis.disabled_reason.as_deref().is_none_or(|r| !r.to_ascii_lowercase().contains("modal")),
        "segmented_row must not fabricate modal-active disabled reason: {:?}",
        dis.disabled_reason
    );
    out2.textures_delta.clear();
}

#[test]
fn p6_validate_draft_localizes_and_never_leaks_widget_id_and_alert_sets_live_polite() {
    let de = LocalePreset::for_locale("de-DE");
    let en = LocalePreset::for_locale("en-US");
    let bounds = NumericBounds::OpenRange(0.0, 1.0);

    let err_de = bounds.validate_draft("1,5", &de, "").expect_err("1,5 outside (0,1)");
    assert!(!err_de.contains("edit."), "validation error must never leak widget IDs: {err_de}");
    assert!(err_de.contains("0") && err_de.contains("1"), "expected localized bounds in error: {err_de}");

    let err_en = bounds.validate_draft("abc", &en, "Alpha:").expect_err("invalid float");
    assert!(err_en.contains("Alpha") && !err_en.contains("Alpha::"), "field label should trim trailing colon: {err_en}");

    let tokens = Tokens::default();
    let ctx = test_ctx_with_a11y(&tokens);
    let mut meta = FrameInspectMeta::default();
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 200.0))), ..Default::default() },
        |ui| {
            let mut form = FormCtx::modal(ui, &tokens, &mut meta);
            form.inline_field_error("p6.alert", &err_en);
        },
    );
    let alert_entry = meta.find_by_widget_id("p6.alert").expect("missing p6.alert");
    assert_eq!(alert_entry.role, "alert");
    assert!(alert_entry.unclipped_rect.width() <= 542.0, "inline_field_error must respect 540 pt prose cap");
    let ak_node = find_ak_node(&out, alert_entry.accesskit_id).expect("missing AccessKit alert node");
    assert_eq!(ak_node.role(), AkRole::Alert);
    assert_eq!(ak_node.live(), Some(Live::Polite));
    out.textures_delta.clear();
}

#[test]
fn p9_stepper_row_uses_true_minus_and_descriptive_accesskit_names() {
    let tokens = Tokens::default();
    let ctx = test_ctx_with_a11y(&tokens);
    let mut meta = FrameInspectMeta::default();
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 200.0))), ..Default::default() },
        |ui| {
            let mut form = FormCtx::modal(ui, &tokens, &mut meta);
            let _ = form.stepper_row(StepperRowSpec {
                id_prefix: "p9.alpha",
                label: "Alpha:",
                value_text: "0.05",
                enablement: ControlEnablement::enabled(),
                label_width: None,
            });
        },
    );

    let dec = meta.find_by_widget_id("p9.alpha.dec").expect("dec");
    let val = meta.find_by_widget_id("p9.alpha.val").expect("val");
    let inc = meta.find_by_widget_id("p9.alpha.inc").expect("inc");
    assert_eq!(val.role, "label");
    assert_eq!(find_ak_node(&out, dec.accesskit_id).and_then(|n| n.label()), Some("Decrease Alpha"));
    assert_eq!(find_ak_node(&out, inc.accesskit_id).and_then(|n| n.label()), Some("Increase Alpha"));

    let mut saw_true_minus = false;
    fn scan_minus(s: &egui::Shape, found: &mut bool) {
        match s {
            egui::Shape::Text(t) if t.galley.job.text.contains('\u{2212}') => *found = true,
            egui::Shape::Vec(v) => v.iter().for_each(|c| scan_minus(c, found)),
            _ => {}
        }
    }
    for cs in &out.shapes {
        scan_minus(&cs.shape, &mut saw_true_minus);
    }
    assert!(saw_true_minus, "stepper_row must paint true minus U+2212");
    out.textures_delta.clear();
}

#[test]
fn p10_disclosure_emits_disclosure_triangle_and_mirrors_chevron_in_rtl() {
    let collect_chevron_xs = |locale: &str| -> Vec<f32> {
        let tokens = Tokens::from_theme_spec(&crate::theme::UiThemeSpec::default(), locale);
        let ctx = test_ctx_with_a11y(&tokens);
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 120.0))), ..Default::default() },
            |ui| {
                let mut form = FormCtx::modal(ui, &tokens, &mut meta);
                let _ = form.modal_disclosure_with_tooltip("p10.disc", "More options", false, 0, "Show more");
            },
        );
        let entry = meta.find_by_widget_id("p10.disc").expect("disclosure entry");
        let ak = find_ak_node(&out, entry.accesskit_id).expect("disclosure AccessKit node");
        assert_eq!(ak.role(), AkRole::DisclosureTriangle);
        assert_eq!(ak.is_expanded(), Some(false));
        let mut xs = Vec::new();
        fn walk(s: &egui::Shape, xs: &mut Vec<f32>) {
            match s {
                egui::Shape::LineSegment { points, .. } if (points[0].y - points[1].y).abs() > 1.0 => {
                    xs.push(points[0].x);
                    xs.push(points[1].x);
                }
                egui::Shape::Vec(v) => v.iter().for_each(|c| walk(c, xs)),
                _ => {}
            }
        }
        for cs in &out.shapes {
            walk(&cs.shape, &mut xs);
        }
        out.textures_delta.clear();
        xs
    };

    let ltr_xs = collect_chevron_xs("en");
    let rtl_xs = collect_chevron_xs("ar");
    assert!(ltr_xs.len() >= 2 && rtl_xs.len() >= 2, "expected chevron segments in both LTR and RTL");
    // In LTR collapsed chevron points right (`p1.x > p0.x`); in RTL it points left (`p1.x < p0.x`).
    assert!(ltr_xs[1] > ltr_xs[0], "LTR collapsed chevron should point right: {ltr_xs:?}");
    assert!(rtl_xs[1] < rtl_xs[0], "RTL collapsed chevron should point left: {rtl_xs:?}");
}

#[test]
fn toggle_row_fires_on_selected_item_click_and_supports_multi_select() {
    let tokens = Tokens::default();
    let ctx = test_ctx_with_a11y(&tokens);
    let raw = |events: Vec<egui::Event>| egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 120.0))),
        events,
        ..Default::default()
    };

    // Frame 1: render two simultaneously selected items and capture the first item's center.
    let mut meta = FrameInspectMeta::default();
    let mut clicked = None;
    let mut out = ctx.run_ui(raw(Vec::new()), |ui| {
        let mut form = FormCtx::modal(ui, &tokens, &mut meta);
        clicked = form.toggle_row([
            SegmentItem::new("tog.a", "Alpha", 0usize, true),
            SegmentItem::new("tog.b", "Beta", 1usize, true),
            SegmentItem::new("tog.c", "Gamma", 2usize, false),
        ]);
    });
    out.textures_delta.clear();
    assert_eq!(clicked, None);
    let a = meta.find_by_widget_id("tog.a").expect("tog.a");
    let b = meta.find_by_widget_id("tog.b").expect("tog.b");
    let c = meta.find_by_widget_id("tog.c").expect("tog.c");
    assert_eq!(a.value, Some(serde_json::json!(true)));
    assert_eq!(b.value, Some(serde_json::json!(true)));
    assert_eq!(c.value, Some(serde_json::json!(false)));

    // Frame 2–3: click the already-selected `tog.a` button; toggle_row must emit `Some(0)`.
    let pos = a.unclipped_rect.center();
    for ev in [
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
        ],
        vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }],
    ] {
        meta = FrameInspectMeta::default();
        let mut step_out = ctx.run_ui(raw(ev), |ui| {
            let mut form = FormCtx::modal(ui, &tokens, &mut meta);
            let res = form.toggle_row([
                SegmentItem::new("tog.a", "Alpha", 0usize, true),
                SegmentItem::new("tog.b", "Beta", 1usize, true),
                SegmentItem::new("tog.c", "Gamma", 2usize, false),
            ]);
            if res.is_some() {
                clicked = res;
            }
        });
        step_out.textures_delta.clear();
    }
    assert_eq!(clicked, Some(0), "clicking an already-selected toggle_row item must fire to toggle it off");
}

#[test]
fn segment_info_buttons_do_not_move_when_inspection_recording_is_off() {
    use crate::egui_shell::stats_modals::{AnovaTerm, anova_term_definition};
    let tokens = Tokens::default();
    let info_button_bounds = |recording: bool| -> Vec<egui::accesskit::Rect> {
        let ctx = test_ctx_with_a11y(&tokens);
        let mut meta = FrameInspectMeta::default();
        meta.set_recording(recording);
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560.0, 200.0))), ..Default::default() },
            |ui| {
                let mut form = FormCtx::modal(ui, &tokens, &mut meta);
                let def = || anova_term_definition("en", AnovaTerm::GeisserGreenhouse);
                // Unequal label widths give unequal segments, unlike the equal-slot fallback.
                let _ = form.segmented_row([
                    SegmentItem::new("seg.0", "A considerably longer first choice of design", 0usize, true).with_definition(def()),
                    SegmentItem::new("seg.1", "Short", 1usize, false).with_definition(def()),
                    SegmentItem::new("seg.2", "Tiny", 2usize, false).with_definition(def()),
                ]);
            },
        );
        out.textures_delta.clear();
        let update = out.platform_output.accesskit_update.as_ref().expect("accesskit update");
        update.nodes.iter().filter(|(_, n)| n.role() == AkRole::Button).filter_map(|(_, n)| n.bounds()).collect()
    };
    let recorded = info_button_bounds(true);
    assert_eq!(recorded.len(), 3, "one info button per choice");
    assert_eq!(info_button_bounds(false), recorded);
}

#[test]
fn numeric_errors_and_stepper_names_follow_the_interface_language() {
    let da = LocalePreset::for_locale("da-DK");
    assert_eq!(
        NumericBounds::ClosedRange(0.5, 2.0).validate_draft("9", &da, "Alfa:").expect_err("out of range"),
        "Alfa: værdien skal være mellem 0,5 og 2."
    );
    assert_eq!(NumericBounds::AnyFinite.validate_draft("abc", &da, "").expect_err("not a number"), "ugyldigt tal `abc`.");

    let tokens = Tokens { locale: "da", ..Tokens::default() };
    let ctx = test_ctx_with_a11y(&tokens);
    let mut meta = FrameInspectMeta::default();
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 200.0))), ..Default::default() },
        |ui| {
            let _ = FormCtx::modal(ui, &tokens, &mut meta).stepper_row(StepperRowSpec {
                id_prefix: "da.alpha",
                label: "Alfa:",
                value_text: "0,05",
                enablement: ControlEnablement::enabled(),
                label_width: None,
            });
        },
    );
    out.textures_delta.clear();
    let dec = meta.find_by_widget_id("da.alpha.dec").expect("dec");
    let expected = crate::i18n::tr("da", "a11y.stepper.decrease_named").replace("{name}", "Alfa");
    assert_ne!(expected, "Decrease Alfa");
    assert_eq!(find_ak_node(&out, dec.accesskit_id).and_then(|n| n.label()), Some(expected.as_str()));
}

#[test]
fn method_disclosure_names_active_choice_when_closed_and_plain_label_when_open() {
    let run_header = |locale: &str, label: &str, open: bool, active_choice: Option<&str>| -> (String, Option<String>, Option<bool>, bool) {
        let tokens = Tokens::from_theme_spec(&crate::theme::UiThemeSpec::default(), locale);
        let ctx = test_ctx_with_a11y(&tokens);
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560.0, 120.0))), ..Default::default() },
            |ui| {
                let mut form = FormCtx::modal(ui, &tokens, &mut meta);
                let _ = form.modal_method_disclosure_with_tooltip("test.more_methods", label, open, active_choice, "Show more");
            },
        );
        let entry = meta.find_by_widget_id("test.more_methods").expect("method disclosure entry");
        let ak = find_ak_node(&out, entry.accesskit_id).expect("method disclosure AccessKit node");
        assert_eq!(ak.role(), AkRole::DisclosureTriangle);
        let res = (entry.label.clone(), ak.label().map(str::to_owned), ak.is_expanded(), entry.ellipsized);
        out.textures_delta.clear();
        res
    };

    let (lbl, ak_lbl, exp, elided) = run_header("en", "More methods", false, Some("Barnard's exact test"));
    assert_eq!(lbl, "More methods: Barnard's exact test");
    assert_eq!(ak_lbl.as_deref(), Some("More methods: Barnard's exact test"));
    assert_eq!(exp, Some(false));
    assert!(!elided);

    let (lbl_open, ak_open, exp_open, _) = run_header("en", "More methods", true, Some("Barnard's exact test"));
    assert_eq!(lbl_open, "More methods");
    assert_eq!(ak_open.as_deref(), Some("More methods"));
    assert_eq!(exp_open, Some(true));

    let (lbl_none, _, _, _) = run_header("en", "More methods", false, None);
    assert_eq!(lbl_none, "More methods");

    let (lbl_de, _, _, elided_de) = run_header("de", "Weitere Methoden", false, Some("Barnard's exact test"));
    assert_eq!(lbl_de, "Weitere Methoden: Barnard's exact test");
    assert!(!elided_de);
}
