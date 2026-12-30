use curvebook_doc::{
    BaselineOperation, Cell, CellCoord as Cc, CellValue, ColumnDesignHint, ColumnEqualsFilter, ColumnTable, DataSheet, DocError, GroupedTable,
    ImportFilterSpec as Ifs, ImportLinkSpec, ImportPlacementSpec as Ips, ImportReshapeMode, LinkSource, LinkedDataRegion, MAX_TITLE_BYTES,
    MultipleVariablesTable, NestedTable, PlacementMode, SequenceProgression, SheetCellRange, SubcolumnMode, TableArchetype, VariableRole,
};

use super::{
    ImportPipelineOptions, ImportPipelineReport, ImportSourcePayload, Stage2TargetContext, apply_import_link_pipeline, apply_stage2_filter,
    extract_stage1, parse_delimited_text, target_needs_literal_reparse,
};
use crate::error::TransformError;
use crate::test_helpers as th;

fn col_dst(id: &str, cols: usize, rows: usize) -> DataSheet {
    DataSheet::new(id, "Target", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols, rows).unwrap())).unwrap()
}

fn clip(filter: Ifs, placement: Ips) -> ImportLinkSpec {
    ImportLinkSpec { source: LinkSource::Clipboard, filter, placement }
}

fn rng(a: (usize, usize, usize), b: (usize, usize, usize)) -> SheetCellRange {
    SheetCellRange::new(Cc::new(a.0, a.1, a.2), Cc::new(b.0, b.1, b.2))
}

fn csv(target: &mut DataSheet, spec: &ImportLinkSpec, text: &str) -> Result<ImportPipelineReport, TransformError> {
    let p = ImportSourcePayload::DelimitedText { text, delimiter: ',', decimal_separator: '.' };
    apply_import_link_pipeline(target, spec, p, &ImportPipelineOptions::default(), None)
}

#[test]
fn aud_04_12_unstack_skips_excluded_group_keys() {
    let mut target = col_dst("dst-unstack", 2, 2);
    let spec = clip(
        Ifs { unstack_group_column: Some(0), parse_asterisk_exclusions: true, ..Default::default() },
        Ips { propagate_title_header: true, ..Default::default() },
    );
    csv(&mut target, &spec, "Ctrl,10\nCtrl*,999\nDrug,20\n").unwrap();
    let col = th::as_col(&target);
    assert_eq!((col.data_sets[0].title.as_str(), col.data_sets[1].title.as_str()), ("Ctrl", "Drug"));
    assert_eq!(
        (col.data_sets[0].cells[0][0].active_number(), col.data_sets[0].cells[1][0].is_empty(), col.data_sets[1].cells[0][0].active_number()),
        (Some(10.0), true, Some(20.0))
    );
}

#[test]
fn aud_04_13_place_grid_handles_nested_biological_units() {
    let mut target = DataSheet::new("dst-nested", "Nested", TableArchetype::Nested(NestedTable::new(2, 3, 2).unwrap())).unwrap();
    let anchor = |sub| clip(Ifs::default(), Ips { anchor: Cc::new(0, 0, sub), ..Default::default() });
    assert_eq!(csv(&mut target, &anchor(0), "1,2,3,4,5,6\n7,8,9,10,11,12\n").unwrap().target_range, rng((0, 0, 0), (1, 1, 2)));
    let TableArchetype::Nested(nt) = &target.archetype else { panic!("expected Nested") };
    assert_eq!(nt.groups.len(), 2);
    assert_eq!((th::num(&nt.groups[0].cells[0][2]), th::num(&nt.groups[1].cells[0][0]), th::num(&nt.groups[1].cells[1][2])), (3.0, 4.0, 12.0));
    assert_eq!(csv(&mut target, &anchor(1), "99,100\n").unwrap().target_range, rng((0, 0, 1), (0, 0, 2)));
    assert!(matches!(csv(&mut target, &anchor(3), "1\n"), Err(TransformError::InvalidSpec { .. })));
}

#[test]
fn aud_04_15_place_grid_target_range_tracks_lexicographic_end() {
    let grp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 2).unwrap();
    let mut target = DataSheet::new("dst-grp", "Grouped", TableArchetype::Grouped(grp)).unwrap();
    let spec = clip(Ifs::default(), Ips { anchor: Cc::new(0, 0, 0), ..Default::default() });
    assert_eq!(csv(&mut target, &spec, "1,2,3,4,5\n").unwrap().target_range, rng((0, 0, 0), (0, 1, 0)));
}

#[test]
fn aud_04_16_ensure_sheet_rows_keeps_generated_sequence_x_cells_rectangular() {
    let xy = th::xy_gen_seq(0.0, 1.0, SequenceProgression::Arithmetic, SubcolumnMode::Single, 1, 2);
    let mut sheet = DataSheet::new("xy-gen", "GenSeq", TableArchetype::Xy(xy)).unwrap();
    sheet.set_x_or_time_excluded(0, 0, true).unwrap();
    let spec = clip(Ifs::default(), Ips { mode: PlacementMode::AppendRows, ..Default::default() });
    csv(&mut sheet, &spec, "10\n20\n").unwrap();
    sheet.validate().unwrap();
    let xc = &th::as_xy(&sheet).x_cells;
    assert!(xc.len() == 4 && xc.iter().all(|row| row.len() == 1) && xc[0][0].excluded && !xc[3][0].excluded);
}

#[test]
fn aud_04_17_insert_rows_shifts_linked_regions_and_saturates_exclusion_notes() {
    let mut target = col_dst("dst-ins", 2, 4);
    target.set_cell(Cc::new(2, 1, 0), Cell { value: CellValue::Number(77.0), excluded: true }).unwrap();
    target.exclusion_notes.extend([th::excl_note(2, 1, 0, "outlier", "Shifted"), th::excl_note(usize::MAX, 0, 0, "stale", "Saturates")]);
    target.linked_regions.push(LinkedDataRegion {
        id: String::from("link-1"),
        spec: clip(Ifs::default(), Ips { anchor: Cc::new(2, 1, 0), ..Default::default() }),
        target_range: rng((2, 1, 0), (3, 1, 0)),
        provenance_summary: String::from("existing"),
        owned_cells: None,
        source_digest: None,
        record_source_constants: false,
    });
    let spec = clip(Ifs::default(), Ips { mode: PlacementMode::InsertRows, anchor: Cc::new(0, 0, 0), ..Default::default() });
    csv(&mut target, &spec, "1\n2\n3\n").unwrap();
    assert_eq!((target.linked_regions[0].target_range, target.linked_regions[0].spec.placement.anchor.row), (rng((5, 1, 0), (6, 1, 0)), 5));
    assert_eq!(
        (target.exclusion_notes.len(), target.exclusion_notes[0].coord, target.exclusion_notes[0].reason_tag.as_str()),
        (1, Cc::new(5, 1, 0), "outlier")
    );
    assert!(target.cell(Cc::new(5, 1, 0)).unwrap().excluded);
}

#[test]
fn aud_04_18_and_43_header_validation_propagation_decimal_sep_and_unique_link_ids() {
    let mut target = col_dst("dst-hdr", 1, 1);
    let long_csv = format!("{},42\n", "G".repeat(MAX_TITLE_BYTES + 10));
    let mut spec = clip(Ifs { unstack_group_column: Some(0), ..Default::default() }, Ips { propagate_title_header: true, ..Default::default() });
    assert!(matches!(csv(&mut target, &spec, &long_csv), Err(TransformError::Doc(DocError::TitleTooLong { .. }))));
    assert!(target.cell(Cc::new(0, 0, 0)).unwrap().is_empty());

    spec.placement.transpose = true;
    csv(&mut target, &spec, "G1,10\nG2,20\n").unwrap();
    assert_ne!(th::as_col(&target).data_sets[0].title, "G1");

    let mut plain = col_dst("dst-plain", 2, 1);
    let plain_spec = clip(Ifs::default(), Ips { propagate_title_header: true, ..Default::default() });
    assert_eq!(csv(&mut plain, &plain_spec, "Ctrl,Drug\n10,20\n30,40\n").unwrap().rows_placed, 2);
    let cp = th::as_col(&plain);
    assert_eq!((cp.data_sets[0].title.as_str(), cp.data_sets[1].title.as_str()), ("Ctrl", "Drug"));
    assert_eq!(cp.data_sets[0].cells[0][0], Cell { value: CellValue::Number(10.0), excluded: false });

    assert!(matches!(parse_delimited_text("105,2", ',', '0', false), Err(TransformError::InvalidSpec { .. })));

    let mut lnk = col_dst("dst-lnk", 1, 1);
    let file_spec = ImportLinkSpec {
        source: LinkSource::ExternalDelimitedFile { path: String::from("a.csv"), delimiter: ',', decimal_separator: '.', relative_path: None },
        filter: Ifs::default(),
        placement: Ips::default(),
    };
    csv(&mut lnk, &file_spec, "1\n").unwrap();
    csv(&mut lnk, &file_spec, "2\n").unwrap();
    assert_eq!((lnk.linked_regions[0].id.as_str(), lnk.linked_regions[1].id.as_str()), ("link-1", "link-2"));
    lnk.linked_regions.try_remove(0);
    csv(&mut lnk, &file_spec, "3\n").unwrap();
    assert!(lnk.linked_regions.len() == 2 && lnk.linked_regions[0].id != lnk.linked_regions[1].id);
}

#[test]
fn r10_33_live_link_missing_sentinels_filter_pattern_and_plate_reshapes() {
    use super::ImportReshapeMode;
    // 1. Custom missing_sentinels + filter_pattern persist on ImportFilterSpec.
    let mut target = col_dst("dst-filt", 2, 1);
    let filt_spec = ImportLinkSpec {
        source: LinkSource::ExternalDelimitedFile { path: String::from("plate.csv"), delimiter: ',', decimal_separator: '.', relative_path: None },
        filter: Ifs {
            missing_sentinels: vec![String::from("BLQ"), String::from("ND")],
            filter_pattern: Some(String::from("ctrl")),
            ..Default::default()
        },
        placement: Ips::default(),
    };
    csv(&mut target, &filt_spec, "10.0,BLQ\nCtrl_1,20.0\nND,30.0\n").unwrap();
    assert_eq!(target.cell(Cc::new(0, 0, 0)).unwrap().value, CellValue::Number(10.0));
    assert!(target.cell(Cc::new(0, 1, 0)).unwrap().is_empty());
    let ctrl_cell = target.cell(Cc::new(1, 0, 0)).unwrap();
    assert!(ctrl_cell.excluded, "filter_pattern must exclude matching cell");
    assert!(target.cell(Cc::new(2, 0, 0)).unwrap().is_empty());
    assert_eq!(target.linked_regions[0].spec.filter.missing_sentinels, vec!["BLQ", "ND"]);
    assert_eq!(target.linked_regions[0].spec.filter.filter_pattern.as_deref(), Some("ctrl"));

    // 2. ByRows with values_per_row + wrap_after_rows (e.g. two 2x3 plate blocks side-by-side -> 2x6).
    let mut plate = col_dst("dst-plate", 1, 1);
    let by_rows_spec = ImportLinkSpec {
        source: LinkSource::ExternalDelimitedFile { path: String::from("wells.csv"), delimiter: ',', decimal_separator: '.', relative_path: None },
        filter: Ifs::default(),
        placement: Ips { reshape: ImportReshapeMode::ByRows { values_per_row: 3, wrap_after_rows: Some(2) }, ..Default::default() },
    };
    csv(&mut plate, &by_rows_spec, "1,2,3,4,5,6,7,8,9,10,11,12\n").unwrap();
    // Block 0 (cols 0..3): row 0 = [1,2,3], row 1 = [4,5,6]; Block 1 (cols 3..6): row 0 = [7,8,9], row 1 = [10,11,12].
    assert_eq!(plate.cell(Cc::new(0, 0, 0)).unwrap().value, CellValue::Number(1.0));
    assert_eq!(plate.cell(Cc::new(1, 2, 0)).unwrap().value, CellValue::Number(6.0));
    assert_eq!(plate.cell(Cc::new(0, 3, 0)).unwrap().value, CellValue::Number(7.0));
    assert_eq!(plate.cell(Cc::new(1, 5, 0)).unwrap().value, CellValue::Number(12.0));

    // 3. ByColumns stacking (2x2 -> 4x1).
    let mut stacked = col_dst("dst-stack", 1, 1);
    let by_cols_spec = ImportLinkSpec {
        source: LinkSource::ExternalDelimitedFile { path: String::from("cols.csv"), delimiter: ',', decimal_separator: '.', relative_path: None },
        filter: Ifs::default(),
        placement: Ips { reshape: ImportReshapeMode::ByColumns { values_per_col: None }, ..Default::default() },
    };
    csv(&mut stacked, &by_cols_spec, "1,3\n2,4\n").unwrap();
    for (r, expected) in [1.0, 2.0, 3.0, 4.0].iter().enumerate() {
        assert_eq!(stacked.cell(Cc::new(r, 0, 0)).unwrap().value, CellValue::Number(*expected));
    }

    // 4. Reject zero values_per_row / wrap_after_rows / values_per_col.
    let mut bad = col_dst("dst-bad", 1, 1);
    let zero_vpr =
        clip(Ifs::default(), Ips { reshape: ImportReshapeMode::ByRows { values_per_row: 0, wrap_after_rows: None }, ..Default::default() });
    assert!(matches!(csv(&mut bad, &zero_vpr, "1,2\n"), Err(TransformError::InvalidSpec { .. })));
    let zero_wrap =
        clip(Ifs::default(), Ips { reshape: ImportReshapeMode::ByRows { values_per_row: 2, wrap_after_rows: Some(0) }, ..Default::default() });
    assert!(matches!(csv(&mut bad, &zero_wrap, "1,2\n"), Err(TransformError::InvalidSpec { .. })));
    let zero_col = clip(Ifs::default(), Ips { reshape: ImportReshapeMode::ByColumns { values_per_col: Some(0) }, ..Default::default() });
    assert!(matches!(csv(&mut bad, &zero_col, "1,2\n"), Err(TransformError::InvalidSpec { .. })));
}

#[test]
fn apply_grid_baseline_handles_extreme_magnitude_percent_and_fractional_change() {
    // CB-378: 100 * (1e308 - 9e307) and (-1e308 - 1e308) must not overflow to Empty.
    let mut grid_pct = vec![vec![Cell::number(9e307), Cell::number(1e308)]];
    super::apply_grid_baseline(&mut grid_pct, 0, curvebook_doc::BaselineOperation::PercentChange).unwrap();
    let CellValue::Number(pct) = grid_pct[0][1].value else { panic!("expected finite percent change") };
    assert!((pct - (100.0 / 9.0)).abs() <= 1e-11, "got {pct}");

    let mut grid_frac = vec![vec![Cell::number(1e308), Cell::number(-1e308)]];
    super::apply_grid_baseline(&mut grid_frac, 0, curvebook_doc::BaselineOperation::FractionalChange).unwrap();
    let CellValue::Number(frac) = grid_frac[0][1].value else { panic!("expected finite fractional change") };
    assert!((frac - (-2.0)).abs() <= 1e-12, "got {frac}");
}

#[test]
fn validate_internal_data_extract_budget_rejects_oversized_range() {
    use curvebook_doc::{DataSheet, SequenceProgression, SheetCellRange, SubcolumnMode, TableArchetype, XColumnMode, XyTable};

    let xy = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic },
        SubcolumnMode::RawReplicates(300),
        1,
        100_000,
    )
    .unwrap();
    let sheet = DataSheet::new("big-import", "Big", TableArchetype::Xy(xy)).unwrap();
    let range = SheetCellRange { start: Cc::new(0, 0, 0), end: Cc::new(99_999, 0, 299) };
    assert!(matches!(super::validate_internal_data_extract_budget(&sheet, range), Err(TransformError::InvalidSpec { .. })));

    let small_range = SheetCellRange { start: Cc::new(0, 0, 0), end: Cc::new(9, 0, 2) };
    assert!(super::validate_internal_data_extract_budget(&sheet, small_range).is_ok());
}

fn mv_dst(id: &str, roles: &[VariableRole], rows: usize) -> DataSheet {
    let mut mv = MultipleVariablesTable::new(roles.len(), rows).unwrap();
    for (idx, role) in roles.iter().enumerate() {
        mv.variables[idx].lock_role(*role);
    }
    DataSheet::new(id, "MV Target", TableArchetype::MultipleVariables(mv)).unwrap()
}

#[test]
fn cb_1277_skip_contiguous_blanks_preserves_literal_text_missing_sentinels() {
    let mut target = mv_dst("mv-blanks", &[VariableRole::Categorical], 1);
    let spec = clip(Ifs::default(), Ips { skip_contiguous_blanks: true, ..Default::default() });
    let rep = csv(&mut target, &spec, "\n\nNa\nNA\nN/A\nnan\n\n\nCtrl\n").unwrap();
    assert_eq!(rep.rows_placed, 7);
    let expected = [Cell::empty(), Cell::text("Na"), Cell::text("NA"), Cell::text("N/A"), Cell::text("nan"), Cell::empty(), Cell::text("Ctrl")];
    for (r, exp) in expected.iter().enumerate() {
        assert_eq!(target.cell(Cc::new(r, 0, 0)).unwrap(), exp, "row {r}");
    }

    // Numeric column still collapses contiguous blanks including missing-sentinel tokens.
    let mut num_target = mv_dst("mv-num-blanks", &[VariableRole::Continuous], 1);
    let num_rep = csv(&mut num_target, &spec, "\n\nNa\nNA\n10\n").unwrap();
    assert_eq!(num_rep.rows_placed, 2);
    assert_eq!(num_target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::empty());
    assert_eq!(num_target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell::number(10.0));

    // Transposed import into LiteralText destination columns also preserves "Na"/"NA" rows.
    let mut tx_target = mv_dst("mv-tx-blanks", &[VariableRole::Categorical, VariableRole::Categorical, VariableRole::Categorical], 1);
    let tx_spec = clip(Ifs::default(), Ips { skip_contiguous_blanks: true, transpose: true, ..Default::default() });
    let tx_rep = csv(&mut tx_target, &tx_spec, "\n\nNa\nNA\n").unwrap();
    assert_eq!(tx_rep.cols_placed, 3);
    assert_eq!(tx_target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::empty());
    assert_eq!(tx_target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::text("Na"));
    assert_eq!(tx_target.cell(Cc::new(0, 2, 0)).unwrap(), &Cell::text("NA"));
}

#[test]
fn cb_1305_stage2_filters_and_asterisk_flags_preserve_literal_text_columns() {
    // 1. Unrelated filter_pattern / exclude_row_predicate must NOT leak Stage-1 asterisk exclusion onto "123*",
    //    and filter_pattern / exclude_row_predicate must match literal "Na" and "007".
    let mut target = mv_dst("mv-s2", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let spec = clip(
        Ifs {
            parse_asterisk_exclusions: true,
            filter_pattern: Some(String::from("Na")),
            exclude_row_predicate: Some(String::from("A == \"007\"")),
            ..Default::default()
        },
        Ips::default(),
    );
    csv(&mut target, &spec, "123*,10*\nNa,20\n007,30\n\"[excluded]:ok\",40\n").unwrap();

    // Row 0: "123*" in LiteralText stays active Text("123*"); "10*" in Numeric stays excluded Number(10.0).
    assert_eq!(target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::text("123*"));
    assert_eq!(target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell { value: CellValue::Number(10.0), excluded: true });

    // Row 1: "Na" reparsed as Text("Na") before filter_pattern, so filter_pattern="Na" matches & excludes it.
    assert_eq!(target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("Na")), excluded: true });
    assert_eq!(target.cell(Cc::new(1, 1, 0)).unwrap(), &Cell::number(20.0));

    // Row 2: "007" reparsed as Text("007") before exclude_row_predicate, so A == "007" matches & excludes the row.
    assert_eq!(target.cell(Cc::new(2, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("007")), excluded: true });
    assert_eq!(target.cell(Cc::new(2, 1, 0)).unwrap(), &Cell { value: CellValue::Number(30.0), excluded: true });

    // Row 3: explicit quoted [excluded]: envelope preserved under LiteralText.
    assert_eq!(target.cell(Cc::new(3, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("ok")), excluded: true });

    // 2. Transposed path separates Stage-2 exclusions from Stage-1 numeric asterisk flags.
    let mut tx_target = mv_dst("mv-tx-s2", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let tx_spec = clip(
        Ifs { parse_asterisk_exclusions: true, filter_pattern: Some(String::from("drop")), ..Default::default() },
        Ips { transpose: true, ..Default::default() },
    );
    csv(&mut tx_target, &tx_spec, "123*,drop\n55*,99\n").unwrap();
    assert_eq!(tx_target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::text("123*"));
    assert_eq!(tx_target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("drop")), excluded: true });
    assert_eq!(tx_target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell { value: CellValue::Number(55.0), excluded: true });
    assert_eq!(tx_target.cell(Cc::new(1, 1, 0)).unwrap(), &Cell::number(99.0));

    // 3. Transposed path preserves exclude_coords / exclude_row_predicate without leaking Stage-1 asterisk flags.
    let mut tx_pred_target = mv_dst("mv-tx-pred", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let tx_pred_spec = clip(
        Ifs { parse_asterisk_exclusions: true, exclude_row_predicate: Some(String::from("A == \"mark\"")), ..Default::default() },
        Ips { transpose: true, ..Default::default() },
    );
    let tx_opts = ImportPipelineOptions { exclude_coords: vec![(0, 1)], ..Default::default() };
    let p = ImportSourcePayload::DelimitedText { text: "123*,keep,coord\nmark,10,20\n", delimiter: ',', decimal_separator: '.' };
    apply_import_link_pipeline(&mut tx_pred_target, &tx_pred_spec, p, &tx_opts, None).unwrap();
    assert_eq!(tx_pred_target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::text("123*"));
    assert_eq!(tx_pred_target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("keep")), excluded: true });
    assert_eq!(tx_pred_target.cell(Cc::new(2, 0, 0)).unwrap(), &Cell::text("coord"));
    assert_eq!(tx_pred_target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("mark")), excluded: true });

    // 4. row_match with drop_column shifts columns before LiteralText reparse and Stage-2 filters.
    let mut rm_target = mv_dst("mv-rm", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let rm_spec = clip(
        Ifs {
            row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("01"), drop_column: true }),
            parse_asterisk_exclusions: true,
            filter_pattern: Some(String::from("Na")),
            ..Default::default()
        },
        Ips { skip_contiguous_blanks: true, ..Default::default() },
    );
    csv(&mut rm_target, &rm_spec, "01,123*,10\n02,skip,20\n01,Na,30\n01,,\n01,,\n01,N/A,40\n").unwrap();
    assert_eq!(rm_target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::text("123*"));
    assert_eq!(rm_target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("Na")), excluded: true });
    assert_eq!(rm_target.cell(Cc::new(2, 0, 0)).unwrap(), &Cell::empty());
    assert_eq!(rm_target.cell(Cc::new(3, 0, 0)).unwrap(), &Cell::text("N/A"));
}

#[test]
fn cb_1284_raw_fields_retention_drop_and_move_semantics() {
    let opts = ImportPipelineOptions::default();
    let mv_cat = mv_dst("mv-cat", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let mv_num = mv_dst("mv-num", &[VariableRole::Continuous, VariableRole::Calculated], 1);
    let col = col_dst("col", 2, 1);

    assert!(target_needs_literal_reparse(&mv_cat, &clip(Ifs::default(), Ips::default()), &opts));
    assert!(!target_needs_literal_reparse(&mv_cat, &clip(Ifs::default(), Ips { anchor: Cc::new(0, 1, 0), ..Default::default() }), &opts));
    assert!(!target_needs_literal_reparse(&mv_cat, &clip(Ifs::default(), Ips { mode: PlacementMode::AppendColumns, ..Default::default() }), &opts));
    assert!(!target_needs_literal_reparse(&mv_cat, &clip(Ifs { unstack_group_column: Some(0), ..Default::default() }, Ips::default()), &opts));
    assert!(!target_needs_literal_reparse(
        &mv_cat,
        &clip(Ifs::default(), Ips::default()),
        &ImportPipelineOptions { baseline: Some((0, BaselineOperation::Difference)), ..Default::default() }
    ));
    assert!(!target_needs_literal_reparse(
        &mv_cat,
        &clip(Ifs::default(), Ips { reshape: ImportReshapeMode::ByColumns { values_per_col: None }, ..Default::default() }),
        &opts,
    ));
    assert!(!target_needs_literal_reparse(&mv_num, &clip(Ifs::default(), Ips::default()), &opts));
    assert!(!target_needs_literal_reparse(&col, &clip(Ifs::default(), Ips::default()), &opts));

    // Stage 1 skips raw_fields when retain_raw = false.
    let payload = ImportSourcePayload::DelimitedText { text: "01,10\n02,20\n", delimiter: ',', decimal_separator: '.' };
    let no_raw = extract_stage1(&LinkSource::Clipboard, &Ifs::default(), payload.clone(), false, false, None).unwrap();
    assert!(no_raw.raw_fields.is_empty());
    let with_raw = extract_stage1(&LinkSource::Clipboard, &Ifs::default(), payload, true, false, None).unwrap();
    assert_eq!(with_raw.raw_fields.len(), 2);

    // Stage 2 drops raw_fields immediately after row_match when needs_literal_reparse = false.
    let rm_filter = Ifs { row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("01"), drop_column: true }), ..Default::default() };
    let mut header_row = Vec::new();
    let mut row_headers = Vec::new();
    let ctx_no_reparse = Stage2TargetContext {
        has_titled_rows: false,
        target: &col,
        placement: &Ips::default(),
        filter: &rm_filter,
        opts: &opts,
        info_sheet: None,
        needs_literal_reparse: false,
        promote_first_row_header: false,
        promote_post_transpose_header: false,
        decimal_separator: '.',
        unstack_level_order: None,
    };
    let mut stage2_warnings = Vec::new();
    let s2_no_reparse = apply_stage2_filter(
        with_raw.grid.clone(),
        with_raw.raw_fields.clone(),
        Vec::new(),
        &mut header_row,
        &mut row_headers,
        &mut stage2_warnings,
        &ctx_no_reparse,
    )
    .unwrap();
    assert_eq!(s2_no_reparse, vec![vec![Cell::number(10.0)]]);

    // Stage 2 reparses LiteralText columns early (both normal and transposed) before returning grid.
    let default_filter = Ifs::default();
    let ctx_reparse = Stage2TargetContext {
        has_titled_rows: false,
        target: &mv_cat,
        placement: &Ips::default(),
        filter: &default_filter,
        opts: &opts,
        info_sheet: None,
        needs_literal_reparse: true,
        promote_first_row_header: false,
        promote_post_transpose_header: false,
        decimal_separator: '.',
        unstack_level_order: None,
    };
    let s2_reparse =
        apply_stage2_filter(with_raw.grid, with_raw.raw_fields, Vec::new(), &mut header_row, &mut row_headers, &mut stage2_warnings, &ctx_reparse)
            .unwrap();
    assert_eq!(s2_reparse[0][0], Cell::text("01"));
}

#[test]
fn cb_1337_transposed_stage2_filters_see_literal_text_na_and_leading_zero_tokens() {
    // Transposed import into Categorical col 0 + Continuous col 1:
    // filter_pattern="Na" and exclude_row_predicate matching "007" must see LiteralText parses in Stage 2.
    let mut target = mv_dst("mv-tx-cb1337", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let spec = clip(
        Ifs {
            parse_asterisk_exclusions: true,
            filter_pattern: Some(String::from("Na")),
            exclude_row_predicate: Some(String::from("B == \"007\"")),
            ..Default::default()
        },
        Ips { transpose: true, ..Default::default() },
    );
    // Row 0 -> dest col 0 (Categorical): "123*", "007", "Na" -> row predicate matches B=="007" (whole row 0 excluded? Let's test separately too!).
    csv(&mut target, &spec, "123*,Na,ok\n10*,20,30\n").unwrap();
    assert_eq!(target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::text("123*"));
    assert_eq!(target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("Na")), excluded: true });
    assert_eq!(target.cell(Cc::new(2, 0, 0)).unwrap(), &Cell::text("ok"));
    assert_eq!(target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell { value: CellValue::Number(10.0), excluded: true });
    assert_eq!(target.cell(Cc::new(1, 1, 0)).unwrap(), &Cell::number(20.0));
    assert_eq!(target.cell(Cc::new(2, 1, 0)).unwrap(), &Cell::number(30.0));

    // Row predicate matching literal "007" on transposed Categorical row 0 excludes all cells of row 0, not row 1.
    let mut pred_target = mv_dst("mv-tx-cb1337-pred", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let pred_spec = clip(
        Ifs { parse_asterisk_exclusions: true, exclude_row_predicate: Some(String::from("A == \"007\"")), ..Default::default() },
        Ips { transpose: true, ..Default::default() },
    );
    csv(&mut pred_target, &pred_spec, "007,keep\n7,9\n").unwrap();
    assert_eq!(pred_target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("007")), excluded: true });
    assert_eq!(pred_target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("keep")), excluded: true });
    assert_eq!(pred_target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::number(7.0));
    assert_eq!(pred_target.cell(Cc::new(1, 1, 0)).unwrap(), &Cell::number(9.0));

    // filter_pattern="007" alone matches transposed LiteralText "007" without matching numeric 7.
    let mut pat007_target = mv_dst("mv-tx-cb1337-007", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let pat007_spec = clip(Ifs { filter_pattern: Some(String::from("007")), ..Default::default() }, Ips { transpose: true, ..Default::default() });
    csv(&mut pat007_target, &pat007_spec, "007,keep\n7,9\n").unwrap();
    assert_eq!(pat007_target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("007")), excluded: true });
    assert_eq!(pat007_target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell::text("keep"));
    assert_eq!(pat007_target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::number(7.0));

    // Transposed + skip_contiguous_blanks: dropped blank row shifts pre-transpose row 2 into Categorical dest col 1 before filter_pattern="Na".
    let mut blank_target = mv_dst("mv-tx-cb1337-blanks", &[VariableRole::Continuous, VariableRole::Categorical], 1);
    let blank_spec = clip(
        Ifs { filter_pattern: Some(String::from("Na")), ..Default::default() },
        Ips { transpose: true, skip_contiguous_blanks: true, ..Default::default() },
    );
    csv(&mut blank_target, &blank_spec, "\n\nNa,007\n").unwrap();
    assert_eq!(blank_target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::empty());
    assert_eq!(blank_target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("Na")), excluded: true });
    assert_eq!(blank_target.cell(Cc::new(1, 1, 0)).unwrap(), &Cell::text("007"));
}

#[test]
fn transform_dialect_parses_quoted_numbers_skips_blank_lines_and_keeps_quoted_empty_row() {
    let rows = parse_delimited_text("\u{FEFF}\"42.5\",10*\r\n\r\n\"\"\n\"a\"\"b\nc\",\n", ',', '.', true).unwrap();
    let exp = vec![
        vec![Cell::number(42.5), Cell { value: CellValue::Number(10.0), excluded: true }],
        vec![Cell::text("")],
        vec![Cell::text("a\"b\nc"), Cell::empty()],
    ];
    assert_eq!(rows, exp);
}

#[test]
fn transform_dialect_handles_quote_as_delimiter_and_maps_syntax_errors() {
    let rows = parse_delimited_text("1\"2\"3\n4\"5", '"', '.', true).unwrap();
    assert_eq!(rows, vec![vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)], vec![Cell::number(4.0), Cell::number(5.0)]]);
    for bad in ["a\"b,1", "\"a\"x,1", "\"unclosed"] {
        assert!(matches!(parse_delimited_text(bad, ',', '.', true), Err(TransformError::InvalidInput { .. })));
    }
}

#[test]
fn import_filter_pattern_uses_unicode_case_and_locale_decimal_separator() {
    // comma-decimal CSV filter_pattern="3,5" matches 3.5, and non-ASCII "änderung" matches "Änderung".
    let mut target = mv_dst("mv-de-filter", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let spec = ImportLinkSpec {
        source: LinkSource::ExternalDelimitedFile { path: String::from("de.csv"), delimiter: ';', decimal_separator: ',', relative_path: None },
        filter: Ifs { filter_pattern: Some(String::from("3,5")), ..Default::default() },
        placement: Ips::default(),
    };
    let payload = ImportSourcePayload::DelimitedText { text: "A;3,5\nB;7,2\n", delimiter: ';', decimal_separator: ',' };
    apply_import_link_pipeline(&mut target, &spec, payload, &ImportPipelineOptions::default(), None).unwrap();
    assert_eq!(target.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::excluded_number(3.5));
    assert_eq!(target.cell(Cc::new(1, 1, 0)).unwrap(), &Cell::number(7.2));

    let mut target_u = mv_dst("mv-uni-filter", &[VariableRole::Categorical, VariableRole::Continuous], 1);
    let spec_u = clip(Ifs { filter_pattern: Some(String::from("änderung")), ..Default::default() }, Ips::default());
    csv(&mut target_u, &spec_u, "Änderung,1\nKontrolle,2\n").unwrap();
    assert_eq!(target_u.cell(Cc::new(0, 0, 0)).unwrap(), &Cell { value: CellValue::Text(String::from("Änderung")), excluded: true });
    assert_eq!(target_u.cell(Cc::new(1, 0, 0)).unwrap(), &Cell::text("Kontrolle"));
}

#[test]
fn import_row_exclusion_predicate_supports_unicode_headers_aggregates_and_independent_rng() {
    // 1. Unicode case-insensitive column header lookup ("Änderung" matched by "[änderung]") + column aggregate `mean(...)`.
    let mut target = mv_dst("mv-pred-agg", &[VariableRole::Continuous], 1);
    let spec = clip(
        Ifs { exclude_row_predicate: Some(String::from("[änderung] > mean([änderung])")), ..Default::default() },
        Ips { propagate_title_header: true, ..Default::default() },
    );
    csv(&mut target, &spec, "Änderung\n10\n20\n30\n").unwrap();
    // Mean is 20 -> only row 2 (30 > 20) excluded!
    assert_eq!(target.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(10.0));
    assert_eq!(target.cell(Cc::new(1, 0, 0)).unwrap(), &Cell::number(20.0));
    assert_eq!(target.cell(Cc::new(2, 0, 0)).unwrap(), &Cell::excluded_number(30.0));

    // 2. `$row` and `$index` remain supported in vectorized ImportGridEnv.
    let mut target_row = mv_dst("mv-pred-row", &[VariableRole::Continuous], 1);
    let spec_row = clip(Ifs { exclude_row_predicate: Some(String::from("$row == 2 || $index == 0")), ..Default::default() }, Ips::default());
    csv(&mut target_row, &spec_row, "1\n2\n3\n").unwrap();
    assert!(target_row.cell(Cc::new(0, 0, 0)).unwrap().excluded);
    assert!(target_row.cell(Cc::new(1, 0, 0)).unwrap().excluded);
    assert!(!target_row.cell(Cc::new(2, 0, 0)).unwrap().excluded);

    // 3. `gauss(0, 1) > 0` draws independent values across rows instead of resetting rng_counter = 0 per row.
    let mut target_rng = mv_dst("mv-pred-rng", &[VariableRole::Continuous], 1);
    let spec_rng = clip(Ifs { exclude_row_predicate: Some(String::from("gauss(0, 1) > 0")), ..Default::default() }, Ips::default());
    let rows_csv: String = (1..=30).map(|i| format!("{i}\n")).collect();
    csv(&mut target_rng, &spec_rng, &rows_csv).unwrap();
    let excluded_cnt = (0..30).filter(|&r| target_rng.cell(Cc::new(r, 0, 0)).unwrap().excluded).count();
    assert!(excluded_cnt > 0 && excluded_cnt < 30, "expected mixed independent gauss() draws, got {excluded_cnt}/30 excluded");
}

#[test]
fn dot_decimal_paste_under_comma_locale_overrides_with_warning_while_ambiguous_keeps_locale() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, TableArchetype};

    let make_sheet =
        || DataSheet::new("d1", "Paste", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 5, 1).unwrap())).unwrap();
    let spec = clip(Ifs::default(), Ips::default());

    // 1. Unambiguous dot-decimal block under comma-decimal locale: must parse as dot decimals with a warning,
    //    NOT multiply 3-decimal tokens by 1000 and turn the rest into text.
    let mut ds_dot = make_sheet();
    let rep_dot = apply_import_link_pipeline(
        &mut ds_dot,
        &spec,
        ImportSourcePayload::DelimitedText { text: "1.234\t0.567\t12.34\t2.5\t1.250", delimiter: '\t', decimal_separator: ',' },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    assert!(!rep_dot.warnings.is_empty(), "expected warning when dot-decimal data overrides comma-decimal locale");
    for (col, exp) in [1.234, 0.567, 12.34, 2.5, 1.25].into_iter().enumerate() {
        assert_eq!(ds_dot.cell(Cc::new(0, col, 0)).unwrap(), &Cell::number(exp), "col {col}");
    }

    // 2. Ambiguous block (only 3-digit dot groups) preserves comma-decimal thousands rule without warning.
    let mut ds_amb = make_sheet();
    let rep_amb = apply_import_link_pipeline(
        &mut ds_amb,
        &spec,
        ImportSourcePayload::DelimitedText { text: "1.234\t5.678", delimiter: '\t', decimal_separator: ',' },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    assert!(rep_amb.warnings.is_empty());
    assert_eq!(ds_amb.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(1234.0));
    assert_eq!(ds_amb.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::number(5678.0));

    // 3. Mixed block with explicit comma decimals keeps comma-decimal locale without warning.
    let mut ds_mix = make_sheet();
    let rep_mix = apply_import_link_pipeline(
        &mut ds_mix,
        &spec,
        ImportSourcePayload::DelimitedText { text: "1.23\t4,56", delimiter: '\t', decimal_separator: ',' },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    assert!(rep_mix.warnings.is_empty());
    assert_eq!(ds_mix.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::text("1.23"));
    assert_eq!(ds_mix.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::number(4.56));

    // 4. Quoted multiline text, excluded numbers/text, and European multi-group thousands roundtrip cleanly.
    let mut ds_quoted = make_sheet();
    apply_import_link_pipeline(
        &mut ds_quoted,
        &clip(Ifs { parse_asterisk_exclusions: true, ..Default::default() }, Ips::default()),
        ImportSourcePayload::DelimitedText {
            text: "\"a\"\"b\nc\"\t12.345.678\t\"9,5*\"\n9.000\t1,25\tctrl*",
            delimiter: '\t',
            decimal_separator: ',',
        },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    assert_eq!(ds_quoted.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::text("a\"b\nc"));
    assert_eq!(ds_quoted.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::number(12_345_678.0));
    assert_eq!(ds_quoted.cell(Cc::new(0, 2, 0)).unwrap(), &Cell::excluded_number(9.5));
    assert_eq!(ds_quoted.cell(Cc::new(1, 0, 0)).unwrap(), &Cell::number(9000.0));
    assert_eq!(ds_quoted.cell(Cc::new(1, 1, 0)).unwrap(), &Cell::number(1.25));
    assert_eq!(ds_quoted.cell(Cc::new(1, 2, 0)).unwrap(), &Cell::excluded_text("ctrl"));
}

#[test]
fn reshape_wrap_by_columns_raw_headers_append_rows_and_blank_line_resilience() {
    // 1. CB-1675: ByRows drops blank lines, keeps interior missing cells, and matches shared helper.
    let mut wrap_dst = col_dst("cb1675-wrap", 3, 1);
    let wrap_spec =
        clip(Ifs::default(), Ips { reshape: ImportReshapeMode::ByRows { values_per_row: 3, wrap_after_rows: None }, ..Default::default() });
    csv(&mut wrap_dst, &wrap_spec, "1,2,3\n\n4,5,6\n").unwrap();
    assert_eq!(th::as_col(&wrap_dst).row_count(), 2);
    assert_eq!(wrap_dst.cell(Cc::new(1, 0, 0)).unwrap().active_number(), Some(4.0));
    assert_eq!(wrap_dst.cell(Cc::new(1, 2, 0)).unwrap().active_number(), Some(6.0));

    let mut interior_dst = col_dst("cb1675-int", 2, 1);
    let wrap2_spec =
        clip(Ifs::default(), Ips { reshape: ImportReshapeMode::ByRows { values_per_row: 2, wrap_after_rows: None }, ..Default::default() });
    csv(&mut interior_dst, &wrap2_spec, "1,,3,4\n").unwrap();
    assert_eq!(interior_dst.cell(Cc::new(0, 0, 0)).unwrap().active_number(), Some(1.0));
    assert!(interior_dst.cell(Cc::new(0, 1, 0)).unwrap().is_empty());
    assert_eq!(interior_dst.cell(Cc::new(1, 0, 0)).unwrap().active_number(), Some(3.0));
    assert_eq!(interior_dst.cell(Cc::new(1, 1, 0)).unwrap().active_number(), Some(4.0));

    let wrapped_strings =
        super::wrap_grid_rows_preserving_interior_blanks(vec![vec!["1", "", "3", "4"], vec!["", ""], vec!["5", "6"]], 2, |s| s.trim().is_empty());
    assert_eq!(wrapped_strings, vec![vec!["1", ""], vec!["3", "4"], vec!["5", "6"]]);

    // 2. CB-1676: ByColumns pads short rows with empty cells before stacking.
    let mut by_col_dst = col_dst("cb1676", 2, 1);
    let by_col_spec = clip(Ifs::default(), Ips { reshape: ImportReshapeMode::ByColumns { values_per_col: Some(3) }, ..Default::default() });
    csv(&mut by_col_dst, &by_col_spec, "1,2\n3\n5,6\n").unwrap();
    assert_eq!(by_col_dst.cell(Cc::new(0, 1, 0)).unwrap().active_number(), Some(2.0));
    assert!(by_col_dst.cell(Cc::new(1, 1, 0)).unwrap().is_empty());
    assert_eq!(by_col_dst.cell(Cc::new(2, 1, 0)).unwrap().active_number(), Some(6.0));

    // 3. CB-1677: Column titles from delimited imports stay verbatim ("0.10", "007", "NA", "Drug*").
    let mut hdr_dst = col_dst("cb1677", 4, 1);
    let hdr_spec = clip(Ifs { parse_asterisk_exclusions: true, ..Default::default() }, Ips { propagate_title_header: true, ..Default::default() });
    csv(&mut hdr_dst, &hdr_spec, "0.10,007,NA,Drug*\n1,2,3,4\n").unwrap();
    let titles: Vec<&str> = th::as_col(&hdr_dst).data_sets.iter().map(|d| d.title.as_str()).collect();
    assert_eq!(titles, vec!["0.10", "007", "NA", "Drug*"]);

    // 4. CB-1681: AppendRows starts after the last non-empty row (5 filled of 12 -> starts at row 5).
    let mut app_dst = col_dst("cb1681", 1, 12);
    for r in 0..5 {
        app_dst.set_cell(Cc::new(r, 0, 0), Cell::number((r + 1) as f64)).unwrap();
    }
    let app_spec = clip(Ifs::default(), Ips { mode: PlacementMode::AppendRows, ..Default::default() });
    let rep = csv(&mut app_dst, &app_spec, "100\n200\n").unwrap();
    assert_eq!(rep.target_range.start.row, 5);
    assert_eq!(app_dst.cell(Cc::new(5, 0, 0)).unwrap().active_number(), Some(100.0));
    assert_eq!(app_dst.cell(Cc::new(6, 0, 0)).unwrap().active_number(), Some(200.0));

    // 5. CB-1683: Blank lines do not break unstack_group_column or baseline transforms.
    let mut uns_dst = col_dst("cb1683-uns", 2, 1);
    let uns_spec = clip(Ifs { unstack_group_column: Some(1), ..Default::default() }, Ips { propagate_title_header: true, ..Default::default() });
    csv(&mut uns_dst, &uns_spec, "1,A\n\n2,B\n").unwrap();
    assert_eq!(uns_dst.cell(Cc::new(0, 0, 0)).unwrap().active_number(), Some(1.0));
    assert_eq!(uns_dst.cell(Cc::new(0, 1, 0)).unwrap().active_number(), Some(2.0));

    let mut base_dst = col_dst("cb1683-base", 2, 1);
    let base_spec = clip(Ifs { baseline: Some((0, BaselineOperation::Difference)), ..Default::default() }, Ips::default());
    csv(&mut base_dst, &base_spec, "10,15\n\n20,27\n").unwrap();
    assert_eq!(th::as_col(&base_dst).row_count(), 2);
    assert_eq!(base_dst.cell(Cc::new(0, 1, 0)).unwrap().active_number(), Some(5.0));
    assert_eq!(base_dst.cell(Cc::new(1, 1, 0)).unwrap().active_number(), Some(7.0));
}

#[test]
fn wrapping_rows_keeps_missing_values_and_drops_only_blank_lines() {
    let wrap = |after| Ips { reshape: ImportReshapeMode::ByRows { values_per_row: 3, wrap_after_rows: after }, ..Default::default() };
    let import = |placement: Ips, text: &str| {
        let mut dst = col_dst("wrap", 3, 1);
        csv(&mut dst, &clip(Ifs::default(), placement), text).unwrap();
        let col = th::as_col(&dst);
        (0..col.row_count())
            .map(|r| (0..col.data_sets.len()).map(|c| col.data_sets[c].cells[r][0].active_number()).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    let n = Some;
    let expected: Vec<Vec<Option<f64>>> = vec![vec![n(1.0), n(2.0), None], vec![n(4.0), n(5.0), n(6.0)]];
    // One value per line: a missing value holds its place whether it is spelled out or left empty.
    for text in ["1\n2\nNA\n4\n5\n6\n", "1\n2\n\n4\n5\n6\n", "1\n2\nNA\n4\n5\n6\n\n\n"] {
        assert_eq!(import(wrap(None), text), expected, "{text:?}");
        assert_eq!(import(wrap(Some(2)), text), expected, "{text:?} with wrap_after_rows");
    }
    // Several values per line: a wholly missing plate row stays, a blank separator line does not.
    let plate: Vec<Vec<Option<f64>>> = vec![vec![n(1.0), n(2.0), n(3.0)], vec![None, None, None], vec![n(7.0), n(8.0), n(9.0)]];
    assert_eq!(import(wrap(None), "1,2,3\nNA,NA,NA\n\n7,8,9\n"), plate);

    // The wizard preview wraps raw strings with the shared helper and must agree.
    let lines = ["1", "2", "", "4", "5", "6", ""].map(|v| vec![v]).to_vec();
    assert_eq!(super::wrap_grid_rows_preserving_interior_blanks(lines, 3, |s| s.is_empty()), vec![vec!["1", "2", ""], vec!["4", "5", "6"]]);
}

#[test]
fn xlsx_row_match_with_row_titles_drops_only_matched_column() {
    use curvebook_doc::XlsxLinkTarget;

    let xlsx_src = |has_row_titles| LinkSource::ExternalXlsx {
        path: String::from("batches.xlsx"),
        relative_path: None,
        target: XlsxLinkTarget::WorksheetRange { sheet_name: String::from("Sheet1"), cell_range: None },
        skip_rows: 0,
        header_rows: 1,
        has_row_titles,
        fill_merged_cells: false,
    };
    let rows = vec![
        vec![Cell::text("Control"), Cell::text("Treated")],
        vec![Cell::number(10.0), Cell::number(20.0)],
        vec![Cell::number(30.0), Cell::number(40.0)],
    ];
    let row_titles = vec![String::from("BatchA"), String::from("BatchB")];

    // Case 1: has_row_titles: true + row_match on column 0 with drop_column: true matches first
    // import parity (xlsx_link_refresh::row_match_counts_the_row_title_column_on_refresh): col 0
    // is dropped first, then the next column becomes row titles.
    let mut dst_drop0 = col_dst("xlsx-rm-drop0", 1, 1);
    let spec_drop0 = ImportLinkSpec {
        source: xlsx_src(true),
        filter: Ifs { row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("BatchA"), drop_column: true }), ..Default::default() },
        placement: Ips { propagate_title_header: true, ..Default::default() },
    };
    let payload = ImportSourcePayload::WorkbookGrid { rows: &rows, leading_zero_rows: &[], row_titles: &row_titles, has_header_row: true };
    apply_import_link_pipeline(&mut dst_drop0, &spec_drop0, payload.clone(), &ImportPipelineOptions::default(), None).unwrap();
    let col0 = th::as_col(&dst_drop0);
    assert_eq!(col0.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Treated"]);
    assert_eq!(col0.row_titles, vec!["10"]);
    assert_eq!(dst_drop0.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(20.0));

    // Case 2: has_row_titles: true + row_match on column 0 with drop_column: false keeps row title and data intact.
    let mut dst_keep0 = col_dst("xlsx-rm-keep0", 2, 1);
    let spec_keep0 = ImportLinkSpec {
        source: xlsx_src(true),
        filter: Ifs { row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("BatchA"), drop_column: false }), ..Default::default() },
        placement: Ips { propagate_title_header: true, ..Default::default() },
    };
    apply_import_link_pipeline(&mut dst_keep0, &spec_keep0, payload.clone(), &ImportPipelineOptions::default(), None).unwrap();
    let col_k = th::as_col(&dst_keep0);
    assert_eq!(col_k.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Control", "Treated"]);
    assert_eq!(col_k.row_titles, vec!["BatchA"]);
    assert_eq!(dst_keep0.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(10.0));
    assert_eq!(dst_keep0.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::number(20.0));

    // Case 3: has_row_titles: true + row_match on non-0 column (col 1 = Control) drops Control and preserves row title.
    let mut dst_drop1 = col_dst("xlsx-rm-drop1", 1, 1);
    let spec_drop1 = ImportLinkSpec {
        source: xlsx_src(true),
        filter: Ifs { row_match: Some(ColumnEqualsFilter { column: 1, equals: String::from("30"), drop_column: true }), ..Default::default() },
        placement: Ips { propagate_title_header: true, ..Default::default() },
    };
    apply_import_link_pipeline(&mut dst_drop1, &spec_drop1, payload, &ImportPipelineOptions::default(), None).unwrap();
    let col_d1 = th::as_col(&dst_drop1);
    assert_eq!(col_d1.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Treated"]);
    assert_eq!(col_d1.row_titles, vec!["BatchB"]);
    assert_eq!(dst_drop1.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(40.0));

    // Case 4: has_row_titles: true when WorkbookGrid has empty row_titles must not remove column 0.
    let mut dst_empty_titles = col_dst("xlsx-rm-empty-titles", 2, 1);
    let spec_empty_titles = ImportLinkSpec {
        source: xlsx_src(true),
        filter: Ifs { row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("10"), drop_column: false }), ..Default::default() },
        placement: Ips { propagate_title_header: true, ..Default::default() },
    };
    let empty_titles_payload = ImportSourcePayload::WorkbookGrid { rows: &rows, leading_zero_rows: &[], row_titles: &[], has_header_row: true };
    apply_import_link_pipeline(&mut dst_empty_titles, &spec_empty_titles, empty_titles_payload, &ImportPipelineOptions::default(), None).unwrap();
    let col_et = th::as_col(&dst_empty_titles);
    assert_eq!(col_et.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Control", "Treated"]);
    assert_eq!(dst_empty_titles.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(10.0));
    assert_eq!(dst_empty_titles.cell(Cc::new(0, 1, 0)).unwrap(), &Cell::number(20.0));

    // Case 5: has_row_titles: false + row_match on column 0 with drop_column: true still removes column 0 once.
    let mut dst_no_titles = col_dst("xlsx-rm-no-titles", 1, 1);
    let spec_no_titles = ImportLinkSpec {
        source: xlsx_src(false),
        filter: Ifs { row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("10"), drop_column: true }), ..Default::default() },
        placement: Ips { propagate_title_header: true, ..Default::default() },
    };
    let no_titles_payload = ImportSourcePayload::WorkbookGrid { rows: &rows, leading_zero_rows: &[], row_titles: &[], has_header_row: true };
    apply_import_link_pipeline(&mut dst_no_titles, &spec_no_titles, no_titles_payload, &ImportPipelineOptions::default(), None).unwrap();
    let col_nt = th::as_col(&dst_no_titles);
    assert_eq!(col_nt.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Treated"]);
    assert_eq!(dst_no_titles.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(20.0));
}

#[test]
fn xlsx_import_layout_preserves_domain_colons_and_strips_known_subcolumn_suffixes() {
    use curvebook_doc::XlsxLinkTarget;

    let spec = ImportLinkSpec {
        source: LinkSource::ExternalXlsx {
            path: String::from("dilutions.xlsx"),
            relative_path: None,
            target: XlsxLinkTarget::WorksheetRange { sheet_name: String::from("Sheet1"), cell_range: None },
            skip_rows: 0,
            header_rows: 1,
            has_row_titles: false,
            fill_merged_cells: false,
        },
        filter: Ifs::default(),
        placement: Ips { propagate_title_header: true, import_layout: true, ..Default::default() },
    };

    // Domain colons such as "Dilution 1:10" / "Dilution 1:100" must be preserved verbatim.
    let mut grp_dil =
        DataSheet::new("grp-dil", "Grouped", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 1).unwrap())).unwrap();
    let rows_dil = vec![
        vec![Cell::text("Dilution 1:10"), Cell::text("Dilution 1:10"), Cell::text("Dilution 1:100"), Cell::text("Dilution 1:100")],
        vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)],
    ];
    apply_import_link_pipeline(
        &mut grp_dil,
        &spec,
        ImportSourcePayload::WorkbookGrid { rows: &rows_dil, leading_zero_rows: &[], row_titles: &[], has_header_row: true },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    let TableArchetype::Grouped(gd) = &grp_dil.archetype else { panic!("expected Grouped") };
    assert_eq!(gd.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Dilution 1:10", "Dilution 1:100"]);

    // Known subcolumn suffixes such as ":Y1", ":Mean", ":Rep 1", ":SEM" are still stripped cleanly.
    let mut grp_suf =
        DataSheet::new("grp-suf", "Grouped", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 1).unwrap())).unwrap();
    let rows_suf = vec![
        vec![Cell::text("Control:Y1"), Cell::text("Control:Y2"), Cell::text("Dose : Mean"), Cell::text("Dose:SEM")],
        vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)],
    ];
    apply_import_link_pipeline(
        &mut grp_suf,
        &spec,
        ImportSourcePayload::WorkbookGrid { rows: &rows_suf, leading_zero_rows: &[], row_titles: &[], has_header_row: true },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    let TableArchetype::Grouped(gs) = &grp_suf.archetype else { panic!("expected Grouped") };
    assert_eq!(gs.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Control", "Dose"]);
}

#[test]
fn mv_pipeline_preserves_leading_zero_ids_on_untyped_columns_and_respects_locked_continuous() {
    use curvebook_doc::{MultipleVariablesTable, VariableRole, XlsxLinkTarget};

    let make_mv = |id: &str| DataSheet::new(id, "MV", TableArchetype::MultipleVariables(MultipleVariablesTable::new(2, 1).unwrap())).unwrap();

    // 1. Untyped MV sheet (col 0 inferred, col 1 locked Continuous, col 2 newly grown):
    let mut dst = make_mv("mv-lz");
    if let TableArchetype::MultipleVariables(mv) = &mut dst.archetype {
        mv.variables[1].lock_role(VariableRole::Continuous);
    }
    let spec = clip(Ifs::default(), Ips { propagate_title_header: true, ..Default::default() });
    let csv = "UntypedID,LockedNum,NewZeros,NewID\n00123,00123,0,0007\n0042*,0007,-0,0042\n-0009,0042,0.5,0099\n";
    let rep = apply_import_link_pipeline(
        &mut dst,
        &spec,
        ImportSourcePayload::DelimitedText { text: csv, delimiter: ',', decimal_separator: '.' },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    assert!(rep.warnings.iter().any(|w| w.contains("UntypedID") && w.contains("1 trailing-asterisk")));
    let TableArchetype::MultipleVariables(mv) = &dst.archetype else { panic!("expected MV") };
    assert_eq!((mv.variables[0].role, mv.variables[0].role_inferred), (VariableRole::Categorical, true));
    assert_eq!(mv.variables[0].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::text("00123"), Cell::text("0042*"), Cell::text("-0009")]);
    assert_eq!((mv.variables[1].role, mv.variables[1].role_inferred), (VariableRole::Continuous, false));
    assert_eq!(mv.variables[1].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::number(123.0), Cell::number(7.0), Cell::number(42.0)]);
    assert_eq!(mv.variables[2].role, VariableRole::Continuous);
    assert_eq!(mv.variables[2].cells.iter().map(|c| c.active_number()).collect::<Vec<_>>(), vec![Some(0.0), Some(-0.0), Some(0.5)]);
    assert_eq!(mv.variables[3].role, VariableRole::Categorical);
    assert_eq!(mv.variables[3].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::text("0007"), Cell::text("0042"), Cell::text("0099")]);

    // 2. WorkbookGrid refresh applies `leading_zero_rows` only to untyped/categorical MV columns.
    let mut wb_dst = make_mv("mv-wb");
    if let TableArchetype::MultipleVariables(mv) = &mut wb_dst.archetype {
        mv.variables[1].lock_role(VariableRole::Continuous);
    }
    let wb_spec = ImportLinkSpec {
        source: LinkSource::ExternalXlsx {
            path: String::from("ids.xlsx"),
            relative_path: None,
            target: XlsxLinkTarget::WorksheetRange { sheet_name: String::from("Sheet1"), cell_range: None },
            skip_rows: 0,
            header_rows: 1,
            has_row_titles: false,
            fill_merged_cells: false,
        },
        filter: Ifs::default(),
        placement: Ips { propagate_title_header: true, ..Default::default() },
    };
    let rows = vec![vec![Cell::text("ID"), Cell::text("Locked")], vec![Cell::number(123.0), Cell::number(7.0)]];
    let lz_rows = vec![Vec::new(), vec![Some(String::from("00123")), Some(String::from("0007"))]];
    apply_import_link_pipeline(
        &mut wb_dst,
        &wb_spec,
        ImportSourcePayload::WorkbookGrid { rows: &rows, leading_zero_rows: &lz_rows, row_titles: &[], has_header_row: true },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    let TableArchetype::MultipleVariables(wb_mv) = &wb_dst.archetype else { panic!("expected MV") };
    assert_eq!(wb_mv.variables[0].role, VariableRole::Categorical);
    assert_eq!(wb_mv.variables[0].cells[0], Cell::text("00123"));
    assert_eq!(wb_mv.variables[1].role, VariableRole::Continuous);
    assert_eq!(wb_mv.variables[1].cells[0], Cell::number(7.0));
}

#[test]
fn xlsx_workbook_grid_preserves_leading_zero_promoted_row_titles_and_transposed_headers() {
    use curvebook_doc::{ColumnEqualsFilter, XlsxLinkTarget};

    let xlsx_src = |has_row_titles: bool| LinkSource::ExternalXlsx {
        path: String::from("ids.xlsx"),
        relative_path: None,
        target: XlsxLinkTarget::WorksheetRange { sheet_name: String::from("Sheet1"), cell_range: None },
        skip_rows: 0,
        header_rows: 1,
        has_row_titles,
        fill_merged_cells: false,
    };

    // Minor #2: `has_row_titles: true` + `row_match { column: 0, drop_column: true }` promotes col 1 to row titles
    // and must preserve leading-zero strings from `leading_zero_rows` instead of numeric `"42"`.
    let mut dst_rt = col_dst("xlsx-lz-row-title", 1, 1);
    let spec_rt = ImportLinkSpec {
        source: xlsx_src(true),
        filter: Ifs { row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("Keep"), drop_column: true }), ..Default::default() },
        placement: Ips { propagate_title_header: true, ..Default::default() },
    };
    let rows_rt =
        vec![vec![Cell::text("ID"), Cell::text("Val")], vec![Cell::number(42.0), Cell::number(1.5)], vec![Cell::number(99.0), Cell::number(2.5)]];
    let lz_rt = vec![Vec::new(), vec![Some(String::from("0042")), None], vec![Some(String::from("0099")), None]];
    let rt_titles = vec![String::from("Keep"), String::from("Skip")];
    apply_import_link_pipeline(
        &mut dst_rt,
        &spec_rt,
        ImportSourcePayload::WorkbookGrid { rows: &rows_rt, leading_zero_rows: &lz_rt, row_titles: &rt_titles, has_header_row: true },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    let col_rt = th::as_col(&dst_rt);
    assert_eq!(col_rt.row_titles, vec![String::from("0042")]);
    assert_eq!(col_rt.data_sets[0].title, "Val");
    assert_eq!(dst_rt.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(1.5));

    // Minor #3: transposed `WorkbookGrid` with `propagate_title_header: true` preserves col-0 leading-zero series titles.
    let mut dst_tr = col_dst("xlsx-lz-transpose", 2, 2);
    let spec_tr = ImportLinkSpec {
        source: xlsx_src(false),
        filter: Ifs::default(),
        placement: Ips { propagate_title_header: true, transpose: true, ..Default::default() },
    };
    let rows_tr =
        vec![vec![Cell::number(123.0), Cell::number(10.0), Cell::number(20.0)], vec![Cell::number(7.0), Cell::number(30.0), Cell::number(40.0)]];
    let lz_tr = vec![vec![Some(String::from("00123")), None, None], vec![Some(String::from("0007")), None, None]];
    apply_import_link_pipeline(
        &mut dst_tr,
        &spec_tr,
        ImportSourcePayload::WorkbookGrid { rows: &rows_tr, leading_zero_rows: &lz_tr, row_titles: &[], has_header_row: true },
        &ImportPipelineOptions::default(),
        None,
    )
    .unwrap();
    let col_tr = th::as_col(&dst_tr);
    assert_eq!(col_tr.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["00123", "0007"]);
    assert_eq!(dst_tr.cell(Cc::new(0, 0, 0)).unwrap(), &Cell::number(10.0));
    assert_eq!(dst_tr.cell(Cc::new(1, 1, 0)).unwrap(), &Cell::number(40.0));
}
