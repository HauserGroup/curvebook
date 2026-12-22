use super::*;
use crate::archetypes::{MultipleVariablesTable, VariableRole};

#[test]
fn set_cells_batch_and_binary_search_metadata_match_single_cell_semantics() {
    let mut mv = MultipleVariablesTable::new(2, 4).expect("mv table");
    for var in &mut mv.variables {
        var.role = VariableRole::Continuous;
        var.role_inferred = true;
        for (r, slot) in var.cells.iter_mut().enumerate() {
            *slot = Cell::number((r + 1) as f64);
        }
    }
    let mut ds = DataSheet::new("mv-batch", "MV Batch", TableArchetype::MultipleVariables(mv)).expect("ds");
    ds.set_excluded_with_reason(CellCoord::new(2, 0, 0), "outlier", "r2", "unix:2").expect("note r2");
    ds.set_excluded_with_reason(CellCoord::new(0, 0, 0), "outlier", "r0", "unix:1").expect("note r0");
    ds.set_excluded_with_reason(CellCoord::new(2, 0, 0), "outlier", "r2-updated", "unix:3").expect("update r2");
    assert_eq!(ds.exclusion_notes.len(), 2);
    assert_eq!(ds.exclusion_note(CellCoord::new(0, 0, 0)).map(|n| n.note.as_str()), Some("r0"));
    assert_eq!(ds.exclusion_note(CellCoord::new(2, 0, 0)).map(|n| n.note.as_str()), Some("r2-updated"));
    assert_eq!(ds.exclusion_note(CellCoord::new(1, 0, 0)), None);

    ds.plate_well_origins = vec![
        PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
        PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: String::from("B01") },
        PlateCellOrigin { coord: CellCoord::new(3, 1, 0), well: String::from("D02") },
    ];
    assert_eq!(ds.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
    assert_eq!(ds.plate_well_origin(CellCoord::new(1, 0, 0)), Some("B01"));
    assert_eq!(ds.plate_well_origin(CellCoord::new(2, 0, 0)), None);

    let count = ds
        .set_cells_batch(vec![
            // Unexclude (0,0,0) with changed text value -> clears exclusion note, clears plate origin, flips col 0 role to Categorical
            (CellCoord::new(0, 0, 0), Cell::text("GroupA")),
            // Write same value to (1,0,0) -> preserves plate origin B01
            (CellCoord::new(1, 0, 0), Cell::number(2.0)),
            // Write new numeric value to (3,1,0) -> clears plate origin D02, keeps col 1 Continuous
            (CellCoord::new(3, 1, 0), Cell::number(99.0)),
        ])
        .expect("batch");
    assert_eq!(count, 3);
    assert_eq!(ds.exclusion_note(CellCoord::new(0, 0, 0)), None);
    assert_eq!(ds.exclusion_note(CellCoord::new(2, 0, 0)).map(|n| n.note.as_str()), Some("r2-updated"));
    assert_eq!(ds.plate_well_origin(CellCoord::new(0, 0, 0)), None);
    assert_eq!(ds.plate_well_origin(CellCoord::new(1, 0, 0)), Some("B01"));
    assert_eq!(ds.plate_well_origin(CellCoord::new(3, 1, 0)), None);
    if let TableArchetype::MultipleVariables(t) = &ds.archetype {
        assert_eq!(t.variables[0].role, VariableRole::Categorical);
        assert_eq!(t.variables[1].role, VariableRole::Continuous);
    }

    // Unsorted pub Vec metadata (e.g. direct caller mutation or JSON deserialization) must still resolve.
    ds.plate_well_origins = vec![
        PlateCellOrigin { coord: CellCoord::new(3, 1, 0), well: String::from("D02") },
        PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
        PlateCellOrigin { coord: CellCoord::new(2, 0, 0), well: String::from("H12") },
    ];
    assert_eq!(ds.plate_well_origin(CellCoord::new(2, 0, 0)), Some("H12"));
    assert_eq!(ds.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
    assert_eq!(ds.plate_well_origin(CellCoord::new(3, 1, 0)), Some("D02"));

    ds.exclusion_notes = vec![
        CellExclusionNote {
            coord: CellCoord::new(3, 0, 0),
            reason_tag: String::from("outlier"),
            note: String::from("r3"),
            timestamp_utc: String::from("unix:4"),
        },
        CellExclusionNote {
            coord: CellCoord::new(1, 0, 0),
            reason_tag: String::from("outlier"),
            note: String::from("r1"),
            timestamp_utc: String::from("unix:5"),
        },
    ];
    assert_eq!(ds.exclusion_note(CellCoord::new(1, 0, 0)).map(|n| n.note.as_str()), Some("r1"));
    assert_eq!(ds.exclusion_note(CellCoord::new(3, 0, 0)).map(|n| n.note.as_str()), Some("r3"));
    ds.set_excluded_with_reason(CellCoord::new(1, 0, 0), "outlier", "r1-updated", "unix:6").expect("update unsorted");
    assert_eq!(ds.exclusion_note(CellCoord::new(1, 0, 0)).map(|n| n.note.as_str()), Some("r1-updated"));
}

#[test]
fn linked_region_sparse_owned_cells_binary_search_and_partition_point() {
    let mut region = LinkedDataRegion {
        id: String::from("lnk-sparse"),
        spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(100, 3, 1)),
        provenance_summary: String::from("sparse test"),
        owned_cells: Some(vec![
            CellCoord::new(50, 2, 1),
            CellCoord::new(10, 1, 0),
            CellCoord::new(10, 1, 0), // duplicate
            CellCoord::new(25, 0, 0),
            CellCoord::new(50, 2, 0),
        ]),
        last_refreshed_at: None,
        source_digest: None,
        record_source_constants: false,
    };
    region.sort_owned_cells();
    assert_eq!(
        region.owned_cells.as_deref(),
        Some([CellCoord::new(10, 1, 0), CellCoord::new(25, 0, 0), CellCoord::new(50, 2, 0), CellCoord::new(50, 2, 1)].as_slice())
    );

    // owns_coord hits and misses via binary search
    assert!(region.owns_coord(CellCoord::new(10, 1, 0)));
    assert!(region.owns_coord(CellCoord::new(25, 0, 0)));
    assert!(region.owns_coord(CellCoord::new(50, 2, 1)));
    assert!(!region.owns_coord(CellCoord::new(10, 0, 0)));
    assert!(!region.owns_coord(CellCoord::new(26, 0, 0)));
    assert!(!region.owns_coord(CellCoord::new(99, 3, 1)));

    // overlaps_cell_box via partition_point across row/col/subcol boundaries
    assert!(!region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(9, 3, 1))));
    assert!(region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(10, 1, 0), CellCoord::new(10, 1, 0))));
    assert!(!region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(10, 2, 0), CellCoord::new(24, 3, 1))));
    assert!(region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(20, 0, 0), CellCoord::new(30, 0, 0))));
    assert!(!region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(50, 2, 2), CellCoord::new(50, 2, 3))));
    assert!(region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(50, 2, 1), CellCoord::new(60, 3, 1))));
    assert!(!region.overlaps_cell_box(SheetCellRange::new(CellCoord::new(51, 0, 0), CellCoord::new(100, 3, 1))));

    // Empty sparse footprint owns nothing and overlaps nothing
    let empty = LinkedDataRegion { owned_cells: Some(Vec::new()), ..region.clone() };
    assert!(empty.is_empty_footprint());
    assert!(!empty.owns_coord(CellCoord::new(10, 1, 0)));
    assert!(!empty.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(100, 3, 1))));

    // DataSheet deserialization normalizes unsorted owned_cells so validate + lookups work
    let col = crate::archetypes::ColumnTable::new(crate::archetypes::ColumnDesignHint::UnpairedReplicates, 4, 60).expect("col");
    let mut ds = DataSheet::new("ds-lnk", "Linked", TableArchetype::Column(col)).expect("ds");
    ds.linked_regions.push(LinkedDataRegion { owned_cells: Some(vec![CellCoord::new(50, 2, 0), CellCoord::new(10, 1, 0)]), ..region });
    let json = serde_json::to_string(&ds).expect("serialize");
    let rt: DataSheet = serde_json::from_str(&json).expect("deserialize");
    rt.validate().expect("validate sorted");
    let rt_reg = rt.linked_regions.first().expect("region");
    assert!(rt_reg.owns_coord(CellCoord::new(10, 1, 0)));
    assert!(rt_reg.owns_coord(CellCoord::new(50, 2, 0)));
    assert!(!rt_reg.owns_coord(CellCoord::new(25, 0, 0)));
}

#[test]
fn large_exclusion_notes_and_plate_well_origins_use_binary_search() {
    let rows = 64_usize;
    let mut col = crate::archetypes::ColumnTable::new(crate::archetypes::ColumnDesignHint::UnpairedReplicates, 2, rows).expect("col");
    for ds_col in &mut col.data_sets {
        for (r, row_cells) in ds_col.cells.iter_mut().enumerate() {
            if let Some(cell) = row_cells.first_mut() {
                *cell = Cell::number(r as f64);
            }
        }
    }
    let mut ds = DataSheet::new("ds-plate-bs", "Plate Binary Search", TableArchetype::Column(col)).expect("ds");

    // Insert >16 exclusion notes in reverse order; set_excluded_with_reason keeps them sorted.
    for r in (0..rows).step_by(2).rev() {
        ds.set_excluded_with_reason(CellCoord::new(r, 0, 0), "outlier", format!("note-{r}"), "unix:1").expect("set excl");
    }
    assert_eq!(ds.exclusion_notes.len(), 32);
    assert!(ds.exclusion_notes.is_sorted_by_key(|n| n.coord));

    // Populate >16 plate well origins in unsorted order and verify serde roundtrip sorts them.
    for r in (0..rows).step_by(2).rev() {
        ds.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(r, 1, 0), well: format!("W{r:02}") });
    }
    let json = serde_json::to_string(&ds).expect("serialize");
    let rt: DataSheet = serde_json::from_str(&json).expect("deserialize");
    rt.validate().expect("validate");
    assert!(rt.plate_well_origins.is_sorted_by_key(|e| e.coord));

    // Verify binary-search hits and misses across start, middle, and end
    for r in 0..rows {
        if r % 2 == 0 {
            assert_eq!(rt.exclusion_note(CellCoord::new(r, 0, 0)).map(|n| n.note.as_str()), Some(format!("note-{r}").as_str()));
            assert_eq!(rt.plate_well_origin(CellCoord::new(r, 1, 0)), Some(format!("W{r:02}").as_str()));
        } else {
            assert_eq!(rt.exclusion_note(CellCoord::new(r, 0, 0)), None);
            assert_eq!(rt.plate_well_origin(CellCoord::new(r, 1, 0)), None);
        }
    }
    assert_eq!(rt.exclusion_note(CellCoord::new(rows + 5, 0, 0)), None);
    assert_eq!(rt.plate_well_origin(CellCoord::new(rows + 5, 1, 0)), None);
}

#[test]
fn add_linked_region_sorts_sparse_owned_cells_for_binary_search() {
    let col = crate::archetypes::ColumnTable::new(crate::archetypes::ColumnDesignHint::UnpairedReplicates, 2, 10).expect("col");
    let mut ds = DataSheet::new("ds-link-sort", "Link Sort", TableArchetype::Column(col)).expect("ds");
    let unsorted = vec![CellCoord::new(7, 1, 0), CellCoord::new(2, 0, 0), CellCoord::new(5, 0, 0), CellCoord::new(2, 0, 0)];
    let region = LinkedDataRegion {
        id: String::from("reg-1"),
        spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
        target_range: SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(7, 1, 0)),
        provenance_summary: String::from("Sparse paste"),
        owned_cells: Some(unsorted),
        last_refreshed_at: None,
        source_digest: None,
        record_source_constants: false,
    };
    ds.add_linked_region(region).expect("add_linked_region");
    let stored = &ds.linked_regions[0];
    assert_eq!(stored.owned_cells.as_deref(), Some(&[CellCoord::new(2, 0, 0), CellCoord::new(5, 0, 0), CellCoord::new(7, 1, 0)][..]));
    assert!(stored.owns_coord(CellCoord::new(2, 0, 0)));
    assert!(stored.owns_coord(CellCoord::new(5, 0, 0)));
    assert!(stored.owns_coord(CellCoord::new(7, 1, 0)));
    assert!(!stored.owns_coord(CellCoord::new(3, 0, 0)));
    assert!(stored.overlaps_cell_box(SheetCellRange::new(CellCoord::new(4, 0, 0), CellCoord::new(6, 0, 0))));
    assert!(!stored.overlaps_cell_box(SheetCellRange::new(CellCoord::new(3, 0, 0), CellCoord::new(4, 1, 0))));
}

#[test]
fn linked_regions_validation_and_total_cell_text_bytes_include_notes_and_origins() {
    let col = crate::archetypes::ColumnTable::new(crate::archetypes::ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col");
    let base_ds = DataSheet::new("ds-lr", "LR", TableArchetype::Column(col)).expect("ds");
    let make_region = |id: &str| LinkedDataRegion {
        id: id.to_owned(),
        spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
        provenance_summary: String::from("ok"),
        owned_cells: None,
        last_refreshed_at: None,
        source_digest: None,
        record_source_constants: false,
    };

    // Empty region id rejected.
    let mut bad = base_ds.clone();
    bad.linked_regions.push(make_region("   "));
    assert!(matches!(bad.validate(), Err(DocError::EmptyIdentifier)));

    // Oversized provenance summary rejected.
    let mut bad_prov = base_ds.clone();
    let mut r = make_region("r1");
    r.provenance_summary = "x".repeat(crate::MAX_TITLE_BYTES + 1);
    bad_prov.linked_regions.push(r);
    assert!(matches!(bad_prov.validate(), Err(DocError::TitleTooLong { .. })));

    // Too many missing sentinels rejected.
    let mut bad_sent = base_ds.clone();
    let mut r = make_region("r1");
    r.spec.filter.missing_sentinels = vec![String::from("NA"); 129];
    bad_sent.linked_regions.push(r);
    assert!(matches!(bad_sent.validate(), Err(DocError::TooManyCells { .. })));

    // Too many linked regions rejected.
    let mut bad_count = base_ds.clone();
    for i in 0..257 {
        bad_count.linked_regions.push(make_region(&format!("r-{i}")));
    }
    assert!(matches!(bad_count.validate(), Err(DocError::TooManyCells { .. })));

    // total_cell_text_bytes includes exclusion_notes and plate_well_origins.
    let mut doc = crate::ProjectDocument::new("Notes Budget").expect("doc");
    let mut ds_notes = base_ds;
    ds_notes.set_excluded_with_reason(CellCoord::new(0, 0, 0), "outlier", "a".repeat(120), "2026-01-01T00:00:00Z").expect("note");
    ds_notes.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: String::from("A01") });
    doc.add_data_sheet(ds_notes).expect("add");
    let bytes = doc.total_cell_text_bytes().expect("bytes");
    assert_eq!(bytes, "outlier".len() + 120 + "2026-01-01T00:00:00Z".len() + "A01".len());
}
