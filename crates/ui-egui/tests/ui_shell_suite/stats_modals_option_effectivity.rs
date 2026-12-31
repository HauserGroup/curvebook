//! Option-effectivity sweep for `stats_modals`:
//! Opens `EditAnalysisParameters` across every statistical, regression, survival, contingency,
//! multivariate, and curve-ops `AnalysisKind` rendered in `stats_modals` on matching data-table
//! fixtures, walks every modal tab, toggles every enabled interactive checkbox/radio/segmented
//! control, and asserts that each control mutates the staged `AnalysisSpec` draft (with a minimal
//! explicit allowlist only for UI-only / display-only controls).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;

use curvebook_doc::{
    AreaUnderCurveSpec, BlandAltmanSpec, CmhSpec, CompetingRisksSpec, CurveCalculusSpec, FractionOfTotalSpec, FrequencyDistributionSpec,
    LeveneTestSpec, LinearRegressionSpec, ManovaSpec, MultipleRowTestsSpec, NestedAnalysisSpec, PValueStackSpec, PassingBablokSpec, RocSpec,
    RowStatisticsSpec, SimpleLogisticSpec, SplineLowessSpec,
};

/// Minimal explicit allowlist of controls in `stats_modals` that are intentionally no-ops when
/// clicked in the default baseline state (e.g. `"edit.dataset.all"` when all datasets are already
/// selected and deselecting all datasets is disallowed, plus UI-only default-save buttons).
const UI_ONLY_CONTROL_ALLOWLIST: &[&str] = &[
    "edit.dataset.all",
    "edit.save_as_default",
    "edit.save_defaults",
    "edit.reset_defaults",
    "edit.descriptive.save_as_default",
    "edit.p_value_format.help",
];

fn seed_all_archetypes_doc() -> Result<ProjectDocument, String> {
    let mut doc = ShellFixture::new("Stats Modals Option Effectivity")
        .with_column(
            "col-main",
            "Column 3-Group",
            ColumnDesignHint::UnpairedReplicates,
            &[
                ("Control", &[10.1, 10.4, 9.8, 10.2, 10.0, 10.5]),
                ("Treated A", &[14.2, 14.8, 13.9, 14.5, 14.1, 14.6]),
                ("Treated B", &[17.0, 17.5, 16.9, 17.3, 17.1, 17.6]),
            ],
        )
        .with_column(
            "col-2g",
            "Column 2-Group",
            ColumnDesignHint::UnpairedReplicates,
            &[("Control", &[10.1, 11.4, 9.8, 12.2, 10.5, 11.0]), ("Treated", &[14.5, 16.2, 13.8, 17.9, 15.1, 16.8])],
        )
        .with_column("col-pval", "P Values", ColumnDesignHint::UnpairedReplicates, &[("P", &[0.002, 0.015, 0.04, 0.12, 0.35])])
        .with_xy(
            "xy-dose",
            "XY Dose Response",
            "Dose",
            &[1.0, 2.0, 4.0, 8.0, 16.0, 32.0],
            &[("Response A", &[10.0, 22.0, 48.0, 74.0, 89.0, 96.0]), ("Response B", &[12.0, 25.0, 52.0, 78.0, 91.0, 97.0])],
        )
        .with_contingency("cont-2x2", "Contingency 2x2", &[], &[("Yes", &[18.0, 6.0]), ("No", &[7.0, 17.0])])
        .with_multiple_variables(
            "mv-clinical",
            "Clinical MV",
            &[
                ("Y", VariableRole::Continuous),
                ("Group", VariableRole::Categorical),
                ("Cov", VariableRole::Continuous),
                ("Time", VariableRole::Continuous),
                ("Event", VariableRole::Continuous),
                ("Stratum", VariableRole::Categorical),
                ("OutcomeBin", VariableRole::Categorical),
                ("Y2", VariableRole::Continuous),
            ],
            8,
            |mv| {
                for r in 0..8 {
                    mv.variables[0].cells[r] = Cell::number(10.0 + (r as f64) * 2.3);
                    mv.variables[1].cells[r] = Cell::text(if r < 4 { "A" } else { "B" });
                    mv.variables[2].cells[r] = Cell::number(1.0 + (r as f64) * 0.5);
                    mv.variables[3].cells[r] = Cell::number(2.0 + (r as f64) * 1.5);
                    mv.variables[4].cells[r] = Cell::number(if r % 3 == 0 { 0.0 } else { 1.0 });
                    mv.variables[5].cells[r] = Cell::text(if r % 2 == 0 { "S1" } else { "S2" });
                    mv.variables[6].cells[r] = Cell::text(if r >= 3 { "Yes" } else { "No" });
                    mv.variables[7].cells[r] = Cell::number(5.0 + (r as f64) * 1.7);
                }
            },
        )
        .into_doc();

    // Add XY binary table (2 datasets) for SimpleLogisticRegression
    let mut xy_bin = XyTable::new(SubcolumnMode::Single, 2, 8).map_err(|e| e.to_string())?;
    xy_bin.x_title = String::from("Conc");
    xy_bin.data_sets[0].title = String::from("Outcome A");
    xy_bin.data_sets[1].title = String::from("Outcome B");
    for r in 0..8 {
        xy_bin.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy_bin.data_sets[0].cells[r][0] = Cell::number(if r >= 4 { 1.0 } else { 0.0 });
        xy_bin.data_sets[1].cells[r][0] = Cell::number(if r >= 3 { 1.0 } else { 0.0 });
    }
    doc.add_data_sheet(DataSheet::new("xy-bin", "XY Binary", TableArchetype::Xy(xy_bin)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    // Add Grouped table (2 rows x 2 cols x 3 replicates)
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).map_err(|e| e.to_string())?;
    grp.row_titles = vec![String::from("Low"), String::from("High")];
    grp.data_sets[0].title = String::from("Vehicle");
    grp.data_sets[1].title = String::from("Drug");
    for r in 0..2 {
        for (c, ds) in grp.data_sets.iter_mut().enumerate() {
            for (rep, cell) in ds.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r * 6 + c * 4 + rep) as f64);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("grp-1", "Grouped", TableArchetype::Grouped(grp)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    // Add Nested table (2 groups x 3 subcolumns x 3 replicates)
    let mut nested = NestedTable::new(2, 3, 3).map_err(|e| e.to_string())?;
    nested.groups[0].title = String::from("Ctrl");
    nested.groups[1].title = String::from("Drug");
    for (c, group) in nested.groups.iter_mut().enumerate() {
        for r in 0..3 {
            for (sub, cell) in group.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (c * 5 + sub * 2 + r) as f64);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("nested-1", "Nested", TableArchetype::Nested(nested)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    Ok(doc)
}

#[test]
fn stats_modals_controls_mutate_analysis_spec_sweep() -> TestRes {
    let base_doc = seed_all_archetypes_doc()?;
    let cat = |id: &str| default_analysis_kind_for_id(id).ok_or_else(|| format!("missing catalog kind `{id}`"));

    let modal_cases: Vec<(&'static str, &'static str, AnalysisKind)> = vec![
        ("two_group", "col-2g", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())),
        ("one_way_anova", "col-main", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())),
        ("factorial_anova", "grp-1", AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())),
        (
            "ancova",
            "mv-clinical",
            AnalysisKind::Ancova(curvebook_doc::AncovaSpec { response_column: 0, group_column: 1, covariate_columns: vec![2], ..Default::default() }),
        ),
        ("nested", "nested-1", AnalysisKind::NestedComparison(NestedAnalysisSpec::default())),
        ("multiple_row_t", "grp-1", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())),
        ("contingency", "cont-2x2", AnalysisKind::Contingency(ContingencySpec::default())),
        ("survival_km", "mv-clinical", cat("stats.survival_km")?),
        ("survival_cox", "mv-clinical", cat("stats.survival_cox")?),
        ("roc", "col-2g", AnalysisKind::RocCurve(RocSpec::default())),
        (
            "glm",
            "mv-clinical",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Linear,
                response_column: 0,
                predictor_columns: vec![1, 2],
                ..Default::default()
            }),
        ),
        ("mv_pca", "mv-clinical", cat("stats.pca")?),
        ("mv_corr", "mv-clinical", cat("stats.corr_matrix")?),
        ("mv_cluster", "mv-clinical", cat("stats.clustering")?),
        ("mv_imputation", "mv-clinical", cat("stats.multiple_imputation")?),
        ("descriptive", "col-main", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())),
        ("outlier", "col-main", cat("stats.outliers")?),
        ("bland_altman", "col-2g", AnalysisKind::BlandAltman(BlandAltmanSpec::default())),
        ("linear_reg", "xy-dose", AnalysisKind::LinearRegression(LinearRegressionSpec::default())),
        ("passing_bablok", "xy-dose", AnalysisKind::PassingBablok(PassingBablokSpec::default())),
        ("simple_logistic", "xy-bin", AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())),
        ("spline_lowess", "xy-dose", AnalysisKind::FitSplineLowess(SplineLowessSpec::default())),
        ("auc", "xy-dose", AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default())),
        ("levene", "col-main", AnalysisKind::LeveneTest(LeveneTestSpec::default())),
        ("frequency", "col-main", AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default())),
        ("row_stats", "grp-1", AnalysisKind::RowStatistics(RowStatisticsSpec::default())),
        ("fraction_of_total", "grp-1", AnalysisKind::FractionOfTotal(FractionOfTotalSpec::default())),
        ("curve_calculus", "xy-dose", AnalysisKind::CurveCalculus(CurveCalculusSpec::default())),
        ("pvalue_stack", "col-pval", AnalysisKind::PValueStack(PValueStackSpec::default())),
        ("manova", "mv-clinical", AnalysisKind::Manova(ManovaSpec { response_columns: vec![0, 7], group_column: Some(1) })),
        (
            "competing_risks",
            "mv-clinical",
            AnalysisKind::CompetingRisks(CompetingRisksSpec {
                time_column: Some(3),
                status_column: Some(4),
                group_column: Some(1),
                ..Default::default()
            }),
        ),
        (
            "cmh",
            "mv-clinical",
            AnalysisKind::CochranMantelHaenszel(CmhSpec {
                stratum_column: Some(5),
                exposure_column: Some(1),
                outcome_column: Some(6),
                ..Default::default()
            }),
        ),
    ];

    let mut total_toggled = 0usize;
    let mut families_with_toggles = BTreeSet::new();
    let mut dead_controls: Vec<String> = Vec::new();

    for (family_label, source_id, kind) in modal_cases {
        let mut doc = base_doc.clone();
        let res_id = SheetId::new(format!("res-{family_label}"));
        let mut spec = AnalysisSpec::new(res_id.clone(), source_id, kind).map_err(|e| format!("{family_label}: {e}"))?;
        spec.id = res_id.clone();
        let rs = ResultSheet::new(spec).map_err(|e| format!("{family_label}: {e}"))?;
        doc.result_sheets.push(rs);
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.sync_views();

        let mut driver = make_sync_driver(app, 1280.0, 900.0);
        open_edit_params_driver(&mut driver, &res_id)?;

        // Collect all tab widget IDs visible on the modal.
        let tab_ids: Vec<String> = driver
            .frame_meta()
            .entries
            .iter()
            .filter(|e| e.enabled && (e.role == "tab" || e.widget_id.starts_with("edit.tab.")))
            .map(|e| e.widget_id.clone())
            .collect();
        let tabs_to_visit: Vec<Option<String>> = if tab_ids.is_empty() { vec![None] } else { tab_ids.into_iter().map(Some).collect() };

        let mut visited_wids = BTreeSet::new();
        for tab_opt in tabs_to_visit {
            if let Some(ref tab_wid) = tab_opt
                && driver.frame_meta().find_by_widget_id(tab_wid).is_some_and(|e| e.enabled && e.clipped_rect.is_positive())
            {
                let _ = driver.click_widget_id(tab_wid);
            }

            // Snapshot visible enabled toggleable controls (checkboxes + unselected radios) on this tab.
            let candidate_wids: Vec<String> = driver
                .frame_meta()
                .entries
                .iter()
                .filter(|e| {
                    if !e.enabled || !e.clipped_rect.is_positive() || e.clipped_rect.height() < 6.0 {
                        return false;
                    }
                    if !e.widget_id.starts_with("edit.") || e.widget_id.starts_with("edit.tab.") {
                        return false;
                    }
                    if UI_ONLY_CONTROL_ALLOWLIST.contains(&e.widget_id.as_str()) {
                        return false;
                    }
                    match e.role.as_str() {
                        "checkbox" => true,
                        "radio" => e.value != Some(json!(true)),
                        _ => false,
                    }
                })
                .map(|e| e.widget_id.clone())
                .collect();

            for wid in candidate_wids {
                if !visited_wids.insert(wid.clone()) {
                    continue;
                }
                let before_ep = driver.state().app.canvas_dialogs.edit_params.clone();
                if driver.frame_meta().find_by_widget_id(&wid).is_none_or(|e| !e.enabled || !e.clipped_rect.is_positive()) {
                    continue;
                }
                if driver.click_widget_id(&wid).is_err() {
                    continue;
                }
                let after_ep = driver.state().app.canvas_dialogs.edit_params.clone();
                if after_ep == before_ep {
                    dead_controls.push(format!("{family_label}:{wid}"));
                } else {
                    total_toggled += 1;
                    families_with_toggles.insert(family_label);
                }
                // Restore baseline modal state so subsequent controls on the tab are tested independently.
                driver.state_mut().app.canvas_dialogs.edit_params = before_ep;
                sync_app_to_driver(&mut driver);
            }
        }
    }

    assert!(
        dead_controls.is_empty(),
        "found {} dead stats_modals controls that did not mutate AnalysisSpec draft: {dead_controls:?}",
        dead_controls.len()
    );
    assert!(total_toggled >= 40, "expected >=40 effective stats_modals controls toggled, got {total_toggled}");
    assert!(
        families_with_toggles.len() >= 15,
        "expected >=15 analysis families with effective controls in stats_modals, got {}",
        families_with_toggles.len()
    );
    Ok(())
}

#[test]
fn optional_study_fields_are_unobtrusive_editable_and_never_required() -> TestRes {
    use curvebook_doc::{ColumnTable, StudyIntent};

    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 5).map_err(|e| e.to_string())?;
    tbl.data_sets[0].title = String::from("Control");
    tbl.data_sets[1].title = String::from("Drug");
    for r in 0..5 {
        tbl.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        tbl.data_sets[1].cells[r][0] = Cell::number(14.0 + r as f64);
    }
    let mut doc = ProjectDocument::new("Study Fields Modal").map_err(|e| e.to_string())?;
    let ds_id = SheetId::new("ds-study");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Assay", TableArchetype::Column(tbl)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(ds_id);

    let mut session = Session::from_document(doc);
    session
        .execute("stats.run", json!({ "sheet_id": "res-study", "source_sheet_id": "ds-study", "kind": "unpaired_t" }))
        .map_err(|e| e.to_string())?;

    let mut app = UiApp::from_session(session);
    app.sync_views();
    let mut driver = make_sync_driver(app, 1280.0, 900.0);
    open_edit_params_driver(&mut driver, &SheetId::new("res-study"))?;

    // Blank study fields never block committing (SP10.4).
    assert!(driver.state().app.canvas_dialogs.edit_params.commit_intent().is_some());

    // Options tab keeps study context collapsed by default when all 3 fields are unset.
    driver.click_widget_id("edit.tab.options")?;
    assert!(driver.frame_meta().find_by_widget_id("edit.study.section").is_some());
    assert!(driver.frame_meta().find_by_widget_id("edit.study.experimental_unit").is_none());

    // Expand section and enter optional unit, estimand, and study intent.
    driver.click_widget_id("edit.study.section")?;
    assert!(driver.frame_meta().find_by_widget_id("edit.study.experimental_unit").is_some());
    driver.click_widget_id("edit.study.experimental_unit")?;
    driver.type_text("mouse")?;
    driver.click_widget_id("edit.study.target_estimand")?;
    driver.type_text("mean diff vs. control")?;
    driver.click_widget_id("edit.study.intent.prespecified")?;
    driver.run_settled();

    let draft = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft spec");
    assert_eq!(draft.experimental_unit.as_deref(), Some("mouse"));
    assert_eq!(draft.target_estimand.as_deref(), Some("mean diff vs. control"));
    assert_eq!(draft.study_intent, Some(StudyIntent::PreSpecified));

    let intent = driver.state().app.canvas_dialogs.edit_params.commit_intent().expect("commit intent");
    assert_eq!(intent.params["experimental_unit"], "mouse");
    assert_eq!(intent.params["target_estimand"], "mean diff vs. control");
    assert_eq!(intent.params["study_intent"], "PreSpecified");
    Ok(())
}

#[test]
fn roc_prespecified_cutpoint_input_updates_draft_in_dot_and_comma_locales() -> TestRes {
    use curvebook_doc::{ColumnTable, RocCiMethod};
    use curvebook_ui_egui::LocalePreset;

    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 5).map_err(|e| e.to_string())?;
    tbl.data_sets[0].title = String::from("Controls");
    tbl.data_sets[1].title = String::from("Cases");
    for r in 0..5 {
        tbl.data_sets[0].cells[r][0] = Cell::number(1.0 + r as f64);
        tbl.data_sets[1].cells[r][0] = Cell::number(4.0 + r as f64);
    }
    let mut doc = ProjectDocument::new("ROC Cutpoint Modal").map_err(|e| e.to_string())?;
    let ds_id = SheetId::new("ds-roc");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Assay", TableArchetype::Column(tbl)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(ds_id);

    let mut session = Session::from_document(doc);
    session.execute("stats.run", json!({ "sheet_id": "res-roc", "source_sheet_id": "ds-roc", "kind": "roc" })).map_err(|e| e.to_string())?;

    for (locale, text_in) in [("en", "4.5"), ("de", "4,5")] {
        let mut app = UiApp::from_session(session.clone());
        app.locale = String::from(locale);
        app.locale_preset = LocalePreset::for_locale(locale);
        app.sync_views();
        let mut driver = make_sync_driver(app, 1280.0, 900.0);
        open_edit_params_driver(&mut driver, &SheetId::new("res-roc"))?;
        assert!(
            driver.frame_meta().find_by_widget_id("edit.roc.prespecified_cutpoint").is_some(),
            "missing ROC pre-specified cutpoint input in locale {locale}"
        );
        driver.click_widget_id("edit.roc.prespecified_cutpoint")?;
        driver.type_text(text_in)?;
        driver.run_settled();
        let draft = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("ROC draft spec");
        assert_eq!(
            draft.kind,
            AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: Some(4.5), ..RocSpec::default() }),
            "locale {locale} failed to parse `{text_in}` into RocSpec.prespecified_cutpoint"
        );
    }
    Ok(())
}

/// R39.6 (`EW-A14`): Shared decimal ConfidenceLevelControl works identically in `en` (`dot_comma`)
/// and `de` (`comma_semicolon`) locales, preserves preset radio AccessKit roles, rejects invalid
/// input inline without clamping/mutating, and leaves untouched saved 99.9% specs intact.
#[test]
fn shared_confidence_level_control_round_trips_both_locales_and_rejects_invalid() -> TestRes {
    let mut session = Session::new();
    session
        .execute("table.importCsv", json!({ "sheet_id": "ds-ci", "archetype": "column", "csv": "Ctrl,Drug\n10,15\n11,16\n12,17\n13,18\n" }))
        .map_err(|e| e.to_string())?;
    session
        .execute("stats.run", json!({ "sheet_id": "res-ci", "source_sheet_id": "ds-ci", "kind": "unpaired_t", "confidence_percent": 99.9 }))
        .map_err(|e| e.to_string())?;

    for (locale, valid_in, expected_pct, invalid_in) in [("en", "99.99", 99.99, "100"), ("de", "99,99", 99.99, "0")] {
        let mut app = UiApp::from_session(session.clone());
        app.locale = String::from(locale);
        app.locale_preset = LocalePreset::for_locale(locale);
        app.sync_views();
        let mut driver = make_sync_driver(app, 1280.0, 900.0);
        open_edit_params_driver(&mut driver, &SheetId::new("res-ci"))?;
        driver.click_widget_id("edit.tab.options")?;
        driver.run_settled();

        // Untouched dialog keeps saved 99.9% intact.
        let saved_pct = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").confidence_level.percent();
        assert!((saved_pct - 99.9).abs() < 1e-12, "untouched dialog must preserve 99.9% in {locale}");
        assert_eq!(driver.frame_meta().find_by_widget_id("edit.conf.95").map(|n| n.role.as_str()), Some("radio"));
        assert_eq!(driver.frame_meta().find_by_widget_id("edit.conf.input").map(|n| n.role.as_str()), Some("textbox"));

        // Invalid input shows inline error and leaves draft unchanged (zero clamping).
        driver.click_widget_id("edit.conf.input")?;
        driver.press_key("a", KeyModifiers { ctrl: true, ..Default::default() })?;
        driver.type_text(invalid_in)?;
        driver.run_settled();
        assert!(driver.frame_meta().find_by_widget_id("edit.conf.error").is_some(), "missing inline error for `{invalid_in}` in {locale}");
        if let Some(ok_btn) = driver.frame_meta().find_by_widget_id("modal.ok") {
            assert!(!ok_btn.enabled, "OK must be blocked while confidence input is invalid in {locale}");
        }
        let after_invalid = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").confidence_level.percent();
        assert!((after_invalid - 99.9).abs() < 1e-12, "invalid `{invalid_in}` must not mutate saved level in {locale}");

        // Valid boundary limit clears error live, commits only on blur/Enter (never mid-keystroke), and re-enables OK.
        driver.click_widget_id("edit.conf.input")?;
        driver.press_key("a", KeyModifiers { ctrl: true, ..Default::default() })?;
        driver.type_text(valid_in)?;
        driver.run_settled();
        assert!(driver.frame_meta().find_by_widget_id("edit.conf.error").is_none(), "error must clear after valid `{valid_in}` in {locale}");
        let mid_keystroke = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").confidence_level.percent();
        assert!((mid_keystroke - 99.9).abs() < 1e-12, "typing `{valid_in}` must not commit before Enter or blur in {locale}");
        driver.press_key("Tab", KeyModifiers::default())?;
        driver.run_settled();
        let after_valid = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").confidence_level.percent();
        assert!((after_valid - expected_pct).abs() < 1e-12, "expected {expected_pct} for `{valid_in}` in {locale}, got {after_valid}");
    }
    Ok(())
}

#[test]
fn direction_and_reference_selectors_accesskit_round_trip_and_untouched_preservation() -> TestRes {
    use curvebook_doc::{ColumnTable, DifferenceDirection, StableGroupRef, SurvivalAnalysisSpec, SurvivalTable};

    let mut doc = ProjectDocument::new("Direction & Reference UI").map_err(|e| e.to_string())?;
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, 4).map_err(|e| e.to_string())?;
    col.data_sets[0].title = String::from("Vehicle");
    col.data_sets[1].title = String::from("Drug");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        col.data_sets[1].cells[r][0] = Cell::number(14.0 + r as f64);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("ds-tg"), "TwoGroup", TableArchetype::Column(col)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    let mut surv = SurvivalTable::new(2, 4).map_err(|e| e.to_string())?;
    surv.cohorts[0].title = String::from("Ctrl");
    surv.cohorts[1].title = String::from("Treated");
    for r in 0..4 {
        surv.times[r] = Cell::number((r + 1) as f64 * 2.0);
        surv.cohorts[0].cells[r][0] = Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 });
        surv.cohorts[1].cells[r][0] = Cell::number(if r == 3 { 1.0 } else { 0.0 });
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("ds-km"), "Survival", TableArchetype::Survival(surv)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(SheetId::new("ds-tg"));

    let mut session = Session::from_document(doc);
    session.execute("stats.run", json!({ "sheet_id": "res-tg", "source_sheet_id": "ds-tg", "kind": "welch_t" })).map_err(|e| e.to_string())?;
    session.execute("stats.run", json!({ "sheet_id": "res-km", "source_sheet_id": "ds-km", "kind": "kaplan_meier" })).map_err(|e| e.to_string())?;

    // 1. Two-group modal: verify AccessKit nodes, untouched OK leaves spec unchanged, flipping twice round-trips.
    let app = UiApp::from_session(session.clone());
    let mut driver = make_sync_driver(app, 1280.0, 900.0);
    open_edit_params_driver(&mut driver, &SheetId::new("res-tg"))?;
    let a_node = driver.frame_meta().find_by_widget_id("edit.direction.a_minus_b").expect("A - B button");
    let b_node = driver.frame_meta().find_by_widget_id("edit.direction.b_minus_a").expect("B - A button");
    assert_eq!(a_node.role, "radio");
    assert_eq!(b_node.role, "radio");
    let before = driver.state().app.document().result_sheet(&SheetId::new("res-tg")).unwrap().analysis.clone();
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    let after_untouched = driver.state().app.document().result_sheet(&SheetId::new("res-tg")).unwrap().analysis.clone();
    assert_eq!(before.kind, after_untouched.kind, "untouched OK must preserve difference_direction");

    open_edit_params_driver(&mut driver, &SheetId::new("res-tg"))?;
    driver.click_widget_id("edit.direction.b_minus_a")?;
    driver.run_settled();
    match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").kind {
        AnalysisKind::TwoGroupComparison(tg) => assert_eq!(tg.difference_direction, Some(DifferenceDirection::SecondMinusFirst)),
        other => panic!("unexpected draft kind: {other:?}"),
    }
    driver.click_widget_id("edit.direction.a_minus_b")?;
    driver.run_settled();
    match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").kind {
        AnalysisKind::TwoGroupComparison(tg) => assert_eq!(tg.difference_direction, Some(DifferenceDirection::FirstMinusSecond)),
        other => panic!("unexpected draft kind: {other:?}"),
    }

    // 2. Kaplan-Meier modal: reference cohort dropdown exposed with AccessKit combobox role and untouched OK preserves None.
    let app_km = UiApp::from_session(session);
    let mut km_driver = make_sync_driver(app_km, 1280.0, 900.0);
    open_edit_params_driver(&mut km_driver, &SheetId::new("res-km"))?;
    let km_ref_node = km_driver.frame_meta().find_by_widget_id("edit.km.reference_group").expect("KM reference cohort combobox");
    assert_eq!(km_ref_node.role, "combobox");
    assert_eq!(km_ref_node.label, "Reference Cohort");
    km_driver.click_widget_id("modal.ok")?;
    km_driver.run_settled();
    match &km_driver.state().app.document().result_sheet(&SheetId::new("res-km")).unwrap().analysis.kind {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { reference_group, .. }) => {
            assert_eq!(*reference_group, None::<StableGroupRef>);
        }
        other => panic!("unexpected KM kind: {other:?}"),
    }
    Ok(())
}

#[test]
fn mv_paired_subject_variable_selector_round_trips_and_toggles_cleanly() -> TestRes {
    use curvebook_doc::{Cell, MultipleVariablesTable, TwoGroupMethod, VariableColumn, VariableRole};

    let rows = [("S1", "Pre", 10.0), ("S1", "Post", 13.0), ("S2", "Pre", 20.0), ("S2", "Post", 24.0), ("S3", "Pre", 30.0), ("S3", "Post", 35.0)];
    let mut subj = VariableColumn::new("Subject", rows.len()).map_err(|e| e.to_string())?;
    subj.role = VariableRole::Label;
    let mut grp = VariableColumn::new("Group", rows.len()).map_err(|e| e.to_string())?;
    grp.role = VariableRole::Categorical;
    let mut resp = VariableColumn::new("Response", rows.len()).map_err(|e| e.to_string())?;
    resp.role = VariableRole::Continuous;
    for (i, &(s, g, y)) in rows.iter().enumerate() {
        subj.cells[i] = Cell::text(s);
        grp.cells[i] = Cell::text(g);
        resp.cells[i] = Cell::number(y);
    }
    let mut doc = ProjectDocument::new("MV Subject Pairing").map_err(|e| e.to_string())?;
    let mv = MultipleVariablesTable { variables: vec![subj, grp, resp], row_titles: Vec::new(), row_titles_expanded: false };
    doc.add_data_sheet(DataSheet::new(SheetId::new("mv-p"), "MV Paired", TableArchetype::MultipleVariables(mv)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    let mut session = Session::from_document(doc);
    session
        .execute(
            "stats.run",
            json!({
                "sheet_id": "res-mv-p",
                "source_sheet_id": "mv-p",
                "kind": "paired_t",
                "mv_group_column": 1,
                "mv_response_column": 2,
                "subject_variable": 0,
            }),
        )
        .map_err(|e| e.to_string())?;

    let app = UiApp::from_session(session);
    let mut driver = make_sync_driver(app, 1280.0, 900.0);
    open_edit_params_driver(&mut driver, &SheetId::new("res-mv-p"))?;
    let subj_btn = driver.frame_meta().find_by_widget_id("edit.two_group.subj.0").ok_or("missing Subj button")?;
    assert_eq!(subj_btn.role, "button");
    driver.click_widget_id("edit.two_group.subj.0")?;
    driver.run_settled();
    match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").kind {
        AnalysisKind::TwoGroupComparison(tg) => {
            assert_eq!(tg.method, TwoGroupMethod::PairedT);
            assert_eq!(tg.subject_variable, None);
        }
        other => panic!("unexpected draft kind: {other:?}"),
    }
    driver.click_widget_id("edit.two_group.subj.0")?;
    driver.run_settled();
    match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").kind {
        AnalysisKind::TwoGroupComparison(tg) => assert_eq!(tg.subject_variable, Some(0)),
        other => panic!("unexpected draft kind: {other:?}"),
    }
    // Switching to an unpaired method keeps `Subj` visible & disabled with a reason, clears
    // `subject_variable` on the draft, and remembers it when switching back to Paired Student t.
    driver.click_widget_id("edit.tg.welch_t")?;
    driver.run_settled();
    let subj_disabled = driver.frame_meta().find_by_widget_id("edit.two_group.subj.0").ok_or("Subj button must remain visible when unpaired")?;
    assert!(!subj_disabled.enabled, "Subj button must be disabled for unpaired methods");
    assert!(subj_disabled.disabled_reason.as_deref().is_some_and(|s| !s.trim().is_empty()), "disabled Subj button must expose disabled_reason");
    match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").kind {
        AnalysisKind::TwoGroupComparison(tg) => {
            assert_eq!(tg.method, TwoGroupMethod::WelchT);
            assert_eq!(tg.subject_variable, None);
        }
        other => panic!("unexpected draft kind: {other:?}"),
    }
    driver.click_widget_id("edit.tg.paired_t")?;
    driver.run_settled();
    match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().expect("draft").kind {
        AnalysisKind::TwoGroupComparison(tg) => {
            assert_eq!(tg.method, TwoGroupMethod::PairedT);
            assert_eq!(tg.subject_variable, Some(0));
        }
        other => panic!("unexpected draft kind: {other:?}"),
    }
    Ok(())
}

#[test]
fn scientific_baseline_reopened_paired_analysis_matches_ui_inspect_and_direction() -> TestRes {
    let csv = "Subject,Group,Response\nS3,Post,35\nS1,Pre,10\nS5,Pre,50\nS2,Post,25\nS4,Pre,40\nS1,Post,12\nS3,Pre,30\nS2,Pre,20\nS4,Post,46\n";
    let mut session = Session::new();
    session.execute("table.importCsv", json!({ "sheet_id": "mv-base", "archetype": "multiple_variables", "csv": csv })).map_err(|e| e.to_string())?;
    session
        .execute(
            "stats.run",
            json!({
                "sheet_id": "res-base",
                "source_sheet_id": "mv-base",
                "kind": "paired_t",
                "mv_group_column": 1,
                "mv_response_column": 2,
                "subject_variable": 0,
                "difference_direction": "second_minus_first"
            }),
        )
        .map_err(|e| e.to_string())?;
    session.execute("table.excludeCells", json!({ "sheet_id": "mv-base", "cells": [{ "row": 8, "col": 2 }] })).map_err(|e| e.to_string())?;

    let saved = session.execute("project.save", json!({ "return_bytes": true })).map_err(|e| e.to_string())?;
    let b64 = saved.payload.get("bytes_base64").and_then(|v| v.as_str()).ok_or("missing bytes_base64")?;
    let mut reopened = Session::new();
    reopened.execute("project.open", json!({ "bytes_base64": b64 })).map_err(|e| e.to_string())?;

    // Verify reopened result sheet retains exact counts and mean difference before opening UI.
    let rs = reopened.document().result_sheet(&SheetId::new("res-base")).ok_or("missing res-base")?;
    let tab = rs.tabs.first().ok_or("missing summary tab")?;
    let pairs = tab
        .row_labels
        .iter()
        .enumerate()
        .find(|(_, l)| l.contains("Number of pairs"))
        .and_then(|(r, _)| tab.rows.get(r))
        .and_then(|row| row.iter().find_map(curvebook_doc::ResultCell::as_f64))
        .ok_or("missing Number of pairs")?;
    let mean_diff = tab
        .row_labels
        .iter()
        .enumerate()
        .find(|(_, l)| l.contains("Mean of differences"))
        .and_then(|(r, _)| tab.rows.get(r))
        .and_then(|row| row.iter().find_map(curvebook_doc::ResultCell::as_f64))
        .ok_or("missing Mean of differences")?;
    assert!((pairs - 3.0).abs() < 1e-12);
    assert!((mean_diff.abs() - 4.0).abs() < 1e-12);

    let app = UiApp::from_session(reopened);
    let mut driver = make_sync_driver(app, 1280.0, 900.0);
    open_edit_params_driver(&mut driver, &SheetId::new("res-base"))?;
    let inspect = driver.frame_meta();
    let subj_btn = inspect.find_by_widget_id("edit.two_group.subj.0").ok_or("missing edit.two_group.subj.0 in ui_inspect")?;
    assert_eq!(subj_btn.role, "button");
    assert!(subj_btn.enabled, "subject pairing button must be enabled for paired MV comparison");
    assert!(!subj_btn.label.trim().is_empty(), "subject pairing button must have an accessible label");
    match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("missing draft")?.kind {
        AnalysisKind::TwoGroupComparison(tg) => {
            assert_eq!(tg.subject_variable, Some(0));
            assert_eq!(tg.difference_direction, Some(curvebook_doc::DifferenceDirection::SecondMinusFirst));
        }
        other => return Err(format!("unexpected draft kind: {other:?}")),
    }
    Ok(())
}
