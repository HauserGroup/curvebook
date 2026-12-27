use curvebook_doc::{
    Cell, CellAlignmentRange, CellHorizontalAlignment, CellRowRange, CellValue, CloneDataSheetOptions, DataSheet, DocError, InfoSheet,
    MAX_FLOATING_NOTE_BODY_BYTES, ProjectDocument, SubcolumnMode, TableArchetype, TableColumnTarget, TableFormatMetadata, ValidationMode,
    XTimeDisplayFormat, XyTable,
};

#[test]
fn table_format_metadata_and_info_alert_text_roundtrip_and_queries() {
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 4).unwrap();
    xy.x_cells[0][0] = Cell::number(1.0);
    let mut ds = DataSheet::new("data-fmt", "Formatted XY", TableArchetype::Xy(xy)).unwrap();

    let mut meta = TableFormatMetadata {
        x_error_cells: vec![Cell::number(0.1), Cell::number(0.2), Cell::empty(), Cell::number(0.4)],
        x_scientific: true,
        scientific_columns: vec![0],
        scientific_ranges: vec![CellRowRange::new(TableColumnTarget::Data { col: 1, subcol: 1 }, 1, 2)],
        section_title_ranges: vec![CellRowRange::new(TableColumnTarget::RowTitles, 0, 0)],
        cell_alignments: vec![
            CellAlignmentRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 0, 3, CellHorizontalAlignment::Left),
            CellAlignmentRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 2, 2, CellHorizontalAlignment::Decimal),
        ],
        subcolumn_title_type: Some(String::from("default")),
        x_zero_date: Some(String::from("2026-01-01")),
        pairwise_comparisons_data_uid: Some(String::from("pw-uid-1")),
        x_time_display: Some(XTimeDisplayFormat {
            title: Some(String::from("Elapsed")),
            display_decimals: Some(2),
            format_hint: Some(String::from("time")),
            formatted_labels: vec![String::from("00:00:00"), String::from("01:30:00"), String::from("03:00:00"), String::from("04:30:00")],
        }),
    };
    meta.x_error_cells[3].excluded = true;
    ds.format_metadata = Some(meta);
    ds.validate().unwrap();

    let fm = ds.format_metadata.as_ref().unwrap();
    assert!(fm.is_cell_scientific(TableColumnTarget::X { subcol: 0 }, 0));
    assert!(fm.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 1 }, 3));
    assert!(fm.is_cell_scientific(TableColumnTarget::Data { col: 1, subcol: 1 }, 2));
    assert!(!fm.is_cell_scientific(TableColumnTarget::Data { col: 1, subcol: 1 }, 3));
    assert!(fm.is_section_title(TableColumnTarget::RowTitles, 0));
    assert!(!fm.is_section_title(TableColumnTarget::RowTitles, 1));
    assert_eq!(fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 0 }, 1), Some(CellHorizontalAlignment::Left));
    assert_eq!(fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 0 }, 2), Some(CellHorizontalAlignment::Decimal));
    assert_eq!(fm.cell_alignment(TableColumnTarget::Data { col: 1, subcol: 0 }, 0), None);

    let mut info = InfoSheet::new_preseeded("info-1", "Protocol").unwrap();
    info.alert_text = Some(String::from("Check <b>calibration</b> before run"));
    info.validate().unwrap();

    let mut doc = ProjectDocument::new("Metadata Test").unwrap();
    doc.add_data_sheet(ds).unwrap();
    doc.add_info_sheet(info).unwrap();

    let json = serde_json::to_string(&doc).unwrap();
    let parsed: ProjectDocument = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.data_sheets[0].format_metadata, doc.data_sheets[0].format_metadata);
    assert_eq!(parsed.info_sheets[0].alert_text.as_deref(), Some("Check <b>calibration</b> before run"));

    // Cloning structure without X/Y values strips row-bound metadata while keeping column-level flags.
    let cloned = doc.data_sheets[0]
        .clone_structure(
            "data-clone",
            &CloneDataSheetOptions {
                title: String::from("Blank Clone"),
                keep_x_values: false,
                clear_y_values: true,
                clear_column_titles: false,
                clear_row_titles: false,
                override_replicates: None,
                override_subcolumn_mode: None,
            },
        )
        .unwrap();
    let cfm = cloned.format_metadata.as_ref().unwrap();
    assert!(cfm.x_scientific);
    assert_eq!(cfm.scientific_columns, vec![0]);
    assert_eq!(cfm.subcolumn_title_type.as_deref(), Some("default"));
    assert_eq!(cfm.x_zero_date.as_deref(), Some("2026-01-01"));
    assert!(cfm.x_error_cells.is_empty());
    assert!(cfm.scientific_ranges.is_empty());
    assert!(cfm.section_title_ranges.is_empty());
    assert!(cfm.cell_alignments.is_empty());
    assert!(cfm.pairwise_comparisons_data_uid.is_none());
    assert!(cfm.x_time_display.as_ref().unwrap().formatted_labels.is_empty());
}

#[test]
fn table_format_metadata_and_alert_text_enforce_bounds_and_normalization() {
    let xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    let mut ds = DataSheet::new("data-bad", "Bad", TableArchetype::Xy(xy)).unwrap();

    // Non-finite x_error_cells rejected.
    ds.format_metadata = Some(TableFormatMetadata {
        x_error_cells: vec![Cell { value: CellValue::Number(f64::NAN), excluded: false }],
        ..TableFormatMetadata::default()
    });
    assert!(matches!(ds.validate_finite_metadata(), Err(DocError::InvalidCellValue { .. })));

    // Out-of-bounds row range rejected.
    ds.format_metadata = Some(TableFormatMetadata {
        scientific_ranges: vec![CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 0, 5)],
        ..TableFormatMetadata::default()
    });
    assert!(matches!(ds.validate(), Err(DocError::InvalidCellValue { .. })));

    // Inverted row range rejected.
    ds.format_metadata = Some(TableFormatMetadata {
        section_title_ranges: vec![CellRowRange::new(TableColumnTarget::RowTitles, 1, 0)],
        ..TableFormatMetadata::default()
    });
    assert!(matches!(ds.validate(), Err(DocError::InvalidCellValue { .. })));

    // Out-of-bounds column rejected.
    ds.format_metadata = Some(TableFormatMetadata { scientific_columns: vec![3], ..TableFormatMetadata::default() });
    assert!(matches!(ds.validate(), Err(DocError::InvalidCellValue { .. })));

    // Invalid display_decimals (>15) rejected.
    ds.format_metadata = Some(TableFormatMetadata {
        x_time_display: Some(XTimeDisplayFormat { display_decimals: Some(16), ..XTimeDisplayFormat::default() }),
        ..TableFormatMetadata::default()
    });
    assert!(matches!(ds.validate(), Err(DocError::InvalidCellValue { .. })));

    // 0-row table rejects non-empty x_error_cells and x_time_display.formatted_labels.
    let zero_row_xy = XyTable::new(SubcolumnMode::Single, 1, 0).unwrap();
    let mut zero_ds = DataSheet::new("data-zero", "Empty", TableArchetype::Xy(zero_row_xy)).unwrap();
    zero_ds.format_metadata = Some(TableFormatMetadata { x_error_cells: vec![Cell::number(0.5)], ..TableFormatMetadata::default() });
    assert!(matches!(zero_ds.validate(), Err(DocError::InvalidCellValue { .. })));
    zero_ds.format_metadata = Some(TableFormatMetadata {
        x_time_display: Some(XTimeDisplayFormat { formatted_labels: vec![String::from("00:00:00")], ..XTimeDisplayFormat::default() }),
        ..TableFormatMetadata::default()
    });
    assert!(matches!(zero_ds.validate(), Err(DocError::InvalidCellValue { .. })));

    // Oversized InfoSheet::alert_text rejected in Strict mode and truncated cleanly in Normalize mode.
    let mut info = InfoSheet::new_preseeded("info-big", "Big Alert").unwrap();
    info.alert_text = Some("é".repeat(MAX_FLOATING_NOTE_BODY_BYTES));
    assert!(matches!(info.validate(), Err(DocError::TitleTooLong { .. })));

    let mut warnings = Vec::new();
    info.validate_with_mode(ValidationMode::Normalize, &mut warnings).unwrap();
    assert!(!warnings.is_empty());
    assert!(info.alert_text.as_deref().unwrap().len() <= MAX_FLOATING_NOTE_BODY_BYTES);
}

/// Four annotated rows in a table with two blank rows below them.
fn row_bound_sheet() -> DataSheet {
    let xy = XyTable::new(SubcolumnMode::Single, 2, 6).unwrap();
    let mut ds = DataSheet::new("data-rows", "Rows", TableArchetype::Xy(xy)).unwrap();
    let y0 = TableColumnTarget::Data { col: 0, subcol: 0 };
    ds.format_metadata = Some(TableFormatMetadata {
        x_error_cells: (0..4).map(|r| Cell::number(f64::from(r))).collect(),
        scientific_columns: vec![1],
        scientific_ranges: vec![CellRowRange::new(y0, 1, 2)],
        cell_alignments: vec![
            CellAlignmentRange::new(y0, 0, 3, CellHorizontalAlignment::Left),
            CellAlignmentRange::new(y0, 2, 2, CellHorizontalAlignment::Decimal),
        ],
        x_time_display: Some(XTimeDisplayFormat { formatted_labels: ["a", "b", "c", "d"].map(String::from).to_vec(), ..Default::default() }),
        ..TableFormatMetadata::default()
    });
    ds
}

/// What each row carries: X error, X label, scientific flag and alignment of the first Y column.
fn row_view(ds: &DataSheet) -> Vec<(Option<f64>, String, bool, Option<CellHorizontalAlignment>)> {
    let fmt = ds.format_metadata.as_ref().unwrap();
    let y0 = TableColumnTarget::Data { col: 0, subcol: 0 };
    let label = |r: usize| fmt.x_time_display.as_ref().and_then(|t| t.formatted_labels.get(r)).cloned().unwrap_or_default();
    (0..ds.archetype.row_count())
        .map(|r| (fmt.x_error_cells.get(r).and_then(Cell::active_number), label(r), fmt.is_cell_scientific(y0, r), fmt.cell_alignment(y0, r)))
        .collect()
}

#[test]
fn format_metadata_follows_its_rows_through_sorting_and_insertion() {
    let before = row_view(&row_bound_sheet());

    let mut sorted = row_bound_sheet();
    let perm = [2, 0, 3, 1, 5, 4];
    sorted.permute_rows(&perm).unwrap();
    sorted.validate().unwrap();
    assert_eq!(row_view(&sorted), perm.map(|r| before[r].clone()));

    let mut inserted = row_bound_sheet();
    inserted.shift_rows_down(1, 2, 4);
    inserted.validate().unwrap();
    let after = row_view(&inserted);
    assert_eq!(after.len(), 6);
    assert_eq!((after[0].clone(), after[3..].to_vec()), (before[0].clone(), before[1..4].to_vec()));
    assert_eq!((after[1].0, after[1].1.as_str(), after[1].2), (None, "", false), "inserted rows start blank");
}

#[test]
fn format_metadata_is_renumbered_with_its_columns_and_cut_to_the_table() {
    let mut fmt = row_bound_sheet().format_metadata.unwrap();
    fmt.map_columns(|c| (c == 1).then_some(0));
    assert_eq!(fmt.scientific_columns, vec![0]);
    assert!(fmt.scientific_ranges.is_empty() && fmt.cell_alignments.is_empty(), "attributes of a removed column go with it");

    let mut fmt = row_bound_sheet().format_metadata.unwrap();
    fmt.fit_to_table(2, 1);
    assert_eq!((fmt.x_error_cells.len(), fmt.scientific_columns.len()), (2, 0));
    assert_eq!(fmt.scientific_ranges, vec![CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 1, 1)]);
    assert_eq!(fmt.cell_alignments.len(), 1, "the alignment that started past the last row is gone");
}
