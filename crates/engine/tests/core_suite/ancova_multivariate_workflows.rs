//! End-to-end engine workflows for general ANCOVA, Holm-Bonferroni & Duncan multiplicity,
//! Lineweaver-Burk double-reciprocal transforms, CurveCalculus, Kendall's tau-b,
//! standalone Dendrograms, and PCA Biplots.

use curvebook_doc::{AnalysisKind, Cell, ChecklistStatus, DiagnosticPlotKind, GraphKind, MultiplicityMethod, SheetId, VariableRole};
use curvebook_testkit::oracle::CaseFile;
use serde_json::json;

use super::common::{col_sheet, mv_sheet, session_with, xy_sheet};

#[test]
fn ancova_mv_xy_multiplicity_and_methods_report_e2e() -> Result<(), Box<dyn std::error::Error>> {
    let oracles = CaseFile::from_json_str(
        "crates/engine/tests/oracles/ancova_multivariate_legacy_r452.json",
        include_str!("../oracles/ancova_multivariate_legacy_r452.json"),
    )?;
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
