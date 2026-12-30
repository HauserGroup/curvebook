#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

//! End-to-end engine workflow tests for one-way MANOVA, competing-risks cumulative incidence
//! (Aalen–Johansen CIF + Gray's test), Scheffé post-hoc comparisons, stratified 2×2×K
//! Cochran–Mantel–Haenszel analysis, and dual-axis Gardner–Altman estimation plots.

use crate::prelude::*;
use curvebook_testkit::assert_approx_eq;

#[test]
fn manova_competing_risks_cmh_scheffe_and_estimation_plot_end_to_end() {
    // 1. MultipleVariables table for MANOVA (3 groups x 3 responses).
    let groups = ["A", "A", "A", "A", "A", "B", "B", "B", "B", "B", "C", "C", "C", "C", "C"];
    let y1 = [5.1, 4.9, 4.7, 5.4, 5.0, 6.4, 6.9, 6.5, 6.2, 6.8, 7.1, 7.6, 7.3, 6.9, 7.4];
    let y2 = [3.5, 3.0, 3.2, 3.9, 3.6, 3.2, 3.1, 2.8, 2.9, 3.0, 3.0, 3.4, 2.9, 3.1, 3.2];
    let y3 = [1.4, 1.4, 1.3, 1.7, 1.5, 4.5, 4.9, 4.6, 4.3, 4.8, 5.9, 6.6, 6.3, 5.1, 6.1];
    let mut mv = MultipleVariablesTable::new(4, 15).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].lock_role(VariableRole::Categorical);
    mv.variables[1].title = String::from("Y1");
    mv.variables[2].title = String::from("Y2");
    mv.variables[3].title = String::from("Y3");
    for r in 0..15 {
        mv.variables[0].cells[r] = Cell::text(groups[r]);
        mv.variables[1].cells[r] = Cell::number(y1[r]);
        mv.variables[2].cells[r] = Cell::number(y2[r]);
        mv.variables[3].cells[r] = Cell::number(y3[r]);
    }
    let ds_manova = DataSheet::new(SheetId::new("mv-manova"), "MANOVA Data", TableArchetype::MultipleVariables(mv)).unwrap();

    // 2. Survival table for Competing Risks (0=censored, 1=primary, 2=competing).
    let mut surv = SurvivalTable::new(2, 8).unwrap();
    surv.cohorts[0].title = String::from("ArmA");
    surv.cohorts[1].title = String::from("ArmB");
    let times = [1., 2., 2., 3., 4., 5., 6., 8.];
    let ca = [1., 1., 2., 0., 1., 2., 1., 0.];
    let cb = [2., 2., 1., 0., 2., 1., 2., 0.];
    for r in 0..8 {
        surv.times[r] = Cell::number(times[r]);
        surv.cohorts[0].cells[r][0] = Cell::number(ca[r]);
        surv.cohorts[1].cells[r][0] = Cell::number(cb[r]);
    }
    let ds_cr = DataSheet::new(SheetId::new("surv-cr"), "Competing Risks", TableArchetype::Survival(surv)).unwrap();

    // 3. Contingency table (K x 4) for Stratified 2x2xK CMH.
    let mut ct = ContingencyTable::new(4, 3).unwrap();
    ct.row_titles = vec!["Center 1".into(), "Center 2".into(), "Center 3".into()];
    let strata_rows = [[10., 15., 20., 40.], [18., 10., 12., 25.], [8., 12., 14., 30.]];
    for (r, vals) in strata_rows.iter().enumerate() {
        for (c, &v) in vals.iter().enumerate() {
            ct.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds_cmh = DataSheet::new(SheetId::new("ct-cmh"), "CMH Strata", TableArchetype::Contingency(ct)).unwrap();

    // 4. Column table for Scheffé ANOVA + Estimation Plot.
    let ds_col = col_sheet(
        "col-groups",
        "Groups",
        &[
            ("G1", &[10.0, 11.0, 12.0, 10.5, 11.5]),
            ("G2", &[12.0, 13.0, 12.5, 13.5]),
            ("G3", &[15.0, 16.0, 14.5, 15.5, 16.5, 15.0]),
            ("G4", &[20.0, 19.0, 21.0, 20.5, 19.5]),
        ],
    );

    let mut pair_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).unwrap();
    pair_col.data_sets[0].title = String::from("Ctrl");
    pair_col.data_sets[1].title = String::from("Drug");
    for (r, (a, b)) in [(10.0, 14.0), (11.0, 15.0), (12.0, 16.0), (10.5, 14.5), (11.5, 15.5)].into_iter().enumerate() {
        pair_col.data_sets[0].cells[r][0] = Cell::number(a);
        pair_col.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds_est = DataSheet::new(SheetId::new("col-est"), "Est Data", TableArchetype::Column(pair_col)).unwrap();

    let mut s = session_with("Advanced Stats", vec![ds_manova, ds_cr, ds_cmh, ds_col, ds_est]);

    // --- MANOVA via stats.run + updateParams + methods report ---
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-manova", "source_sheet_id": "mv-manova", "kind": "manova" }));
    assert_eq!(rs(&s, "res-manova").status, ResultStatus::UpToDate);
    assert!(matches!(rs(&s, "res-manova").analysis.kind, AnalysisKind::Manova(_)));
    assert_approx_eq(scalar_ds(&s, "res-manova", "Wilks' Lambda", None).unwrap(), 0.018_586_984_644, 1e-10, 1e-10, "Wilks");
    assert_approx_eq(scalar_ds(&s, "res-manova", "Pillai's trace", None).unwrap(), 1.184_770_310_520, 1e-10, 1e-10, "Pillai");
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-manova", "response_columns": [1, 3] }));
    assert_eq!(rs(&s, "res-manova").status, ResultStatus::UpToDate);
    let manova_rpt = generate_methods_report(s.document(), &SheetId::new("res-manova"), ReportFormat::Markdown).unwrap();
    assert!(manova_rpt.contains("Pillai") && manova_rpt.contains("Wilks") && manova_rpt.contains("Rencher 2002"));

    // --- Competing Risks via stats.run + updateParams + methods report ---
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-cr", "source_sheet_id": "surv-cr", "kind": "competing_risks" }));
    assert_eq!(rs(&s, "res-cr").status, ResultStatus::UpToDate);
    assert!(matches!(rs(&s, "res-cr").analysis.kind, AnalysisKind::CompetingRisks(_)));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-cr", "gray_rho": 1.0, "log_log_ci": false }));
    assert_eq!(rs(&s, "res-cr").status, ResultStatus::UpToDate);
    let cr_rpt = generate_methods_report(s.document(), &SheetId::new("res-cr"), ReportFormat::Markdown).unwrap();
    assert!(cr_rpt.contains("Aalen-Johansen") && cr_rpt.contains("Gray 1988"));

    // --- CMH via stats.run + updateParams + methods report ---
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-cmh", "source_sheet_id": "ct-cmh", "kind": "cmh" }));
    assert_eq!(rs(&s, "res-cmh").status, ResultStatus::UpToDate);
    assert_approx_eq(scalar_ds(&s, "res-cmh", "Common OR (Mantel-Haenszel)", None).unwrap(), 1.922_234_004_949, 1e-10, 1e-10, "CMH OR");
    assert_approx_eq(scalar_ds(&s, "res-cmh", "CMH chi-square (continuity-corrected)", None).unwrap(), 4.204_763_118_628, 1e-10, 1e-10, "CMH cc");
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-cmh", "continuity_correction": false }));
    assert_eq!(rs(&s, "res-cmh").status, ResultStatus::UpToDate);
    let cmh_rpt = generate_methods_report(s.document(), &SheetId::new("res-cmh"), ReportFormat::Markdown).unwrap();
    assert!(cmh_rpt.contains("Mantel & Haenszel 1959") && cmh_rpt.contains("Tarone 1985"));

    // --- One-Way ANOVA with Scheffé post-hoc ---
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "res-scheffe", "source_sheet_id": "col-groups", "kind": "ordinary_one_way_anova", "multiplicity": "scheffe" }),
    );
    assert!(matches!(
        rs(&s, "res-scheffe").analysis.kind,
        AnalysisKind::OneWayAnova(ref a) if a.multiplicity.method == MultiplicityMethod::Scheffe
    ));
    assert_approx_eq(rs(&s, "res-scheffe").pairwise_comparisons[0].raw_p_or_q, 2.550_570_644_870_986e-2, 1e-10, 1e-10, "Scheffe G1-G2 p");
    let scheffe_rpt = generate_methods_report(s.document(), &SheetId::new("res-scheffe"), ReportFormat::Markdown).unwrap();
    assert!(scheffe_rpt.contains("Scheff") && scheffe_rpt.contains("1953"));

    // Welch/Brown-Forsythe ANOVA + Scheffe reports per-pair Welch t + Scheffe (not Games-Howell) and honors control_column.
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-welch-scheffe",
            "source_sheet_id": "col-groups",
            "kind": "welch_anova",
            "multiplicity": "scheffe",
            "control_column": 0
        }),
    );
    assert_eq!(rs(&s, "res-welch-scheffe").pairwise_comparisons.len(), 3);
    let welch_scheffe_rpt = generate_methods_report(s.document(), &SheetId::new("res-welch-scheffe"), ReportFormat::Markdown).unwrap();
    assert!(
        welch_scheffe_rpt.contains("Welch-Satterthwaite")
            && welch_scheffe_rpt.contains("Scheff")
            && welch_scheffe_rpt.contains("Control column for post-hoc comparisons")
            && !welch_scheffe_rpt.contains("Games-Howell"),
        "unexpected Welch Scheffe methods report:\n{welch_scheffe_rpt}"
    );

    // --- Gardner-Altman Estimation Plot via graph.create + graph.setKind + graph.setSpec + preflight ---
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-est", "data_sheet_id": "col-est", "title": "Estimation" }));
    ok_cmd(&mut s, "graph.setKind", json!({ "sheet_id": "g-est", "option_id": "diag.estimation_plot", "kind": { "Diagnostic": "EstimationPlot" } }));
    assert_eq!(s.document().graph_sheet(&SheetId::new("g-est")).unwrap().spec.kind, GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot));
    ok_cmd(&mut s, "graph.setSpec", json!({ "sheet_id": "g-est", "estimation_paired_lines": true }));
    assert!(s.document().graph_sheet(&SheetId::new("g-est")).unwrap().spec.estimation.paired_lines);
    ok_cmd(&mut s, "graph.preflightCheck", json!({ "sheet_id": "g-est" }));
}

#[test]
fn estimation_and_volcano_set_spec_and_20k_hybrid_svg_pdf_export() {
    let ds_est =
        col_sheet("col-est-spec", "Estimation Spec", &[("Control", &[10.0, 11.2, 12.0, 10.6, 11.8]), ("Treated", &[13.4, 14.5, 15.1, 13.8, 14.9])]);
    let mut s_est = session_with("Estimation Spec", vec![ds_est]);
    ok_cmd(&mut s_est, "graph.create", json!({ "sheet_id": "g-est", "data_sheet_id": "col-est-spec", "title": "Estimation" }));
    ok_cmd(
        &mut s_est,
        "graph.setKind",
        json!({ "sheet_id": "g-est", "option_id": "diag.estimation_plot", "kind": { "Diagnostic": "EstimationPlot" } }),
    );
    ok_cmd(&mut s_est, "graph.setSpec", json!({ "sheet_id": "g-est", "estimation_paired_lines": true }));
    assert!(s_est.document().graph_sheet(&SheetId::new("g-est")).unwrap().spec.estimation.paired_lines);
    assert!(s_est.document().graph_sheet(&SheetId::new("g-est")).unwrap().spec.estimation.paired_lines);
    ok_cmd(
        &mut s_est,
        "graph.setSpec",
        json!({
            "sheet_id": "g-est",
            "estimation": { "effect_size": "HedgesG", "comparison_mode": "PairedRepeated", "show_bootstrap_curve": false, "paired_lines": false }
        }),
    );
    let est_spec = s_est.document().graph_sheet(&SheetId::new("g-est")).unwrap().spec.estimation;
    assert_eq!(est_spec.effect_size, curvebook_doc::EstimationEffectSize::HedgesG);
    assert!(!s_est.document().graph_sheet(&SheetId::new("g-est")).unwrap().spec.estimation.paired_lines);
    assert!(
        s_est.execute("graph.setSpec", json!({ "sheet_id": "g-est", "estimation": { "bootstrap": { "resamples": 0 } } })).is_err(),
        "invalid zero bootstrap resamples must fail validation"
    );
    ok_cmd(&mut s_est, "graph.preflightCheck", json!({ "sheet_id": "g-est" }));

    // --- 20,000-point Volcano GraphSheet: setSpec validation, hybrid RasterImage compile, SVG (< 400 KiB), and PDF export ---
    let mut xy_volc = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 20_000).unwrap();
    xy_volc.x_title = String::from("log2 Fold Change");
    xy_volc.data_sets[0].title = String::from("P Value");
    xy_volc.row_titles = (0..20_000).map(|i| format!("Gene_{i:05}")).collect();
    for i in 0..20_000 {
        let log2fc = (((i % 200) as f64) - 100.0) * 0.03;
        let p = if i < 20 { 1e-6 * ((i + 1) as f64) } else { 0.25 + ((i % 70) as f64) * 0.01 };
        xy_volc.set_x_cell(i, Cell::number(log2fc)).unwrap();
        xy_volc.data_sets[0].cells[i][0] = Cell::number(p);
    }
    let ds_volc = DataSheet::new(SheetId::new("xy-volc-20k"), "Omics Screen", TableArchetype::Xy(xy_volc)).unwrap();
    let mut s_volc = session_with("Volcano 20k", vec![ds_volc]);
    ok_cmd(&mut s_volc, "graph.create", json!({ "sheet_id": "g-volc-20k", "data_sheet_id": "xy-volc-20k", "title": "Omics Volcano" }));
    ok_cmd(&mut s_volc, "graph.setKind", json!({ "sheet_id": "g-volc-20k", "option_id": "diag.volcano", "kind": { "Diagnostic": "Volcano" } }));
    ok_cmd(
        &mut s_volc,
        "graph.setSpec",
        json!({
            "sheet_id": "g-volc-20k",
            "volcano": {
                "p_threshold": 0.05,
                "fc_lower": -1.0,
                "fc_upper": 1.0,
                "label_mode": "TopN",
                "top_n_labels": 10,
                "pinned_labels": ["Gene_00000"],
                "ns_render_mode": "Auto"
            }
        }),
    );
    assert!(
        s_volc.execute("graph.setSpec", json!({ "sheet_id": "g-volc-20k", "volcano": { "p_threshold": 1.5 } })).is_err(),
        "out-of-range volcano p_threshold must fail validation"
    );

    let gs_volc = s_volc.document().graph_sheet(&SheetId::new("g-volc-20k")).unwrap();
    let scene = curvebook_chart::compile_graph(gs_volc, s_volc.document()).expect("compile 20k volcano");
    assert!(
        scene.primitives.iter().any(|p| matches!(p, curvebook_chart::ScenePrimitive::RasterImage(_))),
        "20k volcano in Auto mode must use RasterImage for NS cloud"
    );
    let svg = curvebook_svg::render_svg(&scene, &curvebook_svg::SvgExportOptions::default()).expect("render 20k SVG");
    assert!(svg.len() < 400 * 1024, "20k volcano SVG size {} bytes exceeded 400 KiB budget", svg.len());
    assert!(svg.contains("<image") && svg.contains("Gene_00000"), "SVG must contain NS raster image and crisp vector hit labels");
    let pdf = curvebook_pdf::render_pdf(&scene, &curvebook_pdf::PdfExportOptions::default()).expect("render 20k PDF");
    assert!(pdf.starts_with(b"%PDF-"), "PDF export must produce a valid PDF document");
}

#[test]
fn one_sample_multiplicity_defaults_and_methods_report() {
    use curvebook_doc::MultiplicityMethod;

    let ds_col = col_sheet(
        "col-os",
        "Assay",
        &[("A", &[12.4, 13.1, 11.8, 12.9, 13.5, 12.2]), ("B", &[10.8, 11.4, 10.2, 11.1, 10.6, 11.0]), ("C", &[10.1, 9.8, 10.4, 10.2, 9.9, 10.3])],
    );
    let mut s = session_with("One-Sample Multiplicity", vec![ds_col]);

    ok_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "r-os-multi", "source_sheet_id": "col-os", "kind": "one_sample_t", "hypothetical": 10.0, "selected_data_sets": [0, 1, 2] }),
    );
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r-os-multi")).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(tg) if tg.multiplicity.method == MultiplicityMethod::HolmBonferroni
    ));
    let rpt_os_multi = generate_methods_report(s.document(), &SheetId::new("r-os-multi"), ReportFormat::Markdown).unwrap();
    assert!(rpt_os_multi.contains("Holm") && rpt_os_multi.contains('3'), "multi-col methods report:\n{rpt_os_multi}");

    ok_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "r-os-single", "source_sheet_id": "col-os", "kind": "one_sample_t", "hypothetical": 10.0, "selected_data_sets": [0] }),
    );
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r-os-single")).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(tg) if tg.multiplicity.method == MultiplicityMethod::None
    ));
    let rpt_os_single = generate_methods_report(s.document(), &SheetId::new("r-os-single"), ReportFormat::Markdown).unwrap();
    assert!(!rpt_os_single.contains("Holm") && !rpt_os_single.contains("family size"), "single-col must omit multiplicity:\n{rpt_os_single}");

    ok_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "r-os-bonf", "source_sheet_id": "col-os", "kind": "one_sample_t", "hypothetical": 10.0, "selected_data_sets": [0, 1, 2], "multiplicity": "bonferroni" }),
    );
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r-os-bonf")).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(tg) if tg.multiplicity.method == MultiplicityMethod::Bonferroni
    ));
}

#[test]
fn per_subject_auc_to_downstream_welch_t_oracle_workflow() {
    use curvebook_doc::{AucReplicateMode, SubcolumnMode, XyTable};

    let times = [0.0, 1.0, 2.0, 4.0, 8.0, 12.0];
    let ctrl = [[0.0, 0.0, 0.0, 0.0], [4.2, 3.8, 4.6, 3.9], [7.5, 6.9, 8.1, 7.2], [6.1, 5.5, 6.8, 5.9], [3.0, 2.6, 3.5, 2.8], [1.1, 0.9, 1.4, 1.0]];
    let drug =
        [[0.0, 0.0, 0.0, 0.0], [6.4, 5.9, 7.0, 6.2], [11.2, 10.4, 12.1, 10.8], [9.8, 8.9, 10.5, 9.2], [5.4, 4.8, 6.1, 5.1], [2.2, 1.9, 2.7, 2.0]];
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(4), 2, times.len()).unwrap();
    xy.data_sets[0].title = String::from("Control");
    xy.data_sets[1].title = String::from("Drug");
    for (r, &t) in times.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(t)).unwrap();
        xy.data_sets[0].cells[r] = ctrl[r].iter().map(|&v| Cell::number(v)).collect();
        xy.data_sets[1].cells[r] = drug[r].iter().map(|&v| Cell::number(v)).collect();
    }
    let ds_xy = DataSheet::new(SheetId::new("xy-pk"), "PK Curves", TableArchetype::Xy(xy)).unwrap();
    let mut s = session_with("Per-Subject AUC", vec![ds_xy]);

    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "r-auc-ps", "source_sheet_id": "xy-pk", "kind": "auc", "replicate_mode": "per_subject" }));
    let r_auc = s.document().result_sheet(&SheetId::new("r-auc-ps")).unwrap();
    assert!(matches!(
        &r_auc.analysis.kind,
        AnalysisKind::AreaUnderCurve(a) if a.effective_replicate_mode() == AucReplicateMode::PerSubject
    ));
    assert!(r_auc.analyzable_data.is_some());
    let rpt_auc = generate_methods_report(s.document(), &SheetId::new("r-auc-ps"), ReportFormat::Markdown).unwrap();
    assert!(rpt_auc.contains("Matthews et al., 1990") && rpt_auc.contains("Per-subject"), "per-subject AUC report:\n{rpt_auc}");

    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "r-auc-welch", "source_sheet_id": "r-auc-ps", "kind": "welch_t" }));
    let r_welch = s.document().result_sheet(&SheetId::new("r-auc-welch")).unwrap();
    assert_approx_eq(r_welch.lookup_scalar("t", None).unwrap(), -7.4130613057240415, 1e-10, 1e-10, "downstream Welch t");
    let df_tab = r_welch.tabs.iter().find(|t| t.id == "two-group").expect("two-group tab");
    let df_row = df_tab.row_labels.iter().position(|l| l == "df").expect("df row");
    let curvebook_doc::ResultCell::Number { value: df_val, .. } = df_tab.rows[df_row][0] else { panic!("expected numeric df") };
    assert_approx_eq(df_val, 5.437934705517061, 1e-10, 1e-10, "downstream Welch df");
    assert_approx_eq(r_welch.lookup_scalar("PValue", None).unwrap(), 0.0004857613598279648, 1e-11, 1e-10, "downstream Welch P");

    assert!(
        s.execute(
            "analysis.run",
            json!({ "source_sheet_id": "xy-pk", "kind": "auc", "replicate_mode": "per_subject", "independent_time_points": true })
        )
        .is_err()
    );
}

#[test]
fn two_way_anova_opt_in_single_family_holm_workflow() {
    use curvebook_doc::{FactorialComparisonFamilyMode, GroupedTable, MultiplicityMethod, SubcolumnMode};

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 3, 2).unwrap();
    grp.row_titles = vec!["Low".into(), "High".into()];
    for (c, (ds, title)) in grp.data_sets.iter_mut().zip(["Vehicle", "DrugA", "DrugB"]).enumerate() {
        ds.title = title.into();
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s_idx, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 4.0 + (c as f64) * 3.0 + ((s_idx as f64) - 1.5) * 0.5);
            }
        }
    }
    let ds_grp = DataSheet::new(SheetId::new("grp-2w"), "Factorial", TableArchetype::Grouped(grp)).unwrap();
    let mut s = session_with("Two-Way Opt-In Holm", vec![ds_grp]);

    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "r-fac-optin", "source_sheet_id": "grp-2w", "kind": "two_way_anova" }));
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r-fac-optin")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(f) if f.multiplicity.method == MultiplicityMethod::None
    ));

    ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "r-fac-holm", "source_sheet_id": "grp-2w", "kind": "two_way_anova", "all_pairs_factor": 1 }));
    let r_fac_holm = s.document().result_sheet(&SheetId::new("r-fac-holm")).unwrap();
    assert!(matches!(
        &r_fac_holm.analysis.kind,
        AnalysisKind::FactorialAnova(f)
            if f.multiplicity.method == MultiplicityMethod::HolmBonferroni
                && f.comparison_family_mode == FactorialComparisonFamilyMode::TwoFactorFamilies
                && f.all_pairs_factor == Some(1)
                && f.control_factor.is_none()
    ));
    assert_eq!(r_fac_holm.pairwise_comparisons.len(), 6);

    ok_cmd(
        &mut s,
        "analysis.run",
        json!({ "sheet_id": "r-fac-tukey", "source_sheet_id": "grp-2w", "kind": "two_way_anova", "all_pairs_factor": 1, "multiplicity": "tukey_hsd" }),
    );
    assert!(matches!(
        &s.document().result_sheet(&SheetId::new("r-fac-tukey")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(f) if f.multiplicity.method == MultiplicityMethod::TukeyHsd && f.all_pairs_factor == Some(1)
    ));
}

#[test]
fn one_sample_multiplicity_alpha_override_and_confidence_conflict() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, MultiplicityMethod};

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    for (c, vals) in [[12.0, 13.0, 11.5, 12.5], [10.8, 11.2, 10.4, 11.0], [10.0, 9.8, 10.2, 10.1]].into_iter().enumerate() {
        col.data_sets[c].title = format!("Col{c}");
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("col-os-alpha"), "Assay", TableArchetype::Column(col)).unwrap();
    let mut s = session_with("One-Sample Alpha", vec![ds]);

    // Explicit `alpha: 0.01` with Holm adjusts both `multiplicity.threshold` and `confidence_level` to 99%.
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "r-os-alpha",
            "source_sheet_id": "col-os-alpha",
            "kind": "one_sample_t",
            "selected_data_sets": [0, 1, 2],
            "multiplicity": "holm_bonferroni",
            "alpha": 0.01
        }),
    );
    let r_alpha = s.document().result_sheet(&SheetId::new("r-os-alpha")).unwrap();
    assert!((r_alpha.analysis.confidence_level.alpha() - 0.01).abs() < 1e-9);
    assert!(matches!(
        &r_alpha.analysis.kind,
        AnalysisKind::TwoGroupComparison(tg)
            if tg.multiplicity.method == MultiplicityMethod::HolmBonferroni && (tg.multiplicity.threshold - 0.01).abs() < 1e-9
    ));

    // Default multi-column Holm + `alpha: 0.01` (without explicit `multiplicity`) also synchronizes both.
    ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "r-os-alpha-default",
            "source_sheet_id": "col-os-alpha",
            "kind": "one_sample_t",
            "selected_data_sets": [0, 1, 2],
            "alpha": 0.01
        }),
    );
    let r_def = s.document().result_sheet(&SheetId::new("r-os-alpha-default")).unwrap();
    assert!((r_def.analysis.confidence_level.alpha() - 0.01).abs() < 1e-9);
    assert!(matches!(
        &r_def.analysis.kind,
        AnalysisKind::TwoGroupComparison(tg)
            if tg.multiplicity.method == MultiplicityMethod::HolmBonferroni && (tg.multiplicity.threshold - 0.01).abs() < 1e-9
    ));

    // Conflicting `alpha: 0.01` and `confidence_percent: 95.0` under FWER Holm must be rejected.
    let err = s
        .execute(
            "analysis.run",
            json!({
                "source_sheet_id": "col-os-alpha",
                "kind": "one_sample_t",
                "selected_data_sets": [0, 1, 2],
                "multiplicity": "holm_bonferroni",
                "alpha": 0.01,
                "confidence_percent": 95.0
            }),
        )
        .expect_err("conflicting alpha and confidence_percent on one-sample Holm must fail");
    assert!(err.to_string().contains("alpha") && err.to_string().contains("confidence_percent"), "unexpected error: {err}");
}

#[test]
fn factorial_anova_methods_report_matches_executed_family_target() {
    use curvebook_doc::{FactorialAnovaSpec, FactorialComparisonFamilyMode, GroupedTable, MultiplicityMethod, MultiplicitySpec, SubcolumnMode};

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 2).unwrap();
    grp.row_titles = vec!["Low".into(), "High".into()];
    for (c, (ds, title)) in grp.data_sets.iter_mut().zip(["Vehicle", "DrugA", "DrugB"]).enumerate() {
        ds.title = title.into();
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s_idx, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(8.0 + (r as f64) * 3.0 + (c as f64) * 2.0 + (s_idx as f64) * 0.4);
            }
        }
    }
    let ds = DataSheet::new(SheetId::new("grp-mr"), "Factorial", TableArchetype::Grouped(grp)).unwrap();
    let mut s = session_with("Factorial Methods Report", vec![ds]);

    let run_and_report = |sess: &mut Session, sid: &str, fac: FactorialAnovaSpec| -> String {
        ok_cmd(sess, "analysis.run", json!({ "sheet_id": sid, "source_sheet_id": "grp-mr", "kind": AnalysisKind::FactorialAnova(fac) }));
        generate_methods_report(sess.document(), &SheetId::new(sid), ReportFormat::PlainText).unwrap()
    };

    // 1. TwoFactorFamilies + single targeted factor -> describes ONE single-factor family, NOT per-factor all-factor families.
    let mut single_holm = FactorialAnovaSpec::default();
    single_holm.enable_simple_effects_holm(1);
    let txt_single = run_and_report(&mut s, "r-mr-single", single_holm);
    assert!(txt_single.contains("pooled simple-effect comparisons for the targeted factor into a single family"), "got: {txt_single}");
    assert!(txt_single.contains("Simple-effect comparisons targeted the column factor (factor 2)."), "got: {txt_single}");
    assert!(!txt_single.contains("one family per varying factor") && !txt_single.contains("marginal families"), "got: {txt_single}");

    // 2. TwoFactorFamilies all-pairs with legacy leftover `control_factor: Some(1)` and `all_pairs_factor: None` -> both factors, no single-factor claim.
    let legacy_both = FactorialAnovaSpec {
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
        comparison_family_mode: FactorialComparisonFamilyMode::TwoFactorFamilies,
        control_factor: Some(1),
        all_pairs_factor: None,
        ..FactorialAnovaSpec::default()
    };
    let txt_legacy = run_and_report(&mut s, "r-mr-legacy", legacy_both);
    assert!(txt_legacy.contains("one family per varying factor") && !txt_legacy.contains("marginal families"), "got: {txt_legacy}");
    assert!(!txt_legacy.contains("targeted the column factor") && !txt_legacy.contains("targeted the row factor"), "got: {txt_legacy}");

    // 3. SingleGrandFamily, CellsDifferingByOneFactor, and PreselectedPairs never claim a factor was targeted.
    for (sid, mode, preselected) in [
        ("r-mr-grand", FactorialComparisonFamilyMode::SingleGrandFamily, Vec::new()),
        ("r-mr-one-diff", FactorialComparisonFamilyMode::CellsDifferingByOneFactor, Vec::new()),
        ("r-mr-presel", FactorialComparisonFamilyMode::PreselectedPairs, vec![(0, 1), (3, 4)]),
    ] {
        let spec = FactorialAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmBonferroni, ..MultiplicitySpec::default() },
            comparison_family_mode: mode,
            control_factor: Some(1),
            all_pairs_factor: Some(1),
            preselected_pairs: preselected,
            ..FactorialAnovaSpec::default()
        };
        let txt = run_and_report(&mut s, sid, spec);
        assert!(
            !txt.contains("Simple-effect comparisons targeted") && !txt.contains("All-pairwise marginal-mean comparisons targeted"),
            "{sid} must not claim a factor was targeted, got: {txt}"
        );
    }
}
