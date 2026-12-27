//! `Apply Pipeline From` modal body (`R24.9`).

use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::egui_shell::{DonorPickerTarget, UiIntent};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::donor_picker::{DonorSourceAction, DonorSourcePickerSpec, render_donor_source_picker};
use super::helpers::{ButtonEntry, GraphModalCtx, record_button};

pub(super) fn render_apply_pipeline_body(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>) {
    let ap = &gctx.app.canvas_dialogs.apply_pipeline;

    let locale = gctx.locale;
    gctx.form(ui).section_title_with_tooltip(tr(locale, "apply_pipeline.donor_heading"), tr(locale, "tooltip.graph.apply_pipeline.donor"));
    let picker_action = render_donor_source_picker(
        ui,
        gctx,
        &DonorSourcePickerSpec {
            target: DonorPickerTarget::ApplyPipeline,
            id_prefix: "apply_pipeline",
            is_external: ap.donor_source_external,
            loaded_path: ap.donor_path.as_deref(),
            path_draft: &ap.donor_path_draft,
            error: ap.donor_error.as_deref(),
            str_source_current: tr(locale, "apply_pipeline.source_current"),
            str_source_external: tr(locale, "apply_pipeline.source_external"),
            str_recent_label: tr(locale, "apply_pipeline.recent_label"),
            str_recent_placeholder: tr(locale, "apply_pipeline.recent_placeholder"),
            str_no_recent: tr(locale, "apply_pipeline.no_recent"),
            str_file_label: tr(locale, "apply_pipeline.file_label"),
            str_file_hint: tr(locale, "apply_pipeline.file_hint"),
            str_load: tr(locale, "apply_pipeline.load_file"),
            str_browse: tr(locale, "apply_pipeline.browse"),
            str_external_loaded: tr(locale, "apply_pipeline.external_loaded"),
            str_external_pick_prompt: tr(locale, "apply_pipeline.external_pick_prompt"),
        },
    );
    match picker_action {
        DonorSourceAction::None => {}
        DonorSourceAction::SwitchToExternal => {
            let mut next = ap.clone();
            next.donor_source_external = true;
            if next.donor_path.is_none() {
                next.donor_candidates.clear();
                next.donor_sheet_id = None;
            }
            gctx.intents.push(UiIntent::UpdateApplyPipelineState(Box::new(next)));
        }
        DonorSourceAction::UpdateDraft(draft) => {
            let mut next = ap.clone();
            next.donor_path_draft = draft;
            next.donor_error = None;
            gctx.intents.push(UiIntent::UpdateApplyPipelineState(Box::new(next)));
        }
    }

    ui.add_space(gctx.tokens.metrics.space_xs);
    if ap.donor_candidates.is_empty() {
        if !ap.donor_source_external {
            ui.label(egui::RichText::new(tr(gctx.locale, "apply_pipeline.no_donors")).color(gctx.tokens.text_muted));
        } else if ap.donor_path.is_some() {
            ui.label(egui::RichText::new(tr(gctx.locale, "apply_pipeline.external_no_donors")).color(gctx.tokens.text_muted));
        }
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            for (idx, donor) in ap.donor_candidates.iter().enumerate() {
                let selected = ap.donor_sheet_id.as_ref() == Some(&donor.sheet_id);
                let label = format!("{} ({}A, {}G)", donor.title, donor.analysis_count, donor.graph_count);
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("apply_pipeline.donor.{idx}"),
                        label: &label,
                        command_id: None,
                        selected,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    let mut next = ap.clone();
                    next.set_donor(donor.sheet_id.clone());
                    gctx.intents.push(UiIntent::UpdateApplyPipelineState(Box::new(next)));
                }
            }
        });
    }

    ui.add_space(6.0);
    gctx.form(ui).section_title_with_tooltip(tr(locale, "apply_pipeline.targets_heading"), tr(locale, "tooltip.graph.apply_pipeline.targets"));
    let targets = ap.compatible_target_candidates();
    if targets.is_empty() {
        ui.label(egui::RichText::new(tr(gctx.locale, "apply_pipeline.no_targets")).color(gctx.tokens.text_muted));
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            let sel_all_lbl = tr(gctx.locale, "apply_pipeline.select_all");
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: "apply_pipeline.target.select_all",
                    label: sel_all_lbl,
                    command_id: None,
                    selected: false,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                let mut next = ap.clone();
                let all_targets: Vec<SheetId> = targets.iter().map(|(id, _)| id.clone()).collect();
                next.target_sheet_id = all_targets.first().cloned();
                next.target_sheet_ids = all_targets;
                gctx.intents.push(UiIntent::UpdateApplyPipelineState(Box::new(next)));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            for (idx, (id, title)) in targets.iter().enumerate() {
                let checked = ap.target_sheet_ids.contains(id);
                if gctx.form(ui).modal_checkbox(&format!("apply_pipeline.target.{idx}"), title, checked, &ControlEnablement::enabled()) {
                    let mut next = ap.clone();
                    if !checked {
                        if !next.target_sheet_ids.contains(id) {
                            next.target_sheet_ids.push(id.clone());
                        }
                    } else {
                        next.target_sheet_ids.retain(|t| t != id);
                    }
                    next.target_sheet_id = next.target_sheet_ids.first().cloned();
                    gctx.intents.push(UiIntent::UpdateApplyPipelineState(Box::new(next)));
                }
            }
        });
    }

    ui.add_space(6.0);
    let mut prefix_draft = ap.prefix.clone();
    let prefix_w = (gctx.body_w * 0.52).clamp_or_lo(160.0, 260.0);
    let prefix_lbl = tr(gctx.locale, "apply_pipeline.prefix_label");
    let prefix_hint = tr(gctx.locale, "apply_pipeline.prefix_hint");
    let mut form = crate::egui_shell::form_ctx::FormCtx::new(ui, gctx.tokens, gctx.meta, crate::inspect::ZLayer::ModalDialog);
    form.modal_textbox_row(
        gctx.intents,
        crate::egui_shell::form_ctx::ModalTextboxSpec { widget_id: "apply_pipeline.prefix", label: prefix_lbl, hint: prefix_hint, width: prefix_w },
        &mut prefix_draft,
    );
    if prefix_draft != ap.prefix {
        let mut next = ap.clone();
        next.prefix = prefix_draft;
        gctx.intents.push(UiIntent::UpdateApplyPipelineState(Box::new(next)));
    }

    ui.add_space(6.0);
    let options: [(&str, &str, &str, bool); 5] = [
        (
            "apply_pipeline.apply_analyses",
            tr(gctx.locale, "apply_pipeline.opt_analyses"),
            tr(gctx.locale, "tooltip.graph.apply_pipeline.opt_analyses"),
            ap.apply_analyses,
        ),
        (
            "apply_pipeline.apply_graphs",
            tr(gctx.locale, "apply_pipeline.opt_graphs"),
            tr(gctx.locale, "tooltip.graph.apply_pipeline.opt_graphs"),
            ap.apply_graphs,
        ),
        (
            "apply_pipeline.apply_layouts",
            tr(gctx.locale, "apply_pipeline.opt_layouts"),
            tr(gctx.locale, "tooltip.graph.apply_pipeline.opt_layouts"),
            ap.apply_layouts,
        ),
        (
            "apply_pipeline.replace_uninit",
            tr(gctx.locale, "apply_pipeline.opt_replace_uninit"),
            tr(gctx.locale, "tooltip.graph.apply_pipeline.opt_replace_uninit"),
            ap.replace_uninitialized_graphs,
        ),
        (
            "apply_pipeline.reset_axes",
            tr(gctx.locale, "apply_pipeline.opt_reset_axes"),
            tr(gctx.locale, "tooltip.graph.apply_pipeline.opt_reset_axes"),
            ap.reset_manual_axis_limits,
        ),
    ];
    for (wid, lbl, tip, val) in options {
        if gctx.form(ui).modal_checkbox_with_tooltip(wid, lbl, val, &ControlEnablement::enabled(), tip) {
            let mut next = ap.clone();
            match wid {
                "apply_pipeline.apply_analyses" => next.apply_analyses = !val,
                "apply_pipeline.apply_graphs" => next.apply_graphs = !val,
                "apply_pipeline.apply_layouts" => next.apply_layouts = !val,
                "apply_pipeline.replace_uninit" => next.replace_uninitialized_graphs = !val,
                "apply_pipeline.reset_axes" => next.reset_manual_axis_limits = !val,
                _ => {}
            }
            gctx.intents.push(UiIntent::UpdateApplyPipelineState(Box::new(next)));
        }
    }
}
