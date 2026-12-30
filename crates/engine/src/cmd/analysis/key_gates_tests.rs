//! Unit tests for mode/table-kind parameter key gating, contradictory alias refusal,
//! column-role selection parity, and flat `analysis.updateParams` mode-toggle normalization.

use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, ErrorCode, ProjectDocument, TableArchetype};
use serde_json::json;

use super::*;
use crate::Session;

#[test]
fn pass2_systemic_analysis_parity_and_contradictory_alias_refusals() {
    let mut s = Session::new();
    s.execute(
        "table.importCsv",
        json!({ "sheet_id": "col3", "archetype": "column", "csv": "A,B,C\n10,12,18\n11,13,19\n12,14,20\n13,15,21\n14,16,22\n" }),
    )
    .expect("col3");
    s.execute(
        "table.importCsv",
        json!({ "sheet_id": "xy2", "archetype": "xy", "csv": "X,Y1,Y2\n1,2,10\n10,4,15\n100,6,20\n1000,8,25\n10000,10,30\n" }),
    )
    .expect("xy2");
    s.execute("table.importCsv", json!({ "sheet_id": "surv1", "archetype": "survival", "csv": "Time,A,B\n1,1,0\n2,0,1\n4,1,1\n6,1,0\n" }))
        .expect("surv1");
    s.execute("table.importCsv", json!({ "sheet_id": "mv_pos", "archetype": "multiple_variables", "csv": "Dose,Resp,Cat\n0.001,10,A\n0.01,25,A\n0.1,55,B\n1.0,85,B\n10.0,98,B\n" }))
        .expect("mv_pos");
    s.execute(
        "table.importCsv",
        json!({ "sheet_id": "grp2", "archetype": "grouped", "replicates": 2, "csv": "A,A,B,B\n10,11,14,15\n12,13,18,19\n" }),
    )
    .expect("grp2");

    // A-SYS-1: nested unknown keys on flat commands rejected with BadInput.
    for (label, cmd, params) in [
        (
            "visible_metrics unknown",
            "stats.run",
            json!({ "source_sheet_id": "col3", "kind": "descriptive", "visible_metrics": { "sum": true, "bogus_nested": 1 } }),
        ),
        (
            "bootstrap_ci unknown",
            "stats.run",
            json!({ "source_sheet_id": "col3", "selected_data_sets": [0, 1], "kind": "unpaired_t", "bootstrap_ci": { "resamples": 200, "bogus_nested": true } }),
        ),
        (
            "derived_columns unknown",
            "transform.run",
            json!({ "source_sheet_id": "mv_pos", "kind": "select_and_transform", "derived_columns": [{ "title": "Z", "formula": "Dose * 2", "bogus": 1 }] }),
        ),
    ] {
        let err = s.execute(cmd, params).expect_err(&format!("{label} must fail"));
        assert_eq!(err.code, ErrorCode::BadInput, "{label}: {err}");
    }

    // A-SYS-3: full kind objects reject contradictory mode-specific fields.
    let mut km_bad = super::survival_multivariate::default_km_survival();
    if let curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { ref mut rmst_horizon, .. } = km_bad {
        *rmst_horizon = Some(5.0);
    }
    let km_err = s
        .execute("analysis.run", json!({ "source_sheet_id": "surv1", "kind": AnalysisKind::Survival(km_bad) }))
        .expect_err("full KM with compute_rmst=false and rmst_horizon=Some must fail");
    assert_eq!(km_err.code, ErrorCode::BadInput);

    let lr_bad = curvebook_doc::LinearRegressionSpec { deming_model_ii: false, deming_error_from_duplicates: true, ..Default::default() };
    let lr_err = s
        .execute("analysis.run", json!({ "source_sheet_id": "xy2", "kind": AnalysisKind::LinearRegression(lr_bad) }))
        .expect_err("full LinearRegression with deming_model_ii=false and deming_error_from_duplicates=true must fail");
    assert_eq!(lr_err.code, ErrorCode::BadInput);

    let auc_bad = curvebook_doc::AreaUnderCurveSpec {
        independent_time_points: true,
        replicate_mode: Some(curvebook_doc::AucReplicateMode::RowMeanOnly),
        ..Default::default()
    };
    let auc_err = s
        .execute("analysis.run", json!({ "source_sheet_id": "xy2", "kind": AnalysisKind::AreaUnderCurve(auc_bad) }))
        .expect_err("full AUC with independent_time_points=true and RowMeanOnly must fail");
    assert_eq!(auc_err.code, ErrorCode::BadInput);

    // A-SYS-4: analysis.updateParams with kind shorthand + params sees params keys (no CB-2083, auto-multiplicity works).
    s.execute("transform.run", json!({ "sheet_id": "u_math", "source_sheet_id": "xy2", "kind": "normalize" })).expect("seed u_math");
    s.execute("analysis.updateParams", json!({ "sheet_id": "u_math", "kind": "math", "params": { "x_transform": "log10" } })).expect("update math");
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("u_math")).unwrap().analysis.kind,
        AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::Math { x_transform: Some(_), y_transform: None, .. })
    ));

    s.execute("stats.run", json!({ "sheet_id": "u_aov", "source_sheet_id": "col3", "kind": "descriptive" })).expect("seed u_aov");
    s.execute("analysis.updateParams", json!({ "sheet_id": "u_aov", "kind": "ordinary_one_way_anova", "params": { "control_column": 0 } }))
        .expect("update aov vs control");
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("u_aov")).unwrap().analysis.kind,
        AnalysisKind::OneWayAnova(a) if a.multiplicity.method == MultiplicityMethod::Dunnett { control_column: 0 }
    ));

    // A-SYS-5: one-sample parity (omitted `selected_data_sets` matches `[0]` on both raw-replicate and
    // pre-summarized multi-column ColumnTables, pinned by `curvebook-stats` tests; explicit multi-column
    // selection applies HolmBonferroni on both `stats.run` and `analysis.updateParams`).
    s.execute("stats.run", json!({ "sheet_id": "os_omit", "source_sheet_id": "col3", "kind": "one_sample_t" })).expect("os_omit");
    s.execute("stats.run", json!({ "sheet_id": "os_col0", "source_sheet_id": "col3", "kind": "one_sample_t", "selected_data_sets": [0] }))
        .expect("os_col0");
    assert_eq!(
        s.document().result_sheet(&SheetId::new("os_omit")).unwrap().analysis.kind,
        s.document().result_sheet(&SheetId::new("os_col0")).unwrap().analysis.kind
    );
    assert_eq!(s.document().result_sheet(&SheetId::new("os_omit")).unwrap().tabs, s.document().result_sheet(&SheetId::new("os_col0")).unwrap().tabs);
    s.execute("analysis.updateParams", json!({ "sheet_id": "u_aov", "kind": "one_sample_t", "selected_data_sets": [0, 1, 2] }))
        .expect("switch to multi-col one_sample_t");
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("u_aov")).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(tg) if tg.multiplicity.method == MultiplicityMethod::HolmBonferroni
    ));

    let mut pre = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, curvebook_doc::SubcolumnMode::MeanSdN, 3, 1).unwrap();
    for (c, (m, sd, n)) in [(10.0, 2.0, 6.0), (12.0, 2.5, 6.0), (15.0, 3.0, 6.0)].into_iter().enumerate() {
        pre.data_sets[c].cells[0] = vec![Cell::number(m), Cell::number(sd), Cell::number(n)];
    }
    let mut pre_doc = ProjectDocument::new("PreSum").unwrap();
    pre_doc.add_data_sheet(DataSheet::new("pre3", "Pre3", TableArchetype::Column(pre)).unwrap()).unwrap();
    let mut pre_s = Session::from_document(pre_doc);
    pre_s.execute("stats.run", json!({ "sheet_id": "p_omit", "source_sheet_id": "pre3", "kind": "one_sample_t" })).expect("p_omit");
    pre_s
        .execute("stats.run", json!({ "sheet_id": "p_col0", "source_sheet_id": "pre3", "kind": "one_sample_t", "selected_data_sets": [0] }))
        .expect("p_col0");
    assert_eq!(
        pre_s.document().result_sheet(&SheetId::new("p_omit")).unwrap().analysis.kind,
        pre_s.document().result_sheet(&SheetId::new("p_col0")).unwrap().analysis.kind
    );
    assert_eq!(
        pre_s.document().result_sheet(&SheetId::new("p_omit")).unwrap().tabs,
        pre_s.document().result_sheet(&SheetId::new("p_col0")).unwrap().tabs
    );

    // A-SYS-7: try_raw_analysis_spec syncs multiplicity threshold with confidence_percent.
    let raw_spec = curvebook_doc::AnalysisSpec::new("raw_aov", "col3", AnalysisKind::OneWayAnova(curvebook_doc::OneWayAnovaSpec::default())).unwrap();
    s.execute("analysis.run", json!({ "spec": serde_json::to_value(&raw_spec).unwrap(), "confidence_percent": 90.0 })).expect("raw spec");
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("raw_aov")).unwrap().analysis.kind,
        AnalysisKind::OneWayAnova(a) if (a.multiplicity.threshold - 0.10).abs() < 1e-9
    ));

    assert_pass2_alias_contradictions_and_shorthands(&mut s);
}

fn assert_pass2_alias_contradictions_and_shorthands(s: &mut Session) {
    // A-SYS-8 & A-SYS-9.
    let ret_err = s
        .execute(
            "analysis.retargetData",
            json!({ "sheet_id": "os_omit", "source_sheet_id": "col3", "clear_selected_data_sets": true, "selected_data_sets": [0] }),
        )
        .expect_err("retargetData clear + selected must fail");
    assert_eq!(ret_err.code, ErrorCode::BadInput);
    let clone_ow = s
        .execute("fit.cloneBuiltinEquation", json!({ "builtin_id": "michaelis_menten", "save": false, "overwrite": true }))
        .expect_err("cloneBuiltinEquation save=false + overwrite must fail");
    assert_eq!(clone_ow.code, ErrorCode::BadInput);
    let clone_dir = s
        .execute("fit.cloneBuiltinEquation", json!({ "builtin_id": "michaelis_menten", "save": false, "dir": "." }))
        .expect_err("cloneBuiltinEquation save=false + dir must fail");
    assert_eq!(clone_dir.code, ErrorCode::BadInput);

    // A-SYS-10: contradictory alias / mutually-exclusive pairs.
    for (label, cmd, params) in [
        ("normalize aliases", "transform.run", json!({ "source_sheet_id": "xy2", "kind": "normalize", "output_percent": true, "as_fraction": true })),
        ("rout aliases", "stats.run", json!({ "source_sheet_id": "col3", "kind": "rout", "q_percent": 1.0, "fdr_q_percent": 2.0 })),
        ("corr aliases", "stats.run", json!({ "source_sheet_id": "col3", "kind": "correlation", "method": "pearson", "spearman": true })),
        ("clustering aliases", "stats.run", json!({ "source_sheet_id": "col3", "kind": "clustering", "k_clusters": 2, "k_means_k": 3 })),
        (
            "rm anova sphericity aliases",
            "stats.run",
            json!({ "source_sheet_id": "col3", "kind": "rm_one_way_anova", "geisser_greenhouse": true, "sphericity_correction": "huynh_feldt" }),
        ),
        ("power sidedness aliases", "stats.run", json!({ "source_sheet_id": "col3", "kind": "power", "two_tailed": true, "tail_mode": "TwoSided" })),
        (
            "freq binning aliases",
            "stats.run",
            json!({ "source_sheet_id": "col3", "kind": "frequency_distribution", "binning_rule": "sturges", "bin_width": 2.0 }),
        ),
        (
            "nl identifiability aliases",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "4pl", "identifiability_mode": "identify_unstable_parameters", "identify_unstable_parameters": false }),
        ),
        (
            "linear origin + fixed_point",
            "fit.run",
            json!({ "source_sheet_id": "xy2", "kind": "linear", "force_through_origin": true, "fixed_point": [1.0, 2.0] }),
        ),
        (
            "remove_baseline kind + columns",
            "transform.run",
            json!({ "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_kind": "first_row", "baseline_columns": [0] }),
        ),
        (
            "km single + multi group",
            "stats.run",
            json!({ "source_sheet_id": "mv_pos", "kind": "kaplan_meier", "mv_group_column": 2, "mv_group_columns": [2] }),
        ),
    ] {
        let err = s.execute(cmd, params).expect_err(&format!("{label} must fail"));
        assert_eq!(err.code, ErrorCode::BadInput, "{label}: {err}");
    }

    // `kind: "smooth"` resolves to smoothing (not FirstDerivative), and MV fit.nonlinear inspects positive X.
    s.execute("transform.run", json!({ "sheet_id": "tr_smooth", "source_sheet_id": "xy2", "kind": "smooth" })).expect("smooth");
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("tr_smooth")).unwrap().analysis.kind,
        AnalysisKind::CurveCalculus(cc) if matches!(cc.operation, curvebook_doc::CurveCalculusOp::SmoothSavitzkyGolay { .. })
    ));
    s.execute("fit.run", json!({ "sheet_id": "mv_nl", "source_sheet_id": "mv_pos", "kind": "nonlinear", "allow_failed": true })).expect("mv_nl");
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("mv_nl")).unwrap().analysis.kind,
        AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "agonist_vs_response_4pl"
    ));
}

#[test]
fn pass2_per_variant_mode_gates_and_column_roles_parity() {
    let mut s = Session::new();
    s.execute(
        "table.importCsv",
        json!({ "sheet_id": "col4", "archetype": "column", "csv": "A,B,C,D\n10,12,20,30\n11,13,21,31\n12,14,22,32\n13,15,23,33\n14,16,24,34\n" }),
    )
    .expect("col4");
    s.execute("table.importCsv", json!({ "sheet_id": "xy2", "archetype": "xy", "csv": "X,Y1,Y2\n1,2,10\n2,4,15\n3,6,20\n4,8,25\n5,10,30\n" }))
        .expect("xy2");
    s.execute("table.importCsv", json!({ "sheet_id": "surv1", "archetype": "survival", "csv": "Time,A,B\n1,1,0\n2,0,1\n4,1,1\n6,1,0\n" }))
        .expect("surv1");
    s.execute("table.importCsv", json!({ "sheet_id": "cont1", "archetype": "contingency", "csv": "Out1,Out2\n12,8\n5,15\n" })).expect("cont1");
    s.execute("table.importCsv", json!({ "sheet_id": "mv6", "archetype": "multiple_variables", "csv": "T,S,Y1,Y2,G1,G2\n1,1,10,20,A,X\n2,0,12,24,A,X\n3,1,15,28,A,Y\n4,1,18,32,B,X\n5,0,21,36,B,Y\n6,1,24,40,B,Y\n" }))
        .expect("mv6");
    s.execute("sheet.createData", json!({ "sheet_id": "nest1", "title": "Nest", "kind": "nested", "cols": 2, "rows": 3, "replicates": 2 }))
        .expect("nest1");

    // Representative mode/method/table-kind gates across the 20 variants + 7 column_roles.rs CB-2111 siblings.
    for (label, cmd, params) in [
        (
            "BM permutation_count without permutation_p",
            "stats.run",
            json!({ "source_sheet_id": "col4", "selected_data_sets": [0, 1], "kind": "brunner_munzel", "permutation_count": 500 }),
        ),
        ("KS two_tailed", "stats.run", json!({ "source_sheet_id": "col4", "selected_data_sets": [0, 1], "kind": "ks_test", "two_tailed": false })),
        (
            "MW compute_effect_sizes",
            "stats.run",
            json!({ "source_sheet_id": "col4", "selected_data_sets": [0, 1], "kind": "mann_whitney", "compute_effect_sizes": true }),
        ),
        (
            "normality_only + visible_metrics",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "normality", "visible_metrics": { "sum": true } }),
        ),
        ("descriptive column + include_x_column", "stats.run", json!({ "source_sheet_id": "col4", "kind": "descriptive", "include_x_column": true })),
        (
            "bland_altman column + xy_compare_x_vs_y",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "bland_altman", "xy_compare_x_vs_y": true }),
        ),
        ("bland_altman column + xy_y_column", "stats.run", json!({ "source_sheet_id": "col4", "kind": "bland_altman", "xy_y_column": 0 })),
        ("bland_altman column + xy_y_column null", "stats.run", json!({ "source_sheet_id": "col4", "kind": "bland_altman", "xy_y_column": null })),
        (
            "bland_altman xy Y-vs-Y + xy_y_column",
            "stats.run",
            json!({ "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": false, "xy_y_column": 1 }),
        ),
        (
            "multiple_row paired + assume_equal_sd",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "multiple_row_t_tests", "paired": true, "assume_equal_sd": true }),
        ),
        (
            "multiple_row report_confidence_intervals",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "multiple_row_t_tests", "report_confidence_intervals": true }),
        ),
        ("nested_t + multiplicity", "stats.run", json!({ "source_sheet_id": "nest1", "kind": "nested_t", "multiplicity": "tukey" })),
        ("fisher + null_proportion", "stats.run", json!({ "source_sheet_id": "cont1", "kind": "fisher_exact", "null_proportion": 0.5 })),
        ("km survival + mv_time_column", "stats.run", json!({ "source_sheet_id": "surv1", "kind": "kaplan_meier", "mv_time_column": 0 })),
        (
            "linear_glm + classification_cutoff",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "linear_glm", "response_column": 2, "predictor_columns": [3], "classification_cutoff": 0.5 }),
        ),
        (
            "linear_glm + profile_likelihood",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "linear_glm", "response_column": 2, "predictor_columns": [3], "ci_method": "profile_likelihood" }),
        ),
        ("deming + confidence_bands", "fit.run", json!({ "source_sheet_id": "xy2", "kind": "deming", "confidence_bands": true })),
        ("nl unweighted + weighting_source", "fit.run", json!({ "source_sheet_id": "xy2", "kind": "4pl", "weighting_source": "predicted_y" })),
        ("nl create_summary_graph without param", "fit.run", json!({ "source_sheet_id": "xy2", "kind": "4pl", "create_summary_graph": true })),
        ("power t-test + num_groups", "stats.run", json!({ "source_sheet_id": "col4", "kind": "power", "family": "unpaired_t", "num_groups": 3 })),
        ("spline cubic + smoothing_knots", "fit.run", json!({ "source_sheet_id": "xy2", "kind": "cubic_spline", "smoothing_knots": 5 })),
        (
            "row_stats mean_sd + upper_percentile",
            "transform.run",
            json!({ "source_sheet_id": "col4", "kind": "row_statistics", "summary": "mean_sd", "upper_percentile": 90.0 }),
        ),
        ("ancova xy + response_column", "stats.run", json!({ "source_sheet_id": "xy2", "kind": "ancova", "response_column": 0 })),
        ("competing_risks survival + time_column", "stats.run", json!({ "source_sheet_id": "surv1", "kind": "competing_risks", "time_column": 0 })),
        ("cmh contingency + exposure_column", "stats.run", json!({ "source_sheet_id": "cont1", "kind": "cmh", "exposure_column": 0 })),
        ("math column + x_transform", "transform.run", json!({ "source_sheet_id": "col4", "kind": "math", "x_transform": "log10" })),
        (
            "random_sample unstratified + proportional_allocation",
            "transform.run",
            json!({ "source_sheet_id": "col4", "kind": "random_sample", "proportional_allocation": false }),
        ),
        // column_roles.rs CB-2111 siblings:
        (
            "passing_bablok explicit + conflicting selected",
            "stats.run",
            json!({ "source_sheet_id": "col4", "kind": "passing_bablok", "x_column": 0, "y_column": 1, "selected_data_sets": [2, 3] }),
        ),
        ("glm xy excess selected_data_sets", "stats.run", json!({ "source_sheet_id": "xy2", "kind": "linear_glm", "selected_data_sets": [0, 1] })),
        (
            "cox explicit + conflicting selected",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "cox", "time_column": 0, "status_column": 1, "predictor_columns": [2], "selected_data_sets": [0, 1, 3] }),
        ),
        (
            "competing_risks mv >3 selected",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "competing_risks", "selected_data_sets": [0, 1, 2, 4] }),
        ),
        (
            "two_group mv cat + 2 num selected",
            "stats.run",
            json!({ "source_sheet_id": "mv6", "kind": "unpaired_t", "selected_data_sets": [4, 2, 3] }),
        ),
        ("manova 2 categorical selected", "stats.run", json!({ "source_sheet_id": "mv6", "kind": "manova", "selected_data_sets": [4, 5, 2, 3] })),
        ("km mv excess selected", "stats.run", json!({ "source_sheet_id": "mv6", "kind": "kaplan_meier", "selected_data_sets": [0, 1, 2, 3, 4] })),
    ] {
        let err = s.execute(cmd, params).expect_err(&format!("{label} must fail"));
        assert_eq!(err.code, ErrorCode::BadInput, "{label}: {err}");
    }
}

#[test]
fn pass2_deming_model_ii_patches_deming_error_and_matches_deming_alias_exactly() {
    let mut s = Session::new();
    s.execute("table.importCsv", json!({ "sheet_id": "xy_dem", "archetype": "xy", "csv": "X,Y\n1,2.2\n2,3.9\n3,6.4\n4,7.8\n5,10.3\n" })).unwrap();

    // 1. fit.run with canonical `deming_model_ii: true` + `deming_error` must patch `deming_error`
    // and match `deming: true` bit-for-bit.
    s.execute(
        "fit.run",
        json!({
            "sheet_id": "r_canon",
            "source_sheet_id": "xy_dem",
            "kind": "linear",
            "deming_model_ii": true,
            "deming_error": { "VarianceRatio": { "lambda": 2.0 } }
        }),
    )
    .unwrap();
    s.execute(
        "fit.run",
        json!({
            "sheet_id": "r_alias",
            "source_sheet_id": "xy_dem",
            "kind": "linear",
            "deming": true,
            "deming_error": { "VarianceRatio": { "lambda": 2.0 } }
        }),
    )
    .unwrap();
    s.execute(
        "fit.run",
        json!({
            "sheet_id": "r_eq",
            "source_sheet_id": "xy_dem",
            "kind": "linear",
            "deming_model_ii": true
        }),
    )
    .unwrap();

    let spec_canon = s.document().result_sheet(&SheetId::new("r_canon")).unwrap().analysis.kind.clone();
    let spec_alias = s.document().result_sheet(&SheetId::new("r_alias")).unwrap().analysis.kind.clone();
    assert_eq!(spec_canon, spec_alias, "`deming_model_ii: true` must store identical LinearRegressionSpec to `deming: true`");
    let AnalysisKind::LinearRegression(ref lr_canon) = spec_canon else { panic!("expected linear") };
    assert!(lr_canon.deming_model_ii);
    assert_eq!(lr_canon.deming_error, curvebook_doc::DemingErrorSpec::VarianceRatio { lambda: 2.0 });

    let tabs_canon = s.document().result_sheet(&SheetId::new("r_canon")).unwrap().tabs.clone();
    let tabs_alias = s.document().result_sheet(&SheetId::new("r_alias")).unwrap().tabs.clone();
    let tabs_eq = s.document().result_sheet(&SheetId::new("r_eq")).unwrap().tabs.clone();
    assert_eq!(tabs_canon, tabs_alias, "`deming_model_ii: true` + `deming_error` must match `deming: true` bit-for-bit");
    assert_ne!(tabs_canon, tabs_eq, "`lambda = 2.0` Deming fit must differ from default `EqualError` fit");

    // 2. analysis.updateParams toggling an OLS fit to Deming + `deming_error` in one call patches both.
    s.execute("fit.run", json!({ "sheet_id": "r_ols", "source_sheet_id": "xy_dem", "kind": "linear" })).unwrap();
    s.execute(
        "analysis.updateParams",
        json!({
            "sheet_id": "r_ols",
            "params": {
                "deming_model_ii": true,
                "deming_error": { "VarianceRatio": { "lambda": 2.0 } }
            }
        }),
    )
    .unwrap();
    let updated_kind = &s.document().result_sheet(&SheetId::new("r_ols")).unwrap().analysis.kind;
    assert_eq!(updated_kind, &spec_canon, "updateParams toggling OLS -> Deming + deming_error must patch both");

    // 3. Toggling back to OLS via `deming_model_ii: false` cleanly resets stale `deming_error`.
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_ols", "params": { "deming_model_ii": false } })).unwrap();
    let AnalysisKind::LinearRegression(lr_reset) = &s.document().result_sheet(&SheetId::new("r_ols")).unwrap().analysis.kind else {
        panic!("expected linear");
    };
    assert!(!lr_reset.deming_model_ii);
    assert_eq!(lr_reset.deming_error, curvebook_doc::DemingErrorSpec::default());

    // 4. OLS + `deming_error` or `deming_error_from_duplicates` remains strictly refused.
    for (label, params) in [
        ("ols + deming_error", json!({ "source_sheet_id": "xy_dem", "kind": "linear", "deming_error": { "VarianceRatio": { "lambda": 2.0 } } })),
        ("ols + deming_error_from_duplicates", json!({ "source_sheet_id": "xy_dem", "kind": "linear", "deming_error_from_duplicates": true })),
        (
            "deming_model_ii: false + deming_error",
            json!({ "source_sheet_id": "xy_dem", "kind": "linear", "deming_model_ii": false, "deming_error": { "VarianceRatio": { "lambda": 2.0 } } }),
        ),
        (
            "deming_model_ii: true + both error sources",
            json!({
                "source_sheet_id": "xy_dem",
                "kind": "linear",
                "deming_model_ii": true,
                "deming_error_from_duplicates": true,
                "deming_error": { "VarianceRatio": { "lambda": 2.0 } }
            }),
        ),
    ] {
        let err = s.execute("fit.run", params).expect_err(&format!("{label} must fail"));
        assert_eq!(err.code, ErrorCode::BadInput, "{label}: {err}");
    }
}

#[test]
fn pass2_flat_update_params_mode_toggle_off_clears_stale_fields_while_refusing_explicit_contradictions() {
    let mut s = Session::new();
    s.execute("table.importCsv", json!({ "sheet_id": "col2", "archetype": "column", "csv": "A,B\n10,15\n12,17\n14,19\n11,16\n13,18\n" })).unwrap();
    s.execute("table.importCsv", json!({ "sheet_id": "xy1", "archetype": "xy", "csv": "X,Y\n1,2.1\n2,4.3\n3,5.8\n4,8.2\n5,9.9\n6,12.1\n" })).unwrap();
    s.execute("table.importCsv", json!({ "sheet_id": "surv1", "archetype": "survival", "csv": "T,A,B\n1,1,0\n2,0,1\n3,1,0\n5,0,1\n7,1,1\n" }))
        .unwrap();
    s.execute("table.importCsv", json!({ "sheet_id": "cont1", "archetype": "contingency", "csv": "Out1,Out2\n12,8\n5,15\n" })).unwrap();
    s.execute(
        "table.importCsv",
        json!({ "sheet_id": "grp2", "archetype": "grouped", "replicates": 2, "csv": "A,A,B,B\n10,11,14,15\n12,13,18,19\n" }),
    )
    .unwrap();
    s.execute(
        "table.importCsv",
        json!({ "sheet_id": "mv_rs", "archetype": "multiple_variables", "csv": "Group,Val\nA,1\nA,2\nA,3\nB,4\nB,5\nB,6\n" }),
    )
    .unwrap();

    assert_toggle_off_compare_and_descriptive(&mut s);
    assert_toggle_off_regression_and_transform(&mut s);
}

fn assert_bad_update(s: &mut Session, label: &str, sheet_id: &str, params: Value) {
    let err = s.execute("analysis.updateParams", json!({ "sheet_id": sheet_id, "params": params })).expect_err(&format!("{label} must fail"));
    assert_eq!(err.code, ErrorCode::BadInput, "{label}: {err}");
}

fn assert_toggle_off_compare_and_descriptive(s: &mut Session) {
    // 1. TwoGroupComparison (BrunnerMunzel): permutation_p: false clears permutation_count/seed.
    s.execute(
        "stats.run",
        json!({ "sheet_id": "r_bm", "source_sheet_id": "col2", "kind": "brunner_munzel", "permutation_p": true, "permutation_count": 500, "permutation_seed": 7 }),
    )
    .unwrap();
    assert_bad_update(s, "bm contradiction", "r_bm", json!({ "permutation_p": false, "permutation_count": 500 }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_bm", "params": { "permutation_p": false } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_bm")).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(tg) if !tg.permutation_p && tg.permutation_count.is_none() && tg.permutation_seed.is_none()
    ));

    // 2. DescriptiveStats: normality_only: true clears stale summary fields.
    s.execute(
        "stats.run",
        json!({ "sheet_id": "r_desc", "source_sheet_id": "col2", "kind": "descriptive", "custom_upper_percentile": 90.0, "hypothetical_value": 10.0, "significant_digits": 4 }),
    )
    .unwrap();
    assert_bad_update(s, "desc contradiction", "r_desc", json!({ "normality_only": true, "significant_digits": 4 }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_desc", "params": { "normality_only": true } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_desc")).unwrap().analysis.kind,
        AnalysisKind::DescriptiveStats(d)
            if d.normality_only && d.custom_upper_percentile.is_none() && d.hypothetical_value.is_none() && d.significant_digits.is_none()
    ));

    // 3. FactorialAnova: multiplicity: "none" clears factor/pair selectors; repeated_measures: "none" clears RM fields.
    s.execute(
        "stats.run",
        json!({ "sheet_id": "r_fac", "source_sheet_id": "grp2", "kind": "two_way_anova", "repeated_measures": "row", "mixed_effects_reml": true, "multiplicity": "holm", "all_pairs_factor": 0 }),
    )
    .unwrap();
    assert_bad_update(s, "fac contradiction", "r_fac", json!({ "multiplicity": "none", "all_pairs_factor": 0 }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_fac", "params": { "multiplicity": "none", "repeated_measures": "none" } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_fac")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(f) if f.all_pairs_factor.is_none() && !f.mixed_effects_reml && !f.has_repeated_measures()
    ));

    // 4. Contingency: compute_odds_and_risk_ratios: false clears nnt_*; compute_sensitivity_specificity: false clears diagnostic_ci_method.
    s.execute(
        "stats.run",
        json!({ "sheet_id": "r_cont", "source_sheet_id": "cont1", "kind": "fisher_exact", "compute_odds_and_risk_ratios": true, "nnt_treatment_row": 0, "compute_sensitivity_specificity": true, "diagnostic_ci_method": "clopper_pearson" }),
    )
    .unwrap();
    assert_bad_update(s, "cont contradiction", "r_cont", json!({ "compute_odds_and_risk_ratios": false, "nnt_treatment_row": 0 }));
    s.execute(
        "analysis.updateParams",
        json!({ "sheet_id": "r_cont", "params": { "compute_odds_and_risk_ratios": false, "compute_sensitivity_specificity": false } }),
    )
    .unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_cont")).unwrap().analysis.kind,
        AnalysisKind::Contingency(c) if c.nnt_treatment_row.is_none() && !c.compute_odds_and_risk_ratios
    ));

    // 4b. BlandAltman: xy_compare_x_vs_y: false clears xy_y_column while refusing explicit contradiction.
    s.execute("table.importCsv", json!({ "sheet_id": "xy_ba", "archetype": "xy", "csv": "X,Y1,Y2\n1,2,10\n2,4,15\n3,6,20\n4,8,25\n5,10,30\n" }))
        .unwrap();
    s.execute(
        "stats.run",
        json!({ "sheet_id": "r_ba", "source_sheet_id": "xy_ba", "kind": "bland_altman", "xy_compare_x_vs_y": true, "xy_y_column": 1 }),
    )
    .unwrap();
    assert_bad_update(s, "ba contradiction", "r_ba", json!({ "xy_compare_x_vs_y": false, "xy_y_column": 1 }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_ba", "params": { "xy_compare_x_vs_y": false } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_ba")).unwrap().analysis.kind,
        AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y == Some(false) && ba.xy_y_column.is_none()
    ));
}

fn assert_toggle_off_regression_and_transform(s: &mut Session) {
    // 5. RowStatistics: switching away from median_percentiles clears upper_percentile.
    s.execute("transform.run", json!({ "sheet_id": "r_row", "source_sheet_id": "col2", "kind": "row_statistics", "summary": "median_percentiles", "upper_percentile": 90.0 }))
        .unwrap();
    assert_bad_update(s, "row contradiction", "r_row", json!({ "summary": "mean_sd", "upper_percentile": 90.0 }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_row", "params": { "summary": "mean_sd" } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_row")).unwrap().analysis.kind,
        AnalysisKind::RowStatistics(rs) if rs.upper_percentile.is_none()
    ));

    // 6. FitSplineLowess: switching SmoothingSpline -> Lowess -> CubicSpline clears inactive fields.
    s.execute("transform.run", json!({ "sheet_id": "r_sp", "source_sheet_id": "xy1", "kind": "smoothing_spline", "smoothing_knots": 5 })).unwrap();
    assert_bad_update(s, "spline contradiction", "r_sp", json!({ "method": "lowess", "smoothing_knots": 5 }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_sp", "params": { "method": "lowess", "lowess_fraction": 0.5 } })).unwrap();
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_sp", "params": { "method": "cubic_spline" } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_sp")).unwrap().analysis.kind,
        AnalysisKind::FitSplineLowess(sp) if sp.smoothing_knots.is_none() && sp.lowess_fraction.is_none()
    ));

    // 7. LinearRegression: confidence_bands: false clears working_hotelling_bands.
    s.execute(
        "fit.run",
        json!({ "sheet_id": "r_lr", "source_sheet_id": "xy1", "kind": "linear", "confidence_bands": true, "working_hotelling_bands": true }),
    )
    .unwrap();
    assert_bad_update(s, "lr contradiction", "r_lr", json!({ "confidence_bands": false, "working_hotelling_bands": true }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_lr", "params": { "confidence_bands": false } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_lr")).unwrap().analysis.kind,
        AnalysisKind::LinearRegression(lr) if !lr.confidence_bands && !lr.working_hotelling_bands
    ));

    // 8. KaplanMeier: compute_rmst: false clears rmst_horizon.
    s.execute(
        "stats.run",
        json!({ "sheet_id": "r_km", "source_sheet_id": "surv1", "kind": "kaplan_meier", "compute_rmst": true, "rmst_horizon": 4.0 }),
    )
    .unwrap();
    assert_bad_update(s, "km contradiction", "r_km", json!({ "compute_rmst": false, "rmst_horizon": 4.0 }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_km", "params": { "compute_rmst": false } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_km")).unwrap().analysis.kind,
        AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { compute_rmst: false, rmst_horizon: None, .. })
    ));

    // 9. NonlinearRegression: clearing summary_parameter clears create_summary_graph.
    s.execute(
        "fit.run",
        json!({ "sheet_id": "r_nl", "source_sheet_id": "xy1", "kind": "michaelis_menten", "summary_parameter": "Vmax", "create_summary_graph": true }),
    )
    .unwrap();
    assert_bad_update(s, "nl contradiction", "r_nl", json!({ "summary_parameter": null, "create_summary_graph": true }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_nl", "params": { "summary_parameter": null } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_nl")).unwrap().analysis.kind,
        AnalysisKind::NonlinearRegression(nl) if nl.summary_parameter.is_none() && !nl.create_summary_graph
    ));

    // 10. Transform::RandomSample: clearing stratify_column clears proportional_allocation.
    s.execute("transform.run", json!({ "sheet_id": "r_rs", "source_sheet_id": "mv_rs", "kind": "random_sample", "sample_size": 4, "stratify_column": 0, "proportional_allocation": true }))
        .unwrap();
    assert_bad_update(s, "rs contradiction", "r_rs", json!({ "stratify_column": null, "proportional_allocation": true }));
    s.execute("analysis.updateParams", json!({ "sheet_id": "r_rs", "params": { "stratify_column": null } })).unwrap();
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r_rs")).unwrap().analysis.kind,
        AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::RandomSample { stratify_column: None, proportional_allocation: false, .. })
    ));
}
