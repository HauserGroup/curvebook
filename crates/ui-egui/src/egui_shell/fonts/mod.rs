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
use curvebook_text::UI_FONTS;
use curvebook_text::metrics::{build_minimal_truetype_font, build_symbol_fallback_truetype_font};

use crate::font_discovery::{cached_host_fonts, discover_env_fonts_in_dir, wait_for_host_fonts};

mod assembly;
#[cfg(test)]
mod tests;

#[cfg(test)]
use assembly::{OS_SYMBOL_FAMILIES, assemble_font_definitions_for_platform, os_cjk_families_for};
use assembly::{assemble_font_definitions_for_platform_and_precedence, load_bundled_into_db, load_dir_into_db};

/// Required UI and scientific symbols guaranteed to have non-missing glyph coverage in `egui`
/// (`R15.1` font & symbol gate).
pub const MANDATORY_UI_AND_SCIENTIFIC_SYMBOLS: &[char] = &['→', '▾', '●', '✓', '±', '≤', '≥', 'μ', 'χ', '²'];

/// Key under which CurveBook's deterministic SFNT symbol fallback font is registered in
/// [`egui::FontDefinitions::font_data`].
pub const SYMBOL_FALLBACK_FONT_NAME: &str = "curvebook_symbol_fallback";

/// Key under which CurveBook's cleanroom minimal sans SFNT fallback font is registered in
/// [`egui::FontDefinitions::font_data`].
pub const CLEANROOM_SANS_FALLBACK_FONT_NAME: &str = "curvebook_cleanroom_sans";

pub use curvebook_ui_kit::font_roles::{
    ALIGNED_NUMERAL_FONT_FAMILY, BOLD_FONT_FAMILY, SHORTCUT_PILL_FONT_PT, aligned_numeral_font_id, has_aligned_numeral_font, has_bold_font,
    section_heading_font_id, set_loaded_font_flags, title_font_id,
};

/// Cap-height compensation scale applied to `Apple Symbols` fallback faces (`R20.13`).
const APPLE_SYMBOLS_FONT_SCALE: f32 = 1.25;

/// Target weight for the Semibold UI family (`type.section`, `V5.8`).
const SEMIBOLD_WEIGHT_COORD: f32 = 590.0;
const REGULAR_WEIGHT_COORD: f32 = 400.0;

/// Active script-priority group governing CJK fallback family ordering for shared Han glyphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CjkFontPrecedence {
    /// Default / non-CJK locales (preserves the baseline platform fallback order).
    #[default]
    Default,
    /// Japanese (`ja`, `ja-*`).
    Japanese,
    /// Traditional Chinese (`zh-TW`, `zh-HK`, `zh-MO`, `zh-Hant`).
    TraditionalChinese,
    /// Simplified Chinese (`zh`, `zh-CN`, `zh-SG`, `zh-Hans`).
    SimplifiedChinese,
    /// Korean (`ko`, `ko-*`).
    Korean,
}

impl CjkFontPrecedence {
    /// Map a BCP-47 locale tag (such as `"ja"`, `"zh-TW"`, `"zh-CN"`, `"ko"`, or `"en"`) to its
    /// CJK fallback precedence group.
    #[must_use]
    pub fn from_locale(locale: &str) -> Self {
        let normalized = locale.trim().to_ascii_lowercase().replace('_', "-");
        if normalized == "ja" || normalized.starts_with("ja-") {
            Self::Japanese
        } else if normalized == "ko" || normalized.starts_with("ko-") {
            Self::Korean
        } else if normalized == "zh-tw"
            || normalized.starts_with("zh-tw-")
            || normalized == "zh-hk"
            || normalized.starts_with("zh-hk-")
            || normalized == "zh-mo"
            || normalized.starts_with("zh-mo-")
            || normalized == "zh-hant"
            || normalized.starts_with("zh-hant-")
        {
            Self::TraditionalChinese
        } else if normalized == "zh" || normalized.starts_with("zh-") {
            Self::SimplifiedChinese
        } else {
            Self::Default
        }
    }

    const fn cache_index(self) -> usize {
        match self {
            Self::Default => 0,
            Self::Japanese => 1,
            Self::TraditionalChinese => 2,
            Self::SimplifiedChinese => 3,
            Self::Korean => 4,
        }
    }
}

const LOCALE_FONT_PRECEDENCE_KEY: &str = "cb.fonts.cjk_precedence";
const PRIMARY_TTF_OVERRIDE_KEY: &str = "cb.fonts.primary_ttf_override";

#[derive(Clone)]
struct PrimaryTtfOverride {
    key: String,
    font_data: Arc<egui::FontData>,
}

fn apply_primary_ttf_override(definitions: &mut egui::FontDefinitions, ov: &PrimaryTtfOverride) {
    definitions.font_data.insert(ov.key.clone(), Arc::clone(&ov.font_data));
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let chain = definitions.families.entry(family).or_default();
        chain.retain(|existing| existing != &ov.key);
        chain.insert(0, ov.key.clone());
    }
}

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

// Font family loaded flags live in `curvebook_ui_kit::font_roles`.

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
    /// Whether to include compile-time `UI_FONTS` when built with the `bundled-fonts` feature.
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
    /// Number of faces loaded from optional `UI_FONTS`.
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

/// Kick off background OS host-font scanning early in desktop startup so font discovery
/// overlaps with preferences, recovery, and GPU initialization (`CB-1577`).
pub fn start_host_font_warmup() {
    crate::font_discovery::start_host_font_warmup();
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
    install_font_definitions_with_ttf_override(ctx, definitions, None);
}

/// Install [`egui::FontDefinitions`] into `ctx`, optionally prepending and remembering a primary
/// TTF override (such as `--ttf-font`) so subsequent [`follow_locale`] CJK precedence switches
/// preserve it at index `0` of `Proportional` and `Monospace`.
pub fn install_font_definitions_with_ttf_override(
    ctx: &egui::Context,
    mut definitions: egui::FontDefinitions,
    primary_ttf_override: Option<(String, Arc<egui::FontData>)>,
) {
    let ov_key = egui::Id::NULL.with(PRIMARY_TTF_OVERRIDE_KEY);
    if let Some((key, font_data)) = primary_ttf_override {
        let ov = PrimaryTtfOverride { key, font_data };
        apply_primary_ttf_override(&mut definitions, &ov);
        ctx.data_mut(|d| d.insert_temp(ov_key, ov));
    } else {
        ctx.data_mut(|d| d.remove::<PrimaryTtfOverride>(ov_key));
    }
    install_font_definitions_with_precedence(ctx, definitions, CjkFontPrecedence::Default);
}

/// Build/fetch cached desktop [`egui::FontDefinitions`] directly for `locale`'s
/// [`CjkFontPrecedence`] and install them into `ctx` (with optional CLI primary TTF override),
/// avoiding an unnecessary `Default`-precedence build before Frame 1 (`CB-1577`).
pub fn install_font_definitions_for_locale_with_ttf_override(
    ctx: &egui::Context,
    locale: &str,
    primary_ttf_override: Option<(String, Arc<egui::FontData>)>,
) {
    let precedence = CjkFontPrecedence::from_locale(locale);
    let _ = wait_for_host_fonts();
    let ov_key = egui::Id::NULL.with(PRIMARY_TTF_OVERRIDE_KEY);
    let ov_stored = if let Some((key, font_data)) = primary_ttf_override {
        let ov = PrimaryTtfOverride { key, font_data };
        ctx.data_mut(|d| d.insert_temp(ov_key, ov.clone()));
        Some(ov)
    } else {
        ctx.data_mut(|d| d.remove::<PrimaryTtfOverride>(ov_key));
        None
    };
    let has_env_override = std::env::var_os("CURVEBOOK_FONTS_DIR").is_some_and(|v| !v.is_empty());
    let mut definitions = if has_env_override {
        build_egui_font_definitions_for_platform_and_precedence(&FontDiscoveryConfig::default(), TargetFontPlatform::current(), precedence)
            .definitions
    } else {
        cached_font_bundle_for_precedence(precedence).0.clone()
    };
    if let Some(ov) = &ov_stored {
        apply_primary_ttf_override(&mut definitions, ov);
    }
    install_font_definitions_with_precedence(ctx, definitions, precedence);
}

fn install_font_definitions_with_precedence(ctx: &egui::Context, definitions: egui::FontDefinitions, precedence: CjkFontPrecedence) {
    let has_bold = definitions.families.get(&egui::FontFamily::Name(Arc::from(BOLD_FONT_FAMILY))).is_some_and(|chain| !chain.is_empty());
    let has_numeral =
        definitions.families.get(&egui::FontFamily::Name(Arc::from(ALIGNED_NUMERAL_FONT_FAMILY))).is_some_and(|chain| !chain.is_empty());
    set_loaded_font_flags(ctx, has_bold, has_numeral);
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with(LOCALE_FONT_PRECEDENCE_KEY), precedence));
    ctx.set_fonts(definitions);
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

fn cached_font_bundle_for_precedence(precedence: CjkFontPrecedence) -> &'static (egui::FontDefinitions, bool, bool) {
    static CACHED_BY_PRECEDENCE: [OnceLock<(egui::FontDefinitions, bool, bool)>; 5] =
        [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let slot = CACHED_BY_PRECEDENCE.get(precedence.cache_index()).unwrap_or(&CACHED_BY_PRECEDENCE[0]);
    slot.get_or_init(|| {
        let built =
            build_egui_font_definitions_for_platform_and_precedence(&FontDiscoveryConfig::default(), TargetFontPlatform::current(), precedence);
        let has_num = built.definitions.families.get(&egui::FontFamily::Name(Arc::from(ALIGNED_NUMERAL_FONT_FAMILY))).is_some_and(|c| !c.is_empty());
        (built.definitions, built.report.bold_face_loaded, has_num)
    })
}

fn cached_default_font_bundle() -> &'static (egui::FontDefinitions, bool, bool) {
    cached_font_bundle_for_precedence(CjkFontPrecedence::Default)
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
    set_loaded_font_flags(ctx, *has_bold, *has_numeral);
    ctx.data_mut(|d| {
        d.remove::<PrimaryTtfOverride>(egui::Id::NULL.with(PRIMARY_TTF_OVERRIDE_KEY));
        d.insert_temp(egui::Id::NULL.with(LOCALE_FONT_PRECEDENCE_KEY), CjkFontPrecedence::Default);
    });
    ctx.set_fonts(defs.clone());
}

fn definitions_for_follow_locale(ctx: &egui::Context, target: CjkFontPrecedence) -> (egui::FontDefinitions, bool, bool) {
    let ttf_override = ctx.data_mut(|d| d.get_temp::<PrimaryTtfOverride>(egui::Id::NULL.with(PRIMARY_TTF_OVERRIDE_KEY)));
    let has_env_override = std::env::var_os("CURVEBOOK_FONTS_DIR").is_some_and(|v| !v.is_empty());
    let (mut defs, has_bold, has_numeral) = if has_env_override {
        let built = build_egui_font_definitions_for_platform_and_precedence(&FontDiscoveryConfig::default(), TargetFontPlatform::current(), target);
        let has_bold = built.definitions.families.get(&egui::FontFamily::Name(Arc::from(BOLD_FONT_FAMILY))).is_some_and(|c| !c.is_empty());
        let has_numeral =
            built.definitions.families.get(&egui::FontFamily::Name(Arc::from(ALIGNED_NUMERAL_FONT_FAMILY))).is_some_and(|c| !c.is_empty());
        (built.definitions, has_bold, has_numeral)
    } else {
        let (defs, has_bold, has_numeral) = cached_font_bundle_for_precedence(target);
        (defs.clone(), *has_bold, *has_numeral)
    };
    if let Some(ov) = &ttf_override {
        apply_primary_ttf_override(&mut defs, ov);
    }
    (defs, has_bold, has_numeral)
}

/// Ensure `ctx`'s CJK fallback font precedence matches `locale`.
///
/// Memoized in `ctx.data_mut` by [`CjkFontPrecedence`] group so repeated calls with the same locale
/// (or another locale in the same script-priority group, e.g. `"en"` -> `"de"`) are O(1) no-ops
/// and return `false`. Returns `true` only when `FontDefinitions` were actually reinstalled.
pub fn follow_locale(ctx: &egui::Context, locale: &str) -> bool {
    let target = CjkFontPrecedence::from_locale(locale);
    let key = egui::Id::NULL.with(LOCALE_FONT_PRECEDENCE_KEY);
    let prev = ctx.data_mut(|d| d.get_temp::<CjkFontPrecedence>(key));
    if prev == Some(target) {
        return false;
    }
    let _ = wait_for_host_fonts();
    let (defs, has_bold, has_numeral) = definitions_for_follow_locale(ctx, target);
    set_loaded_font_flags(ctx, has_bold, has_numeral);
    ctx.data_mut(|d| d.insert_temp(key, target));
    ctx.set_fonts(defs);
    true
}

/// Build [`egui::FontDefinitions`] from an explicit [`FontDiscoveryConfig`].
#[must_use]
pub fn build_egui_font_definitions_with_config(config: &FontDiscoveryConfig) -> BuiltEguiFonts {
    build_egui_font_definitions_for_platform(config, TargetFontPlatform::current())
}

/// Build [`egui::FontDefinitions`] from `config` using `platform`'s UI face selection and tier order (`V5.8`).
#[must_use]
pub fn build_egui_font_definitions_for_platform(config: &FontDiscoveryConfig, platform: TargetFontPlatform) -> BuiltEguiFonts {
    build_egui_font_definitions_for_platform_and_precedence(config, platform, CjkFontPrecedence::Default)
}

/// Build [`egui::FontDefinitions`] from `config` using `platform`'s UI face selection and explicit
/// [`CjkFontPrecedence`] fallback ordering.
#[must_use]
pub fn build_egui_font_definitions_for_platform_and_precedence(
    config: &FontDiscoveryConfig,
    platform: TargetFontPlatform,
    cjk_precedence: CjkFontPrecedence,
) -> BuiltEguiFonts {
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

    assemble_font_definitions_for_platform_and_precedence(&db, &env_ids, &bundled_ids, &os_ids, report, platform, cjk_precedence)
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
