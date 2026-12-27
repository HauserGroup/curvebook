//! Perceptual colour spaces (sRGB, linear RGB, Oklab, OkLCH), print CMYK conversion, and WCAG 2.1
//! contrast helpers.

use std::sync::OnceLock;

use crate::clamp::SafeClamp;

/// RGBA colour in 8-bit sRGB channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);

    /// Construct an opaque sRGB colour.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: u8::MAX }
    }

    /// Construct an sRGB colour with explicit alpha.
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Return a copy of this colour with replaced alpha channel.
    #[must_use]
    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Parse `#RRGGBB`, `RRGGBB`, `#RRGGBBAA`, or `RRGGBBAA` hex notation. Every digit must be an ASCII
    /// hex digit: `u8::from_str_radix` alone would accept a leading `+` in a byte pair (`CB-1104`).
    #[must_use]
    pub fn from_hex(hex: &str) -> Option<Self> {
        let raw = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
        if !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        match raw.len() {
            6 => {
                let r = u8::from_str_radix(raw.get(0..2)?, 16).ok()?;
                let g = u8::from_str_radix(raw.get(2..4)?, 16).ok()?;
                let b = u8::from_str_radix(raw.get(4..6)?, 16).ok()?;
                Some(Self::rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(raw.get(0..2)?, 16).ok()?;
                let g = u8::from_str_radix(raw.get(2..4)?, 16).ok()?;
                let b = u8::from_str_radix(raw.get(4..6)?, 16).ok()?;
                let a = u8::from_str_radix(raw.get(6..8)?, 16).ok()?;
                Some(Self::rgba(r, g, b, a))
            }
            _ => None,
        }
    }

    /// Format as uppercase `#RRGGBB`.
    #[must_use]
    pub fn to_hex_rgb(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Format as uppercase `#RRGGBBAA`.
    #[must_use]
    pub fn to_hex_rgba(self) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
    }

    /// Convert from 8-bit sRGB into linear-light `[0.0, 1.0]` RGBA.
    #[must_use]
    pub fn to_linear(self) -> LinearRgba {
        LinearRgba {
            r: srgb_channel_to_linear(f64::from(self.r) / 255.0),
            g: srgb_channel_to_linear(f64::from(self.g) / 255.0),
            b: srgb_channel_to_linear(f64::from(self.b) / 255.0),
            a: f64::from(self.a) / 255.0,
        }
    }

    /// Convert to perceptual Oklab coordinates (Ottosson 2020).
    #[must_use]
    pub fn to_oklab(self) -> Oklab {
        self.to_linear().to_oklab()
    }

    /// Convert to cylindrical perceptual OkLCH coordinates.
    #[must_use]
    pub fn to_oklch(self) -> Oklch {
        self.to_oklab().to_oklch()
    }

    /// Convert to device CMYK for print PDF export.
    #[must_use]
    pub fn to_cmyk(self) -> Cmyk {
        Cmyk::from_srgb(self)
    }

    /// WCAG 2.1 relative luminance in `[0.0, 1.0]`.
    #[must_use]
    pub fn relative_luminance(self) -> f64 {
        let lin = self.to_linear();
        (0.2126 * lin.r + 0.7152 * lin.g + 0.0722 * lin.b).clamp_or_lo(0.0, 1.0)
    }

    /// WCAG 2.1 contrast ratio in `[1.0, 21.0]` between two opaque colours.
    #[must_use]
    pub fn contrast_ratio(self, other: Self) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (lighter + 0.05) / (darker + 0.05)
    }

    /// Whether normal-sized text meets WCAG 2.1 AA contrast (`>= 4.5:1`).
    #[must_use]
    pub fn meets_wcag_aa(self, background: Self) -> bool {
        self.contrast_ratio(background) >= 4.5
    }

    /// Whether large text or graphical strokes meet WCAG 2.2 AA contrast (`>= 3.0:1`).
    #[must_use]
    pub fn meets_wcag_aa_large(self, background: Self) -> bool {
        self.contrast_ratio(background) >= 3.0
    }

    /// Whether normal-sized text meets WCAG 2.2 AAA enhanced contrast (`>= 7.0:1`).
    #[must_use]
    pub fn meets_wcag_aaa(self, background: Self) -> bool {
        self.contrast_ratio(background) >= 7.0
    }

    /// Find the sRGB colour closest to `self` in constant-hue OkLCH whose WCAG 2.1 contrast ratio
    /// against `background` is at least `min_ratio` (Ottosson 2020; W3C WCAG 2.1 §1.4.3).
    ///
    /// Searches both lighter (`L -> 1`) and darker (`L -> 0`) directions, choosing whichever takes
    /// the smaller perceptual lightness step `|ΔL|` while reducing chroma to the exact sRGB gamut
    /// boundary when required. Preserves `self.a`. Returns `Some(self)` when `self` already meets
    /// `min_ratio`, or `None` when `min_ratio` is non-finite or unachievable in sRGB.
    #[must_use]
    pub fn closest_passing_contrast(self, background: Self, min_ratio: f64) -> Option<Self> {
        const LIGHTNESS_SAMPLES: usize = 16;
        const LIGHTNESS_STEPS: usize = 20;

        if !min_ratio.is_finite() {
            return None;
        }
        if min_ratio <= 1.0 || self.contrast_ratio(background) >= min_ratio {
            return Some(self);
        }
        if min_ratio > 21.0 {
            return None;
        }

        let base = self.to_oklch();
        let mut best: Option<(f64, Self)> = None;
        for end in [1.0_f64, 0.0_f64] {
            let at = |t: f64| {
                Oklch { l: base.l + (end - base.l) * t, c: base.c, h_deg: base.h_deg, alpha: base.alpha }.to_rgba8_gamut_mapped().with_alpha(self.a)
            };
            let step = |k: usize| k as f64 / LIGHTNESS_SAMPLES as f64;
            let mut found = None;
            for k in 1..=LIGHTNESS_SAMPLES {
                if at(step(k)).contrast_ratio(background) >= min_ratio {
                    found = Some((step(k - 1), step(k)));
                    break;
                }
            }
            let Some((mut lo, mut hi)) = found else {
                continue;
            };
            for _ in 0..LIGHTNESS_STEPS {
                let mid = 0.5 * (lo + hi);
                if at(mid).contrast_ratio(background) >= min_ratio {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let candidate = at(hi);
            if candidate.contrast_ratio(background) >= min_ratio {
                let delta_l = (end - base.l).abs() * hi;
                if best.is_none_or(|(d, _)| delta_l < d) {
                    best = Some((delta_l, candidate));
                }
            }
        }
        best.map(|(_, color)| color)
    }
}

impl Default for Rgba8 {
    fn default() -> Self {
        Self::BLACK
    }
}

/// Linear-light RGBA colour with channels nominally in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LinearRgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl LinearRgba {
    /// Whether all linear RGB channels lie inside the displayable `[0.0, 1.0]` sRGB gamut.
    #[must_use]
    pub fn in_srgb_gamut(self) -> bool {
        const EPS: f64 = 1e-6;
        self.r.is_finite()
            && self.g.is_finite()
            && self.b.is_finite()
            && (-EPS..=1.0 + EPS).contains(&self.r)
            && (-EPS..=1.0 + EPS).contains(&self.g)
            && (-EPS..=1.0 + EPS).contains(&self.b)
    }

    /// Clamp and encode linear-light channels into 8-bit sRGB.
    #[must_use]
    pub fn to_rgba8(self) -> Rgba8 {
        Rgba8 {
            r: unit_to_u8(linear_channel_to_srgb(self.r)),
            g: unit_to_u8(linear_channel_to_srgb(self.g)),
            b: unit_to_u8(linear_channel_to_srgb(self.b)),
            a: unit_to_u8(sanitize_unit(self.a)),
        }
    }

    /// Convert linear sRGB into Björn Ottosson's Oklab perceptual colour space (public domain, 2020).
    #[must_use]
    pub fn to_oklab(self) -> Oklab {
        let r = sanitize_finite(self.r);
        let g = sanitize_finite(self.g);
        let b = sanitize_finite(self.b);

        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();

        Oklab {
            l: 0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
            a: 1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
            b: 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
            alpha: sanitize_unit(self.a),
        }
    }
}

/// Perceptual Oklab colour (`l` in `[0, 1]`, opponent axes `a` and `b`, `alpha` in `[0, 1]`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
    pub alpha: f64,
}

impl Oklab {
    /// Convert Oklab back to linear sRGB.
    #[must_use]
    pub fn to_linear_rgba(self) -> LinearRgba {
        let l_val = sanitize_finite(self.l);
        let a_val = sanitize_finite(self.a);
        let b_val = sanitize_finite(self.b);

        let l_ = l_val + 0.396_337_777_4 * a_val + 0.215_803_757_3 * b_val;
        let m_ = l_val - 0.105_561_345_8 * a_val - 0.063_854_172_8 * b_val;
        let s_ = l_val - 0.089_484_177_5 * a_val - 1.291_485_548_0 * b_val;

        let l = l_ * l_ * l_;
        let m = m_ * m_ * m_;
        let s = s_ * s_ * s_;

        LinearRgba {
            r: 4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            g: -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            b: -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
            a: sanitize_unit(self.alpha),
        }
    }

    /// Convert Oklab to clamped 8-bit sRGB.
    #[must_use]
    pub fn to_rgba8(self) -> Rgba8 {
        self.to_linear_rgba().to_rgba8()
    }

    /// Convert to cylindrical OkLCH (`h_deg` in `[0, 360)`).
    #[must_use]
    pub fn to_oklch(self) -> Oklch {
        let a = sanitize_finite(self.a);
        let b = sanitize_finite(self.b);
        let c = a.hypot(b);
        let h_deg = if c <= 1e-12 { 0.0 } else { normalize_hue_deg(b.atan2(a).to_degrees()) };
        Oklch { l: sanitize_finite(self.l), c, h_deg, alpha: sanitize_unit(self.alpha) }
    }

    /// Euclidean perceptual distance (`Delta E_OK`) between two Oklab colours.
    #[must_use]
    pub fn distance(self, other: Self) -> f64 {
        let dl = sanitize_finite(self.l) - sanitize_finite(other.l);
        let da = sanitize_finite(self.a) - sanitize_finite(other.a);
        let db = sanitize_finite(self.b) - sanitize_finite(other.b);
        (dl * dl + da * da + db * db).sqrt()
    }
}

/// Wrap a hue angle into `[0, 360)`; non-finite input maps to `0`.
///
/// `rem_euclid` can round tiny negative angles (e.g. `-1e-17`) up to exactly `360.0`, which is folded to `0`.
fn normalize_hue_deg(h_deg: f64) -> f64 {
    let wrapped = sanitize_finite(h_deg).rem_euclid(360.0);
    if wrapped >= 360.0 || wrapped == 0.0 { 0.0 } else { wrapped }
}

/// Cylindrical OkLCH colour (`l` lightness, `c` chroma, `h_deg` hue in degrees `[0, 360)`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h_deg: f64,
    pub alpha: f64,
}

impl Oklch {
    /// Construct an opaque cylindrical OkLCH colour (`l` in `[0, 1]`, `c >= 0`, `h_deg` in degrees).
    #[must_use]
    pub fn new(l: f64, c: f64, h_deg: f64) -> Self {
        Self { l: sanitize_unit(l), c: sanitize_finite(c).max(0.0), h_deg: normalize_hue_deg(h_deg), alpha: 1.0 }
    }

    /// Return a copy at adjusted perceptual lightness `l` and chroma scale `chroma_scale`.
    #[must_use]
    pub fn with_lightness_and_chroma_scale(self, l: f64, chroma_scale: f64) -> Self {
        let scale = sanitize_finite(chroma_scale).max(0.0);
        Self { l: sanitize_unit(l), c: sanitize_finite(self.c).max(0.0) * scale, ..self }
    }

    /// Convert cylindrical OkLCH into Cartesian Oklab.
    #[must_use]
    pub fn to_oklab(self) -> Oklab {
        let c = sanitize_finite(self.c).max(0.0);
        let rad = sanitize_finite(self.h_deg).to_radians();
        Oklab { l: sanitize_finite(self.l), a: c * rad.cos(), b: c * rad.sin(), alpha: sanitize_unit(self.alpha) }
    }

    /// Whether this OkLCH colour converts into linear sRGB without channel clipping.
    #[must_use]
    pub fn in_srgb_gamut(self) -> bool {
        self.to_oklab().to_linear_rgba().in_srgb_gamut()
    }

    /// Largest chroma `C >= 0` that fits inside the sRGB gamut at lightness `l` and hue `h_deg`
    /// (Ottosson 2020; exact cubic-root linear-sRGB gamut intersection). Returns `0.0` at or
    /// outside black (`l <= 0`) and white (`l >= 1`) or for non-finite inputs.
    #[must_use]
    pub fn max_srgb_chroma(l: f64, h_deg: f64) -> f64 {
        largest_fitting_chroma(l, h_deg, f64::INFINITY)
    }

    /// Convert cylindrical OkLCH to 8-bit sRGB using exact cubic-root chroma-reduction gamut
    /// mapping (Ottosson 2020; W3C CSS Color 4 §13.2) so out-of-gamut colours preserve hue and
    /// lightness without premature clipping in concave sRGB boundary regions (such as blue).
    #[must_use]
    pub fn to_rgba8_gamut_mapped(self) -> Rgba8 {
        let l = sanitize_unit(self.l);
        let alpha = sanitize_unit(self.alpha);
        if l <= 0.0 {
            return Rgba8::BLACK.with_alpha(unit_to_u8(alpha));
        }
        if l >= 1.0 {
            return Rgba8::WHITE.with_alpha(unit_to_u8(alpha));
        }
        let target_c = sanitize_finite(self.c).max(0.0);
        let h_deg = sanitize_finite(self.h_deg);
        let mapped_c = largest_fitting_chroma(l, h_deg, target_c);
        Self { l, c: mapped_c, h_deg, alpha }.to_rgba8()
    }

    /// Convert cylindrical OkLCH to clamped 8-bit sRGB.
    #[must_use]
    pub fn to_rgba8(self) -> Rgba8 {
        self.to_oklab().to_rgba8()
    }
}

/// Find the largest chroma `<= limit` whose linear sRGB coordinates at `(l, h_deg)` lie inside
/// the sRGB gamut (`[-1e-6, 1 + 1e-6]`).
///
/// Along a constant-`(L, H)` ray in OkLCH, each linear sRGB channel is a cubic polynomial in `C`,
/// so the in-gamut region can be disconnected (notably near sRGB blue `L ≈ 0.452, H ≈ 264°`, where
/// the ray exits around `C ≈ 0.266` and re-enters up to `C ≈ 0.313`). We recover each channel's
/// cubic coefficients from 4 samples, split `[0, top]` at its quadratic turning points, bisect each
/// boundary crossing, and pick the largest valid chroma.
fn largest_fitting_chroma(l: f64, h_deg: f64, limit: f64) -> f64 {
    const LINEAR_GAMUT_EPS: f64 = 1e-6;
    if !(l > 0.0 && l < 1.0) || !h_deg.is_finite() || limit.is_nan() {
        return 0.0;
    }
    let top = limit.min(0.5);
    if top <= 0.0 {
        return 0.0;
    }
    let (sin, cos) = h_deg.to_radians().sin_cos();
    let lin = |c: f64| Oklab { l, a: c * cos, b: c * sin, alpha: 1.0 }.to_linear_rgba();
    if lin(top).in_srgb_gamut() {
        return top;
    }

    let s = top / 3.0;
    let y0 = lin(0.0);
    let y1 = lin(s);
    let y2 = lin(2.0 * s);
    let y3 = lin(3.0 * s);
    let channels = [[y0.r, y1.r, y2.r, y3.r], [y0.g, y1.g, y2.g, y3.g], [y0.b, y1.b, y2.b, y3.b]];
    let bounds = [-LINEAR_GAMUT_EPS, 1.0 + LINEAR_GAMUT_EPS];

    let mut candidates = Vec::with_capacity(32);
    candidates.push(0.0_f64);
    for [c0, c1, c2, c3] in channels {
        let d1 = c1 - c0;
        let d2 = c2 - 2.0 * c1 + c0;
        let d3 = c3 - 3.0 * c2 + 3.0 * c1 - c0;
        let k0 = c0;
        let k1 = d1 - 0.5 * d2 + d3 / 3.0;
        let k2 = 0.5 * (d2 - d3);
        let k3 = d3 / 6.0;
        let poly = |t: f64| ((k3 * t + k2) * t + k1) * t + k0;

        let mut cuts = Vec::with_capacity(4);
        cuts.push(0.0_f64);
        cuts.push(3.0_f64);
        for tp in quadratic_real_roots(3.0 * k3, 2.0 * k2, k1) {
            if tp > 0.0 && tp < 3.0 {
                cuts.push(tp);
            }
        }
        cuts.sort_by(f64::total_cmp);
        for &t in &cuts {
            candidates.push(t * s);
        }
        for pair in cuts.windows(2) {
            let (Some(&w0), Some(&w1)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            for bound in bounds {
                let (mut a, mut b) = (w0, w1);
                let fa = poly(a) - bound;
                let fb = poly(b) - bound;
                if (fa > 0.0 && fb > 0.0) || (fa < 0.0 && fb < 0.0) {
                    continue;
                }
                for _ in 0..60 {
                    let mid = 0.5 * (a + b);
                    let fm = poly(mid) - bound;
                    if (fm > 0.0 && fa > 0.0) || (fm < 0.0 && fa < 0.0) {
                        a = mid;
                    } else {
                        b = mid;
                    }
                }
                candidates.push(a * s);
                candidates.push(b * s);
            }
        }
    }

    candidates.sort_by(|a, b| b.total_cmp(a));
    for c in candidates {
        for probe in [c, c - 1e-9] {
            if (0.0..=top).contains(&probe) && lin(probe).in_srgb_gamut() {
                return probe;
            }
        }
    }
    0.0
}

/// Real roots of `a * t^2 + b * t + c = 0`.
fn quadratic_real_roots(a: f64, b: f64, c: f64) -> Vec<f64> {
    if a.abs() < 1e-15 {
        return if b.abs() < 1e-15 { Vec::new() } else { vec![-c / b] };
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return Vec::new();
    }
    let r = disc.sqrt();
    let denom = 2.0 * a;
    vec![(-b - r) / denom, (-b + r) / denom]
}

/// Print CMYK colour with ink coverages in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Cmyk {
    pub c: f64,
    pub m: f64,
    pub y: f64,
    pub k: f64,
}

impl Cmyk {
    /// Construct a clamped CMYK ink specification.
    #[must_use]
    pub fn new(c: f64, m: f64, y: f64, k: f64) -> Self {
        Self { c: sanitize_unit(c), m: sanitize_unit(m), y: sanitize_unit(y), k: sanitize_unit(k) }
    }

    /// Convert 8-bit sRGB to device CMYK using grey-component replacement.
    #[must_use]
    pub fn from_srgb(color: Rgba8) -> Self {
        let r = f64::from(color.r) / 255.0;
        let g = f64::from(color.g) / 255.0;
        let b = f64::from(color.b) / 255.0;
        let max_rgb = r.max(g).max(b);
        if max_rgb <= 1e-12 {
            return Self { c: 0.0, m: 0.0, y: 0.0, k: 1.0 };
        }
        let k = (1.0 - max_rgb).clamp_or_lo(0.0, 1.0);
        let denom = 1.0 - k;
        Self {
            c: ((1.0 - r - k) / denom).clamp_or_lo(0.0, 1.0),
            m: ((1.0 - g - k) / denom).clamp_or_lo(0.0, 1.0),
            y: ((1.0 - b - k) / denom).clamp_or_lo(0.0, 1.0),
            k,
        }
    }

    /// Convert device CMYK to opaque 8-bit sRGB.
    #[must_use]
    pub fn to_srgb(self) -> Rgba8 {
        let c = sanitize_unit(self.c);
        let m = sanitize_unit(self.m);
        let y = sanitize_unit(self.y);
        let k = sanitize_unit(self.k);
        let scale = 1.0 - k;
        Rgba8::rgb(unit_to_u8((1.0 - c) * scale), unit_to_u8((1.0 - m) * scale), unit_to_u8((1.0 - y) * scale))
    }
}

/// Perceptually uniform linear interpolation in Oklab space for `t` in `[0.0, 1.0]`.
#[must_use]
pub fn lerp_oklab(start: Rgba8, end: Rgba8, t: f64) -> Rgba8 {
    let t = sanitize_unit(t);
    let a = start.to_oklab();
    let b = end.to_oklab();
    Oklab { l: a.l + (b.l - a.l) * t, a: a.a + (b.a - a.a) * t, b: a.b + (b.b - a.b) * t, alpha: a.alpha + (b.alpha - a.alpha) * t }.to_rgba8()
}

/// Generate `steps` evenly spaced colours in Oklab perceptual space from `start` to `end`
/// (Ottosson 2020), clamped to `[1, 256]`.
#[must_use]
pub fn oklab_even_steps(start: Rgba8, end: Rgba8, steps: usize) -> Vec<Rgba8> {
    let n = steps.clamp_or_lo(1, 256);
    if n == 1 {
        return vec![start];
    }
    let denom = (n - 1) as f64;
    let (a, b) = (start.to_oklab(), end.to_oklab());
    (0..n)
        .map(|idx| {
            let t = sanitize_unit(idx as f64 / denom);
            Oklab { l: a.l + (b.l - a.l) * t, a: a.a + (b.a - a.a) * t, b: a.b + (b.b - a.b) * t, alpha: a.alpha + (b.alpha - a.alpha) * t }
                .to_rgba8()
        })
        .collect()
}

///IEC 61966-2-1 sRGB to linear-light transfer function.
#[must_use]
pub fn srgb_channel_to_linear(channel: f64) -> f64 {
    let c = sanitize_unit(channel);
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// IEC 61966-2-1 linear-light to sRGB transfer function.
#[must_use]
pub fn linear_channel_to_srgb(channel: f64) -> f64 {
    let c = sanitize_unit(channel);
    if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// 256-entry lookup table mapping 8-bit sRGB channels to linear-light `f32` in `[0.0, 1.0]`.
#[must_use]
pub fn srgb_u8_to_linear_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [0.0_f32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            {
                *slot = srgb_channel_to_linear(i as f64 / 255.0) as f32;
            }
        }
        table
    })
}

/// 4097-entry lookup table mapping linear-light values in `[0.0, 1.0]` to scaled sRGB `[0.0, 255.0]`
/// for fast piecewise-linear interpolation in [`linear_f32_to_srgb_u8`].
#[must_use]
pub(crate) fn linear_to_srgb_f32_lut() -> &'static [f32; 4097] {
    static LUT: OnceLock<[f32; 4097]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [0.0_f32; 4097];
        for (i, slot) in table.iter_mut().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            {
                *slot = (linear_channel_to_srgb(i as f64 / 4096.0) * 255.0) as f32;
            }
        }
        table
    })
}

/// Fast LUT-backed linear-light `f32` to 8-bit sRGB conversion using piecewise-linear interpolation
/// over 4096 intervals (no `powf`, within `<= 1/255` and virtually exact across `[0, 1]`).
#[inline]
#[must_use]
pub(crate) fn linear_f32_to_srgb_u8(lut: &[f32; 4097], linear: f32) -> u8 {
    if !linear.is_finite() || linear <= 0.0 {
        return 0;
    }
    if linear >= 1.0 {
        return u8::MAX;
    }
    let scaled = linear * 4096.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let idx = (scaled as usize).min(4095);
    #[allow(clippy::cast_precision_loss)]
    let frac = scaled - (idx as f32);
    let lo = lut.get(idx).copied().unwrap_or(255.0);
    let hi = lut.get(idx + 1).copied().unwrap_or(255.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let out = (lo + (hi - lo) * frac + 0.5).min(255.0) as u8;
    out
}

fn sanitize_finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn sanitize_unit(v: f64) -> f64 {
    if v.is_finite() { v.clamp_or_lo(0.0, 1.0) } else { 0.0 }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn unit_to_u8(unit: f64) -> u8 {
    let scaled = (sanitize_unit(unit) * 255.0).round();
    scaled.clamp_or_lo(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::{Oklab, Rgba8};

    #[test]
    fn wcag_aa_and_aa_large_thresholds_and_symmetry() {
        // High contrast (21:1): passes both AA (4.5:1) and AA Large (3.0:1).
        assert!(Rgba8::BLACK.meets_wcag_aa(Rgba8::WHITE));
        assert!(Rgba8::WHITE.meets_wcag_aa(Rgba8::BLACK));
        assert!(Rgba8::BLACK.meets_wcag_aa_large(Rgba8::WHITE));
        assert!(Rgba8::WHITE.meets_wcag_aa_large(Rgba8::BLACK));

        // Low contrast (1:1 and ~1.6:1): fails both AA and AA Large.
        let light_gray = Rgba8::rgb(200, 200, 200);
        assert!(!Rgba8::WHITE.meets_wcag_aa(Rgba8::WHITE));
        assert!(!Rgba8::WHITE.meets_wcag_aa_large(Rgba8::WHITE));
        assert!(!light_gray.meets_wcag_aa(Rgba8::WHITE));
        assert!(!light_gray.meets_wcag_aa_large(Rgba8::WHITE));

        // Intermediate contrast (~3.36:1): passes AA Large (>= 3.0) but fails normal AA (< 4.5).
        let mid_gray = Rgba8::rgb(140, 140, 140);
        let ratio = mid_gray.contrast_ratio(Rgba8::WHITE);
        assert!((3.0..4.5).contains(&ratio), "expected ratio in [3.0, 4.5), got {ratio}");
        assert!(mid_gray.meets_wcag_aa_large(Rgba8::WHITE));
        assert!(Rgba8::WHITE.meets_wcag_aa_large(mid_gray));
        assert!(!mid_gray.meets_wcag_aa(Rgba8::WHITE));
        assert!(!Rgba8::WHITE.meets_wcag_aa(mid_gray));
    }

    #[test]
    fn oklab_distance_is_euclidean_metric_and_sanitizes_nonfinite() {
        let p = Oklab { l: 0.2, a: -0.1, b: 0.05, alpha: 1.0 };
        assert_eq!(p.distance(p), 0.0);

        // 3-4-5 right triangle in (L, a) with distinct alpha (alpha does not contribute to Delta E_OK).
        let q1 = Oklab { l: 0.2, a: 0.0, b: 0.0, alpha: 1.0 };
        let q2 = Oklab { l: 0.5, a: 0.4, b: 0.0, alpha: 0.25 };
        assert!((q1.distance(q2) - 0.5).abs() < 1e-15);
        assert!((q2.distance(q1) - 0.5).abs() < 1e-15);

        // 3D Euclidean distance across all three axes.
        let r1 = Oklab { l: 0.0, a: 0.0, b: 0.0, alpha: 1.0 };
        let r2 = Oklab { l: 0.2, a: 0.3, b: 0.6, alpha: 1.0 };
        assert!((r1.distance(r2) - 0.7).abs() < 1e-15);

        // Non-finite coordinates sanitize to 0.0.
        let nonfinite = Oklab { l: f64::NAN, a: f64::INFINITY, b: f64::NEG_INFINITY, alpha: f64::NAN };
        assert_eq!(nonfinite.distance(r1), 0.0);
    }

    #[test]
    fn exact_cubic_srgb_gamut_boundary_recovers_blue_chroma_and_primaries() {
        use super::Oklch;

        // Pure sRGB blue (#0000FF) sits in a concave OkLCH slice (L ≈ 0.452, C ≈ 0.313, H ≈ 264.05°):
        // the ray exits sRGB near C ≈ 0.266 and re-enters up to ~0.313. Naive binary search clips
        // prematurely at ~0.266; the exact cubic-root boundary solver must recover ~0.313.
        let blue_lch = Rgba8::rgb(0, 0, 255).to_oklch();
        let max_c = Oklch::max_srgb_chroma(blue_lch.l, blue_lch.h_deg);
        assert!(max_c > 0.310 && max_c < 0.316, "expected sRGB blue max chroma ~0.313, got {max_c} (blue L={}, H={})", blue_lch.l, blue_lch.h_deg);

        // Gamut mapping an out-of-gamut blue with higher chroma lands back on pure sRGB blue.
        let mapped_blue = Oklch::new(blue_lch.l, 0.40, blue_lch.h_deg).to_rgba8_gamut_mapped();
        assert_eq!(mapped_blue, Rgba8::rgb(0, 0, 255), "out-of-gamut blue should map to #0000FF");

        // All six sRGB primaries/secondaries round-trip through OkLCH gamut mapping.
        for primary in [
            Rgba8::rgb(255, 0, 0),
            Rgba8::rgb(0, 255, 0),
            Rgba8::rgb(0, 0, 255),
            Rgba8::rgb(0, 255, 255),
            Rgba8::rgb(255, 0, 255),
            Rgba8::rgb(255, 255, 0),
        ] {
            let lch = primary.to_oklch();
            let round = Oklch::new(lch.l, lch.c + 0.05, lch.h_deg).to_rgba8_gamut_mapped();
            assert!(
                round.r.abs_diff(primary.r) <= 1 && round.g.abs_diff(primary.g) <= 1 && round.b.abs_diff(primary.b) <= 1,
                "primary {primary:?} drifted to {round:?}"
            );
        }

        // Edge cases: black, white, out-of-range, and non-finite inputs return 0.0 cleanly.
        assert_eq!(Oklch::max_srgb_chroma(0.0, 264.0), 0.0);
        assert_eq!(Oklch::max_srgb_chroma(1.0, 264.0), 0.0);
        assert_eq!(Oklch::max_srgb_chroma(-0.5, 264.0), 0.0);
        assert_eq!(Oklch::max_srgb_chroma(f64::NAN, 264.0), 0.0);
        assert_eq!(Oklch::max_srgb_chroma(0.5, f64::INFINITY), 0.0);
    }

    #[test]
    fn closest_passing_contrast_converges_on_light_dark_and_mid_backgrounds() {
        // Already-passing pair returns self unchanged.
        assert_eq!(Rgba8::BLACK.closest_passing_contrast(Rgba8::WHITE, 4.5), Some(Rgba8::BLACK));
        assert_eq!(Rgba8::rgb(120, 120, 120).closest_passing_contrast(Rgba8::WHITE, 1.0), Some(Rgba8::rgb(120, 120, 120)));

        // Light yellow-amber on white: darkens in constant-hue OkLCH, meets AA (>= 4.5:1), preserves alpha.
        let amber = Rgba8::rgba(240, 228, 66, 200);
        let amber_on_white = amber.closest_passing_contrast(Rgba8::WHITE, 4.5).expect("amber on white must pass");
        assert!(amber_on_white.contrast_ratio(Rgba8::WHITE) >= 4.5);
        assert_eq!(amber_on_white.a, 200);
        let hue_diff = (amber.to_oklch().h_deg - amber_on_white.to_oklch().h_deg).abs();
        let hue_diff = hue_diff.min(360.0 - hue_diff);
        assert!(hue_diff < 2.0, "constant-hue OkLCH solver drifted hue by {hue_diff}°");

        // Dark blue on black: lightens in constant-hue OkLCH and meets AA (>= 4.5:1).
        let dark_blue = Rgba8::rgb(15, 35, 110);
        let blue_on_black = dark_blue.closest_passing_contrast(Rgba8::BLACK, 4.5).expect("dark blue on black must pass");
        assert!(blue_on_black.contrast_ratio(Rgba8::BLACK) >= 4.5);
        assert!(blue_on_black.to_oklch().l > dark_blue.to_oklch().l);

        // Mid-grey background (#767676): AA (4.5:1) is achievable in both directions; a lighter
        // input should step lighter (smaller |ΔL|) while a darker input steps darker.
        let mid_bg = Rgba8::rgb(118, 118, 118);
        let light_seed = Rgba8::rgb(200, 200, 200);
        let solved_light = light_seed.closest_passing_contrast(mid_bg, 3.0).expect("light seed on mid bg");
        assert!(solved_light.contrast_ratio(mid_bg) >= 3.0);
        assert!(solved_light.to_oklch().l > mid_bg.to_oklch().l, "lighter seed should move lighter, got {solved_light:?}");

        let dark_seed = Rgba8::rgb(60, 60, 60);
        let solved_dark = dark_seed.closest_passing_contrast(mid_bg, 3.0).expect("dark seed on mid bg");
        assert!(solved_dark.contrast_ratio(mid_bg) >= 3.0);
        assert!(solved_dark.to_oklch().l < mid_bg.to_oklch().l, "darker seed should move darker, got {solved_dark:?}");

        // Impossible targets return None.
        assert_eq!(Rgba8::rgb(120, 120, 120).closest_passing_contrast(mid_bg, 7.0), None);
        assert_eq!(Rgba8::BLACK.closest_passing_contrast(Rgba8::WHITE, 22.0), None);
        assert_eq!(Rgba8::BLACK.closest_passing_contrast(Rgba8::WHITE, f64::NAN), None);
        assert_eq!(Rgba8::BLACK.closest_passing_contrast(Rgba8::WHITE, f64::INFINITY), None);
    }
}
