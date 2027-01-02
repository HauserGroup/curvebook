//! Declarative statistical term glossary and shared in-app Method Reference drill-up card
//! (`DP5`, `I5.10`, `R36.7`).
//!
//! Keeps localized definitions, peer-reviewed reference notes, and allowlisted manual links
//! centralized across `comparison.rs`, `fitting.rs`, and `specialist.rs`.

mod comparison;
mod fitting;
mod specialist;

use egui::{CornerRadius, Key, Modifiers, Stroke, Ui};

use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::icons::IconId;
use crate::egui_shell::stat_anova_modal::{ClippedTextSpec, render_selectable_status_text};
use crate::egui_shell::ui_kit::{
    LinkButtonSpec, MethodReferenceDrillUp, TooltipMode, consume_key_if, icon_button, link_button, record_visible_viewport, request_term_manual_link,
};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::i18n::tr;
use crate::inspect::ZLayer;

pub(in crate::egui_shell) use comparison::{
    AnovaTerm, TwoGroupOptionTerm, anova_term_definition, multiplicity_term_definition, two_group_method_definition, two_group_option_definition,
};
pub(in crate::egui_shell) use fitting::{fit_compare_definition, fit_method_definition, fit_weighting_definition, outlier_method_definition};
pub(in crate::egui_shell) use specialist::{
    KmOptionTerm, auc_bailer_definition, bland_altman_mode_definition, cluster_distance_definition, cluster_linkage_definition, cmh_term_definition,
    competing_risks_ci_definition, competing_risks_rho_definition, contingency_method_definition, correlation_method_definition, cox_tie_definition,
    curve_calculus_op_definition, glm_family_definition, glm_vif_definition, kappa_weighting_definition, km_option_definition,
    kmeans_algorithm_definition, levene_center_definition, linear_model_definition, mixed_df_definition, pca_matrix_definition,
    pca_parallel_analysis_definition, power_correlation_definition, power_survival_definition, power_two_proportions_definition,
    proportion_ci_definition, residual_covariance_definition, roc_ci_definition, roc_scope_definition, spline_lowess_method_definition,
    sum_of_squares_definition,
};

/// Render the shared in-app Method Reference card at the top of an analysis parameter modal,
/// surfacing any term focused via an in-situ definition popover drill-up link alongside the
/// modal's overall statistical reference (`I5.10`).
pub(in crate::egui_shell) fn render_method_reference_panel(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    locale: &str,
    summary: &str,
    focus: Option<&MethodReferenceDrillUp>,
    open_flag: &mut bool,
) {
    let m = tokens.metrics;
    #[allow(clippy::cast_possible_truncation)]
    let pad = m.space_md.round() as i8;
    egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(m.stroke_thin_pt, tokens.border))
        .corner_radius(CornerRadius::same(m.radius_md))
        .inner_margin(egui::Margin::same(pad))
        .show(ui, |ui| {
            let card = FormCtx::modal(ui, tokens, meta);
            let card_tokens = card.tokens;
            let card_meta = &mut *card.meta;
            card.ui.horizontal(|row_ui| {
                let ref_hdr = tr(locale, "dialog.analysis.method_ref");
                let hdr_resp = row_ui.add(
                    egui::Label::new(
                        egui::RichText::new(ref_hdr)
                            .font(crate::egui_shell::fonts::section_heading_font_id(row_ui.ctx(), card_tokens))
                            .strong()
                            .color(card_tokens.text_strong),
                    )
                    .wrap(),
                );
                record_visible_viewport(
                    row_ui,
                    card_meta,
                    &hdr_resp,
                    FrameInspectEntryInput { z_layer: ZLayer::ModalDialog, ..FrameInspectEntryInput::new("edit.method_ref.title", "label", ref_hdr) },
                );
                row_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |close_ui| {
                    let close_tip = tr(locale, "btn.close");
                    let close_resp = icon_button(close_ui, IconId::X, close_tip, false, card_tokens.metrics.min_hit_target_pt);
                    record_visible_viewport(
                        close_ui,
                        card_meta,
                        &close_resp,
                        FrameInspectEntryInput {
                            z_layer: ZLayer::ModalDialog,
                            ..FrameInspectEntryInput::new("edit.method_ref.close", "button", close_tip)
                        },
                    );
                    if close_resp.clicked() {
                        *open_flag = false;
                    }
                });
            });
            if let Some(focused) = focus {
                let focused_text = format!("{}: {}", focused.term, focused.detail);
                let _ = render_selectable_status_text(
                    card.ui,
                    card.meta,
                    ClippedTextSpec {
                        widget_id: "edit.method_ref.focus",
                        role: "label",
                        text: &focused_text,
                        font_size: m.font_ui_body_pt,
                        color: tokens.text_strong,
                        z_layer: ZLayer::ModalDialog,
                        tooltip: None,
                        record_meta: true,
                    },
                );
                if let Some(url) = focused.manual_url.as_deref() {
                    let link_resp = link_button(
                        card.ui,
                        card_tokens,
                        card.meta,
                        LinkButtonSpec {
                            font_size: m.font_ui_small_pt,
                            min_height: m.min_hit_target_pt,
                            pad_x: m.space_xxs,
                            tooltip_mode: TooltipMode::ModalAlwaysOpen,
                            ..LinkButtonSpec::new("edit.method_ref.manual_link", "Read full guide \u{2197}", ZLayer::ModalDialog)
                        },
                    );
                    let link_kb = link_resp.has_focus()
                        && (consume_key_if(card.ui, true, Modifiers::NONE, Key::Enter) || consume_key_if(card.ui, true, Modifiers::NONE, Key::Space));
                    if link_resp.clicked() || link_kb {
                        request_term_manual_link(card.ui.ctx(), url.to_owned());
                    }
                }
                card.ui.add_space(m.space_xs);
            }
            let _ = render_selectable_status_text(
                card.ui,
                card.meta,
                ClippedTextSpec {
                    widget_id: "edit.method_ref.body",
                    role: "label",
                    text: summary,
                    font_size: m.font_ui_small_pt,
                    color: tokens.text_primary,
                    z_layer: ZLayer::ModalDialog,
                    tooltip: None,
                    record_meta: true,
                },
            );
        });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use curvebook_doc::{
        ClusterDistance, ClusterLinkage, ContingencyMethod, CorrelationMethod, CoxTieMethod, CurveCalculusOp, FitMethod, GlmFamily, KMeansAlgorithm,
        KappaWeighting, LeveneCenter, MixedModelDfMethod, ModelComparisonMethod, MultiplicityMethod, ProportionCiMethod, ResidualCovariance,
        RocCiMethod, RocEvaluationScope, SplineLowessMethod, SumOfSquaresType, TwoGroupMethod, WeightingScheme,
    };
    use curvebook_stats::power::{CorrelationPowerMethod, SurvivalPowerMethod, TwoProportionsMethod};

    use super::*;
    use crate::egui_shell::ui_kit::TermDefinitionSpec;

    #[test]
    fn cb_1319_distinct_term_definitions_for_yuen_shift_and_weighting_schemes() {
        let welch = two_group_method_definition("en", TwoGroupMethod::WelchT);
        let paired = two_group_method_definition("en", TwoGroupMethod::PairedT);
        let ks = two_group_method_definition("en", TwoGroupMethod::KolmogorovSmirnov);
        let yuen = two_group_method_definition("en", TwoGroupMethod::YuenT);
        let paired_yuen = two_group_method_definition("en", TwoGroupMethod::PairedYuenT);
        let shift = two_group_method_definition("en", TwoGroupMethod::ShiftFunction);

        assert_ne!(yuen.definition, welch.definition);
        assert!(yuen.definition.contains("trimmed"));
        assert_ne!(paired_yuen.definition, paired.definition);
        assert!(paired_yuen.definition.contains("trimmed"));
        assert_ne!(shift.definition, ks.definition);
        assert!(shift.definition.contains("Harrell"));

        let inv_x2 = fit_weighting_definition("en", WeightingScheme::InverseX2);
        let inv_x = fit_weighting_definition("en", WeightingScheme::InverseX);
        let rel_sq = fit_weighting_definition("en", WeightingScheme::RelativeSquare);
        let gen_pow = fit_weighting_definition("en", WeightingScheme::GeneralPowerY(1.5));

        assert_ne!(inv_x.definition, inv_x2.definition);
        assert!(inv_x.definition.contains("1/|X|"));
        assert_ne!(gen_pow.definition, rel_sq.definition);
        assert_eq!(gen_pow.term, "General power 1/|Y|^k");
    }

    #[test]
    fn glossary_entries_attach_allowlisted_manual_urls() {
        let check = |spec: TermDefinitionSpec<'_>| {
            assert!(!spec.definition.trim().is_empty(), "glossary entry `{}` must have non-empty definition", spec.term);
            assert!(!spec.definition.starts_with("term_def."), "glossary entry `{}` has missing i18n key `{}`", spec.term, spec.definition);
            assert!(spec.manual_url.is_some(), "glossary entry `{}` must carry manual_url", spec.term);
            if let Some(url) = spec.manual_url {
                assert!(crate::validate_external_url(url).is_ok(), "glossary manual_url `{url}` must be allowlisted");
            }
        };
        check(multiplicity_term_definition("en", MultiplicityMethod::HolmSidak));
        for term in [
            AnovaTerm::Welch,
            AnovaTerm::Ordinary,
            AnovaTerm::RepeatedMeasures,
            AnovaTerm::KruskalWallis,
            AnovaTerm::Friedman,
            AnovaTerm::BrownForsythe,
            AnovaTerm::GeisserGreenhouse,
            AnovaTerm::HuynhFeldt,
            AnovaTerm::MixedEffectsReml,
            AnovaTerm::TrimmedMeans,
        ] {
            check(anova_term_definition("en", term));
        }
        check(two_group_method_definition("en", TwoGroupMethod::WelchT));
        for opt in [TwoGroupOptionTerm::Tost, TwoGroupOptionTerm::BayesFactor, TwoGroupOptionTerm::BootstrapCi] {
            check(two_group_option_definition("en", opt));
        }
        check(fit_compare_definition("en", ModelComparisonMethod::Aicc));
        check(fit_method_definition("en", FitMethod::LeastSquares));
        check(fit_weighting_definition("en", WeightingScheme::RelativeSquare));
        check(outlier_method_definition("en", true));
        check(outlier_method_definition("en", false));
    }

    #[test]
    fn specialist_modal_glossary_entries_are_distinct_localized_and_allowlisted() {
        let entries: Vec<TermDefinitionSpec<'static>> = vec![
            contingency_method_definition("en", ContingencyMethod::FisherExact),
            contingency_method_definition("en", ContingencyMethod::PearsonChiSquare { yates_continuity: false }),
            contingency_method_definition("en", ContingencyMethod::PearsonChiSquare { yates_continuity: true }),
            contingency_method_definition("en", ContingencyMethod::McNemarPaired),
            contingency_method_definition("en", ContingencyMethod::LikelihoodRatioG2),
            contingency_method_definition("en", ContingencyMethod::BarnardExact),
            contingency_method_definition("en", ContingencyMethod::CochranArmitageTrend),
            contingency_method_definition("en", ContingencyMethod::ExactBinomial),
            contingency_method_definition("en", ContingencyMethod::CohenKappa { weighting: KappaWeighting::Unweighted }),
            contingency_method_definition("en", ContingencyMethod::FleissKappa),
            kappa_weighting_definition("en", KappaWeighting::Unweighted),
            kappa_weighting_definition("en", KappaWeighting::Linear),
            kappa_weighting_definition("en", KappaWeighting::Quadratic),
            cmh_term_definition("en", true),
            cmh_term_definition("en", false),
            competing_risks_ci_definition("en", true),
            competing_risks_ci_definition("en", false),
            competing_risks_rho_definition("en", 0.0),
            competing_risks_rho_definition("en", 1.0),
            competing_risks_rho_definition("en", -1.0),
            proportion_ci_definition("en", ProportionCiMethod::Wilson).expect("wilson"),
            proportion_ci_definition("en", ProportionCiMethod::ClopperPearson).expect("clopper_pearson"),
            cox_tie_definition("en", CoxTieMethod::Efron),
            cox_tie_definition("en", CoxTieMethod::Breslow),
            cox_tie_definition("en", CoxTieMethod::Exact),
            km_option_definition("en", KmOptionTerm::MantelCox),
            km_option_definition("en", KmOptionTerm::GehanBreslow),
            km_option_definition("en", KmOptionTerm::LogRankTrend),
            km_option_definition("en", KmOptionTerm::GreenwoodCi),
            km_option_definition("en", KmOptionTerm::RatioMedianCi),
            km_option_definition("en", KmOptionTerm::Rmst),
            roc_ci_definition("en", RocCiMethod::DeLong),
            roc_ci_definition("en", RocCiMethod::HanleyMcNeil),
            roc_ci_definition("en", RocCiMethod::Newcombe),
            roc_scope_definition("en", RocEvaluationScope::ExternalValidation),
            roc_scope_definition("en", RocEvaluationScope::ApparentInSample),
            levene_center_definition("en", LeveneCenter::Median),
            levene_center_definition("en", LeveneCenter::Mean),
            bland_altman_mode_definition("en", false),
            bland_altman_mode_definition("en", true),
            linear_model_definition("en", false),
            linear_model_definition("en", true),
            glm_family_definition("en", GlmFamily::Linear),
            glm_family_definition("en", GlmFamily::Logistic),
            glm_family_definition("en", GlmFamily::Poisson),
            glm_family_definition("en", GlmFamily::NegativeBinomial),
            glm_vif_definition("en"),
            sum_of_squares_definition("en", SumOfSquaresType::TypeIII),
            sum_of_squares_definition("en", SumOfSquaresType::TypeI),
            mixed_df_definition("en", MixedModelDfMethod::KenwardRoger),
            mixed_df_definition("en", MixedModelDfMethod::Satterthwaite),
            residual_covariance_definition("en", ResidualCovariance::CompoundSymmetry),
            residual_covariance_definition("en", ResidualCovariance::Unstructured),
            residual_covariance_definition("en", ResidualCovariance::Ar1),
            pca_matrix_definition("en", true),
            pca_matrix_definition("en", false),
            pca_parallel_analysis_definition("en"),
            correlation_method_definition("en", CorrelationMethod::Pearson),
            correlation_method_definition("en", CorrelationMethod::Spearman),
            correlation_method_definition("en", CorrelationMethod::KendallTauB),
            cluster_distance_definition("en", ClusterDistance::Euclidean),
            cluster_distance_definition("en", ClusterDistance::Manhattan),
            cluster_distance_definition("en", ClusterDistance::Pearson),
            cluster_distance_definition("en", ClusterDistance::Cosine),
            cluster_linkage_definition("en", ClusterLinkage::Ward),
            cluster_linkage_definition("en", ClusterLinkage::Complete),
            cluster_linkage_definition("en", ClusterLinkage::Single),
            cluster_linkage_definition("en", ClusterLinkage::Upgma),
            cluster_linkage_definition("en", ClusterLinkage::Wpgma),
            cluster_linkage_definition("en", ClusterLinkage::Centroid),
            cluster_linkage_definition("en", ClusterLinkage::Median),
            kmeans_algorithm_definition("en", KMeansAlgorithm::Lloyd),
            kmeans_algorithm_definition("en", KMeansAlgorithm::HartiganWong),
            kmeans_algorithm_definition("en", KMeansAlgorithm::MacQueen),
            spline_lowess_method_definition("en", SplineLowessMethod::NaturalCubicSpline),
            spline_lowess_method_definition("en", SplineLowessMethod::AkimaSubspline),
            spline_lowess_method_definition("en", SplineLowessMethod::SmoothingSpline),
            spline_lowess_method_definition("en", SplineLowessMethod::Lowess),
            spline_lowess_method_definition("en", SplineLowessMethod::PointToPoint),
            curve_calculus_op_definition("en", &CurveCalculusOp::SmoothSavitzkyGolay { window: 5, order: 2 }).expect("sg"),
            curve_calculus_op_definition("en", &CurveCalculusOp::SmoothMovingAverage { window: 5 }).expect("ma"),
            auc_bailer_definition("en"),
            power_two_proportions_definition("en", TwoProportionsMethod::PooledNullUnpooledAlt),
            power_two_proportions_definition("en", TwoProportionsMethod::Unpooled),
            power_two_proportions_definition("en", TwoProportionsMethod::CohensH),
            power_survival_definition("en", SurvivalPowerMethod::Schoenfeld),
            power_survival_definition("en", SurvivalPowerMethod::Freedman),
            power_correlation_definition("en", CorrelationPowerMethod::FisherZ),
            power_correlation_definition("en", CorrelationPowerMethod::ExactTTransform),
        ];

        assert!(proportion_ci_definition("en", ProportionCiMethod::None).is_none());
        let mut seen_defs = BTreeSet::new();
        for spec in &entries {
            assert!(!spec.definition.trim().is_empty(), "empty definition for `{}`", spec.term);
            assert!(!spec.definition.starts_with("term_def."), "unresolved i18n key `{}` for `{}`", spec.definition, spec.term);
            assert!(spec.reference_detail.is_some_and(|d| !d.trim().is_empty()), "missing reference_detail for `{}`", spec.term);
            let url = spec.manual_url.unwrap_or_else(|| panic!("missing manual_url for `{}`", spec.term));
            assert!(crate::validate_external_url(url).is_ok(), "manual_url `{url}` for `{}` must be allowlisted", spec.term);
            assert!(seen_defs.insert(spec.definition), "duplicate specialist definition `{}` for `{}`", spec.definition, spec.term);
        }
        // Verify non-English locale also resolves to localized strings (not English fallback or raw key).
        assert_ne!(
            contingency_method_definition("de", ContingencyMethod::FisherExact).definition,
            contingency_method_definition("en", ContingencyMethod::FisherExact).definition,
        );
        assert_ne!(cox_tie_definition("ja", CoxTieMethod::Efron).definition, cox_tie_definition("en", CoxTieMethod::Efron).definition,);
        assert_ne!(roc_ci_definition("fr", RocCiMethod::DeLong).definition, roc_ci_definition("en", RocCiMethod::DeLong).definition,);
    }
}
