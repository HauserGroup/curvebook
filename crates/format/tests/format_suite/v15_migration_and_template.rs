//! Schema `v14 -> v15` migration, `ExternalXlsx` / `FileConstant` archive round-trips,
//! forward `v16` refusal, and `.cbtemplate` external-link privacy stripping tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{
    CURRENT_SCHEMA_VERSION, Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, FileConstantKind, HookSource, ImportFilterSpec,
    ImportLinkSpec, ImportPlacementSpec, InfoSheet, InternalLinkKind, LinkSource, LinkedDataRegion, ProjectDocument, SheetCellRange, SheetId,
    TableArchetype, XlsxLinkTarget, extract_template_hooks,
};
use curvebook_format::FormatError;
use curvebook_format::archive::{migrate_document_json, open_project_bytes, open_template_bytes, save_project_bytes, save_template_bytes};
use serde_json::json;

use crate::common::build_zip_str_entries;

fn col_sheet(id: &str, title: &str, vals: &[f64]) -> DataSheet {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, vals.len()).unwrap();
    col.data_sets[0].title = String::from("Group A");
    for (r, &v) in vals.iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    DataSheet::new(id, title, TableArchetype::Column(col)).unwrap()
}

fn build_archive_zip_from_doc_json(doc_json: &serde_json::Value, schema_version: u32) -> Vec<u8> {
    let doc_bytes = serde_json::to_vec_pretty(doc_json).unwrap();
    let crc = crc32fast::hash(&doc_bytes);
    let manifest = serde_json::to_string_pretty(&json!({
        "format": "curvebook-archive",
        "schema_version": schema_version,
        "kind": "Project",
        "title": doc_json.get("title").and_then(|v| v.as_str()).unwrap_or("Test"),
        "document_crc32": crc,
        "sheets": [],
    }))
    .unwrap();
    let doc_str = String::from_utf8(doc_bytes).unwrap();
    build_zip_str_entries(&[("manifest.json", &manifest), ("document.json", &doc_str)])
}

#[test]
fn v14_to_v15_migration_roundtrips_and_v16_is_refused_with_unsupported_schema_version() {
    assert_eq!(CURRENT_SCHEMA_VERSION, 20);

    let mut doc = ProjectDocument::new("V14 Study").unwrap();
    doc.add_data_sheet(col_sheet("ds-1", "Assay", &[1.0, 2.0, 3.0])).unwrap();
    let mut v14_json = serde_json::to_value(&doc).unwrap();
    v14_json["schema_version"] = json!(14);

    // Direct JSON migration v14 -> current (v16).
    let migrated = migrate_document_json(v14_json.clone(), 14).expect("migrate v14 -> current");
    assert_eq!(migrated["schema_version"], json!(CURRENT_SCHEMA_VERSION));

    // Full archive open upgrades v14 -> current cleanly.
    let v14_zip = build_archive_zip_from_doc_json(&v14_json, 14);
    let reopened = open_project_bytes(&v14_zip).expect("open v14 archive");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.data_sheets.len(), 1);

    // Future schema CURRENT + 1 (v17) is cleanly refused with FormatError::UnsupportedSchemaVersion.
    let mut future_json = v14_json;
    future_json["schema_version"] = json!(CURRENT_SCHEMA_VERSION + 1);
    let future_zip = build_archive_zip_from_doc_json(&future_json, CURRENT_SCHEMA_VERSION + 1);
    assert!(matches!(
        open_project_bytes(&future_zip),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported })
            if version == CURRENT_SCHEMA_VERSION + 1 && max_supported == CURRENT_SCHEMA_VERSION
    ));
}

#[test]
fn v15_to_v16_migration_and_concentration_to_log_m_roundtrip() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AsymmetricCiTransformPolicy, ErrorPropagationMode, MathTransformPreset, ResultSheet, TransformAnalysisSpec,
    };

    assert_eq!(CURRENT_SCHEMA_VERSION, 20);

    // 1. Migrate a schema-v15 project archive forward to v16 without loss.
    let mut v15_doc = ProjectDocument::new("V15 Concentration Study").unwrap();
    v15_doc.add_data_sheet(col_sheet("ds-1", "Dose Response", &[1.0, 10.0, 100.0])).unwrap();
    let mut v15_json = serde_json::to_value(&v15_doc).unwrap();
    v15_json["schema_version"] = json!(15);

    let migrated = migrate_document_json(v15_json.clone(), 15).expect("migrate v15 -> v16");
    assert_eq!(migrated["schema_version"], json!(CURRENT_SCHEMA_VERSION));

    let v15_zip = build_archive_zip_from_doc_json(&v15_json, 15);
    let reopened_v15 = open_project_bytes(&v15_zip).expect("open v15 archive");
    assert_eq!(reopened_v15.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened_v15.data_sheets.len(), 1);

    // 2. Round-trip schema-v16 `MathTransformPreset::ConcentrationToLogM` through archive save/reopen.
    let mut v16_doc = ProjectDocument::new("V16 LogM Study").unwrap();
    v16_doc.add_data_sheet(col_sheet("ds-1", "Concentrations", &[1.0, 10.0])).unwrap();
    let spec = AnalysisSpec::new(
        "res-logm",
        "ds-1",
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor: 1e-6 }),
            y_transform: None,
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: Some(1e-12),
            asymmetric_ci_policy: AsymmetricCiTransformPolicy::default(),
        }),
    )
    .unwrap();
    v16_doc.result_sheets.push(ResultSheet::new(spec).unwrap());
    let bytes = save_project_bytes(&v16_doc).expect("save v16 project");
    let reopened_v16 = open_project_bytes(&bytes).expect("reopen v16 project");
    assert_eq!(reopened_v16.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(matches!(
        &reopened_v16.result_sheets[0].analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: Some(MathTransformPreset::ConcentrationToLogM { molar_unit_factor }),
            zero_x_substitute: Some(sub),
            ..
        }) if (*molar_unit_factor - 1e-6).abs() < 1e-18 && (*sub - 1e-12).abs() < 1e-24
    ));
}

#[test]
fn v16_graphs_keep_their_palette_and_curvebook_palettes_roundtrip() {
    use curvebook_doc::{GraphSheet, SheetId};
    use curvebook_palette::PaletteId;

    let sheet = col_sheet("ds-1", "Response", &[1.0, 2.0]);
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &sheet).unwrap();
    assert_eq!(graph.spec.palette, PaletteId::Curvebook, "new graphs use the house palette");
    graph.spec.set_palette(PaletteId::OkabeIto);
    let mut doc = ProjectDocument::new("Palettes").unwrap();
    doc.add_data_sheet(sheet).unwrap();
    doc.add_graph_sheet(graph).unwrap();

    let mut v16_json = serde_json::to_value(&doc).unwrap();
    v16_json["schema_version"] = json!(16);
    let reopened = open_project_bytes(&build_archive_zip_from_doc_json(&v16_json, 16)).expect("open v16 archive");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.graph_sheets[0].spec, doc.graph_sheets[0].spec, "a saved Okabe-Ito graph is unchanged");

    for palette in [PaletteId::Curvebook, PaletteId::CurvebookBright] {
        doc.graph_sheets[0].spec.set_palette(palette);
        let reopened = open_project_bytes(&save_project_bytes(&doc).unwrap()).unwrap();
        assert_eq!(reopened.graph_sheets[0].spec, doc.graph_sheets[0].spec);
    }
}

#[test]
fn external_xlsx_link_and_file_constant_hooks_roundtrip_through_archive() {
    let mut doc = ProjectDocument::new("qPCR Live Study").unwrap();
    let mut ds = col_sheet("ds-qpcr", "dCt Summary", &[1.5, 2.5, 3.5]);
    let mut region = LinkedDataRegion::new(
        "lnk-xlsx-1",
        ImportLinkSpec {
            source: LinkSource::ExternalXlsx {
                path: String::from("/lab/experiments/qpcr_run3.xlsx"),
                relative_path: Some(String::from("qpcr_run3.xlsx")),
                target: XlsxLinkTarget::Table { table_name: String::from("dCt_Summary"), include_totals_row: false },
                skip_rows: 0,
                header_rows: 1,
                has_row_titles: true,
                fill_merged_cells: false,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 0, 0)),
        "qpcr_run3.xlsx · Table: dCt_Summary (dCt!B2:D5)",
        None,
    );
    region.source_digest = Some(String::from("0123456789abcdef"));
    region.record_source_constants = true;
    ds.add_linked_region(region).unwrap();
    doc.add_data_sheet(ds).unwrap();

    let mut info = InfoSheet::new_preseeded("info-1", "Info 1").unwrap();
    info.notes_markdown = String::from("File: {{file:name}} ({{file:stem}}), v{{file:version}}, sheets={{file:data_sheets}}");
    doc.add_info_sheet(info).unwrap();

    let extracted = extract_template_hooks(&doc.info_sheets[0].notes_markdown);
    assert!(extracted.contains(&HookSource::FileConstant(FileConstantKind::FileName)));
    assert!(extracted.contains(&HookSource::FileConstant(FileConstantKind::FileStem)));
    assert!(extracted.contains(&HookSource::FileConstant(FileConstantKind::CurveBookVersion)));
    assert!(extracted.contains(&HookSource::FileConstant(FileConstantKind::DataSheetCount)));

    let bytes = save_project_bytes(&doc).expect("save project");
    let reopened = open_project_bytes(&bytes).expect("reopen project");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.data_sheets[0].linked_regions.len(), 1);
    let r = &reopened.data_sheets[0].linked_regions[0];
    assert_eq!(r.source_digest.as_deref(), Some("0123456789abcdef"));
    assert!(r.record_source_constants);
    assert!(matches!(
        &r.spec.source,
        LinkSource::ExternalXlsx {
            path,
            relative_path: Some(rel),
            target: XlsxLinkTarget::Table { table_name, include_totals_row: false },
            ..
        } if path == "/lab/experiments/qpcr_run3.xlsx" && rel == "qpcr_run3.xlsx" && table_name == "dCt_Summary"
    ));
}

#[test]
fn cbtemplate_strips_external_csv_and_xlsx_links_while_preserving_internal_links() {
    let mut doc = ProjectDocument::new("Lab Template").unwrap();
    let src = col_sheet("ds-src", "Raw", &[1.0, 2.0]);
    let mut dst = col_sheet("ds-dst", "Derived", &[1.0, 2.0]);

    // 1. Internal link — MUST be preserved in `.cbtemplate`.
    dst.add_linked_region(LinkedDataRegion::new(
        "lnk-internal",
        ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("ds-src"),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "Raw!A1:A2",
        None,
    ))
    .unwrap();
    // 2. External CSV link — MUST be stripped so host path never leaks.
    dst.add_linked_region(LinkedDataRegion::new(
        "lnk-csv",
        ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile {
                path: String::from("/lab/private/secret.csv"),
                relative_path: Some(String::from("secret.csv")),
                delimiter: ',',
                decimal_separator: '.',
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "secret.csv",
        None,
    ))
    .unwrap();
    // 3. External XLSX link — MUST be stripped so host path never leaks.
    dst.add_linked_region(LinkedDataRegion::new(
        "lnk-xlsx",
        ImportLinkSpec {
            source: LinkSource::ExternalXlsx {
                path: String::from("/lab/private/qpcr.xlsx"),
                relative_path: Some(String::from("qpcr.xlsx")),
                target: XlsxLinkTarget::Table { table_name: String::from("dCt_Summary"), include_totals_row: false },
                skip_rows: 0,
                header_rows: 1,
                has_row_titles: false,
                fill_merged_cells: false,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "qpcr.xlsx",
        None,
    ))
    .unwrap();

    doc.add_data_sheet(src).unwrap();
    doc.add_data_sheet(dst).unwrap();

    let tpl_bytes = save_template_bytes(&doc).expect("save cbtemplate");
    let tpl_doc = open_template_bytes(&tpl_bytes).expect("open cbtemplate");
    let dst_after = tpl_doc.data_sheet(&SheetId::new("ds-dst")).expect("ds-dst in template");
    assert_eq!(dst_after.linked_regions.len(), 1, "expected only internal link to survive template stripping");
    assert_eq!(dst_after.linked_regions[0].id, "lnk-internal");
    assert!(!dst_after.linked_regions[0].spec.source.is_external());

    // Confirm raw serialized JSON contains zero leaked local host paths.
    let raw = serde_json::to_string(&tpl_doc).unwrap();
    assert!(!raw.contains("/lab/private"), "template leaked external host path: {raw}");
}

/// Schema v14 and v15 differ from the current schema by added optional fields only, so a project that an
/// older release could write within its limits must open here, however large its results are.
#[test]
fn large_additive_schema_projects_open_like_current_ones() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, OneWayAnovaSpec, PairwiseComparisonRecord, ResultSheet};

    let mut doc = ProjectDocument::new("Row-by-row screen").unwrap();
    doc.add_data_sheet(col_sheet("ds-1", "Assay", &[1.0, 2.0, 3.0])).unwrap();
    let spec = AnalysisSpec::new("res-1", "ds-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    let mut res = ResultSheet::new(spec).unwrap();
    res.pairwise_comparisons = (0..120_000_usize)
        .map(|row| PairwiseComparisonRecord {
            group_a: row,
            group_b: row + 1,
            label_a: format!("gene-{row}"),
            label_b: String::from("Control"),
            estimate_diff: Some(0.5),
            raw_p_or_q: 0.25,
            is_fdr_q: false,
            significant: false,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        })
        .collect();
    doc.add_result_sheet(res).unwrap();
    let current = open_project_bytes(&save_project_bytes(&doc).unwrap()).expect("current schema opens");

    for version in [14_u32, 15] {
        let mut raw = serde_json::to_value(&doc).unwrap();
        raw["schema_version"] = json!(version);
        let reopened = open_project_bytes(&build_archive_zip_from_doc_json(&raw, version)).unwrap_or_else(|err| panic!("open v{version}: {err}"));
        assert_eq!(reopened, current, "v{version} must open with the same content as the current schema");
    }
}

/// Fields that an older or hand-written v14 file leaves out are still filled in by the migration steps.
#[test]
fn additive_schema_projects_with_missing_optional_fields_still_open() {
    let mut doc = ProjectDocument::new("Sparse").unwrap();
    doc.add_data_sheet(col_sheet("ds-1", "Assay", &[1.0, 2.0])).unwrap();
    let mut raw = serde_json::to_value(&doc).unwrap();
    raw["schema_version"] = json!(14);
    for key in ["info_sheets", "layout_sheets", "checkpoints"] {
        raw.as_object_mut().unwrap().remove(key);
    }
    let reopened = open_project_bytes(&build_archive_zip_from_doc_json(&raw, 14)).expect("sparse v14 opens");
    assert_eq!(reopened, doc);
}

#[test]
fn v15_reopen_preserves_legacy_one_sample_unadjusted_and_auc_replicate_mode() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, AucReplicateMode, FactorialAnovaSpec, MultiplicityMethod, MultiplicitySpec, ResultSheet,
        SubcolumnMode, TwoGroupMethod, TwoGroupSpec, XyTable,
    };

    // 1. Construct a legacy v15 archive whose TwoGroupComparison omits `multiplicity` and whose
    //    AreaUnderCurve specs omit `replicate_mode`.
    let mut doc = ProjectDocument::new("Legacy V15 Reopen").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number((c * 5 + r + 1) as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-col", "Groups", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 3).unwrap();
    for r in 0..3 {
        xy.set_x_cell(r, Cell::number(r as f64)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][1] = Cell::number((r + 2) as f64);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "PK", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut os_spec = AnalysisSpec::new(
        "res-os",
        "ds-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 }, ..TwoGroupSpec::default() }),
    )
    .unwrap();
    os_spec.selected_data_sets = vec![0, 1];
    doc.add_result_sheet(ResultSheet::new(os_spec).unwrap()).unwrap();
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-auc-row", "ds-xy", AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default())).unwrap()).unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-auc-bailer", "ds-xy", AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default())).unwrap()).unwrap(),
    )
    .unwrap();
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-fac", "ds-col", AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).unwrap()).unwrap(),
    )
    .unwrap();

    let mut v15_json = serde_json::to_value(&doc).unwrap();
    v15_json["schema_version"] = json!(15);
    // Synthesize legacy v15 AUC JSON using `independent_time_points` and omitting `replicate_mode`.
    for (idx, indep) in [(1_usize, false), (2_usize, true)] {
        let auc = v15_json["result_sheets"][idx]["analysis"]["kind"]["AreaUnderCurve"].as_object_mut().unwrap();
        auc.remove("replicate_mode");
        auc.insert(String::from("independent_time_points"), json!(indep));
    }
    assert!(v15_json["result_sheets"][0]["analysis"]["kind"]["TwoGroupComparison"].get("multiplicity").is_none());
    assert!(v15_json["result_sheets"][1]["analysis"]["kind"]["AreaUnderCurve"].get("replicate_mode").is_none());

    let reopened = open_project_bytes(&build_archive_zip_from_doc_json(&v15_json, 15)).expect("open legacy v15 archive");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    match &reopened.result_sheet(&SheetId::new("res-os")).unwrap().analysis.kind {
        AnalysisKind::TwoGroupComparison(tg) => assert_eq!(tg.multiplicity.method, MultiplicityMethod::None, "SP4.3: legacy one-sample stays None"),
        other => panic!("expected TwoGroupComparison, got {other:?}"),
    }
    match &reopened.result_sheet(&SheetId::new("res-auc-row")).unwrap().analysis.kind {
        AnalysisKind::AreaUnderCurve(a) => {
            assert_eq!(a.replicate_mode, AucReplicateMode::RowMeanOnly);
            assert_eq!(a.effective_replicate_mode(), AucReplicateMode::RowMeanOnly);
        }
        other => panic!("expected AreaUnderCurve, got {other:?}"),
    }
    match &reopened.result_sheet(&SheetId::new("res-auc-bailer")).unwrap().analysis.kind {
        AnalysisKind::AreaUnderCurve(a) => {
            assert_eq!(a.replicate_mode, AucReplicateMode::IndependentCohortsBailer);
            assert_eq!(a.effective_replicate_mode(), AucReplicateMode::IndependentCohortsBailer);
        }
        other => panic!("expected AreaUnderCurve, got {other:?}"),
    }
    match &reopened.result_sheet(&SheetId::new("res-fac")).unwrap().analysis.kind {
        AnalysisKind::FactorialAnova(f) => assert_eq!(f.multiplicity.method, MultiplicityMethod::None, "SP4.3: legacy factorial stays None"),
        other => panic!("expected FactorialAnova, got {other:?}"),
    }

    // 2. v16 round-trip of Holm multi-column one-sample and PerSubject AUC.
    let mut v16_doc = ProjectDocument::new("V16 Wave B").unwrap();
    let mut os_holm = AnalysisSpec::new(
        "res-os-holm",
        "ds-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::OneSampleT { hypothetical: 1.0 },
            multiplicity: MultiplicitySpec::holm_default(),
            ..TwoGroupSpec::default()
        }),
    )
    .unwrap();
    os_holm.selected_data_sets = vec![0, 1];
    v16_doc.add_result_sheet(ResultSheet::new(os_holm).unwrap()).unwrap();
    let mut auc_ps = AreaUnderCurveSpec::default();
    auc_ps.set_replicate_mode(AucReplicateMode::PerSubject);
    v16_doc
        .add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-auc-ps", "ds-xy", AnalysisKind::AreaUnderCurve(auc_ps)).unwrap()).unwrap())
        .unwrap();

    let saved = save_project_bytes(&v16_doc).expect("save v16 wave B");
    let loaded = open_project_bytes(&saved).expect("reopen v16 wave B");
    assert!(matches!(
        &loaded.result_sheet(&SheetId::new("res-os-holm")).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(tg) if tg.multiplicity.method == MultiplicityMethod::HolmBonferroni
    ));
    assert!(matches!(
        &loaded.result_sheet(&SheetId::new("res-auc-ps")).unwrap().analysis.kind,
        AnalysisKind::AreaUnderCurve(a) if a.effective_replicate_mode() == AucReplicateMode::PerSubject
    ));
}

#[test]
fn v19_template_metadata_roundtrips_and_strips_private_data_and_external_links() {
    use curvebook_doc::{CellExclusionNote, NamedCheckpoint, SheetOrigin};
    use curvebook_format::archive::{
        ArchiveManifest, open_template_bytes_with_metadata, open_template_file_with_metadata, peek_template_metadata_bytes,
        save_template_bytes_with_metadata, save_template_file_with_metadata,
    };
    use curvebook_format::zip::ZipArchive;

    let mut doc = ProjectDocument::new("Dose-Response Template Source").unwrap();
    let src = col_sheet("ds-src", "Raw", &[10.0, 20.0]);
    let mut dst = col_sheet("ds-dst", "Derived", &[1.0, 2.0]);
    if let TableArchetype::Column(ref mut c) = dst.archetype {
        c.data_sets[0].cells[0][0].excluded = true;
    }
    dst.exclusion_notes.push(CellExclusionNote {
        coord: CellCoord::new(0, 0, 0),
        reason_tag: String::from("hemolyzed"),
        note: String::from("Patient sample #9"),
        timestamp_utc: String::from("2026-01-01T00:00:00Z"),
    });
    dst.origin = Some(SheetOrigin {
        source_label: String::from("private_run.curvebook"),
        source_format: String::from("curvebook"),
        merged_at: String::from("2026-01-01T00:00:00Z"),
    });
    dst.add_linked_region(LinkedDataRegion::new(
        "lnk-int",
        ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("ds-src"),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "Raw!A1:A2",
        None,
    ))
    .unwrap();
    dst.add_linked_region(LinkedDataRegion::new(
        "lnk-ext",
        ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile {
                path: String::from("/lab/private/donor.csv"),
                relative_path: Some(String::from("donor.csv")),
                delimiter: ',',
                decimal_separator: '.',
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "donor.csv",
        None,
    ))
    .unwrap();
    doc.add_data_sheet(src).unwrap();
    doc.add_data_sheet(dst).unwrap();
    let snap = serde_json::to_string(&ProjectDocument::new("Snap").unwrap()).unwrap();
    doc.checkpoints.push(NamedCheckpoint {
        id: String::from("cp-private"),
        name: String::from("Private cohort"),
        note: String::new(),
        created_utc: String::from("2026-01-01T00:00:00Z"),
        snapshot_json: snap,
    });

    let meta = curvebook_format::TemplateMetadata {
        title: String::from("4PL Inhibitor Assay"),
        category: String::from("Dose–Response"),
        description: String::from("Standard 8-point serial dilution\nwith 4PL fit and residuals."),
        instructions: Some(String::from("1. Paste log10[M] concentrations in X.\n2. Enter normalized % response in Y.")),
        help_topic: Some(String::from("nonlinear-regression/4pl-dose-response")),
    };

    // Bytes round-trip + lightweight manifest peek.
    let bytes = save_template_bytes_with_metadata(&doc, Some(&meta), None).expect("save template with metadata");
    let (peeked, peek_warnings) = peek_template_metadata_bytes(&bytes).expect("peek template metadata");
    assert_eq!(peeked.as_ref(), Some(&meta));
    assert!(peek_warnings.is_empty());

    let (reopened_doc, reopened_meta, warnings) = open_template_bytes_with_metadata(&bytes).expect("open template with metadata");
    assert_eq!(reopened_meta.as_ref(), Some(&meta));
    assert!(warnings.is_empty());
    assert_eq!(reopened_doc.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(reopened_doc.checkpoints.is_empty());
    let dst_after = reopened_doc.data_sheet(&SheetId::new("ds-dst")).unwrap();
    assert!(dst_after.exclusion_notes.is_empty());
    assert!(dst_after.origin.is_none());
    assert_eq!(dst_after.linked_regions.len(), 1);
    assert_eq!(dst_after.linked_regions[0].id, "lnk-int");

    // Disk file round-trip.
    let dir = crate::common::TempDirGuard::new("tpl-meta-v19").unwrap();
    let tpl_path = dir.child("assay.cbtemplate");
    save_template_file_with_metadata(&tpl_path, &doc, Some(&meta), None).expect("save template file with metadata");
    let (disk_doc, disk_meta, disk_warnings) = open_template_file_with_metadata(&tpl_path).expect("open template file with metadata");
    assert_eq!(disk_meta.as_ref(), Some(&meta));
    assert!(disk_warnings.is_empty());
    assert_eq!(disk_doc, reopened_doc);

    // Project archive omits `template_metadata` cleanly from `manifest.json`.
    let proj_bytes = save_project_bytes(&doc).expect("save project");
    let proj_zip = ZipArchive::from_bytes(&proj_bytes).unwrap();
    let proj_manifest_str = proj_zip.get_utf8("manifest.json").unwrap().unwrap();
    assert!(!proj_manifest_str.contains("template_metadata"));
    let proj_manifest: ArchiveManifest = serde_json::from_str(proj_manifest_str).unwrap();
    assert_eq!(proj_manifest.template_metadata, None);
}

#[test]
fn v19_template_metadata_strict_refusals_and_normalize_warnings() {
    use curvebook_doc::{DocError, MAX_TITLE_BYTES, ValidationMode};
    use curvebook_format::archive::{
        MAX_TEMPLATE_CATEGORY_BYTES, MAX_TEMPLATE_DESCRIPTION_BYTES, MAX_TEMPLATE_HELP_TOPIC_BYTES, MAX_TEMPLATE_INSTRUCTIONS_BYTES,
        TemplateMetadata, open_project_bytes_with_warnings, open_template_bytes_with_metadata, save_template_bytes_with_metadata,
        validate_template_metadata, validate_template_metadata_with_mode,
    };

    let doc = ProjectDocument::new("Meta Bounds").unwrap();
    let valid_base = TemplateMetadata {
        title: String::from("Assay"),
        category: String::from("Assay QC"),
        description: String::from("Line 1\nLine 2\tTabbed"),
        instructions: Some(String::from("Step 1\nStep 2")),
        help_topic: Some(String::from("manual/assay-qc#setup")),
    };
    validate_template_metadata(&valid_base).expect("valid baseline metadata passes strict");

    // 1. Strict length refusals.
    let mut bad_title = valid_base.clone();
    bad_title.title = "t".repeat(MAX_TITLE_BYTES + 1);
    assert!(matches!(
        save_template_bytes_with_metadata(&doc, Some(&bad_title), None),
        Err(FormatError::Doc(DocError::TitleTooLong { byte_len, max })) if byte_len == MAX_TITLE_BYTES + 1 && max == MAX_TITLE_BYTES
    ));

    let mut bad_cat = valid_base.clone();
    bad_cat.category = "c".repeat(MAX_TEMPLATE_CATEGORY_BYTES + 1);
    assert!(matches!(
        validate_template_metadata(&bad_cat),
        Err(FormatError::Json(msg)) if msg.contains("template_metadata.category")
    ));

    let mut bad_desc = valid_base.clone();
    bad_desc.description = "d".repeat(MAX_TEMPLATE_DESCRIPTION_BYTES + 1);
    assert!(matches!(
        validate_template_metadata(&bad_desc),
        Err(FormatError::Json(msg)) if msg.contains("template_metadata.description")
    ));

    let mut bad_instr = valid_base.clone();
    bad_instr.instructions = Some("i".repeat(MAX_TEMPLATE_INSTRUCTIONS_BYTES + 1));
    assert!(matches!(
        validate_template_metadata(&bad_instr),
        Err(FormatError::Json(msg)) if msg.contains("template_metadata.instructions")
    ));

    let mut bad_help_len = valid_base.clone();
    bad_help_len.help_topic = Some("h".repeat(MAX_TEMPLATE_HELP_TOPIC_BYTES + 1));
    assert!(matches!(
        validate_template_metadata(&bad_help_len),
        Err(FormatError::Json(msg)) if msg.contains("template_metadata.help_topic")
    ));

    // 2. Strict control-character & zero-egress `help_topic` refusals.
    let mut ctrl_title = valid_base.clone();
    ctrl_title.title = String::from("Line1\nLine2");
    assert!(matches!(
        validate_template_metadata(&ctrl_title),
        Err(FormatError::Json(msg)) if msg.contains("template_metadata.title") && msg.contains("control")
    ));

    let mut nul_instr = valid_base.clone();
    nul_instr.instructions = Some(String::from("bad\0nul"));
    assert!(matches!(
        validate_template_metadata(&nul_instr),
        Err(FormatError::Json(msg)) if msg.contains("template_metadata.instructions") && msg.contains("control")
    ));

    for bad_url in ["https://example.com/guide", "HTTP://evil.test", "file:///etc/passwd", "javascript:alert(1)", "//cdn.test/x", "   "] {
        let mut m = valid_base.clone();
        m.help_topic = Some(String::from(bad_url));
        assert!(
            matches!(validate_template_metadata(&m), Err(FormatError::Json(msg)) if msg.contains("template_metadata.help_topic")),
            "expected strict rejection for help_topic `{bad_url}`"
        );
    }

    // 3. Normalize truncates oversized UTF-8 fields, strips control chars, clears external URLs, and passes Strict afterwards.
    let mut noisy = TemplateMetadata {
        title: format!("é\0{}", "é".repeat(MAX_TITLE_BYTES)),
        category: format!("QC\n{}", "β".repeat(MAX_TEMPLATE_CATEGORY_BYTES)),
        description: format!("Desc\x1b{}", "δ".repeat(MAX_TEMPLATE_DESCRIPTION_BYTES)),
        instructions: Some(format!("Note\0{}", "µ".repeat(MAX_TEMPLATE_INSTRUCTIONS_BYTES))),
        help_topic: Some(String::from("https://example.com/no-egress")),
    };
    let mut norm_warnings = Vec::new();
    validate_template_metadata_with_mode(&mut noisy, ValidationMode::Normalize, &mut norm_warnings).expect("normalize noisy metadata");
    assert!(noisy.title.len() <= MAX_TITLE_BYTES);
    assert!(noisy.category.len() <= MAX_TEMPLATE_CATEGORY_BYTES);
    assert!(noisy.description.len() <= MAX_TEMPLATE_DESCRIPTION_BYTES);
    assert!(noisy.instructions.as_ref().unwrap().len() <= MAX_TEMPLATE_INSTRUCTIONS_BYTES);
    assert_eq!(noisy.help_topic, None);
    assert!(norm_warnings.len() >= 8, "expected warnings for control chars, truncations, and URL removal; got {norm_warnings:?}");
    validate_template_metadata(&noisy).expect("normalized metadata must pass strict validation");

    // 4. Archive load (`ValidationMode::Normalize`) truncates oversized `.cbtemplate` manifest metadata with warnings,
    //    and strips unexpected `template_metadata` from a non-template `.curvebook` archive with a warning.
    let doc_json = serde_json::to_vec_pretty(&doc).unwrap();
    let crc = crc32fast::hash(&doc_json);
    let doc_str = String::from_utf8(doc_json).unwrap();

    let tpl_manifest = serde_json::to_string_pretty(&json!({
        "format": "curvebook-archive",
        "schema_version": CURRENT_SCHEMA_VERSION,
        "kind": "Template",
        "title": "Noisy Template",
        "document_crc32": crc,
        "sheets": [],
        "template_metadata": {
            "title": "T".repeat(MAX_TITLE_BYTES + 20),
            "category": "Cat\tSub",
            "description": "Summary",
            "instructions": "I".repeat(MAX_TEMPLATE_INSTRUCTIONS_BYTES + 32),
            "help_topic": "https://blocked.example/manual"
        }
    }))
    .unwrap();
    let noisy_tpl_zip = build_zip_str_entries(&[("manifest.json", &tpl_manifest), ("document.json", &doc_str)]);
    let (_, loaded_meta, tpl_warnings) = open_template_bytes_with_metadata(&noisy_tpl_zip).expect("normalize noisy template on load");
    let loaded_meta = loaded_meta.expect("normalized template_metadata present");
    assert_eq!(loaded_meta.title.len(), MAX_TITLE_BYTES);
    assert_eq!(loaded_meta.category, "Cat Sub");
    assert_eq!(loaded_meta.instructions.as_ref().unwrap().len(), MAX_TEMPLATE_INSTRUCTIONS_BYTES);
    assert_eq!(loaded_meta.help_topic, None);
    assert!(tpl_warnings.iter().any(|w| w.contains("template_metadata.title")));
    assert!(tpl_warnings.iter().any(|w| w.contains("template_metadata.instructions")));
    assert!(tpl_warnings.iter().any(|w| w.contains("template_metadata.help_topic")));

    let proj_manifest_with_tpl_meta = serde_json::to_string_pretty(&json!({
        "format": "curvebook-archive",
        "schema_version": CURRENT_SCHEMA_VERSION,
        "kind": "Project",
        "title": "Project With Stray Meta",
        "document_crc32": crc,
        "sheets": [],
        "template_metadata": {
            "title": "Stray",
            "category": "Stray",
            "description": "Should be stripped on Project load"
        }
    }))
    .unwrap();
    let stray_proj_zip = build_zip_str_entries(&[("manifest.json", &proj_manifest_with_tpl_meta), ("document.json", &doc_str)]);
    let (_, proj_warnings) = open_project_bytes_with_warnings(&stray_proj_zip).expect("project load strips stray template_metadata");
    assert!(
        proj_warnings.iter().any(|w| w.contains("stripped unexpected template_metadata")),
        "expected warning for stripped template_metadata, got {proj_warnings:?}"
    );
}

#[test]
fn v18_to_v19_migration_and_v20_forward_refusal() {
    use curvebook_format::archive::{ensure_existing_archive_not_newer_bytes, open_template_bytes_with_metadata};

    assert_eq!(CURRENT_SCHEMA_VERSION, 20);

    let mut doc = ProjectDocument::new("V18 Study").unwrap();
    doc.add_data_sheet(col_sheet("ds-1", "Assay", &[2.0, 4.0, 6.0])).unwrap();
    let mut v18_json = serde_json::to_value(&doc).unwrap();
    v18_json["schema_version"] = json!(18);

    let migrated = migrate_document_json(v18_json.clone(), 18).expect("migrate v18 -> current");
    assert_eq!(migrated["schema_version"], json!(CURRENT_SCHEMA_VERSION));

    let v18_proj_zip = build_archive_zip_from_doc_json(&v18_json, 18);
    let reopened = open_project_bytes(&v18_proj_zip).expect("open v18 project archive");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.data_sheets.len(), 1);

    // v18 `.cbtemplate` without `template_metadata` opens cleanly with `None`.
    let doc_bytes = serde_json::to_vec_pretty(&v18_json).unwrap();
    let crc = crc32fast::hash(&doc_bytes);
    let v18_tpl_manifest = serde_json::to_string_pretty(&json!({
        "format": "curvebook-archive",
        "schema_version": 18,
        "kind": "Template",
        "title": "V18 Template",
        "document_crc32": crc,
        "sheets": [],
    }))
    .unwrap();
    let v18_tpl_zip = build_zip_str_entries(&[("manifest.json", &v18_tpl_manifest), ("document.json", &String::from_utf8(doc_bytes).unwrap())]);
    let (reopened_tpl, reopened_meta, warnings) = open_template_bytes_with_metadata(&v18_tpl_zip).expect("open v18 template");
    assert_eq!(reopened_tpl.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened_meta, None);
    assert!(warnings.is_empty());

    // Round-trip v19 archive containing {{file:save_date}} and {{file:sheet_name}} tokens and hooks.
    let mut v19_doc = ProjectDocument::new("V19 Dynamic Tokens").unwrap();
    let ds = col_sheet("ds-1", "Dose", &[1.0, 2.0, 3.0]);
    let mut gs = curvebook_doc::GraphSheet::new_uninitialized_for_data("g-1", &ds).unwrap();
    gs.title = String::from("IC50 Curve");
    gs.spec.title = String::from("{{file:sheet_name}} ({{file:save_date}})");
    let mut info = InfoSheet::new_preseeded("info-1", "Metadata").unwrap();
    info.notes_markdown = String::from("Sheet={{file:sheet_name}} Saved={{file:save_date}}");
    v19_doc.add_data_sheet(ds).unwrap();
    v19_doc.add_graph_sheet(gs).unwrap();
    v19_doc.add_info_sheet(info).unwrap();

    let extracted_graph = extract_template_hooks(&v19_doc.graph_sheets[0].spec.title);
    assert!(extracted_graph.contains(&HookSource::FileConstant(FileConstantKind::SheetName)));
    assert!(extracted_graph.contains(&HookSource::FileConstant(FileConstantKind::SaveDate)));
    let extracted_info = extract_template_hooks(&v19_doc.info_sheets[0].notes_markdown);
    assert!(extracted_info.contains(&HookSource::FileConstant(FileConstantKind::SheetName)));
    assert!(extracted_info.contains(&HookSource::FileConstant(FileConstantKind::SaveDate)));

    let saved = save_project_bytes(&v19_doc).expect("save project");
    let reopened = open_project_bytes(&saved).expect("reopen project");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.graph_sheets[0].spec.title, "{{file:sheet_name}} ({{file:save_date}})");
    assert_eq!(reopened.info_sheets[0].notes_markdown, "Sheet={{file:sheet_name}} Saved={{file:save_date}}");

    // `CURRENT_SCHEMA_VERSION + 1` is refused on open and overwrite-preflight.
    let future_ver = CURRENT_SCHEMA_VERSION + 1;
    let mut future_json = v18_json;
    future_json["schema_version"] = json!(future_ver);
    let future_zip = build_archive_zip_from_doc_json(&future_json, future_ver);
    assert!(matches!(
        open_project_bytes(&future_zip),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported }) if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));
    assert!(matches!(
        ensure_existing_archive_not_newer_bytes(&future_zip),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported }) if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));
}
