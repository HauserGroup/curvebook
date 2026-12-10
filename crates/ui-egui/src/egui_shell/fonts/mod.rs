//! Native desktop `egui` system font discovery, `CURVEBOOK_FONTS_DIR` overrides, and
//! deterministic cleanroom SFNT symbol fallback (`R15.1`).
//!
//! Zero font binaries are bundled in the repository. On native targets this module walks
//! `CURVEBOOK_FONTS_DIR` and host OS font directories through `curvebook-platform`'s bounded
//! regular-file readers (no `memmap`, `#![forbid(unsafe_code)]`), indexes faces into
//! `fontdb::Database`, and appends a deterministic SFNT symbol fallback built by
//! [`curvebook_text::metrics::build_symbol_fallback_truetype_font`] so required UI and
//! scientific glyphs (`→ ▾ ● ✓ ± ≤ ≥ μ χ²`) always resolve cleanly even when host or
//! primary proportional faces lack them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use curvebook_math::SafeClamp as _;
use curvebook_text::BUNDLED_FONTS;
use curvebook_text::metrics::{build_minimal_truetype_font, build_symbol_fallback_truetype_font};

use crate::font_discovery::{cached_host_fonts, discover_env_fonts_in_dir};

mod assembly;
#[cfg(test)]
mod tests;

#[cfg(test)]
use assembly::OS_SYMBOL_FAMILIES;
use assembly::{assemble_font_definitions_for_platform, load_bundled_into_db, load_dir_into_db};

/// Required UI and scientific symbols guaranteed to have non-missing glyph coverage in `egui`
/// (`R15.1` font & symbol gate).
pub const MANDATORY_UI_AND_SCIENTIFIC_SYMBOLS: &[char] = &['→', '▾', '●', '✓', '±', '≤', '≥', 'μ', 'χ', '²'];

/// Key under which CurveBook's deterministic SFNT symbol fallback font is registered in
/// [`egui::FontDefinitions::font_data`].
pub const SYMBOL_FALLBACK_FONT_NAME: &str = "curvebook_symbol_fallback";

/// Key under which CurveBook's cleanroom minimal sans SFNT fallback font is registered in
/// [`egui::FontDefinitions::font_data`].
pub const CLEANROOM_SANS_FALLBACK_FONT_NAME: &str = "curvebook_cleanroom_sans";

/// Named [`egui::FontFamily::Name`] family holding the bold system UI face (`>= Semibold`)
/// followed by the proportional fallback chain (§10.2).
pub const BOLD_FONT_FAMILY: &str = "curvebook_bold";

/// Named [`egui::FontFamily::Name`] family for `13 pt` aligned grid and result-table numerals
/// selected via runtime ASCII `'0'..='9'` advance-width verification (`R20.2`).
pub const ALIGNED_NUMERAL_FONT_FAMILY: &str = "curvebook_numeral";

/// Minimum legible font size (in logical points) for keyboard shortcut keycap pills (`R20.13`).
pub const SHORTCUT_PILL_FONT_PT: f32 = 11.5;

/// Cap-height compensation scale applied to `Apple Symbols` fallback faces (`R20.13`).
const APPLE_SYMBOLS_FONT_SCALE: f32 = 1.25;

/// Target weight for the Semibold UI family (`type.section`, `V5.8`).
const SEMIBOLD_WEIGHT_COORD: f32 = 590.0;
const REGULAR_WEIGHT_COORD: f32 = 400.0;

/// Target OS platform governing primary UI face query order and bundled-tier precedence (`V5.8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetFontPlatform {
    MacOs,
    Windows,
    Linux,
}

impl TargetFontPlatform {
    /// Current compile-time host platform.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

const BOLD_AVAILABLE_DATA_KEY: &str = "curvebook_bold_face_loaded";
const NUMERAL_FAMILY_LOADED_DATA_KEY: &str = "curvebook_numeral_family_loaded";

/// Strategy chosen at runtime for [`ALIGNED_NUMERAL_FONT_FAMILY`] (`docs/design-language.md` V5.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NumeralFontStrategy {
    /// Primary proportional system sans face has uniform ASCII `'0'..='9'` advance widths.
    #[default]
    PrimarySans,
    /// Secondary regular system sans face with uniform ASCII `'0'..='9'` advance widths.
    UniformSystemSans,
    /// Cap-height-matched system monospace fallback when no proportional face has uniform digits.
    MonospaceFallback,
}

type SharedFontBlob = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// Options controlling how [`build_egui_font_definitions_with_config`] discovers system and
/// override fonts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontDiscoveryConfig {
    /// Optional explicit fonts directory (defaults to `CURVEBOOK_FONTS_DIR` when unset via `Default`).
    pub fonts_dir: Option<PathBuf>,
    /// Whether to scan curated host OS font candidates and system font directories.
    pub include_os_fonts: bool,
    /// Whether to include compile-time `BUNDLED_FONTS` when built with the `bundled-fonts` feature.
    pub include_bundled_fonts: bool,
}

impl Default for FontDiscoveryConfig {
    fn default() -> Self {
        Self {
            fonts_dir: std::env::var_os("CURVEBOOK_FONTS_DIR").filter(|v| !v.is_empty()).map(PathBuf::from),
            include_os_fonts: true,
            include_bundled_fonts: true,
        }
    }
}

/// Summary of discovered font sources and resolved `egui` fallback chains.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FontDiscoveryReport {
    /// Number of faces loaded from `CURVEBOOK_FONTS_DIR`.
    pub env_override_faces: usize,
    /// Number of faces loaded from optional `BUNDLED_FONTS`.
    pub bundled_faces: usize,
    /// Number of faces loaded from host OS system font paths and directories.
    pub os_faces: usize,
    /// Ordered font keys placed into `egui::FontFamily::Proportional`.
    pub proportional_chain: Vec<String>,
    /// Ordered font keys placed into `egui::FontFamily::Monospace`.
    pub monospace_chain: Vec<String>,
    /// Whether [`SYMBOL_FALLBACK_FONT_NAME`] was installed in `FontDefinitions`.
    pub symbol_fallback_loaded: bool,
    /// Whether [`CLEANROOM_SANS_FALLBACK_FONT_NAME`] was installed in `FontDefinitions`.
    pub cleanroom_sans_loaded: bool,
    /// Whether a distinct bold (`>= Semibold`) face of the primary UI family was registered in [`BOLD_FONT_FAMILY`].
    pub bold_face_loaded: bool,
    /// Whether the resolved primary proportional sans face has uniform ASCII `'0'..='9'` advance widths.
    pub primary_digits_uniform: bool,
    /// Runtime alignment strategy selected for [`ALIGNED_NUMERAL_FONT_FAMILY`].
    pub numeral_font_strategy: NumeralFontStrategy,
}

/// Constructed [`egui::FontDefinitions`] paired with its [`FontDiscoveryReport`].
#[derive(Debug, Clone)]
pub struct BuiltEguiFonts {
    /// Complete font registry and family fallback chains for `egui`.
    pub definitions: egui::FontDefinitions,
    /// Diagnostic discovery counts and active fallback chain keys.
    pub report: FontDiscoveryReport,
}

/// Build [`egui::FontDefinitions`] using the default runtime configuration (`CURVEBOOK_FONTS_DIR`,
/// optional `bundled-fonts`, host OS fonts, cleanroom sans, and deterministic symbol fallback).
#[must_use]
pub fn build_egui_font_definitions() -> BuiltEguiFonts {
    build_egui_font_definitions_with_config(&FontDiscoveryConfig::default())
}

/// Discover system/override fonts and install them into `ctx`, returning a [`FontDiscoveryReport`].
pub fn install_egui_fonts(ctx: &egui::Context) -> FontDiscoveryReport {
    let built = build_egui_font_definitions();
    install_font_definitions(ctx, built.definitions);
    built.report
}

/// Install an already-built [`egui::FontDefinitions`] into `ctx`, recording whether [`BOLD_FONT_FAMILY`]
/// is populated so [`has_bold_font`] and [`section_heading_font_id`] match §10.2 reliably.
pub fn install_font_definitions(ctx: &egui::Context, definitions: egui::FontDefinitions) {
    let has_bold = definitions.families.get(&egui::FontFamily::Name(Arc::from(BOLD_FONT_FAMILY))).is_some_and(|chain| !chain.is_empty());
    let has_numeral =
        definitions.families.get(&egui::FontFamily::Name(Arc::from(ALIGNED_NUMERAL_FONT_FAMILY))).is_some_and(|chain| !chain.is_empty());
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(BOLD_AVAILABLE_DATA_KEY), has_bold);
        d.insert_temp(egui::Id::unique(NUMERAL_FAMILY_LOADED_DATA_KEY), has_numeral);
    });
    ctx.set_fonts(definitions);
}

/// Returns `true` when the active font setup registered a distinct bold UI face (`>= Semibold`).
#[must_use]
pub fn has_bold_font(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(BOLD_AVAILABLE_DATA_KEY))).unwrap_or(false)
}

/// Returns `true` when [`ALIGNED_NUMERAL_FONT_FAMILY`] is installed on `ctx`.
#[must_use]
pub fn has_aligned_numeral_font(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(NUMERAL_FAMILY_LOADED_DATA_KEY))).unwrap_or(false)
}

/// Dialog and panel title font (`type.title`, `15 pt` Semibold `wght 590`, or `15 pt` proportional
/// fallback when no bold face was loaded; `V5.1`, `V5.4`).
#[must_use]
pub fn title_font_id(ctx: &egui::Context, tokens: &super::Tokens) -> egui::FontId {
    if has_bold_font(ctx) {
        egui::FontId::new(tokens.metrics.font_ui_title_pt, egui::FontFamily::Name(Arc::from(BOLD_FONT_FAMILY)))
    } else {
        egui::FontId::proportional(tokens.metrics.font_ui_title_pt)
    }
}

/// Section heading font per §10.2: `type.section` (`13 pt` bold) or `14 pt` regular fallback when no bold face was loaded.
#[must_use]
pub fn section_heading_font_id(ctx: &egui::Context, tokens: &super::Tokens) -> egui::FontId {
    if has_bold_font(ctx) {
        egui::FontId::new(tokens.metrics.font_ui_section_pt, egui::FontFamily::Name(Arc::from(BOLD_FONT_FAMILY)))
    } else {
        egui::FontId::proportional(14.0) // design-token-exempt: V5.1 14 pt regular section-heading fallback when no bold face is loaded
    }
}

/// Aligned `13 pt` numeral font (`type.numeral`) backed by the runtime `'0'..='9'` advance-width
/// check (`docs/design-language.md` V5.5).
#[must_use]
pub fn aligned_numeral_font_id(ctx: &egui::Context, tokens: &super::Tokens) -> egui::FontId {
    if has_aligned_numeral_font(ctx) {
        egui::FontId::new(tokens.metrics.font_grid_numeral_pt, egui::FontFamily::Name(Arc::from(ALIGNED_NUMERAL_FONT_FAMILY)))
    } else {
        egui::FontId::monospace(tokens.metrics.font_grid_numeral_pt)
    }
}

/// Measure ASCII `'0'..='9'` advance widths on an SFNT or `.ttc` sub-face and return `true` when
/// all ten digits share uniform advance width (within `0.005 em`).
#[must_use]
pub fn face_has_uniform_ascii_digits(bytes: &[u8], face_index: u32) -> bool {
    let faces = curvebook_text::TrueTypeFont::parse_collection(bytes);
    let Some((_, ttf)) = faces.get(face_index as usize).or_else(|| faces.first()) else {
        return false;
    };
    let mut min_adv = f64::INFINITY;
    let mut max_adv = f64::NEG_INFINITY;
    for digit in '0'..='9' {
        let Some(adv) = ttf.advance_em(digit) else {
            return false;
        };
        if !adv.is_finite() || adv <= 0.0 {
            return false;
        }
        min_adv = min_adv.min(adv);
        max_adv = max_adv.max(adv);
    }
    (max_adv - min_adv) <= 0.005
}

fn cached_default_font_bundle() -> &'static (egui::FontDefinitions, bool, bool) {
    static DEFAULT_FONT_DEFS: OnceLock<(egui::FontDefinitions, bool, bool)> = OnceLock::new();
    DEFAULT_FONT_DEFS.get_or_init(|| {
        let built = build_egui_font_definitions();
        let has_num = built.definitions.families.get(&egui::FontFamily::Name(Arc::from(ALIGNED_NUMERAL_FONT_FAMILY))).is_some_and(|c| !c.is_empty());
        (built.definitions, built.report.bold_face_loaded, has_num)
    })
}

/// Return process-wide cached default [`egui::FontDefinitions`] when `CURVEBOOK_FONTS_DIR` is
/// unset, avoiding redundant `fontdb` indexing and SFNT metric parsing across test/window setups (`CB-454`).
#[must_use]
pub fn default_egui_font_definitions_cached() -> egui::FontDefinitions {
    let has_env_override = std::env::var_os("CURVEBOOK_FONTS_DIR").is_some_and(|v| !v.is_empty());
    if has_env_override {
        return build_egui_font_definitions().definitions;
    }
    cached_default_font_bundle().0.clone()
}

/// Install [`egui::FontDefinitions`] into `ctx`, reusing a process-wide cached default build when
/// `CURVEBOOK_FONTS_DIR` is unset so offscreen inspection/raster passes do not re-index host fonts.
pub fn install_default_egui_fonts_cached(ctx: &egui::Context) {
    let has_env_override = std::env::var_os("CURVEBOOK_FONTS_DIR").is_some_and(|v| !v.is_empty());
    if has_env_override {
        let _ = install_egui_fonts(ctx);
        return;
    }
    let (defs, has_bold, has_numeral) = cached_default_font_bundle();
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(BOLD_AVAILABLE_DATA_KEY), *has_bold);
        d.insert_temp(egui::Id::unique(NUMERAL_FAMILY_LOADED_DATA_KEY), *has_numeral);
    });
    ctx.set_fonts(defs.clone());
}

/// Build [`egui::FontDefinitions`] from an explicit [`FontDiscoveryConfig`].
#[must_use]
pub fn build_egui_font_definitions_with_config(config: &FontDiscoveryConfig) -> BuiltEguiFonts {
    build_egui_font_definitions_for_platform(config, TargetFontPlatform::current())
}

/// Build [`egui::FontDefinitions`] from `config` using `platform`'s UI face selection and tier order (`V5.8`).
#[must_use]
pub fn build_egui_font_definitions_for_platform(config: &FontDiscoveryConfig, platform: TargetFontPlatform) -> BuiltEguiFonts {
    let mut db = fontdb::Database::new();
    let mut env_ids = Vec::new();
    let mut bundled_ids = Vec::new();
    let mut os_ids = Vec::new();

    if let Some(dir) = config.fonts_dir.as_deref() {
        load_dir_into_db(dir, &mut db, &mut env_ids);
    }
    if config.include_bundled_fonts {
        load_bundled_into_db(&mut db, &mut bundled_ids);
    }
    if config.include_os_fonts {
        for font in cached_host_fonts() {
            let blob: SharedFontBlob = Arc::clone(&font.bytes) as SharedFontBlob;
            let ids = db.load_font_source(fontdb::Source::Binary(blob));
            os_ids.extend(ids);
        }
    }

    let report = FontDiscoveryReport {
        env_override_faces: env_ids.len(),
        bundled_faces: bundled_ids.len(),
        os_faces: os_ids.len(),
        ..FontDiscoveryReport::default()
    };

    assemble_font_definitions_for_platform(&db, &env_ids, &bundled_ids, &os_ids, report, platform)
}

/// Compute `FontTweak::y_offset_factor` from already-extracted SFNT vertical metrics (`V5.8`).
#[must_use]
pub(crate) fn cap_height_y_offset_factor_from_metrics(m: curvebook_text::SfntVerticalMetricsEm) -> f32 {
    let Some(cap_em) = m.cap_height_em else {
        return 0.0;
    };
    let raw = 0.5 * (cap_em - m.ascent_em - m.descent_em + m.leading_em);
    if raw.is_finite() { raw.clamp_or_lo(-0.25, 0.25) } else { 0.0 }
}

/// Compute the `FontTweak::y_offset_factor` that centres a face's cap height inside `egui`'s line box (`V5.8`).
#[must_use]
pub fn cap_height_y_offset_factor(bytes: &[u8], face_index: u32, coords: &[([u8; 4], f32)]) -> f32 {
    let Some(m) = curvebook_text::sfnt_vertical_metrics_em(bytes, face_index, coords) else {
        return 0.0;
    };
    cap_height_y_offset_factor_from_metrics(m)
}

/// Build `(regular_tweak, semibold_tweak)` for an SFNT or `.ttc` face (`V5.8`).
///
/// Variable faces with a `wght` axis are instanced at `wght 400` (and `opsz 13` if present) for
/// body text, and `wght 590` (plus `opsz 13`) for `BOLD_FONT_FAMILY` Semibold headings.
#[must_use]
pub fn primary_face_tweaks(bytes: &[u8], face_index: u32) -> (egui::FontTweak, Option<egui::FontTweak>) {
    let axes = curvebook_text::sfnt_variation_axes(bytes, face_index);
    let wght_axis = axes.iter().find(|a| &a.tag == b"wght").copied();
    let opsz_axis = axes.iter().find(|a| &a.tag == b"opsz").copied();
    let body_pt = super::LayoutMetrics::CANONICAL.font_ui_body_pt;

    let Some(wght) = wght_axis else {
        let reg = egui::FontTweak { y_offset_factor: cap_height_y_offset_factor(bytes, face_index, &[]), ..Default::default() };
        return (reg, None);
    };

    let lo = wght.min_value.min(wght.max_value);
    let hi = wght.min_value.max(wght.max_value);
    let reg_w = REGULAR_WEIGHT_COORD.clamp_or_lo(lo, hi);
    let semi_w = SEMIBOLD_WEIGHT_COORD.clamp_or_lo(lo, hi);

    let build_coords = |w: f32| -> Vec<([u8; 4], f32)> {
        let mut pairs = vec![(*b"wght", w)];
        if let Some(opsz) = opsz_axis {
            let o_lo = opsz.min_value.min(opsz.max_value);
            let o_hi = opsz.min_value.max(opsz.max_value);
            pairs.push((*b"opsz", body_pt.clamp_or_lo(o_lo, o_hi)));
        }
        pairs
    };

    let reg_pairs = build_coords(reg_w);
    let reg_tweak = egui::FontTweak {
        y_offset_factor: cap_height_y_offset_factor(bytes, face_index, &reg_pairs),
        coords: egui::epaint::text::VariationCoords::new(reg_pairs),
        ..Default::default()
    };

    let semibold_tweak = ((semi_w - reg_w).abs() >= 1.0).then(|| {
        let semi_pairs = build_coords(semi_w);
        egui::FontTweak {
            y_offset_factor: cap_height_y_offset_factor(bytes, face_index, &semi_pairs),
            coords: egui::epaint::text::VariationCoords::new(semi_pairs),
            ..Default::default()
        }
    });

    (reg_tweak, semibold_tweak)
}

/// Append CurveBook's deterministic cleanroom SFNT symbol fallback (`→ ▾ ● ✓ ± ≤ ≥ μ χ²`) to the
/// end of both `Proportional` and `Monospace` chains in `definitions`.
///
/// Useful both for default font assembly and for augmenting custom/primary-only `FontDefinitions`
/// whose primary proportional face lacks UI or scientific symbols such as `▾` (`U+25BE`).
pub fn append_symbol_fallback(definitions: &mut egui::FontDefinitions) {
    let key = String::from(SYMBOL_FALLBACK_FONT_NAME);
    definitions.font_data.entry(key.clone()).or_insert_with(|| Arc::new(egui::FontData::from_owned(build_symbol_fallback_truetype_font())));
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let chain = definitions.families.entry(family).or_default();
        if !chain.iter().any(|existing| existing == &key) {
            chain.push(key.clone());
        }
    }
}

fn append_cleanroom_sans_fallback(definitions: &mut egui::FontDefinitions) {
    let key = String::from(CLEANROOM_SANS_FALLBACK_FONT_NAME);
    definitions.font_data.entry(key.clone()).or_insert_with(|| Arc::new(egui::FontData::from_owned(build_minimal_truetype_font())));
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let chain = definitions.families.entry(family).or_default();
        if !chain.iter().any(|existing| existing == &key) {
            chain.push(key.clone());
        }
    }
}
