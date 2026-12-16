use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, CiBound, ConstantValue, DataSheet, GraphSheet, InfoConstant, InfoSheet,
    JournalWidthPreset, LayoutSheet, LayoutSpec, NonlinearFitSpec, OneWayAnovaSpec, PValueFormat, ProjectDocument, RemediationKind, ResultCell,
    ResultSheet, ResultStatus, TableArchetype, TwoGroupSpec, XyTable,
};

use super::analyze_dialog::collect_variable_candidates;
use super::{
    ActiveDialog, AssumptionDiagnosticBanner, CanvasDialogState, CommandPaletteState, ConstantHookPickerState, HookTargetKind, ResultSheetViewState,
};
use crate::theme::{UiThemeSpec, wcag_contrast_ratio};

#[test]
fn command_palette_includes_both_engine_and_ui_commands() {
    let mut palette = CommandPaletteState { query: String::from("nav"), ..Default::default() };
    let hits = palette.matches();
    assert!(hits.iter().any(|h| h.id == "ui.navigator.toggle"));

    palette.query = String::from("exportPng");
    let hits = palette.matches();
    assert_eq!(hits.first().map(|h| h.id), Some("graph.exportPng"));
}

#[test]
fn result_cell_formatting_handles_open_ci_bounds_and_pvalues() {
    let ci = ResultSheetViewState::format_result_cell(
        &ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.5), upper: CiBound::Open },
        PValueFormat::FourDecimal,
    );
    assert!(ci.contains("unbounded"));
    let p = ResultSheetViewState::format_result_cell(
        &ResultCell::PValue { raw: 0.0021, formatted: String::from("0.0021"), stars: String::from("**") },
        PValueFormat::Apa,
    );
    assert!(p.contains(".002"));
    assert!(p.contains("**"));
}

#[test]
fn duplicate_prompt_and_checklist_counts_work() {
    let mut doc = ProjectDocument::default();
    let xy = XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 4).expect("xy");
    let ds = DataSheet::new("d1", "Assay", TableArchetype::Xy(xy)).expect("ds");
    doc.add_data_sheet(ds).expect("add data");

    let spec = AnalysisSpec::new("r1", "d1", AnalysisKind::LinearRegression(Default::default())).expect("spec");
    let mut res = ResultSheet::new(spec).expect("result");
    res.status = ResultStatus::UpToDate;
    res.checklist.push(ChecklistItem {
        assumption: String::from("Normality"),
        status: ChecklistStatus::Warn,
        diagnostic_metric: Some(String::from("p=0.04")),
        explanation: String::from("Mild skew"),
        remediation: None,
    });
    assert_eq!(ResultSheetViewState::checklist_summary_counts(&res), (0, 1, 0, 0));
    doc.add_result_sheet(res).expect("add result");

    let mut dialogs = CanvasDialogState::default();
    assert!(dialogs.open_analyze_dialog(&doc, &"d1".into()));
    dialogs.analyze.selected_entry_id = Some(String::from("fit.linear"));
    assert!(dialogs.submit_analyze_or_prompt(&doc).is_none());
    assert!(matches!(dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }));
}

#[test]
fn theme_specs_meet_wcag_aa_across_all_themes() {
    for theme in [UiThemeSpec::light(), UiThemeSpec::dark(), UiThemeSpec::high_contrast()] {
        assert!(wcag_contrast_ratio(theme.border, theme.panel_bg) >= 3.0, "border vs panel_bg failed for {:?}", theme.mode);
        assert!(wcag_contrast_ratio(theme.border, theme.surface) >= 3.0, "border vs surface failed for {:?}", theme.mode);
        assert!(wcag_contrast_ratio(theme.text_primary, theme.surface) >= 4.5, "text_primary vs surface failed for {:?}", theme.mode);
    }
}

#[test]
fn constant_hook_picker_emits_engine_compatible_commands_by_target() {
    let mut doc = ProjectDocument::default();
    let xy = XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 4).expect("xy");
    let ds = DataSheet::new("d1", "Assay", TableArchetype::Xy(xy)).expect("ds");
    doc.add_data_sheet(ds).expect("add data");
    let mut info = InfoSheet::new_preseeded("info-1", "Protocol").expect("info");
    info.constants.push(InfoConstant::new("Baseline_EC50", ConstantValue::Number(12.5), Some(String::from("nM"))).expect("const"));
    doc.add_info_sheet(info).expect("add info");

    let fit_spec = AnalysisSpec::new("r1", "d1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))
        .expect("fit spec");
    doc.add_result_sheet(ResultSheet::new(fit_spec).expect("fit res")).expect("add fit");
    let gs = GraphSheet::new_uninitialized_for_data("g1", doc.data_sheet(&"d1".into()).expect("d1")).expect("gs");
    doc.add_graph_sheet(gs).expect("add gs");
    let layout = LayoutSheet::new("l1", "Fig 1", LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm)).expect("layout");
    doc.add_layout_sheet(layout).expect("add layout");

    let mut picker = ConstantHookPickerState::default();
    picker.open_for_document("r1".into(), Some(String::from("Bottom")), &doc);
    assert_eq!(picker.target_kind, HookTargetKind::AnalysisParameter);
    let res_intent = picker.commit_intent().expect("res hook");
    assert_eq!(res_intent.command_id, "analysis.updateParams");
    assert_eq!(res_intent.params["sheet_id"], "r1");
    assert!(res_intent.params["parameter_rules"].is_array());

    picker.open_for_document("g1".into(), None, &doc);
    assert_eq!(picker.target_kind, HookTargetKind::GraphTextBox);
    let graph_intent = picker.commit_intent().expect("graph hook");
    assert_eq!(graph_intent.command_id, "graph.addAnnotation");
    assert_eq!(graph_intent.params["sheet_id"], "g1");

    picker.open_for_document("l1".into(), None, &doc);
    assert_eq!(picker.target_kind, HookTargetKind::LayoutTextCallout);
    let layout_intent = picker.commit_intent().expect("layout hook");
    assert_eq!(layout_intent.command_id, "layout.addPanel");
    assert_eq!(layout_intent.params["sheet_id"], "l1");
}

#[test]
fn assumption_banner_is_diagnostics_only_without_remediation_or_prescriptions() {
    let tg_spec = AnalysisSpec::new("res-t", "d1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("spec");
    let mut res = ResultSheet::new(tg_spec).expect("result");
    res.status = ResultStatus::UpToDate;
    res.tabs.push(curvebook_doc::ResultTab {
        id: String::from("diagnostics"),
        title: String::from("Diagnostics"),
        kind: curvebook_doc::ResultTabKind::Diagnostics,
        column_headers: vec![String::from("Check")],
        row_labels: Vec::new(),
        rows: Vec::new(),
        footnotes: Vec::new(),
    });
    res.checklist = vec![
        ChecklistItem {
            assumption: String::from("Variance homogeneity"),
            status: ChecklistStatus::Violated,
            diagnostic_metric: Some(String::from("F = 8.42, p = 0.008")),
            explanation: String::from("Sample variances differ materially across groups."),
            remediation: Some(RemediationKind::WelchT),
        },
        ChecklistItem {
            assumption: String::from("Normality"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(String::from("p = 0.03")),
            explanation: String::from("Moderate right skew observed."),
            remediation: Some(RemediationKind::MannWhitneyU),
        },
    ];
    let banner = AssumptionDiagnosticBanner::from_result(&res).expect("banner from Violated check");
    assert_eq!(banner.severity, ChecklistStatus::Violated);
    assert_eq!(banner.diagnostic_metric.as_deref(), Some("F = 8.42, p = 0.008"));
    assert!(banner.limitation_note.contains("Sample variances differ"));
    assert_eq!(banner.detail_tab_ids, vec![String::from("diagnostics")]);

    // Prescriptive phrases inside raw item explanations are neutralized (QOL-7).
    res.checklist = vec![ChecklistItem {
        assumption: String::from("Normality"),
        status: ChecklistStatus::Warn,
        diagnostic_metric: Some(String::from("W = 0.81, p = 0.02")),
        explanation: String::from("Switch to Mann-Whitney U or transform data or exclude outlier."),
        remediation: Some(RemediationKind::MannWhitneyU),
    }];
    let neutralized = AssumptionDiagnosticBanner::from_result(&res).expect("neutralized banner");
    assert!(!neutralized.limitation_note.to_ascii_lowercase().contains("mann-whitney"));
    assert!(!neutralized.limitation_note.to_ascii_lowercase().contains("exclude outlier"));

    // Inconclusive / small-N `ChecklistStatus::Info` items also surface diagnostics-only banners,
    // whereas routine `Pass` items yield `None`.
    let anova_spec = AnalysisSpec::new("res-a", "d1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("anova spec");
    let mut anova_res = ResultSheet::new(anova_spec).expect("anova res");
    anova_res.checklist = vec![ChecklistItem {
        assumption: String::from("Normality test power"),
        status: ChecklistStatus::Pass,
        diagnostic_metric: Some(String::from("p = 0.42")),
        explanation: String::from("Passed Shapiro-Wilk."),
        remediation: None,
    }];
    assert!(AssumptionDiagnosticBanner::from_result(&anova_res).is_none());

    anova_res.checklist = vec![ChecklistItem {
        assumption: String::from("Normality check"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(String::from("n = 4")),
        explanation: String::from("Sample size is too small (n < 5) for reliable normality testing."),
        remediation: None,
    }];
    let info_banner = AssumptionDiagnosticBanner::from_result(&anova_res).expect("small-N Info banner");
    assert_eq!(info_banner.severity, ChecklistStatus::Info);
    assert!(info_banner.limitation_note.contains("too small"));
}

#[test]
fn command_palette_surfaces_summary_beginner_and_session_enabled() {
    let palette = CommandPaletteState { query: String::from("analyze.run"), ..CommandPaletteState::default() };
    let session = super::Session::new();
    let rows = palette.preview_rows(Some(&session), 5);
    assert!(rows.len() >= 3);
    let hits = palette.matches_for_session(&session);
    let top = hits.first().expect("expected analyze.run match");
    assert_eq!(top.id, "analyze.run");
    assert!(!top.summary.is_empty());
    assert!(!top.beginner.is_empty());
    assert!(top.format_palette_row().contains(top.summary));
    assert!(top.format_palette_row().contains(top.beginner));
    assert!(rows.iter().any(|row| row.contains(top.summary)));
    assert!(rows.iter().any(|row| row.contains(top.beginner)));

    let axes_disabled = {
        let axes_palette = CommandPaletteState { query: String::from("graph.setAxes"), ..CommandPaletteState::default() };
        axes_palette.matches_for_session(&session)
    };
    assert!(!axes_disabled.first().expect("graph.setAxes entry").enabled);
    assert!(axes_disabled.first().expect("graph.setAxes entry").format_palette_row().contains("[disabled]"));
}

#[test]
fn w6_pcr_catalog_r10_leakage_and_mv_response_default() -> Result<(), String> {
    use super::{ANALYSIS_CATALOG, AnalyzeDialogState, default_analysis_kind_for_id};
    use curvebook_doc::{MultivariateSpec, VariableRole};

    let pcr = ANALYSIS_CATALOG.iter().find(|c| c.id == "stats.pcr").ok_or("missing stats.pcr in ANALYSIS_CATALOG")?;
    assert!(pcr.label.contains("Principal Component Regression"));
    assert!(matches!(default_analysis_kind_for_id("stats.pcr"), Some(AnalysisKind::Multivariate(MultivariateSpec::Pca { .. }))));

    let mut mv = curvebook_doc::MultipleVariablesTable::new(5, 4).map_err(|e| e.to_string())?;
    mv.variables[0].role = VariableRole::Label;
    mv.variables[1].role = VariableRole::Categorical;
    mv.variables[2].role = VariableRole::Continuous;
    mv.variables[3].role = VariableRole::Continuous;
    mv.variables[4].role = VariableRole::Categorical;
    for r in 0..4 {
        mv.variables[2].cells[r] = curvebook_doc::Cell::number((r + 1) as f64);
        mv.variables[3].cells[r] = curvebook_doc::Cell::number((r + 1) as f64 * 2.0);
    }
    let ds = DataSheet::new("mv-pcr", "MV Cohort", TableArchetype::MultipleVariables(mv)).map_err(|e| e.to_string())?;
    let cands = collect_variable_candidates(&ds);
    assert_eq!(cands.iter().find(|c| c.is_response).map(|c| c.col_index), Some(3));

    let mut an = AnalyzeDialogState::default();
    an.open_for_data_sheet(&ds);
    an.select_catalog_entry("stats.pcr");
    assert!(an.selected_data_sets.is_empty());
    an.toggle_pca_predictor(2);
    assert!(an.select_pcr_outcome(2).is_err());
    an.select_pcr_outcome(3)?;
    assert_eq!(an.mv_corr.pcr_outcome_column, Some(3));
    Ok(())
}

#[test]
fn w6_heatmap_commit_intents_and_grouped_superimposed() -> Result<(), String> {
    use super::{ChangeGraphTypeState, EditAnalysisParametersState, GRAPH_TYPE_OPTIONS};
    use curvebook_doc::{DiagnosticPlotKind, GraphKind, GraphSpec, GroupedArrangement, GroupedTable, MultivariateSpec, SheetId};
    use serde_json::json;

    assert!(GRAPH_TYPE_OPTIONS.iter().any(|o| o.id == "grouped.superimposed"));
    let mut cgt = ChangeGraphTypeState { selected_option_id: String::from("grouped.superimposed"), ..ChangeGraphTypeState::default() };
    cgt.graph_sheet_id = Some(SheetId::from("g-1"));
    let grp = GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(2), 2, 3).map_err(|e| e.to_string())?;
    let ds_g = DataSheet::new("ds-g", "Grouped", TableArchetype::Grouped(grp)).map_err(|e| e.to_string())?;
    let mut spec = GraphSpec::default_for_data_sheet(&ds_g);
    assert!(cgt.apply_to_spec(&mut spec));
    assert_eq!(spec.grouped_arrangement, GroupedArrangement::Superimposed);

    let mut ep = EditAnalysisParametersState::default();
    let analysis =
        AnalysisSpec::new("res-corr", "mv-1", AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }))
            .map_err(|e| e.to_string())?;
    ep.result_sheet_id = Some(SheetId::from("res-corr"));
    ep.draft = Some(analysis);
    ep.mv_corr.correlation_all_pairs = true;
    ep.mv_corr.correlation_heatmap = true;

    let primary = ep.commit_intent().ok_or("missing commit_intent")?;
    assert_eq!(primary.params["correlation_all_pairs"], json!(true));
    assert_eq!(primary.params["correlation_heatmap"], json!(true));

    let intents = ep.commit_intents(None);
    assert_eq!(intents.len(), 2);
    assert_eq!(intents[1].command_id, "graph.create");
    assert_eq!(intents[1].params["kind"], json!(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap)));
    Ok(())
}

mod aud09_remediation_tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, GraphSheet, InfoConstant, InfoSheet,
        JournalWidthPreset, LayoutSheet, LayoutSpec, ProjectDocument, ResultCell, ResultSheet, SheetId, SubcolumnMode, TableArchetype,
        TwoGroupMethod, TwoGroupSpec, XyTable,
    };
    use serde_json::json;

    use crate::dialogs_canvas::analysis_catalog::default_analysis_kind_for_id;
    use crate::dialogs_canvas::edit_params::sync_fit_parameter_inputs;
    use crate::dialogs_canvas::{
        ActiveDialog, AnalyzeDialogState, BubblePlotInspectorState, CanvasDialogState, ChangeDataAnalyzedState, ChangeGraphTypeState,
        CommandPaletteState, ConstantHookPickerState, CsvExportOptionsState, EditAnalysisParametersState, ExcludeWithReasonDialogState,
        FormatSelectedPointsState, PageLayoutComposerState, PairwiseComparisonsState, copy_result_table_to_clipboard,
    };

    fn mv_3x3() -> DataSheet {
        let mut mv = curvebook_doc::MultipleVariablesTable::new(3, 3).unwrap();
        for r in 0..3 {
            mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
            mv.variables[1].cells[r] = Cell::number((r + 2) as f64);
            mv.variables[2].cells[r] = Cell::number((r + 10) as f64);
        }
        DataSheet::new(SheetId::new("mv-glm"), "MV", TableArchetype::MultipleVariables(mv)).unwrap()
    }

    fn mk_rs(id: &str, src: &str, kind: AnalysisKind) -> ResultSheet {
        ResultSheet::new(AnalysisSpec::new(id, src, kind).unwrap()).unwrap()
    }

    #[test]
    fn aud09_analyze_dialog_and_ext01_fixes() {
        let col_ds = DataSheet::new(
            SheetId::new("col-1"),
            "Col",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap()),
        )
        .unwrap();
        let mut az = AnalyzeDialogState::default();
        az.open_for_data_sheet(&col_ds);
        az.selected_entry_id = Some(String::from("stats.two_group"));
        assert!(matches!(az.build_analysis_kind(), Some(AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, .. }))));

        // AUD-09-11: GLM honors `is_response` column (last numeric column).
        let mv_ds = mv_3x3();
        az.open_for_data_sheet(&mv_ds);
        az.selected_entry_id = Some(String::from("stats.glm"));
        assert!(
            matches!(az.build_analysis_kind(), Some(AnalysisKind::GeneralizedLinearModel(glm)) if glm.response_column == 2 && glm.predictor_columns == vec![0, 1] && az.explicit_response_column.is_none())
        );

        // AUD-09-30: invalid entry never fabricates `analyze.run` or closes dialog.
        let doc = ProjectDocument::new("Analyze").unwrap();
        let mut cd = CanvasDialogState { active_dialog: ActiveDialog::AnalyzeSheet { source_sheet_id: SheetId::new("col-1") }, ..Default::default() };
        (cd.analyze.source_sheet_id, cd.analyze.selected_entry_id) = (Some(SheetId::new("col-1")), Some(String::from("nonexistent.entry")));
        assert!(
            cd.analyze.try_build_run_intent(&doc) == Err(Vec::new())
                && cd.submit_analyze_or_prompt(&doc).is_none()
                && matches!(cd.active_dialog, ActiveDialog::AnalyzeSheet { .. })
        );

        // AUD-09-33: Duplicate detection distinguishes inner variants of Transform/Multivariate/Survival/Outlier.
        let mut dup_doc = ProjectDocument::new("Dup").unwrap();
        dup_doc.data_sheets.push(mv_ds.clone());
        for (id, kind) in [
            ("res-pca", default_analysis_kind_for_id("stats.pca").unwrap()),
            ("res-math", default_analysis_kind_for_id("transform.math").unwrap()),
            ("res-km", default_analysis_kind_for_id("stats.survival_km").unwrap()),
            ("res-rout", AnalysisKind::OutlierDetection(curvebook_doc::OutlierSpec::Rout { fdr_q_percent: 1.0 })),
        ] {
            dup_doc.result_sheets.push(mk_rs(id, "mv-glm", kind));
        }
        az.open_for_data_sheet(&mv_ds);
        for (entry, outlier, expected) in [
            ("stats.corr_matrix", "", None),
            ("stats.pca", "", Some("res-pca")),
            ("transform.normalize", "", None),
            ("stats.survival_cox", "", None),
            ("stats.outliers", "grubbs", None),
            ("stats.outliers", "rout", Some("res-rout")),
        ] {
            az.selected_entry_id = Some(entry.to_owned());
            if !outlier.is_empty() {
                az.outlier_method = outlier.to_owned();
            }
            let exp: Vec<SheetId> = expected.into_iter().map(SheetId::new).collect();
            assert_eq!(az.matching_existing_analyses(&dup_doc), exp, "{entry}/{outlier}");
        }

        // EXT-01: Dose-response auto-selects non-log for raw positive concentrations and resets across sheets.
        for (id, xs, expected_eq) in [
            ("xy-raw", [1e-9, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4], "agonist_vs_response_4pl"),
            ("xy-log", [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0], "log_agonist_vs_response_4pl"),
        ] {
            let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
            for (r, x) in xs.into_iter().enumerate() {
                xy.x_cells[r][0] = Cell::number(x);
            }
            az.open_for_data_sheet(&DataSheet::new(SheetId::new(id), id, TableArchetype::Xy(xy)).unwrap());
            az.selected_entry_id = Some(String::from("fit.nonlinear"));
            assert_eq!(az.equation_id, expected_eq);
            assert!(matches!(az.build_analysis_kind(), Some(AnalysisKind::NonlinearRegression(nl)) if nl.equation_id == expected_eq));
        }
    }

    #[test]
    fn aud09_12_graph_ranks_and_backed_diag_toggles() {
        let mut doc = ProjectDocument::new("Ranks").unwrap();
        doc.data_sheets.push(
            DataSheet::new(
                SheetId::new("col-mw"),
                "MW",
                TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap()),
            )
            .unwrap(),
        );
        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&mk_rs(
            "res-mw",
            "col-mw",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }),
        ));
        ep.graph_ranks = true;
        let intents = ep.commit_intents(Some(&doc));
        assert!(intents.iter().any(|i| i.command_id == "graph.create" && i.params["sheet_id"] == json!("col-mw_ranks")));
        assert!(intents.iter().any(|i| i.command_id == "graph.setKind" && i.params["sheet_id"] == json!("col-mw_ranks")));

        let mut nl = curvebook_doc::NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        (nl.normality_of_residuals, nl.emit_residuals_tab, nl.homoscedasticity_test) = (false, true, false);
        ep.open_for_result(&mk_rs("res-nl", "col-mw", AnalysisKind::NonlinearRegression(Box::new(nl))));
        assert!(!ep.diag_qq_plot);
        (ep.diag_qq_plot, ep.diag_residuals_plot, ep.diag_homoscedasticity) = (true, false, true);
        let p = &ep.commit_intent().unwrap().params["kind"]["NonlinearRegression"];
        assert_eq!(
            (&p["normality_of_residuals"], &p["emit_residuals_tab"], &p["homoscedasticity_test"]),
            (&json!(true), &json!(false), &json!(true))
        );

        // AUD-09-12: Unsupported contingency CI methods refuse silent commit across all 4 slots.
        ep.open_for_result(&mk_rs("res-ct", "col-mw", AnalysisKind::Contingency(curvebook_doc::ContingencySpec::default())));
        assert!(ep.unsupported_contingency_ci_error().is_none() && ep.commit_intent().is_some());
        for (slot, bad, ok) in
            [(0usize, "Woolf", "Baptista-Pike"), (1, "Katz", "Koopman"), (2, "Wald", "Newcombe-Wilson"), (3, "Clopper-Pearson", "Wilson-Brown")]
        {
            let set_slot = |s: &mut EditAnalysisParametersState, v: &str| match slot {
                0 => s.contingency_or_ci_method = v.to_owned(),
                1 => s.contingency_rr_ci_method = v.to_owned(),
                2 => s.contingency_arr_ci_method = v.to_owned(),
                _ => s.contingency_diag_ci_method = v.to_owned(),
            };
            set_slot(&mut ep, bad);
            assert!(ep.unsupported_contingency_ci_error().is_some() && ep.commit_intent().is_none() && ep.commit_intents(None).is_empty());
            set_slot(&mut ep, ok);
            assert!(ep.unsupported_contingency_ci_error().is_none() && ep.commit_intent().is_some());
        }
    }

    #[test]
    fn aud09_13_25_37_49_results_and_hooks_fixes() {
        // AUD-09-13: analyzable_data-only ResultSheet exports >200 rows, X column, and all replicate subcolumns.
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 205).unwrap();
        (xy.x_title, xy.data_sets[0].title) = (String::from("Conc"), String::from("Resp"));
        for r in 0..205 {
            xy.x_cells[r][0] = Cell::number((r + 1) as f64);
            xy.data_sets[0].cells[r][0] = Cell::number((r * 2) as f64);
            xy.data_sets[0].cells[r][1] = Cell::number((r * 2 + 1) as f64);
        }
        let mut rs = mk_rs("res-tx", "xy-derived", default_analysis_kind_for_id("transform.math").unwrap());
        rs.analyzable_data = Some(DataSheet::new(SheetId::new("xy-derived"), "Derived", TableArchetype::Xy(xy)).unwrap());
        let mut doc = ProjectDocument::new("Copy").unwrap();
        doc.result_sheets.push(rs);
        let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let tsv = copy_result_table_to_clipboard(&mut app, "res-tx", true).command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
        let lines: Vec<&str> = tsv.lines().collect();
        assert!(
            lines.len() == 206
                && lines[0].contains("Conc")
                && lines[0].contains("Resp:1")
                && lines[0].contains("Resp:2")
                && lines[205].contains("409")
        );

        // AUD-09-25 + AUD-09-49(3): tab/sheet switch clears stale selection & last_methods_report.
        let mut rs_multi = mk_rs("res-multi", "xy-derived", default_analysis_kind_for_id("stats.descriptive").unwrap());
        rs_multi.tabs = [("t0", curvebook_doc::ResultTabKind::MainSummary, "TAB_ZERO"), ("t1", curvebook_doc::ResultTabKind::Diagnostics, "TAB_ONE")]
            .into_iter()
            .map(|(id, kind, txt)| curvebook_doc::ResultTab {
                id: id.to_owned(),
                title: id.to_owned(),
                kind,
                column_headers: vec![String::from("Val")],
                row_labels: vec![String::from("R1")],
                rows: vec![vec![ResultCell::Text(txt.to_owned())]],
                footnotes: Vec::new(),
            })
            .collect();
        let mut doc2 = ProjectDocument::new("Tab").unwrap();
        doc2.result_sheets.push(rs_multi.clone());
        let mut app2 = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc2));
        app2.canvas_dialogs.result_view.sync_with_result(&rs_multi);
        (
            app2.canvas_dialogs.result_view.last_methods_report,
            app2.canvas_dialogs.result_view.bound_sheet_id,
            app2.canvas_dialogs.result_view.bound_tab_idx,
            app2.canvas_dialogs.result_view.selected_anchor,
        ) = (Some(String::from("stale")), Some(String::from("res-multi")), Some(0), Some((0, 0)));
        app2.canvas_dialogs.result_view.select_tab(1, 2);
        assert!(app2.canvas_dialogs.result_view.bound_tab_idx.is_none() && app2.canvas_dialogs.result_view.selected_anchor.is_none());
        assert!(
            copy_result_table_to_clipboard(&mut app2, "res-multi", false).command_result.unwrap()["copied_text"]
                .as_str()
                .unwrap()
                .contains("TAB_ONE")
        );
        app2.canvas_dialogs.result_view.sync_with_result(&mk_rs(
            "res-other",
            "xy-derived",
            default_analysis_kind_for_id("stats.descriptive").unwrap(),
        ));
        assert_eq!(app2.canvas_dialogs.result_view.last_methods_report, None);

        // AUD-09-37: ConstantHookPicker accepts Normalize zero_anchor, rejects LinearRegression.
        let mut hdoc = ProjectDocument::new("Hooks").unwrap();
        let mut info = InfoSheet::new_preseeded(SheetId::new("info-1"), "Info").unwrap();
        info.constants.push(InfoConstant::new("Ctrl", ConstantValue::Number(50.0), None).unwrap());
        hdoc.info_sheets.push(info);
        hdoc.result_sheets.push(mk_rs("r-lr", "xy-derived", AnalysisKind::LinearRegression(Default::default())));
        hdoc.result_sheets.push(mk_rs("r-norm", "xy-derived", default_analysis_kind_for_id("transform.normalize").unwrap()));
        let mut picker = ConstantHookPickerState::default();
        picker.open_for_document(SheetId::new("r-lr"), Some(String::from("Slope")), &hdoc);
        assert!(picker.commit_intent().is_none());
        picker.open_for_document(SheetId::new("r-norm"), Some(String::from("zero_anchor")), &hdoc);
        assert!(picker.commit_intent().expect("Normalize hook").params.get("zero_anchor").is_some());

        // AUD-09-49(2) & (4): ChangeDataAnalyzed target switch & linear plot range start == end rejection.
        let mut rdoc = ProjectDocument::new("Retarget").unwrap();
        for (id, cols) in [("c1", 4), ("c2", 2)] {
            rdoc.data_sheets.push(
                DataSheet::new(
                    SheetId::new(id),
                    id,
                    TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols, 3).unwrap()),
                )
                .unwrap(),
            );
        }
        let mut aspec = AnalysisSpec::new("r1", "c1", default_analysis_kind_for_id("stats.descriptive").unwrap()).unwrap();
        aspec.selected_data_sets = vec![0, 1, 2, 3];
        let mut cda = ChangeDataAnalyzedState::default();
        cda.open_for_result(&ResultSheet::new(aspec).unwrap(), &rdoc);
        assert_eq!(cda.selected_data_sets, vec![0, 1]);
        cda.select_target(&SheetId::new("c1")).unwrap();
        assert!(cda.selected_data_sets.is_empty());

        let mut lr_app = crate::UiApp::new();
        lr_app.canvas_dialogs.edit_params.open_for_result(&mk_rs("r-lr", "c1", AnalysisKind::LinearRegression(Default::default())));
        for k in ["fit.lr.range.input.plot_min", "fit.lr.range.input.plot_max"] {
            lr_app.interaction.text_field_buffers.insert(k.to_owned(), crate::interaction::TextFieldEditState::new("5", false));
        }
        assert!(sync_fit_parameter_inputs(&mut lr_app).is_err());
    }

    #[test]
    fn aud09_14_15_16_29_32_34_38_47_and_aud13_07_graph_layout_fixes() {
        let ds = DataSheet::new(
            SheetId::new("col-fg"),
            "Col",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap()),
        )
        .unwrap();
        let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fg"), &ds).unwrap();

        let mut layout = LayoutSheet::new(SheetId::new("lay-1"), "Custom", LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm)).unwrap();
        (layout.spec.width, layout.spec.height, layout.spec.unit, layout.spec.background_fill) =
            (123.0, 97.0, curvebook_doc::PhysicalUnit::Millimeters, None);
        let mut plc = PageLayoutComposerState::default();
        plc.sync_from_layout(&layout);
        let m = plc.to_layout_spec();
        assert!((m.width - 123.0).abs() < 1e-9 && (m.height - 97.0).abs() < 1e-9 && m.background_fill.is_none());
        plc.apply_preset(JournalWidthPreset::DoubleColumn174Mm);
        let sw = plc.to_layout_spec();
        assert!((sw.width - 174.0).abs() < 1e-9 && sw.background_fill.is_none());

        let mut csv = CsvExportOptionsState::default();
        csv.reset_for_locale(',');
        assert_eq!((csv.delimiter, csv.decimal_separator), (';', ','));

        let mut fsp =
            FormatSelectedPointsState { color: Some(String::from("#ff0000")), size_pt: Some(12.0), show_row_labels: true, ..Default::default() };
        fsp.open_for_graph(SheetId::new("g-2"), vec![(0, 1)]);
        assert!(fsp.color.is_none() && fsp.size_pt.is_none() && !fsp.show_row_labels);

        let mut excl = ExcludeWithReasonDialogState {
            reason_tag: String::from("Bubble"),
            note: String::from("old"),
            timestamp_utc: Some(String::from("2026-01-01T00:00:00Z")),
            ..Default::default()
        };
        excl.open_for_coords(SheetId::new("d-2"), vec![]);
        assert!(excl.reason_tag == "Outlier" && excl.note.is_empty() && excl.timestamp_utc.is_none());

        let mut doc = ProjectDocument::new("Overlays").unwrap();
        let mut pw =
            PairwiseComparisonsState { bracket_style: curvebook_doc::BracketStyle::CurlyBrace, hide_non_significant: true, ..Default::default() };
        pw.sync_from_graph(&gs, &doc);
        assert!(pw.bracket_style == curvebook_doc::BracketStyle::Square && !pw.hide_non_significant);

        let mut rs_derived = mk_rs("res-mv", "missing-src", default_analysis_kind_for_id("transform.math").unwrap());
        rs_derived.analyzable_data = Some(
            DataSheet::new(
                SheetId::new("res-mv-data"),
                "Derived",
                TableArchetype::MultipleVariables(curvebook_doc::MultipleVariablesTable::new(3, 2).unwrap()),
            )
            .unwrap(),
        );
        doc.result_sheets.push(rs_derived);
        let mut g_mv = gs;
        (g_mv.spec.primary_source_sheet_id, g_mv.spec.multivariate) = (SheetId::new("res-mv"), None);
        let mut bp = BubblePlotInspectorState { x_column: 2, show_convex_hulls: true, ..Default::default() };
        bp.sync_from_graph(&g_mv, &doc);
        assert!(bp.available_columns.len() == 3 && bp.x_column == 0 && !bp.show_convex_hulls);

        let mut cdoc = ProjectDocument::new("Palette").unwrap();
        cdoc.data_sheets.push(ds.clone());
        cdoc.graph_sheets.push(GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &ds).unwrap());
        cdoc.layout_sheets.push(layout);
        cdoc.active_sheet_id = Some(SheetId::new("lay-1"));
        let sess = curvebook_engine::Session::from_document(cdoc);
        let intent = CommandPaletteState { query: String::from("graph.applyCanvasPreset"), ..Default::default() }
            .activate_selected_for_session(Some(&sess))
            .unwrap();
        assert_eq!((intent.command_id.as_str(), &intent.params["sheet_id"]), ("graph.applyCanvasPreset", &json!("g-1")));

        let cgt = ChangeGraphTypeState {
            graph_sheet_id: Some(SheetId::new("g-missing")),
            selected_option_id: String::from("grouped.superimposed"),
            ..Default::default()
        };
        let intent = cgt.commit_intent().unwrap();
        assert_eq!(intent.command_id, "graph.setKind");
        assert_eq!(intent.params["option_id"], json!("grouped.superimposed"));
        assert_eq!(intent.params["grouped_arrangement"], json!(curvebook_doc::GroupedArrangement::Superimposed));
        let intents = cgt.commit_intents(&doc);
        assert_eq!(intents.len(), 1);
        assert_eq!(intents[0].command_id, "graph.setKind");
        assert_eq!(intents[0].params["grouped_arrangement"], json!(curvebook_doc::GroupedArrangement::Superimposed));
    }

    #[test]
    fn r20_6_and_r20_10_xy_wire_name_ambiguity_only_banner_and_tsv_explicit_ci() {
        use crate::AssumptionDiagnosticBanner;
        use crate::dialogs_canvas::ResultSheetViewState;
        use crate::dialogs_canvas::workspace_dialogs::convert_target_wire_name;
        use curvebook_doc::{ChecklistItem, ChecklistStatus, CiBound, PValueFormat, ResultStatus, ResultTab, ResultTabKind};

        assert_eq!(convert_target_wire_name(curvebook_doc::TableKind::Xy), "XY");

        let both_open = ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Open };
        let half_open = ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.1753), upper: CiBound::Open };
        let half_unavail = ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.1753), upper: CiBound::Unavailable };
        assert_eq!(ResultSheetViewState::format_result_cell(&both_open, PValueFormat::FourDecimal), "Not bounded");
        assert_eq!(ResultSheetViewState::format_result_cell(&half_open, PValueFormat::FourDecimal), "[0.1753, unbounded]");
        assert_eq!(ResultSheetViewState::format_result_cell(&half_unavail, PValueFormat::FourDecimal), "[0.1753, Unavailable]");
        assert_eq!(ResultSheetViewState::format_result_cell_with_survival(&both_open, PValueFormat::FourDecimal, true), "Not reached");
        assert_eq!(
            ResultSheetViewState::format_result_cell_with_survival(
                &ResultCell::ConfidenceInterval { lower: CiBound::Finite(14.0), upper: CiBound::Open },
                PValueFormat::FourDecimal,
                true,
            ),
            "[14, Not reached]"
        );

        let mut doc = ProjectDocument::default();
        let mut rs = ResultSheet::new(
            AnalysisSpec::new(
                "res-nl-only",
                "ds-1",
                AnalysisKind::NonlinearRegression(Box::new(curvebook_doc::NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
            )
            .unwrap(),
        )
        .unwrap();
        rs.status = ResultStatus::UpToDate;
        rs.tabs.push(ResultTab {
            id: String::from("nonlinear_parameters"),
            title: String::from("Nonlinear fit"),
            kind: ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("VEHICLE"), String::from("DRUG")],
            row_labels: vec![String::from("IC50")],
            rows: vec![vec![both_open.clone(), ResultCell::Number { value: 1.5, prefix: None, units: None }]],
            footnotes: Vec::new(),
        });
        assert!(rs.checklist.is_empty());
        let banner = AssumptionDiagnosticBanner::from_result(&rs).expect("ambiguity-only NL cells must surface single banner");
        assert!(banner.summary.contains("VEHICLE") && !banner.summary.contains("???"));

        rs.checklist.push(ChecklistItem {
            assumption: String::from("X-axis scale matches log10(X) equation"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: None,
            explanation: String::from("Non-log X scale."),
            remediation: None,
        });
        let combined = AssumptionDiagnosticBanner::from_result(&rs).expect("combined banner");
        assert!(combined.summary.contains("VEHICLE") && combined.summary.contains("X-axis scale matches log10(X) equation"));

        doc.result_sheets.push(rs);
        let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let out = copy_result_table_to_clipboard(&mut app, "res-nl-only", true);
        let tsv = out.command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
        assert!(tsv.contains("Not bounded") && !tsv.contains("???"), "unexpected TSV: {tsv}");
    }

    #[test]
    fn lognormal_two_group_edit_params_round_trip() {
        use crate::dialogs_canvas::TwoGroupSubmethodMemory;
        use curvebook_doc::{TwoGroupMethod, TwoGroupSpec};

        let mut mem = TwoGroupSubmethodMemory::default();
        mem.remember(TwoGroupMethod::LognormalWelchT);
        assert_eq!(mem.resolve(true, false, None), TwoGroupMethod::LognormalWelchT);
        mem.remember(TwoGroupMethod::OneSampleRatioT { hypothetical: 2.5 });
        assert_eq!(
            mem.resolve(false, false, Some(TwoGroupMethod::OneSampleRatioT { hypothetical: 2.5 })),
            TwoGroupMethod::OneSampleWilcoxon { hypothetical: 2.5 }
        );
        assert_eq!(
            mem.resolve(true, false, Some(TwoGroupMethod::OneSampleWilcoxon { hypothetical: 2.5 })),
            TwoGroupMethod::OneSampleRatioT { hypothetical: 2.5 }
        );
        assert_eq!(
            mem.resolve(true, false, Some(TwoGroupMethod::OneSampleWilcoxon { hypothetical: 0.0 })),
            TwoGroupMethod::OneSampleT { hypothetical: 0.0 }
        );

        let mut ep_tg = EditAnalysisParametersState::default();
        ep_tg.open_for_result(&mk_rs(
            "res-tg",
            "col-1",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::LognormalUnpairedT, ..Default::default() }),
        ));
        assert!(!ep_tg.welch_correction);
        ep_tg.set_welch_correction(true).unwrap();
        assert!(ep_tg.welch_correction);
        assert!(matches!(
            &ep_tg.draft.as_ref().unwrap().kind,
            AnalysisKind::TwoGroupComparison(t) if t.method == TwoGroupMethod::LognormalWelchT
        ));
        ep_tg.set_welch_correction(false).unwrap();
        assert!(!ep_tg.welch_correction);
        assert!(matches!(
            &ep_tg.draft.as_ref().unwrap().kind,
            AnalysisKind::TwoGroupComparison(t) if t.method == TwoGroupMethod::LognormalUnpairedT
        ));
    }

    #[test]
    fn lognormal_one_way_edit_params_round_trip() {
        use crate::dialogs_canvas::edit_params::draft_forces_reml_mode;
        use curvebook_doc::{OneWayAnovaSpec, OneWayMethod};

        let mut ep_ow = EditAnalysisParametersState::default();
        ep_ow.open_for_result(&mk_rs(
            "res-ow",
            "col-1",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::LognormalOrdinary, ..Default::default() }),
        ));
        ep_ow.set_paired_or_matched(true);
        assert!(ep_ow.paired_or_matched);
        assert!(matches!(
            &ep_ow.draft.as_ref().unwrap().kind,
            AnalysisKind::OneWayAnova(a) if a.method == OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: true }
        ));
        ep_ow.set_geisser_greenhouse(false).unwrap();
        assert!(matches!(
            &ep_ow.draft.as_ref().unwrap().kind,
            AnalysisKind::OneWayAnova(a) if a.method == OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false }
        ));
        ep_ow.set_assume_gaussian(false);
        assert!(matches!(&ep_ow.draft.as_ref().unwrap().kind, AnalysisKind::OneWayAnova(a) if a.method == OneWayMethod::Friedman));
        ep_ow.set_assume_gaussian(true);
        assert!(matches!(
            &ep_ow.draft.as_ref().unwrap().kind,
            AnalysisKind::OneWayAnova(a) if a.method == OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false }
        ));
        ep_ow.set_mixed_effects_reml(true);
        assert!(draft_forces_reml_mode(ep_ow.draft.as_ref().unwrap()));
        ep_ow.set_paired_or_matched(false);
        assert!(matches!(&ep_ow.draft.as_ref().unwrap().kind, AnalysisKind::OneWayAnova(a) if a.method == OneWayMethod::LognormalOrdinary));
    }

    #[test]
    fn standalone_normality_catalog_and_lognormal_qq_graph_type() {
        use crate::dialogs_canvas::{ANALYSIS_CATALOG, GRAPH_TYPE_OPTIONS};
        use curvebook_doc::{DiagnosticPlotKind, GraphKind};

        // Standalone Normality & Lognormality catalog entry + descriptor + non-duplicate with Descriptive
        assert!(ANALYSIS_CATALOG.iter().any(|c| c.id == "stats.normality" && c.label == "Normality and Lognormality Tests"));
        assert_eq!(curvebook_doc::descriptor_by_ui_catalog_id("stats.normality").map(|d| d.slug), Some("descriptive-stats"));
        let Some(AnalysisKind::DescriptiveStats(norm_spec)) = default_analysis_kind_for_id("stats.normality") else {
            panic!("expected DescriptiveStats for stats.normality");
        };
        assert!(norm_spec.run_normality_battery && norm_spec.normality_only && norm_spec.emit_qq_tabs);

        let mut doc = ProjectDocument::new("Normality Dup Check").unwrap();
        let ds = DataSheet::new(
            SheetId::new("col-n"),
            "Col",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).unwrap()),
        )
        .unwrap();
        doc.data_sheets.push(ds.clone());
        doc.result_sheets.push(mk_rs("res-desc", "col-n", default_analysis_kind_for_id("stats.descriptive").unwrap()));
        let mut an = AnalyzeDialogState::default();
        an.open_for_data_sheet(&ds);
        an.select_catalog_entry("stats.normality");
        assert!(an.matching_existing_analyses(&doc).is_empty(), "stats.normality must not collide with stats.descriptive");

        // Lognormal Q-Q plot option in Change Graph Type gallery
        let qq_idx = GRAPH_TYPE_OPTIONS.iter().position(|o| o.id == "diag.normal_qq").expect("diag.normal_qq");
        let ln_qq = GRAPH_TYPE_OPTIONS.get(qq_idx + 1).expect("diag.lognormal_qq right after diag.normal_qq");
        assert_eq!(ln_qq.id, "diag.lognormal_qq");
        assert_eq!(ln_qq.graph_kind, GraphKind::Diagnostic(DiagnosticPlotKind::LognormalQqPlot));
        let cgt = ChangeGraphTypeState {
            graph_sheet_id: Some(SheetId::new("g-qq")),
            selected_option_id: String::from("diag.lognormal_qq"),
            ..Default::default()
        };
        let intent = cgt.commit_intent().expect("commit intent");
        assert_eq!(intent.command_id, "graph.setKind");
        assert_eq!(intent.params["kind"], json!(GraphKind::Diagnostic(DiagnosticPlotKind::LognormalQqPlot)));
    }

    #[test]
    fn r10_39_curated_catalog_descriptors_and_labels() {
        use std::collections::BTreeSet;

        use curvebook_doc::{TableKind, descriptor_by_ui_catalog_id};

        use crate::dialogs_canvas::{ANALYSIS_CATALOG, curated_entry_ids_for_table_kind};

        // 1. Every catalog entry builds on ALL_ANALYSIS_DESCRIPTORS for identity, category, and coarse compatibility.
        for item in ANALYSIS_CATALOG {
            let desc = item.descriptor();
            assert!(desc.has_ui_catalog_id(item.id), "descriptor `{}` missing catalog id `{}`", desc.slug, item.id);
            assert_eq!(descriptor_by_ui_catalog_id(item.id), Some(desc), "descriptor lookup for `{}`", item.id);
            assert_eq!(item.category(), desc.ui_category);
            let default_kind = default_analysis_kind_for_id(item.id).expect("default kind for catalog entry");
            assert_eq!(default_kind.id(), item.kind_id, "kind_id mismatch for `{}`", item.id);
            for tk in TableKind::ALL {
                assert_eq!(item.is_compatible_with(tk), default_kind.is_compatible_with(tk), "compatibility mismatch for `{}` on {tk:?}", item.id);
            }
        }

        // 2. Exact renamed labels + curated short lists across every TableKind (no duplicates, full union with compatible).
        let label_for = |id: &str| ANALYSIS_CATALOG.iter().find(|i| i.id == id).map(|i| i.label);
        for (id, expected) in [
            ("fit.linear", "Linear Regression"),
            ("fit.nonlinear", "Nonlinear Regression (Curve Fit)"),
            ("transform.auc", "Area Under the Curve"),
            ("stats.descriptive", "Descriptive Statistics"),
            ("stats.two_group", "Two-Group and One-Sample Tests"),
            ("stats.one_way_anova", "One-Way ANOVA and Nonparametric Alternatives"),
            ("stats.multiple_row_t_tests", "Multiple Row t-Tests"),
            ("stats.pvalue_stack", "Multiple Testing p-Value Adjustment"),
            ("stats.competing_risks", "Cumulative Incidence (Competing Risks)"),
            ("stats.nested", "Nested t-Test / Nested One-Way ANOVA"),
            ("stats.factorial_anova", "Two-Way / Three-Way / Multifactor ANOVA"),
            ("stats.survival_km", "Kaplan\u{2013}Meier Survival Analysis"),
            ("stats.bland_altman", "Bland\u{2013}Altman Method Comparison"),
            ("stats.passing_bablok", "Passing\u{2013}Bablok Regression"),
            ("stats.levene", "Levene / Brown\u{2013}Forsythe Variance Test"),
            ("stats.cmh", "Stratified 2x2xK (Cochran\u{2013}Mantel\u{2013}Haenszel)"),
            ("transform.math", "Transform Math (Log / Exp / Scale / Lineweaver\u{2013}Burk)"),
        ] {
            assert_eq!(label_for(id), Some(expected), "label mismatch for `{id}`");
        }

        assert_eq!(curated_entry_ids_for_table_kind(TableKind::Xy), &["fit.linear", "fit.nonlinear", "transform.auc"]);
        assert_eq!(curated_entry_ids_for_table_kind(TableKind::Column), &["stats.descriptive", "stats.two_group", "stats.one_way_anova"]);

        for tk in TableKind::ALL {
            let mut az = AnalyzeDialogState { source_table_kind: Some(tk), ..Default::default() };
            let curated = az.curated_entries();
            let extra = az.additional_compatible_entries();
            let all_compat = az.compatible_entries();
            assert!((2..=4).contains(&curated.len()), "expected short curated list for {tk:?}, got {}", curated.len());
            let curated_ids: BTreeSet<&str> = curated.iter().map(|i| i.id).collect();
            let extra_ids: BTreeSet<&str> = extra.iter().map(|i| i.id).collect();
            let compat_ids: BTreeSet<&str> = all_compat.iter().map(|i| i.id).collect();
            assert_eq!(curated_ids.len(), curated.len(), "duplicate curated IDs for {tk:?}");
            assert!(curated_ids.is_disjoint(&extra_ids), "curated and extra overlap for {tk:?}");
            let union_ids: BTreeSet<&str> = curated_ids.union(&extra_ids).copied().collect();
            assert_eq!(union_ids, compat_ids, "curated + extra must cover compatible entries for {tk:?}");
            az.search_query = String::new();
            assert_eq!(az.ordered_matching_entries().len(), all_compat.len());
        }
    }

    #[test]
    fn r10_39_search_normalization_dose_scale_and_duplicate_labels() {
        use curvebook_doc::TableKind;

        use crate::dialogs_canvas::{
            ADVERTISED_ANALYZE_SEARCH_EXAMPLES, DoseResponseXScale, analyze_search_matches, format_duplicate_result_labels,
            normalize_analyze_search_text,
        };

        // 1. Unified search normalization & hyphenated variants + every advertised search example.
        assert_eq!(normalize_analyze_search_text("t-test"), normalize_analyze_search_text("t test"));
        assert_eq!(normalize_analyze_search_text("one-sample"), normalize_analyze_search_text("one sample"));
        assert_eq!(normalize_analyze_search_text("dose–response"), normalize_analyze_search_text("dose-response"));
        assert!(analyze_search_matches("Two-group and one-sample tests t-test", "t-test"));
        assert!(!analyze_search_matches("Normality and Lognormality Tests", "t-test"));

        let mut col_az = AnalyzeDialogState { source_table_kind: Some(TableKind::Column), ..Default::default() };
        for q in ["t-test", "t test", "t tests", "one-sample", "one sample", "Mann-Whitney U"] {
            col_az.search_query = q.to_owned();
            let hits = col_az.ordered_matching_entries();
            assert_eq!(hits.first().map(|i| i.id), Some("stats.two_group"), "expected stats.two_group first for `{q}`");
        }
        col_az.search_query = String::from("Shapiro\u{2013}Wilk");
        assert!(col_az.ordered_matching_entries().iter().any(|i| matches!(i.id, "stats.descriptive" | "stats.normality")));
        col_az.search_query = String::from("t-test");
        assert!(
            !col_az.ordered_matching_entries().iter().any(|i| matches!(i.id, "stats.normality" | "stats.levene")),
            "t-test must not falsely match normality or Levene"
        );

        for &(example, table_kind, expected_id) in &[
            ("t-test", TableKind::Column, "stats.two_group"),
            ("ANOVA", TableKind::Column, "stats.one_way_anova"),
            ("nonlinear", TableKind::Xy, "fit.nonlinear"),
            ("PCA", TableKind::MultipleVariables, "stats.pca"),
        ] {
            assert!(ADVERTISED_ANALYZE_SEARCH_EXAMPLES.contains(&example), "missing advertised example `{example}`");
            let az = AnalyzeDialogState { source_table_kind: Some(table_kind), search_query: example.to_owned(), ..Default::default() };
            assert!(
                az.ordered_matching_entries().iter().any(|i| i.id == expected_id),
                "advertised example `{example}` must find `{expected_id}` on {table_kind:?}"
            );
        }
        assert_eq!(ADVERTISED_ANALYZE_SEARCH_EXAMPLES.len(), 4);

        // Method names Kaplan-Meier, Aalen-Johansen, Gray stay searchable on Survival.
        for &(kw, expected_id) in
            &[("Kaplan–Meier", "stats.survival_km"), ("Aalen–Johansen", "stats.competing_risks"), ("Gray", "stats.competing_risks")]
        {
            let az = AnalyzeDialogState { source_table_kind: Some(TableKind::Survival), search_query: kw.to_owned(), ..Default::default() };
            assert!(az.ordered_matching_entries().iter().any(|i| i.id == expected_id), "expected `{expected_id}` for `{kw}`");
        }

        // 2. Explicit raw vs log-transformed dose-response scale selection.
        let mut xy_az = AnalyzeDialogState { source_table_kind: Some(TableKind::Xy), ..Default::default() };
        xy_az.set_dose_response_x_scale(DoseResponseXScale::Raw);
        assert_eq!(
            (xy_az.equation_id.as_str(), xy_az.effective_dose_response_x_scale(), xy_az.dose_response_x_scale_explicit),
            ("agonist_vs_response_4pl", DoseResponseXScale::Raw, true)
        );
        xy_az.set_dose_response_x_scale(DoseResponseXScale::LogTransformed);
        assert_eq!(
            (xy_az.equation_id.as_str(), xy_az.effective_dose_response_x_scale()),
            ("log_agonist_vs_response_4pl", DoseResponseXScale::LogTransformed)
        );
        xy_az.set_equation_id(String::from("inhibitor_vs_response_4pl"));
        assert_eq!(xy_az.effective_dose_response_x_scale(), DoseResponseXScale::Raw);
        xy_az.set_dose_response_x_scale(DoseResponseXScale::LogTransformed);
        assert_eq!(xy_az.equation_id, "log_inhibitor_vs_response_4pl");

        // 3. Duplicate-analysis result labels show sheet titles (never bare IDs), disambiguating with source title + sheet order.
        let mut dup_doc = ProjectDocument::new("Dup Titles").unwrap();
        let ds_a = DataSheet::new(
            SheetId::new("col-src-a"),
            "Assay Alpha",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap()),
        )
        .unwrap();
        let ds_b = DataSheet::new(
            SheetId::new("col-src-b"),
            "Assay Beta",
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap()),
        )
        .unwrap();
        dup_doc.data_sheets.push(ds_a);
        dup_doc.data_sheets.push(ds_b);
        let mut r1 = mk_rs("res-opaque-id-1", "col-src-a", default_analysis_kind_for_id("stats.one_way_anova").unwrap());
        r1.analysis.custom_title = Some(String::from("Group ANOVA"));
        let mut r2 = mk_rs("res-opaque-id-2", "col-src-b", default_analysis_kind_for_id("stats.one_way_anova").unwrap());
        r2.analysis.custom_title = Some(String::from("Group ANOVA"));
        let mut r3 = mk_rs("res-opaque-id-3", "col-src-a", default_analysis_kind_for_id("stats.one_way_anova").unwrap());
        r3.analysis.custom_title = Some(String::from("Group ANOVA"));
        let mut r4 = mk_rs("res-opaque-id-4", "col-src-a", default_analysis_kind_for_id("stats.descriptive").unwrap());
        r4.analysis.custom_title = Some(String::from("Summary Stats"));
        dup_doc.result_sheets.extend([r1, r2, r3, r4]);

        let single = format_duplicate_result_labels(&dup_doc, &[SheetId::new("res-opaque-id-4")]);
        assert_eq!(single, vec!["Summary Stats"]);
        assert!(!single[0].contains("res-opaque-id"));

        let diff_src = format_duplicate_result_labels(&dup_doc, &[SheetId::new("res-opaque-id-1"), SheetId::new("res-opaque-id-2")]);
        assert_eq!(diff_src, vec!["Group ANOVA \u{2014} Assay Alpha", "Group ANOVA \u{2014} Assay Beta"]);

        let same_src = format_duplicate_result_labels(&dup_doc, &[SheetId::new("res-opaque-id-1"), SheetId::new("res-opaque-id-3")]);
        assert_eq!(same_src, vec!["Group ANOVA \u{2014} Assay Alpha (#1)", "Group ANOVA \u{2014} Assay Alpha (#3)"]);
        assert!(same_src.iter().all(|lbl| !lbl.contains("res-opaque-id")));
    }

    #[test]
    fn n8_3_uis_13_format_compact_f64_boundaries() {
        use crate::dialogs_canvas::format_compact_f64;

        assert_eq!(format_compact_f64(0.0), "0");
        assert_eq!(format_compact_f64(-0.0), "0");
        assert_eq!(format_compact_f64(42.0), "42");
        assert_eq!(format_compact_f64(999_999.0), "999999");
        assert!(format_compact_f64(1_000_000.0).contains('e'));
        assert!(format_compact_f64(4.9e-5).contains('e'));
        assert_eq!(format_compact_f64(5.0e-5), "0.00005");
        assert_eq!(format_compact_f64(0.0025), "0.0025");
    }

    #[test]
    fn cuc_2_ancova_edit_params_toggle_selected_pair() {
        use curvebook_doc::{AnalysisKind, AncovaSpec};

        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&mk_rs("res-anc", "mv-1", AnalysisKind::Ancova(AncovaSpec::default())));
        ep.toggle_selected_pair(1, 2);
        assert!(!ep.compare_against_control);
        assert!(matches!(
            &ep.draft.as_ref().unwrap().kind,
            AnalysisKind::Ancova(a) if a.multiplicity.selected_pairs.as_deref() == Some(&[(1, 2)][..])
        ));
        // Preserves at least one selected pair when toggled off alone.
        ep.toggle_selected_pair(1, 2);
        assert!(matches!(
            &ep.draft.as_ref().unwrap().kind,
            AnalysisKind::Ancova(a) if a.multiplicity.selected_pairs.as_deref() == Some(&[(1, 2)][..])
        ));
        ep.toggle_selected_pair(1, 3);
        assert!(matches!(
            &ep.draft.as_ref().unwrap().kind,
            AnalysisKind::Ancova(a) if a.multiplicity.selected_pairs.as_deref() == Some(&[(1, 2), (1, 3)][..])
        ));
    }

    #[test]
    fn n10_7_n10_6_descriptive_default_and_mv_ancova_candidates() {
        use crate::dialogs_canvas::{AnalyzeDialogState, VariableCandidate};
        use curvebook_doc::{AnalysisKind, DescriptiveSpec, TableKind, VariableRole};

        let doc = ProjectDocument::new("Defaults & Candidates").unwrap();
        let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
        app.set_saved_descriptive_default(Some(DescriptiveSpec { normality_only: true, save_as_default: true, ..DescriptiveSpec::default() }));
        assert!(app.saved_descriptive_default().is_none(), "normality-only specs must not overwrite descriptive defaults");

        app.set_saved_descriptive_default(Some(DescriptiveSpec { normality_only: false, save_as_default: true, ..DescriptiveSpec::default() }));
        let saved = app.saved_descriptive_default().expect("regular descriptive spec should save as default");
        assert!(!saved.save_as_default);
        assert!(!saved.normality_only);

        let desc_dlg = AnalyzeDialogState {
            selected_entry_id: Some(String::from("stats.descriptive")),
            descriptive_save_as_default: true,
            ..AnalyzeDialogState::default()
        };
        assert!(matches!(desc_dlg.build_analysis_kind(), Some(AnalysisKind::DescriptiveStats(d)) if !d.save_as_default));

        let mv_dlg = AnalyzeDialogState {
            source_table_kind: Some(TableKind::MultipleVariables),
            selected_entry_id: Some(String::from("stats.ancova")),
            mv_group_column: Some(1),
            selected_data_sets: vec![2],
            variable_candidates: vec![
                VariableCandidate {
                    col_index: 0,
                    title: String::from("Batch"),
                    role: VariableRole::Categorical,
                    role_inferred: false,
                    selected: false,
                    is_response: false,
                },
                VariableCandidate {
                    col_index: 1,
                    title: String::from("Arm"),
                    role: VariableRole::Categorical,
                    role_inferred: false,
                    selected: false,
                    is_response: false,
                },
                VariableCandidate {
                    col_index: 2,
                    title: String::from("Age"),
                    role: VariableRole::Continuous,
                    role_inferred: false,
                    selected: true,
                    is_response: false,
                },
                VariableCandidate {
                    col_index: 3,
                    title: String::from("Outcome"),
                    role: VariableRole::Continuous,
                    role_inferred: false,
                    selected: false,
                    is_response: true,
                },
                VariableCandidate {
                    col_index: 4,
                    title: String::from("ExcludedCov"),
                    role: VariableRole::Continuous,
                    role_inferred: false,
                    selected: false,
                    is_response: false,
                },
            ],
            ..AnalyzeDialogState::default()
        };
        let Some(AnalysisKind::Ancova(anc)) = mv_dlg.build_analysis_kind() else {
            panic!("expected Ancova kind");
        };
        assert_eq!(anc.group_column, 1);
        assert_eq!(anc.response_column, 3);
        assert_eq!(anc.covariate_columns, vec![2]);
    }

    #[test]
    fn cb080_unchecked_mv_variables_are_excluded_and_empty_ancova_covariates_refused() {
        use crate::dialogs_canvas::{ActiveDialog, AnalyzeDialogState, CanvasDialogState, VariableCandidate};
        use crate::modal_predicates::evaluate_dialog_button;
        use curvebook_doc::{AnalysisKind, SheetId, TableKind, VariableRole};

        let candidates = vec![
            VariableCandidate {
                col_index: 0,
                title: String::from("UncheckedCat"),
                role: VariableRole::Categorical,
                role_inferred: false,
                selected: false,
                is_response: false,
            },
            VariableCandidate {
                col_index: 1,
                title: String::from("CheckedCat"),
                role: VariableRole::Categorical,
                role_inferred: false,
                selected: true,
                is_response: false,
            },
            VariableCandidate {
                col_index: 2,
                title: String::from("UncheckedNum"),
                role: VariableRole::Continuous,
                role_inferred: false,
                selected: false,
                is_response: false,
            },
            VariableCandidate {
                col_index: 3,
                title: String::from("CheckedNumA"),
                role: VariableRole::Continuous,
                role_inferred: false,
                selected: true,
                is_response: false,
            },
            VariableCandidate {
                col_index: 4,
                title: String::from("CheckedNumB"),
                role: VariableRole::Continuous,
                role_inferred: false,
                selected: true,
                is_response: false,
            },
        ];

        // 1. TwoGroupComparison ignores unchecked col 0 & 2.
        let mut tg_dlg = AnalyzeDialogState {
            source_table_kind: Some(TableKind::MultipleVariables),
            selected_entry_id: Some(String::from("stats.two_group")),
            variable_candidates: candidates.clone(),
            ..AnalyzeDialogState::default()
        };
        let Some(AnalysisKind::TwoGroupComparison(tg)) = tg_dlg.build_analysis_kind() else {
            panic!("expected TwoGroupComparison");
        };
        assert_eq!(tg.mv_group_column, Some(1));
        assert_eq!(tg.mv_response_column, Some(4));

        // 2. FactorialAnova ignores unchecked col 0.
        tg_dlg.selected_entry_id = Some(String::from("stats.factorial_anova"));
        let Some(AnalysisKind::FactorialAnova(fac)) = tg_dlg.build_analysis_kind() else {
            panic!("expected FactorialAnova");
        };
        assert_eq!(fac.multifactor_columns, vec![1]);

        // 3. NonlinearRegression ignores unchecked col 2.
        tg_dlg.selected_entry_id = Some(String::from("fit.nonlinear"));
        let Some(AnalysisKind::NonlinearRegression(nl)) = tg_dlg.build_analysis_kind() else {
            panic!("expected NonlinearRegression");
        };
        assert_eq!(nl.mv_x_columns, vec![3]);
        assert_eq!(nl.mv_y_column, Some(4));

        // 4. ANCOVA with no eligible ticked covariate refuses rather than falling back to col 1.
        let mut no_cov_candidates = candidates;
        no_cov_candidates[4].selected = false;
        let bad_ancova = AnalyzeDialogState {
            source_table_kind: Some(TableKind::MultipleVariables),
            selected_entry_id: Some(String::from("stats.ancova")),
            variable_candidates: no_cov_candidates,
            selected_data_sets: vec![1, 3],
            ..AnalyzeDialogState::default()
        };
        assert!(bad_ancova.validation_error().is_some());
        assert!(bad_ancova.build_analysis_kind().is_none());

        let doc = ProjectDocument::default();
        let mut dialogs = CanvasDialogState { analyze: bad_ancova, ..CanvasDialogState::default() };
        dialogs.active_dialog = ActiveDialog::AnalyzeSheet { source_sheet_id: SheetId::new("mv-1") };
        let ok_en = evaluate_dialog_button(&dialogs, &doc, "ok").expect("ok button enablement");
        assert!(!ok_en.enabled, "OK must be disabled when MV ANCOVA has no covariate");
        assert!(ok_en.disabled_reason.as_deref().is_some_and(|r| r.contains("covariate")));
    }

    #[test]
    fn cuc_6_duplicate_prompt_modify_existing_commits_update_params() {
        use crate::dialogs_canvas::{ActiveDialog, DuplicateChoice};
        use curvebook_doc::{
            AnalysisKind, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod,
            SheetId, TableArchetype,
        };

        let mut doc = ProjectDocument::new("Duplicate Commit").unwrap();
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 3).unwrap();
        for c in 0..3 {
            for r in 0..3 {
                col.data_sets[c].cells[r][0] = Cell::number(((c + 1) * 10 + r) as f64);
            }
        }
        let ds = DataSheet::new("ds-1", "Col", TableArchetype::Column(col)).unwrap();
        doc.add_data_sheet(ds).unwrap();
        let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let custom_kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::DunnRankSum, threshold: 0.01, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        });
        app.execute_command(
            "analysis.run",
            serde_json::json!({
                "source_sheet_id": "ds-1",
                "confidence_percent": 99.0,
                "kind": custom_kind,
            }),
        )
        .unwrap();
        let rs_id = app.document().result_sheets[0].id.clone();

        app.canvas_dialogs.analyze.source_sheet_id = Some(SheetId::new("ds-1"));
        app.canvas_dialogs.analyze.selected_entry_id = Some(String::from("stats.one_way_anova"));
        app.canvas_dialogs.analyze.duplicate_choice = DuplicateChoice::ModifyExisting;
        app.canvas_dialogs.analyze.duplicate_target_id = Some(rs_id.as_str().to_owned());
        app.canvas_dialogs.active_dialog = ActiveDialog::DuplicateAnalysisPrompt {
            source_sheet_id: SheetId::new("ds-1"),
            existing_result_ids: vec![rs_id.clone()],
            pending_entry_id: String::from("stats.one_way_anova"),
        };

        let out = crate::control_io::host_routing::commit_active_modal_dialog(&mut app, |_, _| Err(String::from("palette callback unused"))).unwrap();
        assert_eq!(out.action, "dialog.duplicate_modified_existing");
        assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
        let draft = app.canvas_dialogs.edit_params.draft.as_ref().expect("opened edit draft");
        assert!(matches!(
            &draft.kind,
            AnalysisKind::OneWayAnova(a)
                if a.method == OneWayMethod::KruskalWallis
                    && a.multiplicity.method == MultiplicityMethod::DunnRankSum
                    && (a.multiplicity.threshold - 0.01).abs() < 1e-12
        ));

        let commit =
            crate::control_io::host_routing::commit_active_modal_dialog(&mut app, |_, _| Err(String::from("palette callback unused"))).unwrap();
        assert_eq!(commit.action, "dialog.edit_params_committed");
        assert_eq!(app.document().result_sheets.len(), 1);
        let rs = app.document().result_sheet(&rs_id).unwrap();
        assert!(matches!(
            &rs.analysis.kind,
            AnalysisKind::OneWayAnova(a)
                if a.method == OneWayMethod::KruskalWallis
                    && a.multiplicity.method == MultiplicityMethod::DunnRankSum
                    && (a.multiplicity.threshold - 0.01).abs() < 1e-12
        ));
    }

    #[test]
    fn t1e_2_exact_integer_counts_never_rounded_to_sig_figs_in_display_or_clipboard() {
        use crate::dialogs_canvas::{ResultSheetViewState, copy_result_table_to_clipboard};
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, NonlinearFitSpec, PValueFormat, ResultCell,
            ResultSheet, ResultStatus, ResultTab, ResultTabKind, TableArchetype,
        };

        // 1. Real DescriptiveStats analysis with N = 123 constant 12.0 values and significant_digits = Some(2).
        let mut doc = ProjectDocument::new("Exact Integer Counts").unwrap();
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 123).unwrap();
        col.data_sets[0].title = String::from("Group A");
        for r in 0..123 {
            col.data_sets[0].cells[r][0] = Cell::number(12.0);
        }
        doc.add_data_sheet(DataSheet::new("ds-123", "Samples", TableArchetype::Column(col)).unwrap()).unwrap();
        let desc_spec = DescriptiveSpec { significant_digits: Some(2), ..DescriptiveSpec::default() };
        let mut app = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc));
        app.execute_command(
            "analysis.run",
            serde_json::json!({
                "source_sheet_id": "ds-123",
                "kind": AnalysisKind::DescriptiveStats(desc_spec),
            }),
        )
        .unwrap();
        let rs_id = app.document().result_sheets[0].id.as_str().to_owned();
        let summary_tab = app.document().result_sheets[0].tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary");
        let n_idx = summary_tab.row_labels.iter().position(|l| l == "Number of values").unwrap();
        assert_eq!(summary_tab.rows[n_idx][0], ResultCell::Integer(123));

        let copied_desc = copy_result_table_to_clipboard(&mut app, &rs_id, true).command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
        let n_line = copied_desc.lines().find(|l| l.starts_with("Number of values\t")).expect("Number of values TSV row");
        assert_eq!(n_line, "Number of values\t123");
        assert!(!n_line.ends_with("120"), "N=123 must never be rounded to 2 sig figs: {n_line}");
        let mean_line = copied_desc.lines().find(|l| l.starts_with("Mean\t")).expect("Mean TSV row");
        assert_eq!(mean_line, "Mean\t12");

        // 2. N = 1234 with sig_figs = Some(3) in NonlinearRegression display + clipboard formatting.
        assert_eq!(
            ResultSheetViewState::format_result_cell_with_sig_figs(&ResultCell::Integer(1234), PValueFormat::FourDecimal, false, Some(3)),
            "1234"
        );
        assert_ne!(
            ResultSheetViewState::format_result_cell_with_sig_figs(&ResultCell::Integer(1234), PValueFormat::FourDecimal, false, Some(3)),
            "1230"
        );
        assert_eq!(
            ResultSheetViewState::format_result_cell_with_sig_figs(
                &ResultCell::Number { value: 12.0, prefix: None, units: None },
                PValueFormat::FourDecimal,
                false,
                Some(4),
            ),
            "12.00"
        );

        let mut nl_spec = NonlinearFitSpec::new("straight_line");
        nl_spec.output_significant_digits = Some(3);
        let mut rs_nl =
            ResultSheet::new(AnalysisSpec::new("res-nl-1234", "ds-123", AnalysisKind::NonlinearRegression(Box::new(nl_spec))).unwrap()).unwrap();
        rs_nl.status = ResultStatus::UpToDate;
        rs_nl.tabs = vec![ResultTab {
            id: String::from("nonlinear_gof"),
            title: String::from("Goodness of Fit"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Straight line")],
            row_labels: vec![String::from("Number of points analyzed"), String::from("Sy.x")],
            rows: vec![vec![ResultCell::Integer(1234)], vec![ResultCell::Number { value: 12.0, prefix: None, units: None }]],
            footnotes: Vec::new(),
        }]
        .into();
        let mut doc_nl = ProjectDocument::new("NL 1234").unwrap();
        doc_nl.result_sheets.push(rs_nl);
        let mut app_nl = crate::UiApp::from_session(curvebook_engine::Session::from_document(doc_nl));
        let copied_nl =
            copy_result_table_to_clipboard(&mut app_nl, "res-nl-1234", true).command_result.unwrap()["copied_text"].as_str().unwrap().to_owned();
        let pts_line = copied_nl.lines().find(|l| l.starts_with("Number of points analyzed\t")).unwrap();
        assert_eq!(pts_line, "Number of points analyzed\t1234");
        assert!(!pts_line.ends_with("1230"));
        let syx_line = copied_nl.lines().find(|l| l.starts_with("Sy.x\t")).unwrap();
        assert_eq!(syx_line, "Sy.x\t12.0");
    }

    #[test]
    fn r16_20_graph_type_options_delegate_single_engine_preset_catalog() {
        use curvebook_doc::{ErrorBarMetric, GroupedTable, SummaryMeasure, SurvivalDisplayMetric, SurvivalTable};
        use curvebook_engine::{Session, find_graph_preset};

        use crate::dialogs_canvas::GRAPH_TYPE_OPTIONS;

        // 1. Every UI card is backed directly by one engine GraphPreset with matching kind & compatible tables.
        for opt in GRAPH_TYPE_OPTIONS {
            let preset = find_graph_preset(opt.id).unwrap_or_else(|| panic!("missing engine preset for `{}`", opt.id));
            assert_eq!(opt.id, preset.id);
            assert_eq!(opt.graph_kind, preset.graph_kind);
            assert_eq!(opt.compatible_tables, preset.compatible_tables);
        }

        // 2. Preview `apply_to_spec` matches single-intent `graph.setKind` commit across every UI preset.
        let mut doc = ProjectDocument::new("R16.20 Catalog Parity").unwrap();
        let xy_ds =
            DataSheet::new(SheetId::new("d-xy"), "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(2), 2, 3).unwrap())).unwrap();
        let grp_ds = DataSheet::new(
            SheetId::new("d-grp"),
            "Grouped",
            TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3).unwrap()),
        )
        .unwrap();
        let surv_ds = DataSheet::new(SheetId::new("d-surv"), "Surv", TableArchetype::Survival(SurvivalTable::new(2, 3).unwrap())).unwrap();
        let g_xy = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy"), &xy_ds).unwrap();
        let g_grp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp"), &grp_ds).unwrap();
        let g_surv = GraphSheet::new_uninitialized_for_data(SheetId::new("g-surv"), &surv_ds).unwrap();
        doc.data_sheets.extend([xy_ds, grp_ds, surv_ds]);
        doc.graph_sheets.extend([g_xy, g_grp, g_surv]);

        for (gid, option_id, summary, eb, surv_metric, surv_stair, surv_err) in [
            ("g-xy", "xy.scatter_line", SummaryMeasure::Mean, ErrorBarMetric::Sem, SurvivalDisplayMetric::PercentSurvival, true, None),
            (
                "g-grp",
                "grouped.interleaved",
                SummaryMeasure::Median,
                ErrorBarMetric::ConfidenceInterval95,
                SurvivalDisplayMetric::PercentSurvival,
                true,
                None,
            ),
            (
                "g-grp",
                "grouped.stacked",
                SummaryMeasure::GeometricMean,
                ErrorBarMetric::ConfidenceInterval95,
                SurvivalDisplayMetric::PercentSurvival,
                true,
                None,
            ),
            ("g-grp", "grouped.superimposed", SummaryMeasure::Mean, ErrorBarMetric::Range, SurvivalDisplayMetric::PercentSurvival, true, None),
            ("g-xy", "hist.bars", SummaryMeasure::Median, ErrorBarMetric::Sd, SurvivalDisplayMetric::PercentSurvival, true, None),
            ("g-xy", "hist.cumulative", SummaryMeasure::Median, ErrorBarMetric::Sd, SurvivalDisplayMetric::PercentSurvival, true, None),
            ("g-grp", "diag.forest", SummaryMeasure::Median, ErrorBarMetric::Sem, SurvivalDisplayMetric::PercentSurvival, true, None),
            ("g-xy", "diag.volcano", SummaryMeasure::Median, ErrorBarMetric::Sem, SurvivalDisplayMetric::PercentSurvival, true, None),
            (
                "g-surv",
                "survival.km",
                SummaryMeasure::Mean,
                ErrorBarMetric::Sd,
                SurvivalDisplayMetric::PercentCumulativeEvent,
                false,
                Some(ErrorBarMetric::ConfidenceInterval95),
            ),
        ] {
            let mut sess = Session::from_document(doc.clone());
            let mut cgt = ChangeGraphTypeState::default();
            let sid = SheetId::new(gid);
            cgt.open_for_graph(sess.document().graph_sheet(&sid).unwrap(), sess.document());
            cgt.selected_option_id = option_id.to_owned();
            cgt.summary_measure = summary;
            cgt.error_bar_metric = eb;
            cgt.survival_metric = surv_metric;
            cgt.survival_staircase = surv_stair;
            cgt.survival_error_display = surv_err;

            let mut preview_spec = sess.document().graph_sheet(&sid).unwrap().spec.clone();
            assert!(cgt.apply_to_spec(&mut preview_spec), "apply_to_spec failed for {option_id}");

            let intents = cgt.commit_intents(sess.document());
            assert_eq!(intents.len(), 1, "{option_id} must emit exactly one intent (no setSpec/setSeries follow-ups)");
            assert_eq!(intents[0].command_id, "graph.setKind");
            sess.execute(&intents[0].command_id, intents[0].params.clone()).unwrap();
            assert_eq!(sess.document().graph_sheet(&sid).unwrap().spec, preview_spec, "preview vs engine mismatch for {option_id}");
        }
    }

    #[test]
    fn paired_toggle_and_method_switches_clear_incompatible_tost_bf_and_bootstrap() {
        use curvebook_doc::{BayesFactorSpec, BootstrapCiSpec, EquivalenceSpec};

        // Scenario 1: Paired quadrant remembers RatioPairedT; toggling paired on from UnpairedT+TOST clears TOST.
        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&mk_rs(
            "res-tost",
            "col-1",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::RatioPairedT, ..Default::default() }),
        ));
        ep.set_paired_or_matched(false);
        ep.update_draft_kind(|k| {
            if let AnalysisKind::TwoGroupComparison(t) = k {
                t.method = TwoGroupMethod::UnpairedT;
                t.equivalence = Some(EquivalenceSpec::new(-0.5, 0.5, curvebook_doc::EquivalenceBoundsUnit::Raw));
                return true;
            }
            false
        });
        ep.set_paired_or_matched(true);
        let AnalysisKind::TwoGroupComparison(t) = &ep.draft.as_ref().unwrap().kind else {
            panic!("expected TwoGroupComparison");
        };
        assert_eq!(t.method, TwoGroupMethod::RatioPairedT);
        assert_eq!(t.equivalence, None, "toggling paired to RatioPairedT must clear TOST equivalence");

        // Scenario 2: Unpaired quadrant remembers WelchT; toggling paired off from PairedT+BF clears bayes_factor.
        let mut ep2 = EditAnalysisParametersState::default();
        ep2.open_for_result(&mk_rs(
            "res-bf",
            "col-1",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
        ));
        ep2.set_paired_or_matched(true);
        ep2.update_draft_kind(|k| {
            if let AnalysisKind::TwoGroupComparison(t) = k {
                t.method = TwoGroupMethod::PairedT;
                t.bayes_factor = Some(BayesFactorSpec::default());
                return true;
            }
            false
        });
        ep2.set_paired_or_matched(false);
        let AnalysisKind::TwoGroupComparison(t2) = &ep2.draft.as_ref().unwrap().kind else {
            panic!("expected TwoGroupComparison");
        };
        assert_eq!(t2.method, TwoGroupMethod::WelchT);
        assert_eq!(t2.bayes_factor, None, "toggling paired off to WelchT must clear bayes_factor");

        // Scenario 3: sanitize_two_group_method_options clears bootstrap_ci on one-sample methods.
        let mut one_sample = TwoGroupSpec {
            method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
            bootstrap_ci: Some(BootstrapCiSpec::default()),
            ..Default::default()
        };
        crate::modal_predicates::sanitize_two_group_method_options(&mut one_sample);
        assert_eq!(one_sample.bootstrap_ci, None);
    }

    #[test]
    fn cb100_one_way_post_hoc_memory_survives_gaussian_and_selected_pairs_round_trips() {
        use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec};
        for initial in [MultiplicityMethod::None, MultiplicityMethod::Bonferroni, MultiplicityMethod::Dunnett { control_column: 1 }] {
            let mut ep = EditAnalysisParametersState::default();
            ep.open_for_result(&mk_rs(
                "res-ph",
                "col-1",
                AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                    multiplicity: MultiplicitySpec {
                        method: initial,
                        control_column: if let MultiplicityMethod::Dunnett { control_column } = initial { Some(control_column) } else { None },
                        ..MultiplicitySpec::default()
                    },
                    ..OneWayAnovaSpec::default()
                }),
            ));
            ep.set_assume_gaussian(false);
            assert!(matches!(
                &ep.draft.as_ref().unwrap().kind,
                AnalysisKind::OneWayAnova(a) if a.multiplicity.method == MultiplicityMethod::DunnRankSum
            ));
            ep.set_assume_gaussian(true);
            assert!(matches!(
                &ep.draft.as_ref().unwrap().kind,
                AnalysisKind::OneWayAnova(a) if a.multiplicity.method == initial
            ));
        }

        // Selected pairs on -> off restores TukeyHsd instead of leaving Sidak.
        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_result(&mk_rs(
            "res-sp",
            "col-1",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        ));
        ep.set_compare_selected_pairs(true, &[0, 1, 2]);
        assert!(matches!(
            &ep.draft.as_ref().unwrap().kind,
            AnalysisKind::OneWayAnova(a) if a.multiplicity.method == MultiplicityMethod::Sidak && a.multiplicity.selected_pairs.is_some()
        ));
        ep.set_compare_selected_pairs(false, &[0, 1, 2]);
        assert!(matches!(
            &ep.draft.as_ref().unwrap().kind,
            AnalysisKind::OneWayAnova(a) if a.multiplicity.method == MultiplicityMethod::TukeyHsd && a.multiplicity.selected_pairs.is_none()
        ));
    }

    #[test]
    fn mv_corr_serde_flatten_roundtrip_and_edit_params_posthoc_rules() -> Result<(), String> {
        use super::super::{AnalyzeDialogState, EditAnalysisParametersState, MvCorrelationOptions};
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec,
            OneWayAnovaSpec, ProjectDocument, ResultSheet, SheetId, TableArchetype,
        };
        use serde_json::{Value, json};

        let sample = MvCorrelationOptions {
            pca_predictors: vec![0, 2],
            pcr_outcome_column: Some(3),
            correlation_all_pairs: false,
            correlation_heatmap: false,
            pca_biplot: true,
            clustering_dendrogram: true,
            curve_calculus_create_graph: true,
        };
        let az = AnalyzeDialogState { mv_corr: sample.clone(), ..Default::default() };
        let az_val: Value = serde_json::to_value(&az).map_err(|e| e.to_string())?;
        assert_eq!(az_val["pca_predictors"], json!([0, 2]));
        assert_eq!(az_val["pcr_outcome_column"], json!(3));
        assert_eq!(az_val["correlation_all_pairs"], json!(false));
        assert_eq!(az_val["pca_biplot"], json!(true));
        assert_eq!(az_val["clustering_dendrogram"], json!(true));
        assert_eq!(az_val["curve_calculus_create_graph"], json!(true));
        let az_back: AnalyzeDialogState = serde_json::from_value(az_val).map_err(|e| e.to_string())?;
        assert_eq!(az_back.mv_corr, sample);

        let mut ep = EditAnalysisParametersState { mv_corr: sample.clone(), ..Default::default() };
        let ep_val: Value = serde_json::to_value(&ep).map_err(|e| e.to_string())?;
        assert_eq!(ep_val["pca_predictors"], json!([0, 2]));
        assert_eq!(ep_val["pcr_outcome_column"], json!(3));
        assert_eq!(ep_val["curve_calculus_create_graph"], json!(true));
        let ep_back: EditAnalysisParametersState = serde_json::from_value(ep_val).map_err(|e| e.to_string())?;
        assert_eq!(ep_back.mv_corr, sample);

        // One-way named method syncs parametric <-> DunnRankSum multiplicity and rejects invalid MultipleRowTTests post-hoc.
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).map_err(|e| e.to_string())?;
        for c in 0..3 {
            for r in 0..4 {
                col.data_sets[c].cells[r][0] = Cell::number((r + c + 1) as f64);
            }
        }
        let mut doc = ProjectDocument::new("PostHoc").map_err(|e| e.to_string())?;
        doc.add_data_sheet(DataSheet::new(SheetId::new("col-1"), "Col", TableArchetype::Column(col)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;

        let anova_spec = AnalysisSpec::new(
            "res-ow",
            "col-1",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
                ..OneWayAnovaSpec::default()
            }),
        )
        .map_err(|e| e.to_string())?;
        ep.open_for_result(&ResultSheet::new(anova_spec).map_err(|e| e.to_string())?);
        ep.set_one_way_method_named(&doc, "kruskal_wallis")?;
        assert!(matches!(
            ep.draft.as_ref().map(|d| &d.kind),
            Some(AnalysisKind::OneWayAnova(a)) if a.multiplicity.method == MultiplicityMethod::DunnRankSum
        ));
        ep.set_one_way_method_named(&doc, "ordinary_anova")?;
        assert!(matches!(
            ep.draft.as_ref().map(|d| &d.kind),
            Some(AnalysisKind::OneWayAnova(a)) if a.multiplicity.method == MultiplicityMethod::TukeyHsd
        ));

        let mrt_spec =
            AnalysisSpec::new("res-mrt", "col-1", AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())).map_err(|e| e.to_string())?;
        ep.open_for_result(&ResultSheet::new(mrt_spec).map_err(|e| e.to_string())?);
        assert!(ep.set_multiplicity_method_for_doc(&doc, MultiplicityMethod::TukeyHsd).is_err());
        ep.set_multiplicity_method_for_doc(&doc, MultiplicityMethod::HolmSidak)?;
        assert!(matches!(
            ep.draft.as_ref().map(|d| &d.kind),
            Some(AnalysisKind::MultipleRowTTests(m)) if m.multiplicity.method == MultiplicityMethod::HolmSidak
        ));
        Ok(())
    }
}

#[test]
fn issue_cb870_import_dialog_fingerprint_tracks_import_edits() {
    let mut dialogs = CanvasDialogState { active_dialog: ActiveDialog::ImportDataPreview, ..Default::default() };
    let reshape = crate::ImportReshapeState::default();
    let before = dialogs.active_dialog_fingerprint(1, &reshape);
    assert_eq!(before, dialogs.active_dialog_fingerprint(1, &reshape), "fingerprint must be stable for unchanged state");
    assert_ne!(before, dialogs.active_dialog_fingerprint(2, &reshape), "an import preview edit must change the fingerprint");

    dialogs.active_dialog = ActiveDialog::ImportReshape;
    let before = dialogs.active_dialog_fingerprint(1, &reshape);
    let mut edited = reshape.clone();
    edited.title.push_str(" edited");
    assert_ne!(before, dialogs.active_dialog_fingerprint(1, &edited), "a reshape edit must change the fingerprint");

    dialogs.active_dialog = ActiveDialog::None;
    assert_eq!(dialogs.active_dialog_fingerprint(1, &reshape), None);
}

#[test]
fn fd12_refresh_preflight_uses_raster_export_scale_for_raster_formats() {
    use super::ExportFigureFormat;
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_text::RichText;

    let mut scene = ChartScene::new("g-1", "Test", 252.0, 180.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Sample"),
        anchor_pt: PointPt::new(126.0, 90.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 8.5,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut dialogs = CanvasDialogState::default();
    dialogs.export_figure.format = ExportFigureFormat::Svg;
    dialogs.refresh_preflight(&scene);
    assert!(dialogs.preflight_issues.is_empty(), "vector SVG at 1.0x scale should have no min_font_size issue: {:?}", dialogs.preflight_issues);

    // Downscaled raster export (300 px at 300 dpi = 72 pt wide => scale = 72/252 ≈ 0.286; 8.5 * 0.286 ≈ 2.43 pt < 5.0 pt).
    dialogs.export_figure.format = ExportFigureFormat::Png;
    dialogs.export_figure.width_px = 300;
    dialogs.export_figure.height_px = 214;
    dialogs.export_figure.dpi = 300;
    dialogs.refresh_preflight(&scene);
    assert!(
        dialogs.preflight_issues.iter().any(|i| i.code == "min_font_size"),
        "raster PNG downscaled below 5 pt floor must trigger min_font_size preflight issue: {:?}",
        dialogs.preflight_issues
    );
}
