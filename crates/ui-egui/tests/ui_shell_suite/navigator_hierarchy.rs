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
        (fam_hdr.clipped_rect.height() - nav_data_hdr.clipped_rect.height()).abs() <= 0.5,
        "{mode:?}: Family header height ({:.1}) must match Navigator section header ({:.1})",
        fam_hdr.clipped_rect.height(),
        nav_data_hdr.clipped_rect.height()
    );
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
        let (shapes, meta, tokens) = render_settled_shapes(&mut app, mode, vec2(1440.0, 900.0));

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

        // #2.2: Only the main Navigator row (`nav.sheet.layout-1`) claims primary `active_bg` + leading accent bar;
        // `family.node.layout-1` uses a quiet current-focus dot + semibold text without duplicate primary fill/bar.
        let nav_lay = meta.find_by_widget_id("nav.sheet.layout-1").ok_or("missing nav.sheet.layout-1")?;
        let fam_lay = meta.find_by_widget_id("family.node.layout-1").ok_or("missing family.node.layout-1")?;
        assert!(
            has_filled_rect_in(&shapes, nav_lay.clipped_rect, tokens.active_bg, 0.7),
            "{mode:?}: primary Navigator active row must paint active_bg"
        );
        assert!(
            has_selection_bar_in(&shapes, nav_lay.clipped_rect, tokens.accent),
            "{mode:?}: primary Navigator active row must paint leading accent bar"
        );
        assert!(
            !has_filled_rect_in(&shapes, fam_lay.clipped_rect, tokens.active_bg, 0.5),
            "{mode:?}: Family active row must NOT duplicate primary active_bg fill"
        );
        assert!(
            !has_selection_bar_in(&shapes, fam_lay.clipped_rect, tokens.accent),
            "{mode:?}: Family active row must NOT duplicate leading accent bar"
        );
        assert!(
            has_circle_in(&shapes, fam_lay.clipped_rect, tokens.accent),
            "{mode:?}: Family active row must paint quiet leading current-focus dot"
        );
        assert_eq!(fam_lay.value.as_ref().and_then(|v| v.get("is_current")).and_then(serde_json::Value::as_bool), Some(true));
        assert_eq!(fam_lay.value.as_ref().and_then(|v| v.get("primary_selected")).and_then(serde_json::Value::as_bool), Some(false));

        // #2.3: Honest multi-source DAG — zero fake L-connector segments, flat aligned rows,
        // and accurate unique upstream sheet counts (`2 sources` on graph-2 and layout-1, never miscounted as 3).
        let fam_data2 = meta.find_by_widget_id("family.node.data-2").ok_or("missing family.node.data-2")?;
        let fam_graph2 = meta.find_by_widget_id("family.node.graph-2").ok_or("missing family.node.graph-2")?;
        assert!(
            (fam_data2.clipped_rect.left() - fam_graph2.clipped_rect.left()).abs() <= 0.5
                && (fam_graph2.clipped_rect.left() - fam_lay.clipped_rect.left()).abs() <= 0.5,
            "{mode:?}: Family DAG rows must share one flat leading edge without staircase L-indent"
        );
        let fam_body_rect = Rect::from_min_max(
            Pos2::new(fam_hdr.clipped_rect.left(), fam_hdr.clipped_rect.bottom()),
            Pos2::new(fam_hdr.clipped_rect.right().max(fam_lay.clipped_rect.right()) + tokens.metrics.space_md, fam_lay.clipped_rect.bottom() + 4.0),
        );
        assert_eq!(count_connector_segments_in(&shapes, fam_body_rect), 0, "{mode:?}: Family must not draw misleading linear L-connector tree lines");
        assert_eq!(fam_graph2.value.as_ref().and_then(|v| v.get("source_count")).and_then(serde_json::Value::as_u64), Some(2));
        assert_eq!(fam_lay.value.as_ref().and_then(|v| v.get("source_count")).and_then(serde_json::Value::as_u64), Some(2));
        assert_eq!(fam_data2.value.as_ref().and_then(|v| v.get("relation")).and_then(serde_json::Value::as_str), Some("anchor"));
        assert_eq!(fam_graph2.value.as_ref().and_then(|v| v.get("relation")).and_then(serde_json::Value::as_str), Some("downstream"));
        let fam_texts = collect_texts_in(&shapes, fam_body_rect);
        assert!(!fam_texts.iter().any(|t| t == "Anchor"), "{mode:?}: standalone `Anchor` subheader must be omitted in {fam_texts:?}");
        assert!(fam_texts.iter().any(|t| t.starts_with("Downstream")), "{mode:?}: missing Downstream DAG group label in {fam_texts:?}");
        assert!(fam_texts.iter().any(|t| t == "2\u{2192}"), "{mode:?}: missing compact `2→` multi-source badge in {fam_texts:?}");
        assert!(!fam_texts.iter().any(|t| t == "3\u{2192}"), "{mode:?}: must not miscount 3 series from 1 table as `3→` in {fam_texts:?}");
        assert!(
            !fam_texts.iter().any(|t| t == "2 sources" || t == "Current"),
            "{mode:?}: wide inline `2 sources`/`Current` pill bloat must not appear in {fam_texts:?}"
        );
        let lay_title_w = fam_lay.value.as_ref().and_then(|v| v.get("title_max_w_pt")).and_then(serde_json::Value::as_f64).unwrap_or(0.0);
        let data2_title_w = fam_data2.value.as_ref().and_then(|v| v.get("title_max_w_pt")).and_then(serde_json::Value::as_f64).unwrap_or(0.0);
        assert!(lay_title_w >= 160.0, "{mode:?}: multi-source Family row title width too narrow: {lay_title_w:.1} pt");
        assert!(data2_title_w >= 180.0, "{mode:?}: single-source Family row title width too narrow: {data2_title_w:.1} pt");

        // #2.5: Family retains mixed-type icons on every row.
        for wid in ["family.node.data-2", "family.node.graph-2", "family.node.layout-1"] {
            let r = meta.find_by_widget_id(wid).ok_or_else(|| format!("missing {wid}"))?.clipped_rect;
            assert!(has_mesh_in(&shapes, r), "{mode:?}: Family mixed-type row `{wid}` must retain its sheet-type icon");
        }
    }

    // Re-anchor directly on `layout-1`: Anchor appears FIRST above `Upstream (7)` so current sheet stays visible.
    app.execute_command("sheet.select", json!({ "sheet_id": "layout-1", "mode": "navigator" }))?;
    app.sync_views();
    let (shapes, meta, _) = render_settled_shapes(&mut app, UiThemeMode::Light, vec2(1440.0, 900.0));
    let fam_lay = meta.find_by_widget_id("family.node.layout-1").ok_or("missing anchored family.node.layout-1")?;
    let fam_d1 = meta.find_by_widget_id("family.node.data-1").ok_or("missing upstream family.node.data-1")?;
    assert!(
        fam_lay.clipped_rect.top() < fam_d1.clipped_rect.top(),
        "Anchored Family sheet must appear above Upstream group so it stays visible without scrolling"
    );
    let fam_hdr = meta.find_by_widget_id("family.header.toggle").ok_or("missing family.header.toggle")?;
    let fam_region = Rect::from_min_max(
        Pos2::new(fam_hdr.clipped_rect.left(), fam_hdr.clipped_rect.bottom()),
        Pos2::new(fam_hdr.clipped_rect.right().max(fam_lay.clipped_rect.right()), 900.0),
    );
    let texts = collect_texts_in(&shapes, fam_region);
    assert!(texts.iter().any(|t| t == "Upstream (7)"), "expected `Upstream (7)` group header, got {texts:?}");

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

        let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
        assert_clean_parity(&driver, &format!("navigator+family {mode:?}"))?;

        let ak = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
        for (wid, expected_role, expected_expanded) in [
            ("nav.section.data", egui::accesskit::Role::TreeItem, Some(true)),
            ("nav.section.graphs", egui::accesskit::Role::TreeItem, Some(true)),
            ("family.header.toggle", egui::accesskit::Role::Button, Some(true)),
            ("family.header.expand", egui::accesskit::Role::Button, None),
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
        let fam_lay_entry = driver.frame_meta().find_by_widget_id("family.node.layout-1").ok_or("missing family.node.layout-1")?;
        let (_, fam_lay_ak) =
            ak.nodes.iter().find(|(id, _)| *id == fam_lay_entry.accesskit_id).ok_or("missing AccessKit node for family.node.layout-1")?;
        let fam_lay_name = accesskit_accessible_name(fam_lay_ak).unwrap_or("");
        assert!(
            fam_lay_name.contains("current") && fam_lay_name.contains("2 upstream sources"),
            "{mode:?}: Family anchor AccessKit name must expose current + 2 upstream sources, got `{fam_lay_name}`"
        );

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
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))), ..Default::default() }, |ui| {
            meta.begin_pass(ui.ctx());
            let mut intents = PendingUiIntents::new();
            let _ = render_egui_shell_frame(ui, &modal_app, &mut modal_app.egui_views.clone(), &mut meta, &mut intents);
        });
    out.textures_delta.clear();
    for wid in ["nav.section.data", "family.header.toggle", "family.header.expand", "family.node.layout-1"] {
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
fn family_default_open_auto_split_all_8_rows_and_narrow_height_floor() -> BoxRes {
    // 1. Default `family_open == true` on both new projects and loaded projects, with explicit collapse/re-expand
    // and narrow-height collapse (`< 420 pt` window height floor per `R31.9`).
    let fresh = UiApp::new();
    assert!(fresh.family_open, "new projects must default to family_open = true (R31.9)");

    let app = build_publication_figure_app()?;
    assert!(app.family_open, "loaded projects must default to family_open = true (R31.9)");
    assert_eq!(app.nav.family_nodes.len(), 8, "PublicationFigureLayout should have 8 connected family nodes");

    let mut driver = ShellFixture::driver_at(app, 1440.0, 900.0);
    assert_clean_parity(&driver, "8-sheet example default auto-split")?;

    // 2. All 8 Family rows fit cleanly inside `family_pane_rect` with ZERO clipping and ZERO scrollbar at 1440x900.
    let fam_rect = family_pane_rect(&driver)?;
    let expected_family_ids: Vec<String> =
        driver.state().app.nav.family_nodes.iter().map(|n| format!("family.node.{}", n.sheet_id.as_str())).collect();
    assert_eq!(expected_family_ids.len(), 8);
    let mut max_row_bottom = f32::NEG_INFINITY;
    for wid in &expected_family_ids {
        let entry = driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("clipped or missing Family row `{wid}`"))?;
        assert!(entry.clipped_rect.height() >= 23.0, "`{wid}` clipped vertically to {:.1} pt", entry.clipped_rect.height());
        assert!(fam_rect.expand(1.0).contains_rect(entry.clipped_rect), "`{wid}` ({:?}) escaped family_rect ({:?})", entry.clipped_rect, fam_rect);
        max_row_bottom = max_row_bottom.max(entry.clipped_rect.bottom());
    }
    assert!(
        fam_rect.bottom() - max_row_bottom >= 4.0,
        "last Family row sits too close to status bar divider (gap={:.1} pt < 4.0 pt)",
        fam_rect.bottom() - max_row_bottom
    );
    let sw = driver.frame_meta().find_by_widget_id("status.sheet_switcher").ok_or("missing status.sheet_switcher")?;
    assert!(!sw.ellipsized, "status.sheet_switcher must not prematurely truncate active layout sheet title when middle status bar is empty: {sw:?}");
    let ak = driver.accesskit_tree().ok_or("missing AccessKit tree")?;
    let fam_has_scrollbar = ak.nodes.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::ScrollBar
            && node.bounds().is_some_and(|b| {
                let r = Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32));
                fam_rect.intersects(r)
            })
    });
    assert!(!fam_has_scrollbar, "8-sheet Family pane must fit at 1440x900 without spawning a vertical scrollbar");
    assert!(driver.frame_meta().find_by_widget_id("nav.section.data").is_some(), "upper Navigator top must remain visible");
    assert!(driver.frame_meta().find_by_widget_id("nav.sheet.layout-1").is_some(), "upper Navigator bottom sheet must remain visible");

    // Collapse via `family.header.toggle` and re-expand cleanly.
    driver.click_widget_id("family.header.toggle")?;
    assert!(!driver.state().app.family_open);
    assert!(driver.frame_meta().find_by_widget_id("family.node.layout-1").is_none());
    driver.click_widget_id("family.header.toggle")?;
    assert!(driver.state().app.family_open);
    assert!(driver.frame_meta().find_by_widget_id("family.node.layout-1").is_some());

    // Narrow viewport height (< 420 pt floor) collapses Family body cleanly while keeping user preference intact.
    driver.set_viewport(ViewportMetrics::new(1440.0, 380.0, 1.0));
    assert!(driver.state().app.family_open, "narrow-height collapse must not overwrite user's family_open preference");
    assert!(driver.frame_meta().find_by_widget_id("family.node.layout-1").is_none(), "Family body must collapse below 420 pt height floor");
    driver.set_viewport(ViewportMetrics::new(1440.0, 900.0, 1.0));
    assert!(driver.frame_meta().find_by_widget_id("family.node.layout-1").is_some(), "Family body must restore above 420 pt height floor");
    Ok(())
}

#[test]
fn family_splitter_pin_reset_focus_expand_and_compact_small_families() -> BoxRes {
    let mut driver = ShellFixture::driver_at(build_publication_figure_app()?, 1440.0, 900.0);
    let dock_rect = driver.state().leading_rect_pt.ok_or("missing leading_rect_pt")?;
    let auto_fam_h = family_pane_rect(&driver)?.height();

    // Dragging `nav.splitter` pins manual ratio; double-clicking resets to content-aware auto-split.
    let split_pt = widget_center(&driver, "nav.splitter")?;
    driver.drag(split_pt, Pos2::new(split_pt.x, split_pt.y - 120.0))?;
    assert!(driver.state().views.leading_dock.family_split_user_pinned, "dragging nav.splitter must pin manual split");
    let pinned_fam_h = family_pane_rect(&driver)?.height();
    assert!(pinned_fam_h > auto_fam_h + 60.0, "upward splitter drag should enlarge Family ({pinned_fam_h:.1} vs auto {auto_fam_h:.1})");

    let pinned_split_pt = widget_center(&driver, "nav.splitter")?;
    dclick_at(&mut driver, pinned_split_pt)?;
    assert!(!driver.state().views.leading_dock.family_split_user_pinned, "double-clicking nav.splitter must reset to content-aware auto-split");
    let reset_fam_h = family_pane_rect(&driver)?.height();
    assert!((reset_fam_h - auto_fam_h).abs() <= 2.0, "double-click reset should return to auto height ({reset_fam_h:.1} vs {auto_fam_h:.1})");

    // Clicking `family.header.expand` toggles ~70% focus-expanded height and restores cleanly.
    driver.click_widget_id("family.header.expand")?;
    assert!(driver.state().views.leading_dock.family_focused_expanded);
    let expanded_fam_h = family_pane_rect(&driver)?.height();
    assert!(
        expanded_fam_h >= dock_rect.height() * 0.65 && expanded_fam_h <= dock_rect.height() * 0.76,
        "focus-expanded Family must reach ~70% of dock height ({expanded_fam_h:.1} / {:.1})",
        dock_rect.height()
    );
    assert_clean_parity(&driver, "family focus-expanded 70%")?;
    driver.click_widget_id("family.header.expand")?;
    assert!(!driver.state().views.leading_dock.family_focused_expanded);
    let restored_fam_h = family_pane_rect(&driver)?.height();
    assert!((restored_fam_h - auto_fam_h).abs() <= 2.0, "restoring focus-expand must return to auto height ({restored_fam_h:.1} vs {auto_fam_h:.1})");

    // Standalone single-sheet project stays comfortable (~70–80 pt) and expands cleanly once a linked sheet exists;
    // a 2-sheet family shrinks compactly rather than claiming 35% dead empty height.
    let mut small_app = UiApp::new();
    small_app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "solo-1", "title": "Solo Dose Table", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false, "auto_info": false }),
    )?;
    small_app.sync_views();
    assert_eq!(small_app.nav.family_nodes.len(), 1);
    let mut small_driver = ShellFixture::driver_at(small_app, 1440.0, 900.0);
    assert_clean_parity(&small_driver, "standalone 1-sheet compact family")?;
    let solo_fam_rect = family_pane_rect(&small_driver)?;
    let solo_fam_h = solo_fam_rect.height();
    assert!((68.0..=82.0).contains(&solo_fam_h), "standalone 1-sheet Family must stay comfortable (~72 pt), got {solo_fam_h:.1}");
    let solo_row = small_driver.frame_meta().find_by_widget_id("family.node.solo-1").ok_or("missing family.node.solo-1")?.clipped_rect;
    assert!(
        solo_fam_rect.bottom() - solo_row.bottom() >= 8.0,
        "standalone Family row needs >= 8 pt bottom breathing padding, got {:.1} pt",
        solo_fam_rect.bottom() - solo_row.bottom()
    );
    assert!(small_driver.frame_meta().find_by_widget_id("family.header.expand").is_none(), "standalone Family hides focus-expand button");

    small_driver
        .state_mut()
        .app
        .execute_command("graph.create", json!({ "sheet_id": "solo-g1", "data_sheet_id": "solo-1", "title": "Dose-Response 4PL Inhibition" }))?;
    small_driver.state_mut().app.sync_views();
    small_driver.run_settled();
    assert_clean_parity(&small_driver, "2-sheet compact family")?;
    let pair_fam_rect = family_pane_rect(&small_driver)?;
    let pair_fam_h = pair_fam_rect.height();
    let pair_dock_h = small_driver.state().leading_rect_pt.ok_or("missing 2-sheet dock_rect")?.height();
    assert!(
        pair_fam_h > solo_fam_h + 24.0 && pair_fam_h <= 150.0 && pair_fam_h < pair_dock_h * 0.24,
        "2-sheet Family must grow cleanly for 2 rows while staying compact (got {pair_fam_h:.1} pt on {pair_dock_h:.1} pt dock)"
    );
    let r1 = small_driver.frame_meta().find_by_widget_id("family.node.solo-1").ok_or("missing family.node.solo-1")?.clipped_rect;
    let r2 = small_driver.frame_meta().find_by_widget_id("family.node.solo-g1").ok_or("missing family.node.solo-g1")?.clipped_rect;
    let pair_bottom_gap = pair_fam_rect.bottom() - r1.bottom().max(r2.bottom());
    assert!(pair_bottom_gap >= 8.0, "2-sheet Family last row needs >= 8 pt bottom breathing padding, got {pair_bottom_gap:.1} pt");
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
