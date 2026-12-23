//! Integration tests for `project.merge`, `sheet.clearOrigin`, and `SheetOrigin` provenance
//! across `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.pzfx`, `.prism`, and `.xlsx` (§10.1, §10.3, §10.6).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use crate::prelude::*;
use std::fs;

use curvebook_format::{
    ZipWriter, save_project_bytes, save_project_file, save_project_unpacked_dir, save_template_file, strip_project_data_for_template,
};
use curvebook_palette::Rgba8;

const PNG_1X1_A: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

const PNG_1X1_B: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn make_imported_result(id: &str, source: &str, kind_label: &str, stale: bool) -> ResultSheet {
    let spec = AnalysisSpec::new_imported_snapshot(id, Some(SheetId::new(source)), kind_label).unwrap();
    let mut rs = ResultSheet::new_imported(spec, "external_archive", kind_label, "Imported snapshot").unwrap();
    if stale {
        rs.status = ResultStatus::ImportedStale;
    }
    rs.tabs.push(ResultTab {
        id: String::from("main"),
        title: String::from("Main"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("Mean")],
        rows: vec![vec![ResultCell::Number { value: 12.5, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    rs
}

fn build_rich_project(title: &str, first_y: f64, png_bytes: &[u8], asset_id: &str, include_imported_results: bool) -> ProjectDocument {
    let mut doc = ProjectDocument::new(title).unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    xy.data_sets[0].cells = vec![vec![Cell::number(first_y)], vec![Cell::number(first_y * 2.0)]].into();
    let mut ds = DataSheet::new("d1", format!("{title} Table"), TableArchetype::Xy(xy)).unwrap();
    ds.info_sheet_id = Some(SheetId::new("i1"));
    ds.floating_notes.push(FloatingNote {
        id: NoteId::new("n1"),
        fill_color: Rgba8::rgba(255, 250, 200, 255),
        bounds_pt: RectPt::new(0.0, 0.0, 50.0, 30.0),
        minimized: false,
        body_markdown: String::from("Lot {{info:i1:Lot}}"),
    });
    doc.add_data_sheet(ds).unwrap();

    let mut info = InfoSheet::new_preseeded("i1", format!("{title} Info")).unwrap();
    info.linked_data_sheets.push(SheetId::new("d1"));
    info.notes_markdown = String::from("Ref {{info:i1:Lot}}");
    doc.add_info_sheet(info).unwrap();

    if include_imported_results {
        doc.add_result_sheet(make_imported_result("r1", "d1", "Imported Fit Fresh", false)).unwrap();
        doc.add_result_sheet(make_imported_result("r2", "d1", "Imported Fit Stale", true)).unwrap();
    }

    let asset = ProjectImageAsset { asset_id: asset_id.to_owned(), media_type: ImageMimeKind::Png, pixel_size: (1, 1), bytes: png_bytes.to_vec() };
    doc.upsert_image_asset(asset).unwrap();

    let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    gspec.series[0].legend_label = Some(String::from("Series {{info:i1:Lot}}"));
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g1"),
        title: format!("{title} Graph"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: SheetId::new("g1"),
        bounds_pt: RectPt::new(10.0, 10.0, 120.0, 90.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    lspec.items.push(LayoutItem::LiveTable {
        id: String::from("p2"),
        source_sheet_id: SheetId::new("d1"),
        tab_id: None,
        bounds_pt: RectPt::new(140.0, 10.0, 120.0, 90.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    lspec.items.push(LayoutItem::EmbeddedImage {
        id: String::from("p3"),
        asset_id: asset_id.to_owned(),
        bounds_pt: RectPt::new(10.0, 110.0, 40.0, 40.0),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        crop: CropInsetsPt::default(),
        border: None,
        badge_override: None,
    });
    doc.add_layout_sheet(LayoutSheet {
        id: SheetId::new("l1"),
        title: format!("{title} Layout"),
        spec: lspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    doc
}

fn assert_merged_references(doc: &ProjectDocument) {
    assert_eq!(doc.data_sheets.len(), 2);
    assert_eq!(doc.info_sheets.len(), 2);
    assert_eq!(doc.result_sheets.len(), 2);
    assert_eq!(doc.graph_sheets.len(), 2);
    assert_eq!(doc.layout_sheets.len(), 2);
    assert_eq!(doc.image_assets.len(), 2);

    let merged_ds = &doc.data_sheets[1];
    let merged_info = &doc.info_sheets[1];
    let merged_graph = &doc.graph_sheets[1];
    let merged_layout = &doc.layout_sheets[1];
    assert_ne!(merged_ds.id.as_str(), "d1");
    assert_ne!(merged_info.id.as_str(), "i1");
    assert_ne!(merged_graph.id.as_str(), "g1");
    assert_ne!(merged_layout.id.as_str(), "l1");
    assert_eq!(merged_ds.title, "Source Table", "titles must never be prefixed or altered");
    assert_eq!(merged_ds.info_sheet_id.as_ref(), Some(&merged_info.id));
    assert_eq!(merged_info.linked_data_sheets, vec![merged_ds.id.clone()]);
    assert_eq!(merged_graph.spec.primary_source_sheet_id, merged_ds.id);
    assert!(merged_ds.floating_notes[0].body_markdown.contains(&format!("{{{{info:{}:Lot}}}}", merged_info.id)));
    assert!(merged_graph.spec.series[0].legend_label.as_deref().unwrap().contains(&format!("{{{{info:{}:Lot}}}}", merged_info.id)));
    match &merged_layout.spec.items[0] {
        LayoutItem::LiveGraph { graph_sheet_id, .. } => assert_eq!(graph_sheet_id, &merged_graph.id),
        other => panic!("expected LiveGraph, got {other:?}"),
    }
    match &merged_layout.spec.items[1] {
        LayoutItem::LiveTable { source_sheet_id, .. } => assert_eq!(source_sheet_id, &merged_ds.id),
        other => panic!("expected LiveTable, got {other:?}"),
    }
}

fn assert_merged_origins_and_results(doc: &ProjectDocument, expected_origin: &SheetOrigin) {
    let merged_ds = &doc.data_sheets[1];
    assert_eq!(doc.result_sheets[0].status, ResultStatus::Imported);
    assert_eq!(doc.result_sheets[1].status, ResultStatus::ImportedStale);
    assert_eq!(doc.result_sheets[0].analysis.source_sheet_id.as_ref(), Some(&merged_ds.id));
    assert_eq!(doc.result_sheets[1].analysis.source_sheet_id.as_ref(), Some(&merged_ds.id));

    assert_eq!(doc.data_sheets[0].origin, None);
    assert_eq!(doc.info_sheets[0].origin, None);
    assert_eq!(doc.graph_sheets[0].origin, None);
    assert_eq!(doc.layout_sheets[0].origin, None);
    assert_eq!(merged_ds.origin.as_ref(), Some(expected_origin));
    assert_eq!(doc.info_sheets[1].origin.as_ref(), Some(expected_origin));
    assert_eq!(doc.result_sheets[0].origin.as_ref(), Some(expected_origin));
    assert_eq!(doc.result_sheets[1].origin.as_ref(), Some(expected_origin));
    assert_eq!(doc.graph_sheets[1].origin.as_ref(), Some(expected_origin));
    assert_eq!(doc.layout_sheets[1].origin.as_ref(), Some(expected_origin));
    assert!(!expected_origin.source_label.contains('/') && !expected_origin.source_label.contains('\\'));
}

#[test]
fn project_merge_curvebook_colliding_ids_assets_imported_results_and_exact_undo() {
    let dir = TempDir::try_new("cb-proj-merge-rich").unwrap();
    let asset_a = content_addressed_asset_id(PNG_1X1_A);
    let asset_b = content_addressed_asset_id(PNG_1X1_B);

    let mut target_session = Session::from_document(build_rich_project("Target", 10.0, PNG_1X1_A, &asset_a, false));
    let target_file = dir.path().join("target_study.curvebook");
    target_session.set_file_path(Some(target_file.clone()), true);
    target_session.execute("project.createCheckpoint", json!({ "name": "Target CP", "timestamp_utc": "unix:1700000001" })).unwrap();
    target_session.execute("sheet.select", json!({ "sheet_id": "d1", "mode": "navigator" })).unwrap();
    let before_doc = target_session.document().clone();

    let mut source_session = Session::from_document(build_rich_project("Source", 50.0, PNG_1X1_B, &asset_b, true));
    source_session.execute("project.createCheckpoint", json!({ "name": "Source CP", "timestamp_utc": "unix:1700000002" })).unwrap();
    source_session.execute("sheet.select", json!({ "sheet_id": "g1", "mode": "navigator" })).unwrap();
    let source_path = dir.path().join("nested").join("source_study.curvebook");
    fs::create_dir_all(source_path.parent().unwrap()).unwrap();
    save_project_file(&source_path, source_session.document()).unwrap();

    let outcome = target_session.execute("project.merge", json!({ "path": source_path.to_string_lossy(), "merged_at": "unix:1700000123" })).unwrap();
    assert!(outcome.mutated);
    assert_eq!(outcome.payload["source_label"], json!("source_study.curvebook"));
    assert_eq!(outcome.payload["source_format"], json!("curvebook"));
    assert_eq!(outcome.payload["merged_at"], json!("unix:1700000123"));
    assert_eq!(outcome.payload["added_sheets"], json!(6));

    let doc = target_session.document();
    assert_eq!(doc.title, "Target");
    assert_eq!(target_session.file_path(), Some(target_file.as_path()));
    assert_eq!(doc.checkpoints.len(), 1);
    assert_eq!(doc.checkpoints[0].name, "Target CP");
    assert_eq!(doc.active_sheet_id.as_ref().map(SheetId::as_str), Some("d1"));
    assert_eq!(doc.family_anchor_sheet_id.as_ref().map(SheetId::as_str), Some("d1"));

    let expected_origin = SheetOrigin::new("source_study.curvebook", "curvebook", "unix:1700000123").unwrap();
    assert_merged_references(doc);
    assert_merged_origins_and_results(doc, &expected_origin);

    assert!(target_session.undo().unwrap());
    assert_eq!(target_session.document(), &before_doc);
    assert_eq!(target_session.file_path(), Some(target_file.as_path()));

    assert!(target_session.redo().unwrap());
    assert_eq!(target_session.document().total_sheet_count(), before_doc.total_sheet_count() + 6);
}

#[test]
fn project_merge_unpacked_dir_template_inline_and_future_version_refusal() {
    let dir = TempDir::try_new("cb-proj-merge-variants").unwrap();
    let mut base = Session::from_document(ProjectDocument::new("Base").unwrap());
    base.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Local", "kind": "column", "cols": 1, "rows": 2 })).unwrap();

    // 1. Unpacked .curvebook.d/ directory
    let mut unpacked_doc = ProjectDocument::new("Unpacked Source").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    col.data_sets[0].cells = vec![vec![Cell::number(4.0)], vec![Cell::number(5.0)]].into();
    unpacked_doc.add_data_sheet(DataSheet::new("d1", "Unpacked Table", TableArchetype::Column(col)).unwrap()).unwrap();
    let unpacked_dir = dir.path().join("assay_bundle.curvebook.d");
    save_project_unpacked_dir(&unpacked_doc, &unpacked_dir).unwrap();

    let unpacked_path_with_slash = format!("{}/", unpacked_dir.display());
    base.execute("project.merge", json!({ "path": unpacked_path_with_slash, "merged_at": "unix:1700000200" })).unwrap();
    let unpacked_merged = base.document().data_sheets.last().unwrap();
    assert_eq!(unpacked_merged.title, "Unpacked Table");
    assert_eq!(unpacked_merged.origin, Some(SheetOrigin::new("assay_bundle.curvebook.d", "curvebook.d", "unix:1700000200").unwrap()));

    // 2. .cbtemplate archive (strips raw data values and stamps source_format = "cbtemplate")
    let tpl_path = dir.path().join("assay_template.cbtemplate");
    save_template_file(&tpl_path, &unpacked_doc).unwrap();
    base.execute("project.merge", json!({ "path": tpl_path.to_string_lossy(), "merged_at": "unix:1700000300" })).unwrap();
    let tpl_merged = base.document().data_sheets.last().unwrap();
    assert_eq!(tpl_merged.origin, Some(SheetOrigin::new("assay_template.cbtemplate", "cbtemplate", "unix:1700000300").unwrap()));
    match &tpl_merged.archetype {
        TableArchetype::Column(c) => assert!(c.data_sets[0].cells.iter().all(|row| row[0].active_number().is_none())),
        other => panic!("expected Column, got {other:?}"),
    }

    // 3. Inline bytes_base64 uses clean fallback basename and rejects separator-bearing source_label
    let inline_b64 = encode_base64(&save_project_bytes(&unpacked_doc).unwrap());
    let bad_label_err =
        base.execute("project.merge", json!({ "bytes_base64": inline_b64, "source_label": "/secret/path/study.curvebook" })).unwrap_err();
    assert_eq!(bad_label_err.code, ErrorCode::BadInput);

    base.execute("project.merge", json!({ "bytes_base64": inline_b64, "merged_at": "unix:1700000400" })).unwrap();
    let inline_merged = base.document().data_sheets.last().unwrap();
    assert_eq!(inline_merged.origin, Some(SheetOrigin::new("inline.curvebook", "curvebook", "unix:1700000400").unwrap()));

    // 4. Future schema_version is refused with UnsupportedVersion without mutating doc
    let future_ver = u64::from(CURRENT_SCHEMA_VERSION) + 1;
    let mut zw = ZipWriter::new();
    let doc_json = format!(r#"{{"schema_version":{future_ver},"title":"Future"}}"#).into_bytes();
    let manifest_json =
        format!(r#"{{"format":"curvebook-archive","schema_version":{future_ver},"kind":"Project","title":"Future","document_crc32":0,"sheets":[]}}"#)
            .into_bytes();
    zw.add_file("manifest.json", manifest_json).unwrap();
    zw.add_file("document.json", doc_json).unwrap();
    let future_b64 = encode_base64(&zw.finish().unwrap());
    let before = base.document().clone();
    let future_err = base.execute("project.merge", json!({ "bytes_base64": future_b64 })).unwrap_err();
    assert_eq!(future_err.code, ErrorCode::UnsupportedVersion);
    assert_eq!(base.document(), &before);
}

#[test]
fn project_merge_enforces_sheet_cap_asset_cap_and_cycle_rejection() {
    // 1. Sheet cap
    let mut full_doc = ProjectDocument::new("At Cap").unwrap();
    for i in 0..MAX_SHEETS_PER_PROJECT {
        full_doc.add_info_sheet(InfoSheet::new_preseeded(format!("i-{i}"), format!("Info {i}")).unwrap()).unwrap();
    }
    let mut one_sheet_doc = ProjectDocument::new("One More").unwrap();
    one_sheet_doc.add_info_sheet(InfoSheet::new_preseeded("extra", "Extra").unwrap()).unwrap();
    let one_b64 = encode_base64(&save_project_bytes(&one_sheet_doc).unwrap());

    let mut cap_session = Session::from_document(full_doc);
    let cap_before = cap_session.document().clone();
    let cap_err = cap_session.execute("project.merge", json!({ "bytes_base64": one_b64 })).unwrap_err();
    assert_eq!(cap_err.code, ErrorCode::ResourceLimit);
    assert_eq!(cap_session.document(), &cap_before);

    // 2. Image asset cap
    let mut asset_full_doc = ProjectDocument::new("Asset Cap").unwrap();
    for i in 0..MAX_PROJECT_IMAGE_ASSETS {
        let id = format!("img-{i:016x}");
        asset_full_doc
            .upsert_image_asset(ProjectImageAsset { asset_id: id, media_type: ImageMimeKind::Png, pixel_size: (1, 1), bytes: PNG_1X1_A.to_vec() })
            .unwrap();
    }
    let mut incoming_asset_doc = ProjectDocument::new("Extra Asset").unwrap();
    incoming_asset_doc
        .upsert_image_asset(ProjectImageAsset {
            asset_id: content_addressed_asset_id(PNG_1X1_B),
            media_type: ImageMimeKind::Png,
            pixel_size: (1, 1),
            bytes: PNG_1X1_B.to_vec(),
        })
        .unwrap();
    let incoming_asset_b64 = encode_base64(&save_project_bytes(&incoming_asset_doc).unwrap());
    let mut asset_session = Session::from_document(asset_full_doc);
    let asset_before = asset_session.document().clone();
    let asset_err = asset_session.execute("project.merge", json!({ "bytes_base64": incoming_asset_b64 })).unwrap_err();
    assert_eq!(asset_err.code, ErrorCode::ResourceLimit);
    assert_eq!(asset_session.document(), &asset_before);

    // 3. Cycle rejection (cyclic result sheet references in archive)
    let mut cyclic_doc = ProjectDocument::new("Cyclic").unwrap();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    cyclic_doc.add_data_sheet(DataSheet::new("d1", "Data", TableArchetype::Column(col)).unwrap()).unwrap();
    let r_a = ResultSheet::new(AnalysisSpec::new("ra", "rb", curvebook_doc::AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    let r_b = ResultSheet::new(AnalysisSpec::new("rb", "ra", curvebook_doc::AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    cyclic_doc.add_result_sheet(r_a).unwrap();
    cyclic_doc.add_result_sheet(r_b).unwrap();
    let doc_bytes = serde_json::to_vec(&cyclic_doc).unwrap();
    let crc = {
        let mut c = 0xFFFF_FFFF_u32;
        for &b in &doc_bytes {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    };
    let manifest_bytes = serde_json::to_vec(&json!({
        "format": "curvebook-archive",
        "schema_version": CURRENT_SCHEMA_VERSION,
        "kind": "Project",
        "title": "Cyclic",
        "document_crc32": crc,
        "sheets": []
    }))
    .unwrap();
    let mut zw = ZipWriter::new();
    zw.add_file("manifest.json", manifest_bytes).unwrap();
    zw.add_file("document.json", doc_bytes).unwrap();
    let cyclic_b64 = encode_base64(&zw.finish().unwrap());

    let mut clean_session = Session::from_document(ProjectDocument::new("Clean").unwrap());
    let clean_before = clean_session.document().clone();
    let cyc_err = clean_session.execute("project.merge", json!({ "bytes_base64": cyclic_b64 })).unwrap_err();
    assert_eq!(cyc_err.code, ErrorCode::CycleDetected);
    assert_eq!(clean_session.document(), &clean_before);
}

fn assert_clear_origin_commands(session: &mut Session, alpha1_id: &SheetId, alpha2_id: &SheetId, beta_id: &SheetId, gamma_id: &SheetId) {
    let single = session.execute("sheet.clearOrigin", json!({ "sheet_id": alpha1_id.as_str() })).unwrap();
    assert!(single.mutated);
    assert_eq!(single.payload["cleared_count"], json!(1));
    assert!(session.document().data_sheet(alpha1_id).unwrap().origin.is_none());
    assert!(session.document().data_sheet(alpha2_id).unwrap().origin.is_some());

    let noop = session.execute("sheet.clearOrigin", json!({ "sheet_id": alpha1_id.as_str() })).unwrap();
    assert!(!noop.mutated);
    assert_eq!(noop.payload["cleared_count"], json!(0));

    assert!(session.undo().unwrap());
    assert!(session.document().data_sheet(alpha1_id).unwrap().origin.is_some());

    let all_src = session.execute("sheet.clearOrigin", json!({ "sheet_id": alpha1_id.as_str(), "all_from_same_source": true })).unwrap();
    assert!(all_src.mutated);
    assert_eq!(all_src.payload["cleared_count"], json!(2));
    assert!(session.document().data_sheet(alpha1_id).unwrap().origin.is_none());
    assert!(session.document().data_sheet(alpha2_id).unwrap().origin.is_none());
    assert!(session.document().data_sheet(beta_id).unwrap().origin.is_some());
    assert!(session.document().data_sheet(gamma_id).unwrap().origin.is_some());
    assert!(session.undo().unwrap());
    assert!(session.document().data_sheet(alpha1_id).unwrap().origin.is_some());
    assert!(session.document().data_sheet(alpha2_id).unwrap().origin.is_some());

    let by_label = session.execute("sheet.clearOrigin", json!({ "source_label": "bundle_beta.prism" })).unwrap();
    assert!(by_label.mutated);
    assert_eq!(by_label.payload["cleared_count"], json!(1));
    assert!(session.document().data_sheet(beta_id).unwrap().origin.is_none());

    assert_eq!(session.execute("sheet.clearOrigin", json!({})).unwrap_err().code, ErrorCode::BadInput);
    assert_eq!(
        session.execute("sheet.clearOrigin", json!({ "sheet_id": alpha1_id.as_str(), "source_label": "plate_alpha.pzfx" })).unwrap_err().code,
        ErrorCode::BadInput
    );
    assert_eq!(session.execute("sheet.clearOrigin", json!({ "sheet_id": "missing-sheet" })).unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn sheet_origin_set_on_all_merge_paths_absent_on_replace_cleared_by_command_and_template() {
    let dir = TempDir::try_new("cb-origin-lifecycle").unwrap();
    let sub = dir.path().join("private_user_dir");
    fs::create_dir_all(&sub).unwrap();

    let pzfx_path = sub.join("plate_alpha.pzfx");
    fs::write(
        &pzfx_path,
        r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile><Table ID="T1" TableType="OneWay"><Title>Alpha</Title><YColumn><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn></Table><Table ID="T2" TableType="OneWay"><Title>Alpha2</Title><YColumn><Title>B</Title><Subcolumn><d>3</d><d>4</d></Subcolumn></YColumn></Table></PrismFile>"#,
    )
    .unwrap();

    let prism_path = sub.join("bundle_beta.prism");
    let mut prism_zip = ZipWriter::new();
    prism_zip.add_file("data/beta.csv", b"G1,G2\n1,2\n3,4\n".to_vec()).unwrap();
    fs::write(&prism_path, prism_zip.finish().unwrap()).unwrap();

    let xlsx_path = sub.join("book_gamma.xlsx");
    let mut xlsx_zip = ZipWriter::new();
    xlsx_zip
        .add_file(
            "xl/workbook.xml",
            br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Gamma" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_vec(),
        )
        .unwrap();
    xlsx_zip
        .add_file(
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.to_vec(),
        )
        .unwrap();
    xlsx_zip
        .add_file(
            "xl/worksheets/sheet1.xml",
            br#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>X</t></is></c><c r="B1" t="inlineStr"><is><t>Y</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>9</v></c></row></sheetData></worksheet>"#.to_vec(),
        )
        .unwrap();
    fs::write(&xlsx_path, xlsx_zip.finish().unwrap()).unwrap();

    let mut replace_sess = Session::new();
    replace_sess.execute("table.importPzfx", json!({ "path": pzfx_path.to_string_lossy() })).unwrap();
    assert!(replace_sess.document().data_sheets.iter().all(|s| s.origin.is_none()));
    replace_sess.execute("table.importPrism", json!({ "path": prism_path.to_string_lossy() })).unwrap();
    assert!(replace_sess.document().data_sheets.iter().all(|s| s.origin.is_none()));
    replace_sess.execute("table.importXlsx", json!({ "path": xlsx_path.to_string_lossy() })).unwrap();
    assert!(replace_sess.document().data_sheets.iter().all(|s| s.origin.is_none()));

    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "base", "title": "Base", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
    session.execute("table.importPzfx", json!({ "path": pzfx_path.to_string_lossy(), "merge": true, "merged_at": "unix:100" })).unwrap();
    session.execute("table.importPrism", json!({ "path": prism_path.to_string_lossy(), "merge": true, "merged_at": "unix:200" })).unwrap();
    session.execute("table.importXlsx", json!({ "path": xlsx_path.to_string_lossy(), "merge": true, "merged_at": "unix:300" })).unwrap();

    assert_eq!(session.document().data_sheets[0].origin, None);
    let alpha1_id = session.document().data_sheets[1].id.clone();
    let alpha2_id = session.document().data_sheets[2].id.clone();
    let beta_id = session.document().data_sheets[3].id.clone();
    let gamma_id = session.document().data_sheets[4].id.clone();
    assert_eq!(session.document().data_sheet(&alpha1_id).unwrap().origin, Some(SheetOrigin::new("plate_alpha.pzfx", "pzfx", "unix:100").unwrap()));
    assert_eq!(session.document().data_sheet(&alpha2_id).unwrap().origin, Some(SheetOrigin::new("plate_alpha.pzfx", "pzfx", "unix:100").unwrap()));
    let archive_format_id = curvebook_format::registry::FormatRegistry::default_registry().importer_by_format("prism").unwrap().descriptor().id;
    assert!(!archive_format_id.starts_with('.'));
    assert_eq!(
        session.document().data_sheet(&beta_id).unwrap().origin,
        Some(SheetOrigin::new("bundle_beta.prism", archive_format_id, "unix:200").unwrap())
    );
    assert_eq!(session.document().data_sheet(&gamma_id).unwrap().origin, Some(SheetOrigin::new("book_gamma.xlsx", "xlsx", "unix:300").unwrap()));

    let stripped = strip_project_data_for_template(session.document()).unwrap();
    assert!(stripped.data_sheets.iter().all(|s| s.origin.is_none()));
    assert!(stripped.info_sheets.iter().all(|s| s.origin.is_none()));
    assert!(stripped.result_sheets.iter().all(|s| s.origin.is_none()));
    assert!(stripped.graph_sheets.iter().all(|s| s.origin.is_none()));
    assert!(stripped.layout_sheets.iter().all(|s| s.origin.is_none()));

    assert_clear_origin_commands(&mut session, &alpha1_id, &alpha2_id, &beta_id, &gamma_id);
}

#[test]
fn w3a_checkpoint_restore_and_merge_isolation_and_truncation() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, ConstantValue, InfoConstant, LayoutItem, LayoutSpec, RectPt};

    // 1. DE-2 + DE-12 + W6-5: checkpoint validation, id limit <= 256, and restoreCheckpoint clearing dangling IDs.
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "Column", "cols": 1, "rows": 2 })).unwrap();
    let long_id_err = s.execute("project.createCheckpoint", json!({ "name": "TooLongId", "id": "x".repeat(257) })).unwrap_err();
    assert_eq!(long_id_err.code, curvebook_doc::ErrorCode::BadInput);
    s.execute("project.createCheckpoint", json!({ "name": "GoodCP", "id": "cp-ok" })).unwrap();
    // Inject dangling active_sheet_id inside checkpoint snapshot and verify restore clears it with warning.
    let mut corrupted = s.document().clone();
    corrupted.checkpoints.clear();
    corrupted.active_sheet_id = Some(SheetId::new("missing-sheet"));
    let mut host_doc = s.document().clone();
    host_doc.checkpoints[0].snapshot_json = serde_json::to_string(&corrupted).unwrap();
    let mut s2 = Session::from_document(host_doc);
    let restored = s2.execute("project.restoreCheckpoint", json!({ "id": "cp-ok" })).unwrap();
    assert_eq!(s2.document().active_sheet_id, None);
    assert!(restored.warnings.iter().any(|w| w.contains("missing-sheet")));

    // 2. DE-7 + W1-2 + W1-4: 256-byte collision-free merge ID truncation, dangling host collision isolation,
    // and unscoped Info hook pinning on layouts.
    let mut host = Session::new();
    let max_id = "h".repeat(256);
    host.execute(
        "sheet.createData",
        json!({ "sheet_id": max_id, "title": "HostMax", "kind": "Column", "cols": 1, "rows": 2, "auto_info": true, "info_sheet_id": "shared-res" }),
    )
    .unwrap();
    host.execute("info.setConstant", json!({ "sheet_id": "shared-res", "name": "Dose", "value": 999.0 })).unwrap();

    let mut imp = ProjectDocument::new("Imported").unwrap();
    let mut imp_info = curvebook_doc::InfoSheet::new_preseeded("imp-info", "Imp Info").unwrap();
    imp_info.constants.push(InfoConstant::new("Dose", ConstantValue::Number(7.5), None).unwrap());
    imp.add_info_sheet(imp_info).unwrap();
    imp.add_data_sheet(
        DataSheet::new(
            max_id.clone(),
            "ImpMax",
            curvebook_doc::TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap()),
        )
        .unwrap(),
    )
    .unwrap();
    let mut imp_layout = curvebook_doc::LayoutSheet::new("imp-lay", "Imp Layout", LayoutSpec::default()).unwrap();
    imp_layout.spec.items.push(LayoutItem::TextCallout {
        id: String::from("tc"),
        markdown: String::from("{{info:Dose}}"),
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 20.0),
        font_size_pt: 10.0,
    });
    imp.add_layout_sheet(imp_layout).unwrap();
    // Dangling reference to `shared-res` (exists on host, absent from imp): must NOT bind to host's `shared-res`.
    let mut gspec = curvebook_doc::GraphSpec::default_for_data_sheet(&imp.data_sheets[0]);
    gspec.title = String::from("Ref {{info:shared-res:Dose}}");
    imp.add_graph_sheet(curvebook_doc::GraphSheet {
        id: SheetId::new("imp-g"),
        title: String::from("G"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();

    let imp_bytes = save_project_bytes(&imp).unwrap();
    let imp_b64 = curvebook_platform::base64::encode(&imp_bytes);
    let merge_res = host.execute("project.merge", json!({ "bytes_base64": imp_b64 })).unwrap();
    assert!(host.document().data_sheets.iter().any(|ds| ds.id.as_str() != max_id && ds.id.as_str().len() <= 256));
    assert!(merge_res.warnings.iter().any(|w| w.contains("shared-res")), "expected warning isolating dangling collision: {:?}", merge_res.warnings);
    let merged_graph = host.document().graph_sheet(&SheetId::new("imp-g")).unwrap();
    assert!(!merged_graph.spec.title.contains("{{info:shared-res:Dose}}"), "dangling host ref must be isolated");
    let merged_layout = host.document().layout_sheet(&SheetId::new("imp-lay")).unwrap();
    assert_eq!(
        merged_layout.spec.items[0],
        LayoutItem::TextCallout {
            id: String::from("tc"),
            markdown: String::from("{{info:imp-info:Dose}}"),
            bounds_pt: RectPt::new(10.0, 10.0, 100.0, 20.0),
            font_size_pt: 10.0,
        }
    );
}

mod merge_id_collision_remapping {
    use crate::common::{cleanroom_pzfx_xml, ok_cmd as ok, rs, run_cmds, xy_sheet};
    use crate::prelude::*;
    use curvebook_engine::dag;

    fn make_linear_xy(id: &str, title: &str, slope: f64, intercept: f64) -> DataSheet {
        let ys: Vec<f64> = (1..=5).map(|i| slope * (i as f64) + intercept).collect();
        xy_sheet(id, title, "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("10.0", &ys)])
    }

    fn build_colliding_source_archive_b64() -> String {
        let mut src_doc = ProjectDocument::new("Imported Study").unwrap();
        let mut src_info = InfoSheet::new_preseeded("info-1", "Imported Info").unwrap();
        src_info.set_constant("Dose", ConstantValue::Number(25.0), Some(String::from("uM"))).unwrap();
        src_info.set_constant("Top", ConstantValue::Number(100.0), None).unwrap();
        src_info.linked_data_sheets.push(SheetId::new("data-1"));
        src_doc.add_info_sheet(src_info).unwrap();

        let mut src_d1 = make_linear_xy("data-1", "Imported Data 1", 3.0, 2.0);
        src_d1.info_sheet_id = Some(SheetId::new("info-1"));
        src_doc.add_data_sheet(src_d1).unwrap();
        src_doc.add_data_sheet(make_linear_xy("data-2", "Imported Data 2", 0.0, 0.0)).unwrap();

        let mut src_sess = Session::from_document(src_doc);
        run_cmds(
            &mut src_sess,
            &[
                ("table.pasteLink", json!({ "source_sheet_id": "data-1", "target_sheet_id": "data-2" })),
                ("analysis.add", json!({ "sheet_id": "res-1", "source_sheet_id": "data-1", "kind": "linear_regression" })),
            ],
        );
        let mut src_doc = src_sess.document().clone();

        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.parameter_rules = vec![
            hook_rule("Top", HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("info-1")), constant_name: String::from("Top") }),
            hook_rule(
                "Slope",
                HookSource::ResultScalar { result_sheet_id: SheetId::new("res-1"), parameter_key: String::from("Slope"), data_set_index: Some(0) },
            ),
        ];
        src_doc
            .add_result_sheet(
                ResultSheet::new(AnalysisSpec::new("res-2", "data-1", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap()).unwrap(),
            )
            .unwrap();

        let mut src_graph = GraphSheet::new_uninitialized_for_data("graph-1", &src_doc.data_sheets[0]).unwrap();
        src_graph.spec.title = String::from("Imported Graph");
        src_graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("res-1"),
            sample_segments: 256,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: false,
        });
        src_graph.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res-2"),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::FlatLine,
            label_mode: BracketLabelMode::SummaryStars,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 10.0,
            bracket_step_pt: Some(12.0),
        });
        src_graph.spec.annotations.push(GraphAnnotation::TextBox {
            bounds_pt: RectPt::new(10.0, 10.0, 100.0, 30.0),
            markdown: String::from("Slope={{result:res-1:Slope}} Dose={{info:info-1:Dose}}"),
            bordered: false,
        });
        src_doc.add_graph_sheet(src_graph).unwrap();

        let src_layout = LayoutSpec {
            items: vec![
                LayoutItem::LiveGraph {
                    id: String::from("lg-1"),
                    graph_sheet_id: SheetId::new("graph-1"),
                    bounds_pt: RectPt::new(0.0, 0.0, 200.0, 150.0),
                    scale_percent: 100.0,
                    badge_override: None,
                },
                LayoutItem::LiveTable {
                    id: String::from("lt-1"),
                    source_sheet_id: SheetId::new("res-1"),
                    tab_id: None,
                    bounds_pt: RectPt::new(210.0, 0.0, 200.0, 150.0),
                    selected_rows: None,
                    selected_cols: None,
                    style: Default::default(),
                },
                LayoutItem::TextCallout {
                    id: String::from("tc-1"),
                    markdown: String::from("Top={{info:info-1:Top}} Slp={{result:res-1:0:Slope}}"),
                    bounds_pt: RectPt::new(0.0, 160.0, 200.0, 40.0),
                    font_size_pt: 10.0,
                },
            ],
            ..Default::default()
        };
        src_doc.add_layout_sheet(LayoutSheet::new("layout-1", "Imported Layout", src_layout).unwrap()).unwrap();
        ok(&mut Session::from_document(src_doc), "project.save", json!({})).payload.get("bytes_base64").and_then(Value::as_str).unwrap().to_owned()
    }

    #[test]
    fn r1_s07_14_pzfx_double_merge_allocates_unique_ids() {
        let mut dest_doc = ProjectDocument::new("Dest PZFX").unwrap();
        let mut dest_ds = make_linear_xy("data-1", "Dest Table One", 1.0, 0.0);
        dest_ds.info_sheet_id = Some(SheetId::new("info-1"));
        dest_doc.add_data_sheet(dest_ds).unwrap();
        dest_doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Dest Info One").unwrap()).unwrap();
        let mut s = Session::from_document(dest_doc);

        ok(&mut s, "table.importPzfx", json!({ "xml": cleanroom_pzfx_xml(), "merge": true }));
        ok(&mut s, "table.importPzfx", json!({ "xml": cleanroom_pzfx_xml(), "merge": true }));
        let doc = s.document();
        assert_eq!((doc.data_sheets.len(), doc.info_sheets.len()), (3, 3));
        assert_eq!(
            (doc.data_sheet(&SheetId::new("data-1")).unwrap().title.as_str(), doc.info_sheet(&SheetId::new("info-1")).unwrap().title.as_str()),
            ("Dest Table One", "Dest Info One")
        );
        assert!(curvebook_format::save_project_bytes(doc).is_ok());
    }

    #[test]
    fn r1_s07_14_prism_merge_remaps_colliding_ids_and_all_refs() {
        let src_b64 = build_colliding_source_archive_b64();
        let mut dest_doc = ProjectDocument::new("Dest Study").unwrap();
        dest_doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Dest Info").unwrap()).unwrap();
        dest_doc.add_data_sheet(make_linear_xy("data-1", "Dest Data 1", 9.0, 0.0)).unwrap();
        dest_doc.add_data_sheet(make_linear_xy("data-2", "Dest Data 2", 8.0, 0.0)).unwrap();
        for (rid, src) in [("res-1", "data-1"), ("res-2", "data-2")] {
            dest_doc
                .add_result_sheet(
                    ResultSheet::new(AnalysisSpec::new(rid, src, AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap()).unwrap(),
                )
                .unwrap();
        }
        let mut dest_graph = GraphSheet::new_uninitialized_for_data("graph-1", &dest_doc.data_sheets[0]).unwrap();
        dest_graph.spec.title = String::from("Dest Graph");
        dest_doc.add_graph_sheet(dest_graph).unwrap();
        dest_doc.add_layout_sheet(LayoutSheet::new("layout-1", "Dest Layout", LayoutSpec::default()).unwrap()).unwrap();

        let mut dest_sess = Session::from_document(dest_doc);
        ok(&mut dest_sess, "table.importPrism", json!({ "bytes_base64": src_b64, "merge": true }));
        let merged = dest_sess.document();

        assert_eq!(
            (
                merged.info_sheet(&SheetId::new("info-1")).unwrap().title.as_str(),
                merged.data_sheet(&SheetId::new("data-1")).unwrap().title.as_str(),
                merged.data_sheet(&SheetId::new("data-2")).unwrap().title.as_str(),
                merged.graph_sheet(&SheetId::new("graph-1")).unwrap().spec.title.as_str(),
                merged.layout_sheet(&SheetId::new("layout-1")).unwrap().title.as_str()
            ),
            ("Dest Info", "Dest Data 1", "Dest Data 2", "Dest Graph", "Dest Layout")
        );

        assert_eq!(merged.info_sheet(&SheetId::new("info-1-2")).unwrap().linked_data_sheets, vec![SheetId::new("data-1-2")]);
        assert_eq!(merged.data_sheet(&SheetId::new("data-1-2")).unwrap().info_sheet_id, Some(SheetId::new("info-1-2")));
        assert_eq!(
            merged.data_sheet(&SheetId::new("data-2-2")).unwrap().linked_regions[0].spec.source.upstream_sheet_id(),
            Some(&SheetId::new("data-1-2"))
        );
        let imp_r1 = merged.result_sheet(&SheetId::new("res-1-2")).unwrap();
        assert_eq!((imp_r1.analysis.id.as_str(), imp_r1.analysis.source_sheet_id.as_ref().map(SheetId::as_str)), ("res-1-2", Some("data-1-2")));
        let imp_r2 = merged.result_sheet(&SheetId::new("res-2-2")).unwrap();
        let hooks = imp_r2.analysis.kind.hooked_sources();
        assert_eq!(imp_r2.analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("data-1-2"));
        assert!(hooks.iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: Some(id), .. } if id.as_str() == "info-1-2")));
        assert!(hooks.iter().any(|h| matches!(h, HookSource::ResultScalar { result_sheet_id, .. } if result_sheet_id.as_str() == "res-1-2")));

        let imp_g1 = merged.graph_sheet(&SheetId::new("graph-1-2")).unwrap();
        assert_eq!(
            (
                imp_g1.spec.primary_source_sheet_id.as_str(),
                imp_g1.spec.series[0].source_sheet_id.as_str(),
                imp_g1.spec.series[0].regression_overlay.as_ref().unwrap().result_sheet_id.as_str(),
                imp_g1.spec.comparisons[0].result_sheet_id.as_str()
            ),
            ("data-1-2", "data-1-2", "res-1-2", "res-2-2")
        );
        assert!(
            matches!(&imp_g1.spec.annotations[0], GraphAnnotation::TextBox { markdown, .. } if markdown.contains("{{result:res-1-2:Slope}}") && markdown.contains("{{info:info-1-2:Dose}}"))
        );

        let items = &merged.layout_sheet(&SheetId::new("layout-1-2")).unwrap().spec.items;
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[0], LayoutItem::LiveGraph { graph_sheet_id, .. } if graph_sheet_id.as_str() == "graph-1-2"));
        assert!(matches!(&items[1], LayoutItem::LiveTable { source_sheet_id, .. } if source_sheet_id.as_str() == "res-1-2"));
        assert!(
            matches!(&items[2], LayoutItem::TextCallout { markdown, .. } if markdown.contains("{{info:info-1-2:Top}}") && markdown.contains("{{result:res-1-2:0:Slope}}"))
        );

        assert!(dag::topological_order(merged).is_ok() && curvebook_format::save_project_bytes(merged).is_ok());
        ok(&mut dest_sess, "project.recalculate", json!({}));
        assert_eq!(rs(&dest_sess, "res-1-2").status, ResultStatus::UpToDate);
    }
}

#[test]
fn project_merge_keeps_unresolved_metadata_references_missing() {
    use curvebook_chart::scales::resolve_template_hooks;
    use curvebook_doc::ConstantValue;

    let make_info_with_dose = |id: &str, dose: f64| {
        let mut info = InfoSheet::new_preseeded(id, format!("Info {id}")).unwrap();
        info.set_constant("Dose", ConstantValue::Number(dose), None).unwrap();
        info
    };
    let make_xy_and_graph = |ds_id: &str, g_id: &str, title: &str| {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
        xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
        xy.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)]].into();
        let ds = DataSheet::new(ds_id, ds_id, TableArchetype::Xy(xy)).unwrap();
        let mut gspec = GraphSpec::default_for_data_sheet(&ds);
        gspec.title = title.to_owned();
        let gs = GraphSheet {
            id: SheetId::new(g_id),
            title: g_id.to_owned(),
            initialized: true,
            spec: gspec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        (ds, gs)
    };

    // Case 1a: Host graph has unresolved `{{info:source-2:Dose}}`, imported carries concrete `source-2`.
    let mut host_a = ProjectDocument::new("Host A").unwrap();
    let (hds_a, hgs_a) = make_xy_and_graph("host-data", "g-host", "Missing {{info:source-2:Dose}}");
    host_a.add_data_sheet(hds_a).unwrap();
    host_a.add_graph_sheet(hgs_a).unwrap();

    let mut imp_a = ProjectDocument::new("Imp A").unwrap();
    imp_a.add_info_sheet(make_info_with_dose("source-2", 42.0)).unwrap();
    let (ids_a, igs_a) = make_xy_and_graph("imp-data", "g-imp", "Valid {{info:source-2:Dose}}");
    imp_a.add_data_sheet(ids_a).unwrap();
    imp_a.add_graph_sheet(igs_a).unwrap();

    let mut sess_a = Session::from_document(host_a);
    let imp_a_b64 = encode_base64(&save_project_bytes(&imp_a).unwrap());
    sess_a.execute("project.merge", json!({ "bytes_base64": imp_a_b64 })).unwrap();
    let doc_a = sess_a.document();
    assert!(doc_a.info_sheet(&SheetId::new("source-2")).is_none(), "imported source-2 must be renumbered away from missing host ref");
    let g_host_a = doc_a.graph_sheet(&SheetId::new("g-host")).unwrap();
    assert_eq!(g_host_a.spec.title, "Missing {{info:source-2:Dose}}");
    assert_eq!(resolve_template_hooks(&g_host_a.spec.title, doc_a, None), "Missing {{info:source-2:Dose}}");
    let g_imp_a = doc_a.graph_sheet(&SheetId::new("g-imp")).unwrap();
    assert_eq!(resolve_template_hooks(&g_imp_a.spec.title, doc_a, None), "Valid 42");

    // Case 1b: Host has `source` + unresolved `{{info:source-2:Dose}}`; imported has colliding `source`.
    let mut host_b = ProjectDocument::new("Host B").unwrap();
    host_b.add_info_sheet(make_info_with_dose("source", 99.0)).unwrap();
    let (hds_b, hgs_b) = make_xy_and_graph("host-data", "g-host", "Missing {{info:source-2:Dose}}");
    host_b.add_data_sheet(hds_b).unwrap();
    host_b.add_graph_sheet(hgs_b).unwrap();

    let mut imp_b = ProjectDocument::new("Imp B").unwrap();
    imp_b.add_info_sheet(make_info_with_dose("source", 77.0)).unwrap();
    let (ids_b, igs_b) = make_xy_and_graph("imp-data", "g-imp", "Imp {{info:source:Dose}}");
    imp_b.add_data_sheet(ids_b).unwrap();
    imp_b.add_graph_sheet(igs_b).unwrap();

    let mut sess_b = Session::from_document(host_b);
    let imp_b_b64 = encode_base64(&save_project_bytes(&imp_b).unwrap());
    sess_b.execute("project.merge", json!({ "bytes_base64": imp_b_b64 })).unwrap();
    let doc_b = sess_b.document();
    assert!(doc_b.info_sheet(&SheetId::new("source-2")).is_none(), "colliding source must skip unresolved source-2");
    assert!(doc_b.info_sheet(&SheetId::new("source-3")).is_some());
    let g_host_b = doc_b.graph_sheet(&SheetId::new("g-host")).unwrap();
    assert_eq!(resolve_template_hooks(&g_host_b.spec.title, doc_b, None), "Missing {{info:source-2:Dose}}");

    // Case 2: Imported graph has unresolved `{{info:source-2:Dose}}`, colliding `source` must skip `source-2`.
    let mut host_c = ProjectDocument::new("Host C").unwrap();
    host_c.add_info_sheet(make_info_with_dose("source", 11.0)).unwrap();

    let mut imp_c = ProjectDocument::new("Imp C").unwrap();
    imp_c.add_info_sheet(make_info_with_dose("source", 22.0)).unwrap();
    let (ids_c, igs_c) = make_xy_and_graph("imp-data", "g-imp", "Missing {{info:source-2:Dose}}");
    imp_c.add_data_sheet(ids_c).unwrap();
    imp_c.add_graph_sheet(igs_c).unwrap();

    let mut sess_c = Session::from_document(host_c);
    let imp_c_b64 = encode_base64(&save_project_bytes(&imp_c).unwrap());
    sess_c.execute("project.merge", json!({ "bytes_base64": imp_c_b64 })).unwrap();
    let doc_c = sess_c.document();
    assert!(doc_c.info_sheet(&SheetId::new("source-2")).is_none(), "colliding source must skip unresolved imported source-2");
    let g_imp_c = doc_c.graph_sheet(&SheetId::new("g-imp")).unwrap();
    assert_eq!(resolve_template_hooks(&g_imp_c.spec.title, doc_c, None), "Missing {{info:source-2:Dose}}");

    // Case 3a (CB-052): Host graph has bare `{{info:Dose}}` and NO InfoSheet; imported brings an InfoSheet.
    let mut host_d = ProjectDocument::new("Host D").unwrap();
    let (hds_d, mut hgs_d) = make_xy_and_graph("host-data", "g-host", "Unresolved {{info:Dose}}");
    hgs_d.spec.x_axis.title = String::from("X {{info:Dose}}");
    host_d.add_data_sheet(hds_d).unwrap();
    host_d.add_graph_sheet(hgs_d).unwrap();
    assert_eq!(resolve_template_hooks(&host_d.graph_sheets[0].spec.title, &host_d, None), "Unresolved {{info:Dose}}");

    let mut imp_d = ProjectDocument::new("Imp D").unwrap();
    imp_d.add_info_sheet(make_info_with_dose("imp-info", 125.0)).unwrap();
    let (ids_d, igs_d) = make_xy_and_graph("imp-data", "g-imp", "Imp {{info:Dose}}");
    imp_d.add_data_sheet(ids_d).unwrap();
    imp_d.add_graph_sheet(igs_d).unwrap();

    let mut sess_d = Session::from_document(host_d);
    let imp_d_b64 = encode_base64(&save_project_bytes(&imp_d).unwrap());
    sess_d.execute("project.merge", json!({ "bytes_base64": imp_d_b64 })).unwrap();
    let doc_d = sess_d.document();
    let g_host_d = doc_d.graph_sheet(&SheetId::new("g-host")).unwrap();
    let resolved_host_d = resolve_template_hooks(&g_host_d.spec.title, doc_d, Some(&g_host_d.spec.primary_source_sheet_id));
    assert!(!resolved_host_d.contains("125"), "host bare hook must stay unresolved, got: {resolved_host_d}");
    assert!(resolved_host_d.starts_with("Unresolved {{info:") && resolved_host_d.ends_with(":Dose}}"), "got: {resolved_host_d}");
    let resolved_x_d = resolve_template_hooks(&g_host_d.spec.x_axis.title, doc_d, Some(&g_host_d.spec.primary_source_sheet_id));
    assert!(!resolved_x_d.contains("125"), "host axis bare hook must stay unresolved, got: {resolved_x_d}");
    let g_imp_d = doc_d.graph_sheet(&SheetId::new("g-imp")).unwrap();
    assert_eq!(resolve_template_hooks(&g_imp_d.spec.title, doc_d, Some(&g_imp_d.spec.primary_source_sheet_id)), "Imp 125");

    // Case 3b (CB-052): Imported graph has bare `{{info:Dose}}` and NO InfoSheet; host has an InfoSheet.
    let mut host_e = ProjectDocument::new("Host E").unwrap();
    host_e.add_info_sheet(make_info_with_dose("host-info", 99.0)).unwrap();
    let (hds_e, hgs_e) = make_xy_and_graph("host-data", "g-host", "Host {{info:Dose}}");
    host_e.add_data_sheet(hds_e).unwrap();
    host_e.add_graph_sheet(hgs_e).unwrap();

    let mut imp_e = ProjectDocument::new("Imp E").unwrap();
    let (ids_e, mut igs_e) = make_xy_and_graph("imp-data", "g-imp", "Unresolved {{info:Dose}}");
    igs_e.spec.y_axis.title = String::from("Y {{info:Dose}}");
    imp_e.add_data_sheet(ids_e).unwrap();
    imp_e.add_graph_sheet(igs_e).unwrap();
    assert_eq!(resolve_template_hooks(&imp_e.graph_sheets[0].spec.title, &imp_e, None), "Unresolved {{info:Dose}}");

    let mut sess_e = Session::from_document(host_e);
    let imp_e_b64 = encode_base64(&save_project_bytes(&imp_e).unwrap());
    sess_e.execute("project.merge", json!({ "bytes_base64": imp_e_b64 })).unwrap();
    let doc_e = sess_e.document();
    let g_imp_e = doc_e.graph_sheet(&SheetId::new("g-imp")).unwrap();
    let resolved_imp_e = resolve_template_hooks(&g_imp_e.spec.title, doc_e, Some(&g_imp_e.spec.primary_source_sheet_id));
    assert!(!resolved_imp_e.contains("99"), "imported bare hook must stay unresolved, got: {resolved_imp_e}");
    assert!(resolved_imp_e.starts_with("Unresolved {{info:") && resolved_imp_e.ends_with(":Dose}}"), "got: {resolved_imp_e}");
    let resolved_y_e = resolve_template_hooks(&g_imp_e.spec.y_axis.title, doc_e, Some(&g_imp_e.spec.primary_source_sheet_id));
    assert!(!resolved_y_e.contains("99"), "imported axis bare hook must stay unresolved, got: {resolved_y_e}");
    let g_host_e = doc_e.graph_sheet(&SheetId::new("g-host")).unwrap();
    assert_eq!(resolve_template_hooks(&g_host_e.spec.title, doc_e, Some(&g_host_e.spec.primary_source_sheet_id)), "Host 99");
}

#[test]
fn merge_preserves_legacy_unverified_link_markers_across_save_and_refresh() {
    use curvebook_doc::{
        CellCoord, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InternalLinkKind, LegacyLinkRef, LinkSource, LinkedDataRegion,
        PlacementMode, SheetCellRange,
    };

    let build_legacy_doc = || -> ProjectDocument {
        let mut imp = ProjectDocument::new("Legacy Link Project").unwrap();
        let mut src_t = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
        src_t.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(11.0)]].into();
        let src_ds = DataSheet::new("src", "Source", TableArchetype::Column(src_t)).unwrap();

        let mut dst_t = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
        dst_t.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(11.0)], vec![Cell::number(999.0)]].into();
        let mut dst_ds = DataSheet::new("dst", "Dest", TableArchetype::Column(dst_t)).unwrap();
        dst_ds.linked_regions.push(LinkedDataRegion {
            id: String::from("lnk-legacy"),
            spec: ImportLinkSpec {
                source: LinkSource::InternalSheet {
                    sheet_id: SheetId::new("src"),
                    kind: InternalLinkKind::DataSheet,
                    range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
                    tab_id: None,
                },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec { anchor: CellCoord::new(0, 0, 0), mode: PlacementMode::Overwrite, ..ImportPlacementSpec::default() },
            },
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 0, 0)),
            owned_cells: None,
            provenance_summary: String::from("src"),
            source_digest: None,
            record_source_constants: false,
        });
        imp.add_data_sheet(src_ds).unwrap();
        imp.add_data_sheet(dst_ds).unwrap();
        imp.legacy_unverified_links.push(LegacyLinkRef { sheet_id: SheetId::new("dst"), region_id: String::from("lnk-legacy") });
        imp
    };

    // Case 1: Merge without ID collision, save/reopen, then recalculate.
    let imp_bytes = save_project_bytes(&build_legacy_doc()).unwrap();
    let imp_b64 = encode_base64(&imp_bytes);
    let mut sess_no_col = Session::from_document(ProjectDocument::new("Host Clean").unwrap());
    sess_no_col.execute("project.merge", json!({ "bytes_base64": imp_b64 })).unwrap();
    assert!(
        sess_no_col.document().legacy_unverified_links.iter().any(|l| l.sheet_id.as_str() == "dst" && l.region_id == "lnk-legacy"),
        "merge must carry legacy_unverified_links into host"
    );
    let reopened = curvebook_format::open_project_bytes(&save_project_bytes(sess_no_col.document()).unwrap()).unwrap();
    let mut sess_reopened = Session::from_document(reopened);
    sess_reopened.execute("project.recalculate", json!({})).unwrap();
    let dst_cell = sess_reopened.document().data_sheet(&SheetId::new("dst")).unwrap().cell(CellCoord::new(2, 0, 0)).unwrap();
    assert_eq!(dst_cell.active_number(), Some(999.0), "manually entered 999 must survive refresh after merge + save/reopen");

    // Case 2: Merge WITH destination ID collision (`dst` -> `dst-2`), save/reopen, then recalculate.
    let mut host_col = ProjectDocument::new("Host Collide").unwrap();
    let host_dst =
        DataSheet::new("dst", "Host Dst", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap())).unwrap();
    host_col.add_data_sheet(host_dst).unwrap();
    let mut sess_col = Session::from_document(host_col);
    sess_col.execute("project.merge", json!({ "bytes_base64": imp_b64 })).unwrap();
    assert!(
        sess_col.document().legacy_unverified_links.iter().any(|l| l.sheet_id.as_str() == "dst-2" && l.region_id == "lnk-legacy"),
        "merge must carry remapped legacy_unverified_links for dst-2"
    );
    let reopened_col = curvebook_format::open_project_bytes(&save_project_bytes(sess_col.document()).unwrap()).unwrap();
    let mut sess_col_reopened = Session::from_document(reopened_col);
    sess_col_reopened.execute("project.recalculate", json!({})).unwrap();
    let dst2_cell = sess_col_reopened.document().data_sheet(&SheetId::new("dst-2")).unwrap().cell(CellCoord::new(2, 0, 0)).unwrap();
    assert_eq!(dst2_cell.active_number(), Some(999.0), "manually entered 999 on collided dst-2 must survive refresh");
}

#[test]
fn non_merge_table_imports_clear_file_path_and_authorized_external_links() {
    use curvebook_format::ZipWriter;
    use std::path::PathBuf;

    let mut base_doc = ProjectDocument::new("Imported Source").unwrap();
    let ds = DataSheet::new("d1", "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    base_doc.add_data_sheet(ds).unwrap();

    let pzfx_xml = curvebook_format::export_pzfx_bytes(&base_doc).unwrap().bytes;
    let pzfx_str = String::from_utf8(pzfx_xml).unwrap();
    let prism_bytes = curvebook_format::export_prism_bytes(&base_doc).unwrap().bytes;

    let ws_xml = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c t="inlineStr"><is><t>A</t></is></c></row><row r="2"><c><v>1</v></c></row></sheetData></worksheet>"#;
    let mut xlsx_zip = ZipWriter::new();
    xlsx_zip
        .add_file(
            "xl/workbook.xml",
            br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_vec(),
        )
        .unwrap();
    xlsx_zip
        .add_file(
            "xl/_rels/workbook.xml.rels",
            br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.to_vec(),
        )
        .unwrap();
    xlsx_zip.add_file("xl/worksheets/sheet1.xml", ws_xml.as_bytes().to_vec()).unwrap();
    let xlsx_bytes = xlsx_zip.finish().unwrap();

    for (cmd, params) in [
        ("table.importPzfx", json!({ "xml": pzfx_str, "merge": false })),
        ("table.importPrism", json!({ "bytes": prism_bytes, "merge": false })),
        ("table.importXlsx", json!({ "bytes": xlsx_bytes, "merge": false })),
    ] {
        let mut session = Session::new();
        session.set_file_path(Some(PathBuf::from("/tmp/prior.curvebook")), false);
        let trusted = std::env::temp_dir().join(format!("cb-trusted-link-{}.csv", std::process::id()));
        std::fs::write(&trusted, b"1\n").unwrap();
        session.authorize_external_link_path(&trusted).unwrap();
        assert!(session.file_path().is_some());
        assert!(!session.authorized_external_link_paths().is_empty());

        session.execute(cmd, params).unwrap_or_else(|e| panic!("{cmd} failed: {e}"));
        assert!(session.file_path().is_none(), "{cmd} (`merge: false`) must clear session file_path");
        assert!(session.authorized_external_link_paths().is_empty(), "{cmd} (`merge: false`) must clear authorized external link paths");
        let _ = std::fs::remove_file(&trusted);
    }
}

#[test]
fn external_donor_clone_and_apply_pipeline_isolate_unmapped_host_collisions_and_copy_images() {
    use curvebook_doc::{
        GraphAnnotation, GraphSheet, GraphSpec, ImageMimeKind, LayoutItem, LayoutSheet, LayoutSpec, ProjectImageAsset, RectPt,
        content_addressed_asset_id,
    };

    let ws = TempWorkspace::new("external-donor-isolation-images");
    let donor_path = ws.workdir.join("donor.curvebook");

    // Minimal valid 1x1 PNG payload.
    let png_bytes: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63,
        0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
        0x82,
    ];
    let asset_id = content_addressed_asset_id(&png_bytes);
    let img_asset = ProjectImageAsset {
        asset_id: asset_id.clone(),
        media_type: ImageMimeKind::Png,
        pixel_size: (1, 1),
        bytes: png_bytes.into(),
    };

    // Build donor document containing `data-1`, `data-2`, an overlay graph referencing BOTH,
    // an embedded image on the graph, and a layout referencing both the graph and `data-2`.
    let mut donor = ProjectDocument::new("Donor").unwrap();
    donor.upsert_image_asset(img_asset).unwrap();
    let d1 = DataSheet::new("data-1", "Donor D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    let d2 = DataSheet::new("data-2", "Donor D2", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    let mut gspec = GraphSpec::default_for_data_sheet(&d1);
    let mut extra_series = gspec.series[0].clone();
    extra_series.source_sheet_id = SheetId::new("data-2");
    gspec.series.push(extra_series);
    gspec.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id: asset_id.clone(),
        bounds_pt: RectPt::new(10.0, 10.0, 40.0, 40.0),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        crop: Default::default(),
        border: None,
    });
    let mut gs = GraphSheet::new_uninitialized_for_data("graph-1", &d1).unwrap();
    gs.title = String::from("Overlay Graph");
    gs.spec = gspec;
    gs.initialized = true;
    donor.add_data_sheet(d1).unwrap();
    donor.add_data_sheet(d2).unwrap();
    donor.add_graph_sheet(gs).unwrap();

    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-g"),
        graph_sheet_id: SheetId::new("graph-1"),
        bounds_pt: RectPt::new(20.0, 20.0, 200.0, 150.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    lspec.items.push(LayoutItem::LiveTable {
        id: String::from("panel-t"),
        source_sheet_id: SheetId::new("data-2"),
        tab_id: None,
        bounds_pt: RectPt::new(240.0, 20.0, 200.0, 150.0),
        selected_rows: None,
        selected_cols: None,
        style: Default::default(),
    });
    lspec.items.push(LayoutItem::EmbeddedImage {
        id: String::from("panel-img"),
        asset_id: asset_id.clone(),
        bounds_pt: RectPt::new(20.0, 200.0, 80.0, 80.0),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        crop: Default::default(),
        border: None,
        badge_override: None,
    });
    donor.add_layout_sheet(LayoutSheet::new("layout-1", "Donor Layout", lspec).unwrap()).unwrap();

    let donor_bytes = save_project_bytes(&donor).unwrap();
    std::fs::write(&donor_path, donor_bytes).unwrap();

    // Host project also holds `data-1` and `data-2` (unrelated sheets!).
    let build_host = || {
        let mut host = ProjectDocument::new("Host").unwrap();
        let h1 = DataSheet::new("data-1", "Host D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
        let h2 = DataSheet::new("data-2", "Host D2", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
        host.add_data_sheet(h1).unwrap();
        host.add_data_sheet(h2).unwrap();
        Session::from_document(host)
    };

    // 1. `sheet.clonePipeline` from external donor must isolate `data-2`, warn, and copy image assets.
    let mut sess_clone = build_host();
    let clone_out = sess_clone
        .execute(
            "sheet.clonePipeline",
            json!({
                "sheet_id": "data-1",
                "donor_path": donor_path.display().to_string(),
                "clone_analyses": true,
                "clone_graphs": true,
                "clone_layouts": true,
            }),
        )
        .unwrap();
    assert!(
        clone_out.warnings.iter().any(|w| w.contains("data-2") && w.contains("isolated")),
        "clonePipeline must warn when isolating colliding external ref data-2; got {:?}",
        clone_out.warnings
    );
    let cloned_graph_id = SheetId::new(clone_out.payload["graph_sheet_ids"][0].as_str().unwrap());
    let cloned_data_id = SheetId::new(clone_out.payload["sheet_id"].as_str().unwrap());
    let cloned_graph = sess_clone.document().graph_sheet(&cloned_graph_id).unwrap();
    assert_eq!(cloned_graph.spec.series[0].source_sheet_id, cloned_data_id);
    assert_ne!(
        cloned_graph.spec.series[1].source_sheet_id.as_str(),
        "data-2",
        "cloned graph must NOT bind to host project's unrelated data-2"
    );
    assert!(cloned_graph.spec.series[1].source_sheet_id.as_str().starts_with("unlinked-data-2"));
    let cloned_layout_id = SheetId::new(clone_out.payload["layout_sheet_ids"][0].as_str().unwrap());
    let cloned_layout = sess_clone.document().layout_sheet(&cloned_layout_id).unwrap();
    let layout_table_src = cloned_layout
        .spec
        .items
        .iter()
        .find_map(|item| match item {
            LayoutItem::LiveTable { source_sheet_id, .. } => Some(source_sheet_id.as_str()),
            _ => None,
        })
        .unwrap();
    assert!(layout_table_src.starts_with("unlinked-data-2"));
    assert!(
        sess_clone.document().image_asset(&asset_id).is_some(),
        "clonePipeline from external donor must copy referenced embedded image asset"
    );

    // 2. `sheet.applyPipeline` from external donor onto host's `data-2` must map donor `data-1` -> host `data-2`
    // while simultaneously isolating donor's unmapped `data-2` -> `unlinked-data-2-*`, warn, and copy image assets.
    let mut sess_apply = build_host();
    let apply_out = sess_apply
        .execute(
            "sheet.applyPipeline",
            json!({
                "donor_sheet_id": "data-1",
                "donor_path": donor_path.display().to_string(),
                "sheet_id": "data-2",
                "apply_analyses": false,
                "apply_graphs": true,
                "apply_layouts": true,
            }),
        )
        .unwrap();
    assert!(
        apply_out.warnings.iter().any(|w| w.contains("data-2") && w.contains("isolated")),
        "applyPipeline must warn when isolating colliding external ref data-2; got {:?}",
        apply_out.warnings
    );
    let applied_graph_id = SheetId::new(apply_out.payload["graph_sheet_ids"][0].as_str().unwrap());
    let applied_graph = sess_apply.document().graph_sheet(&applied_graph_id).unwrap();
    assert_eq!(applied_graph.spec.series[0].source_sheet_id.as_str(), "data-2", "donor data-1 must bind to target data-2");
    assert!(
        applied_graph.spec.series[1].source_sheet_id.as_str().starts_with("unlinked-data-2"),
        "donor unmapped data-2 must be isolated, got {}",
        applied_graph.spec.series[1].source_sheet_id
    );
    assert!(
        sess_apply.document().image_asset(&asset_id).is_some(),
        "applyPipeline from external donor must copy referenced embedded image asset"
    );
}
