use curvebook_doc::{CoxTieMethod, SurvivalObservation, SurvivalStatus};
use curvebook_math::ConfidenceLevel;

use super::cox::{glr_exact_cluster_dp, log_add_exp};
use super::km::{SurvivalWeight, weighted_log_rank_stats};
use super::{CoxSubject, compare_survival_curves, cox_ph_regression};

#[test]
fn weighted_log_rank_exact_hypergeometric_covariance() {
    let obs_a = [
        SurvivalObservation { row: 0, time: 5.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 1, time: 10.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 2, time: 10.0, status: SurvivalStatus::Censored },
    ];
    let obs_b = [
        SurvivalObservation { row: 0, time: 5.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 1, time: 5.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 2, time: 10.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 3, time: 10.0, status: SurvivalStatus::Censored },
    ];

    let (u, cov, _, _) = weighted_log_rank_stats(&[&obs_a, &obs_b], SurvivalWeight::LogRank).unwrap();
    assert!((u[0] - (1.0 / 7.0)).abs() < 1e-12);
    assert!((cov[0] - (20.0 / 49.0)).abs() < 1e-12);
    assert!((cov[0] + cov[1]).abs() < 1e-12);
    assert!((cov[1] - cov[2]).abs() < 1e-12);

    let lr = compare_survival_curves(&[&obs_a, &obs_b], false).unwrap();
    assert!((lr.chi_square - 0.05).abs() < 1e-12);
    let gbw = compare_survival_curves(&[&obs_a, &obs_b], true).unwrap();
    assert!((gbw.chi_square - 0.05).abs() < 1e-12);

    let obs_c = [
        SurvivalObservation { row: 0, time: 4.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 1, time: 8.0, status: SurvivalStatus::Event },
    ];
    let (_, cov3, _, _) = weighted_log_rank_stats(&[&obs_a, &obs_b, &obs_c], SurvivalWeight::LogRank).unwrap();
    for r in 0..3 {
        let row_sum: f64 = (0..3).map(|c| cov3[r * 3 + c]).sum();
        assert!(row_sum.abs() < 1e-12, "row {r} covariance sum {row_sum} != 0");
        for c in 0..3 {
            assert!((cov3[r * 3 + c] - cov3[c * 3 + r]).abs() < 1e-12);
        }
    }
}

#[test]
fn glr_exact_dp_matches_bruteforce_enumeration_and_complement_symmetry() {
    // Check d = 3 (d <= m/2) and d = 6 (d > m/2 complement branch) on m = 8 risk set
    // with extreme linear-predictor differences spanning [-900, +900].
    let raw_lp = [900.0, 2.5, -1.2, 0.4, -50.0, -900.0, 1.1, 0.0];
    let x_rows =
        [vec![1.5, -0.4], vec![-0.7, 1.2], vec![0.3, 0.8], vec![2.1, -1.5], vec![-1.1, 0.5], vec![0.8, 2.0], vec![-0.2, -0.9], vec![0.9, 0.1]];
    for d in [2_usize, 3, 5, 6, 8] {
        let ordered: Vec<super::OrderedCoxSubject> =
            (0..8).map(|i| super::OrderedCoxSubject { time: 1.0, event: i < d, x: x_rows[i].clone(), orig_idx: i }).collect();
        let (dp_ll, dp_mu, dp_c) = glr_exact_cluster_dp(&ordered, &raw_lp, 0, d, 2, true);

        let mut subset_logs = Vec::new();
        let mut subset_xs = Vec::new();
        let mut log_denom = f64::NEG_INFINITY;
        for mask in 0_u32..256 {
            if mask.count_ones() as usize != d {
                continue;
            }
            let mut lp_s = 0.0_f64;
            let mut sx = [0.0_f64; 2];
            for i in 0..8 {
                if (mask >> i) & 1 == 1 {
                    lp_s += raw_lp[i];
                    sx[0] += x_rows[i][0];
                    sx[1] += x_rows[i][1];
                }
            }
            log_denom = log_add_exp(log_denom, lp_s);
            subset_logs.push(lp_s);
            subset_xs.push(sx);
        }
        let evt_lp: f64 = raw_lp[..d].iter().sum();
        let bf_ll = evt_lp - log_denom;
        let mut bf_mu = [0.0_f64; 2];
        for (&ls, sx) in subset_logs.iter().zip(&subset_xs) {
            let pr = (ls - log_denom).exp();
            bf_mu[0] += pr * sx[0];
            bf_mu[1] += pr * sx[1];
        }
        let mut bf_c = [[0.0_f64; 2]; 2];
        for (&ls, sx) in subset_logs.iter().zip(&subset_xs) {
            let pr = (ls - log_denom).exp();
            let d0 = sx[0] - bf_mu[0];
            let d1 = sx[1] - bf_mu[1];
            bf_c[0][0] += pr * d0 * d0;
            bf_c[0][1] += pr * d0 * d1;
            bf_c[1][1] += pr * d1 * d1;
        }
        assert!((dp_ll - bf_ll).abs() < 1e-11, "d={d} ll dp={dp_ll} bf={bf_ll}");
        assert!((dp_mu[0] - bf_mu[0]).abs() < 1e-11, "d={d} mu0");
        assert!((dp_mu[1] - bf_mu[1]).abs() < 1e-11, "d={d} mu1");
        assert!((dp_c[0] - bf_c[0][0]).abs() < 1e-11, "d={d} c00");
        assert!((dp_c[1] - bf_c[0][1]).abs() < 1e-11, "d={d} c01");
        assert!((dp_c[3] - bf_c[1][1]).abs() < 1e-11, "d={d} c11");
    }
}

#[test]
fn cox_ph_separates_genuine_partial_and_combo_separation_from_large_span_convergence() {
    // 1. Two-covariate partial separation: x1 separates early vs late events, x2 varies freely.
    let partial_sep = vec![
        CoxSubject { time: 1.0, event: true, x: vec![1.0, 0.0] },
        CoxSubject { time: 2.0, event: true, x: vec![1.0, -10.0] },
        CoxSubject { time: 3.0, event: true, x: vec![0.0, 1.0] },
        CoxSubject { time: 4.0, event: false, x: vec![0.0, 5.0] },
        CoxSubject { time: 5.0, event: false, x: vec![0.0, 2.0] },
    ];
    let res_part = cox_ph_regression(&partial_sep, &["x1".into(), "x2".into()], CoxTieMethod::Efron, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(!res_part.converged, "partial covariate separation must report converged=false");
    assert!(res_part.covariates[0].se.is_nan());

    // 2. Linear-combination separation along v = (1, 1).
    let combo_sep = vec![
        CoxSubject { time: 1.0, event: true, x: vec![1.0, 0.0] },
        CoxSubject { time: 2.0, event: true, x: vec![0.0, 1.0] },
        CoxSubject { time: 3.0, event: true, x: vec![1.0, -1.0] },
        CoxSubject { time: 4.0, event: false, x: vec![0.0, 0.0] },
        CoxSubject { time: 5.0, event: false, x: vec![-1.0, 1.0] },
        CoxSubject { time: 6.0, event: false, x: vec![-1.0, -1.0] },
    ];
    let res_combo = cox_ph_regression(&combo_sep, &["x1".into(), "x2".into()], CoxTieMethod::Exact, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(!res_combo.converged, "linear-combination separation must report converged=false");
    assert!(res_combo.covariates[0].se.is_nan() && res_combo.covariates[1].se.is_nan());
}

#[test]
fn harrell_c_index_bit_matches_quadratic_reference_including_near_ties() {
    let cases: &[(&[f64], &[bool], &[f64])] = &[
        // Heavy ties in time and LP, including event/censored ties at the same time.
        (&[1.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0], &[true, true, false, true, false, true, false], &[0.0, 0.0, 1.0, -1.0, 0.0, 2.0, -1.0]),
        // Near-ties straddling the 1e-12 relative tie tolerance (both negative and positive LPs).
        (&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[true, true, true, false, true, false], &[-10.0, -10.0 - 5e-12, -10.0 + 2e-11, 0.0, 5e-13, -0.0]),
        // All tied event times -> zero comparable pairs.
        (&[5.0, 5.0, 5.0], &[true, true, true], &[1.0, 2.0, 3.0]),
        // All censored -> zero comparable pairs.
        (&[1.0, 2.0, 3.0], &[false, false, false], &[1.0, 2.0, 3.0]),
    ];

    for &(times, events, lps) in cases {
        let ordered: Vec<super::OrderedCoxSubject> =
            (0..times.len()).map(|i| super::OrderedCoxSubject { time: times[i], event: events[i], x: vec![lps[i]], orig_idx: i }).collect();
        let (fast_c, fast_pairs) = super::cox::harrell_c_index(&ordered, &[1.0]);

        let mut ref_conc = 0.0_f64;
        let mut ref_pairs = 0_usize;
        for i in 0..times.len() {
            if !events[i] {
                continue;
            }
            for j in 0..times.len() {
                if j == i {
                    continue;
                }
                if times[j] > times[i] || (times[j] == times[i] && !events[j]) {
                    ref_pairs += 1;
                    let tol = 1e-12 * lps[i].abs().max(lps[j].abs()).max(1.0);
                    if (lps[i] - lps[j]).abs() <= tol {
                        ref_conc += 0.5;
                    } else if lps[i] > lps[j] {
                        ref_conc += 1.0;
                    }
                }
            }
        }
        let ref_c = if ref_pairs > 0 { Some(ref_conc / (ref_pairs as f64)) } else { None };
        assert_eq!(fast_pairs, ref_pairs);
        match (fast_c, ref_c) {
            (Some(a), Some(b)) => assert!((a - b).abs() <= 1e-14, "fast={a} vs ref={b}"),
            (None, None) => {}
            _ => panic!("presence mismatch: fast={fast_c:?} vs ref={ref_c:?}"),
        }
    }
}
