//! Special mathematical functions for biostatistics and nonlinear curve fitting following the
//! NIST Digital Library of Mathematical Functions (<https://dlmf.nist.gov/>):
//! `ln_gamma`, `ln_gamma_sign`, `gamma`, `ln_beta`, `beta`, `digamma`, `trigamma`, `polygamma`,
//! `factorial`, `pochhammer`, `ln_factorial`, `ln_choose`, `erf`, `erfc`, `erfcx`, `erf_inv`,
//! `erfc_inv`, Faddeeva `faddeeva_w`, normalized `voigt_profile`, Dawson's integral `dawson`,
//! `erfi`, regularized incomplete gamma (`igamma`/`P`, `igammac`/`Q`, `ln_P`, `ln_Q`, inverses),
//! regularized incomplete beta (`ibeta`/`I_x(a, b)`, two-component `reg_beta_xy`,
//! `ln_reg_beta_xy`, inverses), integer-order, exponentially scaled, real-order, and spherical
//! Bessel functions (`bessel_j`, `bessel_y`, `bessel_i`, `bessel_k`, `bessel_i_scaled`,
//! `bessel_k_scaled`, `bessel_j_nu`, `bessel_y_nu`, `bessel_i_nu`, `bessel_k_nu`,
//! `bessel_i_nu_scaled`, `bessel_k_nu_scaled`, `spherical_bessel_j`, `spherical_bessel_y`,
//! `spherical_bessel_i`, `spherical_bessel_k`), exponential and trigonometric integrals
//! (`expint_e1`, `expint_e1_scaled`, `expint_ei`, `expint_en`, `expint_en_scaled`,
//! `sine_integral`, `cosine_integral`), hypergeometric functions (`hyp1f1`, `confluent_u`,
//! `hyp2f1`), classical orthogonal polynomials (`legendre_p`, `legendre_p_and_deriv`,
//! `chebyshev_t`, `chebyshev_u`, `clenshaw_chebyshev`, `laguerre_l`, `hermite_h`, `hermite_he`),
//! and Lambert *W* real branches (`lambert_w0`, `lambert_wm1`, `lambert_w0_branch_offset`,
//! `lambert_wm1_branch_offset`).

pub mod bessel;
pub(crate) mod dd;
pub mod erf;
pub mod expint;
pub mod faddeeva;
pub mod gamma;
pub mod hypergeom;
pub mod inc_beta;
pub mod inc_gamma;
pub mod lambert_w;
pub mod orthogonal;
pub mod work_budget;

pub use bessel::{
    bessel_i, bessel_i_nu, bessel_i_nu_scaled, bessel_i_scaled, bessel_j, bessel_j_nu, bessel_k, bessel_k_nu, bessel_k_nu_scaled, bessel_k_scaled,
    bessel_y, bessel_y_nu, spherical_bessel_i, spherical_bessel_j, spherical_bessel_k, spherical_bessel_y,
};
pub use erf::{erf, erf_inv, erfc, erfc_inv, erfcx, norm_isf_raw, norm_ppf_raw};
pub use expint::{cosine_integral, expint_e1, expint_e1_scaled, expint_ei, expint_en, expint_en_scaled, sine_integral};
pub use faddeeva::{dawson, erfi, faddeeva_w, voigt_profile};
pub use gamma::{
    aln1p_minus_arg, beta, deviance_bd0, digamma, factorial, gamma, ln_beta, ln_choose, ln_factorial, ln_gamma, ln_gamma_sign, pochhammer, polygamma,
    stirling_err, trigamma,
};
pub use hypergeom::{confluent_u, hyp1f1, hyp2f1};
pub use inc_beta::{ibeta, ln_reg_beta_xy, reg_beta, reg_beta_c_inv, reg_beta_inv, reg_beta_inv_pair, reg_beta_xy};
pub use inc_gamma::{igamma, igammac, ln_reg_gamma_p, ln_reg_gamma_q, reg_gamma_p, reg_gamma_p_inv, reg_gamma_q, reg_gamma_q_inv};
pub use lambert_w::{lambert_w0, lambert_w0_branch_offset, lambert_wm1, lambert_wm1_branch_offset};
pub use orthogonal::{chebyshev_t, chebyshev_u, clenshaw_chebyshev, hermite_h, hermite_he, laguerre_l, legendre_p, legendre_p_and_deriv};
pub use work_budget::with_math_work_budget;
