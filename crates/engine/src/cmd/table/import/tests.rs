use std::sync::atomic::AtomicBool;

use super::*;
use crate::Session;
use crate::cmd::Caller;
use crate::cmd::Ctx;
use crate::cmd::project::merge_imported_document;
use curvebook_doc::TableArchetype;
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, MAX_EXTERNAL_ARCHIVE_FILE_BYTES};

#[test]
fn sec12_03_import_prism_rejects_oversized_inline_bytes() {
    let import_code = |bytes: Option<Vec<u8>>, bytes_base64: Option<String>| {
        let mut session = Session::new();
        let cancelled = AtomicBool::new(false);
        let mut ctx = Ctx { session: &mut session, caller: Caller::Cli, cancelled: &cancelled };
        import_prism_with_params(&mut ctx, ImportPrismParams { path: None, bytes_base64, bytes, merge: None, merged_at: None }).unwrap_err().code
    };
    assert_eq!(import_code(Some(vec![0u8; MAX_EXTERNAL_ARCHIVE_FILE_BYTES + 1]), None), ErrorCode::ResourceLimit);

    // `.prism` files may be larger than native projects (issue 644), so these fail only as invalid archives.
    let above_native_limit = MAX_ARCHIVE_FILE_BYTES + 3;
    assert_ne!(import_code(Some(vec![0u8; above_native_limit]), None), ErrorCode::ResourceLimit);
    assert_ne!(import_code(None, Some("AAAA".repeat(above_native_limit.div_ceil(3)))), ErrorCode::ResourceLimit);
}

#[test]
fn aud_02_05_merge_imported_document_preserves_images_and_remaps_outliers() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DescriptiveSpec, ImageMimeKind, LayoutItem, LayoutSheet, LayoutSpec,
        ProjectImageAsset, RectPt, SourceCellId,
    };

    let mut dest = ProjectDocument::new("Dest").unwrap();
    let d_dest =
        DataSheet::new("data-1", "Dest Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    dest.add_data_sheet(d_dest).unwrap();

    let mut imported = ProjectDocument::new("Imported").unwrap();
    let d_imp =
        DataSheet::new("data-1", "Imp Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    imported.add_data_sheet(d_imp).unwrap();

    let asset = ProjectImageAsset {
        asset_id: String::from("img-0123456789abcdef"),
        media_type: ImageMimeKind::Png,
        pixel_size: (2, 2),
        bytes: vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0],
    };
    imported.upsert_image_asset(asset.clone()).unwrap();

    let mut layout_spec = LayoutSpec::default();
    layout_spec
        .add_item(LayoutItem::EmbeddedImage {
            id: String::from("img-panel"),
            asset_id: asset.asset_id.clone(),
            bounds_pt: RectPt::new(10.0, 10.0, 40.0, 40.0),
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: curvebook_doc::CropInsetsPt::default(),
            border: None,
            badge_override: None,
        })
        .unwrap();
    imported.add_layout_sheet(LayoutSheet::new("layout-1", "Imp Layout", layout_spec).unwrap()).unwrap();

    let spec = AnalysisSpec::new(SheetId::new("res-1"), SheetId::new("data-1"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let mut res = ResultSheet::new(spec).unwrap();
    res.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::new("data-1"), row: 0, col: 0, subcol: 0 });
    imported.add_result_sheet(res).unwrap();

    merge_imported_document(&mut dest, imported).unwrap();

    assert!(dest.image_asset(&asset.asset_id).is_some(), "merged document must retain imported image assets");
    let merged_res = dest.result_sheet(&SheetId::new("res-1")).expect("merged result sheet");
    assert_eq!(merged_res.analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("data-1-2"));
    assert_eq!(merged_res.eliminated_outliers.len(), 1);
    assert_eq!(
        merged_res.eliminated_outliers[0].sheet_id.as_str(),
        "data-1-2",
        "eliminated_outliers.sheet_id must be remapped on sheet ID collision"
    );
}
