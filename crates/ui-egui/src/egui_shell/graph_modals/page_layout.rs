//! `Page Layout Composer` modal body (`gui-layout-spec.md` §8.12).

use curvebook_doc::{JournalWidthPreset, LayoutItem, PageOrientation, PanelBadgeStyle, PhysicalUnit, RectPt, SheetId};
use egui::Ui;
use serde_json::json;

use crate::dialogs_canvas::{PAGE_PRESETS, PageLayoutComposerState};
use crate::egui_shell::form_ctx::{FormCtx, ModalButtonSpec, SegmentItem, StepperRowSpec};
use crate::egui_shell::ui_kit::{
    ButtonRole, TooltipMode, TooltipSpec, centered_singleline_text_y, egui_button, settings_card, show_tooltip_with_mode,
};
use crate::egui_shell::unit_spinners::{studio_label_galley, studio_two_col_gap, studio_two_col_widths};
use crate::egui_shell::widgets::dropdown;
use crate::egui_shell::{FrameInspectEntryInput, UiIntent};
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::helpers::GraphModalCtx;
use super::state::GraphModalEguiState;

fn layout_item_id(item: &LayoutItem) -> &str {
    match item {
        LayoutItem::LiveGraph { id, .. }
        | LayoutItem::LiveTable { id, .. }
        | LayoutItem::TextCallout { id, .. }
        | LayoutItem::EmbeddedImage { id, .. } => id.as_str(),
    }
}

/// Generate a unique callout item ID avoiding collisions with any existing `items` (`AUD-10-53`).
pub(super) fn next_unique_callout_id(items: &[LayoutItem]) -> String {
    let mut n = items.len().saturating_add(1);
    loop {
        let candidate = format!("callout-{n}");
        if !items.iter().any(|it| layout_item_id(it) == candidate) {
            return candidate;
        }
        n = n.saturating_add(1);
    }
}

/// Widget id and label of a page-size preset in the dropdown.
fn page_preset_option(locale: &str, preset: JournalWidthPreset) -> (&'static str, &'static str) {
    match preset {
        JournalWidthPreset::SingleColumn85Mm => ("layout.journal_width_preset.SingleColumn85Mm", tr(locale, "export.journal_width.single_85mm")),
        JournalWidthPreset::SingleColumn89Mm => ("layout.journal_width_preset.SingleColumn89Mm", tr(locale, "export.journal_width.single_89mm")),
        JournalWidthPreset::OneAndHalfColumn120Mm => {
            ("layout.journal_width_preset.OneAndHalfColumn120Mm", tr(locale, "export.journal_width.one_half_120mm"))
        }
        JournalWidthPreset::OneAndHalfColumn136Mm => {
            ("layout.journal_width_preset.OneAndHalfColumn136Mm", tr(locale, "export.journal_width.one_half_136mm"))
        }
        JournalWidthPreset::DoubleColumn174Mm => ("layout.journal_width_preset.DoubleColumn174Mm", tr(locale, "export.journal_width.double_174mm")),
        JournalWidthPreset::DoubleColumn183Mm => ("layout.journal_width_preset.DoubleColumn183Mm", tr(locale, "export.journal_width.double_183mm")),
        JournalWidthPreset::A4Portrait => ("layout.journal_width_preset.A4Portrait", tr(locale, "export.journal_width.a4_portrait")),
        JournalWidthPreset::A4Landscape => ("layout.journal_width_preset.A4Landscape", tr(locale, "export.journal_width.a4_landscape")),
        JournalWidthPreset::LetterPortrait => ("layout.journal_width_preset.LetterPortrait", tr(locale, "export.journal_width.letter_portrait")),
        JournalWidthPreset::LetterLandscape => ("layout.journal_width_preset.LetterLandscape", tr(locale, "export.journal_width.letter_landscape")),
    }
}

/// Name of the page the dialog will keep: a preset, or "Custom" with the page size.
fn page_size_label(draft: &PageLayoutComposerState, gctx: &GraphModalCtx<'_>) -> String {
    if let Some(preset) = draft.matching_preset() {
        return page_preset_option(gctx.locale, preset).1.to_owned();
    }
    let spec = draft.to_layout_spec();
    let page = spec.page_size_pt();
    let tenths = |pt: f64| (spec.unit.from_points(pt) * 10.0).round() / 10.0;
    let unit = match spec.unit {
        PhysicalUnit::Millimeters => "mm",
        PhysicalUnit::Centimeters => "cm",
        PhysicalUnit::Inches => "in",
        PhysicalUnit::Points => "pt",
    };
    let size = crate::grid_view::localize_decimal_str(format!("{} × {} {unit}", tenths(page.width), tenths(page.height)), &gctx.app.locale_preset);
    format!("{} ({size})", tr(gctx.locale, "export.journal_width.custom"))
}

fn render_layout_two_col_row<R>(
    ui: &mut Ui,
    tokens: &crate::egui_shell::Tokens,
    label: &str,
    tooltip: Option<&str>,
    add_control: impl FnOnce(&mut Ui, f32) -> R,
) -> R {
    let avail_w = ui.available_width().max(110.0);
    let gap = studio_two_col_gap(tokens);
    let (label_w, ctrl_w) = studio_two_col_widths(avail_w, tokens);
    let clean_label = label.trim_end_matches([':', '：', ' ']);
    let lbl_fg = tokens.text_muted;
    let (galley, ellipsized, row_h) = studio_label_galley(ui.painter(), clean_label, lbl_fg, label_w, tokens);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = gap;
        let (lbl_rect, lbl_resp) = row.allocate_exact_size(egui::Vec2::new(label_w, row_h), egui::Sense::hover());
        if row.is_rect_visible(lbl_rect) {
            let lbl_y = if galley.rows.len() <= 1 {
                centered_singleline_text_y(row.painter(), lbl_rect, &galley)
            } else {
                lbl_rect.center().y - galley.size().y * 0.5
            };
            row.painter().with_clip_rect(lbl_rect).galley(egui::Pos2::new(lbl_rect.left(), lbl_y), galley, lbl_fg);
        }
        if let Some(tip) = tooltip.map(str::trim).filter(|s| !s.is_empty()) {
            let _ = show_tooltip_with_mode(&lbl_resp, tokens, TooltipSpec::new(clean_label).with_summary(tip), TooltipMode::ModalAlwaysOpen);
        } else if ellipsized {
            let _ = show_tooltip_with_mode(&lbl_resp, tokens, TooltipSpec::new(clean_label), TooltipMode::ModalAlwaysOpen);
        }
        row.allocate_ui_with_layout(egui::Vec2::new(ctrl_w, row_h), egui::Layout::top_down(egui::Align::Min), |ctrl_ui| {
            ctrl_ui.set_width(ctrl_w);
            add_control(ctrl_ui, ctrl_w)
        })
        .inner
    })
    .inner
}

pub(super) fn render_page_layout_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    let mut draft = gctx.app.canvas_dialogs.page_layout.clone();
    let mut dirty = false;
    let tokens = gctx.tokens;
    let locale = gctx.locale;

    settings_card(ui, tokens, None, |ui| {
        let preset_lbl = tr(locale, "export.journal_width");
        let preset_tip = tr(locale, "tooltip.graph.layout.preset");
        let current_preset = draft.matching_preset();
        let selected_preset_lbl = page_size_label(&draft, gctx);
        let mut picked_preset: Option<JournalWidthPreset> = None;
        let mut popup_items: Vec<(&'static str, &'static str, egui::Response, bool)> = Vec::new();
        render_layout_two_col_row(ui, tokens, preset_lbl, Some(preset_tip), |ctrl_ui, ctrl_w| {
            let dd = dropdown("layout.journal_width_preset", selected_preset_lbl.as_str())
                .width(ctrl_w)
                .emphasized_border(true)
                .accessible_name(preset_lbl)
                .show_ui(ctrl_ui, |pop_ui| {
                    for preset in PAGE_PRESETS {
                        let (wid, lbl) = page_preset_option(locale, preset);
                        let is_sel = current_preset == Some(preset);
                        let resp = pop_ui.add_sized(
                            egui::Vec2::new(pop_ui.available_width().max(120.0), tokens.metrics.min_hit_target_pt),
                            egui_button(pop_ui, lbl, ButtonRole::Toggle, is_sel),
                        );
                        if resp.clicked() {
                            picked_preset = Some(preset);
                        }
                        popup_items.push((wid, lbl, resp, is_sel));
                    }
                });
            let trigger_resp =
                show_tooltip_with_mode(&dd.response, tokens, TooltipSpec::new(preset_lbl).with_summary(preset_tip), TooltipMode::ModalAlwaysOpen);
            FormCtx::modal(ctrl_ui, tokens, gctx.meta).record_modal_entry(
                &trigger_resp,
                FrameInspectEntryInput::new("layout.journal_width_preset", "combobox", preset_lbl)
                    .value(Some(json!(selected_preset_lbl)))
                    .ellipsized(dd.ellipsized),
            );
        });
        for (wid, lbl, resp, is_sel) in popup_items {
            let mut entry = FrameInspectEntryInput::new(wid, "menuitem", lbl).value(Some(json!({ "selected": is_sel })));
            entry.z_layer = ZLayer::ModalDropdown;
            gctx.meta.record_response(ui, &resp, entry);
        }
        if let Some(preset) = picked_preset {
            draft.apply_preset(preset);
            dirty = true;
        }

        ui.add_space(tokens.metrics.space_xs);
        render_grid_and_orientation_row(ui, gctx, &mut draft, &mut dirty);

        ui.add_space(tokens.metrics.space_xs);
        let align_lbl = tr(locale, "inspector.layout.align_origins");
        let align_tip = tr(locale, "tooltip.graph.layout.align_origins");
        if gctx.form(ui).modal_checkbox_with_tooltip(
            "layout.align_plot_origins",
            align_lbl,
            draft.align_plot_origins,
            &ControlEnablement::enabled(),
            align_tip,
        ) {
            draft.align_plot_origins = !draft.align_plot_origins;
            dirty = true;
        }

        ui.add_space(tokens.metrics.space_xs);
        let picked_badge = render_layout_two_col_row(ui, tokens, "Panel Badges", Some(tr(locale, "tooltip.graph.layout.badges")), |ctrl_ui, _| {
            FormCtx::modal(ctrl_ui, tokens, gctx.meta).segmented_row([
                SegmentItem::new(
                    "layout.badge.UpperCaseLetters",
                    "A, B, C",
                    PanelBadgeStyle::UpperCaseLetters,
                    draft.panel_badges == PanelBadgeStyle::UpperCaseLetters,
                ),
                SegmentItem::new(
                    "layout.badge.LowerCaseLetters",
                    "a, b, c",
                    PanelBadgeStyle::LowerCaseLetters,
                    draft.panel_badges == PanelBadgeStyle::LowerCaseLetters,
                ),
                SegmentItem::new("layout.badge.None", "None", PanelBadgeStyle::None, draft.panel_badges == PanelBadgeStyle::None),
            ])
        });
        if let Some(st) = picked_badge {
            draft.panel_badges = st;
            dirty = true;
        }
    });

    ui.add_space(tokens.metrics.space_md);
    let add_callout_lbl = tr(locale, "layout.add_callout");
    let add_btn_w = crate::egui_shell::ui_kit::measure_button_fit_width(ui, tokens, add_callout_lbl, 88.0);
    let input_w = (gctx.body_w - add_btn_w - tokens.metrics.space_md).max(110.0);
    ui.horizontal(|ui| {
        ui.set_max_width(gctx.body_w);
        let edit = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.page_callout_draft).desired_width(input_w))
        });
        gctx.form(ui).record_input(&edit, "layout.callout_input", "Callout text", &state.page_callout_draft, true);
        let has_callout_text = !state.page_callout_draft.trim().is_empty();
        if gctx
            .form(ui)
            .modal_button(ModalButtonSpec {
                widget_id: "layout.add_callout",
                label: add_callout_lbl,
                command_id: None,
                selected: false,
                enabled: has_callout_text,
                disabled_reason: (!has_callout_text).then_some("Enter callout text first"),
                primary: false,
                ranked: true,
            })
            .clicked()
            && has_callout_text
        {
            let id = next_unique_callout_id(&draft.items);
            draft.items.push(LayoutItem::TextCallout {
                id,
                markdown: state.page_callout_draft.trim().to_owned(),
                bounds_pt: RectPt::new(24.0, 24.0, 180.0, 28.0),
                font_size_pt: 11.0,
            });
            state.page_callout_draft.clear();
            dirty = true;
        }
    });
    ui.add_space(tokens.metrics.space_xs);
    ui.label(egui::RichText::new(format!("Layout items: {}", draft.items.len())).color(tokens.text_muted));

    if dirty {
        gctx.intents.push(UiIntent::UpdatePageLayoutState(Box::new(draft)));
    }
}

fn render_grid_and_orientation_row(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>, draft: &mut PageLayoutComposerState, dirty: &mut bool) {
    let (label_w, _) = studio_two_col_widths(ui.available_width().max(110.0), gctx.tokens);
    let rows_str = draft.rows.to_string();
    let row_step = gctx.form(ui).stepper_row(StepperRowSpec::new("layout.rows", "Rows", &rows_str).with_label_width(label_w));
    if row_step < 0 && draft.rows > 1 {
        draft.rows = draft.rows.saturating_sub(1).max(1);
        *dirty = true;
    } else if row_step > 0 && draft.rows < 6 {
        draft.rows = draft.rows.saturating_add(1).min(6);
        *dirty = true;
    }

    ui.add_space(gctx.tokens.metrics.space_xs);
    let cols_str = draft.cols.to_string();
    let col_step = gctx.form(ui).stepper_row(StepperRowSpec::new("layout.cols", "Cols", &cols_str).with_label_width(label_w));
    if col_step < 0 && draft.cols > 1 {
        draft.cols = draft.cols.saturating_sub(1).max(1);
        *dirty = true;
    } else if col_step > 0 && draft.cols < 6 {
        draft.cols = draft.cols.saturating_add(1).min(6);
        *dirty = true;
    }

    ui.add_space(gctx.tokens.metrics.space_xs);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "layout.arrange",
                    label: tr(gctx.locale, "layout.auto_arrange"),
                    command_id: None,
                    selected: false,
                    enabled: true,
                    disabled_reason: None,
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.layout.auto_arrange"),
            )
            .clicked()
        {
            let gids: Vec<SheetId> = gctx.app.document().graph_sheets.iter().map(|g| g.id.clone()).collect();
            draft.arrange_grid(&gids, 24.0, 12.0);
            *dirty = true;
        }
        let orient_lbl = match draft.orientation {
            PageOrientation::Portrait => "Portrait",
            PageOrientation::Landscape => "Landscape",
        };
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "layout.orientation",
                    label: orient_lbl,
                    command_id: None,
                    selected: true,
                    enabled: true,
                    disabled_reason: None,
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.layout.orientation"),
            )
            .clicked()
        {
            let next_orientation = match draft.orientation {
                PageOrientation::Portrait => PageOrientation::Landscape,
                PageOrientation::Landscape => PageOrientation::Portrait,
            };
            draft.set_orientation(next_orientation);
            *dirty = true;
        }
    });
}
