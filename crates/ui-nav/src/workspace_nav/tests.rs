use super::*;
use curvebook_doc::{AnalysisKind, AnalysisSpec, GraphSpec, InfoSheet, LayoutSheet, LayoutSpec};

#[test]
fn duplicate_titles_get_disambiguation_subtitles_and_family_propagation() {
    let mut doc = ProjectDocument::new("dup-test").unwrap();
    let mut d1 = ColumnTable::new(ColumnDesignHint::default(), 2, 3).unwrap();
    d1.data_sets.get_mut(0).expect("d1 col 0").title = String::from("Ctrl");
    d1.data_sets.get_mut(1).expect("d1 col 1").title = String::from("Drug");
    let ds1 = DataSheet::new(SheetId::from("d1"), "Cohort A", TableArchetype::Column(d1)).unwrap();

    let d2 = ColumnTable::new(ColumnDesignHint::default(), 3, 5).unwrap();
    let ds2 = DataSheet::new(SheetId::from("d2"), "Cohort B", TableArchetype::Column(d2)).unwrap();

    let g1_spec = GraphSpec::default_for_data_sheet(&ds1);
    let gs1 = GraphSheet {
        id: SheetId::from("g1"),
        title: String::from("Summary"),
        initialized: true,
        spec: g1_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let mut g2_spec = GraphSpec::default_for_data_sheet(&ds2);
    g2_spec.series.get_mut(0).expect("g2 series 0").gdo = GraphicalDataObject::Violin {
        fill_color: Rgba8::rgb(100, 120, 200),
        stroke_color: Rgba8::BLACK,
        clip_to_observed_range: true,
        show_median_and_quartiles: true,
        half_violin_with_points: false,
    };
    let gs2 = GraphSheet {
        id: SheetId::from("g2"),
        title: String::from("Summary"),
        initialized: true,
        spec: g2_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };

    let mut rs1 = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::OneWayAnova(Default::default())).unwrap()).unwrap();
    rs1.analysis.custom_title = Some(String::from("Comparison"));
    let mut rs2 = ResultSheet::new(AnalysisSpec::new("r2", "d2", AnalysisKind::OneWayAnova(Default::default())).unwrap()).unwrap();
    rs2.analysis.custom_title = Some(String::from("comparison "));

    let info1 = InfoSheet::new_preseeded("i1", "Cohort A").unwrap();
    let mut ls1 = LayoutSheet::new("l1", "Panel", LayoutSpec::default()).unwrap();
    ls1.spec.grid_template = None;

    doc.data_sheets.extend([ds1, ds2]);
    doc.graph_sheets.extend([gs1, gs2]);
    doc.result_sheets.extend([rs1, rs2]);
    doc.info_sheets.push(info1);
    doc.layout_sheets.push(ls1);
    doc.active_sheet_id = Some(SheetId::from("d1"));
    doc.family_anchor_sheet_id = Some(SheetId::from("d1"));

    let mut nav = WorkspaceNavState::default();
    nav.sync_from_document(&doc);

    let g1_entry = nav.all_entries.iter().find(|e| e.sheet_id.as_str() == "g1").unwrap();
    let g2_entry = nav.all_entries.iter().find(|e| e.sheet_id.as_str() == "g2").unwrap();
    assert!(g1_entry.has_duplicate_title);
    assert!(g2_entry.has_duplicate_title);
    assert_ne!(g1_entry.subtitle, g2_entry.subtitle);
    assert!(g1_entry.subtitle.as_deref().unwrap().contains("Cohort A"));
    assert!(g2_entry.subtitle.as_deref().unwrap().contains("Cohort B"));
    assert!(g2_entry.subtitle.as_deref().unwrap().contains("Violin"));

    let r1_entry = nav.all_entries.iter().find(|e| e.sheet_id.as_str() == "r1").unwrap();
    let r2_entry = nav.all_entries.iter().find(|e| e.sheet_id.as_str() == "r2").unwrap();
    assert!(r1_entry.has_duplicate_title);
    assert!(r2_entry.has_duplicate_title);
    assert!(r1_entry.subtitle.as_deref().unwrap().starts_with("From Cohort A"));
    assert!(r2_entry.subtitle.as_deref().unwrap().starts_with("From Cohort B"));

    // Family nodes inherit subtitle + has_duplicate_title
    let fam_g1 = nav.family_nodes.iter().find(|n| n.sheet_id.as_str() == "g1").unwrap();
    assert!(fam_g1.has_duplicate_title);
    assert_eq!(fam_g1.subtitle, g1_entry.subtitle);

    // Search query matches subtitles cleanly
    nav.set_search_query("Violin", &doc);
    assert!(nav.entries.iter().any(|e| e.sheet_id.as_str() == "g2"));
    assert!(!nav.entries.iter().any(|e| e.sheet_id.as_str() == "g1"));
}

#[test]
fn graph_subtitle_omits_redundant_title_and_collision_suffixes_stay_distinct() {
    let mut doc = ProjectDocument::new("collision-test").unwrap();
    let ds1 = DataSheet::new(SheetId::from("d1"), "Data 1", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 3, 2).unwrap())).unwrap();
    let ds2 = DataSheet::new(SheetId::from("d2"), "Data 1", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 3, 2).unwrap())).unwrap();
    let gs_same = GraphSheet {
        id: SheetId::from("g_same"),
        title: String::from("Data 1"),
        initialized: true,
        spec: GraphSpec::default_for_data_sheet(&ds1),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.data_sheets.extend([ds1, ds2]);
    doc.graph_sheets.push(gs_same);

    let map = compute_sheet_disambiguation(&doc);
    let d1 = &map[&SheetId::from("d1")];
    let d2 = &map[&SheetId::from("d2")];
    assert!(d1.has_duplicate_title);
    assert!(d2.has_duplicate_title);
    assert_ne!(d1.subtitle, d2.subtitle);
    assert_eq!(map[&SheetId::from("g_same")].subtitle.as_deref(), Some("XY"));
}

#[test]
fn sample_fixture_instructional_notes_cover_all_nine_fixtures() {
    assert_eq!(SAMPLE_FIXTURES.len(), 9);
    for fixture in SAMPLE_FIXTURES {
        let note = sample_fixture_instructional_note(fixture.id).unwrap_or_else(|| panic!("missing instructional note for fixture `{}`", fixture.id));
        assert!(!note.trim().is_empty(), "empty instructional note for `{}`", fixture.id);
        assert!(note.contains("Suggested next step:"), "guidance for `{}` should include actionable next step", fixture.id);
    }
    assert_eq!(sample_fixture_instructional_note("nonexistent-fixture"), None);
}

#[test]
fn cuc_11_imported_stale_and_empty_histogram_status_badges() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, DescriptiveSpec, GraphKind, ResultStatus};

    let mut doc = ProjectDocument::new("nav-badges").unwrap();
    let ds = DataSheet::new(SheetId::from("d1"), "Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 3, 2).unwrap())).unwrap();
    let mut rs = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    rs.status = ResultStatus::ImportedStale;
    let mut hist_spec = GraphSpec::default_for_data_sheet(&ds);
    hist_spec.kind = GraphKind::Histogram;
    hist_spec.series.clear();
    hist_spec.annotations.clear();
    let hist = GraphSheet {
        id: SheetId::from("g-hist"),
        title: String::from("Histogram"),
        initialized: true,
        spec: hist_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.data_sheets.push(ds);
    doc.result_sheets.push(rs);
    doc.graph_sheets.push(hist);

    assert!(result_is_warning_or_stale(doc.result_sheets.first().expect("r1")));
    assert!(!graph_is_warning_or_stale(&doc, doc.graph_sheets.first().expect("g-hist")));
}

#[test]
fn frozen_stale_imported_badge_ancestor_expand_and_unicode_sort() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, DescriptiveSpec, ResultStatus};

    let mut doc = ProjectDocument::new("hv-nav-suite").unwrap();
    let d1 = DataSheet::new(SheetId::from("d1"), "Über", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 2).unwrap())).unwrap();
    let d2 = DataSheet::new(SheetId::from("d2"), "alpha", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 2).unwrap())).unwrap();
    let mut r_frozen_stale =
        ResultSheet::new(AnalysisSpec::new("r-fs", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    r_frozen_stale.status = ResultStatus::FrozenStale;
    r_frozen_stale.frozen = true;

    let mut r_imported =
        ResultSheet::new(AnalysisSpec::new("r-imp", "d2", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    r_imported.status = ResultStatus::Imported;

    let mut r_frozen_fresh =
        ResultSheet::new(AnalysisSpec::new("r-frz", "d2", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    r_frozen_fresh.status = ResultStatus::UpToDate;
    r_frozen_fresh.frozen = true;

    let d3 = DataSheet::new(SheetId::from("d3"), "äpfel", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 2).unwrap())).unwrap();

    let mut g_dep = GraphSheet {
        id: SheetId::from("g-dep"),
        title: String::from("Dependent Graph"),
        initialized: true,
        spec: GraphSpec::default_for_data_sheet(&d1),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    g_dep.spec.series[0].source_sheet_id = SheetId::from("r-fs");

    doc.data_sheets.extend([d1, d2, d3]);
    doc.result_sheets.extend([r_frozen_stale, r_imported, r_frozen_fresh]);
    doc.graph_sheets.push(g_dep);
    doc.active_sheet_id = Some(SheetId::from("r-fs"));

    let mut nav = WorkspaceNavState { nesting_mode: NavigatorNestingMode::NestedResultsUnderData, ..WorkspaceNavState::default() };
    nav.sync_from_document(&doc);

    // FrozenStale is dirty & propagates to dependent graph; fresh Imported has Imported badge; fresh frozen has Frozen badge.
    let fs_entry = nav.all_entries.iter().find(|e| e.sheet_id.as_str() == "r-fs").unwrap();
    assert!(fs_entry.is_dirty, "FrozenStale must set is_dirty");
    assert!(fs_entry.is_frozen);
    assert!(graph_is_warning_or_stale(&doc, doc.graph_sheets.first().unwrap()), "graph referencing FrozenStale result must be stale");

    let imp_entry = nav.all_entries.iter().find(|e| e.sheet_id.as_str() == "r-imp").unwrap();
    assert!(imp_entry.badges.iter().any(|b| b.kind == NavigatorBadgeKind::Imported));
    assert!(!imp_entry.is_dirty);

    let frz_entry = nav.all_entries.iter().find(|e| e.sheet_id.as_str() == "r-frz").unwrap();
    assert!(frz_entry.is_frozen);
    assert!(frz_entry.badges.iter().any(|b| b.kind == NavigatorBadgeKind::Frozen));

    // expand_ancestors_for_sheet removes only the target's ancestors, preserving unrelated collapsed parents.
    nav.nested_collapsed_parents.insert(SheetId::from("d1"));
    nav.nested_collapsed_parents.insert(SheetId::from("d2"));
    nav.expand_ancestors_for_sheet(&SheetId::from("r-fs"));
    assert!(!nav.nested_collapsed_parents.contains(&SheetId::from("d1")));
    assert!(nav.nested_collapsed_parents.contains(&SheetId::from("d2")));

    // collect_current_family_ids traverses upstream from dependent sheet when family_nodes is empty.
    nav.family_nodes.clear();
    let fam = nav.collect_current_family_ids(&doc);
    assert!(fam.contains(&SheetId::from("r-fs")));
    assert!(fam.contains(&SheetId::from("d1")));
    assert!(fam.contains(&SheetId::from("g-dep")));

    // Unicode case-insensitive portfolio card sort (`alpha` < `äpfel` < `Über`).
    nav.gallery.open = true;
    nav.gallery.filter_folder = Some(SheetFolderKind::Data);
    nav.gallery.sort_order = GallerySortOrder::NameAsc;
    nav.sync_from_document(&doc);
    let titles: Vec<&str> = nav.gallery.cards.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, vec!["alpha", "äpfel", "Über"]);
}

#[test]
fn portfolio_current_family_filter_uses_family_anchor_sheet_id() {
    let mut doc = ProjectDocument::new("Family Anchor Test").unwrap();
    let d1 =
        DataSheet::new(SheetId::from("d1"), "Data 1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 2).unwrap())).unwrap();
    let r_sib = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::OneWayAnova(Default::default())).unwrap()).unwrap();
    let g_sib = GraphSheet {
        id: SheetId::from("g1"),
        title: String::from("Graph Sibling"),
        initialized: true,
        spec: GraphSpec::default_for_data_sheet(&d1),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let d_other =
        DataSheet::new(SheetId::from("d2"), "Unrelated Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 2).unwrap()))
            .unwrap();
    doc.data_sheets.push(d1);
    doc.data_sheets.push(d_other);
    doc.result_sheets.push(r_sib);
    doc.graph_sheets.push(g_sib);
    // Simulate clicking sibling graph `g1` in the Family pane while anchor stays pinned on `d1`.
    doc.family_anchor_sheet_id = Some(SheetId::from("d1"));
    doc.active_sheet_id = Some(SheetId::from("g1"));

    let mut nav = WorkspaceNavState::default();
    nav.sync_from_document(&doc);
    let cards = nav.build_gallery_cards_with(&doc, "", GallerySortOrder::NavigatorOrder, true);
    let card_ids: BTreeSet<&str> = cards.iter().map(|c| c.sheet_id.as_str()).collect();
    assert!(card_ids.contains("d1"), "anchor data sheet must be present");
    assert!(card_ids.contains("g1"), "active graph sheet must be present");
    assert!(card_ids.contains("r1"), "sibling result sheet under family anchor must remain visible");
    assert!(!card_ids.contains("d2"), "unrelated sheet must be filtered out");
}

#[test]
fn full_section_reorder_index_adjusts_downward_and_ignores_search_filtering() {
    let mut doc = ProjectDocument::new("Reorder Index Test").unwrap();
    for (id, title) in [("d1", "Alpha"), ("d2", "Beta"), ("d3", "Gamma"), ("d4", "Alpha Two")] {
        let ds =
            DataSheet::new(SheetId::from(id), title, TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 2).unwrap())).unwrap();
        doc.data_sheets.push(ds);
    }
    let g1 = GraphSheet {
        id: SheetId::from("g1"),
        title: String::from("Graph 1"),
        initialized: true,
        spec: GraphSpec::default_for_data_sheet(&doc.data_sheets[0]),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    doc.graph_sheets.push(g1);

    // Downward drag: drop `d1` (idx 0) before `d4` (idx 3) -> final 0-based index 2 (`[d2, d3, d1, d4]`).
    assert_eq!(full_section_reorder_index(&doc, &SheetId::from("d1"), &SheetId::from("d4")), Some(2));
    // Adjacent downward drag: drop `d1` (idx 0) before `d2` (idx 1) -> final 0-based index 0.
    assert_eq!(full_section_reorder_index(&doc, &SheetId::from("d1"), &SheetId::from("d2")), Some(0));
    // Upward drag: drop `d4` (idx 3) before `d2` (idx 1) -> final 0-based index 1 (`[d1, d4, d2, d3]`).
    assert_eq!(full_section_reorder_index(&doc, &SheetId::from("d4"), &SheetId::from("d2")), Some(1));
    // Filtered Navigator showing only `[d1, d4]` still resolves against full section indices (0 -> 3 => 2).
    let mut nav = WorkspaceNavState::default();
    nav.set_search_query("Alpha", &doc);
    nav.sync_from_document(&doc);
    let visible_ids: Vec<&str> = nav.folders[0].entries.iter().map(|e| e.sheet_id.as_str()).collect();
    assert_eq!(visible_ids, vec!["d1", "d4"]);
    assert_eq!(full_section_reorder_index(&doc, &SheetId::from("d1"), &SheetId::from("d4")), Some(2));
    // Same sheet, cross-section, or missing sheet -> None.
    assert_eq!(full_section_reorder_index(&doc, &SheetId::from("d1"), &SheetId::from("d1")), None);
    assert_eq!(full_section_reorder_index(&doc, &SheetId::from("d1"), &SheetId::from("g1")), None);
    assert_eq!(full_section_reorder_index(&doc, &SheetId::from("d1"), &SheetId::from("missing")), None);
}

#[test]
fn clone_pipeline_draft_gates_keep_x_values_to_xy_and_survival() {
    let mut doc = ProjectDocument::new("Clone Keep X").unwrap();
    let col_ds =
        DataSheet::new(SheetId::from("col-1"), "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 2).unwrap())).unwrap();
    let xy_ds = DataSheet::new(SheetId::from("xy-1"), "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 2).unwrap())).unwrap();
    doc.data_sheets.push(col_ds);
    doc.data_sheets.push(xy_ds);

    let mut draft = ClonePipelineDraft { source_sheet_id: Some(SheetId::from("col-1")), ..ClonePipelineDraft::default() };
    // Default draft (`keep_x_values: true`) omits `keep_x_values` when kind is unknown or non-XY/Survival.
    assert!(draft.to_command_intent().unwrap().params.get("keep_x_values").is_none());
    assert!(draft.to_command_intent_for_doc(&doc).unwrap().params.get("keep_x_values").is_none());
    draft.options.keep_x_values = false;
    for kind in TableKind::ALL {
        let intent = draft.to_command_intent_for_kind(kind).unwrap();
        let expected = matches!(kind, TableKind::Xy | TableKind::Survival);
        assert_eq!(intent.params.get("keep_x_values").is_some(), expected, "keep_x_values emission mismatch for {kind:?}");
    }
    draft.source_sheet_id = Some(SheetId::from("xy-1"));
    assert_eq!(draft.to_command_intent_for_doc(&doc).unwrap().params.get("keep_x_values"), Some(&serde_json::json!(false)));
}
