//! `[Range]` and `[Weight]` tabs for the `Nonlinear Curve Fitting` modal.

use curvebook_doc::{ConvergenceStrictness, FitMethod, NonlinearFitSpec, OutlierHandling, ReplicateFitMode, WeightingScheme, WeightingSource};
use curvebook_math::SafeClamp;
use egui::{Id, Ui, Vec2};

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, RadioItem, SegmentItem, StepperRowSpec};
use super::super::stats_modals::{fit_method_definition, fit_weighting_definition};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::helpers::{edit_fit_draft, format_fit_number, parse_fit_number, seed_x_domain_bounds};
use super::{FitModalEguiState, FitTabCtx};

pub(super) fn render_fit_range_tab(
    ui: &mut Ui,
    tab_ctx: &FitTabCtx<'_>,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FitTabCtx { doc, spec, nl, locale_preset, .. } = *tab_ctx;
    let mut form = FormCtx::modal(ui, tokens, meta);
    let en = ControlEnablement::enabled();
    form.section_title_with_tooltip(
        "Fit X Domain & Curve Plot Window",
        "Restrict which X values are included in fitting or override the X interval used to draw the fitted curve.",
    );
    let has_x_filter = nl.x_range_filter.is_some();
    if form.modal_checkbox("fit.wr.x_range_enable", "Restrict fit to X domain filter", has_x_filter, &en) {
        if has_x_filter {
            state.x_min_draft.clear();
            state.x_max_draft.clear();
            edit_fit_draft(spec, intents, |fit| fit.x_range_filter = None);
        } else {
            let (seed_min, seed_max) = seed_x_domain_bounds(doc, spec, nl);
            state.x_min_draft = format_fit_number(seed_min, locale_preset);
            state.x_max_draft = format_fit_number(seed_max, locale_preset);
            edit_fit_draft(spec, intents, |fit| fit.x_range_filter = Some((Some(seed_min), Some(seed_max))));
        }
    }
    if let Some((cur_lo, cur_hi)) = nl.x_range_filter {
        form.horizontal_wrapped(|row| {
            row.ui.label("X min:");
            let min_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                ui.add_sized(
                    Vec2::new(100.0, row.tokens.metrics.min_hit_target_pt),
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut state.x_min_draft).id(Id::unique("fit.wr.x_min")).hint_text("Min X"),
                )
            });
            row.record_response(
                &min_resp,
                crate::egui_shell::FrameInspectEntryInput::new("fit.wr.x_min", "textbox", "X min").value(Some(serde_json::json!(state.x_min_draft))),
            );

            row.ui.label("X max:");
            let max_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                ui.add_sized(
                    Vec2::new(100.0, row.tokens.metrics.min_hit_target_pt),
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut state.x_max_draft).id(Id::unique("fit.wr.x_max")).hint_text("Max X"),
                )
            });
            row.record_response(
                &max_resp,
                crate::egui_shell::FrameInspectEntryInput::new("fit.wr.x_max", "textbox", "X max").value(Some(serde_json::json!(state.x_max_draft))),
            );

            if min_resp.changed() || max_resp.changed() {
                // Only re-parse the field that actually changed (`CB-1908`), preserving full IEEE-754
                // precision on the untouched bound instead of round-tripping its formatted draft text.
                let lo_val = if min_resp.changed() {
                    if state.x_min_draft.trim().is_empty() { None } else { parse_fit_number(&state.x_min_draft, locale_preset).map_or(cur_lo, Some) }
                } else {
                    cur_lo
                };
                let hi_val = if max_resp.changed() {
                    if state.x_max_draft.trim().is_empty() { None } else { parse_fit_number(&state.x_max_draft, locale_preset).map_or(cur_hi, Some) }
                } else {
                    cur_hi
                };
                edit_fit_draft(spec, intents, |fit| fit.x_range_filter = Some((lo_val, hi_val)));
            }
        });
    }
    if form.modal_checkbox("fit.wr.plot_only", "Simulate curve using initial/fixed parameters only (no fit)", nl.plot_function_only, &en) {
        edit_fit_draft(spec, intents, |fit| fit.plot_function_only = !nl.plot_function_only);
    }
    let step = form.stepper_row(StepperRowSpec::new("fit.wr.max_iters", "Max Levenberg\u{2013}Marquardt Iterations", &nl.max_iters.to_string()));
    if step != 0 {
        edit_fit_draft(spec, intents, |fit| {
            fit.max_iters = (fit.max_iters as isize + step as isize * 100).clamp_or_lo(50, NonlinearFitSpec::HARD_MAX_ITERS as isize) as usize;
        });
    }
}

/// Count how many controls inside `fit_modal`'s `Weight › Advanced` disclosure differ from defaults.
#[must_use]
pub(super) fn count_weight_advanced_modifications(nl: &curvebook_doc::NonlinearFitSpec) -> usize {
    let mut count = 0;
    if !matches!(nl.method, FitMethod::RoutOutlierElimination { .. }) {
        if nl.outlier_handling != OutlierHandling::None {
            count += 1;
        }
        if nl.emit_cleaned_data_tab {
            count += 1;
        }
    }
    if nl.weighting_source != WeightingSource::ObservedY {
        count += 1;
    }
    if nl.replicate_fit_mode != ReplicateFitMode::IndividualReplicates {
        count += 1;
    }
    if nl.convergence_strictness != ConvergenceStrictness::Default {
        count += 1;
    }
    count
}

fn render_fit_outlier_controls(
    form: &mut FormCtx<'_>,
    spec: &curvebook_doc::AnalysisSpec,
    nl: &curvebook_doc::NonlinearFitSpec,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    let en = ControlEnablement::enabled();
    let rout_active = matches!(nl.method, FitMethod::RoutOutlierElimination { .. });
    // Reflect the engine's actual effective outlier handling (ROUT defaults `None` -> `Eliminate`, `CB-1912`).
    let effective_handling = nl.effective_outlier_handling();
    let none_en = if rout_active {
        ControlEnablement::disabled("ROUT always detects outliers; switch the fitting objective to Least Squares to disable outlier detection.")
    } else {
        en.clone()
    };
    form.section_title_with_tooltip(
        tr(locale, "fit.outlier.title"),
        "Optionally detect and exclude extreme residuals automatically during fitting using the ROUT false discovery rate Q.",
    );
    if let Some(mode) = form.segmented_row([
        SegmentItem::new("fit.outlier.none", tr(locale, "fit.outlier.none"), OutlierHandling::None, effective_handling == OutlierHandling::None)
            .with_enablement(none_en),
        SegmentItem::new(
            "fit.outlier.count_only",
            tr(locale, "fit.outlier.count_only"),
            OutlierHandling::IdentifyAndCountOnly,
            effective_handling == OutlierHandling::IdentifyAndCountOnly,
        ),
        SegmentItem::new(
            "fit.outlier.eliminate",
            tr(locale, "fit.outlier.eliminate"),
            OutlierHandling::Eliminate,
            effective_handling == OutlierHandling::Eliminate,
        ),
    ]) {
        edit_fit_draft(spec, intents, |fit| fit.outlier_handling = mode);
    }
    if form.modal_checkbox("fit.outlier.cleaned_tab", tr(locale, "fit.outlier.cleaned_tab"), nl.emit_cleaned_data_tab, &en) {
        edit_fit_draft(spec, intents, |fit| fit.emit_cleaned_data_tab = !nl.emit_cleaned_data_tab);
    }
}

pub(super) fn render_fit_weight_tab(
    ui: &mut Ui,
    tab_ctx: &FitTabCtx<'_>,
    locale: &str,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let spec = tab_ctx.spec;
    let nl = tab_ctx.nl;
    let m = tokens.metrics;
    let rout_active = matches!(nl.method, FitMethod::RoutOutlierElimination { .. });

    super::super::ui_kit::settings_card(ui, tokens, Some("Fitting Objective / Outlier Method"), |ui| {
        let mut form = FormCtx::modal(ui, tokens, meta);
        let rout_method = match nl.method {
            FitMethod::RoutOutlierElimination { fdr_q_percent } => FitMethod::RoutOutlierElimination { fdr_q_percent },
            _ => FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 },
        };
        if let Some(method) = form.radio_grid(
            [
                RadioItem::new("fit.method.ls", "Ordinary / Weighted Least Squares", FitMethod::LeastSquares)
                    .with_definition(fit_method_definition(locale, FitMethod::LeastSquares)),
                RadioItem::new("fit.method.poisson", "Poisson Count Regression (Deviance)", FitMethod::PoissonDeviance)
                    .with_definition(fit_method_definition(locale, FitMethod::PoissonDeviance)),
                RadioItem::new("fit.method.robust", "Robust Regression (Cauchy M-estimator)", FitMethod::RobustCauchy)
                    .with_definition(fit_method_definition(locale, FitMethod::RobustCauchy)),
                RadioItem::new("fit.method.rout", "ROUT Outlier Detection + Refit", rout_method)
                    .with_definition(fit_method_definition(locale, rout_method)),
            ],
            |m| std::mem::discriminant(&nl.method) == std::mem::discriminant(m),
        ) && std::mem::discriminant(&nl.method) != std::mem::discriminant(&method)
        {
            edit_fit_draft(spec, intents, |fit| {
                fit.method = method;
                if matches!(method, FitMethod::RoutOutlierElimination { .. }) && fit.outlier_handling == OutlierHandling::None {
                    fit.outlier_handling = OutlierHandling::Eliminate;
                }
            });
        }

        if rout_active {
            form.ui.add_space(m.space_sm);
            render_fit_outlier_controls(&mut form, spec, nl, locale, intents);
        }
    });

    ui.add_space(m.space_md);
    super::super::ui_kit::settings_card(ui, tokens, Some("Residual Weighting Scheme"), |ui| {
        let mut form = FormCtx::modal(ui, tokens, meta);
        let wt_en = if matches!(nl.method, FitMethod::PoissonDeviance) {
            ControlEnablement::disabled("Poisson deviance likelihood fixes intrinsic variance weights.")
        } else {
            ControlEnablement::enabled()
        };
        if let Some(w) = form.radio_grid(
            [
                RadioItem::new("fit.wt.none", "No weighting (equal SD everywhere)", WeightingScheme::None)
                    .with_enablement(wt_en.clone())
                    .with_definition(fit_weighting_definition(locale, WeightingScheme::None)),
                RadioItem::new("fit.wt.rel_sq", "Relative 1/Y\u{00b2} (constant %CV)", WeightingScheme::RelativeSquare)
                    .with_enablement(wt_en.clone())
                    .with_definition(fit_weighting_definition(locale, WeightingScheme::RelativeSquare)),
                RadioItem::new("fit.wt.rel", "Poisson-like 1/|Y|", WeightingScheme::Relative)
                    .with_enablement(wt_en.clone())
                    .with_definition(fit_weighting_definition(locale, WeightingScheme::Relative)),
                RadioItem::new("fit.wt.inv_x2", "1/X\u{00b2}", WeightingScheme::InverseX2)
                    .with_enablement(wt_en.clone())
                    .with_definition(fit_weighting_definition(locale, WeightingScheme::InverseX2)),
                RadioItem::new("fit.wt.obs_sd", "By 1/SD\u{00b2} of Y replicates", WeightingScheme::ObservedSd)
                    .with_enablement(wt_en)
                    .with_definition(fit_weighting_definition(locale, WeightingScheme::ObservedSd)),
            ],
            |&w| nl.weighting == w,
        ) {
            edit_fit_draft(spec, intents, |fit| fit.weighting = w);
        }
    });

    ui.add_space(m.space_md);
    let adv_modified = count_weight_advanced_modifications(nl);
    {
        let mut form = FormCtx::modal(ui, tokens, meta);
        if form.modal_disclosure_with_tooltip(
            "fit.weight.advanced_toggle",
            tr(locale, "inspector.advanced"),
            state.weight_advanced_open,
            adv_modified,
            "Configure weighting source (observed vs. predicted Y), replicate pooling, and optimizer convergence strictness.",
        ) {
            state.weight_advanced_open = !state.weight_advanced_open;
        }
    }
    if state.weight_advanced_open {
        ui.add_space(m.space_xs);
        super::super::ui_kit::settings_card(ui, tokens, None, |ui| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let mut first_group = true;
            if !rout_active {
                render_fit_outlier_controls(&mut form, spec, nl, locale, intents);
                first_group = false;
            }

            let y_wt_en = if matches!(nl.weighting, WeightingScheme::RelativeSquare | WeightingScheme::Relative | WeightingScheme::GeneralPowerY(_))
                && !matches!(nl.method, FitMethod::PoissonDeviance)
            {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled("Applies to Y-dependent weighting schemes (1/Y\u{00b2}, 1/|Y|, 1/|Y|^k).")
            };
            form.disclosure_subgroup_title(
                tr(locale, "fit.wt.src.title"),
                Some("Compute Y-dependent weights from observed Y values or iteratively from model-predicted Y values."),
                first_group,
            );
            if let Some(src) = form.segmented_row([
                SegmentItem::new(
                    "fit.wt.src.observed",
                    tr(locale, "fit.wt.src.observed"),
                    WeightingSource::ObservedY,
                    nl.weighting_source == WeightingSource::ObservedY,
                )
                .with_enablement(y_wt_en.clone()),
                SegmentItem::new(
                    "fit.wt.src.predicted",
                    tr(locale, "fit.wt.src.predicted"),
                    WeightingSource::PredictedY,
                    nl.weighting_source == WeightingSource::PredictedY,
                )
                .with_enablement(y_wt_en),
            ]) {
                edit_fit_draft(spec, intents, |fit| fit.weighting_source = src);
            }

            form.disclosure_subgroup_title(
                tr(locale, "fit.rep.title"),
                Some("Fit every individual replicate observation (preserving degrees of freedom) or fit only the mean of each row."),
                false,
            );
            if let Some(mode) = form.segmented_row([
                SegmentItem::new(
                    "fit.rep.individual",
                    tr(locale, "fit.rep.individual"),
                    ReplicateFitMode::IndividualReplicates,
                    nl.replicate_fit_mode == ReplicateFitMode::IndividualReplicates,
                ),
                SegmentItem::new(
                    "fit.rep.row_means",
                    tr(locale, "fit.rep.row_means"),
                    ReplicateFitMode::RowMeansOnly,
                    nl.replicate_fit_mode == ReplicateFitMode::RowMeansOnly,
                ),
            ]) {
                edit_fit_draft(spec, intents, |fit| fit.replicate_fit_mode = mode);
            }

            form.disclosure_subgroup_title(
                tr(locale, "fit.conv.title"),
                Some("Control optimizer iteration budget and stopping tolerance (stricter convergence takes slightly longer on stiff models)."),
                false,
            );
            if let Some(strictness) = form.segmented_row([
                SegmentItem::new(
                    "fit.conv.default",
                    tr(locale, "fit.conv.default"),
                    ConvergenceStrictness::Default,
                    nl.convergence_strictness == ConvergenceStrictness::Default,
                ),
                SegmentItem::new(
                    "fit.conv.quick",
                    tr(locale, "fit.conv.quick"),
                    ConvergenceStrictness::Quick,
                    nl.convergence_strictness == ConvergenceStrictness::Quick,
                ),
                SegmentItem::new(
                    "fit.conv.medium",
                    tr(locale, "fit.conv.medium"),
                    ConvergenceStrictness::Medium,
                    nl.convergence_strictness == ConvergenceStrictness::Medium,
                ),
                SegmentItem::new(
                    "fit.conv.strict",
                    tr(locale, "fit.conv.strict"),
                    ConvergenceStrictness::Strict,
                    nl.convergence_strictness == ConvergenceStrictness::Strict,
                ),
            ]) {
                edit_fit_draft(spec, intents, |fit| fit.convergence_strictness = strictness);
            }
        });
    }
}
