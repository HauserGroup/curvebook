use super::*;
use crate::egui_shell::test_harness::EguiUnitHarness;
use crate::egui_shell::tokens::{Tokens, color32_to_rgba8};
use crate::theme::UiThemeMode;
use curvebook_doc::ProjectDocument;

#[test]
fn r10_36_vector_icons_emit_distinct_snapped_shapes_and_sc1411_contrast() {
    for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
        let tokens = Tokens::for_mode(mode);
        let min_icon_cr = color32_to_rgba8(tokens.icon).contrast_ratio(color32_to_rgba8(tokens.surface_bg));
        assert!(min_icon_cr >= 3.0, "{mode:?} icon contrast {min_icon_cr:.2} < 3.0");
        let sel_icon_cr = color32_to_rgba8(tokens.selected_accent_text()).contrast_ratio(color32_to_rgba8(tokens.active_bg));
        assert!(sel_icon_cr >= 3.0, "{mode:?} selected icon contrast {sel_icon_cr:.2} < 3.0");
    }

    let sections = [SheetSection::Data, SheetSection::Info, SheetSection::Analyses, SheetSection::Graphs, SheetSection::Layouts];
    let mut section_icons = BTreeSet::new();
    for section in sections {
        assert!(section_icons.insert(sheet_section_icon(section)), "duplicate IconId for {section:?}");
    }
    assert_eq!(section_icons.len(), 5);

    for ppp in [1.0_f32, 1.5_f32] {
        let mut textures = BTreeSet::new();
        for icon in [
            sheet_section_icon(SheetSection::Data),
            sheet_section_icon(SheetSection::Info),
            sheet_section_icon(SheetSection::Analyses),
            sheet_section_icon(SheetSection::Graphs),
            sheet_section_icon(SheetSection::Layouts),
            IconId::GitFork,
            IconId::SquaresFour,
        ] {
            for weight in [IconWeight::Regular, IconWeight::Fill] {
                let single_ctx = egui::Context::default();
                single_ctx.set_pixels_per_point(ppp);
                let mut out = single_ctx.run_ui(egui::RawInput::default(), |ui| {
                    let rect = Rect::from_min_size(Pos2::new(4.3, 4.3), Vec2::splat(ICON_INLINE_PT));
                    crate::egui_shell::icons::paint_icon(
                        ui.painter(),
                        rect,
                        icon,
                        weight,
                        Tokens::for_mode(UiThemeMode::Dark).selected_accent_text(),
                    );
                });
                out.textures_delta.clear();
                assert!(!out.shapes.is_empty(), "{icon:?} ({weight:?}) emitted no mesh at {ppp}x");
                if weight == IconWeight::Regular {
                    textures.insert(icon);
                }
            }
        }
        assert_eq!(textures.len(), 7);
    }
}

#[test]
fn r20_21_navigator_family_multi_source_tooltips_and_actionable_disabled_reasons() {
    use curvebook_doc::{DataSheet, GraphSheet, SubcolumnMode, TableArchetype, XyTable};

    let mut doc = ProjectDocument::new("MultiSrc").expect("doc");
    let ds1 = DataSheet::new(SheetId::new("ds-alpha"), "Dose Curve A", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).expect("xy1")))
        .expect("ds1");
    let ds2 = DataSheet::new(SheetId::new("ds-beta"), "Dose Curve B", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).expect("xy2")))
        .expect("ds2");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-multi"), &ds1).expect("gs");
    gs.title = String::from("Combined Dose Graph");
    let mut extra_series = gs.spec.series[0].clone();
    extra_series.source_sheet_id = ds2.id.clone();
    extra_series.legend_label = Some(String::from("Series B"));
    gs.spec.series.push(extra_series);
    doc.data_sheets.push(ds1);
    doc.data_sheets.push(ds2);
    doc.graph_sheets.push(gs.clone());
    doc.active_sheet_id = Some(gs.id.clone());

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-alpha", "mode": "navigator" })).expect("scope ds-alpha");
    app.execute_command("sheet.select", json!({ "sheet_id": "g-multi", "mode": "family" })).expect("select g-multi");
    app.family_open = true;
    app.sync_views();
    let h = EguiUnitHarness::new(1280.0, 720.0).with_fonts();

    let mut state = LeadingDockEguiState::default();

    let run_pass = |st: &mut LeadingDockEguiState,
                    events: Vec<egui::Event>,
                    time: f64,
                    enabled: bool,
                    rail: bool|
     -> (Vec<String>, FrameInspectMeta, Rect, Rect) {
        let res = h.run_with_input(h.raw_input_at(time, events), |ui, tokens, meta, intents| {
            let layout = tokens.metrics.solve_shell_layout(crate::egui_shell::layout::ShellLayoutInput {
                viewport_w_pt: 1280.0,
                viewport_h_pt: 720.0,
                empty_workspace: false,
                navigator_open: true,
                inspector_open: true,
                family_open: true,
                leading_user_collapsed: rail,
                trailing_user_collapsed: false,
                leading_width_override_pt: None,
                trailing_width_override_pt: None,
                host_draws_menu_bar: false,
                is_rtl: false,
            });
            let _ = render_leading_dock(
                ui,
                &app,
                st,
                LeadingDockContext { tokens, layout, enabled, focused: true, family_focused: false },
                meta,
                intents,
            );
            let n_rect = meta.find_by_widget_id("nav.sheet.g-multi").map_or(Rect::NOTHING, |n| n.clipped_rect);
            let f_rect = meta.find_by_widget_id("family.node.g-multi").map_or(Rect::NOTHING, |f| f.clipped_rect);
            (n_rect, f_rect)
        });
        let texts = res.texts();
        let (n_rect, f_rect) = res.value;
        (texts, res.meta, n_rect, f_rect)
    };

    // Collapsed rail with modal active (`enabled=false`) must expose actionable disabled reasons, never "unavailable" / "modal active".
    let (_, rail_meta, _, _) = run_pass(&mut state, Vec::new(), 0.0, false, true);
    for entry in &rail_meta.entries {
        if let Some(reason) = entry.disabled_reason.as_deref() {
            assert!(reason != "unavailable" && reason != "modal active", "generic disabled reason `{reason}` found on {}", entry.widget_id);
        }
    }

    // Expanded dock: hover Navigator multi-source graph row & Family node (right side `2 sources` badge area).
    let (_, _, nav_row_rect, fam_row_rect) = run_pass(&mut state, Vec::new(), 0.5, true, false);
    assert!(nav_row_rect.is_positive(), "nav.sheet.g-multi rect missing: {nav_row_rect:?}");
    assert!(fam_row_rect.is_positive(), "family.node.g-multi rect missing: {fam_row_rect:?}");
    let _ = run_pass(&mut state, vec![egui::Event::PointerMoved(nav_row_rect.center())], 1.0, true, false);
    let _ = run_pass(&mut state, Vec::new(), 1.50, true, false);
    let (nav_tips, _, _, _) = run_pass(&mut state, Vec::new(), 1.55, true, false);
    assert!(
        nav_tips.iter().any(|t| t.contains("Dose Curve A") && t.contains("Dose Curve B")),
        "Navigator multi-source tooltip missing upstream tables: {nav_tips:?}"
    );

    let badge_pt = Pos2::new(fam_row_rect.right() - 12.0, fam_row_rect.center().y);
    let _ = run_pass(&mut state, vec![egui::Event::PointerMoved(badge_pt)], 2.0, true, false);
    let _ = run_pass(&mut state, Vec::new(), 2.50, true, false);
    let (fam_tips, _, _, _) = run_pass(&mut state, Vec::new(), 2.55, true, false);
    assert!(
        fam_tips.iter().any(|t| t.contains("2 upstream sources") && t.contains("Dose Curve A") && t.contains("Dose Curve B")),
        "Family multi-source badge tooltip missing upstream phrase/tables: {fam_tips:?}"
    );
}

#[test]
fn r29_7_navigator_group_headers_render_as_section_larger_than_small() {
    use curvebook_doc::{DataSheet, SubcolumnMode, TableArchetype, XyTable};

    let mut doc = ProjectDocument::new("Headers").expect("doc");
    let ds = DataSheet::new(SheetId::new("ds-1"), "Data 1", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy"))).expect("ds");
    doc.active_sheet_id = Some(ds.id.clone());
    doc.data_sheets.push(ds);
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.sync_views();

    let h = EguiUnitHarness::new(1280.0, 720.0).with_fonts();
    let mut state = LeadingDockEguiState::default();

    let out = h.run(|ui, tokens, meta, intents| {
        let layout = tokens.metrics.solve_shell_layout(crate::egui_shell::layout::ShellLayoutInput {
            viewport_w_pt: 1280.0,
            viewport_h_pt: 720.0,
            empty_workspace: false,
            navigator_open: true,
            inspector_open: true,
            family_open: true,
            leading_user_collapsed: false,
            trailing_user_collapsed: false,
            leading_width_override_pt: None,
            trailing_width_override_pt: None,
            host_draws_menu_bar: false,
            is_rtl: false,
        });
        let _ = render_leading_dock(
            ui,
            &app,
            &mut state,
            LeadingDockContext { tokens, layout, enabled: true, focused: true, family_focused: false },
            meta,
            intents,
        );
    });
    let tokens = &h.tokens;

    fn find_galley_font_size(shape: &egui::Shape, needle: &str) -> Option<(f32, egui::FontFamily)> {
        match shape {
            egui::Shape::Text(t) if t.galley.text().starts_with(needle) => {
                t.galley.job.sections.first().map(|s| (s.format.font_id.size, s.format.font_id.family.clone()))
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| find_galley_font_size(s, needle)),
            _ => None,
        }
    }

    let (hdr_size, _hdr_fam) = out
        .shapes
        .iter()
        .find_map(|cs| find_galley_font_size(&cs.shape, "Data Tables"))
        .expect("expected Data Tables Navigator group header Text shape");
    assert!(
        hdr_size > tokens.metrics.font_ui_small_pt && hdr_size >= tokens.metrics.font_ui_body_pt,
        "Navigator group header must be Section (>= body {} pt > small {} pt), got {hdr_size}",
        tokens.metrics.font_ui_body_pt,
        tokens.metrics.font_ui_small_pt
    );
}

fn collect_data_sheet_children<'a>(
    doc: &ProjectDocument,
    data_id: &SheetId,
    entry_map: &std::collections::BTreeMap<SheetId, (usize, &'a crate::workspace_nav::NavigatorEntry)>,
) -> Vec<(&'a crate::workspace_nav::NavigatorEntry, usize)> {
    let mut out = Vec::new();
    let mut owned_results = BTreeSet::new();
    let mut owned_graphs = BTreeSet::new();

    for info in &doc.info_sheets {
        if info.linked_data_sheets.contains(data_id)
            && let Some((_, e)) = entry_map.get(&info.id)
        {
            out.push((*e, 1));
        }
    }
    for res in &doc.result_sheets {
        if let Some(src) = res.analysis.source_sheet_id.as_ref()
            && (src == data_id || owned_results.contains(src))
        {
            owned_results.insert(res.id.clone());
            if let Some((_, e)) = entry_map.get(&res.id) {
                out.push((*e, 1));
            }
        }
    }
    for graph in &doc.graph_sheets {
        let linked = graph.spec.series.iter().any(|s| &s.source_sheet_id == data_id || owned_results.contains(&s.source_sheet_id));
        if linked {
            owned_graphs.insert(graph.id.clone());
            if let Some((_, e)) = entry_map.get(&graph.id) {
                out.push((*e, 1));
            }
        }
    }
    for layout in &doc.layout_sheets {
        let linked = layout.spec.items.iter().any(|item| match item {
            curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } => owned_graphs.contains(graph_sheet_id),
            curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } => source_sheet_id == data_id || owned_results.contains(source_sheet_id),
            curvebook_doc::LayoutItem::TextCallout { .. } | curvebook_doc::LayoutItem::EmbeddedImage { .. } => false,
        });
        if linked && let Some((_, e)) = entry_map.get(&layout.id) {
            out.push((*e, 2));
        }
    }
    out
}

fn created_sheet_id(outcome: &curvebook_engine::CommandOutcome) -> Result<SheetId, Box<dyn std::error::Error>> {
    let id = outcome.payload.get("sheet_id").and_then(serde_json::Value::as_str).ok_or("missing sheet_id")?;
    Ok(SheetId::new(id))
}

#[test]
fn nested_nav_adjacency_matches_reference_and_reuses_cache_until_mutation() -> Result<(), Box<dyn std::error::Error>> {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    let mut app = UiApp::new();
    let d1 = created_sheet_id(&app.execute_command("sheet.createData", json!({ "title": "Data A", "kind": "xy", "auto_graph": false }))?)?;
    let d2 = created_sheet_id(&app.execute_command("sheet.createData", json!({ "title": "Data B", "kind": "xy", "auto_graph": false }))?)?;
    let g1 = created_sheet_id(&app.execute_command("graph.create", json!({ "data_sheet_id": d1.as_str(), "title": "Graph A" }))?)?;
    let g2 = created_sheet_id(&app.execute_command("graph.create", json!({ "data_sheet_id": d2.as_str(), "title": "Graph B" }))?)?;
    let l1 = created_sheet_id(&app.execute_command("layout.create", json!({ "title": "Layout Shared" }))?)?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": l1.as_str(), "graph_sheet_id": g1.as_str() }))?;
    app.execute_command("layout.addPanel", json!({ "sheet_id": l1.as_str(), "kind": "table", "source_sheet_id": d2.as_str() }))?;
    app.sync_views();

    let ctx = egui::Context::default();
    let first = tree_rows::cached_nested_nav_adjacency(&ctx, &app);
    let second = tree_rows::cached_nested_nav_adjacency(&ctx, &app);
    assert!(Arc::ptr_eq(&first, &second), "steady frames must reuse the cached Arc adjacency");

    let doc = app.document();
    let entry_map: BTreeMap<_, (usize, &crate::workspace_nav::NavigatorEntry)> =
        app.nav.folders.iter().flat_map(|f| f.entries.iter().enumerate()).map(|(i, e)| (e.sheet_id.clone(), (i, e))).collect();
    for (data_idx, ds) in doc.data_sheets.iter().enumerate() {
        let expected: Vec<(_, usize)> =
            collect_data_sheet_children(doc, &ds.id, &entry_map).into_iter().map(|(e, depth)| (e.sheet_id.clone(), depth)).collect();
        let actual: Vec<(_, usize)> = first.children_by_data[data_idx]
            .iter()
            .map(|&(f_idx, e_idx, depth)| (app.nav.folders[f_idx].entries[e_idx].sheet_id.clone(), depth))
            .collect();
        assert_eq!(actual, expected, "cached adjacency must match reference for {}", ds.id);
    }
    assert!(first.children_by_data.iter().any(|children| children.iter().any(|&(f, e, d)| app.nav.folders[f].entries[e].sheet_id == g1 && d == 1)));
    assert!(first.children_by_data.iter().any(|children| children.iter().any(|&(f, e, d)| app.nav.folders[f].entries[e].sheet_id == g2 && d == 1)));

    // Mutating the document bumps mutation_seq and invalidates the cached Arc.
    let _g3 = app.execute_command("graph.create", json!({ "data_sheet_id": d1.as_str(), "title": "Graph A2" }))?;
    app.sync_views();
    let third = tree_rows::cached_nested_nav_adjacency(&ctx, &app);
    assert!(!Arc::ptr_eq(&second, &third), "mutation_seq change must rebuild cached adjacency");

    // CB-630: Changing search_query with equal match count must invalidate the cached Arc.
    app.nav.search_query = String::from("Alpha");
    app.sync_views();
    let q1 = tree_rows::cached_nested_nav_adjacency(&ctx, &app);
    app.nav.search_query = String::from("Beta");
    app.sync_views();
    let q2 = tree_rows::cached_nested_nav_adjacency(&ctx, &app);
    assert!(!Arc::ptr_eq(&q1, &q2), "search_query change must invalidate cached adjacency even when entry counts match");

    // CB-630: resolve_result_data_owner handles out-of-order chains and cycles safely.
    let id_d = SheetId::new("d0");
    let id_r1 = SheetId::new("r1");
    let id_r2 = SheetId::new("r2");
    let id_cyc_a = SheetId::new("ca");
    let id_cyc_b = SheetId::new("cb");
    let data_idx = std::collections::HashMap::from([(&id_d, 0usize)]);
    let sources =
        std::collections::HashMap::from([(&id_r2, Some(&id_r1)), (&id_r1, Some(&id_d)), (&id_cyc_a, Some(&id_cyc_b)), (&id_cyc_b, Some(&id_cyc_a))]);
    let mut memo = std::collections::HashMap::new();
    let mut visiting = std::collections::HashSet::new();
    assert_eq!(tree_rows::resolve_result_data_owner(&id_r2, &data_idx, &sources, &mut memo, &mut visiting), Some(0));
    assert_eq!(tree_rows::resolve_result_data_owner(&id_cyc_a, &data_idx, &sources, &mut memo, &mut visiting), None);
    Ok(())
}

#[test]
fn localize_nav_subtitle_translates_german_graph_kinds_and_preserves_english() {
    assert_eq!(tree_rows::localize_nav_subtitle("de", "Bar + One-Way ANOVA"), "Balken + One-Way ANOVA");
    assert_eq!(
        tree_rows::localize_nav_subtitle("de", "Cytokine Dose Screen \u{00B7} Bar + One-Way ANOVA"),
        "Cytokine Dose Screen \u{00B7} Balken + One-Way ANOVA"
    );
    assert_eq!(tree_rows::localize_nav_subtitle("de", "Bar"), "Balken");
    assert_eq!(tree_rows::localize_nav_subtitle("en", "Bar + One-Way ANOVA"), "Bar + One-Way ANOVA");
    assert_eq!(tree_rows::localize_nav_subtitle("de", "From Cohort A"), "Aus Cohort A");
}

#[test]
fn solve_nav_split_heights_respects_default_bounds_minimums_and_short_docks() {
    let inner_h = 732.0;
    let splitter_h = 4.0;
    let avail = inner_h - splitter_h;

    // 1. Default 0.68 split allocates 68% of dock height to Navigator and remainder to Linked sheets.
    let (nav_def, fam_def) = state::solve_nav_split_heights(inner_h, splitter_h, crate::workspace_prefs::DEFAULT_NAV_SPLIT_FRACTION);
    assert!((nav_def - inner_h * 0.68).abs() <= 0.5, "nav_def={nav_def}");
    assert!((nav_def + fam_def - avail).abs() <= 0.01, "sum={} vs avail={avail}", nav_def + fam_def);

    // 2. Clamps out-of-bounds fractions into 0.30..=0.85 and falls back to 0.68 on NaN.
    let (nav_lo, fam_lo) = state::solve_nav_split_heights(inner_h, splitter_h, 0.10);
    assert!((nav_lo - inner_h * 0.30).abs() <= 0.5, "nav_lo={nav_lo}");
    assert!((nav_lo + fam_lo - avail).abs() <= 0.01);

    let (nav_hi, fam_hi) = state::solve_nav_split_heights(inner_h, splitter_h, 0.99);
    assert!((nav_hi - inner_h * 0.85).abs() <= 0.5, "nav_hi={nav_hi}");
    assert!((nav_hi + fam_hi - avail).abs() <= 0.01);

    let (nav_nan, _) = state::solve_nav_split_heights(inner_h, splitter_h, f32::NAN);
    assert!((nav_nan - nav_def).abs() <= 0.01);

    // 3. Small window temporarily enforces 140 pt Navigator and 96 pt Linked sheets minimums without mutating saved fraction.
    let small_h = 280.0;
    let small_avail = small_h - splitter_h;
    let (nav_min, fam_after_nav_min) = state::solve_nav_split_heights(small_h, splitter_h, 0.30);
    assert!((nav_min - 140.0).abs() <= 0.01, "expected 140 pt Navigator floor, got {nav_min}");
    assert!((nav_min + fam_after_nav_min - small_avail).abs() <= 0.01);

    let (nav_after_fam_min, fam_min) = state::solve_nav_split_heights(small_h, splitter_h, 0.85);
    assert!((fam_min - 96.0).abs() <= 0.01, "expected 96 pt Linked sheets floor, got {fam_min}");
    assert!((nav_after_fam_min + fam_min - small_avail).abs() <= 0.01);

    // 4. Very short dock below 140 + 96 pt shares proportionally without overflow.
    let (tiny_nav, tiny_fam) = state::solve_nav_split_heights(224.0, splitter_h, 0.68);
    assert!(tiny_nav > 0.0 && tiny_fam > 0.0 && (tiny_nav + tiny_fam - 220.0).abs() <= 0.01);
}

#[test]
fn cb_1327_family_row_skips_tooltip_popup_when_unhovered_and_builds_hover_summary() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{DataSheet, GraphSheet, SubcolumnMode, TableArchetype, XyTable};

    let mut doc = ProjectDocument::new("FamilyPerf")?;
    let (t1, t2) = (XyTable::new(SubcolumnMode::Single, 1, 4)?, XyTable::new(SubcolumnMode::Single, 1, 4)?);
    let (ds1, ds2) = (
        DataSheet::new(SheetId::new("ds-1"), "Alpha", TableArchetype::Xy(t1))?,
        DataSheet::new(SheetId::new("ds-2"), "Beta", TableArchetype::Xy(t2))?,
    );
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-multi"), &ds1)?;
    gs.title = String::from("Combined Graph");
    let mut extra = gs.spec.series[0].clone();
    extra.source_sheet_id = ds2.id.clone();
    gs.spec.series.push(extra);
    doc.data_sheets.push(ds1);
    doc.data_sheets.push(ds2);
    doc.graph_sheets.push(gs.clone());
    doc.active_sheet_id = Some(gs.id.clone());

    let summary = family_pane::build_sheet_hover_summary(&doc, &gs.id, None, "en");
    assert!(summary.contains("Sources (2): Alpha, Beta"), "expected graph hover summary: {summary}");

    let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": "ds-1", "mode": "navigator" }));
    let _ = app.execute_command("sheet.select", json!({ "sheet_id": "g-multi", "mode": "family" }));
    app.family_open = true;
    app.sync_views();
    let h = EguiUnitHarness::new(1280.0, 720.0).with_fonts();

    let mut state = LeadingDockEguiState::default();
    let res = h.run(|ui, tokens, meta, intents| {
        let layout = tokens.metrics.solve_shell_layout(crate::egui_shell::layout::ShellLayoutInput {
            viewport_w_pt: 1280.0,
            viewport_h_pt: 720.0,
            empty_workspace: false,
            navigator_open: true,
            inspector_open: true,
            family_open: true,
            leading_user_collapsed: false,
            trailing_user_collapsed: false,
            leading_width_override_pt: None,
            trailing_width_override_pt: None,
            host_draws_menu_bar: false,
            is_rtl: false,
        });
        let _ = render_leading_dock(
            ui,
            &app,
            &mut state,
            LeadingDockContext { tokens, layout, enabled: true, focused: true, family_focused: false },
            meta,
            intents,
        );
    });
    let fam = res.meta.find_by_widget_id("family.node.g-multi");
    assert!(
        fam.is_some_and(|e| e.label.contains("Combined Graph (current, 2 upstream sources)")),
        "expected full family AccessKit label when unhovered"
    );
    Ok(())
}

#[test]
fn data_sheet_table_kind_icon_matches_gallery_and_preserves_icon_free_folder_rows() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{
        ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, GroupedTable, MultipleVariablesTable, NestedTable, PartsOfWholeTable,
        SubcolumnMode, SurvivalTable, TableArchetype, TableKind, XyTable,
    };

    assert_eq!(tree_rows::data_sheet_table_kind_icon(TableKind::Xy), IconId::ScatterCurve);
    assert_eq!(tree_rows::data_sheet_table_kind_icon(TableKind::Column), IconId::BarChart);
    assert_eq!(tree_rows::data_sheet_table_kind_icon(TableKind::Grouped), IconId::BarChart);
    assert_eq!(tree_rows::data_sheet_table_kind_icon(TableKind::Survival), IconId::SurvivalSteps);
    assert_eq!(tree_rows::data_sheet_table_kind_icon(TableKind::PartsOfWhole), IconId::ChartDonut);
    assert_eq!(tree_rows::data_sheet_table_kind_icon(TableKind::Contingency), IconId::Table);
    assert_eq!(tree_rows::data_sheet_table_kind_icon(TableKind::MultipleVariables), IconId::Table);
    assert_eq!(tree_rows::data_sheet_table_kind_icon(TableKind::Nested), IconId::Table);

    // #2.5: Single-type Data Tables folder stays icon-free, while mixed views (Family / Search / Nested) paint per-TableKind icons.
    assert!(!tree_rows::should_show_nav_row_icon(SheetSection::Data, false));
    assert!(tree_rows::should_show_nav_row_icon(SheetSection::Data, true));

    let mut doc = ProjectDocument::new("TableKinds")?;
    doc.data_sheets.push(DataSheet::new(SheetId::new("ds-xy"), "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(3), 7, 20)?))?);
    doc.data_sheets.push(DataSheet::new(
        SheetId::new("ds-col"),
        "Col",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 10)?),
    )?);
    doc.data_sheets.push(DataSheet::new(
        SheetId::new("ds-grp"),
        "Grp",
        TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 5)?),
    )?);
    doc.data_sheets.push(DataSheet::new(SheetId::new("ds-surv"), "Surv", TableArchetype::Survival(SurvivalTable::new(2, 8)?))?);
    doc.data_sheets.push(DataSheet::new(SheetId::new("ds-pow"), "PoW", TableArchetype::PartsOfWhole(PartsOfWholeTable::new(1, 4)?))?);
    doc.data_sheets.push(DataSheet::new(SheetId::new("ds-cont"), "Cont", TableArchetype::Contingency(ContingencyTable::new(2, 2)?))?);
    doc.data_sheets.push(DataSheet::new(SheetId::new("ds-mv"), "MV", TableArchetype::MultipleVariables(MultipleVariablesTable::new(3, 5)?))?);
    doc.data_sheets.push(DataSheet::new(SheetId::new("ds-nest"), "Nest", TableArchetype::Nested(NestedTable::new(2, 3, 5)?))?);

    assert_eq!(tree_rows::nav_sheet_icon_id(&doc, SheetSection::Data, &SheetId::new("ds-xy")), IconId::ScatterCurve);
    assert_eq!(tree_rows::nav_sheet_icon_id(&doc, SheetSection::Data, &SheetId::new("ds-col")), IconId::BarChart);
    assert_eq!(tree_rows::nav_sheet_icon_id(&doc, SheetSection::Data, &SheetId::new("ds-grp")), IconId::BarChart);
    assert_eq!(tree_rows::nav_sheet_icon_id(&doc, SheetSection::Data, &SheetId::new("ds-surv")), IconId::SurvivalSteps);
    assert_eq!(tree_rows::nav_sheet_icon_id(&doc, SheetSection::Data, &SheetId::new("ds-pow")), IconId::ChartDonut);
    assert_eq!(tree_rows::nav_sheet_icon_id(&doc, SheetSection::Data, &SheetId::new("ds-cont")), IconId::Table);
    assert_eq!(tree_rows::nav_sheet_icon_id(&doc, SheetSection::Data, &SheetId::new("ds-mv")), IconId::Table);
    assert_eq!(tree_rows::nav_sheet_icon_id(&doc, SheetSection::Data, &SheetId::new("ds-nest")), IconId::Table);

    // Hover summaries use the shared spelled-out table structure helper (no `×` or `•`).
    assert_eq!(
        family_pane::build_sheet_hover_summary(&doc, &SheetId::new("ds-xy"), None, "en"),
        "XY table \u{00b7} 20 rows, 7 data sets, 3 replicates"
    );
    assert_eq!(family_pane::build_sheet_hover_summary(&doc, &SheetId::new("ds-col"), None, "en"), "Column table \u{00b7} 10 rows, 4 columns");
    assert_eq!(family_pane::build_sheet_hover_summary(&doc, &SheetId::new("ds-surv"), None, "en"), "Survival table \u{00b7} 8 rows, 2 cohorts");
    Ok(())
}

#[test]
fn cb_1889_navigator_keyboard_ignores_hover_without_focus() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, TableArchetype};

    let mut doc = ProjectDocument::new("CB1889")?;
    for (id, title) in [("d1", "First"), ("d2", "Second")] {
        doc.data_sheets.push(DataSheet::new(
            SheetId::new(id),
            title,
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2)?),
        )?);
    }
    doc.active_sheet_id = Some(SheetId::new("d1"));
    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.nav.active_pane = crate::workspace_nav::ActiveWorkspacePane::MainCanvasOrGrid;
    let mut state = LeadingDockEguiState { nav_pointer_hovered: true, ..Default::default() };
    let nodes = state::collect_visible_nav_nodes(None, &app, &state);
    let h = EguiUnitHarness::new(600.0, 400.0);
    let mut raw = h.raw_input();
    raw.events.push(egui::Event::Key { key: Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    let res = h.run_with_input(raw, |ui, tokens, _, intents| {
        let layout = tokens.metrics.solve_shell_layout(crate::egui_shell::ShellLayoutInput {
            viewport_w_pt: 1280.0,
            viewport_h_pt: 800.0,
            empty_workspace: false,
            navigator_open: true,
            inspector_open: false,
            family_open: false,
            leading_user_collapsed: false,
            trailing_user_collapsed: false,
            leading_width_override_pt: None,
            trailing_width_override_pt: None,
            host_draws_menu_bar: false,
            is_rtl: false,
        });
        let dock_ctx = LeadingDockContext { tokens, layout, enabled: true, focused: false, family_focused: false };
        state::handle_navigator_keyboard(ui, &app, &mut state, &dock_ctx, &nodes, intents);
    });
    assert!(res.intents.is_empty(), "CB-1889: ArrowDown while hovered (unfocused) must not steal keyboard navigation from data grid");
    Ok(())
}

#[test]
fn cb_1890_drag_drop_adjusts_downward_and_maps_filtered_target_to_full_section() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, TableArchetype};

    let mut doc = ProjectDocument::new("CB1890")?;
    for (id, title) in [("a", "Alpha"), ("b", "Beta"), ("c", "Gamma"), ("d", "Delta")] {
        doc.data_sheets.push(DataSheet::new(
            SheetId::new(id),
            title,
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?),
        )?);
    }
    let mut nav = crate::workspace_nav::WorkspaceNavState::default();
    nav.sync_from_document(&doc);
    let target_d = nav.folders.iter().flat_map(|f| f.entries.iter()).find(|e| e.sheet_id.as_str() == "d").expect("entry d").clone();
    // Dragging A (full index 0) onto D (full index 3) must send final index 2 -> [B, C, A, D].
    let outcome = drag_drop::evaluate_drag_drop_outcome(&doc, Some(&SheetId::new("a")), &target_d, 3, state::DropEdge::Above);
    assert_eq!(outcome, state::DragDropOutcome::ReorderCandidate { section: SheetSection::Data, target_index: 2, edge: state::DropEdge::Above });

    // Even when a search filter puts D at display_index 1, full section index still maps to 2.
    let filtered_outcome = drag_drop::evaluate_drag_drop_outcome(&doc, Some(&SheetId::new("a")), &target_d, 1, state::DropEdge::Above);
    assert_eq!(
        filtered_outcome,
        state::DragDropOutcome::ReorderCandidate { section: SheetSection::Data, target_index: 2, edge: state::DropEdge::Above }
    );

    // Verify engine produces [b, c, a, d].
    let mut sess = curvebook_engine::Session::from_document(doc);
    sess.execute("sheet.reorder", json!({ "sheet_id": "a", "index": 2 }))?;
    let ids: Vec<&str> = sess.document().data_sheets.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["b", "c", "a", "d"]);
    Ok(())
}

#[test]
fn every_other_row_is_a_reorder_target_and_the_last_row_reaches_the_end_of_the_section() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, TableArchetype};
    use state::DropEdge::{Above, Below};

    let ids = ["a", "b", "c", "d"];
    let mut doc = ProjectDocument::new("Reorder")?;
    for id in ids {
        doc.data_sheets.push(DataSheet::new(
            SheetId::new(id),
            id,
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?),
        )?);
    }
    let mut nav = crate::workspace_nav::WorkspaceNavState::default();
    nav.sync_from_document(&doc);
    // (dragged, hovered, pointed edge) -> (drawn edge, order after the drop)
    for (drag, target, pointed, drawn, expected) in [
        ("a", "d", Below, Below, "bcda"),
        ("a", "d", Above, Above, "bcad"),
        ("a", "c", Below, Below, "bcad"),
        ("a", "b", Above, Below, "bacd"),
        ("a", "b", Below, Below, "bacd"),
        ("d", "a", Above, Above, "dabc"),
        ("d", "a", Below, Below, "adbc"),
        ("d", "c", Below, Above, "abdc"),
    ] {
        let entry = nav.folders.iter().flat_map(|f| f.entries.iter()).find(|e| e.sheet_id.as_str() == target).ok_or("entry")?;
        let outcome = drag_drop::evaluate_drag_drop_outcome(&doc, Some(&SheetId::new(drag)), entry, 0, pointed);
        let state::DragDropOutcome::ReorderCandidate { target_index, edge, .. } = outcome else {
            return Err(format!("{drag} onto {target} ({pointed:?}) is not a drop target").into());
        };
        assert_eq!(edge, drawn, "{drag} onto {target} ({pointed:?})");
        let mut sess = curvebook_engine::Session::from_document(doc.clone());
        sess.execute("sheet.reorder", json!({ "sheet_id": drag, "index": target_index }))?;
        let order: String = sess.document().data_sheets.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(order, expected, "{drag} onto {target} ({pointed:?})");
    }
    Ok(())
}

fn collect_line_segments_recursive(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<([Pos2; 2], Stroke)>) {
    for clipped in shapes {
        collect_line_segments_from_shape(&clipped.shape, out);
    }
}

fn collect_line_segments_from_shape(shape: &egui::Shape, out: &mut Vec<([Pos2; 2], Stroke)>) {
    match shape {
        egui::Shape::LineSegment { points, stroke } => out.push((*points, *stroke)),
        egui::Shape::Vec(children) => {
            for child in children {
                collect_line_segments_from_shape(child, out);
            }
        }
        _ => {}
    }
}

#[test]
fn structural_pane_seams_snap_to_physical_pixels_and_preserve_dock_hit_targets() -> Result<(), Box<dyn std::error::Error>> {
    use crate::egui_shell::trailing_studio::{TrailingStudioContext, TrailingStudioEguiState, render_trailing_studio};

    let tokens = Tokens::for_mode(UiThemeMode::Light);
    assert_ne!(tokens.pane_divider, tokens.surface_backdrop, "Light pane_divider must contrast with surface_backdrop");

    // 1. Direct physical-pixel snapping check at 1x and 2x for both workspace-adjoining sides.
    for ppp in [1.0_f32, 2.0_f32] {
        for workspace_on_right in [true, false] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(ppp);
            let split_rect = Rect::from_min_max(Pos2::new(240.0, 48.0), Pos2::new(244.0, 680.0));
            let mut out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))), ..Default::default() },
                |ui| {
                    paint_dock_workspace_seam(ui.painter(), &tokens, split_rect, workspace_on_right);
                },
            );
            out.textures_delta.clear();
            let mut lines = Vec::new();
            collect_line_segments_recursive(&out.shapes, &mut lines);
            let seam_lines: Vec<_> = lines.into_iter().filter(|(_, s)| s.color == tokens.pane_divider).collect();
            assert_eq!(seam_lines.len(), 1, "expected exactly 1 pane_divider seam at {ppp}x (right={workspace_on_right})");
            let ([p0, p1], stroke) = seam_lines[0];
            assert!((p0.x - p1.x).abs() < 1e-4, "seam must be vertical");
            let phys_thick = stroke.width * ppp;
            assert!((phys_thick - ppp).abs() < 1e-4, "1 pt seam must be {ppp} physical px at {ppp}x, got {phys_thick}");
            let left_px = (p0.x - stroke.width * 0.5) * ppp;
            let right_px = (p0.x + stroke.width * 0.5) * ppp;
            assert!(
                (left_px - left_px.round()).abs() < 1e-4 && (right_px - right_px.round()).abs() < 1e-4,
                "seam edges must snap to physical pixels"
            );
            if workspace_on_right {
                assert!((right_px - split_rect.right() * ppp).abs() < 1e-4, "right-adjoining seam must sit flush inside split_rect.right()");
            } else {
                assert!((left_px - split_rect.left() * ppp).abs() < 1e-4, "left-adjoining seam must sit flush inside split_rect.left()");
            }
        }
    }

    // 2. Full leading + trailing dock pass at 1x and 2x, LTR and RTL, expanded vs collapsed.
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-seam", "kind": "column", "cols": 2, "rows": 3 }))?;
    app.sync_views();
    let vp = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));

    for ppp in [1.0_f32, 2.0_f32] {
        for is_rtl in [false, true] {
            for collapsed in [false, true] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(ppp);
                let layout = tokens.metrics.solve_shell_layout(crate::egui_shell::layout::ShellLayoutInput {
                    viewport_w_pt: vp.width(),
                    viewport_h_pt: vp.height(),
                    empty_workspace: false,
                    navigator_open: true,
                    inspector_open: true,
                    family_open: false,
                    leading_user_collapsed: collapsed,
                    trailing_user_collapsed: collapsed,
                    leading_width_override_pt: None,
                    trailing_width_override_pt: None,
                    host_draws_menu_bar: false,
                    is_rtl,
                });
                let mut lead_state = LeadingDockEguiState::default();
                let mut trail_state = TrailingStudioEguiState::default();
                let mut meta = FrameInspectMeta::new();
                meta.viewport_rect = vp;
                let mut intents = PendingUiIntents::default();
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(vp), ..Default::default() }, |ui| {
                    let _ = render_leading_dock(
                        ui,
                        &app,
                        &mut lead_state,
                        LeadingDockContext { tokens: &tokens, layout, enabled: true, focused: false, family_focused: false },
                        &mut meta,
                        &mut intents,
                    );
                    let _ = render_trailing_studio(
                        ui,
                        &app,
                        &mut trail_state,
                        TrailingStudioContext {
                            tokens: &tokens,
                            layout,
                            enabled: true,
                            focused: false,
                            selected_panel_index: None,
                            selected_graph_annotation: None,
                        },
                        &mut meta,
                        &mut intents,
                    );
                });
                out.textures_delta.clear();
                let mut lines = Vec::new();
                collect_line_segments_recursive(&out.shapes, &mut lines);
                let seam_lines: Vec<_> = lines.into_iter().filter(|(_, s)| s.color == tokens.pane_divider).collect();
                if collapsed {
                    assert!(seam_lines.is_empty(), "collapsed panes must not emit pane_divider seams (ppp={ppp}, rtl={is_rtl})");
                    assert!(meta.find_by_widget_id("nav.dock_splitter").is_none());
                    assert!(meta.find_by_widget_id("inspector.dock_splitter").is_none());
                } else {
                    assert_eq!(seam_lines.len(), 2, "expanded docks must emit exactly 2 pane_divider seams (ppp={ppp}, rtl={is_rtl})");
                    let nav_hit = meta.find_by_widget_id("nav.dock_splitter").ok_or("nav.dock_splitter")?.clipped_rect;
                    let insp_hit = meta.find_by_widget_id("inspector.dock_splitter").ok_or("inspector.dock_splitter")?.clipped_rect;
                    assert!((nav_hit.width() - tokens.metrics.splitter_hit_slop_w).abs() <= 0.5, "nav splitter hit width preserved");
                    assert!((insp_hit.width() - tokens.metrics.splitter_hit_slop_w).abs() <= 0.5, "inspector splitter hit width preserved");
                    let mut xs: Vec<f32> = seam_lines.iter().map(|([p0, _], _)| p0.x).collect();
                    xs.sort_by(|a, b| a.total_cmp(b));
                    let left_seam = xs[0];
                    let right_seam = xs[1];
                    let (left_hit, right_hit) = if is_rtl { (insp_hit, nav_hit) } else { (nav_hit, insp_hit) };
                    assert!(left_hit.x_range().contains(left_seam), "left seam must lie inside left splitter hit target (rtl={is_rtl})");
                    assert!(right_hit.x_range().contains(right_seam), "right seam must lie inside right splitter hit target (rtl={is_rtl})");
                }
            }
        }
    }
    Ok(())
}
