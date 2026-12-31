//! `Pairwise Comparisons` modal body (`gui-layout-spec.md` §8.11).

use curvebook_doc::{BracketLabelMode, BracketStyle, CldOrdering, PairwiseDisplayMode};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::egui_shell::form_ctx::{FormCtx, ModalButtonSpec};
use crate::egui_shell::{FrameInspectMeta, UiIntent};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::helpers::{ButtonEntry, GraphModalCtx, record_button};
use super::state::GraphModalEguiState;

pub(super) fn render_pairwise_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    let mut draft = gctx.app.canvas_dialogs.pairwise.clone();
    let mut dirty = false;

    if !draft.available_result_ids.is_empty() {
        let doc = gctx.app.document();
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default()).label_with_tooltip(
                "Source Analysis:",
                "Choose which statistical comparison result sheet supplies pairwise P values and CLD letters.",
            );
            for (idx, rid) in draft.available_result_ids.iter().enumerate() {
                let selected = draft.selected_result_sheet_id.as_ref() == Some(rid);
                let title = doc.result_sheet(rid).map_or_else(|| rid.as_str().to_owned(), |r| r.title().to_owned());
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("pairwise.source.{idx}"),
                        label: &title,
                        command_id: None,
                        selected,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                    && !selected
                {
                    draft.selected_result_sheet_id = Some(rid.clone());
                    dirty = true;
                }
            }
        });
        ui.add_space(4.0);
    }

    let brackets_enabled = draft.display_mode != PairwiseDisplayMode::CompactLetterDisplayOnly;
    let brackets_reason = (!brackets_enabled).then_some("Enable Brackets display mode first");
    let brackets_en = brackets_reason.map_or_else(ControlEnablement::enabled, ControlEnablement::disabled);
    let auto_add_enabled = brackets_enabled && !draft.available_result_ids.is_empty();
    let auto_add_reason = if !brackets_enabled {
        brackets_reason
    } else if draft.available_result_ids.is_empty() {
        Some("Run pairwise statistical comparison first")
    } else {
        None
    };

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "pairwise.auto_add",
                    label: tr(gctx.locale, "pairwise.auto_add"),
                    command_id: None,
                    selected: false,
                    enabled: auto_add_enabled,
                    disabled_reason: auto_add_reason,
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.pairwise.auto_add"),
            )
            .clicked()
            && auto_add_enabled
        {
            draft.auto_add_from_analysis(gctx.app.document());
            dirty = true;
        }
        let remove_enabled = !draft.brackets.is_empty();
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "pairwise.remove_all",
                    label: crate::i18n::tr_or_fallback(gctx.locale, "pairwise.remove_all", "Remove All"),
                    command_id: None,
                    selected: false,
                    enabled: remove_enabled,
                    disabled_reason: (!remove_enabled).then_some("No comparison brackets to remove"),
                    primary: false,
                    ranked: true,
                },
                "Remove all comparison brackets from this graph (undoable).",
            )
            .clicked()
            && remove_enabled
        {
            draft.brackets.clear();
            draft.brackets_dirty = true;
            dirty = true;
        }
        let sig_only_lbl = tr(gctx.locale, "pairwise.show_significant_only");
        let hide_ns_tip = tr(gctx.locale, "tooltip.graph.pairwise.hide_ns");
        if gctx.form(ui).modal_checkbox_with_tooltip(
            "pairwise.hide_non_significant",
            sig_only_lbl,
            draft.hide_non_significant,
            &brackets_en,
            hide_ns_tip,
        ) && brackets_enabled
        {
            draft.hide_non_significant = !draft.hide_non_significant;
            draft.brackets_dirty = true;
            dirty = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(gctx.locale, "pairwise.display_mode"), tr(gctx.locale, "tooltip.graph.pairwise.display_mode"));
        for (lbl, mode) in [
            ("Brackets Only", PairwiseDisplayMode::BracketsOnly),
            ("CLD Only", PairwiseDisplayMode::CompactLetterDisplayOnly),
            ("Brackets + CLD", PairwiseDisplayMode::BracketsAndCompactLetterDisplay),
        ] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("pairwise.mode.{mode:?}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.display_mode == mode,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                draft.display_mode = mode;
                draft.cld_enabled = mode != PairwiseDisplayMode::BracketsOnly;
                dirty = true;
            }
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(gctx.locale, "pairwise.bracket_style"), tr(gctx.locale, "tooltip.graph.pairwise.bracket_style"));
        for (lbl, st) in [
            ("Square", BracketStyle::Square),
            ("Half Tick", BracketStyle::HalfTick),
            ("Flat Line", BracketStyle::FlatLine),
            ("Curly", BracketStyle::CurlyBrace),
        ] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("pairwise.bracket.{st:?}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.bracket_style == st,
                    enabled: brackets_enabled,
                    disabled_reason: brackets_reason,
                },
                gctx.tokens,
            )
            .clicked()
                && brackets_enabled
            {
                draft.bracket_style = st;
                draft.brackets_dirty = true;
                dirty = true;
            }
        }
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(gctx.locale, "pairwise.labels"), tr(gctx.locale, "tooltip.graph.pairwise.labels"));
        for (lbl, lm) in [("Stars", BracketLabelMode::SummaryStars), ("Numeric p/q", BracketLabelMode::NumericPOrQ)] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("pairwise.label.{lm:?}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.label_mode == lm,
                    enabled: brackets_enabled,
                    disabled_reason: brackets_reason,
                },
                gctx.tokens,
            )
            .clicked()
                && brackets_enabled
            {
                draft.label_mode = lm;
                draft.brackets_dirty = true;
                dirty = true;
            }
        }
        let custom_labels: Vec<&str> = draft
            .brackets
            .iter()
            .filter_map(|b| match &b.label_mode {
                BracketLabelMode::Custom(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        if matches!(draft.label_mode, BracketLabelMode::Custom(_)) || !custom_labels.is_empty() {
            ui.label(egui::RichText::new("Typed text (custom)").size(gctx.tokens.metrics.font_ui_body_pt).color(gctx.tokens.warning));
        }
    });

    ui.add_space(4.0);
    let cld_enabled = draft.cld_enabled;
    let cld_reason = (!cld_enabled).then_some("Enable Compact Letter Display mode first");
    ui.add_enabled_ui(cld_enabled, |ui| {
        state.cld_font_spinner.refuse_out_of_range = true;
        let font_cfg = ScrubUnitFieldConfig {
            step_per_pt: 0.5,
            decimals: 1,
            enabled: cld_enabled,
            disabled_reason: cld_reason,
            allow_unit_switch: false,
            ..ScrubUnitFieldConfig::new("pairwise.cld_font_size", "CLD Font Size", 6.0, 24.0)
        };
        let f_out = render_scrub_unit_field(ui, draft.cld_font_size_pt, &mut state.cld_font_spinner, font_cfg, gctx.tokens, gctx.meta);
        if cld_enabled && let Some(v) = f_out.committed_value {
            draft.cld_font_size_pt = v.clamp_or_lo(1.0, 144.0);
            dirty = true;
        }

        state.cld_offset_spinner.refuse_out_of_range = true;
        let off_cfg = ScrubUnitFieldConfig {
            step_per_pt: 1.0,
            decimals: 1,
            enabled: cld_enabled,
            disabled_reason: cld_reason,
            allow_unit_switch: false,
            ..ScrubUnitFieldConfig::new("pairwise.cld_offset", "CLD Offset", 0.0, 48.0)
        };
        let o_out = render_scrub_unit_field(ui, draft.cld_offset_pt, &mut state.cld_offset_spinner, off_cfg, gctx.tokens, gctx.meta);
        if cld_enabled && let Some(v) = o_out.committed_value {
            draft.cld_offset_pt = v.clamp_or_lo(0.0, 200.0);
            draft.cld_offset_explicit = true;
            dirty = true;
        }

        let cld_en = cld_reason.map_or_else(ControlEnablement::enabled, ControlEnablement::disabled);
        let cld_tip = tr(gctx.locale, "tooltip.graph.pairwise.cld_uppercase");
        if gctx.form(ui).modal_checkbox_with_tooltip("pairwise.cld_uppercase", "Uppercase CLD letters (A, AB)", draft.cld_uppercase, &cld_en, cld_tip)
            && cld_enabled
        {
            draft.cld_uppercase = !draft.cld_uppercase;
            dirty = true;
        }
        let desc = draft.cld_ordering == CldOrdering::DescendingMean;
        if FormCtx::modal(ui, gctx.tokens, gctx.meta)
            .modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "pairwise.cld_ordering",
                    label: if desc { "Order: Descending Mean" } else { "Order: Ascending Mean" },
                    command_id: None,
                    selected: true,
                    enabled: cld_enabled,
                    disabled_reason: cld_reason,
                    primary: false,
                    ranked: true,
                },
                tr(gctx.locale, "tooltip.graph.pairwise.cld_ordering"),
            )
            .clicked()
            && cld_enabled
        {
            draft.cld_ordering = match draft.cld_ordering {
                CldOrdering::DescendingMean => CldOrdering::AscendingMean,
                CldOrdering::AscendingMean => CldOrdering::DescendingMean,
            };
            dirty = true;
        }
    });
    ui.add_space(4.0);
    let src_res = draft.selected_result_sheet_id.as_ref().and_then(|rid| gctx.app.document().result_sheet(rid));
    let shown_count = draft.brackets.iter().filter(|b| !matches!(b.label_mode, BracketLabelMode::Custom(_))).count();
    let family_info = curvebook_chart::column_grouped::describe_comparison_family_disclosure(
        shown_count,
        src_res,
        draft.hide_non_significant.then_some("significant only"),
    );
    let status_text = match family_info.label.as_deref() {
        Some(lbl) => format!("{}: {} ({lbl})", tr(gctx.locale, "pairwise.active_brackets"), draft.brackets.len()),
        None => format!("{}: {}", tr(gctx.locale, "pairwise.active_brackets"), draft.brackets.len()),
    };
    ui.label(status_text);

    if dirty {
        gctx.intents.push(UiIntent::UpdatePairwiseState(Box::new(draft)));
    }
}
