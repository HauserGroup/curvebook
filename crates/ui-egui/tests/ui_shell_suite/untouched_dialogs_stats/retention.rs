//! Guards for auto-graph enablement on existing analyses, secondary One-Way ANOVA post-hoc
//! visibility, 2-way Grouped interaction-order gating, and mid-session toggle-off-and-back
//! value retention across statistical parameter dialogs.

use curvebook_doc::{
    AnalysisKind, AreaUnderCurveSpec, AucBaseline, BayesFactorSpec, BootstrapCiMethod, BootstrapCiSpec, ClusterDirection, ClusterDistance,
    ClusterLinkage, ContingencyMethod, ContingencySpec, CurveCalculusOp, CurveCalculusSpec, DemingErrorSpec, DescriptiveSpec, DiagnosticPlotKind,
    EquivalenceBoundsUnit, EquivalenceSpec, FactorialAnovaSpec, FrequencyBinningRule, FrequencyDistributionSpec, GraphKind, KMeansAlgorithm,
    KappaWeighting, LinearRegressionSpec, LognormalRowTestMode, MultipleRowTestsSpec, MultiplicityMethod, MultivariateSpec, OneWayAnovaSpec,
    OneWayMethod, OutlierSpec, PcaRetentionRule, RepeatedMeasuresDesign, ReplicateFitMode, RmSphericityCorrection, SheetId, SimpleLogisticSpec,
    TwoGroupMethod, TwoGroupSpec,
};
use curvebook_ui_egui::control_io::dispatch_ui_command;
use serde_json::json;

use super::fixtures::{self, DS_COL_UNPAIRED, DS_CONT_3X3, DS_GRP_2X3, DS_MV_RICH, DS_XY_BIN, DS_XY_MULTI};
use super::{
    SpecMeta, StatsDialogCase, TestRes, build_run_params, diff_json, ensure, force_close_dialog, make_driver_for_locale, sync_app_to_driver,
};

type RetentionDriver = crate::prelude::EguiHumanPathDriver<'static, crate::prelude::ShellTestState>;

fn retention_case(name: &'static str, source_sheet_id: &'static str, kind: AnalysisKind, meta: SpecMeta) -> StatsDialogCase {
    StatsDialogCase { name, source_sheet_id, kind, meta, allow_failed: false }
}

fn click_scrolled(driver: &mut RetentionDriver, wid: &str) -> Result<(), String> {
    if driver.frame_meta().find_by_widget_id(wid).is_none()
        && let Some(dlg_rect) = driver.state().dialog_rect_pt
    {
        for _ in 0..8 {
            driver.wheel_at(dlg_rect.center(), egui::vec2(0.0, -220.0))?;
            if driver.frame_meta().find_by_widget_id(wid).is_some() {
                break;
            }
        }
    }
    driver.click_widget_id(wid)
}

fn setup_and_snapshot(driver: &mut RetentionDriver, res_id: &str, case: &StatsDialogCase) -> Result<serde_json::Value, String> {
    let params = build_run_params(res_id, case)?;
    driver.state_mut().app.execute_command("analysis.run", params).map_err(|e| format!("setup `{res_id}`: {e}"))?;
    let rs_id = SheetId::new(res_id);
    let spec = &driver.state().app.document().result_sheet(&rs_id).ok_or_else(|| format!("missing `{res_id}`"))?.analysis;
    serde_json::to_value(spec).map_err(|e| e.to_string())
}

#[test]
fn untouched_stats_autographs_secondary_posthoc_and_factorial_order() -> TestRes {
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");
    let mut failures = Vec::new();

    // 1. Existing analyses (!pending_create) keep auto-graph checkboxes enabled when no linked
    //    graph of that kind exists (and creating via OK works), then disable them with a clear
    //    reason once a linked graph of that kind already exists on `doc`.
    let auto_graph_cases = [
        (
            "res-ag-pca",
            "edit.pca.biplot",
            GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot),
            retention_case(
                "ag_pca",
                DS_MV_RICH,
                AnalysisKind::Multivariate(MultivariateSpec::Pca {
                    standardize: true,
                    parallel_analysis_seed: None,
                    pcr_outcome_column: None,
                    retention_rule: PcaRetentionRule::KaiserOrParallel,
                    emit_extra_matrices: false,
                }),
                SpecMeta::non_default_a(),
            ),
        ),
        (
            "res-ag-cluster",
            "edit.cluster.dendrogram",
            GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram),
            retention_case(
                "ag_cluster",
                DS_MV_RICH,
                AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                    k_means_k: Some(3),
                    distance: ClusterDistance::Euclidean,
                    linkage: ClusterLinkage::Ward,
                    k_sweep_max: None,
                    consensus_optimal_k: false,
                    kmeans_algorithm: KMeansAlgorithm::Lloyd,
                    cluster_direction: ClusterDirection::Rows,
                    cut_height: None,
                    emit_anova_tab: false,
                }),
                SpecMeta::non_default_a(),
            ),
        ),
        (
            "res-ag-cc",
            "edit.curve_calc.create_graph",
            GraphKind::Xy,
            retention_case(
                "ag_curve_calc",
                DS_XY_MULTI,
                AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::FirstDerivative }),
                SpecMeta::non_default_a(),
            ),
        ),
    ];
    for (res_id, wid, graph_kind, case) in &auto_graph_cases {
        let _ = setup_and_snapshot(&mut driver, res_id, case)?;
        let res_sheet_id = SheetId::new(*res_id);
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": res_id }))?;
        sync_app_to_driver(&mut driver);
        let entry_missing = driver.frame_meta().find_by_widget_id(wid).cloned();
        if !entry_missing.as_ref().is_some_and(|e| e.enabled && e.disabled_reason.is_none()) {
            failures.push(format!("auto-graph `{wid}` on existing `{res_id}` without linked graph must be enabled, got {entry_missing:?}"));
            force_close_dialog(&mut driver);
            continue;
        }
        driver.click_widget_id(wid)?;
        driver.click_widget_id("modal.ok")?;
        let created =
            driver.state().app.document().graph_sheets.iter().any(|g| g.spec.primary_source_sheet_id == res_sheet_id && g.spec.kind == *graph_kind);
        if !created {
            failures.push(format!("checking `{wid}` + OK on existing `{res_id}` must create linked `{graph_kind:?}` graph"));
            continue;
        }

        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": res_id }))?;
        sync_app_to_driver(&mut driver);
        let entry_exists = driver.frame_meta().find_by_widget_id(wid).cloned();
        if !entry_exists.as_ref().is_some_and(|e| !e.enabled && e.disabled_reason.as_deref().is_some_and(|r| !r.is_empty())) {
            failures.push(format!(
                "auto-graph `{wid}` on existing `{res_id}` with linked graph already present must be disabled with reason, got {entry_exists:?}"
            ));
        }
        force_close_dialog(&mut driver);
    }

    // 2. Saved One-Way ANOVA specs with DunnettT3, TamhaneT2, NewmanKeuls, LinearTrend show active radio & roundtrip untouched.
    let secondary_posthoc_cases = [
        ("res-ph-dt3", OneWayMethod::WelchAnova, MultiplicityMethod::DunnettT3, "edit.post_hoc.dunnett_t3"),
        ("res-ph-t2", OneWayMethod::WelchAnova, MultiplicityMethod::TamhaneT2, "edit.post_hoc.tamhane_t2"),
        ("res-ph-nk", OneWayMethod::OrdinaryAnova, MultiplicityMethod::NewmanKeuls, "edit.post_hoc.newman_keuls"),
        ("res-ph-lt", OneWayMethod::OrdinaryAnova, MultiplicityMethod::LinearTrend, "edit.post_hoc.linear_trend"),
    ];
    for (res_id, method, mult_method, wid) in secondary_posthoc_cases {
        let mut anova = OneWayAnovaSpec { method, ..OneWayAnovaSpec::default() };
        anova.multiplicity.method = mult_method;
        let case = retention_case("ph_sec", DS_COL_UNPAIRED, AnalysisKind::OneWayAnova(anova), SpecMeta::non_default_a());
        let before = setup_and_snapshot(&mut driver, res_id, &case)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": res_id }))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("edit.tab.multiple_comparisons")?;
        let entry = driver.frame_meta().find_by_widget_id(wid).cloned();
        if entry.as_ref().and_then(|e| e.value.as_ref()) != Some(&json!(true)) {
            failures.push(format!("OneWayAnova `{mult_method:?}` did not display active `{wid}`, got {entry:?}"));
        }
        driver.click_widget_id("modal.ok")?;
        let after =
            serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new(res_id)).unwrap().analysis).map_err(|e| e.to_string())?;
        let mut diffs = Vec::new();
        diff_json("", &before, &after, &mut diffs);
        if !diffs.is_empty() {
            failures.push(format!("OneWayAnova `{mult_method:?}` mutated untouched:\n  {}", diffs.join("\n  ")));
        }
    }

    // 2b. New desktop One-Way ANOVA analysis excludes Newman-Keuls (`R39.15`).
    {
        let fresh = retention_case(
            "ph_new_no_nk",
            DS_COL_UNPAIRED,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)),
            SpecMeta::non_default_a(),
        );
        let _ = setup_and_snapshot(&mut driver, "res-ph-new-no-nk", &fresh)?;
        dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-ph-new-no-nk" }))?;
        sync_app_to_driver(&mut driver);
        driver.click_widget_id("edit.tab.multiple_comparisons")?;
        driver.click_widget_id("edit.post_hoc.more_toggle")?;
        if driver.frame_meta().find_by_widget_id("edit.post_hoc.newman_keuls").is_some() {
            failures.push(String::from("Newman-Keuls must be excluded from new desktop One-Way ANOVA analyses"));
        }
        force_close_dialog(&mut driver);
    }

    // 3. 2-way Grouped FactorialAnova disables `edit.fac.order.3` with clear reason.
    let fac2 = retention_case("fac_2way_ord3", DS_GRP_2X3, AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()), SpecMeta::non_default_a());
    let _ = setup_and_snapshot(&mut driver, "res-fac-2way-ord3", &fac2)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-fac-2way-ord3" }))?;
    sync_app_to_driver(&mut driver);
    let ord3 = driver.frame_meta().find_by_widget_id("edit.fac.order.3").cloned();
    if !ord3.as_ref().is_some_and(|e| !e.enabled && e.disabled_reason.as_deref().is_some_and(|r| !r.is_empty())) {
        failures.push(format!("2-way Grouped FactorialAnova must disable `edit.fac.order.3` with reason, got {ord3:?}"));
    }
    force_close_dialog(&mut driver);

    ensure(failures.is_empty(), format!("auto-graph / post-hoc / factorial order check(s) FAILED:\n{}", failures.join("\n")))
}

fn check_outlier_and_factorial_rm_mid_session(driver: &mut RetentionDriver, failures: &mut Vec<String>) -> TestRes {
    let case = retention_case(
        "tog_outlier_mid",
        DS_COL_UNPAIRED,
        AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 2.5 }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-out", &case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-out" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.outlier.q.inc")?;
    driver.click_widget_id("edit.outlier.grubbs")?;
    driver.click_widget_id("edit.outlier.rout")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent })) if (*fdr_q_percent - 3.0).abs() < 1e-9
    ) {
        failures.push(format!("mid-session Outlier Q lost: {:?}", driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)));
    }
    force_close_dialog(driver);

    let fac_case = retention_case(
        "tog_fac_rm_mid",
        DS_GRP_2X3,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
            ..Default::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-fac-rm", &fac_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-fac-rm" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.tab.repeated_measures")?;
    driver.click_widget_id("edit.fac.rm.both")?;
    driver.click_widget_id("edit.fac.sphericity.hf")?;
    driver.click_widget_id("edit.tab.experimental_design")?;
    driver.click_widget_id("edit.paired_or_matched")?;
    driver.click_widget_id("edit.paired_or_matched")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::FactorialAnova(f))
            if f.repeated_measures == RepeatedMeasuresDesign::BothFactorsMatched
                && f.sphericity_correction == RmSphericityCorrection::HuynhFeldt
    ) {
        failures.push(format!("mid-session Factorial RM lost: {:?}", driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)));
    }
    force_close_dialog(driver);
    Ok(())
}

fn check_two_group_desc_and_freq_retention(driver: &mut RetentionDriver, failures: &mut Vec<String>) -> TestRes {
    let orig_eq = EquivalenceSpec { lower: -1.75, upper: 1.75, unit: EquivalenceBoundsUnit::Raw, reason: Some(String::from("bioequiv")) };
    let orig_bf = BayesFactorSpec { prior_scale_r: 0.5 };
    let orig_boot = BootstrapCiSpec { resamples: 2500, method: BootstrapCiMethod::Percentile, seed: 77 };
    let tg_case = retention_case(
        "tog_tg_adv",
        DS_COL_UNPAIRED,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::UnpairedT,
            equivalence: Some(orig_eq.clone()),
            bayes_factor: Some(orig_bf),
            bootstrap_ci: Some(orig_boot),
            ..TwoGroupSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-tg", &tg_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-tg" }))?;
    sync_app_to_driver(driver);
    for wid in ["edit.tg.tost_enable", "edit.two_group.bayes_factor", "edit.tg.bootstrap_ci"] {
        click_scrolled(driver, wid)?;
        click_scrolled(driver, wid)?;
    }
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::TwoGroupComparison(t))
            if t.equivalence == Some(orig_eq) && t.bayes_factor == Some(orig_bf) && t.bootstrap_ci == Some(orig_boot)
    ) {
        failures.push(format!(
            "TwoGroup advanced toggle-back lost values: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);

    let desc_boot = BootstrapCiSpec { resamples: 3000, method: BootstrapCiMethod::Percentile, seed: 99 };
    let desc_case = retention_case(
        "tog_desc",
        DS_COL_UNPAIRED,
        AnalysisKind::DescriptiveStats(DescriptiveSpec {
            custom_upper_percentile: Some(92.5),
            bootstrap_ci: Some(desc_boot),
            ..DescriptiveSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-desc", &desc_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-desc" }))?;
    sync_app_to_driver(driver);
    for wid in ["edit.desc.custom_pct_toggle", "edit.desc.bootstrap_ci"] {
        click_scrolled(driver, wid)?;
        click_scrolled(driver, wid)?;
    }
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::DescriptiveStats(d)) if d.custom_upper_percentile == Some(92.5) && d.bootstrap_ci == Some(desc_boot)
    ) {
        failures.push(format!(
            "DescriptiveStats toggle-back lost values: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);

    let freq_case = retention_case(
        "tog_freq",
        DS_COL_UNPAIRED,
        AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.75 },
            ..FrequencyDistributionSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-freq", &freq_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-freq" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.freq.binning.scott")?;
    driver.click_widget_id("edit.freq.binning.explicit")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::FrequencyDistribution(f))
            if matches!(f.binning_rule, FrequencyBinningRule::ExplicitWidth { width } if (width - 2.75).abs() < 1e-9)
    ) {
        failures.push(format!(
            "FrequencyDistribution ExplicitWidth lost: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);
    Ok(())
}

fn check_linear_logistic_and_curve_retention(driver: &mut RetentionDriver, failures: &mut Vec<String>) -> TestRes {
    let lin_deming_case = retention_case(
        "tog_lin_deming",
        DS_XY_MULTI,
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            deming_model_ii: true,
            deming_error: DemingErrorSpec::StandardDeviations { sd_x: 0.4, sd_y: 1.8 },
            ..LinearRegressionSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-lin-deming", &lin_deming_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-lin-deming" }))?;
    sync_app_to_driver(driver);
    click_scrolled(driver, "edit.lin.deming.equal")?;
    click_scrolled(driver, "edit.lin.deming.sds")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::LinearRegression(l))
            if matches!(l.deming_error, DemingErrorSpec::StandardDeviations { sd_x, sd_y } if (sd_x - 0.4).abs() < 1e-9 && (sd_y - 1.8).abs() < 1e-9)
    ) {
        failures
            .push(format!("LinearRegression Deming SDs lost: {:?}", driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)));
    }
    force_close_dialog(driver);

    let lin_case = retention_case(
        "tog_lin",
        DS_XY_MULTI,
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            deming_model_ii: false,
            fixed_point: Some((3.5, -1.25)),
            standard_addition: true,
            replicate_fit_mode: ReplicateFitMode::RowMeansOnly,
            ..LinearRegressionSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-lin", &lin_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-lin" }))?;
    sync_app_to_driver(driver);
    click_scrolled(driver, "edit.lin.deming")?;
    if let Some(dlg_rect) = driver.state().dialog_rect_pt {
        for _ in 0..4 {
            driver.wheel_at(dlg_rect.center(), egui::vec2(0.0, 220.0))?;
        }
    }
    driver.click_widget_id("edit.lin.ols")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::LinearRegression(l))
            if l.fixed_point == Some((3.5, -1.25)) && l.standard_addition && l.replicate_fit_mode == ReplicateFitMode::RowMeansOnly
    ) {
        failures.push(format!(
            "LinearRegression OLS->Deming->OLS lost settings: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    driver.click_widget_id("edit.lin.fixed_point")?;
    driver.click_widget_id("edit.lin.fixed_point")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::LinearRegression(l)) if l.fixed_point == Some((3.5, -1.25))
    ) {
        failures.push(format!(
            "LinearRegression fixed_point toggle lost: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);

    let sl_case = retention_case(
        "tog_sl",
        DS_XY_BIN,
        AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec {
            plot_x_min: Some(-3.25),
            plot_x_max: Some(14.75),
            ..SimpleLogisticSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-sl", &sl_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-sl" }))?;
    sync_app_to_driver(driver);
    for wid in ["edit.sl.plot_x_min_toggle", "edit.sl.plot_x_max_toggle"] {
        driver.click_widget_id(wid)?;
        driver.click_widget_id(wid)?;
    }
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::SimpleLogisticRegression(s)) if s.plot_x_min == Some(-3.25) && s.plot_x_max == Some(14.75)
    ) {
        failures
            .push(format!("SimpleLogistic plot_x toggle lost: {:?}", driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)));
    }
    force_close_dialog(driver);

    let cc_case = retention_case(
        "tog_cc",
        DS_XY_MULTI,
        AnalysisKind::CurveCalculus(CurveCalculusSpec { operation: CurveCalculusOp::SmoothLowess { span: 0.42, robustness_iters: 4 } }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-cc", &cc_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-cc" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.curve_calc.op.first_deriv")?;
    driver.click_widget_id("edit.curve_calc.op.lowess")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::CurveCalculus(c))
            if matches!(c.operation, CurveCalculusOp::SmoothLowess { span, robustness_iters: 4 } if (span - 0.42).abs() < 1e-9)
    ) {
        failures.push(format!(
            "CurveCalculus LOWESS op switch lost params: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);

    let auc_case = retention_case(
        "tog_auc",
        DS_XY_MULTI,
        AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec { baseline: AucBaseline::Fixed { value: 3.25 }, ..AreaUnderCurveSpec::default() }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-auc", &auc_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-auc" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.auc.baseline.first_point")?;
    driver.click_widget_id("edit.auc.baseline.fixed")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::AreaUnderCurve(a)) if matches!(a.baseline, AucBaseline::Fixed { value } if (value - 3.25).abs() < 1e-9)
    ) {
        failures.push(format!("AUC Fixed baseline lost: {:?}", driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)));
    }
    force_close_dialog(driver);
    Ok(())
}

fn check_pca_and_contingency_retention(driver: &mut RetentionDriver, failures: &mut Vec<String>) -> TestRes {
    let pca_case = retention_case(
        "tog_pca",
        DS_MV_RICH,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: Some(1337),
            pcr_outcome_column: None,
            retention_rule: PcaRetentionRule::CumulativeVariancePercent(92.5),
            emit_extra_matrices: false,
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-pca", &pca_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-pca" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.pca.parallel")?;
    driver.click_widget_id("edit.pca.parallel")?;
    driver.click_widget_id("edit.pca.retention_rule")?;
    driver.click_widget_id("edit.pca.retention.all")?;
    driver.click_widget_id("edit.pca.retention_rule")?;
    driver.click_widget_id("edit.pca.retention.cum_var")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::Multivariate(MultivariateSpec::Pca {
            parallel_analysis_seed: Some(1337),
            retention_rule: PcaRetentionRule::CumulativeVariancePercent(p),
            ..
        })) if (p - 92.5).abs() < 1e-9
    ) {
        failures
            .push(format!("PCA parallel/retention toggle lost: {:?}", driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)));
    }
    force_close_dialog(driver);

    let cont_case = retention_case(
        "tog_cont",
        DS_CONT_3X3,
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::CohenKappa { weighting: KappaWeighting::Quadratic },
            ..ContingencySpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-cont", &cont_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-cont" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.cont.chisq")?;
    driver.click_widget_id("edit.cont.kappa")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::Contingency(c)) if c.method == ContingencyMethod::CohenKappa { weighting: KappaWeighting::Quadratic }
    ) {
        failures.push(format!(
            "Contingency CohenKappa weighting lost: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);
    Ok(())
}

fn check_row_t_and_fac_q_retention(driver: &mut RetentionDriver, failures: &mut Vec<String>) -> TestRes {
    let rt_case = retention_case(
        "tog_row_t",
        DS_GRP_2X3,
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            paired: false,
            nonparametric: false,
            lognormal_mode: LognormalRowTestMode::None,
            ..MultipleRowTestsSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-rowt", &rt_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-rowt" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.row_t.lognormal.ratio_paired")?;
    driver.click_widget_id("edit.row_t.lognormal.none")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::MultipleRowTTests(mr)) if !mr.paired && mr.lognormal_mode == LognormalRowTestMode::None
    ) {
        failures.push(format!(
            "RowT RatioPaired->None left paired=true: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    driver.click_widget_id("edit.row_t.lognormal.ratio_paired")?;
    driver.click_widget_id("edit.row_t.nonparam")?;
    driver.click_widget_id("edit.row_t.nonparam")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::MultipleRowTTests(mr)) if !mr.nonparametric && mr.lognormal_mode == LognormalRowTestMode::RatioPaired
    ) {
        failures.push(format!(
            "RowT nonparam roundtrip lost RatioPaired: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    driver.click_widget_id("edit.row_t.paired")?;
    driver.click_widget_id("edit.row_t.paired")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::MultipleRowTTests(mr)) if mr.paired && mr.lognormal_mode == LognormalRowTestMode::RatioPaired
    ) {
        failures.push(format!(
            "RowT paired roundtrip lost RatioPaired: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);

    let mut fac_q = FactorialAnovaSpec { control_factor: Some(1), ..Default::default() };
    fac_q.multiplicity.method = MultiplicityMethod::HolmBonferroni;
    fac_q.multiplicity.control_column = Some(1);
    let fq_case = retention_case("tog_fac_q", DS_GRP_2X3, AnalysisKind::FactorialAnova(fac_q), SpecMeta::non_default_a());
    let _ = setup_and_snapshot(driver, "res-tog-fac-q", &fq_case)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-fac-q" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.tab.multiple_comparisons")?;
    driver.click_widget_id("edit.fac.question.none")?;
    driver.click_widget_id("edit.fac.question.vs_control")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::FactorialAnova(f))
            if f.multiplicity.method == MultiplicityMethod::HolmBonferroni && f.multiplicity.control_column == Some(1)
    ) {
        failures.push(format!(
            "FactorialQuestion None->VsControl lost control_column: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);
    Ok(())
}

fn check_row_t_explicit_edit_clears_toggle_memory(driver: &mut RetentionDriver, failures: &mut Vec<String>) -> TestRes {
    // Path 1: paired + RatioPaired -> uncheck paired -> explicitly choose None -> re-check paired
    // must stay None (must NOT silently jump back to RatioPaired).
    let mut paired_meta = SpecMeta::non_default_a();
    paired_meta.selected_data_sets = vec![0, 1];
    let rt_ratio = retention_case(
        "tog_row_t_clear_unpaired",
        DS_GRP_2X3,
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            paired: true,
            nonparametric: false,
            lognormal_mode: LognormalRowTestMode::RatioPaired,
            ..MultipleRowTestsSpec::default()
        }),
        paired_meta,
    );
    let _ = setup_and_snapshot(driver, "res-tog-rowt-clear-a", &rt_ratio)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-rowt-clear-a" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.row_t.paired")?;
    driver.click_widget_id("edit.row_t.lognormal.none")?;
    driver.click_widget_id("edit.row_t.paired")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::MultipleRowTTests(mr)) if mr.paired && mr.lognormal_mode == LognormalRowTestMode::None
    ) {
        failures.push(format!(
            "RowT explicit None cleared then re-paired should stay None, got: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);

    // Path 2 (symmetric): unpaired + None -> RatioPaired -> uncheck paired -> re-check paired -> None
    // must keep paired = true (explicit paired toggle cleared saved pre-ratio unpaired state).
    let rt_none = retention_case(
        "tog_row_t_clear_ratio",
        DS_GRP_2X3,
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            paired: false,
            nonparametric: false,
            lognormal_mode: LognormalRowTestMode::None,
            ..MultipleRowTestsSpec::default()
        }),
        SpecMeta::non_default_a(),
    );
    let _ = setup_and_snapshot(driver, "res-tog-rowt-clear-b", &rt_none)?;
    dispatch_ui_command(&mut driver.state_mut().app, "ui.editParams.open", &json!({ "sheet_id": "res-tog-rowt-clear-b" }))?;
    sync_app_to_driver(driver);
    driver.click_widget_id("edit.row_t.lognormal.ratio_paired")?;
    driver.click_widget_id("edit.row_t.paired")?;
    driver.click_widget_id("edit.row_t.paired")?;
    driver.click_widget_id("edit.row_t.lognormal.none")?;
    if !matches!(
        driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind),
        Some(AnalysisKind::MultipleRowTTests(mr)) if mr.paired && mr.lognormal_mode == LognormalRowTestMode::None
    ) {
        failures.push(format!(
            "RowT explicit paired toggle should clear saved pre-ratio unpaired state, got: {:?}",
            driver.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|d| &d.kind)
        ));
    }
    force_close_dialog(driver);
    Ok(())
}

#[test]
fn untouched_stats_toggle_off_and_back_retention() -> TestRes {
    let base_doc = fixtures::build_all_stats_archetypes_doc()?;
    let mut driver = make_driver_for_locale(base_doc, "en");
    let mut failures = Vec::new();
    check_outlier_and_factorial_rm_mid_session(&mut driver, &mut failures)?;
    check_two_group_desc_and_freq_retention(&mut driver, &mut failures)?;
    check_linear_logistic_and_curve_retention(&mut driver, &mut failures)?;
    check_pca_and_contingency_retention(&mut driver, &mut failures)?;
    check_row_t_and_fac_q_retention(&mut driver, &mut failures)?;
    check_row_t_explicit_edit_clears_toggle_memory(&mut driver, &mut failures)?;
    ensure(failures.is_empty(), format!("toggle-off-and-back retention check(s) FAILED:\n{}", failures.join("\n")))
}
