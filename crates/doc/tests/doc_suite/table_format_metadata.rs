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
