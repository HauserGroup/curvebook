//! OOXML (`.pptx` and `.docx`) comparator using `rawzip` + `flate2`.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::DeflateDecoder;
use rawzip::{CompressionMethod, ZipArchive};

use super::compare_emf::compare_emf_bytes;
use super::compare_raster::{RasterKind, compare_raster_bytes};
use super::compare_svg::compare_svg_bytes;
use super::manifest::ComparisonMetrics;

fn unzip_all(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let archive = ZipArchive::from_slice(bytes).map_err(|e| format!("invalid ZIP archive: {e}"))?;
    let mut entries = BTreeMap::new();
    let mut iter = archive.entries();

    while let Some(header) = iter.next_entry().map_err(|e| format!("ZIP central directory error: {e}"))? {
        let name = std::str::from_utf8(header.file_path().as_bytes())
            .map_err(|e| format!("non-UTF-8 ZIP entry path: {e}"))?
            .to_owned();
        if name.ends_with('/') {
            continue;
        }
        let local = archive
            .get_entry(header.wayfinder())
            .map_err(|e| format!("failed to read ZIP entry '{name}': {e}"))?;
        let raw = local.data();
        let data = match header.compression_method() {
            CompressionMethod::STORE => raw.to_vec(),
            CompressionMethod::DEFLATE => {
                let mut decoder = DeflateDecoder::new(raw);
                let mut out = Vec::new();
                decoder
                    .read_to_end(&mut out)
                    .map_err(|e| format!("failed to inflate ZIP entry '{name}': {e}"))?;
                out
            }
            other => return Err(format!("unsupported ZIP compression method {other:?} for '{name}'")),
        };
        entries.insert(name, data);
    }

    Ok(entries)
}

pub fn compare_ooxml_bytes(
    fixture: &str,
    mode: &str,
    baseline: &[u8],
    candidate: &[u8],
    metrics: &mut ComparisonMetrics,
) -> Result<(), String> {
    let base_entries = unzip_all(baseline)?;
    let cand_entries = unzip_all(candidate)?;

    let base_keys: Vec<&String> = base_entries.keys().collect();
    let cand_keys: Vec<&String> = cand_entries.keys().collect();
    if base_keys != cand_keys {
        return Err(format!("OOXML ZIP entry list differs: baseline {base_keys:?} vs candidate {cand_keys:?}"));
    }

    for (name, base_data) in &base_entries {
        let Some(cand_data) = cand_entries.get(name) else {
            return Err(format!("OOXML candidate missing entry '{name}'"));
        };
        if name.ends_with(".svg") {
            let mut sub = ComparisonMetrics::default();
            compare_svg_bytes("svg_outlined", fixture, base_data, cand_data, &mut sub)
                .map_err(|e| format!("OOXML entry '{name}': {e}"))?;
            metrics.merge_from(&sub);
        } else if name.ends_with(".emf") {
            let mut sub = ComparisonMetrics::default();
            compare_emf_bytes(base_data, cand_data, &mut sub).map_err(|e| format!("OOXML entry '{name}': {e}"))?;
            metrics.merge_from(&sub);
        } else if name.ends_with(".png") {
            let mut sub = ComparisonMetrics::default();
            compare_raster_bytes(RasterKind::Png, base_data, cand_data, &mut sub)
                .map_err(|e| format!("OOXML entry '{name}': {e}"))?;
            metrics.merge_from(&sub);
        } else if base_data != cand_data {
            return Err(format!(
                "OOXML non-figure entry '{name}' differs (baseline {} B vs candidate {} B, mode {mode})",
                base_data.len(),
                cand_data.len()
            ));
        }
    }

    Ok(())
}
