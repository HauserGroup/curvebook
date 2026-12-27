//! End-to-end engine workflows for general ANCOVA, Holm-Bonferroni & Duncan multiplicity,
//! Lineweaver-Burk double-reciprocal transforms, CurveCalculus, Kendall's tau-b,
//! standalone Dendrograms, and PCA Biplots.

use crate::prelude::*;
use curvebook_testkit::oracle::CaseFile;

#[test]
fn ancova_mv_xy_multiplicity_and_methods_report_e2e() -> Result<(), Box<dyn std::error::Error>> {
    let oracles =
        CaseFile::from_json_str("crates/engine/tests/oracles/ancova_multivariate.json", include_str!("../oracles/ancova_multivariate.json"))?;
    let case = oracles.case("ancova_two_covariate_type3_group_f")?;
    let g_labels = case.input_str_vec(&oracles.file, "groups")?;
    let x1 = case.input_f64_vec(&oracles.file, "x1")?;
    let x2 = case.input_f64_vec(&oracles.file, "x2")?;
    let y_base = case.input_f64_vec(&oracles.file, "y_base")?;
    let eps = case.input_f64_vec(&oracles.file, "eps")?;

    let y_cells: Vec<Cell> = (0..14).map(|r| Cell::number(y_base[r] + 0.7 * x2[r] + eps[r])).collect();
    let g_cells: Vec<Cell> = g_labels.iter().map(|g| Cell::text(g.as_str())).collect();
    let x1_cells: Vec<Cell> = x1.iter().map(|&v| Cell::number(v)).collect();
    let x2_cells: Vec<Cell> = x2.iter().map(|&v| Cell::number(v)).collect();

    let ancova_ds = mv_sheet(
        "ancova-study",
        "ANCOVA Study",
        &[],
        &[
            ("Response", Some(VariableRole::Continuous), &y_cells),
            ("Treatment", Some(VariableRole::Categorical), &g_cells),
            ("BaselineX1", Some(VariableRole::Continuous), &x1_cells),
            ("CovariateX2", Some(VariableRole::Continuous), &x2_cells),
        ],
    );
    let col_ds = col_sheet(
        "groups-col",
        "Groups",
        &[
            ("Control", &[10.0, 10.4, 9.8, 10.2, 10.1]),
            ("Low", &[10.8, 11.1, 10.6, 10.9, 11.0]),
            ("Mid", &[11.9, 12.2, 11.7, 12.0, 12.1]),
            ("High", &[13.8, 14.2, 13.5, 14.0, 13.9]),
        ],
    );

    let mut sess = session_with("ANCOVA E2E", vec![ancova_ds, col_ds]);

    // 1. 2-covariate ANCOVA with Holm-Bonferroni post-hoc
    let run_out = sess.execute(
        "stats.run",
        json!({
            "source_sheet_id": "ancova-study",
            "kind": "ancova",
            "response_column": 0,
            "group_column": 1,
            "covariate_columns": [2, 3],
            "ss_type": "TypeIII",
            "test_homogeneity_of_slopes": true,
            "multiplicity": "holm_bonferroni"
        }),
    )?;
    let res_id = run_out.payload["sheet_id"].as_str().ok_or("missing ancova sheet_id")?.to_owned();
    let rs = sess.document().result_sheet(&SheetId::new(res_id.as_str())).ok_or("missing ancova result")?;
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-table"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-adjusted-means"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-covariate-slopes"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-homogeneity"));
    assert!(rs.tabs.iter().any(|t| t.id == "ancova-posthoc"));
    assert_eq!(rs.pairwise_comparisons.len(), 3);
    oracles.assert_single("ancova_two_covariate_type3_group_f", rs.lookup_scalar("Group F", None).ok_or("Group F")?);

    // 2. Switch to Duncan post-hoc via analysis.updateParams and verify methods report across formats
    sess.execute("analysis.updateParams", json!({ "sheet_id": res_id, "multiplicity": "duncan" }))?;
    let rs_duncan = sess.document().result_sheet(&SheetId::new(res_id.as_str())).ok_or("missing duncan result")?;
    assert!(matches!(
        &rs_duncan.analysis.kind,
        AnalysisKind::Ancova(spec) if spec.multiplicity.method == MultiplicityMethod::Duncan
    ));
    for fmt in ["plain", "markdown", "latex"] {
        let rep = sess.execute("result.generateReport", json!({ "result_sheet_id": res_id, "format": fmt }))?;
        let text = rep.payload["report"].as_str().ok_or("missing report")?;
        assert!(text.contains("analysis of covariance") || text.contains("ANCOVA"), "{fmt}: {text}");
        assert!(text.contains("Duncan"), "{fmt}: {text}");
        assert!(text.contains("Maxwell & Delaney") || text.contains(r"Maxwell \& Delaney"), "{fmt}: {text}");
    }

    // 3. One-way ANOVA with Holm-Bonferroni and Duncan multiplicity shorthands
    let holm_out =
        sess.execute("stats.run", json!({ "source_sheet_id": "groups-col", "kind": "one_way_anova", "multiplicity": "holm", "control_column": 0 }))?;
    let holm_id = holm_out.payload["sheet_id"].as_str().ok_or("missing holm sheet_id")?;
    let holm_rs = sess.document().result_sheet(&SheetId::new(holm_id)).ok_or("missing holm rs")?;
    assert_eq!(holm_rs.pairwise_comparisons.len(), 3);
    let holm_rep = sess.execute("result.generateReport", json!({ "result_sheet_id": holm_id, "format": "plain" }))?;
    let holm_text = holm_rep.payload["report"].as_str().ok_or("rep")?;
    assert!(holm_text.contains("Holm–Bonferroni") || holm_text.contains("Holm-Bonferroni"), "{holm_text}");

    let dunc_out = sess.execute("stats.run", json!({ "source_sheet_id": "groups-col", "kind": "one_way_anova", "multiplicity": "duncan" }))?;
    let dunc_id = dunc_out.payload["sheet_id"].as_str().ok_or("missing dunc sheet_id")?;
    let dunc_rs = sess.document().result_sheet(&SheetId::new(dunc_id)).ok_or("missing dunc rs")?;
    assert_eq!(dunc_rs.pairwise_comparisons.len(), 6);
    Ok(())
}

#[test]
fn lineweaver_burk_curve_calculus_kendall_dendrogram_and_biplot_e2e() -> Result<(), Box<dyn std::error::Error>> {
    let xs = [0.0_f64, 1.0, 2.0, 4.0, 8.0];
    let ys: Vec<f64> = xs.iter().map(|&s| if s == 0.0 { 0.0 } else { 100.0 * s / (2.0 + s) }).collect();
    let xy_ds = xy_sheet("mm-xy", "Michaelis-Menten", "[Substrate] (uM)", &xs, &[("Velocity", &ys)]);

    let mv_rows = [
        ("Ctrl", 1.0, 2.0, 8.0),
        ("Ctrl", 2.0, 2.0, 7.5),
        ("Ctrl", 2.0, 3.0, 7.0),
        ("Ctrl", 3.0, 5.0, 6.2),
        ("Drug", 4.0, 5.0, 3.5),
        ("Drug", 5.0, 6.0, 2.8),
        ("Drug", 6.0, 7.0, 2.1),
        ("Drug", 7.0, 8.0, 1.5),
    ];
    let g_col: Vec<Cell> = mv_rows.iter().map(|(g, _, _, _)| Cell::text(*g)).collect();
    let a_col: Vec<Cell> = mv_rows.iter().map(|(_, a, _, _)| Cell::number(*a)).collect();
    let b_col: Vec<Cell> = mv_rows.iter().map(|(_, _, b, _)| Cell::number(*b)).collect();
    let c_col: Vec<Cell> = mv_rows.iter().map(|(_, _, _, c)| Cell::number(*c)).collect();
    let mv_ds = mv_sheet(
        "mv-panel",
        "MV Panel",
        &[],
        &[
            ("Group", Some(VariableRole::Categorical), &g_col),
            ("VarA", Some(VariableRole::Continuous), &a_col),
            ("VarB", Some(VariableRole::Continuous), &b_col),
            ("VarC", Some(VariableRole::Continuous), &c_col),
        ],
    );

    let mut sess = session_with("Tier 2-3 Workflows", vec![xy_ds, mv_ds]);

    // 1. Lineweaver-Burk double-reciprocal transform & XY graph
    let lb_out = sess.execute(
        "transform.run",
        json!({
            "source_sheet_id": "mm-xy",
            "kind": "math",
            "pharmacology_preset": "LineweaverBurk",
            "create_graph": true
        }),
    )?;
    let lb_id = lb_out.payload["sheet_id"].as_str().ok_or("missing lb_id")?;
    let lb_rs = sess.document().result_sheet(&SheetId::new(lb_id)).ok_or("missing lb rs")?;
    assert!((lb_rs.lookup_scalar("Apparent Vmax", Some(0)).ok_or("vmax")? - 100.0).abs() < 1e-10);
    assert!((lb_rs.lookup_scalar("Apparent Km", Some(0)).ok_or("km")? - 2.0).abs() < 1e-10);
    assert!(lb_rs.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("distortion")));
    let lb_graph_id = lb_out.payload["graph_sheet_id"].as_str().ok_or("missing lb graph")?;
    let lb_svg = sess.execute("graph.exportSvg", json!({ "sheet_id": lb_graph_id }))?;
    assert!(lb_svg.payload["svg"].as_str().ok_or("svg")?.contains("<svg"));

    // 2. CurveCalculus (Savitzky-Golay smoothing) with auto-graphing
    let cc_out = sess.execute(
        "transform.run",
        json!({
            "source_sheet_id": "mm-xy",
            "kind": "curve_calculus",
            "operation": { "SmoothSavitzkyGolay": { "window": 5, "order": 2 } },
            "create_graph": true
        }),
    )?;
    let cc_id = cc_out.payload["sheet_id"].as_str().ok_or("missing cc_id")?;
    assert!(sess.document().result_sheet(&SheetId::new(cc_id)).and_then(|r| r.analyzable_data.as_ref()).is_some());
    assert!(cc_out.payload["graph_sheet_id"].as_str().is_some());

    // 3a. Kendall's tau-b correlation matrix
    let kendall_out = sess.execute("stats.run", json!({ "source_sheet_id": "mv-panel", "kind": "kendall", "selected_data_sets": [1, 2, 3] }))?;
    let kendall_id = kendall_out.payload["sheet_id"].as_str().ok_or("missing kendall_id")?;
    let kendall_rep = sess.execute("result.generateReport", json!({ "result_sheet_id": kendall_id, "format": "plain" }))?;
    assert!(kendall_rep.payload["report"].as_str().ok_or("kendall rep")?.contains("Kendall"));

    // 3b. PCA + standalone PCA Biplot SVG export
    let pca_out = sess.execute("stats.run", json!({ "source_sheet_id": "mv-panel", "kind": "pca", "selected_data_sets": [1, 2, 3] }))?;
    let pca_id = pca_out.payload["sheet_id"].as_str().ok_or("missing pca_id")?;
    let biplot_g = sess.execute(
        "graph.create",
        json!({ "data_sheet_id": pca_id, "kind": GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot), "initialized": true }),
    )?;
    let biplot_gid = biplot_g.payload["sheet_id"].as_str().ok_or("missing biplot_gid")?;
    let biplot_svg = sess.execute("graph.exportSvg", json!({ "sheet_id": biplot_gid }))?;
    let biplot_svg_str = biplot_svg.payload["svg"].as_str().ok_or("biplot svg")?;
    assert!(biplot_svg_str.contains("<svg") && biplot_svg_str.contains("VarA"));

    // 3c. Hierarchical Clustering + standalone Dendrogram SVG export
    let cl_out = sess
        .execute("stats.run", json!({ "source_sheet_id": "mv-panel", "kind": "clustering", "selected_data_sets": [1, 2, 3], "cut_height": 2.0 }))?;
    let cl_id = cl_out.payload["sheet_id"].as_str().ok_or("missing cl_id")?;
    let dendro_g = sess.execute("graph.create", json!({ "data_sheet_id": cl_id, "kind": "dendrogram", "initialized": true }))?;
    let dendro_gid = dendro_g.payload["sheet_id"].as_str().ok_or("missing dendro_gid")?;
    // Also verify graph.setKind with the UI option_id alias "diag.dendrogram"
    sess.execute("graph.setKind", json!({ "sheet_id": dendro_gid, "kind": "dendrogram", "option_id": "diag.dendrogram" }))?;
    let dendro_svg = sess.execute("graph.exportSvg", json!({ "sheet_id": dendro_gid }))?;
    assert!(dendro_svg.payload["svg"].as_str().ok_or("dendro svg")?.contains("<svg"));
    Ok(())
}

#[test]
fn ancova_and_mv_factorial_reports_render_factor_level_names_not_mv_column_titles() -> Result<(), Box<dyn std::error::Error>> {
    // Give MV columns distinctive variable titles so any leak of MV column titles into
    // control/selected-pairs clauses is caught immediately.
    let g_labels =
        ["Vehicle", "Vehicle", "Vehicle", "Vehicle", "DoseLow", "DoseLow", "DoseLow", "DoseLow", "DoseHigh", "DoseHigh", "DoseHigh", "DoseHigh"];
    let x1 = [1.0, 2.0, 3.0, 4.0, 1.5, 2.5, 3.5, 4.5, 1.2, 2.2, 3.2, 4.2];
    let y_vals = [10.0, 11.2, 12.1, 13.4, 15.0, 16.3, 17.2, 18.5, 20.1, 21.0, 22.4, 23.2];
    let y_cells: Vec<Cell> = y_vals.iter().map(|&v| Cell::number(v)).collect();
    let g_cells: Vec<Cell> = g_labels.iter().map(|g| Cell::text(*g)).collect();
    let x_cells: Vec<Cell> = x1.iter().map(|&v| Cell::number(v)).collect();
    let anc_ds = mv_sheet(
        "anc-lvl",
        "ANCOVA Levels",
        &[],
        &[
            ("ResponseVarTitle", Some(VariableRole::Continuous), &y_cells),
            ("ArmColumnTitle", Some(VariableRole::Categorical), &g_cells),
            ("CovariateColumnTitle", Some(VariableRole::Continuous), &x_cells),
        ],
    );

    // 2x2 factorial design in MV: Col 0 = FactorAColTitle (Alpha/Beta), Col 1 = FactorBColTitle (Placebo/Drug), Col 2 = OutcomeColTitle.
    let fa_vals = ["Alpha", "Alpha", "Beta", "Beta", "Alpha", "Alpha", "Beta", "Beta"];
    let fb_vals = ["Placebo", "Drug", "Placebo", "Drug", "Placebo", "Drug", "Placebo", "Drug"];
    let fy_vals = [5.0, 9.0, 6.0, 14.0, 5.4, 9.2, 6.1, 14.3];
    let fa_cells: Vec<Cell> = fa_vals.iter().map(|s| Cell::text(*s)).collect();
    let fb_cells: Vec<Cell> = fb_vals.iter().map(|s| Cell::text(*s)).collect();
    let fy_cells: Vec<Cell> = fy_vals.iter().map(|&v| Cell::number(v)).collect();
    let fac_ds = mv_sheet(
        "fac-lvl",
        "MV Factorial Levels",
        &[],
        &[
            ("FactorAColTitle", Some(VariableRole::Categorical), &fa_cells),
            ("FactorBColTitle", Some(VariableRole::Categorical), &fb_cells),
            ("OutcomeColTitle", Some(VariableRole::Continuous), &fy_cells),
        ],
    );

    let mut sess = session_with("MV Report Levels", vec![anc_ds, fac_ds]);

    // 1. ANCOVA with Dunnett control level (index 1 -> "DoseLow", must NOT emit "ArmColumnTitle").
    sess.execute(
        "analysis.run",
        json!({
            "sheet_id": "anc-ctrl",
            "source_sheet_id": "anc-lvl",
            "kind": "ancova",
            "response_column": 0,
            "group_column": 1,
            "covariate_columns": [2],
            "multiplicity": "dunnett",
            "control_column": 1
        }),
    )?;
    let anc_ctrl_rep = sess.execute("result.generateReport", json!({ "result_sheet_id": "anc-ctrl", "format": "plain" }))?;
    let anc_ctrl_txt = anc_ctrl_rep.payload["report"].as_str().ok_or("anc-ctrl rep")?;
    let anc_ctrl_methods = anc_ctrl_txt
        .split("Statistical and Mathematical Methods")
        .nth(1)
        .unwrap_or(anc_ctrl_txt)
        .split("Stored Results Summary")
        .next()
        .unwrap_or("");
    assert!(
        anc_ctrl_methods.contains("Control group level for post-hoc comparisons: DoseLow."),
        "expected ANCOVA control level DoseLow: {anc_ctrl_methods}"
    );
    assert!(
        !anc_ctrl_methods.contains("Control group level for post-hoc comparisons: ArmColumnTitle")
            && !anc_ctrl_methods.contains("Control column for post-hoc comparisons"),
        "ANCOVA control clause must not emit MV variable column title: {anc_ctrl_methods}"
    );

    // 2. ANCOVA with selected_pairs [[0, 2]] -> "Vehicle vs. DoseHigh", must NOT emit ResponseVarTitle / CovariateColumnTitle.
    sess.execute(
        "analysis.run",
        json!({
            "sheet_id": "anc-pairs",
            "source_sheet_id": "anc-lvl",
            "kind": "ancova",
            "response_column": 0,
            "group_column": 1,
            "covariate_columns": [2],
            "multiplicity": "bonferroni",
            "selected_pairs": [[0, 2]]
        }),
    )?;
    let anc_pairs_rep = sess.execute("result.generateReport", json!({ "result_sheet_id": "anc-pairs", "format": "plain" }))?;
    let anc_pairs_txt = anc_pairs_rep.payload["report"].as_str().ok_or("anc-pairs rep")?;
    let anc_pairs_methods = anc_pairs_txt
        .split("Statistical and Mathematical Methods")
        .nth(1)
        .unwrap_or(anc_pairs_txt)
        .split("Stored Results Summary")
        .next()
        .unwrap_or("");
    assert!(anc_pairs_methods.contains("1 selected group pair(s): Vehicle vs. DoseHigh."), "expected ANCOVA pair level labels: {anc_pairs_methods}");
    assert!(
        !anc_pairs_methods.contains("ResponseVarTitle vs.") && !anc_pairs_methods.contains("vs. CovariateColumnTitle"),
        "ANCOVA selected_pairs must not emit MV variable column titles: {anc_pairs_methods}"
    );

    // 3. MV-Factorial with control_factor=1 and control_column=1 -> "Drug", must NOT emit FactorBColTitle!
    sess.execute(
        "analysis.run",
        json!({
            "sheet_id": "fac-ctrl",
            "source_sheet_id": "fac-lvl",
            "kind": "two_way_anova",
            "multifactor_columns": [0, 1],
            "response_column": 2,
            "control_factor": 1,
            "multiplicity": "bonferroni",
            "control_column": 1
        }),
    )?;
    let fac_ctrl_rep = sess.execute("result.generateReport", json!({ "result_sheet_id": "fac-ctrl", "format": "plain" }))?;
    let fac_ctrl_txt = fac_ctrl_rep.payload["report"].as_str().ok_or("fac-ctrl rep")?;
    let fac_ctrl_methods = fac_ctrl_txt
        .split("Statistical and Mathematical Methods")
        .nth(1)
        .unwrap_or(fac_ctrl_txt)
        .split("Stored Results Summary")
        .next()
        .unwrap_or("");
    assert!(
        fac_ctrl_methods.contains("Control factor-2 level for post-hoc comparisons: Drug."),
        "expected MV-Factorial control level Drug: {fac_ctrl_methods}"
    );
    assert!(
        !fac_ctrl_methods.contains("FactorBColTitle") && !fac_ctrl_methods.contains("FactorAColTitle"),
        "MV-Factorial control methods narrative must not emit MV variable column titles: {fac_ctrl_methods}"
    );

    // 4. MV-Factorial with control_factor=0 and selected_pairs [[0, 1]] -> "Alpha vs. Beta", must NOT emit FactorAColTitle!
    sess.execute(
        "analysis.run",
        json!({
            "sheet_id": "fac-pairs",
            "source_sheet_id": "fac-lvl",
            "kind": "two_way_anova",
            "multifactor_columns": [0, 1],
            "response_column": 2,
            "control_factor": 0,
            "multiplicity": "sidak",
            "selected_pairs": [[0, 1]]
        }),
    )?;
    let fac_pairs_rep = sess.execute("result.generateReport", json!({ "result_sheet_id": "fac-pairs", "format": "plain" }))?;
    let fac_pairs_txt = fac_pairs_rep.payload["report"].as_str().ok_or("fac-pairs rep")?;
    let fac_pairs_methods = fac_pairs_txt
        .split("Statistical and Mathematical Methods")
        .nth(1)
        .unwrap_or(fac_pairs_txt)
        .split("Stored Results Summary")
        .next()
        .unwrap_or("");
    assert!(
        fac_pairs_methods.contains("1 selected factor-1 pair(s): Alpha vs. Beta."),
        "expected MV-Factorial pair labels Alpha vs. Beta: {fac_pairs_methods}"
    );
    assert!(
        !fac_pairs_methods.contains("FactorAColTitle") && !fac_pairs_methods.contains("FactorBColTitle"),
        "MV-Factorial selected_pairs methods narrative must not emit MV variable column titles: {fac_pairs_methods}"
    );

    Ok(())
}

#[test]
fn wave13_analysis_validation_multiplicity_param_rules_and_shorthand_regressions() {
    use curvebook_doc::{AnalysisKind, ErrorCode, ParameterScope, SheetId, SurvivalAnalysisSpec};
    use curvebook_engine::{ExternalPathPolicy, Session};

    let mut s = Session::new();
    s.set_path_policy(ExternalPathPolicy::RejectExternal);
    s.execute("sheet.createData", json!({ "sheet_id": "d-col", "kind": "column", "cols": 3, "rows": 4 })).unwrap();
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "d-col",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 }, { "row": 3, "col": 0, "value": 2.5 },
                { "row": 0, "col": 1, "value": 4.0 }, { "row": 1, "col": 1, "value": 5.0 }, { "row": 2, "col": 1, "value": 6.0 }, { "row": 3, "col": 1, "value": 5.5 },
                { "row": 0, "col": 2, "value": 8.0 }, { "row": 1, "col": 2, "value": 9.0 }, { "row": 2, "col": 2, "value": 10.0 }, { "row": 3, "col": 2, "value": 9.5 }
            ]
        }),
    )
    .unwrap();

    // unknown `kind` under RejectExternal returns BadInput + suggestions, NOT PathEscape.
    let bad_kind = s.execute("stats.run", json!({ "sheet_id": "r-bad", "source_sheet_id": "d-col", "kind": "unpaired_tt" })).unwrap_err();
    assert_eq!(bad_kind.code, ErrorCode::BadInput);
    assert!(bad_kind.remediation.as_deref().is_some_and(|r| r.contains("Did you mean")));

    // FDR multiplicity threshold out of (0, 1) is rejected on both shorthand and raw `spec`.
    for bad_alpha in [0.0, -0.1, 1.0, 2.5] {
        let err = s
            .execute(
                "stats.run",
                json!({ "sheet_id": "r-fdr", "source_sheet_id": "d-col", "kind": "one_way_anova", "multiplicity": "benjamini_hochberg", "alpha": bad_alpha }),
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadInput, "FDR alpha={bad_alpha} must be rejected");
    }

    // top-level `threshold` is rejected (only `alpha` or nested `multiplicity.threshold` is supported) without dead keys in `MULTIPLICITY_GATED_KEYS`.
    let bad_top_thr = s
        .execute(
            "stats.run",
            json!({ "sheet_id": "r-thr-bad", "source_sheet_id": "d-col", "kind": "one_way_anova", "multiplicity": "benjamini_hochberg", "threshold": 0.1 }),
        )
        .unwrap_err();
    assert_eq!(bad_top_thr.code, ErrorCode::BadInput);
    s.execute(
        "stats.run",
        json!({ "sheet_id": "r-thr", "source_sheet_id": "d-col", "kind": "one_way_anova", "multiplicity": "benjamini_hochberg", "alpha": 0.1 }),
    )
    .unwrap();
    if let AnalysisKind::OneWayAnova(spec) = &s.document().result_sheet(&SheetId::new("r-thr")).unwrap().analysis.kind {
        assert!((spec.multiplicity.threshold - 0.1).abs() < 1e-12);
    } else {
        panic!("expected OneWayAnova");
    }

    // `analysis.updateParams` with `kind: "one_way_anova"` + `control_column` auto-upgrades multiplicity to Dunnett.
    s.execute("stats.run", json!({ "sheet_id": "r-upd", "source_sheet_id": "d-col", "kind": "descriptive" })).unwrap();
    s.execute("analysis.updateParams", json!({ "sheet_id": "r-upd", "kind": "one_way_anova", "control_column": 0 })).unwrap();
    if let AnalysisKind::OneWayAnova(spec) = &s.document().result_sheet(&SheetId::new("r-upd")).unwrap().analysis.kind {
        assert_eq!(spec.multiplicity.effective_control_column(), Some(0));
        assert_eq!(spec.multiplicity.method, spec.method.default_vs_control_multiplicity(0).method);
    } else {
        panic!("expected OneWayAnova after updateParams");
    }

    // `analysis.updateParams` rejects `KaplanMeier { compute_rmst: true, rmst_horizon: None }`.
    s.execute("sheet.createData", json!({ "sheet_id": "surv-1", "kind": "survival", "cols": 1, "rows": 4 })).unwrap();
    s.execute("table.setXCells", json!({ "sheet_id": "surv-1", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0] })).unwrap();
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "surv-1",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 0.0 },
                { "row": 2, "col": 0, "value": 1.0 }, { "row": 3, "col": 0, "value": 1.0 }
            ]
        }),
    )
    .unwrap();
    s.execute("stats.run", json!({ "sheet_id": "km-1", "source_sheet_id": "surv-1", "kind": "kaplan_meier" })).unwrap();
    let rmst_err = s.execute("analysis.updateParams", json!({ "sheet_id": "km-1", "compute_rmst": true })).unwrap_err();
    assert_eq!(rmst_err.code, ErrorCode::BadInput);
    s.execute("analysis.updateParams", json!({ "sheet_id": "km-1", "compute_rmst": true, "rmst_horizon": 3.0 })).unwrap();
    let clear_horizon_err = s.execute("analysis.updateParams", json!({ "sheet_id": "km-1", "rmst_horizon": null })).unwrap_err();
    assert_eq!(clear_horizon_err.code, ErrorCode::BadInput);
    assert!(matches!(
        s.document().result_sheet(&SheetId::new("km-1")).unwrap().analysis.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { compute_rmst: true, rmst_horizon: Some(_), .. })
    ));

    // `parse_parameter_rule` infers `Constant` when `scope` is omitted and rejects mismatched `scope` + `value`.
    s.execute("sheet.createData", json!({ "sheet_id": "xy-fit", "kind": "xy", "cols": 1, "rows": 5 })).unwrap();
    s.execute("table.setXCells", json!({ "sheet_id": "xy-fit", "start_row": 0, "values": [-2.0, -1.0, 0.0, 1.0, 2.0] })).unwrap();
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "xy-fit",
            "edits": [
                { "row": 0, "col": 0, "value": 5.0 }, { "row": 1, "col": 0, "value": 25.0 },
                { "row": 2, "col": 0, "value": 50.0 }, { "row": 3, "col": 0, "value": 75.0 },
                { "row": 4, "col": 0, "value": 95.0 }
            ]
        }),
    )
    .unwrap();
    s.execute(
        "fit.run",
        json!({
            "sheet_id": "fit-1",
            "source_sheet_id": "xy-fit",
            "kind": "4pl",
            "parameter_rules": [{ "name": "Top", "value": 100.0 }]
        }),
    )
    .unwrap();
    if let AnalysisKind::NonlinearRegression(nl) = &s.document().result_sheet(&SheetId::new("fit-1")).unwrap().analysis.kind {
        assert_eq!(nl.parameter_rules[0].scope, ParameterScope::Constant(100.0));
    } else {
        panic!("expected NonlinearRegression");
    }
    let bad_rule = s
        .execute(
            "fit.run",
            json!({
                "sheet_id": "fit-2",
                "source_sheet_id": "xy-fit",
                "kind": "4pl",
                "parameter_rules": [{ "name": "Top", "scope": "local", "value": 100.0 }]
            }),
        )
        .unwrap_err();
    assert_eq!(bad_rule.code, ErrorCode::BadInput);

    // `SimpleLogistic::plot_segments` and `Manova::group_column` accept whole-number floats and clear cleanly to `null`.
    s.execute("sheet.createData", json!({ "sheet_id": "xy-log", "kind": "xy", "cols": 1, "rows": 4 })).unwrap();
    s.execute("table.setXCells", json!({ "sheet_id": "xy-log", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0] })).unwrap();
    s.execute(
        "table.setCells",
        json!({
            "sheet_id": "xy-log",
            "edits": [
                { "row": 0, "col": 0, "value": 0.0 }, { "row": 1, "col": 0, "value": 0.0 },
                { "row": 2, "col": 0, "value": 1.0 }, { "row": 3, "col": 0, "value": 1.0 }
            ]
        }),
    )
    .unwrap();
    s.execute("stats.run", json!({ "sheet_id": "sl-1", "source_sheet_id": "xy-log", "kind": "simple_logistic", "plot_segments": 50.0 })).unwrap();
    s.execute("analysis.updateParams", json!({ "sheet_id": "sl-1", "plot_segments": null })).unwrap();
    if let AnalysisKind::SimpleLogisticRegression(sl) = &s.document().result_sheet(&SheetId::new("sl-1")).unwrap().analysis.kind {
        assert_eq!(sl.plot_segments, None);
    } else {
        panic!("expected SimpleLogistic");
    }
}

#[test]
fn math_transform_shorthand_takes_log_of_y_only_when_nothing_else_is_requested() {
    let y = [1.0, 2.0, 5.0, 9.0, 3.0];
    let logged = y.map(f64::log10);
    let run = |params: Value| -> Vec<f64> {
        let mut sess = session_with("Doses", vec![xy_sheet("doses", "Doses", "Dose (uM)", &[0.01, 0.1, 1.0, 10.0, 100.0], &[("Response", &y)])]);
        let mut params = params;
        params["source_sheet_id"] = json!("doses");
        let out = sess.execute("transform.run", params).expect("transform.run");
        let id = SheetId::new(out.payload["sheet_id"].as_str().expect("sheet_id"));
        let sheet = sess.document().result_sheet(&id).and_then(|r| r.analyzable_data.clone()).expect("analyzable data");
        let TableArchetype::Xy(xy) = &sheet.archetype else { panic!("expected XY output") };
        xy.data_sets[0].cells.iter().map(|row| row[0].active_number().expect("Y value")).collect()
    };
    for (params, expected) in [
        (json!({ "kind": "math", "x_transform": "log10" }), y),
        (json!({ "x_transform": "log10" }), y),
        (json!({ "kind": "math", "x_transform": { "ConcentrationToLogM": { "molar_unit_factor": 1e-6 } } }), y),
        (json!({ "kind": "math", "x_transform": "log10", "y_transform": "log10" }), logged),
        (json!({ "kind": "math" }), logged),
        (json!({ "kind": "math", "x_transform": null }), logged),
        (json!({ "kind": "math", "interchange_xy": true }), [0.01, 0.1, 1.0, 10.0, 100.0]),
    ] {
        assert_eq!(run(params.clone()), expected, "{params}");
    }
}
