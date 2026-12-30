//! REML mixed-effects, unstructured covariance, compound-symmetry, Satterthwaite & Kenward-Roger,
//! split-plot, nested, and repeated-measures ANOVA D1 oracle tests.

use crate::common::{
    extract_cov_grid, grouped_from_opt_2x, grouped_sheet_fill, lcg_next_norm, run_kind, scalar, sum_contrast_one_way_matrix, tab_by_id,
};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, FactorialAnovaSpec, GroupedTable,
    MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResidualCovariance, ResultTabKind, SubcolumnMode,
    TableArchetype,
};
use curvebook_math::linalg::{DenseMatrix, sym_eigen};
use curvebook_stats_anova::{UnstructuredFallbackReason, fit_random_intercept_reml, fit_unstructured_rm_reml, run_factorial_anova};
use curvebook_stats_core::StatsError;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;
use std::sync::LazyLock;

static LEGACY_R452: LazyLock<CaseFile> = LazyLock::new(|| {
    CaseFile::from_json_str("crates/stats/tests/oracles/mixed_reml.json", include_str!("../../../stats/tests/oracles/mixed_reml.json"))
        .expect("valid mixed_reml.json")
});

// ============================================================================
// 1. D1 Oracles (R 4.5.2 nlme::gls + KR97 / Fai & Cornelius 1996 + Hotelling T2)
// ============================================================================

#[test]
fn r34_oracle_1_balanced_rm_matches_nlme_gls_and_exact_hotelling_t2_with_scale_invariance() {
    // D1 Provenance: R 4.5.2 nlme::gls(corSymm + varIdent, method="REML") + exact Hotelling T^2
    // identity on balanced C=10, t=4 heteroscedastic correlated repeated-measures table (2026-11-16).
    let rows: [[f64; 4]; 10] = [
        [7.8619, 9.5358, 12.6828, 18.6416],
        [9.6090, 15.6633, 15.1899, 19.2729],
        [9.9696, 10.9532, 12.2620, 12.5323],
        [8.0537, 10.1767, 13.6374, 20.0171],
        [10.1693, 12.4881, 14.9148, 15.2261],
        [9.7270, 11.3560, 16.1260, 12.6722],
        [8.6510, 9.8738, 16.7219, 21.2478],
        [10.0390, 10.2092, 15.1012, 15.8994],
        [9.8063, 10.9133, 14.3235, 9.7072],
        [10.5437, 11.8846, 11.0903, 9.0893],
    ];
    let mut c_ids = Vec::with_capacity(40);
    let mut t_ids = Vec::with_capacity(40);
    let mut y = Vec::with_capacity(40);
    for (s, subj) in rows.iter().enumerate() {
        for (t, &val) in subj.iter().enumerate() {
            c_ids.push(s);
            t_ids.push(t);
            y.push(val);
        }
    }
    let labels: Vec<String> = (1..=4).map(|k| format!("T{k}")).collect();
    let x = sum_contrast_one_way_matrix(&t_ids, 4);
    let fit = fit_unstructured_rm_reml(&x, &y, &c_ids, &t_ids, &labels, &[("Time", 1, 3)]).unwrap();

    assert!(fit.converged);
    assert_eq!(fit.fallback_reason, None);
    LEGACY_R452.assert_case(
        "unstructured_rm_balanced_c10_t4",
        &[
            ("reml_log_lik", fit.reml_log_lik.into()),
            ("f_kr", fit.fixed_terms[0].f_statistic.unwrap().into()),
            ("nu_sat", fit.satterthwaite_df[0].into()),
            ("nu_kr", fit.kenward_roger_df[0].into()),
            ("p_value", fit.fixed_terms[0].p_value.unwrap().into()),
            ("covariance_matrix", fit.covariance_matrix.clone().into()),
        ],
    );

    // Scale + shift invariance: y -> 1e5 * y + 250 must leave F*, df, p, and correlations invariant,
    // and scale Sigma by 1e10.
    let y_scaled: Vec<f64> = y.iter().map(|&v| 1e5 * v + 250.0).collect();
    let fit_scaled = fit_unstructured_rm_reml(&x, &y_scaled, &c_ids, &t_ids, &labels, &[("Time", 1, 3)]).unwrap();
    assert_approx_eq(fit_scaled.fixed_terms[0].f_statistic.unwrap(), fit.fixed_terms[0].f_statistic.unwrap(), 1e-8, 1e-8, "Scale F_KR");
    assert_approx_eq(fit_scaled.kenward_roger_df[0], fit.kenward_roger_df[0], 1e-8, 1e-8, "Scale nu_KR");
    assert_approx_eq(fit_scaled.covariance_matrix[3][3], fit.covariance_matrix[3][3] * 1e10, 1e3, 1e-7, "Scale Sigma[3,3]");
    assert_approx_eq(fit_scaled.correlation_matrix[0][3], fit.correlation_matrix[0][3], 1e-7, 1e-7, "Scale Corr[0,3]");
}
#[test]
fn r34_oracle_2_missing_cell_heteroscedastic_rm_matches_nlme_gls_and_dominates_cs() {
    // D1 Provenance: R 4.5.2 nlme::gls + KR97 on C=12, t=4 unbalanced RM with 7 missing cells (2026-11-16).
    let grid: [[Option<f64>; 4]; 12] = [
        [Some(6.371), Some(6.651), None, Some(9.574)],
        [Some(4.435), None, Some(9.777), Some(7.115)],
        [Some(5.363), Some(7.627), Some(10.596), Some(2.325)],
        [Some(5.633), Some(9.024), Some(8.210), None],
        [None, Some(7.437), Some(12.021), Some(11.144)],
        [Some(4.894), Some(3.420), Some(6.838), Some(7.632)],
        [Some(6.512), Some(5.200), Some(9.971), None],
        [Some(4.905), Some(9.395), Some(14.174), Some(9.209)],
        [Some(7.018), None, Some(13.745), Some(6.576)],
        [Some(4.937), Some(4.772), Some(7.882), Some(10.215)],
        [Some(6.305), Some(8.417), None, Some(7.816)],
        [Some(7.287), Some(11.380), Some(9.445), Some(11.357)],
    ];
    let mut c_ids = Vec::new();
    let mut t_ids = Vec::new();
    let mut y = Vec::new();
    for (s, row) in grid.iter().enumerate() {
        for (t, cell) in row.iter().enumerate() {
            if let Some(v) = *cell {
                c_ids.push(s);
                t_ids.push(t);
                y.push(v);
            }
        }
    }
    let labels: Vec<String> = (1..=4).map(|k| format!("T{k}")).collect();
    let x = sum_contrast_one_way_matrix(&t_ids, 4);

    let fit = fit_unstructured_rm_reml(&x, &y, &c_ids, &t_ids, &labels, &[("Time", 1, 3)]).unwrap();
    assert!(fit.converged && fit.fallback_reason.is_none());
    LEGACY_R452.assert_case(
        "unstructured_rm_missing_c12_t4",
        &[
            ("reml_log_lik", fit.reml_log_lik.into()),
            ("f_kr", fit.fixed_terms[0].f_statistic.unwrap().into()),
            ("nu_sat", fit.satterthwaite_df[0].into()),
            ("nu_kr", fit.kenward_roger_df[0].into()),
            ("p_value", fit.fixed_terms[0].p_value.unwrap().into()),
            ("covariance_matrix", fit.covariance_matrix.clone().into()),
            ("correlation_matrix", fit.correlation_matrix.clone().into()),
        ],
    );
    // Nested-model dominance: unstructured REML log-likelihood strictly beats CompoundSymmetry.
    let cs = fit_random_intercept_reml(&x, &y, &c_ids, &[("Time", 1, 3)]).unwrap();
    assert!(fit.reml_log_lik > cs.reml_log_lik, "unstructured REML logLik ({}) must exceed CS logLik ({})", fit.reml_log_lik, cs.reml_log_lik);
}
#[test]
fn r34_oracle_3_split_plot_column_matched_grouped_table_matches_nlme_gls() {
    // D1 Provenance: R 4.5.2 nlme::gls + KR97 on 2-row x 4-col split-plot GroupedTable
    // (10 subjects per treatment arm, ColumnFactorMatched across 4 timepoints, 7 missing cells).
    let grid: [[[Option<f64>; 4]; 2]; 10] = [
        [[Some(10.171), Some(13.426), None, Some(17.120)], [Some(10.884), Some(15.643), Some(16.751), Some(20.484)]],
        [[Some(10.070), None, Some(14.463), Some(15.590)], [Some(10.855), Some(14.308), Some(15.984), Some(21.195)]],
        [[Some(9.710), Some(12.086), Some(12.644), Some(12.735)], [Some(10.598), None, Some(17.078), Some(17.842)]],
        [[Some(9.309), Some(12.388), Some(13.784), Some(16.505)], [Some(10.892), Some(14.090), Some(17.046), Some(21.430)]],
        [[Some(9.709), Some(10.177), Some(16.678), Some(17.488)], [None, Some(15.533), Some(19.722), Some(23.565)]],
        [[Some(9.403), Some(13.275), Some(13.249), Some(16.850)], [None, Some(15.501), Some(20.713), Some(24.633)]],
        [[Some(10.600), Some(12.199), Some(15.613), Some(15.496)], [Some(8.493), Some(13.399), Some(17.897), Some(22.537)]],
        [[Some(7.567), Some(7.726), Some(10.380), Some(12.727)], [Some(10.500), None, Some(17.632), Some(22.337)]],
        [[Some(9.685), Some(11.566), Some(13.797), Some(18.048)], [Some(9.104), Some(13.709), Some(19.417), Some(26.140)]],
        [[Some(10.399), Some(12.358), None, Some(14.740)], [Some(10.717), Some(15.023), Some(17.997), Some(22.298)]],
    ];
    let sheet = grouped_from_opt_2x("g-split-un", "Group", "Timepoint", &["Control", "Treated"], &["W1", "W2", "W3", "W4"], &grid);
    let res = run_kind(
        &sheet,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            residual_covariance: ResidualCovariance::Unstructured,
            ..Default::default()
        }),
    )
    .unwrap();
    let cov_tab = tab_by_id(&res, "unstructured-reml-covariance");
    let corr_tab = tab_by_id(&res, "unstructured-reml-correlation");
    assert_eq!(cov_tab.kind, ResultTabKind::CovarianceMatrix);
    assert_eq!(corr_tab.kind, ResultTabKind::CovarianceMatrix);
    let cov_grid = extract_cov_grid(cov_tab);
    assert_eq!(cov_grid.len(), 4);
    LEGACY_R452.assert_case(
        "unstructured_rm_split_plot_2x4",
        &[
            ("reml_log_lik", scalar(&res, "REML log-likelihood").into()),
            ("group_f", scalar(&res, "Group: F").into()),
            ("group_sat_df", scalar(&res, "Group: Satterthwaite df").into()),
            ("group_kr_df", scalar(&res, "Group: Kenward-Roger df").into()),
            ("group_p", scalar(&res, "Group: P").into()),
            ("timepoint_f", scalar(&res, "Timepoint: F").into()),
            ("timepoint_sat_df", scalar(&res, "Timepoint: Satterthwaite df").into()),
            ("timepoint_kr_df", scalar(&res, "Timepoint: Kenward-Roger df").into()),
            ("timepoint_p", scalar(&res, "Timepoint: P").into()),
            ("interaction_f", scalar(&res, "Group × Timepoint: F").into()),
            ("interaction_kr_df", scalar(&res, "Group × Timepoint: Kenward-Roger df").into()),
            ("interaction_p", scalar(&res, "Group × Timepoint: P").into()),
            ("sigma_0_0", cov_grid[0][0].into()),
            ("sigma_2_3", cov_grid[2][3].into()),
            ("sigma_3_3", cov_grid[3][3].into()),
        ],
    );
}
#[test]
fn r34_oracle_4_both_factors_matched_2x3_6x6_unstructured_matches_nlme_gls() {
    // D1 Provenance: R 4.5.2 nlme::gls + KR97 on BothFactorsMatched 2x3 GroupedTable
    // (14 subjects, full 6x6 unstructured covariance, 9 missing observations).
    let grid: [[[Option<f64>; 3]; 2]; 14] = [
        [[Some(7.034), Some(11.573), Some(14.216)], [None, Some(16.038), Some(19.509)]],
        [[Some(8.222), Some(10.990), None], [Some(8.423), Some(12.663), Some(17.032)]],
        [[Some(8.868), Some(10.872), Some(15.615)], [Some(8.718), None, Some(19.966)]],
        [[Some(6.123), Some(9.059), Some(12.362)], [Some(6.961), Some(11.742), Some(17.050)]],
        [[None, Some(10.251), Some(12.603)], [Some(7.597), Some(14.295), Some(22.086)]],
        [[Some(8.405), Some(13.860), Some(14.557)], [None, Some(17.447), Some(20.801)]],
        [[Some(7.540), Some(10.918), Some(11.508)], [Some(7.745), Some(13.331), Some(14.999)]],
        [[Some(7.563), Some(10.242), Some(11.894)], [Some(7.775), Some(12.527), None]],
        [[Some(7.548), Some(10.290), Some(10.397)], [Some(6.201), Some(12.830), Some(16.790)]],
        [[Some(7.288), Some(11.150), Some(12.040)], [Some(7.811), None, Some(18.316)]],
        [[Some(7.618), Some(10.046), Some(13.116)], [Some(7.533), Some(12.023), Some(16.636)]],
        [[Some(7.201), Some(9.008), Some(12.377)], [None, Some(15.046), Some(17.786)]],
        [[Some(7.379), Some(11.322), Some(16.306)], [Some(9.373), Some(16.168), Some(18.091)]],
        [[Some(8.052), Some(9.900), None], [Some(8.792), Some(14.031), Some(18.186)]],
    ];
    let sheet = grouped_from_opt_2x("g-both-un", "Drug", "Dose", &["Veh", "Act"], &["Low", "Mid", "High"], &grid);
    let res = run_kind(
        &sheet,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            residual_covariance: ResidualCovariance::Unstructured,
            ..Default::default()
        }),
    )
    .unwrap();
    let cov_tab = tab_by_id(&res, "unstructured-reml-covariance");
    assert_eq!(cov_tab.column_headers.len(), 6);
    let cov_grid = extract_cov_grid(cov_tab);
    LEGACY_R452.assert_case(
        "unstructured_rm_both_matched_2x3",
        &[
            ("reml_log_lik", scalar(&res, "REML log-likelihood").into()),
            ("drug_f", scalar(&res, "Drug: F").into()),
            ("drug_kr_df", scalar(&res, "Drug: Kenward-Roger df").into()),
            ("dose_f", scalar(&res, "Dose: F").into()),
            ("dose_kr_df", scalar(&res, "Dose: Kenward-Roger df").into()),
            ("interaction_f", scalar(&res, "Drug × Dose: F").into()),
            ("interaction_kr_df", scalar(&res, "Drug × Dose: Kenward-Roger df").into()),
            ("sigma_0_0", cov_grid[0][0].into()),
            ("sigma_2_2", cov_grid[2][2].into()),
            ("sigma_5_5", cov_grid[5][5].into()),
        ],
    );
}
#[test]
fn r34_oracle_5_more_timepoints_than_complete_subjects_converges_cleanly() {
    // D1 Provenance: R 4.5.2 nlme::gls + KR97 on t = 5 timepoints, C = 16 subjects, with ONLY
    // n_complete = 2 complete subjects (t > n_complete), demonstrating full-rank incomplete REML.
    let obs: &[(usize, usize, f64)] = &[
        (0, 0, 4.343),
        (0, 1, 7.112),
        (0, 2, 11.236),
        (0, 3, 10.456),
        (0, 4, 11.194),
        (1, 0, 3.721),
        (1, 1, 5.336),
        (1, 2, 7.002),
        (1, 3, 11.903),
        (1, 4, 8.136),
        (2, 0, 4.358),
        (2, 1, 6.824),
        (2, 3, 13.722),
        (2, 4, 8.761),
        (3, 0, 3.721),
        (3, 1, 6.381),
        (3, 2, 7.390),
        (3, 3, 7.676),
        (4, 1, 4.461),
        (4, 2, 10.848),
        (4, 3, 14.129),
        (4, 4, 9.778),
        (5, 0, 4.435),
        (5, 2, 8.510),
        (5, 4, 7.391),
        (6, 0, 4.142),
        (6, 1, 5.278),
        (6, 2, 7.917),
        (6, 4, 10.043),
        (7, 0, 4.776),
        (7, 2, 10.112),
        (7, 3, 11.985),
        (7, 4, 6.869),
        (8, 1, 7.376),
        (8, 2, 9.112),
        (8, 3, 9.749),
        (8, 4, 4.370),
        (9, 0, 3.735),
        (9, 1, 6.313),
        (9, 3, 10.582),
        (10, 0, 3.787),
        (10, 2, 7.217),
        (10, 3, 4.269),
        (10, 4, 3.025),
        (11, 0, 4.038),
        (11, 1, 5.991),
        (11, 2, 7.833),
        (11, 4, 9.571),
        (12, 1, 3.947),
        (12, 2, 8.908),
        (12, 3, 7.655),
        (12, 4, 6.862),
        (13, 0, 3.976),
        (13, 1, 5.448),
        (13, 3, 10.134),
        (13, 4, 8.867),
        (14, 0, 5.618),
        (14, 1, 7.355),
        (14, 2, 8.705),
        (14, 3, 11.262),
        (15, 0, 4.681),
        (15, 2, 8.368),
        (15, 3, 7.946),
        (15, 4, 7.466),
    ];
    let c_ids: Vec<usize> = obs.iter().map(|r| r.0).collect();
    let t_ids: Vec<usize> = obs.iter().map(|r| r.1).collect();
    let y: Vec<f64> = obs.iter().map(|r| r.2).collect();
    let labels: Vec<String> = (0..5).map(|k| format!("T{k}")).collect();
    let x = sum_contrast_one_way_matrix(&t_ids, 5);

    let fit = fit_unstructured_rm_reml(&x, &y, &c_ids, &t_ids, &labels, &[("Time", 1, 4)]).unwrap();
    assert!(fit.converged, "incomplete cohort with t=5 > n_complete=2 should converge");
    assert_eq!(fit.fallback_reason, None);
    LEGACY_R452.assert_case(
        "unstructured_rm_more_tp_than_complete_subjects",
        &[
            ("reml_log_lik", fit.reml_log_lik.into()),
            ("f_kr", fit.fixed_terms[0].f_statistic.unwrap().into()),
            ("nu_sat", fit.satterthwaite_df[0].into()),
            ("nu_kr", fit.kenward_roger_df[0].into()),
            ("p_value", fit.fixed_terms[0].p_value.unwrap().into()),
            ("sigma_0_0", fit.covariance_matrix[0][0].into()),
            ("sigma_3_3", fit.covariance_matrix[3][3].into()),
            ("sigma_4_4", fit.covariance_matrix[4][4].into()),
        ],
    );
}
// ============================================================================
// 2. Required Edge Cases + Task 2 Dunnett Control Column Fix
// ============================================================================

#[test]
fn r34_edge_single_subject_engages_spd_isotropic_fallback() {
    // 1 subject measured at 4 timepoints with 2-parameter linear trend (n=4 > p=2, C=1):
    // covariance matrix is unidentifiable, so fallback must yield finite SPD diagonal Sigma = s^2 I.
    let c_ids = [0, 0, 0, 0];
    let t_ids = [0, 1, 2, 3];
    let y = [10.2, 11.9, 14.3, 15.8];
    let x = DenseMatrix::from_row_major(4, 2, vec![1.0, 0.0, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0]).unwrap();
    let labels: Vec<String> = (1..=4).map(|k| format!("T{k}")).collect();

    let fit = fit_unstructured_rm_reml(&x, &y, &c_ids, &t_ids, &labels, &[("Slope", 1, 1)]).unwrap();
    assert_eq!(fit.fallback_reason, Some(UnstructuredFallbackReason::SingleSubject));
    assert!(fit.mean_diagonal_variance > 0.0 && fit.mean_diagonal_variance.is_finite());
    assert!(fit.fixed_terms[0].f_statistic.unwrap().is_finite());
    assert!(fit.fixed_terms[0].p_value.unwrap().is_finite());
    for i in 0..4 {
        assert_approx_eq(fit.covariance_matrix[i][i], fit.mean_diagonal_variance, 1e-12, 1e-12, "SingleSubject diag");
        assert_approx_eq(fit.correlation_matrix[i][i], 1.0, 1e-12, 1e-12, "SingleSubject corr diag");
        for j in 0..4 {
            if i != j {
                assert_approx_eq(fit.covariance_matrix[i][j], 0.0, 1e-12, 1e-12, "SingleSubject offdiag cov");
                assert_approx_eq(fit.correlation_matrix[i][j], 0.0, 1e-12, 1e-12, "SingleSubject offdiag corr");
            }
        }
    }

    // End-to-end 1-subject additive GroupedTable (max_interaction_order = 1 so n - p = 2 > 0) warns cleanly.
    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(1), 3, 2).unwrap();
    for (c, ds) in grouped.data_sets.iter_mut().enumerate() {
        ds.cells[0][0] = Cell::number(10.0 + (c as f64) * 2.0);
        ds.cells[1][0] = Cell::number(14.0 + (c as f64) * 2.1);
    }
    let sheet = DataSheet::new("g-1sub", "OneSubject", TableArchetype::Grouped(grouped)).unwrap();
    let fac_spec = FactorialAnovaSpec {
        max_interaction_order: 1,
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        residual_covariance: ResidualCovariance::Unstructured,
        ..FactorialAnovaSpec::default()
    };
    let spec = AnalysisSpec::new("an-1sub", "g-1sub", AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap();
    let res = run_factorial_anova(&sheet, &spec, &fac_spec).unwrap();
    assert!(res.checklist.iter().any(|c| c.assumption == "Unstructured covariance REML" && c.status == ChecklistStatus::Warn));
}
#[test]
fn r34_edge_all_cells_missing_for_timepoint_compacts_cleanly_and_matches_dropped_table() {
    // 2 rows x 3 cols split-plot GroupedTable where Column 1 ("Week 2") has ZERO active observations.
    let vals = [
        [10.2, 14.5, 11.1, 16.0],
        [9.8, 13.9, 10.6, 15.2],
        [11.4, 16.1, 12.0, 17.5],
        [10.0, 14.2, 11.4, 15.9],
        [10.7, 15.1, 11.8, 16.8],
        [9.5, 13.7, 10.2, 14.9],
    ];
    let mut g_with_empty = GroupedTable::new(SubcolumnMode::RawReplicates(6), 3, 2).unwrap();
    g_with_empty.data_sets[0].title = String::from("W1");
    g_with_empty.data_sets[1].title = String::from("W2_Empty");
    g_with_empty.data_sets[2].title = String::from("W3");
    let mut g_trimmed = GroupedTable::new(SubcolumnMode::RawReplicates(6), 2, 2).unwrap();
    g_trimmed.data_sets[0].title = String::from("W1");
    g_trimmed.data_sets[1].title = String::from("W3");
    for (s, row) in vals.iter().enumerate() {
        g_with_empty.data_sets[0].cells[0][s] = Cell::number(row[0]);
        g_with_empty.data_sets[2].cells[0][s] = Cell::number(row[1]);
        g_with_empty.data_sets[0].cells[1][s] = Cell::number(row[2]);
        g_with_empty.data_sets[2].cells[1][s] = Cell::number(row[3]);

        g_trimmed.data_sets[0].cells[0][s] = Cell::number(row[0]);
        g_trimmed.data_sets[1].cells[0][s] = Cell::number(row[1]);
        g_trimmed.data_sets[0].cells[1][s] = Cell::number(row[2]);
        g_trimmed.data_sets[1].cells[1][s] = Cell::number(row[3]);
    }

    let fac_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        residual_covariance: ResidualCovariance::Unstructured,
        ..FactorialAnovaSpec::default()
    };
    let s1 = DataSheet::new("g-empty-tp", "With Empty Tp", TableArchetype::Grouped(g_with_empty)).unwrap();
    let s2 = DataSheet::new("g-trim-tp", "Trimmed Tp", TableArchetype::Grouped(g_trimmed)).unwrap();
    let r1 =
        run_factorial_anova(&s1, &AnalysisSpec::new("a1", "g-empty-tp", AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap(), &fac_spec).unwrap();
    let r2 =
        run_factorial_anova(&s2, &AnalysisSpec::new("a2", "g-trim-tp", AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap(), &fac_spec).unwrap();

    let cov1 = r1.tabs.iter().find(|t| t.id == "unstructured-reml-covariance").unwrap();
    let cov2 = r2.tabs.iter().find(|t| t.id == "unstructured-reml-covariance").unwrap();
    assert_eq!(cov1.column_headers, vec![String::from("W1"), String::from("W3")]);
    assert!(cov1.footnotes.iter().any(|f| f.contains("W2_Empty")));
    assert!(
        r1.checklist
            .iter()
            .any(|c| c.assumption == "Unstructured covariance REML" && c.status == ChecklistStatus::Warn && c.explanation.contains("W2_Empty"))
    );

    let g1 = extract_cov_grid(cov1);
    let g2 = extract_cov_grid(cov2);
    for i in 0..2 {
        for j in 0..2 {
            assert_approx_eq(g1[i][j], g2[i][j], 1e-8, 1e-8, "All-missing tp Sigma matches dropped table");
        }
    }
    let sc1 = |k: &str| r1.scalars.iter().find(|s| s.key == k).map(|s| s.value).unwrap();
    let sc2 = |k: &str| r2.scalars.iter().find(|s| s.key == k).map(|s| s.value).unwrap();
    assert_approx_eq(sc1("REML log-likelihood"), sc2("REML log-likelihood"), 1e-7, 1e-7, "All-missing tp logLik invariant");
}
#[test]
fn r34_edge_small_cluster_count_below_timepoints_triggers_rank_deficient_fallback() {
    // 3 subjects x 5 timepoints (C=3 < t=5, total obs=15, df_resid=10 < K=15):
    // covariance has at most rank C-1=2 < 5, so shrinkage SPD fallback must engage cleanly.
    let mut c_ids = Vec::with_capacity(15);
    let mut t_ids = Vec::with_capacity(15);
    let mut y = Vec::with_capacity(15);
    let data = [[5.1, 6.2, 8.0, 9.5, 11.0], [4.8, 7.1, 8.9, 10.2, 12.1], [5.9, 6.8, 8.4, 9.9, 10.7]];
    for (s, row) in data.iter().enumerate() {
        for (t, &val) in row.iter().enumerate() {
            c_ids.push(s);
            t_ids.push(t);
            y.push(val);
        }
    }
    let labels: Vec<String> = (0..5).map(|k| format!("T{k}")).collect();
    let x = sum_contrast_one_way_matrix(&t_ids, 5);
    let fit = fit_unstructured_rm_reml(&x, &y, &c_ids, &t_ids, &labels, &[("Time", 1, 4)]).unwrap();

    assert_eq!(fit.fallback_reason, Some(UnstructuredFallbackReason::SmallSampleRankDeficient));
    assert!(fit.fixed_terms[0].f_statistic.unwrap().is_finite());
    assert!(fit.fixed_terms[0].p_value.unwrap().is_finite());
    let flat_cov: Vec<f64> = fit.covariance_matrix.iter().flatten().copied().collect();
    let eig = sym_eigen(&DenseMatrix::from_row_major(5, 5, flat_cov).unwrap()).unwrap();
    assert!(eig.eigenvalues.iter().all(|&ev| ev > 0.0), "regularized Sigma must remain strictly SPD: {:?}", eig.eigenvalues);
}
#[test]
fn r34_edge_singular_covariance_estimate_triggers_spd_shrinkage_fallback() {
    // C=10 subjects, t=4 timepoints, but T3 residuals equal 2 * T1 residuals - T2 residuals (exact rank <= 3).
    // Unconstrained REML diverges to singular boundary unless safeguarded; shrinkage fallback must keep SPD & finite KR df.
    let mut c_ids = Vec::with_capacity(40);
    let mut t_ids = Vec::with_capacity(40);
    let mut y = Vec::with_capacity(40);
    let base = [
        [10.0, 12.0, 14.0],
        [11.2, 12.4, 15.1],
        [9.4, 11.7, 13.5],
        [10.8, 13.1, 14.9],
        [9.9, 11.2, 14.3],
        [12.1, 13.8, 16.0],
        [8.7, 10.9, 12.8],
        [10.5, 12.6, 15.2],
        [9.6, 11.5, 13.9],
        [11.0, 12.9, 14.4],
    ];
    for (s, b) in base.iter().enumerate() {
        let t3 = 5.0 + 2.0 * (b[1] - 12.0) - (b[0] - 10.0);
        for (t, &val) in [b[0], b[1], b[2], t3].iter().enumerate() {
            c_ids.push(s);
            t_ids.push(t);
            y.push(val);
        }
    }
    let labels: Vec<String> = (1..=4).map(|k| format!("T{k}")).collect();
    let x = sum_contrast_one_way_matrix(&t_ids, 4);
    let fit = fit_unstructured_rm_reml(&x, &y, &c_ids, &t_ids, &labels, &[("Time", 1, 3)]).unwrap();

    assert_eq!(fit.fallback_reason, Some(UnstructuredFallbackReason::SingularCovarianceEstimate));
    assert!(fit.fixed_terms[0].f_statistic.unwrap().is_finite());
    assert!(fit.fixed_terms[0].p_value.unwrap().is_finite());
    assert!(fit.kenward_roger_df[0].is_finite() && fit.kenward_roger_df[0] >= 1.0);
    let flat_cov: Vec<f64> = fit.covariance_matrix.iter().flatten().copied().collect();
    let eig = sym_eigen(&DenseMatrix::from_row_major(4, 4, flat_cov).unwrap()).unwrap();
    let max_ev = eig.eigenvalues.iter().copied().fold(0.0_f64, f64::max);
    let min_ev = eig.eigenvalues.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(min_ev > 0.0 && min_ev / max_ev >= 5e-4, "shrunk Sigma must stay well-conditioned SPD: {:?}", eig.eigenvalues);
}
#[test]
fn r34_factorial_dunnett_unmatched_control_column_returns_typed_error() {
    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    for (c, ds) in grouped.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r as f64) * 2.0 + (c as f64) * 3.0 + (s as f64) * 0.25);
            }
        }
    }
    let sheet = DataSheet::new("g-dun-err", "Factorial Dunnett Err", TableArchetype::Grouped(grouped)).unwrap();
    let fac_spec = FactorialAnovaSpec {
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 9 },
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..FactorialAnovaSpec::default()
    };
    let spec = AnalysisSpec::new("an-dun-err", "g-dun-err", AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap();
    let err = run_factorial_anova(&sheet, &spec, &fac_spec).unwrap_err();
    assert!(
        matches!(err, StatsError::InvalidParameter { name: "control_column", value } if (value - 9.0).abs() < 1e-12),
        "expected InvalidParameter control_column=9, got {err:?}"
    );
}
#[test]
fn r34_aud05_unstructured_caps_and_mcar_indefinite_scatter() {
    // AUD-05-14: Fisher budget / timepoint caps & rank-deficient fallback skip Fisher allocation (contracted Hotelling T^2 verified in r34_oracle_1).
    let mut tab40 = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 40, 50).unwrap();
    for (c, ds) in tab40.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number(10.0 + 0.1 * c as f64 + 0.3 * r as f64 + ((r * 7 + c * 13) % 5) as f64 * 0.05);
        }
    }
    assert!(matches!(
        run_kind(
            &DataSheet::new("col40", "Col40", TableArchetype::Column(tab40)).unwrap(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                mixed_effects_reml: true,
                residual_covariance: ResidualCovariance::Unstructured,
                ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
            })
        ),
        Err(StatsError::InvalidParameter { name: "unstructured_covariance_params" | "unstructured_fisher_work", .. })
    ));
    let (c65, t65): (Vec<_>, Vec<_>) = ((0..2).flat_map(|s| std::iter::repeat_n(s, 65)).collect(), (0..2).flat_map(|_| 0..65).collect());
    let y65: Vec<f64> = (0..130).map(|i| (i % 7) as f64 + 1.0).collect();
    let l65: Vec<String> = (0..65).map(|i| format!("T{i}")).collect();
    assert!(matches!(
        fit_unstructured_rm_reml(&DenseMatrix::from_row_major(130, 1, vec![1.0; 130]).unwrap(), &y65, &c65, &t65, &l65, &[]),
        Err(StatsError::InvalidParameter { name: "unstructured_timepoints", .. })
    ));
    let g68 =
        grouped_sheet_fill("g68", 8, 6, 2, |c, r, s| Some(5.0 + r as f64 + 0.5 * c as f64 + s as f64 * 1.3 + ((r * 3 + c + s) % 4) as f64 * 0.2));
    let r68 = run_kind(
        &g68,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            residual_covariance: ResidualCovariance::Unstructured,
            mixed_effects_reml: true,
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(r68.checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.assumption.contains("Unstructured")));

    // AUD-05-40: Incomplete MCAR datasets with indefinite raw pairwise scatter do not false-flag SingularCovarianceEstimate.
    let mut verified = 0_usize;
    let labels4: Vec<String> = (0..4).map(|i| format!("T{i}")).collect();
    for trial in 0..800_u64 {
        let mut st = 0x1000_0000_0000_0000_u64.wrapping_add(trial.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut grid = [[None; 4]; 15];
        let mut c_ids = Vec::new();
        let mut t_ids = Vec::new();
        let mut y = Vec::new();
        for (s, row) in grid.iter_mut().enumerate() {
            for (t, cell) in row.iter_mut().enumerate() {
                let val = 10.0 + t as f64 + lcg_next_norm(&mut st);
                st = st.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                if ((st >> 11) as f64) / ((1_u64 << 53) as f64) >= 0.15 {
                    *cell = Some(val);
                    c_ids.push(s);
                    t_ids.push(t);
                    y.push(val);
                }
            }
        }
        if (0..4).any(|i| (i..4).any(|j| grid.iter().filter(|r| r[i].is_some() && r[j].is_some()).count() < 8)) {
            continue;
        }
        let means: [f64; 4] = std::array::from_fn(|t| {
            let v: Vec<f64> = grid.iter().filter_map(|r| r[t]).collect();
            v.iter().sum::<f64>() / v.len() as f64
        });
        let mut cov_raw = vec![0.0_f64; 16];
        for i in 0..4 {
            for j in i..4 {
                let mut acc = 0.0;
                let mut cnt = 0_usize;
                for row in &grid {
                    if let (Some(vi), Some(vj)) = (row[i], row[j]) {
                        acc += (vi - means[i]) * (vj - means[j]);
                        cnt += 1;
                    }
                }
                let v = acc / cnt as f64;
                (cov_raw[i * 4 + j], cov_raw[j * 4 + i]) = (v, v);
            }
        }
        let min_ev = sym_eigen(&DenseMatrix::from_row_major(4, 4, cov_raw).unwrap()).unwrap().eigenvalues.into_iter().fold(f64::INFINITY, f64::min);
        if min_ev >= -1e-3 {
            continue;
        }
        let fit = fit_unstructured_rm_reml(&sum_contrast_one_way_matrix(&t_ids, 4), &y, &c_ids, &t_ids, &labels4, &[("Time", 1, 3)]).unwrap();
        assert!(fit.converged && fit.fallback_reason.is_none());
        let flat: Vec<f64> = fit.covariance_matrix.iter().flatten().copied().collect();
        assert!(sym_eigen(&DenseMatrix::from_row_major(4, 4, flat).unwrap()).unwrap().eigenvalues.iter().all(|&ev| ev > 0.0));
        verified += 1;
        if verified >= 5 {
            break;
        }
    }
    assert!(verified >= 5);
}
#[test]
fn r34_aud05_trailing_rows_and_bfgs_restart() {
    // AUD-05-58: RowFactorMatched Unstructured ignores untitled blank trailing rows, flags titled or interior empty rows.
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(6), 2, 10).unwrap();
    for (r, title) in g.row_titles.iter_mut().enumerate().take(4) {
        *title = format!("Day {}", r + 1);
        for (c, ds) in g.data_sets.iter_mut().enumerate() {
            for (s, cell) in ds.cells[r].iter_mut().enumerate() {
                *cell = Cell::number(10.0 + 1.5 * r as f64 + 2.0 * c as f64 + 0.8 * s as f64 + (((r * 3 + c * 5 + s) % 4) as f64 - 1.5) * 0.25);
            }
        }
    }
    let rfm_k = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        residual_covariance: ResidualCovariance::Unstructured,
        ..Default::default()
    });
    let r_tr = run_kind(&DataSheet::new("rfm-tr", "T", TableArchetype::Grouped(g.clone())).unwrap(), rfm_k.clone()).unwrap();
    let cl_tr = r_tr.checklist.iter().find(|c| c.assumption == "Unstructured covariance REML").unwrap();
    assert!(cl_tr.status == ChecklistStatus::Info && !cl_tr.explanation.contains("Excluded all-missing timepoint"));
    g.row_titles[4] = String::from("Day 5");
    let r_ti = run_kind(&DataSheet::new("rfm-ti", "T", TableArchetype::Grouped(g)).unwrap(), rfm_k.clone()).unwrap();
    let cl_ti = r_ti.checklist.iter().find(|c| c.assumption == "Unstructured covariance REML").unwrap();
    assert!(cl_ti.status == ChecklistStatus::Warn && cl_ti.explanation.contains("Day 5") && !cl_ti.explanation.contains("Row 6"));
    let sh_int = grouped_sheet_fill("rfm-in", 2, 8, 6, |c, r, s| {
        [0, 1, 3]
            .iter()
            .position(|&x| x == r)
            .map(|idx| 10.0 + 1.5 * idx as f64 + 2.0 * c as f64 + 0.8 * s as f64 + (((idx * 3 + c * 5 + s) % 4) as f64 - 1.5) * 0.25)
    });
    let r_in = run_kind(&sh_int, rfm_k).unwrap();
    let cl_in = r_in.checklist.iter().find(|c| c.assumption == "Unstructured covariance REML").unwrap();
    assert!(cl_in.status == ChecklistStatus::Warn && cl_in.explanation.contains("Row 3"));

    // AUD-05-59 (part 2): Curved anisotropic t=5, C=30 surface (cond ~150, 3 missing obs) converges via BFGS restart.
    let l_true: [[f64; 5]; 5] =
        [[0.5, 0.0, 0.0, 0.0, 0.0], [0.4, 0.7, 0.0, 0.0, 0.0], [-0.6, 0.5, 1.0, 0.0, 0.0], [0.8, -0.7, 0.8, 1.4, 0.0], [-1.0, 0.9, -1.1, 1.2, 2.0]];
    let mut st = 0xABCD_1234_9876_5432_u64;
    let mut c5 = Vec::new();
    let mut t5 = Vec::new();
    let mut y5 = Vec::new();
    for s in 0..30_usize {
        let z: [f64; 5] = std::array::from_fn(|_| lcg_next_norm(&mut st));
        for (t, l_row) in l_true.iter().enumerate() {
            if (s == 3 && t == 2) || (s == 11 && t == 4) || (s == 19 && t == 1) {
                continue;
            }
            let e_t: f64 = (0..=t).map(|k| l_row[k] * z[k]).sum();
            c5.push(s);
            t5.push(t);
            y5.push(20.0 + 1.5 * t as f64 + e_t);
        }
    }
    let labels5: Vec<String> = (1..=5).map(|i| format!("T{i}")).collect();
    let fit5 = fit_unstructured_rm_reml(&sum_contrast_one_way_matrix(&t5, 5), &y5, &c5, &t5, &labels5, &[("Time", 1, 4)]).unwrap();
    assert!(fit5.converged && fit5.fallback_reason.is_none());
    assert!(fit5.kenward_roger_df[0].is_finite() && fit5.kenward_roger_df[0] > 1.0 && fit5.fixed_terms[0].f_statistic.is_some_and(f64::is_finite));
}

#[test]
fn three_way_rm_unstructured_reml_warns_on_all_missing_within_subject_row_timepoint() {
    // 2x2 between-subject columns x 4 row timepoints where Row 3 ("Week 3") is completely missing.
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(5), 4, 4).unwrap();
    g.three_way_grouping = Some(curvebook_doc::ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("Vehicle"), String::from("Active")],
        factor_2_name: String::from("Sex"),
        factor_2_levels: [String::from("Female"), String::from("Male")],
    });
    g.row_factor_title = String::from("Week");
    g.row_titles = vec![String::from("Week 1"), String::from("Week 2"), String::from("Week 3"), String::from("Week 4")];
    for r in [0_usize, 1, 3] {
        for (c, ds) in g.data_sets.iter_mut().enumerate() {
            for (s, cell) in ds.cells[r].iter_mut().enumerate() {
                let v = 10.0
                    + 1.8 * (r as f64)
                    + 2.2 * ((c / 2) as f64)
                    + 0.9 * ((c % 2) as f64)
                    + 0.7 * (s as f64)
                    + (((r * 3 + c * 5 + s) % 4) as f64 - 1.5) * 0.25;
                *cell = Cell::number(v);
            }
        }
    }
    let sh = DataSheet::new("rm3-drop-tp", "3-way RM drop TP", TableArchetype::Grouped(g)).unwrap();
    let kind = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        three_way_rm_factors: Some([false, false, true]),
        residual_covariance: ResidualCovariance::Unstructured,
        ..Default::default()
    });
    let rs = run_kind(&sh, kind).expect("three-way RM Unstructured REML");
    let cl = rs.checklist.iter().find(|c| c.assumption == "Unstructured covariance REML").expect("Unstructured checklist");
    assert_eq!(cl.status, ChecklistStatus::Warn, "all-missing timepoint must warn in 3-way RM REML: {cl:?}");
    assert!(cl.explanation.contains("Week 3"), "expected dropped timepoint 'Week 3' in checklist: {}", cl.explanation);
    for tab_id in ["unstructured-reml-covariance", "unstructured-reml-correlation"] {
        let tab = tab_by_id(&rs, tab_id);
        assert!(tab.footnotes.iter().any(|f| f.contains("Week 3")), "expected dropped timepoint 'Week 3' in {tab_id} footnotes: {:?}", tab.footnotes);
    }
}

#[test]
fn unstructured_reml_rank_deficient_fallback_caps_df_and_drops_reml_labels() {
    // 4 subjects x 5 timepoints: n_clusters (4) < t_obs (5) triggers non-REML shrinkage fallback.
    let mut ct = ColumnTable::new(ColumnDesignHint::default(), 5, 4).unwrap();
    let mut y = Vec::new();
    let mut c_ids = Vec::new();
    let mut t_ids = Vec::new();
    for s in 0..4_usize {
        for (t, ds) in ct.data_sets.iter_mut().enumerate() {
            let v = 10.0 + (s as f64) * 2.5 + (t as f64) * 1.4 + (((s * 5 + t * 3) % 4) as f64) * 0.2;
            ds.cells[s][0] = Cell::number(v);
            y.push(v);
            c_ids.push(s);
            t_ids.push(t);
        }
    }
    let labels: Vec<String> = (1..=5).map(|i| format!("T{i}")).collect();
    let fit = fit_unstructured_rm_reml(&sum_contrast_one_way_matrix(&t_ids, 5), &y, &c_ids, &t_ids, &labels, &[("Time", 1, 4)]).unwrap();
    assert!(!fit.converged, "non-REML shrinkage fallback must not report converged=true");
    assert_eq!(fit.iterations, 0);
    assert!(
        fit.fixed_terms[0].den_df.is_some_and(|d| d <= 3.0),
        "den_df must be capped at between-subject df <= 3, got {:?}",
        fit.fixed_terms[0].den_df
    );
    assert!(fit.reml_log_lik.is_nan() && fit.aic.is_nan() && fit.bic.is_nan(), "non-REML fallback must report NaN logLik/AIC/BIC");
    assert!(fit.satterthwaite_df[0].is_nan() && fit.kenward_roger_df[0].is_nan(), "non-REML fallback must report NaN KR/Sat df");

    let sh = DataSheet::new("un-fallback", "Unstructured Fallback", TableArchetype::Column(ct)).unwrap();
    let rs = run_kind(
        &sh,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            residual_covariance: ResidualCovariance::Unstructured,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
        }),
    )
    .unwrap();
    let rm_tab = tab_by_id(&rs, "rm-one-way-anova");
    assert!(rm_tab.title.contains("Shrinkage Fallback"), "title must disclose shrinkage fallback: {}", rm_tab.title);
    assert!(!rm_tab.title.contains("Mixed-Effects REML"), "title must not claim Mixed-Effects REML: {}", rm_tab.title);
    assert!(
        rs.scalars.iter().all(|s| s.key != "REML AIC" && s.key != "Kenward-Roger df"),
        "must omit REML AIC/KR scalars on fallback: {:?}",
        rs.scalars
    );
    let cl = rs.checklist.iter().find(|c| c.assumption == "Unstructured covariance REML").expect("unstructured checklist");
    assert!(cl.explanation.contains("CompoundSymmetry"), "checklist should recommend CompoundSymmetry: {}", cl.explanation);
}
