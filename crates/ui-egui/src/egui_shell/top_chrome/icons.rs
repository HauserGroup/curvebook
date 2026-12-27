//! Top-chrome icon buttons, brand-home grid column, dividers, and custom vector icon painters.

use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::icons::{ICON_INLINE_PT, ICON_TOOLBAR_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_with_palette_at};
use crate::egui_shell::ui_kit::{InteractiveChromeSpec, TooltipSpec, paint_interactive_chrome_with_focus, show_tooltip};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::inspect::ZLayer;
use crate::menus::command_tooltip;
use crate::tr;

use super::dropdowns::{format_command_tooltip, resolve_command_shortcut_for_platform};
use super::modal_reason;
use super::right_group::localized_home_label;
use super::tier2_ribbon::paint_toolbar_caption;

pub(super) fn paint_bar_bottom_divider(ui: &egui::Ui, rect: Rect, tokens: &Tokens) {
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        rect.left(),
        rect.right(),
        rect.bottom(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
}

pub(super) fn paint_chevron_down(painter: &egui::Painter, center: Pos2, color: Color32, size: f32) {
    let half_w = size * 0.5;
    let half_h = size * 0.28;
    painter.line_segment([Pos2::new(center.x - half_w, center.y - half_h), Pos2::new(center.x, center.y + half_h)], Stroke::new(1.3, color));
    painter.line_segment([Pos2::new(center.x, center.y + half_h), Pos2::new(center.x + half_w, center.y - half_h)], Stroke::new(1.3, color));
}

/// Crisp, zero-width bottom-right corner pip (`◢`) marking pure dropdown/picker cells in the
/// Uniform 2×N Swiss Grid toolbar (`docs/design-language.md` V7.6, `R36.3`).
pub(super) fn paint_corner_pip(painter: &egui::Painter, rect: Rect, color: Color32) {
    let inset = 3.0_f32;
    let leg = 4.8_f32;
    let x1 = rect.right() - inset;
    let y1 = rect.bottom() - inset;
    let x0 = x1 - leg;
    let y0 = y1 - leg;
    painter.add(egui::Shape::convex_polygon(vec![Pos2::new(x1, y0), Pos2::new(x1, y1), Pos2::new(x0, y1)], color, Stroke::NONE));
}

pub(super) fn paint_band_divider(ui: &mut egui::Ui, tokens: &Tokens, height: f32, _meta: &mut FrameInspectMeta) {
    let m = tokens.metrics;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(m.space_lg, height), Sense::hover());
    crate::egui_shell::ui_kit::paint_vline_snapped(
        ui.painter(),
        rect.center().x,
        rect.top() + m.space_xxs,
        rect.bottom() - m.space_xxs,
        Stroke::new(m.stroke_thin_pt, tokens.divider),
    );
    #[cfg(any(test, feature = "test-support"))]
    _meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Divider { rect });
}

pub(super) fn paint_toolbar_divider(ui: &mut egui::Ui, tokens: &Tokens, height_pt: f32) {
    let div_w = tokens.metrics.space_md;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(div_w, height_pt), Sense::hover());
    let x = rect.center().x;
    let inset = tokens.metrics.space_xs;
    crate::egui_shell::ui_kit::paint_vline_snapped(
        ui.painter(),
        x,
        rect.top() + inset,
        rect.bottom() - inset,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BrandHomeGridAction {
    None,
    ToggleLauncher,
    OpenPreferences,
}

pub(super) fn render_brand_mark_cell(ui: &mut egui::Ui, app: &UiApp, tokens: &Tokens, cell: f32, enabled: bool, meta: &mut FrameInspectMeta) -> bool {
    let m = tokens.metrics;
    let about_label = tr(&app.locale, "menu.help.about");
    let (logo_rect, logo_resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
    let logo_resp = logo_resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    let logo_radius = crate::egui_shell::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
    paint_interactive_chrome_with_focus(
        ui,
        logo_rect,
        tokens,
        InteractiveChromeSpec {
            radius: logo_radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: logo_resp.hovered(),
            selected: false,
            pressed: logo_resp.is_pointer_button_down_on(),
            enabled,
        },
        logo_resp.has_focus(),
    );
    let logo_fg = if !enabled {
        tokens.text_disabled
    } else if logo_resp.hovered() {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let logo_icon_rect = Rect::from_center_size(logo_rect.center(), Vec2::splat(ICON_TOOLBAR_PT));
    let brand_pal = IconPalette::brand_duotone(tokens, logo_fg, enabled);
    paint_icon_with_palette_at(ui.painter(), logo_icon_rect.center(), logo_icon_rect.width(), IconId::CurveBookMark, IconWeight::Regular, brand_pal);
    let ak_about = about_label.to_owned();
    logo_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_about.clone()));
    let logo_resp = show_tooltip(
        &logo_resp,
        tokens,
        TooltipSpec {
            title: about_label,
            shortcut: None,
            summary: Some("Version, citation, GitHub, and contact"),
            disabled_reason: modal_reason(enabled),
        },
    );
    if logo_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &logo_resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.brand_mark",
                role: "button",
                label: about_label,
                command_id: Some("app.about"),
                value: None,
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    #[cfg(any(test, feature = "test-support"))]
    meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
        widget_id: String::from("toolbar.brand_mark"),
        rect: logo_rect,
        icon: logo_icon_rect,
        glyph: None,
    });
    logo_resp.clicked() && enabled
}

pub(super) fn render_brand_home_grid_column(
    ui: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    launcher_open: bool,
    enabled: bool,
    active_easter_egg: Option<crate::search_engine::SearchEasterEgg>,
    meta: &mut FrameInspectMeta,
) -> BrandHomeGridAction {
    let m = tokens.metrics;
    let cell = m.toolbar_cell_pt();
    let body_h = cell * 2.0 + m.space_xs;
    let full_h = m.toolbar_caption_pt() + m.space_xs + body_h;
    let home_label = localized_home_label(&app.locale);
    let caption_w = ui.painter().layout_no_wrap(home_label.to_owned(), FontId::proportional(m.font_ui_small_pt), tokens.text_muted).size().x;
    let col_w = cell.max(caption_w + m.space_xs * 2.0);
    let mut action = BrandHomeGridAction::None;

    ui.allocate_ui_with_layout(Vec2::new(col_w, full_h), egui::Layout::top_down(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.y = m.space_xs;
        let (cap_rect, _) = ui.allocate_exact_size(Vec2::new(col_w, m.toolbar_caption_pt()), Sense::hover());
        paint_toolbar_caption(ui, tokens, home_label, cap_rect);
        #[cfg(any(test, feature = "test-support"))]
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Caption { group_id: "toolbar.group.home", rect: cap_rect });

        // Uniform 1×2 Swiss Grid column (`V4.8`, `V8.1`, `R36.3`):
        // Row 1: Home / Welcome Hub (`toolbar.home`, 22 pt neutral House)
        // Row 2: Preferences / Settings (`toolbar.preferences`, 22 pt neutral Gear -> `app.preferences`)
        let radius = crate::egui_shell::ui_kit::nested_corner_radius(m.radius_lg, 2.0, tokens);
        let (home_rect, mut home_resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
        home_resp = home_resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        paint_interactive_chrome_with_focus(
            ui,
            home_rect,
            tokens,
            InteractiveChromeSpec {
                radius,
                base_bg: Color32::TRANSPARENT,
                base_border: None,
                hovered: home_resp.hovered(),
                selected: launcher_open,
                pressed: home_resp.is_pointer_button_down_on(),
                enabled,
            },
            home_resp.has_focus(),
        );
        let home_icon_rect = Rect::from_center_size(home_rect.center(), Vec2::splat(ICON_TOOLBAR_PT));
        if let Some(egg) = active_easter_egg {
            let cutout = if home_resp.is_pointer_button_down_on() {
                tokens.pressed_bg
            } else if launcher_open && !home_resp.hovered() {
                tokens.active_bg
            } else if home_resp.hovered() && enabled {
                tokens.hover_bg
            } else {
                tokens.surface_card
            };
            paint_easter_egg_home_icon(ui.painter(), home_icon_rect.center(), home_icon_rect.width(), egg, enabled, cutout, tokens);
        } else {
            let home_pal = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, enabled, false);
            let home_weight = if launcher_open && IconId::House.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
            paint_icon_with_palette_at(ui.painter(), home_icon_rect.center(), home_icon_rect.width(), IconId::House, home_weight, home_pal);
        }
        #[cfg(any(test, feature = "test-support"))]
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
            widget_id: String::from("toolbar.home"),
            rect: home_rect,
            icon: home_icon_rect,
            glyph: Some((IconId::House, ToolbarIconInk::Neutral)),
        });

        let ak_label = home_label.to_owned();
        home_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, launcher_open, ak_label.clone()));
        home_resp = show_tooltip(
            &home_resp,
            tokens,
            TooltipSpec {
                title: home_label,
                shortcut: None,
                summary: Some(tr(&app.locale, "tooltip.home.summary")),
                disabled_reason: modal_reason(enabled),
            },
        );
        if home_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
            meta.record_response(
                ui,
                &home_resp,
                FrameInspectEntryInput {
                    widget_id: "toolbar.home",
                    role: "button",
                    label: home_label,
                    command_id: None,
                    value: Some(json!(launcher_open)),
                    enabled,
                    disabled_reason: modal_reason(enabled),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
        }
        if home_resp.clicked() && enabled {
            action = BrandHomeGridAction::ToggleLauncher;
        }

        let prefs_open = app.egui_views.app_modals.preferences_open;
        let prefs_label = tr(&app.locale, "menu.edit.settings");
        let prefs_tip = command_tooltip(app, "app.preferences");
        let prefs_shortcut = resolve_command_shortcut_for_platform(app, "app.preferences", prefs_tip.as_ref());
        let prefs_summary = format_command_tooltip(prefs_tip.as_ref());
        let (prefs_rect, mut prefs_resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
        prefs_resp = prefs_resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        paint_interactive_chrome_with_focus(
            ui,
            prefs_rect,
            tokens,
            InteractiveChromeSpec {
                radius,
                base_bg: Color32::TRANSPARENT,
                base_border: None,
                hovered: prefs_resp.hovered(),
                selected: prefs_open,
                pressed: prefs_resp.is_pointer_button_down_on(),
                enabled,
            },
            prefs_resp.has_focus(),
        );
        let prefs_icon_rect = Rect::from_center_size(prefs_rect.center(), Vec2::splat(ICON_TOOLBAR_PT));
        let prefs_pal = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, enabled, false);
        let prefs_weight = if prefs_open && IconId::Gear.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
        paint_icon_with_palette_at(ui.painter(), prefs_icon_rect.center(), prefs_icon_rect.width(), IconId::Gear, prefs_weight, prefs_pal);
        #[cfg(any(test, feature = "test-support"))]
        meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
            widget_id: String::from("toolbar.preferences"),
            rect: prefs_rect,
            icon: prefs_icon_rect,
            glyph: Some((IconId::Gear, ToolbarIconInk::Neutral)),
        });

        let ak_prefs = prefs_label.to_owned();
        prefs_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, prefs_open, ak_prefs.clone()));
        prefs_resp = show_tooltip(
            &prefs_resp,
            tokens,
            TooltipSpec {
                title: prefs_label,
                shortcut: (!prefs_shortcut.is_empty()).then_some(prefs_shortcut.as_str()),
                summary: (!prefs_summary.is_empty()).then_some(prefs_summary.as_str()),
                disabled_reason: modal_reason(enabled),
            },
        );
        if prefs_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
            meta.record_response(
                ui,
                &prefs_resp,
                FrameInspectEntryInput {
                    widget_id: "toolbar.preferences",
                    role: "button",
                    label: prefs_label,
                    command_id: Some("app.preferences"),
                    value: Some(json!(prefs_open)),
                    enabled,
                    disabled_reason: modal_reason(enabled),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
        }
        if prefs_resp.clicked() && enabled {
            action = BrandHomeGridAction::OpenPreferences;
        }
    });
    action
}

pub(super) struct BrandHomeButtonSpec {
    pub(super) launcher_open: bool,
    pub(super) enabled: bool,
    pub(super) tile_h: f32,
    pub(super) active_easter_egg: Option<crate::search_engine::SearchEasterEgg>,
}

pub(super) fn render_brand_home_button(
    ui: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: BrandHomeButtonSpec,
) -> egui::Response {
    let BrandHomeButtonSpec { launcher_open, enabled, tile_h, active_easter_egg } = spec;
    let home_label = localized_home_label(&app.locale);
    let mark_size = crate::egui_shell::brand::TOOLBAR_MARK_SIZE;
    let btn_size = Vec2::new(mark_size.x + tokens.metrics.space_md, tile_h);
    let (rect, mut resp) = ui.allocate_exact_size(btn_size, if enabled { Sense::click() } else { Sense::hover() });
    resp = resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    let radius = crate::egui_shell::ui_kit::nested_corner_radius(tokens.metrics.radius_lg, 3.0, tokens);
    paint_interactive_chrome_with_focus(
        ui,
        rect,
        tokens,
        InteractiveChromeSpec {
            radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected: launcher_open,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
        resp.has_focus(),
    );

    let fg = if !enabled {
        tokens.text_disabled
    } else if launcher_open {
        tokens.selected_accent_text()
    } else if resp.hovered() {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let icon_pt = (tile_h - tokens.metrics.space_xs).clamp_or_lo(ICON_TOOLBAR_PT, 30.0);
    if let Some(egg) = active_easter_egg {
        let cutout = if resp.is_pointer_button_down_on() {
            tokens.pressed_bg
        } else if launcher_open && !resp.hovered() {
            tokens.active_bg
        } else if resp.hovered() && enabled {
            tokens.hover_bg
        } else {
            tokens.surface_card
        };
        paint_easter_egg_home_icon(ui.painter(), rect.center(), icon_pt, egg, enabled, cutout, tokens);
    } else {
        let brand_pal = IconPalette::brand_duotone(tokens, fg, enabled);
        paint_icon_with_palette_at(ui.painter(), rect.center(), icon_pt, IconId::CurveBookMark, IconWeight::Regular, brand_pal);
    }

    let ak_label = home_label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, launcher_open, ak_label.clone()));
    resp = show_tooltip(
        &resp,
        tokens,
        TooltipSpec {
            title: home_label,
            shortcut: None,
            summary: Some(tr(&app.locale, "tooltip.home.summary")),
            disabled_reason: modal_reason(enabled),
        },
    );

    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.home",
                role: "button",
                label: home_label,
                command_id: None,
                value: Some(json!(launcher_open)),
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    resp
}

pub(super) struct SplitIconSpec<'a> {
    pub(super) shortcut: Option<&'a str>,
    pub(super) summary: &'a str,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) disabled_reason: Option<&'a str>,
    pub(super) in_grid: bool,
}

struct GridUtilityIconSpec<'a> {
    rect: Rect,
    widget_id: &'a str,
    icon_id: IconId,
    selected: bool,
    enabled: bool,
    in_grid: bool,
    icon_size_pt: f32,
}

fn paint_grid_utility_icon(ui: &egui::Ui, tokens: &Tokens, _meta: &mut FrameInspectMeta, spec: GridUtilityIconSpec<'_>) {
    let GridUtilityIconSpec { rect, widget_id: _widget_id, icon_id, selected, enabled, in_grid: _in_grid, icon_size_pt } = spec;
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(icon_size_pt));
    let palette = IconPalette::toolbar_solid(tokens, ToolbarIconInk::Neutral, enabled, false);
    let weight = if selected && icon_id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
    paint_icon_with_palette_at(ui.painter(), icon.center(), icon.width(), icon_id, weight, palette);
    #[cfg(any(test, feature = "test-support"))]
    if _in_grid {
        _meta.toolbar_grid.push(crate::egui_shell::frame_meta::ToolbarGridMark::Cell {
            widget_id: _widget_id.to_owned(),
            rect,
            icon,
            glyph: Some((icon_id, ToolbarIconInk::Neutral)),
        });
    }
}

pub(super) fn render_split_icon_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: SplitIconSpec<'_>) -> egui::Response {
    let SplitIconSpec { shortcut, summary, selected, enabled, disabled_reason, in_grid } = spec;
    let label = "Split";
    let cell = if in_grid { tokens.metrics.toolbar_cell_pt() } else { tokens.metrics.min_toolbar_target_pt };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
    if !enabled {
        resp = resp.on_hover_cursor(egui::CursorIcon::Default);
    }
    let radius = CornerRadius::same(tokens.metrics.radius_md);
    paint_interactive_chrome_with_focus(
        ui,
        rect,
        tokens,
        InteractiveChromeSpec {
            radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
        resp.has_focus(),
    );
    let icon_pt = if in_grid { ICON_TOOLBAR_PT } else { ICON_INLINE_PT };
    paint_grid_utility_icon(
        ui,
        tokens,
        meta,
        GridUtilityIconSpec {
            rect,
            widget_id: "toolbar.split",
            icon_id: IconId::SquareSplitHorizontal,
            selected,
            enabled,
            in_grid,
            icon_size_pt: icon_pt,
        },
    );

    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label.to_owned()));
    let resp =
        show_tooltip(&resp, tokens, TooltipSpec { title: label, shortcut, summary: (!summary.is_empty()).then_some(summary), disabled_reason });
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.split",
                role: "button",
                label,
                command_id: Some("ui.split.toggle"),
                value: Some(json!(selected)),
                enabled,
                disabled_reason,
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    resp
}

pub(super) struct CommandPaletteIconSpec<'a> {
    pub(super) label: &'a str,
    pub(super) shortcut: &'a str,
    pub(super) summary: &'a str,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) in_grid: bool,
}

pub(super) fn render_command_palette_icon_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: CommandPaletteIconSpec<'_>,
) -> egui::Response {
    let CommandPaletteIconSpec { label, shortcut, summary, selected, enabled, in_grid } = spec;
    let cell = if in_grid { tokens.metrics.toolbar_cell_pt() } else { tokens.metrics.min_toolbar_target_pt };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), if enabled { Sense::click() } else { Sense::hover() });
    let radius = CornerRadius::same(tokens.metrics.radius_md);
    paint_interactive_chrome_with_focus(
        ui,
        rect,
        tokens,
        InteractiveChromeSpec {
            radius,
            base_bg: Color32::TRANSPARENT,
            base_border: None,
            hovered: resp.hovered(),
            selected,
            pressed: resp.is_pointer_button_down_on(),
            enabled,
        },
        resp.has_focus(),
    );
    let icon_pt = if in_grid { ICON_TOOLBAR_PT } else { ICON_INLINE_PT };
    paint_grid_utility_icon(
        ui,
        tokens,
        meta,
        GridUtilityIconSpec {
            rect,
            widget_id: "toolbar.command_palette",
            icon_id: IconId::MagnifyingGlass,
            selected,
            enabled,
            in_grid,
            icon_size_pt: icon_pt,
        },
    );

    let ak_label = label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, ak_label.clone()));
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: "toolbar.command_palette",
                role: "button",
                label,
                command_id: Some("ui.palette.open"),
                value: Some(json!(selected)),
                enabled,
                disabled_reason: modal_reason(enabled),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
    show_tooltip(
        &resp,
        tokens,
        TooltipSpec {
            title: label,
            shortcut: (!shortcut.is_empty()).then_some(shortcut),
            summary: (!summary.is_empty()).then_some(summary),
            disabled_reason: modal_reason(enabled),
        },
    )
}

fn paint_easter_egg_home_icon(
    painter: &egui::Painter,
    center: Pos2,
    size_pt: f32,
    egg: crate::search_engine::SearchEasterEgg,
    enabled: bool,
    cutout: Color32,
    tokens: &Tokens,
) {
    let dim = |c: Color32| if enabled { c } else { c.gamma_multiply(crate::egui_shell::icons::toolbar_disabled_alpha(tokens.mode)) };
    let r = size_pt * 0.44;
    let p = |dx: f32, dy: f32| Pos2::new(center.x + dx * r, center.y + dy * r);
    match egg {
        crate::search_engine::SearchEasterEgg::ConferencePizza => {
            let ink = dim(tokens.icon_ink_orange);
            painter.add(egui::Shape::convex_polygon(vec![p(-0.85, 0.85), p(-0.25, -0.85), p(0.85, 0.25)], ink, Stroke::NONE));
            painter.line_segment([p(-0.28, -0.88), p(0.88, 0.28)], Stroke::new((size_pt * 0.14).max(2.0), dim(tokens.icon_ink_red)));
            painter.circle_filled(p(-0.10, -0.05), (r * 0.19).max(1.2), cutout);
            painter.circle_filled(p(0.25, 0.28), (r * 0.16).max(1.1), cutout);
            painter.circle_filled(p(-0.36, 0.36), (r * 0.15).max(1.0), cutout);
        }
        crate::search_engine::SearchEasterEgg::GrantFunding => {
            let ink = dim(tokens.icon_ink_orange);
            painter.circle_filled(center, r * 0.92, ink);
            painter.circle_stroke(center, r * 0.66, Stroke::new(1.1, cutout));
            painter.add(egui::Shape::convex_polygon(vec![p(0.0, -0.40), p(0.32, 0.0), p(0.0, 0.40), p(-0.32, 0.0)], cutout, Stroke::NONE));
        }
        crate::search_engine::SearchEasterEgg::LogTransformedAxes => {
            let ink = dim(tokens.icon_ink_cyan);
            painter.add(egui::Shape::convex_polygon(vec![p(0.0, -0.95), p(0.68, -0.05), p(-0.68, -0.05)], ink, Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(vec![p(0.0, -0.45), p(0.85, 0.50), p(-0.85, 0.50)], ink, Stroke::NONE));
            let trunk = Rect::from_min_max(p(-0.20, 0.48), p(0.20, 0.95));
            painter.rect_filled(trunk, 1.0, ink);
        }
        crate::search_engine::SearchEasterEgg::DegreesOfFreedom => {
            let ink = dim(tokens.icon_ink_purple);
            painter.add(egui::Shape::convex_polygon(
                vec![p(-0.88, 0.55), p(-0.62, -0.42), p(0.05, -0.82), p(0.72, -0.30), p(0.90, 0.55), p(0.32, 0.80), p(-0.45, 0.80)],
                ink,
                Stroke::NONE,
            ));
            painter.line_segment([p(-0.42, -0.22), p(0.05, -0.52)], Stroke::new(1.2, cutout));
            painter.line_segment([p(0.05, -0.52), p(0.32, 0.12)], Stroke::new(1.2, cutout));
        }
    }
}
