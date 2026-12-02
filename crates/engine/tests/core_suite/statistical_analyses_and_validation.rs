#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End-to-end statistical analysis execution, parameter validation, Levene/Brown-Forsythe, Cox, power, and Bland-Altman tests.

mod levene_brown_forsythe {
    use crate::common::{col_sheet, ok_cmd, rs, scalar_ds, session_with};
    use curvebook_doc::{
        AnalysisKind, DataSheet, ErrorCode, GroupedTable, LeveneCenter, LeveneTestSpec, ResultCell, ResultStatus, SheetId, SubcolumnMode,
        TableArchetype,
    };
    use curvebook_engine::Session;
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
    use curvebook_testkit::assert_approx_eq;
    use serde_json::json;

    const HET: [&[f64]; 4] = [
        &[10.2, 10.8, 9.9, 11.1, 10.5, 10.3],
        &[12.1, 14.8, 11.2, 15.6, 13.4, 16.2, 12.9, 14.1],
        &[18.5, 22.0, 16.4, 24.1, 19.8],
        &[25.0, 25.4, 24.8, 25.7, 25.1, 25.5, 24.9],
    ];

    const TWO: [&[f64]; 2] = [&[23.1, 25.4, 21.8, 24.0, 26.2, 22.7], &[18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6]];

    fn groups_sheet(id: &str, groups: &[&[f64]]) -> DataSheet {
        let names: Vec<String> = (1..=groups.len()).map(|i| format!("Group {i}")).collect();
        let cols: Vec<(&str, &[f64])> = names.iter().map(String::as_str).zip(groups.iter().copied()).collect();
        col_sheet(id, "Variance groups", &cols)
    }

    fn summary_text(s: &Session, id: &str, label: &str) -> String {
        let tab = rs(s, id).tabs.iter().find(|t| t.id == "levene-summary").unwrap();
        let idx = tab.row_labels.iter().position(|l| l == label).unwrap();
        match tab.rows[idx].first() {
            Some(ResultCell::Text(t)) => t.clone(),
            other => panic!("row `{label}` not text: {other:?}"),
        }
    }

    #[test]
    fn d1_brown_forsythe_and_levene_match_scipy_and_r_through_session_execute() {
        let mut s = session_with("R19.2 Levene", vec![groups_sheet("het", &HET)]);
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-lev", "source_sheet_id": "het", "kind": "levene" }));
        assert_eq!(
            (rs(&s, "res-lev").status.clone(), &rs(&s, "res-lev").analysis.kind),
            (ResultStatus::UpToDate, &AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Median }))
        );
        for (k, exp, atol, rtol) in [
            ("F", 6.458_547_396_160_991, 1e-10, 1e-10),
            ("DFn", 3.0, 1e-12, 0.0),
            ("DFd", 22.0, 1e-12, 0.0),
            ("P value", 2.657_922_147_045_504e-3, 1e-10, 1e-10),
            ("Total N", 26.0, 1e-12, 0.0),
        ] {
            assert_approx_eq(scalar_ds(&s, "res-lev", k, None).unwrap(), exp, atol, rtol, k);
        }
        assert_eq!(summary_text(&s, "res-lev", "Method"), LeveneCenter::Median.method_label());
        for (g, (n, med, mad)) in [
            (6.0, 10.40, 0.333_333_333_333_333_3),
            (8.0, 13.75, 1.3875),
            (5.0, 19.80, 2.240_000_000_000_000_7),
            (7.0, 25.10, 0.271_428_571_428_571_2),
        ]
        .into_iter()
        .enumerate()
        {
            assert_approx_eq(scalar_ds(&s, "res-lev", "N", Some(g)).unwrap(), n, 1e-12, 0.0, "n");
            assert_approx_eq(scalar_ds(&s, "res-lev", "Center", Some(g)).unwrap(), med, 1e-12, 0.0, "median");
            assert_approx_eq(scalar_ds(&s, "res-lev", "Mean abs deviation", Some(g)).unwrap(), mad, 1e-12, 0.0, "mad_median");
        }

        ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-lev", "center": "mean" }));
        assert_eq!(
            (rs(&s, "res-lev").status.clone(), &rs(&s, "res-lev").analysis.kind),
            (ResultStatus::UpToDate, &AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Mean }))
        );
        assert_approx_eq(scalar_ds(&s, "res-lev", "F", None).unwrap(), 7.895_495_746_240_47, 1e-10, 1e-10, "Levene mean F");
        assert_approx_eq(scalar_ds(&s, "res-lev", "P value", None).unwrap(), 9.328_792_479_575_741e-4, 1e-10, 1e-10, "Levene mean P");
        assert_eq!(summary_text(&s, "res-lev", "Method"), LeveneCenter::Mean.method_label());
        for (g, (mean, mad)) in
            [(10.466_666_666_666_67, 0.333_333_333_333_333_3), (13.7875, 1.3875), (20.16, 2.312_000_000_000_000_3), (25.2, 0.285_714_285_714_285_2)]
                .into_iter()
                .enumerate()
        {
            assert_approx_eq(scalar_ds(&s, "res-lev", "Center", Some(g)).unwrap(), mean, 1e-12, 0.0, "mean");
            assert_approx_eq(scalar_ds(&s, "res-lev", "Mean abs deviation", Some(g)).unwrap(), mad, 1e-12, 0.0, "mad_mean");
        }
        assert!(generate_methods_report(s.document(), &SheetId::new("res-lev"), ReportFormat::Markdown).unwrap().contains("Levene's test"));
    }

    #[test]
    fn d1_two_group_brown_forsythe_and_mean_shorthand_via_analysis_run() {
        let mut s = session_with("R19.2 Two", vec![groups_sheet("two", &TWO), groups_sheet("het", &HET)]);
        ok_cmd(&mut s, "analysis.run", json!({ "sheet_id": "res-two", "source_sheet_id": "two", "kind": "brown_forsythe_variance" }));
        assert_approx_eq(scalar_ds(&s, "res-two", "F", None).unwrap(), 0.676_290_810_583_538_6, 1e-10, 1e-10, "two-group BF F");
        assert_approx_eq(scalar_ds(&s, "res-two", "P value", None).unwrap(), 0.428_333_491_728_102_9, 1e-10, 1e-10, "two-group BF P");
        assert_approx_eq(scalar_ds(&s, "res-two", "DFd", None).unwrap(), 11.0, 1e-12, 0.0, "two-group DFd");
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-m", "source_sheet_id": "het", "kind": "levene_mean" }));
        assert_approx_eq(scalar_ds(&s, "res-m", "F", None).unwrap(), 7.895_495_746_240_47, 1e-10, 1e-10, "levene_mean F");
    }

    #[test]
    fn selected_columns_live_edit_and_text_cells() {
        let mut s = session_with("R19.2 Sel", vec![groups_sheet("het", &HET), groups_sheet("pair", &[HET[1], HET[3]])]);
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-sel", "source_sheet_id": "het", "kind": "levene", "selected_data_sets": [1, 3] }));
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-ref", "source_sheet_id": "pair", "kind": "levene" }));
        let f_sel = scalar_ds(&s, "res-sel", "F", None).unwrap();
        assert_approx_eq(f_sel, scalar_ds(&s, "res-ref", "F", None).unwrap(), 1e-12, 1e-12, "selected vs pair");
        assert_approx_eq(scalar_ds(&s, "res-sel", "Groups", None).unwrap(), 2.0, 1e-12, 0.0, "group count");

        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "het", "row": 0, "col": 1, "subcol": 0, "value": 30.0 }));
        assert!(rs(&s, "res-sel").status == ResultStatus::UpToDate && (scalar_ds(&s, "res-sel", "F", None).unwrap() - f_sel).abs() > 1e-6);

        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "het", "row": 0, "col": 3, "subcol": 0, "value": "n/a" }));
        assert_eq!(rs(&s, "res-sel").status, ResultStatus::UpToDate);
        assert_approx_eq(scalar_ds(&s, "res-sel", "N", Some(3)).unwrap(), 6.0, 1e-12, 0.0, "text cell dropped");
        assert!(rs(&s, "res-sel").checklist.iter().any(|c| c.assumption == "Numeric input validation"));
    }

    #[test]
    fn edge_cases_return_typed_errors_without_panicking() {
        let mut s = session_with(
            "R19.2 Edge",
            vec![
                groups_sheet("const", &[&[5.0, 5.0, 5.0], &[7.0, 7.0, 7.0, 7.0]]),
                groups_sheet("pairs", &[&[1.0, 3.0], &[2.0, 8.0], &[4.0, 4.5]]),
                groups_sheet("single", &[&[1.0, 2.0, 3.0], &[4.0]]),
                groups_sheet("onecol", &[&[1.0, 2.0, 3.0]]),
                DataSheet::new("grp", "Grouped", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap())).unwrap(),
                groups_sheet("het", &HET),
            ],
        );
        let run = |s: &mut Session, src: &str, extra: serde_json::Value| {
            let mut params = json!({ "source_sheet_id": src, "kind": "levene" });
            if let (Some(p), Some(e)) = (params.as_object_mut(), extra.as_object()) {
                p.extend(e.clone());
            }
            s.execute("stats.run", params).unwrap_err()
        };
        for (src, extra, needle) in [
            ("const", json!({}), "Levene test absolute deviations"),
            ("pairs", json!({}), "sample variance is zero"),
            ("single", json!({}), "Levene group: requires at least 2"),
            ("onecol", json!({}), "Levene test: requires at least 2"),
            ("het", json!({ "selected_data_sets": [2] }), "Levene test: requires at least 2"),
        ] {
            let msg = run(&mut s, src, extra).message().to_owned();
            assert!(msg.contains(needle), "expected `{needle}` in `{msg}`");
        }
        let _ = (run(&mut s, "het", json!({ "selected_data_sets": [0, 9] })), run(&mut s, "grp", json!({})));
        assert_eq!(run(&mut s, "het", json!({ "center": "mode" })).code, ErrorCode::BadInput);
        assert_eq!(run(&mut s, "het", json!({ "threshold": 0.01 })).code, ErrorCode::BadInput);
        assert!(s.document().result_sheets.is_empty());
    }
}

mod bland_altman_overflow_guard {
    use crate::common::{col_sheet_hint, ok_cmd as ok, rs};
    use curvebook_doc::{ColumnDesignHint, ProjectDocument, ResultStatus, SheetId};
    use curvebook_engine::Session;
    use serde_json::json;

    #[test]
    fn r1_x2_09_overflowing_bland_altman_fails_cleanly_and_never_blocks_save() {
        let pair = |title: &str, a: &[f64], b: &[f64]| {
            let mut doc = ProjectDocument::new(title).unwrap();
            doc.add_data_sheet(col_sheet_hint("col-ba", title, ColumnDesignHint::PairedRepeatedMeasures, &[("Method A", a), ("Method B", b)]))
                .unwrap();
            Session::from_document(doc)
        };

        // Case 0: 1e300 stays finite after SD scaling and saves cleanly.
        let mut s0 = pair("Scaled Extreme", &[1e300, 1.1e300, 1.2e300], &[-1e300, 1e300, 1.5e300]);
        assert!(s0.execute("analysis.add", json!({ "sheet_id": "res-ba", "source_sheet_id": "col-ba", "kind": "stats.bland_altman" })).is_ok());
        assert_eq!(rs(&s0, "res-ba").status, ResultStatus::UpToDate);
        assert!(curvebook_format::save_project_bytes(s0.document()).is_ok());

        // Case 1: Direct add on overflowing 1e308 rejects cleanly without poisoning save.
        let (ovf_a, ovf_b) = ([1e308, 1.1e308, 1.2e308], [-1e308, 1e308, 1.5e308]);
        let mut s1 = pair("Overflow Add", &ovf_a, &ovf_b);
        assert!(s1.execute("analysis.add", json!({ "sheet_id": "res-ba", "source_sheet_id": "col-ba", "kind": "stats.bland_altman" })).is_err());
        assert!(s1.document().result_sheet(&SheetId::new("res-ba")).is_none() && curvebook_format::save_project_bytes(s1.document()).is_ok());
        ok(&mut s1, "project.save", json!({}));

        // Case 2: Downstream cell edits causing overflow mark Failed, clear outputs, and allow save.
        let mut s2 = pair("Overflow Downstream", &[10.0, 20.0, 30.0], &[11.5, 21.5, 31.5]);
        ok(&mut s2, "analysis.add", json!({ "sheet_id": "res-ba", "source_sheet_id": "col-ba", "kind": "stats.bland_altman" }));
        assert_eq!(rs(&s2, "res-ba").status, ResultStatus::UpToDate);
        for (r, (&a, &b)) in ovf_a.iter().zip(ovf_b.iter()).enumerate() {
            ok(&mut s2, "table.setCell", json!({ "sheet_id": "col-ba", "row": r, "col": 0, "value": a }));
            ok(&mut s2, "table.setCell", json!({ "sheet_id": "col-ba", "row": r, "col": 1, "value": b }));
        }
        let res = rs(&s2, "res-ba");
        assert!(
            matches!(res.status, ResultStatus::Failed { .. })
                && res.fitted_curves.is_empty()
                && res.scalars.is_empty()
                && res.tabs.is_empty()
                && res.pairwise_comparisons.is_empty()
                && res.analyzable_data.is_none()
        );
        assert!(curvebook_format::save_project_bytes(s2.document()).is_ok());
        ok(&mut s2, "project.save", json!({}));
    }
}

mod categorical_and_cluster_workflows {

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ClusterDistance, ClusterLinkage, ColumnDesignHint, ContingencyMethod, ContingencySpec, DataSheet,
        KappaWeighting, MultiplicityMethod, MultiplicitySpec, MultivariateSpec, PartsOfWholeTable, ProjectDocument, ResultStatus, ResultTabKind,
        SheetId, TableArchetype, TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec, VariableRole,
    };
    use curvebook_engine::Session;
    use curvebook_engine::dag::recalculate_project_with_report;
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};

    use crate::common::{col_sheet_hint, contingency_sheet, grouped_rep_sheet, mv_sheet, ok_cmd as exec_ok, rs, session_with};
    use serde_json::json;

    fn scalar_val(session: &Session, res_id: &str, name: &str) -> f64 {
        rs(session, res_id).lookup_scalar(name, None).unwrap_or_else(|| panic!("missing scalar `{name}` on `{res_id}`"))
    }

    fn assert_reports_contain(doc: &ProjectDocument, checks: &[(&str, &[&str])]) {
        for (res_id, expected_substrs) in checks {
            let md = generate_methods_report(doc, &SheetId::new(*res_id), ReportFormat::Markdown).expect("report");
            for needle in *expected_substrs {
                assert!(md.contains(needle), "expected `{needle}` in `{res_id}` report:\n{md}");
            }
            let lower = md.to_ascii_lowercase();
            for forbidden in [
                "recommend switching",
                "switch to",
                "consider switching",
                "use welch",
                "use mann-whitney",
                "apply log transform",
                "transform the data",
            ] {
                assert!(!lower.contains(forbidden), "QOL-7 violation `{forbidden}` in report:\n{md}");
            }
        }
    }

    #[test]
    fn analysis_wave20_21_categorical_agreement_binomial_and_reports() {
        let make_pow = |id: &str, title: &str, labels: &[&str], vals: &[f64]| {
            let mut pow = PartsOfWholeTable::new(1, vals.len()).unwrap();
            pow.slice_labels = labels.iter().map(|s| (*s).to_owned()).collect();
            for (r, &v) in vals.iter().enumerate() {
                pow.data_sets[0].cells[r][0] = Cell::number(v);
            }
            DataSheet::new(id, title, TableArchetype::PartsOfWhole(pow)).unwrap()
        };
        let mut session = session_with(
            "Wave 20-21 Categorical & Agreement",
            vec![
                make_pow("pow-bin", "Binomial Counts", &["Responder", "Non-responder"], &[18.0, 2.0]),
                make_pow("pow-gof", "Mendelian 1:2:1", &["AA", "AB", "BB"], &[25.0, 50.0, 25.0]),
                contingency_sheet(
                    "ct-ck",
                    "Raters Pair",
                    &["Mild", "Mod", "Sev"],
                    &["A", "B", "C"],
                    &[&[10.0, 2.0, 0.0], &[1.0, 12.0, 2.0], &[0.0, 1.0, 9.0]],
                ),
                contingency_sheet(
                    "ct-fk",
                    "Multi-Rater",
                    &[],
                    &["A", "B", "C"],
                    &[&[3.0, 0.0, 0.0], &[0.0, 3.0, 0.0], &[2.0, 1.0, 0.0], &[0.0, 0.0, 3.0], &[1.0, 1.0, 1.0]],
                ),
            ],
        );

        exec_ok(
            &mut session,
            "analysis.run",
            json!({ "sheet_id": "res-binom", "source_sheet_id": "pow-bin", "kind": "exact_binomial", "null_proportion": 0.5 }),
        );
        assert!(
            (scalar_val(&session, "res-binom", "proportion") - 0.9).abs() < 1e-12
                && (scalar_val(&session, "res-binom", "null_proportion") - 0.5).abs() < 1e-12
        );
        exec_ok(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-binom", "null_proportion": 0.8 }));
        assert!((scalar_val(&session, "res-binom", "null_proportion") - 0.8).abs() < 1e-12);

        exec_ok(
            &mut session,
            "analysis.run",
            json!({ "sheet_id": "res-gof", "source_sheet_id": "pow-gof", "kind": "contingency", "method": "pearson", "expected_proportions": [1.0, 2.0, 1.0] }),
        );
        assert!(scalar_val(&session, "res-gof", "Goodness-of-fit chi-square") < 1e-9);

        exec_ok(
            &mut session,
            "analysis.run",
            json!({ "sheet_id": "res-ck", "source_sheet_id": "ct-ck", "kind": "cohen_kappa", "weighting": "linear" }),
        );
        let k_lin = scalar_val(&session, "res-ck", "kappa");
        exec_ok(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-ck", "weighting": "quadratic" }));
        let k_quad = scalar_val(&session, "res-ck", "kappa");
        assert!(
            k_quad > k_lin
                && k_quad < 1.0
                && matches!(
                    rs(&session, "res-ck").analysis.kind,
                    AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::CohenKappa { weighting: KappaWeighting::Quadratic }, .. })
                )
        );

        exec_ok(&mut session, "analysis.run", json!({ "sheet_id": "res-fk", "source_sheet_id": "ct-fk", "kind": "fleiss_kappa" }));
        assert!(scalar_val(&session, "res-fk", "kappa").is_finite());

        assert_reports_contain(
            session.document(),
            &[
                ("res-binom", &["null proportion p0 = 0.8", "Clopper-Pearson", "Wilson score", "Agresti-Coull"]),
                ("res-gof", &["custom ratios (1, 2, 1"]),
                ("res-ck", &["Cohen's kappa", "quadratic Fleiss-Cohen"]),
                ("res-fk", &["Fleiss' chance-corrected kappa"]),
            ],
        );
    }

    #[test]
    fn analysis_wave20_21_paired_sample_cluster_factorial_and_reports() {
        let col_pair = col_sheet_hint(
            "col-pair",
            "Paired Outcome",
            ColumnDesignHint::PairedRepeatedMeasures,
            &[("Post", &[12.0, 15.0, 14.0, 18.0, 11.0, 20.0]), ("Pre", &[10.0, 11.0, 11.0, 12.0, 11.0, 14.0])],
        );
        let pts = [(0.0, 0.2), (0.2, 0.1), (0.1, 0.3), (0.3, 0.0), (8.0, 8.2), (8.2, 8.1), (8.1, 8.4), (7.9, 8.0)];
        let mv_clust = mv_sheet(
            "mv-clust",
            "Cluster MV",
            &[],
            &[
                ("Group", Some(VariableRole::Categorical), &(0..8).map(|r| Cell::text(if r < 4 { "Lo" } else { "Hi" })).collect::<Vec<_>>()),
                ("F1", Some(VariableRole::Continuous), &pts.iter().map(|p| Cell::number(p.0)).collect::<Vec<_>>()),
                ("F2", Some(VariableRole::Continuous), &pts.iter().map(|p| Cell::number(p.1)).collect::<Vec<_>>()),
            ],
        );
        let grp = grouped_rep_sheet(
            "grp-2x2",
            "Factorial 2x2",
            &["Control", "Stim"],
            &[("Vehicle", &[&[10.0, 10.5, 9.8], &[20.0, 20.4, 19.6]]), ("Drug", &[&[12.0, 12.2, 11.8], &[30.0, 30.5, 29.7]])],
        );
        let mut session = session_with("Wave 20-21 Paired/Cluster/Factorial", vec![col_pair, mv_clust, grp]);

        exec_ok(&mut session, "analysis.run", json!({ "sheet_id": "res-sign", "source_sheet_id": "col-pair", "kind": "paired_sign_test" }));
        assert!(
            (scalar_val(&session, "res-sign", "median_difference") - 3.5).abs() < 1e-12
                && (scalar_val(&session, "res-sign", "n_positive") - 5.0).abs() < 1e-12
                && (scalar_val(&session, "res-sign", "n_ties") - 1.0).abs() < 1e-12
        );

        exec_ok(
            &mut session,
            "transform.run",
            json!({ "sheet_id": "res-rs", "source_sheet_id": "mv-clust", "kind": "random_sample", "seed": 11, "sample_size": 4, "stratify_column": 0, "proportional_allocation": true }),
        );
        assert_eq!(rs(&session, "res-rs").analyzable_data.as_ref().unwrap().archetype.row_count(), 4);
        exec_ok(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-rs", "sample_size": 6 }));
        assert_eq!(rs(&session, "res-rs").analyzable_data.as_ref().unwrap().archetype.row_count(), 6);
        assert!(matches!(rs(&session, "res-rs").analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { sample_size: 6, .. })));

        exec_ok(
            &mut session,
            "analysis.run",
            json!({ "sheet_id": "res-cl", "source_sheet_id": "mv-clust", "kind": "clustering", "selected_data_sets": [1, 2], "distance": "manhattan", "linkage": "upgma", "k_means_k": null, "k_sweep_max": 4 }),
        );
        assert!(
            rs(&session, "res-cl").status == ResultStatus::UpToDate
                && matches!(
                    rs(&session, "res-cl").analysis.kind,
                    AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                        k_means_k: None,
                        distance: ClusterDistance::Manhattan,
                        linkage: ClusterLinkage::Upgma,
                        k_sweep_max: Some(4),
                        ..
                    })
                )
        );
        exec_ok(
            &mut session,
            "analysis.updateParams",
            json!({ "sheet_id": "res-cl", "k_means_k": 2, "distance": "cosine", "linkage": "ward", "k_sweep_max": 3 }),
        );
        assert!(matches!(
            rs(&session, "res-cl").analysis.kind,
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: Some(2),
                distance: ClusterDistance::Cosine,
                linkage: ClusterLinkage::Ward,
                k_sweep_max: Some(3),
                ..
            })
        ));

        exec_ok(
            &mut session,
            "analysis.run",
            json!({ "sheet_id": "res-2way", "source_sheet_id": "grp-2x2", "kind": "two_way_anova", "multiplicity": "tukey" }),
        );
        let mut doc_recalc = session.document().clone();
        assert!(recalculate_project_with_report(&mut doc_recalc).unwrap().evaluated_order.contains(&SheetId::new("res-2way")));
        assert!(doc_recalc.result_sheet(&SheetId::new("res-2way")).unwrap().tabs.iter().any(|t| t.kind == ResultTabKind::MultipleComparisons));

        assert_reports_contain(
            session.document(),
            &[
                ("res-sign", &["paired sign test", "exact order-statistic confidence interval"]),
                ("res-rs", &["Fisher-Yates random sampling without replacement", "n = 6 rows"]),
                ("res-cl", &["cosine dissimilarity", "Ward.D2 minimum-variance", "cophenetic correlation", "k = 2 clusters"]),
            ],
        );

        let _ = AnalysisSpec::new(
            "typed-sign",
            "col-pair",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedSignTest, ..Default::default() }),
        )
        .unwrap();
        let _ = MultiplicitySpec {
            method: MultiplicityMethod::TukeyHsd,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        };
    }
}

mod analysis_patch_and_descriptive_parity {

    use curvebook_doc::{AnalysisKind, DataSheet};

    use crate::common::{assert_bad_input, assert_bad_inputs, col_sheet, ok_cmd, rs, run_cmds, session_with, xy_sheet};
    use serde_json::json;

    fn make_da02_col(id: &str, cols: usize, rows: usize) -> DataSheet {
        let data: Vec<(String, Vec<f64>)> =
            (0..cols).map(|c| (format!("G{c}"), (0..rows).map(|r| 10.0 + (c as f64) * 3.0 + (r as f64) * 0.5).collect())).collect();
        let refs: Vec<(&str, &[f64])> = data.iter().map(|(n, v)| (n.as_str(), v.as_slice())).collect();
        col_sheet(id, "Columns", &refs)
    }

    fn make_dose_xy(id: &str) -> DataSheet {
        xy_sheet(id, "Dose", "X", &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0], &[("Y", &[10.0, 12.0, 22.0, 52.0, 84.0, 96.0, 99.0, 100.0])])
    }

    #[test]
    fn da02_05_patch_analysis_kind_fields_handles_schema_nullable_non_option_fields() {
        let mut session = session_with(
            "DA-02-05",
            vec![make_dose_xy("xy1"), col_sheet("pvals", "PValues", &[("P", &[0.001, 0.015, 0.04, 0.2, 0.6])]), make_da02_col("col2", 2, 5)],
        );
        run_cmds(
            &mut session,
            &[
                (
                    "fit.run",
                    json!({ "sheet_id": "fit-null", "source_sheet_id": "xy1", "kind": "4pl", "identify_unstable_parameters": null, "equation_id": null }),
                ),
                (
                    "stats.pvalueStack",
                    json!({ "sheet_id": "pstack-null", "source_sheet_id": "pvals", "method": "benjamini_hochberg", "threshold": null }),
                ),
                (
                    "stats.run",
                    json!({ "sheet_id": "desc-1", "source_sheet_id": "col2", "kind": "descriptive", "hypothetical_value": 10.0, "custom_upper_percentile": 90.0 }),
                ),
                ("analysis.updateParams", json!({ "sheet_id": "desc-1", "hypothetical_value": null, "custom_upper_percentile": null })),
            ],
        );
        assert!(matches!(rs(&session, "pstack-null").analysis.kind, AnalysisKind::PValueStack(ref ps) if (ps.threshold - 0.05).abs() < 1e-12));
        assert!(
            matches!(rs(&session, "desc-1").analysis.kind, AnalysisKind::DescriptiveStats(ref d) if d.hypothetical_value.is_none() && d.custom_upper_percentile.is_none())
        );
        assert_bad_input(&mut session, "stats.run", json!({ "source_sheet_id": "col2", "kind": "bland_altman", "column_a": null }));
    }

    #[test]
    fn descriptive_parity_options_methods_report_and_raw_x_scale_warning() {
        let raw_molar_xy = xy_sheet(
            "xy-raw-molar",
            "Raw Molar Dose",
            "Concentration (M)",
            &[1e-9, 1e-8, 1e-7, 1e-6, 1e-5],
            &[("Response", &[5.0, 18.0, 52.0, 86.0, 96.0])],
        );
        let mut session = session_with("R19-1-Engine", vec![make_da02_col("col2", 2, 10), raw_molar_xy]);

        // 1) Descriptive stats additive options (`visible_metrics`, `significant_digits`, `save_as_default`) + methods report.
        ok_cmd(
            &mut session,
            "stats.run",
            json!({
                "sheet_id": "desc-parity",
                "source_sheet_id": "col2",
                "kind": "descriptive",
                "custom_upper_percentile": 90.0,
                "significant_digits": 4,
                "save_as_default": true,
                "visible_metrics": { "harmonic_mean": false, "sum": false }
            }),
        );
        let desc_rs = rs(&session, "desc-parity");
        assert!(matches!(
            &desc_rs.analysis.kind,
            AnalysisKind::DescriptiveStats(d)
                if d.significant_digits == Some(4)
                    && d.save_as_default
                    && !d.visible_metrics.harmonic_mean
                    && !d.visible_metrics.sum
                    && d.visible_metrics.mean_sd_sem
        ));
        let tab = desc_rs.tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary tab");
        assert!(tab.row_labels.iter().any(|l| l == "10% Percentile (Type 6)"));
        assert!(tab.row_labels.iter().any(|l| l == "90% Percentile (Type 6)"));
        assert!(!tab.row_labels.iter().any(|l| l == "Harmonic mean" || l == "Sum"));

        let report = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "desc-parity", "format": "markdown" }));
        let md = report.payload["report"].as_str().unwrap_or("");
        assert!(md.contains("Hyndman-Fan Type 6"), "methods report should cite Type 6 custom percentiles: {md}");
        assert!(md.contains("4 significant digits"), "methods report should note significant_digits: {md}");
        assert!(md.contains("2 metric group(s) hidden"), "methods report should note hidden metric groups: {md}");

        // `analysis.updateParams` supports resetting `significant_digits` to `null` and rejects out-of-range values.
        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "desc-parity", "significant_digits": null }));
        assert!(matches!(&rs(&session, "desc-parity").analysis.kind, AnalysisKind::DescriptiveStats(d) if d.significant_digits.is_none()));
        assert_bad_inputs(
            &mut session,
            &[
                ("stats.run", json!({ "source_sheet_id": "col2", "kind": "descriptive", "significant_digits": 0 })),
                ("stats.run", json!({ "source_sheet_id": "col2", "kind": "descriptive", "significant_digits": 16 })),
                ("analysis.updateParams", json!({ "sheet_id": "desc-parity", "significant_digits": 0 })),
            ],
        );

        // 2) Nonlinear `log_*` equation run on raw molar X values returns non-crashing scale warning offering non-log counterpart.
        let fit_out = ok_cmd(
            &mut session,
            "fit.run",
            json!({ "sheet_id": "fit-raw-molar", "source_sheet_id": "xy-raw-molar", "equation_id": "log_agonist_vs_response_4pl" }),
        );
        assert!(
            fit_out.warnings.iter().any(|w| w.contains("agonist_vs_response_4pl")),
            "expected outcome.warnings to offer non-log counterpart, got {:?}",
            fit_out.warnings
        );
        let scale_warnings = fit_out.payload["scale_warnings"].as_array().expect("scale_warnings array");
        assert!(scale_warnings.iter().any(|w| w.as_str().is_some_and(|s| s.contains("agonist_vs_response_4pl"))));
    }
}

mod analysis_parameter_validation {
    use crate::common::{
        assert_bad_input, assert_bad_inputs, col_sheet, grouped_rep_sheet, mv_sheet, ok_cmd, rs, run_cmds, scalar, session_with, xy_rep_sheet,
        xy_sheet,
    };
    use curvebook_doc::{AnalysisKind, BlandAltmanSpec, Cell, DataSheet, ResultStatus, VariableRole};
    use serde_json::json;

    fn make_single_xy(id: &str) -> DataSheet {
        xy_sheet(id, "Single XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y0", &[4.0, 5.0, 6.0, 7.0, 8.0])])
    }

    fn make_two_xy(id: &str) -> DataSheet {
        xy_sheet(id, "Two XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y0", &[4.0, 5.0, 6.0, 7.0, 8.0]), ("Y1", &[201.0, 202.0, 203.0, 204.0, 205.0])])
    }

    fn make_audit_col(id: &str, cols: usize, rows: usize) -> DataSheet {
        let data: Vec<(String, Vec<f64>)> =
            (0..cols).map(|c| (format!("G{c}"), (0..rows).map(|r| (c * 10 + r + 1) as f64 + 0.1 * (r as f64)).collect())).collect();
        let refs: Vec<(&str, &[f64])> = data.iter().map(|(n, v)| (n.as_str(), v.as_slice())).collect();
        col_sheet(id, "Col Sheet", &refs)
    }

    #[test]
    fn audit_4_bland_altman_xy_mode_persists_across_column_additions_updates_and_retarget() {
        let mut session = session_with("Audit #4 Bland-Altman XY", vec![make_single_xy("xy1"), make_two_xy("xy2"), make_audit_col("col2", 2, 5)]);

        ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "ba-xy1", "source_sheet_id": "xy1", "kind": "bland_altman" }));
        let bias_before = scalar(&session, "ba-xy1", "Bias");
        assert!((bias_before.abs() - 3.0).abs() < 1e-9);
        assert!(matches!(
            rs(&session, "ba-xy1").analysis.kind,
            AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), column_a: 0, column_b: 1, .. })
        ));

        // Pasting a 2nd Y data set or updating unrelated params preserves xy_compare_x_vs_y = Some(true).
        ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "xy1", "start_row": 0, "start_col": 1, "text": "200\n201\n202\n203\n204" }));
        assert!((scalar(&session, "ba-xy1", "Bias") - bias_before).abs() < 1e-9);
        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "ba-xy1", "confidence_percent": 99.0 }));
        assert!((scalar(&session, "ba-xy1", "Bias") - bias_before).abs() < 1e-9);
        assert!(matches!(rs(&session, "ba-xy1").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), .. })));

        // 2-dataset XY defaults to Some(false) unless xy_compare_x_vs_y: true; invalid column_b rejected.
        run_cmds(
            &mut session,
            &[
                ("stats.run", json!({ "sheet_id": "ba-xy2", "source_sheet_id": "xy2", "kind": "bland_altman" })),
                ("analysis.run", json!({ "sheet_id": "ba-xy2-x", "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": true })),
            ],
        );
        assert!(matches!(rs(&session, "ba-xy2").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(false), .. })));
        assert!(matches!(rs(&session, "ba-xy2-x").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), .. })));
        assert!((scalar(&session, "ba-xy2-x", "Bias").abs() - 3.0).abs() < 1e-9);
        assert_bad_input(
            &mut session,
            "stats.run",
            json!({ "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": true, "column_b": 2 }),
        );

        // Retargeting recomputes xy_compare_x_vs_y for XY and clears to None for Column.
        ok_cmd(&mut session, "analysis.retargetData", json!({ "sheet_id": "ba-xy1", "source_sheet_id": "xy2" }));
        assert!(matches!(rs(&session, "ba-xy1").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(false), .. })));
        ok_cmd(&mut session, "analysis.retargetData", json!({ "sheet_id": "ba-xy1", "source_sheet_id": "col2" }));
        assert!(matches!(rs(&session, "ba-xy1").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: None, .. })));
    }

    #[test]
    fn audit_7_paired_multiple_row_tests_return_bad_input() {
        let grp3 = grouped_rep_sheet(
            "grp3",
            "Grp3",
            &["R0", "R1", "R2", "R3"],
            &[
                ("Arm0", &[&[1.1, 1.7, 0.7], &[2.1, 2.7, 1.7], &[3.1, 3.7, 2.7], &[4.1, 4.7, 3.7]]),
                ("Arm1", &[&[7.2, 8.4, 6.4], &[8.2, 9.4, 7.4], &[9.2, 10.4, 8.4], &[10.2, 11.4, 9.4]]),
                ("Arm2", &[&[13.3, 15.1, 12.1], &[14.3, 16.1, 13.1], &[15.3, 17.1, 14.1], &[16.3, 18.1, 15.1]]),
            ],
        );
        let xy3 = xy_rep_sheet(
            "xy3",
            "Xy3",
            "X",
            &[1.0, 2.0, 3.0, 4.0],
            &[
                ("A", &[&[1.0, 2.0], &[2.0, 3.0], &[3.0, 4.0], &[4.0, 5.0]]),
                ("B", &[&[6.0, 7.0], &[7.0, 8.0], &[8.0, 9.0], &[9.0, 10.0]]),
                ("C", &[&[11.0, 12.0], &[12.0, 13.0], &[13.0, 14.0], &[14.0, 15.0]]),
            ],
        );
        let mv_cols: Vec<Vec<Cell>> = (0..3).map(|c| (0..4).map(|r| Cell::number((c * 4 + r + 1) as f64)).collect()).collect();
        let mv3 = mv_sheet("mv3", "Mv3", &[], &[("V0", None, &mv_cols[0]), ("V1", None, &mv_cols[1]), ("V2", None, &mv_cols[2])]);
        let mut session = session_with("Audit #7 Paired Row Tests", vec![grp3, xy3, make_audit_col("col3", 3, 4), make_audit_col("col4", 4, 4), mv3]);

        assert_bad_inputs(
            &mut session,
            &[
                ("stats.run", json!({ "source_sheet_id": "grp3", "kind": "multiple_row_t_tests", "paired": true })),
                ("stats.run", json!({ "source_sheet_id": "grp3", "kind": "multiple_row_t_tests", "paired": true, "selected_data_sets": [0, 1, 2] })),
                ("stats.run", json!({ "source_sheet_id": "grp3", "kind": "multiple_row_t_tests", "paired": false, "selected_data_sets": [0, 1, 2] })),
                ("stats.run", json!({ "source_sheet_id": "xy3", "kind": "multiple_row_t_tests", "paired": true })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "multiple_row_t_tests", "paired": true })),
                ("stats.run", json!({ "source_sheet_id": "mv3", "kind": "multiple_row_t_tests", "paired": true })),
            ],
        );

        ok_cmd(
            &mut session,
            "stats.run",
            json!({ "sheet_id": "mr-ok", "source_sheet_id": "grp3", "kind": "multiple_row_t_tests", "paired": true, "selected_data_sets": [0, 1] }),
        );
        assert_eq!(rs(&session, "mr-ok").status, ResultStatus::UpToDate);

        // Delayed recalc after expanding Column sheet from 4 to 5 columns maps to BadInput.
        ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "mr-col", "source_sheet_id": "col4", "kind": "multiple_row_t_tests", "paired": true }));
        ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "col4", "start_row": 0, "start_col": 4, "text": "9\n10\n11\n12" }));
        assert_bad_input(&mut session, "analysis.run", json!({ "sheet_id": "mr-col" }));
    }

    #[test]
    fn audit_32_selected_data_sets_rejects_out_of_range_and_duplicates() {
        let mv_nl = mv_sheet(
            "mv-nl",
            "MV Nonlinear",
            &[],
            &[
                (
                    "Arm",
                    Some(VariableRole::Categorical),
                    &[
                        Cell::text("Vehicle"),
                        Cell::text("Vehicle"),
                        Cell::text("Vehicle"),
                        Cell::text("Drug"),
                        Cell::text("Drug"),
                        Cell::text("Drug"),
                    ],
                ),
                (
                    "LogConc",
                    None,
                    &[Cell::number(-8.0), Cell::number(-7.0), Cell::number(-6.0), Cell::number(-8.0), Cell::number(-7.0), Cell::number(-6.0)],
                ),
                (
                    "Resp",
                    None,
                    &[Cell::number(10.0), Cell::number(35.0), Cell::number(60.0), Cell::number(20.0), Cell::number(45.0), Cell::number(70.0)],
                ),
            ],
        );
        let mut session = session_with("Audit #32", vec![make_audit_col("col2", 2, 5), make_two_xy("xy2"), mv_nl]);

        for (cmd, src, kind) in [
            ("stats.run", "col2", "descriptive"),
            ("analysis.run", "col2", "one_way_anova"),
            ("fit.run", "xy2", "linear"),
            ("transform.run", "xy2", "normalize"),
        ] {
            assert_bad_inputs(
                &mut session,
                &[
                    (cmd, json!({ "source_sheet_id": src, "kind": kind, "selected_data_sets": [0, 0] })),
                    (cmd, json!({ "source_sheet_id": src, "kind": kind, "selected_data_sets": [0, 5] })),
                ],
            );
        }

        ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "desc-1", "source_sheet_id": "col2", "kind": "descriptive" }));
        ok_cmd(
            &mut session,
            "fit.run",
            json!({ "sheet_id": "nl-grp-ok", "source_sheet_id": "mv-nl", "kind": "straight_line", "mv_group_columns": [0], "mv_x_columns": [1], "mv_y_column": 2, "selected_data_sets": [1] }),
        );
        assert_bad_inputs(
            &mut session,
            &[
                ("analysis.updateParams", json!({ "sheet_id": "desc-1", "selected_data_sets": [1, 1] })),
                ("analysis.updateParams", json!({ "sheet_id": "desc-1", "selected_data_sets": [99] })),
                ("analysis.retargetData", json!({ "sheet_id": "desc-1", "source_sheet_id": "xy2", "selected_data_sets": [0, 0] })),
                ("analysis.retargetData", json!({ "sheet_id": "desc-1", "source_sheet_id": "xy2", "selected_data_sets": [4] })),
                (
                    "fit.run",
                    json!({ "source_sheet_id": "mv-nl", "kind": "straight_line", "mv_group_columns": [0], "mv_x_columns": [1], "mv_y_column": 2, "selected_data_sets": [2] }),
                ),
            ],
        );
    }

    #[test]
    fn audit_58_transform_rejects_unknown_operation_and_anchors() {
        let mut session = session_with("Audit #58", vec![make_two_xy("xy2")]);
        assert_bad_inputs(
            &mut session,
            &[
                ("transform.run", json!({ "source_sheet_id": "xy2", "kind": "normalize", "hundred_anchor": "maximum" })),
                ("transform.run", json!({ "source_sheet_id": "xy2", "kind": "normalize", "zero_anchor": "bogus" })),
                ("transform.run", json!({ "source_sheet_id": "xy2", "kind": "remove_baseline", "operation": "exponentiate" })),
            ],
        );
        run_cmds(
            &mut session,
            &[
                (
                    "transform.run",
                    json!({ "sheet_id": "norm-ok", "source_sheet_id": "xy2", "kind": "normalize", "zero_anchor": "smallest", "hundred_anchor": "largest" }),
                ),
                (
                    "transform.run",
                    json!({ "sheet_id": "base-ok", "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "pct_change" }),
                ),
                (
                    "transform.run",
                    json!({ "sheet_id": "base-ok2", "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "pctchange" }),
                ),
                (
                    "transform.run",
                    json!({ "sheet_id": "base-add", "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "add" }),
                ),
                (
                    "transform.run",
                    json!({ "sheet_id": "base-mul", "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "multiply" }),
                ),
            ],
        );
        assert_bad_inputs(
            &mut session,
            &[
                ("analysis.updateParams", json!({ "sheet_id": "norm-ok", "zero_anchor": "minimum" })),
                ("analysis.updateParams", json!({ "sheet_id": "base-ok", "operation": "bogus_op" })),
            ],
        );
    }

    #[test]
    fn audit_78_confidence_level_fraction_rejected_across_all_commands() {
        let mut session = session_with("Audit #78", vec![make_audit_col("col2", 2, 5), make_single_xy("xy1")]);
        ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "res-base", "source_sheet_id": "col2", "kind": "unpaired_t" }));

        for (cmd, payload) in [
            ("analysis.run", json!({ "source_sheet_id": "col2", "kind": "unpaired_t", "confidence_percent": 0.95 })),
            ("analysis.run", json!({ "source_sheet_id": "col2", "kind": "unpaired_t", "confidence_percent": 1.0 })),
            ("stats.run", json!({ "source_sheet_id": "col2", "kind": "descriptive", "confidence_percent": 0.99 })),
            ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "confidence_percent": 0.95 })),
            ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "math", "confidence_percent": 0.95 })),
            ("analysis.updateParams", json!({ "sheet_id": "res-base", "confidence_percent": 0.95 })),
            ("analysis.updateParams", json!({ "sheet_id": "res-base", "params": { "confidence_percent": 0.95 } })),
        ] {
            let err = assert_bad_input(&mut session, cmd, payload);
            let combined = format!("{} {}", err.message(), err.remediation.as_deref().unwrap_or_default());
            assert!(combined.contains("95") && combined.contains("percentage"), "missing remediation: {combined}");
        }

        assert_bad_input(
            &mut session,
            "analysis.run",
            json!({
                "spec": {
                    "id": "bad-conf-spec", "source_sheet_id": "col2", "selected_data_sets": [], "auto_title": "Unpaired t test",
                    "custom_title": null, "confidence_level": 0.95, "p_value_format": "FourDecimal",
                    "kind": { "DescriptiveStats": { "aggregation": "RowMeans", "custom_upper_percentile": null, "run_normality_battery": true, "hypothetical_value": null } }
                }
            }),
        );
    }

    #[test]
    fn audit_79_rejects_unknown_and_inapplicable_keys_per_kind() {
        let mut session = session_with("Audit #79", vec![make_audit_col("col3", 3, 5), make_single_xy("xy1")]);
        let bad_hook_rule = json!([{ "name": "ConstraintA", "scope": { "HookedConstant": { "InfoConstant": { "info_sheet_id": "info-1", "constant_name": "DoseRef" } } } }]);

        assert_bad_inputs(
            &mut session,
            &[
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "unpaired_t", "alpha": 0.01 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "unpaired_t", "hypothetical": 5.0 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "unpaired_t", "bogus_param": true })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "descriptive", "hypothetical_mean": 1.0 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "geisser_greenhouse": true })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "multiplicity": "tukey", "control_column": 0 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "grubbs", "q_percent": 1.0 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "rout", "alpha": 0.05 })),
                ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "equation_id": "4pl" })),
                ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "alpha": 0.05 })),
                ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "4pl", "q_percent": 2.0 })),
                ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "4pl", "alternative_equation_id": "log_agonist_vs_response_3pl" })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "normalize", "every_k_rows": 2 })),
                (
                    "analysis.run",
                    json!({ "source_sheet_id": "col3", "kind": { "DescriptiveStats": { "aggregation": "RowMeans", "custom_upper_percentile": null, "run_normality_battery": true, "hypothetical_value": null, "bogus": 1 } } }),
                ),
                ("analysis.run", json!({ "sheet_id": "nonexistent", "bogus": 1 })),
                ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "parameter_rules": bad_hook_rule })),
                ("analysis.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "parameter_rules": bad_hook_rule })),
            ],
        );

        run_cmds(
            &mut session,
            &[
                (
                    "stats.run",
                    json!({ "sheet_id": "rm-ok", "source_sheet_id": "col3", "kind": "rm_one_way_anova", "multiplicity": "tukey", "geisser_greenhouse": false }),
                ),
                (
                    "stats.run",
                    json!({ "sheet_id": "dun-ok", "source_sheet_id": "col3", "kind": "one_way_anova", "multiplicity": "dunnett", "control_column": 0 }),
                ),
                ("fit.run", json!({ "sheet_id": "lin-hook", "source_sheet_id": "xy1", "kind": "linear" })),
                ("analysis.updateParams", json!({ "sheet_id": "lin-hook", "parameter_rules": bad_hook_rule })),
            ],
        );
        assert_bad_inputs(
            &mut session,
            &[
                ("analysis.updateParams", json!({ "sheet_id": "rm-ok", "bogus": 1 })),
                ("analysis.updateParams", json!({ "sheet_id": "rm-ok", "params": { "bogus": 1 } })),
                ("analysis.updateParams", json!({ "sheet_id": "rm-ok", "control_column": 0 })),
                ("analysis.updateParams", json!({ "sheet_id": "lin-hook", "parameter_rules": "invalid" })),
                ("analysis.updateParams", json!({ "sheet_id": "lin-hook", "params": { "parameter_rules": bad_hook_rule } })),
            ],
        );
    }

    #[test]
    fn audit_113_multiple_imputation_m_and_iters_bounds() {
        let v0: Vec<Cell> = (0..8).map(|r| Cell::number((r + 1) as f64)).collect();
        let v1: Vec<Cell> = (0..8).map(|r| if r == 2 { Cell::empty() } else { Cell::number((r * 2 + 1) as f64) }).collect();
        let v2: Vec<Cell> = (0..8).map(|r| Cell::number((r * 3 + 2) as f64)).collect();
        let mut session = session_with("Audit #113", vec![mv_sheet("mv-mi", "MV MI", &[], &[("A", None, &v0), ("B", None, &v1), ("C", None, &v2)])]);

        for bad_m in [0_usize, 1, 51] {
            assert_bad_input(&mut session, "stats.run", json!({ "source_sheet_id": "mv-mi", "kind": "mice", "imputations_m": bad_m }));
        }
        for bad_iters in [0_usize, 101] {
            assert_bad_input(&mut session, "stats.run", json!({ "source_sheet_id": "mv-mi", "kind": "mice", "max_iters": bad_iters }));
        }
        ok_cmd(
            &mut session,
            "stats.run",
            json!({ "sheet_id": "mi-ok", "source_sheet_id": "mv-mi", "kind": "mice", "imputations_m": 2, "max_iters": 1 }),
        );
        assert_bad_inputs(
            &mut session,
            &[
                ("analysis.updateParams", json!({ "sheet_id": "mi-ok", "imputations_m": 1 })),
                ("analysis.updateParams", json!({ "sheet_id": "mi-ok", "max_iters": 101 })),
            ],
        );
        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "mi-ok", "imputations_m": 50, "max_iters": 100 }));
    }
}

mod standalone_power_info_isolation {
    use crate::common::{col_sheet, rs, run_cmds};
    use curvebook_doc::{ConstantValue, InfoSheet, ProjectDocument, SheetId};
    use curvebook_engine::Session;
    use serde_json::json;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn audit_99_standalone_power_analysis_ignores_source_info_sheet() -> TestResult {
        let mut doc = ProjectDocument::new("Audit 99")?;
        let mut info1 = InfoSheet::new_preseeded("info-1", "Study Info")?;
        info1.set_constant("Alpha", ConstantValue::Number(0.01), None)?;
        doc.add_info_sheet(info1)?;
        let mut d = col_sheet("col-1", "Data", &[("A", &[1.0, 2.0])]);
        d.info_sheet_id = Some(SheetId::new("info-1"));
        doc.add_data_sheet(d)?;

        let mut session = Session::from_document(doc);
        run_cmds(
            &mut session,
            &[
                (
                    "stats.run",
                    json!({ "sheet_id": "pow-standalone", "source_sheet_id": "col-1", "kind": "power_analysis", "family": "unpaired_t", "alpha": 0.05, "target_power": 0.8, "effect_size": 0.5 }),
                ),
                (
                    "stats.run",
                    json!({ "sheet_id": "pow-linked", "source_sheet_id": "col-1", "kind": "power_analysis", "info_sheet_id": "info-1", "family": "unpaired_t", "alpha": 0.05, "target_power": 0.8, "effect_size": 0.5 }),
                ),
                ("project.recalculate", json!({})),
            ],
        );
        assert!((rs(&session, "pow-standalone").lookup_scalar("NPerGroup", None).ok_or("n1")? - 64.0).abs() < 1.0);
        assert!((rs(&session, "pow-linked").lookup_scalar("NPerGroup", None).ok_or("n2")? - 96.0).abs() < 1.0);
        Ok(())
    }
}

mod presummarized_pooling_parity {

    use curvebook_chart::{ChartScene, ScenePrimitive, compile_graph};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, GraphSheet,
        GraphicalDataObject, OneWayAnovaSpec, OneWayMethod, ProjectDocument, ResultStatus, SubcolumnMode, SummaryMeasure, SummaryPointError,
        TableArchetype,
    };

    use curvebook_math::ConfidenceLevel;
    use curvebook_stats::column::summarize_pre_summarized_points;
    use curvebook_stats::run_analysis as execute_stats_analysis;

    use crate::common::{approx_eq, col_sheet};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn extract_vertical_bar_top_y(scene: &ChartScene) -> Option<f64> {
        scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(_), .. } => path
                    .commands
                    .iter()
                    .filter_map(|c| match c {
                        curvebook_chart::PathCmd::MoveTo(pt) | curvebook_chart::PathCmd::LineTo(pt) => Some(pt.y),
                        _ => None,
                    })
                    .reduce(f64::min),
                _ => None,
            })
            .reduce(f64::min)
    }

    #[test]
    fn fa_x2_05_column_presummarized_pooling_and_validation_parity_across_doc_stats_chart() -> TestResult {
        let mut col_pre = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 3, 2)?;
        for (c, (t, rows)) in
            [("G1", [[10.0, 0.0, 1.0], [14.0, 0.0, 1.0]]), ("G2", [[20.0, 2.0, 3.0], [26.0, 4.0, 5.0]]), ("G3", [[30.0, 1.0, 2.0], [32.0, 3.0, 2.0]])]
                .into_iter()
                .enumerate()
        {
            col_pre.data_sets[c].title = t.to_owned();
            col_pre.data_sets[c].cells = rows.into_iter().map(|r| r.into_iter().map(Cell::number).collect()).collect();
        }
        let ds_pre = DataSheet::new("col-pre", "PrePool", TableArchetype::Column(col_pre.clone()))?;
        let pool = |c: usize| -> Result<_, Box<dyn std::error::Error>> {
            let pts = vec![col_pre.summarized_point(0, c)?.ok_or("pt0")?, col_pre.summarized_point(1, c)?.ok_or("pt1")?];
            Ok(summarize_pre_summarized_points(&col_pre.data_sets[c].title, &pts, ConfidenceLevel::DEFAULT_95)?)
        };
        let (p0, p1, p2) = (pool(0)?, pool(1)?, pool(2)?);
        approx_eq(p0.total_n, 2.0, 1e-12, "N");
        approx_eq(p0.mean, 12.0, 1e-12, "mean");
        approx_eq(p0.sd.unwrap(), 8.0_f64.sqrt(), 1e-12, "sd");
        approx_eq(p0.sem.unwrap(), 2.0, 1e-12, "sem");

        let ow_ord =
            execute_stats_analysis(&ds_pre, &AnalysisSpec::new("ow-ord", "col-pre", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))?)?;
        let ow_welch = execute_stats_analysis(
            &ds_pre,
            &AnalysisSpec::new(
                "ow-welch",
                "col-pre",
                AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::BrownForsytheAndWelch, ..Default::default() }),
            )?,
        )?;
        assert_eq!((&ow_ord.status, &ow_welch.status), (&ResultStatus::UpToDate, &ResultStatus::UpToDate));
        let ms_w =
            ((p0.total_n - 1.0) * p0.sd.unwrap().powi(2) + (p1.total_n - 1.0) * p1.sd.unwrap().powi(2) + (p2.total_n - 1.0) * p2.sd.unwrap().powi(2))
                / 11.0;
        approx_eq(ow_ord.lookup_scalar("MS residual", None).ok_or("MS")?, ms_w, 1e-9, "MS residual");
        assert!(ow_welch.lookup_scalar("Welch W", None).unwrap().is_finite());

        let mut col_pre_1 = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 1, 2)?;
        col_pre_1.data_sets[0].title = String::from("A");
        col_pre_1.data_sets[0].cells =
            vec![vec![Cell::number(10.0), Cell::number(0.0), Cell::number(1.0)], vec![Cell::number(14.0), Cell::number(0.0), Cell::number(1.0)]];
        let ds_p1 = DataSheet::new("c-p1", "SameTitle", TableArchetype::Column(col_pre_1))?;
        let ds_r1 = col_sheet("c-r1", "SameTitle", &[("A", &[10.0, 14.0])]);

        let render_bar = |sheet: &DataSheet| -> Result<ChartScene, Box<dyn std::error::Error>> {
            let mut doc = ProjectDocument::new("Chart")?;
            doc.add_data_sheet(sheet.clone())?;
            let mut g = GraphSheet::new_uninitialized_for_data("g", sheet)?;
            g.initialized = true;
            g.spec.y_axis.segments[0].min = Some(-20.0);
            g.spec.y_axis.segments[0].max = Some(50.0);
            g.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
                summary: SummaryMeasure::Mean,
                fill_color: g.spec.palette.color_at(0),
                border_color: g.spec.palette.color_at(0),
                border_width_pt: 0.75,
                replicate_overlay: None,
            };
            g.spec.series[0].y_error_bars = Some(ErrorBarSpec {
                metric: ErrorBarMetric::ConfidenceInterval95,
                direction: ErrorBarDirection::Both,
                dash_style: curvebook_palette::LineDashStyle::Solid,
                stroke_width_pt: 1.0,
                cap_width_pt: 4.0,
                color: None,
            });
            Ok(compile_graph(&g, &doc)?)
        };
        let (scene_p, scene_r) = (render_bar(&ds_p1)?, render_bar(&ds_r1)?);
        assert!(scene_p.warnings.is_empty() && scene_p.primitives == scene_r.primitives);
        approx_eq(extract_vertical_bar_top_y(&scene_p).unwrap(), extract_vertical_bar_top_y(&scene_r).unwrap(), 1e-6, "bar height");

        let mut col_bad = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanCvN, 2, 1)?;
        col_bad.data_sets[0].cells[0] = vec![Cell::number(0.0), Cell::number(5.0), Cell::number(3.0)];
        col_bad.data_sets[1].cells[0] = vec![Cell::number(10.0), Cell::number(5.0), Cell::number(3.0)];
        assert!(matches!(col_bad.summarized_point(0, 0), Err(SummaryPointError::MissingSpread)));
        let ds_bad = DataSheet::new("c-bad", "BadCV", TableArchetype::Column(col_bad))?;
        assert!(
            execute_stats_analysis(&ds_bad, &AnalysisSpec::new("ow-bad", "c-bad", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))?).is_err()
        );
        let mut doc_bad = ProjectDocument::new("BadChart")?;
        doc_bad.add_data_sheet(ds_bad.clone())?;
        let mut gs_bad = GraphSheet::new_uninitialized_for_data("g-bad", &ds_bad)?;
        gs_bad.initialized = true;
        assert!(compile_graph(&gs_bad, &doc_bad)?.warnings.iter().any(|w| w.code == "invalid_pre_summarized_point"));
        Ok(())
    }
}

mod cox_parts_of_whole_and_power {

    use curvebook_doc::{
        AnalysisKind, Cell, CoxTieMethod, DataSheet, InfoSheet, OutlierSpec, PartsOfWholeTable, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget,
        PowerTailMode, PowerTestFamily, ProjectDocument, SheetId, SurvivalAnalysisSpec, TableArchetype, VariableRole,
    };
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
    use curvebook_engine::{ErrorCode, Session};

    use crate::common::{TempDir, assert_bad_input, assert_err_cases, col_sheet, mv_sheet, ok_cmd, rs, run_cmds, scalar, session_with, xy_sheet};
    use serde_json::json;

    fn seed_two_group_col(id: &str) -> DataSheet {
        col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
    }

    fn seed_mv_survival_sheet(id: &str) -> DataSheet {
        mv_sheet(
            id,
            "CoxMV",
            &[],
            &[
                ("Time", None, &[Cell::number(4.0), Cell::number(6.0), Cell::number(8.0), Cell::number(5.0), Cell::number(10.0), Cell::number(12.0)]),
                ("Status", None, &[Cell::number(1.0), Cell::number(1.0), Cell::number(0.0), Cell::number(1.0), Cell::number(1.0), Cell::number(0.0)]),
                (
                    "Arm",
                    Some(VariableRole::Categorical),
                    &[
                        Cell::text("Control"),
                        Cell::text("Control"),
                        Cell::text("Control"),
                        Cell::text("Treated"),
                        Cell::text("Treated"),
                        Cell::text("Treated"),
                    ],
                ),
            ],
        )
    }

    #[test]
    fn r2_s07_04_stats_run_and_update_params_forward_cox_ties_ref_levels_and_inner_variants() {
        let mut session = session_with(
            "Cox UpdateParams",
            vec![seed_mv_survival_sheet("mv-cox"), xy_sheet("xy-1", "XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y", &[2.5, 5.0, 7.5, 10.0, 12.5])])],
        );
        ok_cmd(
            &mut session,
            "stats.run",
            json!({ "source_sheet_id": "mv-cox", "sheet_id": "res-cox", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2], "reference_levels": [[2, "Control"]], "tie_method": "Breslow" }),
        );
        let check_cox = |s: &Session, exp_tie: CoxTieMethod, exp_ref: &str, foot: &str| {
            let r = rs(s, "res-cox");
            assert!(
                matches!(&r.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { tie_method, reference_levels, .. }) if *tie_method == exp_tie && reference_levels == &vec![(2_usize, exp_ref.to_owned())])
            );
            assert!(r.tabs.iter().any(|t| t.footnotes.iter().any(|f| f.contains(foot))));
        };
        check_cox(&session, CoxTieMethod::Breslow, "Control", "Breslow");

        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-cox", "tie_method": "Efron", "reference_levels": [[2, "Treated"]] }));
        check_cox(&session, CoxTieMethod::Efron, "Treated", "Efron");

        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-cox", "tie_method": "Exact" }));
        check_cox(&session, CoxTieMethod::Exact, "Treated", "Exact");

        // Inner-variant patching for OutlierDetection and rollback on malformed inner patch.
        ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "xy-1", "sheet_id": "res-out", "kind": "outliers" }));
        let before_out = rs(&session, "res-out").analysis.clone();
        assert_bad_input(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-out", "fdr_q_percent": "bad" }));
        assert_eq!(rs(&session, "res-out").analysis, before_out);

        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-out", "fdr_q_percent": 5.0 }));
        assert!(
            matches!(rs(&session, "res-out").analysis.kind, AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent }) if (fdr_q_percent - 5.0).abs() < 1e-12)
        );
    }

    #[test]
    fn r2_s07_07_parts_of_whole_rejects_kappa_in_runtime_execution() {
        let mut pow = PartsOfWholeTable::new(1, 3).unwrap();
        for (r, v) in [10.0, 20.0, 30.0].into_iter().enumerate() {
            pow.data_sets[0].cells[r][0] = Cell::number(v);
        }
        let mut session = session_with("PowKappa", vec![DataSheet::new("pow-k", "Parts", TableArchetype::PartsOfWhole(pow)).unwrap()]);
        assert_err_cases(
            &mut session,
            &[
                ("stats.run", json!({ "source_sheet_id": "pow-k", "sheet_id": "res-cohen_kappa", "kind": "cohen_kappa" }), ErrorCode::Conflict),
                ("stats.run", json!({ "source_sheet_id": "pow-k", "sheet_id": "res-fleiss_kappa", "kind": "fleiss_kappa" }), ErrorCode::Conflict),
            ],
        );
    }

    #[test]
    fn r2_s07_10_power_analysis_runtime_dag_info_hooks_and_methods_report() {
        let mut doc = ProjectDocument::new("PowerIntegration").unwrap();
        doc.add_data_sheet(seed_two_group_col("src-p")).unwrap();
        doc.add_info_sheet(InfoSheet::new_preseeded(SheetId::new("info-p"), "Power Info").unwrap()).unwrap();
        let mut session = Session::from_document(doc);

        let p_spec = PowerAnalysisSpec {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: PowerSolveTarget::SampleSize,
            tail_mode: PowerTailMode::TwoSided,
            alpha: 0.05,
            target_power: Some(0.80),
            effect: PowerEffectSpec::Standardized(0.5),
            info_sheet_id: Some(SheetId::new("info-p")),
            ..PowerAnalysisSpec::default()
        };
        run_cmds(
            &mut session,
            &[
                ("info.setConstant", json!({ "sheet_id": "info-p", "name": "Alpha", "value": 0.05, "kind": "number" })),
                ("info.setConstant", json!({ "sheet_id": "info-p", "name": "Effect Size", "value": 0.5, "kind": "number" })),
                ("analysis.run", json!({ "source_sheet_id": "src-p", "sheet_id": "res-pwr", "kind": { "PowerAnalysis": p_spec } })),
            ],
        );
        assert!(rs(&session, "res-pwr").analyzable_data.as_ref().map_or(0, |d| d.archetype.row_count()) >= 41);
        let n_at_05 = scalar(&session, "res-pwr", "NPerGroup");
        assert!((n_at_05 - 64.0).abs() < 1e-9);

        ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-p", "name": "Alpha", "value": 0.01, "kind": "number" }));
        assert!(scalar(&session, "res-pwr", "NPerGroup") > n_at_05);

        ok_cmd(
            &mut session,
            "analysis.run",
            json!({ "source_sheet_id": "src-p", "sheet_id": "res-pwr-short", "kind": "power_analysis", "effect_size": 0.8, "alpha": 0.05 }),
        );
        let report = generate_methods_report(session.document(), &SheetId::new("res-pwr"), ReportFormat::PlainText).unwrap();
        assert!(report.contains("Unpaired t test") && report.contains("required sample size"));

        let dir = TempDir::new("power-archive");
        let archive_path = dir.child("power.curvebook");
        curvebook_format::save_project_file(&archive_path, session.document()).unwrap();
        let reloaded = curvebook_format::open_project_file(&archive_path).unwrap();
        let rs_reloaded = reloaded.result_sheet(&SheetId::new("res-pwr")).unwrap();
        assert!(
            matches!(rs_reloaded.analysis.kind, AnalysisKind::PowerAnalysis(_))
                && rs_reloaded.analyzable_data.as_ref().map_or(0, |d| d.archetype.row_count()) >= 41
        );
    }
}

mod shorthand_analysis_param_types {
    use crate::common::{ok_payload as ok_cmd, try_err_cmd as err_cmd};
    use curvebook_doc::{ErrorCode, OutlierSpec, SheetId};
    use curvebook_engine::Session;
    use serde_json::json;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn rv88_shorthand_analysis_params_reject_wrong_json_types() -> TestResult {
        let mut session = Session::new();
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-col", "kind": "column", "rows": 6, "cols": 1 }))?;
        for (r, v) in [10.0, 11.0, 10.5, 11.2, 10.8, 99.0].into_iter().enumerate() {
            ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d-col", "row": r, "col": 0, "value": v }))?;
        }
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-xy", "kind": "xy", "rows": 6, "cols": 1 }))?;
        ok_cmd(&mut session, "table.setXCells", json!({ "sheet_id": "d-xy", "values": [1.0, 2.0, 3.0, 4.0, 5.0, 6.0] }))?;
        for (r, v) in [2.0, 4.0, 6.0, 8.0, 10.0, 50.0].into_iter().enumerate() {
            ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d-xy", "row": r, "col": 0, "value": v }))?;
        }

        for (cmd, payload) in [
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "grubbs", "alpha": "0.01" })),
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "grubbs", "iterative": "true" })),
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "rout", "q_percent": "5" })),
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "one_sample_t", "hypothetical": "10" })),
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "power", "alpha": "0.05", "target_power": 0.8, "effect_size": 0.5 })),
            ("transform.run", json!({ "source_sheet_id": "d-xy", "kind": "prune_rows", "every_k_rows": "2" })),
            ("transform.run", json!({ "source_sheet_id": "d-xy", "kind": "prune_rows", "average_window": "yes" })),
            ("transform.run", json!({ "source_sheet_id": "d-xy", "kind": "simulate", "x_min": "-9" })),
        ] {
            let err = err_cmd(&mut session, cmd, payload.clone())?;
            assert_eq!(err.code, ErrorCode::BadInput, "expected BadInput for {payload}");
        }

        // Valid numeric types take effect rather than defaulting.
        ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "g-ok", "source_sheet_id": "d-col", "kind": "grubbs", "alpha": 0.01 }))?;
        let res = session.document().result_sheet(&SheetId::new("g-ok")).ok_or("missing g-ok")?;
        assert!(matches!(
            res.analysis.kind,
            curvebook_doc::AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha, .. }) if (alpha - 0.01).abs() < 1e-12
        ));

        // `analysis.updateParams` also rejects wrong-type shorthand params in `params`.
        let err_upd = err_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "g-ok", "params": { "alpha": "0.05" } }))?;
        assert_eq!(err_upd.code, ErrorCode::BadInput);
        Ok(())
    }
}
