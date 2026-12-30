use super::*;
use crate::i18n;
use curvebook_doc::{
    DataSetColumn, DataSheet, GraphSheet, InfoSheet, LayoutSheet, LayoutSpec, ProjectDocument, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_engine::Session;

fn make_test_app_with_rich_doc() -> UiApp {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4).expect("xy table");
    xy.data_sets[0] = DataSetColumn::new("Control Buffer", 4, 1).expect("col 0");
    xy.data_sets[1] = DataSetColumn::new("Drug Concentration (µM)", 4, 1).expect("col 1");
    let mut extra_cols = vec![
        DataSetColumn::new("Dose Alpha", 4, 1).expect("col 2"),
        DataSetColumn::new("Dose Beta", 4, 1).expect("col 3"),
        DataSetColumn::new("Dose Gamma", 4, 1).expect("col 4"),
        DataSetColumn::new("Dose Delta", 4, 1).expect("col 5"),
    ];
    xy.data_sets.append(&mut extra_cols);
    let data_sheet = DataSheet::new("data-1", "Enzyme Assay", TableArchetype::Xy(xy)).expect("data sheet");

    let info_sheet = InfoSheet::new_preseeded("info-1", "Lab Notes").expect("info sheet");
    let mut graph_sheet = GraphSheet::new_uninitialized_for_data("graph-1", &data_sheet).expect("graph sheet");
    graph_sheet.title = String::from("Enzyme Kinetics Curve");
    let layout_sheet = LayoutSheet::new("layout-1", "Figure 1 Panel", LayoutSpec::default()).expect("layout sheet");

    let mut doc = ProjectDocument::default();
    doc.data_sheets.push(data_sheet);
    doc.info_sheets.push(info_sheet);
    doc.graph_sheets.push(graph_sheet);
    doc.layout_sheets.push(layout_sheet);
    UiApp::from_session(Session::from_document(doc))
}

#[test]
fn parse_scoped_query_handles_all_prefixes_and_whitespace() {
    assert_eq!(parse_scoped_query("  hello world  "), (SearchScopeFilter::All, "hello world"));
    assert_eq!(parse_scoped_query("@Enzyme"), (SearchScopeFilter::Sheets, "Enzyme"));
    assert_eq!(parse_scoped_query("  @  Enzyme  "), (SearchScopeFilter::Sheets, "Enzyme"));
    assert_eq!(parse_scoped_query("=anova"), (SearchScopeFilter::AnalysesAndEquations, "anova"));
    assert_eq!(parse_scoped_query(">undo"), (SearchScopeFilter::Commands, "undo"));
    assert_eq!(parse_scoped_query("#Dose"), (SearchScopeFilter::Columns, "Dose"));
    assert_eq!(parse_scoped_query("#"), (SearchScopeFilter::Columns, ""));
}

#[test]
fn fuzzy_match_scoring_hierarchy_and_valid_spans() {
    let exact = fuzzy_match_with_spans("ANOVA", "ANOVA").expect("exact");
    let prefix = fuzzy_match_with_spans("ANOVA", "ANOVA One-Way").expect("prefix");
    let word_boundary = fuzzy_match_with_spans("ANOVA", "One-way ANOVA").expect("word boundary");
    let mid_substring = fuzzy_match_with_spans("nova", "Supernova").expect("substring");
    let fuzzy = fuzzy_match_with_spans("owa", "One-way ANOVA").expect("fuzzy");

    assert_eq!(exact.0, 10_000);
    assert_eq!(prefix.0, 5_000);
    assert!(exact.0 > prefix.0);
    assert!(prefix.0 > word_boundary.0);
    assert!(word_boundary.0 > mid_substring.0);
    assert!(mid_substring.0 > fuzzy.0);

    assert_eq!(exact.1, vec![0..5]);
    assert_eq!(prefix.1, vec![0..5]);
    assert_eq!(word_boundary.1, vec![8..13]);
    assert_eq!(mid_substring.1, vec![5..9]);
    assert!(!fuzzy.1.is_empty());
    for span in &fuzzy.1 {
        assert!("One-way ANOVA".is_char_boundary(span.start));
        assert!("One-way ANOVA".is_char_boundary(span.end));
    }
}

#[test]
fn fuzzy_match_handles_arbitrary_unicode_without_panicking() {
    // Multi-byte UTF-8 (µ, Ω, CJK, emoji) and case-expanding characters (İ -> i + combining dot).
    let hay = "µM Concentration — İstanbul 🔬";
    let (score, spans) = fuzzy_match_with_spans("µm", hay).expect("micro prefix");
    assert_eq!(score, 5_000);
    assert_eq!(spans, vec![0..3]);
    assert_eq!(hay.get(spans[0].clone()), Some("µM"));

    let (_, istanbul_spans) = fuzzy_match_with_spans("i\u{307}stanbul", hay).expect("dotted I");
    for span in &istanbul_spans {
        assert!(hay.is_char_boundary(span.start));
        assert!(hay.is_char_boundary(span.end));
        assert!(hay.get(span.clone()).is_some());
    }

    let (_, emoji_spans) = fuzzy_match_with_spans("🔬", hay).expect("emoji");
    assert_eq!(hay.get(emoji_spans[0].clone()), Some("🔬"));

    assert!(fuzzy_match_with_spans("xyz", hay).is_none());
    assert!(fuzzy_match_with_spans("a", "").is_none());
}

#[test]
fn ghost_completion_handles_prefixes_case_insensitivity_and_unicode() {
    let item = UnifiedSearchItem {
        kind: UnifiedSearchKind::Equation,
        title: String::from("Michaelis-Menten"),
        subtitle: String::new(),
        category_badge: String::from("Enzyme Kinetics"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 5_000,
        action: UnifiedSearchAction::OpenEquation { equation_id: String::from("michaelis_menten") },
        completion_text: String::from("Michaelis-Menten"),
    };

    assert_eq!(compute_ghost_completion("mic", Some(&item)).as_deref(), Some("haelis-Menten"));
    assert_eq!(compute_ghost_completion("=MIC", Some(&item)).as_deref(), Some("haelis-Menten"));
    assert_eq!(compute_ghost_completion("=  mic", Some(&item)).as_deref(), Some("haelis-Menten"));
    assert_eq!(compute_ghost_completion("Michaelis-Menten", Some(&item)), None);
    assert_eq!(compute_ghost_completion("mic ", Some(&item)), None);
    assert_eq!(compute_ghost_completion("mm", Some(&item)), None);
    assert_eq!(compute_ghost_completion("", Some(&item)), None);
    assert_eq!(compute_ghost_completion("=", Some(&item)), None);
    assert_eq!(compute_ghost_completion("mic", None), None);

    let unicode_item = UnifiedSearchItem { completion_text: String::from("µM Dose Response"), ..item };
    assert_eq!(compute_ghost_completion("#µm ", Some(&unicode_item)).as_deref(), Some("Dose Response"));
}

#[test]
fn search_recents_deduplicates_and_caps_at_eight() {
    let mut recents = SearchRecents::new();
    for idx in 0..10 {
        let item = UnifiedSearchItem {
            kind: UnifiedSearchKind::Command,
            title: format!("Cmd {idx}"),
            subtitle: String::new(),
            category_badge: String::from("Command"),
            shortcut: String::new(),
            match_spans: Vec::new(),
            enabled: true,
            score: 100,
            action: UnifiedSearchAction::RunCommand { command_id: format!("cmd.{idx}"), is_ui_command: true },
            completion_text: format!("Cmd {idx}"),
        };
        recents.record(&item);
    }
    assert_eq!(recents.len(), MAX_SEARCH_RECENTS);
    assert_eq!(recents.items()[0].title, "Cmd 9");
    assert_eq!(recents.items()[7].title, "Cmd 2");

    // Recording an existing item moves it to the front without increasing length.
    let repeat = UnifiedSearchItem {
        kind: UnifiedSearchKind::Command,
        title: String::from("Cmd 4"),
        subtitle: String::new(),
        category_badge: String::from("Command"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 100,
        action: UnifiedSearchAction::RunCommand { command_id: String::from("cmd.4"), is_ui_command: true },
        completion_text: String::from("Cmd 4"),
    };
    recents.record(&repeat);
    assert_eq!(recents.len(), MAX_SEARCH_RECENTS);
    assert_eq!(recents.items()[0].title, "Cmd 4");
    assert_eq!(recents.items().iter().filter(|e| e.title == "Cmd 4").count(), 1);
}

#[test]
fn query_unified_indexes_sheets_analyses_equations_columns_and_commands() {
    let app = make_test_app_with_rich_doc();
    let recents = SearchRecents::new();

    // @ Sheets scope
    let sheets = query_unified(&app, "@Enzyme", 20, &recents);
    assert!(!sheets.is_empty());
    assert!(sheets.iter().all(|i| i.kind == UnifiedSearchKind::Sheet));
    assert!(sheets.iter().any(|i| i.title == "Enzyme Assay"));
    assert!(sheets.iter().any(|i| i.title == "Enzyme Kinetics Curve"));

    // = Analyses & Equations scope
    let eqs = query_unified(&app, "=michaelis", 20, &recents);
    assert!(!eqs.is_empty());
    assert!(eqs.iter().all(|i| matches!(i.kind, UnifiedSearchKind::Analysis | UnifiedSearchKind::Equation)));
    assert!(eqs.iter().any(|i| matches!(&i.action, UnifiedSearchAction::OpenEquation { equation_id } if equation_id == "michaelis_menten")));

    let analyses = query_unified(&app, "=anova", 20, &recents);
    assert!(analyses.iter().any(|i| matches!(i.action, UnifiedSearchAction::OpenAnalysis { catalog_id: "stats.one_way_anova" })));

    // > Commands scope
    let cmds = query_unified(&app, ">undo", 20, &recents);
    assert!(!cmds.is_empty());
    assert!(cmds.iter().all(|i| i.kind == UnifiedSearchKind::Command));
    assert!(cmds.iter().any(|i| matches!(&i.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "edit.undo")));

    // # Columns scope (uncapped: all 4 "Dose *" columns returned)
    let cols = query_unified(&app, "#Dose", 20, &recents);
    assert_eq!(cols.len(), 4);
    assert!(cols.iter().all(|i| i.kind == UnifiedSearchKind::Column));
}

#[test]
fn query_unified_caps_columns_in_unfiltered_mode_and_requires_two_chars() {
    let app = make_test_app_with_rich_doc();
    let recents = SearchRecents::new();

    // 1-char unfiltered query must not include columns.
    let one_char = query_unified(&app, "D", 100, &recents);
    assert!(one_char.iter().all(|i| i.kind != UnifiedSearchKind::Column));

    // 2+ char unfiltered query caps column hits at MAX_UNFILTERED_COLUMN_RESULTS (3), even
    // though 4 columns match "Dose".
    let unfiltered = query_unified(&app, "Dose", 100, &recents);
    let col_count = unfiltered.iter().filter(|i| i.kind == UnifiedSearchKind::Column).count();
    assert_eq!(col_count, MAX_UNFILTERED_COLUMN_RESULTS);
}

#[test]
fn query_unified_empty_query_surfaces_recents_first_and_deduplicates() {
    let app = make_test_app_with_rich_doc();
    let mut recents = SearchRecents::new();

    let sheet_hits = query_unified(&app, "@Lab Notes", 5, &recents);
    let lab_notes = sheet_hits.first().expect("Lab Notes sheet");
    recents.record(lab_notes);

    let empty_hits = query_unified(&app, "", 12, &recents);
    assert!(!empty_hits.is_empty());
    assert_eq!(empty_hits[0].kind, UnifiedSearchKind::Recent);
    assert_eq!(empty_hits[0].title, "Lab Notes");

    // Ensure Lab Notes is not duplicated later in the default list.
    let lab_count = empty_hits.iter().filter(|i| i.action == lab_notes.action).count();
    assert_eq!(lab_count, 1);
}

#[test]
fn query_unified_surfaces_exact_aoe_easter_eggs_only_on_exact_match() {
    let app = make_test_app_with_rich_doc();
    let recents = SearchRecents::new();

    for (query, expected_egg, expected_msg) in [
        ("Cheese Steak Jimmy's", SearchEasterEgg::ConferencePizza, "+1000 conference pizza"),
        ("robin hood", SearchEasterEgg::GrantFunding, "+1000 grant funding"),
        ("  LUMBERJACK ", SearchEasterEgg::LogTransformedAxes, "+1000 log-transformed axes"),
        ("rock on", SearchEasterEgg::DegreesOfFreedom, "+1000 degrees of freedom"),
    ] {
        let hits = query_unified(&app, query, 10, &recents);
        assert!(!hits.is_empty(), "expected hit for `{query}`");
        assert_eq!(hits[0].title, expected_msg);
        assert_eq!(hits[0].action, UnifiedSearchAction::EasterEgg(expected_egg));
    }

    // Partial queries must never surface easter egg rows.
    for partial in ["cheese", "robin", "lumber", "rock"] {
        let hits = query_unified(&app, partial, 20, &recents);
        assert!(hits.iter().all(|i| !matches!(i.action, UnifiedSearchAction::EasterEgg(_))), "partial `{partial}` should not match");
    }
}

#[test]
fn ghost_completion_returns_none_on_typo_hits() {
    let item = UnifiedSearchItem {
        kind: UnifiedSearchKind::Analysis,
        title: String::from("Kaplan–Meier Survival Analysis"),
        subtitle: String::new(),
        category_badge: String::from("Survival"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 200,
        action: UnifiedSearchAction::OpenAnalysis { catalog_id: "stats.survival_km" },
        completion_text: String::from("Kaplan–Meier Survival Analysis"),
    };
    assert_eq!(compute_ghost_completion("kaplen", Some(&item)), None);
    assert_eq!(compute_ghost_completion("=kaplen", Some(&item)), None);
    assert_eq!(compute_ghost_completion("kap", Some(&item)).as_deref(), Some("lan–Meier Survival Analysis"));
}

#[test]
fn query_unified_scientific_probes_active_sheet_boost_and_localized_zh() {
    let mut app = make_test_app_with_rich_doc();
    let recents = SearchRecents::new();

    // Typo, diacritic, punctuation, and reordered/cross-field probes.
    for (query, expected_id) in [
        ("=kaplen", "stats.survival_km"),
        ("=shapro", "stats.descriptive"),
        ("=dagostino", "stats.descriptive"),
        ("=anova repeated", "stats.one_way_anova"),
        ("=paired t", "stats.two_group"),
        ("=ttest", "stats.two_group"),
        ("=ic50", "fit.nonlinear"),
        ("=chi2", "stats.contingency"),
    ] {
        let hits = query_unified(&app, query, 20, &recents);
        assert!(
            hits.iter().any(|i| matches!(i.action, UnifiedSearchAction::OpenAnalysis { catalog_id } if catalog_id == expected_id)),
            "expected analysis `{expected_id}` for `{query}`"
        );
    }

    // Equation typo & cross-field probes.
    let eq_typo = query_unified(&app, "=michelis", 20, &recents);
    assert!(eq_typo.iter().any(|i| matches!(&i.action, UnifiedSearchAction::OpenEquation { equation_id } if equation_id == "michaelis_menten")));

    let eq_cross = query_unified(&app, "=log inhibition", 20, &recents);
    assert!(eq_cross.iter().any(|i| i.kind == UnifiedSearchKind::Equation));

    // Active-sheet compatibility boost: active sheet is XY (`data-1`), so XY-compatible
    // analyses get boosted while incompatible analyses (like Kaplan–Meier) remain searchable.
    let km_hits = query_unified(&app, "=kaplan", 20, &recents);
    assert!(km_hits.iter().any(|i| matches!(i.action, UnifiedSearchAction::OpenAnalysis { catalog_id: "stats.survival_km" })));

    // Chinese localized analysis search + mixed English.
    app.locale = String::from("zh-CN");
    let zh_hits = query_unified(&app, "=方差分析", 20, &recents);
    assert!(zh_hits.iter().any(|i| matches!(i.action, UnifiedSearchAction::OpenAnalysis { catalog_id: "stats.one_way_anova" })));
    let mixed_hits = query_unified(&app, "=单因素 ANOVA", 20, &recents);
    assert!(mixed_hits.iter().any(|i| matches!(i.action, UnifiedSearchAction::OpenAnalysis { catalog_id: "stats.one_way_anova" })));
}

#[test]
fn all_43_analyses_and_all_builtin_equations_have_bilingual_aliases_and_catalog_synonyms() {
    assert_eq!(ANALYSIS_CATALOG.len(), 43, "expected 43 entries in ANALYSIS_CATALOG");
    for entry in ANALYSIS_CATALOG {
        assert!(!analysis_english_aliases(entry.id).is_empty(), "analysis `{}` missing canonical English aliases", entry.id);
        for &loc in i18n::LOCALES {
            let syns = analysis_localized_synonyms(loc, entry.id);
            assert!(!syns.is_empty(), "analysis `{}` missing localized syn.{} in locale `{loc}`", entry.id, entry.id);
        }
    }

    let equations = cached_builtin_equations();
    assert!(equations.len() >= 160, "expected full built-in equation library, got {}", equations.len());
    for eq in equations {
        assert!(!equation_english_aliases(&eq.id, eq.category).is_empty(), "equation `{}` missing canonical English aliases", eq.id);
        for &loc in i18n::LOCALES {
            let (fam, cat) = equation_localized_synonyms(loc, &eq.id, eq.category);
            assert!(!fam.is_empty() || !cat.is_empty(), "equation `{}` ({:?}) missing localized syn.eq.* in locale `{loc}`", eq.id, eq.category);
        }
    }
}

#[test]
fn issue_cb868_unified_query_cache_recomputes_only_when_inputs_change() {
    let mut app = make_test_app_with_rich_doc();
    let recents = SearchRecents::new();
    let mut cache = UnifiedQueryCache::default();
    let first = cache.query(&app, "Enzyme", 10, &recents).to_vec();
    let again = cache.query(&app, "Enzyme", 10, &recents).to_vec();
    assert_eq!(first, again);
    assert_eq!(cache.computations, 1, "identical frame inputs must hit the cache");
    let _ = cache.query(&app, "Enzym", 10, &recents);
    assert_eq!(cache.computations, 2, "a changed query must recompute");
    app.locale = String::from("de");
    let _ = cache.query(&app, "Enzym", 10, &recents);
    assert_eq!(cache.computations, 3, "a changed locale must recompute");
}

#[test]
fn cb_1155_rebinding_a_shortcut_refreshes_cached_search_rows_without_a_document_edit() {
    let mut app = make_test_app_with_rich_doc();
    let recents = SearchRecents::new();
    let mut cache = UnifiedQueryCache::default();
    let undo_shortcut = |items: &[UnifiedSearchItem]| {
        items
            .iter()
            .find(|i| matches!(&i.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "edit.undo"))
            .map(|i| i.shortcut.clone())
    };
    let before = undo_shortcut(&cache.query(&app, ">undo", 10, &recents)).expect("undo row");
    let seq = app.mutation_seq();
    // Applying Preferences replaces the registry without a document mutation.
    let mut staged = app.shortcuts.clone();
    staged.set_shortcut("edit.undo", "Ctrl+Alt+Shift+F9").expect("rebind undo");
    app.shortcuts = staged;
    assert_eq!(app.mutation_seq(), seq);
    let after = undo_shortcut(&cache.query(&app, ">undo", 10, &recents)).expect("undo row");
    assert_ne!(after, before, "cached row must show the rebound shortcut, not `{before}`");
    assert_eq!(Some(after), undo_shortcut(&query_unified(&app, ">undo", 10, &recents)), "cache must match an uncached query");
}

#[test]
fn query_cache_invalidates_on_pending_studio_edit_and_refreshes_recent_metadata() {
    use crate::egui_shell::trailing_studio::{GraphStudioTab, PendingStudioEdit, PendingStudioEditOp, StudioContextSurface, StudioEditContextKey};

    let mut app = make_test_app_with_rich_doc();
    let mut recents = SearchRecents::new();
    let mut cache = UnifiedQueryCache::default();

    // Record a sheet and a command into SearchRecents.
    let sheet_item = query_unified(&app, "@Enzyme", 10, &recents)
        .into_iter()
        .find(|i| matches!(&i.action, UnifiedSearchAction::ActivateSheet(id) if id.as_str() == "data-1"))
        .expect("sheet hit");
    recents.record(&sheet_item);
    let undo_item = query_unified(&app, ">undo", 10, &recents)
        .into_iter()
        .find(|i| matches!(&i.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "edit.undo"))
        .expect("undo hit");
    recents.record(&undo_item);

    // 1. Renaming a sheet, changing locale, and rebinding a shortcut refresh Recent rows live.
    app.execute_command("sheet.rename", serde_json::json!({ "sheet_id": "data-1", "title": "Renamed Kinetics" })).expect("rename sheet");
    app.locale = String::from("de");
    app.shortcuts.set_shortcut("edit.undo", "Ctrl+Alt+F8").expect("rebind undo");
    let empty_rows = cache.query(&app, "", 10, &recents);
    let recent_sheet =
        empty_rows.iter().find(|i| matches!(&i.action, UnifiedSearchAction::ActivateSheet(id) if id.as_str() == "data-1")).expect("recent sheet row");
    assert_eq!(recent_sheet.title, "Renamed Kinetics", "recent sheet title must reflect live rename");
    let recent_undo = empty_rows
        .iter()
        .find(|i| matches!(&i.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "edit.undo"))
        .expect("recent undo row");
    assert_eq!(recent_undo.shortcut, "Ctrl+Alt+F8", "recent command shortcut must reflect live binding");
    assert_eq!(recent_undo.title, crate::i18n::tr("de", "menu.edit.undo"), "recent command label must reflect live locale");

    // 2. Staging a pending studio edit flips `edit.undo`/`edit.redo` enablement without bumping `mutation_seq`.
    let mut app2 = make_test_app_with_rich_doc();
    assert_eq!(app2.session().undo_depth(), 0);
    let recents2 = SearchRecents::new();
    let mut cache2 = UnifiedQueryCache::default();
    let undo_enabled_before = cache2
        .query(&app2, ">undo", 10, &recents2)
        .iter()
        .find(|i| matches!(&i.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "edit.undo"))
        .map(|i| i.enabled);
    assert_eq!(undo_enabled_before, Some(false));

    let seq_before = app2.mutation_seq();
    let graph_id = curvebook_doc::SheetId::new("graph-1");
    let cur_gap = app2.document().graph_sheet(&graph_id).expect("graph-1").spec.heatmap_labels.cell_gap_pt;
    let next_gap = if (cur_gap - 5.0).abs() < 0.1 { 6.0 } else { 5.0 };
    app2.egui_views.trailing_studio.buffered.pending_edit = Some(PendingStudioEdit {
        control_id: "graph.heatmap_cell_gap",
        context: StudioEditContextKey {
            target_sheet_id: Some(graph_id.clone()),
            surface: StudioContextSurface::GraphInspector,
            graph_tab: GraphStudioTab::Data,
            series_index: 0,
            apply_all_series: false,
            axis_target: 1,
            axis_segment: 0,
        },
        op: PendingStudioEditOp::GraphSpec { sheet_id: graph_id, field: "heatmap_cell_gap", value: next_gap, anchor: cur_gap },
        last_input_time: 0.0,
        is_stepper: true,
        flush_failed_once: false,
        reset_timer_on_next_frame: false,
    });
    assert_eq!(app2.mutation_seq(), seq_before, "pending studio edit does not bump mutation_seq");
    assert!(app2.egui_views.trailing_studio.has_effective_pending_edit(app2.document()));
    let undo_enabled_after = cache2
        .query(&app2, ">undo", 10, &recents2)
        .iter()
        .find(|i| matches!(&i.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "edit.undo"))
        .map(|i| i.enabled);
    assert_eq!(undo_enabled_after, Some(true), "UnifiedQueryCache must invalidate on pending studio edit");
}

#[test]
fn query_unified_discovers_nonlinear_interpolation_and_one_sample_aliases() {
    let mut app = make_test_app_with_rich_doc();
    let recents = SearchRecents::new();

    for locale in ["en", "de"] {
        app.locale = locale.to_owned();
        for (query, expected_id) in [
            ("=interpolate", "fit.nonlinear"),
            ("=interpolation", "fit.nonlinear"),
            ("=standard curve", "fit.nonlinear"),
            ("=interpolate unknowns", "fit.nonlinear"),
            ("=one-sample wilcoxon", "stats.two_group"),
            ("=one-sample ratio t", "stats.two_group"),
            ("=one-sample test", "stats.two_group"),
        ] {
            let hits = query_unified(&app, query, 30, &recents);
            assert!(
                hits.iter().any(|i| matches!(i.action, UnifiedSearchAction::OpenAnalysis { catalog_id } if catalog_id == expected_id)),
                "[{locale}] expected analysis `{expected_id}` for `{query}`"
            );
        }
    }
}

#[test]
fn analyze_dialog_discoverability_keywords_stay_searchable() {
    use curvebook_doc::TableKind;

    use crate::dialogs_canvas::AnalyzeDialogState;

    for &(tk, kw, expected_id) in &[
        (TableKind::Xy, "interpolate", "fit.nonlinear"),
        (TableKind::Xy, "standard curve", "fit.nonlinear"),
        (TableKind::Column, "one-sample wilcoxon", "stats.two_group"),
        (TableKind::Xy, "xy correlation", "stats.corr_matrix"),
    ] {
        let az = AnalyzeDialogState { source_table_kind: Some(tk), search_query: kw.to_owned(), ..Default::default() };
        assert!(az.ordered_matching_entries().iter().any(|i| i.id == expected_id), "expected `{expected_id}` for `{kw}` on {tk:?}");
    }
}

#[test]
fn f26b_recents_and_quick_search_track_info_constant_selection_and_overlays() {
    use curvebook_doc::{ConstantValue, InfoConstant, InfoSheet, ProjectDocument, SheetId};
    use curvebook_engine::Session;

    let mut doc = ProjectDocument::new("Info Search").expect("doc");
    let mut info = InfoSheet::new_preseeded("info-1", "Info 1").expect("info");
    info.constants = vec![InfoConstant::new("Alpha", ConstantValue::Number(1.0), None).expect("c1")];
    doc.add_info_sheet(info).expect("add info");
    doc.select_in_navigator(&SheetId::new("info-1")).expect("select info-1");
    let mut app = crate::UiApp::from_session(Session::from_document(doc));

    let mut recents = SearchRecents::new();
    recents.record(&UnifiedSearchItem {
        kind: UnifiedSearchKind::Command,
        title: String::from("Remove Constant"),
        subtitle: String::from("Change / Remove Constant"),
        category_badge: String::from("Command"),
        shortcut: String::new(),
        match_spans: Vec::new(),
        enabled: true,
        score: 100,
        action: UnifiedSearchAction::RunCommand { command_id: String::from("ui.info.removeConstant"), is_ui_command: true },
        completion_text: String::from("Remove Constant"),
    });

    let find_enabled = |items: &[UnifiedSearchItem]| {
        items
            .iter()
            .find(|i| matches!(&i.action, UnifiedSearchAction::RunCommand { command_id, .. } if command_id == "ui.info.removeConstant"))
            .map(|i| i.enabled)
    };

    let mut cache = UnifiedQueryCache::default();
    // Unselected Info sheet: both recents query and inline Quick Search must report disabled.
    assert_eq!(find_enabled(&cache.query(&app, "", 10, &recents)), Some(false));
    let live_unselected = crate::egui_shell::top_chrome::TopChromeLiveViews::from_app_and_views(&app, &app.egui_views);
    assert_eq!(find_enabled(&crate::egui_shell::top_chrome::query_inline_search_items(&app, live_unselected, &mut cache, "", &recents)), Some(false));

    // Selecting row 0 must immediately enable in recents and inline Quick Search (even with views moved out).
    app.egui_views.info_view.select_row_for_sheet(&SheetId::new("info-1"), 0);
    assert_eq!(find_enabled(&cache.query(&app, "", 10, &recents)), Some(true));
    let live_selected = crate::egui_shell::top_chrome::TopChromeLiveViews::from_app_and_views(&app, &app.egui_views);
    let moved_views = std::mem::take(&mut app.egui_views);
    assert_eq!(find_enabled(&crate::egui_shell::top_chrome::query_inline_search_items(&app, live_selected, &mut cache, "", &recents)), Some(true));
    app.egui_views = moved_views;

    // Portfolio Gallery overlay disables ui.info.removeConstant even when row 0 is selected.
    app.nav.gallery.open = true;
    assert_eq!(find_enabled(&cache.query(&app, "", 10, &recents)), Some(false));
    let live_overlay = crate::egui_shell::top_chrome::TopChromeLiveViews::from_app_and_views(&app, &app.egui_views);
    assert_eq!(find_enabled(&crate::egui_shell::top_chrome::query_inline_search_items(&app, live_overlay, &mut cache, "", &recents)), Some(false));
}
