//! Integration tests covering UI Parity dialogs, fuzzy Command Palette (`Cmd+K`), non-modal
//! graphing/layout inspectors, `Apply Style From...`, and deterministic software workspace PNG
//! screenshots (`ui.screenshot`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_doc::{
    CiBound, FramePreset, InfoConstant, MultiplicitySpec, PValueFormat, PairwiseComparisonRecord, PanelBadgeStyle, ParameterScope, RemediationKind,
    extract_template_hooks,
};
use curvebook_palette::{ColormapId, CvdKind, MarkerFillMode};
use curvebook_tools::SelectionQuickStats;
use curvebook_ui_egui::dialogs_canvas::{
    ActiveInspector, AnalyzeDuplicateChoice, CommandOrigin, CommandPaletteState, ResultSheetViewState, VariableRoleFilter, variable_role_badge,
    variable_role_color,
};

fn build_project() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Biochem Panel").unwrap();

    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 6).unwrap();
    xy.data_sets[0].title = "10.5".into();
    xy.data_sets[1].title = "Dose B".into();
    let mut ds_xy = DataSheet::new("data-xy", "Dose Response", TableArchetype::Xy(xy)).unwrap();
    for (r, (x, y)) in [(-8.0, 5.0), (-7.0, 14.0), (-6.0, 48.0), (-5.0, 82.0), (-4.0, 95.0), (-3.0, 98.0)].into_iter().enumerate() {
        ds_xy.set_x_or_time_cell(r, 0, Cell::number(x)).unwrap();
        ds_xy.set_cell(CellCoord::new(r, 0, 0), Cell::number(y)).unwrap();
    }
    doc.add_data_sheet(ds_xy).unwrap();

    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 5).unwrap();
    for (c, (t, vals)) in [("A", &[10.0, 11.2, 9.8, 10.5, 11.0][..]), ("B", &[18.5, 19.2, 20.1, 18.8, 19.6]), ("C", &[11.0, 10.7, 11.5, 10.9, 11.2])]
        .into_iter()
        .enumerate()
    {
        fill_col_values(&mut col.data_sets[c], t, vals);
    }
    doc.add_data_sheet(DataSheet::new("data-col", "Paired Treatment", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut col2 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    for (c, (t, vals)) in [("A", &[5.1, 5.4, 4.9, 5.2][..]), ("B", &[9.1, 8.8, 9.4, 9.0]), ("C", &[6.0, 6.2, 5.9, 6.1])].into_iter().enumerate() {
        fill_col_values(&mut col2.data_sets[c], t, vals);
    }
    doc.add_data_sheet(DataSheet::new("data-col2", "Validation Cohort", TableArchetype::Column(col2)).unwrap()).unwrap();

    let mut mv = MultipleVariablesTable::new(4, 5).unwrap();
    for (i, (t, role)) in [
        ("Response", VariableRole::Continuous),
        ("Cohort", VariableRole::Categorical),
        ("SampleID", VariableRole::Label),
        ("LogRatio", VariableRole::Continuous),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[i].title = t.into();
        mv.variables[i].role = role;
    }
    mv.variables[3].set_calculated_formula("log(A)");
    for r in 0..5 {
        mv.variables[0].cells[r] = Cell::number((r as f64 + 1.0) * 10.0);
        mv.variables[1].cells[r] = Cell::text(if r % 2 == 0 { "Ctrl" } else { "Drug" });
        mv.variables[2].cells[r] = Cell::text(format!("S{}", r + 1));
        mv.variables[3].cells[r] = Cell::number(r as f64 + 1.0);
    }
    doc.add_data_sheet(DataSheet::new("data-mv", "Observational Cohort", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new("data-cont", "Responder Counts", TableArchetype::Contingency(ContingencyTable::new(2, 2).unwrap())).unwrap())
        .unwrap();

    let mut info = InfoSheet::new_preseeded("info-1", "Lab Protocol").unwrap();
    info.constants.push(InfoConstant::new("Control_EC50", ConstantValue::Number(12.5), Some("nM".into())).unwrap());
    info.notes_markdown = "Assay incubated at 37 C for 30 min.".into();
    doc.add_info_sheet(info).unwrap();

    let anova_kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::TukeyHsd,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..Default::default()
    });
    let mut res = ResultSheet::new(AnalysisSpec::new("res-anova", "data-col", anova_kind).unwrap()).unwrap();
    res.status = ResultStatus::UpToDate;
    res.tabs = vec![
        make_result_tab(
            "summary",
            "ANOVA Summary",
            ResultTabKind::AnovaTable,
            &["Value"],
            &["P value", "95% CI"],
            vec![
                vec![ResultCell::PValue { raw: 0.0023, formatted: "0.0023".into(), stars: "**".into() }],
                vec![ResultCell::ConfidenceInterval { lower: CiBound::Finite(4.2), upper: CiBound::Open }],
            ],
        ),
        make_result_tab(
            "comparisons",
            "Multiple Comparisons",
            ResultTabKind::MultipleComparisons,
            &["Adj. P"],
            &["Ctrl vs Treated"],
            vec![vec![ResultCell::Number { value: 0.0041, prefix: None, units: None }]],
        ),
    ]
    .into();
    res.scalars.push(ResultScalarEntry { key: "EC50".into(), data_set_index: Some(0), value: 18.75, units: Some("nM".into()) });
    res.pairwise_comparisons = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: "Control".into(),
            label_b: "Treated".into(),
            estimate_diff: Some(8.4),
            raw_p_or_q: 0.0041,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 1,
            group_b: 2,
            label_a: "Treated".into(),
            label_b: "Washout".into(),
            estimate_diff: Some(1.1),
            raw_p_or_q: 0.48,
            is_fdr_q: false,
            significant: false,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
    ];
    res.checklist = vec![
        ChecklistItem {
            assumption: "Normality of residuals (Shapiro-Wilk)".into(),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some("W = 0.97, p = 0.62".into()),
            explanation: "Consistent with Gaussian.".into(),
            remediation: None,
        },
        ChecklistItem {
            assumption: "Equal variances (Brown-Forsythe)".into(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some("p = 0.041".into()),
            explanation: "Consider Welch ANOVA.".into(),
            remediation: Some(RemediationKind::WelchAnova),
        },
    ];
    doc.add_result_sheet(res).unwrap();
    doc.add_result_sheet(
        ResultSheet::new(
            AnalysisSpec::new(
                "res-fit",
                "data-xy",
                AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();

    doc.add_graph_sheet(GraphSheet::new_uninitialized_for_data("graph-col", doc.data_sheet(&"data-col".into()).unwrap()).unwrap()).unwrap();
    let mut g_donor = GraphSheet::new_uninitialized_for_data("graph-donor", doc.data_sheet(&"data-xy".into()).unwrap()).unwrap();
    g_donor.initialized = true;
    g_donor.title = "Styled Donor".into();
    g_donor.spec.palette = PaletteId::PaulTolVibrant;
    g_donor.spec.legend.bordered = true;
    g_donor.spec.x_axis.stroke_width_pt = 2.0;
    doc.add_graph_sheet(g_donor).unwrap();
    let mut g_mv = GraphSheet::new_uninitialized_for_data("graph-mv", doc.data_sheet(&"data-mv".into()).unwrap()).unwrap();
    g_mv.initialized = true;
    g_mv.spec.kind = GraphKind::MultipleVariables;
    doc.add_graph_sheet(g_mv).unwrap();
    doc.add_layout_sheet(LayoutSheet::new("layout-1", "Figure 1 Composite", LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm)).unwrap())
        .unwrap();
    doc
}

#[test]
fn analyze_dialog_filters_by_table_archetype_search_and_role_badges() {
    let doc = build_project();
    let mut app = UiApp::from_session(Session::from_document(doc.clone()));

    assert!(app.canvas_dialogs.open_analyze_dialog(&doc, &"data-col".into()));
    let compat = app.canvas_dialogs.analyze.compatible_entries();
    assert!(compat.iter().any(|i| i.id == "stats.two_group") && compat.iter().any(|i| i.id == "stats.one_way_anova"));
    assert!(!compat.iter().any(|i| i.id == "stats.survival_km") && !compat.iter().any(|i| i.id == "fit.linear"));

    app.canvas_dialogs.analyze.search_query = "welch".into();
    assert!(!app.canvas_dialogs.analyze.compatible_entries().is_empty() && app.canvas_dialogs.analyze.empty_feedback().is_none());
    app.canvas_dialogs.analyze.search_query = "zzznonexistent".into();
    let empty_msg = app.canvas_dialogs.analyze.empty_feedback().unwrap();
    assert!(app.canvas_dialogs.analyze.compatible_entries().is_empty() && empty_msg.contains("zzznonexistent") && empty_msg.contains("Column"));

    assert!(app.canvas_dialogs.open_analyze_dialog(&doc, &"data-mv".into()));
    assert_eq!(app.canvas_dialogs.analyze.variable_candidates.len(), 4);
    app.canvas_dialogs.analyze.role_filter = VariableRoleFilter::NumericForModeling;
    let num = app.canvas_dialogs.analyze.filtered_variables();
    assert_eq!(num.len(), 2);
    assert!(num.iter().all(|v| matches!(v.role, VariableRole::Continuous | VariableRole::Calculated)));
    app.canvas_dialogs.analyze.role_filter = VariableRoleFilter::CategoricalOnly;
    let cat = app.canvas_dialogs.analyze.filtered_variables();
    assert_eq!((cat.len(), cat[0].title.as_str()), (1, "Cohort"));

    for (role, badge) in
        [(VariableRole::Continuous, "NUM"), (VariableRole::Categorical, "CAT"), (VariableRole::Label, "LBL"), (VariableRole::Calculated, "FX=")]
    {
        assert_eq!(variable_role_badge(role), badge);
    }
    let light = UiThemeSpec::light();
    assert_ne!(variable_role_color(VariableRole::Continuous, &light), variable_role_color(VariableRole::Categorical, &light));

    app.canvas_dialogs.analyze.selected_entry_id = Some("stats.glm".into());
    app.canvas_dialogs.analyze.set_response_column(0);
    assert!(
        matches!(app.canvas_dialogs.analyze.build_analysis_kind().unwrap(), AnalysisKind::GeneralizedLinearModel(glm) if glm.response_column == 0 && !glm.predictor_columns.contains(&2))
    );
}

#[test]
fn result_viewer_checklist_and_constant_hook_picker_work() {
    let doc = build_project();
    let mut app = UiApp::from_session(Session::from_document(doc.clone()));

    app.canvas_dialogs.on_sheet_selected(&doc, &"res-anova".into());
    assert_eq!(app.canvas_dialogs.active_inspector, ActiveInspector::ResultDetails);
    let res = doc.result_sheet(&"res-anova".into()).unwrap();
    assert!(app.canvas_dialogs.result_view.select_tab_by_id(res, "comparisons"));
    assert_eq!(app.canvas_dialogs.result_view.active_tab(res).map(|t| t.id.as_str()), Some("comparisons"));
    assert_eq!(ResultSheetViewState::checklist_summary_counts(res), (1, 0, 1));
    app.canvas_dialogs.result_view.checklist_filter = curvebook_ui_egui::dialogs_canvas::ChecklistSeverityFilter::WarningsAndViolations;
    assert_eq!(app.canvas_dialogs.result_view.visible_checklist(res).len(), 1);
    assert_eq!(
        ResultSheetViewState::format_result_cell(
            &ResultCell::ConfidenceInterval { lower: CiBound::Finite(4.2), upper: CiBound::Open },
            PValueFormat::Apa
        ),
        "[4.2, unbounded]"
    );

    app.canvas_dialogs.open_hook_picker(&doc, &"graph-donor".into(), Some("Bottom".into()));
    app.canvas_dialogs.hook_picker.search_query = "EC50".into();
    let hits = app.canvas_dialogs.hook_picker.filtered_options();
    assert!(hits.len() >= 2);
    for opt in &hits {
        if opt.template_token.starts_with("{{info:") || opt.template_token.starts_with("{{result:") {
            assert_eq!(extract_template_hooks(&opt.template_token).len(), 1);
        }
    }
    let hook = app.canvas_dialogs.hook_picker.commit_intent().unwrap();
    assert_eq!((hook.command_id.as_str(), hook.params["sheet_id"].as_str()), ("graph.addAnnotation", Some("graph-donor")));
    assert!(hook.params["text"].as_str().is_some_and(|t| t.starts_with("{{")));
}

#[test]
fn engine_command_round_trips_for_analysis_and_constant_hook_dialogs() {
    let mut app = UiApp::from_session(Session::from_document(build_project()));
    app.execute_command("analyze.run", json!({})).unwrap();

    // 1. Analyze -> Create New (`analysis.run`)
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &"data-xy".into()));
    app.canvas_dialogs.analyze.selected_entry_id = Some("stats.descriptive".into());
    let create = app.canvas_dialogs.analyze.build_create_new_intent().unwrap();
    assert_eq!(create.command_id, "analysis.run");
    let before = app.document().result_sheets.len();
    app.execute_command(&create.command_id, create.params).unwrap();
    assert_eq!(app.document().result_sheets.len(), before + 1);

    // 2. DuplicateAnalysisPrompt -> ModifyExisting & CreateNew
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &"data-col".into()));
    app.canvas_dialogs.analyze.selected_entry_id = Some("stats.one_way_anova".into());
    assert!(app.canvas_dialogs.submit_analyze_or_prompt(&snap).is_none());
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }));
    assert_eq!(app.canvas_dialogs.analyze.resolve_duplicate_choice(&AnalyzeDuplicateChoice::CreateNew).unwrap().command_id, "analysis.run");
    let modi = app.canvas_dialogs.analyze.resolve_duplicate_choice(&AnalyzeDuplicateChoice::ModifyExisting("res-anova".into())).unwrap();
    assert_eq!((modi.command_id.as_str(), modi.params["sheet_id"].as_str()), ("analysis.updateParams", Some("res-anova")));
    app.execute_command(&modi.command_id, modi.params).unwrap();

    // 3. EditAnalysisParameters (Cmd+T) auto-title / custom title & commit
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&snap, &"res-anova".into()));
    assert_eq!(app.canvas_dialogs.edit_params.preview_title(), Some("RM one-way ANOVA"));
    let mut rm_spec = OneWayAnovaSpec { method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }, ..Default::default() };
    assert!(app.canvas_dialogs.edit_params.set_kind(AnalysisKind::OneWayAnova(rm_spec.clone())));
    assert_eq!(app.canvas_dialogs.edit_params.preview_title(), Some("RM one-way ANOVA"));
    app.canvas_dialogs.edit_params.set_custom_title(Some("RM Assay Title".into())).unwrap();
    rm_spec.method = OneWayMethod::KruskalWallis;
    assert!(app.canvas_dialogs.edit_params.set_kind(AnalysisKind::OneWayAnova(rm_spec)));
    assert_eq!(app.canvas_dialogs.edit_params.preview_title(), Some("RM Assay Title"));
    let edit = app.canvas_dialogs.edit_params.commit_intent().unwrap();
    app.execute_command(&edit.command_id, edit.params).unwrap();
    assert_eq!(app.document().result_sheet(&"res-anova".into()).unwrap().analysis.effective_title(), "RM Assay Title");

    // 4. ChangeDataAnalyzed compatibility check + retarget
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_change_data_analyzed(&snap, &"res-anova".into()));
    assert!(app.canvas_dialogs.change_data.select_target(&"data-cont".into()).is_err());
    assert!(app.canvas_dialogs.change_data.select_target(&"data-mv".into()).is_ok());
    app.canvas_dialogs.change_data.select_target(&"data-col2".into()).unwrap();
    let ret = app.canvas_dialogs.change_data.commit_intent().unwrap();
    assert_eq!(ret.command_id, "analysis.retargetData");
    app.execute_command(&ret.command_id, ret.params).unwrap();
    assert_eq!(app.document().result_sheet(&"res-anova".into()).unwrap().analysis.source_sheet_id, Some("data-col2".into()));

    // 5. ConstantHookPicker -> HookedConstant, graph.addAnnotation, layout.addPanel
    let snap = app.document().clone();
    app.canvas_dialogs.open_hook_picker(&snap, &"res-fit".into(), Some("Bottom".into()));
    let fh = app.canvas_dialogs.hook_picker.commit_intent().unwrap();
    app.execute_command(&fh.command_id, fh.params).unwrap();
    assert!(
        matches!(&app.document().result_sheet(&"res-fit".into()).unwrap().analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.parameter_rules.iter().any(|r| r.name == "Bottom" && matches!(r.scope, ParameterScope::HookedConstant(HookSource::InfoConstant { .. }))))
    );

    app.canvas_dialogs.open_hook_picker(&snap, &"graph-donor".into(), None);
    let gh = app.canvas_dialogs.hook_picker.commit_intent().unwrap();
    app.execute_command(&gh.command_id, gh.params).unwrap();
    assert!(app.document().graph_sheet(&"graph-donor".into()).unwrap().spec.annotations.iter().any(|a| matches!(a, GraphAnnotation::TextBox { .. })));

    app.canvas_dialogs.open_hook_picker(&snap, &"layout-1".into(), None);
    let lh = app.canvas_dialogs.hook_picker.commit_intent().unwrap();
    app.execute_command(&lh.command_id, lh.params).unwrap();
    assert!(app.document().layout_sheet(&"layout-1".into()).unwrap().spec.items.iter().any(|i| matches!(i, LayoutItem::TextCallout { .. })));
}

#[test]
fn engine_command_round_trips_for_graph_and_layout_inspectors() {
    let mut app = UiApp::from_session(Session::from_document(build_project()));
    app.execute_command("analyze.run", json!({})).unwrap();

    // 1. First-visit ChangeGraphType recommends Before-After first & initializes graph
    let snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&snap, &"graph-col".into());
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::ChangeGraphType { graph_sheet_id: "graph-col".into() });
    assert_eq!(app.canvas_dialogs.change_graph_type.recommended_options().first().map(|o| o.id), Some("col.before_after"));
    let kind_i = app.canvas_dialogs.change_graph_type.commit_intent().unwrap();
    app.execute_command(&kind_i.command_id, kind_i.params).unwrap();
    assert!(app.document().graph_sheet(&"graph-col".into()).unwrap().initialized);

    // 2. PairwiseComparisons brackets + CLD enable/disable
    let snap = app.document().clone();
    app.canvas_dialogs.pairwise.sync_from_graph(snap.graph_sheet(&"graph-col".into()).unwrap(), &snap);
    assert!(app.canvas_dialogs.pairwise.auto_add_from_analysis(&snap) >= 1);
    let cmp_i = app.canvas_dialogs.pairwise.commit_intent().unwrap();
    app.execute_command(&cmp_i.command_id, cmp_i.params).unwrap();
    assert!(!app.document().graph_sheet(&"graph-col".into()).unwrap().spec.comparisons.is_empty());

    app.canvas_dialogs.pairwise.toggle_cld_enabled();
    let cld_i = app.canvas_dialogs.pairwise.cld_commit_intent().unwrap();
    assert_eq!(cld_i.command_id, "graph.setCompactLetterDisplay");
    app.execute_command(&cld_i.command_id, cld_i.params).unwrap();
    let g_cld = app.document().graph_sheet(&"graph-col".into()).unwrap();
    assert!(g_cld.spec.compact_letter_display.is_some() && g_cld.spec.pairwise_display_mode != curvebook_doc::PairwiseDisplayMode::BracketsOnly);

    let snap2 = app.document().clone();
    app.canvas_dialogs.pairwise.sync_from_graph(snap2.graph_sheet(&"graph-col".into()).unwrap(), &snap2);
    assert!(app.canvas_dialogs.pairwise.cld_enabled);
    app.canvas_dialogs.pairwise.toggle_cld_enabled();
    let dis_i = app.canvas_dialogs.pairwise.cld_commit_intent().unwrap();
    app.execute_command(&dis_i.command_id, dis_i.params).unwrap();
    assert!(app.document().graph_sheet(&"graph-col".into()).unwrap().spec.compact_letter_display.is_none());

    // 3. Graph formatting + CVD preview + dashed error bars via engine commands
    let snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&snap, &"graph-donor".into());
    assert_ne!(
        curvebook_palette::simulate_cvd(PaletteId::PaulTolHighContrast.color_at(0), CvdKind::Deuteranopia, 1.0),
        PaletteId::PaulTolHighContrast.color_at(0)
    );
    app.execute_command(
        "graph.setSpec",
        json!({
            "sheet_id": "graph-donor",
            "palette": PaletteId::PaulTolHighContrast,
            "frame_preset": FramePreset::PlainBoxed,
            "legend": { "visible": true, "bordered": false }
        }),
    )
    .unwrap();
    app.execute_command(
        "graph.setSeries",
        json!({
            "sheet_id": "graph-donor",
            "series_index": 0,
            "marker": { "size_pt": 8.0, "fill_mode": MarkerFillMode::Open },
            "connecting_line": { "dash_style": LineDashStyle::Dotted },
            "y_error_bars": { "metric": "sd", "dash_style": LineDashStyle::Dashed }
        }),
    )
    .unwrap();
    let donor = app.document().graph_sheet(&"graph-donor".into()).unwrap();
    assert_eq!(
        (donor.spec.palette, donor.spec.frame_preset, donor.spec.legend.bordered),
        (PaletteId::PaulTolHighContrast, FramePreset::PlainBoxed, false)
    );

    // 4. Broken Y + Y2 dual axis + invalid bounds guard via Graph Inspector / engine
    app.execute_command(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-donor",
            "axis": "y",
            "segments": [
                { "min": 0.0, "max": 10.0, "scale": "linear", "length_share": 1.0 },
                { "min": 50.0, "max": 500.0, "scale": "log10", "length_share": 1.0 }
            ]
        }),
    )
    .unwrap();
    assert_eq!(app.document().graph_sheet(&"graph-donor".into()).unwrap().spec.y_axis.segments.len(), 2);
    assert!(
        app.execute_command(
            "graph.setAxes",
            json!({ "sheet_id": "graph-donor", "axis": "y", "segments": [{ "min": 20.0, "max": 10.0, "scale": "linear" }] })
        )
        .is_err()
    );
    app.execute_command(
        "graph.setAxes",
        json!({ "sheet_id": "graph-donor", "axis": "y2", "title": "Secondary Y", "frame_preset": FramePreset::DualYSecondaryRight }),
    )
    .unwrap();
    assert!(app.document().graph_sheet(&"graph-donor".into()).unwrap().spec.y2_axis.is_some());
}

#[test]
fn engine_command_round_trips_for_bubble_style_and_layout_inspectors() {
    let mut app = UiApp::from_session(Session::from_document(build_project()));
    app.execute_command("analyze.run", json!({})).unwrap();

    // 5. BubblePlot 5-channel inspector (direct `apply_to_spec` + live engine round-trip)
    let snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&snap, &"graph-mv".into());
    assert_eq!(app.canvas_dialogs.active_inspector, ActiveInspector::BubblePlot);
    app.canvas_dialogs.bubble_plot.set_color_continuous(0, ColormapId::Viridis, Some((0.0, 100.0)));
    app.canvas_dialogs.bubble_plot.set_size_variable(3, 3.0, 12.0);
    app.canvas_dialogs.bubble_plot.label_column = Some(2);
    app.canvas_dialogs.bubble_plot.show_convex_hulls = true;
    let mut local_spec = snap.graph_sheet(&"graph-mv".into()).unwrap().spec.clone();
    app.canvas_dialogs.bubble_plot.apply_to_spec(&mut local_spec);
    assert!(local_spec.multivariate.as_ref().is_some_and(|m| m.label_column == Some(2) && m.show_convex_hulls));
    let mv_i = app.canvas_dialogs.bubble_plot.commit_intent().unwrap();
    app.execute_command(&mv_i.command_id, mv_i.params).unwrap();
    let mv_enc = app.document().graph_sheet(&"graph-mv".into()).unwrap().spec.multivariate.as_ref().unwrap();
    assert!(matches!(mv_enc.color, ColorChannelMapping::Continuous { .. }) && matches!(mv_enc.size, SizeChannelMapping::Variable { .. }));
    assert_eq!((mv_enc.label_column, mv_enc.show_convex_hulls), (Some(2), true));

    // 6. ApplyStyleFrom preserves data bindings
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_apply_style_from(&snap, &"graph-col".into()));
    let preview = app.canvas_dialogs.apply_style.preview_applied_spec(&snap).unwrap();
    assert_eq!((preview.primary_source_sheet_id.as_str(), preview.palette, preview.legend.bordered), ("data-col", PaletteId::PaulTolVibrant, true));
    let st_i = app.canvas_dialogs.apply_style.commit_intent().unwrap();
    app.execute_command(&st_i.command_id, st_i.params).unwrap();
    let restyled = app.document().graph_sheet(&"graph-col".into()).unwrap();
    assert_eq!((restyled.spec.primary_source_sheet_id.as_str(), restyled.spec.palette), ("data-col", PaletteId::PaulTolVibrant));

    // 7. PageLayoutComposer grid + badges + callout
    let snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&snap, &"layout-1".into());
    assert_eq!(app.canvas_dialogs.active_inspector, ActiveInspector::PageLayout);
    app.canvas_dialogs.page_layout.panel_badges = PanelBadgeStyle::UpperCaseLetters;
    app.canvas_dialogs.page_layout.arrange_grid(&["graph-col".into(), "graph-donor".into()], 12.0, 8.0);
    app.canvas_dialogs.page_layout.add_text_callout("Mean = {{result:res-anova:0:R2}}".into(), RectPt::new(12.0, 200.0, 180.0, 24.0), 10.0);
    let li = app.canvas_dialogs.page_layout.commit_intents();
    assert_eq!((li.len(), li[0].command_id.as_str(), li[1].command_id.as_str()), (2, "layout.setSpec", "layout.alignOrigins"));
    for i in li {
        app.execute_command(&i.command_id, i.params).unwrap();
    }
    let layout = app.document().layout_sheet(&"layout-1".into()).unwrap();
    assert!(layout.spec.panel_badges == PanelBadgeStyle::UpperCaseLetters && layout.spec.align_plot_origins && layout.spec.items.len() >= 3);
}

#[test]
fn command_palette_fuzzy_matches_engine_and_ui_commands() {
    let mut palette = CommandPaletteState::default();
    palette.open();
    let all = palette.matches();
    assert!(all.iter().any(|c| c.origin == CommandOrigin::Engine) && all.iter().any(|c| c.origin == CommandOrigin::Ui));

    for (q, top, also_present, activate) in [
        ("fitSheet", "ui.zoom.fitSheet", None, None),
        ("exppng", "export.png", Some("graph.exportPng"), Some("export.png")),
        ("graphexppng", "graph.exportPng", None, Some("graph.exportPng")),
    ] {
        palette.query = q.into();
        let hits = palette.matches();
        assert_eq!(hits.first().map(|c| c.id), Some(top));
        if let Some(id) = also_present {
            assert!(hits.iter().any(|c| c.id == id));
        }
        if let Some(cmd) = activate {
            assert_eq!(palette.activate_selected().unwrap().command_id, cmd);
        }
    }
}

#[test]
fn deterministic_workspace_screenshots_png_and_ui_regions() {
    let doc = build_project();
    let mut app = UiApp::from_session(Session::from_document(doc.clone()));
    app.theme = UiThemeSpec::light();
    app.nav.navigator_open = true;
    app.nav.inspector_open = true;
    app.canvas_dialogs.status_banner = Some("Visual Check Ready".into());
    let target = RenderTargetSpec { width_px: 800, height_px: 520, dpi: 150 };

    app.execute_command("sheet.select", json!({ "sheet_id": "graph-donor" })).unwrap();
    app.sync_views();
    app.canvas_dialogs.on_sheet_selected(&doc, &"graph-donor".into());
    app.canvas_dialogs.open_command_palette();

    let (png_a, _, _) = app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow).unwrap();
    let (png_b, _, _) = app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow).unwrap();
    assert_eq!(png_a, png_b);
    assert_valid_png_with_dimensions(&png_a, 800, 520);

    let img = app.render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).unwrap();
    let layout = measure_egui_regions_for_target(&app, target);
    for r in [layout.toolbar, layout.navigator, layout.canvas, layout.inspector, layout.status_bar, layout.modal_overlay.expect("modal")] {
        assert!(region_distinct_colors(&img.rgba, img.width_px, r, 8) >= 2, "blank region {r:?}");
    }

    app.canvas_dialogs.close_dialog();
    for (sheet, theme) in [
        ("data-xy", UiThemeSpec::dark()),
        ("res-anova", UiThemeSpec::dark()),
        ("layout-1", UiThemeSpec::dark()),
        ("layout-1", UiThemeSpec::high_contrast()),
    ] {
        app.theme = theme;
        app.execute_command("sheet.select", json!({ "sheet_id": sheet })).unwrap();
        if sheet == "data-xy" {
            app.grid.tool.select_single(GridCellCoord::new(0, 0, 0));
            app.grid.quick_stats = doc
                .data_sheet(&"data-xy".into())
                .map(|ds| SelectionQuickStats::from_data_sheet(ds, GridCellCoord::new(0, 0, 0), GridCellCoord::new(1, 0, 0)));
        }
        app.sync_views();
        app.canvas_dialogs.on_sheet_selected(&doc, &sheet.into());
        let (png, _, _) = app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow).unwrap();
        assert_valid_png_with_dimensions(&png, 800, 520);
    }
    let hc_img = app.render_egui_shell_rgba(target, ScreenshotRegionTarget::FullWindow).unwrap();
    let hc_layout = measure_egui_regions_for_target(&app, target);
    for r in [hc_layout.toolbar, hc_layout.navigator, hc_layout.canvas, hc_layout.inspector, hc_layout.status_bar] {
        assert!(region_distinct_colors(&hc_img.rgba, hc_img.width_px, r, 8) >= 2);
    }

    let mut live_app = UiApp::new();
    live_app.execute_command("sheet.createData", json!({ "sheet_id": "live-1", "title": "Live Assay" })).unwrap();
    live_app.execute_command("table.setCell", json!({ "sheet_id": "live-1", "row": 0, "col": 0, "value": 42.5 })).unwrap();
    live_app.execute_command("analyze.run", json!({})).unwrap();
    assert!(live_app.document().data_sheet(&"live-1".into()).is_some());
    let (live_png, _, _) = live_app
        .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 640, height_px: 400, dpi: 150 }, ScreenshotRegionTarget::FullWindow)
        .unwrap();
    assert_valid_png_with_dimensions(&live_png, 640, 400);
}

#[test]
fn pairwise_bracket_eligibility_rejects_subset_and_stacked_and_non_category() {
    use curvebook_doc::{GroupedArrangement, GroupedTable, SheetId, SubcolumnMode};
    use curvebook_ui_egui::dialogs_canvas::{
        PairwiseComparisonsState, graph_supports_pairwise_result, resolve_bracket_target_graphs, resolve_compatible_pairwise_results,
    };

    let mut doc = build_project();
    let col_ds = doc.data_sheet(&SheetId::new("data-col")).unwrap().clone();

    // Same-source graph plotting only a subset of datasets ([0, 2], omitting group 1 "Treated").
    let mut g_subset = GraphSheet::new_uninitialized_for_data("graph-col-subset", &col_ds).unwrap();
    g_subset.initialized = true;
    g_subset.spec.series.retain(|s| s.data_set_index != 1);
    doc.add_graph_sheet(g_subset).unwrap();

    // Stacked Grouped graph on a Grouped table with a pairwise result.
    let grp_tbl = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
    let grp_ds = DataSheet::new("data-grp", "Grouped Data", TableArchetype::Grouped(grp_tbl)).unwrap();
    let mut g_stacked = GraphSheet::new_uninitialized_for_data("graph-grp-stacked", &grp_ds).unwrap();
    g_stacked.initialized = true;
    g_stacked.spec.grouped_arrangement = GroupedArrangement::Stacked;
    let mut g_interleaved = GraphSheet::new_uninitialized_for_data("graph-grp-interleaved", &grp_ds).unwrap();
    g_interleaved.initialized = true;
    g_interleaved.spec.grouped_arrangement = GroupedArrangement::Interleaved;
    let mut r_grp =
        ResultSheet::new(AnalysisSpec::new("res-grp-anova", "data-grp", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap()).unwrap();
    r_grp.status = ResultStatus::UpToDate;
    r_grp.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: "A:Row 1".into(),
        label_b: "B:Row 1".into(),
        estimate_diff: Some(4.0),
        raw_p_or_q: 0.01,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    doc.add_data_sheet(grp_ds).unwrap();
    doc.add_graph_sheet(g_stacked).unwrap();
    doc.add_graph_sheet(g_interleaved).unwrap();
    doc.add_result_sheet(r_grp).unwrap();

    let rs_col = doc.result_sheet(&SheetId::new("res-anova")).unwrap();
    let gs_full = doc.graph_sheet(&SheetId::new("graph-col")).unwrap();
    let gs_sub = doc.graph_sheet(&SheetId::new("graph-col-subset")).unwrap();
    let gs_xy = doc.graph_sheet(&SheetId::new("graph-donor")).unwrap();

    assert!(graph_supports_pairwise_result(&doc, gs_full, rs_col));
    assert!(!graph_supports_pairwise_result(&doc, gs_sub, rs_col), "same-source graph missing a compared group must be rejected");
    assert!(!graph_supports_pairwise_result(&doc, gs_xy, rs_col), "XY graph must be rejected");

    assert_eq!(resolve_compatible_pairwise_results(&doc, gs_full), vec![SheetId::new("res-anova")]);
    assert!(resolve_compatible_pairwise_results(&doc, gs_sub).is_empty(), "subset graph must not fall back to incompatible results");
    assert_eq!(resolve_bracket_target_graphs(&doc, rs_col), vec![SheetId::new("graph-col")]);

    let mut pw_sub = PairwiseComparisonsState::default();
    pw_sub.sync_from_graph(gs_sub, &doc);
    assert!(pw_sub.available_result_ids.is_empty());

    let rs_grp = doc.result_sheet(&SheetId::new("res-grp-anova")).unwrap();
    let gs_stacked = doc.graph_sheet(&SheetId::new("graph-grp-stacked")).unwrap();
    let gs_inter = doc.graph_sheet(&SheetId::new("graph-grp-interleaved")).unwrap();
    assert!(!graph_supports_pairwise_result(&doc, gs_stacked, rs_grp), "Stacked Grouped graph must be rejected");
    assert!(graph_supports_pairwise_result(&doc, gs_inter, rs_grp), "Interleaved Grouped graph must be accepted");
    assert_eq!(resolve_bracket_target_graphs(&doc, rs_grp), vec![SheetId::new("graph-grp-interleaved")]);
}

#[test]
fn pairwise_one_click_cld_undo_repeat_style_and_zero_sig_prompt() {
    use curvebook_doc::{BracketLabelMode, BracketStyle, CompactLetterDisplaySpec, PairwiseDisplayMode, SheetId};
    use curvebook_engine::Session;
    use curvebook_ui_egui::interaction::ViewportMetrics;

    let metrics = ViewportMetrics::new(1440.0, 900.0, 1.0);
    let mut doc = build_project();
    let graph_id = SheetId::new("graph-col");
    let res_id = SheetId::new("res-anova");
    {
        let gs = doc.graph_sheet_mut(&graph_id).unwrap();
        gs.initialized = true;
        gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
        gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(res_id.clone()));
    }
    doc.active_sheet_id = Some(res_id.clone());

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.egui_views.trailing_collapsed_rail = false;
    let mut h = crate::human_wf_common::EguiWfHarness::from_app(app, metrics);

    // (a) CLD-only promotion + bracket add from ResultSheet link bar reverses in ONE Undo.
    h.click("result.add_brackets_to_graph").unwrap();
    assert_eq!(h.app().document().active_sheet_id.as_ref(), Some(&graph_id));
    {
        let gs = h.app().document().graph_sheet(&graph_id).unwrap();
        assert_eq!(gs.spec.pairwise_display_mode, PairwiseDisplayMode::BracketsAndCompactLetterDisplay);
        assert_eq!(gs.spec.comparisons.len(), 2);
        assert_eq!((gs.spec.comparisons[0].group_a, gs.spec.comparisons[0].group_b), (0, 1));
        assert_eq!(gs.spec.comparisons[0].label_mode, BracketLabelMode::NumericPOrQ);
    }
    h.app_mut().execute_command("edit.undo", json!({})).unwrap();
    h.driver.run_settled();
    {
        let gs = h.app().document().graph_sheet(&graph_id).unwrap();
        assert_eq!(gs.spec.pairwise_display_mode, PairwiseDisplayMode::CompactLetterDisplayOnly);
        assert!(gs.spec.comparisons.is_empty(), "one Undo must reverse both CLD promotion and bracket add");
    }

    // (b) Repeat-click from Annotations tab preserves existing bracket style and avoids duplicates.
    h.app_mut()
        .execute_command(
            "graph.addComparisonBrackets",
            json!({
                "sheet_id": graph_id.as_str(),
                "result_sheet_id": res_id.as_str(),
                "significant_only": true,
                "style": "curly_brace",
                "label_mode": "p_value",
                "stroke_width_pt": 2.2,
                "font_size_pt": 11.0,
                "bracket_step_pt": 16.0
            }),
        )
        .unwrap();
    h.app_mut().execute_command("sheet.select", json!({ "sheet_id": graph_id.as_str() })).unwrap();
    h.driver.run_settled();
    h.click("inspector.graph.tab.annotations").unwrap();
    h.click("inspector.graph.auto_add_brackets").unwrap();
    h.click("inspector.graph.auto_add_brackets").unwrap();
    {
        let gs = h.app().document().graph_sheet(&graph_id).unwrap();
        assert_eq!(gs.spec.comparisons.len(), 2, "repeated clicks must not pile up duplicate brackets");
        let b = &gs.spec.comparisons[0];
        assert_eq!(b.style, BracketStyle::CurlyBrace);
        assert_eq!(b.label_mode, BracketLabelMode::NumericPOrQ);
        assert!((b.stroke_width_pt - 2.2).abs() < 1e-6);
        assert!((b.font_size_pt - 11.0).abs() < 1e-6);
        assert_eq!(b.bracket_step_pt, Some(16.0));
    }

    // (c) Zero-significant-pairs adds all pairs immediately with NumericPOrQ labels (no dead-end prompt).
    let mut doc_ns = build_project();
    doc_ns.graph_sheet_mut(&graph_id).unwrap().initialized = true;
    for cmp in &mut doc_ns.result_sheet_mut(&res_id).unwrap().pairwise_comparisons {
        cmp.significant = false;
    }
    doc_ns.active_sheet_id = Some(res_id.clone());
    let mut app_ns = UiApp::from_session(Session::from_document(doc_ns));
    app_ns.egui_views.trailing_collapsed_rail = false;
    let mut h_ns = crate::human_wf_common::EguiWfHarness::from_app(app_ns, metrics);

    // Result link bar: clicking Add Brackets to Graph immediately adds all pairs with numeric labels.
    h_ns.click("result.add_brackets_to_graph").unwrap();
    assert_eq!(h_ns.app().document().active_sheet_id.as_ref(), Some(&graph_id));
    {
        let gs = h_ns.app().document().graph_sheet(&graph_id).unwrap();
        assert_eq!(gs.spec.comparisons.len(), 2);
        assert!(gs.spec.comparisons.iter().all(|b| !b.hide_if_non_significant));
        assert!(gs.spec.comparisons.iter().all(|b| b.label_mode == BracketLabelMode::NumericPOrQ));
    }

    // Annotations tab: clear brackets, click Auto-Add Brackets -> adds all pairs immediately.
    h_ns.app_mut().execute_command("graph.setSpec", json!({ "sheet_id": graph_id.as_str(), "comparisons": [] })).unwrap();
    h_ns.driver.run_settled();
    h_ns.click("inspector.graph.tab.annotations").unwrap();
    h_ns.click("inspector.graph.auto_add_brackets").unwrap();
    {
        let gs = h_ns.app().document().graph_sheet(&graph_id).unwrap();
        assert_eq!(gs.spec.comparisons.len(), 2);
        assert!(gs.spec.comparisons.iter().all(|b| !b.hide_if_non_significant));
        assert!(gs.spec.comparisons.iter().all(|b| b.label_mode == BracketLabelMode::NumericPOrQ));
    }
}

#[test]
fn export_pptx_and_docx_modal_predicates_gate_ok_on_selection() {
    use curvebook_doc::{ErrorCode, SheetId};
    use curvebook_ui_egui::egui_shell::{PendingUiIntents, UiIntent};
    use curvebook_ui_egui::modal_predicates::evaluate_dialog_button;

    let mut doc = build_project();
    // Mark all result sheets Failed so we also cover the failed-only `.docx` case.
    for rs in &mut doc.result_sheets {
        rs.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("synthetic failure") };
    }
    let mut app = UiApp::from_session(Session::from_document(doc));

    // 1. ExportPptx: enabled with default selection, disabled when selection is cleared.
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_export_pptx_for_doc(&doc_snap, &[]));
    assert!(evaluate_dialog_button(&app.canvas_dialogs, app.document(), "ok").is_some_and(|e| e.enabled));
    assert!(evaluate_dialog_button(&app.canvas_dialogs, app.document(), "cancel").is_some_and(|e| e.enabled));

    app.canvas_dialogs.export_pptx.selected_sheet_ids.clear();
    let pptx_disabled = evaluate_dialog_button(&app.canvas_dialogs, app.document(), "ok").expect("pptx ok button");
    assert!(!pptx_disabled.enabled);
    assert!(pptx_disabled.disabled_reason.is_some());
    let mut pptx_intents = PendingUiIntents::new();
    pptx_intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    let pptx_err = pptx_intents.commit_if_settled(&mut app, false).expect_err("empty pptx selection must fail Conflict");
    assert_eq!(pptx_err.code, ErrorCode::Conflict);
    assert_eq!(pptx_err.details.as_ref().and_then(|d| d.get("disabled")), Some(&json!(true)));
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExportPptx));

    // 2. ExportDocx: disabled when all figures/results deselected (even with include_methods=true on Failed-only results).
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_export_docx_for_doc(&doc_snap));
    assert!(evaluate_dialog_button(&app.canvas_dialogs, app.document(), "ok").is_some_and(|e| e.enabled));

    app.canvas_dialogs.export_docx.selected_figure_ids.clear();
    app.canvas_dialogs.export_docx.selected_result_ids.clear();
    app.canvas_dialogs.export_docx.include_methods = true;
    let docx_disabled = evaluate_dialog_button(&app.canvas_dialogs, app.document(), "ok").expect("docx ok button");
    assert!(!docx_disabled.enabled);
    assert!(docx_disabled.disabled_reason.is_some());
    let mut docx_intents = PendingUiIntents::new();
    docx_intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
    let docx_err = docx_intents.commit_if_settled(&mut app, false).expect_err("empty/failed-only docx selection must fail Conflict");
    assert_eq!(docx_err.code, ErrorCode::Conflict);
    assert_eq!(docx_err.details.as_ref().and_then(|d| d.get("disabled")), Some(&json!(true)));
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExportDocx));

    // Re-selecting a valid graph figure re-enables ExportDocx OK.
    let first_graph: SheetId = app.document().graph_sheets[0].id.clone();
    app.canvas_dialogs.export_docx.selected_figure_ids.push(first_graph);
    assert!(evaluate_dialog_button(&app.canvas_dialogs, app.document(), "ok").is_some_and(|e| e.enabled));
}

#[test]
fn office_exports_surface_and_clear_figure_export_warnings() {
    use curvebook_ui_egui::{NoticeKey, is_figure_export_command, notice_key_for_command};

    assert!(is_figure_export_command("export.pptx"));
    assert!(is_figure_export_command("export.docx"));
    assert_eq!(notice_key_for_command("export.pptx"), NoticeKey::FigureExport);
    assert_eq!(notice_key_for_command("export.docx"), NoticeKey::FigureExport);

    let mut app = UiApp::new();
    app.surface_figure_export_warnings("export.pptx", &[String::from("Chart image rasterized")]);
    assert!(app.canvas_dialogs.figure_export_warning.as_deref().is_some_and(|w| w.contains("Chart image rasterized")));
    assert_eq!(app.canvas_dialogs.notice.as_ref().and_then(|n| n.key.as_ref()), Some(&NoticeKey::FigureExport));

    // Clean export.docx clears the prior FigureExport banner.
    app.surface_figure_export_warnings("export.docx", &[]);
    assert!(app.canvas_dialogs.figure_export_warning.is_none());
    assert!(app.canvas_dialogs.notice.is_none());

    app.surface_figure_export_warnings("export.docx", &[String::from("Missing glyph fallback")]);
    assert!(app.canvas_dialogs.figure_export_warning.as_deref().is_some_and(|w| w.contains("Missing glyph fallback")));
    assert_eq!(app.canvas_dialogs.notice.as_ref().and_then(|n| n.key.as_ref()), Some(&NoticeKey::FigureExport));

    // Clean export.pptx clears the prior FigureExport banner.
    app.surface_figure_export_warnings("export.pptx", &[]);
    assert!(app.canvas_dialogs.figure_export_warning.is_none());
    assert!(app.canvas_dialogs.notice.is_none());
}

#[test]
fn legacy_pass_and_info_checklists_render_unflagged_in_ui_helpers() {
    use curvebook_ui_egui::AssumptionDiagnosticBanner;
    use curvebook_ui_egui::dialogs_canvas::ChecklistSeverityFilter;

    let spec = AnalysisSpec::new("res-legacy-ui", "data-col", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.checklist = vec![
        ChecklistItem {
            assumption: String::from("Legacy normality check"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("W = 0.98, p = 0.74")),
            explanation: String::from("Saved by an earlier release."),
            remediation: None,
        },
        ChecklistItem {
            assumption: String::from("Descriptive summary completed"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("3 column(s)")),
            explanation: String::from("Compensated moments and quantiles computed."),
            remediation: None,
        },
    ];

    let legacy_json = serde_json::to_string(&rs).unwrap().replacen("\"status\":\"Info\"", "\"status\":\"Pass\"", 1);
    let roundtripped: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
    assert_eq!(roundtripped.checklist[0].status, ChecklistStatus::Info);
    assert_eq!(roundtripped.checklist[1].status, ChecklistStatus::Info);
    assert_eq!(ResultSheetViewState::checklist_summary_counts(&roundtripped), (0, 0, 2));
    assert!(
        AssumptionDiagnosticBanner::from_result(&roundtripped).is_none(),
        "legacy Pass and routine Info items must not trigger an assumption warning banner"
    );

    let mut view = ResultSheetViewState { checklist_filter: ChecklistSeverityFilter::WarningsAndViolations, ..Default::default() };
    assert!(view.visible_checklist(&roundtripped).is_empty(), "neither legacy Pass nor Info should be flagged under WarningsAndViolations");
    view.checklist_filter = ChecklistSeverityFilter::All;
    assert_eq!(view.visible_checklist(&roundtripped).len(), 2);
}

#[test]
fn apply_style_modal_live_preview_and_reset_target_overrides_toggle() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ErrorBarSpec, GraphSheet, ProjectDocument, SheetId, TableArchetype};
    use curvebook_palette::PaletteId;

    let mut doc = ProjectDocument::new("ApplyStyleModalTest").unwrap();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    let ds = DataSheet::new("d-1", "Data", TableArchetype::Column(col)).unwrap();
    let mut donor = GraphSheet::new_uninitialized_for_data("g-donor", &ds).unwrap();
    donor.spec.palette = PaletteId::PaulTolVibrant;
    let mut target = GraphSheet::new_uninitialized_for_data("g-target", &ds).unwrap();
    target.spec.series[0].y_error_bars = Some(ErrorBarSpec { stroke_width_pt: Some(0.65), cap_width_pt: Some(2.5), ..ErrorBarSpec::default() });
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(donor).unwrap();
    doc.add_graph_sheet(target).unwrap();
    doc.active_sheet_id = Some(SheetId::new("g-target"));

    let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc.clone()));
    app.sync_views();

    assert!(app.canvas_dialogs.open_apply_style_from(&doc, &SheetId::new("g-target")));
    assert!(!app.canvas_dialogs.apply_style.reset_target_overrides);
    assert!(app.canvas_dialogs.apply_style.preview_preserved_override_count(&doc) >= 1);

    // Live preview preserves explicit target y_error_bars override while reset is unchecked.
    let preview_keep = app.canvas_dialogs.apply_style.preview_applied_spec(&doc).expect("live preview spec");
    assert_eq!(preview_keep.palette, PaletteId::PaulTolVibrant);
    assert_eq!(preview_keep.series[0].y_error_bars.unwrap_or_default().stroke_width_pt, Some(0.65));

    // Clicking `apply_style.reset_target_overrides` in the real rendered modal updates preview and commit_intent.
    let mut driver = crate::common::ShellFixture::driver_for_locale(app, "en", 1.0, 1280.0, 800.0);
    driver.click_widget_id("apply_style.reset_target_overrides").expect("click reset_target_overrides checkbox");
    let st = &driver.state().app.canvas_dialogs.apply_style;
    assert!(st.reset_target_overrides);
    let preview_reset = st.preview_applied_spec(&doc).expect("live preview spec after reset");
    assert_eq!(preview_reset.series[0].y_error_bars.unwrap_or_default().stroke_width_pt, None);

    let intent = st.commit_intent().expect("commit intent");
    assert_eq!(intent.command_id, "graph.applyStyleFrom");
    assert_eq!(intent.params["reset_target_overrides"], json!(true));
}

#[test]
fn cross_file_and_recent_project_donor_modals_cache_metadata_with_zero_per_frame_io_and_a11y() {
    use curvebook_doc::{FramePreset, SheetId};
    use curvebook_engine::Session;
    use curvebook_palette::PaletteId;
    use curvebook_render::RenderTargetSpec;
    use curvebook_ui_egui::ScreenshotRegionTarget;

    let dir = std::env::temp_dir().join(format!("cb-ui-donor-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // Build a real external .curvebook donor project with an analyzed Column table and styled graph.
    let mut donor_sess = Session::new();
    donor_sess
        .execute(
            "sheet.createData",
            json!({ "sheet_id": "col-donor", "title": "Assay Plate 1", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }),
        )
        .unwrap();
    donor_sess.execute("table.setTitles", json!({ "sheet_id": "col-donor", "titles": ["Control", "Treated"] })).unwrap();
    donor_sess
        .execute(
            "table.setCells",
            json!({
                "sheet_id": "col-donor",
                "edits": [
                    { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 12.0 }, { "row": 2, "col": 0, "value": 14.0 },
                    { "row": 0, "col": 1, "value": 20.0 }, { "row": 1, "col": 1, "value": 24.0 }, { "row": 2, "col": 1, "value": 28.0 }
                ]
            }),
        )
        .unwrap();
    donor_sess.execute("stats.run", json!({ "sheet_id": "res-donor", "source_sheet_id": "col-donor", "kind": "descriptive" })).unwrap();
    donor_sess.execute("graph.create", json!({ "sheet_id": "g-donor", "data_sheet_id": "col-donor", "title": "Publication Box Style" })).unwrap();
    donor_sess.execute("graph.setSpec", json!({ "sheet_id": "g-donor", "palette": "PaulTolVibrant", "frame_preset": "PlainBoxed" })).unwrap();
    donor_sess
        .execute(
            "sheet.createData",
            json!({ "sheet_id": "xy-donor", "title": "Dose Curve Template", "kind": "xy", "cols": 2, "rows": 3, "replicates": 2, "auto_graph": false }),
        )
        .unwrap();

    let donor_path = dir.join("lab_reference.curvebook");
    let donor_path_str = donor_path.to_string_lossy().into_owned();
    std::fs::write(&donor_path, curvebook_format::save_project_bytes(donor_sess.document()).unwrap()).unwrap();

    // Target project with a populated Column table and graph + registered recent file.
    let mut target_sess = Session::new();
    target_sess
        .execute(
            "sheet.createData",
            json!({ "sheet_id": "col-target", "title": "Assay Plate 2", "kind": "column", "cols": 2, "rows": 3, "auto_graph": true }),
        )
        .unwrap();
    target_sess
        .execute(
            "table.setCells",
            json!({
                "sheet_id": "col-target",
                "edits": [
                    { "row": 0, "col": 0, "value": 50.0 }, { "row": 1, "col": 0, "value": 55.0 }, { "row": 2, "col": 0, "value": 60.0 },
                    { "row": 0, "col": 1, "value": 90.0 }, { "row": 1, "col": 1, "value": 95.0 }, { "row": 2, "col": 1, "value": 100.0 }
                ]
            }),
        )
        .unwrap();
    let target_graph_id = target_sess.document().graph_sheets[0].id.clone();

    let mut app = UiApp::from_session(target_sess);
    app.record_recent_file(&donor_path_str);
    app.sync_views();

    let audit_dir = std::env::var_os("CURVEBOOK_CAPTURE_DONOR_AUDIT_DIR").map(std::path::PathBuf::from);
    if let Some(ref out_dir) = audit_dir {
        std::fs::create_dir_all(out_dir).unwrap();
    }

    let mut driver = crate::common::ShellFixture::driver_for_locale(app, "en", 1.0, 1280.0, 800.0);

    // 1. Apply Pipeline From: select recent project via dropdown, verify cached metadata + a11y + optional screenshot.
    let _ = driver.state_mut().app.dispatch_control_line(r#"{"id":"ap-open","method":"ui.applyPipeline.open","params":{}}"#);
    driver.run_settled();
    driver.click_widget_id("apply_pipeline.source.external").expect("switch Apply Pipeline to Another File");
    driver.click_widget_id("apply_pipeline.recent_project").expect("open recent dropdown");
    driver.click_widget_id("apply_pipeline.recent.0").expect("pick recent project in Apply Pipeline");
    driver.step_single_frame();
    assert!(driver.frame_meta().find_by_widget_id("apply_pipeline.donor.0").is_some());
    assert!(driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|n| n.enabled));
    assert_eq!(driver.state().app.canvas_dialogs.apply_pipeline.donor_path.as_deref(), Some(donor_path_str.as_str()));
    let inspect_ap = driver.state_mut().app.dispatch_control_line(r#"{"id":"i1","method":"ui.inspect","params":{}}"#);
    assert!(inspect_ap.contains("\"widget_id\":\"modal.ok\""), "Apply Pipeline ui.inspect must expose modal.ok: {inspect_ap}");
    assert!(inspect_ap.contains("\"widget_id\":\"modal.cancel\""), "Apply Pipeline ui.inspect must expose modal.cancel");
    if let Some(ref out_dir) = audit_dir {
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
            .unwrap();
        std::fs::write(out_dir.join("apply_pipeline_external_donor.png"), png).unwrap();
        std::fs::write(out_dir.join("apply_pipeline_external_donor_inspect.json"), inspect_ap).unwrap();
    }
    driver.click_widget_id("modal.cancel").expect("close Apply Pipeline");

    // 2. Apply Style From: select recent project via dropdown, verify cached GraphSpec preview + a11y + optional screenshot.
    let _ = driver.state_mut().app.dispatch_control_line(&format!(
        r#"{{"id":"as-open","method":"ui.applyStyleFrom.open","params":{{"sheet_id":"{}"}}}}"#,
        target_graph_id.as_str()
    ));
    driver.run_settled();
    driver.click_widget_id("apply_style.source.external").expect("switch Apply Style to Another File");
    driver.click_widget_id("apply_style.recent_project").expect("open recent dropdown in Apply Style");
    driver.click_widget_id("apply_style.recent.0").expect("pick recent project in Apply Style");
    driver.step_single_frame();
    assert!(driver.frame_meta().find_by_widget_id("apply_style.donor.0").is_some());
    assert!(driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|n| n.enabled));
    let preview =
        driver.state().app.canvas_dialogs.apply_style.preview_applied_spec(driver.state().app.document()).expect("external donor style preview");
    assert_eq!(preview.palette, PaletteId::PaulTolVibrant);
    assert_eq!(preview.frame_preset, FramePreset::PlainBoxed);
    let inspect_as = driver.state_mut().app.dispatch_control_line(r#"{"id":"i2","method":"ui.inspect","params":{}}"#);
    assert!(inspect_as.contains("\"widget_id\":\"modal.ok\""), "Apply Style From ui.inspect must expose modal.ok: {inspect_as}");
    assert!(inspect_as.contains("\"widget_id\":\"modal.cancel\""), "Apply Style From ui.inspect must expose modal.cancel");
    if let Some(ref out_dir) = audit_dir {
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
            .unwrap();
        std::fs::write(out_dir.join("apply_style_external_donor.png"), png).unwrap();
        std::fs::write(out_dir.join("apply_style_external_donor_inspect.json"), inspect_as).unwrap();
    }

    // 3. Pitfall #20 zero-per-frame-disk-I/O proof: delete donor file on disk, then render 5 frames of Apply Style.
    std::fs::remove_file(&donor_path).unwrap();
    for _ in 0..5 {
        driver.step_single_frame();
        assert!(driver.frame_meta().find_by_widget_id("apply_style.donor.0").is_some(), "cached donor must render without disk reads");
        assert!(driver.state().app.canvas_dialogs.apply_style.donor_error.is_none());
    }
    driver.click_widget_id("modal.cancel").expect("close Apply Style");

    // 4. Clone Pipeline + Clone Options submodal: restore file, pick via recent dropdown, open Clone Options, verify checkboxes & subcolumn dropdown.
    std::fs::write(&donor_path, curvebook_format::save_project_bytes(donor_sess.document()).unwrap()).unwrap();
    driver.click_widget_id("toolbar.home").expect("open Welcome Hub");
    driver.click_widget_id("welcome.mode.reuse").expect("switch to Reuse an Analysis");
    driver.click_widget_id("welcome.mode.clone").expect("switch to Clone Pipeline");
    driver.click_widget_id("welcome.clone.source.external").expect("switch Clone Pipeline to Another File");
    driver.click_widget_id("welcome.clone.recent_project").expect("open recent dropdown in Clone Pipeline");
    driver.click_widget_id("welcome.clone.recent.0").expect("pick recent project in Clone Pipeline");
    driver.click_widget_id("welcome.clone.source.xy-donor").expect("select external xy-donor");
    driver.step_single_frame();
    if let Some(ref out_dir) = audit_dir {
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
            .unwrap();
        std::fs::write(out_dir.join("clone_pipeline_external_donor.png"), png).unwrap();
        let inspect = driver.state_mut().app.dispatch_control_line(r#"{"id":"i3a","method":"ui.inspect","params":{}}"#);
        std::fs::write(out_dir.join("clone_pipeline_external_donor_inspect.json"), inspect).unwrap();
    }
    driver.click_widget_id("welcome.btn.clone_options").expect("open Clone Options submodal");
    driver.click_widget_id("welcome.clone.clear_data").expect("enable clear Y");
    driver.click_widget_id("welcome.clone.clear_column_titles").expect("enable clear_column_titles");
    driver.click_widget_id("welcome.clone.clear_row_titles").expect("enable clear_row_titles");
    driver.click_widget_id("welcome.clone.override_replicates").expect("enable subcolumn override");
    driver.step_single_frame();
    assert!(driver.frame_meta().find_by_widget_id("welcome.clone.clear_column_titles").is_some());
    assert!(driver.frame_meta().find_by_widget_id("welcome.clone.clear_row_titles").is_some());
    assert!(driver.frame_meta().find_by_widget_id("welcome.clone.override_subcolumn_mode").is_some_and(|n| n.enabled));
    assert!(driver.state().app.egui_views.welcome_hub.schema.clone_clear_column_titles);
    assert!(driver.state().app.egui_views.welcome_hub.schema.clone_clear_row_titles);
    if let Some(ref out_dir) = audit_dir {
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, ScreenshotRegionTarget::FullWindow)
            .unwrap();
        std::fs::write(out_dir.join("clone_pipeline_options_external_donor.png"), png).unwrap();
        let inspect = driver.state_mut().app.dispatch_control_line(r#"{"id":"i3","method":"ui.inspect","params":{}}"#);
        std::fs::write(out_dir.join("clone_pipeline_options_external_donor_inspect.json"), inspect).unwrap();
    }

    // Verify Pitfall #20 zero-per-frame-disk-I/O on Clone Pipeline too after deleting file.
    std::fs::remove_file(&donor_path).unwrap();
    for _ in 0..3 {
        driver.step_single_frame();
        assert!(driver.frame_meta().find_by_widget_id("welcome.clone.override_subcolumn_mode").is_some());
        assert!(driver.state().app.egui_views.welcome_hub.clone_donor.error.is_none());
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = SheetId::new("col-target");
}
