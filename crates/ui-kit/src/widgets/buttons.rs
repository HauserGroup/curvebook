//! Token-backed button roles, interactive chrome, toolbar action buttons, and button finalization.

use super::{
    ActionRank, Arc, Color32, ControlTooltipSpec, CornerRadius, FontId, FrameInspectEntryInput, FrameInspectMeta, Galley, Pos2, Rect, Response, Role,
    SafeClamp, Sense, Stroke, StrokeKind, Tokens, TooltipMode, TooltipSpec, Ui, Value, Vec2, WidgetInfo, ZLayer, centered_singleline_text_y,
    elided_galley, nested_corner_radius, paint_rect_snapped, record_visible_viewport, record_visible_viewport_ranked, show_domain_help_tooltip,
    show_resolved_tooltip, show_tooltip_for_control_with_mode,
};

/// Semantic resting/accent border policy for [`ButtonSpec`] and [`role_colors`] (`V6.3`, `V6.4`, `V6.7`).
///
/// Every variant resolves strictly to `tokens.metrics.stroke_thin_pt` (`1.0 pt`) or `Stroke::NONE`;
/// `2.0 pt` strokes remain reserved for keyboard focus rings (`V6.4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonBorder {
    /// Follow [`control_stroke`] for the active [`ButtonRole`] and theme (`Stroke::NONE` at rest in Light/Dark).
    #[default]
    None,
    /// Quiet `1 pt` `tokens.divider` hairline (for resting modal ghost-toggle affordance).
    QuietHairline,
    /// `1 pt` `tokens.button_border` in `HighContrast` only (`Stroke::NONE` in Light/Dark).
    HighContrastOnly,
    /// `1 pt` `tokens.link_red` semantic border for destructive confirmation actions.
    DestructiveAccent,
}

/// Interactive visual role from `docs/design-language.md` §7.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonRole {
    /// Accent fill, `on_accent` text, `radius_md` (at most one per surface).
    Primary,
    /// No fill or border at rest; `hover_bg` on hover, `active_bg` when pressed/selected.
    Ghost,
    /// `button_bg` fill at rest; `1 pt` border in `HighContrast` (`control_stroke`).
    Secondary,
    /// Secondary destructive action: `error` text on `button_bg` at rest, `error_bg` on hover/press (`V2.3`).
    DestructiveSecondary,
    /// On/off toggle: transparent at rest in `Light`/`Dark` (`button_bg` + `1 pt` border in `HighContrast`), `active_bg` fill + `1 pt` `accent` outline when selected across all themes (`V2.3`, `V7.4`).
    Toggle,
    /// Swatch or card picker: `hover_bg` on hover, `active_bg` + `1 pt` accent outline when selected.
    Picker,
}

/// Width sizing strategy for `ui_kit` button builders.
#[derive(Debug, Clone, Copy)]
pub enum ButtonWidth {
    /// Allocate exact width `w` (clamped to `>= 20.0`).
    Fixed(f32),
    /// Fit text width plus horizontal padding `pad_x`, clamped to `[min_w.min(max_w), max_w]`.
    FitText { min_w: f32, max_w: f32, pad_x: f32 },
}

/// Text alignment inside `ui_kit` button builders.
#[derive(Debug, Clone, Copy)]
pub enum ButtonTextAlign {
    Center,
    Left(f32),
}

/// Resting, hover, and selection outline for a text, chip, or row control (`docs/design-language.md` V2.3, V2.9, V6.3, §7).
///
/// `Light` and `Dark` draw no resting or hover border on standard buttons or rows (V6.3), while
/// preserving the `1 pt` `tokens.accent` selection outline when `enabled && selected` (V2.3, V2.9;
/// the `2 pt` stroke stays reserved for keyboard focus, V6.4). `HighContrast` keeps every
/// structural boundary (V2.10).
#[must_use]
pub fn control_stroke(tokens: &Tokens, enabled: bool, selected: bool, hovered: bool) -> Stroke {
    let thin = tokens.metrics.stroke_thin_pt;
    if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
        let c = if !enabled {
            tokens.divider
        } else if selected {
            tokens.accent
        } else if hovered {
            tokens.hover_border
        } else {
            tokens.button_border
        };
        Stroke::new(thin, c)
    } else if enabled && selected {
        Stroke::new(thin, tokens.accent)
    } else {
        Stroke::NONE
    }
}

/// Parameters controlling [`paint_interactive_chrome`].
#[derive(Clone, Copy, Debug)]
pub struct InteractiveChromeSpec {
    pub radius: CornerRadius,
    pub base_bg: Color32,
    pub base_border: Option<Color32>,
    pub hovered: bool,
    pub selected: bool,
    pub pressed: bool,
    pub enabled: bool,
}

fn role_stroke(tokens: &Tokens, role: ButtonRole, selected: bool, hovered: bool, pressed: bool, border: ButtonBorder) -> Stroke {
    let high_contrast = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    let thin = tokens.metrics.stroke_thin_pt;
    let interactive_hc_color = |rest: Color32| {
        if selected && hovered && !pressed {
            tokens.accent_hover
        } else if selected {
            tokens.accent
        } else if hovered || pressed {
            tokens.hover_border
        } else {
            rest
        }
    };
    match border {
        ButtonBorder::QuietHairline => Stroke::new(
            thin,
            if selected {
                if hovered && !pressed { tokens.accent_hover } else { tokens.accent }
            } else if high_contrast {
                if hovered || pressed { tokens.hover_border } else { tokens.button_border }
            } else {
                tokens.divider
            },
        ),
        ButtonBorder::HighContrastOnly => {
            if high_contrast {
                Stroke::new(thin, interactive_hc_color(tokens.button_border))
            } else {
                Stroke::NONE
            }
        }
        ButtonBorder::DestructiveAccent => Stroke::new(thin, tokens.link_red),
        ButtonBorder::None => match role {
            ButtonRole::Primary => Stroke::NONE,
            ButtonRole::Ghost => {
                if (pressed || selected || hovered) && high_contrast {
                    Stroke::new(thin, interactive_hc_color(tokens.hover_border))
                } else {
                    Stroke::NONE
                }
            }
            ButtonRole::Secondary => control_stroke(tokens, true, false, hovered || pressed),
            ButtonRole::DestructiveSecondary => {
                if high_contrast {
                    Stroke::new(thin, if hovered || pressed { tokens.error } else { tokens.button_border })
                } else {
                    Stroke::NONE
                }
            }
            ButtonRole::Toggle | ButtonRole::Picker => {
                if selected {
                    Stroke::new(thin, if hovered && !pressed { tokens.accent_hover } else { tokens.accent })
                } else {
                    control_stroke(tokens, true, false, hovered || pressed)
                }
            }
        },
    }
}

/// Single source of truth for fill and border colors across all [`ButtonRole`] variants.
#[must_use]
pub fn role_colors(
    tokens: &Tokens,
    role: ButtonRole,
    selected: bool,
    enabled: bool,
    hovered: bool,
    pressed: bool,
    border: ButtonBorder,
) -> (Color32, Stroke) {
    let high_contrast = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    let thin = tokens.metrics.stroke_thin_pt;
    if !enabled {
        return match role {
            ButtonRole::Ghost => {
                let stroke = if high_contrast && border == ButtonBorder::HighContrastOnly { Stroke::new(thin, tokens.divider) } else { Stroke::NONE };
                (Color32::TRANSPARENT, stroke)
            }
            ButtonRole::Toggle | ButtonRole::Picker => {
                if high_contrast {
                    (tokens.panel_bg, control_stroke(tokens, false, false, false))
                } else {
                    (Color32::TRANSPARENT, Stroke::NONE)
                }
            }
            ButtonRole::Primary | ButtonRole::Secondary | ButtonRole::DestructiveSecondary => {
                let stroke = if border == ButtonBorder::QuietHairline {
                    Stroke::new(thin, tokens.divider)
                } else {
                    control_stroke(tokens, false, false, false)
                };
                (tokens.panel_bg, stroke)
            }
        };
    }
    let bg = match role {
        ButtonRole::Primary => {
            if pressed {
                tokens.accent_pressed
            } else if hovered {
                tokens.accent_hover
            } else {
                tokens.accent_strong
            }
        }
        ButtonRole::Ghost | ButtonRole::Toggle | ButtonRole::Picker => {
            if pressed {
                tokens.pressed_bg
            } else if selected && hovered {
                tokens.hover_bg
            } else if selected {
                tokens.active_bg
            } else if hovered {
                tokens.hover_bg
            } else if high_contrast && !matches!(role, ButtonRole::Ghost) {
                tokens.button_bg
            } else {
                Color32::TRANSPARENT
            }
        }
        ButtonRole::Secondary => {
            if pressed {
                tokens.pressed_bg
            } else if selected && hovered {
                tokens.hover_bg
            } else if selected {
                tokens.active_bg
            } else if hovered {
                tokens.hover_bg
            } else {
                tokens.button_bg
            }
        }
        ButtonRole::DestructiveSecondary => {
            if pressed {
                tokens.error_pressed_bg
            } else if hovered {
                tokens.error_bg
            } else {
                tokens.button_bg
            }
        }
    };
    let stroke = role_stroke(tokens, role, selected, hovered, pressed, border);
    (bg, stroke)
}

/// Paint canonical rest / hover / active / selected / disabled background and outline chrome
/// for buttons, chips, and pickers; outlines come from [`control_stroke`]. A transparent control
/// (`base_border: None`) shows no resting outline, even in `HighContrast`.
pub fn paint_interactive_chrome(ui: &Ui, rect: Rect, tokens: &Tokens, spec: InteractiveChromeSpec) {
    paint_interactive_chrome_with_focus(ui, rect, tokens, spec, false);
}

/// Paint [`paint_interactive_chrome`] plus the `2 pt` keyboard focus ring when `has_focus` is `true` (V7.3).
pub fn paint_interactive_chrome_with_focus(ui: &Ui, rect: Rect, tokens: &Tokens, spec: InteractiveChromeSpec, has_focus: bool) {
    let bg = if !spec.enabled {
        spec.base_bg
    } else if spec.pressed {
        tokens.pressed_bg
    } else if spec.selected && spec.hovered {
        tokens.hover_bg
    } else if spec.selected {
        tokens.active_bg
    } else if spec.hovered {
        tokens.hover_bg
    } else {
        spec.base_bg
    };
    let at_rest = !spec.selected && !spec.hovered && !spec.pressed;
    let stroke = if spec.enabled && has_focus {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else if let Some(border) = spec.base_border {
        let c = if !spec.enabled {
            tokens.divider
        } else if spec.selected {
            tokens.accent
        } else if spec.hovered || spec.pressed {
            tokens.hover_border
        } else {
            border
        };
        Stroke::new(tokens.metrics.stroke_thin_pt, c)
    } else if at_rest {
        Stroke::NONE
    } else {
        control_stroke(tokens, spec.enabled, spec.selected, spec.hovered || spec.pressed)
    };
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, spec.radius, bg, stroke, StrokeKind::Inside);
    }
}

/// Configuration for [`primary_button`], [`ghost_button`], [`secondary_button`], [`toggle_button`], and [`picker_button`].
pub struct ButtonSpec<'a> {
    pub widget_id: &'a str,
    pub role: &'a str,
    pub a11y_role: Role,
    pub a11y_selectable: bool,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
    pub tooltip_title: Option<&'a str>,
    pub shortcut: Option<&'a str>,
    pub command_id: Option<&'a str>,
    pub width: ButtonWidth,
    pub height: f32,
    pub font_size: f32,
    pub radius: Option<u8>,
    pub text_align: ButtonTextAlign,
    pub break_anywhere: bool,
    pub selected: bool,
    pub enabled: bool,
    pub strong_text: bool,
    pub accent_text_when_selected: bool,
    pub border: ButtonBorder,
    pub value: Option<Value>,
    pub disabled_reason: Option<&'a str>,
    pub z_layer: ZLayer,
    pub action_rank: Option<ActionRank>,
    pub skip_offscreen: bool,
    pub clip_interact_to_viewport: bool,
    pub a11y_label_override: Option<&'a str>,
    pub tooltip_override: Option<TooltipSpec<'a>>,
    pub tooltip_mode: TooltipMode,
    pub domain_help: bool,
    pub draw_focus_ring: bool,
}

impl<'a> ButtonSpec<'a> {
    /// Construct a default button specification with `label` (body font, `28 pt` height, `FitText { min_w: 72.0, pad_x: 32.0 }`).
    #[must_use]
    pub const fn new(label: &'a str) -> Self {
        Self {
            widget_id: "",
            role: "button",
            a11y_role: Role::Button,
            a11y_selectable: false,
            label,
            tooltip: None,
            tooltip_title: None,
            shortcut: None,
            command_id: None,
            width: ButtonWidth::FitText { min_w: 72.0, max_w: f32::INFINITY, pad_x: 32.0 },
            height: 28.0,
            font_size: 0.0,
            radius: None,
            text_align: ButtonTextAlign::Center,
            break_anywhere: false,
            selected: false,
            enabled: true,
            strong_text: false,
            accent_text_when_selected: false,
            border: ButtonBorder::None,
            value: None,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            action_rank: None,
            skip_offscreen: false,
            clip_interact_to_viewport: false,
            a11y_label_override: None,
            tooltip_override: None,
            tooltip_mode: TooltipMode::Standard,
            domain_help: false,
            draw_focus_ring: true,
        }
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub const fn with_widget_id(mut self, widget_id: &'a str) -> Self {
        self.widget_id = widget_id;
        self
    }
}

/// Measure fitted button width for layout solvers (e.g. specimen toolbar slots).
#[must_use]
pub fn measure_button_fit_width(ui: &Ui, tokens: &Tokens, label: &str, min_width: f32) -> f32 {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(tokens.metrics.font_ui_body_pt), Color32::PLACEHOLDER);
    (galley.size().x + tokens.metrics.space_xxl).max(min_width)
}

/// Render a primary CTA button (`docs/design-language.md` §7).
pub fn primary_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Primary, spec)
}

/// Render a borderless ghost action button (`docs/design-language.md` §7).
pub fn ghost_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Ghost, spec)
}

/// Render a secondary action button (`docs/design-language.md` §7).
pub fn secondary_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Secondary, spec)
}

/// Render an on/off toggle button (`docs/design-language.md` §7).
pub fn toggle_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Toggle, spec)
}

/// Render a swatch or card picker button (`docs/design-language.md` §7).
pub fn picker_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Picker, spec)
}

/// Render any [`ButtonRole`] through the shared `ui_kit` button painter.
pub fn button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, role: ButtonRole, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, role, spec)
}

fn button_impl(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: Option<&mut FrameInspectMeta>,
    role: ButtonRole,
    spec: ButtonSpec<'_>,
) -> (Option<Response>, bool) {
    let font_size = if spec.font_size > 0.0 { spec.font_size } else { tokens.metrics.font_ui_body_pt };
    let radius = spec.radius.unwrap_or(tokens.metrics.radius_md);
    let fg = if !spec.enabled {
        tokens.text_disabled
    } else if role == ButtonRole::Primary {
        tokens.on_accent
    } else if role == ButtonRole::DestructiveSecondary {
        tokens.error
    } else if spec.selected {
        if spec.accent_text_when_selected { tokens.selected_accent_text() } else { tokens.text_strong }
    } else if spec.strong_text {
        tokens.text_strong
    } else {
        tokens.text_primary
    };

    let (w, text_max_w) = match spec.width {
        ButtonWidth::Fixed(fw) => {
            let clamped = fw.max(20.0);
            let pad = match spec.text_align {
                ButtonTextAlign::Left(l) => (l * 2.0).max(12.0),
                ButtonTextAlign::Center => 14.0,
            };
            (clamped, (clamped - pad).max(12.0))
        }
        ButtonWidth::FitText { min_w, max_w, pad_x } => {
            let max_w = max_w.max(12.0);
            let (probe, _) =
                elided_galley(ui.painter(), spec.label, FontId::proportional(font_size), fg, (max_w - pad_x).max(12.0), spec.break_anywhere);
            let computed = (probe.size().x + pad_x).clamp_or_lo(min_w.min(max_w), max_w);
            (computed, (computed - pad_x).max(12.0))
        }
    };

    let size = Vec2::new(w, spec.height);
    if spec.skip_offscreen {
        let vis_clip = match meta.as_deref() {
            Some(m) if m.viewport_rect.is_positive() => ui.clip_rect().intersect(m.viewport_rect),
            _ => ui.clip_rect(),
        };
        let row_top = ui.cursor().top();
        let row_bot = row_top + spec.height;
        let can_skip_top = !ui.layout().main_wrap() || ui.available_width() >= w;
        if row_top > vis_clip.bottom() || (can_skip_top && row_bot < vis_clip.top()) {
            ui.allocate_space(size);
            return (None, false);
        }
    }

    let vp_rect = meta.as_deref().map_or(Rect::NOTHING, |m| m.viewport_rect);
    let (rect, visible, resp) = if spec.clip_interact_to_viewport {
        let rect = ui.allocate_space(size).1;
        let visible = if vp_rect.is_positive() { rect.intersect(ui.clip_rect()).intersect(vp_rect) } else { rect.intersect(ui.clip_rect()) };
        if !visible.is_positive() || visible.width() < 4.0 || visible.height() < 4.0 {
            return (None, false);
        }
        let resp = ui.interact(
            visible,
            ui.make_persistent_id(("egui_shell.ui_kit_btn", spec.widget_id)),
            if spec.enabled { Sense::click() } else { Sense::hover() },
        );
        (rect, visible, resp)
    } else {
        let (rect, resp) = ui.allocate_exact_size(size, if spec.enabled { Sense::click() } else { Sense::hover() });
        let resp = if spec.enabled { resp } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
        (rect, rect.intersect(ui.clip_rect()), resp)
    };

    let layout_w =
        if spec.clip_interact_to_viewport && visible.width() < rect.width() - 0.5 { (visible.width() - 14.0).max(4.0) } else { text_max_w };
    let (galley, ellipsized) = elided_galley(ui.painter(), spec.label, FontId::proportional(font_size), fg, layout_w, spec.break_anywhere);

    let (bg, mut stroke) = role_colors(
        tokens,
        role,
        spec.selected,
        spec.enabled,
        spec.enabled && resp.hovered(),
        spec.enabled && resp.is_pointer_button_down_on(),
        spec.border,
    );
    if spec.draw_focus_ring && spec.enabled && resp.has_focus() {
        stroke = Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring);
    }
    let r = CornerRadius::same(radius);
    let painter = if spec.clip_interact_to_viewport { ui.painter().with_clip_rect(visible) } else { ui.painter().clone() };
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(&painter, rect, r, bg, stroke, StrokeKind::Inside);
    }

    let clip_inner = if spec.clip_interact_to_viewport { visible } else { rect.shrink(3.0).intersect(ui.clip_rect()) };
    let text_y = centered_singleline_text_y(ui.painter(), rect, &galley);
    let text_pos = match spec.text_align {
        ButtonTextAlign::Center => {
            let base = if spec.clip_interact_to_viewport { visible } else { rect };
            Pos2::new(base.left() + ((base.width() - galley.size().x) * 0.5).max(3.0), text_y)
        }
        ButtonTextAlign::Left(pad_l) => {
            let base_left = if spec.clip_interact_to_viewport { visible.min.x } else { rect.left() };
            Pos2::new(base_left + pad_l, text_y)
        }
    };
    if !spec.clip_interact_to_viewport || galley.size().x <= visible.width() - 8.0 || ellipsized {
        ui.painter().with_clip_rect(clip_inner).galley(text_pos, galley, fg);
    }

    let resp = finalize_button_response(ui, tokens, meta, ButtonOutcome { rect, resp, spec: &spec, tip_control_label: spec.label, ellipsized });
    let clicked = spec.enabled && resp.clicked();
    (Some(resp), clicked)
}

/// Configuration for [`toolbar_action_button`] (`docs/design-language.md` §7 Toolbar action, `V4.8`, `V5.7`, `V8.1`).
pub struct ToolbarActionSpec<'a> {
    pub widget_id: &'a str,
    pub command_id: Option<&'a str>,
    pub icon: crate::icons::IconId,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
    pub tooltip_title: Option<&'a str>,
    pub shortcut: Option<&'a str>,
    pub disabled_reason: Option<&'a str>,
    pub role: ButtonRole,
    pub selected: bool,
    pub enabled: bool,
    pub show_label: bool,
    pub width: f32,
    pub height: f32,
    pub action_rank: Option<ActionRank>,
}

pub fn layout_toolbar_action_galley(painter: &egui::Painter, tokens: &Tokens, text: &str, max_width: f32, color: Color32) -> Arc<Galley> {
    let font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let mut fmt = egui::TextFormat::simple(font, color);
    fmt.line_height = Some(tokens.metrics.action_strip_label_line_h);
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), fmt);
    job.halign = egui::Align::Center;
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(8.0), max_rows: usize::MAX, break_anywhere: false, overflow_character: None };
    painter.layout_job(job)
}

/// Measure a compact tile width for a `20 pt` icon above a 2-line wrapping **Small** label
/// so the label wraps to at most two lines and never truncates (`V5.7`).
#[must_use]
pub fn measure_toolbar_action_width(painter: &egui::Painter, tokens: &Tokens, label: &str) -> f32 {
    let m = tokens.metrics;
    let pad_x = m.space_md + m.space_xs;
    let min_tile_w = (m.min_toolbar_target_pt + m.space_lg).max(44.0);
    let single = layout_toolbar_action_galley(painter, tokens, label, 320.0, tokens.text_primary);
    let single_w = single.rect.width().ceil();
    if single_w <= 64.0 || label.split_whitespace().count() <= 1 {
        return (single_w + pad_x).max(min_tile_w);
    }
    let min_word_w = label
        .split_whitespace()
        .map(|word| layout_toolbar_action_galley(painter, tokens, word, 320.0, tokens.text_primary).rect.width().ceil())
        .fold(0.0_f32, f32::max);
    let min_text_w = min_word_w.max(52.0);
    let max_text_w = 180.0_f32.max(min_word_w);
    let mut text_w = (single_w * 0.56).clamp_or_lo(min_text_w, max_text_w);
    for _ in 0..16 {
        let galley = layout_toolbar_action_galley(painter, tokens, label, text_w, tokens.text_primary);
        let max_line_w = galley.rect.width().ceil();
        if galley.rows.len() <= 2 && !galley.elided && max_line_w <= text_w + 0.5 {
            return (text_w.max(max_line_w) + pad_x).max(min_tile_w);
        }
        text_w = if max_line_w > text_w + 0.5 { max_line_w.max(min_text_w) } else { text_w + m.space_sm };
        if text_w >= max_text_w {
            break;
        }
    }
    // Reserve room for the original label. The strip fitter can choose icon-only
    // when the complete label does not fit the width budget.
    let full = layout_toolbar_action_galley(painter, tokens, label, f32::INFINITY, tokens.text_primary);
    (full.rect.width().ceil() + pad_x).max(min_tile_w)
}

/// Render a vertical action-strip tile (`20 pt` icon above a 2-line wrapped **Small** label, or
/// icon-only fallback when `show_label == false`) through the shared `ui_kit` button family (`V5.7`, `V6.6`, `V8.1`).
pub fn toolbar_action_button(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: Option<&mut FrameInspectMeta>,
    spec: ToolbarActionSpec<'_>,
) -> (Option<Response>, bool) {
    let m = tokens.metrics;
    let tile_w = spec.width.max(m.min_toolbar_target_pt);
    let tile_h = spec.height.max(m.min_toolbar_target_pt);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(tile_w, tile_h), if spec.enabled { Sense::click() } else { Sense::hover() });
    let resp = if spec.enabled { resp } else { resp.on_hover_cursor(egui::CursorIcon::Default) };

    let (bg, mut stroke) = role_colors(
        tokens,
        spec.role,
        spec.selected,
        spec.enabled,
        spec.enabled && resp.hovered(),
        spec.enabled && resp.is_pointer_button_down_on(),
        ButtonBorder::None,
    );
    if spec.enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    // V6.6: nested hover/active corners inside the 8 pt action card (3 pt vertical inset -> 6 pt radius_md).
    let radius = nested_corner_radius(m.radius_lg, 3.0, tokens);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }

    let icon_fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.role == ButtonRole::Primary {
        tokens.on_accent
    } else if spec.role == ButtonRole::DestructiveSecondary {
        tokens.error
    } else if spec.selected {
        tokens.selected_accent_text()
    } else if resp.hovered() {
        tokens.text_strong
    } else {
        tokens.icon
    };
    let text_fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.role == ButtonRole::Primary {
        tokens.on_accent
    } else if spec.role == ButtonRole::DestructiveSecondary {
        tokens.error
    } else if spec.selected || resp.hovered() {
        tokens.text_strong
    } else {
        tokens.text_primary
    };

    let icon_pt = crate::icons::ICON_TOOLBAR_PT;
    let ellipsized = if spec.show_label {
        let icon_center = Pos2::new(rect.center().x, rect.top() + icon_pt * 0.5);
        let weight = if spec.selected { crate::icons::IconWeight::Fill } else { crate::icons::IconWeight::Regular };
        crate::icons::paint_icon_at(ui.painter(), icon_center, icon_pt, spec.icon, weight, icon_fg);

        let pad_x = m.space_md + m.space_xs;
        let text_max_w = (rect.width() - pad_x).max(m.min_toolbar_target_pt);
        let galley = layout_toolbar_action_galley(ui.painter(), tokens, spec.label, text_max_w, text_fg);
        let label_top = rect.top() + icon_pt + m.space_xxs;
        let label_h = (rect.bottom() - label_top).max(m.action_strip_label_line_h);
        let text_x = rect.center().x - galley.rect.center().x;
        let text_y = label_top + ((label_h - galley.rect.height()) * 0.5).max(0.0) - galley.rect.min.y;
        let elided = galley.elided;
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(Pos2::new(text_x, text_y), galley, text_fg);
        elided
    } else {
        let weight = if spec.selected { crate::icons::IconWeight::Fill } else { crate::icons::IconWeight::Regular };
        crate::icons::paint_icon_at(ui.painter(), rect.center(), icon_pt, spec.icon, weight, icon_fg);
        false
    };

    let btn_spec = ButtonSpec {
        widget_id: spec.widget_id,
        command_id: spec.command_id,
        shortcut: spec.shortcut,
        selected: spec.selected,
        enabled: spec.enabled,
        disabled_reason: spec.disabled_reason,
        tooltip: spec.tooltip,
        tooltip_title: spec.tooltip_title,
        action_rank: spec.action_rank,
        ..ButtonSpec::new(spec.label)
    };
    let tip_control_label = if spec.show_label { spec.label } else { "" };
    let resp = finalize_button_response(ui, tokens, meta, ButtonOutcome { rect, resp, spec: &btn_spec, tip_control_label, ellipsized });
    let clicked = spec.enabled && resp.clicked();
    (Some(resp), clicked)
}

struct ButtonOutcome<'a> {
    rect: Rect,
    resp: Response,
    spec: &'a ButtonSpec<'a>,
    tip_control_label: &'a str,
    ellipsized: bool,
}

fn finalize_button_response(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, outcome: ButtonOutcome<'_>) -> Response {
    let ButtonOutcome { rect, mut resp, spec, tip_control_label, ellipsized } = outcome;
    let a11y_label = spec.a11y_label_override.unwrap_or(spec.label).to_owned();
    let enabled = spec.enabled;
    let selected = spec.selected;
    let a11y_role = spec.a11y_role;
    if spec.a11y_selectable {
        resp.widget_info(move || WidgetInfo::selected(a11y_role, enabled, selected, a11y_label.clone()));
    } else {
        resp.widget_info(move || WidgetInfo::labeled(a11y_role, enabled, a11y_label.clone()));
    }

    resp = if let Some(spec_override) = spec.tooltip_override {
        show_tooltip_for_control_with_mode(&resp, tokens, tip_control_label, ellipsized, spec_override, spec.tooltip_mode)
    } else if spec.shortcut.is_some() || spec.tooltip_title.is_some() {
        let tip_title = spec.tooltip_title.unwrap_or(spec.label);
        let summary = spec.tooltip.map(str::trim).filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case(tip_title));
        let tip_spec = TooltipSpec {
            title: tip_title,
            shortcut: spec.shortcut,
            summary,
            disabled_reason: (!spec.enabled).then_some(spec.disabled_reason).flatten(),
        };
        show_tooltip_for_control_with_mode(&resp, tokens, tip_control_label, ellipsized, tip_spec, spec.tooltip_mode)
    } else if spec.domain_help {
        show_domain_help_tooltip(
            tokens,
            resp,
            ControlTooltipSpec {
                enabled: spec.enabled,
                disabled_reason: spec.disabled_reason,
                ellipsized,
                label: tip_control_label,
                custom_tip: spec.tooltip,
                mode: spec.tooltip_mode,
            },
        )
    } else {
        show_resolved_tooltip(
            tokens,
            resp,
            ControlTooltipSpec {
                enabled: spec.enabled,
                disabled_reason: spec.disabled_reason,
                ellipsized,
                label: tip_control_label,
                custom_tip: spec.tooltip,
                mode: spec.tooltip_mode,
            },
        )
    };

    if let Some(m) = meta
        && !spec.widget_id.is_empty()
    {
        let entry = FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: spec.role,
            label: spec.label,
            command_id: spec.command_id,
            value: spec.value.clone(),
            enabled: spec.enabled,
            disabled_reason: (!spec.enabled).then_some(spec.disabled_reason).flatten(),
            z_layer: spec.z_layer,
            ellipsized,
            full_label: ellipsized.then_some(spec.label),
        };
        if spec.clip_interact_to_viewport {
            m.record_response_with_unclipped(ui, &resp, rect, entry);
        } else if let Some(rank) = spec.action_rank {
            record_visible_viewport_ranked(ui, m, &resp, entry, rank);
        } else {
            record_visible_viewport(ui, m, &resp, entry);
        }
    }
    resp
}

/// Hover/press-aware wrapper around `egui::Button` that applies [`role_colors`] via scoped
/// `ui.visuals_mut().widgets` instead of static `.fill(...)` / `.stroke(...)` overrides.
pub struct StyledEguiButton<'a> {
    inner: egui::Button<'a>,
    role: ButtonRole,
    selected: bool,
    border: ButtonBorder,
    rest_bg_override: Option<Color32>,
}

impl<'a> StyledEguiButton<'a> {
    #[must_use]
    pub fn corner_radius(mut self, corner_radius: impl Into<CornerRadius>) -> Self {
        self.inner = self.inner.corner_radius(corner_radius);
        self
    }

    #[must_use]
    pub fn min_size(mut self, min_size: Vec2) -> Self {
        self.inner = self.inner.min_size(min_size);
        self
    }

    #[must_use]
    pub fn shortcut_text(mut self, shortcut_text: impl Into<egui::WidgetText>) -> Self {
        self.inner = self.inner.shortcut_text(shortcut_text);
        self
    }

    #[must_use]
    pub const fn border(mut self, border: ButtonBorder) -> Self {
        self.border = border;
        self
    }

    /// Override only the resting fill while preserving hover and press feedback.
    #[must_use]
    pub fn fill(mut self, fill: impl Into<Color32>) -> Self {
        self.rest_bg_override = Some(fill.into());
        self
    }
}

fn role_fg_color(tokens: &Tokens, role: ButtonRole, selected: bool, hovered: bool) -> Color32 {
    match role {
        ButtonRole::Primary => tokens.on_accent,
        ButtonRole::DestructiveSecondary => tokens.error,
        _ if selected || hovered => tokens.text_strong,
        _ => tokens.text_primary,
    }
}

impl egui::Widget for StyledEguiButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = Tokens::get(ui.ctx());
        let (default_rest_bg, rest_stroke) = role_colors(&t, self.role, self.selected, true, false, false, self.border);
        let rest_bg = self.rest_bg_override.unwrap_or(default_rest_bg);
        let (hover_bg, hover_stroke) = role_colors(&t, self.role, self.selected, true, true, false, self.border);
        let (active_bg, active_stroke) = role_colors(&t, self.role, self.selected, true, true, true, self.border);
        let (disabled_bg, disabled_stroke) = role_colors(&t, self.role, self.selected, false, false, false, self.border);
        let rest_fg = role_fg_color(&t, self.role, self.selected, false);
        let hover_fg = role_fg_color(&t, self.role, self.selected, true);

        let saved_widgets = ui.visuals().widgets.clone();
        let saved_disabled_alpha = ui.visuals().disabled_alpha;
        {
            let v = ui.visuals_mut();
            // `noninteractive.fg_stroke` already encodes `t.text_disabled`; avoid egui's extra 0.5× fade.
            v.disabled_alpha = 1.0;
            let w = &mut v.widgets;
            w.inactive.bg_fill = rest_bg;
            w.inactive.weak_bg_fill = rest_bg;
            w.inactive.bg_stroke = rest_stroke;
            w.inactive.fg_stroke = Stroke::new(1.0, rest_fg);

            w.hovered.bg_fill = hover_bg;
            w.hovered.weak_bg_fill = hover_bg;
            w.hovered.bg_stroke = hover_stroke;
            w.hovered.fg_stroke = Stroke::new(1.0, hover_fg);

            w.active.bg_fill = active_bg;
            w.active.weak_bg_fill = active_bg;
            w.active.bg_stroke = active_stroke;
            w.active.fg_stroke = Stroke::new(1.0, hover_fg);

            w.noninteractive.bg_fill = disabled_bg;
            w.noninteractive.weak_bg_fill = disabled_bg;
            w.noninteractive.bg_stroke = disabled_stroke;
            w.noninteractive.fg_stroke = Stroke::new(1.0, t.text_disabled);
        }
        let resp = ui.add(self.inner);
        ui.visuals_mut().widgets = saved_widgets;
        ui.visuals_mut().disabled_alpha = saved_disabled_alpha;
        resp
    }
}

/// Canonical `egui::Button` styled from [`Tokens`] and [`ButtonRole`] for inline `ui.add_enabled`
/// and `MenuBar` `.shortcut_text()` contexts (`docs/design-language.md` V6.3, §7).
pub fn egui_button<'a>(_ui: &Ui, text: impl Into<egui::WidgetText>, role: ButtonRole, selected: bool) -> StyledEguiButton<'a> {
    StyledEguiButton { inner: egui::Button::new(text), role, selected, border: ButtonBorder::None, rest_bg_override: None }
}
