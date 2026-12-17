//! Continuous perceptual colormaps (Sequential: Viridis, Cividis, Plasma, Batlow, Lipari,
//! Grayscale; Diverging: Diverging Blue–Red, Bam, Berlin, PuOr) and custom user colour ramps for
//! heatmaps and multivariate bubble plots.
//!
//! Control stops derive from permissively licensed / public-domain published colormaps:
//! - Viridis & Plasma: van der Walt & Smith (CC0 1.0 Public Domain Dedication).
//! - Cividis: Nuñez, Anderton & Renslow, *PLOS ONE* 13(7):e0199239 (2018, public domain).
//! - Batlow, Lipari, Bam, Berlin: Fabio Crameri (2018), *Scientific colour maps* v8.0.1, Zenodo
//!   (`doi:10.5281/zenodo.1243862`) / Crameri, Shephard & Heron (2020), *Nature Communications*
//!   11:5444 (MIT Licence).
//! - PuOr: Cynthia A. Brewer, Mark Harrower & The Pennsylvania State University, *ColorBrewer 2.0*
//!   (Apache-2.0 Licence), 11-class diverging ramp ordered purple (`0.0`) to orange (`1.0`).
//!
//! The 17-stop tables (Viridis, Cividis, Plasma, Batlow, Lipari, Bam, Berlin) hold exact entries
//! of the published 256-entry lookup tables: stop `i` (`t = i / 16`) is LUT entry
//! `idx(i) = floor(i * 255 / 16 + 1/2)` (0, 16, 32, 48, 64, 80, 96, 112, 128, 143, 159, 175, 191,
//! 207, 223, 239, 255), with each `[0, 1]` channel `c` quantised to `round(255 * c)`.

use crate::clamp::SafeClamp;
use crate::space::{Rgba8, lerp_oklab};

/// 17 exact entries of the published 256-entry Viridis LUT at `t = 0/16 .. 16/16` (see module docs
/// for the index rule).
pub const VIRIDIS_STOPS: [Rgba8; 17] = [
    Rgba8::rgb(68, 1, 84),
    Rgba8::rgb(72, 24, 106),
    Rgba8::rgb(71, 45, 123),
    Rgba8::rgb(66, 64, 134),
    Rgba8::rgb(59, 82, 139),
    Rgba8::rgb(51, 99, 141),
    Rgba8::rgb(44, 114, 142),
    Rgba8::rgb(38, 130, 142),
    Rgba8::rgb(33, 145, 140),
    Rgba8::rgb(31, 159, 136),
    Rgba8::rgb(39, 173, 129),
    Rgba8::rgb(61, 188, 116),
    Rgba8::rgb(92, 200, 99),
    Rgba8::rgb(129, 211, 77),
    Rgba8::rgb(170, 220, 50),
    Rgba8::rgb(213, 226, 26),
    Rgba8::rgb(253, 231, 37),
];

/// 17 exact entries (`t = 0/16 .. 16/16`, module-doc index rule) of the published 256-entry CC0
/// Cividis LUT of Nuñez, Anderton & Renslow (*PLOS ONE* 13(7):e0199239, 2018; `viridisLite`).
pub const CIVIDIS_STOPS: [Rgba8; 17] = [
    Rgba8::rgb(0, 32, 77),
    Rgba8::rgb(0, 44, 105),
    Rgba8::rgb(6, 54, 110),
    Rgba8::rgb(45, 66, 108),
    Rgba8::rgb(65, 77, 107),
    Rgba8::rgb(82, 89, 108),
    Rgba8::rgb(97, 100, 111),
    Rgba8::rgb(111, 112, 115),
    Rgba8::rgb(125, 124, 120),
    Rgba8::rgb(139, 135, 121),
    Rgba8::rgb(155, 148, 119),
    Rgba8::rgb(172, 161, 116),
    Rgba8::rgb(188, 175, 111),
    Rgba8::rgb(206, 188, 104),
    Rgba8::rgb(224, 203, 94),
    Rgba8::rgb(242, 218, 80),
    Rgba8::rgb(255, 234, 70),
];

/// 17 exact entries (`t = 0/16 .. 16/16`, module-doc index rule) of the published 256-entry CC0
/// Plasma LUT of van der Walt & Smith (2015; Matplotlib `_plasma_data` / `viridisLite`).
pub const PLASMA_STOPS: [Rgba8; 17] = [
    Rgba8::rgb(13, 8, 135),
    Rgba8::rgb(49, 5, 151),
    Rgba8::rgb(76, 2, 161),
    Rgba8::rgb(102, 0, 167),
    Rgba8::rgb(126, 3, 168),
    Rgba8::rgb(149, 17, 161),
    Rgba8::rgb(170, 35, 149),
    Rgba8::rgb(188, 53, 135),
    Rgba8::rgb(204, 71, 120),
    Rgba8::rgb(217, 88, 106),
    Rgba8::rgb(229, 107, 93),
    Rgba8::rgb(240, 127, 79),
    Rgba8::rgb(248, 148, 65),
    Rgba8::rgb(253, 171, 51),
    Rgba8::rgb(253, 195, 40),
    Rgba8::rgb(249, 221, 37),
    Rgba8::rgb(240, 249, 33),
];

/// 17 exact entries (`t = 0/16 .. 16/16`, module-doc index rule) of the published 256-entry MIT
/// Crameri `batlow` sequential LUT (Crameri 2018 / Crameri, Shephard & Heron 2020, v8.0.1).
pub const BATLOW_STOPS: [Rgba8; 17] = [
    Rgba8::rgb(1, 25, 89),
    Rgba8::rgb(13, 49, 93),
    Rgba8::rgb(17, 67, 96),
    Rgba8::rgb(23, 82, 98),
    Rgba8::rgb(34, 96, 97),
    Rgba8::rgb(53, 106, 89),
    Rgba8::rgb(77, 115, 77),
    Rgba8::rgb(103, 123, 62),
    Rgba8::rgb(130, 130, 49),
    Rgba8::rgb(159, 137, 43),
    Rgba8::rgb(190, 144, 53),
    Rgba8::rgb(219, 149, 75),
    Rgba8::rgb(241, 157, 107),
    Rgba8::rgb(252, 168, 144),
    Rgba8::rgb(253, 180, 180),
    Rgba8::rgb(252, 191, 214),
    Rgba8::rgb(250, 204, 250),
];

/// 17 exact entries (`t = 0/16 .. 16/16`, module-doc index rule) of the published 256-entry MIT
/// Crameri `lipari` sequential LUT (Crameri 2018 / Crameri, Shephard & Heron 2020, v8.0.1).
pub const LIPARI_STOPS: [Rgba8; 17] = [
    Rgba8::rgb(3, 19, 38),
    Rgba8::rgb(9, 40, 68),
    Rgba8::rgb(24, 62, 97),
    Rgba8::rgb(54, 81, 118),
    Rgba8::rgb(82, 91, 122),
    Rgba8::rgb(101, 94, 119),
    Rgba8::rgb(120, 95, 114),
    Rgba8::rgb(141, 97, 109),
    Rgba8::rgb(165, 98, 103),
    Rgba8::rgb(190, 101, 97),
    Rgba8::rgb(216, 110, 94),
    Rgba8::rgb(232, 130, 101),
    Rgba8::rgb(233, 153, 115),
    Rgba8::rgb(229, 173, 130),
    Rgba8::rgb(231, 195, 152),
    Rgba8::rgb(240, 219, 183),
    Rgba8::rgb(253, 245, 218),
];

/// Symmetric perceptual diverging stops (`-1 -> 0 -> +1`) for correlation matrices.
pub const DIVERGING_BLUE_RED_STOPS: [Rgba8; 9] = [
    Rgba8::rgb(0x21, 0x66, 0xAC),
    Rgba8::rgb(0x43, 0x93, 0xC3),
    Rgba8::rgb(0x92, 0xC5, 0xDE),
    Rgba8::rgb(0xD1, 0xE5, 0xF0),
    Rgba8::rgb(0xF7, 0xF7, 0xF7),
    Rgba8::rgb(0xFD, 0xDB, 0xC7),
    Rgba8::rgb(0xF4, 0xA5, 0x82),
    Rgba8::rgb(0xD6, 0x60, 0x4D),
    Rgba8::rgb(0xB2, 0x18, 0x2B),
];

/// 17 exact entries (`t = 0/16 .. 16/16`, module-doc index rule) of the published 256-entry MIT
/// Crameri `bam` CVD-safe green–white–magenta diverging LUT (v8.0.1).
pub const BAM_STOPS: [Rgba8; 17] = [
    Rgba8::rgb(43, 66, 14),
    Rgba8::rgb(75, 91, 31),
    Rgba8::rgb(104, 113, 46),
    Rgba8::rgb(132, 135, 61),
    Rgba8::rgb(163, 159, 81),
    Rgba8::rgb(189, 186, 127),
    Rgba8::rgb(214, 212, 175),
    Rgba8::rgb(237, 236, 220),
    Rgba8::rgb(252, 248, 247),
    Rgba8::rgb(242, 223, 224),
    Rgba8::rgb(230, 191, 194),
    Rgba8::rgb(217, 158, 163),
    Rgba8::rgb(199, 127, 134),
    Rgba8::rgb(171, 103, 116),
    Rgba8::rgb(145, 81, 99),
    Rgba8::rgb(116, 57, 80),
    Rgba8::rgb(84, 30, 60),
];

/// 17 exact entries (`t = 0/16 .. 16/16`, module-doc index rule) of the published 256-entry MIT
/// Crameri `berlin` CVD-safe dark-center blue–black–terracotta diverging LUT (v8.0.1).
pub const BERLIN_STOPS: [Rgba8; 17] = [
    Rgba8::rgb(213, 221, 250),
    Rgba8::rgb(167, 189, 225),
    Rgba8::rgb(124, 159, 201),
    Rgba8::rgb(85, 132, 180),
    Rgba8::rgb(56, 107, 155),
    Rgba8::rgb(42, 80, 116),
    Rgba8::rgb(27, 52, 75),
    Rgba8::rgb(14, 25, 36),
    Rgba8::rgb(9, 6, 6),
    Rgba8::rgb(34, 18, 14),
    Rgba8::rgb(67, 35, 27),
    Rgba8::rgb(106, 57, 43),
    Rgba8::rgb(135, 84, 72),
    Rgba8::rgb(159, 110, 102),
    Rgba8::rgb(183, 137, 133),
    Rgba8::rgb(213, 170, 169),
    Rgba8::rgb(247, 208, 213),
];

/// ColorBrewer 2.0 11-class CVD-safe `PuOr` diverging stops ordered purple (`0.0`) to orange
/// (`1.0`) across a neutral light center (`#F7F7F7`, Apache-2.0).
pub const PUOR_STOPS: [Rgba8; 11] = [
    Rgba8::rgb(0x2D, 0x00, 0x4B),
    Rgba8::rgb(0x54, 0x27, 0x88),
    Rgba8::rgb(0x80, 0x73, 0xAC),
    Rgba8::rgb(0xB2, 0xAB, 0xD2),
    Rgba8::rgb(0xD8, 0xDA, 0xEB),
    Rgba8::rgb(0xF7, 0xF7, 0xF7),
    Rgba8::rgb(0xFE, 0xE0, 0xB6),
    Rgba8::rgb(0xFD, 0xB8, 0x63),
    Rgba8::rgb(0xE0, 0x82, 0x14),
    Rgba8::rgb(0xB3, 0x58, 0x06),
    Rgba8::rgb(0x7F, 0x3B, 0x08),
];

/// Monochrome continuous ramp from black (`0.0`) to white (`1.0`).
pub const GRAYSCALE_STOPS: [Rgba8; 2] = [Rgba8::BLACK, Rgba8::WHITE];

/// Scientific grouping of a continuous colormap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColormapKind {
    /// Monotonic magnitude ramp from low to high.
    Sequential,
    /// Symmetric ramp diverging from a central neutral reference (e.g. zero or fold-change 1).
    Diverging,
}

/// Hard ceiling on discrete colormap samples returned by [`ColormapId::sample_discrete`].
pub const MAX_DISCRETE_SAMPLES: usize = 4_096;

/// Built-in continuous colormap identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ColormapId {
    #[default]
    Viridis,
    Cividis,
    Plasma,
    Batlow,
    Lipari,
    DivergingBlueRed,
    Bam,
    Berlin,
    PuOr,
    Grayscale,
}

impl ColormapId {
    pub const SEQUENTIAL: [Self; 6] = [Self::Viridis, Self::Cividis, Self::Plasma, Self::Batlow, Self::Lipari, Self::Grayscale];

    pub const DIVERGING: [Self; 4] = [Self::DivergingBlueRed, Self::Bam, Self::Berlin, Self::PuOr];

    pub const ALL: [Self; 10] = [
        Self::Viridis,
        Self::Cividis,
        Self::Plasma,
        Self::Batlow,
        Self::Lipari,
        Self::Grayscale,
        Self::DivergingBlueRed,
        Self::Bam,
        Self::Berlin,
        Self::PuOr,
    ];

    /// Scientific grouping (sequential vs. diverging) for picker UIs and defaults.
    #[must_use]
    pub const fn kind(self) -> ColormapKind {
        match self {
            Self::Viridis | Self::Cividis | Self::Plasma | Self::Batlow | Self::Lipari | Self::Grayscale => ColormapKind::Sequential,
            Self::DivergingBlueRed | Self::Bam | Self::Berlin | Self::PuOr => ColormapKind::Diverging,
        }
    }

    /// Display label for inspector dropdowns.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Viridis => "Viridis",
            Self::Cividis => "Cividis (CVD-Optimized)",
            Self::Plasma => "Plasma",
            Self::Batlow => "Batlow",
            Self::Lipari => "Lipari",
            Self::DivergingBlueRed => "Diverging Blue-Red",
            Self::Bam => "Bam (Green-Magenta)",
            Self::Berlin => "Berlin (Dark Center)",
            Self::PuOr => "PuOr (Unbalanced)",
            Self::Grayscale => "Grayscale",
        }
    }

    /// Reference control stops uniformly spaced on `[0.0, 1.0]`.
    #[must_use]
    pub const fn stops(self) -> &'static [Rgba8] {
        match self {
            Self::Viridis => &VIRIDIS_STOPS,
            Self::Cividis => &CIVIDIS_STOPS,
            Self::Plasma => &PLASMA_STOPS,
            Self::Batlow => &BATLOW_STOPS,
            Self::Lipari => &LIPARI_STOPS,
            Self::DivergingBlueRed => &DIVERGING_BLUE_RED_STOPS,
            Self::Bam => &BAM_STOPS,
            Self::Berlin => &BERLIN_STOPS,
            Self::PuOr => &PUOR_STOPS,
            Self::Grayscale => &GRAYSCALE_STOPS,
        }
    }

    /// Evaluate the colormap at normalized position `t` in `[0.0, 1.0]` using perceptual Oklab
    /// interpolation between bracketing control stops. Non-finite `t` maps safely to `0.0`.
    #[must_use]
    pub fn sample(self, t: f64) -> Rgba8 {
        sample_uniform_stops(self.stops(), t)
    }

    /// Sample `n` evenly spaced discrete colours across `[0.0, 1.0]`, clamped to
    /// [`MAX_DISCRETE_SAMPLES`].
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn sample_discrete(self, n: usize) -> Vec<Rgba8> {
        match n.min(MAX_DISCRETE_SAMPLES) {
            0 => Vec::new(),
            1 => vec![self.sample(0.5)],
            count => {
                let denom = (count - 1) as f64;
                (0..count).map(|i| self.sample((i as f64) / denom)).collect()
            }
        }
    }
}

/// Maximum number of custom colour stops permitted in a deserialized or validated ramp.
pub const MAX_CUSTOM_STOPS: usize = 256;

/// Validation errors returned when constructing or validating a [`ColorRamp::Custom`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorRampError {
    /// More than [`MAX_CUSTOM_STOPS`] custom stops were provided.
    TooManyStops { count: usize, max: usize },
    /// A stop had a non-finite (`NaN` or `±inf`) position.
    NonFinitePosition { index: usize },
}

impl std::fmt::Display for ColorRampError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyStops { count, max } => {
                write!(f, "custom color ramp has {count} stops, exceeding maximum of {max}")
            }
            Self::NonFinitePosition { index } => {
                write!(f, "custom color ramp stop at index {index} has a non-finite position")
            }
        }
    }
}

impl std::error::Error for ColorRampError {}

/// Positioned colour stop in `[0.0, 1.0]` for user-defined gradients.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ColorStop {
    pub position: f64,
    pub color: Rgba8,
}

/// User-configurable continuous colour ramp (either a named colormap or custom stops).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub enum ColorRamp {
    Named { id: ColormapId, reversed: bool },
    Custom { stops: Vec<ColorStop> },
}

impl<'de> serde::Deserialize<'de> for ColorRamp {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        enum ColorRampDe {
            Named {
                id: ColormapId,
                reversed: bool,
            },
            Custom {
                #[serde(deserialize_with = "deserialize_bounded_stops")]
                stops: Vec<ColorStop>,
            },
        }

        match ColorRampDe::deserialize(deserializer)? {
            ColorRampDe::Named { id, reversed } => Ok(Self::Named { id, reversed }),
            ColorRampDe::Custom { stops } => Ok(Self::Custom { stops }),
        }
    }
}

fn deserialize_bounded_stops<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<ColorStop>, D::Error> {
    struct StopsVisitor;

    impl<'de> serde::de::Visitor<'de> for StopsVisitor {
        type Value = Vec<ColorStop>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(formatter, "a sequence of at most {MAX_CUSTOM_STOPS} ColorStop entries")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let hint = seq.size_hint().unwrap_or(0).min(MAX_CUSTOM_STOPS);
            let mut stops = Vec::with_capacity(hint);
            while let Some(stop) = seq.next_element::<ColorStop>()? {
                if stops.len() >= MAX_CUSTOM_STOPS {
                    return Err(serde::de::Error::custom(ColorRampError::TooManyStops { count: stops.len() + 1, max: MAX_CUSTOM_STOPS }));
                }
                if !stop.position.is_finite() {
                    return Err(serde::de::Error::custom(ColorRampError::NonFinitePosition { index: stops.len() }));
                }
                stops.push(stop);
            }
            normalize_custom_stops(&mut stops);
            Ok(stops)
        }
    }

    deserializer.deserialize_seq(StopsVisitor)
}

impl Default for ColorRamp {
    fn default() -> Self {
        Self::Named { id: ColormapId::Viridis, reversed: false }
    }
}

impl ColorRamp {
    /// Construct and normalize a validated custom colour ramp.
    ///
    /// Rejects ramps exceeding [`MAX_CUSTOM_STOPS`] or containing non-finite stop
    /// positions; otherwise clamps positions to `[0.0, 1.0]`, stably sorts by
    /// position, and collapses redundant stops at identical positions.
    pub fn custom(mut stops: Vec<ColorStop>) -> Result<Self, ColorRampError> {
        validate_custom_stops(&stops)?;
        normalize_custom_stops(&mut stops);
        Ok(Self::Custom { stops })
    }

    /// Validate that custom stops stay within [`MAX_CUSTOM_STOPS`] and have finite positions.
    pub fn validate(&self) -> Result<(), ColorRampError> {
        match self {
            Self::Named { .. } => Ok(()),
            Self::Custom { stops } => validate_custom_stops(stops),
        }
    }

    /// Sample at normalized position `t` in `[0.0, 1.0]`.
    #[must_use]
    pub fn sample(&self, t: f64) -> Rgba8 {
        let clamped = if t.is_finite() { t.clamp_or_lo(0.0, 1.0) } else { 0.0 };
        match self {
            Self::Named { id, reversed } => {
                let u = if *reversed { 1.0 - clamped } else { clamped };
                id.sample(u)
            }
            Self::Custom { stops } => sample_custom_stops(stops, clamped),
        }
    }
}

fn validate_custom_stops(stops: &[ColorStop]) -> Result<(), ColorRampError> {
    if stops.len() > MAX_CUSTOM_STOPS {
        return Err(ColorRampError::TooManyStops { count: stops.len(), max: MAX_CUSTOM_STOPS });
    }
    for (index, stop) in stops.iter().enumerate() {
        if !stop.position.is_finite() {
            return Err(ColorRampError::NonFinitePosition { index });
        }
    }
    Ok(())
}

/// Clamp a finite stop position into `[0, 1]` and canonicalise `-0.0` to `+0.0`.
fn canonical_stop_position(position: f64) -> f64 {
    let clamped = position.clamp_or_lo(0.0, 1.0);
    if clamped == 0.0 { 0.0 } else { clamped }
}

fn normalize_custom_stops(stops: &mut Vec<ColorStop>) {
    for stop in stops.iter_mut() {
        stop.position = canonical_stop_position(stop.position);
    }
    stops.sort_by(|a, b| a.position.total_cmp(&b.position));
    if stops.len() <= 1 {
        return;
    }

    let len = stops.len();
    let mut write = 0usize;
    let mut i = 0usize;
    while i < len {
        let Some(&first) = stops.get(i) else { break };
        let mut end = i + 1;
        while stops.get(end).is_some_and(|s| s.position == first.position) {
            end += 1;
        }
        let last = stops.get(end - 1).copied().unwrap_or(first);
        if let Some(slot) = stops.get_mut(write) {
            *slot = first;
            write += 1;
        }
        // Keep the trailing stop when the colour jumps at this position so hard step gradients are preserved.
        if last.color != first.color
            && let Some(slot) = stops.get_mut(write)
        {
            *slot = last;
            write += 1;
        }
        i = end;
    }
    stops.truncate(write);
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
fn sample_uniform_stops(stops: &[Rgba8], t: f64) -> Rgba8 {
    let Some(&first) = stops.first() else {
        return Rgba8::BLACK;
    };
    if stops.len() == 1 {
        return first;
    }
    let u = if t.is_finite() { t.clamp_or_lo(0.0, 1.0) } else { 0.0 };
    let max_idx = stops.len() - 1;
    let scaled = u * (max_idx as f64);
    let idx = (scaled.floor() as usize).min(max_idx);
    if idx >= max_idx {
        return stops.last().copied().unwrap_or(first);
    }
    let frac = scaled - (idx as f64);
    let c0 = stops.get(idx).copied().unwrap_or(first);
    let c1 = stops.get(idx + 1).copied().unwrap_or(c0);
    lerp_oklab(c0, c1, frac)
}

fn is_normalized_stops(stops: &[ColorStop]) -> bool {
    let mut prev = -1.0_f64;
    for s in stops {
        let p = s.position;
        if !p.is_finite() || !(0.0..=1.0).contains(&p) || p < prev || (p == 0.0 && p.is_sign_negative()) {
            return false;
        }
        prev = p;
    }
    true
}

fn interpolate_stops(left: ColorStop, right: ColorStop, t: f64) -> Rgba8 {
    let span = right.position - left.position;
    if span <= 1e-12 {
        return right.color;
    }
    lerp_oklab(left.color, right.color, (t - left.position) / span)
}

fn sample_custom_stops(stops: &[ColorStop], t: f64) -> Rgba8 {
    if stops.is_empty() {
        return Rgba8::BLACK;
    }
    // Validation rejects more than MAX_CUSTOM_STOPS; for unvalidated oversized ramps only the first
    // MAX_CUSTOM_STOPS are used so per-sample cost (including the full cache fingerprint) stays bounded.
    let stops = stops.get(..MAX_CUSTOM_STOPS).unwrap_or(stops);
    // Already-normalized ramps of any size are sampled directly: no cache, so in-place edits are seen.
    if is_normalized_stops(stops) {
        return sample_normalized_stops(stops, t);
    }
    if stops.len() <= 64 {
        return sample_custom_stops_unsorted(stops, t);
    }
    sample_large_custom_stops(stops, t)
}

fn sample_normalized_stops(stops: &[ColorStop], t: f64) -> Rgba8 {
    let idx = stops.partition_point(|s| s.position < t);
    if idx == 0 {
        return stops.first().map_or(Rgba8::BLACK, |s| s.color);
    }
    let Some(&right) = stops.get(idx) else {
        return stops.last().map_or(Rgba8::BLACK, |s| s.color);
    };
    let Some(&left) = stops.get(idx - 1) else {
        return right.color;
    };
    interpolate_stops(left, right, t)
}

#[inline(always)]
fn stop_word(s: &ColorStop) -> u64 {
    let col = (s.color.r as u64) | ((s.color.g as u64) << 8) | ((s.color.b as u64) << 16) | ((s.color.a as u64) << 24);
    s.position.to_bits() ^ col.rotate_left(17)
}

/// Hash of every stop (length, address, positions and colours) used to invalidate the ramp cache.
///
/// Four independent multiply-rotate lanes keep the full O(n) pass cheap enough for oversized ramps;
/// a subsampled fingerprint would serve stale colours after in-place edits of unsampled stops.
fn fingerprint_stops(stops: &[ColorStop]) -> (u64, u64) {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut lanes = [0x243F_6A88_85A3_08D3_u64, 0x1319_8A2E_0370_7344, 0xA409_3822_299F_31D0, 0x082E_FA98_EC4E_6C89];
    let (chunks, remainder) = stops.as_chunks::<4>();
    for chunk in chunks {
        for (lane, s) in lanes.iter_mut().zip(chunk) {
            *lane = (lane.rotate_left(23) ^ stop_word(s)).wrapping_mul(K);
        }
    }
    let mut tail = 0x452821E638D01377_u64;
    for s in remainder {
        tail = (tail.rotate_left(23) ^ stop_word(s)).wrapping_mul(K);
    }
    let mut h0 = (stops.len() as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ tail;
    let mut h1 = (stops.as_ptr() as usize as u64).wrapping_mul(0xA076_1D64_78BD_642F);
    for (i, lane) in lanes.iter().enumerate() {
        h0 = (h0.rotate_left(17) ^ lane).wrapping_mul(K);
        h1 = (h1.rotate_left(29) ^ lane.rotate_left(i as u32 * 8 + 1)).wrapping_mul(0x94D0_49BB_1331_11EB);
    }
    (h0, h1)
}

struct CachedRamp {
    len: usize,
    fingerprint: (u64, u64),
    normalized: Vec<ColorStop>,
}

std::thread_local! {
    static CUSTOM_RAMP_CACHE: std::cell::RefCell<Option<CachedRamp>> = const { std::cell::RefCell::new(None) };
}

fn sample_large_custom_stops(stops: &[ColorStop], t: f64) -> Rgba8 {
    let fp = fingerprint_stops(stops);
    let len = stops.len();
    let res = CUSTOM_RAMP_CACHE.try_with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return None;
        };
        let needs_rebuild = match slot.as_ref() {
            Some(entry) => entry.len != len || entry.fingerprint != fp,
            None => true,
        };
        if needs_rebuild {
            let mut valid = Vec::with_capacity(stops.len());
            for s in stops {
                if s.position.is_finite() {
                    valid.push(ColorStop { position: canonical_stop_position(s.position), color: s.color });
                }
            }
            valid.sort_by(|a, b| a.position.total_cmp(&b.position));
            *slot = Some(CachedRamp { len, fingerprint: fp, normalized: valid });
        }
        slot.as_ref().map(|entry| if entry.normalized.is_empty() { Rgba8::BLACK } else { sample_normalized_stops(&entry.normalized, t) })
    });
    match res {
        Ok(Some(color)) => color,
        _ => sample_custom_stops_unsorted(stops, t),
    }
}

fn sample_custom_stops_unsorted(stops: &[ColorStop], t: f64) -> Rgba8 {
    let mut best_left_pos = -1.0_f64;
    let mut best_left_idx = usize::MAX;
    let mut best_right_pos = 2.0_f64;
    let mut best_right_idx = usize::MAX;
    for (idx, s) in stops.iter().enumerate() {
        let raw = s.position;
        if !raw.is_finite() {
            continue;
        }
        let p = raw.clamp_or_lo(0.0, 1.0);
        if p < t {
            if p >= best_left_pos {
                best_left_pos = p;
                best_left_idx = idx;
            }
        } else if p < best_right_pos {
            best_right_pos = p;
            best_right_idx = idx;
        }
    }
    match (stops.get(best_left_idx), stops.get(best_right_idx)) {
        (None, None) => Rgba8::BLACK,
        (None, Some(right)) => right.color,
        (Some(left), None) => left.color,
        (Some(left), Some(right)) => {
            interpolate_stops(ColorStop { position: best_left_pos, color: left.color }, ColorStop { position: best_right_pos, color: right.color }, t)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ColorStop, is_normalized_stops};
    use crate::space::Rgba8;

    fn stop(position: f64) -> ColorStop {
        ColorStop { position, color: Rgba8::BLACK }
    }

    #[test]
    fn is_normalized_stops_accepts_sorted_unit_stops_and_rejects_invalid() {
        assert!(is_normalized_stops(&[]));
        assert!(is_normalized_stops(&[stop(0.0)]));
        assert!(is_normalized_stops(&[stop(0.0), stop(0.5), stop(0.5), stop(1.0)]));

        // Unsorted stops
        assert!(!is_normalized_stops(&[stop(0.6), stop(0.4)]));
        // Out of [0, 1] range
        assert!(!is_normalized_stops(&[stop(-0.01), stop(0.5)]));
        assert!(!is_normalized_stops(&[stop(0.5), stop(1.01)]));
        // Negative zero is non-canonical
        assert!(!is_normalized_stops(&[stop(-0.0), stop(1.0)]));
        // Non-finite positions
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!is_normalized_stops(&[stop(0.0), stop(bad)]));
        }
    }
}
