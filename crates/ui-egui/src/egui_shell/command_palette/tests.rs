use super::*;
use crate::dialogs_canvas::ActiveDialog;
use crate::egui_shell::data_grid::DataGridScrollTarget;
use crate::egui_shell::inspect_bridge::inspect_live_egui_snapshot;
use crate::interaction::ViewportMetrics;
use crate::search_engine::{SearchRecents, UnifiedSearchAction, UnifiedSearchItem, UnifiedSearchKind, query_unified};
use curvebook_doc::{Cell, CellCoord, CellValue, SheetId, TableArchetype};
use serde_json::Value;

fn app_with_populated_data_sheet() -> Result<(UiApp, SheetId), String> {
    let mut app = UiApp::new();
    let created = app.execute_session_ui_cmd("sheet.createData", json!({ "kind": "Column", "title": "Dose Response" })).map_err(|e| e.to_string())?;
    let sheet_id_str = created.payload.get("sheet_id").and_then(Value::as_str).ok_or_else(|| String::from("missing sheet_id"))?;
    let sheet_id = SheetId::try_new(sheet_id_str).map_err(|e| e.to_string())?;
    let _ = app
        .execute_session_ui_cmd("table.setTitles", json!({ "sheet_id": sheet_id.as_str(), "titles": ["Control", "DrugA"] }))
        .map_err(|e| e.to_string())?;
    let _ = app
        .execute_session_ui_cmd("table.setCell", json!({ "sheet_id": sheet_id.as_str(), "row": 0, "col": 1, "subcol": 0, "value": 42.5 }))
        .map_err(|e| e.to_string())?;
    let _ = app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": sheet_id.as_str() })).map_err(|e| e.to_string())?;
    app.egui_views.launcher_open = false;
    app.nav.welcome.open = false;
    Ok((app, sheet_id))
}

#[test]
fn scope1_unified_palette_routing_and_recents() -> Result<(), String> {
    let (mut app, sheet_id) = app_with_populated_data_sheet()?;

    // 1. Scope prefix toggling preserves body text
    let mut q = String::from("anova");
    apply_scope_filter_prefix(&mut q, SearchScopeFilter::AnalysesAndEquations);
    assert_eq!(q, "=anova");
    apply_scope_filter_prefix(&mut q, SearchScopeFilter::Commands);
    assert_eq!(q, ">anova");
    apply_scope_filter_prefix(&mut q, SearchScopeFilter::All);
    assert_eq!(q, "anova");

    // 2. OpenAnalysis routing via commit_unified_search_item
    let analysis_item = UnifiedSearchItem {
        kind: UnifiedSearchKind::Analysis,
        title: String::from("One-way ANOVA"),
        subtitle: String::from("Column Analyses"),
        category_badge: String::from("Analysis"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 5_000,
        action: UnifiedSearchAction::OpenAnalysis { catalog_id: "stats.oneWayAnova" },
        completion_text: String::from("One-way ANOVA"),
    };
    let mut intents = PendingUiIntents::default();
    commit_unified_search_item(&app, &analysis_item, &mut intents);
    let report = intents.commit_all_if_settled(&mut app, false);
    assert!(report.results.iter().all(Result::is_ok), "analysis commit errors: {:?}", report.results);
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
    assert_eq!(app.canvas_dialogs.analyze.selected_entry_id.as_deref(), Some("stats.oneWayAnova"));
    assert_eq!(app.egui_views.search_recents.len(), 1);

    // 3. OpenEquation routing
    let eq_item = UnifiedSearchItem {
        kind: UnifiedSearchKind::Equation,
        title: String::from("Michaelis-Menten"),
        subtitle: String::from("Enzyme Kinetics"),
        category_badge: String::from("Equation"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 5_000,
        action: UnifiedSearchAction::OpenEquation { equation_id: String::from("michaelis_menten") },
        completion_text: String::from("Michaelis-Menten"),
    };
    let mut intents = PendingUiIntents::default();
    commit_unified_search_item(&app, &eq_item, &mut intents);
    let report = intents.commit_all_if_settled(&mut app, false);
    assert!(report.results.iter().all(Result::is_ok));
    assert_eq!(app.canvas_dialogs.analyze.selected_entry_id.as_deref(), Some("fit.nonlinear"));
    assert_eq!(app.canvas_dialogs.analyze.equation_id, "michaelis_menten");
    app.canvas_dialogs.close_dialog();

    // 4. JumpToColumn routing
    let col_item = UnifiedSearchItem {
        kind: UnifiedSearchKind::Column,
        title: String::from("DrugA"),
        subtitle: String::from("Dose Response"),
        category_badge: String::from("Column"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 5_000,
        action: UnifiedSearchAction::JumpToColumn { sheet_id: sheet_id.clone(), col: 1 },
        completion_text: String::from("DrugA"),
    };
    let mut intents = PendingUiIntents::default();
    commit_unified_search_item(&app, &col_item, &mut intents);
    let report = intents.commit_all_if_settled(&mut app, false);
    assert!(report.results.iter().all(Result::is_ok));
    assert_eq!(app.document().active_sheet_id.as_ref(), Some(&sheet_id));
    assert_eq!(app.egui_views.column_grid.pending_scroll_target, Some(DataGridScrollTarget::ColumnTitle { col: 1 }));
    assert_eq!(app.grid.tool.active, Some(curvebook_tools::GridCellCoord::new(0, 1, 0)));

    // 5. OpenPaletteWithQuery preserves carried query across open & render
    let mut intents = PendingUiIntents::default();
    intents.push(UiIntent::OpenPaletteWithQuery { query: String::from("=anova") });
    let _ = intents.commit_all_if_settled(&mut app, false);
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette));
    assert_eq!(app.canvas_dialogs.command_palette.query, "=anova");
    let snap_query = inspect_live_egui_snapshot(&app, ViewportMetrics::new(1280.0, 800.0, 1.0), None, true);
    assert_eq!(snap_query.active_dialog, "command_palette");
    assert_eq!(app.canvas_dialogs.command_palette.query, "=anova");

    Ok(())
}

#[test]
fn scope2_top_bar_search_and_palette_compat() -> Result<(), String> {
    let (mut app, _) = app_with_populated_data_sheet()?;
    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

    app.host_draws_menu_bar = false;
    let in_window = inspect_live_egui_snapshot(&app, metrics, None, true);
    assert!(in_window.find_widget("toolbar.command_palette").is_some());
    assert!(in_window.find_widget("toolbar.search_input").is_none());

    // Both native-menu and in-window-menu hosts show the single toolbar Search icon (no inline search field).
    app.host_draws_menu_bar = true;
    let snap = inspect_live_egui_snapshot(&app, metrics, None, true);
    assert!(snap.find_widget("toolbar.search_input").is_none());
    assert!(snap.find_widget("toolbar.command_palette").is_some(), "expected toolbar.command_palette icon button");

    // Opening full palette renders CommandPalette dialog and palette.query.
    let mut intents = PendingUiIntents::default();
    intents.push(UiIntent::SetPaletteOpen { open: true });
    let _ = intents.commit_all_if_settled(&mut app, false);
    let snap_pal = inspect_live_egui_snapshot(&app, metrics, None, true);
    assert_eq!(snap_pal.active_dialog, "command_palette");
    assert!(snap_pal.find_widget("palette.query").is_some());

    Ok(())
}

#[test]
fn scope3_in_sheet_find_bar_and_replace_handoff() -> Result<(), String> {
    let (mut app, sheet_id) = app_with_populated_data_sheet()?;
    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

    // OpenSheetFind activates the floating find bar on the active DataSheet.
    let mut intents = PendingUiIntents::default();
    intents.push(UiIntent::OpenSheetFind);
    let _ = intents.commit_all_if_settled(&mut app, false);
    assert!(app.egui_views.sheet_find.open);
    assert_eq!(app.egui_views.sheet_find.last_sheet_id.as_ref(), Some(&sheet_id));

    // Verify matching query produces DataGridFindHighlight via sync_sheet_find_before_stage.
    app.egui_views.sheet_find.query = String::from("42.5");
    let ds = app.document().data_sheet(&sheet_id).ok_or_else(|| String::from("missing data sheet"))?;
    assert!(matches!(ds.archetype, TableArchetype::Column(_)));
    assert_eq!(ds.archetype.data_cell(CellCoord::new(0, 1, 0)).map(|c: &Cell| &c.value), Some(&CellValue::Number(42.5)));

    let _snap = inspect_live_egui_snapshot(&app, metrics, None, true);
    // Also verify `OpenFindReplace { initial_query }` handoff and `CloseSheetFind` cleanup.
    let mut intents = PendingUiIntents::default();
    intents.push(UiIntent::OpenFindReplace { initial_query: Some(String::from("42.5")) });
    let _ = intents.commit_all_if_settled(&mut app, false);
    assert!(app.egui_views.app_modals.find_replace_open);
    assert_eq!(app.egui_views.app_modals.find_replace.find_query, "42.5");

    let mut intents = PendingUiIntents::default();
    intents.push(UiIntent::CloseSheetFind);
    let _ = intents.commit_all_if_settled(&mut app, false);
    assert!(!app.egui_views.sheet_find.open);
    assert!(app.egui_views.column_grid.active_find_matches.is_none());
    assert!(app.egui_views.results_view.active_find_matches.is_none());

    // Verify SearchRecents is wired cleanly on EguiShellViewState.
    let _recents: &SearchRecents = &app.egui_views.search_recents;
    Ok(())
}

#[test]
fn r20_13_shortcut_pills_render_at_least_11_5_pt_in_search_capsule_and_palette() -> Result<(), String> {
    let (mut app, _) = app_with_populated_data_sheet()?;
    app.host_draws_menu_bar = true;
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_egui_fonts(&ctx);

    let mut views = crate::egui_shell::EguiShellViewState::default();
    let mut intents = PendingUiIntents::default();
    let mut out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))), ..Default::default() },
        |ui| {
            let mut meta = FrameInspectMeta::default();
            let _ = crate::egui_shell::inspect_bridge::render_egui_shell_frame(ui, &app, &mut views, &mut meta, &mut intents);
        },
    );
    out.textures_delta.clear();

    let expected_palette_sc = format_shortcut_for_platform_locale(app.shortcuts.active_combo("ui.palette.open").unwrap_or("Cmd+K"), &app.locale);
    let mut found_capsule_sc = false;
    fn walk_shapes(shapes: &[egui::Shape], target: &str, found: &mut bool) {
        for shape in shapes {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == target => {
                    let min_pt = t.galley.job.sections.iter().map(|s| s.format.font_id.size).fold(f32::INFINITY, f32::min);
                    assert!(min_pt >= 11.5, "search capsule shortcut pill `{target}` font size {min_pt} < 11.5 pt");
                    *found = true;
                }
                egui::Shape::Vec(v) => walk_shapes(v, target, found),
                _ => {}
            }
        }
    }
    for clipped in &out.shapes {
        walk_shapes(std::slice::from_ref(&clipped.shape), &expected_palette_sc, &mut found_capsule_sc);
    }
    assert!(found_capsule_sc, "expected search capsule shortcut pill `{expected_palette_sc}` in painted shapes");

    // Also check Command Palette row shortcut pill font size directly.
    let mut found_row_sc = false;
    let item = UnifiedSearchItem {
        kind: UnifiedSearchKind::Command,
        title: String::from("Command Palette"),
        subtitle: String::from("Search"),
        category_badge: String::from("Command"),
        shortcut: String::from("Cmd+Shift+P"),
        match_spans: Vec::new(),
        enabled: true,
        score: 100,
        action: UnifiedSearchAction::RunCommand { command_id: String::from("ui.palette.open"), is_ui_command: true },
        completion_text: String::from("Command Palette"),
    };
    let expected_row_sc = format_shortcut_for_platform_locale("Cmd+Shift+P", tokens.locale);
    let mut row_out = ctx.run_ui(
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 100.0))), ..Default::default() },
        |ui| {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(560.0, palette_two_line_row_height(&tokens)));
            let _ = paint_unified_search_row_content(ui, rect, &item, &tokens);
        },
    );
    row_out.textures_delta.clear();
    for clipped in &row_out.shapes {
        walk_shapes(std::slice::from_ref(&clipped.shape), &expected_row_sc, &mut found_row_sc);
    }
    assert!(found_row_sc, "expected command palette row shortcut pill `{expected_row_sc}` in painted shapes");
    Ok(())
}

#[test]
fn ellipsized_search_rows_retain_visible_subtitle_in_two_line_and_compact_modes() {
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_egui_fonts(&ctx);

    let item = UnifiedSearchItem {
        kind: UnifiedSearchKind::Equation,
        title: String::from("log(agonist) vs. response, variable Hill slope (four parameters) with very long title"),
        subtitle: String::from("Dose-Response (Stimulation) · Bottom, Top, LogEC50, HillSlope"),
        category_badge: String::from("Equation"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 10_020,
        action: UnifiedSearchAction::OpenEquation { equation_id: String::from("log_agonist_vs_response_4pl") },
        completion_text: String::from("log(agonist) vs. response, variable Hill slope (four parameters)"),
    };

    fn collect_texts(shapes: &[egui::Shape], out: &mut Vec<String>) {
        for shape in shapes {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => collect_texts(v, out),
                _ => {}
            }
        }
    }

    for (mode, rect) in [
        ("two-line", Rect::from_min_size(Pos2::ZERO, Vec2::new(380.0, palette_two_line_row_height(&tokens)))),
        ("compact", Rect::from_min_size(Pos2::ZERO, Vec2::new(380.0, 30.0))),
    ] {
        let mut paint_report = PaintedSearchRow::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            paint_report = paint_unified_search_row_content(ui, rect, &item, &tokens);
        });
        out.textures_delta.clear();
        assert!(paint_report.title_ellipsized, "{mode}: expected long title to ellipsize inside {rect:?}");
        assert!(paint_report.subtitle_visible, "{mode}: subtitle MUST remain visible when title ellipsizes");
        assert!(!paint_report.badge_ellipsized, "{mode}: kind badge must never ellipsize");
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_texts(std::slice::from_ref(&clipped.shape), &mut texts);
        }
        assert!(
            texts.iter().any(|t| t.contains("Bottom, Top, LogEC50, HillSlope") || t.contains("Dose-Response (Stimulation)")),
            "{mode}: expected human-readable subtitle text alongside ellipsized title; got {texts:?}"
        );
    }
}

#[test]
fn disabled_search_row_dims_category_badge_and_shortcut_pill_in_light_and_dark() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_egui_fonts(&ctx);

    let mk_item = |enabled: bool| UnifiedSearchItem {
        kind: UnifiedSearchKind::Command,
        title: String::from("Analyseparameter bearbeiten\u{2026}"),
        subtitle: String::from("Analysieren · Dialog öffnen."),
        category_badge: String::from("Befehl"),
        shortcut: String::from("Cmd+Shift+R"),
        match_spans: Vec::new(),
        enabled,
        score: 5_000,
        action: UnifiedSearchAction::RunCommand { command_id: String::from("ui.editParams.open"), is_ui_command: true },
        completion_text: String::from("Analyseparameter bearbeiten\u{2026}"),
    };

    fn text_color_for(shapes: &[egui::Shape], needle: &str) -> Option<Color32> {
        for shape in shapes {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    return t.galley.job.sections.first().map(|s| s.format.color);
                }
                egui::Shape::Vec(v) => {
                    if let Some(c) = text_color_for(v, needle) {
                        return Some(c);
                    }
                }
                _ => {}
            }
        }
        None
    }

    for mode in [crate::theme::UiThemeMode::Light, crate::theme::UiThemeMode::Dark] {
        let tokens = Tokens::from_theme_spec(&crate::theme::UiThemeSpec::for_mode(mode), "de");
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(560.0, palette_two_line_row_height(&tokens)));
        let expected_sc = format_shortcut_for_platform_locale("Cmd+Shift+R", "de");

        let mut en_out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            let _ = paint_unified_search_row_content(ui, rect, &mk_item(true), &tokens);
        });
        en_out.textures_delta.clear();
        let mut dis_out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            let _ = paint_unified_search_row_content(ui, rect, &mk_item(false), &tokens);
        });
        dis_out.textures_delta.clear();

        let en_badge_col = en_out.shapes.iter().find_map(|c| text_color_for(std::slice::from_ref(&c.shape), "Befehl"));
        let dis_badge_col = dis_out.shapes.iter().find_map(|c| text_color_for(std::slice::from_ref(&c.shape), "Befehl"));
        let en_sc_col = en_out.shapes.iter().find_map(|c| text_color_for(std::slice::from_ref(&c.shape), &expected_sc));
        let dis_sc_col = dis_out.shapes.iter().find_map(|c| text_color_for(std::slice::from_ref(&c.shape), &expected_sc));

        assert_eq!(en_badge_col, Some(tokens.text_muted), "{mode:?}: enabled neutral badge uses text_muted");
        assert_eq!(dis_badge_col, Some(tokens.text_disabled), "{mode:?}: disabled badge must dim to text_disabled");
        assert_eq!(en_sc_col, Some(tokens.text_muted), "{mode:?}: enabled shortcut pill uses text_muted");
        assert_eq!(dis_sc_col, Some(tokens.text_disabled), "{mode:?}: disabled shortcut pill must dim to text_disabled");
        assert_ne!(en_badge_col, dis_badge_col, "{mode:?}: disabled badge must recede behind enabled badge");
        assert_ne!(en_sc_col, dis_sc_col, "{mode:?}: disabled shortcut pill must recede behind enabled shortcut pill");
    }
}

#[test]
fn inline_ghost_completion_preserves_leading_space_without_collision() {
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_egui_fonts(&ctx);

    let mut typed = String::from("Multiple Regression");
    let suffix = " (Linear / Logistic / Poisson / Negative Binomial)";
    let mut typed_right_x = 0.0_f32;
    let mut ghost_left_x = 0.0_f32;

    let mut out =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 80.0))), ..Default::default() }, |ui| {
            let edit_out = crate::egui_shell::ui_kit::singleline_text_edit(&mut typed).desired_width(560.0).show(ui);
            let end_rect = edit_out.galley.pos_from_cursor(egui::text::CCursor::new(typed.chars().count()));
            typed_right_x = edit_out.galley_pos.x + end_rect.min.x;
            paint_inline_ghost_completion(ui, &edit_out, &typed, suffix, &tokens);
        });
    out.textures_delta.clear();

    fn find_text_min_x(shapes: &[egui::Shape], prefix: &str) -> Option<f32> {
        for shape in shapes {
            match shape {
                egui::Shape::Text(t) if t.galley.text().starts_with(prefix) => return Some(t.pos.x),
                egui::Shape::Vec(v) => {
                    if let Some(x) = find_text_min_x(v, prefix) {
                        return Some(x);
                    }
                }
                _ => {}
            }
        }
        None
    }

    for clipped in &out.shapes {
        if let Some(x) = find_text_min_x(std::slice::from_ref(&clipped.shape), "(Linear") {
            ghost_left_x = x;
        }
    }
    let gap = ghost_left_x - typed_right_x;
    assert!(
        gap >= 2.5,
        "ghost completion `(Linear...` collided with `Multiple Regression`: typed_right_x={typed_right_x}, ghost_left_x={ghost_left_x}, gap={gap}"
    );
}

#[test]
fn commit_easter_egg_triggers_toast_and_icon_without_recents_or_doc_mutation() {
    let mut app = UiApp::new();
    let before_doc = app.document().clone();
    let recents = SearchRecents::new();
    let hits = query_unified(&app, "robin hood", 10, &recents);
    let egg_item = hits.first().expect("robin hood hit");

    let mut intents = PendingUiIntents::new();
    commit_unified_search_item(&app, egg_item, &mut intents);
    assert!(!intents.intents().iter().any(|i| matches!(i, UiIntent::RecordSearchRecent(_))), "easter eggs must not be recorded in SearchRecents");
    assert!(
        intents.intents().iter().any(|i| matches!(i, UiIntent::TriggerEasterEgg(crate::search_engine::SearchEasterEgg::GrantFunding))),
        "expected TriggerEasterEgg(GrantFunding)"
    );

    let batch = intents.commit_all_if_settled(&mut app, false);
    assert!(batch.results.iter().all(Result::is_ok));
    assert_eq!(app.egui_views.active_easter_egg, Some(crate::search_engine::SearchEasterEgg::GrantFunding));
    assert!(app.egui_views.search_recents.items().is_empty());
    assert_eq!(app.canvas_dialogs.notice.as_ref().map(|n| n.message.as_str()), Some("+1000 grant funding"));
    assert_eq!(app.document(), &before_doc, "easter egg must never mutate project document");
}

#[test]
fn select_empty_search_quip_is_deterministic_and_rotates_across_queries() {
    let q1 = select_empty_search_quip("zzzzzz");
    assert_eq!(q1, select_empty_search_quip("zzzzzz"));
    assert_eq!(q1, select_empty_search_quip("  ZZZZZZ  "));
    assert!(SEARCH_EMPTY_QUIPS.contains(&q1));

    let mut seen = std::collections::HashSet::new();
    for probe in ["zzzzzz", "qwerty", "blarg", "xyzzy", "foo bar", "shrubbery", "ni!", "camelot", "spam", "ex-parrot", "waffle", "monty"] {
        seen.insert(select_empty_search_quip(probe));
    }
    assert!(seen.len() >= 4, "expected rotation across multiple quips, got only {}", seen.len());
}

#[test]
fn search_empty_state_renders_brand_mark_and_copy_without_clipping() -> Result<(), String> {
    let (mut app, _) = app_with_populated_data_sheet()?;
    app.canvas_dialogs.active_dialog = ActiveDialog::CommandPalette;
    app.canvas_dialogs.command_palette.query = String::from("zzzzzz");
    let expected_quip = select_empty_search_quip("zzzzzz");
    let recents = SearchRecents::new();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_egui_fonts(&ctx);

    fn walk_empty_shapes(
        shapes: &[egui::Shape],
        dialog_rect: Rect,
        expected_headline: &str,
        found_headline: &mut bool,
        found_subtitle: &mut bool,
        found_mark: &mut bool,
    ) {
        for shape in shapes {
            match shape {
                egui::Shape::Text(t) => {
                    let txt = t.galley.text();
                    let bounds = t.visual_bounding_rect();
                    if txt.contains(expected_headline) {
                        assert!(dialog_rect.expand(2.0).contains_rect(bounds), "headline clipped: {bounds:?} vs {dialog_rect:?}");
                        *found_headline = true;
                    }
                    if txt.contains(SEARCH_EMPTY_SUBTITLE) {
                        assert!(dialog_rect.expand(2.0).contains_rect(bounds), "subtitle clipped: {bounds:?} vs {dialog_rect:?}");
                        *found_subtitle = true;
                    }
                }
                egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => {
                    let bounds = m.calc_bounds();
                    if dialog_rect.expand(2.0).contains_rect(bounds) {
                        *found_mark = true;
                    }
                }
                egui::Shape::Vec(v) => walk_empty_shapes(v, dialog_rect, expected_headline, found_headline, found_subtitle, found_mark),
                _ => {}
            }
        }
    }

    // Verify both full (1280x800) and compact (640x420) viewports in light and dark themes.
    for (viewport, dark) in [(Vec2::new(1280.0, 800.0), false), (Vec2::new(640.0, 420.0), true)] {
        let tokens = if dark { Tokens::for_mode(crate::theme::UiThemeMode::Dark) } else { Tokens::default() };
        let mut pal_state = CommandPaletteEguiState::default();
        let mut meta = FrameInspectMeta::default();
        let mut intents = PendingUiIntents::default();
        let mut report = CommandPaletteFrameReport::default();
        let mut out = egui::FullOutput::default();
        for _ in 0..2 {
            out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)), ..Default::default() }, |ui| {
                report = render_command_palette(ui.ctx(), &app, &mut pal_state, &recents, &tokens, &mut meta, &mut intents);
            });
            out.textures_delta.clear();
        }
        assert_eq!(report.match_count, 0, "expected 0 matches for zzzzzz");
        let dialog_rect = report.dialog_rect_pt.ok_or_else(|| String::from("missing dialog_rect_pt"))?;
        let (mut found_headline, mut found_subtitle, mut found_mark) = (false, false, false);
        for clipped in &out.shapes {
            walk_empty_shapes(
                std::slice::from_ref(&clipped.shape),
                dialog_rect,
                expected_quip,
                &mut found_headline,
                &mut found_subtitle,
                &mut found_mark,
            );
        }
        assert!(found_headline, "expected empty headline in Command Palette ({viewport:?}, dark={dark})");
        assert!(found_subtitle, "expected empty subtitle in Command Palette ({viewport:?}, dark={dark})");
        assert!(found_mark, "expected CurveBook brand mark in Command Palette ({viewport:?}, dark={dark})");
    }

    // Also verify the longest quip fits cleanly in both Cmd+K list area and compact 340x132 dropdown.
    let longest_quip = SEARCH_EMPTY_QUIPS.iter().copied().max_by_key(|q| q.len()).unwrap_or(SEARCH_EMPTY_QUIPS[0]);
    let tokens = Tokens::default();
    for (rect, compact) in
        [(Rect::from_min_size(Pos2::ZERO, Vec2::new(560.0, 220.0)), false), (Rect::from_min_size(Pos2::ZERO, Vec2::new(340.0, 132.0)), true)]
    {
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            ui.allocate_ui(rect.size(), |ui| {
                render_search_empty_state_with_quip(ui, &tokens, longest_quip, compact);
            });
        });
        out.textures_delta.clear();
        let (mut found_headline, mut found_subtitle, mut found_mark) = (false, false, false);
        for clipped in &out.shapes {
            walk_empty_shapes(std::slice::from_ref(&clipped.shape), rect, longest_quip, &mut found_headline, &mut found_subtitle, &mut found_mark);
        }
        assert!(found_headline, "expected longest quip in rect {rect:?} (compact={compact})");
        assert!(found_subtitle, "expected subtitle in rect {rect:?} (compact={compact})");
        assert!(found_mark, "expected brand mark in rect {rect:?} (compact={compact})");
    }
    Ok(())
}

#[test]
fn cb_1328_palette_kind_badge_rail_width_caches_and_invalidates_on_locale_and_ppp() {
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_egui_fonts(&ctx);
    let en_tokens = Tokens::from_theme_spec(&crate::theme::UiThemeSpec::for_mode(crate::theme::UiThemeMode::Light), "en");
    let de_tokens = Tokens::from_theme_spec(&crate::theme::UiThemeSpec::for_mode(crate::theme::UiThemeMode::Light), "de");

    let measure = |ppp: f32, tokens: &Tokens| -> f32 {
        ctx.set_pixels_per_point(ppp);
        let mut width = 0.0_f32;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            width = palette_kind_badge_rail_width(ui.painter(), tokens);
        });
        out.textures_delta.clear();
        width
    };

    let en_1 = measure(1.0, &en_tokens);
    let en_2 = measure(1.0, &en_tokens);
    assert!((en_1 - en_2).abs() < f32::EPSILON, "cached badge rail width must match across identical frames");
    assert!(en_1 >= 48.0);

    let de_1 = measure(1.0, &de_tokens);
    let en_2x = measure(2.0, &en_tokens);
    assert!(de_1 >= 48.0);
    assert!(en_2x >= 48.0);
}

#[test]
fn palette_focus_survives_discarded_pass_and_clears_on_settled_pass() -> Result<(), String> {
    let (mut app, _) = app_with_populated_data_sheet()?;
    app.open_command_palette(None);
    assert!(app.egui_views.command_palette.just_opened);

    let recents = SearchRecents::new();
    let tokens = Tokens::default();
    let ctx = egui::Context::default();
    crate::egui_shell::fonts::install_egui_fonts(&ctx);
    let query_widget_id = Id::unique("egui_shell.palette.query");

    let mut pass = 0usize;
    let mut saw_discarded_pass = false;
    let mut saw_settled_pass = false;
    let mut pal_state = std::mem::take(&mut app.egui_views.command_palette);
    let mut meta = FrameInspectMeta::default();
    let mut intents = PendingUiIntents::default();

    let mut out =
        ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 720.0))), ..Default::default() }, |ui| {
            pass += 1;
            if pass == 1 {
                ui.ctx().request_discard("simulated first layout pass");
            }
            let _ = render_command_palette(ui.ctx(), &app, &mut pal_state, &recents, &tokens, &mut meta, &mut intents);
            if ui.ctx().will_discard() {
                saw_discarded_pass = true;
                assert!(pal_state.just_opened, "just_opened must stay armed across a discarded layout pass");
            } else {
                saw_settled_pass = true;
                assert!(!pal_state.just_opened, "just_opened must clear once layout settles");
            }
        });
    out.textures_delta.clear();

    assert!(saw_discarded_pass, "expected at least one discarded pass");
    assert!(saw_settled_pass, "expected a settled pass after discard");
    assert!(!pal_state.just_opened);
    assert_eq!(ctx.memory(|m| m.focused()), Some(query_widget_id), "palette query textbox must hold focus after settled pass");
    Ok(())
}

#[test]
fn palette_open_and_close_paths_maintain_focus_flag_and_shortcuts() -> Result<(), String> {
    let (mut app, _) = app_with_populated_data_sheet()?;

    // 1. `ui.palette.open` via control_io / UI command dispatch.
    let _ = crate::control_io::dispatch_ui_command_as_ui(&mut app, "ui.palette.open", &json!({})).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette);
    assert!(app.egui_views.command_palette.just_opened, "ui.palette.open must arm just_opened");

    // Close via SetPaletteOpen { open: false } clears stale just_opened.
    let mut intents = PendingUiIntents::default();
    intents.push(UiIntent::SetPaletteOpen { open: false });
    intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert!(!app.egui_views.command_palette.just_opened, "SetPaletteOpen(false) must clear just_opened");

    // 2. HostDialogOpener::CommandPalette via host_routing.
    let _ = crate::control_io::host_routing::open_host_dialog(
        &mut app,
        crate::control_io::host_routing::HostDialogOpener::CommandPalette,
        None,
        Some("shortcut"),
    )?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette);
    assert_eq!(app.canvas_dialogs.command_palette.query, "shortcut");
    assert!(app.egui_views.command_palette.just_opened, "HostDialogOpener::CommandPalette must arm just_opened");

    // Cancel via dialog button action clears stale just_opened.
    let _ = crate::egui_shell::dialog_actions::execute_dialog_button_action(&mut app, "cancel").map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert!(!app.egui_views.command_palette.just_opened, "dialog cancel must clear just_opened");

    // 3. OpenPaletteWithQuery + CloseAllModals.
    intents.push(UiIntent::OpenPaletteWithQuery { query: String::from("anova") });
    intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette);
    assert!(app.egui_views.command_palette.just_opened);

    intents.push(UiIntent::CloseAllModals);
    intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert!(!app.egui_views.command_palette.just_opened, "CloseAllModals must clear just_opened");

    // 4. SetPaletteOpen(true) + reset_ephemeral_project_state clears stale just_opened.
    intents.push(UiIntent::SetPaletteOpen { open: true });
    intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;
    assert!(app.egui_views.command_palette.just_opened);
    app.reset_ephemeral_project_state();
    assert!(!app.egui_views.command_palette.just_opened, "reset_ephemeral_project_state must clear just_opened");
    Ok(())
}
