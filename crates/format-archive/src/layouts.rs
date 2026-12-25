//! Layout sheet preview ingestion, multi-panel rebuild from `linkedGraphSheets`, and opaque
//! binary diagnostics for `.prism` archives (§5.3).
//!
//! Corpus observations show that `.prism` layout geometry is stored as opaque binary
//! `layouts/<uid>/data.bin` (`PCFFGRA4`) blobs. This module ingests `layouts/<uid>/preview.png`
//! and supported raster `media/<uid>.{png,jpg,tiff}` assets via
//! [`curvebook_format_core::image_asset::ingest_image_asset`], attaches a preview [`LayoutSheet`]
//! when a valid raster preview PNG is present, or rebuilds a clean multi-panel [`LayoutSheet`]
//! from `layouts/<uid>/sheet.json` `linkedGraphSheets` when `preview.png` is absent, and emits
//! one structured [`ImportWarningKind::UnsupportedGraphOrLayout`] warning per layout.

use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{CropInsetsPt, LayoutItem, LayoutSheet, LayoutSpec, MAX_LAYOUT_ITEMS, ProjectDocument, RectPt, SheetId};

use crate::graphs::{VisualSheetKind, load_visual_sheet_assets};
use crate::schema::{ArchiveIdIndex, ExternalDocumentIndex};
use curvebook_format_core::error::{BoundedImportWarnings, FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::zip::ZipIndex;
use curvebook_format_pzfx::{allocate_valid_unique_sheet_id, clamp_title};

/// Inspect all listed `.prism` layouts, ingesting raster previews and supported raster media
/// or rebuilding multi-panel [`LayoutSheet`]s from `linkedGraphSheets` when no raster preview
/// image is present.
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

            warnings.push_with(|| {
                let preview_note = assets.preview_note();
                let bin_note = assets.bin_note(VisualSheetKind::Layout);
                let lead = if assets.has_opaque_bin { "proprietary layout" } else { "external layout" };
                ImportWarning::new(
                    ImportWarningKind::UnsupportedGraphOrLayout,
                    format!("layouts/{layout_uid}"),
                    format!("layout `{title}`: {lead} was imported as a preview image ({bin_note}); {preview_note}"),
                )
            });
            continue;
        }

        let linked_uids = assets.sheet_json.as_ref().map_or_else(Vec::new, extract_linked_graph_uids);
        let mut resolved_graphs: Vec<SheetId> = Vec::new();
        let mut unresolved_count: usize = 0;
        let mut capped_count: usize = 0;
        for graph_uid in &linked_uids {
            if let Some(graph_id) = uid_to_sheet_id.get(graph_uid)
                && doc.graph_sheet(graph_id).is_some()
            {
                if resolved_graphs.len() < MAX_LAYOUT_ITEMS {
                    resolved_graphs.push(graph_id.clone());
                } else {
                    capped_count = capped_count.saturating_add(1);
                }
            } else {
                unresolved_count = unresolved_count.saturating_add(1);
            }
        }

        if !resolved_graphs.is_empty() {
            let sid = warnings.with_scratch(|buf| allocate_valid_unique_sheet_id(Some(layout_uid), "layout", idx + 1, used_ids, buf));
            let clamped = warnings.with_scratch(|buf| clamp_title(&title, sid.as_str(), buf));
            let spec = build_multi_panel_layout_spec(&resolved_graphs);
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
                                format!("could not attach rebuilt multi-panel layout sheet for `{title}` (`{layout_uid}`): {err}"),
                            )
                        });
                    }
                }
            }
            let panel_count = resolved_graphs.len();
            warnings.push_with(|| {
                let bin_note = assets.bin_note(VisualSheetKind::Layout);
                let mut detail =
                    format!("rebuilt multi-panel layout with {panel_count} linked graph panel(s), original positioning and styling not imported");
                if unresolved_count > 0 {
                    detail.push_str(&format!("; {unresolved_count} linked graph reference(s) could not be resolved"));
                }
                if capped_count > 0 {
                    detail.push_str(&format!("; omitted {capped_count} panel(s) above the {MAX_LAYOUT_ITEMS}-panel limit"));
                }
                ImportWarning::new(
                    ImportWarningKind::UnsupportedGraphOrLayout,
                    format!("layouts/{layout_uid}"),
                    format!("layout `{title}`: {detail} ({bin_note})"),
                )
            });
            continue;
        }

        warnings.push_with(|| {
            let preview_note = assets.preview_note();
            let skip_note = if assets.has_opaque_bin {
                "proprietary layout was skipped (stored in a proprietary binary format)"
            } else {
                "layout was skipped (no preview image or linked graphs to rebuild from)"
            };
            ImportWarning::new(
                ImportWarningKind::UnsupportedGraphOrLayout,
                format!("layouts/{layout_uid}"),
                format!("layout `{title}`: {skip_note}; {preview_note}"),
            )
        });
    }
    Ok(())
}

fn extract_linked_graph_uids(sheet_json: &serde_json::Value) -> Vec<String> {
    let Some(arr) = sheet_json.get("linkedGraphSheets").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for item in arr {
        let uid = item.as_str().or_else(|| item.get("uid").and_then(serde_json::Value::as_str)).map(str::trim).filter(|s| !s.is_empty());
        if let Some(u) = uid
            && seen.insert(u)
        {
            out.push(u.to_owned());
        }
    }
    out
}

#[allow(clippy::cast_precision_loss)]
fn build_multi_panel_layout_spec(graph_ids: &[SheetId]) -> LayoutSpec {
    let n = graph_ids.len().max(1);
    let cols = integer_ceil_sqrt(n).max(1);
    let rows = n.div_ceil(cols).max(1);

    let mut spec = LayoutSpec { grid_template: Some((u8::try_from(rows).unwrap_or(1), u8::try_from(cols).unwrap_or(1))), ..LayoutSpec::default() };

    let page = spec.page_size_pt();
    let margin = (page.width.min(page.height) * 0.04).min(18.0);
    let avail_w = (page.width - 2.0 * margin).max(1.0);
    let avail_h = (page.height - 2.0 * margin).max(1.0);
    let col_gutter = if cols > 1 { spec.col_gutter_pt.min(avail_w / ((cols as f64) * 2.0)) } else { 0.0 };
    let row_gutter = if rows > 1 { spec.row_gutter_pt.min(avail_h / ((rows as f64) * 2.0)) } else { 0.0 };
    let cell_w = ((avail_w - col_gutter * ((cols - 1) as f64)) / (cols as f64)).max(1.0);
    let cell_h = ((avail_h - row_gutter * ((rows - 1) as f64)) / (rows as f64)).max(1.0);

    for (panel_idx, graph_sheet_id) in graph_ids.iter().enumerate() {
        let r = panel_idx / cols;
        let c = panel_idx % cols;
        let x = margin + (c as f64) * (cell_w + col_gutter);
        let y = margin + (r as f64) * (cell_h + row_gutter);
        let _ = spec.add_item(LayoutItem::LiveGraph {
            id: format!("panel-{}", panel_idx + 1),
            graph_sheet_id: graph_sheet_id.clone(),
            bounds_pt: RectPt::new(x, y, cell_w, cell_h),
            scale_percent: 100.0,
            badge_override: None,
        });
    }
    spec
}

fn integer_ceil_sqrt(n: usize) -> usize {
    let mut k = 1_usize;
    while k.saturating_mul(k) < n {
        k += 1;
    }
    k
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
