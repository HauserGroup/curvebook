//! Windows Enhanced Metafile (EMF) binary record comparator.

use super::manifest::ComparisonMetrics;

const EMR_HEADER: u32 = 1;
const EMR_POLYBEZIERTO: u32 = 5;
const EMR_MOVETOEX: u32 = 27;
const EMR_INTERSECTCLIPRECT: u32 = 30;
const EMR_LINETO: u32 = 54;
const EMR_EXTCREATEFONTINDIRECTW: u32 = 82;
const EMR_EXTTEXTOUTW: u32 = 84;
const EMR_COORD_TOL: i64 = 1;

#[derive(Debug, Clone)]
struct EmfRecord<'a> {
    rec_type: u32,
    data: &'a [u8],
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let s = bytes.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?]))
}

fn read_i32_le(bytes: &[u8], off: usize) -> Option<i32> {
    let s = bytes.get(off..off.checked_add(4)?)?;
    Some(i32::from_le_bytes([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?]))
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let s = bytes.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([*s.first()?, *s.get(1)?]))
}

fn parse_emf_records(bytes: &[u8]) -> Result<Vec<EmfRecord<'_>>, String> {
    let mut records = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let Some(rec_type) = read_u32_le(bytes, pos) else {
            return Err(format!("truncated EMF record header at offset {pos}"));
        };
        let Some(rec_size) = read_u32_le(bytes, pos + 4) else {
            return Err(format!("truncated EMF record size at offset {pos}"));
        };
        let size = rec_size as usize;
        if size < 8 || !size.is_multiple_of(4) || pos.checked_add(size).is_none_or(|end| end > bytes.len()) {
            return Err(format!("invalid EMF record size {size} for type {rec_type} at offset {pos}"));
        }
        let data = bytes.get(pos..pos + size).ok_or_else(|| format!("out of bounds EMF record at {pos}"))?;
        records.push(EmfRecord { rec_type, data });
        pos += size;
    }
    if records.is_empty() || records.first().map(|r| r.rec_type) != Some(EMR_HEADER) {
        return Err(String::from("EMF stream does not start with EMR_HEADER"));
    }
    Ok(records)
}

fn decode_utf16_nul_terminated(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    let mut off = 0usize;
    while off + 2 <= bytes.len() {
        let u = read_u16_le(bytes, off).unwrap_or(0);
        if u == 0 {
            break;
        }
        units.push(u);
        off += 2;
    }
    String::from_utf16_lossy(&units)
}

fn extract_font_family(rec: &EmfRecord<'_>) -> Result<String, String> {
    // EMR_EXTCREATEFONTINDIRECTW: 8-byte header + 4-byte handle + 28-byte LOGFONTW fields -> lfFaceName[32] at offset 40..104
    let slice = rec
        .data
        .get(40..104)
        .ok_or_else(|| format!("EMR_EXTCREATEFONTINDIRECTW too short ({} bytes)", rec.data.len()))?;
    Ok(decode_utf16_nul_terminated(slice))
}

fn extract_exttextoutw(rec: &EmfRecord<'_>) -> Result<(i32, i32, String), String> {
    // 8-byte header + 16-byte rclBounds + 4-byte iGraphicsMode + 8-byte ex/eyScale = 36 bytes before EMRTEXT
    // EMRTEXT: ptlReference (x: i32 @ 36, y: i32 @ 40), nChars (u32 @ 44), offString (u32 @ 48)
    let x = read_i32_le(rec.data, 36).ok_or("truncated EMR_EXTTEXTOUTW x")?;
    let y = read_i32_le(rec.data, 40).ok_or("truncated EMR_EXTTEXTOUTW y")?;
    let n_chars = read_u32_le(rec.data, 44).ok_or("truncated EMR_EXTTEXTOUTW nChars")? as usize;
    let off_string = read_u32_le(rec.data, 48).ok_or("truncated EMR_EXTTEXTOUTW offString")? as usize;
    let byte_len = n_chars.saturating_mul(2);
    let slice = rec
        .data
        .get(off_string..off_string.saturating_add(byte_len))
        .ok_or_else(|| format!("EMR_EXTTEXTOUTW string slice out of bounds (off={off_string}, chars={n_chars})"))?;
    let mut units = Vec::with_capacity(n_chars);
    for i in 0..n_chars {
        units.push(read_u16_le(slice, i * 2).unwrap_or(0));
    }
    Ok((x, y, String::from_utf16_lossy(&units)))
}

fn check_i32_pair(
    idx: usize,
    label: &str,
    a: i32,
    b: i32,
    metrics: &mut ComparisonMetrics,
) -> Result<(), String> {
    let delta = (i64::from(a) - i64::from(b)).abs();
    metrics.record_coord_delta(delta as f64);
    if delta > EMR_COORD_TOL {
        return Err(format!(
            "EMF record[{idx}] {label} coordinate delta {delta} > {EMR_COORD_TOL} (baseline {a} vs candidate {b})"
        ));
    }
    Ok(())
}

pub fn compare_emf_bytes(
    baseline: &[u8],
    candidate: &[u8],
    metrics: &mut ComparisonMetrics,
) -> Result<(), String> {
    let base_recs = parse_emf_records(baseline)?;
    let cand_recs = parse_emf_records(candidate)?;

    let min_len = base_recs.len().min(cand_recs.len());
    for idx in 0..min_len {
        let Some(br) = base_recs.get(idx) else {
            continue;
        };
        let Some(cr) = cand_recs.get(idx) else {
            continue;
        };
        if br.rec_type != cr.rec_type {
            return Err(format!(
                "EMF record type sequence mismatch at record[{idx}]: baseline type {} vs candidate type {}",
                br.rec_type, cr.rec_type
            ));
        }

        match br.rec_type {
            EMR_EXTCREATEFONTINDIRECTW => {
                let bf = extract_font_family(br)?;
                let cf = extract_font_family(cr)?;
                if bf != "Arial" || cf != "Arial" {
                    return Err(format!(
                        "EMF record[{idx}] font family must be \"Arial\" (baseline {bf:?}, candidate {cf:?})"
                    ));
                }
                if bf != cf {
                    return Err(format!("EMF record[{idx}] font family differs: baseline {bf:?} vs candidate {cf:?}"));
                }
            }
            EMR_EXTTEXTOUTW => {
                let (bx, by, bs) = extract_exttextoutw(br)?;
                let (cx, cy, cs) = extract_exttextoutw(cr)?;
                if bs != cs {
                    return Err(format!("EMF record[{idx}] text string differs: baseline {bs:?} vs candidate {cs:?}"));
                }
                check_i32_pair(idx, "EXTTEXTOUTW.x", bx, cx, metrics)?;
                check_i32_pair(idx, "EXTTEXTOUTW.y", by, cy, metrics)?;
            }
            EMR_MOVETOEX | EMR_LINETO => {
                if let (Some(bx), Some(by), Some(cx), Some(cy)) =
                    (read_i32_le(br.data, 8), read_i32_le(br.data, 12), read_i32_le(cr.data, 8), read_i32_le(cr.data, 12))
                {
                    check_i32_pair(idx, "point.x", bx, cx, metrics)?;
                    check_i32_pair(idx, "point.y", by, cy, metrics)?;
                }
            }
            EMR_INTERSECTCLIPRECT => {
                for (c_idx, off) in [8usize, 12, 16, 20].into_iter().enumerate() {
                    if let (Some(bv), Some(cv)) = (read_i32_le(br.data, off), read_i32_le(cr.data, off)) {
                        check_i32_pair(idx, &format!("clip[{c_idx}]"), bv, cv, metrics)?;
                    }
                }
            }
            EMR_POLYBEZIERTO => {
                let b_count = read_u32_le(br.data, 24).unwrap_or(0) as usize;
                let c_count = read_u32_le(cr.data, 24).unwrap_or(0) as usize;
                if b_count != c_count {
                    return Err(format!("EMF record[{idx}] POLYBEZIERTO point count differs: baseline {b_count} vs candidate {c_count}"));
                }
                for p in 0..b_count {
                    let off = 28 + p * 8;
                    if let (Some(bx), Some(by), Some(cx), Some(cy)) =
                        (read_i32_le(br.data, off), read_i32_le(br.data, off + 4), read_i32_le(cr.data, off), read_i32_le(cr.data, off + 4))
                    {
                        check_i32_pair(idx, &format!("bezier[{p}].x"), bx, cx, metrics)?;
                        check_i32_pair(idx, &format!("bezier[{p}].y"), by, cy, metrics)?;
                    }
                }
            }
            _ => {}
        }
    }

    if base_recs.len() != cand_recs.len() {
        return Err(format!(
            "EMF record count differs: baseline {} vs candidate {}",
            base_recs.len(),
            cand_recs.len()
        ));
    }

    Ok(())
}
