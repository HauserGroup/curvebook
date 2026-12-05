#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! D1 Edge Oracle Matrix for `crates/stats` (`Wave 2 G1`).
//!
//! Covers edge-case numerical accuracy, rank-deficiency / separation stability, tie handling,
//! unbalanced/missing-cell convergence, and multiple-comparison calibration across six core
//! statistical families without duplicating `d1_reference_oracles.rs`.
//!
//! Clean-room black-box provenance (2026-11-13, extended 2026-12-03):
//! - Reference values loaded from `crates/stats/tests/oracles/edge_matrix_legacy_r452.json`
//!   (R `stats`, `nlme`, `survival`, and Welch t-test + Sidak Tamhane T2).
//! - Zero proprietary software references, zero vendor text, and no runtime R dependency.

use std::collections::HashMap;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ConfidenceLevel, CoxTieMethod, DataSheet, FactorialAnovaSpec, GlmFamily, GlmSpec, GroupedTable,
    MultipleVariablesTable, MultiplicityMethod, RepeatedMeasuresDesign, ResultCell, ResultTabKind, SubcolumnMode, SumOfSquaresType, TableArchetype,
    VariableRole,
};
use curvebook_math::DenseMatrix;
use curvebook_stats::anova::{
    FactorialAnovaTerm, FactorialObservations, KruskalWallisPMethod, fit_factorial_anova, fit_random_intercept_reml, friedman_test,
    kruskal_wallis_test, kruskal_wallis_test_with_method, run_factorial_anova, unequal_variance_one_way_anova,
};
use curvebook_stats::multiplicity::{GroupComparisonInput, compare_groups_with_procedure};
use curvebook_stats::multivariate::{LinkageMethod, hierarchical_clustering, kmeans_pp, pca_analysis};
use curvebook_stats::regression::{multiple_linear_regression, multiple_logistic_regression, multiple_poisson_regression, run_glm_analysis};
use curvebook_stats::survival::{CoxPhResult, CoxSubject, cox_ph_regression};
use curvebook_testkit::metrics::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn load_edge_oracles() -> CaseFile {
    CaseFile::from_json_str("edge_matrix_legacy_r452.json", include_str!("../oracles/edge_matrix_legacy_r452.json")).unwrap()
}

fn unbalanced_3way_fixture() -> FactorialObservations {
    let counts = [
        // C1 (k=0): (A1, B1..B3), (A2, B1..B3)
        (0_usize, 0_usize, 0_usize, &[12.1, 13.4][..]),
        (0, 1, 0, &[18.2, 17.5, 19.1, 16.8][..]),
        (0, 2, 0, &[24.0][..]),
        (1, 0, 0, &[9.2, 10.1, 8.7, 9.8][..]),
        (1, 1, 0, &[14.2][..]),
        (1, 2, 0, &[19.5, 20.2, 18.8, 21.0, 19.9, 20.4][..]),
        // C2 (k=1): (A1, B1..B3), (A2, B1..B3)
        (0, 0, 1, &[14.8, 15.2, 13.9][..]),
        (0, 1, 1, &[22.1, 21.4, 23.0, 20.8, 22.7][..]),
        (0, 2, 1, &[28.5, 29.1][..]),
        (1, 0, 1, &[11.4, 12.0][..]),
        (1, 1, 1, &[17.6][..]),
        (1, 2, 1, &[25.2, 24.8, 26.1][..]),
    ];

    let mut rows = Vec::new();
    for (a, b, c, ys) in counts {
        for &y in ys {
            rows.push((vec![a, b, c], y));
        }
    }

    FactorialObservations {
        factor_names: vec![String::from("A"), String::from("B"), String::from("C")],
        factor_levels: vec![
            vec![String::from("A1"), String::from("A2")],
            vec![String::from("B1"), String::from("B2"), String::from("B3")],
            vec![String::from("C1"), String::from("C2")],
        ],
        rows,
    }
}

fn find_term<'a>(terms: &'a [FactorialAnovaTerm], name: &str) -> &'a FactorialAnovaTerm {
    terms.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("missing ANOVA term `{name}` in {terms:?}"))
}

fn build_group_input(index: usize, label: &str, data: &[f64]) -> GroupComparisonInput {
    let n = data.len() as f64;
    let mean = data.iter().sum::<f64>() / n;
    let css: f64 = data.iter().map(|&x| (x - mean) * (x - mean)).sum();
    let sd = (css / (n - 1.0)).sqrt();
    GroupComparisonInput { index, label: label.to_owned(), n, mean, sd }
}

const RM_MISSING_ROWS: &[(usize, usize, usize, f64)] = &[
    // (subj 0..7, A: 0=Placebo, 1=Drug, B: 0=T1, 1=T2, 2=T3, y)
    (0, 0, 0, 12.4),
    (1, 0, 0, 8.1),
    (2, 0, 0, 11.0),
    (3, 0, 0, 13.5),
    (4, 0, 0, 7.7),
    (5, 0, 0, 11.5),
    (6, 0, 0, 9.1),
    (7, 0, 0, 7.5),
    (0, 0, 1, 14.2),
    (1, 0, 1, 10.0),
    (2, 0, 1, 13.4),
    (4, 0, 1, 10.2),
    (5, 0, 1, 12.8),
    (6, 0, 1, 11.5),
    (7, 0, 1, 9.5),
    (0, 0, 2, 17.1),
    (1, 0, 2, 14.2),
    (2, 0, 2, 15.9),
    (3, 0, 2, 18.5),
    (4, 0, 2, 12.6),
    (5, 0, 2, 16.5),
    (6, 0, 2, 14.1),
    (7, 0, 2, 13.1),
    (0, 1, 0, 16.8),
    (1, 1, 0, 12.7),
    (2, 1, 0, 15.7),
    (4, 1, 0, 12.6),
    (5, 1, 0, 15.4),
    (6, 1, 0, 14.0),
    (7, 1, 0, 11.4),
    (0, 1, 1, 20.2),
    (1, 1, 1, 16.0),
    (2, 1, 1, 18.6),
    (3, 1, 1, 20.3),
    (4, 1, 1, 15.8),
    (5, 1, 1, 18.5),
    (7, 1, 1, 14.8),
    (1, 1, 2, 21.3),
    (2, 1, 2, 23.1),
    (3, 1, 2, 26.0),
    (4, 1, 2, 20.2),
    (5, 1, 2, 23.8),
    (6, 1, 2, 21.6),
    (7, 1, 2, 20.2),
];

fn heavily_tied_cox_subjects() -> Vec<CoxSubject> {
    let times = [
        2.0, 2.0, 2.0, 2.0, 2.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0, 8.0, 8.0, 8.0, 8.0, 12.0, 12.0, 12.0, 12.0, 12.0, 15.0, 15.0, 15.0, 20.0, 20.0, 20.0,
        20.0, 20.0,
    ];
    let events = [
        true, true, true, true, false, true, true, true, true, true, false, true, true, true, true, true, true, true, false, false, true, true,
        false, false, false, false, false, false,
    ];
    let x1 =
        [1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let x2 =
        [3.2, 2.8, 1.9, 2.5, 1.1, 2.9, 2.4, 3.1, 1.7, 2.0, 0.9, 1.8, 2.6, 1.2, 2.1, 1.4, 1.5, 2.3, 0.8, 1.0, 1.3, 2.0, 0.7, 0.5, 0.6, 0.4, 0.9, 1.1];
    (0..times.len()).map(|i| CoxSubject { time: times[i], event: events[i], x: vec![x1[i], x2[i]] }).collect()
}

fn assert_cox_residuals_valid(tag: &str, fit: &CoxPhResult) {
    assert_eq!(fit.global_schoenfeld_df, 2.0);
    assert!(fit.global_schoenfeld_chi2.is_finite() && fit.global_schoenfeld_chi2 >= 0.0);
    assert!(fit.global_schoenfeld_p > 0.15, "{tag} global Schoenfeld p={}", fit.global_schoenfeld_p);
    for cov in &fit.covariates {
        assert!((-1.0..=1.0).contains(&cov.schoenfeld_rho), "{tag} rho={}", cov.schoenfeld_rho);
        assert!(cov.schoenfeld_p > 0.15, "{tag} cov {} PH p={}", cov.name, cov.schoenfeld_p);
    }
    let m_sum: f64 = fit.martingale_residuals.iter().sum();
    assert_approx_eq(m_sum, 0.0, 1e-9, 1e-9, &format!("{tag} sum martingale residuals == 0"));
    assert!(fit.deviance_residuals.iter().all(|v| v.is_finite()));
}

fn unequal_n_groups() -> [GroupComparisonInput; 4] {
    let g1 = [10.2, 11.8, 9.5];
    let g2: Vec<f64> = (0..45).map(|i| 14.0 + 0.1 * (i as f64)).collect();
    let g3 = [22.1, 18.4, 25.6, 20.0, 24.3, 19.2, 23.0];
    let g4: Vec<f64> = (0..60).map(|i| 30.0 + 0.1 * (i as f64)).collect();
    [build_group_input(0, "G1", &g1), build_group_input(1, "G2", &g2), build_group_input(2, "G3", &g3), build_group_input(3, "G4", &g4)]
}

#[test]
fn edge_01a_unbalanced_three_way_type_iii_vs_type_i_and_r_reference() {
    let oracles = load_edge_oracles();
    let data = unbalanced_3way_fixture();
    let res_iii = fit_factorial_anova(&data, 3, SumOfSquaresType::TypeIII).unwrap();
    assert!(res_iii.unbalanced, "severe cell-size range 1..6 must flag unbalanced=true");
    assert_eq!(res_iii.total_n, 34);

    let term_names = ["A", "B", "C", "A × B", "A × C", "B × C", "A × B × C"];
    let t3_df: Vec<f64> = term_names.iter().map(|n| find_term(&res_iii.terms, n).df).collect();
    let t3_ss: Vec<f64> = term_names.iter().map(|n| find_term(&res_iii.terms, n).ss).collect();
    let t3_f: Vec<f64> = term_names.iter().map(|n| find_term(&res_iii.terms, n).f_statistic.unwrap()).collect();
    let t3_p: Vec<f64> = term_names.iter().map(|n| find_term(&res_iii.terms, n).p_value.unwrap()).collect();

    let res_i = fit_factorial_anova(&data, 3, SumOfSquaresType::TypeI).unwrap();
    let t1_ss: Vec<f64> = term_names.iter().map(|n| find_term(&res_i.terms, n).ss).collect();
    let t1_f: Vec<f64> = term_names.iter().map(|n| find_term(&res_i.terms, n).f_statistic.unwrap()).collect();

    oracles.assert_case(
        "edge_01a_unbalanced_3way_type3_and_type1",
        &[
            ("ss_residual", res_iii.ss_residual.into()),
            ("df_residual", res_iii.df_residual.into()),
            ("ms_residual", res_iii.ms_residual.into()),
            ("t3_df", t3_df.into()),
            ("t3_ss", t3_ss.clone().into()),
            ("t3_f", t3_f.into()),
            ("t3_p", t3_p.into()),
            ("t1_ss", t1_ss.clone().into()),
            ("t1_f", t1_f.into()),
        ],
    );
    let type_i_ss_sum: f64 = t1_ss.iter().sum();
    let type_iii_ss_sum: f64 = t3_ss.iter().sum();
    assert_approx_eq(type_i_ss_sum, res_i.ss_total - res_i.ss_residual, 1e-9, 1e-10, "Type I SS partition");
    assert!((type_iii_ss_sum - (res_iii.ss_total - res_iii.ss_residual)).abs() > 100.0);
}

#[test]
fn edge_01b_three_way_additive_and_weighted_contrast_invariance() {
    let oracles = load_edge_oracles();
    // Additive 3-way model + balanced vs cell-weighted design invariance checks.
    let data = unbalanced_3way_fixture();
    let add_iii = fit_factorial_anova(&data, 1, SumOfSquaresType::TypeIII).unwrap();

    let cell_means = [
        (0_usize, 0_usize, 0_usize, [10.0, 11.0]),
        (0, 0, 1, [12.0, 13.0]),
        (0, 1, 0, [14.0, 15.0]),
        (0, 1, 1, [16.0, 17.0]),
        (1, 0, 0, [20.0, 21.0]),
        (1, 0, 1, [22.0, 23.0]),
        (1, 1, 0, [24.0, 25.0]),
        (1, 1, 1, [26.0, 27.0]),
    ];
    let mut bal_rows = Vec::new();
    for (a, b, c, ys) in cell_means {
        for &y in &ys {
            bal_rows.push((vec![a, b, c], y));
        }
    }
    let bal_obs = FactorialObservations {
        factor_names: vec![String::from("A"), String::from("B"), String::from("C")],
        factor_levels: vec![
            vec![String::from("A1"), String::from("A2")],
            vec![String::from("B1"), String::from("B2")],
            vec![String::from("C1"), String::from("C2")],
        ],
        rows: bal_rows.clone(),
    };
    let bal_i = fit_factorial_anova(&bal_obs, 3, SumOfSquaresType::TypeI).unwrap();
    let bal_iii = fit_factorial_anova(&bal_obs, 3, SumOfSquaresType::TypeIII).unwrap();
    assert!(!bal_i.unbalanced);
    for (t1, t3) in bal_i.terms.iter().zip(&bal_iii.terms) {
        assert_approx_eq(t1.ss, t3.ss, 1e-11, 1e-11, &format!("balanced {} Type I == III", t1.name));
    }

    let skewed_cells = [
        (0_usize, 0_usize, 0_usize, &[10.0, 10.2][..]),
        (0, 1, 0, &[12.0, 12.2][..]),
        (0, 0, 1, &[14.0, 14.2][..]),
        (0, 1, 1, &[16.0, 16.2][..]),
        (1, 0, 0, &[11.0, 11.2][..]),
        (1, 1, 0, &[25.0, 25.2, 25.1, 24.9][..]),
        (1, 0, 1, &[15.0, 15.2][..]),
        (1, 1, 1, &[29.0, 29.2, 29.1, 28.9, 29.0, 29.3][..]),
    ];
    let mut skewed_rows = Vec::new();
    for (a, b, c, ys) in skewed_cells {
        for &y in ys {
            skewed_rows.push((vec![a, b, c], y));
        }
    }
    let skewed_obs = FactorialObservations { factor_names: bal_obs.factor_names, factor_levels: bal_obs.factor_levels, rows: skewed_rows };
    let sk_i = fit_factorial_anova(&skewed_obs, 3, SumOfSquaresType::TypeI).unwrap();
    let sk_iii = fit_factorial_anova(&skewed_obs, 3, SumOfSquaresType::TypeIII).unwrap();
    assert!(sk_i.unbalanced);
    let sk_i_a = find_term(&sk_i.terms, "A").ss;
    let sk_iii_a = find_term(&sk_iii.terms, "A").ss;
    oracles.assert_case(
        "edge_01b_three_way_additive_and_skewed",
        &[
            ("add_sse", add_iii.ss_residual.into()),
            ("add_df", add_iii.df_residual.into()),
            ("add_a_ss", find_term(&add_iii.terms, "A").ss.into()),
            ("add_b_ss", find_term(&add_iii.terms, "B").ss.into()),
            ("add_c_ss", find_term(&add_iii.terms, "C").ss.into()),
            ("skewed_t1_a_ss", sk_i_a.into()),
            ("skewed_t3_a_ss", sk_iii_a.into()),
        ],
    );
    assert!((sk_i_a - sk_iii_a).abs() > 300.0);
}

#[test]
fn edge_02a_missing_replicate_rm_reml_satterthwaite_kr_vs_nlme() {
    let oracles = load_edge_oracles();
    let mut x_data = Vec::with_capacity(RM_MISSING_ROWS.len() * 6);
    let mut y_vec = Vec::with_capacity(RM_MISSING_ROWS.len());
    let mut cluster_ids = Vec::with_capacity(RM_MISSING_ROWS.len());
    for &(subj, a, b, y) in RM_MISSING_ROWS {
        let ca = if a == 0 { 1.0 } else { -1.0 };
        let (cb1, cb2) = match b {
            0 => (1.0, 0.0),
            1 => (0.0, 1.0),
            _ => (-1.0, -1.0),
        };
        x_data.extend_from_slice(&[1.0, ca, cb1, cb2, ca * cb1, ca * cb2]);
        y_vec.push(y);
        cluster_ids.push(subj);
    }

    let x_mat = DenseMatrix::from_row_major(RM_MISSING_ROWS.len(), 6, x_data).unwrap();
    let reml = fit_random_intercept_reml(&x_mat, &y_vec, &cluster_ids, &[("A", 1, 1), ("B", 2, 2), ("A × B", 4, 2)]).unwrap();
    assert!(reml.lrt_random_chi2 > 50.0 && reml.lrt_random_p < 1e-10);
    for (name, term) in ["A", "B", "A × B"].iter().zip(&reml.fixed_terms) {
        assert_eq!(term.name, *name);
        assert!(term.p_value.unwrap() < 1e-10);
    }
    oracles.assert_case(
        "edge_02a_rm_reml_missing_cells",
        &[
            ("sigma2_random", reml.sigma2_random.into()),
            ("sigma2_error", reml.sigma2_error.into()),
            ("icc", reml.icc.into()),
            ("reml_log_lik", reml.reml_log_lik.into()),
            ("f_kr", reml.fixed_terms.iter().map(|t| t.f_statistic.unwrap()).collect::<Vec<_>>().into()),
            ("nu_sat", reml.satterthwaite_df.clone().into()),
            ("nu_kr", reml.kenward_roger_df.clone().into()),
        ],
    );
}

#[test]
fn edge_02b_grouped_rm_missing_cell_fallback_and_sparse_cluster_reml() {
    let oracles = load_edge_oracles();
    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(8), 2, 3).unwrap();
    grouped.row_factor_title = String::from("Timepoint");
    grouped.column_factor_title = String::from("Treatment");
    grouped.row_titles = vec![String::from("T1"), String::from("T2"), String::from("T3")];
    grouped.data_sets[0].title = String::from("Placebo");
    grouped.data_sets[1].title = String::from("Drug");
    for &(subj, col, row, y) in RM_MISSING_ROWS {
        grouped.data_sets[col].cells[row][subj] = Cell::number(y);
    }

    let ds_id = curvebook_doc::SheetId::new("g-rm-miss");
    let mut sheet = DataSheet::new(ds_id.clone(), "RM Missing Cells", TableArchetype::Grouped(grouped)).unwrap();
    sheet.id = ds_id.clone();

    let fac_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        fit_reml_on_missing: true,
        compute_effect_sizes: true,
        ..FactorialAnovaSpec::default()
    };
    let spec = AnalysisSpec::new("an-rm-miss", ds_id, AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap();
    let res_sheet = run_factorial_anova(&sheet, &spec, &fac_spec).unwrap();

    let scalar_map: HashMap<&str, f64> = res_sheet.scalars.iter().map(|s| (s.key.as_str(), s.value)).collect();
    assert!(
        res_sheet
            .tabs
            .iter()
            .any(|t| t.title == "Mixed-effects REML variance components" && t.kind == ResultTabKind::ParametersAndConfidenceIntervals)
    );
    assert!(res_sheet.checklist.iter().any(|c| c.assumption.contains("REML") && c.explanation.contains("instead of listwise deletion")));

    let sparse_clusters = [0, 0, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 4, 4, 4];
    let sparse_x_vals: Vec<f64> = sparse_clusters.iter().enumerate().flat_map(|(i, _)| [1.0, if i % 2 == 0 { 1.0 } else { -1.0 }]).collect();
    let cluster_off = [3.1, -2.4, 0.8, 1.5, -3.0];
    let sparse_y: Vec<f64> = sparse_clusters
        .iter()
        .enumerate()
        .map(|(i, &c)| 10.0 + cluster_off[c] + (if i % 2 == 0 { 2.5 } else { -2.5 }) + 0.1 * ((i % 3) as f64 - 1.0))
        .collect();
    let sparse_x = DenseMatrix::from_row_major(sparse_clusters.len(), 2, sparse_x_vals).unwrap();
    let sparse_reml = fit_random_intercept_reml(&sparse_x, &sparse_y, &sparse_clusters, &[("Cond", 1, 1)]).unwrap();
    oracles.assert_case(
        "edge_02b_grouped_rm_4stratum_and_sparse_reml",
        &[
            ("s2_s", scalar_map["REML sigma^2 (subject)"].into()),
            ("s2_sr", scalar_map["REML sigma^2 (subject × Timepoint)"].into()),
            ("s2_sc", scalar_map["REML sigma^2 (subject × Treatment)"].into()),
            ("s2_e", scalar_map["REML sigma^2 (residual)"].into()),
            ("icc", scalar_map["REML ICC"].into()),
            ("log_lik", scalar_map["REML log-likelihood"].into()),
            ("sparse_s2_u", sparse_reml.sigma2_random.into()),
            ("sparse_s2_e", sparse_reml.sigma2_error.into()),
            ("sparse_f_kr", sparse_reml.fixed_terms[0].f_statistic.unwrap().into()),
            ("sparse_nu_sat", sparse_reml.satterthwaite_df[0].into()),
            ("sparse_nu_kr", sparse_reml.kenward_roger_df[0].into()),
        ],
    );
}

#[test]
fn edge_03_heavily_tied_cox_ph_breslow_vs_efron_and_schoenfeld_diagnostics() {
    let oracles = load_edge_oracles();
    let subjects = heavily_tied_cox_subjects();
    let names = vec![String::from("x1"), String::from("x2")];
    let bres = cox_ph_regression(&subjects, &names, CoxTieMethod::Breslow, ConfidenceLevel::DEFAULT_95).unwrap();
    let efrn = cox_ph_regression(&subjects, &names, CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95).unwrap();
    let exct = cox_ph_regression(&subjects, &names, CoxTieMethod::Exact, ConfidenceLevel::DEFAULT_95).unwrap();

    assert!(bres.converged && efrn.converged && exct.converged);
    assert_eq!((bres.n_subjects, bres.n_events), (28, 18));

    assert!((efrn.covariates[0].beta - bres.covariates[0].beta).abs() > 0.45);
    assert!((efrn.covariates[1].beta - bres.covariates[1].beta).abs() > 0.55);
    assert!((exct.covariates[0].beta - efrn.covariates[0].beta).abs() > 1.0);
    assert!((exct.covariates[1].beta - efrn.covariates[1].beta).abs() > 1.5);
    assert!(efrn.likelihood_ratio_chi2 > bres.likelihood_ratio_chi2 + 7.0);
    assert!(exct.likelihood_ratio_chi2 > efrn.likelihood_ratio_chi2 + 2.5);

    assert_cox_residuals_valid("Breslow", &bres);
    assert_cox_residuals_valid("Efron", &efrn);
    assert_eq!(exct.global_schoenfeld_df, 2.0);
    assert!(exct.global_schoenfeld_chi2.is_finite() && exct.global_schoenfeld_chi2 >= 0.0);
    assert!(exct.global_schoenfeld_p > 0.10, "Exact global Schoenfeld p={}", exct.global_schoenfeld_p);
    let m_sum_ex: f64 = exct.martingale_residuals.iter().sum();
    assert_approx_eq(m_sum_ex, 0.0, 1e-9, 1e-9, "Exact sum martingale residuals == 0");
    assert!(exct.deviance_residuals.iter().all(|v| v.is_finite()));

    let t_hi = [2.0, 2.0, 2.0, 2.0, 5.0, 5.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 15.0, 15.0];
    let e_hi = [true, false, true, false, true, false, true, true, true, true, true, true, true, true, false, false];
    let x_hi = [0.4, 3.1, 2.5, -1.2, -0.5, 1.8, 1.1, 0.9, 1.4, 0.2, -0.3, 0.7, 1.6, 0.5, 0.8, 1.0];
    let comp_subjects: Vec<CoxSubject> = (0..t_hi.len()).map(|i| CoxSubject { time: t_hi[i], event: e_hi[i], x: vec![x_hi[i]] }).collect();
    let comp_res = cox_ph_regression(&comp_subjects, &[String::from("x")], CoxTieMethod::Exact, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(comp_res.converged);

    let t_span = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0];
    let e_span = [true, true, true, false, true, true, false, true, true, false, true, false];
    let x_span_120 = [500.0, 480.0, 0.5, 2.0, 0.2, 0.8, 1.2, -0.5, -1.0, 0.1, -1.5, -0.2];
    let subj_120: Vec<CoxSubject> = (0..12).map(|i| CoxSubject { time: t_span[i], event: e_span[i], x: vec![x_span_120[i]] }).collect();
    for tie in [CoxTieMethod::Breslow, CoxTieMethod::Efron, CoxTieMethod::Exact] {
        let fit_120 = cox_ph_regression(&subj_120, &[String::from("x")], tie, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!(fit_120.converged, "{tie:?} large-span (lp_span ~ 123) must converge");
        oracles.assert_assertion("edge_03_heavily_tied_cox_ph", "span120_beta", fit_120.covariates[0].beta);
        oracles.assert_assertion("edge_03_heavily_tied_cox_ph", "span120_se", fit_120.covariates[0].se);
        oracles.assert_assertion("edge_03_heavily_tied_cox_ph", "span120_ll", fit_120.log_lik_model);
        assert!(fit_120.global_schoenfeld_p.is_finite());
        assert_approx_eq(fit_120.martingale_residuals.iter().sum(), 0.0, 1e-9, 1e-9, "large-span martingale sum == 0");
    }

    let fit_120_b = cox_ph_regression(&subj_120, &[String::from("x")], CoxTieMethod::Breslow, ConfidenceLevel::DEFAULT_95).unwrap();
    oracles.assert_case(
        "edge_03_heavily_tied_cox_ph",
        &[
            ("bres_beta0", bres.covariates[0].beta.into()),
            ("bres_se0", bres.covariates[0].se.into()),
            ("bres_hr0", bres.covariates[0].hazard_ratio.into()),
            ("bres_beta1", bres.covariates[1].beta.into()),
            ("bres_se1", bres.covariates[1].se.into()),
            ("bres_hr1", bres.covariates[1].hazard_ratio.into()),
            ("bres_ll0", bres.log_lik_null.into()),
            ("bres_ll", bres.log_lik_model.into()),
            ("bres_lr", bres.likelihood_ratio_chi2.into()),
            ("bres_wald", bres.wald_chi2.into()),
            ("bres_score", bres.score_chi2.into()),
            ("bres_cindex", bres.concordance.unwrap().into()),
            ("efrn_beta0", efrn.covariates[0].beta.into()),
            ("efrn_se0", efrn.covariates[0].se.into()),
            ("efrn_hr0", efrn.covariates[0].hazard_ratio.into()),
            ("efrn_beta1", efrn.covariates[1].beta.into()),
            ("efrn_se1", efrn.covariates[1].se.into()),
            ("efrn_hr1", efrn.covariates[1].hazard_ratio.into()),
            ("efrn_ll0", efrn.log_lik_null.into()),
            ("efrn_ll", efrn.log_lik_model.into()),
            ("efrn_lr", efrn.likelihood_ratio_chi2.into()),
            ("efrn_wald", efrn.wald_chi2.into()),
            ("efrn_score", efrn.score_chi2.into()),
            ("efrn_cindex", efrn.concordance.unwrap().into()),
            ("exct_beta0", exct.covariates[0].beta.into()),
            ("exct_se0", exct.covariates[0].se.into()),
            ("exct_hr0", exct.covariates[0].hazard_ratio.into()),
            ("exct_beta1", exct.covariates[1].beta.into()),
            ("exct_se1", exct.covariates[1].se.into()),
            ("exct_hr1", exct.covariates[1].hazard_ratio.into()),
            ("exct_ll0", exct.log_lik_null.into()),
            ("exct_ll", exct.log_lik_model.into()),
            ("exct_lr", exct.likelihood_ratio_chi2.into()),
            ("exct_wald", exct.wald_chi2.into()),
            ("exct_score", exct.score_chi2.into()),
            ("exct_cindex", exct.concordance.unwrap().into()),
            ("comp_ll0", comp_res.log_lik_null.into()),
            ("comp_ll", comp_res.log_lik_model.into()),
            ("comp_beta", comp_res.covariates[0].beta.into()),
            ("comp_se", comp_res.covariates[0].se.into()),
            ("comp_wald", comp_res.wald_chi2.into()),
            ("comp_score", comp_res.score_chi2.into()),
            ("span120_beta", fit_120_b.covariates[0].beta.into()),
            ("span120_se", fit_120_b.covariates[0].se.into()),
            ("span120_ll", fit_120_b.log_lik_model.into()),
        ],
    );

    let x_span_huge = [50_000.0, 48_000.0, 0.5, 2.0, 0.2, 0.8, 1.2, -0.5, -1.0, 0.1, -1.5, -0.2];
    let subj_huge: Vec<CoxSubject> = (0..12).map(|i| CoxSubject { time: t_span[i], event: e_span[i], x: vec![x_span_huge[i]] }).collect();
    let fit_huge = cox_ph_regression(&subj_huge, &[String::from("x")], CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(fit_huge.converged, "non-separated early outlier cohort (lp_span > 10000) must converge without underflow");
    assert!(fit_huge.covariates[0].se.is_finite() && fit_huge.covariates[0].se > 0.0);
    assert_approx_eq(fit_huge.martingale_residuals.iter().sum(), 0.0, 1e-9, 1e-9, "huge-span martingale sum == 0");
}

#[test]
fn edge_04a_logistic_separation_and_multicollinear_vif() {
    let oracles = load_edge_oracles();
    let x1_glm = [0.5, 1.0, 1.2, 1.8, 2.1, 2.5, 2.9, 3.2, 3.5, 3.9, 4.2, 4.8];
    let x2_glm = [2.0, 1.8, 2.2, 1.5, 1.9, 1.1, 1.4, 0.8, 1.2, 0.5, 0.9, 0.4];
    let y_bin = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let x_log = DenseMatrix::from_row_major(12, 3, (0..12).flat_map(|i| [1.0, x1_glm[i], x2_glm[i]]).collect()).unwrap();
    let log_res = multiple_logistic_regression(
        &x_log,
        &y_bin,
        &[String::from("Intercept"), String::from("x1"), String::from("x2")],
        true,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert!(log_res.converged && !log_res.separation_detected);

    let x_comp_vals = [0.1, 0.4, 0.8, 1.1, 1.5, 2.4, 2.9, 3.3, 3.7, 4.1];
    let y_comp = [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let x_comp = DenseMatrix::from_row_major(10, 2, x_comp_vals.iter().flat_map(|&x| [1.0, x]).collect()).unwrap();
    let sep_comp =
        multiple_logistic_regression(&x_comp, &y_comp, &[String::from("Intercept"), String::from("x")], false, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(sep_comp.separation_detected);
    assert!(sep_comp.terms.iter().all(|t| t.beta.is_finite() && t.se.is_finite()));
    assert!(sep_comp.predicted_probs[..5].iter().all(|&p| p < 0.15));
    assert!(sep_comp.predicted_probs[5..].iter().all(|&p| p > 0.85));

    let x_quasi_vals = [0.5, 1.0, 1.5, 2.0, 2.0, 2.0, 2.5, 3.0, 3.5, 4.0];
    let y_quasi = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let x_quasi = DenseMatrix::from_row_major(10, 2, x_quasi_vals.iter().flat_map(|&x| [1.0, x]).collect()).unwrap();
    let sep_quasi =
        multiple_logistic_regression(&x_quasi, &y_quasi, &[String::from("Intercept"), String::from("x")], false, ConfidenceLevel::DEFAULT_95)
            .unwrap();
    assert!(sep_quasi.terms[1].beta > 2.0 && sep_quasi.terms[1].beta.is_finite());
    assert!(sep_quasi.deviance_residual < sep_quasi.deviance_null);

    let z1 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let z2 = [2.1, 1.5, 3.2, 2.8, 4.1, 3.9, 5.2, 4.8, 6.1, 5.9];
    let noise_z = [0.01, -0.02, 0.015, -0.01, 0.02, -0.015, 0.01, -0.02, 0.01, -0.005];
    let err_y = [0.1, -0.2, 0.15, -0.1, 0.05, 0.2, -0.15, 0.1, -0.05, 0.0];
    let z3: Vec<f64> = (0..10).map(|i| 2.0 * z1[i] - z2[i] + noise_z[i]).collect();
    let y_vif: Vec<f64> = (0..10).map(|i| 3.0 + 1.5 * z1[i] - 0.8 * z2[i] + 0.5 * z3[i] + err_y[i]).collect();
    let x_vif = DenseMatrix::from_row_major(10, 4, (0..10).flat_map(|i| [1.0, z1[i], z2[i], z3[i]]).collect()).unwrap();
    let mlr = multiple_linear_regression(
        &x_vif,
        &y_vif,
        &[String::from("Intercept"), String::from("z1"), String::from("z2"), String::from("z3")],
        true,
        true,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert_eq!(mlr.rank, 4);
    oracles.assert_case(
        "edge_04a_logistic_and_near_collinear_vif",
        &[
            ("logit_b0", log_res.terms[0].beta.into()),
            ("logit_b1", log_res.terms[1].beta.into()),
            ("logit_b2", log_res.terms[2].beta.into()),
            ("logit_dev_null", log_res.deviance_null.into()),
            ("logit_dev_res", log_res.deviance_residual.into()),
            ("logit_aic", log_res.aic.into()),
            ("logit_vif", log_res.terms[1].vif.unwrap().into()),
            ("near_collinear_bz1", mlr.terms[1].estimate.into()),
            ("vif_z1", mlr.terms[1].vif.unwrap().into()),
            ("vif_z2", mlr.terms[2].vif.unwrap().into()),
            ("vif_z3", mlr.terms[3].vif.unwrap().into()),
        ],
    );

    let x_exact = DenseMatrix::from_row_major(10, 4, (0..10).flat_map(|i| [1.0, z1[i], z2[i], 2.0 * z1[i] - z2[i]]).collect()).unwrap();
    let mlr_alias = multiple_linear_regression(
        &x_exact,
        &y_vif,
        &[String::from("Intercept"), String::from("z1"), String::from("z2"), String::from("z3_exact")],
        true,
        true,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert_eq!(mlr_alias.rank, 3);
    assert!(mlr_alias.aliased_columns.iter().any(|&a| a));
}

#[test]
fn edge_04b_poisson_exposure_scaling_overdispersion_and_sheet_dispatch() {
    let oracles = load_edge_oracles();
    let dose = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5];
    let grp = [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let cnt = [2.0, 4.0, 8.0, 11.0, 9.0, 14.0, 24.0, 31.0, 22.0, 45.0];
    let x_p = DenseMatrix::from_row_major(10, 3, (0..10).flat_map(|i| [1.0, dose[i], grp[i]]).collect()).unwrap();
    let p_res = multiple_poisson_regression(
        &x_p,
        &cnt,
        &[String::from("Intercept"), String::from("dose"), String::from("grp")],
        false,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert!(p_res.converged);

    let cnt_4x: Vec<f64> = cnt.iter().map(|&c| 4.0 * c).collect();
    let p_scaled = multiple_poisson_regression(
        &x_p,
        &cnt_4x,
        &[String::from("Intercept"), String::from("dose"), String::from("grp")],
        false,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert_approx_eq(p_scaled.terms[0].beta - p_res.terms[0].beta, 4.0_f64.ln(), 1e-8, 1e-8, "exposure shift ln(4)");
    assert_approx_eq(p_scaled.terms[1].beta, p_res.terms[1].beta, 1e-8, 1e-8, "exposure slope invariance");

    let exposure = [1.0_f64, 2.0, 1.5, 3.0, 1.2, 2.5, 2.0, 4.0, 1.8, 3.5];
    let x_pe = DenseMatrix::from_row_major(10, 4, (0..10).flat_map(|i| [1.0, dose[i], grp[i], exposure[i].ln()]).collect()).unwrap();
    let p_exp = multiple_poisson_regression(
        &x_pe,
        &cnt,
        &[String::from("Intercept"), String::from("dose"), String::from("grp"), String::from("log_exp")],
        true,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();

    let cnt_od = [0.0, 1.0, 18.0, 2.0, 0.0, 27.0, 4.0, 62.0, 1.0, 95.0];
    let p_od = multiple_poisson_regression(
        &x_p,
        &cnt_od,
        &[String::from("Intercept"), String::from("dose"), String::from("grp")],
        false,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();

    let mut mv = MultipleVariablesTable::new(4, 10).unwrap();
    mv.variables[2].lock_role(VariableRole::Categorical);
    for i in 0..10 {
        mv.variables[0].cells[i] = Cell::number(cnt[i]);
        mv.variables[1].cells[i] = Cell::number(dose[i]);
        mv.variables[2].cells[i] = Cell::text(if grp[i] > 0.5 { "B_Active" } else { "A_Ctrl" });
        mv.variables[3].cells[i] = Cell::number(exposure[i].ln());
    }
    let sid = curvebook_doc::SheetId::new("mv-glm-edge");
    let mut ds = DataSheet::new(sid.clone(), "GLM Edge Table", TableArchetype::MultipleVariables(mv)).unwrap();
    ds.id = sid.clone();
    let glm_spec = GlmSpec {
        family: GlmFamily::Poisson,
        response_column: 0,
        predictor_columns: vec![1, 2, 3],
        reference_levels: vec![(2, String::from("A_Ctrl"))],
        compute_vif: true,
        ..Default::default()
    };
    let aspec = AnalysisSpec::new("an-glm-edge", sid, AnalysisKind::GeneralizedLinearModel(glm_spec.clone())).unwrap();
    let rsheet = run_glm_analysis(&ds, &aspec, &glm_spec).unwrap();
    let tab = rsheet.tabs.iter().find(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals).unwrap();
    assert_eq!(tab.rows.len(), 4);
    let ResultCell::Number { value: sheet_b_dose, .. } = tab.rows[1][0] else {
        panic!("expected numeric dose beta cell");
    };
    oracles.assert_case(
        "edge_04b_poisson_exposure_and_overdispersion",
        &[
            ("b0", p_res.terms[0].beta.into()),
            ("b_dose", p_res.terms[1].beta.into()),
            ("b_grp", p_res.terms[2].beta.into()),
            ("dev_null", p_res.deviance_null.into()),
            ("dev_res", p_res.deviance_residual.into()),
            ("aic", p_res.aic.into()),
            ("dispersion", p_res.dispersion_pearson.into()),
            ("exp_b_dose", p_exp.terms[1].beta.into()),
            ("exp_b_logexp", p_exp.terms[3].beta.into()),
            ("exp_aic", p_exp.aic.into()),
            ("od_dev_res", p_od.deviance_residual.into()),
            ("od_dispersion", p_od.dispersion_pearson.into()),
            ("sheet_exp_b_dose", sheet_b_dose.into()),
        ],
    );
}

#[test]
fn edge_05_pca_horn_parallel_kmeans_and_ward_clustering_recovery() {
    let oracles = load_edge_oracles();
    #[rustfmt::skip]
    let rows15 = [
        [2.5, 2.4, 1.0, 1.1], [0.5, 0.7, 3.0, 2.9], [2.2, 2.9, 1.2, 1.0], [1.9, 2.2, 0.9, 1.3],
        [3.1, 3.0, 0.5, 0.4], [2.3, 2.7, 1.4, 1.5], [2.0, 1.6, 1.1, 0.8], [1.0, 1.1, 2.8, 3.1],
        [1.5, 1.6, 2.2, 2.0], [1.1, 0.9, 2.5, 2.6], [0.4, 0.6, 3.4, 3.2], [2.8, 2.6, 0.7, 0.9],
        [0.7, 0.8, 3.1, 2.8], [2.4, 2.5, 1.3, 1.2], [1.2, 1.0, 2.7, 2.9],
    ];
    let mat15 = DenseMatrix::from_row_major(15, 4, rows15.iter().flatten().copied().collect()).unwrap();
    let vlabels = vec![String::from("V1"), String::from("V2"), String::from("V3"), String::from("V4")];

    let pca_cor = pca_analysis(&mat15, &vlabels, true, None).unwrap();
    let pca_cor_pc1_abs: Vec<f64> = (0..4).map(|j| pca_cor.loadings[j][0].abs()).collect();
    assert_approx_eq(pca_cor.cumulative_proportion[3], 1.0, 1e-12, 1e-12, "PCA cum var == 1");
    assert_eq!(pca_cor.kaiser_components, 1);

    let pca_cov = pca_analysis(&mat15, &vlabels, false, None).unwrap();

    #[rustfmt::skip]
    let rows30 = [
        [-2.725808, -2.708910, -3.273447,  0.078423, -0.098725, -0.108140],
        [-2.864054, -2.507918, -2.921270,  0.348392,  0.479964,  0.268410],
        [-2.437365, -2.282989, -2.604148,  1.100899,  1.264381,  1.366686],
        [-2.156383, -2.438830, -2.209806,  1.564926,  1.308263,  1.407641],
        [-1.992877, -2.025278, -2.413358,  1.113254,  1.526020,  1.412940],
        [-1.903973, -2.260653, -1.794659,  0.938340,  1.204147,  1.011135],
        [-1.404761, -1.849826, -1.782915,  0.429742,  0.716282,  0.764713],
        [-1.559844, -1.629269, -1.442065, -0.233113, -0.150121, -0.038790],
        [-0.973073, -1.706084, -1.266302, -0.552611, -0.602317, -0.662409],
        [-1.219244, -0.986074, -1.104002, -0.976770, -0.851014, -0.880715],
        [-0.762958, -0.734868, -1.248176, -1.215341, -1.124974, -1.552502],
        [-0.366662, -0.648220, -0.840378, -1.337126, -1.448246, -1.836148],
        [-0.883365, -0.242775, -0.471196, -1.560393, -1.202422, -1.398219],
        [-0.426620, -0.374479, -0.551998, -0.558755, -0.601976, -1.051171],
        [-0.151610, -0.348711, -0.229659, -0.462707, -0.006091, -0.229398],
        [ 0.252135,  0.161618,  0.237293,  0.350455,  0.074639,  0.633885],
        [ 0.314012,  0.066859,  0.514929,  0.844000,  0.803090,  0.780085],
        [ 0.074301,  0.683228,  0.688653,  1.335281,  1.442734,  1.521791],
        [ 0.335898,  0.489719,  0.645185,  1.583715,  1.255725,  1.638771],
        [ 1.287955,  0.907197,  0.819596,  1.479366,  1.228005,  1.696510],
        [ 1.145373,  1.057684,  1.550719,  1.102393,  0.869696,  1.092295],
        [ 1.020496,  1.066474,  1.502032,  0.590222,  0.179831,  0.723034],
        [ 1.506529,  1.774233,  1.667455, -0.155817, -0.343752, -0.470277],
        [ 1.950000,  1.821515,  1.825905, -0.756933, -0.844906, -0.428374],
        [ 2.261787,  1.935204,  1.816301, -1.442719, -1.372573, -1.085830],
        [ 1.987637,  2.181579,  2.390299, -1.411879, -1.303708, -1.536664],
        [ 2.231501,  2.452902,  2.446326, -1.389234, -1.603789, -1.752171],
        [ 2.157358,  2.507976,  2.683961, -0.430451, -1.326074, -1.004651],
        [ 2.843134,  2.050267,  3.144985, -0.716050, -0.634679, -0.482080],
        [ 2.872001,  2.856977,  3.364355,  0.227451, -0.411274,  0.098729],
    ];
    let mat30 = DenseMatrix::from_row_major(30, 6, rows30.iter().flatten().copied().collect()).unwrap();
    let vlabels6 =
        vec![String::from("F1_A"), String::from("F1_B"), String::from("F1_C"), String::from("F2_A"), String::from("F2_B"), String::from("F2_C")];
    let horn_a = pca_analysis(&mat30, &vlabels6, true, Some(2026)).unwrap();
    let horn_b = pca_analysis(&mat30, &vlabels6, true, Some(2026)).unwrap();
    assert_eq!(horn_a.kaiser_components, 2);
    assert_eq!(horn_a.parallel_analysis_components, Some(2));
    assert_eq!(horn_a.parallel_analysis_thresholds, horn_b.parallel_analysis_thresholds);

    let pts = vec![
        vec![0.0, 0.0],
        vec![0.2, 0.1],
        vec![-0.1, 0.2],
        vec![10.0, 0.0],
        vec![10.2, -0.1],
        vec![9.9, 0.2],
        vec![0.0, 10.0],
        vec![0.1, 10.2],
        vec![-0.2, 9.8],
    ];
    let km = kmeans_pp(&pts, 3, 7).unwrap();
    assert!(km.mean_silhouette > 0.95);
    assert!(km.assignments[0] == km.assignments[1] && km.assignments[1] == km.assignments[2]);
    assert!(km.assignments[3] == km.assignments[4] && km.assignments[4] == km.assignments[5]);
    assert!(km.assignments[6] == km.assignments[7] && km.assignments[7] == km.assignments[8]);
    assert!(km.assignments[0] != km.assignments[3] && km.assignments[0] != km.assignments[6] && km.assignments[3] != km.assignments[6]);

    let merges = hierarchical_clustering(&pts, LinkageMethod::WardD2).unwrap();
    assert_eq!(merges.len(), 8);
    oracles.assert_case(
        "edge_05_pca_horn_and_ward_d2",
        &[
            ("pca_cor_eig", pca_cor.eigenvalues.clone().into()),
            ("pca_cor_pc1_abs", pca_cor_pc1_abs.into()),
            ("pca_cov_eig", pca_cov.eigenvalues.clone().into()),
            ("horn_eig0", horn_a.eigenvalues[0].into()),
            ("horn_eig1", horn_a.eigenvalues[1].into()),
            ("ward_d2_heights", merges.iter().map(|m| m.distance).collect::<Vec<_>>().into()),
        ],
    );
}

#[test]
fn edge_06a_extreme_unequal_n_welch_games_howell_and_dunnett_t3() {
    let oracles = load_edge_oracles();
    let groups = unequal_n_groups();
    let uv = unequal_variance_one_way_anova(&groups).unwrap();
    let gh = compare_groups_with_procedure(&groups, 0.0, 0.0, MultiplicityMethod::GamesHowell.into(), 0.05, true).unwrap();
    let t3 = compare_groups_with_procedure(&groups, 0.0, 0.0, MultiplicityMethod::DunnettT3.into(), 0.05, true).unwrap();
    for (row_t3, row_gh) in t3.iter().zip(&gh) {
        if row_gh.adjusted_p_or_q > 1e-12 {
            assert!(row_t3.adjusted_p_or_q > row_gh.adjusted_p_or_q);
        }
        assert!(row_t3.ci.is_some());
    }
    let t2 = compare_groups_with_procedure(&groups, 0.0, 0.0, MultiplicityMethod::TamhaneT2.into(), 0.05, true).unwrap();
    assert_eq!(t2.len(), 6);
    assert!(t2.iter().all(|r| r.ci.is_some()));

    oracles.assert_case(
        "edge_06a_unequal_n_welch_bf_gh_t3_t2",
        &[
            ("welch_w", uv.welch_w.into()),
            ("welch_df1", uv.welch_df1.into()),
            ("welch_df2", uv.welch_df2.into()),
            ("welch_p", uv.welch_p.into()),
            ("bf_f_star", uv.brown_forsythe_f_star.into()),
            ("bf_df2", uv.brown_forsythe_df2.into()),
            ("bf_p", uv.brown_forsythe_p.into()),
            ("gh_diff", gh.iter().map(|r| r.mean_diff).collect::<Vec<_>>().into()),
            ("gh_se", gh.iter().map(|r| r.se_diff).collect::<Vec<_>>().into()),
            ("gh_df", gh.iter().map(|r| r.df).collect::<Vec<_>>().into()),
            ("gh_q", gh.iter().map(|r| r.statistic).collect::<Vec<_>>().into()),
            ("gh_p", gh.iter().map(|r| r.adjusted_p_or_q).collect::<Vec<_>>().into()),
            ("t3_p", t3.iter().map(|r| r.adjusted_p_or_q).collect::<Vec<_>>().into()),
            ("t2_p", t2.iter().map(|r| r.adjusted_p_or_q).collect::<Vec<_>>().into()),
        ],
    );
}

#[test]
fn edge_06b_extreme_tied_rank_kruskal_wallis_and_friedman() {
    let oracles = load_edge_oracles();
    let kw1 = [1.0, 1.0, 1.0, 2.0, 2.0];
    let kw2 = [1.0, 2.0, 2.0, 2.0, 3.0];
    let kw3 = [2.0, 2.0, 3.0, 3.0, 3.0];
    let kw4 = [3.0, 3.0, 3.0, 3.0, 2.0];
    let kw_asymp = kruskal_wallis_test_with_method(&[&kw1, &kw2, &kw3, &kw4], KruskalWallisPMethod::Asymptotic).unwrap();
    assert!(!kw_asymp.exact_p_used);
    assert_approx_eq(kw_asymp.df, 3.0, 1e-12, 1e-12, "Tied KW df");
    assert_approx_eq(kw_asymp.tie_correction, 1.0 - 1068.0 / 7980.0, 1e-12, 1e-12, "Tied KW tie factor");
    let kw_exact = kruskal_wallis_test(&[&kw1, &kw2, &kw3, &kw4]).unwrap();
    assert!(kw_exact.exact_p_used, "default Auto uses exact meet-in-the-middle permutation at (5,5,5,5)");

    let blocks = vec![
        vec![1.0, 1.0, 2.0, 3.0],
        vec![2.0, 2.0, 2.0, 4.0],
        vec![1.0, 3.0, 3.0, 3.0],
        vec![2.0, 2.0, 4.0, 4.0],
        vec![1.0, 1.0, 1.0, 3.0],
        vec![2.0, 3.0, 3.0, 5.0],
    ];
    let fr = friedman_test(&blocks).unwrap();
    assert_approx_eq(fr.df, 3.0, 1e-12, 1e-12, "Tied Friedman df");
    oracles.assert_case(
        "edge_06b_tied_kw_and_friedman",
        &[
            ("kw_h", kw_asymp.h_statistic.into()),
            ("kw_asymp_p", kw_asymp.p_value.into()),
            ("kw_exact_p", kw_exact.p_value.into()),
            ("fr_q", fr.q_statistic.into()),
            ("fr_p", fr.p_value.into()),
            ("fr_w", fr.kendalls_w.into()),
        ],
    );
}

#[test]
fn edge_07_large_span_baptista_pike_or_ci() {
    use curvebook_stats::categorical::baptista_pike_or_ci;

    let oracles = load_edge_oracles();
    let (lo_span, hi_span) = baptista_pike_or_ci(50_000, 150_000, 150_000, 50_000, ConfidenceLevel::DEFAULT_95).unwrap();
    let (lo_flip, hi_flip) = baptista_pike_or_ci(150_000, 50_000, 50_000, 150_000, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx_eq(lo_span * hi_flip, 1.0, 1e-9, 1e-9, "BP span>100k symmetry lo");
    assert_approx_eq(hi_span * lo_flip, 1.0, 1e-9, 1e-9, "BP span>100k symmetry hi");

    // Large total > 5_000_000 & span > 100_000: [[1e6, 3e6], [2e6, 12e6]] (OR = 2.0).
    let (lo_lg, hi_lg) = baptista_pike_or_ci(1_000_000, 3_000_000, 2_000_000, 12_000_000, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(lo_lg < 2.0 && 2.0 < hi_lg);
    oracles.assert_case("edge_07_large_span_baptista_pike", &[("lo", lo_lg.into()), ("hi", hi_lg.into())]);
}

#[test]
fn edge_08_kw_untied_4x5_asymptotic_fallback_and_result_sheet_exact_p_disclosure() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, OneWayAnovaSpec, OneWayMethod, ResultCell, SheetId,
        TableArchetype,
    };
    use curvebook_stats::run_analysis;

    // N1-2: Untied 4 x 5 has C(20, 10) / 2 = 92_378 distinct splits > KW_EXACT_KGE4_MAX_SPLITS (50_000)
    // and must fall back immediately to asymptotic chi-square(3) without stalling.
    let g1 = [1.0, 5.0, 9.0, 13.0, 17.0];
    let g2 = [2.0, 6.0, 10.0, 14.0, 18.0];
    let g3 = [3.0, 7.0, 11.0, 15.0, 19.0];
    let g4 = [4.0, 8.0, 12.0, 16.0, 20.0];
    let kw_auto = kruskal_wallis_test(&[&g1, &g2, &g3, &g4]).unwrap();
    let kw_asymp = kruskal_wallis_test_with_method(&[&g1, &g2, &g3, &g4], KruskalWallisPMethod::Asymptotic).unwrap();
    assert!(!kw_auto.exact_p_used, "N1-2 untied 4x5 must fall back to asymptotic chi2(3)");
    assert_approx_eq(kw_auto.p_value, kw_asymp.p_value, 1e-14, 1e-14, "untied 4x5 matches asymptotic chi2(3)");

    // W3-7 / N1-3: Kruskal-Wallis ResultSheet discloses `Exact P used` on the result tab, footnote, and checklist
    // for both exact (small k=3) and asymptotic (untied 4x5) runs.
    let run_kw_sheet = |cols: &[&[f64]]| {
        let max_len = cols.iter().map(|c| c.len()).max().unwrap_or(0);
        let mut ct = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols.len(), max_len).unwrap();
        for (ci, data) in cols.iter().enumerate() {
            ct.data_sets[ci].title = format!("G{}", ci + 1);
            for (ri, &v) in data.iter().enumerate() {
                ct.data_sets[ci].cells[ri][0] = Cell::number(v);
            }
        }
        let ds = DataSheet::new(SheetId::new("kw-sh"), "KW", TableArchetype::Column(ct)).unwrap();
        let spec = AnalysisSpec::new(
            SheetId::new("res-kw"),
            ds.id.clone(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..OneWayAnovaSpec::default() }),
        )
        .unwrap();
        run_analysis(&ds, &spec).unwrap()
    };

    let rs_exact = run_kw_sheet(&[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], &[7.0, 8.0, 9.0]]);
    let tab_e = rs_exact.tabs.iter().find(|t| t.id == "kruskal-wallis").unwrap();
    assert_eq!(tab_e.column_headers.last().map(String::as_str), Some("Exact P used"));
    assert_eq!(tab_e.rows[0].last(), Some(&ResultCell::Boolean(true)));
    assert!(tab_e.footnotes.iter().any(|f| f.contains("exact conditional permutation")));
    assert!(
        rs_exact
            .checklist
            .iter()
            .any(|c| c.assumption == "Rank-based omnibus test" && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("exact P = true")))
    );

    let rs_asymp = run_kw_sheet(&[&g1, &g2, &g3, &g4]);
    let tab_a = rs_asymp.tabs.iter().find(|t| t.id == "kruskal-wallis").unwrap();
    assert_eq!(tab_a.rows[0].last(), Some(&ResultCell::Boolean(false)));
    assert!(tab_a.footnotes.iter().any(|f| f.contains("asymptotic chi-square")));
    assert!(
        rs_asymp
            .checklist
            .iter()
            .any(|c| c.assumption == "Rank-based omnibus test" && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("exact P = false")))
    );
}
