//! Automated class-wide guard for `save-and-reopen` (`docs/audit/classes.md#save-and-reopen`).
//!
//! Prioritizes persistence surfaces, schemas, and migrations added or changed in `v0.5.0..HEAD`
//! alongside historical migration and budget invariants:
//! - `.curvebook`, `.curvebook.d/`, and `.cbtemplate` exact round-trip & cross-format parity
//! - Streaming deserializer == standard serde parity
//! - `v0.5.0..HEAD` schema v18/v19 fields (`DataSheet::study_design`, `GraphSpec::caption`,
//!   `ResultSheet::{fit_precision_classes, fitted_curve_support, producer_revision,
//!   residual_definition}`, `FileConstantKind::{SaveDate, SheetName}`, `TemplateMetadata`,
//!   `ImportFilterSpec::excluded_sentinels`, `AnalysisSpec` direction/scope/survival fields)
//! - Historical migration invariants (`v13 -> v14` protrusion gutter sentinel `CB-1408` and dense
//!   scatter rasterization `CB-2007`, `v0.2.0` legacy axis/colour normalization `CB-1553`,
//!   `v0.3.0` progressive JPEG load `CB-1444`, large uneven linked CSV `CB-1591`, large v0.3.0
//!   checkpoints `CB-1592`, manifest > 4 MiB save refusal `CB-1593`)
//! - Future schema (`CURRENT_SCHEMA_VERSION + 1`) refusal on open and overwrite preflight.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisLinkGroup, AxisSlot, CURRENT_SCHEMA_VERSION, CaptionAxisSlot, CaptionBindingTarget, CaptionSpan, CaptionSpanKind,
    CaptionSpanReviewState, Cell, CellCoord, ColumnDesignHint, ColumnTable, ContingencySpec, DataSheet, DatasetFitPrecision, ExpectedInputMode,
    ExtrapolatedMidpoint, FigureCaptionSpec, FitBandKind, FitPrecisionClass, FittedCurveSupport, GraphSheet, GraphSpec, ImageMimeKind,
    ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoSheet, LayoutItem, LayoutSheet, LayoutSpec, LinkSource, LinkedDataRegion,
    MAX_TITLE_BYTES, MultipleVariablesTable, NamedCheckpoint, OneWayAnovaSpec, PlacementMode, ProducerRevision, ProjectDocument, ProjectImageAsset,
    ProtrusionGridSpec, ResidualDefinition, ResidualKind, ResultCell, ResultProvenance, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab,
    ResultTabKind, RocAbnormalDirection, RocEvaluationScope, RocSpec, SheetCellRange, SheetId, SheetOrigin, StudyDeclaration,
    StudyNormalizationBasis, StudySourceRef, SurvivalAnalysisSpec, SurvivalStatusCode, TableArchetype, TwoGroupSpec, XyTable,
};
use curvebook_format::{
    ArchiveManifest, FormatError, TemplateMetadata, ZipArchive, ZipWriter, ensure_existing_archive_not_newer_bytes,
    ensure_existing_unpacked_dir_not_newer, instantiate_template_bytes_with_warnings, open_project_bytes, open_project_bytes_with_warnings,
    open_project_unpacked_dir_with_warnings, open_template_bytes_with_metadata, peek_template_metadata_bytes, save_project_bytes,
    save_project_unpacked_dir, save_template_bytes_with_metadata,
};
use serde_json::{Value, json};

use crate::common::TempDirGuard;

fn rewrite_archive_json(bytes: &[u8], mutate_doc: impl FnOnce(&mut Value), mutate_manifest: impl FnOnce(&mut Value)) -> Vec<u8> {
    let zip = ZipArchive::from_bytes_with_limits(bytes, curvebook_format::archive::native_archive_zip_limits()).unwrap();
    let mut doc: Value = serde_json::from_slice(zip.get("document.json").unwrap()).unwrap();
    mutate_doc(&mut doc);
    let doc_bytes = serde_json::to_vec(&doc).unwrap();
    let mut manifest: Value = serde_json::from_slice(zip.get("manifest.json").unwrap()).unwrap();
    manifest["document_crc32"] = json!(crc32fast::hash(&doc_bytes));
    mutate_manifest(&mut manifest);
    let manifest_bytes = serde_json::to_vec(&manifest).unwrap();

    let mut zw = ZipWriter::with_limits(curvebook_format::archive::native_archive_zip_limits());
    for (name, payload) in zip.iter() {
        if name != "manifest.json" && name != "document.json" {
            zw.add_file(name, payload.to_vec()).unwrap();
        }
    }
    zw.add_file("manifest.json", manifest_bytes).unwrap();
    zw.add_file("document.json", doc_bytes).unwrap();
    zw.finish().unwrap()
}

/// Build a minimal syntactically valid progressive JPEG (SOF2 `0xFF 0xC2`) header with given dimensions.
fn minimal_progressive_jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8]; // SOI
    out.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
    out.extend_from_slice(&[0xFF, 0xC2, 0x00, 0x11, 0x08]);
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&[0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01]);
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, 0xFF, 0xD9]);
    out
}

fn make_external_csv_link(
    id: &str,
    path: &str,
    rel: Option<&str>,
    rows: usize,
    cols: usize,
    filter: ImportFilterSpec,
    owned: Option<Vec<CellCoord>>,
) -> LinkedDataRegion {
    let spec = ImportLinkSpec {
        source: LinkSource::ExternalDelimitedFile {
            path: path.to_owned(),
            relative_path: rel.map(str::to_owned),
            delimiter: ',',
            decimal_separator: '.',
        },
        filter,
        placement: ImportPlacementSpec {
            anchor: CellCoord::new(0, 0, 0),
            mode: PlacementMode::Overwrite,
            transpose: false,
            propagate_title_header: false,
            ..ImportPlacementSpec::default()
        },
    };
    LinkedDataRegion::new(
        id,
        spec,
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(rows.saturating_sub(1), cols.saturating_sub(1), 0)),
        "Linked CSV",
        owned,
    )
}

/// Construct a rich document exercising every persisted structure added or modified in `v0.5.0..HEAD`.
fn build_v050_to_head_rich_document() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Save & Reopen v0.5.0..HEAD Matrix").unwrap();

    // 1. MultipleVariables sheet with `study_design` (v18) and `ImportFilterSpec::excluded_sentinels`.
    let mut mv = MultipleVariablesTable::new(4, 4).unwrap();
    mv.variables[0].title = String::from("Treatment");
    mv.variables[1].title = String::from("Donor");
    mv.variables[2].title = String::from("DayBlock");
    mv.variables[3].title = String::from("Response");
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::text(if r < 2 { "Vehicle" } else { "Drug" });
        mv.variables[1].cells[r] = Cell::text(format!("D{}", r + 1));
        mv.variables[2].cells[r] = Cell::text(if r % 2 == 0 { "Day1" } else { "Day2" });
        mv.variables[3].cells[r] = Cell::number(10.0 + (r as f64) * 3.5);
    }
    let mut ds_mv = DataSheet::new("d-mv", "MV Study", TableArchetype::MultipleVariables(mv)).unwrap();
    ds_mv.study_design = Some(StudyDeclaration {
        allocation: Some(StudySourceRef::Column { col: 0 }),
        block: Some(StudySourceRef::Column { col: 2 }),
        parent: Some(StudySourceRef::Column { col: 1 }),
        independent_unit: Some(StudySourceRef::Column { col: 1 }),
        quantity_label: Some(String::from("Cell viability")),
        units: Some(String::from("%")),
        reference_group: Some(StudySourceRef::Level { col: 0, level_index: Some(0), label: Some(String::from("Vehicle")) }),
        normalization_basis: Some(StudyNormalizationBasis::Reference {
            source: StudySourceRef::Level { col: 0, level_index: Some(0), label: Some(String::from("Vehicle")) },
        }),
    });
    let filter = ImportFilterSpec {
        missing_sentinels: vec![String::from("NA"), String::from("BLQ")],
        excluded_sentinels: vec![String::from("EXCL"), String::from("QC_FAIL")],
        filter_pattern: Some(String::from("valid")),
        ..ImportFilterSpec::default()
    };
    ds_mv.linked_regions.push(make_external_csv_link(
        "link-ext-1",
        "/tmp/assay_export.csv",
        Some("assay_export.csv"),
        4,
        4,
        filter,
        Some(vec![CellCoord::new(0, 0, 0)]),
    ));
    ds_mv.origin = Some(SheetOrigin::new("incoming.csv", "csv", "2027-01-02T08:00:00Z").unwrap());
    doc.add_data_sheet(ds_mv).unwrap();

    // 2. Column and XY tables for analysis & figure checks.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(5.0 + r as f64);
        col.data_sets[1].cells[r][0] = Cell::number(12.0 + r as f64);
    }
    let ds_col = DataSheet::new("d-col", "Column Assay", TableArchetype::Column(col)).unwrap();
    doc.add_data_sheet(ds_col).unwrap();

    let mut xy = XyTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 5).unwrap();
    xy.data_sets[0].title = String::from("Dose Curve");
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(2.0 + (r as f64) * 4.0);
    }
    let ds_xy = DataSheet::new("d-xy", "Dose Response", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds_xy).unwrap();

    // 3. Info sheet with v19 `{{file:save_date}}` and `{{file:sheet_name}}` dynamic file tokens.
    let mut info = InfoSheet::new_preseeded("info-1", "Experiment Info").unwrap();
    info.notes_markdown = String::from("Saved {{file:save_date}} on sheet {{file:sheet_name}} ({{file:filename}})");
    doc.add_info_sheet(info).unwrap();

    // 4. Computed ResultSheet carrying EVERY v0.5.0..HEAD result metadata field.
    let two_group = TwoGroupSpec { difference_direction: Some(curvebook_doc::DifferenceDirection::SecondMinusFirst), ..TwoGroupSpec::default() };
    let mut res_computed = ResultSheet::new(AnalysisSpec::new("res-comp", "d-col", AnalysisKind::TwoGroupComparison(two_group)).unwrap()).unwrap();
    res_computed.status = ResultStatus::UpToDate;
    res_computed.tabs.push(ResultTab {
        id: String::from("main"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Estimate")],
        row_labels: vec![String::from("Difference")],
        rows: vec![vec![ResultCell::Number { value: 7.0, prefix: None, units: Some(String::from("%")) }]],
        footnotes: vec![String::from("Two-sided Welch t-test")],
    });
    res_computed.scalars.push(ResultScalarEntry { key: String::from("diff"), data_set_index: None, value: 7.0, units: Some(String::from("%")) });
    res_computed.fit_precision_classes.push(DatasetFitPrecision::with_secondary(
        0,
        FitPrecisionClass::ExactZeroResidual,
        vec![FitPrecisionClass::BoundActive],
    ));
    res_computed.fitted_curve_support.push(FittedCurveSupport {
        data_set_index: 0,
        observed_x_range: Some((1.0, 5.0)),
        band_kind: Some(FitBandKind::SimultaneousWorkingHotelling),
        extrapolated_midpoints: vec![ExtrapolatedMidpoint { name: String::from("EC50"), x: 6.2, y: Some(50.0) }],
    });
    res_computed.producer_revision = Some(ProducerRevision::new("0.5.0", CURRENT_SCHEMA_VERSION, Some(String::from("fe3abb941"))));
    res_computed.residual_definition =
        Some(ResidualDefinition::new(ResidualKind::GroupStandardized, "Welch group-standardized residuals").with_qq_reference_line_for_n(8));
    res_computed.origin = Some(SheetOrigin::new("source.curvebook", "curvebook", "2027-01-02T08:00:00Z").unwrap());
    doc.add_result_sheet(res_computed).unwrap();

    // 5. FrozenStale result sheet + v0.5.0 ROC / Contingency / Survival analysis specs.
    let roc_spec = RocSpec {
        abnormal_direction: RocAbnormalDirection::LowerIsPositive,
        evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
        ..RocSpec::default()
    };
    let mut res_frozen = ResultSheet::new(AnalysisSpec::new("res-roc", "d-col", AnalysisKind::RocCurve(roc_spec)).unwrap()).unwrap();
    res_frozen.frozen = true;
    res_frozen.status = ResultStatus::FrozenStale;
    res_frozen.producer_revision = Some(ProducerRevision::new("0.4.9", 17, None));
    doc.add_result_sheet(res_frozen).unwrap();

    let cont = ContingencySpec { expected_input_mode: Some(ExpectedInputMode::Counts), ..ContingencySpec::default() };
    let res_cont = ResultSheet::new(AnalysisSpec::new("res-cont", "d-col", AnalysisKind::Contingency(cont)).unwrap()).unwrap();
    doc.add_result_sheet(res_cont).unwrap();

    let surv = SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: Default::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        status_codes: Some(curvebook_doc::SurvivalStatusCodes {
            event: Some(SurvivalStatusCode::Text(String::from("Dead"))),
            censored: Some(SurvivalStatusCode::Text(String::from("Alive"))),
        }),
        treat_other_as: Default::default(),
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: Default::default(),
    };
    let res_surv = ResultSheet::new(AnalysisSpec::new("res-surv", "d-col", AnalysisKind::Survival(surv)).unwrap()).unwrap();
    doc.add_result_sheet(res_surv).unwrap();

    // 6. Imported result sheet (must stay Imported on save/reopen and be stripped from `.cbtemplate`).
    let mut res_imp =
        ResultSheet::new(AnalysisSpec::new("res-imp", "d-col", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap()).unwrap();
    res_imp.status = ResultStatus::Imported;
    res_imp.provenance = ResultProvenance::Imported {
        source_format: String::from("pzfx"),
        original_kind_label: String::from("Legacy ANOVA"),
        reason: String::from("Imported snapshot"),
    };
    doc.add_result_sheet(res_imp).unwrap();

    // 7. GraphSheet with `FigureCaptionSpec` (R38.9) + v19 `{{file:save_date}}`/`{{file:sheet_name}}` hooks.
    let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[1]);
    gspec.title = String::from("Figure {{file:sheet_name}} ({{file:save_date}})");
    gspec.caption = Some(FigureCaptionSpec {
        spans: vec![
            CaptionSpan {
                id: String::from("sp-linked"),
                kind: CaptionSpanKind::LinkedClause {
                    clause_key: String::from("group_count:0"),
                    binding: CaptionBindingTarget::Group {
                        source_sheet_id: SheetId::new("d-col"),
                        group_index: 0,
                        expected_label: Some(String::from("Control")),
                    },
                    last_value: Some(String::from("n = 4")),
                    required_qualification: true,
                },
            },
            CaptionSpan {
                id: String::from("sp-imp-result"),
                kind: CaptionSpanKind::LinkedClause {
                    clause_key: String::from("omnibus_p"),
                    binding: CaptionBindingTarget::Result { result_sheet_id: SheetId::new("res-imp") },
                    last_value: Some(String::from("P = 0.01")),
                    required_qualification: false,
                },
            },
            CaptionSpan { id: String::from("sp-prose"), kind: CaptionSpanKind::AuthorProse { text: String::from(" Mean ± SD across replicates.") } },
            CaptionSpan {
                id: String::from("sp-override"),
                kind: CaptionSpanKind::OverriddenFact {
                    clause_key: String::from("axis_unit:Y"),
                    binding: CaptionBindingTarget::AxisUnit { axis: CaptionAxisSlot::Y },
                    literal_text: String::from("normalized %"),
                    last_reviewed_value: String::from("%"),
                    unit: Some(String::from("%")),
                    current_value: Some(String::from("%")),
                    review_state: CaptionSpanReviewState::Dismissed {
                        at_value: String::from("%"),
                        reason: String::from("Checked with lab notebook"),
                    },
                    required_qualification: false,
                },
            },
        ],
        auto_generated: false,
    });
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-1"),
        title: String::from("Main Figure"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    // 8. LayoutSheet with LiveGraph, LiveTable (to Imported result), TextCallout (`{{file:sheet_name}}`), and ProtrusionGridSpec.
    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-a"),
        graph_sheet_id: SheetId::new("g-1"),
        bounds_pt: curvebook_doc::RectPt { x: 20.0, y: 20.0, width: 220.0, height: 180.0 },
        scale_percent: 100.0,
        badge_override: Some(String::from("A")),
    });
    lspec.items.push(LayoutItem::LiveTable {
        id: String::from("panel-imp-tbl"),
        source_sheet_id: SheetId::new("res-imp"),
        tab_id: None,
        bounds_pt: curvebook_doc::RectPt { x: 250.0, y: 20.0, width: 160.0, height: 100.0 },
        selected_rows: None,
        selected_cols: None,
        style: Default::default(),
    });
    lspec.items.push(LayoutItem::TextCallout {
        id: String::from("callout-1"),
        markdown: String::from("Layout {{file:sheet_name}} saved {{file:save_date}}"),
        bounds_pt: curvebook_doc::RectPt { x: 20.0, y: 210.0, width: 200.0, height: 40.0 },
        font_size_pt: 10.0,
    });
    lspec.protrusion_grid = ProtrusionGridSpec {
        enabled: true,
        col_gap_pt: Some(18.0),
        row_gap_pt: None,
        placements: vec![curvebook_doc::GridPanelPlacement {
            item_id: String::from("panel-imp-tbl"),
            row: 0,
            col: 1,
            row_span: 1,
            col_span: 1,
            tell_width: true,
            tell_height: true,
        }],
        ..ProtrusionGridSpec::default()
    };
    lspec.keep_own_axis_label_panel_ids = vec![String::from("panel-imp-tbl")];
    doc.add_layout_sheet(LayoutSheet {
        id: SheetId::new("l-1"),
        title: String::from("Figure Layout"),
        spec: lspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    doc.axis_link_groups.push(AxisLinkGroup {
        id: String::from("ax-y"),
        name: String::from("Shared Y"),
        axis_slot: AxisSlot::Y,
        members: vec![SheetId::new("g-1")],
        manual_limits: Some((0.0, 25.0)),
    });

    doc
}

#[test]
fn save_reopen_v050_to_head_zip_unpacked_and_template_matrix() {
    let doc = build_v050_to_head_rich_document();

    // 1. `.curvebook` ZIP save -> reopen: exact equality, 0 warnings, streaming == serde, second round-trip.
    let zip_bytes = save_project_bytes(&doc).expect("save rich v0.5.0..HEAD .curvebook");
    let (reopened_zip, zip_warnings) = open_project_bytes_with_warnings(&zip_bytes).expect("reopen rich .curvebook");
    assert!(zip_warnings.is_empty(), "expected 0 warnings reopening rich .curvebook, got: {zip_warnings:?}");
    assert_eq!(reopened_zip, doc, "ZIP reopen must match original ProjectDocument verbatim");

    let zip_raw = ZipArchive::from_bytes(&zip_bytes).unwrap();
    let serde_doc: ProjectDocument = serde_json::from_slice(zip_raw.get("document.json").unwrap()).expect("standard serde parse");
    assert_eq!(reopened_zip, serde_doc, "streaming deserializer must match standard serde deserialization");

    let zip_bytes_2 = save_project_bytes(&reopened_zip).unwrap();
    assert_eq!(open_project_bytes(&zip_bytes_2).unwrap(), doc, "second ZIP round-trip must match");

    // 2. `.curvebook.d/` unpacked save -> reopen: exact equality with original and ZIP, 0 warnings.
    let dir = TempDirGuard::new("save-reopen-unpacked").unwrap();
    let unpacked_dir = dir.path().join("study.curvebook.d");
    save_project_unpacked_dir(&doc, &unpacked_dir).expect("save rich .curvebook.d/");
    let (reopened_dir, dir_warnings) = open_project_unpacked_dir_with_warnings(&unpacked_dir).expect("reopen rich .curvebook.d/");
    assert!(dir_warnings.is_empty(), "expected 0 warnings reopening rich .curvebook.d/, got: {dir_warnings:?}");
    assert_eq!(reopened_dir, doc, "unpacked .curvebook.d/ reopen must match original ProjectDocument");
    assert_eq!(reopened_dir, reopened_zip, "unpacked .curvebook.d/ and .curvebook ZIP must reopen identically");

    // 3. `.cbtemplate` with v19 `TemplateMetadata`: preserves reusable structure & metadata, strips ALL cached results & raw data.
    let meta = TemplateMetadata {
        title: String::from("Viability Assay Template"),
        category: String::from("Assay QC"),
        description: String::from("Standardized viability assay with study declarations and live captions."),
        instructions: Some(String::from("Paste raw fluorescence into Response column.")),
        help_topic: Some(String::from("templates/assay-qc")),
    };
    let tpl_bytes = save_template_bytes_with_metadata(&doc, Some(&meta), None).expect("save .cbtemplate with TemplateMetadata");
    let (peeked_meta, peek_warnings) = peek_template_metadata_bytes(&tpl_bytes).expect("peek template metadata");
    assert!(peek_warnings.is_empty(), "peek warnings: {peek_warnings:?}");
    assert_eq!(peeked_meta.as_ref(), Some(&meta), "peeked TemplateMetadata must match saved metadata");

    let (tpl_doc, loaded_meta, tpl_warnings) = open_template_bytes_with_metadata(&tpl_bytes).expect("open .cbtemplate");
    assert!(tpl_warnings.is_empty(), "template open warnings: {tpl_warnings:?}");
    assert_eq!(loaded_meta.as_ref(), Some(&meta), "loaded TemplateMetadata must match saved metadata");

    let (inst_doc, inst_warnings) = instantiate_template_bytes_with_warnings(&tpl_bytes, Some("Fresh Run")).expect("instantiate .cbtemplate");
    assert!(inst_warnings.is_empty(), "instantiate warnings: {inst_warnings:?}");
    assert_eq!(inst_doc.title, "Fresh Run");

    // Reusable study_design and caption structure must survive template save & instantiate.
    assert_eq!(
        tpl_doc.data_sheet(&SheetId::new("d-mv")).unwrap().study_design,
        doc.data_sheet(&SheetId::new("d-mv")).unwrap().study_design,
        ".cbtemplate must preserve DataSheet::study_design"
    );
    assert_eq!(
        inst_doc.data_sheet(&SheetId::new("d-mv")).unwrap().study_design,
        doc.data_sheet(&SheetId::new("d-mv")).unwrap().study_design,
        "instantiated template must preserve DataSheet::study_design"
    );
    assert!(
        tpl_doc.data_sheet(&SheetId::new("d-mv")).unwrap().linked_regions.is_empty(),
        ".cbtemplate must strip external file links so host paths never leak"
    );
    assert!(tpl_doc.result_sheet(&SheetId::new("res-imp")).is_none(), ".cbtemplate must strip Imported result snapshots");

    // Caption spans bound to a dropped Imported result sheet must not remain dangling in `.cbtemplate`.
    if let Some(ref caption) = tpl_doc.graph_sheet(&SheetId::new("g-1")).unwrap().spec.caption {
        for span in &caption.spans {
            let dangling = match &span.kind {
                CaptionSpanKind::LinkedClause { binding, .. } | CaptionSpanKind::OverriddenFact { binding, .. } => match binding {
                    CaptionBindingTarget::Result { result_sheet_id } | CaptionBindingTarget::Comparison { result_sheet_id, .. } => {
                        result_sheet_id.as_str() == "res-imp"
                    }
                    CaptionBindingTarget::CountingUnit { result_sheet_id: Some(id), .. } => id.as_str() == "res-imp",
                    _ => false,
                },
                CaptionSpanKind::AuthorProse { .. } | CaptionSpanKind::RemovedOptionalPlaceholder { .. } => false,
            };
            assert!(!dangling, ".cbtemplate must not leave caption span `{}` bound to dropped Imported result `res-imp`", span.id);
        }
    }

    // Every surviving ResultSheet in `.cbtemplate` must have ALL cached result outputs cleared.
    for rs in &tpl_doc.result_sheets {
        assert!(!rs.frozen, "template result `{}` must clear frozen", rs.id);
        assert_eq!(rs.status, ResultStatus::Dirty, "template result `{}` must reset status to Dirty", rs.id);
        assert!(rs.tabs.is_empty(), "template result `{}` must clear tabs", rs.id);
        assert!(rs.scalars.is_empty(), "template result `{}` must clear scalars", rs.id);
        assert!(rs.fit_precision_classes.is_empty(), "template result `{}` must clear fit_precision_classes", rs.id);
        assert!(rs.fitted_curve_support.is_empty(), "template result `{}` must clear fitted_curve_support", rs.id);
        assert!(rs.producer_revision.is_none(), "template result `{}` must clear producer_revision", rs.id);
        assert!(rs.residual_definition.is_none(), "template result `{}` must clear residual_definition", rs.id);
        assert!(rs.p_value_method.is_none(), "template result `{}` must clear p_value_method", rs.id);
        assert!(rs.observation_accounting.is_none(), "template result `{}` must clear observation_accounting", rs.id);
        assert!(rs.origin.is_none(), "template result `{}` must clear origin", rs.id);
    }

    // 4. Future schema (`CURRENT_SCHEMA_VERSION + 1`) refusal on open AND overwrite preflight for ZIP & unpacked.
    let future_ver = CURRENT_SCHEMA_VERSION + 1;
    let future_zip = rewrite_archive_json(
        &zip_bytes,
        |d| {
            d["schema_version"] = json!(future_ver);
        },
        |m| {
            m["schema_version"] = json!(future_ver);
        },
    );
    assert!(matches!(
        open_project_bytes(&future_zip),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported })
            if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));
    assert!(matches!(
        ensure_existing_archive_not_newer_bytes(&future_zip),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported })
            if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));

    let future_unpacked = dir.path().join("future.curvebook.d");
    save_project_unpacked_dir(&doc, &future_unpacked).unwrap();
    let manifest_path = future_unpacked.join("manifest.json");
    let mut manifest: ArchiveManifest = serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
    manifest.schema_version = future_ver;
    std::fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    assert!(matches!(
        ensure_existing_unpacked_dir_not_newer(&future_unpacked),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported })
            if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));
    assert!(matches!(
        save_project_unpacked_dir(&doc, &future_unpacked),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported })
            if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));
}

fn make_v13_base_doc() -> ProjectDocument {
    let mut v13_base = ProjectDocument::new("V13 Migration Guard").unwrap();
    let ds =
        DataSheet::new("d1", "Scatter", TableArchetype::Xy(XyTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 3).unwrap())).unwrap();
    let gs = GraphSheet {
        id: SheetId::new("g1"),
        title: String::from("Dense Scatter"),
        initialized: true,
        spec: GraphSpec::default_for_data_sheet(&ds),
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    };
    let lspec = LayoutSpec {
        col_gutter_pt: 24.0,
        row_gutter_pt: 24.0,
        protrusion_grid: ProtrusionGridSpec { enabled: true, col_gap_pt: Some(12.0), row_gap_pt: Some(18.0), ..ProtrusionGridSpec::default() },
        ..LayoutSpec::default()
    };
    let ls =
        LayoutSheet { id: SheetId::new("l1"), title: String::from("Layout"), spec: lspec, floating_notes: Vec::new(), color_tag: None, origin: None };
    v13_base.add_data_sheet(ds).unwrap();
    v13_base.add_graph_sheet(gs).unwrap();
    v13_base.add_layout_sheet(ls).unwrap();
    v13_base
}

#[test]
fn guard_v13_protrusion_gutter_sentinel_migrates_to_inherit() {
    let v13_base = make_v13_base_doc();
    let v13_bytes = rewrite_archive_json(
        &save_project_bytes(&v13_base).unwrap(),
        |d| {
            d["schema_version"] = json!(13);
            d["layout_sheets"][0]["spec"]["protrusion_grid"]["col_gap_pt"] = json!(12.0);
            d["layout_sheets"][0]["spec"]["protrusion_grid"]["row_gap_pt"] = json!(18.0);
        },
        |m| {
            m["schema_version"] = json!(13);
        },
    );
    let migrated_v13 = open_project_bytes(&v13_bytes).expect("v13 archive must migrate cleanly");
    assert_eq!(
        migrated_v13.layout_sheets[0].spec.protrusion_grid.col_gap_pt, None,
        "CB-1408: v13 default 12.0 pt protrusion gutter sentinel must migrate to None (inherit)"
    );
    assert_eq!(
        migrated_v13.layout_sheets[0].spec.protrusion_grid.row_gap_pt,
        Some(18.0),
        "non-default 18.0 pt protrusion gutter must remain explicit"
    );
}

#[test]
fn guard_v13_dense_scatter_keeps_vector_rendering() {
    let v13_base = make_v13_base_doc();
    let v13_bytes = rewrite_archive_json(
        &save_project_bytes(&v13_base).unwrap(),
        |d| {
            d["schema_version"] = json!(13);
            d["graph_sheets"][0]["spec"].as_object_mut().unwrap().remove("rasterize_dense_scatter_threshold");
        },
        |m| {
            m["schema_version"] = json!(13);
        },
    );
    let migrated_v13 = open_project_bytes(&v13_bytes).expect("v13 archive must migrate cleanly");
    assert_eq!(
        migrated_v13.graph_sheets[0].spec.rasterize_dense_scatter_threshold,
        Some(0),
        "CB-2007: v13 graph without rasterize_dense_scatter_threshold must migrate to Some(0) (vector)"
    );
}

#[test]
fn guard_v020_legacy_axis_and_color_values_normalize_on_open() {
    let mut v13_base = make_v13_base_doc();
    v13_base.graph_sheets[0].spec.multivariate = Some(curvebook_doc::MultivariateGraphEncoding {
        plot_mode: curvebook_doc::MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 0,
        color: curvebook_doc::ColorChannelMapping::Continuous {
            column: 0,
            ramp: curvebook_palette::ColorRamp::default(),
            domain_clamp: Some((2.0, 10.0)),
            scale: Default::default(),
            color_bins: None,
            lowclip: None,
            highclip: None,
            nan_color: None,
            center: None,
        },
        size: curvebook_doc::SizeChannelMapping::Constant { radius_pt: 3.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let v020_bytes = rewrite_archive_json(
        &save_project_bytes(&v13_base).unwrap(),
        |d| {
            d["schema_version"] = json!(8);
            d["graph_sheets"][0]["spec"]["x_axis"]["segments"][0]["major_tick_interval"] = json!(0.0);
            d["graph_sheets"][0]["spec"]["y_axis"]["gap_width_pt"] = json!(-2.0);
            d["graph_sheets"][0]["spec"]["multivariate"]["color"]["Continuous"]["domain_clamp"] = json!([10.0, 2.0]);
        },
        |m| {
            m["schema_version"] = json!(8);
        },
    );
    // Strict GraphSheet deserialization must still reject the invalid legacy values.
    let zip = ZipArchive::from_bytes(&v020_bytes).unwrap();
    let raw_doc: Value = serde_json::from_slice(zip.get("document.json").unwrap()).unwrap();
    assert!(
        serde_json::from_value::<GraphSheet>(raw_doc["graph_sheets"][0].clone()).is_err(),
        "strict GraphSheet deserialization must still reject invalid legacy axis/color values"
    );

    let (opened_v020, v020_warnings) =
        open_project_bytes_with_warnings(&v020_bytes).expect("CB-1553: v0.2.0 legacy axis values must normalize on load");
    assert!(!v020_warnings.is_empty(), "CB-1553: normalizing legacy axis values must emit load warnings");
    assert!(opened_v020.graph_sheets[0].spec.x_axis.segments[0].major_tick_interval.is_none());
    assert!(opened_v020.graph_sheets[0].spec.y_axis.gap_width_pt >= 0.0);
    if let Some(mv) = &opened_v020.graph_sheets[0].spec.multivariate
        && let curvebook_doc::ColorChannelMapping::Continuous { domain_clamp: Some((lo, hi)), .. } = mv.color
    {
        assert!(lo < hi, "CB-1553: reversed domain_clamp must normalize to ascending (2.0, 10.0), got ({lo}, {hi})");
    } else {
        panic!("expected normalized Continuous color domain_clamp");
    }
}

#[test]
fn guard_v030_progressive_jpeg_reopens_cleanly() {
    let mut jpeg_doc = ProjectDocument::new("Progressive JPEG Guard").unwrap();
    jpeg_doc
        .add_data_sheet(
            DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap())).unwrap(),
        )
        .unwrap();
    let prog_jpeg = minimal_progressive_jpeg(4000, 3000);
    let asset_id = curvebook_doc::image::content_addressed_asset_id(&prog_jpeg);
    jpeg_doc.image_assets.push(ProjectImageAsset { asset_id, media_type: ImageMimeKind::Jpeg, pixel_size: (4000, 3000), bytes: prog_jpeg });
    let jpeg_bytes = save_project_bytes(&jpeg_doc).expect("save project with 4000x3000 progressive JPEG");
    let (reopened_jpeg, _jpeg_warnings) =
        open_project_bytes_with_warnings(&jpeg_bytes).expect("CB-1444: progressive 4000x3000 JPEG must reopen cleanly");
    assert_eq!(reopened_jpeg.image_assets.len(), 1);
}

#[test]
fn guard_large_uneven_linked_csv_reopens_identically() {
    let mut linked_doc = ProjectDocument::new("Large Linked CSV").unwrap();
    let mut ds_big =
        DataSheet::new("d-big", "Big Link", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6_000).unwrap()))
            .unwrap();
    let mut owned = Vec::with_capacity(12_000);
    for r in 0..6_000 {
        owned.push(CellCoord::new(r, 0, 0));
        owned.push(CellCoord::new(r, 1, 0));
    }
    ds_big.linked_regions.push(make_external_csv_link(
        "big-csv",
        "/tmp/big.csv",
        Some("big.csv"),
        6_000,
        2,
        ImportFilterSpec::default(),
        Some(owned),
    ));
    linked_doc.add_data_sheet(ds_big).unwrap();
    let linked_bytes = save_project_bytes(&linked_doc).expect("save large linked CSV");
    let reopened_linked = open_project_bytes(&linked_bytes).expect("CB-1591: large linked CSV (>10k cells) must reopen");
    assert_eq!(reopened_linked.data_sheets[0].linked_regions[0].owned_cells.as_ref().unwrap().len(), 12_000);
}

#[test]
fn guard_large_v030_checkpoints_upgrade_cleanly() {
    let mut cp_doc = ProjectDocument::new("Large Checkpoints").unwrap();
    cp_doc
        .add_data_sheet(
            DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap())).unwrap(),
        )
        .unwrap();
    let base_snap = serde_json::to_string(&cp_doc).unwrap();
    // 5 x 14 MiB exceeds the old 64 MiB JSON DOM cap while staying under checkpoint limits (`CB-1592`).
    let pad = " ".repeat(14_000_000);
    let padded_snap = format!("{base_snap}{pad}");
    for i in 0..5 {
        cp_doc.checkpoints.push(NamedCheckpoint {
            id: format!("cp-{i}"),
            name: format!("Checkpoint {i}"),
            note: String::new(),
            created_utc: String::from("2026-12-01T00:00:00Z"),
            snapshot_json: padded_snap.clone(),
        });
    }
    let cp_v14 = rewrite_archive_json(
        &save_project_bytes(&cp_doc).unwrap(),
        |d| {
            d["schema_version"] = json!(14);
        },
        |m| {
            m["schema_version"] = json!(14);
        },
    );
    let reopened_cp = open_project_bytes(&cp_v14).expect("CB-1592: schema 14 checkpoints must reopen cleanly");
    assert_eq!(reopened_cp.checkpoints.len(), 5);
}

#[test]
fn guard_oversized_manifest_refused_on_save_not_reopen() {
    let mut huge_manifest_doc = ProjectDocument::new("Huge Manifest").unwrap();
    let escaping_title = "\"".repeat(MAX_TITLE_BYTES);
    for i in 0..curvebook_doc::MAX_SHEETS_PER_PROJECT {
        let mut info = InfoSheet::new_preseeded(format!("i-{i}"), &escaping_title).unwrap();
        info.notes_markdown.clear();
        huge_manifest_doc.add_info_sheet(info).unwrap();
    }
    match save_project_bytes(&huge_manifest_doc) {
        Ok(bytes) => {
            open_project_bytes(&bytes).expect("CB-1593: any saved archive must reopen without manifest budget failure");
        }
        Err(err) => {
            assert!(
                matches!(err, FormatError::FileTooLarge { .. } | FormatError::Doc(_)),
                "expected FileTooLarge/Doc error for oversized manifest, got {err:?}"
            );
        }
    }
}

#[test]
fn guard_v17_migration_never_fabricates_producer_revision() {
    let mut v17_res_doc = ProjectDocument::new("V17 Provenance").unwrap();
    v17_res_doc
        .add_data_sheet(
            DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap())).unwrap(),
        )
        .unwrap();
    let mut rs = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap()).unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.producer_revision = None;
    v17_res_doc.add_result_sheet(rs).unwrap();
    let v17_bytes = rewrite_archive_json(
        &save_project_bytes(&v17_res_doc).unwrap(),
        |d| {
            d["schema_version"] = json!(17);
        },
        |m| {
            m["schema_version"] = json!(17);
        },
    );
    let reopened_v17 = open_project_bytes(&v17_bytes).expect("open v17 result sheet");
    assert_eq!(reopened_v17.result_sheets[0].producer_revision, None, "opening v17 must never fabricate producer_revision");
    let resaved_v17 = save_project_bytes(&reopened_v17).unwrap();
    assert_eq!(
        open_project_bytes(&resaved_v17).unwrap().result_sheets[0].producer_revision,
        None,
        "resaving v17 without recalculating must never fabricate producer_revision"
    );
}

#[test]
fn guard_legacy_advisory_origin_round_trips_in_archive_and_unpacked_dir() {
    use curvebook_doc::{LegacyAdvisoryOrigin, ProducerRevision};

    let mut doc = ProjectDocument::new("F7 Legacy Advisory Origin").unwrap();
    doc.add_data_sheet(
        DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap())).unwrap(),
    )
    .unwrap();
    let old_rev = ProducerRevision::new("0.3.0", 12, None);
    let cur_rev = ProducerRevision::new("0.5.0", CURRENT_SCHEMA_VERSION, None);

    let mut rs_confirmed =
        ResultSheet::new(AnalysisSpec::new("r-conf", "d1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap()).unwrap();
    rs_confirmed.status = ResultStatus::UpToDate;
    rs_confirmed.producer_revision = Some(cur_rev.clone());
    rs_confirmed.legacy_advisory_origin = Some(LegacyAdvisoryOrigin::Confirmed { revision: old_rev.clone() });

    let mut rs_unknown =
        ResultSheet::new(AnalysisSpec::new("r-unk", "d1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap()).unwrap();
    rs_unknown.status = ResultStatus::UpToDate;
    rs_unknown.producer_revision = Some(cur_rev.clone());
    rs_unknown.legacy_advisory_origin = Some(LegacyAdvisoryOrigin::UnknownOrigin);

    doc.add_result_sheet(rs_confirmed).unwrap();
    doc.add_result_sheet(rs_unknown).unwrap();

    // Packed `.curvebook` archive round-trip (exercises streaming_result_sheet.rs).
    let bytes = save_project_bytes(&doc).unwrap();
    let reopened = open_project_bytes(&bytes).unwrap();
    assert_eq!(reopened.result_sheets[0].producer_revision.as_ref(), Some(&cur_rev));
    assert_eq!(reopened.result_sheets[0].legacy_advisory_origin, Some(LegacyAdvisoryOrigin::Confirmed { revision: old_rev.clone() }));
    assert_eq!(reopened.result_sheets[1].producer_revision.as_ref(), Some(&cur_rev));
    assert_eq!(reopened.result_sheets[1].legacy_advisory_origin, Some(LegacyAdvisoryOrigin::UnknownOrigin));

    // Unpacked `.curvebook.d` directory round-trip.
    let dir = TempDirGuard::new("f7_legacy_advisory_origin").unwrap();
    let unpacked = dir.path().join("f7.curvebook.d");
    save_project_unpacked_dir(&doc, &unpacked).unwrap();
    let (reopened_dir, _warnings) = open_project_unpacked_dir_with_warnings(&unpacked).unwrap();
    assert_eq!(reopened_dir.result_sheets[0].legacy_advisory_origin, Some(LegacyAdvisoryOrigin::Confirmed { revision: old_rev }));
    assert_eq!(reopened_dir.result_sheets[1].legacy_advisory_origin, Some(LegacyAdvisoryOrigin::UnknownOrigin));
}
