//! Custom Equation DSL editor panel for the `Nonlinear Curve Fitting` `[Model]` tab.
//!
//! Renders the preset switcher with reversible overwrite recovery (`DP4`), the taller scrollable
//! code editor, live compile status and non-fatal [`curvebook_fit::dsl::DslCompileWarning`] banners,
//! and the collapsible, searchable DSL Function & Syntax Picker.

use curvebook_fit::DslEquationKind;
use curvebook_ui_nav::search_match::matches_filter;
use egui::{Id, Stroke, Vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, ModalButtonSpec, SegmentItem};
use super::super::ui_kit::{TooltipMode, TooltipSpec};
use super::super::{FrameInspectEntryInput, PendingUiIntents};
use super::FitModalEguiState;
use super::helpers::{clear_fit_parameter_drafts, edit_fit_draft, sync_summary_parameter_for_fit};

pub(super) const DEFAULT_CUSTOM_DSL_TEMPLATE: &str = "Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope))";
const PRESET_EXPLICIT_SRC: &str = "Y = Top * X / (Kd + X)";
const PRESET_IMPLICIT_SRC: &str = "Y + Km * ln(Y / Y0) - Y0 + Vmax * X = 0";
const PRESET_ODE_SRC: &str = "dy/dt = -k_el * Y\ny(0) = Y0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DslInsertKind {
    Function,
    Statement,
    OdeTemplate,
    Section,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DslInsertEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub name: &'static str,
    pub signature: &'static str,
    pub aliases: &'static str,
    pub category: &'static str,
    pub insert: &'static str,
    pub summary: &'static str,
    pub kind: DslInsertKind,
}

macro_rules! dsl_fn {
    ($id:literal, $sig:literal, $aliases:literal, $cat:literal, $insert:literal, $summary:literal) => {
        DslInsertEntry {
            id: $id,
            label: $id,
            name: $id,
            signature: $sig,
            aliases: $aliases,
            category: $cat,
            insert: $insert,
            summary: $summary,
            kind: DslInsertKind::Function,
        }
    };
}

/// Declarative catalog of Equation DSL built-in functions, R43 DLMF special functions,
/// and multi-section syntax snippets offered by the collapsible picker.
pub(crate) const DSL_INSERT_ENTRIES: &[DslInsertEntry] = &[
    // --- Syntax & Multi-Section Snippets ---
    DslInsertEntry {
        id: "if_cond",
        label: "IF(cond, a, b)",
        name: "IF",
        signature: "IF(cond, true_expr, false_expr)",
        aliases: "conditional piecewise branch",
        category: "Syntax",
        insert: "IF(X < x0, a, b)",
        summary: "Conditional piecewise expression evaluated per data point.",
        kind: DslInsertKind::Function,
    },
    DslInsertEntry {
        id: "dataset_branch",
        label: "<A> Y = ...",
        name: "<A> Y = ...",
        signature: "<A> Y = expr",
        aliases: "dataset filter branch column",
        category: "Syntax",
        insert: "<A> Y = a + b * X",
        summary: "Dataset-specific equation branch applied only to dataset A.",
        kind: DslInsertKind::Statement,
    },
    DslInsertEntry {
        id: "ode_dydx",
        label: "dY/dX = ...",
        name: "dY/dX = ...",
        signature: "dY/dX = f(X, Y)\nY(0) = Y0",
        aliases: "ode differential dy/dt rk45",
        category: "Syntax",
        insert: "dY/dX = -k * Y\nY(0) = Y0",
        summary: "First-order ordinary differential equation integrated with RK45.",
        kind: DslInsertKind::OdeTemplate,
    },
    DslInsertEntry {
        id: "sec_initial_values",
        label: "[InitialValues]",
        name: "[InitialValues]",
        signature: "[InitialValues]\nParam = expr",
        aliases: "initial guesses rules section",
        category: "Syntax",
        insert: "[InitialValues]\nTop = YMAX\nKd = XMID",
        summary: "Define heuristic starting-value rules using XMIN, XMAX, XMID, YMIN, YMAX.",
        kind: DslInsertKind::Section,
    },
    DslInsertEntry {
        id: "sec_constraints",
        label: "[Constraints]",
        name: "[Constraints]",
        signature: "[Constraints]\nParam > 0",
        aliases: "bounds inequality section",
        category: "Syntax",
        insert: "[Constraints]\nKd > 0",
        summary: "Declare parameter lower/upper bounds directly inside the equation.",
        kind: DslInsertKind::Section,
    },
    DslInsertEntry {
        id: "sec_transforms",
        label: "[Transforms]",
        name: "[Transforms]",
        signature: "[Transforms]\nDerived = expr",
        aliases: "derived parameters section",
        category: "Syntax",
        insert: "[Transforms]\nLogKd = log10(Kd)",
        summary: "Compute derived reported quantities from fitted parameters.",
        kind: DslInsertKind::Section,
    },
    // --- R43 DLMF Gamma & Polygamma (Ch. 5) ---
    dsl_fn!("trigamma", "trigamma(x)", "psi1", "Gamma & Polygamma", "trigamma(X)", "Trigamma function psi_1(x) = d^2/dx^2 ln Gamma(x)."),
    dsl_fn!(
        "polygamma",
        "polygamma(m, x)",
        "psim",
        "Gamma & Polygamma",
        "polygamma(1, X)",
        "Polygamma function psi^(m)(x) for integer order 0 <= m <= 1000."
    ),
    dsl_fn!(
        "pochhammer",
        "pochhammer(a, n)",
        "rising_factorial",
        "Gamma & Polygamma",
        "pochhammer(a, 2)",
        "Pochhammer rising factorial (a)_n for integer 0 <= n <= 10000."
    ),
    dsl_fn!("lnbeta", "lnbeta(a, b)", "betaln", "Gamma & Polygamma", "lnbeta(a, b)", "Natural logarithm of the Euler beta function ln B(a, b)."),
    dsl_fn!("lnfact", "lnfact(n)", "lnfactorial factln", "Gamma & Polygamma", "lnfact(4)", "Natural logarithm of integer factorial ln(n!)."),
    dsl_fn!("lnchoose", "lnchoose(n, k)", "lnc", "Gamma & Polygamma", "lnchoose(5, 2)", "Natural logarithm of binomial coefficient ln C(n, k)."),
    // --- R43 DLMF Error, Faddeeva, Voigt & Dawson (Ch. 7) ---
    dsl_fn!("erfcx", "erfcx(x)", "", "Error & Faddeeva", "erfcx(k * X)", "Scaled complementary error function exp(x^2) * erfc(x)."),
    dsl_fn!("erfinv", "erfinv(x)", "erf_inv", "Error & Faddeeva", "erfinv(k * X)", "Inverse error function erf^(-1)(x) on (-1, 1)."),
    dsl_fn!(
        "erfcinv",
        "erfcinv(q)",
        "erfc_inv",
        "Error & Faddeeva",
        "erfcinv(k * X)",
        "Inverse complementary error function erfc^(-1)(q) on (0, 2)."
    ),
    dsl_fn!("erfi", "erfi(x)", "", "Error & Faddeeva", "erfi(k * X)", "Imaginary error function erfi(x) = -i * erf(i * x)."),
    dsl_fn!("dawson", "dawson(x)", "", "Error & Faddeeva", "dawson(k * X)", "Dawson's integral F(x) = exp(-x^2) * int_0^x exp(t^2) dt."),
    dsl_fn!(
        "voigt",
        "voigt(x, sigma, gamma)",
        "voigt_profile",
        "Error & Faddeeva",
        "voigt(X - x0, sigma, gamma)",
        "Normalized Voigt profile convolving Gaussian (sigma) and Lorentzian (gamma)."
    ),
    dsl_fn!(
        "faddeeva_re",
        "faddeeva_re(x, y)",
        "",
        "Error & Faddeeva",
        "faddeeva_re(X - x0, eta)",
        "Real part of the Faddeeva function Re[w(x + i*y)]."
    ),
    dsl_fn!(
        "faddeeva_im",
        "faddeeva_im(x, y)",
        "",
        "Error & Faddeeva",
        "faddeeva_im(X - x0, eta)",
        "Imaginary part of the Faddeeva function Im[w(x + i*y)]."
    ),
    // --- R43 DLMF Lambert W (§4.13) ---
    dsl_fn!(
        "lambertw",
        "lambertw(x)",
        "lambertw0 lambert_w0",
        "Lambert W",
        "lambertw(a * X)",
        "Principal branch Lambert W_0(x) solving w * exp(w) = x for x >= -1/e."
    ),
    dsl_fn!("lambertwm1", "lambertwm1(x)", "lambert_wm1", "Lambert W", "lambertwm1(a * X)", "Secondary real branch Lambert W_-1(x) on [-1/e, 0)."),
    dsl_fn!(
        "lambertw0_offset",
        "lambertw0_offset(delta)",
        "lambert_w0_branch_offset",
        "Lambert W",
        "lambertw0_offset(a * X)",
        "Principal branch W_0(-1/e + delta) accurate near the branch point."
    ),
    dsl_fn!(
        "lambertwm1_offset",
        "lambertwm1_offset(delta)",
        "lambert_wm1_branch_offset",
        "Lambert W",
        "lambertwm1_offset(a * X)",
        "Secondary branch W_-1(-1/e + delta) accurate near the branch point."
    ),
    // --- R43 DLMF Exponential & Trigonometric Integrals (Ch. 6 & §8.19) ---
    dsl_fn!("expint_e1", "expint_e1(x)", "e1", "Exp & Trig Integrals", "expint_e1(k * X)", "Exponential integral E_1(x) for x > 0."),
    dsl_fn!(
        "expint_e1_scaled",
        "expint_e1_scaled(x)",
        "e1x",
        "Exp & Trig Integrals",
        "expint_e1_scaled(k * X)",
        "Scaled exponential integral exp(x) * E_1(x) for x > 0."
    ),
    dsl_fn!(
        "expint_ei",
        "expint_ei(x)",
        "ei",
        "Exp & Trig Integrals",
        "expint_ei(k * X)",
        "Cauchy principal-value exponential integral Ei(x) for x != 0."
    ),
    dsl_fn!(
        "expint_en",
        "expint_en(n, x)",
        "expint",
        "Exp & Trig Integrals",
        "expint_en(2, k * X)",
        "Generalized exponential integral E_n(x) for integer n >= 0."
    ),
    dsl_fn!(
        "expint_en_scaled",
        "expint_en_scaled(n, x)",
        "",
        "Exp & Trig Integrals",
        "expint_en_scaled(2, k * X)",
        "Scaled generalized exponential integral exp(x) * E_n(x)."
    ),
    dsl_fn!("si", "si(x)", "sine_integral", "Exp & Trig Integrals", "si(k * X)", "Sine integral Si(x) = int_0^x sin(t)/t dt."),
    dsl_fn!("ci", "ci(x)", "cosine_integral", "Exp & Trig Integrals", "ci(k * X)", "Cosine integral Ci(x) for x > 0."),
    // --- R43 DLMF Bessel & Spherical Bessel (Ch. 10) ---
    dsl_fn!(
        "besselj",
        "besselj(nu, x)",
        "besseljn jn besselj_nu",
        "Bessel",
        "besselj(nu, k * X)",
        "Real-order Bessel function of the first kind J_nu(x)."
    ),
    dsl_fn!(
        "bessely",
        "bessely(nu, x)",
        "besselyn yn bessely_nu",
        "Bessel",
        "bessely(nu, k * X)",
        "Real-order Bessel function of the second kind Y_nu(x)."
    ),
    dsl_fn!(
        "besseli",
        "besseli(nu, x)",
        "besselin besseli_nu",
        "Bessel",
        "besseli(nu, k * X)",
        "Real-order modified Bessel function of the first kind I_nu(x)."
    ),
    dsl_fn!(
        "besselk",
        "besselk(nu, x)",
        "besselkn besselk_nu",
        "Bessel",
        "besselk(nu, k * X)",
        "Real-order modified Bessel function of the second kind K_nu(x)."
    ),
    dsl_fn!(
        "besselix",
        "besselix(nu, x)",
        "besseli_scaled besseli_nu_scaled",
        "Bessel",
        "besselix(nu, k * X)",
        "Exponentially scaled modified Bessel exp(-|x|) * I_nu(x)."
    ),
    dsl_fn!(
        "besselkx",
        "besselkx(nu, x)",
        "besselk_scaled besselk_nu_scaled",
        "Bessel",
        "besselkx(nu, k * X)",
        "Exponentially scaled modified Bessel exp(x) * K_nu(x)."
    ),
    dsl_fn!(
        "sph_besselj",
        "sph_besselj(n, x)",
        "spherical_bessel_j",
        "Bessel",
        "sph_besselj(1, k * X)",
        "Spherical Bessel function of the first kind j_n(x)."
    ),
    dsl_fn!(
        "sph_bessely",
        "sph_bessely(n, x)",
        "spherical_bessel_y",
        "Bessel",
        "sph_bessely(1, k * X)",
        "Spherical Bessel function of the second kind y_n(x)."
    ),
    dsl_fn!(
        "sph_besseli",
        "sph_besseli(n, x)",
        "spherical_bessel_i",
        "Bessel",
        "sph_besseli(1, k * X)",
        "Modified spherical Bessel function of the first kind i_n(x)."
    ),
    dsl_fn!(
        "sph_besselk",
        "sph_besselk(n, x)",
        "spherical_bessel_k",
        "Bessel",
        "sph_besselk(1, k * X)",
        "Modified spherical Bessel function of the second kind k_n(x)."
    ),
    // --- R43 DLMF Orthogonal Polynomials (Ch. 18) ---
    dsl_fn!("legendre_p", "legendre_p(n, x)", "", "Orthogonal Polynomials", "legendre_p(2, X)", "Legendre polynomial P_n(x) of integer degree n."),
    dsl_fn!(
        "legendre_p_deriv",
        "legendre_p_deriv(n, x)",
        "",
        "Orthogonal Polynomials",
        "legendre_p_deriv(2, X)",
        "First derivative of Legendre polynomial P'_n(x)."
    ),
    dsl_fn!("chebyshev_t", "chebyshev_t(n, x)", "", "Orthogonal Polynomials", "chebyshev_t(2, X)", "Chebyshev polynomial of the first kind T_n(x)."),
    dsl_fn!("chebyshev_u", "chebyshev_u(n, x)", "", "Orthogonal Polynomials", "chebyshev_u(2, X)", "Chebyshev polynomial of the second kind U_n(x)."),
    dsl_fn!(
        "clenshaw_chebyshev",
        "clenshaw_chebyshev(x, c0, ...)",
        "",
        "Orthogonal Polynomials",
        "clenshaw_chebyshev(X, c0, c1, c2)",
        "Evaluate Chebyshev series sum c_k T_k(x) via Clenshaw recurrence."
    ),
    dsl_fn!(
        "laguerre_l",
        "laguerre_l(n[, alpha], x)",
        "",
        "Orthogonal Polynomials",
        "laguerre_l(2, alpha, X)",
        "Laguerre polynomial L_n(x) or generalized L_n^(alpha)(x)."
    ),
    dsl_fn!("hermite_h", "hermite_h(n, x)", "", "Orthogonal Polynomials", "hermite_h(2, X)", "Physicists' Hermite polynomial H_n(x)."),
    dsl_fn!("hermite_he", "hermite_he(n, x)", "", "Orthogonal Polynomials", "hermite_he(2, X)", "Probabilists' Hermite polynomial He_n(x)."),
    // --- Core Elementary & Exponential / Logarithmic ---
    dsl_fn!("exp", "exp(x)", "", "Elementary", "exp(-k * X)", "Exponential function e^x."),
    dsl_fn!("exp10", "exp10(x)", "", "Elementary", "exp10(X)", "Base-10 exponential 10^x."),
    dsl_fn!("ln", "ln(x)", "loge", "Elementary", "ln(X)", "Natural logarithm base e."),
    dsl_fn!("log10", "log10(x)", "log", "Elementary", "log10(X)", "Common base-10 logarithm."),
    dsl_fn!("log2", "log2(x)", "", "Elementary", "log2(X)", "Base-2 logarithm."),
    dsl_fn!("sqrt", "sqrt(x)", "", "Elementary", "sqrt(X)", "Square root of x >= 0."),
    dsl_fn!("sqr", "sqr(x)", "", "Elementary", "sqr(X)", "Square x^2."),
    dsl_fn!("cbrt", "cbrt(x)", "", "Elementary", "cbrt(X)", "Real cube root x^(1/3)."),
    dsl_fn!("abs", "abs(x)", "", "Elementary", "abs(X)", "Absolute value |x|."),
    dsl_fn!("pow", "pow(x, y)", "", "Elementary", "pow(X, n)", "Raise x to power y."),
    dsl_fn!("hypot", "hypot(a, b)", "", "Elementary", "hypot(X, a)", "Overflow-safe Euclidean norm sqrt(a^2 + b^2)."),
    dsl_fn!("min", "min(a, b, ...)", "", "Elementary", "min(X, a)", "Minimum of two or more arguments."),
    dsl_fn!("max", "max(a, b, ...)", "", "Elementary", "max(X, a)", "Maximum of two or more arguments."),
    dsl_fn!("clamp", "clamp(x, lo, hi)", "", "Elementary", "clamp(X, lo, hi)", "Constrain x to closed interval [lo, hi]."),
    dsl_fn!("mod", "mod(x, y)", "", "Elementary", "mod(X, p)", "Floating-point remainder of x divided by y."),
    dsl_fn!("floor", "floor(x)", "", "Elementary", "floor(X)", "Largest integer <= x."),
    dsl_fn!("ceil", "ceil(x)", "", "Elementary", "ceil(X)", "Smallest integer >= x."),
    dsl_fn!("round", "round(x[, digits])", "", "Elementary", "round(X)", "Round x to nearest integer or decimal digits."),
    dsl_fn!("trunc", "trunc(x)", "int", "Elementary", "trunc(X)", "Truncate fractional part toward zero."),
    dsl_fn!("sign", "sign(x)", "sgn", "Elementary", "sign(X)", "Sign of x (-1, 0, or 1)."),
    dsl_fn!("fact", "fact(n)", "", "Elementary", "fact(4)", "Integer factorial n!."),
    dsl_fn!("logit", "logit(p)", "", "Elementary", "logit(p)", "Log-odds ln(p / (1 - p)) for 0 < p < 1."),
    dsl_fn!("probit", "probit(p)", "", "Elementary", "probit(p)", "Standard normal quantile Phi^(-1)(p)."),
    dsl_fn!("perc", "perc(x)", "", "Elementary", "perc(X)", "Convert percentage x to fraction x / 100."),
    dsl_fn!("deg", "deg(rad)", "", "Elementary", "deg(X)", "Convert radians to degrees."),
    dsl_fn!("rad", "rad(deg)", "", "Elementary", "rad(X)", "Convert degrees to radians."),
    dsl_fn!("is_defined", "is_defined(expr)", "", "Elementary", "is_defined(X)", "Return 1 when expr evaluates to a finite number, else 0."),
    // --- Trigonometric & Hyperbolic ---
    dsl_fn!("sin", "sin(x)", "", "Trigonometric", "sin(w * X + phi)", "Sine of angle x in radians."),
    dsl_fn!("cos", "cos(x)", "", "Trigonometric", "cos(w * X + phi)", "Cosine of angle x in radians."),
    dsl_fn!("tan", "tan(x)", "", "Trigonometric", "tan(w * X)", "Tangent of angle x in radians."),
    dsl_fn!("asin", "asin(x)", "arcsin", "Trigonometric", "asin(X)", "Inverse sine on [-1, 1]."),
    dsl_fn!("acos", "acos(x)", "arccos", "Trigonometric", "acos(X)", "Inverse cosine on [-1, 1]."),
    dsl_fn!("atan", "atan(x)", "arctan", "Trigonometric", "atan(X)", "Inverse tangent."),
    dsl_fn!("atan2", "atan2(y, x)", "arctan2", "Trigonometric", "atan2(a, X)", "Two-argument quadrant-aware arctangent."),
    dsl_fn!("sinh", "sinh(x)", "", "Hyperbolic", "sinh(k * X)", "Hyperbolic sine."),
    dsl_fn!("cosh", "cosh(x)", "", "Hyperbolic", "cosh(k * X)", "Hyperbolic cosine."),
    dsl_fn!("tanh", "tanh(x)", "", "Hyperbolic", "tanh(k * X)", "Hyperbolic tangent."),
    dsl_fn!("asinh", "asinh(x)", "arcsinh", "Hyperbolic", "asinh(k * X)", "Inverse hyperbolic sine."),
    dsl_fn!("acosh", "acosh(x)", "arccosh", "Hyperbolic", "acosh(k * X)", "Inverse hyperbolic cosine for x >= 1."),
    dsl_fn!("atanh", "atanh(x)", "arctanh", "Hyperbolic", "atanh(k * X)", "Inverse hyperbolic tangent for |x| < 1."),
    // --- Classical Special, Hypergeometric & Distributions ---
    dsl_fn!("erf", "erf(x)", "", "Error & Faddeeva", "erf(k * X)", "Gauss error function erf(x)."),
    dsl_fn!("erfc", "erfc(x)", "", "Error & Faddeeva", "erfc(k * X)", "Complementary error function 1 - erf(x)."),
    dsl_fn!("gamma", "gamma(x)", "", "Gamma & Polygamma", "gamma(X)", "Euler gamma function Gamma(x)."),
    dsl_fn!("lngamma", "lngamma(x)", "lgamma gammaln", "Gamma & Polygamma", "lngamma(X)", "Natural logarithm of |Gamma(x)|."),
    dsl_fn!("beta", "beta(a, b)", "", "Gamma & Polygamma", "beta(a, b)", "Euler beta function B(a, b)."),
    dsl_fn!("digamma", "digamma(x)", "psi", "Gamma & Polygamma", "digamma(X)", "Digamma function d/dx ln Gamma(x)."),
    dsl_fn!("igamma", "igamma(a, x)", "", "Gamma & Polygamma", "igamma(a, X)", "Regularized lower incomplete gamma P(a, x)."),
    dsl_fn!("igammac", "igammac(a, x)", "", "Gamma & Polygamma", "igammac(a, X)", "Regularized upper incomplete gamma Q(a, x)."),
    dsl_fn!("ibeta", "ibeta(a, b, x)", "", "Gamma & Polygamma", "ibeta(a, b, X)", "Regularized incomplete beta I_x(a, b)."),
    dsl_fn!("besselj0", "besselj0(x)", "j0", "Bessel", "besselj0(k * X)", "Order-0 Bessel function of the first kind J_0(x)."),
    dsl_fn!("besselj1", "besselj1(x)", "j1", "Bessel", "besselj1(k * X)", "Order-1 Bessel function of the first kind J_1(x)."),
    dsl_fn!("bessely0", "bessely0(x)", "y0", "Bessel", "bessely0(k * X)", "Order-0 Bessel function of the second kind Y_0(x)."),
    dsl_fn!("bessely1", "bessely1(x)", "y1", "Bessel", "bessely1(k * X)", "Order-1 Bessel function of the second kind Y_1(x)."),
    dsl_fn!("besseli0", "besseli0(x)", "i0", "Bessel", "besseli0(k * X)", "Order-0 modified Bessel function I_0(x)."),
    dsl_fn!("besseli1", "besseli1(x)", "i1", "Bessel", "besseli1(k * X)", "Order-1 modified Bessel function I_1(x)."),
    dsl_fn!("besselk0", "besselk0(x)", "k0", "Bessel", "besselk0(k * X)", "Order-0 modified Bessel function K_0(x)."),
    dsl_fn!("besselk1", "besselk1(x)", "k1", "Bessel", "besselk1(k * X)", "Order-1 modified Bessel function K_1(x)."),
    dsl_fn!(
        "hyp1f1",
        "hyp1f1(a, b, z)",
        "m hypgeometricm",
        "Hypergeometric",
        "hyp1f1(a, b, X)",
        "Confluent hypergeometric function M(a, b, z) = 1F1(a; b; z)."
    ),
    dsl_fn!(
        "confluent_u",
        "confluent_u(a, b, z)",
        "u hypgeometricu",
        "Hypergeometric",
        "confluent_u(a, b, X)",
        "Tricomi confluent hypergeometric function U(a, b, z)."
    ),
    dsl_fn!(
        "hyp2f1",
        "hyp2f1(a, b, c, x)",
        "hypgeometricf",
        "Hypergeometric",
        "hyp2f1(a, b, c, X)",
        "Gauss hypergeometric function 2F1(a, b; c; x)."
    ),
    dsl_fn!(
        "normcdf",
        "normcdf(z)",
        "phi zdist",
        "Distributions",
        "normcdf((X - mu) / sd)",
        "Standard normal cumulative distribution function Phi(z)."
    ),
    dsl_fn!("normdist", "normdist(x, mu, sd)", "", "Distributions", "normdist(X, mu, sd)", "Normal cumulative distribution function N(mu, sd)."),
    dsl_fn!("normpdf", "normpdf(x, mu, sd)", "", "Distributions", "normpdf(X, mu, sd)", "Normal probability density function N(mu, sd)."),
    dsl_fn!("norminv", "norminv(p)", "", "Distributions", "norminv(p)", "Standard normal inverse CDF (quantile)."),
    dsl_fn!("zpdf", "zpdf(z)", "", "Distributions", "zpdf(X)", "Standard normal probability density phi(z)."),
    dsl_fn!("zinv", "zinv(p)", "", "Distributions", "zinv(p)", "Standard normal inverse CDF Phi^(-1)(p)."),
    dsl_fn!("tdist", "tdist(t, df)", "", "Distributions", "tdist(X, df)", "Student's t cumulative distribution function."),
    dsl_fn!("tpdf", "tpdf(t, df)", "", "Distributions", "tpdf(X, df)", "Student's t probability density function."),
    dsl_fn!("tinv", "tinv(p, df)", "", "Distributions", "tinv(p, df)", "Student's t quantile function."),
    dsl_fn!("fdist", "fdist(f, df1, df2)", "", "Distributions", "fdist(X, df1, df2)", "F-distribution cumulative distribution function."),
    dsl_fn!("fpdf", "fpdf(f, df1, df2)", "", "Distributions", "fpdf(X, df1, df2)", "F-distribution probability density function."),
    dsl_fn!("finv", "finv(p, df1, df2)", "", "Distributions", "finv(p, df1, df2)", "F-distribution quantile function."),
    dsl_fn!("chidist", "chidist(x, df)", "", "Distributions", "chidist(X, df)", "Chi-square cumulative distribution function."),
    dsl_fn!("chisqc", "chisqc(x, df)", "", "Distributions", "chisqc(X, df)", "Upper-tail chi-square survival probability."),
    dsl_fn!("chiinv", "chiinv(p, df)", "", "Distributions", "chiinv(p, df)", "Chi-square quantile function."),
    dsl_fn!("binomial", "binomial(k, n, p)", "", "Distributions", "binomial(2, 10, p)", "Binomial probability mass / CDF term."),
    dsl_fn!("AND", "AND(a, b)", "", "Logic", "AND(X > 0, X < a)", "Logical conjunction (1 if both nonzero, else 0)."),
    dsl_fn!("OR", "OR(a, b)", "", "Logic", "OR(X < a, X > b)", "Logical disjunction (1 if either nonzero, else 0)."),
    dsl_fn!("NOT", "NOT(a)", "", "Logic", "NOT(X < a)", "Logical negation (1 if zero, else 0)."),
];

pub(super) fn is_default_or_preset_dsl(src: &str) -> bool {
    let trimmed = src.trim();
    trimmed.is_empty()
        || trimmed == DEFAULT_CUSTOM_DSL_TEMPLATE
        || trimmed == PRESET_EXPLICIT_SRC
        || trimmed == PRESET_IMPLICIT_SRC
        || trimmed == PRESET_ODE_SRC
}

/// Parameter rules and constraints that belong to one equation text.
pub type DslRules = (Vec<curvebook_doc::ParameterRule>, Vec<curvebook_doc::RelationalConstraint>);

/// Write the equation draft to the fit. `new_rules` replaces the parameter rules; `None` keeps them.
fn sync_dsl_draft_to_fit(
    spec: &curvebook_doc::AnalysisSpec,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
    new_rules: Option<DslRules>,
) {
    let clear_rules = new_rules.is_some();
    let compiled_params = super::cached_dsl_compile(&state.dsl_compile_cache, &state.custom_equation_draft).ok().map(|c| c.param_names);
    edit_fit_draft(spec, intents, |fit| {
        fit.custom_dsl = Some(state.custom_equation_draft.clone());
        if let Some((rules, constraints)) = new_rules {
            fit.parameter_rules = rules;
            fit.relational_constraints = constraints;
        }
        if clear_rules || compiled_params.is_some() {
            super::helpers::prune_fit_stale_parameter_refs(fit, &state.dsl_compile_cache);
            sync_summary_parameter_for_fit(fit, &state.dsl_compile_cache);
        }
    });
    if clear_rules {
        clear_fit_parameter_drafts(state);
    } else if let Some(valid) = compiled_params {
        state.initial_override_drafts.retain(|k, _| valid.contains(k));
        state.constant_drafts.retain(|k, _| valid.contains(k));
        state.lower_bound_drafts.retain(|k, _| valid.contains(k));
        state.upper_bound_drafts.retain(|k, _| valid.contains(k));
    }
}

/// Insert a DSL function call or multi-section snippet into `draft`, keeping the result cleanly
/// structured and compilable regardless of whether `draft` is empty, partially typed, or complete.
pub(crate) fn apply_dsl_insert_entry(draft: &mut String, prev_before_preset: &mut Option<String>, entry: &DslInsertEntry) {
    match entry.kind {
        DslInsertKind::Function => {
            let trimmed_end = draft.trim_end();
            if trimmed_end.is_empty() {
                *draft = format!("Y = {}", entry.insert);
                return;
            }
            let last_char = trimmed_end.chars().last();
            if matches!(last_char, Some('=' | '+' | '-' | '*' | '/' | '^' | '(' | ',')) {
                let needs_space = !draft.ends_with(' ') && !matches!(last_char, Some('('));
                if needs_space {
                    draft.push(' ');
                }
                draft.push_str(entry.insert);
                return;
            }
            // Insert into the last equation line before any `[Section]` header so multi-section
            // equations remain syntactically valid.
            let lines: Vec<&str> = draft.lines().collect();
            let first_section_idx = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
            let target_idx = (0..first_section_idx).rev().find(|&i| {
                let t = lines[i].trim();
                !t.is_empty() && !t.starts_with('#') && !t.starts_with("//")
            });
            if let Some(idx) = target_idx {
                let mut rebuilt: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
                let line = &mut rebuilt[idx];
                let trimmed_line = line.trim_end();
                if let Some(prefix) = trimmed_line.strip_suffix("= 0") {
                    *line = format!("{} + {} = 0", prefix.trim_end(), entry.insert);
                } else {
                    *line = format!("{trimmed_line} + {}", entry.insert);
                }
                *draft = rebuilt.join("\n");
            } else {
                draft.push_str("\nY = ");
                draft.push_str(entry.insert);
            }
        }
        DslInsertKind::Statement => {
            if draft.trim().is_empty() {
                *draft = String::from(entry.insert);
            } else {
                let lines: Vec<&str> = draft.lines().collect();
                let first_section_idx = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
                let mut rebuilt: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
                rebuilt.insert(first_section_idx, String::from(entry.insert));
                *draft = rebuilt.join("\n");
            }
        }
        DslInsertKind::OdeTemplate => {
            if !is_default_or_preset_dsl(draft) && draft.trim() != entry.insert.trim() {
                *prev_before_preset = Some(draft.clone());
            }
            *draft = String::from(entry.insert);
        }
        DslInsertKind::Section => {
            if draft.trim().is_empty() {
                *draft = String::from(entry.insert);
            } else {
                let trimmed = draft.trim_end();
                *draft = format!("{trimmed}\n\n{}", entry.insert);
            }
        }
    }
}

/// Render the custom Equation DSL editor, live compile diagnostics, reversible preset guard,
/// and collapsible searchable Function & Syntax Picker. Returns `true` when the DSL compiles.
pub(super) fn render_custom_dsl_editor(
    form: &mut FormCtx<'_>,
    spec: &curvebook_doc::AnalysisSpec,
    short_viewport: bool,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) -> bool {
    let tokens = form.tokens;
    let locale = tokens.locale;

    form.section_title_with_tooltip(tr(locale, "fit.eq.dsl.section_title"), tr(locale, "fit.eq.dsl.section_tooltip"));

    // 1. One-click preset switcher with reversible overwrite guard (DP4)
    if let Some(preset_src) = form.segmented_row([
        SegmentItem::new("fit.eq.dsl.explicit", tr(locale, "fit.eq.dsl.preset.explicit"), PRESET_EXPLICIT_SRC, false),
        SegmentItem::new("fit.eq.dsl.implicit", tr(locale, "fit.eq.dsl.preset.implicit"), PRESET_IMPLICIT_SRC, false),
        SegmentItem::new("fit.eq.dsl.ode", tr(locale, "fit.eq.dsl.preset.ode"), PRESET_ODE_SRC, false),
    ]) {
        if !is_default_or_preset_dsl(&state.custom_equation_draft) && state.custom_equation_draft.trim() != preset_src.trim() {
            state.previous_dsl_draft_before_preset = Some(state.custom_equation_draft.clone());
            state.previous_dsl_rules_before_preset = match &spec.kind {
                curvebook_doc::AnalysisKind::NonlinearRegression(fit) => (fit.parameter_rules.clone(), fit.relational_constraints.clone()),
                _ => DslRules::default(),
            };
        }
        state.custom_equation_draft = String::from(preset_src);
        sync_dsl_draft_to_fit(spec, state, intents, Some(DslRules::default()));
    }

    if state.previous_dsl_draft_before_preset.is_some() {
        form.ui.add_space(tokens.metrics.space_xs);
        let mut restore_clicked = false;
        form.horizontal_wrapped(|row| {
            row.ui.label(egui::RichText::new(tr(locale, "fit.eq.dsl.restore_draft_hint")).small().color(tokens.text_muted));
            let resp = row.modal_button_with_tooltip(
                ModalButtonSpec {
                    widget_id: "fit.eq.dsl.restore_draft",
                    label: tr(locale, "fit.eq.dsl.restore_draft"),
                    command_id: None,
                    selected: false,
                    primary: false,
                    enabled: true,
                    disabled_reason: None,
                    ranked: false,
                },
                tr(locale, "fit.eq.dsl.restore_draft_tooltip"),
            );
            if resp.clicked() {
                restore_clicked = true;
            }
        });
        if restore_clicked && let Some(prev) = state.previous_dsl_draft_before_preset.take() {
            state.custom_equation_draft = prev;
            let rules = std::mem::take(&mut state.previous_dsl_rules_before_preset);
            sync_dsl_draft_to_fit(spec, state, intents, Some(rules));
        }
    }

    // 2. Taller, bounded scrollable multiline code editor
    form.ui.add_space(tokens.metrics.space_xs);
    let editor_max_h = if short_viewport { 96.0 } else { 180.0 };
    let editor_min_h = if short_viewport { 76.0 } else { 128.0 };
    let editor_rows = if short_viewport { 4 } else { 7 };
    let editor_label = tr(locale, "fit.eq.dsl.editor_label");
    let meta = &mut *form.meta;
    let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(form.ui, tokens);
    let edit_resp = egui::ScrollArea::vertical()
        .id_salt("fit.eq.custom_dsl.scroll")
        .max_height(editor_max_h)
        .min_scrolled_height(editor_min_h)
        .auto_shrink([false, true])
        .scroll_source(egui::scroll_area::ScrollSource { mouse_wheel: true, scroll_bar: true, ..egui::scroll_area::ScrollSource::NONE })
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show(form.ui, |ui| {
            saved_scroll.restore(ui);
            let inner_w = (ui.available_width() - 14.0).max(160.0);
            let resp = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add(
                    crate::egui_shell::ui_kit::multiline_text_edit(&mut state.custom_equation_draft)
                        .id(Id::unique("fit.eq.custom_dsl"))
                        .code_editor()
                        .desired_rows(editor_rows)
                        .desired_width(inner_w)
                        .min_size(Vec2::new(inner_w, editor_min_h)),
                )
            });
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, editor_label));
            let mut inner_form = FormCtx::modal(ui, tokens, meta);
            inner_form.record_visible(
                &resp,
                FrameInspectEntryInput::new("fit.eq.custom_dsl", "textbox", editor_label).value(Some(json!(state.custom_equation_draft))),
            );
            resp
        })
        .inner;
    saved_scroll.restore(form.ui);
    if edit_resp.changed() {
        sync_dsl_draft_to_fit(spec, state, intents, None);
    }

    // 3. Compile status line + surfaced non-fatal warnings
    form.ui.add_space(tokens.metrics.space_xs);
    let dsl_valid = match super::cached_dsl_compile(&state.dsl_compile_cache, &state.custom_equation_draft) {
        Ok(compiled) => {
            let kind_str = match compiled.kind {
                DslEquationKind::Explicit => tr(locale, "fit.eq.dsl.kind.explicit"),
                DslEquationKind::Implicit => tr(locale, "fit.eq.dsl.kind.implicit"),
                DslEquationKind::OdeFirstOrder => tr(locale, "fit.eq.dsl.kind.ode"),
            };
            let params_str = if compiled.param_names.is_empty() {
                String::from(tr(locale, "fit.eq.dsl.status.no_params"))
            } else {
                compiled.param_names.join(", ")
            };
            let status_text = tr(locale, "fit.eq.dsl.status.valid").replace("{kind}", kind_str).replace("{params}", &params_str);
            let status_resp = form.ui.add(egui::Label::new(egui::RichText::new(&status_text).small().color(tokens.text_muted)).wrap());
            form.record_visible(&status_resp, FrameInspectEntryInput::new("fit.eq.custom_dsl.status", "status", &status_text));

            if !compiled.warnings.is_empty() {
                form.ui.add_space(tokens.metrics.space_xs);
                let frame_w = form.ui.available_width().max(180.0);
                let warn_meta = &mut *form.meta;
                egui::Frame::NONE
                    .fill(tokens.warning_bg)
                    .stroke(Stroke::new(1.0, tokens.warning))
                    .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
                    .inner_margin(Vec2::new(tokens.metrics.space_sm, tokens.metrics.space_xs))
                    .show(form.ui, |ui| {
                        ui.set_width((frame_w - 2.0 * tokens.metrics.space_sm).max(150.0));
                        let mut warn_form = FormCtx::modal(ui, tokens, warn_meta);
                        for (idx, warn) in compiled.warnings.iter().enumerate() {
                            let warn_text = tr(locale, "fit.eq.dsl.warning_item")
                                .replace("{line}", &warn.line.to_string())
                                .replace("{col}", &warn.column.to_string())
                                .replace("{message}", &warn.message);
                            let warn_resp = warn_form.ui.add(egui::Label::new(egui::RichText::new(&warn_text).small().color(tokens.warning)).wrap());
                            let ak_warn = warn_text.clone();
                            warn_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_warn.clone()));
                            let wid = format!("fit.eq.custom_dsl.warning.{idx}");
                            warn_form.record_visible(&warn_resp, FrameInspectEntryInput::new(&wid, "status", &warn_text));
                        }
                    });
            }
            true
        }
        Err(err) => {
            let err_text = tr(locale, "fit.eq.dsl.status.error").replace("{error}", &err);
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(&err_text).small().color(tokens.error)).wrap());
            form.record_visible(&err_resp, FrameInspectEntryInput::new("fit.eq.custom_dsl.error", "alert", &err_text));
            false
        }
    };

    // 4. Collapsible searchable DSL Function & Syntax Picker
    form.ui.add_space(tokens.metrics.space_xs);
    if form.modal_info_disclosure_with_tooltip(
        "fit.eq.dsl.fn_browser_toggle",
        tr(locale, "fit.eq.dsl.fn_browser.toggle"),
        state.dsl_fn_browser_open,
        tr(locale, "fit.eq.dsl.fn_browser.tooltip"),
    ) {
        state.dsl_fn_browser_open = !state.dsl_fn_browser_open;
    }

    if state.dsl_fn_browser_open {
        form.ui.add_space(tokens.metrics.space_xs);
        render_dsl_function_picker(form, spec, short_viewport, state, intents);
    }

    dsl_valid
}

fn render_dsl_function_picker(
    form: &mut FormCtx<'_>,
    spec: &curvebook_doc::AnalysisSpec,
    short_viewport: bool,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let tokens = form.tokens;
    let locale = tokens.locale;
    let meta = &mut *form.meta;
    let frame_w = form.ui.available_width().max(180.0);
    let mut clicked_entry: Option<&'static DslInsertEntry> = None;

    egui::Frame::NONE
        .fill(tokens.surface_card)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, crate::egui_shell::ui_kit::card_edge_color(tokens)))
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
        .inner_margin(Vec2::new(tokens.metrics.space_md, tokens.metrics.space_sm))
        .show(form.ui, |ui| {
            ui.set_width((frame_w - 2.0 * tokens.metrics.space_md).max(160.0));
            let mut inner = FormCtx::modal(ui, tokens, meta);

            // Search input + Clear button
            let search_label = tr(locale, "fit.eq.dsl.fn_browser.search_label");
            let search_hint = tr(locale, "fit.eq.dsl.fn_browser.search_placeholder");
            let clear_label = tr(locale, "fit.eq.dsl.fn_browser.search_clear");
            let clear_en = if state.dsl_fn_search.trim().is_empty() {
                ControlEnablement::disabled(tr(locale, "analyze.search.clear_disabled"))
            } else {
                ControlEnablement::enabled()
            };
            inner.horizontal(|row| {
                let clear_w = row.ui.ctx().fonts_mut(|f| {
                    f.layout_no_wrap(clear_label.to_owned(), egui::FontId::proportional(row.tokens.metrics.font_ui_body_pt), row.tokens.text_primary)
                        .size()
                        .x
                }) + 28.0;
                let q_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                    ui.add_sized(
                        Vec2::new((ui.available_width() - clear_w).max(120.0), row.tokens.metrics.min_hit_target_pt),
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.dsl_fn_search)
                            .id(Id::unique("fit.eq.dsl.fn_search"))
                            .hint_text(search_hint),
                    )
                });
                q_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, search_label));
                row.record_visible(
                    &q_resp,
                    FrameInspectEntryInput::new("fit.eq.dsl.fn_search", "textbox", search_label).value(Some(json!(state.dsl_fn_search))),
                );
                if row.modal_seg_btn("fit.eq.dsl.fn_search.clear", clear_label, false, &clear_en) {
                    state.dsl_fn_search.clear();
                }
            });

            // Filter declarative entries using shared UI search matcher
            let filtered: Vec<&'static DslInsertEntry> = DSL_INSERT_ENTRIES
                .iter()
                .filter(|entry| matches_filter(&state.dsl_fn_search, &[entry.name, entry.signature, entry.aliases, entry.summary, entry.category]))
                .collect();

            inner.ui.add_space(tokens.metrics.space_xs);
            let list_max_h = if short_viewport { 84.0 } else { 126.0 };
            let list_meta = &mut *inner.meta;
            let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(inner.ui, tokens);
            egui::ScrollArea::vertical()
                .id_salt("fit.eq.dsl.fn_list.scroll")
                .max_height(list_max_h)
                .auto_shrink([false, true])
                .scroll_source(egui::scroll_area::ScrollSource { mouse_wheel: true, scroll_bar: true, ..egui::scroll_area::ScrollSource::NONE })
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(inner.ui, |ui| {
                    saved_scroll.restore(ui);
                    let inner_w = (ui.available_width() - 14.0).max(140.0);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    if filtered.is_empty() {
                        ui.add(
                            egui::Label::new(egui::RichText::new(tr(locale, "fit.eq.dsl.fn_browser.empty")).small().color(tokens.text_muted)).wrap(),
                        );
                        return;
                    }
                    let mut chip_form = FormCtx::modal(ui, tokens, list_meta);
                    chip_form.horizontal_wrapped(|row| {
                        row.ui.spacing_mut().item_spacing = Vec2::new(tokens.metrics.space_xs, tokens.metrics.space_xs);
                        for &entry in &filtered {
                            let selected = state.dsl_selected_fn.as_deref() == Some(entry.id);
                            let wid = format!("fit.eq.dsl.fn.{}", entry.id);
                            let resp = row.modal_button(ModalButtonSpec {
                                widget_id: &wid,
                                label: entry.label,
                                command_id: None,
                                selected,
                                primary: false,
                                enabled: true,
                                disabled_reason: None,
                                ranked: false,
                            });
                            let _ = crate::egui_shell::ui_kit::show_tooltip_with_mode(
                                &resp,
                                tokens,
                                TooltipSpec::new(entry.signature).with_summary(entry.summary),
                                TooltipMode::ModalAlwaysOpen,
                            );
                            if resp.clicked() {
                                clicked_entry = Some(entry);
                            }
                        }
                    });
                });
            saved_scroll.restore(inner.ui);

            // Signature + summary preview of the selected (or first matching) entry
            let preview_entry =
                state.dsl_selected_fn.as_deref().and_then(|sel| filtered.iter().copied().find(|e| e.id == sel)).or_else(|| filtered.first().copied());
            if let Some(entry) = preview_entry {
                inner.ui.add_space(tokens.metrics.space_xs);
                let prev_w = inner.ui.available_width().max(150.0);
                let prev_meta = &mut *inner.meta;
                egui::Frame::NONE
                    .fill(tokens.surface_recessed)
                    .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider))
                    .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
                    .inner_margin(Vec2::new(tokens.metrics.space_sm, tokens.metrics.space_xs))
                    .show(inner.ui, |ui| {
                        ui.set_width((prev_w - 2.0 * tokens.metrics.space_sm).max(130.0));
                        let sig_resp = ui.add(
                            egui::Label::new(
                                egui::RichText::new(entry.signature)
                                    .font(crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), tokens))
                                    .color(tokens.text_strong),
                            )
                            .wrap(),
                        );
                        ui.add(egui::Label::new(egui::RichText::new(entry.summary).small().color(tokens.text_muted)).wrap());
                        let mut prev_form = FormCtx::modal(ui, tokens, prev_meta);
                        prev_form.record_visible(&sig_resp, FrameInspectEntryInput::new("fit.eq.dsl.fn_preview", "status", entry.signature));
                    });
            }
        });

    if let Some(entry) = clicked_entry {
        state.dsl_selected_fn = Some(String::from(entry.id));
        if matches!(entry.kind, DslInsertKind::OdeTemplate)
            && !is_default_or_preset_dsl(&state.custom_equation_draft)
            && state.custom_equation_draft.trim() != entry.insert.trim()
            && let curvebook_doc::AnalysisKind::NonlinearRegression(fit) = &spec.kind
        {
            state.previous_dsl_rules_before_preset = (fit.parameter_rules.clone(), fit.relational_constraints.clone());
        }
        apply_dsl_insert_entry(&mut state.custom_equation_draft, &mut state.previous_dsl_draft_before_preset, entry);
        sync_dsl_draft_to_fit(spec, state, intents, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsl_insert_entries_cover_all_r43_dlmf_canonical_names_and_snippets() {
        let required = [
            "trigamma",
            "polygamma",
            "pochhammer",
            "lnbeta",
            "lnfact",
            "lnchoose",
            "erfcx",
            "erfinv",
            "erfcinv",
            "erfi",
            "dawson",
            "voigt",
            "faddeeva_re",
            "faddeeva_im",
            "lambertw",
            "lambertwm1",
            "lambertw0_offset",
            "lambertwm1_offset",
            "expint_e1",
            "expint_e1_scaled",
            "expint_ei",
            "expint_en",
            "expint_en_scaled",
            "si",
            "ci",
            "besselj",
            "bessely",
            "besseli",
            "besselk",
            "besselix",
            "besselkx",
            "sph_besselj",
            "sph_bessely",
            "sph_besseli",
            "sph_besselk",
            "legendre_p",
            "legendre_p_deriv",
            "chebyshev_t",
            "chebyshev_u",
            "clenshaw_chebyshev",
            "laguerre_l",
            "hermite_h",
            "hermite_he",
        ];
        for name in required {
            assert!(DSL_INSERT_ENTRIES.iter().any(|e| e.name == name), "missing R43 DLMF function `{name}` in DSL_INSERT_ENTRIES");
        }
        for label in ["IF(cond, a, b)", "<A> Y = ...", "dY/dX = ...", "[InitialValues]", "[Constraints]", "[Transforms]"] {
            assert!(DSL_INSERT_ENTRIES.iter().any(|e| e.label == label), "missing syntax snippet `{label}` in DSL_INSERT_ENTRIES");
        }
        let mut ids = std::collections::BTreeSet::new();
        for entry in DSL_INSERT_ENTRIES {
            assert!(ids.insert(entry.id), "duplicate DSL_INSERT_ENTRIES id `{}`", entry.id);
        }
    }

    #[test]
    fn apply_dsl_insert_entry_keeps_draft_valid_across_states() {
        let voigt = DSL_INSERT_ENTRIES.iter().find(|e| e.id == "voigt").expect("voigt entry");
        let constraints = DSL_INSERT_ENTRIES.iter().find(|e| e.id == "sec_constraints").expect("constraints entry");
        let mut prev = None;

        let mut draft = String::new();
        apply_dsl_insert_entry(&mut draft, &mut prev, voigt);
        assert_eq!(draft, "Y = voigt(X - x0, sigma, gamma)");

        let mut partial = String::from("Y = A * ");
        apply_dsl_insert_entry(&mut partial, &mut prev, voigt);
        assert_eq!(partial, "Y = A * voigt(X - x0, sigma, gamma)");

        let mut existing = String::from("Y = Top * X / (Kd + X)");
        apply_dsl_insert_entry(&mut existing, &mut prev, constraints);
        assert!(existing.contains("[Constraints]\nKd > 0"));
        apply_dsl_insert_entry(&mut existing, &mut prev, voigt);
        assert!(existing.starts_with("Y = Top * X / (Kd + X) + voigt(X - x0, sigma, gamma)\n"));
    }
}
