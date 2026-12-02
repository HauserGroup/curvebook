//! REML mixed-effects, unstructured covariance, compound-symmetry, Satterthwaite & Kenward-Roger,
//! split-plot, nested, and repeated-measures ANOVA D1 oracle tests.

use crate::common::{grouped_sheet_fill, run_kind};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, ColumnDesignHint, ColumnTable, ConfidenceLevel, DataSheet, FactorialAnovaSpec, GroupedTable,
    MixedModelDfMethod, MultiplicityMethod, MultiplicitySpec, NestedAnalysisSpec, NestedTable, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign,
    ResidualCovariance, ResultCell, ResultTabKind, SheetId, SubcolumnMode, SumOfSquaresType, TableArchetype,
};
use curvebook_math::linalg::{DenseMatrix, sym_eigen};
use curvebook_stats::StatsError;
use curvebook_stats::anova::{
    FactorialObservations, RmSphericityCorrection, UnstructuredFallbackReason, compute_anova_effect_sizes, compute_anova_effect_sizes_for_n,
    fit_factorial_anova, fit_multi_vc_reml, fit_random_intercept_reml, fit_rm_two_way_anova, fit_rm_two_way_anova_with_sphericity,
    fit_rm_two_way_split_plot_anova, fit_unstructured_rm_reml, kruskal_wallis_test, nested_one_way_anova_with_df_method, run_factorial_anova,
    run_nested_analysis, run_one_way_anova, variance_homogeneity_tests,
};
use curvebook_testkit::assert_approx_eq;

fn sum_contrast_one_way_matrix(tps: &[usize], t_levels: usize) -> DenseMatrix {
    let mut raw = Vec::with_capacity(tps.len() * t_levels);
    for &tp in tps {
        raw.push(1.0);
        for col in 0..(t_levels - 1) {
            if tp == t_levels - 1 {
                raw.push(-1.0);
            } else if tp == col {
                raw.push(1.0);
            } else {
                raw.push(0.0);
            }
        }
    }
    DenseMatrix::from_row_major(tps.len(), t_levels, raw).unwrap()
}
fn extract_cov_grid(tab: &curvebook_doc::ResultTab) -> Vec<Vec<f64>> {
    tab.rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|c| {
                    assert!(matches!(c, ResultCell::Number { .. }), "expected numeric covariance/correlation cell, got {c:?}");
                    match c {
                        ResultCell::Number { value, .. } => *value,
                        _ => f64::NAN,
                    }
                })
                .collect()
        })
        .collect()
}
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
    assert_approx_eq(fit.reml_log_lik, -39.351_648_260_674_99, 1e-4, 1e-4, "Oracle1 logLik");

    // Exact analytical Hotelling T^2 equivalence: F = 17.066630776420915, df1 = 3, df2 = C - t + 1 = 7.
    assert_approx_eq(fit.fixed_terms[0].f_statistic.unwrap(), 17.066_630_776_420_915, 1e-5, 1e-6, "Oracle1 Hotelling F_KR");
    assert_approx_eq(fit.satterthwaite_df[0], 9.0, 1e-5, 1e-5, "Oracle1 nu_Sat");
    assert_approx_eq(fit.kenward_roger_df[0], 7.0, 1e-5, 1e-5, "Oracle1 Hotelling nu_KR");
    assert_approx_eq(fit.fixed_terms[0].p_value.unwrap(), 0.001_337_46, 1e-6, 1e-4, "Oracle1 p");

    let exp_sigma: [[f64; 4]; 4] = [
        [0.852_117_699_295_783, 0.750_320_129_673_608, -0.160_870_213_620_055, -2.961_804_531_457_644],
        [0.750_320_129_673_608, 3.184_719_126_485_574, 0.312_370_613_381_618, -0.416_194_933_179_488],
        [-0.160_870_213_620_055, 0.312_370_613_381_618, 3.159_107_648_101_08, 3.401_672_459_015_9],
        [-2.961_804_531_457_644, -0.416_194_933_179_488, 3.401_672_459_015_9, 18.798_828_346_752_792],
    ];
    for i in 0..4 {
        for j in 0..4 {
            assert_approx_eq(fit.covariance_matrix[i][j], exp_sigma[i][j], 5e-4, 5e-4, &format!("Oracle1 Sigma[{i},{j}]"));
        }
    }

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
    let obs: &[(usize, usize, f64)] = &[
        (0, 0, 6.371),
        (0, 1, 6.651),
        (0, 3, 9.574),
        (1, 0, 4.435),
        (1, 2, 9.777),
        (1, 3, 7.115),
        (2, 0, 5.363),
        (2, 1, 7.627),
        (2, 2, 10.596),
        (2, 3, 2.325),
        (3, 0, 5.633),
        (3, 1, 9.024),
        (3, 2, 8.210),
        (4, 1, 7.437),
        (4, 2, 12.021),
        (4, 3, 11.144),
        (5, 0, 4.894),
        (5, 1, 3.420),
        (5, 2, 6.838),
        (5, 3, 7.632),
        (6, 0, 6.512),
        (6, 1, 5.200),
        (6, 2, 9.971),
        (7, 0, 4.905),
        (7, 1, 9.395),
        (7, 2, 14.174),
        (7, 3, 9.209),
        (8, 0, 7.018),
        (8, 2, 13.745),
        (8, 3, 6.576),
        (9, 0, 4.937),
        (9, 1, 4.772),
        (9, 2, 7.882),
        (9, 3, 10.215),
        (10, 0, 6.305),
        (10, 1, 8.417),
        (10, 3, 7.816),
        (11, 0, 7.287),
        (11, 1, 11.380),
        (11, 2, 9.445),
        (11, 3, 11.357),
    ];
    let c_ids: Vec<usize> = obs.iter().map(|r| r.0).collect();
    let t_ids: Vec<usize> = obs.iter().map(|r| r.1).collect();
    let y: Vec<f64> = obs.iter().map(|r| r.2).collect();
    let labels: Vec<String> = (1..=4).map(|k| format!("T{k}")).collect();
    let x = sum_contrast_one_way_matrix(&t_ids, 4);

    let fit = fit_unstructured_rm_reml(&x, &y, &c_ids, &t_ids, &labels, &[("Time", 1, 3)]).unwrap();
    assert!(fit.converged);
    assert_eq!(fit.fallback_reason, None);
    assert_approx_eq(fit.reml_log_lik, -46.162_436_773_863_48, 5e-4, 1e-4, "Oracle2 logLik");
    assert_approx_eq(fit.fixed_terms[0].f_statistic.unwrap(), 11.868_177_295_447_34, 1e-3, 1e-4, "Oracle2 F_KR");
    assert_approx_eq(fit.satterthwaite_df[0], 9.503_088_829_482_67, 1e-3, 1e-4, "Oracle2 nu_Sat");
    assert_approx_eq(fit.kenward_roger_df[0], 7.809_874_394_312_24, 1e-3, 1e-4, "Oracle2 nu_KR");
    assert_approx_eq(fit.fixed_terms[0].p_value.unwrap(), 0.002_779_428_67, 5e-6, 1e-3, "Oracle2 p");

    let exp_sigma: [[f64; 4]; 4] = [
        [0.895_309_019_836_032, 1.317_487_304_435_461, 0.494_551_791_633_832, 0.555_686_169_360_805],
        [1.317_487_304_435_461, 6.536_437_810_748_605, 3.156_703_276_207_105, 0.411_170_708_095_448],
        [0.494_551_791_633_832, 3.156_703_276_207_105, 5.628_159_129_062_982, -0.481_384_394_718_286],
        [0.555_686_169_360_805, 0.411_170_708_095_448, -0.481_384_394_718_286, 7.089_771_301_295_769],
    ];
    let exp_corr: [[f64; 4]; 4] = [
        [1.0, 0.544_614_741_152_458, 0.220_314_010_160_736, 0.220_560_122_675_057],
        [0.544_614_741_152_458, 1.0, 0.520_451_195_168_550, 0.060_399_798_253_551],
        [0.220_314_010_160_736, 0.520_451_195_168_550, 1.0, -0.076_206_621_856_629],
        [0.220_560_122_675_057, 0.060_399_798_253_551, -0.076_206_621_856_629, 1.0],
    ];
    for i in 0..4 {
        for j in 0..4 {
            assert_approx_eq(fit.covariance_matrix[i][j], exp_sigma[i][j], 2e-3, 1e-3, &format!("Oracle2 Sigma[{i},{j}]"));
            assert_approx_eq(fit.correlation_matrix[i][j], exp_corr[i][j], 2e-3, 1e-3, &format!("Oracle2 Corr[{i},{j}]"));
        }
    }

    // Nested-model dominance: unstructured REML log-likelihood strictly beats CompoundSymmetry.
    let cs = fit_random_intercept_reml(&x, &y, &c_ids, &[("Time", 1, 3)]).unwrap();
    assert!(fit.reml_log_lik > cs.reml_log_lik, "unstructured REML logLik ({}) must exceed CS logLik ({})", fit.reml_log_lik, cs.reml_log_lik);
}
#[test]
fn r34_oracle_3_split_plot_column_matched_grouped_table_matches_nlme_gls() {
    // D1 Provenance: R 4.5.2 nlme::gls + KR97 on 2-row x 4-col split-plot GroupedTable
    // (10 subjects per treatment arm, ColumnFactorMatched across 4 timepoints, 7 missing cells).
    let obs: &[(usize, usize, usize, f64)] = &[
        (0, 0, 0, 10.171),
        (0, 1, 0, 13.426),
        (0, 3, 0, 17.120),
        (0, 0, 1, 10.884),
        (0, 1, 1, 15.643),
        (0, 2, 1, 16.751),
        (0, 3, 1, 20.484),
        (1, 0, 0, 10.070),
        (1, 2, 0, 14.463),
        (1, 3, 0, 15.590),
        (1, 0, 1, 10.855),
        (1, 1, 1, 14.308),
        (1, 2, 1, 15.984),
        (1, 3, 1, 21.195),
        (2, 0, 0, 9.710),
        (2, 1, 0, 12.086),
        (2, 2, 0, 12.644),
        (2, 3, 0, 12.735),
        (2, 0, 1, 10.598),
        (2, 2, 1, 17.078),
        (2, 3, 1, 17.842),
        (3, 0, 0, 9.309),
        (3, 1, 0, 12.388),
        (3, 2, 0, 13.784),
        (3, 3, 0, 16.505),
        (3, 0, 1, 10.892),
        (3, 1, 1, 14.090),
        (3, 2, 1, 17.046),
        (3, 3, 1, 21.430),
        (4, 0, 0, 9.709),
        (4, 1, 0, 10.177),
        (4, 2, 0, 16.678),
        (4, 3, 0, 17.488),
        (4, 1, 1, 15.533),
        (4, 2, 1, 19.722),
        (4, 3, 1, 23.565),
        (5, 0, 0, 9.403),
        (5, 1, 0, 13.275),
        (5, 2, 0, 13.249),
        (5, 3, 0, 16.850),
        (5, 1, 1, 15.501),
        (5, 2, 1, 20.713),
        (5, 3, 1, 24.633),
        (6, 0, 0, 10.600),
        (6, 1, 0, 12.199),
        (6, 2, 0, 15.613),
        (6, 3, 0, 15.496),
        (6, 0, 1, 8.493),
        (6, 1, 1, 13.399),
        (6, 2, 1, 17.897),
        (6, 3, 1, 22.537),
        (7, 0, 0, 7.567),
        (7, 1, 0, 7.726),
        (7, 2, 0, 10.380),
        (7, 3, 0, 12.727),
        (7, 0, 1, 10.500),
        (7, 2, 1, 17.632),
        (7, 3, 1, 22.337),
        (8, 0, 0, 9.685),
        (8, 1, 0, 11.566),
        (8, 2, 0, 13.797),
        (8, 3, 0, 18.048),
        (8, 0, 1, 9.104),
        (8, 1, 1, 13.709),
        (8, 2, 1, 19.417),
        (8, 3, 1, 26.140),
        (9, 0, 0, 10.399),
        (9, 1, 0, 12.358),
        (9, 3, 0, 14.740),
        (9, 0, 1, 10.717),
        (9, 1, 1, 15.023),
        (9, 2, 1, 17.997),
        (9, 3, 1, 22.298),
    ];
    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(10), 4, 2).unwrap();
    grouped.row_factor_title = String::from("Group");
    grouped.column_factor_title = String::from("Timepoint");
    grouped.row_titles = vec![String::from("Control"), String::from("Treated")];
    for c in 0..4 {
        grouped.data_sets[c].title = format!("W{}", c + 1);
    }
    for &(s, c, r, y) in obs {
        grouped.data_sets[c].cells[r][s] = Cell::number(y);
    }

    let ds_id = SheetId::new("g-split-un");
    let sheet = DataSheet::new(ds_id.clone(), "SplitPlot Unstructured", TableArchetype::Grouped(grouped)).unwrap();
    let fac_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        residual_covariance: ResidualCovariance::Unstructured,
        ..FactorialAnovaSpec::default()
    };
    let spec = AnalysisSpec::new("an-split-un", ds_id, AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap();
    let res = run_factorial_anova(&sheet, &spec, &fac_spec).unwrap();
    let scalar = |k: &str| res.scalars.iter().find(|s| s.key == k).map(|s| s.value).unwrap();

    assert_approx_eq(scalar("REML log-likelihood"), -58.855_282_374_891_84, 5e-4, 1e-4, "SplitPlot logLik");
    assert_approx_eq(scalar("Group: F"), 49.402_631_992_718_19, 1e-2, 1e-4, "SplitPlot F_Group");
    assert_approx_eq(scalar("Group: Satterthwaite df"), 17.946_724_786_416_87, 1e-2, 5e-4, "SplitPlot Sat_Group");
    assert_approx_eq(scalar("Group: Kenward-Roger df"), 17.946_724_786_416_87, 1e-2, 5e-4, "SplitPlot KR_Group");
    assert_approx_eq(scalar("Group: P"), 1.495_365_4e-6, 1e-7, 2e-3, "SplitPlot P_Group");

    assert_approx_eq(scalar("Timepoint: F"), 110.198_796_574_603_78, 2e-2, 1e-4, "SplitPlot F_Time");
    assert_approx_eq(scalar("Timepoint: Satterthwaite df"), 16.942_325_765_385_55, 1e-2, 5e-4, "SplitPlot Sat_Time");
    assert_approx_eq(scalar("Timepoint: Kenward-Roger df"), 14.805_710_844_222_21, 1e-2, 5e-4, "SplitPlot KR_Time");
    assert_approx_eq(scalar("Timepoint: P"), 2.363_291e-10, 1e-11, 5e-3, "SplitPlot P_Time");

    assert_approx_eq(scalar("Group × Timepoint: F"), 11.142_726_923_477_96, 5e-3, 2e-4, "SplitPlot F_Inter");
    assert_approx_eq(scalar("Group × Timepoint: Kenward-Roger df"), 14.805_710_844_222_2, 1e-2, 5e-4, "SplitPlot KR_Inter");
    assert_approx_eq(scalar("Group × Timepoint: P"), 0.000_439_08, 2e-6, 2e-3, "SplitPlot P_Inter");

    let cov_tab = res.tabs.iter().find(|t| t.id == "unstructured-reml-covariance").unwrap();
    let corr_tab = res.tabs.iter().find(|t| t.id == "unstructured-reml-correlation").unwrap();
    assert_eq!(cov_tab.kind, ResultTabKind::CovarianceMatrix);
    assert_eq!(corr_tab.kind, ResultTabKind::CovarianceMatrix);
    let cov_grid = extract_cov_grid(cov_tab);
    assert_eq!(cov_grid.len(), 4);
    assert_approx_eq(cov_grid[0][0], 0.762_368_282_347_766, 2e-3, 1e-3, "SplitPlot Sigma[0,0]");
    assert_approx_eq(cov_grid[2][3], 2.360_240_039_452_824, 2e-3, 1e-3, "SplitPlot Sigma[2,3]");
    assert_approx_eq(cov_grid[3][3], 4.347_783_375_225_633, 5e-3, 1e-3, "SplitPlot Sigma[3,3]");
}
#[test]
fn r34_oracle_4_both_factors_matched_2x3_6x6_unstructured_matches_nlme_gls() {
    // D1 Provenance: R 4.5.2 nlme::gls + KR97 on BothFactorsMatched 2x3 GroupedTable
    // (14 subjects, full 6x6 unstructured covariance, 9 missing observations).
    let obs: &[(usize, usize, usize, f64)] = &[
        (0, 0, 0, 7.034),
        (0, 1, 0, 11.573),
        (0, 2, 0, 14.216),
        (0, 1, 1, 16.038),
        (0, 2, 1, 19.509),
        (1, 0, 0, 8.222),
        (1, 1, 0, 10.990),
        (1, 0, 1, 8.423),
        (1, 1, 1, 12.663),
        (1, 2, 1, 17.032),
        (2, 0, 0, 8.868),
        (2, 1, 0, 10.872),
        (2, 2, 0, 15.615),
        (2, 0, 1, 8.718),
        (2, 2, 1, 19.966),
        (3, 0, 0, 6.123),
        (3, 1, 0, 9.059),
        (3, 2, 0, 12.362),
        (3, 0, 1, 6.961),
        (3, 1, 1, 11.742),
        (3, 2, 1, 17.050),
        (4, 1, 0, 10.251),
        (4, 2, 0, 12.603),
        (4, 0, 1, 7.597),
        (4, 1, 1, 14.295),
        (4, 2, 1, 22.086),
        (5, 0, 0, 8.405),
        (5, 1, 0, 13.860),
        (5, 2, 0, 14.557),
        (5, 1, 1, 17.447),
        (5, 2, 1, 20.801),
        (6, 0, 0, 7.540),
        (6, 1, 0, 10.918),
        (6, 2, 0, 11.508),
        (6, 0, 1, 7.745),
        (6, 1, 1, 13.331),
        (6, 2, 1, 14.999),
        (7, 0, 0, 7.563),
        (7, 1, 0, 10.242),
        (7, 2, 0, 11.894),
        (7, 0, 1, 7.775),
        (7, 1, 1, 12.527),
        (8, 0, 0, 7.548),
        (8, 1, 0, 10.290),
        (8, 2, 0, 10.397),
        (8, 0, 1, 6.201),
        (8, 1, 1, 12.830),
        (8, 2, 1, 16.790),
        (9, 0, 0, 7.288),
        (9, 1, 0, 11.150),
        (9, 2, 0, 12.040),
        (9, 0, 1, 7.811),
        (9, 2, 1, 18.316),
        (10, 0, 0, 7.618),
        (10, 1, 0, 10.046),
        (10, 2, 0, 13.116),
        (10, 0, 1, 7.533),
        (10, 1, 1, 12.023),
        (10, 2, 1, 16.636),
        (11, 0, 0, 7.201),
        (11, 1, 0, 9.008),
        (11, 2, 0, 12.377),
        (11, 1, 1, 15.046),
        (11, 2, 1, 17.786),
        (12, 0, 0, 7.379),
        (12, 1, 0, 11.322),
        (12, 2, 0, 16.306),
        (12, 0, 1, 9.373),
        (12, 1, 1, 16.168),
        (12, 2, 1, 18.091),
        (13, 0, 0, 8.052),
        (13, 1, 0, 9.900),
        (13, 0, 1, 8.792),
        (13, 1, 1, 14.031),
        (13, 2, 1, 18.186),
    ];
    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(14), 3, 2).unwrap();
    grouped.row_factor_title = String::from("Drug");
    grouped.column_factor_title = String::from("Dose");
    grouped.row_titles = vec![String::from("Veh"), String::from("Act")];
    grouped.data_sets[0].title = String::from("Low");
    grouped.data_sets[1].title = String::from("Mid");
    grouped.data_sets[2].title = String::from("High");
    for &(s, c, r, y) in obs {
        grouped.data_sets[c].cells[r][s] = Cell::number(y);
    }

    let ds_id = SheetId::new("g-both-un");
    let sheet = DataSheet::new(ds_id.clone(), "BothMatched Unstructured", TableArchetype::Grouped(grouped)).unwrap();
    let fac_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        residual_covariance: ResidualCovariance::Unstructured,
        ..FactorialAnovaSpec::default()
    };
    let spec = AnalysisSpec::new("an-both-un", ds_id, AnalysisKind::FactorialAnova(fac_spec.clone())).unwrap();
    let res = run_factorial_anova(&sheet, &spec, &fac_spec).unwrap();
    let scalar = |k: &str| res.scalars.iter().find(|s| s.key == k).map(|s| s.value).unwrap();

    assert_approx_eq(scalar("REML log-likelihood"), -43.645_038_667_826_17, 1e-3, 1e-4, "BothMatched logLik");
    assert_approx_eq(scalar("Drug: F"), 140.500_151_804_572_8, 5e-2, 5e-4, "BothMatched F_Drug");
    assert_approx_eq(scalar("Drug: Kenward-Roger df"), 12.719_849_702_508_15, 1e-2, 5e-4, "BothMatched KR_Drug");
    assert_approx_eq(scalar("Dose: F"), 304.884_669_175_560_1, 1e-1, 5e-4, "BothMatched F_Dose");
    assert_approx_eq(scalar("Dose: Kenward-Roger df"), 11.711_779_481_914_91, 1e-2, 1e-3, "BothMatched KR_Dose");
    assert_approx_eq(scalar("Drug × Dose: F"), 32.334_661_362_381_35, 2e-2, 5e-4, "BothMatched F_Inter");
    assert_approx_eq(scalar("Drug × Dose: Kenward-Roger df"), 11.545_660_806_703_91, 1e-2, 1e-3, "BothMatched KR_Inter");

    let cov_tab = res.tabs.iter().find(|t| t.id == "unstructured-reml-covariance").unwrap();
    assert_eq!(cov_tab.column_headers.len(), 6);
    let cov_grid = extract_cov_grid(cov_tab);
    assert_approx_eq(cov_grid[0][0], 0.461_167_598_399_404, 2e-3, 2e-3, "BothMatched Sigma[0,0]");
    assert_approx_eq(cov_grid[2][2], 3.188_556_142_887_321, 5e-3, 2e-3, "BothMatched Sigma[2,2]");
    assert_approx_eq(cov_grid[5][5], 3.694_711_204_546_756, 5e-3, 2e-3, "BothMatched Sigma[5,5]");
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
    assert_approx_eq(fit.reml_log_lik, -49.981_453_239_617_99, 1e-3, 1e-4, "Oracle5 logLik");
    assert_approx_eq(fit.fixed_terms[0].f_statistic.unwrap(), 43.755_100_273_105_59, 5e-2, 1e-3, "Oracle5 F_KR");
    assert_approx_eq(fit.satterthwaite_df[0], 12.866_290_198_387_55, 2e-2, 1e-3, "Oracle5 nu_Sat");
    assert_approx_eq(fit.kenward_roger_df[0], 10.216_563_497_929_79, 2e-2, 1e-3, "Oracle5 nu_KR");
    assert_approx_eq(fit.fixed_terms[0].p_value.unwrap(), 2.172_863e-6, 5e-7, 1e-2, "Oracle5 p");
    assert_approx_eq(fit.covariance_matrix[0][0], 0.327_669_587_909_473, 2e-3, 2e-3, "Oracle5 Sigma[0,0]");
    assert_approx_eq(fit.covariance_matrix[3][3], 6.925_672_713_847_423, 2e-2, 2e-3, "Oracle5 Sigma[3,3]");
    assert_approx_eq(fit.covariance_matrix[4][4], 5.034_863_470_110_342, 2e-2, 2e-3, "Oracle5 Sigma[4,4]");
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
    for c in 0..3 {
        grouped.data_sets[c].cells[0][0] = Cell::number(10.0 + (c as f64) * 2.0);
        grouped.data_sets[c].cells[1][0] = Cell::number(14.0 + (c as f64) * 2.1);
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
    for r in 0..2 {
        for c in 0..2 {
            for s in 0..3 {
                grouped.data_sets[c].cells[r][s] = Cell::number(10.0 + (r as f64) * 2.0 + (c as f64) * 3.0 + (s as f64) * 0.25);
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
fn lcg_next_norm(state: &mut u64) -> f64 {
    let mut u01 = || {
        *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((*state >> 11) as f64) / ((1_u64 << 53) as f64)
    };
    (-2.0 * u01().max(1e-12).ln()).sqrt() * (std::f64::consts::TAU * u01()).cos()
}
#[test]
fn r34_aud05_unstructured_caps_and_mcar_indefinite_scatter() {
    // AUD-05-14: Fisher budget / timepoint caps & rank-deficient fallback skip Fisher allocation (contracted Hotelling T^2 verified in r34_oracle_1).
    let mut tab40 = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 40, 50).unwrap();
    for c in 0..40 {
        for r in 0..50 {
            tab40.data_sets[c].cells[r][0] = Cell::number(10.0 + 0.1 * c as f64 + 0.3 * r as f64 + ((r * 7 + c * 13) % 5) as f64 * 0.05);
        }
    }
    assert!(matches!(
        run_kind(
            &DataSheet::new("col40", "Col40", TableArchetype::Column(tab40)).unwrap(),
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
                mixed_effects_reml: true,
                residual_covariance: ResidualCovariance::Unstructured,
                ..Default::default()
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
        let (mut grid, mut c_ids, mut t_ids, mut y) = ([[None; 4]; 15], Vec::new(), Vec::new(), Vec::new());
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
                let (mut acc, mut cnt) = (0.0, 0_usize);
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
    for r in 0..4 {
        g.row_titles[r] = format!("Day {}", r + 1);
        for c in 0..2 {
            for s in 0..6 {
                g.data_sets[c].cells[r][s] =
                    Cell::number(10.0 + 1.5 * r as f64 + 2.0 * c as f64 + 0.8 * s as f64 + (((r * 3 + c * 5 + s) % 4) as f64 - 1.5) * 0.25);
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
    let (mut c5, mut t5, mut y5) = (Vec::new(), Vec::new(), Vec::new());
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
fn find_term<'a>(terms: &'a [curvebook_stats::anova::FactorialAnovaTerm], name: &str) -> &'a curvebook_stats::anova::FactorialAnovaTerm {
    let found = terms.iter().find(|t| t.name == name);
    assert!(found.is_some(), "missing term `{name}` in {terms:?}");
    found.unwrap()
}
fn cluster_g_matrix(cluster_ids: &[usize]) -> (DenseMatrix, usize) {
    let n = cluster_ids.len();
    let mut map = std::collections::BTreeMap::<usize, usize>::new();
    let mut mapped = Vec::with_capacity(n);
    for &c in cluster_ids {
        let next = map.len();
        mapped.push(*map.entry(c).or_insert(next));
    }
    let mut g = vec![0.0_f64; n * n];
    for i in 0..n {
        g[i * n + i] = 1.0;
        for j in (i + 1)..n {
            if mapped[i] == mapped[j] {
                g[i * n + j] = 1.0;
                g[j * n + i] = 1.0;
            }
        }
    }
    (DenseMatrix::from_row_major(n, n, g).unwrap(), map.len())
}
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

    assert_approx_eq(reml.sigma2_random, 5.622_667_106_009_42, 1e-4, 1e-4, "1-RI unbalanced s2_u");
    assert_approx_eq(reml.sigma2_error, 0.156_760_539_128_263, 1e-5, 1e-4, "1-RI unbalanced s2_e");

    // Multi-df term grp (q = 2): note nu_sat != heuristic 2/Var(log v), and KR adjusts F + df.
    assert_approx_eq(reml.fixed_terms[0].f_statistic.unwrap(), 46.516_167_943_630_7, 1e-3, 1e-4, "grp F_KR");
    assert_approx_eq(reml.satterthwaite_df[0], 8.127_722_012_259_74, 1e-3, 1e-4, "grp nu_Sat");
    assert_approx_eq(reml.kenward_roger_df[0], 8.127_934_132_195_78, 1e-3, 1e-4, "grp nu_KR");
    assert_approx_eq(reml.fixed_terms[0].p_value.unwrap(), 3.546_785_615_422_03e-5, 1e-7, 1e-3, "grp p_KR");

    // Single-df covariate x_cov (q = 1): KR identity nu_KR == nu_Sat == 2/A2 (no fake 1/(1+1/(c-1)) shrink).
    assert_approx_eq(reml.fixed_terms[1].f_statistic.unwrap(), 69.953_046_353_934_9, 1e-3, 1e-4, "x_cov F_KR");
    assert_approx_eq(reml.satterthwaite_df[1], 8.125_720_929_319_66, 1e-3, 1e-4, "x_cov nu_Sat");
    assert_approx_eq(reml.kenward_roger_df[1], 8.125_720_929_319_66, 1e-3, 1e-4, "x_cov nu_KR");
    assert_approx_eq(reml.fixed_terms[1].p_value.unwrap(), 2.885_470_144_059_55e-5, 1e-7, 1e-3, "x_cov p_KR");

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
    assert_approx_eq(bnd.sigma2_error, 0.278_222_222_222_222, 1e-6, 1e-6, "boundary s2_e");
    assert_approx_eq(bnd.fixed_terms[0].f_statistic.unwrap(), 284.671_725_239_617, 1e-3, 1e-4, "boundary F_KR");
    assert_approx_eq(bnd.satterthwaite_df[0], 14.0, 1e-3, 1e-4, "boundary nu_Sat == 14");
    assert_approx_eq(bnd.kenward_roger_df[0], 14.0, 1e-3, 1e-4, "boundary nu_KR == 14");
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
    assert_approx_eq(scalar("REML sigma^2 (subject)"), 4.464_884_941_512_92, 1e-3, 1e-3, "4-stratum s2_S");
    assert_approx_eq(scalar("REML sigma^2 (subject × Timepoint)"), 0.088_333_824_264_694, 1e-3, 1e-2, "4-stratum s2_SA");
    assert_approx_eq(scalar("REML sigma^2 (subject × Treatment)"), 0.008_785_904_276_616, 1e-3, 1e-1, "4-stratum s2_SB");
    assert_approx_eq(scalar("REML sigma^2 (residual)"), 0.047_890_562_833_143, 1e-3, 2e-2, "4-stratum s2_e");
    assert_approx_eq(scalar("REML log-likelihood"), -4.692_444_027_256_86, 1e-3, 1e-3, "4-stratum ll");

    // In GroupedTable, row factor is Timepoint (df=2) and col factor is Treatment (df=1).
    assert_approx_eq(scalar("Timepoint: F"), 761.232_872_969_742, 0.5, 1e-3, "4-stratum F_Timepoint");
    assert_approx_eq(scalar("Timepoint: Satterthwaite df"), 13.836_006_561_939_1, 5e-3, 1e-3, "4-stratum Sat Timepoint");
    assert_approx_eq(scalar("Timepoint: Kenward-Roger df"), 13.835_965_188_095_6, 5e-3, 1e-3, "4-stratum KR Timepoint");
    assert_approx_eq(scalar("Timepoint: P"), 7.071_222_882_724_39e-15, 1e-16, 1e-2, "4-stratum P_Timepoint");

    assert_approx_eq(scalar("Treatment: F"), 4_698.468_491_241_58, 2.0, 1e-3, "4-stratum F_Treatment");
    assert_approx_eq(scalar("Treatment: Satterthwaite df"), 6.605_999_433_703_59, 5e-3, 1e-3, "4-stratum Sat Treatment");
    assert_approx_eq(scalar("Treatment: Kenward-Roger df"), 6.605_999_433_703_59, 5e-3, 1e-3, "4-stratum KR Treatment");
    assert_approx_eq(scalar("Treatment: P"), 1.131_360_780_211_14e-10, 1e-12, 1e-2, "4-stratum P_Treatment");

    assert_approx_eq(scalar("Timepoint × Treatment: F"), 150.392_411_809_038, 0.5, 1e-3, "4-stratum F_interaction");
    assert_approx_eq(scalar("Timepoint × Treatment: Satterthwaite df"), 11.969_170_905_415_0, 5e-3, 1e-3, "4-stratum Sat interaction");
    assert_approx_eq(scalar("Timepoint × Treatment: Kenward-Roger df"), 11.972_359_139_826_7, 5e-3, 1e-3, "4-stratum KR interaction");
    assert_approx_eq(scalar("Timepoint × Treatment: P"), 3.291_687_452_482_49e-9, 1e-10, 1e-2, "4-stratum P_interaction");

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
    assert_approx_eq(mres.sigma2_error, 0.022_842_973_707_870, 1e-4, 1e-3, "boundary multi-vc s2_e");
    assert_approx_eq(mres.variance_components[0].1, 2.244_879_385_480_74, 1e-3, 1e-3, "boundary multi-vc s2_S");
    assert_approx_eq(mres.variance_components[2].1, 0.231_217_150_640_683, 1e-3, 1e-2, "boundary multi-vc s2_SC");
    assert_approx_eq(mres.fixed_terms[0].f_statistic.unwrap(), 4_526.512_854_332_38, 2.0, 1e-3, "boundary multi-vc F_row");
    assert_approx_eq(mres.satterthwaite_df[0], 12.705_998_500_826_6, 5e-3, 1e-3, "boundary multi-vc Sat_row");
    assert_approx_eq(mres.kenward_roger_df[0], 12.701_238_782_279_8, 5e-3, 1e-3, "boundary multi-vc KR_row");
    assert_approx_eq(mres.fixed_terms[1].f_statistic.unwrap(), 189.377_731_822_396, 0.2, 1e-3, "boundary multi-vc F_col");
    assert_approx_eq(mres.kenward_roger_df[1], 6.992_501_735_805_26, 5e-3, 1e-3, "boundary multi-vc KR_col");
}
// ============================================================================
// R3.5 #2: Nested ANOVA Post-hoc Uses Group-Mean Variance (Not Pooled / n_rep)
// ============================================================================

#[test]
fn r35_2_nested_posthoc_uses_hierarchical_group_mean_variance_oracle() {
    // D1 Provenance: R 4.5.2 + Sokal & Rohlf / Montgomery hierarchical group-mean variance
    // Var(mean_g) = sigma_u^2 * sum_j(n_{gj}^2) / N_g^2 + sigma_e^2 / N_g on balanced AND unbalanced nested tables.
    let mut nt = NestedTable::new(3, 4, 5).unwrap();
    let groups_vals = [
        [[10.1, 10.3, 9.8, 10.0, 10.2], [14.2, 14.5, 13.9, 14.1, 14.3], [8.4, 8.6, 8.1, 8.5, 8.3], [19.1, 19.3, 18.8, 19.0, 19.2]],
        [[15.2, 15.5, 14.9, 15.1, 15.4], [18.1, 18.4, 17.9, 18.2, 18.0], [12.3, 12.6, 12.1, 12.4, 12.2], [21.4, 21.7, 21.1, 21.5, 21.3]],
        [[22.1, 22.4, 21.8, 22.0, 22.3], [26.2, 26.5, 25.9, 26.1, 26.4], [19.5, 19.8, 19.2, 19.6, 19.4], [31.0, 31.3, 30.8, 31.1, 31.2]],
    ];
    for g in 0..3 {
        nt.groups[g].title = format!("G{}", g + 1);
        for b in 0..4 {
            for r in 0..5 {
                nt.groups[g].cells[r][b] = Cell::number(groups_vals[g][b][r]);
            }
        }
    }

    let ds_id = SheetId::new("n-posthoc");
    let sheet = DataSheet::new(ds_id.clone(), "Nested 3x4x5", TableArchetype::Nested(nt)).unwrap();
    let nspec = NestedAnalysisSpec {
        two_group_t_test: false,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::TukeyHsd,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..NestedAnalysisSpec::default()
    };
    let spec = AnalysisSpec::new("an-nest-tuk", ds_id, AnalysisKind::NestedComparison(nspec.clone())).unwrap();
    let res = run_nested_analysis(&sheet, &spec, &nspec).unwrap();

    // Verify exact Tukey-adjusted p-values from exact REML variance components (s2_u = 21.15008333,
    // s2_e = 0.04525, tau = 467.4) and hierarchical SE_diff = 3.252625 on df_KR = 9.0:
    // G1-G2 p_tukey = 0.494566037034, G1-G3 p_tukey = 0.013762765366, G2-G3 p_tukey = 0.085206640850.
    assert_eq!(res.pairwise_comparisons.len(), 3);
    assert_approx_eq(res.pairwise_comparisons[0].raw_p_or_q, 0.494_566_037_034, 1e-5, 1e-4, "Nested Tukey G1-G2");
    assert_approx_eq(res.pairwise_comparisons[1].raw_p_or_q, 0.013_762_765_366, 1e-5, 1e-4, "Nested Tukey G1-G3");
    assert_approx_eq(res.pairwise_comparisons[2].raw_p_or_q, 0.085_206_640_850, 1e-5, 1e-4, "Nested Tukey G2-G3");

    // Unbalanced nested table: 3 groups with (4, 3, 5) biological subclusters and varying technical replicates (2..5).
    let mut nt_unb = NestedTable::new(3, 5, 5).unwrap();
    let unb_data: [&[&[f64]]; 3] = [
        &[&[10.1, 10.3, 9.8], &[14.2, 14.5, 13.9, 14.1], &[8.4, 8.6], &[19.1, 19.3, 18.8, 19.0, 19.2]],
        &[&[15.2, 15.5, 14.9, 15.1], &[18.1, 18.4, 17.9], &[12.3, 12.6, 12.1]],
        &[&[22.1, 22.4], &[26.2, 26.5, 25.9, 26.1], &[19.5, 19.8, 19.2], &[31.0, 31.3, 30.8], &[24.0, 24.2, 23.9, 24.1]],
    ];
    for (g, clusters) in unb_data.iter().enumerate() {
        nt_unb.groups[g].title = format!("U{}", g + 1);
        for (b, reps) in clusters.iter().enumerate() {
            for (r, &v) in reps.iter().enumerate() {
                nt_unb.groups[g].cells[r][b] = Cell::number(v);
            }
        }
    }
    let ds_unb = SheetId::new("n-unb-post");
    let sheet_unb = DataSheet::new(ds_unb.clone(), "Nested Unbalanced", TableArchetype::Nested(nt_unb)).unwrap();

    let tuk_spec = NestedAnalysisSpec {
        two_group_t_test: false,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::TukeyHsd,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..NestedAnalysisSpec::default()
    };
    let res_tuk = run_nested_analysis(
        &sheet_unb,
        &AnalysisSpec::new("an-unb-tuk", ds_unb.clone(), AnalysisKind::NestedComparison(tuk_spec.clone())).unwrap(),
        &tuk_spec,
    )
    .unwrap();
    // Exact REML GLS + Kenward-Roger (1997) Phi_A / df Tukey studentized-range p-values (AUD-05-20; R stats::ptukey):
    // U1-U2: diff=-2.257205, SE_KR=3.217393, df_KR=8.9994 -> p_tukey = 0.768597853075
    // U1-U3: diff=-11.645277, SE_KR=2.825930, df_KR=9.0002 -> p_tukey = 0.006581384112
    // U2-U3: diff=-9.388071, SE_KR=3.076434, df_KR=8.9996 -> p_tukey = 0.033357239531
    assert_approx_eq(res_tuk.pairwise_comparisons[0].raw_p_or_q, 0.768_597_853_075, 1e-5, 1e-4, "Unbal Nested REML GLS Tukey U1-U2");
    assert_approx_eq(res_tuk.pairwise_comparisons[1].raw_p_or_q, 0.006_581_384_112, 1e-5, 1e-4, "Unbal Nested REML GLS Tukey U1-U3");
    assert_approx_eq(res_tuk.pairwise_comparisons[2].raw_p_or_q, 0.033_357_239_531, 1e-5, 1e-4, "Unbal Nested REML GLS Tukey U2-U3");

    // Games-Howell assumes flat independent unequal-variance samples and is incompatible with nested REML (AUD-05-20).
    let gh_spec = NestedAnalysisSpec {
        two_group_t_test: false,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::GamesHowell,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..NestedAnalysisSpec::default()
    };
    let err_gh =
        run_nested_analysis(&sheet_unb, &AnalysisSpec::new("an-unb-gh", ds_unb, AnalysisKind::NestedComparison(gh_spec.clone())).unwrap(), &gh_spec)
            .unwrap_err();
    assert!(matches!(err_gh, curvebook_stats::StatsError::IncompatibleAnalysisSpec { .. }), "expected IncompatibleAnalysisSpec, got {err_gh:?}");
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

    // Check all three sphericity structures against R 4.5.2.
    let s_row = res_none.sphericities.row.as_ref().unwrap();
    assert_approx_eq(s_row.mauchly_w, 0.410_845_482_232, 1e-8, 1e-8, "RM3x4 Row W");
    assert_approx_eq(s_row.mauchly_chi2, 8.895_380_908_137, 1e-6, 1e-6, "RM3x4 Row chi2");
    assert_approx_eq(s_row.mauchly_p, 0.011_705_570_328, 1e-7, 1e-5, "RM3x4 Row mauchly_p");
    assert_approx_eq(s_row.greenhouse_geisser_eps, 0.629_265_429_396, 1e-8, 1e-8, "RM3x4 Row GG");
    assert_approx_eq(s_row.huynh_feldt_eps, 0.672_504_840_676, 1e-8, 1e-8, "RM3x4 Row HF");

    let s_col = res_none.sphericities.column.as_ref().unwrap();
    assert_approx_eq(s_col.mauchly_w, 0.220_062_075_685, 1e-8, 1e-8, "RM3x4 Col W");
    assert_approx_eq(s_col.mauchly_chi2, 14.717_943_432_755, 1e-6, 1e-6, "RM3x4 Col chi2");
    assert_approx_eq(s_col.mauchly_p, 0.011_638_021_258, 1e-7, 1e-5, "RM3x4 Col mauchly_p");
    assert_approx_eq(s_col.greenhouse_geisser_eps, 0.552_162_025_698, 1e-8, 1e-8, "RM3x4 Col GG");
    assert_approx_eq(s_col.huynh_feldt_eps, 0.637_798_336_994, 1e-8, 1e-8, "RM3x4 Col HF");

    let s_int = res_none.sphericities.interaction.as_ref().unwrap();
    assert_approx_eq(s_int.mauchly_w, 0.026_622_102_074, 1e-8, 1e-8, "RM3x4 Int W");
    assert_approx_eq(s_int.mauchly_chi2, 31.828_340_750_050, 1e-6, 1e-6, "RM3x4 Int chi2");
    assert_approx_eq(s_int.mauchly_p, 0.045_162_131_088, 1e-6, 1e-5, "RM3x4 Int mauchly_p");
    assert_approx_eq(s_int.greenhouse_geisser_eps, 0.381_003_852_402, 1e-8, 1e-8, "RM3x4 Int GG");
    assert_approx_eq(s_int.huynh_feldt_eps, 0.486_426_915_190, 1e-8, 1e-8, "RM3x4 Int HF");

    // Check applied F and uncorrected / GG / HF p-values for all 3 terms.
    let exp_f = [244.422_081_059_023, 219.189_088_171_964, 29.196_518_079_570];
    let exp_p_unc = [9.450_977_031_560e-16, 7.403_586_378_690e-22, 8.593_372_416_268e-17];
    let exp_p_gg = [1.199_411_974_597e-10, 5.599_359_733_449e-13, 1.243_774_472_722e-7];
    let exp_p_hf = [3.034_372_645_866e-11, 1.110_872_861_822e-14, 3.325_388_047_640e-9];
    for idx in 0..3 {
        assert_approx_eq(res_none.anova.terms[idx].f_statistic.unwrap(), exp_f[idx], 1e-7, 1e-7, "RM3x4 F");
        assert_approx_eq(res_none.anova.terms[idx].p_value.unwrap(), exp_p_unc[idx], 1e-18, 1e-4, "RM3x4 p_unc");
        assert_approx_eq(res_gg.anova.terms[idx].p_value.unwrap(), exp_p_gg[idx], 1e-14, 1e-4, "RM3x4 p_GG");
        assert_approx_eq(res_hf.anova.terms[idx].p_value.unwrap(), exp_p_hf[idx], 1e-15, 1e-4, "RM3x4 p_HF");
    }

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
    assert_approx_eq(res_scaled.anova.terms[2].p_value.unwrap(), exp_p_gg[2], 1e-12, 1e-4, "1e-8 scale invariance GG P");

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
    for (r_idx, p_expected) in exp_p_gg.iter().enumerate() {
        let p_gg_cell = match sph_tab.rows[r_idx][6] {
            ResultCell::PValue { raw, .. } => raw,
            _ => f64::NAN,
        };
        assert_approx_eq(p_gg_cell, *p_expected, 1e-14, 1e-4, "rm-sphericity tab G-G P");
    }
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
    assert_approx_eq(sph.mauchly_w, 6.904_364_731_886_02e-2, 1e-8, 1e-8, "Split-plot Mauchly W");
    assert_approx_eq(sph.mauchly_chi2, 44.698_774_320_267_9, 1e-6, 1e-6, "Split-plot Mauchly chi2");
    assert_approx_eq(sph.mauchly_p, 1.670_537_188_090_64e-8, 1e-11, 1e-4, "Split-plot Mauchly p");
    assert_approx_eq(sph.greenhouse_geisser_eps, 4.320_567_649_415_32e-1, 1e-9, 1e-9, "Split-plot GG eps");
    // Lecoutre (1991, J. Educ. Stat. 16:371-372) split-plot correction uses (N - g + 1) = 19 in numerator.
    assert_approx_eq(sph.huynh_feldt_eps, 4.515_378_808_540_866e-1, 1e-9, 1e-9, "Split-plot HF eps");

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

    assert_approx_eq(sp_unc.anova.terms[0].p_value.unwrap(), 4.197_706_552_045e-10, 1e-13, 1e-4, "Split-plot Group p_unc");
    assert_approx_eq(sp_gg.anova.terms[0].p_value.unwrap(), 4.197_706_552_045e-10, 1e-13, 1e-4, "Split-plot Group p_GG unchanged");
    assert_approx_eq(sp_unc.anova.terms[1].p_value.unwrap(), 4.005_805_582_440e-36, 1e-37, 1e-3, "Split-plot Time p_unc");
    assert_approx_eq(sp_gg.anova.terms[1].p_value.unwrap(), 7.252_830_749_460e-17, 1e-18, 1e-4, "Split-plot Time p_GG");
    assert_approx_eq(sp_hf.anova.terms[1].p_value.unwrap(), 1.576_705_607_801e-17, 1e-18, 1e-4, "Split-plot Time p_HF");
    assert_approx_eq(sp_unc.anova.terms[2].p_value.unwrap(), 1.109_537_769_050e-6, 1e-9, 1e-4, "Split-plot Int p_unc");
    assert_approx_eq(sp_gg.anova.terms[2].p_value.unwrap(), 5.764_717_000_559e-4, 1e-7, 1e-4, "Split-plot Int p_GG");
    assert_approx_eq(sp_hf.anova.terms[2].p_value.unwrap(), 4.637_097_027_772e-4, 1e-7, 1e-4, "Split-plot Int p_HF");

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
    assert_approx_eq(sph_r.greenhouse_geisser_eps, 4.320_567_649_415_32e-1, 1e-9, 1e-9, "RowFactorMatched GG eps");
    assert_approx_eq(rm_row.anova.terms[0].p_value.unwrap(), 7.252_830_749_460e-17, 1e-18, 1e-4, "RowFactorMatched Time p_GG");
    assert_approx_eq(rm_row.anova.terms[1].p_value.unwrap(), 4.197_706_552_045e-10, 1e-13, 1e-4, "RowFactorMatched Group p unchanged");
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
    assert_approx_eq(multi_n30.omega_squared, 0.131_147_540_984, 1e-10, 1e-10, "Steiger N=30 omega^2");
    let (p_lo30, p_hi30) = multi_n30.partial_eta_squared_ci.unwrap();
    assert_approx_eq(p_lo30, 0.011_009_339_575, 1e-6, 5e-5, "Steiger N=30 partial_eta^2 CI lo");
    assert_approx_eq(p_hi30, 0.471_085_751_655, 1e-6, 5e-5, "Steiger N=30 partial_eta^2 CI hi");
    let (f_lo30, f_hi30) = multi_n30.cohens_f_ci.unwrap();
    assert_approx_eq(f_lo30, 0.105_507_792_985, 1e-5, 5e-5, "Steiger N=30 Cohen's f CI lo");
    assert_approx_eq(f_hi30, 0.943_750_839_916, 1e-5, 5e-5, "Steiger N=30 Cohen's f CI hi");

    let multi_n36 = compute_anova_effect_sizes_for_n(25.0, 60.0, 150.0, 2.0, 24.0, 36, ConfidenceLevel::DEFAULT_95);
    assert!(multi_n36.eta_squared_ci.is_none());
    assert_approx_eq(multi_n36.omega_squared, 0.131_147_540_984, 1e-10, 1e-10, "Steiger N=36 omega^2");
    let (p_lo36, p_hi36) = multi_n36.partial_eta_squared_ci.unwrap();
    assert_approx_eq(p_lo36, 0.009_191_314_697, 1e-6, 5e-5, "Steiger N=36 partial_eta^2 CI lo");
    assert_approx_eq(p_hi36, 0.426_020_128_451, 1e-6, 5e-5, "Steiger N=36 partial_eta^2 CI hi");
    let (f_lo36, f_hi36) = multi_n36.cohens_f_ci.unwrap();
    assert_approx_eq(f_lo36, 0.096_314_997_017, 1e-5, 5e-5, "Steiger N=36 Cohen's f CI lo");
    assert_approx_eq(f_hi36, 0.861_522_706_144, 1e-5, 5e-5, "Steiger N=36 Cohen's f CI hi");

    // 2. Cohen's f when partial_eta^2 == 1.0 (SS_error == 0, SS_effect > 0) must be +infinity, not 0.0.
    let perfect = compute_anova_effect_sizes(40.0, 0.0, 40.0, 2.0, 15.0, ConfidenceLevel::DEFAULT_95);
    assert_approx_eq(perfect.partial_eta_squared, 1.0, 1e-12, 0.0, "perfect partial eta2");
    assert!(perfect.cohens_f.is_infinite() && perfect.cohens_f.is_sign_positive(), "expected +inf Cohen's f, got {}", perfect.cohens_f);

    // 3. Kruskal-Wallis rank epsilon-squared = H / (N - 1) (Tomczak & Tomczak 2014, Eq. 5).
    let g1 = [12.1, 14.3, 14.3, 15.0, 16.2];
    let g2 = [18.5, 19.0, 19.0, 21.4, 22.0];
    let g3 = [15.0, 16.8, 17.2, 18.5, 20.1];
    let kw = kruskal_wallis_test(&[&g1, &g2, &g3]).unwrap();
    let expected_eps2 = 10.258_273_381_295 / 14.0;
    assert_approx_eq(kw.epsilon_squared, expected_eps2, 1e-10, 1e-10, "KW epsilon^2 = H/(N-1)");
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
    assert_approx_eq(t3_b.ss, 121.0, 1e-8, 1e-8, "2x3 T3 B ss");
    assert_approx_eq(t3_b.f_statistic.unwrap(), 72.6, 1e-8, 1e-8, "2x3 T3 B F");
    assert_approx_eq(t3_b.p_value.unwrap(), 3.928_298_951_685_58e-7, 1e-11, 1e-8, "2x3 T3 B P");
    let t3_ab = find_term(&r23_t3.terms, "A × B");
    assert_eq!(t3_ab.df, 1.0);
    assert_approx_eq(t3_ab.ss, 9.0, 1e-8, 1e-8, "2x3 T3 A×B ss");
    assert_approx_eq(t3_ab.f_statistic.unwrap(), 5.4, 1e-8, 1e-8, "2x3 T3 A×B F");
    assert_approx_eq(t3_ab.p_value.unwrap(), 0.034_594_159_085_416, 1e-9, 1e-8, "2x3 T3 A×B P");

    let r23_t1 = fit_factorial_anova(&obs_2x3, 2, SumOfSquaresType::TypeI).unwrap();
    let t1_a = find_term(&r23_t1.terms, "A");
    assert_eq!(t1_a.df, 1.0);
    assert_approx_eq(t1_a.ss, 224.133_333_333_333, 1e-8, 1e-8, "2x3 T1 A ss");
    assert_approx_eq(t1_a.f_statistic.unwrap(), 134.48, 1e-8, 1e-8, "2x3 T1 A F");
    let t1_b = find_term(&r23_t1.terms, "B");
    assert_eq!(t1_b.df, 2.0);
    assert_approx_eq(t1_b.ss, 291.666_666_666_667, 1e-8, 1e-8, "2x3 T1 B ss");
    assert_approx_eq(t1_b.f_statistic.unwrap(), 87.5, 1e-8, 1e-8, "2x3 T1 B F");
    let t1_ab = find_term(&r23_t1.terms, "A × B");
    assert_eq!(t1_ab.df, 1.0);
    assert_approx_eq(t1_ab.ss, 9.0, 1e-8, 1e-8, "2x3 T1 A×B ss");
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
    assert_approx_eq(unc.anova.terms[0].ss, 467.748_5, 1e-9, 1e-9, "split-plot SS_G");
    assert_approx_eq(unc.anova.terms[0].f_statistic.unwrap(), 45.047_407_070_532, 1e-8, 1e-8, "split-plot F_G");
    assert_approx_eq(unc.anova.terms[0].p_value.unwrap(), 2.636_728_291_682e-6, 1e-11, 1e-5, "split-plot P_G");
    assert_approx_eq(gg.anova.terms[0].p_value.unwrap(), 2.636_728_291_682e-6, 1e-11, 1e-5, "between-subject P unchanged by GG");

    assert_approx_eq(unc.anova.terms[1].ss, 1_295.917_022_522_523, 1e-8, 1e-9, "split-plot Type III SS_W");
    assert_approx_eq(unc.anova.terms[1].f_statistic.unwrap(), 228.532_722_698_769, 1e-7, 1e-8, "split-plot F_W");
    assert_approx_eq(unc.anova.terms[1].p_value.unwrap(), 1.748_189_210_414e-23, 1e-25, 1e-4, "split-plot P_W_unc");
    assert_approx_eq(gg.anova.terms[1].p_value.unwrap(), 6.390_554_042_650e-11, 1e-13, 1e-4, "split-plot P_W_gg");
    assert_approx_eq(hf.anova.terms[1].p_value.unwrap(), 1.907_593_573_645e-11, 1e-13, 1e-4, "split-plot P_W_hf");

    assert_approx_eq(unc.anova.terms[2].ss, 128.251_5, 1e-9, 1e-9, "split-plot SS_GW");
    assert_approx_eq(unc.anova.terms[2].f_statistic.unwrap(), 11.308_464_961_803, 1e-8, 1e-8, "split-plot F_GW");
    assert_approx_eq(unc.anova.terms[2].p_value.unwrap(), 4.480_470_539_554e-7, 1e-11, 1e-4, "split-plot P_GW_unc");
    assert_approx_eq(gg.anova.terms[2].p_value.unwrap(), 6.216_876_351_287e-4, 1e-8, 1e-4, "split-plot P_GW_gg");
    assert_approx_eq(hf.anova.terms[2].p_value.unwrap(), 4.572_593_004_597e-4, 1e-8, 1e-4, "split-plot P_GW_hf");

    assert_approx_eq(unc.anova.ss_residual, 68.047_166_666_667, 1e-8, 1e-9, "split-plot SS_err");
    assert_approx_eq(unc.anova.df_residual, 36.0, 1e-12, 0.0, "split-plot df_err");
    assert_approx_eq(unc.anova.ms_residual, 1.890_199_074_074, 1e-9, 1e-9, "split-plot MS_err");

    let sph = unc.sphericities.column.as_ref().unwrap();
    assert_approx_eq(sph.mauchly_w, 0.008_782_328_980, 1e-8, 1e-8, "split-plot Mauchly W");
    assert_approx_eq(sph.mauchly_chi2, 50.769_868_546_983, 1e-6, 1e-6, "split-plot Mauchly chi2");
    assert_approx_eq(sph.mauchly_p, 9.640_333_157_903e-10, 1e-13, 1e-4, "split-plot Mauchly p");
    assert_approx_eq(sph.greenhouse_geisser_eps, 0.414_128_339_749, 1e-9, 1e-9, "split-plot GG eps");
    assert_approx_eq(sph.huynh_feldt_eps, 0.438_480_254_082, 1e-9, 1e-9, "split-plot HF Lecoutre eps");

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
    assert_approx_eq(add.anova.terms[1].ss, 1_399.813_833_333_333, 1e-8, 1e-9, "additive SS_W");
    assert_approx_eq(add.anova.ss_residual, 196.298_666_666_667, 1e-8, 1e-9, "additive SS_err");
    assert_approx_eq(add.anova.df_residual, 42.0, 1e-12, 0.0, "additive df_err");
    assert_approx_eq(add.anova.terms[1].f_statistic.unwrap(), 99.834_573_507_037, 1e-7, 1e-8, "additive F_W");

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
    assert_approx_eq(scalar_col("Group: F"), 45.047_407_070_532, 1e-8, 1e-8, "sheet ColMatched F_G");
    assert_approx_eq(scalar_col("Time: F"), 228.532_722_698_769, 1e-7, 1e-8, "sheet ColMatched F_W");
    assert_approx_eq(scalar_col("Time: P"), 6.390_554_042_650e-11, 1e-13, 1e-4, "sheet ColMatched P_W_gg");
    assert_approx_eq(scalar_col("Group × Time: P"), 6.216_876_351_287e-4, 1e-8, 1e-4, "sheet ColMatched P_GW_gg");
    assert_approx_eq(scalar_col("MS residual"), 1.890_199_074_074, 1e-9, 1e-9, "sheet ColMatched MS_err");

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
    assert_approx_eq(d_g, -6.179_166_666_667, 1e-9, 1e-9, "G1-G2 marginal diff");
    assert_approx_eq(se_g, 0.735_395_026_436, 1e-9, 1e-9, "G1-G2 marginal SE");
    assert_approx_eq(df_g, 12.0, 1e-12, 0.0, "G1-G2 marginal df");

    let (d_w, se_w, df_w) = find_mc("multiple-comparisons-factor-b", "T1", "T4");
    assert_approx_eq(d_w, -12.518_888_888_889, 1e-9, 1e-9, "T1-T4 marginal diff");
    assert_approx_eq(se_w, 0.508_947_227_639, 1e-9, 1e-9, "T1-T4 marginal SE (harmonic n_h)");
    assert_approx_eq(df_w, 36.0, 1e-12, 0.0, "T1-T4 marginal df");

    let (d_sw, se_sw, df_sw) = find_mc("multiple-comparisons-simple-b-within-a", "G1 | T1", "G1 | T4");
    assert_approx_eq(d_sw, -12.35, 1e-9, 1e-9, "T1-T4 @ G1 diff");
    assert_approx_eq(se_sw, 0.972_162_299_741, 1e-9, 1e-9, "T1-T4 @ G1 SE");
    assert_approx_eq(df_sw, 36.0, 1e-12, 0.0, "T1-T4 @ G1 df");

    let (d_sb, se_sb, df_sb) = find_mc("multiple-comparisons-simple-a-within-b", "T1 | G1", "T1 | G2");
    assert_approx_eq(d_sb, -4.25, 1e-9, 1e-9, "G1-G2 @ T1 diff");
    assert_approx_eq(se_sb, 1.063_716_623_709, 1e-9, 1e-9, "G1-G2 @ T1 SE");
    assert_approx_eq(df_sb, 37.583_823_880_433, 1e-8, 1e-8, "G1-G2 @ T1 Satterthwaite df");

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
    assert_approx_eq(scalar("Group: F"), 5_154.189_473_683_564, 1e-6, 1e-8, "neg-ICC separate-strata F_G");
    assert_approx_eq(scalar("Group: P"), 1.578_162_255_336e-12, 1e-15, 1e-4, "neg-ICC separate-strata P_G");
    assert_approx_eq(scalar("Condition: F"), 0.000_006_686_036, 1e-8, 1e-5, "neg-ICC F_W");
    assert_approx_eq(scalar("MS residual"), 1_794.785_312_5, 1e-7, 1e-9, "neg-ICC MS_err_within");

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
    assert!(matches!(err, curvebook_stats::StatsError::InsufficientSampleSize { .. }), "expected InsufficientSampleSize, got {err:?}");
}
fn scalar_val(sheet: &curvebook_doc::ResultSheet, key: &str) -> f64 {
    sheet.scalars.iter().find(|s| s.key == key).expect("missing scalar").value
}
fn full_reml_loglik(sheet: &curvebook_doc::ResultSheet, n_minus_p: usize) -> f64 {
    scalar_val(sheet, "REML log-likelihood") - 0.5 * (n_minus_p as f64) * std::f64::consts::TAU.ln()
}
fn find_tab<'a>(sheet: &'a curvebook_doc::ResultSheet, id: &str) -> &'a curvebook_doc::ResultTab {
    sheet.tabs.iter().find(|t| t.id == id).expect("missing tab")
}
fn build_3way_grouped(id: &str, n_rows: usize, n_subs: usize, entries: &[(usize, usize, usize, usize, f64)]) -> DataSheet {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(n_subs), 4, n_rows).unwrap();
    grp.row_factor_title = String::from("C");
    grp.column_factor_title = String::from("A_B");
    grp.three_way_grouping = Some(curvebook_doc::ThreeWayColumnGrouping {
        factor_1_name: String::from("A"),
        factor_1_levels: [String::from("A1"), String::from("A2")],
        factor_2_name: String::from("B"),
        factor_2_levels: [String::from("B1"), String::from("B2")],
    });
    for c in 0..4 {
        grp.data_sets[c].title = format!("A{}B{}", (c / 2) + 1, (c % 2) + 1);
    }
    for &(s, l1, l2, r, y) in entries {
        let c = l1 * 2 + l2;
        grp.data_sets[c].cells[r][s] = Cell::number(y);
    }
    DataSheet::new(SheetId::new(id), "ThreeWayRM", TableArchetype::Grouped(grp)).unwrap()
}
#[test]
fn r36_1a_one_way_rm_missing_cell_cs_and_un_kr_vs_satterthwaite() {
    // D1 Provenance: R 4.5.2 nlme::lme + nlme::gls + KR97/FC96 exact equations on 8 subjects x 4 conditions
    // with 4 missing cells (28 active observations retained, zero listwise deletion).
    let rows: [[Option<f64>; 4]; 8] = [
        [Some(10.2), Some(13.1), Some(17.8), Some(23.3)],
        [Some(12.5), None, Some(20.4), Some(23.4)],
        [Some(9.1), Some(12.5), None, Some(21.4)],
        [Some(14.8), Some(17.6), Some(22.7), None],
        [Some(11.0), Some(15.3), Some(19.3), Some(23.0)],
        [None, Some(16.3), Some(21.1), Some(26.8)],
        [Some(13.1), Some(16.5), Some(19.9), Some(25.1)],
        [Some(10.7), Some(13.7), Some(18.6), Some(22.6)],
    ];
    let mut tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 8).unwrap();
    for (c, lbl) in ["C1", "C2", "C3", "C4"].into_iter().enumerate() {
        tab.data_sets[c].title = String::from(lbl);
    }
    for (r, row) in rows.iter().enumerate() {
        for (c, cell_val) in row.iter().enumerate() {
            if let Some(v) = cell_val {
                tab.data_sets[c].cells[r][0] = Cell::number(*v);
            }
        }
    }
    let sheet = DataSheet::new("col-rm-miss", "RM 1-way Missing", TableArchetype::Column(tab)).unwrap();

    // Compound Symmetry: Kenward-Roger vs Satterthwaite
    let cs_kr_spec = OneWayAnovaSpec {
        method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
        mixed_effects_reml: false,
        df_method: MixedModelDfMethod::KenwardRoger,
        residual_covariance: ResidualCovariance::CompoundSymmetry,
        compute_effect_sizes: true,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
    };
    let res_cs_kr =
        run_one_way_anova(&sheet, &AnalysisSpec::new("r-cs-kr", "col-rm-miss", AnalysisKind::OneWayAnova(cs_kr_spec.clone())).unwrap(), &cs_kr_spec)
            .unwrap();
    assert_approx_eq(scalar_val(&res_cs_kr, "REML sigma^2 (subject)"), 3.300_460_2, 1e-4, 1e-4, "CS s2_u");
    assert_approx_eq(scalar_val(&res_cs_kr, "REML sigma^2 (residual)"), 0.324_461_3, 1e-4, 1e-4, "CS s2_e");
    assert_approx_eq(full_reml_loglik(&res_cs_kr, 24), -38.315_895_215_860, 1e-4, 1e-4, "CS logL");
    assert_approx_eq(scalar_val(&res_cs_kr, "F (treatment)"), 581.752_888_868, 1e-2, 1e-4, "CS F_kr");
    assert_approx_eq(scalar_val(&res_cs_kr, "Denominator df"), 17.053_837_215_8, 1e-4, 1e-4, "CS nu_kr");
    assert_approx_eq(scalar_val(&res_cs_kr, "P value"), 2.285_118_176_84e-17, 1e-18, 1e-2, "CS p_kr");

    let cs_sat_spec = OneWayAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..cs_kr_spec.clone() };
    let res_cs_sat = run_one_way_anova(
        &sheet,
        &AnalysisSpec::new("r-cs-sat", "col-rm-miss", AnalysisKind::OneWayAnova(cs_sat_spec.clone())).unwrap(),
        &cs_sat_spec,
    )
    .unwrap();
    assert_approx_eq(scalar_val(&res_cs_sat, "F (treatment)"), 582.490_167_364, 1e-2, 1e-4, "CS F_sat");
    assert_approx_eq(scalar_val(&res_cs_sat, "Denominator df"), 17.053_837_215_8, 1e-4, 1e-4, "CS nu_sat");
    assert_approx_eq(scalar_val(&res_cs_sat, "P value"), 2.260_820_951_21e-17, 1e-18, 1e-2, "CS p_sat");

    // Check pairwise SE uses Phi_A under KenwardRoger vs Phi under Satterthwaite (C1 vs C2)
    let tab_kr = find_tab(&res_cs_kr, "multiple-comparisons");
    let tab_sat = find_tab(&res_cs_sat, "multiple-comparisons");
    let extract_num = |cell: &curvebook_doc::ResultCell| match cell {
        curvebook_doc::ResultCell::Number { value, .. } => *value,
        other => panic!("expected numeric cell, got {other:?}"),
    };
    assert_approx_eq(extract_num(&tab_kr.rows[0][0]), -3.152_531_750_124, 1e-4, 1e-4, "C1-C2 diff");
    assert_approx_eq(extract_num(&tab_kr.rows[0][1]), 0.311_941_300_358, 1e-4, 1e-4, "C1-C2 SE_kr");
    assert_approx_eq(extract_num(&tab_sat.rows[0][1]), 0.311_743_820_256, 1e-4, 1e-4, "C1-C2 SE_sat");
    assert!(extract_num(&tab_kr.rows[0][1]) > extract_num(&tab_sat.rows[0][1]), "KR Phi_A contrast SE exceeds unadjusted Satterthwaite SE");

    // Unstructured covariance REML: Kenward-Roger vs Satterthwaite
    let un_kr_spec = OneWayAnovaSpec { residual_covariance: ResidualCovariance::Unstructured, mixed_effects_reml: true, ..cs_kr_spec };
    let res_un_kr =
        run_one_way_anova(&sheet, &AnalysisSpec::new("r-un-kr", "col-rm-miss", AnalysisKind::OneWayAnova(un_kr_spec.clone())).unwrap(), &un_kr_spec)
            .unwrap();
    assert_approx_eq(full_reml_loglik(&res_un_kr, 24), -34.152_798_436_130, 5e-3, 1e-3, "UN logL");
    assert_approx_eq(scalar_val(&res_un_kr, "F (treatment)"), 812.949_026_884, 5.0, 1e-2, "UN F_kr");
    assert_approx_eq(scalar_val(&res_un_kr, "Denominator df"), 4.290_821_230_31, 5e-2, 2e-2, "UN nu_kr");
    assert_approx_eq(scalar_val(&res_un_kr, "P value"), 2.357_026_109_16e-6, 1e-6, 1e-1, "UN p_kr");

    let un_sat_spec = OneWayAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..un_kr_spec };
    let res_un_sat = run_one_way_anova(
        &sheet,
        &AnalysisSpec::new("r-un-sat", "col-rm-miss", AnalysisKind::OneWayAnova(un_sat_spec.clone())).unwrap(),
        &un_sat_spec,
    )
    .unwrap();
    assert_approx_eq(scalar_val(&res_un_sat, "F (treatment)"), 1_501.174_588_51, 10.0, 1e-2, "UN F_sat");
    assert_approx_eq(scalar_val(&res_un_sat, "Denominator df"), 6.166_466_330_75, 5e-2, 2e-2, "UN nu_sat");
    assert_approx_eq(scalar_val(&res_un_sat, "P value"), 3.264_001_962_56e-9, 1e-9, 2e-1, "UN p_sat");
    assert!(find_tab(&res_un_kr, "unstructured-reml-covariance").rows.len() == 4);
}
#[test]
fn r36_1b_one_way_rm_incomplete_blocks_without_complete_rows_and_dunnett_linear_trend() {
    // Balanced incomplete block design (0 complete rows, yet 3 obs per condition across 4 subjects = 9 obs).
    let mut tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 5).unwrap();
    let bibs: [[Option<f64>; 3]; 4] =
        [[Some(10.0), Some(14.0), None], [Some(11.2), None, Some(19.5)], [None, Some(15.1), Some(20.2)], [Some(9.8), Some(13.9), None]];
    for (r, row) in bibs.iter().enumerate() {
        for (c, val) in row.iter().enumerate() {
            if let Some(v) = val {
                tab.data_sets[c].cells[r][0] = Cell::number(*v);
            }
        }
    }
    tab.data_sets[0].cells[4][0] = Cell::text("bad");
    let sheet = DataSheet::new("bib", "Incomplete Block RM", TableArchetype::Column(tab)).unwrap();

    for mult in [MultiplicityMethod::Dunnett { control_column: 0 }, MultiplicityMethod::LinearTrend, MultiplicityMethod::Sidak] {
        let ow = OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            multiplicity: MultiplicitySpec {
                method: mult,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        };
        let res = run_one_way_anova(&sheet, &AnalysisSpec::new("res-bib", "bib", AnalysisKind::OneWayAnova(ow.clone())).unwrap(), &ow).unwrap();
        assert!(scalar_val(&res, "F (treatment)") > 50.0);
        assert!(res.checklist.iter().any(|c| c.assumption == "Mixed-effects REML (repeated measures)"));
        assert!(res.checklist.iter().any(|c| c.assumption == "Numeric input validation"));
    }
}
#[test]
fn r36_2a_two_way_rm_missing_cell_kr_vs_satterthwaite_oracle() {
    // D1 Provenance: R 4.5.2 multi-VC REML + KR97/FC96 equations on missing-cell 2x3 BothFactorsMatched.
    let entries: [(usize, usize, usize, f64); 27] = [
        (0, 0, 0, 9.9659),
        (0, 0, 1, 14.0083),
        (0, 0, 2, 13.8722),
        (0, 1, 0, 10.4537),
        (0, 1, 1, 16.3022),
        (1, 0, 0, 8.8173),
        (1, 0, 1, 11.3453),
        (1, 0, 2, 13.1113),
        (1, 1, 0, 12.6787),
        (1, 1, 1, 17.4580),
        (1, 1, 2, 20.5969),
        (2, 0, 0, 12.3430),
        (2, 0, 2, 16.2707),
        (2, 1, 0, 15.2863),
        (2, 1, 1, 18.8319),
        (2, 1, 2, 22.0324),
        (3, 0, 0, 11.4375),
        (3, 0, 1, 12.0762),
        (3, 0, 2, 14.6184),
        (3, 1, 0, 13.9670),
        (3, 1, 1, 16.1428),
        (3, 1, 2, 19.4481),
        (4, 0, 0, 8.0685),
        (4, 0, 1, 11.0429),
        (4, 0, 2, 12.0059),
        (4, 1, 1, 15.3861),
        (4, 1, 2, 17.7235),
    ];
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(5), 3, 2).unwrap();
    grp.row_factor_title = String::from("R");
    grp.column_factor_title = String::from("C");
    for &(s, r, c, y) in &entries {
        grp.data_sets[c].cells[r][s] = Cell::number(y);
    }
    let sheet = DataSheet::new("g2-miss", "2way RM Missing", TableArchetype::Grouped(grp)).unwrap();

    let kr_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        df_method: MixedModelDfMethod::KenwardRoger,
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..FactorialAnovaSpec::default()
    };
    let res_kr =
        run_factorial_anova(&sheet, &AnalysisSpec::new("r2-kr", "g2-miss", AnalysisKind::FactorialAnova(kr_spec.clone())).unwrap(), &kr_spec)
            .unwrap();
    assert_approx_eq(full_reml_loglik(&res_kr, 21), -36.702_826_105_5, 1e-3, 1e-4, "2way ll");
    assert_approx_eq(scalar_val(&res_kr, "R: F"), 46.700_229_028_1, 5e-2, 2e-3, "2way R F_kr");
    assert_approx_eq(scalar_val(&res_kr, "R: Kenward-Roger df"), 3.986_169_249_5, 1e-2, 2e-3, "2way R nu_kr");
    assert_approx_eq(scalar_val(&res_kr, "C: F"), 67.661_882_535_8, 5e-2, 2e-3, "2way C F_kr");
    assert_approx_eq(scalar_val(&res_kr, "C: Kenward-Roger df"), 7.979_950_762_8, 1e-2, 2e-3, "2way C nu_kr");
    assert_approx_eq(scalar_val(&res_kr, "R × C: F"), 80.706_295_074_0, 5e-2, 2e-3, "2way RC F_kr");
    assert_approx_eq(scalar_val(&res_kr, "R × C: Kenward-Roger df"), 5.201_208_068_1, 1e-2, 2e-3, "2way RC nu_kr");

    let sat_spec = FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..kr_spec };
    let res_sat =
        run_factorial_anova(&sheet, &AnalysisSpec::new("r2-sat", "g2-miss", AnalysisKind::FactorialAnova(sat_spec.clone())).unwrap(), &sat_spec)
            .unwrap();
    assert_approx_eq(scalar_val(&res_sat, "R: F"), 46.712_646_549_3, 5e-2, 2e-3, "2way R F_sat");
    assert_approx_eq(scalar_val(&res_sat, "C: F"), 67.760_929_325_5, 5e-2, 2e-3, "2way C F_sat");
    assert_approx_eq(scalar_val(&res_sat, "R × C: F"), 82.590_502_408_8, 5e-2, 2e-3, "2way RC F_sat");
    assert_approx_eq(scalar_val(&res_sat, "R × C: P"), 0.000_114_617_3, 1e-5, 5e-3, "2way RC p_sat");
}
#[test]
fn r36_3a_three_way_rm_balanced_matches_aov_and_missing_cell_reml_oracles() {
    // 1. Balanced 2x2x3 BothFactorsMatched vs R `aov(y ~ A * B * C + Error(Sf / (A * B * C)))`.
    let bm_missing: [(usize, usize, usize, usize, f64); 57] = [
        (0, 0, 0, 0, 16.9200),
        (0, 0, 0, 1, 18.3602),
        (0, 0, 0, 2, 23.6879),
        (0, 0, 1, 0, 11.3935),
        (0, 0, 1, 1, 12.9154),
        (0, 0, 1, 2, 14.6740),
        (0, 1, 0, 0, 21.1499),
        (0, 1, 0, 1, 24.9756),
        (0, 1, 1, 0, 18.6939),
        (0, 1, 1, 1, 22.7535),
        (0, 1, 1, 2, 28.1073),
        (1, 0, 0, 0, 15.6432),
        (1, 0, 0, 1, 18.4454),
        (1, 0, 0, 2, 25.1337),
        (1, 0, 1, 0, 10.6218),
        (1, 0, 1, 1, 11.8531),
        (1, 0, 1, 2, 16.8192),
        (1, 1, 0, 0, 18.9141),
        (1, 1, 0, 1, 25.4360),
        (1, 1, 0, 2, 32.0080),
        (1, 1, 1, 0, 18.3193),
        (1, 1, 1, 1, 23.0788),
        (1, 1, 1, 2, 28.5433),
        (2, 0, 0, 0, 20.5139),
        (2, 0, 0, 1, 21.2541),
        (2, 0, 0, 2, 26.8844),
        (2, 0, 1, 0, 14.0286),
        (2, 0, 1, 2, 18.1492),
        (2, 1, 0, 0, 23.6995),
        (2, 1, 0, 1, 25.9707),
        (2, 1, 0, 2, 31.1525),
        (2, 1, 1, 0, 19.3956),
        (2, 1, 1, 1, 20.0019),
        (2, 1, 1, 2, 28.6880),
        (3, 0, 0, 0, 12.9297),
        (3, 0, 0, 1, 14.8166),
        (3, 0, 0, 2, 16.6393),
        (3, 0, 1, 0, 9.8128),
        (3, 0, 1, 1, 11.3597),
        (3, 0, 1, 2, 12.2192),
        (3, 1, 0, 0, 20.4947),
        (3, 1, 0, 1, 24.8722),
        (3, 1, 0, 2, 28.4321),
        (3, 1, 1, 0, 16.6024),
        (3, 1, 1, 1, 23.0644),
        (3, 1, 1, 2, 26.9585),
        (4, 0, 0, 0, 11.7466),
        (4, 0, 0, 1, 13.9697),
        (4, 0, 0, 2, 16.7769),
        (4, 0, 1, 0, 11.1308),
        (4, 0, 1, 1, 13.2638),
        (4, 0, 1, 2, 13.9137),
        (4, 1, 0, 0, 16.1815),
        (4, 1, 0, 1, 22.9875),
        (4, 1, 0, 2, 27.3009),
        (4, 1, 1, 1, 24.3865),
        (4, 1, 1, 2, 27.9729),
    ];
    let mut bal_all = bm_missing.to_vec();
    bal_all.extend_from_slice(&[(0, 1, 0, 2, 33.3716), (2, 0, 1, 1, 11.1727), (4, 1, 1, 0, 16.8932)]);
    let sheet_bal = build_3way_grouped("g3-bal", 3, 5, &bal_all);
    let fac_bal = FactorialAnovaSpec {
        three_way: true,
        max_interaction_order: 3,
        repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
        df_method: MixedModelDfMethod::KenwardRoger,
        ..FactorialAnovaSpec::default()
    };
    let res_bal =
        run_factorial_anova(&sheet_bal, &AnalysisSpec::new("r3-bal", "g3-bal", AnalysisKind::FactorialAnova(fac_bal.clone())).unwrap(), &fac_bal)
            .unwrap();
    // Verify mixed-effects REML ran (not OLS!) and matches R aov(y ~ A*B*C + Error(S/(A*B*C))) F-ratios + df2.
    assert!(res_bal.checklist.iter().any(|c| c.assumption == "Three-way repeated-measures mixed-effects REML"));
    assert_approx_eq(scalar_val(&res_bal, "A: F"), 142.8, 1.0, 1e-2, "3way bal aov A F");
    assert_approx_eq(scalar_val(&res_bal, "B: F"), 13.39, 0.2, 2e-2, "3way bal aov B F");
    assert_approx_eq(scalar_val(&res_bal, "C: F"), 53.68, 0.5, 1e-2, "3way bal aov C F");
    assert_approx_eq(scalar_val(&res_bal, "A × B: F"), 27.34, 0.3, 1.5e-2, "3way bal aov AB F");
    assert_approx_eq(scalar_val(&res_bal, "A × C: F"), 37.49, 0.4, 1.5e-2, "3way bal aov AC F");
    assert_approx_eq(scalar_val(&res_bal, "B × C: F"), 1.58, 0.05, 3e-2, "3way bal aov BC F");
    assert_approx_eq(scalar_val(&res_bal, "A × B × C: F"), 8.169, 0.15, 2e-2, "3way bal aov ABC F");
    assert_approx_eq(scalar_val(&res_bal, "A: Kenward-Roger df"), 4.0, 0.05, 2e-2, "3way bal A df2");
    assert_approx_eq(scalar_val(&res_bal, "A × B × C: Kenward-Roger df"), 8.0, 0.1, 2e-2, "3way bal ABC df2");

    // 2. Missing-cell 3-way BothFactorsMatched (KR vs Satterthwaite)
    let sheet_bm = build_3way_grouped("g3-bm", 3, 5, &bm_missing);
    let res_bm_kr =
        run_factorial_anova(&sheet_bm, &AnalysisSpec::new("r3-bm-kr", "g3-bm", AnalysisKind::FactorialAnova(fac_bal.clone())).unwrap(), &fac_bal)
            .unwrap();
    let fac_bm_sat = FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..fac_bal };
    let res_bm_sat = run_factorial_anova(
        &sheet_bm,
        &AnalysisSpec::new("r3-bm-sat", "g3-bm", AnalysisKind::FactorialAnova(fac_bm_sat.clone())).unwrap(),
        &fac_bm_sat,
    )
    .unwrap();
    assert_approx_eq(full_reml_loglik(&res_bm_kr, 45), -103.397_091_838_6, 5e-2, 1e-3, "3way BM miss logL");
    assert_approx_eq(scalar_val(&res_bm_kr, "A: F"), 117.587_643_836_9, 0.5, 5e-3, "3way BM A F_kr");
    assert_approx_eq(scalar_val(&res_bm_sat, "A: F"), 117.949_434_951_3, 0.5, 5e-3, "3way BM A F_sat");
    assert_approx_eq(scalar_val(&res_bm_kr, "A × B × C: F"), 5.430_849_430_6, 0.1, 2e-2, "3way BM ABC F_kr");
    assert_approx_eq(scalar_val(&res_bm_sat, "A × B × C: F"), 5.870_874_720_6, 0.1, 2e-2, "3way BM ABC F_sat");
    assert_approx_eq(scalar_val(&res_bm_kr, "A × B × C: Kenward-Roger df"), 6.838_687_054_0, 0.1, 2e-2, "3way BM ABC nu_kr");
    assert!(scalar_val(&res_bm_kr, "A × B × C: F") < scalar_val(&res_bm_sat, "A × B × C: F"));

    // 3. Missing-cell 3-way RowFactorMatched (nlme::lme 1-RI)
    let row_entries: [(usize, usize, usize, usize, f64); 46] = [
        (0, 0, 0, 0, 23.0321),
        (0, 0, 0, 1, 26.1816),
        (0, 0, 0, 2, 28.8704),
        (0, 0, 1, 0, 17.9364),
        (0, 0, 1, 1, 21.5687),
        (0, 0, 1, 2, 22.9444),
        (0, 1, 0, 0, 29.0022),
        (0, 1, 0, 1, 34.4595),
        (0, 1, 0, 2, 39.6467),
        (0, 1, 1, 0, 15.8327),
        (0, 1, 1, 1, 21.2345),
        (0, 1, 1, 2, 27.0730),
        (1, 0, 0, 0, 17.4298),
        (1, 0, 0, 1, 20.0810),
        (1, 0, 0, 2, 25.2134),
        (1, 0, 1, 0, 14.9865),
        (1, 0, 1, 1, 18.6131),
        (1, 1, 0, 0, 28.3633),
        (1, 1, 0, 1, 31.2354),
        (1, 1, 0, 2, 35.8566),
        (1, 1, 1, 0, 15.4142),
        (1, 1, 1, 1, 19.9441),
        (1, 1, 1, 2, 26.0109),
        (2, 0, 0, 0, 22.4867),
        (2, 0, 0, 1, 23.8358),
        (2, 0, 0, 2, 27.1156),
        (2, 0, 1, 0, 12.1584),
        (2, 0, 1, 1, 14.6118),
        (2, 0, 1, 2, 16.0175),
        (2, 1, 0, 0, 24.2345),
        (2, 1, 0, 1, 28.3376),
        (2, 1, 0, 2, 33.6210),
        (2, 1, 1, 0, 16.7254),
        (2, 1, 1, 1, 23.2862),
        (2, 1, 1, 2, 27.7153),
        (3, 0, 0, 0, 23.3082),
        (3, 0, 0, 1, 26.5692),
        (3, 0, 0, 2, 28.8356),
        (3, 0, 1, 0, 16.1434),
        (3, 0, 1, 1, 17.9904),
        (3, 0, 1, 2, 20.1032),
        (3, 1, 0, 1, 29.6669),
        (3, 1, 0, 2, 33.7543),
        (3, 1, 1, 0, 12.2167),
        (3, 1, 1, 1, 17.0602),
        (3, 1, 1, 2, 22.7469),
    ];
    let sheet_row3 = build_3way_grouped("g3-row", 3, 4, &row_entries);
    let fac_row3_kr = FactorialAnovaSpec {
        three_way: true,
        max_interaction_order: 3,
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        df_method: MixedModelDfMethod::KenwardRoger,
        ..FactorialAnovaSpec::default()
    };
    let res_r3_kr = run_factorial_anova(
        &sheet_row3,
        &AnalysisSpec::new("r3-row-kr", "g3-row", AnalysisKind::FactorialAnova(fac_row3_kr.clone())).unwrap(),
        &fac_row3_kr,
    )
    .unwrap();
    assert_approx_eq(scalar_val(&res_r3_kr, "REML sigma^2 (subject)"), 6.049_066_5, 1e-3, 1e-4, "3way RowMatched s2_u");
    assert_approx_eq(scalar_val(&res_r3_kr, "REML sigma^2 (residual)"), 0.458_338_8, 1e-4, 1e-4, "3way RowMatched s2_e");
    assert_approx_eq(full_reml_loglik(&res_r3_kr, 34), -77.552_128_821_380, 1e-3, 1e-4, "3way RowMatched ll");
    assert_approx_eq(scalar_val(&res_r3_kr, "C: F"), 443.047_922_680_8, 5e-2, 2e-4, "3way RowMatched C F_kr");
    assert_approx_eq(scalar_val(&res_r3_kr, "C: Kenward-Roger df"), 22.040_346_094_8, 5e-3, 2e-4, "3way RowMatched C nu_kr");
    assert_approx_eq(scalar_val(&res_r3_kr, "A × B × C: F"), 5.969_181_579_7, 5e-3, 5e-4, "3way RowMatched ABC F_kr");

    let fac_row3_sat = FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..fac_row3_kr };
    let res_r3_sat = run_factorial_anova(
        &sheet_row3,
        &AnalysisSpec::new("r3-row-sat", "g3-row", AnalysisKind::FactorialAnova(fac_row3_sat.clone())).unwrap(),
        &fac_row3_sat,
    )
    .unwrap();
    assert_approx_eq(scalar_val(&res_r3_sat, "C: F"), 443.350_654_817_5, 5e-2, 2e-4, "3way RowMatched C F_sat");
    assert_approx_eq(scalar_val(&res_r3_sat, "A × B × C: F"), 5.973_029_066_8, 5e-3, 5e-4, "3way RowMatched ABC F_sat");

    // 4. Missing-cell 3-way ColumnFactorMatched (C between, A & B within: 4-stratum REML)
    let col_entries: [(usize, usize, usize, usize, f64); 46] = [
        (0, 0, 0, 0, 17.0093),
        (0, 0, 1, 0, 14.6233),
        (0, 1, 0, 0, 20.9341),
        (0, 1, 1, 0, 19.1894),
        (0, 0, 0, 1, 20.8985),
        (0, 0, 1, 1, 18.3574),
        (0, 1, 0, 1, 24.7166),
        (0, 0, 0, 2, 17.5348),
        (0, 0, 1, 2, 14.2037),
        (0, 1, 0, 2, 22.1836),
        (0, 1, 1, 2, 19.7769),
        (1, 0, 0, 0, 21.2883),
        (1, 0, 1, 0, 18.9603),
        (1, 1, 0, 0, 23.2783),
        (1, 1, 1, 0, 20.5139),
        (1, 0, 0, 1, 22.3124),
        (1, 0, 1, 1, 19.3157),
        (1, 1, 0, 1, 25.8352),
        (1, 1, 1, 1, 24.5702),
        (1, 0, 0, 2, 24.3353),
        (1, 0, 1, 2, 21.3751),
        (1, 1, 0, 2, 30.9468),
        (1, 1, 1, 2, 29.2637),
        (2, 0, 0, 0, 19.8226),
        (2, 0, 1, 0, 19.7749),
        (2, 1, 0, 0, 24.8286),
        (2, 1, 1, 0, 24.4400),
        (2, 0, 0, 1, 18.8383),
        (2, 0, 1, 1, 16.1727),
        (2, 1, 0, 1, 23.8787),
        (2, 1, 1, 1, 20.7195),
        (2, 0, 0, 2, 17.6145),
        (2, 1, 0, 2, 21.2005),
        (2, 1, 1, 2, 20.4334),
        (3, 0, 0, 0, 17.2483),
        (3, 0, 1, 0, 16.3552),
        (3, 1, 0, 0, 21.1269),
        (3, 1, 1, 0, 19.8088),
        (3, 0, 0, 1, 21.2226),
        (3, 0, 1, 1, 18.5399),
        (3, 1, 0, 1, 25.4615),
        (3, 1, 1, 1, 23.7585),
        (3, 0, 0, 2, 25.8465),
        (3, 0, 1, 2, 22.4818),
        (3, 1, 0, 2, 30.5300),
        (3, 1, 1, 2, 28.9179),
    ];
    let sheet_col3 = build_3way_grouped("g3-col", 3, 4, &col_entries);
    let fac_col3_kr = FactorialAnovaSpec {
        three_way: true,
        max_interaction_order: 3,
        repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
        df_method: MixedModelDfMethod::KenwardRoger,
        ..FactorialAnovaSpec::default()
    };
    let res_c3_kr = run_factorial_anova(
        &sheet_col3,
        &AnalysisSpec::new("r3-col-kr", "g3-col", AnalysisKind::FactorialAnova(fac_col3_kr.clone())).unwrap(),
        &fac_col3_kr,
    )
    .unwrap();
    let fac_col3_sat = FactorialAnovaSpec { df_method: MixedModelDfMethod::Satterthwaite, ..fac_col3_kr };
    let res_c3_sat = run_factorial_anova(
        &sheet_col3,
        &AnalysisSpec::new("r3-col-sat", "g3-col", AnalysisKind::FactorialAnova(fac_col3_sat.clone())).unwrap(),
        &fac_col3_sat,
    )
    .unwrap();
    assert_approx_eq(full_reml_loglik(&res_c3_kr, 34), -74.452_993_542_4, 1e-2, 1e-3, "3way ColMatched ll");
    assert_approx_eq(scalar_val(&res_c3_kr, "A: F"), 229.295_783_810_4, 0.5, 2e-3, "3way ColMatched A F_kr");
    assert_approx_eq(scalar_val(&res_c3_sat, "A: F"), 230.346_425_330_9, 0.5, 2e-3, "3way ColMatched A F_sat");
    assert_approx_eq(scalar_val(&res_c3_kr, "A × B: Kenward-Roger df"), 7.761_397_416_0, 2e-2, 2e-3, "3way ColMatched AB nu_kr");
    assert_approx_eq(scalar_val(&res_c3_kr, "A × B × C: F"), 4.354_847_308_6, 2e-2, 3e-3, "3way ColMatched ABC F_kr");
    assert_approx_eq(scalar_val(&res_c3_sat, "A × B × C: F"), 4.453_185_150_4, 2e-2, 3e-3, "3way ColMatched ABC F_sat");
    assert!(res_c3_kr.pairwise_comparisons.is_empty()); // Default multiplicity is None -> verify post-hoc too!

    let fac_col3_post = FactorialAnovaSpec {
        multiplicity: MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        ..FactorialAnovaSpec {
            three_way: true,
            max_interaction_order: 3,
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            ..FactorialAnovaSpec::default()
        }
    };
    let res_c3_post = run_factorial_anova(
        &sheet_col3,
        &AnalysisSpec::new("r3-col-post", "g3-col", AnalysisKind::FactorialAnova(fac_col3_post.clone())).unwrap(),
        &fac_col3_post,
    )
    .unwrap();
    assert!(!res_c3_post.pairwise_comparisons.is_empty(), "3-way REML Bonferroni comparisons should be generated");
    assert!(find_tab(&res_c3_post, "multiple-comparisons-factor-3").rows.len() == 3);
}
#[test]
fn r36_4a_nested_t_test_and_one_way_kr_vs_satterthwaite_oracles() {
    // 1. Unbalanced 2-group Nested t-test
    let mut nt2 = NestedTable::new(2, 4, 5).unwrap();
    let d2: [&[&[f64]]; 2] = [
        &[&[10.1, 10.5, 9.8], &[13.2, 13.6, 12.9, 13.4], &[8.6, 8.9], &[15.0, 15.3, 14.8, 15.1, 14.9]],
        &[&[17.2, 17.5, 16.9, 17.4], &[20.1, 20.4], &[16.0, 16.3, 15.8]],
    ];
    for (g, cl) in d2.iter().enumerate() {
        nt2.groups[g].title = format!("G{}", g + 1);
        for (b, reps) in cl.iter().enumerate() {
            for (r, &v) in reps.iter().enumerate() {
                nt2.groups[g].cells[r][b] = Cell::number(v);
            }
        }
    }
    let kr_2 = nested_one_way_anova_with_df_method(&nt2, true, MixedModelDfMethod::KenwardRoger).unwrap();
    let sat_2 = nested_one_way_anova_with_df_method(&nt2, true, MixedModelDfMethod::Satterthwaite).unwrap();
    assert_approx_eq(kr_2.variance_subclusters, 6.782_804_22, 1e-4, 1e-4, "Nested t s2_u");
    assert_approx_eq(kr_2.variance_error, 0.068_056_99, 1e-5, 1e-4, "Nested t s2_e");
    assert_approx_eq(kr_2.f_among_groups, 9.206_036_723_618_7, 1e-3, 1e-4, "Nested t F_kr");
    assert_approx_eq(sat_2.f_among_groups, 9.206_048_042_097_0, 1e-3, 1e-4, "Nested t F_sat");
    assert_approx_eq(kr_2.p_among_groups, 0.028_938_818_347_4, 1e-5, 1e-3, "Nested t p_kr");
    assert_approx_eq(sat_2.p_among_groups, 0.028_938_756_611_3, 1e-5, 1e-3, "Nested t p_sat");
    assert_approx_eq(kr_2.df2_groups_kenward_roger, 5.000_678_651_584_8, 1e-4, 1e-4, "Nested t nu_kr");
    assert_approx_eq(sat_2.df2_groups_satterthwaite, 5.000_678_651_584_8, 1e-4, 1e-4, "Nested t nu_sat");
    assert!(kr_2.f_among_groups < sat_2.f_among_groups, "KR Phi_A scales F below unadjusted Satterthwaite F");

    // Verify run_nested_analysis propagates df_method to F, P, Nested t, and Group denominator df
    let s_nt2 = DataSheet::new("nt2", "Nested t", TableArchetype::Nested(nt2)).unwrap();
    let res_n2_sat = run_nested_analysis(
        &s_nt2,
        &AnalysisSpec::new(
            "rn2-sat",
            "nt2",
            AnalysisKind::NestedComparison(NestedAnalysisSpec {
                two_group_t_test: true,
                df_method: MixedModelDfMethod::Satterthwaite,
                multiplicity: MultiplicitySpec::default(),
            }),
        )
        .unwrap(),
        &NestedAnalysisSpec { two_group_t_test: true, df_method: MixedModelDfMethod::Satterthwaite, multiplicity: MultiplicitySpec::default() },
    )
    .unwrap();
    assert_approx_eq(scalar_val(&res_n2_sat, "F (among groups)"), sat_2.f_among_groups, 1e-9, 1e-9, "run_nested_analysis Sat F");
    assert_approx_eq(scalar_val(&res_n2_sat, "Nested t"), sat_2.t_nested.unwrap(), 1e-9, 1e-9, "run_nested_analysis Sat t");

    // 2. Unbalanced 3-group Nested 1-way ANOVA
    let mut nt3 = NestedTable::new(3, 5, 5).unwrap();
    let d3: [&[&[f64]]; 3] = [
        &[&[10.1, 10.3, 9.8], &[14.2, 14.5, 13.9, 14.1], &[8.4, 8.6], &[19.1, 19.3, 18.8, 19.0, 19.2]],
        &[&[15.2, 15.5, 14.9, 15.1], &[18.1, 18.4, 17.9], &[12.3, 12.6, 12.1]],
        &[&[22.1, 22.4], &[26.2, 26.5, 25.9, 26.1], &[19.5, 19.8, 19.2], &[31.0, 31.3, 30.8], &[24.0, 24.2, 23.9, 24.1]],
    ];
    for (g, cl) in d3.iter().enumerate() {
        nt3.groups[g].title = format!("U{}", g + 1);
        for (b, reps) in cl.iter().enumerate() {
            for (r, &v) in reps.iter().enumerate() {
                nt3.groups[g].cells[r][b] = Cell::number(v);
            }
        }
    }
    let kr_3 = nested_one_way_anova_with_df_method(&nt3, false, MixedModelDfMethod::KenwardRoger).unwrap();
    let sat_3 = nested_one_way_anova_with_df_method(&nt3, false, MixedModelDfMethod::Satterthwaite).unwrap();
    assert_approx_eq(kr_3.variance_subclusters, 17.728_777_49, 1e-3, 1e-4, "Nested 3grp s2_u");
    assert_approx_eq(kr_3.variance_error, 0.054_006_13, 1e-4, 1e-4, "Nested 3grp s2_e");
    assert_approx_eq(kr_3.f_among_groups, 9.615_621_346_361_93, 1e-3, 1e-4, "Nested 3grp F_kr");
    assert_approx_eq(sat_3.f_among_groups, 9.615_621_834_891_68, 1e-3, 1e-4, "Nested 3grp F_sat");
    assert_approx_eq(kr_3.df2_groups_kenward_roger, 8.999_766_557_901_31, 1e-3, 1e-4, "Nested 3grp nu_kr");
    assert_approx_eq(sat_3.df2_groups_satterthwaite, 8.999_766_562_454_09, 1e-3, 1e-4, "Nested 3grp nu_sat");
    assert_approx_eq(kr_3.p_among_groups, 0.005_832_164_062_51, 1e-5, 1e-3, "Nested 3grp p_kr");
}
