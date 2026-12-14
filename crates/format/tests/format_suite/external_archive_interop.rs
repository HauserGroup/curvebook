//! Comprehensive clean-room synthetic tests for full external `.prism` import (§5.1, §5.2, §5.3),
//! analysis translation & cached-vs-recomputed diagnostics, preview ingestion, and the experimental
//! `.prism` writer (§6.3).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AsymmetricCiTransformPolicy, Cell, CellValue, ColumnDesignHint, ColumnTable, ConstantValue, ContingencyTable,
    DataSetColumn, DataSheet, DescriptiveSpec, ErrorPropagationMode, GroupedTable, InfoConstant, InfoSheet, LayoutItem, MathTransformPreset,
    MultipleVariablesTable, MultiplicitySpec, NestedTable, PairwiseComparisonRecord, PartsOfWholeTable, ProjectDocument, ResultCell,
    ResultProvenance, ResultScalarEntry, ResultSheet, ResultStatus, SequenceProgression, SheetId, SubcolumnMode, SurvivalTable, TableArchetype,
    TableKind, TransformAnalysisSpec, XColumnMode, XyTable,
};
use curvebook_format::{
    ANALYSIS_MAPPINGS, AnalysisDesignKey, AnalysisVerificationStatus, CACHED_PAIRWISE_LINKS, CACHED_SCALAR_LINKS, CachedBound, CorpusDesignEvidence,
    DesignTail, ExternalDataSetPositions, FormatError, ImportWarningKind, MAX_IMPORT_WARNINGS, MIN_VERIFIED_DESIGN_AGREEMENT_DEN,
    MIN_VERIFIED_DESIGN_AGREEMENT_NUM, MIN_VERIFIED_DESIGN_ANALYSES, MIN_VERIFIED_DESIGN_SOURCES, VERIFIED_ANALYSIS_DESIGNS, ZipArchive,
    cached_values_for_link, check_control_in_selection, check_source_sheet_option_compatibility, compare_recomputed_against_cached_results,
    compare_recomputed_against_reference, compare_recomputed_transform_against_cached_table, count_analyzable_finite_cells, export_prism_bytes,
    extract_analysis_design_key, extract_cached_analysis_reference, find_analysis_mapping, find_verified_analysis_design, import_prism_bytes,
    load_cached_transform_table, resolve_selected_data_sets, translate_analysis_parameters, try_export_result_sheet_tidy_csv,
};
use curvebook_palette::Rgba8;
use serde_json::json;

use super::common::{
    ExternalArchiveZipBuilder, RawZipEntry, build_raw_zip, build_zip_entries, encode_rgba_png, prism_fdr_mc, prism_mc, prism_pairwise_result,
    prism_post_test_params, prism_stat_mc,
};

#[test]
fn external_archive_headerless_csv_row_titles_before_x_series_timespan_xerr_and_trailing_empty() {
    let zip = ExternalArchiveZipBuilder::new("Empirical Layout Study")
        .doc_meta("doc-1", "Document")
        .format_version("1-6-0")
        .sheet_attr("sh-rt-x", json!({ "title": "RowTitles Before X", "highlightColor": "#336699", "isFrozen": true }))
        .sheet_titles(&[("sh-series", "Series X Zero CSV Cols"), ("sh-time", "Elapsed Time XY"), ("sh-xerr", "Horizontal X Error")])
        .current_sheets(&["sh-series"])
        // 1. Row titles FIRST, then X, then 2 Y columns (with trailing empty Y col omitted on row 1).
        .data_sheet_custom(
            "sh-rt-x",
            json!({
                "uid": "sh-rt-x", "title": "Ignored Fallback", "flags": [],
                "table": {"uid": "tbl-rt-x", "format": "xy", "dataFormat": "y_single", "rowTitlesDataSet": "ds-rt", "xDataSet": "ds-x1", "xDataSetFormat": "y_single", "dataSets": ["ds-y1", "ds-y2"]}
            }),
            Some(("tbl-rt-x", b"Sample A,1.0,10.0,20.0\nSample B,2.0,15.0\n")),
        )
        // 2. `xDataSetFormat == "series"` occupies 0 columns in `data.csv`!
        .typed_sheet("sh-series", "tbl-series", "xy", "y_single", json!({"xDataSet": "ds-x-series", "xDataSetFormat": "series"}), &["ds-ys"], "100.0\n150.0\n200.0\n")
        // 3. `xDataSetFormat == "timeSpan"` (1 X col + units).
        .data_sheet_custom(
            "sh-time",
            json!({
                "uid": "sh-time", "title": "Elapsed Time XY", "dateTimeConversion": { "units": "Minutes" },
                "table": {"uid": "tbl-time", "format": "xy", "dataFormat": "y_single", "xDataSet": "ds-x-time", "xDataSetFormat": "timeSpan", "dataSets": ["ds-yt"]}
            }),
            Some(("tbl-time", b"0.5,0.12\n1.5,0.48\n")),
        )
        // 4. `xDataSetFormat == "y_errorBar"` (2 X cols: [X, X_err]).
        .typed_sheet("sh-xerr", "tbl-xerr", "xy", "y_single", json!({"xDataSet": "ds-x-err", "xDataSetFormat": "y_errorBar"}), &["ds-ye"], "5.0,0.2,40.0\n10.0,0.4,80.0\n")
        .str_dataset("ds-rt", "Sample")
        .dataset_json("ds-x1", json!({"title": "Dose", "replicates": [{"valueType": "real", "decimalsLength": 2}]}))
        .dataset_json("ds-y1", json!({"title": "Ctrl", "replicates": [{"valueType": "real", "decimalsLength": 3}]}))
        .dataset_json("ds-x-series", json!({"title": "Cycle", "format": "series", "replicates": [{"valueType": "real", "startValue": 10.0, "interval": 2.5}]}))
        .dataset_json("ds-x-time", json!({"title": "Time", "dateTimeConversion": {"units": "Hours"}, "replicates": [{"valueType": "timespan"}]}))
        .dataset("ds-x-err", "Conc", &["real", "real"])
        .real_datasets(&[("ds-y2", "Drug"), ("ds-ys", "Signal"), ("ds-yt", "OD"), ("ds-ye", "Resp")])
        .build();

    let report = import_prism_bytes(&zip).unwrap();
    let doc = &report.document;
    assert_eq!(doc.title.as_str(), "Empirical Layout Study");
    assert_eq!(doc.data_sheets.len(), 4);
    assert_eq!(doc.active_sheet_id, Some(SheetId::new("sh-series")));

    // Verify RowTitles-before-X + trailing empty padding + color + frozen + decimals.
    let s1 = doc.data_sheet(&SheetId::new("sh-rt-x")).unwrap();
    assert_eq!(s1.title.as_str(), "RowTitles Before X");
    assert!(s1.frozen);
    assert_eq!(s1.color_tag, Some(Rgba8::rgb(0x33, 0x66, 0x99)));
    let TableArchetype::Xy(xy1) = &s1.archetype else { panic!("expected Xy") };
    assert_eq!(
        (&xy1.row_titles, xy1.row_titles_expanded, xy1.x_title.as_str(), xy1.x_display_decimals),
        (&vec!["Sample A".into(), "Sample B".into()], true, "Dose", Some(2))
    );
    assert_eq!(xy1.x_value_at(0), Some(1.0));
    assert_eq!(xy1.x_value_at(1), Some(2.0));
    assert_eq!(xy1.data_sets[0].display_decimals, Some(3));
    assert_eq!(
        (
            xy1.data_sets[0].cell(0, 0).unwrap().value.clone(),
            xy1.data_sets[1].cell(0, 0).unwrap().value.clone(),
            xy1.data_sets[1].cell(1, 0).unwrap().value.clone()
        ),
        (CellValue::Number(10.0), CellValue::Number(20.0), CellValue::Empty)
    );

    // Verify Series X occupies 0 CSV columns and synthesizes GeneratedSequence!
    let TableArchetype::Xy(xy2) = &doc.data_sheet(&SheetId::new("sh-series")).unwrap().archetype else { panic!("expected Xy") };
    assert_eq!(xy2.x_mode, XColumnMode::GeneratedSequence { start: 10.0, step: 2.5, progression: SequenceProgression::Arithmetic });
    assert_eq!(xy2.x_value_at(0), Some(10.0));
    assert_eq!(xy2.x_value_at(1), Some(12.5));
    assert_eq!(xy2.x_value_at(2), Some(15.0));
    assert_eq!(
        (xy2.data_sets[0].cell(0, 0).unwrap().value.clone(), xy2.data_sets[0].cell(2, 0).unwrap().value.clone()),
        (CellValue::Number(100.0), CellValue::Number(200.0))
    );

    // Verify timeSpan X.
    let TableArchetype::Xy(xy3) = &doc.data_sheet(&SheetId::new("sh-time")).unwrap().archetype else { panic!("expected Xy") };
    assert_eq!(xy3.x_mode, XColumnMode::DateOrElapsedTime { unit_label: String::from("Hours") });
    assert_eq!(xy3.x_value_at(1), Some(1.5));

    // Verify y_errorBar X.
    let TableArchetype::Xy(xy4) = &doc.data_sheet(&SheetId::new("sh-xerr")).unwrap().archetype else { panic!("expected Xy") };
    assert_eq!(xy4.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd });
    assert_eq!(
        (&xy4.x_cells[0][0].value, &xy4.x_cells[0][1].value, &xy4.data_sets[0].cell(1, 0).unwrap().value),
        (&CellValue::Number(5.0), &CellValue::Number(0.2), &CellValue::Number(80.0))
    );
}

#[test]
fn external_archive_all_eight_archetypes_view_exclusion_exclusions_rich_text_and_info_links() {
    let rich_title = json!({
        "string": "Ca2+ Flux", "version": 1,
        "formatting": [
            { "range": "2~3", "attributes": { "baseline": "superscript" } },
            { "range": "5~8", "attributes": { "fontWeight": "bold" } }
        ]
    });
    let zip = ExternalArchiveZipBuilder::new("Eight Archetypes")
        .format_version("1-6-1")
        .sheet_titles(&[
            ("s-xy", "XY"), ("s-col", "Column"), ("s-grp", "Grouped"), ("s-surv", "Survival"),
            ("s-cont", "Contingency"), ("s-mv", "Multivar"), ("s-nest", "Nested"), ("s-pow", "Parts"),
            ("s-view", "Internal Analysis View"),
        ])
        .sheet_attr("info-1", json!({ "title": "Experiment Info", "highlightColor": "#AA5500" }))
        // 1. XY
        .xy_sheet("s-xy", "t-xy", "y_single", "dx-xy", &["dy-xy"], "1,10\n2,20\n")
        .dataset_json("dy-xy", json!({"title": rich_title, "replicates": [{"valueType": "real"}]}))
        // 2. Column with EXCLUDED via cellAttributes
        .column_sheet("s-col", "t-col", "y_single", &["dy-col"], "5.0\n999.0\n6.0\n")
        .dataset_json("dy-col", json!({"title": "Arm A", "replicates": [{"valueType": "real", "cellAttributes": [{"rows": "1", "attributes": ["EXCLUDED"]}]}]}))
        // 3. Grouped with `"replicate ranges"` + subcolumn titles
        .typed_sheet("s-grp", "t-grp", "grouped", "y_replicates", json!({"replicatesCount": 2, "rowTitlesDataSet": "rt-grp", "subcolumnTitlesDataSet": "st-grp"}), &["dy-grp"], "Day 1,10,12\nDay 2,20,22\n")
        .dataset_json("dy-grp", json!({"title": "Treated", "replicate ranges": [{"range": "0~1", "replicate": {"valueType": "real", "cellAttributes": [{"rows": "0", "attributes": ["EXCLUDED"]}]}}]}))
        .dataset_json("st-grp", json!({"@class": "SubColumnTitlesDataSet", "titles": [{"column": 0, "replicates": [{"replicate": 0, "name": "Rep A"}, {"replicate": 1, "name": "Rep B"}]}]}))
        // 4. Survival with CENSORED cellAttributes
        .typed_sheet("s-surv", "t-surv", "survival", "y_single", json!({"xDataSet": "dx-surv"}), &["dy-surv"], "5,1\n12,\n")
        .dataset_json("dy-surv", json!({"title": "Cohort A", "replicates": [{"valueType": "int", "cellAttributes": [{"rows": "1", "attributes": ["CENSORED"]}]}]}))
        // 5. Contingency
        .typed_sheet("s-cont", "t-cont", "contingency", "y_single", json!({"rowTitlesDataSet": "rt-cont"}), &["dy-c1", "dy-c2"], "Exposed,12,8\nControl,4,16\n")
        // 6. MultipleVariables
        .typed_sheet("s-mv", "t-mv", "multivariable", "y_single", json!({}), &["dy-mv1", "dy-mv2"], "WT,22.4\nKO,19.8\n")
        .dataset_json("dy-mv2", json!({"title": "Mass", "replicates": [{"valueType": "real", "decimalsLength": 1}]}))
        // 7. Nested
        .typed_sheet("s-nest", "t-nest", "nested", "y_replicates", json!({"replicatesCount": 2, "subcolumnTitlesDataSet": "st-nest"}), &["dy-nest"], "1.1,2.1\n1.3,2.3\n")
        .dataset("dy-nest", "Group A", &["real", "real"])
        .dataset_json("st-nest", json!({"@class": "SubColumnTitlesDataSet", "titles": [{"column": 0, "replicates": [{"replicate": 0, "name": "Mouse 1"}, {"replicate": 1, "name": "Mouse 2"}]}]}))
        // 8. PartsOfWhole
        .typed_sheet("s-pow", "t-pow", "parts_of_whole", "y_single", json!({"rowTitlesDataSet": "rt-pow"}), &["dy-pow"], "Alpha,30\nBeta,70\n")
        // 9. Analysis View — MUST NOT be imported as a DataSheet!
        .register_data_uid("s-view")
        .analysis_view("s-view", "t-view", None, ("dy-view", "Col"), "P value,0.001\n")
        .real_datasets(&[("dx-xy", "X"), ("dx-surv", "Days"), ("dy-pow", "Share")])
        .int_datasets(&[("dy-c1", "Yes"), ("dy-c2", "No")])
        .str_dataset("rt-grp", "Time")
        .str_dataset("rt-cont", "Outcome")
        .str_dataset("dy-mv1", "Strain")
        .str_dataset("rt-pow", "Slice")
        // Info sheet with ISO-8601 experimentDate, polymorphic rich-text notes & constants, and linkedDataSheetID
        .info_sheet(
            "info-1",
            json!({
                "uid": "info-1", "title": "Experiment Info", "experimentDate": "2026-11-26", "linkedDataSheetID": "s-xy",
                "notesText": { "string": "Protocol A", "version": 1, "formatting": [{ "range": "0~7", "attributes": { "fontWeight": "bold" } }] },
                "constants": [
                    { "name": { "string": "Conc", "version": 1, "formatting": [] }, "value": "25.5" },
                    { "name": "Reassay Date", "value": "2026-11-27" }
                ]
            }),
        )
        .build();

    let report = import_prism_bytes(&zip).unwrap();
    let doc = &report.document;
    // Exactly 8 data sheets: `s-view` was skipped!
    assert_eq!(doc.data_sheets.len(), 8);
    assert!(doc.data_sheet(&SheetId::new("s-view")).is_none());

    let kinds: Vec<TableKind> = doc.data_sheets.iter().map(|s| s.archetype.kind()).collect();
    assert_eq!(
        kinds,
        vec![
            TableKind::Xy,
            TableKind::Column,
            TableKind::Grouped,
            TableKind::Survival,
            TableKind::Contingency,
            TableKind::MultipleVariables,
            TableKind::Nested,
            TableKind::PartsOfWhole,
        ]
    );

    // Rich text title on XY dataset
    let TableArchetype::Xy(xy) = &doc.data_sheet(&SheetId::new("s-xy")).unwrap().archetype else { panic!() };
    assert_eq!(xy.data_sets[0].title, "Ca<sup>2+</sup> <b>Flux</b>");

    // Excluded mask on Column row 1
    let TableArchetype::Column(col) = &doc.data_sheet(&SheetId::new("s-col")).unwrap().archetype else { panic!() };
    assert!(!col.data_sets[0].cell(0, 0).unwrap().excluded);
    assert!(col.data_sets[0].cell(1, 0).unwrap().excluded);
    assert_eq!(col.data_sets[0].cell(1, 0).unwrap().value, CellValue::Number(999.0));

    // Grouped replicate ranges + subcolumn titles
    let TableArchetype::Grouped(grp) = &doc.data_sheet(&SheetId::new("s-grp")).unwrap().archetype else { panic!() };
    assert_eq!(grp.data_sets[0].subcolumn_titles, vec!["Rep A", "Rep B"]);
    assert!(grp.data_sets[0].cell(0, 0).unwrap().excluded);
    assert!(grp.data_sets[0].cell(0, 1).unwrap().excluded);
    assert!(!grp.data_sets[0].cell(1, 0).unwrap().excluded);

    // Survival censored cell populated with censored_code = 0
    let TableArchetype::Survival(surv) = &doc.data_sheet(&SheetId::new("s-surv")).unwrap().archetype else { panic!() };
    assert_eq!(
        (&surv.cohorts[0].cell(0, 0).unwrap().value, &surv.cohorts[0].cell(1, 0).unwrap().value),
        (&CellValue::Number(1.0), &CellValue::Number(0.0))
    );

    // Nested custom subcolumn titles
    let TableArchetype::Nested(nest) = &doc.data_sheet(&SheetId::new("s-nest")).unwrap().archetype else { panic!() };
    assert_eq!(nest.groups[0].subcolumn_titles, vec!["Mouse 1", "Mouse 2"]);

    // Info sheet ISO-8601 Date, rich notes, constants, color, and bidirectional link to `s-xy`
    assert_eq!(doc.info_sheets.len(), 1);
    let info = &doc.info_sheets[0];
    assert_eq!(
        (info.color_tag, info.notes_markdown.as_str(), &info.linked_data_sheets),
        (Some(Rgba8::rgb(0xAA, 0x55, 0x00)), "<b>Protocol</b> A", &vec![SheetId::new("s-xy")])
    );
    assert_eq!(doc.data_sheet(&SheetId::new("s-xy")).unwrap().info_sheet_id, Some(info.id.clone()));
    assert_eq!(info.constants[0].name, "Experiment Date");
    assert_eq!(
        (&info.constants[0].value, &info.constants[1].value, &info.constants[2].value),
        (&ConstantValue::Date(String::from("2026-11-26")), &ConstantValue::Number(25.5), &ConstantValue::Date(String::from("2026-11-27")))
    );
}

#[test]
fn external_archive_data_formats_cv_to_sd_high_low_offset_swap_and_unknown_rejection() {
    type FmtCase<'a> = (&'a str, &'a str, &'a str, &'a str, &'a [&'a str], Option<usize>, &'a str);
    let cases: &[FmtCase<'_>] = &[
        // y_high_low: `.prism` stores `[Y=10.0, +Err=4.0, -Err=2.0]` -> CurveBook `[Mean=10.0, -Err=2.0, +Err=4.0]`
        ("s-hl", "t-hl", "y_high_low", "dy-hl", &["real", "real", "real"], None, "1,10.0,4.0,2.0\n"),
        // y_plus_minus (2 CSV subcols -> duplicate symmetric error)
        ("s-pm2", "t-pm2", "y_plus_minus", "dy-pm2", &["real", "real"], None, "1,50.0,3.5\n"),
        // y_plus_minus (3 CSV subcols, corpus-observed -> swap `[Y, +Err, -Err]` -> `[Mean, -Err, +Err]`)
        ("s-pm3", "t-pm3", "y_plus_minus", "dy-pm3", &["real", "real", "real"], None, "1,20.0,5.0,1.5\n"),
        // y_cv_n -> MeanSdN (lossless SD)
        ("s-cvn", "t-cvn", "y_cv_n", "dy-cvn", &["real", "real", "int"], None, "1,100.0,8.0,5\n"),
        // y_sd -> MeanSd, y_se -> MeanSem, y_cv -> MeanSd
        ("s-sd", "t-sd", "y_sd", "dy-sd", &["real", "real"], None, "1,12.0,1.1\n"),
        ("s-se", "t-se", "y_se", "dy-se", &["real", "real"], None, "1,12.0,0.4\n"),
        ("s-cv", "t-cv", "y_cv", "dy-cv", &["real", "real"], None, "1,12.0,0.9\n"),
        // y_replicates with replicatesCount=0 -> skipped with MissingMetadata
        ("s-bad-rep", "t-bad-rep", "y_replicates", "dy-bad-rep", &[], Some(0), "1,5.0\n"),
        // Unknown dataFormat -> skipped with UnsupportedTableType (never plain CSV fallback)
        ("s-unknown", "t-unknown", "y_exotic_future", "dy-unk", &["real"], None, "1,99.0\n"),
    ];
    let mut b = ExternalArchiveZipBuilder::untitled().format_version("1-6-0").dataset("dx", "X", &["real"]);
    for &(uid, t_uid, fmt, ds, reps, rep_count, csv) in cases {
        let mut extra = json!({ "xDataSet": "dx" });
        if let Some(r) = rep_count {
            extra["replicatesCount"] = json!(r);
        }
        b = b.typed_sheet(uid, t_uid, "xy", fmt, extra, &[ds], csv).dataset(ds, ds, reps);
    }
    let zip = b.build();

    let report = import_prism_bytes(&zip).unwrap();
    let doc = &report.document;
    assert_eq!(doc.data_sheets.len(), 7);
    assert!(doc.data_sheet(&SheetId::new("s-bad-rep")).is_none() && doc.data_sheet(&SheetId::new("s-unknown")).is_none());
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "s-bad-rep"));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::UnsupportedTableType && w.source == "s-unknown"));

    let xy_of = |id: &str| match &doc.data_sheet(&SheetId::new(id)).unwrap().archetype {
        TableArchetype::Xy(xy) => xy,
        _ => panic!("expected XY for {id}"),
    };
    let row0 = |id: &str, cols: usize| -> Vec<CellValue> { (0..cols).map(|c| xy_of(id).data_sets[0].cell(0, c).unwrap().value.clone()).collect() };
    // Verify y_high_low swap, y_plus_minus 2-col duplication & 3-col swap, and summary mode mappings.
    assert_eq!(
        (xy_of("s-hl").y_subcolumn_mode, row0("s-hl", 3)),
        (SubcolumnMode::MeanLowHigh, vec![CellValue::Number(10.0), CellValue::Number(2.0), CellValue::Number(4.0)])
    );
    assert_eq!(
        (xy_of("s-pm2").y_subcolumn_mode, row0("s-pm2", 3)),
        (SubcolumnMode::MeanLowHigh, vec![CellValue::Number(50.0), CellValue::Number(3.5), CellValue::Number(3.5)])
    );
    assert_eq!(row0("s-pm3", 3), vec![CellValue::Number(20.0), CellValue::Number(1.5), CellValue::Number(5.0)]);
    assert_eq!(
        (xy_of("s-cvn").y_subcolumn_mode, xy_of("s-cvn").data_sets[0].cell(0, 1).unwrap().value.clone()),
        (SubcolumnMode::MeanSdN, CellValue::Number(8.0))
    );
    assert_eq!(
        (xy_of("s-sd").y_subcolumn_mode, xy_of("s-se").y_subcolumn_mode, xy_of("s-cv").y_subcolumn_mode),
        (SubcolumnMode::MeanSd, SubcolumnMode::MeanSem, SubcolumnMode::MeanSd)
    );
}

#[test]
fn external_archive_whole_segment_id_matching_prevents_prefix_collision_and_skips_ambiguous() {
    let zip = ExternalArchiveZipBuilder::untitled()
        .column_sheet("id1", "t1", "y_single", &["ds1"], "11\n")
        .column_sheet("id10", "t10", "y_single", &["ds10"], "1010\n")
        .real_datasets(&[("ds1", "Col1"), ("ds10", "Col10")])
        // Ambiguous sheet UID: two `sheet.json` files both have segment `id-ambig`
        .register_data_uid("id-ambig")
        .json_entry(
            "a/data/sheets/id-ambig/sheet.json",
            json!({"title": "DupA", "table": {"uid": "ta", "format": "column", "dataFormat": "y_single", "dataSets": ["ds1"]}}),
        )
        .json_entry(
            "b/data/sheets/id-ambig/sheet.json",
            json!({"title": "DupB", "table": {"uid": "tb", "format": "column", "dataFormat": "y_single", "dataSets": ["ds1"]}}),
        )
        // Missing dataset UID
        .column_sheet("id-missing-ds", "t-miss", "y_single", &["ds-does-not-exist"], "42\n")
        .build();

    let report = import_prism_bytes(&zip).unwrap();
    assert_eq!(report.document.data_sheets.len(), 2);
    let TableArchetype::Column(c1) = &report.document.data_sheet(&SheetId::new("id1")).unwrap().archetype else { panic!() };
    let TableArchetype::Column(c10) = &report.document.data_sheet(&SheetId::new("id10")).unwrap().archetype else { panic!() };
    assert_eq!(c1.data_sets[0].title.as_str(), "Col1");
    assert_eq!(c1.data_sets[0].cell(0, 0).unwrap().value, CellValue::Number(11.0));
    assert_eq!(c10.data_sets[0].title.as_str(), "Col10");
    assert_eq!(c10.data_sets[0].cell(0, 0).unwrap().value, CellValue::Number(1010.0));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "id-ambig"));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "ds-does-not-exist"));
}

#[test]
fn external_archive_analysis_mappings_translation_and_disagreement_diagnostics() {
    // 1. Verify all 11 corpus-observed mapping rows exist, have citations, and valid tolerances.
    assert_eq!(ANALYSIS_MAPPINGS.len(), 11);
    for row in ANALYSIS_MAPPINGS {
        assert!(!row.justification.trim().is_empty(), "{}", row.foreign_class);
        assert!(row.relative_tolerance > 0.0 && row.absolute_tolerance > 0.0, "{}", row.foreign_class);
        assert!(find_analysis_mapping(row.foreign_class).is_some());
    }
    // Every declared verified design must name a valid mapping class, satisfy the promotion bar,
    // carry a non-empty verification date & note, and have a unique canonical key.
    assert_eq!(VERIFIED_ANALYSIS_DESIGNS.len(), 15);
    let mut seen_keys = std::collections::HashSet::new();
    for design in VERIFIED_ANALYSIS_DESIGNS {
        assert!(find_analysis_mapping(design.foreign_class).is_some(), "{}", design.foreign_class);
        assert!(design.evidence.meets_bar(), "verified design fails promotion bar: {}", design.design_key());
        assert!(!design.evidence.verified_on.trim().is_empty(), "{}", design.design_key());
        assert!(!design.notes.trim().is_empty(), "{}", design.design_key());
        assert!(find_verified_analysis_design(&design.design_key()).is_some());
        assert!(seen_keys.insert(design.design_key()), "duplicate verified design key: {}", design.design_key());
    }

    // 2. Verify parameter translation across corpus spellings (`TRNSFORM`, `shaproWilks`, nonlinear equations).
    let tr_xform = translate_analysis_parameters(
        "TRNSFORM",
        &json!({"content": {"calc": {"transformType": "STANDARD", "standardFunction": {"xTransform": {"enabled": true, "function": "LOG10"}, "yTransform": {"enabled": false}}}}}),
    )
    .unwrap();
    assert!(tr_xform.blocking_options.is_empty());
    assert!(matches!(tr_xform.kind, AnalysisKind::Transform(_)));

    let tr_norm =
        translate_analysis_parameters("NORMALITY_TESTS", &json!({"content": {"calc": {"tests": {"shaproWilks": true, "andersonDarling": false}}}}))
            .unwrap();
    assert!(tr_norm.blocking_options.is_empty());
    assert!(matches!(tr_norm.kind, AnalysisKind::DescriptiveStats(DescriptiveSpec { run_normality_battery: true, .. })));

    let tr_nl_unmapped =
        translate_analysis_parameters("NONLINEAR_REGRESSION", &json!({"content": {"model": {"equation": {"name": "Custom Proprietary Model"}}}}))
            .unwrap();
    assert!(!tr_nl_unmapped.blocking_options.is_empty());
    assert_eq!(tr_nl_unmapped.verification, AnalysisVerificationStatus::Unverified);

    // The straight-line equation maps onto CurveBook's built-in `straight_line` model.
    let tr_line =
        translate_analysis_parameters("NONLINEAR_REGRESSION", &json!({"content": {"model": {"equation": {"name": "Straight line"}}}})).unwrap();
    assert!(matches!(&tr_line.kind, AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "straight_line"), "{:?}", tr_line.kind);
}

#[test]
fn external_archive_design_key_normalization_and_evidence_bar() {
    // 1. Experimental design aliases normalize to a single canonical key.
    let alias_cases = [
        ("T_TESTS_AND_NONPARAMETRIC", "UNPAIRED_WELCH_T_TEST", "WELCH_T_TEST"),
        ("T_TESTS_AND_NONPARAMETRIC", "WELCH_T_TEST", "WELCH_T_TEST"),
        ("T_TESTS_AND_NONPARAMETRIC", "MANN_WHITNEY", "MANN_WHITNEY_TEST"),
        ("T_TESTS_AND_NONPARAMETRIC", "MANN_WHITNEY_TEST", "MANN_WHITNEY_TEST"),
        ("T_TESTS_AND_NONPARAMETRIC", "WILCOXON", "WILCOXON_TEST"),
        ("T_TESTS_AND_NONPARAMETRIC", "WILCOXON_MATCHED_PAIRS", "WILCOXON_TEST"),
        ("ONE_WAY_ANOVA", "BROWN_FORSYTHE_AND_WELCH", "BROWN_FORSYTHE_ANOVA"),
        ("ONE_WAY_ANOVA", "BROWN_FORSYTHE_WELCH", "BROWN_FORSYTHE_ANOVA"),
        ("ONE_WAY_ANOVA", "WELCH_ANOVA", "BROWN_FORSYTHE_ANOVA"),
        ("ONE_WAY_ANOVA", "KRUSKAL_WALLIS", "KRUSKAL_WALLIS_TEST"),
        ("ONE_WAY_ANOVA", "FRIEDMAN", "FRIEDMAN_TEST"),
        ("TWO_WAY_ANOVA", "REPEATED_MEASURES_BY_BOTH", "REPEATED_MEASURES_BY_BOTH_FACTORS"),
    ];
    for (class, raw_design, expected) in alias_cases {
        let key = extract_analysis_design_key(class, &json!({"content": {"experimentalDesign": raw_design}}));
        assert_eq!(key.experimental_design.as_deref(), Some(expected), "{class}/{raw_design}");
    }

    // 2. Tail normalization applies only to T_TESTS_AND_NONPARAMETRIC.
    let tt_default = extract_analysis_design_key("T_TESTS_AND_NONPARAMETRIC", &json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST"}}));
    let tt_two = extract_analysis_design_key(
        "T_TESTS_AND_NONPARAMETRIC",
        &json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST", "options": {"pValueTailType": "P_VALUE_TWO_TAILED"}}}),
    );
    let tt_one = extract_analysis_design_key(
        "T_TESTS_AND_NONPARAMETRIC",
        &json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST", "options": {"pValueTailType": "P_VALUE_ONE_TAILED"}}}),
    );
    assert_eq!(tt_default.tail, DesignTail::TwoTailed);
    assert_eq!(tt_default, tt_two);
    assert_eq!(tt_one.tail, DesignTail::OneTailed);
    assert_ne!(tt_two.canonical_label(), tt_one.canonical_label());
    let anova_tail = extract_analysis_design_key(
        "ONE_WAY_ANOVA",
        &json!({"content": {"experimentalDesign": "ORDINARY_ANOVA", "options": {"pValueTailType": "P_VALUE_ONE_TAILED"}}}),
    );
    assert_eq!(anova_tail.tail, DesignTail::NotApplicable);

    // 3. Post-test normalization: NO_TESTS / NO_TEST / NONE -> (None, None); NO_CORRECTION stays distinct!
    let all_vs_all = || json!({"type": "ALL_VS_ALL"});
    let no_post_absent = extract_analysis_design_key("ONE_WAY_ANOVA", &json!({"content": {"experimentalDesign": "ORDINARY_ANOVA"}}));
    let no_post_explicit = extract_analysis_design_key(
        "ONE_WAY_ANOVA",
        &json!({"content": {"experimentalDesign": "ORDINARY_ANOVA", "postTests": {"type": "NO_TESTS"}}}),
    );
    let no_post_stat_none = extract_analysis_design_key(
        "ONE_WAY_ANOVA",
        &prism_post_test_params("ORDINARY_ANOVA", None, all_vs_all(), prism_stat_mc("NO_TEST", None, None)),
    );
    let no_post_fdr_none =
        extract_analysis_design_key("ONE_WAY_ANOVA", &prism_post_test_params("ORDINARY_ANOVA", None, all_vs_all(), prism_fdr_mc("NONE", None, None)));
    assert_eq!((no_post_absent.post_test_family.as_deref(), no_post_absent.post_test.as_deref()), (None, None));
    assert_eq!(no_post_absent, no_post_explicit);
    assert_eq!(no_post_absent, no_post_stat_none);
    assert_eq!(no_post_absent, no_post_fdr_none);

    let uncorrected = extract_analysis_design_key(
        "ONE_WAY_ANOVA",
        &prism_post_test_params("ORDINARY_ANOVA", None, all_vs_all(), json!({"type": "NO_CORRECTION", "statistical": {"test": "TUKEY"}})),
    );
    assert_eq!((uncorrected.post_test_family.as_deref(), uncorrected.post_test.as_deref()), (Some("ALL_VS_ALL"), Some("NO_CORRECTION")));
    assert_ne!(uncorrected, no_post_absent);
    assert_ne!(uncorrected.canonical_label(), no_post_absent.canonical_label());

    let tukey = extract_analysis_design_key(
        "ONE_WAY_ANOVA",
        &prism_post_test_params("ORDINARY_ANOVA", None, all_vs_all(), prism_stat_mc("TUKEY_HSD", None, None)),
    );
    assert_eq!((tukey.post_test_family.as_deref(), tukey.post_test.as_deref()), (Some("ALL_VS_ALL"), Some("TUKEY")));
    assert_eq!(tukey.canonical_label(), format!("{tukey}"));

    let dunnett = extract_analysis_design_key(
        "ONE_WAY_ANOVA",
        &prism_post_test_params(
            "ORDINARY_ANOVA",
            None,
            json!({"type": "CONTROL_VS_ALL", "controlID": {"col": {"idx": 0}}}),
            prism_stat_mc("DUNNET", None, None),
        ),
    );
    assert_eq!((dunnett.post_test_family.as_deref(), dunnett.post_test.as_deref()), (Some("CONTROL_VS_ALL"), Some("DUNNETT")));

    // 4. Promotion bar constants and `CorpusDesignEvidence::meets_bar` boundary checks.
    assert_eq!(
        (MIN_VERIFIED_DESIGN_ANALYSES, MIN_VERIFIED_DESIGN_SOURCES, MIN_VERIFIED_DESIGN_AGREEMENT_NUM, MIN_VERIFIED_DESIGN_AGREEMENT_DEN),
        (20, 2, 99, 100)
    );
    let ev = |compared, sources, agreed, date: &'static str| CorpusDesignEvidence {
        analyses_compared: compared,
        distinct_source_records: sources,
        analyses_fully_agreed: agreed,
        verified_on: date,
    };
    assert!(ev(20, 2, 20, "2026-11-27").meets_bar());
    assert!(ev(100, 2, 99, "2026-11-27").meets_bar());
    assert!(!ev(100, 2, 98, "2026-11-27").meets_bar());
    assert!(!ev(19, 2, 19, "2026-11-27").meets_bar());
    assert!(!ev(20, 1, 20, "2026-11-27").meets_bar());
    assert!(!ev(20, 2, 21, "2026-11-27").meets_bar());
    assert!(!ev(20, 2, 20, "").meets_bar());

    let probe = AnalysisDesignKey {
        foreign_class: String::from("DESCRIPTIVE_STATISTICS"),
        experimental_design: None,
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
    };
    assert_eq!(probe.canonical_label(), "DESCRIPTIVE_STATISTICS");
    assert!(find_verified_analysis_design(&probe).is_some());
}

#[test]
fn external_archive_verified_designs_promote_clean_and_block_unverified() {
    let mk_post = |design: &str, family: &str, mc_type: &str, test: &str| {
        prism_post_test_params(
            design,
            None,
            json!({"type": family, "controlID": {"col": {"idx": 0}}}),
            json!({"type": mc_type, "statistical": {"test": test}}),
        )
    };
    let mk_tr = |y_fn: serde_json::Value| json!({"content": {"calc": {"transformType": "STANDARD", "standardFunction": {"xTransform": {"enabled": false}, "yTransform": y_fn}}}});

    // 1. All 15 promoted designs return CorpusVerified with zero blocking options when clean.
    let promoted_cases = [
        (
            "T_TESTS_AND_NONPARAMETRIC",
            json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST", "options": {"pValueTailType": "P_VALUE_TWO_TAILED"}}}),
        ),
        ("T_TESTS_AND_NONPARAMETRIC", json!({"content": {"experimentalDesign": "PAIRED_T_TEST"}})),
        ("T_TESTS_AND_NONPARAMETRIC", json!({"content": {"experimentalDesign": "UNPAIRED_WELCH_T_TEST"}})),
        (
            "T_TESTS_AND_NONPARAMETRIC",
            json!({"content": {"experimentalDesign": "MANN_WHITNEY", "options": {"pValueTailType": "P_VALUE_TWO_TAILED"}}}),
        ),
        ("ONE_WAY_ANOVA", json!({"content": {"experimentalDesign": "ORDINARY_ANOVA", "postTests": {"type": "NO_TESTS"}}})),
        ("ONE_WAY_ANOVA", mk_post("ORDINARY_ANOVA", "ALL_VS_ALL", "STATISTICAL", "TUKEY_HSD")),
        ("ONE_WAY_ANOVA", mk_post("ORDINARY_ANOVA", "CONTROL_VS_ALL", "STATISTICAL", "DUNNET")),
        (
            "ONE_WAY_ANOVA",
            prism_post_test_params(
                "ORDINARY_ANOVA",
                None,
                json!({"type": "SELECTED_VS_SELECTED", "selectedPairIDList": [[{"col": {"idx": 0}}, {"col": {"idx": 1}}]]}),
                prism_stat_mc("BONFERRONI_SIDAK", None, None),
            ),
        ),
        ("ONE_WAY_ANOVA", mk_post("KRUSKAL_WALLIS_TEST", "CONTROL_VS_ALL", "STATISTICAL", "DUNN")),
        ("TWO_WAY_ANOVA", json!({"content": {"experimentalDesign": "ORDINARY_ANOVA", "options": {"includeInteractionTerm": true}}})),
        ("DESCRIPTIVE_STATISTICS", json!({"content": {"data": {"handleReplicatesAs": "AVERAGE"}}})),
        ("AREA_UNDER_CURVE", json!({"content": {"calc": {"baseline": {"useSpecificValue": true, "value": 0.0}}}})),
        ("IDENTIFY_OUTLIERS", json!({"content": {"calc": {"method": "ROUT", "q": 1.0}, "data": {"handleReplicatesAs": "COLUMN"}}})),
        ("TRNSFORM", mk_tr(json!({"enabled": true, "function": "Y/K", "k": 100.0}))),
        ("TRNSFORM", mk_tr(json!({"enabled": true, "function": "LOG10(Y)"}))),
    ];
    for (class, params) in promoted_cases {
        let tr = translate_analysis_parameters(class, &params).unwrap();
        assert!(tr.blocking_options.is_empty(), "{class}: {:?}", tr.blocking_options);
        assert_eq!(tr.verification, AnalysisVerificationStatus::CorpusVerified, "{class}: {params}");
    }

    // 2. Unpromoted or blocked designs stay Unverified.
    let blocked_or_unverified = [
        (
            "T_TESTS_AND_NONPARAMETRIC",
            json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST", "options": {"pValueTailType": "P_VALUE_ONE_TAILED"}}}),
            false,
        ),
        (
            "T_TESTS_AND_NONPARAMETRIC",
            json!({"content": {"experimentalDesign": "MANN_WHITNEY", "options": {"pValueTailType": "P_VALUE_ONE_TAILED"}}}),
            false,
        ),
        ("ONE_WAY_ANOVA", json!({"content": {"experimentalDesign": "KRUSKAL_WALLIS"}}), false),
        ("ONE_WAY_ANOVA", mk_post("KRUSKAL_WALLIS_TEST", "ALL_VS_ALL", "STATISTICAL", "DUNN"), false),
        ("ONE_WAY_ANOVA", mk_post("ORDINARY_ANOVA", "ALL_VS_ALL", "STATISTICAL", "HOLM_SIDAK"), false),
        ("ONE_WAY_ANOVA", mk_post("ORDINARY_ANOVA", "ALL_VS_ALL", "NO_CORRECTION", "TUKEY"), false),
        ("TWO_WAY_ANOVA", json!({"content": {"experimentalDesign": "REPEATED_MEASURES_BY_ROWS"}}), false),
        ("TWO_WAY_ANOVA", mk_post("ORDINARY_ANOVA", "ALL_VS_ALL", "STATISTICAL", "TUKEY"), false),
        ("TWO_WAY_ANOVA", mk_post("ORDINARY_ANOVA", "CONTROL_VS_ALL", "STATISTICAL", "DUNNET"), false),
        ("TWO_WAY_ANOVA", json!({"content": {"experimentalDesign": "ORDINARY_ANOVA", "options": {"includeInteractionTerm": false}}}), false),
        ("NONLINEAR_REGRESSION", json!({"content": {"model": {"equation": {"name": "Straight line"}}}}), false),
        ("NONLINEAR_REGRESSION", json!({"content": {"model": {"equation": {"name": "One phase decay"}}}}), false),
        ("NORMALITY_TESTS", json!({"content": {"calc": {"tests": {"shaproWilks": true}}}}), false),
        ("SURVIVAL", json!({"content": {"calc": {"logrankTest": true}}}), false),
        ("TRNSFORM", mk_tr(json!({"enabled": true, "function": "Y*K", "k": 2.0})), false),
        ("DESCRIPTIVE_STATISTICS", json!({"content": {"data": {"handleReplicatesAs": "SUB_COLUMN"}}}), true),
        ("IDENTIFY_OUTLIERS", json!({"content": {"calc": {"method": "ROUT"}, "data": {"handleReplicatesAs": "SUB_COLUMN"}}}), true),
        ("IDENTIFY_OUTLIERS", json!({"content": {"calc": {"method": "ROUT"}, "data": {"handleReplicatesAs": "EXOTIC"}}}), true),
    ];
    for (class, params, expect_blocking) in blocked_or_unverified {
        let tr = translate_analysis_parameters(class, &params).unwrap();
        assert_eq!(tr.verification, AnalysisVerificationStatus::Unverified, "{class}: {params}");
        if expect_blocking {
            assert!(!tr.blocking_options.is_empty(), "{class}: expected blocking option for {params}");
        }
    }
}

#[test]
fn external_archive_source_sheet_option_compatibility_blocks_multi_subcolumn_average_outliers() {
    let avg_params = json!({"content": {"calc": {"method": "ROUT"}, "data": {"handleReplicatesAs": "AVERAGE"}}});
    let default_params = json!({"content": {"calc": {"method": "ROUT"}}});
    let col_params = json!({"content": {"calc": {"method": "ROUT"}, "data": {"handleReplicatesAs": "COLUMN"}}});

    let xy_multi = DataSheet::new("xy-m", "XY Multi", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(5), 2, 4).unwrap())).unwrap();
    let grp_multi =
        DataSheet::new("grp-m", "Grp Multi", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).unwrap())).unwrap();
    let col_multi = DataSheet::new(
        "col-m",
        "Col Multi",
        TableArchetype::Column(ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 2, 3).unwrap()),
    )
    .unwrap();
    let nest_multi = DataSheet::new("nest-m", "Nest Multi", TableArchetype::Nested(NestedTable::new(2, 2, 3).unwrap())).unwrap();
    for ds in [&xy_multi, &grp_multi, &col_multi, &nest_multi] {
        assert!(check_source_sheet_option_compatibility("IDENTIFY_OUTLIERS", &avg_params, ds).is_err(), "{}", ds.id);
        assert!(check_source_sheet_option_compatibility("IDENTIFY_OUTLIERS", &default_params, ds).is_err(), "{}", ds.id);
        assert!(check_source_sheet_option_compatibility("IDENTIFY_OUTLIERS", &col_params, ds).is_ok(), "{}", ds.id);
    }

    let col_single =
        DataSheet::new("col-s", "Col Single", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 4).unwrap())).unwrap();
    let xy_single = DataSheet::new("xy-s", "XY Single", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 4).unwrap())).unwrap();
    for ds in [&col_single, &xy_single] {
        assert!(check_source_sheet_option_compatibility("IDENTIFY_OUTLIERS", &avg_params, ds).is_ok(), "{}", ds.id);
        assert!(check_source_sheet_option_compatibility("IDENTIFY_OUTLIERS", &default_params, ds).is_ok(), "{}", ds.id);
    }
}

#[test]
fn external_archive_pairwise_p_abs_tol_accepts_as190_tail_noise_and_keeps_mean_diff_strict() {
    let mut results = prism_pairwise_result(
        "ordinaryAnovaModel",
        0,
        1,
        json!({"status": "VALID", "meansDifference": 1.0, "pValueAdjusted": {"state": "P_VALUE_EQUAL", "value": 0.001}}),
    );
    results["content"]["ordinaryAnovaModel"]["anovaTable"] = json!({"colFactor": {"fTest": {"pValue": {"state": "P_VALUE_EQUAL", "value": 0.001}}}});
    let reference = extract_cached_analysis_reference("ONE_WAY_ANOVA", &results);
    assert_eq!((reference.pairwise.len(), reference.pairwise[0].p_abs_tol), (1, Some(1e-5)));

    let cmp = |omni_p: f64, pw_p: f64, diff: f64| {
        let s = vec![ResultScalarEntry { key: "P value".into(), data_set_index: None, value: omni_p, units: None }];
        let pw = vec![PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: "Ctrl".into(),
            label_b: "Drug".into(),
            estimate_diff: Some(diff),
            raw_p_or_q: pw_p,
            is_fdr_q: false,
            significant: true,
        }];
        compare_recomputed_against_reference(&make_test_result_sheet(s, pw), &reference, 1e-9, 1e-6)
    };
    // 4e-6 diff on pairwise adjusted p is accepted under 1e-5 external tail tolerance.
    let diag_tail = cmp(0.001, 0.001_004, 1.0);
    assert_eq!(diag_tail.pairwise_compared_count, 2);
    assert_eq!(diag_tail.pairwise_disagreements, 0);
    assert!(diag_tail.disagreements.is_empty());
    // 2e-5 diff on pairwise adjusted p is flagged; 4e-6 diff on |meansDifference| or omnibus P stays strict.
    for (omni, pw, diff, want_pw_dis, want_key) in [
        (0.001, 0.001_020, 1.0, 1, "Pairwise adjusted P"),
        (0.001, 0.001, 1.000_004, 1, "Pairwise mean difference"),
        (0.001_004, 0.001, 1.0, 0, "P value"),
    ] {
        let d = cmp(omni, pw, diff);
        assert_eq!(d.pairwise_disagreements, want_pw_dis);
        assert_eq!(d.disagreements.len(), 1);
        assert_eq!(d.disagreements[0].key.as_str(), want_key);
    }
}

#[test]
fn external_archive_selected_data_sets_resolve_in_listed_order_or_block() {
    let mut positions = ExternalDataSetPositions::new();
    for (uid, sheet, pos) in [("ds-a", "sheet-1", 0), ("ds-b", "sheet-1", 1), ("ds-c", "sheet-1", 2), ("ds-x", "sheet-2", 0)] {
        positions.insert(uid.to_owned(), (sheet.to_owned(), pos));
    }
    let subset = |uids: &[&str]| json!(uids.iter().map(|u| json!({"uid": u})).collect::<Vec<_>>());
    type SelectionCase = (&'static str, serde_json::Value, Option<&'static str>, Result<Vec<usize>, ()>);
    let cases: [SelectionCase; 8] = [
        ("flag absent analyses all data", json!({"inputDataSets": subset(&["ds-b"])}), Some("sheet-1"), Ok(vec![])),
        ("flag true analyses all data", json!({"isAllDataAnalyzed": true, "inputDataSets": subset(&["ds-b"])}), Some("sheet-1"), Ok(vec![])),
        ("listed order is kept", json!({"isAllDataAnalyzed": false, "inputDataSets": subset(&["ds-c", "ds-a"])}), Some("sheet-1"), Ok(vec![2, 0])),
        ("unknown uid blocks", json!({"isAllDataAnalyzed": false, "inputDataSets": subset(&["ds-a", "ds-zz"])}), Some("sheet-1"), Err(())),
        ("foreign sheet blocks", json!({"isAllDataAnalyzed": false, "inputDataSets": subset(&["ds-a", "ds-x"])}), Some("sheet-1"), Err(())),
        ("duplicate blocks", json!({"isAllDataAnalyzed": false, "inputDataSets": subset(&["ds-a", "ds-a"])}), Some("sheet-1"), Err(())),
        ("empty subset blocks", json!({"isAllDataAnalyzed": false, "inputDataSets": []}), Some("sheet-1"), Err(())),
        ("missing source blocks", json!({"isAllDataAnalyzed": false, "inputDataSets": subset(&["ds-a"])}), None, Err(())),
    ];
    for (label, sheet, source, expected) in cases {
        let got = resolve_selected_data_sets(sheet.as_object().unwrap(), source, &positions).map_err(|_| ());
        assert_eq!(got, expected, "{label}");
    }
}

#[test]
fn external_archive_post_tests_and_replicate_handling_translate_or_block() {
    use curvebook_doc::{MultiplicityMethod, OneWayAnovaSpec, SubcolumnAggregation};

    let post = |family: &str, mc_type: &str, test: &str| {
        json!({"content": {"experimentalDesign": "ORDINARY_ANOVA", "postTests": {"type": "PAIRWISE_TESTS", "pairwiseTests": {
            "pairwiseDesign": {"type": family, "controlID": {"col": {"idx": 2}}},
            "multipleComparisons": {"type": mc_type, "statistical": {"test": test}, "fdr": {"test": test}},
        }}}})
    };
    let one_way = |params: serde_json::Value| {
        let tr = translate_analysis_parameters("ONE_WAY_ANOVA", &params).unwrap();
        let AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity, .. }) = tr.kind.clone() else { panic!("not one-way") };
        (multiplicity.method, tr)
    };
    let cases = [
        ("Tukey all pairs", post("ALL_VS_ALL", "STATISTICAL", "TUKEY"), Some(MultiplicityMethod::TukeyHsd)),
        ("Dunn all pairs", post("ALL_VS_ALL", "STATISTICAL", "DUNN"), Some(MultiplicityMethod::DunnRankSum)),
        ("Bonferroni-Dunn is Bonferroni", post("ALL_VS_ALL", "STATISTICAL", "BONFERRONI_DUNN"), Some(MultiplicityMethod::Bonferroni)),
        ("Bonferroni-Sidak is Sidak", post("ALL_VS_ALL", "STATISTICAL", "BONFERRONI_SIDAK"), Some(MultiplicityMethod::Sidak)),
        ("two-stage FDR", post("ALL_VS_ALL", "FDR", "BENJAMINI_KRIEGER_YEKUTIELI"), Some(MultiplicityMethod::TwoStageBkyFdr)),
        ("no correction uses Fisher LSD", post("ALL_VS_ALL", "NO_CORRECTION", "TUKEY"), Some(MultiplicityMethod::FisherLsd)),
        ("no test", post("ALL_VS_ALL", "STATISTICAL", "NO_TEST"), Some(MultiplicityMethod::None)),
        ("Dunnett keeps sheet control", post("CONTROL_VS_ALL", "STATISTICAL", "DUNNET"), Some(MultiplicityMethod::Dunnett { control_column: 2 })),
        ("unknown test name blocks", post("ALL_VS_ALL", "STATISTICAL", "UNKNOWN_POST_TEST"), None),
        ("selected pairs without pair list block", post("SELECTED_VS_SELECTED", "STATISTICAL", "HOLM_SIDAK"), None),
        ("Tukey against control blocks", post("CONTROL_VS_ALL", "STATISTICAL", "TUKEY"), None),
        ("unadjusted selected pairs without pair list block", post("SELECTED_VS_SELECTED", "NO_CORRECTION", "TUKEY"), None),
        ("unadjusted control family blocks", post("CONTROL_VS_ALL", "STATISTICAL", "NO_TEST"), None),
    ];
    for (label, params, expected) in cases {
        let (method, tr) = one_way(params);
        match expected {
            Some(m) => {
                assert_eq!(method, m, "{label}");
                assert!(tr.blocking_options.is_empty(), "{label}: {:?}", tr.blocking_options);
            }
            None => assert!(!tr.blocking_options.is_empty(), "{label}"),
        }
    }

    // The Dunnett control keeps its sheet index and must be among the analysed data sets.
    let (_, tr) = one_way(post("CONTROL_VS_ALL", "STATISTICAL", "DUNNET"));
    assert!(check_control_in_selection(&tr.kind, &[4, 2, 0]).is_ok());
    assert!(matches!(
        tr.kind,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 2 }, .. },
            ..
        })
    ));
    assert!(check_control_in_selection(&tr.kind, &[0, 1]).is_err());
    assert!(check_control_in_selection(&tr.kind, &[]).is_ok());

    // Two-way Dunnett controls stay blocked.
    let mut two_way = post("CONTROL_VS_ALL", "STATISTICAL", "DUNNET");
    two_way["content"]["experimentalDesign"] = json!("ORDINARY_ANOVA");
    assert!(!translate_analysis_parameters("TWO_WAY_ANOVA", &two_way).unwrap().blocking_options.is_empty());

    // Replicate handling: corpus spellings map; per-subcolumn and unknown values block.
    let descriptive =
        |mode: &str| translate_analysis_parameters("DESCRIPTIVE_STATISTICS", &json!({"content": {"data": {"handleReplicatesAs": mode}}})).unwrap();
    for (mode, agg, blocks) in [
        ("AVERAGE", SubcolumnAggregation::RowMeans, false),
        ("COLUMN", SubcolumnAggregation::PooledGrandSample, false),
        ("SUB_COLUMN", SubcolumnAggregation::PerSubcolumn, true),
        ("SOMETHING_NEW", SubcolumnAggregation::RowMeans, true),
    ] {
        let tr = descriptive(mode);
        assert!(matches!(&tr.kind, AnalysisKind::DescriptiveStats(d) if d.aggregation == agg), "{mode}");
        assert_eq!(!tr.blocking_options.is_empty(), blocks, "{mode}");
    }
}

#[test]
fn issue_77_bonferroni_sidak_maps_to_sidak_across_anova_designs() {
    use curvebook_doc::{FactorialAnovaSpec, MultiplicityMethod as M, OneWayAnovaSpec};

    let make_params = |class: &str, design: &str, family: &str, test: &str, adj: bool| {
        let md = (class == "TWO_WAY_ANOVA" && family == "ALL_VS_ALL").then_some("COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SEPARATE_FAMILIES");
        prism_post_test_params(design, md, json!({"type": family, "controlID": {"col": {"idx": 0}}}), prism_stat_mc(test, Some(0.05), Some(adj)))
    };

    type Case = (&'static str, &'static str, &'static str, &'static str, &'static str, bool, Option<M>);
    let cases: &[Case] = &[
        // Corpus-verified Šidák (1967) mapping for BONFERRONI_SIDAK across one-way & two-way designs.
        ("1w ordinary", "ONE_WAY_ANOVA", "ORDINARY_ANOVA", "ALL_VS_ALL", "BONFERRONI_SIDAK", true, Some(M::Sidak)),
        ("1w RM adj=false", "ONE_WAY_ANOVA", "REPEATED_MEASURES_ANOVA", "ALL_VS_ALL", "BONFERRONI_SIDAK", false, Some(M::Sidak)),
        ("1w lowercase", "ONE_WAY_ANOVA", "ORDINARY_ANOVA", "ALL_VS_ALL", "bonferroni_sidak", true, Some(M::Sidak)),
        ("2w ordinary", "TWO_WAY_ANOVA", "ORDINARY_ANOVA", "ALL_VS_ALL", "BONFERRONI_SIDAK", true, Some(M::Sidak)),
        ("2w RM-rows", "TWO_WAY_ANOVA", "REPEATED_MEASURES_BY_ROWS", "ALL_VS_ALL", "BONFERRONI_SIDAK", true, Some(M::Sidak)),
        ("2w RM-cols", "TWO_WAY_ANOVA", "REPEATED_MEASURES_BY_COLS", "ALL_VS_ALL", "BONFERRONI_SIDAK", false, Some(M::Sidak)),
        ("2w RM-both", "TWO_WAY_ANOVA", "REPEATED_MEASURES_BY_BOTH_FACTORS", "ALL_VS_ALL", "BONFERRONI_SIDAK", true, Some(M::Sidak)),
        // Contrast: BONFERRONI_DUNN remains Bonferroni (Dunn 1961); SIDAK & HOLM_SIDAK stay distinct.
        ("1w BONFERRONI_DUNN", "ONE_WAY_ANOVA", "ORDINARY_ANOVA", "ALL_VS_ALL", "BONFERRONI_DUNN", true, Some(M::Bonferroni)),
        ("2w BONFERRONI_DUNN", "TWO_WAY_ANOVA", "ORDINARY_ANOVA", "ALL_VS_ALL", "BONFERRONI_DUNN", true, Some(M::Bonferroni)),
        ("1w SIDAK", "ONE_WAY_ANOVA", "ORDINARY_ANOVA", "ALL_VS_ALL", "SIDAK", true, Some(M::Sidak)),
        ("2w HOLM_SIDAK", "TWO_WAY_ANOVA", "ORDINARY_ANOVA", "ALL_VS_ALL", "HOLM_SIDAK", true, Some(M::HolmSidak)),
        // One-way CONTROL_VS_ALL BONFERRONI_SIDAK maps to Sidak; missing pair lists / meansDesignType / unknown tests block.
        ("1w selected no list", "ONE_WAY_ANOVA", "ORDINARY_ANOVA", "SELECTED_VS_SELECTED", "BONFERRONI_SIDAK", true, None),
        ("1w control-vs-all", "ONE_WAY_ANOVA", "ORDINARY_ANOVA", "CONTROL_VS_ALL", "BONFERRONI_SIDAK", true, Some(M::Sidak)),
        ("2w selected no list", "TWO_WAY_ANOVA", "ORDINARY_ANOVA", "SELECTED_VS_SELECTED", "BONFERRONI_SIDAK", true, None),
        ("2w ctrl no means", "TWO_WAY_ANOVA", "ORDINARY_ANOVA", "CONTROL_VS_ALL", "BONFERRONI_SIDAK", true, None),
        ("2w unknown", "TWO_WAY_ANOVA", "ORDINARY_ANOVA", "ALL_VS_ALL", "UNKNOWN_CORRECTION", true, None),
    ];

    for &(label, class, design, family, test, adjusted_p, expected) in cases {
        let tr = translate_analysis_parameters(class, &make_params(class, design, family, test, adjusted_p)).unwrap();
        let method = match &tr.kind {
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity, .. })
            | AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity, .. }) => multiplicity.method,
            other => panic!("{label}: unexpected kind {other:?}"),
        };
        match expected {
            Some(want) => {
                assert_eq!(method, want, "{label}");
                assert!(tr.blocking_options.is_empty(), "{label}: {:?}", tr.blocking_options);
            }
            None => {
                assert!(!tr.blocking_options.is_empty(), "{label}: expected blocking option");
                assert_eq!(method, M::None, "{label}");
            }
        }
    }
}

#[test]
fn issue_78_control_vs_all_one_way_and_two_way_translation_and_selection_validation() {
    use curvebook_doc::{FactorialAnovaSpec, FactorialComparisonFamilyMode as Fam, MultiplicityMethod as M, OneWayAnovaSpec};

    let one_way_params = |design: &str, mc_type: &str, test: &str, ctrl_col: usize| {
        prism_post_test_params(design, None, json!({"type": "CONTROL_VS_ALL", "controlID": {"col": {"idx": ctrl_col}}}), prism_mc(mc_type, test))
    };

    // One-way CONTROL_VS_ALL: every supported family translates with sheet control_column preserved.
    for (label, design, mc_type, test, want_method, want_extra_ctrl) in [
        ("1w Dunnett", "ORDINARY_ANOVA", "STATISTICAL", "DUNNET", M::Dunnett { control_column: 2 }, None),
        ("1w KW Dunn", "KRUSKAL_WALLIS", "STATISTICAL", "DUNN", M::DunnRankSum, Some(2)),
        ("1w Friedman Dunn", "FRIEDMAN_TEST", "STATISTICAL", "DUNN", M::DunnRankSum, Some(2)),
        ("1w Holm-Sidak", "ORDINARY_ANOVA", "STATISTICAL", "HOLM_SIDAK", M::HolmSidak, Some(2)),
        ("1w BONFERRONI_SIDAK", "ORDINARY_ANOVA", "STATISTICAL", "BONFERRONI_SIDAK", M::Sidak, Some(2)),
        ("1w BONFERRONI_DUNN", "ORDINARY_ANOVA", "STATISTICAL", "BONFERRONI_DUNN", M::Bonferroni, Some(2)),
        ("1w NO_CORRECTION", "ORDINARY_ANOVA", "NO_CORRECTION", "", M::FisherLsd, Some(2)),
        ("1w KW NO_CORRECTION", "KRUSKAL_WALLIS", "NO_CORRECTION", "", M::FisherLsd, Some(2)),
        ("1w Welch DUNNET_T3", "BROWN_FORSYTHE_ANOVA", "STATISTICAL", "DUNNET_T3", M::DunnettT3, Some(2)),
        ("1w Welch TAMHANE_T2", "BROWN_FORSYTHE_ANOVA", "STATISTICAL", "TAMHANE_T2", M::TamhaneT2, Some(2)),
        ("1w FDR BH", "ORDINARY_ANOVA", "FDR", "BENJAMINI_HOCHBERG", M::BenjaminiHochbergFdr, Some(2)),
        ("1w FDR BKY", "ORDINARY_ANOVA", "FDR", "BENJAMINI_KRIEGER_YEKUTIELI", M::TwoStageBkyFdr, Some(2)),
    ] {
        let tr = translate_analysis_parameters("ONE_WAY_ANOVA", &one_way_params(design, mc_type, test, 2)).unwrap();
        assert!(tr.blocking_options.is_empty(), "{label}: {:?}", tr.blocking_options);
        let AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity, .. }) = &tr.kind else { panic!("{label}: expected OneWayAnova") };
        assert_eq!(
            (multiplicity.method, multiplicity.control_column, multiplicity.effective_control_column()),
            (want_method, want_extra_ctrl, Some(2)),
            "{label}"
        );
        assert!(
            check_control_in_selection(&tr.kind, &[4, 2, 0]).is_ok()
                && check_control_in_selection(&tr.kind, &[0, 1]).is_err()
                && check_control_in_selection(&tr.kind, &[]).is_ok(),
            "{label}"
        );
    }

    // One-way blocked CONTROL_VS_ALL cases: ambiguous STATISTICAL+NO_TEST, Tukey, Games-Howell.
    for test in ["NO_TEST", "TUKEY", "GAMES_HOWELL"] {
        assert!(
            !translate_analysis_parameters("ONE_WAY_ANOVA", &one_way_params("ORDINARY_ANOVA", "STATISTICAL", test, 2))
                .unwrap()
                .blocking_options
                .is_empty(),
            "{test}"
        );
    }

    // Two-way CONTROL_VS_ALL: meansDesignType + controlID.{col|row}.idx -> (control_factor, mode).
    let two_way_params = |md: &str, mc_type: &str, test: &str, ctrl_id: serde_json::Value| {
        prism_post_test_params("ORDINARY_ANOVA", Some(md), json!({"type": "CONTROL_VS_ALL", "controlID": ctrl_id}), prism_mc(mc_type, test))
    };
    const CR_S: &str = "COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SEPARATE_FAMILIES";
    const RC_S: &str = "COMPARE_CELLS_BY_ROWS_WITHIN_COLUMNS_SEPARATE_FAMILIES";
    const CR_1: &str = "COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SINGLE_FAMILY";
    const RC_1: &str = "COMPARE_CELLS_BY_ROWS_WITHIN_COLUMNS_SINGLE_FAMILY";
    let (col, row) = (|i: usize| json!({"col": {"idx": i}}), |i: usize| json!({"row": {"idx": i}}));

    for (label, md, mc, test, ctrl, wm, wec, wf, wmode) in [
        ("c/r sep Dun", CR_S, "STATISTICAL", "DUNNET", col(1), M::Dunnett { control_column: 1 }, None, Some(1), Fam::PerSliceFamilies),
        ("r/c sep Dun", RC_S, "STATISTICAL", "DUNNET", row(0), M::Dunnett { control_column: 0 }, None, Some(0), Fam::PerSliceFamilies),
        ("c/r 1 Sidak", CR_1, "STATISTICAL", "BONFERRONI_SIDAK", col(2), M::Sidak, Some(2), Some(1), Fam::TwoFactorFamilies),
        ("r/c 1 Bonf", RC_1, "STATISTICAL", "BONFERRONI_DUNN", row(1), M::Bonferroni, Some(1), Some(0), Fam::TwoFactorFamilies),
        ("c/r sep HS", CR_S, "STATISTICAL", "HOLM_SIDAK", col(0), M::HolmSidak, Some(0), Some(1), Fam::PerSliceFamilies),
        ("COMPARE_COLS", "COMPARE_COLUMNS", "STATISTICAL", "DUNNET", col(3), M::Dunnett { control_column: 3 }, None, Some(1), Fam::Standard),
        ("COMPARE_ROWS", "COMPARE_ROWS", "STATISTICAL", "BONFERRONI_SIDAK", row(2), M::Sidak, Some(2), Some(0), Fam::Standard),
        ("r/c NOCORR", RC_S, "NO_CORRECTION", "", row(0), M::FisherLsd, Some(0), Some(0), Fam::PerSliceFamilies),
    ] {
        let tr = translate_analysis_parameters("TWO_WAY_ANOVA", &two_way_params(md, mc, test, ctrl)).unwrap();
        assert!(tr.blocking_options.is_empty(), "{label}: {:?}", tr.blocking_options);
        let AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity: mul, control_factor, comparison_family_mode, .. }) = &tr.kind else {
            panic!("{label}: expected FactorialAnova");
        };
        assert_eq!(mul.method, wm, "{label}");
        assert_eq!(mul.control_column, wec, "{label}");
        assert_eq!(*control_factor, wf, "{label}");
        assert_eq!(*comparison_family_mode, wmode, "{label}");
        if wf == Some(1) {
            let c = mul.effective_control_column().unwrap();
            assert!(check_control_in_selection(&tr.kind, &[c, 9]).is_ok() && check_control_in_selection(&tr.kind, &[99]).is_err(), "{label}");
        } else {
            assert!(check_control_in_selection(&tr.kind, &[99]).is_ok(), "{label} row ctrl independent of selected cols");
        }
    }

    // Two-way blocked cases: ambiguous STATISTICAL+NO_TEST, 2D COMPARE_CELLS, mismatched axis, DUNN.
    for (label, md, test, ctrl_id) in [
        ("STATISTICAL NO_TEST", CR_S, "NO_TEST", col(0)),
        ("COMPARE_CELLS 2D", "COMPARE_CELLS", "BONFERRONI_SIDAK", json!({"col": {"idx": 0}, "row": {"idx": 0}})),
        ("axis mismatch", "COMPARE_COLUMNS", "DUNNET", row(0)),
        ("DUNN", "COMPARE_COLUMNS", "DUNN", col(0)),
    ] {
        assert!(
            !translate_analysis_parameters("TWO_WAY_ANOVA", &two_way_params(md, "STATISTICAL", test, ctrl_id)).unwrap().blocking_options.is_empty(),
            "{label}"
        );
    }
}

#[test]
fn issue_76_selected_pairs_one_way_and_two_way_translation_and_selection_validation() {
    use curvebook_doc::{FactorialAnovaSpec, FactorialComparisonFamilyMode as Fam, MultiplicityMethod as M, OneWayAnovaSpec};

    let col_pair = |a: usize, b: usize| json!([{"col": {"idx": a}}, {"col": {"idx": b}}]);
    let row_pair = |a: usize, b: usize| json!([{"row": {"idx": a}}, {"row": {"idx": b}}]);
    let one_way_params = |design: &str, mc_type: &str, test: &str, pair_list: serde_json::Value| {
        prism_post_test_params(design, None, json!({"type": "SELECTED_VS_SELECTED", "selectedPairIDList": pair_list}), prism_mc(mc_type, test))
    };

    // One-way SELECTED_VS_SELECTED: every supported method translates cleanly and preserves exact sheet pairs.
    let valid_list = json!([col_pair(0, 2), col_pair(1, 3)]);
    for (label, design, mc_type, test, want_method) in [
        ("1w BONFERRONI_SIDAK", "ORDINARY_ANOVA", "STATISTICAL", "BONFERRONI_SIDAK", M::Sidak),
        ("1w BONFERRONI_DUNN", "ORDINARY_ANOVA", "STATISTICAL", "BONFERRONI_DUNN", M::Bonferroni),
        ("1w HOLM_SIDAK", "ORDINARY_ANOVA", "STATISTICAL", "HOLM_SIDAK", M::HolmSidak),
        ("1w RM BONFERRONI_SIDAK", "REPEATED_MEASURES_ANOVA", "STATISTICAL", "BONFERRONI_SIDAK", M::Sidak),
        ("1w KW DUNN", "KRUSKAL_WALLIS_TEST", "STATISTICAL", "DUNN", M::DunnRankSum),
        ("1w NO_CORRECTION", "ORDINARY_ANOVA", "NO_CORRECTION", "", M::FisherLsd),
        ("1w Welch DUNNET_T3", "BROWN_FORSYTHE_ANOVA", "STATISTICAL", "DUNNET_T3", M::DunnettT3),
        ("1w Welch TAMHANE_T2", "BROWN_FORSYTHE_ANOVA", "STATISTICAL", "TAMHANE_T2", M::TamhaneT2),
        ("1w FDR BH", "ORDINARY_ANOVA", "FDR", "BENJAMINI_HOCHBERG", M::BenjaminiHochbergFdr),
        ("1w FDR BKY", "ORDINARY_ANOVA", "FDR", "BENJAMINI_KRIEGER_YEKUTIELI", M::TwoStageBkyFdr),
    ] {
        let tr = translate_analysis_parameters("ONE_WAY_ANOVA", &one_way_params(design, mc_type, test, valid_list.clone())).unwrap();
        assert!(tr.blocking_options.is_empty(), "{label}: {:?}", tr.blocking_options);
        let AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity, .. }) = &tr.kind else { panic!("{label}: expected OneWayAnova") };
        assert_eq!(
            (multiplicity.method, multiplicity.control_column, multiplicity.selected_pairs.as_deref()),
            (want_method, None, Some(&[(0, 2), (1, 3)][..])),
            "{label}"
        );
        assert!(
            check_control_in_selection(&tr.kind, &[0, 1, 2, 3]).is_ok()
                && check_control_in_selection(&tr.kind, &[0, 1, 2]).is_err()
                && check_control_in_selection(&tr.kind, &[]).is_ok(),
            "{label}"
        );
    }

    // Partial-null placeholder slots ([null, null]) are skipped when valid pairs are present.
    let partial_null = json!([col_pair(0, 1), [null, null], col_pair(2, 4), [null, null]]);
    let tr_partial =
        translate_analysis_parameters("ONE_WAY_ANOVA", &one_way_params("ORDINARY_ANOVA", "STATISTICAL", "BONFERRONI_SIDAK", partial_null)).unwrap();
    assert!(tr_partial.blocking_options.is_empty(), "{:?}", tr_partial.blocking_options);
    let AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity, .. }) = &tr_partial.kind else { panic!("not OneWayAnova") };
    assert_eq!(multiplicity.selected_pairs.as_deref(), Some(&[(0, 1), (2, 4)][..]));

    // Blocked one-way SELECTED_VS_SELECTED cases.
    for (label, mc_type, test, pair_list) in [
        ("empty (STATISTICAL)", "STATISTICAL", "BONFERRONI_SIDAK", json!([])),
        ("empty (NO_CORRECTION)", "NO_CORRECTION", "", json!([])),
        ("all-null", "STATISTICAL", "BONFERRONI_SIDAK", json!([[null, null], [null, null]])),
        ("half-null", "STATISTICAL", "BONFERRONI_SIDAK", json!([[{"col": {"idx": 0}}, null]])),
        ("self-pair", "STATISTICAL", "BONFERRONI_SIDAK", json!([col_pair(2, 2)])),
        ("duplicate reversed", "STATISTICAL", "BONFERRONI_SIDAK", json!([col_pair(0, 1), col_pair(1, 0)])),
        ("STATISTICAL+NO_TEST", "STATISTICAL", "NO_TEST", valid_list.clone()),
        ("TUKEY", "STATISTICAL", "TUKEY", valid_list.clone()),
        ("DUNNET", "STATISTICAL", "DUNNET", valid_list.clone()),
        ("GAMES_HOWELL", "STATISTICAL", "GAMES_HOWELL", valid_list.clone()),
        ("row member in 1w", "STATISTICAL", "BONFERRONI_SIDAK", json!([row_pair(0, 1)])),
    ] {
        assert!(
            !translate_analysis_parameters("ONE_WAY_ANOVA", &one_way_params("ORDINARY_ANOVA", mc_type, test, pair_list))
                .unwrap()
                .blocking_options
                .is_empty(),
            "{label}"
        );
    }

    // Two-way SELECTED_VS_SELECTED: supported 1D row/col designs translate cleanly.
    let two_way_params = |md: &str, mc_type: &str, test: &str, pair_list: serde_json::Value| {
        prism_post_test_params(
            "ORDINARY_ANOVA",
            Some(md),
            json!({"type": "SELECTED_VS_SELECTED", "selectedPairIDList": pair_list}),
            prism_mc(mc_type, test),
        )
    };

    const CR_S: &str = "COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SEPARATE_FAMILIES";
    const RC_1: &str = "COMPARE_CELLS_BY_ROWS_WITHIN_COLUMNS_SINGLE_FAMILY";
    let (p_rows, p_cols) = (json!([row_pair(0, 4), row_pair(0, 1), [null, null], row_pair(4, 5)]), json!([col_pair(0, 2), col_pair(1, 3)]));
    for (label, md, mc, test, pairs, wm, wp, wf, wmode) in [
        (
            "2w COMPARE_ROWS",
            "COMPARE_ROWS",
            "STATISTICAL",
            "BONFERRONI_SIDAK",
            p_rows,
            M::Sidak,
            vec![(0, 4), (0, 1), (4, 5)],
            Some(0),
            Fam::Standard,
        ),
        ("2w COMPARE_COLS", "COMPARE_COLUMNS", "STATISTICAL", "BONFERRONI_DUNN", p_cols, M::Bonferroni, vec![(0, 2), (1, 3)], Some(1), Fam::Standard),
        (
            "2w c/r sep HS",
            CR_S,
            "STATISTICAL",
            "HOLM_SIDAK",
            json!([col_pair(0, 1), col_pair(2, 3)]),
            M::HolmSidak,
            vec![(0, 1), (2, 3)],
            Some(1),
            Fam::PerSliceFamilies,
        ),
        (
            "2w r/c 1 NOCORR",
            RC_1,
            "NO_CORRECTION",
            "",
            json!([row_pair(0, 1), row_pair(1, 2)]),
            M::FisherLsd,
            vec![(0, 1), (1, 2)],
            Some(0),
            Fam::TwoFactorFamilies,
        ),
    ] {
        let tr = translate_analysis_parameters("TWO_WAY_ANOVA", &two_way_params(md, mc, test, pairs)).unwrap();
        assert!(tr.blocking_options.is_empty(), "{label}: {:?}", tr.blocking_options);
        let AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity: mul, control_factor, comparison_family_mode, .. }) = &tr.kind else {
            panic!("{label}: expected FactorialAnova");
        };
        assert_eq!(
            (mul.method, mul.selected_pairs.as_deref(), *control_factor, *comparison_family_mode),
            (wm, Some(wp.as_slice()), wf, wmode),
            "{label}"
        );
        if wf == Some(1) {
            assert!(
                check_control_in_selection(&tr.kind, &[0, 1, 2, 3]).is_ok() && check_control_in_selection(&tr.kind, &[0, 1, 2]).is_err(),
                "{label}"
            );
        } else {
            assert!(check_control_in_selection(&tr.kind, &[99]).is_ok(), "{label}");
        }
    }

    // Blocked two-way SELECTED_VS_SELECTED cases.
    let cell_pair = json!([[{"col": {"idx": 0}, "row": {"idx": 0}}, {"col": {"idx": 1}, "row": {"idx": 0}}]]);
    for (label, md, mc_type, test, pair_list) in [
        ("2D COMPARE_CELLS", "COMPARE_CELLS", "STATISTICAL", "BONFERRONI_SIDAK", cell_pair),
        ("STATISTICAL NO_TEST", "COMPARE_COLUMNS", "STATISTICAL", "NO_TEST", json!([col_pair(0, 1)])),
        ("NO_CORRECTION empty", "COMPARE_CELLS_DIFFER_BY_ONE_FACTOR_SINGLE_FAMILY", "NO_CORRECTION", "", json!([])),
        ("axis mismatch", "COMPARE_COLUMNS", "STATISTICAL", "BONFERRONI_SIDAK", json!([row_pair(0, 1)])),
        ("DUNN", "COMPARE_COLUMNS", "STATISTICAL", "DUNN", json!([col_pair(0, 1)])),
    ] {
        assert!(
            !translate_analysis_parameters("TWO_WAY_ANOVA", &two_way_params(md, mc_type, test, pair_list)).unwrap().blocking_options.is_empty(),
            "{label}"
        );
    }
}

#[test]
fn external_archive_cached_result_crosswalk_scopes_signs_and_skips_unmatched() {
    // Every link names a known mapping row, a non-empty path, and a non-empty CurveBook key.
    for l in CACHED_SCALAR_LINKS {
        assert!(find_analysis_mapping(l.foreign_class).is_some(), "{}", l.cached_path);
        assert!(!l.cached_path.is_empty() && !l.curvebook_key.is_empty());
    }

    // Per-data-set values inherit `id.col.idx` from the nearest enclosing entry.
    let results = json!({"content": {
        "samples": {
            "u-1": {"id": {"col": {"idx": 2}}, "value": {"mean": 4.0, "n": 3}},
            "u-2": {"id": {"col": {"idx": 0}}, "value": {"mean": 7.5, "n": 4}},
        },
        "unpairedTTestModel": {"unpairedTTest": {"t": -2.5, "pValue": {"value": 0.04}}},
    }});
    let mean_link = CACHED_SCALAR_LINKS.iter().find(|l| l.foreign_class == "DESCRIPTIVE_STATISTICS" && l.curvebook_key == "Mean").unwrap();
    let mut means = cached_values_for_link(mean_link, &results);
    means.sort_by_key(|m| m.0);
    assert_eq!(means, vec![(Some(0), 7.5), (Some(2), 4.0)]);

    let scalar = |key: &str, ds: Option<usize>, value: f64| ResultScalarEntry { key: key.to_owned(), data_set_index: ds, value, units: None };
    let sheet = |scalars: Vec<ResultScalarEntry>| {
        let spec = AnalysisSpec::new("res", "src", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
        let mut rs = ResultSheet::new(spec).unwrap();
        rs.scalars = scalars;
        rs
    };

    // Matching scope agrees; a scalar on a data set with no cached value is not compared.
    let rs = sheet(vec![scalar("Mean", Some(0), 7.5), scalar("Mean", Some(2), 4.0), scalar("Mean", Some(5), 1.0)]);
    let diag = compare_recomputed_against_cached_results(&rs, "DESCRIPTIVE_STATISTICS", &results, 1e-9, 1e-6);
    assert_eq!(diag.compared_by_key.get("Mean"), Some(&2));
    assert!(diag.disagreements.is_empty());

    // A wrong data-set scope never borrows another column's value.
    let rs = sheet(vec![scalar("Mean", Some(0), 4.0)]);
    let diag = compare_recomputed_against_cached_results(&rs, "DESCRIPTIVE_STATISTICS", &results, 1e-9, 1e-6);
    assert_eq!((diag.compared_count, diag.disagreements.len()), (1, 1));

    // `t` is compared by magnitude (subtraction order), the p-value by signed value.
    let rs = sheet(vec![scalar("t", None, 2.5), scalar("PValue", None, 0.04)]);
    let diag = compare_recomputed_against_cached_results(&rs, "T_TESTS_AND_NONPARAMETRIC", &results, 1e-9, 1e-6);
    assert_eq!((diag.compared_count, diag.disagreements.len()), (2, 0));
    let rs = sheet(vec![scalar("PValue", None, 0.08)]);
    let diag = compare_recomputed_against_cached_results(&rs, "T_TESTS_AND_NONPARAMETRIC", &results, 1e-9, 1e-6);
    assert_eq!(diag.disagreements.len(), 1);
    assert_eq!(diag.disagreements[0].symbol, "p");
    assert_eq!(diag.disagreements[0].quantity_label, "P value");
    assert_eq!(diag.disagreements[0].bound, CachedBound::Equal);
}

fn make_test_result_sheet(scalars: Vec<ResultScalarEntry>, pairwise: Vec<PairwiseComparisonRecord>) -> ResultSheet {
    let spec = AnalysisSpec::new("res-pw", "src", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.scalars = scalars;
    rs.pairwise_comparisons = pairwise;
    rs
}

#[test]
fn external_archive_cached_bounds_handle_less_and_greater_inequalities() {
    let scalar =
        |v: f64| make_test_result_sheet(vec![ResultScalarEntry { key: "P value".into(), data_set_index: None, value: v, units: None }], vec![]);
    for (state, val, want_bound, ok_v, bad_v) in
        [("P_VALUE_LESS", 1e-15, CachedBound::LessThan, 2e-18, 0.005), ("P_VALUE_GREATER", 0.1, CachedBound::GreaterThan, 0.42, 0.02)]
    {
        let j = json!({"content": {"ordinaryAnovaModel": {"anovaTable": {"colFactor": {"fTest": {"pValue": {"state": state, "value": val}}}}}}});
        let r = extract_cached_analysis_reference("ONE_WAY_ANOVA", &j);
        assert_eq!((r.scalars.len(), r.scalars[0].bound), (1, want_bound));
        assert!(compare_recomputed_against_reference(&scalar(ok_v), &r, 1e-9, 1e-6).disagreements.is_empty());
        let bad = compare_recomputed_against_reference(&scalar(bad_v), &r, 1e-9, 1e-6);
        assert_eq!((bad.disagreements.len(), bad.disagreements[0].bound), (1, want_bound));
    }
}

#[test]
fn external_archive_pairwise_crosswalk_matches_unordered_pairs_and_skips_invalid() {
    assert_eq!(CACHED_PAIRWISE_LINKS.len(), 4);
    for link in CACHED_PAIRWISE_LINKS {
        assert!(find_analysis_mapping(link.foreign_class).is_some() && !link.tests_path.is_empty(), "{}", link.tests_path);
    }

    let pw_json = json!({"content": {"ordinaryAnovaModel": {"multipleComparisons": {"tests": {
        "outer-3": {"id": {"col": {"idx": 3}}, "value": {
            "inner-1": {"id": {"col": {"idx": 1}}, "value": {
                "status": "VALID", "meansDifference": -4.25,
                "pValueAdjusted": {"state": "P_VALUE_LESS", "value": 1e-15},
                "pValueIndividual": {"state": "P_VALUE_EQUAL", "value": 0.5}
            }},
            "inner-invalid": {"id": {"col": {"idx": 2}}, "value": {"status": "INVALID", "meansDifference": "NaN", "pValueAdjusted": {"state": "P_VALUE_EQUAL", "value": 0.99}}},
            "inner-2way": {"id": {"col": {"idx": 4}, "row": {"idx": 0}}, "value": {"status": "VALID", "meansDifference": 99.0, "pValueAdjusted": {"state": "P_VALUE_EQUAL", "value": 0.5}}}
        }},
        "outer-2way": {"id": {"col": {"idx": 0}, "row": {"idx": 1}}, "value": {
            "inner-5": {"id": {"col": {"idx": 5}}, "value": {"status": "VALID", "pValueAdjusted": {"state": "P_VALUE_EQUAL", "value": 0.5}}}
        }}
    }}}}});
    let pw_ref = extract_cached_analysis_reference("ONE_WAY_ANOVA", &pw_json);
    assert_eq!(pw_ref.pairwise.len(), 1, "INVALID and (col, row) entries must be skipped");
    assert_eq!(
        ((pw_ref.pairwise[0].col_a, pw_ref.pairwise[0].col_b), pw_ref.pairwise[0].p_or_q, pw_ref.pairwise[0].means_diff),
        ((3, 1), Some((1e-15, CachedBound::LessThan, false)), Some(-4.25))
    );

    let rec = |a, b, la: &str, lb: &str, diff, p, sig| PairwiseComparisonRecord {
        group_a: a,
        group_b: b,
        label_a: la.into(),
        label_b: lb.into(),
        estimate_diff: Some(diff),
        raw_p_or_q: p,
        is_fdr_q: false,
        significant: sig,
    };
    let matching_sheet =
        make_test_result_sheet(vec![], vec![rec(1, 3, "Ctrl", "Drug", 4.25, 3e-18, true), rec(1, 2, "Ctrl", "Low", 1.0, 0.01, true)]);
    let diag_ok = compare_recomputed_against_reference(&matching_sheet, &pw_ref, 1e-9, 1e-6);
    assert_eq!(
        (diag_ok.compared_count, diag_ok.pairwise_compared_count, diag_ok.pairwise_disagreements, diag_ok.disagreements.is_empty()),
        (2, 2, 0, true)
    );
    assert_eq!(diag_ok, compare_recomputed_against_cached_results(&matching_sheet, "ONE_WAY_ANOVA", &pw_json, 1e-9, 1e-6));

    let mismatch_sheet = make_test_result_sheet(vec![], vec![rec(1, 3, "Ctrl", "Drug", 9.5, 0.156, false)]);
    let diag_bad = compare_recomputed_against_reference(&mismatch_sheet, &pw_ref, 1e-9, 1e-6);
    assert_eq!((diag_bad.pairwise_compared_count, diag_bad.pairwise_disagreements, diag_bad.disagreements.len()), (2, 2, 2));
    assert_eq!(
        (diag_bad.disagreements[0].key.as_str(), diag_bad.disagreements[0].symbol.as_str(), diag_bad.disagreements[0].quantity_label.as_str()),
        ("Pairwise adjusted P", "p", "Ctrl vs Drug adjusted p-value")
    );
    assert_eq!(
        (diag_bad.disagreements[1].key.as_str(), diag_bad.disagreements[1].symbol.as_str(), diag_bad.disagreements[1].quantity_label.as_str()),
        ("Pairwise mean difference", "|mean diff|", "Ctrl vs Drug mean difference")
    );
}

#[test]
fn external_archive_pairwise_crosswalk_fdr_q_and_individual_p() {
    let fdr_kw_json = prism_pairwise_result(
        "kruskalWallisTestModel",
        0,
        1,
        json!({ "status": "VALID", "meansDifference": 123.0, "qValue": { "state": "P_VALUE_EQUAL", "value": 0.03 } }),
    );
    let fdr_ref = extract_cached_analysis_reference("ONE_WAY_ANOVA", &fdr_kw_json);
    assert_eq!(
        (fdr_ref.pairwise.len(), fdr_ref.pairwise[0].p_or_q, fdr_ref.pairwise[0].means_diff),
        (1, Some((0.03, CachedBound::Equal, true)), None)
    );

    let mk_pw = |p: f64, is_fdr_q: bool| {
        make_test_result_sheet(
            vec![],
            vec![PairwiseComparisonRecord {
                group_a: 0,
                group_b: 1,
                label_a: "A".into(),
                label_b: "B".into(),
                estimate_diff: None,
                raw_p_or_q: p,
                is_fdr_q,
                significant: false,
            }],
        )
    };
    assert_eq!(compare_recomputed_against_reference(&mk_pw(0.5, false), &fdr_ref, 1e-9, 1e-6).pairwise_compared_count, 0);

    let fdr_diag = compare_recomputed_against_reference(&mk_pw(0.25, true), &fdr_ref, 1e-9, 1e-6);
    assert_eq!((fdr_diag.pairwise_compared_count, fdr_diag.pairwise_disagreements), (1, 1));
    assert_eq!((fdr_diag.disagreements[0].key.as_str(), fdr_diag.disagreements[0].symbol.as_str()), ("Pairwise FDR q", "q"));

    let indiv_json = prism_pairwise_result(
        "brownForsytheAnovaModel",
        0,
        2,
        json!({ "status": "VALID", "pValueIndividual": { "state": "P_VALUE_EQUAL", "value": 0.015 } }),
    );
    let indiv_ref = extract_cached_analysis_reference("ONE_WAY_ANOVA", &indiv_json);
    assert_eq!(indiv_ref.pairwise.len(), 1);
    assert_eq!(indiv_ref.pairwise[0].p_or_q, Some((0.015, CachedBound::Equal, false)));
}

#[test]
fn issue_75_normality_tests_crosswalk_links_and_comparison() {
    let nt_links: Vec<_> = CACHED_SCALAR_LINKS.iter().filter(|l| l.foreign_class == "NORMALITY_TESTS").collect();
    assert_eq!(nt_links.len(), 16, "expected 16 NORMALITY_TESTS crosswalk links");
    // Lilliefors KS p-values are deliberately omitted from the crosswalk (Dallal & Wilkinson 1986 censoring).
    assert!(nt_links.iter().all(|l| !l.cached_path.ends_with("kolmogorovSmirnovTest.pValue.value")));

    let results = json!({"content": {"samples": {
        "sample-a": {"id": {"col": {"idx": 0}}, "value": {
            "normalityModel": {
                "shapiroWilkTest": {"W": 0.9123, "pValue": {"value": 0.2284, "state": "P_VALUE_EQUAL"}},
                "dAgostinoPearsonTest": {"K2": 2.451, "pValue": {"value": 0.2936, "state": "P_VALUE_EQUAL"}},
                "andersonDarlingTest": {"A2": 0.412, "pValue": {"value": 0.2781, "state": "P_VALUE_EQUAL"}},
                "kolmogorovSmirnovTest": {"distance": 0.175, "pValue": {"value": 0.1, "state": "P_VALUE_GREATER"}}
            },
            "lognormalityModel": {
                "shapiroWilkTest": {"W": 0.9742, "pValue": {"value": 0.9481, "state": "P_VALUE_EQUAL"}},
                "dAgostinoPearsonTest": {"K2": 0.312, "pValue": {"value": 0.8556, "state": "P_VALUE_EQUAL"}},
                "andersonDarlingTest": {"A2": 0.181, "pValue": {"value": 0.8924, "state": "P_VALUE_EQUAL"}},
                "kolmogorovSmirnovTest": {"distance": 0.098, "pValue": {"value": 0.1, "state": "P_VALUE_GREATER"}}
            },
            "relativeLikelihoodTest": {"probabilityNormal": 0.12, "probabilityLognormal": 0.88}
        }},
        "sample-b": {"id": {"col": {"idx": 2}}, "value": {
            "normalityModel": {"shapiroWilkTest": {"W": 0.8069, "pValue": {"value": 0.1152, "state": "P_VALUE_EQUAL"}}}
        }}
    }}});

    let sw_link = CACHED_SCALAR_LINKS.iter().find(|l| l.foreign_class == "NORMALITY_TESTS" && l.curvebook_key == "ShapiroWilkW").unwrap();
    let mut cached_w = cached_values_for_link(sw_link, &results);
    cached_w.sort_by_key(|v| v.0);
    assert_eq!(cached_w, vec![(Some(0), 0.9123), (Some(2), 0.8069)]);

    let build_sheet = |items: &[(&str, usize, f64)]| {
        make_test_result_sheet(
            items.iter().map(|&(k, ds, v)| ResultScalarEntry { key: k.into(), data_set_index: Some(ds), value: v, units: None }).collect(),
            vec![],
        )
    };
    let agreeing = build_sheet(&[
        ("ShapiroWilkW", 0, 0.9123),
        ("ShapiroWilkP", 0, 0.2284),
        ("DAgostinoPearsonK2", 0, 2.451),
        ("DAgostinoPearsonP", 0, 0.2936),
        ("AndersonDarlingA2", 0, 0.412),
        ("AndersonDarlingA2Star", 0, 0.449),
        ("AndersonDarlingP", 0, 0.2781),
        ("KolmogorovSmirnovD", 0, 0.175),
        ("KolmogorovSmirnovP", 0, 0.58),
        ("LognormalShapiroWilkW", 0, 0.9742),
        ("LognormalShapiroWilkP", 0, 0.9481),
        ("LognormalDAgostinoPearsonK2", 0, 0.312),
        ("LognormalDAgostinoPearsonP", 0, 0.8556),
        ("LognormalAndersonDarlingA2", 0, 0.181),
        ("LognormalAndersonDarlingA2Star", 0, 0.197),
        ("LognormalAndersonDarlingP", 0, 0.8924),
        ("LognormalKolmogorovSmirnovD", 0, 0.098),
        ("LognormalKolmogorovSmirnovP", 0, 0.91),
        ("PNormal", 0, 0.12),
        ("PLognormal", 0, 0.88),
        ("ShapiroWilkW", 2, 0.8069),
        ("ShapiroWilkP", 2, 0.1152),
    ]);
    let row = find_analysis_mapping("NORMALITY_TESTS").unwrap();
    // Matching all 16 linked keys on col 0 plus Shapiro-Wilk on col 2 agrees cleanly, even while
    // `KolmogorovSmirnovP` reports CurveBook's continuous Lilliefors probability (0.58 vs cached bound 0.1).
    // Lilliefors KS p-values are deliberately omitted from the crosswalk because cached `.prism`
    // files use Dallal & Wilkinson (1986) censoring (`> 0.10` stored as `0.1`).
    let diag = compare_recomputed_against_cached_results(&agreeing, "NORMALITY_TESTS", &results, row.absolute_tolerance, row.relative_tolerance);
    assert_eq!(diag.compared_count, 18, "{:?}", diag.disagreements);
    assert_eq!(diag.compared_by_key.len(), 16, "{:?}", diag.disagreements);
    assert!(diag.disagreements.is_empty(), "{:?}", diag.disagreements);
    assert!(!diag.compared_by_key.contains_key("KolmogorovSmirnovP") && !diag.compared_by_key.contains_key("LognormalKolmogorovSmirnovP"));

    let diag_stale = compare_recomputed_against_cached_results(
        &build_sheet(&[("ShapiroWilkW", 2, 0.8500), ("ShapiroWilkP", 2, 0.2200)]),
        "NORMALITY_TESTS",
        &results,
        row.absolute_tolerance,
        row.relative_tolerance,
    );
    assert_eq!(diag_stale.compared_count, 2);
    assert_eq!(diag_stale.disagreements.len(), 2);
    assert_eq!(diag_stale.disagreements[0].data_set_index, Some(2));

    let diag_skip = compare_recomputed_against_cached_results(
        &build_sheet(&[("ShapiroWilkW", 1, 0.5000)]),
        "NORMALITY_TESTS",
        &results,
        row.absolute_tolerance,
        row.relative_tolerance,
    );
    assert_eq!((diag_skip.compared_count, diag_skip.disagreements.len()), (0, 0));
}

#[test]
fn external_archive_analyses_3hop_preferred_result_snapshot() {
    // Unpromoted design (`MANN_WHITNEY`) stays an imported read-only 3-hop snapshot.
    let zip = ExternalArchiveZipBuilder::new("Analysis Project")
        .sheet_title("d-src", "Groups")
        .sheet_attr("an-1", json!({ "title": "Mann-Whitney test of Groups", "highlightColor": "#228844" }))
        .column_sheet("d-src", "t-src", "y_single", &["ds-a", "ds-b"], "10,20\n12,22\n11,21\n")
        .real_datasets(&[("ds-a", "Ctrl"), ("ds-b", "Treated")])
        .analysis(
            "an-1",
            json!({
                "uid": "an-1", "title": "Mann-Whitney test of Groups", "analysisClass": "T_TESTS_AND_NONPARAMETRIC",
                "preferredResultSheet": "rs-main", "inputSheets": [{ "uid": "d-src", "title": "Groups" }],
                "resultSheets": [{ "uid": "rs-main", "title": "Tabular results" }]
            }),
            Some(json!({"content": {"experimentalDesign": "MANN_WHITNEY", "options": {"pValueTailType": "P_VALUE_ONE_TAILED"}}})),
            Some(json!({"content": {"status": {"error": "", "warning": []}, "tStatistic": 12.2474, "pValue": 0.00025}})),
        )
        .analysis_result_sheet("an-1", "rs-main", json!({"uid": "rs-main", "name": "Tabular results", "dataSheet": "view-1"}))
        .analysis_view("view-1", "t-view-1", Some(("ds-vrt", "Metric")), ("ds-vcol", "Value"), "P value,0.00025\nt statistic,12.2474\n")
        .build();

    let report = import_prism_bytes(&zip).unwrap();
    assert_eq!(report.document.data_sheets.len(), 1);
    assert_eq!(report.document.result_sheets.len(), 1);
    assert!(report.promoted_analyses.is_empty());
    let rs = &report.document.result_sheets[0];
    assert_eq!(rs.status, ResultStatus::Imported);
    let expected_fmt = ".prism".trim_start_matches('.');
    assert!(matches!(rs.provenance, ResultProvenance::Imported { ref source_format, .. } if source_format == expected_fmt));
    let tidy = try_export_result_sheet_tidy_csv(rs, &curvebook_format::CsvOptions::csv()).unwrap();
    assert!(tidy.contains(&format!("imported:{expected_fmt}")), "tidy CSV should emit canonical imported:<format> without leading dot");
    assert!(matches!(rs.analysis.kind, AnalysisKind::ImportedSnapshot(_)) && rs.analyzable_data.is_none());
    assert_eq!(rs.analysis.source_sheet_id, Some(SheetId::new("d-src")));
    assert_eq!(rs.color_tag, Some(Rgba8::rgb(0x22, 0x88, 0x44)));
    assert_eq!(
        (rs.tabs.len(), rs.tabs[0].title.as_str(), &rs.tabs[0].row_labels),
        (1, "Tabular results", &vec!["P value".into(), "t statistic".into()])
    );
    assert_eq!(rs.tabs[0].rows[0][0], ResultCell::Number { value: 0.00025, prefix: None, units: None });
    assert!(rs.scalars.iter().any(|s| s.key == "tStatistic" && (s.value - 12.2474).abs() < 1e-9));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::UnsupportedAnalysis && w.source == "analyses/an-1"));
}

#[test]
fn external_archive_promoted_analysis_imports_live_with_reference_and_3hop_fallback() {
    let zip = ExternalArchiveZipBuilder::new("Promoted Live Project")
        .sheet_titles(&[("d-src", "Groups"), ("d-xy-rep", "Replicated XY"), ("an-blocked-out", "Outliers on Replicated XY")])
        .sheet_attr("an-live", json!({ "title": "Unpaired t test of Groups", "highlightColor": "#228844" }))
        .column_sheet("d-src", "t-src", "y_single", &["ds-a", "ds-b", "ds-c"], "10,20,30\n12,22,32\n11,21,31\n")
        .typed_sheet("d-xy-rep", "t-xy", "xy", "y_replicates", json!({"replicatesCount": 2, "xDataSet": "ds-x"}), &["ds-y"], "1,10,12\n2,20,22\n3,30,32\n")
        .real_datasets(&[("ds-a", "Ctrl"), ("ds-b", "Drug"), ("ds-c", "Extra"), ("ds-x", "X")])
        .dataset("ds-y", "Y", &["real", "real"])
        .analysis(
            "an-live",
            json!({
                "uid": "an-live", "title": "Unpaired t test of Groups", "analysisClass": "T_TESTS_AND_NONPARAMETRIC",
                "isAllDataAnalyzed": false, "inputSheets": [{ "uid": "d-src" }], "inputDataSets": [{ "uid": "ds-b" }, { "uid": "ds-a" }],
                "preferredResultSheet": "rs-main", "resultSheets": [{ "uid": "rs-main", "title": "Tabular results" }]
            }),
            Some(json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST", "options": {"pValueTailType": "P_VALUE_TWO_TAILED"}}})),
            Some(json!({"content": {"unpairedTTestModel": {"unpairedTTest": {"t": -12.2474487139, "pValue": {"state": "P_VALUE_EQUAL", "value": 0.0002546}}}}})),
        )
        .analysis_result_sheet("an-live", "rs-main", json!({"uid": "rs-main", "name": "Tabular results", "dataSheet": "view-1"}))
        .analysis_view("view-1", "t-view-1", Some(("ds-vrt", "Metric")), ("ds-vcol", "Value"), "P value,0.0002546\n")
        // IDENTIFY_OUTLIERS with AVERAGE on a multi-subcolumn XY table MUST stay read-only snapshot.
        .analysis(
            "an-blocked-out",
            json!({ "uid": "an-blocked-out", "title": "Outliers on Replicated XY", "analysisClass": "IDENTIFY_OUTLIERS", "inputSheets": [{ "uid": "d-xy-rep" }] }),
            Some(json!({"content": {"calc": {"method": "ROUT", "q": 1.0}, "data": {"handleReplicatesAs": "AVERAGE"}}})),
            None,
        )
        .build();

    let report = import_prism_bytes(&zip).unwrap();
    assert_eq!((report.document.result_sheets.len(), report.promoted_analyses.len()), (2, 1));

    let live = &report.document.result_sheets[0];
    assert_eq!(live.status, ResultStatus::Dirty);
    assert_eq!(live.provenance, ResultProvenance::Computed);
    assert_eq!(live.analysis.selected_data_sets, vec![1, 0]);
    assert!(matches!(live.analysis.kind, AnalysisKind::TwoGroupComparison(_)));
    assert_eq!(live.color_tag, Some(Rgba8::rgb(0x22, 0x88, 0x44)));
    assert_eq!(live.analysis.custom_title.as_deref(), Some("Unpaired t test of Groups"));
    assert!(!report.warnings.iter().any(|w| w.kind == ImportWarningKind::UnsupportedAnalysis && w.source == "analyses/an-live"));

    let pref = &report.promoted_analyses[0];
    assert_eq!(pref.sheet_id, live.id);
    assert_eq!(pref.analysis_uid.as_str(), "an-live");
    assert_eq!(pref.foreign_class.as_str(), "T_TESTS_AND_NONPARAMETRIC");
    assert_eq!(
        (pref.reference.scalars.len(), pref.fallback.original_kind_label.as_str(), pref.fallback.tabs.len()),
        (2, "T_TESTS_AND_NONPARAMETRIC", 1)
    );
    assert_eq!(pref.fallback.tabs[0].title, "Tabular results");
    assert!(!pref.fallback.scalars.is_empty());

    let blocked = &report.document.result_sheets[1];
    assert_eq!(blocked.status, ResultStatus::Imported);
    assert!(matches!(blocked.provenance, ResultProvenance::Imported { .. }));
    assert!(report.warnings.iter().any(|w| {
        w.kind == ImportWarningKind::UnsupportedAnalysis && w.source == "analyses/an-blocked-out" && w.message.contains("multi-subcolumn")
    }));
}

#[test]
fn external_archive_graphs_layouts_preview_png_media_and_unread_opaque_chunks() {
    let zip = ExternalArchiveZipBuilder::new("Visual Previews")
        .sheet_titles(&[("g1", "Dose Plot"), ("g2", "Corrupt Preview Plot")])
        .sheet_attr("l1", json!({ "title": "Figure 1", "highlightColor": "#112233" }))
        .graph("g1", json!({"uid": "g1", "title": "Dose Plot", "mediaCollection": [{ "representations": [{ "type": "bitmap", "format": "png", "uid": "m-extra" }] }]}))
        .entry("graphs/g1/preview.png", encode_rgba_png(4, 3))
        .entry("graphs/g1/data.bin", b"PCFFGRA4opaque".as_slice())
        .graph("g2", json!({"uid": "g2", "title": "Corrupt Preview Plot"}))
        .entry("graphs/g2/preview.png", b"not-a-valid-png".as_slice())
        .entry("graphs/g2/data.bin", b"PCFFGRA4opaque".as_slice())
        .layout("l1", json!({"uid": "l1", "title": "Figure 1"}), Some(encode_rgba_png(6, 5)))
        .entry("layouts/l1/data.bin", b"PCFFGRA4layout".as_slice())
        .entry("media/m-extra.png", encode_rgba_png(2, 2))
        // Unread opaque chunks that must NOT fail import and must be reported via ZipIndex without decompressing
        .entry("data/tables/t1/data.dt", b"0123456789abcdef0123456789abcdef".as_slice())
        .entry("misc/used_fonts.bin", b"PCFF \0\0\0fonts".as_slice())
        .entry("cache/data.cache", b"cached-bytes".as_slice())
        .build();

    let report = import_prism_bytes(&zip).unwrap();
    let doc = &report.document;
    // 3 distinct valid PNGs ingested (graph preview, extra media, layout preview); corrupt g2 skipped non-fatally.
    assert_eq!((doc.image_assets.len(), doc.layout_sheets.len()), (3, 1));
    let ls = &doc.layout_sheets[0];
    assert_eq!(ls.title.as_str(), "Figure 1");
    assert_eq!(ls.color_tag, Some(Rgba8::rgb(0x11, 0x22, 0x33)));
    assert!(matches!(ls.spec.items.first(), Some(LayoutItem::EmbeddedImage { .. })));

    assert_eq!(report.warnings.iter().filter(|w| w.kind == ImportWarningKind::UnsupportedGraphOrLayout).count(), 3);
    for src in ["graphs/g2/preview.png", "archive/cache", "archive/opaque/auxiliary"] {
        assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::UnsupportedChunk && w.source == src), "{src}");
    }
}

#[test]
fn experimental_archive_writer_fail_closed_deterministic_and_round_trips_all_archetypes() {
    let mut doc = ProjectDocument::new("Experimental Round Trip").unwrap();

    // 1. XY with GeneratedSequence::Arithmetic + MeanLowHigh (asymmetric offsets!) + exclusions + decimals + subcolumn titles
    let mut xy = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 0.0, step: 5.0, progression: SequenceProgression::Arithmetic },
        SubcolumnMode::MeanLowHigh,
        1,
        2,
    )
    .unwrap();
    xy.x_title = String::from("Time");
    xy.row_titles = vec![String::from("R0"), String::from("R1")];
    xy.data_sets[0].title = String::from("Curve A");
    xy.data_sets[0].display_decimals = Some(2);
    xy.data_sets[0].subcolumn_titles = vec![String::from("Mean"), String::from("-Err"), String::from("+Err")];
    // CurveBook MeanLowHigh order: [0: Mean, 1: -Err, 2: +Err]
    xy.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(1.5), Cell::number(3.5)];
    xy.data_sets[0].cells[1] = vec![Cell { value: CellValue::Number(20.0), excluded: true }, Cell::number(2.0), Cell::number(4.0)];
    let mut xy_sheet = DataSheet::new("xy-1", "Series Asymmetric", TableArchetype::Xy(xy)).unwrap();
    xy_sheet.frozen = true;
    xy_sheet.color_tag = Some(Rgba8::rgb(0x12, 0x34, 0x56));
    doc.add_data_sheet(xy_sheet).unwrap();

    // 2. Column MeanSdN + Grouped + Survival + Contingency + PartsOfWhole + MultipleVariables + Nested
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 1, 1).unwrap();
    col.data_sets[0].cells[0] = vec![Cell::number(12.5), Cell::number(1.2), Cell::number(4.0)];
    doc.add_data_sheet(DataSheet::new("col-1", "Summary Col", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 1, 1).unwrap();
    grp.row_titles = vec![String::from("Dose 1")];
    grp.data_sets[0].cells[0] = vec![Cell::number(5.0), Cell::number(6.0)];
    doc.add_data_sheet(DataSheet::new("grp-1", "Two-Way", TableArchetype::Grouped(grp)).unwrap()).unwrap();

    let mut surv = SurvivalTable::new(1, 2).unwrap();
    surv.times = vec![Cell::number(3.0), Cell::number(9.0)].into();
    surv.cohorts[0].cells[0] = vec![Cell::number(1.0)];
    surv.cohorts[0].cells[1] = vec![Cell::number(0.0)];
    doc.add_data_sheet(DataSheet::new("surv-1", "KM", TableArchetype::Survival(surv)).unwrap()).unwrap();

    let mut cont = ContingencyTable::new(2, 1).unwrap();
    cont.row_titles = vec![String::from("Row1")];
    cont.data_sets[0].cells[0] = vec![Cell::number(7.0)];
    cont.data_sets[1].cells[0] = vec![Cell::number(3.0)];
    doc.add_data_sheet(DataSheet::new("cont-1", "Counts", TableArchetype::Contingency(cont)).unwrap()).unwrap();

    let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
    pow.slice_labels = vec![String::from("A"), String::from("B")];
    pow.data_sets[0].cells[0] = vec![Cell::number(40.0)];
    pow.data_sets[0].cells[1] = vec![Cell::number(60.0)];
    doc.add_data_sheet(DataSheet::new("pow-1", "Slices", TableArchetype::PartsOfWhole(pow)).unwrap()).unwrap();

    let mut mv = MultipleVariablesTable::new(2, 1).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].cells[0] = Cell::text("WT");
    mv.variables[0].refresh_inferred_role();
    mv.variables[1].title = String::from("Score");
    mv.variables[1].cells[0] = Cell::number(88.5);
    doc.add_data_sheet(DataSheet::new("mv-1", "Tidy", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let mut nest = NestedTable::new(1, 2, 1).unwrap();
    nest.groups[0].title = String::from("Arm 1");
    nest.groups[0].subcolumn_titles = vec![String::from("Bio 1"), String::from("Bio 2")];
    nest.groups[0].cells[0] = vec![Cell::number(3.1), Cell::number(3.9)];
    doc.add_data_sheet(DataSheet::new("nest-1", "Hier", TableArchetype::Nested(nest)).unwrap()).unwrap();

    let mut info = InfoSheet::new_preseeded("info-1", "Lab Notes").unwrap();
    info.constants.clear();
    info.constants.push(InfoConstant::new("Experiment Date", ConstantValue::Date(String::from("2026-11-26")), None).unwrap());
    info.constants.push(InfoConstant::new("Batch", ConstantValue::Number(7.0), None).unwrap());
    info.notes_markdown = String::from("Clean-room experiment");
    info.linked_data_sheets.push(SheetId::new("xy-1"));
    doc.add_info_sheet(info).unwrap();
    doc.select_in_navigator(&SheetId::new("col-1")).unwrap();

    // 1. Default export succeeds without requiring experimental opt-in and is byte-deterministic.
    let exp1 = export_prism_bytes(&doc).unwrap();
    let exp2 = export_prism_bytes(&doc).unwrap();
    assert_eq!(exp1.bytes, exp2.bytes, "`.prism` output must be byte-deterministic");
    assert_eq!(exp1.preflight.data_sheet_count, 8);
    assert_eq!(exp1.preflight.info_sheet_count, 1);

    // Verify wire document.json schema shape and CSV for `xy-1` (`[rowTitle, Y, +Err, -Err]`, 0 X cols for `series` AND swapped offsets!).
    assert_experimental_archive_wire_schema(&exp1.bytes);

    // 3. Re-import through CurveBook's `.prism` importer and assert exact round-trip fidelity!
    let re = import_prism_bytes(&exp1.bytes).unwrap();
    assert_eq!(re.document.data_sheets.len(), 8);
    assert_eq!(re.document.info_sheets.len(), 1);
    assert_eq!(re.document.active_sheet_id, Some(re.document.data_sheets[1].id.clone()));

    let re_xy_sheet = &re.document.data_sheets[0];
    assert!(re_xy_sheet.frozen);
    assert_eq!(re_xy_sheet.color_tag, Some(Rgba8::rgb(0x12, 0x34, 0x56)));
    let TableArchetype::Xy(re_xy) = &re_xy_sheet.archetype else { panic!() };
    assert_eq!(re_xy.x_mode, XColumnMode::GeneratedSequence { start: 0.0, step: 5.0, progression: SequenceProgression::Arithmetic });
    assert_eq!(re_xy.y_subcolumn_mode, SubcolumnMode::MeanLowHigh);
    assert_eq!(re_xy.data_sets[0].display_decimals, Some(2));
    assert_eq!(re_xy.data_sets[0].subcolumn_titles, vec!["Mean", "-Err", "+Err"]);
    assert_eq!(re_xy.data_sets[0].cell(0, 0).unwrap().value, CellValue::Number(10.0));
    assert_eq!(re_xy.data_sets[0].cell(0, 1).unwrap().value, CellValue::Number(1.5));
    assert_eq!(re_xy.data_sets[0].cell(0, 2).unwrap().value, CellValue::Number(3.5));
    assert!(re_xy.data_sets[0].cell(1, 0).unwrap().excluded);
    assert_eq!(re.document.info_sheets[0].constants[0].value, ConstantValue::Date(String::from("2026-11-26")));
}

fn assert_experimental_archive_wire_schema(bytes: &[u8]) {
    let archive = ZipArchive::from_bytes(bytes).unwrap();
    let j = |p: &str| serde_json::from_slice::<serde_json::Value>(archive.get(p).unwrap()).unwrap();
    let doc_json = j("document.json");
    assert_eq!(
        (
            &doc_json["$id"],
            &doc_json["@class"],
            &doc_json["formatVersion"],
            &doc_json["minFormatVersion"],
            &doc_json["createdBy"]["name"],
            &doc_json["createdBy"]["user"]
        ),
        (&json!("document.schema.json"), &json!("Document"), &json!("1-0-0"), &json!("1-0-0"), &json!("CurveBook"), &json!(""))
    );
    assert!(
        doc_json["uiSettings"]["currentSheets"].is_object()
            && doc_json["uiSettings"]["printer"].is_object()
            && doc_json["uiSettings"]["navigator"].is_object()
    );

    let data_uids = doc_json["sheets"]["data"].as_array().unwrap();
    let (s0_uid, s1_uid) = (data_uids[0].as_str().unwrap(), data_uids[1].as_str().unwrap());
    assert!(s0_uid.len() == 36 && s0_uid == s0_uid.to_ascii_uppercase() && doc_json["uiSettings"]["currentSheets"]["data"] == s1_uid);

    let s0 = j(&format!("data/sheets/{s0_uid}/sheet.json"));
    assert_eq!(
        (&s0["$id"], s0["fenID"].as_u64().is_some(), &s0["table"]["$id"]),
        (&json!("sheets/data_sheet/data_sheet.schema.json"), true, &json!("sheets/data_sheet/data_table/data_table.schema.json"))
    );
    let t0_uid = s0["table"]["uid"].as_str().unwrap();
    assert_eq!(j(&format!("data/tables/{t0_uid}/content.json"))["$id"], "sheets/data_sheet/data_table/data_table_storage.schema.json");
    assert_eq!(archive.get_utf8(&format!("data/tables/{t0_uid}/data.csv")).unwrap().unwrap().lines().next().unwrap(), "R0,10,3.5,1.5");

    let y0 = j(&format!("data/sets/{}.json", s0["table"]["dataSets"][0].as_str().unwrap()));
    assert_eq!(
        (&y0["$id"], y0["fenID"].as_u64().is_some(), &y0["replicates"][0]["@class"]),
        (&json!("sheets/data_sheet/data_table/data_set.schema.json"), true, &json!("DriverReplicate"))
    );
    assert_eq!(
        (&s0["table"]["dataFormat"], &s0["subColumnTitleType"], &s0["flags"]),
        (&json!("y_plus_minus"), &json!("default"), &json!(["DATASETS_USES_OWN_TITLES"]))
    );
    assert_eq!(j(&format!("data/sets/{}.json", s0["table"]["xDataSet"].as_str().unwrap()))["replicates"][0]["@class"], "SeriesReplicate");
    assert_eq!(j(&format!("data/sheets/{s1_uid}/sheet.json"))["flags"], json!(["HIDE_ROW_TITLES"]));
}

#[test]
fn external_interop_zip_normalization_and_post_normalization_collision_rejected() {
    // Benign `./` and `\` paths normalize cleanly in `.prism` import.
    let norm_zip = build_raw_zip(
        &[
            RawZipEntry::stored(b"./document.json", br#"{"title":"Win Paths","sheets":{"data":["s1"]}}"#),
            RawZipEntry::stored(
                b"data\\sheets\\s1\\sheet.json",
                br#"{"title":"T","table":{"uid":"t1","format":"column","dataFormat":"y_single","dataSets":["d1"]}}"#,
            ),
            RawZipEntry::stored(b"data\\sets\\d1.json", br#"{"title":"A","replicates":[{"valueType":"real"}]}"#),
            RawZipEntry::stored(b".\\data\\tables\\t1\\data.csv", b"42\n"),
        ],
        b"",
    );
    let rep = import_prism_bytes(&norm_zip).unwrap();
    assert_eq!(rep.document.title, "Win Paths");
    assert_eq!(rep.document.data_sheets.len(), 1);

    // Post-normalization collision (`data\a.csv` vs `data/a.csv`) MUST fail with `DuplicateEntry`.
    let collide_zip = build_raw_zip(&[RawZipEntry::stored(b"data\\a.csv", b"X\n1\n"), RawZipEntry::stored(b"data/a.csv", b"X\n2\n")], b"");
    assert!(matches!(import_prism_bytes(&collide_zip), Err(FormatError::DuplicateEntry { .. })));
}

#[test]
fn external_archive_rejects_pre_allocation_cell_budget_blowup_without_oom() {
    // 60,000 empty lines (~60 KiB) x 200 repeated datasets x 3 subcolumns = 36,000,000 cells,
    // which exceeds MAX_SHEET_CELLS / MAX_PROJECT_CELLS and must be rejected BEFORE dense allocation.
    let zip = ExternalArchiveZipBuilder::new("Budget Guard")
        .typed_sheet("s-huge", "t-huge", "grouped", "y_replicates", json!({"replicatesCount": 3}), &vec!["ds-y"; 200], &"\n".repeat(60_000))
        .dataset("ds-y", "Col", &["real", "real", "real"])
        .build();
    let res = import_prism_bytes(&zip);
    assert!(
        matches!(res, Err(FormatError::InvalidPipeline { .. }) | Err(FormatError::Doc(curvebook_doc::DocError::TooManyCells { .. }))),
        "expected pre-allocation cell-budget rejection, got: {res:?}"
    );
}

#[test]
fn experimental_archive_writer_swaps_excluded_flags_for_upper_lower_limits() {
    let mut doc = ProjectDocument::new("Limits Exclusion Swap").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::UpperLowerLimits, 1, 1).unwrap();
    xy.set_x_cell(0, Cell::number(1.0)).unwrap();
    // CurveBook UpperLowerLimits: [0: Center=10.0, 1: Lower=8.0, 2: Upper=15.0 (excluded)]
    xy.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(8.0), Cell { value: CellValue::Number(15.0), excluded: true }];
    doc.add_data_sheet(DataSheet::new("xy-lim", "Limits", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let exported = export_prism_bytes(&doc).unwrap();
    let archive = ZipArchive::from_bytes(&exported.bytes).unwrap();
    let doc_json: serde_json::Value = serde_json::from_slice(archive.get("document.json").unwrap()).unwrap();
    let sheet_uid = doc_json["sheets"]["data"][0].as_str().unwrap();
    let sheet_json: serde_json::Value = serde_json::from_slice(archive.get(&format!("data/sheets/{sheet_uid}/sheet.json")).unwrap()).unwrap();
    let y_uid = sheet_json["table"]["dataSets"][0].as_str().unwrap();
    let ds_json: serde_json::Value = serde_json::from_slice(archive.get(&format!("data/sets/{y_uid}.json")).unwrap()).unwrap();
    // In `.prism` `y_high_low`: replicate 1 is +Err (Upper - Center), replicate 2 is -Err (Center - Lower).
    assert_eq!(ds_json["replicates"][1]["@class"], "DriverReplicate");
    assert!(ds_json["replicates"][1]["cellAttributes"].is_array(), "excluded Upper must map to replicate 1 (+Err)");
    assert!(ds_json["replicates"][2]["cellAttributes"].is_null(), "non-excluded Lower must stay unmasked on replicate 2 (-Err)");

    let re = import_prism_bytes(&exported.bytes).unwrap();
    let TableArchetype::Xy(re_xy) = &re.document.data_sheets[0].archetype else { panic!() };
    assert_eq!(re_xy.y_subcolumn_mode, SubcolumnMode::MeanLowHigh);
    assert_eq!(re_xy.data_sets[0].cell(0, 0).unwrap().value, CellValue::Number(10.0));
    assert_eq!(re_xy.data_sets[0].cell(0, 1).unwrap().value, CellValue::Number(2.0));
    assert!(!re_xy.data_sets[0].cell(0, 1).unwrap().excluded);
    assert_eq!(re_xy.data_sets[0].cell(0, 2).unwrap().value, CellValue::Number(5.0));
    assert!(re_xy.data_sets[0].cell(0, 2).unwrap().excluded);
}

#[test]
fn external_archive_heterogeneous_per_dataset_replicate_widths_never_shift_columns() {
    let zip = ExternalArchiveZipBuilder::new("Heterogeneous Widths")
        // Dataset 0 has 2 replicates, dataset 1 has 3 replicates (table replicatesCount=2 < max 3).
        .typed_sheet("s-rep", "t-rep", "grouped", "y_replicates", json!({"replicatesCount": 2}), &["ds-r2", "ds-r3"], "10,20,100,200,300\n")
        .dataset("ds-r2", "Two", &["real", "real"])
        .dataset("ds-r3", "Three", &["real", "real", "real"])
        // Mixed y_plus_minus: dataset 0 has 2 CSV cols (symmetric), dataset 1 has 3 CSV cols (asymmetric swap).
        .xy_sheet("s-pm", "t-pm", "y_plus_minus", "ds-xpm", &["ds-pm2", "ds-pm3"], "1,50,3,80,7,2\n")
        .dataset("ds-xpm", "X", &["real"])
        .dataset("ds-pm2", "Sym", &["real", "real"])
        .dataset("ds-pm3", "Asym", &["real", "real", "real"])
        .build();

    let rep = import_prism_bytes(&zip).unwrap();
    let TableArchetype::Grouped(grp) = &rep.document.data_sheet(&SheetId::new("s-rep")).unwrap().archetype else { panic!() };
    assert_eq!(grp.subcolumn_mode, SubcolumnMode::RawReplicates(3));
    let vals = |ds: &DataSetColumn| -> Vec<CellValue> { (0..3).map(|c| ds.cell(0, c).unwrap().value.clone()).collect() };
    assert_eq!(vals(&grp.data_sets[0]), vec![CellValue::Number(10.0), CellValue::Number(20.0), CellValue::Empty]);
    assert_eq!(vals(&grp.data_sets[1]), vec![CellValue::Number(100.0), CellValue::Number(200.0), CellValue::Number(300.0)]);

    let TableArchetype::Xy(xy) = &rep.document.data_sheet(&SheetId::new("s-pm")).unwrap().archetype else { panic!() };
    assert_eq!(xy.y_subcolumn_mode, SubcolumnMode::MeanLowHigh);
    assert_eq!(vals(&xy.data_sets[0]), vec![CellValue::Number(50.0), CellValue::Number(3.0), CellValue::Number(3.0)]);
    assert_eq!(vals(&xy.data_sets[1]), vec![CellValue::Number(80.0), CellValue::Number(2.0), CellValue::Number(7.0)]);
}

#[test]
fn external_archive_rich_text_escapes_stars_and_dollars_preserving_plain_text() {
    let val = json!({
        "string": "Rate *a* and $x=1$ plus <b>raw</b>",
        "version": 1,
        "formatting": [
            { "range": "0~3", "attributes": { "fontWeight": "bold" } }
        ]
    });
    let (markup, plain) = curvebook_format::prism::parse_rich_text_value(&val);
    assert_eq!(plain, "Rate *a* and $x=1$ plus <b>raw</b>");
    assert!(markup.starts_with("<b>Rate</b>"), "got: {markup}");
    assert!(markup.contains(r"\*a*"), "paired star trigger must be escaped: {markup}");
    assert!(markup.contains(r"\$x=1\$"), "paired dollar triggers must be escaped: {markup}");
    assert!(markup.contains(r"\<b>raw\</b>"), "literal markup tags must be escaped: {markup}");

    // Single unpaired `*` (significance marker) stays unescaped.
    let single_star = json!({
        "string": "p < 0.05 *",
        "version": 1,
        "formatting": [{ "range": "0", "attributes": { "italic": true } }]
    });
    let (star_markup, _) = curvebook_format::prism::parse_rich_text_value(&single_star);
    assert_eq!(star_markup, "<i>p</i> < 0.05 *");
}

#[test]
fn external_archive_navigator_fallback_and_chained_analysis_source() {
    // 1. Layout-only archive with no `uiSettings.currentSheets` gets non-None navigator fallback.
    let layout_only = ExternalArchiveZipBuilder::new("Layout Only")
        .layout("lay-1", json!({"uid": "lay-1", "title": "Plate Fig"}), Some(encode_rgba_png(4, 4)))
        .build();
    let layout_rep = import_prism_bytes(&layout_only).unwrap();
    assert_eq!(
        (layout_rep.document.layout_sheets.len(), &layout_rep.document.active_sheet_id, &layout_rep.document.family_anchor_sheet_id),
        (1, &Some(SheetId::new("lay-1")), &Some(SheetId::new("lay-1")))
    );

    // 2. Chained analysis `an-2` referencing upstream analysis `an-1` preserves `source_sheet_id`.
    let chained = ExternalArchiveZipBuilder::new("Chained Analyses")
        .column_sheet("d-1", "t-1", "y_single", &["ds-1"], "1\n2\n3\n")
        .dataset("ds-1", "Y", &["real"])
        .analysis("an-1", json!({"uid": "an-1", "title": "Transform", "analysisClass": "TRNSFORM", "inputSheets": [{ "uid": "d-1", "title": "Raw" }]}), None, None)
        .analysis("an-2", json!({"uid": "an-2", "title": "Desc of Transform", "analysisClass": "DESCRIPTIVE_STATISTICS", "inputSheets": [{ "uid": "an-1", "title": "Transform" }]}), None, None)
        .build();
    let chain_rep = import_prism_bytes(&chained).unwrap();
    assert_eq!(chain_rep.document.result_sheets.len(), 2);
    assert_eq!(chain_rep.document.result_sheets[0].analysis.source_sheet_id, Some(SheetId::new("d-1")));
    assert_eq!(chain_rep.document.result_sheets[1].analysis.source_sheet_id, Some(SheetId::new("an-1")));
}

#[test]
fn external_archive_lazy_zip_index_exceeds_4096_entries_while_native_limits_and_byte_caps_hold() {
    use curvebook_format::open_project_bytes;
    use curvebook_format::prism::import::{MAX_ARCHIVE_ZIP_ENTRIES, external_archive_zip_limits, import_prism_bytes_with_limits};
    use curvebook_format::zip::{MAX_ZIP_ENTRIES, ZipLimits};

    // Native default entry cap MUST remain 4_096 while external `.prism` raises only the lazy
    // central-directory entry cap to 32_768 with identical cumulative decompressed byte bounds.
    assert_eq!(
        (MAX_ZIP_ENTRIES, ZipLimits::default().max_entries, MAX_ARCHIVE_ZIP_ENTRIES, external_archive_zip_limits().max_entries),
        (4_096, 4_096, 32_768, 32_768)
    );
    assert_eq!(external_archive_zip_limits().max_total_uncompressed_bytes, ZipLimits::default().max_total_uncompressed_bytes);
    assert_eq!(external_archive_zip_limits().max_entry_uncompressed_bytes, ZipLimits::default().max_entry_uncompressed_bytes);

    let mut b = ExternalArchiveZipBuilder::new("Large Multi-Study Archive")
        .format_version("1-6-0")
        .sheet_title("s-1", "Study 1")
        .column_sheet("s-1", "t-1", "y_single", &["ds-1"], "12.5\n25.0\n")
        .dataset("ds-1", "Arm A", &["real"]);
    // Add 4,200 unread opaque digest stubs so total entry count exceeds native MAX_ZIP_ENTRIES (4,096).
    for i in 0..4_200_usize {
        b = b.entry(format!("data/digests/stub-{i:05}.dt"), b"ok".as_slice());
    }
    let entries = b.into_entries();
    let raw_entries: Vec<RawZipEntry<'_>> = entries.iter().map(|(k, v)| RawZipEntry::stored(k.as_bytes(), v.as_slice())).collect();
    let big_zip = build_raw_zip(&raw_entries, b"");

    // 1. `.prism` lazy importer succeeds cleanly across >4,096 entries.
    let rep = import_prism_bytes(&big_zip).unwrap();
    assert_eq!(rep.document.data_sheets.len(), 1);
    let TableArchetype::Column(ref col) = rep.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(
        (col.data_sets[0].cell(0, 0).unwrap().active_number(), col.data_sets[0].cell(1, 0).unwrap().active_number()),
        (Some(12.5), Some(25.0))
    );

    // 2. Native `.curvebook` opener STILL enforces the 4,096-entry ZipLimits::default() cap!
    let native_err = open_project_bytes(&big_zip).unwrap_err();
    assert!(matches!(native_err, FormatError::ZipBomb { .. }), "expected ZipBomb for >4,096 native entries, got {native_err:?}");

    // 3. Cumulative *decompressed* byte cap is still strictly enforced on `.prism` reads!
    let tiny_byte_cap = ZipLimits { max_total_uncompressed_bytes: 64, ..external_archive_zip_limits() };
    let cap_err = import_prism_bytes_with_limits(&big_zip, tiny_byte_cap).unwrap_err();
    assert!(matches!(cap_err, FormatError::ZipBomb { .. }), "expected ZipBomb for decompressed byte cap, got {cap_err:?}");
}

#[test]
fn issue_72_kruskal_wallis_crosswalk_links_statistic_and_pvalue() {
    let has_h = CACHED_SCALAR_LINKS.iter().any(|l| {
        l.foreign_class == "ONE_WAY_ANOVA"
            && l.cached_path == "kruskalWallisTestModel.kruskalWallisTest.statistic"
            && l.curvebook_key == "Kruskal-Wallis H"
    });
    let has_p = CACHED_SCALAR_LINKS.iter().any(|l| {
        l.foreign_class == "ONE_WAY_ANOVA" && l.cached_path == "kruskalWallisTestModel.kruskalWallisTest.pValue.value" && l.curvebook_key == "P value"
    });
    assert!(has_h && has_p, "ONE_WAY_ANOVA crosswalk must link both Kruskal-Wallis H and P value");

    let results = json!({"content": {
        "kruskalWallisTestModel": {
            "kruskalWallisTest": {
                "statistic": 7.2,
                "pValue": { "value": 1.0 / 280.0 }
            }
        }
    }});
    let spec = AnalysisSpec::new(
        "res",
        "src",
        AnalysisKind::OneWayAnova(curvebook_doc::OneWayAnovaSpec {
            method: curvebook_doc::OneWayMethod::KruskalWallis,
            ..curvebook_doc::OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.scalars = vec![
        ResultScalarEntry { key: String::from("Kruskal-Wallis H"), data_set_index: None, value: 7.2, units: None },
        ResultScalarEntry { key: String::from("P value"), data_set_index: None, value: 1.0 / 280.0, units: None },
    ];
    let diag = compare_recomputed_against_cached_results(&rs, "ONE_WAY_ANOVA", &results, 1e-6, 1e-4);
    assert_eq!(diag.compared_count, 2);
    assert!(diag.disagreements.is_empty(), "exact H and P should agree: {:?}", diag.disagreements);
}

#[test]
fn issue_73_two_way_rm_anova_translates_sphericity_method_vc_policy_and_interaction() {
    use curvebook_doc::{FactorialAnovaSpec, RemlZeroVariancePolicy as Zv, RepeatedMeasuresDesign as Rm, RmSphericityCorrection as Sph};

    let translate = |content: serde_json::Value| -> (FactorialAnovaSpec, Vec<String>) {
        let tr = translate_analysis_parameters("TWO_WAY_ANOVA", &json!({ "content": content })).unwrap();
        let AnalysisKind::FactorialAnova(spec) = tr.kind else { panic!("expected FactorialAnova, got {:?}", tr.kind) };
        (spec, tr.blocking_options)
    };

    // 1. RM designs + assumeSphericity: false -> Greenhouse-Geisser (Greenhouse & Geisser 1959).
    for (wire, expected_rm) in [
        ("REPEATED_MEASURES_BY_ROWS", Rm::RowFactorMatched),
        ("REPEATED_MEASURES_BY_COLS", Rm::ColumnFactorMatched),
        ("REPEATED_MEASURES_BY_BOTH_FACTORS", Rm::BothFactorsMatched),
    ] {
        let (s1, b1) = translate(
            json!({"experimentalDesign": wire, "repeatedMeasures": {"method": "OPTIONAL", "assumeSphericity": false, "removeNonPositiveRandomEffects": true}, "options": {"includeInteractionTerm": true}}),
        );
        assert!(b1.is_empty(), "{wire}: {b1:?}");
        assert_eq!(
            (
                s1.repeated_measures,
                s1.sphericity_correction,
                s1.mixed_effects_reml,
                s1.fit_reml_on_missing,
                s1.reml_zero_variance_policy,
                s1.max_interaction_order
            ),
            (expected_rm, Sph::GreenhouseGeisser, false, true, Zv::BoundAtZero, 2)
        );

        let (s2, b2) = translate(
            json!({"experimentalDesign": wire, "repeatedMeasures": {"method": "GLM", "assumeSphericity": true, "removeNonPositiveRandomEffects": false}, "options": {"includeInteractionTerm": false}}),
        );
        assert!(b2.is_empty(), "{wire} GLM: {b2:?}");
        assert_eq!(
            (s2.sphericity_correction, s2.mixed_effects_reml, s2.fit_reml_on_missing, s2.reml_zero_variance_policy, s2.max_interaction_order),
            (Sph::None, false, false, Zv::Unbounded, 1)
        );
    }

    // 2. Explicit REML mode sets mixed_effects_reml = true; unknown method blocks cleanly.
    let (s_reml, b_reml) =
        translate(json!({"experimentalDesign": "REPEATED_MEASURES_BY_ROWS", "repeatedMeasures": {"method": "REML", "assumeSphericity": false}}));
    assert!(b_reml.is_empty() && s_reml.mixed_effects_reml && s_reml.fit_reml_on_missing && s_reml.sphericity_correction == Sph::GreenhouseGeisser);
    assert!(
        !translate(
            json!({"experimentalDesign": "REPEATED_MEASURES_BY_COLS", "repeatedMeasures": {"method": "CUSTOM_UNKNOWN", "assumeSphericity": true}})
        )
        .1
        .is_empty()
    );

    // 3. Ordinary two-way ANOVA ignores RM sphericity/method settings while honoring includeInteractionTerm.
    let (s_ord, b_ord) = translate(
        json!({"experimentalDesign": "ORDINARY_ANOVA", "repeatedMeasures": {"method": "OPTIONAL", "assumeSphericity": false}, "options": {"includeInteractionTerm": false}}),
    );
    assert!(b_ord.is_empty() && s_ord.repeated_measures == Rm::None && s_ord.sphericity_correction == Sph::None && s_ord.max_interaction_order == 1);
}

#[test]
fn issue_81_rebuilds_editable_graphs_across_all_eight_archetypes_and_round_trips() {
    use curvebook_doc::GraphKind;
    use curvebook_format::{REBUILT_GRAPH_WARNING_LABEL, open_project_bytes, save_project_bytes};

    let mut b = ExternalArchiveZipBuilder::new("All Archetypes Rebuilt Graphs")
        .format_version("1-6-1")
        .sheet_attr("g-xy", json!({"title": "Dose Curve", "highlightColor": "#2255AAFF"}))
        .current_sheets(&["g-xy-multi"])
        .xy_sheet("s-xy", "t-xy", "y_single", "dx-xy", &["dy-xy1", "dy-xy2"], "1,10,12\n2,20,25\n")
        .xy_sheet("s-xy2", "t-xy2", "y_single", "dx-xy2", &["dy-xy3"], "1,11\n2,22\n")
        .column_sheet("s-col", "t-col", "y_single", &["dy-c1", "dy-c2"], "5,7\n6,8\n")
        .typed_sheet(
            "s-grp",
            "t-grp",
            "grouped",
            "y_replicates",
            json!({"replicatesCount": 2, "rowTitlesDataSet": "rt-grp"}),
            &["dy-g1"],
            "Day 1,10,12\nDay 2,20,22\n",
        )
        .typed_sheet("s-surv", "t-surv", "survival", "y_single", json!({"xDataSet": "dx-surv"}), &["dy-s1", "dy-s2"], "5,1,\n12,,1\n")
        .typed_sheet(
            "s-cont",
            "t-cont",
            "contingency",
            "y_single",
            json!({"rowTitlesDataSet": "rt-cont"}),
            &["dy-k1", "dy-k2"],
            "Drug,15,5\nPlacebo,4,16\n",
        )
        .typed_sheet(
            "s-pow",
            "t-pow",
            "parts_of_whole",
            "y_single",
            json!({"rowTitlesDataSet": "rt-pow"}),
            &["dy-p1", "dy-p2"],
            "Alpha,30,40\nBeta,70,60\n",
        )
        .typed_sheet("s-nest", "t-nest", "nested", "y_replicates", json!({"replicatesCount": 2}), &["dy-n1"], "1.1,1.3\n1.2,1.4\n")
        .typed_sheet("s-mv", "t-mv", "multivariable", "y_single", json!({}), &["dy-mv1", "dy-mv2"], "25,1.5\n42,2.8\n")
        .real_datasets(&[
            ("dx-xy", "Conc"),
            ("dy-xy1", "Ctrl"),
            ("dy-xy2", "Drug"),
            ("dx-xy2", "Conc"),
            ("dy-xy3", "Batch 2"),
            ("dy-c1", "Arm A"),
            ("dy-c2", "Arm B"),
            ("dx-surv", "Days"),
            ("dy-p1", "Exp 1"),
            ("dy-p2", "Exp 2"),
            ("dy-mv1", "Age"),
            ("dy-mv2", "Marker"),
        ])
        .int_datasets(&[("dy-s1", "Cohort A"), ("dy-s2", "Cohort B"), ("dy-k1", "Yes"), ("dy-k2", "No")])
        .dataset("dy-g1", "Treated", &["real", "real"])
        .dataset("dy-n1", "Group 1", &["real", "real"])
        .str_dataset("rt-grp", "Time")
        .str_dataset("rt-cont", "Outcome")
        .str_dataset("rt-pow", "Slice")
        .graph_with_inputs("g-xy", "Fallback", &["dy-xy1", "dy-xy2"], Some(b"PCFFGRA4opaque_xy"))
        .graph(
            "g-xy-multi",
            json!({"uid": "g-xy-multi", "title": "Overlay Multi-Sheet XY", "highlightColor": "#008844", "inputDataSets": ["dy-xy2", "dy-xy3"]}),
        )
        .entry("graphs/g-xy-multi/data.bin", b"PCFFGRA4opaque_multi".as_slice())
        .sheet_title("g-xy-multi", "Overlay Multi-Sheet XY");
    for (gid, title, inputs) in [
        ("g-xy-subset", "Subset Reordered XY", &["dy-xy2", "dy-xy2"][..]),
        ("g-col", "Column Bars", &["dy-c1", "dy-c2"]),
        ("g-grp", "Grouped Response", &["dy-g1"]),
        ("g-surv", "Kaplan-Meier Cohort", &["dy-s2", "dy-s1"]),
        ("g-cont", "Contingency Counts", &["dy-k1", "dy-k2"]),
        ("g-pow", "Parts Composition", &["dy-p2"]),
        ("g-nest", "Nested Hierarchy", &["dy-n1"]),
        ("g-mv", "Multivariate Scatter", &["dy-mv1", "dy-mv2"]),
    ] {
        b = b.sheet_title(gid, title).graph_with_inputs(gid, title, inputs, Some(b"PCFFGRA4opaque"));
    }
    let zip = b.build();

    let report = import_prism_bytes(&zip).unwrap();
    let doc = &report.document;
    assert_eq!(doc.graph_sheets.len(), 10);
    assert_eq!(doc.active_sheet_id, Some(SheetId::new("g-xy-multi")));

    let expected_kinds = [
        ("g-xy", GraphKind::Xy, "s-xy", vec![("s-xy", 0_usize), ("s-xy", 1)]),
        ("g-xy-subset", GraphKind::Xy, "s-xy", vec![("s-xy", 1)]),
        ("g-xy-multi", GraphKind::Xy, "s-xy", vec![("s-xy", 1), ("s-xy2", 0)]),
        ("g-col", GraphKind::Column, "s-col", vec![("s-col", 0), ("s-col", 1)]),
        ("g-grp", GraphKind::Grouped, "s-grp", vec![("s-grp", 0)]),
        ("g-surv", GraphKind::Survival, "s-surv", vec![("s-surv", 1), ("s-surv", 0)]),
        ("g-cont", GraphKind::Contingency, "s-cont", vec![("s-cont", 0), ("s-cont", 1)]),
        ("g-pow", GraphKind::PartsOfWhole, "s-pow", vec![("s-pow", 1)]),
        ("g-nest", GraphKind::Column, "s-nest", vec![("s-nest", 0)]),
        ("g-mv", GraphKind::MultipleVariables, "s-mv", vec![("s-mv", 0), ("s-mv", 1)]),
    ];
    for (gid, kind, primary, bindings) in expected_kinds {
        let gs = doc.graph_sheet(&SheetId::new(gid)).unwrap_or_else(|| panic!("missing rebuilt graph {gid}"));
        assert!(gs.initialized && gs.spec.kind == kind && gs.spec.primary_source_sheet_id == SheetId::new(primary), "{gid}");
        let actual: Vec<(&str, usize)> = gs.spec.series.iter().map(|s| (s.source_sheet_id.as_str(), s.data_set_index)).collect();
        assert_eq!(actual, bindings, "wrong bound series for {gid}");
        assert!(
            report.warnings.iter().any(|w| {
                w.kind == ImportWarningKind::UnsupportedGraphOrLayout
                    && w.source == format!("graphs/{gid}")
                    && w.message.contains(REBUILT_GRAPH_WARNING_LABEL)
            }),
            "missing rebuilt label warning for {gid}: {:?}",
            report.warnings
        );
    }

    let g_xy = doc.graph_sheet(&SheetId::new("g-xy")).unwrap();
    assert_eq!(
        (g_xy.title.as_str(), g_xy.spec.title.as_str(), g_xy.color_tag),
        ("Dose Curve", "Dose Curve", Some(Rgba8::rgba(0x22, 0x55, 0xAA, 0xFF)))
    );
    assert_eq!(doc.graph_sheet(&SheetId::new("g-xy-multi")).unwrap().color_tag, Some(Rgba8::rgb(0x00, 0x88, 0x44)));

    // All 10 `data.bin` entries must remain unread (never decoded or decompressed).
    assert!(
        report.warnings.iter().any(|w| {
            w.kind == ImportWarningKind::UnsupportedChunk && w.source == "archive/opaque/auxiliary" && w.message.contains("skipped 10 unread")
        }),
        "expected 10 unread data.bin entries, got warnings: {:?}",
        report.warnings
    );

    // Full `.curvebook` save/reopen round-trip preserves every rebuilt graph sheet identically.
    let reopened = open_project_bytes(&save_project_bytes(doc).unwrap()).unwrap();
    assert_eq!(reopened.graph_sheets, doc.graph_sheets);
    assert_eq!(reopened.active_sheet_id, doc.active_sheet_id);
}

#[test]
fn issue_81_imports_floating_notes_preserves_previews_and_warns_on_unresolvable_inputs() {
    use curvebook_doc::GraphAnnotation;
    use curvebook_format::{REBUILT_GRAPH_WARNING_LABEL, open_project_bytes, save_project_bytes};

    let zip = ExternalArchiveZipBuilder::new("Notes Previews and Fallbacks")
        .sheet_titles(&[
            ("g-notes", "Annotated Plot"), ("g-mixed", "Partial Match Plot"),
            ("g-view-only", "Analysis View Only Plot"), ("g-empty", "No Inputs Plot"),
        ])
        .xy_sheet("s-xy", "t-xy", "y_single", "dx-1", &["dy-1"], "0,1\n1,4\n2,9\n")
        .real_datasets(&[("dx-1", "Time"), ("dy-1", "Signal")])
        // Analysis view table (skipped by data importer, so graphs referencing only its dataset cannot rebuild)
        .data_sheet_custom("s-view", json!({"table": {"uid": "t-view", "format": "view", "dataFormat": "text", "dataSets": ["ds-view-only"]}}), None)
        // 1. Rebuilt graph with floatingNotes + preview.png + mediaCollection PNG
        .graph(
            "g-notes",
            json!({
                "uid": "g-notes", "title": "Annotated Plot", "inputDataSets": ["dy-1"],
                "floatingNotes": ["n-rich", "n-plain", "n-empty", "n-missing"],
                "mediaCollection": [{ "representations": [{ "type": "bitmap", "format": "png", "uid": "m-extra" }] }]
            }),
        )
        .entry("graphs/g-notes/preview.png", encode_rgba_png(4, 3))
        .entry("graphs/g-notes/data.bin", b"PCFFGRA4opaque".as_slice())
        .entry("media/m-extra.png", encode_rgba_png(3, 3))
        .graph_note(
            "g-notes",
            "n-rich",
            json!({
                "uid": "n-rich", "isAuto": false, "position": "384;216",
                "screenWidth": { "width": 1920.0, "height": 1080.0 }, "size": { "width": 320.0, "height": 80.0 },
                "text": { "string": "Peak Ca2+ at 37C\rNormalized baseline", "version": 1, "formatting": [{ "range": "7~8", "attributes": { "baseline": "superscript" } }] }
            }),
        )
        .graph_note("g-notes", "n-plain", json!({"uid": "n-plain", "isAuto": true, "position": "-1;-1", "size": {"width": 1000.0, "height": 1000.0}, "text": "2 error bars are clipped at the axis limit."}))
        .graph_note("g-notes", "n-empty", json!({"uid": "n-empty", "position": "-1;-1", "text": "   \r\n  "}))
        // 2. Mixed, 3. View-only + preview.png, 4. Empty inputDataSets
        .graph_with_inputs("g-mixed", "Partial Match Plot", &["dy-1", "ds-view-only", "ds-unknown"], None)
        .graph_with_inputs("g-view-only", "Analysis View Only Plot", &["ds-view-only", "ds-dangling"], Some(b"PCFFGRA4viewonly"))
        .entry("graphs/g-view-only/preview.png", encode_rgba_png(5, 2))
        .graph_with_inputs("g-empty", "No Inputs Plot", &[], None)
        .build();

    let report = import_prism_bytes(&zip).unwrap();
    let doc = &report.document;
    // Preview + media ingestion preserved (3 distinct PNGs); exactly 2 graphs rebuilt (`g-notes`, `g-mixed`).
    assert_eq!((doc.image_assets.len(), doc.graph_sheets.len()), (3, 2));
    let g_notes = doc.graph_sheet(&SheetId::new("g-notes")).unwrap();
    assert!(g_notes.initialized && g_notes.spec.annotations.len() == 2);

    let GraphAnnotation::TextBox { bounds_pt: b0, markdown: m0, bordered: border0 } = &g_notes.spec.annotations[0] else {
        panic!("expected TextBox 0")
    };
    assert!(*border0 && m0.contains("<sup>2+</sup>") && m0.contains('\n') && !m0.contains('\r'), "{m0:?}");
    assert!(b0.x >= 0.0 && b0.y >= 0.0 && b0.width > 0.0 && b0.height > 0.0);
    assert!(b0.x + b0.width <= g_notes.spec.canvas_size_pt.width + 1e-6 && b0.y + b0.height <= g_notes.spec.canvas_size_pt.height + 1e-6);

    let GraphAnnotation::TextBox { bounds_pt: b1, markdown: m1, bordered: border1 } = &g_notes.spec.annotations[1] else {
        panic!("expected TextBox 1")
    };
    assert!(*border1 && m1 == "2 error bars are clipped at the axis limit.");
    assert!(b1.x >= 0.0 && b1.y >= 0.0 && b1.width > 0.0 && b1.height > 0.0 && b1.width <= 220.0 && b1.height <= 96.0, "{b1:?}");
    assert!(b1.x + b1.width <= g_notes.spec.canvas_size_pt.width + 1e-6 && b1.y + b1.height <= g_notes.spec.canvas_size_pt.height + 1e-6);

    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source.contains("n-missing")));
    let warn_for = |src: &str| {
        report
            .warnings
            .iter()
            .find(|w| w.kind == ImportWarningKind::UnsupportedGraphOrLayout && w.source == src)
            .unwrap_or_else(|| panic!("missing {src}"))
    };
    assert!(
        warn_for("graphs/g-notes").message.contains(REBUILT_GRAPH_WARNING_LABEL)
            && warn_for("graphs/g-notes").message.contains("ingested 2 raster preview/media asset(s)")
    );
    assert!(
        warn_for("graphs/g-mixed").message.contains(REBUILT_GRAPH_WARNING_LABEL)
            && warn_for("graphs/g-mixed").message.contains("2 unresolved/non-table input dataset(s) omitted")
    );
    assert!(
        !warn_for("graphs/g-view-only").message.contains(REBUILT_GRAPH_WARNING_LABEL)
            && warn_for("graphs/g-view-only").message.contains("did not resolve to imported data tables")
            && warn_for("graphs/g-view-only").message.contains("ingested 1 raster preview/media asset(s)")
    );
    assert!(
        !warn_for("graphs/g-empty").message.contains(REBUILT_GRAPH_WARNING_LABEL)
            && warn_for("graphs/g-empty").message.contains("no input data sets")
    );

    let reopened = open_project_bytes(&save_project_bytes(doc).unwrap()).unwrap();
    assert_eq!((&reopened.graph_sheets, reopened.image_assets.len()), (&doc.graph_sheets, 3));
}

#[test]
fn issue_81_respects_max_annotations_and_max_sheets_caps_non_fatally() {
    use curvebook_doc::MAX_SHEETS_PER_PROJECT;
    use curvebook_doc::graph::MAX_GRAPH_ANNOTATIONS;
    use curvebook_format::REBUILT_GRAPH_WARNING_LABEL;

    // 1. More than MAX_GRAPH_ANNOTATIONS floating notes on one graph are bounded cleanly at MAX_GRAPH_ANNOTATIONS.
    let note_count = MAX_GRAPH_ANNOTATIONS + 4;
    let note_uids: Vec<String> = (0..note_count).map(|i| format!("n-{i:03}")).collect();
    let mut b = ExternalArchiveZipBuilder::new("Bounded Notes")
        .column_sheet("s-1", "t-1", "y_single", &["ds-1"], "1.0\n2.0\n")
        .dataset("ds-1", "Arm", &["real"])
        .graph("g-1", json!({ "uid": "g-1", "title": "Many Notes", "inputDataSets": ["ds-1"], "floatingNotes": note_uids }));
    for i in 0..note_count {
        b = b.graph_note("g-1", &format!("n-{i:03}"), json!({ "uid": format!("n-{i:03}"), "position": "-1;-1", "text": format!("Note #{i}") }));
    }
    let notes_rep = import_prism_bytes(&b.build()).unwrap();
    assert_eq!(notes_rep.document.graph_sheets.len(), 1);
    assert_eq!(notes_rep.document.graph_sheets[0].spec.annotations.len(), MAX_GRAPH_ANNOTATIONS);
    assert!(notes_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.message.contains("more than")));

    // 2. Exceeding MAX_SHEETS_PER_PROJECT while rebuilding graphs degrades cleanly with a warning instead of failing import.
    let graph_total = MAX_SHEETS_PER_PROJECT + 2;
    let mut b_cap = ExternalArchiveZipBuilder::new("Sheet Cap Graphs").column_sheet("s-1", "t-1", "y_single", &["ds-1"], "3.0\n4.0\n").dataset(
        "ds-1",
        "Arm",
        &["real"],
    );
    for i in 0..graph_total {
        b_cap = b_cap.graph_with_inputs(&format!("g-{i:04}"), &format!("Plot {i}"), &["ds-1"], None);
    }
    let cap_rep = import_prism_bytes(&b_cap.build()).unwrap();
    assert_eq!(cap_rep.document.total_sheet_count(), MAX_SHEETS_PER_PROJECT);
    assert_eq!(cap_rep.document.graph_sheets.len(), MAX_SHEETS_PER_PROJECT - 1);
    let count_warns = |warnings: &[curvebook_format::ImportWarning], needle: &str| {
        warnings.iter().filter(|w| w.kind == ImportWarningKind::UnsupportedGraphOrLayout && w.message.contains(needle)).count()
    };
    assert_eq!(count_warns(&cap_rep.warnings, REBUILT_GRAPH_WARNING_LABEL), MAX_IMPORT_WARNINGS);
    assert_eq!(cap_rep.warnings.len(), MAX_IMPORT_WARNINGS + 1);
    let expected_suppressed = graph_total - MAX_IMPORT_WARNINGS;
    assert!(
        cap_rep.warnings.last().is_some_and(|w| {
            w.kind == ImportWarningKind::MissingMetadata
                && w.source == "import"
                && w.message.contains(&format!("suppressed {expected_suppressed} additional import warning(s)"))
        }),
        "expected suppression summary for {expected_suppressed} warnings, got {:?}",
        cap_rep.warnings.last()
    );

    // 3. When sheet capacity is filled by zero-warning data sheets, all 3 overflow graphs emit explicit
    // "could not be rebuilt" warnings without hitting the warning retention cap.
    let mut b_data_cap = ExternalArchiveZipBuilder::new("Data Cap Graphs").dataset("ds-1", "Arm", &["real"]);
    for i in 0..MAX_SHEETS_PER_PROJECT {
        b_data_cap = b_data_cap.column_sheet(&format!("s-{i:04}"), &format!("t-{i:04}"), "y_single", &["ds-1"], "3.0\n4.0\n");
    }
    for i in 0..3 {
        b_data_cap = b_data_cap.graph_with_inputs(&format!("g-over-{i}"), &format!("Overflow {i}"), &["ds-1"], None);
    }
    let data_cap_rep = import_prism_bytes(&b_data_cap.build()).unwrap();
    assert_eq!(data_cap_rep.document.total_sheet_count(), MAX_SHEETS_PER_PROJECT);
    assert_eq!(data_cap_rep.document.graph_sheets.len(), 0);
    assert_eq!(count_warns(&data_cap_rep.warnings, "could not be rebuilt"), 3);
}

#[test]
fn issue_74_nonlinear_equation_mapping_and_blocking() {
    let translate_eq = |name: &str, def: Option<&str>| {
        let mut eq = json!({ "name": name });
        if let Some(d) = def {
            eq["definition"] = json!(d);
        }
        translate_analysis_parameters("NONLINEAR_REGRESSION", &json!({ "content": { "model": { "equation": eq } } })).unwrap()
    };

    // Mathematically proven built-in equations map cleanly (case- and whitespace-insensitive).
    for (ext_name, expected_id) in [
        ("log(agonist) vs. response -- Variable slope (four parameters)", "log_agonist_vs_response_4pl"),
        ("log(inhibitor) vs. response -- Variable slope (four parameters)", "log_inhibitor_vs_response_4pl"),
        ("log(agonist) vs. response (three parameters)", "log_agonist_vs_response_3pl"),
        ("log(inhibitor) vs. response (three parameters)", "log_inhibitor_vs_response_3pl"),
        ("log(agonist) vs. response -- Find ECanything", "log_agonist_vs_response_ecf"),
        ("[Agonist] vs. response (three parameters)", "agonist_vs_response_3pl"),
        ("[Agonist] vs. response -- Variable slope (four parameters)  ", "agonist_vs_response_4pl"),
        ("[Agonist] vs. normalized response -- Variable slope", "agonist_vs_response_normalized_var"),
        ("[Inhibitor] vs. normalized response -- Variable slope", "inhibitor_vs_response_normalized_var"),
        ("One phase decay", "one_phase_decay"),
        ("One phase association", "one_phase_association"),
        ("One phase exponential association", "classic_one_phase_association"),
        ("Michaelis-Menten", "michaelis_menten"),
        ("One site -- Specific binding", "one_site_specific_binding"),
        ("Hyperbola (X is concentration)", "one_site_specific_binding"),
        ("One site -- Total", "one_site_total_and_ns"),
        ("Dissociation - One phase exponential decay", "dissociation_one_phase"),
        ("Straight line", "straight_line"),
        ("Line", "straight_line"),
        ("Semilog line -- X is log, Y is linear", "semi_log_line"),
        ("Semilog line -- X is linear,  Y is log", "semilog_x_lin_y_log"),
        ("Second order polynomial (quadratic)", "polynomial_2"),
        ("Gaussian", "gaussian"),
        ("Lorentzian (Cauchy)", "lorentzian"),
        ("Linear quadratic survival (Y is percentage)", "linear_quadratic_percent_surviving"),
    ] {
        let tr = translate_eq(ext_name, None);
        assert!(tr.blocking_options.is_empty(), "{ext_name}: {:?}", tr.blocking_options);
        assert!(matches!(&tr.kind, AnalysisKind::NonlinearRegression(nl) if nl.equation_id == expected_id), "{ext_name}: {:?}", tr.kind);
    }

    // Equations with distinct parameterizations, units, or custom formulas stay explicitly blocked.
    for blocked_name in [
        "[Inhibitor] vs. response -- Variable slope (four parameters)",
        "Sigmoidal, 4PL, X is concentration",
        "Association kinetics - Two or more conc. of hot.",
        "Custom User Equation",
    ] {
        let tr = translate_eq(blocked_name, None);
        assert!(
            tr.blocking_options.iter().any(|b| b.contains("unmapped nonlinear equation")),
            "{blocked_name}: expected blocking reason, got {:?}",
            tr.blocking_options
        );
    }
}

#[test]
fn issue_79_transform_expression_translation_and_edge_cases() {
    let make_params = |x_obj: serde_json::Value, y_obj: serde_json::Value| {
        json!({
            "content": {
                "data": { "handleReplicatesAs": "INDIVIDUAL" },
                "calc": {
                    "transformType": "STANDARD",
                    "standardFunction": {
                        "interchangeXY": false,
                        "xTransform": x_obj,
                        "yTransform": y_obj,
                        "handleSDAs": "DELETE"
                    }
                }
            }
        })
    };
    let disabled_x = || json!({"enabled": false, "function": "X*K", "k": "undefined"});
    let disabled_y = || json!({"enabled": false, "function": "Y*K", "kSameForAll": true, "k": "undefined", "kList": []});

    // 1. Table-driven coverage of all mapped Y-axis expressions, whitespace/case variants, and
    //    assignment prefixes (plus inactive X-axis ignored even with `k: "undefined"`).
    let y_cases: &[(&str, serde_json::Value, MathTransformPreset)] = &[
        ("Y/K", json!(100.0), MathTransformPreset::LinearScale { slope: 0.01, intercept: 0.0 }),
        (" y / k ", json!(4.0), MathTransformPreset::LinearScale { slope: 0.25, intercept: 0.0 }),
        ("Y = Y / K", json!(-2.0), MathTransformPreset::LinearScale { slope: -0.5, intercept: 0.0 }),
        ("Y*K", json!(100.0), MathTransformPreset::LinearScale { slope: 100.0, intercept: 0.0 }),
        ("k * y", json!(0.0), MathTransformPreset::LinearScale { slope: 0.0, intercept: 0.0 }),
        ("Y+K", json!(36.5), MathTransformPreset::LinearScale { slope: 1.0, intercept: 36.5 }),
        ("K + Y", json!(-12.25), MathTransformPreset::LinearScale { slope: 1.0, intercept: -12.25 }),
        ("Y-K", json!(5.0), MathTransformPreset::LinearScale { slope: 1.0, intercept: -5.0 }),
        ("K-Y", json!(100.0), MathTransformPreset::LinearScale { slope: -1.0, intercept: 100.0 }),
        ("-Y", json!("undefined"), MathTransformPreset::LinearScale { slope: -1.0, intercept: 0.0 }),
        ("1/Y", json!("undefined"), MathTransformPreset::Reciprocal),
        ("LOG10(Y)", json!("undefined"), MathTransformPreset::Log10),
        (" log10( y ) ", json!("undefined"), MathTransformPreset::Log10),
        ("LOG2(Y)", json!("undefined"), MathTransformPreset::Log2),
        ("LN(Y)", json!("undefined"), MathTransformPreset::Ln),
        ("10^Y", json!("undefined"), MathTransformPreset::Exp10),
        ("10^(Y)", json!("undefined"), MathTransformPreset::Exp10),
        ("EXP(Y)", json!("undefined"), MathTransformPreset::Exp),
        ("E^Y", json!("undefined"), MathTransformPreset::Exp),
        ("SQRT(Y)", json!("undefined"), MathTransformPreset::Sqrt),
        ("Y^2", json!("undefined"), MathTransformPreset::Square),
        ("Y*Y", json!("undefined"), MathTransformPreset::Square),
        ("LOGIT(Y)", json!("undefined"), MathTransformPreset::Logit),
        ("PROBIT(Y)", json!("undefined"), MathTransformPreset::Probit),
        ("ARCSIN(SQRT(Y))", json!("undefined"), MathTransformPreset::ArcsinSqrt),
        ("ASIN(SQRT(Y))", json!("undefined"), MathTransformPreset::ArcsinSqrt),
        ("MULTIPLY", json!(2.5), MathTransformPreset::LinearScale { slope: 2.5, intercept: 0.0 }),
        ("DIVIDE", json!(8.0), MathTransformPreset::LinearScale { slope: 0.125, intercept: 0.0 }),
        ("ADD", json!(3.0), MathTransformPreset::LinearScale { slope: 1.0, intercept: 3.0 }),
        ("SUBTRACT", json!(7.0), MathTransformPreset::LinearScale { slope: 1.0, intercept: -7.0 }),
    ];
    for (expr, k_val, expected_preset) in y_cases {
        let params = make_params(disabled_x(), json!({"enabled": true, "function": expr, "kSameForAll": true, "k": k_val, "kList": []}));
        let tr = translate_analysis_parameters("TRNSFORM", &params).unwrap();
        assert!(tr.blocking_options.is_empty(), "expr={expr:?} unexpectedly blocked: {:?}", tr.blocking_options);
        let AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, error_propagation, asymmetric_ci_policy, .. }) = tr.kind
        else {
            panic!("expected Transform::Math for {expr:?}, got {:?}", tr.kind);
        };
        assert_eq!(x_transform, None, "expr={expr:?}");
        assert_eq!(y_transform, Some(*expected_preset), "expr={expr:?}");
        assert_eq!(error_propagation, ErrorPropagationMode::ReplicateEndpoints);
        assert_eq!(asymmetric_ci_policy, AsymmetricCiTransformPolicy::Omit);
    }

    // 2. Table-driven X-axis expressions and simultaneous X + Y transforms (Lineweaver-Burk `1/X` & `1/Y`).
    let x_cases: &[(&str, serde_json::Value, MathTransformPreset)] = &[
        ("LOG10(X)", json!("undefined"), MathTransformPreset::Log10),
        ("X = log10( x )", json!("undefined"), MathTransformPreset::Log10),
        ("LOG2(X)", json!("undefined"), MathTransformPreset::Log2),
        ("LN(X)", json!("undefined"), MathTransformPreset::Ln),
        ("10^X", json!("undefined"), MathTransformPreset::Exp10),
        ("EXP(X)", json!("undefined"), MathTransformPreset::Exp),
        ("1/X", json!("undefined"), MathTransformPreset::Reciprocal),
        ("X*K", json!(1000.0), MathTransformPreset::LinearScale { slope: 1000.0, intercept: 0.0 }),
        ("X/K", json!(10.0), MathTransformPreset::LinearScale { slope: 0.1, intercept: 0.0 }),
        ("X+K", json!(2.0), MathTransformPreset::LinearScale { slope: 1.0, intercept: 2.0 }),
        ("X-K", json!(2.0), MathTransformPreset::LinearScale { slope: 1.0, intercept: -2.0 }),
        ("K-X", json!(2.0), MathTransformPreset::LinearScale { slope: -1.0, intercept: 2.0 }),
        ("-X", json!("undefined"), MathTransformPreset::LinearScale { slope: -1.0, intercept: 0.0 }),
        ("SQRT(X)", json!("undefined"), MathTransformPreset::Sqrt),
        ("X^2", json!("undefined"), MathTransformPreset::Square),
    ];
    for (expr, k_val, expected_preset) in x_cases {
        let params = make_params(json!({"enabled": true, "function": expr, "k": k_val}), disabled_y());
        let tr = translate_analysis_parameters("TRNSFORM", &params).unwrap();
        assert!(tr.blocking_options.is_empty(), "x expr={expr:?} blocked: {:?}", tr.blocking_options);
        assert!(matches!(
            tr.kind,
            AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform: Some(xp), y_transform: None, .. }) if xp == *expected_preset
        ));
    }

    let both = make_params(
        json!({"enabled": true, "function": "1/X", "k": "undefined"}),
        json!({"enabled": true, "function": "1/Y", "kSameForAll": true, "k": "undefined", "kList": []}),
    );
    let tr_both = translate_analysis_parameters("TRNSFORM", &both).unwrap();
    assert!(tr_both.blocking_options.is_empty());
    assert!(matches!(
        tr_both.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: Some(MathTransformPreset::Reciprocal),
            y_transform: Some(MathTransformPreset::Reciprocal),
            ..
        })
    ));

    // 3. Blocking cases: zero/non-invertible K, missing/non-finite K, per-column K, wrong-axis &
    //    unmapped expressions, and unsupported transform options.
    let y_tr = |v: serde_json::Value| make_params(disabled_x(), v);
    let x_tr = |v: serde_json::Value| make_params(v, disabled_y());
    let blocking_cases: &[(&str, serde_json::Value, &str)] = &[
        ("Y/K K=0", y_tr(json!({"enabled": true, "function": "Y/K", "kSameForAll": true, "k": 0.0, "kList": []})), "divisor"),
        ("X/K K=0", x_tr(json!({"enabled": true, "function": "X/K", "k": 0.0})), "divisor"),
        ("Y/K subnormal", y_tr(json!({"enabled": true, "function": "Y/K", "kSameForAll": true, "k": 1e-320, "kList": []})), "divisor"),
        ("Y/K undef K", y_tr(json!({"enabled": true, "function": "Y/K", "kSameForAll": true, "k": "undefined", "kList": []})), "constant `k`"),
        ("Y*K missing K", y_tr(json!({"enabled": true, "function": "Y*K", "kSameForAll": true, "kList": []})), "constant `k`"),
        ("Y+K null K", y_tr(json!({"enabled": true, "function": "Y+K", "kSameForAll": true, "k": null, "kList": []})), "constant `k`"),
        ("MULTIPLY NaN", y_tr(json!({"enabled": true, "function": "MULTIPLY", "k": "NaN"})), "constant `k`"),
        (
            "kSameForAll false",
            y_tr(json!({"enabled": true, "function": "Y/K", "kSameForAll": false, "k": 10.0, "kList": [10.0, 20.0]})),
            "kSameForAll",
        ),
        ("non-empty kList", y_tr(json!({"enabled": true, "function": "Y*K", "kSameForAll": true, "k": 10.0, "kList": [10.0, 20.0]})), "kList"),
        (
            "unmapped K/Y",
            y_tr(json!({"enabled": true, "function": "K/Y", "kSameForAll": true, "k": 10.0, "kList": []})),
            "unmapped transform function",
        ),
        (
            "unmapped Y/X",
            y_tr(json!({"enabled": true, "function": "Y/X", "kSameForAll": true, "k": "undefined", "kList": []})),
            "unmapped transform function",
        ),
        ("wrong axis LOG10(Y) on X", x_tr(json!({"enabled": true, "function": "LOG10(Y)", "k": "undefined"})), "unmapped transform function"),
        ("wrong axis EXP(X) on Y", y_tr(json!({"enabled": true, "function": "EXP(X)", "k": "undefined"})), "unmapped transform function"),
        ("both disabled", make_params(disabled_x(), disabled_y()), "no transform enabled"),
        (
            "interchangeXY",
            json!({"content": {"calc": {"transformType": "STANDARD", "standardFunction": {"interchangeXY": true, "xTransform": {"enabled": true, "function": "LOG10(X)"}, "yTransform": {"enabled": false}}}}}),
            "interchangeXY",
        ),
        (
            "handleReplicatesAs MEAN",
            json!({"content": {"data": {"handleReplicatesAs": "MEAN"}, "calc": {"transformType": "STANDARD", "standardFunction": {"xTransform": {"enabled": false}, "yTransform": {"enabled": true, "function": "LOG10(Y)"}}}}}),
            "handleReplicatesAs",
        ),
        (
            "non-standard type",
            json!({"content": {"calc": {"transformType": "USER_DEFINED", "standardFunction": {"xTransform": {"enabled": false}, "yTransform": {"enabled": true, "function": "LOG10(Y)"}}}}}),
            "non-standard transformType",
        ),
    ];
    for (label, params, expected_substr) in blocking_cases {
        let tr = translate_analysis_parameters("TRNSFORM", params).unwrap();
        assert!(
            tr.blocking_options.iter().any(|b| b.contains(expected_substr)),
            "case `{label}` expected blocking containing `{expected_substr}`, got {:?}",
            tr.blocking_options
        );
    }
}

#[test]
fn issue_74_nonlinear_constraints_initials_ranges_weighting_outliers_convergence_and_comparison() {
    use curvebook_doc::{
        ConvergenceStrictness, FitMethod, IdentifiabilityMode, ModelComparisonMethod, ModelComparisonQuestion, OutlierHandling, ParameterScope,
        ReplicateFitMode, WeightingScheme, WeightingSource,
    };

    let tr = translate_analysis_parameters(
        "NONLINEAR_REGRESSION",
        &json!({"content": {
            "model": {
                "equation": {"name": "log(inhibitor) vs. response -- Variable slope (four parameters)"},
                "constraints": {
                    "Bottom": {"type": "CONST", "value": 0.0}, "Top": {"type": "BETWEEN", "min": 50.0, "max": 120.0},
                    "LogIC50": {"type": "SHARE"}, "HillSlope": {"type": "LESS", "value": -0.5}
                },
                "initialValues": {
                    "Top": [{"dataSet": 0, "isAuto": false, "value": 100.0}, {"dataSet": 1, "isAuto": false, "value": 100.0}],
                    "HillSlope": [{"dataSet": 0, "isAuto": false, "value": -1.5}],
                    "LogIC50": [{"dataSet": 0, "isAuto": true, "value": 99.0}]
                }
            },
            "data": {"handleReplicatesAs": "AVERAGE", "range": {
                "minX": {"enabled": true, "value": -9.0}, "maxX": {"enabled": true, "value": -3.0},
                "minY": {"enabled": false, "value": "undefined"}, "maxY": {"enabled": true, "value": 150.0}
            }},
            "method": {
                "fittingMethod": "LS", "weighting": {"type": "1/Y^2", "k": 2.0},
                "outliers": {"method": "ELIMINATE", "q": 2.5, "outputCleanedData": true},
                "convergence": {"criteriaType": "MEDIUM", "switchToStrictCriteria": false, "maxIterations": 100000}
            },
            "confidence": {"ciMethod": "WALD", "calcSE": true, "ambiguityTestMethod": "PAR_DEPENDENCY"},
            "interpolation": {"enabled": true},
            "modelComparison": {"type": "CONSTRAINED_PARAMETER", "method": "STAT_TEST", "preferUnambiguousFit": true, "options": {"parameterName": "HillSlope", "hypoteticalValue": -1.0}}
        }}),
    )
    .unwrap();
    let AnalysisKind::NonlinearRegression(spec) = tr.kind else { panic!("expected NonlinearRegression") };
    assert!(tr.blocking_options.is_empty(), "{:?}", tr.blocking_options);
    let rule = |name: &str| spec.parameter_rules.iter().find(|r| r.name == name).unwrap();
    assert_eq!(rule("Bottom").scope, ParameterScope::Constant(0.0));
    assert_eq!(rule("Top").lower_bound, Some(50.0));
    assert_eq!(rule("Top").upper_bound, Some(120.0));
    assert_eq!(rule("Top").initial_override, Some(100.0));
    assert_eq!(rule("LogIC50").scope, ParameterScope::SharedGlobal);
    assert_eq!(rule("LogIC50").initial_override, None);
    // External `HillSlope < -0.5` & initial `-1.5` negate cleanly to CurveBook `HillSlope > +0.5` & initial `+1.5`.
    assert_eq!(rule("HillSlope").lower_bound, Some(0.5));
    assert_eq!(rule("HillSlope").upper_bound, None);
    assert_eq!(rule("HillSlope").initial_override, Some(1.5));
    assert_eq!(
        (spec.replicate_fit_mode, spec.x_range_filter, spec.y_range_filter),
        (ReplicateFitMode::RowMeansOnly, Some((Some(-9.0), Some(-3.0))), Some((None, Some(150.0))))
    );
    assert_eq!((spec.weighting, spec.weighting_source), (WeightingScheme::RelativeSquare, WeightingSource::PredictedY));
    assert_eq!(
        (spec.method, spec.outlier_handling, spec.emit_cleaned_data_tab),
        (FitMethod::RoutOutlierElimination { fdr_q_percent: 2.5 }, OutlierHandling::Eliminate, true)
    );
    assert_eq!((spec.max_iters, spec.convergence_strictness), (curvebook_doc::NonlinearFitSpec::HARD_MAX_ITERS, ConvergenceStrictness::Medium));
    assert_eq!(
        (spec.profile_likelihood_ci, spec.show_standard_errors, spec.identifiability_mode),
        (false, Some(true), Some(IdentifiabilityMode::IdentifyAmbiguousFits))
    );
    assert!(spec.interpolate_unknowns && spec.prefer_well_defined_fit);
    assert_eq!(
        (spec.comparison_method, spec.comparison_question),
        (
            Some(ModelComparisonMethod::ExtraSumOfSquaresF),
            Some(ModelComparisonQuestion::ParameterEqualsTheoretical { param: "HillSlope".into(), theoretical_value: 1.0 })
        )
    );
}

#[test]
fn issue_74_nonlinear_shared_bounds_renames_and_unsupported_option_blocking() {
    use curvebook_doc::{
        ConvergenceStrictness, IdentifiabilityMode, ModelComparisonMethod, ModelComparisonQuestion, OutlierHandling, ParameterScope, WeightingScheme,
        WeightingSource,
    };

    let nl_of = |content: serde_json::Value| {
        let tr = translate_analysis_parameters("NONLINEAR_REGRESSION", &json!({"content": content})).unwrap();
        let AnalysisKind::NonlinearRegression(spec) = tr.kind.clone() else { panic!("expected NonlinearRegression") };
        (spec, tr.blocking_options)
    };

    // Intrinsic positive floor preservation (`GREATER 0.0` on `Km` leaves `lower_bound: None`), plus `SH_GREATER`, `SH_LESS`,
    // `CONST_DS_TITLE`, `SHARED_PARAMETERS`, `MEDIUM` + `switchToStrictCriteria: true`, and `1/Y^K`.
    let (spec_mm, blk_mm) = nl_of(json!({
        "model": {"equation": {"name": "Michaelis-Menten"}, "constraints": {"Km": {"type": "SH_GREATER", "value": 0.0}, "Vmax": {"type": "SH_LESS", "value": 500.0}}},
        "method": {"weighting": {"type": "1/Y^K", "k": 1.5}, "outliers": {"method": "COUNT", "q": 1.0}, "convergence": {"criteriaType": "MEDIUM", "switchToStrictCriteria": true, "maxIterations": 500}},
        "confidence": {"ambiguityTestMethod": "CONDITION_NUMBER"},
        "modelComparison": {"type": "SHARED_PARAMETERS", "method": "AICC", "options": {"sharedParameters": ["Km"]}}
    }));
    assert!(blk_mm.is_empty(), "{blk_mm:?}");
    let km = spec_mm.parameter_rules.iter().find(|r| r.name == "Km").unwrap();
    let vmax = spec_mm.parameter_rules.iter().find(|r| r.name == "Vmax").unwrap();
    assert_eq!(
        (&km.scope, km.lower_bound, &vmax.scope, vmax.upper_bound),
        (&ParameterScope::SharedGlobal, None, &ParameterScope::SharedGlobal, Some(500.0))
    );
    assert_eq!(
        (spec_mm.weighting, spec_mm.weighting_source, spec_mm.outlier_handling),
        (WeightingScheme::GeneralPowerY(1.5), WeightingSource::PredictedY, OutlierHandling::IdentifyAndCountOnly)
    );
    assert_eq!(
        (spec_mm.max_iters, spec_mm.convergence_strictness, spec_mm.identifiability_mode),
        (500, ConvergenceStrictness::Strict, Some(IdentifiabilityMode::IdentifyUnstableParameters))
    );
    assert_eq!(
        (spec_mm.comparison_method, spec_mm.comparison_question),
        (Some(ModelComparisonMethod::Aicc), Some(ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: vec!["Km".into()] }))
    );

    let (spec_title, blk_title) = nl_of(
        json!({"model": {"equation": {"name": "One phase decay"}, "constraints": {"Plateau": {"type": "CONST_DS_TITLE"}}}, "confidence": {"ambiguityTestMethod": "NONE"}}),
    );
    assert!(
        blk_title.is_empty()
            && spec_title.parameter_rules[0].scope == ParameterScope::ColumnTitleConstant
            && spec_title.identifiability_mode == Some(IdentifiabilityMode::ReportAll)
    );

    // Parameter renames (`A`/`B` -> `Alpha`/`Beta`) resolve through constraints too.
    let (spec_lq, blk_lq) = nl_of(
        json!({"model": {"equation": {"name": "Linear quadratic survival (Y is percentage)"}, "constraints": {"A": {"type": "GREATER", "value": 0.01}, "B": {"type": "CONST", "value": 0.0}}}}),
    );
    assert!(
        blk_lq.is_empty()
            && spec_lq.parameter_rules.iter().any(|r| r.name == "Alpha" && r.lower_bound == Some(0.01))
            && spec_lq.parameter_rules.iter().any(|r| r.name == "Beta" && r.scope == ParameterScope::Constant(0.0))
    );

    // Unsupported, divergent, or malformed options MUST explicitly block live translation.
    let eq = json!({"name": "Straight line"});
    for (label, content) in [
        ("unknown constraint", json!({"model": {"equation": eq, "constraints": {"Slope": {"type": "EXOTIC"}}}})),
        ("unknown param", json!({"model": {"equation": eq, "constraints": {"NoSuchParam": {"type": "CONST", "value": 1.0}}}})),
        (
            "divergent initials",
            json!({"model": {"equation": eq, "initialValues": {"Slope": [{"isAuto": false, "value": 1.0}, {"isAuto": false, "value": 2.0}]}}}),
        ),
        (
            "inverted range",
            json!({"model": {"equation": eq}, "data": {"range": {"minX": {"enabled": true, "value": 10.0}, "maxX": {"enabled": true, "value": 2.0}}}}),
        ),
        ("unknown weighting", json!({"model": {"equation": eq}, "method": {"weighting": {"type": "CUSTOM_WEIGHT"}}})),
        ("ROUT non-LS", json!({"model": {"equation": eq}, "method": {"fittingMethod": "ROBUST", "outliers": {"method": "ELIMINATE", "q": 1.0}}})),
        ("invalid ROUT q", json!({"model": {"equation": eq}, "method": {"outliers": {"method": "ELIMINATE", "q": 99.0}}})),
        ("unknown conv", json!({"model": {"equation": eq}, "method": {"convergence": {"criteriaType": "ULTRA"}}})),
        ("unknown ambiguity", json!({"model": {"equation": eq}, "confidence": {"ambiguityTestMethod": "MAGIC"}})),
        ("unsupported cmp", json!({"model": {"equation": eq}, "modelComparison": {"type": "DIFFERENT_EQUATION"}})),
    ] {
        assert!(!nl_of(content).1.is_empty(), "{label}: expected blocking reason");
    }
}

#[test]
fn issue_74_nonlinear_crosswalk_model1_only_and_inhibitor_hill_slope_sign() {
    use curvebook_doc::NonlinearFitSpec;

    let nl_sheet = |eq_id: &str, items: &[(&str, f64)]| {
        let mut rs = ResultSheet::new(
            AnalysisSpec::new("res-nl", "src-xy", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new(eq_id)))).unwrap(),
        )
        .unwrap();
        rs.scalars = items.iter().map(|&(k, v)| ResultScalarEntry { key: k.into(), data_set_index: Some(0), value: v, units: None }).collect();
        rs
    };
    let model = |name: &str, title: &str, params: serde_json::Value| json!({"id": {"col": {"idx": 0}, "model": {"name": name, "title": title}}, "value": {"parameters": params}});

    // 1. `Model 2` (competing comparison model) must never pollute `Model 1` cached comparisons.
    let results_two = json!({"content": {"models": {
        "m1": model("Model 1", "One phase decay", json!({"Span": {"p1": {"value": {"estimate": 0.6848}}}, "K": {"p2": {"value": {"estimate": 0.25}}}})),
        "m2": model("Model 2", "One phase decay", json!({"Span": {"p1": {"value": {"estimate": 0.9999}}}, "K": {"p2": {"value": {"estimate": 0.99}}}})),
    }}});
    let diag_decay = compare_recomputed_against_cached_results(
        &nl_sheet("one_phase_decay", &[("Span", 0.6848), ("K", 0.25)]),
        "NONLINEAR_REGRESSION",
        &results_two,
        1e-6,
        1e-3,
    );
    assert_eq!((diag_decay.compared_count, diag_decay.disagreements.len()), (2, 0));

    // 2. External `log(inhibitor) 4PL` compares `HillSlope` strictly against `-cached`.
    let results_inh = json!({"content": {"models": {"m1": model("Model 1", "log(inhibitor) vs. response -- Variable slope (four parameters)", json!({"LogIC50": {"p1": {"value": {"estimate": -6.5}}}, "HillSlope": {"p2": {"value": {"estimate": -1.4}}}}))}}});
    let diag_ok = compare_recomputed_against_cached_results(
        &nl_sheet("log_inhibitor_vs_response_4pl", &[("LogIC50", -6.5), ("HillSlope", 1.4)]),
        "NONLINEAR_REGRESSION",
        &results_inh,
        1e-6,
        1e-3,
    );
    assert_eq!((diag_ok.compared_count, diag_ok.disagreements.len()), (2, 0));
    let diag_bad = compare_recomputed_against_cached_results(
        &nl_sheet("log_inhibitor_vs_response_4pl", &[("LogIC50", -6.5), ("HillSlope", -1.4)]),
        "NONLINEAR_REGRESSION",
        &results_inh,
        1e-6,
        1e-3,
    );
    assert_eq!(diag_bad.compared_count, 2);
    assert_eq!(diag_bad.disagreements.len(), 1);
    assert_eq!(diag_bad.disagreements[0].key.as_str(), "HillSlope");

    // 3. Agonist 4PL keeps exact signed `HillSlope` comparison (opposite sign MUST disagree).
    let results_ag = json!({"content": {"models": {"m1": model("Model 1", "log(agonist) vs. response -- Variable slope (four parameters)", json!({"HillSlope": {"p1": {"value": {"estimate": 1.4}}}}))}}});
    let diag_ag_bad = compare_recomputed_against_cached_results(
        &nl_sheet("log_agonist_vs_response_4pl", &[("HillSlope", -1.4)]),
        "NONLINEAR_REGRESSION",
        &results_ag,
        1e-6,
        1e-3,
    );
    assert_eq!((diag_ag_bad.compared_count, diag_ag_bad.disagreements.len()), (1, 1));
}

#[test]
fn issue_79_transform_cached_view_table_crosswalk_verification() {
    use curvebook_format::prism::schema::ArchiveIdIndex;
    use curvebook_format::zip::{ZipIndex, ZipLimits, ZipReadOptions};

    // Build a synthetic external archive with an XY source sheet (2 replicates per dataset) and
    // a `TRNSFORM` (`1/X` & `1/Y`) whose cached 3-hop `result_sheets` view table holds the exact
    // reciprocal values for selected dataset index 1.
    let archive_bytes = ExternalArchiveZipBuilder::new("Transform Crosswalk")
        .register_data_uid("s-in")
        .analysis(
            "an-tr",
            json!({
                "uid": "an-tr", "analysisClass": "TRNSFORM", "isAllDataAnalyzed": false,
                "inputSheets": [{"uid": "s-in"}], "inputDataSets": [{"uid": "ds-b"}],
                "resultSheets": [{"uid": "rs-tr", "title": "Transformed data"}]
            }),
            None,
            None,
        )
        .analysis_result_sheet("an-tr", "rs-tr", json!({ "uid": "rs-tr", "dataSheet": "s-view" }))
        .json_entry(
            "data/sheets/s-view/sheet.json",
            json!({
                "uid": "s-view",
                "table": {
                    "uid": "t-view", "format": "view", "dataFormat": "y_replicates", "replicatesCount": 2,
                    "rowTitlesDataSet": "rt-view", "xDataSetFormat": "y_single", "xDataSet": "x-view", "dataSets": ["ds-view-b"]
                }
            }),
        )
        .dataset("ds-view-b", "B", &["real", "real"])
        // CSV order: [rowTitle, X=1/X, Y_rep0=1/Y, Y_rep1=1/Y]
        .entry("data/tables/t-view/data.csv", b"r1,0.5,0.1,0.05\nr2,0.25,0.2,\n".as_slice())
        .build();

    let mut zip_index = ZipIndex::from_bytes_with_options(&archive_bytes, ZipLimits::default(), ZipReadOptions::external_interop()).unwrap();
    let id_index = ArchiveIdIndex::from_zip_index(&zip_index);
    let sheet_val: serde_json::Value = serde_json::from_slice(&zip_index.read_entry("analyses/an-tr/sheet.json").unwrap().unwrap()).unwrap();
    let cached = load_cached_transform_table(&mut zip_index, &id_index, "an-tr", sheet_val.as_object().unwrap()).unwrap().unwrap();
    assert_eq!(cached.finite_value_count(), 5);

    // Construct matching recomputed `ResultSheet` (`analyzable_data` keeps all 2 input datasets,
    // with dataset index 1 holding the exact transformed values).
    let mut xy = XyTable {
        x_title: String::from("X"),
        x_mode: XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
        x_subcolumn_titles: Vec::new(),
        x_display_decimals: None,
        x_cells: vec![vec![Cell::number(0.5)], vec![Cell::number(0.25)]].into(),
        row_titles: vec![String::from("r1"), String::from("r2")],
        row_titles_expanded: true,
        y_subcolumn_mode: SubcolumnMode::RawReplicates(2),
        data_sets: vec![DataSetColumn::new("A (unselected)", 2, 2).unwrap(), DataSetColumn::new("B", 2, 2).unwrap()],
    };
    xy.data_sets[1].cells = vec![vec![Cell::number(0.1), Cell::number(0.05)], vec![Cell::number(0.2), Cell::empty()]].into();
    let recomputed_ds = DataSheet::new("diag-res", "Transformed", TableArchetype::Xy(xy)).unwrap();
    let spec = AnalysisSpec::new(
        "diag-res",
        "s-in",
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: Some(MathTransformPreset::Reciprocal),
            y_transform: Some(MathTransformPreset::Reciprocal),
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::Omit,
        }),
    )
    .unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.analyzable_data = Some(recomputed_ds);
    assert_eq!(count_analyzable_finite_cells(&rs), 5);

    let row = find_analysis_mapping("TRNSFORM").unwrap();
    let diag = compare_recomputed_transform_against_cached_table(&rs, &cached, &[1], row.absolute_tolerance, row.relative_tolerance);
    assert_eq!(diag.compared_count, 5);
    assert!(diag.disagreements.is_empty(), "unexpected disagreements: {:?}", diag.disagreements);
    assert_eq!(diag.compared_by_key.get("TransformedX"), Some(&2));
    assert_eq!(diag.compared_by_key.get("TransformedY"), Some(&3));

    // Perturb one recomputed Y cell and verify the crosswalk reports a structured disagreement.
    if let Some(ref mut ds) = rs.analyzable_data
        && let TableArchetype::Xy(ref mut t) = ds.archetype
    {
        t.data_sets[1].cells[0][0] = Cell::number(0.15);
    }
    let diag_bad = compare_recomputed_transform_against_cached_table(&rs, &cached, &[1], row.absolute_tolerance, row.relative_tolerance);
    assert_eq!(diag_bad.compared_count, 5);
    assert_eq!(diag_bad.disagreements.len(), 1);
    assert_eq!(diag_bad.disagreements[0].key, "TransformedY");
    assert_eq!(diag_bad.disagreements[0].data_set_index, Some(1));
}

#[test]
fn prism_replicate_ranges_and_cell_attributes_avoid_oom_and_bound_budget() {
    use curvebook_format::prism::schema::ExternalDataSetJson;

    // 1. Out-of-bounds replicate range indices (>= MAX_SUBCOLUMNS) must be ignored and
    //    huge row ranges across 512 replicates must NOT clone 512x BTreeSets or OOM.
    //    Use an exact `0~511` x `0~999999` dataset only after compact representation is in place,
    //    and first verify that excessive disjoint `cellAttributes` range entries exceed the
    //    archive budget cleanly when imported.
    let mut many_ranges = Vec::new();
    for i in 0..70_000_usize {
        many_ranges.push((i * 2).to_string());
    }
    let huge_disjoint_rows = many_ranges.join(",");
    let doc_json = br#"{"sheets":{"data":["sh-budget"]}}"#;
    let sheet_json = br#"{"uid":"sh-budget","title":"Budget","table":{"uid":"tb-budget","format":"column","dataSets":["ds-budget"]}}"#;
    let ds_budget_json = format!(
        r#"{{"title":"Y","replicates":[{{"valueType":"real","cellAttributes":[{{"rows":"{huge_disjoint_rows}","attributes":["EXCLUDED"]}}]}}]}}"#
    );
    let zip = build_zip_entries(&[
        ("document.json", doc_json),
        ("data/sheets/sh-budget/sheet.json", sheet_json),
        ("data/tables/tb-budget/data.csv", b"1\n2\n3\n"),
        ("data/sets/ds-budget.json", ds_budget_json.as_bytes()),
    ]);
    let err = import_prism_bytes(&zip).unwrap_err();
    assert!(matches!(err, FormatError::ZipBomb { .. }), "expected FormatError::ZipBomb on excessive disjoint cellAttributes ranges, got {err:?}");

    // 2. Verify compact `ExternalDataSetJson::from_json` handles `0~511` x `0~999999` cleanly
    //    with accurate membership and drops out-of-range replicate indices (`600~605`).
    let compact_val = json!({
        "title": "X",
        "replicate ranges": [
            {
                "range": "0~511",
                "replicate": {
                    "valueType": "real",
                    "cellAttributes": [{ "rows": "0~999999", "attributes": ["EXCLUDED", "CENSORED"] }]
                }
            },
            {
                "range": "600~605",
                "replicate": {
                    "valueType": "real",
                    "cellAttributes": [{ "rows": "0~10", "attributes": ["EXCLUDED"] }]
                }
            }
        ]
    });
    let parsed = ExternalDataSetJson::from_json(&compact_val).unwrap();
    assert_eq!(parsed.replicates.len(), curvebook_doc::MAX_SUBCOLUMNS);
    assert!(parsed.replicates[0].excluded_rows.contains(&0));
    assert!(parsed.replicates[511].excluded_rows.contains(&999_999));
    assert!(parsed.replicates[511].censored_rows.contains(&500_000));
    assert!(!parsed.replicates[0].excluded_rows.contains(&1_000_000));
}

#[test]
fn prism_rich_text_overlapping_runs_stay_linear_and_preserve_markup() {
    use std::time::Instant;

    // 1. Overlapping runs preserve exact markup semantics (bold + italic + superscript + subscript,
    //    `start~end`, `start,len`, and single-index syntax).
    let mixed = json!({
        "string": "IC50 = 10x2",
        "formatting": [
            { "range": "0~3", "attributes": { "bold": true } },
            { "range": "2,2", "attributes": { "baseline": "subscript" } },
            { "range": "9", "attributes": { "italic": true } },
            { "range": "10~10", "attributes": { "baseline": "superscript" } }
        ]
    });
    let (markup, plain) = curvebook_format::prism::parse_rich_text_value(&mixed);
    assert_eq!(plain, "IC50 = 10x2");
    assert_eq!(markup, "<b>IC</b><b><sub>50</sub></b> = 10<i>x</i><sup>2</sup>");

    // 2. Adversarial overlapping formatting runs (`50_000`-char string x `10_000` full-span runs)
    //    must complete in linear time (well under 1s) instead of O(|formatting| * |string|).
    let text = "a".repeat(50_000);
    let runs: Vec<serde_json::Value> = (0..10_000).map(|_| json!({ "range": "0~50000", "attributes": { "bold": true } })).collect();
    let hostile = json!({ "string": text, "formatting": runs });
    let start = Instant::now();
    let (out_markup, out_plain) = curvebook_format::prism::parse_rich_text_value(&hostile);
    let elapsed = start.elapsed();
    assert_eq!(out_plain.len(), 50_000);
    assert_eq!(out_markup, format!("<b>{out_plain}</b>"));
    assert!(elapsed.as_secs_f64() < 1.0, "parse_rich_text_value took {elapsed:?} on overlapping runs (expected linear time)");
}

#[test]
fn prism_cached_transform_table_rejects_excessive_3d_cell_product() {
    use curvebook_format::prism::schema::ArchiveIdIndex;
    use curvebook_format::zip::{ZipIndex, ZipLimits, ZipReadOptions};

    // 256 datasets x 256 replicates x 20 rows = 1,310,720 cells (> 1,000,000 cap).
    // Also test the full 256 x 256 x 10,000 = 655,360,000 cells (~10.5 GiB pre-fix) payload.
    let ds_uids: Vec<String> = (0..256).map(|i| format!("ds-{i}")).collect();
    let view_sheet = json!({
        "uid": "view-dos",
        "table": {
            "uid": "tbl-dos",
            "format": "view",
            "replicatesCount": 256,
            "dataSets": ds_uids
        }
    });
    let view_sheet_bytes = serde_json::to_vec(&view_sheet).unwrap();
    let analysis_sheet = json!({ "preferredResultSheet": "rs-dos" });
    let rs_json = json!({ "dataSheet": "view-dos" });
    let rs_bytes = serde_json::to_vec(&rs_json).unwrap();
    let csv_small_over = "\n".repeat(20);
    let zip_small_over = build_zip_entries(&[
        ("analyses/an-dos/result_sheets/rs-dos.json", &rs_bytes),
        ("data/sheets/view-dos/sheet.json", &view_sheet_bytes),
        ("data/tables/tbl-dos/data.csv", csv_small_over.as_bytes()),
    ]);
    let mut zip_index = ZipIndex::from_bytes_with_options(&zip_small_over, ZipLimits::default(), ZipReadOptions::external_interop()).unwrap();
    let id_index = ArchiveIdIndex::from_zip_index(&zip_index);
    let err = load_cached_transform_table(&mut zip_index, &id_index, "an-dos", analysis_sheet.as_object().unwrap()).unwrap_err();
    assert!(matches!(err, FormatError::ZipBomb { .. }), "expected FormatError::ZipBomb on 256x256x20 cached transform table, got {err:?}");

    // Full 256 x 256 x 10,000 (~10.5 GiB pre-fix) payload must also fail fast without allocating.
    let csv_10k = "\n".repeat(10_000);
    let zip_10k = build_zip_entries(&[
        ("analyses/an-dos/result_sheets/rs-dos.json", &rs_bytes),
        ("data/sheets/view-dos/sheet.json", &view_sheet_bytes),
        ("data/tables/tbl-dos/data.csv", csv_10k.as_bytes()),
    ]);
    let mut zip_index_10k = ZipIndex::from_bytes_with_options(&zip_10k, ZipLimits::default(), ZipReadOptions::external_interop()).unwrap();
    let id_index_10k = ArchiveIdIndex::from_zip_index(&zip_index_10k);
    let err_10k = load_cached_transform_table(&mut zip_index_10k, &id_index_10k, "an-dos", analysis_sheet.as_object().unwrap()).unwrap_err();
    assert!(matches!(err_10k, FormatError::ZipBomb { .. }), "expected FormatError::ZipBomb on 256x256x10000 cached transform table, got {err_10k:?}");
}

#[test]
fn prism_multiplicity_fixes_no_correction_two_way_means_design_dunn_and_thresholds() {
    use curvebook_doc::{FactorialAnovaSpec, FactorialComparisonFamilyMode, MultiplicityMethod, OneWayAnovaSpec};

    let all_vs_all = || json!({"type": "ALL_VS_ALL"});
    // 1. Two-way ALL_VS_ALL maps meansDesignType, blocks COMPARE_CELLS & missing meansDesignType & DUNN.
    let two_way_ok = translate_analysis_parameters(
        "TWO_WAY_ANOVA",
        &prism_post_test_params(
            "ORDINARY_ANOVA",
            Some("COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SEPARATE_FAMILIES"),
            all_vs_all(),
            json!({ "type": "NO_CORRECTION", "statistical": { "options": { "significanceLevel": 0.01 } } }),
        ),
    )
    .unwrap();
    assert!(two_way_ok.blocking_options.is_empty(), "{:?}", two_way_ok.blocking_options);
    assert_eq!(two_way_ok.confidence_level.map(|c| c.percent()), Some(99.0));
    let AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity, control_factor, comparison_family_mode, .. }) = two_way_ok.kind else {
        panic!("expected FactorialAnova");
    };
    assert_eq!(
        (multiplicity.method, control_factor, comparison_family_mode),
        (MultiplicityMethod::FisherLsd, Some(1), FactorialComparisonFamilyMode::PerSliceFamilies)
    );
    assert!((multiplicity.threshold - 0.01).abs() < 1e-12);

    for (md, test) in [(Some("COMPARE_CELLS"), "TUKEY"), (Some("COMPARE_COLUMNS"), "DUNN"), (None, "TUKEY")] {
        let p = prism_post_test_params("ORDINARY_ANOVA", md, all_vs_all(), prism_stat_mc(test, None, None));
        assert!(!translate_analysis_parameters("TWO_WAY_ANOVA", &p).unwrap().blocking_options.is_empty(), "expected blocking for {md:?}/{test}");
    }

    // 2. FDR Q option and invalid thresholds.
    let fdr_q = translate_analysis_parameters(
        "ONE_WAY_ANOVA",
        &prism_post_test_params("ORDINARY_ANOVA", None, all_vs_all(), prism_fdr_mc("TWO_STAGE_BKY", Some(0.1), None)),
    )
    .unwrap();
    assert!(fdr_q.blocking_options.is_empty());
    let AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity: fdr_mult, .. }) = fdr_q.kind else { panic!() };
    assert!((fdr_mult.threshold - 0.1).abs() < 1e-12);

    let bad_alpha = translate_analysis_parameters(
        "ONE_WAY_ANOVA",
        &prism_post_test_params("ORDINARY_ANOVA", None, all_vs_all(), prism_stat_mc("TUKEY", Some(1.5), None)),
    )
    .unwrap();
    assert!(!bad_alpha.blocking_options.is_empty());

    // 3. T1C-2: `.prism` corpus writes `fdr.options.discoveryLevel` as percent in (0, 100); divide by 100.
    for pct in [1.0_f64, 5.0, 10.0] {
        let tr = translate_analysis_parameters(
            "ONE_WAY_ANOVA",
            &prism_post_test_params("ORDINARY_ANOVA", None, all_vs_all(), prism_fdr_mc("TWO_STAGE_BKY", None, Some(pct))),
        )
        .unwrap();
        assert!(tr.blocking_options.is_empty(), "pct={pct}: {:?}", tr.blocking_options);
        let AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity: mult, .. }) = tr.kind else { panic!() };
        assert!((mult.threshold - pct / 100.0).abs() < 1e-12, "expected Q={}, got {}", pct / 100.0, mult.threshold);
    }

    for bad_pct in [0.0_f64, 100.0, -5.0] {
        let tr = translate_analysis_parameters(
            "ONE_WAY_ANOVA",
            &prism_post_test_params("ORDINARY_ANOVA", None, all_vs_all(), prism_fdr_mc("TWO_STAGE_BKY", None, Some(bad_pct))),
        )
        .unwrap();
        assert!(!tr.blocking_options.is_empty(), "expected blocking for invalid discoveryLevel={bad_pct}");
    }
}

#[test]
fn prism_crosswalk_matches_rm_f_treatment_two_way_custom_titles_and_inhibitor_4pl_def() {
    use curvebook_doc::{
        AnalysisSpec, FactorialAnovaSpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, ResultProvenance, ResultScalarEntry, ResultSheet, SheetId,
    };
    use curvebook_format::extract_cached_analysis_reference_with_params;

    let sc = |k: &str, ds: Option<usize>, v: f64| ResultScalarEntry { key: k.into(), data_set_index: ds, value: v, units: None };

    // 1. One-way RM uses "F (treatment)".
    let mut rm_spec = AnalysisSpec::new(
        "res-rm",
        "data-1",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    rm_spec.id = SheetId::new("res-rm");
    let mut rm_rs = ResultSheet::new_imported(rm_spec, "prism", "ONE_WAY_ANOVA", "test").unwrap();
    rm_rs.provenance = ResultProvenance::Computed;
    rm_rs.scalars = vec![sc("F (treatment)", None, 8.5), sc("P value", None, 0.01)];
    let rm_cached = json!({"content": {"repeatedMeasuresGlmAnovaModel": {"anovaTable": {"colFactor": {"fTest": {"f": 8.5, "pValue": {"value": 0.01}}}, "residual": {"ms": 999.0}}}}});
    let rm_diag = compare_recomputed_against_cached_results(&rm_rs, "ONE_WAY_ANOVA", &rm_cached, 1e-9, 1e-6);
    assert_eq!(rm_diag.compared_count, 2, "{:?}", rm_diag.disagreements);
    assert!(rm_diag.disagreements.is_empty(), "{:?}", rm_diag.disagreements);

    // 2. Two-way ANOVA with custom row_factor_title ("Dose").
    let mut tw_rs =
        ResultSheet::new(AnalysisSpec::new("res-tw", "data-1", AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).unwrap()).unwrap();
    tw_rs.scalars = vec![
        sc("Dose: F", None, 4.0),
        sc("Dose: P", None, 0.02),
        sc("Treatment: F", None, 9.0),
        sc("Treatment: P", None, 0.001),
        sc("Dose × Treatment: F", None, 2.0),
        sc("Dose × Treatment: P", None, 0.25),
        sc("MS residual", None, 1.5),
    ];
    let tw_cached = json!({"content": {"ordinaryAnovaModel": {"anovaTable": {
        "rowFactor": {"fTest": {"f": 4.0, "pValue": {"value": 0.02}}}, "colFactor": {"fTest": {"f": 9.0, "pValue": {"value": 0.001}}},
        "rowFactorVsColFactor": {"fTest": {"f": 2.0, "pValue": {"value": 0.25}}}, "residual": {"ms": 1.5}
    }}}});
    let tw_diag = compare_recomputed_against_cached_results(&tw_rs, "TWO_WAY_ANOVA", &tw_cached, 1e-9, 1e-6);
    assert_eq!(tw_diag.compared_count, 7, "{:?}", tw_diag.disagreements);
    assert!(tw_diag.disagreements.is_empty(), "{:?}", tw_diag.disagreements);

    // 3. (x-logic50) equation definition does NOT negate HillSlope in reference.
    let params = json!({"content": {"model": {"equation": {"name": "log(inhibitor) vs. response -- Variable slope (four parameters)", "definition": "Y = Bottom + (Top - Bottom)/(1+10^((X-LogIC50)*HillSlope))"}}}});
    let results = json!({"content": {"models": {"m1": {"id": {"model": {"name": "Model 1", "title": "log(inhibitor) vs. response -- Variable slope (four parameters)"}, "col": {"idx": 0}}, "value": {"parameters": {"HillSlope": {"s": {"value": {"estimate": -1.4}}}}}}}}});
    let ref_pos = extract_cached_analysis_reference_with_params("NONLINEAR_REGRESSION", Some(&params), &results);
    assert!(!ref_pos.negate_inhibitor_4pl_hill_slope);
    let nl_rs = ResultSheet {
        scalars: vec![sc("HillSlope", Some(0), -1.4)],
        ..ResultSheet::new(
            AnalysisSpec::new(
                "res-nl",
                "data-1",
                AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_inhibitor_vs_response_4pl"))),
            )
            .unwrap(),
        )
        .unwrap()
    };
    let nl_diag = compare_recomputed_against_reference(&nl_rs, &ref_pos, 1e-9, 1e-6);
    assert_eq!(nl_diag.compared_count, 1, "{:?}", nl_diag.disagreements);
    assert!(nl_diag.disagreements.is_empty(), "{:?}", nl_diag.disagreements);
}

#[test]
fn prism_auc_outliers_blocking_and_writer_fidelity_regression_checks() {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, GroupedTable, InfoConstant, InfoSheet, NestedTable, ProjectDocument,
        SubcolumnMode, TableArchetype, XColumnMode, XyTable,
    };
    use curvebook_format::prism::parse_archive_color;
    use curvebook_palette::Rgba8;

    // FI-11 + N3-3 blocking checks:
    for auc_bad in [
        json!({"content": {"calc": {"peak": {"height": {"minimumAmplitudePercentage": 10.0}}}}}),
        json!({"content": {"data": {"handleReplicatesAs": "SUB_COLUMN"}}}),
        json!({"content": {"calc": {"baseline": {"useSpecificValue": true, "value": "undefined"}}}}),
        json!({"content": {"calc": {"peak": {"includeNegativePeaks": true}}}}),
        json!({"content": {"calc": {"peak": {"width": {"minimumXUnitCount": 2.0}}}}}),
    ] {
        let tr = translate_analysis_parameters("AREA_UNDER_CURVE", &auc_bad).unwrap();
        assert!(!tr.blocking_options.is_empty(), "AUC must block {auc_bad}");
        assert_eq!(tr.verification, AnalysisVerificationStatus::Unverified);
    }
    for out_bad in [json!({"content": {"calc": {"method": "ROUT", "q": -1.0}}}), json!({"content": {"calc": {"method": "GRUBBS", "alpha": 1.2}}})] {
        let tr = translate_analysis_parameters("IDENTIFY_OUTLIERS", &out_bad).unwrap();
        assert!(!tr.blocking_options.is_empty(), "Outliers must block {out_bad}");
        assert_eq!(tr.verification, AnalysisVerificationStatus::Unverified);
    }

    // E-2: rgba(..., 1) means opaque 255.
    assert_eq!(parse_archive_color("rgba(220, 38, 38, 1)"), Some(Rgba8::rgb(220, 38, 38)));

    // DELTA-core-1..3 + FI-13 + FI-14 + E-5 + E-6 round-trip checks:
    let mut doc = ProjectDocument::new("Custom Export Title").unwrap();
    let mut xy = XyTable::new_with_x_mode(XColumnMode::DateOrElapsedTime { unit_label: String::from("Hours") }, SubcolumnMode::Single, 1, 1).unwrap();
    xy.x_display_decimals = None;
    xy.data_sets[0].display_decimals = None;
    xy.data_sets[0].subcolumn_titles = vec![String::from("Rep1")];
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.data_sets[0].cells[0][0] = Cell::number(10.0);
    doc.add_data_sheet(DataSheet::new("xy1", "TimeXY", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 1, 1).unwrap();
    grp.row_factor_title = String::from("Dose Factor");
    grp.data_sets[0].cells[0] = vec![Cell::number(4.0)];
    doc.add_data_sheet(DataSheet::new("g1", "Grp", TableArchetype::Grouped(grp)).unwrap()).unwrap();

    let mut col_star = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
    col_star.data_sets[0].cells[0][0] = Cell::text("WT*");
    doc.add_data_sheet(DataSheet::new("c1", "StarText", TableArchetype::Column(col_star)).unwrap()).unwrap();

    let mut nest = NestedTable::new(2, 2, 1).unwrap();
    nest.groups[1].subcolumn_titles = vec![String::from("U1"), String::from("U2"), String::from("U3"), String::from("U4")];
    nest.groups[1].cells[0] = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)];
    doc.add_data_sheet(DataSheet::new("n1", "Nest", TableArchetype::Nested(nest)).unwrap()).unwrap();

    let mut info = InfoSheet::new_preseeded("i1", "Meta").unwrap();
    info.constants.push(InfoConstant::new("Conc", ConstantValue::Text(String::from("0042")), Some(String::from("uM"))).unwrap());
    info.linked_data_sheets = vec![SheetId::new("xy1"), SheetId::new("g1")];
    doc.add_info_sheet(info).unwrap();

    let exp = export_prism_bytes(&doc).unwrap();
    assert!(exp.warnings.iter().any(|w| w.message.contains("Custom Export Title")));
    assert!(exp.warnings.iter().any(|w| w.message.contains("dropped units `uM`")));
    let unrep = exp.preflight.group(curvebook_format::ExportDroppedKind::UnrepresentableTableFeatures).expect("expected preflight unrep group");
    assert!(unrep.items.iter().any(|item| item.contains("Meta") && item.contains("Grp")));
    assert!(exp.warnings.iter().any(|w| w.source == "table_features" && w.kind == ImportWarningKind::UnsupportedChunk));

    let re = import_prism_bytes(&exp.bytes).unwrap();
    let TableArchetype::Xy(re_xy) = &re.document.data_sheets[0].archetype else { panic!() };
    assert_eq!(re_xy.x_display_decimals, None);
    assert_eq!(re_xy.data_sets[0].display_decimals, None);
    let TableArchetype::Grouped(re_grp) = &re.document.data_sheets[1].archetype else { panic!() };
    assert_eq!(re_grp.row_factor_title, "Dose Factor");
    let TableArchetype::Column(re_col) = &re.document.data_sheets[2].archetype else { panic!() };
    assert_eq!(re_col.data_sets[0].cell(0, 0), Some(&Cell::text("WT*")));
    let TableArchetype::Nested(re_nest) = &re.document.data_sheets[3].archetype else { panic!() };
    assert_eq!(re_nest.groups[1].biological_unit_count(), 4);
    assert_eq!(re_nest.groups[1].cells[0][3], Cell::number(4.0));

    // DELTA-core-2: Info-only doc emits currentSheetType="Info".
    let mut info_only = ProjectDocument::new("Info Only").unwrap();
    info_only.add_info_sheet(InfoSheet::new_preseeded("i-only", "Only Info").unwrap()).unwrap();
    let info_exp = export_prism_bytes(&info_only).unwrap();
    let info_zip = ZipArchive::from_bytes(&info_exp.bytes).unwrap();
    let info_doc_json: serde_json::Value = serde_json::from_slice(info_zip.get("document.json").unwrap()).unwrap();
    assert_eq!(info_doc_json["uiSettings"]["currentSheetType"], "Info");

    // E-4: resolve_view_column_headers respects dataset-level series X and multi-subcolumn Y width.
    let e4_zip = ExternalArchiveZipBuilder::untitled()
        .format_version("1-6-0")
        .analysis("an1", json!({"uid": "an1", "analysisClass": "CUSTOM", "preferredResultSheet": "rs1"}), None, None)
        .analysis_result_sheet("an1", "rs1", json!({"uid": "rs1", "name": "Result", "dataSheet": "v1"}))
        .json_entry("data/sheets/v1/sheet.json", json!({"uid": "v1", "flags": ["ANALYSIS_VIEW"], "table": {"uid": "t1", "format": "view", "dataFormat": "y_replicates", "replicatesCount": 2, "xDataSet": "xs", "dataSets": ["ys"]}}))
        .dataset_json("xs", json!({"title": "GenX", "format": "series", "replicates": [{"valueType": "real"}]}))
        .dataset("ys", "GroupA", &["real", "real"])
        .entry("data/tables/t1/data.csv", b"10,20\n".as_slice())
        .build();
    let e4_rep = import_prism_bytes(&e4_zip).unwrap();
    assert_eq!(e4_rep.document.result_sheets[0].tabs[0].column_headers, vec!["GroupA (1)", "GroupA (2)"]);
}

#[test]
fn experimental_archive_writer_emits_verified_decimals_multivar_timespan_nested_richtext_and_notes() {
    use curvebook_doc::{FloatingNote, NoteId, RectPt, VariableRole};

    let mut doc = ProjectDocument::new("Verified Writer Fixes").unwrap();

    // 1. Column MeanSdN with floats + pure integers + rich-text title + yellow floating note.
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 2, 2).unwrap();
    col.data_sets[0].title = String::from("<b>IC<sub>50</sub></b> (uM)");
    col.data_sets[0].cells[0] = vec![Cell::number(100.0), Cell::number(2.5), Cell::number(12.0)];
    col.data_sets[0].cells[1] = vec![Cell::number(110.0), Cell::number(3.25), Cell::number(12.0)];
    col.data_sets[1].title = String::from("PureInt");
    col.data_sets[1].cells[0] = vec![Cell::number(10.0), Cell::number(2.0), Cell::number(5.0)];
    col.data_sets[1].cells[1] = vec![Cell::number(20.0), Cell::number(4.0), Cell::number(5.0)];
    let mut col_sheet = DataSheet::new("s-col", "Summary", TableArchetype::Column(col)).unwrap();
    col_sheet.floating_notes.push(FloatingNote {
        id: NoteId::new("n1"),
        fill_color: Rgba8::rgb(255, 244, 179),
        bounds_pt: RectPt { x: -20.0, y: 80.0, width: 260.0, height: 140.0 },
        minimized: true,
        body_markdown: String::from("**PASS FLOATING NOTE**\nSample µ1"),
    });
    doc.add_data_sheet(col_sheet).unwrap();

    // 2. MultipleVariables with categorical text + continuous float columns.
    let mut mv = MultipleVariablesTable::new(2, 5).unwrap();
    mv.variables[0].title = String::from("Genotype");
    mv.variables[0].role = VariableRole::Categorical;
    mv.variables[0].cells = vec![
        Cell::text("001"),
        Cell::text("1"),
        Cell { value: CellValue::Text(String::from("NA")), excluded: true },
        Cell { value: CellValue::Number(2.0), excluded: true },
        Cell::empty(),
    ]
    .into();
    mv.variables[1].title = String::from("Score");
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[1].cells = vec![Cell::number(88.5), Cell::number(72.0), Cell::number(91.2), Cell::empty(), Cell::empty()].into();
    doc.add_data_sheet(DataSheet::new("s-mv", "MultiVar", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    // 3. XY timeSpan in Minutes -> hh:mm:ss CSV round-trip.
    let mut xy_time =
        XyTable::new_with_x_mode(XColumnMode::DateOrElapsedTime { unit_label: String::from("Minutes") }, SubcolumnMode::Single, 1, 3).unwrap();
    xy_time.x_cells[0][0] = Cell::number(0.0);
    xy_time.x_cells[1][0] = Cell::number(15.0);
    xy_time.x_cells[2][0] = Cell::number(90.5);
    xy_time.data_sets[0].cells[0][0] = Cell::number(5.0);
    xy_time.data_sets[0].cells[1][0] = Cell::number(10.0);
    xy_time.data_sets[0].cells[2][0] = Cell::number(15.0);
    doc.add_data_sheet(DataSheet::new("s-time", "TimeSpan", TableArchetype::Xy(xy_time)).unwrap()).unwrap();

    // 4. Nested with per-group subcolumn titles + float cells.
    let mut nest = NestedTable::new(2, 2, 2).unwrap();
    nest.groups[0].title = String::from("Control");
    nest.groups[0].subcolumn_titles = vec![String::from("BIO_1"), String::from("BIO_2")];
    nest.groups[0].cells[0] = vec![Cell::number(3.1), Cell::number(3.9)];
    nest.groups[1].title = String::from("Treated");
    nest.groups[1].subcolumn_titles = vec![String::from("BIO_3"), String::from("BIO_4")];
    nest.groups[1].cells[0] = vec![Cell::number(6.2), Cell::number(6.8)];
    doc.add_data_sheet(DataSheet::new("s-nest", "Nested", TableArchetype::Nested(nest)).unwrap()).unwrap();

    let exp = export_prism_bytes(&doc).unwrap();
    assert_verified_writer_wire_details(&exp.bytes);

    // Round-trip checks through CurveBook's importer.
    let re = import_prism_bytes(&exp.bytes).unwrap();
    let TableArchetype::Column(re_col) = &re.document.data_sheets[0].archetype else { panic!() };
    assert_eq!(re_col.data_sets[0].title, "<b>IC</b><b><sub>50</sub></b> (uM)");
    let [note] = re.document.data_sheets[0].floating_notes.as_slice() else { panic!("missing imported floating note") };
    let original = &doc.data_sheets[0].floating_notes[0];
    assert_eq!(note.body_markdown, original.body_markdown);
    assert_eq!(note.bounds_pt, original.bounds_pt);
    assert_eq!(note.fill_color, original.fill_color);
    assert!(note.minimized);

    let TableArchetype::MultipleVariables(re_mv) = &re.document.data_sheets[1].archetype else { panic!() };
    assert_eq!(re_mv.variables[0].role, VariableRole::Categorical);
    let TableArchetype::MultipleVariables(original_mv) = &doc.data_sheets[1].archetype else { panic!() };
    assert_eq!(re_mv.variables[0].cells, original_mv.variables[0].cells);
    assert_eq!(re_mv.variables[1].display_decimals, Some(1));

    let TableArchetype::Xy(re_time) = &re.document.data_sheets[2].archetype else { panic!() };
    assert_eq!(re_time.x_value_at(0), Some(0.0));
    assert_eq!(re_time.x_value_at(1), Some(15.0));
    assert_eq!(re_time.x_value_at(2), Some(90.5));

    let TableArchetype::Nested(re_nest) = &re.document.data_sheets[3].archetype else { panic!() };
    assert_eq!(re_nest.groups[0].subcolumn_titles, vec!["BIO_1", "BIO_2"]);
    assert_eq!(re_nest.groups[1].subcolumn_titles, vec!["BIO_3", "BIO_4"]);
}

fn assert_verified_writer_wire_details(bytes: &[u8]) {
    let archive = ZipArchive::from_bytes(bytes).unwrap();
    let j = |p: &str| serde_json::from_slice::<serde_json::Value>(archive.get(p).unwrap()).unwrap();
    let doc_json = j("document.json");
    let uid = |i: usize| doc_json["sheets"]["data"][i].as_str().unwrap();
    let sheet_j = |i: usize| j(&format!("data/sheets/{}/sheet.json", uid(i)));
    let ds_j = |s: &serde_json::Value, i: usize| j(&format!("data/sets/{}.json", s["table"]["dataSets"][i].as_str().unwrap()));

    // Sheet 0: MeanSdN decimals + integer N + non-overlapping rich-text + yellow FloatingNote.
    let s0 = sheet_j(0);
    let note = j(&format!("data/sheets/{}/floating_notes/{}.json", uid(0), s0["floatingNotes"][0].as_str().unwrap()));
    assert_eq!(
        (&note["@class"], &note["color"], &note["text"]["string"]),
        (&json!("FloatingNote"), &json!("yellow"), &json!("**PASS FLOATING NOTE**\nSample µ1"))
    );
    let ds0 = ds_j(&s0, 0);
    assert!(ds0["replicates"][0].get("decimalsLength").is_none());
    assert_eq!(ds0["replicates"][1]["decimalsLength"], json!(2));
    assert_eq!(ds0["replicates"][2]["valueType"], json!("int"));
    assert_eq!(
        (
            &ds0["title"]["string"],
            &ds0["title"]["formatting"][0]["range"],
            &ds0["title"]["formatting"][1]["range"],
            &ds0["title"]["formatting"][1]["attributes"]["baseline"],
            &ds0["title"]["formatting"][2]["range"]
        ),
        (&json!("IC50 (uM)"), &json!("0~1"), &json!("2~3"), &json!("subscript"), &json!("4~8"))
    );

    // Sheet 1: MultipleVariables uses VariableDataSet + categories + non-NUMERIC cellAttributes.
    let mv0 = ds_j(&sheet_j(1), 0);
    assert_eq!(
        (&mv0["@class"], &mv0["currentType"], &mv0["textsCount"], &mv0["categories"][0]["name"], &mv0["categories"][1]["name"]),
        (&json!("VariableDataSet"), &json!("categorical"), &json!(3), &json!("001"), &json!("1"))
    );
    assert_eq!(
        (&mv0["replicates"][0]["cellAttributes"][0], &mv0["replicates"][0]["cellAttributes"][1]),
        (&json!({"rows": "0~1", "attributes": []}), &json!({"rows": "2", "attributes": ["EXCLUDED"]}))
    );

    // Sheet 2: timeSpan writes hh:mm:ss CSV tokens.
    let t2_csv = archive.get_utf8(&format!("data/tables/{}/data.csv", sheet_j(2)["table"]["uid"].as_str().unwrap())).unwrap().unwrap();
    assert_eq!(t2_csv.lines().collect::<Vec<_>>(), vec!["0:00:00,5", "0:15:00,10", "1:30:30,15"]);

    // Sheet 3: Nested emits DATASETS_USES_OWN_TITLES + subColumnTitleType=default + text_replicates + inferred float decimals.
    let s3 = sheet_j(3);
    assert_eq!(s3["subColumnTitleType"], json!("default"));
    assert_eq!(s3["flags"], json!(["HIDE_ROW_TITLES", "DATASETS_USES_OWN_TITLES"]));
    assert_eq!(j(&format!("data/sets/{}.json", s3["table"]["subcolumnTitlesDataSet"].as_str().unwrap()))["format"], "text_replicates");
    assert_eq!(ds_j(&s3, 0)["replicates"][0]["decimalsLength"], 1);
}

#[test]
fn archive_writer_preserves_elapsed_values_that_exceed_timespan_precision() {
    let mut doc = ProjectDocument::new("Untitled Project").unwrap();
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::DateOrElapsedTime { unit_label: String::from("Milliseconds") }, SubcolumnMode::Single, 1, 4).unwrap();
    xy.x_title = String::from("Elapsed");
    xy.x_cells[0][0] = Cell::number(0.1);
    xy.x_cells[1][0] = Cell::number(0.4);
    xy.x_cells[2][0] = Cell { value: CellValue::Number(-0.5), excluded: true };
    xy.x_cells[3][0] = Cell::number(2.0);
    doc.add_data_sheet(DataSheet::new("trace", "Fast trace", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let preflight = curvebook_format::preflight_archive_export(&doc);
    let exported = curvebook_format::export_prism_bytes(&doc).unwrap();
    assert_eq!(exported.preflight, preflight);
    assert_eq!(preflight.total_dropped_count(), 1);
    assert!(preflight.dropped[0].items[0].contains("Fast trace"));
    assert!(preflight.dropped[0].items[0].contains("millisecond precision"));
    assert_eq!(exported.warnings.len(), 1);
    assert_eq!(exported.warnings[0].kind, ImportWarningKind::UnsupportedChunk);

    let imported = import_prism_bytes(&exported.bytes).unwrap();
    let TableArchetype::Xy(original) = &doc.data_sheets[0].archetype else { panic!() };
    let TableArchetype::Xy(restored) = &imported.document.data_sheets[0].archetype else { panic!() };
    assert_eq!(restored.x_cells, original.x_cells);
    assert_eq!(restored.x_title, "Elapsed (Milliseconds)");
}

#[test]
fn archive_writer_reports_each_omitted_info_sheet_link_in_preflight() {
    let mut doc = ProjectDocument::new("Untitled Project").unwrap();
    for (id, title) in [("a", "Assay A"), ("b", "Assay B"), ("c", "Assay C")] {
        let table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
        doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(table)).unwrap()).unwrap();
    }
    let mut info = InfoSheet::new_preseeded("protocol", "Protocol").unwrap();
    info.linked_data_sheets = ["a", "b", "c"].into_iter().map(SheetId::new).collect();
    doc.add_info_sheet(info).unwrap();

    let preflight = curvebook_format::preflight_archive_export(&doc);
    let exported = curvebook_format::export_prism_bytes(&doc).unwrap();
    assert_eq!(exported.preflight, preflight);
    assert_eq!(preflight.total_dropped_count(), 2);
    let items = &preflight.dropped[0].items;
    assert!(items[0].contains("Protocol") && items[0].contains("Assay B"));
    assert!(items[1].contains("Protocol") && items[1].contains("Assay C"));

    let imported = import_prism_bytes(&exported.bytes).unwrap();
    assert_eq!(imported.document.info_sheets[0].linked_data_sheets, vec![imported.document.data_sheets[0].id.clone()]);
}

#[test]
fn archive_reader_skips_unscoped_and_malformed_floating_notes() {
    let archive = ExternalArchiveZipBuilder::untitled()
        .data_sheet_custom(
            "sheet",
            json!({
                "floatingNotes": ["good", "other", "invalid", "good"],
                "table": { "uid": "t", "format": "column", "dataFormat": "y_single", "dataSets": ["y"] }
            }),
            Some(("t", b"10\n")),
        )
        .dataset("y", "Y", &["real"])
        .json_entry("data/sheets/sheet/floating_notes/good.json", json!({ "text": "Included" }))
        .json_entry("data/sheets/other_sheet/floating_notes/other.json", json!({ "text": "Different sheet" }))
        .entry("data/sheets/sheet/floating_notes/invalid.json", b"{".as_slice())
        .build();

    let imported = import_prism_bytes(&archive).unwrap();
    let [note] = imported.document.data_sheets[0].floating_notes.as_slice() else { panic!("expected exactly one resolved note") };
    assert_eq!(note.body_markdown, "Included");
    assert!(imported.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.message.contains("`other`")));
    assert!(imported.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source.ends_with("/invalid.json")));
}

#[test]
fn archive_writer_shares_max_decimals_across_x_errorbar_replicates() {
    let mut doc = ProjectDocument::new("Untitled Project").unwrap();

    // 1. X has 1 decimal place (1.0, 2.5, 5.0) while Err. Bar has 2 (0.15, 0.25, 0.5).
    let mut xy_mixed = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd }, SubcolumnMode::Single, 1, 3).unwrap();
    xy_mixed.x_cells =
        vec![vec![Cell::number(1.0), Cell::number(0.15)], vec![Cell::number(2.5), Cell::number(0.25)], vec![Cell::number(5.0), Cell::number(0.5)]]
            .into();
    xy_mixed.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::number(30.0)]].into();
    doc.add_data_sheet(DataSheet::new("s-mixed", "Mixed X Err", TableArchetype::Xy(xy_mixed)).unwrap()).unwrap();

    // 2. Integer X with finer Err. Bar (3 decimals).
    let mut xy_int_x = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd }, SubcolumnMode::Single, 1, 2).unwrap();
    xy_int_x.x_cells = vec![vec![Cell::number(1.0), Cell::number(0.125)], vec![Cell::number(2.0), Cell::number(0.25)]].into();
    xy_int_x.data_sets[0].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(8.0)]].into();
    doc.add_data_sheet(DataSheet::new("s-int-x", "Int X Err", TableArchetype::Xy(xy_int_x)).unwrap()).unwrap();

    // 3. Finer X (3 decimals) with integer Err. Bar.
    let mut xy_int_err =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd }, SubcolumnMode::Single, 1, 2).unwrap();
    xy_int_err.x_cells = vec![vec![Cell::number(1.125), Cell::number(1.0)], vec![Cell::number(2.5), Cell::number(2.0)]].into();
    xy_int_err.data_sets[0].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(8.0)]].into();
    doc.add_data_sheet(DataSheet::new("s-int-err", "Int Err", TableArchetype::Xy(xy_int_err)).unwrap()).unwrap();

    // 4. All-integer X and Err. Bar omits decimalsLength on both replicates.
    let mut xy_all_int =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd }, SubcolumnMode::Single, 1, 2).unwrap();
    xy_all_int.x_cells = vec![vec![Cell::number(1.0), Cell::number(1.0)], vec![Cell::number(2.0), Cell::number(2.0)]].into();
    xy_all_int.data_sets[0].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(8.0)]].into();
    doc.add_data_sheet(DataSheet::new("s-all-int", "All Int", TableArchetype::Xy(xy_all_int)).unwrap()).unwrap();

    let exported = curvebook_format::export_prism_bytes(&doc).unwrap();
    let archive = ZipArchive::from_bytes(&exported.bytes).unwrap();
    let j = |p: &str| serde_json::from_slice::<serde_json::Value>(archive.get(p).unwrap()).unwrap();
    let doc_json = j("document.json");
    let x_ds = |i: usize| {
        let sheet_uid = doc_json["sheets"]["data"][i].as_str().unwrap();
        let sheet = j(&format!("data/sheets/{sheet_uid}/sheet.json"));
        assert_eq!(sheet["table"]["xDataSetFormat"], json!("y_errorBar"));
        let x_uid = sheet["table"]["xDataSet"].as_str().unwrap();
        j(&format!("data/sets/{x_uid}.json"))
    };

    for (idx, expected) in [(0, Some(2)), (1, Some(3)), (2, Some(3)), (3, None)] {
        let ds = x_ds(idx);
        assert_eq!(ds["format"], json!("y_errorBar"));
        assert_eq!(ds["attributes"], json!(["DS_ATTR_X"]));
        let expected_val = expected.map(|d| json!(d));
        assert_eq!(ds["replicates"][0].get("decimalsLength").cloned(), expected_val, "sheet {idx} rep 0");
        assert_eq!(ds["replicates"][1].get("decimalsLength").cloned(), expected_val, "sheet {idx} rep 1");
    }

    let re = import_prism_bytes(&exported.bytes).unwrap();
    let TableArchetype::Xy(re_mixed) = &re.document.data_sheets[0].archetype else { panic!("expected Xy") };
    assert_eq!(re_mixed.x_display_decimals, Some(2));
    assert_eq!(re_mixed.x_cells[0][1].value, CellValue::Number(0.15));
    assert_eq!(re_mixed.x_cells[1][1].value, CellValue::Number(0.25));
    assert_eq!(re_mixed.x_cells[2][1].value, CellValue::Number(0.5));
}

#[test]
fn import_prism_embedded_v8_mv_formula_migrates_and_roundtrips() {
    use curvebook_doc::{CURRENT_SCHEMA_VERSION, MultipleVariablesTable, VariableColumn, VariableRole, VariableSource};
    use curvebook_format::{ZipWriter, open_project_bytes, save_project_bytes};

    let mut mv = MultipleVariablesTable::new(0, 1).unwrap();
    mv.variables.push(VariableColumn {
        title: String::from("A"),
        role: VariableRole::Continuous,
        role_inferred: false,
        source: VariableSource::Entered,
        cells: vec![Cell::number(10.0)].into(),
        display_decimals: None,
        level_order: Default::default(),
    });
    let expected_val = 10.0_f64.ln() + (-1.5_f64).floor();
    mv.variables.push(VariableColumn {
        title: String::from("B"),
        role: VariableRole::Calculated,
        role_inferred: false,
        source: VariableSource::Calculated { formula: String::from("log(A) + int(-1.5)") },
        cells: vec![Cell::number(expected_val)].into(),
        display_decimals: None,
        level_order: Default::default(),
    });
    let mut doc = ProjectDocument::new("Embedded V8 Archive").unwrap();
    doc.add_data_sheet(DataSheet::new("mv-v8", "MV V8", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let mut doc_json = serde_json::to_value(&doc).unwrap();
    doc_json["schema_version"] = json!(8);
    let doc_bytes = serde_json::to_vec(&doc_json).unwrap();

    let mut writer = ZipWriter::new();
    writer.add_file("document.json", doc_bytes).unwrap();
    let prism_bytes = writer.finish().unwrap();

    let report = import_prism_bytes(&prism_bytes).unwrap();
    assert_eq!(report.document.schema_version, CURRENT_SCHEMA_VERSION);
    let TableArchetype::MultipleVariables(imported_mv) = &report.document.data_sheets[0].archetype else {
        panic!("expected MultipleVariables");
    };
    assert_eq!(imported_mv.variables[1].source, VariableSource::Calculated { formula: String::from("ln(A) + floor(-1.5)") });
    assert_eq!(imported_mv.variables[1].cells[0].active_number(), Some(expected_val));

    let native_bytes = save_project_bytes(&report.document).unwrap();
    let reopened = open_project_bytes(&native_bytes).unwrap();
    let TableArchetype::MultipleVariables(reopened_mv) = &reopened.data_sheets[0].archetype else {
        panic!("expected MultipleVariables");
    };
    assert_eq!(reopened_mv.variables[1].source, VariableSource::Calculated { formula: String::from("ln(A) + floor(-1.5)") });
    assert_eq!(reopened_mv.variables[1].cells[0].active_number(), Some(expected_val));
}

#[test]
fn import_prism_embedded_v9_oversized_title_normalizes_and_forwards_warnings() {
    use curvebook_format::ZipWriter;

    let mut doc = ProjectDocument::new("Embedded V9 Warnings").unwrap();
    let mut ds =
        DataSheet::new("ds-long", "Short", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap())).unwrap();
    ds.title = "x".repeat(4_100);
    doc.add_data_sheet(ds).unwrap();

    let mut doc_json = serde_json::to_value(&doc).unwrap();
    doc_json["schema_version"] = json!(9);
    let doc_bytes = serde_json::to_vec(&doc_json).unwrap();

    let mut writer = ZipWriter::new();
    writer.add_file("document.json", doc_bytes).unwrap();
    let prism_bytes = writer.finish().unwrap();

    let report = import_prism_bytes(&prism_bytes).unwrap();
    assert_eq!(report.document.data_sheets[0].title.len(), 4_096);
    assert!(
        !report.warnings.is_empty() && report.warnings.iter().any(|w| w.message.contains("4096") || w.message.contains("truncated")),
        "expected title normalization warning in embedded .prism report, got: {:?}",
        report.warnings
    );
}

#[test]
fn prism_roundtrip_preserves_excluded_x_cells_on_generated_sequences() {
    use curvebook_doc::{SequenceProgression, XColumnMode};

    let mut doc = ProjectDocument::new("Generated X Exclusions").unwrap();

    let mut xy_arith = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 0.0, step: 2.0, progression: SequenceProgression::Arithmetic },
        SubcolumnMode::Single,
        1,
        4,
    )
    .unwrap();
    for r in 0..4 {
        xy_arith.data_sets[0].cells[r][0] = Cell::number((r as f64) + 10.0);
    }
    let mut arith_sheet = DataSheet::new("xy-arith", "Arithmetic", TableArchetype::Xy(xy_arith)).unwrap();
    arith_sheet.set_x_or_time_excluded(1, 0, true).unwrap();
    arith_sheet.set_x_or_time_excluded(3, 0, true).unwrap();
    doc.add_data_sheet(arith_sheet).unwrap();

    let mut xy_geom = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 1.0, step: 10.0, progression: SequenceProgression::Geometric },
        SubcolumnMode::Single,
        1,
        4,
    )
    .unwrap();
    for r in 0..4 {
        xy_geom.data_sets[0].cells[r][0] = Cell::number((r as f64) + 20.0);
    }
    let mut geom_sheet = DataSheet::new("xy-geom", "Geometric", TableArchetype::Xy(xy_geom)).unwrap();
    geom_sheet.set_x_or_time_excluded(2, 0, true).unwrap();
    doc.add_data_sheet(geom_sheet).unwrap();

    let exported = export_prism_bytes(&doc).unwrap();
    let imported = import_prism_bytes(&exported.bytes).unwrap();

    let TableArchetype::Xy(re_arith) = &imported.document.data_sheets[0].archetype else {
        panic!("expected Xy for arithmetic sheet");
    };
    assert!(!re_arith.x_cells[0][0].excluded);
    assert!(re_arith.x_cells[1][0].excluded, "arithmetic generated X row 1 exclusion must round-trip");
    assert!(!re_arith.x_cells[2][0].excluded);
    assert!(re_arith.x_cells[3][0].excluded, "arithmetic generated X row 3 exclusion must round-trip");

    let TableArchetype::Xy(re_geom) = &imported.document.data_sheets[1].archetype else {
        panic!("expected Xy for geometric sheet");
    };
    assert!(!re_geom.x_cells[0][0].excluded);
    assert!(!re_geom.x_cells[1][0].excluded);
    assert!(re_geom.x_cells[2][0].excluded, "geometric generated X row 2 exclusion must round-trip");
    assert!(!re_geom.x_cells[3][0].excluded);
}

#[test]
fn prism_rich_text_roundtrip_escapes_literal_tags_and_preserves_underline_and_color() {
    use curvebook_format::prism::schema::parse_rich_text_value;

    // Unstyled literal tags must be escaped on import so they are never promoted to formatting.
    let (markup_str, plain_str) = parse_rich_text_value(&json!("<b>lit</b>"));
    assert_eq!(markup_str, r"\<b>lit\</b>");
    assert_eq!(plain_str, "<b>lit</b>");

    let (markup_obj, plain_obj) = parse_rich_text_value(&json!({ "string": "<u>raw</u>", "formatting": [] }));
    assert_eq!(markup_obj, r"\<u>raw\</u>");
    assert_eq!(plain_obj, "<u>raw</u>");

    // Styled underline + color round-trip through .prism export -> import.
    let mut doc = ProjectDocument::new("RichText Roundtrip").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 1).unwrap();
    col.data_sets[0].title = String::from(r"\<b>lit\</b>");
    col.data_sets[1].title = String::from("<u>flag</u>");
    col.data_sets[2].title = String::from("<color=#FF0000>alert</color>");
    col.data_sets[0].cells[0][0] = Cell::number(1.0);
    col.data_sets[1].cells[0][0] = Cell::number(2.0);
    col.data_sets[2].cells[0][0] = Cell::number(3.0);
    doc.add_data_sheet(DataSheet::new("col-rt", "RT", TableArchetype::Column(col)).unwrap()).unwrap();

    let exported = export_prism_bytes(&doc).unwrap();
    let imported = import_prism_bytes(&exported.bytes).unwrap();
    let TableArchetype::Column(re_col) = &imported.document.data_sheets[0].archetype else {
        panic!("expected Column");
    };
    assert_eq!(re_col.data_sets[0].title, r"\<b>lit\</b>");
    assert_eq!(re_col.data_sets[1].title, "<u>flag</u>");
    assert_eq!(re_col.data_sets[2].title, "<color=#FF0000>alert</color>");
}

#[test]
fn prism_import_rejects_excessive_data_sets_before_decompressing_entries() {
    let over = curvebook_doc::MAX_DATA_SETS + 1;
    let ds_uids: Vec<String> = (0..over).map(|_| String::from("missing-ds")).collect();
    let zip = ExternalArchiveZipBuilder::new("TooManyDS")
        .sheet_titles(&[("s1", "Huge Table")])
        .data_sheet(
            "s1",
            json!({
                "uid": "t1",
                "format": "column",
                "dataSets": ds_uids
            }),
            "1\n",
        )
        .build();

    let err = import_prism_bytes(&zip).expect_err("MAX_DATA_SETS + 1 UIDs must fail with TooManyDataSets before loading entries");
    assert!(
        matches!(err, FormatError::Doc(curvebook_doc::DocError::TooManyDataSets { count, max }) if count == over && max == curvebook_doc::MAX_DATA_SETS),
        "expected TooManyDataSets({over}), got {err:?}"
    );
}

#[test]
fn prism_rich_text_escapes_literal_tags_and_preserves_underline_and_color() {
    use curvebook_format::prism::schema::parse_rich_text_value;

    // CB-944: Plain return paths escape literal CurveBook tags.
    let (markup_str, plain_str) = parse_rich_text_value(&json!("Literal <b>tag</b>"));
    assert_eq!(plain_str, "Literal <b>tag</b>");
    assert_eq!(markup_str, r"Literal \<b>tag\</b>");

    let (markup_no_fmt, plain_no_fmt) = parse_rich_text_value(&json!({ "string": "Literal <i>x</i>", "formatting": [] }));
    assert_eq!(plain_no_fmt, "Literal <i>x</i>");
    assert_eq!(markup_no_fmt, r"Literal \<i>x\</i>");

    // CB-944: Decode underline and color written by CurveBook's .prism exporter.
    let rich = json!({
        "string": "RedU",
        "version": 1,
        "formatting": [
            { "range": "0~3", "attributes": { "underline": true, "color": "#CC3311" } }
        ]
    });
    let (markup, plain) = parse_rich_text_value(&rich);
    assert_eq!(plain, "RedU");
    // Import emits color as the outermost tag (`push_styled_rich_text_segment`).
    assert_eq!(markup, "<color=#CC3311><u>RedU</u></color>");
}
