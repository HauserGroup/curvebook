//! Integration tests for Step 1 QOL document types: `FigureCanvasPreset`, `CanvasResizeMode`,
//! `DataSheet::set_excluded_with_reason`, `TableArchetype::allocated_cell_slots`, and
//! `NamedCheckpoint` snapshots on `ProjectDocument`.

use curvebook_doc::{
    CanvasResizeMode, Cell, CellCoord, CloneDataSheetOptions, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, FigureCanvasPreset,
    GroupedTable, JournalWidthPreset, LayoutSpec, MAX_TITLE_BYTES, MultipleVariablesTable, NamedCheckpoint, NestedGroupColumn, NestedTable,
    PartsOfWholeTable, PhysicalUnit, ProjectDocument, SequenceProgression, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, XColumnMode,
    XyTable, infer_number_separators, parse_import_number, strip_thousands_grouping,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn figure_canvas_preset_dimensions_and_aliases() {
    let presets = [
        (FigureCanvasPreset::SingleColumn88mm, (88.0, 66.0, PhysicalUnit::Millimeters), "single_column_88mm"),
        (FigureCanvasPreset::ColumnAndHalf130mm, (130.0, 97.5, PhysicalUnit::Millimeters), "130mm"),
        (FigureCanvasPreset::DoubleColumn180mm, (180.0, 120.0, PhysicalUnit::Millimeters), "double_column_180mm"),
        (FigureCanvasPreset::FullPagePortrait, (180.0, 240.0, PhysicalUnit::Millimeters), "full_page_portrait"),
        (FigureCanvasPreset::Slide16x9, (720.0, 405.0, PhysicalUnit::Points), "slide16x9"),
        (FigureCanvasPreset::PosterPanel, (864.0, 648.0, PhysicalUnit::Points), "poster"),
    ];

    for (preset, expected_dims, alias) in presets {
        assert_eq!(preset.dimensions(), expected_dims);
        let pt = preset.dimensions_pt();
        assert!((pt.width - expected_dims.2.to_points(expected_dims.0)).abs() < 1e-9);
        assert!((pt.height - expected_dims.2.to_points(expected_dims.1)).abs() < 1e-9);

        let (w_mm, h_mm) = preset.dimensions_mm();
        let expected_w_mm = pt.width * 25.4 / 72.0;
        let expected_h_mm = pt.height * 25.4 / 72.0;
        assert!((w_mm - expected_w_mm).abs() < 1e-6);
        assert!((h_mm - expected_h_mm).abs() < 1e-6);
        assert_eq!(FigureCanvasPreset::from_name(alias), Some(preset));
    }
    assert_eq!(FigureCanvasPreset::from_name("180mm"), Some(FigureCanvasPreset::DoubleColumn180mm));
    assert_eq!(FigureCanvasPreset::from_name("unknown-canvas"), None);
}

#[test]
fn canvas_resize_mode_default_aliases_and_layout_round_trip() -> TestResult {
    assert_eq!(CanvasResizeMode::default(), CanvasResizeMode::KeepTypographyPt);
    assert_eq!(CanvasResizeMode::from_name("keep_typography_pt"), Some(CanvasResizeMode::KeepTypographyPt));
    assert_eq!(CanvasResizeMode::from_name("lock_typography"), Some(CanvasResizeMode::KeepTypographyPt));
    assert_eq!(CanvasResizeMode::from_name("proportional_scale"), Some(CanvasResizeMode::ProportionalScale));
    assert_eq!(CanvasResizeMode::from_name("scale"), Some(CanvasResizeMode::ProportionalScale));
    assert_eq!(CanvasResizeMode::from_name("other"), None);

    let mode = CanvasResizeMode::ProportionalScale;
    let json = serde_json::to_string(&mode)?;
    let decoded: CanvasResizeMode = serde_json::from_str(&json)?;
    assert_eq!(decoded, mode);

    let spec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    let spec_json = serde_json::to_string(&spec)?;
    let spec_back: LayoutSpec = serde_json::from_str(&spec_json)?;
    assert_eq!(spec_back, spec);
    Ok(())
}

#[test]
fn exclusion_notes_set_sorted_updated_and_auto_cleared() -> TestResult {
    let table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
    let mut sheet = DataSheet::new(SheetId::new("col-notes"), "Observations", TableArchetype::Column(table))?;

    let c2 = CellCoord::new(2, 1, 0);
    let c0 = CellCoord::new(0, 0, 0);

    sheet.set_excluded_with_reason(c2, "outlier", "Hemolyzed sample", "2026-11-14T08:00:00Z")?;
    sheet.set_excluded_with_reason(c0, "qc_fail", "Bubble detected", "2026-11-14T08:01:00Z")?;
    assert_eq!(sheet.exclusion_notes.len(), 2);
    // Notes are maintained sorted by `CellCoord: Ord` (`(0, 0, 0)` before `(2, 1, 0)`).
    assert_eq!(sheet.exclusion_notes[0].coord, c0);
    assert_eq!(sheet.exclusion_notes[1].coord, c2);
    assert!(sheet.archetype.data_cell(c2).ok_or("missing cell c2")?.excluded);

    // Updating the same coordinate updates its note in place.
    sheet.set_excluded_with_reason(c2, "pipette_error", "Volume short", "2026-11-14T08:05:00Z")?;
    assert_eq!(sheet.exclusion_notes.len(), 2);
    let note_c2 = sheet.exclusion_note(c2).ok_or("expected note for c2")?;
    assert_eq!(note_c2.reason_tag, "pipette_error");
    assert_eq!(note_c2.note, "Volume short");

    // Clearing exclusion via `set_excluded(..., false)` automatically removes the note.
    sheet.set_excluded(c0, false)?;
    assert!(!sheet.archetype.data_cell(c0).ok_or("missing cell c0")?.excluded);
    assert_eq!(sheet.exclusion_note(c0), None);
    assert_eq!(sheet.exclusion_notes.len(), 1);
    assert_eq!(sheet.exclusion_notes[0].coord, c2);
    Ok(())
}

#[test]
fn allocated_cell_slots_across_all_archetypes() -> TestResult {
    // XY: 3 rows * (1 X cell + 2 data sets * 2 subcols) = 15
    let xy = TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(2), 2, 3)?);
    assert_eq!(xy.allocated_cell_slots(), 15);

    // Column: 3 data sets * 4 rows * 1 subcol = 12
    let col = TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?);
    assert_eq!(col.allocated_cell_slots(), 12);

    // Grouped: 2 data sets * 3 rows * 2 subcols = 12
    let grp = TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3)?);
    assert_eq!(grp.allocated_cell_slots(), 12);

    // Contingency: 2 cols * 3 rows = 6
    let cont = TableArchetype::Contingency(ContingencyTable::new(2, 3)?);
    assert_eq!(cont.allocated_cell_slots(), 6);

    // Survival: 5 time cells + 2 cohorts * 5 rows = 15
    let surv = TableArchetype::Survival(SurvivalTable::new(2, 5)?);
    assert_eq!(surv.allocated_cell_slots(), 15);

    // PartsOfWhole: 1 col * 4 rows = 4
    let pow = TableArchetype::PartsOfWhole(PartsOfWholeTable::new(1, 4)?);
    assert_eq!(pow.allocated_cell_slots(), 4);

    // MultipleVariables: 4 variables * 5 rows = 20
    let mv = TableArchetype::MultipleVariables(MultipleVariablesTable::new(4, 5)?);
    assert_eq!(mv.allocated_cell_slots(), 20);

    // Nested: 2 groups * 3 bio units * 4 rows = 24
    let nested = TableArchetype::Nested(NestedTable::new(2, 3, 4)?);
    assert_eq!(nested.allocated_cell_slots(), 24);
    Ok(())
}

#[test]
fn named_checkpoint_snapshots_and_serde_round_trip() -> TestResult {
    let mut doc = ProjectDocument::new("Checkpoint Study")?;
    let ds = DataSheet::new(SheetId::new("d1"), "Data 1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?))?;
    doc.add_data_sheet(ds)?;

    let empty_checkpoints_json = serde_json::to_string(&doc)?;
    assert!(!empty_checkpoints_json.contains("checkpoints"));

    let mut snap_doc = doc.clone();
    snap_doc.checkpoints.clear();
    let checkpoint = NamedCheckpoint {
        id: String::from("cp-1"),
        name: String::from("Baseline Lock"),
        note: String::from("Before normalization"),
        created_utc: String::from("2026-11-14T09:00:00Z"),
        snapshot_json: serde_json::to_string(&snap_doc)?,
    };
    doc.checkpoints.push(checkpoint);

    let full_json = serde_json::to_string(&doc)?;
    let decoded: ProjectDocument = serde_json::from_str(&full_json)?;
    assert_eq!(decoded.checkpoints.len(), 1);
    assert_eq!(decoded.checkpoints[0].name, "Baseline Lock");

    let restored: ProjectDocument = serde_json::from_str(&decoded.checkpoints[0].snapshot_json)?;
    assert!(restored.checkpoints.is_empty());
    assert_eq!(restored.data_sheets.len(), 1);
    assert_eq!(restored.title, "Checkpoint Study");
    Ok(())
}

#[test]
fn generated_sequence_x_exclusion_and_nested_clone_and_thousands_grouping() -> TestResult {
    // 1. GeneratedSequence X exclusions honored across value, summary, and active pairs.
    for (prog, x1, x2) in [(SequenceProgression::Arithmetic, 3.0, 5.0), (SequenceProgression::Geometric, 2.0, 4.0)] {
        let mut xy =
            XyTable::new_with_x_mode(XColumnMode::GeneratedSequence { start: 1.0, step: 2.0, progression: prog }, SubcolumnMode::Single, 1, 3)?;
        xy.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::number(30.0)]].into();
        let mut ds = DataSheet::new("xy-gen", "Generated X", TableArchetype::Xy(xy))?;
        ds.set_x_or_time_excluded(0, 0, true)?;
        let TableArchetype::Xy(ref xy) = ds.archetype else { panic!("expected Xy") };
        assert_eq!(
            (xy.raw_x_value_at(0), xy.materialized_x_cell_at(0), xy.x_value_at(0), xy.x_summary_at(0)),
            (Some(1.0), Cell::excluded_number(1.0), None, Ok(None))
        );
        assert_eq!((xy.x_value_at(1), xy.active_xy_pairs(0)), (Some(x1), vec![(x1, 20.0), (x2, 30.0)]));
        ds.set_x_or_time_excluded(0, 0, false)?;
        let TableArchetype::Xy(ref xy) = ds.archetype else { panic!("expected Xy") };
        assert_eq!((xy.x_value_at(0), xy.active_xy_pairs(0)), (Some(1.0), vec![(1.0, 10.0), (x1, 20.0), (x2, 30.0)]));
    }

    // 2. Nested clone_structure preserves Y cells when widening & bounds subcolumn titles at MAX_TITLE_BYTES.
    let mut tbl = NestedTable::new(2, 2, 3)?;
    tbl.groups[0].title = String::from("Vehicle");
    tbl.groups[0].cells[0] = vec![Cell::number(11.0), Cell::number(12.0)];
    tbl.groups[0].cells[1] = vec![Cell::number(13.0), Cell::excluded_number(14.0)];
    tbl.groups[1].cells[0] = vec![Cell::number(21.0), Cell::number(22.0)];
    let ds = DataSheet::new("nest-src", "Nested Source", TableArchetype::Nested(tbl))?;
    let opts = |clear_y_values, override_replicates| CloneDataSheetOptions {
        title: String::from("Clone"),
        keep_x_values: true,
        clear_y_values,
        clear_column_titles: false,
        clear_row_titles: false,
        override_replicates: Some(override_replicates),
        override_subcolumn_mode: None,
    };
    let widened = ds.clone_structure("nest-wide", &opts(false, 4))?;
    let TableArchetype::Nested(ref wnt) = widened.archetype else { panic!("expected Nested") };
    assert_eq!(wnt.groups[0].biological_unit_count(), 4);
    assert_eq!(wnt.groups[0].cells[0], vec![Cell::number(11.0), Cell::number(12.0), Cell::empty(), Cell::empty()]);
    assert_eq!(wnt.groups[0].cells[1], vec![Cell::number(13.0), Cell::excluded_number(14.0), Cell::empty(), Cell::empty()]);
    assert_eq!(wnt.groups[1].cells[0], vec![Cell::number(21.0), Cell::number(22.0), Cell::empty(), Cell::empty()]);
    assert_eq!(ds.clone_structure("nest-clear", &opts(true, 4))?.cell(CellCoord::new(0, 0, 0)), Some(&Cell::empty()));

    for long_title in ["A".repeat(MAX_TITLE_BYTES), "α".repeat(MAX_TITLE_BYTES / 2)] {
        let grp = NestedGroupColumn::new(long_title, 2, 2)?;
        assert!(grp.title.len() == MAX_TITLE_BYTES && grp.subcolumn_titles.iter().all(|s| s.len() <= MAX_TITLE_BYTES));
        let nested = NestedTable { row_titles: vec![String::new(); 2], row_titles_expanded: false, groups: vec![grp] };
        nested.validate()?;
        let cloned = DataSheet::new("nest-long", "Long", TableArchetype::Nested(nested))?.clone_structure("nest-long-c", &opts(false, 3))?;
        cloned.validate()?;
        let TableArchetype::Nested(ref cnt) = cloned.archetype else { panic!("expected Nested") };
        assert!(cnt.groups[0].subcolumn_titles.len() == 3 && cnt.groups[0].subcolumn_titles.iter().all(|s| s.len() <= MAX_TITLE_BYTES));
    }

    // 3. Leading-zero thousands groups rejected in strip_thousands_grouping, parse_import_number, and infer_number_separators.
    for (s, exp) in [("0,123", None), ("00,123", None), ("0,000", None), ("0", Some("0")), ("1,000", Some("1000")), ("12,345,678", Some("12345678"))]
    {
        assert_eq!(strip_thousands_grouping(s, &[',']).as_deref(), exp, "{s}");
    }
    for (s, exp) in [("0,123", None), ("0,000.5", None), ("0.123", Some(0.123)), ("1,234.56", Some(1234.56))] {
        assert_eq!(parse_import_number(s, '.', Some(',')), exp, "{s}");
    }
    assert_eq!(infer_number_separators(["0,000.5", "0,123"].into_iter(), ';'), (',', None));
    assert_eq!(infer_number_separators(["1,234.56", "2,000.00"].into_iter(), ';'), ('.', Some(',')));
    // CB-1704 & CB-1709: tab-separated thousands-grouped counts stay dot-decimal with comma thousands,
    // while semicolon-delimited European CSV with ambiguous 3-digit comma fractions stays comma-decimal.
    assert_eq!(infer_number_separators(["1,234", "12,345", "2,500", "10,100"].into_iter(), '\t'), ('.', Some(',')));
    assert_eq!(infer_number_separators(["1,234", "12,345", "999", "800"].into_iter(), '\t'), ('.', Some(',')));
    assert_eq!(infer_number_separators(["1,5", "2,75"].into_iter(), '\t'), (',', None));
    assert_eq!(infer_number_separators(["1,234", "2,500"].into_iter(), ';'), (',', None));
    Ok(())
}

#[test]
fn excluded_cell_count_all_archetypes_and_analysis_scoped_resolution() -> Result<(), curvebook_doc::DocError> {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, ContingencyTable, DescriptiveSpec, GroupedTable, LinearRegressionSpec,
        MultipleVariablesTable, ObservationAccounting, ObservationAccountingKind, PartsOfWholeTable, ResultSheet, ResultStatus, SurvivalTable,
        TwoGroupSpec, analysis_uses_xy_x, analyzed_column_indices, count_excluded_cells_scoped, resolve_result_excluded_cell_count,
    };

    // 1. Exhaustive table-wide excluded_cell_count across all 8 archetypes.
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 3)?;
    xy.x_cells[0][0] = Cell::excluded_number(1.0);
    xy.data_sets[0].cells[1][1] = Cell::excluded_number(10.0);
    xy.data_sets[1].cells[2][0] = Cell::excluded_number(20.0);
    let xy_ds = DataSheet::new("xy-ex", "XY", TableArchetype::Xy(xy))?;
    assert_eq!(xy_ds.excluded_cell_count(), 3);

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 3)?;
    col.data_sets[0].cells[0][0] = Cell::excluded_number(5.0);
    col.data_sets[2].cells[1][0] = Cell::excluded_number(9.0);
    let col_ds = DataSheet::new("col-ex", "Col", TableArchetype::Column(col))?;
    assert_eq!(col_ds.excluded_cell_count(), 2);

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    grp.data_sets[1].cells[0][1] = Cell::excluded_number(4.0);
    assert_eq!(TableArchetype::Grouped(grp).excluded_cell_count(), 1);

    let mut cont = ContingencyTable::new(2, 2)?;
    cont.data_sets[0].cells[1][0] = Cell::excluded_number(7.0);
    assert_eq!(TableArchetype::Contingency(cont).excluded_cell_count(), 1);

    let mut surv = SurvivalTable::new(2, 3)?;
    surv.times[0] = Cell::excluded_number(12.0);
    surv.cohorts[1].cells[2][0] = Cell::excluded_number(1.0);
    assert_eq!(TableArchetype::Survival(surv).excluded_cell_count(), 2);

    let mut pow = PartsOfWholeTable::new(1, 3)?;
    pow.data_sets[0].cells[0][0] = Cell::excluded_number(30.0);
    assert_eq!(TableArchetype::PartsOfWhole(pow).excluded_cell_count(), 1);

    let mut mv = MultipleVariablesTable::new(2, 3)?;
    mv.variables[1].cells[2] = Cell::excluded_number(99.0);
    assert_eq!(TableArchetype::MultipleVariables(mv).excluded_cell_count(), 1);

    let mut nested = NestedTable::new(2, 2, 2)?;
    nested.groups[0].cells[1][0] = Cell::excluded_number(3.0);
    nested.groups[1].cells[0][1] = Cell::excluded_number(6.0);
    assert_eq!(TableArchetype::Nested(nested).excluded_cell_count(), 2);

    // 2. Analysis-scoped exclusion counts respect analyzed columns and X-column usage.
    let mut xy_lin_spec = AnalysisSpec::new("res-lin", "xy-ex", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    xy_lin_spec.selected_data_sets = vec![0];
    assert!(analysis_uses_xy_x(&xy_lin_spec.kind));
    assert_eq!(analyzed_column_indices(&xy_ds, &xy_lin_spec), vec![0]);
    assert_eq!(count_excluded_cells_scoped(&xy_ds, &xy_lin_spec, &[0]), 2); // x_cells[0][0] + data_sets[0]

    let mut xy_desc_spec = AnalysisSpec::new("res-desc", "xy-ex", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?;
    xy_desc_spec.selected_data_sets = vec![0];
    assert!(!analysis_uses_xy_x(&xy_desc_spec.kind));
    assert_eq!(count_excluded_cells_scoped(&xy_ds, &xy_desc_spec, &[0]), 1); // data_sets[0] only, X excluded ignored

    // 3. resolve_result_excluded_cell_count uses observation_accounting when UpToDate, else falls back to scoped count.
    let two_group_spec = AnalysisSpec::new("res-2g", "col-ex", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))?;
    let mut rs = ResultSheet::new(two_group_spec)?;
    // Default TwoGroupComparison on ColumnTable analyzes [0, 1]; col 2's excluded cell is outside scope.
    assert_eq!(analyzed_column_indices(&col_ds, &rs.analysis), vec![0, 1]);
    assert_eq!(resolve_result_excluded_cell_count(&col_ds, &rs), 1);

    rs.status = ResultStatus::UpToDate;
    rs.observation_accounting = Some(ObservationAccounting {
        kind: ObservationAccountingKind::Unpaired,
        analyzed: 4,
        events: None,
        censored: None,
        excluded_cells: 7,
        omitted_excluded: 1,
        omitted_non_numeric: 0,
        omitted_invalid: 0,
        omitted_missing: 0,
        omitted_out_of_range: 0,
        ignored_non_numeric_cells: 0,
    });
    assert_eq!(resolve_result_excluded_cell_count(&col_ds, &rs), 7);
    rs.status = ResultStatus::Dirty;
    assert_eq!(resolve_result_excluded_cell_count(&col_ds, &rs), 1);

    // 4. analyzed_column_indices unions spec-referenced columns even when selected_data_sets is non-empty (CB-1253).
    let mut ba_spec = AnalysisSpec::new(
        "res-ba-scoped",
        "col-ex",
        AnalysisKind::BlandAltman(curvebook_doc::BlandAltmanSpec { column_a: 0, column_b: 2, ..Default::default() }),
    )?;
    ba_spec.selected_data_sets = vec![0];
    assert_eq!(analyzed_column_indices(&col_ds, &ba_spec), vec![0, 2]);
    assert_eq!(count_excluded_cells_scoped(&col_ds, &ba_spec, &analyzed_column_indices(&col_ds, &ba_spec)), 2);

    // 5. analysis_uses_xy_x includes Math { zero_x_substitute: Some(_) }, SelectAndTransform, and RowStatistics.
    let zero_sub_spec = AnalysisSpec::new(
        "res-zero-sub",
        "xy-ex",
        AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::Math {
            x_transform: None,
            y_transform: None,
            error_propagation: curvebook_doc::ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: Some(1e-6),
            asymmetric_ci_policy: curvebook_doc::AsymmetricCiTransformPolicy::default(),
        }),
    )?;
    let select_tx_spec = AnalysisSpec::new(
        "res-select-tx",
        "xy-ex",
        AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: curvebook_doc::TableKind::Xy,
            derived_columns: Vec::new(),
            complete_rows_only: false,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: None,
        }),
    )?;
    let row_stats_spec = AnalysisSpec::new("res-row-stats", "xy-ex", AnalysisKind::RowStatistics(curvebook_doc::RowStatisticsSpec::default()))?;
    for mut spec in [zero_sub_spec, select_tx_spec, row_stats_spec] {
        spec.selected_data_sets = vec![0];
        assert!(analysis_uses_xy_x(&spec.kind), "expected analysis_uses_xy_x == true for {:?}", spec.kind);
        assert_eq!(count_excluded_cells_scoped(&xy_ds, &spec, &[0]), 2);
    }

    // 6. FactorialAnova & Ancova factor-level control indices are not table column indices (CB-1360).
    let mut grp_cb = curvebook_doc::GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 2)?;
    grp_cb.data_sets[0].cells[0][0] = Cell::excluded_number(1.0);
    grp_cb.data_sets[1].cells[0][0] = Cell::number(2.0);
    grp_cb.data_sets[2].cells[0][0] = Cell::number(3.0);
    let grp_ds = DataSheet::new("grp-cb1360", "Grouped", TableArchetype::Grouped(grp_cb))?;
    let mut fac_spec = AnalysisSpec::new(
        "res-fac",
        "grp-cb1360",
        AnalysisKind::FactorialAnova(curvebook_doc::FactorialAnovaSpec {
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 },
                control_column: Some(0),
                ..curvebook_doc::MultiplicitySpec::default()
            },
            ..curvebook_doc::FactorialAnovaSpec::default()
        }),
    )?;
    fac_spec.selected_data_sets = vec![1, 2];
    let fac_cols = analyzed_column_indices(&grp_ds, &fac_spec);
    assert_eq!(fac_cols, vec![1, 2], "FactorialAnova factor-level control 0 must not pull data set 0 into analyzed columns");
    assert_eq!(count_excluded_cells_scoped(&grp_ds, &fac_spec, &fac_cols), 0);

    let mut mv_cb = MultipleVariablesTable::new(4, 3)?;
    mv_cb.variables[0].cells[0] = Cell::excluded_number(99.0);
    let mv_ds = DataSheet::new("mv-cb1360", "MV", TableArchetype::MultipleVariables(mv_cb))?;
    let ancova_spec = AnalysisSpec::new(
        "res-ancova",
        "mv-cb1360",
        AnalysisKind::Ancova(curvebook_doc::AncovaSpec {
            response_column: 1,
            group_column: 2,
            covariate_columns: vec![3],
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 },
                control_column: Some(0),
                ..curvebook_doc::MultiplicitySpec::default()
            },
            ..curvebook_doc::AncovaSpec::default()
        }),
    )?;
    let ancova_cols = analyzed_column_indices(&mv_ds, &ancova_spec);
    assert_eq!(ancova_cols, vec![1, 2, 3], "Ancova group-level control 0 must not pull variable column 0 into analyzed columns");
    assert_eq!(count_excluded_cells_scoped(&mv_ds, &ancova_spec, &ancova_cols), 0);

    // One-way ANOVA Dunnett control IS a column index and remains included.
    let mut ow_spec = AnalysisSpec::new(
        "res-ow",
        "col-ex",
        AnalysisKind::OneWayAnova(curvebook_doc::OneWayAnovaSpec {
            multiplicity: curvebook_doc::MultiplicitySpec {
                method: curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 },
                control_column: Some(0),
                ..curvebook_doc::MultiplicitySpec::default()
            },
            ..curvebook_doc::OneWayAnovaSpec::default()
        }),
    )?;
    ow_spec.selected_data_sets = vec![1, 2];
    assert_eq!(analyzed_column_indices(&col_ds, &ow_spec), vec![0, 1, 2]);

    Ok(())
}

#[test]
fn xy_table_presummarized_pairs_generated_validation_and_x_cell_audit() -> TestResult {
    // 1. active_xy_pairs validates parametric pre-summarized Y rows via SummarizedPoint::reconstruct.
    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let mut xy = XyTable::new(mode, 1, 5)?;
        for r in 0..5 {
            xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        }
        // Row 0: valid parametric summary
        xy.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(2.0), Cell::number(4.0)];
        // Row 1: N = 0 (invalid)
        xy.data_sets[0].cells[1] = vec![Cell::number(20.0), Cell::number(2.0), Cell::number(0.0)];
        // Row 2: negative spread (invalid)
        xy.data_sets[0].cells[2] = vec![Cell::number(30.0), Cell::number(-1.0), Cell::number(3.0)];
        // Row 3: missing N (invalid)
        xy.data_sets[0].cells[3] = vec![Cell::number(40.0), Cell::number(2.0), Cell::empty()];
        // Row 4: missing spread (invalid)
        xy.data_sets[0].cells[4] = vec![Cell::number(50.0), Cell::empty(), Cell::number(3.0)];
        assert_eq!(xy.active_xy_pairs(0), vec![(1.0, 10.0)], "mode={mode:?} must omit malformed summary rows");
    }

    // 2. XyTable::validate rejects non-finite GeneratedSequence start/step, and materialized_x_cell_at preserves excluded on overflow.
    for (start, step) in [(f64::NAN, 1.0), (1.0, f64::INFINITY), (f64::NEG_INFINITY, 2.0)] {
        let mut bad_xy = XyTable::new(SubcolumnMode::Single, 1, 2)?;
        bad_xy.x_mode = XColumnMode::GeneratedSequence { start, step, progression: SequenceProgression::Arithmetic };
        bad_xy.x_cells = vec![Vec::new(); 2].into();
        let err = bad_xy.validate().unwrap_err();
        assert!(matches!(err, curvebook_doc::DocError::InvalidCellValue { reason: "x_mode.generated_sequence", .. }), "{err:?}");
    }

    let mut geom_xy = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 1.0, step: 1e200, progression: SequenceProgression::Geometric },
        SubcolumnMode::Single,
        1,
        4,
    )?;
    let mut ds_geom = DataSheet::new("xy-geom-ovf", "Geom Overflow", TableArchetype::Xy(geom_xy.clone()))?;
    ds_geom.set_x_or_time_excluded(2, 0, true)?;
    let TableArchetype::Xy(ref geom_after) = ds_geom.archetype else { panic!("expected Xy") };
    assert_eq!(geom_after.raw_x_value_at(2), None);
    assert_eq!(geom_after.materialized_x_cell_at(2), Cell { value: curvebook_doc::CellValue::Empty, excluded: true });
    assert_eq!(geom_after.materialized_x_cell_at(3), Cell { value: curvebook_doc::CellValue::Empty, excluded: false });

    // 3. x_cell_audit_at returns consistent (excluded, non_numeric, has_entry) across Numbers and GeneratedSequence.
    assert_eq!(geom_after.x_cell_audit_at(0), (false, false, true)); // finite generated value
    assert_eq!(geom_after.x_cell_audit_at(2), (true, false, true)); // excluded overflowed generated row
    assert_eq!(geom_after.x_cell_audit_at(3), (false, false, false)); // unexcluded overflowed generated row
    assert_eq!(geom_after.x_cell_audit_at(99), (false, false, false)); // out of bounds

    // Stale text left in x_cells under GeneratedSequence must not report non_numeric.
    geom_xy.x_cells = vec![vec![Cell::text("stale")], vec![Cell::excluded_text("stale")], vec![Cell::empty()], vec![Cell::empty()]].into();
    assert_eq!(geom_xy.x_cell_audit_at(0), (false, false, true));
    assert_eq!(geom_xy.x_cell_audit_at(1), (true, false, true));

    let mut num_xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(2) }, SubcolumnMode::Single, 1, 5)?;
    num_xy.x_cells[0] = vec![Cell::number(1.0), Cell::number(2.0)];
    num_xy.x_cells[1] = vec![Cell::excluded_number(1.0), Cell::empty()];
    num_xy.x_cells[2] = vec![Cell::text("bad"), Cell::number(2.0)];
    num_xy.x_cells[3] = vec![Cell::empty(), Cell::empty()];
    num_xy.x_cells[4] = vec![Cell::excluded_text("bad"), Cell::empty()];
    assert_eq!(num_xy.x_cell_audit_at(0), (false, false, true));
    assert_eq!(num_xy.x_cell_audit_at(1), (true, false, true));
    assert_eq!(num_xy.x_cell_audit_at(2), (false, true, true));
    assert_eq!(num_xy.x_cell_audit_at(3), (false, false, false));
    assert_eq!(num_xy.x_cell_audit_at(4), (true, false, true));
    assert_eq!(num_xy.x_cell_audit_at(5), (false, false, false));
    Ok(())
}

#[test]
fn pin_unscoped_info_hooks_pins_each_info_sheet_to_own_id_and_axis_validates_gap_and_ticks() -> TestResult {
    use curvebook_doc::{AxisSegment, AxisSpec, DocError, FloatingNote, InfoSheet, NoteId, ProjectDocument, RectPt, SheetId};

    // 1. pin_unscoped_info_hooks_with_id pins every InfoSheet's own notes to &info.id.
    let mut doc = ProjectDocument::new("Multi-Info Pin")?;
    let mut info_a = InfoSheet::new_preseeded("info-a", "Info A")?;
    info_a.notes_markdown = String::from("Dose={{info:Dose}}");
    info_a.floating_notes.push(FloatingNote {
        id: NoteId::new("n-a"),
        fill_color: FloatingNote::DEFAULT_FILL,
        bounds_pt: RectPt::new(0.0, 0.0, 100.0, 40.0),
        minimized: false,
        body_markdown: String::from("Note={{info:Batch}}"),
    });
    let mut info_b = InfoSheet::new_preseeded("info-b", "Info B")?;
    info_b.notes_markdown = String::from("Dose={{info:Dose}}");
    info_b.floating_notes.push(FloatingNote {
        id: NoteId::new("n-b"),
        fill_color: FloatingNote::DEFAULT_FILL,
        bounds_pt: RectPt::new(0.0, 0.0, 100.0, 40.0),
        minimized: false,
        body_markdown: String::from("Note={{info:Batch}}"),
    });
    doc.add_info_sheet(info_a)?;
    doc.add_info_sheet(info_b)?;

    curvebook_doc::remap::pin_unscoped_info_hooks_with_id(&mut doc, &SheetId::new("sentinel-unresolved"));
    assert_eq!(doc.info_sheets[0].notes_markdown, "Dose={{info:info-a:Dose}}");
    assert_eq!(doc.info_sheets[0].floating_notes[0].body_markdown, "Note={{info:info-a:Batch}}");
    assert_eq!(doc.info_sheets[1].notes_markdown, "Dose={{info:info-b:Dose}}");
    assert_eq!(doc.info_sheets[1].floating_notes[0].body_markdown, "Note={{info:info-b:Batch}}");

    // 2. AxisSpec rejects negative gap_width_pt and non-positive major_tick_interval.
    let mut ok_axis = AxisSpec::linear("X");
    ok_axis.gap_width_pt = 0.0;
    ok_axis.segments[0].major_tick_interval = Some(2.5);
    ok_axis.validate()?;

    let mut neg_gap = AxisSpec::linear("X");
    neg_gap.gap_width_pt = -0.5;
    assert!(matches!(neg_gap.validate(), Err(DocError::InvalidGraphSpec { field: "axis.gap_width_pt", .. })));

    for bad_tick in [0.0, -1.0] {
        let mut bad_axis = AxisSpec::linear("X");
        bad_axis.segments[0] = AxisSegment { major_tick_interval: Some(bad_tick), ..AxisSegment::default() };
        assert!(matches!(bad_axis.validate(), Err(DocError::InvalidGraphSpec { field: "axis.segments.major_tick_interval", .. })));
    }
    Ok(())
}

#[test]
fn zero_dose_anchor_constructor_and_serde_roundtrip() -> TestResult {
    use curvebook_doc::{AxisSegment, AxisSpec, BreakOrnament, GraphAxisScale};

    let broken = AxisSpec::broken_log10_with_zero("Dose (M)");
    broken.validate()?;
    assert_eq!(broken.title, "Dose (M)");
    assert_eq!(broken.segments.len(), 2);
    assert_eq!(broken.break_ornament, BreakOrnament::DoubleSlash);
    assert!(broken.segments[0].zero_dose_anchor);
    assert_eq!(broken.segments[0].scale, GraphAxisScale::Linear);
    assert_eq!(broken.segments[0].min, None);
    assert_eq!(broken.segments[0].max, None);
    assert!((broken.segments[0].length_share - 0.12).abs() < 1e-12);
    assert!(!broken.segments[1].zero_dose_anchor);
    assert_eq!(broken.segments[1].scale, GraphAxisScale::Log10);
    assert_eq!(broken.segments[1].min, None);
    assert_eq!(broken.segments[1].max, None);
    assert!((broken.segments[1].length_share - 0.88).abs() < 1e-12);

    let default_json = serde_json::to_string(&AxisSegment::default())?;
    assert!(!default_json.contains("zero_dose_anchor"), "false flag must be skipped in JSON: {default_json}");
    let legacy_decoded: AxisSegment = serde_json::from_str(&default_json)?;
    assert!(!legacy_decoded.zero_dose_anchor);

    let broken_json = serde_json::to_string(&broken)?;
    assert!(broken_json.contains("\"zero_dose_anchor\":true"), "true flag must serialize: {broken_json}");
    let broken_decoded: AxisSpec = serde_json::from_str(&broken_json)?;
    assert_eq!(broken_decoded, broken);

    let mut non_anchor = AxisSpec::broken_log10_with_zero("X");
    non_anchor.segments[0].zero_dose_anchor = false;
    assert!(!broken.has_compatible_link_structure(&non_anchor));
    assert!(broken.has_compatible_link_structure(&AxisSpec::broken_log10_with_zero("Other")));
    Ok(())
}

#[test]
fn zero_dose_anchor_validation_invariants() -> TestResult {
    use curvebook_doc::{AxisSpec, DocError, GraphAxisScale};

    for log_scale in [GraphAxisScale::Log10, GraphAxisScale::Log2, GraphAxisScale::Ln] {
        let mut axis = AxisSpec::broken_log10_with_zero("Dose");
        axis.segments[1].scale = log_scale;
        axis.validate()?;
    }

    let assert_rejected = |axis: AxisSpec| {
        assert!(matches!(axis.validate(), Err(DocError::InvalidGraphSpec { field: "axis.segments.zero_dose_anchor", .. })));
    };

    let mut single_seg = AxisSpec::linear("X");
    single_seg.segments[0].zero_dose_anchor = true;
    assert_rejected(single_seg);

    let mut on_seg1 = AxisSpec::broken_log10_with_zero("X");
    on_seg1.segments[1].zero_dose_anchor = true;
    assert_rejected(on_seg1);

    let mut non_linear_seg0 = AxisSpec::broken_log10_with_zero("X");
    non_linear_seg0.segments[0].scale = GraphAxisScale::Log10;
    assert_rejected(non_linear_seg0);

    let mut explicit_min = AxisSpec::broken_log10_with_zero("X");
    explicit_min.segments[0].min = Some(-0.5);
    assert_rejected(explicit_min);

    let mut explicit_max = AxisSpec::broken_log10_with_zero("X");
    explicit_max.segments[0].max = Some(0.5);
    assert_rejected(explicit_max);

    for bad_seg1_scale in [GraphAxisScale::Linear, GraphAxisScale::Reciprocal, GraphAxisScale::Symlog10 { linthresh: 1.0 }] {
        let mut non_log_seg1 = AxisSpec::broken_log10_with_zero("X");
        non_log_seg1.segments[1].scale = bad_seg1_scale;
        assert_rejected(non_log_seg1);
    }
    Ok(())
}
