//! Human-path desktop GUI regressions for 2-way RM ANOVA Geisser–Greenhouse / Huynh–Feldt
//! sphericity (`R23.4`) and standalone `RowStatistics` / `FractionOfTotal` (`R23.3`).

use crate::prelude::*;
use curvebook_doc::{
    FractionDenominator, FractionOfTotalSpec, ProportionCiMethod, RepeatedMeasuresDesign, RmSphericityCorrection, RowStatisticsSpec, RowSummaryKind,
};

type BoxRes = Result<(), Box<dyn std::error::Error>>;

#[test]
fn factorial_rm_sphericity_geisser_greenhouse_and_huynh_feldt_ui() -> BoxRes {
    let mut doc = ProjectDocument::new("RM 2-Way Sphericity UI")?;
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 3)?;
    let vals = [
        [[10.0, 12.0, 14.0], [15.0, 18.0, 22.0], [21.0, 26.0, 31.0]],
        [[11.0, 13.0, 16.0], [17.0, 21.0, 25.0], [24.0, 29.0, 36.0]],
        [[9.0, 11.5, 13.5], [14.5, 19.0, 23.0], [22.0, 27.5, 34.0]],
    ];
    for r in 0..3 {
        for c in 0..3 {
            for rep in 0..3 {
                grp.data_sets[c].cells[r][rep] = Cell::number(vals[r][c][rep]);
            }
        }
    }
    let ds_id = SheetId::new("grp-rm-sph");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Dose x Time", TableArchetype::Grouped(grp))?)?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    let out = app.execute_command("analysis.run", json!({ "source_sheet_id": ds_id.as_str(), "kind": "factorial_anova" }))?;
    let rs_id = SheetId::new(out.payload["sheet_id"].as_str().ok_or("missing factorial result sheet_id")?);
    let __doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&__doc_snap, &rs_id));

    let mut drv = make_commit_driver(app);
    assert!(!drv.frame_meta().find_by_widget_id("edit.tab.repeated_measures").ok_or("missing rm tab")?.enabled);
    drv.click_widget_id("edit.paired_or_matched")?;
    drv.click_widget_id("edit.tab.repeated_measures")?;
    assert!(drv.frame_meta().find_by_widget_id("edit.fac.sphericity.gg").ok_or("missing gg")?.enabled);
    assert!(drv.frame_meta().find_by_widget_id("edit.fac.sphericity.hf").ok_or("missing hf")?.enabled);

    drv.click_widget_id("edit.fac.rm.row")?;
    assert!(drv.frame_meta().find_by_widget_id("edit.fac.sphericity.gg").ok_or("missing gg")?.enabled);
    assert!(drv.frame_meta().find_by_widget_id("edit.fac.sphericity.hf").ok_or("missing hf")?.enabled);

    drv.click_widget_id("edit.fac.sphericity.gg")?;
    drv.click_widget_id("modal.ok")?;
    let rs_gg = drv.state().app.document().result_sheet(&rs_id).ok_or("missing result sheet after GG")?;
    assert_eq!(rs_gg.status, ResultStatus::UpToDate);
    assert!(matches!(
        &rs_gg.analysis.kind,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
            ..
        })
    ));

    let doc_after_gg = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_after_gg, &rs_id));
    sync_app_to_driver(&mut drv);
    drv.click_widget_id("edit.tab.repeated_measures")?;
    drv.click_widget_id("edit.fac.sphericity.hf")?;
    drv.click_widget_id("modal.ok")?;
    let rs_hf = drv.state().app.document().result_sheet(&rs_id).ok_or("missing result sheet after HF")?;
    assert_eq!(rs_hf.status, ResultStatus::UpToDate);
    assert!(matches!(
        &rs_hf.analysis.kind,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::HuynhFeldt,
            ..
        })
    ));

    let doc_after_hf = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_after_hf, &rs_id));
    sync_app_to_driver(&mut drv);
    drv.click_widget_id("edit.tab.repeated_measures")?;
    drv.click_widget_id("edit.rm.mixed_effects_reml")?;
    assert!(!drv.frame_meta().find_by_widget_id("edit.fac.sphericity.gg").ok_or("missing gg under REML")?.enabled);
    assert!(!drv.frame_meta().find_by_widget_id("edit.fac.sphericity.hf").ok_or("missing hf under REML")?.enabled);
    Ok(())
}

#[test]
fn row_statistics_and_fraction_of_total_desktop_ui() -> BoxRes {
    // 1. Row Statistics via Analyze picker -> Edit Parameters (Median & Custom Percentiles, 91%).
    let mut doc = ProjectDocument::new("RowStats & FractionOfTotal UI")?;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    let data = [[10.0, 12.0, 14.0], [20.0, 22.0, 28.0], [30.0, 35.0, 40.0], [40.0, 44.0, 52.0]];
    for (r, row) in data.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds_id = SheetId::new("col-r23-3");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Assay Counts", TableArchetype::Column(col))?)?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    let __doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&__doc_snap, &ds_id));
    let mut drv = make_commit_driver(app);
    set_textbox(&mut drv, "analyze.search", "Row Statistics")?;
    drv.click_widget_id("analyze.entry.transform.row_statistics")?;
    drv.click_widget_id("modal.ok")?;
    assert!(drv.state().app.canvas_dialogs.edit_params.pending_create);
    drv.click_widget_id("modal.ok")?;

    let rs_id = drv
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|rs| matches!(rs.analysis.kind, AnalysisKind::RowStatistics(_)))
        .map(|rs| rs.analysis.id.clone())
        .ok_or("expected RowStatistics result sheet")?;
    assert_eq!(drv.state().app.document().result_sheet(&rs_id).unwrap().status, ResultStatus::UpToDate);

    let doc_rs = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_rs, &rs_id));
    sync_app_to_driver(&mut drv);
    drv.click_widget_id("edit.row_stats.summary")?;
    drv.click_widget_id("edit.row_stats.summary.median_percentiles")?;
    drv.click_widget_id("edit.row_stats.upper_percentile.inc")?;
    drv.click_widget_id("modal.ok")?;
    let rs_after = drv.state().app.document().result_sheet(&rs_id).ok_or("missing RowStatistics after edit")?;
    assert_eq!(rs_after.status, ResultStatus::UpToDate);
    assert_eq!(
        rs_after.analysis.kind,
        AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MedianPercentiles, upper_percentile: Some(91.0) })
    );
    assert!(!rs_after.tabs.is_empty());

    // 2. Fraction of Total via Analyze picker -> Edit Parameters (AllThree, Fraction 0-1, Wilson CI).
    let doc_fot = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_fot, &ds_id));
    sync_app_to_driver(&mut drv);
    set_textbox(&mut drv, "analyze.search", "Fraction of Total")?;
    drv.click_widget_id("analyze.entry.transform.fraction_of_total")?;
    drv.click_widget_id("modal.ok")?;
    assert!(drv.state().app.canvas_dialogs.edit_params.pending_create);
    drv.click_widget_id("modal.ok")?;

    let fot_id = drv
        .state()
        .app
        .document()
        .result_sheets
        .iter()
        .find(|rs| matches!(rs.analysis.kind, AnalysisKind::FractionOfTotal(_)))
        .map(|rs| rs.analysis.id.clone())
        .ok_or("expected FractionOfTotal result sheet")?;
    assert_eq!(drv.state().app.document().result_sheet(&fot_id).unwrap().status, ResultStatus::UpToDate);

    let doc_fot2 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_fot2, &fot_id));
    sync_app_to_driver(&mut drv);
    drv.click_widget_id("edit.fraction_total.denom.all_three")?;
    drv.click_widget_id("edit.fraction_total.scale.fraction")?;
    drv.click_widget_id("edit.fraction_total.ci.wilson")?;
    drv.click_widget_id("modal.ok")?;
    let fot_after = drv.state().app.document().result_sheet(&fot_id).ok_or("missing FractionOfTotal after edit")?;
    assert_eq!(fot_after.status, ResultStatus::UpToDate);
    assert_eq!(
        fot_after.analysis.kind,
        AnalysisKind::FractionOfTotal(FractionOfTotalSpec {
            denominator: FractionDenominator::AllThree,
            output_percent: false,
            ci_method: ProportionCiMethod::Wilson,
        })
    );
    assert!(fot_after.tabs.len() >= 3);
    Ok(())
}

#[test]
fn new_factorial_rm_defaults_to_gg_and_existing_saved_rm_never_shifts() -> BoxRes {
    let mut doc = ProjectDocument::new("New vs Saved Factorial RM GG")?;
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 3)?;
    let vals = [
        [[10.0, 12.0, 14.0], [15.0, 18.0, 22.0], [21.0, 26.0, 31.0]],
        [[11.0, 13.0, 16.0], [17.0, 21.0, 25.0], [24.0, 29.0, 36.0]],
        [[9.0, 11.5, 13.5], [14.5, 19.0, 23.0], [22.0, 27.5, 34.0]],
    ];
    for r in 0..3 {
        for c in 0..3 {
            for rep in 0..3 {
                grp.data_sets[c].cells[r][rep] = Cell::number(vals[r][c][rep]);
            }
        }
    }
    let ds_id = SheetId::new("grp-new-gg");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Dose x Time", TableArchetype::Grouped(grp))?)?;

    // 1. AnalyzeDialogState::build_analysis_kind directly sets GG when factorial_repeated_measures != None.
    let mut az = curvebook_ui_egui::dialogs_canvas::AnalyzeDialogState::default();
    az.open_for_data_sheet(doc.data_sheet(&ds_id).ok_or("missing ds")?);
    az.select_catalog_entry("stats.factorial_anova");
    az.factorial_repeated_measures = RepeatedMeasuresDesign::RowFactorMatched;
    let built_rm = az.build_analysis_kind().ok_or("expected built factorial RM kind")?;
    assert!(matches!(
        built_rm,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
            ..
        })
    ));

    // 2. New analysis via Analyze picker -> Edit Parameters (pending_create == true):
    // enabling RM sets GG, disabling RM clears to None, enabling RM via RM tab sets GG,
    // explicit None is preserved across RM axis switches.
    let mut app = UiApp::from_session(Session::from_document(doc));
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc_snap, &ds_id));
    let mut drv = make_commit_driver(app);
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    drv.click_widget_id("modal.ok")?;
    assert!(drv.state().app.canvas_dialogs.edit_params.pending_create);

    drv.click_widget_id("edit.paired_or_matched")?;
    assert!(matches!(
        drv.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind),
        Some(AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
            ..
        }))
    ));

    // Returning RM to None clears sphericity_correction back to None.
    drv.click_widget_id("edit.paired_or_matched")?;
    assert!(matches!(
        drv.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind),
        Some(AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::None,
            sphericity_correction: RmSphericityCorrection::None,
            ..
        }))
    ));

    // Enabling RM again defaults to GG and commits with GG.
    drv.click_widget_id("edit.paired_or_matched")?;
    drv.click_widget_id("modal.ok")?;
    let rs_gg = drv.state().app.document().result_sheets.last().ok_or("missing created GG result")?;
    assert!(matches!(
        rs_gg.analysis.kind,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
            ..
        })
    ));

    // 3. New analysis where user explicitly overrides sphericity to None, then switches RM axis -> stays None.
    let doc_snap2 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc_snap2, &ds_id));
    sync_app_to_driver(&mut drv);
    drv.click_widget_id("analyze.entry.stats.factorial_anova")?;
    drv.click_widget_id("modal.ok")?;
    if matches!(drv.state().app.canvas_dialogs.active_dialog, curvebook_ui_egui::dialogs_canvas::ActiveDialog::DuplicateAnalysisPrompt { .. }) {
        drv.click_widget_id("modal.ok")?;
    }
    assert!(drv.state().app.canvas_dialogs.edit_params.pending_create);
    drv.click_widget_id("edit.paired_or_matched")?;
    drv.click_widget_id("edit.tab.repeated_measures")?;
    drv.click_widget_id("edit.fac.sphericity.none")?;
    drv.click_widget_id("edit.fac.rm.col")?;
    assert!(matches!(
        drv.state().app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind),
        Some(AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            sphericity_correction: RmSphericityCorrection::None,
            ..
        }))
    ));
    drv.click_widget_id("modal.ok")?;
    let saved_none_id = drv.state().app.document().result_sheets.last().ok_or("missing explicit None result")?.id.clone();
    assert!(matches!(
        drv.state().app.document().result_sheet(&saved_none_id).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            sphericity_correction: RmSphericityCorrection::None,
            ..
        })
    ));

    // 4. Editing an existing saved RM analysis with sphericity_correction: None NEVER silently adds GG.
    let doc_snap3 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_snap3, &saved_none_id));
    sync_app_to_driver(&mut drv);
    assert!(!drv.state().app.canvas_dialogs.edit_params.pending_create);
    drv.click_widget_id("edit.tab.repeated_measures")?;
    drv.click_widget_id("edit.fac.rm.row")?;
    drv.click_widget_id("modal.ok")?;
    assert!(matches!(
        drv.state().app.document().result_sheet(&saved_none_id).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::None,
            ..
        })
    ));
    Ok(())
}

#[test]
fn backdrop_click_dismisses_clean_transform_and_stats_modals_but_keeps_dirty_forms() -> TestRes {
    let mut drv = ShellFixture::all_eight_archetypes().into_driver(1280.0, 800.0);
    let backdrop_pt = egui::Pos2::new(6.0, 6.0);

    // 1. Standalone Transform Values: hugs content height (< 560 pt, fill_scroll_height = false),
    // closes on clean backdrop click, and stays open when dirty.
    open_transform_modal(&mut drv, "ds-xy", TransformModalKind::TransformValues)?;
    let dlg_rect = drv.frame_meta().find_by_widget_id("dialog.transform").ok_or("missing dialog.transform")?.clipped_rect;
    assert!(dlg_rect.height() < 560.0, "Transform Values should hug content height, got {:.1}pt", dlg_rect.height());
    drv.click_at(backdrop_pt)?;
    assert_eq!(drv.state().views.transform_modals.open_kind, None, "clean Transform Values must dismiss on backdrop click");

    open_transform_modal(&mut drv, "ds-xy", TransformModalKind::TransformValues)?;
    click_seq(&mut drv, &["edit.transform.x_transform", "edit.transform.x_transform.log10"])?;
    drv.click_at(backdrop_pt)?;
    assert_eq!(
        drv.state().views.transform_modals.open_kind,
        Some(TransformModalKind::TransformValues),
        "dirty Transform Values must NOT dismiss on backdrop click"
    );
    drv.click_widget_id("modal.cancel")?;
    assert_eq!(drv.state().views.transform_modals.open_kind, None);

    // 2. Stats modal (Row Statistics via show_analysis_modal): clean dismisses on backdrop, dirty stays open.
    let rs_out =
        drv.state_mut().app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-grp", "kind": "row_statistics" })).map_err(err_str)?;
    let rs_id = SheetId::new(rs_out.payload["sheet_id"].as_str().ok_or("missing row_stats sheet_id")?);
    let snap = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&snap, &rs_id));
    sync_app_to_driver(&mut drv);
    drv.click_at(backdrop_pt)?;
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None, "clean Row Statistics modal must dismiss on backdrop click");

    let snap2 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&snap2, &rs_id));
    sync_app_to_driver(&mut drv);
    click_seq(&mut drv, &["edit.row_stats.summary", "edit.row_stats.summary.median_percentiles"])?;
    drv.click_at(backdrop_pt)?;
    assert!(
        matches!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "dirty Row Statistics modal must NOT dismiss on backdrop click"
    );
    drv.click_widget_id("modal.cancel")?;
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);

    // 3. One-Way ANOVA modal (stat_anova_modal): clean dismisses on backdrop.
    let anova_out =
        drv.state_mut().app.execute_command("analysis.run", json!({ "source_sheet_id": "ds-col", "kind": "one_way_anova" })).map_err(err_str)?;
    let anova_id = SheetId::new(anova_out.payload["sheet_id"].as_str().ok_or("missing anova sheet_id")?);
    let snap3 = drv.state().app.document().clone();
    assert!(drv.state_mut().app.canvas_dialogs.open_edit_parameters(&snap3, &anova_id));
    sync_app_to_driver(&mut drv);
    drv.click_at(backdrop_pt)?;
    assert_eq!(drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::None, "clean ANOVA modal must dismiss on backdrop click");

    // 4. Manage Variables modal: clean dismisses on backdrop.
    drv.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": "ds-mv" })).map_err(err_str)?;
    let ds_mv = drv.state().app.document().data_sheet(&SheetId::new("ds-mv")).ok_or("missing ds-mv")?.clone();
    drv.state_mut().app.grid.variables_dialog.open_for_column(&ds_mv, 0);
    drv.state_mut().app.egui_views.manage_vars_modal.target_sheet_id = Some(SheetId::new("ds-mv"));
    sync_app_to_driver(&mut drv);
    assert!(drv.state().app.grid.variables_dialog.open);
    drv.click_at(backdrop_pt)?;
    assert!(!drv.state().app.grid.variables_dialog.open, "clean Manage Variables modal must dismiss on backdrop click");

    Ok(())
}
