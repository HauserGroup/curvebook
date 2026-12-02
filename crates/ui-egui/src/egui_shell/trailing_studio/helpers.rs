//! Shared widget primitives, localization titles, and collapsed-rail renderer for the Trailing Studio Dock.

use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use egui::{Color32, Pos2, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};
use crate::i18n::{LocalePreset, is_rtl_locale, tr};
use crate::inspect::ZLayer;

use super::{StudioContextSurface, TrailingStudioContext};

pub(super) const STUDIO_INNER_PAD: f32 = 8.0;
pub(super) const SCROLL_BAR_RESERVE_PT: f32 = 16.0;
pub(super) const SECTION_BTN_H: f32 = 24.0;

pub(super) struct StudioChipSpec<'a> {
    pub(super) label: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) max_w: f32,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) border_override: Option<Color32>,
    pub(super) widget_id: &'a str,
    pub(super) role: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) disabled_reason: Option<&'a str>,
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
    let ak_role = match spec.role {
        "tab" => egui::Role::Tab,
        "text" => egui::Role::Label,
        _ => egui::Role::Button,
    };
    let tip_override = shortcut.map(|sc| {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.label).with_shortcut(sc);
        if !spec.tooltip.trim().is_empty() {
            if spec.label.chars().count() <= 2 {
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
    let (_, clicked) = crate::egui_shell::ui_kit::styled_button_with_tooltip(
        ui,
        tokens,
        meta,
        crate::egui_shell::ui_kit::StyledButtonSpec {
            widget_id: spec.widget_id,
            role: spec.role,
            a11y_role: ak_role,
            a11y_selectable: false,
            label: spec.label,
            tooltip: (!spec.tooltip.is_empty()).then_some(spec.tooltip),
            command_id: spec.command_id,
            width: crate::egui_shell::ui_kit::ButtonWidth::FitText { min_w: 24.0_f32.min(spec.max_w), max_w: spec.max_w.max(24.0), pad_x: 14.0 },
            height: SECTION_BTN_H,
            font_size: 11.5,
            radius: tokens.metrics.radius_md,
            text_align: crate::egui_shell::ui_kit::ButtonTextAlign::Left(7.0),
            break_anywhere: true,
            primary: false,
            selected: spec.selected,
            enabled: spec.enabled,
            accent_text_when_selected: false,
            border_override: spec.border_override,
            value: Some(json!({ "selected": spec.selected })),
            disabled_reason: spec.disabled_reason,
            z_layer: ZLayer::Workspace,
            skip_offscreen: true,
            clip_interact_to_viewport: true,
            tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::Standard,
        },
        tip_override,
    );
    clicked
}

pub(super) struct StudioButtonSpec<'a> {
    pub(super) label: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) primary: bool,
    pub(super) widget_id: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) disabled_reason: Option<&'a str>,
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
    let (_, clicked) = crate::egui_shell::ui_kit::styled_button_with_tooltip(
        ui,
        tokens,
        meta,
        crate::egui_shell::ui_kit::StyledButtonSpec {
            widget_id: spec.widget_id,
            role: "button",
            a11y_role: egui::Role::Button,
            a11y_selectable: false,
            label: spec.label,
            tooltip: (!spec.tooltip.is_empty()).then_some(spec.tooltip),
            command_id: spec.command_id,
            width: crate::egui_shell::ui_kit::ButtonWidth::Fixed(width.max(48.0)),
            height: SECTION_BTN_H,
            font_size: 11.5,
            radius: tokens.metrics.radius_md,
            text_align: crate::egui_shell::ui_kit::ButtonTextAlign::Center,
            break_anywhere: true,
            primary: spec.primary,
            selected: spec.selected,
            enabled: spec.enabled,
            accent_text_when_selected: false,
            border_override: None,
            value: Some(json!({ "selected": spec.selected })),
            disabled_reason: spec.disabled_reason,
            z_layer: ZLayer::Workspace,
            skip_offscreen: true,
            clip_interact_to_viewport: true,
            tooltip_mode: crate::egui_shell::ui_kit::TooltipMode::Standard,
        },
        tip_override,
    );
    clicked
}

pub(super) fn surface_localized_title(locale: &str, surface: StudioContextSurface) -> &'static str {
    let key = match surface {
        StudioContextSurface::MultipleVariablesFormula => "mv.editor_btn",
        StudioContextSurface::MetadataHooks => "nav.info",
        StudioContextSurface::ResultsInterpret => "results.interpret",
        StudioContextSurface::DataPointDrillBack => "inspector.section.drill_back",
        _ => "",
    };
    if !key.is_empty() {
        let translated = tr(locale, key);
        if translated != key && !translated.is_empty() {
            return translated;
        }
    }
    match surface {
        StudioContextSurface::MultipleVariablesFormula => "MV Formula Studio",
        StudioContextSurface::TableSelection => "Table & Selection",
        StudioContextSurface::MetadataHooks => "Metadata & Hooks",
        StudioContextSurface::ResultsInterpret => "Interpret & Diagnostics",
        StudioContextSurface::GraphInspector => "Graph Inspector",
        StudioContextSurface::DataPointDrillBack => "Data Point Drill-Back",
        StudioContextSurface::PageLayoutComposer => "Page Layout Composer",
    }
}

fn render_passive_collapsed_rail_badge(ui: &mut egui::Ui, tokens: &Tokens, glyph: &str) {
    let font_id = egui::FontId::proportional(11.5);
    let mut job = egui::text::LayoutJob::simple_singleline(glyph.to_owned(), font_id, tokens.text_disabled);
    job.wrap = egui::text::TextWrapping { max_rows: 1, break_anywhere: true, overflow_character: Some('…'), ..Default::default() };
    job.wrap.max_width = 12.0;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let w = (galley.size().x + 14.0).clamp_or_lo(24.0, 26.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, SECTION_BTN_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(rect, 4.0, tokens.panel_bg, Stroke::new(1.0, tokens.divider), StrokeKind::Inside);
        let tp = Pos2::new(rect.min.x + 7.0, rect.center().y - galley.size().y * 0.5);
        let painter = ui.painter().with_clip_rect(rect.shrink2(Vec2::new(4.0, 1.0)));
        painter.galley(tp, galley, tokens.text_disabled);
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
    let locale = &tokens.locale;
    let expand_sc = super::studio_toggle_shortcut(app);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let expand_resp = studio_chip_with_shortcut(
            ui,
            tokens,
            meta,
            &StudioChipSpec {
                label: if is_rtl_locale(locale) { "»" } else { "«" },
                tooltip: "Expand Studio",
                max_w: 26.0,
                selected: false,
                enabled,
                border_override: None,
                widget_id: "inspector.expand_rail",
                role: "button",
                command_id: Some("ui.inspector.toggle"),
                disabled_reason: (!enabled).then_some("modal dialog is active"),
            },
            expand_sc.as_deref(),
        );
        if expand_resp && enabled {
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
                render_passive_collapsed_rail_badge(ui, tokens, ctx_surface.rail_glyph());
                continue;
            }
            let active = ctx_surface == surface;
            let title = surface_localized_title(locale, ctx_surface);
            let wid = format!("inspector.rail.{}", ctx_surface.slug());
            let r = studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: ctx_surface.rail_glyph(),
                    tooltip: title,
                    max_w: 26.0,
                    selected: active,
                    enabled,
                    border_override: active.then_some(tokens.accent),
                    widget_id: &wid,
                    role: "tab",
                    command_id: None,
                    disabled_reason: None,
                },
            );
            if r {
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
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: tr(locale, "r13.canvas.grid_overlay"),
            tooltip: "Toggle non-exported visual alignment grid",
            selected: app.canvas_dialogs.grid_overlay_visible,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: &format!("inspector.{}.grid_overlay", spec.prefix),
            command_id: Some("ui.gridOverlay.toggle"),
            disabled_reason: None,
        },
    ) {
        intents.push_ui("ui.gridOverlay.toggle", json!({}));
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if studio_chip(
            ui,
            tokens,
            meta,
            &StudioChipSpec {
                label: tr(locale, "r13.canvas.insert_image"),
                tooltip: "Insert PNG, JPEG, or TIFF image from file",
                max_w: 116.0,
                selected: false,
                enabled: ctx_in.enabled,
                border_override: None,
                widget_id: &format!("inspector.{}.insert_image", spec.prefix),
                role: "button",
                command_id: Some(spec.insert_cmd),
                disabled_reason: None,
            },
        ) {
            intents.push_engine(spec.insert_cmd, json!({ "sheet_id": spec.sheet_id.as_str() }));
        }
        if studio_chip(
            ui,
            tokens,
            meta,
            &StudioChipSpec {
                label: tr(locale, "r13.canvas.paste_image"),
                tooltip: "Paste image bytes from clipboard",
                max_w: 110.0,
                selected: false,
                enabled: ctx_in.enabled,
                border_override: None,
                widget_id: &format!("inspector.{}.paste_image", spec.prefix),
                role: "button",
                command_id: Some("edit.pasteImage"),
                disabled_reason: None,
            },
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
            &StudioButtonSpec {
                label: tr(locale, "r13.canvas.format_image"),
                tooltip: "Edit image placement, rotation, 4-edge crop, and border",
                selected: false,
                enabled: ctx_in.enabled,
                primary: false,
                widget_id: &format!("inspector.{}.format_image", spec.prefix),
                command_id: Some("ui.image.format.open"),
                disabled_reason: None,
            },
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
            &StudioButtonSpec {
                label: tr(locale, "r13.canvas.format_embedded_table"),
                tooltip: "Format embedded result table borders, gridlines, font, and fill",
                selected: false,
                enabled: ctx_in.enabled,
                primary: false,
                widget_id: &format!("inspector.{}.format_embedded_table", spec.prefix),
                command_id: Some("ui.embeddedTable.format.open"),
                disabled_reason: None,
            },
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
        let fill = if !enabled {
            tokens.panel_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            tokens.surface_recessed
        };
        let r = egui::CornerRadius::same(m.radius_md);
        ui.painter().rect(rect, r, fill, Stroke::new(m.stroke_thin_pt, tokens.divider), StrokeKind::Inside);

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
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id,
                role: "button",
                label,
                command_id: None,
                value: Some(json!({ "expanded": open })),
                enabled,
                disabled_reason: (!enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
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
    let multi_r = m.space_xxs + 1.0;
    let dot_area_w = match spec.swatch {
        SeriesChipSwatch::Single(_) => dot_r * 2.0 + m.space_xs,
        SeriesChipSwatch::Multi(colors) => {
            let n = colors.len().clamp_or_lo(1, 3) as f32;
            multi_r * 2.0 + (n - 1.0) * (multi_r * 1.45) + m.space_xs
        }
    };
    let fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.selected {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let font = egui::FontId::proportional(m.font_ui_small_pt);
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
            tokens.panel_bg
        } else if spec.selected {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            tokens.button_bg
        };
        let border = if !spec.enabled {
            tokens.divider
        } else if spec.selected {
            tokens.accent
        } else if resp.hovered() {
            tokens.hover_border
        } else {
            tokens.button_border
        };
        let r = egui::CornerRadius::same(m.radius_md);
        ui.painter().rect(rect, r, fill, Stroke::new(m.stroke_thin_pt, border), StrokeKind::Inside);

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
                        let cx = rect.left() + pad_l + multi_r + (idx as f32) * (multi_r * 1.45);
                        let fill_col = if spec.enabled { col } else { tokens.text_disabled };
                        if idx > 0 {
                            ui.painter().circle_filled(Pos2::new(cx, cy), multi_r + m.stroke_thin_pt, fill);
                        }
                        ui.painter().circle(Pos2::new(cx, cy), multi_r, fill_col, dot_ring);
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
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: "button",
                label: spec.label,
                command_id: None,
                value: Some(json!({ "selected": spec.selected })),
                enabled: spec.enabled,
                disabled_reason: (!spec.enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(spec.label),
            },
        );
    }
    spec.enabled && resp.clicked()
}

pub(super) struct StudioPaletteCardSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) tooltip: &'a str,
    pub(super) swatches: [Color32; 4],
    pub(super) width: f32,
    pub(super) selected: bool,
    pub(super) enabled: bool,
}

/// Equal-width palette preset card with an inline 4-color preview strip.
pub(super) fn studio_palette_card(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: &StudioPaletteCardSpec<'_>) -> bool {
    let m = tokens.metrics;
    let h = m.min_hit_target_pt;
    let w = spec.width.max(m.min_hit_target_pt * 3.0);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + h <= vis_clip.top() {
        ui.allocate_space(Vec2::new(w, h));
        return false;
    }

    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, h), if spec.enabled { Sense::click() } else { Sense::hover() });
    let fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.selected {
        tokens.text_strong
    } else {
        tokens.text_primary
    };
    let strip_cell_w = m.space_xs + 1.0;
    let strip_h = m.space_md + m.space_xxs;
    let strip_w = strip_cell_w * 4.0;
    let pad = m.space_sm;
    let text_x = rect.left() + pad + strip_w + m.space_sm;
    let max_text_w = (rect.right() - pad - text_x).max(m.min_hit_target_pt);
    let (galley, ellipsized) =
        crate::egui_shell::ui_kit::elided_galley(ui.painter(), spec.label, egui::FontId::proportional(m.font_ui_small_pt), fg, max_text_w, false);

    if ui.is_rect_visible(rect) {
        let fill = if !spec.enabled {
            tokens.panel_bg
        } else if spec.selected {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            tokens.button_bg
        };
        let border = if !spec.enabled {
            tokens.divider
        } else if spec.selected {
            tokens.accent
        } else if resp.hovered() {
            tokens.hover_border
        } else {
            tokens.button_border
        };
        let r = egui::CornerRadius::same(m.radius_md);
        ui.painter().rect(rect, r, fill, Stroke::new(m.stroke_thin_pt, border), StrokeKind::Inside);

        let strip_min = Pos2::new(rect.left() + pad, rect.center().y - strip_h * 0.5);
        for (i, &sw) in spec.swatches.iter().enumerate() {
            let cell = egui::Rect::from_min_size(Pos2::new(strip_min.x + (i as f32) * strip_cell_w, strip_min.y), Vec2::new(strip_cell_w, strip_h));
            ui.painter().rect_filled(cell, egui::CornerRadius::ZERO, if spec.enabled { sw } else { tokens.text_disabled });
        }
        let strip_rect = egui::Rect::from_min_size(strip_min, Vec2::new(strip_w, strip_h));
        ui.painter().rect_stroke(strip_rect, egui::CornerRadius::same(m.radius_sm), Stroke::new(m.stroke_thin_pt, tokens.border), StrokeKind::Inside);

        ui.painter().with_clip_rect(rect.shrink(m.space_xxs)).galley(Pos2::new(text_x, rect.center().y - galley.size().y * 0.5), galley, fg);
    }

    let acc_lbl = spec.label.to_owned();
    let en = spec.enabled;
    let sel = spec.selected;
    resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, en, sel, acc_lbl.clone()));
    if !spec.tooltip.is_empty() || ellipsized {
        let mut tip = crate::egui_shell::ui_kit::TooltipSpec::new(spec.label);
        if !spec.tooltip.is_empty() && !spec.tooltip.eq_ignore_ascii_case(spec.label) {
            tip = tip.with_summary(spec.tooltip);
        }
        resp = crate::egui_shell::ui_kit::show_tooltip_for_control(&resp, tokens, spec.label, ellipsized, tip);
    }
    if rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: "button",
                label: spec.label,
                command_id: Some("graph.setSpec"),
                value: Some(json!({ "selected": spec.selected })),
                enabled: spec.enabled,
                disabled_reason: (!spec.enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized,
                full_label: ellipsized.then_some(spec.label),
            },
        );
    }
    spec.enabled && resp.clicked()
}

pub(super) struct StudioMenuTriggerSpec<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) value_text: &'a str,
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
            tokens.text_muted
        } else {
            tokens.input_border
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

        let is_mixed = spec.value_text == "Mixed";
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
    if trigger_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: "combobox",
                label: &combined_label,
                command_id: spec.command_id,
                value: Some(json!(spec.value_text)),
                enabled: spec.enabled,
                disabled_reason: (!spec.enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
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
    let edit = egui::TextEdit::singleline(text).id(spec.id).hint_text(spec.hint).desired_width(w).min_size(Vec2::new(w, min_h));
    let resp = ui.add_enabled(spec.enabled, edit);
    if resp.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: "textbox",
                label: spec.label,
                command_id: None,
                value: Some(json!(text.as_str())),
                enabled: spec.enabled,
                disabled_reason: (!spec.enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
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
        disabled_reason: (!spec.enabled).then_some("modal dialog is active"),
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
    if resp.rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id,
                role: "text",
                label: text,
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                z_layer: ZLayer::Workspace,
                ellipsized: false,
                full_label: None,
            },
        );
    }
}
