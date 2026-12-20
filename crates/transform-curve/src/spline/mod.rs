//! Model-free XY curve fitting: Natural Cubic Spline, Akima Subspline, Reinsch Smoothing Spline,
//! Cleveland LOWESS, dense data-space Point-to-Point resampling, and nonparametric standard-curve
//! unknown interpolation (`docs/implementation/curve-fitting-implementation.md` §6.1).
//!
//! References:
//! - de Boor, C. (1978). *A Practical Guide to Splines*. Applied Mathematical Sciences, Vol. 27,
//!   Springer-Verlag. `doi:10.1007/978-1-4612-6333-3`.
//! - Akima, H. (1970). A new method of interpolation and smooth curve fitting based on local
//!   procedures. *Journal of the ACM*, 17(4), 589-602. `doi:10.1145/321607.321609`.
//! - Reinsch, C. H. (1967). Smoothing by spline functions. *Numerische Mathematik*, 10(3),
//!   177-183. `doi:10.1007/bf02162161`.
//! - Hutchinson, M. F., & de Hoog, F. R. (1985). Smoothing noisy data with spline functions.
//!   *Numerische Mathematik*, 47(1), 99-106. `doi:10.1007/bf01389878`.
//! - Cleveland, W. S. (1979). Robust locally weighted regression and smoothing scatterplots.
//!   *Journal of the American Statistical Association*, 74(368), 829-836.
//!   `doi:10.1080/01621459.1979.10481038`.
//! - Brent, R. P. (1973). *Algorithms for Minimization without Derivatives*. Prentice-Hall.

mod akima_cubic;
mod execute;
mod lowess;
mod reinsch;
mod types;

pub use akima_cubic::{fit_akima_subspline, fit_natural_cubic_spline, fit_point_to_point};
pub use execute::{execute_spline_lowess, execute_spline_lowess_cancellable, sample_curve};
pub use lowess::fit_lowess_curve;
pub(crate) use lowess::fit_lowess_sorted_values;
#[cfg(test)]
use lowess::update_bisquare_weights;
pub use reinsch::fit_smoothing_spline;
pub use types::{CubicPiece, FittedCurveModel, SmoothingSplineFit};

#[cfg(test)]
#[path = "../spline_tests.rs"]
mod tests;
