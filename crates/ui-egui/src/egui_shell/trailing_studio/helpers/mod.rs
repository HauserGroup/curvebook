//! Shared widget primitives, localization titles, and collapsed-rail renderer for the Trailing Studio Dock.

mod dropdowns;
mod layout;

use curvebook_doc::SheetId;
use egui::{Color32, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::i18n::{is_rtl_locale, tr};
use crate::inspect::ZLayer;

use super::{StudioContextSurface, TrailingStudioContext, TrailingStudioEguiState};

pub(super) use dropdowns::*;
pub(super) use layout::*;

pub(super) const STUDIO_INNER_PAD: f32 = 8.0;
pub(super) const SCROLL_BAR_RESERVE_PT: f32 = 16.0;
pub(super) const SECTION_BTN_H: f32 = 24.0;

/// Shared UI/inspect context passed into Trailing Studio helper widgets.
pub(super) struct StudioCtx<'a> {
    pub(super) tokens: &'a Tokens,
    pub(super) meta: &'a mut FrameInspectMeta,
}

impl<'a> StudioCtx<'a> {
    pub(super) const fn new(tokens: &'a Tokens, meta: &'a mut FrameInspectMeta) -> Self {
        Self { tokens, meta }
    }
}

/// Shared mutable render + commit context for buffered Trailing Studio spinner rows.
pub(super) struct StudioEditCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) tokens: &'a Tokens,
    pub(super) meta: &'a mut FrameInspectMeta,
    pub(super) state: &'a mut TrailingStudioEguiState,
    pub(super) intents: &'a mut PendingUiIntents,
}

impl<'a> StudioEditCtx<'a> {
    pub(super) const fn new(
        app: &'a UiApp,
        tokens: &'a Tokens,
        meta: &'a mut FrameInspectMeta,
        state: &'a mut TrailingStudioEguiState,
        intents: &'a mut PendingUiIntents,
    ) -> Self {
        Self { app, tokens, meta, state, intents }
    }
}

/// Target descriptor for [`studio_series_spinner_row`].
#[derive(Clone, Copy)]
pub(super) struct StudioSeriesTarget<'a> {
    pub(super) sheet_id: &'a SheetId,
    pub(super) series_index: usize,
    pub(super) apply_all: bool,
}

/// Target descriptor for [`studio_axis_spinner_row`].
#[derive(Clone, Copy)]
pub(super) struct StudioAxisTarget<'a> {
    pub(super) sheet_id: &'a SheetId,
    pub(super) axis_target: u8,
    pub(super) segment_index: usize,
}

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
    let eff_disabled_reason =
        (!spec.enabled).then(|| spec.disabled_reason.unwrap_or_else(|| tr(tokens.locale, "studio.disabled.modal_dialog_active")));
    let tip_override = shortcut.map(|sc| {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(tooltip_title.unwrap_or(spec.label)).with_shortcut(sc);
        if !spec.tooltip.trim().is_empty() {
            if tooltip_title.is_none() && spec.label.chars().count() <= 2 {
                tip.title = spec.tooltip;
            } else {
                tip = tip.with_summary(spec.tooltip);
            }
        }
        if let Some(reason) = eff_disabled_reason {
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
            domain_help: !spec.tooltip.is_empty(),
            command_id: spec.command_id,
            width: crate::egui_shell::ui_kit::ButtonWidth::FitText { min_w: 24.0_f32.min(spec.max_w), max_w: spec.max_w.max(24.0), pad_x: 14.0 },
            height: SECTION_BTN_H,
            text_align: crate::egui_shell::ui_kit::ButtonTextAlign::Left(7.0),
            break_anywhere: true,
            selected: spec.selected,
            enabled: spec.enabled,
            border_override: spec.border_override,
            value: Some(json!({ "selected": spec.selected })),
            disabled_reason: eff_disabled_reason,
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
    let eff_disabled_reason =
        (!spec.enabled).then(|| spec.disabled_reason.unwrap_or_else(|| tr(tokens.locale, "studio.disabled.modal_dialog_active")));
    let tip_override = shortcut.map(|sc| {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.label).with_shortcut(sc);
        if !spec.tooltip.trim().is_empty() && !spec.tooltip.trim().eq_ignore_ascii_case(spec.label.trim()) {
            tip = tip.with_summary(spec.tooltip);
        }
        if let Some(reason) = eff_disabled_reason {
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
            domain_help: !spec.tooltip.is_empty(),
            command_id: spec.command_id,
            width: crate::egui_shell::ui_kit::ButtonWidth::Fixed(width.max(48.0)),
            height: SECTION_BTN_H,
            break_anywhere: true,
            selected: spec.selected,
            enabled: spec.enabled,
            border_override,
            value: Some(json!({ "selected": spec.selected })),
            disabled_reason: eff_disabled_reason,
            clip_interact_to_viewport: true,
            tooltip_override: tip_override,
            ..crate::egui_shell::ui_kit::ButtonSpec::new(spec.label)
        },
    );
    if !spec.enabled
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
        StudioContextSurface::MultipleVariablesFormula => tr(locale, "inspector.surface.column_formula"),
        StudioContextSurface::TableSelection => tr(locale, "inspector.surface.table_selection"),
        StudioContextSurface::MetadataHooks => tr(locale, "inspector.surface.metadata_hooks"),
        StudioContextSurface::ResultsInterpret => tr(locale, "results.interpret"),
        StudioContextSurface::GraphInspector => tr(locale, "inspector.surface.graph_inspector"),
        StudioContextSurface::DataPointDrillBack => tr(locale, "inspector.section.drill_back"),
        StudioContextSurface::PageLayoutComposer => tr(locale, "cmd.ui.layout.composer.open"),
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
    use crate::egui_shell::icons::{ICON_INLINE_PT, IconId, IconWeight, paint_icon_at};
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
        // #12: Omit the 6 redundant identical-action surface icons; keep only the expand (`«`) control.
        let _ = surface;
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
    let gap = tokens.metrics.space_xs;
    ui.add_space(gap);
    let grid_wid = format!("inspector.{}.grid_overlay", spec.prefix);
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(&grid_wid, tr(locale, "r13.canvas.grid_overlay"), app.canvas_dialogs.grid_overlay_visible, ctx_in.enabled)
            .with_tooltip(tr(locale, "studio.tip.media_grid_overlay")),
        |_| intents.push_ui("ui.gridOverlay.toggle", json!({})),
    );

    ui.add_space(gap);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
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
        ui.add_space(gap);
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
        ui.add_space(gap);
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
