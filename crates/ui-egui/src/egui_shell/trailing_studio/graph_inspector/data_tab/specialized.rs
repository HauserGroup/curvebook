//! Estimation-plot and Volcano-plot inspector controls in the `Data` tab.

use curvebook_doc::{EstimationComparisonMode, EstimationEffectSize, GraphSheet, MAX_VOLCANO_AUTO_LABELS, VolcanoLabelMode, VolcanoLabelRank};
use curvebook_math::SafeClamp;
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents};
use crate::i18n::tr;

use super::super::super::helpers::{
    StudioCtx, StudioDropdownOption, StudioEditCtx, StudioMenuPatchSpec, StudioSegmentedOption, StudioSpinnerKind, StudioSpinnerRowSpec,
    StudioSwitchPatchSpec, studio_field_label_with_tooltip, studio_menu_patch_row, studio_section_header_with_tooltip, studio_segmented_patch_row,
    studio_spec_spinner_row, studio_switch_patch_row,
};
use super::super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::super::GraphInspectorPopup;

fn estimation_effect_label(locale: &str, effect: EstimationEffectSize) -> &'static str {
    match effect {
        EstimationEffectSize::MeanDifference => tr(locale, "inspector.graph.estimation_effect_size.mean_difference"),
        EstimationEffectSize::MedianDifference => tr(locale, "inspector.graph.estimation_effect_size.median_difference"),
        EstimationEffectSize::HedgesG => tr(locale, "inspector.graph.estimation_effect_size.hedges_g"),
        EstimationEffectSize::CliffsDelta => tr(locale, "inspector.graph.estimation_effect_size.cliffs_delta"),
    }
}

fn estimation_comparison_label(locale: &str, mode: EstimationComparisonMode) -> &'static str {
    match mode {
        EstimationComparisonMode::Auto => tr(locale, "inspector.graph.estimation_comparison_mode.auto"),
        EstimationComparisonMode::SharedControl => tr(locale, "inspector.graph.estimation_comparison_mode.shared_control"),
        EstimationComparisonMode::PairedRepeated => tr(locale, "inspector.graph.estimation_comparison_mode.paired_repeated"),
        EstimationComparisonMode::AdjacentPairs => tr(locale, "inspector.graph.estimation_comparison_mode.adjacent_pairs"),
    }
}

pub(super) fn render_estimation_plot_controls(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let est = &gs.spec.estimation;

    studio_section_header_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.estimation_title"),
        None,
        true,
        tr(locale, "tooltip.studio.data.estimation"),
    );

    let eff_options = [
        ("inspector.graph.estimation_effect_size.mean_difference", EstimationEffectSize::MeanDifference),
        ("inspector.graph.estimation_effect_size.median_difference", EstimationEffectSize::MedianDifference),
        ("inspector.graph.estimation_effect_size.hedges_g", EstimationEffectSize::HedgesG),
        ("inspector.graph.estimation_effect_size.cliffs_delta", EstimationEffectSize::CliffsDelta),
    ]
    .map(|(wid, eff)| StudioDropdownOption {
        widget_id: wid,
        label: estimation_effect_label(locale, eff),
        selected: est.effect_size == eff,
        value: eff,
    });
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::EstimationEffectSize,
            popup_id: egui::Id::unique(("inspector_graph_est_eff_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.estimation_effect_size",
            popup_title: tr(locale, "inspector.graph.estimation_effect_size"),
            widget_id: "inspector.graph.estimation_effect_size",
            label: tr(locale, "inspector.graph.estimation_effect_size"),
            value_text: estimation_effect_label(locale, est.effect_size),
            is_mixed: false,
            tooltip: tr(locale, "tooltip.studio.data.estimation_effect"),
            swatch: None,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSpec"),
        },
        &eff_options,
        None,
        |picked| {
            let mut next = *est;
            next.effect_size = picked;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
        },
    );

    let mode_options = [
        ("inspector.graph.estimation_comparison_mode.auto", EstimationComparisonMode::Auto),
        ("inspector.graph.estimation_comparison_mode.shared_control", EstimationComparisonMode::SharedControl),
        ("inspector.graph.estimation_comparison_mode.paired_repeated", EstimationComparisonMode::PairedRepeated),
        ("inspector.graph.estimation_comparison_mode.adjacent_pairs", EstimationComparisonMode::AdjacentPairs),
    ]
    .map(|(wid, mode)| StudioDropdownOption {
        widget_id: wid,
        label: estimation_comparison_label(locale, mode),
        selected: est.comparison_mode == mode,
        value: mode,
    });
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::EstimationComparisonMode,
            popup_id: egui::Id::unique(("inspector_graph_est_mode_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.estimation_comparison_mode",
            popup_title: tr(locale, "inspector.graph.estimation_comparison_mode"),
            widget_id: "inspector.graph.estimation_comparison_mode",
            label: tr(locale, "inspector.graph.estimation_comparison_mode"),
            value_text: estimation_comparison_label(locale, est.comparison_mode),
            is_mixed: false,
            tooltip: tr(locale, "tooltip.studio.data.estimation_comparison"),
            swatch: None,
            enabled: ctx_in.enabled,
            command_id: Some("graph.setSpec"),
        },
        &mode_options,
        None,
        |picked| {
            let mut next = *est;
            next.comparison_mode = picked;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
        },
    );

    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.estimation_show_bootstrap",
            tr(locale, "inspector.graph.estimation_show_bootstrap"),
            est.show_bootstrap_curve,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "tooltip.studio.data.estimation_bootstrap")),
        |next_show| {
            let mut next = *est;
            next.show_bootstrap_curve = next_show;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next }));
        },
    );

    let paired_checked = est.paired_lines;
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.estimation_paired_lines",
            tr(locale, "inspector.graph.estimation_paired_lines"),
            paired_checked,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "tooltip.studio.data.estimation_paired")),
        |next_paired| {
            let mut next = *est;
            next.paired_lines = next_paired;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "estimation": next, "estimation_paired_lines": next_paired }));
        },
    );
}

pub(super) fn render_volcano_controls(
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
    let cur_vol = state.overlay_volcano(&gs.id, &gs.spec.volcano);

    studio_section_header_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.volcano_title"),
        None,
        true,
        tr(locale, "tooltip.studio.data.volcano"),
    );

    let p_cur = cur_vol.p_threshold.unwrap_or(0.05).clamp_or_lo(0.0001, 0.5);
    studio_spec_spinner_row(
        ui,
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        &gs.id,
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.volcano_p_threshold",
            label: tr(locale, "inspector.graph.volcano_p_threshold"),
            command_id: Some("graph.setSpec"),
            field: "volcano_p_threshold",
            value: p_cur,
            min: 0.0001,
            max: 0.5,
            step: 0.005,
            enabled: ctx_in.enabled,
            kind: StudioSpinnerKind::Numeric { decimals: 4 },
        },
        |st| &mut st.graph_inspector.volcano_p_spinner,
        |val| val.clamp_or_lo(0.0001, 0.5),
        |_, val, intents| {
            let mut next = cur_vol.clone();
            next.p_threshold = Some(val);
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        },
    );

    let active_fc_cuts = resolve_volcano_fc_cutoffs(app.document(), gs, &cur_vol);
    let no_fc_cutoff = active_fc_cuts.is_none();
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.volcano_fc_none", tr(locale, "inspector.graph.volcano_fc_none"), no_fc_cutoff, ctx_in.enabled),
        |disable_cutoff| {
            let mut next = cur_vol.clone();
            if disable_cutoff {
                next.fc_lower = Some(0.0);
                next.fc_upper = Some(0.0);
            } else {
                next.fc_lower = Some(-1.0);
                next.fc_upper = Some(1.0);
            }
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        },
    );

    if let Some((lo_cur, hi_cur)) = active_fc_cuts {
        let lo_clamped = lo_cur.clamp_or_lo(-20.0, 0.0);
        let hi_clamped = hi_cur.clamp_or_lo(0.0, 20.0);
        studio_spec_spinner_row(
            ui,
            &mut StudioEditCtx::new(app, tokens, meta, state, intents),
            &gs.id,
            &StudioSpinnerRowSpec {
                widget_id: "inspector.graph.volcano_fc_lower",
                label: tr(locale, "inspector.graph.volcano_fc_lower"),
                command_id: Some("graph.setSpec"),
                field: "volcano_fc_lower",
                value: lo_clamped,
                min: -20.0,
                max: 0.0,
                step: 0.1,
                enabled: ctx_in.enabled,
                kind: StudioSpinnerKind::Numeric { decimals: 2 },
            },
            |st| &mut st.graph_inspector.volcano_fc_lower_spinner,
            |val| val.clamp_or_lo(-20.0, 0.0),
            |_, val, intents| {
                let mut next = cur_vol.clone();
                next.fc_lower = Some(val);
                next.fc_upper = Some(hi_clamped);
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
            },
        );

        studio_spec_spinner_row(
            ui,
            &mut StudioEditCtx::new(app, tokens, meta, state, intents),
            &gs.id,
            &StudioSpinnerRowSpec {
                widget_id: "inspector.graph.volcano_fc_cutoff",
                label: tr(locale, "inspector.graph.volcano_fc_upper"),
                command_id: Some("graph.setSpec"),
                field: "volcano_fc_cutoff",
                value: hi_clamped,
                min: 0.0,
                max: 20.0,
                step: 0.1,
                enabled: ctx_in.enabled,
                kind: StudioSpinnerKind::Numeric { decimals: 2 },
            },
            |st| &mut st.graph_inspector.volcano_fc_spinner,
            |val| val.clamp_or_lo(0.0, 20.0),
            |_, val, intents| {
                let mut next = cur_vol.clone();
                next.fc_lower = Some(lo_clamped);
                next.fc_upper = Some(val);
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
            },
        );
    }

    let label_modes = [
        StudioSegmentedOption::new(
            "inspector.graph.volcano_label_mode.none",
            tr(locale, "inspector.graph.volcano_label_mode.none"),
            VolcanoLabelMode::None,
        ),
        StudioSegmentedOption::new(
            "inspector.graph.volcano_label_mode.top_n",
            tr(locale, "inspector.graph.volcano_label_mode.top_n"),
            VolcanoLabelMode::TopN,
        ),
        StudioSegmentedOption::new(
            "inspector.graph.volcano_label_mode.pinned_only",
            tr(locale, "inspector.graph.volcano_label_mode.pinned_only"),
            VolcanoLabelMode::PinnedOnly,
        ),
    ];
    ui.vertical(|col| {
        col.spacing_mut().item_spacing.y = tokens.metrics.space_xxs;
        studio_field_label_with_tooltip(
            col,
            tokens,
            tr(locale, "inspector.graph.volcano_label_mode"),
            tr(locale, "tooltip.studio.data.volcano_label_mode"),
            ctx_in.enabled,
        );
        studio_segmented_patch_row(
            col,
            &mut StudioCtx::new(tokens, meta),
            &label_modes,
            Some(cur_vol.label_mode),
            (Some(tr(locale, "tooltip.studio.data.volcano_label_mode")), None),
            ctx_in.enabled,
            |mode| {
                let mut next = cur_vol.clone();
                next.label_mode = mode;
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
            },
        );
    });

    if cur_vol.label_mode == VolcanoLabelMode::TopN {
        let top_n_cur = f64::from(cur_vol.top_n_labels.min(MAX_VOLCANO_AUTO_LABELS));
        studio_spec_spinner_row(
            ui,
            &mut StudioEditCtx::new(app, tokens, meta, state, intents),
            &gs.id,
            &StudioSpinnerRowSpec {
                widget_id: "inspector.graph.volcano_top_n",
                label: tr(locale, "inspector.graph.volcano_top_n"),
                command_id: Some("graph.setSpec"),
                field: "volcano_top_n",
                value: top_n_cur,
                min: 0.0,
                max: f64::from(MAX_VOLCANO_AUTO_LABELS),
                step: 1.0,
                enabled: ctx_in.enabled,
                kind: StudioSpinnerKind::Numeric { decimals: 0 },
            },
            |st| &mut st.graph_inspector.volcano_top_n_spinner,
            |val| val.round().clamp_or_lo(0.0, f64::from(MAX_VOLCANO_AUTO_LABELS)),
            |_, val, intents| {
                let mut next = cur_vol.clone();
                next.top_n_labels = val as u16;
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
            },
        );

        let rank_modes = [
            StudioSegmentedOption::new(
                "inspector.graph.volcano_label_rank.combined",
                tr(locale, "inspector.graph.volcano_label_rank.combined"),
                VolcanoLabelRank::Combined,
            ),
            StudioSegmentedOption::new(
                "inspector.graph.volcano_label_rank.significance",
                tr(locale, "inspector.graph.volcano_label_rank.significance"),
                VolcanoLabelRank::Significance,
            ),
            StudioSegmentedOption::new(
                "inspector.graph.volcano_label_rank.effect_size",
                tr(locale, "inspector.graph.volcano_label_rank.effect_size"),
                VolcanoLabelRank::EffectSize,
            ),
        ];
        ui.vertical(|col| {
            col.spacing_mut().item_spacing.y = tokens.metrics.space_xxs;
            studio_field_label_with_tooltip(
                col,
                tokens,
                tr(locale, "inspector.graph.volcano_label_rank"),
                tr(locale, "tooltip.studio.data.volcano_label_rank"),
                ctx_in.enabled,
            );
            studio_segmented_patch_row(
                col,
                &mut StudioCtx::new(tokens, meta),
                &rank_modes,
                Some(cur_vol.label_rank_by),
                (Some(tr(locale, "tooltip.studio.data.volcano_label_rank")), None),
                ctx_in.enabled,
                |rank_by| {
                    let mut next = cur_vol.clone();
                    next.label_rank_by = rank_by;
                    intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
                },
            );
        });
    }

    let ns_alpha_cur = f64::from(cur_vol.ns_alpha).clamp_or_lo(0.05, 1.0);
    studio_spec_spinner_row(
        ui,
        &mut StudioEditCtx::new(app, tokens, meta, state, intents),
        &gs.id,
        &StudioSpinnerRowSpec {
            widget_id: "inspector.graph.volcano_ns_alpha",
            label: tr(locale, "inspector.graph.volcano_ns_alpha"),
            command_id: Some("graph.setSpec"),
            field: "volcano_ns_alpha",
            value: ns_alpha_cur,
            min: 0.05,
            max: 1.0,
            step: 0.05,
            enabled: ctx_in.enabled,
            kind: StudioSpinnerKind::Numeric { decimals: 2 },
        },
        |st| &mut st.graph_inspector.volcano_ns_alpha_spinner,
        |val| val.clamp_or_lo(0.05, 1.0),
        |_, val, intents| {
            let mut next = cur_vol.clone();
            next.ns_alpha = val as f32;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        },
    );

    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.volcano_show_hit_counts",
            tr(locale, "inspector.graph.volcano_show_hit_counts"),
            cur_vol.show_hit_counts,
            ctx_in.enabled,
        )
        .with_tooltip(tr(locale, "tooltip.studio.data.volcano_hit_counts")),
        |next_hit| {
            let mut next = cur_vol;
            next.show_hit_counts = next_hit;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next }));
        },
    );
}

/// Resolve the active fold-change cutoffs `(lower, upper)` in effect for a Volcano plot (`CB-1808`),
/// matching `volcano_thresholds` in `curvebook-chart`:
/// - Explicit `(0.0, 0.0)` means "no fold-change cutoff" (`None`).
/// - Explicit `fc_lower`/`fc_upper` are returned verbatim (preserving asymmetry).
/// - Otherwise X-axis reference thresholds are used when present.
/// - Otherwise difference-unit plots have no default cutoff (`None`), and log2FC plots default to `(-1.0, 1.0)`.
pub(super) fn resolve_volcano_fc_cutoffs(
    doc: &curvebook_doc::ProjectDocument,
    gs: &GraphSheet,
    volc: &curvebook_doc::VolcanoSpec,
) -> Option<(f64, f64)> {
    use curvebook_doc::{AnalysisKind, LognormalRowTestMode};

    match (volc.fc_lower, volc.fc_upper) {
        (Some(lo), Some(hi)) => {
            if lo.abs() <= 1e-9 && hi.abs() <= 1e-9 {
                None
            } else {
                Some((lo, hi))
            }
        }
        (Some(lo), None) => (lo.abs() > 1e-9).then_some((-lo.abs(), lo.abs())),
        (None, Some(hi)) => (hi.abs() > 1e-9).then_some((-hi.abs(), hi.abs())),
        (None, None) => {
            let mut fc_cuts: Vec<f64> = gs.spec.x_axis.thresholds.iter().map(|t| t.value).filter(|v| v.is_finite()).collect();
            fc_cuts.sort_by(f64::total_cmp);
            match fc_cuts.as_slice() {
                [neg, pos, ..] => Some((*neg, *pos)),
                [one] => Some((-one.abs(), one.abs())),
                [] => {
                    let is_difference_units = doc.result_sheet(&gs.spec.primary_source_sheet_id).map_or_else(
                        || {
                            let low = gs.spec.x_axis.title.to_ascii_lowercase();
                            low.contains("difference") && !low.contains("log2")
                        },
                        |rs| match &rs.analysis.kind {
                            AnalysisKind::MultipleRowTTests(mr) => mr.lognormal_mode == LognormalRowTestMode::None,
                            _ => false,
                        },
                    );
                    (!is_difference_units).then_some((-1.0, 1.0))
                }
            }
        }
    }
}
