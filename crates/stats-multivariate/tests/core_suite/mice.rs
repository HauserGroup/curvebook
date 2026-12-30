//! `D1` R 4.5.2 numerical oracles and unit tests for Multiple Imputation by Chained Equations
//! (MICE Type-1 PMM) with Rubin (1987) / Barnard–Rubin (1999) pooling.

use crate::common::{mv_cells_sheet, run_kind, scalar as scalar_by_key, tab_by_kind};
use curvebook_doc::{AnalysisKind, Cell, MultivariateSpec, ResultCell, ResultTabKind, VariableRole};
use curvebook_math::ConfidenceLevel;
use curvebook_stats_multivariate::StatsError;
use curvebook_stats_multivariate::multivariate::{MultipleImputationConfig, mice_predictive_mean_matching, rubin_pool_estimates};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("barnard_pb_mi.json", include_str!("../../../stats/tests/oracles/barnard_pb_mi.json")).unwrap()
}

#[test]
fn rubin_pooling_oracle_with_barnard_rubin_df() {
    let oracles = load_oracles();
    let c = oracles.case("rubin_pooling_barnard_rubin_df").unwrap();
    let pooled = rubin_pool_estimates(
        "Slope",
        &c.input_f64_vec(&oracles.file, "q").unwrap(),
        &c.input_f64_vec(&oracles.file, "u").unwrap(),
        Some(c.input_f64(&oracles.file, "df_com").unwrap()),
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert_eq!(pooled.m, 5);
    oracles.assert_case(
        "rubin_pooling_barnard_rubin_df",
        &[
            ("estimate", pooled.estimate.into()),
            ("within_variance", pooled.within_variance.into()),
            ("between_variance", pooled.between_variance.into()),
            ("total_variance", pooled.total_variance.into()),
            ("pooled_se", pooled.pooled_se.into()),
            ("riv", pooled.riv.into()),
            ("lambda", pooled.lambda.into()),
            ("df", pooled.df.into()),
            ("fmi", pooled.fmi.into()),
            ("t_statistic", pooled.t_statistic.into()),
            ("p_value", pooled.p_value.into()),
            ("ci_lo", pooled.ci.0.into()),
            ("ci_hi", pooled.ci.1.into()),
        ],
    );

    let zero_b = rubin_pool_estimates("ZeroMiss", &[3.0, 3.0, 3.0], &[0.25, 0.25, 0.25], Some(18.0), ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx_eq(zero_b.between_variance, 0.0, 1e-12, 1e-12, "zero B");
    assert_approx_eq(zero_b.riv, 0.0, 1e-12, 1e-12, "zero RIV");
    assert_approx_eq(zero_b.fmi, 0.0, 1e-12, 1e-12, "zero FMI");
    assert_approx_eq(zero_b.df, 18.0, 1e-12, 1e-12, "complete-data df preserved when B = 0");
}

#[test]
fn mice_pmm_deterministic_reproducibility_recovery_and_zero_missingness() {
    let labels = vec![String::from("X1"), String::from("X2"), String::from("Y")];
    let n = 24;
    let (mut x1, mut x2, mut y) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    for i in 0..n {
        let (f1, f2, eps) = (1.0 + (i as f64) * 0.5, ((i * 7) % 11) as f64 * 0.3 - 1.2, (((i * 5) % 9) as f64 - 4.0) * 0.05);
        x1.push(Some(f1));
        x2.push(Some(f2));
        y.push(Some(2.0 + 1.5 * f1 - 0.8 * f2 + eps));
    }

    let cfg_invalid_m = MultipleImputationConfig {
        imputations_m: 1,
        max_iters: 5,
        seed: 101,
        response_col: Some(2),
        predictor_cols: vec![0, 1],
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    assert!(matches!(
        mice_predictive_mean_matching(&labels, &[x1.clone(), x2.clone(), y.clone()], &cfg_invalid_m),
        Err(StatsError::InvalidParameter { name: "imputations_m", .. })
    ));
    let res_zero =
        mice_predictive_mean_matching(&labels, &[x1.clone(), x2.clone(), y.clone()], &MultipleImputationConfig { imputations_m: 2, ..cfg_invalid_m })
            .unwrap();
    assert_eq!((res_zero.m, res_zero.total_missing), (2, 0));
    for pm in &res_zero.pooled_means {
        assert_approx_eq(pm.between_variance, 0.0, 1e-12, 1e-12, "zero missingness B = 0");
        assert_approx_eq(pm.fmi, 0.0, 1e-12, 1e-12, "zero missingness FMI = 0");
    }
    assert_approx_eq(res_zero.pooled_regression.as_ref().unwrap()[1].estimate, 1.5, 0.05, 0.05, "complete-case X1 slope");

    let (mut x2_mis, mut y_mis) = (x2.clone(), y.clone());
    for idx in [3, 9, 15, 20] {
        y_mis[idx] = None;
    }
    for idx in [6, 12, 18] {
        x2_mis[idx] = None;
    }
    let cfg_a = MultipleImputationConfig {
        imputations_m: 12,
        max_iters: 10,
        seed: 2026,
        response_col: Some(2),
        predictor_cols: vec![0, 1],
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    let data_mis = [x1.clone(), x2_mis.clone(), y_mis.clone()];
    let res_a = mice_predictive_mean_matching(&labels, &data_mis, &cfg_a).unwrap();
    let res_a_repeat = mice_predictive_mean_matching(&labels, &data_mis, &cfg_a).unwrap();
    assert_eq!((&res_a.imputed_datasets, &res_a.pooled_means, res_a.total_missing), (&res_a_repeat.imputed_datasets, &res_a_repeat.pooled_means, 7));

    assert!(matches!(
        mice_predictive_mean_matching(&labels, &data_mis, &MultipleImputationConfig { seed: 9090, imputations_m: 80, ..cfg_a.clone() }),
        Err(StatsError::InvalidParameter { name: "imputations_m", .. })
    ));
    let res_b = mice_predictive_mean_matching(&labels, &data_mis, &MultipleImputationConfig { seed: 9090, imputations_m: 50, ..cfg_a }).unwrap();
    assert_eq!(res_b.m, 50);
    assert_ne!(res_a.imputed_datasets[0], res_b.imputed_datasets[0]);

    for ds in &res_a.imputed_datasets {
        for r in 0..n {
            if let Some(v) = x1[r] {
                assert_approx_eq(ds[r][0], v, 0.0, 0.0, "observed X1 unchanged");
            }
            if let Some(v) = x2_mis[r] {
                assert_approx_eq(ds[r][1], v, 0.0, 0.0, "observed X2 unchanged");
            } else {
                assert!(ds[r][1].is_finite() && (-1.5..=2.5).contains(&ds[r][1]));
            }
            if let Some(v) = y_mis[r] {
                assert_approx_eq(ds[r][2], v, 0.0, 0.0, "observed Y unchanged");
            } else {
                assert!(ds[r][2].is_finite());
            }
        }
    }
    let reg_a = res_a.pooled_regression.as_ref().unwrap();
    assert_approx_eq(reg_a[0].estimate, 2.0, 0.5, 0.5, "MICE recovered intercept ~ 2");
    assert_approx_eq(reg_a[1].estimate, 1.5, 0.1, 0.1, "MICE recovered X1 slope ~ 1.5");
    assert_approx_eq(reg_a[2].estimate, -0.8, 0.25, 0.25, "MICE recovered X2 slope ~ -0.8");
    assert!(reg_a[1].between_variance > 0.0 && reg_a[1].fmi > 0.0 && reg_a[2].between_variance > 0.0 && reg_a[2].fmi > 0.0);
}

#[test]
fn multiple_imputation_run_analysis_on_mv_with_label_column_and_errors() {
    let (mut id_c, mut a_c, mut b_c, mut y_c) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for r in 0..16 {
        let (a, b) = (10.0 + (r as f64) * 1.5, ((r * 3) % 7) as f64 - 3.0);
        id_c.push(Cell::text(format!("ID-{r:02}")));
        a_c.push(Cell::number(a));
        b_c.push(if r == 4 || r == 11 { Cell::empty() } else { Cell::number(b) });
        y_c.push(match r {
            5 => Cell::excluded_number(9999.0),
            9 => Cell::empty(),
            _ => Cell::number(5.0 + 0.8 * a + 1.2 * b),
        });
    }
    let sheet = mv_cells_sheet(
        "mi-mv",
        &[("PatientId", Some(VariableRole::Label), &id_c), ("BiomarkerA", None, &a_c), ("BiomarkerB", None, &b_c), ("Outcome", None, &y_c)],
    );

    let res_means = run_kind(
        &sheet,
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 6,
            max_iters: 8,
            seed: 77,
            response_column: None,
            predictor_columns: Vec::new(),
        }),
    )
    .unwrap();
    assert_approx_eq(scalar_by_key(&res_means, "Imputations (m)"), 6.0, 1e-12, 1e-12, "m = 6 scalar");
    assert_approx_eq(scalar_by_key(&res_means, "Total missing cells"), 4.0, 1e-12, 1e-12, "4 missing cells");
    let ms = tab_by_kind(&res_means, ResultTabKind::MainSummary);
    assert_eq!(ms.row_labels, vec!["BiomarkerA", "BiomarkerB", "Outcome"]);
    assert!(matches!(ms.rows[2][0], ResultCell::Number { .. }));

    let res_reg = run_kind(
        &sheet,
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 8,
            max_iters: 10,
            seed: 123,
            response_column: Some(3),
            predictor_columns: vec![1, 2],
        }),
    )
    .unwrap();
    assert_eq!(tab_by_kind(&res_reg, ResultTabKind::ParametersAndConfidenceIntervals).row_labels, vec!["Intercept", "BiomarkerA", "BiomarkerB"]);
    assert_approx_eq(scalar_by_key(&res_reg, "Reg BiomarkerA: Pooled estimate"), 0.8, 0.15, 0.15, "MV pooled BiomarkerA slope");
    assert_approx_eq(scalar_by_key(&res_reg, "Reg BiomarkerB: Pooled estimate"), 1.2, 0.25, 0.25, "MV pooled BiomarkerB slope");
    assert!(!tab_by_kind(&res_reg, ResultTabKind::Diagnostics).rows.is_empty() && res_reg.checklist.iter().any(|c| c.assumption.contains("FMI")));

    assert!(matches!(
        run_kind(
            &sheet,
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
                imputations_m: 5,
                max_iters: 5,
                seed: 1,
                response_column: Some(99),
                predictor_columns: vec![1]
            })
        ),
        Err(StatsError::MissingColumn { index: 99 })
    ));
    assert!(matches!(
        mice_predictive_mean_matching(
            &["A".into(), "B".into()],
            &[vec![Some(1.0), Some(2.0), Some(3.0)], vec![Some(5.0), None, None]],
            &MultipleImputationConfig::default()
        ),
        Err(StatsError::InsufficientSampleSize { .. })
    ));
}

#[test]
fn cb145_mice_fully_excluded_row_position_invariant_and_partial_policy() {
    let base_a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let base_b = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0];
    let mk_sheet = |id: &str, ex_pos: Option<usize>| {
        let mut a = Vec::new();
        let mut b = Vec::new();
        for i in 0..base_a.len() {
            if ex_pos == Some(i) {
                a.push(Cell::excluded_number(99.0));
                b.push(Cell::excluded_number(199.0));
            }
            a.push(Cell::number(base_a[i]));
            b.push(Cell::number(base_b[i]));
        }
        if ex_pos == Some(base_a.len()) {
            a.push(Cell::excluded_number(99.0));
            b.push(Cell::excluded_number(199.0));
        }
        mv_cells_sheet(id, &[("X1", None, &a), ("X2", None, &b)])
    };

    let spec_kind = AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
        imputations_m: 5,
        max_iters: 6,
        seed: 42,
        response_column: None,
        predictor_columns: Vec::new(),
    });
    let r_none = run_kind(&mk_sheet("mi-none", None), spec_kind.clone()).unwrap();
    let r_end = run_kind(&mk_sheet("mi-end", Some(6)), spec_kind.clone()).unwrap();
    let r_mid = run_kind(&mk_sheet("mi-mid", Some(3)), spec_kind.clone()).unwrap();

    for (tag, res) in [("end", &r_end), ("mid", &r_mid)] {
        assert_approx_eq(scalar_by_key(res, "Total missing cells"), 0.0, 1e-12, 1e-12, &format!("{tag} zero imputed"));
        assert_approx_eq(scalar_by_key(res, "X1: Pooled mean"), 3.5, 1e-12, 1e-12, &format!("{tag} X1 mean"));
        assert_approx_eq(scalar_by_key(res, "X1: FMI"), 0.0, 1e-12, 1e-12, &format!("{tag} X1 FMI"));
        assert_eq!(res.observation_accounting.as_ref().unwrap().analyzed, r_none.observation_accounting.as_ref().unwrap().analyzed);
        assert_eq!(res.observation_accounting.as_ref().unwrap().omitted_excluded, 1, "{tag} omitted_excluded must match checklist");
        assert_eq!(res.observation_accounting.as_ref().unwrap().rows_omitted(), 1, "{tag} rows_omitted must reflect omitted_excluded");
        assert!(
            res.checklist.iter().any(|c| c.assumption == "Excluded observations in multiple imputation"
                && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("1 fully excluded"))),
            "{tag} missing exclusion policy checklist"
        );
    }
}

#[test]
fn mice_pmm_preserves_donor_matching_on_femtomolar_scale_data() {
    // Removing `.max(1.0)` from the PMM tie cutoff ensures femtomolar (~1e-14) data
    // matches donors near the predicted value instead of collapsing to uniform random sampling.
    let labels = vec![String::from("X"), String::from("Y")];
    let x_base: Vec<Option<f64>> = (1..=20).map(|i| Some(i as f64 + if i % 2 == 0 { 0.25 } else { 0.0 })).collect();
    let mut y_base: Vec<Option<f64>> = x_base.iter().map(|v| v.map(|x| x * 10.0)).collect();
    y_base[1] = None; // near bottom of range (~22.5)
    y_base[18] = None; // near top of range (~190)
    let cfg = MultipleImputationConfig {
        imputations_m: 5,
        max_iters: 5,
        seed: 42,
        response_col: None,
        predictor_cols: Vec::new(),
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    let res_unit = mice_predictive_mean_matching(&labels, &[x_base.clone(), y_base.clone()], &cfg).unwrap();

    for scale in [2.0_f64.powi(-46), 1e-14_f64] {
        let x_small: Vec<Option<f64>> = x_base.iter().map(|v| v.map(|z| z * scale)).collect();
        let y_small: Vec<Option<f64>> = y_base.iter().map(|v| v.map(|z| z * scale)).collect();
        let res_small = mice_predictive_mean_matching(&labels, &[x_small, y_small], &cfg).unwrap();
        assert_approx_eq(
            res_small.pooled_means[1].estimate / scale,
            res_unit.pooled_means[1].estimate,
            1e-9,
            1e-9,
            &format!("scale={scale:e} PMM pooled mean matches unit scale"),
        );
    }
}

#[test]
fn mice_ulp_constant_column_suppresses_spurious_se_and_zero_width_ci() {
    let labels = vec![String::from("UlpConst"), String::from("X")];
    let ulp_col = vec![
        Some(0.3_f64),
        Some(0.3),
        None,
        Some(0.1_f64 + 0.2_f64),
        Some(0.1_f64 + 0.2_f64),
        Some(0.3),
        None,
        Some(0.1_f64 + 0.2_f64),
        Some(0.3),
        Some(0.1_f64 + 0.2_f64),
    ];
    let x_col: Vec<Option<f64>> = (1..=10).map(|i| Some(i as f64)).collect();
    let cfg = MultipleImputationConfig {
        imputations_m: 5,
        max_iters: 5,
        seed: 17,
        response_col: Some(0),
        predictor_cols: vec![1],
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    let res = mice_predictive_mean_matching(&labels, &[ulp_col, x_col], &cfg).unwrap();
    let pm = &res.pooled_means[0];
    assert_eq!(pm.pooled_se, 0.0, "1-ULP constant column pooled_se must be 0");
    assert!(pm.ci.0.is_nan() && pm.ci.1.is_nan(), "1-ULP constant pooled mean CI must be NaN, got {:?}", pm.ci);
    assert!(pm.p_value.is_nan(), "1-ULP constant pooled mean P must be NaN, got {}", pm.p_value);

    let reg = res.pooled_regression.as_ref().expect("pooled regression");
    let slope = &reg[1];
    assert_eq!(slope.pooled_se, 0.0, "1-ULP constant outcome slope SE must be 0");
    assert!(slope.p_value.is_nan(), "1-ULP constant outcome slope P must be NaN, got {}", slope.p_value);
    assert!(slope.ci.0.is_nan() && slope.ci.1.is_nan(), "1-ULP constant outcome slope CI must be NaN");
}

#[test]
fn mice_extreme_tiny_scale_1e_minus_170_preserves_nonzero_pooled_se() {
    let labels = vec![String::from("Y"), String::from("X")];
    let x_base: Vec<Option<f64>> = (1..=12).map(|i| Some(i as f64)).collect();
    let y_base: Vec<Option<f64>> =
        vec![Some(2.1), Some(4.3), None, Some(8.2), Some(9.7), Some(12.4), None, Some(15.8), Some(18.5), Some(19.9), Some(22.3), Some(24.1)];
    let scale = 1e-170_f64;
    let x_tiny: Vec<Option<f64>> = x_base.iter().map(|v| v.map(|z| z * scale)).collect();
    let y_tiny: Vec<Option<f64>> = y_base.iter().map(|v| v.map(|z| z * scale)).collect();
    let cfg = MultipleImputationConfig {
        imputations_m: 5,
        max_iters: 5,
        seed: 23,
        response_col: Some(0),
        predictor_cols: vec![1],
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    let r_base = mice_predictive_mean_matching(&labels, &[y_base, x_base], &cfg).unwrap();
    let r_tiny = mice_predictive_mean_matching(&labels, &[y_tiny, x_tiny], &cfg).unwrap();
    assert!(r_tiny.pooled_means[0].pooled_se > 0.0, "1e-170 pooled mean SE must not underflow to 0");
    assert_approx_eq(r_tiny.pooled_means[0].pooled_se / scale, r_base.pooled_means[0].pooled_se, 1e-6, 1e-6, "1e-170 pooled mean SE");
    assert!(r_tiny.pooled_means[0].ci.1 > r_tiny.pooled_means[0].ci.0, "1e-170 pooled mean CI must have positive width");

    let reg_b = r_base.pooled_regression.as_ref().unwrap();
    let reg_t = r_tiny.pooled_regression.as_ref().unwrap();
    assert!(reg_t[0].pooled_se > 0.0 && reg_t[1].pooled_se > 0.0, "1e-170 pooled regression SEs must not underflow");
    assert_approx_eq(reg_t[1].pooled_se, reg_b[1].pooled_se, 1e-6, 1e-6, "1e-170 slope SE is scale-invariant when both X & Y scaled");
}

#[test]
fn mice_extreme_opposite_scales_y1e160_x1e_minus_150_avoids_scale_product_overflow() {
    let labels = vec![String::from("Y"), String::from("X")];
    let x_base: Vec<Option<f64>> = (1..=12).map(|i| Some(i as f64)).collect();
    // Large offset on Y makes y_scale ~ 1e160 when scaled by 1e156 while keeping the true slope
    // ~ 2e306 representable in f64 even though y_scale * inv_x_scale (~ 2^1027) overflows f64::MAX.
    let y_base: Vec<Option<f64>> = vec![
        Some(10_002.1),
        Some(10_004.3),
        None,
        Some(10_008.2),
        Some(10_009.7),
        Some(10_012.4),
        None,
        Some(10_015.8),
        Some(10_018.5),
        Some(10_019.9),
        Some(10_022.3),
        Some(10_024.1),
    ];
    let cfg = MultipleImputationConfig {
        imputations_m: 5,
        max_iters: 5,
        seed: 29,
        response_col: Some(0),
        predictor_cols: vec![1],
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    let r_base = mice_predictive_mean_matching(&labels, &[y_base.clone(), x_base.clone()], &cfg).unwrap();
    let reg_b = r_base.pooled_regression.as_ref().unwrap();

    // Case 1: Y ~ 1e160, X ~ 1e-150 (y_scale * inv_x_scale overflows f64::MAX, true slope ~ 2e306 fits).
    let (y_mul, x_mul) = (1e156_f64, 1e-150_f64);
    let y_hi: Vec<Option<f64>> = y_base.iter().map(|v| v.map(|z| z * y_mul)).collect();
    let x_lo: Vec<Option<f64>> = x_base.iter().map(|v| v.map(|z| z * x_mul)).collect();
    let r_opp = mice_predictive_mean_matching(&labels, &[y_hi, x_lo], &cfg).expect("Y~1e160, X~1e-150 must not overflow");
    let slope_opp = &r_opp.pooled_regression.as_ref().unwrap()[1];
    assert!(slope_opp.estimate.is_finite() && slope_opp.pooled_se.is_finite() && slope_opp.pooled_se > 0.0, "slope={slope_opp:?}");
    assert!(slope_opp.ci.0.is_finite() && slope_opp.ci.1.is_finite() && slope_opp.ci.1 > slope_opp.ci.0, "ci={:?}", slope_opp.ci);
    assert_approx_eq(slope_opp.t_statistic, reg_b[1].t_statistic, 1e-6, 1e-6, "opposite-scale t");
    assert_approx_eq(slope_opp.p_value, reg_b[1].p_value, 1e-6, 1e-6, "opposite-scale p");
    assert_approx_eq((slope_opp.estimate / y_mul) * x_mul, reg_b[1].estimate, 1e-6, 1e-6, "opposite-scale estimate");
    assert_approx_eq((slope_opp.pooled_se / y_mul) * x_mul, reg_b[1].pooled_se, 1e-6, 1e-6, "opposite-scale pooled_se");

    // Case 2: Y ~ 1e-156, X ~ 1e150 (y_scale * inv_x_scale underflows; t/P must stay exact).
    let y_lo: Vec<Option<f64>> = y_base.iter().map(|v| v.map(|z| z * 1e-156)).collect();
    let x_hi: Vec<Option<f64>> = x_base.iter().map(|v| v.map(|z| z * 1e150)).collect();
    let r_rev = mice_predictive_mean_matching(&labels, &[y_lo, x_hi], &cfg).expect("Y~1e-156, X~1e150 must succeed");
    let slope_rev = &r_rev.pooled_regression.as_ref().unwrap()[1];
    assert_approx_eq(slope_rev.t_statistic, reg_b[1].t_statistic, 1e-6, 1e-6, "reverse-scale t");
    assert_approx_eq(slope_rev.p_value, reg_b[1].p_value, 1e-6, 1e-6, "reverse-scale p");
}

#[test]
fn mice_complete_data_matches_r_lm_and_rubin_pooling_matches_statsmodels() {
    // 1. Complete-data MICE OLS equivalence against R 4.6.1 `stats::lm` + `stats::confint`.
    let r_oracles =
        CaseFile::from_json_str("clustering_validity.json", include_str!("../../../stats/tests/oracles/clustering_validity.json")).unwrap();
    let r_case = r_oracles.case("mice_complete_data_lm_r").unwrap();
    let x1: Vec<Option<f64>> = r_case.input_f64_vec(&r_oracles.file, "x1").unwrap().into_iter().map(Some).collect();
    let x2: Vec<Option<f64>> = r_case.input_f64_vec(&r_oracles.file, "x2").unwrap().into_iter().map(Some).collect();
    let y: Vec<Option<f64>> = r_case.input_f64_vec(&r_oracles.file, "y").unwrap().into_iter().map(Some).collect();

    let labels = vec![String::from("x1"), String::from("x2"), String::from("y")];
    let cfg = MultipleImputationConfig {
        imputations_m: 5,
        max_iters: 5,
        seed: 42,
        response_col: Some(2),
        predictor_cols: vec![0, 1],
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    let mi = mice_predictive_mean_matching(&labels, &[x1, x2, y], &cfg).unwrap();
    assert_eq!(mi.total_missing, 0);
    let reg = mi.pooled_regression.as_ref().expect("complete-data pooled regression");
    assert_eq!(reg.len(), 3);
    for term in reg {
        assert_approx_eq(term.between_variance, 0.0, 1e-12, 1e-12, "complete-data B == 0");
        assert_approx_eq(term.fmi, 0.0, 1e-12, 1e-12, "complete-data FMI == 0");
    }

    let coefs: Vec<f64> = reg.iter().map(|t| t.estimate).collect();
    let ses: Vec<f64> = reg.iter().map(|t| t.pooled_se).collect();
    let ts: Vec<f64> = reg.iter().map(|t| t.t_statistic).collect();
    let ps: Vec<f64> = reg.iter().map(|t| t.p_value).collect();
    let ci_lo: Vec<f64> = reg.iter().map(|t| t.ci.0).collect();
    let ci_hi: Vec<f64> = reg.iter().map(|t| t.ci.1).collect();

    r_oracles.assert_case(
        "mice_complete_data_lm_r",
        &[
            ("lm_coef", coefs.into()),
            ("lm_se", ses.into()),
            ("lm_t", ts.into()),
            ("lm_df", reg[0].df.into()),
            ("lm_p", ps.into()),
            ("lm_ci_lo", ci_lo.into()),
            ("lm_ci_hi", ci_hi.into()),
        ],
    );

    // 2. Rubin pooling against statsmodels 0.15.0 `statsmodels.imputation.mice.MICE.fit()`.
    let py_oracles =
        CaseFile::from_json_str("clustering_kde_roc_oracles.json", include_str!("../../../stats/tests/oracles/clustering_kde_roc_oracles.json"))
            .unwrap();
    let py_case = py_oracles.case("mice_rubin_pooling_statsmodels").unwrap();
    let estimates = py_case.input_f64_vec(&py_oracles.file, "estimates").unwrap();
    let bse = py_case.input_f64_vec(&py_oracles.file, "bse").unwrap();
    let variances: Vec<f64> = bse.iter().map(|s| s * s).collect();

    let pooled = rubin_pool_estimates("x1", &estimates, &variances, None, ConfidenceLevel::DEFAULT_95).unwrap();
    let lambda_ratio = (pooled.total_variance - pooled.within_variance) / pooled.total_variance;
    assert_approx_eq(pooled.lambda, lambda_ratio, 1e-12, 1e-12, "Rubin lambda == (T - U_bar) / T");

    py_oracles.assert_case(
        "mice_rubin_pooling_statsmodels",
        &[("estimate", pooled.estimate.into()), ("pooled_se", pooled.pooled_se.into()), ("frac_miss_info", lambda_ratio.into())],
    );
}

#[test]
fn rubin_pooling_matches_van_buuren_2018_fimd_and_df_old_asymptotic_limit() {
    let pub_oracles =
        CaseFile::from_json_str("mice_fimd_2018_published.json", include_str!("../../../stats/tests/oracles/mice_fimd_2018_published.json")).unwrap();
    let f = &pub_oracles.file;

    // Reconstruct exact m-imputation arrays matching published (qbar, ubar, b) via s = sqrt(0.9 * b).
    let run_fimd_case = |case_id: &str| {
        let c = pub_oracles.case(case_id).unwrap();
        let m = usize::try_from(c.input_i64(f, "m").unwrap()).unwrap();
        let qbar = c.input_f64(f, "qbar").unwrap();
        let ubar = c.input_f64(f, "ubar").unwrap();
        let b = c.input_f64(f, "b").unwrap();
        let df_com = c.input_f64(f, "df_com").unwrap();
        let half = m / 2;
        let s = (((m - 1) as f64 / (m as f64)) * b).sqrt();
        let mut q = vec![qbar - s; half];
        q.extend(std::iter::repeat_n(qbar + s, m - half));
        let u = vec![ubar; m];
        (rubin_pool_estimates(case_id, &q, &u, Some(df_com), ConfidenceLevel::DEFAULT_95).unwrap(), q, u)
    };

    let (age, age_q, age_u) = run_fimd_case("fimd_2018_nhanes_age");
    pub_oracles.assert_case(
        "fimd_2018_nhanes_age",
        &[
            ("estimate", age.estimate.into()),
            ("total_variance", age.total_variance.into()),
            ("pooled_se", age.pooled_se.into()),
            ("t_statistic", age.t_statistic.into()),
            ("df", age.df.into()),
            ("p_value", age.p_value.into()),
            ("ci_lo", age.ci.0.into()),
            ("ci_hi", age.ci.1.into()),
            ("riv", age.riv.into()),
            ("lambda", age.lambda.into()),
            ("fmi", age.fmi.into()),
        ],
    );

    let (icpt, icpt_q, icpt_u) = run_fimd_case("fimd_2018_nhanes_intercept");
    pub_oracles.assert_case(
        "fimd_2018_nhanes_intercept",
        &[
            ("estimate", icpt.estimate.into()),
            ("total_variance", icpt.total_variance.into()),
            ("pooled_se", icpt.pooled_se.into()),
            ("t_statistic", icpt.t_statistic.into()),
            ("df", icpt.df.into()),
            ("ci_lo", icpt.ci.0.into()),
            ("ci_hi", icpt.ci.1.into()),
            ("riv", icpt.riv.into()),
            ("lambda", icpt.lambda.into()),
            ("fmi", icpt.fmi.into()),
        ],
    );

    // FIMD §2.3.6 exact asymptotic limit: as df_com -> infinity (1e12), Barnard-Rubin pooling
    // converges to Rubin (1987) df_old (`complete_data_df = None`) on df, fmi, p_value, and CI.
    for (tag, q, u) in [("age", &age_q, &age_u), ("intercept", &icpt_q, &icpt_u)] {
        let lim_large = rubin_pool_estimates(tag, q, u, Some(1.0e12), ConfidenceLevel::DEFAULT_95).unwrap();
        let df_old = rubin_pool_estimates(tag, q, u, None, ConfidenceLevel::DEFAULT_95).unwrap();
        assert_approx_eq(lim_large.df, df_old.df, 1e-7, 1e-7, &format!("{tag} df_com=1e12 -> df_old"));
        assert_approx_eq(lim_large.fmi, df_old.fmi, 1e-10, 1e-10, &format!("{tag} df_com=1e12 -> fmi_old"));
        assert_approx_eq(lim_large.p_value, df_old.p_value, 1e-10, 1e-9, &format!("{tag} df_com=1e12 -> p_old"));
        assert_approx_eq(lim_large.ci.0, df_old.ci.0, 1e-9, 1e-9, &format!("{tag} df_com=1e12 -> ci_lo_old"));
        assert_approx_eq(lim_large.ci.1, df_old.ci.1, 1e-9, 1e-9, &format!("{tag} df_com=1e12 -> ci_hi_old"));
    }
}
