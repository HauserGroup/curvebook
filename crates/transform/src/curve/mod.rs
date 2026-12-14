//! Curve calculus: Area Under the Curve (AUC) with peak detection and SE propagation,
//! Savitzky-Golay / moving-average / LOWESS smoothing, differentiation, and integration.
//!
//! References (D1 citation pass 2026-11-18; Savitzky–Golay sources are cited inline):
//! - Yeh, K. C., & Kwan, K. C. (1978). A comparison of numerical integrating algorithms by
//!   trapezoidal, Lagrange, and spline approximation. *Journal of Pharmacokinetics and
//!   Biopharmaceutics*, 6(1), 79-98. `doi:10.1007/bf01066064`.
//! - Bailer, A. J. (1988). Testing for the equality of area under the curves when using destructive
//!   measurement techniques. *Journal of Pharmacokinetics and Biopharmaceutics*, 16(3), 303-309.
//!   `doi:10.1007/bf01062139`.
//! - Cleveland, W. S. (1979). Robust locally weighted regression and smoothing scatterplots.
//!   *Journal of the American Statistical Association*, 74(368), 829-836.
//!   `doi:10.1080/01621459.1979.10481038`.

mod auc;
mod calculus;
mod smooth;

pub use auc::{
    AucOptions, AucResult, AucWindowOptions, PeakSummary, WindowedAucResult, compute_auc, compute_auc_with_se, compute_sheet_auc,
    compute_windowed_auc, execute_area_under_curve,
};
pub use calculus::{
    CurveSheetOp, DerivativeOrder, apply_curve_calculus_to_sheet, apply_curve_calculus_to_sheet_cancellable, differentiate_xy,
    execute_curve_calculus, execute_curve_calculus_cancellable, integrate_xy,
};
pub use smooth::{
    MAX_SAVITZKY_GOLAY_WINDOW, SmoothMethod, savitzky_golay_derivative, savitzky_golay_derivative_cancellable, smooth_xy, smooth_xy_cancellable,
};

use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::TransformError;

#[derive(Debug, Clone, Copy)]
pub(super) struct CurvePoint {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) se: Option<f64>,
}

pub(super) fn prepare_sorted_points(raw: &[(f64, f64, Option<f64>)]) -> Result<Vec<CurvePoint>, TransformError> {
    let mut pts = Vec::with_capacity(raw.len());
    for &(x, y, se) in raw {
        if !x.is_finite() || !y.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("curve calculus inputs must be finite") });
        }
        if let Some(s) = se
            && (!s.is_finite() || s < 0.0)
        {
            return Err(TransformError::InvalidInput { message: String::from("curve SE inputs must be finite and >= 0") });
        }
        pts.push(CurvePoint { x, y, se });
    }
    pts.sort_by(|a, b| a.x.total_cmp(&b.x));
    Ok(pts)
}

pub(super) fn check_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), TransformError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(TransformError::Cancelled);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use curvebook_doc::SplineLowessSpec;

    use super::{AucOptions, DerivativeOrder, SmoothMethod, compute_auc, differentiate_xy, smooth_xy};
    use crate::error::TransformError;
    use crate::test_helpers as th;

    #[test]
    fn aud_04_04_and_19_curve_lowess_no_collapse_and_caps_robustness_iters() {
        for (pts, method) in [
            (&[][..], SmoothMethod::Lowess { span: 0.5, robustness_iters: SplineLowessSpec::MAX_LOWESS_ROBUSTNESS_ITERS + 1 }),
            (&[(0.0, 1.0), (1.0, 2.0)][..], SmoothMethod::Lowess { span: 0.5, robustness_iters: usize::MAX }),
            (&[][..], SmoothMethod::MovingAverage { window: 0 }),
        ] {
            assert!(matches!(smooth_xy(pts, method), Err(TransformError::InvalidSpec { .. })));
        }
        let mut peak_pts: Vec<(f64, f64)> = (0..21).map(|i| (i as f64, 50.0)).collect();
        (peak_pts[10].1, peak_pts[11].1) = (200.0, 200.0);
        for &(x, y) in &smooth_xy(&peak_pts, SmoothMethod::Lowess { span: 0.15, robustness_iters: 3 }).unwrap() {
            assert!(y.is_finite() && y >= 49.0, "collapsed at x={x}: {y}");
        }
    }

    #[test]
    fn aud_04_41_shifted_lagrange_derivative_scaled_auc_crossing_and_zero_area_filter() {
        let (x0, x1, x2) = (1e9_f64, 1e9 + 0.001, 1e9 + 0.002);
        let x_offset = [(x0, 0.0), (x1, (x1 - x0).powi(2)), (x2, (x2 - x0).powi(2))];
        th::assert_close(differentiate_xy(&x_offset, DerivativeOrder::First).unwrap()[1].1, 2.0 * (x1 - x0), 1e-12);
        th::assert_close(differentiate_xy(&x_offset, DerivativeOrder::Second).unwrap()[1].1, 2.0, 1e-10);

        let (xb1, xb2) = (x0 + 0.3, x0 + 0.6);
        let y_base = [(x0, 1e12), (xb1, 1e12 + (xb1 - x0).powi(2)), (xb2, 1e12 + (xb2 - x0).powi(2))];
        th::assert_close(differentiate_xy(&y_base, DerivativeOrder::Second).unwrap()[1].1, 2.0, 1e-3);

        let dx = 1e-162_f64;
        for &(_, v) in &differentiate_xy(&[(0.0, 0.0), (dx, dx), (2.0 * dx, 2.0 * dx)], DerivativeOrder::First).unwrap() {
            th::assert_close(v, 1.0, 1e-12);
        }

        let auc_ext = compute_auc(&[(0.0, 1e308), (2.0, -1e308)], &AucOptions::default()).unwrap();
        assert_eq!(auc_ext.peaks.len(), 1);
        th::assert_close(auc_ext.peaks[0].end_x, 1.0, 1e-12);

        let tiny_peak = [(0.0, 0.0), (1e-200, 1e-200), (2e-200, 0.0)];
        assert!(compute_auc(&tiny_peak, &AucOptions { min_area_fraction: 0.1, ..AucOptions::default() }).unwrap().peaks.is_empty());
        assert_eq!(compute_auc(&tiny_peak, &AucOptions::default()).unwrap().peaks.len(), 1);
        assert!((smooth_xy(&[(0.0, 1e308), (1.0, 1e308)], SmoothMethod::MovingAverage { window: 2 }).unwrap()[0].1 - 1e308).abs() <= 1e295);
    }

    #[test]
    fn parametric_auc_propagates_malformed_summary_row_error() {
        // CB-379: negative SD in MeanSdN must return SummaryPoint error rather than silently skipping.
        let sheet = th::xy_sheet(
            "auc-bad-sd",
            curvebook_doc::SubcolumnMode::MeanSdN,
            &[0.0, 1.0, 2.0],
            &[vec![th::nums(&[1.0, 0.1, 3.0]), th::nums(&[2.0, -0.5, 3.0]), th::nums(&[3.0, 0.1, 3.0])]],
        );
        let res = super::compute_sheet_auc(&sheet, 0, &AucOptions::default());
        assert!(matches!(res, Err(TransformError::SummaryPoint(_))), "expected SummaryPoint error, got {res:?}");
    }

    #[test]
    fn cumulative_integral_supports_duplicate_x_and_signed_zero() {
        // CB-380: duplicate X rows (including -0.0 and +0.0) retain 1:1 row alignment on Integrate.
        let sheet = th::xy_sheet(
            "int-dup-x",
            curvebook_doc::SubcolumnMode::Single,
            &[-0.0, 0.0, 1.0, 1.0, 2.0],
            &[vec![th::nums(&[2.0]), th::nums(&[4.0]), th::nums(&[6.0]), th::nums(&[8.0]), th::nums(&[10.0])]],
        );
        let out = super::apply_curve_calculus_to_sheet(&sheet, super::CurveSheetOp::Integrate { baseline: 0.0 }).unwrap();
        let xy = th::as_xy(&out);
        assert_eq!(xy.row_count(), 5);
        // Collapsed knots: (0.0, 3.0), (1.0, 7.0), (2.0, 10.0) -> cumulative areas: 0.0, 5.0, 13.5.
        let ys: Vec<f64> = (0..5).map(|r| th::num(&xy.data_sets[0].cells[r][0])).collect();
        for (got, exp) in ys.into_iter().zip([0.0, 0.0, 5.0, 5.0, 13.5]) {
            th::assert_close(got, exp, 1e-12);
        }
    }

    #[test]
    fn moving_average_swag_matches_oracle_on_outliers_extreme_scale_and_cancellation() {
        // CB-420: O(n) SWAG matches sum::mean oracle on outlier-spiked & 1e308 series and polls cancellation.
        let mut pts = Vec::with_capacity(64);
        for i in 0..64 {
            let y = match i {
                5 => 1e16,
                20 => -1e16,
                _ => (i as f64) * 0.25 + 1.0,
            };
            pts.push((i as f64, y));
        }
        let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
        for w in [1_usize, 5, 16, 64, usize::MAX] {
            let got = smooth_xy(&pts, SmoothMethod::MovingAverage { window: w }).unwrap();
            let hl = (w - 1) / 2;
            let hr = w / 2;
            for (i, &(_, y_got)) in got.iter().enumerate() {
                let s = i.saturating_sub(hl);
                let e = i.saturating_add(hr).saturating_add(1).min(ys.len());
                let exp = curvebook_math::sum::mean(&ys[s..e]).unwrap();
                let tol = 1e-12 * exp.abs().max(1.0);
                assert!((y_got - exp).abs() <= tol, "w={w} i={i}: got={y_got} exp={exp}");
            }
        }
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        let err = super::smooth_xy_cancellable(&pts, SmoothMethod::MovingAverage { window: 15 }, Some(&cancelled));
        assert!(matches!(err, Err(TransformError::Cancelled)));
    }

    #[test]
    fn moving_average_preserves_small_windows_alongside_extreme_spikes() {
        // CB-610: a single extreme spike (> 1e150) must not flush or degrade unrelated small windows,
        // while windows containing overflowing spikes (e.g. [1e308, 1e308]) remain finite and exact.
        let pts = vec![(0.0, 1e308), (1.0, 1e308), (2.0, 1e-20), (3.0, 1e-20), (4.0, 1e-20), (5.0, 1e-200), (6.0, 1e-200), (7.0, 1e-200)];
        let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
        let got = smooth_xy(&pts, SmoothMethod::MovingAverage { window: 3 }).unwrap();
        for (i, &(_, y_got)) in got.iter().enumerate() {
            let s = i.saturating_sub(1);
            let e = (i + 2).min(ys.len());
            let exp = curvebook_math::sum::mean(&ys[s..e]).unwrap();
            assert!(y_got.is_finite(), "i={i}: non-finite {y_got}");
            let rel_err = if exp == 0.0 { y_got.abs() } else { (y_got - exp).abs() / exp.abs() };
            assert!(rel_err <= 1e-12, "i={i}: got={y_got:e} exp={exp:e} rel_err={rel_err:e}");
        }
        // Specifically verify the unrelated tiny windows did not flush to 0.0.
        assert!((got[3].1 - 1e-20).abs() <= 1e-32, "got[3]={:e}", got[3].1);
        assert!((got[6].1 - 1e-200).abs() <= 1e-212, "got[6]={:e}", got[6].1);
    }
}
