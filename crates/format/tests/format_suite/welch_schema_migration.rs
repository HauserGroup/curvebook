//! Schema v12 -> current migration tests verifying saved methods remain intact and newer schemas are refused (`R33.10`, `SP4.3`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CURRENT_SCHEMA_VERSION, Cell, ColumnDesignHint, ColumnTable, DataSheet, OneWayAnovaSpec, OneWayMethod,
    ProjectDocument, ResultSheet, SheetId, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_format::archive::{migrate_document_json, open_project_bytes, save_project_bytes};
use curvebook_format::error::FormatError;
use serde_json::json;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn schema_v12_to_v13_preserves_saved_student_ordinary_and_bf_welch_methods() -> TestResult {
    assert_eq!(CURRENT_SCHEMA_VERSION, 17);

    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    for (c, base) in [(0, 10.0), (1, 15.0), (2, 22.0)] {
        for r in 0..4 {
            col.data_sets[c].cells[r][0] = Cell::number(base + (r as f64));
        }
    }
    let ds = DataSheet::new(SheetId::new("ds-1"), "Groups", TableArchetype::Column(col))?;
    doc.add_data_sheet(ds)?;

    for (id, kind) in [
        ("res-student", AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() })),
        ("res-ordinary", AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() })),
        ("res-bf-welch", AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::BrownForsytheAndWelch, ..Default::default() })),
        ("res-ln-bf", AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::LognormalWelchBf, ..Default::default() })),
    ] {
        let spec = AnalysisSpec::new(SheetId::new(id), SheetId::new("ds-1"), kind)?;
        doc.add_result_sheet(ResultSheet::new(spec)?)?;
    }

    // Downgrade JSON to schema_version 12 and run v12 -> v13 migration.
    let mut v12_val = serde_json::to_value(&doc)?;
    v12_val["schema_version"] = json!(12);
    let upgraded_val = migrate_document_json(v12_val, 12)?;
    let upgraded: ProjectDocument = serde_json::from_value(upgraded_val)?;
    assert_eq!(upgraded.schema_version, CURRENT_SCHEMA_VERSION);

    let method_of = |id: &str| upgraded.result_sheet(&SheetId::new(id)).unwrap().analysis.kind.clone();
    assert!(matches!(method_of("res-student"), AnalysisKind::TwoGroupComparison(s) if s.method == TwoGroupMethod::UnpairedT));
    assert!(matches!(method_of("res-ordinary"), AnalysisKind::OneWayAnova(s) if s.method == OneWayMethod::OrdinaryAnova));
    assert!(matches!(method_of("res-bf-welch"), AnalysisKind::OneWayAnova(s) if s.method == OneWayMethod::BrownForsytheAndWelch));
    assert!(matches!(method_of("res-ln-bf"), AnalysisKind::OneWayAnova(s) if s.method == OneWayMethod::LognormalWelchBf));

    // New v13 WelchAnova + LognormalWelch round-trip cleanly through archive save/open.
    let mut v13_doc = upgraded;
    v13_doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-welch"),
        SheetId::new("ds-1"),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()),
    )?)?)?;
    v13_doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-ln-welch"),
        SheetId::new("ds-1"),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::LognormalWelch, ..Default::default() }),
    )?)?)?;
    let bytes = save_project_bytes(&v13_doc)?;
    let reopened = open_project_bytes(&bytes)?;
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(matches!(
        reopened.result_sheet(&SheetId::new("res-welch")).unwrap().analysis.kind,
        AnalysisKind::OneWayAnova(ref s) if s.method == OneWayMethod::WelchAnova
    ));
    assert!(matches!(
        reopened.result_sheet(&SheetId::new("res-ln-welch")).unwrap().analysis.kind,
        AnalysisKind::OneWayAnova(ref s) if s.method == OneWayMethod::LognormalWelch
    ));

    // A schema newer than the current release is refused cleanly.
    let future = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&reopened)?;
    future_val["schema_version"] = json!(future);
    let err = migrate_document_json(future_val, future).unwrap_err();
    assert_eq!(err, FormatError::UnsupportedSchemaVersion { version: future, max_supported: CURRENT_SCHEMA_VERSION });
    Ok(())
}

#[test]
fn saved_projects_preserve_legacy_row_test_one_way_and_factorial_rm_specs() -> TestResult {
    use curvebook_doc::{FactorialAnovaSpec, GroupedTable, MultipleRowTestsSpec, RepeatedMeasuresDesign, RmSphericityCorrection, SubcolumnMode};

    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    for (c, base) in [(0, 10.0), (1, 15.0), (2, 22.0)] {
        for r in 0..4 {
            col.data_sets[c].cells[r][0] = Cell::number(base + (r as f64));
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("col-1"), "Column", TableArchetype::Column(col))?)?;

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 3)?;
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 3.0 + (c as f64) * 2.0 + (s as f64) * 0.5);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("grp-1"), "Grouped", TableArchetype::Grouped(grp))?)?;

    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-row-legacy"),
        SheetId::new("grp-1"),
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { assume_equal_sd: true, ..MultipleRowTestsSpec::default() }),
    )?)?)?;
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-ow-legacy"),
        SheetId::new("col-1"),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { compute_effect_sizes: false, ..OneWayAnovaSpec::default() }),
    )?)?)?;
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        SheetId::new("res-fac-rm-legacy"),
        SheetId::new("grp-1"),
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::None,
            ..FactorialAnovaSpec::default()
        }),
    )?)?)?;

    // Strip `assume_equal_sd` and `sphericity_correction` to simulate older saved archives that omitted them.
    let mut doc_json = serde_json::to_value(&doc)?;
    for rs in doc_json["result_sheets"].as_array_mut().unwrap() {
        if let Some(mr) = rs["analysis"]["kind"].get_mut("MultipleRowTTests").and_then(serde_json::Value::as_object_mut) {
            mr.remove("assume_equal_sd");
        }
        if let Some(fac) = rs["analysis"]["kind"].get_mut("FactorialAnova").and_then(serde_json::Value::as_object_mut) {
            fac.remove("sphericity_correction");
        }
    }
    let decoded: ProjectDocument = serde_json::from_value(doc_json)?;
    let bytes = save_project_bytes(&decoded)?;
    let reopened = open_project_bytes(&bytes)?;

    assert!(matches!(
        reopened.result_sheet(&SheetId::new("res-row-legacy")).unwrap().analysis.kind,
        AnalysisKind::MultipleRowTTests(ref s) if s.assume_equal_sd
    ));
    assert!(matches!(
        reopened.result_sheet(&SheetId::new("res-ow-legacy")).unwrap().analysis.kind,
        AnalysisKind::OneWayAnova(ref s) if !s.compute_effect_sizes
    ));
    assert!(matches!(
        reopened.result_sheet(&SheetId::new("res-fac-rm-legacy")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(ref s)
            if s.repeated_measures == RepeatedMeasuresDesign::RowFactorMatched
                && s.sphericity_correction == RmSphericityCorrection::None
    ));
    Ok(())
}
