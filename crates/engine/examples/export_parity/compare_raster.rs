//! Raster image comparators for PNG, TIFF, JPEG, and `pdftoppm` RGBA pages.

use super::manifest::ComparisonMetrics;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterKind {
    Png,
    Tiff,
    Jpeg,
}

fn read_be_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let s = bytes.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?]))
}

fn read_u16_endian(bytes: &[u8], off: usize, le: bool) -> Option<u16> {
    let s = bytes.get(off..off.checked_add(2)?)?;
    let arr = [*s.first()?, *s.get(1)?];
    Some(if le { u16::from_le_bytes(arr) } else { u16::from_be_bytes(arr) })
}

fn read_u32_endian(bytes: &[u8], off: usize, le: bool) -> Option<u32> {
    let s = bytes.get(off..off.checked_add(4)?)?;
    let arr = [*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?];
    Some(if le { u32::from_le_bytes(arr) } else { u32::from_be_bytes(arr) })
}

/// Extract PNG `pHYs` chunk `(ppu_x, ppu_y, unit_specifier)` if present.
fn extract_png_phys(bytes: &[u8]) -> Option<(u32, u32, u8)> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let mut pos = 8usize;
    while pos + 12 <= bytes.len() {
        let len = read_be_u32(bytes, pos)? as usize;
        let kind = bytes.get(pos + 4..pos + 8)?;
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end + 4 > bytes.len() {
            break;
        }
        if kind == b"pHYs" && len == 9 {
            let x = read_be_u32(bytes, data_start)?;
            let y = read_be_u32(bytes, data_start + 4)?;
            let unit = *bytes.get(data_start + 8)?;
            return Some((x, y, unit));
        }
        if kind == b"IEND" {
            break;
        }
        pos = data_end + 4;
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TiffResolution {
    x_res: Option<(u32, u32)>,
    y_res: Option<(u32, u32)>,
    res_unit: Option<u16>,
}

/// Extract TIFF IFD0 resolution tags `(x_res, y_res, res_unit)`.
fn extract_tiff_dpi(bytes: &[u8]) -> Option<TiffResolution> {
    let header = bytes.get(..8)?;
    let le = match header.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    if read_u16_endian(bytes, 2, le)? != 42 {
        return None;
    }
    let ifd_off = read_u32_endian(bytes, 4, le)? as usize;
    let count = usize::from(read_u16_endian(bytes, ifd_off, le)?);
    let mut x_res = None;
    let mut y_res = None;
    let mut res_unit = None;

    for i in 0..count {
        let entry_off = ifd_off.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
        let tag = read_u16_endian(bytes, entry_off, le)?;
        let field_type = read_u16_endian(bytes, entry_off + 2, le)?;
        let val_or_off = read_u32_endian(bytes, entry_off + 8, le)?;
        match tag {
            282 if field_type == 5 => {
                let off = val_or_off as usize;
                let num = read_u32_endian(bytes, off, le)?;
                let den = read_u32_endian(bytes, off + 4, le)?;
                x_res = Some((num, den));
            }
            283 if field_type == 5 => {
                let off = val_or_off as usize;
                let num = read_u32_endian(bytes, off, le)?;
                let den = read_u32_endian(bytes, off + 4, le)?;
                y_res = Some((num, den));
            }
            296 if field_type == 3 => {
                let unit = read_u16_endian(bytes, entry_off + 8, le)?;
                res_unit = Some(unit);
            }
            _ => {}
        }
    }
    Some(TiffResolution { x_res, y_res, res_unit })
}

pub fn compare_rgba_images_with_mae(
    base_rgba: &image::RgbaImage,
    cand_rgba: &image::RgbaImage,
    max_channel_tol: u8,
    max_mae: f64,
    label: &str,
    metrics: &mut ComparisonMetrics,
) -> Result<(), String> {
    if base_rgba.dimensions() != cand_rgba.dimensions() {
        return Err(format!(
            "{label}: dimensions differ (baseline {:?} vs candidate {:?})",
            base_rgba.dimensions(),
            cand_rgba.dimensions()
        ));
    }
    let base_raw = base_rgba.as_raw();
    let cand_raw = cand_rgba.as_raw();
    let mut max_diff: u8 = 0;
    let mut sum_abs: u64 = 0;
    let mut first_exceed: Option<String> = None;

    for (idx, (&b, &c)) in base_raw.iter().zip(cand_raw.iter()).enumerate() {
        let diff = b.abs_diff(c);
        if diff > max_diff {
            max_diff = diff;
        }
        sum_abs = sum_abs.saturating_add(u64::from(diff));
        if diff > max_channel_tol && first_exceed.is_none() {
            let px_idx = idx / 4;
            let ch = idx % 4;
            let w = base_rgba.width().max(1) as usize;
            let x = px_idx % w;
            let y = px_idx / w;
            first_exceed = Some(format!(
                "{label}: pixel ({x},{y}) channel {ch} diff {diff} exceeds tolerance {max_channel_tol} (baseline {b} vs candidate {c})"
            ));
        }
    }
    metrics.record_pixel_delta(max_diff);

    if let Some(msg) = first_exceed {
        return Err(msg);
    }

    let channel_count = base_raw.len().max(1) as f64;
    let mae = (sum_abs as f64) / channel_count;
    if mae > max_mae {
        return Err(format!("{label}: RGBA MAE {mae:.6} exceeds tolerance {max_mae}"));
    }
    Ok(())
}

pub fn compare_raster_bytes(
    kind: RasterKind,
    baseline: &[u8],
    candidate: &[u8],
    metrics: &mut ComparisonMetrics,
) -> Result<(), String> {
    let base_img = image::load_from_memory(baseline).map_err(|e| format!("failed to decode baseline {kind:?}: {e}"))?;
    let cand_img = image::load_from_memory(candidate).map_err(|e| format!("failed to decode candidate {kind:?}: {e}"))?;

    if base_img.width() != cand_img.width() || base_img.height() != cand_img.height() {
        return Err(format!(
            "{kind:?} dimensions differ: baseline {}x{} vs candidate {}x{}",
            base_img.width(),
            base_img.height(),
            cand_img.width(),
            cand_img.height()
        ));
    }

    match kind {
        RasterKind::Png | RasterKind::Tiff => {
            if base_img.color() != cand_img.color() {
                return Err(format!(
                    "{kind:?} color type differs: baseline {:?} vs candidate {:?}",
                    base_img.color(),
                    cand_img.color()
                ));
            }
            if kind == RasterKind::Png {
                let b_dpi = extract_png_phys(baseline);
                let c_dpi = extract_png_phys(candidate);
                if b_dpi != c_dpi {
                    return Err(format!("PNG pHYs DPI metadata differs: baseline {b_dpi:?} vs candidate {c_dpi:?}"));
                }
            } else {
                let b_dpi = extract_tiff_dpi(baseline);
                let c_dpi = extract_tiff_dpi(candidate);
                if b_dpi != c_dpi {
                    return Err(format!("TIFF resolution metadata differs: baseline {b_dpi:?} vs candidate {c_dpi:?}"));
                }
            }

            let base_rgba = base_img.to_rgba8();
            let cand_rgba = cand_img.to_rgba8();
            let w = base_rgba.width().max(1) as usize;
            let total_pixels = (base_rgba.width() as usize).saturating_mul(base_rgba.height() as usize).max(1);
            let mut max_diff: u8 = 0;
            let mut diff_pixels: usize = 0;
            let mut first_exceed: Option<String> = None;

            for (px_idx, (bp, cp)) in base_rgba.pixels().zip(cand_rgba.pixels()).enumerate() {
                let mut px_max: u8 = 0;
                for ch in 0..4 {
                    let b = bp.0.get(ch).copied().unwrap_or(0);
                    let c = cp.0.get(ch).copied().unwrap_or(0);
                    let d = b.abs_diff(c);
                    if d > px_max {
                        px_max = d;
                    }
                    if d > 1 && first_exceed.is_none() {
                        let x = px_idx % w;
                        let y = px_idx / w;
                        first_exceed = Some(format!(
                            "{kind:?} pixel ({x},{y}) channel {ch} diff {d} > 1 (baseline {b} vs candidate {c})"
                        ));
                    }
                }
                if px_max > 0 {
                    diff_pixels += 1;
                }
                if px_max > max_diff {
                    max_diff = px_max;
                }
            }
            metrics.record_pixel_delta(max_diff);

            if let Some(msg) = first_exceed {
                return Err(msg);
            }
            let diff_ratio_pct = (diff_pixels as f64) * 100.0 / (total_pixels as f64);
            if diff_ratio_pct > 0.1 {
                return Err(format!(
                    "{kind:?} differing pixels {diff_pixels}/{total_pixels} ({diff_ratio_pct:.4}%) exceeds 0.1% tolerance"
                ));
            }
            Ok(())
        }
        RasterKind::Jpeg => {
            let base_rgb = base_img.to_rgb8();
            let cand_rgb = cand_img.to_rgb8();
            let w = base_rgb.width().max(1) as usize;
            let mut max_diff: u8 = 0;
            let mut sum_sq: f64 = 0.0;
            let mut first_exceed: Option<String> = None;

            for (idx, (&b, &c)) in base_rgb.as_raw().iter().zip(cand_rgb.as_raw().iter()).enumerate() {
                let d = b.abs_diff(c);
                if d > max_diff {
                    max_diff = d;
                }
                let df = f64::from(d);
                sum_sq += df * df;
                if d > 2 && first_exceed.is_none() {
                    let px_idx = idx / 3;
                    let ch = idx % 3;
                    let x = px_idx % w;
                    let y = px_idx / w;
                    first_exceed = Some(format!(
                        "JPEG pixel ({x},{y}) channel {ch} diff {d} > 2 (baseline {b} vs candidate {c})"
                    ));
                }
            }
            metrics.record_pixel_delta(max_diff);

            if let Some(msg) = first_exceed {
                return Err(msg);
            }
            let mse = sum_sq / (base_rgb.as_raw().len().max(1) as f64);
            if mse > 0.0 {
                let psnr = 10.0 * ((255.0_f64 * 255.0_f64) / mse).log10();
                if psnr < 55.0 {
                    return Err(format!("JPEG PSNR {psnr:.2} dB is below 55.0 dB threshold"));
                }
            }
            Ok(())
        }
    }
}
