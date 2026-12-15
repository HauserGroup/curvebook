//! Two-arm log-rank survival power, required-event, detectable hazard-ratio, and sample-size
//! primitives under proportional hazards (Schoenfeld 1983; Freedman 1982).
//!
//! Conventions:
//! - Allocation ratio `allocation_ratio` is `k = n_2 / n_1 > 0` (so arm proportions are
//!   `p_1 = 1 / (1 + k)` and `p_2 = k / (1 + k)`).
//! - `hazard_ratio` is `HR = h_2 / h_1 > 0` (`HR != 1.0`), the hazard of group 2 relative to
//!   group 1.
//! - Both Schoenfeld (1983) and Freedman (1982) event formulas are invariant under swapping arms
//!   `(k, HR) -> (1 / k, 1 / HR)`.
//!
//! References:
//! - Schoenfeld, D. A. (1983). Sample-size formula for the proportional-hazards regression model.
//!   *Biometrics*, 39(2), 499-503. `doi:10.2307/2531021`.
//! - Freedman, L. S. (1982). Tables of the number of patients required in clinical trials using
//!   the logrank test. *Statistics in Medicine*, 1(2), 121-129. `doi:10.1002/sim.4780010204`.
//! - Collett, D. (2015). *Modelling Survival Data in Medical Research* (3rd ed., Ch. 10).
//!   Chapman & Hall/CRC.

use crate::SafeClamp;
use crate::dist::core::{norm_cdf, norm_isf, norm_ppf, norm_two_sided_isf};
use crate::error::MathError;

fn validate_survival_common(alpha: f64, allocation_ratio: f64) -> Result<(), MathError> {
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 1.0 {
        return Err(MathError::InvalidParameter { name: "alpha", value: alpha });
    }
    if !allocation_ratio.is_finite() || allocation_ratio <= 0.0 {
        return Err(MathError::InvalidParameter { name: "allocation_ratio", value: allocation_ratio });
    }
    Ok(())
}

fn validate_hazard_ratio(hazard_ratio: f64) -> Result<(), MathError> {
    if !hazard_ratio.is_finite() || hazard_ratio <= 0.0 || (hazard_ratio - 1.0).abs() == 0.0 {
        return Err(MathError::InvalidParameter { name: "hazard_ratio", value: hazard_ratio });
    }
    Ok(())
}

/// Target power must satisfy `alpha < power < 1` because a level-`alpha` log-rank test already
/// achieves rejection probability `alpha` at the null (`HR = 1`) and strictly greater than `alpha`
/// for any non-null effect under both one-sided and two-sided alternatives.
fn validate_power(power: f64, alpha: f64) -> Result<(), MathError> {
    if !power.is_finite() || power <= alpha || power >= 1.0 {
        return Err(MathError::InvalidParameter { name: "power", value: power });
    }
    Ok(())
}

fn validate_events(total_events: f64) -> Result<(), MathError> {
    if !total_events.is_finite() || total_events <= 0.0 {
        return Err(MathError::InvalidParameter { name: "total_events", value: total_events });
    }
    Ok(())
}

fn z_alpha_and_beta(alpha: f64, power: f64, two_sided: bool) -> Result<(f64, f64), MathError> {
    let z_a = if two_sided { norm_two_sided_isf(alpha)? } else { norm_isf(alpha)? };
    let z_b = norm_ppf(power)?;
    Ok((z_a, z_b))
}

fn normal_power_from_drift(drift: f64, alpha: f64, two_sided: bool) -> Result<f64, MathError> {
    let z_a = if two_sided { norm_two_sided_isf(alpha)? } else { norm_isf(alpha)? };
    if two_sided {
        // Two-sided normal rejection P(|Z| > z_{alpha/2}) for Z ~ N(drift, 1).
        Ok((norm_cdf(drift - z_a) + norm_cdf(-drift - z_a)).clamp_or_lo(0.0, 1.0))
    } else {
        Ok(norm_cdf(drift - z_a).clamp_or_lo(0.0, 1.0))
    }
}

/// Required total events `D` for a two-arm log-rank test under Schoenfeld's (1983) formula:
/// `D = ((1 + k)^2 / k) * (z_alpha + z_beta)^2 / (ln HR)^2`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `hazard_ratio <= 0` or `== 1`, `alpha` lies outside
/// `(0, 1)`, `power` lies outside `(alpha, 1)`, or `allocation_ratio <= 0`, or
/// [`MathError::DomainError`] if the required event count overflows `f64`.
pub fn schoenfeld_logrank_events(hazard_ratio: f64, alpha: f64, power: f64, allocation_ratio: f64, two_sided: bool) -> Result<f64, MathError> {
    validate_survival_common(alpha, allocation_ratio)?;
    validate_hazard_ratio(hazard_ratio)?;
    validate_power(power, alpha)?;
    let (z_a, z_b) = z_alpha_and_beta(alpha, power, two_sided)?;
    let sum_z = z_a + z_b;
    if sum_z <= 0.0 {
        return Err(MathError::InvalidParameter { name: "power", value: power });
    }
    let ln_hr = hazard_ratio.ln();
    let k = allocation_ratio;
    // Rewrite `(1 + k)^2 / k = k + 2 + 1 / k` so extreme `k` (e.g. `1e200` or `1e-200`) never
    // overflows `(1 + k)^2` when the true event count is finite.
    let inv_p1p2 = k + 2.0 + 1.0 / k;
    let z_over_ln = sum_z / ln_hr;
    let events = inv_p1p2 * (z_over_ln * z_over_ln);
    if !events.is_finite() {
        return Err(MathError::DomainError { name: "hazard_ratio", value: hazard_ratio });
    }
    Ok(events)
}

/// Achieved statistical power `1 - beta` for a two-arm log-rank test given `total_events` under
/// Schoenfeld's (1983) approximation (`drift = sqrt(D) / (sqrt(k) + 1 / sqrt(k)) * |ln HR|`).
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if any argument lies outside its valid domain.
pub fn schoenfeld_logrank_power(total_events: f64, hazard_ratio: f64, alpha: f64, allocation_ratio: f64, two_sided: bool) -> Result<f64, MathError> {
    validate_survival_common(alpha, allocation_ratio)?;
    validate_events(total_events)?;
    validate_hazard_ratio(hazard_ratio)?;
    let sk = allocation_ratio.sqrt();
    let inv_sk = 1.0 / sk;
    // Separate `sqrt(D)` from `sqrt(k) + 1/sqrt(k)` so `total_events * k` never overflows to `+inf`.
    let drift = (total_events.sqrt() / (sk + inv_sk)) * hazard_ratio.ln().abs();
    normal_power_from_drift(drift, alpha, two_sided)
}

/// Minimum detectable hazard ratio (`HR > 1` when `hr_greater_than_one == true`, else `0 < HR < 1`)
/// for a given `total_events` under Schoenfeld's (1983) formula.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if any argument lies outside its valid domain (including
/// `power <= alpha`), or [`MathError::DomainError`] if the detectable hazard ratio overflows/underflows.
pub fn schoenfeld_logrank_detectable_hr(
    total_events: f64,
    alpha: f64,
    power: f64,
    allocation_ratio: f64,
    two_sided: bool,
    hr_greater_than_one: bool,
) -> Result<f64, MathError> {
    validate_survival_common(alpha, allocation_ratio)?;
    validate_events(total_events)?;
    validate_power(power, alpha)?;
    let (z_a, z_b) = z_alpha_and_beta(alpha, power, two_sided)?;
    let sum_z = z_a + z_b;
    if sum_z <= 0.0 {
        return Err(MathError::InvalidParameter { name: "power", value: power });
    }
    let sk = allocation_ratio.sqrt();
    let inv_sk = 1.0 / sk;
    let abs_ln_hr = (sum_z / total_events.sqrt()) * (sk + inv_sk);
    let hr = if hr_greater_than_one { abs_ln_hr.exp() } else { (-abs_ln_hr).exp() };
    if !hr.is_finite() || hr <= 0.0 {
        return Err(MathError::DomainError { name: "total_events", value: total_events });
    }
    Ok(hr)
}

/// Required total events `D` for a two-arm log-rank test under Freedman's (1982) formula:
/// `D = (z_alpha + z_beta)^2 * (1 + k * HR)^2 / (k * (HR - 1)^2)` (Freedman 1982; Collett 2015).
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `hazard_ratio <= 0` or `== 1`, `alpha` lies outside
/// `(0, 1)`, `power` lies outside `(alpha, 1)`, or `allocation_ratio <= 0`, or
/// [`MathError::DomainError`] if the required event count overflows `f64`.
pub fn freedman_logrank_events(hazard_ratio: f64, alpha: f64, power: f64, allocation_ratio: f64, two_sided: bool) -> Result<f64, MathError> {
    validate_survival_common(alpha, allocation_ratio)?;
    validate_hazard_ratio(hazard_ratio)?;
    validate_power(power, alpha)?;
    let (z_a, z_b) = z_alpha_and_beta(alpha, power, two_sided)?;
    let sum_z = z_a + z_b;
    if sum_z <= 0.0 {
        return Err(MathError::InvalidParameter { name: "power", value: power });
    }
    let sk = allocation_ratio.sqrt();
    let inv_sk = 1.0 / sk;
    // Factor `sqrt(k)` inside the square and split `HR > 1` vs `HR < 1` so neither `k * HR` nor
    // intermediate squares overflow prematurely and arm-relabeling `(HR, k) <-> (1/HR, 1/k)` is exact.
    let factor = if hazard_ratio > 1.0 {
        let inv_hr = 1.0 / hazard_ratio;
        (inv_sk * inv_hr + sk) / (1.0 - inv_hr)
    } else {
        (inv_sk + sk * hazard_ratio) / (1.0 - hazard_ratio)
    };
    let scaled = sum_z * factor;
    let events = scaled * scaled;
    if !events.is_finite() {
        return Err(MathError::DomainError { name: "hazard_ratio", value: hazard_ratio });
    }
    Ok(events)
}

/// Achieved statistical power `1 - beta` for a two-arm log-rank test given `total_events` under
/// Freedman's (1982) approximation (`drift = sqrt(D * k) * |HR - 1| / (1 + k * HR)`).
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if any argument lies outside its valid domain.
pub fn freedman_logrank_power(total_events: f64, hazard_ratio: f64, alpha: f64, allocation_ratio: f64, two_sided: bool) -> Result<f64, MathError> {
    validate_survival_common(alpha, allocation_ratio)?;
    validate_events(total_events)?;
    validate_hazard_ratio(hazard_ratio)?;
    let sk = allocation_ratio.sqrt();
    let inv_sk = 1.0 / sk;
    let drift = if hazard_ratio > 1.0 {
        let inv_hr = 1.0 / hazard_ratio;
        total_events.sqrt() * (1.0 - inv_hr) / (inv_sk * inv_hr + sk)
    } else {
        total_events.sqrt() * (1.0 - hazard_ratio) / (inv_sk + sk * hazard_ratio)
    };
    normal_power_from_drift(drift, alpha, two_sided)
}

/// Minimum detectable hazard ratio (`HR > 1` when `hr_greater_than_one == true`, else `0 < HR < 1`)
/// for a given `total_events` under Freedman's (1982) formula.
///
/// Note that for `HR > 1`, Freedman's drift is bounded above by `sqrt(D / k)`, so when
/// `(z_alpha + z_beta) / sqrt(D * k) >= 1 / k` no finite `HR > 1` attains `power` and
/// [`MathError::DomainError`] is returned.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if any input lies outside its valid domain (including
/// `power <= alpha`), or [`MathError::DomainError`] if `total_events` is too small for any finite
/// detectable HR.
pub fn freedman_logrank_detectable_hr(
    total_events: f64,
    alpha: f64,
    power: f64,
    allocation_ratio: f64,
    two_sided: bool,
    hr_greater_than_one: bool,
) -> Result<f64, MathError> {
    validate_survival_common(alpha, allocation_ratio)?;
    validate_events(total_events)?;
    validate_power(power, alpha)?;
    let (z_a, z_b) = z_alpha_and_beta(alpha, power, two_sided)?;
    let sum_z = z_a + z_b;
    if sum_z <= 0.0 {
        return Err(MathError::InvalidParameter { name: "power", value: power });
    }
    let sk = allocation_ratio.sqrt();
    let inv_sk = 1.0 / sk;
    // Separate `sqrt(D)` and `sqrt(k)` so `s = sum_z / sqrt(D * k)` and `s * k = sum_z * sqrt(k / D)`
    // remain overflow-free even when `D * k` exceeds `f64::MAX`.
    let z_over_sqrt_d = sum_z / total_events.sqrt();
    let s = z_over_sqrt_d * inv_sk;
    let sk_s = z_over_sqrt_d * sk;
    // Solve |HR - 1| / (1 + k * HR) = s:
    // If HR > 1: HR - 1 = s * (1 + k * HR) => HR * (1 - s * k) = 1 + s => HR = (1 + s) / (1 - s * k).
    // If 0 < HR < 1: 1 - HR = s * (1 + k * HR) => HR * (1 + s * k) = 1 - s => HR = (1 - s) / (1 + s * k).
    let hr = if hr_greater_than_one {
        let denom = 1.0 - sk_s;
        if !denom.is_finite() || denom <= 0.0 {
            return Err(MathError::DomainError { name: "total_events", value: total_events });
        }
        (1.0 + s) / denom
    } else {
        let num = 1.0 - s;
        if !num.is_finite() || num <= 0.0 {
            return Err(MathError::DomainError { name: "total_events", value: total_events });
        }
        num / (1.0 + sk_s)
    };
    if !hr.is_finite() || hr <= 0.0 {
        return Err(MathError::DomainError { name: "total_events", value: total_events });
    }
    Ok(hr)
}

/// Convert required total events `D` into continuous group and total sample sizes `(n_1, n_2, N)`
/// given per-arm event probabilities `(event_prob_group1, event_prob_group2)` in `(0, 1]` and
/// allocation ratio `k = n_2 / n_1 > 0` (`Collett 2015`, §10.2).
///
/// The pooled event probability is `p_bar = (p_E1 + k * p_E2) / (1 + k)`, giving `N = D / p_bar`,
/// `n_1 = N / (1 + k)`, and `n_2 = k * n_1`.
///
/// # Errors
/// Returns [`MathError::InvalidParameter`] if `total_events <= 0`, `allocation_ratio <= 0`, or
/// either event probability lies outside `(0, 1]`, or [`MathError::DomainError`] if the resulting
/// sample sizes overflow `f64`.
pub fn survival_sample_size_from_events(
    total_events: f64,
    event_prob_group1: f64,
    event_prob_group2: f64,
    allocation_ratio: f64,
) -> Result<(f64, f64, f64), MathError> {
    validate_events(total_events)?;
    if !allocation_ratio.is_finite() || allocation_ratio <= 0.0 {
        return Err(MathError::InvalidParameter { name: "allocation_ratio", value: allocation_ratio });
    }
    if !event_prob_group1.is_finite() || event_prob_group1 <= 0.0 || event_prob_group1 > 1.0 {
        return Err(MathError::InvalidParameter { name: "event_prob_group1", value: event_prob_group1 });
    }
    if !event_prob_group2.is_finite() || event_prob_group2 <= 0.0 || event_prob_group2 > 1.0 {
        return Err(MathError::InvalidParameter { name: "event_prob_group2", value: event_prob_group2 });
    }
    let k = allocation_ratio;
    let (p_bar, n1, n2, total_n) = if k > 1.0 {
        let inv_k = 1.0 / k;
        let denom = inv_k + 1.0;
        let p_bar = (event_prob_group1 * inv_k + event_prob_group2) / denom;
        let total_n = total_events / p_bar;
        let n2 = total_n / denom;
        let n1 = n2 * inv_k;
        (p_bar, n1, n2, total_n)
    } else {
        let denom = 1.0 + k;
        let p_bar = (event_prob_group1 + k * event_prob_group2) / denom;
        let total_n = total_events / p_bar;
        let n1 = total_n / denom;
        let n2 = k * n1;
        (p_bar, n1, n2, total_n)
    };
    if !p_bar.is_finite() || p_bar <= 0.0 || !total_n.is_finite() || !n1.is_finite() || !n2.is_finite() {
        return Err(MathError::DomainError { name: "total_events", value: total_events });
    }
    Ok((n1, n2, total_n))
}

#[cfg(test)]
mod tests {
    use super::{
        freedman_logrank_detectable_hr, freedman_logrank_events, freedman_logrank_power, schoenfeld_logrank_detectable_hr, schoenfeld_logrank_events,
        schoenfeld_logrank_power, survival_sample_size_from_events,
    };

    #[test]
    fn schoenfeld_and_freedman_match_published_benchmarks_and_arm_symmetry() {
        let cf = curvebook_testkit::oracle::CaseFile::from_json_str(
            "crates/math/tests/oracles/published_tables.json",
            include_str!("../../tests/oracles/published_tables.json"),
        )
        .unwrap();

        // Preserved closed-form regression mirrors (Rule 6) alongside published Schoenfeld (1983) /
        // Freedman (1982) integer event-count table benchmarks:
        let mut d_sch = 0.0_f64;
        for case_id in [
            "schoenfeld_1983_hr05_alpha05_power80_regression",
            "schoenfeld_1983_published_hr05_power80",
            "schoenfeld_1983_published_hr05_power90",
            "schoenfeld_1983_published_hr07_power80",
            "schoenfeld_1983_published_hr07_power90",
        ] {
            let case = cf.case(case_id).unwrap();
            let events = schoenfeld_logrank_events(
                case.input_f64(&cf.file, "hazard_ratio").unwrap(),
                case.input_f64(&cf.file, "alpha").unwrap(),
                case.input_f64(&cf.file, "power").unwrap(),
                case.input_f64(&cf.file, "allocation_ratio").unwrap(),
                case.setting_bool(&cf.file, "two_sided").unwrap(),
            )
            .unwrap();
            cf.assert_single(case_id, events);
            if case_id == "schoenfeld_1983_hr05_alpha05_power80_regression" {
                d_sch = events;
            }
        }

        let mut d_fre = 0.0_f64;
        for case_id in [
            "freedman_1982_hr05_alpha05_power80_regression",
            "freedman_1982_published_hr05_power80",
            "freedman_1982_published_hr05_power90",
            "freedman_1982_published_hr07_power80",
            "freedman_1982_published_hr07_power90",
        ] {
            let case = cf.case(case_id).unwrap();
            let events = freedman_logrank_events(
                case.input_f64(&cf.file, "hazard_ratio").unwrap(),
                case.input_f64(&cf.file, "alpha").unwrap(),
                case.input_f64(&cf.file, "power").unwrap(),
                case.input_f64(&cf.file, "allocation_ratio").unwrap(),
                case.setting_bool(&cf.file, "two_sided").unwrap(),
            )
            .unwrap();
            cf.assert_single(case_id, events);
            if case_id == "freedman_1982_hr05_alpha05_power80_regression" {
                d_fre = events;
            }
        }

        // Arm-relabeling invariance: (HR, k) <-> (1/HR, 1/k).
        for &(hr, k) in &[(0.6, 2.0), (1.75, 0.5), (0.4, 1.5)] {
            let s1 = schoenfeld_logrank_events(hr, 0.05, 0.90, k, true).unwrap();
            let s2 = schoenfeld_logrank_events(1.0 / hr, 0.05, 0.90, 1.0 / k, true).unwrap();
            assert!((s1 - s2).abs() <= 1e-12 * s1);

            let f1 = freedman_logrank_events(hr, 0.05, 0.90, k, true).unwrap();
            let f2 = freedman_logrank_events(1.0 / hr, 0.05, 0.90, 1.0 / k, true).unwrap();
            assert!((f1 - f2).abs() <= 1e-12 * f1);
        }

        // Power and detectable-HR round-trips.
        let p_sch = schoenfeld_logrank_power(d_sch, 0.5, 0.05, 1.0, true).unwrap();
        assert!((p_sch - 0.80).abs() < 1e-5);
        let hr_sch = schoenfeld_logrank_detectable_hr(d_sch, 0.05, 0.80, 1.0, true, false).unwrap();
        assert!((hr_sch - 0.5).abs() < 1e-12);

        let p_fre = freedman_logrank_power(d_fre, 0.5, 0.05, 1.0, true).unwrap();
        assert!((p_fre - 0.80).abs() < 1e-5);
        let hr_fre = freedman_logrank_detectable_hr(d_fre, 0.05, 0.80, 1.0, true, false).unwrap();
        assert!((hr_fre - 0.5).abs() < 1e-12);

        // Sample size conversion with 1:2 allocation and arm event rates (0.7, 0.5).
        let (n1, n2, total_n) = survival_sample_size_from_events(66.0, 0.7, 0.5, 2.0).unwrap();
        let expected_pbar = (0.7 + 2.0 * 0.5) / 3.0;
        assert!((total_n - 66.0 / expected_pbar).abs() < 1e-12);
        assert!((n2 - 2.0 * n1).abs() < 1e-12);
        assert!(((n1 + n2) - total_n).abs() < 1e-12);
    }

    #[test]
    fn survival_power_rejects_invalid_domains() {
        use crate::error::MathError;

        // Invalid hazard_ratio: <= 0, == 1, NaN, ±Inf (including in power where HR=1 would otherwise return Ok(alpha)).
        for bad_hr in [0.0, -0.5, 1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                schoenfeld_logrank_events(bad_hr, 0.05, 0.80, 1.0, true),
                Err(MathError::InvalidParameter { name: "hazard_ratio", .. })
            ));
            assert!(matches!(freedman_logrank_events(bad_hr, 0.05, 0.80, 1.0, true), Err(MathError::InvalidParameter { name: "hazard_ratio", .. })));
            assert!(matches!(
                schoenfeld_logrank_power(100.0, bad_hr, 0.05, 1.0, true),
                Err(MathError::InvalidParameter { name: "hazard_ratio", .. })
            ));
            assert!(matches!(freedman_logrank_power(100.0, bad_hr, 0.05, 1.0, true), Err(MathError::InvalidParameter { name: "hazard_ratio", .. })));
        }

        // Invalid alpha: <= 0, >= 1, NaN, ±Inf.
        for bad_alpha in [0.0, -0.05, 1.0, 1.5, f64::NAN, f64::INFINITY] {
            assert!(matches!(schoenfeld_logrank_power(100.0, 0.5, bad_alpha, 1.0, true), Err(MathError::InvalidParameter { name: "alpha", .. })));
            assert!(matches!(freedman_logrank_events(0.5, bad_alpha, 0.80, 1.0, true), Err(MathError::InvalidParameter { name: "alpha", .. })));
        }

        // Invalid allocation_ratio: <= 0, NaN, ±Inf (negative k would otherwise produce Ok(negative_events)).
        for bad_k in [0.0, -2.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                schoenfeld_logrank_events(0.5, 0.05, 0.80, bad_k, true),
                Err(MathError::InvalidParameter { name: "allocation_ratio", .. })
            ));
            assert!(matches!(
                schoenfeld_logrank_power(100.0, 0.5, 0.05, bad_k, true),
                Err(MathError::InvalidParameter { name: "allocation_ratio", .. })
            ));
            assert!(matches!(
                survival_sample_size_from_events(50.0, 0.6, 0.5, bad_k),
                Err(MathError::InvalidParameter { name: "allocation_ratio", .. })
            ));
        }
    }

    #[test]
    fn survival_power_rejects_invalid_events_and_rates() {
        use crate::error::MathError;

        // Invalid total_events: <= 0, NaN, ±Inf (0.0 or -10.0 would otherwise return Ok(alpha/0.0) in power).
        for bad_events in [0.0, -10.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                schoenfeld_logrank_power(bad_events, 0.5, 0.05, 1.0, true),
                Err(MathError::InvalidParameter { name: "total_events", .. })
            ));
            assert!(matches!(
                freedman_logrank_power(bad_events, 0.5, 0.05, 1.0, true),
                Err(MathError::InvalidParameter { name: "total_events", .. })
            ));
            assert!(matches!(
                schoenfeld_logrank_detectable_hr(bad_events, 0.05, 0.80, 1.0, true, false),
                Err(MathError::InvalidParameter { name: "total_events", .. })
            ));
            assert!(matches!(
                survival_sample_size_from_events(bad_events, 0.6, 0.5, 1.0),
                Err(MathError::InvalidParameter { name: "total_events", .. })
            ));
        }

        assert!(freedman_logrank_detectable_hr(1.0, 0.05, 0.99, 1.0, true, true).is_err());
        assert!(survival_sample_size_from_events(50.0, 0.0, 0.5, 1.0).is_err());
    }
}
