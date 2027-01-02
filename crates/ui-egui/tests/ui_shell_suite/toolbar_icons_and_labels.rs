//! Uniform 2×N Swiss Grid toolbar anti-drift invariants, unified Material Symbols Rounded
//! icon catalog (`V8.2`), `V8.7` distinct `fill=1` toggles, 4-role Flexoki workflow landmarks
//! on ~80% neutral ground (`V2.2`), zero collapses at `1440×900` & `1280×800` (`en` & `de`),
//! canvas Pairwise HUD non-overlap/localization, and `ui.inspect` §9.1 audit (`R36.3`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::prelude::*;
use std::collections::BTreeMap;

use curvebook_ui_egui::egui_shell::frame_meta::ToolbarGridMark;
use curvebook_ui_egui::egui_shell::icons::{ICON_REGISTRY, ICON_TOOLBAR_PT, IconId, IconWeight, ToolbarIconInk, rasterize_icon};

const UTILITY_GROUPS: [&str; 7] = [
    "toolbar.group.home",
    "toolbar.group.undo",
    "toolbar.group.clipboard",
    "toolbar.group.pane",
    "toolbar.group.workspace",
    "toolbar.group.write",
    "toolbar.group.text",
];

const SWISS_OUTER_LANDMARKS: [&str; 28] = [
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

type SwissCell<'a> = (&'a str, Rect, Rect, Option<(IconId, ToolbarIconInk)>);

fn near_pt(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.55
}

fn select_sheet(app: &mut UiApp, sheet_id: &str) -> Result<(), String> {
    app.execute_command("sheet.select", json!({ "sheet_id": sheet_id })).map_err(|e| e.to_string())?;
    app.sync_views();
    Ok(())
}

/// Collect every `Shape::Text` string whose bounding box center falls inside `rect`.
fn painted_texts_in_rect(driver: &EguiHumanPathDriver<'_, ShellTestState>, rect: Rect) -> Vec<String> {
    fn walk(shape: &Shape, rect: Rect, out: &mut Vec<String>) {
        match shape {
            Shape::Text(t) => {
                let bounds = t.visual_bounding_rect();
                if rect.expand(1.5).contains(bounds.center()) {
                    let text = t.galley.text().trim();
                    if !text.is_empty() {
                        out.push(text.to_owned());
                    }
                }
            }
            Shape::Vec(children) => {
                for child in children {
                    walk(child, rect, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for cs in driver.clipped_shapes() {
        walk(&cs.shape, rect, &mut out);
    }
    out
}

fn walk_inspect_nodes<'a>(node: &'a Value, prefix: &str, out: &mut Vec<&'a serde_json::Map<String, Value>>) {
    match node {
        Value::Object(map) => {
            if map.get("widget_id").and_then(Value::as_str).is_some_and(|w| w.starts_with(prefix) && w != "toolbar.project_title") {
                out.push(map);
            }
            for child in map.values() {
                walk_inspect_nodes(child, prefix, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                walk_inspect_nodes(item, prefix, out);
            }
        }
        _ => {}
    }
}

fn expected_swiss_landmark_ink(wid: &str) -> ToolbarIconInk {
    match wid {
        "toolbar.new" | "toolbar.new_sheet" | "toolbar.import" => ToolbarIconInk::Cyan,
        "toolbar.analyze" | "toolbar.interpret" => ToolbarIconInk::Purple,
        "toolbar.exclude" | "toolbar.graph_type" | "toolbar.table_from_tab" | "toolbar.layout_composer" | "toolbar.info_add_constant" => {
            ToolbarIconInk::Orange
        }
        "toolbar.export_figure" | "toolbar.export" => ToolbarIconInk::Blue,
        _ => ToolbarIconInk::Neutral,
    }
}

fn assert_swiss_grid_expanded_groups(driver: &EguiHumanPathDriver<'_, ShellTestState>, ctx_name: &str, tag: &str) {
    let collapsed: Vec<&str> = driver
        .frame_meta()
        .entries
        .iter()
        .filter(|e| e.widget_id.starts_with("toolbar.group.") || e.widget_id == "toolbar.overflow")
        .map(|e| e.widget_id.as_str())
        .collect();
    assert!(collapsed.is_empty(), "[{tag}] zero toolbar groups may collapse, found {collapsed:?}");

    if ctx_name != "EmptyWorkspace" {
        for wid in ["toolbar.new_sheet", "toolbar.sheet_rename", "toolbar.add_floating_note", "toolbar.sheet_freeze", "toolbar.sheet_delete"] {
            assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "[{tag}] Sheet missing `{wid}`");
        }
        let col2_top = if ctx_name.starts_with("Data") { "toolbar.sheet_transpose" } else { "toolbar.sheet_duplicate" };
        assert!(driver.frame_meta().find_by_widget_id(col2_top).is_some(), "[{tag}] Sheet missing `{col2_top}`");
    }
    if matches!(ctx_name, "GraphSheet" | "LayoutSheet") {
        for wid in [
            "toolbar.text_bold",
            "toolbar.text_italic",
            "toolbar.text_options",
            "toolbar.text_underline",
            "toolbar.text_align",
            "toolbar.text_color",
            "toolbar.write_text_box",
            "toolbar.write_image",
            "toolbar.link_constant",
        ] {
            assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "[{tag}] missing expanded `{wid}`");
        }
    }
    if ctx_name.starts_with("Data") {
        for wid in ["toolbar.import", "toolbar.refresh_links"] {
            assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "[{tag}] Import missing `{wid}`");
        }
    }
}

fn assert_swiss_grid_cells_and_inks(
    driver: &EguiHumanPathDriver<'_, ShellTestState>,
    cells: &[SwissCell<'_>],
    splits: &[Rect],
    upper: f32,
    tag: &str,
) {
    let lower = upper + 40.0;
    let mut neutral_glyphs = 0usize;
    let mut total_glyphs = 0usize;
    for &(wid, rect, icon, glyph) in cells {
        assert!(
            near_pt(icon.width(), ICON_TOOLBAR_PT) && near_pt(icon.height(), ICON_TOOLBAR_PT),
            "[{tag}] `{wid}` must paint single uniform {ICON_TOOLBAR_PT} pt icon, got {icon:?}"
        );
        assert!(near_pt(rect.height(), 36.0), "[{tag}] `{wid}` must be 36 pt tall, got {rect:?}");
        assert!(near_pt(rect.top(), upper) || near_pt(rect.top(), lower), "[{tag}] `{wid}` off 2-row grid: {rect:?}");
        let is_split_trig = wid.ends_with(".options") || matches!(wid, "toolbar.paste_special" | "toolbar.graph_options");
        let is_split_main = !is_split_trig && splits.iter().any(|sr| sr.contains_rect(rect.shrink(0.5)));
        let expected_w = if is_split_trig {
            16.0
        } else if is_split_main {
            28.0
        } else {
            36.0
        };
        assert!(near_pt(rect.width(), expected_w), "[{tag}] `{wid}` expected width {expected_w} pt, got {rect:?}");

        let texts = painted_texts_in_rect(driver, rect);
        assert!(texts.is_empty(), "[{tag}] `{wid}` unexpectedly painted visible button text {texts:?}");

        if let Some((icon_id, ink)) = glyph {
            assert!(icon_id.has_toolbar(), "[{tag}] `{wid}` uses {icon_id:?} without toolbar SVG");
            total_glyphs += 1;
            if ink == ToolbarIconInk::Neutral {
                neutral_glyphs += 1;
            }
            assert_eq!(ink, expected_swiss_landmark_ink(wid), "[{tag}] `{wid}` has wrong landmark ink {ink:?}");
        }
    }
    let neutral_pct = (neutral_glyphs as f32) / (total_glyphs.max(1) as f32);
    assert!(neutral_pct >= 0.75, "[{tag}] neutral toolbar budget fell below 75%: {neutral_glyphs}/{total_glyphs}");
}

fn assert_swiss_grid_group_columns(group_id: &str, cap_rect: Rect, cells: &[SwissCell<'_>], splits: &[Rect], upper: f32, tag: &str) -> TestRes {
    let lower = upper + 40.0;
    if group_id == "toolbar.group.workspace" {
        for &(_, rect, _, glyph) in cells {
            if cap_rect.x_range().contains(rect.center().x)
                && let Some((_, ink)) = glyph
            {
                assert_eq!(ink, ToolbarIconInk::Neutral, "[{tag}] Help group must stay 100% neutral");
            }
        }
        return Ok(());
    }
    let mut top_cols: Vec<Rect> = Vec::new();
    let mut bot_cols: Vec<Rect> = Vec::new();
    for &(wid, rect, _, glyph) in cells {
        if !cap_rect.x_range().contains(rect.center().x) {
            continue;
        }
        if UTILITY_GROUPS.contains(&group_id)
            && let Some((_, ink)) = glyph
        {
            assert_eq!(ink, ToolbarIconInk::Neutral, "[{tag}] utility group `{group_id}` button `{wid}` must be Neutral");
        }
        if wid.ends_with(".options") || matches!(wid, "toolbar.paste_special" | "toolbar.graph_options") {
            continue;
        }
        let col_rect = splits.iter().copied().find(|sr| sr.contains_rect(rect.shrink(0.5))).unwrap_or(rect);
        if near_pt(col_rect.top(), upper) {
            top_cols.push(col_rect);
        } else if near_pt(col_rect.top(), lower) {
            bot_cols.push(col_rect);
        } else {
            return Err(format!("[{tag}] `{wid}` in `{group_id}` off grid rows: {col_rect:?}"));
        }
    }
    top_cols.sort_by(|a, b| a.left().total_cmp(&b.left()));
    bot_cols.sort_by(|a, b| a.left().total_cmp(&b.left()));
    assert!(!top_cols.is_empty(), "[{tag}] `{group_id}` has empty top row");
    assert_eq!(top_cols.len(), bot_cols.len(), "[{tag}] `{group_id}` violates strict 2-row Swiss Grid");
    for (col_idx, (t, b)) in top_cols.iter().zip(bot_cols.iter()).enumerate() {
        assert!(near_pt(t.left(), b.left()) && near_pt(t.right(), b.right()), "[{tag}] `{group_id}` col {col_idx} misaligned: {t:?} vs {b:?}");
    }
    Ok(())
}

fn verify_swiss_grid_context_frame(
    driver: &EguiHumanPathDriver<'_, ShellTestState>,
    ctx_name: &str,
    locale: &str,
    tag: &str,
    baseline_outer: &mut Option<BTreeMap<&'static str, Rect>>,
) -> TestRes {
    let parity = driver.verify_pixel_to_hit_box_parity();
    assert!(
        parity.violations.is_empty(),
        "[{tag}] parity/overlap violations: {:?}",
        parity.violations.iter().map(|v| (&v.check, &v.widget_id, &v.detail)).collect::<Vec<_>>()
    );
    assert_swiss_grid_expanded_groups(driver, ctx_name, tag);

    let mut captions = Vec::new();
    let mut cells = Vec::new();
    let mut splits = Vec::new();
    let mut dividers = Vec::new();
    for mark in &driver.frame_meta().toolbar_grid {
        match mark {
            ToolbarGridMark::Caption { group_id, rect } => captions.push((*group_id, *rect)),
            ToolbarGridMark::Cell { widget_id, rect, icon, glyph } => cells.push((widget_id.as_str(), *rect, *icon, *glyph)),
            ToolbarGridMark::Split { rect } => splits.push(*rect),
            ToolbarGridMark::Divider { rect } => dividers.push(*rect),
        }
    }
    let (_, first_cap) = captions.first().ok_or("missing toolbar caption")?;
    let upper = first_cap.bottom() + 4.0;

    if let Some(&(_, import_cap)) = captions.iter().find(|(id, _)| *id == "toolbar.group.import") {
        let cap_texts = painted_texts_in_rect(driver, import_cap);
        let expected_cap = if locale == "de" { "Importieren" } else { "Import" };
        assert_eq!(cap_texts, vec![expected_cap], "[{tag}] Import caption must be `{expected_cap}`, got {cap_texts:?}");
    }

    assert_swiss_grid_cells_and_inks(driver, &cells, &splits, upper, tag);
    for &(group_id, cap_rect) in &captions {
        assert_swiss_grid_group_columns(group_id, cap_rect, &cells, &splits, upper, tag)?;
    }

    // Zero trapped elastic void inside `Import` / trailing middle group (`#505`), plus crisp leading
    // divider on the left edge of `Export` whenever the elastic gap stays open (`> 2 pt`).
    let mut div_iter = dividers.iter();
    for pair in captions.windows(2) {
        let [(before_id, before), (after_id, after)] = pair else { continue };
        let div = div_iter.next().ok_or_else(|| format!("[{tag}] missing divider after `{before_id}`"))?;
        assert!(near_pt(div.left(), before.right()), "[{tag}] divider after `{before_id}` trapped whitespace: {} vs {}", before.right(), div.left());
        assert!(div.right() <= after.left() + 0.6, "[{tag}] divider before `{after_id}` overlapped: {} vs {}", div.right(), after.left());
        if *after_id == "toolbar.group.export" && after.left() - div.right() >= 36.0 {
            let leading = div_iter.next().ok_or_else(|| format!("[{tag}] missing leading divider before `Export`"))?;
            assert!(
                leading.left() >= div.right() + 23.5 && near_pt(leading.right(), after.left()),
                "[{tag}] leading divider before Export misaligned: trailing={div:?}, leading={leading:?}, export={after:?}"
            );
        }
    }
    assert!(div_iter.next().is_none(), "[{tag}] unexpected extra divider(s) in toolbar");

    let mut cur_outer = BTreeMap::new();
    for &wid in &SWISS_OUTER_LANDMARKS {
        cur_outer.insert(wid, widget_rect(driver, wid)?);
    }
    if let Some(exp) = baseline_outer {
        for (&wid, &r) in &cur_outer {
            let e = exp[wid];
            assert!(
                near_pt(r.left(), e.left()) && near_pt(r.right(), e.right()) && near_pt(r.top(), e.top()) && near_pt(r.bottom(), e.bottom()),
                "[{tag}] outer landmark `{wid}` drifted: expected {e:?}, got {r:?}"
            );
        }
    } else {
        *baseline_outer = Some(cur_outer);
    }
    Ok(())
}

fn audit_ui_inspect_toolbar_and_rail(app: &mut UiApp, tag: &str, w_px: u32, h_px: u32, scale_factor: f32, check_nav_rail: bool) -> TestRes {
    let req = json!({
        "id": tag,
        "method": "ui.inspect",
        "params": { "width": w_px, "height": h_px, "scale_factor": scale_factor, "include_bounds": true }
    });
    let resp: Value = serde_json::from_str(&app.dispatch_control_line(&req.to_string())).map_err(|e| format!("[{tag}] parse ui.inspect: {e}"))?;
    assert_eq!(resp.get("ok"), Some(&json!(true)), "[{tag}] ui.inspect failed: {resp}");

    let mut toolbar_nodes = Vec::new();
    walk_inspect_nodes(&resp["result"], "toolbar.", &mut toolbar_nodes);
    assert!(!toolbar_nodes.is_empty(), "[{tag}] expected toolbar nodes in ui.inspect");
    for node in &toolbar_nodes {
        let wid = node.get("widget_id").and_then(Value::as_str).unwrap_or("");
        let role = node.get("role").and_then(Value::as_str).unwrap_or("").trim();
        let label = node.get("label").and_then(Value::as_str).unwrap_or("").trim();
        assert!(!role.is_empty(), "[{tag}] §9.1 `{wid}` missing AccessKit role");
        assert!(!label.is_empty(), "[{tag}] §9.1 `{wid}` missing AccessKit label");
        if !node.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
            let reason = node.get("disabled_reason").and_then(Value::as_str).unwrap_or("").trim();
            assert!(!reason.is_empty(), "[{tag}] §9.1 disabled `{wid}` missing disabled_reason");
        }
    }
    if check_nav_rail {
        let mut nav_nodes = Vec::new();
        walk_inspect_nodes(&resp["result"], "nav.", &mut nav_nodes);
        assert!(!nav_nodes.is_empty(), "[{tag}] expected collapsed Navigator rail nodes in ui.inspect");
        for node in &nav_nodes {
            let wid = node.get("widget_id").and_then(Value::as_str).unwrap_or("");
            let label = node.get("label").and_then(Value::as_str).unwrap_or("").trim();
            assert!(!label.is_empty(), "[{tag}] §9.1 collapsed rail node `{wid}` missing label");
        }
    }
    Ok(())
}

fn capture_swiss_screenshots_if_requested(base: &UiApp) -> TestRes {
    let Ok(dir_str) = std::env::var("CB_R36_3_SWISS_SHOT_DIR") else {
        return Ok(());
    };
    let out_dir = PathBuf::from(dir_str);
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("create shot dir: {e}"))?;

    let matrix: &[(&str, &str, &str, u32, u32, f32, &str)] = &[
        ("data_en_1440_light_1x", "ds-xy", "en", 1440, 900, 1.0, "light"),
        ("data_en_1440_light_2x", "ds-xy", "en", 1440, 900, 2.0, "light"),
        ("data_de_1280_light_1x", "ds-xy", "de", 1280, 800, 1.0, "light"),
        ("data_en_900_light_1x", "ds-xy", "en", 900, 700, 1.0, "light"),
        ("graph_en_1440_light_1x", "gs-xy", "en", 1440, 900, 1.0, "light"),
        ("graph_en_1440_light_2x", "gs-xy", "en", 1440, 900, 2.0, "light"),
        ("graph_de_1280_light_1x", "gs-xy", "de", 1280, 800, 1.0, "light"),
        ("graph_de_900_light_1x", "gs-xy", "de", 900, 700, 1.0, "light"),
        ("graph_en_1440_dark_2x", "gs-xy", "en", 1440, 900, 2.0, "dark"),
        ("graph_en_1440_hc_2x", "gs-xy", "en", 1440, 900, 2.0, "high_contrast"),
        ("results_en_1440_light_2x", "rs-anova", "en", 1440, 900, 2.0, "light"),
        ("results_de_1280_dark_1x", "rs-anova", "de", 1280, 800, 1.0, "dark"),
        ("layout_en_1440_light_2x", "ls-fig", "en", 1440, 900, 2.0, "light"),
        ("layout_de_1280_hc_1x", "ls-fig", "de", 1280, 800, 1.0, "high_contrast"),
    ];
    for &(name, sheet_id, locale, w_px, h_px, scale, theme) in matrix {
        let mut app = app_for_context(base, Some(sheet_id), false)?;
        let _ = app.dispatch_control_line(&json!({ "id": "loc", "method": "ui.locale.set", "params": { "locale": locale } }).to_string());
        let _ = app.dispatch_control_line(&json!({ "id": "thm", "method": "ui.theme.set", "params": { "mode": theme } }).to_string());
        audit_ui_inspect_toolbar_and_rail(&mut app, name, w_px, h_px, scale, false)?;
        let shot_path = out_dir.join(format!("{name}.png"));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (shot_w_px, shot_h_px) = (((w_px as f32) * scale).round() as u32, ((h_px as f32) * scale).round() as u32);
        let req = json!({
            "id": format!("shot_{name}"),
            "method": "ui.screenshot",
            "params": { "path": shot_path.to_string_lossy(), "width_px": shot_w_px, "height_px": shot_h_px, "scale_factor": scale }
        });
        let resp: Value = serde_json::from_str(&app.dispatch_control_line(&req.to_string())).map_err(|e| format!("[{name}] screenshot: {e}"))?;
        assert_eq!(resp.get("ok"), Some(&json!(true)), "[{name}] ui.screenshot failed: {resp}");
    }
    Ok(())
}

#[test]
fn unified_material_symbols_catalog_has_zero_phosphor_and_distinct_v8_7_fills() -> TestRes {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().and_then(|p| p.parent()).ok_or("ui-egui lives under crates/ui-egui")?;
    let icons_root = repo_root.join("assets/ui/icons");

    assert!(!icons_root.join("base").exists(), "retired Phosphor directory assets/ui/icons/base/ must not exist");

    let mut seen_ids = BTreeSet::new();
    for spec in ICON_REGISTRY {
        assert!(seen_ids.insert(spec.id), "duplicate IconId {:?}", spec.id);
        assert!(repo_root.join(spec.regular_asset_path).is_file(), "missing asset {}", spec.regular_asset_path);
        assert!(!spec.regular_asset_path.contains("/base/"), "{} still references retired base/", spec.name);
        assert!(!spec.regular_asset_path.ends_with("_solid.svg"), "{} still references retired *_solid.svg", spec.name);
        assert!(!spec.regular_asset_path.contains("opsz20"), "{} must not use opsz=20", spec.name);

        if let Some(tb_path) = spec.toolbar_asset_path {
            assert_eq!(tb_path, spec.regular_asset_path, "{}: toolbar glyph must share the unified fill=0 family", spec.name);
        }
        if let Some(fill_svg) = spec.fill_svg {
            let fill_path = spec.fill_asset_path.ok_or_else(|| format!("{}: fill_svg missing fill_asset_path", spec.name))?;
            assert_ne!(fill_path, spec.regular_asset_path, "{}: fill_asset_path aliases regular_asset_path", spec.name);
            assert_ne!(fill_svg.trim(), spec.regular_svg.trim(), "{}: fill=1 SVG is identical to fill=0 SVG", spec.name);
            let reg = rasterize_icon(spec.id, IconWeight::Regular, 24, 24).map_err(|e| e.to_string())?;
            let fill = rasterize_icon(spec.id, IconWeight::Fill, 24, 24).map_err(|e| e.to_string())?;
            assert_ne!(reg.pixels(), fill.pixels(), "{}: fill=1 pixels match fill=0 at 24px", spec.name);
        }
    }
    assert_eq!(seen_ids.len(), IconId::ALL.len());

    let mut app = ShellFixture::rich_workspace_app();
    app.host_draws_menu_bar = false;
    select_sheet(&mut app, "gs-xy")?;
    let driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
    let palette_users: Vec<&str> = driver
        .frame_meta()
        .toolbar_grid
        .iter()
        .filter_map(|m| match m {
            ToolbarGridMark::Cell { widget_id, glyph: Some((IconId::Palette, _)), .. } => Some(widget_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(palette_users, vec!["toolbar.graph_palette"], "only toolbar.graph_palette should paint IconId::Palette on GraphSheet");
    let paint_roller_users: Vec<&str> = driver
        .frame_meta()
        .toolbar_grid
        .iter()
        .filter_map(|m| match m {
            ToolbarGridMark::Cell { widget_id, glyph: Some((IconId::PaintRoller, _)), .. } => Some(widget_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        paint_roller_users,
        vec!["toolbar.apply_style_from"],
        "toolbar.apply_style_from must be promoted onto GraphSheet toolbar with IconId::PaintRoller"
    );
    Ok(())
}

/// Programmatic anti-drift lock for the Uniform 2×N Swiss Grid Toolbar (`V2.2`, `V4.8`, `V4.11`,
/// `V7.6`, `V7.7`, `V8.1`, `V8.6`, `#505`, `R36.3`) across ALL 7 sheet contexts at BOTH `1440×900`
/// and `1280×800` in BOTH `en` and `de`.
#[test]
fn uniform_swiss_grid_toolbar_anti_drift_invariants() -> TestRes {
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

    for locale in ["en", "de"] {
        for &(vw, vh) in &[(1440.0_f64, 900.0_f64), (1280.0_f64, 800.0_f64)] {
            let mut baseline_outer: Option<BTreeMap<&'static str, Rect>> = None;
            for &(ctx_name, sheet_opt) in contexts {
                let tag = format!("{ctx_name} {locale} {vw}x{vh}");
                let app = app_for_context(&base, sheet_opt, false)?;
                let driver = ShellFixture::driver_for_locale(app, locale, 1.0, vw, vh);
                verify_swiss_grid_context_frame(&driver, ctx_name, locale, &tag, &mut baseline_outer)?;
            }
        }
    }
    Ok(())
}

#[test]
fn preferences_button_and_pairwise_canvas_hud_work_without_overlap_in_en_and_de() -> TestRes {
    let base = ShellFixture::rich_workspace_app();

    let mut app = app_for_context(&base, Some("ds-xy"), false)?;
    let mut driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
    assert!(!driver.state().app.egui_views.app_modals.preferences_open);
    driver.click_widget_id("toolbar.preferences")?;
    assert!(driver.state().app.egui_views.app_modals.preferences_open, "toolbar.preferences must open Preferences modal");

    for locale in ["en", "de"] {
        for &(vw, vh) in &[(1440.0_f64, 900.0_f64), (1280.0_f64, 800.0_f64), (900.0_f64, 700.0_f64)] {
            let tag = format!("pairwise_hud {locale} {vw}x{vh}");
            app = app_for_context(&base, Some("gs-xy"), false)?;
            let driver = ShellFixture::driver_for_locale(app, locale, 1.0, vw, vh);
            let parity = driver.verify_pixel_to_hit_box_parity();
            assert!(
                parity.violations.is_empty(),
                "[{tag}] parity violations: {:?}",
                parity.violations.iter().map(|v| (&v.check, &v.widget_id, &v.detail)).collect::<Vec<_>>()
            );
            assert!(
                driver.frame_meta().find_by_widget_id("canvas.pairwise_hud").is_none(),
                "[{tag}] XY scatter graph without comparisons must not stamp canvas.pairwise_hud onto the canvas"
            );
            // CB-1978: When rendered on a categorical graph, `graph.setSpec` sets `kind: "Column"`
            // directly (no unknown `patch` key, no `.ok()`), and `canvas.pairwise_hud` MUST render
            // strictly outside white figure paper (`paper_rect`) with localized text.
            let mut cat_app = app_for_context(&base, Some("gs-xy"), false)?;
            cat_app
                .execute_command("graph.setSpec", json!({ "sheet_id": "gs-xy", "kind": "Column" }))
                .map_err(|e| format!("[{tag}] graph.setSpec Column failed: {e}"))?;
            let cat_drv = ShellFixture::driver_for_locale(cat_app, locale, 1.0, vw, vh);
            let hud = cat_drv
                .frame_meta()
                .find_by_widget_id("canvas.pairwise_hud")
                .ok_or_else(|| format!("[{tag}] CB-1978: missing canvas.pairwise_hud on Column graph"))?;
            if locale == "de" {
                assert!(!hud.label.contains("Pairwise / Letters"), "[{tag}] canvas.pairwise_hud leaked untranslated English label `{}`", hud.label);
            }
            let paper = cat_drv
                .state()
                .views
                .canvas_view
                .last_paper_rect_pt
                .ok_or_else(|| format!("[{tag}] CB-1978: missing last_paper_rect_pt for Column graph"))?;
            let r = hud.clipped_rect;
            let strictly_outside = r.bottom() <= paper.top() + 0.5
                || r.top() >= paper.bottom() - 0.5
                || r.left() >= paper.right() - 0.5
                || r.right() <= paper.left() + 0.5;
            assert!(strictly_outside, "[{tag}] canvas.pairwise_hud ({r:?}) must stay strictly outside figure paper ({paper:?})");
        }
    }
    Ok(())
}

#[test]
fn v8_7_selected_toggles_and_narrow_collapse_pass_ui_inspect_audit() -> TestRes {
    let base = ShellFixture::rich_workspace_app();

    for &(tag, sheet_id, w_px, h_px, collapse_nav) in &[
        ("data_1440_rail_collapsed", "ds-xy", 1440_u32, 900_u32, true),
        ("graph_1440_full", "gs-xy", 1440, 900, false),
        ("results_1440_full", "rs-anova", 1440, 900, false),
        ("graph_1280_full", "gs-xy", 1280, 800, false),
        ("data_900_narrow", "ds-xy", 900, 700, false),
        ("graph_900_narrow", "gs-xy", 900, 700, false),
        ("results_900_narrow", "rs-anova", 900, 700, false),
        ("graph_640_compact", "gs-xy", 640, 420, false),
    ] {
        let mut app = app_for_context(&base, Some(sheet_id), false)?;
        app.nav.navigator_open = !collapse_nav;
        audit_ui_inspect_toolbar_and_rail(&mut app, tag, w_px, h_px, 1.0, collapse_nav)?;
    }
    capture_swiss_screenshots_if_requested(&base)?;
    Ok(())
}

#[test]
fn split_button_halves_have_distinct_names_results_omits_dead_sort_and_split_presets_clean() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let split_pairs = [
        ("toolbar.save", "toolbar.save.options"),
        ("toolbar.new", "toolbar.new.options"),
        ("toolbar.paste", "toolbar.paste_special"),
        ("toolbar.table_clear", "toolbar.table_clear.options"),
        ("toolbar.export", "toolbar.export.options"),
        ("toolbar.export_figure", "toolbar.export_figure.options"),
        ("toolbar.print", "toolbar.print.options"),
        ("toolbar.analyze", "toolbar.analyze.options"),
        ("toolbar.recalculate", "toolbar.recalculate.options"),
        ("toolbar.apply_pipeline", "toolbar.apply_pipeline.options"),
        ("toolbar.graph_change_data", "toolbar.graph_options"),
        ("toolbar.pairwise", "toolbar.pairwise.options"),
        ("toolbar.draw_shape", "toolbar.draw_shape.options"),
    ];
    let mut seen_pairs = std::collections::BTreeSet::new();
    for sheet_opt in [Some("ds-xy"), Some("rs-anova"), Some("gs-xy")] {
        let app = app_for_context(&base, sheet_opt, false)?;
        let driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
        for (main_id, opt_id) in split_pairs {
            if let (Some(main_e), Some(opt_e)) = (driver.frame_meta().find_by_widget_id(main_id), driver.frame_meta().find_by_widget_id(opt_id)) {
                seen_pairs.insert(main_id);
                assert_ne!(
                    main_e.label, opt_e.label,
                    "V7.6: split button `{main_id}` and `{opt_id}` must have distinct accessible names (both `{}`)",
                    main_e.label
                );
            }
        }
        if sheet_opt == Some("rs-anova") {
            assert!(driver.frame_meta().find_by_widget_id("toolbar.sort").is_none(), "Results Change group must not render dead Sort dropdown");
        }
    }
    let unseen: Vec<_> = split_pairs.iter().map(|(main_id, _)| *main_id).filter(|id| !seen_pairs.contains(id)).collect();
    assert!(unseen.is_empty(), "split buttons never rendered on any sheet, so never checked: {unseen:?}");

    // Graph Source Data dropdown: default first, zero duplicate Go to Source Data.
    let graph_app = app_for_context(&base, Some("gs-xy"), false)?;
    let mut g_driver = ShellFixture::driver_for_locale(graph_app, "en", 1.0, 1440.0, 900.0);
    g_driver.click_widget_id("toolbar.graph_options")?;
    let source_items: Vec<_> = g_driver.frame_meta().entries.iter().filter(|e| e.z_layer == ZLayer::DropdownMenu && e.role == "button").collect();
    assert_eq!(source_items.first().map(|e| e.widget_id.as_str()), Some("toolbar.go_to_source_data"));
    assert_eq!(
        source_items.iter().filter(|e| matches!(e.command_id.as_deref(), Some("ui.graph.goToSourceData" | "ui.family.goToSource"))).count(),
        1,
        "Source Data dropdown must not duplicate Go to Source Data"
    );

    // Split Preset popup: zero raw Rust type names (DataSheet/GraphSheet/ResultSheet) and accurate selection.
    let mut split_app = UiApp::new();
    split_app.nav.welcome.open = false;
    exec(&mut split_app, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "title": "Only Data" }))?;
    split_app.sync_views();
    let mut s_driver = ShellFixture::driver_for_locale(split_app, "en", 1.0, 1440.0, 900.0);
    s_driver.click_widget_id("toolbar.split")?;
    for entry in &s_driver.frame_meta().entries {
        if entry.widget_id.starts_with("toolbar.split.preset.") {
            let reason = entry.disabled_reason.as_deref().unwrap_or("");
            assert!(
                !reason.contains("DataSheet") && !reason.contains("GraphSheet") && !reason.contains("ResultSheet"),
                "Split Preset disabled reason must not leak Rust type names: `{reason}`"
            );
        }
    }
    Ok(())
}

#[test]
fn toolbar_distinct_icons_freeze_reason_cluster_scoping_and_hc_disabled_alpha() -> TestRes {
    use curvebook_ui_egui::egui_shell::icons::{IconPalette, toolbar_disabled_alpha};

    let base = ShellFixture::rich_workspace_app();
    let cell_icon = |driver: &EguiHumanPathDriver<'_, ShellTestState>, wid: &str| -> Option<IconId> {
        driver.frame_meta().toolbar_grid.iter().find_map(|m| match m {
            ToolbarGridMark::Cell { widget_id, glyph: Some((icon_id, _)), .. } if widget_id == wid => Some(*icon_id),
            _ => None,
        })
    };

    // 1. Distinct icons replace IconId::Sliders reuse across Data Transform, Result Edit Parameters, and Graph Format.
    let data_drv = ShellFixture::driver_for_locale(app_for_context(&base, Some("ds-xy"), false)?, "en", 1.0, 1440.0, 900.0);
    let res_drv = ShellFixture::driver_for_locale(app_for_context(&base, Some("rs-fit"), false)?, "en", 1.0, 1440.0, 900.0);
    let graph_drv = ShellFixture::driver_for_locale(app_for_context(&base, Some("gs-xy"), false)?, "en", 1.0, 1440.0, 900.0);
    let layout_drv = ShellFixture::driver_for_locale(app_for_context(&base, Some("ls-fig"), false)?, "en", 1.0, 1440.0, 900.0);

    let transform_icon = cell_icon(&data_drv, "toolbar.normalize_simulate").ok_or("missing toolbar.normalize_simulate icon")?;
    let edit_params_icon = cell_icon(&res_drv, "toolbar.edit_params").ok_or("missing toolbar.edit_params icon")?;
    let format_graph_icon = cell_icon(&graph_drv, "toolbar.format").ok_or("missing toolbar.format icon")?;
    assert_ne!(transform_icon, edit_params_icon, "Data Transform and Result Edit Parameters must not share an icon");
    assert_ne!(transform_icon, format_graph_icon, "Data Transform and Graph Format must not share an icon");
    assert_ne!(edit_params_icon, format_graph_icon, "Result Edit Parameters and Graph Format must not share an icon");

    // 2. Specific structural disabled_reason on toolbar.sheet_freeze for Graph and Layout sheets (I5.9).
    for (tag, drv) in [("GraphSheet", &graph_drv), ("LayoutSheet", &layout_drv)] {
        let freeze = drv.frame_meta().find_by_widget_id("toolbar.sheet_freeze").ok_or("missing toolbar.sheet_freeze")?;
        assert!(!freeze.enabled, "{tag}: toolbar.sheet_freeze must be disabled");
        assert_eq!(
            freeze.disabled_reason.as_deref(),
            Some("Graph and layout sheets cannot be frozen"),
            "{tag}: toolbar.sheet_freeze must expose specific structural disabled_reason"
        );
    }

    // 3. Non-clustering ResultSheet omits toolbar.append_cluster; clustering ResultSheet surfaces and enables it.
    assert!(
        res_drv.frame_meta().find_by_widget_id("toolbar.append_cluster").is_none(),
        "non-clustering ResultSheet must omit permanently disabled toolbar.append_cluster"
    );
    let mut clust_app = app_for_context(&base, Some("ds-mv"), false)?;
    for (r, (a, b)) in [(1.0, 2.0), (1.2, 2.1), (8.0, 9.0), (8.4, 9.2)].iter().enumerate() {
        exec(&mut clust_app, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 0, "value": a }))?;
        exec(&mut clust_app, "table.setCell", json!({ "sheet_id": "ds-mv", "row": r, "col": 1, "value": b }))?;
    }
    exec(
        &mut clust_app,
        "analysis.run",
        json!({
            "sheet_id": "rs-cluster-f6",
            "source_sheet_id": "ds-mv",
            "kind": { "Multivariate": { "Clustering": { "k_means_k": 2 } } },
        }),
    )?;
    exec(&mut clust_app, "sheet.select", json!({ "sheet_id": "rs-cluster-f6" }))?;
    clust_app.sync_views();
    let clust_drv = ShellFixture::driver_for_locale(clust_app, "en", 1.0, 1440.0, 900.0);
    let clust_btn =
        clust_drv.frame_meta().find_by_widget_id("toolbar.append_cluster").ok_or("clustering ResultSheet must expose toolbar.append_cluster")?;
    assert!(clust_btn.enabled, "toolbar.append_cluster must be enabled on clustering ResultSheet");
    for wid in ["toolbar.table_from_tab", "toolbar.decimal_format"] {
        let r_non = res_drv.frame_meta().find_by_widget_id(wid).ok_or("missing non-clustering Change btn")?.clipped_rect;
        let r_clu = clust_drv.frame_meta().find_by_widget_id(wid).ok_or("missing clustering Change btn")?.clipped_rect;
        assert!(
            near_pt(r_non.left(), r_clu.left())
                && near_pt(r_non.top(), r_clu.top())
                && near_pt(r_non.right(), r_clu.right())
                && near_pt(r_non.bottom(), r_clu.bottom()),
            "DP2.2: `{wid}` must keep identical coordinates across non-clustering ({r_non:?}) and clustering ({r_clu:?}) ResultSheets"
        );
    }

    // 4. HighContrast disabled icon distinction matches V8.2 (65% vs 100%, clear luminance separation on black).
    let hc_tokens = Tokens::for_mode(UiThemeMode::HighContrast);
    let hc_on = IconPalette::toolbar_solid(&hc_tokens, ToolbarIconInk::Neutral, true, false);
    let hc_off = IconPalette::toolbar_solid(&hc_tokens, ToolbarIconInk::Neutral, false, false);
    assert!((toolbar_disabled_alpha(UiThemeMode::HighContrast) - 0.65).abs() < 1e-4);
    assert!(
        hc_on.primary[0].saturating_sub(hc_off.primary[0]) >= 60,
        "HighContrast disabled icon must be clearly dimmer than enabled neighbor: on={:?}, off={:?}",
        hc_on.primary,
        hc_off.primary
    );
    Ok(())
}

#[test]
fn compact_toolbar_palette_popover_single_column_bounds_and_dismissal() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let app = app_for_context(&base, Some("gs-xy"), false)?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));

    driver.click_widget_id("toolbar.graph_palette")?;
    assert_clean_parity(&driver, "compact palette popover open")?;

    let popup = settled_widget(&driver, "popup.toolbar.palette")?;
    let popup_w = popup.unclipped_rect.width();
    let popup_h = popup.unclipped_rect.height();
    assert!((200.0..=260.0).contains(&popup_w), "compact palette popover width should be ~220 pt (not ~430 pt), got {popup_w:.1}");
    assert!((260.0..=320.0).contains(&popup_h), "compact palette popover height should be ~296 pt (not ~440 pt), got {popup_h:.1}");

    let ak_tree = driver.accesskit_tree().ok_or("missing AccessKit tree while palette popover is open")?;
    let ak_by_id: BTreeMap<_, _> = ak_tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let popup_ak = ak_by_id.get(&popup.accesskit_id).ok_or("popup.toolbar.palette missing AccessKit node")?;
    assert!(!popup_ak.label().unwrap_or("").trim().is_empty(), "popup.toolbar.palette must have non-empty AccessKit label");

    let mut row_rects = Vec::with_capacity(PaletteId::ALL.len());
    for pal in PaletteId::ALL {
        let wid = format!("toolbar.palette_gallery.card.{pal:?}");
        let row = settled_widget(&driver, &wid)?;
        assert!(!row.ellipsized, "palette row {wid} must not ellipsize");
        assert!(
            (26.0..=30.0).contains(&row.unclipped_rect.height()),
            "palette row {wid} should be ~28 pt tall, got {:.1}",
            row.unclipped_rect.height()
        );
        let row_ak = ak_by_id.get(&row.accesskit_id).ok_or_else(|| format!("{wid} missing AccessKit node"))?;
        assert!(!row_ak.label().unwrap_or("").trim().is_empty(), "{wid} must have non-empty AccessKit label");
        row_rects.push((wid, row.unclipped_rect));
    }
    let first_x = row_rects.first().map(|(_, r)| r.min.x).ok_or("no palette rows")?;
    let first_w = row_rects.first().map(|(_, r)| r.width()).ok_or("no palette rows")?;
    for (idx, (wid, rect)) in row_rects.iter().enumerate() {
        assert!((rect.min.x - first_x).abs() <= 1.0, "single-column alignment failed for {wid}: x={:.1} vs {first_x:.1}", rect.min.x);
        assert!((rect.width() - first_w).abs() <= 1.0, "single-column width mismatch for {wid}: w={:.1} vs {first_w:.1}", rect.width());
        if let Some((_, prev)) = idx.checked_sub(1).and_then(|p| row_rects.get(p)) {
            assert!(
                rect.min.y >= prev.max.y - 0.5,
                "single-column vertical stacking failed at {wid}: min.y={:.1} < prev.max.y={:.1}",
                rect.min.y,
                prev.max.y
            );
        }
    }

    // Live switching + idempotent re-click.
    driver.click_widget_id("toolbar.palette_gallery.card.MonochromePrint")?;
    assert!(!has_widget(&driver, "popup.toolbar.palette"));
    assert_eq!(graph_sheet(&driver.state().app, "gs-xy")?.spec.palette, PaletteId::MonochromePrint);

    let undo_before = driver.state().app.session().undo_depth();
    click_seq(&mut driver, &["toolbar.graph_palette", "toolbar.palette_gallery.card.MonochromePrint"])?;
    assert!(!has_widget(&driver, "popup.toolbar.palette"));
    assert_eq!(driver.state().app.session().undo_depth(), undo_before, "re-clicking active palette must not push undo step");

    // Escape dismisses.
    driver.click_widget_id("toolbar.graph_palette")?;
    assert!(has_widget(&driver, "popup.toolbar.palette"));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!has_widget(&driver, "popup.toolbar.palette"), "Escape must dismiss palette popover");

    // Outside click dismisses.
    driver.click_widget_id("toolbar.graph_palette")?;
    assert!(has_widget(&driver, "popup.toolbar.palette"));
    let popup_rect = settled_widget(&driver, "popup.toolbar.palette")?.unclipped_rect;
    let outside = egui::pos2((popup_rect.max.x + 120.0).min(1200.0), (popup_rect.max.y + 120.0).min(760.0));
    assert!(!popup_rect.contains(outside), "test click point must be outside popup");
    driver.click_at(outside)?;
    assert!(!has_widget(&driver, "popup.toolbar.palette"), "outside click must dismiss palette popover");
    Ok(())
}

#[test]
fn anchored_preflight_popover_passed_issues_export_and_dismissal() -> TestRes {
    let base = ShellFixture::rich_workspace_app();
    let app = app_for_context(&base, Some("gs-xy"), false)?;
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));

    // (a) Clean GraphSheet: clicking toolbar.preflight opens popup.toolbar.preflight in Passed state with Export Figure… action.
    driver.click_widget_id("toolbar.preflight")?;
    assert_clean_parity(&driver, "preflight popover passed")?;
    let popup = settled_widget(&driver, "popup.toolbar.preflight")?;
    assert!(
        (260.0..=350.0).contains(&popup.unclipped_rect.width()),
        "preflight popover width should be ~320 pt, got {:.1}",
        popup.unclipped_rect.width()
    );
    assert_eq!(popup.value.as_ref().and_then(|v| v.get("passed")).and_then(Value::as_bool), Some(true));
    assert_eq!(popup.value.as_ref().and_then(|v| v.get("issue_count")).and_then(Value::as_u64), Some(0));
    assert!(has_widget(&driver, "toolbar.preflight.export_figure"), "preflight popover must expose Export Figure… button");

    let ak_tree = driver.accesskit_tree().ok_or("missing AccessKit tree while preflight popover is open")?;
    let ak_by_id: BTreeMap<_, _> = ak_tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let popup_ak = ak_by_id.get(&popup.accesskit_id).ok_or("popup.toolbar.preflight missing AccessKit node")?;
    assert!(!popup_ak.label().unwrap_or("").trim().is_empty(), "popup.toolbar.preflight must have non-empty AccessKit label");

    // Clicking toolbar.preflight again while already open toggles it closed.
    driver.click_widget_id("toolbar.preflight")?;
    assert!(!has_widget(&driver, "popup.toolbar.preflight"), "re-clicking toolbar.preflight must toggle popover closed");

    // (c) Escape and outside click both dismiss cleanly.
    driver.click_widget_id("toolbar.preflight")?;
    assert!(has_widget(&driver, "popup.toolbar.preflight"));
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!has_widget(&driver, "popup.toolbar.preflight"), "Escape must dismiss preflight popover");

    driver.click_widget_id("toolbar.preflight")?;
    assert!(has_widget(&driver, "popup.toolbar.preflight"));
    let pop_rect = settled_widget(&driver, "popup.toolbar.preflight")?.unclipped_rect;
    let outside = egui::pos2((pop_rect.min.x - 120.0).max(40.0), (pop_rect.max.y + 120.0).min(760.0));
    assert!(!pop_rect.contains(outside));
    driver.click_at(outside)?;
    assert!(!has_widget(&driver, "popup.toolbar.preflight"), "outside click must dismiss preflight popover");

    // Clicking Export Figure… closes popover and opens Export Figure dialog.
    driver.click_widget_id("toolbar.preflight")?;
    driver.click_widget_id("toolbar.preflight.export_figure")?;
    assert!(!has_widget(&driver, "popup.toolbar.preflight"), "Export Figure… must close preflight popover");
    assert!(
        matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. }),
        "Export Figure… must open ExportFigure modal"
    );
    driver.press_egui_key(Key::Escape, Modifiers::NONE);

    // (b) & (d) Graph with a real preflight warning (cramped canvas bounds): ui.canvas.preflight JSON stays intact
    // and popup.toolbar.preflight renders the warning issue message.
    let mut warn_app = app_for_context(&base, Some("gs-xy"), false)?;
    exec(
        &mut warn_app,
        "graph.setSpec",
        json!({
            "sheet_id": "gs-xy",
            "spec": { "canvas_size_pt": { "width": 60.0, "height": 50.0 } },
        }),
    )?;
    let resp = call_control(&mut warn_app, &json!({ "id": "pf-1", "method": "ui.canvas.preflight", "params": { "sheet_id": "gs-xy" } }))?;
    assert_eq!(resp.get("ok").and_then(Value::as_bool), Some(true), "ui.canvas.preflight failed: {resp}");
    let result = resp.get("result").ok_or("missing ui.canvas.preflight result")?;
    assert_eq!(result.get("sheet_id").and_then(Value::as_str), Some("gs-xy"));
    assert_eq!(result.get("passed").and_then(Value::as_bool), Some(false));
    let issue_count = result.get("issue_count").and_then(Value::as_u64).unwrap_or(0);
    assert!(issue_count >= 1, "expected >= 1 preflight issue for 3.5 pt title, got {result}");
    let issues_arr = result.get("issues").and_then(Value::as_array).ok_or("missing issues array")?;
    assert_eq!(issues_arr.len() as u64, issue_count);
    let expected_msg = issues_arr[0].get("message").and_then(Value::as_str).ok_or("missing issue message")?.to_owned();

    // Reset popover flag and open via human toolbar click on the warning graph.
    warn_app.egui_views.top_chrome.preflight_popover_open = false;
    warn_app.egui_views.top_chrome.preflight_sheet_id = None;
    let mut warn_driver = make_shell_driver(warn_app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    warn_driver.click_widget_id("toolbar.preflight")?;
    assert_clean_parity(&warn_driver, "preflight popover with warning")?;
    let warn_popup = settled_widget(&warn_driver, "popup.toolbar.preflight")?;
    assert_eq!(warn_popup.value.as_ref().and_then(|v| v.get("passed")).and_then(Value::as_bool), Some(false));
    assert_eq!(warn_popup.value.as_ref().and_then(|v| v.get("issue_count")).and_then(Value::as_u64), Some(issue_count));
    let rendered_issues =
        warn_popup.value.as_ref().and_then(|v| v.get("issues")).and_then(Value::as_array).ok_or("missing rendered issues metadata")?;
    assert!(
        rendered_issues.iter().any(|v| v.as_str() == Some(expected_msg.as_str())),
        "popup.toolbar.preflight must include issue message `{expected_msg}`, got {rendered_issues:?}"
    );
    Ok(())
}
