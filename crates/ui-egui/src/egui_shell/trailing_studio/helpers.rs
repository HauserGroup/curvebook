//! Shared widget primitives, localization titles, and collapsed-rail renderer for the Trailing Studio Dock.

use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use egui::{Color32, Pos2, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, is_rtl_locale, tr};
use crate::inspect::ZLayer;

use super::{PendingStudioEditOp, StudioContextSurface, TrailingStudioContext, TrailingStudioEguiState};

pub(super) const STUDIO_INNER_PAD: f32 = 8.0;
pub(super) const SCROLL_BAR_RESERVE_PT: f32 = 16.0;
pub(super) const SECTION_BTN_H: f32 = 24.0;

pub(super) struct StudioChipSpec<'a> {
    pub(super) label: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) max_w: f32,
    pub(super) selected: bool,
    /// When `true` (pick-one option, `C5`), clicking while already `selected` reports no click.
    pub(super) pick_one: bool,
    pub(super) enabled: bool,
    pub(super) border_override: Option<Color32>,
    pub(super) widget_id: &'a str,
    pub(super) role: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) disabled_reason: Option<&'a str>,
}

impl<'a> StudioChipSpec<'a> {
    pub(super) const fn new(widget_id: &'a str, label: &'a str, tooltip: &'a str, max_w: f32, enabled: bool) -> Self {
        Self {
            label,
            tooltip,
            max_w,
            selected: false,
            pick_one: false,
            enabled,
            border_override: None,
            widget_id,
            role: "button",
            command_id: None,
            disabled_reason: None,
        }
    }

    pub(super) const fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub(super) const fn with_pick_one(mut self, pick_one: bool) -> Self {
        self.pick_one = pick_one;
        self
    }

    pub(super) const fn with_border(mut self, border: Option<Color32>) -> Self {
        self.border_override = border;
        self
    }

    pub(super) const fn with_role(mut self, role: &'a str) -> Self {
        self.role = role;
        self
    }

    pub(super) const fn with_command_id(mut self, command_id: Option<&'a str>) -> Self {
        self.command_id = command_id;
        self
    }

    pub(super) const fn with_disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

pub(super) fn studio_chip(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: &StudioChipSpec<'_>) -> bool {
    studio_chip_with_shortcut(ui, tokens, meta, spec, None)
}

pub(super) fn studio_chip_with_shortcut(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioChipSpec<'_>,
    shortcut: Option<&str>,
) -> bool {
    studio_chip_inner(ui, tokens, meta, spec, shortcut, None)
}

fn studio_chip_inner(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioChipSpec<'_>,
    shortcut: Option<&str>,
    tooltip_title: Option<&str>,
) -> bool {
    let ak_role = match spec.role {
        "tab" => egui::Role::Tab,
        "text" => egui::Role::Label,
        _ => egui::Role::Button,
    };
    let tip_override = shortcut.map(|sc| {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(tooltip_title.unwrap_or(spec.label)).with_shortcut(sc);
        if !spec.tooltip.trim().is_empty() {
            if tooltip_title.is_none() && spec.label.chars().count() <= 2 {
                tip.title = spec.tooltip;
            } else {
                tip = tip.with_summary(spec.tooltip);
            }
        }
        if !spec.enabled
            && let Some(reason) = spec.disabled_reason
        {
            tip = tip.with_disabled_reason(reason);
        }
        tip
    });
    let role = if spec.selected { crate::egui_shell::ui_kit::ButtonRole::Toggle } else { crate::egui_shell::ui_kit::ButtonRole::Ghost };
    let (_, clicked) = crate::egui_shell::ui_kit::button(
        ui,
        tokens,
        Some(meta),
        role,
        crate::egui_shell::ui_kit::ButtonSpec {
            widget_id: spec.widget_id,
            role: spec.role,
            a11y_role: ak_role,
            tooltip_title,
            tooltip: (!spec.tooltip.is_empty()).then_some(spec.tooltip),
            command_id: spec.command_id,
            width: crate::egui_shell::ui_kit::ButtonWidth::FitText { min_w: 24.0_f32.min(spec.max_w), max_w: spec.max_w.max(24.0), pad_x: 14.0 },
            height: SECTION_BTN_H,
            text_align: crate::egui_shell::ui_kit::ButtonTextAlign::Left(7.0),
            break_anywhere: true,
            selected: spec.selected,
            enabled: spec.enabled,
            border_override: spec.border_override,
            value: Some(json!({ "selected": spec.selected })),
            disabled_reason: spec.disabled_reason,
            clip_interact_to_viewport: true,
            tooltip_override: tip_override,
            ..crate::egui_shell::ui_kit::ButtonSpec::new(spec.label)
        },
    );
    clicked && !(spec.pick_one && spec.selected)
}

pub(super) struct StudioButtonSpec<'a> {
    pub(super) label: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) selected: bool,
    /// When `true` (pick-one option, `C5`), clicking while already `selected` reports no click.
    pub(super) pick_one: bool,
    pub(super) enabled: bool,
    pub(super) primary: bool,
    pub(super) widget_id: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) disabled_reason: Option<&'a str>,
}

impl<'a> StudioButtonSpec<'a> {
    pub(super) const fn new(widget_id: &'a str, label: &'a str, tooltip: &'a str, enabled: bool) -> Self {
        Self { label, tooltip, selected: false, pick_one: false, enabled, primary: false, widget_id, command_id: None, disabled_reason: None }
    }

    pub(super) const fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub(super) const fn with_pick_one(mut self, pick_one: bool) -> Self {
        self.pick_one = pick_one;
        self
    }

    pub(super) const fn with_primary(mut self, primary: bool) -> Self {
        self.primary = primary;
        self
    }

    pub(super) const fn with_command_id(mut self, command_id: Option<&'a str>) -> Self {
        self.command_id = command_id;
        self
    }

    pub(super) const fn with_disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

pub(super) fn studio_full_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: &StudioButtonSpec<'_>) -> bool {
    studio_sized_button(ui, tokens, meta, ui.available_width().max(48.0), spec)
}

pub(super) fn studio_full_button_with_shortcut(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioButtonSpec<'_>,
    shortcut: Option<&str>,
) -> bool {
    studio_sized_button_with_shortcut(ui, tokens, meta, ui.available_width().max(48.0), spec, shortcut)
}

pub(super) fn studio_sized_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, width: f32, spec: &StudioButtonSpec<'_>) -> bool {
    studio_sized_button_with_shortcut(ui, tokens, meta, width, spec, None)
}

pub(super) fn studio_sized_button_with_shortcut(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    width: f32,
    spec: &StudioButtonSpec<'_>,
    shortcut: Option<&str>,
) -> bool {
    let tip_override = shortcut.map(|sc| {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.label).with_shortcut(sc);
        if !spec.tooltip.trim().is_empty() && !spec.tooltip.trim().eq_ignore_ascii_case(spec.label.trim()) {
            tip = tip.with_summary(spec.tooltip);
        }
        if !spec.enabled
            && let Some(reason) = spec.disabled_reason
        {
            tip = tip.with_disabled_reason(reason);
        }
        tip
    });
    let role = if spec.primary {
        crate::egui_shell::ui_kit::ButtonRole::Primary
    } else if spec.selected {
        crate::egui_shell::ui_kit::ButtonRole::Toggle
    } else {
        crate::egui_shell::ui_kit::ButtonRole::Secondary
    };
    let border_override = if !spec.primary && !spec.selected { Some(tokens.divider) } else { None };
    let (resp, clicked) = crate::egui_shell::ui_kit::button(
        ui,
        tokens,
        Some(meta),
        role,
        crate::egui_shell::ui_kit::ButtonSpec {
            widget_id: spec.widget_id,
            tooltip: (!spec.tooltip.is_empty()).then_some(spec.tooltip),
            command_id: spec.command_id,
            width: crate::egui_shell::ui_kit::ButtonWidth::Fixed(width.max(48.0)),
            height: SECTION_BTN_H,
            break_anywhere: true,
            selected: spec.selected,
            enabled: spec.enabled,
            border_override,
            value: Some(json!({ "selected": spec.selected })),
            disabled_reason: spec.disabled_reason,
            clip_interact_to_viewport: true,
            tooltip_override: tip_override,
            ..crate::egui_shell::ui_kit::ButtonSpec::new(spec.label)
        },
    );
    if !spec.enabled
        && !spec.primary
        && !spec.selected
        && let Some(r) = resp
        && ui.is_rect_visible(r.rect)
    {
        ui.painter().rect_stroke(
            r.rect,
            egui::CornerRadius::same(tokens.metrics.radius_md),
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
            StrokeKind::Inside,
        );
    }
    clicked && !(spec.pick_one && spec.selected)
}

pub(super) fn surface_localized_title(locale: &str, surface: StudioContextSurface) -> &'static str {
    match surface {
        StudioContextSurface::MultipleVariablesFormula => tr(locale, "mv.editor_btn"),
        StudioContextSurface::TableSelection => tr(locale, "inspector.surface.table_selection"),
        StudioContextSurface::MetadataHooks => tr(locale, "inspector.surface.metadata_hooks"),
        StudioContextSurface::ResultsInterpret => tr(locale, "results.interpret"),
        StudioContextSurface::GraphInspector => tr(locale, "inspector.surface.graph_inspector"),
        StudioContextSurface::DataPointDrillBack => tr(locale, "inspector.section.drill_back"),
        StudioContextSurface::PageLayoutComposer => tr(locale, "cmd.ui.layout.composer.open"),
    }
}

fn render_passive_collapsed_rail_badge(ui: &mut egui::Ui, tokens: &Tokens, icon: crate::egui_shell::icons::IconId) {
    let sz = tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(sz), Sense::hover());
    if ui.is_rect_visible(rect) {
        let stroke = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider)
        } else {
            Stroke::NONE
        };
        crate::egui_shell::ui_kit::paint_rect_snapped(
            ui.painter(),
            rect,
            egui::CornerRadius::same(tokens.metrics.radius_md),
            Color32::TRANSPARENT,
            stroke,
            StrokeKind::Inside,
        );
        crate::egui_shell::icons::paint_icon_at(
            ui.painter(),
            rect.center(),
            crate::egui_shell::icons::ICON_INLINE_PT,
            icon,
            crate::egui_shell::icons::IconWeight::Regular,
            tokens.text_disabled,
        );
    }
}

pub(super) fn render_collapsed_rail(
    ui: &mut egui::Ui,
    app: &UiApp,
    tokens: &Tokens,
    surface: StudioContextSurface,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    use crate::egui_shell::icons::{ICON_INLINE_PT, IconId, IconPalette, IconWeight, ToolbarIconInk, paint_icon_at, paint_icon_with_palette_at};
    use crate::egui_shell::ui_kit::{InteractiveChromeSpec, TooltipSpec, paint_interactive_chrome, show_tooltip};

    let locale = &tokens.locale;
    let expand_sc = super::studio_toggle_shortcut(app);
    let rail_btn_sz = tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs;
    let disabled_reason = (!enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active"));

    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = tokens.metrics.space_xs;
        let expand_icon = if is_rtl_locale(locale) { IconId::CaretDoubleRight } else { IconId::CaretDoubleLeft };
        let expand_tip = tr(locale, "studio.tip.expand_studio");
        let (exp_rect, mut exp_resp) = ui.allocate_exact_size(Vec2::splat(rail_btn_sz), if enabled { Sense::click() } else { Sense::hover() });
        paint_interactive_chrome(
            ui,
            exp_rect,
            tokens,
            InteractiveChromeSpec {
                radius: egui::CornerRadius::same(tokens.metrics.radius_md),
                base_bg: tokens.surface_card,
                base_border: Some(tokens.button_border),
                hovered: exp_resp.hovered(),
                selected: false,
                pressed: exp_resp.is_pointer_button_down_on(),
                enabled,
            },
        );
        paint_icon_at(
            ui.painter(),
            exp_rect.center(),
            ICON_INLINE_PT,
            expand_icon,
            IconWeight::Regular,
            if enabled { tokens.text_primary } else { tokens.text_disabled },
        );
        exp_resp = show_tooltip(&exp_resp, tokens, TooltipSpec { title: expand_tip, shortcut: expand_sc.as_deref(), summary: None, disabled_reason });
        let exp_a11y = expand_tip.to_owned();
        exp_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, exp_a11y.clone()));
        meta.record_response(
            ui,
            &exp_resp,
            crate::egui_shell::FrameInspectEntryInput {
                widget_id: "inspector.expand_rail",
                role: "button",
                label: expand_tip,
                command_id: Some("ui.inspector.toggle"),
                value: Some(json!({ "selected": false })),
                enabled,
                disabled_reason,
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
        if exp_resp.clicked() && enabled {
            intents.push(UiIntent::ToggleTrailingCollapsedRail);
        }

        widgets::divider(ui);

        let all_surfaces = [
            StudioContextSurface::MultipleVariablesFormula,
            StudioContextSurface::TableSelection,
            StudioContextSurface::MetadataHooks,
            StudioContextSurface::ResultsInterpret,
            StudioContextSurface::GraphInspector,
            StudioContextSurface::DataPointDrillBack,
            StudioContextSurface::PageLayoutComposer,
        ];
        for ctx_surface in all_surfaces {
            if !enabled {
                // While a modal dialog scrim covers the workspace, omit behind-backdrop AccessKit `Tab`
                // nodes so foreground modal scrollbars cannot collide with occluded rail items.
                render_passive_collapsed_rail_badge(ui, tokens, ctx_surface.rail_icon());
                continue;
            }
            let active = ctx_surface == surface;
            let title = surface_localized_title(locale, ctx_surface);
            let wid = format!("inspector.rail.{}", ctx_surface.slug());
            let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(rail_btn_sz), Sense::click());
            paint_interactive_chrome(
                ui,
                rect,
                tokens,
                InteractiveChromeSpec {
                    radius: egui::CornerRadius::same(tokens.metrics.radius_md),
                    base_bg: Color32::TRANSPARENT,
                    base_border: None,
                    hovered: resp.hovered(),
                    selected: active,
                    pressed: resp.is_pointer_button_down_on(),
                    enabled,
                },
            );
            let icon_id = ctx_surface.rail_icon();
            let weight = if active && icon_id.has_fill() { IconWeight::Fill } else { IconWeight::Toolbar };
            let ink = match ctx_surface {
                StudioContextSurface::MultipleVariablesFormula | StudioContextSurface::TableSelection => ToolbarIconInk::Blue,
                StudioContextSurface::MetadataHooks => ToolbarIconInk::Cyan,
                StudioContextSurface::ResultsInterpret => ToolbarIconInk::Purple,
                StudioContextSurface::GraphInspector | StudioContextSurface::DataPointDrillBack | StudioContextSurface::PageLayoutComposer => {
                    ToolbarIconInk::Orange
                }
            };
            let palette = IconPalette::toolbar_solid(tokens, ink, enabled, false);
            paint_icon_with_palette_at(ui.painter(), rect.center(), ICON_INLINE_PT, icon_id, weight, palette);
            resp = show_tooltip(&resp, tokens, TooltipSpec::new(title));
            let a11y = title.to_owned();
            resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Tab, true, active, a11y.clone()));
            meta.record_response(
                ui,
                &resp,
                crate::egui_shell::FrameInspectEntryInput {
                    widget_id: &wid,
                    role: "tab",
                    label: title,
                    command_id: None,
                    value: Some(json!({ "selected": active })),
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
            if resp.clicked() {
                intents.push(UiIntent::ToggleTrailingCollapsedRail);
            }
        }
    });
}

pub(super) struct MediaControlsSpec<'a> {
    pub(super) prefix: &'a str,
    pub(super) sheet_id: &'a SheetId,
    pub(super) insert_cmd: &'a str,
    pub(super) idx_key: &'a str,
    pub(super) img_idx: Option<usize>,
    pub(super) table_idx: Option<usize>,
}

pub(super) fn render_canvas_media_buttons(
    ui: &mut egui::Ui,
    app: &UiApp,
    spec: MediaControlsSpec<'_>,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    ui.add_space(4.0);
    let grid_wid = format!("inspector.{}.grid_overlay", spec.prefix);
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(&grid_wid, tr(locale, "r13.canvas.grid_overlay"), app.canvas_dialogs.grid_overlay_visible, ctx_in.enabled)
            .with_tooltip(tr(locale, "studio.tip.media_grid_overlay")),
        |_| intents.push_ui("ui.gridOverlay.toggle", json!({})),
    );

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if studio_chip(
            ui,
            tokens,
            meta,
            &StudioChipSpec::new(
                &format!("inspector.{}.insert_image", spec.prefix),
                tr(locale, "r13.canvas.insert_image"),
                tr(locale, "studio.tip.media_insert_image"),
                116.0,
                ctx_in.enabled,
            )
            .with_command_id(Some(spec.insert_cmd)),
        ) {
            intents.push_engine(spec.insert_cmd, json!({ "sheet_id": spec.sheet_id.as_str() }));
        }
        if studio_chip(
            ui,
            tokens,
            meta,
            &StudioChipSpec::new(
                &format!("inspector.{}.paste_image", spec.prefix),
                tr(locale, "r13.canvas.paste_image"),
                tr(locale, "studio.tip.media_paste_image"),
                110.0,
                ctx_in.enabled,
            )
            .with_command_id(Some("edit.pasteImage")),
        ) {
            intents.push(UiIntent::PasteImageFromClipboard { target_sheet_id: spec.sheet_id.clone(), anchor_pt: None });
        }
    });

    if let Some(idx) = spec.img_idx {
        ui.add_space(4.0);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                &format!("inspector.{}.format_image", spec.prefix),
                tr(locale, "r13.canvas.format_image"),
                tr(locale, "studio.tip.media_format_image"),
                ctx_in.enabled,
            )
            .with_command_id(Some("ui.image.format.open")),
        ) {
            intents.push_ui("ui.image.format.open", json!({ "sheet_id": spec.sheet_id.as_str(), spec.idx_key: idx }));
        }
    }

    if let Some(idx) = spec.table_idx {
        ui.add_space(4.0);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                &format!("inspector.{}.format_embedded_table", spec.prefix),
                tr(locale, "r13.canvas.format_embedded_table"),
                tr(locale, "studio.tip.media_format_table"),
                ctx_in.enabled,
            )
            .with_command_id(Some("ui.embeddedTable.format.open")),
        ) {
            intents.push_ui("ui.embeddedTable.format.open", json!({ "sheet_id": spec.sheet_id.as_str(), spec.idx_key: idx }));
        }
    }
}

pub(super) fn format_localized_draft_f64(value: f64, preset: &LocalePreset) -> String {
    let normalized = if value == 0.0 { 0.0 } else { value };
    let text = format!("{normalized}");
    if preset.decimal_separator != '.' { text.replace('.', &preset.decimal_separator.to_string()) } else { text }
}

/// Token-styled collapsible section disclosure row with crisp `1.5 pt` vector chevron.
pub(super) fn studio_disclosure_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    open: bool,
    enabled: bool,
) -> bool {
    let m = tokens.metrics;
    let width = ui.available_width().max(48.0);
    let height = m.min_hit_target_pt;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + height <= vis_clip.top() {
        ui.allocate_space(Vec2::new(width, height));
        return false;
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let high_contrast = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
        let fill = if !enabled {
            Color32::TRANSPARENT
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if high_contrast { Stroke::new(m.stroke_thin_pt, tokens.divider) } else { Stroke::NONE };
        let r = egui::CornerRadius::same(m.radius_md);
        crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, r, fill, stroke, StrokeKind::Inside);

        let chev_cx = rect.left() + m.space_md;
        let chev_cy = rect.center().y;
        let chev_col = if enabled { tokens.text_muted } else { tokens.text_disabled };
        let chev_stroke = Stroke::new(m.stroke_thin_pt * 1.5, chev_col);
        if open {
            let p0 = Pos2::new(chev_cx - 3.5, chev_cy - 2.0);
            let p1 = Pos2::new(chev_cx, chev_cy + 2.0);
            let p2 = Pos2::new(chev_cx + 3.5, chev_cy - 2.0);
            ui.painter().line_segment([p0, p1], chev_stroke);
            ui.painter().line_segment([p1, p2], chev_stroke);
        } else {
            let p0 = Pos2::new(chev_cx - 2.0, chev_cy - 3.5);
            let p1 = Pos2::new(chev_cx + 2.0, chev_cy);
            let p2 = Pos2::new(chev_cx - 2.0, chev_cy + 3.5);
            ui.painter().line_segment([p0, p1], chev_stroke);
            ui.painter().line_segment([p1, p2], chev_stroke);
        }

        let fg = if enabled { tokens.text_strong } else { tokens.text_disabled };
        let text_x = rect.left() + m.space_xl + m.space_xs;
        let max_w = (rect.right() - text_x - m.space_sm).max(16.0);
        let (galley, _) =
            crate::egui_shell::ui_kit::elided_galley(ui.painter(), label, egui::FontId::proportional(m.font_ui_body_pt), fg, max_w, false);
        ui.painter().with_clip_rect(rect).galley(Pos2::new(text_x, rect.center().y - galley.size().y * 0.5), galley, fg);
    }

    let acc_lbl = label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, acc_lbl.clone()));
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &resp,
        widget_id,
        "button",
        label,
        None,
        Some(json!({ "expanded": open })),
        enabled,
        (!enabled).then_some(tr(tokens.locale, "studio.disabled.modal_dialog_active")),
    );
    enabled && resp.clicked()
}

pub(super) enum SeriesChipSwatch<'a> {
    Single(Color32),
    Multi(&'a [Color32]),
}

pub(super) struct StudioSeriesChipSpec<'a> {
    pub(super) label: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) max_w: f32,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) swatch: SeriesChipSwatch<'a>,
    pub(super) widget_id: &'a str,
}

/// Calm neutral series-target chip with painted colored dot(s) and accent-only active selection.
pub(super) fn studio_series_chip(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: &StudioSeriesChipSpec<'_>) -> bool {
    let m = tokens.metrics;
    let h = m.min_hit_target_pt;
    let pad_l = m.space_sm;
    let pad_r = m.space_sm;
    let dot_r = m.space_xs;
    let multi_r = 2.5_f32;
    let multi_step = multi_r * 2.0 + 1.5;
    let dot_area_w = match spec.swatch {
        SeriesChipSwatch::Single(_) => dot_r * 2.0 + m.space_xs,
        SeriesChipSwatch::Multi(colors) => {
            let n = colors.len().clamp_or_lo(1, 3) as f32;
            multi_r * 2.0 + (n - 1.0) * multi_step + m.space_xs
        }
    };
    let fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.selected {
        tokens.selected_accent_text()
    } else {
        tokens.text_primary
    };
    let font = egui::FontId::proportional(m.font_ui_body_pt);
    let max_text_w = (spec.max_w - pad_l - dot_area_w - pad_r).max(m.min_hit_target_pt);
    let (galley, ellipsized) = crate::egui_shell::ui_kit::elided_galley(ui.painter(), spec.label, font, fg, max_text_w, false);
    let w = (pad_l + dot_area_w + galley.size().x + pad_r).clamp_or_lo(m.min_hit_target_pt, spec.max_w.max(m.min_hit_target_pt));

    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + h <= vis_clip.top() {
        ui.allocate_space(Vec2::new(w, h));
        return false;
    }

    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, h), if spec.enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let fill = if !spec.enabled {
            Color32::TRANSPARENT
        } else if spec.selected {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            Stroke::new(m.stroke_thin_pt, if spec.selected { tokens.accent } else { tokens.divider })
        } else {
            Stroke::NONE
        };
        let r = egui::CornerRadius::same(m.radius_sm.max(4));
        if fill != Color32::TRANSPARENT || stroke != Stroke::NONE {
            crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), rect, r, fill, stroke, StrokeKind::Inside);
        }

        let cy = rect.center().y;
        let dot_ring = Stroke::new(m.stroke_thin_pt, if spec.enabled { tokens.border } else { tokens.divider });
        match spec.swatch {
            SeriesChipSwatch::Single(color) => {
                let cx = rect.left() + pad_l + dot_r;
                let fill_col = if spec.enabled { color } else { tokens.text_disabled };
                ui.painter().circle(Pos2::new(cx, cy), dot_r, fill_col, dot_ring);
            }
            SeriesChipSwatch::Multi(colors) => {
                let shown: &[Color32] = if colors.len() > 3 { &colors[..3] } else { colors };
                if shown.is_empty() {
                    let cx = rect.left() + pad_l + multi_r;
                    ui.painter().circle(Pos2::new(cx, cy), multi_r, tokens.accent, dot_ring);
                } else {
                    for (idx, &col) in shown.iter().enumerate() {
                        let cx = rect.left() + pad_l + multi_r + (idx as f32) * multi_step;
                        let fill_col = if spec.enabled { col } else { tokens.text_disabled };
                        ui.painter().circle_filled(Pos2::new(cx, cy), multi_r, fill_col);
                    }
                }
            }
        }

        let text_x = rect.left() + pad_l + dot_area_w;
        ui.painter().with_clip_rect(rect.shrink(m.space_xxs)).galley(Pos2::new(text_x, cy - galley.size().y * 0.5), galley, fg);
    }

    let acc_lbl = spec.label.to_owned();
    let en = spec.enabled;
    let sel = spec.selected;
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, en, sel, acc_lbl.clone()));
    if !spec.tooltip.is_empty() || ellipsized {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.label);
        if !spec.tooltip.is_empty() {
            tip = tip.with_summary(spec.tooltip);
        }
        resp = crate::egui_shell::ui_kit::show_tooltip_for_control(&resp, tokens, spec.label, ellipsized, tip);
    }
    FormCtx::workspace(ui, tokens, meta).record_visible_ellipsized(
        &resp,
        spec.widget_id,
        "button",
        spec.label,
        None,
        Some(json!({ "selected": spec.selected })),
        spec.enabled,
        (!spec.enabled).then_some(tr(tokens.locale, "studio.disabled.modal_dialog_active")),
        ellipsized,
    );
    spec.enabled && !spec.selected && resp.clicked()
}

pub(super) struct StudioPaletteTriggerSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) value_text: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) swatches: [Color32; 4],
    pub(super) open: bool,
    pub(super) enabled: bool,
}

/// Two-column Inspector Palette dropdown trigger with inline 4-color swatch strip and chevron.
pub(super) fn studio_palette_menu_trigger(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioPaletteTriggerSpec<'_>,
) -> (egui::Response, bool) {
    let m = tokens.metrics;
    let width = ui.available_width().max(96.0);
    let height = m.min_hit_target_pt;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if !spec.open && (row_top >= vis_clip.bottom() || row_top + height <= vis_clip.top()) {
        let (_, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        return (resp, false);
    }

    let clean_label = spec.label.trim_end_matches([':', '：', ' ']);
    let combined_label = format!("{clean_label}: {}", spec.value_text);
    let (label_w, trigger_w) = studio_two_col_widths(width, tokens);

    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let trigger_rect = egui::Rect::from_min_size(Pos2::new(row_rect.right() - trigger_w, row_rect.top()), Vec2::new(trigger_w, height));
    let resp = ui.interact(
        trigger_rect,
        ui.make_persistent_id(("egui_shell.studio_palette_menu_trigger", spec.widget_id)),
        if spec.enabled { Sense::click() } else { Sense::hover() },
    );

    if ui.is_rect_visible(row_rect) {
        let lbl_rect = egui::Rect::from_min_size(row_rect.min, Vec2::new(label_w, height));
        let lbl_fg = if spec.enabled { tokens.text_muted } else { tokens.text_disabled };
        let (lbl_galley, _) = crate::egui_shell::ui_kit::elided_galley(
            ui.painter(),
            clean_label,
            egui::FontId::proportional(m.font_ui_body_pt),
            lbl_fg,
            label_w,
            false,
        );
        ui.painter().with_clip_rect(lbl_rect).galley(Pos2::new(lbl_rect.left(), lbl_rect.center().y - lbl_galley.size().y * 0.5), lbl_galley, lbl_fg);

        let fill = if !spec.enabled {
            tokens.panel_bg
        } else if spec.open {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            tokens.input_bg
        };
        let border_col = if !spec.enabled {
            tokens.divider
        } else if spec.open {
            tokens.accent
        } else if resp.hovered() {
            tokens.border
        } else if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            tokens.input_border
        } else {
            tokens.divider
        };
        let r = egui::CornerRadius::same(m.radius_md);
        ui.painter().rect(trigger_rect, r, fill, Stroke::new(m.stroke_thin_pt, border_col), StrokeKind::Inside);

        let strip_cell_w = m.space_xs + 1.0;
        let strip_h = m.space_md + m.space_xxs;
        let strip_w = strip_cell_w * 4.0;
        let strip_min = Pos2::new(trigger_rect.left() + m.space_sm, trigger_rect.center().y - strip_h * 0.5);
        for (i, &sw) in spec.swatches.iter().enumerate() {
            let cell = egui::Rect::from_min_size(Pos2::new(strip_min.x + (i as f32) * strip_cell_w, strip_min.y), Vec2::new(strip_cell_w, strip_h));
            ui.painter().rect_filled(cell, egui::CornerRadius::ZERO, if spec.enabled { sw } else { tokens.text_disabled });
        }
        let strip_rect = egui::Rect::from_min_size(strip_min, Vec2::new(strip_w, strip_h));
        ui.painter().rect_stroke(
            strip_rect,
            egui::CornerRadius::same(m.radius_sm),
            Stroke::new(m.stroke_thin_pt, tokens.divider),
            StrokeKind::Inside,
        );

        let chev_x = trigger_rect.right() - m.space_md;
        let chev_y = trigger_rect.center().y;
        let chev_col = if spec.enabled { tokens.text_muted } else { tokens.text_disabled };
        let chev_stroke = Stroke::new(m.stroke_thin_pt * 1.5, chev_col);
        ui.painter().line_segment([Pos2::new(chev_x - 3.0, chev_y - 1.5), Pos2::new(chev_x, chev_y + 2.0)], chev_stroke);
        ui.painter().line_segment([Pos2::new(chev_x, chev_y + 2.0), Pos2::new(chev_x + 3.0, chev_y - 1.5)], chev_stroke);

        let cursor_x = strip_rect.right() + m.space_sm;
        let fg = if spec.enabled { tokens.text_primary } else { tokens.text_disabled };
        let text_max_w = (chev_x - m.space_sm - cursor_x).max(m.space_xl);
        let (galley, _) = crate::egui_shell::ui_kit::elided_galley(
            ui.painter(),
            spec.value_text,
            egui::FontId::proportional(m.font_ui_body_pt),
            fg,
            text_max_w,
            false,
        );
        ui.painter().with_clip_rect(trigger_rect).galley(Pos2::new(cursor_x, trigger_rect.center().y - galley.size().y * 0.5), galley, fg);
    }

    let acc_lbl = combined_label.clone();
    let en = spec.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, en, acc_lbl.clone()));
    let resp = if !spec.tooltip.is_empty() {
        crate::egui_shell::ui_kit::show_tooltip_for_control(
            &resp,
            tokens,
            &combined_label,
            false,
            crate::egui_shell::ui_kit::TooltipSpec::new(spec.label).with_summary(spec.tooltip),
        )
    } else {
        resp
    };
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &resp,
        spec.widget_id,
        "combobox",
        &combined_label,
        Some("graph.setSpec"),
        Some(json!(spec.value_text)),
        spec.enabled,
        (!spec.enabled).then_some(tr(tokens.locale, "studio.disabled.modal_dialog_active")),
    );
    let clicked = spec.enabled && resp.clicked();
    (resp, clicked)
}

pub(super) struct StudioMenuTriggerSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) value_text: &'a str,
    pub(super) is_mixed: bool,
    pub(super) tooltip: &'a str,
    pub(super) swatch: Option<Color32>,
    pub(super) open: bool,
    pub(super) enabled: bool,
    pub(super) command_id: Option<&'a str>,
}

/// Two-column Inspector property dropdown row (`24 pt` tall): muted label on the left,
/// input-styled dropdown trigger with optional color swatch and chevron flush right.
pub(super) fn studio_menu_trigger(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioMenuTriggerSpec<'_>,
) -> (egui::Response, bool) {
    let m = tokens.metrics;
    let width = ui.available_width().max(96.0);
    let height = m.min_hit_target_pt;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if !spec.open && (row_top >= vis_clip.bottom() || row_top + height <= vis_clip.top()) {
        let (_, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        return (resp, false);
    }

    let clean_label = spec.label.trim_end_matches([':', '：', ' ']);
    let combined_label = format!("{clean_label}: {}", spec.value_text);
    let has_label = !clean_label.is_empty();
    let (label_w, trigger_w) = if !has_label {
        (0.0, width)
    } else {
        let right = (width * 0.62).clamp_or_lo(m.min_hit_target_pt * 3.5, 160.0);
        let left = (width - right - m.space_sm).max(m.min_hit_target_pt * 2.0);
        (left, (width - left - m.space_sm).max(m.min_hit_target_pt * 3.0))
    };

    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let trigger_rect = if has_label {
        egui::Rect::from_min_size(Pos2::new(row_rect.right() - trigger_w, row_rect.top()), Vec2::new(trigger_w, height))
    } else {
        row_rect
    };
    let resp = ui.interact(
        trigger_rect,
        ui.make_persistent_id(("egui_shell.studio_menu_trigger", spec.widget_id)),
        if spec.enabled { Sense::click() } else { Sense::hover() },
    );

    if ui.is_rect_visible(row_rect) {
        if has_label {
            let lbl_rect = egui::Rect::from_min_size(row_rect.min, Vec2::new(label_w, height));
            let lbl_fg = if spec.enabled { tokens.text_muted } else { tokens.text_disabled };
            let (lbl_galley, _) = crate::egui_shell::ui_kit::elided_galley(
                ui.painter(),
                clean_label,
                egui::FontId::proportional(m.font_ui_body_pt),
                lbl_fg,
                label_w,
                false,
            );
            ui.painter().with_clip_rect(lbl_rect).galley(
                Pos2::new(lbl_rect.left(), lbl_rect.center().y - lbl_galley.size().y * 0.5),
                lbl_galley,
                lbl_fg,
            );
        }

        let fill = if !spec.enabled {
            tokens.panel_bg
        } else if spec.open {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            tokens.input_bg
        };
        let border_col = if !spec.enabled {
            tokens.divider
        } else if spec.open {
            tokens.accent
        } else if resp.hovered() {
            tokens.border
        } else if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            tokens.input_border
        } else {
            tokens.divider
        };
        let r = egui::CornerRadius::same(m.radius_md);
        ui.painter().rect(trigger_rect, r, fill, Stroke::new(m.stroke_thin_pt, border_col), StrokeKind::Inside);

        let mut cursor_x = trigger_rect.left() + m.space_sm;
        if let Some(sw) = spec.swatch {
            let sw_side = m.space_md + m.space_xs;
            let sw_rect = egui::Rect::from_min_size(Pos2::new(cursor_x, trigger_rect.center().y - sw_side * 0.5), Vec2::splat(sw_side));
            ui.painter().rect_filled(sw_rect, egui::CornerRadius::same(m.radius_sm), sw);
            ui.painter().rect_stroke(
                sw_rect,
                egui::CornerRadius::same(m.radius_sm),
                Stroke::new(m.stroke_thin_pt, tokens.border),
                StrokeKind::Inside,
            );
            cursor_x += sw_side + m.space_sm;
        }

        let chev_x = trigger_rect.right() - m.space_md;
        let chev_y = trigger_rect.center().y;
        let chev_col = if spec.enabled { tokens.text_muted } else { tokens.text_disabled };
        let chev_stroke = Stroke::new(m.stroke_thin_pt * 1.5, chev_col);
        ui.painter().line_segment([Pos2::new(chev_x - 3.0, chev_y - 1.5), Pos2::new(chev_x, chev_y + 2.0)], chev_stroke);
        ui.painter().line_segment([Pos2::new(chev_x, chev_y + 2.0), Pos2::new(chev_x + 3.0, chev_y - 1.5)], chev_stroke);

        let is_mixed = spec.is_mixed;
        let fg = if !spec.enabled {
            tokens.text_disabled
        } else if is_mixed {
            tokens.text_muted
        } else {
            tokens.text_primary
        };
        let text_max_w = (chev_x - m.space_sm - cursor_x).max(m.space_xl);
        let (galley, _) = crate::egui_shell::ui_kit::elided_galley(
            ui.painter(),
            spec.value_text,
            egui::FontId::proportional(m.font_ui_body_pt),
            fg,
            text_max_w,
            false,
        );
        ui.painter().with_clip_rect(trigger_rect).galley(Pos2::new(cursor_x, trigger_rect.center().y - galley.size().y * 0.5), galley, fg);
    }

    let acc_lbl = combined_label.clone();
    let en = spec.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, en, acc_lbl.clone()));
    let resp = if !spec.tooltip.is_empty() {
        crate::egui_shell::ui_kit::show_tooltip_for_control(
            &resp,
            tokens,
            &combined_label,
            false,
            crate::egui_shell::ui_kit::TooltipSpec::new(spec.label).with_summary(spec.tooltip),
        )
    } else {
        resp
    };
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &resp,
        spec.widget_id,
        "combobox",
        &combined_label,
        spec.command_id,
        Some(json!(spec.value_text)),
        spec.enabled,
        (!spec.enabled).then_some(tr(tokens.locale, "studio.disabled.modal_dialog_active")),
    );
    let clicked = spec.enabled && resp.clicked();
    (resp, clicked)
}

pub(super) struct StudioTextInputSpec<'a> {
    pub(super) id: egui::Id,
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) hint: &'a str,
    pub(super) width: f32,
    pub(super) enabled: bool,
}

/// Single-line `24 pt`-minimum text input recorded in `FrameInspectMeta` at `ZLayer::Workspace`.
pub(super) fn studio_text_input(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    text: &mut String,
    spec: &StudioTextInputSpec<'_>,
) -> egui::Response {
    let min_h = tokens.metrics.min_hit_target_pt;
    let w = spec.width.max(min_h);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    let is_focused = ui.ctx().memory(|m| m.has_focus(spec.id));
    if !is_focused && (row_top >= vis_clip.bottom() || row_top + min_h <= vis_clip.top()) {
        let (_, resp) = ui.allocate_exact_size(Vec2::new(w, min_h), Sense::hover());
        return resp;
    }
    let edit = crate::egui_shell::ui_kit::singleline_text_edit(text).id(spec.id).hint_text(spec.hint).desired_width(w).min_size(Vec2::new(w, min_h));
    let resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| ui.add_enabled(spec.enabled, edit));
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &resp,
        spec.widget_id,
        "textbox",
        spec.label,
        None,
        Some(json!(text.as_str())),
        spec.enabled,
        (!spec.enabled).then_some(tr(tokens.locale, "studio.disabled.modal_dialog_active")),
    );
    resp
}

pub(super) struct StudioLengthSpinnerSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) value_pt: f64,
    pub(super) min_pt: f64,
    pub(super) max_pt: f64,
    pub(super) step_pt: f64,
    pub(super) enabled: bool,
    pub(super) allow_unit_switch: bool,
}

/// Outcome reported by buffered Studio spinners (`R17.10`, `#125`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum StudioSpinnerOutcome {
    Idle,
    Pending(f64),
    Committed(f64),
    Cancelled,
}

/// Workspace-layer length spinner (`pt` / `mm` / `in`) with buffered keyboard arrow stepping.
pub(super) fn studio_length_spinner_pt(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioLengthSpinnerSpec<'_>,
    state: &mut ScrubUnitFieldState,
) -> StudioSpinnerOutcome {
    let unit = if spec.allow_unit_switch && state.unit.is_length() { state.unit } else { ScrubUnitKind::Points };
    if !spec.allow_unit_switch && state.unit != ScrubUnitKind::Points {
        state.unit = ScrubUnitKind::Points;
    }
    let disp_in = unit.from_points(spec.value_pt);
    let disp_min = unit.from_points(spec.min_pt);
    let disp_max = unit.from_points(spec.max_pt);
    let step_disp = unit.from_points(spec.step_pt).max(0.001);
    let dec = match unit {
        ScrubUnitKind::Millimeters => 2,
        ScrubUnitKind::Inches => 3,
        _ => 1,
    };
    let cfg = ScrubUnitFieldConfig {
        command_id: spec.command_id,
        step_per_pt: step_disp,
        decimals: dec,
        enabled: spec.enabled,
        disabled_reason: (!spec.enabled).then_some(tr(tokens.locale, "studio.disabled.modal_dialog_active")),
        allow_unit_switch: spec.allow_unit_switch,
        buffer_keyboard_steps: true,
        z_layer: ZLayer::Workspace,
        ..ScrubUnitFieldConfig::new(spec.widget_id, spec.label, disp_min, disp_max)
    };
    let out = render_scrub_unit_field(ui, disp_in, state, cfg, tokens, meta);
    let lo = spec.min_pt.min(spec.max_pt);
    let hi = spec.min_pt.max(spec.max_pt);
    if out.step_cancelled {
        StudioSpinnerOutcome::Cancelled
    } else if let Some(v) = out.committed_value {
        StudioSpinnerOutcome::Committed(out.display_unit.to_points(v).clamp_or_lo(lo, hi))
    } else if let Some(v) = out.pending_step_value {
        StudioSpinnerOutcome::Pending(out.display_unit.to_points(v).clamp_or_lo(lo, hi))
    } else {
        StudioSpinnerOutcome::Idle
    }
}

/// Workspace-layer dimensionless numeric spinner with buffered keyboard arrow stepping.
pub(super) fn studio_numeric_spinner(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    value: f64,
    state: &mut ScrubUnitFieldState,
    cfg: ScrubUnitFieldConfig<'_>,
) -> StudioSpinnerOutcome {
    let ws_cfg = ScrubUnitFieldConfig { buffer_keyboard_steps: true, z_layer: ZLayer::Workspace, ..cfg };
    let out = render_scrub_unit_field(ui, value, state, ws_cfg, tokens, meta);
    if out.step_cancelled {
        StudioSpinnerOutcome::Cancelled
    } else if let Some(v) = out.committed_value {
        StudioSpinnerOutcome::Committed(v)
    } else if let Some(v) = out.pending_step_value {
        StudioSpinnerOutcome::Pending(v)
    } else {
        StudioSpinnerOutcome::Idle
    }
}

pub(super) fn record_studio_error_label(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, widget_id: &str, text: &str) {
    let resp = ui.add(egui::Label::new(egui::RichText::new(text).color(tokens.link_red)).wrap());
    FormCtx::workspace(ui, tokens, meta).record_visible(&resp, widget_id, "text", text, None, None, true, None);
}

/// Shared right-column width matching `studio_menu_trigger` and `render_scrub_unit_field`.
pub(super) fn studio_two_col_widths(avail_w: f32, tokens: &Tokens) -> (f32, f32) {
    let m = tokens.metrics;
    let right = (avail_w * 0.62).clamp_or_lo(m.min_hit_target_pt * 3.5, 160.0);
    let left = (avail_w - right - m.space_sm).max(40.0);
    let final_right = (avail_w - left - m.space_sm).max(m.min_hit_target_pt * 3.0);
    (left, final_right)
}

/// Calm sentence-case section header with subtle hairline divider, harmonized with the Navigator.
pub(super) fn studio_section_header(ui: &mut egui::Ui, tokens: &Tokens, title: &str, meta_right: Option<&str>, top_divider: bool) {
    let m = tokens.metrics;
    if top_divider {
        let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(48.0), 9.0), Sense::hover());
        if ui.is_rect_visible(sep_rect) {
            let y = sep_rect.center().y;
            ui.painter().hline(sep_rect.x_range(), y, Stroke::new(m.stroke_thin_pt, tokens.divider));
        }
    }
    let clean_title = title.trim_end_matches([':', '：', ' ']);
    let font = egui::FontId::proportional(m.font_ui_small_pt);
    ui.horizontal(|row| {
        row.label(egui::RichText::new(clean_title).font(font.clone()).strong().color(tokens.text_primary));
        if let Some(meta_text) = meta_right {
            row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r| {
                r.label(egui::RichText::new(meta_text).size(m.font_ui_small_pt).color(tokens.text_muted));
            });
        }
    });
    ui.add_space(m.space_xxs);
}

/// Strict two-column property row: muted label on the left, aligned control region on the right.
pub(super) fn studio_two_col_row(ui: &mut egui::Ui, tokens: &Tokens, label: &str, enabled: bool, add_right: impl FnOnce(&mut egui::Ui, f32)) {
    let m = tokens.metrics;
    let avail_w = ui.available_width().max(96.0);
    let (label_w, right_w) = studio_two_col_widths(avail_w, tokens);
    let row_h = m.min_hit_target_pt;
    let clean_label = label.trim_end_matches([':', '：', ' ']);
    ui.allocate_ui_with_layout(Vec2::new(avail_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |row| {
        row.spacing_mut().item_spacing.x = 0.0;
        let (lbl_rect, _) = row.allocate_exact_size(Vec2::new(label_w, row_h), Sense::hover());
        if row.is_rect_visible(lbl_rect) {
            let fg = if enabled { tokens.text_muted } else { tokens.text_disabled };
            let (galley, _) = crate::egui_shell::ui_kit::elided_galley(
                row.painter(),
                clean_label,
                egui::FontId::proportional(m.font_ui_body_pt),
                fg,
                label_w,
                false,
            );
            row.painter().with_clip_rect(lbl_rect).galley(Pos2::new(lbl_rect.left(), lbl_rect.center().y - galley.size().y * 0.5), galley, fg);
        }
        row.add_space(m.space_sm);
        row.allocate_ui_with_layout(Vec2::new(right_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |right_ui| {
            right_ui.set_width(right_w);
            add_right(right_ui, right_w);
        });
    });
}

pub(super) struct StudioSegmentItem<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) tooltip_title: Option<&'a str>,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) role: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) disabled_reason: Option<&'a str>,
}

/// Recessed segmented control track with elevated active pill, full `FormCtx` + a11y recording.
pub(super) fn studio_segmented_bar(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    items: &[StudioSegmentItem<'_>],
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let m = tokens.metrics;
    let total_w = ui.available_width().max(64.0);
    let total_h = m.min_hit_target_pt + 2.0;
    let pad = 2.0_f32;
    let gap = 2.0_f32;
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
    if ui.is_rect_visible(track_rect) {
        let track_r = egui::CornerRadius::same(m.radius_md);
        let stroke =
            if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { Stroke::new(m.stroke_thin_pt, tokens.border) } else { Stroke::NONE };
        crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), track_rect, track_r, tokens.surface_recessed, stroke, StrokeKind::Inside);
    }

    let n = items.len() as f32;
    let inner_w = (total_w - pad * 2.0 - gap * (n - 1.0)).max(24.0);
    let cell_w = inner_w / n;
    let cell_h = (total_h - pad * 2.0).max(18.0);
    let cell_r = egui::CornerRadius::same(m.radius_sm.max(4));
    let mut clicked_idx = None;

    for (idx, item) in items.iter().enumerate() {
        let left = track_rect.left() + pad + (idx as f32) * (cell_w + gap);
        let cell_rect = egui::Rect::from_min_size(Pos2::new(left, track_rect.top() + pad), Vec2::new(cell_w, cell_h));
        let mut resp = ui.interact(
            cell_rect,
            ui.make_persistent_id(("egui_shell.studio_segmented_bar", item.widget_id)),
            if item.enabled { Sense::click() } else { Sense::hover() },
        );
        if ui.is_rect_visible(cell_rect) {
            let (bg, border) = if item.selected {
                let border_col = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.accent } else { tokens.divider };
                (tokens.input_bg, Stroke::new(m.stroke_thin_pt, border_col))
            } else if item.enabled && resp.hovered() {
                (tokens.hover_bg, Stroke::NONE)
            } else {
                (Color32::TRANSPARENT, Stroke::NONE)
            };
            if bg != Color32::TRANSPARENT || border != Stroke::NONE {
                crate::egui_shell::ui_kit::paint_rect_snapped(ui.painter(), cell_rect, cell_r, bg, border, StrokeKind::Inside);
            }
            let fg = if !item.enabled {
                tokens.text_disabled
            } else if item.selected {
                tokens.text_strong
            } else {
                tokens.text_muted
            };
            let font = egui::FontId::proportional(m.font_ui_small_pt.max(11.5));
            let (galley, _) = crate::egui_shell::ui_kit::elided_galley(ui.painter(), item.label, font, fg, (cell_w - 6.0).max(8.0), false);
            ui.painter().with_clip_rect(cell_rect).galley(
                Pos2::new(cell_rect.center().x - galley.size().x * 0.5, cell_rect.center().y - galley.size().y * 0.5),
                galley,
                fg,
            );
        }
        let ak_role = match item.role {
            "tab" => egui::Role::Tab,
            "radio" => egui::Role::RadioButton,
            _ => egui::Role::Button,
        };
        let acc_lbl = item.label.to_owned();
        let en = item.enabled;
        let sel = item.selected;
        resp.widget_info(move || egui::WidgetInfo::selected(ak_role, en, sel, acc_lbl.clone()));
        if !item.tooltip.is_empty() || item.disabled_reason.is_some() {
            let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(item.tooltip_title.unwrap_or(item.label));
            if !item.tooltip.is_empty() && !item.tooltip.eq_ignore_ascii_case(item.label) {
                tip = tip.with_summary(item.tooltip);
            }
            if !item.enabled
                && let Some(reason) = item.disabled_reason
            {
                tip = tip.with_disabled_reason(reason);
            }
            resp = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, tip);
        }
        FormCtx::workspace(ui, tokens, meta).record_visible(
            &resp,
            item.widget_id,
            item.role,
            item.label,
            item.command_id,
            Some(json!({ "selected": item.selected })),
            item.enabled,
            item.disabled_reason,
        );
        if item.enabled && !item.selected && resp.clicked() {
            clicked_idx = Some(idx);
        }
    }
    clicked_idx
}

pub(super) struct StudioStepperSpec<'a> {
    pub(super) value_text: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) dec_widget_id: &'a str,
    pub(super) inc_widget_id: &'a str,
    pub(super) can_dec: bool,
    pub(super) can_inc: bool,
    pub(super) dec_disabled_reason: Option<&'a str>,
    pub(super) inc_disabled_reason: Option<&'a str>,
    pub(super) command_id: Option<&'a str>,
}

/// Unified bordered `[ − | value | + ]` stepper control. Returns `(dec_clicked, inc_clicked)`.
pub(super) fn studio_stepper(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: &StudioStepperSpec<'_>) -> (bool, bool) {
    let m = tokens.metrics;
    let w = ui.available_width().max(84.0);
    let h = m.min_hit_target_pt;
    let btn_w = 26.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let dec_rect = egui::Rect::from_min_size(rect.min, Vec2::new(btn_w, h));
    let inc_rect = egui::Rect::from_min_size(Pos2::new(rect.right() - btn_w, rect.top()), Vec2::new(btn_w, h));
    let val_rect = egui::Rect::from_min_max(Pos2::new(dec_rect.right(), rect.top()), Pos2::new(inc_rect.left(), rect.bottom()));

    let mut dec_resp = ui.interact(
        dec_rect,
        ui.make_persistent_id(("egui_shell.studio_stepper", spec.dec_widget_id)),
        if spec.can_dec { Sense::click() } else { Sense::hover() },
    );
    let mut inc_resp = ui.interact(
        inc_rect,
        ui.make_persistent_id(("egui_shell.studio_stepper", spec.inc_widget_id)),
        if spec.can_inc { Sense::click() } else { Sense::hover() },
    );

    if ui.is_rect_visible(rect) {
        let r = egui::CornerRadius::same(m.radius_md);
        let any_enabled = spec.can_dec || spec.can_inc;
        let outer_fill = if any_enabled { tokens.input_bg } else { tokens.panel_bg };
        let outer_border =
            if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) && any_enabled { tokens.input_border } else { tokens.divider };
        crate::egui_shell::ui_kit::paint_rect_snapped(
            ui.painter(),
            rect,
            r,
            outer_fill,
            Stroke::new(m.stroke_thin_pt, outer_border),
            StrokeKind::Inside,
        );
        // Subtle endcap backgrounds
        let dec_bg = if spec.can_dec && dec_resp.hovered() { tokens.hover_bg } else { tokens.panel_bg };
        let inc_bg = if spec.can_inc && inc_resp.hovered() { tokens.hover_bg } else { tokens.panel_bg };
        ui.painter().rect_filled(
            dec_rect.shrink(1.0),
            egui::CornerRadius { nw: m.radius_md.saturating_sub(1), sw: m.radius_md.saturating_sub(1), ne: 0, se: 0 },
            dec_bg,
        );
        ui.painter().rect_filled(
            inc_rect.shrink(1.0),
            egui::CornerRadius { nw: 0, sw: 0, ne: m.radius_md.saturating_sub(1), se: m.radius_md.saturating_sub(1) },
            inc_bg,
        );
        let sep = Stroke::new(m.stroke_thin_pt, tokens.divider);
        ui.painter().line_segment([Pos2::new(dec_rect.right(), rect.top() + 1.0), Pos2::new(dec_rect.right(), rect.bottom() - 1.0)], sep);
        ui.painter().line_segment([Pos2::new(inc_rect.left(), rect.top() + 1.0), Pos2::new(inc_rect.left(), rect.bottom() - 1.0)], sep);

        let dec_fg = if spec.can_dec { tokens.text_primary } else { tokens.text_disabled };
        let inc_fg = if spec.can_inc { tokens.text_primary } else { tokens.text_disabled };
        let val_fg = if any_enabled { tokens.text_strong } else { tokens.text_disabled };
        ui.painter().text(dec_rect.center(), egui::Align2::CENTER_CENTER, "−", egui::FontId::proportional(m.font_ui_body_pt + 1.0), dec_fg);
        ui.painter().text(inc_rect.center(), egui::Align2::CENTER_CENTER, "+", egui::FontId::proportional(m.font_ui_body_pt + 1.0), inc_fg);
        ui.painter().text(val_rect.center(), egui::Align2::CENTER_CENTER, spec.value_text, egui::FontId::proportional(m.font_ui_body_pt), val_fg);
    }

    let can_dec = spec.can_dec;
    dec_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, can_dec, String::from("-")));
    let can_inc = spec.can_inc;
    inc_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, can_inc, String::from("+")));
    if !spec.tooltip.is_empty() || spec.dec_disabled_reason.is_some() {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.tooltip);
        if !spec.can_dec
            && let Some(r) = spec.dec_disabled_reason
        {
            tip = tip.with_disabled_reason(r);
        }
        dec_resp = crate::egui_shell::ui_kit::show_tooltip(&dec_resp, tokens, tip);
    }
    if !spec.tooltip.is_empty() || spec.inc_disabled_reason.is_some() {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.tooltip);
        if !spec.can_inc
            && let Some(r) = spec.inc_disabled_reason
        {
            tip = tip.with_disabled_reason(r);
        }
        inc_resp = crate::egui_shell::ui_kit::show_tooltip(&inc_resp, tokens, tip);
    }
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &dec_resp,
        spec.dec_widget_id,
        "button",
        "-",
        spec.command_id,
        None,
        spec.can_dec,
        spec.dec_disabled_reason,
    );
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &inc_resp,
        spec.inc_widget_id,
        "button",
        "+",
        spec.command_id,
        None,
        spec.can_inc,
        spec.inc_disabled_reason,
    );
    (spec.can_dec && dec_resp.clicked(), spec.can_inc && inc_resp.clicked())
}

pub(super) struct StudioDropdownOption<'a, T> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) selected: bool,
    pub(super) value: T,
}

pub(super) struct StudioDropdownPopupSpec<'a> {
    pub(super) popup_id: egui::Id,
    pub(super) popup_widget_id: &'a str,
    pub(super) popup_title: &'a str,
    pub(super) command_id: Option<&'a str>,
}

/// Render an open dropdown `action_menu_popup` for `options`, clearing `active_popup` on selection
/// or dismissal and returning the picked value.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_studio_dropdown_popup<P: Copy + PartialEq, T: Copy>(
    ctx: &egui::Context,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    trigger_rect: egui::Rect,
    active_popup: &mut Option<P>,
    popup_tag: P,
    enabled: bool,
    popup: &StudioDropdownPopupSpec<'_>,
    options: &[StudioDropdownOption<'_, T>],
) -> Option<T> {
    use crate::egui_shell::ui_kit::{ActionMenuAnchor, ActionMenuEntry, ActionMenuIcon, ActionMenuItem, ActionMenuSpec, action_menu_popup};
    if *active_popup != Some(popup_tag) || !enabled {
        return None;
    }
    let entries: Vec<ActionMenuEntry<'_>> = options
        .iter()
        .map(|opt| {
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item(opt.widget_id, opt.label)
                    .command_id(popup.command_id)
                    .selected(opt.selected)
                    .icon(Some(ActionMenuIcon::Check(opt.selected))),
            )
        })
        .collect();
    let out = action_menu_popup(
        ctx,
        tokens,
        Some(meta),
        ActionMenuSpec::dropdown(popup.popup_id, popup.popup_widget_id, popup.popup_title, ActionMenuAnchor::Trigger(trigger_rect)),
        &entries,
    );
    if let Some(hit) = out.clicked_entry
        && let Some(opt) = options.get(hit)
    {
        *active_popup = None;
        return Some(opt.value);
    }
    if out.dismissed {
        *active_popup = None;
    }
    None
}

/// Combined two-column dropdown trigger + `action_menu_popup` property row.
#[allow(clippy::too_many_arguments)]
pub(super) fn studio_dropdown_menu<P: Copy + PartialEq, T: Copy>(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    active_popup: &mut Option<P>,
    popup_tag: P,
    trigger: &StudioMenuTriggerSpec<'_>,
    popup: &StudioDropdownPopupSpec<'_>,
    options: &[StudioDropdownOption<'_, T>],
) -> Option<T> {
    let is_open = *active_popup == Some(popup_tag);
    let (resp, clicked) = studio_menu_trigger(ui, tokens, meta, trigger);
    if clicked {
        *active_popup = if is_open { None } else { Some(popup_tag) };
    }
    show_studio_dropdown_popup(ui.ctx(), tokens, meta, resp.rect, active_popup, popup_tag, trigger.enabled, popup, options)
}

pub(super) struct StudioSimpleSpinnerSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) value: f64,
    pub(super) min: f64,
    pub(super) max: f64,
    pub(super) step: f64,
    pub(super) decimals: usize,
    pub(super) enabled: bool,
}

/// Workspace dimensionless numeric spinner with standard modal-active disabled reason.
pub(super) fn studio_simple_numeric_spinner(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioSimpleSpinnerSpec<'_>,
    spinner_state: &mut ScrubUnitFieldState,
) -> StudioSpinnerOutcome {
    let cfg = ScrubUnitFieldConfig {
        command_id: spec.command_id,
        step_per_pt: spec.step,
        decimals: spec.decimals,
        enabled: spec.enabled,
        disabled_reason: (!spec.enabled).then_some(tr(tokens.locale, "studio.disabled.modal_dialog_active")),
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new(spec.widget_id, spec.label, spec.min, spec.max)
    };
    studio_numeric_spinner(ui, tokens, meta, spec.value, spinner_state, cfg)
}

/// Route a [`StudioSpinnerOutcome`] through buffered `stage_pending_edit`, direct commit, or cancel.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_studio_spinner_outcome(
    ui: &egui::Ui,
    app: &UiApp,
    state: &mut TrailingStudioEguiState,
    control_id: &'static str,
    outcome: StudioSpinnerOutcome,
    make_op: impl FnOnce(f64) -> PendingStudioEditOp,
    on_commit: impl FnOnce(&mut TrailingStudioEguiState, f64, &mut PendingUiIntents),
    intents: &mut PendingUiIntents,
) {
    match outcome {
        StudioSpinnerOutcome::Pending(val) => {
            state.stage_pending_edit(ui, app, control_id, make_op(val), false, intents);
        }
        StudioSpinnerOutcome::Committed(val) => {
            state.retain_pending_for_direct_commit(control_id);
            on_commit(state, val, intents);
        }
        StudioSpinnerOutcome::Cancelled => {
            state.clear_pending_for_control(control_id);
        }
        StudioSpinnerOutcome::Idle => {}
    }
}

pub(super) struct StudioSwitchPatchSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) checked: bool,
    pub(super) tooltip: Option<&'a str>,
    pub(super) enabled: bool,
}

impl<'a> StudioSwitchPatchSpec<'a> {
    pub(super) const fn new(widget_id: &'a str, label: &'a str, checked: bool, enabled: bool) -> Self {
        Self { widget_id, label, checked, tooltip: None, enabled }
    }

    pub(super) const fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }
}

/// Self-recording workspace switch row that invokes `on_toggle(next_checked)` when clicked.
pub(super) fn studio_switch_patch_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioSwitchPatchSpec<'_>,
    on_toggle: impl FnOnce(bool),
) -> bool {
    if FormCtx::workspace(ui, tokens, meta).workspace_switch_row(spec.widget_id, spec.label, spec.checked, spec.tooltip, spec.enabled) {
        on_toggle(!spec.checked);
        true
    } else {
        false
    }
}

pub(super) struct StudioSegmentedOption<'a, T> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) tooltip: Option<&'a str>,
    pub(super) inspect_value: Option<serde_json::Value>,
    pub(super) value: T,
}

impl<'a, T> StudioSegmentedOption<'a, T> {
    pub(super) const fn new(widget_id: &'a str, label: &'a str, value: T) -> Self {
        Self { widget_id, label, tooltip: None, inspect_value: None, value }
    }

    pub(super) const fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    pub(super) fn with_inspect_value(mut self, inspect_value: serde_json::Value) -> Self {
        self.inspect_value = Some(inspect_value);
        self
    }
}

/// Self-recording workspace segmented control that invokes `on_select(value)` when changed.
#[allow(clippy::too_many_arguments)]
pub(super) fn studio_segmented_patch_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    options: &[StudioSegmentedOption<'_, T>],
    current: Option<T>,
    default_tooltip: Option<&str>,
    enabled: bool,
    on_select: impl FnOnce(T),
) {
    let seg_opts: Vec<crate::egui_shell::ui_kit::SegmentedOption<'_>> = options
        .iter()
        .map(|opt| crate::egui_shell::ui_kit::SegmentedOption {
            widget_id: opt.widget_id,
            label: opt.label,
            tooltip: opt.tooltip.or(default_tooltip),
            value: opt.inspect_value.clone(),
        })
        .collect();
    let active_idx = current.and_then(|cur| options.iter().position(|opt| opt.value == cur)).unwrap_or(usize::MAX);
    if let Some(chosen) = crate::egui_shell::ui_kit::segmented_control(ui, tokens, meta, &seg_opts, active_idx, enabled, ZLayer::Workspace)
        && let Some(opt) = options.get(chosen)
    {
        on_select(opt.value);
    }
}

pub(super) struct StudioMenuPatchSpec<'a, P> {
    pub(super) popup_tag: P,
    pub(super) popup_id: egui::Id,
    pub(super) popup_widget_id: &'a str,
    pub(super) popup_title: &'a str,
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) value_text: &'a str,
    pub(super) is_mixed: bool,
    pub(super) tooltip: &'a str,
    pub(super) swatch: Option<Color32>,
    pub(super) enabled: bool,
    pub(super) command_id: Option<&'a str>,
}

/// Two-column dropdown trigger + popup menu that invokes `on_pick(value)` on selection.
#[allow(clippy::too_many_arguments)]
pub(super) fn studio_menu_patch_row<P: Copy + PartialEq, T: Copy>(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    active_popup: &mut Option<P>,
    spec: &StudioMenuPatchSpec<'_, P>,
    options: &[StudioDropdownOption<'_, T>],
    on_pick: impl FnOnce(T),
) {
    if let Some(picked) = studio_dropdown_menu(
        ui,
        tokens,
        meta,
        active_popup,
        spec.popup_tag,
        &StudioMenuTriggerSpec {
            widget_id: spec.widget_id,
            label: spec.label,
            value_text: spec.value_text,
            is_mixed: spec.is_mixed,
            tooltip: spec.tooltip,
            swatch: spec.swatch,
            open: *active_popup == Some(spec.popup_tag),
            enabled: spec.enabled,
            command_id: spec.command_id,
        },
        &StudioDropdownPopupSpec {
            popup_id: spec.popup_id,
            popup_widget_id: spec.popup_widget_id,
            popup_title: spec.popup_title,
            command_id: spec.command_id,
        },
        options,
    ) {
        on_pick(picked);
    }
}

pub(super) struct StudioChipOption<'a, T> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) disabled_reason: Option<&'a str>,
    pub(super) value: T,
}

impl<'a, T> StudioChipOption<'a, T> {
    pub(super) const fn new(widget_id: &'a str, label: &'a str, tooltip: &'a str, selected: bool, enabled: bool, value: T) -> Self {
        Self { widget_id, label, tooltip, selected, enabled, disabled_reason: None, value }
    }

    pub(super) const fn with_disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

/// Render a wrapped row of studio chips and invoke `on_click(value)` for any clicked chip.
#[allow(clippy::too_many_arguments)]
pub(super) fn studio_chip_wrap_row<'a, T>(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    max_w: f32,
    pick_one: bool,
    command_id: Option<&str>,
    items: impl IntoIterator<Item = StudioChipOption<'a, T>>,
    mut on_click: impl FnMut(T),
) {
    let gap = tokens.metrics.space_xs;
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for item in items {
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec::new(item.widget_id, item.label, item.tooltip, max_w, item.enabled)
                    .with_selected(item.selected)
                    .with_pick_one(pick_one)
                    .with_command_id(command_id)
                    .with_disabled_reason(item.disabled_reason),
            ) {
                on_click(item.value);
            }
        }
    });
}

/// Parse an optional `[min, max]` localized numeric range pair where empty/empty yields `Ok(None)`.
pub(super) fn parse_studio_range_pair(min_raw: &str, max_raw: &str, label_prefix: &str, preset: &LocalePreset) -> Result<Option<(f64, f64)>, String> {
    let lo_s = min_raw.trim();
    let hi_s = max_raw.trim();
    if lo_s.is_empty() && hi_s.is_empty() {
        return Ok(None);
    }
    if lo_s.is_empty() || hi_s.is_empty() {
        return Err(format!("Enter both {label_prefix} Min and Max, or leave both empty for Auto"));
    }
    let Some(lo) = parse_localized_number_input(lo_s, preset).filter(|v| v.is_finite()) else {
        return Err(format!("Invalid {label_prefix} Min `{lo_s}`"));
    };
    let Some(hi) = parse_localized_number_input(hi_s, preset).filter(|v| v.is_finite()) else {
        return Err(format!("Invalid {label_prefix} Max `{hi_s}`"));
    };
    if lo >= hi {
        return Err(format!("{label_prefix} Min ({lo}) must be strictly less than Max ({hi})"));
    }
    Ok(Some((lo, hi)))
}

pub(super) struct StudioRangeFieldSpec<'a> {
    pub(super) id: egui::Id,
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) hint: &'a str,
    pub(super) inline_prefix: Option<&'a str>,
}

pub(super) struct StudioRangePairSpec<'a> {
    pub(super) min: StudioRangeFieldSpec<'a>,
    pub(super) max: StudioRangeFieldSpec<'a>,
    pub(super) width: f32,
    pub(super) enabled: bool,
    pub(super) track_events: bool,
    pub(super) error_widget_id: &'a str,
}

/// Shared Min/Max range text-input pair with change/blur/Enter handling and inline error display.
#[allow(clippy::too_many_arguments)]
pub(super) fn studio_range_pair_inputs(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    min_draft: &mut String,
    max_draft: &mut String,
    error: &mut Option<String>,
    spec: &StudioRangePairSpec<'_>,
    on_change: impl FnOnce(&str, &str, bool) -> Result<(), String>,
) {
    let gap = tokens.metrics.space_xs;
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut validate = false;
    let mut commit = false;
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        if let Some(prefix) = spec.min.inline_prefix {
            row.label(prefix);
        }
        let min_r = studio_text_input(
            row,
            tokens,
            meta,
            min_draft,
            &StudioTextInputSpec {
                id: spec.min.id,
                widget_id: spec.min.widget_id,
                label: spec.min.label,
                hint: spec.min.hint,
                width: spec.width,
                enabled: spec.enabled,
            },
        );
        if let Some(prefix) = spec.max.inline_prefix {
            row.label(prefix);
        }
        let max_r = studio_text_input(
            row,
            tokens,
            meta,
            max_draft,
            &StudioTextInputSpec {
                id: spec.max.id,
                widget_id: spec.max.widget_id,
                label: spec.max.label,
                hint: spec.max.hint,
                width: spec.width,
                enabled: spec.enabled,
            },
        );
        if spec.track_events {
            if min_r.changed() || max_r.changed() {
                validate = true;
            }
            if min_r.lost_focus() || max_r.lost_focus() || (enter_pressed && (min_r.has_focus() || max_r.has_focus())) {
                validate = true;
                commit = true;
            }
        }
    });
    if validate {
        match on_change(min_draft.as_str(), max_draft.as_str(), commit) {
            Ok(()) => *error = None,
            Err(err) => *error = Some(err),
        }
    }
    if let Some(err) = error.as_deref() {
        record_studio_error_label(ui, tokens, meta, spec.error_widget_id, err);
    }
}
