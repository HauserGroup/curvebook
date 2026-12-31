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
mod auc_per_subject;
mod auc_ties;
mod calculus;
mod smooth;

pub(crate) use auc::format_compact_f64;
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

use curvebook_doc::result_builder::{is_ignored_non_numeric_cell, record_omitted_row_reason};
use curvebook_doc::{Cell, ObservationAccounting, ObservationAccountingKind, SummarizedPoint, XColumnMode, XyTable};
use curvebook_math::sum;
use curvebook_transform_core::TransformError;

/// Pool tied parametric `(mean, sd, n)` points at the same *X* using scale-invariant sum-of-squares
/// so neither `1e-160` nor `1e160`/`1e308` underflows or overflows.
pub(super) fn pool_parametric_auc_group(group: &[(f64, SummarizedPoint)]) -> (f64, Option<f64>) {
    let mut n_acc = sum::NeumaierSum::new();
    let mut max_abs_mean = 0.0_f64;
    let mut max_sd = 0.0_f64;
    for &(_, pt) in group {
        n_acc.add(pt.n);
        max_abs_mean = max_abs_mean.max(pt.mean.abs());
        max_sd = max_sd.max(pt.sd.abs());
    }
    let n_tot = n_acc.total();
    let mean_p = if max_abs_mean == 0.0 {
        0.0
    } else {
        let mut wmean_acc = sum::NeumaierSum::new();
        for &(_, pt) in group {
            wmean_acc.add((pt.n / n_tot) * (pt.mean / max_abs_mean));
        }
        max_abs_mean * wmean_acc.total()
    };
    let se = if n_tot >= 2.0 {
        let df = n_tot - 1.0;
        let diff_ovf = group.iter().any(|&(_, pt)| !(pt.mean - mean_p).is_finite());
        let max_d = if diff_ovf { max_abs_mean } else { group.iter().map(|&(_, pt)| (pt.mean - mean_p).abs()).fold(0.0_f64, f64::max) };
        let scale = max_sd.max(max_d);
        if scale == 0.0 {
            Some(0.0)
        } else if !scale.is_finite() {
            Some(scale)
        } else {
            let mut acc = sum::NeumaierSum::new();
            for &(_, pt) in group {
                let sd_s = pt.sd / scale;
                let d_s = if diff_ovf { pt.mean / scale - mean_p / scale } else { (pt.mean - mean_p) / scale };
                acc.add((pt.df_within / df) * (sd_s * sd_s));
                acc.add((pt.n / df) * (d_s * d_s));
            }
            Some(scale * (acc.total().max(0.0) / n_tot).sqrt())
        }
    } else {
        None
    };
    (mean_p, se)
}

fn collect_xy_x_audits(xy: &XyTable, accounting: &mut ObservationAccounting) -> Vec<(bool, bool, bool)> {
    let is_gen_seq = matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. });
    let n_rows = xy.row_count();
    let mut x_audits = Vec::with_capacity(n_rows);
    for row in 0..n_rows {
        let audit = xy.x_cell_audit_at(row);
        if is_gen_seq {
            if audit.0 {
                accounting.excluded_cells += 1;
            }
        } else if let Some(subs) = xy.x_cells.get(row) {
            for c in subs {
                if c.excluded {
                    accounting.excluded_cells += 1;
                } else if is_ignored_non_numeric_cell(c) {
                    accounting.ignored_non_numeric_cells += 1;
                }
            }
        }
        x_audits.push(audit);
    }
    x_audits
}

fn x_is_in_window(x: f64, x_window: Option<(Option<f64>, Option<f64>)>) -> bool {
    match x_window {
        Some((min_opt, max_opt)) => !min_opt.is_some_and(|lo| x < lo) && !max_opt.is_some_and(|hi| x > hi),
        None => true,
    }
}

#[derive(Clone, Copy)]
struct XyReplicateAccountingOpts {
    x_window: Option<(Option<f64>, Option<f64>)>,
    col_analyzed: bool,
    allow_blank_unknowns: bool,
}

fn account_xy_replicate_subcells(
    subcells: &[Cell],
    x_opt: Option<f64>,
    x_audit: (bool, bool, bool),
    opts: XyReplicateAccountingOpts,
    accounting: &mut ObservationAccounting,
    counted_analyzed: &mut usize,
) {
    let (x_excl, x_non_num, x_has_entry) = x_audit;
    for cell in subcells {
        if cell.excluded {
            record_omitted_row_reason(accounting, true, false, false);
        } else if is_ignored_non_numeric_cell(cell) {
            record_omitted_row_reason(accounting, x_excl, true, false);
        } else if cell.active_number().is_some() {
            if let Some(x) = x_opt {
                if !x_is_in_window(x, opts.x_window) {
                    accounting.omitted_out_of_range += 1;
                } else if opts.col_analyzed {
                    *counted_analyzed += 1;
                }
            } else if x_has_entry || !opts.allow_blank_unknowns {
                record_omitted_row_reason(accounting, x_excl, x_non_num, false);
            }
        }
    }
}

/// Compute structured [`ObservationAccounting`] for an XY curve analysis.
///
/// When `analyzed_override` is `None`, counts active replicate observations (or active summary rows
/// for pre-summarized Y modes) with a finite X inside `x_window` across `analyzed_cols` (defaulting
/// to `active_cols`), and records active observations outside `x_window` as `omitted_out_of_range`
/// (`CB-1549`).
pub(crate) fn compute_xy_observation_accounting(
    xy: &XyTable,
    active_cols: &[usize],
    analyzed_override: Option<usize>,
    analyzed_cols: Option<&[usize]>,
    x_window: Option<(Option<f64>, Option<f64>)>,
    allow_blank_unknowns: bool,
) -> ObservationAccounting {
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Regression, analyzed_override.unwrap_or(0));
    let mut counted_analyzed = 0_usize;
    let is_gen_seq = matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. });
    let n_rows = xy.row_count();
    let x_audits = collect_xy_x_audits(xy, &mut accounting);

    let mut row_had_any_y_entry = vec![false; n_rows];
    let is_pre_sum = xy.y_subcolumn_mode.is_pre_summarized();
    let is_parametric_sum = xy.y_subcolumn_mode.supports_parametric_moments();
    for &ds_idx in active_cols {
        let Some(ds) = xy.data_sets.get(ds_idx) else {
            continue;
        };
        let col_analyzed = analyzed_cols.is_none_or(|cols| cols.contains(&ds_idx));
        for row in 0..n_rows {
            let subcells = ds.cells.get(row).map_or(&[][..], Vec::as_slice);
            let y_excl = subcells.iter().filter(|c| c.excluded).count();
            let y_non_num = subcells.iter().filter(|c| is_ignored_non_numeric_cell(c)).count();
            let y_has_entry = subcells.iter().any(|c| c.excluded || !c.is_empty());
            if y_has_entry && let Some(flag) = row_had_any_y_entry.get_mut(row) {
                *flag = true;
            }
            accounting.excluded_cells += y_excl;
            accounting.ignored_non_numeric_cells += y_non_num;

            let x_audit = x_audits.get(row).copied().unwrap_or((false, false, false));
            let x_opt = xy.x_summary_at(row).ok().flatten().filter(|v| v.is_finite());
            if is_pre_sum {
                let (x_excl, x_non_num, x_has_entry) = x_audit;
                let y_ok = if is_parametric_sum {
                    xy.summarized_y_point(row, ds_idx).ok().flatten().is_some_and(|pt| pt.mean.is_finite() && pt.n.is_finite() && pt.n > 0.0)
                } else {
                    subcells.first().and_then(Cell::active_number).is_some()
                };
                if let Some(x) = x_opt
                    && y_ok
                {
                    if !x_is_in_window(x, x_window) {
                        accounting.omitted_out_of_range += 1;
                    } else if col_analyzed {
                        counted_analyzed += 1;
                    }
                } else if y_has_entry && !(x_opt.is_none() && !x_has_entry && y_ok && allow_blank_unknowns) {
                    record_omitted_row_reason(&mut accounting, x_excl || y_excl > 0, x_non_num || y_non_num > 0, false);
                }
            } else {
                account_xy_replicate_subcells(
                    subcells,
                    x_opt,
                    x_audit,
                    XyReplicateAccountingOpts { x_window, col_analyzed, allow_blank_unknowns },
                    &mut accounting,
                    &mut counted_analyzed,
                );
            }
        }
    }

    if !is_gen_seq {
        for (row, &had_y) in row_had_any_y_entry.iter().enumerate() {
            let (x_excl, x_non_num, x_has_entry) = x_audits.get(row).copied().unwrap_or((false, false, false));
            if !had_y && x_has_entry && (x_excl || x_non_num || !allow_blank_unknowns) {
                record_omitted_row_reason(&mut accounting, x_excl, x_non_num, false);
            }
        }
    }
    if analyzed_override.is_none() {
        accounting.analyzed = counted_analyzed;
    }
    accounting
}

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

#[cfg(test)]
mod tests {
    use curvebook_doc::SplineLowessSpec;

    use super::{AucOptions, DerivativeOrder, SmoothMethod, compute_auc, differentiate_xy, smooth_xy};
    use crate::test_helpers as th;
    use curvebook_transform_core::TransformError;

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

    #[test]
    fn second_derivative_rejects_two_points_and_auc_suppresses_ulp_baseline_dust() {
        let two_pts = [(0.0, 1.0), (1.0, 3.0)];
        assert!(differentiate_xy(&two_pts, DerivativeOrder::First).is_ok());
        let err = differentiate_xy(&two_pts, DerivativeOrder::Second);
        assert!(matches!(err, Err(TransformError::InvalidInput { .. })), "expected InvalidInput for 2nd deriv on n=2, got {err:?}");

        // 1-ULP floating-point dust above baseline (0.1 + 0.2 vs 0.3) must not create phantom peaks.
        let dusty = [(0.0, 0.3), (1.0, 0.1 + 0.2), (2.0, 0.3), (3.0, 0.1 + 0.2), (4.0, 0.3)];
        let res = compute_auc(&dusty, &AucOptions { baseline: 0.3, ..AucOptions::default() }).unwrap();
        assert!(res.peaks.is_empty(), "expected 0 phantom peaks on ULP dust, got {:?}", res.peaks);
        assert_eq!(res.total_area, 0.0);

        // Genuine nanomolar peak above baseline = 0.0 must still be preserved.
        let real = [(0.0, 0.0), (1.0, 1e-12), (2.0, 0.0)];
        let real_res = compute_auc(&real, &AucOptions { baseline: 0.0, ..AucOptions::default() }).unwrap();
        assert_eq!(real_res.peaks.len(), 1);
        th::assert_close(real_res.total_area, 1e-12, 1e-24);
    }

    #[test]
    fn per_subject_auc_omits_zero_width_ci_on_identical_subject_curves() {
        use curvebook_doc::{AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, AucReplicateMode, ResultCell, SubcolumnMode};

        let sheet = th::xy_sheet(
            "auc-ps-const",
            SubcolumnMode::RawReplicates(3),
            &[0.0, 1.0, 2.0, 3.0],
            &[vec![th::nums(&[5.0, 5.0, 5.0]), th::nums(&[5.0, 5.0, 5.0]), th::nums(&[5.0, 5.0, 5.0]), th::nums(&[5.0, 5.0, 5.0])]],
        );
        let mut spec = AreaUnderCurveSpec::default();
        spec.set_replicate_mode(AucReplicateMode::PerSubject);
        let analysis = AnalysisSpec::new("an-auc-ps", sheet.id.clone(), AnalysisKind::AreaUnderCurve(spec.clone())).unwrap();
        let res = super::execute_area_under_curve(&sheet, &analysis, &spec).unwrap();
        let summary = &res.tabs[0];
        assert_eq!(summary.rows[0][0], ResultCell::Number { value: 15.0, prefix: None, units: None });
        assert_eq!(summary.rows[0][1], ResultCell::Empty, "identical subject AUCs must omit zero-width Student-t CI");
        assert!(summary.footnotes.iter().any(|f| f.contains("zero between-subject AUC variance")), "{:?}", summary.footnotes);
    }
}
