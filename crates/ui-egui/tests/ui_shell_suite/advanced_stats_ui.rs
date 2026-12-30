#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Desktop UI tests for one-way MANOVA, competing-risks CIF, Cochran–Mantel–Haenszel,
//! Scheffé post-hoc comparisons, and Gardner–Altman dual-axis estimation plot wiring.

use crate::prelude::*;

use curvebook_doc::{CmhSpec, CompetingRisksSpec, ManovaSpec};
use curvebook_ui_egui::dialogs_canvas::GRAPH_TYPE_OPTIONS;

#[test]
fn advanced_stats_catalog_and_estimation_graph_type_registered() {
    for (id, expected_kind, compat_tables) in [
        ("stats.manova", AnalysisKind::Manova(ManovaSpec::default()), &[TableKind::MultipleVariables][..]),
        (
            "stats.competing_risks",
            AnalysisKind::CompetingRisks(CompetingRisksSpec::default()),
            &[TableKind::Survival, TableKind::MultipleVariables][..],
        ),
        ("stats.cmh", AnalysisKind::CochranMantelHaenszel(CmhSpec::default()), &[TableKind::Contingency, TableKind::MultipleVariables][..]),
    ] {
        assert!(ANALYSIS_CATALOG.iter().any(|item| item.id == id), "missing catalog entry `{id}`");
        let kind = default_analysis_kind_for_id(id).expect("default kind");
        assert_eq!(kind, expected_kind);
        for &tk in compat_tables {
            assert!(kind.is_compatible_with(tk), "`{id}` must be compatible with {tk:?}");
        }
    }

    let est_opt = GRAPH_TYPE_OPTIONS.iter().find(|opt| opt.id == "diag.estimation_plot").expect("diag.estimation_plot graph type");
    assert_eq!(est_opt.graph_kind, GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot));
    assert!(est_opt.compatible_tables.contains(&TableKind::Column));
    assert!(est_opt.compatible_tables.contains(&TableKind::MultipleVariables));
}

#[test]
fn cmh_analyze_picker_and_scheffe_anova_post_hoc_ui_flow() {
    // 1. CMH through Analyze picker + parameter modal continuity-correction toggle.
    let mut ct = ContingencyTable::new(4, 3).unwrap();
    ct.row_titles = vec!["Center 1".into(), "Center 2".into(), "Center 3".into()];
    for (r, vals) in [[10., 15., 20., 40.], [18., 10., 12., 25.], [8., 12., 14., 30.]].iter().enumerate() {
        for (c, &v) in vals.iter().enumerate() {
            ct.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let mut doc = ProjectDocument::new("CMH UI").unwrap();
    let ds_id = SheetId::new("ct-1");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Strata", TableArchetype::Contingency(ct)).unwrap()).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &ds_id));
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1024.0, 700.0, 1.0));
    driver.type_text("mantel").unwrap();
    assert!(driver.frame_meta().find_by_widget_id("analyze.entry.stats.cmh").is_some());
    driver.click_widget_id("analyze.entry.stats.cmh").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert!(driver.state().app.document().result_sheets.is_empty());
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);

    let res_id = driver.state().app.document().active_sheet_id.clone().expect("active CMH result sheet");
    let doc_now = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_now, &res_id));
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("edit.cmh.cc.false").is_some());
    driver.click_widget_id("edit.cmh.cc.false").unwrap();
    driver.click_widget_id("modal.ok").unwrap();
    driver.run_settled();
    let rs = driver.state().app.document().result_sheet(&res_id).expect("CMH result sheet");
    assert!(matches!(rs.analysis.kind, AnalysisKind::CochranMantelHaenszel(ref c) if !c.continuity_correction));

    // 2. Scheffé post-hoc selection in One-Way ANOVA modal.
    let groups: [(&str, &[f64]); 3] = [("Ctrl", &[10.0, 11.0, 12.0, 10.5]), ("Low", &[13.0, 14.0, 13.5, 14.5]), ("High", &[18.0, 19.0, 18.5, 19.5])];
    let (col_doc, col_id) = seed_column_doc("Scheffe UI", "col-1", "Groups", ColumnDesignHint::UnpairedReplicates, &groups).unwrap();
    let mut app2 = UiApp::from_session(Session::from_document(col_doc));
    app2.sync_views();
    let snap2 = app2.document().clone();
    assert!(app2.canvas_dialogs.open_analyze_dialog(&snap2, &col_id));
    let mut driver2 = make_shell_driver(app2, ViewportMetrics::new(1024.0, 700.0, 1.0));
    driver2.type_text("one-way anova").unwrap();
    driver2.click_widget_id("analyze.entry.stats.one_way_anova").unwrap();
    driver2.click_widget_id("modal.ok").unwrap();
    driver2.run_settled();
    assert!(driver2.state().app.canvas_dialogs.edit_params.pending_create);
    driver2.click_widget_id("modal.ok").unwrap();
    driver2.run_settled();

    let anova_id = driver2.state().app.document().active_sheet_id.clone().expect("active ANOVA result sheet");
    let doc_a = driver2.state().app.document().clone();
    assert!(driver2.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_a, &anova_id));
    driver2.run_settled();
    driver2.click_widget_id("edit.tab.multiple_comparisons").unwrap();
    driver2.run_settled();
    // New Welch ANOVA defaults to Games-Howell (primary), so open More methods to reach Scheffe.
    driver2.click_widget_id("edit.post_hoc.more_toggle").unwrap();
    driver2.run_settled();
    assert!(driver2.frame_meta().find_by_widget_id("edit.post_hoc.scheffe").is_some(), "Scheffe selector must render in ANOVA modal");
    driver2.click_widget_id("edit.post_hoc.scheffe").unwrap();
    driver2.click_widget_id("modal.ok").unwrap();
    driver2.run_settled();

    let rs_a = driver2.state().app.document().result_sheet(&anova_id).expect("ANOVA result sheet");
    assert!(matches!(
        rs_a.analysis.kind,
        AnalysisKind::OneWayAnova(ref a) if a.multiplicity.method == MultiplicityMethod::Scheffe
    ));
}

#[test]
fn custom_dsl_preset_buttons_compile_and_fit_cleanly() {
    use curvebook_doc::{CellCoord, NonlinearFitSpec, ResultStatus, SubcolumnMode, XyTable};
    use curvebook_fit::ParametricModel;

    let preset_cases: [(&str, Vec<(f64, f64)>); 3] = [
        ("fit.eq.dsl.explicit", vec![(0.5, 20.0), (1.0, 33.33), (2.0, 50.0), (5.0, 71.43), (10.0, 83.33), (20.0, 90.91)]),
        (
            "fit.eq.dsl.implicit",
            [9.0_f64, 7.0, 5.0, 3.0, 2.0, 1.0]
                .into_iter()
                .map(|y| {
                    let x = 10.0 - y - 2.0 * (y / 10.0).ln();
                    (x, y)
                })
                .collect(),
        ),
        ("fit.eq.dsl.ode", [0.0_f64, 1.0, 2.0, 4.0, 6.0, 8.0].into_iter().map(|t| (t, 100.0 * (-0.3 * t).exp())).collect()),
    ];

    for (preset_wid, points) in preset_cases {
        let mut doc = ProjectDocument::new("DSL Preset Fit").unwrap();
        let ds_id = SheetId::new("xy-dsl");
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, points.len()).unwrap();
        for (r, (x, y)) in points.into_iter().enumerate() {
            xy.x_cells[r][0] = Cell::number(x);
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        let ds = DataSheet::new(ds_id.clone(), "Curve", TableArchetype::Xy(xy)).unwrap();
        let _ = ds.cell(CellCoord::new(0, 0, 0));
        doc.add_data_sheet(ds).unwrap();
        let mut app = UiApp::from_session(Session::from_document(doc));
        let fit_kind = AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("michaelis_menten")));
        app.execute_command("analysis.run", serde_json::json!({ "source_sheet_id": ds_id.as_str(), "kind": fit_kind })).unwrap();
        let rs_id = app.document().result_sheets[0].id.clone();
        let snap = app.document().clone();
        assert!(app.canvas_dialogs.open_edit_parameters(&snap, &rs_id));
        app.sync_views();

        let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
        driver.click_widget_id("fit.eq.custom_toggle").unwrap();
        driver.click_widget_id(preset_wid).unwrap();
        driver.run_settled();

        let custom_src = match &driver.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind {
            AnalysisKind::NonlinearRegression(nl) => nl.custom_dsl.clone().expect("custom DSL populated by preset"),
            other => panic!("expected NonlinearRegression, got {other:?}"),
        };
        let compiled = curvebook_fit::dsl::CompiledDslModel::compile(preset_wid, &custom_src)
            .unwrap_or_else(|e| panic!("preset `{preset_wid}` failed to compile (`{custom_src}`): {e}"));
        assert!(!compiled.param_names().is_empty(), "preset `{preset_wid}` must expose parameters");

        driver.click_widget_id("modal.ok").unwrap();
        driver.run_settled();
        let rs = driver.state().app.document().result_sheet(&rs_id).expect("updated fit result sheet");
        assert_eq!(rs.status, ResultStatus::UpToDate, "preset `{preset_wid}` must fit cleanly without error");
        assert!(!rs.tabs.is_empty(), "preset `{preset_wid}` must emit result tabs");
    }
}

#[test]
fn welcome_hub_grouped_omits_unselectable_single_radio() {
    let mut app = UiApp::new();
    app.sync_views();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1280.0, 800.0, 1.0));
    driver.click_widget_id("welcome.arch.xy").unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("welcome.subcol.single").is_some(), "XY must show Single Y option");

    driver.click_widget_id("welcome.arch.grouped").unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("welcome.subcol.single").is_none(), "Grouped must omit unselectable Single Y option");
    assert!(driver.frame_meta().find_by_widget_id("welcome.subcol.raw").is_some(), "Grouped must show Raw Replicates option");
}

#[test]
fn one_sample_multiplicity_modal_defaults_and_accesskit() {
    let groups: [(&str, &[f64]); 3] = [("A", &[12.0, 13.0, 11.5, 12.5]), ("B", &[10.8, 11.2, 10.4, 11.0]), ("C", &[10.0, 9.8, 10.2, 10.1])];
    let (col_doc, col_id) = seed_column_doc("OneSample UI", "col-os", "Assay", ColumnDesignHint::UnpairedReplicates, &groups).unwrap();
    let mut app1 = UiApp::from_session(Session::from_document(col_doc));
    app1.sync_views();
    let snap1 = app1.document().clone();
    assert!(app1.canvas_dialogs.open_analyze_dialog(&snap1, &col_id));
    let mut d1 = make_shell_driver(app1, ViewportMetrics::new(1200.0, 820.0, 1.0));
    d1.type_text("one-sample").unwrap();
    d1.click_widget_id("analyze.entry.stats.two_group").unwrap();
    d1.click_widget_id("modal.ok").unwrap();
    d1.run_settled();
    d1.click_widget_id("edit.tg.one_sample_t").unwrap();
    d1.run_settled();
    assert!(d1.frame_meta().find_by_widget_id("edit.tg.mult.holm_bonferroni").is_none(), "single-column one-sample must hide multiplicity radios");
    d1.click_widget_id("edit.dataset.1").unwrap();
    d1.run_settled();
    assert_eq!(d1.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().selected_data_sets, vec![0, 1]);
    let holm_node = d1.frame_meta().find_by_widget_id("edit.tg.mult.holm_bonferroni").expect("multi-column one-sample must show multiplicity radios");
    assert!(!holm_node.label.is_empty(), "AccessKit label must be non-empty on edit.tg.mult.holm_bonferroni");
    assert!(d1.frame_meta().find_by_widget_id("edit.tg.mult.bonferroni").is_none(), "I5.6: secondary one-sample multiplicity must start collapsed");
    d1.click_widget_id("edit.tg.mult.more_toggle").unwrap();
    d1.run_settled();
    assert!(d1.frame_meta().find_by_widget_id("edit.tg.mult.bonferroni").is_some(), "More methods disclosure must reveal secondary procedures");
    assert!(matches!(
        &d1.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
        AnalysisKind::TwoGroupComparison(tg) if tg.multiplicity.method == MultiplicityMethod::HolmBonferroni
    ));
    d1.click_widget_id("edit.tg.mult.bh").unwrap();
    d1.click_widget_id("modal.ok").unwrap();
    d1.run_settled();
    let os_res_id = d1.state().app.document().active_sheet_id.clone().expect("one-sample result sheet");
    assert!(matches!(
        &d1.state().app.document().result_sheet(&os_res_id).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(tg) if tg.multiplicity.method == MultiplicityMethod::BenjaminiHochbergFdr
    ));
}

#[test]
fn auc_replicate_mode_three_choices_modal_ui() {
    use curvebook_doc::{AucReplicateMode, SubcolumnMode, XyTable};

    let mut doc2 = ProjectDocument::new("AUC Replicate UI").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 2, 4).unwrap();
    xy.data_sets[0].title = "Control".into();
    xy.data_sets[1].title = "Drug".into();
    for r in 0..4 {
        xy.set_x_cell(r, Cell::number((r * 2) as f64)).unwrap();
        for s in 0..3 {
            xy.data_sets[0].cells[r][s] = Cell::number((r + 1) as f64 + 0.2 * (s as f64));
            xy.data_sets[1].cells[r][s] = Cell::number((r + 2) as f64 + 0.3 * (s as f64));
        }
    }
    let xy_id = SheetId::new("xy-rep");
    doc2.add_data_sheet(DataSheet::new(xy_id.clone(), "PK", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut app2 = UiApp::from_session(Session::from_document(doc2));
    app2.sync_views();
    let snap2 = app2.document().clone();
    assert!(app2.canvas_dialogs.open_analyze_dialog(&snap2, &xy_id));
    let mut d2 = make_shell_driver(app2, ViewportMetrics::new(1200.0, 820.0, 1.0));
    d2.type_text("area under").unwrap();
    d2.click_widget_id("analyze.entry.transform.auc").unwrap();
    d2.click_widget_id("modal.ok").unwrap();
    d2.run_settled();
    for wid in ["edit.auc.replicate_mode.row_mean", "edit.auc.replicate_mode.bailer", "edit.auc.replicate_mode.per_subject"] {
        let node = d2.frame_meta().find_by_widget_id(wid).unwrap_or_else(|| panic!("missing AUC replicate mode radio `{wid}`"));
        assert!(!node.label.is_empty(), "AccessKit label must be non-empty on `{wid}`");
    }
    d2.click_widget_id("edit.auc.replicate_mode.per_subject").unwrap();
    d2.click_widget_id("modal.ok").unwrap();
    d2.run_settled();
    let auc_id = d2.state().app.document().active_sheet_id.clone().expect("AUC result sheet");
    let auc_rs = d2.state().app.document().result_sheet(&auc_id).unwrap();
    assert!(matches!(
        &auc_rs.analysis.kind,
        AnalysisKind::AreaUnderCurve(a) if a.effective_replicate_mode() == AucReplicateMode::PerSubject
    ));
    assert!(auc_rs.analyzable_data.is_some(), "PerSubject AUC must emit analyzable_data");
}

#[test]
fn two_way_anova_opt_in_holm_question_modal_ui() {
    use curvebook_doc::{FactorialComparisonFamilyMode, GroupedTable, SubcolumnMode};

    let mut doc3 = ProjectDocument::new("2-Way Holm UI").unwrap();
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 2).unwrap();
    grp.row_titles = vec!["Low".into(), "High".into()];
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        ds.title = format!("Col{c}");
        for r in 0..2 {
            for (s, cell) in ds.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(5.0 + (c * 2 + r) as f64 + 0.1 * (s as f64));
            }
        }
    }
    let grp_id = SheetId::new("grp-1");
    doc3.add_data_sheet(DataSheet::new(grp_id.clone(), "Factorial", TableArchetype::Grouped(grp)).unwrap()).unwrap();
    let mut app3 = UiApp::from_session(Session::from_document(doc3));
    app3.sync_views();
    let snap3 = app3.document().clone();
    assert!(app3.canvas_dialogs.open_analyze_dialog(&snap3, &grp_id));
    let mut d3 = make_shell_driver(app3, ViewportMetrics::new(1200.0, 820.0, 1.0));
    d3.type_text("two-way").unwrap();
    d3.click_widget_id("analyze.entry.stats.factorial_anova").unwrap();
    d3.click_widget_id("modal.ok").unwrap();
    d3.run_settled();
    d3.click_widget_id("edit.tab.multiple_comparisons").unwrap();
    d3.run_settled();
    let q_none = d3.frame_meta().find_by_widget_id("edit.fac.question.none").expect("opt-in question radio");
    assert!(!q_none.label.is_empty(), "AccessKit label must be non-empty on edit.fac.question.none");
    assert!(
        d3.frame_meta().find_by_widget_id("edit.post_hoc.tukey").is_none()
            && d3.frame_meta().find_by_widget_id("edit.fac.comparison_family_mode").is_none(),
        "downstream post-hoc & family cards must stay hidden while omnibus-only is selected"
    );
    assert!(matches!(
        &d3.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
        AnalysisKind::FactorialAnova(f) if f.multiplicity.method == MultiplicityMethod::None
    ));
    d3.click_widget_id("edit.fac.question.all_pairs").unwrap();
    d3.run_settled();
    assert!(d3.frame_meta().find_by_widget_id("edit.post_hoc.holm_bonferroni").is_some());
    let tf0 = d3.frame_meta().find_by_widget_id("edit.fac.target_factor.0").expect("target factor 0 radio");
    assert!(!tf0.label.is_empty(), "AccessKit label must be non-empty on edit.fac.target_factor.0");
    assert_eq!(tf0.role, "radio", "Factor to Compare must use standard radio controls");
    d3.click_widget_id("edit.fac.target_factor.0").unwrap();
    d3.click_widget_id("modal.ok").unwrap();
    d3.run_settled();
    let fac_id = d3.state().app.document().active_sheet_id.clone().expect("2-way ANOVA result sheet");
    let saved_kind = d3.state().app.document().result_sheet(&fac_id).unwrap().analysis.kind.clone();
    assert!(matches!(
        &saved_kind,
        AnalysisKind::FactorialAnova(f)
            if f.multiplicity.method == MultiplicityMethod::HolmBonferroni
                && f.comparison_family_mode == FactorialComparisonFamilyMode::TwoFactorFamilies
                && f.all_pairs_factor == Some(0)
                && f.control_factor.is_none()
    ));
    let doc_after = d3.state().app.document().clone();
    assert!(d3.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_after, &fac_id));
    d3.run_settled();
    d3.click_widget_id("modal.ok").unwrap();
    d3.run_settled();
    assert_eq!(d3.state().app.document().result_sheet(&fac_id).unwrap().analysis.kind, saved_kind);
}

#[test]
fn one_sample_select_all_and_retick_keeps_explicit_columns_and_holm() {
    let groups: [(&str, &[f64]); 3] = [("A", &[12.0, 13.0, 11.5, 12.5]), ("B", &[10.8, 11.2, 10.4, 11.0]), ("C", &[10.0, 9.8, 10.2, 10.1])];
    let (col_doc, col_id) = seed_column_doc("OneSample SelectAll", "col-osa", "Assay", ColumnDesignHint::UnpairedReplicates, &groups).unwrap();
    let mut app = UiApp::from_session(Session::from_document(col_doc));
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &col_id));
    let mut d = make_shell_driver(app, ViewportMetrics::new(1200.0, 820.0, 1.0));
    d.type_text("one-sample").unwrap();
    d.click_widget_id("analyze.entry.stats.two_group").unwrap();
    d.click_widget_id("modal.ok").unwrap();
    d.run_settled();
    d.click_widget_id("edit.tg.one_sample_t").unwrap();
    d.run_settled();

    // Select all 3 columns via "All Data Sets / Columns" -> explicit [0, 1, 2], Holm default active.
    d.click_widget_id("edit.dataset.all").unwrap();
    d.run_settled();
    assert_eq!(d.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().selected_data_sets, vec![0, 1, 2]);
    assert!(d.frame_meta().find_by_widget_id("edit.tg.mult.holm_bonferroni").is_some(), "Holm controls must stay visible when all 3 cols selected");

    // Untick C -> [0, 1], then re-tick C -> must stay [0, 1, 2] (never cleared to []) with Holm still visible.
    d.click_widget_id("edit.dataset.2").unwrap();
    d.run_settled();
    assert_eq!(d.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().selected_data_sets, vec![0, 1]);
    d.click_widget_id("edit.dataset.2").unwrap();
    d.run_settled();
    assert_eq!(d.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().selected_data_sets, vec![0, 1, 2]);
    assert!(
        d.frame_meta().find_by_widget_id("edit.tg.mult.holm_bonferroni").is_some(),
        "re-ticking the 3rd column must keep multiplicity controls visible"
    );

    d.click_widget_id("modal.ok").unwrap();
    d.run_settled();
    let res_id = d.state().app.document().active_sheet_id.clone().expect("one-sample result sheet");
    let rs = d.state().app.document().result_sheet(&res_id).unwrap();
    assert_eq!(rs.analysis.selected_data_sets, vec![0, 1, 2]);
    assert_eq!(rs.lookup_scalar("MultiplicityFamilySize", None), Some(3.0));
}

#[test]
fn three_way_grouped_anova_modal_exposes_all_three_target_factors() {
    use curvebook_doc::{GroupedTable, SubcolumnMode, ThreeWayColumnGrouping};

    let mut doc = ProjectDocument::new("3-Way Grouped UI").unwrap();
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 4, 2).unwrap();
    grp.row_factor_title = String::from("Timepoint");
    grp.row_titles = vec!["Day 1".into(), "Day 7".into()];
    grp.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Sex"),
        factor_1_levels: [String::from("Male"), String::from("Female")],
        factor_2_name: String::from("Genotype"),
        factor_2_levels: [String::from("WT"), String::from("KO")],
    });
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        ds.title = format!("Cell{c}");
        for r in 0..2 {
            for (s, cell) in ds.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (c * 2 + r) as f64 + 0.2 * (s as f64));
            }
        }
    }
    let grp_id = SheetId::new("grp-3w");
    doc.add_data_sheet(DataSheet::new(grp_id.clone(), "ThreeWay", TableArchetype::Grouped(grp)).unwrap()).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    let snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &grp_id));
    let mut d = make_shell_driver(app, ViewportMetrics::new(1200.0, 820.0, 1.0));
    d.type_text("three-way").unwrap();
    d.click_widget_id("analyze.entry.stats.factorial_anova").unwrap();
    d.click_widget_id("modal.ok").unwrap();
    d.run_settled();
    // Ensure three_way flag is enabled on the draft (or toggle it if the catalog starts 2-way).
    if let Some(spec) = &mut d.state_mut().app.canvas_dialogs.edit_params.draft
        && let AnalysisKind::FactorialAnova(f) = &mut spec.kind
    {
        f.three_way = true;
    }
    d.run_settled();
    d.click_widget_id("edit.tab.multiple_comparisons").unwrap();
    d.run_settled();
    d.click_widget_id("edit.fac.question.all_pairs").unwrap();
    d.run_settled();

    for (idx, expected_lbl) in [(0, "Sex"), (1, "Genotype"), (2, "Timepoint")] {
        let wid = format!("edit.fac.target_factor.{idx}");
        let node = d.frame_meta().find_by_widget_id(&wid).unwrap_or_else(|| panic!("missing 3-way target radio `{wid}`"));
        assert!(node.label.contains(expected_lbl), "radio `{wid}` label `{}` should contain `{expected_lbl}`", node.label);
        d.click_widget_id(&wid).unwrap();
        d.run_settled();
        assert!(matches!(
            &d.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
            AnalysisKind::FactorialAnova(f) if f.all_pairs_factor == Some(idx) && f.control_factor.is_none()
        ));
    }

    d.click_widget_id("modal.ok").unwrap();
    d.run_settled();
    let res_id = d.state().app.document().active_sheet_id.clone().expect("3-way ANOVA result sheet");
    let rs = d.state().app.document().result_sheet(&res_id).unwrap();
    assert!(matches!(
        &rs.analysis.kind,
        AnalysisKind::FactorialAnova(f) if f.three_way && f.all_pairs_factor == Some(2)
    ));
    assert_eq!(rs.pairwise_comparisons.len(), 4, "4 (Sex x Genotype) slices * C(2,2) Timepoint pair = 4 pairs");

    // Unknown factor metadata (e.g. MultipleVariables draft with no factor columns yet) leaves target unset (`None`).
    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    mv.variables[0].title = String::from("Y");
    mv.variables[1].title = String::from("X");
    let mut doc_mv = ProjectDocument::new("MV Unknown Factors").unwrap();
    let mv_id = SheetId::new("mv-unk");
    doc_mv.add_data_sheet(DataSheet::new(mv_id.clone(), "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let mut app_mv = UiApp::from_session(Session::from_document(doc_mv));
    app_mv.sync_views();
    let snap_mv = app_mv.document().clone();
    assert!(app_mv.canvas_dialogs.open_analyze_dialog(&snap_mv, &mv_id));
    let mut d_mv = make_shell_driver(app_mv, ViewportMetrics::new(1200.0, 820.0, 1.0));
    d_mv.type_text("two-way").unwrap();
    d_mv.click_widget_id("analyze.entry.stats.factorial_anova").unwrap();
    d_mv.click_widget_id("modal.ok").unwrap();
    d_mv.run_settled();
    if let Some(spec) = &mut d_mv.state_mut().app.canvas_dialogs.edit_params.draft
        && let AnalysisKind::FactorialAnova(f) = &mut spec.kind
    {
        f.multifactor_columns.clear();
    }
    d_mv.run_settled();
    d_mv.click_widget_id("edit.tab.multiple_comparisons").unwrap();
    d_mv.run_settled();
    d_mv.click_widget_id("edit.fac.question.all_pairs").unwrap();
    d_mv.run_settled();
    assert!(matches!(
        &d_mv.state().app.canvas_dialogs.edit_params.draft.as_ref().unwrap().kind,
        AnalysisKind::FactorialAnova(f) if f.all_pairs_factor.is_none() && f.control_factor.is_none()
    ));
}

#[test]
fn welcome_xy_dimensions_above_fold_and_summary_formats_untruncated() {
    for &(w, h) in &[(1440.0_f64, 900.0_f64), (1280.0, 800.0)] {
        let mut app = UiApp::new();
        app.sync_views();
        let mut driver = make_shell_driver(app, ViewportMetrics::new(w, h, 1.0));
        driver.click_widget_id("welcome.arch.xy").unwrap();
        driver.run_settled();

        // Core XY controls AND Dimensions steppers fit above the fold without scrolling.
        for wid in [
            "welcome.x_mode.numbers",
            "welcome.x_mode.numbers_error",
            "welcome.x_mode.more_toggle",
            "welcome.subcol.single",
            "welcome.subcol.raw",
            "welcome.subcol.summary_toggle",
            "welcome.section.dimensions",
            "welcome.stepper.cols.dec",
            "welcome.stepper.cols.inc",
            "welcome.stepper.rows.dec",
            "welcome.stepper.rows.inc",
        ] {
            let entry = driver
                .frame_meta()
                .find_by_widget_id(wid)
                .unwrap_or_else(|| panic!("{w}x{h}: `{wid}` must be visible above the fold on XY Welcome without scrolling"));
            assert!(entry.clipped_rect.height() >= 14.0, "{w}x{h}: `{wid}` clipped off bottom of Welcome card: {:?}", entry.clipped_rect);
        }

        // Pre-aggregated summary Y formats start collapsed and expand without truncating Mean / Lower / Upper.
        assert!(driver.frame_meta().find_by_widget_id("welcome.subcol.upper_lower").is_none());
        driver.click_widget_id("welcome.subcol.summary_toggle").unwrap();
        driver.run_settled();

        // Scroll middle pane slightly if needed after expanding 6 summary rows and verify zero truncation.
        if driver.frame_meta().find_by_widget_id("welcome.subcol.upper_lower").is_none() {
            let pt = driver.frame_meta().find_by_widget_id("welcome.subcol.summary_toggle").unwrap().clipped_rect.center();
            for _ in 0..4 {
                driver.wheel_at(pt, egui::Vec2::new(0.0, -120.0)).unwrap();
                if driver.frame_meta().find_by_widget_id("welcome.subcol.upper_lower").is_some() {
                    break;
                }
            }
        }
        let upper_lower = driver
            .frame_meta()
            .find_by_widget_id("welcome.subcol.upper_lower")
            .unwrap_or_else(|| panic!("{w}x{h}: expanded summary formats must expose welcome.subcol.upper_lower"));
        assert!(!upper_lower.ellipsized, "{w}x{h}: `Mean / Lower / Upper` must not truncate");
        assert_eq!(upper_lower.label, "Mean / Lower / Upper");
    }
}
