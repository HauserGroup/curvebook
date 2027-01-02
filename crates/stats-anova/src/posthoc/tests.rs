#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod,
    SheetId, TableArchetype,
};
use curvebook_math::dist::student_t_two_sided_p;

use super::families::{CriticalValueMemo, compare_independent_newman_keuls};
use super::{NamedSliceContrast, welch_two_slice_stats};
use curvebook_stats_core::StatsError;

/// `CB-1102`: a between-subject level whose SD overflows `f64::MAX` must give a conservative
/// `se = +Inf` (p = 1), not `se = 0` (p = 0), in the RM Welch between-level contrast.
#[test]
fn welch_two_slice_stats_keeps_overflowed_sd_infinite() {
    let (diff, se, df) = welch_two_slice_stats(&[-1.5e308, 1.5e308], &[0.0, 1.0]).unwrap();
    assert!(diff.abs() <= 1.0 && se == f64::INFINITY && df == 1.0, "diff={diff}, se={se}, df={df}");
    let p = student_t_two_sided_p(diff / se, df).unwrap();
    assert!((p - 1.0).abs() < 1e-12, "p={p}");
}

#[test]
fn critical_value_is_computed_once_per_distinct_df_and_errors_are_not_cached() {
    let mut memo = CriticalValueMemo::new();
    let mut calls = 0usize;
    let mut eval = |memo: &mut CriticalValueMemo, df: f64| {
        memo.get(6, 3, df, |d| {
            calls += 1;
            Ok(d.sqrt())
        })
        .unwrap()
    };
    // A pooled-df family of many pairs evaluates the inverse once; values stay bit-identical.
    let first = eval(&mut memo, 37.0);
    for _ in 0..500 {
        assert_eq!(eval(&mut memo, 37.0).to_bits(), first.to_bits());
    }
    // Welch-style families with distinct df evaluate each df once.
    for df in [12.5, 19.25, 12.5, 19.25] {
        assert_eq!(eval(&mut memo, df).to_bits(), df.sqrt().to_bits());
    }
    assert_eq!(calls, 3);

    // A failed inversion propagates and is retried rather than cached.
    let err = memo.get(6, 3, 4.0, |_| Err(StatsError::InvalidParameter { name: "df", value: 4.0 }));
    assert!(err.is_err());
    assert_eq!(memo.get(6, 3, 4.0, |d| Ok(d * 2.0)).unwrap(), 8.0);
    // Different family sizes at the same df are separate entries.
    assert_eq!(memo.get(7, 3, 37.0, |d| Ok(d + 1.0)).unwrap(), 38.0);
}

#[test]
fn critical_value_memo_max_isf_separates_alpha_levels() {
    let mut shared = CriticalValueMemo::new();
    let q_05 = shared.max_isf(0.05, 1, 4, 20.0).unwrap();
    let q_01 = shared.max_isf(0.01, 1, 4, 20.0).unwrap();
    assert!(q_01 > q_05 + 0.5, "alpha=0.01 critical value ({q_01}) must exceed alpha=0.05 ({q_05})");

    let mut fresh_05 = CriticalValueMemo::new();
    let mut fresh_01 = CriticalValueMemo::new();
    assert_eq!(q_05.to_bits(), fresh_05.max_isf(0.05, 1, 4, 20.0).unwrap().to_bits());
    assert_eq!(q_01.to_bits(), fresh_01.max_isf(0.01, 1, 4, 20.0).unwrap().to_bits());
    // Cache hits return bit-identical values for each alpha.
    assert_eq!(shared.max_isf(0.05, 1, 4, 20.0).unwrap().to_bits(), q_05.to_bits());
    assert_eq!(shared.max_isf(0.01, 1, 4, 20.0).unwrap().to_bits(), q_01.to_bits());
}

#[test]
fn rm_nonsphericity_duncan_exceeds_raw_p_and_matches_studentized_range() -> Result<(), Box<dyn std::error::Error>> {
    // 1a. Independent 2-level slice contrasts (N6-2): each slice spans c = 2 means, so Duncan
    //     protection alpha_2 = alpha coincides with step-down SNK across m_rem slices.
    let df = 12.0;
    let entries = [
        NamedSliceContrast { id_a: 0, id_b: 3, label_a: "A", label_b: "D", diff: 3.0, se: 1.0, df },
        NamedSliceContrast { id_a: 0, id_b: 2, label_a: "A", label_b: "C", diff: 2.5, se: 1.0, df },
        NamedSliceContrast { id_a: 0, id_b: 1, label_a: "A", label_b: "B", diff: 2.0, se: 1.0, df },
    ];
    let stats: Vec<f64> = entries.iter().map(|e| e.diff / e.se).collect();
    let raw_p: Vec<f64> = stats.iter().map(|&t| student_t_two_sided_p(t, df)).collect::<Result<_, _>>()?;
    let mut memo = CriticalValueMemo::new();
    let duncan = compare_independent_newman_keuls(&entries, &stats, &raw_p, 0.05, &mut memo, true)?;
    let snk = compare_independent_newman_keuls(&entries, &stats, &raw_p, 0.05, &mut memo, false)?;
    for i in 0..3 {
        assert!((duncan[i].adjusted_p_or_q - snk[i].adjusted_p_or_q).abs() < 1e-12, "2-level slice Duncan == SNK at {i}");
    }
    assert!(duncan[0].adjusted_p_or_q > raw_p[0] + 1e-3);
    assert!((duncan[2].adjusted_p_or_q - raw_p[2]).abs() < 1e-12, "final 1-slice step equals raw_p");

    // 1b. Direct 4-mean Duncan contrast-family check against R 4.5.2 Studentized range formula:
    //     df = 12, span 4 (t = 3.0) -> 0.016051, span 3 (t = 2.5) -> 0.034091.
    let levels = vec![(0, "A".into()), (1, "B".into()), (2, "C".into()), (3, "D".into())];
    let level_means = vec![Some(0.0), Some(1.0), Some(2.5), Some(3.0)];
    let pairs = vec![
        (0, 3, super::ContrastEstimate { diff: -3.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (0, 2, super::ContrastEstimate { diff: -2.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (1, 3, super::ContrastEstimate { diff: -2.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (0, 1, super::ContrastEstimate { diff: -1.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (1, 2, super::ContrastEstimate { diff: -1.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        (2, 3, super::ContrastEstimate { diff: -0.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
    ];
    let mspec = MultiplicitySpec { method: MultiplicityMethod::Duncan, ..MultiplicitySpec::default() };
    let (fam_dunc, _) = super::compare_contrast_family(super::ContrastFamilyEval {
        levels: &levels,
        level_means: &level_means,
        mult_spec: &mspec,
        confidence: curvebook_math::ConfidenceLevel::DEFAULT_95,
        n_slices: 1,
        pairs,
    })?;
    let oracles =
        curvebook_testkit::oracle::CaseFile::from_json_str("unit_oracles.json", include_str!("../../../stats/tests/oracles/unit_oracles.json"))?;
    oracles.assert_case(
        "posthoc_duncan_4mean_df12",
        &[("span4_adjusted_p", fam_dunc[0].adjusted_p_or_q.into()), ("span3_adjusted_p", fam_dunc[1].adjusted_p_or_q.into())],
    );

    // 2. End-to-end non-sphericity RM one-way ANOVA (Geisser-Greenhouse) with Duncan vs Fisher LSD vs SNK.
    let mut tbl = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 6)?;
    let data = [
        ("T0", [10.0, 11.2, 9.8, 10.5, 10.9, 10.1]),
        ("T1", [10.7, 11.8, 10.9, 11.1, 11.5, 10.9]),
        ("T2", [11.6, 12.9, 11.4, 12.2, 12.8, 12.0]),
        ("T3", [13.2, 15.1, 12.6, 14.0, 14.9, 13.7]),
    ];
    for (c, (title, vals)) in data.into_iter().enumerate() {
        tbl.data_sets[c].title = String::from(title);
        for (r, v) in vals.into_iter().enumerate() {
            tbl.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("rm-duncan"), "RM Non-Sphericity", TableArchetype::Column(tbl))?;
    let run_rm = |method: MultiplicityMethod| -> Result<Vec<f64>, Box<dyn std::error::Error>> {
        let one_way_spec = OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures,
            sphericity_correction: curvebook_doc::RmSphericityCorrection::GreenhouseGeisser,
            multiplicity: MultiplicitySpec { method, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        };
        let spec = AnalysisSpec::new(SheetId::new("res-rm"), SheetId::new("rm-duncan"), AnalysisKind::OneWayAnova(one_way_spec.clone()))?;
        let rs = crate::run_one_way_anova(&ds, &spec, &one_way_spec)?;
        Ok(rs.pairwise_comparisons.iter().map(|p| p.raw_p_or_q).collect())
    };
    let p_lsd = run_rm(MultiplicityMethod::FisherLsd)?;
    let p_dunc = run_rm(MultiplicityMethod::Duncan)?;
    let p_snk = run_rm(MultiplicityMethod::NewmanKeuls)?;
    assert_eq!(p_dunc.len(), 6);
    let strictly_adjusted = p_dunc.iter().zip(&p_lsd).filter(|&(&d, &raw)| d > raw * 1.05 && d > raw + 1e-12).count();
    assert!(strictly_adjusted >= 3, "expected RM non-sphericity Duncan to adjust multi-span contrasts above raw_p: {p_dunc:?} vs {p_lsd:?}");
    for i in 0..6 {
        assert!(p_dunc[i] >= p_lsd[i] - 1e-12 && p_dunc[i] <= p_snk[i] + 1e-12, "pair {i}: lsd={} dunc={} snk={}", p_lsd[i], p_dunc[i], p_snk[i]);
    }
    Ok(())
}

#[test]
fn paired_diff_stats_matches_exact_mean_se_df_and_handles_degenerates() {
    // [2, 4, 6, 8]: mean = 5, css = 20, s^2 = 20/3, se = sqrt((20/3)/4) = sqrt(5/3), df = 3.
    let (mean, se, df) = super::paired_diff_stats(&[2.0, 4.0, 6.0, 8.0]).unwrap();
    assert!((mean - 5.0).abs() < 1e-12);
    assert!((se - (5.0_f64 / 3.0).sqrt()).abs() < 1e-12);
    assert_eq!(df, 3.0);

    // Zero-variance constant differences -> se = 0, df = n - 1.
    let (mean_c, se_c, df_c) = super::paired_diff_stats(&[3.5, 3.5, 3.5]).unwrap();
    assert!((mean_c - 3.5).abs() < 1e-12);
    assert_eq!(se_c, 0.0);
    assert_eq!(df_c, 2.0);

    // Singleton -> se = 0, df = 1.
    let (mean_1, se_1, df_1) = super::paired_diff_stats(&[7.25]).unwrap();
    assert!((mean_1 - 7.25).abs() < 1e-12);
    assert_eq!(se_1, 0.0);
    assert_eq!(df_1, 1.0);

    // Empty slice -> error.
    assert!(super::paired_diff_stats(&[]).is_err());
}

fn sample_ols_2x2_model(row_proj_diag: [f64; 4]) -> crate::factorial::OlsPostHocModel {
    use curvebook_math::linalg::DenseMatrix;
    use std::collections::BTreeMap;

    let mut proj = vec![0.0; 16];
    let mut cov = vec![0.0; 16];
    for i in 0..4 {
        proj[i * 4 + i] = row_proj_diag[i];
        cov[i * 4 + i] = 0.25;
    }
    crate::factorial::OlsPostHocModel {
        factor_levels: vec![vec!["A0".into(), "A1".into()], vec!["B0".into(), "B1".into()]],
        factor_basis: vec![vec![vec![-1.0], vec![1.0]], vec![vec![-1.0], vec![1.0]]],
        subsets: vec![vec![0], vec![1], vec![0, 1]],
        total_cols: 4,
        beta: vec![10.0, 2.0, 3.0, 1.0],
        cov_unscaled: DenseMatrix::from_row_major(4, 4, cov).unwrap(),
        row_proj: DenseMatrix::from_row_major(4, 4, proj).unwrap(),
        sd_resid: 1.5_f64.sqrt(),
        df_resid: 12.0,
        cell_stats: BTreeMap::new(),
    }
}

fn sample_rm_balanced_2x3_model() -> crate::rm_two_way::RmBalancedPostHocModel {
    use curvebook_doc::RepeatedMeasuresDesign;

    let cell_samples = vec![
        vec![vec![1.0, 4.0, 7.0], vec![2.0, 5.0, 8.0], vec![6.0, 9.0, 12.0]],
        vec![vec![10.0, 13.0, 16.0], vec![11.0, 14.0, 17.0], vec![15.0, 18.0, 21.0]],
    ];
    let cell_means = vec![vec![4.0, 5.0, 9.0], vec![13.0, 14.0, 18.0]];
    let row_means = vec![6.0, 15.0];
    let col_means = vec![8.5, 9.5, 13.5];
    crate::rm_two_way::RmBalancedPostHocModel {
        design: RepeatedMeasuresDesign::BothFactorsMatched,
        s_count: 3,
        a_count: 2,
        b_count: 3,
        group_counts: vec![3, 3],
        row_means,
        col_means,
        cell_means,
        err_a_ms: 1.0,
        err_a_df: 2.0,
        err_b_ms: 1.5,
        err_b_df: 4.0,
        err_ab_ms: 0.75,
        err_ab_df: 4.0,
        err_exp: 0,
        cell_samples,
    }
}

fn sample_rm_three_way_2x2x2_model() -> crate::rm_two_way::RmThreeWayPostHocModel {
    // 3 subjects x 2 (A, between) x 2 (B, within) x 2 (C, within).
    let subject_data = vec![
        vec![vec![vec![1.0, 3.0], vec![5.0, 7.0]], vec![vec![2.0, 6.0], vec![10.0, 14.0]]],
        vec![vec![vec![2.0, 4.0], vec![7.0, 9.0]], vec![vec![5.0, 9.0], vec![11.0, 17.0]]],
        vec![vec![vec![3.0, 5.0], vec![6.0, 8.0]], vec![vec![5.0, 9.0], vec![15.0, 23.0]]],
    ];
    let mut cell_means = vec![vec![vec![0.0; 2]; 2]; 2];
    for a in 0..2 {
        for b in 0..2 {
            for c in 0..2 {
                cell_means[a][b][c] = (0..3).map(|s| subject_data[s][a][b][c]).sum::<f64>() / 3.0;
            }
        }
    }
    let mut stratum_ms_df = [(0.0, 0.0); 8];
    stratum_ms_df[0] = (1.2, 4.0);
    stratum_ms_df[2] = (2.4, 4.0); // B within
    stratum_ms_df[4] = (1.8, 4.0); // C within
    stratum_ms_df[6] = (0.9, 4.0); // B x C within
    crate::rm_two_way::RmThreeWayPostHocModel {
        dims: [3, 2, 2, 2],
        rm_factors: [false, true, true],
        cell_means,
        stratum_ms_df,
        err_exp: 0,
        subject_data,
    }
}

fn sample_reml_2x2_model(df_method: curvebook_doc::MixedModelDfMethod, estimable: bool) -> super::RemlContrastModel {
    use curvebook_math::linalg::DenseMatrix;
    use std::collections::BTreeSet;

    let mut proj = vec![0.0; 16];
    let mut phi = vec![0.0; 16];
    let mut phi_a = vec![0.0; 16];
    let mut pmp = vec![0.0; 16];
    let phi_d = [0.1, 0.2, 0.3, 0.4];
    let phia_d = [0.15, 0.25, 0.35, 0.45];
    for i in 0..4 {
        proj[i * 4 + i] = if estimable || i != 1 { 1.0 } else { 0.0 };
        phi[i * 4 + i] = phi_d[i];
        phi_a[i * 4 + i] = phia_d[i];
        pmp[i * 4 + i] = 0.05;
    }
    let observed_cells = BTreeSet::from([vec![0, 0], vec![0, 1], vec![1, 0], vec![1, 1]]);
    super::RemlContrastModel {
        factor_levels: vec![2, 2],
        factor_basis: vec![vec![vec![-1.0], vec![1.0]], vec![vec![-1.0], vec![1.0]]],
        subsets: vec![vec![0], vec![1], vec![0, 1]],
        total_cols: 4,
        row_proj: DenseMatrix::from_row_major(4, 4, proj).unwrap(),
        col_map: vec![Some(0), Some(1), Some(2), Some(3)],
        beta: vec![4.0, 0.8, 1.2, 0.4],
        phi: DenseMatrix::from_row_major(4, 4, phi).unwrap(),
        phi_a: DenseMatrix::from_row_major(4, 4, phi_a).unwrap(),
        w_info_inv: DenseMatrix::from_row_major(1, 1, vec![8.0]).unwrap(),
        phi_m_phi: vec![DenseMatrix::from_row_major(4, 4, pmp).unwrap()],
        n_minus_p: 12.0,
        y_scale: 2.5,
        df_method,
        observed_cells,
    }
}

#[test]
fn ols_posthoc_level_mean_estimate_matches_unweighted_cell_average_and_checks_estimability() {
    let full = sample_ols_2x2_model([1.0, 1.0, 1.0, 1.0]);
    // Cell means: (0,0)=6, (0,1)=10, (1,0)=8, (1,1)=16.
    assert!((full.level_mean_estimate(0, 0).unwrap().unwrap() - 8.0).abs() < 1e-12);
    assert!((full.level_mean_estimate(0, 1).unwrap().unwrap() - 12.0).abs() < 1e-12);
    assert!((full.level_mean_estimate(1, 0).unwrap().unwrap() - 7.0).abs() < 1e-12);
    assert!((full.level_mean_estimate(1, 1).unwrap().unwrap() - 13.0).abs() < 1e-12);

    // Rank-deficient row_proj drops factor 0 -> factor 0 level mean is non-estimable (None).
    let deficient = sample_ols_2x2_model([1.0, 0.0, 1.0, 1.0]);
    assert_eq!(deficient.level_mean_estimate(0, 0).unwrap(), None);
    assert!((deficient.level_mean_estimate(1, 1).unwrap().unwrap() - 13.0).abs() < 1e-12);
}

#[test]
fn rm_balanced_posthoc_subject_marginals_and_predict_cell_match_exact_averages() {
    let model = sample_rm_balanced_2x3_model();
    // Factor 0, lvl 0: subject averages across 3 cols: (1+2+6)/3=3, (4+5+9)/3=6, (7+8+12)/3=9.
    let m_a0 = model.subject_marginal_values(0, 0);
    assert_eq!(m_a0, vec![3.0, 6.0, 9.0]);
    // Factor 0, lvl 1: (10+11+15)/3=12, (13+14+18)/3=15, (16+17+21)/3=18.
    let m_a1 = model.subject_marginal_values(0, 1);
    assert_eq!(m_a1, vec![12.0, 15.0, 18.0]);
    // Factor 1, lvl 2: subject averages across 2 rows: (6+15)/2=10.5, (9+18)/2=13.5, (12+21)/2=16.5.
    let m_b2 = model.subject_marginal_values(1, 2);
    assert_eq!(m_b2, vec![10.5, 13.5, 16.5]);

    assert_eq!(model.predict_cell(&[0, 2]), 9.0);
    assert_eq!(model.predict_cell(&[1, 0]), 13.0);
    assert_eq!(model.predict_cell(&[0]), 0.0);
}

#[test]
fn rm_three_way_posthoc_simple_pair_level_mean_and_predict_cell() {
    let model = sample_rm_three_way_2x2x2_model();
    // Cell means for A=1: (1,0,0)=4, (1,0,1)=8, (1,1,0)=12, (1,1,1)=18.
    assert!((model.predict_cell(&[1, 0, 0]) - 4.0).abs() < 1e-12);
    assert!((model.predict_cell(&[1, 1, 1]) - 18.0).abs() < 1e-12);
    assert_eq!(model.predict_cell(&[1, 1]), 0.0);
    assert_eq!(model.predict_cell(&[2, 0, 0]), 0.0);

    // Marginal level means: A=1 -> (4+8+12+18)/4 = 10.5; B=0 -> (2+4+4+8)/4 = 4.5.
    assert!((model.level_mean_estimate(0, 1).unwrap() - 10.5).abs() < 1e-12);
    assert!((model.level_mean_estimate(1, 0).unwrap() - 4.5).abs() < 1e-12);
    assert_eq!(model.level_mean_estimate(3, 0), None);
    assert_eq!(model.level_mean_estimate(0, 2), None);

    // Simple pair: at A=1, compare B=0 vs B=1 averaged over C.
    // diff = (4+8)/2 - (12+18)/2 = 6 - 15 = -9.
    // Pooled (unequal_var=false): lies purely in stratum u_mask=2 (MS=2.4, df=4.0), norm_sq=1, S=3 -> se = sqrt(2.4/3) = sqrt(0.8).
    let est_pooled = model.eval_simple_pair(0, 1, 1, 0, 1, false).unwrap().unwrap();
    assert!((est_pooled.diff - (-9.0)).abs() < 1e-12);
    assert!((est_pooled.se - 0.8_f64.sqrt()).abs() < 1e-12);
    assert!((est_pooled.df - 4.0).abs() < 1e-12);

    // Unequal-variance path: subject scores at A=1 are [-8, -7, -12], matching paired_diff_stats directly.
    let est_welch = model.eval_simple_pair(0, 1, 1, 0, 1, true).unwrap().unwrap();
    let (exp_d, exp_se, exp_df) = super::paired_diff_stats(&[-8.0, -7.0, -12.0]).unwrap();
    assert!((est_welch.diff - exp_d).abs() < 1e-12);
    assert!((est_welch.se - exp_se).abs() < 1e-12);
    assert!((est_welch.df - exp_df).abs() < 1e-12);

    // Invalid factor/level arguments return Ok(None).
    assert!(model.eval_simple_pair(0, 0, 0, 0, 1, false).unwrap().is_none());
    assert!(model.eval_simple_pair(3, 0, 1, 0, 1, false).unwrap().is_none());
    assert!(model.eval_simple_pair(0, 2, 1, 0, 1, false).unwrap().is_none());
}

#[test]
fn reml_contrast_model_eval_cell_pair_and_predict_cell_match_closed_form() {
    use curvebook_doc::MixedModelDfMethod;

    let satt = sample_reml_2x2_model(MixedModelDfMethod::Satterthwaite, true);
    let kr = sample_reml_2x2_model(MixedModelDfMethod::KenwardRoger, true);

    assert!((satt.predict_cell(&[0, 0]) - 6.0).abs() < 1e-12);
    assert!((satt.predict_cell(&[1, 1]) - 16.0).abs() < 1e-12);

    // Contrast (1,1) - (0,0): l = [0, 2, 2, 0], diff = 10.0.
    // Satterthwaite: v = 4*0.2 + 4*0.3 = 2.0 -> se = sqrt(2.0) * 2.5; df = 2*4.0 / (0.4*8.0*0.4) = 6.25.
    let est_s = satt.eval_cell_pair(&[1, 1], &[0, 0]).unwrap().unwrap();
    assert!((est_s.diff - 10.0).abs() < 1e-12);
    assert!((est_s.se - 2.0_f64.sqrt() * 2.5).abs() < 1e-12);
    assert!((est_s.df - 6.25).abs() < 1e-12);

    // Kenward-Roger uses phi_a: v_cov = 4*0.25 + 4*0.35 = 2.4 -> se = sqrt(2.4) * 2.5.
    let est_kr = kr.eval_cell_pair(&[1, 1], &[0, 0]).unwrap().unwrap();
    assert!((est_kr.diff - 10.0).abs() < 1e-12);
    assert!((est_kr.se - 2.4_f64.sqrt() * 2.5).abs() < 1e-12);
    assert!((est_kr.df - 6.25).abs() < 1e-12);

    // Non-estimable contrast returns Ok(None).
    let non_est = sample_reml_2x2_model(MixedModelDfMethod::Satterthwaite, false);
    assert!(non_est.eval_cell_pair(&[1, 1], &[0, 0]).unwrap().is_none());
}

#[test]
fn factorial_posthoc_context_level_mean_estimate_dispatches_all_variants() {
    use super::FactorialPostHocContext;
    use curvebook_doc::MixedModelDfMethod;

    let ctx_ols = FactorialPostHocContext::Ols(sample_ols_2x2_model([1.0; 4]));
    assert!((ctx_ols.level_mean_estimate(0, 1).unwrap().unwrap() - 12.0).abs() < 1e-12);

    let ctx_rm2 = FactorialPostHocContext::RmBalanced(sample_rm_balanced_2x3_model());
    assert!((ctx_rm2.level_mean_estimate(0, 0).unwrap().unwrap() - 6.0).abs() < 1e-12);
    assert!((ctx_rm2.level_mean_estimate(1, 2).unwrap().unwrap() - 13.5).abs() < 1e-12);

    let ctx_rm3 = FactorialPostHocContext::RmThreeWay(sample_rm_three_way_2x2x2_model());
    assert!((ctx_rm3.level_mean_estimate(0, 1).unwrap().unwrap() - 10.5).abs() < 1e-12);

    let ctx_reml = FactorialPostHocContext::Reml(sample_reml_2x2_model(MixedModelDfMethod::Satterthwaite, true));
    assert!((ctx_reml.level_mean_estimate(1, 0).unwrap().unwrap() - 7.0).abs() < 1e-12);
}

#[test]
fn resolve_dunnett_loadings_rejects_mismatched_small_scale_control_variances() {
    use super::ContrastEstimate;
    use super::families::resolve_dunnett_loadings;

    // Nanomolar scale control variances differing by 100x must NOT pass as equal.
    let mismatched = vec![
        (1, 0, ContrastEstimate { diff: 1e-6, se: 2e-6, df: 10.0, ctrl_var_pair: Some((1e-12, 1e-12)), cov_vectors: None }),
        (2, 0, ContrastEstimate { diff: 2e-6, se: 2e-6, df: 10.0, ctrl_var_pair: Some((1e-12, 1e-10)), cov_vectors: None }),
    ];
    assert!(resolve_dunnett_loadings(&mismatched).is_none());

    // Equal nanomolar control variances still resolve exact single-factor loadings.
    let matched = vec![
        (1, 0, ContrastEstimate { diff: 1e-6, se: 2e-6, df: 10.0, ctrl_var_pair: Some((1e-12, 1e-12)), cov_vectors: None }),
        (2, 0, ContrastEstimate { diff: 2e-6, se: 2e-6, df: 10.0, ctrl_var_pair: Some((3e-12, 1e-12)), cov_vectors: None }),
    ];
    let loadings = resolve_dunnett_loadings(&matched).expect("equal small-scale vc should resolve");
    assert!((loadings[0] - (0.5_f64).sqrt()).abs() < 1e-12);
    assert!((loadings[1] - (0.25_f64).sqrt()).abs() < 1e-12);
}

#[test]
fn paired_diff_stats_scales_cleanly_at_extreme_magnitudes() {
    let base = [1.0, 2.0, 4.0, 5.0];
    let (m0, se0, df0) = super::paired_diff_stats(&base).unwrap();
    for &scale in &[1e-160_f64, 1e160_f64] {
        let scaled: Vec<f64> = base.iter().map(|&x| x * scale).collect();
        let (m, se, df) = super::paired_diff_stats(&scaled).unwrap();
        assert_eq!(df, df0);
        assert!((m - m0 * scale).abs() <= 1e-12 * (m0 * scale).abs());
        assert!(se.is_finite() && se > 0.0, "scale={scale:e}: se={se}");
        assert!((se - se0 * scale).abs() <= 1e-12 * (se0 * scale).abs(), "scale={scale:e}: got {se}, expected {}", se0 * scale);
    }
}

#[test]
fn executed_one_way_multiplicity_method_matches_all_runtime_fallbacks() {
    use super::executed_one_way_multiplicity_method;
    use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod};

    let spec_for = |method: OneWayMethod, mult: MultiplicityMethod| OneWayAnovaSpec {
        method,
        multiplicity: MultiplicitySpec { method: mult, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::for_method(method)
    };

    // Kruskal-Wallis: unadjusted stays None, pairwise adjustments run as requested, TamhaneT2 -> Sidak, parametric range/Dunnett -> DunnRankSum.
    assert_eq!(
        executed_one_way_multiplicity_method(&spec_for(OneWayMethod::KruskalWallis, MultiplicityMethod::TukeyHsd)),
        MultiplicityMethod::DunnRankSum
    );
    assert_eq!(
        executed_one_way_multiplicity_method(&spec_for(OneWayMethod::KruskalWallis, MultiplicityMethod::TamhaneT2)),
        MultiplicityMethod::Sidak
    );
    assert_eq!(executed_one_way_multiplicity_method(&spec_for(OneWayMethod::KruskalWallis, MultiplicityMethod::FisherLsd)), MultiplicityMethod::None);
    assert_eq!(executed_one_way_multiplicity_method(&spec_for(OneWayMethod::KruskalWallis, MultiplicityMethod::None)), MultiplicityMethod::None);
    for keep in [
        MultiplicityMethod::Bonferroni,
        MultiplicityMethod::Sidak,
        MultiplicityMethod::HolmBonferroni,
        MultiplicityMethod::Hochberg,
        MultiplicityMethod::Hommel,
        MultiplicityMethod::HolmSidak,
        MultiplicityMethod::BenjaminiHochbergFdr,
        MultiplicityMethod::BenjaminiYekutieliFdr,
        MultiplicityMethod::TwoStageBkyFdr,
    ] {
        assert_eq!(executed_one_way_multiplicity_method(&spec_for(OneWayMethod::KruskalWallis, keep)), keep);
        assert_eq!(executed_one_way_multiplicity_method(&spec_for(OneWayMethod::Friedman, keep)), keep);
    }
    // Friedman: FisherLsd -> None, DunnRankSum/Dunnett -> DunnRankSum, unsupported parametric methods -> None.
    assert_eq!(executed_one_way_multiplicity_method(&spec_for(OneWayMethod::Friedman, MultiplicityMethod::FisherLsd)), MultiplicityMethod::None);
    assert_eq!(executed_one_way_multiplicity_method(&spec_for(OneWayMethod::Friedman, MultiplicityMethod::None)), MultiplicityMethod::None);
    assert_eq!(
        executed_one_way_multiplicity_method(&spec_for(OneWayMethod::Friedman, MultiplicityMethod::DunnRankSum)),
        MultiplicityMethod::DunnRankSum
    );
    assert_eq!(
        executed_one_way_multiplicity_method(&spec_for(OneWayMethod::Friedman, MultiplicityMethod::Dunnett { control_column: 0 })),
        MultiplicityMethod::DunnRankSum
    );
    assert_eq!(executed_one_way_multiplicity_method(&spec_for(OneWayMethod::Friedman, MultiplicityMethod::TukeyHsd)), MultiplicityMethod::None);
    // Welch/BF -> GamesHowell for pooled studentized-range methods.
    for w_m in [OneWayMethod::WelchAnova, OneWayMethod::BrownForsytheAndWelch] {
        for req in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::NewmanKeuls, MultiplicityMethod::Duncan] {
            assert_eq!(executed_one_way_multiplicity_method(&spec_for(w_m, req)), MultiplicityMethod::GamesHowell);
        }
        assert_eq!(executed_one_way_multiplicity_method(&spec_for(w_m, MultiplicityMethod::DunnettT3)), MultiplicityMethod::DunnettT3);
    }
    // TrimmedMeansAnova -> DunnettT3 for TukeyHsd, GamesHowell, Dunnett, NewmanKeuls, Duncan.
    for req in [
        MultiplicityMethod::TukeyHsd,
        MultiplicityMethod::GamesHowell,
        MultiplicityMethod::Dunnett { control_column: 0 },
        MultiplicityMethod::NewmanKeuls,
        MultiplicityMethod::Duncan,
    ] {
        assert_eq!(
            executed_one_way_multiplicity_method(&spec_for(OneWayMethod::TrimmedMeansAnova, req)),
            MultiplicityMethod::DunnettT3,
            "TrimmedMeansAnova + {req:?} must execute DunnettT3"
        );
    }
    for keep in [MultiplicityMethod::HolmBonferroni, MultiplicityMethod::Bonferroni, MultiplicityMethod::Scheffe, MultiplicityMethod::None] {
        assert_eq!(executed_one_way_multiplicity_method(&spec_for(OneWayMethod::TrimmedMeansAnova, keep)), keep);
    }
}

#[test]
fn reml_dunnett_factor_loadings_stay_exact_at_extreme_y_scales() {
    use super::families::factor_loadings_from_cov_vectors;
    use super::{RemlContrastModel, factorial_design_vector};
    use curvebook_doc::MixedModelDfMethod;
    use curvebook_math::linalg::DenseMatrix;
    use std::collections::BTreeSet;

    // 3-group model with unequal treatment precision and shared control variance -> exact rank-1 correlation structure.
    let basis = vec![vec![vec![0.0, 0.0], vec![1.0, 0.0], vec![0.0, 1.0]]];
    let subsets = vec![vec![0]];
    let observed: BTreeSet<Vec<usize>> = (0..3).map(|g| vec![g]).collect();
    let phi = DenseMatrix::from_row_major(3, 3, vec![0.5, -0.5, -0.5, -0.5, 0.9, 0.5, -0.5, 0.5, 1.1]).unwrap();
    let w_info_inv = DenseMatrix::from_row_major(1, 1, vec![1.0]).unwrap();
    let pmp = DenseMatrix::zeros(3, 3).unwrap();

    let eval_at_scale = |y_scale: f64| {
        let model = RemlContrastModel {
            factor_levels: vec![3],
            factor_basis: basis.clone(),
            subsets: subsets.clone(),
            total_cols: 3,
            row_proj: DenseMatrix::identity(3).unwrap(),
            col_map: vec![Some(0), Some(1), Some(2)],
            beta: vec![1.0, 0.5, -0.3],
            phi: phi.clone(),
            phi_a: phi.clone(),
            w_info_inv: w_info_inv.clone(),
            phi_m_phi: vec![pmp.clone()],
            n_minus_p: 24.0,
            y_scale,
            df_method: MixedModelDfMethod::KenwardRoger,
            observed_cells: observed.clone(),
        };
        let w0 = factorial_design_vector(3, &subsets, &basis, &[0]);
        let w1 = factorial_design_vector(3, &subsets, &basis, &[1]);
        let w2 = factorial_design_vector(3, &subsets, &basis, &[2]);
        let p1 = model.eval_weight_vecs(&w1, &w0).unwrap().unwrap();
        let p2 = model.eval_weight_vecs(&w2, &w0).unwrap().unwrap();
        factor_loadings_from_cov_vectors(&[(1, 0, p1), (2, 0, p2)]).expect("must not downgrade to SMM")
    };

    let base = eval_at_scale(1.0);
    for &scale in &[1e-180_f64, 1e180_f64] {
        let got = eval_at_scale(scale);
        assert_eq!(got.len(), base.len());
        for (a, b) in got.iter().zip(base.iter()) {
            assert!((a - b).abs() < 1e-12, "scale={scale:e}: got {got:?} vs base {base:?}");
        }
    }
}

#[test]
fn independent_contrast_sidak_ci_avoids_cancellation_at_small_alpha() {
    use super::NamedSliceContrast;
    use super::families::compare_independent_contrast_family;
    use curvebook_math::dist::student_t_two_sided_isf;
    use curvebook_stats_core::multiplicity::MultiplicityProcedure;

    let m = 100_usize;
    let ci_alpha = 1e-9_f64;
    let df = 30.0_f64;
    let entries: Vec<NamedSliceContrast<'_>> =
        (0..m).map(|idx| NamedSliceContrast { id_a: idx, id_b: m, label_a: "T", label_b: "C", diff: 2.0, se: 1.0, df }).collect();
    let expected_alpha = -((-ci_alpha).ln_1p() / (m as f64)).exp_m1();
    let expected_half = student_t_two_sided_isf(expected_alpha, df).unwrap();

    for proc in [MultiplicityProcedure::Sidak, MultiplicityProcedure::TamhaneT2] {
        let out = compare_independent_contrast_family(&entries, proc, 0.05, ci_alpha, true).unwrap();
        let (lo, hi) = out[0].ci.expect("Sidak/TamhaneT2 CI");
        let got_half = 0.5 * (hi - lo);
        let rel_err = (got_half - expected_half).abs() / expected_half;
        assert!(rel_err < 1e-12, "proc={proc:?}: got_half={got_half}, expected={expected_half}, rel_err={rel_err}");
    }
}

#[test]
fn welch_two_slice_stats_snaps_unequal_length_ulp_constant_groups() {
    let a = [0.3_f64; 3];
    let b = [0.1_f64 + 0.2_f64; 4];
    assert_ne!(a[0].to_bits(), b[0].to_bits());
    let (diff, se, _df) = super::welch_two_slice_stats(&a, &b).unwrap();
    assert_eq!(diff, 0.0, "unequal-length 1-ULP constant groups must snap diff to 0.0");
    assert_eq!(se, 0.0, "constant groups must have se == 0.0");
}
