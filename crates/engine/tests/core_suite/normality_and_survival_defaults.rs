#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, MultipleVariablesTable, MultiplicityMethod,
    MultiplicitySpec, ProjectDocument, ResultSheet, ResultStatus, SheetId, SubcolumnMode, SurvivalAnalysisSpec, SurvivalTable, TableArchetype,
    VariableRole,
};
use curvebook_engine::Session;
use curvebook_format::{open_project_bytes, save_project_bytes};
use serde_json::json;

fn seed_column_doc() -> ProjectDocument {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 9).expect("col");
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Drug");
    let a = [1.2, 1.8, 2.5, 3.9, 6.2, 10.5, 18.0, 31.0, 44.0];
    let b = [2.1, 3.0, 4.4, 6.8, 10.2, 16.5, 25.0, 42.0, 58.0];
    for r in 0..9 {
        col.data_sets[0].cells[r][0] = Cell::number(a[r]);
        col.data_sets[1].cells[r][0] = Cell::number(b[r]);
    }
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(DataSheet::new("col-1", "Assay", TableArchetype::Column(col)).expect("ds")).expect("add");
    doc
}

fn seed_survival_doc() -> ProjectDocument {
    let mut s1 = SurvivalTable::new(1, 4).expect("s1");
    s1.cohorts[0].title = String::from("Single");
    for (r, &(t, ev)) in [(2.0, 1.0), (4.0, 1.0), (6.0, 0.0), (8.0, 1.0)].iter().enumerate() {
        s1.times[r] = Cell::number(t);
        s1.cohorts[0].cells[r][0] = Cell::number(ev);
    }

    let mut s2 = SurvivalTable::new(2, 8).expect("s2");
    s2.cohorts[0].title = String::from("Vehicle");
    s2.cohorts[1].title = String::from("Drug");
    for (r, &(t, ev)) in [(2.0, 1.0), (4.0, 1.0), (6.0, 0.0), (8.0, 1.0)].iter().enumerate() {
        s2.times[r] = Cell::number(t);
        s2.cohorts[0].cells[r][0] = Cell::number(ev);
    }
    for (i, &(t, ev)) in [(3.0, 1.0), (7.0, 1.0), (9.0, 0.0), (12.0, 1.0)].iter().enumerate() {
        s2.times[4 + i] = Cell::number(t);
        s2.cohorts[1].cells[4 + i][0] = Cell::number(ev);
    }

    let mut s3 = SurvivalTable::new(3, 12).expect("s3");
    s3.cohorts[0].title = String::from("Vehicle");
    s3.cohorts[1].title = String::from("LowDose");
    s3.cohorts[2].title = String::from("HighDose");
    for (r, &(t, ev)) in [(2.0, 1.0), (4.0, 1.0), (6.0, 1.0), (8.0, 0.0)].iter().enumerate() {
        s3.times[r] = Cell::number(t);
        s3.cohorts[0].cells[r][0] = Cell::number(ev);
    }
    for (i, &(t, ev)) in [(3.0, 1.0), (6.0, 1.0), (9.0, 0.0), (11.0, 1.0)].iter().enumerate() {
        s3.times[4 + i] = Cell::number(t);
        s3.cohorts[1].cells[4 + i][0] = Cell::number(ev);
    }
    for (i, &(t, ev)) in [(5.0, 0.0), (10.0, 1.0), (14.0, 1.0), (18.0, 0.0)].iter().enumerate() {
        s3.times[8 + i] = Cell::number(t);
        s3.cohorts[2].cells[8 + i][0] = Cell::number(ev);
    }

    let mut mv = MultipleVariablesTable::new(4, 9).expect("mv");
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[2].title = String::from("Arm2");
    mv.variables[3].title = String::from("Arm3");
    mv.variables[2].lock_role(VariableRole::Categorical);
    mv.variables[3].lock_role(VariableRole::Categorical);
    let arm2 = ["A", "A", "A", "A", "B", "B", "B", "B", "B"];
    let arm3 = ["Ctrl", "Ctrl", "Ctrl", "Low", "Low", "Low", "High", "High", "High"];
    for r in 0..9 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64 * 2.0);
        mv.variables[1].cells[r] = Cell::number(if r % 3 == 2 { 0.0 } else { 1.0 });
        mv.variables[2].cells[r] = Cell::text(arm2[r]);
        mv.variables[3].cells[r] = Cell::text(arm3[r]);
    }

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(DataSheet::new("surv-1", "Surv1", TableArchetype::Survival(s1)).expect("ds1")).expect("add1");
    doc.add_data_sheet(DataSheet::new("surv-2", "Surv2", TableArchetype::Survival(s2)).expect("ds2")).expect("add2");
    doc.add_data_sheet(DataSheet::new("surv-3", "Surv3", TableArchetype::Survival(s3)).expect("ds3")).expect("add3");
    doc.add_data_sheet(DataSheet::new("mv-surv", "MV Surv", TableArchetype::MultipleVariables(mv)).expect("dsmv")).expect("addmv");
    doc
}

#[test]
fn descriptive_and_normality_defaults_and_legacy_sp4_3_reopen_rerun() {
    let mut session = Session::from_document(seed_column_doc());

    // 1. New Descriptive analysis defaults run_normality_battery = false (no normality/QQ tabs).
    session.execute("stats.run", json!({ "sheet_id": "res-desc-new", "source_sheet_id": "col-1", "kind": "descriptive" })).expect("run descriptive");
    let rs_desc = session.document().result_sheet(&SheetId::new("res-desc-new")).expect("res-desc-new");
    assert_eq!(rs_desc.status, ResultStatus::UpToDate);
    assert!(matches!(&rs_desc.analysis.kind, AnalysisKind::DescriptiveStats(d) if !d.run_normality_battery && !d.normality_only));
    assert!(rs_desc.tabs.iter().all(|t| t.id != "normality" && t.id != "normal-qq"));

    // Save and reopen preserves `run_normality_battery: false` on new analyses.
    let saved_new = save_project_bytes(session.document()).expect("save new");
    let reopened_new = open_project_bytes(&saved_new).expect("reopen new");
    let rs_new_reopen = reopened_new.result_sheet(&SheetId::new("res-desc-new")).expect("reopen res-desc-new");
    assert!(matches!(&rs_new_reopen.analysis.kind, AnalysisKind::DescriptiveStats(d) if !d.run_normality_battery));

    // 2. Standalone `normality` shorthand explicitly enables battery + normality_only + Q-Q tabs.
    session.execute("stats.run", json!({ "sheet_id": "res-norm", "source_sheet_id": "col-1", "kind": "normality" })).expect("run normality");
    let rs_norm = session.document().result_sheet(&SheetId::new("res-norm")).expect("res-norm");
    assert!(matches!(
        &rs_norm.analysis.kind,
        AnalysisKind::DescriptiveStats(d) if d.run_normality_battery && d.normality_only && d.emit_qq_tabs
    ));
    assert_eq!(rs_norm.tabs[0].id, "normal-qq");
    assert_eq!(rs_norm.tabs[1].id, "normality");
    assert_eq!(rs_norm.tabs[1].row_labels[0], "Shapiro-Wilk W");

    // 3. Legacy `.curvebook` omitting `run_normality_battery` deserializes as `true` and reruns with normality tab (SP4.3).
    let legacy_desc_spec: DescriptiveSpec =
        serde_json::from_str(r#"{"aggregation":"RowMeans","custom_upper_percentile":null,"hypothetical_value":null}"#).expect("legacy desc");
    assert!(legacy_desc_spec.run_normality_battery);
    let mut legacy_doc = seed_column_doc();
    let spec = AnalysisSpec::new("res-desc-legacy", "col-1", AnalysisKind::DescriptiveStats(legacy_desc_spec)).expect("spec");
    legacy_doc.add_result_sheet(ResultSheet::new(spec).expect("rs")).expect("add");
    let mut legacy_session = Session::from_document(legacy_doc);
    legacy_session.execute("analysis.run", json!({ "sheet_id": "res-desc-legacy" })).expect("rerun legacy desc");
    let rs_leg = legacy_session.document().result_sheet(&SheetId::new("res-desc-legacy")).expect("res-desc-legacy");
    assert!(matches!(&rs_leg.analysis.kind, AnalysisKind::DescriptiveStats(d) if d.run_normality_battery));
    assert!(rs_leg.tabs.iter().any(|t| t.id == "normality"));
    assert!(rs_leg.lookup_scalar("ShapiroWilkW", Some(0)).is_some());
}

#[test]
fn km_multiplicity_defaults_to_holm_for_three_plus_cohorts_and_none_for_two_or_fewer() {
    let mut session = Session::from_document(seed_survival_doc());

    // 1. 3-cohort Survival table omitting multiplicity -> HolmBonferroni.
    session.execute("stats.run", json!({ "sheet_id": "km-3-def", "source_sheet_id": "surv-3", "kind": "kaplan_meier" })).expect("km-3-def");
    let km3 = session.document().result_sheet(&SheetId::new("km-3-def")).expect("km-3-def");
    assert!(matches!(
        &km3.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::HolmBonferroni
    ));
    let rep3 = session
        .execute("result.generateReport", json!({ "result_sheet_id": "km-3-def", "format": "plain", "scope": "methods" }))
        .expect("report km-3-def");
    assert!(rep3.payload["report"].as_str().unwrap_or("").contains("Holm"));

    // 2. 3-cohort Survival table with explicit `"multiplicity": "none"` honors override.
    session
        .execute("stats.run", json!({ "sheet_id": "km-3-none", "source_sheet_id": "surv-3", "kind": "kaplan_meier", "multiplicity": "none" }))
        .expect("km-3-none");
    let km3_none = session.document().result_sheet(&SheetId::new("km-3-none")).expect("km-3-none");
    assert!(matches!(
        &km3_none.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::None
    ));

    // 3. 3-cohort Survival table narrowed to 2 cohorts via selected_data_sets -> None, no multiplicity prose.
    session
        .execute("stats.run", json!({ "sheet_id": "km-3-sub2", "source_sheet_id": "surv-3", "kind": "kaplan_meier", "selected_data_sets": [0, 1] }))
        .expect("km-3-sub2");
    let km3_sub2 = session.document().result_sheet(&SheetId::new("km-3-sub2")).expect("km-3-sub2");
    assert!(matches!(
        &km3_sub2.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::None
    ));

    // 4. 2-cohort and 1-cohort Survival tables -> None, with NO multiplicity prose in results or methods-report.
    for (sid, src) in [("km-2-def", "surv-2"), ("km-1-def", "surv-1")] {
        session.execute("stats.run", json!({ "sheet_id": sid, "source_sheet_id": src, "kind": "kaplan_meier" })).expect(sid);
        let rs = session.document().result_sheet(&SheetId::new(sid)).expect(sid);
        assert!(matches!(
            &rs.analysis.kind,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::None
        ));
        assert!(rs.tabs.iter().all(|t| t.id != "survival-pairwise"));
        let rep = session.execute("result.generateReport", json!({ "result_sheet_id": sid, "format": "plain", "scope": "methods" })).expect("report");
        let txt = rep.payload["report"].as_str().unwrap_or("");
        assert!(!txt.contains("multiplicity") && !txt.contains("post-hoc") && !txt.contains("Holm"), "{sid} leaked multiplicity prose: {txt}");
    }

    // 5. MultipleVariables KM: 2-level group -> None; 3-level group -> HolmBonferroni.
    session
        .execute(
            "stats.run",
            json!({ "sheet_id": "km-mv-2", "source_sheet_id": "mv-surv", "kind": "kaplan_meier", "mv_time_column": 0, "mv_status_column": 1, "mv_group_column": 2 }),
        )
        .expect("km-mv-2");
    let km_mv2 = session.document().result_sheet(&SheetId::new("km-mv-2")).expect("km-mv-2");
    assert!(matches!(
        &km_mv2.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::None
    ));

    session
        .execute(
            "stats.run",
            json!({ "sheet_id": "km-mv-3", "source_sheet_id": "mv-surv", "kind": "kaplan_meier", "mv_time_column": 0, "mv_status_column": 1, "mv_group_column": 3 }),
        )
        .expect("km-mv-3");
    let km_mv3 = session.document().result_sheet(&SheetId::new("km-mv-3")).expect("km-mv-3");
    assert!(matches!(
        &km_mv3.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::HolmBonferroni
    ));

    // 6. Legacy saved 3-cohort KM with MultiplicityMethod::None reopens and reruns unchanged (SP4.3).
    let saved = save_project_bytes(session.document()).expect("save survival doc");
    let reopened_doc = open_project_bytes(&saved).expect("reopen survival doc");
    let mut reopened = Session::from_document(reopened_doc);
    reopened.execute("analysis.run", json!({ "sheet_id": "km-3-none" })).expect("rerun legacy km-3-none");
    let rerun_none = reopened.document().result_sheet(&SheetId::new("km-3-none")).expect("km-3-none");
    assert!(matches!(
        &rerun_none.analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.method == MultiplicityMethod::None
    ));
    let _ = (SubcolumnMode::Single, MultiplicitySpec::default());
}

/// `CB-2121`: a survival table coded 2 = event, 1 = censored keeps those codes whatever else the
/// analysis sets, in the results and in the methods text.
#[test]
fn survival_table_codes_apply_to_every_code_the_analysis_leaves_unset() {
    let mut session = Session::new();
    session
        .execute("sheet.createData", json!({ "sheet_id": "d", "kind": "survival", "rows": 4, "cols": 1, "event_code": 2, "censored_code": 1 }))
        .expect("table");
    session.execute("table.setXCells", json!({ "sheet_id": "d", "values": [1, 2, 3, 4] })).expect("times");
    let edits: Vec<_> = [2, 2, 1, 1].iter().enumerate().map(|(row, v)| json!({ "row": row, "col": 0, "subcol": 0, "value": v })).collect();
    session.execute("table.setCells", json!({ "sheet_id": "d", "edits": edits })).expect("status");
    let options = [json!({}), json!({ "treat_other_as": "Censor" }), json!({ "treat_other_as": "Event" }), json!({ "event_code": 2.0 })];
    for (i, extra) in options.iter().enumerate() {
        let id = format!("km-{i}");
        let mut params = json!({ "sheet_id": id, "source_sheet_id": "d", "kind": "kaplan_meier" });
        params.as_object_mut().expect("object").extend(extra.as_object().expect("object").clone());
        session.execute("stats.run", params).expect("km");
        let res = session.document().result_sheet(&SheetId::new(id.as_str())).expect("result");
        let accounting = res.observation_accounting.as_ref().expect("accounting");
        assert_eq!((accounting.events, accounting.censored), (Some(2), Some(2)), "{extra}");
        let methods = curvebook_engine::methods_report::generate_methods_report(
            session.document(),
            &SheetId::new(id.as_str()),
            curvebook_engine::methods_report::ReportFormat::PlainText,
        )
        .expect("methods");
        assert_eq!(methods.contains("event=2, censored=1"), i > 0, "{extra}: {methods}");
    }
}
