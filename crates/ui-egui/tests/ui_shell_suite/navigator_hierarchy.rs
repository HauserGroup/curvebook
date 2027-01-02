//! Regression tests for `R10.65` Project Navigator hierarchy and `Family` sub-pane
//! (`#2.1`–`#2.8`, `#4.3`; `V2.9`, `V3.6`, `V4.3`, `V4.4`, `V5.4`, `V8.6`, `V8.7`, `§9.1`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::prelude::*;

use curvebook_engine::examples::{ExampleProjectId, build_example_session};
use curvebook_ui_egui::egui_shell::tokens::color32_to_rgba8;
use egui::Color32;

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn build_publication_figure_app() -> Result<UiApp, Box<dyn std::error::Error>> {
    let session = build_example_session(ExampleProjectId::PublicationFigureLayout)?;
    let mut app = UiApp::from_session(session);
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = false;
    app.sync_views();
    Ok(app)
}

fn collect_flat_shapes<'a>(shapes: &'a [Shape], out: &mut Vec<&'a Shape>) {
    for shape in shapes {
        match shape {
            Shape::Vec(children) => collect_flat_shapes(children, out),
            other => out.push(other),
        }
    }
}

fn render_settled_shapes(app: &mut UiApp, mode: UiThemeMode, vp: Vec2) -> (Vec<Shape>, FrameInspectMeta, Tokens) {
    app.set_theme_mode(mode);
    app.sync_views();
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let mut tokens = Tokens::for_mode(mode);
    tokens.locale = "en";
    let (shapes, meta) = settle_shell_raw_frames(&ctx, app, vp, 0.0);
    (shapes, meta, tokens)
}

fn has_filled_rect_in(shapes: &[Shape], region: Rect, color: Color32, min_w_frac: f32) -> bool {
    let mut flat = Vec::new();
    collect_flat_shapes(shapes, &mut flat);
    flat.into_iter().any(|s| {
        matches!(
            s,
            Shape::Rect(r)
                if r.fill == color
                    && r.rect.width() >= region.width() * min_w_frac
                    && r.rect.height() >= 6.0
                    && region.expand(3.0).contains(r.rect.center())
        )
    })
}

fn has_selection_bar_in(shapes: &[Shape], region: Rect, accent: Color32) -> bool {
    let mut flat = Vec::new();
    collect_flat_shapes(shapes, &mut flat);
    flat.into_iter().any(|s| {
        matches!(
            s,
            Shape::Rect(r)
                if r.fill == accent
                    && r.rect.width() <= 6.0
                    && r.rect.height() >= 10.0
                    && (r.rect.left() - region.left()).abs() <= 4.0
                    && region.expand(2.0).contains(r.rect.center())
        )
    })
}

fn has_circle_in(shapes: &[Shape], region: Rect, color: Color32) -> bool {
    let mut flat = Vec::new();
    collect_flat_shapes(shapes, &mut flat);
    flat.into_iter().any(|s| matches!(s, Shape::Circle(c) if c.fill == color && c.radius >= 1.5 && region.expand(2.0).contains(c.center)))
}

fn has_mesh_in(shapes: &[Shape], region: Rect) -> bool {
    let mut flat = Vec::new();
    collect_flat_shapes(shapes, &mut flat);
    flat.into_iter().any(|s| match s {
        Shape::Mesh(m) => {
            let b = m.calc_bounds();
            b.is_positive() && b.width() <= 24.0 && b.height() <= 24.0 && region.expand(2.0).contains(b.center())
        }
        _ => false,
    })
}

fn collect_texts_in(shapes: &[Shape], region: Rect) -> Vec<String> {
    let mut flat = Vec::new();
    collect_flat_shapes(shapes, &mut flat);
    flat.into_iter()
        .filter_map(|s| match s {
            Shape::Text(t) if region.expand(2.0).contains(t.pos + t.galley.size() * 0.5) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect()
}

fn count_connector_segments_in(shapes: &[Shape], region: Rect) -> usize {
    let mut flat = Vec::new();
    collect_flat_shapes(shapes, &mut flat);
    flat.into_iter()
        .filter(|s| match s {
            Shape::LineSegment { points: [a, b], stroke } => {
                let mid = Pos2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                let len = a.distance(*b);
                // Exclude disclosure chevrons (short diagonal strokes ~4 pt) and full-width dividers (> 80 pt).
                let is_axis_aligned = (a.x - b.x).abs() <= 0.5 || (a.y - b.y).abs() <= 0.5;
                is_axis_aligned && (stroke.width - 1.0).abs() <= 0.6 && (4.0..=60.0).contains(&len) && region.contains(mid)
            }
            _ => false,
        })
        .count()
}

fn assert_family_header_aligned_with_nav_section(meta: &FrameInspectMeta, mode: UiThemeMode) -> Result<(), &'static str> {
    let fam_hdr = meta.find_by_widget_id("family.header.toggle").ok_or("missing family.header.toggle")?;
    let nav_data_hdr = meta.find_by_widget_id("nav.section.data").ok_or("missing nav.section.data")?;
    assert_eq!(fam_hdr.value.as_ref().and_then(|v| v.get("sub_pane")).and_then(serde_json::Value::as_bool), Some(true));
    assert!(
        (fam_hdr.clipped_rect.left() - nav_data_hdr.clipped_rect.left()).abs() <= 0.5,
        "{mode:?}: Family header left rail ({:.1}) must align with Navigator section header ({:.1})",
        fam_hdr.clipped_rect.left(),
        nav_data_hdr.clipped_rect.left()
    );
    assert!(
        (fam_hdr.clipped_rect.height() - 28.0).abs() <= 0.5,
        "{mode:?}: Family header height must be 28 pt, got {:.1}",
        fam_hdr.clipped_rect.height()
    );
    Ok(())
}

fn assert_family_sub_pane_for_theme(app: &mut UiApp, mode: UiThemeMode) -> BoxRes {
    let (shapes, meta, tokens) = render_settled_shapes(app, mode, vec2(1440.0, 900.0));

    // #2.1: Family header matches Navigator section-header visual weight, height, and vertical rail
    // while staying a distinct docked sub-pane without heavy `surface_recessed` pill or phantom dead slot.
    assert_family_header_aligned_with_nav_section(&meta, mode)?;
    let fam_hdr = meta.find_by_widget_id("family.header.toggle").ok_or("missing family.header.toggle")?;
    assert!(
        !has_filled_rect_in(&shapes, fam_hdr.clipped_rect, tokens.surface_recessed, 0.7),
        "{mode:?}: Family header must not paint a heavy folder-style surface_recessed pill"
    );
    let count_right =
        fam_hdr.value.as_ref().and_then(|v| v.get("count_right_pt")).and_then(serde_json::Value::as_f64).ok_or("missing family count_right_pt")?
            as f32;
    assert!(
        (fam_hdr.clipped_rect.right() - count_right) <= tokens.metrics.space_md + 1.0,
        "{mode:?}: Family count must align flush right without a 26 pt phantom action slot (gap={})",
        fam_hdr.clipped_rect.right() - count_right
    );

    // #2.2 & V2.7: Only the main Navigator row (`nav.sheet.layout-1`) claims primary `active_bg` + leading accent bar;
    // `family.node.layout-1` marks the open sheet with `selection_unemphasized_bg` + leading dot + semibold text
    // without duplicating primary `active_bg` or the leading accent bar.
    let nav_lay = meta.find_by_widget_id("nav.sheet.layout-1").ok_or("missing nav.sheet.layout-1")?;
    let fam_lay = meta.find_by_widget_id("family.node.layout-1").ok_or("missing family.node.layout-1")?;
    assert!(has_filled_rect_in(&shapes, nav_lay.clipped_rect, tokens.active_bg, 0.7), "{mode:?}: primary Navigator active row must paint active_bg");
    assert!(
        has_selection_bar_in(&shapes, nav_lay.clipped_rect, tokens.accent),
        "{mode:?}: primary Navigator active row must paint leading accent bar"
    );
    assert!(
        has_filled_rect_in(&shapes, fam_lay.clipped_rect, tokens.selection_unemphasized_bg, 0.7),
        "{mode:?}: Family open-sheet row must paint selection_unemphasized_bg (V2.7)"
    );
    assert!(
        !has_filled_rect_in(&shapes, fam_lay.clipped_rect, tokens.active_bg, 0.5),
        "{mode:?}: Family active row must NOT duplicate primary active_bg fill"
    );
    assert!(!has_selection_bar_in(&shapes, fam_lay.clipped_rect, tokens.accent), "{mode:?}: Family active row must NOT duplicate leading accent bar");
    assert!(has_circle_in(&shapes, fam_lay.clipped_rect, tokens.accent), "{mode:?}: Family active row must paint quiet leading current-focus dot");
    assert_eq!(fam_lay.value.as_ref().and_then(|v| v.get("is_current")).and_then(serde_json::Value::as_bool), Some(true));
    assert_eq!(fam_lay.value.as_ref().and_then(|v| v.get("primary_selected")).and_then(serde_json::Value::as_bool), Some(false));

    // Scoped sheet (`data-2`) is shown in the fixed 26 pt scope line (`family.scope.target`), NEVER as an Anchor row in the list.
    assert!(meta.find_by_widget_id("family.node.data-2").is_none(), "{mode:?}: scoped sheet data-2 must be excluded from list");
    let scope_target = meta.find_by_widget_id("family.scope.target").ok_or("missing family.scope.target")?;
    assert_eq!(scope_target.role, "button", "{mode:?}: scope target must be a button when active != scoped");
    assert!((scope_target.clipped_rect.height() - 26.0).abs() <= 0.5, "{mode:?}: scope line must be 26 pt");
    assert!(meta.find_by_widget_id("family.scope.use_current").is_some(), "{mode:?}: Use current sheet button must appear when active != scoped");

    // #2.3: Honest multi-source DAG — zero fake L-connector segments, flat aligned rows,
    // and accurate unique upstream sheet counts (`2→` on graph-2 and layout-1, never miscounted as 3).
    let fam_graph2 = meta.find_by_widget_id("family.node.graph-2").ok_or("missing family.node.graph-2")?;
    assert!(
        (fam_graph2.clipped_rect.left() - fam_lay.clipped_rect.left()).abs() <= 0.5,
        "{mode:?}: Family DAG rows must share one flat leading edge without staircase L-indent"
    );
    let fam_body_rect = Rect::from_min_max(
        Pos2::new(fam_hdr.clipped_rect.left(), fam_hdr.clipped_rect.bottom()),
        Pos2::new(fam_hdr.clipped_rect.right().max(fam_lay.clipped_rect.right()) + tokens.metrics.space_md, fam_lay.clipped_rect.bottom() + 4.0),
    );
    assert_eq!(count_connector_segments_in(&shapes, fam_body_rect), 0, "{mode:?}: Family must not draw misleading linear L-connector tree lines");
    assert_eq!(fam_graph2.value.as_ref().and_then(|v| v.get("source_count")).and_then(serde_json::Value::as_u64), Some(2));
    assert_eq!(fam_lay.value.as_ref().and_then(|v| v.get("source_count")).and_then(serde_json::Value::as_u64), Some(2));
    assert_eq!(fam_graph2.value.as_ref().and_then(|v| v.get("relation")).and_then(serde_json::Value::as_str), Some("downstream"));
    let fam_texts = collect_texts_in(&shapes, fam_body_rect);
    assert!(!fam_texts.iter().any(|t| t == "Anchor"), "{mode:?}: standalone `Anchor` subheader must be omitted in {fam_texts:?}");
    assert!(fam_texts.iter().any(|t| t == "Used by"), "{mode:?}: missing `Used by` group heading in {fam_texts:?}");
    assert!(fam_texts.iter().any(|t| t == "2\u{2192}"), "{mode:?}: missing compact `2→` multi-source badge in {fam_texts:?}");
    assert!(!fam_texts.iter().any(|t| t == "3\u{2192}"), "{mode:?}: must not miscount 3 series from 1 table as `3→` in {fam_texts:?}");
    assert!(
        !fam_texts.iter().any(|t| t == "2 sources" || t == "Current"),
        "{mode:?}: wide inline `2 sources`/`Current` pill bloat must not appear in {fam_texts:?}"
    );
    let lay_title_w = fam_lay.value.as_ref().and_then(|v| v.get("title_max_w_pt")).and_then(serde_json::Value::as_f64).unwrap_or(0.0);
    assert!(lay_title_w >= 160.0, "{mode:?}: multi-source Family row title width too narrow: {lay_title_w:.1} pt");

    // #2.5: Family retains mixed-type icons on every row.
    for wid in ["family.node.graph-2", "family.node.layout-1"] {
        let r = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing {wid}"))?.clipped_rect;
        assert!(has_mesh_in(&shapes, r), "{mode:?}: Family mixed-type row `{wid}` must retain its sheet-type icon");
    }
    Ok(())
}

#[test]
fn navigator_family_sub_pane_distinct_single_primary_selection_and_honest_multi_source_dag() -> BoxRes {
    let mut app = build_publication_figure_app()?;
    // Family is open by default (`R31.9`).
    assert!(app.family_open);

    // Anchor on `data-2` (`Endpoint Efficacy Summary`) then select `layout-1` (`Figure 1`) in Family,
    // exercising `#2.1`, `#2.2`, and `#2.3` simultaneously.
    app.execute_command("sheet.select", json!({ "sheet_id": "data-2", "mode": "navigator" }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "family" }))?;
    app.sync_views();

    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        assert_family_sub_pane_for_theme(&mut app, mode)?;
    }

    // Re-scope directly on `layout-1`: scope line shows `layout-1` as a label, `layout-1` is excluded
    // from the list, header count is 7 (linked sheets only), and `Sources` heading appears.
    app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "navigator" }))?;
    app.sync_views();
    let (shapes, meta, _) = render_settled_shapes(&mut app, UiThemeMode::Light, vec2(1440.0, 900.0));
    assert!(meta.find_by_widget_id("family.node.layout-1").is_none(), "scoped layout-1 must not appear in list");
    let scope_lbl = meta.find_by_widget_id("family.scope.target").ok_or("missing family.scope.target label")?;
    assert_eq!(scope_lbl.role, "label");
    assert!(meta.find_by_widget_id("family.scope.use_current").is_none());
    let fam_d1 = meta.find_by_widget_id("family.node.data-1").ok_or("missing upstream family.node.data-1")?;
    assert!(scope_lbl.clipped_rect.bottom() <= fam_d1.clipped_rect.top(), "Scope line must sit above Sources list");
    let fam_hdr = meta.find_by_widget_id("family.header.toggle").ok_or("missing family.header.toggle")?;
    assert_eq!(fam_hdr.value.as_ref().and_then(|v| v.get("count")).and_then(serde_json::Value::as_u64), Some(7));
    assert!(fam_hdr.value.as_ref().and_then(|v| v.get("focused_expanded")).is_none(), "focused_expanded must be removed");
    let fam_region = Rect::from_min_max(
        Pos2::new(fam_hdr.clipped_rect.left(), fam_hdr.clipped_rect.bottom()),
        Pos2::new(fam_hdr.clipped_rect.right().max(fam_d1.clipped_rect.right()), 900.0),
    );
    let texts = collect_texts_in(&shapes, fam_region);
    assert!(texts.iter().any(|t| t == "Sources"), "expected `Sources` group heading, got {texts:?}");
    assert!(!texts.iter().any(|t| t == "Used by"), "empty `Used by` heading must be hidden, got {texts:?}");

    Ok(())
}

#[test]
fn navigator_typographic_headers_filtered_counts_icon_rules_single_line_rows_and_top_bar() -> BoxRes {
    let mut app = build_publication_figure_app()?;
    let info_id = app.document().info_sheets[0].id.clone();
    let res_id = app.document().result_sheets[0].id.clone();
    let info_wid = format!("nav.sheet.{}", info_id.as_str());
    let res_wid = format!("nav.sheet.{}", res_id.as_str());

    // #2.4 & #2.7: Lightweight typographic section headers (no `surface_recessed` pills),
    // flush-right counts without dead slots, borderless ghost top-bar icons, and 2-row top chrome.
    let (shapes, meta, tokens) = render_settled_shapes(&mut app, UiThemeMode::Light, vec2(1440.0, 900.0));
    for sec_wid in ["nav.section.data", "nav.section.info", "nav.section.results", "nav.section.graphs", "nav.section.layouts"] {
        let entry = meta.find_by_widget_id(sec_wid).ok_or_else(|| format!("missing `{sec_wid}`"))?;
        assert!(
            !has_filled_rect_in(&shapes, entry.clipped_rect, tokens.surface_recessed, 0.7),
            "`{sec_wid}` must be a lightweight typographic header with no surface_recessed pill fill"
        );
    }
    // Sections without `+` (`Data Tables`, `Results`) align their count flush-right with no 26 pt empty dead slot.
    let res_hdr = meta.find_by_widget_id("nav.section.results").ok_or("missing nav.section.results")?;
    let res_count_right =
        res_hdr.value.as_ref().and_then(|v| v.get("count_right_pt")).and_then(serde_json::Value::as_f64).ok_or("missing count_right_pt")? as f32;
    assert!(
        (res_hdr.clipped_rect.right() - res_count_right) <= tokens.metrics.space_md,
        "Results count must sit flush right without a phantom 26 pt dead slot (gap={})",
        res_hdr.clipped_rect.right() - res_count_right
    );
    assert_eq!(res_hdr.value.as_ref().and_then(|v| v.get("has_action")).and_then(serde_json::Value::as_bool), Some(false));
    for action_wid in ["nav.new.info", "nav.new.graphs", "nav.new.layouts"] {
        assert!(meta.find_by_widget_id(action_wid).is_some(), "missing header `+` action `{action_wid}`");
    }

    // #2.7: `nav.collapse_rail` (`<<`) is a borderless ghost icon matching `nav.view_mode.toggle` (no resting `surface_card` box),
    // and `nav.search_input` + `nav.kind_filter` share ONE horizontal row.
    let collapse_btn = meta.find_by_widget_id("nav.collapse_rail").ok_or("missing nav.collapse_rail")?;
    assert!(
        !has_filled_rect_in(&shapes, collapse_btn.clipped_rect, tokens.surface_card, 0.7),
        "nav.collapse_rail must be a borderless ghost icon at rest (V3.6), not a boxed surface_card button"
    );
    let search_box = meta.find_by_widget_id("nav.search_input").ok_or("missing nav.search_input")?;
    let kind_btn = meta.find_by_widget_id("nav.kind_filter").ok_or("missing nav.kind_filter")?;
    assert!(
        (search_box.clipped_rect.center().y - kind_btn.clipped_rect.center().y).abs() <= 2.0,
        "Search input and kind filter trigger must share one row to reduce top-bar congestion"
    );
    let data_hdr = meta.find_by_widget_id("nav.section.data").ok_or("missing nav.section.data")?;
    let panel_hdr = meta.find_by_widget_id("nav.panel_header").ok_or("missing nav.panel_header")?;
    assert!(
        (data_hdr.clipped_rect.top() - panel_hdr.clipped_rect.top()) <= 78.0,
        "Top Navigator chrome before first section must stay compact (<= 78 pt, got {})",
        data_hdr.clipped_rect.top() - panel_hdr.clipped_rect.top()
    );

    // #2.5 & #4.3 (V8.6): Single-type folders omit redundant repeated category icons on child rows,
    // while `Graphs` keeps per-plot icons.
    for wid in ["nav.sheet.data-1", info_wid.as_str(), res_wid.as_str(), "nav.sheet.layout-1"] {
        let entry = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
        assert_eq!(
            entry.value.as_ref().and_then(|v| v.get("has_icon")).and_then(serde_json::Value::as_bool),
            Some(false),
            "single-type folder child `{wid}` must omit redundant category icon"
        );
        assert!(!has_mesh_in(&shapes, entry.clipped_rect), "single-type folder child `{wid}` must not paint a category icon mesh");
    }
    for wid in ["nav.sheet.graph-1", "nav.sheet.graph-2"] {
        let entry = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
        assert_eq!(
            entry.value.as_ref().and_then(|v| v.get("has_icon")).and_then(serde_json::Value::as_bool),
            Some(true),
            "Graphs child `{wid}` must retain its per-plot icon"
        );
        assert!(has_mesh_in(&shapes, entry.clipped_rect), "Graphs child `{wid}` must paint a per-plot icon mesh");
    }

    // #2.6: Unique-title `Results` and `Graphs` rows stay single-line (`26 pt`), while duplicate titles expand to `38 pt`.
    for wid in ["nav.sheet.data-1", info_wid.as_str(), res_wid.as_str(), "nav.sheet.graph-1", "nav.sheet.layout-1"] {
        let h = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?.clipped_rect.height();
        assert!((h - 26.0).abs() <= 1.0, "unique sheet `{wid}` must be 26 pt single-line, got {h}");
    }

    // Add duplicate-title data + graph sheets and verify 2-line 38 pt disambiguation activates strictly for duplicates.
    let mut dup_app = build_publication_figure_app()?;
    dup_app.execute_command("sheet.createData", json!({ "sheet_id": "dup-d1", "title": "Cohort", "kind": "xy", "cols": 2, "rows": 3, "auto_graph": true, "graph_sheet_id": "dup-g1", "auto_info": false }))?;
    dup_app.execute_command("sheet.createData", json!({ "sheet_id": "dup-d2", "title": "Cohort", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true, "graph_sheet_id": "dup-g2", "auto_info": false }))?;
    dup_app.execute_command("sheet.rename", json!({ "sheet_id": "dup-g1", "title": "Shared Plot" }))?;
    dup_app.execute_command("sheet.rename", json!({ "sheet_id": "dup-g2", "title": "Shared Plot" }))?;
    dup_app.sync_views();
    let mut dup_driver = ShellFixture::driver_at(dup_app, 1440.0, 900.0);
    let dup_d1_h = dup_driver.frame_meta().find_by_widget_id("nav.sheet.dup-d1").ok_or("missing dup-d1")?.clipped_rect.height();
    assert!((dup_d1_h - 38.0).abs() <= 1.0, "duplicate data sheet must be 38 pt two-line, got {dup_d1_h}");
    select_nav_kind_filter(&mut dup_driver, "nav.chip.graphs")?;
    let dup_g1_h = dup_driver.frame_meta().find_by_widget_id("nav.sheet.dup-g1").ok_or("missing dup-g1")?.clipped_rect.height();
    let uniq_g1_h = dup_driver.frame_meta().find_by_widget_id("nav.sheet.graph-1").ok_or("missing graph-1")?.clipped_rect.height();
    assert!((dup_g1_h - 38.0).abs() <= 1.0, "duplicate graph sheet must be 38 pt two-line, got {dup_g1_h}");
    assert!((uniq_g1_h - 26.0).abs() <= 1.0, "unique graph sheet must remain 26 pt single-line, got {uniq_g1_h}");

    // #2.4 & #2.5: Searching updates section header counts to live filtered counts AND retains type icons on search results.
    let mut driver = ShellFixture::driver_at(build_publication_figure_app()?, 1440.0, 900.0);
    driver.click_widget_id("nav.search_input")?;
    driver.type_text("ANOVA")?;
    let res_filtered_hdr = driver.frame_meta().find_by_widget_id("nav.section.results").ok_or("missing nav.section.results")?;
    let data_filtered_hdr = driver.frame_meta().find_by_widget_id("nav.section.data").ok_or("missing nav.section.data")?;
    assert_eq!(res_filtered_hdr.value.as_ref().and_then(|v| v.get("count")).and_then(serde_json::Value::as_u64), Some(1));
    assert_eq!(data_filtered_hdr.value.as_ref().and_then(|v| v.get("count")).and_then(serde_json::Value::as_u64), Some(0));
    let res_anova_id = driver
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|r| r.title().contains("ANOVA"))
        .map(|r| r.id.as_str().to_owned())
        .ok_or("missing ANOVA result sheet")?;
    let anova_row = driver.frame_meta().find_by_widget_id(&format!("nav.sheet.{res_anova_id}")).ok_or("missing ANOVA search row")?;
    assert_eq!(
        anova_row.value.as_ref().and_then(|v| v.get("has_icon")).and_then(serde_json::Value::as_bool),
        Some(true),
        "active search results must retain sheet-type icons"
    );

    // #2.5: Nested Pipeline mode retains type icons on all mixed-type rows.
    driver.click_widget_id("nav.search_clear")?;
    driver.click_widget_id("nav.view_mode.toggle")?;
    for wid in ["nav.sheet.data-1", res_wid.as_str(), "nav.sheet.graph-1"] {
        let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing nested `{wid}`"))?;
        assert_eq!(
            entry.value.as_ref().and_then(|v| v.get("has_icon")).and_then(serde_json::Value::as_bool),
            Some(true),
            "Nested Pipeline mode row `{wid}` must retain its sheet-type icon"
        );
    }
    Ok(())
}

#[test]
fn navigator_contrast_wcag_and_accesskit_ui_inspect_parity_across_themes() -> BoxRes {
    // #2.8: Pin WCAG contrast for collapsed-rail/filter selected icons, active-row icons & subtitles,
    // and Family secondary headers/current-focus cues across Light, Dark, and HighContrast.
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let t = Tokens::for_mode(mode);
        let min_text = if matches!(mode, UiThemeMode::HighContrast) { 7.0 } else { 4.5 };

        let sel_on_active = color32_to_rgba8(t.selected_accent_text()).contrast_ratio(color32_to_rgba8(t.active_bg));
        assert!(sel_on_active >= min_text, "{mode:?}: selected_accent_text on active_bg {sel_on_active:.2} < {min_text}");

        let muted_on_active = color32_to_rgba8(t.text_muted).contrast_ratio(color32_to_rgba8(t.active_bg));
        assert!(muted_on_active >= min_text, "{mode:?}: active-row subtitle (text_muted on active_bg) {muted_on_active:.2} < {min_text}");

        let muted_on_backdrop = color32_to_rgba8(t.text_muted).contrast_ratio(color32_to_rgba8(t.surface_backdrop));
        assert!(
            muted_on_backdrop >= min_text,
            "{mode:?}: Family header/subtitle (text_muted on surface_backdrop) {muted_on_backdrop:.2} < {min_text}"
        );

        let strong_on_backdrop = color32_to_rgba8(t.text_strong).contrast_ratio(color32_to_rgba8(t.surface_backdrop));
        assert!(
            strong_on_backdrop >= min_text,
            "{mode:?}: Family current-focus icon/title (text_strong on surface_backdrop) {strong_on_backdrop:.2} < {min_text}"
        );

        let accent_dot_on_backdrop = color32_to_rgba8(t.accent).contrast_ratio(color32_to_rgba8(t.surface_backdrop));
        assert!(accent_dot_on_backdrop >= 3.0, "{mode:?}: Family current-focus dot (accent on surface_backdrop) {accent_dot_on_backdrop:.2} < 3.0");

        let strong_on_unemph = color32_to_rgba8(t.text_strong).contrast_ratio(color32_to_rgba8(t.selection_unemphasized_bg));
        assert!(
            strong_on_unemph >= min_text,
            "{mode:?}: Family open-sheet title (text_strong on selection_unemphasized_bg) {strong_on_unemph:.2} < {min_text}"
        );
        let muted_on_unemph = color32_to_rgba8(t.text_muted).contrast_ratio(color32_to_rgba8(t.selection_unemphasized_bg));
        assert!(
            muted_on_unemph >= min_text,
            "{mode:?}: Family open-sheet subtitle (text_muted on selection_unemphasized_bg) {muted_on_unemph:.2} < {min_text}"
        );
    }

    // AccessKit §9.1 + `ui_inspect` + collapsed-rail / kind-filter parity across all 3 themes.
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let mut app = build_publication_figure_app()?;
        app.set_theme_mode(mode);
        app.family_open = true;
        app.sync_views();

        let snap = inspect_ui_tree(&app, Some("navigator"), true);
        let sheets = snap.navigator_sheets.as_ref().ok_or("missing navigator_sheets in ui_inspect")?;
        assert!(sheets.len() >= 8, "{mode:?}: expected all 8 publication-figure sheets in ui_inspect, got {}", sheets.len());
        for sheet in sheets {
            assert!(!sheet.label.trim().is_empty(), "{mode:?}: empty ui_inspect label on {}", sheet.widget_id);
            assert_eq!(sheet.role, "treeitem", "{mode:?}: unexpected ui_inspect role on {}", sheet.widget_id);
        }

        let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 1150.0, 1.0));
        assert_clean_parity(&driver, &format!("navigator+family {mode:?}"))?;

        assert!(driver.frame_meta().find_by_widget_id("family.header.expand").is_none(), "{mode:?}: family.header.expand must be removed");
        let ak = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
        for (wid, expected_role, expected_expanded) in [
            ("nav.section.data", egui::accesskit::Role::TreeItem, Some(true)),
            ("nav.section.graphs", egui::accesskit::Role::TreeItem, Some(true)),
            ("family.header.toggle", egui::accesskit::Role::Button, Some(true)),
            ("family.scope.target", egui::accesskit::Role::Label, None),
            ("nav.kind_filter", egui::accesskit::Role::ComboBox, Some(false)),
            ("nav.view_mode.toggle", egui::accesskit::Role::Button, None),
            ("nav.collapse_rail", egui::accesskit::Role::Button, None),
        ] {
            let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("{mode:?}: missing `{wid}`"))?;
            let (_, node) =
                ak.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).ok_or_else(|| format!("{mode:?}: missing AccessKit node for `{wid}`"))?;
            assert_eq!(node.role(), expected_role, "{mode:?}: wrong AccessKit role on `{wid}`");
            assert!(accesskit_accessible_name(node).is_some_and(|n| !n.trim().is_empty()), "{mode:?}: missing AccessKit accessible name on `{wid}`");
            if let Some(exp) = expected_expanded {
                assert_eq!(node.is_expanded(), Some(exp), "{mode:?}: wrong AccessKit is_expanded on `{wid}`");
            }
        }
        // Click `family.node.graph-2` (2 upstream sources) while scoped on `layout-1` -> becomes open sheet in Linked sheets.
        driver.click_widget_id("family.node.graph-2")?;
        let ak_after = driver.accesskit_tree().ok_or("missing AccessKit tree after family click")?;
        let fam_g2_entry = driver.frame_meta().find_by_widget_id("family.node.graph-2").ok_or("missing family.node.graph-2")?;
        let (_, fam_g2_ak) =
            ak_after.nodes.iter().find(|(id, _)| *id == fam_g2_entry.accesskit_id).ok_or("missing AccessKit node for family.node.graph-2")?;
        let fam_g2_name = accesskit_accessible_name(fam_g2_ak).unwrap_or("");
        assert!(
            fam_g2_name.contains("current") && fam_g2_name.contains("2 upstream sources"),
            "{mode:?}: Family open-sheet AccessKit name must expose current + 2 upstream sources, got `{fam_g2_name}`"
        );
        // Scope target is now a Button (`Return to ...`) and `family.scope.use_current` is a Button.
        for (wid, expected_role) in
            [("family.scope.target", egui::accesskit::Role::Button), ("family.scope.use_current", egui::accesskit::Role::Button)]
        {
            let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("{mode:?}: missing `{wid}`"))?;
            let (_, node) = ak_after
                .nodes
                .iter()
                .find(|(id, _)| *id == entry.accesskit_id)
                .ok_or_else(|| format!("{mode:?}: missing AccessKit node for `{wid}`"))?;
            assert_eq!(node.role(), expected_role, "{mode:?}: wrong AccessKit role on `{wid}`");
            assert!(accesskit_accessible_name(node).is_some_and(|n| !n.trim().is_empty()), "{mode:?}: missing AccessKit name on `{wid}`");
        }

        // Open kind filter popup and verify all chips + parity.
        driver.click_widget_id("nav.kind_filter")?;
        assert_clean_parity(&driver, &format!("open kind_filter {mode:?}"))?;
        driver.click_widget_id("nav.chip.results")?;
        assert_eq!(
            driver
                .frame_meta()
                .find_by_widget_id("nav.kind_filter")
                .and_then(|e| e.value.as_ref())
                .and_then(|v| v.get("filtered"))
                .and_then(serde_json::Value::as_bool),
            Some(true)
        );
        select_nav_kind_filter(&mut driver, "nav.chip.all")?;

        // Collapse to rail and verify selected rail icon + parity.
        driver.click_widget_id("nav.collapse_rail")?;
        assert_clean_parity(&driver, &format!("collapsed rail {mode:?}"))?;
    }

    // Disabled state (`enabled = false` under modal): Family rows and section headers expose actionable `disabled_reason` (§9.1).
    let mut modal_app = build_publication_figure_app()?;
    modal_app.family_open = true;
    modal_app.canvas_dialogs.active_dialog =
        curvebook_ui_egui::dialogs_canvas::ActiveDialog::AnalyzeSheet { source_sheet_id: SheetId::new("data-1") };
    modal_app.sync_views();
    let ctx = egui::Context::default();
    ctx.set_fonts(build_driver_font_definitions());
    let mut meta = FrameInspectMeta::new();
    let mut out =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 1150.0))), ..Default::default() }, |ui| {
            meta.begin_pass(ui.ctx());
            let mut intents = PendingUiIntents::new();
            let _ = render_egui_shell_frame(ui, &modal_app, &mut modal_app.egui_views.clone(), &mut meta, &mut intents);
        });
    out.textures_delta.clear();
    for wid in ["nav.section.data", "family.header.toggle", "family.scope.target", "family.node.graph-2"] {
        let entry = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing disabled `{wid}`"))?;
        assert!(!entry.enabled, "`{wid}` must report enabled=false while a modal is open");
        assert!(
            entry.disabled_reason.as_deref().is_some_and(|r| !r.trim().is_empty()),
            "`{wid}` must expose a non-empty disabled_reason while a modal is open (§9.1)"
        );
    }
    Ok(())
}

fn family_pane_rect(
    driver: &curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver<'_, crate::common::ShellTestState>,
) -> Result<Rect, Box<dyn std::error::Error>> {
    let dock = driver.state().leading_rect_pt.ok_or("missing leading_rect_pt")?;
    let hdr = driver.frame_meta().find_by_widget_id("family.header.toggle").ok_or("missing family.header.toggle")?;
    Ok(Rect::from_min_max(Pos2::new(dock.left(), (hdr.clipped_rect.top() - 1.0).max(dock.top())), dock.max))
}

#[test]
fn family_default_open_steady_split_and_narrow_height_floor() -> BoxRes {
    // 1. Default `family_open == true` on both new projects and loaded projects, with explicit collapse/re-expand
    // and narrow-height collapse (`< 420 pt` window height floor per `R31.9`).
    let fresh = UiApp::new();
    assert!(fresh.family_open, "new projects must default to family_open = true (R31.9)");

    let app = build_publication_figure_app()?;
    assert!(app.family_open, "loaded projects must default to family_open = true (R31.9)");
    assert_eq!(app.nav.family_nodes.len(), 7, "PublicationFigureLayout should have 7 linked sheets excluding scoped layout-1");

    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);
    assert_clean_parity(&driver, "7-linked-sheet example default steady split")?;

    // 2. Default steady 68/32 split keeps rendered linked-sheet rows cleanly clipped inside `family_pane_rect`.
    let dock_rect = driver.state().leading_rect_pt.ok_or("missing leading_rect_pt")?;
    let fam_rect = family_pane_rect(&driver)?;
    assert!(
        (fam_rect.height() / dock_rect.height() - 0.32).abs() <= 0.03,
        "default steady split should allocate ~32% of dock height to lower pane ({:.1} / {:.1})",
        fam_rect.height(),
        dock_rect.height()
    );
    let visible_family_rows = driver
        .state()
        .app
        .nav
        .family_nodes
        .iter()
        .filter_map(|n| driver.frame_meta().find_by_widget_id(&format!("family.node.{}", n.sheet_id.as_str())))
        .collect::<Vec<_>>();
    assert!(!visible_family_rows.is_empty(), "expanded Family pane must render visible rows");
    for entry in &visible_family_rows {
        assert!(fam_rect.expand(1.0).contains_rect(entry.clipped_rect), "`{}` escaped family_rect", entry.widget_id);
    }
    let sw = driver.frame_meta().find_by_widget_id("status.sheet_switcher").ok_or("missing status.sheet_switcher")?;
    assert!(!sw.ellipsized, "status.sheet_switcher must not prematurely truncate active layout sheet title when middle status bar is empty: {sw:?}");
    assert!(driver.frame_meta().find_by_widget_id("nav.section.data").is_some(), "upper Navigator top must remain visible");
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.layout-1").is_some(), "upper Navigator bottom sheet must remain visible");

    // Collapse via `family.header.toggle` and re-expand cleanly.
    driver.click_widget_id("family.header.toggle")?;
    assert!(!driver.state().app.family_open);
    assert!(driver.frame_meta().find_by_widget_id("family.node.data-1").is_none());
    driver.click_widget_id("family.header.toggle")?;
    assert!(driver.state().app.family_open);
    assert!(driver.frame_meta().find_by_widget_id("family.node.data-1").is_some());

    // Narrow viewport height (< 420 pt floor) collapses Family body cleanly while keeping user preference intact.
    driver.set_viewport(ViewportMetrics::new(1440.0, 380.0, 1.0));
    assert!(driver.state().app.family_open, "narrow-height collapse must not overwrite user's family_open preference");
    assert!(driver.frame_meta().find_by_widget_id("family.node.data-1").is_none(), "Family body must collapse below 420 pt height floor");
    driver.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.0));
    assert!(driver.frame_meta().find_by_widget_id("family.node.data-1").is_some(), "Family body must restore above 420 pt height floor");
    Ok(())
}

#[test]
fn linked_sheets_steady_divider_drag_reset_clamp_and_sheet_invariance() -> BoxRes {
    use curvebook_ui_egui::{DEFAULT_NAV_SPLIT_FRACTION, WorkspacePreset};

    let mut app = build_publication_figure_app()?;
    app.apply_workspace_preset(WorkspacePreset::Default);
    // Add an unlinked standalone sheet so we can verify switching between linked and unlinked sheets never moves the divider.
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "unlinked-solo", "title": "Unlinked Solo Table", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false, "auto_info": false }),
    )?;
    app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "navigator" }))?;
    app.sync_views();

    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);
    let dock_rect = driver.state().leading_rect_pt.ok_or("missing leading_rect_pt")?;
    let default_nav_h = driver.state().views.leading_dock.nav_split_fraction;
    assert!((default_nav_h - DEFAULT_NAV_SPLIT_FRACTION).abs() < 1e-4, "default nav_split_fraction must be 0.68, got {default_nav_h}");
    let default_fam_rect = family_pane_rect(&driver)?;
    let default_split_y = widget_center(&driver, "nav.splitter")?.y;

    // 1. Default split gives Navigator ~68% of dock height (32% lower pane).
    let expected_nav_h = dock_rect.height() * DEFAULT_NAV_SPLIT_FRACTION;
    let actual_nav_h = default_split_y - dock_rect.top();
    assert!(
        (actual_nav_h - expected_nav_h).abs() <= 4.0,
        "default split must give Navigator 68% of dock height ({actual_nav_h:.1} vs {expected_nav_h:.1})"
    );

    // 2. Changing sheet, changing scope, or selecting an unlinked sheet NEVER moves the divider.
    for (sheet_id, mode) in [("data-2", "navigator"), ("unlinked-solo", "navigator"), ("layout-1", "navigator"), ("data-1", "family")] {
        driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": sheet_id, "mode": mode }))?;
        driver.state_mut().app.sync_views();
        driver.run_settled();
        let fam_rect = family_pane_rect(&driver)?;
        let split_y = widget_center(&driver, "nav.splitter")?.y;
        assert!(
            (fam_rect.height() - default_fam_rect.height()).abs() <= 0.1 && (split_y - default_split_y).abs() <= 0.1,
            "selecting {sheet_id} ({mode}) must never move the divider (fam_h {:.2} vs {:.2}, split_y {:.2} vs {:.2})",
            fam_rect.height(),
            default_fam_rect.height(),
            split_y,
            default_split_y
        );
    }

    // 3. Dragging `nav.splitter` moves the divider, updates nav_split_fraction, and keeps active preset intact.
    assert_eq!(driver.state().app.active_workspace_preset(), Some(WorkspacePreset::Default));
    let split_pt = widget_center(&driver, "nav.splitter")?;
    driver.drag(split_pt, Pos2::new(split_pt.x, split_pt.y - 120.0))?;
    let dragged_frac = driver.state().app.egui_views.leading_dock.nav_split_fraction;
    assert!((0.30..DEFAULT_NAV_SPLIT_FRACTION - 0.10).contains(&dragged_frac), "dragged_frac={dragged_frac}");
    let dragged_fam_h = family_pane_rect(&driver)?.height();
    assert!(
        dragged_fam_h > default_fam_rect.height() + 90.0,
        "upward splitter drag should enlarge lower pane ({dragged_fam_h:.1} vs default {:.1})",
        default_fam_rect.height()
    );
    assert_eq!(
        driver.state().app.active_workspace_preset(),
        Some(WorkspacePreset::Default),
        "dragging divider must not clear active workspace preset checkmark"
    );

    // 4. Temporary small-window clamp enforces 140 pt Navigator and 96 pt lower-pane minimums without overwriting saved nav_split_fraction.
    let splitter_half_h = LayoutMetrics::CANONICAL.splitter_visual_w * 0.5;
    driver.state_mut().app.egui_views.leading_dock.nav_split_fraction = 0.85;
    driver.state_mut().views.leading_dock.nav_split_fraction = 0.85;
    driver.set_viewport(ViewportMetrics::new(1440.0, 440.0, 1.0));
    let small_dock = driver.state().leading_rect_pt.ok_or("missing small dock")?;
    let small_split_y = widget_center(&driver, "nav.splitter")?.y;
    let small_fam_h = small_dock.bottom() - (small_split_y + splitter_half_h);
    assert!(small_fam_h >= 95.5, "small window must enforce >= 96 pt lower pane minimum, got {small_fam_h:.1}");
    assert!(
        (driver.state().app.egui_views.leading_dock.nav_split_fraction - 0.85).abs() < 1e-4,
        "temporary small-window clamp must NOT overwrite saved nav_split_fraction"
    );

    driver.state_mut().app.egui_views.leading_dock.nav_split_fraction = 0.30;
    driver.state_mut().views.leading_dock.nav_split_fraction = 0.30;
    driver.run_settled();
    let small_split_y_lo = widget_center(&driver, "nav.splitter")?.y;
    let small_nav_h = (small_split_y_lo - splitter_half_h) - small_dock.top();
    assert!(small_nav_h >= 139.5, "small window must enforce >= 140 pt Navigator minimum, got {small_nav_h:.1}");
    assert!(
        (driver.state().app.egui_views.leading_dock.nav_split_fraction - 0.30).abs() < 1e-4,
        "temporary small-window clamp must NOT overwrite saved 0.30 nav_split_fraction"
    );

    driver.state_mut().app.egui_views.leading_dock.nav_split_fraction = 0.85;
    driver.state_mut().views.leading_dock.nav_split_fraction = 0.85;
    driver.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.0));
    let restored_split_y = widget_center(&driver, "nav.splitter")?.y;
    let restored_dock = driver.state().leading_rect_pt.ok_or("missing restored dock")?;
    assert!(
        ((restored_split_y - splitter_half_h - restored_dock.top()) / restored_dock.height() - 0.85).abs() <= 0.02,
        "resizing back up must restore saved 0.85 split"
    );

    // 5. Double-clicking `nav.splitter` resets nav_split_fraction to 0.68.
    let pinned_split_pt = widget_center(&driver, "nav.splitter")?;
    dclick_at(&mut driver, pinned_split_pt)?;
    assert!(
        (driver.state().app.egui_views.leading_dock.nav_split_fraction - DEFAULT_NAV_SPLIT_FRACTION).abs() < 1e-4,
        "double-clicking nav.splitter must reset nav_split_fraction to 0.68"
    );
    let reset_fam_h = family_pane_rect(&driver)?.height();
    assert!(
        (reset_fam_h - default_fam_rect.height()).abs() <= 2.0,
        "double-click reset should return to default 68/32 height ({reset_fam_h:.1} vs {:.1})",
        default_fam_rect.height()
    );

    // 70% expand button (`family.header.expand`) and `focused_expanded` metadata remain removed.
    assert!(driver.frame_meta().find_by_widget_id("family.header.expand").is_none());
    let splitter_meta = driver.frame_meta().find_by_widget_id("nav.splitter").ok_or("missing nav.splitter")?;
    assert!(splitter_meta.value.as_ref().and_then(|v| v.get("focused_expanded")).is_none());

    // 6. Applying a workspace preset replaces the saved split.
    driver.state_mut().app.apply_workspace_preset(WorkspacePreset::Modeling);
    driver.state_mut().views = driver.state().app.egui_views.clone();
    driver.run_settled();
    assert!((driver.state().app.egui_views.leading_dock.nav_split_fraction - 0.60).abs() < 1e-4);
    driver.state_mut().app.apply_workspace_preset(WorkspacePreset::Default);
    driver.state_mut().views = driver.state().app.egui_views.clone();
    driver.run_settled();
    assert!((driver.state().app.egui_views.leading_dock.nav_split_fraction - DEFAULT_NAV_SPLIT_FRACTION).abs() < 1e-4);
    assert_clean_parity(&driver, "steady divider after reset")?;

    // 7. Standalone 0-linked sheet keeps the exact same steady 68/32 height before and after adding a linked graph,
    // while omitting `(0)` from the header and keeping the 26 pt scope line visible.
    let mut small_app = UiApp::new();
    small_app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "solo-1", "title": "Solo Dose Table", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false, "auto_info": false }),
    )?;
    small_app.sync_views();
    assert_eq!(small_app.nav.family_nodes.len(), 0);
    let mut small_driver = ShellFixture::driver_at(small_app, 1440.0, 900.0);
    let solo_fam_h = family_pane_rect(&small_driver)?.height();
    assert!((solo_fam_h - default_fam_rect.height()).abs() <= 2.0, "0-linked sheet must keep steady 68/32 height ({solo_fam_h:.1})");
    let solo_hdr = small_driver.frame_meta().find_by_widget_id("family.header.toggle").ok_or("missing solo header")?;
    assert!(!solo_hdr.label.contains("(0)"), "0 count must be omitted from header, got `{}`", solo_hdr.label);
    assert!(small_driver.frame_meta().find_by_widget_id("family.scope.target").is_some(), "scope line must stay visible even with 0 linked sheets");
    assert!(small_driver.frame_meta().find_by_widget_id("family.node.solo-1").is_none());
    small_driver
        .state_mut()
        .app
        .execute_command("graph.create", json!({ "sheet_id": "solo-g1", "data_sheet_id": "solo-1", "title": "Dose-Response 4PL Inhibition" }))?;
    small_driver.state_mut().app.sync_views();
    small_driver.run_settled();
    let pair_fam_rect = family_pane_rect(&small_driver)?;
    assert!((pair_fam_rect.height() - solo_fam_h).abs() <= 0.1, "adding a linked sheet must not move the steady divider");
    assert!(small_driver.frame_meta().find_by_widget_id("family.node.solo-g1").is_some());
    Ok(())
}

#[test]
fn navigator_hierarchy_scene_capture_and_ui_inspect_smoke() -> BoxRes {
    let mut app = build_publication_figure_app()?;
    app.sync_views();
    let snap = inspect_ui_tree(&app, Some("navigator"), true);
    assert!(snap.navigator_sheets.as_ref().is_some_and(|s| !s.is_empty()), "navigator ui_inspect sheets must not be empty");

    if let Ok(dir) = std::env::var("CURVEBOOK_CAPTURE_NAV_DIR") {
        let out_dir = PathBuf::from(dir);
        std::fs::create_dir_all(&out_dir)?;
        let spec = RenderTargetSpec { width_px: 1440, height_px: 900, dpi: 96 };

        for (mode, slug) in [(UiThemeMode::Light, "light"), (UiThemeMode::Dark, "dark"), (UiThemeMode::HighContrast, "high-contrast")] {
            app.set_theme_mode(mode);
            app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "navigator" }))?;
            app.family_open = true;
            app.sync_views();
            let (png, _, _) = app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
            std::fs::write(out_dir.join(format!("nav-family-layout-{slug}.png")), png)?;
        }

        // Small 2-sheet linked family across all 3 themes to verify compact content-aware height.
        let mut small_app = UiApp::new();
        small_app.nav.welcome.open = false;
        small_app.egui_views.launcher_open = false;
        small_app.nav.navigator_open = true;
        small_app.nav.inspector_open = false;
        small_app.execute_command(
            "sheet.createData",
            json!({ "sheet_id": "dose-1", "title": "Dose-Response 4PL Inhibition", "kind": "xy", "cols": 2, "rows": 5, "auto_graph": true, "graph_sheet_id": "dose-g1", "auto_info": false }),
        )?;
        small_app.execute_command("sheet.rename", json!({ "sheet_id": "dose-g1", "title": "Dose-Response 4PL Curve" }))?;
        small_app.execute_command("sheet.select", json!({ "sheet_id": "dose-g1", "mode": "navigator" }))?;
        for (mode, slug) in [(UiThemeMode::Light, "light"), (UiThemeMode::Dark, "dark"), (UiThemeMode::HighContrast, "high-contrast")] {
            small_app.set_theme_mode(mode);
            small_app.sync_views();
            let (png, _, _) = small_app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
            std::fs::write(out_dir.join(format!("nav-family-small-2sheet-{slug}.png")), png)?;
        }

        // Anchor on data-2 (`Endpoint Efficacy Summary`) then select `layout-1` inside Family (`mode: "family"`),
        // reproducing the exact `#2.2`/`#2.3` double-selection & downstream multi-source DAG scene.
        app.set_theme_mode(UiThemeMode::Light);
        app.execute_command("sheet.select", json!({ "sheet_id": "data-2", "mode": "navigator" }))?;
        app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "family" }))?;
        app.family_open = true;
        app.sync_views();
        let (png, _, _) = app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(out_dir.join("nav-family-anchored-data2-light.png"), png)?;

        let nav_snap = inspect_ui_tree(&app, Some("navigator"), true);
        std::fs::write(out_dir.join("nav-ui-inspect.json"), serde_json::to_string_pretty(&nav_snap)?)?;
    }
    let _ = SheetId::new("layout-1");
    Ok(())
}

#[test]
fn family_row_fits_endpoint_efficacy_at_100_nm_with_multisource_badge_without_mid_number_truncation() -> BoxRes {
    let mut app = build_publication_figure_app()?;
    app.execute_command("sheet.rename", json!({ "sheet_id": "layout-1", "title": "Endpoint Efficacy at 100 nM" }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "data-2", "mode": "navigator" }))?;
    app.family_open = true;
    app.sync_views();

    let (_shapes, meta, _tokens) = render_settled_shapes(&mut app, UiThemeMode::Light, vec2(1280.0, 800.0));
    let entry = meta.find_by_widget_id("family.node.layout-1").ok_or("missing family.node.layout-1")?;
    assert!(
        !entry.ellipsized,
        "Family row `Endpoint Efficacy at 100 nM` with 2→ badge must not truncate mid-number at default 240 pt Navigator width: {entry:?}"
    );
    Ok(())
}

#[test]
fn navigator_per_table_kind_icons_and_inspector_structure_readout_parity() -> BoxRes {
    use curvebook_doc::TableKind;
    use curvebook_ui_egui::egui_shell::icons::IconId;
    use curvebook_ui_egui::egui_shell::leading_dock::data_sheet_table_kind_icon;

    assert_eq!(data_sheet_table_kind_icon(TableKind::Xy), IconId::ScatterCurve);
    assert_eq!(data_sheet_table_kind_icon(TableKind::Column), IconId::BarChart);
    assert_eq!(data_sheet_table_kind_icon(TableKind::Grouped), IconId::BarChart);
    assert_eq!(data_sheet_table_kind_icon(TableKind::Survival), IconId::SurvivalSteps);
    assert_eq!(data_sheet_table_kind_icon(TableKind::PartsOfWhole), IconId::ChartDonut);
    assert_eq!(data_sheet_table_kind_icon(TableKind::Contingency), IconId::Table);

    let mut app = UiApp::new();
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.family_open = true;

    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-xy", "title": "Dose Screen", "kind": "xy", "cols": 7, "rows": 20, "subcolumn_mode": "raw_replicates", "replicates": 3, "auto_graph": false, "auto_info": false }),
    )?;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-col", "title": "Endpoint Groups", "kind": "column", "cols": 4, "rows": 12, "auto_graph": false, "auto_info": false }),
    )?;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-surv", "title": "Cohort Survival", "kind": "survival", "cols": 2, "rows": 10, "auto_graph": false, "auto_info": false }),
    )?;
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-xy", "mode": "navigator" }))?;
    app.sync_views();

    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);
    assert_clean_parity(&driver, "table inspector structure summary + folder mode")?;

    // Folder mode preserves `#2.5`: Data Tables folder rows stay icon-free.
    let folder_xy = driver.frame_meta().find_by_widget_id("nav.sheet.ds-xy").ok_or("missing nav.sheet.ds-xy")?;
    assert_eq!(folder_xy.value.as_ref().and_then(|v| v.get("has_icon")).and_then(|v| v.as_bool()), Some(false));

    // Table Inspector exposes spelled-out table type and replicate structure (no ambiguous `20×7`).
    let summary_node =
        driver.frame_meta().find_by_widget_id("inspector.table.structure_summary").ok_or("missing inspector.table.structure_summary")?;
    assert_eq!(summary_node.label, "XY table \u{00b7} 20 rows, 7 data sets, 3 replicates");

    // Nested Pipeline mode is a mixed view -> Data rows show per-TableKind icons (`has_icon == true`).
    driver.click_widget_id("nav.view_mode.toggle")?;
    assert_clean_parity(&driver, "nested pipeline mode per-table-kind icons")?;
    let nested_xy = driver.frame_meta().find_by_widget_id("nav.sheet.ds-xy").ok_or("missing nested nav.sheet.ds-xy")?;
    assert_eq!(nested_xy.value.as_ref().and_then(|v| v.get("has_icon")).and_then(|v| v.as_bool()), Some(true));

    // §9.1 ui_inspect verification on the Data Table + Nested Navigator + Family state.
    let data_snap = inspect_ui_tree(&driver.state().app, None, true);
    assert!(data_snap.navigator_sheets.as_ref().is_some_and(|s| s.len() >= 3), "ui_inspect must list all data tables");

    if let Ok(dir) = std::env::var("CURVEBOOK_CAPTURE_R1065_DIR") {
        let out_dir = PathBuf::from(dir);
        std::fs::create_dir_all(&out_dir)?;
        let spec = RenderTargetSpec { width_px: 1440, height_px: 900, dpi: 96 };

        // 1. Data Table Inspector + Nested Navigator per-TableKind icons + Family pane (Light theme).
        let mut cap_app = driver.state().app.clone();
        cap_app.set_theme_mode(UiThemeMode::Light);
        cap_app.nav.navigator_open = true;
        cap_app.nav.inspector_open = true;
        cap_app.egui_views.trailing_collapsed_rail = false;
        cap_app.family_open = true;
        cap_app.sync_views();
        let (png1, _, _) = cap_app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(out_dir.join("r1065-table-readout-and-nav-icons-light.png"), png1)?;
        let snap1 = inspect_ui_tree(&cap_app, None, true);
        std::fs::write(out_dir.join("r1065-table-readout-ui-inspect.json"), serde_json::to_string_pretty(&snap1)?)?;

        // 2. Results view showing uniform 4-decimal Dependency & Hougaard |g1| formatting (Light theme).
        let mut res_doc = cap_app.document().clone();
        let tab = curvebook_doc::ResultTab {
            id: String::from("params"),
            title: String::from("Best-fit values"),
            kind: curvebook_doc::ResultTabKind::MainSummary,
            column_headers: vec![
                String::from("Best-fit value"),
                String::from("Std. Error"),
                String::from("95% CI"),
                String::from("Dependency"),
                String::from("Hougaard |g1|"),
            ],
            row_labels: vec![String::from("Top"), String::from("Bottom"), String::from("LogIC50"), String::from("HillSlope")],
            rows: vec![
                vec![
                    curvebook_doc::ResultCell::Number { value: 98.5432, prefix: None, units: None },
                    curvebook_doc::ResultCell::Number { value: 1.23, prefix: None, units: None },
                    curvebook_doc::ResultCell::ConfidenceInterval {
                        lower: curvebook_doc::CiBound::Finite(96.01),
                        upper: curvebook_doc::CiBound::Finite(101.08),
                    },
                    curvebook_doc::ResultCell::Number { value: 0.0, prefix: None, units: None },
                    curvebook_doc::ResultCell::Number { value: 1.649, prefix: None, units: None },
                ],
                vec![
                    curvebook_doc::ResultCell::Number { value: 4.1234, prefix: None, units: None },
                    curvebook_doc::ResultCell::Number { value: 0.45, prefix: None, units: None },
                    curvebook_doc::ResultCell::ConfidenceInterval {
                        lower: curvebook_doc::CiBound::Finite(3.21),
                        upper: curvebook_doc::CiBound::Finite(5.04),
                    },
                    curvebook_doc::ResultCell::Number { value: 4.441e-16, prefix: None, units: None },
                    curvebook_doc::ResultCell::Number { value: 1.6019, prefix: None, units: None },
                ],
                vec![
                    curvebook_doc::ResultCell::Number { value: -6.4321, prefix: None, units: None },
                    curvebook_doc::ResultCell::Number { value: 0.082, prefix: None, units: None },
                    curvebook_doc::ResultCell::ConfidenceInterval {
                        lower: curvebook_doc::CiBound::Finite(-6.598),
                        upper: curvebook_doc::CiBound::Finite(-6.266),
                    },
                    curvebook_doc::ResultCell::Number { value: 0.8512, prefix: None, units: None },
                    curvebook_doc::ResultCell::Number { value: -4.441e-16, prefix: None, units: None },
                ],
                vec![
                    curvebook_doc::ResultCell::Number { value: 1.024, prefix: None, units: None },
                    curvebook_doc::ResultCell::Number { value: 0.14, prefix: None, units: None },
                    curvebook_doc::ResultCell::ConfidenceInterval {
                        lower: curvebook_doc::CiBound::Finite(0.74),
                        upper: curvebook_doc::CiBound::Finite(1.31),
                    },
                    curvebook_doc::ResultCell::Number { value: 1.0, prefix: None, units: None },
                    curvebook_doc::ResultCell::Number { value: 1.5e6, prefix: None, units: None },
                ],
            ],
            footnotes: Vec::new(),
        };
        let mut spec_an = curvebook_doc::AnalysisSpec::new(
            SheetId::new("res-nl-1"),
            SheetId::new("ds-xy"),
            curvebook_doc::AnalysisKind::NonlinearRegression(Box::new(curvebook_doc::NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )?;
        spec_an.custom_title = Some(String::from("4PL Dose-Response Fit"));
        let mut rs = curvebook_doc::ResultSheet::new(spec_an)?;
        rs.status = curvebook_doc::ResultStatus::UpToDate;
        rs.tabs = vec![tab].into();
        res_doc.result_sheets.push(rs);
        res_doc.active_sheet_id = Some(SheetId::new("res-nl-1"));

        let mut res_app = UiApp::from_session(curvebook_engine::Session::from_document(res_doc));
        res_app.set_theme_mode(UiThemeMode::Light);
        res_app.nav.welcome.open = false;
        res_app.egui_views.launcher_open = false;
        res_app.nav.navigator_open = true;
        res_app.nav.inspector_open = false;
        res_app.family_open = true;
        res_app.sync_views();
        let (png2, _, _) = res_app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(out_dir.join("r1065-results-diagnostic-formatting-light.png"), png2)?;
        let snap2 = inspect_ui_tree(&res_app, None, true);
        std::fs::write(out_dir.join("r1065-results-ui-inspect.json"), serde_json::to_string_pretty(&snap2)?)?;

        // 3. Connected Data -> Analysis -> Graph -> Layout pipeline showing refreshed Family sub-pane (Light theme).
        let mut fam_app = build_publication_figure_app()?;
        fam_app.set_theme_mode(UiThemeMode::Light);
        fam_app.execute_command("sheet.select", json!({ "sheet_id": "data-2", "mode": "navigator" }))?;
        fam_app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "family" }))?;
        fam_app.family_open = true;
        fam_app.sync_views();
        let (png3, _, _) = fam_app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(out_dir.join("r1065-family-connected-pipeline-light.png"), png3)?;
        let snap3 = inspect_ui_tree(&fam_app, None, true);
        std::fs::write(out_dir.join("r1065-family-connected-ui-inspect.json"), serde_json::to_string_pretty(&snap3)?)?;
    }
    Ok(())
}

#[test]
fn navigator_open_and_collapsed_toggle_buttons_keep_identical_size_and_icon_bounds() -> BoxRes {
    use curvebook_ui_egui::egui_shell::frame_meta::ToolbarGridMark;

    let mut app = build_publication_figure_app()?;
    app.egui_views.leading_collapsed_rail = false;
    let (open_shapes, open_meta, tokens) = render_settled_shapes(&mut app, UiThemeMode::Light, vec2(1440.0, 900.0));
    let open_collapse = open_meta.find_by_widget_id("nav.collapse_rail").ok_or("missing nav.collapse_rail")?;
    let open_tb = open_meta.find_by_widget_id("toolbar.pane_navigator").ok_or("missing open toolbar.pane_navigator")?;
    let open_tb_icon = open_meta
        .toolbar_grid
        .iter()
        .find_map(|m| match m {
            ToolbarGridMark::Cell { widget_id, icon, .. } if widget_id == "toolbar.pane_navigator" => Some(*icon),
            _ => None,
        })
        .ok_or("missing open toolbar.pane_navigator icon mark")?;

    let mesh_size_in = |shapes: &[Shape], region: Rect| -> Option<Vec2> {
        let mut flat = Vec::new();
        collect_flat_shapes(shapes, &mut flat);
        flat.into_iter().find_map(|s| match s {
            Shape::Mesh(m) => {
                let b = m.calc_bounds();
                (b.is_positive() && b.width() <= 24.0 && b.height() <= 24.0 && region.expand(2.0).contains(b.center())).then_some(b.size())
            }
            _ => None,
        })
    };
    let open_icon_sz = mesh_size_in(&open_shapes, open_collapse.unclipped_rect).ok_or("missing nav.collapse_rail icon mesh")?;

    // Collapse Navigator to rail and re-measure both the rail toggle (`nav.rail.expand`) and toolbar button.
    app.egui_views.leading_collapsed_rail = true;
    let (closed_shapes, closed_meta, _) = render_settled_shapes(&mut app, UiThemeMode::Light, vec2(1440.0, 900.0));
    let closed_expand = closed_meta.find_by_widget_id("nav.rail.expand").ok_or("missing nav.rail.expand")?;
    let closed_tb = closed_meta.find_by_widget_id("toolbar.pane_navigator").ok_or("missing closed toolbar.pane_navigator")?;
    let closed_tb_icon = closed_meta
        .toolbar_grid
        .iter()
        .find_map(|m| match m {
            ToolbarGridMark::Cell { widget_id, icon, .. } if widget_id == "toolbar.pane_navigator" => Some(*icon),
            _ => None,
        })
        .ok_or("missing closed toolbar.pane_navigator icon mark")?;
    let closed_icon_sz = mesh_size_in(&closed_shapes, closed_expand.unclipped_rect).ok_or("missing nav.rail.expand icon mesh")?;

    let expected_sq = Vec2::splat(tokens.metrics.min_hit_target_pt);
    assert_eq!(open_collapse.unclipped_rect.size(), expected_sq, "nav.collapse_rail must be 24×24 pt");
    assert_eq!(closed_expand.unclipped_rect.size(), open_collapse.unclipped_rect.size(), "nav.rail.expand must match nav.collapse_rail size");
    assert!(
        (closed_expand.unclipped_rect.center().y - open_collapse.unclipped_rect.center().y).abs() <= 0.5,
        "nav.rail.expand y_center ({:.1}) must match nav.collapse_rail y_center ({:.1})",
        closed_expand.unclipped_rect.center().y,
        open_collapse.unclipped_rect.center().y
    );
    assert!(
        (closed_icon_sz.x - open_icon_sz.x).abs() <= 0.5 && (closed_icon_sz.y - open_icon_sz.y).abs() <= 0.5,
        "nav.rail.expand icon mesh ({closed_icon_sz:?}) must match nav.collapse_rail icon mesh ({open_icon_sz:?})"
    );
    assert_eq!(closed_tb.unclipped_rect.size(), open_tb.unclipped_rect.size(), "toolbar.pane_navigator rect size must not change open vs closed");
    assert_eq!(closed_tb_icon.size(), open_tb_icon.size(), "toolbar.pane_navigator icon rect size must not change open vs closed");
    Ok(())
}

#[test]
fn linked_sheets_pr1_checks_1_2_scope_stability_double_click_go_to_source_and_scope_line() -> BoxRes {
    let mut app = build_publication_figure_app()?;
    // Scope on `layout-1` via Navigator.
    app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "navigator" }))?;
    app.sync_views();
    let mut driver = ShellFixture::driver_at(app, 1440.0, 1150.0);

    // Scope line when active == scoped: 26 pt height, target is a label, Use current sheet is hidden.
    let target_before = driver.frame_meta().find_by_widget_id("family.scope.target").ok_or("missing scope target")?;
    let first_row_before_top = driver.frame_meta().find_by_widget_id("family.node.data-1").ok_or("missing family.node.data-1")?.clipped_rect.top();
    assert_eq!(target_before.role, "label");
    assert!((target_before.clipped_rect.height() - 26.0).abs() <= 0.5);
    assert!(driver.frame_meta().find_by_widget_id("family.scope.use_current").is_none());

    // Check 1: Clicking a `Data` row in Linked sheets opens it with `mode: "family"` (keeps scope on `layout-1`).
    driver.click_widget_id("family.node.data-1")?;
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("data-1")));
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("layout-1")));

    // Check 2: Scope line stays fixed at 26 pt (zero vertical jump of rows below), target becomes Return button,
    // and Use current sheet appears (condensing to icon button at 240 pt dock width where < 80 pt remains for title).
    let target_after = driver.frame_meta().find_by_widget_id("family.scope.target").ok_or("missing scope target button")?;
    let first_row_after_top =
        driver.frame_meta().find_by_widget_id("family.node.data-1").ok_or("missing family.node.data-1 after click")?.clipped_rect.top();
    assert_eq!(target_after.role, "button");
    assert!(target_after.label.starts_with("Return to "), "expected Return to <Title>, got `{}`", target_after.label);
    assert!((target_after.clipped_rect.height() - 26.0).abs() <= 0.5);
    assert!(
        (first_row_after_top - first_row_before_top).abs() <= 0.5,
        "scope line transition must not vertically shift rows below ({first_row_after_top:.1} vs {first_row_before_top:.1})",
    );
    let use_cur_240 = driver.frame_meta().find_by_widget_id("family.scope.use_current").ok_or("missing use_current")?;
    assert_eq!(use_cur_240.label, "Use current sheet");
    assert_eq!(
        use_cur_240.value.as_ref().and_then(|v| v.get("icon_only")).and_then(serde_json::Value::as_bool),
        Some(true),
        "at 240 pt dock width (< 80 pt remaining), Use current sheet must fall back to an icon button"
    );
    assert_clean_parity(&driver, "linked sheets 240pt en icon fallback")?;

    // Same < 80 pt icon fallback in German (`de`) at 240 pt dock width.
    driver.state_mut().app.locale = String::from("de");
    driver.state_mut().app.sync_views();
    driver.run_settled();
    let use_cur_de = driver.frame_meta().find_by_widget_id("family.scope.use_current").ok_or("missing de use_current")?;
    assert_eq!(use_cur_de.value.as_ref().and_then(|v| v.get("icon_only")).and_then(serde_json::Value::as_bool), Some(true));
    assert_eq!(use_cur_de.label, "Aktuelles Blatt verwenden");
    driver.state_mut().app.locale = String::from("en");

    // Wide dock (360 pt) has >= 80 pt for title -> Use current sheet renders as full text button.
    driver.state_mut().views.leading_width_pt = Some(360.0);
    driver.state_mut().app.sync_views();
    driver.run_settled();
    let use_cur_wide = driver.frame_meta().find_by_widget_id("family.scope.use_current").ok_or("missing wide use_current")?;
    assert_eq!(use_cur_wide.value.as_ref().and_then(|v| v.get("icon_only")).and_then(serde_json::Value::as_bool), Some(false));
    assert_eq!(use_cur_wide.label, "Use current sheet");
    assert_clean_parity(&driver, "linked sheets 360pt en text button")?;

    // Check 1: Double-clicking a row in Linked sheets does NOTHING special (no re-scope).
    let g2_pt = widget_center(&driver, "family.node.graph-2")?;
    dclick_at(&mut driver, g2_pt)?;
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("graph-2")));
    assert_eq!(
        driver.state().app.document().family_anchor_sheet_id,
        Some(SheetId::from("layout-1")),
        "double-clicking a row in Linked sheets must not re-scope"
    );

    // Check 1: `ui.family.goToSource` on `graph-2` opens Data source with `mode: "family"` (keeps scope on `layout-1`).
    let mut go_intents = PendingUiIntents::new();
    go_intents.push_ui("ui.family.goToSource", json!({}));
    go_intents.commit_if_settled(&mut driver.state_mut().app, false)?;
    driver.run_settled();
    let active_after_go = driver.state().app.document().active_sheet_id.clone().ok_or("missing active after goToSource")?;
    assert!(driver.state().app.document().data_sheet(&active_after_go).is_some(), "goToSource should navigate to source DataSheet");
    assert_eq!(
        driver.state().app.document().family_anchor_sheet_id,
        Some(SheetId::from("layout-1")),
        "Go to Source Data must use mode: family and keep scope stable"
    );

    // Check 2: Clicking `family.scope.target` (`Return to <Title>`) opens `layout-1` without changing scope.
    driver.click_widget_id("family.scope.target")?;
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("layout-1")));
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("layout-1")));
    assert!(driver.frame_meta().find_by_widget_id("family.scope.use_current").is_none());

    // Open `data-1`, then click `family.scope.use_current` -> re-scopes to `data-1`.
    driver.click_widget_id("family.node.data-1")?;
    driver.click_widget_id("family.scope.use_current")?;
    assert_eq!(driver.state().app.document().active_sheet_id, Some(SheetId::from("data-1")));
    assert_eq!(driver.state().app.document().family_anchor_sheet_id, Some(SheetId::from("data-1")));
    assert!(driver.frame_meta().find_by_widget_id("family.scope.use_current").is_none());
    Ok(())
}

#[test]
fn linked_sheets_pr1_checks_3_4_ordering_navigator_tiebreak_and_symmetric_info_rows() -> BoxRes {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ConstantValue, DataSheet, DescriptiveSpec, GraphSheet, InfoConstant, InfoSheet, LayoutItem, LayoutSheet,
        LayoutSpec, ProjectDocument, RectPt, ResultSheet, SubcolumnMode, TableArchetype, TransformAnalysisSpec, XyTable,
    };

    let mut doc = ProjectDocument::new("OrderAndInfo")?;
    // Two data sheets in deliberately non-alphabetical Navigator order ("Zebra" before "Alpha").
    let ds_z = DataSheet::new(SheetId::new("data-z"), "Zebra Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4)?))?;
    let ds_a = DataSheet::new(SheetId::new("data-a"), "Alpha Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4)?))?;

    // Info sheet linked ONLY via `info.linked_data_sheets` (NOT via `ds_z.info_sheet_id`) with note snippet,
    // plus an empty Info sheet linked to `data-a` to test 26 pt empty Info height.
    let mut info_note = InfoSheet::new_preseeded(SheetId::new("info-note"), "Protocol Notes")?;
    info_note.constants.clear();
    info_note.linked_data_sheets.push(SheetId::new("data-z"));
    info_note.notes_markdown = String::from("# Plate 4B\nIncubated 24h at 37 C");
    info_note.constants.push(InfoConstant { name: String::from("Buffer"), value: ConstantValue::Text(String::from("PBS pH 7.4")), units: None });
    let mut info_empty = InfoSheet::new_preseeded(SheetId::new("info-empty"), "Blank Info")?;
    info_empty.constants.clear();
    info_empty.notes_markdown.clear();
    info_empty.linked_data_sheets.push(SheetId::new("data-a"));

    // Chained results: `res-t` (Transform on data-z, hop 1) -> `res-a` (Descriptive on res-t, hop 2),
    // plus two equal-hop results on `data-z` in non-alphabetical Navigator order ("Zebra Res" before "Alpha Res").
    let mut res_t = ResultSheet::new(AnalysisSpec::new(
        "res-t",
        "data-z",
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: None,
            y_transform: None,
            error_propagation: Default::default(),
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: Default::default(),
        }),
    )?)?;
    res_t.analysis.custom_title = Some(String::from("Transform Step"));
    let mut res_a = ResultSheet::new(AnalysisSpec::new("res-a", "res-t", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res_a.analysis.custom_title = Some(String::from("Summary After Transform"));
    let mut res_z = ResultSheet::new(AnalysisSpec::new("res-z", "data-z", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res_z.analysis.custom_title = Some(String::from("Zebra Stats"));
    let mut res_b = ResultSheet::new(AnalysisSpec::new("res-b", "data-z", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    res_b.analysis.custom_title = Some(String::from("Alpha Stats"));

    // Graph plotting `data-z`, `data-a`, and `res-a` (no Graph->Graph edge); Layout embedding `graph-1` (nothing downstream of Layout).
    let mut g1 = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &ds_z)?;
    g1.title = String::from("Combined Plot");
    let mut s_a = g1.spec.series[0].clone();
    s_a.source_sheet_id = SheetId::new("data-a");
    let mut s_ra = g1.spec.series[0].clone();
    s_ra.source_sheet_id = SheetId::new("res-a");
    g1.spec.series.push(s_a);
    g1.spec.series.push(s_ra);

    let mut l1 = LayoutSheet::new(SheetId::new("layout-1"), "Composite Figure", LayoutSpec::default())?;
    l1.spec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: SheetId::new("graph-1"),
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 80.0),
        scale_percent: 100.0,
        badge_override: None,
    });

    doc.data_sheets.extend([ds_z, ds_a]);
    doc.info_sheets.extend([info_note, info_empty]);
    doc.result_sheets.extend([res_t, res_a, res_z, res_b]);
    doc.graph_sheets.push(g1);
    doc.layout_sheets.push(l1);
    doc.active_sheet_id = Some(SheetId::new("layout-1"));
    doc.family_anchor_sheet_id = Some(SheetId::new("layout-1"));

    // Check 4: `ProjectDocument::upstream_dependencies` MUST NOT be altered by `info.linked_data_sheets`.
    assert!(
        !doc.upstream_dependencies(&SheetId::new("data-z")).contains(&SheetId::new("info-note")),
        "ProjectDocument::upstream_dependencies must not include local info.linked_data_sheets edges"
    );

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.navigator_open = true;
    app.nav.inspector_open = false;
    app.family_open = true;
    app.sync_views();

    // Check 3 & 4 when scoped on `layout-1`:
    // Sources order: Data (`data-z`, `data-a` — Navigator order "Zebra" before "Alpha") -> Info (`info-note`, `info-empty`)
    // -> Results (`res-t` furthest hop 3 before `res-a` hop 2) -> Graphs (`graph-1`).
    let mut driver = ShellFixture::driver_at(app, 1440.0, 1150.0);
    assert!(driver.frame_meta().find_by_widget_id("family.info_cue").is_none(), "family.info_cue card must not exist");
    let ordered_sources = [
        "family.node.data-z",
        "family.node.data-a",
        "family.node.info-note",
        "family.node.info-empty",
        "family.node.res-t",
        "family.node.res-a",
        "family.node.graph-1",
    ];
    let mut prev_top = f32::NEG_INFINITY;
    for wid in ordered_sources {
        let e = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` on layout-1"))?;
        assert!(e.clipped_rect.top() > prev_top, "`{wid}` (y={:.1}) out of Sources order after {:.1}", e.clipped_rect.top(), prev_top);
        prev_top = e.clipped_rect.top();
    }
    let info_note_row = driver.frame_meta().find_by_widget_id("family.node.info-note").ok_or("missing info-note")?;
    let info_empty_row = driver.frame_meta().find_by_widget_id("family.node.info-empty").ok_or("missing info-empty")?;
    assert!(
        (info_note_row.clipped_rect.height() - 36.0).abs() <= 0.5,
        "Info with snippet must be 36 pt, got {:.1}",
        info_note_row.clipped_rect.height()
    );
    assert!(info_note_row.label.contains("Plate 4B"), "Info accessible name must include snippet: `{}`", info_note_row.label);
    assert!((info_empty_row.clipped_rect.height() - 26.0).abs() <= 0.5, "Empty Info must be 26 pt, got {:.1}", info_empty_row.clipped_rect.height());
    let hdr = driver.frame_meta().find_by_widget_id("family.header.toggle").ok_or("missing header")?;
    assert_eq!(hdr.value.as_ref().and_then(|v| v.get("count")).and_then(serde_json::Value::as_u64), Some(7));

    // Check 3 when scoped on `data-z`: Sources has `info-note`; Used by has Results (`res-t`, `res-z`, `res-b` at hop 1 in
    // Navigator order before `res-a` at hop 2) -> Graphs (`graph-1`) -> Layouts (`layout-1`).
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "data-z", "mode": "navigator" }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    let used_by_order = [
        "family.node.info-note",
        "family.node.res-t",
        "family.node.res-z",
        "family.node.res-b",
        "family.node.res-a",
        "family.node.graph-1",
        "family.node.layout-1",
    ];
    let mut prev_y = f32::NEG_INFINITY;
    for wid in used_by_order {
        let e = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` on data-z"))?;
        assert!(e.clipped_rect.top() > prev_y, "`{wid}` (y={:.1}) out of data-z order after {:.1}", e.clipped_rect.top(), prev_y);
        prev_y = e.clipped_rect.top();
    }

    // Check 4 symmetric inclusion: scope on `info-note` -> `data-z`, `res-t`, `res-a`, `graph-1`, `layout-1` appear under `Used by`.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "info-note", "mode": "navigator" }))?;
    driver.state_mut().app.sync_views();
    driver.run_settled();
    for wid in ["family.node.data-z", "family.node.res-t", "family.node.res-a", "family.node.graph-1", "family.node.layout-1"] {
        let e = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` when scoped on info-note"))?;
        assert_eq!(e.value.as_ref().and_then(|v| v.get("relation")).and_then(serde_json::Value::as_str), Some("downstream"));
    }
    Ok(())
}

#[test]
fn linked_sheets_pr1_checks_7_8_delete_undo_dangling_and_missing_scope_first_click() -> BoxRes {
    // Check 7a: Deleting scoped sheet while another sheet is open falls back to surviving `active_sheet_id`;
    // undoing `sheet.delete` restores a valid scope.
    let mut app = build_publication_figure_app()?;
    app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "navigator" }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "data-1", "mode": "family" }))?;
    assert_eq!(app.document().family_anchor_sheet_id, Some(SheetId::from("layout-1")));
    assert_eq!(app.document().active_sheet_id, Some(SheetId::from("data-1")));

    app.execute_command("sheet.delete", json!({ "sheet_id": "layout-1", "cascade": false }))?;
    assert_eq!(
        app.document().family_anchor_sheet_id,
        Some(SheetId::from("data-1")),
        "deleting scoped sheet while active survives must fall back scope to active_sheet_id"
    );
    app.execute_command("edit.undo", json!({}))?;
    assert!(
        app.document().family_anchor_sheet_id.as_ref().is_some_and(|id| app.document().sheet_section(id).is_some()),
        "undo of sheet.delete must leave a valid scope"
    );

    // Check 7b: Deleting when both scoped and active are deleted leaves both `None`.
    app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "navigator" }))?;
    app.execute_command("sheet.delete", json!({ "sheet_id": "layout-1", "cascade": false }))?;
    assert_eq!(app.document().active_sheet_id, None);
    assert_eq!(app.document().family_anchor_sheet_id, None);
    app.execute_command("edit.undo", json!({}))?;
    assert_eq!(app.document().family_anchor_sheet_id, Some(SheetId::from("layout-1")));

    // Check 7c: `clear_dangling_selection_ids` falls back dangling `family_anchor_sheet_id` to valid `active_sheet_id` with warning.
    let mut doc = app.document().clone();
    doc.active_sheet_id = Some(SheetId::from("data-1"));
    doc.family_anchor_sheet_id = Some(SheetId::from("ghost-scope"));
    let warnings = doc.clear_dangling_selection_ids();
    assert_eq!(warnings.len(), 1, "expected 1 dangling warning, got {warnings:?}");
    assert!(warnings[0].contains("family_anchor_sheet_id") && warnings[0].contains("ghost-scope"));
    assert_eq!(doc.family_anchor_sheet_id, Some(SheetId::from("data-1")));

    // Check 8: Missing scope (`family_anchor_sheet_id == None`) with valid `active_sheet_id`:
    // pane shows links for the open sheet, and the FIRST row click stores that scope (`navigator`) before opening (`family`).
    let mut missing_scope_doc = app.document().clone();
    missing_scope_doc.active_sheet_id = Some(SheetId::from("data-1"));
    missing_scope_doc.family_anchor_sheet_id = None;
    let mut ms_app = UiApp::from_session(curvebook_engine::Session::from_document(missing_scope_doc));
    ms_app.nav.welcome.open = false;
    ms_app.egui_views.launcher_open = false;
    ms_app.nav.navigator_open = true;
    ms_app.nav.inspector_open = false;
    ms_app.family_open = true;
    ms_app.sync_views();
    assert!(!ms_app.nav.family_nodes.is_empty(), "missing scope with valid active_sheet_id must display links for open sheet");

    let mut ms_driver = ShellFixture::driver_at(ms_app, 1440.0, 900.0);
    assert!(ms_driver.frame_meta().find_by_widget_id("family.scope.target").is_some());
    assert!(ms_driver.frame_meta().find_by_widget_id("family.node.graph-1").is_some());
    ms_driver.click_widget_id("family.node.graph-1")?;
    assert_eq!(ms_driver.state().app.document().active_sheet_id, Some(SheetId::from("graph-1")));
    assert_eq!(
        ms_driver.state().app.document().family_anchor_sheet_id,
        Some(SheetId::from("data-1")),
        "first row click with None scope must store open sheet as scope before opening clicked row"
    );
    assert!(ms_driver.frame_meta().find_by_widget_id("family.scope.use_current").is_some());

    // Optional visual verification screenshot capture for PR 1 review.
    if let Ok(dir) = std::env::var("CURVEBOOK_CAPTURE_LINKED_SHEETS_DIR") {
        let out_dir = PathBuf::from(dir);
        std::fs::create_dir_all(&out_dir)?;
        let spec = RenderTargetSpec { width_px: 1440, height_px: 900, dpi: 96 };

        for (mode, slug) in [(UiThemeMode::Light, "light"), (UiThemeMode::Dark, "dark"), (UiThemeMode::HighContrast, "high-contrast")] {
            let mut shot_app = build_publication_figure_app()?;
            shot_app.set_theme_mode(mode);
            shot_app.egui_views.leading_width_pt = Some(240.0);
            shot_app.execute_command("sheet.select", json!({ "sheet_id": "data-2", "mode": "navigator" }))?;
            shot_app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "family" }))?;
            shot_app.family_open = true;
            shot_app.sync_views();
            let (png, _, _) = shot_app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
            std::fs::write(out_dir.join(format!("linked-sheets-240pt-en-{slug}.png")), png)?;
        }

        // German (`de`) at 240 pt dock width showing scope line + icon fallback + Sources / Used by + Info row.
        let mut de_app = build_publication_figure_app()?;
        de_app.locale = String::from("de");
        de_app.set_theme_mode(UiThemeMode::Light);
        de_app.egui_views.leading_width_pt = Some(240.0);
        de_app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "navigator" }))?;
        de_app.execute_command("sheet.select", json!({ "sheet_id": "graph-2", "mode": "family" }))?;
        de_app.family_open = true;
        de_app.sync_views();
        let (png_de, _, _) = de_app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(out_dir.join("linked-sheets-240pt-de-light.png"), png_de)?;
    }
    Ok(())
}

#[test]
fn nav_inline_rename_and_keyboard_context_reorder_respect_section_boundaries() -> BoxRes {
    let mut app = build_publication_figure_app()?;
    app.egui_views.leading_collapsed_rail = true;
    app.sync_views();
    let d1 = app.document().data_sheets.first().ok_or("d1")?.id.clone();
    let d2 = app.document().data_sheets.get(1).ok_or("d2")?.id.clone();
    let g1 = app.document().graph_sheets.first().ok_or("g1")?.id.clone();

    // 1. `ui.sheet.rename.open` expands collapsed Navigator and focuses `nav.rename_input`.
    let res = ui_cmd(&mut app, "ui.sheet.rename.open", json!({ "sheet_id": d1.as_str() }))?.ok_or("rename payload")?;
    assert_eq!(res.get("surface").and_then(Value::as_str), Some("navigator"));
    assert!(!app.egui_views.leading_collapsed_rail);
    let mut driver = ShellFixture::driver_at(app, 1280.0, 800.0);
    assert!(driver.frame_meta().find_by_widget_id("nav.rename_input").is_some(), "nav.rename_input must render");
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(driver.state().views.leading_dock.renaming_sheet_id.is_none());

    // 2. When Portfolio Gallery is open, `ui.sheet.rename.open` starts Gallery inline rename.
    driver.state_mut().app.nav.gallery.open = true;
    let res_gal = ui_cmd(&mut driver.state_mut().app, "ui.sheet.rename.open", json!({ "sheet_id": d1.as_str() }))?.ok_or("gal payload")?;
    assert_eq!(res_gal.get("surface").and_then(Value::as_str), Some("portfolio_gallery"));
    driver.state_mut().views.center_stage.gallery_renaming = driver.state().app.egui_views.center_stage.gallery_renaming.clone();
    driver.step_single_frame();
    assert!(driver.frame_meta().find_by_widget_id("gallery.card.rename_input").is_some(), "gallery inline rename input must render");
    driver.state_mut().app.nav.gallery.open = false;
    driver.state_mut().views.center_stage.gallery_renaming = None;
    driver.step_single_frame();

    // 3. Alt+Down / Alt+Up reorders within Data section and never crosses into Graphs.
    driver.click_widget_id(&format!("nav.sheet.{}", d1.as_str()))?;
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::ALT);
    assert_eq!(driver.state().app.document().data_sheets.first().map(|s| &s.id), Some(&d1), "Alt+Up at top must not move");
    driver.press_egui_key(egui::Key::ArrowDown, egui::Modifiers::ALT);
    assert_eq!(driver.state().app.document().data_sheets.first().map(|s| &s.id), Some(&d2), "Alt+Down must swap d1 below d2");
    assert_eq!(driver.state().app.document().data_sheets.get(1).map(|s| &s.id), Some(&d1));
    assert_eq!(driver.state().app.document().graph_sheets.first().map(|s| &s.id), Some(&g1), "section boundary preserved");
    driver.press_egui_key(egui::Key::ArrowUp, egui::Modifiers::ALT);
    assert_eq!(driver.state().app.document().data_sheets.first().map(|s| &s.id), Some(&d1), "Alt+Up must restore d1 to top");

    // 4. Context menu Move Up / Move Down disables at boundaries and reorders cleanly.
    driver.click_widget_id(&format!("nav.sheet.{}", d1.as_str()))?;
    driver.press_egui_key(egui::Key::F10, egui::Modifiers::SHIFT);
    let up = driver.frame_meta().find_by_widget_id("nav.ctx.move_up").ok_or("missing nav.ctx.move_up")?;
    let down = driver.frame_meta().find_by_widget_id("nav.ctx.move_down").ok_or("missing nav.ctx.move_down")?;
    assert!(!up.enabled && down.enabled, "top sheet must disable Move Up and enable Move Down");
    driver.click_widget_id("nav.ctx.move_down")?;
    assert_eq!(driver.state().app.document().data_sheets.first().map(|s| &s.id), Some(&d2), "context Move Down must reorder");
    Ok(())
}
