//! License-clean, colorblind-safe categorical palettes from published scientific literature:
//! - Okabe & Ito (2008), *Color Universal Design (CUD)* / Wong (2011), *Nature Methods* 8:441.
//! - Paul Tol (2021), *Colour Schemes*, SRON/EPS/TN/09-002 (Bright, Muted, High-Contrast, Vibrant).
//! - Cynthia A. Brewer, Mark Harrower & The Pennsylvania State University, *ColorBrewer 2.0*
//!   (`Set2`, `Dark2`, Apache-2.0 Licence).
//! - Curvebook and Curvebook bright, the house palettes: Curvebook adapts Paul Tol's Muted scheme and
//!   Curvebook bright follows the light/dark structure of Okabe & Ito (2008).
//! - Publication monochrome grayscale steps for print journals.

use crate::cvd::{CvdKind, simulate_cvd};
use crate::space::Rgba8;

/// Dark navy ink drawn around marks in the house colours (see [`is_house_colour`]).
pub const CURVEBOOK_INK: Rgba8 = Rgba8::rgb(0x17, 0x19, 0x2A);

/// Curvebook, the default palette: 8 colours adapted from Paul Tol's Muted scheme
/// (SRON/EPS/TN/09-002), in series order.
pub const CURVEBOOK: &[Rgba8] = &[
    Rgba8::rgb(0x3A, 0x15, 0x9B), // indigo
    Rgba8::rgb(0xEA, 0x62, 0x70), // coral
    Rgba8::rgb(0x05, 0x66, 0x35), // forest
    Rgba8::rgb(0xED, 0xC1, 0x53), // honey
    Rgba8::rgb(0x4F, 0xC1, 0xEE), // sky
    Rgba8::rgb(0x70, 0x12, 0x52), // plum
    Rgba8::rgb(0x0F, 0xA3, 0x9F), // teal
    Rgba8::rgb(0x83, 0x7E, 0x11), // olive
];

/// Curvebook bright: 8 vivid colours for slides and posters, matched slot by slot to [`CURVEBOOK`]
/// except slot 7, which is ink.
pub const CURVEBOOK_BRIGHT: &[Rgba8] = &[
    Rgba8::rgb(0x38, 0x3C, 0xBA), // cobalt
    Rgba8::rgb(0xF1, 0x30, 0x0B), // hot red
    Rgba8::rgb(0x22, 0x8E, 0x71), // emerald
    Rgba8::rgb(0xF4, 0xA1, 0x25), // marigold
    Rgba8::rgb(0x70, 0xCD, 0xE9), // aqua
    Rgba8::rgb(0xBA, 0x61, 0xD3), // orchid
    CURVEBOOK_INK,
    Rgba8::rgb(0xE9, 0xF4, 0x65), // citron
];

// Named Okabe–Ito (2008) universal-design colour swatches.
pub const OKABE_ITO_BLUE: Rgba8 = Rgba8::rgb(0x00, 0x72, 0xB2);
pub const OKABE_ITO_VERMILION: Rgba8 = Rgba8::rgb(0xD5, 0x5E, 0x00);
pub const OKABE_ITO_BLUISH_GREEN: Rgba8 = Rgba8::rgb(0x00, 0x9E, 0x73);
pub const OKABE_ITO_ORANGE: Rgba8 = Rgba8::rgb(0xE6, 0x9F, 0x00);
pub const OKABE_ITO_SKY_BLUE: Rgba8 = Rgba8::rgb(0x56, 0xB4, 0xE9);
pub const OKABE_ITO_REDDISH_PURPLE: Rgba8 = Rgba8::rgb(0xCC, 0x79, 0xA7);
pub const OKABE_ITO_YELLOW: Rgba8 = Rgba8::rgb(0xF0, 0xE4, 0x42);
pub const OKABE_ITO_BLACK: Rgba8 = Rgba8::rgb(0x00, 0x00, 0x00);

/// All 8 Okabe–Ito (2008) colorblind-safe swatches ordered so multi-series plots begin with
/// high-contrast chromatic series on white figure paper.
pub const OKABE_ITO: &[Rgba8] = &[
    OKABE_ITO_BLUE,
    OKABE_ITO_VERMILION,
    OKABE_ITO_BLUISH_GREEN,
    OKABE_ITO_ORANGE,
    OKABE_ITO_SKY_BLUE,
    OKABE_ITO_REDDISH_PURPLE,
    OKABE_ITO_YELLOW,
    OKABE_ITO_BLACK,
];

/// Paul Tol's 7-colour Bright qualitative scheme (SRON/EPS/TN/09-002).
pub const PAUL_TOL_BRIGHT: &[Rgba8] = &[
    Rgba8::rgb(0x44, 0x77, 0xAA), // blue
    Rgba8::rgb(0xEE, 0x66, 0x77), // red/rose
    Rgba8::rgb(0x22, 0x88, 0x33), // green
    Rgba8::rgb(0xCC, 0xBB, 0x44), // yellow
    Rgba8::rgb(0x66, 0xCC, 0xEE), // cyan
    Rgba8::rgb(0xAA, 0x33, 0x77), // purple
    Rgba8::rgb(0xBB, 0xBB, 0xBB), // grey
];

/// Paul Tol's 9-colour Muted qualitative scheme (SRON/EPS/TN/09-002).
pub const PAUL_TOL_MUTED: &[Rgba8] = &[
    Rgba8::rgb(0x33, 0x22, 0x88), // indigo
    Rgba8::rgb(0x88, 0xCC, 0xEE), // cyan
    Rgba8::rgb(0x44, 0xAA, 0x99), // teal
    Rgba8::rgb(0x11, 0x77, 0x33), // green
    Rgba8::rgb(0x99, 0x99, 0x33), // olive
    Rgba8::rgb(0xDD, 0xCC, 0x77), // sand
    Rgba8::rgb(0xCC, 0x66, 0x77), // rose
    Rgba8::rgb(0x88, 0x22, 0x55), // wine
    Rgba8::rgb(0xAA, 0x44, 0x99), // purple
];

/// Paul Tol's 3-colour High-Contrast qualitative scheme (also distinct in monochrome print).
pub const PAUL_TOL_HIGH_CONTRAST: &[Rgba8] = &[
    Rgba8::rgb(0x00, 0x44, 0x88), // dark blue
    Rgba8::rgb(0xDD, 0xAA, 0x33), // ochre
    Rgba8::rgb(0xBB, 0x55, 0x66), // red
];

/// Paul Tol's 7-colour Vibrant qualitative scheme (SRON/EPS/TN/09-002).
pub const PAUL_TOL_VIBRANT: &[Rgba8] = &[
    Rgba8::rgb(0x00, 0x77, 0xBB), // blue
    Rgba8::rgb(0x33, 0xBB, 0xEE), // cyan
    Rgba8::rgb(0x00, 0x99, 0x88), // teal
    Rgba8::rgb(0xEE, 0x77, 0x33), // orange
    Rgba8::rgb(0xCC, 0x33, 0x11), // red
    Rgba8::rgb(0xEE, 0x33, 0x77), // magenta
    Rgba8::rgb(0xBB, 0xBB, 0xBB), // grey
];

/// ColorBrewer 2.0 8-colour `Set2` qualitative scheme (soft fills for bars, boxes, and ribbons;
/// Apache-2.0).
pub const COLORBREWER_SET2: &[Rgba8] = &[
    Rgba8::rgb(0x66, 0xC2, 0xA5), // teal
    Rgba8::rgb(0xFC, 0x8D, 0x62), // coral
    Rgba8::rgb(0x8D, 0xA0, 0xCB), // periwinkle
    Rgba8::rgb(0xE7, 0x8A, 0xC3), // pink
    Rgba8::rgb(0xA6, 0xD8, 0x54), // lime
    Rgba8::rgb(0xFF, 0xD9, 0x2F), // yellow
    Rgba8::rgb(0xE5, 0xC4, 0x94), // tan
    Rgba8::rgb(0xB3, 0xB3, 0xB3), // grey
];

/// ColorBrewer 2.0 8-colour `Dark2` qualitative scheme (deep saturated tones for lines and
/// markers on white paper; Apache-2.0).
pub const COLORBREWER_DARK2: &[Rgba8] = &[
    Rgba8::rgb(0x1B, 0x9E, 0x77), // teal
    Rgba8::rgb(0xD9, 0x5F, 0x02), // burnt orange
    Rgba8::rgb(0x75, 0x70, 0xB3), // slate purple
    Rgba8::rgb(0xE7, 0x29, 0x8A), // magenta
    Rgba8::rgb(0x66, 0xA6, 0x1E), // leaf green
    Rgba8::rgb(0xE6, 0xAB, 0x02), // mustard
    Rgba8::rgb(0xA6, 0x76, 0x1D), // ochre brown
    Rgba8::rgb(0x66, 0x66, 0x66), // charcoal grey
];

/// Monochrome grayscale palette for black-and-white print journal submission.
pub const MONOCHROME_PRINT: &[Rgba8] = &[
    Rgba8::rgb(0x14, 0x14, 0x14),
    Rgba8::rgb(0x52, 0x52, 0x52),
    Rgba8::rgb(0x85, 0x85, 0x85),
    Rgba8::rgb(0xB8, 0xB8, 0xB8),
    Rgba8::rgb(0x33, 0x33, 0x33),
    Rgba8::rgb(0x6B, 0x6B, 0x6B),
    Rgba8::rgb(0x9E, 0x9E, 0x9E),
    Rgba8::rgb(0xD1, 0xD1, 0xD1),
];

/// Whether `color` (ignoring opacity) is a [`CURVEBOOK`] or [`CURVEBOOK_BRIGHT`] swatch. Figures
/// outline marks in these colours with [`CURVEBOOK_INK`] and edge the faint ones when drawn as lines.
#[must_use]
pub fn is_house_colour(color: Rgba8) -> bool {
    let opaque = color.with_alpha(255);
    CURVEBOOK.contains(&opaque) || CURVEBOOK_BRIGHT.contains(&opaque)
}

/// Identifier for built-in qualitative scientific colour palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum PaletteId {
    #[default]
    Curvebook,
    CurvebookBright,
    OkabeIto,
    PaulTolBright,
    PaulTolMuted,
    PaulTolHighContrast,
    PaulTolVibrant,
    ColorBrewerSet2,
    ColorBrewerDark2,
    MonochromePrint,
}

impl PaletteId {
    pub const ALL: [Self; 10] = [
        Self::Curvebook,
        Self::CurvebookBright,
        Self::OkabeIto,
        Self::PaulTolBright,
        Self::PaulTolMuted,
        Self::PaulTolHighContrast,
        Self::PaulTolVibrant,
        Self::ColorBrewerSet2,
        Self::ColorBrewerDark2,
        Self::MonochromePrint,
    ];

    /// Human-readable display title.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Curvebook => "Curvebook",
            Self::CurvebookBright => "Curvebook bright",
            Self::OkabeIto => "Okabe-Ito (Colorblind-Safe)",
            Self::PaulTolBright => "Paul Tol Bright",
            Self::PaulTolMuted => "Paul Tol Muted",
            Self::PaulTolHighContrast => "Paul Tol High-Contrast",
            Self::PaulTolVibrant => "Paul Tol Vibrant",
            Self::ColorBrewerSet2 => "ColorBrewer Set2",
            Self::ColorBrewerDark2 => "ColorBrewer Dark2",
            Self::MonochromePrint => "Monochrome Print",
        }
    }

    /// Ordered colour swatches in this palette (guaranteed non-empty).
    #[must_use]
    pub const fn swatches(self) -> &'static [Rgba8] {
        match self {
            Self::Curvebook => CURVEBOOK,
            Self::CurvebookBright => CURVEBOOK_BRIGHT,
            Self::OkabeIto => OKABE_ITO,
            Self::PaulTolBright => PAUL_TOL_BRIGHT,
            Self::PaulTolMuted => PAUL_TOL_MUTED,
            Self::PaulTolHighContrast => PAUL_TOL_HIGH_CONTRAST,
            Self::PaulTolVibrant => PAUL_TOL_VIBRANT,
            Self::ColorBrewerSet2 => COLORBREWER_SET2,
            Self::ColorBrewerDark2 => COLORBREWER_DARK2,
            Self::MonochromePrint => MONOCHROME_PRINT,
        }
    }

    /// Deterministically pick a series colour by cyclic 0-based index.
    #[must_use]
    pub fn color_at(self, index: usize) -> Rgba8 {
        let list = self.swatches();
        let Some(&first) = list.first() else {
            return Rgba8::BLACK;
        };
        list.get(index % list.len()).copied().unwrap_or(first)
    }

    /// Materialize a [`CategoricalPalette`] descriptor.
    #[must_use]
    pub fn descriptor(self) -> CategoricalPalette {
        CategoricalPalette { id: Some(self), name: String::from(self.label()), swatches: self.swatches().to_vec() }
    }
}

/// Qualitative colour palette (either built-in or user-customized).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CategoricalPalette {
    /// Built-in palette identifier, or `None` for user-customized palettes.
    pub id: Option<PaletteId>,
    pub name: String,
    pub swatches: Vec<Rgba8>,
}

impl CategoricalPalette {
    /// Construct a user-customized qualitative colour palette with an owned display name.
    #[must_use]
    pub fn custom(name: impl Into<String>, swatches: Vec<Rgba8>) -> Self {
        Self { id: None, name: name.into(), swatches }
    }

    /// Deterministically fetch a swatch by cyclic 0-based series index, falling back to black if empty.
    #[must_use]
    pub fn color_at(&self, index: usize) -> Rgba8 {
        if self.swatches.is_empty() {
            return Rgba8::BLACK;
        }
        let slot = index % self.swatches.len();
        self.swatches.get(slot).copied().unwrap_or(Rgba8::BLACK)
    }

    /// Return a copy of this palette simulated under a colour-vision deficiency at `severity` in `[0.0, 1.0]`.
    #[must_use]
    pub fn simulate_cvd(&self, kind: CvdKind, severity: f64) -> Self {
        Self { id: self.id, name: self.name.clone(), swatches: self.swatches.iter().map(|&c| simulate_cvd(c, kind, severity)).collect() }
    }

    /// Minimum pairwise perceptual `Delta E_OK` distance across all distinct swatches (`0.0` if `< 2` swatches).
    #[must_use]
    pub fn min_pairwise_oklab_distance(&self) -> f64 {
        if self.swatches.len() < 2 {
            return 0.0;
        }
        let labs: Vec<_> = self.swatches.iter().map(|c| c.to_oklab()).collect();
        let mut min_d = f64::INFINITY;
        for (i, a) in labs.iter().enumerate() {
            for b in labs.iter().skip(i + 1) {
                min_d = min_d.min(a.distance(*b));
            }
        }
        if min_d.is_finite() { min_d } else { 0.0 }
    }
}
