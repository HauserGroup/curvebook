//! Three-zone pinned toolbar landmarks, bounded contextual middle zone, narrow overflow
//! stability, collapsed-group dropdown chevrons, and AccessKit §9.1 audit
//! (`DP2.2`, `V4.6`, `V4.8`, `V7.6`, `V7.7`, `R36.2`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::prelude::*;
use std::collections::BTreeMap;

use curvebook_ui_egui::egui_shell::frame_meta::ToolbarGridMark;

const LEFT_LANDMARK_CAPTIONS: [&str; 4] = ["toolbar.group.home", "toolbar.group.file", "toolbar.group.undo", "toolbar.group.clipboard"];

const LEFT_LANDMARK_BUTTONS: [&str; 16] = [
    "toolbar.home",
    "toolbar.preferences",
    "toolbar.save",
    "toolbar.save.options",
    "toolbar.new",
    "toolbar.new.options",
    "toolbar.open",
    "toolbar.open_example",
    "toolbar.undo",
    "toolbar.redo",
    "toolbar.paste",
    "toolbar.paste_special",
    "toolbar.table_clear",
    "toolbar.table_clear.options",
    "toolbar.copy",
    "toolbar.cut",
];

const RIGHT_LANDMARK_CAPTIONS: [&str; 3] = ["toolbar.group.export", "toolbar.group.pane", "toolbar.group.workspace"];

const RIGHT_LANDMARK_STATIC_BUTTONS: [&str; 12] = [
    "toolbar.preflight",
    "toolbar.print",
    "toolbar.print.options",
    "toolbar.preview_filter",
    "toolbar.pane_navigator",
    "toolbar.pane_inspector",
    "toolbar.pane_family",
    "toolbar.split",
    "toolbar.command_palette",
    "toolbar.cite",
    "toolbar.help",
    "toolbar.brand_mark",
];

fn caption_map(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> BTreeMap<&'static str, Rect> {
    let mut out = BTreeMap::new();
    for mark in &driver.frame_meta().toolbar_grid {
        if let ToolbarGridMark::Caption { group_id, rect } = mark {
            out.insert(*group_id, *rect);
        }
    }
    out
}

fn export_primary_rect(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> Result<Rect, String> {
    driver
        .frame_meta()
        .find_by_widget_id("toolbar.export_figure")
        .or_else(|| driver.frame_meta().find_by_widget_id("toolbar.export"))
        .map(|e| e.clipped_rect)
        .ok_or_else(|| String::from("missing primary export button (`toolbar.export_figure` or `toolbar.export`)"))
}

fn assert_rect_x_invariant(actual: Rect, expected: Rect, label: &str) -> TestRes {
    if (actual.left() - expected.left()).abs() > 0.5 || (actual.right() - expected.right()).abs() > 0.5 {
        return Err(format!(
            "{label}: X coordinate drifted: expected [{:.2}, {:.2}], got [{:.2}, {:.2}]",
            expected.left(),
            expected.right(),
            actual.left(),
            actual.right()
        ));
    }
    if (actual.top() - expected.top()).abs() > 0.5 || (actual.bottom() - expected.bottom()).abs() > 0.5 {
        return Err(format!(
            "{label}: Y coordinate drifted: expected [{:.2}, {:.2}], got [{:.2}, {:.2}]",
            expected.top(),
            expected.bottom(),
            actual.top(),
            actual.bottom()
        ));
    }
    Ok(())
}

/// Detect the downward dropdown chevron (`▾`) painted by `paint_chevron_down` near the right edge
/// of a `36 × 36 pt` collapsed/compact group picker button (`D19`, `V4.8`, `V7.7`).
fn button_paints_dropdown_chevron(driver: &EguiHumanPathDriver<'_, ShellTestState>, btn_rect: Rect) -> bool {
    fn collect_segments(shape: &Shape, out: &mut Vec<[egui::Pos2; 2]>) {
        match shape {
            Shape::LineSegment { points, .. } => out.push(*points),
            Shape::Vec(children) => {
                for child in children {
                    collect_segments(child, out);
                }
            }
            _ => {}
        }
    }

    let mut segs = Vec::new();
    for cs in driver.clipped_shapes() {
        collect_segments(&cs.shape, &mut segs);
    }

    let chev_zone = Rect::from_min_max(egui::pos2(btn_rect.right() - 10.0, btn_rect.top()), egui::pos2(btn_rect.right(), btn_rect.bottom()));
    let mut left_wing = false;
    let mut right_wing = false;
    for [a, b] in segs {
        if !chev_zone.contains(a) || !chev_zone.contains(b) {
            continue;
        }
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        if dx > 0.5 && dy > 0.3 {
            left_wing = true;
        } else if dx > 0.5 && dy < -0.3 {
            right_wing = true;
        }
    }
    left_wing && right_wing
}

fn assert_clean_parity_and_a11y(driver: &EguiHumanPathDriver<'_, ShellTestState>, tag: &str) -> TestRes {
    let parity = driver.verify_pixel_to_hit_box_parity();
    if !parity.violations.is_empty() {
        let details: Vec<String> = parity.violations.iter().map(|v| format!("{}: {} — {}", v.check, v.widget_id, v.detail)).collect();
        return Err(format!("[{tag}] verify_egui_frame_parity failed:\n{}", details.join("\n")));
    }

    let ak_tree = driver.accesskit_tree().ok_or_else(|| format!("[{tag}] missing AccessKit tree"))?;
    let ak_by_id: BTreeMap<_, _> = ak_tree.nodes.iter().map(|(id, node)| (*id, node)).collect();

    for entry in &driver.frame_meta().entries {
        if !entry.widget_id.starts_with("toolbar.") || entry.widget_id == "toolbar.project_title" {
            continue;
        }
        if entry.label.trim().is_empty() {
            return Err(format!("[{tag}] §9.1 unlabelled toolbar widget `{}`", entry.widget_id));
        }
        if entry.ellipsized {
            return Err(format!("[{tag}] V5.7 toolbar widget `{}` ellipsized: {:?}", entry.widget_id, entry.full_label));
        }
        if !entry.enabled {
            let reason = entry.disabled_reason.as_deref().unwrap_or("").trim();
            if reason.is_empty() {
                return Err(format!("[{tag}] I4.7/§9.1 disabled toolbar widget `{}` lacks disabled_reason", entry.widget_id));
            }
        }
        if entry.role.eq_ignore_ascii_case("button") {
            let Some(ak_node) = ak_by_id.get(&entry.accesskit_id) else {
                return Err(format!("[{tag}] §9.1 toolbar button `{}` missing AccessKit node", entry.widget_id));
            };
            if ak_node.role() != egui::accesskit::Role::Button {
                return Err(format!("[{tag}] §9.1 toolbar button `{}` has wrong AccessKit role {:?}", entry.widget_id, ak_node.role()));
            }
            if ak_node.label().unwrap_or("").trim().is_empty() {
                return Err(format!("[{tag}] §9.1 toolbar button `{}` has empty AccessKit label", entry.widget_id));
            }
            if !entry.enabled && !ak_node.is_disabled() {
                return Err(format!("[{tag}] §9.1 disabled toolbar button `{}` not marked disabled in AccessKit", entry.widget_id));
            }
        }
    }
    Ok(())
}

#[test]
fn pinned_outer_landmarks_keep_exact_x_coordinates_across_all_sheet_contexts() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let contexts: &[(&str, Option<&str>)] = &[
        ("EmptyWorkspace", None),
        ("DataStructured", Some("ds-xy")),
        ("DataMultipleVariables", Some("ds-mv")),
        ("InfoSheet", Some("info-notes")),
        ("ResultSheet", Some("rs-anova")),
        ("GraphSheet", Some("gs-xy")),
        ("LayoutSheet", Some("ls-fig")),
    ];

    for &(locale, host_menu, vw, vh) in &[
        ("en", false, 1440.0, 900.0),
        ("en", true, 1440.0, 900.0),
        ("de", false, 1440.0, 900.0),
        ("en", false, 1280.0, 800.0),
        ("de", false, 1280.0, 800.0),
        ("en", false, 1024.0, 700.0),
    ] {
        let mut baseline_caps: Option<BTreeMap<&'static str, Rect>> = None;
        let mut baseline_btns: Option<BTreeMap<&'static str, Rect>> = None;
        let mut baseline_export: Option<Rect> = None;

        for &(ctx_name, sheet_opt) in contexts {
            let tag = format!("{ctx_name} {locale} host={host_menu} {vw}x{vh}");
            let app = app_for_context(&base, sheet_opt, host_menu)?;
            let driver = ShellFixture::driver_for_locale(app, locale, 1.0, vw, vh);
            assert_clean_parity_and_a11y(&driver, &tag)?;

            let caps = caption_map(&driver);
            let mut cur_caps = BTreeMap::new();
            for &cap_id in LEFT_LANDMARK_CAPTIONS.iter().chain(RIGHT_LANDMARK_CAPTIONS.iter()) {
                let rect = *caps.get(cap_id).ok_or_else(|| format!("[{tag}] missing outer landmark caption `{cap_id}`"))?;
                cur_caps.insert(cap_id, rect);
            }

            let mut cur_btns = BTreeMap::new();
            for &wid in LEFT_LANDMARK_BUTTONS.iter().chain(RIGHT_LANDMARK_STATIC_BUTTONS.iter()) {
                cur_btns.insert(wid, widget_rect(&driver, wid)?);
            }
            let cur_export = export_primary_rect(&driver)?;

            if let (Some(exp_caps), Some(exp_btns), Some(exp_export)) = (&baseline_caps, &baseline_btns, baseline_export) {
                for (&cap_id, &rect) in &cur_caps {
                    assert_rect_x_invariant(rect, exp_caps[cap_id], &format!("[{tag}] caption `{cap_id}`"))?;
                }
                for (&wid, &rect) in &cur_btns {
                    assert_rect_x_invariant(rect, exp_btns[wid], &format!("[{tag}] button `{wid}`"))?;
                }
                assert_rect_x_invariant(cur_export, exp_export, &format!("[{tag}] primary export slot"))?;
            } else {
                baseline_caps = Some(cur_caps);
                baseline_btns = Some(cur_btns);
                baseline_export = Some(cur_export);
            }

            // I4.7: inapplicable landmark actions disable in place with explicit disabled_reason.
            if ctx_name == "EmptyWorkspace" {
                for wid in [
                    "toolbar.cut",
                    "toolbar.copy",
                    "toolbar.paste",
                    "toolbar.paste_special",
                    "toolbar.export",
                    "toolbar.preflight",
                    "toolbar.print",
                    "toolbar.preview_filter",
                    "toolbar.split",
                ] {
                    let e = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("[{tag}] missing `{wid}`"))?;
                    if e.enabled || e.disabled_reason.as_deref().unwrap_or("").trim().is_empty() {
                        return Err(format!("[{tag}] `{wid}` must be disabled in place with reason on EmptyWorkspace: {e:?}"));
                    }
                }
            } else if ctx_name == "InfoSheet" {
                for wid in ["toolbar.export", "toolbar.preflight", "toolbar.print", "toolbar.preview_filter"] {
                    let e = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("[{tag}] missing `{wid}`"))?;
                    if e.enabled || e.disabled_reason.as_deref().unwrap_or("").trim().is_empty() {
                        return Err(format!("[{tag}] `{wid}` must be disabled in place with reason on InfoSheet: {e:?}"));
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn middle_zone_swaps_as_bounded_unit_and_never_wraps_across_viewports() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let expected_middle_1440: &[(&str, Option<&str>, &[&str])] = &[
        ("EmptyWorkspace", None, &[]),
        ("DataStructured", Some("ds-xy"), &["sheet", "analysis", "change", "import"]),
        ("DataMultipleVariables", Some("ds-mv"), &["sheet", "analysis", "change", "data", "import"]),
        ("InfoSheet", Some("info-notes"), &["sheet", "change"]),
        ("ResultSheet", Some("rs-anova"), &["sheet", "analysis", "interpret", "change"]),
        ("GraphSheet", Some("gs-xy"), &["sheet", "analysis", "change", "draw", "write", "text"]),
        ("LayoutSheet", Some("ls-fig"), &["sheet", "change", "arrange", "write", "text"]),
    ];

    for &(ctx_name, sheet_opt, expected_mid) in expected_middle_1440 {
        // 1. At 1440×900, verify exact bounded middle-zone swap between LeftGlobal and RightGlobal.
        let app = app_for_context(&base, sheet_opt, false)?;
        let driver = ShellFixture::driver_for_locale(app.clone(), "en", 1.0, 1440.0, 900.0);
        let ordered_caps: Vec<(&'static str, Rect)> = driver
            .frame_meta()
            .toolbar_grid
            .iter()
            .filter_map(|m| match m {
                ToolbarGridMark::Caption { group_id, rect } => Some((*group_id, *rect)),
                _ => None,
            })
            .collect();
        let names: Vec<&str> = ordered_caps.iter().map(|(id, _)| id.trim_start_matches("toolbar.group.")).collect();
        let expected_all: Vec<&str> =
            ["home", "file", "undo", "clipboard"].into_iter().chain(expected_mid.iter().copied()).chain(["export", "pane", "workspace"]).collect();
        assert_eq!(names, expected_all, "{ctx_name} 1440×900 group order mismatch");

        let clip_rect = ordered_caps.iter().find(|(id, _)| *id == "toolbar.group.clipboard").ok_or("missing clipboard")?.1;
        let export_rect = ordered_caps.iter().find(|(id, _)| *id == "toolbar.group.export").ok_or("missing export")?.1;
        for (id, rect) in &ordered_caps {
            if !LEFT_LANDMARK_CAPTIONS.contains(id) && !RIGHT_LANDMARK_CAPTIONS.contains(id) {
                assert!(
                    rect.left() >= clip_rect.right() - 0.5 && rect.right() <= export_rect.left() + 0.5,
                    "{ctx_name}: middle group `{id}` {rect:?} escaped bounds [{}, {}]",
                    clip_rect.right(),
                    export_rect.left()
                );
            }
        }

        // 2. Across 1440×900, 1280×800, 1024×700, 900×700, 640×420: zero wrapping (`D18`) and full parity.
        for &(vw, vh) in &[(1440.0, 900.0), (1280.0, 800.0), (1024.0, 700.0), (900.0, 700.0), (640.0, 420.0)] {
            let tag = format!("{ctx_name} {vw}x{vh}");
            let drv = ShellFixture::driver_for_locale(app.clone(), "en", 1.0, vw, vh);
            assert_clean_parity_and_a11y(&drv, &tag)?;
            let max_bottom = if vh < 560.0 { 28.0 + 52.0 + 0.5 } else { 28.0 + 114.0 + 0.5 };
            for entry in &drv.frame_meta().entries {
                if !entry.widget_id.starts_with("toolbar.") || entry.widget_id == "toolbar.project_title" {
                    continue;
                }
                assert!(
                    entry.clipped_rect.top() >= 27.5 && entry.clipped_rect.bottom() <= max_bottom,
                    "[{tag}] `{}` wrapped outside single toolbar band (max_bottom={max_bottom}): {:?}",
                    entry.widget_id,
                    entry.clipped_rect
                );
                assert!(
                    entry.clipped_rect.right() <= vw as f32 + 0.5,
                    "[{tag}] `{}` overflowed viewport width {vw}: {:?}",
                    entry.widget_id,
                    entry.clipped_rect
                );
            }
        }
    }
    Ok(())
}

#[test]
fn collapsed_and_compact_group_pickers_paint_dropdown_chevron_and_pass_a11y() -> TestRes {
    let base = ShellFixture::rich_workspace_app();

    // Standard collapsed pickers at narrow (< 1280 pt) widths + compact pickers at 640×420.
    // (At 1440×900 and 1280×800 in en & de, zero groups collapse in the Uniform 2×N Swiss Grid!)
    let cases: &[(&str, &str, f64, f64, &[&str])] = &[
        ("graph_1024_text_collapsed", "gs-xy", 1024.0, 700.0, &["toolbar.group.text"]),
        ("layout_900_sheet_collapsed", "ls-fig", 900.0, 700.0, &["toolbar.group.sheet"]),
        ("data_900_outer_collapsed", "ds-xy", 900.0, 700.0, &["toolbar.group.pane", "toolbar.group.export"]),
        (
            "graph_640_compact_pickers",
            "gs-xy",
            640.0,
            420.0,
            &[
                "toolbar.group.file",
                "toolbar.group.undo",
                "toolbar.group.clipboard",
                "toolbar.group.analysis",
                "toolbar.group.change",
                "toolbar.group.export",
                "toolbar.group.pane",
                "toolbar.group.help",
            ],
        ),
    ];

    for &(tag, sheet_id, vw, vh, expected_pickers) in cases {
        let app = app_for_context(&base, Some(sheet_id), false)?;
        let mut driver = ShellFixture::driver_for_locale(app, "en", 1.0, vw, vh);
        assert_clean_parity_and_a11y(&driver, tag)?;

        // Every rendered `toolbar.group.*` picker MUST meet V4.6 target size AND paint a visible chevron.
        let rendered_pickers: Vec<(String, Rect)> = driver
            .frame_meta()
            .entries
            .iter()
            .filter(|e| e.widget_id.starts_with("toolbar.group."))
            .map(|e| (e.widget_id.clone(), e.clipped_rect))
            .collect();
        for &exp_id in expected_pickers {
            assert!(
                rendered_pickers.iter().any(|(id, _)| id == exp_id),
                "[{tag}] expected collapsed/compact picker `{exp_id}`; found {:?}",
                rendered_pickers.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>()
            );
        }
        for (picker_id, rect) in &rendered_pickers {
            assert!(rect.width() >= 28.0 && rect.height() >= 28.0, "[{tag}] picker `{picker_id}` below V4.6 toolbar target size: {rect:?}");
            assert!(
                button_paints_dropdown_chevron(&driver, *rect),
                "[{tag}] collapsed/compact picker `{picker_id}` did not paint a visible dropdown chevron inside {rect:?}"
            );
        }

        // Verify clicking the first expected picker opens its menu and Escape dismisses it cleanly.
        let first_id = expected_pickers[0];
        let popup_id = format!("popup.{first_id}");
        driver.click_widget_id(first_id)?;
        assert!(driver.frame_meta().find_by_widget_id(&popup_id).is_some(), "[{tag}] clicking `{first_id}` must open `{popup_id}`");
        driver.press_egui_key(Key::Escape, Modifiers::NONE);
        assert!(driver.frame_meta().find_by_widget_id(&popup_id).is_none(), "[{tag}] Escape must close `{popup_id}`");

        // Verify V7.6 Alt+Down keyboard opening on focused collapsed picker.
        let egui_id = driver.frame_meta().find_by_widget_id(first_id).ok_or(first_id)?.egui_id;
        driver.ctx().memory_mut(|m| m.request_focus(egui_id));
        driver.run_settled();
        driver.press_egui_key(Key::ArrowDown, Modifiers::ALT);
        assert!(driver.frame_meta().find_by_widget_id(&popup_id).is_some(), "[{tag}] Alt+Down on focused `{first_id}` must open `{popup_id}`");
        driver.press_egui_key(Key::Escape, Modifiers::NONE);
    }
    Ok(())
}

fn walk_inspect_toolbar_nodes<'a>(node: &'a Value, out: &mut Vec<&'a serde_json::Map<String, Value>>) {
    match node {
        Value::Object(map) => {
            if map.get("widget_id").and_then(Value::as_str).is_some_and(|w| w.starts_with("toolbar.") && w != "toolbar.project_title") {
                out.push(map);
            }
            for child in map.values() {
                walk_inspect_toolbar_nodes(child, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                walk_inspect_toolbar_nodes(item, out);
            }
        }
        _ => {}
    }
}

#[test]
fn ui_inspect_json_audit_covers_landmarks_and_collapsed_pickers() -> TestRes {
    struct InspectCase<'a> {
        tag: &'a str,
        sheet: Option<&'a str>,
        w_px: u32,
        h_px: u32,
        required_wids: &'a [&'a str],
    }

    let base = ShellFixture::rich_workspace_app();
    let cases = [
        InspectCase {
            tag: "empty_1440",
            sheet: None,
            w_px: 1440,
            h_px: 900,
            required_wids: &[
                "toolbar.home",
                "toolbar.save",
                "toolbar.undo",
                "toolbar.paste",
                "toolbar.export",
                "toolbar.split",
                "toolbar.command_palette",
            ],
        },
        InspectCase {
            tag: "data_1440",
            sheet: Some("ds-xy"),
            w_px: 1440,
            h_px: 900,
            required_wids: &[
                "toolbar.home",
                "toolbar.save",
                "toolbar.undo",
                "toolbar.paste",
                "toolbar.import",
                "toolbar.export",
                "toolbar.split",
                "toolbar.command_palette",
            ],
        },
        InspectCase {
            tag: "info_1440",
            sheet: Some("info-notes"),
            w_px: 1440,
            h_px: 900,
            required_wids: &["toolbar.home", "toolbar.info_add_constant", "toolbar.export", "toolbar.split"],
        },
        InspectCase {
            tag: "results_1440",
            sheet: Some("rs-anova"),
            w_px: 1440,
            h_px: 900,
            required_wids: &["toolbar.home", "toolbar.edit_params", "toolbar.interpret", "toolbar.export", "toolbar.split"],
        },
        InspectCase {
            tag: "graph_1440",
            sheet: Some("gs-xy"),
            w_px: 1440,
            h_px: 900,
            required_wids: &["toolbar.home", "toolbar.graph_type", "toolbar.export_figure", "toolbar.split"],
        },
        InspectCase {
            tag: "layout_1440",
            sheet: Some("ls-fig"),
            w_px: 1440,
            h_px: 900,
            required_wids: &["toolbar.home", "toolbar.layout_composer", "toolbar.export_figure", "toolbar.split"],
        },
        InspectCase {
            tag: "layout_900",
            sheet: Some("ls-fig"),
            w_px: 900,
            h_px: 700,
            required_wids: &["toolbar.home", "toolbar.group.sheet", "toolbar.layout_composer", "toolbar.export_figure", "toolbar.split"],
        },
        InspectCase {
            tag: "data_900",
            sheet: Some("ds-xy"),
            w_px: 900,
            h_px: 700,
            required_wids: &["toolbar.home", "toolbar.group.export", "toolbar.group.pane", "toolbar.command_palette"],
        },
    ];

    for case in &cases {
        let InspectCase { tag, sheet, w_px, h_px, required_wids } = *case;
        let mut app = app_for_context(&base, sheet, false)?;
        let req = json!({
            "id": tag,
            "method": "ui.inspect",
            "params": { "width": w_px, "height": h_px, "scale_factor": 1.0, "include_bounds": true }
        });
        let resp: Value = serde_json::from_str(&app.dispatch_control_line(&req.to_string())).map_err(|e| format!("[{tag}] parse ui.inspect: {e}"))?;
        if resp.get("ok") != Some(&json!(true)) {
            return Err(format!("[{tag}] ui.inspect failed: {resp}"));
        }
        let mut nodes = Vec::new();
        walk_inspect_toolbar_nodes(&resp["result"], &mut nodes);
        for &req_wid in required_wids {
            if !nodes.iter().any(|m| m.get("widget_id").and_then(Value::as_str) == Some(req_wid)) {
                return Err(format!("[{tag}] ui.inspect missing expected toolbar widget `{req_wid}`"));
            }
        }
        for m in &nodes {
            let wid = m.get("widget_id").and_then(Value::as_str).unwrap_or("");
            let role = m.get("role").and_then(Value::as_str).unwrap_or("").trim();
            if role.is_empty() {
                return Err(format!("[{tag}] ui.inspect §9.1 toolbar node `{wid}` missing AccessKit role"));
            }
            let label = m.get("label").and_then(Value::as_str).unwrap_or("").trim();
            if label.is_empty() {
                return Err(format!("[{tag}] ui.inspect §9.1 unlabelled toolbar node `{wid}`"));
            }
            let enabled = m.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            if !enabled {
                let reason = m.get("disabled_reason").and_then(Value::as_str).unwrap_or("").trim();
                if reason.is_empty() {
                    return Err(format!("[{tag}] ui.inspect §9.1 disabled toolbar node `{wid}` missing disabled_reason"));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn right_global_leading_divider_anchors_export_when_open_and_collapses_to_single_when_narrow() -> TestRes {
    let base = ShellFixture::rich_workspace_app();

    // 1. Wide viewports with an open elastic gap (> 2 pt): BOTH the trailing divider after
    //    `MiddleContextual` (or `Clipboard`) AND a crisp leading divider on the left edge of
    //    `Export` must be present (`docs/implementation/gui-layout-spec.md` §3.2).
    for &(ctx_name, sheet_opt, vw, vh) in &[
        ("EmptyWorkspace", None, 1440.0, 900.0),
        ("DataStructured", Some("ds-xy"), 1440.0, 900.0),
        ("GraphSheet", Some("gs-xy"), 1440.0, 900.0),
        ("DataStructured", Some("ds-xy"), 1280.0, 800.0),
    ] {
        let tag = format!("leading_div_open {ctx_name} {vw}x{vh}");
        let app = app_for_context(&base, sheet_opt, false)?;
        let driver = ShellFixture::driver_for_locale(app, "en", 1.0, vw, vh);
        let caps = caption_map(&driver);
        let export_cap = *caps.get("toolbar.group.export").ok_or_else(|| format!("[{tag}] missing export caption"))?;
        let prev_right = caps.values().filter(|r| r.right() <= export_cap.left() + 0.5).map(|r| r.right()).fold(0.0_f32, f32::max);
        let between: Vec<Rect> = driver
            .frame_meta()
            .toolbar_grid
            .iter()
            .filter_map(|m| match m {
                ToolbarGridMark::Divider { rect } if rect.left() >= prev_right - 0.6 && rect.right() <= export_cap.left() + 0.6 => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(between.len(), 2, "[{tag}] expected trailing middle divider + leading Export divider, got {between:?}");
        assert!(
            (between[0].left() - prev_right).abs() <= 0.6,
            "[{tag}] trailing middle divider drifted from prev group right ({prev_right}): {:?}",
            between[0]
        );
        assert!(
            (between[1].right() - export_cap.left()).abs() <= 0.6,
            "[{tag}] leading Export divider must anchor on Export left edge ({}): {:?}",
            export_cap.left(),
            between[1]
        );
        assert!(
            between[1].left() - between[0].right() > 2.0,
            "[{tag}] elastic gap between trailing and leading dividers must exceed 2 pt: {between:?}"
        );
    }

    // 2. Narrow viewports where the elastic gap collapses (e.g. tight widths around 870–900 pt):
    //    NEVER paint a double vertical line before `Export` — strictly ONE divider when gap <= 2 pt.
    let mut saw_collapsed = false;
    for &(ctx_name, sheet_opt, vw, vh) in &[
        ("GraphSheet", Some("gs-xy"), 900.0, 700.0),
        ("GraphSheet", Some("gs-xy"), 870.0, 700.0),
        ("DataStructured", Some("ds-xy"), 900.0, 700.0),
        ("DataStructured", Some("ds-xy"), 870.0, 700.0),
    ] {
        let tag = format!("leading_div_narrow {ctx_name} {vw}x{vh}");
        let app = app_for_context(&base, sheet_opt, false)?;
        let driver = ShellFixture::driver_for_locale(app, "en", 1.0, vw, vh);
        let caps = caption_map(&driver);
        let export_cap = *caps.get("toolbar.group.export").ok_or_else(|| format!("[{tag}] missing export caption"))?;
        let mut prev_right = caps.values().filter(|r| r.right() <= export_cap.left() + 0.5).map(|r| r.right()).fold(0.0_f32, f32::max);
        if let Some(more) = driver.frame_meta().find_by_widget_id("toolbar.overflow")
            && more.clipped_rect.right() <= export_cap.left() + 0.5
        {
            prev_right = prev_right.max(more.clipped_rect.right());
        }
        let between: Vec<Rect> = driver
            .frame_meta()
            .toolbar_grid
            .iter()
            .filter_map(|m| match m {
                ToolbarGridMark::Divider { rect } if rect.left() >= prev_right - 0.6 && rect.right() <= export_cap.left() + 0.6 => Some(*rect),
                _ => None,
            })
            .collect();
        if export_cap.left() - prev_right < 48.0 {
            saw_collapsed = true;
            assert_eq!(between.len(), 1, "[{tag}] collapsed elastic gap must emit strictly ONE divider (no double line), got {between:?}");
        } else {
            assert_eq!(between.len(), 2, "[{tag}] open elastic gap must emit trailing + leading Export divider, got {between:?}");
            assert!(between[1].left() - between[0].right() >= 23.5, "[{tag}] adjacent dividers too close (double line): {between:?}");
        }
    }
    assert!(saw_collapsed, "narrow sweep must exercise at least one collapsed-gap single-divider case");
    Ok(())
}

#[test]
fn toolbar_analyze_keeps_exact_xy_coordinates_across_data_result_and_graph_sheets() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let sheet_contexts: &[(&str, &str)] =
        &[("DataStructured", "ds-xy"), ("DataMultipleVariables", "ds-mv"), ("ResultSheet", "rs-anova"), ("GraphSheet", "gs-xy")];

    for locale in ["en", "de"] {
        for &(vw, vh) in &[(1440.0_f64, 900.0_f64), (1280.0_f64, 800.0_f64)] {
            let mut baseline_analyze: Option<Rect> = None;
            let mut baseline_analyze_opts: Option<Rect> = None;
            for &(ctx_name, sheet_id) in sheet_contexts {
                let tag = format!("analyze_xy {ctx_name} {locale} {vw}x{vh}");
                let app = app_for_context(&base, Some(sheet_id), false)?;
                let driver = ShellFixture::driver_for_locale(app, locale, 1.0, vw, vh);
                assert_clean_parity_and_a11y(&driver, &tag)?;

                let analyze_rect = widget_rect(&driver, "toolbar.analyze")?;
                let analyze_opts_rect = widget_rect(&driver, "toolbar.analyze.options")?;
                if let (Some(exp), Some(exp_opts)) = (baseline_analyze, baseline_analyze_opts) {
                    assert_rect_x_invariant(analyze_rect, exp, &format!("[{tag}] toolbar.analyze"))?;
                    assert_rect_x_invariant(analyze_opts_rect, exp_opts, &format!("[{tag}] toolbar.analyze.options"))?;
                } else {
                    baseline_analyze = Some(analyze_rect);
                    baseline_analyze_opts = Some(analyze_opts_rect);
                }
            }
        }
    }
    Ok(())
}
