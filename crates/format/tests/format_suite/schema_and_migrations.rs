//! Schema migrations (`v0..v8`), `.cbplate` persistence, embedded image assets, archive forward
//! safety, non-finite float rejection, JSON/batch/preferences schema contracts, and platform-level
//! save/path invariants.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::common::{
    RawZipEntry, TempDirGuard, bracket_spec, build_archive_zip, build_archive_zip_from_value, build_raw_zip, build_zip_entries, callout_item,
    col_sheet, create_sparse_file, encode_rgb_jpeg, encode_rgba_png, encode_rgba_tiff, live_graph_item, make_array_bomb_json,
    make_nested_empty_array_json, make_valid_xy_x_cells_bomb, param_rule, result_sheet_with_kind, rnum, sample_audit_project, sample_column_project,
    xy_sheet,
};
use curvebook_doc::{
    AdditionalTick, AnalysisKind, AnalysisSpec, AreaFillSpec, AreaUnderCurveSpec, AucBaseline, AxisThreshold, CURRENT_SCHEMA_VERSION, Cell,
    CellCoord, CellExclusionNote, CellValue, ColorChannelMapping, ColumnDesignHint, ColumnEqualsFilter, ColumnTable, ConnectingLineStyle,
    ConstantValue, ContingencySpec, ContingencyTable, CropInsetsPt, DataSheet, DescriptiveSpec, DocError, ErrorBarSpec, FactorialAnovaSpec,
    FitMethod, FloatingNote, GraphAnnotation, GraphSheet, GraphicalDataObject, GroupedTable, ImageBorderSpec, ImageMimeKind, ImportFilterSpec,
    ImportLinkSpec, InfoSheet, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, LineConnectionKind, LinkSource, LinkedDataRegion,
    MAX_IMAGE_ASSET_BYTES, MAX_TITLE_BYTES, MathTransformPreset, MultipleRowTestsSpec, MultipleVariablesTable, MultiplicitySpec,
    MultivariateGraphEncoding, MultivariatePlotMode, NestedAnalysisSpec, NestedGroupColumn, NestedTable, NonlinearFitSpec, NormalizeAnchor,
    OneWayAnovaSpec, OutlierSpec, ParameterScope, PartsOfWholeTable, PlateCellOrigin, PlateGeometry, PlateWellRole, PointStyleOverride,
    ProjectDocument, ProjectImageAsset, RectPt, ReplicateLineMode, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SequenceProgression,
    SheetCellRange, SheetId, SimulationNoise, SizeChannelMapping, SizePt, SubcolumnMode, SurvivalAnalysisSpec, SurvivalTable, TableArchetype,
    TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec, WeightingScheme, XColumnMode, XyTable, content_addressed_asset_id,
};
use curvebook_format::{
    ArchiveManifest, CURRENT_PLATE_MAP_VERSION, DESC_PLATE_MAP, ExportOptions, ExportSource, FormatDescriptor, FormatError, FormatKind,
    FormatRegistry, MAX_ARCHIVE_FILE_BYTES, MAX_ZIP_ENTRIES, PLATE_MAP_EXTENSION, PlateMapFile, VersionStep, ZipArchive, ZipLimits, ZipWriter,
    batch_v1_schema, import_prism_bytes, ingest_image_asset, instantiate_template_bytes, journal_record_schema, load_cbplate_file,
    migrate_document_json, open_archive_bytes, open_project_bytes, open_project_file, open_project_unpacked_dir, open_template_bytes,
    parse_cbplate_json, preferences_schema, save_cbplate_file, save_project_bytes, save_project_file, save_project_unpacked_dir, save_template_bytes,
    save_template_file, serialize_cbplate_json, strip_project_data_for_template, upgrade, validate_batch_manifest_version, validate_image_asset,
    validate_project_document,
};
use curvebook_palette::colormap::MAX_CUSTOM_STOPS;
use curvebook_palette::{CanvasPreviewFilter, ColorRamp, ColorStop, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_platform::{PathResolver, PlatformError, ProcessCommand, WorkdirGuard, write_atomic};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

fn base_image_project() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Image Asset Test").unwrap();
    let ds = col_sheet("data-1", 2, 3);
    let gs = GraphSheet::new_uninitialized_for_data("graph-1", &ds).unwrap();
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(gs).unwrap();
    doc.add_layout_sheet(LayoutSheet::new("layout-1", "Figure 1", LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm)).unwrap()).unwrap();
    doc
}

fn noop_version_step(_val: &mut Value) -> Result<(), FormatError> {
    Ok(())
}

fn build_v8_plate_project() -> Result<ProjectDocument, FormatError> {
    let mut doc = ProjectDocument::new("Microplate Kinetic Study")?;

    let mut info = InfoSheet::new_preseeded("info-1", "Run Metadata")?;
    info.set_constant("Temperature", ConstantValue::Number(37.0), Some(String::from("C")))?;
    doc.add_info_sheet(info)?;

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?;
    if let [ds0, ds1] = col.data_sets.as_mut_slice() {
        ds0.title = String::from("Compound 1");
        ds1.title = String::from("Buffer");
        if let [r0, r1, r2] = ds0.cells.as_mut_slice() {
            *r0 = vec![Cell::number(112.5)];
            *r1 = vec![Cell::excluded_number(999.0)];
            *r2 = vec![Cell::number(108.0)];
        }
        if let [r0, r1, r2] = ds1.cells.as_mut_slice() {
            *r0 = vec![Cell::number(10.0)];
            *r1 = vec![Cell::number(11.0)];
            *r2 = vec![Cell::number(9.5)];
        }
    }
    let mut col_sheet = DataSheet::new("plate-screen", "Screen AUC", TableArchetype::Column(col))?;
    col_sheet.info_sheet_id = Some(SheetId::new("info-1"));
    col_sheet.exclusion_notes.push(CellExclusionNote {
        coord: CellCoord::new(1, 0, 0),
        reason_tag: String::from("pipetting_error"),
        note: String::from("Bubble in well G12"),
        timestamp_utc: String::from("2026-01-01T00:00:00Z"),
    });
    col_sheet.plate_well_origins = vec![
        PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
        PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: String::from("G12") },
        PlateCellOrigin { coord: CellCoord::new(2, 0, 0), well: String::from("H12") },
        PlateCellOrigin { coord: CellCoord::new(0, 1, 0), well: String::from("A12") },
    ];
    let src = LinkSource::ExternalDelimitedFile { path: "kinetic.csv".into(), delimiter: ',', decimal_separator: '.', relative_path: None };
    let filter =
        ImportFilterSpec { row_match: Some(ColumnEqualsFilter { column: 0, equals: "Em 460".into(), drop_column: true }), ..Default::default() };
    let spec = ImportLinkSpec { source: src, filter, placement: Default::default() };
    col_sheet.add_linked_region(LinkedDataRegion::new(
        "link-1",
        spec,
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 1, 0)),
        "Filtered channel Em 460",
        None,
    ))?;
    doc.add_data_sheet(col_sheet)?;

    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 3)?;
    xy.x_title = String::from("Time (s)");
    for (r, t) in [0.0, 30.0, 60.0].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(t))?;
    }
    if let [ds0, ds1] = xy.data_sets.as_mut_slice() {
        ds0.title = String::from("A01");
        ds1.title = String::from("A02");
        if let [r0, r1, r2] = ds0.cells.as_mut_slice() {
            *r0 = vec![Cell::number(1.0)];
            *r1 = vec![Cell::number(4.0)];
            *r2 = vec![Cell::number(2.0)];
        }
        if let [r0, r1, r2] = ds1.cells.as_mut_slice() {
            *r0 = vec![Cell::number(0.5)];
            *r1 = vec![Cell::number(1.5)];
            *r2 = vec![Cell::number(1.0)];
        }
    }
    let xy_sheet = DataSheet::new("kinetic-em460", "Kinetic Em 460", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(xy_sheet)?;

    let auc_spec = AreaUnderCurveSpec {
        baseline: AucBaseline::FirstPoint,
        x_min: Some(0.0),
        x_max: Some(60.0),
        independent_time_points: false,
        replicate_mode: None,
        min_peak_height: 0.25,
        min_area_fraction: 0.05,
    };
    let analysis = AnalysisSpec::new("auc-1", "kinetic-em460", AnalysisKind::AreaUnderCurve(auc_spec))?;
    let mut res = ResultSheet::new(analysis)?;
    res.status = ResultStatus::UpToDate;
    doc.add_result_sheet(res)?;
    Ok(doc)
}

fn sample_plate_map(geometry: PlateGeometry, name: &str) -> Result<PlateMapFile, FormatError> {
    let mut wells = vec![PlateWellRole::Excluded; geometry.well_count()];
    if let Some(slot) = wells.get_mut(0) {
        *slot = PlateWellRole::Treatment { group_name: String::from("Compound 1"), dilution_x: -6.0, replicate: 0 };
    }
    if let Some(slot) = wells.get_mut(1) {
        *slot = PlateWellRole::Treatment { group_name: String::from("Compound 1"), dilution_x: -6.0, replicate: 1 };
    }
    if let Some(slot) = wells.get_mut(2) {
        *slot = PlateWellRole::Blank;
    }
    if let Some(slot) = wells.get_mut(3) {
        *slot = PlateWellRole::PositiveControl;
    }
    PlateMapFile::new(name, geometry, "Log[Conc] (M)", wells)
}

fn build_rich_valid_project() -> Result<ProjectDocument, FormatError> {
    let mut doc = ProjectDocument::new("Rich S06-06 Assay")?;
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Info")?)?;

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    grp.row_numeric_spacing = Some(vec![Some(1.0), Some(2.0)]);
    let mut ds = DataSheet::new("data-1", "Grouped", TableArchetype::Grouped(grp))?;
    ds.floating_notes.push(FloatingNote::new("dn-1", RectPt::new(5.0, 5.0, 60.0, 30.0), "Note"));
    doc.add_data_sheet(ds.clone())?;

    let mut fit = NonlinearFitSpec::new("four_pl");
    let mut rule = param_rule("Top", ParameterScope::Constant(100.0));
    (rule.initial_override, rule.lower_bound, rule.upper_bound) = (Some(95.0), Some(0.0), Some(200.0));
    fit.parameter_rules.push(rule);
    let mut res = result_sheet_with_kind("res-1", "data-1", AnalysisKind::NonlinearRegression(Box::new(fit)));
    res.analyzable_data = Some(ds.clone());
    doc.add_result_sheet(res)?;

    let mut gs = GraphSheet::new_uninitialized_for_data("graph-1", &ds)?;
    gs.spec.canvas_size_pt = SizePt::new(320.0, 240.0);
    gs.spec.x_axis.thresholds.push(AxisThreshold {
        value: 5.0,
        shade_to: Some(10.0),
        color: Rgba8::BLACK,
        dash_style: LineDashStyle::Solid,
        stroke_width_pt: 1.0,
        label: None,
    });
    gs.spec.x_axis.additional_ticks.push(AdditionalTick { value: 2.5, label: None, draw_gridline: false });
    let mut s = gs.spec.series[0].clone();
    s.gdo = GraphicalDataObject::ScatterAndLine {
        marker: Some(MarkerStyle {
            shape: MarkerShape::Circle,
            size_pt: 5.0,
            stroke_width_pt: 1.0,
            fill_color: Rgba8::BLACK,
            stroke_color: Rgba8::BLACK,
            fill_mode: MarkerFillMode::Filled,
        }),
        line: Some(ConnectingLineStyle {
            kind: LineConnectionKind::PointToPoint,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.5,
            color: Rgba8::BLACK,
        }),
        area_fill: Some(AreaFillSpec { baseline_y: 0.0, fill_color: Rgba8::BLACK }),
        replicate_lines: ReplicateLineMode::default(),
    };
    s.y_error_bars = Some(ErrorBarSpec::default());
    s.palette_slot = None;
    gs.spec.series.push(s);
    gs.spec.comparisons.push(bracket_spec("res-1"));
    gs.spec.annotations.push(GraphAnnotation::LineOrArrow {
        start_pt: (1.0, 2.0),
        end_pt: (3.0, 4.0),
        arrowhead: true,
        dash: LineDashStyle::Solid,
        color: Rgba8::BLACK,
        width_pt: None,
    });
    gs.spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 0,
        size_pt: Some(6.0),
        border_width_pt: Some(1.0),
        ..Default::default()
    });
    gs.spec.legend.position_pt = Some((20.0, 20.0));
    gs.floating_notes.push(FloatingNote::new("gn-1", RectPt::new(10.0, 10.0, 50.0, 25.0), "Graph Note"));
    doc.add_graph_sheet(gs)?;

    let mut lspec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    lspec.items.extend([live_graph_item("item-g", "graph-1"), callout_item("item-t", "Panel A")]);
    let mut lsheet = LayoutSheet::new("layout-1", "Fig 1", lspec)?;
    lsheet.floating_notes.push(FloatingNote::new("ln-1", RectPt::new(2.0, 2.0, 30.0, 15.0), "Layout Note"));
    doc.add_layout_sheet(lsheet)?;
    Ok(doc)
}

fn assert_save_paths_reject_nonfinite(label: &str, doc: &ProjectDocument, reject_dir: &Path) {
    assert!(matches!(validate_project_document(doc), Err(FormatError::NonFiniteFloat { .. })), "{label}: validate");
    assert!(matches!(save_project_bytes(doc), Err(FormatError::NonFiniteFloat { .. })), "{label}: save_bytes");
    assert!(matches!(save_template_bytes(doc), Err(FormatError::NonFiniteFloat { .. })), "{label}: save_template");
    assert!(matches!(save_project_unpacked_dir(doc, reject_dir), Err(FormatError::NonFiniteFloat { .. })), "{label}: save_unpacked");
}

fn synthesize_zip64_sentinel_bytes() -> Vec<u8> {
    let mut bytes =
        Vec::from(b"PK\x03\x04\x2d\x00\x00\x00\x00\x00\x00\x00\x21\x00\x00\x00\x00\x00\xff\xff\xff\xff\xff\xff\xff\xff\x0d\x00\x00\x00manifest.json");
    bytes.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&0xFFFF_u16.to_le_bytes());
    bytes.extend_from_slice(&0xFFFF_u16.to_le_bytes());
    bytes.extend_from_slice(&0xFFFF_FFFF_u32.to_le_bytes());
    bytes.extend_from_slice(&0xFFFF_FFFF_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes
}

#[test]
fn zip_and_unpacked_roundtrip_png_jpeg_tiff_externalize_bytes_and_prune_stale() {
    let (png_bytes, jpg_bytes, tif_bytes) = (encode_rgba_png(6, 4), encode_rgb_jpeg(8, 8), encode_rgba_tiff(5, 3));
    let (a_png, a_jpg, a_tif) =
        (ingest_image_asset(&png_bytes).unwrap(), ingest_image_asset(&jpg_bytes).unwrap(), ingest_image_asset(&tif_bytes).unwrap());
    assert_eq!((a_png.media_type, a_png.pixel_size), (ImageMimeKind::Png, (6, 4)));
    assert_eq!((a_jpg.media_type, a_jpg.pixel_size), (ImageMimeKind::Jpeg, (8, 8)));
    assert_eq!((a_tif.media_type, a_tif.pixel_size), (ImageMimeKind::Tiff, (5, 3)));

    let mut doc = base_image_project();
    let (id_png, id_jpg, id_tif) =
        (doc.upsert_image_asset(a_png).unwrap(), doc.upsert_image_asset(a_jpg).unwrap(), doc.upsert_image_asset(a_tif).unwrap());

    doc.graph_sheet_mut(&SheetId::new("graph-1")).unwrap().spec.annotations.extend([
        GraphAnnotation::EmbeddedImage {
            asset_id: id_png.clone(),
            bounds_pt: RectPt::new(10.0, 12.0, 60.0, 40.0),
            rotation_deg: 15.0,
            lock_aspect_ratio: true,
            crop: CropInsetsPt { left_pt: 2.0, right_pt: 2.0, top_pt: 0.0, bottom_pt: 0.0 },
            border: Some(ImageBorderSpec { width_pt: 1.0, color: Rgba8::BLACK, dash: LineDashStyle::Solid }),
        },
        GraphAnnotation::EmbeddedImage {
            asset_id: id_jpg.clone(),
            bounds_pt: RectPt::new(80.0, 20.0, 50.0, 50.0),
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: CropInsetsPt::default(),
            border: None,
        },
    ]);
    doc.layout_sheet_mut(&SheetId::new("layout-1"))
        .unwrap()
        .spec
        .add_item(LayoutItem::EmbeddedImage {
            id: String::from("panel-img"),
            asset_id: id_tif.clone(),
            bounds_pt: RectPt::new(14.0, 14.0, 90.0, 54.0),
            rotation_deg: -5.0,
            lock_aspect_ratio: false,
            crop: CropInsetsPt::default(),
            border: None,
            badge_override: Some(String::from("A")),
        })
        .unwrap();

    let zip1 = save_project_bytes(&doc).unwrap();
    assert_eq!(zip1, save_project_bytes(&doc).unwrap());

    let raw_zip = ZipArchive::from_bytes(&zip1).unwrap();
    for (path, expected) in
        [(format!("assets/{id_png}.png"), &png_bytes), (format!("assets/{id_jpg}.jpg"), &jpg_bytes), (format!("assets/{id_tif}.tif"), &tif_bytes)]
    {
        assert_eq!(raw_zip.get(&path), Some(expected.as_slice()));
    }

    let doc_json: Value = serde_json::from_str(raw_zip.get_utf8("document.json").unwrap().unwrap()).unwrap();
    assert_eq!(doc_json["schema_version"].as_u64(), Some(u64::from(CURRENT_SCHEMA_VERSION)));
    let stored_assets = doc_json["image_assets"].as_array().unwrap();
    assert_eq!(stored_assets.len(), 3);
    assert!(stored_assets.iter().all(|a| a.get("bytes").and_then(Value::as_array).is_none_or(Vec::is_empty)));

    let manifest: ArchiveManifest = serde_json::from_str(raw_zip.get_utf8("manifest.json").unwrap().unwrap()).unwrap();
    assert_eq!((manifest.schema_version, manifest.assets.len()), (CURRENT_SCHEMA_VERSION, 3));
    for entry in &manifest.assets {
        assert_eq!(entry.crc32, crc32fast::hash(raw_zip.get(&entry.path).unwrap()));
    }
    assert_eq!(open_project_bytes(&zip1).unwrap(), doc);

    // Unpacked `.curvebook.d/` roundtrip + stale asset pruning + unrelated file preservation.
    let dir = TempDirGuard::new("unpacked").unwrap();
    let proj_dir = dir.child("study.curvebook.d");
    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    fs::write(proj_dir.join("README.notes"), "user notes kept").unwrap();
    assert_eq!(fs::read(proj_dir.join(format!("assets/{id_png}.png"))).unwrap(), png_bytes);
    assert_eq!(fs::read(proj_dir.join(format!("assets/{id_tif}.tif"))).unwrap(), tif_bytes);
    let unpacked_doc_json: Value = serde_json::from_str(&fs::read_to_string(proj_dir.join("document.json")).unwrap()).unwrap();
    assert!(unpacked_doc_json["image_assets"].as_array().unwrap().iter().all(|a| a.get("bytes").and_then(Value::as_array).is_none_or(Vec::is_empty)));
    assert_eq!(open_project_unpacked_dir(&proj_dir).unwrap(), doc);

    let mut trimmed = doc;
    trimmed.layout_sheet_mut(&SheetId::new("layout-1")).unwrap().spec.items.clear();
    trimmed.image_assets.retain(|a| a.asset_id != id_tif);
    save_project_unpacked_dir(&trimmed, &proj_dir).unwrap();
    assert!(!proj_dir.join(format!("assets/{id_tif}.tif")).exists());
    assert!(proj_dir.join(format!("assets/{id_png}.png")).exists() && proj_dir.join("README.notes").exists());
    assert_eq!(open_project_unpacked_dir(&proj_dir).unwrap(), trimmed);
}

#[test]
fn cbtemplate_keeps_referenced_assets_and_drops_unreferenced_orphans() {
    let (png_used, tiff_used, jpg_orphan) = (encode_rgba_png(4, 4), encode_rgba_tiff(4, 4), encode_rgb_jpeg(6, 6));
    let mut doc = base_image_project();
    let id_png = doc.upsert_image_asset(ingest_image_asset(&png_used).unwrap()).unwrap();
    let id_tif = doc.upsert_image_asset(ingest_image_asset(&tiff_used).unwrap()).unwrap();
    let id_orphan = doc.upsert_image_asset(ingest_image_asset(&jpg_orphan).unwrap()).unwrap();

    doc.graph_sheet_mut(&SheetId::new("graph-1")).unwrap().spec.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id: id_png.clone(),
        bounds_pt: RectPt::new(5.0, 5.0, 30.0, 30.0),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        crop: CropInsetsPt::default(),
        border: None,
    });
    doc.layout_sheet_mut(&SheetId::new("layout-1"))
        .unwrap()
        .spec
        .add_item(LayoutItem::EmbeddedImage {
            id: String::from("logo"),
            asset_id: id_tif.clone(),
            bounds_pt: RectPt::new(10.0, 10.0, 30.0, 30.0),
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: CropInsetsPt::default(),
            border: None,
            badge_override: None,
        })
        .unwrap();

    let tpl_bytes = save_template_bytes(&doc).unwrap();
    let raw_tpl = ZipArchive::from_bytes(&tpl_bytes).unwrap();
    assert!(
        raw_tpl.get(&format!("assets/{id_png}.png")).is_some()
            && raw_tpl.get(&format!("assets/{id_tif}.tif")).is_some()
            && raw_tpl.get(&format!("assets/{id_orphan}.jpg")).is_none()
    );

    let (_, tpl_doc) = open_archive_bytes(&tpl_bytes).unwrap();
    assert!(
        tpl_doc.image_assets.len() == 2
            && tpl_doc.image_asset(&id_png).is_some()
            && tpl_doc.image_asset(&id_tif).is_some()
            && tpl_doc.image_asset(&id_orphan).is_none()
    );

    let inst = instantiate_template_bytes(&tpl_bytes, Some("Instantiated Study")).unwrap();
    assert_eq!(
        (inst.image_assets.len(), inst.image_asset(&id_png).unwrap().bytes.as_slice(), inst.image_asset(&id_tif).unwrap().bytes.as_slice()),
        (2, png_used.as_slice(), tiff_used.as_slice())
    );
    assert!(open_template_bytes(&tpl_bytes).is_ok());
}

#[test]
fn schema_v6_migrates_to_v7_and_v8_is_rejected() {
    let base = ProjectDocument::new("Migration Target").unwrap();
    let mut v6 = serde_json::to_value(&base).unwrap();
    v6["schema_version"] = json!(6);
    v6.as_object_mut().unwrap().remove("image_assets");
    let upgraded = open_project_bytes(&build_archive_zip_from_value(&v6, 6)).unwrap();
    assert_eq!(upgraded.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(upgraded.image_assets.is_empty());

    let mut v8 = serde_json::to_value(&base).unwrap();
    v8["schema_version"] = json!(CURRENT_SCHEMA_VERSION + 1);
    let err = open_project_bytes(&build_archive_zip_from_value(&v8, CURRENT_SCHEMA_VERSION + 1)).unwrap_err();
    assert!(
        matches!(err, FormatError::UnsupportedSchemaVersion { version, max_supported } if version == CURRENT_SCHEMA_VERSION + 1 && max_supported == CURRENT_SCHEMA_VERSION)
    );
}

#[test]
fn rejects_svg_policy_corrupt_assets_and_tampered_checksums() {
    for svg in
        [b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".as_slice(), b"\xEF\xBB\xBF  <?xml version=\"1.0\"?><svg/>", b"<!DOCTYPE svg><svg/>"]
    {
        assert!(ingest_image_asset(svg).unwrap_err().to_string().to_ascii_lowercase().contains("permissive-only"));
    }
    for bad in [&[][..], b"BM\x00\x00\x00\x00", b"\x89PNG\r\n\x1a\ncorrupt-payload"] {
        assert!(matches!(ingest_image_asset(bad), Err(FormatError::UnsupportedFormat { .. })));
    }
    assert!(matches!(ingest_image_asset(&vec![0u8; MAX_IMAGE_ASSET_BYTES + 1]), Err(FormatError::FileTooLarge { .. })));

    let (valid_png, other_png) = (encode_rgba_png(3, 3), encode_rgba_png(4, 4));
    let mut tampered = ingest_image_asset(&valid_png).unwrap();
    tampered.bytes = other_png.clone();
    assert!(validate_image_asset(&tampered).is_err());

    let mut doc = base_image_project();
    let asset_id = doc.upsert_image_asset(ingest_image_asset(&valid_png).unwrap()).unwrap();
    let orig_zip = ZipArchive::from_bytes(&save_project_bytes(&doc).unwrap()).unwrap();
    let asset_entry_path = format!("assets/{asset_id}.png");

    let mut missing_writer = ZipWriter::new();
    for (k, v) in orig_zip.iter().filter(|(k, _)| *k != asset_entry_path) {
        missing_writer.add_file(k, v.to_vec()).unwrap();
    }
    assert!(matches!(open_project_bytes(&missing_writer.finish().unwrap()), Err(FormatError::MissingArchiveEntry { .. })));

    let dir = TempDirGuard::new("corrupt-dir").unwrap();
    let proj_dir = dir.child("broken.curvebook.d");
    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    let mut same_len_corrupt = valid_png.clone();
    *same_len_corrupt.last_mut().unwrap() ^= 0x01;
    fs::write(proj_dir.join(&asset_entry_path), same_len_corrupt).unwrap();
    assert!(matches!(open_project_unpacked_dir(&proj_dir), Err(FormatError::CorruptCrc { .. })));

    fs::write(proj_dir.join(&asset_entry_path), other_png).unwrap();
    assert!(matches!(open_project_unpacked_dir(&proj_dir), Err(FormatError::ZipBomb { .. })));

    let bogus = ProjectImageAsset { asset_id: String::from("not-hex"), media_type: ImageMimeKind::Png, pixel_size: (3, 3), bytes: valid_png };
    assert!(validate_image_asset(&bogus).is_err());
}

fn push_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    let len = u32::try_from(data.len()).unwrap();
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(chunk_type);
    hasher.update(data);
    out.extend_from_slice(&hasher.finalize().to_be_bytes());
}

fn encode_solid_rgba_png(width: u32, height: u32, bit_depth: u8) -> Vec<u8> {
    use std::io::Write as _;

    assert!(bit_depth == 8 || bit_depth == 16);
    let mut out = Vec::from(b"\x89PNG\r\n\x1a\n".as_slice());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[bit_depth, 6, 0, 0, 0]);
    push_png_chunk(&mut out, b"IHDR", &ihdr);

    let bytes_per_pixel = if bit_depth == 16 { 8usize } else { 4usize };
    let scanline = vec![0u8; 1 + (width as usize) * bytes_per_pixel];
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    for _ in 0..height {
        encoder.write_all(&scanline).unwrap();
    }
    let idat = encoder.finish().unwrap();
    push_png_chunk(&mut out, b"IDAT", &idat);
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn rejects_decoded_image_bombs_and_accepts_publication_rasters() {
    // 8192x8192 RGBA8: 256 MiB decoded, tiny compressed payload.
    let bomb_8192 = encode_solid_rgba_png(8192, 8192, 8);
    assert!(bomb_8192.len() < 512 * 1024, "expected highly compressible solid PNG, got {} bytes", bomb_8192.len());
    assert!(matches!(ingest_image_asset(&bomb_8192), Err(FormatError::UnsupportedFormat { .. })));
    let asset_8192 = ProjectImageAsset {
        asset_id: content_addressed_asset_id(&bomb_8192),
        media_type: ImageMimeKind::Png,
        pixel_size: (8192, 8192),
        bytes: bomb_8192,
    };
    assert!(matches!(validate_image_asset(&asset_8192), Err(FormatError::UnsupportedFormat { .. })));

    // 4096x4096 16-bit RGBA: 128 MiB native decoded bytes (exceeds 64 MiB cap even though RGBA8 is 64 MiB).
    let bomb_4096_16bit = encode_solid_rgba_png(4096, 4096, 16);
    assert!(bomb_4096_16bit.len() < 512 * 1024, "expected highly compressible 16-bit PNG, got {} bytes", bomb_4096_16bit.len());
    assert!(matches!(ingest_image_asset(&bomb_4096_16bit), Err(FormatError::UnsupportedFormat { .. })));
    let asset_4096_16bit = ProjectImageAsset {
        asset_id: content_addressed_asset_id(&bomb_4096_16bit),
        media_type: ImageMimeKind::Png,
        pixel_size: (4096, 4096),
        bytes: bomb_4096_16bit,
    };
    assert!(matches!(validate_image_asset(&asset_4096_16bit), Err(FormatError::UnsupportedFormat { .. })));

    // 300 DPI US Letter (2550x3300 RGBA8, ~33.7 MiB decoded) is accepted cleanly.
    let publication_png = encode_solid_rgba_png(2550, 3300, 8);
    let ingested = ingest_image_asset(&publication_png).unwrap();
    assert_eq!(ingested.media_type, ImageMimeKind::Png);
    assert_eq!(ingested.pixel_size, (2550, 3300));
    validate_image_asset(&ingested).unwrap();
}

#[test]
fn v7_to_v8_migration_and_v7_forward_cap_rejection() -> TestResult {
    // 1. Golden v7 project document (no `plate_well_origins`, no `row_match`) upgrades cleanly to current schema.
    let mut baseline_doc = ProjectDocument::new("Legacy v7 Study")?;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
    if let Some(ds0) = col.data_sets.first_mut() {
        ds0.title = String::from("Control");
        if let [r0, r1] = ds0.cells.as_mut_slice() {
            *r0 = vec![Cell::number(4.2)];
            *r1 = vec![Cell::number(5.8)];
        }
    }
    let mut ds = DataSheet::new("data-v7", "Legacy Table", TableArchetype::Column(col))?;
    let src = LinkSource::ExternalDelimitedFile { path: "legacy.csv".into(), delimiter: ',', decimal_separator: '.', relative_path: None };
    let spec = ImportLinkSpec { source: src, filter: Default::default(), placement: Default::default() };
    ds.add_linked_region(LinkedDataRegion::new(
        "legacy-link",
        spec,
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "Legacy CSV",
        None,
    ))?;
    baseline_doc.add_data_sheet(ds)?;

    let mut v7_val = serde_json::to_value(&baseline_doc)?;
    if let Some(root) = v7_val.as_object_mut() {
        root.insert(String::from("schema_version"), json!(7_u32));
        if let Some(sheets) = root.get_mut("data_sheets").and_then(Value::as_array_mut)
            && let Some(ds0) = sheets.first_mut().and_then(Value::as_object_mut)
        {
            ds0.remove("plate_well_origins");
            if let Some(regions) = ds0.get_mut("linked_regions").and_then(Value::as_array_mut)
                && let Some(r0) = regions.first_mut().and_then(Value::as_object_mut)
                && let Some(spec) = r0.get_mut("spec").and_then(Value::as_object_mut)
                && let Some(filter) = spec.get_mut("filter").and_then(Value::as_object_mut)
            {
                filter.remove("row_match");
            }
        }
    }

    let migrated_val = migrate_document_json(v7_val.clone(), 7)?;
    assert_eq!(migrated_val.get("schema_version").and_then(Value::as_u64), Some(u64::from(CURRENT_SCHEMA_VERSION)));
    let migrated_ds0_origins = migrated_val
        .get("data_sheets")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|d| d.get("plate_well_origins"))
        .and_then(Value::as_array);
    assert_eq!(migrated_ds0_origins.map(Vec::len), Some(0));

    let v7_zip = build_archive_zip_from_value(&v7_val, 7);
    let reopened_v7 = open_project_bytes(&v7_zip)?;
    assert_eq!(reopened_v7.schema_version, CURRENT_SCHEMA_VERSION);
    let reopened_ds = reopened_v7.data_sheets.first().ok_or("missing migrated data sheet")?;
    assert!(reopened_ds.plate_well_origins.is_empty());
    let reopened_region = reopened_ds.linked_regions.first().ok_or("missing migrated linked region")?;
    assert_eq!(reopened_region.spec.filter.row_match, None);

    // 2. Forward-safety: simulated v7 binary (cap = 7) refuses v8 documents using each v8 feature.
    let v7_steps: [VersionStep; 7] = [
        VersionStep { from_version: 0, apply: noop_version_step },
        VersionStep { from_version: 1, apply: noop_version_step },
        VersionStep { from_version: 2, apply: noop_version_step },
        VersionStep { from_version: 3, apply: noop_version_step },
        VersionStep { from_version: 4, apply: noop_version_step },
        VersionStep { from_version: 5, apply: noop_version_step },
        VersionStep { from_version: 6, apply: noop_version_step },
    ];

    let full_v8 = build_v8_plate_project()?;
    let full_v8_json = serde_json::to_value(&full_v8)?;
    assert_eq!(full_v8_json.get("schema_version").and_then(Value::as_u64), Some(u64::from(CURRENT_SCHEMA_VERSION)));

    // Confirm all three v8 features are serialized in the test payload.
    let serialized_str = serde_json::to_string(&full_v8)?;
    assert!(serialized_str.contains("\"plate_well_origins\""));
    assert!(serialized_str.contains("\"row_match\""));
    assert!(serialized_str.contains("\"AreaUnderCurve\""));

    let v7_cap_err = upgrade(full_v8_json, 8, 0, 7, &v7_steps);
    assert_eq!(v7_cap_err, Err(FormatError::UnsupportedSchemaVersion { version: 8, max_supported: 7 }));

    // 3. Current v9 archive opener rejects future v10 archives cleanly.
    let next_ver = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&full_v8)?;
    if let Some(root) = future_val.as_object_mut() {
        root.insert(String::from("schema_version"), json!(next_ver));
    }
    let future_zip = build_archive_zip_from_value(&future_val, next_ver);
    assert_eq!(
        open_project_bytes(&future_zip),
        Err(FormatError::UnsupportedSchemaVersion { version: next_ver, max_supported: CURRENT_SCHEMA_VERSION })
    );
    Ok(())
}

#[test]
fn curvebook_zip_roundtrip_preserves_plate_well_origins_streaming_validates_and_cbtemplate_strips() -> TestResult {
    let doc = build_v8_plate_project()?;

    // 1. Real `.curvebook` ZIP archive save & reopen preserves `plate_well_origins`, `row_match`, and `AreaUnderCurve`.
    let archive_bytes = save_project_bytes(&doc)?;
    let reopened = open_project_bytes(&archive_bytes)?;
    assert_eq!(reopened, doc);
    let reopened_screen = reopened.data_sheets.first().ok_or("missing screen sheet")?;
    assert_eq!(reopened_screen.plate_well_origins.len(), 4);
    assert_eq!(reopened_screen.plate_well_origin(CellCoord::new(1, 0, 0)), Some("G12"));
    assert_eq!(reopened_screen.plate_well_origin(CellCoord::new(2, 0, 0)), Some("H12"));

    // 2. Streaming `DataSheetVisitor` path (omitting `schema_version` in `document.json` so `open_project_bytes`
    //    routes through `parse_streamed_document_outcome` -> `DataSheetVisitor`) ALSO preserves `plate_well_origins`.
    let mut streamed_doc_val = serde_json::to_value(&doc)?;
    if let Some(root) = streamed_doc_val.as_object_mut() {
        root.remove("schema_version");
    }
    let streamed_zip = build_archive_zip_from_value(&streamed_doc_val, CURRENT_SCHEMA_VERSION);
    let streamed_reopened = open_project_bytes(&streamed_zip)?;
    assert_eq!(streamed_reopened, doc);
    let streamed_screen = streamed_reopened.data_sheets.first().ok_or("missing streamed screen sheet")?;
    assert_eq!(streamed_screen.plate_well_origins, reopened_screen.plate_well_origins);

    // 3. `DataSheet::validate()` rejects out-of-bounds, duplicate, and empty `plate_well_origins`.
    let mut bad_oob = reopened_screen.clone();
    bad_oob.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(99, 0, 0), well: String::from("B02") });
    assert!(matches!(bad_oob.validate(), Err(DocError::CellOutOfBounds { row: 99, col: 0, subcol: 0 })));

    let mut bad_dup = reopened_screen.clone();
    bad_dup.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: String::from("G12") });
    assert!(matches!(bad_dup.validate(), Err(DocError::InvalidIdentifier { .. })));

    let mut bad_empty = reopened_screen.clone();
    bad_empty.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(1, 1, 0), well: String::from("   ") });
    assert!(matches!(bad_empty.validate(), Err(DocError::EmptyIdentifier)));

    // Forged ZIP archives with OOB or duplicate `plate_well_origins` fail on BOTH direct v8 and streaming visitor paths.
    for omit_schema_version in [false, true] {
        let mut forged_oob = serde_json::to_value(&doc)?;
        if let Some(root) = forged_oob.as_object_mut() {
            if omit_schema_version {
                root.remove("schema_version");
            }
            if let Some(sheets) = root.get_mut("data_sheets").and_then(Value::as_array_mut)
                && let Some(ds0) = sheets.first_mut().and_then(Value::as_object_mut)
            {
                ds0.insert(String::from("plate_well_origins"), json!([{ "coord": { "row": 50, "col": 0, "subcol": 0 }, "well": "A01" }]));
            }
        }
        let oob_zip = build_archive_zip_from_value(&forged_oob, CURRENT_SCHEMA_VERSION);
        assert!(open_project_bytes(&oob_zip).is_err(), "forged OOB origin zip must fail (streamed={omit_schema_version})");

        let mut forged_dup = serde_json::to_value(&doc)?;
        if let Some(root) = forged_dup.as_object_mut() {
            if omit_schema_version {
                root.remove("schema_version");
            }
            if let Some(sheets) = root.get_mut("data_sheets").and_then(Value::as_array_mut)
                && let Some(ds0) = sheets.first_mut().and_then(Value::as_object_mut)
            {
                ds0.insert(
                    String::from("plate_well_origins"),
                    json!([
                        { "coord": { "row": 0, "col": 0, "subcol": 0 }, "well": "A01" },
                        { "coord": { "row": 0, "col": 0, "subcol": 0 }, "well": "A02" }
                    ]),
                );
            }
        }
        let dup_zip = build_archive_zip_from_value(&forged_dup, CURRENT_SCHEMA_VERSION);
        assert!(open_project_bytes(&dup_zip).is_err(), "forged duplicate origin zip must fail (streamed={omit_schema_version})");
    }

    // 4. `strip_project_data_for_template` and `.cbtemplate` ZIP save/reopen clear `plate_well_origins` and `exclusion_notes`.
    let stripped = strip_project_data_for_template(&doc)?;
    let stripped_screen = stripped.data_sheets.first().ok_or("missing stripped screen sheet")?;
    assert!(stripped_screen.plate_well_origins.is_empty());
    assert!(stripped_screen.exclusion_notes.is_empty());

    let tmpl_bytes = save_template_bytes(&doc)?;
    let reopened_tmpl = open_template_bytes(&tmpl_bytes)?;
    let tmpl_screen = reopened_tmpl.data_sheets.first().ok_or("missing template screen sheet")?;
    assert!(tmpl_screen.plate_well_origins.is_empty());
    assert!(tmpl_screen.exclusion_notes.is_empty());
    let tmpl_auc = reopened_tmpl.result_sheets.first().ok_or("missing template AUC sheet")?;
    assert_eq!(tmpl_auc.status, ResultStatus::Dirty);
    assert!(matches!(tmpl_auc.analysis.kind, AnalysisKind::AreaUnderCurve(_)));
    Ok(())
}

#[test]
fn cbplate_descriptor_non_collision_and_atomic_io() -> TestResult {
    // 1. Descriptor & non-collision with `.cbtemplate` (ZIP) and `.json` (`DESC_JSON`).
    assert_eq!(CURRENT_PLATE_MAP_VERSION, 1);
    assert_eq!(PLATE_MAP_EXTENSION, "cbplate");
    assert_eq!(
        DESC_PLATE_MAP,
        FormatDescriptor { id: "cbplate", label: "CurveBook Plate Map Layout", extensions: &["cbplate"], kind: FormatKind::Template }
    );

    let reg = FormatRegistry::default_registry();
    assert_eq!(reg.importer_for_path(Path::new("assay_layout.cbplate")).map(|i| i.descriptor().id), Some("cbplate"));
    assert_eq!(reg.exporter_for_path(Path::new("assay_layout.cbplate")).map(|e| e.descriptor().id), Some("cbplate"));
    assert_eq!(reg.importer_for_path(Path::new("project.cbtemplate")).map(|i| i.descriptor().id), Some("cbtemplate"));
    assert_eq!(reg.exporter_for_path(Path::new("project.cbtemplate")).map(|e| e.descriptor().id), Some("cbtemplate"));
    assert_eq!(reg.exporter_for_path(Path::new("results.json")).map(|e| e.descriptor().id), Some("json"));

    let plate96 = sample_plate_map(PlateGeometry::Wells96, "Standard 96-Well Screen")?;
    let plate384 = sample_plate_map(PlateGeometry::Wells384, "High-Density 384-Well Screen")?;
    let cbplate_json = serialize_cbplate_json(&plate96, true)?;

    // `.cbplate` UTF-8 JSON is rejected by `.cbtemplate` ZIP opener, and `.cbtemplate` ZIP is rejected by `.cbplate` parser.
    assert!(open_template_bytes(cbplate_json.as_bytes()).is_err());
    let sample_doc = build_v8_plate_project()?;
    let cbtemplate_zip = save_template_bytes(&sample_doc)?;
    assert!(parse_cbplate_json(&String::from_utf8_lossy(&cbtemplate_zip)).is_err());

    // 2. Atomic save & load round-trip on disk with zero lingering `.tmp` files.
    let dir = TempDirGuard::new("r17-7-cbplate")?;
    let path96 = dir.child("nested").join("screen96.cbplate");
    let path384 = dir.child("nested").join("screen384.cbplate");
    save_cbplate_file(&path96, &plate96, true)?;
    save_cbplate_file(&path384, &plate384, false)?;
    assert_eq!(load_cbplate_file(&path96)?, plate96);
    assert_eq!(load_cbplate_file(&path384)?, plate384);

    let nested_dir = dir.child("nested");
    for entry in fs::read_dir(&nested_dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        assert!(!name.contains(".tmp"), "unexpected leftover temp file: {name}");
    }
    Ok(())
}

#[test]
fn cbplate_v0_migration_forward_refusal_and_validation() -> TestResult {
    let plate96 = sample_plate_map(PlateGeometry::Wells96, "Standard 96-Well Screen")?;
    let dir = TempDirGuard::new("r17-7-cbplate-ver")?;

    // 1. `v0 -> v1` migration: both omitted `format_version` and explicit `format_version: 0` upgrade to `1`.
    let mut v0_omitted = serde_json::to_value(&plate96)?;
    if let Some(obj) = v0_omitted.as_object_mut() {
        obj.remove("format_version");
    }
    let parsed_omitted = parse_cbplate_json(&serde_json::to_string(&v0_omitted)?)?;
    assert_eq!(parsed_omitted.format_version, CURRENT_PLATE_MAP_VERSION);
    assert_eq!(parsed_omitted, plate96);

    let mut v0_zero = serde_json::to_value(&plate96)?;
    if let Some(obj) = v0_zero.as_object_mut() {
        obj.insert(String::from("format_version"), json!(0_u32));
    }
    let parsed_zero = parse_cbplate_json(&serde_json::to_string(&v0_zero)?)?;
    assert_eq!(parsed_zero.format_version, CURRENT_PLATE_MAP_VERSION);
    assert_eq!(parsed_zero, plate96);

    // 2. Forward refusal (`format_version > 1`) on load AND save (both existing newer disk file and in-memory future struct).
    let mut v2_val = serde_json::to_value(&plate96)?;
    if let Some(obj) = v2_val.as_object_mut() {
        obj.insert(String::from("format_version"), json!(2_u32));
    }
    let v2_raw = serde_json::to_string_pretty(&v2_val)?;
    assert_eq!(parse_cbplate_json(&v2_raw), Err(FormatError::UnsupportedSchemaVersion { version: 2, max_supported: 1 }));

    let mut huge_ver_val = serde_json::to_value(&plate96)?;
    if let Some(obj) = huge_ver_val.as_object_mut() {
        obj.insert(String::from("format_version"), json!(9_999_999_999_999_u64));
    }
    assert_eq!(
        parse_cbplate_json(&serde_json::to_string(&huge_ver_val)?),
        Err(FormatError::UnsupportedSchemaVersion { version: u32::MAX, max_supported: 1 })
    );

    let newer_disk_path = dir.child("future.cbplate");
    fs::write(&newer_disk_path, &v2_raw)?;
    assert_eq!(load_cbplate_file(&newer_disk_path), Err(FormatError::UnsupportedSchemaVersion { version: 2, max_supported: 1 }));
    assert_eq!(save_cbplate_file(&newer_disk_path, &plate96, true), Err(FormatError::UnsupportedSchemaVersion { version: 2, max_supported: 1 }));
    assert_eq!(fs::read_to_string(&newer_disk_path)?, v2_raw);

    let mut in_mem_future = plate96.clone();
    in_mem_future.format_version = 2;
    assert_eq!(
        save_cbplate_file(&dir.child("should_not_exist.cbplate"), &in_mem_future, true),
        Err(FormatError::UnsupportedSchemaVersion { version: 2, max_supported: 1 })
    );
    assert!(!dir.child("should_not_exist.cbplate").exists());

    // 3. Validation & bounded well-array deserialization.
    let short_wells = vec![PlateWellRole::Blank; 95];
    assert!(matches!(PlateMapFile::new("Short", PlateGeometry::Wells96, "X", short_wells), Err(FormatError::InvalidPipeline { .. })));

    let oversized_json = json!({
        "format_version": 1,
        "name": "Oversized",
        "geometry": "Wells384",
        "x_title": "X",
        "wells": vec!["Blank"; 400]
    })
    .to_string();
    assert!(matches!(parse_cbplate_json(&oversized_json), Err(FormatError::Json(_))));

    let mut nan_plate = plate96.clone();
    if let Some(slot) = nan_plate.wells.first_mut() {
        *slot = PlateWellRole::Treatment { group_name: String::from("Compound 1"), dilution_x: f64::NAN, replicate: 0 };
    }
    assert!(matches!(nan_plate.validate(), Err(FormatError::NonFiniteFloat { .. })));
    Ok(())
}

#[test]
fn cbplate_ensure_existing_not_newer_bytes_refuses_future_and_oversized() -> TestResult {
    let plate96 = sample_plate_map(PlateGeometry::Wells96, "Standard 96-Well Screen")?;
    let mut v0_omitted = serde_json::to_value(&plate96)?;
    if let Some(obj) = v0_omitted.as_object_mut() {
        obj.remove("format_version");
    }
    let mut v0_zero = serde_json::to_value(&plate96)?;
    if let Some(obj) = v0_zero.as_object_mut() {
        obj.insert(String::from("format_version"), json!(0_u32));
    }
    let mut v2_val = serde_json::to_value(&plate96)?;
    if let Some(obj) = v2_val.as_object_mut() {
        obj.insert(String::from("format_version"), json!(2_u32));
    }
    let mut huge_ver_val = serde_json::to_value(&plate96)?;
    if let Some(obj) = huge_ver_val.as_object_mut() {
        obj.insert(String::from("format_version"), json!(9_999_999_999_999_u64));
    }

    assert_eq!(curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(b""), Ok(()));
    assert_eq!(curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(b"not-json"), Ok(()));
    assert_eq!(curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(b"[1, 2, 3]"), Ok(()));
    assert_eq!(curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(serde_json::to_string(&v0_omitted)?.as_bytes()), Ok(()));
    assert_eq!(curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(serde_json::to_string(&v0_zero)?.as_bytes()), Ok(()));
    assert_eq!(curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(serialize_cbplate_json(&plate96, false)?.as_bytes()), Ok(()));
    assert_eq!(
        curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(serde_json::to_string(&v2_val)?.as_bytes()),
        Err(FormatError::UnsupportedSchemaVersion { version: 2, max_supported: 1 })
    );
    assert_eq!(
        curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(serde_json::to_string(&huge_ver_val)?.as_bytes()),
        Err(FormatError::UnsupportedSchemaVersion { version: u32::MAX, max_supported: 1 })
    );
    assert!(matches!(curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(br#"{"format_version":"two"}"#), Err(FormatError::Json(_))));
    let oversized = vec![b' '; curvebook_format::MAX_PLATE_MAP_FILE_BYTES + 1];
    assert!(matches!(
        curvebook_format::plate::ensure_existing_cbplate_not_newer_bytes(&oversized),
        Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == curvebook_format::MAX_PLATE_MAP_FILE_BYTES
    ));
    Ok(())
}

#[test]
fn r1_s06_06_valid_document_round_trips_archive_and_unpacked_dir() -> Result<(), FormatError> {
    let doc = build_rich_valid_project()?;
    assert_eq!(open_project_bytes(&save_project_bytes(&doc)?)?, doc);
    let tmp = TempDirGuard::new("roundtrip")?;
    save_project_unpacked_dir(&doc, tmp.path())?;
    assert_eq!(open_project_unpacked_dir(tmp.path())?, doc);
    Ok(())
}

#[test]
fn r1_s06_06_nonfinite_floats_rejected_across_graphs_layouts_notes_and_analyses() -> Result<(), FormatError> {
    let base = build_rich_valid_project()?;
    let tmp = TempDirGuard::new("reject")?;

    type DocMutFn = fn(&mut ProjectDocument);
    let doc_mutators: &[(&str, DocMutFn)] = &[
        ("graph.y_axis.stroke_width_pt", |d| d.graph_sheets[0].spec.y_axis.stroke_width_pt = f64::NAN),
        ("graph.x_axis.segments[0].max", |d| d.graph_sheets[0].spec.x_axis.segments[0].max = Some(f64::INFINITY)),
        ("graph.x_axis.thresholds[0].shade_to", |d| d.graph_sheets[0].spec.x_axis.thresholds[0].shade_to = Some(f64::NEG_INFINITY)),
        ("graph.x_axis.additional_ticks[0].value", |d| d.graph_sheets[0].spec.x_axis.additional_ticks[0].value = f64::NAN),
        ("graph.canvas_size_pt.height", |d| d.graph_sheets[0].spec.canvas_size_pt.height = f64::INFINITY),
        ("graph.series.area_fill.baseline_y", |d| {
            if let Some(s) = d.graph_sheets[0].spec.series.last_mut()
                && let GraphicalDataObject::ScatterAndLine { area_fill: Some(ref mut af), .. } = s.gdo
            {
                af.baseline_y = f64::NAN;
            }
        }),
        ("graph.series.y_error_bars.cap_width_pt", |d| {
            if let Some(s) = d.graph_sheets[0].spec.series.last_mut()
                && let Some(ref mut eb) = s.y_error_bars
            {
                eb.cap_width_pt = Some(f64::INFINITY);
            }
        }),
        ("graph.multivariate.domain_clamp_or_ramp", |d| {
            d.graph_sheets[0].spec.multivariate = Some(MultivariateGraphEncoding {
                plot_mode: MultivariatePlotMode::BubbleScatter,
                x_column: 0,
                y_column: 1,
                color: ColorChannelMapping::continuous(
                    2,
                    ColorRamp::Custom { stops: vec![ColorStop { position: f64::NAN, color: Rgba8::BLACK }] },
                    Some((0.0, f64::INFINITY)),
                ),
                size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 2.0, max_radius_pt: 8.0 },
                label_column: None,
                x_level_order_override: None,
                show_convex_hulls: false,
                show_confidence_ellipses: false,
            });
        }),
        ("graph.comparisons.bracket_step_pt", |d| d.graph_sheets[0].spec.comparisons[0].bracket_step_pt = Some(f64::NAN)),
        ("graph.annotations.end_pt", |d| {
            if let GraphAnnotation::LineOrArrow { ref mut end_pt, .. } = d.graph_sheets[0].spec.annotations[0] {
                end_pt.0 = f64::INFINITY;
            }
        }),
        ("graph.point_overrides.size_pt", |d| d.graph_sheets[0].spec.point_overrides[0].size_pt = Some(f64::NAN)),
        ("graph.legend.position_pt", |d| d.graph_sheets[0].spec.legend.position_pt = Some((f64::NEG_INFINITY, 10.0))),
        ("graph.floating_notes", |d| d.graph_sheets[0].floating_notes[0].bounds_pt.x = f64::NAN),
        ("layout.spec.width", |d| d.layout_sheets[0].spec.width = f64::NAN),
        ("layout.items.live_graph.scale_percent", |d| {
            if let LayoutItem::LiveGraph { ref mut scale_percent, .. } = d.layout_sheets[0].spec.items[0] {
                *scale_percent = f64::INFINITY;
            }
        }),
        ("layout.items.text_callout.font_size_pt", |d| {
            if let LayoutItem::TextCallout { ref mut font_size_pt, .. } = d.layout_sheets[0].spec.items[1] {
                *font_size_pt = f64::NEG_INFINITY;
            }
        }),
        ("layout.floating_notes", |d| d.layout_sheets[0].floating_notes[0].bounds_pt.height = f64::NAN),
        ("data.grouped.row_numeric_spacing", |d| {
            if let TableArchetype::Grouped(ref mut g) = d.data_sheets[0].archetype {
                g.row_numeric_spacing = Some(vec![Some(1.0), Some(f64::NAN)]);
            }
        }),
        ("data.floating_notes", |d| d.data_sheets[0].floating_notes[0].bounds_pt.width = f64::INFINITY),
        ("info.floating_notes", |d| {
            d.info_sheets[0].floating_notes.push(FloatingNote::new("in", RectPt { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 }, "bad"))
        }),
        ("result.floating_notes", |d| {
            d.result_sheets[0].floating_notes.push(FloatingNote::new("rn", RectPt { x: 0.0, y: 0.0, width: f64::NAN, height: 10.0 }, "bad"))
        }),
        ("result.analyzable_data.row_numeric_spacing", |d| {
            if let Some(ref mut a) = d.result_sheets[0].analyzable_data
                && let TableArchetype::Grouped(ref mut g) = a.archetype
            {
                g.row_numeric_spacing = Some(vec![Some(f64::INFINITY), Some(2.0)]);
            }
        }),
    ];
    for &(label, mutate) in doc_mutators {
        let mut d = base.clone();
        mutate(&mut d);
        assert_save_paths_reject_nonfinite(label, &d, tmp.path());
    }

    let mult = |threshold| MultiplicitySpec { threshold, ..Default::default() };
    let sim = |params, noise| {
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed: 1,
            row_count: 5,
            replicates: 1,
            x_min: 0.0,
            x_max: 10.0,
            equation_id: String::from("line"),
            parameters: params,
            noise,
            simulation_mode: None,
        })
    };
    let bad_kinds: Vec<(&str, AnalysisKind)> = vec![
        (
            "transform.linear_scale",
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                x_transform: Some(MathTransformPreset::LinearScale { slope: f64::NAN, intercept: 0.0 }),
                y_transform: None,
                error_propagation: Default::default(),
                pharmacology_preset: None,
                interchange_xy: false,
                zero_x_substitute: None,
                asymmetric_ci_policy: Default::default(),
            }),
        ),
        (
            "transform.molar",
            AnalysisKind::Transform(TransformAnalysisSpec::Math {
                x_transform: None,
                y_transform: Some(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: f64::INFINITY }),
                error_propagation: Default::default(),
                pharmacology_preset: None,
                interchange_xy: false,
                zero_x_substitute: None,
                asymmetric_ci_policy: Default::default(),
            }),
        ),
        (
            "transform.normalize",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::FixedValue(f64::NEG_INFINITY),
                hundred_anchor: NormalizeAnchor::ColumnMax,
                output_percent: true,
                per_data_set: false,
            }),
        ),
        ("transform.simulate.param", sim(vec![(String::from("m"), f64::NAN)], SimulationNoise::None)),
        ("transform.simulate.noise", sim(vec![], SimulationNoise::Gaussian { sd: f64::INFINITY })),
        ("descriptive", AnalysisKind::DescriptiveStats(DescriptiveSpec { custom_upper_percentile: Some(f64::NAN), ..Default::default() })),
        ("outlier.grubbs", AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: f64::NAN, iterative: false })),
        ("outlier.rout", AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: f64::INFINITY })),
        (
            "two_group.one_sample",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: f64::NAN }, ..Default::default() }),
        ),
        ("multi_row.multiplicity", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec { multiplicity: mult(f64::INFINITY), ..Default::default() })),
        ("one_way.multiplicity", AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity: mult(f64::NAN), ..Default::default() })),
        ("factorial.multiplicity", AnalysisKind::FactorialAnova(FactorialAnovaSpec { multiplicity: mult(f64::NEG_INFINITY), ..Default::default() })),
        (
            "nested.multiplicity",
            AnalysisKind::NestedComparison(NestedAnalysisSpec { two_group_t_test: false, multiplicity: mult(f64::NAN), ..Default::default() }),
        ),
        (
            "contingency.expected",
            AnalysisKind::Contingency(ContingencySpec { expected_proportions: Some(vec![0.5, f64::NAN]), ..Default::default() }),
        ),
        (
            "survival.multiplicity",
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: mult(f64::INFINITY),
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
        ),
        (
            "nonlinear.weighting",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                weighting: WeightingScheme::GeneralPowerY(f64::NAN),
                ..NonlinearFitSpec::new("four_pl")
            })),
        ),
        (
            "nonlinear.rout",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                method: FitMethod::RoutOutlierElimination { fdr_q_percent: f64::INFINITY },
                ..NonlinearFitSpec::new("four_pl")
            })),
        ),
        (
            "nonlinear.rule_bound",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                parameter_rules: vec![param_rule("EC50", ParameterScope::Constant(f64::NAN))],
                ..NonlinearFitSpec::new("four_pl")
            })),
        ),
    ];
    for (label, kind) in bad_kinds {
        let mut d = base.clone();
        d.result_sheets[0].analysis.kind = kind;
        assert_save_paths_reject_nonfinite(label, &d, tmp.path());
    }
    Ok(())
}

#[test]
fn r1_s06_05_document_json_amplification_bounded_and_legacy_v0_loads() {
    let v_curr_array_bomb = make_valid_xy_x_cells_bomb("Audit Test", CURRENT_SCHEMA_VERSION, 1_000_005);
    let v0_dom_bomb = make_nested_empty_array_json(
        r#"{"schema_version":0,"title":"Audit Test","bomb":["#,
        1_010_000,
        r#"],"data_sheets":[],"info_sheets":[],"result_sheets":[],"graph_sheets":[],"layout_sheets":[]}"#,
    );
    for (label, payload, schema_ver) in [("v_curr_array_bomb", v_curr_array_bomb, CURRENT_SCHEMA_VERSION), ("v0_dom_bomb", v0_dom_bomb, 0)] {
        let err = open_project_bytes(&build_archive_zip(&payload, schema_ver, "Project", "Audit Test")).unwrap_err();
        assert!(matches!(err, FormatError::Json(ref msg) if msg.contains("exceeds")), "{label}: expected JSON array/budget limit error, got {err:?}");
    }

    let mut doc = ProjectDocument::new("Valid Project").unwrap();
    doc.add_data_sheet(col_sheet("s1", 1, 1)).unwrap();
    assert_eq!(open_project_bytes(&save_project_bytes(&doc).unwrap()).unwrap(), doc);

    let mut v0_doc = serde_json::to_value(&doc).unwrap();
    v0_doc.as_object_mut().unwrap().remove("schema_version");
    let migrated = open_project_bytes(&build_archive_zip(&serde_json::to_vec(&v0_doc).unwrap(), 0, "Project", "Audit Test")).unwrap();
    assert_eq!((migrated.schema_version, migrated.data_sheets.len()), (CURRENT_SCHEMA_VERSION, 1));
}

#[test]
fn fa_sec04_05_large_v0_v6_and_container_projects_load_while_bombs_fail() {
    let mut big_doc = ProjectDocument::new("Large Legacy Study").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 140_000).unwrap();
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.x_cells[139_999][0] = Cell::number(140_000.0);
    xy.data_sets[0].cells[0][0] = Cell::number(2.5);
    xy.data_sets[0].cells[139_999][0] = Cell::number(99.5);
    big_doc.add_data_sheet(DataSheet::new("d1", "Big XY", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut rs = result_sheet_with_kind("r1", "d1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    rs.tabs.push(ResultTab {
        id: String::from("big_tab"),
        title: String::from("Big Tab"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("A"), String::from("B"), String::from("C")],
        row_labels: (0..120_000).map(|i| format!("r{i}")).collect(),
        rows: vec![vec![rnum(1.0), rnum(2.0), rnum(3.0)]; 120_000],
        footnotes: Vec::new(),
    });
    big_doc.add_result_sheet(rs).unwrap();

    for legacy_ver in [0_u32, 6_u32] {
        let mut doc_json = serde_json::to_value(&big_doc).unwrap();
        doc_json["schema_version"] = json!(legacy_ver);
        let opened =
            open_project_bytes(&build_archive_zip(&serde_json::to_vec(&doc_json).unwrap(), legacy_ver, "Project", "Large Legacy Study")).unwrap();
        assert_eq!(
            (opened.schema_version, opened.data_sheets[0].archetype.row_count(), opened.result_sheets[0].tabs[0].rows.len()),
            (CURRENT_SCHEMA_VERSION, 140_000, 120_000)
        );
    }

    let mut prism_json = serde_json::to_value(&big_doc).unwrap();
    prism_json["schema_version"] = json!(6);
    let rep = import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&prism_json).unwrap())])).unwrap().document;
    assert_eq!(
        (rep.schema_version, rep.data_sheets[0].archetype.row_count(), rep.result_sheets[0].tabs[0].rows.len()),
        (CURRENT_SCHEMA_VERSION, 140_000, 120_000)
    );

    let top_bomb = make_nested_empty_array_json(
        r#"{"schema_version":0,"title":"Bomb","bomb":["#,
        1_005_000,
        r#"],"data_sheets":[],"info_sheets":[],"result_sheets":[],"graph_sheets":[],"layout_sheets":[]}"#,
    );
    assert!(matches!(open_project_bytes(&build_archive_zip(&top_bomb, 0, "Project", "Bomb")), Err(FormatError::Json(_))));
    assert!(matches!(import_prism_bytes(&build_zip_entries(&[("document.json", &make_array_bomb_json(1_005_000))])), Err(FormatError::Json(_))));

    let seq_bomb = make_valid_xy_x_cells_bomb("SeqBomb", 0, 1_000_005);
    let seq_err = open_project_bytes(&build_archive_zip(&seq_bomb, 0, "Project", "SeqBomb")).unwrap_err();
    assert!(
        matches!(seq_err, FormatError::Json(ref msg) if msg.contains("JSON array length exceeds limit")),
        "expected JSON array length limit error for seq_bomb, got {seq_err:?}"
    );
}

#[test]
fn fa_sec04_06_generated_sequence_x_cells_rectangular_and_roundtrips() {
    let x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic };
    let mut sheet =
        DataSheet::new("d_gen", "GenSeq", TableArchetype::Xy(XyTable::new_with_x_mode(x_mode.clone(), SubcolumnMode::Single, 1, 2).unwrap()))
            .unwrap();
    sheet.set_x_or_time_excluded(0, 0, true).unwrap();
    sheet.set_cell(CellCoord::new(0, 0, 0), Cell::number(10.0)).unwrap();
    sheet.set_cell(CellCoord::new(1, 0, 0), Cell::number(20.0)).unwrap();
    sheet.validate().unwrap();
    let TableArchetype::Xy(ref t) = sheet.archetype else { panic!("expected XyTable") };
    assert!(t.x_cells.len() == 2 && t.x_cells.iter().all(|r| r.len() == 1) && t.x_cells[0][0].excluded && !t.x_cells[1][0].excluded);

    let mut doc = ProjectDocument::new("GenSeq Save").unwrap();
    doc.add_data_sheet(sheet).unwrap();
    open_project_bytes(&save_project_bytes(&doc).unwrap()).unwrap().data_sheets[0].validate().unwrap();
}

#[test]
fn fa_sec04_07_nested_biological_units_and_subcolumn_bounds() {
    let nested = NestedTable {
        groups: vec![NestedGroupColumn::new("Control", 2, 2).unwrap(), NestedGroupColumn::new("Treated", 3, 2).unwrap()],
        row_titles: vec![String::new(); 2],
        row_titles_expanded: false,
    };
    let mut sheet = DataSheet::new("n1", "Nested", TableArchetype::Nested(nested)).unwrap();
    sheet.set_cell(CellCoord::new(0, 0, 0), Cell::number(1.0)).unwrap();
    sheet.set_cell(CellCoord::new(0, 0, 1), Cell::number(2.0)).unwrap();
    sheet.set_cell(CellCoord::new(1, 0, 1), Cell::number(10.0)).unwrap();
    sheet.set_cell(CellCoord::new(1, 1, 2), Cell::number(20.0)).unwrap();
    assert!(matches!(sheet.set_cell(CellCoord::new(0, 0, 2), Cell::number(99.0)), Err(DocError::CellOutOfBounds { col: 0, subcol: 2, .. })));

    let single_sheets = [
        xy_sheet("xy1", SubcolumnMode::Single, 2, 2),
        col_sheet("col1", 2, 2),
        DataSheet::new("con1", "Con", TableArchetype::Contingency(ContingencyTable::new(2, 2).unwrap())).unwrap(),
        DataSheet::new("sur1", "Sur", TableArchetype::Survival(SurvivalTable::new(2, 2).unwrap())).unwrap(),
        DataSheet::new("pow1", "Pow", TableArchetype::PartsOfWhole(PartsOfWholeTable::new(2, 2).unwrap())).unwrap(),
        DataSheet::new("mv1", "MV", TableArchetype::MultipleVariables(MultipleVariablesTable::new(2, 2).unwrap())).unwrap(),
    ];
    for mut s in single_sheets {
        let before = s.clone();
        assert!(matches!(s.set_cell(CellCoord::new(0, 0, 1), Cell::number(99.0)), Err(DocError::CellOutOfBounds { subcol: 1, .. })), "{}", s.id);
        assert_eq!(s, before);
    }
}

#[test]
fn rv_07_refuse_newer_never_clobbers_zip64_oversize_or_unparseable_existing_archives() -> TestResult {
    let dir = TempDirGuard::new("rv07")?;
    let doc = sample_column_project("Current Release Doc");

    // 1. Overwriting a 0-byte empty placeholder file remains allowed.
    let (empty_proj, empty_tpl) = (dir.child("empty.curvebook"), dir.child("empty.cbtemplate"));
    fs::write(&empty_proj, b"")?;
    fs::write(&empty_tpl, b"")?;
    save_project_file(&empty_proj, &doc)?;
    save_template_file(&empty_tpl, &doc)?;

    // 2. ZIP64 sentinel archive from a newer release must NOT be clobbered.
    let zip64_bytes = synthesize_zip64_sentinel_bytes();
    let (zip64_proj, zip64_tpl) = (dir.child("newer_zip64.curvebook"), dir.child("newer_zip64.cbtemplate"));
    fs::write(&zip64_proj, &zip64_bytes)?;
    fs::write(&zip64_tpl, &zip64_bytes)?;
    assert!(save_project_file(&zip64_proj, &doc).is_err() && save_template_file(&zip64_tpl, &doc).is_err());
    assert_eq!((fs::read(&zip64_proj)?, fs::read(&zip64_tpl)?), (zip64_bytes.clone(), zip64_bytes));

    // 3. Future compression codec (Zstd = 93) must NOT be clobbered.
    let mut zstd_entry = RawZipEntry::stored(b"manifest.json", br#"{"format":"curvebook-archive","schema_version":99}"#);
    zstd_entry.method = 93;
    let future_codec = build_raw_zip(&[zstd_entry], b"");
    let codec_proj = dir.child("future_zstd.curvebook");
    fs::write(&codec_proj, &future_codec)?;
    assert!(matches!(save_project_file(&codec_proj, &doc), Err(FormatError::UnsupportedCompression { method: 93, .. })));
    assert_eq!(fs::read(&codec_proj)?, future_codec);

    // 4. Archive exceeding MAX_ZIP_ENTRIES with schema_version = CURRENT + 3 reports UnsupportedSchemaVersion & stays intact.
    let future_ver = CURRENT_SCHEMA_VERSION + 3;
    let wide_limits = ZipLimits {
        max_entries: MAX_ZIP_ENTRIES + 8,
        max_total_uncompressed_bytes: 64 * 1024 * 1024,
        max_entry_uncompressed_bytes: 16 * 1024 * 1024,
    };
    let mut writer = ZipWriter::with_limits(wide_limits);
    writer.add_file("manifest.json", format!(r#"{{"format":"curvebook-archive","schema_version":{future_ver}}}"#).into_bytes())?;
    for idx in 0..=MAX_ZIP_ENTRIES {
        writer.add_file(&format!("sheets/s_{idx}.csv"), b"1\n".to_vec())?;
    }
    let many_bytes = writer.finish()?;
    let many_proj = dir.child("many_entries_vnext.curvebook");
    fs::write(&many_proj, &many_bytes)?;
    assert!(matches!(save_project_file(&many_proj, &doc), Err(FormatError::UnsupportedSchemaVersion { version, .. }) if version == future_ver));
    assert_eq!(fs::read(&many_proj)?, many_bytes);

    // 5. Oversize (> MAX_ARCHIVE_FILE_BYTES) sparse file on disk must NOT be clobbered.
    let huge_proj = dir.child("huge_future.curvebook");
    let huge_len = (MAX_ARCHIVE_FILE_BYTES as u64) + 1024;
    create_sparse_file(&huge_proj, huge_len)?;
    assert!(matches!(save_project_file(&huge_proj, &doc), Err(FormatError::FileTooLarge { .. })));
    assert_eq!(fs::metadata(&huge_proj)?.len(), huge_len);
    Ok(())
}

#[cfg(unix)]
#[test]
fn r2_s01_01_process_runner_handles_stalled_stdin_and_descendant_pipes() -> TestResult {
    let dir = TempDirGuard::new("proc")?;
    let pid_file = dir.child("child.pid");

    let start = Instant::now();
    let stdin_err = ProcessCommand::new("sh")
        .args(["-c", "(sleep 8) & exec 1>&- 2>&-"])
        .stdin_bytes(vec![b'a'; 2 * 1024 * 1024])
        .wall_timeout(Duration::from_millis(120))
        .idle_timeout(Duration::from_millis(120))
        .run()
        .unwrap_err();
    assert!(matches!(stdin_err, PlatformError::TimedOut { .. }) && start.elapsed() < Duration::from_secs(2));

    let pg_err = ProcessCommand::new("sh")
        .args(["-c", "sleep 10 & printf '%s' \"$!\" > \"$CB_PID_FILE\"; exit 0"])
        .env("CB_PID_FILE", pid_file.to_string_lossy().as_ref())
        .wall_timeout(Duration::from_millis(450))
        .idle_timeout(Duration::from_secs(5))
        .run()
        .unwrap_err();
    assert!(matches!(pg_err, PlatformError::TimedOut { .. }));

    let pid = fs::read_to_string(&pid_file)?.trim().to_owned();
    let deadline = Instant::now() + Duration::from_secs(1);
    while std::process::Command::new("kill")
        .args(["-0", &pid])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        assert!(Instant::now() < deadline, "descendant process {pid} survived process-group kill");
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn r2_s01_02_path_guard_preserves_plate_template_and_guards_template_path() -> TestResult {
    let dir = TempDirGuard::new("pathguard")?;
    let guard = WorkdirGuard::new(dir.path())?;
    let canon = fs::canonicalize(dir.path())?;
    let inline_tpl = json!({ "name": "Plate ../96", "geometry": "96", "wells": [] });
    let inline_tpl_str = r#"{"format":"curvebook-archive","kind":"template","note":"../keep"}"#;

    for resolver in [PathResolver::Unconstrained { base_dir: dir.path().to_path_buf() }, PathResolver::Sandboxed(guard.clone())] {
        let mut params = json!({ "template": inline_tpl.clone(), "template_path": "tpl/plate.cbtemplate" });
        resolver.sanitize_params(&mut params)?;
        assert_eq!(params["template"], inline_tpl);
        let base = if matches!(resolver, PathResolver::Sandboxed(_)) { &canon } else { dir.path() };
        assert_eq!(params["template_path"], json!(base.join("tpl").join("plate.cbtemplate").to_string_lossy()));

        let mut str_params = json!({ "template": inline_tpl_str });
        resolver.sanitize_params(&mut str_params)?;
        assert_eq!(str_params["template"], json!(inline_tpl_str));
    }

    let mut bad = json!({ "template": inline_tpl, "templatePath": "../escape.cbtemplate" });
    assert!(matches!(PathResolver::Sandboxed(guard).sanitize_params(&mut bad), Err(PlatformError::PathEscape { .. })));
    Ok(())
}

#[cfg(unix)]
#[test]
fn r2_s01_03_atomic_writes_and_project_saves_preserve_mode_and_symlinks() -> TestResult {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let dir = TempDirGuard::new("perms")?;
    let (real_file, link_file) = (dir.child("real.curvebook"), dir.child("link.curvebook"));
    let mut doc = sample_audit_project();
    save_project_file(&real_file, &doc)?;
    fs::set_permissions(&real_file, fs::Permissions::from_mode(0o600))?;
    symlink(&real_file, &link_file)?;

    doc.title = String::from("Updated Via Symlink");
    save_project_file(&link_file, &doc)?;
    assert!(fs::symlink_metadata(&link_file)?.file_type().is_symlink());
    assert_eq!(
        (fs::metadata(&real_file)?.permissions().mode() & 0o777, open_project_file(&real_file)?.title.as_str()),
        (0o600, "Updated Via Symlink")
    );

    let cfg = dir.child("prefs.json");
    fs::write(&cfg, b"{}")?;
    fs::set_permissions(&cfg, fs::Permissions::from_mode(0o640))?;
    write_atomic(&cfg, b"{\"theme\":\"dark\"}")?;
    assert_eq!(fs::metadata(&cfg)?.permissions().mode() & 0o777, 0o640);
    Ok(())
}

#[test]
fn r2_s01_04_canvas_preview_filter_serde_matches_canonical_names_and_pascal_case() -> TestResult {
    assert_eq!(
        (serde_json::to_string(&CanvasPreviewFilter::GrayscalePrint)?, serde_json::to_string(&CanvasPreviewFilter::Normal)?),
        (String::from("\"grayscale\""), String::from("\"normal\""))
    );
    for (raw, expected) in [
        ("\"grayscale\"", CanvasPreviewFilter::GrayscalePrint),
        ("\"GrayscalePrint\"", CanvasPreviewFilter::GrayscalePrint),
        ("\"deuteranopia\"", CanvasPreviewFilter::Deuteranopia),
        ("\"Deuteranopia\"", CanvasPreviewFilter::Deuteranopia),
        ("\"protanopia\"", CanvasPreviewFilter::Protanopia),
        ("\"tritanopia\"", CanvasPreviewFilter::Tritanopia),
        ("\"Normal\"", CanvasPreviewFilter::Normal),
    ] {
        assert_eq!(serde_json::from_str::<CanvasPreviewFilter>(raw)?, expected);
    }
    assert!(serde_json::from_str::<CanvasPreviewFilter>("\"invalid-mode\"").is_err());
    Ok(())
}

#[test]
fn r2_s05_02_templates_strip_checkpoints_and_notes_and_archive_validates_both() -> TestResult {
    let doc = sample_audit_project();
    let stripped = strip_project_data_for_template(&doc)?;
    assert!(stripped.checkpoints.is_empty() && stripped.data_sheets[0].exclusion_notes.is_empty());

    let tpl_bytes = save_template_bytes(&doc)?;
    let tpl_zip = ZipArchive::from_bytes(&tpl_bytes)?;
    let tpl_doc_json = tpl_zip.get_utf8("document.json")?.ok_or("missing document.json")?;
    assert!(!tpl_doc_json.contains("Private cohort snapshot") && !tpl_doc_json.contains("Patient sample #4 hemolyzed"));
    assert!(open_template_bytes(&tpl_bytes)?.checkpoints.is_empty() && instantiate_template_bytes(&tpl_bytes, Some("Fresh"))?.checkpoints.is_empty());

    let mut nan_snap = doc.clone();
    nan_snap.checkpoints.clear();
    if let TableArchetype::Column(ref mut c) = nan_snap.data_sheets[0].archetype {
        c.data_sets[0].cells[0][0] = Cell::number(1.0);
    }
    let nan_json = serde_json::to_string(&nan_snap)?.replace("1.0", "1e99999");
    let nested_json = serde_json::to_string(&doc)?;

    type MutFn = Box<dyn Fn(&mut ProjectDocument)>;
    type CheckFn = fn(&Result<(), FormatError>) -> bool;
    let invalid_cases: Vec<(&str, MutFn, CheckFn)> = vec![
        ("empty_cp_id", Box::new(|d| d.checkpoints[0].id = String::from("   ")), |r| matches!(r, Err(FormatError::Doc(DocError::EmptyIdentifier)))),
        (
            "dup_cp_id",
            Box::new(|d| {
                let c = d.checkpoints[0].clone();
                d.checkpoints.push(c);
            }),
            Result::is_err,
        ),
        ("long_cp_name", Box::new(|d| d.checkpoints[0].name = "x".repeat(MAX_TITLE_BYTES + 1)), |r| {
            matches!(r, Err(FormatError::Doc(DocError::TitleTooLong { .. })))
        }),
        ("nested_cp", Box::new(move |d| d.checkpoints[0].snapshot_json = nested_json.clone()), Result::is_err),
        ("corrupt_snap_num", Box::new(move |d| d.checkpoints[0].snapshot_json = nan_json.clone()), Result::is_err),
        (
            "oob_note",
            Box::new(|d| {
                d.data_sheets[0].exclusion_notes.push(CellExclusionNote {
                    coord: CellCoord::new(99, 0, 0),
                    reason_tag: String::from("outlier"),
                    note: String::from("oob"),
                    timestamp_utc: String::from("2026-11-15T10:00:00Z"),
                })
            }),
            |r| matches!(r, Err(FormatError::Doc(DocError::CellOutOfBounds { .. }))),
        ),
        ("unexcluded_note", Box::new(|d| d.data_sheets[0].exclusion_notes[0].coord = CellCoord::new(0, 0, 0)), Result::is_err),
        ("long_note", Box::new(|d| d.data_sheets[0].exclusion_notes[0].note = "n".repeat(MAX_TITLE_BYTES + 1)), |r| {
            matches!(r, Err(FormatError::Doc(DocError::TitleTooLong { .. })))
        }),
    ];
    for (label, mutate, check) in invalid_cases {
        let mut bad = doc.clone();
        mutate(&mut bad);
        assert!(check(&validate_project_document(&bad)), "{label}");
    }
    Ok(())
}

#[test]
fn r2_s05_04_preferences_and_journal_schemas_match_migrator_and_serde_contracts() -> TestResult {
    let prefs = preferences_schema();
    assert!(prefs.get("required").is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)));
    assert_eq!(
        (&prefs["properties"]["version"]["minimum"], &prefs["properties"]["version"]["maximum"], &prefs["properties"]["shortcuts"]["type"]),
        (&json!(0), &json!(1), &json!(["object", "null"]))
    );

    let journal = journal_record_schema();
    for (def_name, max_fields) in [("JournalOpRecord", &["seq"][..]), ("JournalLockLease", &["acquired_epoch_ms", "ttl_ms"][..])] {
        let def = &journal["$defs"][def_name];
        let req: BTreeSet<&str> = def["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(!req.contains("format_version"));
        for f in max_fields {
            assert_eq!(def["properties"][f]["maximum"], Value::from(u64::MAX), "{def_name}.{f}");
        }
    }
    Ok(())
}

#[test]
fn r2_s06_03_save_paths_reject_newer_schema_versions_on_doc_and_disk() -> TestResult {
    let dir = TempDirGuard::new("schema-guard")?;
    let mut doc = sample_audit_project();
    let reg = FormatRegistry::default_registry();

    let mut future_doc = doc.clone();
    future_doc.schema_version = CURRENT_SCHEMA_VERSION + 1;
    assert!(matches!(save_project_bytes(&future_doc), Err(FormatError::UnsupportedSchemaVersion { .. })));
    assert!(matches!(save_template_bytes(&future_doc), Err(FormatError::UnsupportedSchemaVersion { .. })));
    assert!(matches!(save_project_file(&dir.child("fut.curvebook"), &future_doc), Err(FormatError::UnsupportedSchemaVersion { .. })));
    assert!(matches!(save_project_unpacked_dir(&future_doc, &dir.child("fut.curvebook.d")), Err(FormatError::UnsupportedSchemaVersion { .. })));

    let future_ver = CURRENT_SCHEMA_VERSION + 2;
    let future_manifest = json!({ "format": "curvebook-archive", "schema_version": future_ver, "kind": "Project", "title": "Future", "document_crc32": 0, "sheets": [], "future_required_field": true });
    let future_doc_bytes = format!(r#"{{"schema_version":{future_ver},"title":"Future"}}"#).into_bytes();
    let future_zip = build_zip_entries(&[("manifest.json", &serde_json::to_vec(&future_manifest)?), ("document.json", &future_doc_bytes)]);

    let (proj_path, tpl_path) = (dir.child("vnext.curvebook"), dir.child("vnext.cbtemplate"));
    fs::write(&proj_path, &future_zip)?;
    fs::write(&tpl_path, &future_zip)?;
    doc.schema_version = CURRENT_SCHEMA_VERSION;
    assert!(matches!(save_project_file(&proj_path, &doc), Err(FormatError::UnsupportedSchemaVersion { version, .. }) if version == future_ver));
    assert!(matches!(save_template_file(&tpl_path, &doc), Err(FormatError::UnsupportedSchemaVersion { version, .. }) if version == future_ver));
    for (fmt, path) in [("curvebook", &proj_path), ("cbtemplate", &tpl_path)] {
        assert!(matches!(
            reg.exporter_by_format(fmt).unwrap().export_path(ExportSource::Document(&doc), path, &ExportOptions::default()),
            Err(FormatError::UnsupportedSchemaVersion { .. })
        ));
        assert_eq!(fs::read(path)?, future_zip, "{fmt}");
    }
    for (dname, fname, payload) in
        [("vnext.curvebook.d", "manifest.json", serde_json::to_vec(&future_manifest)?), ("docvnext.curvebook.d", "document.json", future_doc_bytes)]
    {
        let p = dir.child(dname);
        fs::create_dir_all(&p)?;
        fs::write(p.join(fname), payload)?;
        assert!(
            matches!(save_project_unpacked_dir(&doc, &p), Err(FormatError::UnsupportedSchemaVersion { version, .. }) if version == future_ver),
            "{dname}"
        );
    }
    Ok(())
}

#[test]
fn r2_s06_08_json_adapter_validates_floats_exports_result_sheet_and_returns_sheet_not_found() -> TestResult {
    let reg = FormatRegistry::default_registry();
    let (json_exp, csv_exp, tsv_exp) =
        (reg.exporter_by_format("json").unwrap(), reg.exporter_by_format("csv").unwrap(), reg.exporter_by_format("tsv").unwrap());
    let mut doc = sample_audit_project();

    let default_json: Value = serde_json::from_slice(&json_exp.export_bytes(ExportSource::Document(&doc), &ExportOptions::default())?)?;
    assert!(default_json["id"] == "res-1" && default_json.get("data_sheets").is_none());

    let mut no_res = doc.clone();
    no_res.result_sheets.clear();
    assert!(matches!(json_exp.export_bytes(ExportSource::Document(&no_res), &ExportOptions::default()), Err(FormatError::UnsupportedFormat { .. })));

    let missing_opts = ExportOptions { sheet_id: Some(String::from("does-not-exist")), ..Default::default() };
    for exp in [json_exp, csv_exp, tsv_exp] {
        assert!(matches!(exp.export_bytes(ExportSource::Document(&doc), &missing_opts), Err(FormatError::Doc(DocError::SheetNotFound { .. }))));
    }

    if let TableArchetype::Column(ref mut c) = doc.data_sheets[0].archetype {
        c.data_sets[0].cells[0][0] = Cell { value: CellValue::Number(f64::NAN), excluded: false };
    }
    assert!(matches!(
        json_exp.export_bytes(ExportSource::DataSheet(&doc.data_sheets[0]), &ExportOptions::default()),
        Err(FormatError::NonFiniteFloat { .. })
    ));
    assert!(matches!(
        json_exp.export_bytes(ExportSource::Document(&doc), &ExportOptions { sheet_id: Some(String::from("sheet-a")), ..Default::default() }),
        Err(FormatError::NonFiniteFloat { .. })
    ));
    Ok(())
}

#[test]
fn r2_s06_09_batch_schema_and_version_validator_match_cli_contract() -> TestResult {
    let schema = batch_v1_schema();
    assert_eq!(
        (&schema["not"]["properties"]["template"]["type"], &schema["not"]["properties"]["project"]["type"]),
        (&json!("string"), &json!("string"))
    );

    let input_props = schema["$defs"]["BatchInput"]["properties"].as_object().unwrap();
    assert!(["sheet_id", "sheetId", "table_kind", "tableKind", "subcolumnMode", "decimalSeparator"].iter().all(|k| input_props.contains_key(*k)));
    assert!(
        input_props["delimiter"].get("maxLength") == Some(&json!(4096)) && schema["$defs"]["BatchInput"]["anyOf"].as_array().map(Vec::len) == Some(4)
    );

    let cmd_def = &schema["$defs"]["BatchCommand"];
    assert_eq!((&cmd_def["properties"]["params"]["type"], cmd_def["anyOf"].as_array().map(Vec::len)), (&json!(["object", "null"]), Some(3)));

    let exp_props = schema["$defs"]["BatchExport"]["properties"].as_object().unwrap();
    assert!(["sheet_id", "sheetId", "tabIndex", "pdfVersion", "ttfFont"].iter().all(|k| exp_props.contains_key(*k)));
    let formats: BTreeSet<&str> = exp_props["format"]["enum"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(["tif", "curvebook-dir", "unpacked", "dir", "emf", "cbtemplate", "jpg", "jpeg"].iter().all(|f| formats.contains(f)));
    assert_eq!(
        (&exp_props["dpi"]["type"], &exp_props["dpi"]["minimum"], &exp_props["dpi"]["maximum"]),
        (&json!(["integer", "null"]), &json!(18), &json!(2_400))
    );

    assert!(validate_batch_manifest_version(&json!({ "schema": "curvebook.batch.v1" })).is_ok());
    for (s, ver) in [("curvebook.batch.v2", 2), ("curvebook.batch.v0", 0)] {
        assert_eq!(
            validate_batch_manifest_version(&json!({ "schema": s })).unwrap_err(),
            FormatError::UnsupportedSchemaVersion { version: ver, max_supported: 1 }
        );
    }
    for bad in ["curvebook.batch.v01", "curvebook.batch.v+1", "curvebook.batch.v-1", "lumencraft.batch.v1", "lumencraft.batch.v2"] {
        assert!(matches!(validate_batch_manifest_version(&json!({ "schema": bad })), Err(FormatError::UnsupportedFormat { .. })), "{bad}");
    }
    Ok(())
}

#[test]
fn r1_s01_07_color_ramp_serde_json_validation_and_normalization() {
    let stops: Vec<_> = (0..=MAX_CUSTOM_STOPS)
        .map(|i| json!({ "position": (i as f64) / (MAX_CUSTOM_STOPS as f64), "color": { "r": 10, "g": 20, "b": 30, "a": 255 } }))
        .collect();
    let too_many_json = json!({ "Custom": { "stops": stops } }).to_string();
    assert!(serde_json::from_str::<ColorRamp>(&too_many_json).is_err(), "deserializing > MAX_CUSTOM_STOPS must fail");

    let valid_unsorted = json!({
        "Custom": {
            "stops": [
                { "position": 1.5, "color": { "r": 255, "g": 255, "b": 255, "a": 255 } },
                { "position": 0.5, "color": { "r": 255, "g": 0, "b": 0, "a": 255 } },
                { "position": 0.5, "color": { "r": 0, "g": 255, "b": 0, "a": 255 } },
                { "position": 0.5, "color": { "r": 0, "g": 0, "b": 255, "a": 255 } },
                { "position": -0.5, "color": { "r": 0, "g": 0, "b": 0, "a": 255 } }
            ]
        }
    })
    .to_string();
    let ColorRamp::Custom { stops: norm } = serde_json::from_str::<ColorRamp>(&valid_unsorted).unwrap() else {
        panic!("expected Custom ColorRamp");
    };
    assert_eq!(
        norm,
        vec![
            ColorStop { position: 0.0, color: Rgba8::BLACK },
            ColorStop { position: 0.5, color: Rgba8::rgb(255, 0, 0) },
            ColorStop { position: 0.5, color: Rgba8::rgb(0, 0, 255) },
            ColorStop { position: 1.0, color: Rgba8::WHITE },
        ]
    );
}

#[test]
fn schema_v11_to_v12_migration_stamps_legacy_v1_preserves_elements_and_refuses_v13() -> TestResult {
    use curvebook_chart::compile_graph;
    use curvebook_doc::{FigureStyle, FigureStyleProfile, FigureTypeRoles};

    assert_eq!(CURRENT_SCHEMA_VERSION, 18);

    // 1. Build a representative v11 project with per-element values and compile before migration.
    let mut doc = base_image_project();
    let gs = &mut doc.graph_sheets[0];
    gs.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    gs.spec.figure_style = FigureStyle::legacy_v1();
    if let Some(series) = gs.spec.series.first_mut()
        && let Some(eb) = series.y_error_bars.as_mut()
    {
        eb.stroke_width_pt = Some(1.75);
        eb.cap_width_pt = Some(5.5);
    }
    let pre_scene = compile_graph(&doc.graph_sheets[0], &doc)?;

    // 2. Synthesize a schema-v11 document JSON without `figure_style` on ProjectDocument or GraphSpec.
    let mut v11_val = serde_json::to_value(&doc)?;
    v11_val["schema_version"] = json!(11);
    v11_val.as_object_mut().unwrap().remove("figure_style");
    for g in v11_val["graph_sheets"].as_array_mut().unwrap() {
        g["spec"].as_object_mut().unwrap().remove("figure_style");
    }

    // 3. Migrate via archive open (11 -> CURRENT_SCHEMA_VERSION).
    let v11_zip = build_archive_zip_from_value(&v11_val, 11);
    let migrated = open_project_bytes(&v11_zip)?;
    assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(migrated.figure_style.is_none());
    assert_eq!(migrated.graph_sheets[0].spec.figure_style.profile, FigureStyleProfile::LegacyV1);
    assert!(!migrated.graph_sheets[0].spec.figure_style.has_overrides());
    let eb_after = migrated.graph_sheets[0].spec.series[0].y_error_bars.as_ref().unwrap();
    assert_eq!(eb_after.stroke_width_pt, Some(1.75));
    assert_eq!(eb_after.cap_width_pt, Some(5.5));

    let after_mig_scene = compile_graph(&migrated.graph_sheets[0], &migrated)?;
    assert_eq!(pre_scene, after_mig_scene, "v11 -> v12 migration must produce identical ChartScene");

    // 4. Save at current schema and reopen, proving round-trip scene equivalence and project-level figure_style persistence.
    let saved_v12 = save_project_bytes(&migrated)?;
    let reopened = open_project_bytes(&saved_v12)?;
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.graph_sheets[0].spec.figure_style.profile, FigureStyleProfile::LegacyV1);
    let after_reopen_scene = compile_graph(&reopened.graph_sheets[0], &reopened)?;
    assert_eq!(pre_scene, after_reopen_scene, "v12 save + reopen must produce identical ChartScene");

    let mut with_proj_style = reopened;
    with_proj_style.figure_style = Some(FigureStyle {
        profile: FigureStyleProfile::UnifiedV1,
        type_roles: FigureTypeRoles { title_pt: Some(13.0), ..FigureTypeRoles::default() },
        ..FigureStyle::unified_v1()
    });
    let saved_with_style = save_project_bytes(&with_proj_style)?;
    let reopened_with_style = open_project_bytes(&saved_with_style)?;
    assert_eq!(reopened_with_style.figure_style, with_proj_style.figure_style);

    // 5. Forward-safety refusal: schema_version > CURRENT_SCHEMA_VERSION must be rejected cleanly.
    let future_ver = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&migrated)?;
    future_val["schema_version"] = json!(future_ver);
    let err = open_project_bytes(&build_archive_zip_from_value(&future_val, future_ver)).unwrap_err();
    assert_eq!(err, FormatError::UnsupportedSchemaVersion { version: future_ver, max_supported: CURRENT_SCHEMA_VERSION });

    Ok(())
}

#[test]
fn schema_v11_to_v12_multi_family_and_layout_scene_equivalence() -> TestResult {
    use curvebook_chart::{ChartScene, PathCmd, ScenePrimitive, compile_graph, compile_layout};
    use curvebook_doc::{DiagnosticPlotKind, FigureStyleProfile, GraphKind, HistogramDisplayStyle, VariableRole};
    use curvebook_palette::{ColormapId, PaletteId};

    const TOL_PT: f64 = 1e-9;
    let assert_near = |a: f64, b: f64, ctx: &str| {
        assert!(a.is_finite() && b.is_finite() && (a - b).abs() <= TOL_PT, "{ctx}: {a} vs {b}");
    };
    let assert_scene_near = |label: &str, exp: &ChartScene, act: &ChartScene| {
        assert_eq!(exp.sheet_id, act.sheet_id, "{label}: sheet_id");
        assert_near(exp.width_pt, act.width_pt, &format!("{label}.width_pt"));
        assert_near(exp.height_pt, act.height_pt, &format!("{label}.height_pt"));
        assert_near(exp.plot_rect_pt.x, act.plot_rect_pt.x, &format!("{label}.plot.x"));
        assert_near(exp.plot_rect_pt.y, act.plot_rect_pt.y, &format!("{label}.plot.y"));
        assert_near(exp.plot_rect_pt.width, act.plot_rect_pt.width, &format!("{label}.plot.w"));
        assert_near(exp.plot_rect_pt.height, act.plot_rect_pt.height, &format!("{label}.plot.h"));
        assert_eq!(exp.primitives.len(), act.primitives.len(), "{label}: prim len");
        for (i, (pa, pb)) in exp.primitives.iter().zip(&act.primitives).enumerate() {
            match (pa, pb) {
                (ScenePrimitive::Text(ta), ScenePrimitive::Text(tb)) => {
                    assert_eq!(ta.rich, tb.rich, "{label}[{i}].rich");
                    assert_near(ta.anchor_pt.x, tb.anchor_pt.x, &format!("{label}[{i}].x"));
                    assert_near(ta.anchor_pt.y, tb.anchor_pt.y, &format!("{label}[{i}].y"));
                    assert_near(ta.font_size_pt, tb.font_size_pt, &format!("{label}[{i}].fs"));
                    assert_near(ta.rotation_deg, tb.rotation_deg, &format!("{label}[{i}].rot"));
                }
                (ScenePrimitive::Path { path: p1, fill: f1, stroke: s1, .. }, ScenePrimitive::Path { path: p2, fill: f2, stroke: s2, .. }) => {
                    assert_eq!(f1, f2, "{label}[{i}].fill");
                    assert_eq!(p1.commands.len(), p2.commands.len(), "{label}[{i}].cmds");
                    for (c1, c2) in p1.commands.iter().zip(&p2.commands) {
                        match (c1, c2) {
                            (PathCmd::MoveTo(a), PathCmd::MoveTo(b)) | (PathCmd::LineTo(a), PathCmd::LineTo(b)) => {
                                assert_near(a.x, b.x, &format!("{label}[{i}].pt.x"));
                                assert_near(a.y, b.y, &format!("{label}[{i}].pt.y"));
                            }
                            (PathCmd::CubicTo { c1: a1, c2: a2, to: t1 }, PathCmd::CubicTo { c1: b1, c2: b2, to: t2 }) => {
                                assert_near(a1.x, b1.x, &format!("{label}[{i}].c1.x"));
                                assert_near(a1.y, b1.y, &format!("{label}[{i}].c1.y"));
                                assert_near(a2.x, b2.x, &format!("{label}[{i}].c2.x"));
                                assert_near(a2.y, b2.y, &format!("{label}[{i}].c2.y"));
                                assert_near(t1.x, t2.x, &format!("{label}[{i}].to.x"));
                                assert_near(t1.y, t2.y, &format!("{label}[{i}].to.y"));
                            }
                            (PathCmd::QuadTo { control: a1, to: t1 }, PathCmd::QuadTo { control: b1, to: t2 }) => {
                                assert_near(a1.x, b1.x, &format!("{label}[{i}].q1.x"));
                                assert_near(a1.y, b1.y, &format!("{label}[{i}].q1.y"));
                                assert_near(t1.x, t2.x, &format!("{label}[{i}].qto.x"));
                                assert_near(t1.y, t2.y, &format!("{label}[{i}].qto.y"));
                            }
                            (PathCmd::Close, PathCmd::Close) => {}
                            _ => panic!("{label}[{i}]: mismatched PathCmd"),
                        }
                    }
                    match (s1, s2) {
                        (Some(sa), Some(sb)) => {
                            assert_eq!(sa.color, sb.color);
                            assert_near(sa.width_pt, sb.width_pt, &format!("{label}[{i}].sw"));
                        }
                        (None, None) => {}
                        _ => panic!("{label}[{i}]: stroke presence mismatch"),
                    }
                }
                (ScenePrimitive::PushClip { rect: r1 }, ScenePrimitive::PushClip { rect: r2 }) => {
                    for (k, a, b) in [("x", r1.x, r2.x), ("y", r1.y, r2.y), ("w", r1.width, r2.width), ("h", r1.height, r2.height)] {
                        assert_near(a, b, &format!("{label}[{i}].clip.{k}"));
                    }
                }
                (ScenePrimitive::PopClip, ScenePrimitive::PopClip) | (ScenePrimitive::PopGroup, ScenePrimitive::PopGroup) => {}
                (ScenePrimitive::PushGroup { id: a }, ScenePrimitive::PushGroup { id: b }) if a == b => {}
                _ => panic!("{label}[{i}]: primitive variant mismatch"),
            }
        }
    };

    let mut doc = ProjectDocument::new("Multi-Family v11 -> v12 Equivalence")?;

    // XY
    let xy_ds = xy_sheet("d-xy", SubcolumnMode::Single, 2, 4);
    let xy_gs = GraphSheet::new_uninitialized_for_data("g-xy", &xy_ds)?;
    doc.add_data_sheet(xy_ds)?;
    doc.add_graph_sheet(xy_gs)?;

    // Column + Histogram + ROC + Estimation
    let col_ds = col_sheet("d-col", 3, 4);
    let col_gs = GraphSheet::new_uninitialized_for_data("g-col", &col_ds)?;
    let mut hist_gs = GraphSheet::new_uninitialized_for_data("g-hist", &col_ds)?;
    hist_gs.spec.kind = GraphKind::Histogram;
    hist_gs.spec.histogram.display_style = HistogramDisplayStyle::Bars;
    let mut roc_gs = GraphSheet::new_uninitialized_for_data("g-roc", &col_ds)?;
    roc_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve);
    doc.add_data_sheet(col_ds)?;
    doc.add_graph_sheet(col_gs.clone())?;
    doc.add_graph_sheet(hist_gs)?;
    doc.add_graph_sheet(roc_gs)?;

    // Grouped
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    grp.data_sets[0].cells = vec![vec![Cell::number(3.0), Cell::number(3.4)], vec![Cell::number(4.0), Cell::number(4.5)]].into();
    grp.data_sets[1].cells = vec![vec![Cell::number(3.2), Cell::number(3.6)], vec![Cell::number(7.1), Cell::number(7.5)]].into();
    let grp_ds = DataSheet::new("d-grp", "Grouped", TableArchetype::Grouped(grp))?;
    let grp_gs = GraphSheet::new_uninitialized_for_data("g-grp", &grp_ds)?;
    doc.add_data_sheet(grp_ds)?;
    doc.add_graph_sheet(grp_gs)?;

    // Contingency
    let mut cont = ContingencyTable::new(2, 2)?;
    cont.data_sets[0].cells = vec![vec![Cell::number(14.0)], vec![Cell::number(26.0)]].into();
    cont.data_sets[1].cells = vec![vec![Cell::number(31.0)], vec![Cell::number(9.0)]].into();
    let cont_ds = DataSheet::new("d-cont", "Contingency", TableArchetype::Contingency(cont))?;
    let cont_gs = GraphSheet::new_uninitialized_for_data("g-cont", &cont_ds)?;
    doc.add_data_sheet(cont_ds)?;
    doc.add_graph_sheet(cont_gs)?;

    // PartsOfWhole
    let mut pow = PartsOfWholeTable::new(1, 3)?;
    pow.data_sets[0].cells = vec![vec![Cell::number(50.0)], vec![Cell::number(30.0)], vec![Cell::number(20.0)]].into();
    let pow_ds = DataSheet::new("d-pow", "Parts", TableArchetype::PartsOfWhole(pow))?;
    let pow_gs = GraphSheet::new_uninitialized_for_data("g-pow", &pow_ds)?;
    doc.add_data_sheet(pow_ds)?;
    doc.add_graph_sheet(pow_gs)?;

    // Survival
    let mut surv = SurvivalTable::new(2, 4)?;
    for (r, (t, s0, s1)) in [(2.0, 1.0, 0.0), (4.0, 1.0, 1.0), (6.0, 0.0, 0.0), (8.0, 1.0, 1.0)].into_iter().enumerate() {
        surv.times[r] = Cell::number(t);
        surv.cohorts[0].cells[r][0] = Cell::number(s0);
        surv.cohorts[1].cells[r][0] = Cell::number(s1);
    }
    let surv_ds = DataSheet::new("d-surv", "Survival", TableArchetype::Survival(surv))?;
    let surv_gs = GraphSheet::new_uninitialized_for_data("g-surv", &surv_ds)?;
    doc.add_data_sheet(surv_ds)?;
    doc.add_graph_sheet(surv_gs)?;

    // Multivariate bubble + categorical + Volcano diagnostic
    let mut mv = MultipleVariablesTable::new(4, 4)?;
    mv.variables[0].role = VariableRole::Continuous;
    mv.variables[0].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)].into();
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[1].cells = vec![Cell::number(2.0), Cell::number(5.0), Cell::number(7.0), Cell::number(9.0)].into();
    mv.variables[2].role = VariableRole::Continuous;
    mv.variables[2].cells = vec![Cell::number(10.0), Cell::number(25.0), Cell::number(40.0), Cell::number(60.0)].into();
    mv.variables[3].role = VariableRole::Categorical;
    mv.variables[3].cells = vec![Cell::text("WT"), Cell::text("WT"), Cell::text("KO"), Cell::text("KO")].into();
    let mv_ds = DataSheet::new("d-mv", "MV", TableArchetype::MultipleVariables(mv))?;
    let mut mv_bubble = GraphSheet::new_uninitialized_for_data("g-mv-bubble", &mv_ds)?;
    mv_bubble.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(2, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None),
        size: SizeChannelMapping::Variable { column: 2, min_radius_pt: 2.5, max_radius_pt: 8.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mut mv_cat = GraphSheet::new_uninitialized_for_data("g-mv-cat", &mv_ds)?;
    mv_cat.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary { gdo: col_gs.spec.series[0].gdo.clone(), y_error_bars: Some(ErrorBarSpec::default()) },
        x_column: 3,
        y_column: 1,
        color: ColorChannelMapping::Categorical { column: 3, palette: PaletteId::OkabeIto, level_order_override: None },
        size: SizeChannelMapping::Constant { radius_pt: 2.5 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    let mut volcano_gs = GraphSheet::new_uninitialized_for_data("g-volcano", &mv_ds)?;
    volcano_gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Volcano);
    volcano_gs.spec.multivariate = None;
    doc.add_data_sheet(mv_ds)?;
    doc.add_graph_sheet(mv_bubble)?;
    doc.add_graph_sheet(mv_cat)?;
    doc.add_graph_sheet(volcano_gs)?;

    // Multi-panel LayoutSheet
    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(live_graph_item("p-a", "g-xy"));
    layout_spec.items.push(live_graph_item("p-b", "g-col"));
    doc.add_layout_sheet(LayoutSheet::new("l-1", "Figure 1", layout_spec)?)?;

    // Stamp simulated v11 graphs with LegacyV1 + 360x260 pt before compiling baseline
    for g in &mut doc.graph_sheets {
        g.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
        g.spec.figure_style = curvebook_doc::FigureStyle::legacy_v1();
    }

    // Compile all graphs + layout before migration
    let pre_graphs: Vec<ChartScene> = doc.graph_sheets.iter().map(|g| compile_graph(g, &doc)).collect::<Result<_, _>>()?;
    let pre_layout = compile_layout(&doc.layout_sheets[0], &doc)?;

    // Synthesize schema-v11 archive (no `figure_style` fields)
    let mut v11_val = serde_json::to_value(&doc)?;
    v11_val["schema_version"] = json!(11);
    v11_val.as_object_mut().unwrap().remove("figure_style");
    for g in v11_val["graph_sheets"].as_array_mut().unwrap() {
        g["spec"].as_object_mut().unwrap().remove("figure_style");
    }
    let v11_zip = build_archive_zip_from_value(&v11_val, 11);

    // Migrate v11 -> CURRENT_SCHEMA_VERSION
    let migrated = open_project_bytes(&v11_zip)?;
    assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
    for g in &migrated.graph_sheets {
        assert_eq!(g.spec.figure_style.profile, FigureStyleProfile::LegacyV1);
    }
    let mig_graphs: Vec<ChartScene> = migrated.graph_sheets.iter().map(|g| compile_graph(g, &migrated)).collect::<Result<_, _>>()?;
    let mig_layout = compile_layout(&migrated.layout_sheets[0], &migrated)?;

    // Save + reopen
    let saved_v12 = save_project_bytes(&migrated)?;
    let reopened = open_project_bytes(&saved_v12)?;
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    let reopen_graphs: Vec<ChartScene> = reopened.graph_sheets.iter().map(|g| compile_graph(g, &reopened)).collect::<Result<_, _>>()?;
    let reopen_layout = compile_layout(&reopened.layout_sheets[0], &reopened)?;

    for ((pre, mig), reo) in pre_graphs.iter().zip(&mig_graphs).zip(&reopen_graphs) {
        assert_scene_near(&format!("migrated {}", pre.sheet_id), pre, mig);
        assert_scene_near(&format!("reopened {}", pre.sheet_id), pre, reo);
    }
    assert_scene_near("migrated layout", &pre_layout, &mig_layout);
    assert_scene_near("reopened layout", &pre_layout, &reopen_layout);
    Ok(())
}

#[test]
fn virtual_workspace_enforces_bounded_json_windows_paths_and_newer_schema_overwrite_guard() -> TestResult {
    use curvebook_format::VirtualWorkspaceFolder;

    // CB-932: Windows drive prefix rejected with typed FormatError::UnsafePath.
    assert!(matches!(VirtualWorkspaceFolder::normalize_rel_path("C:secret.json"), Err(FormatError::UnsafePath { .. })));
    assert!(matches!(VirtualWorkspaceFolder::normalize_rel_path("../escape.json"), Err(FormatError::UnsafePath { .. })));

    // CB-932: Save over a newer-schema virtual snapshot fails closed with UnsupportedSchemaVersion.
    let doc = sample_column_project("Current Doc");
    let mut future_folder = VirtualWorkspaceFolder::new("future.curvebook.d");
    let future_ver = CURRENT_SCHEMA_VERSION + 2;
    future_folder.write_text("manifest.json", &format!(r#"{{"format":"curvebook-archive","schema_version":{future_ver}}}"#))?;
    assert!(matches!(
        future_folder.save_unpacked_snapshot(&doc),
        Err(FormatError::UnsupportedSchemaVersion { version, .. }) if version == future_ver
    ));

    // CB-932: Deeply nested / oversized JSON in virtual snapshot hits bounded JSON parser rather than unbounded DOM.
    let mut folder = VirtualWorkspaceFolder::new("deep.curvebook.d");
    folder.save_unpacked_snapshot(&doc)?;
    let depth = 5000;
    let mut deep_json = String::with_capacity(depth * 2 + 16);
    for _ in 0..depth {
        deep_json.push('[');
    }
    for _ in 0..depth {
        deep_json.push(']');
    }
    let deep_bytes = deep_json.into_bytes();
    let deep_crc = crc32fast::hash(&deep_bytes);
    folder.write_file("document.json", deep_bytes)?;
    let mut manifest: serde_json::Value = serde_json::from_slice(folder.read_file("manifest.json").ok_or("missing manifest")?)?;
    manifest["document_crc32"] = json!(deep_crc);
    folder.write_file("manifest.json", serde_json::to_vec(&manifest)?)?;
    assert!(folder.open_unpacked_snapshot().is_err(), "deep JSON must be rejected by bounded JSON parser");

    // CB-1123: a document that is a valid object but carries far more `axis_link_groups` than the cap must
    // be stopped by the bounded streaming parser's array budget (an unbounded DOM parse would read every
    // item and fail later, at document validation, with a different error).
    let mut folder = VirtualWorkspaceFolder::new("wide.curvebook.d");
    folder.save_unpacked_snapshot(&doc)?;
    let mut document: serde_json::Value = serde_json::from_slice(folder.read_file("document.json").ok_or("missing document")?)?;
    let groups: Vec<serde_json::Value> =
        (0..5_000).map(|i| json!({ "id": format!("g{i}"), "name": format!("G{i}"), "axis_slot": document_axis_slot_y() })).collect();
    document["axis_link_groups"] = serde_json::Value::Array(groups);
    let wide_bytes = serde_json::to_vec(&document)?;
    let wide_crc = crc32fast::hash(&wide_bytes);
    folder.write_file("document.json", wide_bytes)?;
    let mut manifest: serde_json::Value = serde_json::from_slice(folder.read_file("manifest.json").ok_or("missing manifest")?)?;
    manifest["document_crc32"] = json!(wide_crc);
    folder.write_file("manifest.json", serde_json::to_vec(&manifest)?)?;
    match folder.open_unpacked_snapshot() {
        Err(FormatError::Json(msg)) => {
            assert!(msg.contains("JSON array length exceeds limit") && msg.contains("axis_link_groups"), "expected the array budget, got {msg:?}");
        }
        other => panic!("expected the bounded parser's array budget error, got {other:?}"),
    }

    Ok(())
}

fn document_axis_slot_y() -> serde_json::Value {
    serde_json::to_value(curvebook_doc::AxisSlot::Y).unwrap_or(serde_json::Value::Null)
}

#[test]
fn overwrite_guard_fails_closed_on_encrypted_zip_and_typed_zip64_and_lease_contention() -> TestResult {
    use curvebook_format::recovery::is_lease_contention_error;

    // CB-933: Encrypted ZIP (general purpose bit 0 = 0x0001 -> FormatError::UnsupportedFormat) fails closed.
    let mut enc_entry = RawZipEntry::stored(b"manifest.json", br#"{"format":"curvebook-archive","schema_version":99}"#);
    enc_entry.flags = 0x0001;
    let enc_zip = build_raw_zip(&[enc_entry], b"");
    assert!(
        matches!(curvebook_format::ensure_existing_archive_not_newer_bytes(&enc_zip), Err(FormatError::UnsupportedFormat { .. })),
        "encrypted ZIP must fail closed with UnsupportedFormat"
    );

    // CB-933: ZIP64 sentinel archive fails closed with typed FormatError::UnsupportedZip64.
    let zip64_bytes = synthesize_zip64_sentinel_bytes();
    assert!(
        matches!(curvebook_format::ensure_existing_archive_not_newer_bytes(&zip64_bytes), Err(FormatError::UnsupportedZip64 { .. })),
        "ZIP64 sentinel archive must fail closed with UnsupportedZip64"
    );

    // CB-933: is_lease_contention_error matches typed FormatError::LeaseContention, not arbitrary Io prose.
    assert!(is_lease_contention_error(&FormatError::LeaseContention { reason: String::from("held") }));
    assert!(!is_lease_contention_error(&FormatError::Io(String::from("is actively held by another writer"))));
    Ok(())
}

/// `CB-855` / the streaming document loader applies `validate_axis_link_groups`, like
/// `ProjectDocument::deserialize_with_mode`, so a stored group with inverted manual limits is
/// rejected on open, while a dangling member graph is pruned under `ValidationMode::Normalize`
/// (and rejected under strict deserialization).
#[test]
fn streaming_open_rejects_invalid_axis_link_groups() -> TestResult {
    use curvebook_doc::{AxisLinkGroup, AxisSlot, SheetId};
    use curvebook_format::VirtualWorkspaceFolder;

    let doc = sample_column_project("Axis Links");
    let build_folder = |name: &str, group: &AxisLinkGroup| -> Result<(VirtualWorkspaceFolder, Vec<u8>), Box<dyn std::error::Error>> {
        let mut folder = VirtualWorkspaceFolder::new(name);
        folder.save_unpacked_snapshot(&doc)?;
        let mut document: serde_json::Value = serde_json::from_slice(folder.read_file("document.json").ok_or("missing document")?)?;
        document["axis_link_groups"] = json!([serde_json::to_value(group)?]);
        let bytes = serde_json::to_vec(&document)?;
        let crc = crc32fast::hash(&bytes);
        folder.write_file("document.json", bytes.clone())?;
        let mut manifest: serde_json::Value = serde_json::from_slice(folder.read_file("manifest.json").ok_or("missing manifest")?)?;
        manifest["document_crc32"] = json!(crc);
        folder.write_file("manifest.json", serde_json::to_vec(&manifest)?)?;
        Ok((folder, bytes))
    };

    let invalid_limits =
        AxisLinkGroup { id: "g".to_owned(), name: "G".to_owned(), axis_slot: AxisSlot::Y, members: Vec::new(), manual_limits: Some((2.0, 1.0)) };
    let (folder, _) = build_folder("links.curvebook.d", &invalid_limits)?;
    assert!(folder.open_unpacked_snapshot().is_err(), "invalid axis link group {invalid_limits:?} must be rejected on open");

    let dangling_member = AxisLinkGroup {
        id: "g".to_owned(),
        name: "G".to_owned(),
        axis_slot: AxisSlot::Y,
        members: vec![SheetId::new("no-such-graph")],
        manual_limits: None,
    };
    let (folder2, bytes2) = build_folder("links-dangling.curvebook.d", &dangling_member)?;
    assert!(serde_json::from_slice::<ProjectDocument>(&bytes2).is_err(), "strict deserialization must still reject dangling member");
    assert!(folder2.open_unpacked_snapshot()?.axis_link_groups.is_empty(), "Normalize open must prune dangling axis_link_groups member");
    Ok(())
}
