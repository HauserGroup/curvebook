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
    /// Warm amber/ochre seed for assumption and clipping warnings (`>= 30°` OKLCH hue from `error`, `V2.2`, `V2.5`).
    pub warning: Oklch,
    /// Flexoki Yellow-ochre seed for out-of-date/stale downstream results.
    pub stale: Oklch,
    /// Flexoki Cyan hue (`deg`) for live-linked provenance borders and `FX=` formula badges.
    pub provenance_green_hue_deg: f64,
    /// Flexoki Purple hue (`deg`) for categorical (`CAT`) variable-role badges (off `warning` hue per `V1.3`, `V2.2`, `V2.5`).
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
        warning: Oklch { l: 0.51, c: 0.140, h_deg: 62.0, alpha: 1.0 },
        stale: Oklch { l: 0.51, c: 0.115, h_deg: 86.0, alpha: 1.0 },
        provenance_green_hue_deg: 187.0,
        role_cat_hue_deg: 300.0,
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
    /// Frozen data-sheet row/column gutter background (lighter than `surface_backdrop` in Light).
    pub sheet_gutter_bg: Rgba8,
    /// Workspace header strip background (slightly darker than `surface_backdrop` in Light).
    pub workspace_header_bg: Rgba8,
    pub canvas_mat: Rgba8,
    pub header_bg: Rgba8,
    pub border: Rgba8,
    pub divider: Rgba8,
    /// Structural `1 pt` pane seam between major workspace regions (darker than internal `divider` in Light).
    pub pane_divider: Rgba8,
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
        let step = |ramp: &[Rgba8], idx: usize| ramp.get(idx).copied().unwrap_or(Rgba8::BLACK);

        match mode {
            UiThemeMode::Light => {
                let dark_ink = Oklch::new(0.18, chrome_c, nh).to_rgba8_gamut_mapped();
                let n = oklab_even_steps(dark_ink, Rgba8::WHITE, 17);
                let surface_backdrop = Oklch::new(0.965, chrome_c, nh).to_rgba8_gamut_mapped();
                let surface_card = Rgba8::WHITE;
                let sheet_gutter_bg = Oklch::new(0.978, chrome_c, nh).to_rgba8_gamut_mapped();
                let workspace_header_bg = Oklch::new(0.944, chrome_c, nh).to_rgba8_gamut_mapped();
                let canvas_mat = Oklch::new(0.920, chrome_c, nh).to_rgba8_gamut_mapped();
                let card_edge = Oklch::new(0.892, chrome_c, nh).to_rgba8_gamut_mapped();
                let surface_recessed = Oklch::new(0.925, chrome_c, nh).to_rgba8_gamut_mapped();
                let divider = Oklch::new(0.905, chrome_c, nh).to_rgba8_gamut_mapped();
                let pane_divider = Oklch::new(0.852, chrome_c, nh).to_rgba8_gamut_mapped();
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
                let border = step(&n, 8);
                let error = Oklch::new(seeds.error.l, seeds.error.c, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let warning = Oklch::new(seeds.warning.l, seeds.warning.c, seeds.warning.h_deg).to_rgba8_gamut_mapped();
                let stale = Oklch::new(seeds.stale.l, seeds.stale.c, seeds.stale.h_deg).to_rgba8_gamut_mapped();
                let link_green = Oklch::new(0.483, 0.075, seeds.provenance_green_hue_deg).to_rgba8_gamut_mapped();
                let error_bg = Oklch::new(0.945, 0.024, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let error_pressed_bg = Oklch::new(0.905, 0.040, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let warning_bg = Oklch::new(0.942, 0.034, seeds.warning.h_deg).to_rgba8_gamut_mapped();
                let stale_bg = Oklch::new(0.945, 0.026, seeds.stale.h_deg).to_rgba8_gamut_mapped();
                let provenance_bg = Oklch::new(0.945, 0.022, seeds.provenance_green_hue_deg).to_rgba8_gamut_mapped();
                let role_cat_bg = Oklch::new(0.945, 0.022, seeds.role_cat_hue_deg).to_rgba8_gamut_mapped();

                Self {
                    mode,
                    surface_backdrop,
                    surface_card,
                    card_edge,
                    app_bar,
                    panel_bg,
                    surface_recessed,
                    surface_bg,
                    sheet_gutter_bg,
                    workspace_header_bg,
                    canvas_mat,
                    header_bg,
                    border,
                    divider,
                    pane_divider,
                    hover_bg,
                    hover_border: accent,
                    active_bg,
                    pressed_bg,
                    selection_unemphasized_bg,
                    focus_ring: accent,
                    input_bg: surface_bg,
                    input_border: border,
                    button_bg,
                    button_border: step(&n, 7),
                    text_primary: step(&n, 1),
                    text_strong: step(&n, 0),
                    text_muted: step(&n, 3),
                    text_disabled: step(&n, 8),
                    icon: step(&n, 2),
                    accent,
                    accent_strong,
                    accent_hover,
                    accent_pressed,
                    on_accent: Rgba8::WHITE,
                    paper_white: Rgba8::WHITE,
                    scrim: step(&n, 0).with_alpha(128),
                    error,
                    warning,
                    stale,
                    error_bg,
                    error_pressed_bg,
                    warning_bg,
                    stale_bg,
                    provenance_bg,
                    role_cat_bg,
                    role_num: step(&n, 0),
                    role_cat: Oklch::new(0.465, 0.115, seeds.role_cat_hue_deg).to_rgba8_gamut_mapped(),
                    role_lbl: step(&n, 4),
                    role_fx: link_green,
                    link_blue: accent,
                    text_link: accent,
                    link_green,
                    link_red: error,
                    excluded_cell_text: step(&n, 4),
                    graph_thumb_primary: Oklch::new(0.47, 0.125, 218.0).to_rgba8_gamut_mapped(),
                    graph_thumb_secondary: Oklch::new(0.52, 0.155, 42.0).to_rgba8_gamut_mapped(),
                    graph_thumb_muted: step(&n, 5),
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
                let surface_recessed = lerp_oklab(step(&n, 0), step(&n, 1), 0.30);
                let surface_backdrop = step(&n, 1);
                let panel_bg = surface_backdrop;
                let app_bar = surface_backdrop;
                let surface_card = step(&n, 2);
                let surface_bg = surface_card;
                // Faint lighter rim for Dark Mode cards and floats (V3.2, V3.3).
                let card_edge = lerp_oklab(step(&n, 3), step(&n, 4), 0.55);
                let header_bg = step(&n, 3);
                let border = step(&n, 8);
                // Flexoki blue-400 hue lifted slightly in L to clear >= 4.5:1 on surface_card and header_bg.
                let accent = Oklch::new(0.75, ac * 0.85, ah - 7.0).to_rgba8_gamut_mapped();
                // Flexoki blue-600 (#205EA6) behind on_accent = #FFFFFF.
                let accent_strong = Oklch::new(seeds.accent.l, ac, ah).to_rgba8_gamut_mapped();
                let accent_hover = Oklch::new(seeds.accent.l - 0.055, ac * 0.90, ah).to_rgba8_gamut_mapped();
                let accent_pressed = Oklch::new(seeds.accent.l - 0.105, ac * 0.85, ah).to_rgba8_gamut_mapped();
                let hover_tint = Oklch::new(0.44, ac * 0.45, ah).to_rgba8_gamut_mapped();
                let active_tint = Oklch::new(0.41, ac * 0.55, ah).to_rgba8_gamut_mapped();
                let hover_bg = lerp_oklab(step(&n, 5), hover_tint, 0.35);
                let active_bg = lerp_oklab(step(&n, 4), active_tint, 0.45);
                // Pressed continues the hover step lighter (hover on n[5] -> pressed on n[6]), V7.2.
                let pressed_bg = lerp_oklab(step(&n, 6), hover_tint, 0.35);
                let selection_unemphasized_bg = step(&n, 4);
                let error = Oklch::new(0.74, seeds.error.c * 0.85, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let warning = Oklch::new(0.76, seeds.warning.c * 1.05, seeds.warning.h_deg + 1.0).to_rgba8_gamut_mapped();
                let stale = Oklch::new(0.78, seeds.stale.c * 1.15, seeds.stale.h_deg).to_rgba8_gamut_mapped();
                let link_green = Oklch::new(0.76, 0.100, seeds.provenance_green_hue_deg).to_rgba8_gamut_mapped();
                let error_bg = Oklch::new(0.26, 0.036, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let error_pressed_bg = Oklch::new(0.31, 0.044, seeds.error.h_deg).to_rgba8_gamut_mapped();
                let warning_bg = Oklch::new(0.26, 0.032, seeds.warning.h_deg).to_rgba8_gamut_mapped();
                let stale_bg = Oklch::new(0.26, 0.028, seeds.stale.h_deg).to_rgba8_gamut_mapped();
                let provenance_bg = Oklch::new(0.26, 0.030, seeds.provenance_green_hue_deg).to_rgba8_gamut_mapped();
                let role_cat_bg = Oklch::new(0.26, 0.028, seeds.role_cat_hue_deg).to_rgba8_gamut_mapped();

                Self {
                    mode,
                    surface_backdrop,
                    surface_card,
                    card_edge,
                    app_bar,
                    panel_bg,
                    surface_recessed,
                    surface_bg,
                    sheet_gutter_bg: panel_bg,
                    workspace_header_bg: surface_backdrop,
                    canvas_mat: surface_backdrop,
                    header_bg,
                    border,
                    divider: step(&n, 4),
                    pane_divider: step(&n, 4),
                    hover_bg,
                    hover_border: accent,
                    active_bg,
                    pressed_bg,
                    selection_unemphasized_bg,
                    focus_ring: accent,
                    input_bg: app_bar,
                    input_border: border,
                    button_bg: header_bg,
                    button_border: step(&n, 9),
                    text_primary: step(&n, 15),
                    text_strong: step(&n, 16),
                    text_muted: step(&n, 14),
                    text_disabled: step(&n, 9),
                    icon: step(&n, 14),
                    accent,
                    accent_strong,
                    accent_hover,
                    accent_pressed,
                    on_accent: Rgba8::WHITE,
                    paper_white: Rgba8::WHITE,
                    scrim: step(&n, 0).with_alpha(148),
                    error,
                    warning,
                    stale,
                    error_bg,
                    error_pressed_bg,
                    warning_bg,
                    stale_bg,
                    provenance_bg,
                    role_cat_bg,
                    role_num: step(&n, 16),
                    role_cat: Oklch::new(0.76, 0.108, seeds.role_cat_hue_deg).to_rgba8_gamut_mapped(),
                    role_lbl: step(&n, 12),
                    role_fx: link_green,
                    link_blue: accent,
                    text_link: accent,
                    link_green,
                    link_red: error,
                    excluded_cell_text: step(&n, 13),
                    graph_thumb_primary: Oklch::new(0.76, 0.115, 215.0).to_rgba8_gamut_mapped(),
                    graph_thumb_secondary: Oklch::new(0.75, 0.145, 48.0).to_rgba8_gamut_mapped(),
                    graph_thumb_muted: step(&n, 10),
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
                let panel_bg = step(&n, 0);
                let surface_recessed = step(&n, 1);
                let surface_bg = lerp_oklab(step(&n, 1), step(&n, 2), 0.35);
                let border = step(&n, 14);
                // Flexoki 300 accent/status hues lifted for WCAG AAA (>= 7:1) on pure black/near-black.
                let accent = Oklch::new(0.84, ac * 0.72, ah - 15.0).to_rgba8_gamut_mapped();
                let accent_strong = Oklch::new(0.42, ac, ah).to_rgba8_gamut_mapped();
                let accent_hover = Oklch::new(0.36, ac, ah).to_rgba8_gamut_mapped();
                let accent_pressed = Oklch::new(0.31, ac, ah).to_rgba8_gamut_mapped();
                let hover_tint = Oklch::new(0.38, ac * 0.65, ah).to_rgba8_gamut_mapped();
                let active_tint = Oklch::new(0.42, ac * 0.75, ah).to_rgba8_gamut_mapped();
                let hover_bg = lerp_oklab(step(&n, 5), hover_tint, 0.40);
                let active_bg = lerp_oklab(step(&n, 6), active_tint, 0.50);
                // Pressed continues the hover step lighter (hover on n[5] -> pressed on n[6]), V7.2.
                let pressed_bg = lerp_oklab(step(&n, 6), hover_tint, 0.40);
                let selection_unemphasized_bg = step(&n, 4);
                let error = Oklch::new(0.82, seeds.error.c * 0.80, seeds.error.h_deg + 2.0).to_rgba8_gamut_mapped();
                let warning = Oklch::new(0.84, seeds.warning.c * 0.95, seeds.warning.h_deg + 2.0).to_rgba8_gamut_mapped();
                let stale = Oklch::new(0.86, seeds.stale.c * 1.15, seeds.stale.h_deg + 3.0).to_rgba8_gamut_mapped();
                let link_green = Oklch::new(0.84, 0.100, seeds.provenance_green_hue_deg - 6.0).to_rgba8_gamut_mapped();
                // HighContrast badges are outline-based on `surface_bg` for maximum legibility (V2.10).
                let error_bg = surface_bg;
                // Destructive press keeps its `error` outline and steps off both rest (`button_bg` n[3]) and hover.
                let error_pressed_bg = step(&n, 4);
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
                    sheet_gutter_bg: panel_bg,
                    workspace_header_bg: panel_bg,
                    canvas_mat: panel_bg,
                    header_bg: step(&n, 3),
                    border,
                    divider: step(&n, 12),
                    pane_divider: step(&n, 12),
                    hover_bg,
                    hover_border: accent,
                    active_bg,
                    pressed_bg,
                    selection_unemphasized_bg,
                    focus_ring: accent,
                    input_bg: panel_bg,
                    input_border: border,
                    button_bg: step(&n, 3),
                    button_border: border,
                    text_primary: Rgba8::WHITE,
                    text_strong: Rgba8::WHITE,
                    text_muted: step(&n, 15),
                    text_disabled: step(&n, 13),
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
                    role_cat: Oklch::new(0.84, 0.095, seeds.role_cat_hue_deg).to_rgba8_gamut_mapped(),
                    role_lbl: step(&n, 14),
                    role_fx: link_green,
                    link_blue: accent,
                    text_link: accent,
                    link_green,
                    link_red: error,
                    excluded_cell_text: step(&n, 15),
                    graph_thumb_primary: Oklch::new(0.86, 0.115, 212.0).to_rgba8_gamut_mapped(),
                    graph_thumb_secondary: Oklch::new(0.84, 0.140, 52.0).to_rgba8_gamut_mapped(),
                    graph_thumb_muted: step(&n, 13),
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

#[cfg(test)]
mod tests {
    use curvebook_palette::Rgba8;

    use super::{
        ThemeSeeds, UiThemeMode, UiThemeSpec, WCAG_AA_TEXT_MIN_RATIO, WCAG_AA_UI_MIN_RATIO, WCAG_AAA_TEXT_MIN_RATIO, font_diagnostics, install_fonts,
        wcag_contrast_ratio,
    };

    fn circular_hue_distance_deg(a: f64, b: f64) -> f64 {
        let delta = (a - b).rem_euclid(360.0);
        delta.min(360.0 - delta)
    }

    #[test]
    fn semantic_status_and_role_cat_hues_stay_perceptually_separated() {
        let seeds = ThemeSeeds::CANONICAL;
        assert!(
            circular_hue_distance_deg(seeds.error.h_deg, seeds.warning.h_deg) >= 30.0,
            "ThemeSeeds::CANONICAL error/warning hue gap must be >= 30.0° (got {:.1}°)",
            circular_hue_distance_deg(seeds.error.h_deg, seeds.warning.h_deg)
        );
        assert!(
            circular_hue_distance_deg(seeds.role_cat_hue_deg, seeds.warning.h_deg) >= 30.0,
            "ThemeSeeds::CANONICAL role_cat must not reuse warning hue (gap {:.1}°)",
            circular_hue_distance_deg(seeds.role_cat_hue_deg, seeds.warning.h_deg)
        );

        for mode in UiThemeMode::ALL {
            let p = super::DerivedUiPalette::for_mode(mode);
            let err = p.error.to_oklch();
            let warn = p.warning.to_oklch();
            let stale = p.stale.to_oklch();
            let acc = p.accent.to_oklch();
            let role_cat = p.role_cat.to_oklch();

            let err_warn_gap = circular_hue_distance_deg(err.h_deg, warn.h_deg);
            assert!(
                err_warn_gap >= 30.0,
                "{mode:?} error ({:.1}°) and warning ({:.1}°) OKLCH hue gap {err_warn_gap:.1}° < 30.0° (V2.2, V2.5)",
                err.h_deg,
                warn.h_deg
            );
            let warn_stale_gap = circular_hue_distance_deg(warn.h_deg, stale.h_deg);
            assert!(
                warn_stale_gap >= 20.0,
                "{mode:?} warning ({:.1}°) and stale ({:.1}°) OKLCH hue gap {warn_stale_gap:.1}° < 20.0°",
                warn.h_deg,
                stale.h_deg
            );

            let role_cat_is_neutral = role_cat.c <= 0.015;
            let role_cat_warn_gap = circular_hue_distance_deg(role_cat.h_deg, warn.h_deg);
            let role_cat_err_gap = circular_hue_distance_deg(role_cat.h_deg, err.h_deg);
            let role_cat_acc_gap = circular_hue_distance_deg(role_cat.h_deg, acc.h_deg);
            assert!(
                role_cat_is_neutral || (role_cat_warn_gap >= 30.0 && role_cat_err_gap >= 30.0 && role_cat_acc_gap >= 30.0),
                "{mode:?} role_cat ({:.1}°, c={:.3}) must be low-chroma neutral (<= 0.015) or >= 30.0° from warning ({role_cat_warn_gap:.1}°), error ({role_cat_err_gap:.1}°), and accent ({role_cat_acc_gap:.1}°)",
                role_cat.h_deg,
                role_cat.c
            );

            let min_text = if matches!(mode, UiThemeMode::HighContrast) { WCAG_AAA_TEXT_MIN_RATIO } else { WCAG_AA_TEXT_MIN_RATIO };
            for (label, fg, bg, min_ratio) in [
                ("warning on warning_bg", p.warning, p.warning_bg, min_text),
                ("text_primary on warning_bg", p.text_primary, p.warning_bg, min_text),
                ("warning on surface_bg", p.warning, p.surface_bg, min_text),
                ("warning on panel_bg", p.warning, p.panel_bg, min_text),
                ("role_cat on role_cat_bg", p.role_cat, p.role_cat_bg, min_text),
                ("text_primary on role_cat_bg", p.text_primary, p.role_cat_bg, min_text),
                ("role_cat on surface_bg", p.role_cat, p.surface_bg, WCAG_AA_UI_MIN_RATIO.max(min_text)),
                ("role_cat on panel_bg", p.role_cat, p.panel_bg, min_text),
            ] {
                let ratio = wcag_contrast_ratio(fg, bg);
                assert!(ratio >= min_ratio, "{mode:?} {label}: contrast {ratio:.2}:1 < {min_ratio:.1}:1");
            }
        }
    }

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
                p.sheet_gutter_bg,
                p.workspace_header_bg,
                p.canvas_mat,
                p.app_bar,
                p.header_bg,
                p.divider,
                p.pane_divider,
                p.border,
                p.selection_unemphasized_bg,
                p.excluded_cell_text,
                p.role_num,
            ] {
                assert!(neutral.to_oklch().c <= 0.004, "{mode:?} neutral {neutral:?} exceeded V3.5 0.004 chroma cap ({:.5})", neutral.to_oklch().c);
            }
            assert_eq!(p.panel_bg, p.surface_backdrop);
            assert_eq!(p.surface_bg, p.surface_card);
            assert_eq!(p.paper_white, Rgba8::WHITE, "{mode:?} paper_white must remain pure white");
            if matches!(mode, UiThemeMode::Light) {
                assert_ne!(p.canvas_mat, p.surface_backdrop, "Light canvas_mat must be decoupled from surface_backdrop");
            } else {
                assert_eq!(p.canvas_mat, p.surface_backdrop, "{mode:?} canvas_mat must preserve surface_backdrop fallback");
                assert_eq!(p.sheet_gutter_bg, p.panel_bg, "{mode:?} sheet_gutter_bg must preserve panel_bg fallback");
                assert_eq!(p.workspace_header_bg, p.surface_backdrop, "{mode:?} workspace_header_bg must preserve surface_backdrop fallback");
                assert_eq!(p.pane_divider, p.divider, "{mode:?} pane_divider must preserve divider fallback");
            }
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
        let light_pane_divider_l = light.pane_divider.to_oklab().l;
        let light_recessed_l = light.surface_recessed.to_oklab().l;
        let light_backdrop_l = light.surface_backdrop.to_oklab().l;
        let light_card_l = light.surface_card.to_oklab().l;
        let light_paper_l = light.paper_white.to_oklab().l;
        let light_gutter_l = light.sheet_gutter_bg.to_oklab().l;
        let light_ws_header_l = light.workspace_header_bg.to_oklab().l;
        let light_canvas_mat_l = light.canvas_mat.to_oklab().l;
        assert!((light_backdrop_l - 0.965).abs() <= 0.008, "Light Mode surface_backdrop must sit near OKLab L = 0.965 (got {light_backdrop_l:.4})");
        assert_eq!(light.surface_card, Rgba8::WHITE, "Light Mode cards must be white");
        assert_eq!(light.paper_white, light.surface_card, "Light Mode paper_white must equal surface_card");
        assert!(
            light_paper_l == light_card_l
                && light_card_l > light_gutter_l
                && light_gutter_l > light_backdrop_l
                && light_backdrop_l > light_ws_header_l
                && light_ws_header_l > light_canvas_mat_l
                && light_canvas_mat_l > light_divider_l
                && light_divider_l > light_pane_divider_l,
            "Light Mode tonal depth ordering failed: paper={light_paper_l:.4}, card={light_card_l:.4}, gutter={light_gutter_l:.4}, backdrop={light_backdrop_l:.4}, ws_header={light_ws_header_l:.4}, canvas_mat={light_canvas_mat_l:.4}, divider={light_divider_l:.4}, pane_divider={light_pane_divider_l:.4}"
        );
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
}
