//! Schema v9 core invariants, display metadata, selection existence checks, result provenance,
//! `SubcolumnMode::MeanSd` / `MeanSem`, `SheetOrigin`, and §10.2 consolidated sheet-ID remapping.

use std::collections::BTreeMap;

use curvebook_doc::{
    AnalysisKind, AnalysisKindId, AnalysisRecomputeStrategy, AnalysisSpec, BracketLabelMode, BracketStyle, CURRENT_SCHEMA_VERSION, Cell, CellCoord,
    ColumnDesignHint, ColumnTable, CompactLetterDisplaySpec, DataSetColumn, DataSheet, DescriptiveSpec, DocError, EmbeddedTableStyle,
    EquationDisplayMode, FloatingNote, GraphAnnotation, GraphSheet, GraphSpec, GroupedTable, HookSource, ImportFilterSpec, ImportLinkSpec,
    ImportPlacementSpec, InfoSheet, InternalLinkKind, LayoutItem, LayoutSheet, LayoutSpec, LinkSource, LinkedDataRegion, MAX_DISPLAY_DECIMALS,
    MAX_TITLE_BYTES, MultipleVariablesTable, NonlinearFitSpec, NormalizeAnchor, NoteId, PairwiseBracketSpec, ParameterRule, ParameterScope,
    PowerAnalysisSpec, ProjectDocument, RectPt, RegressionOverlaySpec, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab,
    ResultTabKind, SheetCellRange, SheetId, SheetOrigin, SourceCellId, SubcolumnMode, SummarizedPoint, SummaryPointError, TableArchetype, TableKind,
    TransformAnalysisSpec, VariableColumn, XColumnMode, XyTable, remap_document_sheet_ids,
};
use curvebook_palette::Rgba8;

fn make_note(id: &str, body: &str) -> FloatingNote {
    FloatingNote {
        id: NoteId::new(id),
        fill_color: Rgba8::rgba(255, 248, 200, 255),
        bounds_pt: RectPt::new(10.0, 10.0, 120.0, 60.0),
        minimized: false,
        body_markdown: body.to_owned(),
    }
}

#[test]
fn v9_display_metadata_roundtrip_and_validation() {
    assert_eq!(CURRENT_SCHEMA_VERSION, 20);

    let mut xy = XyTable::new(SubcolumnMode::MeanSd, 1, 2).unwrap();
    xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSem };
    xy.x_cells = vec![vec![Cell::number(1.0), Cell::number(0.1)], vec![Cell::number(2.0), Cell::number(0.2)]].into();
    xy.x_subcolumn_titles = vec![String::from("X Mean"), String::from("X SEM")];
    xy.x_display_decimals = Some(3);
    xy.data_sets[0].subcolumn_titles = vec![String::from("Mean"), String::from("SD")];
    xy.data_sets[0].display_decimals = Some(MAX_DISPLAY_DECIMALS);

    let ds = DataSheet::new("xy-meta", "XY With Metadata", TableArchetype::Xy(xy)).unwrap();
    let rt: DataSheet = serde_json::from_str(&serde_json::to_string(&ds).unwrap()).unwrap();
    assert_eq!(rt, ds);

    // Invalid subcolumn_titles length rejected by validate() and serde.
    let mut bad_titles = ds.clone();
    if let TableArchetype::Xy(ref mut t) = bad_titles.archetype {
        t.data_sets[0].subcolumn_titles = vec![String::from("OnlyOne")];
    }
    assert!(matches!(bad_titles.validate(), Err(DocError::InvalidCellValue { .. })));
    assert!(serde_json::from_str::<DataSheet>(&serde_json::to_string(&bad_titles).unwrap()).is_err());

    // Invalid x_subcolumn_titles length rejected.
    let mut bad_x_titles = ds.clone();
    if let TableArchetype::Xy(ref mut t) = bad_x_titles.archetype {
        t.x_subcolumn_titles = vec![String::from("OnlyOne")];
    }
    assert!(matches!(bad_x_titles.validate(), Err(DocError::InvalidCellValue { .. })));

    // Oversized title bytes rejected.
    let mut huge_title = ds.clone();
    if let TableArchetype::Xy(ref mut t) = huge_title.archetype {
        t.data_sets[0].subcolumn_titles = vec!["a".repeat(MAX_TITLE_BYTES + 1), String::from("SD")];
    }
    assert!(matches!(huge_title.validate(), Err(DocError::TitleTooLong { .. })));

    // Display decimals > 15 rejected on DataSetColumn, XyTable.x_display_decimals, and VariableColumn.
    let mut bad_y_dec = ds.clone();
    if let TableArchetype::Xy(ref mut t) = bad_y_dec.archetype {
        t.data_sets[0].display_decimals = Some(MAX_DISPLAY_DECIMALS + 1);
    }
    assert!(matches!(bad_y_dec.validate(), Err(DocError::InvalidCellValue { .. })));
    assert!(serde_json::from_str::<DataSheet>(&serde_json::to_string(&bad_y_dec).unwrap()).is_err());

    let mut bad_x_dec = ds.clone();
    if let TableArchetype::Xy(ref mut t) = bad_x_dec.archetype {
        t.x_display_decimals = Some(16);
    }
    assert!(matches!(bad_x_dec.validate(), Err(DocError::InvalidCellValue { .. })));

    let mut mv = MultipleVariablesTable::new(1, 2).unwrap();
    mv.variables[0].display_decimals = Some(4);
    let mv_ok = DataSheet::new("mv-meta", "MV", TableArchetype::MultipleVariables(mv.clone())).unwrap();
    assert_eq!(serde_json::from_str::<DataSheet>(&serde_json::to_string(&mv_ok).unwrap()).unwrap(), mv_ok);

    mv.variables[0].display_decimals = Some(16);
    assert!(matches!(DataSheet::new("mv-bad", "MV Bad", TableArchetype::MultipleVariables(mv)), Err(DocError::InvalidCellValue { .. })));
    let _ = (DataSetColumn::new("T", 0, 1).unwrap(), VariableColumn::new("V", 0).unwrap());
}

#[test]
fn v9_active_sheet_and_family_anchor_existence_validation_and_clearing() {
    let mut doc = ProjectDocument::new("Selection Checks").unwrap();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    doc.add_data_sheet(DataSheet::new("d1", "Table 1", TableArchetype::Column(col)).unwrap()).unwrap();
    assert!(doc.validate_selection_ids().is_ok());

    doc.active_sheet_id = Some(SheetId::new("ghost-active"));
    assert_eq!(doc.validate_selection_ids(), Err(DocError::SheetNotFound { sheet_id: SheetId::new("ghost-active") }));

    doc.active_sheet_id = Some(SheetId::new("d1"));
    doc.family_anchor_sheet_id = Some(SheetId::new("ghost-anchor"));
    assert_eq!(doc.validate_selection_ids(), Err(DocError::SheetNotFound { sheet_id: SheetId::new("ghost-anchor") }));

    doc.active_sheet_id = Some(SheetId::new("ghost-active"));
    let warnings = doc.clear_dangling_selection_ids();
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].contains("active_sheet_id") && warnings[0].contains("ghost-active"));
    assert!(warnings[1].contains("family_anchor_sheet_id") && warnings[1].contains("ghost-anchor"));
    assert_eq!(doc.active_sheet_id, None);
    assert_eq!(doc.family_anchor_sheet_id, None);
    assert!(doc.validate_selection_ids().is_ok());
}

#[test]
fn v9_result_provenance_d1_invariants_and_semantic_helpers() {
    let desc = AnalysisKindId::ImportedSnapshot.descriptor();
    assert!(!desc.user_creatable);
    assert_eq!(desc.recompute_strategy, AnalysisRecomputeStrategy::PreserveSnapshot);

    // Linked imported snapshot validates cleanly.
    let linked_spec = AnalysisSpec::new_imported_snapshot("imp-1", Some(SheetId::new("d1")), "Imported Regression").unwrap();
    let mut imported = ResultSheet::new_imported(linked_spec, "external_xml", "Nonlinear fit", "Cached values from source file").unwrap();
    imported.scalars.push(ResultScalarEntry { key: String::from("IC50"), data_set_index: Some(0), value: 42.0, units: Some(String::from("nM")) });
    assert!(imported.is_imported());
    assert!(imported.has_displayable_output());
    assert!(!imported.is_computed_up_to_date());
    assert_eq!(imported.lookup_scalar("IC50", Some(0)), None, "imported scalars must never leak into hooks");

    // ImportedStale remains displayable, imported, non-computed, and blocks hooks.
    imported.status = ResultStatus::ImportedStale;
    assert!(imported.validate().is_ok());
    assert!(imported.is_imported());
    assert!(imported.has_displayable_output());
    assert!(!imported.is_computed_up_to_date());
    assert_eq!(imported.lookup_scalar("IC50", Some(0)), None);

    // Unlinked imported snapshot (source_sheet_id: None) is allowed strictly for ImportedSnapshot.
    let unlinked_spec = AnalysisSpec::new_imported_snapshot("imp-unlinked", None, "Orphan Table").unwrap();
    let unlinked = ResultSheet::new_imported(unlinked_spec, "external_archive", "Summary", "Source table omitted").unwrap();
    assert!(unlinked.validate().is_ok());

    // Non-ImportedSnapshot rejects source_sheet_id: None (via validate_structural and serde).
    let mut bad_computed_spec = AnalysisSpec::new("bad-desc", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    bad_computed_spec.source_sheet_id = None;
    assert!(bad_computed_spec.validate_structural().is_err(), "computed analyses must require a source_sheet_id");
    assert!(serde_json::from_str::<AnalysisSpec>(&serde_json::to_string(&bad_computed_spec).unwrap()).is_err());

    // ResultSheet::new refuses ImportedSnapshot.
    let snap_spec = AnalysisSpec::new_imported_snapshot("snap-x", None, "Snap").unwrap();
    assert!(ResultSheet::new(snap_spec).is_err());

    // D1 invariant 1: Imported provenance cannot be UpToDate.
    let mut bad_status = imported.clone();
    bad_status.status = ResultStatus::UpToDate;
    assert!(bad_status.validate().is_err());
    assert!(serde_json::from_str::<ResultSheet>(&serde_json::to_string(&bad_status).unwrap()).is_err());

    // D1 invariant 2: Imported provenance forbids analyzable_data.
    let mut bad_analyzable = imported.clone();
    bad_analyzable.status = ResultStatus::Imported;
    let derived =
        DataSheet::new("imp-1-data", "Derived", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap()))
            .unwrap();
    bad_analyzable.analyzable_data = Some(derived);
    assert!(bad_analyzable.validate().is_err());
    assert!(serde_json::from_str::<ResultSheet>(&serde_json::to_string(&bad_analyzable).unwrap()).is_err());

    // D1 invariant 3: Computed provenance cannot hold Imported / ImportedStale status.
    let comp_spec = AnalysisSpec::new("comp-1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let mut comp = ResultSheet::new(comp_spec).unwrap();
    comp.status = ResultStatus::UpToDate;
    comp.scalars.push(ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(0), value: 10.0, units: None });
    assert!(comp.is_computed_up_to_date());
    assert!(comp.has_displayable_output());
    assert!(!comp.is_imported());
    assert_eq!(comp.lookup_scalar("Mean", Some(0)), Some(10.0));

    comp.status = ResultStatus::Imported;
    assert!(comp.validate().is_err());
    comp.status = ResultStatus::ImportedStale;
    assert!(comp.validate().is_err());
}

#[test]
fn v9_mean_sd_and_mean_sem_subcolumn_modes_and_column_guard() {
    for mode in [SubcolumnMode::MeanSd, SubcolumnMode::MeanSem] {
        assert_eq!(mode.subcolumn_count(), 2);
        assert!(mode.is_pre_summarized());
        assert!(!mode.supports_parametric_moments());
        assert!(TableKind::Xy.allows_subcolumn_mode(mode));
        assert!(TableKind::Column.allows_subcolumn_mode(mode));
        assert!(TableKind::Grouped.allows_subcolumn_mode(mode));
        assert!(!TableKind::Contingency.allows_subcolumn_mode(mode));

        let bounds = mode.explicit_bounds(&[Cell::number(10.0), Cell::number(2.5)]).unwrap();
        assert_eq!(bounds.center, 10.0);
        assert_eq!(bounds.lower, 7.5);
        assert_eq!(bounds.upper, 12.5);

        assert!(mode.explicit_bounds(&[Cell::number(10.0), Cell::number(-1.0)]).is_none());

        assert!(matches!(
            SummarizedPoint::reconstruct(mode, &[Cell::number(10.0), Cell::number(2.0)]),
            Err(SummaryPointError::NotParametricSummaryMode { .. })
        ));
    }

    // Column supports MeanLowHigh, UpperLowerLimits, and MedianIqr alongside MeanSd/MeanSem and parametric modes.
    for interval_mode in [SubcolumnMode::MeanLowHigh, SubcolumnMode::UpperLowerLimits, SubcolumnMode::MedianIqr] {
        assert!(TableKind::Column.allows_subcolumn_mode(interval_mode), "Column must allow {interval_mode:?}");
        let col_i = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, interval_mode, 2, 2).unwrap();
        assert_eq!(col_i.subcolumn_mode.subcolumn_count(), 3);
        assert!(col_i.validate().is_ok());
    }

    let col_sd = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSd, 2, 3).unwrap();
    assert_eq!(col_sd.subcolumn_mode.subcolumn_count(), 2);
    let grp_sem = GroupedTable::new(SubcolumnMode::MeanSem, 2, 3).unwrap();
    assert_eq!(grp_sem.subcolumn_mode.subcolumn_count(), 2);
}

#[test]
fn v9_sheet_origin_validation_and_roundtrip_on_all_five_sheets() {
    let valid = SheetOrigin::new("plate_run_01.curvebook", "curvebook", "unix:1795700000").unwrap();
    assert!(SheetOrigin::new("dir/file.curvebook", "curvebook", "").is_err());
    assert!(SheetOrigin::new(r"C:\file.curvebook", "curvebook", "").is_err());
    assert!(SheetOrigin::new("bad\0name", "curvebook", "").is_err());
    assert!(SheetOrigin::new("   ", "curvebook", "").is_err());
    assert!(SheetOrigin::new("a".repeat(MAX_TITLE_BYTES + 1), "curvebook", "").is_err());

    let mut doc = ProjectDocument::new("Origin Roundtrip").unwrap();
    let mut ds = DataSheet::new("d1", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    ds.origin = Some(valid.clone());
    doc.add_data_sheet(ds).unwrap();

    let mut info = InfoSheet::new_preseeded("i1", "Info").unwrap();
    info.origin = Some(valid.clone());
    doc.add_info_sheet(info).unwrap();

    let mut res = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    res.origin = Some(valid.clone());
    doc.add_result_sheet(res).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data("g1", &doc.data_sheets[0]).unwrap();
    gs.origin = Some(valid.clone());
    doc.add_graph_sheet(gs).unwrap();

    let mut ls = LayoutSheet::new("l1", "Layout", LayoutSpec::default()).unwrap();
    ls.origin = Some(valid.clone());
    doc.add_layout_sheet(ls).unwrap();

    let rt: ProjectDocument = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    assert_eq!(rt.data_sheets[0].origin, Some(valid.clone()));
    assert_eq!(rt.info_sheets[0].origin, Some(valid.clone()));
    assert_eq!(rt.result_sheets[0].origin, Some(valid.clone()));
    assert_eq!(rt.graph_sheets[0].origin, Some(valid.clone()));
    assert_eq!(rt.layout_sheets[0].origin, Some(valid));
}

/// §10.2 field-enumeration collision test: populates EVERY `SheetId`-bearing field (typed and inline
/// template hooks across all 5 sheet types, including a legacy colon-bearing ID), remaps all IDs,
/// serializes the entire `ProjectDocument` to JSON, and asserts ZERO old IDs remain anywhere.
#[test]
fn section_10_2_consolidated_remap_updates_every_sheet_id_field_and_inline_hook() {
    let old_data = SheetId::new("OLD_DATA_SRC");
    let old_data_linked = SheetId::new("OLD_DATA_LNK");
    let old_info = SheetId::new("OLD:INFO:SRC");
    let old_res_fit = SheetId::new("OLD_RES_FIT");
    let old_res_colon_digit = SheetId::new("OLD:0");
    let old_res_norm = SheetId::new("OLD_RES_NRM");
    let old_res_pow = SheetId::new("OLD_RES_POW");
    let old_res_derived = SheetId::new("OLD_RES_DRV");
    let old_graph = SheetId::new("OLD_GRF_MAIN");
    let old_layout = SheetId::new("OLD_LAY_MAIN");

    let mut doc = ProjectDocument::new("Remap Enumeration").unwrap();

    // InfoSheet (with linked_data_sheets, notes_markdown hooks, floating_notes hooks).
    let mut info = InfoSheet::new_preseeded("tmp_info", "Info").unwrap();
    info.id = old_info.clone();
    info.linked_data_sheets = vec![old_data.clone(), old_data_linked.clone()];
    info.notes_markdown = format!(
        "Const {{{{info:{old_info}:Dose}}}} and {{{{result:{old_res_fit}:0:IC50}}}} and {{{{result:{old_res_colon_digit}:IC50}}}} and {{{{result:{old_res_colon_digit}:0:Top}}}} and {{{{scalar:{old_res_fit}:Top}}}}"
    );
    info.floating_notes.push(make_note("fn-info", &format!("See {{{{info:{old_info}:Lot}}}}")));
    doc.info_sheets.push(info);

    // DataSheet 1 (primary source) & DataSheet 2 (linked via InternalSheet + info_sheet_id + floating_notes).
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy.data_sets[0].title = String::from("10 uM");
    let mut ds1 = DataSheet::new("tmp_d1", "Primary Data", TableArchetype::Xy(xy.clone())).unwrap();
    ds1.id = old_data.clone();
    ds1.info_sheet_id = Some(old_info.clone());
    ds1.floating_notes.push(make_note("fn-d1", &format!("Fit {{{{result:{old_res_fit}:HillSlope}}}}")));

    let mut ds2 = DataSheet::new("tmp_d2", "Linked Data", TableArchetype::Xy(xy.clone())).unwrap();
    ds2.id = old_data_linked.clone();
    ds2.info_sheet_id = Some(old_info.clone());
    ds2.linked_regions.push(LinkedDataRegion {
        id: String::from("lr-1"),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: old_data.clone(),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        provenance_summary: String::from("Internal link"),
        owned_cells: None,
        source_digest: None,
        record_source_constants: false,
    });
    doc.data_sheets.push(ds1);
    doc.data_sheets.push(ds2);

    // ResultSheet 1: NonlinearRegression with HookedConstant (InfoConstant, ResultScalar, ColumnTitleValue),
    // analyzable_data (with nested id, info_sheet_id, linked_regions, floating_notes), eliminated_outliers, floating_notes.
    let mut fit_spec = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    fit_spec.parameter_rules = vec![
        ParameterRule {
            name: String::from("Bottom"),
            scope: ParameterScope::HookedConstant(HookSource::InfoConstant {
                info_sheet_id: Some(old_info.clone()),
                constant_name: String::from("Blank"),
            }),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        },
        ParameterRule {
            name: String::from("Top"),
            scope: ParameterScope::HookedConstant(HookSource::ResultScalar {
                result_sheet_id: old_res_norm.clone(),
                parameter_key: String::from("Max"),
                data_set_index: Some(0),
            }),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        },
        ParameterRule {
            name: String::from("Conc"),
            scope: ParameterScope::HookedConstant(HookSource::ColumnTitleValue { data_sheet_id: old_data.clone(), data_set_index: 0 }),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        },
    ];
    let mut res_fit =
        ResultSheet::new(AnalysisSpec::new(old_res_fit.clone(), old_data.clone(), AnalysisKind::NonlinearRegression(Box::new(fit_spec))).unwrap())
            .unwrap();
    res_fit.status = ResultStatus::UpToDate;
    res_fit.eliminated_outliers.push(SourceCellId { sheet_id: old_data.clone(), row: 0, col: 0, subcol: 0 });
    res_fit.floating_notes.push(make_note("fn-fit", &format!("Ref {{{{scalar:{old_res_norm}:Zero}}}}")));
    let mut derived = DataSheet::new("tmp_drv", "Derived", TableArchetype::Xy(xy)).unwrap();
    derived.id = old_res_derived.clone();
    derived.info_sheet_id = Some(old_info.clone());
    derived.linked_regions.push(LinkedDataRegion {
        id: String::from("lr-drv"),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: old_data_linked.clone(),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        provenance_summary: String::from("Derived link"),
        owned_cells: None,
        source_digest: None,
        record_source_constants: false,
    });
    derived.floating_notes.push(make_note("fn-drv", &format!("Info {{{{info:{old_info}:Unit}}}}")));
    res_fit.analyzable_data = Some(derived);
    res_fit.tabs.push(ResultTab {
        id: String::from("tab-0"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Val")],
        row_labels: vec![String::from("Row")],
        rows: vec![vec![ResultCell::Number { value: 1.0, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    doc.result_sheets.push(res_fit);

    // ResultSheet 2: Transform Normalize with hooked zero_anchor & hundred_anchor.
    let norm_kind = AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
        zero_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id: Some(old_info.clone()), constant_name: String::from("Zero") }),
        hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
            result_sheet_id: old_res_fit.clone(),
            parameter_key: String::from("Top"),
            data_set_index: None,
        }),
        output_percent: true,
        per_data_set: true,
    });
    let res_norm = ResultSheet::new(AnalysisSpec::new(old_res_norm.clone(), old_data.clone(), norm_kind).unwrap()).unwrap();
    doc.result_sheets.push(res_norm);

    // ResultSheet 3: PowerAnalysis with info_sheet_id.
    let pow_spec = PowerAnalysisSpec { info_sheet_id: Some(old_info.clone()), ..PowerAnalysisSpec::default() };
    let res_pow = ResultSheet::new(AnalysisSpec::new(old_res_pow.clone(), old_data.clone(), AnalysisKind::PowerAnalysis(pow_spec)).unwrap()).unwrap();
    doc.result_sheets.push(res_pow);

    // GraphSheet with primary_source_sheet_id, series.source_sheet_id, regression_overlay, legend_label hook,
    // comparisons, compact_letter_display, title/axis hooks, EmbeddedResultTable, ModelEquation, TextBox hook, floating_notes.
    let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    gspec.primary_source_sheet_id = old_data.clone();
    gspec.title = format!("Plot {{{{info:{old_info}:Assay}}}}");
    gspec.x_axis.title = format!("X {{{{result:{old_res_fit}:X0}}}}");
    gspec.y_axis.title = format!("Y {{{{scalar:{old_res_fit}:Y0}}}}");
    let mut y2 = gspec.y_axis.clone();
    y2.title = format!("Y2 {{{{result:{old_res_fit}:0:R2}}}}");
    gspec.y2_axis = Some(y2);
    gspec.series[0].source_sheet_id = old_data_linked.clone();
    gspec.series[0].legend_label = Some(format!("IC50={{{{result:{old_res_fit}:0:IC50}}}}"));
    gspec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: old_res_fit.clone(),
        sample_segments: 256,
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    gspec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: old_res_norm.clone(),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: false,
        stroke_width_pt: 0.75,
        font_size_pt: 8.5,
        bracket_step_pt: Some(12.0),
        cells: None,
    });
    gspec.compact_letter_display = Some(CompactLetterDisplaySpec::new(old_res_pow.clone()));
    gspec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: old_res_fit.clone(),
        tab_id: Some(String::from("tab-0")),
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 40.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    gspec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: old_res_fit.clone(),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 60.0, 100.0, 30.0),
        font_size_pt: 8.0,
        bordered: true,
    });
    gspec.annotations.push(GraphAnnotation::TextBox {
        markdown: format!("Note {{{{info:{old_info}:Lab}}}} {{{{result:{old_res_fit}:EC50}}}}"),
        bounds_pt: RectPt::new(10.0, 100.0, 100.0, 20.0),
        bordered: false,
    });
    let gs = GraphSheet {
        id: old_graph.clone(),
        title: String::from("Graph"),
        initialized: true,
        spec: gspec,
        floating_notes: vec![make_note("fn-g", &format!("Graph {{{{scalar:{old_res_fit}:Slope}}}}"))],
        color_tag: None,
        origin: None,
    };
    gs.validate().unwrap();
    doc.graph_sheets.push(gs);

    // LayoutSheet with LiveGraph, LiveTable, TextCallout hooks, floating_notes.
    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: old_graph.clone(),
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 100.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    lspec.items.push(LayoutItem::LiveTable {
        id: String::from("p2"),
        source_sheet_id: old_res_fit.clone(),
        tab_id: Some(String::from("tab-0")),
        bounds_pt: RectPt::new(120.0, 10.0, 100.0, 100.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    lspec.items.push(LayoutItem::TextCallout {
        id: String::from("p3"),
        markdown: format!("Callout {{{{info:{old_info}:Title}}}} {{{{result:{old_res_fit}:0:Bottom}}}} {{{{scalar:{old_res_norm}:Max}}}}"),
        bounds_pt: RectPt::new(10.0, 120.0, 100.0, 20.0),
        font_size_pt: 9.0,
    });
    let mut ls = LayoutSheet::new(old_layout.clone(), "Layout", lspec).unwrap();
    ls.floating_notes.push(make_note("fn-l", &format!("Layout {{{{info:{old_info}:Date}}}}")));
    doc.layout_sheets.push(ls);

    // Top-level active_sheet_id & family_anchor_sheet_id.
    doc.active_sheet_id = Some(old_graph.clone());
    doc.family_anchor_sheet_id = Some(old_data.clone());

    let remap: BTreeMap<SheetId, SheetId> = BTreeMap::from([
        (old_data.clone(), SheetId::new("NEW_DATA_SRC")),
        (old_data_linked.clone(), SheetId::new("NEW_DATA_LNK")),
        (old_info.clone(), SheetId::new("NEW_INFO_SRC")),
        (old_res_fit.clone(), SheetId::new("NEW_RES_FIT")),
        (old_res_colon_digit.clone(), SheetId::new("NEW_RES_COLON_DIGIT")),
        (old_res_norm.clone(), SheetId::new("NEW_RES_NRM")),
        (old_res_pow.clone(), SheetId::new("NEW_RES_POW")),
        (old_res_derived.clone(), SheetId::new("NEW_RES_DRV")),
        (old_graph.clone(), SheetId::new("NEW_GRF_MAIN")),
        (old_layout.clone(), SheetId::new("NEW_LAY_MAIN")),
    ]);

    remap_document_sheet_ids(&mut doc, &remap);

    let serialized = serde_json::to_string_pretty(&doc).unwrap();
    for old_id in remap.keys() {
        assert!(!serialized.contains(old_id.as_str()), "old SheetId `{old_id}` leaked after consolidated remap:\n{serialized}");
    }
    for new_id in remap.values() {
        assert!(serialized.contains(new_id.as_str()), "expected remapped SheetId `{new_id}` in serialized document");
    }
    assert!(doc.validate_selection_ids().is_ok());
}

#[test]
fn w3a_doc_remapping_validation_and_legacy_waffle_compat() {
    use curvebook_doc::{
        AdditionalTick, AxisThreshold, BracketLabelMode, BracketStyle, ColumnDesignHint, ColumnSimulationSpec, ConstantValue, FloatingNote,
        GraphSheet, GraphSpec, GraphicalDataObject, InfoConstant, InfoSheet, LayoutItem, LayoutSheet, LayoutSpec, PairwiseBracketSpec,
        PartsOfWholeLayout, RectPt, SimulationMode, TransformAnalysisSpec, pin_unscoped_info_hooks_in_document, project_document_schema,
        validate_floating_notes,
    };

    // 1. DE-3 + W1-1: GraphSpec::inline_hooks & remap_document_sheet_ids cover additional_ticks,
    // thresholds, custom brackets, and ColumnSimulationSpec::hooked_means.
    let mut doc = ProjectDocument::new("W3A Remap").unwrap();
    let mut info = InfoSheet::new_preseeded("info-old", "Info").unwrap();
    info.constants.push(InfoConstant::new("Dose", ConstantValue::Number(42.0), None).unwrap());
    doc.add_info_sheet(info).unwrap();

    let ds = DataSheet::new("d-old", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    doc.add_data_sheet(ds).unwrap();

    let sim_kind = AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
        seed: 1,
        row_count: 5,
        replicates: 1,
        x_min: 0.0,
        x_max: 1.0,
        equation_id: String::from("linear"),
        parameters: Vec::new(),
        noise: curvebook_doc::SimulationNoise::None,
        simulation_mode: Some(SimulationMode::Column(ColumnSimulationSpec {
            column_means: vec![1.0],
            hooked_means: vec![Some(HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("info-old")), constant_name: String::from("Dose") })],
            ..ColumnSimulationSpec::default()
        })),
    });
    let rs = ResultSheet::new(AnalysisSpec::new("res-sim", "d-old", sim_kind).unwrap()).unwrap();
    doc.add_result_sheet(rs).unwrap();

    let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    gspec.x_axis.additional_ticks.push(AdditionalTick { value: 1.0, label: Some(String::from("Dose={{info:info-old:Dose}}")), draw_gridline: false });
    gspec.y_axis.thresholds.push(AxisThreshold {
        value: 2.0,
        shade_to: None,
        color: Rgba8::BLACK,
        dash_style: curvebook_palette::LineDashStyle::Dashed,
        stroke_width_pt: 1.0,
        label: Some(String::from("Thr={{result:res-sim:Mean}}")),
    });
    gspec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-sim"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::Custom(String::from("Bracket={{info:info-old:Dose}}")),
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 10.0,
        bracket_step_pt: Some(12.0),
        cells: None,
    });
    assert_eq!(gspec.inline_hooks().len(), 3, "inline_hooks must detect ticks, thresholds, and custom brackets");
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-old"),
        title: String::from("Graph"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    // W1-4: Unscoped {{info:Dose}} in LayoutSheet pins to doc.info_sheets[0] before merge remap.
    let mut ls = LayoutSheet::new("l-old", "Layout", LayoutSpec::default()).unwrap();
    ls.spec.items.push(LayoutItem::TextCallout {
        id: String::from("tc-1"),
        markdown: String::from("Unscoped {{info:Dose}}"),
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 20.0),
        font_size_pt: 10.0,
    });
    doc.add_layout_sheet(ls).unwrap();

    pin_unscoped_info_hooks_in_document(&mut doc);
    let remap = BTreeMap::from([(SheetId::new("info-old"), SheetId::new("info-new")), (SheetId::new("res-sim"), SheetId::new("res-new"))]);
    remap_document_sheet_ids(&mut doc, &remap);
    assert_eq!(
        doc.layout_sheets[0].spec.items[0],
        LayoutItem::TextCallout {
            id: String::from("tc-1"),
            markdown: String::from("Unscoped {{info:info-new:Dose}}"),
            bounds_pt: RectPt::new(10.0, 10.0, 100.0, 20.0),
            font_size_pt: 10.0,
        }
    );
    let gs_after = &doc.graph_sheets[0].spec;
    assert_eq!(gs_after.x_axis.additional_ticks[0].label.as_deref(), Some("Dose={{info:info-new:Dose}}"));
    assert_eq!(gs_after.y_axis.thresholds[0].label.as_deref(), Some("Thr={{result:res-new:Mean}}"));
    assert_eq!(gs_after.comparisons[0].label_mode, BracketLabelMode::Custom(String::from("Bracket={{info:info-new:Dose}}")));
    let AnalysisKind::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(SimulationMode::Column(col_sim)), .. }) =
        &doc.result_sheets[0].analysis.kind
    else {
        panic!("expected Column simulation");
    };
    assert_eq!(
        col_sim.hooked_means[0],
        Some(HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("info-new")), constant_name: String::from("Dose") })
    );

    // 2. DE-9 + R1032-A3: Floating notes validation & schema alignment.
    assert!(validate_floating_notes(&[FloatingNote::new(" note-1", RectPt::new(0.0, 0.0, 20.0, 20.0), "bad")]).is_err());
    assert!(
        validate_floating_notes(&[
            FloatingNote::new("n1", RectPt::new(0.0, 0.0, 20.0, 20.0), "a"),
            FloatingNote::new("n1", RectPt::new(10.0, 10.0, 20.0, 20.0), "b"),
        ])
        .is_err()
    );
    let too_many: Vec<FloatingNote> = (0..65).map(|i| FloatingNote::new(format!("n-{i}"), RectPt::new(0.0, 0.0, 10.0, 10.0), "x")).collect();
    assert!(validate_floating_notes(&too_many).is_err());
    let oversized_body = "x".repeat(curvebook_doc::MAX_FLOATING_NOTE_BODY_BYTES + 1);
    assert!(validate_floating_notes(&[FloatingNote::new("n1", RectPt::new(0.0, 0.0, 10.0, 10.0), oversized_body)]).is_err());
    let schema = project_document_schema();
    assert_eq!(schema.defs["FloatingNote"].properties["body_markdown"].max_length, Some(65_536));
    assert_eq!(schema.defs["GraphSheet"].properties["floating_notes"].max_items, Some(64));

    // 3. DE-11: ResultSheet::validate rejects id != analysis.id.
    let mut bad_rs = doc.result_sheets[0].clone();
    bad_rs.id = SheetId::new("mismatch");
    assert!(bad_rs.validate().is_err());

    // 4. N13-1: PartsOfWholeLayout deserializes legacy "Waffle10x10" to Donut.
    let gdo: GraphicalDataObject =
        serde_json::from_str(r#"{"PartsOfWhole":{"layout":"Waffle10x10","show_center_total":true}}"#).expect("legacy waffle alias");
    assert_eq!(gdo, GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true });
}

#[test]
fn validation_modes_and_per_result_tab_cell_limit() {
    use curvebook_doc::{MAX_FLOATING_NOTE_BODY_BYTES, MAX_RESULT_TAB_CELLS, ValidationMode};

    // 1. Strict serde rejects untrimmed floating note IDs and negative note geometry, while
    //    deserialize_with_mode(ValidationMode::Normalize) normalizes with warnings.
    let mut bad_doc = ProjectDocument::new("Validation Modes").unwrap();
    let ds = DataSheet::new("d1", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap())).unwrap();
    bad_doc.add_data_sheet(ds).unwrap();
    let json = serde_json::to_string(&bad_doc).unwrap();
    let mut val: serde_json::Value = serde_json::from_str(&json).unwrap();
    val["data_sheets"][0]["floating_notes"] = serde_json::json!([
        {
            "id": " padded-id ",
            "fill_color": {"r": 255, "g": 247, "b": 204, "a": 255},
            "bounds_pt": {"x": 5.0, "y": 5.0, "width": -12.0, "height": 40.0},
            "minimized": false,
            "body_markdown": "b".repeat(MAX_FLOATING_NOTE_BODY_BYTES + 10)
        },
        {
            "id": "padded-id",
            "fill_color": {"r": 255, "g": 247, "b": 204, "a": 255},
            "bounds_pt": {"x": 5.0, "y": 5.0, "width": 80.0, "height": 40.0},
            "minimized": false,
            "body_markdown": "duplicate after trim"
        }
    ]);
    let mutated_bytes = serde_json::to_vec(&val).unwrap();
    assert!(serde_json::from_slice::<ProjectDocument>(&mutated_bytes).is_err(), "Strict deserialize must reject anomalies");

    let mut de = serde_json::Deserializer::from_slice(&mutated_bytes);
    let mut warnings = Vec::new();
    let norm = ProjectDocument::deserialize_with_mode(&mut de, ValidationMode::Normalize, &mut warnings).unwrap();
    assert!(warnings.len() >= 4, "expected trim, body truncation, geometry, and dedup warnings: {warnings:?}");
    let notes = &norm.data_sheets[0].floating_notes;
    assert_eq!(notes[0].id.as_str(), "padded-id");
    assert_eq!(notes[0].bounds_pt.width, 0.0);
    assert_eq!(notes[0].body_markdown.len(), MAX_FLOATING_NOTE_BODY_BYTES);
    assert_eq!(notes[1].id.as_str(), "padded-id-2");
    assert!(norm.validate().is_ok());

    // 2. T1C-6: ResultSheet::validate rejects single tab > MAX_RESULT_TAB_CELLS.
    let mut rs = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.tabs.push(ResultTab {
        id: String::from("huge"),
        title: String::from("Huge"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: Vec::new(),
        row_labels: Vec::new(),
        rows: vec![vec![ResultCell::Empty; MAX_RESULT_TAB_CELLS + 1]],
        footnotes: Vec::new(),
    });
    assert!(matches!(rs.validate(), Err(DocError::TooManyCells { count, max }) if count == MAX_RESULT_TAB_CELLS + 1 && max == MAX_RESULT_TAB_CELLS));
}

#[test]
fn subcolumn_roles_and_semantic_reinterpretation_matrix() {
    use curvebook_doc::SubcolumnRole;

    assert_eq!(SubcolumnMode::Single.subcolumn_roles(), &[SubcolumnRole::RawValue]);
    assert_eq!(SubcolumnMode::RawReplicates(3).subcolumn_roles(), &[SubcolumnRole::RawValue; 3]);
    assert_eq!(SubcolumnMode::MeanSd.subcolumn_roles(), &[SubcolumnRole::Mean, SubcolumnRole::Sd]);
    assert_eq!(SubcolumnMode::MeanSem.subcolumn_roles(), &[SubcolumnRole::Mean, SubcolumnRole::Sem]);
    assert_eq!(SubcolumnMode::MeanSdN.subcolumn_roles(), &[SubcolumnRole::Mean, SubcolumnRole::Sd, SubcolumnRole::SampleSizeN]);
    assert_eq!(SubcolumnMode::MeanSemN.subcolumn_roles(), &[SubcolumnRole::Mean, SubcolumnRole::Sem, SubcolumnRole::SampleSizeN]);
    assert_eq!(SubcolumnMode::MeanCvN.subcolumn_roles(), &[SubcolumnRole::Mean, SubcolumnRole::CvPercent, SubcolumnRole::SampleSizeN]);
    assert_eq!(SubcolumnMode::MeanLowHigh.subcolumn_roles(), &[SubcolumnRole::Mean, SubcolumnRole::MinusError, SubcolumnRole::PlusError]);
    assert_eq!(SubcolumnMode::UpperLowerLimits.subcolumn_roles(), &[SubcolumnRole::Mean, SubcolumnRole::LowerLimit, SubcolumnRole::UpperLimit]);
    assert_eq!(SubcolumnMode::MedianIqr.subcolumn_roles(), &[SubcolumnRole::Median, SubcolumnRole::Q1, SubcolumnRole::Q3]);

    for mode in [
        SubcolumnMode::Single,
        SubcolumnMode::RawReplicates(4),
        SubcolumnMode::MeanSd,
        SubcolumnMode::MeanSem,
        SubcolumnMode::MeanSdN,
        SubcolumnMode::MeanSemN,
        SubcolumnMode::MeanCvN,
        SubcolumnMode::MeanLowHigh,
        SubcolumnMode::UpperLowerLimits,
        SubcolumnMode::MedianIqr,
    ] {
        let roles = mode.subcolumn_roles();
        assert_eq!(roles.len(), mode.subcolumn_count());
        for (i, &role) in roles.iter().enumerate() {
            assert_eq!(mode.role_at(i), Some(role));
        }
        assert_eq!(mode.role_at(roles.len()), None);
        assert!(!mode.has_semantic_reinterpretation_to(mode));
    }

    // Lossless semantic alignment across widths:
    assert!(!SubcolumnMode::Single.has_semantic_reinterpretation_to(SubcolumnMode::RawReplicates(3)));
    assert!(!SubcolumnMode::RawReplicates(3).has_semantic_reinterpretation_to(SubcolumnMode::Single));
    assert!(!SubcolumnMode::MeanSd.has_semantic_reinterpretation_to(SubcolumnMode::MeanSdN));
    assert!(!SubcolumnMode::MeanSdN.has_semantic_reinterpretation_to(SubcolumnMode::MeanSd));
    assert!(!SubcolumnMode::MeanSem.has_semantic_reinterpretation_to(SubcolumnMode::MeanSemN));

    // Guarded semantic reinterpretation across same or different widths:
    assert!(SubcolumnMode::MeanSd.has_semantic_reinterpretation_to(SubcolumnMode::MeanSemN));
    assert!(SubcolumnMode::MeanSdN.has_semantic_reinterpretation_to(SubcolumnMode::MedianIqr));
    assert!(SubcolumnMode::MeanSd.has_semantic_reinterpretation_to(SubcolumnMode::MeanLowHigh));
    assert!(SubcolumnMode::MeanLowHigh.has_semantic_reinterpretation_to(SubcolumnMode::UpperLowerLimits));
    assert!(SubcolumnMode::MeanSdN.has_semantic_reinterpretation_to(SubcolumnMode::MeanCvN));
}

#[test]
fn resolve_source_data_sheet_and_spec_deps_exports_work() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AxisLinkGroup, AxisSlot, DescriptiveSpec, ErrorCode, GraphSheet, GraphSpec, InfoSheet, LayoutItem, LayoutSpec,
        MAX_IMPORT_CELLS, ProjectDocument, RectPt, ResultSheet, ResultStatus, SheetId, collect_graph_spec_deps, collect_layout_spec_deps,
    };

    assert_eq!(MAX_IMPORT_CELLS, 10_000_000);

    let mut doc = ProjectDocument::new("Exports").unwrap();
    let ds = DataSheet::new("ds-1", "Data 1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap())).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Info").unwrap()).unwrap();

    // Result sheet with analyzable_data resolves to analyzable_data; Failed returns None; cyclic returns None.
    let mut rs_tx =
        ResultSheet::new(AnalysisSpec::new("res-tx", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    rs_tx.status = ResultStatus::UpToDate;
    let derived =
        DataSheet::new("derived-1", "Derived", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap()))
            .unwrap();
    rs_tx.analyzable_data = Some(derived);
    doc.add_result_sheet(rs_tx).unwrap();

    let mut rs_chain =
        ResultSheet::new(AnalysisSpec::new("res-chain", "res-tx", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    rs_chain.status = ResultStatus::UpToDate;
    doc.add_result_sheet(rs_chain).unwrap();

    let mut rs_failed =
        ResultSheet::new(AnalysisSpec::new("res-fail", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    rs_failed.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("boom") };
    doc.add_result_sheet(rs_failed).unwrap();

    assert_eq!(doc.resolve_source_data_sheet(&SheetId::new("ds-1")).map(|d| d.id.as_str()), Some("ds-1"));
    assert_eq!(doc.resolve_source_data_sheet(&SheetId::new("res-tx")).map(|d| d.id.as_str()), Some("derived-1"));
    assert_eq!(doc.resolve_source_data_sheet(&SheetId::new("res-chain")).map(|d| d.id.as_str()), Some("derived-1"));
    assert!(doc.resolve_source_data_sheet(&SheetId::new("res-fail")).is_none());

    // Self-cycle on result_sheets safely returns None.
    let mut cyclic =
        ResultSheet::new(AnalysisSpec::new("res-cyc", "res-cyc", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    cyclic.status = ResultStatus::UpToDate;
    assert!(ProjectDocument::resolve_source_data_sheet_slices(&[], &[cyclic], &SheetId::new("res-cyc")).is_none());

    // collect_graph_spec_deps and collect_layout_spec_deps include inline hook fallbacks.
    let mut gspec = GraphSpec::default_for_data_sheet(&ds);
    gspec.title = String::from("Dose {{info:Dose}}");
    let info_id = SheetId::new("info-1");
    let gdeps = collect_graph_spec_deps(&gspec, Some(&info_id));
    assert!(gdeps.contains(&SheetId::new("ds-1")));
    assert!(gdeps.contains(&info_id));

    let mut lspec = LayoutSpec::from_preset(curvebook_doc::JournalWidthPreset::SingleColumn85Mm);
    lspec.items.push(LayoutItem::TextCallout {
        id: String::from("t1"),
        markdown: String::from("Val {{info:Dose}}"),
        bounds_pt: RectPt::new(0.0, 0.0, 50.0, 20.0),
        font_size_pt: 10.0,
    });
    let ldeps = collect_layout_spec_deps(&lspec, Some(&info_id));
    assert_eq!(ldeps, vec![info_id]);

    // deserialize_with_mode(Normalize) prunes dangling axis_link_groups with warning.
    let mut gs = GraphSheet::new_uninitialized_for_data("g-1", &ds).unwrap();
    gs.spec = gspec;
    doc.add_graph_sheet(gs).unwrap();
    doc.axis_link_groups.push(AxisLinkGroup {
        id: String::from("alg-1"),
        name: String::from("Link Y"),
        axis_slot: AxisSlot::Y,
        members: vec![SheetId::new("g-1"), SheetId::new("g-missing")],
        manual_limits: None,
    });
    let json = serde_json::to_string(&doc).unwrap();
    assert!(serde_json::from_str::<ProjectDocument>(&json).is_err(), "strict deserialize must reject dangling axis link member");
    let mut de = serde_json::Deserializer::from_str(&json);
    let mut warnings = Vec::new();
    let norm = ProjectDocument::deserialize_with_mode(&mut de, curvebook_doc::ValidationMode::Normalize, &mut warnings).unwrap();
    assert_eq!(norm.axis_link_groups[0].members, vec![SheetId::new("g-1")]);
    assert!(warnings.iter().any(|w| w.contains("axis_link_groups")));

    // Invalid axis_link_group metadata (inverted manual_limits) must still be rejected in Normalize mode even with empty/dangling members.
    let mut bad_limits_doc = doc;
    bad_limits_doc.axis_link_groups = vec![AxisLinkGroup {
        id: String::from("alg-bad"),
        name: String::from("Bad Limits"),
        axis_slot: AxisSlot::Y,
        members: Vec::new(),
        manual_limits: Some((2.0, 1.0)),
    }];
    let bad_json = serde_json::to_string(&bad_limits_doc).unwrap();
    let mut bad_de = serde_json::Deserializer::from_str(&bad_json);
    assert!(ProjectDocument::deserialize_with_mode(&mut bad_de, curvebook_doc::ValidationMode::Normalize, &mut Vec::new()).is_err());
    assert!(bad_limits_doc.validate_with_mode(curvebook_doc::ValidationMode::Normalize, &mut Vec::new()).is_err());
}

#[test]
fn ragged_allocated_slots_checkpoints_mv_validation_unicode_sort_and_cell_has_entry() {
    use curvebook_doc::{
        LegacyLinkRef, LevelOrderKind, MAX_CALCULATED_FORMULA_BYTES, MultipleVariablesTable, NamedCheckpoint, NestedTable, ProjectDocument, SheetId,
        VariableSource, natural_case_insensitive_cmp,
    };
    use std::cmp::Ordering;

    // ragged XyTable and NestedTable with empty row 0 still report actual cell slots.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy.x_cells = vec![Vec::new(), vec![Cell::number(1.0); 5]].into();
    assert_eq!(TableArchetype::Xy(xy).allocated_cell_slots(), 7);

    let mut nested = NestedTable::new(1, 1, 2).unwrap();
    nested.groups[0].cells = vec![Vec::new(), vec![Cell::number(2.0); 4]].into();
    assert_eq!(TableArchetype::Nested(nested).allocated_cell_slots(), 4);

    // checkpoints and legacy_unverified_links validated.
    let mut doc = ProjectDocument::new("CP Validation").unwrap();
    doc.checkpoints.push(NamedCheckpoint {
        id: String::from("cp-1"),
        name: String::from("n1"),
        note: String::new(),
        created_utc: String::from("2026-01-01T00:00:00Z"),
        snapshot_json: String::from("{}"),
    });
    doc.checkpoints.push(doc.checkpoints[0].clone());
    assert!(doc.validate().is_err(), "duplicate checkpoint ids must fail validate");
    let dup_json = serde_json::to_string(&doc).unwrap();
    assert!(serde_json::from_str::<ProjectDocument>(&dup_json).is_err(), "duplicate checkpoint ids must fail strict deserialize");

    doc.checkpoints.pop();
    doc.legacy_unverified_links.push(LegacyLinkRef { sheet_id: SheetId::new("ds-1"), region_id: String::from("   ") });
    assert!(matches!(doc.validate_structural_limits(), Err(curvebook_doc::DocError::EmptyIdentifier)));

    // MultipleVariablesTable bounds calculated formula length and explicit levels.
    let mut mv = MultipleVariablesTable::new(1, 2).unwrap();
    mv.variables[0].source = VariableSource::Calculated { formula: "a".repeat(MAX_CALCULATED_FORMULA_BYTES + 1) };
    assert!(matches!(mv.validate(), Err(curvebook_doc::DocError::TitleTooLong { .. })));

    let mut mv2 = MultipleVariablesTable::new(1, 2).unwrap();
    mv2.variables[0].level_order.order = LevelOrderKind::Explicit(vec!["x".repeat(curvebook_doc::MAX_TITLE_BYTES + 1)]);
    assert!(matches!(mv2.validate(), Err(curvebook_doc::DocError::TitleTooLong { .. })));

    // Unicode case-insensitive natural ordering (ASCII-only folding would sort 'ä' > 'Ä' regardless of number).
    assert_eq!(natural_case_insensitive_cmp("é2", "É10"), Ordering::Less);
    assert_eq!(natural_case_insensitive_cmp("ä2", "Ä10"), Ordering::Less);
    assert_eq!(natural_case_insensitive_cmp("Österreich", "österreich"), Ordering::Less);

    // Cell::has_entry.
    assert!(!Cell::empty().has_entry());
    assert!(Cell::number(1.0).has_entry());
    assert!(Cell { value: curvebook_doc::CellValue::Empty, excluded: true }.has_entry());
}

/// Numbers quoted from one result move in every text and setting, and nothing else does.
#[test]
fn quoted_result_numbers_move_in_every_text_and_setting() {
    let fit = SheetId::new("fit");
    let quotes = "{{result:fit:1:Slope}} {{result:fit:Slope [DS2]}} {{result:fit:R2}} {{result:other:1:Slope}} {{info:Lab}}";
    let moved = "{{result:fit:2:Slope}} {{result:fit:Slope [DS3]}} {{result:fit:R2}} {{result:other:1:Slope}} {{info:Lab}}";
    let mut doc = ProjectDocument::new("Quotes").unwrap();
    let mut info = InfoSheet::new_preseeded("info", "Info").unwrap();
    info.notes_markdown = quotes.to_owned();
    info.floating_notes.push(make_note("n1", quotes));
    doc.add_info_sheet(info).unwrap();
    let mut layout = LayoutSpec::default();
    let bounds_pt = RectPt::new(10.0, 10.0, 100.0, 20.0);
    layout.items.push(LayoutItem::TextCallout { id: String::from("c"), markdown: quotes.to_owned(), bounds_pt, font_size_pt: 9.0 });
    let mut sheet = LayoutSheet::new(SheetId::new("page"), "Page", layout).unwrap();
    sheet.floating_notes.push(make_note("n2", quotes));
    doc.layout_sheets.push(sheet);

    let numbers = curvebook_doc::quoted_data_set_numbers(&doc, &fit);
    assert_eq!(numbers.into_iter().collect::<Vec<_>>(), [1]);
    curvebook_doc::renumber_result_quotes(&mut doc, &fit, |number| number + 1);

    let LayoutItem::TextCallout { markdown, .. } = &doc.layout_sheets[0].spec.items[0] else { panic!("callout") };
    let notes = [&doc.info_sheets[0].floating_notes[0], &doc.layout_sheets[0].floating_notes[0]].map(|n| n.body_markdown.as_str());
    assert_eq!([markdown.as_str(), doc.info_sheets[0].notes_markdown.as_str(), notes[0], notes[1]], [moved; 4]);
}

#[test]
fn file_constant_save_date_and_sheet_name_tokens_roundtrip() {
    use curvebook_doc::{FileConstantKind, HookSource, extract_template_hooks};

    for (token, expected, json_literal) in
        [("save_date", FileConstantKind::SaveDate, "\"save_date\""), ("sheet_name", FileConstantKind::SheetName, "\"sheet_name\"")]
    {
        assert_eq!(FileConstantKind::from_token(token), Some(expected));
        assert_eq!(expected.token_key(), token);
        let serialized = serde_json::to_string(&expected).expect("serialize FileConstantKind");
        assert_eq!(serialized, json_literal);
        let deserialized: FileConstantKind = serde_json::from_str(&serialized).expect("deserialize FileConstantKind");
        assert_eq!(deserialized, expected);
    }

    let hooks = extract_template_hooks("{{file:sheet_name}} saved {{file:save_date}} ({{file:unknown}})");
    assert_eq!(hooks, vec![HookSource::FileConstant(FileConstantKind::SheetName), HookSource::FileConstant(FileConstantKind::SaveDate)]);
    assert_eq!(hooks[0].upstream_sheet_id(), None);
    assert_eq!(hooks[1].upstream_sheet_id(), None);
}
