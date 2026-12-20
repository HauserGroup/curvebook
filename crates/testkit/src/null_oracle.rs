//! Statistical null-calibration, permutation/sign-flip enumeration, and directional symmetry
//! oracles for `curvebook-testkit` (`R28.15`).
//!
//! Provides two complementary null-calibration modes:
//! - **Exact enumeration** over all `C(N, n_a)` two-group assignments (untied or tied) and all
//!   `2^n` sign-flip / within-pair swap assignments for small `n`, asserting the exact finite-sample
//!   level-`alpha` guarantee `rejection_rate <= alpha`.
//! - **Seeded Monte Carlo** via [`DeterministicRng`] for larger `n` and asymptotic approximations,
//!   with explicit binomial/tolerance bounds separating exact paths from asymptotic approximations.
//!
//! Also provides directional swap symmetry (`Greater` <-> `Less` under `(A, B) <-> (B, A)` with
//! explicit [`DirectionalPolarity`] handling Brunner–Munzel's `p = P(A < B) + 0.5 * P(A = B)`
//! convention) and one-sample reflection symmetry (`2 * mu0 - x` additive; `mu0^2 / x`
//! multiplicative).

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_math::rng::DeterministicRng;

use crate::metrics::assert_approx_eq;
use crate::relations::assert_empirical_coverage_within;

/// Maximum `n` for exact `2^n` sign-flip or paired-swap enumeration (`2^16 = 65_536`).
const MAX_EXACT_SIGN_N: usize = 16;

/// Floating-point slack on exact `rejection_rate <= alpha` comparisons.
const EXACT_RATE_EPS: f64 = 1e-12;

/// Summary returned by exact enumeration or seeded Monte Carlo null-calibration runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NullCalibrationSummary {
    /// Number of assignments/trials with `p_value <= alpha`.
    pub rejections: usize,
    /// Total assignments/trials evaluated.
    pub total: usize,
    /// Empirical or exact rejection rate `rejections / total`.
    pub rejection_rate: f64,
    /// Minimum observed *p*-value across all evaluations.
    pub min_p: f64,
    /// Maximum observed *p*-value across all evaluations.
    pub max_p: f64,
}

/// Direction convention of `AlternativeHypothesis::Greater` for two-group tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectionalPolarity {
    /// `Greater` rejects when group A tends to exceed group B (`A > B`; Student/Welch/lognormal
    /// *t*, paired *t*, ratio paired *t*, Mann–Whitney *U*, Wilcoxon matched-pairs, paired sign).
    FirstGreater,
    /// `Greater` rejects when group B tends to exceed group A (`p = P(A < B) + 0.5 * P(A = B) > 0.5`;
    /// Brunner–Munzel rank test).
    SecondGreater,
}

#[track_caller]
#[allow(clippy::panic)]
fn validate_alpha(alpha: f64, label: &str) {
    if !alpha.is_finite() || !(0.0 < alpha && alpha < 1.0) {
        panic!("{label}: alpha must be finite and in (0, 1), got {alpha}");
    }
}

#[track_caller]
#[allow(clippy::panic)]
fn validate_p(p: f64, label: &str, step: usize) {
    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
        panic!("{label}: evaluation #{step} returned invalid p-value {p}");
    }
}

/// Advance `comb` (strictly increasing indices in `0..n`) to the next lexicographic combination.
/// Returns `false` when `comb` was already the last combination.
fn next_combination(comb: &mut [usize], n: usize) -> bool {
    let k = comb.len();
    if k == 0 || k > n {
        return false;
    }
    let mut i = k;
    while i > 0 {
        i -= 1;
        if comb[i] != i + n - k {
            comb[i] += 1;
            for j in (i + 1)..k {
                comb[j] = comb[j - 1] + 1;
            }
            return true;
        }
    }
    false
}

/// Enumerate all `C(pooled.len(), n_a)` two-group assignments `(a, b)` of `pooled` (untied or
/// tied) and compute the exact null rejection rate at level `alpha` (`p <= alpha`).
#[track_caller]
#[allow(clippy::panic)]
pub fn exact_two_group_permutation_null<F>(pooled: &[f64], n_a: usize, alpha: f64, mut eval_p: F) -> NullCalibrationSummary
where
    F: FnMut(&[f64], &[f64]) -> f64,
{
    validate_alpha(alpha, "exact_two_group_permutation_null");
    let n = pooled.len();
    if n_a == 0 || n_a >= n {
        panic!("exact_two_group_permutation_null: n_a={n_a} must satisfy 1 <= n_a < pooled.len()={n}");
    }

    let mut comb: Vec<usize> = (0..n_a).collect();
    let mut in_a = vec![false; n];
    let mut group_a = Vec::with_capacity(n_a);
    let mut group_b = Vec::with_capacity(n - n_a);

    let mut total = 0_usize;
    let mut rejections = 0_usize;
    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;

    loop {
        in_a.fill(false);
        for &idx in &comb {
            in_a[idx] = true;
        }
        group_a.clear();
        group_b.clear();
        for (idx, &val) in pooled.iter().enumerate() {
            if in_a[idx] {
                group_a.push(val);
            } else {
                group_b.push(val);
            }
        }

        let p = eval_p(&group_a, &group_b);
        validate_p(p, "exact_two_group_permutation_null", total);
        if p <= alpha {
            rejections += 1;
        }
        if p < min_p {
            min_p = p;
        }
        if p > max_p {
            max_p = p;
        }
        total += 1;

        if !next_combination(&mut comb, n) {
            break;
        }
    }

    NullCalibrationSummary { rejections, total, rejection_rate: (rejections as f64) / (total as f64), min_p, max_p }
}

/// Assert that an exact two-group permutation test has exact null rejection rate `<= alpha`
/// across all `C(pooled.len(), n_a)` assignments.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_exact_two_group_null_calibrated<F>(pooled: &[f64], n_a: usize, alpha: f64, eval_p: F, label: &str) -> NullCalibrationSummary
where
    F: FnMut(&[f64], &[f64]) -> f64,
{
    let summary = exact_two_group_permutation_null(pooled, n_a, alpha, eval_p);
    if summary.rejection_rate > alpha + EXACT_RATE_EPS {
        panic!(
            "{label}: exact two-group null rejection rate {:.6} ({}/{}) exceeded alpha={alpha} (min_p={:.6}, max_p={:.6})",
            summary.rejection_rate, summary.rejections, summary.total, summary.min_p, summary.max_p
        );
    }
    summary
}

/// Enumerate all `2^n` sign assignments `s in {-1, +1}^n` applied to `magnitudes` (untied or tied,
/// including zeros) and compute the exact null rejection rate at level `alpha` (`p <= alpha`).
#[track_caller]
#[allow(clippy::panic)]
pub fn exact_sign_flip_null<F>(magnitudes: &[f64], alpha: f64, mut eval_p: F) -> NullCalibrationSummary
where
    F: FnMut(&[f64]) -> f64,
{
    validate_alpha(alpha, "exact_sign_flip_null");
    let n = magnitudes.len();
    if n == 0 || n > MAX_EXACT_SIGN_N {
        panic!("exact_sign_flip_null: n={n} must be in 1..={MAX_EXACT_SIGN_N}");
    }

    let total = 1_usize << n;
    let mut signed = vec![0.0_f64; n];
    let mut rejections = 0_usize;
    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;

    for mask in 0..total {
        for (i, &mag) in magnitudes.iter().enumerate() {
            signed[i] = if (mask & (1_usize << i)) != 0 { mag } else { -mag };
        }
        let p = eval_p(&signed);
        validate_p(p, "exact_sign_flip_null", mask);
        if p <= alpha {
            rejections += 1;
        }
        if p < min_p {
            min_p = p;
        }
        if p > max_p {
            max_p = p;
        }
    }

    NullCalibrationSummary { rejections, total, rejection_rate: (rejections as f64) / (total as f64), min_p, max_p }
}

/// Assert that an exact sign-flip / symmetric one-sample test has exact null rejection rate
/// `<= alpha` across all `2^n` sign assignments.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_exact_sign_flip_null_calibrated<F>(magnitudes: &[f64], alpha: f64, eval_p: F, label: &str) -> NullCalibrationSummary
where
    F: FnMut(&[f64]) -> f64,
{
    let summary = exact_sign_flip_null(magnitudes, alpha, eval_p);
    if summary.rejection_rate > alpha + EXACT_RATE_EPS {
        panic!(
            "{label}: exact sign-flip null rejection rate {:.6} ({}/{}) exceeded alpha={alpha} (min_p={:.6}, max_p={:.6})",
            summary.rejection_rate, summary.rejections, summary.total, summary.min_p, summary.max_p
        );
    }
    summary
}

/// Enumerate all `2^n` within-pair swap assignments `(a_i, b_i)` vs `(b_i, a_i)` and compute the
/// exact paired null rejection rate at level `alpha` (`p <= alpha`).
#[track_caller]
#[allow(clippy::panic)]
pub fn exact_paired_swap_null<F>(pairs: &[(f64, f64)], alpha: f64, mut eval_p: F) -> NullCalibrationSummary
where
    F: FnMut(&[f64], &[f64]) -> f64,
{
    validate_alpha(alpha, "exact_paired_swap_null");
    let n = pairs.len();
    if n == 0 || n > MAX_EXACT_SIGN_N {
        panic!("exact_paired_swap_null: n={n} must be in 1..={MAX_EXACT_SIGN_N}");
    }

    let total = 1_usize << n;
    let mut a = vec![0.0_f64; n];
    let mut b = vec![0.0_f64; n];
    let mut rejections = 0_usize;
    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;

    for mask in 0..total {
        for (i, &(x, y)) in pairs.iter().enumerate() {
            if (mask & (1_usize << i)) != 0 {
                a[i] = x;
                b[i] = y;
            } else {
                a[i] = y;
                b[i] = x;
            }
        }
        let p = eval_p(&a, &b);
        validate_p(p, "exact_paired_swap_null", mask);
        if p <= alpha {
            rejections += 1;
        }
        if p < min_p {
            min_p = p;
        }
        if p > max_p {
            max_p = p;
        }
    }

    NullCalibrationSummary { rejections, total, rejection_rate: (rejections as f64) / (total as f64), min_p, max_p }
}

/// Assert that an exact paired test has exact null rejection rate `<= alpha` across all `2^n`
/// within-pair swap assignments.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_exact_paired_swap_null_calibrated<F>(pairs: &[(f64, f64)], alpha: f64, eval_p: F, label: &str) -> NullCalibrationSummary
where
    F: FnMut(&[f64], &[f64]) -> f64,
{
    let summary = exact_paired_swap_null(pairs, alpha, eval_p);
    if summary.rejection_rate > alpha + EXACT_RATE_EPS {
        panic!(
            "{label}: exact paired-swap null rejection rate {:.6} ({}/{}) exceeded alpha={alpha} (min_p={:.6}, max_p={:.6})",
            summary.rejection_rate, summary.rejections, summary.total, summary.min_p, summary.max_p
        );
    }
    summary
}

/// Run `trials` seeded Monte Carlo null draws using [`DeterministicRng`] and summarize the
/// empirical rejection rate (`p <= alpha`).
#[track_caller]
#[allow(clippy::panic)]
pub fn monte_carlo_null_calibration<F>(trials: usize, seed: u64, alpha: f64, mut trial_p: F) -> NullCalibrationSummary
where
    F: FnMut(&mut DeterministicRng) -> f64,
{
    validate_alpha(alpha, "monte_carlo_null_calibration");
    if trials == 0 {
        panic!("monte_carlo_null_calibration: trials must be >= 1");
    }

    let mut rng = DeterministicRng::from_seed(seed);
    let mut rejections = 0_usize;
    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;

    for step in 0..trials {
        let p = trial_p(&mut rng);
        validate_p(p, "monte_carlo_null_calibration", step);
        if p <= alpha {
            rejections += 1;
        }
        if p < min_p {
            min_p = p;
        }
        if p > max_p {
            max_p = p;
        }
    }

    NullCalibrationSummary { rejections, total: trials, rejection_rate: (rejections as f64) / (trials as f64), min_p, max_p }
}

/// Assert that a seeded Monte Carlo null rejection rate lies within `z_margin` binomial standard
/// errors of `alpha` (suitable for continuous exact-under-normality tests).
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_monte_carlo_null_calibrated_within<F>(
    trials: usize,
    seed: u64,
    alpha: f64,
    z_margin: f64,
    trial_p: F,
    label: &str,
) -> NullCalibrationSummary
where
    F: FnMut(&mut DeterministicRng) -> f64,
{
    let summary = monte_carlo_null_calibration(trials, seed, alpha, trial_p);
    assert_empirical_coverage_within(summary.rejections, summary.total, alpha, z_margin, label);
    summary
}

/// Assert that a seeded Monte Carlo null rejection rate does not exceed `max_allowed_rate`
/// (suitable for asymptotic approximations and discrete or conservative boundary nulls).
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_monte_carlo_null_rate_le<F>(
    trials: usize,
    seed: u64,
    alpha: f64,
    max_allowed_rate: f64,
    trial_p: F,
    label: &str,
) -> NullCalibrationSummary
where
    F: FnMut(&mut DeterministicRng) -> f64,
{
    if !max_allowed_rate.is_finite() || !(0.0..=1.0).contains(&max_allowed_rate) {
        panic!("{label}: max_allowed_rate must be finite and in [0, 1], got {max_allowed_rate}");
    }
    let summary = monte_carlo_null_calibration(trials, seed, alpha, trial_p);
    if summary.rejection_rate > max_allowed_rate {
        panic!(
            "{label}: Monte Carlo null rejection rate {:.5} ({}/{}) at alpha={alpha} exceeded max_allowed_rate={max_allowed_rate:.5}",
            summary.rejection_rate, summary.rejections, summary.total
        );
    }
    summary
}

/// Assert exact two-group `Greater` <-> `Less` swap symmetry:
/// - `p(A, B, TwoSided) == p(B, A, TwoSided)`
/// - `p(A, B, Greater) == p(B, A, Less)`
/// - `p(A, B, Less) == p(B, A, Greater)`
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_two_group_directional_swap_symmetry<F>(a: &[f64], b: &[f64], abs_tol: f64, rel_tol: f64, mut eval_p: F, label: &str)
where
    F: FnMut(&[f64], &[f64], AlternativeHypothesis) -> f64,
{
    let p_ab_two = eval_p(a, b, AlternativeHypothesis::TwoSided);
    let p_ba_two = eval_p(b, a, AlternativeHypothesis::TwoSided);
    let p_ab_gt = eval_p(a, b, AlternativeHypothesis::Greater);
    let p_ba_lt = eval_p(b, a, AlternativeHypothesis::Less);
    let p_ab_lt = eval_p(a, b, AlternativeHypothesis::Less);
    let p_ba_gt = eval_p(b, a, AlternativeHypothesis::Greater);

    assert_approx_eq(p_ba_two, p_ab_two, abs_tol, rel_tol, &format!("{label}: TwoSided swap symmetry"));
    assert_approx_eq(p_ba_lt, p_ab_gt, abs_tol, rel_tol, &format!("{label}: Greater(A,B) == Less(B,A)"));
    assert_approx_eq(p_ba_gt, p_ab_lt, abs_tol, rel_tol, &format!("{label}: Less(A,B) == Greater(B,A)"));
}

/// Assert directional polarity on clearly separated groups (`a_high` strictly larger than `b_low`):
/// - For [`DirectionalPolarity::FirstGreater`]: `Greater` rejects (`< alpha`), `Less` is `> 0.5`.
/// - For [`DirectionalPolarity::SecondGreater`] (`BrunnerMunzel`): `Less` rejects (`< alpha`),
///   `Greater` is `> 0.5`.
///
/// Catches post-hoc observed-direction tail selection (`CB-057`, `CB-064`).
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_two_group_directional_polarity<F>(a_high: &[f64], b_low: &[f64], polarity: DirectionalPolarity, alpha: f64, mut eval_p: F, label: &str)
where
    F: FnMut(&[f64], &[f64], AlternativeHypothesis) -> f64,
{
    validate_alpha(alpha, label);
    let (expected_reject, expected_large) = match polarity {
        DirectionalPolarity::FirstGreater => (AlternativeHypothesis::Greater, AlternativeHypothesis::Less),
        DirectionalPolarity::SecondGreater => (AlternativeHypothesis::Less, AlternativeHypothesis::Greater),
    };
    let p_reject = eval_p(a_high, b_low, expected_reject);
    let p_large = eval_p(a_high, b_low, expected_large);
    if !(p_reject.is_finite() && p_reject < alpha) {
        panic!("{label}: expected {expected_reject:?} to reject (< {alpha}) on separated (a_high > b_low), got p={p_reject}");
    }
    if !(p_large.is_finite() && p_large > 0.5) {
        panic!("{label}: expected opposite tail {expected_large:?} to stay > 0.5 on (a_high > b_low), got p={p_large}");
    }
}

/// Assert one-sample additive reflection symmetry around `mu0` (`x' = 2 * mu0 - x`):
/// - `p(x, mu0, TwoSided) == p(x', mu0, TwoSided)`
/// - `p(x, mu0, Greater) == p(x', mu0, Less)`
/// - `p(x, mu0, Less) == p(x', mu0, Greater)`
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_one_sample_additive_reflection_symmetry<F>(values: &[f64], mu0: f64, abs_tol: f64, rel_tol: f64, mut eval_p: F, label: &str)
where
    F: FnMut(&[f64], f64, AlternativeHypothesis) -> f64,
{
    if !mu0.is_finite() {
        panic!("{label}: mu0 must be finite, got {mu0}");
    }
    let reflected: Vec<f64> = values.iter().map(|&x| 2.0 * mu0 - x).collect();
    let p_two = eval_p(values, mu0, AlternativeHypothesis::TwoSided);
    let p_two_ref = eval_p(&reflected, mu0, AlternativeHypothesis::TwoSided);
    let p_gt = eval_p(values, mu0, AlternativeHypothesis::Greater);
    let p_lt_ref = eval_p(&reflected, mu0, AlternativeHypothesis::Less);
    let p_lt = eval_p(values, mu0, AlternativeHypothesis::Less);
    let p_gt_ref = eval_p(&reflected, mu0, AlternativeHypothesis::Greater);

    assert_approx_eq(p_two_ref, p_two, abs_tol, rel_tol, &format!("{label}: additive reflection TwoSided"));
    assert_approx_eq(p_lt_ref, p_gt, abs_tol, rel_tol, &format!("{label}: additive reflection Greater <-> Less"));
    assert_approx_eq(p_gt_ref, p_lt, abs_tol, rel_tol, &format!("{label}: additive reflection Less <-> Greater"));
}

/// Assert one-sample multiplicative reflection symmetry around `mu0 > 0` (`x' = mu0^2 / x`):
/// - `p(x, mu0, TwoSided) == p(x', mu0, TwoSided)`
/// - `p(x, mu0, Greater) == p(x', mu0, Less)`
/// - `p(x, mu0, Less) == p(x', mu0, Greater)`
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_one_sample_multiplicative_reflection_symmetry<F>(values: &[f64], mu0: f64, abs_tol: f64, rel_tol: f64, mut eval_p: F, label: &str)
where
    F: FnMut(&[f64], f64, AlternativeHypothesis) -> f64,
{
    if !mu0.is_finite() || mu0 <= 0.0 {
        panic!("{label}: multiplicative mu0 must be finite and > 0, got {mu0}");
    }
    if values.iter().any(|&x| !x.is_finite() || x <= 0.0) {
        panic!("{label}: multiplicative reflection requires strictly positive finite values");
    }
    let reflected: Vec<f64> = values.iter().map(|&x| mu0 * (mu0 / x)).collect();
    let p_two = eval_p(values, mu0, AlternativeHypothesis::TwoSided);
    let p_two_ref = eval_p(&reflected, mu0, AlternativeHypothesis::TwoSided);
    let p_gt = eval_p(values, mu0, AlternativeHypothesis::Greater);
    let p_lt_ref = eval_p(&reflected, mu0, AlternativeHypothesis::Less);
    let p_lt = eval_p(values, mu0, AlternativeHypothesis::Less);
    let p_gt_ref = eval_p(&reflected, mu0, AlternativeHypothesis::Greater);

    assert_approx_eq(p_two_ref, p_two, abs_tol, rel_tol, &format!("{label}: multiplicative reflection TwoSided"));
    assert_approx_eq(p_lt_ref, p_gt, abs_tol, rel_tol, &format!("{label}: multiplicative reflection Greater <-> Less"));
    assert_approx_eq(p_gt_ref, p_lt, abs_tol, rel_tol, &format!("{label}: multiplicative reflection Less <-> Greater"));
}

#[cfg(test)]
mod tests {
    use super::{
        DirectionalPolarity, assert_exact_paired_swap_null_calibrated, assert_exact_sign_flip_null_calibrated,
        assert_exact_two_group_null_calibrated, assert_monte_carlo_null_calibrated_within, assert_monte_carlo_null_rate_le,
        assert_one_sample_additive_reflection_symmetry, assert_one_sample_multiplicative_reflection_symmetry, assert_two_group_directional_polarity,
        assert_two_group_directional_swap_symmetry, exact_two_group_permutation_null,
    };
    use curvebook_doc::analysis::AlternativeHypothesis;

    #[test]
    fn exact_combination_count_matches_binomial_coefficient() {
        let pooled = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        // C(6, 3) = 20
        let summary = exact_two_group_permutation_null(&pooled, 3, 0.05, |a, b| {
            let sa: f64 = a.iter().sum();
            let sb: f64 = b.iter().sum();
            if sa > sb + 8.5 { 0.05 } else { 0.5 }
        });
        assert_eq!(summary.total, 20);
        assert_eq!(summary.rejections, 1);
    }

    #[test]
    fn exact_oracles_accept_valid_calibrated_tests() {
        // Constant p = 0.5 never rejects at alpha = 0.05.
        let s1 = assert_exact_two_group_null_calibrated(&[1.0, 1.0, 2.0, 3.0, 4.0, 4.0], 3, 0.05, |_, _| 0.5, "const two-group");
        assert_eq!(s1.total, 20);
        assert_eq!(s1.rejections, 0);

        let s2 = assert_exact_sign_flip_null_calibrated(
            &[1.0, 2.0, 3.0, 4.0],
            0.10,
            |xs| {
                let sum: f64 = xs.iter().sum();
                if sum >= 10.0 { 1.0 / 16.0 } else { 0.5 }
            },
            "exact sign flip",
        );
        assert_eq!(s2.total, 16);
        assert_eq!(s2.rejections, 1);

        let pairs = [(1.0, 2.0), (3.0, 5.0), (2.0, 2.0), (4.0, 7.0)];
        let s3 = assert_exact_paired_swap_null_calibrated(
            &pairs,
            0.15,
            |a, b| {
                let diff: f64 = a.iter().zip(b.iter()).map(|(x, y)| x - y).sum();
                // Pair (2.0, 2.0) is tied, so 2 of 16 assignments achieve the max sum 6.0 (p = 2/16 = 0.125).
                if diff >= 6.0 { 2.0 / 16.0 } else { 0.5 }
            },
            "exact paired swap",
        );
        assert_eq!(s3.total, 16);
    }

    #[test]
    #[should_panic(expected = "post-hoc anti-conservative")]
    fn exact_two_group_oracle_catches_anti_conservative_p() {
        // Post-hoc tail selection doubles the rejection rate (2/20 = 0.10 > 0.05).
        assert_exact_two_group_null_calibrated(
            &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            3,
            0.05,
            |a, b| {
                let diff = (a.iter().sum::<f64>() - b.iter().sum::<f64>()).abs();
                if diff >= 8.5 { 0.05 } else { 0.5 }
            },
            "post-hoc anti-conservative",
        );
    }

    #[test]
    fn monte_carlo_helpers_verify_uniform_p_values() {
        assert_monte_carlo_null_calibrated_within(1000, 0x2815_0001, 0.05, 3.5, |rng| rng.next_open_f64(), "uniform null within");
        assert_monte_carlo_null_rate_le(500, 0x2815_0002, 0.05, 0.085, |rng| rng.next_open_f64(), "uniform null upper bound");
    }

    #[test]
    fn swap_polarity_and_reflection_helpers_accept_symmetric_functions() {
        let a = [10.0, 11.0, 12.0];
        let b = [1.0, 2.0, 3.0];
        let toy_two_group = |x: &[f64], y: &[f64], alt: AlternativeHypothesis| -> f64 {
            let d = x.iter().sum::<f64>() - y.iter().sum::<f64>();
            match alt {
                AlternativeHypothesis::TwoSided => 1.0 / (1.0 + d.abs()),
                AlternativeHypothesis::Greater => {
                    if d > 0.0 {
                        0.01
                    } else {
                        0.99
                    }
                }
                AlternativeHypothesis::Less => {
                    if d < 0.0 {
                        0.01
                    } else {
                        0.99
                    }
                }
            }
        };
        assert_two_group_directional_swap_symmetry(&a, &b, 1e-12, 1e-12, toy_two_group, "toy swap");
        assert_two_group_directional_polarity(&a, &b, DirectionalPolarity::FirstGreater, 0.05, toy_two_group, "toy polarity");

        let toy_additive = |xs: &[f64], mu0: f64, alt: AlternativeHypothesis| -> f64 {
            let d: f64 = xs.iter().map(|&x| x - mu0).sum();
            match alt {
                AlternativeHypothesis::TwoSided => 1.0 / (1.0 + d.abs()),
                AlternativeHypothesis::Greater => {
                    if d > 0.0 {
                        0.02
                    } else {
                        0.98
                    }
                }
                AlternativeHypothesis::Less => {
                    if d < 0.0 {
                        0.02
                    } else {
                        0.98
                    }
                }
            }
        };
        assert_one_sample_additive_reflection_symmetry(&[4.0, 5.5, 6.0], 3.0, 1e-12, 1e-12, toy_additive, "toy additive");

        let toy_mult = |xs: &[f64], mu0: f64, alt: AlternativeHypothesis| -> f64 {
            let d: f64 = xs.iter().map(|&x| (x / mu0).ln()).sum();
            match alt {
                AlternativeHypothesis::TwoSided => 1.0 / (1.0 + d.abs()),
                AlternativeHypothesis::Greater => {
                    if d > 0.0 {
                        0.02
                    } else {
                        0.98
                    }
                }
                AlternativeHypothesis::Less => {
                    if d < 0.0 {
                        0.02
                    } else {
                        0.98
                    }
                }
            }
        };
        assert_one_sample_multiplicative_reflection_symmetry(&[4.0, 5.5, 8.0], 2.5, 1e-12, 1e-12, toy_mult, "toy mult");
    }

    #[test]
    fn multiplicative_reflection_handles_extreme_1e200_and_1e_neg200_scales() {
        let toy_mult = |xs: &[f64], mu0: f64, alt: AlternativeHypothesis| -> f64 {
            assert!(xs.iter().all(|&x| x.is_finite() && x > 0.0), "reflected values must stay finite and > 0: {xs:?}");
            let d: f64 = xs.iter().map(|&x| (x / mu0).ln()).sum();
            match alt {
                AlternativeHypothesis::TwoSided => 1.0 / (1.0 + d.abs()),
                AlternativeHypothesis::Greater => {
                    if d > 0.0 {
                        0.02
                    } else {
                        0.98
                    }
                }
                AlternativeHypothesis::Less => {
                    if d < 0.0 {
                        0.02
                    } else {
                        0.98
                    }
                }
            }
        };
        assert_one_sample_multiplicative_reflection_symmetry(&[1.5e200, 2.0e200, 3.0e200], 1e200, 1e-12, 1e-12, toy_mult, "extreme high scale");
        assert_one_sample_multiplicative_reflection_symmetry(&[1.5e-200, 2.0e-200, 3.0e-200], 1e-200, 1e-12, 1e-12, toy_mult, "extreme low scale");
    }

    #[test]
    #[should_panic(expected = "broken polarity")]
    fn directional_polarity_catches_post_hoc_tail() {
        let a = [10.0, 11.0, 12.0];
        let b = [1.0, 2.0, 3.0];
        assert_two_group_directional_polarity(&a, &b, DirectionalPolarity::FirstGreater, 0.05, |_, _, _| 0.01, "broken polarity");
    }
}
