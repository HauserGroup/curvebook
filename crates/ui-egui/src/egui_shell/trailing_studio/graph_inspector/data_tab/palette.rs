//! Palette selector, per-series color picker, and advanced palette / CVD simulation controls.

use curvebook_doc::{ColorChannelMapping, GraphSheet};
use curvebook_math::SafeClamp;
use curvebook_palette::{CanvasPreviewFilter, CvdKind, PaletteId, Rgba8, simulate_preview_filter};
use egui::{Color32, CornerRadius, Sense, Stroke, StrokeKind, Vec2};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, UiIntent, rgba8_to_color32};
use crate::i18n::tr;

use super::super::super::helpers::{
    StudioCtx, StudioDropdownOption, StudioDropdownPopupSpec, StudioMenuPatchSpec, StudioPaletteTriggerSpec, show_studio_dropdown_popup,
    studio_menu_patch_row, studio_palette_menu_trigger, studio_section_header_with_tooltip, studio_two_col_row,
};
use super::super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::super::{GraphInspectorPopup, push_series_patch};
use super::{SeriesTarget, uniform_rgb};

pub(in crate::egui_shell) fn common_palette_label(locale: &str, pal: PaletteId) -> &'static str {
    match pal {
        PaletteId::Curvebook | PaletteId::CurvebookBright => pal.label(),
        PaletteId::OkabeIto => "Okabe-Ito",
        PaletteId::PaulTolBright => "Tol Bright",
        PaletteId::PaulTolMuted => "Tol Muted",
        PaletteId::ColorBrewerSet2 => "Set2",
        PaletteId::ColorBrewerDark2 => "Dark2",
        PaletteId::MonochromePrint => tr(locale, "inspector.palette.mono"),
        _ => advanced_palette_label(locale, pal),
    }
}

fn advanced_palette_label(locale: &str, pal: PaletteId) -> &'static str {
    match pal {
        PaletteId::Curvebook | PaletteId::CurvebookBright => pal.label(),
        PaletteId::OkabeIto => tr(locale, "inspector.palette.okabe_ito_cvd"),
        PaletteId::PaulTolBright => "Paul Tol Bright",
        PaletteId::PaulTolMuted => "Paul Tol Muted",
        PaletteId::PaulTolHighContrast => tr(locale, "inspector.palette.paul_tol_high_contrast"),
        PaletteId::PaulTolVibrant => "Paul Tol Vibrant",
        PaletteId::ColorBrewerSet2 => "ColorBrewer Set2",
        PaletteId::ColorBrewerDark2 => "ColorBrewer Dark2",
        PaletteId::MonochromePrint => tr(locale, "inspector.palette.monochrome_print"),
    }
}

pub(in crate::egui_shell) fn apply_palette_intent(gs: &GraphSheet, pal: PaletteId, intents: &mut PendingUiIntents) {
    let mut next_spec = gs.spec.clone();
    next_spec.set_palette(pal);
    let mut spec_patch = Map::new();
    spec_patch.insert(String::from("palette"), json!(pal));
    if !next_spec.series.is_empty() {
        spec_patch.insert(String::from("series"), json!(next_spec.series));
    }
    if let Some(mut enc) = next_spec.multivariate
        && let ColorChannelMapping::Categorical { palette, .. } = &mut enc.color
    {
        *palette = pal;
        spec_patch.insert(String::from("multivariate"), json!(enc));
    }
    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": Value::Object(spec_patch) }));
}

pub(super) fn render_palette_dropdown(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let cur = gs.spec.palette;
    let swatches = [
        rgba8_to_color32(cur.color_at(0).with_alpha(255)),
        rgba8_to_color32(cur.color_at(1).with_alpha(255)),
        rgba8_to_color32(cur.color_at(2).with_alpha(255)),
        rgba8_to_color32(cur.color_at(3).with_alpha(255)),
    ];
    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::Palette);
    let (resp, clicked) = studio_palette_menu_trigger(
        ui,
        tokens,
        meta,
        &StudioPaletteTriggerSpec {
            widget_id: "inspector.graph.palette",
            label: tr(locale, "inspector.graph.palette"),
            value_text: common_palette_label(locale, cur),
            tooltip: cur.label(),
            swatches,
            open: is_open,
            enabled: ctx_in.enabled,
        },
    );
    if clicked {
        state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::Palette) };
    }
    if state.graph_inspector.active_popup == Some(GraphInspectorPopup::Palette) && ctx_in.enabled {
        let choices: Vec<(String, &'static str, PaletteId)> =
            PaletteId::ALL.iter().map(|&pal| (format!("inspector.graph.palette.{pal:?}"), advanced_palette_label(locale, pal), pal)).collect();
        let options: Vec<StudioDropdownOption<'_, PaletteId>> =
            choices.iter().map(|(wid, lbl, pal)| StudioDropdownOption { widget_id: wid, label: lbl, selected: *pal == cur, value: *pal }).collect();
        if let Some(picked) = show_studio_dropdown_popup(
            ui.ctx(),
            &mut StudioCtx::new(tokens, meta),
            resp.rect,
            &mut state.graph_inspector.active_popup,
            GraphInspectorPopup::Palette,
            &StudioDropdownPopupSpec {
                popup_id: egui::Id::unique(("inspector_graph_palette_popup", gs.id.as_str())),
                popup_widget_id: "popup.inspector.graph.palette",
                popup_title: tr(locale, "inspector.graph.palette"),
                command_id: Some("graph.setSpec"),
                enabled: ctx_in.enabled,
            },
            &options,
        ) && picked != cur
        {
            apply_palette_intent(gs, picked, intents);
        }
    }
}

fn human_series_color_name(locale: &str, c: Rgba8) -> String {
    match (c.r, c.g, c.b) {
        (0, 0, 0) => tr(locale, "inspector.color.black").to_owned(),
        (119, 119, 119) | (128, 128, 128) => tr(locale, "inspector.color.gray").to_owned(),
        (255, 255, 255) => String::from("White"),
        // Curvebook and Curvebook bright
        (58, 21, 155) => tr(locale, "inspector.color.indigo").to_owned(),
        (234, 98, 112) => String::from("Coral"),
        (5, 102, 53) => String::from("Forest"),
        (237, 193, 83) => String::from("Honey"),
        (79, 193, 238) => String::from("Sky"),
        (112, 18, 82) => String::from("Plum"),
        (15, 163, 159) => String::from("Teal"),
        (131, 126, 17) => String::from("Olive"),
        (56, 60, 186) => String::from("Cobalt"),
        (241, 48, 11) => String::from("Hot Red"),
        (34, 142, 113) => String::from("Emerald"),
        (244, 161, 37) => String::from("Marigold"),
        (112, 205, 233) => String::from("Aqua"),
        (186, 97, 211) => String::from("Orchid"),
        (23, 25, 42) => String::from("Ink"),
        (233, 244, 101) => String::from("Citron"),
        // Okabe-Ito
        (0, 114, 178) => String::from("Blue"),
        (213, 94, 0) => String::from("Vermilion"),
        (0, 158, 115) => String::from("Green"),
        (230, 159, 0) => String::from("Orange"),
        (86, 180, 233) => String::from("Sky Blue"),
        (204, 121, 167) => String::from("Purple"),
        (240, 228, 66) => String::from("Yellow"),
        // Flexoki / Nature / Tol / common scientific swatches
        (32, 94, 166) | (31, 119, 180) | (55, 126, 184) | (68, 119, 170) => String::from("Blue"),
        (175, 48, 41) | (214, 39, 40) | (228, 26, 28) | (238, 102, 119) | (204, 51, 17) => String::from("Red"),
        (102, 128, 11) | (44, 160, 44) | (77, 175, 74) | (34, 136, 51) => String::from("Green"),
        (188, 82, 21) | (255, 127, 14) | (255, 127, 0) | (238, 119, 51) => String::from("Orange"),
        (94, 64, 157) | (148, 103, 189) | (152, 78, 163) | (170, 51, 119) => String::from("Purple"),
        (36, 131, 123) | (23, 190, 207) | (102, 204, 238) | (51, 187, 238) | (0, 153, 136) => String::from("Teal"),
        (173, 131, 1) | (188, 189, 34) | (204, 187, 68) => String::from("Yellow"),
        (160, 47, 111) | (227, 119, 194) | (247, 129, 191) => String::from("Magenta"),
        (140, 86, 75) | (166, 86, 40) => String::from("Brown"),
        (187, 187, 187) => String::from("Light Gray"),
        _ => format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b),
    }
}

pub(super) fn render_series_color_picker(
    ui: &mut egui::Ui,
    target: SeriesTarget<'_>,
    subset_indices: &[usize],
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let SeriesTarget { gs, targets, sel_idx, apply_all, .. } = target;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let uniform = uniform_rgb(targets);
    let value_text = uniform.map_or_else(|| tr(locale, "inspector.mixed").to_owned(), |c| human_series_color_name(locale, c));
    let swatch = uniform.map(|c| rgba8_to_color32(c.with_alpha(255)));

    let mut choices: Vec<(String, String, Rgba8, Option<usize>)> = Vec::with_capacity(10);
    let mut has_black = false;
    let mut has_gray = false;
    for (i, &c) in gs.spec.palette.swatches().iter().take(8).enumerate() {
        if c.r == 0 && c.g == 0 && c.b == 0 {
            has_black = true;
        }
        if c.r == 119 && c.g == 119 && c.b == 119 {
            has_gray = true;
        }
        choices.push((format!("inspector.graph.color.{i}"), human_series_color_name(locale, c), c, Some(i)));
    }
    if !has_black {
        choices.push((String::from("inspector.graph.color.black"), tr(locale, "inspector.color.black").to_owned(), Rgba8::BLACK, None));
    }
    if !has_gray {
        choices.push((String::from("inspector.graph.color.gray"), tr(locale, "inspector.color.gray").to_owned(), Rgba8::rgb(119, 119, 119), None));
    }

    let is_open = state.graph_inspector.active_popup == Some(GraphInspectorPopup::SeriesColor);
    let (trig_resp, trig_clicked) = crate::egui_shell::trailing_studio::helpers::studio_menu_trigger(
        ui,
        tokens,
        meta,
        &crate::egui_shell::trailing_studio::helpers::StudioMenuTriggerSpec {
            widget_id: "inspector.graph.series_color",
            label: tr(locale, "inspector.graph.color"),
            value_text: &value_text,
            is_mixed: uniform.is_none(),
            tooltip: tr(locale, "studio.tip.palette_choose"),
            swatch,
            open: is_open,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSeries"),
        },
        None,
    );
    if trig_clicked {
        state.graph_inspector.active_popup = if is_open { None } else { Some(GraphInspectorPopup::SeriesColor) };
    }
    if state.graph_inspector.active_popup != Some(GraphInspectorPopup::SeriesColor) || !ctx_in.enabled {
        return;
    }

    let popup_id = egui::Id::unique(("inspector_graph_color_popup", gs.id.as_str()));
    let popup_w = trig_resp.rect.width().max(168.0);
    let row_h = tokens.metrics.min_hit_target_pt.max(24.0);
    let pad = tokens.metrics.space_xs;
    let total_h = (choices.len() as f32) * row_h + pad * 2.0;
    let screen = ui.ctx().content_rect();
    let pos_x = trig_resp.rect.left().clamp_or_lo(screen.left() + 4.0, (screen.right() - popup_w - 4.0).max(screen.left() + 4.0));
    let below_y = trig_resp.rect.bottom() + 2.0;
    let pos_y = if below_y + total_h <= screen.bottom() - 4.0 { below_y } else { (trig_resp.rect.top() - total_h - 2.0).max(screen.top() + 4.0) };

    let mut picked: Option<(Rgba8, Option<usize>)> = None;
    let mut row_ids: Vec<egui::Id> = Vec::with_capacity(choices.len());
    let mut focused_idx: Option<usize> = None;
    // popup-size-exempt: fixed-width series color swatch popover with painted color circles
    let area_resp = egui::Area::new(popup_id)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(egui::pos2(pos_x, pos_y))
        .show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(tokens.surface_bg)
                .stroke(egui::Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
                .corner_radius(CornerRadius::same(tokens.metrics.radius_lg))
                .inner_margin(egui::Margin::same(pad as i8))
                .shadow(tokens.elevation_float.ambient)
                .show(ui, |ui| {
                    ui.set_min_width(popup_w - pad * 2.0);
                    ui.set_max_width(popup_w - pad * 2.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (idx, (wid, lbl, col, slot_opt)) in choices.iter().enumerate() {
                        let is_selected = uniform.is_some_and(|cur| col.r == cur.r && col.g == cur.g && col.b == cur.b);
                        let (row_rect, mut resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                        row_ids.push(resp.id);
                        if resp.has_focus() {
                            focused_idx = Some(idx);
                        }
                        let mut ellipsized = false;
                        if ui.is_rect_visible(row_rect) {
                            let bg = if resp.is_pointer_button_down_on() {
                                tokens.pressed_bg
                            } else if resp.hovered() {
                                tokens.hover_bg
                            } else if is_selected {
                                tokens.active_bg
                            } else {
                                Color32::TRANSPARENT
                            };
                            let focus_stroke =
                                if resp.has_focus() { Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring) } else { Stroke::NONE };
                            if bg != Color32::TRANSPARENT || focus_stroke != Stroke::NONE {
                                crate::egui_shell::ui_kit::paint_rect_snapped(
                                    ui.painter(),
                                    row_rect,
                                    CornerRadius::same(tokens.metrics.radius_sm),
                                    bg,
                                    focus_stroke,
                                    StrokeKind::Inside,
                                );
                            }
                            let dot_r = 5.5_f32;
                            let dot_center = egui::pos2(row_rect.left() + 12.0, row_rect.center().y);
                            let fill = rgba8_to_color32(col.with_alpha(255));
                            ui.painter().circle(dot_center, dot_r, fill, egui::Stroke::new(1.0, tokens.border));
                            let fg = if is_selected { tokens.text_strong } else { tokens.text_primary };
                            let text_x = dot_center.x + dot_r + 8.0;
                            let max_lbl_w = (row_rect.right() - text_x - 18.0).max(24.0);
                            let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(
                                ui.painter(),
                                lbl,
                                egui::FontId::proportional(tokens.metrics.font_ui_body_pt),
                                fg,
                                max_lbl_w,
                                false,
                            );
                            ellipsized = elided;
                            let text_y = crate::egui_shell::ui_kit::centered_singleline_text_y(ui.painter(), row_rect, &galley);
                            ui.painter().with_clip_rect(row_rect).galley(egui::pos2(text_x, text_y), galley, fg);
                            if is_selected {
                                ui.painter().text(
                                    egui::pos2(row_rect.right() - 10.0, row_rect.center().y),
                                    egui::Align2::CENTER_CENTER,
                                    "✓",
                                    egui::FontId::proportional(tokens.metrics.font_ui_small_pt),
                                    tokens.text_strong,
                                );
                            }
                        }
                        let ak_lbl = lbl.clone();
                        resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::MenuItem, true, is_selected, ak_lbl.clone()));
                        if ellipsized {
                            resp = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(lbl));
                        }
                        meta.record_response(
                            ui,
                            &resp,
                            crate::egui_shell::FrameInspectEntryInput {
                                widget_id: wid,
                                role: "menuitem",
                                label: lbl,
                                command_id: Some("graph.setSeries"),
                                value: Some(json!({ "selected": is_selected })),
                                enabled: true,
                                disabled_reason: None,
                                z_layer: crate::inspect::ZLayer::DropdownMenu,
                                ellipsized,
                                full_label: ellipsized.then_some(lbl.as_str()),
                            },
                        );
                        if resp.clicked() {
                            picked = Some((*col, *slot_opt));
                        }
                    }
                });
        })
        .response;

    meta.record_response(
        ui,
        &area_resp,
        crate::egui_shell::FrameInspectEntryInput {
            widget_id: "popup.inspector.graph.series_color",
            role: "menu",
            label: tr(locale, "inspector.graph.series_color"),
            command_id: Some("graph.setSeries"),
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: crate::inspect::ZLayer::DropdownMenu,
            ellipsized: false,
            full_label: None,
        },
    );

    if let Some((color, slot_opt)) = picked {
        state.graph_inspector.active_popup = None;
        let mut fields = Map::new();
        fields.insert(String::from("color"), json!(color));
        fields.insert(String::from("palette_slot"), json!(slot_opt));
        if !subset_indices.is_empty() {
            super::subset_overrides::push_subset_series_patch(gs, subset_indices, fields, intents);
        } else {
            push_series_patch(gs, sel_idx, apply_all, fields, intents);
        }
        return;
    }

    if !row_ids.is_empty() {
        let down = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::ArrowDown);
        let up = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::ArrowUp);
        if down || up {
            let len = row_ids.len();
            let next_idx = match (focused_idx, down) {
                (Some(cur), true) => (cur + 1) % len,
                (Some(cur), false) => (cur + len - 1) % len,
                (None, true) => 0,
                (None, false) => len - 1,
            };
            ui.ctx().memory_mut(|m| m.request_focus(row_ids[next_idx]));
        }
    }

    let esc_pressed = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Escape);
    let clicked_outside = !trig_clicked
        && ui.input(|i| i.pointer.any_pressed())
        && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| !area_resp.rect.contains(p) && !trig_resp.rect.contains(p));
    if esc_pressed || clicked_outside {
        state.graph_inspector.active_popup = None;
        if esc_pressed {
            ui.ctx().memory_mut(|m| m.request_focus(trig_resp.id));
        }
    }
}

const fn preview_filter_to_cvd_kind(filter: CanvasPreviewFilter) -> Option<CvdKind> {
    match filter {
        CanvasPreviewFilter::Normal => None,
        CanvasPreviewFilter::Protanopia => Some(CvdKind::Protanopia),
        CanvasPreviewFilter::Deuteranopia => Some(CvdKind::Deuteranopia),
        CanvasPreviewFilter::Tritanopia => Some(CvdKind::Tritanopia),
        CanvasPreviewFilter::GrayscalePrint => Some(CvdKind::Achromatopsia),
    }
}

pub(super) fn render_cvd_preview_section(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let cur_filter = app.preview_filter;
    state.graph_inspector.cvd_preview = preview_filter_to_cvd_kind(cur_filter);

    studio_section_header_with_tooltip(ui, tokens, tr(locale, "cmd.ui.previewFilter.set"), None, true, tr(locale, "tooltip.studio.data.cvd_section"));

    let cvd_tip = tr(locale, "studio.tip.cvd_sim");
    let cur_cvd_lbl = match cur_filter {
        CanvasPreviewFilter::Normal => tr(locale, "inspector.cvd.normal"),
        CanvasPreviewFilter::Protanopia => tr(locale, "inspector.cvd.protan"),
        CanvasPreviewFilter::Deuteranopia => tr(locale, "inspector.cvd.deutan"),
        CanvasPreviewFilter::Tritanopia => tr(locale, "inspector.cvd.tritan"),
        CanvasPreviewFilter::GrayscalePrint => tr(locale, "inspector.cvd.grayscale"),
    };
    let cvd_opts = [
        StudioDropdownOption::new(
            "inspector.graph.cvd.none",
            tr(locale, "inspector.cvd.normal"),
            cur_filter == CanvasPreviewFilter::Normal,
            CanvasPreviewFilter::Normal,
        ),
        StudioDropdownOption::new(
            "inspector.graph.cvd.protan",
            tr(locale, "inspector.cvd.protan"),
            cur_filter == CanvasPreviewFilter::Protanopia,
            CanvasPreviewFilter::Protanopia,
        ),
        StudioDropdownOption::new(
            "inspector.graph.cvd.deutan",
            tr(locale, "inspector.cvd.deutan"),
            cur_filter == CanvasPreviewFilter::Deuteranopia,
            CanvasPreviewFilter::Deuteranopia,
        ),
        StudioDropdownOption::new(
            "inspector.graph.cvd.tritan",
            tr(locale, "inspector.cvd.tritan"),
            cur_filter == CanvasPreviewFilter::Tritanopia,
            CanvasPreviewFilter::Tritanopia,
        ),
        StudioDropdownOption::new(
            "inspector.graph.cvd.achroma",
            tr(locale, "inspector.cvd.grayscale"),
            cur_filter == CanvasPreviewFilter::GrayscalePrint,
            CanvasPreviewFilter::GrayscalePrint,
        ),
    ];
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::CvdPreview,
            widget_id: "inspector.graph.cvd_preview",
            label: tr(locale, "inspector.graph.cvd_preview"),
            value_text: cur_cvd_lbl,
            is_mixed: false,
            tooltip: cvd_tip,
            swatch: None,
            enabled: ctx_in.enabled,
            command_id: Some("ui.previewFilter.set"),
            popup_id: egui::Id::unique(("inspector_graph_cvd_preview_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.cvd_preview",
            popup_title: tr(locale, "cmd.ui.previewFilter.set"),
        },
        &cvd_opts,
        None,
        |picked| {
            state.graph_inspector.cvd_preview = preview_filter_to_cvd_kind(picked);
            if picked != cur_filter {
                intents.push(UiIntent::SetPreviewFilter { filter: picked });
            }
        },
    );

    let sw_count = gs.spec.palette.swatches().len().min(8);
    let sw_gap = tokens.metrics.space_xxs;
    let sw_h = tokens.metrics.space_md + tokens.metrics.space_xs;
    let sw_r = CornerRadius::same(tokens.metrics.radius_sm);
    let sw_stroke = Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider);
    studio_two_col_row(ui, tokens, tr(locale, "inspector.graph.swatch"), ctx_in.enabled, |row, right_w| {
        row.spacing_mut().item_spacing.x = sw_gap;
        let sw_w = ((right_w - sw_gap * 7.0) / 8.0).clamp_or_lo(10.0, tokens.metrics.space_xl);
        for idx in 0..sw_count {
            let shown = simulate_preview_filter(gs.spec.palette.color_at(idx), cur_filter);
            let (r, _) = row.allocate_exact_size(Vec2::new(sw_w, sw_h), Sense::hover());
            if row.is_rect_visible(r) {
                crate::egui_shell::ui_kit::paint_rect_snapped(row.painter(), r, sw_r, rgba8_to_color32(shown), sw_stroke, StrokeKind::Inside);
            }
        }
    });
}
