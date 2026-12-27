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
    // Dataset 0 has custom subcolumn titles; Dataset 1 has NO custom subcolumn titles.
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
    // titles must round-trip in CurveBook order `[Mean, -SEM, +SEM]`.
    assert_eq!(re_xy.data_sets[0].subcolumn_titles, vec!["Mean", "-SEM", "+SEM"]);
    assert_eq!(re_xy.data_sets[0].cells[0][0].active_number(), Some(10.0));
    assert_eq!(re_xy.data_sets[0].cells[0][1].active_number(), Some(1.5));
    assert_eq!(re_xy.data_sets[0].cells[0][2].active_number(), Some(2.5));
    // Dataset 1 had no subcolumn titles and DATASETS_USES_OWN_TITLES was set -> must stay empty.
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
    assert!(s1.times[1].excluded, "excluded_rows must apply to GeneratedSequence survival times");
    assert_eq!(s1.times[1].value, CellValue::Number(10.0));
    assert!(!s1.times[2].excluded);

    let TableArchetype::Survival(s2) = &rep.document.data_sheets[1].archetype else { panic!() };
    assert_eq!(s2.times[0].active_number(), Some(1.5), "timeSpan survival times must parse to numeric hours");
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
    // explicit logrankTest: false with absent twoGroupsLogrankTest must yield false.
    let surv_off = translate_analysis_parameters("SURVIVAL", &json!({ "content": { "calc": { "logrankTest": false } } })).unwrap();
    assert!(matches!(surv_off.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { log_rank_mantel_cox: false, .. })));
    let surv_default = translate_analysis_parameters("SURVIVAL", &json!({ "content": { "calc": {} } })).unwrap();
    assert!(matches!(surv_default.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { log_rank_mantel_cox: true, .. })));
    let surv_two =
        translate_analysis_parameters("SURVIVAL", &json!({ "content": { "calc": { "logrankTest": false, "twoGroupsLogrankTest": true } } })).unwrap();
    assert!(matches!(surv_two.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { log_rank_mantel_cox: true, .. })));

    // non-NO_TESTS postTests without pairwiseTests must record a blocking option.
    let trend = translate_analysis_parameters("ONE_WAY_ANOVA", &json!({ "content": { "postTests": { "type": "TEST_FOR_LINEAR_TREND" } } })).unwrap();
    assert!(
        trend.blocking_options.iter().any(|b| b.contains("unmapped postTests type `TEST_FOR_LINEAR_TREND`")),
        "expected blocking reason for unmapped postTests type, got {:?}",
        trend.blocking_options
    );

    // load_cached_transform_table falls back to x_meta.format (`series` -> width 0) and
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

    // ArchiveDocumentRef omits binary image_assets bytes from JSON serialization so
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

#[test]
fn prism_xy_x_subcolumns_elapsed_units_limits_and_mv_export_fidelity() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable};

    // CB-1761: XY X subcolumn modes never mislabel replicates/SEM/limits as SD.
    let mut doc = ProjectDocument::new("XY X Subcolumns").unwrap();

    // 1. RawReplicates(3) X -> mean & sample SD in y_errorBar.
    let mut xy_reps =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(3) }, SubcolumnMode::Single, 1, 1).unwrap();
    xy_reps.x_cells[0] = vec![Cell::number(10.0), Cell::number(12.0), Cell::number(14.0)];
    xy_reps.data_sets[0].cells[0] = vec![Cell::number(1.0)];
    doc.add_data_sheet(DataSheet::new("xy-reps", "XY Reps", TableArchetype::Xy(xy_reps)).unwrap()).unwrap();

    // 2. MeanSemN X -> SD = SEM * sqrt(N).
    let mut xy_semn =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSemN }, SubcolumnMode::Single, 1, 1).unwrap();
    xy_semn.x_cells[0] = vec![Cell::number(10.0), Cell::number(2.0), Cell::number(4.0)];
    xy_semn.data_sets[0].cells[0] = vec![Cell::number(2.0)];
    doc.add_data_sheet(DataSheet::new("xy-semn", "XY SemN", TableArchetype::Xy(xy_semn)).unwrap()).unwrap();

    // 3. MeanSem X -> y_single central value only (SEM never written as SD).
    let mut xy_sem = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSem }, SubcolumnMode::Single, 1, 1).unwrap();
    xy_sem.x_cells[0] = vec![Cell::number(10.0), Cell::number(2.0)];
    xy_sem.data_sets[0].cells[0] = vec![Cell::number(3.0)];
    doc.add_data_sheet(DataSheet::new("xy-sem", "XY Sem", TableArchetype::Xy(xy_sem)).unwrap()).unwrap();

    // CB-1762: Unknown elapsed-time unit ("months") stays numeric y_single rather than Minutes.
    let mut xy_months =
        XyTable::new_with_x_mode(XColumnMode::DateOrElapsedTime { unit_label: String::from("months") }, SubcolumnMode::Single, 1, 2).unwrap();
    xy_months.x_title = String::from("Follow-up");
    xy_months.x_cells[0] = vec![Cell::number(1.0)];
    xy_months.x_cells[1] = vec![Cell::number(3.0)];
    xy_months.data_sets[0].cells[0] = vec![Cell::number(10.0)];
    xy_months.data_sets[0].cells[1] = vec![Cell::number(20.0)];
    doc.add_data_sheet(DataSheet::new("xy-months", "XY Months", TableArchetype::Xy(xy_months)).unwrap()).unwrap();

    // CB-1767: UpperLowerLimits with missing center and inverted limits emit explicit warnings.
    let mut col_lim = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::UpperLowerLimits, 1, 2).unwrap();
    col_lim.data_sets[0].title = String::from("CI");
    col_lim.data_sets[0].cells[0] = vec![Cell::empty(), Cell::number(5.0), Cell::number(15.0)];
    col_lim.data_sets[0].cells[1] = vec![Cell::number(10.0), Cell::number(12.0), Cell::number(8.0)];
    doc.add_data_sheet(DataSheet::new("col-lim", "Limits", TableArchetype::Column(col_lim)).unwrap()).unwrap();

    // CB-1769: Continuous MultipleVariables column with text cell warns when coerced to categorical.
    let mut mv = MultipleVariablesTable::new(1, 2).unwrap();
    mv.variables[0].title = String::from("Dose");
    mv.variables[0].lock_role(VariableRole::Continuous);
    mv.variables[0].cells[0] = Cell::number(1.0);
    mv.variables[0].cells[1] = Cell::text("ND");
    doc.add_data_sheet(DataSheet::new("mv-mixed", "MV Mixed", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let exported = export_prism_bytes(&doc).unwrap();
    let dropped_has =
        |needle: &str| exported.preflight.dropped.iter().any(|d| d.summary.contains(needle) || d.items.iter().any(|it| it.contains(needle)));
    assert!(dropped_has("X replicates (3 subcolumns)"), "preflight={:?}", exported.preflight.dropped);
    assert!(dropped_has("MeanSemN"), "preflight={:?}", exported.preflight.dropped);
    assert!(dropped_has("MeanSem"), "preflight={:?}", exported.preflight.dropped);
    assert!(dropped_has("months"), "preflight={:?}", exported.preflight.dropped);
    assert!(
        exported.preflight.dropped.iter().any(|d| d.items.iter().any(|it| it.contains("Dose") && it.contains("categorical"))),
        "preflight={:?}",
        exported.preflight.dropped
    );
    assert!(exported.warnings.iter().any(|w| w.message.contains("no central value")), "warnings={:?}", exported.warnings);
    assert!(exported.warnings.iter().any(|w| w.message.contains("clamped to 0")), "warnings={:?}", exported.warnings);

    let re = import_prism_bytes(&exported.bytes).unwrap();
    let TableArchetype::Xy(re_reps) = &re.document.data_sheets[0].archetype else { panic!("expected XY") };
    assert_eq!(re_reps.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd });
    assert_eq!(re_reps.x_cells[0][0].active_number(), Some(12.0));
    assert!((re_reps.x_cells[0][1].active_number().unwrap() - 2.0).abs() < 1e-12);

    let TableArchetype::Xy(re_semn) = &re.document.data_sheets[1].archetype else { panic!("expected XY") };
    assert_eq!(re_semn.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd });
    assert_eq!(re_semn.x_cells[0][0].active_number(), Some(10.0));
    assert!((re_semn.x_cells[0][1].active_number().unwrap() - 4.0).abs() < 1e-12);

    let TableArchetype::Xy(re_sem) = &re.document.data_sheets[2].archetype else { panic!("expected XY") };
    assert_eq!(re_sem.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single });
    assert_eq!(re_sem.x_cells[0][0].active_number(), Some(10.0));

    let TableArchetype::Xy(re_months) = &re.document.data_sheets[3].archetype else { panic!("expected XY") };
    assert_eq!(re_months.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single });
    assert_eq!(re_months.x_title, "Follow-up (months)");
    assert_eq!(re_months.x_cells[0][0].active_number(), Some(1.0));
    assert_eq!(re_months.x_cells[1][0].active_number(), Some(3.0));
}

#[test]
fn prism_frozen_posttest_truncation_series_x_and_info_code_import_fidelity() {
    use curvebook_doc::{AnalysisSpec, ConstantValue, DescriptiveSpec, ResultCell, ResultSheet};
    use curvebook_format_archive::{CachedAnalysisReference, CachedPairwiseRef, compare_recomputed_against_reference};

    // CB-1763 (frozen analysis), CB-1764 (unmapped post-test with cached pairwise),
    // CB-1765 (truncated result tab cols), CB-1766 (series X in result view),
    // CB-1768 (leading-zero/long-digit info constants), CB-1762 (unknown timeSpan unit on import).
    let mut zw = ZipWriter::new();
    zw.add_file(
        "document.json",
        serde_json::to_vec(&json!({
            "formatVersion": "1",
            "sheets": {
                "data": ["d1"],
                "info": ["i1"],
                "analyses": ["a-frozen", "a-post", "a-wide", "a-series"],
                "graphs": [],
                "layouts": []
            },
            "sheetAttributesMap": {
                "a-frozen": { "title": { "string": "Frozen ANOVA" }, "isFrozen": true }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    // Data sheet with unknown timeSpan unit ("Years") -> CB-1762 keeps raw H:MM:SS text.
    zw.add_file(
        "data/sheets/d1/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "d1",
            "title": { "string": "Data 1" },
            "table": { "uid": "t1", "format": "xy", "dataFormat": "y_single", "xDataSet": "x1", "dataSets": ["y1", "y2", "y3"] }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sets/x1.json",
        serde_json::to_vec(&json!({
            "uid": "x1",
            "format": "timeSpan",
            "dateTimeConversion": { "units": "Years" },
            "replicates": [{ "valueType": "timespan" }]
        }))
        .unwrap(),
    )
    .unwrap();
    for (uid, title) in [("y1", "A"), ("y2", "B"), ("y3", "C")] {
        zw.add_file(
            &format!("data/sets/{uid}.json"),
            serde_json::to_vec(&json!({ "uid": uid, "title": { "string": title }, "replicates": [{ "valueType": "real" }] })).unwrap(),
        )
        .unwrap();
    }
    zw.add_file("data/tables/t1/data.csv", b"1:30:00,10,20,30\n2:00:00,11,21,31\n".to_vec()).unwrap();

    // Info sheet (CB-1768): preserve leading zeros, leading '+', and >15-digit IDs as text.
    zw.add_file(
        "info/i1/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "i1",
            "title": { "string": "Info 1" },
            "constants": [
                { "name": "Batch", "value": "00451" },
                { "name": "Code", "value": "+42" },
                { "name": "Barcode", "value": "12345678901234567890" },
                { "name": "Temp", "value": "37.5" }
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    // CB-1763: Frozen analysis must stay ImportedReadOnly + frozen = true.
    zw.add_file(
        "analyses/a-frozen/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "a-frozen",
            "analysisClass": "COLUMN_STATISTICS",
            "title": { "string": "Frozen Stats" },
            "inputDataSets": ["y1"]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("analyses/a-frozen/results.json", serde_json::to_vec(&json!({ "content": {} })).unwrap()).unwrap();

    // CB-1764: ONE_WAY_ANOVA with NO_TEST postTests yet cached pairwise comparisons must not promote live.
    zw.add_file(
        "analyses/a-post/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "a-post",
            "analysisClass": "ONE_WAY_ANOVA",
            "title": { "string": "PostTest ANOVA" },
            "inputDataSets": ["y1", "y2", "y3"]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "analyses/a-post/parameters.json",
        serde_json::to_vec(&json!({
            "content": { "postTests": { "type": "ALL_VS_ALL", "pairwiseTests": "NO_TEST" } }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "analyses/a-post/results.json",
        serde_json::to_vec(&json!({
            "content": {
                "multipleComparisons": [
                    { "comparison": "A vs. B", "meanDiff": -10.0, "pValue": 0.01 }
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // CB-1765: Wide result tab (260 columns > MAX_RESULT_TAB_COLS=256) warns and adds footnote.
    zw.add_file(
        "analyses/a-wide/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "a-wide",
            "analysisClass": "UNKNOWN_ANALYSIS_X",
            "title": { "string": "Wide Results" },
            "resultSheets": ["rs-wide"]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("analyses/a-wide/result_sheets/rs-wide.json", serde_json::to_vec(&json!({ "uid": "rs-wide", "dataSheet": "v-wide" })).unwrap())
        .unwrap();
    zw.add_file(
        "data/sheets/v-wide/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "v-wide",
            "flags": ["ANALYSIS_VIEW"],
            "table": { "uid": "tv-wide", "format": "view", "dataSets": [] }
        }))
        .unwrap(),
    )
    .unwrap();
    let wide_row = (0..260).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    zw.add_file("data/tables/tv-wide/data.csv", format!("{wide_row}\n").into_bytes()).unwrap();

    // CB-1766: Series X dataset in analysis result view synthesizes X column values.
    zw.add_file(
        "analyses/a-series/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "a-series",
            "analysisClass": "UNKNOWN_ANALYSIS_Y",
            "title": { "string": "Series Curve" },
            "resultSheets": ["rs-ser"]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("analyses/a-series/result_sheets/rs-ser.json", serde_json::to_vec(&json!({ "uid": "rs-ser", "dataSheet": "v-ser" })).unwrap())
        .unwrap();
    zw.add_file(
        "data/sheets/v-ser/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "v-ser",
            "flags": ["ANALYSIS_VIEW"],
            "table": { "uid": "tv-ser", "format": "view", "xDataSet": "xs", "dataSets": ["ys"] }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sets/xs.json",
        serde_json::to_vec(&json!({
            "uid": "xs",
            "format": "series",
            "title": { "string": "Dose" },
            "replicates": [{ "startValue": 0.0, "interval": 0.5 }]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("data/sets/ys.json", serde_json::to_vec(&json!({ "uid": "ys", "title": { "string": "Fit" }, "replicates": [{}] })).unwrap()).unwrap();
    zw.add_file("data/tables/tv-ser/data.csv", b"10\n20\n30\n".to_vec()).unwrap();

    let rep = import_prism_bytes(&zw.finish().unwrap()).unwrap();

    // CB-1762 import check: unknown timeSpan unit keeps H:MM:SS text.
    let TableArchetype::Xy(xy) = &rep.document.data_sheets[0].archetype else { panic!("expected XY") };
    assert_eq!(xy.x_cells[0][0], Cell::text("1:30:00"));

    // CB-1768 check: identifier-like info constants stay Text.
    let info = &rep.document.info_sheets[0];
    assert_eq!(info.constants.iter().find(|c| c.name == "Batch").map(|c| &c.value), Some(&ConstantValue::Text(String::from("00451"))));
    assert_eq!(info.constants.iter().find(|c| c.name == "Code").map(|c| &c.value), Some(&ConstantValue::Text(String::from("+42"))));
    assert_eq!(
        info.constants.iter().find(|c| c.name == "Barcode").map(|c| &c.value),
        Some(&ConstantValue::Text(String::from("12345678901234567890")))
    );
    assert_eq!(info.constants.iter().find(|c| c.name == "Temp").map(|c| &c.value), Some(&ConstantValue::Number(37.5)));

    // CB-1763 check: frozen analysis stayed snapshot with frozen = true.
    let frozen_rs = rep.document.result_sheets.iter().find(|r| r.title().contains("Frozen")).expect("frozen result sheet");
    assert!(frozen_rs.is_imported());
    assert!(frozen_rs.frozen);

    // CB-1764 check: post-test mismatch stayed snapshot, and crosswalk directly reports missing recomputed pairwise.
    let post_rs = rep.document.result_sheets.iter().find(|r| r.title() == "PostTest ANOVA").expect("post-test result sheet");
    assert!(post_rs.is_imported());
    let empty_recomputed =
        ResultSheet::new(AnalysisSpec::new("r-cmp", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    let ref_pw = CachedAnalysisReference {
        scalars: Vec::new(),
        pairwise: vec![CachedPairwiseRef { col_a: 0, col_b: 1, p_or_q: None, means_diff: Some(-10.0), p_abs_tol: None }],
        negate_inhibitor_4pl_hill_slope: false,
    };
    let cmp = compare_recomputed_against_reference(&empty_recomputed, &ref_pw, 1e-4, 1e-6);
    assert!(cmp.disagreements.iter().any(|d| d.key == "Pairwise comparisons"), "disagreements={:?}", cmp.disagreements);

    // CB-1765 check: wide result tab warns and records truncation footnote.
    let wide_rs = rep.document.result_sheets.iter().find(|r| r.title() == "Wide Results").expect("wide result sheet");
    assert!(wide_rs.tabs[0].footnotes.iter().any(|f| f.contains("256 of 260 columns")), "footnotes={:?}", wide_rs.tabs[0].footnotes);
    assert!(rep.warnings.iter().any(|w| w.message.contains("256 of 260 columns")), "warnings={:?}", rep.warnings);

    // CB-1766 check: series X synthesized as column 0.
    let ser_rs = rep.document.result_sheets.iter().find(|r| r.title() == "Series Curve").expect("series result sheet");
    assert_eq!(ser_rs.tabs[0].column_headers, vec!["Dose", "Fit"]);
    assert_eq!(ser_rs.tabs[0].rows.len(), 3);
    assert!(matches!(ser_rs.tabs[0].rows[0][0], ResultCell::Number { value, .. } if (value - 0.0).abs() < 1e-12));
    assert!(matches!(ser_rs.tabs[0].rows[1][0], ResultCell::Number { value, .. } if (value - 0.5).abs() < 1e-12));
    assert!(matches!(ser_rs.tabs[0].rows[2][0], ResultCell::Number { value, .. } if (value - 1.0).abs() < 1e-12));
    assert!(matches!(ser_rs.tabs[0].rows[2][1], ResultCell::Number { value, .. } if (value - 30.0).abs() < 1e-12));
}

fn build_format_metadata_roundtrip_doc() -> ProjectDocument {
    use curvebook_doc::{
        CellAlignmentRange, CellHorizontalAlignment, CellRowRange, ColumnDesignHint, ColumnTable, ConstantValue, GroupedTable, InfoConstant,
        InfoSheet, NestedTable, TableColumnTarget, TableFormatMetadata,
    };

    let mut doc = ProjectDocument::new("Format Metadata Roundtrip").unwrap();

    let mut xy = XyTable::new(SubcolumnMode::MeanLowHigh, 2, 4).unwrap();
    xy.row_titles = vec!["R0".into(), "R1".into(), "R2".into(), "R3".into()];
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r] = vec![
            if r == 1 { Cell::excluded_number(10.0 * (r + 1) as f64) } else { Cell::number(10.0 * (r + 1) as f64) },
            Cell::number(1.0),
            Cell::number(2.0),
        ];
        xy.data_sets[1].cells[r] = vec![Cell::number(100.0), Cell::number(5.0), Cell::number(7.0)];
    }
    let mut xy_fm = TableFormatMetadata {
        x_scientific: true,
        scientific_columns: vec![1],
        subcolumn_title_type: Some(String::from("custom_replicates")),
        ..TableFormatMetadata::default()
    };
    xy_fm.scientific_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 1, 2));
    xy_fm.section_title_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 1, 1));
    xy_fm.scientific_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 2 }, 0, 1));
    xy_fm.section_title_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 1 }, 2, 3));
    xy_fm.section_title_ranges.push(CellRowRange::new(TableColumnTarget::RowTitles, 0, 0));
    xy_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::RowTitles, 0, 1, CellHorizontalAlignment::Right));
    xy_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::X { subcol: 0 }, 0, 3, CellHorizontalAlignment::Center));
    xy_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::Data { col: 0, subcol: 1 }, 0, 2, CellHorizontalAlignment::Left));
    xy_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::Data { col: 0, subcol: 2 }, 1, 3, CellHorizontalAlignment::Decimal));
    let mut xy_ds = DataSheet::new("d-xy", "XY Meta", TableArchetype::Xy(xy)).unwrap();
    xy_ds.format_metadata = Some(xy_fm);
    doc.add_data_sheet(xy_ds).unwrap();

    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::UpperLowerLimits, 1, 3).unwrap();
    for r in 0..3 {
        col.data_sets[0].cells[r] = vec![Cell::number(50.0), Cell::number(40.0), Cell::number(65.0)];
    }
    let mut col_fm = TableFormatMetadata::default();
    col_fm.scientific_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 2 }, 0, 1));
    col_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::Data { col: 0, subcol: 1 }, 0, 2, CellHorizontalAlignment::Center));
    col_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::Data { col: 0, subcol: 2 }, 1, 2, CellHorizontalAlignment::Right));
    let mut col_ds = DataSheet::new("d-col", "Col Limits", TableArchetype::Column(col)).unwrap();
    col_ds.format_metadata = Some(col_fm);
    doc.add_data_sheet(col_ds).unwrap();

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).unwrap();
    for r in 0..3 {
        grp.data_sets[0].cells[r] = vec![Cell::number(1.0), Cell::number(2.0)];
        grp.data_sets[1].cells[r] = vec![Cell::number(3.0), Cell::number(4.0)];
    }
    let mut grp_fm =
        TableFormatMetadata { scientific_columns: vec![0], subcolumn_title_type: Some(String::from("letters")), ..TableFormatMetadata::default() };
    grp_fm.section_title_ranges.push(CellRowRange::new(TableColumnTarget::RowTitles, 0, 0));
    grp_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::RowTitles, 1, 2, CellHorizontalAlignment::Left));
    let mut grp_ds = DataSheet::new("d-grp", "Grouped Meta", TableArchetype::Grouped(grp)).unwrap();
    grp_ds.format_metadata = Some(grp_fm);
    doc.add_data_sheet(grp_ds).unwrap();

    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    mv.variables[0].title = String::from("Conc");
    mv.variables[0].lock_role(VariableRole::Continuous);
    mv.variables[0].cells = vec![Cell::number(1.0), Cell::excluded_number(2.0), Cell::number(3.0), Cell::number(4.0)].into();
    mv.variables[1].title = String::from("Group");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[1].cells = vec![Cell::text("Ctrl"), Cell::excluded_text("Drug"), Cell::number(5.0), Cell::text("High")].into();
    let mut mv_fm = TableFormatMetadata { scientific_columns: vec![0], ..TableFormatMetadata::default() };
    mv_fm.scientific_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 1, subcol: 0 }, 2, 2));
    mv_fm.section_title_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 1, 1));
    mv_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 0, 3, CellHorizontalAlignment::Decimal));
    let mut mv_ds = DataSheet::new("d-mv", "MV Meta", TableArchetype::MultipleVariables(mv)).unwrap();
    mv_ds.format_metadata = Some(mv_fm);
    doc.add_data_sheet(mv_ds).unwrap();

    let mut nest = NestedTable::new(1, 2, 3).unwrap();
    for r in 0..3 {
        nest.groups[0].cells[r] = vec![Cell::number(10.0), Cell::number(11.0)];
    }
    let mut nest_fm = TableFormatMetadata { scientific_columns: vec![0], ..TableFormatMetadata::default() };
    nest_fm.section_title_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 1 }, 0, 0));
    nest_fm.cell_alignments.push(CellAlignmentRange::new(TableColumnTarget::Data { col: 0, subcol: 1 }, 0, 2, CellHorizontalAlignment::Right));
    let mut nest_ds = DataSheet::new("d-nest", "Nested Meta", TableArchetype::Nested(nest)).unwrap();
    nest_ds.format_metadata = Some(nest_fm);
    doc.add_data_sheet(nest_ds).unwrap();

    let mut info = InfoSheet::new_preseeded("info-1", "Protocol").unwrap();
    info.constants.clear();
    info.constants.push(InfoConstant::new("Reagent", ConstantValue::Text(String::from("<b>10</b><sup>-6</sup> M H<sub>2</sub>O")), None).unwrap());
    info.constants.push(InfoConstant::new("Plain", ConstantValue::Text(String::from("PBS buffer")), None).unwrap());
    info.constants.push(InfoConstant::new("Temp", ConstantValue::Number(37.5), None).unwrap());
    info.constants.push(InfoConstant::new("Run Date", ConstantValue::Date(String::from("2026-05-01")), None).unwrap());
    doc.add_info_sheet(info).unwrap();

    doc
}

fn assert_format_metadata_roundtrip_tables(re: &ProjectDocument) {
    use curvebook_doc::{CellHorizontalAlignment, TableColumnTarget};

    let re_xy_fm = re.data_sheets[0].format_metadata.as_ref().expect("XY format_metadata");
    assert!(re_xy_fm.x_scientific);
    assert_eq!(re_xy_fm.scientific_columns, vec![1]);
    assert_eq!(re_xy_fm.subcolumn_title_type.as_deref(), Some("custom_replicates"));
    assert!(re_xy_fm.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 0 }, 1));
    assert!(re_xy_fm.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 0 }, 2));
    assert!(re_xy_fm.is_section_title(TableColumnTarget::Data { col: 0, subcol: 0 }, 1));
    assert!(re_xy_fm.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 2 }, 0));
    assert!(re_xy_fm.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 2 }, 1));
    assert!(!re_xy_fm.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 1 }, 0));
    assert!(re_xy_fm.is_section_title(TableColumnTarget::Data { col: 0, subcol: 1 }, 2));
    assert!(re_xy_fm.is_section_title(TableColumnTarget::Data { col: 0, subcol: 1 }, 3));
    assert!(re_xy_fm.is_section_title(TableColumnTarget::RowTitles, 0));
    assert_eq!(re_xy_fm.cell_alignment(TableColumnTarget::RowTitles, 1), Some(CellHorizontalAlignment::Right));
    assert_eq!(re_xy_fm.cell_alignment(TableColumnTarget::X { subcol: 0 }, 3), Some(CellHorizontalAlignment::Center));
    assert_eq!(re_xy_fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 1 }, 2), Some(CellHorizontalAlignment::Left));
    assert_eq!(re_xy_fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 2 }, 3), Some(CellHorizontalAlignment::Decimal));
    let TableArchetype::Xy(ref re_xy) = re.data_sheets[0].archetype else { panic!("expected XY") };
    assert!(re_xy.data_sets[0].cells[1][0].excluded);

    let re_col_fm = re.data_sheets[1].format_metadata.as_ref().expect("Col format_metadata");
    assert!(re_col_fm.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 2 }, 1));
    assert_eq!(re_col_fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 1 }, 0), Some(CellHorizontalAlignment::Center));
    assert_eq!(re_col_fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 2 }, 2), Some(CellHorizontalAlignment::Right));

    let re_grp_fm = re.data_sheets[2].format_metadata.as_ref().expect("Grouped format_metadata");
    assert_eq!(re_grp_fm.scientific_columns, vec![0]);
    assert_eq!(re_grp_fm.subcolumn_title_type.as_deref(), Some("letters"));
    assert!(re_grp_fm.is_section_title(TableColumnTarget::RowTitles, 0));
    assert_eq!(re_grp_fm.cell_alignment(TableColumnTarget::RowTitles, 2), Some(CellHorizontalAlignment::Left));
}

fn assert_format_metadata_roundtrip_mv_nested_and_info(re: &ProjectDocument) {
    use curvebook_doc::{CellHorizontalAlignment, ConstantValue, TableColumnTarget};

    let re_mv_ds = &re.data_sheets[3];
    let TableArchetype::MultipleVariables(ref re_mv) = re_mv_ds.archetype else { panic!("expected MV") };
    assert_eq!(re_mv.variables[0].cells[1], Cell::excluded_number(2.0));
    assert_eq!(re_mv.variables[1].cells[0], Cell::text("Ctrl"));
    assert_eq!(re_mv.variables[1].cells[1], Cell::excluded_text("Drug"));
    assert_eq!(re_mv.variables[1].cells[2], Cell::number(5.0));
    assert_eq!(re_mv.variables[1].cells[3], Cell::text("High"));
    let re_mv_fm = re_mv_ds.format_metadata.as_ref().expect("MV format_metadata");
    assert_eq!(re_mv_fm.scientific_columns, vec![0]);
    assert!(re_mv_fm.is_section_title(TableColumnTarget::Data { col: 0, subcol: 0 }, 1));
    assert!(re_mv_fm.is_cell_scientific(TableColumnTarget::Data { col: 1, subcol: 0 }, 2));
    assert_eq!(re_mv_fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 0 }, 2), Some(CellHorizontalAlignment::Decimal));

    let re_nest_fm = re.data_sheets[4].format_metadata.as_ref().expect("Nested format_metadata");
    assert_eq!(re_nest_fm.scientific_columns, vec![0]);
    assert!(re_nest_fm.is_section_title(TableColumnTarget::Data { col: 0, subcol: 1 }, 0));
    assert_eq!(re_nest_fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 1 }, 2), Some(CellHorizontalAlignment::Right));

    let re_info = &re.info_sheets[0];
    assert_eq!(
        re_info.get_constant("Reagent").map(|c| &c.value),
        Some(&ConstantValue::Text(String::from("<b>10</b><sup>-6</sup> M H<sub>2</sub>O")))
    );
    assert_eq!(re_info.get_constant("Plain").map(|c| &c.value), Some(&ConstantValue::Text(String::from("PBS buffer"))));
    assert_eq!(re_info.get_constant("Temp").map(|c| &c.value), Some(&ConstantValue::Number(37.5)));
    assert_eq!(re_info.get_constant("Run Date").map(|c| &c.value), Some(&ConstantValue::Date(String::from("2026-05-01"))));
}

#[test]
fn prism_export_roundtrips_table_format_metadata_alignments_subcol_type_and_rich_info_constants() {
    let doc = build_format_metadata_roundtrip_doc();

    // Determinism check: two exports produce identical bytes.
    let exp1 = export_prism_bytes(&doc).unwrap();
    let exp2 = export_prism_bytes(&doc).unwrap();
    assert_eq!(exp1.bytes, exp2.bytes, "export_prism_bytes must be byte-for-byte deterministic");

    // Verify info sheet JSON encodes rich text as object and plain/number/date as strings.
    let zip = ZipArchive::from_bytes(&exp1.bytes).unwrap();
    let doc_json: serde_json::Value = serde_json::from_slice(zip.get("document.json").unwrap()).unwrap();
    let info_uid = doc_json["sheets"]["info"][0].as_str().unwrap();
    let info_json: serde_json::Value = serde_json::from_slice(zip.get(&format!("info/{info_uid}/sheet.json")).unwrap()).unwrap();
    let consts = info_json["constants"].as_array().unwrap();
    assert!(consts[0]["value"].is_object(), "rich-text constant must serialize as rich-text object: {:?}", consts[0]);
    assert!(consts[1]["value"].is_string(), "plain text constant must serialize as plain JSON string: {:?}", consts[1]);
    assert!(consts[2]["value"].is_string(), "numeric constant must serialize as plain JSON string: {:?}", consts[2]);
    assert!(consts[3]["value"].is_string(), "date constant must serialize as plain JSON string: {:?}", consts[3]);

    // Verify merged single cellAttributes entry on XY row 1 carrying EXCLUDED + SCI_NOTATION + SECTION_TITLE.
    let xy_uid = doc_json["sheets"]["data"][0].as_str().unwrap();
    let xy_sheet_json: serde_json::Value = serde_json::from_slice(zip.get(&format!("data/sheets/{xy_uid}/sheet.json")).unwrap()).unwrap();
    assert_eq!(xy_sheet_json["subColumnTitleType"], "custom_replicates");
    let xy_y0_uid = xy_sheet_json["table"]["dataSets"][0].as_str().unwrap();
    let xy_y0_json: serde_json::Value = serde_json::from_slice(zip.get(&format!("data/sets/{xy_y0_uid}.json")).unwrap()).unwrap();
    let y0_attrs = xy_y0_json["replicates"][0]["cellAttributes"].as_array().unwrap();
    assert_eq!(
        y0_attrs,
        &vec![
            json!({ "rows": "1", "attributes": ["EXCLUDED", "SCI_NOTATION", "SECTION_TITLE"] }),
            json!({ "rows": "2", "attributes": ["SCI_NOTATION"] }),
        ]
    );

    // Re-import and assert full fidelity across all 5 tables + info sheet with zero warnings.
    let re = import_prism_bytes(&exp1.bytes).unwrap();
    assert!(re.warnings.is_empty(), "clean data-only `.prism` round-trip should emit zero warnings: {:?}", re.warnings);
    assert_format_metadata_roundtrip_tables(&re.document);
    assert_format_metadata_roundtrip_mv_nested_and_info(&re.document);
}

#[test]
fn prism_skipped_graph_and_layout_warnings_use_plain_language_and_ignore_benign_content_json() {
    let mut zw = ZipWriter::new();
    zw.add_file(
        "document.json",
        serde_json::to_vec(&json!({
            "formatVersion": "1-0-0",
            "sheets": { "data": ["d1"], "graphs": ["g-skip"], "layouts": ["l-skip"] },
            "sheetAttributesMap": {
                "d1": { "title": "Table 1" },
                "g-skip": { "title": "Dose Plot" },
                "l-skip": { "title": "Main Figure" }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sheets/d1/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "d1",
            "title": "Table 1",
            "table": { "uid": "t1", "format": "column", "dataFormat": "y_single", "dataSets": ["ds1"] }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("data/sets/ds1.json", serde_json::to_vec(&json!({ "uid": "ds1", "replicates": [{ "valueType": "real" }] })).unwrap()).unwrap();
    zw.add_file("data/tables/t1/data.csv", b"1\n2\n".to_vec()).unwrap();
    zw.add_file("data/tables/t1/content.json", serde_json::to_vec(&json!({ "numberOfColumns": 1, "numberOfRows": 2, "version": 1 })).unwrap())
        .unwrap();
    zw.add_file("graphs/g-skip/sheet.json", serde_json::to_vec(&json!({ "uid": "g-skip", "title": "Dose Plot" })).unwrap()).unwrap();
    zw.add_file("graphs/g-skip/data.bin", b"PCFFGRA4".to_vec()).unwrap();
    zw.add_file("layouts/l-skip/sheet.json", serde_json::to_vec(&json!({ "uid": "l-skip", "title": "Main Figure" })).unwrap()).unwrap();
    zw.add_file("layouts/l-skip/data.bin", b"PCFFGRA4".to_vec()).unwrap();

    let rep = import_prism_bytes(&zw.finish().unwrap()).unwrap();
    let g_warn = rep.warnings.iter().find(|w| w.source == "graphs/g-skip").expect("graph warning");
    assert!(g_warn.message.contains("proprietary graph was skipped"), "got: {}", g_warn.message);
    assert!(g_warn.message.contains("proprietary binary format"), "got: {}", g_warn.message);
    assert!(!g_warn.message.contains("opaque binary"), "got: {}", g_warn.message);

    let l_warn = rep.warnings.iter().find(|w| w.source == "layouts/l-skip").expect("layout warning");
    assert!(l_warn.message.contains("proprietary layout was skipped"), "got: {}", l_warn.message);
    assert!(l_warn.message.contains("proprietary binary format"), "got: {}", l_warn.message);
    assert!(!l_warn.message.contains("opaque binary"), "got: {}", l_warn.message);

    // Only the 2 unread data.bin files should be counted (not benign data/tables/t1/content.json).
    let unread = rep.warnings.iter().find(|w| w.source == "archive/opaque/auxiliary").expect("unread warning");
    assert!(unread.message.contains("skipped 2 unread"), "expected 2 unread data.bin entries only, got: {}", unread.message);
}

#[test]
fn prism_mv_formula_column_values_storage_data_warns_only_when_csv_column_is_empty() {
    use curvebook_format_core::error::ImportWarningKind;

    let mut zw = ZipWriter::new();
    zw.add_file(
        "document.json",
        serde_json::to_vec(&json!({
            "formatVersion": "1-6-0",
            "sheets": { "data": ["mv-1"] },
            "sheetAttributesMap": { "mv-1": { "title": "Derived Cohort" } }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sheets/mv-1/sheet.json",
        serde_json::to_vec(&json!({
            "uid": "mv-1",
            "title": "Derived Cohort",
            "table": {
                "uid": "t-mv",
                "format": "multivariable",
                "dataFormat": "y_single",
                "dataSets": ["ds-raw", "ds-empty-formula", "ds-cached-formula"]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sets/ds-raw.json",
        serde_json::to_vec(&json!({
            "@class": "VariableDataSet",
            "uid": "ds-raw",
            "title": "Input",
            "currentType": "continuous",
            "replicates": [{ "valueType": "real" }]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sets/ds-empty-formula.json",
        serde_json::to_vec(&json!({
            "@class": "VariableDataSet",
            "uid": "ds-empty-formula",
            "title": "LogRatio",
            "currentType": "continuous",
            "valuesStorageData": { "formula": "log(Input)" },
            "replicates": [{ "valueType": "real" }]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file(
        "data/sets/ds-cached-formula.json",
        serde_json::to_vec(&json!({
            "@class": "VariableDataSet",
            "uid": "ds-cached-formula",
            "title": "CachedDouble",
            "currentType": "continuous",
            "valuesStorageData": { "formula": "2 * Input" },
            "replicates": [{ "valueType": "real" }]
        }))
        .unwrap(),
    )
    .unwrap();
    zw.add_file("data/tables/t-mv/data.csv", b"10,,20\n25,,50\n".to_vec()).unwrap();

    let rep = import_prism_bytes(&zw.finish().unwrap()).unwrap();
    let formula_warns: Vec<_> =
        rep.warnings.iter().filter(|w| w.kind == ImportWarningKind::UnsupportedChunk && w.message.contains("formula column")).collect();
    assert_eq!(formula_warns.len(), 1, "expected exactly 1 unstored formula column warning, got: {:?}", rep.warnings);
    assert!(formula_warns[0].message.contains("LogRatio"), "warning should name empty formula column: {}", formula_warns[0].message);
    assert!(formula_warns[0].message.contains("imported empty"), "got: {}", formula_warns[0].message);
    assert!(!rep.warnings.iter().any(|w| w.message.contains("CachedDouble")), "cached formula column must not warn: {:?}", rep.warnings);
}

/// Export one column of summary rows and return the re-imported rows and the export warnings.
fn export_summary_rows(mode: SubcolumnMode, rows: &[[Cell; 3]]) -> (Vec<Vec<CellValue>>, Vec<String>) {
    use curvebook_doc::{ColumnDesignHint, ColumnTable};
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, mode, 1, rows.len()).unwrap();
    col.data_sets[0].title = String::from("Dose");
    for (r, row) in rows.iter().enumerate() {
        col.data_sets[0].cells[r] = row.to_vec();
    }
    let mut doc = ProjectDocument::new("Summary").unwrap();
    doc.add_data_sheet(DataSheet::new("s", "S", TableArchetype::Column(col)).unwrap()).unwrap();
    let exported = export_prism_bytes(&doc).unwrap();
    let re = import_prism_bytes(&exported.bytes).unwrap();
    let sets = match &re.document.data_sheets[0].archetype {
        TableArchetype::Column(t) => &t.data_sets,
        TableArchetype::Grouped(t) => &t.data_sets,
        _ => panic!("expected Column or Grouped"),
    };
    let cells = (0..rows.len()).map(|r| sets[0].cells[r].iter().map(|c| c.value.clone()).collect()).collect();
    (cells, exported.warnings.iter().map(|w| w.message.clone()).collect())
}

#[test]
fn text_limits_and_text_centers_are_counted_when_limits_become_offsets() {
    use CellValue::{Empty, Number};
    let n = Cell::number;
    for mode in [SubcolumnMode::UpperLowerLimits, SubcolumnMode::MedianIqr] {
        let (cells, warnings) = export_summary_rows(
            mode,
            &[[n(10.0), n(8.0), n(13.0)], [n(10.0), Cell::text("ND"), Cell::text(">20")], [Cell::text("ND"), n(1.0), n(2.0)]],
        );
        assert_eq!(cells[0], vec![Number(10.0), Number(2.0), Number(3.0)]);
        assert_eq!(cells[1], vec![Number(10.0), Empty, Empty]);
        assert_eq!(cells[2], vec![CellValue::Text(String::from("ND")), Empty, Empty]);
        assert!(warnings.iter().any(|m| m.contains("`Dose`") && m.contains("2 limit cell(s) with text")), "{warnings:?}");
        assert!(warnings.iter().any(|m| m.contains("1 row(s)") && m.contains("no central value")), "{warnings:?}");
    }
}

#[test]
fn cv_percent_without_a_numeric_mean_is_never_written_as_sd() {
    use CellValue::{Empty, Number};
    let n = Cell::number;
    let (cells, warnings) = export_summary_rows(
        SubcolumnMode::MeanCvN,
        &[[n(200.0), n(10.0), n(3.0)], [Cell::empty(), n(12.5), n(3.0)], [Cell::text("ND"), n(15.0), n(3.0)], [n(200.0), Cell::text("ND"), n(3.0)]],
    );
    assert_eq!(cells[0], vec![Number(200.0), Number(20.0), Number(3.0)]);
    assert_eq!(cells[1], vec![Empty, Empty, Number(3.0)]);
    assert_eq!(cells[2], vec![CellValue::Text(String::from("ND")), Empty, Number(3.0)]);
    assert_eq!(cells[3], vec![Number(200.0), CellValue::Text(String::from("ND")), Number(3.0)]);
    assert!(warnings.iter().any(|m| m.contains("`Dose`") && m.contains("2 row(s)") && m.contains("%CV")), "{warnings:?}");
}

#[test]
fn x_errors_and_replicates_that_cannot_be_converted_are_counted() {
    let export = |mode: SubcolumnMode, rows: &[Vec<Cell>]| {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: mode }, SubcolumnMode::Single, 1, rows.len()).unwrap();
        for (r, row) in rows.iter().enumerate() {
            xy.x_cells[r] = row.clone();
        }
        let mut doc = ProjectDocument::new("Errors").unwrap();
        doc.add_data_sheet(DataSheet::new("x", "X", TableArchetype::Xy(xy)).unwrap()).unwrap();
        export_prism_bytes(&doc)
            .unwrap()
            .warnings
            .into_iter()
            .map(|w| w.message)
            .filter(|m| m.contains("X error value") || m.contains("X replicate(s)"))
            .collect::<Vec<_>>()
    };
    let n = Cell::number;
    let good = vec![n(10.0), n(2.0), n(4.0)];
    let messages = export(SubcolumnMode::MeanCvN, &[good.clone(), vec![Cell::empty(), n(5.0), n(4.0)]]);
    assert!(messages.len() == 1 && messages[0].contains("1 X error value(s)"), "{messages:?}");
    let messages = export(SubcolumnMode::MeanSemN, &[good.clone(), vec![n(10.0), n(2.0), Cell::empty()], vec![n(10.0), Cell::text("ND"), n(4.0)]]);
    assert!(messages.len() == 1 && messages[0].contains("2 X error value(s)"), "{messages:?}");
    let messages = export(SubcolumnMode::RawReplicates(3), &[good.clone(), vec![n(10.0), Cell::text("ND"), n(4.0)]]);
    assert!(messages.len() == 1 && messages[0].contains("1 X replicate(s) with text"), "{messages:?}");
    for mode in [SubcolumnMode::MeanCvN, SubcolumnMode::MeanSemN, SubcolumnMode::RawReplicates(3)] {
        assert!(export(mode, std::slice::from_ref(&good)).is_empty());
    }
}
