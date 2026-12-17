//! Canonical WCAG 2.2 AA/AAA seed-derived theme, semantic status, scientific palette,
//! and typography tokens for `egui_shell` (`docs/design-language.md` §2–§6).

use curvebook_math::SafeClamp;
use curvebook_palette::{
    CIVIDIS_STOPS, DIVERGING_BLUE_RED_STOPS, OKABE_ITO, OKABE_ITO_BLACK, OKABE_ITO_BLUE, OKABE_ITO_BLUISH_GREEN, OKABE_ITO_ORANGE,
    OKABE_ITO_REDDISH_PURPLE, OKABE_ITO_SKY_BLUE, OKABE_ITO_VERMILION, OKABE_ITO_YELLOW, Rgba8, VIRIDIS_STOPS,
};
use egui::{Color32, CornerRadius, FontId, Stroke, TextStyle, Visuals};

use super::layout::LayoutMetrics;
use crate::i18n;
use crate::theme::{DerivedUiPalette, UiThemeMode, UiThemeSpec};

/// Convert [`Rgba8`] into a premultiplied [`egui::Color32`].
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn rgba8_to_color32(color: Rgba8) -> Color32 {
    if color.a == 255 {
        Color32::from_rgb(color.r, color.g, color.b) // design-token-exempt: canonical Rgba8 -> Color32 bridge
    } else if color.a == 0 {
        Color32::TRANSPARENT
    } else {
        let a = color.a as u16;
        let r = ((color.r as u16 * a + 127) / 255) as u8;
        let g = ((color.g as u16 * a + 127) / 255) as u8;
        let b = ((color.b as u16 * a + 127) / 255) as u8;
        Color32::from_rgba_premultiplied(r, g, b, color.a) // design-token-exempt: canonical Rgba8 -> Color32 bridge
    }
}

/// Convert an unpremultiplied/opaque [`egui::Color32`] to [`Rgba8`].
#[must_use]
pub const fn color32_to_rgba8(color: Color32) -> Rgba8 {
    Rgba8::rgba(color.r(), color.g(), color.b(), color.a()) // design-token-exempt: canonical Color32 -> Rgba8 bridge
}

/// Canonical 8-color Okabe-Ito categorical series palette (`docs/design-language.md` V10.1).
pub const OKABE_ITO_SERIES_PALETTE: [Color32; 8] = [
    rgba8_to_color32(OKABE_ITO_BLACK),
    rgba8_to_color32(OKABE_ITO_ORANGE),
    rgba8_to_color32(OKABE_ITO_SKY_BLUE),
    rgba8_to_color32(OKABE_ITO_BLUISH_GREEN),
    rgba8_to_color32(OKABE_ITO_YELLOW),
    rgba8_to_color32(OKABE_ITO_BLUE),
    rgba8_to_color32(OKABE_ITO_VERMILION),
    rgba8_to_color32(OKABE_ITO_REDDISH_PURPLE),
];

/// Diverging Blue-White-Vermilion colorblind-safe ramp stops (`-1 -> 0 -> +1`).
pub const BLUE_WHITE_VERMILION_STOPS: [Color32; 3] =
    [rgba8_to_color32(OKABE_ITO_BLUE), rgba8_to_color32(DIVERGING_BLUE_RED_STOPS[8]), rgba8_to_color32(OKABE_ITO_VERMILION)];

/// Scientific categorical and perceptual colormap accessors for `egui` views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScientificPaletteTokens;

impl ScientificPaletteTokens {
    /// Okabe-Ito 8-color series palette (`docs/design-language.md` V10.1).
    #[must_use]
    pub const fn okabe_ito_series() -> [Color32; 8] {
        OKABE_ITO_SERIES_PALETTE
    }

    /// Okabe-Ito swatches in `curvebook-palette` default ordering.
    #[must_use]
    pub fn okabe_ito_palette_order() -> Vec<Color32> {
        OKABE_ITO.iter().copied().map(rgba8_to_color32).collect()
    }

    /// 17-stop Viridis perceptual colormap (`t = 0/16 .. 16/16`).
    #[must_use]
    pub fn viridis_stops() -> [Color32; 17] {
        VIRIDIS_STOPS.map(rgba8_to_color32)
    }

    /// 17-stop Cividis CVD-optimized colormap (`t = 0/16 .. 16/16`).
    #[must_use]
    pub fn cividis_stops() -> [Color32; 17] {
        CIVIDIS_STOPS.map(rgba8_to_color32)
    }

    /// Diverging Blue-White-Vermilion stops (`-1 -> 0 -> +1`).
    #[must_use]
    pub const fn blue_white_vermilion_stops() -> [Color32; 3] {
        BLUE_WHITE_VERMILION_STOPS
    }
}

/// Two-layer elevation shadow pair cast in the same direction (`docs/design-language.md` V3.3).
///
/// Consists of a sharp key shadow defining the card edge (`offset [0, 1]`, `blur 2`) and a
/// softer ambient shadow suggesting distance (`blur 4`, `8`, `16`, or `32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElevationSpec {
    pub key: egui::epaint::Shadow,
    pub ambient: egui::epaint::Shadow,
}

/// Complete WCAG 2.2 AA/AAA seed-derived theme, semantic status, provenance, and geometry tokens for the `egui` shell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub mode: UiThemeMode,
    pub dark: bool,
    pub locale: &'static str,
    pub ui_scale: f32,
    /// Whether the OS reduced-motion preference is active (`docs/design-language.md` V9.2).
    pub reduced_motion: bool,
    pub metrics: LayoutMetrics,
    pub surface_backdrop: Color32,
    pub surface_card: Color32,
    pub card_edge: Color32,
    pub elevation_card: ElevationSpec,
    pub elevation_strip: ElevationSpec,
    pub elevation_float: ElevationSpec,
    pub elevation_modal: ElevationSpec,
    pub app_bar: Color32,
    pub panel_bg: Color32,
    pub surface_recessed: Color32,
    pub surface_bg: Color32,
    pub canvas_mat: Color32,
    pub header_bg: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub hover_bg: Color32,
    pub hover_border: Color32,
    pub active_bg: Color32,
    /// Held-down fill for ghost/secondary controls, one step past `hover_bg` (`V7.2`).
    pub pressed_bg: Color32,
    pub selection_unemphasized_bg: Color32,
    pub focus_ring: Color32,
    pub input_bg: Color32,
    pub input_border: Color32,
    pub button_bg: Color32,
    pub button_border: Color32,
    pub text_primary: Color32,
    pub text_strong: Color32,
    pub text_muted: Color32,
    pub text_disabled: Color32,
    pub icon: Color32,
    pub accent: Color32,
    pub accent_strong: Color32,
    pub accent_hover: Color32,
    /// Held-down primary CTA fill, one step past `accent_hover` (`V7.2`).
    pub accent_pressed: Color32,
    pub on_accent: Color32,
    pub paper_white: Color32,
    pub scrim: Color32,
    pub error: Color32,
    pub warning: Color32,
    pub stale: Color32,
    /// Low-chroma OKLCH tint fills for status/provenance badges in Light/Dark (`surface_bg` + outline in HighContrast).
    pub error_bg: Color32,
    /// Held-down destructive-button fill, one step past `error_bg` (`V7.2`).
    pub error_pressed_bg: Color32,
    pub warning_bg: Color32,
    pub stale_bg: Color32,
    pub provenance_bg: Color32,
    pub role_cat_bg: Color32,
    pub role_num: Color32,
    pub role_cat: Color32,
    pub role_lbl: Color32,
    pub role_fx: Color32,
    /// Structural border/dot color for linked data regions (never rendered as foreground text).
    pub link_blue: Color32,
    /// Clickable text link color (strictly reserved for `ui_kit::link_button`).
    pub text_link: Color32,
    pub link_green: Color32,
    pub link_red: Color32,
    pub excluded_cell_text: Color32,
    pub graph_thumb_primary: Color32,
    pub graph_thumb_secondary: Color32,
    pub graph_thumb_muted: Color32,
    pub icon_ink_neutral: Color32,
    pub icon_ink_blue: Color32,
    pub icon_ink_cyan: Color32,
    pub icon_ink_purple: Color32,
    pub icon_ink_orange: Color32,
    pub icon_ink_red: Color32,
}

impl Default for Tokens {
    fn default() -> Self {
        Self::for_mode(UiThemeMode::Light)
    }
}

impl Tokens {
    /// Construct canonical [`Tokens`] for `mode` at `1.0x` scale and `"en"` locale.
    #[must_use]
    pub fn for_mode(mode: UiThemeMode) -> Self {
        Self::from_theme_spec(&UiThemeSpec::for_mode(mode), "en")
    }

    /// Construct canonical [`Tokens`] from a [`UiThemeSpec`] and normalized BCP-47 `locale`.
    ///
    /// All surface, state, and semantic tokens are derived deterministically in OKLab/OKLCH from
    /// [`ThemeSeeds`](crate::theme::ThemeSeeds) via [`DerivedUiPalette`], honouring any explicit
    /// field overrides carried on `spec`.
    #[must_use]
    pub fn from_theme_spec(spec: &UiThemeSpec, locale: &str) -> Self {
        let dark = !matches!(spec.mode, UiThemeMode::Light);
        let ui_scale = if spec.ui_scale.is_finite() { spec.ui_scale.clamp_or_lo(0.75, 3.0) } else { 1.0 };
        let canonical_locale = i18n::normalize_locale(locale);
        let p = DerivedUiPalette::for_mode(spec.mode);
        // Guard against callers that mutate `spec.mode` directly without rebuilding the
        // mode-derived color fields (which otherwise pairs Light chrome backgrounds with
        // Dark/HighContrast derived tokens, producing white-on-white chrome and black-on-dark
        // dropdown labels). Fall back to the canonical `UiThemeSpec` for `spec.mode` whenever
        // `spec`'s colors belong to a different stock preset or invert `spec.mode`'s polarity.
        let matches_other_stock_mode = UiThemeMode::ALL.into_iter().filter(|&m| m != spec.mode).any(|other_mode| {
            let other = DerivedUiPalette::for_mode(other_mode);
            spec.panel_bg == other.panel_bg && spec.surface_bg == other.surface_bg && spec.text_primary == other.text_primary
        });
        let polarity_ok = if dark {
            spec.panel_bg.relative_luminance() < 0.5 && spec.surface_bg.relative_luminance() < 0.5 && spec.text_primary.relative_luminance() > 0.5
        } else {
            spec.panel_bg.relative_luminance() >= 0.5 && spec.surface_bg.relative_luminance() >= 0.5 && spec.text_primary.relative_luminance() < 0.5
        };
        let normalized_spec;
        let spec = if !matches_other_stock_mode && polarity_ok {
            spec
        } else {
            normalized_spec = UiThemeSpec { ui_scale, paper_white: spec.paper_white, ..UiThemeSpec::for_mode(spec.mode) };
            &normalized_spec
        };
        let border = rgba8_to_color32(spec.border);
        let mk_shadow = |offset_y: i8, blur: u8, alpha: u8| egui::epaint::Shadow {
            offset: [0, offset_y],
            blur,
            spread: 0,
            color: rgba8_to_color32(p.scrim.with_alpha(alpha)),
        };
        let mk_elevation = |amb_y: i8, amb_blur: u8, key_alpha: u8, amb_alpha: u8| ElevationSpec {
            key: mk_shadow(1, 2, key_alpha),
            ambient: mk_shadow(amb_y, amb_blur, amb_alpha),
        };
        // V3.3: key opacity <= 14% (35/255) and ambient opacity <= 10% (25/255) across modes.
        let (elevation_card, elevation_strip, elevation_float, elevation_modal) = if dark {
            (mk_elevation(2, 4, 24, 15), mk_elevation(4, 8, 26, 18), mk_elevation(6, 16, 30, 21), mk_elevation(12, 32, 34, 24))
        } else {
            (mk_elevation(2, 4, 22, 14), mk_elevation(4, 8, 24, 16), mk_elevation(6, 16, 28, 20), mk_elevation(12, 32, 34, 24))
        };

        Self {
            mode: spec.mode,
            dark,
            locale: canonical_locale,
            ui_scale,
            reduced_motion: curvebook_platform::os_reduced_motion(),
            metrics: LayoutMetrics::CANONICAL,
            surface_backdrop: rgba8_to_color32(spec.panel_bg),
            surface_card: rgba8_to_color32(spec.surface_bg),
            card_edge: rgba8_to_color32(p.card_edge),
            elevation_card,
            elevation_strip,
            elevation_float,
            elevation_modal,
            app_bar: rgba8_to_color32(p.app_bar),
            panel_bg: rgba8_to_color32(spec.panel_bg),
            surface_recessed: rgba8_to_color32(p.surface_recessed),
            surface_bg: rgba8_to_color32(spec.surface_bg),
            canvas_mat: rgba8_to_color32(p.canvas_mat),
            header_bg: rgba8_to_color32(p.header_bg),
            border,
            divider: rgba8_to_color32(p.divider),
            hover_bg: rgba8_to_color32(p.hover_bg),
            hover_border: rgba8_to_color32(p.hover_border),
            active_bg: rgba8_to_color32(p.active_bg),
            pressed_bg: rgba8_to_color32(p.pressed_bg),
            selection_unemphasized_bg: rgba8_to_color32(p.selection_unemphasized_bg),
            focus_ring: rgba8_to_color32(p.focus_ring),
            input_bg: rgba8_to_color32(p.input_bg),
            input_border: border,
            button_bg: rgba8_to_color32(p.button_bg),
            button_border: rgba8_to_color32(p.button_border),
            text_primary: rgba8_to_color32(spec.text_primary),
            text_strong: rgba8_to_color32(p.text_strong),
            text_muted: rgba8_to_color32(spec.text_muted),
            text_disabled: rgba8_to_color32(p.text_disabled),
            icon: rgba8_to_color32(p.icon),
            accent: rgba8_to_color32(spec.accent),
            accent_strong: rgba8_to_color32(p.accent_strong),
            accent_hover: rgba8_to_color32(p.accent_hover),
            accent_pressed: rgba8_to_color32(p.accent_pressed),
            on_accent: rgba8_to_color32(p.on_accent),
            paper_white: rgba8_to_color32(spec.paper_white),
            scrim: rgba8_to_color32(p.scrim),
            error: rgba8_to_color32(spec.error),
            warning: rgba8_to_color32(spec.warning),
            stale: rgba8_to_color32(spec.stale),
            error_bg: rgba8_to_color32(p.error_bg),
            error_pressed_bg: rgba8_to_color32(p.error_pressed_bg),
            warning_bg: rgba8_to_color32(p.warning_bg),
            stale_bg: rgba8_to_color32(p.stale_bg),
            provenance_bg: rgba8_to_color32(p.provenance_bg),
            role_cat_bg: rgba8_to_color32(p.role_cat_bg),
            role_num: rgba8_to_color32(p.role_num),
            role_cat: rgba8_to_color32(p.role_cat),
            role_lbl: rgba8_to_color32(p.role_lbl),
            role_fx: rgba8_to_color32(p.role_fx),
            link_blue: rgba8_to_color32(spec.link_blue),
            text_link: rgba8_to_color32(spec.accent),
            link_green: rgba8_to_color32(spec.link_green),
            link_red: rgba8_to_color32(spec.link_red),
            excluded_cell_text: rgba8_to_color32(spec.excluded_cell_text),
            graph_thumb_primary: rgba8_to_color32(p.graph_thumb_primary),
            graph_thumb_secondary: rgba8_to_color32(p.graph_thumb_secondary),
            graph_thumb_muted: rgba8_to_color32(p.graph_thumb_muted),
            icon_ink_neutral: rgba8_to_color32(p.icon_ink_neutral),
            icon_ink_blue: rgba8_to_color32(p.icon_ink_blue),
            icon_ink_cyan: rgba8_to_color32(p.icon_ink_cyan),
            icon_ink_purple: rgba8_to_color32(p.icon_ink_purple),
            icon_ink_orange: rgba8_to_color32(p.icon_ink_orange),
            icon_ink_red: rgba8_to_color32(p.icon_ink_red),
        }
    }

    /// Hover fill for ghost buttons in the captioned toolbar band (`docs/design-language.md` §8).
    ///
    /// The shared `hover_bg` is blended back toward `app_bar` so every full-strength group ink keeps
    /// WCAG 2.2 SC 1.4.11 non-text contrast (`>= 3:1`) on hover; HighContrast keeps the full cue.
    #[must_use]
    pub fn toolbar_hover_bg(&self) -> Color32 {
        let strength = match self.mode {
            UiThemeMode::Light => 0.6,
            UiThemeMode::Dark => 0.25,
            UiThemeMode::HighContrast => 1.0,
        };
        self.app_bar.lerp_to_gamma(self.hover_bg, strength)
    }

    /// Held-down fill for ghost buttons in the captioned toolbar band: the shared `pressed_bg`
    /// blended toward `app_bar` one step past [`Self::toolbar_hover_bg`], keeping every group ink at
    /// `>= 3:1` (SC 1.4.11) and staying distinct from the toggled [`Self::toolbar_active_bg`] (`V7.2`).
    #[must_use]
    pub fn toolbar_pressed_bg(&self) -> Color32 {
        let strength = match self.mode {
            // Little room in Light and Dark: hover already sits near the 3:1 floor for the cyan (Light)
            // and red (Dark) inks, so the band pairs this small step with a 1 pt `border` inset edge.
            UiThemeMode::Light => 0.62,
            UiThemeMode::Dark => 0.26,
            UiThemeMode::HighContrast => 1.0,
        };
        self.app_bar.lerp_to_gamma(self.pressed_bg, strength)
    }

    /// Toggled fill for ghost buttons in the captioned toolbar band; the glyph itself stays
    /// unchanged (`docs/design-language.md` V8.7), so this fill must keep every ink at `>= 3:1`.
    #[must_use]
    pub fn toolbar_active_bg(&self) -> Color32 {
        let strength = match self.mode {
            UiThemeMode::Light | UiThemeMode::HighContrast => 1.0,
            UiThemeMode::Dark => 0.3,
        };
        self.app_bar.lerp_to_gamma(self.active_bg, strength)
    }

    /// Muted placeholder / hint text color for empty editable inputs (`TextEdit::hint_text`).
    ///
    /// Clears WCAG AA (`>= 4.5:1`) on `input_bg` / `surface_card` while staying visibly softer
    /// than active `text_primary` so placeholder prompts never look like typed input.
    #[must_use]
    pub fn placeholder_text_color(&self) -> Color32 {
        match self.mode {
            UiThemeMode::Light => self.text_muted.lerp_to_gamma(self.text_disabled, 0.62),
            UiThemeMode::Dark => self.text_muted.lerp_to_gamma(self.text_disabled, 0.45),
            UiThemeMode::HighContrast => self.text_muted,
        }
    }

    /// Subtle visible border stroke for disabled checkboxes and radio indicators (`>= 2.0:1` on
    /// `input_bg`/`surface_recessed` in Light and Dark, `>= 3.0:1` in HighContrast) so disabled
    /// controls never disappear against white cards while remaining visibly softer than enabled
    /// `input_border`.
    #[must_use]
    pub fn disabled_control_border(&self) -> Color32 {
        match self.mode {
            UiThemeMode::Light => self.divider.lerp_to_gamma(self.input_border, 0.60),
            UiThemeMode::Dark => self.divider.lerp_to_gamma(self.input_border, 0.50),
            UiThemeMode::HighContrast => self.text_disabled,
        }
    }

    /// Retrieve active [`Tokens`] cached in `ctx`, defaulting to [`UiThemeMode::Light`].
    #[must_use]
    pub fn get(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp::<Self>(egui::Id::NULL)).unwrap_or_default()
    }

    /// Whether glyph hinting should be enabled on the given host platform (`V5.8`).
    ///
    /// Off on macOS (to match CoreText rendering), on on Windows and Linux.
    #[must_use]
    pub const fn platform_font_hinting_for(is_macos: bool) -> bool {
        !is_macos
    }

    /// Build [`egui::Visuals`] for the given platform (`is_macos`) aligned with these WCAG 2.2 AA/AAA
    /// theme, stroke, and text-hinting tokens (`V5.8`).
    #[must_use]
    pub fn to_visuals_for_platform(&self, is_macos: bool) -> Visuals {
        let mut visuals = if self.dark { Visuals::dark() } else { Visuals::light() };
        visuals.text_options.font_hinting = Self::platform_font_hinting_for(is_macos);
        let thin = self.metrics.stroke_thin_pt;
        let focus = self.metrics.stroke_focus_pt;
        let high_contrast = matches!(self.mode, UiThemeMode::HighContrast);
        visuals.dark_mode = self.dark;
        visuals.override_text_color = Some(self.text_primary);
        visuals.weak_text_color = Some(self.placeholder_text_color());
        visuals.panel_fill = self.surface_backdrop;
        visuals.window_fill = self.surface_card;
        visuals.extreme_bg_color = self.input_bg;
        visuals.faint_bg_color = self.header_bg;
        visuals.window_stroke = Stroke::new(thin, if high_contrast || matches!(self.mode, UiThemeMode::Dark) { self.border } else { self.card_edge });
        visuals.window_corner_radius = CornerRadius::same(self.metrics.radius_lg);
        visuals.popup_shadow = self.elevation_float.ambient;
        visuals.selection.bg_fill = self.active_bg;
        visuals.selection.stroke = Stroke::new(focus, self.focus_ring);
        let md_radius = CornerRadius::same(self.metrics.radius_md);
        visuals.widgets.noninteractive.corner_radius = md_radius;
        visuals.widgets.noninteractive.bg_fill = self.surface_backdrop;
        visuals.widgets.noninteractive.weak_bg_fill = self.surface_backdrop;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(thin, if high_contrast { self.border } else { self.divider });
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(thin, self.text_primary);
        visuals.widgets.inactive.corner_radius = md_radius;
        // V3.6 / V6.3: in `Light` and `Dark`, inactive widgets carry no resting fill or border;
        // editable inputs explicitly opt into `input_border` via `ui_kit::input_border_scope`.
        // `HighContrast` preserves every structural boundary (V2.10).
        visuals.widgets.inactive.bg_fill = if high_contrast { self.button_bg } else { Color32::TRANSPARENT };
        visuals.widgets.inactive.weak_bg_fill = if high_contrast { self.button_bg } else { Color32::TRANSPARENT };
        visuals.widgets.inactive.bg_stroke = if high_contrast { Stroke::new(thin, self.button_border) } else { Stroke::NONE };
        visuals.widgets.inactive.fg_stroke = Stroke::new(thin, self.text_primary);
        visuals.widgets.hovered.corner_radius = md_radius;
        visuals.widgets.hovered.bg_fill = self.hover_bg;
        visuals.widgets.hovered.weak_bg_fill = self.hover_bg;
        visuals.widgets.hovered.bg_stroke = if high_contrast { Stroke::new(thin, self.hover_border) } else { Stroke::NONE };
        visuals.widgets.hovered.fg_stroke = Stroke::new(thin, self.text_strong);
        visuals.widgets.active.corner_radius = md_radius;
        visuals.widgets.active.bg_fill = self.pressed_bg;
        visuals.widgets.active.weak_bg_fill = self.pressed_bg;
        visuals.widgets.active.bg_stroke = if high_contrast { Stroke::new(thin, self.accent) } else { Stroke::NONE };
        visuals.widgets.active.fg_stroke = Stroke::new(thin, self.text_strong);
        visuals.widgets.open.corner_radius = md_radius;
        visuals.widgets.open.bg_fill = self.hover_bg;
        visuals.widgets.open.weak_bg_fill = self.hover_bg;
        visuals.widgets.open.bg_stroke = if high_contrast { Stroke::new(thin, self.border) } else { Stroke::NONE };
        visuals.widgets.open.fg_stroke = Stroke::new(thin, self.text_strong);
        // Solid, high-contrast caret: avoids waking the GPU/CPU at 2 Hz forever when dialogs
        // auto-focus a search box or an inline grid editor stays open idle.
        visuals.text_cursor.blink = false;
        visuals
    }

    /// Build [`egui::Visuals`] aligned with these WCAG 2.2 AA/AAA theme and stroke tokens.
    #[must_use]
    pub fn to_visuals(&self) -> Visuals {
        self.to_visuals_for_platform(cfg!(target_os = "macos"))
    }

    /// Override the reduced-motion flag (primarily for tests and explicit host overrides, `V9.2`).
    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    /// Effective transition duration in seconds (`0.0` when reduced motion is active, otherwise `metrics.max_motion_sec`).
    #[must_use]
    pub const fn effective_motion_sec(&self) -> f32 {
        if self.reduced_motion { 0.0 } else { self.metrics.max_motion_sec }
    }

    /// Cap programmatic scroll animation (scroll-to-cell, scroll-to-selection, find jumps) at
    /// `metrics.max_motion_sec` (`V9.1`), or scroll instantly under OS reduced motion (`V9.2`).
    ///
    /// egui's default runs `0.1–0.3 s`. Capping keeps an existing `ScrollAnimation::none()` (set by
    /// headless harnesses) unchanged, so re-applying the style each frame is idempotent.
    #[must_use]
    pub fn capped_scroll_animation(&self, current: egui::style::ScrollAnimation) -> egui::style::ScrollAnimation {
        if self.reduced_motion {
            return egui::style::ScrollAnimation::none();
        }
        let cap = self.metrics.max_motion_sec;
        egui::style::ScrollAnimation::new(current.points_per_second, egui::Rangef::new(current.duration.min.min(cap), current.duration.max.min(cap)))
    }

    /// Platform-native slim muted scrollbar specification (`V4.9`, `DPD2`, `R10.65` #5.1–#5.2).
    ///
    /// Uses `floating = true` and `foreground_color = false` so `super::ui_kit::apply_muted_scroll_visuals`
    /// drives the neutral muted handle progression (`border` at rest -> `text_muted` on hover ->
    /// `text_primary` while dragging) while preserving `V3.6` transparent `inactive.bg_fill` on
    /// inner widgets. Resting bars stay slim (`5–6 pt` via `floating_width`) and expand into a
    /// `9 pt` hover grab target (`metrics.scroll_bar_hover_thickness` via `bar_width`), reserving
    /// a non-overlapping gutter via `floating_allocated_width`. On macOS, dormant overlay bars
    /// fade to `0.0` while `scroll.fade` provides a subtle edge overflow cue; on Windows and
    /// Linux, dormant thumbs remain softly visible (`0.55` in Light/Dark, `0.85` in HighContrast).
    #[must_use]
    pub fn platform_scroll_style_for(&self, is_macos: bool) -> egui::style::ScrollStyle {
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.floating = true;
        scroll.bar_width = self.metrics.scroll_bar_hover_thickness;
        scroll.floating_width = if is_macos { (self.metrics.scroll_bar_thickness - 1.0).max(5.0) } else { self.metrics.scroll_bar_thickness };
        scroll.bar_inner_margin = 2.0;
        scroll.bar_outer_margin = 2.0;
        // Allocate the full hover gutter width so scrollbars never overlap adjacent controls.
        scroll.floating_allocated_width = scroll.bar_width + scroll.bar_inner_margin + scroll.bar_outer_margin;
        scroll.foreground_color = false;
        if matches!(self.mode, UiThemeMode::HighContrast) {
            scroll.dormant_handle_opacity = if is_macos { 0.0 } else { 0.85 };
            scroll.active_handle_opacity = 0.95;
            scroll.interact_handle_opacity = 1.0;
            scroll.dormant_background_opacity = if is_macos { 0.0 } else { 0.25 };
            scroll.active_background_opacity = 0.45;
            scroll.interact_background_opacity = 0.65;
            scroll.fade = egui::style::ScrollFadeStyle { strength: 0.0, size: 0.0 };
        } else {
            scroll.dormant_handle_opacity = if is_macos { 0.0 } else { 0.55 };
            scroll.active_handle_opacity = 0.78;
            scroll.interact_handle_opacity = 1.0;
            scroll.dormant_background_opacity = 0.0;
            scroll.active_background_opacity = 0.12;
            scroll.interact_background_opacity = 0.24;
            scroll.fade = if is_macos {
                egui::style::ScrollFadeStyle { strength: 0.45, size: 16.0 }
            } else {
                egui::style::ScrollFadeStyle { strength: 0.25, size: 12.0 }
            };
        }
        scroll
    }

    /// Platform-native thin scrollbar specification for the current target OS (`V4.9`).
    #[must_use]
    pub fn platform_scroll_style(&self) -> egui::style::ScrollStyle {
        self.platform_scroll_style_for(cfg!(target_os = "macos"))
    }

    /// Resolve a scrollbar style compatible with `visuals` (`V4.9`, `V3.6`).
    ///
    /// When `foreground_color == false`, `egui::ScrollArea` paints resting handles using
    /// `visuals.widgets.inactive.bg_fill`. Under `V3.6` (`Light`/`Dark`) that fill is
    /// `Color32::TRANSPARENT`, and under `HighContrast` it is `button_bg` (near-black on black),
    /// so any `ScrollArea` not wrapped in `apply_muted_scroll_visuals` would otherwise paint an
    /// invisible or near-invisible dormant thumb. Falling back to `foreground_color = true` with
    /// muted opacities keeps unwrapped scroll areas clearly visible at rest while preserving
    /// `bar_width`, `floating_width`, gutter allocation, and `fade`.
    #[must_use]
    pub(in crate::egui_shell) fn scroll_style_for_visuals(&self, visuals: &egui::Visuals, is_macos: bool) -> egui::style::ScrollStyle {
        let mut scroll = self.platform_scroll_style_for(is_macos);
        let uses_resting_widget_bg = visuals.widgets.inactive.bg_fill == Color32::TRANSPARENT || visuals.widgets.inactive.bg_fill == self.button_bg;
        if uses_resting_widget_bg {
            scroll.foreground_color = true;
            if matches!(self.mode, UiThemeMode::HighContrast) {
                scroll.dormant_handle_opacity = if is_macos { 0.0 } else { 0.72 };
                scroll.active_handle_opacity = 0.88;
                scroll.interact_handle_opacity = 1.0;
            } else {
                scroll.dormant_handle_opacity = if is_macos { 0.0 } else { 0.25 };
                scroll.active_handle_opacity = 0.42;
                scroll.interact_handle_opacity = 0.62;
            }
        }
        scroll
    }

    /// Apply theme visuals, canonical typography sizes, motion cap (`<= 150 ms`, or `0.0` under OS reduced motion `V9.2`), and platform scrollbar metrics (`V4.9`) to `style`.
    pub fn configure_style(&self, style: &mut egui::Style) {
        style.visuals = self.to_visuals();
        style.text_styles.insert(TextStyle::Body, FontId::proportional(self.metrics.font_ui_body_pt));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(self.metrics.font_ui_body_pt));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(self.metrics.font_ui_small_pt));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(self.metrics.font_grid_numeral_pt));
        style.text_styles.insert(TextStyle::Heading, FontId::proportional(self.metrics.font_ui_title_pt));
        style.animation_time = if self.reduced_motion { 0.0 } else { style.animation_time.min(self.metrics.max_motion_sec) };
        style.scroll_animation = self.capped_scroll_animation(style.scroll_animation);

        style.spacing.scroll = self.scroll_style_for_visuals(&style.visuals, cfg!(target_os = "macos"));
        style.spacing.interact_size.y = self.metrics.min_hit_target_pt;
        style.spacing.tooltip_width = 280.0;
        // Tooltip rhythm (`interface-design.md` I8.5): the first tooltip waits until the pointer rests for
        // `tooltip_delay`; once one is showing, moving to a neighbour (for example along the toolbar,
        // across the gap between groups) shows the next one at once for `tooltip_grace_time`. Pinned
        // here so an egui upgrade cannot silently change it.
        style.interaction.tooltip_delay = 0.28;
        style.interaction.tooltip_grace_time = 0.3;
        style.interaction.show_tooltips_only_when_still = true;
    }

    /// Synchronize the currently executing [`egui::Ui`] style immediately (including pass-0 frames).
    pub fn apply_to_ui(&self, ui: &mut egui::Ui) {
        self.configure_style(ui.style_mut());
    }

    /// Install these tokens, visuals, canonical typography sizes, and non-overlapping scrollbar
    /// gutter once per frame on `ctx` without changing `zoom_factor`.
    ///
    /// Skips redundant `all_styles_mut` / `to_visuals` rebuilds when the identical token set was
    /// already applied to `ctx`.
    pub fn apply_theme_to_ctx(&self, ctx: &egui::Context) {
        let applied_key_id = egui::Id::unique("curvebook.tokens.applied_theme");
        if ctx.data(|d| d.get_temp::<Self>(applied_key_id)) == Some(*self) {
            return;
        }
        super::memory_gc::EguiMemoryGc::ensure_registered(ctx);
        let egui_theme = if self.dark { egui::Theme::Dark } else { egui::Theme::Light };
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::NULL, *self);
            d.insert_temp(applied_key_id, *self);
        });
        ctx.set_theme(egui_theme);
        ctx.all_styles_mut(|style| {
            self.configure_style(style);
        });
    }

    /// Install these tokens, visuals, canonical typography sizes, non-overlapping scrollbar gutter,
    /// and `ui_scale` once per frame on `ctx`.
    pub fn apply_to_ctx(&self, ctx: &egui::Context) {
        self.apply_theme_to_ctx(ctx);
        let target_zoom = self.ui_scale.clamp_or_lo(0.75, 3.0);
        if (ctx.zoom_factor() - target_zoom).abs() > f32::EPSILON {
            ctx.set_zoom_factor(target_zoom);
        }
    }

    /// Synchronize both `ctx` and the currently executing [`egui::Ui`] style, skipping redundant
    /// `all_styles_mut` / `to_visuals` rebuilds when these tokens are already active on `ctx`.
    pub fn apply_to_ctx_and_ui(&self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let applied_key_id = egui::Id::unique("curvebook.tokens.applied_theme");
        let changed = ctx.data(|d| d.get_temp::<Self>(applied_key_id)) != Some(*self);
        if changed {
            self.apply_theme_to_ctx(ctx);
            self.apply_to_ui(ui);
        } else if ui.style().visuals.dark_mode != self.dark {
            self.apply_to_ui(ui);
        }
        let target_zoom = self.ui_scale.clamp_or_lo(0.75, 3.0);
        if (ctx.zoom_factor() - target_zoom).abs() > f32::EPSILON {
            ctx.set_zoom_factor(target_zoom);
        }
    }

    /// Foreground color for accent-emphasized text/glyphs painted on [`Self::active_bg`].
    ///
    /// In light mode this uses [`Self::accent_strong`]; in dark and high-contrast modes
    /// [`Self::accent_strong`] is reserved strictly for solid CTA fills behind [`Self::on_accent`],
    /// so selected surfaces use [`Self::text_strong`] to guarantee WCAG 2.2 AA contrast.
    #[must_use]
    pub const fn selected_accent_text(&self) -> Color32 {
        if self.dark { self.text_strong } else { self.accent_strong }
    }

    /// Return detailed WCAG 2.2 contrast violations across all text-on-background and non-text UI
    /// boundary pairs (`text_disabled` is exempt per WCAG 2.2 SC 1.4.3).
    #[must_use]
    pub fn contrast_violations(&self) -> Vec<String> {
        let mut violations = Vec::new();
        let text_pairs = [
            ("text_primary on surface_bg", self.text_primary, self.surface_bg),
            ("text_primary on surface_recessed", self.text_primary, self.surface_recessed),
            ("text_primary on panel_bg", self.text_primary, self.panel_bg),
            ("text_primary on app_bar", self.text_primary, self.app_bar),
            ("text_primary on header_bg", self.text_primary, self.header_bg),
            ("text_primary on input_bg", self.text_primary, self.input_bg),
            ("text_primary on button_bg", self.text_primary, self.button_bg),
            ("text_primary on hover_bg", self.text_primary, self.hover_bg),
            ("text_primary on active_bg", self.text_primary, self.active_bg),
            ("text_primary on pressed_bg", self.text_primary, self.pressed_bg),
            ("text_primary on selection_unemphasized_bg", self.text_primary, self.selection_unemphasized_bg),
            ("text_strong on surface_bg", self.text_strong, self.surface_bg),
            ("text_strong on surface_recessed", self.text_strong, self.surface_recessed),
            ("text_strong on panel_bg", self.text_strong, self.panel_bg),
            ("text_strong on hover_bg", self.text_strong, self.hover_bg),
            ("text_strong on active_bg", self.text_strong, self.active_bg),
            ("text_strong on pressed_bg", self.text_strong, self.pressed_bg),
            ("text_strong on selection_unemphasized_bg", self.text_strong, self.selection_unemphasized_bg),
            ("selected_accent_text on active_bg", self.selected_accent_text(), self.active_bg),
            ("text_muted on surface_bg", self.text_muted, self.surface_bg),
            ("text_muted on surface_recessed", self.text_muted, self.surface_recessed),
            ("text_muted on panel_bg", self.text_muted, self.panel_bg),
            ("text_muted on app_bar", self.text_muted, self.app_bar),
            ("text_muted on header_bg", self.text_muted, self.header_bg),
            ("text_muted on input_bg", self.text_muted, self.input_bg),
            ("text_muted on button_bg", self.text_muted, self.button_bg),
            ("text_muted on hover_bg", self.text_muted, self.hover_bg),
            ("text_muted on active_bg", self.text_muted, self.active_bg),
            ("text_muted on pressed_bg", self.text_muted, self.pressed_bg),
            ("text_muted on selection_unemphasized_bg", self.text_muted, self.selection_unemphasized_bg),
            ("on_accent on accent_strong", self.on_accent, self.accent_strong),
            ("on_accent on accent_hover", self.on_accent, self.accent_hover),
            ("on_accent on accent_pressed", self.on_accent, self.accent_pressed),
            ("accent on surface_bg", self.accent, self.surface_bg),
            ("accent on surface_recessed", self.accent, self.surface_recessed),
            ("accent on panel_bg", self.accent, self.panel_bg),
            ("accent on button_bg", self.accent, self.button_bg),
            ("accent on header_bg", self.accent, self.header_bg),
            ("error on surface_bg", self.error, self.surface_bg),
            ("error on panel_bg", self.error, self.panel_bg),
            ("error on error_bg", self.error, self.error_bg),
            ("error on error_pressed_bg", self.error, self.error_pressed_bg),
            ("text_primary on error_bg", self.text_primary, self.error_bg),
            ("warning on surface_bg", self.warning, self.surface_bg),
            ("warning on panel_bg", self.warning, self.panel_bg),
            ("warning on warning_bg", self.warning, self.warning_bg),
            ("text_primary on warning_bg", self.text_primary, self.warning_bg),
            ("stale on surface_bg", self.stale, self.surface_bg),
            ("stale on panel_bg", self.stale, self.panel_bg),
            ("stale on stale_bg", self.stale, self.stale_bg),
            ("text_primary on stale_bg", self.text_primary, self.stale_bg),
            ("link_green on provenance_bg", self.link_green, self.provenance_bg),
            ("text_primary on provenance_bg", self.text_primary, self.provenance_bg),
            ("role_cat on role_cat_bg", self.role_cat, self.role_cat_bg),
            ("text_primary on role_cat_bg", self.text_primary, self.role_cat_bg),
            ("role_num on surface_recessed", self.role_num, self.surface_recessed),
            ("text_link on surface_bg", self.text_link, self.surface_bg),
            ("text_link on panel_bg", self.text_link, self.panel_bg),
            ("link_blue on surface_bg", self.link_blue, self.surface_bg),
            ("link_green on surface_bg", self.link_green, self.surface_bg),
            ("link_red on surface_bg", self.link_red, self.surface_bg),
            ("excluded_cell_text on surface_bg", self.excluded_cell_text, self.surface_bg),
            ("excluded_cell_text on panel_bg", self.excluded_cell_text, self.panel_bg),
            ("excluded_cell_text on active_bg", self.excluded_cell_text, self.active_bg),
        ];
        let ui_pairs = [
            ("border on surface_bg", self.border, self.surface_bg),
            ("border on panel_bg", self.border, self.panel_bg),
            ("border on surface_recessed", self.border, self.surface_recessed),
            ("input_border on surface_bg", self.input_border, self.surface_bg),
            ("input_border on input_bg", self.input_border, self.input_bg),
            ("input_border on surface_recessed", self.input_border, self.surface_recessed),
            ("focus_ring on surface_bg", self.focus_ring, self.surface_bg),
            ("focus_ring on panel_bg", self.focus_ring, self.panel_bg),
            ("focus_ring on surface_recessed", self.focus_ring, self.surface_recessed),
            ("accent border on active_bg", self.accent, self.active_bg),
            ("accent border on surface_bg", self.accent, self.surface_bg),
            ("accent border on surface_recessed", self.accent, self.surface_recessed),
            ("accent border on panel_bg", self.accent, self.panel_bg),
            ("accent border on header_bg", self.accent, self.header_bg),
            ("on_accent check/thumb on accent_strong", self.on_accent, self.accent_strong),
            ("on_accent check/thumb on accent_hover", self.on_accent, self.accent_hover),
            ("icon on surface_bg", self.icon, self.surface_bg),
            ("icon on panel_bg", self.icon, self.panel_bg),
            ("icon on surface_recessed", self.icon, self.surface_recessed),
            ("role_num on surface_bg", self.role_num, self.surface_bg),
            ("role_cat on surface_bg", self.role_cat, self.surface_bg),
            ("role_lbl on surface_bg", self.role_lbl, self.surface_bg),
            ("role_fx on surface_bg", self.role_fx, self.surface_bg),
        ];
        for (label, fg, bg) in text_pairs {
            let ratio = color32_to_rgba8(fg).contrast_ratio(color32_to_rgba8(bg));
            if ratio < 4.5 {
                violations.push(format!("{:?} {label}: contrast {ratio:.2}:1 < 4.5:1", self.mode));
            }
        }
        // Text buttons are identified by their label, so `Light` and `Dark` draw no button or
        // hover boundary (`ui_kit::control_stroke`); `HighContrast` draws both and must keep them
        // at `>= 3:1` (V2.9, V2.10).
        let structural_pairs = [
            ("button_border on panel_bg", self.button_border, self.panel_bg),
            ("button_border on button_bg", self.button_border, self.button_bg),
            ("hover_border on panel_bg", self.hover_border, self.panel_bg),
            ("hover_border on surface_bg", self.hover_border, self.surface_bg),
            ("hover_border on hover_bg", self.hover_border, self.hover_bg),
        ];
        let structural: &[(&str, Color32, Color32)] =
            if matches!(self.mode, crate::theme::UiThemeMode::HighContrast) { &structural_pairs } else { &[] };
        for &(label, fg, bg) in ui_pairs.iter().chain(structural) {
            let ratio = color32_to_rgba8(fg).contrast_ratio(color32_to_rgba8(bg));
            if ratio < 3.0 {
                violations.push(format!("{:?} {label}: contrast {ratio:.2}:1 < 3.0:1", self.mode));
            }
        }
        let hover_vs_panel = color32_to_rgba8(self.hover_bg).contrast_ratio(color32_to_rgba8(self.panel_bg));
        if hover_vs_panel < 1.30 {
            violations.push(format!("{:?} hover_bg vs panel_bg: contrast {hover_vs_panel:.2}:1 < 1.30:1", self.mode));
        }
        let hover_vs_btn = color32_to_rgba8(self.hover_bg).contrast_ratio(color32_to_rgba8(self.button_bg));
        if hover_vs_btn < 1.25 {
            violations.push(format!("{:?} hover_bg vs button_bg: contrast {hover_vs_btn:.2}:1 < 1.25:1", self.mode));
        }
        violations
    }

    /// Verify all primary text and interactive UI boundary pairs satisfy WCAG 2.2 AA contrast.
    #[must_use]
    pub fn meets_wcag_aa(&self) -> bool {
        self.contrast_violations().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::LayoutMetrics;
    use super::{ScientificPaletteTokens, Tokens, color32_to_rgba8};
    use crate::theme::UiThemeMode;
    use egui::Color32;

    #[test]
    fn canonical_tokens_meet_wcag_aa_and_preserve_scientific_palettes() {
        for mode in UiThemeMode::ALL {
            let tokens = Tokens::for_mode(mode);
            assert!(tokens.meets_wcag_aa(), "WCAG 2.1 AA failed for {mode:?}");
            let visuals = tokens.to_visuals();
            let expected_inactive_fill = if matches!(mode, UiThemeMode::HighContrast) { tokens.button_bg } else { egui::Color32::TRANSPARENT };
            assert_eq!(visuals.widgets.inactive.weak_bg_fill, expected_inactive_fill, "weak_bg_fill mismatch for {mode:?}");
            assert_eq!(visuals.widgets.hovered.weak_bg_fill, tokens.hover_bg);
            assert_eq!(visuals.widgets.active.weak_bg_fill, tokens.pressed_bg, "V7.2: egui's pressed visuals use pressed_bg, not the selected fill");
            assert_eq!(visuals.widgets.open.weak_bg_fill, tokens.hover_bg);
        }
        assert_eq!(LayoutMetrics::CANONICAL.top_chrome_height(), 142.0);
        assert_eq!(LayoutMetrics::CANONICAL.top_chrome_height_for_host(true), 152.0);
        assert_eq!(LayoutMetrics::CANONICAL.top_chrome_height_for_host(false), 142.0);
        assert_eq!(LayoutMetrics::CANONICAL.top_chrome_height_for_mode(true, true), 90.0);
        assert_eq!(LayoutMetrics::CANONICAL.top_chrome_height_for_mode(false, true), 80.0);
        assert_eq!(LayoutMetrics::CANONICAL.status_bar_height(), 26.0);
        assert_eq!(LayoutMetrics::CANONICAL.grid_header_total_height(), 48.0);
        assert_eq!(ScientificPaletteTokens::okabe_ito_series().len(), 8);
        assert_eq!(ScientificPaletteTokens::viridis_stops().len(), 17);
        assert_eq!(ScientificPaletteTokens::cividis_stops().len(), 17);
        assert_eq!(ScientificPaletteTokens::blue_white_vermilion_stops().len(), 3);
        let first = color32_to_rgba8(ScientificPaletteTokens::okabe_ito_series()[0]);
        assert_eq!(first, curvebook_palette::Rgba8::BLACK);
    }

    #[test]
    fn wcag_22_sc_1_4_11_non_text_contrast_across_all_themes() {
        for mode in UiThemeMode::ALL {
            let t = Tokens::for_mode(mode);
            let violations = t.contrast_violations();
            assert!(violations.is_empty(), "WCAG 2.2 SC 1.4.3/1.4.11 violations for {mode:?}: {violations:#?}");

            // Explicitly verify borderless & recessed control state cues (>= 3.0:1).
            let state_cues = [
                ("active tab underline on panel_bg", t.accent, t.panel_bg),
                ("active tab underline on surface_bg", t.accent, t.surface_bg),
                ("checked checkbox/switch outline on surface_bg", t.accent, t.surface_bg),
                ("checked checkbox/switch outline on panel_bg", t.accent, t.panel_bg),
                ("checked checkbox/switch outline on surface_recessed", t.accent, t.surface_recessed),
                ("checkbox/switch tick/thumb on accent_strong", t.on_accent, t.accent_strong),
                ("unchecked checkbox/switch border on surface_recessed", t.input_border, t.surface_recessed),
                ("switch off-track border on panel_bg", t.input_border, t.panel_bg),
                ("switch off-track border on surface_bg", t.input_border, t.surface_bg),
                ("switch off-thumb on surface_recessed", t.icon, t.surface_recessed),
                ("switch on-track outline on panel_bg", t.accent, t.panel_bg),
                ("switch on-track outline on surface_bg", t.accent, t.surface_bg),
                ("slider track border on panel_bg", t.input_border, t.panel_bg),
                ("slider track border on surface_bg", t.input_border, t.surface_bg),
                ("slider thumb ring on panel_bg", t.accent, t.panel_bg),
                ("slider thumb ring on surface_bg", t.accent, t.surface_bg),
                ("slider thumb ring on surface_recessed", t.accent, t.surface_recessed),
                ("slider thumb inner dot on accent_strong", t.on_accent, t.accent_strong),
                ("slider tick mark on panel_bg", t.icon, t.panel_bg),
                ("slider tick mark on surface_bg", t.icon, t.surface_bg),
                ("segmented active border on surface_recessed", t.border, t.surface_recessed),
                ("focus ring on surface_recessed", t.focus_ring, t.surface_recessed),
                ("focus ring on active_bg", t.focus_ring, t.active_bg),
                ("error indicator on panel_bg", t.error, t.panel_bg),
                ("warning indicator on panel_bg", t.warning, t.panel_bg),
                ("role_cat indicator on surface_bg", t.role_cat, t.surface_bg),
                ("role_cat indicator on panel_bg", t.role_cat, t.panel_bg),
                ("graph thumbnail primary on surface_bg", t.graph_thumb_primary, t.surface_bg),
                ("graph thumbnail primary on panel_bg", t.graph_thumb_primary, t.panel_bg),
                ("graph thumbnail primary on surface_recessed", t.graph_thumb_primary, t.surface_recessed),
                ("graph thumbnail secondary on surface_bg", t.graph_thumb_secondary, t.surface_bg),
                ("graph thumbnail secondary on panel_bg", t.graph_thumb_secondary, t.panel_bg),
                ("graph thumbnail secondary on surface_recessed", t.graph_thumb_secondary, t.surface_recessed),
            ];
            for (name, fg, bg) in state_cues {
                let ratio = color32_to_rgba8(fg).contrast_ratio(color32_to_rgba8(bg));
                assert!(ratio >= 3.0, "{mode:?} SC 1.4.11 failed for {name}: {ratio:.2}:1 < 3.0:1");
            }

            // Solid toolbar-band glyphs carry their landmark or neutral ink at full strength (`docs/design-language.md` §2, §8),
            // so every ink must clear SC 1.4.11 on each surface a toolbar button can show: resting, hover, toggled, and pressed.
            use super::super::icons::ToolbarIconInk as Ink;
            let inks = [Ink::Neutral, Ink::Blue, Ink::Cyan, Ink::Purple, Ink::Orange, Ink::Red];
            let surfaces = [
                ("surface_backdrop", t.surface_backdrop),
                ("surface_card", t.surface_card),
                ("app_bar", t.app_bar),
                ("toolbar_hover_bg", t.toolbar_hover_bg()),
                ("toolbar_active_bg", t.toolbar_active_bg()),
                ("toolbar_pressed_bg", t.toolbar_pressed_bg()),
            ];
            for ink in inks {
                for (surface, bg) in surfaces {
                    let ratio = color32_to_rgba8(ink.color(&t)).contrast_ratio(color32_to_rgba8(bg));
                    assert!(ratio >= 3.0, "{mode:?} toolbar ink {ink:?} on {surface}: {ratio:.2}:1 < 3.0:1");
                }
            }
        }
    }

    #[test]
    fn v7_2_pressed_state_steps_past_hover_and_never_reuses_selected() {
        use crate::egui_shell::ui_kit::{ButtonRole, role_colors};
        let cr = |a: Color32, b: Color32| color32_to_rgba8(a).contrast_ratio(color32_to_rgba8(b));
        for mode in [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast] {
            let t = Tokens::for_mode(mode);

            // Each step moves further from the surface it sits on: rest -> hover -> pressed.
            for (surface, bg) in [("surface_backdrop", t.surface_backdrop), ("surface_card", t.surface_card)] {
                assert!(cr(t.pressed_bg, bg) > cr(t.hover_bg, bg), "{mode:?}: pressed_bg must step past hover_bg on {surface}");
            }
            assert!(cr(t.toolbar_pressed_bg(), t.app_bar) > cr(t.toolbar_hover_bg(), t.app_bar), "{mode:?}: toolbar press must step past hover");
            assert!(
                cr(t.on_accent, t.accent_pressed) > cr(t.on_accent, t.accent_hover)
                    && cr(t.on_accent, t.accent_hover) > cr(t.on_accent, t.accent_strong),
                "{mode:?}: primary rest -> hover -> pressed must darken behind on_accent"
            );
            assert_ne!(t.toolbar_pressed_bg(), t.toolbar_active_bg(), "{mode:?}: toolbar press must not look toggled");

            // Every role shows distinct rest, hover, and pressed fills, and pressed never borrows the selected fill.
            let roles = [
                ButtonRole::Primary,
                ButtonRole::Secondary,
                ButtonRole::DestructiveSecondary,
                ButtonRole::Ghost,
                ButtonRole::Toggle,
                ButtonRole::Picker,
            ];
            for role in roles {
                for selected in [false, true] {
                    let fill = |hovered: bool, pressed: bool| role_colors(&t, role, selected, true, hovered, pressed, None).0;
                    let (rest, hover, pressed) = (fill(false, false), fill(true, false), fill(true, true));
                    assert!(
                        rest != hover && hover != pressed && rest != pressed,
                        "{mode:?} {role:?} selected={selected}: rest/hover/pressed must differ"
                    );
                    if selected && matches!(role, ButtonRole::Toggle | ButtonRole::Picker | ButtonRole::Ghost) {
                        assert_ne!(pressed, t.active_bg, "{mode:?} {role:?}: pressed must not reuse the selected fill");
                    }
                }
            }
        }
    }

    #[test]
    fn configure_style_sets_tooltip_timing_and_popup_shadow() {
        let t = Tokens::for_mode(UiThemeMode::Light);
        let mut style = egui::Style::default();
        t.configure_style(&mut style);
        assert!((style.interaction.tooltip_delay - 0.28).abs() <= f32::EPSILON);
        assert!(style.interaction.tooltip_grace_time > style.interaction.tooltip_delay, "neighbouring tooltips must follow without a fresh delay");
        assert!(style.interaction.show_tooltips_only_when_still);
        assert!((style.spacing.tooltip_width - 280.0).abs() <= f32::EPSILON);
        assert!(style.visuals.popup_shadow.color.a() > 0);
    }

    #[test]
    fn v9_2_reduced_motion_disables_egui_animations_and_caps_when_disabled() {
        let reduced = Tokens::for_mode(UiThemeMode::Light).with_reduced_motion(true);
        let mut style_reduced = egui::Style { animation_time: 0.25, ..Default::default() };
        reduced.configure_style(&mut style_reduced);
        assert_eq!(style_reduced.animation_time, 0.0, "V9.2: reduced motion must make transitions immediate");
        assert_eq!(reduced.effective_motion_sec(), 0.0);

        let normal = Tokens::for_mode(UiThemeMode::Light).with_reduced_motion(false);
        let mut style_normal = egui::Style { animation_time: 0.25, ..Default::default() };
        normal.configure_style(&mut style_normal);
        assert!(
            (style_normal.animation_time - normal.metrics.max_motion_sec).abs() <= f32::EPSILON,
            "V9.1: non-reduced motion must cap animation_time at max_motion_sec"
        );
        assert!((normal.effective_motion_sec() - normal.metrics.max_motion_sec).abs() <= f32::EPSILON);

        // Programmatic scroll animation (scroll-to-cell, find jumps) obeys the same cap and reduce-motion.
        let egui_default = egui::style::ScrollAnimation::default();
        assert!(egui_default.duration.max > normal.metrics.max_motion_sec, "egui's default must exceed the cap for this test to mean anything");
        assert_eq!(style_reduced.scroll_animation, egui::style::ScrollAnimation::none(), "V9.2: reduced motion must scroll instantly");
        assert!(style_normal.scroll_animation.duration.max <= normal.metrics.max_motion_sec, "V9.1: scroll animation must not exceed max_motion_sec");
        assert!(style_normal.scroll_animation.duration.min <= style_normal.scroll_animation.duration.max);
        assert_eq!(
            normal.capped_scroll_animation(egui::style::ScrollAnimation::none()),
            egui::style::ScrollAnimation::none(),
            "capping must keep a harness's instant scrolling instant"
        );
    }

    #[test]
    fn v3_6_to_visuals_has_transparent_inactive_fills_and_preserves_hc_borders() {
        for mode in [UiThemeMode::Light, UiThemeMode::Dark] {
            let t = Tokens::for_mode(mode);
            let v = t.to_visuals();
            assert_eq!(v.widgets.inactive.bg_fill, egui::Color32::TRANSPARENT, "{mode:?} inactive.bg_fill");
            assert_eq!(v.widgets.inactive.weak_bg_fill, egui::Color32::TRANSPARENT, "{mode:?} inactive.weak_bg_fill");
            assert_eq!(v.widgets.inactive.bg_stroke, egui::Stroke::NONE, "{mode:?} inactive.bg_stroke");
            assert_eq!(v.widgets.hovered.bg_stroke, egui::Stroke::NONE, "{mode:?} hovered.bg_stroke");
            assert_eq!(v.widgets.active.bg_stroke, egui::Stroke::NONE, "{mode:?} active.bg_stroke");
        }
        let hc = Tokens::for_mode(UiThemeMode::HighContrast);
        let v_hc = hc.to_visuals();
        assert_eq!(v_hc.widgets.inactive.bg_fill, hc.button_bg);
        assert_eq!(v_hc.widgets.inactive.weak_bg_fill, hc.button_bg);
        assert_eq!(v_hc.widgets.inactive.bg_stroke, egui::Stroke::new(hc.metrics.stroke_thin_pt, hc.button_border));
        assert_eq!(v_hc.widgets.hovered.bg_stroke, egui::Stroke::new(hc.metrics.stroke_thin_pt, hc.hover_border));
        assert_eq!(v_hc.widgets.active.bg_stroke, egui::Stroke::new(hc.metrics.stroke_thin_pt, hc.accent));
    }

    #[test]
    fn v3_3_elevation_tokens_define_two_layers_within_opacity_limits() {
        for mode in UiThemeMode::ALL {
            let t = Tokens::for_mode(mode);
            let levels = [
                ("elevation_card", t.elevation_card, 4u8),
                ("elevation_strip", t.elevation_strip, 8u8),
                ("elevation_float", t.elevation_float, 16u8),
                ("elevation_modal", t.elevation_modal, 32u8),
            ];
            for (name, spec, expected_amb_blur) in levels {
                assert_eq!(spec.key.offset, [0, 1], "{mode:?} {name}.key.offset");
                assert_eq!(spec.key.blur, 2, "{mode:?} {name}.key.blur");
                assert_eq!(spec.ambient.blur, expected_amb_blur, "{mode:?} {name}.ambient.blur");
                assert!(spec.key.color.a() > 0 && spec.key.color.a() <= 36, "{mode:?} {name}.key alpha out of 0..=14% range");
                assert!(spec.ambient.color.a() > 0 && spec.ambient.color.a() <= 26, "{mode:?} {name}.ambient alpha out of 0..=10% range");
            }
        }
    }

    #[test]
    fn v4_9_platform_scroll_style_matches_macos_and_desktop() {
        let t = Tokens::for_mode(UiThemeMode::Light);
        assert!((5.0..=6.0).contains(&t.metrics.scroll_bar_thickness), "V4.9 resting bar must be 5–6 pt");
        assert!((t.metrics.scroll_bar_hover_thickness - 9.0).abs() <= f32::EPSILON, "R10.65 #5.2 hover grab target must be 9 pt");

        let mac = t.platform_scroll_style_for(true);
        assert!(mac.floating);
        assert!(!mac.foreground_color, "V4.9 muted handle uses widget bg_fill progression, not foreground_color");
        assert_eq!(mac.dormant_handle_opacity, 0.0);
        assert_eq!(mac.bar_width, t.metrics.scroll_bar_hover_thickness);
        assert!((5.0..=6.0).contains(&mac.floating_width) && mac.floating_width < mac.bar_width);
        assert_eq!(mac.allocated_width(), mac.bar_width + mac.bar_inner_margin + mac.bar_outer_margin);
        assert!(mac.fade.strength > 0.0 && mac.fade.size > 0.0, "R10.65 #5.1 macOS overlay scrollbars need an edge overflow cue");

        let desktop = t.platform_scroll_style_for(false);
        assert!(desktop.floating, "desktop scrollbars use floating opacity for muted handles");
        assert!(!desktop.foreground_color, "V4.9 muted handle uses widget bg_fill progression, not foreground_color");
        assert!(desktop.dormant_handle_opacity > 0.0 && desktop.dormant_handle_opacity < desktop.active_handle_opacity);
        assert!(desktop.active_handle_opacity < desktop.interact_handle_opacity);
        assert_eq!(desktop.bar_width, t.metrics.scroll_bar_hover_thickness);
        assert_eq!(desktop.floating_width, t.metrics.scroll_bar_thickness);
        assert_eq!(desktop.allocated_width(), desktop.bar_width + desktop.bar_inner_margin + desktop.bar_outer_margin);

        let hc_desktop = Tokens::for_mode(UiThemeMode::HighContrast).platform_scroll_style_for(false);
        assert!(!hc_desktop.foreground_color);
        assert!(hc_desktop.dormant_handle_opacity >= 0.8);
        assert_eq!(hc_desktop.fade.strength, 0.0, "HighContrast disables gradient edge fade for crisp text contrast");

        // Unwrapped ScrollAreas under `V3.6` transparent `inactive.bg_fill` fall back to
        // `foreground_color = true` with muted opacities so dormant thumbs remain visible at rest.
        let transparent_visuals = t.to_visuals();
        assert_eq!(transparent_visuals.widgets.inactive.bg_fill, Color32::TRANSPARENT);
        let fallback_desktop = t.scroll_style_for_visuals(&transparent_visuals, false);
        assert!(fallback_desktop.foreground_color, "transparent inactive.bg_fill must fall back to foreground_color");
        assert!((fallback_desktop.dormant_handle_opacity - 0.25).abs() <= f32::EPSILON);
        assert!((fallback_desktop.active_handle_opacity - 0.42).abs() <= f32::EPSILON);
        assert!((fallback_desktop.interact_handle_opacity - 0.62).abs() <= f32::EPSILON);
        assert_eq!(fallback_desktop.bar_width, desktop.bar_width);
        assert_eq!(fallback_desktop.floating_width, desktop.floating_width);
        assert_eq!(fallback_desktop.fade.strength, desktop.fade.strength);

        let mut opaque_visuals = transparent_visuals;
        opaque_visuals.widgets.inactive.bg_fill = t.border;
        let opaque_desktop = t.scroll_style_for_visuals(&opaque_visuals, false);
        assert!(!opaque_desktop.foreground_color, "opaque inactive.bg_fill keeps foreground_color = false");
        assert_eq!(opaque_desktop.dormant_handle_opacity, desktop.dormant_handle_opacity);
    }

    #[test]
    fn v5_8_font_hinting_is_off_on_macos_and_on_elsewhere() {
        assert!(!Tokens::platform_font_hinting_for(true));
        assert!(Tokens::platform_font_hinting_for(false));
        for mode in UiThemeMode::ALL {
            let t = Tokens::for_mode(mode);
            assert!(!t.to_visuals_for_platform(true).text_options.font_hinting, "macOS hinting must be off for {mode:?}");
            assert!(t.to_visuals_for_platform(false).text_options.font_hinting, "Windows/Linux hinting must be on for {mode:?}");
        }
    }

    #[test]
    fn from_theme_spec_normalizes_stale_mode_colors() {
        for target_mode in [UiThemeMode::Dark, UiThemeMode::HighContrast] {
            let mut stale = crate::theme::UiThemeSpec::light();
            stale.mode = target_mode;
            let tokens = Tokens::from_theme_spec(&stale, "en");
            let canonical = Tokens::for_mode(target_mode);
            assert_eq!(tokens.surface_backdrop, canonical.surface_backdrop, "{target_mode:?} surface_backdrop must not stay Light");
            assert_eq!(tokens.surface_card, canonical.surface_card, "{target_mode:?} surface_card must not stay Light");
            assert_eq!(tokens.text_primary, canonical.text_primary, "{target_mode:?} text_primary must not stay Light");
            assert!(tokens.meets_wcag_aa(), "{target_mode:?} normalized tokens must pass WCAG AA");
        }
        // Dark -> HighContrast direct mode mutation must also normalize to HighContrast.
        let mut dark_to_hc = crate::theme::UiThemeSpec::dark();
        dark_to_hc.mode = UiThemeMode::HighContrast;
        let hc_tokens = Tokens::from_theme_spec(&dark_to_hc, "en");
        assert_eq!(hc_tokens.surface_backdrop, Tokens::for_mode(UiThemeMode::HighContrast).surface_backdrop);
    }

    #[test]
    fn mv_role_cat_badges_preserve_ui_inspect_and_wcag_across_themes() -> Result<(), Box<dyn std::error::Error>> {
        use crate::UiApp;
        use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype, VariableRole};
        use curvebook_engine::Session;

        let mut doc = ProjectDocument::new("Role Badge Audit")?;
        let mut mv = MultipleVariablesTable::new(4, 3)?;
        for (i, (title, role)) in [
            ("Response", VariableRole::Continuous),
            ("Cohort", VariableRole::Categorical),
            ("SampleID", VariableRole::Label),
            ("LogRatio", VariableRole::Continuous),
        ]
        .into_iter()
        .enumerate()
        {
            let var = mv.variables.get_mut(i).ok_or("missing mv variable")?;
            var.title = title.into();
            var.role = role;
        }
        mv.variables.get_mut(3).ok_or("missing calculated variable")?.set_calculated_formula("log(A)");
        for r in 0..3_usize {
            let row_val = f64::from(u32::try_from(r)? + 1);
            if let Some(cell) = mv.variables.first_mut().and_then(|v| v.cells.get_mut(r)) {
                *cell = Cell::number(row_val * 10.0);
            }
            if let Some(cell) = mv.variables.get_mut(1).and_then(|v| v.cells.get_mut(r)) {
                *cell = Cell::text(if r % 2 == 0 { "Ctrl" } else { "Drug" });
            }
            if let Some(cell) = mv.variables.get_mut(2).and_then(|v| v.cells.get_mut(r)) {
                *cell = Cell::text(format!("S{}", r + 1));
            }
            if let Some(cell) = mv.variables.get_mut(3).and_then(|v| v.cells.get_mut(r)) {
                *cell = Cell::number(row_val);
            }
        }
        doc.add_data_sheet(DataSheet::new("data-mv", "Observational Cohort", TableArchetype::MultipleVariables(mv))?)?;
        doc.active_sheet_id = Some(SheetId::from("data-mv"));

        let mut app = UiApp::from_session(Session::from_document(doc));
        for mode in UiThemeMode::ALL {
            app.set_theme_mode(mode);
            assert!(Tokens::for_mode(mode).contrast_violations().is_empty(), "{mode:?} contrast violations");
            let inspect_raw = app.dispatch_control_line(r#"{"id":"insp","method":"ui.inspect","params":{"include_bounds":true}}"#);
            let inspect: serde_json::Value = serde_json::from_str(&inspect_raw)?;
            assert!(inspect["ok"].as_bool().unwrap_or(false), "{mode:?} ui.inspect failed: {inspect_raw}");
            let snap: crate::inspect::UiTreeSnapshot = serde_json::from_value(inspect["result"].clone())?;
            for (idx, expected_substr) in [(0, "NUM"), (1, "CAT"), (2, "LBL"), (3, "FX=")] {
                let wid = format!("mv_formula.role_badge.{idx}");
                let entry = snap.find_widget(&wid).ok_or_else(|| format!("{mode:?} missing {wid}"))?;
                let bounds = entry.bounds.ok_or_else(|| format!("{mode:?} missing bounds on {wid}"))?;
                assert_eq!(entry.role, "button", "{mode:?} {wid} role");
                assert!(entry.label.contains(expected_substr), "{mode:?} {wid} label={:?} missing {expected_substr}", entry.label);
                assert!(entry.enabled, "{mode:?} {wid} must be enabled");
                assert!(bounds[2] > 0.0 && bounds[3] >= 24.0, "{mode:?} {wid} bounds={bounds:?}");
            }
        }
        Ok(())
    }
}
