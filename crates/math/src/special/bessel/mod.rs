//! Integer-order, exponentially scaled, real/fractional-order, and spherical Bessel functions in
//! pure IEEE-754 `f64` (NIST DLMF Chapter 10).
//!
//! - [`integer`]: integer-order `J_n`, `Y_n`, `I_n`, `K_n` plus exponentially scaled
//!   `e^{-|x|} I_n(x)` ([`bessel_i_scaled`]) and `e^x K_n(x)` ([`bessel_k_scaled`]).
//! - [`real_order`]: real/fractional-order `J_nu`, `Y_nu`, `I_nu`, `K_nu`, `e^{-|x|} I_nu(x)`,
//!   and `e^x K_nu(x)` via Steed's CF1/CF2, Temme's small-argument series, exact Wronskian
//!   normalization, negative-order reflection, and Hankel large-argument asymptotics.
//! - [`spherical`]: spherical Bessel functions `j_n`, `y_n`, `i_n`, `k_n` (DLMF §10.47, §10.49,
//!   §10.51, §10.53).
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 10 (Bessel Functions),
//!   `https://dlmf.nist.gov/10`, §10.2, §10.5, §10.17, §10.25, §10.27, §10.28, §10.32, §10.40,
//!   §10.47, §10.49, §10.51, §10.53.
//! - Temme, N. M. (1975). On the numerical evaluation of the modified Bessel function of the third
//!   kind. *Journal of Computational Physics*, 19(3), 324–337.
//! - Temme, N. M. (1976). On the numerical evaluation of the ordinary Bessel function of the second
//!   kind. *Journal of Computational Physics*, 21(3), 343–350.
//! - Thompson, I. J., & Barnett, A. R. (1986). Coulomb and Bessel functions of complex arguments
//!   and order. *Journal of Computational Physics*, 64(2), 490–509.
//! - Abramowitz, M., & Stegun, I. A. (1964). *Handbook of Mathematical Functions* (Ch. 9–10).
//!   National Bureau of Standards.
//! - Press, W. H., Teukolsky, S. A., Vetterling, W. T., & Flannery, B. P. (2007).
//!   *Numerical Recipes: The Art of Scientific Computing* (3rd ed., §6.5, §6.7). Cambridge
//!   University Press.
//! - Trefethen, L. N., & Weideman, J. A. C. (2014). The exponentially convergent trapezoidal rule.
//!   *SIAM Review*, 56(3), 385–458. `doi:10.1137/130932132`.

mod integer;
mod real_order;
mod spherical;

#[cfg(test)]
mod tests;

pub use integer::{bessel_i, bessel_i_scaled, bessel_j, bessel_k, bessel_k_scaled, bessel_y};
pub use real_order::{bessel_i_nu, bessel_i_nu_scaled, bessel_j_nu, bessel_k_nu, bessel_k_nu_scaled, bessel_y_nu};
pub use spherical::{spherical_bessel_i, spherical_bessel_j, spherical_bessel_k, spherical_bessel_y};
