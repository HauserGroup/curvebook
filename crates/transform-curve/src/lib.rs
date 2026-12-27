//! Curve calculus (Area Under the Curve, Savitzky–Golay / moving-average / LOWESS smoothing,
//! differentiation, integration) and model-free XY curve fitting (natural cubic spline, Akima
//! subspline, Reinsch smoothing spline, Cleveland LOWESS, point-to-point) for CurveBook.
//!
//! Layer L2 domain crate. Governing spec: `docs/implementation/data-tables-and-transforms.md` and
//! `docs/implementation/curve-fitting-implementation.md` (§6.1).
//!
//! # Example
//!
//! ```
//! use curvebook_transform_curve::{AucOptions, compute_auc};
//!
//! // Concentration-time profile over t = 0..4 h above baseline 0.0:
//! let profile = [(0.0, 0.0), (1.0, 4.0), (2.0, 6.0), (4.0, 2.0)];
//! let auc = compute_auc(&profile, &AucOptions::default()).expect("sorted finite curve");
//!
//! assert!((auc.net_area - 15.0).abs() < 1e-12);
//! assert_eq!(auc.peaks.len(), 1);
//! assert_eq!(auc.peaks[0].peak_x, 2.0);
//! assert_eq!(auc.peaks[0].peak_y, 6.0);
//! assert!((auc.peaks[0].area - 15.0).abs() < 1e-12);
//! ```
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod curve;
pub mod spline;

pub use curve::{
    AucOptions, AucResult, AucWindowOptions, CurveSheetOp, DerivativeOrder, MAX_SAVITZKY_GOLAY_WINDOW, PeakSummary, SmoothMethod, WindowedAucResult,
    apply_curve_calculus_to_sheet, apply_curve_calculus_to_sheet_cancellable, compute_auc, compute_auc_with_se, compute_sheet_auc,
    compute_windowed_auc, differentiate_xy, execute_area_under_curve, execute_curve_calculus, execute_curve_calculus_cancellable, integrate_xy,
    savitzky_golay_derivative, savitzky_golay_derivative_cancellable, smooth_xy, smooth_xy_cancellable,
};
pub use curvebook_transform_core::{TransformContext, TransformError};
pub use spline::{
    CubicPiece, FittedCurveModel, SmoothingSplineFit, execute_spline_lowess, execute_spline_lowess_cancellable, fit_akima_subspline,
    fit_lowess_curve, fit_natural_cubic_spline, fit_point_to_point, fit_smoothing_spline, sample_curve,
};

#[cfg(test)]
pub(crate) mod test_helpers {
    use curvebook_doc::{Cell, DataSheet, SubcolumnMode, TableArchetype, XyTable};

    pub(crate) fn as_xy(s: &DataSheet) -> &XyTable {
        let TableArchetype::Xy(t) = &s.archetype else { panic!("expected Xy") };
        t
    }
    pub(crate) fn num(c: &Cell) -> f64 {
        c.active_number().unwrap()
    }
    pub(crate) fn nums(vs: &[f64]) -> Vec<Cell> {
        vs.iter().copied().map(Cell::number).collect()
    }
    pub(crate) fn xy_sheet(id: &str, mode: SubcolumnMode, xs: &[f64], cols: &[Vec<Vec<Cell>>]) -> DataSheet {
        let mut t = XyTable::new(mode, cols.len(), xs.len()).unwrap();
        for (r, &x) in xs.iter().enumerate() {
            t.set_x_cell(r, Cell::number(x)).unwrap();
        }
        for (c, col) in cols.iter().enumerate() {
            t.data_sets[c].cells = col.clone().into();
        }
        DataSheet::new(id, id, TableArchetype::Xy(t)).unwrap()
    }
    pub(crate) fn assert_close(actual: f64, expected: f64, tol: f64) {
        assert!((actual - expected).abs() < tol, "expected {expected} ± {tol}, got {actual}");
    }
}
