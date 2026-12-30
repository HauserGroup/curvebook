//! `Insert Model Equation` modal body (`gui-layout-spec.md` §8.11).

use curvebook_doc::{EquationDisplayMode, GraphAnnotation, ProjectDocument, SheetId};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::dialogs_canvas::data_column_title;
use crate::egui_shell::FrameInspectMeta;
use crate::egui_shell::form_ctx::{FormCtx, ModalButtonSpec};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::UiIntent;
use super::super::unit_spinners::{ScrubUnitFieldConfig, render_scrub_unit_field};
use super::helpers::{ButtonEntry, GraphModalCtx, record_button};
use super::state::GraphModalEguiState;

fn dataset_choices_for_result(doc: &ProjectDocument, result_id: &SheetId) -> Vec<(usize, String)> {
    let Some(res) = doc.result_sheet(result_id) else {
        return Vec::new();
    };
    let source_ds = res.analysis.source_sheet_id.as_ref().and_then(|src| doc.resolve_source_data_sheet(src));
    let curve_numbering = res.analysis.level_numbering.first().filter(|n| !n.levels.is_empty());
    let is_mv_grouped = matches!(
        &res.analysis.kind,
        curvebook_doc::AnalysisKind::NonlinearRegression(nl)
            if (!nl.mv_group_columns.is_empty() || nl.mv_y_columns.len() > 1)
                && source_ds.is_some_and(|ds| matches!(ds.archetype, curvebook_doc::TableArchetype::MultipleVariables(_)))
    );
    let mut indices: Vec<usize> = if is_mv_grouped || curve_numbering.is_some() {
        let mut idx: Vec<usize> = res.fitted_curves.iter().map(|c| c.data_set_index).collect();
        if idx.is_empty()
            && let Some(numbering) = curve_numbering
        {
            idx.extend(0..numbering.levels.len());
        }
        idx
    } else if !res.analysis.selected_data_sets.is_empty() {
        res.analysis.selected_data_sets.clone()
    } else if let Some(ds) = source_ds {
        (0..ds.archetype.column_count()).collect()
    } else {
        Vec::new()
    };
    for s in &res.scalars {
        if let Some(ds_idx) = s.data_set_index
            && !indices.contains(&ds_idx)
        {
            indices.push(ds_idx);
        }
    }
    indices.sort_unstable();
    indices.dedup();
    indices
        .into_iter()
        .map(|idx| {
            let label = curve_numbering
                .and_then(|n| n.label(idx))
                .map(|s| s.trim().to_owned())
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    (!is_mv_grouped)
                        .then(|| source_ds.and_then(|ds| data_column_title(ds, idx)).map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned))
                        .flatten()
                })
                .unwrap_or_else(|| if is_mv_grouped { format!("Curve {}", idx + 1) } else { format!("Data set {}", idx + 1) });
            (idx, label)
        })
        .collect()
}

fn has_matching_equation_annotation(doc: &ProjectDocument, graph_id: Option<&SheetId>, res_id: &SheetId, ds_idx: usize) -> bool {
    let Some(gs) = graph_id.and_then(|gid| doc.graph_sheet(gid)) else {
        return false;
    };
    gs.spec.annotations.iter().any(|ann| {
        matches!(
            ann,
            GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. }
                if result_sheet_id == res_id && *data_set_index == ds_idx
        )
    })
}

pub(super) fn render_insert_equation_body(ui: &mut Ui, state: &mut GraphModalEguiState, gctx: &mut GraphModalCtx<'_>) {
    let eq = &gctx.app.canvas_dialogs.insert_model_equation;
    let doc = gctx.app.document();
    if eq.available_result_ids.is_empty() {
        ui.label(egui::RichText::new(tr(gctx.locale, "modal.insert_equation.no_regression")).color(gctx.tokens.text_muted));
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
                .label_with_tooltip("Regression Result:", tr(gctx.locale, "tooltip.graph.eq.result"));
            for (idx, rid) in eq.available_result_ids.iter().enumerate() {
                let selected = eq.result_sheet_id.as_ref() == Some(rid);
                let title = doc.result_sheet(rid).map_or_else(|| rid.as_str().to_owned(), |r| r.title().to_owned());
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
                    let ds_choices = dataset_choices_for_result(doc, rid);
                    if !ds_choices.iter().any(|(i, _)| *i == next.data_set_index) {
                        next.data_set_index = ds_choices.first().map_or(0, |(i, _)| *i);
                    }
                    next.update_existing = has_matching_equation_annotation(doc, next.graph_sheet_id.as_ref(), rid, next.data_set_index);
                    gctx.intents.push(UiIntent::UpdateInsertModelEquationState(Box::new(next)));
                }
            }
        });

        if let Some(ref rid) = eq.result_sheet_id {
            let ds_choices = dataset_choices_for_result(doc, rid);
            if ds_choices.len() > 1 {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(gctx.body_w);
                    FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
                        .label_with_tooltip("Data Set / Curve:", "Choose which fitted data set curve equation to insert or update.");
                    for (ds_idx, label) in &ds_choices {
                        let selected = eq.data_set_index == *ds_idx;
                        if record_button(
                            ui,
                            gctx.meta,
                            ButtonEntry {
                                widget_id: &format!("eq.dataset.{ds_idx}"),
                                label,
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
                            next.data_set_index = *ds_idx;
                            next.update_existing = has_matching_equation_annotation(doc, next.graph_sheet_id.as_ref(), rid, *ds_idx);
                            gctx.intents.push(UiIntent::UpdateInsertModelEquationState(Box::new(next)));
                        }
                    }
                });
            }
        }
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
    state.eq_font_spinner.refuse_out_of_range = true;
    let font_cfg = ScrubUnitFieldConfig {
        step_per_pt: 1.0,
        decimals: 1,
        allow_unit_switch: false,
        ..ScrubUnitFieldConfig::new("eq.font_size", "Equation Font Size", 6.0, 36.0)
    };
    let out = render_scrub_unit_field(ui, eq.font_size_pt, &mut state.eq_font_spinner, font_cfg, gctx.tokens, gctx.meta);
    if let Some(val) = out.committed_value {
        let mut next = eq.clone();
        next.font_size_pt = val.clamp_or_lo(1.0, 144.0);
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
