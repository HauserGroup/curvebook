//! `.prism` and mixed external archive hardening: XML limits, sheet ID sanitization &
//! remapping, and embedded image-asset bounds.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeMap;
use std::error::Error;

use crate::common::{
    RawZipEntry, build_raw_zip, build_zip_entries, callout_item, encode_rgba_png, live_graph_item, make_array_bomb_json, param_rule, pzfx_doc,
    result_sheet_with_kind, xy_sheet,
};
use curvebook_doc::{
    AnalysisKind, CURRENT_SCHEMA_VERSION, Cell, CellCoord, ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, DocError, FloatingNote,
    GraphAnnotation, GraphSheet, HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoConstant, InfoSheet, InternalLinkKind,
    LayoutItem, LayoutSheet, LayoutSpec, LinkSource, LinkedDataRegion, MAX_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSETS, MAX_TITLE_BYTES,
    NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec, ParameterScope, ProjectDocument, RectPt, SheetCellRange, SheetId, SourceCellId,
    SubcolumnMode, TableArchetype, TransformAnalysisSpec, content_addressed_asset_id,
};
use curvebook_format::{
    FormatError, ImportWarning, ImportWarningKind, MAX_EXTERNAL_INDEX_SHEET_ATTRS, MAX_EXTERNAL_INDEX_SHEET_REFS, MAX_IMPORT_WARNINGS, XmlLimits,
    import_prism_bytes, import_pzfx_str, ingest_image_asset, parse_xml, parse_xml_with_limits, validate_project_document,
};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

fn sheet<'a>(doc: &'a ProjectDocument, id: &str) -> &'a DataSheet {
    doc.data_sheet(&SheetId::new(id)).unwrap()
}

fn assert_warnings_present(warnings: &[ImportWarning], expected: &[(Option<ImportWarningKind>, Option<&str>, Option<&str>)]) {
    for &(kind, source_substr, msg_substr) in expected {
        assert!(
            warnings.iter().any(|w| {
                kind.is_none_or(|k| w.kind == k)
                    && source_substr.is_none_or(|s| w.source.contains(s))
                    && msg_substr.is_none_or(|m| w.message.contains(m))
            }),
            "missing warning ({kind:?}, src={source_substr:?}, msg={msg_substr:?}) in {warnings:?}"
        );
    }
}

#[test]
fn prism_hardens_nested_roots_case_variants_external_doc_json_sqlite_and_metadata_clamping() {
    let doc_json = format!(
        r#"{{"projectTitle":"{}","tables":{{"dose_resp":{{"name":"Dose Curve","tableType":"XY","yFormat":"SDN","csvPath":"./Data/Dose.CSV"}},"missing_ref":{{"title":"Ghost Sheet","kind":"Column","csv_path":"Data/DoesNotExist.CSV"}}}},"info":[{{"title":"Reagent Lot","constants":[{{"name":"{}","value":100,"units":"nM"}}],"notes_markdown":"Freshly prepared"}}],"equations":["Y = Bottom + (Top - Bottom)/(1 + 10^((LogEC50 - X)*HillSlope))"]}}"#,
        "T".repeat(MAX_TITLE_BYTES + 40),
        "K".repeat(MAX_TITLE_BYTES + 25),
    );
    let zip = build_zip_entries(&[
        ("ProjectRoot/Document.JSON", doc_json.as_bytes()),
        ("ProjectRoot/Data/Dose.CSV", "\u{FEFF}\"Row Title\n(Well)\",X,Y_mean,Y_sd,Y_n\n\"A1\",0.1,10,1,3\n\"B1\",1.0,50,2,3\n".as_bytes()),
        (
            "ProjectRoot/Tables/grp/meta.json",
            br#"{"title":"Grouped Sidecar","kind":"Grouped","subcolumn_mode":"plus-minus","replicates":0,"csv_path":"sub.csv"}"#,
        ),
        ("ProjectRoot/Tables/grp/sub.csv", b"Row Factor,G1-,G1+,G2-,G2+\nT0,5,5,8,8\n"),
        ("ProjectRoot/Analyses/fit1.json", br#"{"title":"Nonlinear Fit","model":"4PL"}"#),
        ("ProjectRoot/Graphs/curve_plot.json", br#"{"title":"Main Figure","axes":[]}"#),
        ("ProjectRoot/Scripts/export.json", br#"{"title":"Batch Export","code":"print(1)"}"#),
        ("ProjectRoot/db/store.sqlite", b"SQLite format 3\0mock_sqlite_payload"),
        ("ProjectRoot/misc/extra.json", br#"{"title":"Unknown Plugin Config","foo":true}"#),
    ]);

    let report = import_prism_bytes(&zip).unwrap();
    let doc = &report.document;
    assert_eq!(
        (doc.title.len(), doc.info_sheets.len(), doc.info_sheets[0].constants[0].name.len(), doc.data_sheets.len()),
        (MAX_TITLE_BYTES, 1, MAX_TITLE_BYTES, 2)
    );

    let dose = sheet(doc, "dose_resp");
    assert_eq!(dose.title, "Dose Curve");
    let TableArchetype::Xy(ref xy) = dose.archetype else { panic!("expected XY") };
    assert_eq!((xy.y_subcolumn_mode, &xy.row_titles), (SubcolumnMode::MeanSdN, &vec![String::from("A1"), String::from("B1")]));

    assert!(report.warnings.iter().filter(|w| w.kind == ImportWarningKind::TruncatedTitle).count() >= 2);
    assert_warnings_present(
        &report.warnings,
        &[
            (Some(ImportWarningKind::MissingMetadata), Some("Data/DoesNotExist.CSV"), None),
            (Some(ImportWarningKind::CoercedValue), None, None),
            (Some(ImportWarningKind::UnsupportedEquation), None, None),
            (Some(ImportWarningKind::UnsupportedAnalysis), Some("fit1.json"), None),
            (Some(ImportWarningKind::UnsupportedGraphOrLayout), Some("curve_plot.json"), None),
            (Some(ImportWarningKind::UnsupportedScript), Some("export.json"), None),
            (Some(ImportWarningKind::UnsupportedChunk), None, Some("SQLite")),
            (Some(ImportWarningKind::UnsupportedChunk), Some("extra.json"), None),
        ],
    );
}

#[test]
fn fa_sec04_01_prism_zip_rejects_excess_and_duplicate_image_stubs_before_cloning() -> TestResult {
    let png_bytes = encode_rgba_png(4, 4);
    let asset = ingest_image_asset(&png_bytes)?;
    let asset_path = format!("assets/{}.png", asset.asset_id);
    let base_doc = ProjectDocument::new("Embedded Image Stubs")?;
    let stub = json!({ "asset_id": asset.asset_id, "media_type": "Png", "pixel_size": [4, 4] });
    let zip_with = |stubs: Vec<Value>| {
        let mut v = serde_json::to_value(&base_doc).unwrap();
        v["image_assets"] = Value::Array(stubs);
        build_zip_entries(&[("document.json", &serde_json::to_vec(&v).unwrap()), (&asset_path, &png_bytes)])
    };

    for count in [10_000, MAX_PROJECT_IMAGE_ASSETS + 1] {
        assert!(
            matches!(import_prism_bytes(&zip_with(vec![stub.clone(); count])), Err(FormatError::Doc(DocError::TooManyImageAssets { count: c, max })) if c == count && max == MAX_PROJECT_IMAGE_ASSETS)
        );
    }
    assert!(
        matches!(import_prism_bytes(&zip_with(vec![stub.clone(), stub])), Err(FormatError::DuplicateEntry { ref path }) if path == &asset.asset_id)
    );

    let mut doc_ok = base_doc;
    doc_ok.upsert_image_asset(asset.clone())?;
    let mut ok_val = serde_json::to_value(&doc_ok)?;
    ok_val["image_assets"][0].as_object_mut().unwrap().remove("bytes");
    let imported = import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&ok_val)?), (&asset_path, &png_bytes)]))?.document;
    assert_eq!(
        (imported.image_assets.len(), imported.image_assets[0].asset_id.as_str(), imported.image_assets[0].bytes.as_slice()),
        (1, asset.asset_id.as_str(), png_bytes.as_slice())
    );
    Ok(())
}

#[test]
fn fa_sec04_01_prism_zip_rejects_oversized_corrupt_and_missing_image_assets_before_cloning() -> TestResult {
    let base_doc = ProjectDocument::new("Embedded Image Asset Bounds")?;

    let oversized = vec![0u8; MAX_IMAGE_ASSET_BYTES + 1];
    let oversized_id = content_addressed_asset_id(&oversized);
    let mut doc_big = serde_json::to_value(&base_doc)?;
    doc_big["image_assets"] = json!([{ "asset_id": oversized_id, "media_type": "Png", "pixel_size": [4, 4] }]);
    let zip_big = build_zip_entries(&[("document.json", &serde_json::to_vec(&doc_big)?), (&format!("assets/{oversized_id}.png"), &oversized)]);
    assert!(matches!(import_prism_bytes(&zip_big), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_IMAGE_ASSET_BYTES));

    let mut doc_inline = serde_json::to_value(&base_doc)?;
    doc_inline["schema_version"] = json!(CURRENT_SCHEMA_VERSION);
    doc_inline["image_assets"] = json!([{ "asset_id": "img-0123456789abcdef", "media_type": "Png", "pixel_size": [4, 4], "bytes": "A".repeat((MAX_IMAGE_ASSET_BYTES + 1).div_ceil(3) * 4) }]);
    assert!(
        matches!(import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&doc_inline)?)])), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_IMAGE_ASSET_BYTES)
    );

    let (valid_png, other_png) = (encode_rgba_png(4, 4), encode_rgba_png(5, 5));
    let valid_id = content_addressed_asset_id(&valid_png);
    let mut doc_tampered = serde_json::to_value(&base_doc)?;
    doc_tampered["image_assets"] = json!([{ "asset_id": valid_id, "media_type": "Png", "pixel_size": [4, 4] }]);
    let doc_bytes = serde_json::to_vec(&doc_tampered)?;
    assert!(matches!(
        import_prism_bytes(&build_zip_entries(&[("document.json", &doc_bytes), (&format!("assets/{valid_id}.png"), &other_png)])),
        Err(FormatError::UnsupportedFormat { .. })
    ));
    assert!(matches!(import_prism_bytes(&build_zip_entries(&[("document.json", &doc_bytes)])), Err(FormatError::MissingArchiveEntry { .. })));
    Ok(())
}

#[test]
fn audit_27_prism_merge_embedded_pzfx_remaps_clashing_info_sheet_ids() {
    let make_pzfx = |s: &str, v: &str| {
        pzfx_doc(&format!(
            r#"<InfoSequence><Info ID="info-1"><Title>Info {s}</Title><Constant><Name>Source</Name><Value>File{s}</Value></Constant></Info></InfoSequence><TableSequence><Table ID="tbl" TableType="Column"><Title>Table {s}</Title><YColumn><Subcolumn><d>{v}</d></Subcolumn></YColumn></Table></TableSequence>"#
        ))
    };
    let (pzfx_a, pzfx_b) = (make_pzfx("A", "1"), make_pzfx("B", "2"));
    let doc = import_prism_bytes(&build_zip_entries(&[
        ("info/base.json", br#"{"id":"info-1","title":"Base Info","constants":{"Source":"Base"}}"#),
        ("embedded_a.pzfx", pzfx_a.as_bytes()),
        ("embedded_b.pzfx", pzfx_b.as_bytes()),
    ]))
    .unwrap()
    .document;
    assert_eq!((doc.info_sheets.len(), doc.data_sheets.len()), (3, 2));
    let info_by_id: BTreeMap<&str, &InfoSheet> = doc.info_sheets.iter().map(|s| (s.id.as_str(), s)).collect();
    assert_eq!(info_by_id.len(), 3);
    for ds in &doc.data_sheets {
        assert_eq!(info_by_id[ds.info_sheet_id.as_ref().unwrap().as_str()].title, if ds.title == "Table A" { "Info A" } else { "Info B" });
    }
}

#[test]
fn audit_28_prism_bounds_embedded_document_and_manifest_json() {
    let bomb = make_array_bomb_json(2_010_000);
    for (label, entries) in [
        ("document.json", vec![RawZipEntry::stored(b"document.json", &bomb)]),
        ("manifest.json", vec![RawZipEntry::stored(b"manifest.json", &bomb), RawZipEntry::stored(b"sheets/a.csv", b"A\n1\n")]),
        ("info/info.json", vec![RawZipEntry::stored(b"info/info.json", &bomb)]),
    ] {
        assert!(matches!(import_prism_bytes(&build_raw_zip(&entries, b"")), Err(FormatError::Json(_))), "{label}");
    }
}

#[test]
fn audit_29_pzfx_and_prism_validate_and_sanitize_invalid_sheet_ids() {
    let pzfx_xml = pzfx_doc(&format!(
        r#"<InfoSequence><Info ID="bad info:1"><Title>Info</Title></Info></InfoSequence><TableSequence>
  <Table ID="tbl 1:dose {{{{x}}}}" TableType="Column"><Title>T1</Title><YColumn><Subcolumn><d>1</d></Subcolumn></YColumn></Table>
  <Table ID="   " TableType="Column"><Title>T2</Title><YColumn><Subcolumn><d>2</d></Subcolumn></YColumn></Table>
  <Table ID="{}" TableType="Column"><Title>T3</Title><YColumn><Subcolumn><d>3</d></Subcolumn></YColumn></Table>
</TableSequence>"#,
        "s".repeat(270)
    ));
    let pzfx_rep = import_pzfx_str(&pzfx_xml).unwrap();
    assert!(pzfx_rep.document.info_sheets.iter().all(|s| SheetId::try_new(s.id.as_str()).is_ok()));
    assert!(
        pzfx_rep
            .document
            .data_sheets
            .iter()
            .all(|ds| SheetId::try_new(ds.id.as_str()).is_ok() && ds.info_sheet_id.as_ref() == Some(&pzfx_rep.document.info_sheets[0].id))
    );
    assert!(pzfx_rep.warnings.iter().filter(|w| w.kind == ImportWarningKind::CoercedValue).count() >= 4);

    let archive_rep = import_prism_bytes(&build_zip_entries(&[
        ("manifest.json", br#"{"title":"Archive Invalid IDs","info_sheets":[{"id":"info : bad","title":"Info"}],"sheets":[{"id":"data {{1}}","kind":"Column","csv_path":"sheets/a.csv"}]}"#),
        ("sheets/a.csv", b"A\n1\n"),
    ]))
    .unwrap();
    assert!(
        SheetId::try_new(archive_rep.document.info_sheets[0].id.as_str()).is_ok()
            && SheetId::try_new(archive_rep.document.data_sheets[0].id.as_str()).is_ok()
    );
    assert_eq!(archive_rep.document.data_sheets[0].info_sheet_id.as_ref(), Some(&archive_rep.document.info_sheets[0].id));
    assert!(archive_rep.warnings.iter().filter(|w| w.kind == ImportWarningKind::CoercedValue).count() >= 2);

    let (bad_info, bad_up, bad_data, bad_res, bad_graph, bad_layout) = (
        SheetId::new("info bad:id"),
        SheetId::new("up stream:0"),
        SheetId::new("data {{1}}"),
        SheetId::new("res 1\tbad"),
        SheetId::new("graph:bad"),
        SheetId::new("layout}}bad"),
    );
    let mut info = InfoSheet::new_preseeded(bad_info.as_str().to_owned(), "Info").unwrap();
    info.linked_data_sheets.push(bad_data.clone());
    let mut up_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
    up_col.data_sets[0].cells[0][0] = Cell::number(9.0);
    let up_ds = DataSheet::new(bad_up.clone(), "Upstream", TableArchetype::Column(up_col)).unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    col.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    let mut ds = DataSheet::new(bad_data.clone(), "Data", TableArchetype::Column(col)).unwrap();
    ds.info_sheet_id = Some(bad_info);
    let zero_range = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0));
    ds.linked_regions.push(LinkedDataRegion {
        id: String::from("link-1"),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet { sheet_id: bad_up, kind: InternalLinkKind::DataSheet, tab_id: None, range: zero_range },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: zero_range,
        provenance_summary: String::from("upstream link"),
        owned_cells: None,
        last_refreshed_at: None,
        source_digest: None,
        record_source_constants: false,
    });
    let res = result_sheet_with_kind(bad_res.as_str(), bad_data.as_str(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    let gs = GraphSheet::new_uninitialized_for_data(bad_graph.clone(), &ds).unwrap();
    let mut ls_spec = LayoutSpec::default();
    ls_spec.items.push(live_graph_item("panel-1", bad_graph.as_str()));
    let ls = LayoutSheet::new(bad_layout, "Layout", ls_spec).unwrap();

    let mut doc = ProjectDocument::new("Embedded Bad IDs").unwrap();
    doc.info_sheets.push(info);
    doc.data_sheets.extend([up_ds, ds]);
    doc.result_sheets.push(res);
    doc.graph_sheets.push(gs);
    doc.layout_sheets.push(ls);
    doc.active_sheet_id = Some(bad_graph);
    doc.family_anchor_sheet_id = Some(bad_data);

    let loaded = import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&doc).unwrap())])).unwrap();
    let clean = &loaded.document;
    validate_project_document(clean).unwrap();
    assert_eq!(loaded.warnings.iter().filter(|w| w.kind == ImportWarningKind::CoercedValue).count(), 6);
    for id in [
        clean.info_sheets[0].id.as_str(),
        clean.data_sheets[0].id.as_str(),
        clean.data_sheets[1].id.as_str(),
        clean.result_sheets[0].id.as_str(),
        clean.graph_sheets[0].id.as_str(),
        clean.layout_sheets[0].id.as_str(),
    ] {
        assert!(SheetId::try_new(id).is_ok(), "{id:?}");
    }
    let (clean_up_id, clean_ds) = (&clean.data_sheets[0].id, &clean.data_sheets[1]);
    assert_eq!(clean.info_sheets[0].linked_data_sheets, vec![clean_ds.id.clone()]);
    assert_eq!(clean_ds.info_sheet_id.as_ref(), Some(&clean.info_sheets[0].id));
    assert_eq!(clean_ds.linked_regions[0].spec.source.upstream_sheet_id(), Some(clean_up_id));
    assert_eq!(
        (&clean.result_sheets[0].analysis.id, clean.result_sheets[0].analysis.source_sheet_id.as_ref()),
        (&clean.result_sheets[0].id, Some(&clean_ds.id))
    );
    assert_eq!(
        (&clean.graph_sheets[0].spec.primary_source_sheet_id, clean.active_sheet_id.as_ref(), clean.family_anchor_sheet_id.as_ref()),
        (&clean_ds.id, Some(&clean.graph_sheets[0].id), Some(&clean_ds.id))
    );
}

#[test]
fn fa_sec04_12_container_sheet_id_remap_covers_hooks_outliers_notes_and_inline_tokens() {
    let ds = xy_sheet("Data 1", SubcolumnMode::Single, 1, 3);
    let mut info = InfoSheet::new_preseeded("Info 1", "Info 1").unwrap();
    info.linked_data_sheets.push(SheetId::from("Data 1"));
    info.constants.push(InfoConstant::new("Conc", ConstantValue::Number(10.0), None).unwrap());

    let rs_src = result_sheet_with_kind("Result 1", "Data 1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    let info_hook = HookSource::InfoConstant { info_sheet_id: Some(SheetId::from("Info 1")), constant_name: String::from("Conc") };
    let res_hook =
        HookSource::ResultScalar { result_sheet_id: SheetId::from("Result 1"), parameter_key: String::from("EC50"), data_set_index: Some(0) };

    let mut rs_norm = result_sheet_with_kind(
        "res_norm",
        "Data 1",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::Hooked(info_hook.clone()),
            hundred_anchor: NormalizeAnchor::Hooked(res_hook),
            output_percent: true,
            per_data_set: true,
        }),
    );
    rs_norm.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::from("Data 1"), row: 1, col: 0, subcol: 0 });

    let mut nl_spec = NonlinearFitSpec::new("one_site_binding");
    nl_spec.parameter_rules.push(param_rule("Bmax", ParameterScope::HookedConstant(info_hook)));
    let rs_nl = result_sheet_with_kind("res_nl", "Data 1", AnalysisKind::NonlinearRegression(Box::new(nl_spec)));

    let mut gs = GraphSheet::new_uninitialized_for_data("Graph 1", &ds).unwrap();
    gs.spec.title = String::from("Title {{info:Info 1:Conc}} / {{result:Result 1:0:EC50}}");
    gs.spec.x_axis.title = String::from("X {{info:Info 1:Conc}}");
    gs.spec.y_axis.title = String::from("Y {{result:Result 1:EC50}}");
    if let Some(ref mut y2) = gs.spec.y2_axis {
        y2.title = String::from("Y2 {{info:Info 1:Conc}}");
    }
    gs.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 40.0),
        markdown: String::from("Box {{info:Info 1:Conc}}"),
        bordered: true,
    });
    gs.floating_notes.push(FloatingNote::new("n1", RectPt::new(5.0, 5.0, 50.0, 20.0), "Note {{result:Result 1:0:EC50}}"));

    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(callout_item("tc1", "Layout {{info:Info 1:Conc}} + {{result:Result 1:EC50}}"));
    let ls = LayoutSheet::new("Layout 1", "Layout 1", layout_spec).unwrap();

    let mut doc = ProjectDocument::new("Remap Test").unwrap();
    doc.data_sheets.push(ds);
    doc.info_sheets.push(info);
    doc.result_sheets.extend([rs_src, rs_norm, rs_nl]);
    doc.graph_sheets.push(gs);
    doc.layout_sheets.push(ls);

    let imported = import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&doc).unwrap())])).unwrap().document;
    imported.validate().unwrap();
    validate_project_document(&imported).unwrap();

    let (new_data_id, new_info_id, new_rs_src_id) = (&imported.data_sheets[0].id, &imported.info_sheets[0].id, &imported.result_sheets[0].id);
    assert!(new_data_id.as_str() != "Data 1" && new_info_id.as_str() != "Info 1" && new_rs_src_id.as_str() != "Result 1");
    assert_eq!(&imported.result_sheets[1].eliminated_outliers[0].sheet_id, new_data_id);

    assert!(matches!(
        &imported.result_sheets[1].analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id, .. }),
            hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar { result_sheet_id, .. }),
            ..
        }) if info_sheet_id.as_ref() == Some(new_info_id) && result_sheet_id == new_rs_src_id
    ));
    assert!(matches!(
        &imported.result_sheets[2].analysis.kind,
        AnalysisKind::NonlinearRegression(spec)
            if matches!(&spec.parameter_rules[0].scope, ParameterScope::HookedConstant(HookSource::InfoConstant { info_sheet_id, .. }) if info_sheet_id.as_ref() == Some(new_info_id))
    ));

    let (info_tok, res_tok0, res_tok) = (
        format!("{{{{info:{new_info_id}:Conc}}}}"),
        format!("{{{{result:{new_rs_src_id}:0:EC50}}}}"),
        format!("{{{{result:{new_rs_src_id}:EC50}}}}"),
    );
    let g = &imported.graph_sheets[0];
    assert!(
        g.spec.title.contains(&info_tok)
            && g.spec.title.contains(&res_tok0)
            && g.spec.x_axis.title.contains(&info_tok)
            && g.spec.y_axis.title.contains(&res_tok)
            && g.floating_notes[0].body_markdown.contains(&res_tok0)
    );
    let LayoutItem::TextCallout { markdown, .. } = &imported.layout_sheets[0].spec.items[0] else { panic!("expected TextCallout") };
    assert!(markdown.contains(&info_tok) && markdown.contains(&res_tok));
}

#[test]
fn fa_sec04_13_container_schema_version_clamps_u64_and_rejects_non_u64() {
    let zip_with_ver = |ver: Option<Value>| {
        let mut obj = json!({ "title": "Schema Peek", "data_sheets": [], "info_sheets": [], "result_sheets": [], "graph_sheets": [], "layout_sheets": [], "active_sheet_id": null, "family_anchor_sheet_id": null });
        if let Some(v) = ver {
            obj["schema_version"] = v;
        }
        build_zip_entries(&[("document.json", &serde_json::to_vec(&obj).unwrap())])
    };
    assert!(matches!(
        import_prism_bytes(&zip_with_ver(Some(json!(5_000_000_000_u64)))),
        Err(FormatError::UnsupportedSchemaVersion { version: u32::MAX, max_supported: CURRENT_SCHEMA_VERSION })
    ));
    for bad in [json!("7"), json!(-1), json!(1.5), json!(true)] {
        assert!(matches!(import_prism_bytes(&zip_with_ver(Some(bad.clone()))), Err(FormatError::Json(_))), "schema_version={bad}");
    }
    for ok_ver in [None, Some(Value::Null)] {
        assert_eq!(import_prism_bytes(&zip_with_ver(ok_ver)).unwrap().document.schema_version, CURRENT_SCHEMA_VERSION);
    }
}

#[test]
fn r1_s06_11_xml_counts_text_cdata_attributes_and_rejects_duplicate_attrs() {
    // (label, xml, exact_node_count)
    let limit_cases = [
        ("text_nodes", "<root>a<x/>b<y/>c</root>", 6),
        ("cdata_nodes", "<root><![CDATA[alpha]]><![CDATA[beta]]><x/></root>", 4),
        ("attributes", r#"<root a1="1" a2="2" a3="3" a4="4"/>"#, 5),
    ];
    for (label, xml, exact_nodes) in limit_cases {
        let too_tight = XmlLimits { max_bytes: 4096, max_depth: 16, max_nodes: exact_nodes - 1 };
        let exact = XmlLimits { max_bytes: 4096, max_depth: 16, max_nodes: exact_nodes };
        assert!(matches!(parse_xml_with_limits(xml, too_tight), Err(FormatError::XmlParse { .. })), "{label} must count toward max_nodes");
        assert!(parse_xml_with_limits(xml, exact).is_ok(), "{label} should pass at exact limit {exact_nodes}");
    }

    let mut distinct_attrs = String::from("<root");
    for i in 0..25 {
        distinct_attrs.push_str(&format!(" attr_{i}=\"{i}\""));
    }
    let dup_large = format!("{distinct_attrs} attr_3=\"dup\"/>");
    for (label, xml) in [("dup_small", r#"<root dup="1" other="2" dup="3"/>"#), ("dup_hashset", dup_large.as_str())] {
        assert!(
            matches!(parse_xml(xml), Err(FormatError::XmlParse { reason, .. }) if reason.contains("duplicate attribute")),
            "{label}: duplicate attribute must be rejected"
        );
    }

    distinct_attrs.push_str("/>");
    assert!(parse_xml(&distinct_attrs).is_ok(), "25 distinct attributes should parse cleanly");
}

#[test]
fn external_archive_index_rejects_sheet_refs_above_cap_before_warning_allocation() {
    let missing_ids: Vec<String> = (0..=MAX_EXTERNAL_INDEX_SHEET_REFS).map(|i| format!("missing-data-{i}")).collect();
    let doc_json = json!({
        "title": "Oversized Data Sheet Index",
        "formatVersion": "1.0",
        "sheets": {
            "data": missing_ids,
            "info": [],
            "analyses": [],
            "graphs": [],
            "layouts": []
        }
    });
    let zip = build_zip_entries(&[("document.json", doc_json.to_string().as_bytes())]);
    let err = import_prism_bytes(&zip).expect_err("oversized external index must be rejected");
    assert!(
        matches!(err, FormatError::ZipBomb { ref reason } if reason.contains("sheet references")),
        "expected FormatError::ZipBomb for oversized external sheet refs, got {err:?}"
    );
}

#[test]
fn external_archive_index_enforces_aggregate_cap_across_mixed_folders_repeated_ids_and_attrs() {
    // 1. Mixed folder arrays summing to MAX_EXTERNAL_INDEX_SHEET_REFS + 1.
    let per_folder = MAX_EXTERNAL_INDEX_SHEET_REFS / 5;
    let remainder = MAX_EXTERNAL_INDEX_SHEET_REFS - per_folder * 5 + 1;
    let mixed_doc = json!({
        "title": "Mixed Folder Overshoot",
        "sheets": {
            "data": (0..per_folder).map(|i| format!("d-{i}")).collect::<Vec<_>>(),
            "info": (0..per_folder).map(|i| format!("i-{i}")).collect::<Vec<_>>(),
            "analyses": (0..per_folder).map(|i| format!("a-{i}")).collect::<Vec<_>>(),
            "graphs": (0..per_folder).map(|i| format!("g-{i}")).collect::<Vec<_>>(),
            "layouts": (0..(per_folder + remainder)).map(|i| format!("l-{i}")).collect::<Vec<_>>()
        }
    });
    let mixed_zip = build_zip_entries(&[("document.json", mixed_doc.to_string().as_bytes())]);
    let mixed_err = import_prism_bytes(&mixed_zip).expect_err("mixed-folder overshoot must be rejected");
    assert!(
        matches!(mixed_err, FormatError::ZipBomb { ref reason } if reason.contains("sheet references")),
        "expected ZipBomb for mixed-folder overshoot, got {mixed_err:?}"
    );

    // 2. Repeated identical IDs exceeding MAX_EXTERNAL_INDEX_SHEET_REFS.
    let repeated_ids = vec!["dup-sheet-id"; MAX_EXTERNAL_INDEX_SHEET_REFS + 1];
    let repeated_doc = json!({
        "title": "Repeated ID Overshoot",
        "sheets": {
            "data": repeated_ids
        }
    });
    let repeated_zip = build_zip_entries(&[("document.json", repeated_doc.to_string().as_bytes())]);
    let repeated_err = import_prism_bytes(&repeated_zip).expect_err("repeated-ID overshoot must be rejected");
    assert!(
        matches!(repeated_err, FormatError::ZipBomb { ref reason } if reason.contains("sheet references")),
        "expected ZipBomb for repeated-ID overshoot, got {repeated_err:?}"
    );

    // 3. `sheetAttributesMap` exceeding MAX_EXTERNAL_INDEX_SHEET_ATTRS.
    let mut attrs = serde_json::Map::with_capacity(MAX_EXTERNAL_INDEX_SHEET_ATTRS + 1);
    for i in 0..=MAX_EXTERNAL_INDEX_SHEET_ATTRS {
        attrs.insert(format!("sheet-{i}"), json!({ "title": "T" }));
    }
    let attrs_doc = json!({
        "title": "Oversized Sheet Attributes",
        "sheets": { "data": [] },
        "sheetAttributesMap": Value::Object(attrs)
    });
    let attrs_zip = build_zip_entries(&[("document.json", attrs_doc.to_string().as_bytes())]);
    let attrs_err = import_prism_bytes(&attrs_zip).expect_err("oversized sheetAttributesMap must be rejected");
    assert!(
        matches!(attrs_err, FormatError::ZipBomb { ref reason } if reason.contains("sheetAttributesMap")),
        "expected ZipBomb for oversized sheetAttributesMap, got {attrs_err:?}"
    );
}

#[test]
fn external_archive_index_bounds_import_warnings_and_emits_single_suppression_summary() {
    let total_missing = 300usize;
    assert!(total_missing > MAX_IMPORT_WARNINGS);
    assert!(total_missing <= MAX_EXTERNAL_INDEX_SHEET_REFS);

    let missing_ids: Vec<String> = (0..total_missing).map(|i| format!("missing-sheet-{i}")).collect();
    let doc_json = json!({
        "title": "Bounded Warning Archive",
        "formatVersion": "1.0",
        "sheets": {
            "data": missing_ids,
            "info": [],
            "analyses": [],
            "graphs": [],
            "layouts": []
        }
    });
    let zip = build_zip_entries(&[("document.json", doc_json.to_string().as_bytes())]);
    let report = import_prism_bytes(&zip).expect("archive below ref cap should import with bounded warnings");
    assert_eq!(report.warnings.len(), MAX_IMPORT_WARNINGS + 1);

    let expected_suppressed = total_missing - MAX_IMPORT_WARNINGS;
    let summary_warnings: Vec<&ImportWarning> = report.warnings.iter().filter(|w| w.source == "import" && w.message.contains("suppressed")).collect();
    assert_eq!(summary_warnings.len(), 1, "must emit exactly one suppression summary warning");

    let last = report.warnings.last().expect("final suppression summary warning");
    assert_eq!(last.kind, ImportWarningKind::MissingMetadata);
    assert_eq!(last.source, "import");
    assert!(
        last.message.contains(&format!("suppressed {expected_suppressed} additional import warning(s)")),
        "unexpected suppression summary: {}",
        last.message
    );
    assert!(
        last.message.contains(&format!("{MAX_IMPORT_WARNINGS}-warning retention limit")),
        "summary should cite retention limit: {}",
        last.message
    );
}
