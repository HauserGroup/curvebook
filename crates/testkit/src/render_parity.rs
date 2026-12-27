//! Perceptual CIEDE2000 ($\Delta E_{00}$) render-parity diffing for RGBA8 raster outputs.
//!
//! # References
//! - Sharma, G., Wu, W., & Dalal, E. N. (2005). *The CIEDE2000 color-difference formula:
//!   Implementation notes, supplementary test data, and mathematical observations*.
//!   Color Research & Application, 30(1), 21–30. <https://doi.org/10.1002/col.20070>
//! - IEC 61966-2-1:1999. *Multimedia systems and equipment — Colour measurement and
//!   management — Part 2-1: Colour management — Default RGB colour space — sRGB*.
//! - CIE 15:2004 / ISO 11664-4:2008. *CIE 1976 $L^*a^*b^*$ colour space* (D65 $2^\circ$
//!   standard illuminant reference white $X_n = 0.95047$, $Y_n = 1.00000$, $Z_n = 1.08883$).
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

/// CIE D65 $2^\circ$ standard illuminant reference white point (IEC 61966-2-1).
const D65_XN: f64 = 0.950_47;
const D65_YN: f64 = 1.000_00;
const D65_ZN: f64 = 1.088_83;

/// CIE 1976 $L^*a^*b^*$ transfer threshold $\epsilon = (6 / 29)^3 = 216 / 24389$.
const LAB_EPSILON: f64 = 216.0 / 24_389.0;

/// CIE 1976 $L^*a^*b^*$ linear slope factor $\frac{1}{3}(29 / 6)^2 = 841 / 108$.
const LAB_LINEAR_SLOPE: f64 = 841.0 / 108.0;

/// CIE 1976 $L^*a^*b^*$ linear offset $4 / 29$.
const LAB_LINEAR_OFFSET: f64 = 4.0 / 29.0;

/// $25^7 = 6\,103\,515\,625$ used in CIEDE2000 $G$ and $R_C$ terms (Sharma et al. 2005, Eqs. 4 & 19).
const POW_25_7: f64 = 6_103_515_625.0;

/// Tolerance thresholds for [`compare_rgba8_renders`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderParityTolerance {
    /// Maximum allowed single-pixel CIEDE2000 $\Delta E_{00}$ across the entire image.
    pub max_delta_e: f64,
    /// Maximum allowed fraction of pixels (`0.0..=1.0`) whose $\Delta E_{00}$ strictly exceeds
    /// [`Self::pixel_delta_e_threshold`].
    pub max_exceeding_fraction: f64,
    /// Per-pixel $\Delta E_{00}$ threshold above which a pixel is counted in `exceeding_pixels`.
    pub pixel_delta_e_threshold: f64,
}

/// Perceptual diff summary returned by [`compare_rgba8_renders`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderParityReport {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Largest single-pixel CIEDE2000 $\Delta E_{00}$ observed.
    pub max_delta_e: f64,
    /// Arithmetic mean of per-pixel CIEDE2000 $\Delta E_{00}$ across all pixels.
    pub mean_delta_e: f64,
    /// `(x, y)` coordinates of the pixel that achieved [`Self::max_delta_e`].
    pub worst_pixel: (u32, u32),
    /// Number of pixels whose $\Delta E_{00}$ strictly exceeded `pixel_delta_e_threshold`.
    pub exceeding_pixels: u64,
    /// Total pixel count (`width * height`).
    pub total_pixels: u64,
}

/// Convert an sRGB channel in `[0.0, 1.0]` to linear light per IEC 61966-2-1.
#[inline]
fn srgb_channel_to_linear(c: f64) -> f64 {
    if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// CIE 1976 $f(t)$ transfer function for $L^*a^*b^*$.
#[inline]
fn lab_f(t: f64) -> f64 {
    if t > LAB_EPSILON { t.cbrt() } else { LAB_LINEAR_SLOPE * t + LAB_LINEAR_OFFSET }
}

/// Convert normalized sRGB `[r, g, b]` in `[0.0, 1.0]` to CIE 1976 $L^*a^*b^*$ (D65).
fn srgb_norm_to_lab(r: f64, g: f64, b: f64) -> [f64; 3] {
    let rl = srgb_channel_to_linear(r);
    let gl = srgb_channel_to_linear(g);
    let bl = srgb_channel_to_linear(b);

    // IEC 61966-2-1 sRGB -> CIE XYZ (D65) matrix.
    let x = 0.412_456_4 * rl + 0.357_576_1 * gl + 0.180_437_5 * bl;
    let y = 0.212_672_9 * rl + 0.715_152_2 * gl + 0.072_175_0 * bl;
    let z = 0.019_333_9 * rl + 0.119_192_0 * gl + 0.950_304_1 * bl;

    let fx = lab_f(x / D65_XN);
    let fy = lab_f(y / D65_YN);
    let fz = lab_f(z / D65_ZN);

    let l_star = 116.0 * fy - 16.0;
    let a_star = 500.0 * (fx - fy);
    let b_star = 200.0 * (fy - fz);
    [l_star, a_star, b_star]
}

/// Alpha-composite an unpremultiplied RGBA8 pixel over opaque white paper `(1.0, 1.0, 1.0)`
/// and return its normalized sRGB `[r, g, b]` triple.
#[inline]
fn composite_rgba8_over_white(px: [u8; 4]) -> [f64; 3] {
    let [r, g, b, a] = px;
    let alpha = f64::from(a) / 255.0;
    let inv_alpha = 1.0 - alpha;
    [(f64::from(r) / 255.0) * alpha + inv_alpha, (f64::from(g) / 255.0) * alpha + inv_alpha, (f64::from(b) / 255.0) * alpha + inv_alpha]
}

/// Convert an 8-bit sRGB color `(r, g, b)` to CIE 1976 $L^*a^*b^*$ under D65 illuminant
/// (IEC 61966-2-1 sRGB $\to$ Linear RGB $\to$ CIE XYZ (D65) $\to$ CIE $L^*a^*b^*$).
#[must_use]
pub fn srgb_u8_to_lab(r: u8, g: u8, b: u8) -> [f64; 3] {
    srgb_norm_to_lab(f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0)
}

/// Compute the CIEDE2000 perceptual color difference $\Delta E_{00}$ between two CIE $L^*a^*b^*$
/// coordinates with unit parametric factors ($k_L = k_C = k_H = 1$).
///
/// Implements Equations (1)–(22) of Sharma, Wu, & Dalal (2005),
/// *Color Research & Application* 30(1), 21–30.
///
/// Returns `f64::NAN` if any input coordinate is `NaN` or infinite.
#[must_use]
pub fn delta_e2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let [l1, a1, b1] = lab1;
    let [l2, a2, b2] = lab2;
    if !(l1.is_finite() && a1.is_finite() && b1.is_finite() && l2.is_finite() && a2.is_finite() && b2.is_finite()) {
        return f64::NAN;
    }

    // Step 1: C'_i and h'_i (Eqs. 2–7).
    let c1_ab = a1.hypot(b1);
    let c2_ab = a2.hypot(b2);
    let c_bar_ab = midpoint_finite(c1_ab, c2_ab);
    let g = 0.5 * (1.0 - c7_ratio(c_bar_ab).sqrt());

    let a1_prime = (1.0 + g) * a1;
    let a2_prime = (1.0 + g) * a2;
    let c1_prime = a1_prime.hypot(b1);
    let c2_prime = a2_prime.hypot(b2);

    let h1_prime = hue_angle_deg(b1, a1_prime);
    let h2_prime = hue_angle_deg(b2, a2_prime);

    // Step 2: Delta L', Delta C', Delta H' (Eqs. 8–11).
    let delta_l_prime = l2 - l1;
    let delta_c_prime = c2_prime - c1_prime;
    let zero_chroma = c1_prime == 0.0 || c2_prime == 0.0;

    let delta_h_prime_deg = if zero_chroma {
        0.0
    } else {
        let diff = h2_prime - h1_prime;
        if diff.abs() <= 180.0 {
            diff
        } else if diff > 180.0 {
            diff - 360.0
        } else {
            diff + 360.0
        }
    };
    let c_geom = c1_prime.sqrt() * c2_prime.sqrt();
    let delta_big_h_factor = 2.0 * (0.5 * delta_h_prime_deg).to_radians().sin();

    // Step 3: CIEDE2000 Color-Difference Delta E_00 (Eqs. 12–22).
    let l_bar_prime = midpoint_finite(l1, l2);
    let c_bar_prime = midpoint_finite(c1_prime, c2_prime);

    let h_bar_prime_deg = if zero_chroma {
        h1_prime + h2_prime
    } else {
        let h_sum = h1_prime + h2_prime;
        if (h1_prime - h2_prime).abs() <= 180.0 {
            0.5 * h_sum
        } else if h_sum < 360.0 {
            0.5 * (h_sum + 360.0)
        } else {
            0.5 * (h_sum - 360.0)
        }
    };

    let t = 1.0 - 0.17 * (h_bar_prime_deg - 30.0).to_radians().cos()
        + 0.24 * (2.0 * h_bar_prime_deg).to_radians().cos()
        + 0.32 * (3.0 * h_bar_prime_deg + 6.0).to_radians().cos()
        - 0.20 * (4.0 * h_bar_prime_deg - 63.0).to_radians().cos();

    let theta_arg = (h_bar_prime_deg - 275.0) / 25.0;
    let delta_theta = 30.0 * (-(theta_arg * theta_arg)).exp();

    let r_c = 2.0 * c7_ratio(c_bar_prime).sqrt();

    let l_minus_50_abs = (l_bar_prime - 50.0).abs();
    let s_l = 1.0 + 0.015 * l_minus_50_abs * (l_minus_50_abs / 20.0_f64.sqrt().hypot(l_minus_50_abs));
    let s_c = 1.0 + 0.045 * c_bar_prime;
    let s_h = 1.0 + (0.015 * t) * c_bar_prime;
    let r_t = -(2.0 * delta_theta).to_radians().sin() * r_c;

    let term_l = delta_l_prime / s_l;
    let term_c = delta_c_prime / s_c;
    let term_h = if delta_big_h_factor == 0.0 { 0.0 } else { (c_geom / s_h) * delta_big_h_factor };

    if !(term_l.is_finite() && term_c.is_finite() && term_h.is_finite()) {
        return f64::NAN;
    }
    let scale = term_l.abs().max(term_c.abs()).max(term_h.abs());
    if scale == 0.0 {
        return 0.0;
    }
    let tl = term_l / scale;
    let tc = term_c / scale;
    let th = term_h / scale;
    let radicand = tl * tl + tc * tc + th * th + r_t * tc * th;
    if radicand <= 0.0 { 0.0 } else { scale * radicand.sqrt() }
}

/// Overflow-safe arithmetic midpoint `0.5 * (u + v)` for finite `f64` inputs.
#[inline]
fn midpoint_finite(u: f64, v: f64) -> f64 {
    if u.abs() > 1e150 || v.abs() > 1e150 { 0.5 * u + 0.5 * v } else { 0.5 * (u + v) }
}

/// Evaluate $C^7 / (C^7 + 25^7)$ without `f64` overflow at large chroma $C > 25$.
#[inline]
fn c7_ratio(c: f64) -> f64 {
    if c > 25.0 {
        let r = 25.0 / c;
        1.0 / (1.0 + r.powi(7))
    } else {
        let c7 = c.powi(7);
        c7 / (c7 + POW_25_7)
    }
}

/// Hue angle $h' \in [0^\circ, 360^\circ)$ per Sharma et al. (2005) Eq. (7).
#[inline]
fn hue_angle_deg(b: f64, a_prime: f64) -> f64 {
    if b == 0.0 && a_prime == 0.0 {
        0.0
    } else {
        let deg = b.atan2(a_prime).to_degrees();
        if deg < 0.0 { deg + 360.0 } else { deg }
    }
}

/// Validate [`RenderParityTolerance`] fields before scanning pixels.
fn validate_tolerance(tol: RenderParityTolerance) -> Result<(), String> {
    if !tol.max_delta_e.is_finite() || tol.max_delta_e < 0.0 {
        return Err(format!("invalid max_delta_e tolerance: {}", tol.max_delta_e));
    }
    if !tol.pixel_delta_e_threshold.is_finite() || tol.pixel_delta_e_threshold < 0.0 {
        return Err(format!("invalid pixel_delta_e_threshold tolerance: {}", tol.pixel_delta_e_threshold));
    }
    if !tol.max_exceeding_fraction.is_finite() || !(0.0..=1.0).contains(&tol.max_exceeding_fraction) {
        return Err(format!("invalid max_exceeding_fraction tolerance (expected 0.0..=1.0): {}", tol.max_exceeding_fraction));
    }
    Ok(())
}

/// Compare two RGBA8 images of dimensions `width × height` using perceptual CIEDE2000
/// $\Delta E_{00}$ after alpha-compositing each pixel over opaque white paper.
///
/// # Errors
/// Returns a descriptive `Err(String)` if:
/// - `width == 0` or `height == 0` or the byte size overflows `usize`,
/// - `a.len()` or `b.len()` does not equal `width * height * 4`,
/// - any field in `tol` is non-finite or out of range, or
/// - `report.max_delta_e > tol.max_delta_e` or
///   `(report.exceeding_pixels / report.total_pixels) > tol.max_exceeding_fraction`.
pub fn compare_rgba8_renders(a: &[u8], b: &[u8], width: u32, height: u32, tol: RenderParityTolerance) -> Result<RenderParityReport, String> {
    validate_tolerance(tol)?;
    if width == 0 || height == 0 {
        return Err(format!("render dimensions must be non-zero, got {width}x{height}"));
    }

    let width_usize = usize::try_from(width).map_err(|_| format!("render width {width} exceeds usize"))?;
    let height_usize = usize::try_from(height).map_err(|_| format!("render height {height} exceeds usize"))?;
    let total_pixels_usize =
        width_usize.checked_mul(height_usize).ok_or_else(|| format!("render pixel count overflows usize for {width}x{height}"))?;
    let expected_bytes = total_pixels_usize.checked_mul(4).ok_or_else(|| format!("render byte length overflows usize for {width}x{height}"))?;

    if a.len() != expected_bytes || b.len() != expected_bytes {
        return Err(format!("RGBA8 buffer length mismatch for {width}x{height}: expected {expected_bytes} bytes, got a={} b={}", a.len(), b.len()));
    }

    let mut max_delta_e = 0.0_f64;
    let mut sum_delta_e = 0.0_f64;
    let mut worst_pixel = (0_u32, 0_u32);
    let mut exceeding_pixels = 0_u64;

    let (chunks_a, rem_a) = a.as_chunks::<4>();
    let (chunks_b, rem_b) = b.as_chunks::<4>();
    if !rem_a.is_empty() || !rem_b.is_empty() {
        return Err(String::from("internal error: RGBA8 buffer length is not a multiple of 4"));
    }

    for (idx, (&px_a, &px_b)) in chunks_a.iter().zip(chunks_b.iter()).enumerate() {
        let de = if px_a == px_b {
            0.0
        } else {
            let [ra, ga, ba] = composite_rgba8_over_white(px_a);
            let [rb, gb, bb] = composite_rgba8_over_white(px_b);
            delta_e2000(srgb_norm_to_lab(ra, ga, ba), srgb_norm_to_lab(rb, gb, bb))
        };

        sum_delta_e += de;
        if de > max_delta_e {
            max_delta_e = de;
            let x = u32::try_from(idx % width_usize).unwrap_or(0);
            let y = u32::try_from(idx / width_usize).unwrap_or(0);
            worst_pixel = (x, y);
        }
        if de > tol.pixel_delta_e_threshold {
            exceeding_pixels = exceeding_pixels.saturating_add(1);
        }
    }

    let total_pixels = u64::from(width) * u64::from(height);
    let mean_delta_e = sum_delta_e / (total_pixels as f64);
    let exceeding_fraction = (exceeding_pixels as f64) / (total_pixels as f64);

    let report = RenderParityReport { width, height, max_delta_e, mean_delta_e, worst_pixel, exceeding_pixels, total_pixels };

    if report.max_delta_e > tol.max_delta_e || exceeding_fraction > tol.max_exceeding_fraction {
        return Err(format!(
            "render parity failed ({width}x{height}): max_delta_e={:.4} (limit {:.4}) at pixel {:?}, \
             mean_delta_e={:.4}, exceeding_pixels={}/{} ({:.4}%, limit {:.4}% above threshold {:.4})",
            report.max_delta_e,
            tol.max_delta_e,
            report.worst_pixel,
            report.mean_delta_e,
            report.exceeding_pixels,
            report.total_pixels,
            exceeding_fraction * 100.0,
            tol.max_exceeding_fraction * 100.0,
            tol.pixel_delta_e_threshold,
        ));
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::{RenderParityTolerance, compare_rgba8_renders, delta_e2000, srgb_u8_to_lab};

    /// Canonical Sharma, Wu, & Dalal (2005) Table 1 reference pairs (`k_L = k_C = k_H = 1`).
    const SHARMA_2005_TABLE1_CASES: &[(&str, [f64; 3], [f64; 3], f64)] = &[
        ("pair_01_blue_region", [50.0000, 2.6772, -79.7751], [50.0000, 0.0000, -82.7485], 2.0425),
        ("pair_02_blue_region", [50.0000, 3.1571, -77.2803], [50.0000, 0.0000, -82.7485], 2.8615),
        ("pair_03_blue_region", [50.0000, 2.8361, -74.0200], [50.0000, 0.0000, -82.7485], 3.4412),
        ("pair_04_unit_de", [50.0000, -1.3802, -84.2814], [50.0000, 0.0000, -82.7485], 1.0000),
        ("pair_05_unit_de", [50.0000, -1.1848, -84.8006], [50.0000, 0.0000, -82.7485], 1.0000),
        ("pair_06_unit_de", [50.0000, -0.9009, -85.5211], [50.0000, 0.0000, -82.7485], 1.0000),
        ("pair_07_zero_chroma", [50.0000, 0.0000, 0.0000], [50.0000, -1.0000, 2.0000], 2.3669),
        ("pair_08_zero_chroma_rev", [50.0000, -1.0000, 2.0000], [50.0000, 0.0000, 0.0000], 2.3669),
        ("pair_09_hue_180_neg", [50.0000, 2.4900, -0.0010], [50.0000, -2.4900, 0.0009], 7.1792),
        ("pair_10_hue_180_exact", [50.0000, 2.4900, -0.0010], [50.0000, -2.4900, 0.0010], 7.1792),
        ("pair_11_hue_180_pos", [50.0000, 2.4900, -0.0010], [50.0000, -2.4900, 0.0011], 7.2195),
        ("pair_12_hue_180_pos2", [50.0000, 2.4900, -0.0010], [50.0000, -2.4900, 0.0012], 7.2195),
        ("pair_17_large_diff_a", [50.0000, 2.5000, 0.0000], [73.0000, 25.0000, -18.0000], 27.1492),
        ("pair_18_large_diff_b", [50.0000, 2.5000, 0.0000], [61.0000, -5.0000, 29.0000], 22.8977),
        ("pair_19_large_diff_c", [50.0000, 2.5000, 0.0000], [56.0000, -27.0000, -3.0000], 31.9030),
        ("pair_20_large_diff_d", [50.0000, 2.5000, 0.0000], [58.0000, 24.0000, 15.0000], 19.4535),
    ];

    #[test]
    fn delta_e2000_matches_sharma_2005_table1_reference_pairs() {
        for &(name, lab1, lab2, expected) in SHARMA_2005_TABLE1_CASES {
            let actual = delta_e2000(lab1, lab2);
            let err = (actual - expected).abs();
            assert!(err < 1e-4, "{name}: expected {expected:.4}, got {actual:.6} (abs err {err:.2e})");
        }
    }

    #[test]
    fn delta_e2000_symmetry_and_zero_identity() {
        for &(name, lab1, lab2, _) in SHARMA_2005_TABLE1_CASES {
            let d12 = delta_e2000(lab1, lab2);
            let d21 = delta_e2000(lab2, lab1);
            assert!((d12 - d21).abs() < 1e-12, "{name}: asymmetry d12={d12} vs d21={d21}");
            assert_eq!(delta_e2000(lab1, lab1), 0.0, "{name}: self-distance must be 0");
            assert_eq!(delta_e2000(lab2, lab2), 0.0, "{name}: self-distance must be 0");
        }
    }

    #[test]
    fn delta_e2000_degenerate_nan_and_inf_inputs_return_nan() {
        let valid = [50.0, 10.0, -20.0];
        let bad_inputs = [
            [f64::NAN, 0.0, 0.0],
            [50.0, f64::NAN, 0.0],
            [50.0, 0.0, f64::NAN],
            [f64::INFINITY, 0.0, 0.0],
            [50.0, f64::NEG_INFINITY, 0.0],
            [50.0, 0.0, f64::INFINITY],
        ];
        for bad in bad_inputs {
            assert!(delta_e2000(bad, valid).is_nan(), "expected NaN for bad left input {bad:?}");
            assert!(delta_e2000(valid, bad).is_nan(), "expected NaN for bad right input {bad:?}");
        }
    }

    #[test]
    fn delta_e2000_large_finite_chroma_does_not_overflow_to_nan() {
        let same = delta_e2000([50.0, 1e50, 0.0], [50.0, 1e50, 0.0]);
        assert!(same.is_finite() && same == 0.0, "expected 0.0 for identical large finite Lab, got {same}");
        let shifted = delta_e2000([50.0, 1e50, 0.0], [51.0, 1e50, 0.0]);
        assert!(shifted.is_finite() && shifted > 0.0, "expected positive finite delta E, got {shifted}");
    }

    #[test]
    fn delta_e2000_extreme_1e200_inputs_remain_finite_and_symmetric() {
        // CB-1356: c1_prime * c2_prime overflows f64 above ~1.34e154; identical 1e200 chroma must yield 0.0.
        let same_chroma = delta_e2000([50.0, 1e200, 0.0], [50.0, 1e200, 0.0]);
        assert_eq!(same_chroma, 0.0, "expected 0.0 for identical 1e200 chroma, got {same_chroma}");

        // Distinct chroma and hue at 1e200 must stay finite, positive, and symmetric.
        let diff_chroma = delta_e2000([50.0, 1e200, 0.0], [50.0, 2e200, 0.0]);
        assert!(diff_chroma.is_finite() && diff_chroma > 0.0, "expected finite positive diff_chroma, got {diff_chroma}");
        assert!((diff_chroma - delta_e2000([50.0, 2e200, 0.0], [50.0, 1e200, 0.0])).abs() < 1e-12);

        let diff_hue = delta_e2000([50.0, 1e200, 0.0], [50.0, 0.0, 1e200]);
        assert!(diff_hue.is_finite() && diff_hue > 0.0, "expected finite positive diff_hue, got {diff_hue}");
        assert!((diff_hue - delta_e2000([50.0, 0.0, 1e200], [50.0, 1e200, 0.0])).abs() < 1e-12);

        // Extreme lightness must not overflow (l_bar_prime - 50)^2 or term_l^2.
        assert_eq!(delta_e2000([1e200, 1e200, 0.0], [1e200, 1e200, 0.0]), 0.0);
        let diff_lightness = delta_e2000([1e200, 0.0, 0.0], [2e200, 0.0, 0.0]);
        assert!(diff_lightness.is_finite() && diff_lightness > 0.0, "expected finite positive diff_lightness, got {diff_lightness}");
        let opp_lightness = delta_e2000([-1e200, 0.0, 0.0], [1e200, 0.0, 0.0]);
        assert!(opp_lightness.is_finite() && opp_lightness > 0.0, "expected finite positive opp_lightness, got {opp_lightness}");
    }

    #[test]
    fn srgb_u8_to_lab_black_white_and_primaries() {
        let black = srgb_u8_to_lab(0, 0, 0);
        assert!(black[0].abs() < 1e-9 && black[1].abs() < 1e-9 && black[2].abs() < 1e-9, "black={black:?}");

        let white = srgb_u8_to_lab(255, 255, 255);
        assert!((white[0] - 100.0).abs() < 1e-4 && white[1].abs() < 1e-3 && white[2].abs() < 1e-3, "white={white:?}");

        // Pure sRGB red -> L* ~ 53.23, a* ~ 80.11, b* ~ 67.22.
        let red = srgb_u8_to_lab(255, 0, 0);
        assert!((red[0] - 53.2329).abs() < 0.02, "red L*={}", red[0]);
        assert!((red[1] - 80.1093).abs() < 0.05, "red a*={}", red[1]);
        assert!((red[2] - 67.2201).abs() < 0.05, "red b*={}", red[2]);
    }

    #[test]
    fn compare_rgba8_renders_localizes_worst_pixel_and_compositing_over_white() -> Result<(), String> {
        // 4x3 image filled with opaque white.
        let width = 4_u32;
        let height = 3_u32;
        let len = (width as usize) * (height as usize) * 4;
        let img_a = vec![255_u8; len];
        let mut img_b = img_a.clone();

        // Place a transparent pixel at (0, 0): over white paper it matches opaque white exactly.
        if let Some(px) = img_b.get_mut(0..4) {
            px.copy_from_slice(&[0, 0, 0, 0]);
        }

        // Place a mild gray difference at (1, 0) and a strong red difference at (2, 1).
        let mild_offset = 4;
        if let Some(px) = img_b.get_mut(mild_offset..mild_offset + 4) {
            px.copy_from_slice(&[240, 240, 240, 255]);
        }
        let worst_offset = ((width + 2) as usize) * 4;
        if let Some(px) = img_b.get_mut(worst_offset..worst_offset + 4) {
            px.copy_from_slice(&[255, 0, 0, 255]);
        }

        let loose = RenderParityTolerance { max_delta_e: 100.0, max_exceeding_fraction: 1.0, pixel_delta_e_threshold: 2.0 };
        let report = compare_rgba8_renders(&img_a, &img_b, width, height, loose)?;
        assert_eq!(report.width, width);
        assert_eq!(report.height, height);
        assert_eq!(report.total_pixels, 12);
        assert_eq!(report.worst_pixel, (2, 1));
        assert!(report.max_delta_e > 40.0, "expected large delta E for white vs red, got {}", report.max_delta_e);
        assert!(report.mean_delta_e > 0.0 && report.mean_delta_e < report.max_delta_e);
        assert_eq!(report.exceeding_pixels, 2);

        // Tight tolerance must fail with a diagnostic naming the worst pixel.
        let tight = RenderParityTolerance { max_delta_e: 1.0, max_exceeding_fraction: 0.0, pixel_delta_e_threshold: 0.5 };
        let err = compare_rgba8_renders(&img_a, &img_b, width, height, tight).err().unwrap_or_default();
        assert!(err.contains("(2, 1)"), "expected worst pixel (2, 1) in error: {err}");
        Ok(())
    }

    #[test]
    fn compare_rgba8_renders_rejects_empty_mismatched_and_invalid_tolerances() {
        let tol = RenderParityTolerance { max_delta_e: 2.0, max_exceeding_fraction: 0.01, pixel_delta_e_threshold: 1.0 };
        assert!(compare_rgba8_renders(&[], &[], 0, 0, tol).is_err());
        assert!(compare_rgba8_renders(&[], &[], 2, 2, tol).is_err());
        assert!(compare_rgba8_renders(&[255; 16], &[255; 12], 2, 2, tol).is_err());

        let nan_tol = RenderParityTolerance { max_delta_e: f64::NAN, max_exceeding_fraction: 0.01, pixel_delta_e_threshold: 1.0 };
        assert!(compare_rgba8_renders(&[255; 4], &[255; 4], 1, 1, nan_tol).is_err());

        let bad_frac = RenderParityTolerance { max_delta_e: 2.0, max_exceeding_fraction: 1.5, pixel_delta_e_threshold: 1.0 };
        assert!(compare_rgba8_renders(&[255; 4], &[255; 4], 1, 1, bad_frac).is_err());
    }
}
