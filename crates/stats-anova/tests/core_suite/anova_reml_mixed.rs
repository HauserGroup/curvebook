//! REML mixed-effects, unstructured covariance, compound-symmetry, Satterthwaite & Kenward-Roger,
//! split-plot, nested, and repeated-measures ANOVA D1 oracle tests.

use crate::common::{cluster_g_matrix, find_term, nested_sheet};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ConfidenceLevel, DataSheet, FactorialAnovaSpec, GroupedTable, MultiplicityMethod, MultiplicitySpec,
    NestedAnalysisSpec, RepeatedMeasuresDesign, ResultCell, SheetId, SubcolumnMode, SumOfSquaresType, TableArchetype,
};
use curvebook_math::linalg::DenseMatrix;
use curvebook_stats_anova::{
    FactorialObservations, RmSphericityCorrection, compute_anova_effect_sizes, compute_anova_effect_sizes_for_n, fit_factorial_anova,
    fit_multi_vc_reml, fit_random_intercept_reml, fit_rm_two_way_anova, fit_rm_two_way_anova_with_sphericity, fit_rm_two_way_split_plot_anova,
    kruskal_wallis_test, run_factorial_anova, run_nested_analysis, variance_homogeneity_tests,
};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;
use std::sync::LazyLock;

static LEGACY_R452: LazyLock<CaseFile> = LazyLock::new(|| {
    CaseFile::from_json_str("crates/stats/tests/oracles/mixed_reml.json", include_str!("../../../stats/tests/oracles/mixed_reml.json"))
        .expect("valid mixed_reml.json")
});

// ============================================================================
// R3.5 #1: Genuine REML Satterthwaite (1946) / Fai & Cornelius (1996) + Kenward & Roger (1997)
// ============================================================================

#[test]
fn r35_1a_reml_random_intercept_satterthwaite_and_kenward_roger_oracle() {
    // D1 Provenance: R 4.5.2 + exact Kenward & Roger (1997, Biometrics 53:983-997) and
    // Fai & Cornelius (1996, J. Stat. Comput. Simul. 54:363-378) equations on unbalanced 1-RI design
    // (18 observations in 7 unequal clusters sizes [1, 5, 2, 1, 4, 3, 2], contr.sum 3-level group + covariate).
    let c_id = [0, 1, 1, 1, 1, 1, 2, 2, 3, 4, 4, 4, 4, 5, 5, 5, 6, 6];
    let grp = [0, 0, 0, 1, 1, 2, 1, 2, 0, 1, 1, 2, 2, 0, 2, 2, 0, 1];
    let x_cov = [-1.2, 0.3, 1.1, -0.8, 0.5, 1.4, -0.4, 0.9, 0.0, -1.1, 0.2, 0.8, -0.3, 1.3, -0.7, 0.4, -0.9, 0.6];
    let y_unb = [10.5, 11.2, 12.1, 8.3, 9.6, 13.8, 12.9, 16.4, 7.1, 10.2, 11.5, 14.9, 13.2, 15.1, 14.8, 16.2, 9.0, 10.4];

    let mut x_raw = Vec::with_capacity(y_unb.len() * 4);
    for i in 0..y_unb.len() {
        let (g1, g2) = match grp[i] {
            0 => (1.0, 0.0),
            1 => (0.0, 1.0),
            _ => (-1.0, -1.0),
        };
        x_raw.extend_from_slice(&[1.0, g1, g2, x_cov[i]]);
    }
    let x_mat = DenseMatrix::from_row_major(y_unb.len(), 4, x_raw).unwrap();
    let reml = fit_random_intercept_reml(&x_mat, &y_unb, &c_id, &[("grp", 1, 2), ("x_cov", 3, 1)]).unwrap();

    LEGACY_R452.assert_case(
        "reml_1ri_unbalanced_kr_sat",
        &[
            ("sigma2_random", reml.sigma2_random.into()),
            ("sigma2_error", reml.sigma2_error.into()),
            ("grp_f_kr", reml.fixed_terms[0].f_statistic.unwrap().into()),
            ("grp_nu_sat", reml.satterthwaite_df[0].into()),
            ("grp_nu_kr", reml.kenward_roger_df[0].into()),
            ("grp_p_kr", reml.fixed_terms[0].p_value.unwrap().into()),
            ("xcov_f_kr", reml.fixed_terms[1].f_statistic.unwrap().into()),
            ("xcov_nu_sat", reml.satterthwaite_df[1].into()),
            ("xcov_nu_kr", reml.kenward_roger_df[1].into()),
            ("xcov_p_kr", reml.fixed_terms[1].p_value.unwrap().into()),
        ],
    );

    // Boundary tau_hat == 0 case (5 balanced clusters x 4 obs, within-cluster orthogonal covariate):
    // full 2x2 REML information matrix accounts for joint estimation of (sigma2_u, sigma2_e), giving
    // exact within-cluster residual df = c*(m - 1) - 1 = 14.0 instead of n - p = 18.0!
    let c_b: Vec<usize> = (0..5).flat_map(|c| std::iter::repeat_n(c, 4)).collect();
    let x_b: Vec<f64> = (0..5).flat_map(|_| [-1.0, 1.0, -1.0, 1.0]).collect();
    let mut y_b: Vec<f64> = (0..20).map(|i| 10.0 + 2.0 * x_b[i] + [0.5, -0.5, -0.5, 0.5][i % 4]).collect();
    for (i, d) in [0.05, -0.05, 0.05, -0.05].into_iter().enumerate() {
        y_b[i] += d;
    }
    let xb_mat = DenseMatrix::from_row_major(20, 2, x_b.iter().flat_map(|&xv| [1.0, xv]).collect()).unwrap();
    let bnd = fit_random_intercept_reml(&xb_mat, &y_b, &c_b, &[("x_b", 1, 1)]).unwrap();
    assert!(bnd.sigma2_random <= 1e-9, "boundary variance must be zero, got {}", bnd.sigma2_random);
    LEGACY_R452.assert_case(
        "reml_1ri_boundary_tau_zero",
        &[
            ("sigma2_error", bnd.sigma2_error.into()),
            ("f_kr", bnd.fixed_terms[0].f_statistic.unwrap().into()),
            ("nu_sat", bnd.satterthwaite_df[0].into()),
            ("nu_kr", bnd.kenward_roger_df[0].into()),
        ],
    );
}
#[test]
fn r35_1b_rm_two_way_reml_fallback_4_stratum_and_boundary_oracle() {
    // D1 Provenance: R 4.5.2 + KR97 on 8-subject 2x3 missing-cell RM design with 4 random strata:
    // y ~ A * B + (1 | subj) + (1 | subj:A) + (1 | subj:B) + eps, 44 / 48 observations.
    let rm_missing_rows: &[(usize, usize, usize, f64)] = &[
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

    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(8), 2, 3).unwrap();
    grouped.row_factor_title = String::from("Timepoint");
    grouped.column_factor_title = String::from("Treatment");
    grouped.row_titles = vec![String::from("T1"), String::from("T2"), String::from("T3")];
    grouped.data_sets[0].title = String::from("Placebo");
    grouped.data_sets[1].title = String::from("Drug");
    for &(subj, col, row, y) in rm_missing_rows {
        grouped.data_sets[col].cells[row][subj] = Cell::number(y);
    }

    let ds_id = SheetId::new("g-r35-reml4");
    let mut sheet = DataSheet::new(ds_id.clone(), "RM Missing 4-Stratum", TableArchetype::Grouped(grouped)).unwrap();
    sheet.id = ds_id.clone();

    let fac_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        fit_reml_on_missing: true,
        compute_effect_sizes: true,
        ..FactorialAnovaSpec::default()
    };
    let spec = AnalysisSpec::new("an-r35-reml4", ds_id, AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap();
    let res = run_factorial_anova(&sheet, &spec, &fac_spec).unwrap();

    let scalar = |key: &str| res.scalars.iter().find(|s| s.key == key).map(|s| s.value).unwrap();
    LEGACY_R452.assert_case(
        "rm_two_way_reml_4_stratum_missing",
        &[
            ("sigma2_subject", scalar("REML sigma^2 (subject)").into()),
            ("sigma2_subject_timepoint", scalar("REML sigma^2 (subject × Timepoint)").into()),
            ("sigma2_subject_treatment", scalar("REML sigma^2 (subject × Treatment)").into()),
            ("sigma2_residual", scalar("REML sigma^2 (residual)").into()),
            ("reml_log_lik", scalar("REML log-likelihood").into()),
            ("timepoint_f", scalar("Timepoint: F").into()),
            ("timepoint_sat_df", scalar("Timepoint: Satterthwaite df").into()),
            ("timepoint_kr_df", scalar("Timepoint: Kenward-Roger df").into()),
            ("timepoint_p", scalar("Timepoint: P").into()),
            ("treatment_f", scalar("Treatment: F").into()),
            ("treatment_sat_df", scalar("Treatment: Satterthwaite df").into()),
            ("treatment_kr_df", scalar("Treatment: Kenward-Roger df").into()),
            ("treatment_p", scalar("Treatment: P").into()),
            ("interaction_f", scalar("Timepoint × Treatment: F").into()),
            ("interaction_sat_df", scalar("Timepoint × Treatment: Satterthwaite df").into()),
            ("interaction_kr_df", scalar("Timepoint × Treatment: Kenward-Roger df").into()),
            ("interaction_p", scalar("Timepoint × Treatment: P").into()),
        ],
    );

    // 4-stratum boundary test where sigma^2_{S x row} converges to 0 on the boundary.
    let s_eff = [-2.1, 1.8, -0.5, 2.4, -1.7, 0.9, -0.2, -0.6];
    let sc_eff = [[0.4, -0.4], [-0.3, 0.3], [0.5, -0.5], [-0.2, 0.2], [0.1, -0.1], [-0.4, 0.4], [0.2, -0.2], [-0.3, 0.3]];
    let row_eff = [0.0, 2.5, 5.0];
    let col_eff = [0.0, 3.0];
    let n_bnd = rm_missing_rows.len();
    let mut x_bnd = Vec::with_capacity(n_bnd * 6);
    let mut y_bnd = Vec::with_capacity(n_bnd);
    let mut s_ids = Vec::with_capacity(n_bnd);
    let mut sr_ids = Vec::with_capacity(n_bnd);
    let mut sc_ids = Vec::with_capacity(n_bnd);
    for (idx, &(s, col, row, _)) in rm_missing_rows.iter().enumerate() {
        let (r1, r2) = match row {
            0 => (1.0, 0.0),
            1 => (0.0, 1.0),
            _ => (-1.0, -1.0),
        };
        let c1 = if col == 0 { 1.0 } else { -1.0 };
        x_bnd.extend_from_slice(&[1.0, r1, r2, c1, r1 * c1, r2 * c1]);
        let y_val = 10.0
            + s_eff[s]
            + row_eff[row]
            + col_eff[col]
            + sc_eff[s][col]
            + 0.4 * (row as f64) * (col as f64)
            + 0.25 * (((idx + 1) as f64) * 1.7).sin();
        y_bnd.push(y_val);
        s_ids.push(s);
        sr_ids.push(s * 3 + row);
        sc_ids.push(s * 2 + col);
    }
    let xb_mat = DenseMatrix::from_row_major(n_bnd, 6, x_bnd).unwrap();
    let (gs, cs) = cluster_g_matrix(&s_ids);
    let (gsr, csr) = cluster_g_matrix(&sr_ids);
    let (gsc, csc) = cluster_g_matrix(&sc_ids);
    let mres = fit_multi_vc_reml(
        &xb_mat,
        &y_bnd,
        &[("S", gs, cs), ("S×row", gsr, csr), ("S×col", gsc, csc)],
        &[("row", 1, 2), ("col", 3, 1), ("row×col", 4, 2)],
    )
    .unwrap();
    assert!(mres.variance_components[1].1 <= 1e-6, "S×row variance should hit zero boundary, got {}", mres.variance_components[1].1);
    LEGACY_R452.assert_case(
        "multi_vc_reml_4_stratum_boundary",
        &[
            ("sigma2_error", mres.sigma2_error.into()),
            ("sigma2_s", mres.variance_components[0].1.into()),
            ("sigma2_sc", mres.variance_components[2].1.into()),
            ("row_f", mres.fixed_terms[0].f_statistic.unwrap().into()),
            ("row_sat_df", mres.satterthwaite_df[0].into()),
            ("row_kr_df", mres.kenward_roger_df[0].into()),
            ("col_f", mres.fixed_terms[1].f_statistic.unwrap().into()),
            ("col_kr_df", mres.kenward_roger_df[1].into()),
        ],
    );
}
// ============================================================================
// R3.5 #2: Nested ANOVA Post-hoc Uses Group-Mean Variance (Not Pooled / n_rep)
// ============================================================================

#[test]
fn r35_2_nested_posthoc_uses_hierarchical_group_mean_variance_oracle() {
    // D1 Provenance: R 4.5.2 + Sokal & Rohlf / Montgomery hierarchical group-mean variance
    // Var(mean_g) = sigma_u^2 * sum_j(n_{gj}^2) / N_g^2 + sigma_e^2 / N_g on balanced AND unbalanced nested tables.
    let sheet = nested_sheet(
        "n-posthoc",
        &[
            ("G1", &[&[10.1, 10.3, 9.8, 10.0, 10.2], &[14.2, 14.5, 13.9, 14.1, 14.3], &[8.4, 8.6, 8.1, 8.5, 8.3], &[19.1, 19.3, 18.8, 19.0, 19.2]]),
            (
                "G2",
                &[&[15.2, 15.5, 14.9, 15.1, 15.4], &[18.1, 18.4, 17.9, 18.2, 18.0], &[12.3, 12.6, 12.1, 12.4, 12.2], &[21.4, 21.7, 21.1, 21.5, 21.3]],
            ),
            (
                "G3",
                &[&[22.1, 22.4, 21.8, 22.0, 22.3], &[26.2, 26.5, 25.9, 26.1, 26.4], &[19.5, 19.8, 19.2, 19.6, 19.4], &[31.0, 31.3, 30.8, 31.1, 31.2]],
            ),
        ],
    );
    let nest_spec = |method| NestedAnalysisSpec {
        two_group_t_test: false,
        multiplicity: MultiplicitySpec { method, threshold: 0.05, report_confidence_intervals: true, control_column: None, selected_pairs: None },
        ..NestedAnalysisSpec::default()
    };
    let tuk_spec = nest_spec(MultiplicityMethod::TukeyHsd);
    let res = run_nested_analysis(
        &sheet,
        &AnalysisSpec::new("an-nest-tuk", sheet.id.clone(), AnalysisKind::NestedComparison(tuk_spec.clone())).unwrap(),
        &tuk_spec,
    )
    .unwrap();

    assert_eq!(res.pairwise_comparisons.len(), 3);
    let bal_p: Vec<f64> = res.pairwise_comparisons.iter().map(|c| c.raw_p_or_q).collect();
    LEGACY_R452.assert_case("nested_posthoc_balanced_tukey", &[("p_tukey", bal_p.into())]);

    // Unbalanced nested table: 3 groups with (4, 3, 5) biological subclusters and varying technical replicates (2..5).
    let sheet_unb = nested_sheet(
        "n-unb-post",
        &[
            ("U1", &[&[10.1, 10.3, 9.8], &[14.2, 14.5, 13.9, 14.1], &[8.4, 8.6], &[19.1, 19.3, 18.8, 19.0, 19.2]]),
            ("U2", &[&[15.2, 15.5, 14.9, 15.1], &[18.1, 18.4, 17.9], &[12.3, 12.6, 12.1]]),
            ("U3", &[&[22.1, 22.4], &[26.2, 26.5, 25.9, 26.1], &[19.5, 19.8, 19.2], &[31.0, 31.3, 30.8], &[24.0, 24.2, 23.9, 24.1]]),
        ],
    );
    let res_tuk = run_nested_analysis(
        &sheet_unb,
        &AnalysisSpec::new("an-unb-tuk", sheet_unb.id.clone(), AnalysisKind::NestedComparison(tuk_spec.clone())).unwrap(),
        &tuk_spec,
    )
    .unwrap();
    let unb_p: Vec<f64> = res_tuk.pairwise_comparisons.iter().map(|c| c.raw_p_or_q).collect();
    LEGACY_R452.assert_case("nested_posthoc_unbalanced_tukey", &[("p_tukey", unb_p.into())]);

    // Games-Howell assumes flat independent unequal-variance samples and is incompatible with nested REML (AUD-05-20).
    let gh_spec = nest_spec(MultiplicityMethod::GamesHowell);
    let err_gh = run_nested_analysis(
        &sheet_unb,
        &AnalysisSpec::new("an-unb-gh", sheet_unb.id.clone(), AnalysisKind::NestedComparison(gh_spec.clone())).unwrap(),
        &gh_spec,
    )
    .unwrap_err();
    assert!(matches!(err_gh, curvebook_stats_core::StatsError::IncompatibleAnalysisSpec { .. }), "expected IncompatibleAnalysisSpec, got {err_gh:?}");
}
// ============================================================================
// R3.5 #3: Repeated-Measures Two-Way & Split-Plot Sphericity
// ============================================================================

#[test]
fn r35_3a_two_way_rm_all_factors_sphericity_applied_and_scale_invariance() {
    // D1 Provenance: R 4.5.2 orthonormal Kronecker Helmert projections on 3x4 fully-repeated RM design (S=12)
    // checking Row, Column, and Interaction sphericity epsilons, Mauchly tests, applied GG/HF p-values,
    // `1e-8` scale invariance, and the `"rm-sphericity"` diagnostics tab in `run_factorial_anova`.
    let mut subject_data = Vec::with_capacity(12);
    for s_idx in 1..=12_usize {
        let s = s_idx as f64;
        let b_s = (s - 6.5) * 1.1;
        let r_s = [(s * 1.3).sin() * 1.1, (s * 0.8).cos() * 0.6, (s * 2.1).sin() * 0.3];
        let c_s = [(s * 0.9).sin() * 1.4, (s * 0.9 + 0.35).sin() * 1.5, (s * 1.5).cos() * 0.5, -(s * 2.3).sin() * 0.7];
        let mut mat = vec![vec![0.0_f64; 4]; 3];
        for i_idx in 1..=3_usize {
            for j_idx in 1..=4_usize {
                let h_idx = ((s_idx - 1) * 12 + (i_idx - 1) * 4 + (j_idx - 1)) as f64;
                let i = i_idx as f64;
                let j = j_idx as f64;
                let extra = if i_idx == 1 && j_idx == 1 { (s * 1.1).cos() * 1.2 } else { 0.0 };
                let int_noise = 0.4 * (h_idx * h_idx * 0.37 + i * 1.9 - j * 0.7).sin() + extra;
                mat[i_idx - 1][j_idx - 1] = 10.0 + b_s + 2.0 * i + 1.5 * j + 0.5 * i * j + r_s[i_idx - 1] + c_s[j_idx - 1] + int_noise;
            }
        }
        subject_data.push(mat);
    }

    let res_none =
        fit_rm_two_way_anova_with_sphericity(&subject_data, "Dose", "Time", RepeatedMeasuresDesign::BothFactorsMatched, RmSphericityCorrection::None)
            .unwrap();
    let res_gg = fit_rm_two_way_anova_with_sphericity(
        &subject_data,
        "Dose",
        "Time",
        RepeatedMeasuresDesign::BothFactorsMatched,
        RmSphericityCorrection::GreenhouseGeisser,
    )
    .unwrap();
    let res_hf = fit_rm_two_way_anova_with_sphericity(
        &subject_data,
        "Dose",
        "Time",
        RepeatedMeasuresDesign::BothFactorsMatched,
        RmSphericityCorrection::HuynhFeldt,
    )
    .unwrap();

    // Check all three sphericity structures, F, and uncorrected / GG / HF p-values against R 4.5.2 case file.
    let s_row = res_none.sphericities.row.as_ref().unwrap();
    let s_col = res_none.sphericities.column.as_ref().unwrap();
    let s_int = res_none.sphericities.interaction.as_ref().unwrap();

    // Scale invariance at 1e-8: multiplying all outcomes by 1e-8 must preserve W, chi2, GG, HF, and p.
    let scaled_data: Vec<Vec<Vec<f64>>> = subject_data.iter().map(|m| m.iter().map(|r| r.iter().map(|&v| v * 1e-8).collect()).collect()).collect();
    let res_scaled = fit_rm_two_way_anova_with_sphericity(
        &scaled_data,
        "Dose",
        "Time",
        RepeatedMeasuresDesign::BothFactorsMatched,
        RmSphericityCorrection::GreenhouseGeisser,
    )
    .unwrap();
    let si = res_scaled.sphericities.interaction.as_ref().unwrap();
    assert_approx_eq(si.mauchly_w, s_int.mauchly_w, 1e-10, 1e-7, "1e-8 scale invariance W");
    assert_approx_eq(si.greenhouse_geisser_eps, s_int.greenhouse_geisser_eps, 1e-10, 1e-7, "1e-8 scale invariance GG");

    let f_stats: Vec<f64> = (0..3).map(|idx| res_none.anova.terms[idx].f_statistic.unwrap()).collect();
    let p_unc: Vec<f64> = (0..3).map(|idx| res_none.anova.terms[idx].p_value.unwrap()).collect();
    let p_gg: Vec<f64> = (0..3).map(|idx| res_gg.anova.terms[idx].p_value.unwrap()).collect();
    let p_hf: Vec<f64> = (0..3).map(|idx| res_hf.anova.terms[idx].p_value.unwrap()).collect();

    LEGACY_R452.assert_case(
        "rm_two_way_3x4_sphericity",
        &[
            ("row_mauchly_w", s_row.mauchly_w.into()),
            ("row_mauchly_chi2", s_row.mauchly_chi2.into()),
            ("row_mauchly_p", s_row.mauchly_p.into()),
            ("row_gg_eps", s_row.greenhouse_geisser_eps.into()),
            ("row_hf_eps", s_row.huynh_feldt_eps.into()),
            ("col_mauchly_w", s_col.mauchly_w.into()),
            ("col_mauchly_chi2", s_col.mauchly_chi2.into()),
            ("col_mauchly_p", s_col.mauchly_p.into()),
            ("col_gg_eps", s_col.greenhouse_geisser_eps.into()),
            ("col_hf_eps", s_col.huynh_feldt_eps.into()),
            ("int_mauchly_w", s_int.mauchly_w.into()),
            ("int_mauchly_chi2", s_int.mauchly_chi2.into()),
            ("int_mauchly_p", s_int.mauchly_p.into()),
            ("int_gg_eps", s_int.greenhouse_geisser_eps.into()),
            ("int_hf_eps", s_int.huynh_feldt_eps.into()),
            ("f_stats", f_stats.into()),
            ("p_uncorrected", p_unc.into()),
            ("p_gg", p_gg.into()),
            ("p_hf", p_hf.into()),
            ("p_gg_int_scaled", res_scaled.anova.terms[2].p_value.unwrap().into()),
        ],
    );

    // Also check ResultSheet `"rm-sphericity"` tab via `run_factorial_anova`.
    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(12), 4, 3).unwrap();
    grouped.row_factor_title = String::from("Dose");
    grouped.column_factor_title = String::from("Time");
    for (s, mat) in subject_data.iter().enumerate() {
        for (i, row_vec) in mat.iter().enumerate() {
            for (j, &v) in row_vec.iter().enumerate() {
                grouped.data_sets[j].cells[i][s] = Cell::number(v);
            }
        }
    }
    let ds_id = SheetId::new("g-rm34");
    let sheet = DataSheet::new(ds_id.clone(), "RM 3x4", TableArchetype::Grouped(grouped)).unwrap();
    let fac_spec = FactorialAnovaSpec { repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched, ..Default::default() };
    let sheet_res =
        run_factorial_anova(&sheet, &AnalysisSpec::new("an-rm34", ds_id, AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap(), &fac_spec)
            .unwrap();
    let sph_tab = sheet_res.tabs.iter().find(|t| t.id == "rm-sphericity").unwrap();
    assert_eq!(sph_tab.row_labels, vec!["Dose", "Time", "Dose × Time"]);
    let tab_p_gg: Vec<f64> = (0..3)
        .map(|r_idx| match sph_tab.rows[r_idx][6] {
            ResultCell::PValue { raw, .. } => raw,
            _ => f64::NAN,
        })
        .collect();
    LEGACY_R452.assert_assertion("rm_two_way_3x4_sphericity", "p_gg", tab_p_gg);
}
#[test]
fn r35_3b_split_plot_sphericity_pooled_within_group_cov_n_minus_g_oracle() {
    // D1 Provenance: R 4.5.2 pooled within-group covariance (df_e = N - g = 18) per
    // Huynh & Feldt (1976, J. Educ. Stat. 1:69-82, p. 71) on g=2 groups x s=10 subjects/group x b=4 repeated levels.
    let g0: [[f64; 4]; 10] = [
        [10.0, 12.0, 15.0, 21.0],
        [11.0, 13.0, 14.0, 24.0],
        [9.0, 11.0, 16.0, 18.0],
        [12.0, 14.0, 15.0, 26.0],
        [10.0, 11.0, 13.0, 19.0],
        [13.0, 15.0, 17.0, 22.0],
        [11.0, 12.0, 14.0, 25.0],
        [10.0, 13.0, 16.0, 20.0],
        [12.0, 13.0, 15.0, 23.0],
        [9.0, 12.0, 14.0, 21.0],
    ];
    let g1: [[f64; 4]; 10] = [
        [14.0, 17.0, 21.0, 30.0],
        [15.0, 18.0, 22.0, 28.0],
        [13.0, 16.0, 20.0, 33.0],
        [16.0, 19.0, 23.0, 29.0],
        [14.0, 17.0, 22.0, 35.0],
        [17.0, 20.0, 24.0, 31.0],
        [15.0, 18.0, 21.0, 34.0],
        [14.0, 16.0, 20.0, 29.0],
        [16.0, 18.0, 23.0, 32.0],
        [13.0, 17.0, 21.0, 30.0],
    ];
    let mut subject_data = Vec::with_capacity(10);
    for s in 0..10 {
        subject_data.push(vec![g0[s].to_vec(), g1[s].to_vec()]);
    }

    let (_fac, sph_opt) = fit_rm_two_way_anova(&subject_data, "Group", "Time", RepeatedMeasuresDesign::ColumnFactorMatched).unwrap();
    let sph = sph_opt.unwrap();

    // Check applied GG and HF p-values on the split-plot design: between-subjects Group is unadjusted,
    // while within-subject Time and Group x Time use eps_GG / eps_HF.
    let sp_unc = fit_rm_two_way_anova_with_sphericity(
        &subject_data,
        "Group",
        "Time",
        RepeatedMeasuresDesign::ColumnFactorMatched,
        RmSphericityCorrection::None,
    )
    .unwrap();
    let sp_gg = fit_rm_two_way_anova_with_sphericity(
        &subject_data,
        "Group",
        "Time",
        RepeatedMeasuresDesign::ColumnFactorMatched,
        RmSphericityCorrection::GreenhouseGeisser,
    )
    .unwrap();
    let sp_hf = fit_rm_two_way_anova_with_sphericity(
        &subject_data,
        "Group",
        "Time",
        RepeatedMeasuresDesign::ColumnFactorMatched,
        RmSphericityCorrection::HuynhFeldt,
    )
    .unwrap();

    LEGACY_R452.assert_case(
        "split_plot_2x4_sphericity",
        &[
            ("mauchly_w", sph.mauchly_w.into()),
            ("mauchly_chi2", sph.mauchly_chi2.into()),
            ("mauchly_p", sph.mauchly_p.into()),
            ("gg_eps", sph.greenhouse_geisser_eps.into()),
            ("hf_eps", sph.huynh_feldt_eps.into()),
            ("group_p_unc", sp_unc.anova.terms[0].p_value.unwrap().into()),
            ("time_p_unc", sp_unc.anova.terms[1].p_value.unwrap().into()),
            ("time_p_gg", sp_gg.anova.terms[1].p_value.unwrap().into()),
            ("time_p_hf", sp_hf.anova.terms[1].p_value.unwrap().into()),
            ("int_p_unc", sp_unc.anova.terms[2].p_value.unwrap().into()),
            ("int_p_gg", sp_gg.anova.terms[2].p_value.unwrap().into()),
            ("int_p_hf", sp_hf.anova.terms[2].p_value.unwrap().into()),
        ],
    );
    LEGACY_R452.assert_assertion("split_plot_2x4_sphericity", "group_p_unc", sp_gg.anova.terms[0].p_value.unwrap());

    // Transpose symmetry for `RowFactorMatched` (4 rows repeated within 2 column groups).
    let mut row_matched = Vec::with_capacity(10);
    for s in 0..10 {
        let mut mat = vec![vec![0.0_f64; 2]; 4];
        for t in 0..4 {
            mat[t][0] = g0[s][t];
            mat[t][1] = g1[s][t];
        }
        row_matched.push(mat);
    }
    let rm_row = fit_rm_two_way_anova_with_sphericity(
        &row_matched,
        "Time",
        "Group",
        RepeatedMeasuresDesign::RowFactorMatched,
        RmSphericityCorrection::GreenhouseGeisser,
    )
    .unwrap();
    let sph_r = rm_row.sphericities.row.as_ref().unwrap();
    LEGACY_R452.assert_assertion("split_plot_2x4_sphericity", "gg_eps", sph_r.greenhouse_geisser_eps);
    LEGACY_R452.assert_assertion("split_plot_2x4_sphericity", "time_p_gg", rm_row.anova.terms[0].p_value.unwrap());
    LEGACY_R452.assert_assertion("split_plot_2x4_sphericity", "group_p_unc", rm_row.anova.terms[1].p_value.unwrap());
}
// ============================================================================
// R3.5 #4: ANOVA Effect Sizes (Multi-way Guard, Cohen's f = +inf, KW eps^2 = H/(N-1))
// ============================================================================

#[test]
fn r35_4_anova_effect_sizes_multiway_cohens_f_inf_and_kw_eps2() {
    // 1. Multi-way guard: when SS_effect + SS_error != SS_total, 6-arg API must NOT reuse partial-eta^2 CI
    //    for eta_squared_ci and must NOT silently assume N = df1 + df2 + 1 for partial_eta_squared_ci.
    let multi = compute_anova_effect_sizes(25.0, 60.0, 150.0, 2.0, 24.0, ConfidenceLevel::DEFAULT_95);
    assert!(multi.eta_squared_ci.is_none(), "multi-way eta_squared_ci must be None, got {:?}", multi.eta_squared_ci);
    assert!(multi.partial_eta_squared_ci.is_none(), "6-arg multi-way partial_eta_squared_ci without N must be None");

    // With explicit `total_n` (`compute_anova_effect_sizes_for_n`), Steiger (2004, Eq. 16) noncentral-F CI
    // uses true N (not `df1 + df2 + 1 = 27`), while keeping `eta_squared_ci = None` for multi-way designs.
    // D1 Provenance: R 4.5.2 (2025-10-31) `stats::pf(5.0, 2, 24, ncp = ...)` + `uniroot`
    // (`crates/stats/tests/reference/stats_extended_oracles.R`, 2026-11-27):
    //   ncp_95 = [0.333956831416, 26.719969435289], omega^2 = 0.131147540984, partial_eta^2 = 0.294117647059.
    let multi_n30 = compute_anova_effect_sizes_for_n(25.0, 60.0, 150.0, 2.0, 24.0, 30, ConfidenceLevel::DEFAULT_95);
    assert!(multi_n30.eta_squared_ci.is_none());
    let (p_lo30, p_hi30) = multi_n30.partial_eta_squared_ci.unwrap();
    let (f_lo30, f_hi30) = multi_n30.cohens_f_ci.unwrap();

    let multi_n36 = compute_anova_effect_sizes_for_n(25.0, 60.0, 150.0, 2.0, 24.0, 36, ConfidenceLevel::DEFAULT_95);
    assert!(multi_n36.eta_squared_ci.is_none());
    let (p_lo36, p_hi36) = multi_n36.partial_eta_squared_ci.unwrap();
    let (f_lo36, f_hi36) = multi_n36.cohens_f_ci.unwrap();

    LEGACY_R452.assert_case(
        "anova_effect_sizes_steiger_multiway",
        &[
            ("n30_omega_sq", multi_n30.omega_squared.into()),
            ("n30_partial_eta_sq_ci_lo", p_lo30.into()),
            ("n30_partial_eta_sq_ci_hi", p_hi30.into()),
            ("n30_cohens_f_ci_lo", f_lo30.into()),
            ("n30_cohens_f_ci_hi", f_hi30.into()),
            ("n36_omega_sq", multi_n36.omega_squared.into()),
            ("n36_partial_eta_sq_ci_lo", p_lo36.into()),
            ("n36_partial_eta_sq_ci_hi", p_hi36.into()),
            ("n36_cohens_f_ci_lo", f_lo36.into()),
            ("n36_cohens_f_ci_hi", f_hi36.into()),
        ],
    );

    // 2. Cohen's f when partial_eta^2 == 1.0 (SS_error == 0, SS_effect > 0) must be +infinity, not 0.0.
    let perfect = compute_anova_effect_sizes(40.0, 0.0, 40.0, 2.0, 15.0, ConfidenceLevel::DEFAULT_95);
    assert_approx_eq(perfect.partial_eta_squared, 1.0, 1e-12, 0.0, "perfect partial eta2");
    assert!(perfect.cohens_f.is_infinite() && perfect.cohens_f.is_sign_positive(), "expected +inf Cohen's f, got {}", perfect.cohens_f);

    // 3. Kruskal-Wallis rank epsilon-squared = H / (N - 1) (Tomczak & Tomczak 2014, Eq. 5).
    let g1 = [12.1, 14.3, 14.3, 15.0, 16.2];
    let g2 = [18.5, 19.0, 19.0, 21.4, 22.0];
    let g3 = [15.0, 16.8, 17.2, 18.5, 20.1];
    let kw = kruskal_wallis_test(&[&g1, &g2, &g3]).unwrap();
    LEGACY_R452.assert_case("kw_epsilon_squared_ties", &[("epsilon_squared", kw.epsilon_squared.into())]);
}
// ============================================================================
// R3.5 #8: Minor Fixes (Bartlett Zero-Variance, KW All-Tied, Aliased Factorial df = 0)
// ============================================================================

#[test]
fn r35_8_minor_bartlett_kw_all_tied_and_aliased_factorial_df0() {
    // 1. Bartlett: one zero-variance group + one non-zero variance group -> chi2 = +inf, p = 0.0;
    //    when ALL groups have zero variance -> chi2 = 0.0, p = 1.0.
    let zero_var = [5.0, 5.0, 5.0, 5.0];
    let pos_var = [2.0, 4.0, 6.0, 8.0];
    let vh = variance_homogeneity_tests(&[&zero_var, &pos_var]).unwrap();
    assert!(vh.bartlett_chi2.is_infinite() && vh.bartlett_chi2.is_sign_positive(), "expected +inf Bartlett chi2, got {}", vh.bartlett_chi2);
    assert_eq!(vh.bartlett_p, 0.0, "expected Bartlett p == 0.0");

    let zero_var2 = [9.0, 9.0, 9.0, 9.0];
    let vh_all_zero = variance_homogeneity_tests(&[&zero_var, &zero_var2]).unwrap();
    assert_eq!(vh_all_zero.bartlett_chi2, 0.0);
    assert_eq!(vh_all_zero.bartlett_p, 1.0);

    // 2. Kruskal-Wallis when all observations are tied -> tie_correction = 0.0 (not 1.0), H = 0.0, p = 1.0.
    let t1 = [7.0, 7.0, 7.0];
    let t2 = [7.0, 7.0, 7.0];
    let t3 = [7.0, 7.0, 7.0];
    let kw_tied = kruskal_wallis_test(&[&t1, &t2, &t3]).unwrap();
    assert_eq!(kw_tied.tie_correction, 0.0, "all-tied KW tie_correction must be 0.0, got {}", kw_tied.tie_correction);
    assert_eq!(kw_tied.h_statistic, 0.0);
    assert_eq!(kw_tied.p_value, 1.0);
    assert_eq!(kw_tied.epsilon_squared, 0.0);

    // 3a. Aliased 2x2 factorial missing cell (1, 1).
    let obs_2x2 = FactorialObservations {
        factor_names: vec![String::from("A"), String::from("B")],
        factor_levels: vec![vec![String::from("A0"), String::from("A1")], vec![String::from("B0"), String::from("B1")]],
        rows: vec![
            (vec![0, 0], 10.0),
            (vec![0, 0], 11.0),
            (vec![0, 0], 12.0),
            (vec![0, 0], 13.0),
            (vec![0, 1], 20.0),
            (vec![0, 1], 21.0),
            (vec![0, 1], 22.0),
            (vec![0, 1], 23.0),
            (vec![1, 0], 18.0),
            (vec![1, 0], 19.0),
            (vec![1, 0], 20.0),
            (vec![1, 0], 21.0),
        ],
    };
    let res_type1 = fit_factorial_anova(&obs_2x2, 2, SumOfSquaresType::TypeI).unwrap();
    let ab1 = find_term(&res_type1.terms, "A × B");
    assert_eq!(ab1.df, 0.0, "aliased A×B Type I df must be 0.0");
    assert_eq!(ab1.ss, 0.0);
    assert_eq!(ab1.ms, 0.0);
    assert!(ab1.f_statistic.is_none());
    assert!(ab1.p_value.is_none());

    let res_type3 = fit_factorial_anova(&obs_2x2, 2, SumOfSquaresType::TypeIII).unwrap();
    for term in &res_type3.terms {
        assert_eq!(term.df, 0.0, "Rank-deficient 2x2 missing-cell Type III drop1 df for {} must be 0.0", term.name);
        assert!(term.f_statistic.is_none() && term.p_value.is_none());
    }

    // 3b. Unbalanced 2x3 with missing cell (1, 2) against R `drop1(lm(y ~ A * B))` and `anova(lm(y ~ A * B))`:
    // Type III drops A to df=0 while retaining testable 1-df tests for B and A×B; Type I tests A(df=1), B(df=2), A×B(df=1).
    let obs_2x3 = FactorialObservations {
        factor_names: vec![String::from("A"), String::from("B")],
        factor_levels: vec![vec![String::from("A0"), String::from("A1")], vec![String::from("B0"), String::from("B1"), String::from("B2")]],
        rows: vec![
            (vec![0, 0], 10.0),
            (vec![0, 0], 11.0),
            (vec![0, 0], 12.0),
            (vec![0, 0], 13.0),
            (vec![0, 1], 14.0),
            (vec![0, 1], 16.0),
            (vec![0, 1], 15.0),
            (vec![0, 1], 17.0),
            (vec![0, 2], 20.0),
            (vec![0, 2], 21.0),
            (vec![0, 2], 22.0),
            (vec![0, 2], 23.0),
            (vec![1, 0], 18.0),
            (vec![1, 0], 19.0),
            (vec![1, 0], 20.0),
            (vec![1, 0], 21.0),
            (vec![1, 1], 25.0),
            (vec![1, 1], 27.0),
            (vec![1, 1], 26.0),
            (vec![1, 1], 28.0),
        ],
    };
    let r23_t3 = fit_factorial_anova(&obs_2x3, 2, SumOfSquaresType::TypeIII).unwrap();
    let t3_a = find_term(&r23_t3.terms, "A");
    assert_eq!(t3_a.df, 0.0);
    assert!(t3_a.f_statistic.is_none() && t3_a.p_value.is_none());
    let t3_b = find_term(&r23_t3.terms, "B");
    assert_eq!(t3_b.df, 1.0);
    let t3_ab = find_term(&r23_t3.terms, "A × B");
    assert_eq!(t3_ab.df, 1.0);

    let r23_t1 = fit_factorial_anova(&obs_2x3, 2, SumOfSquaresType::TypeI).unwrap();
    let t1_a = find_term(&r23_t1.terms, "A");
    assert_eq!(t1_a.df, 1.0);
    let t1_b = find_term(&r23_t1.terms, "B");
    assert_eq!(t1_b.df, 2.0);
    let t1_ab = find_term(&r23_t1.terms, "A × B");
    assert_eq!(t1_ab.df, 1.0);

    LEGACY_R452.assert_case(
        "factorial_2x3_missing_cell_type3_type1",
        &[
            ("t3_b_ss", t3_b.ss.into()),
            ("t3_b_f", t3_b.f_statistic.unwrap().into()),
            ("t3_b_p", t3_b.p_value.unwrap().into()),
            ("t3_ab_ss", t3_ab.ss.into()),
            ("t3_ab_f", t3_ab.f_statistic.unwrap().into()),
            ("t3_ab_p", t3_ab.p_value.unwrap().into()),
            ("t1_a_ss", t1_a.ss.into()),
            ("t1_a_f", t1_a.f_statistic.unwrap().into()),
            ("t1_b_ss", t1_b.ss.into()),
            ("t1_b_f", t1_b.f_statistic.unwrap().into()),
            ("t1_ab_ss", t1_ab.ss.into()),
        ],
    );
}
// ============================================================================
// Issue #73: Unbalanced-Group-Size Split-Plot RM Two-Way ANOVA & Additive Model
// ============================================================================

#[test]
fn issue_73_unbalanced_split_plot_rm_two_way_type3_sphericity_and_additive_oracle() {
    // D1 Provenance: R 4.5.2 multivariate Type III linear model (`lm(Y ~ G)` with `contr.sum`
    // and orthonormal Helmert within-subject contrasts; Maxwell, Delaney & Kelley 2017, Ch. 12;
    // Greenhouse & Geisser 1959; Huynh & Feldt 1976; Lecoutre 1991) on G = 3 unequal between-subject
    // groups n = [4, 6, 5] (N = 15, df_subj = 12) x W = 4 complete within-subject levels (df_err = 36).
    let g0: Vec<Vec<f64>> =
        vec![vec![10.2, 12.8, 16.5, 22.1], vec![11.4, 13.5, 15.9, 25.0], vec![9.1, 11.2, 17.4, 19.3], vec![12.7, 14.9, 16.2, 26.4]];
    let g1: Vec<Vec<f64>> = vec![
        vec![14.1, 17.5, 22.0, 31.2],
        vec![15.3, 18.2, 23.1, 29.4],
        vec![13.0, 16.1, 20.8, 34.5],
        vec![16.4, 19.3, 24.0, 30.1],
        vec![14.6, 17.8, 22.5, 35.8],
        vec![17.2, 20.4, 24.9, 32.0],
    ];
    let g2: Vec<Vec<f64>> = vec![
        vec![18.5, 20.1, 22.4, 26.8],
        vec![19.2, 21.3, 23.0, 27.5],
        vec![17.6, 19.4, 21.8, 25.2],
        vec![20.1, 22.0, 24.5, 29.1],
        vec![18.9, 20.8, 22.9, 26.4],
    ];
    let groups = vec![g0, g1, g2];

    let unc = fit_rm_two_way_split_plot_anova(
        &groups,
        ["Group", "Time"],
        RepeatedMeasuresDesign::ColumnFactorMatched,
        SumOfSquaresType::TypeIII,
        true,
        RmSphericityCorrection::None,
    )
    .unwrap();
    let gg = fit_rm_two_way_split_plot_anova(
        &groups,
        ["Group", "Time"],
        RepeatedMeasuresDesign::ColumnFactorMatched,
        SumOfSquaresType::TypeIII,
        true,
        RmSphericityCorrection::GreenhouseGeisser,
    )
    .unwrap();
    let hf = fit_rm_two_way_split_plot_anova(
        &groups,
        ["Group", "Time"],
        RepeatedMeasuresDesign::ColumnFactorMatched,
        SumOfSquaresType::TypeIII,
        true,
        RmSphericityCorrection::HuynhFeldt,
    )
    .unwrap();

    // Verify exact Type III SS, F, residual MS, and sphericity (Mauchly, GG, Lecoutre HF).
    assert!(unc.anova.unbalanced);
    let sph = unc.sphericities.column.as_ref().unwrap();

    // Scale invariance at 1e-8.
    let scaled: Vec<Vec<Vec<f64>>> = groups.iter().map(|g| g.iter().map(|s| s.iter().map(|&v| v * 1e-8).collect()).collect()).collect();
    let gg_sc = fit_rm_two_way_split_plot_anova(
        &scaled,
        ["Group", "Time"],
        RepeatedMeasuresDesign::ColumnFactorMatched,
        SumOfSquaresType::TypeIII,
        true,
        RmSphericityCorrection::GreenhouseGeisser,
    )
    .unwrap();
    assert_approx_eq(gg_sc.anova.terms[1].f_statistic.unwrap(), gg.anova.terms[1].f_statistic.unwrap(), 1e-7, 1e-7, "1e-8 scale F_W");
    assert_approx_eq(gg_sc.sphericities.column.as_ref().unwrap().greenhouse_geisser_eps, sph.greenhouse_geisser_eps, 1e-9, 1e-9, "1e-8 scale GG");
    assert_approx_eq(gg_sc.anova.terms[2].p_value.unwrap(), gg.anova.terms[2].p_value.unwrap(), 1e-8, 1e-4, "1e-8 scale P_GW_gg");

    // Additive model (include_interaction = false) pools SS_GW into residual: df_err = (N-1)*(W-1) = 42.
    let add = fit_rm_two_way_split_plot_anova(
        &groups,
        ["Group", "Time"],
        RepeatedMeasuresDesign::ColumnFactorMatched,
        SumOfSquaresType::TypeIII,
        false,
        RmSphericityCorrection::None,
    )
    .unwrap();
    assert_eq!(add.anova.terms.len(), 2);

    // Sheet-level GroupedTable dispatch with unequal subcolumns (6 subcolumns, blank slots in G1 & G3)
    // must take the classical split-plot path (NOT REML), emit rm-sphericity, and verify post-hoc SE/df
    // plus RowFactorMatched transpose symmetry.
    let mut grp_col = GroupedTable::new(SubcolumnMode::RawReplicates(6), 4, 3).unwrap();
    grp_col.row_factor_title = String::from("Group");
    grp_col.column_factor_title = String::from("Time");
    grp_col.row_titles = vec![String::from("G1"), String::from("G2"), String::from("G3")];
    for w in 0..4 {
        grp_col.data_sets[w].title = format!("T{}", w + 1);
        for (g_i, grp) in groups.iter().enumerate() {
            for (s_i, subj) in grp.iter().enumerate() {
                grp_col.data_sets[w].cells[g_i][s_i] = Cell::number(subj[w]);
            }
        }
    }
    let sh_col = DataSheet::new(SheetId::new("g-sp-col"), "SplitPlot ColMatched", TableArchetype::Grouped(grp_col)).unwrap();
    let fac_col = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            ..MultiplicitySpec::default()
        },
        ..FactorialAnovaSpec::default()
    };
    let res_col = run_factorial_anova(
        &sh_col,
        &AnalysisSpec::new("an-sp-col", SheetId::new("g-sp-col"), AnalysisKind::FactorialAnova(fac_col.clone())).unwrap(),
        &fac_col,
    )
    .unwrap();
    let scalar_col = |k: &str| res_col.scalars.iter().find(|s| s.key == k).unwrap().value;
    assert!(res_col.tabs.iter().any(|t| t.id == "rm-sphericity"), "classical split-plot must emit rm-sphericity tab");
    assert!(
        res_col
            .checklist
            .iter()
            .any(|c| c.assumption == "Repeated-measures estimator"
                && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("Classical split-plot"))),
        "unequal-group complete split-plot must not fall back to REML"
    );

    // Verify exact post-hoc SE and Satterthwaite df for unequal-n contrasts (Maxwell, Delaney & Kelley 2017, Ch. 12).
    let cell_num = |c: &ResultCell| match c {
        ResultCell::Number { value, .. } => *value,
        other => panic!("expected number, got {other:?}"),
    };
    let find_mc = |tab_id: &str, a: &str, b: &str| {
        let tab = res_col.tabs.iter().find(|t| t.id == tab_id).unwrap_or_else(|| panic!("missing tab `{tab_id}`"));
        let idx = tab
            .row_labels
            .iter()
            .position(|l| l.contains(a) && l.contains(b))
            .unwrap_or_else(|| panic!("missing `{a}` vs `{b}` in {tab_id}: {:?}", tab.row_labels));
        (cell_num(&tab.rows[idx][0]), cell_num(&tab.rows[idx][1]), cell_num(&tab.rows[idx][3]))
    };
    let (d_g, se_g, df_g) = find_mc("multiple-comparisons-factor-a", "G1", "G2");
    let (d_w, se_w, df_w) = find_mc("multiple-comparisons-factor-b", "T1", "T4");
    let (d_sw, se_sw, df_sw) = find_mc("multiple-comparisons-simple-b-within-a", "G1 | T1", "G1 | T4");
    let (d_sb, se_sb, df_sb) = find_mc("multiple-comparisons-simple-a-within-b", "T1 | G1", "T1 | G2");

    LEGACY_R452.assert_case(
        "issue_73_unbalanced_split_plot_3x4",
        &[
            ("ss_g", unc.anova.terms[0].ss.into()),
            ("f_g", unc.anova.terms[0].f_statistic.unwrap().into()),
            ("p_g", unc.anova.terms[0].p_value.unwrap().into()),
            ("ss_w", unc.anova.terms[1].ss.into()),
            ("f_w", unc.anova.terms[1].f_statistic.unwrap().into()),
            ("p_w_unc", unc.anova.terms[1].p_value.unwrap().into()),
            ("p_w_gg", gg.anova.terms[1].p_value.unwrap().into()),
            ("p_w_hf", hf.anova.terms[1].p_value.unwrap().into()),
            ("ss_gw", unc.anova.terms[2].ss.into()),
            ("f_gw", unc.anova.terms[2].f_statistic.unwrap().into()),
            ("p_gw_unc", unc.anova.terms[2].p_value.unwrap().into()),
            ("p_gw_gg", gg.anova.terms[2].p_value.unwrap().into()),
            ("p_gw_hf", hf.anova.terms[2].p_value.unwrap().into()),
            ("ss_err", unc.anova.ss_residual.into()),
            ("df_err", unc.anova.df_residual.into()),
            ("ms_err", unc.anova.ms_residual.into()),
            ("mauchly_w", sph.mauchly_w.into()),
            ("mauchly_chi2", sph.mauchly_chi2.into()),
            ("mauchly_p", sph.mauchly_p.into()),
            ("gg_eps", sph.greenhouse_geisser_eps.into()),
            ("hf_eps", sph.huynh_feldt_eps.into()),
            ("add_ss_w", add.anova.terms[1].ss.into()),
            ("add_ss_err", add.anova.ss_residual.into()),
            ("add_df_err", add.anova.df_residual.into()),
            ("add_f_w", add.anova.terms[1].f_statistic.unwrap().into()),
            ("mc_g1_g2_diff", d_g.into()),
            ("mc_g1_g2_se", se_g.into()),
            ("mc_g1_g2_df", df_g.into()),
            ("mc_t1_t4_diff", d_w.into()),
            ("mc_t1_t4_se", se_w.into()),
            ("mc_t1_t4_df", df_w.into()),
            ("mc_t1_t4_g1_diff", d_sw.into()),
            ("mc_t1_t4_g1_se", se_sw.into()),
            ("mc_t1_t4_g1_df", df_sw.into()),
            ("mc_g1_g2_t1_diff", d_sb.into()),
            ("mc_g1_g2_t1_se", se_sb.into()),
            ("mc_g1_g2_t1_df", df_sb.into()),
        ],
    );
    LEGACY_R452.assert_assertion("issue_73_unbalanced_split_plot_3x4", "p_g", gg.anova.terms[0].p_value.unwrap());
    LEGACY_R452.assert_assertion("issue_73_unbalanced_split_plot_3x4", "f_g", scalar_col("Group: F"));
    LEGACY_R452.assert_assertion("issue_73_unbalanced_split_plot_3x4", "f_w", scalar_col("Time: F"));
    LEGACY_R452.assert_assertion("issue_73_unbalanced_split_plot_3x4", "p_w_gg", scalar_col("Time: P"));
    LEGACY_R452.assert_assertion("issue_73_unbalanced_split_plot_3x4", "p_gw_gg", scalar_col("Group × Time: P"));
    LEGACY_R452.assert_assertion("issue_73_unbalanced_split_plot_3x4", "ms_err", scalar_col("MS residual"));

    // Transpose symmetry: RowFactorMatched on transposed GroupedTable (4 rows x 3 columns x 6 subcolumns).
    let mut grp_row = GroupedTable::new(SubcolumnMode::RawReplicates(6), 3, 4).unwrap();
    grp_row.row_factor_title = String::from("Time");
    grp_row.column_factor_title = String::from("Group");
    grp_row.row_titles = (1..=4).map(|w| format!("T{w}")).collect();
    for (g_i, grp) in groups.iter().enumerate() {
        grp_row.data_sets[g_i].title = format!("G{}", g_i + 1);
        for (s_i, subj) in grp.iter().enumerate() {
            for (w, &v) in subj.iter().enumerate() {
                grp_row.data_sets[g_i].cells[w][s_i] = Cell::number(v);
            }
        }
    }
    let sh_row = DataSheet::new(SheetId::new("g-sp-row"), "SplitPlot RowMatched", TableArchetype::Grouped(grp_row)).unwrap();
    let fac_row = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
        ..FactorialAnovaSpec::default()
    };
    let res_row = run_factorial_anova(
        &sh_row,
        &AnalysisSpec::new("an-sp-row", SheetId::new("g-sp-row"), AnalysisKind::FactorialAnova(fac_row.clone())).unwrap(),
        &fac_row,
    )
    .unwrap();
    let scalar_row = |k: &str| res_row.scalars.iter().find(|s| s.key == k).unwrap().value;
    assert_approx_eq(scalar_row("Time: F"), scalar_col("Time: F"), 1e-10, 1e-10, "RowMatched transpose F_W");
    assert_approx_eq(scalar_row("Group: F"), scalar_col("Group: F"), 1e-10, 1e-10, "RowMatched transpose F_G");
    assert_approx_eq(scalar_row("Time: P"), scalar_col("Time: P"), 1e-12, 1e-6, "RowMatched transpose P_W_gg");
    assert_approx_eq(scalar_row("Time × Group: P"), scalar_col("Group × Time: P"), 1e-10, 1e-6, "RowMatched transpose P_GW_gg");
}
#[test]
fn issue_73_negative_icc_unequal_split_plot_keeps_separate_strata_and_partial_subject_uses_reml() {
    // D1 Provenance: R 4.5.2 exact split-plot Type III GLM on negative-ICC unequal group sizes
    // n = [6, 4], W = 2 (MS_Subj(G) = 0.0059375 << MS_err_within = 1794.7853125). Classical
    // split-plot ANOVA keeps the two error strata separate rather than clamping sigma^2_subj = 0.
    let g0: [[f64; 2]; 6] = [[30.0, 70.2], [69.8, 30.1], [25.2, 74.9], [75.1, 24.8], [40.0, 60.1], [60.2, 39.9]];
    let g1: [[f64; 2]; 4] = [[20.1, 84.9], [85.0, 20.2], [15.0, 90.1], [90.2, 14.9]];

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(6), 2, 2).unwrap();
    grp.row_factor_title = String::from("Group");
    grp.column_factor_title = String::from("Condition");
    for (s, row) in g0.iter().enumerate() {
        grp.data_sets[0].cells[0][s] = Cell::number(row[0]);
        grp.data_sets[1].cells[0][s] = Cell::number(row[1]);
    }
    for (s, row) in g1.iter().enumerate() {
        grp.data_sets[0].cells[1][s] = Cell::number(row[0]);
        grp.data_sets[1].cells[1][s] = Cell::number(row[1]);
    }
    let sheet = DataSheet::new(SheetId::new("g-neg-icc"), "NegICC SplitPlot", TableArchetype::Grouped(grp.clone())).unwrap();
    let fac = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        fit_reml_on_missing: true,
        ..FactorialAnovaSpec::default()
    };
    let res = run_factorial_anova(
        &sheet,
        &AnalysisSpec::new("an-neg-icc", SheetId::new("g-neg-icc"), AnalysisKind::FactorialAnova(fac.clone())).unwrap(),
        &fac,
    )
    .unwrap();
    let scalar = |k: &str| res.scalars.iter().find(|s| s.key == k).unwrap().value;
    LEGACY_R452.assert_case(
        "issue_73_negative_icc_split_plot",
        &[
            ("f_g", scalar("Group: F").into()),
            ("p_g", scalar("Group: P").into()),
            ("f_w", scalar("Condition: F").into()),
            ("ms_err_within", scalar("MS residual").into()),
        ],
    );

    // Dropping a single within-subject cell creates a genuinely partial subject, which must
    // upgrade to mixed-effects REML when fit_reml_on_missing is true and error when false.
    let mut grp_partial = grp;
    grp_partial.data_sets[1].cells[0][5] = Cell::empty();
    let sh_partial = DataSheet::new(SheetId::new("g-neg-part"), "NegICC Partial", TableArchetype::Grouped(grp_partial)).unwrap();
    let res_reml = run_factorial_anova(
        &sh_partial,
        &AnalysisSpec::new("an-neg-reml", SheetId::new("g-neg-part"), AnalysisKind::FactorialAnova(fac.clone())).unwrap(),
        &fac,
    )
    .unwrap();
    assert!(
        res_reml.checklist.iter().any(|c| c.assumption == "Missing-value mixed-effects REML"),
        "genuinely partial subject must still dispatch to mixed-effects REML"
    );
    let fac_no_reml = FactorialAnovaSpec { fit_reml_on_missing: false, ..fac };
    let err = run_factorial_anova(
        &sh_partial,
        &AnalysisSpec::new("an-neg-err", SheetId::new("g-neg-part"), AnalysisKind::FactorialAnova(fac_no_reml.clone())).unwrap(),
        &fac_no_reml,
    )
    .unwrap_err();
    assert!(matches!(err, curvebook_stats_core::StatsError::InsufficientSampleSize { .. }), "expected InsufficientSampleSize, got {err:?}");
}
