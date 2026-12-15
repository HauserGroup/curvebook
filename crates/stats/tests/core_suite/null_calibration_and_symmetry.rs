//! Statistical null-calibration, directional symmetry, TOST boundary, and rank-test directional
//! oracle suite for `curvebook-stats` (`R28.15`, guarding `CB-006`, `CB-010`, `CB-057`, `CB-064`).

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
use curvebook_math::ConfidenceLevel;
use curvebook_stats::column::{one_sample_t_test_with_alternative, one_sample_wilcoxon_with_alternative};
use curvebook_stats::lognormal::{lognormal_welch_t_test_with_alternative, one_sample_ratio_t_test_with_alternative};
use curvebook_stats::two_group::{
    BrunnerMunzelPMethod, MannWhitneyPMethod, TostDecision, brunner_munzel_with_alternative, lognormal_unpaired_t_test_with_alternative,
    mann_whitney_u_with_alternative, one_sample_t_test_from_summary, paired_sign_test_with_alternative, paired_t_test_with_alternative,
    ratio_paired_t_test_with_alternative, tost_from_one_sample_result, tost_from_unpaired_result, tost_one_sample, tost_paired,
    tost_unpaired_student, tost_welch, unpaired_t_test_from_summary, unpaired_t_test_with_alternative, welch_t_test_from_summary,
    welch_t_test_with_alternative, wilcoxon_matched_pairs_with_alternative,
};
use curvebook_testkit::{
    DirectionalPolarity, NoncentralTBoundarySpec, assert_exact_paired_swap_null_calibrated, assert_exact_sign_flip_null_calibrated,
    assert_exact_two_group_null_calibrated, assert_monte_carlo_null_calibrated_within, assert_monte_carlo_null_rate_le,
    assert_noncentral_t_equivalence_boundary_fpr, assert_one_sample_additive_reflection_symmetry,
    assert_one_sample_multiplicative_reflection_symmetry, assert_two_group_directional_polarity, assert_two_group_directional_swap_symmetry,
};

fn conf(percent: f64) -> ConfidenceLevel {
    ConfidenceLevel::new(percent).unwrap()
}

const ALL_ALTS: [AlternativeHypothesis; 3] = [AlternativeHypothesis::TwoSided, AlternativeHypothesis::Greater, AlternativeHypothesis::Less];

#[test]
fn exact_two_group_permutation_null_calibration_untied_and_tied() {
    let untied_bal = [1.2, 2.5, 3.8, 5.1, 6.4, 7.9, 9.3, 11.0];
    let untied_unbal = [0.5, 1.8, 2.9, 4.1, 5.6, 7.2, 8.8, 10.4, 12.1];
    let tied_bal = [1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 4.0, 4.0];
    let tied_unbal = [1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 5.0];

    let datasets: [(&str, &[f64], usize); 4] =
        [("untied_4v4", &untied_bal, 4), ("untied_4v5", &untied_unbal, 4), ("tied_4v4", &tied_bal, 4), ("tied_4v5", &tied_unbal, 4)];

    let bm_exact = BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 500, seed: 2815 };

    for &(ds_name, pooled, n_a) in &datasets {
        for &alpha in &[0.05, 0.10] {
            for &alt in &ALL_ALTS {
                // Exact Mann-Whitney U permutation DP (untied and tied).
                assert_exact_two_group_null_calibrated(
                    pooled,
                    n_a,
                    alpha,
                    |a, b| {
                        let res = mann_whitney_u_with_alternative(a, b, alt, conf(95.0), MannWhitneyPMethod::Auto).unwrap();
                        assert!(res.exact_p_used, "{ds_name} {alt:?}: expected exact Mann-Whitney DP");
                        res.p_value
                    },
                    &format!("MW exact {ds_name} {alt:?} alpha={alpha}"),
                );

                // Exact Brunner-Munzel studentized permutation (untied and tied; C(9,4)=126 <= 500).
                assert_exact_two_group_null_calibrated(
                    pooled,
                    n_a,
                    alpha,
                    |a, b| {
                        let res = brunner_munzel_with_alternative(a, b, alt, conf(95.0), bm_exact).unwrap();
                        assert!(res.exact_permutation_used, "{ds_name} {alt:?}: expected exact BM permutation");
                        res.p_value
                    },
                    &format!("BM exact perm {ds_name} {alt:?} alpha={alpha}"),
                );
            }
        }
    }
}

#[test]
fn exact_sign_flip_and_paired_swap_null_calibration() {
    let untied_mags = [0.7, 1.4, 2.3, 3.5, 4.8, 6.2, 8.1];
    let untied_pairs = [(10.0, 10.7), (12.0, 13.4), (9.5, 11.8), (15.0, 18.5), (11.0, 15.8), (14.0, 20.2), (8.0, 16.1)];
    // Pairs with zero differences (ties) for exact binomial sign test.
    let tied_zero_pairs = [(5.0, 5.0), (6.0, 7.5), (8.0, 8.0), (9.0, 11.0), (4.0, 6.5), (7.0, 10.0), (3.0, 6.2), (10.0, 14.1)];

    for &alpha in &[0.05, 0.10] {
        for &alt in &ALL_ALTS {
            // Exact one-sample Wilcoxon signed-rank (untied, n=7 -> 2^7 = 128).
            assert_exact_sign_flip_null_calibrated(
                &untied_mags,
                alpha,
                |signed| {
                    let shifted: Vec<f64> = signed.iter().map(|&d| 10.0 + d).collect();
                    let res = one_sample_wilcoxon_with_alternative(&shifted, 10.0, alt, conf(95.0)).unwrap();
                    assert!(res.exact_p_used, "one-sample Wilcoxon {alt:?}: expected exact DP");
                    res.p_value
                },
                &format!("One-sample Wilcoxon exact {alt:?} alpha={alpha}"),
            );

            // Exact Wilcoxon matched-pairs (untied, both Pratt=false and Pratt=true use exact when n_zeros==0).
            for &use_pratt in &[false, true] {
                assert_exact_paired_swap_null_calibrated(
                    &untied_pairs,
                    alpha,
                    |a, b| {
                        let res = wilcoxon_matched_pairs_with_alternative(a, b, alt, conf(95.0), use_pratt).unwrap();
                        assert!(res.exact_p_used, "Wilcoxon matched-pairs pratt={use_pratt} {alt:?}: expected exact DP");
                        res.p_value
                    },
                    &format!("Wilcoxon matched-pairs exact pratt={use_pratt} {alt:?} alpha={alpha}"),
                );
            }

            // Exact paired sign test (both untied and with zero-difference ties).
            for (tag, pairs) in [("untied", &untied_pairs[..]), ("with_zeros", &tied_zero_pairs[..])] {
                assert_exact_paired_swap_null_calibrated(
                    pairs,
                    alpha,
                    |a, b| paired_sign_test_with_alternative(a, b, alt, conf(95.0)).unwrap().p_value,
                    &format!("Paired sign exact {tag} {alt:?} alpha={alpha}"),
                );
            }
        }
    }
}

#[test]
fn monte_carlo_null_calibration_parametric_and_asymptotic_paths() {
    let alpha = 0.05;
    let trials = 400;
    let z_margin = 3.75;

    // 1. Exact continuous parametric null calibration (empirical rate within z_margin binomial SEs of alpha).
    for &alt in &ALL_ALTS {
        assert_monte_carlo_null_calibrated_within(
            trials,
            0x2815_1001 ^ (alt as u64),
            alpha,
            z_margin,
            |rng| {
                let a: Vec<f64> = (0..12).map(|_| rng.standard_normal()).collect();
                let b: Vec<f64> = (0..12).map(|_| rng.standard_normal()).collect();
                unpaired_t_test_with_alternative(&a, &b, alt, conf(95.0)).unwrap().p_value
            },
            &format!("MC unpaired Student t {alt:?}"),
        );

        assert_monte_carlo_null_calibrated_within(
            trials,
            0x2815_1011 ^ (alt as u64),
            alpha,
            z_margin,
            |rng| {
                let a: Vec<f64> = (0..14).map(|_| rng.standard_normal()).collect();
                let b: Vec<f64> = (0..18).map(|_| 1.5 * rng.standard_normal()).collect();
                welch_t_test_with_alternative(&a, &b, alt, conf(95.0)).unwrap().p_value
            },
            &format!("MC Welch t {alt:?}"),
        );

        assert_monte_carlo_null_calibrated_within(
            trials,
            0x2815_1021 ^ (alt as u64),
            alpha,
            z_margin,
            |rng| {
                let a: Vec<f64> = (0..14).map(|_| (0.5 * rng.standard_normal()).exp()).collect();
                let b: Vec<f64> = (0..16).map(|_| (0.8 * rng.standard_normal()).exp()).collect();
                lognormal_welch_t_test_with_alternative(&a, &b, alt, conf(95.0)).unwrap().p_value
            },
            &format!("MC LognormalWelchT {alt:?}"),
        );

        assert_monte_carlo_null_calibrated_within(
            trials,
            0x2815_1031 ^ (alt as u64),
            alpha,
            z_margin,
            |rng| {
                let a: Vec<f64> = (0..12).map(|_| rng.standard_normal()).collect();
                let b: Vec<f64> = (0..12).map(|_| rng.standard_normal()).collect();
                paired_t_test_with_alternative(&a, &b, alt, conf(95.0)).unwrap().p_value
            },
            &format!("MC paired t {alt:?}"),
        );

        assert_monte_carlo_null_calibrated_within(
            trials,
            0x2815_1041 ^ (alt as u64),
            alpha,
            z_margin,
            |rng| {
                let a: Vec<f64> = (0..12).map(|_| (0.4 * rng.standard_normal()).exp()).collect();
                let b: Vec<f64> = (0..12).map(|_| (0.4 * rng.standard_normal()).exp()).collect();
                ratio_paired_t_test_with_alternative(&a, &b, alt, conf(95.0)).unwrap().p_value
            },
            &format!("MC ratio paired t {alt:?}"),
        );

        assert_monte_carlo_null_calibrated_within(
            trials,
            0x2815_1051 ^ (alt as u64),
            alpha,
            z_margin,
            |rng| {
                let x: Vec<f64> = (0..14).map(|_| 3.0 + rng.standard_normal()).collect();
                one_sample_t_test_with_alternative(&x, 3.0, alt, conf(95.0)).unwrap().p_value
            },
            &format!("MC one-sample t {alt:?}"),
        );

        assert_monte_carlo_null_calibrated_within(
            trials,
            0x2815_1061 ^ (alt as u64),
            alpha,
            z_margin,
            |rng| {
                let mu0 = 2.5_f64;
                let x: Vec<f64> = (0..14).map(|_| mu0 * (0.5 * rng.standard_normal()).exp()).collect();
                one_sample_ratio_t_test_with_alternative(&x, mu0, alt, conf(95.0)).unwrap().p_value
            },
            &format!("MC OneSampleRatioT {alt:?}"),
        );
    }

    // 2. Asymptotic nonparametric approximations on larger n (n=24/group, n=28 paired/one-sample),
    // separated from exact `<= alpha` guarantees with a documented Monte Carlo upper bound
    // `alpha + 4 * SE + 0.015` (normal approximation slack + binomial sampling variance).
    let asym_trials = 300;
    let asym_max_rate = alpha + 4.0 * (alpha * (1.0 - alpha) / (asym_trials as f64)).sqrt() + 0.015;

    for &alt in &ALL_ALTS {
        // Mann-Whitney asymptotic (tied discrete null).
        assert_monte_carlo_null_rate_le(
            asym_trials,
            0x2815_2001 ^ (alt as u64),
            alpha,
            asym_max_rate,
            |rng| {
                let a: Vec<f64> = (0..24).map(|_| (rng.standard_normal() * 2.0).round()).collect();
                let b: Vec<f64> = (0..24).map(|_| (rng.standard_normal() * 2.0).round()).collect();
                let res = mann_whitney_u_with_alternative(&a, &b, alt, conf(95.0), MannWhitneyPMethod::Asymptotic).unwrap();
                assert!(!res.exact_p_used);
                res.p_value
            },
            &format!("MC MW asymptotic tied {alt:?}"),
        );

        // Brunner-Munzel asymptotic t (untied and tied).
        assert_monte_carlo_null_rate_le(
            asym_trials,
            0x2815_2011 ^ (alt as u64),
            alpha,
            asym_max_rate,
            |rng| {
                let a: Vec<f64> = (0..24).map(|_| (rng.standard_normal() * 2.5).round()).collect();
                let b: Vec<f64> = (0..24).map(|_| (rng.standard_normal() * 2.5).round()).collect();
                brunner_munzel_with_alternative(&a, &b, alt, conf(95.0), BrunnerMunzelPMethod::AsymptoticT).unwrap().p_value
            },
            &format!("MC BM asymptotic tied {alt:?}"),
        );

        // Wilcoxon matched-pairs asymptotic (n=28 > 25, with ties).
        assert_monte_carlo_null_rate_le(
            asym_trials,
            0x2815_2021 ^ (alt as u64),
            alpha,
            asym_max_rate,
            |rng| {
                let a: Vec<f64> = (0..28).map(|_| (rng.standard_normal() * 3.0).round()).collect();
                let b: Vec<f64> = (0..28).map(|_| (rng.standard_normal() * 3.0).round()).collect();
                let res = wilcoxon_matched_pairs_with_alternative(&a, &b, alt, conf(95.0), true).unwrap();
                assert!(!res.exact_p_used);
                res.p_value
            },
            &format!("MC Wilcoxon matched-pairs asymptotic {alt:?}"),
        );

        // One-sample Wilcoxon asymptotic (n=28 > 25, with ties).
        assert_monte_carlo_null_rate_le(
            asym_trials,
            0x2815_2031 ^ (alt as u64),
            alpha,
            asym_max_rate,
            |rng| {
                let x: Vec<f64> = (0..28).map(|_| (rng.standard_normal() * 3.0).round()).collect();
                let res = one_sample_wilcoxon_with_alternative(&x, 0.0, alt, conf(95.0)).unwrap();
                assert!(!res.exact_p_used);
                res.p_value
            },
            &format!("MC one-sample Wilcoxon asymptotic {alt:?}"),
        );
    }
}

#[test]
fn two_group_directional_swap_symmetry_and_polarity_cb064() {
    // Strictly positive, clearly separated groups (a_high > b_low) with ties included in a second pair.
    let a_high = [14.2, 15.8, 16.1, 17.5, 18.0, 19.3, 20.1];
    let b_low = [4.1, 5.2, 6.0, 6.8, 7.4, 8.1, 8.9];

    let a_tied = [10.0, 10.0, 12.0, 14.0, 14.0, 16.0];
    let b_tied = [3.0, 4.0, 4.0, 5.0, 6.0, 6.0];

    let bm_exact = BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1000, seed: 2815 };

    for (tag, a, b) in [("untied", &a_high[..], &b_low[..]), ("tied", &a_tied[..], &b_tied[..])] {
        // Parametric two-group tests (FirstGreater).
        assert_two_group_directional_swap_symmetry(
            a,
            b,
            1e-12,
            1e-12,
            |x, y, alt| unpaired_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Student t {tag}"),
        );
        assert_two_group_directional_polarity(
            a,
            b,
            DirectionalPolarity::FirstGreater,
            0.05,
            |x, y, alt| unpaired_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Student t {tag}"),
        );

        assert_two_group_directional_swap_symmetry(
            a,
            b,
            1e-12,
            1e-12,
            |x, y, alt| welch_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Welch t {tag}"),
        );
        assert_two_group_directional_polarity(
            a,
            b,
            DirectionalPolarity::FirstGreater,
            0.05,
            |x, y, alt| welch_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Welch t {tag}"),
        );

        assert_two_group_directional_swap_symmetry(
            a,
            b,
            1e-12,
            1e-12,
            |x, y, alt| lognormal_unpaired_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Lognormal unpaired t {tag}"),
        );
        assert_two_group_directional_polarity(
            a,
            b,
            DirectionalPolarity::FirstGreater,
            0.05,
            |x, y, alt| lognormal_unpaired_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Lognormal unpaired t {tag}"),
        );

        assert_two_group_directional_swap_symmetry(
            a,
            b,
            1e-12,
            1e-12,
            |x, y, alt| lognormal_welch_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("LognormalWelchT {tag}"),
        );
        assert_two_group_directional_polarity(
            a,
            b,
            DirectionalPolarity::FirstGreater,
            0.05,
            |x, y, alt| lognormal_welch_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("LognormalWelchT {tag}"),
        );

        assert_two_group_directional_swap_symmetry(
            a,
            b,
            1e-12,
            1e-12,
            |x, y, alt| paired_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Paired t {tag}"),
        );
        assert_two_group_directional_polarity(
            a,
            b,
            DirectionalPolarity::FirstGreater,
            0.05,
            |x, y, alt| paired_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Paired t {tag}"),
        );

        assert_two_group_directional_swap_symmetry(
            a,
            b,
            1e-12,
            1e-12,
            |x, y, alt| ratio_paired_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Ratio paired t {tag}"),
        );
        assert_two_group_directional_polarity(
            a,
            b,
            DirectionalPolarity::FirstGreater,
            0.05,
            |x, y, alt| ratio_paired_t_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Ratio paired t {tag}"),
        );

        // Nonparametric rank/sign tests (CB-064).
        for &(m_tag, method) in &[("Auto", MannWhitneyPMethod::Auto), ("Asymptotic", MannWhitneyPMethod::Asymptotic)] {
            assert_two_group_directional_swap_symmetry(
                a,
                b,
                1e-12,
                1e-12,
                |x, y, alt| mann_whitney_u_with_alternative(x, y, alt, conf(95.0), method).unwrap().p_value,
                &format!("Mann-Whitney {m_tag} {tag}"),
            );
            assert_two_group_directional_polarity(
                a,
                b,
                DirectionalPolarity::FirstGreater,
                0.05,
                |x, y, alt| mann_whitney_u_with_alternative(x, y, alt, conf(95.0), method).unwrap().p_value,
                &format!("Mann-Whitney {m_tag} {tag}"),
            );
        }

        for &use_pratt in &[false, true] {
            assert_two_group_directional_swap_symmetry(
                a,
                b,
                1e-12,
                1e-12,
                |x, y, alt| wilcoxon_matched_pairs_with_alternative(x, y, alt, conf(95.0), use_pratt).unwrap().p_value,
                &format!("Wilcoxon matched-pairs pratt={use_pratt} {tag}"),
            );
            assert_two_group_directional_polarity(
                a,
                b,
                DirectionalPolarity::FirstGreater,
                0.05,
                |x, y, alt| wilcoxon_matched_pairs_with_alternative(x, y, alt, conf(95.0), use_pratt).unwrap().p_value,
                &format!("Wilcoxon matched-pairs pratt={use_pratt} {tag}"),
            );
        }

        assert_two_group_directional_swap_symmetry(
            a,
            b,
            1e-12,
            1e-12,
            |x, y, alt| paired_sign_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Paired sign {tag}"),
        );
        assert_two_group_directional_polarity(
            a,
            b,
            DirectionalPolarity::FirstGreater,
            0.05,
            |x, y, alt| paired_sign_test_with_alternative(x, y, alt, conf(95.0)).unwrap().p_value,
            &format!("Paired sign {tag}"),
        );

        // Brunner-Munzel: p = P(A < B) + 0.5*P(A = B), so SecondGreater polarity!
        // Use overlapping groups for asymptotic BM so variance is strictly positive, and separated
        // groups for exact permutation BM.
        let a_ov = [12.0, 14.0, 15.0, 16.0, 18.0, 19.0];
        let b_ov = [5.0, 6.0, 7.0, 8.0, 9.0, 13.0];
        assert_two_group_directional_swap_symmetry(
            &a_ov,
            &b_ov,
            1e-12,
            1e-12,
            |x, y, alt| brunner_munzel_with_alternative(x, y, alt, conf(95.0), BrunnerMunzelPMethod::AsymptoticT).unwrap().p_value,
            &format!("Brunner-Munzel AsymptoticT {tag}"),
        );
        assert_two_group_directional_polarity(
            &a_ov,
            &b_ov,
            DirectionalPolarity::SecondGreater,
            0.05,
            |x, y, alt| brunner_munzel_with_alternative(x, y, alt, conf(95.0), BrunnerMunzelPMethod::AsymptoticT).unwrap().p_value,
            &format!("Brunner-Munzel AsymptoticT {tag}"),
        );

        assert_two_group_directional_swap_symmetry(
            a,
            b,
            1e-12,
            1e-12,
            |x, y, alt| brunner_munzel_with_alternative(x, y, alt, conf(95.0), bm_exact).unwrap().p_value,
            &format!("Brunner-Munzel StudentizedPermutation {tag}"),
        );
        assert_two_group_directional_polarity(
            a,
            b,
            DirectionalPolarity::SecondGreater,
            0.05,
            |x, y, alt| brunner_munzel_with_alternative(x, y, alt, conf(95.0), bm_exact).unwrap().p_value,
            &format!("Brunner-Munzel StudentizedPermutation {tag}"),
        );
    }
}

#[test]
fn one_sample_additive_and_multiplicative_reflection_symmetry() {
    // Additive reflection: x' = 2 * mu0 - x.
    let xs_untied = [11.2, 12.6, 10.9, 13.4, 11.8, 12.1, 14.0, 11.5];
    let xs_tied = [10.0, 11.0, 11.0, 12.5, 12.5, 14.0, 15.0, 15.0];

    for &mu0 in &[0.0, 10.0, -4.5] {
        assert_one_sample_additive_reflection_symmetry(
            &xs_untied,
            mu0,
            1e-12,
            1e-12,
            |vals, m, alt| one_sample_t_test_with_alternative(vals, m, alt, conf(95.0)).unwrap().p_value,
            &format!("One-sample t mu0={mu0}"),
        );
        assert_one_sample_additive_reflection_symmetry(
            &xs_untied,
            mu0,
            1e-12,
            1e-12,
            |vals, m, alt| one_sample_wilcoxon_with_alternative(vals, m, alt, conf(95.0)).unwrap().p_value,
            &format!("One-sample Wilcoxon exact mu0={mu0}"),
        );
        assert_one_sample_additive_reflection_symmetry(
            &xs_tied,
            mu0,
            1e-12,
            1e-12,
            |vals, m, alt| one_sample_wilcoxon_with_alternative(vals, m, alt, conf(95.0)).unwrap().p_value,
            &format!("One-sample Wilcoxon tied mu0={mu0}"),
        );
    }

    // Multiplicative reflection: x' = mu0^2 / x (strictly positive data and mu0 > 0).
    let xs_pos = [1.8, 2.9, 3.4, 4.7, 5.2, 6.1, 7.8];
    for &mu0 in &[1.0, 2.5, 10.0] {
        assert_one_sample_multiplicative_reflection_symmetry(
            &xs_pos,
            mu0,
            1e-12,
            1e-12,
            |vals, m, alt| one_sample_ratio_t_test_with_alternative(vals, m, alt, conf(95.0)).unwrap().p_value,
            &format!("OneSampleRatioT mu0={mu0}"),
        );
    }
}

#[test]
fn tost_null_boundary_rejection_control_cb010() {
    let alpha = 0.05;
    let c95 = conf(95.0);

    // 1. Exact noncentral-t boundary FPR for standardized TOST (CB-010) across all four kernels.
    let eq_std = EquivalenceSpec::new(-0.6, 0.6, EquivalenceBoundsUnit::Standardized);

    // Pooled Student TOST (n_a = n_b = 25, df = 48, ncp_scale = sqrt(12.5) -> non-empty region).
    let na = 25_usize;
    let nb = 25_usize;
    let ncp_student = ((na * nb) as f64 / ((na + nb) as f64)).sqrt();
    assert_noncentral_t_equivalence_boundary_fpr(
        NoncentralTBoundarySpec {
            df: (na + nb - 2) as f64,
            ncp_scale: ncp_student,
            lower_bound: eq_std.lower,
            upper_bound: eq_std.upper,
            alpha,
            expect_nonempty: true,
        },
        |t| {
            let se = (1.0 / (na as f64) + 1.0 / (nb as f64)).sqrt();
            let diff = t * se;
            let base = unpaired_t_test_from_summary((diff, 1.0, na as f64), (0.0, 1.0, nb as f64), true, c95).unwrap();
            let res = tost_from_unpaired_result(&base, false, eq_std.clone(), c95).unwrap();
            (res.p_lower, res.p_upper, res.decision == TostDecision::Equivalent)
        },
        "Student standardized TOST boundary FPR",
    );

    // Welch TOST (equal variance pivot check, n_a = 20, n_b = 30 -> non-empty region).
    let na_w = 20_usize;
    let nb_w = 30_usize;
    let se_w = (1.0 / (na_w as f64) + 1.0 / (nb_w as f64)).sqrt();
    let base_w_ref = welch_t_test_from_summary((0.0, 1.0, na_w as f64), (0.0, 1.0, nb_w as f64), true, c95).unwrap();
    assert_noncentral_t_equivalence_boundary_fpr(
        NoncentralTBoundarySpec {
            df: base_w_ref.df,
            ncp_scale: 1.0 / se_w,
            lower_bound: eq_std.lower,
            upper_bound: eq_std.upper,
            alpha,
            expect_nonempty: true,
        },
        |t| {
            let diff = t * se_w;
            let base = welch_t_test_from_summary((diff, 1.0, na_w as f64), (0.0, 1.0, nb_w as f64), true, c95).unwrap();
            let res = tost_from_unpaired_result(&base, true, eq_std.clone(), c95).unwrap();
            (res.p_lower, res.p_upper, res.decision == TostDecision::Equivalent)
        },
        "Welch standardized TOST boundary FPR",
    );

    // One-sample TOST (n = 20, df = 19, ncp_scale = sqrt(20)).
    let n1 = 20_usize;
    assert_noncentral_t_equivalence_boundary_fpr(
        NoncentralTBoundarySpec {
            df: (n1 - 1) as f64,
            ncp_scale: (n1 as f64).sqrt(),
            lower_bound: eq_std.lower,
            upper_bound: eq_std.upper,
            alpha,
            expect_nonempty: true,
        },
        |t| {
            let mean = t / (n1 as f64).sqrt();
            let base = one_sample_t_test_from_summary(mean, 1.0, n1 as f64, 0.0, true, c95).unwrap();
            let res = tost_from_one_sample_result(&base, eq_std.clone(), c95).unwrap();
            (res.p_lower, res.p_upper, res.decision == TostDecision::Equivalent)
        },
        "One-sample standardized TOST boundary FPR",
    );

    // Paired TOST (n = 20, df = 19, ncp_scale = sqrt(20)) using exact unit-SD synthetic pairs.
    let half_spread = ((n1 - 1) as f64 / (n1 as f64)).sqrt();
    let zeros = vec![0.0_f64; n1];
    assert_noncentral_t_equivalence_boundary_fpr(
        NoncentralTBoundarySpec {
            df: (n1 - 1) as f64,
            ncp_scale: (n1 as f64).sqrt(),
            lower_bound: eq_std.lower,
            upper_bound: eq_std.upper,
            alpha,
            expect_nonempty: true,
        },
        |t| {
            let mean_d = t / (n1 as f64).sqrt();
            let a_vals: Vec<f64> = (0..n1).map(|i| if i % 2 == 0 { mean_d + half_spread } else { mean_d - half_spread }).collect();
            let res = tost_paired(&a_vals, &zeros, eq_std.clone(), c95).unwrap();
            (res.p_lower, res.p_upper, res.decision == TostDecision::Equivalent)
        },
        "Paired standardized TOST boundary FPR",
    );

    // 2. Seeded Monte Carlo raw-data TOST null-boundary rejection checks (delta = upper_bound)
    // for both Raw and Standardized bounds across Student, Welch, Paired, and One-sample TOST.
    let mc_trials = 300;
    let mc_max_rate = alpha + 3.75 * (alpha * (1.0 - alpha) / (mc_trials as f64)).sqrt();
    let eq_raw = EquivalenceSpec::new(-0.6, 0.6, EquivalenceBoundsUnit::Raw);

    for (unit_tag, eq) in [("raw", eq_raw), ("standardized", eq_std)] {
        let delta = eq.upper; // True effect sits right on the null boundary.

        assert_monte_carlo_null_rate_le(
            mc_trials,
            0x2815_3001 ^ (eq.unit as u64),
            alpha,
            mc_max_rate,
            |rng| {
                let a: Vec<f64> = (0..18).map(|_| delta + rng.standard_normal()).collect();
                let b: Vec<f64> = (0..18).map(|_| rng.standard_normal()).collect();
                tost_unpaired_student(&a, &b, eq.clone(), c95).unwrap().p_tost
            },
            &format!("MC TOST Student {unit_tag} boundary"),
        );

        assert_monte_carlo_null_rate_le(
            mc_trials,
            0x2815_3011 ^ (eq.unit as u64),
            alpha,
            mc_max_rate,
            |rng| {
                let a: Vec<f64> = (0..18).map(|_| delta + rng.standard_normal()).collect();
                let b: Vec<f64> = (0..22).map(|_| rng.standard_normal()).collect();
                tost_welch(&a, &b, eq.clone(), c95).unwrap().p_tost
            },
            &format!("MC TOST Welch {unit_tag} boundary"),
        );

        assert_monte_carlo_null_rate_le(
            mc_trials,
            0x2815_3021 ^ (eq.unit as u64),
            alpha,
            mc_max_rate,
            |rng| {
                let b: Vec<f64> = (0..20).map(|_| 5.0 * rng.standard_normal()).collect();
                let a: Vec<f64> = b.iter().map(|&bi| bi + delta + rng.standard_normal()).collect();
                tost_paired(&a, &b, eq.clone(), c95).unwrap().p_tost
            },
            &format!("MC TOST Paired {unit_tag} boundary"),
        );

        assert_monte_carlo_null_rate_le(
            mc_trials,
            0x2815_3031 ^ (eq.unit as u64),
            alpha,
            mc_max_rate,
            |rng| {
                let x: Vec<f64> = (0..20).map(|_| delta + rng.standard_normal()).collect();
                tost_one_sample(&x, 0.0, eq.clone(), c95).unwrap().p_tost
            },
            &format!("MC TOST One-sample {unit_tag} boundary"),
        );
    }
}
