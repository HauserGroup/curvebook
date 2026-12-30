//! Experimental Design and Repeated-Measures / Sphericity tabs for the One-Way ANOVA modal.

use curvebook_doc::{MixedModelDfMethod, OneWayMethod, ResidualCovariance};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::modal_predicates::{
    ControlEnablement, is_reml_mixed_effects_active, r1_paired_or_matched_allowed_for_selection, r1_sphericity_or_reml_control,
    r1b_sphericity_correction, r2_assume_gaussian_allowed, r2_one_way_lognormal_allowed_for_method, r2_trimmed_or_robust_raw_allowed,
    source_table_shape,
};

use super::super::form_ctx::{CheckItem, FormCtx, SegmentItem, edit_analysis_draft};
use super::super::stats_modals::{AnovaTerm, TrimPercentFieldCtx, anova_term_definition, render_trim_percent_input};
use super::super::{PendingUiIntents, StatParamsIntent, UiIntent};
use super::helpers::{modal_clipped_text, render_alpha_stepper, render_multiplicity_dropdown};
use super::{AnovaModalEguiState, TabRenderCtx};

pub(super) fn render_tab_experimental_design(
    form: &mut FormCtx<'_>,
    rc: TabRenderCtx<'_>,
    state: &mut AnovaModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let reml_active = is_reml_mixed_effects_active(rc.ep, rc.doc);
    let src_id = rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
    let selected_cols = rc.ep.draft.as_ref().map_or(&[][..], |d| d.selected_data_sets.as_slice());
    let assume_en = r2_assume_gaussian_allowed(rc.doc, src_id);
    let paired_en = r1_paired_or_matched_allowed_for_selection(rc.doc, src_id, selected_cols);

    let wide = form.ui.available_width() >= 500.0;
    if wide {
        let total_w = form.ui.available_width();
        let left_w = (total_w * 0.56).max(200.0);
        let right_w = (total_w - left_w - 8.0).max(150.0);
        let tokens = form.tokens;
        let meta = &mut *form.meta;
        form.ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(left_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(left_w);
                ui.set_max_width(left_w);
                let mut left = FormCtx::modal(ui, tokens, meta);
                render_design_controls_left(&mut left, &rc, state, &assume_en, &paired_en, reml_active, intents);
            });
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(Vec2::new(right_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(right_w);
                ui.set_max_width(right_w);
                let mut right = FormCtx::modal(ui, tokens, meta);
                render_design_right_pane(&mut right, &rc, reml_active, intents);
            });
        });
    } else {
        render_design_controls_left(form, &rc, state, &assume_en, &paired_en, reml_active, intents);
        form.ui.add_space(8.0);
        render_design_right_pane(form, &rc, reml_active, intents);
    }
}

fn render_design_controls_left(
    form: &mut FormCtx<'_>,
    rc: &TabRenderCtx<'_>,
    state: &mut AnovaModalEguiState,
    assume_en: &ControlEnablement,
    paired_en: &ControlEnablement,
    reml_active: bool,
    intents: &mut PendingUiIntents,
) {
    form.section_title_with_tooltip(
        tr(rc.locale, "stat_params.tab.experimental_design"),
        "Choose parametric vs. nonparametric assumptions, subject matching, and log-scale analysis.",
    );
    let is_lognormal = matches!(
        rc.anova.method,
        OneWayMethod::LognormalOrdinary
            | OneWayMethod::LognormalWelch
            | OneWayMethod::LognormalWelchBf
            | OneWayMethod::LognormalRepeatedMeasures { .. }
    );
    let src_id = rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
    let lognormal_en = r2_one_way_lognormal_allowed_for_method(rc.ep.assume_gaussian, rc.anova.method, rc.doc, src_id);
    let trimmed_en = r2_trimmed_or_robust_raw_allowed(rc.doc, src_id);

    enum DesignToggle {
        DialogClick(&'static str),
        Lognormal,
    }
    form.check_list(
        [
            CheckItem::new(
                "edit.assume_gaussian",
                tr(rc.locale, "stat_params.label.assume_gaussian"),
                rc.ep.assume_gaussian,
                DesignToggle::DialogClick("edit.assume_gaussian"),
            )
            .with_enablement(assume_en.clone()),
            CheckItem::new(
                "edit.paired_or_matched",
                tr(rc.locale, "stat_params.label.paired_matched"),
                rc.ep.paired_or_matched,
                DesignToggle::DialogClick("edit.paired_or_matched"),
            )
            .with_enablement(paired_en.clone()),
            CheckItem::new("edit.anova.lognormal", tr(rc.locale, "anova.lognormal_toggle"), is_lognormal, DesignToggle::Lognormal)
                .with_enablement(lognormal_en),
        ],
        |toggle| match toggle {
            DesignToggle::DialogClick(wid) => intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) }),
            DesignToggle::Lognormal => {
                let next_method = match (rc.anova.method, !is_lognormal) {
                    (OneWayMethod::WelchAnova | OneWayMethod::LognormalWelch, true) => "lognormal_welch",
                    (OneWayMethod::WelchAnova | OneWayMethod::LognormalWelch, false) => "welch",
                    (OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf, true) => "lognormal_welch_bf",
                    (OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf, false) => "brown_forsythe",
                    (OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }, true) => "lognormal_rm",
                    (OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }, false) => "rm",
                    (_, true) => "lognormal_ordinary",
                    (_, false) => "ordinary",
                };
                intents.push(UiIntent::StatParams(StatParamsIntent::SetOneWayMethod { method: String::from(next_method) }));
            }
        },
    );

    form.ui.add_space(form.tokens.metrics.space_xs);
    form.section_title_with_tooltip(
        "Parametric ANOVA Method",
        "Recommended Welch ANOVA handles unequal group variances; choose Ordinary ANOVA for equal variances or RM ANOVA for matched subjects.",
    );
    if let Some(slug) = form.segmented_row([
        SegmentItem::new(
            "edit.anova.welch",
            "Welch",
            if is_lognormal { "lognormal_welch" } else { "welch" },
            matches!(
                rc.anova.method,
                OneWayMethod::WelchAnova | OneWayMethod::LognormalWelch | OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf
            ),
        )
        .with_tooltip("Default unequal-variance one-way ANOVA (no homoscedasticity assumption required).")
        .with_definition(anova_term_definition(rc.locale, AnovaTerm::Welch)),
        SegmentItem::new(
            "edit.anova.ordinary",
            "Ordinary",
            if is_lognormal { "lognormal_ordinary" } else { "ordinary" },
            matches!(rc.anova.method, OneWayMethod::OrdinaryAnova | OneWayMethod::LognormalOrdinary),
        )
        .with_tooltip("Classical pooled-variance one-way ANOVA assuming equal group standard deviations.")
        .with_definition(anova_term_definition(rc.locale, AnovaTerm::Ordinary)),
        SegmentItem::new(
            "edit.anova.rm",
            "RM ANOVA",
            if is_lognormal { "lognormal_rm" } else { "rm" },
            matches!(rc.anova.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }),
        )
        .with_enablement(paired_en.clone())
        .with_tooltip("Repeated-measures ANOVA or Mixed-Effects REML for matched subject blocks.")
        .with_definition(anova_term_definition(rc.locale, AnovaTerm::RepeatedMeasures)),
        SegmentItem::new(
            "edit.anova.trimmed",
            tr(rc.locale, "stats.trimmed.anova_segment"),
            "trimmed_means",
            rc.anova.method == OneWayMethod::TrimmedMeansAnova,
        )
        .with_enablement(trimmed_en)
        .with_tooltip(tr(rc.locale, "stats.trimmed.anova_tooltip"))
        .with_definition(anova_term_definition(rc.locale, AnovaTerm::TrimmedMeans)),
    ]) {
        intents.push(UiIntent::StatParams(StatParamsIntent::SetOneWayMethod { method: String::from(slug) }));
    }

    if rc.anova.method == OneWayMethod::TrimmedMeansAnova {
        if let Some(spec) = rc.ep.draft.as_ref() {
            form.ui.add_space(form.tokens.metrics.space_xs);
            let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
            if let Some(next_prop) = render_trim_percent_input(
                form,
                TrimPercentFieldCtx {
                    widget_id: "edit.anova.trim_percent",
                    draft_salt: "edit_anova_trim_pct",
                    spec_id: spec.id.as_str(),
                    source_id: sid,
                    open_generation: state.open_generation,
                    trim_proportion: rc.anova.trim_proportion,
                    locale: rc.locale,
                    locale_preset: rc.locale_preset,
                },
                &mut state.numeric_field_errors,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let curvebook_doc::AnalysisKind::OneWayAnova(a) = kind {
                        a.trim_proportion = next_prop;
                    }
                });
            }
        }
    } else {
        state.numeric_field_errors.remove("edit.anova.trim_percent");
    }

    form.ui.add_space(form.tokens.metrics.space_xs);
    form.section_title_with_tooltip("Nonparametric Rank Test", "Rank-based alternatives when group distributions are strongly skewed or ordinal.");
    let friedman_en = if !assume_en.enabled { assume_en.clone() } else { paired_en.clone() };
    if let Some(slug) = form.segmented_row([
        SegmentItem::new("edit.anova.kruskal", "Kruskal\u{2013}Wallis", "kruskal", rc.anova.method == OneWayMethod::KruskalWallis)
            .with_enablement(assume_en.clone())
            .with_tooltip("Nonparametric rank test comparing three or more independent groups.")
            .with_definition(anova_term_definition(rc.locale, AnovaTerm::KruskalWallis)),
        SegmentItem::new("edit.anova.friedman", "Friedman", "friedman", rc.anova.method == OneWayMethod::Friedman)
            .with_enablement(friedman_en)
            .with_tooltip("Nonparametric rank test comparing matched repeated-measures blocks.")
            .with_definition(anova_term_definition(rc.locale, AnovaTerm::Friedman)),
    ]) {
        intents.push(UiIntent::StatParams(StatParamsIntent::SetOneWayMethod { method: String::from(slug) }));
    }

    if form.modal_info_disclosure_with_tooltip(
        "edit.anova.why_welch_toggle",
        tr(rc.locale, "welch_default.why_title"),
        state.why_welch_open,
        "Explains why Welch's ANOVA is selected by default instead of equal-variance ordinary ANOVA.",
    ) {
        state.why_welch_open = !state.why_welch_open;
    }
    if state.why_welch_open {
        let m = form.tokens.metrics;
        form.ui.add_space(m.space_xs);
        form.ui.add(
            egui::Label::new(egui::RichText::new(tr(rc.locale, "welch_default.why_body")).size(m.font_ui_small_pt).color(form.tokens.text_muted))
                .wrap(),
        );
        form.ui.add_space(m.space_xxs);
        form.ui.add(
            egui::Label::new(
                egui::RichText::new(tr(rc.locale, "welch_default.fold_change_hint")).size(m.font_ui_small_pt).color(form.tokens.text_muted),
            )
            .wrap(),
        );
    }

    form.ui.add_space(8.0);
    form.section_title_with_tooltip(
        tr(rc.locale, "stat_params.tab.multiple_comparisons"),
        "Choose which pairs of groups to compare and how to adjust p-values for multiple testing.",
    );
    render_multiplicity_dropdown(form, rc, reml_active, "anova_tab1_mult", intents);
    form.ui.add_space(form.tokens.metrics.space_xs);

    render_alpha_stepper(form, rc, intents);
}

fn render_design_right_pane(form: &mut FormCtx<'_>, rc: &TabRenderCtx<'_>, reml_active: bool, intents: &mut PendingUiIntents) {
    form.section_title_with_tooltip(
        tr(rc.locale, "stat_params.section.schematic"),
        "Visual summary of the selected experimental design, factors, and matching structure.",
    );
    draw_experimental_design_schematic(form, rc, reml_active, intents);

    form.ui.add_space(form.tokens.metrics.space_md);
    form.section_title_with_tooltip(
        tr(rc.locale, "stat_params.section.datasets"),
        "Select which data columns (groups) are included in this statistical test.",
    );
    let source_sheet_id = rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
    let selected_sets = rc.ep.draft.as_ref().map_or(&[][..], |d| d.selected_data_sets.as_slice());
    let one_sample_explicit =
        rc.ep.draft.as_ref().is_some_and(|d| matches!(&d.kind, curvebook_doc::AnalysisKind::TwoGroupComparison(tg) if tg.method.is_one_sample()));
    super::super::stats_modals::render_dataset_checklist_with_title(
        form,
        rc.doc,
        source_sheet_id,
        selected_sets,
        false,
        one_sample_explicit,
        intents,
    );
}

fn draw_experimental_design_schematic(form: &mut FormCtx<'_>, rc: &TabRenderCtx<'_>, reml_active: bool, intents: &mut PendingUiIntents) {
    let w = (form.ui.available_width() - 6.0).clamp_or_lo(140.0, 224.0);
    let h = 110.0;
    let vis_clip = if form.meta.viewport_rect.is_positive() { form.ui.clip_rect().intersect(form.meta.viewport_rect) } else { form.ui.clip_rect() };
    let top = form.ui.cursor().top();
    if top > vis_clip.bottom() || top + h < vis_clip.top() {
        form.ui.allocate_space(Vec2::new(w, h));
        return;
    }
    let (rect, resp) = form.ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let bg = form.tokens.panel_bg;
    form.ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    form.ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(form.tokens.metrics.stroke_thin_pt, crate::egui_shell::ui_kit::card_edge_color(form.tokens)),
        StrokeKind::Inside,
    );

    let caption = if rc.ep.paired_or_matched && reml_active {
        tr(rc.locale, "anova.schematic.reml")
    } else if rc.ep.paired_or_matched {
        tr(rc.locale, "anova.schematic.paired")
    } else {
        tr(rc.locale, "anova.schematic.independent")
    };
    let (cap_galley, _) = super::super::ui_kit::elided_galley(
        form.ui.painter(),
        caption,
        FontId::proportional(form.tokens.metrics.font_ui_small_pt),
        form.tokens.text_muted,
        (rect.width() - 16.0).max(40.0),
        false,
    );
    form.ui.painter().with_clip_rect(rect.shrink(4.0)).galley(Pos2::new(rect.left() + 8.0, rect.top() + 5.0), cap_galley, form.tokens.text_muted);

    let plot = Rect::from_min_max(Pos2::new(rect.left() + 14.0, rect.top() + 26.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 10.0));
    let cols_x = [plot.left() + plot.width() * 0.18, plot.center().x, plot.right() - plot.width() * 0.18];
    let palette = [form.tokens.accent, form.tokens.role_fx, form.tokens.role_cat];
    let subject_offsets = [[0.22_f32, 0.35, 0.25], [0.52, 0.48, 0.62], [0.80, 0.72, 0.85]];

    if rc.ep.paired_or_matched {
        for (s_idx, offsets) in subject_offsets.iter().enumerate() {
            let pts: [Pos2; 3] = [
                Pos2::new(cols_x[0], plot.top() + plot.height() * offsets[0]),
                Pos2::new(cols_x[1], plot.top() + plot.height() * offsets[1]),
                Pos2::new(cols_x[2], plot.top() + plot.height() * offsets[2]),
            ];
            let line_col = if reml_active && s_idx == 1 { form.tokens.error } else { form.tokens.accent };
            form.ui.painter().line_segment([pts[0], pts[1]], Stroke::new(1.5, line_col));
            if !(reml_active && s_idx == 1) {
                form.ui.painter().line_segment([pts[1], pts[2]], Stroke::new(1.5, line_col));
            }
            for (c_idx, pt) in pts.iter().enumerate() {
                if reml_active && s_idx == 1 && c_idx == 2 {
                    form.ui.painter().circle_stroke(*pt, 4.0, Stroke::new(1.4, form.tokens.error));
                } else {
                    form.ui.painter().circle_filled(*pt, 4.0, palette[c_idx]);
                }
            }
        }
    } else {
        for (c_idx, cx) in cols_x.iter().enumerate() {
            let col = palette[c_idx];
            let mean_y = plot.top() + plot.height() * (0.45 + 0.08 * (c_idx as f32 - 1.0));
            form.ui.painter().line_segment([Pos2::new(cx - 14.0, mean_y), Pos2::new(cx + 14.0, mean_y)], Stroke::new(2.0, col));
            for (d_idx, dy) in [-14.0_f32, -4.0, 6.0, 14.0].iter().enumerate() {
                let dx = ((d_idx as f32) - 1.5) * 4.5;
                form.ui.painter().circle_filled(Pos2::new(cx + dx, mean_y + *dy), 3.3, col);
            }
        }
    }

    let name = caption.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    let resp = crate::egui_shell::ui_kit::show_tooltip(&resp, form.tokens, crate::egui_shell::ui_kit::TooltipSpec::new(caption));
    form.record_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new("edit.design.schematic", "button", caption).value(Some(json!(caption))),
    );
    if resp.clicked() {
        intents.push(UiIntent::StatParams(StatParamsIntent::ToggleSchematic));
    }
}

pub(super) fn render_tab_repeated_measures(form: &mut FormCtx<'_>, rc: TabRenderCtx<'_>, intents: &mut PendingUiIntents) {
    let parametric_rm = rc.ep.paired_or_matched && rc.ep.assume_gaussian;
    let reml_active = parametric_rm && is_reml_mixed_effects_active(rc.ep, rc.doc);
    let nonparam_rm_reason = "Sphericity correction and Mixed-Effects REML apply only to parametric RM ANOVA (not nonparametric Friedman test).";
    let sph_en = if rc.ep.paired_or_matched && !rc.ep.assume_gaussian {
        ControlEnablement::disabled(nonparam_rm_reason)
    } else {
        r1b_sphericity_correction(parametric_rm, reml_active)
    };
    let reml_en = if rc.ep.paired_or_matched && !rc.ep.assume_gaussian {
        ControlEnablement::disabled(nonparam_rm_reason)
    } else {
        r1_sphericity_or_reml_control(parametric_rm)
    };
    let is_rm_method = matches!(rc.anova.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. });
    let eff_sphericity = rc.anova.effective_sphericity_correction();
    let gg_checked = is_rm_method && eff_sphericity == curvebook_doc::RmSphericityCorrection::GreenhouseGeisser;
    let hf_checked = is_rm_method && eff_sphericity == curvebook_doc::RmSphericityCorrection::HuynhFeldt && !reml_active;
    let assume_sph_checked = is_rm_method && eff_sphericity == curvebook_doc::RmSphericityCorrection::None && !reml_active;

    form.section_title_with_tooltip(
        "Repeated-Measures Sphericity & Mixed-Effects REML",
        "Control sphericity correction (Greenhouse\u{2013}Geisser or Huynh\u{2013}Feldt) or REML mixed-effects modeling for repeated measures and missing values.",
    );
    if form.modal_checkbox_with_definition(
        "edit.sphericity.geisser_greenhouse",
        "Apply Greenhouse\u{2013}Geisser sphericity correction (epsilon)",
        gg_checked,
        &sph_en,
        anova_term_definition(rc.locale, AnovaTerm::GeisserGreenhouse),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.sphericity.geisser_greenhouse") });
    }
    if form.modal_radio("edit.sphericity.huynh_feldt", "Apply Huynh\u{2013}Feldt sphericity correction (epsilon)", hf_checked, &sph_en)
        && !hf_checked
        && let Some(spec) = rc.ep.draft.as_ref()
    {
        edit_analysis_draft(spec, intents, |kind| {
            if let curvebook_doc::AnalysisKind::OneWayAnova(a) = kind {
                a.sphericity_correction = Some(curvebook_doc::RmSphericityCorrection::HuynhFeldt);
                if let OneWayMethod::RepeatedMeasures { geisser_greenhouse } | OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse } =
                    &mut a.method
                {
                    *geisser_greenhouse = true;
                }
            }
        });
    }
    if form.modal_radio("edit.rm.assume_sphericity", "Assume sphericity (unadjusted df)", assume_sph_checked, &sph_en) && !assume_sph_checked {
        intents.push(UiIntent::StatParams(StatParamsIntent::SetGeisserGreenhouse { enabled: false }));
    }
    if form.modal_checkbox_with_definition(
        "edit.rm.mixed_effects_reml",
        tr(rc.locale, "stat_params.rm.mixed_effects_reml"),
        parametric_rm && rc.anova.mixed_effects_reml,
        &reml_en,
        anova_term_definition(rc.locale, AnovaTerm::MixedEffectsReml),
    ) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from("edit.rm.mixed_effects_reml") });
    }

    form.ui.add_space(4.0);
    if let Some(wid) = form.segmented_row([
        SegmentItem::new(
            "edit.rm.df_kenward_roger",
            tr(rc.locale, "stat_params.rm.df_kenward_roger"),
            "edit.rm.df_kenward_roger",
            rc.anova.df_method == MixedModelDfMethod::KenwardRoger,
        )
        .with_enablement(reml_en.clone()),
        SegmentItem::new(
            "edit.rm.df_satterthwaite",
            tr(rc.locale, "stat_params.rm.df_satterthwaite"),
            "edit.rm.df_satterthwaite",
            rc.anova.df_method == MixedModelDfMethod::Satterthwaite,
        )
        .with_enablement(reml_en.clone()),
    ]) {
        intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) });
    }

    form.ui.add_space(4.0);
    if let Some(cov) = form.segmented_row([
        SegmentItem::new(
            "edit.reml.cov.cs",
            tr(rc.locale, "reml.covariance.compound_symmetry"),
            "compound_symmetry",
            rc.anova.residual_covariance == ResidualCovariance::CompoundSymmetry,
        )
        .with_enablement(reml_en.clone()),
        SegmentItem::new(
            "edit.reml.cov.un",
            tr(rc.locale, "reml.covariance.unstructured"),
            "unstructured",
            rc.anova.residual_covariance == ResidualCovariance::Unstructured,
        )
        .with_enablement(reml_en.clone()),
        SegmentItem::new("edit.reml.cov.ar1", tr(rc.locale, "reml.covariance.ar1"), "ar1", rc.anova.residual_covariance == ResidualCovariance::Ar1)
            .with_enablement(reml_en),
    ]) {
        intents.push(UiIntent::StatParams(StatParamsIntent::SetResidualCovariance { cov: String::from(cov) }));
    }

    form.ui.add_space(6.0);
    let (rows, cols, _) = source_table_shape(rc.doc, rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()).or(Some(rc.result_sheet_id)));
    let df_label = match rc.anova.df_method {
        MixedModelDfMethod::KenwardRoger => tr(rc.locale, "stat_params.rm.df_kenward_roger"),
        MixedModelDfMethod::Satterthwaite => tr(rc.locale, "stat_params.rm.df_satterthwaite"),
    };
    let info = if reml_active {
        format!(
            "Mixed-Effects REML active ({df_label}): {rows} rows \u{00d7} {cols} groups (classical sphericity & Tukey/Dunnett/Games\u{2013}Howell disabled)",
        )
    } else {
        format!("Subject blocks: {rows} matched rows across {cols} conditions")
    };
    modal_clipped_text(form, "edit.rm.block_info", "label", &info, 11.5, form.tokens.text_muted, true);
}
