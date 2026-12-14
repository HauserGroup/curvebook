//! Reusable metamorphic, invariance, duality, and Monte Carlo relation assertions for `R28.10`.
//!
//! Relation tests complement point-value oracles by checking mathematical properties that cannot
//! go stale and cannot mirror an implementation: shift/scale/permutation invariance, CI/p-value
//! inversion duality, exact equivalence null-boundary false-positive control, and empirical
//! coverage bounds for seeded simulations.

use curvebook_math::dist::nct_cdf;
use curvebook_math::rng::DeterministicRng;
use curvebook_math::roots::{RootOptions, brent_root};

use crate::metrics::assert_approx_eq;

/// Assert that a scalar statistic `eval(values)` is invariant under additive shifts `x -> x + c`.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_shift_invariant<F>(values: &[f64], shifts: &[f64], abs_tol: f64, rel_tol: f64, mut eval: F, label: &str)
where
    F: FnMut(&[f64]) -> f64,
{
    if shifts.is_empty() {
        panic!("{label}: shifts slice must not be empty");
    }
    let base = eval(values);
    if !base.is_finite() {
        panic!("{label}: baseline evaluation returned non-finite {base}");
    }
    for &shift in shifts {
        if !shift.is_finite() {
            panic!("{label}: shift must be finite, got {shift}");
        }
        let shifted: Vec<f64> = values.iter().map(|&x| x + shift).collect();
        let actual = eval(&shifted);
        assert_approx_eq(actual, base, abs_tol, rel_tol, &format!("{label} (shift={shift:+.3e})"));
    }
}

/// Assert that a scalar statistic `eval(values)` is invariant under multiplicative scaling `x -> s * x`.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_scale_invariant<F>(values: &[f64], scales: &[f64], abs_tol: f64, rel_tol: f64, mut eval: F, label: &str)
where
    F: FnMut(&[f64]) -> f64,
{
    if scales.is_empty() {
        panic!("{label}: scales slice must not be empty");
    }
    let base = eval(values);
    if !base.is_finite() {
        panic!("{label}: baseline evaluation returned non-finite {base}");
    }
    for &scale in scales {
        if !scale.is_finite() || scale == 0.0 {
            panic!("{label}: scale must be finite and non-zero, got {scale}");
        }
        let scaled: Vec<f64> = values.iter().map(|&x| x * scale).collect();
        let actual = eval(&scaled);
        assert_approx_eq(actual, base, abs_tol, rel_tol, &format!("{label} (scale={scale:.3e})"));
    }
}

/// Assert that a scalar statistic `eval(values)` is invariant under deterministic permutations
/// (reversal plus `permutations` seeded Fisher-Yates shuffles).
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_permutation_invariant<T, F>(values: &[T], seed: u64, permutations: usize, abs_tol: f64, rel_tol: f64, mut eval: F, label: &str)
where
    T: Clone,
    F: FnMut(&[T]) -> f64,
{
    if permutations == 0 {
        panic!("{label}: permutations must be >= 1");
    }
    let base = eval(values);
    if !base.is_finite() {
        panic!("{label}: baseline evaluation returned non-finite {base}");
    }
    let mut buf = values.to_vec();
    buf.reverse();
    let rev_val = eval(&buf);
    assert_approx_eq(rev_val, base, abs_tol, rel_tol, &format!("{label} (reversed)"));

    let mut rng = DeterministicRng::from_seed(seed);
    for idx in 0..permutations {
        rng.shuffle(&mut buf);
        let perm_val = eval(&buf);
        assert_approx_eq(perm_val, base, abs_tol, rel_tol, &format!("{label} (perm #{idx}, seed={seed:#x})"));
    }
}

/// Assert exact two-sided CI / *p*-value inversion duality away from the floating-point boundary:
/// `p_value < alpha` if and only if `null_value` lies strictly outside `(ci.0, ci.1)`.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_ci_pvalue_duality(p_value: f64, ci: (f64, f64), null_value: f64, alpha: f64, label: &str) {
    if !p_value.is_finite() || !ci.0.is_finite() || !ci.1.is_finite() || !null_value.is_finite() || !alpha.is_finite() {
        panic!("{label}: non-finite duality inputs (p={p_value}, ci={ci:?}, null={null_value}, alpha={alpha})");
    }
    if !(0.0 < alpha && alpha < 1.0) {
        panic!("{label}: alpha must lie in (0, 1), got {alpha}");
    }
    if ci.0 > ci.1 {
        panic!("{label}: inverted confidence interval ({}, {})", ci.0, ci.1);
    }
    if (p_value - alpha).abs() <= 1e-10 {
        panic!("{label}: test case sits on exact boundary p={p_value} == alpha={alpha}");
    }
    let excludes_null = ci.0 > null_value || ci.1 < null_value;
    let rejects = p_value < alpha;
    if rejects != excludes_null {
        panic!("{label}: p={p_value:.12} vs alpha={alpha} disagreed with CI {ci:?} around null={null_value}");
    }
}

/// Assert TOST `(1 - 2 * alpha)` interval / *p*-value inversion duality away from the boundary:
/// `p_tost < alpha` if and only if `ci_tost` lies strictly inside `(bounds.0, bounds.1)` and
/// `declared_equivalent` matches `p_tost < alpha`.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_equivalence_ci_pvalue_duality(
    p_tost: f64,
    ci_tost: (f64, f64),
    bounds: (f64, f64),
    alpha: f64,
    declared_equivalent: bool,
    label: &str,
) {
    if !p_tost.is_finite() || !ci_tost.0.is_finite() || !ci_tost.1.is_finite() || !bounds.0.is_finite() || !bounds.1.is_finite() || !alpha.is_finite()
    {
        panic!("{label}: non-finite equivalence duality inputs");
    }
    if !(0.0 < alpha && alpha < 1.0) {
        panic!("{label}: alpha must lie in (0, 1), got {alpha}");
    }
    if ci_tost.0 > ci_tost.1 || bounds.0 >= bounds.1 {
        panic!("{label}: invalid interval ordering ci_tost={ci_tost:?}, bounds={bounds:?}");
    }
    if (p_tost - alpha).abs() <= 1e-10 {
        panic!("{label}: sits on exact boundary p_tost={p_tost} == alpha={alpha}");
    }
    let ci_inside = ci_tost.0 > bounds.0 && ci_tost.1 < bounds.1;
    let equivalent = p_tost < alpha;
    if equivalent != declared_equivalent {
        panic!("{label}: declared_equivalent={declared_equivalent} disagrees with p_tost={p_tost:.12} < alpha={alpha}");
    }
    if equivalent != ci_inside {
        panic!("{label}: p_tost={p_tost:.12} vs alpha={alpha} disagreed with (1-2a) CI {ci_tost:?} inside bounds {bounds:?}");
    }
}

/// Parameters for [`assert_noncentral_t_equivalence_boundary_fpr`].
#[derive(Debug, Clone, Copy)]
pub struct NoncentralTBoundarySpec {
    pub df: f64,
    pub ncp_scale: f64,
    pub lower_bound: f64,
    pub upper_bound: f64,
    pub alpha: f64,
    pub expect_nonempty: bool,
}

/// Verify exact Type I error rate control at the standardized TOST null boundaries
/// `delta = lower_bound` and `delta = upper_bound` under `T ~ t(df, ncp = delta * ncp_scale)`.
///
/// `eval(t)` must return `(p_lower, p_upper, is_equivalent)` for a given pivot `t`.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_noncentral_t_equivalence_boundary_fpr<F>(spec: NoncentralTBoundarySpec, mut eval: F, label: &str)
where
    F: FnMut(f64) -> (f64, f64, bool),
{
    let NoncentralTBoundarySpec { df, ncp_scale, lower_bound, upper_bound, alpha, expect_nonempty } = spec;
    let opts = RootOptions::default();
    let lo_bound = (lower_bound * ncp_scale).min(upper_bound * ncp_scale) - 40.0;
    let hi_bound = (lower_bound * ncp_scale).max(upper_bound * ncp_scale) + 40.0;
    let Ok(t_crit_l) = brent_root(|t| eval(t).0 - alpha, lo_bound, hi_bound, opts) else {
        panic!("{label}: failed to bracket lower TOST critical value on [{lo_bound}, {hi_bound}]");
    };
    let Ok(t_crit_u) = brent_root(|t| eval(t).1 - alpha, lo_bound, hi_bound, opts) else {
        panic!("{label}: failed to bracket upper TOST critical value on [{lo_bound}, {hi_bound}]");
    };

    let (fpr_at_lower, fpr_at_upper) = if t_crit_l < t_crit_u {
        let eps = 1e-4_f64.min(0.25 * (t_crit_u - t_crit_l));
        if !eval(t_crit_l + eps).2 {
            panic!("{label}: inside lower edge must declare Equivalent");
        }
        if eval(t_crit_l - eps).2 {
            panic!("{label}: outside lower edge must not declare Equivalent");
        }
        if !eval(t_crit_u - eps).2 {
            panic!("{label}: inside upper edge must declare Equivalent");
        }
        if eval(t_crit_u + eps).2 {
            panic!("{label}: outside upper edge must not declare Equivalent");
        }

        let ncp_l = lower_bound * ncp_scale;
        let ncp_u = upper_bound * ncp_scale;
        let (Ok(u_l), Ok(l_l), Ok(u_u), Ok(l_u)) =
            (nct_cdf(t_crit_u, df, ncp_l), nct_cdf(t_crit_l, df, ncp_l), nct_cdf(t_crit_u, df, ncp_u), nct_cdf(t_crit_l, df, ncp_u))
        else {
            panic!("{label}: nct_cdf failed at boundary (df={df}, ncp_l={ncp_l}, ncp_u={ncp_u})");
        };
        (u_l - l_l, u_u - l_u)
    } else {
        let mid = 0.5 * (t_crit_l + t_crit_u);
        if eval(mid).2 {
            panic!("{label}: empty rejection region must not declare Equivalent");
        }
        (0.0, 0.0)
    };

    if !(fpr_at_lower >= 0.0 && fpr_at_lower <= alpha + 1e-12) {
        panic!("{label}: exact FPR at delta_L = {fpr_at_lower} > alpha={alpha}");
    }
    if !(fpr_at_upper >= 0.0 && fpr_at_upper <= alpha + 1e-12) {
        panic!("{label}: exact FPR at delta_U = {fpr_at_upper} > alpha={alpha}");
    }
    if expect_nonempty {
        if !(fpr_at_lower > 0.0 && fpr_at_lower < alpha) {
            panic!("{label}: expected 0 < FPR(delta_L) < alpha, got {fpr_at_lower}");
        }
        if !(fpr_at_upper > 0.0 && fpr_at_upper < alpha) {
            panic!("{label}: expected 0 < FPR(delta_U) < alpha, got {fpr_at_upper}");
        }
    }
}

/// Assert that an empirical proportion `hits / trials` from a seeded Monte Carlo simulation lies
/// within `z_margin` binomial standard errors of `nominal`.
#[track_caller]
#[allow(clippy::panic)]
pub fn assert_empirical_coverage_within(hits: usize, trials: usize, nominal: f64, z_margin: f64, label: &str) {
    if trials == 0 || hits > trials {
        panic!("{label}: invalid Monte Carlo counts hits={hits}, trials={trials}");
    }
    if !nominal.is_finite() || !(0.0..=1.0).contains(&nominal) {
        panic!("{label}: nominal probability must lie in [0, 1], got {nominal}");
    }
    if !z_margin.is_finite() || z_margin <= 0.0 {
        panic!("{label}: z_margin must be finite and positive, got {z_margin}");
    }
    let rate = (hits as f64) / (trials as f64);
    let se = (nominal * (1.0 - nominal) / (trials as f64)).sqrt();
    let allowed = if se > 0.0 { z_margin * se } else { 1.0 / (trials as f64) };
    let diff = (rate - nominal).abs();
    if diff > allowed {
        panic!(
            "{label}: empirical rate {rate:.5} ({hits}/{trials}) deviated from nominal {nominal:.5} by {diff:.5} > {allowed:.5} (z_margin={z_margin}, se={se:.5})"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{
        assert_ci_pvalue_duality, assert_empirical_coverage_within, assert_equivalence_ci_pvalue_duality, assert_permutation_invariant,
        assert_scale_invariant, assert_shift_invariant,
    };

    #[test]
    fn shift_scale_and_permutation_invariance_helpers_pass_for_valid_invariants() {
        let xs = [1.5, -2.0, 4.25, 0.75, 8.5, 3.0];
        let sd = |vals: &[f64]| -> f64 {
            let n = vals.len() as f64;
            let mean = vals.iter().sum::<f64>() / n;
            (vals.iter().map(|&v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
        };
        let cv = |vals: &[f64]| -> f64 {
            let n = vals.len() as f64;
            let mean = vals.iter().sum::<f64>() / n;
            sd(vals) / mean.abs()
        };

        assert_shift_invariant(&xs, &[-100.0, -3.5, 0.0, 12.25, 1e4], 1e-11, 1e-11, sd, "sample SD shift");
        assert_scale_invariant(&xs, &[0.25, 2.0, 100.0, -5.0], 1e-12, 1e-12, cv, "CV scale");
        assert_permutation_invariant(&xs, 0x2810_0001, 12, 1e-12, 1e-12, sd, "sample SD perm");
    }

    #[test]
    #[should_panic(expected = "mean is not shift-invariant")]
    fn shift_invariant_panics_for_location_statistic() {
        let xs = [1.0, 2.0, 3.0, 4.0];
        assert_shift_invariant(&xs, &[5.0], 1e-12, 1e-12, |v| v.iter().sum::<f64>() / (v.len() as f64), "mean is not shift-invariant");
    }

    #[test]
    #[should_panic(expected = "sd is not scale-invariant")]
    fn scale_invariant_panics_for_scale_equivariant_statistic() {
        let xs = [1.0, 2.0, 3.0, 4.0];
        assert_scale_invariant(&xs, &[3.0], 1e-12, 1e-12, |v| v[v.len() - 1] - v[0], "sd is not scale-invariant");
    }

    #[test]
    #[should_panic(expected = "first element is not perm-invariant")]
    fn permutation_invariant_panics_for_order_sensitive_statistic() {
        let xs = [1.0, 2.0, 3.0, 4.0];
        assert_permutation_invariant(&xs, 42, 4, 1e-12, 1e-12, |v| v[0], "first element is not perm-invariant");
    }

    #[test]
    fn ci_pvalue_and_equivalence_duality_helpers_accept_consistent_pairs() {
        assert_ci_pvalue_duality(0.012, (0.2, 1.4), 0.0, 0.05, "reject zero");
        assert_ci_pvalue_duality(0.24, (-0.3, 0.8), 0.0, 0.05, "retain zero");
        assert_ci_pvalue_duality(0.008, (0.58, 0.89), 0.5, 0.05, "ROC reject 0.5");
        assert_ci_pvalue_duality(0.18, (0.41, 0.72), 0.5, 0.05, "ROC retain 0.5");

        assert_equivalence_ci_pvalue_duality(0.01, (-0.4, 0.3), (-0.5, 0.5), 0.05, true, "TOST equivalent");
        assert_equivalence_ci_pvalue_duality(0.12, (-0.6, 0.2), (-0.5, 0.5), 0.05, false, "TOST inconclusive");
    }

    #[test]
    #[should_panic(expected = "duality mismatch")]
    fn ci_pvalue_duality_panics_on_disagreement() {
        assert_ci_pvalue_duality(0.01, (-0.2, 0.5), 0.0, 0.05, "duality mismatch");
    }

    #[test]
    fn empirical_coverage_helper_checks_binomial_band() {
        assert_empirical_coverage_within(948, 1000, 0.95, 3.5, "95% CI coverage");
        assert_empirical_coverage_within(52, 1000, 0.05, 3.5, "5% null FPR");
    }

    #[test]
    #[should_panic(expected = "undercoverage")]
    fn empirical_coverage_panics_when_outside_band() {
        assert_empirical_coverage_within(850, 1000, 0.95, 3.5, "undercoverage");
    }
}
