//! Layout sheet preview ingestion and opaque binary diagnostics for `.prism` archives (§5.3).
//!
//! Corpus observations show that `.prism` layout geometry is stored as opaque binary
//! `layouts/<uid>/data.bin` (`PCFFGRA4`) blobs. This module ingests `layouts/<uid>/preview.png`
//! and supported raster `media/<uid>.{png,jpg,tiff}` assets via
//! [`curvebook_format_core::image_asset::ingest_image_asset`], attaches a preview [`LayoutSheet`] when a valid
//! raster preview PNG is present, and emits one structured
//! [`ImportWarningKind::UnsupportedGraphOrLayout`] warning per opaque layout.

use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{CropInsetsPt, LayoutItem, LayoutSheet, LayoutSpec, ProjectDocument, RectPt, SheetId};

use crate::graphs::{VisualSheetKind, load_visual_sheet_assets};
use crate::schema::{ArchiveIdIndex, ExternalDocumentIndex};
use curvebook_format_core::error::{BoundedImportWarnings, FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::zip::ZipIndex;
use curvebook_format_pzfx::{allocate_valid_unique_sheet_id, clamp_title};

/// Inspect all listed `.prism` layouts, ingesting raster previews and supported raster media
/// while reporting opaque binary layout definitions cleanly.
pub(crate) fn import_external_layouts(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    doc_index: &ExternalDocumentIndex,
    doc: &mut ProjectDocument,
    uid_to_sheet_id: &mut BTreeMap<String, SheetId>,
    used_ids: &mut HashSet<String>,
    warnings: &mut BoundedImportWarnings,
) -> Result<(), FormatError> {
    for (idx, layout_uid) in doc_index.layout_sheet_ids.iter().enumerate() {
        let assets = load_visual_sheet_assets(VisualSheetKind::Layout, layout_uid, zip_index, id_index, doc_index, doc, warnings)?;
        let title = assets.title.clone();
        let color_tag = assets.color_tag;

        if let Some(ref preview_id) = assets.primary_preview_asset {
            let sid = warnings.with_scratch(|buf| allocate_valid_unique_sheet_id(Some(layout_uid), "layout", idx + 1, used_ids, buf));
            let clamped = warnings.with_scratch(|buf| clamp_title(&title, sid.as_str(), buf));
            let mut spec = LayoutSpec::default();
            let (w_pt, h_pt) = preview_bounds_pt(doc, preview_id);
            let item = LayoutItem::EmbeddedImage {
                id: String::from("preview-1"),
                asset_id: preview_id.clone(),
                bounds_pt: RectPt::new(18.0, 18.0, w_pt, h_pt),
                rotation_deg: 0.0,
                lock_aspect_ratio: true,
                crop: CropInsetsPt::default(),
                border: None,
                badge_override: None,
            };
            let _ = spec.add_item(item);
            if let Ok(mut sheet) = LayoutSheet::new(sid.clone(), clamped, spec) {
                sheet.color_tag = color_tag;
                match doc.add_layout_sheet(sheet) {
                    Ok(()) => {
                        uid_to_sheet_id.insert(layout_uid.clone(), sid);
                    }
                    Err(err) => {
                        warnings.push_with(|| {
                            ImportWarning::new(
                                ImportWarningKind::UnsupportedGraphOrLayout,
                                format!("layouts/{layout_uid}"),
                                format!("could not attach preview layout sheet for `{title}` (`{layout_uid}`): {err}"),
                            )
                        });
                    }
                }
            }
        }

        warnings.push_with(|| {
            let preview_note = assets.preview_note();
            let bin_note = assets.bin_note(VisualSheetKind::Layout);
            ImportWarning::new(
                ImportWarningKind::UnsupportedGraphOrLayout,
                format!("layouts/{layout_uid}"),
                format!("layout `{title}` (`{layout_uid}`) uses an {bin_note} that cannot be translated natively; {preview_note}"),
            )
        });
    }
    Ok(())
}

fn preview_bounds_pt(doc: &ProjectDocument, asset_id: &str) -> (f64, f64) {
    let Some(asset) = doc.image_asset(asset_id) else {
        return (360.0, 240.0);
    };
    let (pw, ph) = asset.pixel_size;
    if pw == 0 || ph == 0 {
        return (360.0, 240.0);
    }
    let max_dim = 420.0_f64;
    let w = f64::from(pw);
    let h = f64::from(ph);
    let scale = (max_dim / w.max(h)).min(1.0);
    ((w * scale).max(24.0), (h * scale).max(24.0))
}
