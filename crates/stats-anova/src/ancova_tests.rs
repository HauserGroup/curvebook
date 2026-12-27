#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::partial_omega_squared;

/// Closed-form identity for partial omega squared (Olejnik & Algina 2003; Maxwell & Delaney 2004):
/// `omega_p^2 = (SS_eff - df_eff * MS_err) / (SS_eff + (N - df_eff) * MS_err)`
///            `= df_eff * (F - 1) / (df_eff * (F - 1) + N)` where `F = (SS_eff / df_eff) / MS_err`.
#[test]
fn partial_omega_squared_matches_closed_form_f_identity_and_is_scale_invariant() {
    let cases = [
        // (df_eff, f_stat, n, expected = df*(F-1) / (df*(F-1) + N))
        (1.0, 4.0, 20_usize, 3.0 / 23.0),
        (2.0, 5.0, 30_usize, 8.0 / 38.0),
        (3.0, 10.0, 50_usize, 27.0 / 77.0),
        (4.0, 2.5, 40_usize, 6.0 / 46.0),
    ];
    for (df_eff, f_stat, n, expected) in cases {
        for ms_err in [1.0e-6, 1.0, 4.5, 1.0e4] {
            let ss_term = df_eff * f_stat * ms_err;
            let got = partial_omega_squared(ss_term, df_eff, ms_err, n);
            assert!((got - expected).abs() < 1e-12, "df={df_eff}, F={f_stat}, N={n}, ms_err={ms_err}: got {got}, expected {expected}");
            assert!((0.0..=1.0).contains(&got));
        }
    }
}

#[test]
fn partial_omega_squared_clamps_nonpositive_f_minus_1_and_handles_degenerates() {
    // F < 1 (SS_term < df_term * MS_err) and F == 1 clamp to 0.0 (never negative).
    assert_eq!(partial_omega_squared(1.5, 2.0, 1.0, 24), 0.0);
    assert_eq!(partial_omega_squared(2.0, 2.0, 1.0, 24), 0.0);
    assert_eq!(partial_omega_squared(0.0, 2.0, 3.0, 24), 0.0);

    // Zero error variance with positive effect SS yields 1.0.
    assert_eq!(partial_omega_squared(12.0, 2.0, 0.0, 24), 1.0);

    // Degenerate zero/non-finite inputs return 0.0 without panicking or producing NaN.
    assert_eq!(partial_omega_squared(0.0, 2.0, 0.0, 24), 0.0);
    assert_eq!(partial_omega_squared(f64::NAN, 2.0, 1.0, 24), 0.0);
    assert_eq!(partial_omega_squared(10.0, 2.0, f64::NAN, 24), 0.0);
    assert_eq!(partial_omega_squared(f64::INFINITY, 2.0, 1.0, 24), 0.0);
    assert_eq!(partial_omega_squared(10.0, 2.0, f64::INFINITY, 24), 0.0);
}

#[test]
fn fit_general_ancova_preserves_invariance_at_extreme_covariate_scales() {
    use super::{AncovaObservations, fit_general_ancova};
    use curvebook_doc::{MultiplicitySpec, SumOfSquaresType};
    use curvebook_math::ConfidenceLevel;

    let base_rows: Vec<(usize, Vec<f64>, f64)> = vec![
        (0, vec![1.0], 10.2),
        (0, vec![2.0], 12.1),
        (0, vec![3.0], 14.3),
        (0, vec![4.0], 16.0),
        (1, vec![1.5], 15.1),
        (1, vec![2.5], 17.4),
        (1, vec![3.5], 19.2),
        (1, vec![4.5], 21.5),
    ];
    let make_obs = |scale: f64| AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("Group"),
        group_levels: vec![String::from("Ctrl"), String::from("Trt")],
        covariate_names: vec![String::from("X")],
        rows: base_rows.iter().map(|(g, xs, y)| (*g, xs.iter().map(|&x| x * scale).collect(), *y)).collect(),
        omitted_rows: 0,
    };
    let mult = MultiplicitySpec::default();
    let base = fit_general_ancova(&make_obs(1.0), SumOfSquaresType::TypeIII, true, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
    for &scale in &[1e-160_f64, 1e160_f64] {
        let got = fit_general_ancova(&make_obs(scale), SumOfSquaresType::TypeIII, true, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!((got.group_term.f_statistic - base.group_term.f_statistic).abs() <= 1e-10 * base.group_term.f_statistic.max(1.0));
        assert!((got.group_term.p_value - base.group_term.p_value).abs() <= 1e-10);
        assert!((got.r_squared - base.r_squared).abs() <= 1e-11);
        assert!((got.adjusted_means[0].adjusted_mean - base.adjusted_means[0].adjusted_mean).abs() <= 1e-10);
        assert!((got.adjusted_means[1].adjusted_mean - base.adjusted_means[1].adjusted_mean).abs() <= 1e-10);
        let expected_slope = base.covariate_slopes[0].estimate / scale;
        assert!((got.covariate_slopes[0].estimate - expected_slope).abs() <= 1e-10 * expected_slope.abs());
    }
}

#[test]
fn fit_general_ancova_rejects_collinear_covariates_and_preserves_dunnett_at_extreme_y_scale() {
    use super::{AncovaObservations, fit_general_ancova};
    use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, SumOfSquaresType};
    use curvebook_math::{ConfidenceLevel, MathError};
    use curvebook_stats_core::error::StatsError;

    // 1. Collinear covariate (X2 = 2 * X1) must still fail cleanly with SingularMatrix via single QR pass.
    let collinear = AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("Group"),
        group_levels: vec![String::from("A"), String::from("B")],
        covariate_names: vec![String::from("X1"), String::from("X2")],
        rows: vec![
            (0, vec![1.0, 2.0], 5.0),
            (0, vec![2.0, 4.0], 7.1),
            (0, vec![3.0, 6.0], 8.9),
            (1, vec![1.5, 3.0], 8.2),
            (1, vec![2.5, 5.0], 10.0),
            (1, vec![3.5, 7.0], 12.1),
        ],
        omitted_rows: 0,
    };
    let err = fit_general_ancova(&collinear, SumOfSquaresType::TypeIII, false, &MultiplicitySpec::default(), ConfidenceLevel::DEFAULT_95)
        .expect_err("collinear ANCOVA covariates must return SingularMatrix");
    assert!(matches!(err, StatsError::Math(MathError::SingularMatrix { rank: 3, expected_rank: 4 })), "got {err:?}");

    // 2. Three-group Dunnett post-hoc stays scale-invariant and uses exact loadings (not SMM fallback) at extreme Y scale.
    let base_rows = vec![
        (0, vec![1.0], 10.0),
        (0, vec![2.0], 12.1),
        (0, vec![3.0], 13.8),
        (0, vec![4.0], 16.2),
        (1, vec![1.2], 14.5),
        (1, vec![2.2], 16.4),
        (1, vec![3.2], 18.7),
        (1, vec![4.2], 20.5),
        (2, vec![0.8], 18.0),
        (2, vec![1.8], 20.3),
        (2, vec![2.8], 22.1),
        (2, vec![3.8], 24.4),
    ];
    let make_obs = |y_scale: f64| AncovaObservations {
        response_name: String::from("Y"),
        group_name: String::from("Group"),
        group_levels: vec![String::from("Ctrl"), String::from("Low"), String::from("High")],
        covariate_names: vec![String::from("X")],
        rows: base_rows.iter().map(|(g, xs, y)| (*g, xs.clone(), y * y_scale)).collect(),
        omitted_rows: 0,
    };
    let mult = MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() };
    let base = fit_general_ancova(&make_obs(1.0), SumOfSquaresType::TypeIII, false, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(base.pairwise_note.is_none(), "expected exact Dunnett loadings without fallback note: {:?}", base.pairwise_note);
    for &y_scale in &[1e-120_f64, 1e120_f64] {
        let got = fit_general_ancova(&make_obs(y_scale), SumOfSquaresType::TypeIII, false, &mult, ConfidenceLevel::DEFAULT_95).unwrap();
        assert!(got.pairwise_note.is_none(), "scale={y_scale:e}: unexpected fallback note {:?}", got.pairwise_note);
        assert_eq!(got.pairwise_comparisons.len(), base.pairwise_comparisons.len());
        for (a, b) in got.pairwise_comparisons.iter().zip(base.pairwise_comparisons.iter()) {
            assert!((a.adjusted_p_or_q - b.adjusted_p_or_q).abs() < 1e-10, "scale={y_scale:e}: {} vs {}", a.adjusted_p_or_q, b.adjusted_p_or_q);
        }
    }
}
