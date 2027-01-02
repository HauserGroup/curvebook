//! Spline / LOWESS, Area Under Curve (AUC), and Curve Calculus design controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AucBaseline, AucReplicateMode, CurveCalculusOp, GraphKind, LowessPreset, SheetId, SplineLowessMethod,
    SplineLowessSpec, SubcolumnMode, TableArchetype,
};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::{StatParamsIntent, UiIntent};

use super::StatsModalsEguiState;
use super::helpers::render_dataset_checklist;
use super::linear_regression::{
    NumericBounds, NumericInputSpec, OptionalNumericInputSpec, render_linear_numeric_input, render_numeric_field_errors,
    render_optional_numeric_input,
};
use super::mv_design::linked_graph_create_enablement;
use super::term_glossary::{auc_bailer_definition, curve_calculus_op_definition, spline_lowess_method_definition};

pub(super) fn render_curve_calculus_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    cc: &curvebook_doc::CurveCalculusSpec,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let locale = tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title_with_tooltip(
        tr(locale, "curve_calc.section.operation"),
        "Choose a numerical derivative, cumulative integral, or baseline-corrected curve operation.",
    );
    if let Some(default_op) = form.radio_grid(
        [
            {
                let op = CurveCalculusOp::SmoothSavitzkyGolay { window: 5, order: 2 };
                let item = RadioItem::new("edit.curve_calc.op.savitzky_golay", tr(locale, "curve_calc.op.savitzky_golay"), op);
                match curve_calculus_op_definition(locale, &op) {
                    Some(def) => item.with_definition(def),
                    None => item,
                }
            },
            {
                let op = CurveCalculusOp::SmoothMovingAverage { window: 5 };
                let item = RadioItem::new("edit.curve_calc.op.moving_avg", tr(locale, "curve_calc.op.moving_avg"), op);
                match curve_calculus_op_definition(locale, &op) {
                    Some(def) => item.with_definition(def),
                    None => item,
                }
            },
            {
                let op = CurveCalculusOp::SmoothLowess { span: 0.3, robustness_iters: 2 };
                let item = RadioItem::new("edit.curve_calc.op.lowess", tr(locale, "curve_calc.op.lowess"), op);
                match curve_calculus_op_definition(locale, &op) {
                    Some(def) => item.with_definition(def),
                    None => item,
                }
            },
            RadioItem::new("edit.curve_calc.op.first_deriv", tr(locale, "curve_calc.op.first_deriv"), CurveCalculusOp::FirstDerivative),
            RadioItem::new("edit.curve_calc.op.second_deriv", tr(locale, "curve_calc.op.second_deriv"), CurveCalculusOp::SecondDerivative),
            RadioItem::new(
                "edit.curve_calc.op.integral",
                tr(locale, "curve_calc.op.integral"),
                CurveCalculusOp::CumulativeIntegral { baseline: 0.0 },
            ),
        ],
        |op| std::mem::discriminant(&cc.operation) == std::mem::discriminant(op),
    ) && std::mem::discriminant(&cc.operation) != std::mem::discriminant(&default_op)
    {
        match cc.operation {
            CurveCalculusOp::SmoothSavitzkyGolay { window, order } => state.toggle_memory.cc_sg = Some((window, order)),
            CurveCalculusOp::SmoothMovingAverage { window } => state.toggle_memory.cc_ma = Some(window),
            CurveCalculusOp::SmoothLowess { span, robustness_iters } => state.toggle_memory.cc_lowess = Some((span, robustness_iters)),
            CurveCalculusOp::CumulativeIntegral { baseline } => state.toggle_memory.cc_integral_baseline = Some(baseline),
            CurveCalculusOp::FirstDerivative | CurveCalculusOp::SecondDerivative => {}
        }
        let next_op = match default_op {
            CurveCalculusOp::SmoothSavitzkyGolay { .. } => {
                let (window, order) = state.toggle_memory.cc_sg.unwrap_or((5, 2));
                CurveCalculusOp::SmoothSavitzkyGolay { window, order }
            }
            CurveCalculusOp::SmoothMovingAverage { .. } => CurveCalculusOp::SmoothMovingAverage { window: state.toggle_memory.cc_ma.unwrap_or(5) },
            CurveCalculusOp::SmoothLowess { .. } => {
                let (span, robustness_iters) = state.toggle_memory.cc_lowess.unwrap_or((0.3, 2));
                CurveCalculusOp::SmoothLowess { span, robustness_iters }
            }
            CurveCalculusOp::CumulativeIntegral { .. } => {
                CurveCalculusOp::CumulativeIntegral { baseline: state.toggle_memory.cc_integral_baseline.unwrap_or(0.0) }
            }
            other => other,
        };
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::CurveCalculus(c) = kind {
                c.operation = next_op;
            }
        });
    }

    form.ui.add_space(6.0);
    match cc.operation {
        CurveCalculusOp::SmoothSavitzkyGolay { .. }
        | CurveCalculusOp::SmoothMovingAverage { .. }
        | CurveCalculusOp::FirstDerivative
        | CurveCalculusOp::SecondDerivative => {
            state.numeric_field_errors.remove("edit.curve_calc.lowess_span");
            state.numeric_field_errors.remove("edit.curve_calc.baseline");
        }
        CurveCalculusOp::SmoothLowess { .. } => {
            state.numeric_field_errors.remove("edit.curve_calc.baseline");
        }
        CurveCalculusOp::CumulativeIntegral { .. } => {
            state.numeric_field_errors.remove("edit.curve_calc.lowess_span");
        }
    }
    match cc.operation {
        CurveCalculusOp::SmoothSavitzkyGolay { window, order } => {
            let w_val = window.to_string();
            let w_step = form.stepper_row(StepperRowSpec::new("edit.curve_calc.sg_window", tr(locale, "curve_calc.sg_window"), &w_val));
            if w_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::CurveCalculus(c) = kind {
                        let next_w = if w_step > 0 { window.saturating_add(2).min(51) } else { window.saturating_sub(2).max(3) };
                        let clamped_order = order.min(next_w - 1);
                        c.operation = CurveCalculusOp::SmoothSavitzkyGolay { window: next_w, order: clamped_order };
                    }
                });
            }
            let o_val = order.to_string();
            let o_step = form.stepper_row(StepperRowSpec::new("edit.curve_calc.sg_order", tr(locale, "curve_calc.sg_order"), &o_val));
            if o_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::CurveCalculus(c) = kind {
                        let max_ord = window.saturating_sub(1).min(6);
                        let next_o = if o_step > 0 { order.saturating_add(1).min(max_ord) } else { order.saturating_sub(1) };
                        c.operation = CurveCalculusOp::SmoothSavitzkyGolay { window, order: next_o };
                    }
                });
            }
        }
        CurveCalculusOp::SmoothMovingAverage { window } => {
            let w_val = window.to_string();
            let w_step = form.stepper_row(StepperRowSpec::new("edit.curve_calc.ma_window", tr(locale, "curve_calc.ma_window"), &w_val));
            if w_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::CurveCalculus(c) = kind {
                        let next_w = if w_step > 0 { window.saturating_add(1).min(51) } else { window.saturating_sub(1).max(2) };
                        c.operation = CurveCalculusOp::SmoothMovingAverage { window: next_w };
                    }
                });
            }
        }
        CurveCalculusOp::SmoothLowess { span, robustness_iters } => {
            if let Some(new_span) = render_linear_numeric_input(
                &mut form,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_cc_lowess_span", sid),
                    widget_id: "edit.curve_calc.lowess_span",
                    label: tr(locale, "curve_calc.lowess_span"),
                    current: span,
                    bounds: NumericBounds::LeftOpenRange(0.0, 1.0),
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::CurveCalculus(c) = kind {
                        c.operation = CurveCalculusOp::SmoothLowess { span: new_span, robustness_iters };
                    }
                });
            }
            let r_val = robustness_iters.to_string();
            let r_step = form.stepper_row(StepperRowSpec::new("edit.curve_calc.lowess_iters", tr(locale, "curve_calc.lowess_iters"), &r_val));
            if r_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::CurveCalculus(c) = kind {
                        let next_r = if r_step > 0 { robustness_iters.saturating_add(1).min(10) } else { robustness_iters.saturating_sub(1) };
                        c.operation = CurveCalculusOp::SmoothLowess { span, robustness_iters: next_r };
                    }
                });
            }
        }
        CurveCalculusOp::CumulativeIntegral { baseline } => {
            if let Some(new_base) = render_linear_numeric_input(
                &mut form,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_cc_baseline", sid),
                    widget_id: "edit.curve_calc.baseline",
                    label: tr(locale, "auc.baseline.value"),
                    current: baseline,
                    bounds: NumericBounds::AnyFinite,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::CurveCalculus(c) = kind {
                        c.operation = CurveCalculusOp::CumulativeIntegral { baseline: new_base };
                    }
                });
            }
        }
        CurveCalculusOp::FirstDerivative | CurveCalculusOp::SecondDerivative => {}
    }

    render_numeric_field_errors(&mut form, state, &["edit.curve_calc.lowess_span", "edit.curve_calc.baseline"]);

    form.ui.add_space(4.0);
    let cc_graph_en = linked_graph_create_enablement(doc, &app.canvas_dialogs.edit_params, GraphKind::Xy);
    if form.modal_checkbox(
        "edit.curve_calc.create_graph",
        tr(locale, "curve_calc.create_graph"),
        app.canvas_dialogs.edit_params.mv_corr.curve_calculus_create_graph,
        &cc_graph_en,
    ) {
        intents.push(UiIntent::StatParams(StatParamsIntent::ToggleCurveCalculusGraph));
    }

    form.ui.add_space(4.0);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

pub(super) fn render_spline_lowess_design(ui: &mut Ui, rcx: &mut crate::egui_shell::ShellRenderCtx<'_>, spec: &AnalysisSpec, sp: &SplineLowessSpec) {
    let doc = rcx.app.document();
    let locale_preset = &rcx.app.locale_preset;
    let (mut form, intents) = rcx.split_form(ui);
    form.section_title_with_tooltip(
        "Model-Free Curve Method",
        "Smooth or interpolate X-Y curves without assuming a parametric equation (Cubic Spline, Akima, or LOWESS).",
    );
    let locale = form.tokens.locale;
    if let Some(method) = form.radio_grid(
        SplineLowessMethod::ALL
            .into_iter()
            .map(|m| RadioItem::new(format!("edit.spline.method.{m:?}"), m.label(), m).with_definition(spline_lowess_method_definition(locale, m))),
        |&m| sp.method == m,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FitSplineLowess(s) = kind {
                s.method = method;
                if method != SplineLowessMethod::SmoothingSpline {
                    s.smoothing_knots = None;
                    s.smoothing_df = None;
                }
                if method != SplineLowessMethod::Lowess {
                    s.lowess_fraction = None;
                    s.lowess_preset = curvebook_doc::LowessPreset::default();
                    s.lowess_robustness_iters = SplineLowessSpec::DEFAULT_LOWESS_ROBUSTNESS_ITERS;
                }
            }
        });
    }

    form.ui.add_space(6.0);
    let seg_val = format!("{}", sp.segment_count);
    let seg_step = form.stepper_row(StepperRowSpec::new("edit.spline.segments", "Polyline vertices", &seg_val));
    if seg_step != 0 {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FitSplineLowess(s) = kind {
                let delta = if seg_step > 0 { 50_isize } else { -50_isize };
                let updated =
                    (s.segment_count as isize + delta).clamp_or_lo(SplineLowessSpec::MIN_SEGMENTS as isize, SplineLowessSpec::MAX_SEGMENTS as isize);
                s.segment_count = updated as usize;
            }
        });
    }

    if sp.method == SplineLowessMethod::SmoothingSpline {
        form.ui.add_space(4.0);
        let using_df = sp.smoothing_df.is_some();
        let knots_val = sp.smoothing_df.map(|df| df.round().clamp_or_lo(2.0, 50.0) as usize).or(sp.smoothing_knots).unwrap_or(5);
        let value_text = if let Some(df) = sp.smoothing_df {
            crate::grid_view::localize_decimal_str(format!("{df:.1}"), locale_preset)
        } else {
            format!("{knots_val}")
        };
        let knot_lbl = if using_df { "Smoothing df" } else { "Smoothing knots" };
        let knot_step = form.stepper_row(StepperRowSpec::new("edit.spline.knots", knot_lbl, &value_text));
        if knot_step != 0 {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FitSplineLowess(s) = kind {
                    if using_df {
                        let cur_df = s.smoothing_df.unwrap_or(5.0);
                        s.smoothing_df = Some((cur_df + f64::from(knot_step)).clamp_or_lo(2.0, 50.0));
                    } else {
                        let updated = (knots_val as isize + isize::from(knot_step)).clamp_or_lo(2, 50) as usize;
                        s.smoothing_knots = Some(updated);
                    }
                }
            });
        }
    }

    if sp.method == SplineLowessMethod::Lowess {
        form.ui.add_space(4.0);
        form.section_title_with_tooltip(
            "LOWESS Window Preset",
            "Control the local neighborhood fraction used for locally weighted smoothing (smaller = closer to data, larger = smoother).",
        );
        if let Some(frac) = sp.lowess_fraction {
            form.ui.label(
                egui::RichText::new(format!("Custom LOWESS window fraction: {frac:.2} (choose a preset below to reset)"))
                    .small()
                    .color(form.tokens.text_muted),
            );
        }
        if let Some(preset) = form
            .radio_grid(LowessPreset::ALL.into_iter().map(|p| RadioItem::new(format!("edit.spline.lowess_preset.{p:?}"), p.label(), p)), |&p| {
                sp.lowess_fraction.is_none() && sp.lowess_preset == p
            })
        {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FitSplineLowess(s) = kind {
                    s.lowess_preset = preset;
                    s.lowess_fraction = None;
                }
            });
        }
        let iter_val = format!("{}", sp.lowess_robustness_iters);
        let iter_step = form.stepper_row(StepperRowSpec::new("edit.spline.lowess_iters", "Bisquare robustness passes", &iter_val));
        if iter_step != 0 {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FitSplineLowess(s) = kind {
                    let updated = (s.lowess_robustness_iters as isize + isize::from(iter_step))
                        .clamp_or_lo(0, SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS as isize);
                    s.lowess_robustness_iters = updated as usize;
                }
            });
        }
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "Output & Standard-Curve Options",
        "Configure curve sampling density and whether to interpolate unknown X or Y values from the fitted standard curve.",
    );
    form.check_list(
        [
            CheckItem::new("edit.spline.emit_coords", "Emit curve coordinates (X, Y) tab", sp.emit_curve_coordinates_tab, true),
            CheckItem::new("edit.spline.interpolate_unknowns", "Interpolate unknowns (Y from X / X from Y)", sp.interpolate_unknowns, false),
        ],
        |is_coords| {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FitSplineLowess(s) = kind {
                    if is_coords {
                        s.emit_curve_coordinates_tab = !sp.emit_curve_coordinates_tab;
                    } else {
                        s.interpolate_unknowns = !sp.interpolate_unknowns;
                    }
                }
            });
        },
    );
    form.ui.add_space(4.0);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

pub(super) fn render_area_under_curve_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    auc: &curvebook_doc::AreaUnderCurveSpec,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let locale = tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title_with_tooltip(
        tr(locale, "auc.section.baseline"),
        "Reference Y level from which positive and negative peak areas are integrated.",
    );
    let is_fixed = matches!(auc.baseline, AucBaseline::Fixed { .. });
    if let Some(pick_fixed) = form.radio_grid(
        [
            RadioItem::new("edit.auc.baseline.fixed", tr(locale, "auc.baseline.fixed"), true),
            RadioItem::new("edit.auc.baseline.first_point", tr(locale, "auc.baseline.first_point"), false),
        ],
        |&v| is_fixed == v,
    ) && pick_fixed != is_fixed
    {
        if let AucBaseline::Fixed { value } = auc.baseline {
            state.toggle_memory.auc_fixed_baseline = Some(value);
        }
        let restored = state.toggle_memory.auc_fixed_baseline.unwrap_or(0.0);
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::AreaUnderCurve(a) = kind {
                a.baseline = if pick_fixed { AucBaseline::Fixed { value: restored } } else { AucBaseline::FirstPoint };
            }
        });
    }
    if let AucBaseline::Fixed { value } = auc.baseline {
        form.horizontal_wrapped(|row| {
            if let Some(new_val) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_auc_baseline_val", sid),
                    widget_id: "edit.auc.baseline.value",
                    label: tr(locale, "auc.baseline.value"),
                    current: value,
                    bounds: NumericBounds::AnyFinite,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::AreaUnderCurve(a) = kind {
                        a.baseline = AucBaseline::Fixed { value: new_val };
                    }
                });
            }
        });
        render_numeric_field_errors(&mut form, state, &["edit.auc.baseline.value"]);
    } else {
        state.numeric_field_errors.remove("edit.auc.baseline.value");
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        tr(locale, "auc.section.bounds"),
        "Restrict integration to a specific X interval, or leave blank to integrate across the full X range.",
    );
    form.horizontal_wrapped(|row| {
        if let Some(new_min) = render_optional_numeric_input(
            row,
            state,
            &app.locale_preset,
            OptionalNumericInputSpec {
                salt: ("edit_auc_x_min", sid),
                widget_id: "edit.auc.x_min",
                label: tr(locale, "auc.x_min"),
                hint: "auto",
                current: auc.x_min,
            },
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::AreaUnderCurve(a) = kind {
                    a.x_min = new_min;
                }
            });
        }
        if let Some(new_max) = render_optional_numeric_input(
            row,
            state,
            &app.locale_preset,
            OptionalNumericInputSpec {
                salt: ("edit_auc_x_max", sid),
                widget_id: "edit.auc.x_max",
                label: tr(locale, "auc.x_max"),
                hint: "auto",
                current: auc.x_max,
            },
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::AreaUnderCurve(a) = kind {
                    a.x_max = new_max;
                }
            });
        }
    });
    render_numeric_field_errors(&mut form, state, &["edit.auc.x_min", "edit.auc.x_max"]);

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        tr(locale, "auc.section.se_peaks"),
        "Choose how replicate Y subcolumns are aggregated for AUC standard errors and configure peak detection filters.",
    );
    let has_y_replicates = spec.source_sheet_id.as_ref().and_then(|src| super::helpers::resolve_source_data_sheet(doc, src)).is_some_and(
        |ds| matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(k) if k >= 2)),
    );
    let eff_mode = auc.effective_replicate_mode();
    if has_y_replicates || eff_mode == AucReplicateMode::PerSubject {
        let per_subj_en = if has_y_replicates {
            ControlEnablement::enabled()
        } else {
            ControlEnablement::disabled(tr(locale, "auc.replicate_mode.per_subject_disabled"))
        };
        if let Some(chosen) = form.radio_grid(
            [
                RadioItem::new("edit.auc.replicate_mode.row_mean", tr(locale, "auc.replicate_mode.row_mean"), AucReplicateMode::RowMeanOnly)
                    .with_tooltip(tr(locale, "auc.replicate_mode.row_mean.hint")),
                RadioItem::new("edit.auc.replicate_mode.bailer", tr(locale, "auc.replicate_mode.bailer"), AucReplicateMode::IndependentCohortsBailer)
                    .with_definition(auc_bailer_definition(locale)),
                RadioItem::new("edit.auc.replicate_mode.per_subject", tr(locale, "auc.replicate_mode.per_subject"), AucReplicateMode::PerSubject)
                    .with_enablement(per_subj_en)
                    .with_tooltip(tr(locale, "auc.replicate_mode.per_subject.hint")),
            ],
            |&mode| eff_mode == mode,
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::AreaUnderCurve(a) = kind {
                    a.set_replicate_mode(chosen);
                }
            });
        }
        let hint_key = match eff_mode {
            AucReplicateMode::RowMeanOnly => "auc.replicate_mode.row_mean.hint",
            AucReplicateMode::IndependentCohortsBailer => "auc.replicate_mode.bailer.hint",
            AucReplicateMode::PerSubject => "auc.replicate_mode.per_subject.hint",
        };
        form.ui.add(egui::Label::new(egui::RichText::new(tr(locale, hint_key)).small().color(form.tokens.text_muted)).wrap());
    } else {
        let bailer_on = eff_mode == AucReplicateMode::IndependentCohortsBailer;
        if form.modal_checkbox_with_definition(
            "edit.auc.independent_time_points",
            tr(locale, "auc.independent_time_points"),
            bailer_on,
            &ControlEnablement::enabled(),
            auc_bailer_definition(locale),
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::AreaUnderCurve(a) = kind {
                    let next = if bailer_on { AucReplicateMode::RowMeanOnly } else { AucReplicateMode::IndependentCohortsBailer };
                    a.set_replicate_mode(next);
                }
            });
        }
        form.ui
            .add(egui::Label::new(egui::RichText::new(tr(locale, "auc.independent_time_points.hint")).small().color(form.tokens.text_muted)).wrap());
    }

    form.ui.add_space(4.0);
    form.horizontal_wrapped(|row| {
        if let Some(new_h) = render_linear_numeric_input(
            row,
            state,
            &app.locale_preset,
            NumericInputSpec {
                salt: ("edit_auc_min_peak_height", sid),
                widget_id: "edit.auc.min_peak_height",
                label: tr(locale, "auc.min_peak_height"),
                current: auc.min_peak_height,
                bounds: NumericBounds::NonNegative,
            },
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::AreaUnderCurve(a) = kind {
                    a.min_peak_height = new_h;
                }
            });
        }
        if let Some(new_f) = render_linear_numeric_input(
            row,
            state,
            &app.locale_preset,
            NumericInputSpec {
                salt: ("edit_auc_min_area_frac", sid),
                widget_id: "edit.auc.min_area_fraction",
                label: tr(locale, "auc.min_area_fraction"),
                current: auc.min_area_fraction,
                bounds: NumericBounds::ClosedRange(0.0, 1.0),
            },
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::AreaUnderCurve(a) = kind {
                    a.min_area_fraction = new_f;
                }
            });
        }
    });
    render_numeric_field_errors(&mut form, state, &["edit.auc.min_peak_height", "edit.auc.min_area_fraction"]);

    form.ui.add_space(4.0);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}
