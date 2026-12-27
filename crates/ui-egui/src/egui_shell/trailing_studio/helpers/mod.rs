//! Shared widget primitives, localization titles, and collapsed-rail renderer for the Trailing Studio Dock.

mod dropdowns;
mod layout;

use curvebook_doc::SheetId;
use egui::{Color32, Sense, Vec2};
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
    pub(super) border: crate::egui_shell::ui_kit::ButtonBorder,
    /// Optional `1 pt` formula-operand highlight color (strictly for MV formula variable chips).
    pub(super) operand_highlight: Option<Color32>,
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
            border: crate::egui_shell::ui_kit::ButtonBorder::None,
            operand_highlight: None,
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

    pub(super) const fn with_border(mut self, border: crate::egui_shell::ui_kit::ButtonBorder) -> Self {
        self.border = border;
        self
    }

    pub(super) const fn with_operand_highlight(mut self, color: Option<Color32>) -> Self {
        self.operand_highlight = color;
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
    let eff_disabled_reason = effective_disabled_reason(spec.enabled, spec.disabled_reason, tokens.locale);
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
    let (resp_opt, clicked) = crate::egui_shell::ui_kit::button(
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
            border: spec.border,
            value: Some(json!({ "selected": spec.selected })),
            disabled_reason: eff_disabled_reason,
            clip_interact_to_viewport: true,
            tooltip_override: tip_override,
            ..crate::egui_shell::ui_kit::ButtonSpec::new(spec.label)
        },
    );
    if let (Some(hl), Some(resp)) = (spec.operand_highlight, resp_opt.as_ref())
        && spec.enabled
        && !resp.has_focus()
    {
        crate::egui_shell::ui_kit::paint_rect_stroke_snapped(
            ui.painter(),
            resp.rect,
            egui::CornerRadius::same(tokens.metrics.radius_md),
            egui::Stroke::new(tokens.metrics.stroke_thin_pt, hl),
            egui::StrokeKind::Inside,
        );
    }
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
    let eff_disabled_reason = effective_disabled_reason(spec.enabled, spec.disabled_reason, tokens.locale);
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
        crate::egui_shell::ui_kit::ButtonRole::Ghost
    };
    let (_, clicked) = crate::egui_shell::ui_kit::button(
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
            value: Some(json!({ "selected": spec.selected })),
            disabled_reason: eff_disabled_reason,
            clip_interact_to_viewport: true,
            tooltip_override: tip_override,
            ..crate::egui_shell::ui_kit::ButtonSpec::new(spec.label)
        },
    );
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
    use crate::egui_shell::icons::IconId;
    use crate::egui_shell::ui_kit::{TooltipSpec, paint_rail_toggle_button, show_tooltip};

    let locale = &tokens.locale;
    let expand_sc = super::studio_toggle_shortcut(app);
    let rail_btn_sz = tokens.metrics.min_hit_target_pt;
    let disabled_reason = effective_disabled_reason(enabled, None, locale);

    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = tokens.metrics.space_xs;
        let expand_icon = if is_rtl_locale(locale) { IconId::CaretDoubleRight } else { IconId::CaretDoubleLeft };
        let expand_tip = tr(locale, "studio.tip.expand_studio");
        let (_, exp_alloc) = ui.allocate_exact_size(Vec2::splat(rail_btn_sz), if enabled { Sense::click() } else { Sense::hover() });
        let exp_alloc = exp_alloc.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        let exp_resp = paint_rail_toggle_button(ui, exp_alloc, expand_icon, expand_tip, "", enabled);
        let exp_resp =
            show_tooltip(&exp_resp, tokens, TooltipSpec { title: expand_tip, shortcut: expand_sc.as_deref(), summary: None, disabled_reason });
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

/// Configuration for the shared `"Why this default?"` disclosure and rationale cards (`SP4.1`, `SP10.4`).
pub(super) struct WhyDefaultDisclosureSpec<'a> {
    pub(super) toggle_widget_id: &'a str,
    pub(super) copy_widget_prefix: &'a str,
    pub(super) tooltip_key: &'a str,
    pub(super) panel_w: f32,
}

/// Render a discreet `"Why this default?"` disclosure button and expandable rationale cards with
/// a one-click reviewer-sentence copy button (`SP4.1`, `SP10.4`).
pub(super) fn studio_why_default_disclosure(
    ui: &mut egui::Ui,
    rationales: &[&'static curvebook_doc::StatisticalDefaultRationale],
    open: &mut bool,
    spec: WhyDefaultDisclosureSpec<'_>,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    if rationales.is_empty() {
        return;
    }
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let m = tokens.metrics;
    let small = m.font_ui_small_pt;
    let body = m.font_ui_body_pt;
    let body_lh = m.line_height_ui_body_pt;
    let small_lh = m.line_height_ui_small_pt;
    let pad = m.space_md;
    let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    if studio_disclosure_button_with_tooltip(
        ui,
        tokens,
        meta,
        (spec.toggle_widget_id, tr(locale, "results.why_default.title"), Some(tr(locale, spec.tooltip_key))),
        *open,
        ctx_in.enabled,
    ) {
        *open = !*open;
    }
    if !*open {
        ui.add_space(m.space_xs);
        return;
    }
    ui.add_space(m.space_xs);
    let card_inner_w = (spec.panel_w - pad * 2.0).max(80.0);
    let card_stroke = egui::Stroke::new(m.stroke_thin_pt, if is_hc { tokens.border } else { tokens.card_edge });
    let copy_disabled_reason = effective_disabled_reason(ctx_in.enabled, None, locale);
    for rat in rationales {
        egui::Frame::NONE
            .fill(tokens.surface_card)
            .stroke(card_stroke)
            .corner_radius(egui::CornerRadius::same(m.radius_md))
            .inner_margin(egui::Margin::same(pad as i8))
            .show(ui, |ui| {
                ui.set_min_width(card_inner_w);
                ui.set_max_width(card_inner_w);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.add(
                    egui::Label::new(egui::RichText::new(rat.title).size(body).strong().line_height(Some(body_lh)).color(tokens.text_strong))
                        .wrap()
                        .selectable(true),
                );
                ui.add_space(m.space_xs);
                ui.add(
                    egui::Label::new(egui::RichText::new(rat.brief_rationale).size(small).line_height(Some(small_lh)).color(tokens.text_muted))
                        .wrap()
                        .selectable(true),
                );
                ui.add_space(m.space_xs);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{}: {}", tr(locale, "results.why_default.when_applies"), rat.when_it_applies))
                            .size(small)
                            .line_height(Some(small_lh))
                            .color(tokens.text_muted),
                    )
                    .wrap()
                    .selectable(true),
                );
                ui.add_space(m.space_xs);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{}: \"{}\"", tr(locale, "results.why_default.reviewer_sentence"), rat.reviewer_sentence))
                            .size(small)
                            .italics()
                            .line_height(Some(small_lh))
                            .color(tokens.text_primary),
                    )
                    .wrap()
                    .selectable(true),
                );
                ui.add_space(m.space_md);
                let copy_wid = format!("{}.{}", spec.copy_widget_prefix, rat.id);
                let (_, clicked) = crate::egui_shell::ui_kit::secondary_button(
                    ui,
                    tokens,
                    Some(meta),
                    crate::egui_shell::ui_kit::ButtonSpec {
                        widget_id: &copy_wid,
                        tooltip: Some(tr(locale, "tooltip.studio.results.copy_reviewer")),
                        domain_help: true,
                        width: crate::egui_shell::ui_kit::ButtonWidth::FitText { min_w: 72.0, max_w: card_inner_w, pad_x: m.space_lg },
                        height: m.min_hit_target_pt,
                        font_size: small,
                        break_anywhere: true,
                        enabled: ctx_in.enabled,
                        disabled_reason: copy_disabled_reason,
                        z_layer: ZLayer::Workspace,
                        clip_interact_to_viewport: true,
                        ..crate::egui_shell::ui_kit::ButtonSpec::new(tr(locale, "results.why_default.copy_sentence"))
                    },
                );
                if clicked {
                    ui.ctx().copy_text(String::from(rat.reviewer_sentence));
                }
            });
        ui.add_space(m.space_md);
    }
}
