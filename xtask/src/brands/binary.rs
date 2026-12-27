//! Binary image/document metadata scanners (PNG, ICO/ICNS, GIF, JPEG, WebP, TIFF, ISOBMFF).

use std::collections::{BTreeMap, BTreeSet};

use crate::scan_util::{
    archive_leaf_name, decode_text_or_skip, inflate_gzip_bounded, inflate_zlib_bounded, lower_ext, visit_ascii_graphic_runs,
    visit_ascii_runs_with_nul_fallback,
};
use crate::text_decode::decode_utf8_or_utf16;

use super::dist::scan_strict_label_words;
use super::markup_pdf::scan_xml_text_fragment;
use super::{
    BrandHit, PrismPolicy, check_pdf_metadata_checked, check_single_string_with_extra, check_svg_metadata_checked, dedup_tail_hits,
    is_binary_asset_ext, scan_suite_lines_with_scope,
};

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    bytes.get(off..off.checked_add(2)?).and_then(|s| <[u8; 2]>::try_from(s).ok()).map(u16::from_le_bytes)
}

fn read_u16_be(bytes: &[u8], off: usize) -> Option<u16> {
    bytes.get(off..off.checked_add(2)?).and_then(|s| <[u8; 2]>::try_from(s).ok()).map(u16::from_be_bytes)
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    bytes.get(off..off.checked_add(4)?).and_then(|s| <[u8; 4]>::try_from(s).ok()).map(u32::from_le_bytes)
}

fn read_u32_be(bytes: &[u8], off: usize) -> Option<u32> {
    bytes.get(off..off.checked_add(4)?).and_then(|s| <[u8; 4]>::try_from(s).ok()).map(u32::from_be_bytes)
}

fn read_u64_be(bytes: &[u8], off: usize) -> Option<u64> {
    bytes.get(off..off.checked_add(8)?).and_then(|s| <[u8; 8]>::try_from(s).ok()).map(u64::from_be_bytes)
}

pub(super) fn is_macos_ds_store(path: &str, bytes: &[u8]) -> bool {
    matches!(archive_leaf_name(path), "DS_Store" | ".DS_Store") && bytes.starts_with(b"\x00\x00\x00\x01Bud1")
}

/// Detect raster, icon, or document asset formats by magic header bytes (for extension-mismatched files).
pub(crate) fn detect_binary_asset_magic(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.get(..bytes.len().min(1024)).is_some_and(|h| h.windows(5).any(|w| w == b"%PDF-")) {
        Some("pdf")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else if bytes.starts_with(b"II\x2A\x00")
        || bytes.starts_with(b"MM\x00\x2A")
        || bytes.starts_with(b"II\x2B\x00")
        || bytes.starts_with(b"MM\x00\x2B")
    {
        Some("tif")
    } else if bytes.get(4..8) == Some(b"ftyp") && matches!(bytes.get(8..12), Some(b"avif" | b"avis")) {
        Some("avif")
    } else if bytes.starts_with(b"icns") && bytes.len() >= 8 {
        Some("icns")
    } else if bytes.len() >= 6 && matches!(bytes.get(..4), Some([0, 0, 1, 0] | [0, 0, 2, 0])) {
        Some("ico")
    } else {
        None
    }
}

fn latin1_to_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| if b == 0 { '\n' } else { char::from(b) }).collect()
}

pub(super) fn scan_binary_ascii_runs(source: &str, line: usize, bytes: &[u8], out: &mut Vec<BrandHit>) {
    visit_ascii_graphic_runs(bytes, 3, |run| check_single_string_with_extra(source, line, run, PrismPolicy::Strict, true, out));
}

fn scan_metadata_blob(source: &str, idx: usize, payload: &[u8], out: &mut Vec<BrandHit>) {
    if payload.windows(10).any(|w| w == b"<x:xmpmeta")
        || payload.windows(9).any(|w| w == b"<?xpacket")
        || payload.windows(8).any(|w| w == b"<rdf:RDF")
    {
        let xml = String::from_utf8_lossy(payload);
        scan_xml_text_fragment(source, idx, &xml, false, out);
    }
    visit_ascii_runs_with_nul_fallback(payload, 3, |run| check_single_string_with_extra(source, idx, run, PrismPolicy::Strict, true, out));
}

pub(crate) fn scan_binary_runtime_bytes(source: &str, bytes: &[u8]) -> Vec<BrandHit> {
    let mut out = Vec::new();
    scan_metadata_blob(source, 1, bytes, &mut out);
    out.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)).then(a.brand.cmp(b.brand)));
    out.dedup();
    out
}

pub(crate) fn check_png_metadata_checked(source: &str, png_bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if !png_bytes.starts_with(PNG_SIG) {
        return Err(format!("cannot scan {source}: invalid PNG magic signature"));
    }
    let (mut out, mut pos, mut chunk_idx) = (Vec::new(), 8usize, 0usize);
    while pos < png_bytes.len() {
        if pos + 12 > png_bytes.len() {
            return Err(format!("cannot scan {source}: truncated PNG chunk header at offset {pos}"));
        }
        chunk_idx += 1;
        let chunk_len =
            read_u32_be(png_bytes, pos).ok_or_else(|| format!("cannot scan {source}: truncated PNG chunk header at offset {pos}"))? as usize;
        let ctype = png_bytes.get(pos + 4..pos + 8).ok_or_else(|| format!("cannot scan {source}: truncated PNG chunk header at offset {pos}"))?;
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(chunk_len)
            .filter(|&end| end.checked_add(4).is_some_and(|w| w <= png_bytes.len()))
            .ok_or_else(|| format!("cannot scan {source}: truncated PNG chunk {chunk_idx}"))?;
        let cdata = png_bytes.get(data_start..data_end).ok_or_else(|| format!("cannot scan {source}: truncated PNG chunk {chunk_idx}"))?;
        match ctype {
            b"tEXt" => check_single_string_with_extra(source, chunk_idx, &latin1_to_string(cdata), PrismPolicy::Strict, true, &mut out),
            b"zTXt" => {
                let nul = cdata.iter().position(|&b| b == 0).ok_or_else(|| format!("cannot scan {source}: malformed PNG zTXt chunk {chunk_idx}"))?;
                let key = cdata.get(..nul).ok_or_else(|| format!("cannot scan {source}: malformed PNG zTXt chunk {chunk_idx}"))?;
                check_single_string_with_extra(source, chunk_idx, &latin1_to_string(key), PrismPolicy::Strict, true, &mut out);
                let &method = cdata.get(nul + 1).ok_or_else(|| format!("cannot scan {source}: truncated PNG zTXt chunk {chunk_idx}"))?;
                if method != 0 {
                    return Err(format!("cannot scan {source}: unsupported PNG zTXt compression method {method} in chunk {chunk_idx}"));
                }
                let raw = inflate_zlib_bounded(cdata.get(nul + 2..).unwrap_or(&[]))
                    .map_err(|()| format!("cannot scan {source}: corrupt or oversized PNG zTXt chunk {chunk_idx}"))?;
                check_single_string_with_extra(source, chunk_idx, &latin1_to_string(&raw), PrismPolicy::Strict, true, &mut out);
            }
            b"iTXt" => check_png_itxt_chunk(source, chunk_idx, cdata, &mut out)?,
            _ => {}
        }
        pos = data_end + 4;
    }
    Ok(out)
}

fn check_png_itxt_chunk(source: &str, chunk_idx: usize, cdata: &[u8], out: &mut Vec<BrandHit>) -> Result<(), String> {
    let err = |m: &str| format!("cannot scan {source}: {m} PNG iTXt chunk {chunk_idx}");
    let nul1 = cdata.iter().position(|&b| b == 0).ok_or_else(|| err("malformed"))?;
    let key = cdata.get(..nul1).ok_or_else(|| err("malformed"))?;
    check_single_string_with_extra(source, chunk_idx, &latin1_to_string(key), PrismPolicy::Strict, true, out);
    let (&comp_flag, &comp_method) = (cdata.get(nul1 + 1).ok_or_else(|| err("truncated"))?, cdata.get(nul1 + 2).ok_or_else(|| err("truncated"))?);
    let rest_lang = cdata.get(nul1 + 3..).ok_or_else(|| err("truncated"))?;
    let nul2 = rest_lang.iter().position(|&b| b == 0).ok_or_else(|| err("malformed"))?;
    let rest_trans = rest_lang.get(nul2 + 1..).ok_or_else(|| err("truncated"))?;
    let nul3 = rest_trans.iter().position(|&b| b == 0).ok_or_else(|| err("malformed"))?;
    let trans_key = rest_trans.get(..nul3).ok_or_else(|| err("malformed"))?;
    check_single_string_with_extra(source, chunk_idx, &String::from_utf8_lossy(trans_key), PrismPolicy::Strict, true, out);
    let payload = rest_trans.get(nul3 + 1..).unwrap_or(&[]);
    let decoded = match (comp_flag, comp_method) {
        (0, _) => None,
        (1, 0) => Some(inflate_zlib_bounded(payload).map_err(|()| err("corrupt or oversized"))?),
        (1, m) => return Err(format!("cannot scan {source}: unsupported PNG iTXt compression method {m} in chunk {chunk_idx}")),
        (f, _) => return Err(format!("cannot scan {source}: invalid PNG iTXt compression flag {f} in chunk {chunk_idx}")),
    };
    check_single_string_with_extra(
        source,
        chunk_idx,
        &String::from_utf8_lossy(decoded.as_deref().unwrap_or(payload)),
        PrismPolicy::Strict,
        true,
        out,
    );
    Ok(())
}

pub(crate) fn check_icon_container_metadata_checked(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    let mut out = Vec::new();
    if bytes.starts_with(b"icns") && bytes.len() >= 8 {
        let total_len = read_u32_be(bytes, 4).ok_or_else(|| format!("cannot scan {source}: truncated ICNS header"))? as usize;
        if total_len < 8 || total_len > bytes.len() {
            return Err(format!("cannot scan {source}: truncated or invalid ICNS header length {total_len}"));
        }
        let (mut pos, mut chunk_idx) = (8usize, 0usize);
        while pos < total_len {
            let hdr = bytes.get(pos..pos + 8).ok_or_else(|| format!("cannot scan {source}: truncated ICNS chunk header at offset {pos}"))?;
            chunk_idx += 1;
            let len = read_u32_be(hdr, 4).ok_or_else(|| format!("cannot scan {source}: truncated ICNS chunk header at offset {pos}"))? as usize;
            if len < 8 || pos.checked_add(len).is_none_or(|end| end > total_len) {
                return Err(format!("cannot scan {source}: truncated or invalid ICNS chunk {chunk_idx}"));
            }
            let payload =
                bytes.get(pos + 8..pos + len).ok_or_else(|| format!("cannot scan {source}: truncated or invalid ICNS chunk {chunk_idx}"))?;
            if payload.starts_with(PNG_SIG) {
                out.extend(check_png_metadata_checked(&format!("{source}#icns_png{chunk_idx}"), payload)?);
            } else if let Some(tag_bytes) = hdr.get(..4)
                && matches!(tag_bytes, b"info" | b"name" | b"icnV")
            {
                let tag = String::from_utf8_lossy(tag_bytes);
                scan_binary_ascii_runs(&format!("{source}#icns_{tag}"), chunk_idx, payload, &mut out);
            }
            pos += len;
        }
        return Ok(out);
    }
    if bytes.len() >= 6 && matches!(bytes.get(..4), Some([0, 0, 1, 0] | [0, 0, 2, 0])) {
        let count = usize::from(read_u16_le(bytes, 4).ok_or_else(|| format!("cannot scan {source}: truncated ICO header"))?);
        let dir_end =
            count.checked_mul(16).and_then(|n| 6usize.checked_add(n)).ok_or_else(|| format!("cannot scan {source}: ICO directory overflow"))?;
        if count == 0 || dir_end > bytes.len() {
            return Err(format!("cannot scan {source}: truncated or empty ICO directory ({count} entries)"));
        }
        for idx in 0..count {
            let e = 6 + idx * 16;
            let img_size = read_u32_le(bytes, e + 8).ok_or_else(|| format!("cannot scan {source}: truncated ICO entry {}", idx + 1))? as usize;
            let img_off = read_u32_le(bytes, e + 12).ok_or_else(|| format!("cannot scan {source}: truncated ICO entry {}", idx + 1))? as usize;
            let img_end = img_off
                .checked_add(img_size)
                .filter(|&end| img_size > 0 && end <= bytes.len())
                .ok_or_else(|| format!("cannot scan {source}: truncated ICO entry {}", idx + 1))?;
            let payload = bytes.get(img_off..img_end).ok_or_else(|| format!("cannot scan {source}: truncated ICO entry {}", idx + 1))?;
            if payload.starts_with(PNG_SIG) {
                out.extend(check_png_metadata_checked(&format!("{source}#png{}", idx + 1), payload)?);
            }
        }
        return Ok(out);
    }
    Err(format!("cannot scan {source}: invalid ICO/ICNS container signature"))
}

pub(crate) fn check_gif_metadata_checked(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) || bytes.len() < 13 {
        return Err(format!("cannot scan {source}: invalid GIF magic signature"));
    }
    let Some(&packed) = bytes.get(10) else {
        return Err(format!("cannot scan {source}: invalid GIF magic signature"));
    };
    let gct_len = if (packed & 0x80) != 0 { 3usize * (1usize << ((packed & 0x07) + 1)) } else { 0 };
    let (mut out, mut pos, mut ext_idx) = (Vec::new(), 13usize.saturating_add(gct_len), 0usize);
    // CB-1138: fail closed on unknown or truncated blocks (as the PNG/WebP/ICO walkers do), and scan any
    // bytes after the trailer, so metadata past a malformed block is never skipped silently.
    let truncated = |what: &str| format!("cannot scan {source}: truncated GIF {what}");
    while let Some(&intro) = bytes.get(pos) {
        pos += 1;
        match intro {
            0x3B => {
                scan_binary_ascii_runs(&format!("{source}#gif_trailer"), 1, bytes.get(pos..).unwrap_or(&[]), &mut out);
                break;
            }
            0x21 => {
                let &label = bytes.get(pos).ok_or_else(|| truncated("extension label"))?;
                pos += 1;
                let data = read_gif_subblocks(bytes, &mut pos).ok_or_else(|| truncated("extension sub-block"))?;
                if matches!(label, 0xFE | 0xFF) {
                    ext_idx += 1;
                    check_single_string_with_extra(
                        &format!("{source}#gif_ext{ext_idx}"),
                        ext_idx,
                        &String::from_utf8_lossy(&data),
                        PrismPolicy::Strict,
                        true,
                        &mut out,
                    );
                }
            }
            0x2C => {
                let desc = bytes.get(pos..pos + 9).ok_or_else(|| truncated("image descriptor"))?;
                let &lct_packed = desc.get(8).ok_or_else(|| truncated("image descriptor"))?;
                let lct_len = if (lct_packed & 0x80) != 0 { 3usize * (1usize << ((lct_packed & 0x07) + 1)) } else { 0 };
                pos = pos.saturating_add(9).saturating_add(lct_len);
                if pos >= bytes.len() {
                    return Err(truncated("image data"));
                }
                pos += 1;
                read_gif_subblocks(bytes, &mut pos).ok_or_else(|| truncated("image sub-block"))?;
            }
            other => return Err(format!("cannot scan {source}: unrecognised GIF block 0x{other:02X} at byte {}", pos - 1)),
        }
    }
    Ok(out)
}

fn read_gif_subblocks(bytes: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    loop {
        let n = usize::from(*bytes.get(*pos)?);
        *pos += 1;
        if n == 0 {
            return Some(buf);
        }
        buf.extend_from_slice(bytes.get(*pos..*pos + n)?);
        *pos += n;
    }
}

pub(crate) fn check_raster_metadata_checked(source: &str, ext: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    match ext {
        "jpg" | "jpeg" => check_jpeg_metadata(source, bytes),
        "webp" => check_webp_metadata(source, bytes),
        "tif" | "tiff" => check_tiff_metadata(source, bytes),
        "avif" => {
            if bytes.get(4..8) != Some(b"ftyp") || !matches!(bytes.get(8..12), Some(b"avif" | b"avis")) {
                return Err(format!("cannot scan {source}: invalid AVIF/ISOBMFF magic signature"));
            }
            let mut out = Vec::new();
            scan_isobmff_boxes(source, bytes, bytes, 0, &mut out)?;
            Ok(out)
        }
        _ => Ok(Vec::new()),
    }
}

fn check_jpeg_metadata(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return Err(format!("cannot scan {source}: invalid JPEG magic signature"));
    }
    let (mut out, mut pos, mut seg_idx) = (Vec::new(), 2usize, 0usize);
    while pos < bytes.len() {
        while bytes.get(pos).is_some_and(|&b| b != 0xFF) {
            pos += 1;
        }
        while bytes.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let Some(&marker) = bytes.get(pos) else { break };
        pos += 1;
        // CB-1138: keep walking after SOS and EOI. The loop above skips entropy-coded bytes (`FF 00`
        // stuffing, RSTn), so COM/APPn segments between scans or after EOI are still inspected.
        if matches!(marker, 0x00 | 0x01 | 0xD0..=0xD9) {
            continue;
        }
        let seg_len =
            usize::from(read_u16_be(bytes, pos).ok_or_else(|| format!("cannot scan {source}: truncated JPEG segment length for 0x{marker:02X}"))?);
        if seg_len < 2 || pos.checked_add(seg_len).is_none_or(|end| end > bytes.len()) {
            return Err(format!("cannot scan {source}: truncated JPEG segment 0x{marker:02X}"));
        }
        if marker == 0xFE || (0xE1..=0xEF).contains(&marker) {
            seg_idx += 1;
            let payload = bytes.get(pos + 2..pos + seg_len).ok_or_else(|| format!("cannot scan {source}: truncated JPEG segment 0x{marker:02X}"))?;
            let seg_src = format!("{source}#jpeg_seg{seg_idx}");
            scan_metadata_blob(&seg_src, seg_idx, payload, &mut out);
            if let Some(tiff_bytes) = payload.strip_prefix(b"Exif\0\0")
                && tiff_bytes.len() >= 8
            {
                out.extend(check_tiff_metadata(&format!("{seg_src}_exif"), tiff_bytes)?);
            }
        }
        pos += seg_len;
    }
    Ok(out)
}

fn check_webp_metadata(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WEBP") {
        return Err(format!("cannot scan {source}: invalid WebP magic signature"));
    }
    let (mut out, mut pos, mut chunk_idx) = (Vec::new(), 12usize, 0usize);
    while let Some(hdr) = bytes.get(pos..pos + 8) {
        chunk_idx += 1;
        let Some(fourcc) = hdr.get(..4) else { break };
        let Some(chunk_len) = read_u32_le(hdr, 4).map(|n| n as usize) else { break };
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(chunk_len)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| format!("cannot scan {source}: truncated WebP chunk {chunk_idx}"))?;
        if matches!(fourcc, b"EXIF" | b"XMP " | b"ICCP") {
            let chunk = bytes.get(data_start..data_end).ok_or_else(|| format!("cannot scan {source}: truncated WebP chunk {chunk_idx}"))?;
            let chunk_src = format!("{source}#webp_{}", String::from_utf8_lossy(fourcc).trim());
            scan_metadata_blob(&chunk_src, chunk_idx, chunk, &mut out);
            if fourcc == b"EXIF" {
                let tiff = chunk.strip_prefix(b"Exif\0\0").unwrap_or(chunk);
                if tiff.starts_with(b"II\x2A\x00")
                    || tiff.starts_with(b"MM\x00\x2A")
                    || tiff.starts_with(b"II\x2B\x00")
                    || tiff.starts_with(b"MM\x00\x2B")
                {
                    out.extend(check_tiff_metadata(&format!("{chunk_src}_tiff"), tiff)?);
                }
            }
        }
        pos = data_end.saturating_add(chunk_len & 1);
    }
    Ok(out)
}

fn check_tiff_metadata(source: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    const MAX_TIFF_IFDS: usize = 64;
    const MAX_TIFF_ENTRIES: usize = 256;
    const MAX_TIFF_META_BYTES: u32 = 4 * 1024 * 1024;

    if bytes.starts_with(b"II\x2B\x00") || bytes.starts_with(b"MM\x00\x2B") {
        return Err(format!("cannot scan {source}: BigTIFF (version 43) is unsupported (failing closed)"));
    }
    let little = if bytes.starts_with(b"II\x2A\x00") {
        true
    } else if bytes.starts_with(b"MM\x00\x2A") {
        false
    } else {
        return Err(format!("cannot scan {source}: invalid TIFF magic signature"));
    };
    if bytes.len() < 8 {
        return Err(format!("cannot scan {source}: truncated TIFF header ({} bytes)", bytes.len()));
    }
    let mut out = Vec::new();
    let u16_at = |off: usize| -> Option<u16> { if little { read_u16_le(bytes, off) } else { read_u16_be(bytes, off) } };
    let u32_at = |off: usize| -> Option<u32> { if little { read_u32_le(bytes, off) } else { read_u32_be(bytes, off) } };
    let first_ifd = u32_at(4).ok_or_else(|| format!("cannot scan {source}: truncated TIFF header"))? as usize;
    let (mut queue, mut visited) = (vec![first_ifd], BTreeSet::new());
    while let Some(ifd) = queue.pop() {
        if ifd == 0 || !visited.insert(ifd) {
            continue;
        }
        if visited.len() > MAX_TIFF_IFDS {
            return Err(format!("cannot scan {source}: TIFF IFD count exceeds cap {MAX_TIFF_IFDS}"));
        }
        let count = usize::from(u16_at(ifd).ok_or_else(|| format!("cannot scan {source}: truncated TIFF IFD at offset {ifd}"))?);
        if count > MAX_TIFF_ENTRIES {
            return Err(format!("cannot scan {source}: TIFF IFD at offset {ifd} has {count} entries (exceeds cap {MAX_TIFF_ENTRIES})"));
        }
        let entries_bytes = count.checked_mul(12).ok_or_else(|| format!("cannot scan {source}: TIFF IFD size overflow at offset {ifd}"))?;
        let next_ifd_off = ifd
            .checked_add(2)
            .and_then(|v| v.checked_add(entries_bytes))
            .ok_or_else(|| format!("cannot scan {source}: TIFF IFD offset overflow at offset {ifd}"))?;
        let next = u32_at(next_ifd_off).ok_or_else(|| format!("cannot scan {source}: truncated TIFF IFD at offset {ifd}"))?;
        for idx in 0..count {
            let off = ifd + 2 + idx * 12;
            let (Some(tag), Some(ty), Some(cnt)) = (u16_at(off), u16_at(off + 2), u32_at(off + 4)) else {
                return Err(format!("cannot scan {source}: truncated TIFF IFD entry {idx} at offset {ifd}"));
            };
            if matches!(tag, 330 | 34665 | 34853 | 40965) && matches!(ty, 4 | 13) {
                if cnt == 0 || cnt > 16 {
                    return Err(format!("cannot scan {source}: unsupported TIFF sub-IFD count {cnt} for tag {tag}"));
                }
                let v = u32_at(off + 8).ok_or_else(|| format!("cannot scan {source}: truncated TIFF sub-IFD pointer for tag {tag}"))? as usize;
                if cnt == 1 {
                    queue.push(v);
                } else {
                    for k in 0..cnt as usize {
                        let ptr_off =
                            v.checked_add(k * 4).ok_or_else(|| format!("cannot scan {source}: TIFF sub-IFD offset overflow for tag {tag}"))?;
                        let sub = u32_at(ptr_off).ok_or_else(|| format!("cannot scan {source}: truncated TIFF sub-IFD table for tag {tag}"))?;
                        queue.push(sub as usize);
                    }
                }
                continue;
            }
            let is_meta = matches!(ty, 2 | 129)
                || matches!(tag, 270 | 271 | 272 | 305 | 315 | 700 | 33432 | 33723 | 37510 | 40091..=40095 | 42016 | 42032..=42037);
            if is_meta && cnt > 0 {
                if cnt > MAX_TIFF_META_BYTES {
                    return Err(format!("cannot scan {source}: TIFF metadata tag {tag} size {cnt} exceeds cap {MAX_TIFF_META_BYTES}"));
                }
                let byte_len = cnt as usize;
                let payload = if byte_len <= 4 {
                    bytes.get(off + 8..off + 8 + byte_len)
                } else {
                    u32_at(off + 8).and_then(|v| (v as usize).checked_add(byte_len).and_then(|e| bytes.get(v as usize..e)))
                }
                .ok_or_else(|| format!("cannot scan {source}: truncated TIFF metadata payload for tag {tag}"))?;
                scan_metadata_blob(&format!("{source}#tiff_tag{tag}"), usize::from(tag), payload, &mut out);
            }
        }
        if next != 0 {
            queue.push(next as usize);
        }
    }
    Ok(out)
}

type IsobmffBox<'a> = (&'a [u8; 4], &'a [u8]);

fn parse_isobmff_boxes<'a>(source: &str, bytes: &'a [u8]) -> Result<Vec<IsobmffBox<'a>>, String> {
    let (mut boxes, mut pos) = (Vec::new(), 0usize);
    while pos < bytes.len() {
        let hdr = bytes.get(pos..pos + 8).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF box header at offset {pos}"))?;
        let size32 = read_u32_be(hdr, 0).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF box header at offset {pos}"))? as usize;
        let box_type: &[u8; 4] =
            hdr.get(4..8).and_then(|s| s.try_into().ok()).ok_or_else(|| format!("cannot scan {source}: invalid ISOBMFF box header"))?;
        let (hdr_len, box_size) = if size32 == 0 {
            (8usize, bytes.len().saturating_sub(pos))
        } else if size32 == 1 {
            let ext_u64 = read_u64_be(bytes, pos + 8).ok_or_else(|| format!("cannot scan {source}: truncated 64-bit ISOBMFF box size"))?;
            let sz = usize::try_from(ext_u64).map_err(|_| format!("cannot scan {source}: oversized 64-bit ISOBMFF box size"))?;
            (16usize, sz)
        } else {
            (8usize, size32)
        };
        if box_size < hdr_len || pos.checked_add(box_size).is_none_or(|end| end > bytes.len()) {
            return Err(format!("cannot scan {source}: truncated or invalid ISOBMFF box `{}`", String::from_utf8_lossy(box_type)));
        }
        let body = bytes
            .get(pos + hdr_len..pos + box_size)
            .ok_or_else(|| format!("cannot scan {source}: truncated or invalid ISOBMFF box `{}`", String::from_utf8_lossy(box_type)))?;
        boxes.push((box_type, body));
        pos += box_size;
    }
    Ok(boxes)
}

fn read_be_uint(bytes: &[u8], pos: &mut usize, size: u8) -> Option<u64> {
    match size {
        0 => Some(0),
        4 => {
            let v = read_u32_be(bytes, *pos)?;
            *pos += 4;
            Some(u64::from(v))
        }
        8 => {
            let v = read_u64_be(bytes, *pos)?;
            *pos += 8;
            Some(v)
        }
        _ => None,
    }
}

fn parse_iinf_metadata_items(source: &str, iinf_body: &[u8]) -> Result<BTreeMap<u32, [u8; 4]>, String> {
    let mut items = BTreeMap::new();
    let &version = iinf_body.first().ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `iinf` box"))?;
    let children = iinf_body
        .get(if version == 0 { 6usize } else { 8usize }..)
        .ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `iinf` header"))?;
    for (btype, body) in parse_isobmff_boxes(source, children)? {
        if btype != b"infe" {
            continue;
        }
        let &ver = body.first().ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` box"))?;
        if ver < 2 {
            continue;
        }
        let (item_id, type_off) = if ver == 2 {
            let h = body.get(4..12).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` v2"))?;
            let id = read_u16_be(h, 0).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` v2"))?;
            (u32::from(id), 8usize)
        } else {
            let h = body.get(4..14).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` v3"))?;
            let id = read_u32_be(h, 0).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` v3"))?;
            (id, 10usize)
        };
        let itype: [u8; 4] = body
            .get(type_off..type_off + 4)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `infe` item_type"))?;
        if matches!(&itype, b"Exif" | b"mime" | b"uri ") {
            items.insert(item_id, itype);
        }
    }
    Ok(items)
}

fn scan_iloc_metadata_items(
    source: &str,
    iloc: &[u8],
    meta_items: &BTreeMap<u32, [u8; 4]>,
    full_file: &[u8],
    idat_body: Option<&[u8]>,
    out: &mut Vec<BrandHit>,
) -> Result<(), String> {
    const MAX_ILOC_ITEMS: u32 = 4096;
    const MAX_ILOC_EXTENTS: usize = 65_536;
    const MAX_ILOC_ITEM_BYTES: usize = 16 * 1024 * 1024;
    let err = |m: &str| format!("cannot scan {source}: {m}");
    let [ver, _, _, _, b4, b5, _, _] = iloc.get(..8).and_then(|s| <[u8; 8]>::try_from(s).ok()).ok_or_else(|| err("truncated ISOBMFF `iloc` box"))?;
    let (off_sz, len_sz, base_sz) = ((b4 >> 4) & 0xF, b4 & 0xF, (b5 >> 4) & 0xF);
    let idx_sz = if ver == 1 || ver == 2 { b5 & 0xF } else { 0 };
    if ![off_sz, len_sz, base_sz, idx_sz].iter().all(|s| matches!(s, 0 | 4 | 8)) {
        return Err(err("invalid ISOBMFF `iloc` field sizes"));
    }
    let (per_ext_bytes, mut total_extents, mut pos) = (usize::from(idx_sz) + usize::from(off_sz) + usize::from(len_sz), 0usize, 6usize);
    let take_u = |p: &mut usize, is32: bool, what: &str| -> Result<u32, String> {
        let val = if is32 { read_u32_be(iloc, *p) } else { read_u16_be(iloc, *p).map(u32::from) }
            .ok_or_else(|| err(&format!("truncated `iloc` {what}")))?;
        *p += if is32 { 4 } else { 2 };
        Ok(val)
    };
    let item_count = take_u(&mut pos, ver >= 2, "item_count")?;
    if item_count > MAX_ILOC_ITEMS {
        return Err(err(&format!("ISOBMFF `iloc` item_count {item_count} exceeds limit {MAX_ILOC_ITEMS}")));
    }
    for _ in 0..item_count {
        let item_id = take_u(&mut pos, ver >= 2, "item_id")?;
        let method = if ver == 1 || ver == 2 { take_u(&mut pos, false, "method")? & 0xF } else { 0 };
        let _ = take_u(&mut pos, false, "data_reference_index")?;
        let base_off = read_be_uint(iloc, &mut pos, base_sz).ok_or_else(|| err("truncated `iloc` base_offset"))?;
        let ext_cnt = take_u(&mut pos, false, "extent_count")? as usize;
        total_extents = total_extents.saturating_add(ext_cnt);
        if total_extents > MAX_ILOC_EXTENTS {
            return Err(err(&format!("ISOBMFF `iloc` total extent_count {total_extents} exceeds limit {MAX_ILOC_EXTENTS}")));
        }
        if ext_cnt.checked_mul(per_ext_bytes).is_none_or(|need| need > iloc.len().saturating_sub(pos)) {
            return Err(err(&format!("truncated ISOBMFF `iloc` extent table for item {item_id}")));
        }
        let wanted = meta_items.get(&item_id).copied();
        let backing = match (wanted.is_some(), method) {
            (false, _) => None,
            (true, 0) => Some(full_file),
            (true, 1) => Some(idat_body.ok_or_else(|| err("`iloc` references missing `idat` box"))?),
            (true, other) => return Err(err(&format!("unsupported ISOBMFF `iloc` construction_method {other} for item {item_id}"))),
        };
        let mut payload = Vec::new();
        for _ in 0..ext_cnt {
            if ver == 1 || ver == 2 {
                read_be_uint(iloc, &mut pos, idx_sz).ok_or_else(|| err("truncated `iloc` extent_index"))?;
            }
            let ext_off = read_be_uint(iloc, &mut pos, off_sz).ok_or_else(|| err("truncated `iloc` extent_offset"))?;
            let ext_len = read_be_uint(iloc, &mut pos, len_sz).ok_or_else(|| err("truncated `iloc` extent_length"))?;
            if let Some(bk) = backing {
                let abs_off = base_off.checked_add(ext_off).and_then(|v| usize::try_from(v).ok()).ok_or_else(|| err("`iloc` offset overflow"))?;
                if abs_off > bk.len() {
                    return Err(err(&format!("out-of-bounds ISOBMFF `iloc` offset for item {item_id}")));
                }
                let end = if len_sz == 0 || ext_len == 0 {
                    bk.len()
                } else {
                    let len = usize::try_from(ext_len).map_err(|_| err("`iloc` extent too large"))?;
                    abs_off
                        .checked_add(len)
                        .filter(|&e| e <= bk.len())
                        .ok_or_else(|| err(&format!("out-of-bounds ISOBMFF `iloc` extent for item {item_id}")))?
                };
                if payload.len().saturating_add(end - abs_off) > MAX_ILOC_ITEM_BYTES {
                    return Err(err(&format!("ISOBMFF `iloc` item {item_id} exceeds {MAX_ILOC_ITEM_BYTES} B limit")));
                }
                let seg = bk.get(abs_off..end).ok_or_else(|| err(&format!("out-of-bounds ISOBMFF `iloc` extent for item {item_id}")))?;
                payload.extend_from_slice(seg);
            }
        }
        if let Some(itype) = wanted
            && !payload.is_empty()
        {
            let item_src = format!("{source}#avif_item{item_id}");
            scan_metadata_blob(&item_src, item_id as usize, &payload, out);
            if &itype == b"Exif"
                && let Some(tiff_off) = read_u32_be(&payload, 0).map(|n| n as usize)
                && let Some(tiff_bytes) = 4usize.checked_add(tiff_off).and_then(|s| payload.get(s..))
                && tiff_bytes.len() >= 8
            {
                out.extend(check_tiff_metadata(&format!("{item_src}_exif"), tiff_bytes)?);
            }
        }
    }
    Ok(())
}

fn scan_isobmff_boxes(source: &str, full_file: &[u8], bytes: &[u8], depth: usize, out: &mut Vec<BrandHit>) -> Result<(), String> {
    if depth >= 4 {
        return Ok(());
    }
    for (idx, (box_type, body)) in parse_isobmff_boxes(source, bytes)?.into_iter().enumerate() {
        let box_idx = idx + 1;
        match box_type {
            b"meta" => {
                let children = body.get(4..).ok_or_else(|| format!("cannot scan {source}: truncated ISOBMFF `meta` box"))?;
                let child_boxes = parse_isobmff_boxes(source, children)?;
                let (mut iinf, mut iloc, mut idat) = (BTreeMap::new(), None, None);
                for (ct, cb) in &child_boxes {
                    match *ct {
                        b"iinf" => iinf.extend(parse_iinf_metadata_items(source, cb)?),
                        b"iloc" => iloc = Some(cb),
                        b"idat" => idat = Some(cb),
                        _ => {}
                    }
                }
                if !iinf.is_empty()
                    && let Some(il) = iloc
                {
                    scan_iloc_metadata_items(source, il, &iinf, full_file, idat.copied(), out)?;
                }
                scan_isobmff_boxes(source, full_file, children, depth + 1, out)?;
            }
            b"udta" | b"ilst" | b"iprp" | b"ipco" => scan_isobmff_boxes(source, full_file, body, depth + 1, out)?,
            b"xml " | b"bxml" | b"uuid" | b"Exif" | b"idat" | b"data" => {
                scan_metadata_blob(&format!("{source}#avif_{}", String::from_utf8_lossy(box_type).trim()), box_idx, body, out);
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn try_scan_doc_binary_metadata(
    path: &str,
    ext: &str,
    bytes: &[u8],
    allow_packaged: bool,
    hits: &mut Vec<BrandHit>,
) -> Result<bool, String> {
    let effective = match ext {
        "png" | "ico" | "icns" | "gif" | "jpg" | "jpeg" | "webp" | "tif" | "tiff" | "avif" | "pdf" | "svgz" => Some(ext),
        _ if is_macos_ds_store(path, bytes) => Some("ds_store"),
        _ => detect_binary_asset_magic(bytes).or_else(|| (bytes.starts_with(&[0x1F, 0x8B]) && is_binary_asset_ext(path)).then_some("svgz")),
    };
    let Some(kind) = effective else {
        return Ok(false);
    };
    match kind {
        "png" => hits.extend(check_png_metadata_checked(path, bytes)?),
        "ico" | "icns" => hits.extend(check_icon_container_metadata_checked(path, bytes)?),
        "gif" => hits.extend(check_gif_metadata_checked(path, bytes)?),
        "jpg" | "jpeg" | "webp" | "tif" | "tiff" | "avif" => hits.extend(check_raster_metadata_checked(path, kind, bytes)?),
        "pdf" => hits.extend(check_pdf_metadata_checked(path, bytes)?),
        "ds_store" => {
            let from = hits.len();
            visit_ascii_runs_with_nul_fallback(bytes, 3, |run| scan_strict_label_words(path, run, allow_packaged, hits));
            dedup_tail_hits(hits, from);
        }
        "svgz" => {
            let raw = inflate_gzip_bounded(bytes).map_err(|()| format!("cannot scan {path}: corrupt or oversized .svgz gzip payload"))?;
            let svg = decode_text_or_skip(path, &raw, true)?
                .ok_or_else(|| format!("cannot scan {path}: .svgz payload is not valid UTF-8/UTF-16 SVG text"))?;
            let from = hits.len();
            scan_suite_lines_with_scope(path, &svg, allow_packaged, hits);
            hits.extend(check_svg_metadata_checked(path, &svg)?);
            dedup_tail_hits(hits, from);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

pub(crate) fn scan_binary_or_svg_asset_metadata_checked(display_path: &str, bytes: &[u8]) -> Result<Vec<BrandHit>, String> {
    let ext = lower_ext(display_path);
    if ext == "svg" {
        let svg = decode_utf8_or_utf16(bytes).ok().flatten().ok_or_else(|| format!("{display_path}: invalid UTF-8/UTF-16 in SVG"))?;
        return check_svg_metadata_checked(display_path, &svg);
    }
    let mut hits = Vec::new();
    let _ = try_scan_doc_binary_metadata(display_path, &ext, bytes, true, &mut hits)?;
    Ok(hits)
}
