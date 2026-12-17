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
