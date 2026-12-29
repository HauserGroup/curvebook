use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, ErrorCode, ProjectDocument, TableArchetype};
use serde_json::json;

use super::*;
use crate::ExternalPathPolicy;
use crate::Session;
use crate::cmd::CommandGroup;
use curvebook_doc::TableKind;

fn session_with_col_data() -> Session {
    let mut doc = ProjectDocument::new("Analysis Unit Test").unwrap();
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    table.data_sets[0].title = String::from("Ctrl");
    table.data_sets[1].title = String::from("Drug");
    for (r, &v) in [10.0, 11.0, 12.0, 10.5].iter().enumerate() {
        table.data_sets[0].cells[r][0] = Cell::number(v);
    }
    for (r, &v) in [20.0, 21.0, 22.0, 20.5].iter().enumerate() {
        table.data_sets[1].cells[r][0] = Cell::number(v);
    }
    let ds = DataSheet::new("col1", "Groups", TableArchetype::Column(table)).unwrap();
    doc.add_data_sheet(ds).unwrap();
    Session::from_document(doc)
}

#[test]
fn registry_contains_all_analysis_commands() {
    assert_eq!(specs().len(), 17);
    assert!(specs().iter().any(|s| s.id == "stats.pvalueStack"));
    assert!(specs().iter().any(|s| s.id == "fit.saveUserEquation"));
    assert!(specs().iter().any(|s| s.id == "fit.cloneBuiltinEquation"));
    for spec in specs() {
        assert_eq!(spec.group, CommandGroup::Analysis);
        assert!(!spec.summary.is_empty());
        assert!(!spec.beginner.is_empty());
    }
}

#[test]
fn runs_stats_generates_atomic_report_and_enforces_errors() {
    let mut session = session_with_col_data();
    let res = session
        .execute("stats.run", json!({ "source_sheet_id": "col1", "sheet_id": "t1", "kind": "unpaired_t" }))
        .expect("unpaired t-test must succeed");
    assert!(res.mutated);
    assert_eq!(res.payload["sheet_id"], json!("t1"));

    let out_dir = std::env::temp_dir().join(format!("cb_ana_test_{}", std::process::id()));
    let report_path = out_dir.join("methods.md");
    let rep = session
        .execute(
            "result.generateReport",
            json!({ "result_sheet_id": "t1", "format": "markdown", "path": report_path.to_string_lossy(), "return_bytes": true }),
        )
        .expect("report write must succeed");
    assert!(report_path.exists());
    assert_eq!(rep.payload["format"], json!("markdown"));
    assert_eq!(rep.payload["scope"], json!("full"));
    assert!(rep.payload["report"].as_str().unwrap_or_default().contains("Study Context and Data Provenance"));
    let rep_disk_only = session
        .execute("result.generateReport", json!({ "result_sheet_id": "t1", "format": "markdown", "path": report_path.to_string_lossy() }))
        .expect("disk-only report write must succeed");
    assert!(rep_disk_only.payload.get("report").is_none(), "omitting return_bytes with path must omit inline report text");
    let _ = std::fs::remove_dir_all(&out_dir);

    let methods_rep = session
        .execute("result.generateReport", json!({ "result_sheet_id": "t1", "format": "markdown", "scope": "methods" }))
        .expect("methods scope report must succeed");
    assert_eq!(methods_rep.payload["scope"], json!("methods"));
    let methods_text = methods_rep.payload["report"].as_str().unwrap_or_default();
    assert!(methods_text.contains(env!("CARGO_PKG_VERSION")));
    assert!(!methods_text.contains("Study Context and Data Provenance") && !methods_text.contains("t1"));

    let bad_scope =
        session.execute("result.generateReport", json!({ "result_sheet_id": "t1", "scope": "bogus" })).expect_err("unknown report scope must fail");
    assert_eq!(bad_scope.code, ErrorCode::BadInput);

    let bad_fmt =
        session.execute("result.generateReport", json!({ "result_sheet_id": "t1", "format": "docx" })).expect_err("unknown report format must fail");
    assert_eq!(bad_fmt.code, ErrorCode::BadInput);

    let empty_analyze = Session::new().execute("analyze.run", json!({})).expect("analyze.run works on empty session");
    assert_eq!(empty_analyze.payload["recalculated_sheets"], json!(0));
}

#[test]
fn update_params_multiplicity_preserves_threshold_and_aligns_ci_with_confidence() {
    let mut doc = ProjectDocument::new("RV-65 Engine Post-Hoc").unwrap();
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    for (idx, (title, vals)) in
        [("Ctrl", [10.0, 11.0, 10.5, 9.5]), ("Low", [13.0, 14.0, 13.5, 12.5]), ("High", [18.0, 19.0, 18.5, 17.5])].into_iter().enumerate()
    {
        table.data_sets[idx].title = String::from(title);
        for (r, v) in vals.into_iter().enumerate() {
            table.data_sets[idx].cells[r][0] = Cell::number(v);
        }
    }
    doc.add_data_sheet(DataSheet::new("col3", "Three Groups", TableArchetype::Column(table)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    // CB-084: Conflicting FWER `confidence_percent` (95%) and `alpha` (0.01) must fail cleanly.
    session
        .execute(
            "stats.run",
            json!({
                "source_sheet_id": "col3",
                "sheet_id": "anova_conflict",
                "kind": "one_way_anova",
                "confidence_percent": 95.0,
                "multiplicity": "tukey",
                "alpha": 0.01
            }),
        )
        .expect_err("conflicting FWER confidence_percent and alpha must be rejected");

    // Passing `alpha: 0.01` without `confidence_percent` unifies `confidence_percent` to 99%.
    session
        .execute(
            "stats.run",
            json!({
                "source_sheet_id": "col3",
                "sheet_id": "anova1",
                "kind": "one_way_anova",
                "multiplicity": "tukey",
                "alpha": 0.01,
                "report_confidence_intervals": false
            }),
        )
        .expect("initial one-way ANOVA must succeed");

    // Updating `multiplicity` by string name preserves unified `threshold = 0.01` (99% CI) and `report_confidence_intervals = false`.
    session
        .execute("analysis.updateParams", json!({ "sheet_id": "anova1", "params": { "multiplicity": "bonferroni" } }))
        .expect("multiplicity method update must succeed");

    let anova_id = SheetId::from("anova1");
    let spec = session.document().result_sheet(&anova_id).expect("result sheet exists").analysis.clone();
    assert!(matches!(spec.kind, AnalysisKind::OneWayAnova(_)));
    if let AnalysisKind::OneWayAnova(ref ow) = spec.kind {
        assert_eq!(ow.multiplicity.method, MultiplicityMethod::Bonferroni);
        assert!((ow.multiplicity.threshold - 0.01).abs() < 1e-12);
        assert!((spec.confidence_level.percent() - 99.0).abs() < 1e-12);
        assert!(!ow.multiplicity.report_confidence_intervals);
    }

    // Re-enabling CIs at 95% confidence synchronizes FWER `threshold` to 0.05 and headers to 95% CI.
    session
        .execute(
            "analysis.updateParams",
            json!({ "sheet_id": "anova1", "confidence_percent": 95.0, "params": { "report_confidence_intervals": true } }),
        )
        .expect("confidence update must succeed");

    let res95 = session.document().result_sheet(&anova_id).expect("result sheet exists");
    if let AnalysisKind::OneWayAnova(ref ow) = res95.analysis.kind {
        assert!((ow.multiplicity.threshold - 0.05).abs() < 1e-12);
    }
    let mc_tab = res95.tabs.iter().find(|t| t.id == "multiple-comparisons").expect("post-hoc tab present");
    assert!(
        mc_tab.column_headers.iter().any(|h| h.contains("95%") && h.contains("CI")),
        "headers must advertise 95% CI: {:?}",
        mc_tab.column_headers
    );

    // FDR (`benjamini_hochberg`) decouples target `Q` (`alpha: 0.01`) from CI `confidence_percent` (99% vs 95%).
    session
        .execute(
            "analysis.updateParams",
            json!({ "sheet_id": "anova1", "confidence_percent": 99.0, "params": { "multiplicity": "benjamini_hochberg", "alpha": 0.02 } }),
        )
        .expect("FDR update with independent Q must succeed");
    let res_fdr = session.document().result_sheet(&anova_id).expect("result sheet exists");
    if let AnalysisKind::OneWayAnova(ref ow) = res_fdr.analysis.kind {
        assert_eq!(ow.multiplicity.method, MultiplicityMethod::BenjaminiHochbergFdr);
        assert!((ow.multiplicity.threshold - 0.02).abs() < 1e-12);
        assert!((res_fdr.analysis.confidence_level.percent() - 99.0).abs() < 1e-12);
    }
    let mc_tab_fdr = res_fdr.tabs.iter().find(|t| t.id == "multiple-comparisons").expect("post-hoc tab present");
    assert!(mc_tab_fdr.column_headers.iter().any(|h| h.contains("99% CI")), "FDR headers must advertise 99% CI: {:?}", mc_tab_fdr.column_headers);
}

#[test]
fn xy_bland_altman_and_glm_parameter_validation_matches_stats_contract() {
    use curvebook_doc::SubcolumnMode;

    let mut doc = ProjectDocument::new("XY BA and GLM").unwrap();

    let mut xy1 = XyTable::new(SubcolumnMode::Single, 1, 5).unwrap();
    let mut xy2 = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    for r in 0..5 {
        let x = (r + 1) as f64;
        xy1.x_cells[r][0] = Cell::number(x);
        xy1.data_sets[0].cells[r][0] = Cell::number(x + 0.5 * ((r % 2) as f64));
        xy2.x_cells[r][0] = Cell::number(x);
        xy2.data_sets[0].cells[r][0] = Cell::number(1.0 + 2.0 * x + ((r % 2) as f64) * 0.1);
        xy2.data_sets[1].cells[r][0] = Cell::number(10.0 + 3.0 * x - ((r % 2) as f64) * 0.1);
    }
    let xy_sum = XyTable::new(SubcolumnMode::MeanSdN, 1, 5).unwrap();

    doc.add_data_sheet(DataSheet::new("xy1", "Single XY", TableArchetype::Xy(xy1)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new("xy2", "Multi XY", TableArchetype::Xy(xy2)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new("xysum", "Summary XY", TableArchetype::Xy(xy_sum)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    // Audit #4: Bland-Altman on 1-dataset XY keeps (0, 1) valid and rejects invalid pairs.
    session
        .execute("analysis.run", json!({ "source_sheet_id": "xy1", "sheet_id": "ba1", "kind": "bland_altman" }))
        .expect("single-dataset XY Bland-Altman (0, 1) must succeed");
    for bad in [json!({"column_a": 99, "column_b": 99}), json!({"column_a": 0, "column_b": 0}), json!({"column_a": 0, "column_b": 2})] {
        let mut req = json!({ "source_sheet_id": "xy1", "kind": "bland_altman" });
        req.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        let err = session.execute("analysis.run", req).expect_err("invalid single-XY Bland-Altman must fail");
        assert_eq!(err.code, ErrorCode::BadInput);
    }

    // Audit #4: Bland-Altman on 2-dataset XY accepts (0, 1) and rejects equal or out-of-range indices.
    session
        .execute("analysis.run", json!({ "source_sheet_id": "xy2", "sheet_id": "ba2", "kind": "bland_altman", "column_a": 0, "column_b": 1 }))
        .expect("2-dataset XY Bland-Altman (0, 1) must succeed");
    for bad in [json!({"column_a": 1, "column_b": 1}), json!({"column_a": 0, "column_b": 2})] {
        let mut req = json!({ "source_sheet_id": "xy2", "kind": "bland_altman" });
        req.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        let err = session.execute("analysis.run", req).expect_err("invalid multi-XY Bland-Altman must fail");
        assert_eq!(err.code, ErrorCode::BadInput);
    }

    // Audit #13: XY GLM rejects pre-summarized XY tables and invalid column selections.
    let sum_err =
        session.execute("analysis.run", json!({ "source_sheet_id": "xysum", "kind": "linear_glm" })).expect_err("pre-summarized XY GLM must fail");
    assert_eq!(sum_err.code, ErrorCode::BadInput);

    session
        .execute(
            "analysis.run",
            json!({ "source_sheet_id": "xy2", "sheet_id": "glm-ok", "kind": "linear_glm", "selected_data_sets": [1], "response_column": 1, "predictor_columns": [0] }),
        )
        .expect("valid XY GLM with dataset 1 and X predictor 0 must succeed");
    session
        .execute("analysis.run", json!({ "source_sheet_id": "xy2", "sheet_id": "glm-default", "kind": "linear_glm", "selected_data_sets": [1] }))
        .expect("default_glm placeholder [1] + selected_data_sets [1] must remain valid");

    let bad_pred = session
        .execute(
            "analysis.run",
            json!({ "source_sheet_id": "xy2", "kind": "linear_glm", "selected_data_sets": [1], "response_column": 1, "predictor_columns": [99] }),
        )
        .expect_err("impossible predictor [99] on XY GLM must fail");
    assert_eq!(bad_pred.code, ErrorCode::BadInput);

    let empty_pred = session
        .execute("analysis.run", json!({ "source_sheet_id": "xy2", "kind": "linear_glm", "predictor_columns": [] }))
        .expect_err("empty predictor_columns must fail with InsufficientData");
    assert_eq!(empty_pred.code, ErrorCode::InsufficientData);

    let mismatch_resp = session
        .execute("analysis.run", json!({ "source_sheet_id": "xy2", "kind": "linear_glm", "selected_data_sets": [0], "response_column": 1 }))
        .expect_err("mismatched response_column must fail");
    assert_eq!(mismatch_resp.code, ErrorCode::BadInput);

    let update_err = session
        .execute("analysis.updateParams", json!({ "sheet_id": "glm-ok", "params": { "predictor_columns": [99] } }))
        .expect_err("updateParams with invalid predictor_columns must fail cleanly");
    assert_eq!(update_err.code, ErrorCode::BadInput);
}

#[test]
fn all_descriptor_shorthands_resolve_and_validate_domain_and_table_compat() {
    use curvebook_doc::{ALL_ANALYSIS_DESCRIPTORS, AnalysisDomainKind, AnalysisKindId, descriptor_by_shorthand};

    let empty = json!({});
    for desc in &ALL_ANALYSIS_DESCRIPTORS {
        let expected_domain = match desc.domain {
            AnalysisDomainKind::Transform => AnalysisDomain::TransformOnly,
            AnalysisDomainKind::Stats => AnalysisDomain::StatsOnly,
            AnalysisDomainKind::Fit => AnalysisDomain::FitOnly,
        };
        assert_eq!(domain_prefix(expected_domain), desc.domain.default_sheet_prefix());

        for &shorthand in desc.shorthands {
            assert_eq!(descriptor_by_shorthand(shorthand).map(|d| d.id), Some(desc.id), "descriptor lookup mismatch for `{shorthand}`");
            let resolved = resolve_kind_shorthand(shorthand, &empty, None, &ExternalPathPolicy::RejectExternal)
                .unwrap_or_else(|err| panic!("shorthand `{shorthand}` failed to resolve: {err}"));
            assert_eq!(resolved.id(), desc.id, "AnalysisKindId mismatch for `{shorthand}`");
            assert_eq!(resolved.descriptor().domain, desc.domain, "domain mismatch for `{shorthand}`");

            for tk in TableKind::ALL {
                let compat_res = validate_domain_and_compat(&resolved, expected_domain, tk);
                let any_res = validate_domain_and_compat(&resolved, AnalysisDomain::Any, tk);
                assert_eq!(compat_res.is_ok(), resolved.is_compatible_with(tk));
                assert_eq!(any_res.is_ok(), resolved.is_compatible_with(tk));
                if let Err(err) = compat_res {
                    assert_eq!(err.code, ErrorCode::Conflict);
                }
                for wrong_domain in [AnalysisDomain::TransformOnly, AnalysisDomain::StatsOnly, AnalysisDomain::FitOnly] {
                    if wrong_domain != expected_domain {
                        let err = validate_domain_and_compat(&resolved, wrong_domain, tk).expect_err("wrong domain must fail");
                        assert_eq!(err.code, ErrorCode::BadInput);
                    }
                }
            }
        }
    }

    let eq_kind =
        resolve_kind_shorthand("one_phase_decay", &empty, None, &ExternalPathPolicy::RejectExternal).expect("built-in equation ID must resolve");
    assert_eq!(eq_kind.id(), AnalysisKindId::NonlinearRegression);
    assert!(eq_kind.descriptor().accepts_equation_id_shorthand);
}

#[test]
fn show_significance_stars_defaults_false_and_toggles_via_commands() {
    use curvebook_doc::ResultCell;

    let collect_stars = |session: &Session, id: &str| -> Vec<String> {
        session
            .document()
            .result_sheet(&SheetId::new(id))
            .expect("result sheet")
            .tabs
            .iter()
            .flat_map(|tab| tab.rows.iter())
            .flatten()
            .filter_map(|cell| match cell {
                ResultCell::PValue { stars, .. } => Some(stars.clone()),
                _ => None,
            })
            .collect()
    };

    let mut session = session_with_col_data();
    // 1. Default via `stats.run` -> `show_significance_stars == false` and all P-value stars empty.
    session.execute("stats.run", json!({ "source_sheet_id": "col1", "sheet_id": "t_default", "kind": "unpaired_t" })).expect("default unpaired_t");
    assert!(!session.document().result_sheet(&SheetId::new("t_default")).expect("t_default").analysis.show_significance_stars);
    let default_stars = collect_stars(&session, "t_default");
    assert!(!default_stars.is_empty(), "expected at least one PValue cell");
    assert!(default_stars.iter().all(String::is_empty), "default PValue stars must be empty, got {default_stars:?}");

    // 2. Opt-in via `analysis.run` -> `show_significance_stars == true` and non-empty stars.
    session
        .execute("analysis.run", json!({ "source_sheet_id": "col1", "sheet_id": "t_stars", "kind": "unpaired_t", "show_significance_stars": true }))
        .expect("opt-in unpaired_t");
    assert!(session.document().result_sheet(&SheetId::new("t_stars")).expect("t_stars").analysis.show_significance_stars);
    let opt_in_stars = collect_stars(&session, "t_stars");
    assert!(opt_in_stars.iter().any(|s| !s.is_empty()), "opt-in PValue stars must be populated, got {opt_in_stars:?}");

    // 3. Toggle on via `analysis.updateParams` (top-level), then toggle off via nested `params`.
    session
        .execute("analysis.updateParams", json!({ "sheet_id": "t_default", "show_significance_stars": true }))
        .expect("enable stars via updateParams");
    assert!(session.document().result_sheet(&SheetId::new("t_default")).expect("t_default").analysis.show_significance_stars);
    assert!(collect_stars(&session, "t_default").iter().any(|s| !s.is_empty()));

    session
        .execute("analysis.updateParams", json!({ "sheet_id": "t_default", "params": { "show_significance_stars": false } }))
        .expect("disable stars via updateParams params");
    assert!(!session.document().result_sheet(&SheetId::new("t_default")).expect("t_default").analysis.show_significance_stars);
    assert!(collect_stars(&session, "t_default").iter().all(String::is_empty));
}

#[test]
fn robust_spread_harrell_davis_and_shift_function_wire_and_report_honestly() {
    use crate::methods_report::{ReportFormat, generate_methods_report};

    let mut session = session_with_col_data();

    // 1. Descriptive stats with robust spread + Harrell-Davis quantiles + bootstrap CI.
    session
        .execute(
            "stats.run",
            json!({
                "source_sheet_id": "col1",
                "sheet_id": "desc_robust",
                "kind": "descriptive",
                "quantile_estimator": "harrell_davis",
                "visible_metrics": { "robust_spread": true },
                "bootstrap_ci": { "method": "bca", "resamples": 300, "seed": 11 }
            }),
        )
        .expect("descriptive robust spread + Harrell-Davis");
    let desc_res = session.document().result_sheet(&SheetId::new("desc_robust")).expect("desc_robust");
    assert!(desc_res.scalars.iter().any(|s| s.key == "MadUnscaled"));
    assert!(desc_res.scalars.iter().any(|s| s.key == "MadScaled"));
    assert!(desc_res.scalars.iter().any(|s| s.key == "RobustSn"));
    assert!(desc_res.scalars.iter().any(|s| s.key == "RobustQn"));
    assert!(desc_res.scalars.iter().any(|s| s.key == "BootstrapQ1Lower"));

    // 2. Doksum shift function via shorthand.
    session
        .execute(
            "stats.run",
            json!({
                "source_sheet_id": "col1",
                "sheet_id": "sf_res",
                "kind": "shift_function",
                "bootstrap_ci": { "method": "percentile", "resamples": 300, "seed": 17 }
            }),
        )
        .expect("doksum shift_function");
    let sf_res = session.document().result_sheet(&SheetId::new("sf_res")).expect("sf_res");
    assert!(sf_res.tabs.iter().any(|t| t.id == "shift-function"));
    assert!(sf_res.scalars.iter().any(|s| s.key == "ShiftD50"));
    assert!(sf_res.scalars.iter().any(|s| s.key == "SimultaneousCriticalValue"));

    // 3. Methods report prose reflects executed robust spread, Harrell-Davis, and shift function.
    let desc_md = generate_methods_report(session.document(), &SheetId::new("desc_robust"), ReportFormat::Markdown).expect("desc methods report");
    assert!(desc_md.contains("Harrell-Davis"), "methods report should mention Harrell-Davis: {desc_md}");
    assert!(
        desc_md.contains("spread of observations rather than the sampling precision"),
        "methods report should distinguish data spread from precision: {desc_md}"
    );
    let sf_md = generate_methods_report(session.document(), &SheetId::new("sf_res"), ReportFormat::Markdown).expect("sf methods report");
    assert!(sf_md.contains("Doksum's (1974) decile shift function"), "methods report should describe Doksum shift function: {sf_md}");
    assert!(sf_md.contains("seed = 17"), "methods report should record executed bootstrap seed: {sf_md}");
}

#[test]
fn trimmed_means_yuen_and_anova_engine_shorthands_validation_and_methods_report() {
    use curvebook_doc::ColumnTable;

    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 10).unwrap();
    table.data_sets[0].title = String::from("Control");
    table.data_sets[1].title = String::from("DrugA");
    table.data_sets[2].title = String::from("DrugB");
    let c0 = [1.2, 2.3, 2.9, 3.1, 3.5, 4.0, 4.2, 4.8, 5.1, 18.5];
    let c1 = [2.0, 2.5, 3.0, 3.2, 3.8, 4.1, 4.5, 5.0, 6.2, 25.0];
    let c2 = [5.0, 5.5, 6.0, 6.8, 7.2, 7.9, 8.5, 9.0, 9.8, 45.0];
    for i in 0..10 {
        table.data_sets[0].cells[i][0] = Cell::number(c0[i]);
        table.data_sets[1].cells[i][0] = Cell::number(c1[i]);
        table.data_sets[2].cells[i][0] = Cell::number(c2[i]);
    }
    let mut doc = ProjectDocument::new("Yuen Test").unwrap();
    doc.add_data_sheet(DataSheet::new("col1", "Data", TableArchetype::Column(table)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    // 1. Unpaired Yuen shorthand + honest methods report
    session
        .execute(
            "stats.run",
            json!({
                "source_sheet_id": "col1",
                "sheet_id": "yuen_unpaired",
                "kind": "yuen_t",
                "selected_data_sets": [0, 1],
                "trim_proportion": 0.20,
                "bootstrap_ci": { "method": "bca", "resamples": 500, "seed": 42 }
            }),
        )
        .expect("unpaired yuen_t");

    // 2. Paired Yuen — both estimands
    session
        .execute(
            "stats.run",
            json!({
                "source_sheet_id": "col1",
                "sheet_id": "yuen_paired_diff",
                "kind": "paired_yuen_t",
                "selected_data_sets": [0, 1],
                "trim_proportion": 0.20,
                "paired_trimmed_estimand": "within_pair_differences"
            }),
        )
        .expect("paired yuen within_pair_differences");

    session
        .execute(
            "stats.run",
            json!({
                "source_sheet_id": "col1",
                "sheet_id": "yuen_paired_marg",
                "kind": "paired_yuen_t",
                "selected_data_sets": [0, 1],
                "trim_proportion": 0.20,
                "paired_trimmed_estimand": "marginal_trimmed_means"
            }),
        )
        .expect("paired yuen marginal_trimmed_means");

    // 3. Trimmed-means one-way ANOVA
    session
        .execute(
            "stats.run",
            json!({
                "source_sheet_id": "col1",
                "sheet_id": "trimmed_anova",
                "kind": "trimmed_means_anova",
                "trim_proportion": 0.20
            }),
        )
        .expect("trimmed_means_anova");

    // 4. Out-of-range trim_proportion must be rejected cleanly
    assert!(
        session
            .execute(
                "stats.run",
                json!({
                    "source_sheet_id": "col1",
                    "sheet_id": "yuen_bad",
                    "kind": "yuen_t",
                    "selected_data_sets": [0, 1],
                    "trim_proportion": 0.50
                }),
            )
            .is_err()
    );

    // 5. Methods report prose must state executed trim %, trimmed counts, population trimmed means (not arithmetic means), and paired estimand
    use crate::methods_report::{ReportFormat, generate_methods_report};
    let text_unpaired = generate_methods_report(session.document(), &SheetId::new("yuen_unpaired"), ReportFormat::PlainText).unwrap();
    let text_paired_diff = generate_methods_report(session.document(), &SheetId::new("yuen_paired_diff"), ReportFormat::PlainText).unwrap();
    let text_paired_marg = generate_methods_report(session.document(), &SheetId::new("yuen_paired_marg"), ReportFormat::PlainText).unwrap();
    let text_anova = generate_methods_report(session.document(), &SheetId::new("trimmed_anova"), ReportFormat::PlainText).unwrap();
    let text = format!("{text_unpaired}\n{text_paired_diff}\n{text_paired_marg}\n{text_anova}");
    assert!(text.contains("trimmed population means (not arithmetic means)"), "missing trimmed-mean estimand prose:\n{text}");
    assert!(text.contains("20% trimming per tail"), "missing 20% trim proportion:\n{text}");
    assert!(text.contains("2 value(s) trimmed from each tail"), "missing per-tail trimmed counts:\n{text}");
    assert!(text.contains("trimmed mean of within-pair differences"), "missing within-pair estimand:\n{text}");
    assert!(text.contains("difference between marginal trimmed population means"), "missing marginal estimand:\n{text}");
    assert!(text.contains("studentized bootstrap-t confidence interval"), "missing studentized bootstrap-t prose:\n{text}");
}

#[test]
fn sp8_4_engine_one_way_anova_defaults_follow_variance_model_and_question() {
    let mut doc = ProjectDocument::new("SP8.4 Engine Defaults").expect("doc");
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).expect("column table");
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Low");
    col.data_sets[2].title = String::from("High");
    for (c, vals) in [[10.0, 10.4, 9.8, 10.1, 10.2], [12.0, 12.6, 11.7, 12.1, 12.5], [16.0, 17.5, 15.2, 16.8, 17.1]].iter().enumerate() {
        for (r, &v) in vals.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new("col3", "Three Groups", TableArchetype::Column(col)).expect("sheet");
    doc.data_sheets.push(ds);
    let mut session = Session::from_document(doc);

    // 1. Welch all-pairs -> Games-Howell
    session.execute("stats.run", json!({ "source_sheet_id": "col3", "sheet_id": "w_all", "kind": "one_way_anova" })).expect("welch all-pairs");
    let w_all = session.document().result_sheet(&SheetId::new("w_all")).expect("w_all");
    assert!(matches!(
        &w_all.analysis.kind,
        AnalysisKind::OneWayAnova(a) if a.method == curvebook_doc::OneWayMethod::WelchAnova && a.multiplicity.method == MultiplicityMethod::GamesHowell
    ));

    // 2. Welch vs. control -> Holm-adjusted Welch
    session
        .execute("stats.run", json!({ "source_sheet_id": "col3", "sheet_id": "w_ctrl", "kind": "one_way_anova", "control_column": 0 }))
        .expect("welch vs-ctrl");
    let w_ctrl = session.document().result_sheet(&SheetId::new("w_ctrl")).expect("w_ctrl");
    assert!(matches!(
        &w_ctrl.analysis.kind,
        AnalysisKind::OneWayAnova(a)
            if a.method == curvebook_doc::OneWayMethod::WelchAnova
                && a.multiplicity.method == MultiplicityMethod::HolmBonferroni
                && a.multiplicity.control_column == Some(0)
    ));

    // 3. Equal-variance all-pairs -> Tukey-Kramer
    session.execute("stats.run", json!({ "source_sheet_id": "col3", "sheet_id": "o_all", "kind": "ordinary_one_way_anova" })).expect("ord all-pairs");
    let o_all = session.document().result_sheet(&SheetId::new("o_all")).expect("o_all");
    assert!(matches!(
        &o_all.analysis.kind,
        AnalysisKind::OneWayAnova(a) if a.method == curvebook_doc::OneWayMethod::OrdinaryAnova && a.multiplicity.method == MultiplicityMethod::TukeyHsd
    ));

    // 4. Equal-variance vs. control -> Dunnett
    session
        .execute("stats.run", json!({ "source_sheet_id": "col3", "sheet_id": "o_ctrl", "kind": "ordinary_one_way_anova", "control_column": 0 }))
        .expect("ord vs-ctrl");
    let o_ctrl = session.document().result_sheet(&SheetId::new("o_ctrl")).expect("o_ctrl");
    assert!(matches!(
        &o_ctrl.analysis.kind,
        AnalysisKind::OneWayAnova(a)
            if a.method == curvebook_doc::OneWayMethod::OrdinaryAnova
                && a.multiplicity.method == MultiplicityMethod::Dunnett { control_column: 0 }
    ));
}

#[test]
fn anova_kind_multiplicity_threshold_honored_on_run_and_update_params() {
    let mut doc = ProjectDocument::new("ANOVA Alpha Sync").expect("doc");
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).expect("column table");
    for (c, vals) in [[10.0, 10.4, 9.8, 10.1, 10.2], [12.0, 12.6, 11.7, 12.1, 12.5], [16.0, 17.5, 15.2, 16.8, 17.1]].iter().enumerate() {
        for (r, &v) in vals.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    doc.data_sheets.push(DataSheet::new("col3", "Three Groups", TableArchetype::Column(col)).expect("sheet"));
    let mut session = Session::from_document(doc);

    // 1. `analysis.run` with explicit `kind.OneWayAnova.multiplicity.threshold = 0.01` and no `confidence_percent`.
    let mut spec_run = curvebook_doc::OneWayAnovaSpec::default();
    spec_run.multiplicity.threshold = 0.01;
    session
        .execute("analysis.run", json!({ "source_sheet_id": "col3", "sheet_id": "anova_run", "kind": AnalysisKind::OneWayAnova(spec_run) }))
        .expect("analysis.run with kind threshold");
    let run_rs = session.document().result_sheet(&SheetId::new("anova_run")).expect("anova_run");
    let AnalysisKind::OneWayAnova(ref run_a) = run_rs.analysis.kind else {
        panic!("expected OneWayAnova");
    };
    assert!((run_a.multiplicity.threshold - 0.01).abs() < 1e-12, "threshold={}", run_a.multiplicity.threshold);
    assert!((run_rs.analysis.confidence_level.percent() - 99.0).abs() < 1e-9, "conf={}", run_rs.analysis.confidence_level.percent());

    // 2. `analysis.updateParams` changing `kind.multiplicity.threshold` while sending unchanged `confidence_percent: 95.0`
    //    (exact payload emitted by ANOVA modal before modal-side sync).
    session
        .execute("stats.run", json!({ "source_sheet_id": "col3", "sheet_id": "anova_upd", "kind": "ordinary_one_way_anova" }))
        .expect("seed anova");
    let mut edited_kind = session.document().result_sheet(&SheetId::new("anova_upd")).expect("anova_upd").analysis.kind.clone();
    if let AnalysisKind::OneWayAnova(ref mut a) = edited_kind {
        a.multiplicity.threshold = 0.01;
    }
    session
        .execute("analysis.updateParams", json!({ "sheet_id": "anova_upd", "kind": edited_kind, "confidence_percent": 95.0 }))
        .expect("updateParams with changed kind threshold");
    let upd_rs = session.document().result_sheet(&SheetId::new("anova_upd")).expect("anova_upd");
    let AnalysisKind::OneWayAnova(ref upd_a) = upd_rs.analysis.kind else {
        panic!("expected OneWayAnova");
    };
    assert!((upd_a.multiplicity.threshold - 0.01).abs() < 1e-12, "updated threshold={}", upd_a.multiplicity.threshold);
    assert!((upd_rs.analysis.confidence_level.percent() - 99.0).abs() < 1e-9, "updated conf={}", upd_rs.analysis.confidence_level.percent());

    // 3. Changing `confidence_percent` while leaving `kind.multiplicity.threshold` unchanged updates threshold too.
    let same_kind = upd_rs.analysis.kind.clone();
    session
        .execute("analysis.updateParams", json!({ "sheet_id": "anova_upd", "kind": same_kind, "confidence_percent": 90.0 }))
        .expect("updateParams with changed confidence_percent");
    let upd2_rs = session.document().result_sheet(&SheetId::new("anova_upd")).expect("anova_upd");
    let AnalysisKind::OneWayAnova(ref upd2_a) = upd2_rs.analysis.kind else {
        panic!("expected OneWayAnova");
    };
    assert!((upd2_a.multiplicity.threshold - 0.10).abs() < 1e-12, "synced threshold={}", upd2_a.multiplicity.threshold);
    assert!((upd2_rs.analysis.confidence_level.percent() - 90.0).abs() < 1e-9, "synced conf={}", upd2_rs.analysis.confidence_level.percent());

    // 4. Explicit conflicting top-level `alpha` and `confidence_percent` still fail with BadInput.
    let err = session
        .execute("analysis.updateParams", json!({ "sheet_id": "anova_upd", "alpha": 0.01, "confidence_percent": 95.0 }))
        .expect_err("conflicting explicit alpha + confidence_percent must error");
    assert_eq!(err.code, ErrorCode::BadInput);
}

#[test]
fn descriptive_new_analysis_default_legacy_compat_and_partial_visibility() {
    use curvebook_doc::{AnalysisSpec, DescriptiveMetricVisibility, DescriptiveSpec};

    let mut session = session_with_col_data();

    // 1. Shorthand new-analysis runs (`descriptive`, `descriptive_stats`, `column_stats`) use the
    //    shorter 5-group default.
    for (sheet_id, kind_slug) in [("desc_short_1", "descriptive"), ("desc_short_2", "descriptive_stats"), ("desc_short_3", "column_stats")] {
        session.execute("stats.run", json!({ "source_sheet_id": "col1", "sheet_id": sheet_id, "kind": kind_slug })).expect("run descriptive");
        let rs = session.document().result_sheet(&SheetId::new(sheet_id)).expect("result sheet");
        let AnalysisKind::DescriptiveStats(desc) = &rs.analysis.kind else {
            panic!("expected DescriptiveStats");
        };
        assert_eq!(desc.visible_metrics, DescriptiveMetricVisibility::default_for_new_analysis());
        let tab = rs.tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary");
        for expected in ["Minimum", "Median", "Mean", "Coefficient of variation (%)"] {
            assert!(tab.row_labels.iter().any(|l| l == expected), "missing default row `{expected}` in {:?}", tab.row_labels);
        }
        assert!(tab.row_labels.iter().any(|l| l.contains("CI of Mean")), "missing CI of Mean row");
        for hidden in ["Geometric mean", "Harmonic mean", "Quadratic mean (RMS)", "Skewness", "Sum"] {
            assert!(!tab.row_labels.iter().any(|l| l == hidden), "specialist row `{hidden}` should be off by default");
        }
        assert!(!tab.row_labels.iter().any(|l| l.contains("CI of SD") || l.contains("CI of Median")));
    }

    // 2. Old serialized spec omitting `visible_metrics` deserializes and runs with all 12 groups.
    let legacy_spec = AnalysisSpec::new("desc_legacy", "col1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("legacy spec");
    let legacy_spec_json = serde_json::to_value(&legacy_spec).expect("serialize legacy spec");
    assert!(
        legacy_spec_json.pointer("/kind/DescriptiveStats/visible_metrics").is_none(),
        "legacy default spec omits visible_metrics on disk: {legacy_spec_json}"
    );
    session.execute("analysis.run", json!({ "spec": legacy_spec_json })).expect("run legacy spec");
    let legacy_rs = session.document().result_sheet(&SheetId::new("desc_legacy")).expect("desc_legacy");
    assert!(matches!(&legacy_rs.analysis.kind, AnalysisKind::DescriptiveStats(d) if d.visible_metrics == DescriptiveMetricVisibility::all()));
    let legacy_tab = legacy_rs.tabs.iter().find(|t| t.id == "desc-summary").expect("legacy desc-summary");
    for expected in
        ["Minimum", "Median", "Mean", "Coefficient of variation (%)", "Geometric mean", "Harmonic mean", "Quadratic mean (RMS)", "Skewness", "Sum"]
    {
        assert!(legacy_tab.row_labels.iter().any(|l| l == expected), "legacy project missing `{expected}`");
    }

    // 4. Partial JSON `visible_metrics: {"sum": false}` keeps its script meaning: all standard groups except `sum`.
    session
        .execute(
            "stats.run",
            json!({ "source_sheet_id": "col1", "sheet_id": "desc_partial", "kind": "descriptive", "visible_metrics": { "sum": false } }),
        )
        .expect("run partial visible_metrics");
    let partial_rs = session.document().result_sheet(&SheetId::new("desc_partial")).expect("desc_partial");
    let AnalysisKind::DescriptiveStats(partial_desc) = &partial_rs.analysis.kind else {
        panic!("expected DescriptiveStats");
    };
    assert_eq!(partial_desc.visible_metrics, DescriptiveMetricVisibility { sum: false, ..DescriptiveMetricVisibility::all() });
    let partial_tab = partial_rs.tabs.iter().find(|t| t.id == "desc-summary").expect("partial desc-summary");
    assert!(!partial_tab.row_labels.iter().any(|l| l == "Sum"));
    assert!(partial_tab.row_labels.iter().any(|l| l == "Geometric mean"));
    assert!(partial_tab.row_labels.iter().any(|l| l == "Harmonic mean"));

    // 5. Explicit `DescriptiveSpec::for_new_analysis()` matches shorthand execution identically.
    let mut direct_spec =
        AnalysisSpec::new("desc_direct", "col1", AnalysisKind::DescriptiveStats(DescriptiveSpec::for_new_analysis())).expect("spec");
    direct_spec.auto_title = String::from("Descriptive Statistics");
    session.execute("analysis.run", json!({ "spec": serde_json::to_value(&direct_spec).expect("val") })).expect("run direct");
    let tab_short = session.document().result_sheet(&SheetId::new("desc_short_1")).unwrap().tabs.iter().find(|t| t.id == "desc-summary").unwrap();
    let tab_direct = session.document().result_sheet(&SheetId::new("desc_direct")).unwrap().tabs.iter().find(|t| t.id == "desc-summary").unwrap();
    assert_eq!(tab_short.row_labels, tab_direct.row_labels);
    assert_eq!(tab_short.rows, tab_direct.rows);
}

#[test]
fn method_and_mode_specific_options_are_gated_on_applicable_variants() {
    let mut doc = ProjectDocument::new("Method/Mode Gating").expect("doc");

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 6).expect("col");
    for (c, vals) in
        [[10.0, 11.0, 12.0, 13.0, 14.0, 15.0], [12.0, 13.5, 14.0, 15.0, 16.0, 17.5], [18.0, 19.0, 20.5, 21.0, 22.0, 23.0]].iter().enumerate()
    {
        for (r, &v) in vals.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    doc.data_sheets.push(DataSheet::new("col3", "Groups", TableArchetype::Column(col)).expect("col sheet"));

    let mut xy = XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 5).expect("xy");
    for (r, (x, y)) in [(1.0, 2.1), (2.0, 4.0), (3.0, 5.9), (4.0, 8.2), (5.0, 9.8)].iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(*x);
        xy.data_sets[0].cells[r][0] = Cell::number(*y);
    }
    doc.data_sheets.push(DataSheet::new("xy1", "XY", TableArchetype::Xy(xy)).expect("xy sheet"));

    let mut s = Session::from_document(doc);
    s.execute("table.importCsv", json!({ "sheet_id": "surv1", "archetype": "survival", "csv": "Time,A,B\n1,1,0\n2,0,1\n4,1,1\n6,1,0\n" }))
        .expect("surv1");

    // F8: TwoGroupComparison & OneWayAnova method-specific options refused on incompatible methods.
    for (label, cmd, params) in [
        (
            "unpaired_t + trim_proportion",
            "stats.run",
            json!({ "source_sheet_id": "col3", "selected_data_sets": [0, 1], "kind": "unpaired_t", "trim_proportion": 0.1 }),
        ),
        (
            "yuen_t + paired_trimmed_estimand",
            "stats.run",
            json!({ "source_sheet_id": "col3", "selected_data_sets": [0, 1], "kind": "yuen_t", "paired_trimmed_estimand": "marginal_trimmed_means" }),
        ),
        (
            "unpaired_t + permutation_p",
            "stats.run",
            json!({ "source_sheet_id": "col3", "selected_data_sets": [0, 1], "kind": "unpaired_t", "permutation_p": true }),
        ),
        (
            "unpaired_t + permutation_count",
            "stats.run",
            json!({ "source_sheet_id": "col3", "selected_data_sets": [0, 1], "kind": "unpaired_t", "permutation_count": 500 }),
        ),
        (
            "unpaired_t + permutation_seed",
            "stats.run",
            json!({ "source_sheet_id": "col3", "selected_data_sets": [0, 1], "kind": "unpaired_t", "permutation_seed": 7 }),
        ),
        ("one_way_anova + trim_proportion", "stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "trim_proportion": 0.1 })),
        (
            "one_way_anova + mixed_effects_reml",
            "stats.run",
            json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "mixed_effects_reml": true }),
        ),
        ("one_way_anova + df_method", "stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "df_method": "satterthwaite" })),
        (
            "one_way_anova + residual_covariance",
            "stats.run",
            json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "residual_covariance": "ar1" }),
        ),
        // F9a: LinearRegression & KaplanMeier mode-specific options refused when mode flag is false.
        (
            "linear + deming_error",
            "fit.run",
            json!({ "source_sheet_id": "xy1", "kind": "linear", "deming_error": { "VarianceRatio": { "lambda": 2.0 } } }),
        ),
        (
            "linear + deming_error_from_duplicates",
            "fit.run",
            json!({ "source_sheet_id": "xy1", "kind": "linear", "deming_error_from_duplicates": true }),
        ),
        (
            "kaplan_meier + rmst_horizon without compute_rmst",
            "stats.run",
            json!({ "source_sheet_id": "surv1", "kind": "kaplan_meier", "rmst_horizon": 3.0 }),
        ),
    ] {
        let err = s.execute(cmd, params).expect_err(&format!("{label} must be rejected"));
        assert_eq!(err.code, ErrorCode::BadInput, "{label}: expected BadInput, got {err}");
    }

    // Compatible methods/modes still succeed.
    s.execute("fit.run", json!({ "sheet_id": "lin_dem", "source_sheet_id": "xy1", "kind": "linear", "deming_model_ii": true, "deming_error": { "VarianceRatio": { "lambda": 2.0 } } }))
        .expect("linear with deming_model_ii=true + deming_error");
    s.execute(
        "stats.run",
        json!({ "sheet_id": "km_rmst", "source_sheet_id": "surv1", "kind": "kaplan_meier", "compute_rmst": true, "rmst_horizon": 3.0 }),
    )
    .expect("kaplan_meier with compute_rmst=true + rmst_horizon");

    // Full serialized AnalysisKind object round-trips still succeed (carrying default struct fields).
    s.execute("stats.run", json!({ "sheet_id": "tg_short", "source_sheet_id": "col3", "selected_data_sets": [0, 1], "kind": "unpaired_t" }))
        .expect("unpaired_t shorthand");
    let tg_full = serde_json::to_value(&s.document().result_sheet(&SheetId::new("tg_short")).unwrap().analysis.kind).unwrap();
    s.execute("analysis.run", json!({ "sheet_id": "tg_full", "source_sheet_id": "col3", "selected_data_sets": [0, 1], "kind": tg_full }))
        .expect("unpaired_t full-object round-trip");
}

#[test]
fn mv_default_columns_persist_for_manova_cmh_and_competing_risks() {
    // 1. MANOVA persists group_column & response_columns so inserting/filling a new column keeps Pillai's trace identical.
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 4, "rows": 9 })).unwrap();
    s.execute("table.setTitles", json!({ "sheet_id": "mv", "titles": ["Group", "Y1", "Y2", "Y3"] })).unwrap();
    let mut edits = Vec::new();
    for r in 0..9 {
        let g = ["A", "B", "C"][r % 3];
        edits.push(json!({ "row": r, "col": 0, "value": g }));
        edits.push(json!({ "row": r, "col": 1, "value": 10.0 + (r % 3) as f64 * 4.0 + (r / 3) as f64 * 0.7 }));
        edits.push(json!({ "row": r, "col": 2, "value": 20.0 + (r % 3) as f64 * 3.0 + ((r * 5) % 4) as f64 * 0.4 }));
        edits.push(json!({ "row": r, "col": 3, "value": 5.0 + (r % 3) as f64 * 2.0 + ((r * 3) % 5) as f64 * 0.6 }));
    }
    s.execute("table.setCells", json!({ "sheet_id": "mv", "edits": edits })).unwrap();
    s.execute("stats.run", json!({ "sheet_id": "man", "source_sheet_id": "mv", "kind": "manova" })).unwrap();
    let pillai_before = s.document().result_sheet(&SheetId::new("man")).unwrap().lookup_scalar("Pillai's trace", None).unwrap();
    match &s.document().result_sheet(&SheetId::new("man")).unwrap().analysis.kind {
        AnalysisKind::Manova(m) => {
            assert_eq!(m.group_column, Some(0));
            assert_eq!(m.response_columns, vec![1, 2, 3]);
        }
        other => panic!("expected Manova, got {other:?}"),
    }
    s.execute("table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "Extra" })).unwrap();
    assert_eq!(s.document().result_sheet(&SheetId::new("man")).unwrap().status, curvebook_doc::ResultStatus::UpToDate);
    let fill_extra: Vec<_> = (0..9).map(|r| json!({ "row": r, "col": 0, "value": (r * r) as f64 + 100.0 })).collect();
    s.execute("table.setCells", json!({ "sheet_id": "mv", "edits": fill_extra })).unwrap();
    let pillai_after = s.document().result_sheet(&SheetId::new("man")).unwrap().lookup_scalar("Pillai's trace", None).unwrap();
    assert!((pillai_before - pillai_after).abs() < 1e-12, "MANOVA Pillai changed: {pillai_before} vs {pillai_after}");

    // 2. CMH persists exposure/outcome/stratum/count columns so inserting a leading categorical column does not shift exposure.
    let mut s_cmh = Session::new();
    s_cmh.execute("sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 4, "rows": 8 })).unwrap();
    s_cmh.execute("table.setTitles", json!({ "sheet_id": "mv", "titles": ["Exposure", "Outcome", "Stratum", "Count"] })).unwrap();
    let cmh_rows = [
        ("E1", "O1", "S1", 10.0),
        ("E1", "O2", "S1", 5.0),
        ("E2", "O1", "S1", 4.0),
        ("E2", "O2", "S1", 12.0),
        ("E1", "O1", "S2", 8.0),
        ("E1", "O2", "S2", 6.0),
        ("E2", "O1", "S2", 3.0),
        ("E2", "O2", "S2", 11.0),
    ];
    let mut cmh_edits = Vec::new();
    for (r, &(e, o, st, cnt)) in cmh_rows.iter().enumerate() {
        cmh_edits.push(json!({ "row": r, "col": 0, "value": e }));
        cmh_edits.push(json!({ "row": r, "col": 1, "value": o }));
        cmh_edits.push(json!({ "row": r, "col": 2, "value": st }));
        cmh_edits.push(json!({ "row": r, "col": 3, "value": cnt }));
    }
    s_cmh.execute("table.setCells", json!({ "sheet_id": "mv", "edits": cmh_edits })).unwrap();
    s_cmh.execute("stats.run", json!({ "sheet_id": "cmh", "source_sheet_id": "mv", "kind": "cmh" })).unwrap();
    let cmh_p_before = s_cmh.document().result_sheet(&SheetId::new("cmh")).unwrap().lookup_scalar("CMH P", None).unwrap();
    match &s_cmh.document().result_sheet(&SheetId::new("cmh")).unwrap().analysis.kind {
        AnalysisKind::CochranMantelHaenszel(c) => {
            assert_eq!((c.exposure_column, c.outcome_column, c.stratum_column, c.count_column), (Some(0), Some(1), Some(2), Some(3)));
        }
        other => panic!("expected CMH, got {other:?}"),
    }
    s_cmh.execute("table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "LeadingText" })).unwrap();
    let lead_edits: Vec<_> = (0..8).map(|r| json!({ "row": r, "col": 0, "value": if r < 4 { "X1" } else { "X2" } })).collect();
    s_cmh.execute("table.setCells", json!({ "sheet_id": "mv", "edits": lead_edits })).unwrap();
    let cmh_p_after = s_cmh.document().result_sheet(&SheetId::new("cmh")).unwrap().lookup_scalar("CMH P", None).unwrap();
    assert!((cmh_p_before - cmh_p_after).abs() < 1e-12, "CMH P changed: {cmh_p_before} vs {cmh_p_after}");

    // 3. CompetingRisks persists time/status/group columns so inserting a blank first column never fails or switches columns.
    let mut s_cr = Session::new();
    s_cr.execute("sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 3, "rows": 8 })).unwrap();
    s_cr.execute("table.setTitles", json!({ "sheet_id": "mv", "titles": ["Time", "Status", "Arm"] })).unwrap();
    let cr_rows =
        [(2.0, 1.0, "A"), (4.0, 2.0, "A"), (6.0, 0.0, "A"), (8.0, 1.0, "A"), (1.0, 2.0, "B"), (3.0, 1.0, "B"), (5.0, 1.0, "B"), (7.0, 0.0, "B")];
    let mut cr_edits = Vec::new();
    for (r, &(t, st, arm)) in cr_rows.iter().enumerate() {
        cr_edits.push(json!({ "row": r, "col": 0, "value": t }));
        cr_edits.push(json!({ "row": r, "col": 1, "value": st }));
        cr_edits.push(json!({ "row": r, "col": 2, "value": arm }));
    }
    s_cr.execute("table.setCells", json!({ "sheet_id": "mv", "edits": cr_edits })).unwrap();
    s_cr.execute("stats.run", json!({ "sheet_id": "cr", "source_sheet_id": "mv", "kind": "competing_risks" })).unwrap();
    let cif_before = s_cr.document().result_sheet(&SheetId::new("cr")).unwrap().lookup_scalar("Final CIF (primary)", Some(0)).unwrap();
    match &s_cr.document().result_sheet(&SheetId::new("cr")).unwrap().analysis.kind {
        AnalysisKind::CompetingRisks(cr) => assert_eq!((cr.time_column, cr.status_column, cr.group_column), (Some(0), Some(1), Some(2))),
        other => panic!("expected CompetingRisks, got {other:?}"),
    }
    s_cr.execute("table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "Blank" })).unwrap();
    assert_eq!(s_cr.document().result_sheet(&SheetId::new("cr")).unwrap().status, curvebook_doc::ResultStatus::UpToDate);
    let cif_after = s_cr.document().result_sheet(&SheetId::new("cr")).unwrap().lookup_scalar("Final CIF (primary)", Some(0)).unwrap();
    assert!((cif_before - cif_after).abs() < 1e-12);
}

#[test]
fn bland_altman_xy_y_column_validation_and_refusals() {
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "xy2", "kind": "xy", "cols": 2, "rows": 5 })).unwrap();
    s.execute("table.setXCells", json!({ "sheet_id": "xy2", "start_row": 0, "values": [10.0, 20.0, 30.0, 40.0, 50.0] })).unwrap();
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "xy2",
            "edits": [
                { "row": 0, "col": 0, "value": 11.0 }, { "row": 1, "col": 0, "value": 21.0 }, { "row": 2, "col": 0, "value": 31.0 }, { "row": 3, "col": 0, "value": 41.0 }, { "row": 4, "col": 0, "value": 51.0 },
                { "row": 0, "col": 1, "value": 15.0 }, { "row": 1, "col": 1, "value": 25.0 }, { "row": 2, "col": 1, "value": 35.0 }, { "row": 3, "col": 1, "value": 45.0 }, { "row": 4, "col": 1, "value": 55.0 }
            ]
        }),
    )
    .unwrap();
    s.execute("sheet.createData", json!({ "sheet_id": "col2", "kind": "column", "cols": 2, "rows": 5 })).unwrap();
    for r in 0..5 {
        s.execute("table.setCell", json!({ "sheet_id": "col2", "row": r, "col": 0, "value": r as f64 + 1.0 })).unwrap();
        s.execute("table.setCell", json!({ "sheet_id": "col2", "row": r, "col": 1, "value": r as f64 + 3.0 })).unwrap();
    }

    // Valid X vs Y[1] with xy_compare_x_vs_y: true.
    s.execute(
        "stats.run",
        json!({ "sheet_id": "ba-xy-y1", "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": true, "xy_y_column": 1 }),
    )
    .unwrap();
    let bias = s.document().result_sheet(&SheetId::new("ba-xy-y1")).unwrap().lookup_scalar("Bias", None).unwrap();
    assert!((bias - (-5.0)).abs() < 1e-9, "expected X - Y[1] = -5.0, got {bias}");

    // Refused on non-XY, when xy_compare_x_vs_y == false, or out of range.
    for (label, params) in [
        ("non-XY", json!({ "source_sheet_id": "col2", "kind": "bland_altman", "xy_y_column": 0 })),
        ("Y-vs-Y explicit false", json!({ "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": false, "xy_y_column": 1 })),
        ("Y-vs-Y implicit 2-col", json!({ "source_sheet_id": "xy2", "kind": "bland_altman", "xy_y_column": 1 })),
        ("OOB xy_y_column", json!({ "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": true, "xy_y_column": 2 })),
    ] {
        let err = s.execute("stats.run", params).expect_err(&format!("{label} must be rejected"));
        assert_eq!(err.code, ErrorCode::BadInput, "{label}: got {err}");
    }

    // M2: toggling xy_compare_x_vs_y from false to true on a Y-vs-Y spec with non-default
    // column_a/column_b normalizes (column_a, column_b) to (0, 1) cleanly.
    s.execute("sheet.createData", json!({ "sheet_id": "xy3", "kind": "xy", "cols": 3, "rows": 5 })).unwrap();
    s.execute("table.setXCells", json!({ "sheet_id": "xy3", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0, 5.0] })).unwrap();
    let edits3: Vec<_> = (0..5)
        .flat_map(|r| {
            [
                json!({ "row": r, "col": 0, "value": 10.0 + r as f64 }),
                json!({ "row": r, "col": 1, "value": 20.0 + r as f64 }),
                json!({ "row": r, "col": 2, "value": 30.0 + r as f64 }),
            ]
        })
        .collect();
    s.execute("table.setCells", json!({ "sheet_id": "xy3", "edits": edits3 })).unwrap();
    s.execute(
        "stats.run",
        json!({ "sheet_id": "ba-toggle", "source_sheet_id": "xy3", "kind": "bland_altman", "xy_compare_x_vs_y": false, "column_a": 1, "column_b": 2 }),
    )
    .unwrap();
    s.execute("analysis.updateParams", json!({ "sheet_id": "ba-toggle", "params": { "xy_compare_x_vs_y": true, "xy_y_column": 2 } })).unwrap();
    let toggled = s.document().result_sheet(&SheetId::new("ba-toggle")).unwrap();
    assert_eq!(toggled.status, curvebook_doc::ResultStatus::UpToDate);
    assert!((toggled.lookup_scalar("Bias", None).unwrap() - (-29.0)).abs() < 1e-9);
}
