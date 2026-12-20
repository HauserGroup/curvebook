//! Focused regression tests for `.prism` import, export, analysis translation, and transform cache alignment.

use curvebook_doc::{
    AnalysisKind, Cell, CellValue, DataSheet, MultipleVariablesTable, ProjectDocument, SubcolumnMode, SurvivalAnalysisSpec, TableArchetype,
    VariableRole, XColumnMode, XyTable,
};
use curvebook_format_archive::{export_prism_bytes, import_prism_bytes, load_cached_transform_table, translate_analysis_parameters};
use curvebook_format_core::zip::{ZipArchive, ZipIndex, ZipLimits, ZipReadOptions, ZipWriter};
use serde_json::json;

#[test]
fn prism_error_bar_subcolumn_titles_swap_on_export_and_import_and_respect_own_titles_flag() {
    let mut doc = ProjectDocument::new("Error Bar Subcol Titles").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::MeanLowHigh, 2, 2).unwrap();
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.x_cells[1][0] = Cell::number(2.0);
    // Dataset 0 has custom subcolumn titles; Dataset 1 has NO custom subcolumn titles (HV-283).
    xy.data_sets[0].title = String::from("Treated");
    xy.data_sets[0].subcolumn_titles = vec![String::from("Mean"), String::from("-SEM"), String::from("+SEM")];
    xy.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(1.5), Cell::number(2.5)];
    xy.data_sets[0].cells[1] = vec![Cell::number(20.0), Cell::number(2.0), Cell::number(3.0)];
    xy.data_sets[1].title = String::from("Control");
    xy.data_sets[1].cells[0] = vec![Cell::number(5.0), Cell::number(0.5), Cell::number(0.8)];
    xy.data_sets[1].cells[1] = vec![Cell::number(8.0), Cell::number(0.7), Cell::number(1.1)];
    doc.add_data_sheet(DataSheet::new("d1", "Assay", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let exported = export_prism_bytes(&doc).unwrap();
    let re = import_prism_bytes(&exported.bytes).unwrap();
    let TableArchetype::Xy(re_xy) = &re.document.data_sheets[0].archetype else {
        panic!("expected XY");
    };
    // HV-140: titles must round-trip in CurveBook order `[Mean, -SEM, +SEM]`.
    assert_eq!(re_xy.data_sets[0].subcolumn_titles, vec!["Mean", "-SEM", "+SEM"]);
    assert_eq!(re_xy.data_sets[0].cells[0][0].active_number(), Some(10.0));
    assert_eq!(re_xy.data_sets[0].cells[0][1].active_number(), Some(1.5));
    assert_eq!(re_xy.data_sets[0].cells[0][2].active_number(), Some(2.5));
    // HV-283: Dataset 1 had no subcolumn titles and DATASETS_USES_OWN_TITLES was set -> must stay empty.
    assert!(
        re_xy.data_sets[1].subcolumn_titles.is_empty(),
        "untitled Dataset 1 must not inherit Dataset 0's subcolumn titles: {:?}",
        re_xy.data_sets[1].subcolumn_titles
    );
}

#[test]
fn prism_export_preserves_explicit_zero_display_decimals() {
    let mut doc = ProjectDocument::new("Zero Decimals").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy.x_display_decimals = Some(0);
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.x_cells[1][0] = Cell::number(2.0);
    xy.data_sets[0].display_decimals = Some(0);
    xy.data_sets[0].cells[0][0] = Cell::number(10.0);
    xy.data_sets[0].cells[1][0] = Cell::number(20.0);
    doc.add_data_sheet(DataSheet::new("d1", "Int Table", TableArchetype::Xy(xy)).unwrap()).unwrap();

    // Also test timeSpan X with explicit display_decimals = Some(0).
    let mut xy_ts = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy_ts.x_mode = XColumnMode::DateOrElapsedTime { unit_label: String::from("Hours") };
    xy_ts.x_display_decimals = Some(0);
    xy_ts.x_cells[0][0] = Cell::number(1.0);
    xy_ts.x_cells[1][0] = Cell::number(2.0);
    xy_ts.data_sets[0].cells[0][0] = Cell::number(5.0);
    xy_ts.data_sets[0].cells[1][0] = Cell::number(6.0);
    doc.add_data_sheet(DataSheet::new("d2", "Elapsed Table", TableArchetype::Xy(xy_ts)).unwrap()).unwrap();

    let exported = export_prism_bytes(&doc).unwrap();
    let re = import_prism_bytes(&exported.bytes).unwrap();
    let TableArchetype::Xy(re_xy) = &re.document.data_sheets[0].archetype else { panic!() };
    assert_eq!(re_xy.x_display_decimals, Some(0));
    assert_eq!(re_xy.data_sets[0].display_decimals, Some(0));

    let TableArchetype::Xy(re_ts) = &re.document.data_sheets[1].archetype else { panic!() };
    assert_eq!(re_ts.x_display_decimals, Some(0));
}

#[test]
fn prism_mv_roundtrips_manual_categorical_and_explicit_continuous_roles() {
    let mut doc = ProjectDocument::new("MV Roles").unwrap();
    let mut mv = MultipleVariablesTable::new(2, 3).unwrap();
    mv.variables[0].title = String::from("GroupCode");
    mv.variables[0].cells = vec![Cell::number(0.0), Cell::number(1.0), Cell::number(0.0)].into();
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("EmptyContinuous");
    mv.variables[1].cells = vec![Cell::empty(), Cell::empty(), Cell::empty()].into();
    mv.variables[1].lock_role(VariableRole::Continuous);
    doc.add_data_sheet(DataSheet::new("mv1", "Cohort", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let exported = export_prism_bytes(&doc).unwrap();
    let re = import_prism_bytes(&exported.bytes).unwrap();
    let TableArchetype::MultipleVariables(re_mv) = &re.document.data_sheets[0].archetype else {
        panic!("expected MultipleVariables");
    };
    assert_eq!(re_mv.variables[0].role, VariableRole::Categorical);
    assert!(!re_mv.variables[0].role_inferred, "manual categorical role must remain locked on import");
    assert_eq!(re_mv.variables[1].role, VariableRole::Continuous);
    assert!(!re_mv.variables[1].role_inferred, "manual continuous role must remain locked on import");

    // Also test legacy `"continues"` spelling with `isManual: false` on a mixed/empty column.
    let mut zw = ZipWriter::new();
    zw.add_file(
        "document.json",
        serde_json::to_vec(&json!({
            "formatVersion": "1",
            "sheets": { "data": ["s1"] },
            "sheetAttributesMap": { "s1": { "title": "MV" } }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sheets/s1/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "s1",
            "title": "MV",
            "table": { "uid": "t1", "format": "multivariable", "dataFormat": "y_single", "dataSets": ["ds1"] }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sets/ds1.json",
        serde_json::to_vec(&json!({
            "@class": "VariableDataSet",
            "uid": "ds1",
            "title": "Conc",
            "currentType": "continues",
            "isManual": false,
            "replicates": [{ "valueType": "real" }]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("data/tables/t1/data.csv", b"N/A\n\n".to_vec()).unwrap();
    let imported = import_prism_bytes(&zw.finish().unwrap()).unwrap();
    let TableArchetype::MultipleVariables(mv2) = &imported.document.data_sheets[0].archetype else { panic!() };
    assert_eq!(mv2.variables[0].role, VariableRole::Continuous);
    assert!(mv2.variables[0].role_inferred);
}

#[test]
fn prism_survival_preserves_series_exclusions_and_parses_timespan_x() {
    let mut zw = ZipWriter::new();
    zw.add_file(
        "document.json",
        serde_json::to_vec(&json!({
            "formatVersion": "1",
            "sheets": { "data": ["surv-series", "surv-timespan"] },
            "sheetAttributesMap": {
                "surv-series": { "title": "Series Survival" },
                "surv-timespan": { "title": "TimeSpan Survival" }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // 1. Survival with GeneratedSequence (`series`) X and excluded row 1.
    zw.add_file(
        "data/sheets/surv-series/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "surv-series",
            "table": {
                "uid": "t-series",
                "format": "survival",
                "dataFormat": "y_single",
                "xDataSet": "x-series",
                "xDataSetFormat": "series",
                "dataSets": ["y-series"]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sets/x-series.json",
        serde_json::to_vec(&json!({
            "uid": "x-series",
            "format": "series",
            "replicates": [{ "startValue": 0.0, "interval": 10.0, "cellAttributes": [{ "rows": "1", "attributes": ["EXCLUDED"] }] }]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("data/sets/y-series.json", serde_json::to_vec(&json!({ "uid": "y-series", "replicates": [{ "valueType": "real" }] })).unwrap())
        .unwrap();
    zw.add_file("data/tables/t-series/data.csv", b"1\n1\n0\n".to_vec()).unwrap();

    // 2. Survival with `timeSpan` X (`"01:30:00"` in Hours -> `1.5`).
    zw.add_file(
        "data/sheets/surv-timespan/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "surv-timespan",
            "table": {
                "uid": "t-ts",
                "format": "survival",
                "dataFormat": "y_single",
                "xDataSet": "x-ts",
                "xDataSetFormat": "timeSpan",
                "dataSets": ["y-ts"]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sets/x-ts.json",
        serde_json::to_vec(&json!({
            "uid": "x-ts",
            "format": "timeSpan",
            "dateTimeConversion": { "units": "Hours" },
            "replicates": [{ "valueType": "timespan" }]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("data/sets/y-ts.json", serde_json::to_vec(&json!({ "uid": "y-ts", "replicates": [{ "valueType": "real" }] })).unwrap()).unwrap();
    zw.add_file("data/tables/t-ts/data.csv", b"01:30:00,1\n03:00:00,0\n".to_vec()).unwrap();

    let rep = import_prism_bytes(&zw.finish().unwrap()).unwrap();
    let TableArchetype::Survival(s1) = &rep.document.data_sheets[0].archetype else { panic!() };
    assert!(!s1.times[0].excluded);
    assert!(s1.times[1].excluded, "HV-284: excluded_rows must apply to GeneratedSequence survival times");
    assert_eq!(s1.times[1].value, CellValue::Number(10.0));
    assert!(!s1.times[2].excluded);

    let TableArchetype::Survival(s2) = &rep.document.data_sheets[1].archetype else { panic!() };
    assert_eq!(s2.times[0].active_number(), Some(1.5), "HV-284: timeSpan survival times must parse to numeric hours");
    assert_eq!(s2.times[1].active_number(), Some(3.0));
}

#[test]
fn prism_import_preserves_rich_text_sheet_titles_across_all_sheet_types() {
    let mut zw = ZipWriter::new();
    zw.add_file(
        "document.json",
        serde_json::to_vec(&json!({
            "formatVersion": "1",
            "sheets": {
                "data": ["d-rich"],
                "info": ["i-rich"],
                "analyses": ["a-rich"],
                "graphs": ["g-rich"]
            },
            "sheetAttributesMap": {
                "d-rich": { "title": "IC50" },
                "i-rich": { "title": "10-6 M" },
                "a-rich": { "title": "E. coli fit" },
                "g-rich": { "title": "H2O curve" }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sheets/d-rich/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "d-rich",
            "title": { "string": "IC50", "formatting": [{ "range": "2~3", "attributes": { "baseline": "subscript" } }] },
            "table": { "uid": "t-rich", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-rich"] }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("data/sets/ds-rich.json", serde_json::to_vec(&json!({ "uid": "ds-rich", "replicates": [{ "valueType": "real" }] })).unwrap())
        .unwrap();
    zw.add_file("data/tables/t-rich/data.csv", b"1\n2\n".to_vec()).unwrap();

    zw.add_file(
        "info/i-rich/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "i-rich",
            "title": { "string": "10-6 M", "formatting": [{ "range": "2~3", "attributes": { "baseline": "superscript" } }] },
            "constants": []
        }))
        .unwrap(),
    )
    .unwrap();

    zw.add_file(
        "analyses/a-rich/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "a-rich",
            "analysisClass": "COLUMN_STATISTICS",
            "title": { "string": "E. coli fit", "formatting": [{ "range": "0~6", "attributes": { "italic": true } }] },
            "inputDataSets": ["ds-rich"]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("analyses/a-rich/results.json", serde_json::to_vec(&json!({ "content": {} })).unwrap()).unwrap();

    zw.add_file(
        "graphs/g-rich/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "g-rich",
            "title": { "string": "H2O curve", "formatting": [{ "range": "1", "attributes": { "baseline": "subscript" } }] },
            "inputDataSets": ["ds-rich"]
        }))
        .unwrap(),
    )
    .unwrap();

    let rep = import_prism_bytes(&zw.finish().unwrap()).unwrap();
    assert_eq!(rep.document.data_sheets[0].title, "IC<sub>50</sub>");
    assert_eq!(rep.document.info_sheets[0].title, "10<sup>-6</sup> M");
    assert_eq!(rep.document.result_sheets[0].title(), "<i>E. coli</i> fit");
    assert_eq!(rep.document.graph_sheets[0].title, "H<sub>2</sub>O curve");
}

#[test]
fn prism_survival_and_posttest_translation_and_transform_cache_width_alignment() {
    // HV-142: explicit logrankTest: false with absent twoGroupsLogrankTest must yield false.
    let surv_off = translate_analysis_parameters("SURVIVAL", &json!({ "content": { "calc": { "logrankTest": false } } })).unwrap();
    assert!(matches!(surv_off.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { log_rank_mantel_cox: false, .. })));
    let surv_default = translate_analysis_parameters("SURVIVAL", &json!({ "content": { "calc": {} } })).unwrap();
    assert!(matches!(surv_default.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { log_rank_mantel_cox: true, .. })));
    let surv_two =
        translate_analysis_parameters("SURVIVAL", &json!({ "content": { "calc": { "logrankTest": false, "twoGroupsLogrankTest": true } } })).unwrap();
    assert!(matches!(surv_two.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { log_rank_mantel_cox: true, .. })));

    // HV-294: non-NO_TESTS postTests without pairwiseTests must record a blocking option.
    let trend = translate_analysis_parameters("ONE_WAY_ANOVA", &json!({ "content": { "postTests": { "type": "TEST_FOR_LINEAR_TREND" } } })).unwrap();
    assert!(
        trend.blocking_options.iter().any(|b| b.contains("unmapped postTests type `TEST_FOR_LINEAR_TREND`")),
        "expected blocking reason for unmapped postTests type, got {:?}",
        trend.blocking_options
    );

    // HV-292: load_cached_transform_table falls back to x_meta.format (`series` -> width 0) and
    // view_sheet.table.data_format (`y_sd_n` -> width 3) when xDataSetFormat/replicates are omitted.
    let mut zw = ZipWriter::new();
    zw.add_file("analyses/an1/result_sheets/rs1.json", serde_json::to_vec(&json!({ "uid": "rs1", "dataSheet": "v1" })).unwrap()).unwrap();
    zw.add_file(
        "data/sheets/v1/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "v1",
            "flags": ["ANALYSIS_VIEW"],
            "table": {
                "uid": "tv1",
                "format": "view",
                "dataFormat": "y_sd_n",
                "xDataSet": "xv1",
                "dataSets": ["yv1", "yv2"]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("data/sets/xv1.json", serde_json::to_vec(&json!({ "uid": "xv1", "format": "series" })).unwrap()).unwrap();
    zw.add_file("data/sets/yv1.json", serde_json::to_vec(&json!({ "uid": "yv1" })).unwrap()).unwrap();
    zw.add_file("data/sets/yv2.json", serde_json::to_vec(&json!({ "uid": "yv2" })).unwrap()).unwrap();
    // No X column (`series` -> x_width=0), two `y_sd_n` datasets -> 3 + 3 = 6 CSV columns.
    zw.add_file("data/tables/tv1/data.csv", b"10,1,3,20,2,4\n".to_vec()).unwrap();
    let bytes = zw.finish().unwrap();
    let mut zip_index = ZipIndex::from_bytes_with_options(&bytes, ZipLimits::default(), ZipReadOptions::external_interop()).unwrap();
    let id_index = curvebook_format_archive::ArchiveIdIndex::from_zip_index(&zip_index);
    let sheet_obj = json!({ "preferredResultSheet": "rs1" }).as_object().unwrap().clone();
    let cached = load_cached_transform_table(&mut zip_index, &id_index, "an1", &sheet_obj).unwrap().unwrap();
    assert_eq!(cached.x_values, None);
    assert_eq!(cached.y_data_sets.len(), 2);
    assert_eq!(cached.y_data_sets[0][0], vec![Some(10.0), Some(1.0), Some(3.0)]);
    assert_eq!(cached.y_data_sets[1][0], vec![Some(20.0), Some(2.0), Some(4.0)]);

    // HV-141: ArchiveDocumentRef omits binary image_assets bytes from JSON serialization so
    // promoted-analysis save budget does not double-count base64-encoded images.
    let mut img_doc = ProjectDocument::new("Image Budget").unwrap();
    let raw_img = vec![0x89_u8; 2 * 1024 * 1024];
    img_doc.image_assets.push(curvebook_doc::ProjectImageAsset {
        asset_id: curvebook_doc::content_addressed_asset_id(&raw_img),
        media_type: curvebook_doc::ImageMimeKind::Png,
        pixel_size: (64, 64),
        bytes: raw_img,
    });
    let view_json = serde_json::to_vec(&curvebook_format_core::archive::ArchiveDocumentRef::from_doc(&img_doc)).unwrap();
    assert!(view_json.len() < 4096, "ArchiveDocumentRef must omit raw image bytes, got {} bytes", view_json.len());
    let _ = ZipArchive::from_bytes(&bytes).unwrap();
}
