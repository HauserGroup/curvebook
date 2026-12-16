use curvebook_doc::{
    Cell, CellCoord as Cc, CellValue, ColumnDesignHint, ColumnTable, DataSheet, DocError, GroupedTable, ImportFilterSpec as Ifs, ImportLinkSpec,
    ImportPlacementSpec as Ips, LinkSource, LinkedDataRegion, MAX_TITLE_BYTES, NestedTable, PlacementMode, SequenceProgression, SheetCellRange,
    SubcolumnMode, TableArchetype,
};

use super::{ImportPipelineOptions, ImportPipelineReport, ImportSourcePayload, apply_import_link_pipeline, parse_delimited_text};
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
        source: LinkSource::ExternalDelimitedFile { path: String::from("a.csv"), delimiter: ',', decimal_separator: '.' },
        filter: Ifs::default(),
        placement: Ips::default(),
    };
    csv(&mut lnk, &file_spec, "1\n").unwrap();
    csv(&mut lnk, &file_spec, "2\n").unwrap();
    assert_eq!((lnk.linked_regions[0].id.as_str(), lnk.linked_regions[1].id.as_str()), ("link-1", "link-2"));
    lnk.linked_regions.remove(0);
    csv(&mut lnk, &file_spec, "3\n").unwrap();
    assert!(lnk.linked_regions.len() == 2 && lnk.linked_regions[0].id != lnk.linked_regions[1].id);
}

#[test]
fn r10_33_live_link_missing_sentinels_filter_pattern_and_plate_reshapes() {
    use super::ImportReshapeMode;
    // 1. Custom missing_sentinels + filter_pattern persist on ImportFilterSpec.
    let mut target = col_dst("dst-filt", 2, 1);
    let filt_spec = ImportLinkSpec {
        source: LinkSource::ExternalDelimitedFile { path: String::from("plate.csv"), delimiter: ',', decimal_separator: '.' },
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
        source: LinkSource::ExternalDelimitedFile { path: String::from("wells.csv"), delimiter: ',', decimal_separator: '.' },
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
        source: LinkSource::ExternalDelimitedFile { path: String::from("cols.csv"), delimiter: ',', decimal_separator: '.' },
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
