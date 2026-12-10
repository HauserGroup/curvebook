#![forbid(unsafe_code)]

//! Domain tests verifying localized one-line hover help on multiple-comparison choices in
//! `stat_anova_modal.rs` and confidence-interval / curve-band choices in `fit_modal.rs` (`R10.49`).

use std::collections::HashSet;

use curvebook_doc::{ColumnDesignHint, MultiplicityMethod, SheetId};
use curvebook_engine::Session;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::egui_shell::fit_modal::{FitCiChoice, fit_ci_hover_help};
use curvebook_ui_egui::egui_shell::stat_anova_modal::{AnovaModalTab, multiplicity_hover_help};
use curvebook_ui_egui::i18n::LOCALES;
use curvebook_ui_egui::interaction::ViewportMetrics;
use serde_json::json;

use crate::common::{make_shell_driver, seed_column_doc};

#[test]
fn multiple_comparisons_and_fit_ci_choices_show_localized_hover_help() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Exhaustive catalog coverage across all 21 MultiplicityMethod variants and all 7 FitCiChoice options in all registered locales.
    let all_mc_methods = [
        MultiplicityMethod::None,
        MultiplicityMethod::TukeyHsd,
        MultiplicityMethod::Dunnett { control_column: 0 },
        MultiplicityMethod::DunnRankSum,
        MultiplicityMethod::Bonferroni,
        MultiplicityMethod::HolmBonferroni,
        MultiplicityMethod::Hochberg,
        MultiplicityMethod::Hommel,
        MultiplicityMethod::Sidak,
        MultiplicityMethod::HolmSidak,
        MultiplicityMethod::Duncan,
        MultiplicityMethod::Scheffe,
        MultiplicityMethod::FisherLsd,
        MultiplicityMethod::GamesHowell,
        MultiplicityMethod::DunnettT3,
        MultiplicityMethod::TamhaneT2,
        MultiplicityMethod::BenjaminiHochbergFdr,
        MultiplicityMethod::TwoStageBkyFdr,
        MultiplicityMethod::BenjaminiYekutieliFdr,
        MultiplicityMethod::NewmanKeuls,
        MultiplicityMethod::LinearTrend,
    ];
    for &locale in LOCALES {
        let mut seen_mc = HashSet::new();
        for method in all_mc_methods {
            let tip = multiplicity_hover_help(locale, method);
            assert!(!tip.trim().is_empty(), "empty MC hover help for {method:?} in locale {locale}");
            assert!(seen_mc.insert(tip), "duplicate MC hover help `{tip}` for {method:?} in locale {locale}");
        }
        let mut seen_ci = HashSet::new();
        for choice in FitCiChoice::ALL {
            let tip = fit_ci_hover_help(locale, choice);
            assert!(!tip.trim().is_empty(), "empty CI hover help for {choice:?} in locale {locale}");
            assert!(seen_ci.insert(tip), "duplicate CI hover help `{tip}` for {choice:?} in locale {locale}");
        }
    }

    // 2. Rendered One-Way ANOVA modal (Multiple Comparisons tab): hover every MC radio and segmented button.
    let (doc, col_id) = seed_column_doc(
        "ANOVA Hover Help",
        "col-anova-hover",
        "Dose Response Column",
        ColumnDesignHint::UnpairedReplicates,
        &[("Control", &[10.1, 10.4, 9.9, 10.2]), ("Low Dose", &[12.8, 13.1, 12.6, 13.0]), ("High Dose", &[16.4, 16.9, 16.2, 16.7])],
    )?;
    let mut app_anova = UiApp::from_session(Session::from_document(doc));
    app_anova.sync_views();
    let _ = app_anova.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-anova-hover", "source_sheet_id": col_id.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
    )?;
    let rs_anova = SheetId::try_new("res-anova-hover")?;
    let doc_anova = app_anova.document().clone();
    assert!(app_anova.canvas_dialogs.open_edit_parameters(&doc_anova, &rs_anova));
    app_anova.sync_views();

    let mut anova_drv = make_shell_driver(app_anova, ViewportMetrics::new(1280.0, 800.0, 1.0));
    anova_drv.click_widget_id("edit.tab.multiple_comparisons")?;
    assert_eq!(anova_drv.state().views.anova_modal.active_tab, AnovaModalTab::MultipleComparisons);
    anova_drv.click_widget_id("edit.post_hoc.more_toggle")?;

    let rendered_mc_choices = [
        ("edit.post_hoc.tukey", MultiplicityMethod::TukeyHsd),
        ("edit.post_hoc.dunnett", MultiplicityMethod::Dunnett { control_column: 0 }),
        ("edit.post_hoc.dunn", MultiplicityMethod::DunnRankSum),
        ("edit.post_hoc.bonferroni", MultiplicityMethod::Bonferroni),
        ("edit.post_hoc.holm_bonferroni", MultiplicityMethod::HolmBonferroni),
        ("edit.post_hoc.hochberg", MultiplicityMethod::Hochberg),
        ("edit.post_hoc.hommel", MultiplicityMethod::Hommel),
        ("edit.post_hoc.sidak", MultiplicityMethod::Sidak),
        ("edit.post_hoc.holm_sidak", MultiplicityMethod::HolmSidak),
        ("edit.post_hoc.duncan", MultiplicityMethod::Duncan),
        ("edit.post_hoc.scheffe", MultiplicityMethod::Scheffe),
        ("edit.post_hoc.fisher_lsd", MultiplicityMethod::FisherLsd),
        ("edit.post_hoc.games_howell", MultiplicityMethod::GamesHowell),
        ("edit.post_hoc.none", MultiplicityMethod::None),
        ("edit.post_hoc.bh", MultiplicityMethod::BenjaminiHochbergFdr),
        ("edit.post_hoc.bky", MultiplicityMethod::TwoStageBkyFdr),
        ("edit.post_hoc.by", MultiplicityMethod::BenjaminiYekutieliFdr),
    ];
    for (wid, method) in rendered_mc_choices {
        let expected = multiplicity_hover_help("en", method);
        anova_drv.hover_widget_id(wid)?;
        let tips = anova_drv.visible_tooltip_texts();
        if matches!(method, MultiplicityMethod::DunnRankSum) {
            assert!(
                tips.iter().any(|t| t.contains("Assume Gaussian = No")) && !tips.iter().any(|t| t.contains(expected)),
                "disabled Dunn choice must replace description with disabled reason, got {tips:?}"
            );
        } else {
            assert!(tips.iter().any(|t| t.contains(expected)), "expected hover help `{expected}` on `{wid}`, got {tips:?}");
        }
    }
    // Switching Assume Gaussian = No enables Dunn and surfaces its statistical hover help.
    anova_drv.click_widget_id("edit.tab.experimental_design")?;
    anova_drv.click_widget_id("edit.assume_gaussian")?;
    anova_drv.click_widget_id("edit.tab.multiple_comparisons")?;
    anova_drv.hover_widget_id("edit.post_hoc.dunn")?;
    let dunn_tips = anova_drv.visible_tooltip_texts();
    let dunn_expected = multiplicity_hover_help("en", MultiplicityMethod::DunnRankSum);
    assert!(dunn_tips.iter().any(|t| t.contains(dunn_expected)), "enabled Dunn missing hover help `{dunn_expected}`, got {dunn_tips:?}");

    // 3. Rendered Nonlinear Curve Fitting modal (Output tab): hover every CI and curve-band choice.
    let (mut app_fit, xy_id) = crate::helpers::seed_xy_app(&[-9.0, -8.0, -7.0, -6.0, -5.0], &[5.0, 15.0, 50.0, 85.0, 98.0]);
    let _ = app_fit.execute_command(
        "analysis.run",
        json!({
            "sheet_id": "res-fit-hover",
            "source_sheet_id": xy_id.as_str(),
            "kind": "nonlinear_regression",
            "equation_id": "log_agonist_vs_response_4pl"
        }),
    )?;
    let rs_fit = SheetId::try_new("res-fit-hover")?;
    let doc_fit = app_fit.document().clone();
    assert!(app_fit.canvas_dialogs.open_edit_parameters(&doc_fit, &rs_fit));
    app_fit.sync_views();

    let mut fit_drv = make_shell_driver(app_fit, ViewportMetrics::new(1280.0, 800.0, 1.0));
    fit_drv.click_widget_id("fit.tab.output")?;
    for choice in FitCiChoice::ALL {
        let wid = choice.widget_id();
        let expected = fit_ci_hover_help("en", choice);
        fit_drv.hover_widget_id(wid)?;
        let tips = fit_drv.visible_tooltip_texts();
        assert!(tips.iter().any(|t| t.contains(expected)), "expected hover help `{expected}` on `{wid}`, got {tips:?}");
    }
    Ok(())
}
