//! Seed-derived OKLab/OKLCH interface colour palette (`ThemeSeeds`, `DerivedUiPalette`), polarity
//! presets (`Light`, `Dark`, `HighContrast`), WCAG 2.2 AA/AAA contrast validation, and font
//! registration hooks for the desktop and browser UI shell (`docs/design-language.md`).

use curvebook_math::SafeClamp;
use curvebook_palette::{Oklch, Rgba8, lerp_oklab, oklab_even_steps};
use serde::{Deserialize, Serialize};

/// Minimum WCAG 2.2 AA contrast ratio for normal-sized UI and grid text (`4.5:1`).
pub const WCAG_AA_TEXT_MIN_RATIO: f64 = 4.5;

/// Minimum WCAG 2.2 AA contrast ratio for non-text borders, focus rings, and UI controls (`3.0:1`).
pub const WCAG_AA_UI_MIN_RATIO: f64 = 3.0;

/// Minimum WCAG 2.2 AAA contrast ratio for primary text (`7.0:1`).
pub const WCAG_AAA_TEXT_MIN_RATIO: f64 = 7.0;

/// Canonical perceptual seeds from which all UI chrome, surface, state, and semantic tokens are
/// generated as deterministic OKLab/OKLCH steps (`docs/design-language.md` §2–§3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThemeSeeds {
    /// Crisp warm-stone neutral seed (`chrome_c <= 0.004`) keeping chrome neutral next to `#FFFFFF` figure paper.
    pub neutral: Oklch,
    /// Flexoki Blue (`#205EA6`, `blue-600`) UI accent (~0.056 ΔE_OK from Okabe-Ito blue, passing the >= 0.05 guard).
    pub accent: Oklch,
    /// Flexoki Red (`#AF3029`, `red-600`) seed for validation errors and broken external/internal data links.
    pub error: Oklch,
    /// Flexoki Orange seed for assumption and clipping warnings.
    pub warning: Oklch,
    /// Flexoki Yellow-ochre seed for out-of-date/stale downstream results.
    pub stale: Oklch,
    /// Flexoki Cyan hue (`deg`) for live-linked provenance borders and `FX=` formula badges.
    pub provenance_green_hue_deg: f64,
    /// Flexoki Orange hue (`deg`) for categorical (`CAT`) variable-role badges.
    pub role_cat_hue_deg: f64,
}

impl ThemeSeeds {
    /// Canonical perceptual seed specification used across `Light`, `Dark`, and `HighContrast`:
    /// crisp neutral chrome (`c <= 0.004`) paired with Flexoki inky accent and semantic hues
    /// (Steph Ango, Flexoki, MIT; `docs/design-language.md` §2).
    pub const CANONICAL: Self = Self {
        neutral: Oklch { l: 0.50, c: 0.002, h_deg: 97.0, alpha: 1.0 },
        accent: Oklch { l: 0.4818, c: 0.1315, h_deg: 254.8, alpha: 1.0 },
        error: Oklch { l: 0.5042, c: 0.1648, h_deg: 27.8, alpha: 1.0 },
        warning: Oklch { l: 0.50, c: 0.140, h_deg: 45.0, alpha: 1.0 },
        stale: Oklch { l: 0.51, c: 0.115, h_deg: 86.0, alpha: 1.0 },
        provenance_green_hue_deg: 187.0,
        role_cat_hue_deg: 45.0,
    };
}

impl Default for ThemeSeeds {
    fn default() -> Self {
        Self::CANONICAL
    }
}

/// Complete derived UI colour table generated in OKLab/OKLCH from [`ThemeSeeds`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DerivedUiPalette {
    pub mode: UiThemeMode,
    pub surface_backdrop: Rgba8,
    pub surface_card: Rgba8,
    pub card_edge: Rgba8,
    pub app_bar: Rgba8,
    pub panel_bg: Rgba8,
    pub surface_recessed: Rgba8,
    pub surface_bg: Rgba8,
    pub canvas_mat: Rgba8,
    pub header_bg: Rgba8,
    pub border: Rgba8,
    pub divider: Rgba8,
    pub hover_bg: Rgba8,
    pub hover_border: Rgba8,
    pub active_bg: Rgba8,
    /// Neutral fill while a ghost/secondary control is held down: one step past [`Self::hover_bg`], never reusing the selected `active_bg` (`V7.2`).
    pub pressed_bg: Rgba8,
    pub selection_unemphasized_bg: Rgba8,
    pub focus_ring: Rgba8,
    pub input_bg: Rgba8,
    pub input_border: Rgba8,
    pub button_bg: Rgba8,
    pub button_border: Rgba8,
    pub text_primary: Rgba8,
    pub text_strong: Rgba8,
    pub text_muted: Rgba8,
    pub text_disabled: Rgba8,
    pub icon: Rgba8,
    /// Accent color for clickable links ([`Self::text_link`]), selected borders, focus/active indicators, and active icons on `surface_bg`/`panel_bg`.
    pub accent: Rgba8,
    /// Solid primary CTA fill color reserved strictly for fills behind [`Self::on_accent`] (never dark-surface foreground text/borders).
    pub accent_strong: Rgba8,
    pub accent_hover: Rgba8,
    /// Primary CTA fill while held down: one step past [`Self::accent_hover`] behind [`Self::on_accent`] (`V7.2`).
    pub accent_pressed: Rgba8,
    pub on_accent: Rgba8,
    pub paper_white: Rgba8,
    pub scrim: Rgba8,
    pub error: Rgba8,
    pub warning: Rgba8,
    pub stale: Rgba8,
    /// Low-chroma OKLCH tint fills behind status/provenance badges in Light/Dark (surface fill + outline in HighContrast).
    pub error_bg: Rgba8,
    /// Destructive-button fill while held down: one step past [`Self::error_bg`] (`V7.2`).
    pub error_pressed_bg: Rgba8,
    pub warning_bg: Rgba8,
    pub stale_bg: Rgba8,
    pub provenance_bg: Rgba8,
    pub role_cat_bg: Rgba8,
    /// Neutral foreground color for numeric variable role badges (`blue` is reserved strictly for links).
    pub role_num: Rgba8,
    pub role_cat: Rgba8,
    pub role_lbl: Rgba8,
    pub role_fx: Rgba8,
    /// Structural border/dot accent for linked data regions (never used as foreground text).
    pub link_blue: Rgba8,
    /// Clickable text link color (strictly reserved for interactive link controls).
    pub text_link: Rgba8,
    pub link_green: Rgba8,
    pub link_red: Rgba8,
    /// Neutral muted slate foreground color for excluded table cells.
    pub excluded_cell_text: Rgba8,
    /// Primary colour-vision-safe data ink for two-colour graph-type thumbnails (distinct from UI `accent`).
    pub graph_thumb_primary: Rgba8,
    /// Secondary colour-vision-safe data ink for two-colour graph-type thumbnails.
    pub graph_thumb_secondary: Rgba8,
    /// Muted structural ink for axes, baselines, and reference guides inside graph icons and thumbnails.
    pub graph_thumb_muted: Rgba8,
    /// Flexoki neutral duotone accent ink for utility, file, edit, text, print, and help toolbar icons (`docs/design-language.md` §2, §8).
    pub icon_ink_neutral: Rgba8,
    /// Flexoki blue duotone ink for Data toolbar icons (`blue-600` Light / `blue-400` Dark / `blue-300` HighContrast).
    pub icon_ink_blue: Rgba8,
    /// Flexoki cyan duotone ink for Create toolbar icons (`cyan-600` Light / `cyan-400` Dark / `cyan-300` HighContrast).
    pub icon_ink_cyan: Rgba8,
    /// Flexoki purple duotone ink for Analysis toolbar icons (`purple-600` Light / `purple-400` Dark / `purple-300` HighContrast).
    pub icon_ink_purple: Rgba8,
    /// Flexoki orange duotone ink for Graph & Layout toolbar icons (`orange-600` Light / `orange-400` Dark / `orange-300` HighContrast).
    pub icon_ink_orange: Rgba8,
    /// Flexoki red duotone ink for Destructive toolbar icons (`red-600` Light / `red-400` Dark / `red-300` HighContrast).
    pub icon_ink_red: Rgba8,
}

impl DerivedUiPalette {
    /// Derive the full UI palette for `mode` from [`ThemeSeeds::CANONICAL`].
    #[must_use]
    pub fn for_mode(mode: UiThemeMode) -> Self {
        Self::from_seeds(mode, ThemeSeeds::CANONICAL)
    }

    /// Derive the full UI palette for `mode` as deterministic OKLab/OKLCH steps from `seeds`.
    #[must_use]
    pub fn from_seeds(mode: UiThemeMode, seeds: ThemeSeeds) -> Self {
        let nh = seeds.neutral.h_deg;
        let nc = seeds.neutral.c;
        // Clamp neutral chrome chroma so 8-bit gamut mapping stays <= 0.004 (V3.5).
        let chrome_c = nc.min(0.0015);
        let ah = seeds.accent.h_deg;
        let ac = seeds.accent.c;

        match mode {
            UiThemeMode::Light => {
                let dark_ink = Oklch::new(0.18, chrome_c, nh).to_rgba8_gamut_mapped();
                let n = oklab_even_steps(dark_ink, Rgba8::WHITE, 17);
                let surface_backdrop = Oklch::new(0.965, chrome_c, nh).to_rgba8_gamut_mapped();
                let surface_card = Rgba8::WHITE;
                let card_edge = Oklch::new(0.892, chrome_c, nh).to_rgba8_gamut_mapped();
                let surface_recessed = Oklch::new(0.925, chrome_c, nh).to_rgba8_gamut_mapped();
                let divider = Oklch::new(0.905, chrome_c, nh).to_rgba8_gamut_mapped();
                let app_bar = surface_backdrop;
                let panel_bg = surface_backdrop;
                let surface_bg = surface_card;
                let header_bg = Oklch::new(0.952, chrome_c, nh).to_rgba8_gamut_mapped();
                // Borderless dialog-footer secondary buttons use `surface_recessed` (V3.6).
                let button_bg = surface_recessed;
                let accent = Oklch::new(seeds.accent.l, ac, ah).to_rgba8_gamut_mapped();
                let accent_strong = Oklch::new(seeds.accent.l - 0.055, ac * 0.90, ah).to_rgba8_gamut_mapped();
                let accent_hover = Oklch::new(seeds.accent.l - 0.105, ac * 0.85, ah).to_rgba8_gamut_mapped();
                let accent_pressed = Oklch::new(seeds.accent.l - 0.155, ac * 0.80, ah).to_rgba8_gamut_mapped();
                // Neutral hover (`>= 1.30:1` vs backdrop, `>= 1.25:1` vs button_bg, `ΔL >= 0.03`, `c <= 0.004`).
                let hover_bg = Oklch::new(0.842, chrome_c, nh).to_rgba8_gamut_mapped();
                let active_bg = Oklch::new(0.915, ac * 0.25, ah).to_rgba8_gamut_mapped();
                // Pressed continues the hover step darker (rest -> hover 0.842 -> pressed 0.800), V7.2.
                let pressed_bg = Oklch::new(0.800, chrome_c, nh).to_rgba8_gamut_mapped();
                let selection_unemphasized_bg = surface_recessed;
                let border = n[8];
                let error = Oklch::new(seeds.error.l, seeds.error.c, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let warning = Oklch::new(seeds.warning.l, seeds.warning.c, seeds.warning.h_deg).to_rgba8_gamut_mapped();
                let stale = Oklch::new(seeds.stale.l, seeds.stale.c, seeds.stale.h_deg).to_rgba8_gamut_mapped();
                let link_green = Oklch::new(0.483, 0.075, seeds.provenance_green_hue_deg).to_rgba8_gamut_mapped();
                let error_bg = Oklch::new(0.945, 0.024, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let error_pressed_bg = Oklch::new(0.905, 0.040, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let warning_bg = Oklch::new(0.935, 0.036, seeds.warning.h_deg).to_rgba8_gamut_mapped();
                let stale_bg = Oklch::new(0.945, 0.026, seeds.stale.h_deg).to_rgba8_gamut_mapped();
                let provenance_bg = Oklch::new(0.945, 0.022, seeds.provenance_green_hue_deg).to_rgba8_gamut_mapped();
                let role_cat_bg = Oklch::new(0.945, 0.026, seeds.role_cat_hue_deg).to_rgba8_gamut_mapped();

                Self {
                    mode,
                    surface_backdrop,
                    surface_card,
                    card_edge,
                    app_bar,
                    panel_bg,
                    surface_recessed,
                    surface_bg,
                    canvas_mat: surface_backdrop,
                    header_bg,
                    border,
                    divider,
                    hover_bg,
                    hover_border: accent,
                    active_bg,
                    pressed_bg,
                    selection_unemphasized_bg,
                    focus_ring: accent,
                    input_bg: surface_bg,
                    input_border: border,
                    button_bg,
                    button_border: n[7],
                    text_primary: n[1],
                    text_strong: n[0],
                    text_muted: n[3],
                    text_disabled: n[8],
                    icon: n[2],
                    accent,
                    accent_strong,
                    accent_hover,
                    accent_pressed,
                    on_accent: Rgba8::WHITE,
                    paper_white: Rgba8::WHITE,
                    scrim: n[0].with_alpha(128),
                    error,
                    warning,
                    stale,
                    error_bg,
                    error_pressed_bg,
                    warning_bg,
                    stale_bg,
                    provenance_bg,
                    role_cat_bg,
                    role_num: n[0],
                    role_cat: Oklch::new(0.48, 0.135, seeds.role_cat_hue_deg).to_rgba8_gamut_mapped(),
                    role_lbl: n[4],
                    role_fx: link_green,
                    link_blue: accent,
                    text_link: accent,
                    link_green,
                    link_red: error,
                    excluded_cell_text: n[4],
                    graph_thumb_primary: Oklch::new(0.47, 0.125, 218.0).to_rgba8_gamut_mapped(),
                    graph_thumb_secondary: Oklch::new(0.52, 0.155, 42.0).to_rgba8_gamut_mapped(),
                    graph_thumb_muted: n[5],
                    icon_ink_neutral: Rgba8::rgb(0x6F, 0x6E, 0x69),
                    icon_ink_blue: Rgba8::rgb(0x20, 0x5E, 0xA6),
                    icon_ink_cyan: Rgba8::rgb(0x24, 0x83, 0x7B),
                    icon_ink_purple: Rgba8::rgb(0x5E, 0x40, 0x9D),
                    icon_ink_orange: Rgba8::rgb(0xBC, 0x52, 0x15),
                    icon_ink_red: Rgba8::rgb(0xAF, 0x30, 0x29),
                }
            }
            UiThemeMode::Dark => {
                let dark_base = Oklch::new(0.20, chrome_c, nh).to_rgba8_gamut_mapped();
                let light_top = Oklch::new(0.97, chrome_c * 0.50, nh).to_rgba8_gamut_mapped();
                let n = oklab_even_steps(dark_base, light_top, 17);
                let surface_recessed = lerp_oklab(n[0], n[1], 0.30);
                let surface_backdrop = n[1];
                let panel_bg = surface_backdrop;
                let app_bar = surface_backdrop;
                let surface_card = n[2];
                let surface_bg = surface_card;
                // Faint lighter rim for Dark Mode cards and floats (V3.2, V3.3).
                let card_edge = lerp_oklab(n[3], n[4], 0.55);
                let header_bg = n[3];
                let border = n[8];
                // Flexoki blue-400 hue lifted slightly in L to clear >= 4.5:1 on surface_card and header_bg.
                let accent = Oklch::new(0.75, ac * 0.85, ah - 7.0).to_rgba8_gamut_mapped();
                // Flexoki blue-600 (#205EA6) behind on_accent = #FFFFFF.
                let accent_strong = Oklch::new(seeds.accent.l, ac, ah).to_rgba8_gamut_mapped();
                let accent_hover = Oklch::new(seeds.accent.l - 0.055, ac * 0.90, ah).to_rgba8_gamut_mapped();
                let accent_pressed = Oklch::new(seeds.accent.l - 0.105, ac * 0.85, ah).to_rgba8_gamut_mapped();
                let hover_tint = Oklch::new(0.44, ac * 0.45, ah).to_rgba8_gamut_mapped();
                let active_tint = Oklch::new(0.41, ac * 0.55, ah).to_rgba8_gamut_mapped();
                let hover_bg = lerp_oklab(n[5], hover_tint, 0.35);
                let active_bg = lerp_oklab(n[4], active_tint, 0.45);
                // Pressed continues the hover step lighter (hover on n[5] -> pressed on n[6]), V7.2.
                let pressed_bg = lerp_oklab(n[6], hover_tint, 0.35);
                let selection_unemphasized_bg = n[4];
                let error = Oklch::new(0.74, seeds.error.c * 0.85, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let warning = Oklch::new(0.76, seeds.warning.c * 1.05, seeds.warning.h_deg + 4.0).to_rgba8_gamut_mapped();
                let stale = Oklch::new(0.78, seeds.stale.c * 1.15, seeds.stale.h_deg).to_rgba8_gamut_mapped();
                let link_green = Oklch::new(0.76, 0.100, seeds.provenance_green_hue_deg).to_rgba8_gamut_mapped();
                let error_bg = Oklch::new(0.26, 0.036, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let error_pressed_bg = Oklch::new(0.31, 0.044, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let warning_bg = Oklch::new(0.26, 0.032, seeds.warning.h_deg).to_rgba8_gamut_mapped();
                let stale_bg = Oklch::new(0.26, 0.028, seeds.stale.h_deg).to_rgba8_gamut_mapped();
                let provenance_bg = Oklch::new(0.26, 0.030, seeds.provenance_green_hue_deg).to_rgba8_gamut_mapped();
                let role_cat_bg = Oklch::new(0.26, 0.032, seeds.role_cat_hue_deg).to_rgba8_gamut_mapped();

                Self {
                    mode,
                    surface_backdrop,
                    surface_card,
                    card_edge,
                    app_bar,
                    panel_bg,
                    surface_recessed,
                    surface_bg,
                    canvas_mat: surface_backdrop,
                    header_bg,
                    border,
                    divider: n[4],
                    hover_bg,
                    hover_border: accent,
                    active_bg,
                    pressed_bg,
                    selection_unemphasized_bg,
                    focus_ring: accent,
                    input_bg: app_bar,
                    input_border: border,
                    button_bg: header_bg,
                    button_border: n[9],
                    text_primary: n[15],
                    text_strong: n[16],
                    text_muted: n[14],
                    text_disabled: n[9],
                    icon: n[14],
                    accent,
                    accent_strong,
                    accent_hover,
                    accent_pressed,
                    on_accent: Rgba8::WHITE,
                    paper_white: Rgba8::WHITE,
                    scrim: n[0].with_alpha(148),
                    error,
                    warning,
                    stale,
                    error_bg,
                    error_pressed_bg,
                    warning_bg,
                    stale_bg,
                    provenance_bg,
                    role_cat_bg,
                    role_num: n[16],
                    role_cat: Oklch::new(0.77, 0.135, seeds.role_cat_hue_deg + 4.0).to_rgba8_gamut_mapped(),
                    role_lbl: n[12],
                    role_fx: link_green,
                    link_blue: accent,
                    text_link: accent,
                    link_green,
                    link_red: error,
                    excluded_cell_text: n[13],
                    graph_thumb_primary: Oklch::new(0.76, 0.115, 215.0).to_rgba8_gamut_mapped(),
                    graph_thumb_secondary: Oklch::new(0.75, 0.145, 48.0).to_rgba8_gamut_mapped(),
                    graph_thumb_muted: n[10],
                    icon_ink_neutral: Rgba8::rgb(0x9F, 0x9D, 0x96),
                    icon_ink_blue: Rgba8::rgb(0x68, 0xA8, 0xDF),
                    icon_ink_cyan: Rgba8::rgb(0x3A, 0xA9, 0x9F),
                    icon_ink_purple: Rgba8::rgb(0xB4, 0xA4, 0xEE),
                    icon_ink_orange: Rgba8::rgb(0xDA, 0x70, 0x2C),
                    icon_ink_red: Rgba8::rgb(0xD1, 0x4D, 0x41),
                }
            }
            UiThemeMode::HighContrast => {
                let n = oklab_even_steps(Rgba8::BLACK, Rgba8::WHITE, 17);
                let panel_bg = n[0];
                let surface_recessed = n[1];
                let surface_bg = lerp_oklab(n[1], n[2], 0.35);
                let border = n[14];
                // Flexoki 300 accent/status hues lifted for WCAG AAA (>= 7:1) on pure black/near-black.
                let accent = Oklch::new(0.84, ac * 0.72, ah - 15.0).to_rgba8_gamut_mapped();
                let accent_strong = Oklch::new(0.42, ac, ah).to_rgba8_gamut_mapped();
                let accent_hover = Oklch::new(0.36, ac, ah).to_rgba8_gamut_mapped();
                let accent_pressed = Oklch::new(0.31, ac, ah).to_rgba8_gamut_mapped();
                let hover_tint = Oklch::new(0.38, ac * 0.65, ah).to_rgba8_gamut_mapped();
                let active_tint = Oklch::new(0.42, ac * 0.75, ah).to_rgba8_gamut_mapped();
                let hover_bg = lerp_oklab(n[5], hover_tint, 0.40);
                let active_bg = lerp_oklab(n[6], active_tint, 0.50);
                // Pressed continues the hover step lighter (hover on n[5] -> pressed on n[6]), V7.2.
                let pressed_bg = lerp_oklab(n[6], hover_tint, 0.40);
                let selection_unemphasized_bg = n[4];
                let error = Oklch::new(0.82, seeds.error.c * 0.80, seeds.error.h_deg + 2.0).to_rgba8_gamut_mapped();
                let warning = Oklch::new(0.84, seeds.warning.c * 0.95, seeds.warning.h_deg + 8.0).to_rgba8_gamut_mapped();
                let stale = Oklch::new(0.86, seeds.stale.c * 1.15, seeds.stale.h_deg + 3.0).to_rgba8_gamut_mapped();
                let link_green = Oklch::new(0.84, 0.100, seeds.provenance_green_hue_deg - 6.0).to_rgba8_gamut_mapped();
                // HighContrast badges are outline-based on `surface_bg` for maximum legibility (V2.10).
                let error_bg = surface_bg;
                // Destructive press keeps its `error` outline and steps off both rest (`button_bg` n[3]) and hover.
                let error_pressed_bg = n[4];
                let warning_bg = surface_bg;
                let stale_bg = surface_bg;
                let provenance_bg = surface_bg;
                let role_cat_bg = surface_bg;

                Self {
                    mode,
                    surface_backdrop: panel_bg,
                    surface_card: surface_bg,
                    card_edge: border,
                    app_bar: panel_bg,
                    panel_bg,
                    surface_recessed,
                    surface_bg,
                    canvas_mat: panel_bg,
                    header_bg: n[3],
                    border,
                    divider: n[12],
                    hover_bg,
                    hover_border: accent,
                    active_bg,
                    pressed_bg,
                    selection_unemphasized_bg,
                    focus_ring: accent,
                    input_bg: panel_bg,
                    input_border: border,
                    button_bg: n[3],
                    button_border: border,
                    text_primary: Rgba8::WHITE,
                    text_strong: Rgba8::WHITE,
                    text_muted: n[15],
                    text_disabled: n[13],
                    icon: Rgba8::WHITE,
                    accent,
                    accent_strong,
                    accent_hover,
                    accent_pressed,
                    on_accent: Rgba8::WHITE,
                    paper_white: Rgba8::WHITE,
                    scrim: Rgba8::BLACK.with_alpha(176),
                    error,
                    warning,
                    stale,
                    error_bg,
                    error_pressed_bg,
                    warning_bg,
                    stale_bg,
                    provenance_bg,
                    role_cat_bg,
                    role_num: Rgba8::WHITE,
                    role_cat: Oklch::new(0.84, 0.130, seeds.role_cat_hue_deg + 8.0).to_rgba8_gamut_mapped(),
                    role_lbl: n[14],
                    role_fx: link_green,
                    link_blue: accent,
                    text_link: accent,
                    link_green,
                    link_red: error,
                    excluded_cell_text: n[14],
                    graph_thumb_primary: Oklch::new(0.86, 0.115, 212.0).to_rgba8_gamut_mapped(),
                    graph_thumb_secondary: Oklch::new(0.84, 0.140, 52.0).to_rgba8_gamut_mapped(),
                    graph_thumb_muted: n[13],
                    icon_ink_neutral: Rgba8::rgb(0xCE, 0xCD, 0xC3),
                    icon_ink_blue: Rgba8::rgb(0x88, 0xCC, 0xFF),
                    icon_ink_cyan: Rgba8::rgb(0x74, 0xE0, 0xD0),
                    icon_ink_purple: Rgba8::rgb(0xC8, 0xB8, 0xFF),
                    icon_ink_orange: Rgba8::rgb(0xEC, 0x8B, 0x49),
                    icon_ink_red: Rgba8::rgb(0xE8, 0x70, 0x5F),
                }
            }
        }
    }
}

/// Surface polarity preset for the CurveBook application shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UiThemeMode {
    #[default]
    Light,
    Dark,
    HighContrast,
}

impl UiThemeMode {
    /// All supported interface polarity presets in display order.
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::HighContrast];

    /// Construct the corresponding [`UiThemeSpec`] token palette for this mode.
    #[must_use]
    pub fn spec(self) -> UiThemeSpec {
        UiThemeSpec::for_mode(self)
    }

    /// Localization catalog key for this theme mode label.
    #[must_use]
    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Light => "theme.light",
            Self::Dark => "theme.dark",
            Self::HighContrast => "theme.high_contrast",
        }
    }
}

fn default_light_error() -> Rgba8 {
    DerivedUiPalette::for_mode(UiThemeMode::Light).error
}

fn default_light_warning() -> Rgba8 {
    DerivedUiPalette::for_mode(UiThemeMode::Light).warning
}

fn default_light_stale() -> Rgba8 {
    DerivedUiPalette::for_mode(UiThemeMode::Light).stale
}

/// Complete interface chrome, canvas paper, and sheet highlight color specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiThemeSpec {
    pub mode: UiThemeMode,
    /// Chrome/sidebar background color.
    pub bg: Rgba8,
    /// Primary worksheet/card surface background color.
    pub surface: Rgba8,
    /// Alias of [`Self::bg`] retained for sidebar panel callers.
    pub panel_bg: Rgba8,
    /// Alias of [`Self::surface`] retained for worksheet surface callers.
    pub surface_bg: Rgba8,
    pub text_primary: Rgba8,
    pub text_muted: Rgba8,
    /// Accent color for clickable text links, selected borders, focus/active indicators, and icons (never non-link text).
    pub accent: Rgba8,
    /// Crisp publication figure canvas background (kept white by default across all UI themes).
    pub paper_white: Rgba8,
    /// Subtle structural border meeting WCAG 2.2 AA UI boundary contrast (`>= 3.0:1`).
    pub border: Rgba8,
    /// Neutral muted slate foreground color for excluded grid cells.
    pub excluded_cell_text: Rgba8,
    /// Structural border/dot color for linked data regions (never rendered as foreground text).
    pub link_blue: Rgba8,
    pub link_green: Rgba8,
    pub link_red: Rgba8,
    #[serde(default = "default_light_error")]
    pub error: Rgba8,
    #[serde(default = "default_light_warning")]
    pub warning: Rgba8,
    #[serde(default = "default_light_stale")]
    pub stale: Rgba8,
    pub ui_scale: f32,
}

impl UiThemeSpec {
    /// Construct the canonical [`UiThemeSpec`] preset for `mode` from [`DerivedUiPalette`].
    #[must_use]
    pub fn for_mode(mode: UiThemeMode) -> Self {
        let p = DerivedUiPalette::for_mode(mode);
        Self {
            mode,
            bg: p.panel_bg,
            surface: p.surface_bg,
            panel_bg: p.panel_bg,
            surface_bg: p.surface_bg,
            text_primary: p.text_primary,
            text_muted: p.text_muted,
            accent: p.accent,
            paper_white: p.paper_white,
            border: p.border,
            excluded_cell_text: p.excluded_cell_text,
            link_blue: p.link_blue,
            link_green: p.link_green,
            link_red: p.link_red,
            error: p.error,
            warning: p.warning,
            stale: p.stale,
            ui_scale: 1.0,
        }
    }

    /// Light publication studio preset (`WCAG AA` compliant chrome and crisp paper canvas).
    #[must_use]
    pub fn light() -> Self {
        Self::for_mode(UiThemeMode::Light)
    }

    /// Dark laboratory workspace preset keeping `paper_white` crisp for publication figures.
    #[must_use]
    pub fn dark() -> Self {
        Self::for_mode(UiThemeMode::Dark)
    }

    /// High-contrast accessibility preset exceeding WCAG AAA primary text contrast (`>= 18:1`)
    /// while keeping `paper_white` crisp white for publication graph previews.
    #[must_use]
    pub fn high_contrast() -> Self {
        Self::for_mode(UiThemeMode::HighContrast)
    }

    /// Contrast ratio of [`Self::text_primary`] against [`Self::surface`].
    #[must_use]
    pub fn primary_text_contrast(&self) -> f64 {
        wcag_contrast_ratio(self.text_primary, self.surface)
    }

    /// Contrast ratio of [`Self::text_primary`] against [`Self::bg`].
    #[must_use]
    pub fn panel_text_contrast(&self) -> f64 {
        wcag_contrast_ratio(self.text_primary, self.bg)
    }

    /// Contrast ratio of [`Self::text_muted`] against [`Self::surface`].
    #[must_use]
    pub fn muted_text_contrast(&self) -> f64 {
        wcag_contrast_ratio(self.text_muted, self.surface)
    }

    /// Contrast ratio of [`Self::accent`] against [`Self::surface`].
    #[must_use]
    pub fn accent_contrast(&self) -> f64 {
        wcag_contrast_ratio(self.accent, self.surface)
    }

    /// Whether primary text, muted text, accent, and semantic status colors meet WCAG 2.2 AA
    /// (`>= 4.5:1`) on both [`Self::surface`] and [`Self::bg`].
    #[must_use]
    pub fn meets_wcag_aa(&self) -> bool {
        [
            self.text_primary,
            self.text_muted,
            self.excluded_cell_text,
            self.accent,
            self.error,
            self.warning,
            self.stale,
            self.link_blue,
            self.link_green,
            self.link_red,
        ]
        .into_iter()
        .all(|fg| fg.meets_wcag_aa(self.surface) && fg.meets_wcag_aa(self.bg))
    }

    /// Whether primary text, muted text, accent, and semantic status colors meet WCAG 2.2 AAA (`>= 7.0:1`).
    #[must_use]
    pub fn meets_wcag_aaa(&self) -> bool {
        [self.text_primary, self.text_muted, self.excluded_cell_text, self.accent, self.error, self.warning, self.stale]
            .into_iter()
            .all(|fg| fg.meets_wcag_aaa(self.surface) && fg.meets_wcag_aaa(self.bg))
    }

    /// Whether structural UI borders meet WCAG 2.2 AA graphical contrast (`>= 3.0:1`).
    #[must_use]
    pub fn meets_wcag_aa_borders(&self) -> bool {
        self.border.meets_wcag_aa_large(self.surface) && self.border.meets_wcag_aa_large(self.bg)
    }

    /// Scale a base point size by a finite clamped `ui_scale` (`0.75..=3.0`).
    #[must_use]
    pub fn scaled_pt(&self, base_pt: f32) -> f32 {
        let base = if base_pt.is_finite() && base_pt > 0.0 { base_pt } else { 12.0 };
        let scale = if self.ui_scale.is_finite() { self.ui_scale.clamp_or_lo(0.75, 3.0) } else { 1.0 };
        base * scale
    }
}

impl Default for UiThemeSpec {
    fn default() -> Self {
        Self::light()
    }
}

/// Compute the WCAG 2.2 contrast ratio (`1.0..=21.0`) between two sRGB colors.
#[must_use]
pub fn wcag_contrast_ratio(foreground: Rgba8, background: Rgba8) -> f64 {
    foreground.contrast_ratio(background)
}

/// Descriptor for an active font face compiled into `curvebook-text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BundledFontEntry {
    pub name: &'static str,
    pub byte_len: usize,
}

/// Register bundled interface and scientific fonts from `curvebook-text`.
///
/// Returns the number of non-empty bundled font faces available (`0` cleanly when compiled with
/// `--no-default-features` or when `CURVEBOOK_FONTS_DIR` was unset at build time).
#[must_use]
pub fn install_fonts() -> usize {
    if !crate::bundled_fonts_enabled() || !curvebook_text::has_bundled_fonts_feature() {
        return 0;
    }
    curvebook_text::UI_FONTS.iter().filter(|(name, bytes)| !name.is_empty() && !bytes.is_empty()).count()
}

/// Inspect active bundled font face descriptors (empty when `bundled-fonts` is disabled).
#[must_use]
pub fn bundled_font_entries() -> Vec<BundledFontEntry> {
    if !crate::bundled_fonts_enabled() || !curvebook_text::has_bundled_fonts_feature() {
        return Vec::new();
    }
    curvebook_text::UI_FONTS
        .iter()
        .filter(|(name, bytes)| !name.is_empty() && !bytes.is_empty())
        .map(|(name, bytes)| BundledFontEntry { name, byte_len: bytes.len() })
        .collect()
}

/// Font availability and script-support diagnostics without host filesystem probing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontDiagnostics {
    pub bundled_count: usize,
    pub system_cjk_candidates: &'static [&'static str],
    pub rtl_supported: bool,
}

/// Inspect bundled font count, system CJK fallback candidates, and RTL script routing for `locale`.
#[must_use]
pub fn font_diagnostics(locale: &str) -> FontDiagnostics {
    FontDiagnostics {
        bundled_count: install_fonts(),
        system_cjk_candidates: curvebook_text::system_cjk_font_candidates(locale),
        rtl_supported: curvebook_text::is_rtl_locale(locale),
    }
}

#[derive(Debug, Clone)]
struct FontFaceEntry {
    name: String,
    bytes: std::sync::Arc<Vec<u8>>,
    sfnt_offset: usize,
}

const MAX_GLYPH_FACE_CACHE_ENTRIES: usize = 4096;

#[derive(Clone)]
struct GlyphFaceCache(std::sync::Arc<curvebook_platform::sync::Mutex<std::collections::HashMap<char, Option<usize>>>>);

impl GlyphFaceCache {
    fn new() -> Self {
        Self(std::sync::Arc::new(curvebook_platform::sync::Mutex::named("fontbook_glyph_face_cache", std::collections::HashMap::new())))
    }

    fn get(&self, ch: char) -> Option<Option<usize>> {
        self.0.lock().ok().and_then(|guard| guard.get(&ch).copied())
    }

    fn insert(&self, ch: char, face_idx: Option<usize>) {
        if let Ok(mut guard) = self.0.lock() {
            if guard.len() >= MAX_GLYPH_FACE_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(ch, face_idx);
        }
    }
}

impl std::fmt::Debug for GlyphFaceCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlyphFaceCache").finish_non_exhaustive()
    }
}

fn collect_font_entries_shared(path: &str, shared: std::sync::Arc<Vec<u8>>, out: &mut Vec<FontFaceEntry>) {
    let offsets: Vec<usize> = curvebook_text::TrueTypeFont::parse_collection(&shared).into_iter().map(|(off, _)| off).collect();
    if offsets.is_empty() {
        return;
    }
    let multi = offsets.len() > 1;
    for (idx, sfnt_offset) in offsets.into_iter().enumerate() {
        let name = if multi && idx > 0 { format!("{path}#{idx}") } else { path.to_owned() };
        out.push(FontFaceEntry { name, bytes: std::sync::Arc::clone(&shared), sfnt_offset });
    }
}

fn collect_font_entries(path: &str, bytes: Vec<u8>, out: &mut Vec<FontFaceEntry>) {
    let shared: std::sync::Arc<Vec<u8>> = std::sync::Arc::new(bytes);
    collect_font_entries_shared(path, shared, out);
}

/// In-memory TrueType/OpenType font collection combining embedded fallbacks and optional
/// host system font faces for multi-script glyph shaping and rasterization.
#[derive(Debug, Clone)]
pub struct FontBook {
    faces: Vec<FontFaceEntry>,
    glyph_face_cache: GlyphFaceCache,
}

impl Default for FontBook {
    fn default() -> Self {
        Self::with_embedded_fallback()
    }
}

impl FontBook {
    /// Load bundled fonts (when compiled with `bundled-fonts`) plus the deterministic minimal TTF fallback.
    #[must_use]
    pub fn with_embedded_fallback() -> Self {
        let mut faces = Vec::new();
        if crate::bundled_fonts_enabled() && curvebook_text::has_bundled_fonts_feature() {
            for &(name, bytes) in curvebook_text::UI_FONTS {
                if !name.is_empty() && curvebook_text::TrueTypeFont::parse(bytes).is_some() {
                    faces.push(FontFaceEntry { name: name.to_owned(), bytes: std::sync::Arc::new(bytes.to_vec()), sfnt_offset: 0 });
                }
            }
        }
        let minimal = curvebook_text::build_minimal_truetype_font();
        if curvebook_text::TrueTypeFont::parse(&minimal).is_some() {
            faces.push(FontFaceEntry { name: String::from("CurveBook Minimal Fallback"), bytes: std::sync::Arc::new(minimal), sfnt_offset: 0 });
        }
        Self { faces, glyph_face_cache: GlyphFaceCache::new() }
    }

    /// Construct a [`FontBook`] probing optional `CURVEBOOK_FONTS_DIR` and standard host OS system
    /// TrueType/OpenType font files when available on native targets, always retaining the embedded
    /// fallback faces.
    #[must_use]
    pub fn with_system_and_fallback() -> Self {
        let mut book = Self::with_embedded_fallback();
        let mut host_entries = Vec::new();
        for font in crate::font_discovery::cached_host_fonts() {
            collect_font_entries_shared(&font.label, std::sync::Arc::clone(&font.bytes), &mut host_entries);
        }
        if !host_entries.is_empty() {
            book.faces.splice(0..0, host_entries);
        }
        let _ = book.load_env_fonts_dir();
        book
    }

    /// Probe `.ttf` / `.otf` / `.ttc` / `.otc` files from `CURVEBOOK_FONTS_DIR` when set on native targets,
    /// using the shared manifest + bounded recursive discovery pipeline (`CB-407`, `CB-436`, `CB-488`).
    pub fn load_env_fonts_dir(&mut self) -> usize {
        let Some(dir_os) = std::env::var_os("CURVEBOOK_FONTS_DIR").filter(|v| !v.is_empty()) else {
            return 0;
        };
        self.load_env_fonts_from_dir(std::path::Path::new(&dir_os))
    }

    /// Probe bounded SFNT font files from an explicit override directory (supporting `fonts/manifest.txt`,
    /// `manifest.txt`, and bounded recursive traversal with symlink containment checks).
    pub fn load_env_fonts_from_dir(&mut self, dir: &std::path::Path) -> usize {
        let discovered = crate::font_discovery::discover_env_fonts_in_dir(dir);
        let mut prepended = Vec::new();
        for font in discovered {
            collect_font_entries_shared(&font.label, font.bytes, &mut prepended);
        }
        let loaded = prepended.len();
        if loaded > 0 {
            self.faces.splice(0..0, prepended);
            self.glyph_face_cache = GlyphFaceCache::new();
        }
        loaded
    }

    /// Parse and prepend a single SFNT or `.ttc` TrueType collection from raw `bytes`,
    /// returning how many sub-faces were registered.
    pub fn prepend_font_bytes(&mut self, name: &str, bytes: Vec<u8>) -> usize {
        let mut out = Vec::new();
        collect_font_entries(name, bytes, &mut out);
        let count = out.len();
        if count > 0 {
            self.faces.splice(0..0, out);
            self.glyph_face_cache = GlyphFaceCache::new();
        }
        count
    }

    /// Read and register valid SFNT/TrueType or `.ttc` collection faces from explicit `paths`,
    /// prepending them ahead of fallbacks within bounded file-count and aggregate byte budgets.
    pub fn load_host_font_paths(&mut self, paths: &[&str]) -> usize {
        let mut prepended = Vec::new();
        let mut files_loaded = 0usize;
        let mut remaining_budget = crate::font_discovery::MAX_TOTAL_FONT_BYTES;
        for &path in paths {
            if files_loaded >= crate::font_discovery::MAX_ENV_FONT_FILES || remaining_budget == 0 {
                break;
            }
            let Some(bytes) = crate::font_discovery::read_font_bytes_bounded(std::path::Path::new(path), &mut remaining_budget, false) else {
                continue;
            };
            files_loaded += 1;
            collect_font_entries_shared(path, bytes, &mut prepended);
        }
        let loaded = prepended.len();
        if loaded > 0 {
            self.faces.splice(0..0, prepended);
            self.glyph_face_cache = GlyphFaceCache::new();
        }
        loaded
    }

    /// Names/paths of loaded font faces in priority order.
    #[must_use]
    pub fn face_names(&self) -> Vec<&str> {
        self.faces.iter().map(|entry| entry.name.as_str()).collect()
    }

    /// Parse all loaded faces as zero-copy [`curvebook_text::TrueTypeFont`] readers.
    #[must_use]
    pub fn parsed_faces(&self) -> Vec<(&str, curvebook_text::TrueTypeFont<'_>)> {
        self.faces
            .iter()
            .filter_map(|entry| curvebook_text::TrueTypeFont::parse_at(&entry.bytes, entry.sfnt_offset).map(|ttf| (entry.name.as_str(), ttf)))
            .collect()
    }

    /// Parse the face at `index` in priority order (supporting both standalone SFNT and `.ttc` sub-faces).
    #[must_use]
    pub fn parsed_face(&self, index: usize) -> Option<curvebook_text::TrueTypeFont<'_>> {
        self.faces.get(index).and_then(|entry| curvebook_text::TrueTypeFont::parse_at(&entry.bytes, entry.sfnt_offset))
    }

    /// Raw `(face_name, sfnt_bytes)` slices in priority order.
    #[must_use]
    pub fn raw_faces(&self) -> Vec<(&str, &[u8])> {
        self.faces.iter().map(|entry| (entry.name.as_str(), entry.bytes.as_slice())).collect()
    }

    /// Stable FNV-1a fingerprint over loaded face names, byte lengths, and SFNT offsets.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for entry in &self.faces {
            for b in entry.name.as_bytes() {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            for b in (entry.bytes.len() as u64).to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            for b in (entry.sfnt_offset as u64).to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    /// Shape `text` cleanly (applying BiDi visual reordering for RTL locales) and rasterize via
    /// loaded [`curvebook_text::TrueTypeFont`] glyph outlines + vector fallback into an RGBA pixmap.
    ///
    /// Returns `(ttf_mapped_glyph_count, image)`.
    ///
    /// # Errors
    /// Returns a [`curvebook_render::RenderError`] if scene rasterization fails for invalid `spec`.
    pub fn rasterize_shaped_text(
        &self,
        text: &str,
        locale: &str,
        font_size_pt: f64,
        spec: curvebook_render::RenderTargetSpec,
        foreground: Rgba8,
        background: Rgba8,
    ) -> Result<(usize, curvebook_render::RasterImage), curvebook_render::RenderError> {
        let is_rtl = curvebook_text::is_rtl_locale(locale);
        let direction = if is_rtl { curvebook_text::TextDirection::Rtl } else { curvebook_text::TextDirection::Ltr };
        let visual = curvebook_text::reorder_visual_bidi(text, direction);
        let mut parsed_slots: Vec<Option<Option<curvebook_text::TrueTypeFont<'_>>>> = vec![None; self.faces.len()];

        let page_w = f64::from(spec.width_px.max(1)) * 72.0 / f64::from(spec.dpi.max(1));
        let page_h = f64::from(spec.height_px.max(1)) * 72.0 / f64::from(spec.dpi.max(1));
        let mut scene = curvebook_chart::ChartScene::new(String::from("fontbook-qa"), String::from(locale), page_w, page_h, Some(background));

        let mut pen_x = 12.0;
        let baseline_y = (font_size_pt * 1.4).max(16.0);
        let mut ttf_mapped = 0usize;

        for ch in visual.chars() {
            if ch.is_control() {
                continue;
            }
            if let Some((adv, path)) = self.first_ttf_glyph_path_lazy(&mut parsed_slots, ch, pen_x, baseline_y, font_size_pt) {
                if !path.commands.is_empty() {
                    scene.primitives.push(curvebook_chart::ScenePrimitive::Path {
                        path,
                        fill: Some(curvebook_chart::FillPaint::solid(foreground)),
                        stroke: None,
                        clip: None,
                    });
                    ttf_mapped += 1;
                }
                pen_x += adv.max(font_size_pt * 0.25);
            } else {
                let rich = curvebook_text::RichText::plain(ch.to_string());
                let metrics = curvebook_text::measure_text_pt(&rich, font_size_pt);
                scene.primitives.push(curvebook_chart::ScenePrimitive::Text(curvebook_chart::PositionedText {
                    rich,
                    anchor_pt: curvebook_chart::PointPt::new(pen_x, baseline_y),
                    anchor: curvebook_chart::TextAnchor::Start,
                    font_size_pt,
                    rotation_deg: 0.0,
                    color: foreground,
                }));
                pen_x += metrics.width_pt.max(font_size_pt * 0.45);
            }
        }

        let img = curvebook_render::render_scene(&scene, spec)?;
        Ok((ttf_mapped, img))
    }
    fn first_ttf_glyph_path_lazy<'a>(
        &'a self,
        parsed_slots: &mut [Option<Option<curvebook_text::TrueTypeFont<'a>>>],
        ch: char,
        pen_x: f64,
        baseline_y: f64,
        font_size_pt: f64,
    ) -> Option<(f64, curvebook_chart::Path2D)> {
        let face_idx = if let Some(cached) = self.glyph_face_cache.get(ch) {
            cached?
        } else {
            let mut found = None;
            for (idx, entry) in self.faces.iter().enumerate() {
                let slot = parsed_slots.get_mut(idx)?;
                let parsed = slot.get_or_insert_with(|| curvebook_text::TrueTypeFont::parse_at(&entry.bytes, entry.sfnt_offset));
                if let Some(ttf) = parsed.as_ref()
                    && ttf.glyph_id(ch).is_some()
                {
                    found = Some(idx);
                    break;
                }
            }
            self.glyph_face_cache.insert(ch, found);
            found?
        };
        let entry = self.faces.get(face_idx)?;
        let slot = parsed_slots.get_mut(face_idx)?;
        let ttf = slot.get_or_insert_with(|| curvebook_text::TrueTypeFont::parse_at(&entry.bytes, entry.sfnt_offset)).as_ref()?;
        let cmds = curvebook_text::glyph_paths::outline_ttf_glyph(ttf, ch, pen_x, baseline_y, font_size_pt, false)?;
        let adv = ttf.advance_em(ch).unwrap_or(0.55) * font_size_pt;
        Some((adv, glyph_cmds_to_path(&cmds)))
    }
}

fn glyph_cmds_to_path(cmds: &[curvebook_text::GlyphOutlineCmd]) -> curvebook_chart::Path2D {
    let mut path = curvebook_chart::Path2D::new();
    for cmd in cmds {
        match *cmd {
            curvebook_text::GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                path.commands.push(curvebook_chart::PathCmd::MoveTo(curvebook_chart::PointPt::new(x_pt, y_pt)));
            }
            curvebook_text::GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                path.commands.push(curvebook_chart::PathCmd::LineTo(curvebook_chart::PointPt::new(x_pt, y_pt)));
            }
            curvebook_text::GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                path.commands.push(curvebook_chart::PathCmd::QuadTo {
                    control: curvebook_chart::PointPt::new(cx_pt, cy_pt),
                    to: curvebook_chart::PointPt::new(x_pt, y_pt),
                });
            }
            curvebook_text::GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                path.commands.push(curvebook_chart::PathCmd::CubicTo {
                    c1: curvebook_chart::PointPt::new(c1x_pt, c1y_pt),
                    c2: curvebook_chart::PointPt::new(c2x_pt, c2y_pt),
                    to: curvebook_chart::PointPt::new(x_pt, y_pt),
                });
            }
            curvebook_text::GlyphOutlineCmd::Close => path.commands.push(curvebook_chart::PathCmd::Close),
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use curvebook_palette::Rgba8;

    use super::{UiThemeMode, UiThemeSpec, WCAG_AA_TEXT_MIN_RATIO, font_diagnostics, install_fonts, wcag_contrast_ratio};

    #[test]
    fn all_theme_presets_meet_wcag_aa_and_keep_paper_white() {
        for mode in UiThemeMode::ALL {
            let spec = UiThemeSpec::for_mode(mode);
            assert_eq!(spec.mode, mode);
            assert_eq!(spec.paper_white, Rgba8::WHITE);
            assert!(spec.primary_text_contrast() >= WCAG_AA_TEXT_MIN_RATIO, "{mode:?} primary contrast too low");
            assert!(spec.panel_text_contrast() >= WCAG_AA_TEXT_MIN_RATIO, "{mode:?} panel contrast too low");
            assert!(spec.muted_text_contrast() >= WCAG_AA_TEXT_MIN_RATIO, "{mode:?} muted contrast too low");
            assert!(spec.meets_wcag_aa(), "{mode:?} failed AA check");
            assert!(spec.meets_wcag_aa_borders(), "{mode:?} failed border AA check");
        }
        let hc = UiThemeSpec::high_contrast();
        assert!(hc.primary_text_contrast() >= 18.0, "HighContrast primary contrast {} < 18.0", hc.primary_text_contrast());
        assert!(hc.meets_wcag_aaa(), "HighContrast failed AAA check");
    }

    #[test]
    fn derived_palette_keeps_chrome_neutral_and_accent_distinct_from_okabe_ito_series() {
        for mode in UiThemeMode::ALL {
            let p = super::DerivedUiPalette::for_mode(mode);
            for neutral in [
                p.surface_backdrop,
                p.surface_card,
                p.card_edge,
                p.panel_bg,
                p.surface_recessed,
                p.surface_bg,
                p.app_bar,
                p.header_bg,
                p.divider,
                p.border,
                p.selection_unemphasized_bg,
                p.excluded_cell_text,
                p.role_num,
            ] {
                assert!(neutral.to_oklch().c <= 0.004, "{mode:?} neutral {neutral:?} exceeded V3.5 0.004 chroma cap ({:.5})", neutral.to_oklch().c);
            }
            assert_eq!(p.panel_bg, p.surface_backdrop);
            assert_eq!(p.surface_bg, p.surface_card);
            assert_eq!(p.canvas_mat, p.surface_backdrop);
            assert_eq!(p.text_link, p.accent, "{mode:?} text_link must match accent");
            assert!(p.excluded_cell_text.meets_wcag_aa(p.surface_bg), "{mode:?} excluded_cell_text AA surface_bg");
            assert!(p.excluded_cell_text.meets_wcag_aa(p.panel_bg), "{mode:?} excluded_cell_text AA panel_bg");
            assert!(p.excluded_cell_text.meets_wcag_aa(p.active_bg), "{mode:?} excluded_cell_text AA active_bg");
            assert!(p.role_num.meets_wcag_aa(p.surface_recessed), "{mode:?} role_num AA surface_recessed");
        }
        let hc_p = super::DerivedUiPalette::for_mode(UiThemeMode::HighContrast);
        assert!(hc_p.excluded_cell_text.meets_wcag_aaa(hc_p.surface_bg), "HighContrast excluded_cell_text AAA surface_bg");
        assert!(hc_p.excluded_cell_text.meets_wcag_aaa(hc_p.panel_bg), "HighContrast excluded_cell_text AAA panel_bg");
        let dark = super::DerivedUiPalette::for_mode(UiThemeMode::Dark);
        assert!(
            dark.surface_recessed.to_oklab().l < dark.surface_backdrop.to_oklab().l
                && dark.surface_backdrop.to_oklab().l < dark.surface_card.to_oklab().l
                && dark.surface_card.to_oklab().l < dark.card_edge.to_oklab().l,
            "Dark Mode higher surface tiers and card rim must step lighter in OKLab"
        );
        let light = super::DerivedUiPalette::for_mode(UiThemeMode::Light);
        let light_hover_l = light.hover_bg.to_oklab().l;
        let light_divider_l = light.divider.to_oklab().l;
        let light_recessed_l = light.surface_recessed.to_oklab().l;
        let light_backdrop_l = light.surface_backdrop.to_oklab().l;
        let light_card_l = light.surface_card.to_oklab().l;
        assert!((light_backdrop_l - 0.965).abs() <= 0.008, "Light Mode surface_backdrop must sit near OKLab L = 0.965 (got {light_backdrop_l:.4})");
        assert_eq!(light.surface_card, Rgba8::WHITE, "Light Mode cards must be white");
        assert!(
            light_recessed_l < light_backdrop_l && light_backdrop_l < light_card_l,
            "Light Mode recessed < backdrop < card ordering failed (recessed={light_recessed_l:.4}, backdrop={light_backdrop_l:.4}, card={light_card_l:.4})"
        );
        for (name, target_l) in [("hover_bg", light_hover_l), ("surface_recessed", light_recessed_l), ("divider", light_divider_l)] {
            assert!(
                (light_backdrop_l - target_l).abs() >= 0.03,
                "Light Mode {name} must stay >= 0.03 OKLab ΔL from surface_backdrop (got {:.4})",
                (light_backdrop_l - target_l).abs()
            );
            assert!(
                (light_card_l - target_l).abs() >= 0.03,
                "Light Mode {name} must stay >= 0.03 OKLab ΔL from surface_card (got {:.4})",
                (light_card_l - target_l).abs()
            );
        }
        assert!(light.hover_bg.to_oklch().c <= 0.004, "Light hover_bg chroma must stay <= 0.004");
        let light_accent = super::DerivedUiPalette::for_mode(UiThemeMode::Light).accent.to_oklab();
        for &series_color in curvebook_palette::OKABE_ITO {
            let dist = light_accent.distance(series_color.to_oklab());
            assert!(dist >= 0.05, "UI accent {light_accent:?} too close to Okabe-Ito series {series_color:?} (DeltaE_OK={dist:.4})");
        }
    }

    #[test]
    fn wcag_contrast_and_install_fonts_behave_cleanly() {
        assert!((wcag_contrast_ratio(Rgba8::BLACK, Rgba8::WHITE) - 21.0).abs() < 1e-9);
        assert_eq!(install_fonts(), super::bundled_font_entries().len());
    }

    #[test]
    fn font_diagnostics_reports_locale_cjk_and_rtl_without_fs_probe() {
        let en = font_diagnostics("en");
        assert_eq!(en.bundled_count, install_fonts());
        assert!(!en.rtl_supported);

        let ja = font_diagnostics("ja");
        assert!(!ja.system_cjk_candidates.is_empty());
        assert!(!ja.rtl_supported);

        let zh = font_diagnostics("zh-TW");
        assert!(!zh.system_cjk_candidates.is_empty());
        assert!(!zh.rtl_supported);

        let ar = font_diagnostics("ar");
        assert!(ar.rtl_supported);

        let he = font_diagnostics("he-IL");
        assert!(he.rtl_supported);
    }

    #[test]
    fn font_book_loads_ttc_collections_without_panicking_or_duplicating_blobs() {
        let sfnt = curvebook_text::build_minimal_truetype_font();
        let num_tables = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;
        let header_len = 12 + 4 * 2; // 'ttcf'(4) + ver(4) + count(4) + 2 offsets(8)
        let face0_off = header_len;
        let face1_off = header_len + sfnt.len();

        let shift_sfnt = |base_off: usize| -> Vec<u8> {
            let mut copy = sfnt.clone();
            for t in 0..num_tables {
                let off_pos = 12 + t * 16 + 8;
                let orig = u32::from_be_bytes([copy[off_pos], copy[off_pos + 1], copy[off_pos + 2], copy[off_pos + 3]]);
                let shifted = orig + (base_off as u32);
                copy[off_pos..off_pos + 4].copy_from_slice(&shifted.to_be_bytes());
            }
            copy
        };

        let mut ttc = Vec::new();
        ttc.extend_from_slice(b"ttcf");
        ttc.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
        ttc.extend_from_slice(&2_u32.to_be_bytes());
        ttc.extend_from_slice(&(face0_off as u32).to_be_bytes());
        ttc.extend_from_slice(&(face1_off as u32).to_be_bytes());
        ttc.extend_from_slice(&shift_sfnt(face0_off));
        ttc.extend_from_slice(&shift_sfnt(face1_off));

        let mut book = super::FontBook::with_embedded_fallback();
        let fp_before = book.fingerprint();
        let loaded = book.prepend_font_bytes("synthetic/NotoSansCJK-Regular.ttc", ttc);
        assert_eq!(loaded, 2);
        assert_eq!(book.face_names()[0], "synthetic/NotoSansCJK-Regular.ttc");
        assert_eq!(book.face_names()[1], "synthetic/NotoSansCJK-Regular.ttc#1");
        assert!(book.parsed_face(0).is_some());
        assert!(book.parsed_face(1).is_some());
        assert!(book.parsed_faces().len() >= 3);
        assert_ne!(book.fingerprint(), fp_before);
    }
}
