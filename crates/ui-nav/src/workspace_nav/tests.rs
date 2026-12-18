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
