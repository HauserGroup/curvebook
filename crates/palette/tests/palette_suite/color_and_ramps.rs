//! Color space conversion, ramp interpolation, and WCAG contrast invariants.

use curvebook_palette::colormap::{ColorRampError, MAX_CUSTOM_STOPS};
use curvebook_palette::{ColorRamp, ColorStop, Oklab, Oklch, Rgba8};
use serde::Deserialize;
use serde::de::value::Error as DeValueError;
use serde::de::{Deserializer, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};
use std::time::Instant;

/// Independent oracle clamp for finite `v` (`f64::clamp` is banned by `clippy.toml`).
fn clamp_finite(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Independent IEC 61966-2-1 sRGB EOTF + Björn Ottosson (2020) OKLab reference interpolation
/// (avoids self-oracle calls to `curvebook_palette::lerp_oklab`).
fn srgb_u8_to_linear(c: u8) -> f64 {
    let s = f64::from(c) / 255.0;
    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb_u8(v: f64) -> u8 {
    let c = clamp_finite(v, 0.0, 1.0);
    let s = if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (clamp_finite(s, 0.0, 1.0) * 255.0).round() as u8
}

fn reference_srgb_to_oklab(c: Rgba8) -> [f64; 3] {
    let r = srgb_u8_to_linear(c.r);
    let g = srgb_u8_to_linear(c.g);
    let b = srgb_u8_to_linear(c.b);
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

fn reference_oklab_lerp(a: Rgba8, b: Rgba8, t: f64) -> Rgba8 {
    let u = clamp_finite(t, 0.0, 1.0);
    let oa = reference_srgb_to_oklab(a);
    let ob = reference_srgb_to_oklab(b);
    let cap_l = oa[0] + (ob[0] - oa[0]) * u;
    let ca = oa[1] + (ob[1] - oa[1]) * u;
    let cb = oa[2] + (ob[2] - oa[2]) * u;
    let l = (cap_l + 0.396_337_777_4 * ca + 0.215_803_757_3 * cb).powi(3);
    let m = (cap_l - 0.105_561_345_8 * ca - 0.063_854_172_8 * cb).powi(3);
    let s = (cap_l - 0.089_484_177_5 * ca - 1.291_485_548_0 * cb).powi(3);
    let r = 4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s;
    let g = -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s;
    let bl = -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s;
    let alpha = (f64::from(a.a) + (f64::from(b.a) - f64::from(a.a)) * u).round() as u8;
    Rgba8::rgba(linear_to_srgb_u8(r), linear_to_srgb_u8(g), linear_to_srgb_u8(bl), alpha)
}

fn reference_linear_sample(stops: &[ColorStop], t: f64) -> Rgba8 {
    let mut valid: Vec<ColorStop> = stops
        .iter()
        .copied()
        .filter(|s| s.position.is_finite())
        .map(|s| ColorStop { position: clamp_finite(s.position, 0.0, 1.0), color: s.color })
        .collect();
    valid.sort_by(|a, b| a.position.total_cmp(&b.position));
    let Some(&first) = valid.first() else {
        return Rgba8::BLACK;
    };
    if t <= first.position {
        return first.color;
    }
    for pair in valid.windows(2) {
        let [left, right] = pair else { continue };
        if t <= right.position {
            let span = right.position - left.position;
            if span <= 1e-12 {
                return right.color;
            }
            return reference_oklab_lerp(left.color, right.color, (t - left.position) / span);
        }
    }
    valid.last().map_or(first.color, |last| last.color)
}

#[test]
fn r1_s01_07_custom_ramp_sample_matches_reference_for_edge_cases() -> Result<(), Box<dyn std::error::Error>> {
    let stops = vec![
        ColorStop { position: f64::NAN, color: Rgba8::rgb(1, 2, 3) },
        ColorStop { position: 0.5, color: Rgba8::rgb(255, 0, 0) },
        ColorStop { position: 0.5, color: Rgba8::rgb(128, 128, 0) },
        ColorStop { position: 0.5, color: Rgba8::rgb(0, 255, 0) },
        ColorStop { position: -0.25, color: Rgba8::rgb(10, 20, 30) },
        ColorStop { position: 1.5, color: Rgba8::rgb(240, 230, 220) },
        ColorStop { position: f64::INFINITY, color: Rgba8::WHITE },
    ];
    let raw_ramp = ColorRamp::Custom { stops: stops.clone() };
    let mut expected_buf = stops.clone();
    expected_buf.retain(|s| s.position.is_finite());

    for step in 0..=200 {
        let t = (step as f64) / 200.0;
        assert_eq!(raw_ramp.sample(t), reference_linear_sample(&stops, t), "mismatch at t={t}");
    }

    // Also validate hard step discontinuities through normalized constructor.
    let normalized = ColorRamp::custom(vec![
        ColorStop { position: 0.5, color: Rgba8::rgb(255, 0, 0) },
        ColorStop { position: 0.5, color: Rgba8::rgb(10, 20, 30) },
        ColorStop { position: 0.5, color: Rgba8::rgb(0, 0, 255) },
        ColorStop { position: 0.0, color: Rgba8::BLACK },
        ColorStop { position: 1.0, color: Rgba8::WHITE },
    ])?;
    assert_eq!(
        normalized.sample(0.4999999),
        ColorRamp::Custom {
            stops: vec![
                ColorStop { position: 0.0, color: Rgba8::BLACK },
                ColorStop { position: 0.5, color: Rgba8::rgb(255, 0, 0) },
                ColorStop { position: 0.5, color: Rgba8::rgb(10, 20, 30) },
                ColorStop { position: 0.5, color: Rgba8::rgb(0, 0, 255) },
                ColorStop { position: 1.0, color: Rgba8::WHITE },
            ]
        }
        .sample(0.4999999)
    );
    assert_eq!(
        normalized.sample(0.5000001),
        ColorRamp::Custom {
            stops: vec![
                ColorStop { position: 0.0, color: Rgba8::BLACK },
                ColorStop { position: 0.5, color: Rgba8::rgb(255, 0, 0) },
                ColorStop { position: 0.5, color: Rgba8::rgb(10, 20, 30) },
                ColorStop { position: 0.5, color: Rgba8::rgb(0, 0, 255) },
                ColorStop { position: 1.0, color: Rgba8::WHITE },
            ]
        }
        .sample(0.5000001)
    );
    if let ColorRamp::Custom { stops: kept } = normalized {
        assert_eq!(kept.len(), 4, "middle redundant stop at 0.5 should be deduped");
    }
    Ok(())
}

#[test]
fn r1_s01_07_custom_ramp_cost() {
    let n = 20_000usize;
    let stops: Vec<ColorStop> =
        (0..n).rev().map(|i| ColorStop { position: (i as f64) / ((n - 1) as f64), color: Rgba8::rgb((i % 256) as u8, 128, 64) }).collect();
    let ramp = ColorRamp::Custom { stops };
    let t0 = Instant::now();
    for k in 0..200 {
        let _ = std::hint::black_box(ramp.sample((k as f64) / 200.0));
    }
    let per = t0.elapsed().as_secs_f64() / 200.0;
    assert!(per < 20e-6, "per sample took {per:?}");
}

#[test]
fn r1_s01_07_custom_constructor_validation_and_bounds() {
    let too_many: Vec<ColorStop> =
        (0..=MAX_CUSTOM_STOPS).map(|i| ColorStop { position: (i as f64) / (MAX_CUSTOM_STOPS as f64), color: Rgba8::BLACK }).collect();
    assert_eq!(ColorRamp::custom(too_many.clone()), Err(ColorRampError::TooManyStops { count: MAX_CUSTOM_STOPS + 1, max: MAX_CUSTOM_STOPS }));
    assert_eq!(
        ColorRamp::Custom { stops: too_many }.validate(),
        Err(ColorRampError::TooManyStops { count: MAX_CUSTOM_STOPS + 1, max: MAX_CUSTOM_STOPS })
    );

    let non_finite = vec![ColorStop { position: 0.0, color: Rgba8::BLACK }, ColorStop { position: f64::NAN, color: Rgba8::WHITE }];
    assert_eq!(ColorRamp::custom(non_finite), Err(ColorRampError::NonFinitePosition { index: 1 }));
}

struct BombCustomRampDeserializer {
    count: usize,
    reported_hint: usize,
}

impl<'de> Deserializer<'de> for BombCustomRampDeserializer {
    type Error = DeValueError;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("unsupported"))
    }

    fn deserialize_enum<V: Visitor<'de>>(self, _name: &'static str, _variants: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_enum(self)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

impl<'de> EnumAccess<'de> for BombCustomRampDeserializer {
    type Error = DeValueError;
    type Variant = Self;

    fn variant_seed<V: serde::de::DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self::Variant), Self::Error> {
        let variant = seed.deserialize(serde::de::value::StrDeserializer::<DeValueError>::new("Custom"))?;
        Ok((variant, self))
    }
}

impl<'de> VariantAccess<'de> for BombCustomRampDeserializer {
    type Error = DeValueError;

    fn unit_variant(self) -> Result<(), Self::Error> {
        Err(serde::de::Error::custom("expected struct variant"))
    }
    fn newtype_variant_seed<T: serde::de::DeserializeSeed<'de>>(self, _seed: T) -> Result<T::Value, Self::Error> {
        Err(serde::de::Error::custom("expected struct variant"))
    }
    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("expected struct variant"))
    }
    fn struct_variant<V: Visitor<'de>>(self, _fields: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_map(CustomFieldsMap { count: self.count, reported_hint: self.reported_hint, done: false })
    }
}

struct CustomFieldsMap {
    count: usize,
    reported_hint: usize,
    done: bool,
}

impl<'de> MapAccess<'de> for CustomFieldsMap {
    type Error = DeValueError;

    fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error> {
        if self.done {
            return Ok(None);
        }
        self.done = true;
        let k = seed.deserialize(serde::de::value::StrDeserializer::<DeValueError>::new("stops"))?;
        Ok(Some(k))
    }

    fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error> {
        seed.deserialize(StopsSeqDe { remaining: self.count, idx: 0, reported_hint: self.reported_hint })
    }
}

struct StopsSeqDe {
    remaining: usize,
    idx: usize,
    reported_hint: usize,
}

impl<'de> Deserializer<'de> for StopsSeqDe {
    type Error = DeValueError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_seq(self)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

impl<'de> SeqAccess<'de> for StopsSeqDe {
    type Error = DeValueError;

    fn size_hint(&self) -> Option<usize> {
        Some(self.reported_hint)
    }

    fn next_element_seed<T: serde::de::DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error> {
        if self.idx >= self.remaining {
            return Ok(None);
        }
        assert!(self.idx <= MAX_CUSTOM_STOPS + 1, "deserializer kept reading past MAX_CUSTOM_STOPS!");
        let val = seed.deserialize(SingleStopDe { position: (self.idx as f64) / ((MAX_CUSTOM_STOPS + 1) as f64) })?;
        self.idx += 1;
        Ok(Some(val))
    }
}

struct SingleStopDe {
    position: f64,
}

impl<'de> Deserializer<'de> for SingleStopDe {
    type Error = DeValueError;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("expected struct"))
    }

    fn deserialize_struct<V: Visitor<'de>>(self, _name: &'static str, _fields: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_map(StopMap { step: 0, position: self.position })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}

struct StopMap {
    step: u8,
    position: f64,
}

impl<'de> MapAccess<'de> for StopMap {
    type Error = DeValueError;

    fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error> {
        let key = match self.step {
            0 => "position",
            1 => "color",
            _ => return Ok(None),
        };
        Ok(Some(seed.deserialize(serde::de::value::StrDeserializer::<DeValueError>::new(key))?))
    }

    fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error> {
        self.step += 1;
        match self.step {
            1 => seed.deserialize(serde::de::value::F64Deserializer::<DeValueError>::new(self.position)),
            _ => seed.deserialize(RgbaMapDe),
        }
    }
}

struct RgbaMapDe;

impl<'de> Deserializer<'de> for RgbaMapDe {
    type Error = DeValueError;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("expected Rgba8 struct"))
    }

    fn deserialize_struct<V: Visitor<'de>>(self, _name: &'static str, _fields: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_map(RgbaMap { step: 0 })
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}

struct RgbaMap {
    step: u8,
}

impl<'de> MapAccess<'de> for RgbaMap {
    type Error = DeValueError;

    fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error> {
        let key = match self.step {
            0 => "r",
            1 => "g",
            2 => "b",
            3 => "a",
            _ => return Ok(None),
        };
        Ok(Some(seed.deserialize(serde::de::value::StrDeserializer::<DeValueError>::new(key))?))
    }

    fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error> {
        self.step += 1;
        seed.deserialize(serde::de::value::U8Deserializer::<DeValueError>::new(255))
    }
}

#[test]
fn r1_s01_07_deserializer_stops_before_excessive_allocation() {
    let err = ColorRamp::deserialize(BombCustomRampDeserializer { count: MAX_CUSTOM_STOPS + 100, reported_hint: 100_000_000 });
    assert!(err.is_err(), "expected TooManyStops rejection during bounded deserialization");

    let res = ColorRamp::deserialize(BombCustomRampDeserializer { count: MAX_CUSTOM_STOPS, reported_hint: 100_000_000 });
    assert!(res.is_ok(), "256 stops should deserialize cleanly even with inflated size_hint: {res:?}");
    if let Ok(ok) = res {
        assert_eq!(ok.validate(), Ok(()));
    }
}

#[test]
fn r1_s01_07_in_place_stop_mutation_invalidates_large_ramp_cache() {
    let stops: Vec<ColorStop> =
        (0..128).map(|i| ColorStop { position: (i as f64) / 127.0, color: if i < 64 { Rgba8::BLACK } else { Rgba8::WHITE } }).collect();
    let mut ramp = ColorRamp::Custom { stops };
    let before = ramp.sample(0.25);
    assert_eq!(before, Rgba8::BLACK);

    if let ColorRamp::Custom { ref mut stops } = ramp {
        for s in stops.iter_mut() {
            s.color = Rgba8::rgb(200, 10, 20);
        }
    }
    assert_eq!(ramp.sample(0.25), Rgba8::rgb(200, 10, 20));
}

#[test]
fn fa_sec01_21_oklab_to_oklch_hue_strictly_below_360() {
    // Subnormal/tiny negative `b` near +a axis makes atan2(b, a).to_degrees() in (-1e-16, 0.0),
    // where `raw + 360.0` previously rounded to exact `360.0`.
    let near_pos_a = [
        Oklab { l: 0.7, a: 0.1, b: -1e-18, alpha: 1.0 },
        Oklab { l: 0.7, a: 0.1, b: -5e-324, alpha: 1.0 },
        Oklab { l: 0.5, a: 1.0, b: -1e-17, alpha: 1.0 },
        Oklab { l: 0.5, a: 0.0, b: 0.0, alpha: 1.0 },
        Oklab { l: 0.5, a: -0.0, b: -0.0, alpha: 1.0 },
    ];
    for lab in near_pos_a {
        let lch = lab.to_oklch();
        assert!(lch.h_deg.is_finite(), "hue must be finite for {lab:?}");
        assert!(lch.h_deg >= 0.0 && lch.h_deg < 360.0, "expected h_deg in [0, 360), got {} for {lab:?}", lch.h_deg);
    }
    assert_eq!(Oklab { l: 0.7, a: 0.1, b: -1e-18, alpha: 1.0 }.to_oklch().h_deg, 0.0);
    assert_eq!(Oklab { l: 0.5, a: -0.0, b: -0.0, alpha: 1.0 }.to_oklch().h_deg, 0.0);

    // Distinctly negative angle in quadrant IV remains close to 360 yet strictly < 360.
    let q4 = Oklab { l: 0.65, a: 0.2, b: -0.001, alpha: 1.0 }.to_oklch();
    assert!(q4.h_deg > 359.0 && q4.h_deg < 360.0, "got {}", q4.h_deg);
}

#[test]
fn fa_sec01_22_palette_manifest_removes_unused_math_dep() {
    let manifest = include_str!("../../Cargo.toml");
    assert!(!manifest.contains("curvebook-math"), "unused `curvebook-math` dependency must stay removed from palette/Cargo.toml");
}

#[test]
fn da_05_05_gamut_mapped_huge_finite_chroma_preserves_gamut_boundary() {
    // Regression for DA-05-05: huge finite chroma (>= 2e9) must map to the same hue-preserving
    // sRGB gamut boundary as chroma 0.5 instead of collapsing to achromatic grey.
    for hue in [25.0, 140.0, 250.0, 320.0] {
        let boundary = Oklch::new(0.65, 0.5, hue).to_rgba8_gamut_mapped();
        let huge = Oklch::new(0.65, 1e12, hue).to_rgba8_gamut_mapped();
        let max_c = Oklch::new(0.65, f64::MAX, hue).to_rgba8_gamut_mapped();
        assert_eq!(huge, boundary, "chroma 1e12 must match boundary for hue {hue}");
        assert_eq!(max_c, boundary, "chroma f64::MAX must match boundary for hue {hue}");
        // Verify the mapped colour is chromatic (not achromatic grey).
        assert!(boundary.r != boundary.g || boundary.g != boundary.b, "gamut boundary at L=0.65, hue={hue} must remain chromatic, got {boundary:?}");
    }
}

fn set_stop_color(ramp: &mut ColorRamp, idx: usize, color: Rgba8) -> f64 {
    let ColorRamp::Custom { stops } = ramp else { return f64::NAN };
    let Some(stop) = stops.get_mut(idx) else { return f64::NAN };
    stop.color = color;
    stop.position
}

#[test]
fn custom_ramp_in_place_mutation_is_never_served_from_stale_cache() {
    // oracle: analytical (sampling exactly at a stop position returns that stop's colour)
    let base = Rgba8 { r: 10, g: 20, b: 30, a: 255 };
    for n in [65_usize, 100, MAX_CUSTOM_STOPS] {
        // Descending positions make the ramp non-normalized, forcing the cached path.
        let stops: Vec<ColorStop> = (0..n).map(|i| ColorStop { position: 1.0 - (i as f64) / ((n - 1) as f64), color: base }).collect();
        let mut ramp = ColorRamp::Custom { stops };
        let _ = ramp.sample(0.5);
        for j in 0..n {
            let marker = Rgba8 { r: (j % 251) as u8, g: 200, b: 100, a: 255 };
            let pos = set_stop_color(&mut ramp, j, marker);
            assert_eq!(ramp.sample(pos), marker, "stale cache for n={n}, mutated stop {j}");
            set_stop_color(&mut ramp, j, base);
            assert_eq!(ramp.sample(pos), base, "stale cache after revert for n={n}, stop {j}");
        }
    }
}

#[test]
fn oklch_new_never_produces_360_degree_hue() {
    for h in [-1e-17, -1e-300, -f64::MIN_POSITIVE, 360.0, -360.0, 720.0, 359.999_999_999_999_9, f64::NAN, f64::INFINITY] {
        let hue = Oklch::new(0.5, 0.1, h).h_deg;
        assert!((0.0..360.0).contains(&hue), "h={h} gave {hue}");
    }
    assert_eq!(Oklch::new(0.5, 0.1, -1e-17).h_deg, 0.0);
}
