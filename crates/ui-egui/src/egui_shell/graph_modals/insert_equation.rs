//! `Insert Model Equation` modal body (`gui-layout-spec.md` §8.11).

use curvebook_doc::EquationDisplayMode;
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::egui_shell::FrameInspectMeta;
use crate::egui_shell::form_ctx::{FormCtx, ModalButtonSpec};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::UiIntent;
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::helpers::{ButtonEntry, GraphModalCtx, record_button};
use super::state::GraphModalEguiState;

pub(super) fn render_insert_equation_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    let eq = &gctx.app.canvas_dialogs.insert_model_equation;
    if eq.available_result_ids.is_empty() {
        ui.label(egui::RichText::new(tr(gctx.locale, "modal.insert_equation.no_regression")).color(gctx.tokens.text_muted));
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
                .label_with_tooltip("Regression Result:", tr(gctx.locale, "tooltip.graph.eq.result"));
            for (idx, rid) in eq.available_result_ids.iter().enumerate() {
                let selected = eq.result_sheet_id.as_ref() == Some(rid);
                let title = gctx.app.document().result_sheet(rid).map_or_else(|| rid.as_str().to_owned(), |r| r.title().to_owned());
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("eq.result.{idx}"),
                        label: &title,
                        command_id: None,
                        selected,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    let mut next = eq.clone();
                    next.result_sheet_id = Some(rid.clone());
                    gctx.intents.push(UiIntent::UpdateInsertModelEquationState(Box::new(next)));
                }
            }
        });
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip("Display Mode:", tr(gctx.locale, "tooltip.graph.eq.display_mode"));
        for (lbl, mode, slug, tip_key) in [
            ("Substituted Values", EquationDisplayMode::Substituted, "substituted", "tooltip.graph.eq.substituted"),
            ("Symbolic Formula", EquationDisplayMode::Symbolic, "symbolic", "tooltip.graph.eq.symbolic"),
        ] {
            if FormCtx::modal(ui, gctx.tokens, gctx.meta)
                .modal_button_with_tooltip(
                    ModalButtonSpec {
                        widget_id: &format!("eq.mode.{slug}"),
                        label: lbl,
                        command_id: None,
                        selected: eq.mode == mode,
                        enabled: true,
                        disabled_reason: None,
                        primary: false,
                        ranked: true,
                    },
                    tr(gctx.locale, tip_key),
                )
                .clicked()
            {
                let mut next = eq.clone();
                next.mode = mode;
                gctx.intents.push(UiIntent::UpdateInsertModelEquationState(Box::new(next)));
            }
        }
    });

    ui.add_space(4.0);
    let font_cfg = ScrubUnitFieldConfig {
        step_per_pt: 1.0,
        decimals: 1,
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new("eq.font_size", "Equation Font Size", 6.0, 36.0)
    };
    let out = render_scrub_unit_field(ui, eq.font_size_pt, &mut state.eq_font_spinner, font_cfg, gctx.tokens, gctx.meta);
    if let Some(val) = out.committed_value {
        let mut next = eq.clone();
        next.font_size_pt = val.clamp_or_lo(6.0, 36.0);
        gctx.intents.push(UiIntent::UpdateInsertModelEquationState(Box::new(next)));
    }

    let eq_border_lbl = tr(gctx.locale, "modal.insert_equation.bordered");
    let eq_border_tip = tr(gctx.locale, "tooltip.graph.eq.bordered");
    if gctx.form(ui).modal_checkbox_with_tooltip("eq.bordered", eq_border_lbl, eq.bordered, &ControlEnablement::enabled(), eq_border_tip) {
        let mut next = eq.clone();
        next.bordered = !eq.bordered;
        gctx.intents.push(UiIntent::UpdateInsertModelEquationState(Box::new(next)));
    }
}
