use super::*;
use crate::import::import_pzfx_bytes;

#[test]
fn coverage_table_never_overclaims_conformant_below_threshold() {
    let mut seen = BTreeSet::new();
    for row in PZFX_FEATURE_CORPUS_COVERAGE {
        assert!(seen.insert(row.feature), "duplicate coverage row `{}`", row.feature);
        if row.status == PzfxFeatureCoverageStatus::Conformant {
            assert!(
                row.corpus_files >= 3 && row.corpus_sources >= 2,
                "row `{}` marked Conformant with ({}, {})",
                row.feature,
                row.corpus_files,
                row.corpus_sources
            );
        }
    }
}

#[test]
fn export_emits_required_features_and_zero_excluded_creator_attributes() {
    let mut doc = ProjectDocument::new("Deterministic Study").unwrap();
    let mut xy = curvebook_doc::XyTable::new(SubcolumnMode::MeanSd, 1, 2).unwrap();
    xy.x_title = String::from("Dose");
    xy.x_display_decimals = Some(1);
    if let Some(row) = xy.x_cells.get_mut(0)
        && let Some(cell) = row.first_mut()
    {
        *cell = Cell::number(1.0);
    }
    if let Some(row) = xy.x_cells.get_mut(1)
        && let Some(cell) = row.first_mut()
    {
        *cell = Cell::number(10.0);
    }
    if let Some(ds0) = xy.data_sets.first_mut() {
        ds0.title = String::from("Response");
        ds0.display_decimals = Some(3);
        if let Some(row) = ds0.cells.get_mut(0) {
            if let Some(c) = row.first_mut() {
                *c = Cell::number(12.5);
            }
            if let Some(c) = row.get_mut(1) {
                *c = Cell::number(0.8);
            }
        }
        if let Some(row) = ds0.cells.get_mut(1) {
            if let Some(c) = row.first_mut() {
                *c = Cell::excluded_number(99.0);
            }
            if let Some(c) = row.get_mut(1) {
                *c = Cell::number(1.2);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("data-1", "Curve", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let rep1 = export_pzfx_bytes(&doc).unwrap();
    let rep2 = export_pzfx_bytes(&doc).unwrap();
    assert_eq!(rep1.bytes, rep2.bytes, "export must be byte-identical");
    assert!(rep1.warnings.is_empty(), "expected zero warnings for conformant subset: {:?}", rep1.warnings);

    let xml = std::str::from_utf8(&rep1.bytes).unwrap();
    let feats = collect_emitted_pzfx_features(xml);
    for required in [
        "attr:<Root>@PrismXMLVersion",
        "elem:<Root>/Created",
        "elem:<Root>/InfoSequence",
        "elem:<Root>/TableSequence",
        "elem:TableSequence/Ref",
        "attr:Ref@ID",
        "attr:Ref@Selected",
        "attr:YColumn@Width",
        "attr:YColumn@Decimals",
        "attr:YColumn@Subcolumns",
        "elem:YColumn/Title",
        "elem:YColumn/Subcolumn",
        "elem:Subcolumn/d",
    ] {
        assert!(feats.contains_key(required), "missing required feature `{required}` in {feats:?}");
    }
    for excluded in [
        "attr:OriginalVersion@CreatedByProgram",
        "attr:OriginalVersion@Login",
        "attr:OriginalVersion@DateTime",
        "elem:<Root>/Template",
        "elem:<Root>/Title",
    ] {
        assert!(!feats.contains_key(excluded), "emitted forbidden feature `{excluded}`");
    }

    let reimported = import_pzfx_bytes(&rep1.bytes).unwrap();
    assert!(reimported.warnings.is_empty(), "reimport warnings: {:?}", reimported.warnings);
    let diff = compare_pzfx_data_layer(&doc, &reimported.document);
    assert!(diff.is_identical(), "round-trip diff: {diff:?}");
}

#[test]
fn collect_dataset_subcolumn_titles_preserves_partial_and_truncates_extra_titles() {
    let mut c0 = DataSetColumn::new("A", 3, 1).expect("col A");
    c0.subcolumn_titles = vec![String::from("Rep A")]; // partial: len 1 < 3
    let mut c1 = DataSetColumn::new("B", 3, 1).expect("col B");
    c1.subcolumn_titles = vec![String::from("R1"), String::from("R2"), String::from("R3"), String::from("Extra")]; // over-long: len 4 > 3

    let (own_set, by_subcol) = collect_dataset_subcolumn_titles(&[c0, c1], SubcolumnMode::RawReplicates(3));
    assert!(own_set);
    assert_eq!(by_subcol, vec![vec!["Rep A", "R1"], vec!["", "R2"], vec!["", "R3"]]);

    // Titles only beyond subcol_count must not emit an all-empty <SubColumnTitles> block.
    let mut c_only_extra = DataSetColumn::new("C", 2, 1).expect("col C");
    c_only_extra.subcolumn_titles = vec![String::new(), String::new(), String::from("Beyond")];
    let (own2, by_subcol2) = collect_dataset_subcolumn_titles(&[c_only_extra], SubcolumnMode::RawReplicates(2));
    assert!(!own2);
    assert!(by_subcol2.is_empty());
}

#[test]
fn floats_close_uses_relative_tolerance_without_unit_floor() {
    assert!(floats_close(0.0, -0.0));
    assert!(floats_close(1e-15, 1e-15 * (1.0 + 5e-13)));
    assert!(!floats_close(1e-14, 0.0), "femtomolar value zeroed must not compare equal");
    assert!(!floats_close(1e-13, 2e-13), "2x corruption below 1e-12 must not compare equal");
}
